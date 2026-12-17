use std::sync::Arc;

use php_rt::{Array, Result, Value};

use crate::access::{accessible_items, data_get_opt};
use crate::carbon::{Carbon, now_moment};
use crate::collection::Collection;
use crate::stringable::Stringable;
use crate::util::{arg, array_of, collection_items, has_arg, html_escape, is_closure, key_segments, resolve, text};

pub async fn call(name: &str, a: Vec<Value>) -> Option<Result<Value>> {
    match name {
        "collect" => Some(Ok(collection(arg(&a, 0)))),
        "now" => Some(Ok(Carbon::make(now_moment()))),
        "today" => Some(Ok(Carbon::make(now_moment().start_of_day()))),
        "str" => Some(Ok(Stringable::value(text(&a, 0)))),
        "data_get" => Some(data_get(&a).await),
        "data_set" => Some(Ok(data_set(&a))),
        "value" => Some(value(&a).await),
        "blank" => Some(Ok(Value::Bool(blank(&arg(&a, 0))))),
        "filled" => Some(Ok(Value::Bool(!blank(&arg(&a, 0))))),
        "head" => Some(Ok(edge(&arg(&a, 0), true))),
        "last" => Some(Ok(edge(&arg(&a, 0), false))),
        "tap" => Some(tap(&a).await),
        "with" => Some(with(&a).await),
        "class_basename" => Some(Ok(Value::Str(class_basename(&arg(&a, 0))))),
        "e" => Some(Ok(Value::Str(escape(&a)))),
        _ => None,
    }
}

pub fn collection(items: Value) -> Value {
    let array = match collection_items(&items) {
        Some(inner) => inner,
        None => match &items {
            Value::Null => Arc::new(Array::new()),
            Value::Array(a) => a.clone(),
            other => array_of(other),
        },
    };
    Collection::make(array)
}

async fn data_get(a: &[Value]) -> Result<Value> {
    let default = arg(a, 2);
    match data_get_opt(&arg(a, 0), &arg(a, 1), &default) {
        Some(v) => Ok(v),
        None => resolve(default).await,
    }
}

fn set_into(target: &Value, segments: &[Value], value: &Value, overwrite: bool) -> Value {
    let Some((segment, rest)) = segments.split_first() else { return value.clone() };
    if matches!(segment, Value::Str(s) if s == "*") {
        return set_wildcard(target, rest, value, overwrite);
    }
    let mut items = match accessible_items(target) {
        Some(existing) => (*existing).clone(),
        None => Array::new(),
    };
    if rest.is_empty() {
        if overwrite || !items.contains_key(segment) {
            items.insert(segment.clone(), value.clone());
        }
        return Value::from(items);
    }
    let child = items.get(segment).cloned().unwrap_or_else(|| Value::from(Array::new()));
    items.insert(segment.clone(), set_into(&child, rest, value, overwrite));
    Value::from(items)
}

fn set_wildcard(target: &Value, rest: &[Value], value: &Value, overwrite: bool) -> Value {
    let mut items = match accessible_items(target) {
        Some(existing) => (*existing).clone(),
        None => Array::new(),
    };
    let keys: Vec<Value> = items.keys().map(|k| k.to_value()).collect();
    for key in keys {
        let current = items.get(&key).cloned().unwrap_or_default();
        if rest.is_empty() {
            if overwrite {
                items.insert(key, value.clone());
            }
        } else {
            items.insert(key, set_into(&current, rest, value, overwrite));
        }
    }
    Value::from(items)
}

fn data_set(a: &[Value]) -> Value {
    let overwrite = a.get(3).map(Value::truthy).unwrap_or(true);
    set_into(&arg(a, 0), &key_segments(&arg(a, 1)), &arg(a, 2), overwrite)
}

async fn value(a: &[Value]) -> Result<Value> {
    let first = arg(a, 0);
    if is_closure(&first) {
        return php_rt::invoke(&first, a.iter().skip(1).cloned().collect()).await;
    }
    Ok(first)
}

fn php_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\n' | '\r' | '\t' | '\u{b}' | '\0')
}

pub fn blank(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Str(s) => s.trim_matches(php_whitespace).is_empty(),
        Value::Int(_) | Value::Float(_) | Value::Bool(_) => false,
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => match collection_items(v) {
            Some(items) => items.is_empty(),
            None => o.to_string().is_some_and(|s| s.trim_matches(php_whitespace).is_empty()),
        },
    }
}

fn edge(v: &Value, first: bool) -> Value {
    let items = array_of(v);
    let found = if first { items.first() } else { items.last() };
    found.map_or(Value::Bool(false), |(_, value)| value.clone())
}

async fn tap(a: &[Value]) -> Result<Value> {
    let callback = arg(a, 1);
    if !callback.is_null() {
        php_rt::invoke(&callback, vec![arg(a, 0)]).await?;
    }
    Ok(arg(a, 0))
}

async fn with(a: &[Value]) -> Result<Value> {
    if !has_arg(a, 1) || arg(a, 1).is_null() {
        return Ok(arg(a, 0));
    }
    php_rt::invoke(&arg(a, 1), vec![arg(a, 0)]).await
}

fn class_basename(v: &Value) -> String {
    let class = match v {
        Value::Object(o) => o.class().to_owned(),
        other => other.to_php_string(),
    };
    class.replace('\\', "/").rsplit('/').next().unwrap_or("").to_owned()
}

fn escape(a: &[Value]) -> String {
    let raw = text(a, 0);
    if a.get(1).is_some_and(|v| !v.truthy()) {
        return escape_without_double_encoding(&raw);
    }
    html_escape(&raw)
}

fn escape_without_double_encoding(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(pos) = rest.find('&') {
        out.push_str(&html_escape(&rest[..pos]));
        let tail = &rest[pos..];
        match tail.find(';').filter(|end| is_entity(&tail[1..*end])) {
            Some(end) => {
                out.push_str(&tail[..=end]);
                rest = &tail[end + 1..];
            }
            None => {
                out.push_str("&amp;");
                rest = &tail[1..];
            }
        }
    }
    out.push_str(&html_escape(rest));
    out
}

fn is_entity(body: &str) -> bool {
    if let Some(number) = body.strip_prefix('#') {
        return is_valid_numeric_entity(number);
    }
    crate::html_entities::NAMES.binary_search(&body).is_ok()
}

fn is_valid_numeric_entity(number: &str) -> bool {
    let (digits, radix) = match number.strip_prefix(['x', 'X']) {
        Some(hex) => (hex, 16),
        None => (number, 10),
    };
    !digits.is_empty() && u32::from_str_radix(digits, radix).ok().is_some_and(|code| char::from_u32(code).is_some())
}
