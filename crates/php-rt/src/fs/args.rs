use crate::value::{Numeric, numeric_string};
use crate::{Error, Result, Value};

#[derive(Clone, Copy)]
pub struct A<'a> {
    pub func: &'static str,
    pub list: &'a [Value],
}

pub fn given(value: &Value) -> String {
    match value {
        Value::Bool(true) => "true".into(),
        Value::Bool(false) => "false".into(),
        Value::Object(o) => o.class().to_owned(),
        other => other.type_name().into(),
    }
}

impl<'a> A<'a> {
    pub fn new(func: &'static str, list: &'a [Value]) -> Self {
        Self { func, list }
    }

    pub fn value(&self, i: usize) -> Value {
        self.list.get(i).cloned().unwrap_or_default()
    }

    pub fn has(&self, i: usize) -> bool {
        self.list.get(i).is_some_and(|v| !v.is_null())
    }

    pub fn require(&self, count: usize) -> Result<()> {
        if self.list.len() < count {
            return Err(Error::of(
                "ArgumentCountError",
                format!(
                    "{}() expects {} {count} argument{}, {} given",
                    self.func,
                    "at least",
                    if count == 1 { "" } else { "s" },
                    self.list.len()
                ),
            ));
        }
        Ok(())
    }

    fn mismatch(&self, i: usize, name: &str, expected: &str) -> Error {
        let shown = self.list.get(i).map(given).unwrap_or_else(|| "null".into());
        Error::type_error(format!(
            "{}(): Argument #{} (${name}) must be of type {expected}, {shown} given",
            self.func,
            i + 1
        ))
    }

    pub fn string(&self, i: usize, name: &str) -> Result<String> {
        match self.list.get(i) {
            None | Some(Value::Null) => Ok(String::new()),
            Some(Value::Array(_)) => Err(self.mismatch(i, name, "string")),
            Some(Value::Object(o)) => o.to_string().ok_or_else(|| self.mismatch(i, name, "string")),
            Some(other) => Ok(other.to_php_string()),
        }
    }

    pub fn string_or(&self, i: usize, name: &str, default: &str) -> Result<String> {
        if self.list.get(i).is_none() { Ok(default.into()) } else { self.string(i, name) }
    }

    pub fn path(&self, i: usize, name: &str) -> Result<String> {
        let value = self.string(i, name)?;
        if value.contains('\0') {
            return Err(Error::of(
                "ValueError",
                format!("{}(): Argument #{} (${name}) must not contain any null bytes", self.func, i + 1),
            ));
        }
        Ok(value)
    }

    pub fn int(&self, i: usize, name: &str) -> Result<i64> {
        match self.list.get(i) {
            None | Some(Value::Null) => Ok(0),
            Some(Value::Int(n)) => Ok(*n),
            Some(Value::Bool(b)) => Ok(i64::from(*b)),
            Some(Value::Float(f)) if f.is_finite() => Ok(crate::value::float_to_int(*f)),
            Some(Value::Str(s)) => match numeric_string(s) {
                Some(Numeric::Int(n)) => Ok(n),
                Some(Numeric::Float(f)) if f.is_finite() => Ok(crate::value::float_to_int(f)),
                _ => Err(self.mismatch(i, name, "int")),
            },
            Some(_) => Err(self.mismatch(i, name, "int")),
        }
    }

    pub fn int_or(&self, i: usize, name: &str, default: i64) -> Result<i64> {
        if self.list.get(i).is_none() { Ok(default) } else { self.int(i, name) }
    }

    pub fn opt_int(&self, i: usize, name: &str) -> Result<Option<i64>> {
        if self.has(i) { self.int(i, name).map(Some) } else { Ok(None) }
    }

    pub fn bool_or(&self, i: usize, default: bool) -> bool {
        self.list.get(i).map_or(default, Value::truthy)
    }

    pub fn bytes(&self, i: usize, name: &str) -> Result<Vec<u8>> {
        Ok(crate::bytes::into_bytes(self.string(i, name)?))
    }
}

impl A<'_> {
    pub fn array_arg(&self, i: usize, name: &str) -> Result<Value> {
        match self.list.get(i) {
            Some(v @ Value::Array(_)) => Ok(v.clone()),
            other => Err(Error::type_error(format!(
                "{}(): Argument #{} (${name}) must be of type array, {} given",
                self.func,
                i + 1,
                other.map(given).unwrap_or_else(|| "null".into())
            ))),
        }
    }
}
