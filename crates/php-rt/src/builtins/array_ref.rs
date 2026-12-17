use std::cmp::Ordering;

use super::args::{Args, given_name};
use super::array::array_value;
use super::sort::{Entry, flag_compare, stable_sort};
use crate::{Array, Error, Key, Result, Value};

pub fn array_of<'a>(func: &str, target: &'a mut Value) -> Result<&'a mut Array> {
    if !matches!(target, Value::Array(_)) {
        return Err(Error::type_error(format!(
            "{func}(): Argument #1 ($array) must be of type array, {} given",
            given_name(target)
        )));
    }
    target.array_mut()
}

pub fn entries_of(array: &Array) -> Vec<Entry> {
    array.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
}

pub fn rebuilt(entries: Vec<Entry>, keep_keys: bool) -> Array {
    if keep_keys {
        Array::from_pairs(entries)
    } else {
        Array::from_values(entries.into_iter().map(|(_, v)| v))
    }
}

#[derive(Clone, Copy)]
struct SortMode {
    by_key: bool,
    reverse: bool,
    keep_keys: bool,
}

fn sort_in_place(func: &'static str, target: &mut Value, args: &[Value], mode: SortMode) -> Result<Value> {
    let flags = Args::new(func, args).int_or(0, "flags", 0)?;
    let array = array_of(func, target)?;
    let compare = |a: &Entry, b: &Entry| -> Result<Ordering> {
        let (x, y) = if mode.reverse { (b, a) } else { (a, b) };
        Ok(if mode.by_key {
            flag_compare(&x.0.to_value(), &y.0.to_value(), flags)
        } else {
            flag_compare(&x.1, &y.1, flags)
        })
    };
    let sorted = stable_sort(entries_of(array), compare)?;
    *array = rebuilt(sorted, mode.keep_keys);
    Ok(Value::Bool(true))
}

pub fn sort(target: &mut Value, args: &[Value]) -> Result<Value> {
    sort_in_place("sort", target, args, SortMode { by_key: false, reverse: false, keep_keys: false })
}

pub fn rsort(target: &mut Value, args: &[Value]) -> Result<Value> {
    sort_in_place("rsort", target, args, SortMode { by_key: false, reverse: true, keep_keys: false })
}

pub fn asort(target: &mut Value, args: &[Value]) -> Result<Value> {
    sort_in_place("asort", target, args, SortMode { by_key: false, reverse: false, keep_keys: true })
}

pub fn arsort(target: &mut Value, args: &[Value]) -> Result<Value> {
    sort_in_place("arsort", target, args, SortMode { by_key: false, reverse: true, keep_keys: true })
}

pub fn ksort(target: &mut Value, args: &[Value]) -> Result<Value> {
    sort_in_place("ksort", target, args, SortMode { by_key: true, reverse: false, keep_keys: true })
}

pub fn krsort(target: &mut Value, args: &[Value]) -> Result<Value> {
    sort_in_place("krsort", target, args, SortMode { by_key: true, reverse: true, keep_keys: true })
}

pub fn array_push(target: &mut Value, args: &[Value]) -> Result<Value> {
    let array = array_of("array_push", target)?;
    args.iter().for_each(|v| array.push(v.clone()));
    Ok(Value::Int(array.len() as i64))
}

pub fn array_pop(target: &mut Value, _args: &[Value]) -> Result<Value> {
    Ok(array_of("array_pop", target)?.pop().unwrap_or_default())
}

pub fn array_shift(target: &mut Value, _args: &[Value]) -> Result<Value> {
    Ok(array_of("array_shift", target)?.shift().unwrap_or_default())
}

pub fn array_unshift(target: &mut Value, args: &[Value]) -> Result<Value> {
    let array = array_of("array_unshift", target)?;
    let mut rebuilt = Array::from_values(args.iter().cloned());
    for (key, value) in array.iter() {
        match key {
            Key::Int(_) => rebuilt.push(value.clone()),
            Key::Str(_) => rebuilt.insert_key(key.clone(), value.clone()),
        }
    }
    *array = rebuilt;
    Ok(Value::Int(array.len() as i64))
}

pub fn array_splice(target: &mut Value, args: &[Value]) -> Result<Value> {
    let a = Args::checked("array_splice", args)?;
    let array = array_of("array_splice", target)?;
    let (start, end) = super::string::substr_range(array.len(), a.int(0, "offset")?, a.opt_int(1, "length")?);
    let replacement = a.get(2).map(|v| v.to_array()).unwrap_or_default();
    let (mut kept, mut removed) = (Array::new(), Array::new());
    let place = |into: &mut Array, key: &Key, value: &Value| match key {
        Key::Int(_) => into.push(value.clone()),
        Key::Str(_) => into.insert_key(key.clone(), value.clone()),
    };
    for (index, (key, value)) in array.iter().enumerate() {
        if index == start {
            replacement.values().for_each(|v| kept.push(v.clone()));
        }
        if (start..end).contains(&index) {
            place(&mut removed, key, value);
        } else {
            place(&mut kept, key, value);
        }
    }
    if start >= array.len() {
        replacement.values().for_each(|v| kept.push(v.clone()));
    }
    *array = kept;
    Ok(array_value(removed))
}

pub fn end(target: &mut Value, _args: &[Value]) -> Result<Value> {
    Ok(array_of("end", target)?.last().map_or(Value::Bool(false), |(_, v)| v.clone()))
}

pub fn reset(target: &mut Value, _args: &[Value]) -> Result<Value> {
    Ok(array_of("reset", target)?.first().map_or(Value::Bool(false), |(_, v)| v.clone()))
}


pub fn key(args: &[Value]) -> Result<Value> {
    let mut target = args.first().cloned().unwrap_or_default();
    Ok(array_of("key", &mut target)?.first().map_or(Value::Null, |(k, _)| k.to_value()))
}

pub fn current(args: &[Value]) -> Result<Value> {
    let mut target = args.first().cloned().unwrap_or_default();
    Ok(array_of("current", &mut target)?.first().map_or(Value::Bool(false), |(_, v)| v.clone()))
}
