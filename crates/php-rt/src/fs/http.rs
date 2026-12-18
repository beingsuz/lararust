use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;

use super::stream::{self, Stream};
use super::warning;
use crate::net::conn::{self, ConnectOptions, Proxy};
use crate::net::tls::TlsSettings;
use crate::net::wire::{self, Body, BodyError, Head, HeadError};
use crate::net::{Kind, NetError, Url};
use crate::{Array, Error, Result, Value};

static CONTEXTS: LazyLock<Mutex<HashMap<u64, (Array, Array)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static DEFAULT: LazyLock<Value> = LazyLock::new(stream::context);

thread_local! {
    static LAST_HEADERS: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

fn contexts() -> std::sync::MutexGuard<'static, HashMap<u64, (Array, Array)>> {
    CONTEXTS.lock().unwrap_or_else(|p| p.into_inner())
}

fn context_id(func: &str, value: Option<&Value>, name: &str, at: usize) -> Result<u64> {
    match value {
        Some(v) if stream::resource_kind(v).is_some() => Ok(stream::resource_id(v).unwrap_or(0)),
        other => Err(Error::type_error(format!(
            "{func}(): Argument #{at} (${name}) must be of type resource, {} given",
            other.map(super::args::given).unwrap_or_else(|| "null".into())
        ))),
    }
}

fn as_array(value: Option<&Value>) -> Array {
    match value {
        Some(Value::Array(a)) => (**a).clone(),
        _ => Array::new(),
    }
}

fn merge(target: &mut Array, options: &Array) {
    for (wrapper, values) in options.iter() {
        let Value::Array(values) = values else { continue };
        let key = Value::from(wrapper.clone());
        let mut current = match target.get(&key) {
            Some(Value::Array(a)) => (**a).clone(),
            _ => Array::new(),
        };
        for (k, v) in values.iter() {
            current.insert(Value::from(k.clone()), v.clone());
        }
        target.insert(key, Value::from(current));
    }
}

pub fn options_of(context: Option<&Value>) -> Array {
    let id = match context {
        Some(v) if stream::resource_kind(v).is_some() => stream::resource_id(v).unwrap_or(0),
        _ => stream::resource_id(&DEFAULT).unwrap_or(0),
    };
    contexts().get(&id).map(|(o, _)| o.clone()).unwrap_or_default()
}

pub fn stream_context_create(args: &[Value]) -> Result<Value> {
    let context = stream::context();
    let id = stream::resource_id(&context).unwrap_or(0);
    let mut options = Array::new();
    merge(&mut options, &as_array(args.first()));
    contexts().insert(id, (options, as_array(args.get(1))));
    Ok(context)
}

pub fn stream_context_get_options(args: &[Value]) -> Result<Value> {
    let id = context_id("stream_context_get_options", args.first(), "stream_or_context", 1)?;
    Ok(Value::from(contexts().get(&id).map(|(o, _)| o.clone()).unwrap_or_default()))
}

pub fn stream_context_set_option(args: &[Value]) -> Result<Value> {
    let id = context_id("stream_context_set_option", args.first(), "context", 1)?;
    let mut table = contexts();
    let entry = table.entry(id).or_default();
    match args.get(1) {
        Some(Value::Array(options)) => merge(&mut entry.0, options),
        Some(wrapper) => {
            let mut inner = Array::new();
            inner.insert(args.get(2).cloned().unwrap_or_default(), args.get(3).cloned().unwrap_or_default());
            let mut outer = Array::new();
            outer.insert(wrapper.clone(), Value::from(inner));
            merge(&mut entry.0, &outer);
        }
        None => {}
    }
    Ok(Value::Bool(true))
}

pub fn stream_context_get_params(args: &[Value]) -> Result<Value> {
    let id = context_id("stream_context_get_params", args.first(), "context", 1)?;
    let (options, params) = contexts().get(&id).cloned().unwrap_or_default();
    let mut out = params;
    out.insert(Value::from("options"), Value::from(options));
    Ok(Value::from(out))
}

