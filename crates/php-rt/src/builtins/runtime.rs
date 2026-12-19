use std::cell::RefCell;
use std::collections::BTreeMap;

use crate::{Error, Result, Value, arg};

thread_local! {
    static INI: RefCell<BTreeMap<String, String>> = RefCell::new(BTreeMap::new());
    static ENV: RefCell<BTreeMap<String, Option<String>>> = RefCell::new(BTreeMap::new());
    static HANDLERS: RefCell<BTreeMap<&'static str, Vec<Value>>> = RefCell::new(BTreeMap::new());
    static CONSTANTS: RefCell<indexmap::IndexMap<String, Value>> = RefCell::new(indexmap::IndexMap::new());
    static REPORTING: RefCell<i64> = const { RefCell::new(32767) };
}

fn ini_default(name: &str) -> Option<&'static str> {
    Some(match name {
        "memory_limit" => "-1",
        "max_execution_time" => "0",
        "display_errors" => "",
        "date.timezone" => "UTC",
        "default_charset" => "UTF-8",
        "precision" => "14",
        "serialize_precision" => "-1",
        "upload_max_filesize" => "2M",
        "post_max_size" => "8M",
        "session.save_handler" => "files",
        "zend.assertions" => "-1",
        "error_reporting" => "32767",
        "output_buffering" => "0",
        "mbstring.func_overload" | "auto_detect_line_endings" => "0",
        "include_path" => ".:/usr/share/php",
        "max_input_vars" => "1000",
        "max_file_uploads" => "20",
        "max_multipart_body_parts" => "-1",
        "bcmath.scale" => "0",
        _ => return None,
    })
}

pub fn ini_get(args: &[Value]) -> Result<Value> {
    let name = arg(args, 0).to_php_string();
    let set = INI.with(|ini| ini.borrow().get(&name).cloned());
    Ok(match set.or_else(|| ini_default(&name).map(str::to_owned)) {
        Some(value) => Value::Str(value),
        None => Value::Bool(false),
    })
}

pub fn ini_set(args: &[Value]) -> Result<Value> {
    let name = arg(args, 0).to_php_string();
    let previous = ini_get(args)?;
    let value = arg(args, 1).to_php_string();
    if name == "bcmath.scale" && value.trim_start().strip_prefix('-').is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit())) {
        return Ok(Value::Bool(false));
    }
    INI.with(|ini| ini.borrow_mut().insert(name, value));
    Ok(previous)
}

pub fn getenv(args: &[Value]) -> Result<Value> {
    if args.is_empty() || arg(args, 0).is_null() {
        let mut out = crate::Array::new();
        for (key, value) in std::env::vars() {
            out.insert(Value::from(key), Value::from(value));
        }
        return Ok(Value::from(out));
    }
    let name = arg(args, 0).to_php_string();
    let overridden = ENV.with(|env| env.borrow().get(&name).cloned());
    Ok(match overridden {
        Some(Some(value)) => Value::Str(value),
        Some(None) => Value::Bool(false),
        None => std::env::var(&name).map(Value::Str).unwrap_or(Value::Bool(false)),
    })
}

pub fn putenv(args: &[Value]) -> Result<Value> {
    let setting = arg(args, 0).to_php_string();
    ENV.with(|env| match setting.split_once('=') {
        Some((name, value)) => env.borrow_mut().insert(name.to_owned(), Some(value.to_owned())),
        None => env.borrow_mut().insert(setting.clone(), None),
    });
    Ok(Value::Bool(true))
}

fn push_handler(kind: &'static str, handler: Value) -> Value {
    HANDLERS.with(|h| {
        let mut handlers = h.borrow_mut();
        let stack = handlers.entry(kind).or_default();
        let previous = stack.last().cloned().unwrap_or_default();
        stack.push(handler);
        previous
    })
}

pub fn set_error_handler(args: &[Value]) -> Result<Value> {
    Ok(push_handler("error", arg(args, 0)))
}

