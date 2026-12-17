use std::sync::Arc;

use php_rt::{Array, Key, Result, Value};

use crate::access::flatten_into;
use crate::collection::Collection;
use crate::util::{
    arg, array_merge, array_of, array_reverse_preserving, array_slice, entries, has_arg, implode, int_or, json_encode,
    opt_int, resolve, text, unwrap_items,
};

type Outcome = Option<Result<Value>>;

pub async fn call(c: &Collection, method: &str, a: &[Value]) -> Outcome {
    if let Some(r) = reading(c, method, a).await {
        return Some(r);
    }
    if let Some(r) = mutating(c, method, a) {
        return Some(r);
    }
    if let Some(r) = reshaping(c, method, a) {
        return Some(r);
    }
    combining(c, method, a)
}

async fn reading(c: &Collection, method: &str, a: &[Value]) -> Option<Result<Value>> {
    let items = c.items();
    Some(match method {
        "all" => Ok(Value::Array(items)),
        "toArray" | "jsonSerialize" => Ok(c.to_array_value()),
        "toJson" => Ok(Value::Str(json_encode(&c.to_array_value(), int_or(a, 0, 0) & 128 != 0))),
        "__toString" => Ok(Value::Str(json_encode(&c.to_array_value(), false))),
        "count" => Ok(Value::Int(items.len() as i64)),
        "isEmpty" => Ok(Value::Bool(items.is_empty())),
        "isNotEmpty" => Ok(Value::Bool(!items.is_empty())),
        "containsOneItem" => Ok(Value::Bool(items.len() == 1)),
        "keys" => Ok(c.fresh(Array::from_values(items.keys().map(Key::to_value)))),
        "values" => Ok(c.fresh(Array::from_values(items.values().cloned()))),
        "toBase" | "collect" => Ok(c.fresh((*items).clone())),
        "get" => return Some(get(&items, a).await),
        "has" => Ok(Value::Bool(key_args(a).iter().all(|k| items.contains_key(&null_to_empty(k))))),
        "hasAny" => Ok(Value::Bool(key_args(a).iter().any(|k| items.contains_key(&null_to_empty(k))))),
        "implode" => return Some(implode_items(c, a).await),
        "join" => return Some(join_items(c, a).await),
        _ => return None,
    })
}

fn null_to_empty(key: &Value) -> Value {
    if key.is_null() { Value::Str(String::new()) } else { key.clone() }
}

async fn get(items: &Array, a: &[Value]) -> Result<Value> {
    match items.get(&null_to_empty(&arg(a, 0))) {
        Some(v) => Ok(v.clone()),
        None => resolve(arg(a, 1)).await,
    }
}

pub fn key_args(a: &[Value]) -> Vec<Value> {
    match a.first() {
        Some(Value::Array(keys)) => keys.values().cloned().collect(),
        Some(other) if crate::util::is_collection(other) => array_of(other).values().cloned().collect(),
        _ => a.to_vec(),
    }
}

async fn implode_items(c: &Collection, a: &[Value]) -> Result<Value> {
    let items = c.items();
    let first = arg(a, 0);
    if crate::util::is_closure(&first) {
        let mapped = crate::collection_callbacks::map_values(&items, &first).await?;
        return Ok(Value::Str(implode(&text(a, 1), &mapped)));
    }
    let head = items.first().map(|(_, v)| v.clone());
    if matches!(head, Some(Value::Array(_) | Value::Object(_))) {
        let plucked = crate::collection_query::pluck_values(&items, &first, &Value::Null).await?;
        return Ok(Value::Str(implode(&text(a, 1), &plucked)));
    }
    Ok(Value::Str(implode(&text(a, 0), &items)))
}

