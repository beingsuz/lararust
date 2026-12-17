use std::cmp::Ordering;
use std::sync::Arc;

use php_rt::{Array, Error, Key, Result, Value};

pub const COLLECTION_CLASS: &str = "Illuminate\\Support\\Collection";
pub const STRINGABLE_CLASS: &str = "Illuminate\\Support\\Stringable";
pub const CARBON_CLASS: &str = "Carbon\\Carbon";

pub fn arg(args: &[Value], i: usize) -> Value {
    args.get(i).cloned().unwrap_or_default()
}

pub fn has_arg(args: &[Value], i: usize) -> bool {
    args.len() > i
}

pub fn text(args: &[Value], i: usize) -> String {
    arg(args, i).to_php_string()
}

pub fn opt_int(args: &[Value], i: usize) -> Option<i64> {
    match args.get(i) {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.to_int()),
    }
}

pub fn int_or(args: &[Value], i: usize, default: i64) -> i64 {
    opt_int(args, i).unwrap_or(default)
}

pub fn flag(args: &[Value], i: usize) -> bool {
    arg(args, i).truthy()
}

pub fn invalid_argument(message: impl Into<String>) -> Error {
    Error::of("InvalidArgumentException", message)
}

pub fn list(items: Vec<Value>) -> Value {
    Value::Array(Arc::new(Array::from_values(items)))
}

pub fn entries(array: &Array) -> Vec<(Key, Value)> {
    array.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
}

pub fn array_of(value: &Value) -> Arc<Array> {
    match value {
        Value::Array(a) => a.clone(),
        other => other.to_array(),
    }
}

pub fn is_closure(value: &Value) -> bool {
    match value {
        Value::Object(o) => o.class() == "Closure",
        Value::Array(a) => {
            a.len() == 2
                && matches!(a.get(&Value::Int(0)), Some(Value::Object(_)))
                && matches!(a.get(&Value::Int(1)), Some(Value::Str(_)))
        }
        _ => false,
    }
}

pub async fn resolve(value: Value) -> Result<Value> {
    if is_closure(&value) {
        return php_rt::invoke(&value, Vec::new()).await;
    }
    Ok(value)
}

pub async fn call2(callback: &Value, first: Value, second: Value) -> Result<Value> {
    php_rt::invoke(callback, vec![first, second]).await
}

pub fn is_collection(value: &Value) -> bool {
    matches!(value, Value::Object(o) if o.class() == COLLECTION_CLASS)
}

pub fn collection_items(value: &Value) -> Option<Arc<Array>> {
    match value {
        Value::Object(o) if o.class() == COLLECTION_CLASS => match o.get("__items") {
            Value::Array(a) => Some(a),
            _ => None,
        },
        _ => None,
    }
}

pub fn unwrap_items(value: &Value) -> Value {
    match collection_items(value) {
        Some(items) => Value::Array(items),
        None => value.clone(),
    }
}

pub fn php_compare(a: &Value, b: &Value) -> Ordering {
    a.compare(b).unwrap_or(Ordering::Equal)
}

pub fn in_array(needle: &Value, haystack: &Array, strict: bool) -> bool {
    haystack
        .values()
        .any(|v| if strict { v.strict_eq(needle) } else { v.loose_eq(needle) })
}

pub fn array_search(needle: &Value, haystack: &Array, strict: bool) -> Option<Key> {
    haystack
        .iter()
        .find(|(_, v)| if strict { v.strict_eq(needle) } else { v.loose_eq(needle) })
        .map(|(k, _)| k.clone())
}

pub fn array_merge(arrays: &[&Array]) -> Array {
    let mut out = Array::new();
    for array in arrays {
        for (key, value) in array.iter() {
            match key {
                Key::Int(_) => out.push(value.clone()),
                Key::Str(_) => out.insert_key(key.clone(), value.clone()),
            }
        }
    }
    out
}

pub fn array_slice(array: &Array, offset: i64, length: Option<i64>) -> Array {
    let total = array.len() as i64;
    let start = if offset < 0 { (total + offset).max(0) } else { offset.min(total) };
    let end = match length {
        None => total,
        Some(l) if l < 0 => (total + l).max(start),
        Some(l) => (start + l).min(total),
    };
    let mut out = Array::new();
    for (key, value) in array.iter().skip(start as usize).take((end - start).max(0) as usize) {
        out.insert_key(key.clone(), value.clone());
    }
    out
}

pub fn array_reverse_preserving(array: &Array) -> Array {
    let mut out = Array::new();
    for (key, value) in array.iter().rev() {
        out.insert_key(key.clone(), value.clone());
    }
    out
}

pub fn implode(glue: &str, array: &Array) -> String {
    array.values().map(Value::to_php_string).collect::<Vec<_>>().join(glue)
}

pub fn explode_dots(key: &str) -> Vec<Value> {
    key.split('.').map(|s| Value::Str(s.to_owned())).collect()
}

pub fn key_segments(key: &Value) -> Vec<Value> {
    match key {
        Value::Array(a) => a.values().cloned().collect(),
        other => explode_dots(&other.to_php_string()),
    }
}

pub fn into_array_key(value: &Value) -> Key {
    match value {
        Value::Object(o) => Key::from_str(&o.to_string().unwrap_or_default()),
        other => Key::from_value(other),
    }
}

pub fn json_escape(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' => out.push_str("\\/"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if (c as u32) < 0x80 => out.push(c),
            c => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
    }
    out.push('"');
}

fn json_float(f: f64) -> String {
    php_rt::builtins::shortest_float(f).replace('E', "e")
}

fn json_object(a: &Array, pretty: bool, depth: usize) -> String {
    let (open, close, items): (&str, &str, Vec<String>) = if a.is_list() {
        ("[", "]", a.values().map(|v| json_inner(v, pretty, depth + 1)).collect())
    } else {
        let mut parts = Vec::new();
        for (k, v) in a.iter() {
            let mut key = String::new();
            json_escape(&k.to_string(), &mut key);
            let sep = if pretty { ": " } else { ":" };
            parts.push(format!("{key}{sep}{}", json_inner(v, pretty, depth + 1)));
        }
        ("{", "}", parts)
    };
    join_json(open, close, items, pretty, depth)
}

fn join_json(open: &str, close: &str, items: Vec<String>, pretty: bool, depth: usize) -> String {
    if items.is_empty() {
        return format!("{open}{close}");
    }
    if !pretty {
        return format!("{open}{}{close}", items.join(","));
    }
    let inner = "    ".repeat(depth + 1);
    let outer = "    ".repeat(depth);
    let body = items.iter().map(|i| format!("{inner}{i}")).collect::<Vec<_>>().join(",\n");
    format!("{open}\n{body}\n{outer}{close}")
}

fn json_inner(value: &Value, pretty: bool, depth: usize) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => json_float(*f),
        Value::Str(s) => {
            let mut out = String::new();
            json_escape(s, &mut out);
            out
        }
        Value::Array(a) => json_object(a, pretty, depth),
        Value::Object(o) => match o.to_array() {
            Some(Value::Array(a)) => json_object(&a, pretty, depth),
            _ => match o.to_string() {
                Some(s) => json_inner(&Value::Str(s), pretty, depth),
                None => "{}".into(),
            },
        },
    }
}

pub fn json_encode(value: &Value, pretty: bool) -> String {
    json_inner(value, pretty, 0)
}

pub fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#039;"),
            c => out.push(c),
        }
    }
    out
}
