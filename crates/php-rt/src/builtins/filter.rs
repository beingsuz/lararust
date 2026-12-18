use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use fancy_regex::Regex;

use super::array::array_value;
use super::support::{arity, text, value_error};
use super::url;
use crate::value::{Numeric, numeric_string};
use crate::{Array, Error, Key, Result, Value};

const REQUIRE_SCALAR: i64 = 33_554_432;
const REQUIRE_ARRAY: i64 = 16_777_216;
const FORCE_ARRAY: i64 = 67_108_864;
const NULL_ON_FAILURE: i64 = 134_217_728;
const ALLOW_OCTAL: i64 = 1;
const ALLOW_HEX: i64 = 2;
const STRIP_LOW: i64 = 4;
const STRIP_HIGH: i64 = 8;
const STRIP_BACKTICK: i64 = 512;
const ENCODE_LOW: i64 = 16;
const ENCODE_HIGH: i64 = 32;
const ENCODE_AMP: i64 = 64;
const ALLOW_THOUSAND: i64 = 8192;
const PATH_REQUIRED: i64 = 262_144;
const QUERY_REQUIRED: i64 = 524_288;
const IPV4: i64 = 1_048_576;
const IPV6: i64 = 2_097_152;
const NO_RES_RANGE: i64 = 4_194_304;
const NO_PRIV_RANGE: i64 = 8_388_608;
const GLOBAL_RANGE: i64 = 268_435_456;
const HOSTNAME: i64 = 1_048_576;
const EMAIL_UNICODE: i64 = 1_048_576;

const VALIDATE_INT: i64 = 257;
const VALIDATE_BOOL: i64 = 258;
const VALIDATE_FLOAT: i64 = 259;
const VALIDATE_REGEXP: i64 = 272;
const VALIDATE_URL: i64 = 273;
const VALIDATE_EMAIL: i64 = 274;
const VALIDATE_IP: i64 = 275;
const VALIDATE_MAC: i64 = 276;
const VALIDATE_DOMAIN: i64 = 277;
const UNSAFE_RAW: i64 = 516;
const FILTER_CALLBACK: i64 = 1024;
const SANITIZE_EMAIL: i64 = 517;
const SANITIZE_URL: i64 = 518;
const SANITIZE_NUMBER_INT: i64 = 519;
const SANITIZE_FULL_SPECIAL_CHARS: i64 = 522;
const SANITIZE_ADD_SLASHES: i64 = 523;

struct Context {
    filter: i64,
    flags: i64,
    options: Option<Arc<Array>>,
    callback: Option<Value>,
}

impl Context {
    fn option(&self, name: &str) -> Option<&Value> {
        self.options.as_ref().and_then(|o| o.get_key(&Key::Str(name.to_owned())))
    }

    fn has(&self, flag: i64) -> bool {
        self.flags & flag != 0
    }
}

fn trimmed(bytes: &[u8]) -> &[u8] {
    let is_blank = |b: &u8| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b);
    let start = bytes.iter().position(|b| !is_blank(b)).unwrap_or(bytes.len());
    let end = bytes.iter().rposition(|b| !is_blank(b)).map_or(start, |p| p + 1);
    &bytes[start..end]
}

fn parse_decimal(digits: &[u8], negative: bool) -> Option<i64> {
    let mut total: i128 = 0;
    for d in digits {
        total = total * 10 + i128::from(d - b'0');
        if total > i128::from(i64::MAX) + 1 {
            return None;
        }
    }
    let total = if negative { -total } else { total };
    i64::try_from(total).ok()
}

fn parse_radix(digits: &[u8], radix: u32) -> Option<i64> {
    let mut total: u128 = 0;
    for d in digits {
        let value = (*d as char).to_digit(radix)?;
        total = total * u128::from(radix) + u128::from(value);
        if total > u128::from(u64::MAX) {
            return None;
        }
    }
    Some(total as u64 as i64)
}