pub fn set_exception_handler(args: &[Value]) -> Result<Value> {
    Ok(push_handler("exception", arg(args, 0)))
}

pub fn restore_error_handler(_: &[Value]) -> Result<Value> {
    HANDLERS.with(|h| h.borrow_mut().entry("error").or_default().pop());
    Ok(Value::Bool(true))
}

pub fn restore_exception_handler(_: &[Value]) -> Result<Value> {
    HANDLERS.with(|h| h.borrow_mut().entry("exception").or_default().pop());
    Ok(Value::Bool(true))
}

pub fn register_shutdown_function(args: &[Value]) -> Result<Value> {
    push_handler("shutdown", Value::from(args.to_vec()));
    Ok(Value::Null)
}

pub fn handler(kind: &'static str) -> Option<Value> {
    HANDLERS.with(|h| h.borrow().get(kind).and_then(|s| s.last().cloned())).filter(|v| !v.is_null())
}

pub fn take_shutdown_functions() -> Vec<Value> {
    HANDLERS.with(|h| h.borrow_mut().remove("shutdown").unwrap_or_default())
}

pub fn error_reporting(args: &[Value]) -> Result<Value> {
    let previous = REPORTING.with(|r| *r.borrow());
    if let Some(level) = args.first().filter(|v| !v.is_null()) {
        REPORTING.with(|r| *r.borrow_mut() = level.to_int());
    }
    Ok(Value::Int(previous))
}

pub fn define(args: &[Value]) -> Result<Value> {
    let name = arg(args, 0).to_php_string();
    CONSTANTS.with(|c| c.borrow_mut().insert(name, arg(args, 1)));
    Ok(Value::Bool(true))
}

pub async fn defined(args: &[Value]) -> Result<Value> {
    let name = arg(args, 0).to_php_string();
    if let Some((class, constant)) = name.split_once("::") {
        let class = class.trim_start_matches('\\');
        let found = crate::class::class(class).is_some() && crate::class::class_constant(class, constant).await?.is_some();
        return Ok(Value::Bool(found));
    }
    Ok(Value::Bool(CONSTANTS.with(|c| c.borrow().contains_key(&name)) || crate::constant(&name).is_some()))
}

pub fn user_constants() -> Vec<(String, Value)> {
    CONSTANTS.with(|c| c.borrow().iter().map(|(k, v)| (k.clone(), v.clone())).collect())
}

pub fn user_constant(name: &str) -> Option<Value> {
    CONSTANTS.with(|c| c.borrow().get(name).cloned())
}

pub async fn constant_fn(args: &[Value]) -> Result<Value> {
    let name = arg(args, 0).to_php_string();
    if let Some((class, constant)) = name.split_once("::") {
        if let Some(value) = crate::class::class_constant(class.trim_start_matches('\\'), constant).await? {
            return Ok(value);
        }
        return Err(Error::of("Error", format!("Undefined constant {name}")));
    }
    if let Some(value) = user_constant(&name) {
        return Ok(value);
    }
    if let Some(value) = crate::constant(&name) {
        return Ok(Value::Int(value));
    }
    Err(Error::of("Error", format!("Undefined constant \"{name}\"")))
}

pub fn reset() {
    INI.with(|i| i.borrow_mut().clear());
    ENV.with(|e| e.borrow_mut().clear());
    HANDLERS.with(|h| h.borrow_mut().clear());
    CONSTANTS.with(|c| c.borrow_mut().clear());
    REPORTING.with(|r| *r.borrow_mut() = 32767);
    AUTOLOADERS.with(|loaders| loaders.borrow_mut().clear());
    AUTOLOAD_MISSES.with(|misses| misses.borrow_mut().clear());
    super::mt::reset();
    super::process::reset();
    super::request::cleanup_uploads();
}

pub fn header(args: &[Value]) -> Result<Value> {
    let replace = args.get(1).is_none_or(Value::truthy);
    let status = args.get(2).map(Value::to_int).filter(|c| *c > 0).map(|c| c as u16);
    crate::sapi::header(&arg(args, 0).to_php_string(), replace, status);
    Ok(Value::Null)
}

