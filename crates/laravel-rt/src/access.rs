use std::sync::Arc;

use php_rt::{Array, Key, Value};

use crate::util::{array_merge, collection_items, explode_dots, key_segments};

pub fn accessible_items(target: &Value) -> Option<Arc<Array>> {
    match target {
        Value::Array(a) => Some(a.clone()),
        other => collection_items(other),
    }
}

fn step(target: &Value, segment: &Value) -> Option<Value> {
    if let Some(items) = accessible_items(target) {
        return items.get(segment).cloned();
    }
    match target {
        Value::Object(o) => {
            let found = o.get(&segment.to_php_string());
            (!found.is_null()).then_some(found)
        }
        _ => None,
    }
}

fn resolve_marker(target: &Value, segment: &Value) -> Value {
    let items = accessible_items(target).unwrap_or_default();
    match segment {
        Value::Str(s) if s == "\\*" => Value::Str("*".into()),
        Value::Str(s) if s == "\\{first}" => Value::Str("{first}".into()),
        Value::Str(s) if s == "\\{last}" => Value::Str("{last}".into()),
        Value::Str(s) if s == "{first}" => items.first().map_or(Value::Null, |(k, _)| k.to_value()),
        Value::Str(s) if s == "{last}" => items.last().map_or(Value::Null, |(k, _)| k.to_value()),
        other => other.clone(),
    }
}

fn is_wildcard(segment: &Value) -> bool {
    matches!(segment, Value::Str(s) if s == "*")
}

fn iterable_items(target: &Value) -> Option<Arc<Array>> {
    accessible_items(target)
}

fn collapse_arrays(results: &Array) -> Value {
    let arrays: Vec<Arc<Array>> = results
        .values()
        .filter_map(|v| match v {
            Value::Array(a) => Some(a.clone()),
            other => collection_items(other),
        })
        .collect();
    let refs: Vec<&Array> = arrays.iter().map(|a| a.as_ref()).collect();
    Value::from(array_merge(&refs))
}

fn walk(target: &Value, segments: &[Value], default: &Value) -> Option<Value> {
    let Some((segment, rest)) = segments.split_first() else {
        return Some(target.clone());
    };
    if segment.is_null() {
        return Some(target.clone());
    }
    if is_wildcard(segment) {
        return walk_wildcard(target, rest);
    }
    let segment = resolve_marker(target, segment);
    let next = step(target, &segment)?;
    walk(&next, rest, default)
}

fn walk_wildcard(target: &Value, rest: &[Value]) -> Option<Value> {
    let items = iterable_items(target)?;
    let mut results = Array::new();
    for (_, item) in items.iter() {
        results.push(walk(item, rest, &Value::Null).unwrap_or_default());
    }
    if rest.iter().any(is_wildcard) {
        return Some(collapse_arrays(&results));
    }
    Some(Value::from(results))
}

pub fn data_get_opt(target: &Value, key: &Value, default: &Value) -> Option<Value> {
    if key.is_null() {
        return Some(target.clone());
    }
    walk(target, &key_segments(key), default)
}

pub fn data_get_or_null(target: &Value, key: &Value) -> Value {
    data_get_opt(target, key, &Value::Null).unwrap_or_default()
}

pub fn arr_get_opt(array: &Value, key: &Value) -> Option<Value> {
    let items = accessible_items(array)?;
    if key.is_null() {
        return Some(array.clone());
    }
    if let Some(v) = items.get(key) {
        return Some(v.clone());
    }
    let text = key.to_php_string();
    if !text.contains('.') {
        return None;
    }
    let mut current = array.clone();
    for segment in explode_dots(&text) {
        current = accessible_items(&current)?.get(&segment)?.clone();
    }
    Some(current)
}

pub fn arr_has(array: &Value, keys: &[Value]) -> bool {
    let Some(items) = accessible_items(array) else { return false };
    if items.is_empty() || keys.is_empty() {
        return false;
    }
    keys.iter().all(|key| arr_has_one(array, &items, key))
}

fn arr_has_one(array: &Value, items: &Array, key: &Value) -> bool {
    if items.contains_key(key) {
        return true;
    }
    let mut current = array.clone();
    for segment in explode_dots(&key.to_php_string()) {
        let Some(next) = accessible_items(&current).and_then(|i| i.get(&segment).cloned()) else {
            return false;
        };
        current = next;
    }
    true
}

pub fn set_path(target: &mut Array, segments: &[Value], value: Value) {
    let Some((first, rest)) = segments.split_first() else { return };
    if rest.is_empty() {
        target.insert(first.clone(), value);
        return;
    }
    let existing = target.get(first).cloned();
    let mut child = match existing {
        Some(Value::Array(a)) => (*a).clone(),
        _ => Array::new(),
    };
    set_path(&mut child, rest, value);
    target.insert(first.clone(), Value::from(child));
}

pub fn arr_set(array: &Value, key: &Value, value: Value) -> Value {
    if key.is_null() {
        return value;
    }
    let mut target = (*array.to_array()).clone();
    set_path(&mut target, &explode_dots(&key.to_php_string()), value);
    Value::from(target)
}

pub fn forget_path(target: &mut Array, segments: &[Value]) {
    let Some((first, rest)) = segments.split_first() else { return };
    if rest.is_empty() {
        target.remove(first);
        return;
    }
    let Some(Value::Array(child)) = target.get(first).cloned() else { return };
    let mut child = (*child).clone();
    forget_path(&mut child, rest);
    target.insert(first.clone(), Value::from(child));
}

pub fn arr_forget(array: &Value, keys: &[Value]) -> Value {
    let mut target = (*array.to_array()).clone();
    for key in keys {
        if target.contains_key(key) {
            target.remove(key);
            continue;
        }
        forget_path(&mut target, &explode_dots(&key.to_php_string()));
    }
    Value::from(target)
}

pub fn flatten_into(items: &Array, depth: Option<i64>, out: &mut Array) {
    for (_, item) in items.iter() {
        let item = match collection_items(item) {
            Some(inner) => Value::Array(inner),
            None => item.clone(),
        };
        let Value::Array(inner) = item else {
            out.push(item);
            continue;
        };
        if depth == Some(1) {
            inner.values().for_each(|v| out.push(v.clone()));
        } else {
            flatten_into(&inner, depth.map(|d| d - 1), out);
        }
    }
}

pub fn dot_into(data: &Array, prefix: &str, depth: Option<i64>, level: i64, out: &mut Array) {
    for (key, value) in data.iter() {
        let name = format!("{prefix}{key}");
        match value {
            Value::Array(inner) if !inner.is_empty() && depth.is_none_or(|d| level < d) => {
                dot_into(inner, &format!("{name}."), depth, level + 1, out)
            }
            other => out.insert(Value::Str(name), other.clone()),
        }
    }
}

pub fn only_keys(array: &Array, keys: &[Value]) -> Array {
    let wanted: Vec<Key> = keys.iter().map(Key::from_value).collect();
    let mut out = Array::new();
    for (key, value) in array.iter() {
        if wanted.contains(key) {
            out.insert_key(key.clone(), value.clone());
        }
    }
    out
}
