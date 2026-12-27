//! Read-only access to a SQLite database file.

use crate::db::{
    self, Cell, Column, Database, Dialect, Index, Object, Output, Query, Result, Stop,
};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, MAIN_DB, OpenFlags, params_from_iter};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

/// The first 16 bytes of every SQLite 3 database file.
const HEADER: &[u8; 16] = b"SQLite format 3\0";
/// How long a statement waits for a program that has locked the file.
const LOCK_TIMEOUT: Duration = Duration::from_secs(1);
/// Maximum size of a database copy loaded into memory (256 MiB).
pub const MAX_BYTES: u64 = 256 << 20;

/// Why a database could not be opened.
#[derive(Debug)]
pub enum OpenError {
    /// The file does not start with the SQLite 3 header.
    NotSqlite,
    Io(std::io::Error),
    Sqlite(rusqlite::Error),
}

impl From<rusqlite::Error> for OpenError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Sqlite(e)
    }
}

/// A database connection that only reads.
pub struct Db {
    conn: Connection,
}

/// A `file:` URI for the absolute `path` that opens it with `immutable=1`.
fn immutable_uri(path: &Path) -> String {
    #[cfg(unix)]
    let bytes = std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()).to_vec();
    #[cfg(not(unix))]
    let bytes = path.to_string_lossy().replace('\\', "/").into_bytes();
    let mut uri = String::from("file://");
    if bytes.first() != Some(&b'/') {
        uri.push('/');
    }
    for b in bytes {
        if b.is_ascii_alphanumeric() || b"-._~/:".contains(&b) {
            uri.push(char::from(b));
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    uri.push_str("?immutable=1");
    uri
}

/// Whether the file starting with `head` is in WAL mode.
pub fn wal(head: &[u8]) -> bool {
    head.get(18..20).is_some_and(|modes| modes.contains(&2))
}

impl Db {
    /// Opens the file at `path` read-only. An empty file is a database without tables.
    pub fn open(path: &Path) -> std::result::Result<Self, OpenError> {
        let mut head = [0; 20];
        let mut file = File::open(path).map_err(OpenError::Io)?;
        if file.metadata().map_err(OpenError::Io)?.len() > 0
            && (file.read_exact(&mut head).is_err() || !head.starts_with(HEADER))
        {
            return Err(OpenError::NotSqlite);
        }
        drop(file);
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let sibling = |suffix: &str| {
            let mut name = path.as_os_str().to_owned();
            name.push(suffix);
            std::fs::metadata(Path::new(&name)).map(|m| m.len()).ok()
        };
        // A read-only connection to a database in WAL mode creates the -wal and -shm files
        // when they are missing and leaves them behind. Without a -wal file that holds changes
        // or belongs to a running program, the main file is complete and is read without locks.
        let live = sibling("-wal").is_some_and(|len| len > 0 || sibling("-shm").is_some());
        let conn = if wal(&head) && !live {
            Connection::open_with_flags(immutable_uri(path), flags | OpenFlags::SQLITE_OPEN_URI)?
        } else {
            Connection::open_with_flags(path, flags)?
        };
        Self::guard(conn)
    }

    /// Opens a copy of a database file held in memory, read-only.
    pub fn from_bytes(mut bytes: Vec<u8>) -> std::result::Result<Self, OpenError> {
        if bytes.len() as u64 > MAX_BYTES {
            return Err(OpenError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("database exceeds {MAX_BYTES} bytes"),
            )));
        }
        if !bytes.starts_with(HEADER) {
            return Err(OpenError::NotSqlite);
        }
        // An in-memory database cannot use a write-ahead log. Bytes 18 and 19 select the
        // rollback journal.
        if bytes.len() > 19 {
            bytes[18] = 1;
            bytes[19] = 1;
        }
        let mut conn = Connection::open_in_memory()?;
        conn.deserialize_read_exact(MAIN_DB, bytes.as_slice(), bytes.len(), true)?;
        drop(bytes);
        Self::guard(conn)
    }

    /// Forbids writes on `conn` and reads the schema once, so a damaged or encrypted file
    /// fails here.
    fn guard(conn: Connection) -> std::result::Result<Self, OpenError> {
        conn.busy_timeout(LOCK_TIMEOUT)?;
        replace_collations(&conn)?;
        conn.execute_batch("PRAGMA query_only = ON; PRAGMA trusted_schema = OFF;")?;
        conn.query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(()))?;
        Ok(Self { conn })
    }
}

