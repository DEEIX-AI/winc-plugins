//! Read-only access to a MySQL or MariaDB server.

use crate::db::{
    self, Cell, Column, Database, Dialect, Index, MAX_CELL, Object, Output, Query, Result, Stop,
};
use crate::server::{self, Server, TIMEOUT, Tls};
use mysql::consts::ColumnType;
use mysql::prelude::{FromRow, Queryable};
use mysql::{Conn, DriverError, Error, Opts, OptsBuilder, Params, SslOpts, TxOpts, Value};
use std::sync::mpsc;
use std::thread;

/// The character set number of binary data.
const BINARY: u16 = 63;

pub struct Db {
    /// `None` after the server did not answer.
    conn: Option<Conn>,
    id: u32,
    opts: Opts,
}

fn failure(error: Error) -> String {
    match error {
        Error::MySqlError(e) => e.message,
        e => db::causes(&e),
    }
}

impl Db {
    pub fn connect(server: &Server) -> Result<Self> {
        let opts = Opts::from_url(&server.url(&[])).map_err(|e| db::causes(&e))?;
        let opts = OptsBuilder::from_opts(opts)
            .prefer_socket(false)
            .tcp_connect_timeout(Some(TIMEOUT))
            .tcp_keepalive_time_ms(Some(TIMEOUT.as_millis() as u32))
            .write_timeout(Some(TIMEOUT))
            .init(vec!["SET SESSION TRANSACTION READ ONLY"]);
        let tls = server.tls()?;
        let loose = tls != Tls::Verify;
        let secure = SslOpts::default()
            .with_danger_accept_invalid_certs(loose)
            .with_danger_skip_domain_validation(loose);
        let open = |opts: OptsBuilder| {
            let opts = Opts::from(opts);
            Conn::new(opts.clone()).map(|conn| Self {
                id: conn.connection_id(),
                conn: Some(conn),
                opts,
            })
        };
        if tls == Tls::Off {
            return open(opts).map_err(failure);
        }
        match open(opts.clone().ssl_opts(secure)) {
            Err(Error::DriverError(DriverError::TlsNotSupported)) if tls == Tls::Prefer => {
                open(opts)
            }
            other => other,
        }
        .map_err(failure)
    }

    fn query<T: FromRow>(&mut self, sql: &str, params: impl Into<Params>) -> Result<Vec<T>> {
        self.conn()?.exec(sql, params).map_err(failure)
    }

    fn conn(&mut self) -> Result<&mut Conn> {
        self.conn.as_mut().ok_or_else(|| server::SILENT.to_owned())
    }
}

const DIALECT: Dialect = Dialect {
    quote: '`',
    value: |column, name| {
        if column.binary() {
            format!("OCTET_LENGTH({name})")
        } else if column.kind.starts_with("bit") {
            format!("CAST({name} + 0 AS CHAR)")
        } else {
            format!("LEFT(CAST({name} AS CHAR), {})", MAX_CELL + 1)
        }
    },
    matches: |name| format!("CONVERT({name} USING utf8mb4) LIKE ? ESCAPE '!'"),
    order: db::order,
    // A single short term, because long ones can exceed the memory for sorting.
    ties: |columns| {
        let quoted: Vec<String> = columns.iter().map(|c| format!("QUOTE({c})")).collect();
        (!columns.is_empty()).then(|| format!("SHA2(CONCAT({}), 256)", quoted.join(", ")))
    },
};

/// One pattern for each condition of `query`.
fn params(query: &Query) -> Params {
    match query.pattern() {
        None => Params::Empty,
        Some(p) => Params::Positional(vec![p.into(); query.searched.len()]),
    }
}

impl Database for Db {
    /// The tables of the database in the URL, or of every database without one.
    fn objects(&mut self, max: usize) -> Result<(Vec<Object>, usize)> {
        let sql = "SELECT table_schema, table_name, table_type LIKE '%VIEW' \
                   FROM information_schema.tables \
                   WHERE table_schema = coalesce(database(), table_schema) AND table_schema \
                   NOT IN ('information_schema', 'mysql', 'performance_schema', 'sys') \
                   ORDER BY table_schema, table_name";
        let mut rows: Vec<(String, String, bool)> = self.query(sql, ())?;
        let total = rows.len();
        rows.truncate(max);
        let object = |(schema, name, view)| Object { schema, name, view };
        Ok((rows.into_iter().map(object).collect(), total))
    }

