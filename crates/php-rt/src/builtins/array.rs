use std::sync::Arc;

use super::args::Args;
use crate::value::{Numeric, leading_numeric};
use crate::{Array, Error, Key, Result, Value};

pub fn array_value(array: Array) -> Value {
    Value::Array(Arc::new(array))
}

pub fn string_key(value: &Value) -> Key {
    match value {
        Value::Int(i) => Key::Int(*i),
        other => Key::from_str(&other.to_php_string()),
    }
}

fn count_recursive(array: &Array) -> i64 {
    array
        .values()
        .map(|v| 1 + v.as_array().map_or(0, count_recursive))
        .sum()
}

pub fn count(args: &[Value]) -> Result<Value> {
    match args.first() {
        Some(Value::Array(a)) => {
            let recursive = args.get(1).is_some_and(|m| m.to_int() == 1);
            Ok(Value::Int(if recursive { count_recursive(a) } else { a.len() as i64 }))
        }
        Some(Value::Object(o)) if o.instance_of("Countable") => {
            let object = o.clone();
            Ok(Value::Int(crate::class::block_on(object.call("count", vec![]))?.to_int()))
        }
        Some(Value::Object(o)) if o.class().ends_with("Collection") && o.to_array().is_some() => {
            Ok(Value::Int(o.to_array().and_then(|a| a.as_array().map(|a| a.len() as i64)).unwrap_or(0)))
        }
        other => Err(Error::type_error(format!(
            "count(): Argument #1 ($value) must be of type Countable|array, {} given",
            other.map_or_else(|| "null".into(), super::args::given_name)
        ))),
    }
}

pub fn sizeof(args: &[Value]) -> Result<Value> {
    count(args).map_err(|e| match e {
        Error::Exception { class, message, code, response, thrown } => {
            Error::Exception { class, message: message.replacen("count()", "sizeof()", 1), code, response, thrown }
        }
        other => other,
    })
}

pub fn array_keys(args: &[Value]) -> Result<Value> {
    let a = Args::checked("array_keys", args)?;
    let array = a.array(0, "array")?;
    let strict = a.bool_or(2, "strict", false)?;
    let keys = array.iter().filter(|(_, v)| match a.get(1) {
        None => true,
        Some(needle) if strict => v.strict_eq(needle),
        Some(needle) => v.loose_eq(needle),
    });
    Ok(Value::from(keys.map(|(k, _)| k.to_value()).collect::<Vec<_>>()))
}

pub fn array_values(args: &[Value]) -> Result<Value> {
    let array = Args::checked("array_values", args)?.array(0, "array")?;
    Ok(Value::from(array.values().cloned().collect::<Vec<_>>()))
}

fn collect_arrays(func: &'static str, args: &[Value]) -> Result<Vec<Arc<Array>>> {
    let a = Args::checked(func, args)?;
    (0..args.len()).map(|i| a.array(i, "")).collect()
}

fn merge_into(out: &mut Array, source: &Array) {
    for (key, value) in source.iter() {
        match key {
            Key::Int(_) => out.push(value.clone()),
            Key::Str(_) => out.insert_key(key.clone(), value.clone()),
        }
    }
}

pub fn array_merge(args: &[Value]) -> Result<Value> {
    let mut out = Array::new();
    for array in collect_arrays("array_merge", args)? {
        merge_into(&mut out, &array);
    }
    Ok(array_value(out))
}

fn merge_recursive_into(out: &mut Array, source: &Array) {
    for (key, value) in source.iter() {
        let Key::Str(_) = key else {
            out.push(value.clone());
            continue;
        };
        let Some(existing) = out.get_key(key).cloned() else {
            out.insert_key(key.clone(), value.clone());
            continue;
        };
        let mut merged = match &existing {
            Value::Array(inner) => (**inner).clone(),
            other => Array::from_values([other.clone()]),
        };
        match value {
            Value::Array(inner) => merge_recursive_into(&mut merged, inner),
            other => merged.push(other.clone()),
        }
        out.insert_key(key.clone(), array_value(merged));
    }
}

pub fn array_merge_recursive(args: &[Value]) -> Result<Value> {
    let mut out = Array::new();
    for array in collect_arrays("array_merge_recursive", args)? {
        merge_recursive_into(&mut out, &array);
    }
    Ok(array_value(out))
}

pub fn array_replace(args: &[Value]) -> Result<Value> {
    let mut arrays = collect_arrays("array_replace", args)?.into_iter();
    let mut out = arrays.next().map(|a| (*a).clone()).unwrap_or_default();
    for array in arrays {
        for (key, value) in array.iter() {
            out.insert_key(key.clone(), value.clone());
        }
    }
    Ok(array_value(out))
}

