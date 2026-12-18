use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

use super::sys::{errno_of, errno_text, io_text};
use crate::{Array, BoxFuture, Object, ObjectRef, Value};

pub enum Backend {
    File(File),
    Memory,
    Input,
    Output,
    Stdout,
    Stderr,
    Stdin,
    Dir,
    Http,
}

pub struct Stream {
    pub backend: Backend,
    pub data: Vec<u8>,
    pub pos: u64,
    pub eof: bool,
    pub mode: String,
    pub readable: bool,
    pub writable: bool,
    pub append: bool,
    pub uri: String,
    pub wrapper_type: &'static str,
    pub stream_type: &'static str,
    pub entries: Vec<String>,
    pub path: String,
    pub extra: Vec<(&'static str, Value)>,
    pub bare_meta: bool,
}

impl Stream {
    fn blank(backend: Backend) -> Self {
        Self {
            backend,
            data: Vec::new(),
            pos: 0,
            eof: false,
            mode: String::new(),
            readable: true,
            writable: true,
            append: false,
            uri: String::new(),
            wrapper_type: "PHP",
            stream_type: "STDIO",
            entries: Vec::new(),
            path: String::new(),
            extra: Vec::new(),
            bare_meta: false,
        }
    }

    pub fn memory(data: Vec<u8>, mode: &str, uri: &str, stream_type: &'static str) -> Self {
        let readonly = !mode.contains(['w', 'a', '+', 'x', 'c']);
        let appending = mode.contains('a');
        let mut stream = Self::blank(Backend::Memory);
        stream.pos = 0;
        stream.data = data;
        stream.writable = !readonly;
        stream.mode = if readonly { "rb" } else if appending { "a+b" } else { "w+b" }.to_owned();
        stream.uri = uri.to_owned();
        stream.stream_type = stream_type;
        stream
    }

    pub fn remote(data: Vec<u8>, mode: &str, uri: &str, wrapper_data: Value) -> Self {
        let mut stream = Self::blank(Backend::Http);
        stream.data = data;
        stream.writable = false;
        stream.mode = mode.to_owned();
        stream.uri = uri.to_owned();
        stream.wrapper_type = "http";
        stream.stream_type = "tcp_socket/ssl";
        stream.extra.push(("wrapper_data", wrapper_data));
        stream
    }

    pub fn directory(entries: Vec<String>, path: &str) -> Self {
        let mut stream = Self::blank(Backend::Dir);
        stream.entries = entries;
        stream.path = path.to_owned();
        stream.uri = path.to_owned();
        stream.wrapper_type = "plainfile";
        stream.stream_type = "dir";
        stream.mode = "r".into();
        stream
    }

    pub fn size(&self) -> u64 {
        match &self.backend {
            Backend::File(f) => f.metadata().map(|m| m.len()).unwrap_or(0),
            _ => self.data.len() as u64,
        }
    }

    fn fetch(&self, pos: u64, buffer: &mut [u8]) -> io::Result<usize> {
        match &self.backend {
            Backend::File(f) => f.read_at(buffer, pos),
            Backend::Memory | Backend::Input | Backend::Http => {
                let start = (pos as usize).min(self.data.len());
                let n = buffer.len().min(self.data.len() - start);
                buffer[..n].copy_from_slice(&self.data[start..start + n]);
                Ok(n)
            }
            Backend::Stdin => io::stdin().read(buffer),
            Backend::Output => Err(io::Error::other("silent")),
            _ => Err(io::Error::from_raw_os_error(9)),
        }
    }

    fn fetch_marked(&mut self, pos: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let result = self.fetch(pos, buffer);
        if let Err(e) = &result
            && errno_of(e) != 9
        {
            self.eof = true;
        }
        result
    }

