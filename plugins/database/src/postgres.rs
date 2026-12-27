//! Read-only access to a PostgreSQL server.

use crate::db::{
    self, Cell, Column, Database, Dialect, Index, MAX_CELL, Object, Output, Query, Result, Stop,
};
use crate::server::{Server, TIMEOUT, Tls};
use crate::tls;
use postgres::config::SslMode;
use postgres::types::{ToSql, Type};
use postgres::{Client, Config, Row, SimpleQueryMessage};
use tokio_postgres_rustls::MakeRustlsConnect;

/// The parameters of a URL passed on to the driver.
const PARAMS: [&str; 4] = [
    "application_name",
    "channel_binding",
    "options",
    "target_session_attrs",
];

pub struct Db {
    client: Client,
    tls: MakeRustlsConnect,
}

fn failure(error: postgres::Error) -> String {
    match error.as_db_error() {
        Some(e) => e.message().to_owned(),
        None => {
            let text = db::causes(&error);
            let cause = text.strip_prefix("error connecting to server: ");
            cause.unwrap_or(&text).to_owned()
        }
    }
}

impl Db {
    pub fn connect(server: &Server) -> Result<Self> {
        let mut config: Config = server.url(&PARAMS).parse().map_err(failure)?;
        config
            .connect_timeout(TIMEOUT)
            .ssl_mode(match server.tls()? {
                Tls::Off => SslMode::Disable,
                Tls::Prefer => SslMode::Prefer,
                Tls::Require | Tls::Verify => SslMode::Require,
            });
        let tls = MakeRustlsConnect::new(tls::config(server.tls()? == Tls::Verify));
        let client = config.connect(tls.clone()).map_err(failure)?;
        Ok(Self { client, tls })
    }

    /// Runs `sql` in a read-only transaction. A setting of the session would reach other
    /// programs through a connection pooler.
    fn query(&mut self, sql: &str, params: &[&str]) -> Result<Vec<Row>> {
        self.query_with("", sql, params)
    }

    /// Runs `sql` like [`Self::query`] after the statements in `settings`.
    fn query_with(&mut self, settings: &str, sql: &str, params: &[&str]) -> Result<Vec<Row>> {
        self.client
            .batch_execute("BEGIN READ ONLY")
            .map_err(failure)?;
        let setup = if settings.is_empty() {
            Ok(())
        } else {
            self.client.batch_execute(settings).map_err(failure)
        };
        let rows = setup.and_then(|()| {
            let params: Vec<(&(dyn ToSql + Sync), Type)> =
                params.iter().map(|p| (p as _, Type::TEXT)).collect();
            self.client.query_typed(sql, &params).map_err(failure)
        });
        let ended = self.client.batch_execute("ROLLBACK").map_err(failure);
        let rows = rows?;
        ended.map(|()| rows)
    }
}

const DIALECT: Dialect = Dialect {
    quote: '"',
    value: |column, name| {
        if column.kind == "bytea" {
            format!("octet_length({name})::text")
        } else {
            format!("left({name}::text, {})", MAX_CELL + 1)
        }
    },
    matches: |name| format!("{name}::text COLLATE \"default\" ILIKE $1 ESCAPE '!'"),
    order: |column, name, descending| {
        let unordered = [
            "json", "xml", "point", "line", "lseg", "box", "path", "polygon", "circle",
        ];
        let cast = if unordered.contains(&column.kind.trim_end_matches("[]")) {
            "::text"
        } else {
            ""
        };
        // NULL counts as the largest value, so a descending order would start with it.
        let last = if descending && !column.not_null {
            " NULLS LAST"
        } else {
            ""
        };
        db::order(column, &format!("{name}{cast}"), descending) + last
    },
    ties: |columns| (!columns.is_empty()).then(|| columns.join(", ")),
};

/// Settings that keep the pages of rows without an order from overlapping.
const STEADY: &str =
    "SET LOCAL synchronize_seqscans = off; SET LOCAL max_parallel_workers_per_gather = 0";

/// The object with schema `$1` and name `$2` as `c`.
const CLASS: &str = "pg_catalog.pg_class c \
    JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace AND n.nspname = $1 AND c.relname = $2";

