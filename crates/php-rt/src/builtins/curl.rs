use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use base64::Engine;

use super::curl_consts::easy_message;
use crate::net::conn::{self, ConnectOptions, Conn, Proxy, ProxyKind};
use crate::net::decode::{self, Decoder};
use crate::net::tls::TlsSettings;
use crate::net::wire::{self, Body, BodyError, Head, HeadError};
use crate::net::{Kind, NetError, Url};
use crate::{Array, Error, Object, ObjectRef, Result, Value};

pub const URL: i64 = 10002;
const CUSTOMREQUEST: i64 = 10036;
const NOBODY: i64 = 44;
const HTTPGET: i64 = 80;
const POST: i64 = 47;
const POSTFIELDS: i64 = 10015;
const UPLOAD: i64 = 46;
const PUT: i64 = 54;
const INFILE: i64 = 10009;
const INFILESIZE: i64 = 14;
const READFUNCTION: i64 = 20012;
const HTTPHEADER: i64 = 10023;
const HEADERFUNCTION: i64 = 20079;
const WRITEFUNCTION: i64 = 20011;
const FILE: i64 = 10001;
const WRITEHEADER: i64 = 10029;
const RETURNTRANSFER: i64 = 19913;
const HEADER: i64 = 42;
const TIMEOUT: i64 = 13;
const TIMEOUT_MS: i64 = 155;
const CONNECTTIMEOUT: i64 = 78;
const CONNECTTIMEOUT_MS: i64 = 156;
const FOLLOWLOCATION: i64 = 52;
const MAXREDIRS: i64 = 68;
const SSL_VERIFYPEER: i64 = 64;
const SSL_VERIFYHOST: i64 = 81;
const CAINFO: i64 = 10065;
const CAPATH: i64 = 10097;
const SSLCERT: i64 = 10025;
const SSLKEY: i64 = 10087;
const PROXY: i64 = 10004;
const NOPROXY: i64 = 10177;
const PROXYUSERPWD: i64 = 10006;
const PROXYUSERNAME: i64 = 10175;
const PROXYPASSWORD: i64 = 10176;
const PROXYTYPE: i64 = 101;
const PROXYHEADER: i64 = 10228;
const HTTPPROXYTUNNEL: i64 = 61;
const ENCODING: i64 = 10102;
const HTTP_VERSION: i64 = 84;
const PROTOCOLS: i64 = 181;
const REDIR_PROTOCOLS: i64 = 182;
const USERPWD: i64 = 10005;
const USERNAME: i64 = 10173;
const PASSWORD: i64 = 10174;
const PROGRESSFUNCTION: i64 = 20056;
const XFERINFOFUNCTION: i64 = 20219;
const NOPROGRESS: i64 = 43;
const RESOLVE: i64 = 10203;
const IPRESOLVE: i64 = 113;
const PRIVATE: i64 = 10103;
const USERAGENT: i64 = 10018;
const REFERER: i64 = 10016;
const COOKIE: i64 = 10022;
const POSTREDIR: i64 = 161;
const AUTOREFERER: i64 = 58;
const PREREQFUNCTION: i64 = 20312;
const SHARE: i64 = 10100;
const UNRESTRICTED_AUTH: i64 = 105;
const FAILONERROR: i64 = 45;
const PORT: i64 = 3;
const EXPECT_100_TIMEOUT_MS: i64 = 227;
const HEADER_OUT: i64 = 2;
const READFUNC_ABORT: i64 = 0x1000_0000;
const DEFAULT_CAPATH: &str = "/etc/ssl/certs";
const DEFAULT_CAINFO: &str = "/etc/ssl/certs/ca-certificates.crt";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Req {
    Get,
    Post,
    Put,
}

#[derive(Clone)]
enum WriteTo {
    Stdout,
    Return,
    File(Value),
    User(Value),
}

#[derive(Clone)]
enum PostData {
    Bytes(Vec<u8>),
    Form(Vec<(String, Vec<u8>)>),
}