    pub fn read(&mut self, want: usize) -> io::Result<Vec<u8>> {
        if !self.readable && !matches!(self.backend, Backend::Output) {
            return Err(io::Error::from_raw_os_error(9));
        }
        let mut out = Vec::new();
        while out.len() < want {
            let mut chunk = vec![0u8; (want - out.len()).min(65536)];
            let n = self.fetch_marked(self.pos, &mut chunk)?;
            if n == 0 {
                self.eof = true;
                break;
            }
            chunk.truncate(n);
            self.pos += n as u64;
            out.extend(chunk);
        }
        Ok(out)
    }

    pub fn read_all(&mut self) -> io::Result<Vec<u8>> {
        if !self.readable {
            return Err(io::Error::from_raw_os_error(9));
        }
        let mut out = Vec::new();
        loop {
            let mut chunk = vec![0u8; 65536];
            let n = self.fetch_marked(self.pos, &mut chunk)?;
            if n == 0 {
                self.eof = true;
                break;
            }
            chunk.truncate(n);
            self.pos += n as u64;
            out.extend(chunk);
        }
        Ok(out)
    }

    pub fn read_line(&mut self, max: Option<usize>) -> io::Result<Vec<u8>> {
        if !self.readable {
            return Err(io::Error::from_raw_os_error(9));
        }
        let mut out = Vec::new();
        if self.eof {
            return Ok(out);
        }
        loop {
            if max.is_some_and(|m| out.len() >= m) {
                break;
            }
            let mut chunk = [0u8; 4096];
            let limit = max.map_or(chunk.len(), |m| (m - out.len()).min(chunk.len()));
            let n = self.fetch_marked(self.pos, &mut chunk[..limit])?;
            if n == 0 {
                self.eof = true;
                break;
            }
            match chunk[..n].iter().position(|b| *b == b'\n') {
                Some(i) => {
                    out.extend_from_slice(&chunk[..=i]);
                    self.pos += i as u64 + 1;
                    break;
                }
                None => {
                    out.extend_from_slice(&chunk[..n]);
                    self.pos += n as u64;
                }
            }
        }
        Ok(out)
    }

    pub fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if !self.writable {
            return Err(match self.backend {
                Backend::Memory if self.stream_type == "RFC2397" => {
                    io::Error::new(io::ErrorKind::Unsupported, "Stream is not writable")
                }
                Backend::Memory | Backend::Input => io::Error::other("silent"),
                _ => io::Error::from_raw_os_error(9),
            });
        }
        match &self.backend {
            Backend::File(f) => {
                let mut written = 0;
                while written < data.len() {
                    let n = f.write_at(&data[written..], self.pos + written as u64)?;
                    if n == 0 {
                        break;
                    }
                    written += n;
                }
                self.pos += written as u64;
                Ok(written)
            }
            Backend::Memory => {
                if self.append {
                    self.pos = self.data.len() as u64;
                }
                let start = self.pos as usize;
                if start > self.data.len() {
                    self.data.resize(start, 0);
                }
                let overlap = data.len().min(self.data.len() - start);
                self.data[start..start + overlap].copy_from_slice(&data[..overlap]);
                self.data.extend_from_slice(&data[overlap..]);
                self.pos += data.len() as u64;
                Ok(data.len())
            }
            Backend::Output => {
                crate::sapi::write_bytes(data);
                self.pos += data.len() as u64;
                Ok(data.len())
            }
            Backend::Stdout => {
                use std::io::Write;
                let _ = io::stdout().write_all(data);
                self.pos += data.len() as u64;
                Ok(data.len())
            }
            Backend::Stderr => {
                use std::io::Write;
                let _ = io::stderr().write_all(data);
                self.pos += data.len() as u64;
                Ok(data.len())
            }
            _ => Err(io::Error::from_raw_os_error(9)),
        }
    }

    pub fn seekable(&self) -> bool {
        matches!(self.backend, Backend::File(_) | Backend::Memory | Backend::Input | Backend::Dir)
    }

