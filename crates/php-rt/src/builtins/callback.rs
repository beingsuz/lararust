use std::cmp::Ordering;

use super::args::{Args, given_name, validate_callback};
use super::array::array_value;
use super::array_ref::{array_of, entries_of, rebuilt};
use super::sort::{Entry, stable_sort_async};
use crate::{Array, Error, Result, Value, invoke};

async fn user_compare(callable: &Value, a: &Value, b: &Value) -> Result<Ordering> {
    let verdict = invoke(callable, vec![a.clone(), b.clone()]).await?;
    let number = match verdict {
        Value::Bool(true) => 1,
        Value::Bool(false) => {
            let swapped = invoke(callable, vec![b.clone(), a.clone()]).await?;
            if swapped.truthy() { -1 } else { 0 }
        }
        other => other.to_int(),
    };
    Ok(number.cmp(&0))
}

async fn user_sort(func: &'static str, target: &mut Value, args: &[Value], by_key: bool, keep_keys: bool) -> Result<Value> {
    let callable = Args::new(func, args).value(0);
    validate_callback(func, 2, false, &callable)?;
    let array = array_of(func, target)?;
    let compare = |a: Entry, b: Entry| -> crate::BoxFuture<'static, Result<Ordering>> {
        let callable = callable.clone();
        Box::pin(async move {
            if by_key {
                user_compare(&callable, &a.0.to_value(), &b.0.to_value()).await
            } else {
                user_compare(&callable, &a.1, &b.1).await
            }
        })
    };
    let sorted = stable_sort_async(entries_of(array), compare).await?;
    *array = rebuilt(sorted, keep_keys);
    Ok(Value::Bool(true))
}

pub async fn usort(target: &mut Value, args: &[Value]) -> Result<Value> {
    user_sort("usort", target, args, false, false).await
}

pub async fn uasort(target: &mut Value, args: &[Value]) -> Result<Value> {
    user_sort("uasort", target, args, false, true).await
}

pub async fn uksort(target: &mut Value, args: &[Value]) -> Result<Value> {
    user_sort("uksort", target, args, true, true).await
}


pub async fn array_filter(args: &[Value]) -> Result<Value> {
    let a = Args::checked("array_filter", args)?;
    let array = a.array(0, "array")?;
    let callable = a.value(1);
    let mode = a.int_or(2, "mode", 0)?;
    if !callable.is_null() {
        validate_callback("array_filter", 2, true, &callable)?;
    }
    let mut out = Array::new();
    for (key, value) in array.iter() {
        let keep = if callable.is_null() {
            value.truthy()
        } else {
            let call_args = match mode {
                2 => vec![key.to_value()],
                1 => vec![value.clone(), key.to_value()],
                _ => vec![value.clone()],
            };
            invoke(&callable, call_args).await?.truthy()
        };
        if keep {
            out.insert_key(key.clone(), value.clone());
        }
    }
    Ok(array_value(out))
}

pub async fn array_reduce(args: &[Value]) -> Result<Value> {
    let a = Args::checked("array_reduce", args)?;
    let array = a.array(0, "array")?;
    let callable = a.value(1);
    let mut carry = a.value(2);
    validate_callback("array_reduce", 2, false, &callable)?;
    for value in array.values() {
        carry = invoke(&callable, vec![carry, value.clone()]).await?;
    }
    Ok(carry)
}

pub async fn array_walk(target: &mut Value, args: &[Value]) -> Result<Value> {
    let callable = Args::checked("array_walk", args)?.value(0);
    let array = array_of("array_walk", target)?;
    let entries = entries_of(array);
    for (key, value) in entries {
        let mut call_args = vec![value, key.to_value()];
        call_args.extend(args.get(1).cloned());
        let (_, updated) = crate::invoke_ref(&callable, call_args).await?;
        if let Some(item) = updated.into_iter().next() {
            array_of("array_walk", target)?.insert_key(key.clone(), item);
        }
    }
    Ok(Value::Bool(true))
}

fn zip_arrays(arrays: &[std::sync::Arc<Array>]) -> Vec<Vec<Value>> {
    let longest = arrays.iter().map(|a| a.len()).max().unwrap_or(0);
    let columns: Vec<Vec<Value>> = arrays.iter().map(|a| a.values().cloned().collect()).collect();
    (0..longest)
        .map(|row| columns.iter().map(|c| c.get(row).cloned().unwrap_or_default()).collect())
        .collect()
}

pub async fn array_map(args: &[Value]) -> Result<Value> {
    let a = Args::checked("array_map", args)?;
    let callable = a.value(0);
    if !callable.is_null() {
        validate_callback("array_map", 1, true, &callable)?;
    }
    let arrays = (1..args.len())
        .map(|i| a.array(i, if args.len() == 2 { "array" } else { "" }))
        .collect::<Result<Vec<_>>>()?;
    if arrays.is_empty() {
        return Err(Error::of("ArgumentCountError", "array_map() expects at least 2 arguments, 1 given"));
    }
    if let [single] = arrays.as_slice() {
        if callable.is_null() {
            return Ok(array_value((**single).clone()));
        }
        let mut out = Array::new();
        for (key, value) in single.iter() {
            out.insert_key(key.clone(), invoke(&callable, vec![value.clone()]).await?);
        }
        return Ok(array_value(out));
    }
    let mut out = Array::new();
    for row in zip_arrays(&arrays) {
        out.push(if callable.is_null() { Value::from(row) } else { invoke(&callable, row).await? });
    }
    Ok(array_value(out))
}

pub async fn call_user_func(args: &[Value]) -> Result<Value> {
    let a = Args::checked("call_user_func", args)?;
    validate_callback("call_user_func", 1, false, &a.value(0))?;
    invoke(&a.value(0), args.iter().skip(1).cloned().collect()).await
}

pub async fn call_user_func_array(args: &[Value]) -> Result<Value> {
    let a = Args::checked("call_user_func_array", args)?;
    validate_callback("call_user_func_array", 1, false, &a.value(0))?;
    let list = match a.get(1) {
        Some(Value::Array(list)) if list.is_list() => list.values().cloned().collect(),
        Some(Value::Array(list)) => {
            let (mut positional, named) = crate::named::split_spread(list);
            positional.extend(named);
            positional
        }
        Some(other) => {
            return Err(Error::type_error(format!(
                "call_user_func_array(): Argument #2 ($args) must be of type array, {} given",
                given_name(other)
            )));
        }
        None => Vec::new(),
    };
    invoke(&a.value(0), list).await
}


pub async fn iterator_to_array(args: &[crate::Value]) -> crate::Result<crate::Value> {
    let preserve = args.get(1).is_none_or(crate::Value::truthy);
    let mut iterator = crate::Iter::new(crate::arg(args, 0));
    let mut out = crate::Array::new();
    while let Some((key, value)) = iterator.next().await? {
        if preserve {
            out.insert(key, value);
        } else {
            out.push(value);
        }
    }
    Ok(crate::Value::from(out))
}

pub async fn iterator_count(args: &[crate::Value]) -> crate::Result<crate::Value> {
    let mut iterator = crate::Iter::new(crate::arg(args, 0));
    let mut count = 0;
    while iterator.next().await?.is_some() {
        count += 1;
    }
    Ok(crate::Value::Int(count))
}
