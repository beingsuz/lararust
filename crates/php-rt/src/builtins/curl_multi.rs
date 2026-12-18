use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use super::curl::{self, cell_of};
use super::curl_consts::{multi_message, share_message};
use crate::{Array, Error, Object, ObjectRef, Result, Value};

static NEXT_ID: AtomicU64 = AtomicU64::new(1 << 32);

#[derive(Default)]
struct Multi {
    handles: Vec<Value>,
    pending: Vec<Value>,
    messages: VecDeque<(Value, i64)>,
}

pub struct CurlMultiHandle {
    id: u64,
    state: Mutex<Multi>,
}

impl Object for CurlMultiHandle {
    fn class(&self) -> &str {
        "CurlMultiHandle"
    }

    fn int_value(&self) -> Option<i64> {
        Some(self.id as i64)
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

pub struct CurlShareHandle {
    id: u64,
}

impl Object for CurlShareHandle {
    fn class(&self) -> &str {
        "CurlShareHandle"
    }

    fn int_value(&self) -> Option<i64> {
        Some(self.id as i64)
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

fn given(value: Option<&Value>) -> String {
    value.map(crate::fs::args::given).unwrap_or_else(|| "null".into())
}

fn multi_of<'a>(func: &str, args: &'a [Value]) -> Result<&'a CurlMultiHandle> {
    let value = args.first();
    if let Some(Value::Object(o)) = value
        && let Some(m) = o.0.as_any().and_then(|a| a.downcast_ref::<CurlMultiHandle>())
    {
        return Ok(m);
    }
    Err(Error::type_error(format!(
        "{func}(): Argument #1 ($multi_handle) must be of type CurlMultiHandle, {} given",
        given(value)
    )))
}

fn easy_arg<'a>(func: &str, args: &'a [Value], at: usize) -> Result<&'a Value> {
    match args.get(at) {
        Some(v) if cell_of(v).is_some() => Ok(v),
        other => Err(Error::type_error(format!(
            "{func}(): Argument #{} ($handle) must be of type CurlHandle, {} given",
            at + 1,
            given(other)
        ))),
    }
}

fn share_of<'a>(func: &str, args: &'a [Value]) -> Result<&'a CurlShareHandle> {
    let value = args.first();
    if let Some(Value::Object(o)) = value
        && let Some(s) = o.0.as_any().and_then(|a| a.downcast_ref::<CurlShareHandle>())
    {
        return Ok(s);
    }
    Err(Error::type_error(format!(
        "{func}(): Argument #1 ($share_handle) must be of type CurlShareHandle, {} given",
        given(value)
    )))
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => x.ptr_eq(y),
        _ => false,
    }
}

fn lock(multi: &CurlMultiHandle) -> std::sync::MutexGuard<'_, Multi> {
    multi.state.lock().unwrap_or_else(|p| p.into_inner())
}

pub fn curl_multi_init(_: &[Value]) -> Result<Value> {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    Ok(Value::Object(ObjectRef::new(CurlMultiHandle { id, state: Mutex::new(Multi::default()) })))
}

pub fn curl_multi_add_handle(args: &[Value]) -> Result<Value> {
    let multi = multi_of("curl_multi_add_handle", args)?;
    let easy = easy_arg("curl_multi_add_handle", args, 1)?.clone();
    let mut state = lock(multi);
    if state.handles.iter().any(|h| same(h, &easy)) {
        return Ok(Value::Int(7));
    }
    state.handles.push(easy.clone());
    state.pending.push(easy);
    Ok(Value::Int(0))
}

pub fn curl_multi_remove_handle(args: &[Value]) -> Result<Value> {
    let multi = multi_of("curl_multi_remove_handle", args)?;
    let easy = easy_arg("curl_multi_remove_handle", args, 1)?;
    let mut state = lock(multi);
    state.handles.retain(|h| !same(h, easy));
    state.pending.retain(|h| !same(h, easy));
    state.messages.retain(|(h, _)| !same(h, easy));
    Ok(Value::Int(0))
}

