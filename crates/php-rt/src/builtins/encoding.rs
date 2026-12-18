use base64::Engine;
use hmac::{Hmac, KeyInit, Mac};
use md5::{Digest, Md5};
use sha1::Sha1;
use sha2::{Sha256, Sha512};

use super::args::Args;
use super::util::str_value;
use crate::{Error, Key, Result, Value};

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(super) fn digest_output(bytes: Vec<u8>, binary: bool) -> Value {
    if binary { str_value(bytes) } else { Value::Str(to_hex(&bytes)) }
}

fn digest_of<D: Digest>(data: &[u8]) -> Vec<u8> {
    D::digest(data).to_vec()
}

pub fn md5(args: &[Value]) -> Result<Value> {
    let a = Args::checked("md5", args)?;
    Ok(digest_output(digest_of::<Md5>(a.string(0, "string")?.as_bytes()), a.bool_or(1, "binary", false)?))
}

pub fn sha1(args: &[Value]) -> Result<Value> {
    let a = Args::checked("sha1", args)?;
    Ok(digest_output(digest_of::<Sha1>(a.string(0, "string")?.as_bytes()), a.bool_or(1, "binary", false)?))
}

pub fn crc32(args: &[Value]) -> Result<Value> {
    Ok(Value::Int(i64::from(crc32fast::hash(Args::checked("crc32", args)?.string(0, "string")?.as_bytes()))))
}

pub(super) fn hash_bytes(func: &'static str, algorithm: &str, data: &[u8]) -> Result<Vec<u8>> {
    Ok(match algorithm.to_ascii_lowercase().as_str() {
        "md5" => digest_of::<Md5>(data),
        "sha1" => digest_of::<Sha1>(data),
        "sha256" => digest_of::<Sha256>(data),
        "sha512" => digest_of::<Sha512>(data),
        "crc32b" => crc32fast::hash(data).to_be_bytes().to_vec(),
        _ => {
            return Err(Error::of(
                "ValueError",
                format!("{func}(): Argument #1 ($algo) must be a valid hashing algorithm"),
            ));
        }
    })
}

pub fn hash(args: &[Value]) -> Result<Value> {
    let a = Args::checked("hash", args)?;
    let bytes = hash_bytes("hash", &a.string(0, "algo")?, a.string(1, "data")?.as_bytes())?;
    Ok(digest_output(bytes, a.bool_or(2, "binary", false)?))
}

