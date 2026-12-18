use std::cell::RefCell;
use std::sync::Arc;

use super::args::given_name;
use super::diag::warning;
use super::support::{arity, value_error};
use crate::bytes::{from_bytes, to_bytes};
use crate::{Array, Error, Key, Result, Value};

thread_local! {
    static UPLOADS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

pub fn cleanup_uploads() {
    for path in UPLOADS.with(|u| std::mem::take(&mut *u.borrow_mut())) {
        let _ = std::fs::remove_file(path);
    }
}

fn server() -> Array {
    match crate::sapi::global("_SERVER").get() {
        Value::Array(a) => (*a).clone(),
        _ => Array::new(),
    }
}

fn title_case(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_ascii_uppercase().to_string() + &chars.as_str().to_ascii_lowercase(),
        None => String::new(),
    }
}

fn header_name(key: &str) -> Option<String> {
    match key {
        "CONTENT_TYPE" => return Some("Content-Type".into()),
        "CONTENT_LENGTH" => return Some("Content-Length".into()),
        _ => {}
    }
    let rest = key.strip_prefix("HTTP_").filter(|r| !r.is_empty())?;
    Some(rest.split('_').map(title_case).collect::<Vec<_>>().join("-"))
}

fn request_headers() -> Value {
    let mut out = Array::new();
    for (key, value) in server().iter() {
        let Some(name) = header_name(&key.to_string()) else { continue };
        if matches!(value, Value::Array(_) | Value::Object(_) | Value::Null) {
            continue;
        }
        out.insert(Value::from(name), Value::from(value.to_php_string()));
    }
    Value::from(out)
}

pub fn apache_request_headers(args: &[Value]) -> Result<Value> {
    arity("apache_request_headers", args, 0, 0)?;
    Ok(request_headers())
}

pub fn getallheaders(args: &[Value]) -> Result<Value> {
    arity("getallheaders", args, 0, 0)?;
    Ok(request_headers())
}

pub fn get_headers(args: &[Value]) -> Result<Value> {
    let a = arity("get_headers", args, 1, 3)?;
    let url = a.string(0, "url")?;
    let associative = a.bool_or(1, "associative", false)?;
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err(warning("get_headers(): This function may only be used against URLs"));
    }
    let lines = crate::fs::http::response_headers("get_headers", &url, args.get(2))?;
    if !associative {
        return Ok(Value::from(lines.into_iter().map(Value::Str).collect::<Vec<_>>()));
    }
    let mut out = Array::new();
    for line in lines {
        let Some((name, rest)) = line.split_once(':') else {
            out.push(Value::Str(line));
            continue;
        };
        let value = Value::Str(rest.trim_start_matches(|c: char| c.is_ascii_whitespace()).to_owned());
        let key = Value::from(name);
        match out.get_mut(&key) {
            None => out.insert(key, value),
            Some(Value::Array(existing)) => Arc::make_mut(existing).push(value),
            Some(slot) => {
                let first = std::mem::take(slot);
                *slot = Value::from(vec![first, value]);
            }
        }
    }
    Ok(Value::from(out))
}

fn exception(message: impl Into<String>) -> Error {
    Error::of("RequestParseBodyException", message)
}

fn quantity(text: &str) -> Result<i64> {
    let trimmed = text.trim();
    let (negative, unsigned) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    let digits: String = unsigned.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return Err(warning(format!(
            "Invalid quantity \"{text}\": no valid leading digits, interpreting as \"0\" for backwards compatibility"
        )));
    }
    let base: i64 = digits.parse().unwrap_or(i64::MAX);
    let base = if negative { -base } else { base };
    let suffix = unsigned[digits.len()..].trim();
    let factor: i64 = match suffix.to_ascii_lowercase().as_str() {
        "" => 1,
        "k" => 1 << 10,
        "m" => 1 << 20,
        "g" => 1 << 30,
        other => {
            return Err(warning(format!(
                "Invalid quantity \"{text}\": unknown multiplier \"{}\", interpreting as \"{base}\" for backwards compatibility",
                other.chars().next().unwrap_or(' ')
            )));
        }
    };
    Ok(base.saturating_mul(factor))
}

struct Limits {
    post_max_size: i64,
    max_input_vars: i64,
    max_file_uploads: i64,
    max_multipart_body_parts: i64,
    upload_max_filesize: i64,
}

fn ini_quantity(name: &str) -> i64 {
    super::runtime::ini_get(&[Value::from(name)])
        .ok()
        .and_then(|v| match v {
            Value::Str(s) => quantity(&s).ok(),
            _ => None,
        })
        .unwrap_or(0)
}