pub fn stream_context_set_params(args: &[Value]) -> Result<Value> {
    let id = context_id("stream_context_set_params", args.first(), "context", 1)?;
    let params = as_array(args.get(1));
    let mut table = contexts();
    let entry = table.entry(id).or_default();
    for (k, v) in params.iter() {
        if matches!(k, crate::Key::Str(s) if s.as_str() == "options") {
            if let Value::Array(o) = v {
                merge(&mut entry.0, o);
            }
            continue;
        }
        entry.1.insert(Value::from(k.clone()), v.clone());
    }
    Ok(Value::Bool(true))
}

pub fn stream_context_get_default(args: &[Value]) -> Result<Value> {
    let id = stream::resource_id(&DEFAULT).unwrap_or(0);
    if let Some(Value::Array(options)) = args.first() {
        merge(&mut contexts().entry(id).or_default().0, options);
    }
    Ok(DEFAULT.clone())
}

pub fn stream_context_set_default(args: &[Value]) -> Result<Value> {
    let id = stream::resource_id(&DEFAULT).unwrap_or(0);
    merge(&mut contexts().entry(id).or_default().0, &as_array(args.first()));
    Ok(DEFAULT.clone())
}

pub fn http_get_last_response_headers(_: &[Value]) -> Result<Value> {
    Ok(LAST_HEADERS.with(|h| match &*h.borrow() {
        Some(lines) => Value::from(lines.iter().map(|l| Value::Str(l.clone())).collect::<Vec<_>>()),
        None => Value::Null,
    }))
}

pub fn http_clear_last_response_headers(_: &[Value]) -> Result<Value> {
    LAST_HEADERS.with(|h| *h.borrow_mut() = None);
    Ok(Value::Null)
}

fn set_last(lines: Option<Vec<String>>) {
    LAST_HEADERS.with(|h| *h.borrow_mut() = lines);
}

struct Settings {
    method: String,
    headers: Vec<String>,
    content: Option<Vec<u8>>,
    timeout: Duration,
    follow: bool,
    max_redirects: i64,
    ignore_errors: bool,
    version: String,
    user_agent: Option<String>,
    proxy: Option<String>,
    tls: TlsSettings,
}

fn opt<'a>(options: &'a Array, wrapper: &str, key: &str) -> Option<&'a Value> {
    match options.get(&Value::from(wrapper)) {
        Some(Value::Array(a)) => a.get(&Value::from(key)),
        _ => None,
    }
}

fn header_lines(value: &Value) -> Vec<String> {
    let raw: Vec<String> = match value {
        Value::Array(items) => items.values().map(Value::to_php_string).collect(),
        other => other.to_php_string().split('\n').map(str::to_owned).collect(),
    };
    raw.into_iter().map(|l| l.trim_end_matches(['\r', '\n']).to_owned()).filter(|l| !l.trim().is_empty()).collect()
}

fn settings(options: &Array) -> Settings {
    let http = |key: &str| opt(options, "http", key);
    let ssl = |key: &str| opt(options, "ssl", key);
    let timeout = http("timeout").map(Value::to_float).filter(|t| *t > 0.0).unwrap_or(60.0);
    let protocol = http("protocol_version").map(Value::to_float).unwrap_or(1.1);
    let verify_peer = ssl("verify_peer").is_none_or(Value::truthy) && !ssl("allow_self_signed").is_some_and(Value::truthy);
    Settings {
        method: http("method").map(Value::to_php_string).filter(|m| !m.is_empty()).unwrap_or_else(|| "GET".into()),
        headers: http("header").map(header_lines).unwrap_or_default(),
        content: http("content").map(|c| crate::bytes::into_bytes(c.to_php_string())).filter(|c| !c.is_empty()),
        timeout: Duration::from_secs_f64(timeout.min(1e9)),
        follow: http("follow_location").is_none_or(Value::truthy),
        max_redirects: http("max_redirects").map(Value::to_int).unwrap_or(20),
        ignore_errors: http("ignore_errors").is_some_and(Value::truthy),
        version: if protocol >= 1.05 { "1.1".into() } else { "1.0".into() },
        user_agent: http("user_agent").map(Value::to_php_string).filter(|u| !u.is_empty()),
        proxy: http("proxy").map(Value::to_php_string).filter(|p| !p.is_empty()),
        tls: TlsSettings {
            verify_peer,
            verify_host: ssl("verify_peer_name").is_none_or(Value::truthy),
            ca_file: ssl("cafile").map(Value::to_php_string).filter(|s| !s.is_empty()),
            ca_path: ssl("capath").map(Value::to_php_string).filter(|s| !s.is_empty()),
            cert: ssl("local_cert").map(Value::to_php_string).filter(|s| !s.is_empty()),
            key: ssl("local_pk").map(Value::to_php_string).filter(|s| !s.is_empty()),
        },
    }
}

