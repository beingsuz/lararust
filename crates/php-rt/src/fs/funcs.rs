use std::os::unix::fs::{DirBuilderExt, MetadataExt};

use super::args::{A, given};
use super::csv::{self, Dialect};
use super::path as paths;
use super::stream::{self, Stream, Target};
use super::sys::{self, errno_of, io_text};
use super::{text, warning};
use crate::{Array, Error, Result, Value};

fn on<R>(handle: &Value, f: impl FnOnce(&mut Stream) -> R) -> Result<R> {
    stream::with(handle, f)
        .ok_or_else(|| Error::type_error("supplied resource is not a valid stream resource"))
}

fn stream_arg(a: &A, i: usize, name: &str) -> Result<Value> {
    match a.list.get(i) {
        Some(v) if stream::resource_kind(v).is_some() => {
            if stream::is_open(v) {
                Ok(v.clone())
            } else {
                Err(Error::type_error(format!("{}(): supplied resource is not a valid stream resource", a.func)))
            }
        }
        other => Err(Error::type_error(format!(
            "{}(): Argument #{} (${name}) must be of type resource, {} given",
            a.func,
            i + 1,
            other.map(given).unwrap_or_else(|| "null".into())
        ))),
    }
}

fn open_failed(func: &str, path: &str, reason: &str) -> Error {
    warning(format!("{func}({path}): Failed to open stream: {reason}"))
}

fn read_failed(func: &str, requested: usize, error: &std::io::Error) -> Error {
    warning(format!(
        "{func}(): Read of {requested} bytes failed with errno={} {}",
        errno_of(error),
        io_text(error)
    ))
}

fn write_failed(func: &str, requested: usize, error: &std::io::Error) -> Error {
    if error.kind() == std::io::ErrorKind::Unsupported {
        return warning(format!("{func}(): Stream is not writable"));
    }
    warning(format!(
        "{func}(): Write of {requested} bytes failed with errno={} {}",
        errno_of(error),
        io_text(error)
    ))
}

pub fn open_stream(func: &str, path: &str, mode: &str) -> Result<Stream> {
    open_stream_in(func, path, mode, None)
}

pub fn open_stream_in(func: &str, path: &str, mode: &str, context: Option<&Value>) -> Result<Stream> {
    if path.is_empty() {
        return Err(Error::of("ValueError", "Path must not be empty"));
    }
    match stream::classify(path) {
        Target::Plain(p) => {
            if let Some(rest) = path.strip_prefix("file://")
                && !rest.starts_with('/')
            {
                return Err(warning(format!("{func}(): Remote host file access not supported, {path}")));
            }
            stream::open_file(&p, mode).map_err(|reason| open_failed(func, path, &reason))
        }
        Target::Php(uri) => stream::open_php(&uri, mode).map_err(|_| warning(format!("{func}(): Invalid php:// URL specified"))),
        Target::Data(uri) => stream::open_data(&uri).map_err(|reason| open_failed(func, path, &reason)),
        Target::Remote(url) if url.to_ascii_lowercase().starts_with("http") => super::http::open(func, &url, mode, context),
        Target::Remote(url) => {
            let host = url.split("://").nth(1).and_then(|r| r.split(['/', ':', '?']).next()).unwrap_or("");
            Err(warning(format!(
                "{func}(): php_network_getaddresses: getaddrinfo for {host} failed: Temporary failure in name resolution"
            )))
        }
        Target::Unknown(scheme) => Err(warning(format!(
            "{func}(): Unable to find the wrapper \"{scheme}\" - did you forget to enable it when you configured PHP?"
        ))),
    }
}

fn copy_chunk(path: &str) -> usize {
    8192 + std::fs::metadata(path).map_or(0, |m| m.len() as usize)
}

pub fn read_contents(func: &str, path: &str) -> Result<Vec<u8>> {
    let mut s = open_stream(func, path, "rb")?;
    s.read_all().map_err(|e| read_failed(func, copy_chunk(path), &e))
}

fn fopen_impl(func: &'static str, args: &[Value]) -> Result<Value> {
    let a = A::new(func, args);
    a.require(2)?;
    let path = a.path(0, "filename")?;
    let mode = a.string(1, "mode")?;
    Ok(stream::create(open_stream_in(func, &path, &mode, args.get(3))?))
}

pub fn fopen(args: &[Value]) -> Result<Value> {
    fopen_impl("fopen", args)
}

pub fn fclose(args: &[Value]) -> Result<Value> {
    let a = A::new("fclose", args);
    let h = stream_arg(&a, 0, "stream")?;
    Ok(Value::Bool(stream::close(&h)))
}

pub fn fread(args: &[Value]) -> Result<Value> {
    let a = A::new("fread", args);
    let h = stream_arg(&a, 0, "stream")?;
    let length = a.int(1, "length")?;
    if length <= 0 {
        return Err(Error::of("ValueError", "fread(): Argument #2 ($length) must be greater than 0"));
    }
    match on(&h, |s| s.read(length as usize))? {
        Ok(bytes) => Ok(Value::Str(text(bytes))),
        Err(e) if e.kind() == std::io::ErrorKind::Other => Ok(Value::Bool(false)),
        Err(e) => Err(read_failed("fread", 8192, &e)),
    }
}

