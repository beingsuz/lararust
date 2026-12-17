use std::sync::{Arc, Mutex, Weak};

use php_rt::{BoxFuture, Error, Object, ObjectRef, Result, Value, arg};

use crate::runtime::{HttpRequest, HttpResponse, runtime};

const FACADES: &[&str] = &["Illuminate\\Support\\Facades\\Http", "Http", "Illuminate\\Http\\Client\\Factory"];

#[derive(Clone)]
struct Pending {
    headers: Vec<(String, String)>,
    base_url: String,
    format: &'static str,
    verify: bool,
    timeout: Option<f64>,
    retries: i64,
    retry_throw: bool,
    query: Value,
}

impl Default for Pending {
    fn default() -> Self {
        Self {
            headers: Vec::new(),
            base_url: String::new(),
            format: "json",
            verify: true,
            timeout: Some(30.0),
            retries: 1,
            retry_throw: true,
            query: Value::Null,
        }
    }
}

pub struct PendingRequest {
    me: Weak<Self>,
    state: Mutex<Pending>,
}

fn set_header(headers: &mut Vec<(String, String)>, name: &str, value: String) {
    headers.retain(|(k, _)| !k.eq_ignore_ascii_case(name));
    headers.push((name.to_owned(), value));
}

fn query_string(data: &Value) -> Result<String> {
    php_rt::builtins::http_build_query(&[data.clone()]).map(|v| v.to_php_string())
}

impl PendingRequest {
    pub fn create() -> Value {
        Value::Object(ObjectRef(Arc::new_cyclic(|me| Self { me: me.clone(), state: Mutex::new(Pending::default()) })))
    }

    fn this(&self) -> Value {
        Value::Object(ObjectRef(self.me.upgrade().expect("request alive")))
    }

    fn modify(&self, change: impl FnOnce(&mut Pending)) -> Result<Value> {
        change(&mut self.state.lock().expect("pending"));
        Ok(self.this())
    }

    fn url(&self, pending: &Pending, url: &str) -> String {
        if pending.base_url.is_empty() || url.starts_with("http://") || url.starts_with("https://") {
            return url.to_owned();
        }
        format!("{}/{}", pending.base_url.trim_end_matches('/'), url.trim_start_matches('/'))
            .trim_start_matches('/')
            .to_owned()
    }

    async fn send(&self, method: &str, url: &str, data: Value) -> Result<Value> {
        let pending = self.state.lock().expect("pending").clone();
        let mut url = self.url(&pending, url);
        let mut headers = pending.headers.clone();
        let mut body = None;
        let mut query = pending.query.clone();
        if method == "GET" || method == "HEAD" {
            if !data.is_null() {
                query = if query.is_null() { data } else { query.add(&data)? };
            }
        } else if !data.is_null() {
            match pending.format {
                "form" => {
                    set_header(&mut headers, "Content-Type", "application/x-www-form-urlencoded".into());
                    body = Some(query_string(&data)?);
                }
                "body" => body = Some(data.to_php_string()),
                _ => {
                    set_header(&mut headers, "Content-Type", "application/json".into());
                    body = Some(php_rt::builtins::json_encode(&[data])?.to_php_string());
                }
            }
        }
        if !query.is_null() && query.as_array().is_some_and(|q| !q.is_empty()) {
            let separator = if url.contains('?') { '&' } else { '?' };
            url = format!("{url}{separator}{}", query_string(&query)?);
        }
        let request = HttpRequest {
            method: method.to_owned(),
            url,
            headers,
            body,
            verify_tls: pending.verify,
            timeout_secs: pending.timeout,
        };
        let attempts = pending.retries.max(1);
        let mut last = None;
        for attempt in 1..=attempts {
            match runtime()?.http(request.clone()).await {
                Ok(response) if response.status < 400 || attempt == attempts => {
                    last = Some(Ok(response));
                    break;
                }
                Ok(response) => last = Some(Ok(response)),
                Err(error) if attempt == attempts => last = Some(Err(error)),
                Err(error) => last = Some(Err(error)),
            }
        }
        let response = last.unwrap_or_else(|| Err(Error::of("Illuminate\\Http\\Client\\ConnectionException", "no attempt")))?;
        let response = ResponseObject::wrap(response);
        if attempts > 1 && pending.retry_throw && response.call("failed", vec![]).await?.truthy() {
            return response.call("throw", vec![]).await;
        }
        Ok(response)
    }

