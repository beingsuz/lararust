use std::io::Write as _;
use std::process::{Command, Stdio};

use super::args::given_name;
use super::diag::warning;
use super::support::{arity, bytes, text, value_error};
use crate::{Array, Error, Result, Value};

pub fn constant(name: &str) -> Option<i64> {
    Some(match name {
        "LOG_EMERG" => 0,
        "LOG_ALERT" => 1,
        "LOG_CRIT" => 2,
        "LOG_ERR" => 3,
        "LOG_WARNING" => 4,
        "LOG_NOTICE" => 5,
        "LOG_INFO" => 6,
        "LOG_DEBUG" => 7,
        "LOG_KERN" => 0,
        "LOG_USER" => 8,
        "LOG_MAIL" => 16,
        "LOG_DAEMON" => 24,
        "LOG_AUTH" => 32,
        "LOG_SYSLOG" => 40,
        "LOG_LPR" => 48,
        "LOG_NEWS" => 56,
        "LOG_UUCP" => 64,
        "LOG_CRON" => 72,
        "LOG_AUTHPRIV" => 80,
        "LOG_LOCAL0" => 128,
        "LOG_LOCAL1" => 136,
        "LOG_LOCAL2" => 144,
        "LOG_LOCAL3" => 152,
        "LOG_LOCAL4" => 160,
        "LOG_LOCAL5" => 168,
        "LOG_LOCAL6" => 176,
        "LOG_LOCAL7" => 184,
        "LOG_PID" => 1,
        "LOG_CONS" => 2,
        "LOG_ODELAY" => 4,
        "LOG_NDELAY" => 8,
        "LOG_NOWAIT" => 16,
        "LOG_PERROR" => 32,
        "IMAGETYPE_GIF" => 1,
        "IMAGETYPE_JPEG" => 2,
        "IMAGETYPE_PNG" => 3,
        "IMAGETYPE_SWF" => 4,
        "IMAGETYPE_PSD" => 5,
        "IMAGETYPE_BMP" => 6,
        "IMAGETYPE_TIFF_II" => 7,
        "IMAGETYPE_TIFF_MM" => 8,
        "IMAGETYPE_JPC" => 9,
        "IMAGETYPE_JP2" => 10,
        "IMAGETYPE_JPX" => 11,
        "IMAGETYPE_JB2" => 12,
        "IMAGETYPE_SWC" => 13,
        "IMAGETYPE_IFF" => 14,
        "IMAGETYPE_WBMP" => 15,
        "IMAGETYPE_JPEG2000" => 9,
        "IMAGETYPE_XBM" => 16,
        "IMAGETYPE_ICO" => 17,
        "IMAGETYPE_WEBP" => 18,
        "IMAGETYPE_AVIF" => 19,
        "IMAGETYPE_UNKNOWN" => 0,
        "IMAGETYPE_COUNT" => 20,
        _ => return None,
    })
}

fn monotonic() -> (i64, i64) {
    let mut spec = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `spec` is a valid, writable timespec for the duration of the call.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut spec) };
    (spec.tv_sec, spec.tv_nsec)
}

pub fn hrtime(args: &[Value]) -> Result<Value> {
    let a = arity("hrtime", args, 0, 1)?;
    let (seconds, nanoseconds) = monotonic();
    if a.bool_or(0, "as_number", false)? {
        return Ok(Value::Int(seconds * 1_000_000_000 + nanoseconds));
    }
    Ok(Value::from(vec![Value::Int(seconds), Value::Int(nanoseconds)]))
}

