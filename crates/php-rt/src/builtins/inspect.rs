use super::support::arity;
use super::var_export_float;
use crate::{Key, Result, Value};

fn spaces(out: &mut String, count: usize) {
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

fn address(value: &Value) -> usize {
    match value {
        Value::Object(o) => std::sync::Arc::as_ptr(&o.0) as *const () as usize,
        _ => 0,
    }
}

fn print_hash(entries: Vec<(String, Value)>, indent: usize, out: &mut String, seen: &mut Vec<usize>) {
    spaces(out, indent);
    out.push_str("(\n");
    for (key, value) in entries {
        spaces(out, indent + 4);
        out.push('[');
        out.push_str(&key);
        out.push_str("] => ");
        print_value(&value, indent + 8, out, seen);
        out.push('\n');
    }
    spaces(out, indent);
    out.push_str(")\n");
}

fn print_value(value: &Value, indent: usize, out: &mut String, seen: &mut Vec<usize>) {
    match value {
        Value::Array(items) => {
            out.push_str("Array\n");
            print_hash(items.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(), indent, out, seen);
        }
        Value::Object(o) => {
            out.push_str(o.class());
            out.push_str(" Object\n");
            let id = address(value);
            if seen.contains(&id) {
                out.push_str(" *RECURSION*");
                return;
            }
            seen.push(id);
            let class_name = o.class().to_owned();
            let labeled = object_entries(value)
                .into_iter()
                .map(|(key, value)| {
                    let name = key.to_string();
                    let label = match crate::class::property_scope(&class_name, &name) {
                        (crate::class::Visibility::Protected, _) => format!("{name}:protected"),
                        (crate::class::Visibility::Private, owner) => format!("{name}:{owner}:private"),
                        _ => name,
                    };
                    (label, value)
                })
                .collect();
            print_hash(labeled, indent, out, seen);
            seen.pop();
        }
        other => out.push_str(&other.to_php_string()),
    }
}

fn emit(rendered: String, return_it: bool, when_printed: Value) -> Value {
    if return_it {
        return Value::Str(rendered);
    }
    crate::sapi::write(&rendered);
    when_printed
}

pub fn print_r(args: &[Value]) -> Result<Value> {
    let a = arity("print_r", args, 1, 2)?;
    let mut out = String::new();
    print_value(&a.value(0), 0, &mut out, &mut Vec::new());
    Ok(emit(out, a.bool_or(1, "return", false)?, Value::Bool(true)))
}

fn export_string(s: &str, out: &mut String) {
    out.push('\'');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\0' => out.push_str("' . \"\\0\" . '"),
            other => out.push(other),
        }
    }
    out.push('\'');
}

fn export_value(value: &Value, level: usize, out: &mut String, seen: &mut Vec<usize>) {
    match value {
        Value::Null => out.push_str("NULL"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Int(i) if *i == i64::MIN => out.push_str("-9223372036854775807-1"),
        Value::Int(i) => out.push_str(&i.to_string()),
        Value::Float(f) => out.push_str(&var_export_float(*f)),
        Value::Str(s) => export_string(s, out),
        Value::Array(items) => {
            if level > 1 {
                out.push('\n');
                spaces(out, level - 1);
            }
            out.push_str("array (\n");
            for (key, item) in items.iter() {
                spaces(out, level + 1);
                match key {
                    Key::Int(i) => out.push_str(&i.to_string()),
                    Key::Str(s) => export_string(s, out),
                }
                out.push_str(" => ");
                export_value(item, level + 2, out, seen);
                out.push_str(",\n");
            }
            if level > 1 {
                spaces(out, level - 1);
            }
            out.push(')');
        }
        Value::Object(o) => {
            let id = address(value);
            if seen.contains(&id) {
                out.push_str("NULL");
                return;
            }
            if level > 1 {
                out.push('\n');
                spaces(out, level - 1);
            }
            let standard = o.class() == "stdClass";
            if standard {
                out.push_str("(object) array(\n");
            } else {
                out.push('\\');
                out.push_str(o.class());
                out.push_str("::__set_state(array(\n");
            }
            seen.push(id);
            for (key, item) in object_entries(value) {
                spaces(out, level + 2);
                export_string(&key.to_string(), out);
                out.push_str(" => ");
                export_value(&item, level + 2, out, seen);
                out.push_str(",\n");
            }
            seen.pop();
            if level > 1 {
                spaces(out, level - 1);
            }
            out.push_str(if standard { ")" } else { "))" });
        }
    }
}

pub fn var_export(args: &[Value]) -> Result<Value> {
    let a = arity("var_export", args, 1, 2)?;
    let mut out = String::new();
    export_value(&a.value(0), 1, &mut out, &mut Vec::new());
    Ok(emit(out, a.bool_or(1, "return", false)?, Value::Null))
}