    async fn dispatch(&self, method: &str, args: Vec<Value>) -> Result<Value> {
        match method {
            "withheaders" => self.modify(|p| {
                for (k, v) in arg(&args, 0).iter() {
                    set_header(&mut p.headers, &k.to_php_string(), v.to_php_string());
                }
            }),
            "withheader" => self.modify(|p| set_header(&mut p.headers, &arg(&args, 0).to_php_string(), arg(&args, 1).to_php_string())),
            "withtoken" => self.modify(|p| {
                let kind = if args.len() > 1 { arg(&args, 1).to_php_string() } else { "Bearer".into() };
                set_header(&mut p.headers, "Authorization", format!("{kind} {}", arg(&args, 0).to_php_string()).trim().to_owned());
            }),
            "withbasicauth" => {
                let credentials = format!("{}:{}", arg(&args, 0).to_php_string(), arg(&args, 1).to_php_string());
                let encoded = php_rt::builtins::base64_encode(&[Value::from(credentials)])?.to_php_string();
                self.modify(|p| set_header(&mut p.headers, "Authorization", format!("Basic {encoded}")))
            }
            "withuseragent" => self.modify(|p| set_header(&mut p.headers, "User-Agent", arg(&args, 0).to_php_string())),
            "accept" => self.modify(|p| set_header(&mut p.headers, "Accept", arg(&args, 0).to_php_string())),
            "acceptjson" => self.modify(|p| set_header(&mut p.headers, "Accept", "application/json".into())),
            "contenttype" => self.modify(|p| set_header(&mut p.headers, "Content-Type", arg(&args, 0).to_php_string())),
            "withoutverifying" => self.modify(|p| p.verify = false),
            "asform" => self.modify(|p| p.format = "form"),
            "asjson" => self.modify(|p| p.format = "json"),
            "asmultipart" => self.modify(|p| p.format = "multipart"),
            "withbody" => {
                let content_type = if args.len() > 1 { arg(&args, 1).to_php_string() } else { "application/json".into() };
                self.modify(|p| {
                    p.format = "body";
                    set_header(&mut p.headers, "Content-Type", content_type);
                })?;
                Ok(self.this())
            }
            "timeout" | "connecttimeout" => self.modify(|p| p.timeout = Some(arg(&args, 0).to_float())),
            "retry" => self.modify(|p| {
                p.retries = arg(&args, 0).to_int();
                p.retry_throw = args.get(3).is_none_or(Value::truthy);
            }),
            "baseurl" => self.modify(|p| p.base_url = arg(&args, 0).to_php_string()),
            "withqueryparameters" => self.modify(|p| p.query = arg(&args, 0)),
            "withoptions" | "withmiddleware" | "beforesending" | "throw" | "throwif" => Ok(self.this()),
            "get" | "head" | "delete" | "post" | "put" | "patch" => {
                let url = arg(&args, 0).to_php_string();
                self.send(&method.to_ascii_uppercase(), &url, arg(&args, 1)).await
            }
            "send" => {
                let options = arg(&args, 2);
                let data = options.index("json").coalesce(|| options.index("form_params")).coalesce(|| options.index("query"));
                self.send(&arg(&args, 0).to_php_string().to_ascii_uppercase(), &arg(&args, 1).to_php_string(), data).await
            }
            other => Err(Error::of(
                "BadMethodCallException",
                format!("Method Illuminate\\Http\\Client\\PendingRequest::{other} does not exist."),
            )),
        }
    }
}

impl Object for PendingRequest {
    fn class(&self) -> &str {
        "Illuminate\\Http\\Client\\PendingRequest"
    }

    fn call<'a>(&'a self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move { self.dispatch(&method.to_ascii_lowercase(), args).await })
    }
}

pub struct ResponseObject {
    me: Weak<Self>,
    response: HttpResponse,
}

impl ResponseObject {
    pub fn wrap(response: HttpResponse) -> Value {
        Value::Object(ObjectRef(Arc::new_cyclic(|me| Self { me: me.clone(), response })))
    }