fn limits(options: Option<&Array>) -> Result<Limits> {
    let mut limits = Limits {
        post_max_size: ini_quantity("post_max_size"),
        max_input_vars: ini_quantity("max_input_vars"),
        max_file_uploads: ini_quantity("max_file_uploads"),
        max_multipart_body_parts: ini_quantity("max_multipart_body_parts"),
        upload_max_filesize: ini_quantity("upload_max_filesize"),
    };
    let Some(options) = options else { return Ok(limits) };
    for (key, value) in options.iter() {
        let name = match key {
            Key::Int(_) => return Err(value_error("Invalid integer key in $options argument")),
            Key::Str(s) => s.to_string(),
        };
        let slot = match name.as_str() {
            "post_max_size" => &mut limits.post_max_size,
            "max_input_vars" => &mut limits.max_input_vars,
            "max_file_uploads" => &mut limits.max_file_uploads,
            "max_multipart_body_parts" => &mut limits.max_multipart_body_parts,
            "upload_max_filesize" => &mut limits.upload_max_filesize,
            _ => return Err(value_error(format!("Invalid key \"{name}\" in $options argument"))),
        };
        *slot = match value {
            Value::Int(n) => *n,
            Value::Str(s) => quantity(s)?,
            other => return Err(value_error(format!("Invalid {} value in $options argument", given_name(other)))),
        };
    }
    Ok(limits)
}

fn url_decode(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        match raw[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < raw.len() && raw[i + 1].is_ascii_hexdigit() && raw[i + 2].is_ascii_hexdigit() => {
                let hex = std::str::from_utf8(&raw[i + 1..i + 3]).unwrap_or("00");
                out.push(u8::from_str_radix(hex, 16).unwrap_or(0));
                i += 2;
            }
            other => out.push(other),
        }
        i += 1;
    }
    out
}

struct VarPath {
    base: Vec<u8>,
    segments: Vec<Option<Vec<u8>>>,
}

fn parse_var(raw: &[u8]) -> Option<VarPath> {
    let start = raw.iter().position(|b| *b != b' ').unwrap_or(raw.len());
    let var = &raw[start..];
    let mut base = Vec::new();
    let mut i = 0;
    while i < var.len() && var[i] != b'[' {
        base.push(if matches!(var[i], b' ' | b'.') { b'_' } else { var[i] });
        i += 1;
    }
    if base.is_empty() {
        return None;
    }
    let mut segments = Vec::new();
    while i < var.len() && var[i] == b'[' {
        i += 1;
        let key_start = i;
        if var.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        if var.get(i) == Some(&b']') {
            segments.push(None);
            i += 1;
            continue;
        }
        let Some(close) = var[i..].iter().position(|b| *b == b']') else {
            if segments.is_empty() {
                base.push(b'_');
                base.extend_from_slice(&var[key_start..]);
            }
            break;
        };
        segments.push(Some(var[key_start..i + close].to_vec()));
        i += close + 1;
    }
    Some(VarPath { base, segments })
}

fn key_of(bytes: &[u8]) -> Key {
    Key::from_str(&from_bytes(bytes))
}

fn store(target: &mut Array, key: Option<Key>, rest: &[Option<Vec<u8>>], value: Value) {
    let slot = match key {
        Some(key) => target.entry_mut(&key.to_value()),
        None => target.push_mut(),
    };
    let Some((next, tail)) = rest.split_first() else {
        *slot = value;
        return;
    };
    if !matches!(slot, Value::Array(_)) {
        *slot = Value::from(Array::new());
    }
    if let Value::Array(inner) = slot {
        store(Arc::make_mut(inner), next.as_deref().map(key_of), tail, value);
    }
}

fn register_var(target: &mut Array, name: &[u8], value: Value) {
    if let Some(path) = parse_var(name) {
        store(target, Some(key_of(&path.base)), &path.segments, value);
    }
}

const FILE_FIELDS: [&str; 6] = ["name", "full_path", "type", "tmp_name", "error", "size"];

fn register_file(files: &mut Array, name: &[u8], fields: [Value; 6]) {
    let Some(path) = parse_var(name) else { return };
    let base = key_of(&path.base);
    if path.segments.is_empty() {
        let entry = FILE_FIELDS.iter().zip(fields).map(|(k, v)| (Key::from_str(k), v)).collect::<Array>();
        files.insert_key(base, Value::from(entry));
        return;
    }
    let mut entry = match files.get_key(&base) {
        Some(Value::Array(a)) if a.contains_key(&Value::from("name")) => (**a).clone(),
        _ => Array::new(),
    };
    for (field, value) in FILE_FIELDS.iter().zip(fields) {
        store(&mut entry, Some(Key::from_str(field)), &path.segments, value);
    }
    files.insert_key(base, Value::from(entry));
}

