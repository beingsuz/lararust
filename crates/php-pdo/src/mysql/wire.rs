use std::io::{self, Read, Write};
use std::net::TcpStream;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::time::Duration;

pub const CLIENT_LONG_PASSWORD: u32 = 1;
pub const CLIENT_FOUND_ROWS: u32 = 2;
pub const CLIENT_LONG_FLAG: u32 = 4;
pub const CLIENT_CONNECT_WITH_DB: u32 = 8;
pub const CLIENT_PROTOCOL_41: u32 = 0x200;
pub const CLIENT_TRANSACTIONS: u32 = 0x2000;
pub const CLIENT_SECURE_CONNECTION: u32 = 0x8000;
pub const CLIENT_MULTI_STATEMENTS: u32 = 0x10000;
pub const CLIENT_MULTI_RESULTS: u32 = 0x20000;
pub const CLIENT_PS_MULTI_RESULTS: u32 = 0x40000;
pub const CLIENT_PLUGIN_AUTH: u32 = 0x80000;

pub const SERVER_STATUS_IN_TRANS: u16 = 1;
pub const SERVER_MORE_RESULTS_EXISTS: u16 = 8;
pub const SERVER_STATUS_NO_BACKSLASH_ESCAPES: u16 = 0x200;

pub const TYPE_DECIMAL: u8 = 0;
pub const TYPE_TINY: u8 = 1;
pub const TYPE_SHORT: u8 = 2;
pub const TYPE_LONG: u8 = 3;
pub const TYPE_FLOAT: u8 = 4;
pub const TYPE_DOUBLE: u8 = 5;
pub const TYPE_NULL: u8 = 6;
pub const TYPE_TIMESTAMP: u8 = 7;
pub const TYPE_LONGLONG: u8 = 8;
pub const TYPE_INT24: u8 = 9;
pub const TYPE_DATE: u8 = 10;
pub const TYPE_TIME: u8 = 11;
pub const TYPE_DATETIME: u8 = 12;
pub const TYPE_YEAR: u8 = 13;
pub const TYPE_NEWDATE: u8 = 14;
pub const TYPE_BIT: u8 = 16;
pub const TYPE_JSON: u8 = 245;
pub const TYPE_NEWDECIMAL: u8 = 246;
pub const TYPE_ENUM: u8 = 247;
pub const TYPE_SET: u8 = 248;
pub const TYPE_TINY_BLOB: u8 = 249;
pub const TYPE_MEDIUM_BLOB: u8 = 250;
pub const TYPE_LONG_BLOB: u8 = 251;
pub const TYPE_BLOB: u8 = 252;
pub const TYPE_VAR_STRING: u8 = 253;
pub const TYPE_STRING: u8 = 254;
pub const TYPE_GEOMETRY: u8 = 255;

pub const NOT_NULL_FLAG: u16 = 1;
pub const PRI_KEY_FLAG: u16 = 2;
pub const UNIQUE_KEY_FLAG: u16 = 4;
pub const MULTIPLE_KEY_FLAG: u16 = 8;
pub const BLOB_FLAG: u16 = 16;
pub const UNSIGNED_FLAG: u16 = 32;
pub const ZEROFILL_FLAG: u16 = 64;