pub fn array_combine(args: &[Value]) -> Result<Value> {
    let a = Args::checked("array_combine", args)?;
    let (keys, values) = (a.array(0, "keys")?, a.array(1, "values")?);
    if keys.len() != values.len() {
        return Err(Error::of(
            "ValueError",
            "array_combine(): Argument #1 ($keys) and argument #2 ($values) must have the same number of elements",
        ));
    }
    let pairs = keys.values().zip(values.values()).map(|(k, v)| (string_key(k), v.clone()));
    Ok(array_value(Array::from_pairs(pairs)))
}

pub fn array_flip(args: &[Value]) -> Result<Value> {
    let array = Args::checked("array_flip", args)?.array(0, "array")?;
    let pairs = array
        .iter()
        .filter(|(_, v)| matches!(v, Value::Int(_) | Value::Str(_)))
        .map(|(k, v)| (string_key(v), k.to_value()));
    Ok(array_value(Array::from_pairs(pairs)))
}

pub fn array_fill(args: &[Value]) -> Result<Value> {
    let a = Args::checked("array_fill", args)?;
    let (start, count) = (a.int(0, "start_index")?, a.int(1, "count")?);
    if count < 0 {
        return Err(Error::of("ValueError", "array_fill(): Argument #2 ($count) must be greater than or equal to 0"));
    }
    let value = a.value(2);
    let pairs = (0..count).map(|i| (Key::Int(start.wrapping_add(i)), value.clone()));
    Ok(array_value(Array::from_pairs(pairs)))
}

pub fn array_fill_keys(args: &[Value]) -> Result<Value> {
    let a = Args::checked("array_fill_keys", args)?;
    let keys = a.array(0, "keys")?;
    let value = a.value(1);
    Ok(array_value(Array::from_pairs(keys.values().map(|k| (string_key(k), value.clone())))))
}

pub fn array_key_exists(args: &[Value]) -> Result<Value> {
    let a = Args::checked("array_key_exists", args)?;
    let array = a.array(1, "array")?;
    Ok(Value::Bool(array.contains_key(&a.value(0))))
}

pub fn key_exists(args: &[Value]) -> Result<Value> {
    array_key_exists(args)
}

pub fn array_key_first(args: &[Value]) -> Result<Value> {
    let array = Args::checked("array_key_first", args)?.array(0, "array")?;
    Ok(array.first().map_or(Value::Null, |(k, _)| k.to_value()))
}

pub fn array_key_last(args: &[Value]) -> Result<Value> {
    let array = Args::checked("array_key_last", args)?.array(0, "array")?;
    Ok(array.last().map_or(Value::Null, |(k, _)| k.to_value()))
}

fn matches_needle(needle: &Value, candidate: &Value, strict: bool) -> bool {
    if strict { candidate.strict_eq(needle) } else { candidate.loose_eq(needle) }
}

pub fn in_array(args: &[Value]) -> Result<Value> {
    let a = Args::checked("in_array", args)?;
    let haystack = a.array(1, "haystack")?;
    let strict = a.bool_or(2, "strict", false)?;
    let needle = a.value(0);
    Ok(Value::Bool(haystack.values().any(|v| matches_needle(&needle, v, strict))))
}

pub fn array_search(args: &[Value]) -> Result<Value> {
    let a = Args::checked("array_search", args)?;
    let haystack = a.array(1, "haystack")?;
    let strict = a.bool_or(2, "strict", false)?;
    let needle = a.value(0);
    Ok(haystack
        .iter()
        .find(|(_, v)| matches_needle(&needle, v, strict))
        .map_or(Value::Bool(false), |(k, _)| k.to_value()))
}

pub fn array_slice(args: &[Value]) -> Result<Value> {
    let a = Args::checked("array_slice", args)?;
    let array = a.array(0, "array")?;
    let preserve = a.bool_or(3, "preserve_keys", false)?;
    let (start, end) = super::string::substr_range(array.len(), a.int(1, "offset")?, a.opt_int(2, "length")?);
    let mut out = Array::new();
    for (key, value) in array.iter().skip(start).take(end - start) {
        match key {
            Key::Int(_) if !preserve => out.push(value.clone()),
            _ => out.insert_key(key.clone(), value.clone()),
        }
    }
    Ok(array_value(out))
}

pub fn array_unique(args: &[Value]) -> Result<Value> {
    let a = Args::checked("array_unique", args)?;
    let array = a.array(0, "array")?;
    let flags = a.int_or(1, "flags", 2)?;
    let mut kept: Vec<(&Key, &Value)> = Vec::new();
    for (key, value) in array.iter() {
        let duplicate = kept.iter().any(|(_, seen)| match flags {
            0 => seen.loose_eq(value),
            1 => seen.to_float() == value.to_float(),
            _ => seen.to_php_string() == value.to_php_string(),
        });
        if !duplicate {
            kept.push((key, value));
        }
    }
    Ok(array_value(Array::from_pairs(kept.into_iter().map(|(k, v)| (k.clone(), v.clone())))))
}