fn validate_int(input: &[u8], ctx: &Context) -> Result<Option<Value>> {
    let body = trimmed(input);
    if body.is_empty() {
        return Ok(None);
    }
    let parsed = if body[0] == b'0' {
        let rest = &body[1..];
        if ctx.has(ALLOW_HEX) && matches!(rest.first(), Some(b'x' | b'X')) {
            if rest.len() == 1 { None } else { parse_radix(&rest[1..], 16) }
        } else if ctx.has(ALLOW_OCTAL) {
            let rest = if matches!(rest.first(), Some(b'o' | b'O')) { &rest[1..] } else { rest };
            if rest.is_empty() && body.len() > 1 && matches!(body[1], b'o' | b'O') { None } else { parse_radix(rest, 8) }
        } else if rest.is_empty() {
            Some(0)
        } else {
            None
        }
    } else {
        let (negative, digits) = match body[0] {
            b'-' => (true, &body[1..]),
            b'+' => (false, &body[1..]),
            _ => (false, body),
        };
        if digits == b"0" {
            Some(0)
        } else if digits.first().is_some_and(|d| (b'1'..=b'9').contains(d)) && digits.iter().all(u8::is_ascii_digit) {
            parse_decimal(digits, negative)
        } else {
            None
        }
    };
    let Some(number) = parsed else { return Ok(None) };
    if ctx.option("min_range").is_some_and(|m| number < m.to_int()) || ctx.option("max_range").is_some_and(|m| number > m.to_int()) {
        return Ok(None);
    }
    Ok(Some(Value::Int(number)))
}

fn validate_bool(input: &[u8]) -> Option<Value> {
    let lowered = trimmed(input).to_ascii_lowercase();
    match lowered.as_slice() {
        b"1" | b"true" | b"on" | b"yes" => Some(Value::Bool(true)),
        b"" | b"0" | b"false" | b"off" | b"no" => Some(Value::Bool(false)),
        _ => None,
    }
}

fn validate_float(input: &[u8], ctx: &Context) -> Result<Option<Value>> {
    let decimal = match ctx.option("decimal") {
        Some(v) => {
            let s = v.to_php_string();
            if s.len() != 1 {
                return Err(value_error("filter_var(): \"decimal\" option must be one character long"));
            }
            s.as_bytes()[0]
        }
        None => b'.',
    };
    let thousand: Vec<u8> = match ctx.option("thousand") {
        Some(v) => {
            let s = v.to_php_string().into_bytes();
            if s.is_empty() {
                return Err(value_error("filter_var(): \"thousand\" option must not be empty"));
            }
            s
        }
        None => b"',.".to_vec(),
    };
    let body = trimmed(input);
    if body.is_empty() {
        return Ok(None);
    }
    let mut num = String::new();
    let mut i = 0;
    if matches!(body[0], b'-' | b'+') {
        num.push(body[0] as char);
        i = 1;
    }
    let mut first = true;
    loop {
        let mut digits = 0;
        while i < body.len() && body[i].is_ascii_digit() {
            num.push(body[i] as char);
            i += 1;
            digits += 1;
        }
        let at = body.get(i).copied();
        if at.is_none() || at == Some(decimal) || matches!(at, Some(b'e' | b'E')) {
            if !first && digits != 3 {
                return Ok(None);
            }
            if at == Some(decimal) {
                num.push('.');
                i += 1;
                while i < body.len() && body[i].is_ascii_digit() {
                    num.push(body[i] as char);
                    i += 1;
                }
            }
            if matches!(body.get(i), Some(b'e' | b'E')) {
                num.push(body[i] as char);
                i += 1;
                if matches!(body.get(i), Some(b'+' | b'-')) {
                    num.push(body[i] as char);
                    i += 1;
                }
                while i < body.len() && body[i].is_ascii_digit() {
                    num.push(body[i] as char);
                    i += 1;
                }
            }
            break;
        }
        let is_thousand = ctx.has(ALLOW_THOUSAND) && at.is_some_and(|c| thousand.contains(&c));
        if !is_thousand {
            return Ok(None);
        }
        if if first { !(1..=3).contains(&digits) } else { digits != 3 } {
            return Ok(None);
        }
        first = false;
        i += 1;
    }
    if i != body.len() {
        return Ok(None);
    }
    let number = match numeric_string(&num) {
        Some(Numeric::Int(n)) => n as f64,
        Some(Numeric::Float(f)) => {
            if (f == 0.0 && num.len() > 1 && num.bytes().any(|b| (b'1'..=b'9').contains(&b))) || !f.is_finite() {
                return Ok(None);
            }
            f
        }
        None => return Ok(None),
    };
    if ctx.option("min_range").is_some_and(|m| number < m.to_float()) || ctx.option("max_range").is_some_and(|m| number > m.to_float()) {
        return Ok(None);
    }
    Ok(Some(Value::Float(number)))
}

