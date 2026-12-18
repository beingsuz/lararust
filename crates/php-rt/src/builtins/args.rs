use std::sync::Arc;

use crate::value::{Numeric, numeric_string};
use crate::{Array, Error, Result, Value};

pub fn given_name(value: &Value) -> String {
    match value {
        Value::Bool(true) => "true".into(),
        Value::Bool(false) => "false".into(),
        Value::Object(o) => o.class().to_owned(),
        other => other.type_name().into(),
    }
}

const ARITY: &[(&str, usize, usize)] = &[
    ("strlen", 1, 1),
    ("strtolower", 1, 1),
    ("strtoupper", 1, 1),
    ("ucfirst", 1, 1),
    ("lcfirst", 1, 1),
    ("ucwords", 1, 2),
    ("trim", 1, 2),
    ("ltrim", 1, 2),
    ("rtrim", 1, 2),
    ("chop", 1, 2),
    ("substr", 2, 3),
    ("str_repeat", 2, 2),
    ("str_replace", 3, 4),
    ("str_ireplace", 3, 4),
    ("str_contains", 2, 2),
    ("str_starts_with", 2, 2),
    ("str_ends_with", 2, 2),
    ("strpos", 2, 3),
    ("stripos", 2, 3),
    ("strrpos", 2, 3),
    ("strripos", 2, 3),
    ("str_pad", 2, 4),
    ("str_split", 1, 2),
    ("implode", 1, 2),
    ("join", 1, 2),
    ("explode", 2, 3),
    ("sprintf", 1, usize::MAX),
    ("vsprintf", 2, 2),
    ("number_format", 1, 4),
    ("nl2br", 1, 2),
    ("htmlspecialchars", 1, 4),
    ("strip_tags", 1, 2),
    ("addslashes", 1, 1),
    ("wordwrap", 1, 4),
    ("strrev", 1, 1),
    ("strcmp", 2, 2),
    ("strcasecmp", 2, 2),
    ("md5", 1, 2),
    ("sha1", 1, 2),
    ("crc32", 1, 1),
    ("hash", 2, 4),
    ("hash_hmac", 3, 4),
    ("base64_encode", 1, 1),
    ("base64_decode", 1, 2),
    ("bin2hex", 1, 1),
    ("hex2bin", 1, 1),
    ("urlencode", 1, 1),
    ("rawurlencode", 1, 1),
    ("urldecode", 1, 1),
    ("rawurldecode", 1, 1),
    ("http_build_query", 1, 4),
    ("json_encode", 1, 3),
    ("json_decode", 1, 4),
    ("intval", 1, 2),
    ("floatval", 1, 1),
    ("doubleval", 1, 1),
    ("strval", 1, 1),
    ("boolval", 1, 1),
    ("is_array", 1, 1),
    ("is_string", 1, 1),
    ("is_int", 1, 1),
    ("is_integer", 1, 1),
    ("is_long", 1, 1),
    ("is_float", 1, 1),
    ("is_double", 1, 1),
    ("is_bool", 1, 1),
    ("is_null", 1, 1),
    ("is_object", 1, 1),
    ("is_scalar", 1, 1),
    ("is_numeric", 1, 1),
    ("is_callable", 1, 3),
    ("gettype", 1, 1),
    ("get_debug_type", 1, 1),
    ("round", 1, 3),
    ("ceil", 1, 1),
    ("floor", 1, 1),
    ("abs", 1, 1),
    ("min", 1, usize::MAX),
    ("max", 1, usize::MAX),
    ("intdiv", 2, 2),
    ("array_keys", 1, 3),
    ("array_values", 1, 1),
    ("array_merge", 0, usize::MAX),
    ("array_merge_recursive", 0, usize::MAX),
    ("array_replace", 1, usize::MAX),
    ("array_combine", 2, 2),
    ("array_flip", 1, 1),
    ("array_fill", 3, 3),
    ("array_fill_keys", 2, 2),
    ("array_key_exists", 2, 2),
    ("key_exists", 2, 2),
    ("array_key_first", 1, 1),
    ("array_key_last", 1, 1),
    ("in_array", 2, 3),
    ("array_search", 2, 3),
    ("array_slice", 2, 4),
    ("array_unique", 1, 2),
    ("array_reverse", 1, 2),
    ("array_sum", 1, 1),
    ("array_product", 1, 1),
    ("array_column", 2, 3),
    ("array_chunk", 2, 3),
    ("array_pad", 3, 3),
    ("array_diff", 1, usize::MAX),
    ("array_diff_key", 1, usize::MAX),
    ("array_intersect", 1, usize::MAX),
    ("array_intersect_key", 1, usize::MAX),
    ("array_count_values", 1, 1),
    ("array_is_list", 1, 1),
    ("range", 2, 3),
    ("count", 1, 2),
    ("sizeof", 1, 2),
    ("array_filter", 1, 3),
    ("array_reduce", 2, 3),
    ("call_user_func_array", 2, 2),
    ("call_user_func", 1, usize::MAX),
    ("preg_quote", 1, 2),
    ("preg_split", 2, 4),
    ("preg_replace", 3, 5),
    ("uniqid", 0, 2),
    ("random_int", 2, 2),
    ("time", 0, 0),
    ("microtime", 0, 1),
    ("mt_rand", 0, 2),
    ("rand", 0, 2),
];

