use std::sync::Arc;

use php_rt::{Array, BoxFuture, Key, Object, ObjectRef, Result, Value, arg};

pub struct Request {
    method: String,
    uri: String,
    params: Array,
    query: Array,
    content: String,
    headers: Vec<(String, String)>,
}

pub struct Bag {
    items: Value,
}

fn text(spec: &Value, key: &str) -> String {
    spec.index(key).to_php_string()
}

fn array_of(value: Value) -> Array {
    match value {
        Value::Array(a) => (*a).clone(),
        _ => Array::new(),
    }
}

impl Request {
    pub fn create(spec: &Value) -> Value {
        let method = if spec.index("method").is_null() { "POST".to_owned() } else { text(spec, "method").to_ascii_uppercase() };
        let json = spec.index("json");
        let content = if !spec.index("content").is_null() {
            text(spec, "content")
        } else if !json.is_null() {
            php_rt::builtins::json_encode(&[json.clone()]).map(|v| v.to_php_string()).unwrap_or_default()
        } else {
            String::new()
        };
        let mut headers: Vec<(String, String)> =
            array_of(spec.index("headers")).iter().map(|(k, v)| (k.to_string().to_ascii_lowercase(), v.to_php_string())).collect();
        if !json.is_null() && !headers.iter().any(|(k, _)| k == "content-type") {
            headers.push(("content-type".into(), "application/json".into()));
        }
        Value::Object(ObjectRef(Arc::new(Self {
            method,
            uri: if spec.index("uri").is_null() { "/".into() } else { text(spec, "uri") },
            params: array_of(spec.index("params")),
            query: array_of(spec.index("query")),
            content,
            headers,
        })))
    }

    fn header_value(&self, name: &str) -> Option<&str> {
        let lower = name.to_ascii_lowercase();
        self.headers.iter().find(|(k, _)| *k == lower).map(|(_, v)| v.as_str())
    }

    fn is_json(&self) -> bool {
        self.header_value("content-type").is_some_and(|t| t.contains("/json") || t.contains("+json"))
    }

    fn decoded_json(&self) -> Value {
        php_rt::builtins::json_decode(&[Value::Str(self.content.clone()), Value::Bool(true)]).unwrap_or(Value::Null)
    }

    fn input_all(&self) -> Value {
        let source = if self.is_json() {
            match self.decoded_json() {
                Value::Array(a) => (*a).clone(),
                _ => Array::new(),
            }
        } else if self.method == "GET" || self.method == "HEAD" {
            self.query.clone()
        } else {
            self.params.clone()
        };
        let mut merged = source;
        for (k, v) in self.query.iter() {
            if merged.get_key(k).is_none() {
                merged.insert_key(k.clone(), v.clone());
            }
        }
        Value::from(merged)
    }
}

async fn data_get(target: Value, key: Value, default: Value) -> Result<Value> {
    laravel_rt::function("data_get", vec![target, key, default]).await.unwrap_or(Ok(Value::Null))
}

impl Object for Request {
    fn class(&self) -> &str {
        "Illuminate\\Http\\Request"
    }

    fn get(&self, name: &str) -> Value {
        self.input_all().index(name)
    }

    fn call<'a>(&'a self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            match method.to_ascii_lowercase().as_str() {
                "input" | "get" => {
                    if args.is_empty() || arg(&args, 0).is_null() {
                        return Ok(self.input_all());
                    }
                    data_get(self.input_all(), arg(&args, 0), arg(&args, 1)).await
                }
                "all" => Ok(self.input_all()),
                "has" => {
                    let all = self.input_all();
                    let keys: Vec<Value> = match arg(&args, 0) {
                        Value::Array(list) => list.values().cloned().collect(),
                        other => vec![other],
                    };
                    Ok(Value::Bool(keys.iter().all(|k| all.as_array().is_some_and(|a| a.contains_key(k)))))
                }
                "getcontent" => Ok(Value::Str(self.content.clone())),
                "header" => match arg(&args, 0) {
                    Value::Null => {
                        let mut out = Array::new();
                        for (k, v) in &self.headers {
                            out.insert_key(Key::from_str(k), Value::from(vec![Value::from(v.clone())]));
                        }
                        Ok(Value::from(out))
                    }
                    key => Ok(match self.header_value(&key.to_php_string()) {
                        Some(v) => Value::Str(v.to_owned()),
                        None => arg(&args, 1),
                    }),
                },
                "json" => {
                    let decoded = self.decoded_json();
                    match arg(&args, 0) {
                        Value::Null => Ok(Value::Object(ObjectRef(Arc::new(Bag { items: decoded })))),
                        key => data_get(decoded, key, arg(&args, 1)).await,
                    }
                }
                "isjson" => Ok(Value::Bool(self.is_json())),
                "method" | "getmethod" => Ok(Value::Str(self.method.clone())),
                "path" => Ok(Value::Str(self.uri.trim_matches('/').to_owned())),
                _ => Err(php_rt::Error::of(
                    "BadMethodCallException",
                    format!("Method Illuminate\\Http\\Request::{method} does not exist."),
                )),
            }
        })
    }
}

impl Object for Bag {
    fn class(&self) -> &str {
        "Symfony\\Component\\HttpFoundation\\InputBag"
    }

    fn call<'a>(&'a self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            match method.to_ascii_lowercase().as_str() {
                "all" => match arg(&args, 0) {
                    Value::Null => Ok(if self.items.is_null() { Value::from(Array::new()) } else { self.items.clone() }),
                    key => data_get(self.items.clone(), key, Value::Null).await,
                },
                "get" => data_get(self.items.clone(), arg(&args, 0), arg(&args, 1)).await,
                "has" => Ok(Value::Bool(!self.items.index(&arg(&args, 0).to_php_string()).is_null())),
                _ => Err(php_rt::Error::of(
                    "BadMethodCallException",
                    format!("Call to undefined method Symfony\\Component\\HttpFoundation\\InputBag::{method}()"),
                )),
            }
        })
    }
}