    pub fn seek(&mut self, offset: i64, whence: i64) -> bool {
        if !self.seekable() {
            return false;
        }
        let base = match whence {
            0 => 0,
            1 => self.pos as i64,
            2 => self.size() as i64,
            _ => return false,
        };
        let target = base + offset;
        if target < 0 {
            return false;
        }
        self.pos = target as u64;
        self.eof = false;
        true
    }

    pub fn truncate(&mut self, size: u64) -> bool {
        if !self.writable {
            return false;
        }
        match &self.backend {
            Backend::File(f) => f.set_len(size).is_ok(),
            Backend::Memory => {
                self.data.resize(size as usize, 0);
                true
            }
            _ => false,
        }
    }

    pub fn meta(&self) -> Value {
        let mut out = Array::new();
        for (key, value) in &self.extra {
            out.insert(Value::from(*key), value.clone());
        }
        if !self.bare_meta {
            let mut head = Array::new();
            head.insert(Value::from("timed_out"), Value::Bool(false));
            head.insert(Value::from("blocked"), Value::Bool(true));
            head.insert(Value::from("eof"), Value::Bool(self.eof));
            for (k, v) in out.iter() {
                head.insert_key(k.clone(), v.clone());
            }
            out = head;
        }
        out.insert(Value::from("wrapper_type"), Value::from(self.wrapper_type));
        out.insert(Value::from("stream_type"), Value::from(self.stream_type));
        out.insert(Value::from("mode"), Value::from(self.mode.as_str()));
        out.insert(Value::from("unread_bytes"), Value::Int(0));
        out.insert(Value::from("seekable"), Value::Bool(self.seekable()));
        if !self.uri.is_empty() && !matches!(self.backend, Backend::Dir) {
            out.insert(Value::from("uri"), Value::from(self.uri.as_str()));
        }
        Value::from(out)
    }

    pub fn stat(&self) -> Option<Value> {
        match &self.backend {
            Backend::File(f) => f.metadata().ok().map(|m| super::sys::stat_array(&m)),
            Backend::Memory | Backend::Input => {
                let mode: i64 = if self.writable { 0o100666 } else { 0o100444 };
                let fields: [(&str, i64); 13] = [
                    ("dev", 12),
                    ("ino", 0),
                    ("mode", mode),
                    ("nlink", 1),
                    ("uid", 0),
                    ("gid", 0),
                    ("rdev", -1),
                    ("size", self.data.len() as i64),
                    ("atime", 0),
                    ("mtime", 0),
                    ("ctime", 0),
                    ("blksize", -1),
                    ("blocks", -1),
                ];
                let mut out = Array::new();
                for (i, (_, v)) in fields.iter().enumerate() {
                    out.insert(Value::Int(i as i64), Value::Int(*v));
                }
                for (name, v) in fields {
                    out.insert(Value::from(name), Value::Int(v));
                }
                Some(Value::from(out))
            }
            _ => None,
        }
    }
}

static STREAMS: LazyLock<Mutex<HashMap<u64, Stream>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub struct Resource {
    id: u64,
    kind: &'static str,
}

impl Resource {
    pub fn id(&self) -> u64 {
        self.id
    }
}

impl Drop for Resource {
    fn drop(&mut self) {
        if self.kind == "stream" {
            STREAMS.lock().expect("streams").remove(&self.id);
        }
    }
}

pub const CLASS: &str = "__StreamResource";

impl Object for Resource {
    fn class(&self) -> &str {
        CLASS
    }

    fn get(&self, name: &str) -> Value {
        match name {
            "id" => Value::Int(self.id as i64),
            "kind" => Value::from(self.kind),
            _ => Value::Null,
        }
    }

    fn to_string(&self) -> Option<String> {
        Some(format!("Resource id #{}", self.id))
    }

    fn int_value(&self) -> Option<i64> {
        Some(self.id as i64)
    }