impl Database for Db {
    /// The current schema comes first. Partitions are left out, their table has all rows.
    fn objects(&mut self, max: usize) -> Result<(Vec<Object>, usize)> {
        let sql = format!(
            "SELECT n.nspname::text, c.relname::text, c.relkind IN ('v', 'm'), count(*) OVER () \
             FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             WHERE c.relkind IN ('r', 'p', 'v', 'm', 'f') AND NOT c.relispartition \
             AND n.nspname <> 'information_schema' AND n.nspname !~ '^pg_' \
             ORDER BY n.nspname IS DISTINCT FROM current_schema(), n.nspname, c.relname \
             LIMIT {max}"
        );
        let rows = self.query(&sql, &[])?;
        let total = rows.first().map_or(0, |row| row.get::<_, i64>(3) as usize);
        let list = (rows.iter())
            .map(|row| Object {
                schema: row.get(0),
                name: row.get(1),
                view: row.get(2),
            })
            .collect();
        Ok((list, total))
    }

    fn columns(&mut self, object: &Object) -> Result<Vec<Column>> {
        let sql = format!(
            "SELECT a.attname::text, pg_catalog.format_type(a.atttypid, a.atttypmod), \
             a.attnotnull, pg_catalog.pg_get_expr(d.adbin, d.adrelid), \
             coalesce(array_position(k.conkey, a.attnum), 0) \
             FROM {CLASS} JOIN pg_catalog.pg_attribute a ON a.attrelid = c.oid \
             LEFT JOIN pg_catalog.pg_attrdef d ON d.adrelid = c.oid AND d.adnum = a.attnum \
             LEFT JOIN pg_catalog.pg_constraint k ON k.conrelid = c.oid AND k.contype = 'p' \
             WHERE a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum"
        );
        let rows = self.query(&sql, &[&object.schema, &object.name])?;
        let column = |row: &Row| Column {
            name: row.get(0),
            kind: row.get(1),
            not_null: row.get(2),
            default: row.get(3),
            key: row.get::<_, i32>(4) as u32,
        };
        Ok(rows.iter().map(column).collect())
    }

    fn indexes(&mut self, object: &Object, max: usize) -> Result<(Vec<Index>, usize)> {
        let sql = format!(
            "SELECT i.relname::text, x.indisunique, \
             ARRAY(SELECT pg_catalog.pg_get_indexdef(x.indexrelid, p, true) \
             FROM generate_series(1, x.indnatts) p ORDER BY p), count(*) OVER () \
             FROM {CLASS} JOIN pg_catalog.pg_index x ON x.indrelid = c.oid \
             JOIN pg_catalog.pg_class i ON i.oid = x.indexrelid ORDER BY i.relname LIMIT {max}"
        );
        let rows = self.query(&sql, &[&object.schema, &object.name])?;
        let total = rows.first().map_or(0, |row| row.get::<_, i64>(3) as usize);
        let list = (rows.iter())
            .map(|row| Index {
                name: row.get(0),
                unique: row.get(1),
                columns: row.get(2),
            })
            .collect();
        Ok((list, total))
    }

    /// The definition of a view. For a table, its constraints and the indexes without one.
    fn sql(&mut self, object: &Object) -> Result<Vec<String>> {
        let name = DIALECT.object(object);
        let sql = format!(
            "SELECT CASE c.relkind WHEN 'm' THEN 'CREATE MATERIALIZED VIEW ' \
             ELSE 'CREATE VIEW ' END || $3 || E' AS\\n' || \
             rtrim(pg_catalog.pg_get_viewdef(c.oid, true), ';'), 0, '' \
             FROM {CLASS} WHERE c.relkind IN ('v', 'm') \
             UNION ALL SELECT 'ALTER TABLE ' || $3 || ' ADD CONSTRAINT ' || \
             quote_ident(k.conname) || ' ' || pg_catalog.pg_get_constraintdef(k.oid, true), \
             1, k.conname::text \
             FROM {CLASS} JOIN pg_catalog.pg_constraint k ON k.conrelid = c.oid \
             WHERE k.contype <> 'n' \
             UNION ALL SELECT pg_catalog.pg_get_indexdef(x.indexrelid), 2, '' \
             FROM {CLASS} JOIN pg_catalog.pg_index x ON x.indrelid = c.oid \
             WHERE NOT EXISTS (SELECT FROM pg_catalog.pg_constraint k \
             WHERE k.conindid = x.indexrelid AND k.conrelid = c.oid) \
             ORDER BY 2, 3, 1"
        );
        let rows = self.query(&sql, &[&object.schema, &object.name, &name])?;
        Ok(rows.iter().map(|row| row.get(0)).collect())
    }

