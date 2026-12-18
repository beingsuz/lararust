use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

pub const BROTLI_HELLO: &[u8] = &[
    0x1f, 0x24, 0x00, 0xf8, 0x45, 0x77, 0x78, 0xbd, 0xbb, 0xef, 0x14, 0x8b, 0x31, 0x26, 0x0a, 0xa9, 0x42, 0x04, 0xcd, 0x91, 0x8c,
    0x8a, 0x4f, 0x8b, 0x77, 0xd4, 0x20,
];

pub struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    pub raw: Vec<u8>,
    pub body: Vec<u8>,
}

fn read_line<S: Read>(stream: &mut S) -> Option<String> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match stream.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                if line.is_empty() && byte[0] == 0x16 {
                    return None;
                }
                line.push(byte[0]);
                if byte[0] == b'\n' {
                    break;
                }
            }
            Err(_) => return None,
        }
    }
    Some(String::from_utf8_lossy(&line).into_owned())
}

fn read_request<S: Read + Write>(stream: &mut S) -> Option<Request> {
    let first = read_line(stream)?;
    if first.is_empty() {
        return None;
    }
    let mut raw = first.as_bytes().to_vec();
    let mut length = 0usize;
    let mut chunked = false;
    let mut expect = false;
    loop {
        let line = read_line(stream)?;
        if line.is_empty() {
            break;
        }
        raw.extend_from_slice(line.as_bytes());
        let lower = line.to_ascii_lowercase();
        if let Some(v) = lower.strip_prefix("content-length:") {
            length = v.trim().parse().unwrap_or(0);
        }
        if lower.starts_with("transfer-encoding:") && lower.contains("chunked") {
            chunked = true;
        }
        if lower.starts_with("expect:") && lower.contains("100-continue") {
            expect = true;
        }
        if line == "\r\n" || line == "\n" {
            break;
        }
    }
    if expect {
        stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").ok()?;
        stream.flush().ok()?;
    }
    let mut body = Vec::new();
    if chunked {
        loop {
            let size_line = read_line(stream)?;
            raw.extend_from_slice(size_line.as_bytes());
            let size = usize::from_str_radix(size_line.trim(), 16).unwrap_or(0);
            let mut chunk = vec![0u8; size + 2];
            stream.read_exact(&mut chunk).ok()?;
            raw.extend_from_slice(&chunk);
            if size == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..size]);
        }
    } else if length > 0 {
        body = vec![0u8; length];
        stream.read_exact(&mut body).ok()?;
        raw.extend_from_slice(&body);
    }
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let target = parts.next().unwrap_or("/").to_owned();
    let (path, query) = target.split_once('?').map(|(p, q)| (p.to_owned(), q.to_owned())).unwrap_or((target, String::new()));
    Some(Request { method, path, query, raw, body })
}

fn respond<S: Write>(stream: &mut S, status: &str, headers: &[(&str, String)], body: &[u8]) {
    let mut head = format!("HTTP/1.1 {status}\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str(&format!("Content-Length: {}\r\nConnection: close\r\n\r\n", body.len()));
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

fn query_value(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| pair.strip_prefix(&format!("{key}=")).map(str::to_owned))
}

fn handle_tcp(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    serve(&mut stream);
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let mut sink = [0u8; 1024];
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    let _ = stream.read(&mut sink);
}

fn handle_tls(tcp: TcpStream, config: Arc<rustls::ServerConfig>) {
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(10)));
    let Ok(session) = rustls::ServerConnection::new(config) else { return };
    let mut stream = rustls::StreamOwned::new(session, tcp);
    serve(&mut stream);
    stream.conn.send_close_notify();
    let _ = stream.flush();
}