#[derive(Clone)]
pub(crate) struct Options {
    url: Option<String>,
    custom: Option<String>,
    req: Req,
    nobody: bool,
    postfields: Option<PostData>,
    infile: Value,
    infilesize: i64,
    read_fn: Value,
    headers: Vec<String>,
    header_fn: Value,
    header_file: Value,
    write: WriteTo,
    include_header: bool,
    timeout_ms: u64,
    connect_timeout_ms: u64,
    follow: bool,
    max_redirs: i64,
    verify_peer: bool,
    verify_host: i64,
    ca_file: Option<String>,
    ca_path: Option<String>,
    cert: Option<String>,
    key: Option<String>,
    proxy: Option<String>,
    noproxy: Option<String>,
    proxy_user: Option<String>,
    proxy_pass: Option<String>,
    proxy_type: i64,
    proxy_headers: Vec<String>,
    tunnel: bool,
    encoding: Option<String>,
    http_version: i64,
    protocols: i64,
    redir_protocols: i64,
    user: Option<String>,
    pass: Option<String>,
    progress_fn: Value,
    xferinfo_fn: Value,
    noprogress: bool,
    prereq_fn: Value,
    resolve: Vec<String>,
    ip_resolve: i64,
    useragent: Option<String>,
    referer: Option<String>,
    cookie: Option<String>,
    postredir: i64,
    autoreferer: bool,
    unrestricted_auth: bool,
    failonerror: bool,
    port: Option<u16>,
    header_out: bool,
    expect_timeout_ms: u64,
    share: Value,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            url: None,
            custom: None,
            req: Req::Get,
            nobody: false,
            postfields: None,
            infile: Value::Null,
            infilesize: -1,
            read_fn: Value::Null,
            headers: Vec::new(),
            header_fn: Value::Null,
            header_file: Value::Null,
            write: WriteTo::Stdout,
            include_header: false,
            timeout_ms: 0,
            connect_timeout_ms: 300_000,
            follow: false,
            max_redirs: 30,
            verify_peer: true,
            verify_host: 2,
            ca_file: None,
            ca_path: None,
            cert: None,
            key: None,
            proxy: None,
            noproxy: None,
            proxy_user: None,
            proxy_pass: None,
            proxy_type: 0,
            proxy_headers: Vec::new(),
            tunnel: false,
            encoding: None,
            http_version: 0,
            protocols: -1,
            redir_protocols: 3,
            user: None,
            pass: None,
            progress_fn: Value::Null,
            xferinfo_fn: Value::Null,
            noprogress: true,
            prereq_fn: Value::Null,
            resolve: Vec::new(),
            ip_resolve: 0,
            useragent: None,
            referer: None,
            cookie: None,
            postredir: 0,
            autoreferer: false,
            unrestricted_auth: false,
            failonerror: false,
            port: None,
            header_out: false,
            expect_timeout_ms: 1000,
            share: Value::Null,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Info {
    url: String,
    content_type: Option<String>,
    http_code: i64,
    header_size: i64,
    request_size: i64,
    redirect_count: i64,
    total_us: i64,
    namelookup_us: i64,
    connect_us: i64,
    appconnect_us: i64,
    pretransfer_us: i64,
    posttransfer_us: i64,
    starttransfer_us: i64,
    redirect_us: i64,
    size_upload: f64,
    size_download: f64,
    speed_download: f64,
    speed_upload: f64,
    download_length: f64,
    upload_length: f64,
    redirect_url: String,
    primary_ip: String,
    primary_port: i64,
    local_ip: String,
    local_port: i64,
    http_version: i64,
    protocol: i64,
    scheme: String,
    method: String,
    request_header: Option<String>,
    num_connects: i64,
    referer: Option<String>,
}

impl Default for Info {
    fn default() -> Self {
        Self {
            url: String::new(),
            content_type: None,
            http_code: 0,
            header_size: 0,
            request_size: 0,
            redirect_count: 0,
            total_us: 0,
            namelookup_us: 0,
            connect_us: 0,
            appconnect_us: 0,
            pretransfer_us: 0,
            posttransfer_us: 0,
            starttransfer_us: 0,
            redirect_us: 0,
            size_upload: 0.0,
            size_download: 0.0,
            speed_download: 0.0,
            speed_upload: 0.0,
            download_length: -1.0,
            upload_length: -1.0,
            redirect_url: String::new(),
            primary_ip: String::new(),
            primary_port: -1,
            local_ip: String::new(),
            local_port: -1,
            http_version: 0,
            protocol: 0,
            scheme: String::new(),
            method: "GET".into(),
            request_header: None,
            num_connects: 0,
            referer: None,
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct Easy {
    opts: Options,
    info: Info,
    errno: i64,
    error: String,
    private: Value,
    content: Option<Vec<u8>>,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub struct CurlHandle {
    id: u64,
    pub(crate) state: Mutex<Easy>,
}

impl CurlHandle {
    fn new(easy: Easy) -> Value {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        Value::Object(ObjectRef::new(CurlHandle { id, state: Mutex::new(easy) }))
    }

    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, Easy> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub(crate) fn content(&self) -> Option<Vec<u8>> {
        self.lock().content.clone()
    }

    pub(crate) fn errno(&self) -> i64 {
        self.lock().errno
    }
}

impl Object for CurlHandle {
    fn class(&self) -> &str {
        "CurlHandle"
    }

    fn clone_object(&self) -> Option<Value> {
        Some(CurlHandle::new(self.lock().clone()))
    }

    fn int_value(&self) -> Option<i64> {
        Some(self.id as i64)
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

pub(crate) fn cell_of(value: &Value) -> Option<&CurlHandle> {
    match value {
        Value::Object(o) => o.0.as_any().and_then(|a| a.downcast_ref::<CurlHandle>()),
        _ => None,
    }
}

pub(crate) fn handle_of<'a>(func: &str, args: &'a [Value], at: usize) -> Result<&'a CurlHandle> {
    let value = args.get(at);
    if let Some(h) = value.and_then(cell_of) {
        return Ok(h);
    }
    Err(Error::type_error(format!(
        "{func}(): Argument #{} ($handle) must be of type CurlHandle, {} given",
        at + 1,
        given(value)
    )))
}

fn opt_string(value: &Value) -> Option<String> {
    if value.is_null() { None } else { Some(value.to_php_string()) }
}

fn string_list(func: &str, name: &str, value: &Value) -> Result<Vec<String>> {
    match value {
        Value::Array(items) => Ok(items.values().map(Value::to_php_string).collect()),
        Value::Null => Ok(Vec::new()),
        _ => Err(Error::type_error(format!("{func}(): The {name} option must have an array value"))),
    }
}

fn callback(value: &Value) -> Value {
    if value.is_null() { Value::Null } else { value.clone() }
}

fn millis(value: &Value, scale: u64) -> u64 {
    let n = value.to_int();
    if n <= 0 { 0 } else { (n as u64).saturating_mul(scale) }
}

fn post_data(value: &Value) -> PostData {
    match value {
        Value::Array(items) => PostData::Form(
            items.iter().map(|(k, v)| (Value::from(k.clone()).to_php_string(), crate::bytes::into_bytes(v.to_php_string()))).collect(),
        ),
        other => PostData::Bytes(crate::bytes::into_bytes(other.to_php_string())),
    }
}

impl Easy {
    fn set(&mut self, func: &str, option: i64, value: &Value) -> Result<bool> {
        let o = &mut self.opts;
        match option {
            URL => o.url = opt_string(value),
            CUSTOMREQUEST => o.custom = opt_string(value).filter(|s| !s.is_empty()),
            NOBODY => {
                o.nobody = value.truthy();
                if !o.nobody && o.req == Req::Get {
                    o.req = Req::Get;
                }
            }
            HTTPGET => {
                if value.truthy() {
                    o.req = Req::Get;
                    o.nobody = false;
                }
            }
            POST => {
                o.req = if value.truthy() { Req::Post } else { Req::Get };
                o.nobody = false;
            }
            POSTFIELDS => {
                o.postfields = if value.is_null() { None } else { Some(post_data(value)) };
                o.req = Req::Post;
                o.nobody = false;
            }
            UPLOAD | PUT => {
                if value.truthy() {
                    o.req = Req::Put;
                    o.nobody = false;
                } else if o.req == Req::Put {
                    o.req = Req::Get;
                }
            }
            INFILE => o.infile = callback(value),
            INFILESIZE => o.infilesize = value.to_int(),
            READFUNCTION => o.read_fn = callback(value),
            HTTPHEADER => o.headers = string_list(func, "CURLOPT_HTTPHEADER", value)?,
            PROXYHEADER => o.proxy_headers = string_list(func, "CURLOPT_PROXYHEADER", value)?,
            RESOLVE => o.resolve = string_list(func, "CURLOPT_RESOLVE", value)?,
            HEADERFUNCTION => o.header_fn = callback(value),
            WRITEHEADER => o.header_file = callback(value),
            WRITEFUNCTION => o.write = if value.is_null() { WriteTo::Stdout } else { WriteTo::User(value.clone()) },
            FILE => o.write = if value.is_null() { WriteTo::Stdout } else { WriteTo::File(value.clone()) },
            RETURNTRANSFER => o.write = if value.truthy() { WriteTo::Return } else { WriteTo::Stdout },
            HEADER => o.include_header = value.truthy(),
            TIMEOUT => o.timeout_ms = millis(value, 1000),
            TIMEOUT_MS => o.timeout_ms = millis(value, 1),
            CONNECTTIMEOUT => o.connect_timeout_ms = if value.to_int() <= 0 { 300_000 } else { millis(value, 1000) },
            CONNECTTIMEOUT_MS => o.connect_timeout_ms = if value.to_int() <= 0 { 300_000 } else { millis(value, 1) },
            FOLLOWLOCATION => o.follow = value.truthy(),
            MAXREDIRS => o.max_redirs = value.to_int(),
            SSL_VERIFYPEER => o.verify_peer = value.truthy(),
            SSL_VERIFYHOST => o.verify_host = value.to_int(),
            CAINFO => o.ca_file = opt_string(value).filter(|s| !s.is_empty()),
            CAPATH => o.ca_path = opt_string(value).filter(|s| !s.is_empty()),
            SSLCERT => o.cert = opt_string(value).filter(|s| !s.is_empty()),
            SSLKEY => o.key = opt_string(value).filter(|s| !s.is_empty()),
            PROXY => o.proxy = opt_string(value),
            NOPROXY => o.noproxy = opt_string(value),
            PROXYUSERPWD => match opt_string(value) {
                Some(text) => {
                    let (u, p) = text.split_once(':').unwrap_or((&text, ""));
                    o.proxy_user = Some(u.to_owned());
                    o.proxy_pass = Some(p.to_owned());
                }
                None => {
                    o.proxy_user = None;
                    o.proxy_pass = None;
                }
            },
            PROXYUSERNAME => o.proxy_user = opt_string(value),
            PROXYPASSWORD => o.proxy_pass = opt_string(value),
            PROXYTYPE => o.proxy_type = value.to_int(),
            HTTPPROXYTUNNEL => o.tunnel = value.truthy(),
            ENCODING => o.encoding = opt_string(value),
            HTTP_VERSION => o.http_version = value.to_int(),
            PROTOCOLS => o.protocols = value.to_int(),
            REDIR_PROTOCOLS => o.redir_protocols = value.to_int(),
            USERPWD => match opt_string(value) {
                Some(text) => {
                    let (u, p) = text.split_once(':').unwrap_or((&text, ""));
                    o.user = Some(u.to_owned());
                    o.pass = Some(p.to_owned());
                }
                None => {
                    o.user = None;
                    o.pass = None;
                }
            },
            USERNAME => o.user = opt_string(value),
            PASSWORD => o.pass = opt_string(value),
            PROGRESSFUNCTION => o.progress_fn = callback(value),
            XFERINFOFUNCTION => o.xferinfo_fn = callback(value),
            NOPROGRESS => o.noprogress = value.truthy(),
            PREREQFUNCTION => o.prereq_fn = callback(value),
            IPRESOLVE => o.ip_resolve = value.to_int(),
            PRIVATE => self.private = value.clone(),
            USERAGENT => o.useragent = opt_string(value),
            REFERER => o.referer = opt_string(value),
            COOKIE => o.cookie = opt_string(value).filter(|s| !s.is_empty()),
            POSTREDIR => o.postredir = value.to_int(),
            AUTOREFERER => o.autoreferer = value.truthy(),
            UNRESTRICTED_AUTH => o.unrestricted_auth = value.truthy(),
            FAILONERROR => o.failonerror = value.truthy(),
            PORT => o.port = u16::try_from(value.to_int()).ok().filter(|p| *p != 0),
            EXPECT_100_TIMEOUT_MS => o.expect_timeout_ms = value.to_int().max(0) as u64,
            HEADER_OUT => o.header_out = value.truthy(),
            SHARE => o.share = value.clone(),
            _ => {}
        }
        Ok(true)
    }
}

enum Stop {
    Curl(i64, String),
    Php(Error),
}

impl From<NetError> for Stop {
    fn from(e: NetError) -> Self {
        Stop::Curl(e.code, e.message)
    }
}

impl From<Error> for Stop {
    fn from(e: Error) -> Self {
        Stop::Php(e)
    }
}

type Flow<T> = std::result::Result<T, Stop>;

enum Upload {
    None,
    Fixed(Vec<u8>),
    Stream(Option<u64>),
}

fn boundary() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut bytes = [0u8; 22];
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let mut state = seed as u64 ^ NEXT_ID.fetch_add(1, Ordering::Relaxed).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for b in &mut bytes {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        *b = ALPHABET[(state % ALPHABET.len() as u64) as usize];
    }
    format!("------------------------{}", String::from_utf8_lossy(&bytes))
}

fn multipart(fields: &[(String, Vec<u8>)], boundary: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, value) in fields {
        out.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes());
        out.extend_from_slice(value);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    out
}

struct Custom {
    name: String,
    line: Option<String>,
}

fn parse_custom(headers: &[String]) -> Vec<Custom> {
    let mut out = Vec::new();
    for raw in headers {
        let raw = raw.trim_end_matches(['\r', '\n']);
        if let Some(c) = raw.find(':') {
            let name = raw[..c].trim().to_owned();
            if name.is_empty() {
                continue;
            }
            let line = (!raw[c + 1..].trim().is_empty()).then(|| raw.to_owned());
            out.push(Custom { name, line });
        } else if let Some(name) = raw.trim_end().strip_suffix(';') {
            let name = name.trim().to_owned();
            if !name.is_empty() {
                out.push(Custom { line: Some(format!("{name}:")), name });
            }
        }
    }
    out
}

fn has(customs: &[Custom], name: &str) -> bool {
    customs.iter().any(|c| c.name.eq_ignore_ascii_case(name))
}

fn us(d: Duration) -> i64 {
    d.as_micros() as i64
}

struct Run<'a> {
    handle: &'a Value,
    cell: &'a CurlHandle,
    opts: Options,
    info: Info,
    out: Vec<u8>,
    start: Instant,
    deadline: Option<Instant>,
    received: u64,
    expected: Option<u64>,
    uploaded: u64,
    upload_total: u64,
    segment: Duration,
}

fn timeout_message(run: &Run<'_>) -> String {
    let ms = run.start.elapsed().as_millis();
    match run.expected {
        Some(total) => format!("Operation timed out after {ms} milliseconds with {} out of {total} bytes received", run.received),
        None => format!("Operation timed out after {ms} milliseconds with {} bytes received", run.received),
    }
}

impl Run<'_> {
    fn io_stop(&self, error: std::io::Error, sending: bool) -> Stop {
        if conn::timed_out(&error) {
            return Stop::Curl(28, timeout_message(self));
        }
        let reason = crate::net::io_reason(&error);
        if sending { Stop::Curl(55, format!("Send failure: {reason}")) } else { Stop::Curl(56, format!("Recv failure: {reason}")) }
    }

