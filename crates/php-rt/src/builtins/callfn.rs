use super::preg::{bad_utf8, compile, find_all, limit_of, pattern_templates, replace_text};
use super::support::arity;
use crate::{Array, Error, Result, Value};

fn filtered(rules: &[(String, Option<String>)], subject: &str, limit: Option<usize>) -> Result<Option<String>> {
    let mut current = subject.to_owned();
    let mut matched = false;
    for (pattern, template) in rules {
        let Some(compiled) = compile(pattern) else { return Ok(None) };
        if bad_utf8(&compiled, &current) {
            return Ok(None);
        }
        matched |= !find_all(&compiled, &current, 0, limit).is_empty();
        current = replace_text(&compiled, &current, template.as_deref().unwrap_or(""), limit)?;
    }
    Ok(matched.then_some(current))
}

pub fn preg_filter(args: &[Value]) -> Result<Value> {
    let a = arity("preg_filter", args, 3, 5)?;
    let rules = pattern_templates("preg_filter", &a)?;
    let limit = limit_of(&a, 3)?;
    match a.value(2) {
        Value::Array(subjects) => {
            let mut out = Array::new();
            for (key, item) in subjects.iter() {
                if let Some(text) = filtered(&rules, &item.to_php_string(), limit)? {
                    out.insert_key(key.clone(), Value::Str(text));
                }
            }
            Ok(Value::from(out))
        }
        other => Ok(filtered(&rules, &other.to_php_string(), limit)?.map_or(Value::Null, Value::Str)),
    }
}

pub async fn preg_replace_callback_array(args: &[Value]) -> Result<Value> {
    let a = arity("preg_replace_callback_array", args, 2, 5)?;
    let map = a.array(0, "pattern")?;
    for (_, callback) in map.iter() {
        if super::args::validate_callback("preg_replace_callback_array", 1, false, callback).is_err() {
            return Err(Error::type_error("preg_replace_callback_array(): Argument #1 ($pattern) must contain only valid callbacks"));
        }
    }
    let limit = a.int_or(2, "limit", -1)?;
    let flags = a.int_or(4, "flags", 0)?;
    let mut subject = a.value(1);
    for (pattern, callback) in map.iter() {
        let step = [Value::Str(pattern.to_string()), callback.clone(), subject, Value::Int(limit), Value::Null, Value::Int(flags)];
        subject = super::preg::preg_replace_callback(&step).await?;
        if subject.is_null() {
            return Ok(Value::Null);
        }
    }
    Ok(subject)
}
