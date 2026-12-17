use std::sync::Arc;

use php_rt::{Array, Key, Result, Value};

use crate::access::{
    accessible_items, arr_forget, arr_get_opt, arr_has, arr_set, dot_into, flatten_into, only_keys,
};
use crate::collection::Collection;
use crate::collection_query::pluck_values;
use crate::util::{
    arg, array_merge, array_of, array_slice, call2, has_arg, implode, int_or, list, resolve, text, unwrap_items,
};

pub async fn call(method: &str, a: Vec<Value>) -> Option<Result<Value>> {
    if let Some(r) = reading(method, &a).await {
        return Some(r);
    }
    if let Some(r) = transforming(method, &a).await {
        return Some(r);
    }
    shaping(method, &a).map(Ok)
}

fn wrap_value(value: &Value) -> Value {
    match value {
        Value::Null => Value::from(Array::new()),
        Value::Array(_) => value.clone(),
        other => list(vec![other.clone()]),
    }
}

fn keys_of(value: &Value) -> Vec<Value> {
    match value {
        Value::Array(a) => a.values().cloned().collect(),
        Value::Null => Vec::new(),
        other => vec![other.clone()],
    }
}

async fn reading(method: &str, a: &[Value]) -> Option<Result<Value>> {
    match method {
        "get" => Some(get(a).await),
        "has" => Some(Ok(Value::Bool(arr_has(&arg(a, 0), &keys_of(&arg(a, 1)))))),
        "hasAny" => Some(Ok(Value::Bool(has_any(a)))),
        "exists" => Some(Ok(Value::Bool(exists(a)))),
        "accessible" => Some(Ok(Value::Bool(accessible_items(&arg(a, 0)).is_some()))),
        "first" => Some(first(a).await),
        "last" => Some(last(a).await),
        "isAssoc" => Some(Ok(Value::Bool(!array_of(&arg(a, 0)).is_list()))),
        "isList" => Some(Ok(Value::Bool(array_of(&arg(a, 0)).is_list()))),
        "join" => Some(Ok(Value::Str(join(a)))),
        "query" => Some(Ok(Value::Str(query(&array_of(&arg(a, 0)))))),
        _ => None,
    }
}

async fn get(a: &[Value]) -> Result<Value> {
    match arr_get_opt(&arg(a, 0), &arg(a, 1)) {
        Some(v) => Ok(v),
        None => resolve(arg(a, 2)).await,
    }
}

fn has_any(a: &[Value]) -> bool {
    let keys = keys_of(&arg(a, 1));
    let array = arg(a, 0);
    keys.iter().any(|k| arr_has(&array, std::slice::from_ref(k)))
}

fn exists(a: &[Value]) -> bool {
    accessible_items(&arg(a, 0)).is_some_and(|items| items.contains_key(&arg(a, 1)))
}

async fn first(a: &[Value]) -> Result<Value> {
    let items = array_of(&arg(a, 0));
    let callback = arg(a, 1);
    if callback.is_null() {
        return match items.first() {
            Some((_, v)) => Ok(v.clone()),
            None => resolve(arg(a, 2)).await,
        };
    }
    for (key, value) in items.iter() {
        if call2(&callback, value.clone(), key.to_value()).await?.truthy() {
            return Ok(value.clone());
        }
    }
    resolve(arg(a, 2)).await
}

async fn last(a: &[Value]) -> Result<Value> {
    let items = array_of(&arg(a, 0));
    let callback = arg(a, 1);
    if callback.is_null() {
        return match items.last() {
            Some((_, v)) => Ok(v.clone()),
            None => resolve(arg(a, 2)).await,
        };
    }
    for (key, value) in items.iter().rev() {
        if call2(&callback, value.clone(), key.to_value()).await?.truthy() {
            return Ok(value.clone());
        }
    }
    resolve(arg(a, 2)).await
}

fn join(a: &[Value]) -> String {
    let items = array_of(&arg(a, 0));
    let glue = text(a, 1);
    let final_glue = text(a, 2);
    if final_glue.is_empty() || items.len() < 2 {
        return implode(&glue, &items);
    }
    let head = array_slice(&items, 0, Some(items.len() as i64 - 1));
    let last = items.last().map(|(_, v)| v.to_php_string()).unwrap_or_default();
    format!("{}{final_glue}{last}", implode(&glue, &head))
}

fn encode_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn query_scalar(value: &Value) -> Option<String> {
    match value {
        Value::Null | Value::Array(_) | Value::Object(_) => None,
        Value::Bool(b) => Some(if *b { "1".into() } else { "0".into() }),
        other => Some(other.to_php_string()),
    }
}

fn query_pairs(array: &Array, prefix: Option<&str>, out: &mut Vec<String>) {
    for (key, value) in array.iter() {
        let name = match prefix {
            Some(p) => format!("{p}[{key}]"),
            None => key.to_string(),
        };
        match value {
            Value::Array(inner) => query_pairs(inner, Some(&name), out),
            other => {
                if let Some(text) = query_scalar(other) {
                    out.push(format!("{}={}", encode_component(&name), encode_component(&text)));
                }
            }
        }
    }
}

fn query(array: &Array) -> String {
    let mut parts = Vec::new();
    query_pairs(array, None, &mut parts);
    parts.join("&")
}

