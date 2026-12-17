use std::collections::VecDeque;
use std::path::Path;
use std::sync::Mutex;

use php_rt::{Array, BoxFuture, Error, Key, Result, Value};
use rusqlite::types::{ToSqlOutput, ValueRef};

use crate::runtime::{HttpRequest, HttpResponse, Runtime, Write};

pub struct SqliteRuntime {
    connection: Mutex<rusqlite::Connection>,
    responses: Mutex<VecDeque<HttpResponse>>,
    recorded: Mutex<Vec<HttpRequest>>,
    config: serde_json::Value,
}

fn to_sql(value: &Value) -> ToSqlOutput<'static> {
    use rusqlite::types::Value as Sql;
    ToSqlOutput::Owned(match value {
        Value::Null => Sql::Null,
        Value::Bool(b) => Sql::Integer(i64::from(*b)),
        Value::Int(i) => Sql::Integer(*i),
        Value::Float(f) => Sql::Real(*f),
        other => Sql::Text(other.to_php_string()),
    })
}

fn from_sql(value: ValueRef) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => Value::Int(i),
        ValueRef::Real(f) => Value::Float(f),
        ValueRef::Text(t) => Value::Str(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => Value::Str(String::from_utf8_lossy(b).into_owned()),
    }
}

fn db_error(error: rusqlite::Error) -> Error {
    Error::of("Illuminate\\Database\\QueryException", error.to_string())
}

impl SqliteRuntime {
    pub fn open(path: &Path, config: serde_json::Value) -> Result<Self> {
        let connection = rusqlite::Connection::open(path).map_err(db_error)?;
        Ok(Self {
            connection: Mutex::new(connection),
            responses: Mutex::new(VecDeque::new()),
            recorded: Mutex::new(Vec::new()),
            config,
        })
    }

    pub fn queue(&self, responses: impl IntoIterator<Item = HttpResponse>) {
        let mut queue = self.responses.lock().expect("responses");
        queue.clear();
        queue.extend(responses);
    }

    pub fn take_recorded(&self) -> Vec<HttpRequest> {
        std::mem::take(&mut *self.recorded.lock().expect("recorded"))
    }

    fn run_select(&self, sql: &str, bindings: &[Value]) -> Result<Vec<Value>> {
        let connection = self.connection.lock().expect("sqlite");
        let mut statement = connection.prepare(sql).map_err(db_error)?;
        let names: Vec<String> = statement.column_names().into_iter().map(str::to_owned).collect();
        let params: Vec<ToSqlOutput> = bindings.iter().map(to_sql).collect();
        let mut rows = statement
            .query(rusqlite::params_from_iter(params.iter()))
            .map_err(db_error)?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().map_err(db_error)? {
            let mut record = Array::new();
            for (i, name) in names.iter().enumerate() {
                record.insert_key(Key::from_str(name), from_sql(row.get_ref(i).map_err(db_error)?));
            }
            out.push(Value::from(record));
        }
        Ok(out)
    }

    fn run_execute(&self, sql: &str, bindings: &[Value]) -> Result<Write> {
        let connection = self.connection.lock().expect("sqlite");
        let params: Vec<ToSqlOutput> = bindings.iter().map(to_sql).collect();
        let affected = connection
            .execute(sql, rusqlite::params_from_iter(params.iter()))
            .map_err(db_error)?;
        Ok(Write { affected: affected as u64, last_insert_id: connection.last_insert_rowid() })
    }
}

impl Runtime for SqliteRuntime {
    fn http(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse>> {
        Box::pin(async move {
            self.recorded.lock().expect("recorded").push(request.clone());
            self.responses.lock().expect("responses").pop_front().ok_or_else(|| {
                Error::of("OutOfBoundsException", "A request was made, but the response sequence is empty.")
            })
        })
    }

    fn select(&self, sql: String, bindings: Vec<Value>) -> BoxFuture<'_, Result<Vec<Value>>> {
        Box::pin(async move { self.run_select(&sql, &bindings) })
    }

    fn execute(&self, sql: String, bindings: Vec<Value>) -> BoxFuture<'_, Result<Write>> {
        Box::pin(async move { self.run_execute(&sql, &bindings) })
    }

    fn function<'a>(&'a self, name: &'a str, args: Vec<Value>) -> BoxFuture<'a, Option<Result<Value>>> {
        Box::pin(async move {
            match name {
                "config" => {
                    let key = args.first().map(Value::to_php_string).unwrap_or_default();
                    let found = key.split('.').try_fold(&self.config, |node, part| node.get(part));
                    Some(Ok(found.cloned().map(Value::from).unwrap_or_else(|| args.get(1).cloned().unwrap_or_default())))
                }
                "__" | "trans" => Some(Ok(args.first().cloned().unwrap_or_default())),
                "route" | "url" => {
                    let base = self.config.pointer("/app/url").and_then(|v| v.as_str()).unwrap_or("http://localhost");
                    Some(Ok(Value::Str(format!("{base}/{}", args.first().map(Value::to_php_string).unwrap_or_default()))))
                }
                _ => None,
            }
        })
    }
}
