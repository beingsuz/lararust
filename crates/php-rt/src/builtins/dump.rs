use std::cell::RefCell;
use std::collections::HashMap;

use super::args::Args;
use super::shortest_float;
use crate::class::Visibility;
use crate::{Error, Key, Result, Value};

thread_local! {
    static IDS: RefCell<(HashMap<usize, usize>, usize)> = RefCell::new((HashMap::new(), 0));
}

fn address(value: &Value) -> usize {
    match value {
        Value::Object(o) => std::sync::Arc::as_ptr(&o.0) as *const () as usize,
        _ => 0,
    }
}

pub fn object_number(value: &Value) -> usize {
    let key = address(value);
    IDS.with(|ids| {
        let mut ids = ids.borrow_mut();
        if let Some(found) = ids.0.get(&key) {
            return *found;
        }
        ids.1 += 1;
        let next = ids.1;
        ids.0.insert(key, next);
        next
    })
}

fn indent(out: &mut String, count: usize) {
    out.extend(std::iter::repeat_n(' ', count));
}

fn object_entries(value: &Value) -> Vec<(Key, Value)> {
    let Value::Object(o) = value else { return Vec::new() };
    let props = crate::class::declared_props(value).or_else(|| o.to_array());
    match props {
        Some(Value::Array(a)) => a.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        _ => Vec::new(),
    }
}

fn is_enum(class_name: &str) -> bool {
    crate::class::class(class_name).is_some_and(|d| crate::class::is_a(d.name, "UnitEnum"))
}

fn resource_line(value: &Value) -> Option<String> {
    let Value::Object(o) = value else { return None };
    if o.class() != crate::fs::stream::CLASS {
        return None;
    }
    let id = crate::fs::stream::resource_id(value).unwrap_or(0);
    let kind = if crate::fs::stream::is_open(value) {
        crate::fs::stream::resource_kind(value).unwrap_or("Unknown")
    } else {
        "Unknown"
    };
    Some(format!("resource({id}) of type ({kind})"))
}

fn dump(value: &Value, level: usize, out: &mut String, seen: &mut Vec<usize>) {
    if level > 1 {
        indent(out, level - 1);
    }
    match value {
        Value::Null => out.push_str("NULL\n"),
        Value::Bool(b) => out.push_str(&format!("bool({b})\n")),
        Value::Int(i) => out.push_str(&format!("int({i})\n")),
        Value::Float(f) => out.push_str(&format!("float({})\n", shortest_float(*f))),
        Value::Str(s) => {
            out.push_str(&format!("string({}) \"", crate::bytes::byte_len(s)));
            out.push_str(s);
            out.push_str("\"\n");
        }
        Value::Array(items) => {
            out.push_str(&format!("array({}) {{\n", items.len()));
            for (key, item) in items.iter() {
                indent(out, level + 1);
                match key {
                    Key::Int(i) => out.push_str(&format!("[{i}]=>\n")),
                    Key::Str(s) => out.push_str(&format!("[\"{s}\"]=>\n")),
                }
                dump(item, level + 2, out, seen);
            }
            if level > 1 {
                indent(out, level - 1);
            }
            out.push_str("}\n");
        }
        Value::Object(o) => {
            if let Some(line) = resource_line(value) {
                out.push_str(&line);
                out.push('\n');
                return;
            }
            if is_enum(o.class()) {
                out.push_str(&format!("enum({}::{})\n", o.class(), value.prop("name").to_php_string()));
                return;
            }
            let id = address(value);
            if seen.contains(&id) {
                out.push_str("*RECURSION*\n");
                return;
            }
            let entries = object_entries(value);
            out.push_str(&format!("object({})#{} ({}) {{\n", o.class(), object_number(value), entries.len()));
            seen.push(id);
            let class_name = o.class().to_owned();
            for (key, item) in entries {
                indent(out, level + 1);
                let name = key.to_string();
                match crate::class::property_scope(&class_name, &name) {
                    (Visibility::Protected, _) => out.push_str(&format!("[\"{name}\":protected]=>\n")),
                    (Visibility::Private, owner) => out.push_str(&format!("[\"{name}\":\"{owner}\":private]=>\n")),
                    _ => match key {
                        Key::Int(i) => out.push_str(&format!("[{i}]=>\n")),
                        Key::Str(_) => out.push_str(&format!("[\"{name}\"]=>\n")),
                    },
                }
                dump(&item, level + 2, out, seen);
            }
            seen.pop();
            if level > 1 {
                indent(out, level - 1);
            }
            out.push_str("}\n");
        }
    }
}

pub fn var_dump(args: &[Value]) -> Result<Value> {
    if args.is_empty() {
        return Err(Error::of("ArgumentCountError", "var_dump() expects at least 1 argument, 0 given"));
    }
    let mut out = String::new();
    for value in args {
        dump(value, 1, &mut out, &mut Vec::new());
    }
    crate::sapi::write(&out);
    Ok(Value::Null)
}

pub fn printf(args: &[Value]) -> Result<Value> {
    if args.is_empty() {
        return Err(Error::of("ArgumentCountError", "printf() expects at least 1 argument, 0 given"));
    }
    let a = Args::new("printf", args);
    let text = super::format::format_values(&a.string(0, "format")?, &args[1..], false)?;
    let length = crate::bytes::byte_len(&text) as i64;
    crate::sapi::write(&text);
    Ok(Value::Int(length))
}

pub fn vprintf(args: &[Value]) -> Result<Value> {
    if args.len() != 2 {
        return Err(Error::of("ArgumentCountError", format!("vprintf() expects exactly 2 arguments, {} given", args.len())));
    }
    let a = Args::new("vprintf", args);
    let values: Vec<Value> = a.array(1, "values")?.values().cloned().collect();
    let text = super::format::format_values(&a.string(0, "format")?, &values, true)?;
    let length = crate::bytes::byte_len(&text) as i64;
    crate::sapi::write(&text);
    Ok(Value::Int(length))
}