fn write_impl(func: &'static str, args: &[Value]) -> Result<Value> {
    let a = A::new(func, args);
    let h = stream_arg(&a, 0, "stream")?;
    let mut data = a.bytes(1, "data")?;
    if a.has(2) {
        let limit = a.int(2, "length")?;
        data.truncate(limit.max(0) as usize);
    }
    if data.is_empty() {
        return Ok(Value::Int(0));
    }
    match on(&h, |s| s.write(&data))? {
        Ok(n) => Ok(Value::Int(n as i64)),
        Err(e) if e.kind() == std::io::ErrorKind::Other => Ok(Value::Bool(false)),
        Err(e) => Err(write_failed(func, data.len(), &e)),
    }
}

pub fn fwrite(args: &[Value]) -> Result<Value> {
    write_impl("fwrite", args)
}

pub fn fputs(args: &[Value]) -> Result<Value> {
    write_impl("fputs", args)
}

pub fn fgets(args: &[Value]) -> Result<Value> {
    let a = A::new("fgets", args);
    let h = stream_arg(&a, 0, "stream")?;
    let max = match a.opt_int(1, "length")? {
        Some(l) if l <= 0 => {
            return Err(Error::of("ValueError", "fgets(): Argument #2 ($length) must be greater than 0"));
        }
        Some(l) => Some(l as usize - 1),
        None => None,
    };
    match on(&h, |s| s.read_line(max))? {
        Ok(line) if line.is_empty() => Ok(Value::Bool(false)),
        Ok(line) => Ok(Value::Str(text(line))),
        Err(e) => Err(read_failed("fgets", 8192, &e)),
    }
}

pub fn fgetc(args: &[Value]) -> Result<Value> {
    let a = A::new("fgetc", args);
    let h = stream_arg(&a, 0, "stream")?;
    match on(&h, |s| s.read(1))? {
        Ok(bytes) if bytes.is_empty() => Ok(Value::Bool(false)),
        Ok(bytes) => Ok(Value::Str(text(bytes))),
        Err(e) => Err(read_failed("fgetc", 8192, &e)),
    }
}

pub fn feof(args: &[Value]) -> Result<Value> {
    let a = A::new("feof", args);
    let h = stream_arg(&a, 0, "stream")?;
    Ok(Value::Bool(on(&h, |s| s.eof)?))
}

pub fn fflush(args: &[Value]) -> Result<Value> {
    let a = A::new("fflush", args);
    stream_arg(&a, 0, "stream")?;
    Ok(Value::Bool(true))
}

pub fn ftell(args: &[Value]) -> Result<Value> {
    let a = A::new("ftell", args);
    let h = stream_arg(&a, 0, "stream")?;
    Ok(Value::Int(on(&h, |s| s.pos)? as i64))
}

pub fn fseek(args: &[Value]) -> Result<Value> {
    let a = A::new("fseek", args);
    let h = stream_arg(&a, 0, "stream")?;
    let offset = a.int(1, "offset")?;
    let whence = a.int_or(2, "whence", 0)?;
    if on(&h, |s| matches!(s.backend, stream::Backend::Http))? {
        return Err(warning("fseek(): Stream does not support seeking"));
    }
    Ok(Value::Int(if on(&h, |s| s.seek(offset, whence))? { 0 } else { -1 }))
}

pub fn rewind(args: &[Value]) -> Result<Value> {
    let a = A::new("rewind", args);
    let h = stream_arg(&a, 0, "stream")?;
    Ok(Value::Bool(on(&h, |s| s.seek(0, 0))?))
}

pub fn ftruncate(args: &[Value]) -> Result<Value> {
    let a = A::new("ftruncate", args);
    let h = stream_arg(&a, 0, "stream")?;
    let size = a.int(1, "size")?;
    if size < 0 {
        return Err(Error::of("ValueError", "ftruncate(): Argument #2 ($size) must be greater than or equal to 0"));
    }
    Ok(Value::Bool(on(&h, |s| s.truncate(size as u64))?))
}

pub fn flock(args: &[Value]) -> Result<Value> {
    let a = A::new("flock", args);
    let h = stream_arg(&a, 0, "stream")?;
    let operation = a.int(1, "operation")?;
    if !(1..=3).contains(&(operation & 3)) || operation & 3 == 0 {
        return Err(Error::of(
            "ValueError",
            "flock(): Argument #2 ($operation) must be one of LOCK_SH, LOCK_EX, or LOCK_UN",
        ));
    }
    Ok(Value::Bool(on(&h, |s| s.seekable() || matches!(s.backend, stream::Backend::Memory))?))
}

pub fn fstat(args: &[Value]) -> Result<Value> {
    let a = A::new("fstat", args);
    let h = stream_arg(&a, 0, "stream")?;
    Ok(on(&h, |s| s.stat())?.unwrap_or(Value::Bool(false)))
}

