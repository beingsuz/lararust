use super::args::Args;
use super::support::{arity, value_error};
use crate::fs::stream;
use crate::{Array, Result, Value};

const FILTERS: &[&str] = &[
    "zlib.*",
    "convert.iconv.*",
    "string.rot13",
    "string.toupper",
    "string.tolower",
    "convert.*",
    "consumed",
    "dechunk",
];

const TRANSPORTS: &[&str] = &["tcp", "udp", "unix", "udg", "ssl", "tls", "tlsv1.0", "tlsv1.1", "tlsv1.2", "tlsv1.3"];

pub fn stream_get_filters(args: &[Value]) -> Result<Value> {
    arity("stream_get_filters", args, 0, 0)?;
    Ok(Value::from(FILTERS.to_vec()))
}

pub fn stream_get_transports(args: &[Value]) -> Result<Value> {
    arity("stream_get_transports", args, 0, 0)?;
    Ok(Value::from(TRANSPORTS.to_vec()))
}

fn ready_streams(a: &Args, at: usize, name: &str) -> Result<Option<Array>> {
    match a.get(at) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) => {
            let mut ready = Array::new();
            for (key, value) in items.iter() {
                if stream::resource_kind(value) == Some("stream") && stream::is_open(value) {
                    ready.insert_key(key.clone(), value.clone());
                }
            }
            Ok(Some(ready))
        }
        Some(_) => Err(a.mismatch(at, name, "?array")),
    }
}

pub fn stream_select(args: &[Value], outs: &mut [Value]) -> Result<Value> {
    let a = arity("stream_select", args, 4, 5)?;
    let read = ready_streams(&a, 0, "read")?;
    let write = ready_streams(&a, 1, "write")?;
    let except = ready_streams(&a, 2, "except")?;
    let sets = [&read, &write, &except].iter().filter(|s| s.as_ref().is_some_and(|s| !s.is_empty())).count();
    if sets == 0 {
        return Err(value_error("No stream arrays were passed"));
    }
    if a.opt_int(3, "seconds")?.is_some_and(|s| s < 0) {
        return Err(value_error("stream_select(): Argument #4 ($seconds) must be greater than or equal to 0"));
    }
    if a.opt_int(4, "microseconds")?.is_some_and(|s| s < 0) {
        return Err(value_error("stream_select(): Argument #5 ($microseconds) must be greater than or equal to 0"));
    }
    let count = read.as_ref().map_or(0, Array::len) + write.as_ref().map_or(0, Array::len);
    if let Some(slot) = outs.get_mut(0) {
        *slot = read.map_or(Value::Null, Value::from);
    }
    if let Some(slot) = outs.get_mut(1) {
        *slot = write.map_or(Value::Null, Value::from);
    }
    if let Some(slot) = outs.get_mut(2) {
        *slot = except.map_or(Value::Null, |_| Value::from(Array::new()));
    }
    Ok(Value::Int(count as i64))
}

pub fn fscanf(args: &[Value]) -> Result<Value> {
    arity("fscanf", args, 2, usize::MAX)?;
    super::streamfn::open_stream("fscanf", args, "stream")?;
    let line = crate::fs::funcs::fgets(&args[..1])?;
    if matches!(line, Value::Bool(false)) {
        return Ok(Value::Bool(false));
    }
    let mut forwarded = vec![line];
    forwarded.extend_from_slice(&args[1..]);
    super::scan::sscanf(&forwarded)
}