    fn publish(&self) {
        self.cell.lock().info = self.info.clone();
    }

    async fn call(&self, callable: &Value, mut args: Vec<Value>) -> Flow<Value> {
        args.insert(0, self.handle.clone());
        Ok(crate::invoke(callable, args).await?)
    }

    async fn progress(&self) -> Flow<()> {
        if self.opts.noprogress {
            return Ok(());
        }
        let callable = if !self.opts.xferinfo_fn.is_null() { &self.opts.xferinfo_fn } else { &self.opts.progress_fn };
        if callable.is_null() {
            return Ok(());
        }
        let args = vec![
            Value::Int(self.expected.unwrap_or(0) as i64),
            Value::Int(self.received as i64),
            Value::Int(self.upload_total as i64),
            Value::Int(self.uploaded as i64),
        ];
        if self.call(callable, args).await?.to_int() != 0 {
            return Err(Stop::Curl(42, "Callback aborted".into()));
        }
        Ok(())
    }

    async fn emit_body(&mut self, data: Vec<u8>) -> Flow<()> {
        if data.is_empty() {
            return Ok(());
        }
        match self.opts.write.clone() {
            WriteTo::Return => self.out.extend_from_slice(&data),
            WriteTo::Stdout => crate::sapi::write_bytes(&data),
            WriteTo::File(target) => {
                let written = crate::fs::stream::with(&target, |s| s.write(&data)).and_then(|r| r.ok()).unwrap_or(0);
                if written != data.len() {
                    return Err(Stop::Curl(23, format!("Failure writing output to destination, passed {} returned {written}", data.len())));
                }
            }
            WriteTo::User(callable) => {
                let len = data.len();
                let returned = self.call(&callable, vec![Value::Str(crate::bytes::from_vec(data))]).await?.to_int();
                if returned != len as i64 {
                    return Err(Stop::Curl(23, format!("Failure writing output to destination, passed {len} returned {returned}")));
                }
            }
        }
        Ok(())
    }

