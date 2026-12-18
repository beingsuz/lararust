use std::cmp::Ordering;
use std::sync::Arc;

use crate::value::{Numeric, leading_numeric};
use crate::{Array, Error, Result, Value};

fn num(v: &Value) -> Numeric {
    match v {
        Value::Int(i) => Numeric::Int(*i),
        Value::Float(f) => Numeric::Float(*f),
        Value::Null => Numeric::Int(0),
        Value::Bool(b) => Numeric::Int(i64::from(*b)),
        other => match other.numeric() {
            Some(n) => n,
            None => Numeric::Int(other.to_int()),
        },
    }
}

fn arith_operand(v: &Value, op: &str, other: &Value, left: bool) -> Result<Numeric> {
    let unsupported = || {
        let (l, r) = if left { (v, other) } else { (other, v) };
        Error::type_error(format!("Unsupported operand types: {} {op} {}", l.type_name(), r.type_name()))
    };
    match v {
        Value::Array(_) | Value::Object(_) => Err(unsupported()),
        Value::Str(s) => match leading_numeric(s) {
            Some((n, _)) => Ok(n),
            None => Err(Error::type_error(format!(
                "Unsupported operand types: {} {op} {}",
                if left { "string" } else { other.type_name() },
                if left { other.type_name() } else { "string" }
            ))),
        },
        other => Ok(num(other)),
    }
}

fn arith(
    a: &Value,
    b: &Value,
    op: &str,
    int: fn(i64, i64) -> Option<i64>,
    float: fn(f64, f64) -> f64,
) -> Result<Value> {
    let x = arith_operand(a, op, b, true)?;
    let y = arith_operand(b, op, a, false)?;
    Ok(match (x, y) {
        (Numeric::Int(x), Numeric::Int(y)) => match int(x, y) {
            Some(r) => Value::Int(r),
            None => Value::Float(float(x as f64, y as f64)),
        },
        (Numeric::Int(x), Numeric::Float(y)) => Value::Float(float(x as f64, y)),
        (Numeric::Float(x), Numeric::Int(y)) => Value::Float(float(x, y as f64)),
        (Numeric::Float(x), Numeric::Float(y)) => Value::Float(float(x, y)),
    })
}

impl Value {
    pub fn add(&self, other: &Value) -> Result<Value> {
        if let (Value::Array(a), Value::Array(b)) = (self, other) {
            let mut out = (**a).clone();
            for (k, v) in b.iter() {
                if out.get_key(k).is_none() {
                    out.insert_key(k.clone(), v.clone());
                }
            }
            return Ok(Value::Array(Arc::new(out)));
        }
        arith(self, other, "+", i64::checked_add, |x, y| x + y)
    }

    pub fn sub(&self, other: &Value) -> Result<Value> {
        arith(self, other, "-", i64::checked_sub, |x, y| x - y)
    }

    pub fn mul(&self, other: &Value) -> Result<Value> {
        arith(self, other, "*", i64::checked_mul, |x, y| x * y)
    }

    pub fn div(&self, other: &Value) -> Result<Value> {
        arith_operand(self, "/", other, true)?;
        let y = arith_operand(other, "/", self, false)?;
        if matches!(y, Numeric::Int(0)) || matches!(y, Numeric::Float(f) if f == 0.0) {
            return Err(Error::of("DivisionByZeroError", "Division by zero"));
        }
        arith(self, other, "/", |x, y| (x % y == 0).then(|| x.checked_div(y)).flatten(), |x, y| x / y)
    }

    pub fn rem(&self, other: &Value) -> Result<Value> {
        let x = numeric_to_int(arith_operand(self, "%", other, true)?);
        let y = numeric_to_int(arith_operand(other, "%", self, false)?);
        if y == 0 {
            return Err(Error::of("DivisionByZeroError", "Modulo by zero"));
        }
        Ok(Value::Int(x.wrapping_rem(y)))
    }

    pub fn pow(&self, other: &Value) -> Result<Value> {
        arith(
            self,
            other,
            "**",
            |x, y| u32::try_from(y).ok().and_then(|y| x.checked_pow(y)),
            f64::powf,
        )
    }

    pub fn neg(&self) -> Result<Value> {
        Value::Int(0).sub(self).map(|v| match (self, v) {
            (Value::Float(_), Value::Int(i)) => Value::Float(i as f64),
            (_, v) => v,
        })
    }

    pub fn concat(&self, other: &Value) -> Result<Value> {
        let mut s = self.try_to_string()?;
        crate::bytes::push(&mut s, &other.try_to_string()?);
        Ok(Value::Str(s))
    }

