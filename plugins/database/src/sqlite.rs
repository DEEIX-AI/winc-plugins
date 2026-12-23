//! Read-only access to a SQLite database file.

use crate::db::{
    self, Cell, Column, Database, Dialect, Index, Object, Output, Query, Result, Stop,
};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, MAIN_DB, OpenFlags, params_from_iter};
use std::fs::File;
use std::io::Read;
use std::path::Path;

/// The first 16 bytes of every SQLite 3 database file.
const HEADER: &[u8; 16] = b"SQLite format 3\0";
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

impl Db {
    /// Opens the file at `path` read-only.
    pub fn open(path: &Path) -> std::result::Result<Self, OpenError> {
        let mut head = [0; 20];
        let mut file = File::open(path).map_err(OpenError::Io)?;
        if file.read_exact(&mut head).is_err() || !head.starts_with(HEADER) {
            return Err(OpenError::NotSqlite);
        }
        drop(file);
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let sibling = |suffix: &str| {
            let mut name = path.as_os_str().to_owned();
            name.push(suffix);
            Path::new(&name).exists()
        };
        // A read-only connection to a database in WAL mode creates the -wal and -shm files
        // when they are missing and leaves them behind. Without both, no program has the
        // database open, and reading the main file without locks sees all of it.
        let wal = head[18] == 2 || head[19] == 2;
        let conn = if wal && !(sibling("-wal") && sibling("-shm")) {
            Connection::open_with_flags(immutable_uri(path), flags | OpenFlags::SQLITE_OPEN_URI)?
        } else {
            Connection::open_with_flags(path, flags)?
        };
        Self::guard(conn)
    }

    /// Opens a copy of a database file held in memory, read-only.
    pub fn from_bytes(mut bytes: Vec<u8>) -> std::result::Result<Self, OpenError> {
        if !bytes.starts_with(HEADER) {
            return Err(OpenError::NotSqlite);
        }
        // An in-memory database cannot use a write-ahead log. Bytes 18 and 19 select the
        // rollback journal, and the copy holds only the main file, so nothing is lost.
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
        conn.execute_batch("PRAGMA query_only = ON; PRAGMA trusted_schema = OFF;")?;
        conn.query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(()))?;
        Ok(Self { conn })
    }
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
    error.to_string()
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
    fn objects(&mut self, max: usize) -> Result<(Vec<Object>, usize)> {
        let sql = "SELECT name, type = 'view' FROM sqlite_schema \
                   WHERE type IN ('table', 'view') ORDER BY name";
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
                Ok(row.get::<_, Option<String>>(0)?.unwrap_or_default())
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
        run().map_err(failure)
    }

    fn stop(&self) -> Stop {
        let handle = self.conn.get_interrupt_handle();
        std::sync::Arc::new(move || handle.interrupt())
    }
}

const DIALECT: Dialect = Dialect {
    quote: '"',
    value: |_, name| name.to_owned(),
    matches: |name| format!("{name} LIKE ?1 ESCAPE '!'"),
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
        };
        assert_eq!(db.count(&query).unwrap(), 1);
        assert!(db.conn.execute("INSERT INTO t VALUES ('b')", []).is_err());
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
