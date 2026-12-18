use std::cell::{Cell, RefCell};
use std::ffi::CStr;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use super::args::Args;
use super::diag::{raise, warning};
use crate::fs::stream::{self, Backend};
use crate::{Array, BoxFuture, Error, Key, Object, ObjectRef, Result, Value};

thread_local! {
    static GC_ENABLED: Cell<bool> = const { Cell::new(true) };
    static IGNORE_ABORT: Cell<i64> = const { Cell::new(0) };
    static LOCALE: RefCell<String> = RefCell::new(String::from("C"));
}

pub fn reset() {
    GC_ENABLED.with(|c| c.set(true));
    IGNORE_ABORT.with(|c| c.set(0));
    LOCALE.with(|l| *l.borrow_mut() = String::from("C"));
}

pub fn gc_enable(_: &[Value]) -> Result<Value> {
    GC_ENABLED.with(|c| c.set(true));
    Ok(Value::Null)
}

pub fn gc_disable(_: &[Value]) -> Result<Value> {
    GC_ENABLED.with(|c| c.set(false));
    Ok(Value::Null)
}

pub fn gc_enabled(_: &[Value]) -> Result<Value> {
    Ok(Value::Bool(GC_ENABLED.with(Cell::get)))
}

pub fn setlocale(args: &[Value]) -> Result<Value> {
    let mut candidates = Vec::new();
    for value in args.iter().skip(1) {
        match value {
            Value::Array(items) => candidates.extend(items.values().cloned()),
            other => candidates.push(other.clone()),
        }
    }
    for candidate in candidates {
        let name = if candidate.is_null() { String::new() } else { candidate.to_php_string() };
        let resolved = match name.as_str() {
            "0" => Some(LOCALE.with(|l| l.borrow().clone())),
            "" | "C" | "POSIX" => Some("C".to_owned()),
            "C.UTF-8" | "C.utf8" => Some("C.UTF-8".to_owned()),
            _ => None,
        };
        if let Some(found) = resolved {
            if name != "0" {
                LOCALE.with(|l| *l.borrow_mut() = found.clone());
            }
            return Ok(Value::Str(found));
        }
    }
    Ok(Value::Bool(false))
}

fn field(bytes: &[libc::c_char]) -> String {
    // SAFETY: utsname fields are NUL-terminated within their fixed-size arrays.
    unsafe { CStr::from_ptr(bytes.as_ptr()) }.to_string_lossy().into_owned()
}

pub fn php_uname(args: &[Value]) -> Result<Value> {
    let mode = Args::new("php_uname", args).string_or(0, "mode", "a")?;
    if mode.chars().count() != 1 {
        return Err(Error::of("ValueError", "php_uname(): Argument #1 ($mode) must be a single character"));
    }
    // SAFETY: utsname is plain old data and zero-initialisation is a valid state.
    let mut info: libc::utsname = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is a valid, writable utsname.
    unsafe { libc::uname(&mut info) };
    let (sysname, nodename, release, version, machine) =
        (field(&info.sysname), field(&info.nodename), field(&info.release), field(&info.version), field(&info.machine));
    Ok(Value::Str(match mode.as_str() {
        "s" => sysname,
        "n" => nodename,
        "r" => release,
        "v" => version,
        "m" => machine,
        "a" => format!("{sysname} {nodename} {release} {version} {machine}"),
        _ => {
            return Err(Error::of("ValueError", "php_uname(): Argument #1 ($mode) must be one of \"a\", \"m\", \"n\", \"r\", \"s\", or \"v\""));
        }
    }))
}

fn c_string(pointer: *const libc::c_char) -> String {
    if pointer.is_null() {
        return String::new();
    }
    // SAFETY: libc returned a NUL-terminated string that stays alive for the duration of this call.
    unsafe { CStr::from_ptr(pointer) }.to_string_lossy().into_owned()
}

pub fn posix_getpwuid(args: &[Value]) -> Result<Value> {
    let uid = Args::new("posix_getpwuid", args).int(0, "user_id")? as libc::uid_t;
    let mut buffer = vec![0u8; 4096];
    loop {
        // SAFETY: passwd is plain old data and zero-initialisation is a valid state.
        let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
        let mut found: *mut libc::passwd = std::ptr::null_mut();
        // SAFETY: all pointers refer to live locals and the buffer length matches the allocation.
        let status = unsafe { libc::getpwuid_r(uid, &mut entry, buffer.as_mut_ptr().cast(), buffer.len(), &mut found) };
        if status == libc::ERANGE && buffer.len() < 1 << 20 {
            buffer.resize(buffer.len() * 2, 0);
            continue;
        }
        if status != 0 || found.is_null() {
            return Ok(Value::Bool(false));
        }
        let mut out = Array::new();
        out.insert(Value::from("name"), Value::Str(c_string(entry.pw_name)));
        out.insert(Value::from("passwd"), Value::Str(c_string(entry.pw_passwd)));
        out.insert(Value::from("uid"), Value::Int(i64::from(entry.pw_uid)));
        out.insert(Value::from("gid"), Value::Int(i64::from(entry.pw_gid)));
        out.insert(Value::from("gecos"), Value::Str(c_string(entry.pw_gecos)));
        out.insert(Value::from("dir"), Value::Str(c_string(entry.pw_dir)));
        out.insert(Value::from("shell"), Value::Str(c_string(entry.pw_shell)));
        return Ok(Value::from(out));
    }
}