    pub fn strict_eq(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Null, Value::Null) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Float(a), Value::Float(b)) => a == b,
            (Value::Str(a), Value::Str(b)) => crate::bytes::eq(a, b),
            (Value::Array(a), Value::Array(b)) => {
                a.len() == b.len()
                    && a.iter().zip(b.iter()).all(|((ka, va), (kb, vb))| ka == kb && va.strict_eq(vb))
            }
            (Value::Object(a), Value::Object(b)) => a.ptr_eq(b),
            _ => false,
        }
    }

    pub fn loose_eq(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Array(a), Value::Array(b)) => {
                a.len() == b.len()
                    && a.iter().all(|(k, v)| b.get_key(k).is_some_and(|w| v.loose_eq(w)))
            }
            (Value::Object(a), Value::Object(b)) => match crate::datetime::compare(self, other) {
                Some(order) => order == Ordering::Equal,
                None => a.ptr_eq(b) || a.class() == b.class() && self.to_json() == other.to_json(),
            },
            _ => self.compare(other) == Some(Ordering::Equal),
        }
    }

    pub fn compare(&self, other: &Value) -> Option<Ordering> {
        use Value::*;
        match (self, other) {
            (Null, Str(s)) => Some(String::new().cmp(s)),
            (Str(s), Null) => Some(s.as_str().cmp("")),
            (Bool(_) | Null, _) | (_, Bool(_) | Null) => Some(self.truthy().cmp(&other.truthy())),
            (Str(a), Str(b)) => match (a.as_str(), b.as_str()) {
                (x, y) if Str(x.into()).is_numeric() && Str(y.into()).is_numeric() => {
                    cmp_num(num(self), num(other))
                }
                (x, y) => Some(crate::bytes::compare(x, y)),
            },
            (Int(_) | Float(_), Str(s)) => {
                if other.is_numeric() {
                    cmp_num(num(self), num(other))
                } else {
                    Some(self.to_php_string().as_str().cmp(s.as_str()))
                }
            }
            (Str(s), Int(_) | Float(_)) => {
                if self.is_numeric() {
                    cmp_num(num(self), num(other))
                } else {
                    Some(s.as_str().cmp(other.to_php_string().as_str()))
                }
            }
            (Int(_) | Float(_), Int(_) | Float(_)) => cmp_num(num(self), num(other)),
            (Array(a), Array(b)) => match a.len().cmp(&b.len()) {
                Ordering::Equal => {
                    for (k, v) in a.iter() {
                        let w = b.get_key(k)?;
                        match v.compare(w)? {
                            Ordering::Equal => {}
                            o => return Some(o),
                        }
                    }
                    Some(Ordering::Equal)
                }
                o => Some(o),
            },
            (Array(_), _) => Some(Ordering::Greater),
            (_, Array(_)) => Some(Ordering::Less),
            (Object(_), Object(_)) => crate::datetime::compare(self, other).or_else(|| self.loose_eq(other).then_some(Ordering::Equal)),
            (Object(_), _) => Some(Ordering::Greater),
            (_, Object(_)) => Some(Ordering::Less),
        }
    }

    pub fn spaceship(&self, other: &Value) -> i64 {
        match self.compare(other) {
            Some(Ordering::Less) => -1,
            Some(Ordering::Equal) => 0,
            _ => 1,
        }
    }

    pub fn lt(&self, other: &Value) -> bool {
        self.compare(other) == Some(Ordering::Less)
    }

    pub fn le(&self, other: &Value) -> bool {
        matches!(self.compare(other), Some(Ordering::Less | Ordering::Equal))
    }

    pub fn gt(&self, other: &Value) -> bool {
        other.lt(self)
    }

    pub fn ge(&self, other: &Value) -> bool {
        other.le(self)
    }

    pub fn coalesce(self, fallback: impl FnOnce() -> Value) -> Value {
        if self.is_null() { fallback() } else { self }
    }

    pub fn array(pairs: impl IntoIterator<Item = (Option<Value>, Value)>) -> Value {
        let mut out = Array::new();
        for (k, v) in pairs {
            match k {
                Some(k) => out.insert(k, v),
                None => out.push(v),
            }
        }
        Value::Array(Arc::new(out))
    }
}

fn numeric_to_int(n: Numeric) -> i64 {
    match n {
        Numeric::Int(i) => i,
        Numeric::Float(f) => crate::value::float_to_int(f),
    }
}

fn cmp_num(a: Numeric, b: Numeric) -> Option<Ordering> {
    match (a, b) {
        (Numeric::Int(x), Numeric::Int(y)) => Some(x.cmp(&y)),
        (Numeric::Int(x), Numeric::Float(y)) => (x as f64).partial_cmp(&y),
        (Numeric::Float(x), Numeric::Int(y)) => x.partial_cmp(&(y as f64)),
        (Numeric::Float(x), Numeric::Float(y)) => x.partial_cmp(&y),
    }
}