pub fn array_reverse(args: &[Value]) -> Result<Value> {
    let a = Args::checked("array_reverse", args)?;
    let array = a.array(0, "array")?;
    let preserve = a.bool_or(1, "preserve_keys", false)?;
    let mut out = Array::new();
    for (key, value) in array.iter().rev() {
        match key {
            Key::Int(_) if !preserve => out.push(value.clone()),
            _ => out.insert_key(key.clone(), value.clone()),
        }
    }
    Ok(array_value(out))
}

fn to_number(value: &Value) -> Option<Value> {
    match value {
        Value::Array(_) | Value::Object(_) => None,
        Value::Int(_) | Value::Float(_) => Some(value.clone()),
        Value::Str(s) => Some(match leading_numeric(s) {
            Some((Numeric::Int(i), _)) => Value::Int(i),
            Some((Numeric::Float(f), _)) => Value::Float(f),
            None => Value::Int(0),
        }),
        other => Some(Value::Int(other.to_int())),
    }
}

fn fold_numbers(array: &Array, start: Value, combine: fn(&Value, &Value) -> Result<Value>) -> Result<Value> {
    let mut total = start;
    for number in array.values().filter_map(to_number) {
        total = combine(&total, &number)?;
    }
    Ok(total)
}

pub fn array_sum(args: &[Value]) -> Result<Value> {
    let array = Args::checked("array_sum", args)?.array(0, "array")?;
    fold_numbers(&array, Value::Int(0), Value::add)
}

pub fn array_product(args: &[Value]) -> Result<Value> {
    let array = Args::checked("array_product", args)?.array(0, "array")?;
    fold_numbers(&array, Value::Int(1), Value::mul)
}

fn row_field(row: &Value, field: &Value) -> Option<Value> {
    match row {
        Value::Array(a) => a.get(field).cloned(),
        Value::Object(o) => Some(o.get(&field.to_php_string())).filter(|v| !v.is_null()),
        _ => None,
    }
}

pub fn array_column(args: &[Value]) -> Result<Value> {
    let a = Args::checked("array_column", args)?;
    let rows = a.array(0, "array")?;
    let column = a.value(1);
    let index = a.value(2);
    let mut out = Array::new();
    for row in rows.values() {
        let value = if column.is_null() { Some(row.clone()) } else { row_field(row, &column) };
        let Some(value) = value else { continue };
        match row_field(row, &index).filter(|_| !index.is_null()) {
            Some(Value::Array(_) | Value::Object(_)) | None => out.push(value),
            Some(key) => out.insert_key(Key::from_value(&key), value),
        }
    }
    Ok(array_value(out))
}

pub fn array_chunk(args: &[Value]) -> Result<Value> {
    let a = Args::checked("array_chunk", args)?;
    let array = a.array(0, "array")?;
    let size = a.int(1, "length")?;
    let preserve = a.bool_or(2, "preserve_keys", false)?;
    if size < 1 {
        return Err(Error::of("ValueError", "array_chunk(): Argument #2 ($length) must be greater than 0"));
    }
    let mut chunks = Array::new();
    let mut current = Array::new();
    for (key, value) in array.iter() {
        if preserve { current.insert_key(key.clone(), value.clone()) } else { current.push(value.clone()) }
        if current.len() as i64 == size {
            chunks.push(array_value(std::mem::take(&mut current)));
        }
    }
    if !current.is_empty() {
        chunks.push(array_value(current));
    }
    Ok(array_value(chunks))
}

pub fn array_pad(args: &[Value]) -> Result<Value> {
    let a = Args::checked("array_pad", args)?;
    let array = a.array(0, "array")?;
    let length = a.int(1, "length")?;
    let fill = a.value(2);
    let missing = (length.unsigned_abs() as usize).saturating_sub(array.len());
    if missing == 0 {
        return Ok(array_value((*array).clone()));
    }
    let padding: Vec<Value> = std::iter::repeat_n(fill, missing).collect();
    let mut out = Array::new();
    if length < 0 {
        padding.iter().for_each(|v| out.push(v.clone()));
    }
    merge_into(&mut out, &array);
    if length > 0 {
        padding.iter().for_each(|v| out.push(v.clone()));
    }
    Ok(array_value(out))
}

pub fn array_count_values(args: &[Value]) -> Result<Value> {
    let array = Args::checked("array_count_values", args)?.array(0, "array")?;
    let mut out = Array::new();
    for value in array.values().filter(|v| matches!(v, Value::Int(_) | Value::Str(_))) {
        let entry = out.entry_mut(&string_key(value).to_value());
        *entry = Value::Int(entry.to_int() + 1);
    }
    Ok(array_value(out))
}

pub fn array_is_list(args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(Args::checked("array_is_list", args)?.array(0, "array")?.is_list()))
}
