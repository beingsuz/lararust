use super::array::array_value;
use super::preg::{compile, last_error, matches_pattern};
use super::support::arity;
use crate::{Array, Result, Value};

pub fn preg_grep(args: &[Value]) -> Result<Value> {
    let a = arity("preg_grep", args, 2, 3)?;
    let pattern = a.string(0, "pattern")?;
    let items = a.array(1, "array")?;
    let invert = a.int_or(2, "flags", 0)? & 1 == 1;
    let Some(compiled) = compile(&pattern) else { return Ok(Value::Bool(false)) };
    let mut out = Array::new();
    for (key, value) in items.iter() {
        let subject = value.try_to_string()?;
        if matches_pattern(&compiled, &subject) != invert {
            out.insert_key(key.clone(), value.clone());
        }
    }
    Ok(array_value(out))
}

pub fn preg_last_error(args: &[Value]) -> Result<Value> {
    arity("preg_last_error", args, 0, 0)?;
    Ok(Value::Int(last_error()))
}

pub fn preg_last_error_msg(args: &[Value]) -> Result<Value> {
    arity("preg_last_error_msg", args, 0, 0)?;
    Ok(Value::Str(
        match last_error() {
            0 => "No error",
            1 => "Internal error",
            2 => "Backtrack limit exhausted",
            3 => "Recursion limit exhausted",
            4 => "Malformed UTF-8 characters, possibly incorrectly encoded",
            5 => "The offset did not correspond to the beginning of a valid UTF-8 code point",
            6 => "JIT stack limit exhausted",
            _ => "Unknown error",
        }
        .into(),
    ))
}