fn serve<S: Read + Write>(stream: &mut S) {
    let mut stream = stream;
    let Some(request) = read_request(&mut stream) else { return };
    let text = |s: &str| s.to_owned();
    let path = request.path.as_str();
    match path {
        "/ok" => respond(
            &mut stream,
            "200 OK",
            &[("Content-Type", text("text/plain")), ("Set-Cookie", text("a=1")), ("Set-Cookie", text("b=2")), ("X-Test", text("yes"))],
            b"hello",
        ),
        "/echo" => respond(&mut stream, "200 OK", &[("Content-Type", text("text/plain"))], &request.raw),
        "/method" => respond(&mut stream, "200 OK", &[], format!("{} {}", request.method, String::from_utf8_lossy(&request.body)).as_bytes()),
        "/gzip" => respond(&mut stream, "200 OK", &[("Content-Encoding", text("gzip"))], &gzip(b"hello gzip world")),
        "/deflate" => respond(&mut stream, "200 OK", &[("Content-Encoding", text("deflate"))], &zlib(b"hello deflate world")),
        "/br" => respond(&mut stream, "200 OK", &[("Content-Encoding", text("br"))], BROTLI_HELLO),
        "/binary" => {
            let body: Vec<u8> = (0..=255u8).collect();
            respond(&mut stream, "200 OK", &[("Content-Type", text("application/octet-stream"))], &body);
        }
        "/chunked" => {
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n5\r\nhello\r\n1\r\n \r\n6;ext=1\r\nchunks\r\n0\r\nX-Trailer: t\r\n\r\n",
            );
        }
        "/close" => {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nuntil close");
        }
        "/http10" => {
            let _ = stream.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 2\r\n\r\nv0");
        }
        "/short" => {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nabcde");
        }
        "/empty" => {}
        "/slow" => {
            std::thread::sleep(Duration::from_millis(1500));
            respond(&mut stream, "200 OK", &[], b"late");
        }
        "/head-body" => respond(&mut stream, "200 OK", &[("Content-Type", text("text/html; charset=UTF-8"))], b"<p>x</p>"),
        _ if path.starts_with("/status/") => {
            let code = &path["/status/".len()..];
            let reason = match code {
                "201" => "Created",
                "204" => "No Content",
                "400" => "Bad Request",
                "404" => "Not Found",
                "500" => "Internal Server Error",
                _ => "Other",
            };
            let body = if code == "204" { String::new() } else { format!("status {code}") };
            respond(&mut stream, &format!("{code} {reason}"), &[("Content-Type", text("text/plain"))], body.as_bytes());
        }
        _ if path.starts_with("/redirect/") => {
            let code = &path["/redirect/".len()..];
            let to = query_value(&request.query, "to").unwrap_or_else(|| "/ok".into());
            let reason = match code {
                "301" => "Moved Permanently",
                "302" => "Found",
                "303" => "See Other",
                "307" => "Temporary Redirect",
                _ => "Permanent Redirect",
            };
            respond(&mut stream, &format!("{code} {reason}"), &[("Location", to)], b"moved");
        }
        _ if path.starts_with("/chain/") => {
            let n: u32 = path["/chain/".len()..].parse().unwrap_or(0);
            let to = if n == 0 { "/ok".to_owned() } else { format!("/chain/{}", n - 1) };
            respond(&mut stream, "302 Found", &[("Location", to)], b"");
        }
        _ => respond(&mut stream, "404 Not Found", &[], b"missing"),
    }
    let _ = stream.flush();
}

pub fn base() -> &'static str {
    static BASE: OnceLock<String> = OnceLock::new();
    BASE.get_or_init(|| {
        let listener = TcpListener::bind("0.0.0.0:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || handle_tcp(stream));
            }
        });
        format!("http://127.0.0.1:{port}")
    })
}