    fn columns(&mut self, object: &Object) -> Result<Vec<Column>> {
        let sql = "SELECT c.column_name, c.column_type, c.is_nullable = 'NO', c.column_default, \
                   coalesce(k.seq_in_index, 0) FROM information_schema.columns c \
                   LEFT JOIN information_schema.statistics k ON k.table_schema = c.table_schema \
                   AND k.table_name = c.table_name AND k.column_name = c.column_name \
                   AND k.index_name = 'PRIMARY' \
                   WHERE c.table_schema = ? AND c.table_name = ? ORDER BY c.ordinal_position";
        let rows: Vec<(String, String, bool, Option<String>, u32)> =
            self.query(sql, (&object.schema, &object.name))?;
        let column = |(name, kind, not_null, default, key)| Column {
            name,
            kind,
            not_null,
            default,
            key,
        };
        Ok(rows.into_iter().map(column).collect())
    }

    fn indexes(&mut self, object: &Object, max: usize) -> Result<(Vec<Index>, usize)> {
        let sql = "SELECT index_name, non_unique = 0, column_name \
                   FROM information_schema.statistics WHERE table_schema = ? AND table_name = ? \
                   ORDER BY index_name, seq_in_index";
        let rows: Vec<(String, bool, Option<String>)> =
            self.query(sql, (&object.schema, &object.name))?;
        let mut list: Vec<Index> = Vec::new();
        for (name, unique, column) in rows {
            let column = column.unwrap_or_else(|| "(expression)".to_owned());
            match list.last_mut() {
                Some(index) if index.name == name => index.columns.push(column),
                _ => list.push(Index {
                    name,
                    unique,
                    columns: vec![column],
                }),
            }
        }
        let total = list.len();
        list.truncate(max);
        Ok((list, total))
    }

    fn sql(&mut self, object: &Object) -> Result<Vec<String>> {
        let kind = if object.view { "VIEW" } else { "TABLE" };
        let sql = format!("SHOW CREATE {kind} {}", DIALECT.object(object));
        let rows: Vec<mysql::Row> = self.query(&sql, ())?;
        Ok(rows.iter().filter_map(|row| row.get(1)).collect())
    }

    fn rows(&mut self, query: &Query, offset: u64, limit: u64) -> Result<Vec<Vec<Cell>>> {
        let sql = DIALECT.rows(query, offset, limit);
        let rows: Vec<mysql::Row> = self.query(&sql, params(query))?;
        let cell = |(value, column): (Value, &&Column)| match value {
            Value::Bytes(bytes) => db::text(&bytes),
            Value::Int(n) if column.binary() => Cell::Blob(n as usize),
            _ => Cell::Null,
        };
        Ok((rows.into_iter())
            .map(|row| {
                row.unwrap()
                    .into_iter()
                    .zip(query.columns)
                    .map(cell)
                    .collect()
            })
            .collect())
    }

    fn count(&mut self, query: &Query) -> Result<u64> {
        let rows: Vec<u64> = self.query(&DIALECT.count(query), params(query))?;
        Ok(rows[0])
    }

    fn run(&mut self, sql: &str, limit: usize) -> Result<Option<Output>> {
        // A read-only transaction does not stop statements that define tables, because they end
        // the transaction first.
        let described = match first_word(sql).as_str() {
            "SELECT" | "WITH" | "TABLE" | "VALUES" => true,
            "SHOW" | "EXPLAIN" | "DESCRIBE" | "DESC" => false,
            _ => return Ok(None),
        };
        let options = TxOpts::default().set_access_mode(Some(mysql::AccessMode::ReadOnly));
        let conn = self.conn()?;
        // The limit would change the plan that EXPLAIN shows.
        if described {
            conn.query_drop(format!("SET SESSION sql_select_limit = {limit}"))
                .map_err(failure)?;
        }
        let mut run = || {
            let mut transaction = conn.start_transaction(options)?;
            // Only a single statement can be prepared, so `sql` cannot end the transaction and
            // go on.
            let statement = transaction.prep(sql)?;
            // A query without columns stores its rows in a file or in variables. MySQL does not
            // describe the columns of SHOW and EXPLAIN here.
            let returns = !described || !statement.columns().is_empty();
            transaction.close(statement)?;
            if !returns {
                return Ok(None);
            }
            let mut result = transaction.query_iter(sql)?;
            let (columns, kinds): (Vec<String>, Vec<(bool, ColumnType)>) =
                (result.columns().as_ref().iter())
                    .map(|c| {
                        let raw = c.character_set() == BINARY && raw(c.column_type());
                        (c.name_str().into_owned(), (raw, c.column_type()))
                    })
                    .unzip();
            let mut rows = Vec::new();
            for row in result.by_ref().take(limit) {
                let cell = |(value, (raw, kind)): (Value, &(bool, ColumnType))| match value {
                    Value::Bytes(bytes) if *kind == ColumnType::MYSQL_TYPE_BIT => {
                        let number = bytes.iter().fold(0, |n: u64, b| n << 8 | u64::from(*b));
                        Cell::Text(number.to_string())
                    }
                    Value::Bytes(bytes) if *raw => Cell::Blob(bytes.len()),
                    Value::Bytes(bytes) => db::text(&bytes),
                    _ => Cell::Null,
                };
                rows.push(row?.unwrap().into_iter().zip(&kinds).map(cell).collect());
            }
            drop(result);
            transaction.rollback()?;
            Ok(Some(Output { columns, rows }))
        };
        let output = run().map_err(failure);
        conn.query_drop("SET SESSION sql_select_limit = DEFAULT")
            .map_err(failure)?;
        output
    }

