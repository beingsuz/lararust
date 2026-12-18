use super::array_ref::{array_of, entries_of, rebuilt};
use super::sort::stable_sort;
use super::string2::natural_cmp;
use crate::{Result, Value};

fn current_of(array: &crate::Array) -> Value {
    array.entry_at(array.pointer()).map_or(Value::Bool(false), |(_, v)| v.clone())
}

pub fn current(args: &[Value]) -> Result<Value> {
    let mut target = args.first().cloned().unwrap_or_default();
    Ok(current_of(array_of("current", &mut target)?))
}

pub fn key(args: &[Value]) -> Result<Value> {
    let mut target = args.first().cloned().unwrap_or_default();
    let array = array_of("key", &mut target)?;
    Ok(array.entry_at(array.pointer()).map_or(Value::Null, |(k, _)| k.to_value()))
}

pub fn reset(target: &mut Value, _args: &[Value]) -> Result<Value> {
    let array = array_of("reset", target)?;
    array.set_pointer(0);
    Ok(current_of(array))
}

pub fn end(target: &mut Value, _args: &[Value]) -> Result<Value> {
    let array = array_of("end", target)?;
    array.set_pointer(array.len().saturating_sub(1));
    Ok(current_of(array))
}

pub fn next(target: &mut Value, _args: &[Value]) -> Result<Value> {
    let array = array_of("next", target)?;
    if array.pointer() < array.len() {
        array.set_pointer(array.pointer() + 1);
    }
    Ok(current_of(array))
}

pub fn prev(target: &mut Value, _args: &[Value]) -> Result<Value> {
    let array = array_of("prev", target)?;
    let position = array.pointer();
    if position < array.len() {
        array.set_pointer(if position == 0 { array.len() } else { position - 1 });
    }
    Ok(current_of(array))
}

fn natural_sort(func: &'static str, target: &mut Value, fold: bool) -> Result<Value> {
    let array = array_of(func, target)?;
    let sorted = stable_sort(entries_of(array), |a, b| {
        let (x, y) = (crate::bytes::into_bytes(a.1.to_php_string()), crate::bytes::into_bytes(b.1.to_php_string()));
        Ok(natural_cmp(&x, &y, fold).cmp(&0))
    })?;
    *array = rebuilt(sorted, true);
    Ok(Value::Bool(true))
}

pub fn natsort(target: &mut Value, _args: &[Value]) -> Result<Value> {
    natural_sort("natsort", target, false)
}

pub fn natcasesort(target: &mut Value, _args: &[Value]) -> Result<Value> {
    natural_sort("natcasesort", target, true)
}