pub fn posix_getgrgid(args: &[Value]) -> Result<Value> {
    let gid = Args::new("posix_getgrgid", args).int(0, "group_id")? as libc::gid_t;
    let mut buffer = vec![0u8; 4096];
    loop {
        // SAFETY: group is plain old data and zero-initialisation is a valid state.
        let mut entry: libc::group = unsafe { std::mem::zeroed() };
        let mut found: *mut libc::group = std::ptr::null_mut();
        // SAFETY: all pointers refer to live locals and the buffer length matches the allocation.
        let status = unsafe { libc::getgrgid_r(gid, &mut entry, buffer.as_mut_ptr().cast(), buffer.len(), &mut found) };
        if status == libc::ERANGE && buffer.len() < 1 << 20 {
            buffer.resize(buffer.len() * 2, 0);
            continue;
        }
        if status != 0 || found.is_null() {
            return Ok(Value::Bool(false));
        }
        let mut members = Array::new();
        let mut cursor = entry.gr_mem;
        // SAFETY: gr_mem is a NULL-terminated array of C strings living inside `buffer`.
        while !cursor.is_null() && unsafe { !(*cursor).is_null() } {
            // SAFETY: the element was just checked to be non-null.
            members.push(Value::Str(c_string(unsafe { *cursor })));
            // SAFETY: stepping within the NULL-terminated array.
            cursor = unsafe { cursor.add(1) };
        }
        let mut out = Array::new();
        out.insert(Value::from("name"), Value::Str(c_string(entry.gr_name)));
        out.insert(Value::from("passwd"), Value::Str(c_string(entry.gr_passwd)));
        out.insert(Value::from("members"), Value::from(members));
        out.insert(Value::from("gid"), Value::Int(i64::from(entry.gr_gid)));
        return Ok(Value::from(out));
    }
}

pub fn usleep(args: &[Value]) -> Result<Value> {
    let micros = Args::new("usleep", args).int(0, "microseconds")?;
    if micros < 0 {
        return Err(Error::of("ValueError", "usleep(): Argument #1 ($microseconds) must be greater than or equal to 0"));
    }
    std::thread::sleep(std::time::Duration::from_micros(micros as u64));
    Ok(Value::Null)
}

pub fn flush(_: &[Value]) -> Result<Value> {
    Ok(Value::Null)
}

pub fn ignore_user_abort(args: &[Value]) -> Result<Value> {
    let previous = IGNORE_ABORT.with(Cell::get);
    if let Some(value) = args.first().filter(|v| !v.is_null()) {
        IGNORE_ABORT.with(|c| c.set(i64::from(value.truthy())));
    }
    Ok(Value::Int(previous))
}

pub fn connection_aborted(_: &[Value]) -> Result<Value> {
    Ok(Value::Int(0))
}

pub fn escapeshellarg(args: &[Value]) -> Result<Value> {
    let text = Args::checked("escapeshellarg", args)?.string(0, "arg")?;
    if text.contains('\0') {
        return Err(Error::of("ValueError", "escapeshellarg(): Argument #1 ($arg) must not contain any null bytes"));
    }
    Ok(Value::Str(format!("'{}'", text.replace('\'', "'\\''"))))
}

pub fn exec(args: &[Value], outs: &mut [Value]) -> Result<Value> {
    let command = Args::new("exec", args).string(0, "command")?;
    if command.is_empty() {
        return Err(Error::of("ValueError", "exec(): Argument #1 ($command) must not be empty"));
    }
    let output = Command::new("sh").arg("-c").arg(&command).stdin(Stdio::null()).stderr(Stdio::inherit()).output();
    let Ok(output) = output else { return Ok(Value::Bool(false)) };
    let mut lines: Vec<String> = output.stdout.split(|b| *b == b'\n').map(|line| {
        let text = crate::fs::text(line.to_vec());
        text.trim_end_matches(|c: char| c.is_ascii_whitespace() || c == '\u{0b}').to_owned()
    }).collect();
    if output.stdout.ends_with(b"\n") || output.stdout.is_empty() {
        lines.pop();
    }
    let last = lines.last().cloned().unwrap_or_default();
    if args.len() > 1 {
        let mut target = match outs.first_mut().map(std::mem::take) {
            Some(Value::Array(existing)) => (*existing).clone(),
            _ => Array::new(),
        };
        for line in lines {
            target.push(Value::Str(line));
        }
        outs[0] = Value::from(target);
    }
    if args.len() > 2 {
        outs[1] = Value::Int(i64::from(output.status.code().unwrap_or(-1)));
    }
    Ok(Value::Str(last))
}