fn ignore_errors_option() -> Array {
    let mut http = Array::new();
    http.insert(Value::from("ignore_errors"), Value::Bool(true));
    let mut outer = Array::new();
    outer.insert(Value::from("http"), Value::from(http));
    outer
}

fn has_header(headers: &[String], name: &str) -> bool {
    headers.iter().any(|h| h.split(':').next().is_some_and(|n| n.trim().eq_ignore_ascii_case(name)))
}

fn request(url: &Url, s: &Settings, method: &str, content: Option<&[u8]>, absolute: bool) -> Vec<u8> {
    let target = if absolute { url.href() } else { url.target.clone() };
    let mut head = format!("{method} {target} HTTP/{}\r\n", s.version);
    if !has_header(&s.headers, "host") {
        head.push_str(&format!("Host: {}\r\n", url.host_header()));
    }
    if !has_header(&s.headers, "connection") {
        head.push_str("Connection: close\r\n");
    }
    if let Some(agent) = &s.user_agent
        && !has_header(&s.headers, "user-agent")
    {
        head.push_str(&format!("User-Agent: {agent}\r\n"));
    }
    if let Some(info) = &url.userinfo
        && !has_header(&s.headers, "authorization")
    {
        let creds = base64::engine::general_purpose::STANDARD.encode(info.as_bytes());
        head.push_str(&format!("Authorization: Basic {creds}\r\n"));
    }
    if let Some(body) = content {
        if !has_header(&s.headers, "content-length") {
            head.push_str(&format!("Content-Length: {}\r\n", body.len()));
        }
        if !has_header(&s.headers, "content-type") {
            head.push_str("Content-Type: application/x-www-form-urlencoded\r\n");
        }
    }
    for line in &s.headers {
        head.push_str(line);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    let mut out = head.into_bytes();
    if let Some(body) = content {
        out.extend_from_slice(body);
    }
    out
}

fn connect_failure(error: &NetError) -> String {
    match error.kind {
        Kind::Resolve | Kind::ResolveProxy => {
            let host = error.message.rsplit(": ").next().unwrap_or("");
            format!("php_network_getaddresses: getaddrinfo for {host} failed: Name or service not known")
        }
        Kind::Refused if !error.detail.is_empty() => error.detail.clone(),
        Kind::ConnectTimeout => "Connection timed out".into(),
        Kind::Tls => "operation failed".into(),
        _ => error.message.clone(),
    }
}

fn line_text(line: &[u8]) -> String {
    let trimmed = line.strip_suffix(b"\n").unwrap_or(line);
    let trimmed = trimmed.strip_suffix(b"\r").unwrap_or(trimmed);
    crate::bytes::from_bytes(trimmed)
}

pub fn open(func: &str, path: &str, mode: &str, context: Option<&Value>) -> Result<Stream> {
    open_with(func, path, mode, options_of(context), false)
}

pub fn response_headers(func: &str, url: &str, context: Option<&Value>) -> Result<Vec<String>> {
    let mut options = options_of(context);
    merge(&mut options, &ignore_errors_option());
    let stream = open_with(func, url, "r", options, true)?;
    let Value::Array(lines) = stream.extra.iter().find(|(k, _)| *k == "wrapper_data").map(|(_, v)| v.clone()).unwrap_or_default() else {
        return Ok(Vec::new());
    };
    Ok(lines.values().map(Value::to_php_string).collect())
}

fn open_with(func: &str, path: &str, mode: &str, options: Array, headers_only: bool) -> Result<Stream> {
    let fail = |reason: &str| warning(format!("{func}({path}): Failed to open stream: {reason}"));
    if mode.contains(['w', 'a', 'x', 'c', '+']) {
        return Err(fail("HTTP wrapper does not support writeable connections"));
    }
    let s = settings(&options);
    let mut url = Url::parse(path).map_err(|_| fail("operation failed"))?;
    let mut method = s.method.clone();
    let mut content = s.content.clone();
    let mut redirects = 0;
    let mut lines: Vec<String> = Vec::new();
    set_last(None);
    loop {
        let start = Instant::now();
        let proxy = s.proxy.as_deref().and_then(|p| Proxy::parse(p.trim_start_matches("tcp://")));
        let options = ConnectOptions {
            connect_timeout: Some(s.timeout),
            deadline: None,
            proxy,
            tls: s.tls.clone(),
            ..ConnectOptions::default()
        };
        let (mut conn, _) = conn::open(&url, &options, start).map_err(|e| match e.kind {
            Kind::Resolve | Kind::ResolveProxy => warning(format!("{func}(): {}", connect_failure(&e))),
            Kind::Tls if e.code == 60 && e.detail == "name" => warning(format!(
                "{func}(): Peer certificate subjectAltName did not match expected name `{}'",
                url.host
            )),
            Kind::Tls if e.code == 60 => warning(format!(
                "{func}(): SSL operation failed with code 1. OpenSSL Error messages:\nerror:0A000086:SSL routines::certificate verify failed"
            )),
            _ => fail(&connect_failure(&e)),
        })?;
        if content.is_some() && !has_header(&s.headers, "content-type") {
            return Err(warning(format!("{func}(): Content-type not specified assuming application/x-www-form-urlencoded")));
        }
        set_last(Some(lines.clone()));
        let absolute = conn.absolute_form;
        conn.deadline = Instant::now().checked_add(s.timeout);
        let bytes = request(&url, &s, &method, content.as_deref(), absolute);
        conn.write_all(&bytes).map_err(|_| fail("HTTP request failed!"))?;
        let head: Head = loop {
            conn.deadline = Instant::now().checked_add(s.timeout);
            let head = match wire::read_head(&mut conn) {
                Ok(h) => h,
                Err(HeadError::Weird) | Err(HeadError::Empty) | Err(HeadError::Io(_)) => {
                    return Err(fail("HTTP request failed!"));
                }
            };
            lines.extend(head.lines.iter().map(|l| line_text(l)).filter(|l| !l.is_empty()));
            set_last(Some(lines.clone()));
            if (100..200).contains(&head.status) && head.status != 101 {
                continue;
            }
            break head;
        };
        let location = head.get("location").filter(|l| !l.is_empty()).map(|l| url.join(l));
        if s.follow && matches!(head.status, 301 | 302 | 303 | 307 | 308) && location.is_some() {
            redirects += 1;
            if redirects > s.max_redirects {
                return Err(fail("Redirection limit reached, aborting"));
            }
            if !matches!(head.status, 307 | 308) {
                if !method.eq_ignore_ascii_case("HEAD") {
                    method = "GET".into();
                }
                content = None;
            }
            url = Url::parse(&location.unwrap_or_default()).map_err(|_| fail("HTTP request failed!"))?;
            continue;
        }
        if head.status >= 400 && !s.ignore_errors {
            let status = String::from_utf8_lossy(head.status_line()).into_owned();
            return Err(fail(&format!("HTTP request failed! {status}")));
        }
        if headers_only {
            let wrapper_data: Vec<Value> = lines.iter().map(|l| Value::Str(l.clone())).collect();
            return Ok(Stream::remote(Vec::new(), mode, path, Value::from(wrapper_data)));
        }
        let mut body = Body::new(wire::framing(&head, "GET"));
        let mut data = Vec::new();
        loop {
            conn.deadline = Instant::now().checked_add(s.timeout);
            match body.next(&mut conn) {
                Ok(Some(chunk)) => data.extend(chunk),
                Ok(None) | Err(BodyError::Short(_)) | Err(BodyError::BadChunk) | Err(BodyError::Io(_)) => break,
            }
        }
        let wrapper_data: Vec<Value> = lines.iter().map(|l| Value::Str(l.clone())).collect();
        return Ok(Stream::remote(data, mode, path, Value::from(wrapper_data)));
    }
}