pub const CA_PEM: &str = "-----BEGIN CERTIFICATE-----
MIIBezCCASKgAwIBAgIUZVYHpBrfPX7X8NeTSfmgMGAfwmkwCgYIKoZIzj0EAwIw
GzEZMBcGA1UEAwwQbGFyYXJ1c3QgdGVzdCBDQTAgFw0yNjEyMTgwNjM0MTNaGA8y
MTI2MTEyNDA2MzQxM1owGzEZMBcGA1UEAwwQbGFyYXJ1c3QgdGVzdCBDQTBZMBMG
ByqGSM49AgEGCCqGSM49AwEHA0IABMlcck47ue5FKD0qtd/dEphtyDbN4tsvgqkD
edRVLw2lA3AVC2PwHzeMI/Nbm65KI35gwl9v1kQdUlFofYOkCj6jQjBAMB0GA1Ud
DgQWBBQYkP6H5IlJ1xu75LVhb7uzBJIOjDAPBgNVHRMBAf8EBTADAQH/MA4GA1Ud
DwEB/wQEAwIBBjAKBggqhkjOPQQDAgNHADBEAiA8UMHBnG3nAouBIjOD48moMeLo
LWn06XbcxRoP2ck6HwIgKTCk0GbSg2cbgCk2GzajIABFeAtRsal2m9fiHch54FI=
-----END CERTIFICATE-----
";

const LEAF_PEM: &str = "-----BEGIN CERTIFICATE-----
MIIBgjCCASegAwIBAgIUIhHv7JoLNvYrRhQgEwxllCugEK8wCgYIKoZIzj0EAwIw
GzEZMBcGA1UEAwwQbGFyYXJ1c3QgdGVzdCBDQTAgFw0yNjEyMTgwNjM0MTNaGA8y
MTI2MTEyNDA2MzQxM1owFDESMBAGA1UEAwwJbG9jYWxob3N0MFkwEwYHKoZIzj0C
AQYIKoZIzj0DAQcDQgAECDB5jH3Nv7g274uzriITbFC6rsNx7R7iUll264BhTTK7
+omUYHhmpJyYer42Rf/IQz/m4sZIhn/3JK8e60wsfqNOMEwwGgYDVR0RBBMwEYIJ
bG9jYWxob3N0hwR/AAABMAkGA1UdEwQCMAAwEwYDVR0lBAwwCgYIKwYBBQUHAwEw
DgYDVR0PAQH/BAQDAgeAMAoGCCqGSM49BAMCA0kAMEYCIQDKdmXDSPZDt1VmQ435
R8EreQHZuCBh38O6XzuR5WlfPAIhAIgA75v6TvF+5WMnGdHR2Ob8IG2jcG8cMxLg
BhuwZIFZ
-----END CERTIFICATE-----
";

const LEAF_KEY: &str = "-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg+H4t/M4OAudFBk5b
9fdMm4N9sPUXnj27dSHWvc7LRDKhRANCAAQIMHmMfc2/uDbvi7OuIhNsULquw3Ht
HuJSWXbrgGFNMrv6iZRgeGaknJh6vjZF/8hDP+bixkiGf/ckrx7rTCx+
-----END PRIVATE KEY-----
";

pub fn ca_file() -> &'static str {
    static PATH: OnceLock<String> = OnceLock::new();
    PATH.get_or_init(|| {
        let path = std::env::temp_dir().join(format!("lararust-curl-ca-{}.pem", std::process::id()));
        std::fs::write(&path, CA_PEM).unwrap();
        path.display().to_string()
    })
}

pub fn tls_port() -> u16 {
    static PORT: OnceLock<u16> = OnceLock::new();
    *PORT.get_or_init(|| {
        use rustls::pki_types::pem::PemObject;
        use rustls::pki_types::{CertificateDer, PrivateKeyDer};
        let certs = vec![CertificateDer::from_pem_slice(LEAF_PEM.as_bytes()).unwrap()];
        let key = PrivateKeyDer::from_pem_slice(LEAF_KEY.as_bytes()).unwrap();
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .unwrap();
        let config = Arc::new(config);
        let listener = TcpListener::bind("0.0.0.0:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let config = config.clone();
                std::thread::spawn(move || handle_tls(stream, config));
            }
        });
        port
    })
}
