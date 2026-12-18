use std::sync::Arc;

use super::args::{Args, given_name, validate_callback};
use super::array::array_value;
use super::array_ref::array_of;
use super::support::{arity, value_error};
use crate::{Array, BoxFuture, Error, Key, Result, Value, invoke};

pub fn array_change_key_case(args: &[Value]) -> Result<Value> {
    let a = arity("array_change_key_case", args, 1, 2)?;
    let array = a.array(0, "array")?;
    let mode = a.int_or(1, "case", 0)?;
    let upper = mode == 1;
    let mut out = Array::new();
    for (key, value) in array.iter() {
        let key = match key {
            Key::Str(s) if upper => Key::Str(s.to_ascii_uppercase()),
            Key::Str(s) if mode == 0 => Key::Str(s.to_ascii_lowercase()),
            other => other.clone(),
        };
        out.insert_key(key, value.clone());
    }
    Ok(array_value(out))
}

fn arrays_of(func: &'static str, args: &[Value], count: usize) -> Result<Vec<Arc<Array>>> {
    let a = arity(func, args, 1, usize::MAX)?;
    (0..count).map(|i| a.array(i, if i == 0 { "array" } else { "" })).collect()
}

fn assoc_filter(func: &'static str, args: &[Value], keep_when_found: bool) -> Result<Value> {
    let arrays = arrays_of(func, args, args.len())?;
    let (base, others) = arrays.split_first().ok_or_else(|| Error::of("ArgumentCountError", format!("{func}() expects at least 1 argument, 0 given")))?;
    let same = |k: &Key, v: &Value, other: &Array| other.get_key(k).is_some_and(|w| w.to_php_string() == v.to_php_string());
    let mut out = Array::new();
    for (key, value) in base.iter() {
        let keep = if keep_when_found { others.iter().all(|o| same(key, value, o)) } else { !others.iter().any(|o| same(key, value, o)) };
        if keep {
            out.insert_key(key.clone(), value.clone());
        }
    }
    Ok(array_value(out))
}

pub fn array_diff_assoc(args: &[Value]) -> Result<Value> {
    assoc_filter("array_diff_assoc", args, false)
}

pub fn array_intersect_assoc(args: &[Value]) -> Result<Value> {
    assoc_filter("array_intersect_assoc", args, true)
}

fn replace_into(base: &mut Array, replacement: &Array) {
    for (key, value) in replacement.iter() {
        let merged = match (base.get_key(key), value) {
            (Some(Value::Array(existing)), Value::Array(incoming)) => {
                let mut nested = (**existing).clone();
                replace_into(&mut nested, incoming);
                array_value(nested)
            }
            _ => value.clone(),
        };
        base.insert_key(key.clone(), merged);
    }
}

pub fn array_replace_recursive(args: &[Value]) -> Result<Value> {
    if args.is_empty() {
        return Err(Error::of("ArgumentCountError", "array_replace_recursive() expects at least 1 argument, 0 given"));
    }
    let arrays = arrays_of("array_replace_recursive", args, args.len())?;
    let mut out = (*arrays[0]).clone();
    for replacement in &arrays[1..] {
        replace_into(&mut out, replacement);
    }
    Ok(array_value(out))
}

#[derive(Clone, Copy, PartialEq)]
enum Compare {
    Values,
    Keys,
    Assoc,
}

fn callback_error(error: Error) -> Error {
    match error {
        Error::Exception { class, message, code, response, thrown } => {
            Error::Exception { class, message: message.replacen(" ($callback)", "", 1), code, response, thrown }
        }
        other => other,
    }
}

async fn equal(callable: &Value, a: &Value, b: &Value) -> Result<bool> {
    Ok(invoke(callable, vec![a.clone(), b.clone()]).await?.to_int() == 0)
}

