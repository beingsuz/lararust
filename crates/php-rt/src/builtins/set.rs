use std::collections::HashSet;

use super::args::Args;
use super::array::array_value;
use crate::{Array, Key, Result, Value};

fn string_sets(func: &'static str, args: &[Value]) -> Result<(std::sync::Arc<Array>, Vec<HashSet<String>>)> {
    let a = Args::checked(func, args)?;
    let base = a.array(0, "array")?;
    let others = (1..args.len())
        .map(|i| a.array(i, "").map(|o| o.values().map(Value::to_php_string).collect()))
        .collect::<Result<Vec<_>>>()?;
    Ok((base, others))
}

fn key_sets(func: &'static str, args: &[Value]) -> Result<(std::sync::Arc<Array>, Vec<std::sync::Arc<Array>>)> {
    let a = Args::checked(func, args)?;
    let base = a.array(0, "array")?;
    let others = (1..args.len()).map(|i| a.array(i, "")).collect::<Result<Vec<_>>>()?;
    Ok((base, others))
}

fn keep_where(base: &Array, keep: impl Fn(&Key, &Value) -> bool) -> Value {
    array_value(Array::from_pairs(base.iter().filter(|(k, v)| keep(k, v)).map(|(k, v)| (k.clone(), v.clone()))))
}

pub fn array_diff(args: &[Value]) -> Result<Value> {
    let (base, others) = string_sets("array_diff", args)?;
    Ok(keep_where(&base, |_, v| {
        let text = v.to_php_string();
        !others.iter().any(|set| set.contains(&text))
    }))
}

pub fn array_intersect(args: &[Value]) -> Result<Value> {
    let (base, others) = string_sets("array_intersect", args)?;
    Ok(keep_where(&base, |_, v| {
        let text = v.to_php_string();
        others.iter().all(|set| set.contains(&text))
    }))
}

pub fn array_diff_key(args: &[Value]) -> Result<Value> {
    let (base, others) = key_sets("array_diff_key", args)?;
    Ok(keep_where(&base, |k, _| !others.iter().any(|o| o.get_key(k).is_some())))
}

pub fn array_intersect_key(args: &[Value]) -> Result<Value> {
    let (base, others) = key_sets("array_intersect_key", args)?;
    Ok(keep_where(&base, |k, _| others.iter().all(|o| o.get_key(k).is_some())))
}
