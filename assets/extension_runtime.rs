use std::sync::Arc;
use std::time::Duration;

use laravel::db::{AssertSqlSafe, Row};
use laravel::http::client::{self, reqwest};
use paymenter_ext::php_rt::{self, Array, BoxFuture, Error, Key, Value};
use paymenter_ext::{HttpRequest, HttpResponse, Runtime, Write};

const MODELS: &str = include_str!("../.lararust/models.json");

pub struct LaravelRuntime;

fn db_error(error: impl std::fmt::Display) -> Error {
    Error::of("Illuminate\\Database\\QueryException", error.to_string())
}

fn binding(value: &Value) -> laravel::db::Value<'static> {
    use laravel::db::Value as Db;
    match value {
        Value::Null => Db::Text(None),
        Value::Bool(b) => Db::Boolean(Some(*b)),
        Value::Int(i) => Db::BigInteger(Some(*i)),
        Value::Float(f) => Db::Double(Some(*f)),
        other => Db::Text(Some(other.to_php_string().into())),
    }
}

fn column(row: &Row, index: usize) -> Value {
    if let Ok(v) = row.try_get::<Option<i64>>(index) {
        return v.map_or(Value::Null, Value::Int);
    }
    if let Ok(v) = row.try_get::<Option<f64>>(index) {
        return v.map_or(Value::Null, Value::Float);
    }
    if let Ok(v) = row.try_get::<Option<String>>(index) {
        return v.map_or(Value::Null, Value::Str);
    }
    if let Ok(v) = row.try_get::<Option<laravel::time::civil::DateTime>>(index) {
        return v.map_or(Value::Null, |d| Value::Str(d.strftime("%Y-%m-%d %H:%M:%S").to_string()));
    }
    if let Ok(v) = row.try_get::<Option<laravel::numeric::Decimal>>(index) {
        return v.map_or(Value::Null, |d| Value::Str(d.to_string()));
    }
    Value::Null
}

fn row_value(row: &Row) -> Value {
    let mut out = Array::new();
    for (index, name) in row.column_names().into_iter().enumerate() {
        out.insert_key(Key::from_str(name), column(row, index));
    }
    Value::from(out)
}

fn query(sql: String, bindings: &[Value]) -> laravel::Result<laravel::db::Query<'static>> {
    let connection = laravel::db::manager().default_connection()?;
    let mut query = connection.query(AssertSqlSafe(sql));
    for value in bindings {
        query = query.bind(binding(value));
    }
    Ok(query)
}

impl Runtime for LaravelRuntime {
    fn http(&self, request: HttpRequest) -> BoxFuture<'_, php_rt::Result<HttpResponse>> {
        Box::pin(async move {
            let method = reqwest::Method::from_bytes(request.method.as_bytes())
                .map_err(|e| Error::of("InvalidArgumentException", e.to_string()))?;
            let mut pending = client::request(method, request.url.clone());
            let mut content_type = None;
            for (name, value) in &request.headers {
                if name.eq_ignore_ascii_case("content-type") {
                    content_type = Some(value.clone());
                } else {
                    pending = pending.header(name, value);
                }
            }
            if let Some(body) = request.body {
                pending = pending.body(body, content_type.unwrap_or_else(|| "application/json".into()));
            }
            if let Some(seconds) = request.timeout_secs {
                pending = pending.timeout(laravel::time::ExactDuration::from(Duration::from_secs_f64(seconds)));
            }
            if !request.verify_tls {
                pending = pending.configure_transport(|transport| transport.danger_accept_invalid_certs(true));
            }
            let response = pending
                .send()
                .await
                .map_err(|e| Error::of("Illuminate\\Http\\Client\\ConnectionException", e.to_string()))?;
            Ok(HttpResponse {
                status: response.status().as_u16(),
                headers: response
                    .headers()
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or_default().to_owned()))
                    .collect(),
                body: response.text().into_owned(),
            })
        })
    }

    fn select(&self, sql: String, bindings: Vec<Value>) -> BoxFuture<'_, php_rt::Result<Vec<Value>>> {
        Box::pin(async move {
            let rows = query(sql, &bindings).map_err(db_error)?.select().await.map_err(db_error)?;
            Ok(rows.iter().map(row_value).collect())
        })
    }

    fn execute(&self, sql: String, bindings: Vec<Value>) -> BoxFuture<'_, php_rt::Result<Write>> {
        Box::pin(async move {
            let is_insert = sql.trim_start().to_ascii_lowercase().starts_with("insert");
            let built = query(sql, &bindings).map_err(db_error)?;
            if is_insert {
                let result = built.insert().await.map_err(db_error)?;
                let id = result.last_insert_id().map_err(db_error)?.unwrap_or_default();
                Ok(Write { affected: result.rows_affected(), last_insert_id: id })
            } else {
                let affected = built.update().await.map_err(db_error)?;
                Ok(Write { affected, last_insert_id: 0 })
            }
        })
    }

    fn function<'a>(&'a self, name: &'a str, args: Vec<Value>) -> BoxFuture<'a, Option<php_rt::Result<Value>>> {
        Box::pin(async move {
            match name {
                "config" => {
                    let key = args.first().map(Value::to_php_string).unwrap_or_default();
                    let value = match key.as_str() {
                        "app.url" => std::env::var("APP_URL").ok().map(Value::Str),
                        "app.name" => std::env::var("APP_NAME").ok().map(Value::Str),
                        _ => None,
                    };
                    Some(Ok(value.unwrap_or_else(|| args.get(1).cloned().unwrap_or_default())))
                }
                "__" | "trans" => Some(Ok(args.first().cloned().unwrap_or_default())),
                _ => None,
            }
        })
    }
}

pub fn boot() {
    let models: serde_json::Value = serde_json::from_str(MODELS).unwrap_or_default();
    paymenter_ext::orm::meta::install(&models);
    paymenter_ext::install(Arc::new(LaravelRuntime));
    extension_registry::register_all();
}