async fn user_set(func: &'static str, args: &[Value], compare: Compare, intersect: bool) -> Result<Value> {
    if args.len() < 2 {
        let given = args.len();
        return Err(Error::of(
            "ArgumentCountError",
            format!("{func}() expects at least 2 arguments, {given} given"),
        ));
    }
    let a = Args::new(func, args);
    let callable = a.value(args.len() - 1);
    validate_callback(func, args.len(), false, &callable).map_err(callback_error)?;
    let arrays = (0..args.len() - 1).map(|i| a.array(i, if i == 0 { "array" } else { "" })).collect::<Result<Vec<_>>>()?;
    let (base, others) = arrays.split_first().ok_or_else(|| value_error(format!("{func}(): no arrays")))?;
    let mut out = Array::new();
    for (key, value) in base.iter() {
        let mut found_in_all = true;
        let mut found_in_any = false;
        for other in others {
            let mut found = false;
            for (other_key, other_value) in other.iter() {
                let hit = match compare {
                    Compare::Values => equal(&callable, value, other_value).await?,
                    Compare::Keys => equal(&callable, &key.to_value(), &other_key.to_value()).await?,
                    Compare::Assoc => {
                        value.to_php_string() == other_value.to_php_string() && equal(&callable, &key.to_value(), &other_key.to_value()).await?
                    }
                };
                if hit {
                    found = true;
                    break;
                }
            }
            found_in_all &= found;
            found_in_any |= found;
        }
        if if intersect { found_in_all } else { !found_in_any } {
            out.insert_key(key.clone(), value.clone());
        }
    }
    Ok(array_value(out))
}

pub async fn array_udiff(args: &[Value]) -> Result<Value> {
    user_set("array_udiff", args, Compare::Values, false).await
}

pub async fn array_uintersect(args: &[Value]) -> Result<Value> {
    user_set("array_uintersect", args, Compare::Values, true).await
}

pub async fn array_diff_ukey(args: &[Value]) -> Result<Value> {
    user_set("array_diff_ukey", args, Compare::Keys, false).await
}

pub async fn array_intersect_ukey(args: &[Value]) -> Result<Value> {
    user_set("array_intersect_ukey", args, Compare::Keys, true).await
}

pub async fn array_diff_uassoc(args: &[Value]) -> Result<Value> {
    user_set("array_diff_uassoc", args, Compare::Assoc, false).await
}

pub async fn array_intersect_uassoc(args: &[Value]) -> Result<Value> {
    user_set("array_intersect_uassoc", args, Compare::Assoc, true).await
}

fn walk<'a>(array: &'a mut Array, callable: &'a Value, extra: Option<&'a Value>) -> BoxFuture<'a, Result<()>> {
    Box::pin(async move {
        let keys: Vec<Key> = array.keys().cloned().collect();
        for key in keys {
            let mut value = array.get_key(&key).cloned().unwrap_or_default();
            if matches!(value, Value::Array(_)) {
                walk(value.array_mut()?, callable, extra).await?;
                array.insert_key(key, value);
                continue;
            }
            let mut call_args = vec![value, key.to_value()];
            call_args.extend(extra.cloned());
            let (_, updated) = crate::invoke_ref(callable, call_args).await?;
            if let Some(item) = updated.into_iter().next() {
                array.insert_key(key, item);
            }
        }
        Ok(())
    })
}

pub async fn array_walk_recursive(target: &mut Value, args: &[Value]) -> Result<Value> {
    if args.is_empty() || args.len() > 2 {
        let given = args.len() + 1;
        let (word, bound) = if args.is_empty() { ("at least", 2) } else { ("at most", 3) };
        return Err(Error::of("ArgumentCountError", format!("array_walk_recursive() expects {word} {bound} arguments, {given} given")));
    }
    let callable = args[0].clone();
    validate_callback("array_walk_recursive", 2, false, &callable)?;
    if !matches!(target, Value::Array(_)) {
        return Err(Error::type_error(format!(
            "array_walk_recursive(): Argument #1 ($array) must be of type array, {} given",
            given_name(target)
        )));
    }
    let array = array_of("array_walk_recursive", target)?;
    walk(array, &callable, args.get(1)).await?;
    Ok(Value::Bool(true))
}