async fn transforming(method: &str, a: &[Value]) -> Option<Result<Value>> {
    match method {
        "pluck" => Some(pluck_values(&array_of(&arg(a, 0)), &arg(a, 1), &arg(a, 2)).await.map(Value::from)),
        "where" => Some(filter_where(a).await),
        "map" => Some(map(a).await),
        "sort" | "sortDesc" | "keyBy" | "mapWithKeys" => Some(via_collection(method, a).await),
        _ => None,
    }
}

async fn filter_where(a: &[Value]) -> Result<Value> {
    let callback = arg(a, 1);
    let mut out = Array::new();
    for (key, value) in array_of(&arg(a, 0)).iter() {
        if call2(&callback, value.clone(), key.to_value()).await?.truthy() {
            out.insert_key(key.clone(), value.clone());
        }
    }
    Ok(Value::from(out))
}

async fn map(a: &[Value]) -> Result<Value> {
    let callback = arg(a, 1);
    let mut out = Array::new();
    for (key, value) in array_of(&arg(a, 0)).iter() {
        out.insert_key(key.clone(), call2(&callback, value.clone(), key.to_value()).await?);
    }
    Ok(Value::from(out))
}

async fn via_collection(method: &str, a: &[Value]) -> Result<Value> {
    let collection = Collection::make(array_of(&arg(a, 0)));
    let target = match method {
        "sort" => "sortBy",
        "sortDesc" => "sortByDesc",
        other => other,
    };
    let result = collection.call(target, vec![arg(a, 1)]).await?;
    result.call("all", Vec::new()).await
}

fn shaping(method: &str, a: &[Value]) -> Option<Value> {
    let array = arg(a, 0);
    match method {
        "set" => Some(arr_set(&array, &arg(a, 1), arg(a, 2))),
        "only" => Some(Value::from(only_keys(&array_of(&array), &keys_of(&arg(a, 1))))),
        "except" | "forget" => Some(arr_forget(&array, &keys_of(&arg(a, 1)))),
        "wrap" => Some(wrap_value(&array)),
        "flatten" => Some(flatten(a)),
        "dot" => Some(dot(a)),
        "undot" => Some(undot(&array)),
        "collapse" => Some(collapse(&array)),
        "divide" => Some(divide(&array_of(&array))),
        "add" => Some(add(a)),
        "prepend" => Some(prepend(a)),
        "take" => Some(take(a)),
        "whereNotNull" => Some(where_not_null(&array_of(&array))),
        _ => None,
    }
}

fn flatten(a: &[Value]) -> Value {
    let depth = match a.get(1) {
        Some(Value::Int(i)) => Some(*i),
        _ => None,
    };
    let mut out = Array::new();
    flatten_into(&array_of(&arg(a, 0)), depth, &mut out);
    Value::from(out)
}

fn dot(a: &[Value]) -> Value {
    let mut out = Array::new();
    let depth = match a.get(2) {
        Some(Value::Int(d)) => Some(*d),
        _ => None,
    };
    dot_into(&array_of(&arg(a, 0)), &text(a, 1), depth, 0, &mut out);
    Value::from(out)
}

fn undot(array: &Value) -> Value {
    let mut out = Value::from(Array::new());
    for (key, value) in array_of(array).iter() {
        out = arr_set(&out, &key.to_value(), value.clone());
    }
    out
}

fn collapse(array: &Value) -> Value {
    let arrays: Vec<Arc<Array>> = array_of(array)
        .values()
        .filter_map(|v| match unwrap_items(v) {
            Value::Array(a) => Some(a),
            _ => None,
        })
        .collect();
    let refs: Vec<&Array> = arrays.iter().map(|a| a.as_ref()).collect();
    Value::from(array_merge(&refs))
}

fn divide(array: &Array) -> Value {
    list(vec![
        list(array.keys().map(Key::to_value).collect()),
        list(array.values().cloned().collect()),
    ])
}

fn add(a: &[Value]) -> Value {
    let array = arg(a, 0);
    if arr_get_opt(&array, &arg(a, 1)).is_none_or(|v| v.is_null()) {
        return arr_set(&array, &arg(a, 1), arg(a, 2));
    }
    array
}

fn prepend(a: &[Value]) -> Value {
    let items = array_of(&arg(a, 0));
    let mut out = Array::new();
    if has_arg(a, 2) {
        out.insert(arg(a, 2), arg(a, 1));
        for (k, v) in items.iter() {
            if !out.contains_key(&k.to_value()) {
                out.insert_key(k.clone(), v.clone());
            }
        }
        return Value::from(out);
    }
    out.push(arg(a, 1));
    for (k, v) in items.iter() {
        match k {
            Key::Int(_) => out.push(v.clone()),
            Key::Str(_) => out.insert_key(k.clone(), v.clone()),
        }
    }
    Value::from(out)
}

fn take(a: &[Value]) -> Value {
    let items = array_of(&arg(a, 0));
    let limit = int_or(a, 1, 0);
    if limit < 0 {
        return Value::from(array_slice(&items, limit, Some(limit.abs())).renumbered());
    }
    Value::from(array_slice(&items, 0, Some(limit)).renumbered())
}

fn where_not_null(items: &Array) -> Value {
    let mut out = Array::new();
    for (key, value) in items.iter() {
        if !value.is_null() {
            out.insert_key(key.clone(), value.clone());
        }
    }
    Value::from(out)
}