    async fn emit_header(&mut self, line: &[u8]) -> Flow<()> {
        self.info.header_size += line.len() as i64;
        if !self.opts.header_fn.is_null() {
            let callable = self.opts.header_fn.clone();
            let returned = self.call(&callable, vec![Value::Str(crate::bytes::from_bytes(line))]).await?.to_int();
            if returned != line.len() as i64 {
                return Err(Stop::Curl(23, format!("Failure writing output to destination, passed {} returned {returned}", line.len())));
            }
        } else if !self.opts.header_file.is_null() {
            let target = self.opts.header_file.clone();
            crate::fs::stream::with(&target, |s| s.write(line));
        }
        if self.opts.include_header {
            self.emit_body(line.to_vec()).await?;
        }
        Ok(())
    }

    async fn read_chunk(&mut self, max: usize) -> Flow<Vec<u8>> {
        if !self.opts.read_fn.is_null() {
            let callable = self.opts.read_fn.clone();
            let result = self.call(&callable, vec![self.opts.infile.clone(), Value::Int(max as i64)]).await?;
            if let Value::Int(n) = result
                && n == READFUNC_ABORT
            {
                return Err(Stop::Curl(42, "operation aborted by callback".into()));
            }
            return Ok(crate::bytes::into_bytes(result.to_php_string()));
        }
        if !self.opts.infile.is_null() {
            let infile = self.opts.infile.clone();
            return Ok(crate::fs::stream::with(&infile, |s| s.read(max)).and_then(|r| r.ok()).unwrap_or_default());
        }
        Ok(Vec::new())
    }

    fn proxy_for(&self, url: &Url) -> Option<Proxy> {
        let noproxy = self.opts.noproxy.as_deref().map(|list| conn::no_proxy_matches(list, &url.host)).unwrap_or(false);
        let mut proxy = match &self.opts.proxy {
            Some(spec) if spec.is_empty() => return None,
            Some(_) if noproxy => return None,
            Some(spec) => {
                let mut p = Proxy::parse(spec)?;
                if !spec.contains("://") {
                    p.kind = match self.opts.proxy_type {
                        4 => ProxyKind::Socks4,
                        5 => ProxyKind::Socks5,
                        6 => ProxyKind::Socks4a,
                        7 => ProxyKind::Socks5h,
                        _ => ProxyKind::Http,
                    };
                }
                p
            }
            None if noproxy => return None,
            None => conn::env_proxy(url)?,
        };
        if let Some(user) = &self.opts.proxy_user {
            proxy.auth = Some((user.clone(), self.opts.proxy_pass.clone().unwrap_or_default()));
        }
        Some(proxy)
    }

    fn connect_options(&self, url: &Url) -> ConnectOptions {
        ConnectOptions {
            connect_timeout: Some(Duration::from_millis(self.opts.connect_timeout_ms)),
            deadline: self.deadline,
            resolve: self.opts.resolve.clone(),
            ip_resolve: self.opts.ip_resolve,
            proxy: self.proxy_for(url),
            tunnel: self.opts.tunnel,
            proxy_headers: self.opts.proxy_headers.clone(),
            tls: TlsSettings {
                verify_peer: self.opts.verify_peer,
                verify_host: self.opts.verify_host != 0,
                ca_file: self.opts.ca_file.clone(),
                ca_path: self.opts.ca_path.clone(),
                cert: self.opts.cert.clone(),
                key: self.opts.key.clone(),
            },
        }
    }

    fn credentials(&self, url: &Url) -> Option<String> {
        if let Some(user) = &self.opts.user {
            return Some(format!("{user}:{}", self.opts.pass.clone().unwrap_or_default()));
        }
        url.userinfo.as_ref().map(|u| {
            let (user, pass) = u.split_once(':').unwrap_or((u, ""));
            format!("{}:{}", percent_decode(user), percent_decode(pass))
        })
    }

    fn request_head(&self, url: &Url, method: &str, upload: &Upload, conn: &Conn, auth: bool, form_type: Option<&str>) -> (String, bool) {
        let customs = parse_custom(&self.opts.headers);
        let version = if self.opts.http_version == 1 { "1.0" } else { "1.1" };
        let target = if conn.absolute_form { url.href() } else { url.target.clone() };
        let mut head = format!("{method} {target} HTTP/{version}\r\n");
        let add = |name: &str, value: &str, head: &mut String| {
            if !has(&customs, name) {
                head.push_str(&format!("{name}: {value}\r\n"));
            }
        };
        match customs.iter().find(|c| c.name.eq_ignore_ascii_case("host")) {
            Some(Custom { line: Some(line), .. }) => {
                head.push_str(line);
                head.push_str("\r\n");
            }
            Some(_) => {}
            None => head.push_str(&format!("Host: {}\r\n", url.host_header())),
        }
        if let Some(proxy_auth) = &conn.proxy_auth {
            add("Proxy-Authorization", &format!("Basic {proxy_auth}"), &mut head);
        }
        if auth && let Some(creds) = self.credentials(url) {
            add("Authorization", &format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(crate::bytes::to_bytes(&creds))), &mut head);
        }
        if let Some(agent) = &self.opts.useragent {
            add("User-Agent", agent, &mut head);
        }
        add("Accept", "*/*", &mut head);
        if let Some(encoding) = &self.opts.encoding {
            let value = if encoding.is_empty() { decode::SUPPORTED } else { encoding.as_str() };
            add("Accept-Encoding", value, &mut head);
        }
        if let Some(referer) = &self.info.referer {
            add("Referer", referer, &mut head);
        }
        if conn.absolute_form {
            add("Proxy-Connection", "Keep-Alive", &mut head);
        }
        let custom_chunked = customs.iter().any(|c| {
            c.name.eq_ignore_ascii_case("transfer-encoding") && c.line.as_ref().is_some_and(|l| l.to_ascii_lowercase().contains("chunked"))
        });
        let chunked = (matches!(upload, Upload::Stream(None)) && version == "1.1") || (matches!(upload, Upload::Stream(_)) && custom_chunked);
        if chunked {
            add("Transfer-Encoding", "chunked", &mut head);
        }
        if let Some(cookie) = &self.opts.cookie {
            add("Cookie", cookie, &mut head);
        }
        for custom in customs.iter().filter(|c| !c.name.eq_ignore_ascii_case("host")) {
            if let Some(line) = &custom.line {
                head.push_str(line);
                head.push_str("\r\n");
            }
        }
        let length = match upload {
            Upload::Fixed(data) => Some(data.len() as u64),
            Upload::Stream(Some(n)) => Some(*n),
            _ => None,
        };
        if let Some(n) = length
            && !chunked
        {
            add("Content-Length", &n.to_string(), &mut head);
        }
        if let Some(kind) = form_type {
            add("Content-Type", kind, &mut head);
        }
        let expect = version == "1.1"
            && !has(&customs, "Expect")
            && (chunked || length.is_some_and(|n| n > 1024 * 1024))
            && !matches!(upload, Upload::None);
        if expect {
            head.push_str("Expect: 100-continue\r\n");
        }
        head.push_str("\r\n");
        (head, expect)
    }

