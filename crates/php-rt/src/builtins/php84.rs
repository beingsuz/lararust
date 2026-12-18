use super::args::{Args, validate_callback};
use crate::{Result, Value, invoke};

async fn search(name: &'static str, args: &[Value]) -> Result<Option<(Value, Value)>> {
    let a = Args::checked(name, args)?;
    let array = a.array(0, "array")?;
    let callback = a.value(1);
    validate_callback(name, 2, false, &callback)?;
    for (key, value) in array.iter() {
        if invoke(&callback, vec![value.clone(), key.to_value()]).await?.truthy() {
            return Ok(Some((key.to_value(), value.clone())));
        }
    }
    Ok(None)
}

pub async fn array_find(args: &[Value]) -> Result<Value> {
    Ok(search("array_find", args).await?.map(|(_, v)| v).unwrap_or_default())
}

pub async fn array_find_key(args: &[Value]) -> Result<Value> {
    Ok(search("array_find_key", args).await?.map(|(k, _)| k).unwrap_or_default())
}

pub async fn array_any(args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(search("array_any", args).await?.is_some()))
}

pub async fn array_all(args: &[Value]) -> Result<Value> {
    let a = Args::checked("array_all", args)?;
    let array = a.array(0, "array")?;
    let callback = a.value(1);
    validate_callback("array_all", 2, false, &callback)?;
    for (key, value) in array.iter() {
        if !invoke(&callback, vec![value.clone(), key.to_value()]).await?.truthy() {
            return Ok(Value::Bool(false));
        }
    }
    Ok(Value::Bool(true))
}

pub fn json_validate(args: &[Value]) -> Result<Value> {
    let decoded = super::json_decode(&[args.first().cloned().unwrap_or_default(), Value::Bool(true)])?;
    let valid = super::json_last_error(&[])?.to_int() == 0;
    let _ = decoded;
    Ok(Value::Bool(valid))
}

fn step(text: &str, increment: bool, name: &str) -> Result<Value> {
    if text.is_empty() {
        return Err(crate::Error::of("ValueError", format!("{name}(): Argument #1 ($string) cannot be empty")));
    }
    if !text.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(crate::Error::of("ValueError", format!("{name}(): Argument #1 ($string) must be composed only of alphanumeric ASCII characters")));
    }
    let mut bytes = text.as_bytes().to_vec();
    if increment {
        let mut index = bytes.len();
        loop {
            if index == 0 {
                let first = match bytes[0] {
                    b'0'..=b'9' => b'1',
                    b'a'..=b'z' => b'a',
                    _ => b'A',
                };
                bytes.insert(0, first);
                break;
            }
            index -= 1;
            let (wrapped, next) = match bytes[index] {
                b'9' => (true, b'0'),
                b'z' => (true, b'a'),
                b'Z' => (true, b'A'),
                other => (false, other + 1),
            };
            bytes[index] = next;
            if !wrapped {
                break;
            }
        }
    } else {
        if bytes == b"0" || bytes == b"a" || bytes == b"A" {
            return Err(crate::Error::of("ValueError", format!("{name}(): Argument #1 ($string) \"{text}\" is out of decrement range")));
        }
        let mut index = bytes.len();
        loop {
            index -= 1;
            let (borrow, next) = match bytes[index] {
                b'0' => (true, b'9'),
                b'a' => (true, b'z'),
                b'A' => (true, b'Z'),
                other => (false, other - 1),
            };
            bytes[index] = next;
            if !borrow || index == 0 {
                break;
            }
        }
        if bytes.len() > 1 && matches!(text.as_bytes()[0], b'1' | b'a' | b'A') && bytes[0] != text.as_bytes()[0] && matches!(bytes[0], b'0' | b'z' | b'Z') {
            bytes.remove(0);
        }
    }
    Ok(Value::Str(String::from_utf8(bytes).unwrap_or_default()))
}

pub fn str_increment(args: &[Value]) -> Result<Value> {
    let text = Args::checked("str_increment", args)?.string(0, "string")?;
    step(&text, true, "str_increment")
}

pub fn str_decrement(args: &[Value]) -> Result<Value> {
    let text = Args::checked("str_decrement", args)?.string(0, "string")?;
    step(&text, false, "str_decrement")
}