pub fn stream_get_contents(args: &[Value]) -> Result<Value> {
    let a = A::new("stream_get_contents", args);
    let h = stream_arg(&a, 0, "stream")?;
    let length = a.opt_int(1, "length")?.unwrap_or(-1);
    let offset = a.int_or(2, "offset", -1)?;
    if length < -1 {
        return Err(Error::of(
            "ValueError",
            "stream_get_contents(): Argument #2 ($length) must be greater than or equal to -1",
        ));
    }
    if offset >= 0 && !on(&h, |s| s.seek(offset, 0))? {
        return Err(warning(format!("stream_get_contents(): Failed to seek to position {offset} in the stream")));
    }
    let result = on(&h, |s| if length < 0 { s.read_all() } else { s.read(length as usize) })?;
    match result {
        Ok(bytes) => Ok(Value::Str(text(bytes))),
        Err(e) => Err(read_failed("stream_get_contents", 8192, &e)),
    }
}

pub fn stream_get_meta_data(args: &[Value]) -> Result<Value> {
    let a = A::new("stream_get_meta_data", args);
    let h = stream_arg(&a, 0, "stream")?;
    on(&h, |s| s.meta())
}

pub fn stream_copy_to_stream(args: &[Value]) -> Result<Value> {
    let a = A::new("stream_copy_to_stream", args);
    let from = stream_arg(&a, 0, "from")?;
    let to = stream_arg(&a, 1, "to")?;
    let length = a.opt_int(2, "length")?;
    let offset = a.int_or(3, "offset", 0)?;
    if offset > 0 && !on(&from, |s| s.seek(offset, 0))? {
        return Err(warning(format!("stream_copy_to_stream(): Failed to seek to position {offset} in the stream")));
    }
    let data = on(&from, |s| match length {
        Some(l) if l >= 0 => s.read(l as usize),
        _ => s.read_all(),
    })?
    .map_err(|e| read_failed("stream_copy_to_stream", 8192, &e))?;
    match on(&to, |s| s.write(&data))? {
        Ok(n) => Ok(Value::Int(n as i64)),
        Err(e) => Err(write_failed("stream_copy_to_stream", data.len(), &e)),
    }
}

pub fn fpassthru(args: &[Value]) -> Result<Value> {
    let a = A::new("fpassthru", args);
    let h = stream_arg(&a, 0, "stream")?;
    let data = on(&h, |s| s.read_all())?.map_err(|e| read_failed("fpassthru", 8192, &e))?;
    crate::sapi::write_bytes(&data);
    Ok(Value::Int(data.len() as i64))
}

pub fn file_get_contents(args: &[Value]) -> Result<Value> {
    let a = A::new("file_get_contents", args);
    a.require(1)?;
    let path = a.path(0, "filename")?;
    let offset = a.int_or(3, "offset", 0)?;
    let length = a.opt_int(4, "length")?;
    if let Some(l) = length
        && l < 0
    {
        return Err(Error::of(
            "ValueError",
            "file_get_contents(): Argument #5 ($length) must be greater than or equal to 0",
        ));
    }
    let mut s = open_stream_in("file_get_contents", &path, "rb", args.get(2))?;
    if offset != 0 {
        let ok = if offset < 0 { s.seek(offset, 2) } else { s.seek(offset, 0) };
        if !ok {
            return Err(warning(format!("file_get_contents(): Failed to seek to position {offset} in the stream")));
        }
    }
    let data = match length {
        Some(l) => s.read(l as usize),
        None => s.read_all(),
    }
    .map_err(|e| read_failed("file_get_contents", copy_chunk(&path), &e))?;
    Ok(Value::Str(text(data)))
}

pub fn file_put_contents(args: &[Value]) -> Result<Value> {
    let a = A::new("file_put_contents", args);
    a.require(2)?;
    let path = a.path(0, "filename")?;
    let flags = a.int_or(2, "flags", 0)?;
    let data: Vec<u8> = match a.value(1) {
        Value::Array(items) => items.values().flat_map(|v| crate::bytes::into_bytes(v.to_php_string())).collect(),
        Value::Object(ref o) if stream::resource_kind(&a.value(1)).is_some() => {
            let handle = Value::Object(o.clone());
            on(&handle, |s| s.read_all())?.map_err(|e| read_failed("file_put_contents", 8192, &e))?
        }
        other => crate::bytes::into_bytes(other.try_to_string()?),
    };
    let mode = if flags & 8 != 0 { "ab" } else { "wb" };
    let mut s = open_stream("file_put_contents", &path, mode)?;
    match s.write(&data) {
        Ok(n) => Ok(Value::Int(n as i64)),
        Err(e) => Err(write_failed("file_put_contents", data.len(), &e)),
    }
}

pub fn readfile(args: &[Value]) -> Result<Value> {
    let a = A::new("readfile", args);
    a.require(1)?;
    let path = a.path(0, "filename")?;
    let data = read_contents("readfile", &path)?;
    crate::sapi::write_bytes(&data);
    Ok(Value::Int(data.len() as i64))
}