async fn join_items(c: &Collection, a: &[Value]) -> Result<Value> {
    let items = c.items();
    let final_glue = text(a, 1);
    if final_glue.is_empty() {
        return Ok(Value::Str(implode(&text(a, 0), &items)));
    }
    match items.len() {
        0 => Ok(Value::Str(String::new())),
        1 => Ok(items.last().map(|(_, v)| v.clone()).unwrap_or_default()),
        n => {
            let head = array_slice(&items, 0, Some(n as i64 - 1));
            let last = items.last().map(|(_, v)| v.to_php_string()).unwrap_or_default();
            Ok(Value::Str(format!("{}{final_glue}{last}", implode(&text(a, 0), &head))))
        }
    }
}

fn mutating(c: &Collection, method: &str, a: &[Value]) -> Option<Result<Value>> {
    let mut items = (*c.items()).clone();
    let result = match method {
        "push" => {
            a.iter().for_each(|v| items.push(v.clone()));
            c.replace(items);
            c.this()
        }
        "put" | "offsetSet" => {
            put_item(&mut items, &arg(a, 0), arg(a, 1));
            c.replace(items);
            c.this()
        }
        "pop" => return Some(Ok(take_ends(c, items, a, true))),
        "shift" => return Some(Ok(take_ends(c, items, a, false))),
        "prepend" => {
            let updated = prepend_item(&items, a);
            c.replace(updated);
            c.this()
        }
        "pull" => {
            let removed = items.remove(&arg(a, 0));
            c.replace(items);
            removed.unwrap_or_else(|| arg(a, 1))
        }
        "forget" => {
            for key in key_args(a) {
                items.remove(&key);
            }
            c.replace(items);
            c.this()
        }
        "add" => {
            items.push(arg(a, 0));
            c.replace(items);
            c.this()
        }
        _ => return None,
    };
    Some(Ok(result))
}

fn put_item(items: &mut Array, key: &Value, value: Value) {
    if key.is_null() {
        items.push(value);
    } else {
        items.insert(key.clone(), value);
    }
}

fn prepend_item(items: &Array, a: &[Value]) -> Array {
    if !has_arg(a, 1) {
        let mut out = Array::new();
        out.push(arg(a, 0));
        for (key, value) in items.iter() {
            match key {
                Key::Int(_) => out.push(value.clone()),
                Key::Str(_) => out.insert_key(key.clone(), value.clone()),
            }
        }
        return out;
    }
    let key = arg(a, 1);
    let mut out = Array::new();
    out.insert(key.clone(), arg(a, 0));
    for (k, v) in items.iter() {
        if !out.contains_key(&k.to_value()) {
            out.insert_key(k.clone(), v.clone());
        }
    }
    out
}

fn take_ends(c: &Collection, mut items: Array, a: &[Value], from_end: bool) -> Value {
    let count = int_or(a, 0, 1);
    if count == 1 {
        let value = if from_end { items.pop() } else { items.shift() };
        c.replace(items);
        return value.unwrap_or_default();
    }
    if items.is_empty() {
        return c.fresh(Array::new());
    }
    let mut taken = Array::new();
    for _ in 0..count.min(items.len() as i64) {
        let value = if from_end { items.pop() } else { items.shift() };
        taken.push(value.unwrap_or_default());
    }
    c.replace(items);
    c.fresh(taken)
}