fn too_many_vars(limit: i64) -> String {
    format!("Input variables exceeded {limit}. To increase the limit change max_input_vars in php.ini.")
}

fn exceeds_post_max(length: usize, max: i64) -> Option<String> {
    (max > 0 && length as i64 > max).then(|| format!("POST Content-Length of {length} bytes exceeds the limit of {max} bytes"))
}

fn parse_urlencoded(body: &[u8], limits: &Limits) -> Result<Value> {
    if let Some(message) = exceeds_post_max(body.len(), limits.post_max_size) {
        return Err(warning(format!("request_parse_body(): {message}")));
    }
    let mut post = Array::new();
    let mut count = 0;
    for pair in body.split(|b| *b == b'&').filter(|p| !p.is_empty()) {
        let (name, value) = match pair.iter().position(|b| *b == b'=') {
            Some(at) => (&pair[..at], &pair[at + 1..]),
            None => (pair, &pair[pair.len()..]),
        };
        register_var(&mut post, &url_decode(name), Value::Str(from_bytes(&url_decode(value))));
        count += 1;
        if count > limits.max_input_vars {
            return Err(warning(format!("request_parse_body(): {}", too_many_vars(limits.max_input_vars))));
        }
    }
    Ok(Value::from(vec![Value::from(post), Value::from(Array::new())]))
}

fn boundary_of(content_type: &str) -> Option<Vec<u8>> {
    let lower = content_type.to_ascii_lowercase();
    let at = lower.find("boundary=")?;
    let rest = content_type[at + 9..].trim_start();
    let value = match rest.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next().unwrap_or(""),
        None => rest.split([';', ',', ' ']).next().unwrap_or(""),
    };
    (!value.is_empty()).then(|| value.as_bytes().to_vec())
}

fn find(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    super::util::find_bytes(haystack, needle, from)
}

struct Part {
    headers: Vec<(String, String)>,
    content: Vec<u8>,
}

fn split_parts(body: &[u8], boundary: &[u8]) -> Vec<Part> {
    let mut delimiter = b"--".to_vec();
    delimiter.extend_from_slice(boundary);
    let mut separator = b"\n".to_vec();
    separator.extend_from_slice(&delimiter);
    let mut parts = Vec::new();
    let mut at = match find(body, &delimiter, 0) {
        Some(p) if p == 0 || body[p - 1] == b'\n' => p + delimiter.len(),
        _ => return parts,
    };
    'parts: loop {
        if body[at..].starts_with(b"--") {
            break;
        }
        let Some(line_end) = body[at..].iter().position(|b| *b == b'\n') else { break };
        let mut position = at + line_end + 1;
        let mut headers = Vec::new();
        let content_start = loop {
            let Some(end) = body[position..].iter().position(|b| *b == b'\n') else { break 'parts };
            let line = body[position..position + end].strip_suffix(b"\r").unwrap_or(&body[position..position + end]);
            position += end + 1;
            if line.is_empty() {
                break position;
            }
            let text = String::from_utf8_lossy(line).into_owned();
            if let Some((name, value)) = text.split_once(':') {
                headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
            }
        };
        match find(body, &separator, content_start.saturating_sub(1)) {
            Some(end) => {
                let content = &body[content_start.min(end)..end];
                let content = content.strip_suffix(b"\r").unwrap_or(content);
                parts.push(Part { headers, content: content.to_vec() });
                at = end + separator.len();
            }
            None => {
                parts.push(Part { headers, content: body[content_start..].to_vec() });
                break;
            }
        }
    }
    parts
}

fn disposition_param(disposition: &str, name: &str) -> Option<String> {
    let lower = disposition.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find(&format!("{name}=")) {
        let at = from + found;
        let boundary_ok = at == 0 || matches!(lower.as_bytes()[at - 1], b';' | b' ' | b'\t');
        if boundary_ok {
            let rest = &disposition[at + name.len() + 1..];
            return Some(match rest.strip_prefix('"') {
                Some(quoted) => unquote(quoted),
                None => rest.split(';').next().unwrap_or("").trim().to_owned(),
            });
        }
        from = at + name.len() + 1;
    }
    None
}