pub fn file(args: &[Value]) -> Result<Value> {
    let a = A::new("file", args);
    a.require(1)?;
    let path = a.path(0, "filename")?;
    let flags = a.int_or(1, "flags", 0)?;
    if !(0..=31).contains(&flags) {
        return Err(Error::of("ValueError", "file(): Argument #2 ($flags) must be a valid flag value"));
    }
    let data = read_contents("file", &path)?;
    let ignore_new_lines = flags & 2 != 0;
    let skip_empty = flags & 4 != 0;
    let mut out = Array::new();
    let mut start = 0usize;
    let mut push = |bytes: &[u8]| out.push(Value::Str(text(bytes.to_vec())));
    if !ignore_new_lines {
        while start < data.len() {
            let end = data[start..].iter().position(|b| *b == b'\n').map_or(data.len(), |i| start + i + 1);
            push(&data[start..end]);
            start = end;
        }
    } else {
        loop {
            let newline = data[start..].iter().position(|b| *b == b'\n').map(|i| start + i);
            if newline.is_none() && start >= data.len() {
                break;
            }
            let end = newline.unwrap_or(data.len());
            let windows = usize::from(newline.is_some() && end > start && data[end - 1] == b'\r');
            let content = end - start - windows;
            if !(skip_empty && content == 0) {
                push(&data[start..start + content]);
            }
            match newline {
                Some(n) => start = n + 1,
                None => break,
            }
        }
    }
    Ok(Value::from(out))
}

fn quiet_path(value: Option<&Value>) -> Option<String> {
    let path = value?.to_php_string();
    if path.is_empty() || path.contains('\0') {
        return None;
    }
    match stream::classify(&path) {
        Target::Plain(p) => Some(p),
        _ => None,
    }
}

pub fn file_exists(args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(quiet_path(args.first()).is_some_and(|p| std::fs::metadata(p).is_ok())))
}

pub fn is_file(args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(quiet_path(args.first()).is_some_and(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file()))))
}

pub fn is_dir(args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(quiet_path(args.first()).is_some_and(|p| std::fs::metadata(p).is_ok_and(|m| m.is_dir()))))
}

pub fn is_link(args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(
        quiet_path(args.first()).is_some_and(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())),
    ))
}

pub fn is_readable(args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(quiet_path(args.first()).is_some_and(|p| sys::access(&p, libc::R_OK))))
}

pub fn is_writable(args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(quiet_path(args.first()).is_some_and(|p| sys::access(&p, libc::W_OK))))
}

pub fn is_executable(args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(quiet_path(args.first()).is_some_and(|p| sys::access(&p, libc::X_OK))))
}

fn stat_value(func: &'static str, args: &[Value], pick: fn(&std::fs::Metadata) -> Value) -> Result<Value> {
    let a = A::new(func, args);
    a.require(1)?;
    let path = a.path(0, "filename")?;
    if path.is_empty() {
        return Ok(Value::Bool(false));
    }
    let meta = match stream::classify(&path) {
        Target::Plain(p) => sys::stat(&p),
        _ => Err(std::io::Error::from_raw_os_error(2)),
    };
    match meta {
        Ok(m) => Ok(pick(&m)),
        Err(_) => Err(warning(format!("{func}(): stat failed for {path}"))),
    }
}

pub fn filesize(args: &[Value]) -> Result<Value> {
    stat_value("filesize", args, |m| Value::Int(m.size() as i64))
}

pub fn filemtime(args: &[Value]) -> Result<Value> {
    stat_value("filemtime", args, |m| Value::Int(m.mtime()))
}

pub fn fileatime(args: &[Value]) -> Result<Value> {
    stat_value("fileatime", args, |m| Value::Int(m.atime()))
}

pub fn filectime(args: &[Value]) -> Result<Value> {
    stat_value("filectime", args, |m| Value::Int(m.ctime()))
}

pub fn fileperms(args: &[Value]) -> Result<Value> {
    stat_value("fileperms", args, |m| Value::Int(i64::from(m.mode())))
}

pub fn fileowner(args: &[Value]) -> Result<Value> {
    stat_value("fileowner", args, |m| Value::Int(i64::from(m.uid())))
}

pub fn filegroup(args: &[Value]) -> Result<Value> {
    stat_value("filegroup", args, |m| Value::Int(i64::from(m.gid())))
}

pub fn fileinode(args: &[Value]) -> Result<Value> {
    stat_value("fileinode", args, |m| Value::Int(m.ino() as i64))
}

pub fn stat(args: &[Value]) -> Result<Value> {
    stat_value("stat", args, sys::stat_array)
}

pub fn lstat(args: &[Value]) -> Result<Value> {
    let a = A::new("lstat", args);
    a.require(1)?;
    let path = a.path(0, "filename")?;
    match sys::lstat(&path) {
        Ok(m) => Ok(sys::stat_array(&m)),
        Err(_) => Err(warning(format!("lstat(): Lstat failed for {path}"))),
    }
}

pub fn filetype(args: &[Value]) -> Result<Value> {
    let a = A::new("filetype", args);
    a.require(1)?;
    let path = a.path(0, "filename")?;
    match sys::lstat(&path) {
        Ok(m) => Ok(Value::from(sys::file_type(&m))),
        Err(_) => Err(warning(format!("filetype(): Lstat failed for {path}"))),
    }
}

pub fn touch(args: &[Value]) -> Result<Value> {
    let a = A::new("touch", args);
    a.require(1)?;
    let path = a.path(0, "filename")?;
    if path.is_empty() {
        return Ok(Value::Bool(false));
    }
    let mtime = a.opt_int(1, "mtime")?;
    let atime = a.opt_int(2, "atime")?;
    if atime.is_some() && mtime.is_none() {
        return Err(Error::of("ValueError", "touch(): Argument #2 ($mtime) cannot be null when argument #3 ($atime) is an integer"));
    }
    if std::fs::symlink_metadata(&path).is_err()
        && let Err(e) = std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(&path)
    {
        return Err(warning(format!("touch(): Unable to create file {path} because {}", io_text(&e))));
    }
    let m = mtime.unwrap_or_else(sys::now);
    let at = atime.unwrap_or(m);
    sys::set_times(&path, m, at).map_err(|e| warning(format!("touch(): Utime failed: {}", io_text(&e))))?;
    Ok(Value::Bool(true))
}