enum Stream {
    Tcp(TcpStream),
    #[cfg(unix)]
    Unix(UnixStream),
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Stream::Tcp(s) => s.read(buf),
            #[cfg(unix)]
            Stream::Unix(s) => s.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Stream::Tcp(s) => s.write(buf),
            #[cfg(unix)]
            Stream::Unix(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Stream::Tcp(s) => s.flush(),
            #[cfg(unix)]
            Stream::Unix(s) => s.flush(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ServerError {
    pub code: u16,
    pub state: String,
    pub message: String,
}

#[derive(Debug)]
pub enum WireError {
    Io(io::Error),
    Server(ServerError),
    Client(u16, String),
}

impl From<io::Error> for WireError {
    fn from(e: io::Error) -> Self {
        WireError::Io(e)
    }
}

pub type WireResult<T> = Result<T, WireError>;

#[derive(Debug, Clone, Default)]
pub struct ColumnDef {
    pub table: String,
    pub name: String,
    pub length: u32,
    pub kind: u8,
    pub flags: u16,
    pub decimals: u8,
}

#[derive(Debug, Clone, Default)]
pub struct OkPacket {
    pub affected_rows: u64,
    pub last_insert_id: u64,
    pub status: u16,
}

pub enum Cell {
    Null,
    Bytes(Vec<u8>),
}

pub struct TextResult {
    pub columns: Vec<ColumnDef>,
    pub rows: Vec<Vec<Cell>>,
}

pub enum Response {
    Ok(OkPacket),
    Rows(TextResult),
}

pub struct Prepared {
    pub id: u32,
    pub params: usize,
}

pub enum BinParam {
    Null,
    Int(i64),
    Double(f64),
    Tiny(bool),
    Bytes(Vec<u8>),
}

pub struct Wire {
    stream: Stream,
    seq: u8,
    pub status: u16,
    pub server_version: String,
    pub last_insert_id: u64,
    pub affected_rows: u64,
    pub via: String,
    pub poisoned: bool,
}

const OUT_OF_SYNC: &str = "Cannot execute queries while other unbuffered queries are active.  Consider using PDOStatement::fetchAll().  Alternatively, if your code is only ever going to run against mysql, you may enable query buffering by setting the PDO::MYSQL_ATTR_USE_BUFFERED_QUERY attribute.";

pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn u8(&mut self) -> u8 {
        let v = self.data.get(self.pos).copied().unwrap_or(0);
        self.pos += 1;
        v
    }

    fn u16(&mut self) -> u16 {
        u16::from(self.u8()) | (u16::from(self.u8()) << 8)
    }

    fn u32(&mut self) -> u32 {
        u32::from(self.u16()) | (u32::from(self.u16()) << 16)
    }

    fn u64(&mut self) -> u64 {
        u64::from(self.u32()) | (u64::from(self.u32()) << 32)
    }

    fn bytes(&mut self, n: usize) -> &'a [u8] {
        let start = self.pos.min(self.data.len());
        let end = (self.pos + n).min(self.data.len());
        self.pos += n;
        &self.data[start..end]
    }

    fn lenenc(&mut self) -> Option<u64> {
        match self.u8() {
            0xfb => None,
            0xfc => Some(u64::from(self.u16())),
            0xfd => Some(u64::from(self.u16()) | (u64::from(self.u8()) << 16)),
            0xfe => Some(self.u64()),
            n => Some(u64::from(n)),
        }
    }

    fn lenenc_bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.lenenc()?;
        Some(self.bytes(n as usize))
    }

    fn lenenc_str(&mut self) -> String {
        String::from_utf8_lossy(self.lenenc_bytes().unwrap_or_default()).into_owned()
    }

    fn nul_str(&mut self) -> &'a [u8] {
        let rest = &self.data[self.pos.min(self.data.len())..];
        let end = rest.iter().position(|b| *b == 0).unwrap_or(rest.len());
        self.pos += end + 1;
        &rest[..end]
    }

    fn rest(&mut self) -> &'a [u8] {
        let rest = &self.data[self.pos.min(self.data.len())..];
        self.pos = self.data.len();
        rest
    }

    fn done(&self) -> bool {
        self.pos >= self.data.len()
    }
}

fn put_lenenc(out: &mut Vec<u8>, n: u64) {
    if n < 251 {
        out.push(n as u8);
    } else if n < 1 << 16 {
        out.push(0xfc);
        out.extend_from_slice(&(n as u16).to_le_bytes());
    } else if n < 1 << 24 {
        out.push(0xfd);
        out.extend_from_slice(&(n as u32).to_le_bytes()[..3]);
    } else {
        out.push(0xfe);
        out.extend_from_slice(&n.to_le_bytes());
    }
}

fn parse_err(packet: &[u8]) -> ServerError {
    let mut r = Reader::new(packet);
    r.u8();
    let code = r.u16();
    let mut state = "HY000".to_owned();
    if r.data.get(r.pos) == Some(&b'#') {
        r.u8();
        state = String::from_utf8_lossy(r.bytes(5)).into_owned();
    }
    let message = String::from_utf8_lossy(r.rest()).into_owned();
    ServerError { code, state, message }
}