    fn call<'a>(&'a self, method: &'a str, _args: Vec<Value>) -> BoxFuture<'a, crate::Result<Value>> {
        Box::pin(async move {
            Err(crate::Error::of("Error", format!("Call to a member function {method}() on resource")))
        })
    }
}

pub fn create(stream: Stream) -> Value {
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    STREAMS.lock().expect("streams").insert(id, stream);
    Value::Object(ObjectRef::new(Resource { id, kind: "stream" }))
}

pub fn context() -> Value {
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    Value::Object(ObjectRef::new(Resource { id, kind: "stream-context" }))
}

pub fn resource_id(value: &Value) -> Option<u64> {
    let Value::Object(o) = value else { return None };
    if o.class() != CLASS {
        return None;
    }
    Some(o.get("id").to_int() as u64)
}

pub fn resource_kind(value: &Value) -> Option<&'static str> {
    let Value::Object(o) = value else { return None };
    if o.class() != CLASS {
        return None;
    }
    Some(if o.get("kind").to_php_string() == "stream" { "stream" } else { "stream-context" })
}

pub fn is_open(value: &Value) -> bool {
    match (resource_kind(value), resource_id(value)) {
        (Some("stream"), Some(id)) => STREAMS.lock().expect("streams").contains_key(&id),
        (Some(_), Some(_)) => true,
        _ => false,
    }
}

pub fn with<R>(value: &Value, f: impl FnOnce(&mut Stream) -> R) -> Option<R> {
    let id = resource_id(value)?;
    let mut table = STREAMS.lock().expect("streams");
    table.get_mut(&id).map(f)
}

pub fn close(value: &Value) -> bool {
    match resource_id(value) {
        Some(id) => STREAMS.lock().expect("streams").remove(&id).is_some(),
        None => false,
    }
}

pub struct Mode {
    pub kind: char,
    pub plus: bool,
}

pub fn parse_mode(mode: &str) -> Option<Mode> {
    let kind = mode.chars().next().filter(|c| matches!(c, 'r' | 'w' | 'a' | 'x' | 'c'))?;
    Some(Mode { kind, plus: mode[1..].contains('+') })
}

pub fn open_file(path: &str, mode: &str) -> Result<Stream, String> {
    let Some(parsed) = parse_mode(mode) else {
        return Err(format!("`{mode}' is not a valid mode for fopen"));
    };
    let mut options = OpenOptions::new();
    options.mode(0o666);
    match (parsed.kind, parsed.plus) {
        ('r', false) => options.read(true),
        ('r', true) => options.read(true).write(true),
        ('w', false) => options.write(true).create(true).truncate(true),
        ('w', true) => options.read(true).write(true).create(true).truncate(true),
        ('a', false) => options.append(true).create(true),
        ('a', true) => options.read(true).append(true).create(true),
        ('x', false) => options.write(true).create_new(true),
        ('x', true) => options.read(true).write(true).create_new(true),
        ('c', false) => options.write(true).create(true),
        _ => options.read(true).write(true).create(true),
    };
    let file = options.open(path).map_err(|e| if errno_of(&e) == 20 { errno_text(2) } else { io_text(&e) })?;
    let mut stream = Stream::blank(Backend::File(file));
    stream.readable = parsed.kind == 'r' || parsed.plus;
    stream.writable = parsed.kind != 'r' || parsed.plus;
    stream.append = parsed.kind == 'a';
    stream.mode = mode.to_owned();
    stream.uri = path.to_owned();
    stream.path = path.to_owned();
    stream.wrapper_type = "plainfile";
    stream.stream_type = "STDIO";
    Ok(stream)
}

