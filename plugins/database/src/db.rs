//! What the pages read from a database, and the parts shared by the kinds of databases.

use std::error::Error;

/// Characters kept of a text value. Longer values end with an ellipsis.
pub const MAX_CELL: usize = 2000;
/// Rows counted before the total is shown as a lower bound.
pub const MAX_COUNT: u64 = 1_000_000;

/// A result whose error is a message for the user.
pub type Result<T> = std::result::Result<T, String>;

/// Stops the query that is running on a connection.
pub type Stop = std::sync::Arc<dyn Fn() + Send + Sync>;

/// A table or view.
pub struct Object {
    /// The schema, or the database on a MySQL server. Empty in SQLite.
    pub schema: String,
    pub name: String,
    pub view: bool,
}

pub struct Column {
    pub name: String,
    /// The type as the database writes it.
    pub kind: String,
    pub not_null: bool,
    pub default: Option<String>,
    /// Position in the primary key, starting at 1, or 0 outside it.
    pub key: u32,
}

impl Column {
    /// Whether the column holds text or has no declared type, the columns a filter searches.
    pub fn textual(&self) -> bool {
        let kind = self.kind.to_ascii_uppercase();
        !kind.contains("INT")
            && (kind.trim().is_empty() || ["CHAR", "CLOB", "TEXT"].iter().any(|t| kind.contains(t)))
    }
}

/// An index of a table.
pub struct Index {
    pub name: String,
    pub unique: bool,
    pub columns: Vec<String>,
}

/// A value of a result row.
pub enum Cell {
    Null,
    /// A blob of this many bytes.
    Blob(usize),
    /// A number, or text of at most [`MAX_CELL`] characters.
    Text(String),
}

/// What [`Database::rows`] and [`Database::count`] select.
pub struct Query<'a> {
    pub object: &'a Object,
    /// The columns returned, in order.
    pub columns: &'a [&'a Column],
    /// The columns searched by `filter`.
    pub searched: &'a [&'a Column],
    /// Text searched for as a substring. Empty means no filter.
    pub filter: &'a str,
    /// Column name and whether the order is descending.
    pub sort: Option<(&'a str, bool)>,
}

impl Query<'_> {
    /// The filter as a `LIKE` pattern, or `None` without a filter.
    pub fn pattern(&self) -> Option<String> {
        (!self.filter.is_empty() && !self.searched.is_empty()).then(|| pattern(self.filter))
    }
}

/// The rows of a statement the user wrote.
pub struct Output {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
}

/// A database connection that only reads.
pub trait Database: Send {
    /// Tables and views by name, at most `max`, and how many there are.
    fn objects(&mut self, max: usize) -> Result<(Vec<Object>, usize)>;
    /// The columns that `SELECT *` returns.
    fn columns(&mut self, object: &Object) -> Result<Vec<Column>>;
    /// The indexes of `object`, at most `max`, and how many there are.
    fn indexes(&mut self, object: &Object, max: usize) -> Result<(Vec<Index>, usize)>;
    /// The statements that define `object` and what belongs to it.
    fn sql(&mut self, object: &Object) -> Result<Vec<String>>;
    /// Up to `limit` rows from `offset` on.
    fn rows(&mut self, query: &Query, offset: u64, limit: u64) -> Result<Vec<Vec<Cell>>>;
    /// The number of rows, at most [`MAX_COUNT`] + 1.
    fn count(&mut self, query: &Query) -> Result<u64>;
    /// Runs the single statement `sql` and returns up to `limit` rows, or `None` without
    /// running it when it does not read data.
    fn run(&mut self, sql: &str, limit: usize) -> Result<Option<Output>>;
    fn stop(&self) -> Stop;
}

/// How a kind of database writes the parts of a query.
pub struct Dialect {
    /// The character around identifiers.
    pub quote: char,
    /// The value of the quoted column as it is returned.
    pub value: fn(&Column, &str) -> String,
    /// The condition that the quoted column matches the bound pattern.
    pub matches: fn(&str) -> String,
}

impl Dialect {
    /// `name` as a quoted SQL identifier.
    pub fn name(&self, name: &str) -> String {
        let q = self.quote;
        format!("{q}{}{q}", name.replace(q, &format!("{q}{q}")))
    }

    pub fn object(&self, object: &Object) -> String {
        if object.schema.is_empty() {
            self.name(&object.name)
        } else {
            format!("{}.{}", self.name(&object.schema), self.name(&object.name))
        }
    }

    /// The SQL after `FROM` without order and limit.
    fn source(&self, query: &Query) -> String {
        let mut sql = self.object(query.object);
        if query.pattern().is_some() {
            let terms: Vec<String> = (query.searched.iter())
                .map(|c| (self.matches)(&self.name(&c.name)))
                .collect();
            sql.push_str(&format!(" WHERE {}", terms.join(" OR ")));
        }
        sql
    }

    pub fn rows(&self, query: &Query, offset: u64, limit: u64) -> String {
        let columns: Vec<String> = (query.columns.iter())
            .map(|c| (self.value)(c, &self.name(&c.name)))
            .collect();
        let mut sql = format!("SELECT {} FROM {}", columns.join(", "), self.source(query));
        if let Some((column, descending)) = query.sort {
            let order = if descending { "DESC" } else { "ASC" };
            sql.push_str(&format!(" ORDER BY {} {order}", self.name(column)));
        }
        let max = i64::MAX as u64;
        sql.push_str(&format!(
            " LIMIT {} OFFSET {}",
            limit.min(max),
            offset.min(max)
        ));
        sql
    }

    pub fn count(&self, query: &Query) -> String {
        format!(
            "SELECT count(*) FROM (SELECT 1 FROM {} LIMIT {}) AS counted",
            self.source(query),
            MAX_COUNT + 1
        )
    }
}

/// `text` as a `LIKE` pattern that matches it anywhere, with `!` as the escape character.
fn pattern(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('%');
    for c in text.chars() {
        if matches!(c, '%' | '_' | '!') {
            out.push('!');
        }
        out.push(c);
    }
    out.push('%');
    out
}

/// `text` cut to `max` characters, the last of them an ellipsis when it was longer.
pub fn clip(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        None => text.to_owned(),
        Some(_) => {
            let end = text
                .char_indices()
                .nth(max - 1)
                .map_or(text.len(), |(i, _)| i);
            format!("{}…", &text[..end])
        }
    }
}

/// UTF-8 text cut to [`MAX_CELL`] characters.
pub fn text(bytes: &[u8]) -> Cell {
    // Each character takes at most 4 bytes, so the prefix holds more than MAX_CELL
    // characters whenever it is cut.
    let prefix = &bytes[..bytes.len().min(4 * (MAX_CELL + 1))];
    Cell::Text(clip(&String::from_utf8_lossy(prefix), MAX_CELL))
}

/// The message of `error` followed by those of its causes.
pub fn causes(error: &dyn Error) -> String {
    let mut out = error.to_string();
    let mut next = error.source();
    while let Some(cause) = next {
        let text = cause.to_string();
        if !out.contains(&text) {
            out.push_str(&format!(": {text}"));
        }
        next = cause.source();
    }
    out
}