fn email_regex(unicode: bool) -> Option<Arc<Regex>> {
    static CACHE: OnceLock<Mutex<HashMap<bool, Option<Arc<Regex>>>>> = OnceLock::new();
    let mut cache = CACHE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    cache
        .entry(unicode)
        .or_insert_with(|| {
            let high = if unicode { r"\x{80}-\x{10FFFF}" } else { "" };
            let atom = format!(r#"(?:[\x21\x23-\x27\x2A\x2B\x2D\x2F-\x39\x3D\x3F\x5E-\x7E{high}]+)"#);
            let quoted = format!(r#"(?:\x22(?:[\x01-\x08\x0B\x0C\x0E-\x1F\x21\x23-\x5B\x5D-\x7F{high}]|(?:\x5C[\x00-\x7F]))*\x22)"#);
            let part = format!("(?:{atom}|{quoted})");
            let octet = r"(?:(?:25[0-5])|(?:2[0-4][0-9])|(?:1[0-9]{2})|(?:[1-9]?[0-9]))";
            let pattern = format!(
                r"(?i)\A(?!(?:(?:\x22?\x5C[\x00-\x7E]\x22?)|(?:\x22?[^\x5C\x22]\x22?)){{255,}})(?!(?:(?:\x22?\x5C[\x00-\x7E]\x22?)|(?:\x22?[^\x5C\x22]\x22?)){{65,}}@){part}(?:\.{part})*@(?:(?:(?!.*[^.]{{64,}})(?:(?:(?:xn--)?[a-z0-9]+(?:-+[a-z0-9]+)*\.){{1,126}}){{1,}}(?:(?:[a-z][a-z0-9]*)|(?:(?:xn--)[a-z0-9]+))(?:-+[a-z0-9]+)*)|(?:\[(?:(?:IPv6:(?:(?:[a-f0-9]{{1,4}}(?::[a-f0-9]{{1,4}}){{7}})|(?:(?!(?:.*[a-f0-9][:\]]){{7,}})(?:[a-f0-9]{{1,4}}(?::[a-f0-9]{{1,4}}){{0,5}})?::(?:[a-f0-9]{{1,4}}(?::[a-f0-9]{{1,4}}){{0,5}})?)))|(?:(?:IPv6:(?:(?:[a-f0-9]{{1,4}}(?::[a-f0-9]{{1,4}}){{5}}:)|(?:(?!(?:.*[a-f0-9]:){{5,}})(?:[a-f0-9]{{1,4}}(?::[a-f0-9]{{1,4}}){{0,3}})?::(?:[a-f0-9]{{1,4}}(?::[a-f0-9]{{1,4}}){{0,3}}:)?)))?{octet}(?:\.{octet}){{3}}))\]))\z"
            );
            Regex::new(&pattern).ok().map(Arc::new)
        })
        .clone()
}

fn validate_email(input: &[u8], ctx: &Context) -> Option<Value> {
    if input.len() > 320 {
        return None;
    }
    let subject = std::str::from_utf8(input).ok()?;
    let regex = email_regex(ctx.has(EMAIL_UNICODE))?;
    matches!(regex.is_match(subject), Ok(true)).then(|| text(input.to_vec()))
}

fn domain_ok(domain: &[u8], hostname: bool) -> bool {
    let mut end = domain.len();
    if end > 0 && domain[end - 1] == b'.' {
        end -= 1;
    }
    if end > 253 {
        return false;
    }
    let at = |i: usize| domain.get(i).copied().unwrap_or(0);
    let alnum = |b: u8| b.is_ascii_alphanumeric();
    if at(0) == b'.' || (hostname && !alnum(at(0))) {
        return false;
    }
    let mut counter: u32 = 1;
    for i in 0..end {
        if domain[i] == b'.' {
            if at(i + 1) == b'.' || (hostname && (i == 0 || !alnum(domain[i - 1]) || !alnum(at(i + 1)))) {
                return false;
            }
            counter = 0;
        } else if counter > 63 || (hostname && domain[i] != b'-' && !alnum(domain[i])) {
            return false;
        }
        counter += 1;
    }
    !(hostname && (end == 0 || !alnum(domain[end - 1])))
}

fn validate_domain(input: &[u8], ctx: &Context) -> Option<Value> {
    domain_ok(input, ctx.has(HOSTNAME)).then(|| text(input.to_vec()))
}

fn userinfo_valid(info: &[u8]) -> bool {
    let mut i = 0;
    while i < info.len() {
        let c = info[i];
        if c.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:".contains(&c) {
            i += 1;
        } else if c == b'%' && info.get(i + 1).is_some_and(u8::is_ascii_hexdigit) && info.get(i + 2).is_some_and(u8::is_ascii_hexdigit) {
            i += 3;
        } else {
            return false;
        }
    }
    true
}

fn validate_url(input: &[u8], ctx: &Context) -> Option<Value> {
    let allowed = |c: &u8| c.is_ascii_alphanumeric() || b"$-_.+!*'(),{}|\\^~[]`<>#%\";/?:@&=".contains(c);
    if !input.iter().all(allowed) {
        return None;
    }
    let parsed = url::parse(input)?;
    let scheme = parsed.scheme.as_deref().map(|s| s.to_ascii_lowercase());
    if matches!(scheme.as_deref(), Some(b"http" | b"https")) {
        let host = parsed.host.as_deref()?;
        let bracketed = host.len() > 1 && host[0] == b'[' && host[host.len() - 1] == b']';
        let v6_ok = bracketed && std::str::from_utf8(&host[1..host.len() - 1]).is_ok_and(|h| h.parse::<std::net::Ipv6Addr>().is_ok());
        if !v6_ok && !domain_ok(host, true) {
            return None;
        }
    }
    let host_optional = matches!(scheme.as_deref(), Some(b"mailto" | b"news" | b"file"));
    if scheme.is_none()
        || (parsed.host.is_none() && !host_optional)
        || (ctx.has(PATH_REQUIRED) && parsed.path.is_none())
        || (ctx.has(QUERY_REQUIRED) && parsed.query.is_none())
    {
        return None;
    }
    if parsed.user.as_deref().is_some_and(|u| !userinfo_valid(u)) || parsed.pass.as_deref().is_some_and(|p| !userinfo_valid(p)) {
        return None;
    }
    Some(text(input.to_vec()))
}

fn ipv4_octets(input: &str) -> Option<[u8; 4]> {
    let parts: Vec<&str> = input.split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let mut out = [0u8; 4];
    for (slot, part) in out.iter_mut().zip(parts) {
        if part.is_empty() || part.len() > 3 || !part.bytes().all(|b| b.is_ascii_digit()) || (part.len() > 1 && part.starts_with('0')) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    Some(out)
}

fn ipv4_allowed(ip: [u8; 4], flags: i64) -> bool {
    let private = ip[0] == 10 || (ip[0] == 172 && (16..=31).contains(&ip[1])) || (ip[0] == 192 && ip[1] == 168);
    let reserved = ip[0] == 0 || ip[0] >= 240 || ip[0] == 127 || (ip[0] == 169 && ip[1] == 254);
    let global_only = flags & GLOBAL_RANGE != 0;
    let special = (ip[0] == 100 && (64..=127).contains(&ip[1]))
        || (ip[0] == 192 && ip[1] == 0 && ip[2] == 0)
        || (ip[0] == 192 && ip[1] == 0 && ip[2] == 2)
        || (ip[0] == 198 && (ip[1] == 18 || ip[1] == 19))
        || (ip[0] == 198 && ip[1] == 51 && ip[2] == 100)
        || (ip[0] == 203 && ip[1] == 0 && ip[2] == 113);
    !((flags & NO_PRIV_RANGE != 0 || global_only) && private) && !((flags & NO_RES_RANGE != 0 || global_only) && reserved) && !(global_only && special)
}

fn ipv6_allowed(ip: std::net::Ipv6Addr, flags: i64) -> bool {
    let w = ip.segments();
    let global_only = flags & GLOBAL_RANGE != 0;
    let private = (0xfc00..=0xfdff).contains(&w[0]);
    let mapped = w[..5].iter().all(|x| *x == 0) && w[5] == 0xffff;
    let low = w[..6].iter().all(|x| *x == 0) && (w[6] != 0 || w[7] <= 1);
    let reserved = low || mapped || (0xfe80..=0xfebf).contains(&w[0]);
    let special = (w[0] == 0x0100 && w[1..4].iter().all(|x| *x == 0))
        || (w[0] == 0x2001 && (w[1] < 0x0200 || w[1] == 0x0db8))
        || w[0] == 0x2002;
    !((flags & NO_PRIV_RANGE != 0 || global_only) && private)
        && !((flags & NO_RES_RANGE != 0 || global_only) && reserved)
        && !(global_only && special)
}

fn validate_ip(input: &[u8], ctx: &Context) -> Option<Value> {
    let subject = std::str::from_utf8(input).ok()?;
    let (want4, want6) = match (ctx.has(IPV4), ctx.has(IPV6)) {
        (false, false) | (true, true) => (true, true),
        (v4, v6) => (v4, v6),
    };
    let ok = if subject.contains(':') {
        want6 && subject.parse::<std::net::Ipv6Addr>().is_ok_and(|ip| ipv6_allowed(ip, ctx.flags))
    } else if subject.contains('.') {
        want4 && ipv4_octets(subject).is_some_and(|ip| ipv4_allowed(ip, ctx.flags))
    } else {
        false
    };
    ok.then(|| text(input.to_vec()))
}

fn validate_mac(input: &[u8], ctx: &Context) -> Result<Option<Value>> {
    let Ok(subject) = std::str::from_utf8(input) else { return Ok(None) };
    let separator = match ctx.option("separator") {
        Some(v) => {
            let s = v.to_php_string();
            if s.len() != 1 {
                return Err(value_error("filter_var(): \"separator\" option must be one character long"));
            }
            Some(s.as_bytes()[0])
        }
        None => None,
    };
    let (tokens, size, width, used) = match input.len() {
        14 => (3, 4, 4, b'.'),
        17 if input.get(2) == Some(&b'-') => (6, 2, 2, b'-'),
        17 if input.get(2) == Some(&b':') => (6, 2, 2, b':'),
        _ => return Ok(None),
    };
    if separator.is_some_and(|s| s != used) {
        return Ok(None);
    }
    let groups: Vec<&str> = subject.split(used as char).collect();
    let valid = groups.len() == tokens && groups.iter().all(|g| g.len() == size && g.bytes().all(|b| b.is_ascii_hexdigit()));
    let _ = width;
    Ok(valid.then(|| text(input.to_vec())))
}

fn validate_regexp(input: &[u8], ctx: &Context) -> Result<Option<Value>> {
    let Some(pattern) = ctx.option("regexp") else {
        return Err(value_error("filter_var(): \"regexp\" option is missing"));
    };
    let subject = text(input.to_vec());
    let found = super::preg::preg_match(&[pattern.clone(), subject.clone()], None)?;
    Ok(matches!(found, Value::Int(n) if n > 0).then_some(subject))
}

fn raw(input: &[u8], ctx: &Context) -> Value {
    let mut out = Vec::with_capacity(input.len());
    for &b in input {
        if (ctx.has(STRIP_LOW) && b < 32) || (ctx.has(STRIP_HIGH) && b > 127) || (ctx.has(STRIP_BACKTICK) && b == b'`') {
            continue;
        }
        if (ctx.has(ENCODE_LOW) && b < 32) || (ctx.has(ENCODE_HIGH) && b > 127) || (ctx.has(ENCODE_AMP) && b == b'&') {
            out.extend_from_slice(format!("&#{b};").as_bytes());
        } else {
            out.push(b);
        }
    }
    text(out)
}

fn keep_only(input: &[u8], allowed: impl Fn(u8) -> bool) -> Value {
    text(input.iter().copied().filter(|b| allowed(*b)).collect())
}

fn scalar(value: &Value, ctx: &Context) -> Result<Option<Value>> {
    let input = match value {
        Value::Object(o) => match o.to_string() {
            Some(s) => s.into_bytes(),
            None => return Ok(None),
        },
        Value::Array(_) => return Ok(None),
        other => other.to_php_string().into_bytes(),
    };
    Ok(match ctx.filter {
        VALIDATE_INT => validate_int(&input, ctx)?,
        VALIDATE_BOOL => validate_bool(&input),
        VALIDATE_FLOAT => validate_float(&input, ctx)?,
        VALIDATE_REGEXP => validate_regexp(&input, ctx)?,
        VALIDATE_URL => validate_url(&input, ctx),
        VALIDATE_EMAIL => validate_email(&input, ctx),
        VALIDATE_IP => validate_ip(&input, ctx),
        VALIDATE_MAC => validate_mac(&input, ctx)?,
        VALIDATE_DOMAIN => validate_domain(&input, ctx),
        UNSAFE_RAW => Some(raw(&input, ctx)),
        SANITIZE_NUMBER_INT => Some(keep_only(&input, |b| b.is_ascii_digit() || b == b'+' || b == b'-')),
        SANITIZE_EMAIL => Some(keep_only(&input, |b| b.is_ascii_alphanumeric() || b"!#$%&'*+-=?^_`{|}~@.[]".contains(&b))),
        SANITIZE_URL => Some(keep_only(&input, |b| b.is_ascii_alphanumeric() || b"$-_.+!*'(),{}|\\^~[]`<>#%\";/?:@&=".contains(&b))),
        SANITIZE_ADD_SLASHES => super::string::addslashes(&[text(input)]).map(Some)?,
        FILTER_CALLBACK => {
            let callable = ctx.callback.clone().unwrap_or_default();
            Some(crate::class::block_on(crate::invoke(&callable, vec![text(input)]))?)
        }
        SANITIZE_FULL_SPECIAL_CHARS => Some(Value::Str(super::html::escape_html(&String::from_utf8_lossy(&input), 3, true))),
        _ => None,
    })
}

fn failure(ctx: &Context) -> Value {
    if ctx.has(NULL_ON_FAILURE) { Value::Null } else { Value::Bool(false) }
}

fn defaulted(result: Value, ctx: &Context) -> Value {
    let failed = if ctx.has(NULL_ON_FAILURE) { result.is_null() } else { matches!(result, Value::Bool(false)) };
    match ctx.option("default") {
        Some(default) if failed => default.clone(),
        _ => result,
    }
}

fn leaf(value: &Value, ctx: &Context) -> Result<Value> {
    let result = scalar(value, ctx)?.map_or_else(|| defaulted(failure(ctx), ctx), |v| defaulted(v, ctx));
    Ok(result)
}

fn map_elements(value: &Value, ctx: &Context) -> Result<Value> {
    match value {
        Value::Array(items) => {
            let mut out = Array::new();
            for (key, item) in items.iter() {
                out.insert_key(key.clone(), map_elements(item, ctx)?);
            }
            Ok(array_value(out))
        }
        other => leaf(other, ctx),
    }
}

fn apply(value: &Value, ctx: &Context) -> Result<Value> {
    let array_mode = ctx.has(REQUIRE_ARRAY) || ctx.has(FORCE_ARRAY);
    match value {
        Value::Array(_) if array_mode => map_elements(value, ctx),
        Value::Array(_) => Ok(failure(ctx)),
        _ if ctx.has(REQUIRE_ARRAY) => Ok(failure(ctx)),
        _ => {
            let result = leaf(value, ctx)?;
            Ok(if ctx.has(FORCE_ARRAY) { array_value(Array::from_values([result])) } else { result })
        }
    }
}

pub fn filter_var(args: &[Value]) -> Result<Value> {
    let a = arity("filter_var", args, 1, 3)?;
    let filter = a.int_or(1, "filter", UNSAFE_RAW)?;
    let (mut flags, mut options, mut callback) = (0, None, None);
    match a.get(2) {
        Some(Value::Array(settings)) => {
            flags = settings.get_key(&Key::Str("flags".into())).map_or(0, Value::to_int);
            match settings.get_key(&Key::Str("options".into())) {
                Some(Value::Array(inner)) if filter != FILTER_CALLBACK => options = Some(inner.clone()),
                Some(other) if filter == FILTER_CALLBACK => callback = Some(other.clone()),
                _ => {}
            }
        }
        Some(Value::Null) | None => {}
        Some(Value::Int(_) | Value::Bool(_) | Value::Float(_)) => flags = a.int(2, "options")?,
        Some(Value::Str(s)) if numeric_string(s).is_some() => flags = a.int(2, "options")?,
        Some(_) => return Err(a.mismatch(2, "options", "array|int")),
    }
    if filter == FILTER_CALLBACK {
        let valid = callback.as_ref().is_some_and(|c| super::args::validate_callback("filter_var", 3, false, c).is_ok());
        if !valid {
            return Err(Error::type_error("filter_var(): Option must be a valid callback"));
        }
    }
    let known = matches!(
        filter,
        VALIDATE_INT | VALIDATE_BOOL | VALIDATE_FLOAT | VALIDATE_REGEXP | VALIDATE_URL | VALIDATE_EMAIL | VALIDATE_IP | VALIDATE_MAC | VALIDATE_DOMAIN | UNSAFE_RAW
            | FILTER_CALLBACK | SANITIZE_EMAIL | SANITIZE_URL | SANITIZE_NUMBER_INT | SANITIZE_FULL_SPECIAL_CHARS | SANITIZE_ADD_SLASHES
    );
    if !known {
        return Ok(Value::Bool(false));
    }
    let mut ctx = Context { filter, flags, options, callback };
    if !ctx.has(REQUIRE_ARRAY) && !ctx.has(FORCE_ARRAY) {
        ctx.flags |= REQUIRE_SCALAR;
    }
    apply(&a.value(0), &ctx).map_err(|e| match e {
        Error::Exception { .. } => e,
        other => other,
    })
}

pub fn filter_constants(name: &str) -> Option<i64> {
    Some(match name {
        "FILTER_FLAG_NONE" => 0,
        "FILTER_REQUIRE_SCALAR" => REQUIRE_SCALAR,
        "FILTER_REQUIRE_ARRAY" => REQUIRE_ARRAY,
        "FILTER_FORCE_ARRAY" => FORCE_ARRAY,
        "FILTER_NULL_ON_FAILURE" => NULL_ON_FAILURE,
        "FILTER_VALIDATE_BOOL" => VALIDATE_BOOL,
        "FILTER_VALIDATE_FLOAT" => VALIDATE_FLOAT,
        "FILTER_VALIDATE_REGEXP" => VALIDATE_REGEXP,
        "FILTER_VALIDATE_DOMAIN" => VALIDATE_DOMAIN,
        "FILTER_VALIDATE_MAC" => VALIDATE_MAC,
        "FILTER_DEFAULT" | "FILTER_UNSAFE_RAW" => UNSAFE_RAW,
        "FILTER_SANITIZE_STRING" | "FILTER_SANITIZE_STRIPPED" => 513,
        "FILTER_SANITIZE_ENCODED" => 514,
        "FILTER_SANITIZE_SPECIAL_CHARS" => 515,
        "FILTER_SANITIZE_FULL_SPECIAL_CHARS" => SANITIZE_FULL_SPECIAL_CHARS,
        "FILTER_SANITIZE_EMAIL" => SANITIZE_EMAIL,
        "FILTER_SANITIZE_URL" => SANITIZE_URL,
        "FILTER_SANITIZE_NUMBER_INT" => SANITIZE_NUMBER_INT,
        "FILTER_SANITIZE_NUMBER_FLOAT" => 520,
        "FILTER_SANITIZE_ADD_SLASHES" => SANITIZE_ADD_SLASHES,
        "FILTER_CALLBACK" => FILTER_CALLBACK,
        "FILTER_FLAG_ALLOW_OCTAL" => ALLOW_OCTAL,
        "FILTER_FLAG_ALLOW_HEX" => ALLOW_HEX,
        "FILTER_FLAG_STRIP_LOW" => STRIP_LOW,
        "FILTER_FLAG_STRIP_HIGH" => STRIP_HIGH,
        "FILTER_FLAG_STRIP_BACKTICK" => STRIP_BACKTICK,
        "FILTER_FLAG_ENCODE_LOW" => ENCODE_LOW,
        "FILTER_FLAG_ENCODE_HIGH" => ENCODE_HIGH,
        "FILTER_FLAG_ENCODE_AMP" => ENCODE_AMP,
        "FILTER_FLAG_NO_ENCODE_QUOTES" => 128,
        "FILTER_FLAG_EMPTY_STRING_NULL" => 256,
        "FILTER_FLAG_ALLOW_FRACTION" => 4096,
        "FILTER_FLAG_ALLOW_THOUSAND" => ALLOW_THOUSAND,
        "FILTER_FLAG_ALLOW_SCIENTIFIC" => 16_384,
        "FILTER_FLAG_PATH_REQUIRED" => PATH_REQUIRED,
        "FILTER_FLAG_QUERY_REQUIRED" => QUERY_REQUIRED,
        "FILTER_FLAG_IPV4" => IPV4,
        "FILTER_FLAG_IPV6" => IPV6,
        "FILTER_FLAG_NO_RES_RANGE" => NO_RES_RANGE,
        "FILTER_FLAG_NO_PRIV_RANGE" => NO_PRIV_RANGE,
        "FILTER_FLAG_GLOBAL_RANGE" => GLOBAL_RANGE,
        "FILTER_FLAG_HOSTNAME" => HOSTNAME,
        "FILTER_FLAG_EMAIL_UNICODE" => EMAIL_UNICODE,
        "INPUT_POST" => 0,
        "INPUT_GET" => 1,
        "INPUT_COOKIE" => 2,
        "INPUT_ENV" => 4,
        "INPUT_SERVER" => 5,
        "PREG_NO_ERROR" => 0,
        "PREG_INTERNAL_ERROR" => 1,
        "PREG_BACKTRACK_LIMIT_ERROR" => 2,
        "PREG_RECURSION_LIMIT_ERROR" => 3,
        "PREG_BAD_UTF8_ERROR" => 4,
        "PREG_BAD_UTF8_OFFSET_ERROR" => 5,
        "PREG_JIT_STACKLIMIT_ERROR" => 6,
        "PREG_GREP_INVERT" => 1,
        "PHP_URL_SCHEME" => 0,
        "PHP_URL_HOST" => 1,
        "PHP_URL_PORT" => 2,
        "PHP_URL_USER" => 3,
        "PHP_URL_PASS" => 4,
        "PHP_URL_PATH" => 5,
        "PHP_URL_QUERY" => 6,
        "PHP_URL_FRAGMENT" => 7,
        "CASE_LOWER" => 0,
        "CASE_UPPER" => 1,
        _ => return None,
    })
}
