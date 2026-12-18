use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use base64::Engine;
use rustls::{ClientConnection, StreamOwned};

use super::tls::{self, TlsSettings};
use super::{Kind, NetError, NetResult, Url};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyKind {
    Http,
    Socks4,
    Socks4a,
    Socks5,
    Socks5h,
}

#[derive(Debug, Clone)]
pub struct Proxy {
    pub kind: ProxyKind,
    pub host: String,
    pub port: u16,
    pub auth: Option<(String, String)>,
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
    String::from_utf8_lossy(&out).into_owned()
}

impl Proxy {
    pub fn parse(spec: &str) -> Option<Proxy> {
        let spec = spec.trim();
        if spec.is_empty() {
            return None;
        }
        let (kind, rest) = match spec.split_once("://") {
            Some((scheme, rest)) => {
                let kind = match scheme.to_ascii_lowercase().as_str() {
                    "socks4" => ProxyKind::Socks4,
                    "socks4a" => ProxyKind::Socks4a,
                    "socks5" => ProxyKind::Socks5,
                    "socks5h" | "socks" => ProxyKind::Socks5h,
                    _ => ProxyKind::Http,
                };
                (kind, rest)
            }
            None => (ProxyKind::Http, spec),
        };
        let rest = rest.split('/').next().unwrap_or("");
        let (auth, hostport) = match rest.rfind('@') {
            Some(i) => {
                let (user, pass) = rest[..i].split_once(':').unwrap_or((&rest[..i], ""));
                (Some((percent_decode(user), percent_decode(pass))), &rest[i + 1..])
            }
            None => (None, rest),
        };
        let (host, port) = if let Some(inner) = hostport.strip_prefix('[') {
            let close = inner.find(']')?;
            (inner[..close].to_owned(), inner[close + 1..].strip_prefix(':').and_then(|p| p.parse().ok()))
        } else {
            match hostport.rsplit_once(':') {
                Some((h, p)) => (h.to_owned(), p.parse().ok()),
                None => (hostport.to_owned(), None),
            }
        };
        if host.is_empty() {
            return None;
        }
        Some(Proxy { kind, host, port: port.unwrap_or(1080), auth })
    }

    pub fn basic_auth(&self) -> Option<String> {
        self.auth.as_ref().map(|(u, p)| base64::engine::general_purpose::STANDARD.encode(format!("{u}:{p}")))
    }
}

pub fn no_proxy_matches(list: &str, host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    list.split([',', ' ']).map(str::trim).filter(|e| !e.is_empty()).any(|entry| {
        if entry == "*" {
            return true;
        }
        let entry = entry.trim_start_matches('.').to_ascii_lowercase();
        if let Some((net, bits)) = entry.split_once('/')
            && let (Ok(net), Ok(bits), Ok(ip)) = (net.parse::<IpAddr>(), bits.parse::<u32>(), host.parse::<IpAddr>())
        {
            return cidr_contains(net, bits, ip);
        }
        host == entry || host.ends_with(&format!(".{entry}"))
    })
}

fn cidr_contains(net: IpAddr, bits: u32, ip: IpAddr) -> bool {
    match (net, ip) {
        (IpAddr::V4(n), IpAddr::V4(i)) if bits <= 32 => {
            let mask = if bits == 0 { 0 } else { u32::MAX << (32 - bits) };
            u32::from(n) & mask == u32::from(i) & mask
        }
        (IpAddr::V6(n), IpAddr::V6(i)) if bits <= 128 => {
            let mask = if bits == 0 { 0 } else { u128::MAX << (128 - bits) };
            u128::from(n) & mask == u128::from(i) & mask
        }
        _ => false,
    }
}

pub fn env_proxy(url: &Url) -> Option<Proxy> {
    let get = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    if let Some(list) = get("no_proxy").or_else(|| get("NO_PROXY"))
        && no_proxy_matches(&list, &url.host)
    {
        return None;
    }
    let specific = if url.is_tls() { get("https_proxy").or_else(|| get("HTTPS_PROXY")) } else { get("http_proxy") };
    specific.or_else(|| get("all_proxy")).or_else(|| get("ALL_PROXY")).and_then(|p| Proxy::parse(&p))
}