pub fn unlink(args: &[Value]) -> Result<Value> {
    let a = A::new("unlink", args);
    a.require(1)?;
    let path = a.path(0, "filename")?;
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(Value::Bool(true)),
        Err(e) => Err(warning(format!("unlink({path}): {}", io_text(&e)))),
    }
}

pub fn mkdir(args: &[Value]) -> Result<Value> {
    let a = A::new("mkdir", args);
    a.require(1)?;
    let path = a.path(0, "directory")?;
    let mode = a.int_or(1, "permissions", 0o777)? as u32;
    let recursive = a.bool_or(2, false);
    if std::fs::symlink_metadata(&path).is_ok() {
        return Err(warning("mkdir(): File exists"));
    }
    let mut builder = std::fs::DirBuilder::new();
    builder.mode(mode).recursive(recursive);
    match builder.create(&path) {
        Ok(()) => Ok(Value::Bool(true)),
        Err(e) => Err(warning(format!("mkdir(): {}", io_text(&e)))),
    }
}

pub fn rmdir(args: &[Value]) -> Result<Value> {
    let a = A::new("rmdir", args);
    a.require(1)?;
    let path = a.path(0, "directory")?;
    match std::fs::remove_dir(&path) {
        Ok(()) => Ok(Value::Bool(true)),
        Err(e) => Err(warning(format!("rmdir({path}): {}", io_text(&e)))),
    }
}

pub fn rename(args: &[Value]) -> Result<Value> {
    let a = A::new("rename", args);
    a.require(2)?;
    let from = a.path(0, "from")?;
    let to = a.path(1, "to")?;
    match std::fs::rename(&from, &to) {
        Ok(()) => Ok(Value::Bool(true)),
        Err(e) if errno_of(&e) == 18 => {
            std::fs::copy(&from, &to)
                .and_then(|_| std::fs::remove_file(&from))
                .map_err(|e| warning(format!("rename({from},{to}): {}", io_text(&e))))?;
            Ok(Value::Bool(true))
        }
        Err(e) => Err(warning(format!("rename({from},{to}): {}", io_text(&e)))),
    }
}

pub fn copy(args: &[Value]) -> Result<Value> {
    let a = A::new("copy", args);
    a.require(2)?;
    let from = a.path(0, "from")?;
    let to = a.path(1, "to")?;
    if std::fs::metadata(&from).is_ok_and(|m| m.is_dir()) {
        return Err(warning("copy(): The first argument to copy() function cannot be a directory"));
    }
    if std::fs::metadata(&to).is_ok_and(|m| m.is_dir()) {
        return Err(warning("copy(): The second argument to copy() function cannot be a directory"));
    }
    if let (Ok(x), Ok(y)) = (std::fs::canonicalize(&from), std::fs::canonicalize(&to))
        && x == y
    {
        return Ok(Value::Bool(false));
    }
    let mut source = open_stream("copy", &from, "rb")?;
    let mut target = open_stream("copy", &to, "wb")?;
    let data = source.read_all().map_err(|e| read_failed("copy", 8192, &e))?;
    target.write(&data).map_err(|e| write_failed("copy", data.len(), &e))?;
    Ok(Value::Bool(true))
}

pub fn realpath(args: &[Value]) -> Result<Value> {
    let a = A::new("realpath", args);
    a.require(1)?;
    let path = a.path(0, "path")?;
    Ok(paths::realpath(&path).map_or(Value::Bool(false), Value::Str))
}

fn random_suffix() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut seed_extra = 0u64;
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u128(
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0),
    );
    let mut seed = hasher.finish();
    (0..19)
        .map(|_| {
            let c = ALPHABET[(seed % ALPHABET.len() as u64) as usize] as char;
            seed_extra = seed_extra.wrapping_add(1);
            seed = seed.rotate_right(7).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (seed >> 13) ^ seed_extra;
            c
        })
        .collect()
}

pub fn sys_get_temp_dir(_: &[Value]) -> Result<Value> {
    let dir = std::env::var("TMPDIR").ok().filter(|d| !d.is_empty()).unwrap_or_else(|| "/tmp".into());
    let trimmed = dir.trim_end_matches('/');
    Ok(Value::from(if trimmed.is_empty() { "/" } else { trimmed }))
}

pub(crate) fn create_unique(dir: &str, prefix: &str) -> std::io::Result<(String, std::fs::File)> {
    use std::os::unix::fs::OpenOptionsExt;
    loop {
        let candidate = format!("{}/{prefix}{}", dir.trim_end_matches('/'), random_suffix());
        match std::fs::OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&candidate) {
            Ok(file) => return Ok((candidate, file)),
            Err(e) if errno_of(&e) == 17 => continue,
            Err(e) => return Err(e),
        }
    }
}