fn reshaping(c: &Collection, method: &str, a: &[Value]) -> Option<Result<Value>> {
    let items = c.items();
    let out = match method {
        "merge" => c.fresh(array_merge(&[&items, &array_of(&arg(a, 0))])),
        "concat" => c.fresh(array_merge(&[&items, &array_of(&arg(a, 0)).renumbered()])),
        "only" => only(c, &items, a),
        "except" => except(c, &items, a),
        "flip" => c.fresh(flip(&items)),
        "take" => take(c, &items, int_or(a, 0, 0)),
        "skip" => c.fresh(array_slice(&items, int_or(a, 0, 0), None)),
        "slice" => c.fresh(array_slice(&items, int_or(a, 0, 0), opt_int(a, 1))),
        "reverse" => c.fresh(array_reverse_preserving(&items)),
        "chunk" => chunk(c, &items, int_or(a, 0, 0), a.get(1).map(Value::truthy).unwrap_or(true)),
        "flatten" => flatten(c, &items, a),
        "collapse" => collapse(c, &items),
        "forPage" => {
            let per = int_or(a, 1, 0);
            let offset = ((int_or(a, 0, 1) - 1) * per).max(0);
            c.fresh(array_slice(&items, offset, Some(per)))
        }
        "pad" => c.fresh(pad(&items, int_or(a, 0, 0), arg(a, 1))),
        "nth" => c.fresh(nth(&items, int_or(a, 0, 1), int_or(a, 1, 0))),
        "splice" => return Some(Ok(splice(c, &items, a))),
        _ => return None,
    };
    Some(Ok(out))
}

fn only(c: &Collection, items: &Array, a: &[Value]) -> Value {
    if arg(a, 0).is_null() {
        return c.fresh(items.clone());
    }
    c.fresh(crate::access::only_keys(items, &key_args(a)))
}

fn except(c: &Collection, items: &Array, a: &[Value]) -> Value {
    if arg(a, 0).is_null() {
        return c.fresh(items.clone());
    }
    let forgotten = crate::access::arr_forget(&Value::Array(Arc::new(items.clone())), &key_args(a));
    c.fresh((*forgotten.to_array()).clone())
}

fn flip(items: &Array) -> Array {
    let mut out = Array::new();
    for (key, value) in items.iter() {
        if matches!(value, Value::Int(_) | Value::Str(_)) {
            out.insert(value.clone(), key.to_value());
        }
    }
    out
}

fn take(c: &Collection, items: &Array, limit: i64) -> Value {
    if limit < 0 {
        return c.fresh(array_slice(items, limit, Some(limit.abs())));
    }
    c.fresh(array_slice(items, 0, Some(limit)))
}

fn chunk(c: &Collection, items: &Array, size: i64, preserve: bool) -> Value {
    if size <= 0 {
        return c.fresh(Array::new());
    }
    let mut chunks = Array::new();
    let all = crate::util::entries(items);
    for part in all.chunks(size as usize) {
        let mut piece = Array::new();
        for (key, value) in part {
            if preserve {
                piece.insert_key(key.clone(), value.clone());
            } else {
                piece.push(value.clone());
            }
        }
        chunks.push(c.fresh(piece));
    }
    c.fresh(chunks)
}

fn flatten(c: &Collection, items: &Array, a: &[Value]) -> Value {
    let depth = match a.first() {
        Some(Value::Int(i)) => Some(*i),
        _ => None,
    };
    let mut out = Array::new();
    flatten_into(items, depth, &mut out);
    c.fresh(out)
}

fn collapse(c: &Collection, items: &Array) -> Value {
    let arrays: Vec<Arc<Array>> = items
        .values()
        .filter_map(|v| match unwrap_items(v) {
            Value::Array(a) => Some(a),
            _ => None,
        })
        .collect();
    let refs: Vec<&Array> = arrays.iter().map(|a| a.as_ref()).collect();
    c.fresh(array_merge(&refs))
}

fn pad(items: &Array, size: i64, value: Value) -> Array {
    let missing = size.abs() - items.len() as i64;
    if missing <= 0 {
        return items.clone();
    }
    let padding = Array::from_values((0..missing).map(|_| value.clone()));
    if size < 0 {
        return array_merge(&[&padding, items]);
    }
    array_merge(&[items, &padding])
}

fn nth(items: &Array, step: i64, offset: i64) -> Array {
    let mut out = Array::new();
    let mut position = 0;
    for (_, value) in items.iter() {
        if position >= offset && (position - offset) % step.max(1) == 0 {
            out.push(value.clone());
        }
        position += 1;
    }
    out
}