#[derive(Debug, Clone, Default)]
pub struct ConnectOptions {
    pub connect_timeout: Option<Duration>,
    pub deadline: Option<Instant>,
    pub resolve: Vec<String>,
    pub ip_resolve: i64,
    pub proxy: Option<Proxy>,
    pub tunnel: bool,
    pub proxy_headers: Vec<String>,
    pub tls: TlsSettings,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Timing {
    pub namelookup: Duration,
    pub connect: Duration,
    pub appconnect: Duration,
}

enum Io {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

pub struct Conn {
    io: Io,
    tcp: TcpStream,
    buf: Vec<u8>,
    at: usize,
    pub deadline: Option<Instant>,
    pub primary: SocketAddr,
    pub local: SocketAddr,
    pub absolute_form: bool,
    pub proxy_auth: Option<String>,
    pub eof: bool,
}

pub fn timed_out(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)
}

fn remaining(deadline: Option<Instant>) -> io::Result<Option<Duration>> {
    match deadline {
        None => Ok(None),
        Some(d) => {
            let now = Instant::now();
            if now >= d {
                Err(io::Error::from(io::ErrorKind::TimedOut))
            } else {
                Ok(Some((d - now).max(Duration::from_millis(1))))
            }
        }
    }
}

impl Conn {
    fn new(io: Io, tcp: TcpStream, deadline: Option<Instant>) -> io::Result<Self> {
        let primary = tcp.peer_addr()?;
        let local = tcp.local_addr()?;
        Ok(Self { io, tcp, buf: Vec::new(), at: 0, deadline, primary, local, absolute_form: false, proxy_auth: None, eof: false })
    }

    pub fn buffered(&self) -> usize {
        self.buf.len() - self.at
    }

    fn raw_read(&mut self, chunk: &mut [u8]) -> io::Result<usize> {
        let result = match &mut self.io {
            Io::Plain(s) => s.read(chunk),
            Io::Tls(s) => s.read(chunk),
        };
        match result {
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(0),
            other => other,
        }
    }

    pub fn fill_within(&mut self, limit: Option<Duration>) -> io::Result<usize> {
        if self.eof {
            return Ok(0);
        }
        let mut timeout = remaining(self.deadline)?;
        if let Some(l) = limit {
            timeout = Some(timeout.map_or(l, |t| t.min(l)));
        }
        self.tcp.set_read_timeout(timeout)?;
        if self.at > 0 && self.at == self.buf.len() {
            self.buf.clear();
            self.at = 0;
        }
        let mut chunk = [0u8; 16384];
        let n = loop {
            match self.raw_read(&mut chunk) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                other => break other?,
            }
        };
        if n == 0 {
            self.eof = true;
        }
        self.buf.extend_from_slice(&chunk[..n]);
        Ok(n)
    }

    pub fn fill(&mut self) -> io::Result<usize> {
        self.fill_within(None)
    }

    pub fn read_line(&mut self, max: usize) -> io::Result<Option<Vec<u8>>> {
        loop {
            if let Some(i) = self.buf[self.at..].iter().position(|b| *b == b'\n') {
                let line = self.buf[self.at..self.at + i + 1].to_vec();
                self.at += i + 1;
                return Ok(Some(line));
            }
            if self.buffered() > max {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "line too long"));
            }
            if self.fill()? == 0 {
                if self.buffered() == 0 {
                    return Ok(None);
                }
                let line = self.buf[self.at..].to_vec();
                self.at = self.buf.len();
                return Ok(Some(line));
            }
        }
    }

    pub fn take(&mut self, max: usize) -> io::Result<Vec<u8>> {
        if self.buffered() == 0 && self.fill()? == 0 {
            return Ok(Vec::new());
        }
        let n = max.min(self.buffered());
        let out = self.buf[self.at..self.at + n].to_vec();
        self.at += n;
        Ok(out)
    }

    pub fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
        self.tcp.set_write_timeout(remaining(self.deadline)?)?;
        let result = match &mut self.io {
            Io::Plain(s) => s.write_all(data).and_then(|_| s.flush()),
            Io::Tls(s) => s.write_all(data).and_then(|_| s.flush()),
        };
        result
    }
}

fn parse_resolve_entry(entry: &str) -> Option<(String, u16, Vec<IpAddr>)> {
    let entry = entry.trim().trim_start_matches('+');
    if entry.starts_with('-') {
        return None;
    }
    let (host, rest) = entry.split_once(':')?;
    let (port, addrs) = rest.split_once(':')?;
    let port = port.parse().ok()?;
    let addrs = addrs
        .split(',')
        .filter_map(|a| a.trim().trim_start_matches('[').trim_end_matches(']').parse().ok())
        .collect::<Vec<IpAddr>>();
    Some((host.to_owned(), port, addrs))
}