fn decode_percent(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 3 <= bytes.len() {
            if let Ok(v) = u8::from_str_radix(&text[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

fn decode_base64(text: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    let cleaned: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    base64::engine::general_purpose::STANDARD
        .decode(cleaned.trim_end_matches('='))
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(cleaned.trim_end_matches('=')))
        .ok()
}

pub fn open_data(uri: &str) -> Result<Stream, String> {
    let rest = uri.strip_prefix("data://").or_else(|| uri.strip_prefix("data:")).unwrap_or(uri);
    let Some((meta, body)) = rest.split_once(',') else {
        return Err("rfc2397: no comma in URL".into());
    };
    let base64 = meta.ends_with(";base64");
    let media = meta.strip_suffix(";base64").unwrap_or(meta);
    let data = if base64 {
        decode_base64(&String::from_utf8_lossy(&decode_percent(body))).ok_or("rfc2397: unable to decode")?
    } else {
        decode_percent(body)
    };
    let mut stream = Stream::memory(data, "r", uri, "RFC2397");
    stream.wrapper_type = "RFC2397";
    stream.mode = "r".into();
    stream.bare_meta = true;
    let all: Vec<&str> = media.split(';').filter(|p| !p.is_empty()).collect();
    let skip = match all.first() {
        Some(first) if first.contains('/') => {
            stream.extra.push(("mediatype", Value::from(*first)));
            1
        }
        _ => 0,
    };
    for part in &all[skip..] {
        if let Some((key, value)) = part.split_once('=') {
            let key: &'static str = Box::leak(key.to_owned().into_boxed_str());
            stream.extra.push((key, Value::from(value)));
        }
    }
    stream.extra.push(("base64", Value::Bool(base64)));
    Ok(stream)
}

pub fn open_php(uri: &str, mode: &str) -> Result<Stream, String> {
    let name = uri["php://".len()..].to_ascii_lowercase();
    let mut stream = match name.as_str() {
        "memory" => Stream::memory(Vec::new(), mode, uri, "MEMORY"),
        "input" => {
            let mut s = Stream::memory(crate::bytes::into_bytes(crate::sapi::input()), "r", uri, "Input");
            s.backend = Backend::Input;
            s.mode = "rb".into();
            s
        }
        "output" => {
            let mut s = Stream::blank(Backend::Output);
            s.mode = "wb".into();
            s.stream_type = "Output";
            s.uri = uri.to_owned();
            s
        }
        "stdout" | "stderr" => {
            let mut s = Stream::blank(if name == "stdout" { Backend::Stdout } else { Backend::Stderr });
            s.readable = false;
            s.mode = mode.to_owned();
            s.uri = uri.to_owned();
            s
        }
        "stdin" => {
            let mut s = Stream::blank(Backend::Stdin);
            s.writable = false;
            s.mode = mode.to_owned();
            s.uri = uri.to_owned();
            s
        }
        other if other == "temp" || other.starts_with("temp/") => {
            let mut s = Stream::memory(Vec::new(), mode, uri, "TEMP");
            s.uri = uri.to_owned();
            s.bare_meta = true;
            s
        }
        _ => return Err("operation failed".into()),
    };
    stream.eof = false;
    Ok(stream)
}

pub enum Target {
    Plain(String),
    Php(String),
    Data(String),
    Remote(String),
    Unknown(String),
}

pub fn classify(path: &str) -> Target {
    let lower = path.to_ascii_lowercase();
    if lower.starts_with("php://") {
        return Target::Php(path.to_owned());
    }
    if lower.starts_with("data:") {
        return Target::Data(path.to_owned());
    }
    if lower.starts_with("file://") {
        return Target::Plain(path[7..].to_owned());
    }
    for scheme in ["http://", "https://", "ftp://", "ftps://"] {
        if lower.starts_with(scheme) {
            return Target::Remote(path.to_owned());
        }
    }
    if let Some(index) = path.find("://") {
        let scheme = &path[..index];
        if !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
            return Target::Unknown(scheme.to_owned());
        }
    }
    Target::Plain(path.to_owned())
}

pub fn errno(error: &io::Error) -> i32 {
    errno_of(error)
}