    async fn send_stream(&mut self, conn: &mut Conn, size: Option<u64>, chunked: bool) -> Flow<()> {
        let mut sent_payload = 0u64;
        loop {
            let want = match size {
                Some(total) if !chunked => {
                    if sent_payload >= total {
                        break;
                    }
                    (total - sent_payload).min(65536) as usize
                }
                _ => 65536,
            };
            let data = self.read_chunk(want).await?;
            if data.is_empty() {
                break;
            }
            sent_payload += data.len() as u64;
            let frame = if chunked {
                let mut f = format!("{:x}\r\n", data.len()).into_bytes();
                f.extend_from_slice(&data);
                f.extend_from_slice(b"\r\n");
                f
            } else {
                data
            };
            conn.write_all(&frame).map_err(|e| self.io_stop(e, true))?;
            self.uploaded += frame.len() as u64;
        }
        if chunked {
            conn.write_all(b"0\r\n\r\n").map_err(|e| self.io_stop(e, true))?;
            self.uploaded += 5;
        }
        Ok(())
    }

    async fn read_final_head(&mut self, conn: &mut Conn, first_byte: &mut bool, segment_base: i64) -> Flow<Head> {
        loop {
            let head = match wire::read_head(conn) {
                Ok(h) => h,
                Err(HeadError::Empty) => return Err(Stop::Curl(52, "Empty reply from server".into())),
                Err(HeadError::Weird) => return Err(Stop::Curl(1, "Received HTTP/0.9 when not allowed".into())),
                Err(HeadError::Io(e)) => return Err(self.io_stop(e, false)),
            };
            if !*first_byte {
                *first_byte = true;
                self.info.starttransfer_us = segment_base + us(self.start.elapsed().saturating_sub(self.segment));
            }
            self.info.http_code = i64::from(head.status);
            for line in &head.lines {
                self.emit_header(line).await?;
            }
            if (100..200).contains(&head.status) && head.status != 101 {
                continue;
            }
            return Ok(head);
        }
    }

    async fn perform(&mut self) -> Flow<()> {
        self.progress().await?;
        let raw = self.opts.url.clone().unwrap_or_default();
        let mut url = Url::parse(&raw)?;
        if let Some(port) = self.opts.port
            && !url.explicit_port
        {
            url.port = port;
            url.explicit_port = true;
        }
        let bit = if url.is_tls() { 2 } else { 1 };
        if self.opts.protocols & bit == 0 {
            return Err(Stop::Curl(1, format!("Protocol \"{}\" disabled", url.scheme)));
        }
        let mut method_req = if self.opts.nobody { None } else { Some(self.opts.req) };
        let mut redirects = 0i64;
        let first_host = url.host.clone();
        if let Some(r) = &self.opts.referer {
            self.info.referer = Some(r.clone());
        }
        loop {
            let segment_start = self.start.elapsed();
            self.segment = segment_start;
            let base = self.info.redirect_us;
            let custom = self.opts.custom.clone();
            let method = custom.clone().unwrap_or_else(|| {
                match method_req {
                    None => "HEAD",
                    Some(Req::Get) => "GET",
                    Some(Req::Post) => "POST",
                    Some(Req::Put) => "PUT",
                }
                .to_owned()
            });
            let mut form_type = None;
            let upload = match method_req {
                Some(Req::Post) => match &self.opts.postfields {
                    Some(PostData::Bytes(b)) => {
                        form_type = Some("application/x-www-form-urlencoded".to_owned());
                        Upload::Fixed(b.clone())
                    }
                    Some(PostData::Form(fields)) => {
                        let b = boundary();
                        form_type = Some(format!("multipart/form-data; boundary={b}"));
                        Upload::Fixed(multipart(fields, &b))
                    }
                    None if !self.opts.read_fn.is_null() || !self.opts.infile.is_null() => {
                        Upload::Stream((self.opts.infilesize >= 0).then_some(self.opts.infilesize as u64))
                    }
                    None => {
                        form_type = Some("application/x-www-form-urlencoded".to_owned());
                        Upload::Fixed(Vec::new())
                    }
                },
                Some(Req::Put) => Upload::Stream((self.opts.infilesize >= 0).then_some(self.opts.infilesize as u64)),
                _ => Upload::None,
            };
            self.upload_total = match &upload {
                Upload::Fixed(b) => b.len() as u64,
                Upload::Stream(Some(n)) => *n,
                _ => 0,
            };
            self.info.upload_length = match &upload {
                Upload::Stream(None) => -1.0,
                _ => self.upload_total as f64,
            };
            self.info.url = url.href();
            self.info.scheme = url.scheme.clone();
            self.info.protocol = if url.is_tls() { 2 } else { 1 };
            self.info.method = method.clone();
            let options = self.connect_options(&url);
            let (mut conn, timing) = conn::open(&url, &options, self.start)?;
            self.info.num_connects += 1;
            let offset = |d: Duration| us(d.saturating_sub(segment_start)) + base;
            self.info.namelookup_us = offset(timing.namelookup);
            self.info.connect_us = offset(timing.connect);
            self.info.appconnect_us = if url.is_tls() { offset(timing.appconnect) } else { 0 };
            self.info.primary_ip = conn.primary.ip().to_string();
            self.info.primary_port = i64::from(conn.primary.port());
            self.info.local_ip = conn.local.ip().to_string();
            self.info.local_port = i64::from(conn.local.port());
            if !self.opts.prereq_fn.is_null() {
                let callable = self.opts.prereq_fn.clone();
                let args = vec![
                    Value::from(self.info.primary_ip.as_str()),
                    Value::from(self.info.local_ip.as_str()),
                    Value::Int(self.info.primary_port),
                    Value::Int(self.info.local_port),
                ];
                if self.call(&callable, args).await?.to_int() != 0 {
                    return Err(Stop::Curl(42, "operation aborted by pre-request callback".into()));
                }
            }
            self.info.pretransfer_us = offset(self.start.elapsed());
            let same_host = url.host.eq_ignore_ascii_case(&first_host);
            let send_auth = same_host || self.opts.unrestricted_auth;
            let (head_text, expect) = self.request_head(&url, &method, &upload, &conn, send_auth, form_type.as_deref());
            if self.opts.header_out {
                self.info.request_header = Some(head_text.clone());
            }
            conn.write_all(head_text.as_bytes()).map_err(|e| self.io_stop(e, true))?;
            self.info.request_size += head_text.len() as i64;
            self.uploaded = 0;
            let mut first_byte = false;
            let mut early: Option<Head> = None;
            if !matches!(upload, Upload::None) {
                let mut proceed = true;
                if expect && self.opts.expect_timeout_ms > 0 {
                    match conn.fill_within(Some(Duration::from_millis(self.opts.expect_timeout_ms))) {
                        Ok(0) => {}
                        Ok(_) => {
                            let head = self.read_final_head_interim(&mut conn, &mut first_byte, base).await?;
                            if let Some(h) = head {
                                early = Some(h);
                                proceed = false;
                            }
                        }
                        Err(e) if conn::timed_out(&e) && self.deadline.is_none_or(|d| Instant::now() < d) => {}
                        Err(e) => return Err(self.io_stop(e, true)),
                    }
                }
                if proceed {
                    match &upload {
                        Upload::Fixed(data) => {
                            conn.write_all(data).map_err(|e| self.io_stop(e, true))?;
                            self.uploaded = data.len() as u64;
                        }
                        Upload::Stream(size) => {
                            let chunked = head_text.contains("Transfer-Encoding: chunked\r\n");
                            self.send_stream(&mut conn, *size, chunked).await?;
                        }
                        Upload::None => {}
                    }
                }
                self.info.request_size += self.uploaded as i64;
                self.info.size_upload = self.uploaded as f64;
            }
            self.info.posttransfer_us = offset(self.start.elapsed());
            let head = match early {
                Some(h) => h,
                None => self.read_final_head(&mut conn, &mut first_byte, base).await?,
            };
            self.info.http_version = if head.major == 1 && head.minor == 0 { 1 } else { 2 };
            self.info.content_type = head.get("content-type").map(str::to_owned);
            self.info.download_length = head.content_length().map_or(-1.0, |n| n as f64);
            self.info.size_download = 0.0;
            self.received = 0;
            let location = head.get("location").filter(|l| !l.is_empty()).map(|l| url.join(l));
            let follow = self.opts.follow && matches!(head.status, 301 | 302 | 303 | 307 | 308) && location.is_some();
            self.info.redirect_url = if !follow && (300..400).contains(&head.status) { location.clone().unwrap_or_default() } else { String::new() };
            self.publish();
            if follow {
                let next = location.unwrap_or_default();
                if self.opts.max_redirs >= 0 && redirects >= self.opts.max_redirs {
                    self.info.redirect_url = next;
                    return Err(Stop::Curl(47, format!("Maximum ({}) redirects followed", self.opts.max_redirs)));
                }
                redirects += 1;
                self.info.redirect_count = redirects;
                let next_url = Url::parse(&next).map_err(|e| {
                    if e.kind == Kind::Protocol {
                        Stop::Curl(1, format!("Protocol \"{}\" not supported", next.split("://").next().unwrap_or("")))
                    } else {
                        Stop::from(e)
                    }
                })?;
                let bit = if next_url.is_tls() { 2 } else { 1 };
                if self.opts.redir_protocols & bit == 0 {
                    return Err(Stop::Curl(1, format!("Protocol \"{}\" not supported or disabled in libcurl", next_url.scheme)));
                }
                let keep_post = match head.status {
                    301 => self.opts.postredir & 1 != 0,
                    302 => self.opts.postredir & 2 != 0,
                    303 => self.opts.postredir & 4 != 0,
                    _ => true,
                };
                if method_req == Some(Req::Post) && !keep_post {
                    method_req = Some(Req::Get);
                }
                if head.status == 303 && method_req.is_some() {
                    method_req = Some(Req::Get);
                }
                if self.opts.autoreferer {
                    self.info.referer = Some(url.href());
                }
                self.info.redirect_us = us(self.start.elapsed());
                url = next_url;
                continue;
            }
            if self.opts.failonerror && head.status >= 400 {
                return Err(Stop::Curl(22, format!("The requested URL returned error: {}", head.status)));
            }
            self.download(&mut conn, &head, &method).await?;
            self.info.http_code = i64::from(head.status);
            return Ok(());
        }
    }