fn parse_ok(packet: &[u8]) -> OkPacket {
    let mut r = Reader::new(packet);
    r.u8();
    let affected_rows = r.lenenc().unwrap_or(0);
    let last_insert_id = r.lenenc().unwrap_or(0);
    let status = r.u16();
    OkPacket { affected_rows, last_insert_id, status }
}

fn parse_column(packet: &[u8]) -> ColumnDef {
    let mut r = Reader::new(packet);
    r.lenenc_bytes();
    r.lenenc_bytes();
    let table = r.lenenc_str();
    r.lenenc_bytes();
    let name = r.lenenc_str();
    r.lenenc_bytes();
    r.lenenc();
    r.u16();
    let length = r.u32();
    let kind = r.u8();
    let flags = r.u16();
    let decimals = r.u8();
    ColumnDef { table, name, length, kind, flags, decimals }
}

fn is_eof(packet: &[u8]) -> bool {
    packet.first() == Some(&0xfe) && packet.len() < 9
}

fn eof_status(packet: &[u8]) -> u16 {
    let mut r = Reader::new(packet);
    r.u8();
    r.u16();
    r.u16()
}

fn scramble_native(password: &[u8], seed: &[u8]) -> Vec<u8> {
    use sha1::{Digest, Sha1};
    if password.is_empty() {
        return Vec::new();
    }
    let stage1 = Sha1::digest(password);
    let stage2 = Sha1::digest(stage1);
    let mut hasher = Sha1::new();
    hasher.update(seed);
    hasher.update(stage2);
    let mix = hasher.finalize();
    stage1.iter().zip(mix.iter()).map(|(a, b)| a ^ b).collect()
}

fn scramble_sha2(password: &[u8], seed: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    if password.is_empty() {
        return Vec::new();
    }
    let stage1 = Sha256::digest(password);
    let stage2 = Sha256::digest(stage1);
    let mut hasher = Sha256::new();
    hasher.update(stage2);
    hasher.update(seed);
    let mix = hasher.finalize();
    stage1.iter().zip(mix.iter()).map(|(a, b)| a ^ b).collect()
}

fn auth_response(plugin: &str, password: &[u8], seed: &[u8], socket: bool) -> WireResult<Vec<u8>> {
    match plugin {
        "mysql_native_password" | "" => Ok(scramble_native(password, seed)),
        "caching_sha2_password" => Ok(scramble_sha2(password, seed)),
        "mysql_clear_password" if socket => {
            let mut out = password.to_vec();
            out.push(0);
            Ok(out)
        }
        other => Err(WireError::Client(2059, format!("The server requested authentication method unknown to the client [{other}]"))),
    }
}

pub struct Target<'a> {
    pub host: &'a str,
    pub port: u16,
    pub socket: Option<&'a str>,
    pub user: &'a str,
    pub password: &'a str,
    pub database: &'a str,
    pub collation: u8,
    pub found_rows: bool,
    pub timeout: Option<Duration>,
}

fn connect_error(e: io::Error) -> WireError {
    let message = match e.kind() {
        io::ErrorKind::ConnectionRefused => "Connection refused".to_owned(),
        io::ErrorKind::NotFound => "No such file or directory".to_owned(),
        io::ErrorKind::TimedOut => "Connection timed out".to_owned(),
        io::ErrorKind::PermissionDenied => "Permission denied".to_owned(),
        _ => e.to_string(),
    };
    WireError::Client(2002, message)
}

impl Wire {
    pub fn connect(target: &Target<'_>) -> WireResult<Wire> {
        let (stream, via) = match target.socket {
            #[cfg(unix)]
            Some(path) => (Stream::Unix(UnixStream::connect(path).map_err(connect_error)?), "Localhost via UNIX socket".to_owned()),
            #[cfg(not(unix))]
            Some(_) => return Err(WireError::Client(2002, "No such file or directory".into())),
            None => {
                use std::net::ToSocketAddrs;
                let addrs: Vec<_> = (target.host, target.port)
                    .to_socket_addrs()
                    .map_err(|_| WireError::Client(2002, "php_network_getaddresses: getaddrinfo failed: Name or service not known".into()))?
                    .collect();
                let mut last = None;
                let mut stream = None;
                for addr in addrs {
                    let attempt = match target.timeout {
                        Some(t) => TcpStream::connect_timeout(&addr, t),
                        None => TcpStream::connect(addr),
                    };
                    match attempt {
                        Ok(s) => {
                            stream = Some(s);
                            break;
                        }
                        Err(e) => last = Some(e),
                    }
                }
                let stream = match stream {
                    Some(s) => s,
                    None => return Err(connect_error(last.unwrap_or_else(|| io::Error::from(io::ErrorKind::NotFound)))),
                };
                let _ = stream.set_nodelay(true);
                (Stream::Tcp(stream), format!("{} via TCP/IP", target.host))
            }
        };
        let mut wire = Wire { stream, seq: 0, status: 0, server_version: String::new(), last_insert_id: 0, affected_rows: 0, via, poisoned: false };
        wire.handshake(target)?;
        Ok(wire)
    }

