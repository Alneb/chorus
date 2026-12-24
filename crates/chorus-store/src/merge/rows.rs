//! Rows of any table as JSON objects: read whole, put back, deleted by their key.

use serde_json::{Map, Value};
use sqlx::Row;

use super::corrupt;
use super::refs::known_table;
use crate::{Result, WriteTx};

/// A table's columns, as `pragma_table_info` sees them (generated columns are not listed, which
/// is right: they are never inserted).
#[derive(Debug, Clone)]
pub(super) struct Shape {
    pub(super) table: &'static str,
    pub(super) columns: Vec<(String, bool)>,
    /// Primary-key columns, or `["rowid"]`.
    pub(super) key: Vec<String>,
}

impl Shape {
    pub(super) fn is_blob(&self, column: &str) -> bool {
        self.columns.iter().any(|(c, b)| c == column && *b)
    }

    /// `json_object(...)` over the given columns, BLOBs as hex.
    fn json_of(&self, columns: &[String]) -> String {
        let parts: Vec<String> = columns
            .iter()
            .map(|c| if self.is_blob(c) { format!("'{c}', hex(\"{c}\")") } else { format!("'{c}', \"{c}\"") })
            .collect();
        format!("json_object({})", parts.join(", "))
    }

    pub(super) fn row_json(&self) -> String {
        let all: Vec<String> = self.columns.iter().map(|(c, _)| c.clone()).collect();
        self.json_of(&all)
    }

    pub(super) fn key_json(&self) -> String {
        self.json_of(&self.key)
    }

    /// `"a" = ? AND "b" = ?` over the key columns.
    pub(super) fn key_where(&self) -> String {
        self.key.iter().map(|c| format!("\"{c}\" = ?")).collect::<Vec<_>>().join(" AND ")
    }
}

/// SQL built here from the fixed lists of `refs.rs` (never from data): marked as audited for sqlx.
pub(super) fn audited(sql: String) -> sqlx::AssertSqlSafe<String> {
    sqlx::AssertSqlSafe(sql)
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    (0..s.len()).step_by(2).map(|i| s.get(i..i + 2).and_then(|b| u8::from_str_radix(b, 16).ok())).collect()
}

impl WriteTx {
    pub(super) async fn shape(&mut self, table: &'static str) -> Result<Shape> {
        let rows = sqlx::query("SELECT name, type, pk FROM pragma_table_info(?) ORDER BY cid")
            .bind(table)
            .fetch_all(self.conn())
            .await?;
        let mut columns = Vec::new();
        let mut pk: Vec<(i64, String)> = Vec::new();
        for row in rows {
            let name: String = row.try_get("name")?;
            let ty: String = row.try_get("type")?;
            let at: i64 = row.try_get("pk")?;
            if at > 0 {
                pk.push((at, name.clone()));
            }
            columns.push((name, ty.eq_ignore_ascii_case("BLOB")));
        }
        pk.sort();
        let key = if pk.is_empty() { vec!["rowid".to_owned()] } else { pk.into_iter().map(|(_, c)| c).collect() };
        Ok(Shape { table, columns, key })
    }

    pub(super) async fn fetch_objects(&mut self, sql: &str, binds: &[Value]) -> Result<Vec<Map<String, Value>>> {
        let mut q = sqlx::query(audited(sql.to_owned()));
        for b in binds {
            q = bind_value(q, b, false);
        }
        let mut out = Vec::new();
        for row in q.fetch_all(self.conn()).await? {
            let text: String = row.try_get(0)?;
            match serde_json::from_str::<Value>(&text) {
                Ok(Value::Object(m)) => out.push(m),
                _ => return Err(corrupt("event", &text)),
            }
        }
        Ok(out)
    }

    pub(super) async fn insert_row(&mut self, shape: &Shape, row: &Map<String, Value>) -> Result<()> {
        let cols: Vec<&String> = row.keys().filter(|k| shape.columns.iter().any(|(c, _)| c == *k)).collect();
        let sql = format!(
            "INSERT INTO \"{}\" ({}) VALUES ({})",
            shape.table,
            cols.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(", "),
            vec!["?"; cols.len()].join(", ")
        );
        let mut q = sqlx::query(audited(sql.clone()));
        for c in &cols {
            q = bind_value(q, &row[c.as_str()], shape.is_blob(c));
        }
        q.execute(self.conn()).await?;
        Ok(())
    }

    pub(super) async fn delete_rows(&mut self, table: &str, keys: &[Map<String, Value>]) -> Result<()> {
        let t = known_table(table).ok_or_else(|| corrupt("event", &table))?;
        let shape = self.shape(t).await?;
        let sql = format!("DELETE FROM \"{t}\" WHERE {}", shape.key_where());
        for k in keys {
            // A lock told with its event goes only while it is that event's: a person's later one stays.
            let of_event = k.get("event_id").filter(|_| t == "user_override");
            let only = if of_event.is_some() { " AND event_id IS ?" } else { "" };
            let mut q = sqlx::query(audited(format!("{sql}{only}")));
            for col in &shape.key {
                q = bind_value(q, k.get(col).unwrap_or(&Value::Null), shape.is_blob(col));
            }
            if let Some(event) = of_event {
                q = bind_value(q, event, false);
            }
            q.execute(self.conn()).await?;
        }
        Ok(())
    }
}

type Query<'q> = sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments>;

pub(super) fn bind_value<'q>(q: Query<'q>, v: &Value, blob: bool) -> Query<'q> {
    match v {
        Value::Null => q.bind(None::<i64>),
        Value::Bool(b) => q.bind(i64::from(*b)),
        Value::Number(n) => match n.as_i64() {
            Some(i) => q.bind(i),
            None => q.bind(n.as_f64().unwrap_or_default()),
        },
        Value::String(s) if blob => q.bind(hex_decode(s).unwrap_or_default()),
        Value::String(s) => q.bind(s.clone()),
        other => q.bind(other.to_string()),
    }
}