pub fn tempnam(args: &[Value]) -> Result<Value> {
    let a = A::new("tempnam", args);
    a.require(2)?;
    let dir = a.path(0, "directory")?;
    let prefix = paths::basename(&a.path(1, "prefix")?, "");
    let prefix: String = prefix.chars().take(63).collect();
    let usable = !dir.is_empty() && std::fs::metadata(&dir).is_ok_and(|m| m.is_dir()) && sys::access(&dir, libc::W_OK);
    let chosen = if usable { dir } else { sys_get_temp_dir(&[])?.to_php_string() };
    let (path, _) = create_unique(&chosen, &prefix).map_err(|_| warning("tempnam(): file created in the system's temporary directory"))?;
    if !usable {
        return Err(warning("tempnam(): file created in the system's temporary directory"));
    }
    Ok(Value::Str(path))
}

pub fn tmpfile(_: &[Value]) -> Result<Value> {
    let dir = sys_get_temp_dir(&[])?.to_php_string();
    let (path, file) = create_unique(&dir, "php").map_err(|e| warning(format!("tmpfile(): {}", io_text(&e))))?;
    let _ = std::fs::remove_file(&path);
    let mut s = stream::open_file("/dev/null", "r").map_err(|r| warning(r))?;
    s.backend = stream::Backend::File(file);
    s.readable = true;
    s.writable = true;
    s.append = false;
    s.mode = "r+b".into();
    s.uri = path.clone();
    s.path = path;
    Ok(stream::create(s))
}

fn list_entries(path: &str) -> std::io::Result<Vec<String>> {
    let mut names = vec![".".to_owned(), "..".to_owned()];
    for entry in std::fs::read_dir(path)? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    Ok(names)
}

pub fn directory_entries(path: &str) -> std::io::Result<Vec<String>> {
    list_entries(path)
}

pub fn scandir(args: &[Value]) -> Result<Value> {
    let a = A::new("scandir", args);
    a.require(1)?;
    let path = a.path(0, "directory")?;
    if path.is_empty() {
        return Err(Error::of("ValueError", "scandir(): Argument #1 ($directory) must not be empty"));
    }
    let order = a.int_or(1, "sorting_order", 0)?;
    let mut names = list_entries(&path)
        .map_err(|e| warning(format!("scandir({path}): Failed to open directory: {}", io_text(&e))))?;
    match order {
        0 => names.sort(),
        1 => {
            names.sort();
            names.reverse();
        }
        _ => {}
    }
    Ok(Value::from(names.into_iter().map(Value::Str).collect::<Vec<_>>()))
}

pub fn glob(args: &[Value]) -> Result<Value> {
    let a = A::new("glob", args);
    a.require(1)?;
    let pattern = a.path(0, "pattern")?;
    let flags = a.int_or(1, "flags", 0)?;
    if flags & !9303 != 0 {
        return Err(warning("glob(): At least one of the passed flags is invalid or not supported on this platform"));
    }
    Ok(Value::from(paths::glob(&pattern, flags).into_iter().map(Value::Str).collect::<Vec<_>>()))
}

pub fn opendir(args: &[Value]) -> Result<Value> {
    let a = A::new("opendir", args);
    a.require(1)?;
    let path = a.path(0, "directory")?;
    if path.is_empty() {
        return Ok(Value::Bool(false));
    }
    let names = list_entries(&path)
        .map_err(|e| warning(format!("opendir({path}): Failed to open directory: {}", io_text(&e))))?;
    Ok(stream::create(Stream::directory(names, &path)))
}

fn dir_arg(a: &A) -> Result<Value> {
    match stream_arg(a, 0, "dir_handle") {
        Err(e) if e.message().contains("not a valid stream resource") => Err(Error::type_error(format!(
            "{}(): supplied resource is not a valid Directory resource",
            a.func
        ))),
        other => other,
    }
}

pub fn readdir(args: &[Value]) -> Result<Value> {
    let a = A::new("readdir", args);
    let h = dir_arg(&a)?;
    let entry = on(&h, |s| {
        let name = s.entries.get(s.pos as usize).cloned();
        if name.is_some() {
            s.pos += 1;
        }
        name
    })?;
    Ok(entry.map_or(Value::Bool(false), Value::Str))
}

pub fn rewinddir(args: &[Value]) -> Result<Value> {
    let a = A::new("rewinddir", args);
    let h = dir_arg(&a)?;
    on(&h, |s| s.pos = 0)?;
    Ok(Value::Null)
}

pub fn closedir(args: &[Value]) -> Result<Value> {
    let a = A::new("closedir", args);
    let h = dir_arg(&a)?;
    stream::close(&h);
    Ok(Value::Null)
}

pub fn chmod(args: &[Value]) -> Result<Value> {
    let a = A::new("chmod", args);
    a.require(2)?;
    let path = a.path(0, "filename")?;
    let mode = a.int(1, "permissions")? as u32;
    sys::set_mode(&path, mode & 0o7777).map_err(|e| warning(format!("chmod(): {}", io_text(&e))))?;
    Ok(Value::Bool(true))
}

pub fn chown(args: &[Value]) -> Result<Value> {
    let a = A::new("chown", args);
    a.require(2)?;
    if std::fs::symlink_metadata(a.path(0, "filename")?).is_err() {
        return Err(warning("chown(): No such file or directory"));
    }
    Ok(Value::Bool(true))
}

