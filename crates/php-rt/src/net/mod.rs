pub mod conn;
pub mod decode;
pub mod tls;
pub mod url;
pub mod wire;

pub use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Url,
    Protocol,
    Resolve,
    ResolveProxy,
    Refused,
    ConnectTimeout,
    Timeout,
    Tls,
    Proxy,
    Io,
    Protocol0,
    Empty,
    Partial,
    Callback,
    Write,
    Redirects,
    Encoding,
}

#[derive(Debug, Clone)]
pub struct NetError {
    pub kind: Kind,
    pub code: i64,
    pub message: String,
    pub detail: String,
}

impl NetError {
    pub fn new(kind: Kind, code: i64, message: impl Into<String>) -> Self {
        Self { kind, code, message: message.into(), detail: String::new() }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }
}

pub type NetResult<T> = Result<T, NetError>;

pub fn io_reason(error: &std::io::Error) -> String {
    let text = match error.raw_os_error() {
        Some(32) => "Broken pipe",
        Some(101) => "Network is unreachable",
        Some(104) => "Connection reset by peer",
        Some(110) => "Connection timed out",
        Some(111) => "Connection refused",
        Some(113) => "No route to host",
        Some(code) => return crate::fs::sys::errno_text(code),
        None => return error.to_string(),
    };
    text.to_owned()
}