    fn handshake(&mut self, target: &Target<'_>) -> WireResult<()> {
        let packet = self.read_packet()?;
        if packet.first() == Some(&0xff) {
            return Err(WireError::Server(parse_err(&packet)));
        }
        let mut r = Reader::new(&packet);
        r.u8();
        let version = String::from_utf8_lossy(r.nul_str()).into_owned();
        r.u32();
        let mut seed = r.bytes(8).to_vec();
        r.u8();
        let caps_low = u32::from(r.u16());
        r.u8();
        let status = r.u16();
        let caps_high = u32::from(r.u16());
        let server_caps = caps_low | (caps_high << 16);
        let auth_len = r.u8() as usize;
        r.bytes(10);
        let mut plugin = String::new();
        if server_caps & CLIENT_SECURE_CONNECTION != 0 {
            let n = auth_len.saturating_sub(8).max(13);
            let part = r.bytes(n);
            let part = part.strip_suffix(&[0]).unwrap_or(part);
            seed.extend_from_slice(part);
        }
        if server_caps & CLIENT_PLUGIN_AUTH != 0 && !r.done() {
            plugin = String::from_utf8_lossy(r.nul_str()).into_owned();
        }
        self.server_version = version;
        self.status = status;
        let mut caps = CLIENT_LONG_PASSWORD
            | CLIENT_LONG_FLAG
            | CLIENT_PROTOCOL_41
            | CLIENT_TRANSACTIONS
            | CLIENT_SECURE_CONNECTION
            | CLIENT_MULTI_STATEMENTS
            | CLIENT_MULTI_RESULTS
            | CLIENT_PS_MULTI_RESULTS
            | CLIENT_PLUGIN_AUTH;
        if !target.database.is_empty() {
            caps |= CLIENT_CONNECT_WITH_DB;
        }
        if target.found_rows {
            caps |= CLIENT_FOUND_ROWS;
        }
        caps &= server_caps | CLIENT_FOUND_ROWS | CLIENT_LONG_PASSWORD;
        let socket = target.socket.is_some();
        let plugin_name = if plugin.is_empty() { "mysql_native_password".to_owned() } else { plugin.clone() };
        let auth = auth_response(&plugin_name, target.password.as_bytes(), &seed, socket)?;
        let mut out = Vec::new();
        out.extend_from_slice(&caps.to_le_bytes());
        out.extend_from_slice(&(16_777_216u32).to_le_bytes());
        out.push(target.collation);
        out.extend_from_slice(&[0u8; 23]);
        out.extend_from_slice(target.user.as_bytes());
        out.push(0);
        out.push(auth.len() as u8);
        out.extend_from_slice(&auth);
        if caps & CLIENT_CONNECT_WITH_DB != 0 {
            out.extend_from_slice(target.database.as_bytes());
            out.push(0);
        }
        if caps & CLIENT_PLUGIN_AUTH != 0 {
            out.extend_from_slice(plugin_name.as_bytes());
            out.push(0);
        }
        self.write_packet(&out)?;
        let mut current_plugin = plugin_name;
        loop {
            let packet = self.read_packet()?;
            match packet.first() {
                Some(0x00) => {
                    let ok = parse_ok(&packet);
                    self.status = ok.status;
                    return Ok(());
                }
                Some(0xff) => return Err(WireError::Server(parse_err(&packet))),
                Some(0xfe) => {
                    let mut r = Reader::new(&packet);
                    r.u8();
                    current_plugin = String::from_utf8_lossy(r.nul_str()).into_owned();
                    let data = r.rest();
                    let current_seed = data.strip_suffix(&[0]).unwrap_or(data).to_vec();
                    let auth = auth_response(&current_plugin, target.password.as_bytes(), &current_seed, socket)?;
                    self.write_packet(&auth)?;
                }
                Some(0x01) if current_plugin == "caching_sha2_password" => match packet.get(1) {
                    Some(3) => continue,
                    Some(4) if socket => {
                        let mut out = target.password.as_bytes().to_vec();
                        out.push(0);
                        self.write_packet(&out)?;
                    }
                    _ => {
                        return Err(WireError::Client(
                            2061,
                            "Authentication plugin 'caching_sha2_password' reported error: Authentication requires secure connection.".into(),
                        ));
                    }
                },
                _ => return Err(WireError::Client(2027, "Malformed packet".into())),
            }
        }
    }