fn hmac_with<M: Mac + KeyInit>(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = <M as KeyInit>::new_from_slice(key).unwrap_or_else(|_| unreachable!("hmac accepts any key length"));
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

pub fn hash_hmac(args: &[Value]) -> Result<Value> {
    let a = Args::checked("hash_hmac", args)?;
    let (key, data) = (a.string(2, "key")?, a.string(1, "data")?);
    let bytes = match a.string(0, "algo")?.to_ascii_lowercase().as_str() {
        "md5" => hmac_with::<Hmac<Md5>>(key.as_bytes(), data.as_bytes()),
        "sha1" => hmac_with::<Hmac<Sha1>>(key.as_bytes(), data.as_bytes()),
        "sha256" => hmac_with::<Hmac<Sha256>>(key.as_bytes(), data.as_bytes()),
        "sha512" => hmac_with::<Hmac<Sha512>>(key.as_bytes(), data.as_bytes()),
        _ => {
            return Err(Error::of(
                "ValueError",
                "hash_hmac(): Argument #1 ($algo) must be a valid cryptographic hashing algorithm",
            ));
        }
    };
    Ok(digest_output(bytes, a.bool_or(3, "binary", false)?))
}

pub fn base64_encode(args: &[Value]) -> Result<Value> {
    let text = Args::checked("base64_encode", args)?.string(0, "string")?;
    Ok(Value::Str(base64::engine::general_purpose::STANDARD.encode(text.as_bytes())))
}

fn base64_value(byte: u8) -> Option<u32> {
    match byte {
        b'A'..=b'Z' => Some(u32::from(byte - b'A')),
        b'a'..=b'z' => Some(u32::from(byte - b'a') + 26),
        b'0'..=b'9' => Some(u32::from(byte - b'0') + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

pub fn base64_decode(args: &[Value]) -> Result<Value> {
    let a = Args::checked("base64_decode", args)?;
    let text = a.string(0, "string")?.into_bytes();
    let strict = a.bool_or(1, "strict", false)?;
    let (mut out, mut buffer, mut bits, mut padding, mut count) = (Vec::new(), 0u32, 0u32, 0usize, 0usize);
    for byte in text {
        if byte == b'=' {
            padding += 1;
            continue;
        }
        let Some(v) = base64_value(byte) else {
            if strict && !byte.is_ascii_whitespace() {
                return Ok(Value::Bool(false));
            }
            continue;
        };
        if strict && padding > 0 {
            return Ok(Value::Bool(false));
        }
        buffer = (buffer << 6) | v;
        bits += 6;
        count += 1;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    if strict && (count % 4 == 1 || padding > 2 || (padding > 0 && (count == 0 || (count + padding) % 4 != 0))) {
        return Ok(Value::Bool(false));
    }
    Ok(str_value(out))
}

pub fn bin2hex(args: &[Value]) -> Result<Value> {
    Ok(Value::Str(to_hex(Args::checked("bin2hex", args)?.string(0, "string")?.as_bytes())))
}

pub fn hex2bin(args: &[Value]) -> Result<Value> {
    let text = Args::checked("hex2bin", args)?.string(0, "string")?;
    if text.len() % 2 != 0 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(Value::Bool(false));
    }
    let bytes = (0..text.len()).step_by(2).filter_map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect();
    Ok(str_value(bytes))
}

fn percent_encode(text: &str, keep: impl Fn(u8) -> bool, space_as_plus: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if keep(byte) {
            out.push(byte as char);
        } else if byte == b' ' && space_as_plus {
            out.push('+');
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn form_safe(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')
}

fn raw_safe(byte: u8) -> bool {
    form_safe(byte) || byte == b'~'
}

pub fn urlencode(args: &[Value]) -> Result<Value> {
    Ok(Value::Str(percent_encode(&Args::checked("urlencode", args)?.string(0, "string")?, form_safe, true)))
}

pub fn rawurlencode(args: &[Value]) -> Result<Value> {
    Ok(Value::Str(percent_encode(&Args::checked("rawurlencode", args)?.string(0, "string")?, raw_safe, false)))
}

fn percent_decode(text: &str, plus_as_space: bool) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(byte)) if bytes[i + 1].is_ascii_hexdigit() && bytes[i + 2].is_ascii_hexdigit() => {
                out.push(byte);
                i += 3;
            }
            (b'+', _) if plus_as_space => {
                out.push(b' ');
                i += 1;
            }
            (other, _) => {
                out.push(other);
                i += 1;
            }
        }
    }
    out
}

pub fn urldecode(args: &[Value]) -> Result<Value> {
    Ok(str_value(percent_decode(&Args::checked("urldecode", args)?.string(0, "string")?, true)))
}

pub fn rawurldecode(args: &[Value]) -> Result<Value> {
    Ok(str_value(percent_decode(&Args::checked("rawurldecode", args)?.string(0, "string")?, false)))
}

struct QueryBuilder {
    raw: bool,
    prefix: String,
    parts: Vec<String>,
}

impl QueryBuilder {
    fn encode(&self, text: &str) -> String {
        if self.raw { percent_encode(text, raw_safe, false) } else { percent_encode(text, form_safe, true) }
    }

    fn scalar_text(value: &Value) -> Option<String> {
        match value {
            Value::Null | Value::Object(_) | Value::Array(_) => None,
            Value::Bool(b) => Some(if *b { "1" } else { "0" }.into()),
            other => Some(other.to_php_string()),
        }
    }

    fn walk(&mut self, name: &str, value: &Value) {
        if let Value::Array(items) = value {
            for (key, inner) in items.iter() {
                let child = format!("{name}%5B{}%5D", self.encode(&key.to_string()));
                self.walk(&child, inner);
            }
        } else if let Some(text) = Self::scalar_text(value) {
            self.parts.push(format!("{name}={}", self.encode(&text)));
        }
    }

    fn top_level(&mut self, key: &Key, value: &Value) {
        let name = match key {
            Key::Int(i) => format!("{}{i}", self.encode(&self.prefix)),
            Key::Str(s) => self.encode(s),
        };
        self.walk(&name, value);
    }
}

pub fn http_build_query(args: &[Value]) -> Result<Value> {
    let a = Args::checked("http_build_query", args)?;
    let data = match a.value(0) {
        Value::Object(o) => o.to_array().unwrap_or_default(),
        other => other,
    };
    let data = data.as_array().cloned().ok_or_else(|| {
        Error::type_error(format!(
            "http_build_query(): Argument #1 ($data) must be of type array, {} given",
            super::args::given_name(&data)
        ))
    })?;
    let separator = if a.present(2) { a.string(2, "arg_separator")? } else { "&".into() };
    let mut builder = QueryBuilder { raw: a.int_or(3, "encoding_type", 1)? == 2, prefix: a.string(1, "numeric_prefix")?, parts: Vec::new() };
    for (key, value) in data.iter() {
        builder.top_level(key, value);
    }
    Ok(Value::Str(builder.parts.join(&separator)))
}


fn parse_query_key(raw: &str) -> Option<(String, Vec<Option<String>>)> {
    let trimmed = raw.trim_start_matches(' ');
    let (name, rest) = match trimmed.find('[') {
        Some(at) => (&trimmed[..at], &trimmed[at..]),
        None => (trimmed, ""),
    };
    if name.is_empty() {
        return None;
    }
    let name: String = name.chars().map(|c| if c == ' ' || c == '.' { '_' } else { c }).collect();
    let mut path = Vec::new();
    let mut remaining = rest;
    while let Some(inner) = remaining.strip_prefix('[') {
        let Some(close) = inner.find(']') else { break };
        let key = &inner[..close];
        path.push(if key.is_empty() { None } else { Some(key.to_owned()) });
        remaining = &inner[close + 1..];
    }
    Some((name, path))
}

pub fn parse_str(args: &[Value], out: &mut Value) -> Result<Value> {
    let query = Args::checked("parse_str", args)?.string(0, "string")?;
    let mut result = Value::from(crate::Array::new());
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (raw_key, raw_value) = pair.split_once('=').unwrap_or((pair, ""));
        let key = String::from_utf8_lossy(&percent_decode(raw_key, true)).into_owned();
        let value = Value::Str(String::from_utf8_lossy(&percent_decode(raw_value, true)).into_owned());
        let Some((name, path)) = parse_query_key(&key) else { continue };
        let mut cursor = result.array_mut()?.entry_mut(&Value::Str(name));
        for step in path {
            if !matches!(cursor, Value::Array(_)) {
                *cursor = Value::from(crate::Array::new());
            }
            let array = cursor.array_mut()?;
            cursor = match step {
                Some(step) => array.entry_mut(&Value::Str(step)),
                None => array.push_mut(),
            };
        }
        *cursor = value;
    }
    *out = result;
    Ok(Value::Null)
}

pub fn hash_equals(args: &[Value]) -> Result<Value> {
    let known = match args.first() {
        Some(Value::Str(s)) => s.as_bytes(),
        other => {
            return Err(Error::type_error(format!(
                "hash_equals(): Argument #1 ($known_string) must be of type string, {} given",
                other.map_or_else(|| "null".into(), super::args::given_name)
            )));
        }
    };
    let user = match args.get(1) {
        Some(Value::Str(s)) => s.as_bytes(),
        other => {
            return Err(Error::type_error(format!(
                "hash_equals(): Argument #2 ($user_string) must be of type string, {} given",
                other.map_or_else(|| "null".into(), super::args::given_name)
            )));
        }
    };
    let mut difference = known.len() ^ user.len();
    for (a, b) in known.iter().zip(user) {
        difference |= usize::from(a ^ b);
    }
    Ok(Value::Bool(difference == 0))
}