struct Process {
    child: Mutex<Option<std::process::Child>>,
}

impl Object for Process {
    fn class(&self) -> &str {
        "__ProcessResource"
    }

    fn to_string(&self) -> Option<String> {
        Some("Resource id #0".to_owned())
    }

    fn call<'a>(&'a self, method: &'a str, _: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move { Err(Error::of("Error", format!("Call to a member function {method}() on resource"))) })
    }
}

static SCRATCH: AtomicU64 = AtomicU64::new(0);

fn scratch_pair(mode: &str) -> Option<(Value, Stdio)> {
    let path = std::env::temp_dir().join(format!("php-rt-proc-{}-{}", std::process::id(), SCRATCH.fetch_add(1, Ordering::SeqCst)));
    let path_text = path.to_string_lossy().into_owned();
    let mut handle = stream::open_file(&path_text, "w+").ok()?;
    let clone = match &handle.backend {
        Backend::File(file) => file.try_clone().ok()?,
        _ => return None,
    };
    let _ = std::fs::remove_file(&path);
    handle.mode = mode.to_owned();
    Some((stream::create(handle), Stdio::from(clone)))
}

pub fn proc_open(args: &[Value], outs: &mut [Value]) -> Result<Value> {
    let a = Args::new("proc_open", args);
    let mut command = match args.first() {
        Some(Value::Array(parts)) if !parts.is_empty() => {
            let mut parts = parts.values().map(Value::to_php_string);
            let mut command = Command::new(parts.next().unwrap_or_default());
            command.args(parts);
            command
        }
        Some(Value::Array(_)) => return Err(Error::of("ValueError", "proc_open(): Argument #1 ($command) must have at least one element")),
        _ => {
            let mut command = Command::new("sh");
            command.arg("-c").arg(a.string(0, "command")?);
            command
        }
    };
    let specification = a.array(1, "descriptor_spec")?;
    if a.present(3) {
        command.current_dir(a.string(3, "cwd")?);
    }
    if let Some(Value::Array(env)) = args.get(4) {
        command.env_clear();
        for (key, value) in env.iter() {
            command.env(key.to_string(), value.to_php_string());
        }
    }
    let mut pipes = Array::new();
    command.stdin(Stdio::inherit()).stdout(Stdio::inherit()).stderr(Stdio::inherit());
    for (key, descriptor) in specification.iter() {
        let Key::Int(index) = key else { continue };
        let kind = descriptor.index(0).to_php_string();
        let stdio = match kind.as_str() {
            "pipe" if *index == 0 => {
                let sink = stream::create(stream::Stream::memory(Vec::new(), "w", "php://memory", "MEMORY"));
                pipes.insert(Value::Int(0), sink);
                Stdio::null()
            }
            "pipe" => {
                let Some((resource, stdio)) = scratch_pair("r") else {
                    return Err(warning("proc_open(): Unable to create pipe"));
                };
                pipes.insert(Value::Int(*index), resource);
                stdio
            }
            "file" => {
                let path = descriptor.index(1).to_php_string();
                let flavor = descriptor.index(2).to_php_string();
                match stream::open_file(&path, if flavor.is_empty() { "r" } else { &flavor }) {
                    Ok(opened) => match &opened.backend {
                        Backend::File(file) => file.try_clone().map(Stdio::from).unwrap_or_else(|_| Stdio::null()),
                        _ => Stdio::null(),
                    },
                    Err(_) => return Ok(Value::Bool(false)),
                }
            }
            _ => Stdio::inherit(),
        };
        match *index {
            0 => command.stdin(stdio),
            1 => command.stdout(stdio),
            2 => command.stderr(stdio),
            _ => &mut command,
        };
    }
    let Ok(child) = command.spawn() else { return Ok(Value::Bool(false)) };
    if let Some(slot) = outs.first_mut() {
        *slot = Value::from(pipes);
    }
    Ok(Value::Object(ObjectRef::new(Process { child: Mutex::new(Some(child)) })))
}

pub fn proc_close(args: &[Value]) -> Result<Value> {
    let Some(Value::Object(o)) = args.first() else {
        return Err(Error::type_error("proc_close(): Argument #1 ($process) must be of type resource"));
    };
    if o.class() != "__ProcessResource" {
        return Err(Error::type_error("proc_close(): supplied resource is not a valid process resource"));
    }
    Ok(Value::Int(close_child(o).unwrap_or(-1)))
}