    fn read_packet(&mut self) -> WireResult<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            let mut header = [0u8; 4];
            self.stream.read_exact(&mut header).map_err(|e| {
                if e.kind() == io::ErrorKind::UnexpectedEof {
                    WireError::Client(2006, "MySQL server has gone away".into())
                } else {
                    WireError::Io(e)
                }
            })?;
            let len = usize::from(header[0]) | (usize::from(header[1]) << 8) | (usize::from(header[2]) << 16);
            self.seq = header[3].wrapping_add(1);
            let start = out.len();
            out.resize(start + len, 0);
            self.stream.read_exact(&mut out[start..])?;
            if len < 0xff_ffff {
                return Ok(out);
            }
        }
    }

    fn write_packet(&mut self, payload: &[u8]) -> WireResult<()> {
        let mut buf = Vec::with_capacity(payload.len() + 4);
        let mut chunks = payload.chunks(0xff_ffff).peekable();
        if payload.is_empty() {
            buf.extend_from_slice(&[0, 0, 0, self.seq]);
            self.seq = self.seq.wrapping_add(1);
        }
        while let Some(chunk) = chunks.next() {
            let len = chunk.len();
            buf.extend_from_slice(&[(len & 0xff) as u8, ((len >> 8) & 0xff) as u8, ((len >> 16) & 0xff) as u8, self.seq]);
            buf.extend_from_slice(chunk);
            self.seq = self.seq.wrapping_add(1);
            if chunks.peek().is_none() && len == 0xff_ffff {
                buf.extend_from_slice(&[0, 0, 0, self.seq]);
                self.seq = self.seq.wrapping_add(1);
            }
        }
        self.stream.write_all(&buf)?;
        Ok(())
    }

    fn command(&mut self, code: u8, body: &[u8]) -> WireResult<()> {
        if self.poisoned && code != 0x01 && code != 0x19 {
            return Err(WireError::Client(2014, OUT_OF_SYNC.into()));
        }
        self.seq = 0;
        let mut payload = Vec::with_capacity(body.len() + 1);
        payload.push(code);
        payload.extend_from_slice(body);
        self.write_packet(&payload)
    }

    fn reset_upsert(&mut self) {
        self.last_insert_id = 0;
        self.affected_rows = u64::MAX;
    }

    fn read_columns(&mut self, count: usize) -> WireResult<Vec<ColumnDef>> {
        let mut columns = Vec::with_capacity(count);
        for _ in 0..count {
            let packet = self.read_packet()?;
            columns.push(parse_column(&packet));
        }
        let eof = self.read_packet()?;
        if is_eof(&eof) {
            self.status = eof_status(&eof);
        }
        Ok(columns)
    }

    fn read_response(&mut self) -> WireResult<Response> {
        let packet = self.read_packet()?;
        match packet.first() {
            Some(0x00) => {
                let ok = parse_ok(&packet);
                self.status = ok.status;
                self.last_insert_id = ok.last_insert_id;
                self.affected_rows = ok.affected_rows;
                Ok(Response::Ok(ok))
            }
            Some(0xff) => Err(WireError::Server(parse_err(&packet))),
            Some(0xfb) => Err(WireError::Client(2068, "LOAD DATA LOCAL INFILE is forbidden, check related settings like mysqli.allow_local_infile|mysqli.local_infile_directory or PDO::MYSQL_ATTR_LOCAL_INFILE|PDO::MYSQL_ATTR_LOCAL_INFILE_DIRECTORY".into())),
            _ => {
                let count = Reader::new(&packet).lenenc().unwrap_or(0) as usize;
                let columns = self.read_columns(count)?;
                let mut rows = Vec::new();
                loop {
                    let packet = self.read_packet()?;
                    if is_eof(&packet) {
                        self.status = eof_status(&packet);
                        break;
                    }
                    if packet.first() == Some(&0xff) {
                        return Err(WireError::Server(parse_err(&packet)));
                    }
                    let mut r = Reader::new(&packet);
                    let row = (0..count).map(|_| r.lenenc_bytes().map_or(Cell::Null, |b| Cell::Bytes(b.to_vec()))).collect();
                    rows.push(row);
                }
                self.affected_rows = rows.len() as u64;
                Ok(Response::Rows(TextResult { columns, rows }))
            }
        }
    }

    pub fn more_results(&self) -> bool {
        self.status & SERVER_MORE_RESULTS_EXISTS != 0
    }

    pub fn query(&mut self, sql: &[u8]) -> WireResult<Response> {
        self.command(0x03, sql)?;
        self.reset_upsert();
        self.read_response()
    }

    pub fn next_result(&mut self) -> WireResult<Response> {
        self.reset_upsert();
        self.read_response()
    }

    pub fn drain(&mut self) -> WireResult<()> {
        while self.more_results() {
            self.next_result()?;
        }
        Ok(())
    }

    pub fn prepare(&mut self, sql: &[u8]) -> WireResult<Prepared> {
        self.command(0x16, sql)?;
        let packet = self.read_packet()?;
        if packet.first() == Some(&0xff) {
            return Err(WireError::Server(parse_err(&packet)));
        }
        let mut r = Reader::new(&packet);
        r.u8();
        let id = r.u32();
        let columns = usize::from(r.u16());
        let params = usize::from(r.u16());
        if params > 0 {
            self.read_columns(params)?;
        }
        if columns > 0 {
            self.read_columns(columns)?;
        }
        Ok(Prepared { id, params })
    }

    pub fn close_statement(&mut self, id: u32) -> WireResult<()> {
        self.command(0x19, &id.to_le_bytes())
    }

    pub fn statistics(&mut self) -> WireResult<String> {
        self.command(0x09, &[])?;
        let packet = self.read_packet()?;
        if packet.first() == Some(&0xff) {
            return Err(WireError::Server(parse_err(&packet)));
        }
        Ok(String::from_utf8_lossy(&packet).into_owned())
    }

    pub fn execute(&mut self, prepared: &Prepared, params: &[BinParam]) -> WireResult<BinaryResult> {
        let mut body = Vec::new();
        body.extend_from_slice(&prepared.id.to_le_bytes());
        body.push(0);
        body.extend_from_slice(&1u32.to_le_bytes());
        if prepared.params > 0 {
            let mut bitmap = vec![0u8; prepared.params.div_ceil(8)];
            for (i, p) in params.iter().enumerate().take(prepared.params) {
                if matches!(p, BinParam::Null) {
                    bitmap[i / 8] |= 1 << (i % 8);
                }
            }
            body.extend_from_slice(&bitmap);
            body.push(1);
            for i in 0..prepared.params {
                let kind = match params.get(i) {
                    None | Some(BinParam::Null) => TYPE_NULL,
                    Some(BinParam::Int(_)) => TYPE_LONGLONG,
                    Some(BinParam::Double(_)) => TYPE_DOUBLE,
                    Some(BinParam::Tiny(_)) => TYPE_TINY,
                    Some(BinParam::Bytes(_)) => TYPE_VAR_STRING,
                };
                body.push(kind);
                body.push(0);
            }
            for p in params.iter().take(prepared.params) {
                match p {
                    BinParam::Null => {}
                    BinParam::Int(i) => body.extend_from_slice(&i.to_le_bytes()),
                    BinParam::Double(f) => body.extend_from_slice(&f.to_le_bytes()),
                    BinParam::Tiny(b) => body.push(u8::from(*b)),
                    BinParam::Bytes(b) => {
                        put_lenenc(&mut body, b.len() as u64);
                        body.extend_from_slice(b);
                    }
                }
            }
        }
        self.command(0x17, &body)?;
        self.reset_upsert();
        let packet = self.read_packet()?;
        match packet.first() {
            Some(0x00) => {
                let ok = parse_ok(&packet);
                self.status = ok.status;
                self.last_insert_id = ok.last_insert_id;
                self.affected_rows = ok.affected_rows;
                Ok((None, Vec::new()))
            }
            Some(0xff) => Err(WireError::Server(parse_err(&packet))),
            _ => {
                let count = Reader::new(&packet).lenenc().unwrap_or(0) as usize;
                let columns = self.read_columns(count)?;
                let mut rows = Vec::new();
                loop {
                    let packet = self.read_packet()?;
                    if is_eof(&packet) {
                        self.status = eof_status(&packet);
                        break;
                    }
                    if packet.first() == Some(&0xff) {
                        return Err(WireError::Server(parse_err(&packet)));
                    }
                    rows.push(decode_binary_row(&packet, &columns));
                }
                self.affected_rows = rows.len() as u64;
                Ok((Some(columns), rows))
            }
        }
    }

    pub fn quit(&mut self) {
        let _ = self.command(0x01, &[]);
    }
}