pub fn gettimeofday(args: &[Value]) -> Result<Value> {
    let a = arity("gettimeofday", args, 0, 1)?;
    let (seconds, micros) = crate::clock::now();
    let micros = i64::from(micros);
    if a.bool_or(0, "as_float", false)? {
        return Ok(Value::Float(seconds as f64 + micros as f64 / 1_000_000.0));
    }
    let zone = |format: &str| crate::datetime::date(&[Value::from(format), Value::Int(seconds)]).map(|v| v.to_int()).unwrap_or(0);
    let mut out = Array::new();
    out.insert(Value::from("sec"), Value::Int(seconds));
    out.insert(Value::from("usec"), Value::Int(micros));
    out.insert(Value::from("minuteswest"), Value::Int(-zone("Z") / 60));
    out.insert(Value::from("dsttime"), Value::Int(zone("I")));
    Ok(Value::from(out))
}

pub fn getmypid(_: &[Value]) -> Result<Value> {
    Ok(Value::Int(i64::from(std::process::id())))
}

pub fn gethostname(_: &[Value]) -> Result<Value> {
    let mut buffer = [0u8; 256];
    // SAFETY: the pointer and length describe a writable buffer owned by this frame.
    let status = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len() - 1) };
    if status != 0 {
        return Ok(Value::Bool(false));
    }
    let end = buffer.iter().position(|b| *b == 0).unwrap_or(buffer.len());
    Ok(Value::Str(String::from_utf8_lossy(&buffer[..end]).into_owned()))
}

pub fn sleep(args: &[Value]) -> Result<Value> {
    let a = arity("sleep", args, 1, 1)?;
    let seconds = a.int(0, "seconds")?;
    if seconds < 0 {
        return Err(value_error("sleep(): Argument #1 ($seconds) must be greater than or equal to 0"));
    }
    std::thread::sleep(std::time::Duration::from_secs(seconds as u64));
    Ok(Value::Int(0))
}

pub fn time_nanosleep(args: &[Value]) -> Result<Value> {
    let a = arity("time_nanosleep", args, 2, 2)?;
    let (seconds, nanoseconds) = (a.int(0, "seconds")?, a.int(1, "nanoseconds")?);
    if seconds < 0 {
        return Err(value_error("time_nanosleep(): Argument #1 ($seconds) must be greater than or equal to 0"));
    }
    if nanoseconds < 0 {
        return Err(value_error("time_nanosleep(): Argument #2 ($nanoseconds) must be greater than or equal to 0"));
    }
    if nanoseconds > 999_999_999 {
        return Err(value_error("Nanoseconds was not in the range 0 to 999 999 999 or seconds was negative"));
    }
    std::thread::sleep(std::time::Duration::new(seconds as u64, nanoseconds as u32));
    Ok(Value::Bool(true))
}

pub fn error_log(args: &[Value]) -> Result<Value> {
    let a = arity("error_log", args, 1, 4)?;
    let message = bytes(&a, 0, "message")?;
    let kind = a.int_or(1, "message_type", 0)?;
    match kind {
        1 => Ok(Value::Bool(false)),
        3 => {
            let destination = a.string(2, "destination")?;
            let opened = std::fs::OpenOptions::new().append(true).create(true).open(&destination);
            match opened.and_then(|mut file| file.write_all(&message)) {
                Ok(()) => Ok(Value::Bool(true)),
                Err(e) => Err(crate::fs::warning(format!("error_log({destination}): Failed to open stream: {}", crate::fs::sys::io_text(&e)))),
            }
        }
        _ => {
            let mut stderr = std::io::stderr().lock();
            let _ = stderr.write_all(&message);
            let _ = stderr.write_all(b"\n");
            Ok(Value::Bool(true))
        }
    }
}

pub fn error_clear_last(_: &[Value]) -> Result<Value> {
    Ok(Value::Null)
}

pub fn spl_autoload_functions(args: &[Value]) -> Result<Value> {
    super::runtime::spl_autoload_functions(args)
}

pub fn get_included_files(_: &[Value]) -> Result<Value> {
    let files: Vec<Value> = crate::sapi::required_files()
        .into_iter()
        .map(|file| if file.starts_with('/') { file } else { crate::sapi::path(&file) })
        .map(Value::Str)
        .collect();
    Ok(Value::from(files))
}

