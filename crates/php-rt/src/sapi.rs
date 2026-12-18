use std::cell::RefCell;
use std::collections::BTreeMap;

use crate::{Array, Location, Value};

#[derive(Default)]
struct Request {
    globals: BTreeMap<String, Location>,
    headers: Vec<(String, String)>,
    status: u16,
    output: Vec<u8>,
    input: String,
}

thread_local! {
    static REQUEST: RefCell<Request> = RefCell::new(Request { status: 200, ..Request::default() });
}

pub const SUPERGLOBALS: &[&str] = &["_SERVER", "_GET", "_POST", "_COOKIE", "_FILES", "_REQUEST", "_ENV", "_SESSION", "GLOBALS"];

pub fn reset() {
    REQUEST.with(|r| *r.borrow_mut() = Request { status: 200, ..Request::default() });
    reset_required();
}

pub fn global(name: &str) -> Location {
    REQUEST.with(|r| {
        r.borrow_mut()
            .globals
            .entry(name.to_owned())
            .or_insert_with(|| Location::new(Value::from(Array::new())))
            .clone()
    })
}

pub fn set_global(name: &str, value: Value) {
    let _ = global(name).set(value);
}

pub fn set_input(body: String) {
    REQUEST.with(|r| r.borrow_mut().input = body);
}

pub fn input() -> String {
    REQUEST.with(|r| r.borrow().input.clone())
}

pub fn header(line: &str, replace: bool, status: Option<u16>) {
    REQUEST.with(|r| {
        let mut request = r.borrow_mut();
        if let Some(rest) = line.strip_prefix("HTTP/") {
            if let Some(code) = rest.split_whitespace().nth(1).and_then(|c| c.parse().ok()) {
                request.status = code;
            }
            return;
        }
        let Some((name, value)) = line.split_once(':') else { return };
        let name = name.trim().to_owned();
        if replace {
            request.headers.retain(|(n, _)| !n.eq_ignore_ascii_case(&name));
        }
        if name.eq_ignore_ascii_case("location") && request.status < 300 {
            request.status = 302;
        }
        request.headers.push((name, value.trim().to_owned()));
        if let Some(code) = status {
            request.status = code;
        }
    });
}

pub fn remove_header(name: &str) {
    REQUEST.with(|r| r.borrow_mut().headers.retain(|(n, _)| !n.eq_ignore_ascii_case(name)));
}

pub fn headers() -> Vec<(String, String)> {
    REQUEST.with(|r| r.borrow().headers.clone())
}

pub fn status() -> u16 {
    REQUEST.with(|r| r.borrow().status)
}

pub fn set_status(code: u16) {
    REQUEST.with(|r| r.borrow_mut().status = code);
}

static CLI: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_cli(cli: bool) {
    CLI.store(cli, std::sync::atomic::Ordering::Relaxed);
}

pub fn is_cli() -> bool {
    CLI.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn name() -> &'static str {
    if is_cli() { "cli" } else { "fpm-fcgi" }
}

pub fn write(text: &str) {
    write_bytes(&crate::bytes::to_bytes(text));
}

static OUTPUT_HOOK: std::sync::RwLock<Option<fn(&[u8]) -> bool>> = std::sync::RwLock::new(None);

pub fn set_output_hook(hook: fn(&[u8]) -> bool) {
    *OUTPUT_HOOK.write().expect("hook") = Some(hook);
}

pub fn write_bytes(data: &[u8]) {
    if let Some(hook) = *OUTPUT_HOOK.read().expect("hook")
        && hook(data)
    {
        return;
    }
    if is_cli() {
        use std::io::Write as _;
        let mut stdout = std::io::stdout().lock();
        let _ = stdout.write_all(data);
        let _ = stdout.flush();
        return;
    }
    REQUEST.with(|r| r.borrow_mut().output.extend_from_slice(data));
}

pub fn take_output() -> String {
    crate::bytes::from_vec(take_output_bytes())
}

pub fn take_output_bytes() -> Vec<u8> {
    REQUEST.with(|r| std::mem::take(&mut r.borrow_mut().output))
}

static ROOT: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

pub fn set_root(root: &str) {
    *ROOT.write().expect("root") = root.trim_end_matches('/').to_owned();
}

pub fn root() -> String {
    let root = ROOT.read().expect("root").clone();
    if root.is_empty() {
        std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default()
    } else {
        root
    }
}

pub fn path(relative: &str) -> String {
    if relative.is_empty() {
        root()
    } else {
        format!("{}/{}", root(), relative.trim_start_matches('/'))
    }
}

thread_local! {
    static REQUIRED: RefCell<std::collections::BTreeSet<String>> = RefCell::new(std::collections::BTreeSet::new());
}

pub fn mark_required(path: &str) -> bool {
    REQUIRED.with(|r| r.borrow_mut().insert(path.to_owned()))
}

pub fn reset_required() {
    REQUIRED.with(|r| r.borrow_mut().clear());
}

pub fn required_files() -> Vec<String> {
    REQUIRED.with(|r| r.borrow().iter().cloned().collect())
}