pub type BinaryResult = (Option<Vec<ColumnDef>>, Vec<Vec<BinValue>>);

pub enum BinValue {
    Null,
    Int(i64),
    UInt(u64),
    Float(f32),
    Double(f64),
    Date(u16, u8, u8, u8, u8, u8, u32),
    Time(bool, u32, u8, u8, u8, u32),
    Bytes(Vec<u8>),
}

fn decode_binary_row(packet: &[u8], columns: &[ColumnDef]) -> Vec<BinValue> {
    let mut r = Reader::new(packet);
    r.u8();
    let bitmap = r.bytes((columns.len() + 7 + 2) / 8).to_vec();
    columns
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let bit = i + 2;
            if bitmap.get(bit / 8).is_some_and(|b| b & (1 << (bit % 8)) != 0) {
                return BinValue::Null;
            }
            let unsigned = c.flags & UNSIGNED_FLAG != 0;
            match c.kind {
                TYPE_TINY => {
                    let v = r.u8();
                    if unsigned { BinValue::Int(i64::from(v)) } else { BinValue::Int(i64::from(v as i8)) }
                }
                TYPE_SHORT | TYPE_YEAR => {
                    let v = r.u16();
                    if unsigned { BinValue::Int(i64::from(v)) } else { BinValue::Int(i64::from(v as i16)) }
                }
                TYPE_LONG | TYPE_INT24 => {
                    let v = r.u32();
                    if unsigned { BinValue::Int(i64::from(v)) } else { BinValue::Int(i64::from(v as i32)) }
                }
                TYPE_LONGLONG => {
                    let v = r.u64();
                    if unsigned { BinValue::UInt(v) } else { BinValue::Int(v as i64) }
                }
                TYPE_FLOAT => BinValue::Float(f32::from_bits(r.u32())),
                TYPE_DOUBLE => BinValue::Double(f64::from_bits(r.u64())),
                TYPE_DATE | TYPE_DATETIME | TYPE_TIMESTAMP | TYPE_NEWDATE => {
                    let len = r.u8();
                    let (mut y, mut mo, mut d, mut h, mut mi, mut s, mut us) = (0, 0, 0, 0, 0, 0, 0);
                    if len >= 4 {
                        y = r.u16();
                        mo = r.u8();
                        d = r.u8();
                    }
                    if len >= 7 {
                        h = r.u8();
                        mi = r.u8();
                        s = r.u8();
                    }
                    if len >= 11 {
                        us = r.u32();
                    }
                    BinValue::Date(y, mo, d, h, mi, s, us)
                }
                TYPE_TIME => {
                    let len = r.u8();
                    let (mut neg, mut days, mut h, mut mi, mut s, mut us) = (false, 0, 0, 0, 0, 0);
                    if len >= 8 {
                        neg = r.u8() != 0;
                        days = r.u32();
                        h = r.u8();
                        mi = r.u8();
                        s = r.u8();
                    }
                    if len >= 12 {
                        us = r.u32();
                    }
                    BinValue::Time(neg, days, h, mi, s, us)
                }
                _ => BinValue::Bytes(r.lenenc_bytes().unwrap_or_default().to_vec()),
            }
        })
        .collect()
}
