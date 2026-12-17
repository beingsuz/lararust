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

impl SqliteRuntime {
    fn translate(&self, args: &[Value]) -> Value {
        let key = args.first().map(Value::to_php_string).unwrap_or_default();
        let found = self
            .config
            .pointer("/lang/json")
            .and_then(|json| json.get(&key))
            .and_then(|v| v.as_str())
            .map(str::to_owned)
            .or_else(|| {
                let mut parts = key.split('.');
                let group = parts.next()?;
                let mut node = self.config.pointer("/lang/groups")?.get(group)?;
                for part in parts {
                    node = node.get(part)?;
                }
                node.as_str().map(str::to_owned)
            });
        let Some(mut line) = found else { return Value::Str(key) };
        if let Some(Value::Array(replace)) = args.get(1) {
            let mut pairs: Vec<(String, String)> = replace.iter().map(|(k, v)| (k.to_string(), v.to_php_string())).collect();
            pairs.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
            for (name, value) in pairs {
                let mut capitalized = value.clone();
                if let Some(first) = capitalized.get(..1) {
                    capitalized = format!("{}{}", first.to_uppercase(), &value[1..]);
                }
                line = line
                    .replace(&format!(":{name}"), &value)
                    .replace(&format!(":{}", name.to_uppercase()), &value.to_uppercase())
                    .replace(&format!(":{}", {
                        let mut c = name.chars();
                        c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
                    }), &capitalized);
            }
        }
        Value::Str(line)
    }

    fn base_url(&self) -> String {
        self.config
            .pointer("/app/url")
            .and_then(|v| v.as_str())
            .unwrap_or("http://localhost")
            .trim_end_matches('/')
            .to_owned()
    }

    async fn route(&self, args: &[Value]) -> Result<Value> {
        let name = args.first().map(Value::to_php_string).unwrap_or_default();
        let Some(uri) = self.config.pointer(&format!("/routes/{}/uri", name.replace('~', "~0").replace('/', "~1"))).and_then(|v| v.as_str()) else {
            return Err(Error::of(
                "Symfony\\Component\\Routing\\Exception\\RouteNotFoundException",
                format!("Route [{name}] not defined."),
            ));
        };
        let params = match args.get(1) {
            Some(Value::Array(items)) => items.iter().map(|(k, v)| (k.clone(), v.clone())).collect::<Vec<_>>(),
            Some(Value::Null) | None => Vec::new(),
            Some(other) => vec![(Key::Int(0), other.clone())],
        };
        let mut positional = params.iter().filter(|(k, _)| matches!(k, Key::Int(_))).map(|(_, v)| v.clone()).collect::<std::collections::VecDeque<_>>();
        let mut used = Vec::new();
        let mut path = String::new();
        let mut rest = uri;
        while let Some(open) = rest.find('{') {
            path.push_str(&rest[..open]);
            let close = rest[open..].find('}').map_or(rest.len(), |c| open + c);
            let placeholder = &rest[open + 1..close];
            let optional = placeholder.ends_with('?');
            let key = placeholder.trim_end_matches('?');
            let named = params.iter().find(|(k, _)| k.to_string() == key).map(|(_, v)| v.clone());
            let value = match named {
                Some(v) => {
                    used.push(key.to_owned());
                    Some(v)
                }
                None => positional.pop_front(),
            };
            match value {
                Some(v) => path.push_str(&self.route_segment(&v).await?),
                None if optional => {
                    if path.ends_with('/') {
                        path.pop();
                    }
                }
                None => {
                    return Err(Error::of(
                        "Illuminate\\Routing\\Exceptions\\UrlGenerationException",
                        format!("Missing required parameter for [Route: {name}] [URI: {uri}] [Missing parameter: {key}]."),
                    ));
                }
            }
            rest = rest.get(close + 1..).unwrap_or("");
        }
        path.push_str(rest);
        let extra: Vec<(Key, Value)> = params
            .into_iter()
            .filter(|(k, _)| matches!(k, Key::Str(s) if !used.contains(s)))
            .collect();
        let mut url = format!("{}/{}", self.base_url(), path.trim_start_matches('/'));
        let mut query = String::new();
        if !extra.is_empty() {
            query = php_rt::builtins::http_build_query(&[Value::from(Array::from_pairs(extra))])?.to_php_string();
        }
        let mut numeric = Vec::new();
        for value in positional {
            numeric.push(self.route_key_text(&value).await?);
        }
        if !numeric.is_empty() {
            query.push('&');
            query.push_str(&numeric.join("&"));
        }
        let query = query.trim_matches('&');
        if !query.is_empty() {
            url.push('?');
            url.push_str(query);
        }
        Ok(Value::Str(url))
    }

    async fn route_key_text(&self, value: &Value) -> Result<String> {
        Ok(match value {
            Value::Object(_) => value.call("getRouteKey", vec![]).await?.to_php_string(),
            other => other.to_php_string(),
        })
    }

    async fn route_segment(&self, value: &Value) -> Result<String> {
        let raw = self.route_key_text(value).await?;
        Ok(php_rt::builtins::rawurlencode(&[Value::Str(raw)])?.to_php_string())
    }
}

impl Runtime for SqliteRuntime {
    fn http(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse>> {
        Box::pin(async move {
            let response = self.responses.lock().expect("responses").pop_front().ok_or_else(|| {
                Error::of("OutOfBoundsException", "A request was made, but the response sequence is empty.")
            })?;
            self.recorded.lock().expect("recorded").push(request.clone());
            Ok(response)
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
                "__" | "trans" => Some(Ok(self.translate(&args))),
                "route" => Some(self.route(&args).await),
                "__route_has" => {
                    let name = args.first().map(Value::to_php_string).unwrap_or_default();
                    let exists = self.config.get("routes").and_then(|r| r.get(&name)).is_some();
                    Some(Ok(Value::Bool(exists)))
                }
                "url" => {
                    let base = self.base_url();
                    let path = args.first().map(Value::to_php_string).unwrap_or_default();
                    Some(Ok(Value::Str(if path.starts_with("http://") || path.starts_with("https://") {
                        path
                    } else {
                        format!("{base}/{}", path.trim_start_matches('/'))
                    })))
                }
                _ => None,
            }
        })
    }
}
