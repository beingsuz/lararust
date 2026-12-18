use std::collections::HashMap;

use super::args::{Args, given_name};
use super::support::{arity, value_error};
use crate::fs::stream;
use crate::{Error, Result, Value};

pub(super) fn open_stream(func: &str, args: &[Value], name: &str) -> Result<Value> {
    match args.first() {
        Some(v) if stream::resource_kind(v).is_some() => {
            if stream::is_open(v) {
                Ok(v.clone())
            } else {
                Err(Error::type_error(format!("{func}(): supplied resource is not a valid stream resource")))
            }
        }
        other => Err(Error::type_error(format!(
            "{func}(): Argument #1 (${name}) must be of type resource, {} given",
            other.map(given_name).unwrap_or_else(|| "null".into())
        ))),
    }
}

fn is_socket(handle: &Value) -> bool {
    stream::with(handle, |s| s.stream_type.starts_with("tcp_socket") || s.stream_type.starts_with("unix_socket")).unwrap_or(false)
}

pub fn stream_set_blocking(args: &[Value]) -> Result<Value> {
    arity("stream_set_blocking", args, 2, 2)?;
    open_stream("stream_set_blocking", args, "stream")?;
    Ok(Value::Bool(true))
}

pub fn stream_set_timeout(args: &[Value]) -> Result<Value> {
    arity("stream_set_timeout", args, 2, 3)?;
    let handle = open_stream("stream_set_timeout", args, "stream")?;
    Ok(Value::Bool(is_socket(&handle)))
}

pub fn stream_set_write_buffer(args: &[Value]) -> Result<Value> {
    arity("stream_set_write_buffer", args, 2, 2)?;
    open_stream("stream_set_write_buffer", args, "stream")?;
    Ok(Value::Int(-1))
}

pub fn stream_set_read_buffer(args: &[Value]) -> Result<Value> {
    arity("stream_set_read_buffer", args, 2, 2)?;
    open_stream("stream_set_read_buffer", args, "stream")?;
    Ok(Value::Int(0))
}

thread_local! {
    static CHUNK_SIZES: std::cell::RefCell<HashMap<u64, i64>> = std::cell::RefCell::new(HashMap::new());
}

pub fn stream_set_chunk_size(args: &[Value]) -> Result<Value> {
    let a = arity("stream_set_chunk_size", args, 2, 2)?;
    let handle = open_stream("stream_set_chunk_size", args, "stream")?;
    let size = a.int(1, "size")?;
    if size <= 0 {
        return Err(value_error("stream_set_chunk_size(): Argument #2 ($size) must be greater than 0"));
    }
    let id = stream::resource_id(&handle).unwrap_or(0);
    let previous = CHUNK_SIZES.with(|sizes| sizes.borrow_mut().insert(id, size));
    Ok(Value::Int(previous.unwrap_or(8192)))
}

pub fn stream_get_line(args: &[Value]) -> Result<Value> {
    let a = arity("stream_get_line", args, 2, 3)?;
    let handle = open_stream("stream_get_line", args, "stream")?;
    let length = a.int(1, "length")?;
    if length < 0 {
        return Err(value_error("stream_get_line(): Argument #2 ($length) must be greater than or equal to 0"));
    }
    let limit = if length == 0 { 8192 } else { length as usize };
    let ending = Args::new("stream_get_line", args).bytes_or(2, "ending", "")?;
    let mut buffer = Vec::new();
    while buffer.len() < limit {
        let chunk = stream::with(&handle, |s| s.read(1)).and_then(|r| r.ok()).unwrap_or_default();
        let Some(byte) = chunk.first() else { break };
        buffer.push(*byte);
        if !ending.is_empty() && buffer.ends_with(&ending) {
            buffer.truncate(buffer.len() - ending.len());
            return Ok(super::util::str_value(buffer));
        }
    }
    if buffer.is_empty() {
        return Ok(Value::Bool(false));
    }
    Ok(super::util::str_value(buffer))
}