    fn this(&self) -> Value {
        Value::Object(ObjectRef(self.me.upgrade().expect("response alive")))
    }

    fn decoded(&self) -> Value {
        serde_json::from_str::<serde_json::Value>(&self.response.body)
            .map(Value::from)
            .unwrap_or(Value::Null)
    }

    fn failed(&self) -> bool {
        self.response.status >= 400
    }

    fn header(&self, name: &str) -> Value {
        self.response
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| Value::from(v.clone()))
            .unwrap_or_else(|| Value::from(""))
    }

    fn request_exception(&self) -> Error {
        let summary: String = self.response.body.chars().take(120).collect();
        let ellipsis = if self.response.body.chars().count() > 120 { " (truncated...)" } else { "" };
        let reason = reason_phrase(self.response.status);
        Error::of(
            "Illuminate\\Http\\Client\\RequestException",
            format!("HTTP request returned status code {} {reason}:\n{summary}{ellipsis}\n", self.response.status),
        )
    }

    async fn dispatch(&self, method: &str, args: Vec<Value>) -> Result<Value> {
        let status = self.response.status;
        Ok(match method {
            "status" => Value::Int(i64::from(status)),
            "body" => Value::Str(self.response.body.clone()),
            "json" => {
                let decoded = self.decoded();
                match args.first() {
                    Some(key) if !key.is_null() => {
                        laravel_rt::function("data_get", vec![decoded, key.clone(), arg(&args, 1)])
                            .await
                            .unwrap_or(Ok(Value::Null))?
                    }
                    _ => decoded,
                }
            }
            "object" => php_rt::builtins::json_decode(&[Value::Str(self.response.body.clone())])?,
            "collect" => {
                let data = Box::pin(self.dispatch("json", args)).await?;
                laravel_rt::collection(data)
            }
            "successful" => Value::Bool((200..300).contains(&status)),
            "ok" => Value::Bool(status == 200),
            "created" => Value::Bool(status == 201),
            "accepted" => Value::Bool(status == 202),
            "nocontent" => Value::Bool(status == 204),
            "notfound" => Value::Bool(status == 404),
            "unauthorized" => Value::Bool(status == 401),
            "forbidden" => Value::Bool(status == 403),
            "redirect" => Value::Bool((300..400).contains(&status)),
            "failed" => Value::Bool(self.failed()),
            "clienterror" => Value::Bool((400..500).contains(&status)),
            "servererror" => Value::Bool(status >= 500),
            "header" => self.header(&arg(&args, 0).to_php_string()),
            "headers" => Value::array(
                self.response
                    .headers
                    .iter()
                    .map(|(k, v)| (Some(Value::from(k.clone())), Value::from(vec![Value::from(v.clone())]))),
            ),
            "throw" => {
                if self.failed() {
                    return Err(self.request_exception());
                }
                self.this()
            }
            "throwif" => {
                if arg(&args, 0).truthy() && self.failed() {
                    return Err(self.request_exception());
                }
                self.this()
            }
            "tostring" | "__tostring" => Value::Str(self.response.body.clone()),
            other => {
                return Err(Error::of(
                    "BadMethodCallException",
                    format!("Method Illuminate\\Http\\Client\\Response::{other} does not exist."),
                ));
            }
        })
    }
}

impl Object for ResponseObject {
    fn class(&self) -> &str {
        "Illuminate\\Http\\Client\\Response"
    }

    fn get(&self, name: &str) -> Value {
        self.decoded().index(name)
    }

    fn call<'a>(&'a self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move { self.dispatch(&method.to_ascii_lowercase(), args).await })
    }

    fn to_string(&self) -> Option<String> {
        Some(self.response.body.clone())
    }
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        400 => "Bad Request",
        401 => "Unauthorized",
        402 => "Payment Required",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        422 => "Unprocessable Content",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "",
    }
}

pub async fn static_call(class: &str, method: &str, args: Vec<Value>) -> Option<Result<Value>> {
    if !FACADES.iter().any(|f| f.eq_ignore_ascii_case(class)) {
        return None;
    }
    let pending = PendingRequest::create();
    Some(pending.call(method, args).await)
}