fn plural(n: usize) -> &'static str {
    if n == 1 { "argument" } else { "arguments" }
}

#[derive(Clone, Copy)]
pub struct Args<'a> {
    pub func: &'static str,
    pub list: &'a [Value],
}

impl<'a> Args<'a> {
    pub fn new(func: &'static str, list: &'a [Value]) -> Self {
        Self { func, list }
    }

    pub fn checked(func: &'static str, list: &'a [Value]) -> Result<Self> {
        if let Some((_, min, max)) = ARITY.iter().find(|(n, _, _)| *n == func) {
            let given = list.len();
            let (bound, word) = if given < *min {
                (*min, if min == max { "exactly" } else { "at least" })
            } else if given > *max {
                (*max, if min == max { "exactly" } else { "at most" })
            } else {
                return Ok(Self { func, list });
            };
            return Err(Error::of(
                "ArgumentCountError",
                format!("{func}() expects {word} {bound} {}, {given} given", plural(bound)),
            ));
        }
        Ok(Self { func, list })
    }

    pub fn get(&self, i: usize) -> Option<&'a Value> {
        self.list.get(i)
    }

    pub fn value(&self, i: usize) -> Value {
        self.list.get(i).cloned().unwrap_or_default()
    }

    pub fn present(&self, i: usize) -> bool {
        self.list.get(i).is_some_and(|v| !v.is_null())
    }

    pub fn mismatch(&self, i: usize, name: &str, expected: &str) -> Error {
        let given = self.list.get(i).map(given_name).unwrap_or_else(|| "null".into());
        let label = if name.is_empty() { String::new() } else { format!(" (${name})") };
        Error::type_error(format!(
            "{}(): Argument #{}{label} must be of type {expected}, {given} given",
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

    pub fn bytes(&self, i: usize, name: &str) -> Result<Vec<u8>> {
        self.string(i, name).map(crate::bytes::into_bytes)
    }

    pub fn bytes_or(&self, i: usize, name: &str, default: &str) -> Result<Vec<u8>> {
        self.string_or(i, name, default).map(crate::bytes::into_bytes)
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
        if self.present(i) { self.int(i, name).map(Some) } else { Ok(None) }
    }

    pub fn bool_or(&self, i: usize, name: &str, default: bool) -> Result<bool> {
        match self.list.get(i) {
            None => Ok(default),
            Some(Value::Array(_)) => Err(self.mismatch(i, name, "bool")),
            Some(other) => Ok(other.truthy()),
        }
    }

    pub fn array(&self, i: usize, name: &str) -> Result<Arc<Array>> {
        match self.list.get(i) {
            Some(Value::Array(a)) => Ok(a.clone()),
            _ => Err(self.mismatch(i, name, "array")),
        }
    }
}

impl Args<'_> {
    pub fn number(&self, i: usize, name: &str) -> Result<Numeric> {
        match self.list.get(i) {
            None | Some(Value::Null) => Ok(Numeric::Int(0)),
            Some(Value::Int(n)) => Ok(Numeric::Int(*n)),
            Some(Value::Float(f)) => Ok(Numeric::Float(*f)),
            Some(Value::Bool(b)) => Ok(Numeric::Int(i64::from(*b))),
            Some(Value::Str(s)) => numeric_string(s).ok_or_else(|| self.mismatch(i, name, "int|float")),
            Some(_) => Err(self.mismatch(i, name, "int|float")),
        }
    }
}

pub fn validate_callback(func: &str, position: usize, nullable: bool, value: &Value) -> Result<()> {
    let expected = if nullable { "a valid callback or null" } else { "a valid callback" };
    let reason = match value {
        Value::Object(_) => return Ok(()),
        Value::Str(name) if super::is_known_function(name) || crate::callable::user_function_exists(name) => return Ok(()),
        Value::Str(name) => format!("function \"{name}\" not found or invalid function name"),
        Value::Array(parts) if parts.len() != 2 => "array callback must have exactly two members".to_owned(),
        Value::Array(_) => return Ok(()),
        _ => "no array or string given".to_owned(),
    };
    Err(Error::type_error(format!(
        "{func}(): Argument #{position} ($callback) must be {expected}, {reason}"
    )))
}