pub fn get_declared_classes(_: &[Value]) -> Result<Value> {
    let mut names: Vec<String> = crate::class::registered_classes().iter().filter(|def| !def.is_interface).map(|def| def.name.to_owned()).collect();
    if !names.iter().any(|n| n == "stdClass") {
        names.push("stdClass".to_owned());
    }
    names.sort();
    Ok(Value::from(names.into_iter().map(Value::Str).collect::<Vec<_>>()))
}

pub fn get_declared_interfaces(_: &[Value]) -> Result<Value> {
    let mut names: Vec<String> = crate::class::registered_classes().iter().filter(|def| def.is_interface).map(|def| def.name.to_owned()).collect();
    names.sort();
    Ok(Value::from(names.into_iter().map(Value::Str).collect::<Vec<_>>()))
}

pub fn get_declared_traits(_: &[Value]) -> Result<Value> {
    let mut names: Vec<String> = crate::class::registered_classes().iter().flat_map(|def| def.traits.iter().map(|t| t.trim_start_matches('\\').to_owned())).collect();
    names.sort();
    names.dedup();
    Ok(Value::from(names.into_iter().map(Value::Str).collect::<Vec<_>>()))
}

pub fn get_mangled_object_vars(args: &[Value]) -> Result<Value> {
    let a = arity("get_mangled_object_vars", args, 1, 1)?;
    let Some(Value::Object(object)) = a.get(0) else {
        return Err(Error::type_error(format!(
            "get_mangled_object_vars(): Argument #1 ($object) must be of type object, {} given",
            a.get(0).map(given_name).unwrap_or_else(|| "null".into())
        )));
    };
    let subject = args[0].clone();
    let props = crate::class::declared_props(&subject).or_else(|| object.to_array());
    let mut out = Array::new();
    if let Some(Value::Array(entries)) = props {
        for (key, value) in entries.iter() {
            out.insert(Value::Str(crate::class::mangled_property(object.class(), &key.to_string())), value.clone());
        }
    }
    Ok(Value::from(out))
}

pub fn openlog(args: &[Value]) -> Result<Value> {
    arity("openlog", args, 3, 3)?;
    Ok(Value::Bool(true))
}

pub fn syslog(args: &[Value]) -> Result<Value> {
    arity("syslog", args, 2, 2)?;
    Ok(Value::Bool(true))
}

pub fn closelog(_: &[Value]) -> Result<Value> {
    Ok(Value::Bool(true))
}

pub fn escapeshellcmd(args: &[Value]) -> Result<Value> {
    let a = arity("escapeshellcmd", args, 1, 1)?;
    let input = bytes(&a, 0, "command")?;
    if input.contains(&0) {
        return Err(value_error("escapeshellcmd(): Argument #1 ($command) must not contain any null bytes"));
    }
    let mut out = Vec::with_capacity(input.len() * 2);
    let mut open_quote: Option<usize> = None;
    for (index, byte) in input.iter().enumerate() {
        match *byte {
            quote @ (b'"' | b'\'') => {
                if open_quote.is_none() && let Some(found) = input[index + 1..].iter().position(|b| *b == quote) {
                    open_quote = Some(index + 1 + found);
                } else if open_quote.is_some_and(|at| input[at] == quote) {
                    open_quote = None;
                } else {
                    out.push(b'\\');
                }
                out.push(quote);
            }
            b'#' | b'&' | b';' | b'`' | b'|' | b'*' | b'?' | b'~' | b'<' | b'>' | b'^' | b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'$' | b'\\' | b'\n' | 0xff => {
                out.push(b'\\');
                out.push(*byte);
            }
            other => out.push(other),
        }
    }
    Ok(text(out))
}