/// Lets a collation defined by the program that owns the database compare bytes.
fn replace_collations(conn: &Connection) -> rusqlite::Result<()> {
    conn.collation_needed(|conn, name| conn.create_collation(name, |a, b| a.cmp(b)))
}

/// Reads the rows of `sql` with `params` through `read`.
fn read<T>(
    conn: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
    mut read: impl FnMut(&rusqlite::Row) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    let run = || -> rusqlite::Result<Vec<T>> {
        let mut stmt = conn.prepare(sql)?;
        stmt.query_map(params, |row| read(row))?.collect()
    };
    run().map_err(failure)
}

fn failure(error: rusqlite::Error) -> String {
    match error {
        rusqlite::Error::SqlInputError { msg, .. } => msg,
        error => error.to_string(),
    }
}

fn cells(row: &rusqlite::Row, count: usize) -> rusqlite::Result<Vec<Cell>> {
    (0..count).map(|i| row.get_ref(i).map(cell)).collect()
}

/// The first `max` items of `list` and its length.
fn first<T>(mut list: Vec<T>, max: usize) -> (Vec<T>, usize) {
    let total = list.len();
    list.truncate(max);
    (list, total)
}

impl Database for Db {
    /// The internal tables of SQLite and of virtual tables are left out.
    fn objects(&mut self, max: usize) -> Result<(Vec<Object>, usize)> {
        let sql = "SELECT name, type = 'view' FROM pragma_table_list \
                   WHERE schema = 'main' AND type <> 'shadow' \
                   AND name NOT LIKE 'sqlite!_%' ESCAPE '!' ORDER BY name";
        let list = read(&self.conn, sql, [], |row| {
            Ok(Object {
                schema: String::new(),
                name: row.get(0)?,
                view: row.get(1)?,
            })
        })?;
        Ok(first(list, max))
    }

    /// Generated columns are included.
    fn columns(&mut self, object: &Object) -> Result<Vec<Column>> {
        let sql = "SELECT name, type, \"notnull\", dflt_value, pk \
                   FROM pragma_table_xinfo(?1) WHERE hidden <> 1";
        read(&self.conn, sql, [&object.name], |row| {
            Ok(Column {
                name: row.get(0)?,
                kind: row.get(1)?,
                not_null: row.get(2)?,
                default: row.get(3)?,
                key: row.get(4)?,
            })
        })
    }

    fn indexes(&mut self, object: &Object, max: usize) -> Result<(Vec<Index>, usize)> {
        let sql = "SELECT name, \"unique\" FROM pragma_index_list(?1) ORDER BY name";
        let list = read(&self.conn, sql, [&object.name], |row| {
            Ok(Index {
                name: row.get(0)?,
                unique: row.get(1)?,
                columns: Vec::new(),
            })
        })?;
        let (mut list, total) = first(list, max);
        for index in &mut list {
            let sql = "SELECT name FROM pragma_index_info(?1) ORDER BY seqno";
            index.columns = read(&self.conn, sql, [&index.name], |row| {
                let name: Option<String> = row.get(0)?;
                Ok(name.unwrap_or_else(|| "(expression)".to_owned()))
            })?;
        }
        Ok((list, total))
    }

    /// The `CREATE` statements of `object` and of its indexes, triggers and other entries.
    fn sql(&mut self, object: &Object) -> Result<Vec<String>> {
        let sql = "SELECT sql FROM sqlite_schema WHERE tbl_name = ?1 AND sql IS NOT NULL \
                   ORDER BY name <> ?1, type, name";
        read(&self.conn, sql, [&object.name], |row| row.get(0))
    }

