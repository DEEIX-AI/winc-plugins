//! Read-only access to a PostgreSQL server.

use crate::db::{
    self, Cell, Column, Database, Dialect, Index, MAX_CELL, Object, Output, Query, Result, Stop,
};
use crate::server::{Server, TIMEOUT, Tls};
use crate::tls;
use postgres::config::SslMode;
use postgres::types::ToSql;
use postgres::{Client, Config, Row, SimpleQueryMessage};
use tokio_postgres_rustls::MakeRustlsConnect;

/// The parameters of a URL passed on to the driver.
const PARAMS: [&str; 5] = [
    "application_name",
    "channel_binding",
    "host",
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
        None => db::causes(&error),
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
        let mut client = config.connect(tls.clone()).map_err(failure)?;
        // Without synchronized scans, pages of a table without an order do not overlap.
        client
            .batch_execute("SET default_transaction_read_only = on; SET synchronize_seqscans = off")
            .map_err(failure)?;
        Ok(Self { client, tls })
    }

    fn query(&mut self, sql: &str, params: &[&(dyn ToSql + Sync)]) -> Result<Vec<Row>> {
        self.client.query(sql, params).map_err(failure)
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
    matches: |name| format!("{name}::text ILIKE $1 ESCAPE '!'"),
};

/// The object with schema `$1` and name `$2` as `c`.
const CLASS: &str = "pg_catalog.pg_class c \
    JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace AND n.nspname = $1 AND c.relname = $2";

impl Database for Db {
    fn objects(&mut self, max: usize) -> Result<(Vec<Object>, usize)> {
        let sql = format!(
            "SELECT n.nspname::text, c.relname::text, c.relkind IN ('v', 'm'), count(*) OVER () \
             FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             WHERE c.relkind IN ('r', 'p', 'v', 'm', 'f') \
             AND n.nspname <> 'information_schema' AND n.nspname !~ '^pg_' \
             ORDER BY n.nspname, c.relname LIMIT {max}"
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
        let params: Vec<&(dyn ToSql + Sync)> = pattern.iter().map(|p| p as _).collect();
        let cell = |row: &Row, i: usize| match row.get::<_, Option<&str>>(i) {
            None => Cell::Null,
            Some(size) if query.columns[i].kind == "bytea" => {
                Cell::Blob(size.parse().unwrap_or_default())
            }
            Some(text) => db::text(text.as_bytes()),
        };
        let rows = self.query(&sql, &params)?;
        Ok(rows
            .iter()
            .map(|row| (0..query.columns.len()).map(|i| cell(row, i)).collect())
            .collect())
    }

    fn count(&mut self, query: &Query) -> Result<u64> {
        let pattern = query.pattern();
        let params: Vec<&(dyn ToSql + Sync)> = pattern.iter().map(|p| p as _).collect();
        let rows = self.query(&DIALECT.count(query), &params)?;
        Ok(rows[0].get::<_, i64>(0) as u64)
    }

    fn run(&mut self, sql: &str, limit: usize) -> Result<Option<Output>> {
        let mut transaction = (self.client.build_transaction())
            .read_only(true)
            .start()
            .map_err(failure)?;
        // Only a single statement can be prepared, so `sql` cannot end the transaction and go on.
        let columns: Vec<String> = (transaction.prepare(sql).map_err(failure)?.columns().iter())
            .map(|c| c.name().to_owned())
            .collect();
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
                    .map(|i| row.get(i).map_or(Cell::Null, |t| db::text(t.as_bytes())))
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
}