fn splice(c: &Collection, items: &Array, a: &[Value]) -> Value {
    let total = items.len() as i64;
    let offset = int_or(a, 0, 0);
    let start = if offset < 0 { (total + offset).max(0) } else { offset.min(total) };
    let length = opt_int(a, 1).map(|l| if l < 0 { (total + l - start).max(0) } else { l }).unwrap_or(total - start);
    let removed = array_slice(&entries_to_array(items), start, Some(length));
    let replacement = a.get(2).map(|v| (*array_of(v)).clone()).unwrap_or_default();
    let all = entries(items);
    let mut rebuilt = Array::new();
    let end = (start + length).min(total);
    for (i, (key, value)) in all.iter().enumerate() {
        if i as i64 == start {
            replacement.values().for_each(|v| rebuilt.push(v.clone()));
        }
        if (i as i64) < start || (i as i64) >= end {
            match key {
                Key::Int(_) => rebuilt.push(value.clone()),
                Key::Str(_) => rebuilt.insert_key(key.clone(), value.clone()),
            }
        }
    }
    if start >= total {
        replacement.values().for_each(|v| rebuilt.push(v.clone()));
    }
    c.replace(rebuilt);
    c.fresh(removed.renumbered())
}

fn entries_to_array(items: &Array) -> Array {
    items.clone()
}

fn combining(c: &Collection, method: &str, a: &[Value]) -> Option<Result<Value>> {
    let items = c.items();
    match method {
        "combine" => Some(combine(c, &items, &array_of(&arg(a, 0)))),
        "diff" => Some(Ok(diff(c, &items, &array_of(&arg(a, 0)), false))),
        "intersect" => Some(Ok(diff(c, &items, &array_of(&arg(a, 0)), true))),
        "diffKeys" => Some(Ok(diff_keys(c, &items, &array_of(&arg(a, 0)), false))),
        "intersectByKeys" => Some(Ok(diff_keys(c, &items, &array_of(&arg(a, 0)), true))),
        "zip" => Some(Ok(zip(c, &items, a))),
        _ => None,
    }
}

fn combine(c: &Collection, keys: &Array, values: &Array) -> Result<Value> {
    if keys.len() != values.len() {
        return Err(php_rt::Error::of(
            "ValueError",
            "array_combine(): Argument #1 ($keys) and argument #2 ($values) must have the same number of elements",
        ));
    }
    let mut out = Array::new();
    for (key, value) in keys.values().zip(values.values()) {
        out.insert(key.clone(), value.clone());
    }
    Ok(c.fresh(out))
}

fn diff(c: &Collection, items: &Array, other: &Array, keep_matches: bool) -> Value {
    let strings: Vec<String> = other.values().map(Value::to_php_string).collect();
    let mut out = Array::new();
    for (key, value) in items.iter() {
        if strings.contains(&value.to_php_string()) == keep_matches {
            out.insert_key(key.clone(), value.clone());
        }
    }
    c.fresh(out)
}

fn diff_keys(c: &Collection, items: &Array, other: &Array, keep_matches: bool) -> Value {
    let mut out = Array::new();
    for (key, value) in items.iter() {
        if other.get_key(key).is_some() == keep_matches {
            out.insert_key(key.clone(), value.clone());
        }
    }
    c.fresh(out)
}

fn zip(c: &Collection, items: &Array, a: &[Value]) -> Value {
    let others: Vec<Arc<Array>> = a.iter().map(array_of).collect();
    let longest = others.iter().map(|o| o.len()).chain([items.len()]).max().unwrap_or(0);
    let mut rows = Array::new();
    for i in 0..longest {
        let mut row = vec![items.values().nth(i).cloned().unwrap_or_default()];
        row.extend(others.iter().map(|o| o.values().nth(i).cloned().unwrap_or_default()));
        rows.push(c.fresh(Array::from_values(row)));
    }
    c.fresh(rows)
}