fn run_shell(func: &str, args: &[Value]) -> Result<Option<(Vec<u8>, i32)>> {
    let a = arity(if func == "shell_exec" { "shell_exec" } else { "passthru" }, args, 1, 2)?;
    let command = a.string(0, "command")?;
    if command.is_empty() {
        return Err(value_error(format!("{func}(): Argument #1 ($command) must not be empty")));
    }
    if command.contains('\0') {
        return Err(value_error(format!("{func}(): Argument #1 ($command) must not contain any null bytes")));
    }
    let output = Command::new("sh").arg("-c").arg(&command).stdin(Stdio::null()).stderr(Stdio::inherit()).output();
    Ok(output.ok().map(|o| (o.stdout, o.status.code().unwrap_or(-1))))
}

pub fn shell_exec(args: &[Value]) -> Result<Value> {
    match run_shell("shell_exec", args)? {
        Some((stdout, _)) if !stdout.is_empty() => Ok(text(stdout)),
        Some(_) => Ok(Value::Null),
        None => Ok(Value::Bool(false)),
    }
}

pub fn passthru(args: &[Value], outs: &mut [Value]) -> Result<Value> {
    match run_shell("passthru", args)? {
        Some((stdout, code)) => {
            crate::sapi::write_bytes(&stdout);
            outs[0] = Value::Int(i64::from(code));
            Ok(Value::Null)
        }
        None => Ok(Value::Bool(false)),
    }
}

pub fn inet_pton(args: &[Value]) -> Result<Value> {
    let a = arity("inet_pton", args, 1, 1)?;
    let address = a.string(0, "ip")?;
    Ok(match address.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(v4)) => text(v4.octets().to_vec()),
        Ok(std::net::IpAddr::V6(v6)) => text(v6.octets().to_vec()),
        Err(_) => Value::Bool(false),
    })
}

pub fn inet_ntop(args: &[Value]) -> Result<Value> {
    let a = arity("inet_ntop", args, 1, 1)?;
    let raw = bytes(&a, 0, "ip")?;
    Ok(match raw.len() {
        4 => Value::Str(std::net::Ipv4Addr::new(raw[0], raw[1], raw[2], raw[3]).to_string()),
        16 => {
            let mut octets = [0u8; 16];
            octets.copy_from_slice(&raw);
            Value::Str(std::net::Ipv6Addr::from(octets).to_string())
        }
        _ => Value::Bool(false),
    })
}

fn is_upload(path: &str) -> bool {
    let candidate = std::path::Path::new(path);
    let (Some(parent), Some(name)) = (candidate.parent(), candidate.file_name()) else { return false };
    let temp = std::env::temp_dir();
    let same_dir = match (parent.canonicalize(), temp.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    same_dir && name.to_string_lossy().starts_with("php") && candidate.is_file()
}

pub fn is_uploaded_file(args: &[Value]) -> Result<Value> {
    let a = arity("is_uploaded_file", args, 1, 1)?;
    Ok(Value::Bool(is_upload(&a.string(0, "filename")?)))
}

pub fn move_uploaded_file(args: &[Value]) -> Result<Value> {
    let a = arity("move_uploaded_file", args, 2, 2)?;
    let (from, to) = (a.string(0, "from")?, a.string(1, "to")?);
    if !is_upload(&from) {
        return Ok(Value::Bool(false));
    }
    let moved = std::fs::rename(&from, &to).or_else(|_| std::fs::copy(&from, &to).and_then(|_| std::fs::remove_file(&from)));
    match moved {
        Ok(()) => Ok(Value::Bool(true)),
        Err(_) => Err(warning(format!("move_uploaded_file(): Unable to move \"{from}\" to \"{to}\""))),
    }
}

pub fn mime_content_type(args: &[Value]) -> Result<Value> {
    let a = arity("mime_content_type", args, 1, 1)?;
    let path = a.string(0, "filename")?;
    if path.is_empty() {
        return Err(value_error("mime_content_type(): Argument #1 ($filename) must not be empty"));
    }
    super::finfo::describe_file("mime_content_type", &[Value::Str(path)], super::finfo::MIME_TYPE)
}