fn lookup(host: &str, port: u16, options: &ConnectOptions) -> Option<Vec<SocketAddr>> {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let mut addrs: Vec<SocketAddr> = Vec::new();
    for entry in &options.resolve {
        if let Some((h, p, list)) = parse_resolve_entry(entry)
            && p == port
            && (h == "*" || h.eq_ignore_ascii_case(bare))
        {
            addrs = list.into_iter().map(|ip| SocketAddr::new(ip, port)).collect();
        }
    }
    if addrs.is_empty() {
        addrs = match bare.parse::<IpAddr>() {
            Ok(ip) => vec![SocketAddr::new(ip, port)],
            Err(_) => (bare, port).to_socket_addrs().ok()?.collect(),
        };
    }
    addrs.retain(|a| match options.ip_resolve {
        1 => a.is_ipv4(),
        2 => a.is_ipv6(),
        _ => true,
    });
    (!addrs.is_empty()).then_some(addrs)
}

fn elapsed_ms(start: Instant) -> u128 {
    start.elapsed().as_millis()
}

fn tcp_connect(host: &str, port: u16, addrs: &[SocketAddr], options: &ConnectOptions, start: Instant) -> NetResult<TcpStream> {
    let connect_deadline = options.connect_timeout.and_then(|t| start.checked_add(t));
    let deadline = match (connect_deadline, options.deadline) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    let mut last = None;
    for addr in addrs {
        let result = match deadline {
            Some(d) => {
                let now = Instant::now();
                if now >= d {
                    Err(io::Error::from(io::ErrorKind::TimedOut))
                } else {
                    TcpStream::connect_timeout(addr, d - now)
                }
            }
            None => TcpStream::connect(addr),
        };
        match result {
            Ok(stream) => {
                let _ = stream.set_nodelay(true);
                return Ok(stream);
            }
            Err(e) => last = Some(e),
        }
    }
    let error = last.unwrap_or_else(|| io::Error::from(io::ErrorKind::NotFound));
    if timed_out(&error) {
        return Err(NetError::new(
            Kind::ConnectTimeout,
            28,
            format!("Connection timed out after {} milliseconds", elapsed_ms(start)),
        ));
    }
    Err(NetError::new(
        Kind::Refused,
        7,
        format!("Failed to connect to {host} port {port} after {} ms: Could not connect to server", elapsed_ms(start)),
    )
    .with_detail(super::io_reason(&error)))
}

fn proxy_io_error(error: io::Error, start: Instant) -> NetError {
    if timed_out(&error) {
        return NetError::new(Kind::ConnectTimeout, 28, format!("Connection timed out after {} milliseconds", elapsed_ms(start)));
    }
    NetError::new(Kind::Proxy, 97, format!("Proxy handshake failed: {}", super::io_reason(&error)))
}

fn set_io_timeouts(tcp: &TcpStream, options: &ConnectOptions, start: Instant) {
    let connect_deadline = options.connect_timeout.and_then(|t| start.checked_add(t));
    let deadline = match (connect_deadline, options.deadline) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    let left = deadline.map(|d| d.saturating_duration_since(Instant::now()).max(Duration::from_millis(1)));
    let _ = tcp.set_read_timeout(left);
    let _ = tcp.set_write_timeout(left);
}

fn connect_tunnel(tcp: &mut TcpStream, proxy: &Proxy, url: &Url, options: &ConnectOptions, start: Instant) -> NetResult<()> {
    let authority = format!("{}:{}", url.host_for_uri(), url.port);
    let mut request = format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n");
    if let Some(auth) = proxy.basic_auth() {
        request.push_str(&format!("Proxy-Authorization: Basic {auth}\r\n"));
    }
    for header in &options.proxy_headers {
        request.push_str(header);
        request.push_str("\r\n");
    }
    request.push_str("Proxy-Connection: Keep-Alive\r\n\r\n");
    set_io_timeouts(tcp, options, start);
    tcp.write_all(request.as_bytes()).map_err(|e| proxy_io_error(e, start))?;
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") && !head.ends_with(b"\n\n") {
        match tcp.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => head.push(byte[0]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(proxy_io_error(e, start)),
        }
        if head.len() > 65536 {
            break;
        }
    }
    let line = String::from_utf8_lossy(&head);
    let code: u16 = line.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    if !(200..300).contains(&code) {
        return Err(NetError::new(Kind::Proxy, 56, format!("CONNECT tunnel failed, response {code}")));
    }
    Ok(())
}

