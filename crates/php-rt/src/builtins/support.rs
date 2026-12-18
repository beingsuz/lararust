use super::args::Args;
use crate::value::{Numeric, numeric_string};
use crate::{Error, Result, Value};

fn plural(n: usize) -> &'static str {
    if n == 1 { "argument" } else { "arguments" }
}

pub fn arity<'a>(func: &'static str, list: &'a [Value], min: usize, max: usize) -> Result<Args<'a>> {
    let given = list.len();
    let (bound, word) = if given < min {
        (min, if min == max { "exactly" } else { "at least" })
    } else if given > max {
        (max, if min == max { "exactly" } else { "at most" })
    } else {
        return Ok(Args { func, list });
    };
    Err(Error::of("ArgumentCountError", format!("{func}() expects {word} {bound} {}, {given} given", plural(bound))))
}

pub fn float(a: &Args, i: usize, name: &str) -> Result<f64> {
    match a.list.get(i) {
        None | Some(Value::Null) => Ok(0.0),
        Some(Value::Int(n)) => Ok(*n as f64),
        Some(Value::Float(f)) => Ok(*f),
        Some(Value::Bool(b)) => Ok(f64::from(u8::from(*b))),
        Some(Value::Str(s)) => match numeric_string(s) {
            Some(Numeric::Int(n)) => Ok(n as f64),
            Some(Numeric::Float(f)) => Ok(f),
            None => Err(a.mismatch(i, name, "float")),
        },
        Some(_) => Err(a.mismatch(i, name, "float")),
    }
}

pub fn bytes(a: &Args, i: usize, name: &str) -> Result<Vec<u8>> {
    Ok(crate::bytes::into_bytes(a.string(i, name)?))
}

pub fn value_error(message: impl Into<String>) -> Error {
    Error::of("ValueError", message)
}

pub fn text(bytes: Vec<u8>) -> Value {
    super::util::str_value(bytes)
}


pub fn bounded_difference(x: &[u8], y: &[u8], length: usize, fold: bool) -> i64 {
    let (x, y) = (&x[..x.len().min(length)], &y[..y.len().min(length)]);
    let common = x.len().min(y.len());
    for i in 0..common {
        let (p, q) = if fold { (x[i].to_ascii_lowercase(), y[i].to_ascii_lowercase()) } else { (x[i], y[i]) };
        if p != q {
            return i64::from(p) - i64::from(q);
        }
    }
    (x.len() as i64 - y.len() as i64).signum()
}