pub fn header_remove(args: &[Value]) -> Result<Value> {
    crate::sapi::remove_header(&arg(args, 0).to_php_string());
    Ok(Value::Null)
}

pub fn headers_sent(_: &[Value]) -> Result<Value> {
    Ok(Value::Bool(false))
}

pub fn headers_list(_: &[Value]) -> Result<Value> {
    Ok(Value::from(crate::sapi::headers().into_iter().map(|(n, v)| Value::from(format!("{n}: {v}"))).collect::<Vec<_>>()))
}

pub fn http_response_code(args: &[Value]) -> Result<Value> {
    let previous = crate::sapi::status();
    if let Some(code) = args.first().filter(|v| !v.is_null()) {
        crate::sapi::set_status(code.to_int() as u16);
    }
    Ok(Value::Int(i64::from(previous)))
}

pub fn php_sapi_name(_: &[Value]) -> Result<Value> {
    Ok(Value::from(crate::sapi::name()))
}

pub fn phpversion(_: &[Value]) -> Result<Value> {
    Ok(Value::from("8.4.28"))
}

pub fn extension_loaded(args: &[Value]) -> Result<Value> {
    let name = arg(args, 0).to_php_string().to_ascii_lowercase();
    Ok(Value::Bool(matches!(
        name.as_str(),
        "core" | "date" | "sodium" | "json" | "pcre" | "spl" | "standard" | "ctype" | "mbstring" | "pdo" | "pdo_sqlite"
            | "pdo_mysql" | "tokenizer" | "filter" | "hash" | "openssl" | "session" | "fileinfo" | "dom" | "xml"
            | "libxml" | "bcmath" | "intl" | "zip" | "curl" | "iconv" | "random" | "reflection"
    )))
}

pub fn function_exists(args: &[Value]) -> Result<Value> {
    let name = arg(args, 0).to_php_string();
    Ok(Value::Bool(super::is_known_function(&name) || crate::callable::user_function_exists(&name)))
}

thread_local! {
    static AUTOLOADERS: RefCell<Vec<Value>> = const { RefCell::new(Vec::new()) };
    static AUTOLOAD_MISSES: RefCell<std::collections::HashSet<String>> = RefCell::new(std::collections::HashSet::new());
    static AUTOLOADING: RefCell<std::collections::HashSet<String>> = RefCell::new(std::collections::HashSet::new());
}

pub fn spl_autoload_register(args: &[Value]) -> Result<Value> {
    let callback = arg(args, 0);
    if callback.is_null() {
        return Ok(Value::Bool(true));
    }
    let prepend = args.get(2).is_some_and(Value::truthy);
    AUTOLOADERS.with(|loaders| {
        let mut loaders = loaders.borrow_mut();
        if prepend {
            loaders.insert(0, callback);
        } else {
            loaders.push(callback);
        }
    });
    AUTOLOAD_MISSES.with(|misses| misses.borrow_mut().clear());
    Ok(Value::Bool(true))
}

pub fn spl_autoload_unregister(args: &[Value]) -> Result<Value> {
    let callback = arg(args, 0);
    let removed = AUTOLOADERS.with(|loaders| {
        let mut loaders = loaders.borrow_mut();
        let before = loaders.len();
        loaders.retain(|existing| !existing.strict_eq(&callback));
        loaders.len() != before
    });
    Ok(Value::Bool(removed))
}

pub fn spl_autoload_functions(_: &[Value]) -> Result<Value> {
    Ok(Value::from(AUTOLOADERS.with(|loaders| loaders.borrow().clone())))
}

