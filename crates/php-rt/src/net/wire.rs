use std::io;

use super::conn::Conn;

pub const MAX_LINE: usize = 1 << 20;

#[derive(Debug, Clone, Default)]
pub struct Head {
    pub lines: Vec<Vec<u8>>,
    pub status: u16,
    pub minor: u8,
    pub major: u8,
    pub reason: String,
    pub headers: Vec<(String, String)>,
}

impl Head {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.headers.iter().rev().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    pub fn all(&self, name: &str) -> impl Iterator<Item = &str> {
        self.headers.iter().filter(move |(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    pub fn size(&self) -> usize {
        self.lines.iter().map(Vec::len).sum()
    }

    pub fn status_line(&self) -> &[u8] {
        self.lines.first().map(Vec::as_slice).unwrap_or_default()
    }

    pub fn content_length(&self) -> Option<u64> {
        self.get("content-length").and_then(|v| v.trim().parse().ok())
    }

    pub fn is_chunked(&self) -> bool {
        self.all("transfer-encoding").any(|v| v.to_ascii_lowercase().contains("chunked"))
    }
}

pub enum HeadError {
    Io(io::Error),
    Empty,
    Weird,
}

impl From<io::Error> for HeadError {
    fn from(e: io::Error) -> Self {
        HeadError::Io(e)
    }
}

fn trim_eol(line: &[u8]) -> &[u8] {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    line.strip_suffix(b"\r").unwrap_or(line)
}

pub fn latin(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => bytes.iter().map(|b| *b as char).collect(),
    }
}

pub fn read_head(conn: &mut Conn) -> Result<Head, HeadError> {
    let mut head = Head::default();
    let Some(first) = conn.read_line(MAX_LINE)? else {
        return Err(HeadError::Empty);
    };
    let status_text = latin(trim_eol(&first));
    let mut parts = status_text.splitn(3, ' ');
    let proto = parts.next().unwrap_or("");
    let Some(version) = proto.strip_prefix("HTTP/") else {
        return Err(HeadError::Weird);
    };
    let (major, minor) = match version.split_once('.') {
        Some((a, b)) => (a.parse().unwrap_or(1), b.parse().unwrap_or(1)),
        None => (version.parse().unwrap_or(1), 0),
    };
    let Some(status) = parts.next().and_then(|c| c.parse::<u16>().ok()) else {
        return Err(HeadError::Weird);
    };
    head.major = major;
    head.minor = minor;
    head.status = status;
    head.reason = parts.next().unwrap_or("").to_owned();
    head.lines.push(first);
    loop {
        let Some(line) = conn.read_line(MAX_LINE)? else {
            return Err(HeadError::Io(io::Error::from(io::ErrorKind::UnexpectedEof)));
        };
        let content = trim_eol(&line).to_vec();
        head.lines.push(line);
        if content.is_empty() {
            break;
        }
        if matches!(content[0], b' ' | b'\t') {
            if let Some(last) = head.headers.last_mut() {
                last.1.push(' ');
                last.1.push_str(latin(&content).trim());
            }
            continue;
        }
        let text = latin(&content);
        if let Some((name, value)) = text.split_once(':') {
            head.headers.push((name.trim().to_owned(), value.trim().to_owned()));
        }
    }
    Ok(head)
}

pub enum Framing {
    None,
    Length(u64),
    Chunked,
    Close,
}

pub fn framing(head: &Head, method: &str) -> Framing {
    if method.eq_ignore_ascii_case("HEAD") || head.status / 100 == 1 || head.status == 204 || head.status == 304 {
        return Framing::None;
    }
    if head.is_chunked() {
        return Framing::Chunked;
    }
    match head.content_length() {
        Some(n) => Framing::Length(n),
        None => Framing::Close,
    }
}

pub enum BodyError {
    Io(io::Error),
    Short(u64),
    BadChunk,
}

impl From<io::Error> for BodyError {
    fn from(e: io::Error) -> Self {
        BodyError::Io(e)
    }
}

pub struct Body {
    framing: Framing,
    chunk_left: u64,
    done: bool,
    pub trailers: Vec<Vec<u8>>,
}

impl Body {
    pub fn new(framing: Framing) -> Self {
        let done = matches!(framing, Framing::None | Framing::Length(0));
        Self { framing, chunk_left: 0, done, trailers: Vec::new() }
    }

    pub fn expected(&self) -> Option<u64> {
        match self.framing {
            Framing::Length(n) => Some(n),
            _ => None,
        }
    }

    pub fn next(&mut self, conn: &mut Conn) -> Result<Option<Vec<u8>>, BodyError> {
        if self.done {
            return Ok(None);
        }
        match &mut self.framing {
            Framing::None => Ok(None),
            Framing::Length(left) => {
                let data = conn.take((*left).min(65536) as usize)?;
                if data.is_empty() {
                    return Err(BodyError::Short(*left));
                }
                *left -= data.len() as u64;
                if *left == 0 {
                    self.done = true;
                }
                Ok(Some(data))
            }
            Framing::Close => {
                let data = conn.take(65536)?;
                if data.is_empty() {
                    self.done = true;
                    return Ok(None);
                }
                Ok(Some(data))
            }
            Framing::Chunked => {
                if self.chunk_left == 0 {
                    let Some(line) = conn.read_line(4096)? else {
                        return Err(BodyError::BadChunk);
                    };
                    let text = latin(trim_eol(&line));
                    let size_text = text.split(';').next().unwrap_or("").trim();
                    let size = u64::from_str_radix(size_text, 16).map_err(|_| BodyError::BadChunk)?;
                    if size == 0 {
                        loop {
                            match conn.read_line(MAX_LINE)? {
                                Some(l) if !trim_eol(&l).is_empty() => self.trailers.push(l),
                                _ => break,
                            }
                        }
                        self.done = true;
                        return Ok(None);
                    }
                    self.chunk_left = size;
                }
                let data = conn.take(self.chunk_left.min(65536) as usize)?;
                if data.is_empty() {
                    return Err(BodyError::BadChunk);
                }
                self.chunk_left -= data.len() as u64;
                if self.chunk_left == 0 {
                    match conn.read_line(16)? {
                        Some(l) if trim_eol(&l).is_empty() => {}
                        _ => return Err(BodyError::BadChunk),
                    }
                }
                Ok(Some(data))
            }
        }
    }
}