pub fn chgrp(args: &[Value]) -> Result<Value> {
    let a = A::new("chgrp", args);
    a.require(2)?;
    if std::fs::symlink_metadata(a.path(0, "filename")?).is_err() {
        return Err(warning("chgrp(): No such file or directory"));
    }
    Ok(Value::Bool(true))
}

pub fn clearstatcache(_: &[Value]) -> Result<Value> {
    Ok(Value::Null)
}

fn space(func: &'static str, args: &[Value], free: bool) -> Result<Value> {
    let a = A::new(func, args);
    a.require(1)?;
    let path = a.path(0, "directory")?;
    match sys::disk_space(&path, free) {
        Some(v) => Ok(Value::Float(v)),
        None => {
            let reason = std::fs::metadata(&path).err().map_or_else(|| "Unknown error".into(), |e| io_text(&e));
            Err(warning(format!("{func}(): {reason}")))
        }
    }
}

pub fn disk_free_space(args: &[Value]) -> Result<Value> {
    space("disk_free_space", args, true)
}

pub fn diskfreespace(args: &[Value]) -> Result<Value> {
    space("diskfreespace", args, true)
}

pub fn disk_total_space(args: &[Value]) -> Result<Value> {
    space("disk_total_space", args, false)
}

pub fn dirname(args: &[Value]) -> Result<Value> {
    let a = A::new("dirname", args);
    a.require(1)?;
    let path = a.string(0, "path")?;
    let levels = a.int_or(1, "levels", 1)?;
    if levels < 1 {
        return Err(Error::of("ValueError", "dirname(): Argument #2 ($levels) must be greater than or equal to 1"));
    }
    Ok(Value::Str(paths::dirname_levels(&path, levels)))
}

pub fn basename(args: &[Value]) -> Result<Value> {
    let a = A::new("basename", args);
    a.require(1)?;
    Ok(Value::Str(paths::basename(&a.string(0, "path")?, &a.string_or(1, "suffix", "")?)))
}

pub fn pathinfo(args: &[Value]) -> Result<Value> {
    let a = A::new("pathinfo", args);
    a.require(1)?;
    let path = a.string(0, "path")?;
    let options = a.int_or(1, "flags", 15)?;
    let info = paths::pathinfo(&path, options);
    let mut out = Array::new();
    for (key, value) in [
        ("dirname", info.dirname),
        ("basename", info.basename),
        ("extension", info.extension),
        ("filename", info.filename),
    ] {
        if let Some(v) = value {
            out.insert(Value::from(key), Value::Str(v));
        }
    }
    if options == 15 {
        return Ok(Value::from(out));
    }
    Ok(out.values().next().cloned().unwrap_or_else(|| Value::Str(String::new())))
}

pub fn fnmatch(args: &[Value]) -> Result<Value> {
    let a = A::new("fnmatch", args);
    a.require(2)?;
    let pattern = a.string(0, "pattern")?;
    let name = a.string(1, "filename")?;
    let flags = a.int_or(2, "flags", 0)?;
    Ok(Value::Bool(paths::fnmatch(pattern.as_bytes(), name.as_bytes(), flags)))
}

pub fn umask(args: &[Value]) -> Result<Value> {
    let a = A::new("umask", args);
    let mask = a.opt_int(0, "mask")?;
    Ok(Value::Int(i64::from(sys::umask(mask.map(|m| (m & 0o777) as u32)))))
}

pub fn getcwd(_: &[Value]) -> Result<Value> {
    Ok(std::env::current_dir().map_or(Value::Bool(false), |p| Value::Str(p.to_string_lossy().into_owned())))
}

pub fn chdir(args: &[Value]) -> Result<Value> {
    let a = A::new("chdir", args);
    a.require(1)?;
    let path = a.path(0, "directory")?;
    std::env::set_current_dir(&path)
        .map_err(|e| warning(format!("chdir(): {} (errno {})", io_text(&e), errno_of(&e))))?;
    Ok(Value::Bool(true))
}

pub fn readlink(args: &[Value]) -> Result<Value> {
    let a = A::new("readlink", args);
    a.require(1)?;
    let path = a.path(0, "path")?;
    std::fs::read_link(&path)
        .map(|p| Value::Str(p.to_string_lossy().into_owned()))
        .map_err(|e| warning(format!("readlink(): {}", io_text(&e))))
}

pub fn symlink(args: &[Value]) -> Result<Value> {
    let a = A::new("symlink", args);
    a.require(2)?;
    std::os::unix::fs::symlink(a.path(0, "target")?, a.path(1, "link")?)
        .map(|_| Value::Bool(true))
        .map_err(|e| warning(format!("symlink(): {}", io_text(&e))))
}

pub fn link(args: &[Value]) -> Result<Value> {
    let a = A::new("link", args);
    a.require(2)?;
    std::fs::hard_link(a.path(0, "target")?, a.path(1, "link")?)
        .map(|_| Value::Bool(true))
        .map_err(|e| warning(format!("link(): {}", io_text(&e))))
}

pub fn is_resource(args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(args.first().is_some_and(stream::is_open)))
}