fn unquote(quoted: &str) -> String {
    let mut out = String::new();
    let mut chars = quoted.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' => match chars.next() {
                Some(next @ ('"' | '\\')) => out.push(next),
                Some(next) => {
                    out.push('\\');
                    out.push(next);
                }
                None => out.push('\\'),
            },
            other => out.push(other),
        }
    }
    out
}

fn base_filename(filename: &str) -> String {
    filename.rsplit(['/', '\\']).next().unwrap_or(filename).to_owned()
}

fn temp_upload(content: &[u8]) -> Option<String> {
    let dir = crate::fs::funcs::sys_get_temp_dir(&[]).ok()?.to_php_string();
    let (path, mut file) = crate::fs::funcs::create_unique(&dir, "php").ok()?;
    std::io::Write::write_all(&mut file, content).ok()?;
    UPLOADS.with(|u| u.borrow_mut().push(path.clone()));
    Some(path)
}

fn parse_multipart(body: &[u8], content_type: &str, limits: &Limits) -> Result<Value> {
    let Some(boundary) = boundary_of(content_type) else {
        return Err(exception("Missing boundary in multipart/form-data POST data"));
    };
    if let Some(message) = exceeds_post_max(body.len(), limits.post_max_size) {
        return Err(exception(message));
    }
    let mut post = Array::new();
    let mut files = Array::new();
    let (mut parts, mut vars, mut uploads) = (0, 0, 0);
    for part in split_parts(body, &boundary) {
        parts += 1;
        if limits.max_multipart_body_parts >= 0 && parts > limits.max_multipart_body_parts {
            return Err(exception(format!(
                "Multipart body parts limit exceeded {}. To increase the limit change max_multipart_body_parts in php.ini.",
                limits.max_multipart_body_parts
            )));
        }
        let header = |name: &str| part.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str());
        let Some(disposition) = header("content-disposition") else { continue };
        let Some(name) = disposition_param(disposition, "name") else {
            return Err(exception("File Upload Mime headers garbled"));
        };
        let name_bytes = to_bytes(&name).into_owned();
        let Some(filename) = disposition_param(disposition, "filename") else {
            register_var(&mut post, &name_bytes, Value::Str(from_bytes(&part.content)));
            vars += 1;
            if vars > limits.max_input_vars {
                return Err(exception(too_many_vars(limits.max_input_vars)));
            }
            continue;
        };
        let kind = header("content-type").map(|t| t.split([';', ',']).next().unwrap_or("").trim().to_owned()).unwrap_or_default();
        let size = part.content.len() as i64;
        let full = Value::from(filename.as_str());
        let short = Value::from(base_filename(&filename));
        let (error, tmp_name, kind, size) = if filename.is_empty() {
            (4, String::new(), String::new(), 0)
        } else {
            if uploads >= limits.max_file_uploads {
                return Err(exception("Maximum number of allowable file uploads has been exceeded"));
            }
            uploads += 1;
            if limits.upload_max_filesize > 0 && size > limits.upload_max_filesize {
                (1, String::new(), String::new(), 0)
            } else {
                match temp_upload(&part.content) {
                    Some(path) => (0, path, kind, size),
                    None => (7, String::new(), String::new(), 0),
                }
            }
        };
        let (short, full) = if filename.is_empty() { (Value::from(""), Value::from("")) } else { (short, full) };
        register_file(
            &mut files,
            &name_bytes,
            [short, full, Value::from(kind), Value::from(tmp_name), Value::Int(error), Value::Int(size)],
        );
    }
    Ok(Value::from(vec![Value::from(post), Value::from(files)]))
}

pub fn request_parse_body(args: &[Value]) -> Result<Value> {
    let a = arity("request_parse_body", args, 0, 1)?;
    let options = match args.first() {
        None | Some(Value::Null) => None,
        Some(Value::Array(options)) => Some(options.clone()),
        Some(_) => return Err(a.mismatch(0, "options", "?array")),
    };
    let limits = limits(options.as_deref())?;
    let content_type = match server().get(&Value::from("CONTENT_TYPE")) {
        Some(Value::Str(s)) if !s.is_empty() => s.clone(),
        _ => return Err(exception("Request does not provide a content type")),
    };
    let body = crate::bytes::into_bytes(crate::sapi::input());
    let mime = content_type.split([';', ',']).next().unwrap_or("").trim().to_ascii_lowercase();
    match mime.as_str() {
        "application/x-www-form-urlencoded" => parse_urlencoded(&body, &limits),
        "multipart/form-data" => parse_multipart(&body, &content_type, &limits),
        _ => Err(exception(format!("Content-Type \"{content_type}\" is not supported"))),
    }
}