pub fn curl_multi_exec(args: &[Value], outs: &mut [Value]) -> Result<Value> {
    let multi = multi_of("curl_multi_exec", args)?;
    loop {
        let next = {
            let mut state = lock(multi);
            if state.pending.is_empty() { None } else { Some(state.pending.remove(0)) }
        };
        let Some(handle) = next else { break };
        crate::class::block_on(curl::execute(&handle))?;
        let code = cell_of(&handle).map(|c| c.errno()).unwrap_or(0);
        let mut state = lock(multi);
        if state.handles.iter().any(|h| same(h, &handle)) {
            state.messages.push_back((handle, code));
        }
    }
    if let Some(slot) = outs.first_mut() {
        *slot = Value::Int(lock(multi).pending.len() as i64);
    }
    Ok(Value::Int(0))
}

pub fn curl_multi_select(args: &[Value]) -> Result<Value> {
    let multi = multi_of("curl_multi_select", args)?;
    let state = lock(multi);
    Ok(Value::Int(if state.pending.is_empty() && state.messages.is_empty() { 0 } else { 1 }))
}

pub fn curl_multi_info_read(args: &[Value], outs: &mut [Value]) -> Result<Value> {
    let multi = multi_of("curl_multi_info_read", args)?;
    let mut state = lock(multi);
    let message = state.messages.pop_front();
    if let Some(slot) = outs.first_mut() {
        *slot = Value::Int(state.messages.len() as i64);
    }
    let Some((handle, code)) = message else { return Ok(Value::Bool(false)) };
    let mut out = Array::new();
    out.insert(Value::from("msg"), Value::Int(1));
    out.insert(Value::from("result"), Value::Int(code));
    out.insert(Value::from("handle"), handle);
    Ok(Value::from(out))
}

pub fn curl_multi_getcontent(args: &[Value]) -> Result<Value> {
    let handle = easy_arg("curl_multi_getcontent", args, 0)?;
    Ok(cell_of(handle).and_then(|c| c.content()).map_or(Value::Null, |c| Value::Str(crate::bytes::from_vec(c))))
}

pub fn curl_multi_close(args: &[Value]) -> Result<Value> {
    let multi = multi_of("curl_multi_close", args)?;
    let mut state = lock(multi);
    state.handles.clear();
    state.pending.clear();
    state.messages.clear();
    Ok(Value::Null)
}

pub fn curl_multi_setopt(args: &[Value]) -> Result<Value> {
    multi_of("curl_multi_setopt", args)?;
    Ok(Value::Bool(true))
}

pub fn curl_multi_errno(args: &[Value]) -> Result<Value> {
    multi_of("curl_multi_errno", args)?;
    Ok(Value::Int(0))
}

pub fn curl_multi_strerror(args: &[Value]) -> Result<Value> {
    let code = args.first().map(Value::to_int).unwrap_or(0);
    Ok(Value::from(multi_message(code)))
}

pub fn curl_share_init(_: &[Value]) -> Result<Value> {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    Ok(Value::Object(ObjectRef::new(CurlShareHandle { id })))
}

pub fn curl_share_setopt(args: &[Value]) -> Result<Value> {
    share_of("curl_share_setopt", args)?;
    Ok(Value::Bool(true))
}

pub fn curl_share_close(args: &[Value]) -> Result<Value> {
    share_of("curl_share_close", args)?;
    Ok(Value::Null)
}

pub fn curl_share_errno(args: &[Value]) -> Result<Value> {
    share_of("curl_share_errno", args)?;
    Ok(Value::Int(0))
}

pub fn curl_share_strerror(args: &[Value]) -> Result<Value> {
    let code = args.first().map(Value::to_int).unwrap_or(0);
    Ok(Value::from(share_message(code)))
}