fn close_child(object: &ObjectRef) -> Option<i64> {
    let process = process_of(object)?;
    let mut slot = process.child.lock().ok()?;
    let mut child = slot.take()?;
    child.wait().ok().map(|status| i64::from(status.code().unwrap_or(-1)))
}

fn process_of(object: &ObjectRef) -> Option<&Process> {
    let pointer = std::sync::Arc::as_ptr(&object.0).cast::<Process>();
    // SAFETY: the class name check upstream guarantees this object was created as a `Process`.
    Some(unsafe { &*pointer })
}

pub fn session_create_id(args: &[Value]) -> Result<Value> {
    let prefix = Args::new("session_create_id", args).string(0, "prefix")?;
    if !prefix.chars().all(|c| c.is_ascii_alphanumeric() || c == ',' || c == '-') {
        return Err(warning("session_create_id(): Prefix cannot contain special characters. Only the A-Z, a-z, 0-9, \"-\", and \",\" characters are allowed"));
    }
    let hex: String = super::crypto::random_bytes_vec(16).iter().map(|b| format!("{b:02x}")).collect();
    Ok(Value::Str(format!("{prefix}{hex}")))
}

pub fn stream_isatty(_: &[Value]) -> Result<Value> {
    Ok(Value::Bool(false))
}

pub fn stream_resolve_include_path(args: &[Value]) -> Result<Value> {
    let name = Args::new("stream_resolve_include_path", args).string(0, "filename")?;
    if name.is_empty() {
        return Ok(Value::Bool(false));
    }
    let path = std::path::Path::new(&name);
    let candidates: Vec<std::path::PathBuf> = if path.is_absolute() {
        vec![path.to_path_buf()]
    } else {
        [".", "/usr/share/php"].iter().map(|dir| std::path::Path::new(dir).join(path)).collect()
    };
    for candidate in candidates {
        if let Ok(real) = std::fs::canonicalize(&candidate) {
            return Ok(Value::Str(real.to_string_lossy().into_owned()));
        }
    }
    Ok(Value::Bool(false))
}

pub fn stream_context_set_option(_: &[Value]) -> Result<Value> {
    Ok(Value::Bool(true))
}

pub fn opcache_invalidate(_: &[Value]) -> Result<Value> {
    Ok(Value::Bool(false))
}

pub fn memory_reset_peak_usage(_: &[Value]) -> Result<Value> {
    Ok(Value::Null)
}

pub fn get_cfg_var(_: &[Value]) -> Result<Value> {
    Ok(Value::Bool(false))
}

pub fn error_get_last(_: &[Value]) -> Result<Value> {
    Ok(Value::Null)
}

pub fn debug_backtrace(_: &[Value]) -> Result<Value> {
    Ok(Value::from(Vec::<Value>::new()))
}

pub fn spl_autoload_unregister(_: &[Value]) -> Result<Value> {
    Ok(Value::Bool(true))
}

pub fn curl_version(_: &[Value]) -> Result<Value> {
    let mut out = Array::new();
    out.insert(Value::from("version_number"), Value::Int(0x080500));
    out.insert(Value::from("age"), Value::Int(11));
    out.insert(Value::from("features"), Value::Int(0));
    out.insert(Value::from("ssl_version_number"), Value::Int(0));
    out.insert(Value::from("version"), Value::from("8.5.0"));
    out.insert(Value::from("host"), Value::from("x86_64-pc-linux-gnu"));
    out.insert(Value::from("ssl_version"), Value::from("OpenSSL/3.0.0"));
    out.insert(Value::from("libz_version"), Value::from("1.3"));
    out.insert(Value::from("protocols"), Value::from(vec![Value::from("http"), Value::from("https")]));
    Ok(Value::from(out))
}

pub async fn trigger_error(args: &[Value]) -> Result<Value> {
    let a = Args::new("trigger_error", args);
    let message = a.string(0, "message")?;
    let level = a.int_or(1, "error_level", 1024)?;
    if !matches!(level, 256 | 512 | 1024 | 16384) {
        return Err(Error::of("ValueError", "trigger_error(): Argument #2 ($error_level) must be one of E_USER_ERROR, E_USER_WARNING, E_USER_NOTICE, or E_USER_DEPRECATED"));
    }
    if let Some(handler) = super::runtime::handler("error") {
        let result = crate::invoke(&handler, vec![Value::Int(level), Value::Str(message.clone()), Value::from(""), Value::Int(0)]).await?;
        if !matches!(result, Value::Bool(false)) {
            return Ok(Value::Bool(true));
        }
    }
    if super::runtime::error_reporting(&[])?.to_int() & level == 0 {
        return Ok(Value::Bool(true));
    }
    Err(raise(level, message))
}

pub async fn user_error(args: &[Value]) -> Result<Value> {
    trigger_error(args).await
}