fn read_exact(tcp: &mut TcpStream, n: usize, start: Instant) -> NetResult<Vec<u8>> {
    let mut out = vec![0u8; n];
    tcp.read_exact(&mut out).map_err(|e| proxy_io_error(e, start))?;
    Ok(out)
}

fn socks_failed(url: &Url, reason: &str) -> NetError {
    NetError::new(Kind::Proxy, 97, format!("cannot complete SOCKS5 connection to {}. ({reason})", url.host))
}

fn socks5(tcp: &mut TcpStream, proxy: &Proxy, url: &Url, options: &ConnectOptions, start: Instant) -> NetResult<()> {
    set_io_timeouts(tcp, options, start);
    let greeting: &[u8] = if proxy.auth.is_some() { &[5, 2, 0, 2] } else { &[5, 1, 0] };
    tcp.write_all(greeting).map_err(|e| proxy_io_error(e, start))?;
    let choice = read_exact(tcp, 2, start)?;
    if choice[1] == 2 {
        let (user, pass) = proxy.auth.clone().unwrap_or_default();
        let mut auth = vec![1, user.len().min(255) as u8];
        auth.extend_from_slice(&user.as_bytes()[..user.len().min(255)]);
        auth.push(pass.len().min(255) as u8);
        auth.extend_from_slice(&pass.as_bytes()[..pass.len().min(255)]);
        tcp.write_all(&auth).map_err(|e| proxy_io_error(e, start))?;
        if read_exact(tcp, 2, start)?[1] != 0 {
            return Err(NetError::new(Kind::Proxy, 97, "User was rejected by the SOCKS5 server (1 1)."));
        }
    } else if choice[1] != 0 {
        return Err(NetError::new(Kind::Proxy, 97, "No authentication method was acceptable."));
    }
    let mut request = vec![5, 1, 0];
    if proxy.kind == ProxyKind::Socks5h && url.host.parse::<IpAddr>().is_err() {
        request.push(3);
        request.push(url.host.len().min(255) as u8);
        request.extend_from_slice(&url.host.as_bytes()[..url.host.len().min(255)]);
    } else {
        let addr = lookup(&url.host, url.port, options)
            .and_then(|a| a.first().copied())
            .ok_or_else(|| NetError::new(Kind::Resolve, 6, format!("Could not resolve host: {}", url.host)))?;
        match addr.ip() {
            IpAddr::V4(ip) => {
                request.push(1);
                request.extend_from_slice(&ip.octets());
            }
            IpAddr::V6(ip) => {
                request.push(4);
                request.extend_from_slice(&ip.octets());
            }
        }
    }
    request.extend_from_slice(&url.port.to_be_bytes());
    tcp.write_all(&request).map_err(|e| proxy_io_error(e, start))?;
    let reply = read_exact(tcp, 4, start)?;
    if reply[1] != 0 {
        return Err(socks_failed(url, &format!("{}", reply[1])));
    }
    let rest = match reply[3] {
        1 => 6,
        4 => 18,
        3 => read_exact(tcp, 1, start)?[0] as usize + 2,
        _ => return Err(socks_failed(url, "bad address type")),
    };
    read_exact(tcp, rest, start)?;
    Ok(())
}

fn socks4(tcp: &mut TcpStream, proxy: &Proxy, url: &Url, options: &ConnectOptions, start: Instant) -> NetResult<()> {
    set_io_timeouts(tcp, options, start);
    let mut request = vec![4, 1];
    request.extend_from_slice(&url.port.to_be_bytes());
    let remote_name = proxy.kind == ProxyKind::Socks4a && url.host.parse::<IpAddr>().is_err();
    if remote_name {
        request.extend_from_slice(&[0, 0, 0, 1]);
    } else {
        let ip = lookup(&url.host, url.port, &ConnectOptions { ip_resolve: 1, ..options.clone() })
            .and_then(|a| a.first().copied())
            .ok_or_else(|| NetError::new(Kind::Resolve, 6, format!("Could not resolve host: {}", url.host)))?;
        match ip.ip() {
            IpAddr::V4(v4) => request.extend_from_slice(&v4.octets()),
            IpAddr::V6(_) => return Err(socks_failed(url, "IPv6 unsupported")),
        }
    }
    request.extend_from_slice(proxy.auth.as_ref().map(|a| a.0.as_bytes()).unwrap_or_default());
    request.push(0);
    if remote_name {
        request.extend_from_slice(url.host.as_bytes());
        request.push(0);
    }
    tcp.write_all(&request).map_err(|e| proxy_io_error(e, start))?;
    let reply = read_exact(tcp, 8, start)?;
    if reply[1] != 0x5a {
        return Err(NetError::new(
            Kind::Proxy,
            97,
            format!("[SOCKS] cannot complete SOCKS4 connection to {}. ({})", url.host, reply[1]),
        ));
    }
    Ok(())
}