    fn stop(&self) -> Stop {
        let (opts, id) = (self.opts.clone(), self.id);
        std::sync::Arc::new(move || {
            if let Ok(mut conn) = Conn::new(opts.clone()) {
                let _ = conn.query_drop(format!("KILL QUERY {id}"));
            }
        })
    }

    fn name(&self, object: &Object) -> String {
        DIALECT.object(object)
    }

    fn alive(&mut self) -> bool {
        let (reply, answer) = mpsc::channel();
        if let Some(mut conn) = self.conn.take() {
            // Keep queries unbounded by read_timeout while bounding liveness probes.
            thread::spawn(move || {
                if conn.ping().is_ok() {
                    let _ = reply.send(conn);
                }
            });
        }
        self.conn = answer.recv_timeout(TIMEOUT).ok();
        self.conn.is_some()
    }
}

/// The first word of `sql` in capitals, after comments and parentheses. Empty for a comment that
/// the server runs as SQL.
fn first_word(sql: &str) -> String {
    let mut rest = sql;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '(');
        let after =
            if rest.starts_with("/*!") || rest.starts_with("/*M!") || rest.starts_with("/*m!") {
                None
            } else if let Some(body) = rest.strip_prefix("/*") {
                body.split_once("*/")
            } else if rest.starts_with('#') {
                rest.split_once('\n')
            } else if let Some(tail) = rest.strip_prefix("--") {
                if tail
                    .chars()
                    .next()
                    .is_none_or(|c| c.is_whitespace() || c.is_control())
                {
                    tail.split_once('\n')
                } else {
                    None
                }
            } else {
                let end = rest.find(|c: char| !c.is_ascii_alphabetic());
                return rest[..end.unwrap_or(rest.len())].to_ascii_uppercase();
            };
        let Some((_, after)) = after else {
            return String::new();
        };
        rest = after;
    }
}

/// Whether a column of the binary character set and type `kind` holds bytes instead of a number,
/// a date or JSON.
fn raw(kind: ColumnType) -> bool {
    matches!(
        kind,
        ColumnType::MYSQL_TYPE_TINY_BLOB
            | ColumnType::MYSQL_TYPE_MEDIUM_BLOB
            | ColumnType::MYSQL_TYPE_LONG_BLOB
            | ColumnType::MYSQL_TYPE_BLOB
            | ColumnType::MYSQL_TYPE_VAR_STRING
            | ColumnType::MYSQL_TYPE_STRING
            | ColumnType::MYSQL_TYPE_VARCHAR
            | ColumnType::MYSQL_TYPE_GEOMETRY
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_word_handles_tricky_comments() {
        assert_eq!(first_word("/*/ SHOW */ DROP TABLE users"), "DROP");
        assert_eq!(first_word("/* unclosed"), "");
        assert_eq!(first_word("/*/"), "");
        assert_eq!(first_word("/*!50000 DROP TABLE users */ SELECT 1"), "");
        assert_eq!(first_word("/*M!100000 DROP TABLE users */ SELECT 1"), "");
        assert_eq!(first_word("/**/ SELECT 1"), "SELECT");
        assert_eq!(first_word("-- note\nSELECT 1"), "SELECT");
        assert_eq!(first_word("--nospace\nSELECT 1"), "");
        assert_eq!(first_word("# note\nSHOW TABLES"), "SHOW");
        assert_eq!(first_word("((SELECT 1))"), "SELECT");
    }
}
