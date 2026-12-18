use std::sync::Arc;

use crate::{Array, Error, Key, ObjectRef, Result};

#[derive(Debug, Clone, Default)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Array(Arc<Array>),
    Object(ObjectRef),
}

pub enum Numeric {
    Int(i64),
    Float(f64),
}

impl Value {
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Null => "null",
            Value::Bool(_) => "bool",
            Value::Int(_) => "int",
            Value::Float(_) => "float",
            Value::Str(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    pub fn truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Int(i) => *i != 0,
            Value::Float(f) => *f != 0.0,
            Value::Str(s) => !s.is_empty() && s != "0",
            Value::Array(a) => !a.is_empty(),
            Value::Object(_) => true,
        }
    }

    pub fn to_php_string(&self) -> String {
        match self {
            Value::Null => String::new(),
            Value::Bool(true) => "1".into(),
            Value::Bool(false) => String::new(),
            Value::Int(i) => i.to_string(),
            Value::Float(f) => float_to_string(*f, 14),
            Value::Str(s) => s.clone(),
            Value::Array(_) => "Array".into(),
            Value::Object(o) => o.to_string().unwrap_or_else(|| o.class().to_owned()),
        }
    }

    pub fn try_to_string(&self) -> Result<String> {
        match self {
            Value::Object(o) => o.to_string().ok_or_else(|| {
                Error::of("Error", format!("Object of class {} could not be converted to string", o.class()))
            }),
            other => Ok(other.to_php_string()),
        }
    }

    pub fn to_int(&self) -> i64 {
        match self {
            Value::Null => 0,
            Value::Bool(b) => i64::from(*b),
            Value::Int(i) => *i,
            Value::Float(f) => float_to_int(*f),
            Value::Str(s) => match leading_numeric(s) {
                Some((Numeric::Int(i), _)) => i,
                Some((Numeric::Float(f), _)) => float_to_int(f),
                None => 0,
            },
            Value::Array(a) => i64::from(!a.is_empty()),
            Value::Object(o) => o.0.int_value().unwrap_or(1),
        }
    }

    pub fn to_float(&self) -> f64 {
        match self {
            Value::Float(f) => *f,
            Value::Str(s) => match leading_numeric(s) {
                Some((Numeric::Int(i), _)) => i as f64,
                Some((Numeric::Float(f), _)) => f,
                None => 0.0,
            },
            other => other.to_int() as f64,
        }
    }

    pub fn to_array(&self) -> Arc<Array> {
        match self {
            Value::Array(a) => a.clone(),
            Value::Null => Arc::new(Array::new()),
            Value::Object(o) => match o.to_array() {
                Some(Value::Array(a)) => a,
                _ => Arc::new(Array::from_values([self.clone()])),
            },
            other => Arc::new(Array::from_values([other.clone()])),
        }
    }

    pub fn numeric(&self) -> Option<Numeric> {
        match self {
            Value::Int(i) => Some(Numeric::Int(*i)),
            Value::Float(f) => Some(Numeric::Float(*f)),
            Value::Str(s) => numeric_string(s),
            _ => None,
        }
    }

    pub fn is_numeric(&self) -> bool {
        self.numeric().is_some()
    }

    pub fn as_array(&self) -> Option<&Array> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }

    pub fn array_mut(&mut self) -> Result<&mut Array> {
        if self.is_null() || matches!(self, Value::Str(s) if s.is_empty()) {
            *self = Value::Array(Arc::new(Array::new()));
        }
        match self {
            Value::Array(a) => Ok(Arc::make_mut(a)),
            other => Err(Error::of(
                "Error",
                format!("Cannot use a scalar value of type {} as an array", other.type_name()),
            )),
        }
    }

    pub fn index(&self, key: impl Into<Value>) -> Value {
        let key = key.into();
        match self {
            Value::Array(a) => a.get(&key).cloned().unwrap_or_default(),
            Value::Str(s) => {
                let integral = match &key {
                    Value::Int(i) => Some(*i),
                    Value::Bool(b) => Some(i64::from(*b)),
                    Value::Float(f) if f.fract() == 0.0 => Some(*f as i64),
                    Value::Str(text) => text.parse::<i64>().ok().filter(|i| i.to_string() == *text),
                    _ => None,
                };
                let Some(i) = integral else { return Value::Null };
                let bytes = crate::bytes::to_bytes(s);
                let len = bytes.len() as i64;
                let i = if i < 0 { len + i } else { i };
                if (0..len).contains(&i) {
                    Value::Str(crate::bytes::from_bytes(&bytes[i as usize..=i as usize]))
                } else {
                    Value::Null
                }
            }
            Value::Object(o) => o.get(&key.to_php_string()),
            _ => Value::Null,
        }
    }

    pub fn index_mut(&mut self, key: impl Into<Value>) -> Result<&mut Value> {
        let key = key.into();
        Ok(self.array_mut()?.entry_mut(&key))
    }

    pub fn push_mut(&mut self) -> Result<&mut Value> {
        Ok(self.array_mut()?.push_mut())
    }

    pub fn push(&mut self, value: impl Into<Value>) -> Result<()> {
        self.array_mut()?.push(value.into());
        Ok(())
    }

    pub fn isset(&self, key: impl Into<Value>) -> bool {
        !self.index(key).is_null()
    }

    pub fn prop(&self, name: &str) -> Value {
        match self {
            Value::Object(o) => o.get(name),
            Value::Array(a) => a.get_key(&Key::from_str(name)).cloned().unwrap_or_default(),
            _ => Value::Null,
        }
    }

    fn warning_type(&self) -> &'static str {
        match self {
            Value::Bool(true) => "true",
            Value::Bool(false) => "false",
            other => other.type_name(),
        }
    }

    pub fn index_strict(&self, key: impl Into<Value>) -> Result<Value> {
        let key = key.into();
        match self {
            Value::Array(a) => a.get(&key).cloned().ok_or_else(|| {
                let shown = match Key::from_value(&key) {
                    Key::Int(i) => i.to_string(),
                    Key::Str(s) => format!("\"{s}\""),
                };
                Error::of("ErrorException", format!("Undefined array key {shown}"))
            }),
            Value::Str(s) => {
                if matches!(key, Value::Str(_)) && !key.is_numeric() {
                    return Err(Error::type_error("Cannot access offset of type string on string"));
                }
                let len = s.len() as i64;
                let i = key.to_int();
                let position = if i < 0 { len + i } else { i };
                if (0..len).contains(&position) {
                    Ok(self.index(key))
                } else {
                    Err(Error::of("ErrorException", format!("Uninitialized string offset {i}")))
                }
            }
            Value::Object(o) => Ok(o.get(&key.to_php_string())),
            other => Err(Error::of(
                "ErrorException",
                format!("Trying to access array offset on {}", other.warning_type()),
            )),
        }
    }

    pub async fn fetch_index_strict(&self, key: impl Into<Value>) -> Result<Value> {
        let key = key.into();
        match self {
            Value::Object(o) if o.instance_of("ArrayAccess") => o.call("offsetGet", vec![key]).await,
            Value::Object(o) => o.fetch(&key.to_php_string()).await,
            other => other.index_strict(key),
        }
    }

    pub async fn fetch_strict(&self, name: &str) -> Result<Value> {
        match self {
            Value::Object(o) if o.class() == "stdClass" => {
                let missing = o
                    .to_array()
                    .is_some_and(|a| a.as_array().is_some_and(|a| a.get_key(&Key::from_str(name)).is_none()));
                if missing {
                    return Err(Error::of("ErrorException", format!("Undefined property: stdClass::${name}")));
                }
                o.fetch(name).await
            }
            Value::Object(o) => o.fetch(name).await,
            other => Err(Error::of(
                "ErrorException",
                format!("Attempt to read property \"{name}\" on {}", other.warning_type()),
            )),
        }
    }

    pub async fn clone_value(&self) -> Result<Value> {
        match self {
            Value::Object(o) => match o.0.clone_object() {
                Some(copy) => Ok(copy),
                None => o.call("copy", vec![]).await.map_err(|_| {
                    Error::of("Error", format!("Trying to clone an uncloneable object of class {}", o.class()))
                }),
            },
            _ => Err(Error::of("Error", "__clone method called on non-object")),
        }
    }

    fn hidden_from(&self, name: &str, scope: &str) -> Option<(&'static str, crate::class::Visibility)> {
        let Value::Object(o) = self else { return None };
        o.0.as_instance()?;
        let class_name = o.class();
        let (visibility, owner) = crate::class::property_scope(class_name, name);
        let visible = match visibility {
            crate::class::Visibility::Public => true,
            crate::class::Visibility::Protected => !scope.is_empty() && (crate::class::is_a(scope, owner) || crate::class::is_a(owner, scope)),
            crate::class::Visibility::Private => owner.eq_ignore_ascii_case(scope),
        };
        (!visible).then_some((owner, visibility))
    }

    fn access_error(&self, name: &str, visibility: crate::class::Visibility) -> Error {
        let kind = if visibility == crate::class::Visibility::Private { "private" } else { "protected" };
        Error::of("Error", format!("Cannot access {kind} property {}::${name}", self.class_name().unwrap_or_default()))
    }

    fn class_name(&self) -> Option<String> {
        match self {
            Value::Object(o) => Some(o.class().to_owned()),
            _ => None,
        }
    }

    pub async fn fetch_in(&self, name: &str, scope: &str) -> Result<Value> {
        if crate::class::declares_private(scope, name) && self.object().is_some_and(|o| crate::class::is_a(o.class(), scope)) {
            let key = crate::class::prop_key(self, scope, name);
            return self.fetch(&key).await;
        }
        if self.hidden_from(name, scope).is_some() {
            let class_name = self.class_name().unwrap_or_default();
            if crate::class::find_method(&class_name, "__isset").is_some() && !self.call("__isset", vec![Value::from(name)]).await?.truthy() {
                return Ok(Value::Null);
            }
            if crate::class::find_method(&class_name, "__get").is_some() {
                return self.call("__get", vec![Value::from(name)]).await;
            }
            return Ok(Value::Null);
        }
        self.fetch(name).await
    }

    pub async fn fetch_strict_in(&self, name: &str, scope: &str) -> Result<Value> {
        if crate::class::declares_private(scope, name) && self.object().is_some_and(|o| crate::class::is_a(o.class(), scope)) {
            let key = crate::class::prop_key(self, scope, name);
            return self.fetch_strict(&key).await;
        }
        if let Some((_, visibility)) = self.hidden_from(name, scope) {
            let class_name = self.class_name().unwrap_or_default();
            if crate::class::find_method(&class_name, "__get").is_some() {
                return self.call("__get", vec![Value::from(name)]).await;
            }
            return Err(self.access_error(name, visibility));
        }
        self.fetch_strict(name).await
    }

    pub async fn set_prop_in(&self, name: &str, value: impl Into<Value>, scope: &str) -> Result<()> {
        let value = value.into();
        if crate::class::declares_private(scope, name) && self.object().is_some_and(|o| crate::class::is_a(o.class(), scope)) {
            let key = crate::class::prop_key(self, scope, name);
            return self.set_prop(&key, value);
        }
        if let Some((_, visibility)) = self.hidden_from(name, scope) {
            let class_name = self.class_name().unwrap_or_default();
            if crate::class::find_method(&class_name, "__set").is_some() {
                self.call("__set", vec![Value::from(name), value]).await?;
                return Ok(());
            }
            return Err(self.access_error(name, visibility));
        }
        self.set_prop(name, value)
    }

    pub async fn fetch(&self, name: &str) -> Result<Value> {
        match self {
            Value::Object(o) => o.fetch_quiet(name).await,
            other => Ok(other.prop(name)),
        }
    }

    pub async fn fetch_index(&self, key: impl Into<Value>) -> Result<Value> {
        let key = key.into();
        match self {
            Value::Object(o) if o.instance_of("ArrayAccess") => {
                if !o.call("offsetExists", vec![key.clone()]).await?.truthy() {
                    return Ok(Value::Null);
                }
                o.call("offsetGet", vec![key]).await
            }
            Value::Object(o) => o.fetch(&key.to_php_string()).await,
            other => Ok(other.index(key)),
        }
    }

    pub async fn unset_prop_in(&self, name: &str, scope: &str) -> Result<()> {
        if let Some((_, visibility)) = self.hidden_from(name, scope) {
            let class_name = self.class_name().unwrap_or_default();
            if crate::class::find_method(&class_name, "__unset").is_some() {
                self.call("__unset", vec![Value::from(name)]).await?;
                return Ok(());
            }
            return Err(self.access_error(name, visibility));
        }
        self.unset_prop(name)
    }

    pub fn unset_prop(&self, name: &str) -> Result<()> {
        match self {
            Value::Object(o) => o.0.unset(name),
            _ => Ok(()),
        }
    }

    pub fn release_prop(&self, name: &str) {
        if let Value::Object(o) = self
            && let Some(instance) = o.0.as_instance()
        {
            instance.release_array(name);
        }
    }

    pub fn set_prop(&self, name: &str, value: impl Into<Value>) -> Result<()> {
        match self {
            Value::Object(o) => o.set(name, value.into()),
            other => Err(Error::of(
                "Error",
                format!("Attempt to assign property \"{name}\" on {}", other.type_name()),
            )),
        }
    }

    pub async fn call_in(&self, method: &str, args: Vec<Value>, scope: &str) -> Result<Value> {
        if let Value::Object(o) = self
            && o.0.as_instance().is_some()
            && let Some(info) = crate::class::find_method(o.class(), method)
        {
            let visible = match info.visibility {
                crate::class::Visibility::Public => true,
                crate::class::Visibility::Protected => !scope.is_empty() && (crate::class::is_a(scope, info.class) || crate::class::is_a(info.class, scope)),
                crate::class::Visibility::Private => info.class.eq_ignore_ascii_case(scope),
            };
            if !visible {
                if let Some(magic) = crate::class::find_method(o.class(), "__call") {
                    let ctx = crate::Ctx { this: self.clone(), class: magic.class, static_class: o.class().into() };
                    return (magic.func)(ctx, vec![Value::from(method), crate::named::args_array(args)]).await;
                }
                let kind = if info.visibility == crate::class::Visibility::Private { "private" } else { "protected" };
                let from = if scope.is_empty() { "global scope".to_owned() } else { format!("scope {scope}") };
                return Err(Error::of("Error", format!("Call to {kind} method {}::{method}() from {from}", o.class())));
            }
        }
        match self.call(method, args).await {
            Err(error) if debugging() && !matches!(self, Value::Object(_)) && !scope.is_empty() => {
                Err(Error::of(error.class(), format!("{} [in {scope}]", error.message())))
            }
            other => other,
        }
    }

    pub async fn call(&self, method: &str, args: Vec<Value>) -> Result<Value> {
        match self {
            Value::Object(o) => o.call(method, args).await,
            other => Err(Error::of(
                "Error",
                format!("Call to a member function {method}() on {}", other.type_name()),
            )),
        }
    }

    pub fn object(&self) -> Option<&ObjectRef> {
        match self {
            Value::Object(o) => Some(o),
            _ => None,
        }
    }

    pub fn iter(&self) -> Vec<(Value, Value)> {
        match self {
            Value::Array(a) => a.iter().map(|(k, v)| (k.to_value(), v.clone())).collect(),
            Value::Object(o) => match o.to_array() {
                Some(Value::Array(a)) => a.iter().map(|(k, v)| (k.to_value(), v.clone())).collect(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }
}

pub fn float_to_int(f: f64) -> i64 {
    if !f.is_finite() {
        return 0;
    }
    if f >= i64::MIN as f64 && f < i64::MAX as f64 {
        return f as i64;
    }
    let two64 = 18_446_744_073_709_551_616.0_f64;
    let mut m = f.trunc() % two64;
    if m < 0.0 {
        m += two64;
    }
    if m >= two64 / 2.0 {
        (m - two64) as i64
    } else {
        m as i64
    }
}

pub fn float_to_string(f: f64, precision: usize) -> String {
    if f.is_nan() {
        return "NAN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "INF".into() } else { "-INF".into() };
    }
    if f == 0.0 {
        return if f.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    let sci = format!("{:.*e}", precision - 1, f);
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let negative = mantissa.starts_with('-');
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let sign = if negative { "-" } else { "" };
    if exp < -4 || exp >= precision as i32 {
        let (head, tail) = digits.split_at(1);
        let tail = if tail.is_empty() { "0" } else { tail };
        let esign = if exp < 0 { '-' } else { '+' };
        format!("{sign}{head}.{tail}E{esign}{}", exp.abs())
    } else if exp < 0 {
        format!("{sign}0.{}{digits}", "0".repeat((-exp - 1) as usize))
    } else {
        let point = exp as usize + 1;
        if digits.len() <= point {
            format!("{sign}{digits}{}", "0".repeat(point - digits.len()))
        } else {
            format!("{sign}{}.{}", &digits[..point], &digits[point..])
        }
    }
}

fn parse_number(s: &str) -> Option<Numeric> {
    let is_int = s
        .strip_prefix(['-', '+'])
        .unwrap_or(s)
        .bytes()
        .all(|b| b.is_ascii_digit())
        && !s.trim_start_matches(['-', '+']).is_empty();
    if is_int {
        return Some(match s.parse::<i64>() {
            Ok(i) => Numeric::Int(i),
            Err(_) => Numeric::Float(s.parse().ok()?),
        });
    }
    let body = s.strip_prefix(['-', '+']).unwrap_or(s);
    let valid = !body.is_empty()
        && body.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'-' | b'+'))
        && body.bytes().next().is_some_and(|b| b.is_ascii_digit() || b == b'.');
    if !valid {
        return None;
    }
    s.parse::<f64>().ok().map(Numeric::Float)
}

pub fn numeric_string(s: &str) -> Option<Numeric> {
    let trimmed = s.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let trimmed = trimmed.trim_end_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    parse_number(trimmed)
}

pub fn leading_numeric(s: &str) -> Option<(Numeric, bool)> {
    let start = s.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let bytes = start.as_bytes();
    let mut end = 0;
    if end < bytes.len() && matches!(bytes[end], b'-' | b'+') {
        end += 1;
    }
    let digits_start = end;
    while end < bytes.len() && bytes[end].is_ascii_digit() {
        end += 1;
    }
    let mut int_digits = end - digits_start;
    if end < bytes.len() && bytes[end] == b'.' {
        let mut frac = end + 1;
        while frac < bytes.len() && bytes[frac].is_ascii_digit() {
            frac += 1;
        }
        if frac > end + 1 || int_digits > 0 {
            int_digits += frac - end - 1;
            end = frac;
        }
    }
    if int_digits == 0 {
        return None;
    }
    if end < bytes.len() && matches!(bytes[end], b'e' | b'E') {
        let mut exp = end + 1;
        if exp < bytes.len() && matches!(bytes[exp], b'-' | b'+') {
            exp += 1;
        }
        let exp_digits = exp;
        while exp < bytes.len() && bytes[exp].is_ascii_digit() {
            exp += 1;
        }
        if exp > exp_digits {
            end = exp;
        }
    }
    let number = parse_number(&start[..end])?;
    let whole = numeric_string(s).is_some();
    Some((number, whole))
}

pub fn set_index(target: &mut Value, key: Option<Value>, value: Value) -> Result<()> {
    if let Value::Object(o) = target {
        let object = o.clone();
        return crate::class::block_on(object.call("offsetSet", vec![key.unwrap_or_default(), value])).map(|_| ());
    }
    if let Value::Str(text) = target
        && !text.is_empty()
    {
        let Some(key) = key else {
            return Err(Error::of("Error", "[] operator not supported for strings"));
        };
        let mut bytes = crate::bytes::to_bytes(text).into_owned();
        let offset = key.to_int();
        let position = if offset < 0 { bytes.len() as i64 + offset } else { offset };
        if position < 0 {
            return Err(Error::of("Error", format!("Illegal string offset {offset}")));
        }
        let replacement = value.to_php_string();
        let replacement = crate::bytes::to_bytes(&replacement);
        let Some(&first) = replacement.first() else {
            return Err(Error::of("Error", "Cannot assign an empty string to a string offset"));
        };
        let position = position as usize;
        if position >= bytes.len() {
            bytes.resize(position, b' ');
            bytes.push(first);
        } else {
            bytes[position] = first;
        }
        if replacement.len() > 1 {
            return Err(crate::builtins::diag::warning("Only the first byte will be assigned to the string offset"));
        }
        *target = Value::Str(crate::bytes::from_bytes(&bytes));
        return Ok(());
    }
    match key {
        Some(key) => *target.index_mut(key)? = value,
        None => *target.push_mut()? = value,
    }
    Ok(())
}

pub fn dim_take(target: &mut Value, key: &Value) -> Result<Option<Value>> {
    match target {
        Value::Object(o) => {
            let object = o.clone();
            crate::class::block_on(object.call("offsetGet", vec![key.clone()])).map(Some)
        }
        _ => Ok(None),
    }
}

pub fn dim_slot<'a>(target: &'a mut Value, key: Value, slot: &'a mut Option<Value>) -> Result<&'a mut Value> {
    match slot {
        Some(value) => Ok(value),
        None => target.index_mut(key),
    }
}

pub fn unset_index(target: &mut Value, key: Value) -> Result<()> {
    match target {
        Value::Object(o) => {
            let object = o.clone();
            crate::class::block_on(object.call("offsetUnset", vec![key])).map(|_| ())
        }
        Value::Array(_) => {
            target.array_mut()?.remove(&key);
            Ok(())
        }
        _ => Ok(()),
    }
}

fn debugging() -> bool {
    static DEBUG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *DEBUG.get_or_init(|| std::env::var_os("LARARUST_DEBUG").is_some())
}
