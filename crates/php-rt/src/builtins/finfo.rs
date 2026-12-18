use super::args::Args;
use crate::{BoxFuture, Error, Object, ObjectRef, Result, Value};

pub(super) const MIME_TYPE: i64 = 16;
const MIME_ENCODING: i64 = 1024;

struct Finfo {
    flags: i64,
}

impl Object for Finfo {
    fn class(&self) -> &str {
        "finfo"
    }

    fn get(&self, name: &str) -> Value {
        if name == "flags" { Value::Int(self.flags) } else { Value::Null }
    }

    fn call<'a>(&'a self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            match method.to_ascii_lowercase().as_str() {
                "file" => describe_file("finfo::file", &args, self.flags),
                "buffer" => Ok(Value::Str(describe(args.first().map(Value::to_php_string).unwrap_or_default().as_bytes(), flag_arg(&args, 1, self.flags)))),
                other => Err(Error::of("Error", format!("Call to undefined method finfo::{other}()"))),
            }
        })
    }
}

fn flag_arg(args: &[Value], at: usize, default: i64) -> i64 {
    match args.get(at) {
        Some(v) if !v.is_null() && v.to_int() != 0 => v.to_int(),
        _ => default,
    }
}

fn kind(bytes: &[u8]) -> (&'static str, &'static str) {
    const SIGNATURES: &[(&[u8], &str, &str)] = &[
        (b"\x89PNG\r\n\x1a\n", "image/png", "PNG image data"),
        (b"\xff\xd8\xff", "image/jpeg", "JPEG image data"),
        (b"GIF87a", "image/gif", "GIF image data"),
        (b"GIF89a", "image/gif", "GIF image data"),
        (b"%PDF-", "application/pdf", "PDF document"),
        (b"PK\x03\x04", "application/zip", "Zip archive data"),
        (b"\x1f\x8b", "application/gzip", "gzip compressed data"),
        (b"BM", "image/bmp", "PC bitmap"),
        (b"\x00\x00\x01\x00", "image/vnd.microsoft.icon", "MS Windows icon resource"),
        (b"7z\xbc\xaf\x27\x1c", "application/x-7z-compressed", "7-zip archive data"),
        (b"\x7fELF", "application/x-executable", "ELF"),
    ];
    for (magic, mime, description) in SIGNATURES {
        if bytes.starts_with(magic) {
            return (mime, description);
        }
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return ("image/webp", "RIFF (little-endian) data, Web/P image");
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        return ("video/mp4", "ISO Media");
    }
    if bytes.is_empty() {
        return ("application/x-empty", "empty");
    }
    if bytes.contains(&0) || std::str::from_utf8(bytes).is_err() {
        return ("application/octet-stream", "data");
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).to_ascii_lowercase();
    let trimmed = head.trim_start();
    if trimmed.starts_with("<?php") {
        return ("text/x-php", "PHP script, ASCII text");
    }
    if trimmed.starts_with("<svg") || (trimmed.starts_with("<?xml") && head.contains("<svg")) {
        return ("image/svg+xml", "SVG Scalable Vector Graphics image");
    }
    if trimmed.starts_with("<?xml") {
        return ("text/xml", "XML 1.0 document");
    }
    if trimmed.starts_with("<!doctype html") || trimmed.starts_with("<html") {
        return ("text/html", "HTML document");
    }
    ("text/plain", "ASCII text")
}

fn encoding(bytes: &[u8]) -> &'static str {
    let controlled = |b: &u8| matches!(*b, 0..=6 | 14..=26 | 28..=31 | 127);
    if bytes.is_empty() || bytes.iter().any(controlled) {
        return "binary";
    }
    match std::str::from_utf8(bytes) {
        Ok(text) if text.is_ascii() => "us-ascii",
        Ok(_) => "utf-8",
        Err(_) => "binary",
    }
}

fn describe(bytes: &[u8], flags: i64) -> String {
    let (mime, description) = kind(bytes);
    let charset = encoding(bytes);
    let wants_type = flags & MIME_TYPE != 0;
    let wants_encoding = flags & MIME_ENCODING != 0;
    match (wants_type, wants_encoding) {
        (true, true) => format!("{mime}; charset={charset}"),
        (true, false) => mime.to_owned(),
        (false, true) => charset.to_owned(),
        (false, false) => description.to_owned(),
    }
}

pub(super) fn describe_file(func: &str, args: &[Value], flags: i64) -> Result<Value> {
    let path = args.first().map(Value::to_php_string).unwrap_or_default();
    if path.is_empty() {
        return Err(Error::of("ValueError", format!("{func}(): Argument #1 ($filename) cannot be empty")));
    }
    let flags = flag_arg(args, 1, flags);
    if std::fs::metadata(&path).is_ok_and(|m| m.is_dir()) {
        let both = flags & MIME_ENCODING != 0 && flags & MIME_TYPE != 0;
        return Ok(Value::from(if both { "directory; charset=binary" } else { "directory" }));
    }
    match std::fs::read(&path) {
        Ok(bytes) => Ok(Value::Str(describe(&bytes[..bytes.len().min(1 << 20)], flags))),
        Err(e) => Err(crate::fs::warning(format!("{func}({path}): Failed to open stream: {}", crate::fs::sys::io_text(&e)))),
    }
}

pub fn finfo_open(args: &[Value]) -> Result<Value> {
    let flags = Args::new("finfo_open", args).int_or(0, "flags", 0)?;
    Ok(Value::Object(ObjectRef::new(Finfo { flags })))
}

pub fn finfo_file(args: &[Value]) -> Result<Value> {
    match args.first() {
        Some(Value::Object(o)) if o.class() == "finfo" => {
            describe_file("finfo_file", &args[1..], o.get("flags").to_int())
        }
        _ => Err(Error::type_error("finfo_file(): Argument #1 ($finfo) must be of type finfo")),
    }
}

pub fn finfo_close(_: &[Value]) -> Result<Value> {
    Ok(Value::Bool(true))
}