pub fn get_resource_type(args: &[Value]) -> Result<Value> {
    match args.first() {
        Some(v) if stream::resource_kind(v).is_some() => {
            Ok(Value::from(if stream::is_open(v) { stream::resource_kind(v).unwrap_or("stream") } else { "Unknown" }))
        }
        other => Err(Error::type_error(format!(
            "get_resource_type(): Argument #1 ($resource) must be of type resource, {} given",
            other.map(given).unwrap_or_else(|| "null".into())
        ))),
    }
}

pub fn get_resource_id(args: &[Value]) -> Result<Value> {
    match args.first().and_then(stream::resource_id) {
        Some(id) => Ok(Value::Int(id as i64)),
        None => Err(Error::type_error(format!(
            "get_resource_id(): Argument #1 ($resource) must be of type resource, {} given",
            args.first().map(given).unwrap_or_else(|| "null".into())
        ))),
    }
}

pub fn stream_context_create(args: &[Value]) -> Result<Value> {
    super::http::stream_context_create(args)
}

pub fn stream_get_wrappers(_: &[Value]) -> Result<Value> {
    Ok(Value::from(vec!["php", "file", "glob", "data", "http", "ftp"]))
}

fn fprintf_impl(func: &'static str, args: &[Value], vector: bool) -> Result<Value> {
    let a = A::new(func, args);
    a.require(2)?;
    let h = stream_arg(&a, 0, "stream")?;
    let formatted = if vector {
        crate::builtins::vsprintf(&args[1..])?
    } else {
        crate::builtins::sprintf(&args[1..])?
    };
    let data = crate::bytes::into_bytes(formatted.to_php_string());
    match on(&h, |s| s.write(&data))? {
        Ok(n) => Ok(Value::Int(n as i64)),
        Err(e) => Err(write_failed(func, data.len(), &e)),
    }
}

pub fn fprintf(args: &[Value]) -> Result<Value> {
    fprintf_impl("fprintf", args, false)
}

pub fn vfprintf(args: &[Value]) -> Result<Value> {
    fprintf_impl("vfprintf", args, true)
}

fn dialect(a: &A, first: usize) -> Result<Dialect> {
    let pick = |i: usize, name: &str, default: &str| -> Result<String> { a.string_or(first + i, name, default) };
    let separator = pick(0, "separator", ",")?;
    let enclosure = pick(1, "enclosure", "\"")?;
    let escape = pick(2, "escape", "\\")?;
    let single = |value: &str, position: usize, name: &str| -> Result<u8> {
        if value.len() == 1 {
            Ok(value.as_bytes()[0])
        } else {
            Err(Error::of(
                "ValueError",
                format!("{}(): Argument #{position} (${name}) must be a single character", a.func),
            ))
        }
    };
    Ok(Dialect {
        delimiter: single(&separator, first + 1, "separator")?,
        enclosure: single(&enclosure, first + 2, "enclosure")?,
        escape: if escape.is_empty() { None } else { Some(single(&escape, first + 3, "escape")?) },
    })
}

pub fn read_csv_record(handle: &Value, dialect: &Dialect) -> Result<Value> {
    let first = on(handle, |s| s.read_line(None))?.map_err(|e| read_failed("fgetcsv", 8192, &e))?;
    if first.is_empty() {
        return Ok(Value::Bool(false));
    }
    let fields = csv::parse(&text(first), dialect, || {
        on(handle, |s| s.read_line(None)).ok().and_then(std::result::Result::ok).filter(|l| !l.is_empty()).map(text)
    });
    Ok(csv::to_array(fields))
}

pub fn fgetcsv(args: &[Value]) -> Result<Value> {
    let a = A::new("fgetcsv", args);
    let h = stream_arg(&a, 0, "stream")?;
    let d = dialect(&a, 2)?;
    read_csv_record(&h, &d)
}

pub fn str_getcsv(args: &[Value]) -> Result<Value> {
    let a = A::new("str_getcsv", args);
    a.require(1)?;
    let line = a.string(0, "string")?;
    let d = dialect(&a, 1)?;
    Ok(csv::to_array(csv::parse(&line, &d, || None)))
}

pub fn format_csv_record(fields: &Value, dialect: &Dialect, eol: &str) -> String {
    let items: Vec<String> = fields.to_array().values().map(Value::to_php_string).collect();
    csv::format(&items, dialect, eol)
}

pub fn fputcsv(args: &[Value]) -> Result<Value> {
    let a = A::new("fputcsv", args);
    a.require(2)?;
    let h = stream_arg(&a, 0, "stream")?;
    let fields = a.array_arg(1, "fields")?;
    let d = dialect(&a, 2)?;
    let eol = a.string_or(5, "eol", "\n")?;
    let line = format_csv_record(&fields, &d, &eol);
    let line = crate::bytes::into_bytes(line);
    match on(&h, |s| s.write(&line))? {
        Ok(n) => Ok(Value::Int(n as i64)),
        Err(e) => Err(write_failed("fputcsv", line.len(), &e)),
    }
}

pub fn csv_dialect(delimiter: &str, enclosure: &str, escape: &str) -> Dialect {
    Dialect {
        delimiter: delimiter.bytes().next().unwrap_or(b','),
        enclosure: enclosure.bytes().next().unwrap_or(b'"'),
        escape: escape.bytes().next(),
    }
}