pub fn open(url: &Url, options: &ConnectOptions, start: Instant) -> NetResult<(Conn, Timing)> {
    let mut timing = Timing::default();
    let (host, port) = match &options.proxy {
        Some(p) => (p.host.clone(), p.port),
        None => (url.host.clone(), url.port),
    };
    let addrs = match lookup(&host, port, options) {
        Some(a) => a,
        None if options.proxy.is_some() => {
            return Err(NetError::new(Kind::ResolveProxy, 5, format!("Could not resolve proxy: {host}")));
        }
        None => return Err(NetError::new(Kind::Resolve, 6, format!("Could not resolve host: {host}"))),
    };
    timing.namelookup = start.elapsed();
    let mut tcp = tcp_connect(&host, port, &addrs, options, start)?;
    let mut absolute_form = false;
    let mut proxy_auth = None;
    if let Some(proxy) = &options.proxy {
        match proxy.kind {
            ProxyKind::Http if url.is_tls() || options.tunnel => connect_tunnel(&mut tcp, proxy, url, options, start)?,
            ProxyKind::Http => {
                absolute_form = true;
                proxy_auth = proxy.basic_auth();
            }
            ProxyKind::Socks5 | ProxyKind::Socks5h => socks5(&mut tcp, proxy, url, options, start)?,
            ProxyKind::Socks4 | ProxyKind::Socks4a => socks4(&mut tcp, proxy, url, options, start)?,
        }
    }
    timing.connect = start.elapsed();
    let handle = tcp.try_clone().map_err(|e| NetError::new(Kind::Io, 7, super::io_reason(&e)))?;
    let io = if url.is_tls() {
        let config = tls::config(&options.tls)?;
        let name = tls::server_name(&url.host)?;
        let session = ClientConnection::new(config, name).map_err(|e| NetError::new(Kind::Tls, 35, format!("TLS connect error: {e}")))?;
        let mut stream = StreamOwned::new(session, tcp);
        set_io_timeouts(&handle, options, start);
        while stream.conn.is_handshaking() {
            if let Err(e) = stream.conn.complete_io(&mut stream.sock) {
                if timed_out(&e) {
                    return Err(NetError::new(
                        Kind::ConnectTimeout,
                        28,
                        format!("SSL connection timeout after {} milliseconds", elapsed_ms(start)),
                    ));
                }
                return Err(tls::handshake_error(&e, &url.host));
            }
        }
        timing.appconnect = start.elapsed();
        Io::Tls(Box::new(stream))
    } else {
        Io::Plain(tcp)
    };
    let mut conn = Conn::new(io, handle, options.deadline).map_err(|e| NetError::new(Kind::Io, 7, super::io_reason(&e)))?;
    conn.absolute_form = absolute_form;
    conn.proxy_auth = proxy_auth;
    Ok((conn, timing))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxies_parse_and_match() {
        let p = Proxy::parse("http://u%40x:p@proxy.test:3128").unwrap();
        assert_eq!((p.kind, p.host.as_str(), p.port), (ProxyKind::Http, "proxy.test", 3128));
        assert_eq!(p.auth, Some(("u@x".into(), "p".into())));
        assert_eq!(Proxy::parse("socks5h://h").unwrap().kind, ProxyKind::Socks5h);
        assert_eq!(Proxy::parse("h:8080").unwrap().port, 8080);
        assert!(Proxy::parse("").is_none());
        assert!(no_proxy_matches("localhost, .example.com", "api.example.com"));
        assert!(no_proxy_matches("10.0.0.0/8", "10.1.2.3"));
        assert!(!no_proxy_matches("example.com", "badexample.com"));
        assert!(no_proxy_matches("*", "x"));
        assert_eq!(parse_resolve_entry("+h:80:127.0.0.1,[::1]").unwrap().2.len(), 2);
    }
}
