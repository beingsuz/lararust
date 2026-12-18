use super::support::arity;
use crate::{Array, Result, Value};

const CONSTANT_SOURCES: &[&str] = &[
    include_str!("../consts.rs"),
    include_str!("filter.rs"),
    include_str!("curl_consts.rs"),
    include_str!("../fs/constants.rs"),
    include_str!("sysfn.rs"),
    include_str!("password.rs"),
];

fn arm_names(line: &str) -> Vec<&str> {
    let Some((head, _)) = line.split_once("=>") else { return Vec::new() };
    let mut names = Vec::new();
    for alternative in head.split('|') {
        let alternative = alternative.trim();
        let Some(inner) = alternative.strip_prefix('"').and_then(|r| r.strip_suffix('"')) else { return Vec::new() };
        names.push(inner);
    }
    names
}

fn internal_constants() -> Vec<(String, i64)> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for source in CONSTANT_SOURCES {
        for line in source.lines() {
            for name in arm_names(line) {
                if !name.starts_with(|c: char| c.is_ascii_uppercase()) || !seen.insert(name) {
                    continue;
                }
                if let Some(value) = crate::constant(name) {
                    out.push((name.to_owned(), value));
                }
            }
        }
    }
    out
}

fn extension_of(name: &str) -> &'static str {
    const PREFIXES: &[(&str, &str)] = &[
        ("E_", "Core"),
        ("DEBUG_BACKTRACE_", "Core"),
        ("JSON_", "json"),
        ("PREG_", "pcre"),
        ("MB_", "mbstring"),
        ("CURL", "curl"),
        ("FILTER_", "filter"),
        ("FILEINFO_", "fileinfo"),
        ("OPENSSL_", "openssl"),
        ("PASSWORD_", "standard"),
    ];
    PREFIXES.iter().find(|(p, _)| name.starts_with(p)).map_or("standard", |(_, e)| e)
}

pub fn get_defined_constants(args: &[Value]) -> Result<Value> {
    let a = arity("get_defined_constants", args, 0, 1)?;
    let categorize = a.bool_or(0, "categorize", false)?;
    let user = super::runtime::user_constants();
    let mut internal: Vec<(String, Value)> = internal_constants().into_iter().map(|(n, v)| (n, Value::Int(v))).collect();
    if !categorize {
        internal.extend(user);
        let mut out = Array::new();
        for (name, value) in internal {
            out.insert(Value::from(name), value);
        }
        return Ok(Value::from(out));
    }
    let mut groups: Vec<(&'static str, Array)> = Vec::new();
    for (name, value) in internal {
        let extension = extension_of(&name);
        let at = match groups.iter().position(|(e, _)| *e == extension) {
            Some(at) => at,
            None => {
                groups.push((extension, Array::new()));
                groups.len() - 1
            }
        };
        groups[at].1.insert(Value::from(name), value);
    }
    groups.sort_by_key(|(e, _)| if *e == "Core" { 0 } else { 1 });
    let mut out = Array::new();
    for (extension, constants) in groups {
        out.insert(Value::from(extension), Value::from(constants));
    }
    if !user.is_empty() {
        let mut constants = Array::new();
        for (name, value) in user {
            constants.insert(Value::from(name), value);
        }
        out.insert(Value::from("user"), Value::from(constants));
    }
    Ok(Value::from(out))
}

pub fn get_defined_functions(args: &[Value]) -> Result<Value> {
    let a = arity("get_defined_functions", args, 0, 1)?;
    a.bool_or(0, "exclude_disabled", true)?;
    let internal: Vec<Value> = super::REGISTRY.iter().map(|(name, _)| Value::from(*name)).collect();
    let user: Vec<Value> = crate::callable::user_function_names().into_iter().map(|n| Value::from(n.to_ascii_lowercase())).collect();
    let mut out = Array::new();
    out.insert(Value::from("internal"), Value::from(internal));
    out.insert(Value::from("user"), Value::from(user));
    Ok(Value::from(out))
}

pub fn get_include_path(args: &[Value]) -> Result<Value> {
    arity("get_include_path", args, 0, 0)?;
    super::runtime::ini_get(&[Value::from("include_path")])
}

pub fn set_include_path(args: &[Value]) -> Result<Value> {
    let a = arity("set_include_path", args, 1, 1)?;
    let path = a.string(0, "include_path")?;
    if path.is_empty() {
        return Ok(Value::Bool(false));
    }
    super::runtime::ini_set(&[Value::from("include_path"), Value::from(path)])
}

pub fn localeconv(args: &[Value]) -> Result<Value> {
    arity("localeconv", args, 0, 0)?;
    let mut out = Array::new();
    let strings: [(&str, &str); 8] = [
        ("decimal_point", "."),
        ("thousands_sep", ""),
        ("int_curr_symbol", ""),
        ("currency_symbol", ""),
        ("mon_decimal_point", ""),
        ("mon_thousands_sep", ""),
        ("positive_sign", ""),
        ("negative_sign", ""),
    ];
    for (key, value) in strings {
        out.insert(Value::from(key), Value::from(value));
    }
    for key in [
        "int_frac_digits",
        "frac_digits",
        "p_cs_precedes",
        "p_sep_by_space",
        "n_cs_precedes",
        "n_sep_by_space",
        "p_sign_posn",
        "n_sign_posn",
    ] {
        out.insert(Value::from(key), Value::Int(127));
    }
    out.insert(Value::from("grouping"), Value::from(Array::new()));
    out.insert(Value::from("mon_grouping"), Value::from(Array::new()));
    Ok(Value::from(out))
}

pub fn phpinfo(args: &[Value]) -> Result<Value> {
    let a = arity("phpinfo", args, 0, 1)?;
    a.int_or(0, "flags", -1)?;
    let version = super::runtime::phpversion(&[])?.to_php_string();
    let uname = std::fs::read_to_string("/proc/sys/kernel/ostype").unwrap_or_else(|_| "Linux".into());
    crate::sapi::write(&format!(
        "phpinfo()\nPHP Version => {version}\n\nSystem => {}\nServer API => {}\nInclude Path => {}\n",
        uname.trim(),
        crate::sapi::name(),
        super::runtime::ini_get(&[Value::from("include_path")])?.to_php_string(),
    ));
    Ok(Value::Bool(true))
}