    fn rows(&mut self, query: &Query, offset: u64, limit: u64) -> Result<Vec<Vec<Cell>>> {
        let sql = DIALECT.rows(query, offset, limit);
        let pattern = query.pattern();
        let params: Vec<&str> = pattern.iter().map(String::as_str).collect();
        let cell = |row: &Row, i: usize| match row.get::<_, Option<&str>>(i) {
            None => Cell::Null,
            Some(size) if query.columns[i].kind == "bytea" => {
                Cell::Blob(size.parse().unwrap_or_default())
            }
            Some(text) => db::text(text.as_bytes()),
        };
        let settings = if query.sort.is_none() { STEADY } else { "" };
        let rows = self.query_with(settings, &sql, &params)?;
        Ok(rows
            .iter()
            .map(|row| (0..query.columns.len()).map(|i| cell(row, i)).collect())
            .collect())
    }

    fn count(&mut self, query: &Query) -> Result<u64> {
        let pattern = query.pattern();
        let params: Vec<&str> = pattern.iter().map(String::as_str).collect();
        let rows = self.query(&DIALECT.count(query), &params)?;
        Ok(rows[0].get::<_, i64>(0) as u64)
    }

    fn run(&mut self, sql: &str, limit: usize) -> Result<Option<Output>> {
        let mut transaction = (self.client.build_transaction())
            .read_only(true)
            .start()
            .map_err(failure)?;
        // Only a single statement can be prepared, so `sql` cannot end the transaction and go on.
        let (columns, kinds): (Vec<String>, Vec<Type>) =
            (transaction.prepare(sql).map_err(failure)?.columns().iter())
                .map(|c| (c.name().to_owned(), c.type_().clone()))
                .unzip();
        if columns.is_empty() {
            return Ok(None);
        }
        // A cursor returns the first rows without reading the rest. Statements that cannot have
        // one, such as SHOW and EXPLAIN, run directly.
        let cursor = {
            let mut savepoint = transaction.savepoint("winc").map_err(failure)?;
            let declared = savepoint.execute(&format!("DECLARE winc CURSOR FOR {sql}"), &[]);
            match declared {
                Ok(_) => savepoint.commit().map_err(failure).map(|()| true)?,
                Err(_) => savepoint.rollback().map_err(failure).map(|()| false)?,
            }
        };
        let messages = if cursor {
            transaction.simple_query(&format!("FETCH {limit} FROM winc"))
        } else {
            transaction.simple_query(sql)
        }
        .map_err(failure)?;
        let rows = (messages.iter())
            .filter_map(|message| match message {
                SimpleQueryMessage::Row(row) => Some(row),
                _ => None,
            })
            .take(limit)
            .map(|row| {
                (0..row.len())
                    .map(|i| match (row.get(i), kinds.get(i)) {
                        (None, _) => Cell::Null,
                        (Some(text), Some(&Type::BYTEA)) => Cell::Blob(bytes(text)),
                        (Some("t"), Some(&Type::BOOL)) => db::text(b"true"),
                        (Some("f"), Some(&Type::BOOL)) => db::text(b"false"),
                        (Some(text), _) => db::text(text.as_bytes()),
                    })
                    .collect()
            })
            .collect();
        transaction.rollback().map_err(failure)?;
        Ok(Some(Output { columns, rows }))
    }

    fn stop(&self) -> Stop {
        let (token, tls) = (self.client.cancel_token(), self.tls.clone());
        std::sync::Arc::new(move || {
            let _ = token.cancel_query(tls.clone());
        })
    }

    fn name(&self, object: &Object) -> String {
        DIALECT.object(object)
    }

    fn alive(&mut self) -> bool {
        self.client.is_valid(TIMEOUT).is_ok()
    }

    fn databases(&mut self) -> Result<Vec<String>> {
        let sql = "SELECT datname::text FROM pg_catalog.pg_database \
                   WHERE datallowconn AND NOT datistemplate ORDER BY 1";
        Ok(self.query(sql, &[])?.iter().map(|r| r.get(0)).collect())
    }
}

/// The number of bytes that `text`, a `bytea` value as the server writes it, stands for.
fn bytes(text: &str) -> usize {
    match text.strip_prefix("\\x") {
        Some(hex) => hex.len() / 2,
        None => text.len(),
    }
}