    async fn read_final_head_interim(&mut self, conn: &mut Conn, first_byte: &mut bool, base: i64) -> Flow<Option<Head>> {
        let head = match wire::read_head(conn) {
            Ok(h) => h,
            Err(HeadError::Empty) => return Err(Stop::Curl(52, "Empty reply from server".into())),
            Err(HeadError::Weird) => return Err(Stop::Curl(1, "Received HTTP/0.9 when not allowed".into())),
            Err(HeadError::Io(e)) => return Err(self.io_stop(e, false)),
        };
        if !*first_byte {
            *first_byte = true;
            self.info.starttransfer_us = base + us(self.start.elapsed().saturating_sub(self.segment));
        }
        self.info.http_code = i64::from(head.status);
        for line in &head.lines {
            self.emit_header(line).await?;
        }
        if head.status == 100 {
            return Ok(None);
        }
        if (101..200).contains(&head.status) {
            return Ok(Some(self.read_final_head(conn, first_byte, base).await?));
        }
        Ok(Some(head))
    }

    async fn download(&mut self, conn: &mut Conn, head: &Head, method: &str) -> Flow<()> {
        let mut body = Body::new(wire::framing(head, method));
        self.expected = body.expected();
        let mut decoder = if self.opts.encoding.is_some() { Decoder::for_header(head.get("content-encoding")) } else { Decoder::for_header(None) };
        loop {
            let chunk = match body.next(conn) {
                Ok(Some(c)) => c,
                Ok(None) => break,
                Err(BodyError::Short(left)) => {
                    return Err(Stop::Curl(18, format!("end of response with {left} bytes missing")));
                }
                Err(BodyError::BadChunk) => {
                    return Err(Stop::Curl(18, "transfer closed with outstanding read data remaining".into()));
                }
                Err(BodyError::Io(e)) => return Err(self.io_stop(e, false)),
            };
            self.received += chunk.len() as u64;
            self.info.size_download = self.received as f64;
            let data = if decoder.is_identity() {
                chunk
            } else {
                decoder
                    .push(&chunk)
                    .map_err(|e| Stop::Curl(61, format!("Error while processing content unencoding: {e}")))?
            };
            self.emit_body(data).await?;
            self.progress().await?;
        }
        let rest = decoder.finish().map_err(|e| Stop::Curl(61, format!("Error while processing content unencoding: {e}")))?;
        self.emit_body(rest).await?;
        for line in std::mem::take(&mut body.trailers) {
            self.emit_header(&line).await?;
            self.info.header_size -= line.len() as i64;
        }
        Ok(())
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(v) = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    crate::bytes::from_vec(out)
}

pub(crate) async fn execute(handle: &Value) -> Result<Value> {
    let Some(cell) = cell_of(handle) else {
        return Ok(Value::Bool(false));
    };
    let (opts, referer) = {
        let mut easy = cell.lock();
        easy.info = Info::default();
        easy.errno = 0;
        easy.error.clear();
        easy.content = None;
        (easy.opts.clone(), easy.opts.referer.clone())
    };
    let start = Instant::now();
    let deadline = if opts.timeout_ms > 0 { start.checked_add(Duration::from_millis(opts.timeout_ms)) } else { None };
    let mut run = Run {
        handle,
        cell,
        opts,
        info: Info { referer, ..Info::default() },
        out: Vec::new(),
        start,
        deadline,
        received: 0,
        expected: None,
        uploaded: 0,
        upload_total: 0,
        segment: Duration::ZERO,
    };
    let result = run.perform().await;
    run.info.total_us = us(start.elapsed()).max(run.info.starttransfer_us);
    let seconds = run.info.total_us as f64 / 1_000_000.0;
    let speed = |bytes: f64| if seconds > 0.0 { (bytes / seconds).floor() } else { 0.0 };
    let mut info = run.info.clone();
    info.redirect_us = if info.redirect_count > 0 { info.redirect_us } else { 0 };
    let return_mode = matches!(run.opts.write, WriteTo::Return);
    let (code, message, failure) = match result {
        Ok(()) => (0, String::new(), None),
        Err(Stop::Curl(code, message)) => (code, message, None),
        Err(Stop::Php(error)) => (23, "Failed writing received data to disk/application".to_owned(), Some(error)),
    };
    info.speed_download = speed(info.size_download);
    info.speed_upload = speed(info.size_upload);
    {
        let mut easy = cell.lock();
        easy.info = info;
        easy.errno = code;
        easy.error = message;
        easy.content = if return_mode && code == 0 { Some(std::mem::take(&mut run.out)) } else { None };
    }
    if let Some(error) = failure {
        return Err(error);
    }
    if code != 0 {
        return Ok(Value::Bool(false));
    }
    if return_mode {
        let content = cell.content().unwrap_or_default();
        return Ok(Value::Str(crate::bytes::from_vec(content)));
    }
    Ok(Value::Bool(true))
}

fn secs(us: i64) -> Value {
    Value::Float(us as f64 / 1_000_000.0)
}

fn info_array(cell: &CurlHandle) -> Value {
    let easy = cell.lock();
    let i = &easy.info;
    let (speed_download, speed_upload) = (i.speed_download, i.speed_upload);
    let mut a = Array::new();
    let mut put = |k: &str, v: Value| {
        a.insert(Value::from(k), v);
    };
    put("url", Value::from(i.url.as_str()));
    put("content_type", i.content_type.as_deref().map_or(Value::Null, Value::from));
    put("http_code", Value::Int(i.http_code));
    put("header_size", Value::Int(i.header_size));
    put("request_size", Value::Int(i.request_size));
    put("filetime", Value::Int(-1));
    put("ssl_verify_result", Value::Int(0));
    put("redirect_count", Value::Int(i.redirect_count));
    put("total_time", secs(i.total_us));
    put("namelookup_time", secs(i.namelookup_us));
    put("connect_time", secs(i.connect_us));
    put("pretransfer_time", secs(i.pretransfer_us));
    put("size_upload", Value::Float(i.size_upload));
    put("size_download", Value::Float(i.size_download));
    put("speed_download", Value::Float(speed_download));
    put("speed_upload", Value::Float(speed_upload));
    put("download_content_length", Value::Float(i.download_length));
    put("upload_content_length", Value::Float(i.upload_length));
    put("starttransfer_time", secs(i.starttransfer_us));
    put("redirect_time", secs(i.redirect_us));
    put("redirect_url", Value::from(i.redirect_url.as_str()));
    put("primary_ip", Value::from(i.primary_ip.as_str()));
    put("certinfo", Value::from(Array::new()));
    put("primary_port", Value::Int(i.primary_port));
    put("local_ip", Value::from(i.local_ip.as_str()));
    put("local_port", Value::Int(i.local_port));
    put("http_version", Value::Int(i.http_version));
    put("protocol", Value::Int(i.protocol));
    put("ssl_verifyresult", Value::Int(0));
    put("scheme", Value::from(i.scheme.as_str()));
    put("appconnect_time_us", Value::Int(i.appconnect_us));
    put("connect_time_us", Value::Int(i.connect_us));
    put("namelookup_time_us", Value::Int(i.namelookup_us));
    put("pretransfer_time_us", Value::Int(i.pretransfer_us));
    put("redirect_time_us", Value::Int(i.redirect_us));
    put("starttransfer_time_us", Value::Int(i.starttransfer_us));
    put("posttransfer_time_us", Value::Int(i.posttransfer_us));
    put("total_time_us", Value::Int(i.total_us));
    if let Some(header) = &i.request_header {
        put("request_header", Value::from(header.as_str()));
    }
    put("effective_method", Value::from(i.method.as_str()));
    put("capath", Value::from(DEFAULT_CAPATH));
    put("cainfo", Value::from(DEFAULT_CAINFO));
    Value::from(a)
}

fn info_value(cell: &CurlHandle, option: i64) -> Value {
    let easy = cell.lock();
    let i = &easy.info;
    let (speed_download, speed_upload) = (i.speed_download, i.speed_upload);
    let text = |s: &str| if s.is_empty() { Value::Bool(false) } else { Value::from(s) };
    match option {
        1048577 => Value::from(i.url.as_str()),
        1048594 => i.content_type.as_deref().map_or(Value::Bool(false), Value::from),
        2097154 => Value::Int(i.http_code),
        2097163 => Value::Int(i.header_size),
        2097164 => Value::Int(i.request_size),
        2097166 => Value::Int(-1),
        6291470 => Value::Int(-1),
        2097165 | 2097199 => Value::Int(0),
        2097172 => Value::Int(i.redirect_count),
        3145731 => secs(i.total_us),
        3145732 => secs(i.namelookup_us),
        3145733 => secs(i.connect_us),
        3145734 => secs(i.pretransfer_us),
        3145761 => secs(i.appconnect_us),
        3145745 => secs(i.starttransfer_us),
        3145747 => secs(i.redirect_us),
        3145735 => Value::Float(i.size_upload),
        3145736 => Value::Float(i.size_download),
        3145737 => Value::Float(speed_download),
        3145738 => Value::Float(speed_upload),
        3145743 => Value::Float(i.download_length),
        3145744 => Value::Float(i.upload_length),
        6291471 => Value::Int(i.download_length as i64),
        6291472 => Value::Int(i.upload_length as i64),
        6291464 => Value::Int(i.size_download as i64),
        6291463 => Value::Int(i.size_upload as i64),
        6291465 => Value::Int(speed_download as i64),
        6291466 => Value::Int(speed_upload as i64),
        6291512 => Value::Int(i.appconnect_us),
        6291508 => Value::Int(i.connect_us),
        6291507 => Value::Int(i.namelookup_us),
        6291509 => Value::Int(i.pretransfer_us),
        6291511 => Value::Int(i.redirect_us),
        6291510 => Value::Int(i.starttransfer_us),
        6291506 => Value::Int(i.total_us),
        6291523 => Value::Int(i.posttransfer_us),
        6291513 => Value::Int(0),
        1048607 => text(&i.redirect_url),
        1048608 => Value::from(i.primary_ip.as_str()),
        2097192 => Value::Int(i.primary_port),
        1048617 => Value::from(i.local_ip.as_str()),
        2097194 => Value::Int(i.local_port),
        2097198 => Value::Int(i.http_version),
        2097200 => Value::Int(i.protocol),
        1048625 => Value::from(i.scheme.as_str()),
        1048634 => Value::from(i.method.as_str()),
        1048638 => Value::from(DEFAULT_CAPATH),
        1048637 => Value::from(DEFAULT_CAINFO),
        1048597 => {
            if easy.private.is_null() {
                Value::Bool(false)
            } else {
                easy.private.clone()
            }
        }
        HEADER_OUT => i.request_header.as_deref().map_or(Value::Bool(false), Value::from),
        2097177 | 2097174 | 2097175 | 2097176 | 2097187 | 2097211 => Value::Int(0),
        2097178 => Value::Int(i.num_connects),
        4194338 | 4194331 | 4194332 => Value::from(Array::new()),
        1048636 => i.referer.as_deref().map_or(Value::Bool(false), Value::from),
        _ => Value::Bool(false),
    }
}

fn given(value: Option<&Value>) -> String {
    value.map(crate::fs::args::given).unwrap_or_else(|| "null".into())
}

pub fn curl_init(args: &[Value]) -> Result<Value> {
    let mut easy = Easy::default();
    match args.first() {
        None | Some(Value::Null) => {}
        Some(Value::Array(_)) => {
            return Err(Error::type_error(format!("curl_init(): Argument #1 ($url) must be of type ?string, {} given", given(args.first()))));
        }
        Some(url) => {
            let text = url.to_php_string();
            if text.contains('\0') {
                return Err(Error::of("ValueError", "curl_init(): Argument #1 ($url) must not contain any null bytes"));
            }
            easy.opts.url = Some(text);
        }
    }
    Ok(CurlHandle::new(easy))
}

pub fn curl_copy_handle(args: &[Value]) -> Result<Value> {
    let cell = handle_of("curl_copy_handle", args, 0)?;
    Ok(CurlHandle::new(cell.lock().clone()))
}

pub fn curl_setopt(args: &[Value]) -> Result<Value> {
    let cell = handle_of("curl_setopt", args, 0)?;
    let option = args.get(1).map(Value::to_int).unwrap_or(0);
    let value = args.get(2).cloned().unwrap_or_default();
    Ok(Value::Bool(cell.lock().set("curl_setopt", option, &value)?))
}

pub fn curl_setopt_array(args: &[Value]) -> Result<Value> {
    let cell = handle_of("curl_setopt_array", args, 0)?;
    let Some(Value::Array(options)) = args.get(1) else {
        return Err(Error::type_error(format!(
            "curl_setopt_array(): Argument #2 ($options) must be of type array, {} given",
            given(args.get(1))
        )));
    };
    for (key, value) in options.iter() {
        let option = match Value::from(key.clone()) {
            Value::Int(n) => n,
            _ => {
                return Err(Error::type_error(
                    "curl_setopt_array(): Argument #2 ($options) contains an invalid cURL option",
                ));
            }
        };
        if !cell.lock().set("curl_setopt_array", option, value)? {
            return Ok(Value::Bool(false));
        }
    }
    Ok(Value::Bool(true))
}

pub async fn curl_exec(args: &[Value]) -> Result<Value> {
    handle_of("curl_exec", args, 0)?;
    execute(&args[0]).await
}

pub fn curl_getinfo(args: &[Value]) -> Result<Value> {
    let cell = handle_of("curl_getinfo", args, 0)?;
    match args.get(1) {
        None | Some(Value::Null) => Ok(info_array(cell)),
        Some(option) => Ok(info_value(cell, option.to_int())),
    }
}

pub fn curl_error(args: &[Value]) -> Result<Value> {
    let cell = handle_of("curl_error", args, 0)?;
    Ok(Value::from(cell.lock().error.as_str()))
}

pub fn curl_errno(args: &[Value]) -> Result<Value> {
    let cell = handle_of("curl_errno", args, 0)?;
    Ok(Value::Int(cell.errno()))
}

pub fn curl_strerror(args: &[Value]) -> Result<Value> {
    let code = args.first().map(Value::to_int).unwrap_or(0);
    Ok(Value::from(easy_message(code)))
}

pub fn curl_close(args: &[Value]) -> Result<Value> {
    handle_of("curl_close", args, 0)?;
    Ok(Value::Null)
}

pub fn curl_reset(args: &[Value]) -> Result<Value> {
    let cell = handle_of("curl_reset", args, 0)?;
    let mut easy = cell.lock();
    easy.opts = Options::default();
    Ok(Value::Null)
}

pub fn curl_pause(args: &[Value]) -> Result<Value> {
    handle_of("curl_pause", args, 0)?;
    Ok(Value::Int(0))
}

pub fn curl_upkeep(args: &[Value]) -> Result<Value> {
    handle_of("curl_upkeep", args, 0)?;
    Ok(Value::Bool(true))
}

pub fn curl_escape(args: &[Value]) -> Result<Value> {
    handle_of("curl_escape", args, 0)?;
    let text = args.get(1).map(Value::to_php_string).unwrap_or_default();
    let mut out = String::new();
    for byte in crate::bytes::to_bytes(&text).iter() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    Ok(Value::Str(out))
}

pub fn curl_unescape(args: &[Value]) -> Result<Value> {
    handle_of("curl_unescape", args, 0)?;
    let text = args.get(1).map(Value::to_php_string).unwrap_or_default();
    Ok(Value::Str(percent_decode(&text)))
}

pub fn curl_version(_: &[Value]) -> Result<Value> {
    let mut features = Array::new();
    for (name, on) in [
        ("AsynchDNS", false),
        ("CharConv", false),
        ("Debug", false),
        ("GSS-Negotiate", false),
        ("IDN", false),
        ("IPv6", true),
        ("krb4", false),
        ("Largefile", true),
        ("libz", true),
        ("NTLM", false),
        ("NTLMWB", false),
        ("SPNEGO", false),
        ("SSL", true),
        ("SSPI", false),
        ("TLS-SRP", false),
        ("HTTP2", false),
        ("GSSAPI", false),
        ("KERBEROS5", false),
        ("UNIX_SOCKETS", false),
        ("PSL", false),
        ("HTTPS_PROXY", false),
        ("MULTI_SSL", false),
        ("BROTLI", true),
        ("ALTSVC", false),
        ("HTTP3", false),
        ("UNICODE", false),
        ("ZSTD", false),
        ("HSTS", false),
        ("GSASL", false),
    ] {
        features.insert(Value::from(name), Value::Bool(on));
    }
    let mut out = Array::new();
    out.insert(Value::from("version_number"), Value::Int(0x080E01));
    out.insert(Value::from("age"), Value::Int(11));
    out.insert(Value::from("features"), Value::Int(1 | 4 | 8 | 16 | 1 << 8 | 1 << 23));
    out.insert(Value::from("feature_list"), Value::from(features));
    out.insert(Value::from("ssl_version_number"), Value::Int(0));
    out.insert(Value::from("version"), Value::from("8.14.1"));
    out.insert(Value::from("host"), Value::from("x86_64-pc-linux-gnu"));
    out.insert(Value::from("ssl_version"), Value::from("rustls/0.23"));
    out.insert(Value::from("libz_version"), Value::from("1.3.1"));
    out.insert(Value::from("protocols"), Value::from(vec![Value::from("http"), Value::from("https")]));
    out.insert(Value::from("ares"), Value::from(""));
    out.insert(Value::from("ares_num"), Value::Int(0));
    out.insert(Value::from("libidn"), Value::from(""));
    out.insert(Value::from("iconv_ver_num"), Value::Int(0));
    out.insert(Value::from("libssh_version"), Value::from(""));
    out.insert(Value::from("brotli_ver_num"), Value::Int(16781312));
    out.insert(Value::from("brotli_version"), Value::from("brotli/1.1.0"));
    Ok(Value::from(out))
}