    fn rows(&mut self, query: &Query, offset: u64, limit: u64) -> Result<Vec<Vec<Cell>>> {
        let sql = DIALECT.rows(query, offset, limit);
        let count = query.columns.len();
        read(&self.conn, &sql, params_from_iter(query.pattern()), |row| {
            cells(row, count)
        })
    }

    fn count(&mut self, query: &Query) -> Result<u64> {
        let params = params_from_iter(query.pattern());
        (self.conn)
            .query_row(&DIALECT.count(query), params, |row| row.get::<_, i64>(0))
            .map(|count| count as u64)
            .map_err(failure)
    }

    fn run(&mut self, sql: &str, limit: usize) -> Result<Option<Output>> {
        let run = || {
            let mut stmt = self.conn.prepare(sql)?;
            if !stmt.readonly() {
                return Ok(None);
            }
            let columns: Vec<String> = stmt.column_names().map(str::to_owned).collect();
            let count = columns.len();
            if count == 0 {
                return Ok(None);
            }
            let rows = (stmt.query_map([], |row| cells(row, count))?)
                .take(limit)
                .collect::<rusqlite::Result<_>>()?;
            Ok(Some(Output { columns, rows }))
        };
        // With a replaced collation, a search in an index can miss rows.
        let sql = "SELECT name FROM pragma_collation_list \
                   WHERE name NOT IN ('BINARY', 'NOCASE', 'RTRIM')";
        for name in read(&self.conn, sql, [], |row| row.get::<_, String>(0))? {
            self.conn.remove_collation(name.as_str()).map_err(failure)?;
        }
        (self.conn.collation_needed(|_, _| Ok(()))).map_err(failure)?;
        let output = run().map_err(failure);
        replace_collations(&self.conn).map_err(failure)?;
        output
    }

    fn stop(&self) -> Stop {
        let handle = self.conn.get_interrupt_handle();
        std::sync::Arc::new(move || handle.interrupt())
    }

    fn name(&self, object: &Object) -> String {
        DIALECT.object(object)
    }
}

const DIALECT: Dialect = Dialect {
    quote: '"',
    value: |_, name| name.to_owned(),
    matches: |name| format!("{name} LIKE ?1 ESCAPE '!'"),
    order: db::order,
    ties: |_| None,
};

fn cell(value: ValueRef) -> Cell {
    match value {
        ValueRef::Null => Cell::Null,
        ValueRef::Integer(n) => Cell::Text(n.to_string()),
        ValueRef::Real(n) => Cell::Text(format!("{n:?}")),
        ValueRef::Text(bytes) => db::text(bytes),
        ValueRef::Blob(bytes) => Cell::Blob(bytes.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_leaves_the_database_and_its_folder_unchanged() {
        let dir = std::env::temp_dir().join(format!("winc-database {}%", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a b%.db");
        let writer = Connection::open(&path).unwrap();
        writer
            .execute_batch(
                "PRAGMA journal_mode = WAL; CREATE TABLE t(x); INSERT INTO t VALUES ('a');",
            )
            .unwrap();
        drop(writer);
        let before = std::fs::read(&path).unwrap();
        let mut db = Db::open(&path).unwrap();
        let (objects, _) = db.objects(1).unwrap();
        let columns = db.columns(&objects[0]).unwrap();
        let query = Query {
            object: &objects[0],
            columns: &[&columns[0]],
            searched: &[&columns[0]],
            filter: "a",
            sort: None,
            keys: &[],
        };
        assert_eq!(db.count(&query).unwrap(), 1);
        assert!(db.conn.execute("INSERT INTO t VALUES ('b')", []).is_err());
        assert!(
            db.run("INSERT INTO t VALUES ('b') RETURNING x", 10)
                .unwrap()
                .is_none()
        );
        assert!(
            db.run("PRAGMA journal_mode = DELETE", 10)
                .unwrap()
                .is_none()
        );
        assert!(db.run("SELECT x FROM t", 10).unwrap().is_some());
        drop(db);
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["a b%.db"]);
        assert_eq!(std::fs::read(&path).unwrap(), before);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