pub fn autoload(name: &str) -> bool {
    let name = name.trim_start_matches('\\');
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'\\' || b >= 0x80) {
        return false;
    }
    let exact = name.to_owned();
    let loaders = AUTOLOADERS.with(|loaders| loaders.borrow().clone());
    if loaders.is_empty()
        || AUTOLOAD_MISSES.with(|misses| misses.borrow().contains(&exact))
        || !AUTOLOADING.with(|loading| loading.borrow_mut().insert(exact.clone()))
    {
        return false;
    }
    let mut found = false;
    for loader in loaders {
        let _ = crate::class::block_on(crate::invoke(&loader, vec![Value::from(name)]));
        if crate::class::lookup(name).is_some() {
            found = true;
            break;
        }
    }
    AUTOLOADING.with(|loading| loading.borrow_mut().remove(&exact));
    if !found {
        AUTOLOAD_MISSES.with(|misses| misses.borrow_mut().insert(exact));
    }
    found
}

pub fn memory_get_usage(_: &[Value]) -> Result<Value> {
    Ok(Value::Int(2 * 1024 * 1024))
}

pub fn gc_collect_cycles(_: &[Value]) -> Result<Value> {
    Ok(Value::Int(0))
}

pub fn set_time_limit(_: &[Value]) -> Result<Value> {
    Ok(Value::Bool(true))
}

pub fn version_compare(args: &[Value]) -> Result<Value> {
    let a = canonical_version(&arg(args, 0).to_php_string());
    let b = canonical_version(&arg(args, 1).to_php_string());
    let ordering = compare_versions(&a, &b);
    if args.len() < 3 || arg(args, 2).is_null() {
        return Ok(Value::Int(ordering as i64));
    }
    let result = match arg(args, 2).to_php_string().as_str() {
        "<" | "lt" => ordering < 0,
        "<=" | "le" => ordering <= 0,
        ">" | "gt" => ordering > 0,
        ">=" | "ge" => ordering >= 0,
        "==" | "eq" => ordering == 0,
        "!=" | "<>" | "ne" => ordering != 0,
        _ => return Ok(Value::Null),
    };
    Ok(Value::Bool(result))
}

fn canonical_version(version: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut last_digit = None;
    for c in version.chars() {
        if matches!(c, '.' | '-' | '_' | '+') {
            if !current.is_empty() {
                parts.push(std::mem::take(&mut current));
            }
            last_digit = None;
            continue;
        }
        let digit = c.is_ascii_digit();
        if last_digit.is_some_and(|d| d != digit) && !current.is_empty() {
            parts.push(std::mem::take(&mut current));
        }
        current.push(c);
        last_digit = Some(digit);
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts
}

fn special_rank(part: &str) -> i32 {
    match part.to_ascii_lowercase().as_str() {
        p if p.starts_with("dev") => 0,
        p if p.starts_with("alpha") || p == "a" => 1,
        p if p.starts_with("beta") || p == "b" => 2,
        p if p.starts_with("rc") || p == "c" => 3,
        "#" => 4,
        p if p.starts_with("pl") || p == "p" => 5,
        _ => -1,
    }
}

fn compare_versions(a: &[String], b: &[String]) -> i32 {
    let length = a.len().max(b.len());
    for i in 0..length {
        let (x, y) = (a.get(i), b.get(i));
        let ordering = match (x, y) {
            (Some(x), Some(y)) => match (x.parse::<i64>(), y.parse::<i64>()) {
                (Ok(x), Ok(y)) => x.cmp(&y) as i32,
                (Ok(_), Err(_)) => if special_rank(y) == 5 { -1 } else { 1 },
                (Err(_), Ok(_)) => if special_rank(x) == 5 { 1 } else { -1 },
                (Err(_), Err(_)) => special_rank(x).cmp(&special_rank(y)) as i32,
            },
            (Some(x), None) => if x.parse::<i64>().is_ok() || special_rank(x) == 5 { 1 } else { -1 },
            (None, Some(y)) => if y.parse::<i64>().is_ok() || special_rank(y) == 5 { -1 } else { 1 },
            (None, None) => 0,
        };
        if ordering != 0 {
            return ordering.signum();
        }
    }
    0
}
