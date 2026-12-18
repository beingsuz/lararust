use base64::Engine;

pub const SEQUENCE: u8 = 0x30;
pub const SET: u8 = 0x31;
pub const INTEGER: u8 = 0x02;
pub const BIT_STRING: u8 = 0x03;
pub const OCTET_STRING: u8 = 0x04;
pub const NULL: u8 = 0x05;
pub const OID: u8 = 0x06;

pub const RSA_ENCRYPTION: &str = "1.2.840.113549.1.1.1";
pub const EC_PUBLIC_KEY: &str = "1.2.840.10045.2.1";
pub const ED25519: &str = "1.3.101.112";
pub const X25519: &str = "1.3.101.110";
pub const PRIME256V1: &str = "1.2.840.10045.3.1.7";
pub const SECP384R1: &str = "1.3.132.0.34";
pub const SECP521R1: &str = "1.3.132.0.35";

#[derive(Clone, Copy, Debug)]
pub struct Tlv<'a> {
    pub tag: u8,
    pub body: &'a [u8],
    pub raw: &'a [u8],
}

pub fn read(input: &[u8]) -> Option<(Tlv<'_>, &[u8])> {
    let tag = *input.first()?;
    if tag & 0x1f == 0x1f {
        return None;
    }
    let first = *input.get(1)?;
    let (length, header) = if first < 0x80 {
        (usize::from(first), 2)
    } else {
        let count = usize::from(first & 0x7f);
        if count == 0 || count > 4 {
            return None;
        }
        let bytes = input.get(2..2 + count)?;
        if bytes[0] == 0 {
            return None;
        }
        let length = bytes.iter().fold(0usize, |acc, b| (acc << 8) | usize::from(*b));
        if length < 0x80 {
            return None;
        }
        (length, 2 + count)
    };
    let end = header.checked_add(length)?;
    let body = input.get(header..end)?;
    Some((Tlv { tag, body, raw: &input[..end] }, &input[end..]))
}

pub fn read_exact(input: &[u8]) -> Option<Tlv<'_>> {
    let (tlv, rest) = read(input)?;
    rest.is_empty().then_some(tlv)
}

pub fn children(body: &[u8]) -> Option<Vec<Tlv<'_>>> {
    let mut out = Vec::new();
    let mut rest = body;
    while !rest.is_empty() {
        let (tlv, next) = read(rest)?;
        out.push(tlv);
        rest = next;
    }
    Some(out)
}

pub fn sequence(input: &[u8]) -> Option<Vec<Tlv<'_>>> {
    let tlv = read_exact(input)?;
    (tlv.tag == SEQUENCE).then_some(())?;
    children(tlv.body)
}

pub fn uint_bytes(tlv: &Tlv<'_>) -> Option<Vec<u8>> {
    (tlv.tag == INTEGER && !tlv.body.is_empty() && tlv.body[0] & 0x80 == 0).then_some(())?;
    Some(strip_zeros(tlv.body).to_vec())
}

pub fn small_int(tlv: &Tlv<'_>) -> Option<i64> {
    (tlv.tag == INTEGER && !tlv.body.is_empty() && tlv.body.len() <= 8).then_some(())?;
    let negative = tlv.body[0] & 0x80 != 0;
    let start = if negative { -1i64 } else { 0 };
    Some(tlv.body.iter().fold(start, |acc, b| (acc << 8) | i64::from(*b)))
}

pub fn strip_zeros(bytes: &[u8]) -> &[u8] {
    let start = bytes.iter().position(|b| *b != 0).unwrap_or(bytes.len());
    &bytes[start..]
}

pub fn left_pad(bytes: &[u8], width: usize) -> Vec<u8> {
    let bytes = strip_zeros(bytes);
    if bytes.len() >= width {
        return bytes.to_vec();
    }
    let mut out = vec![0u8; width - bytes.len()];
    out.extend_from_slice(bytes);
    out
}

pub fn bit_string_bytes(tlv: &Tlv<'_>) -> Option<Vec<u8>> {
    (tlv.tag == BIT_STRING && tlv.body.first() == Some(&0)).then(|| tlv.body[1..].to_vec())
}

pub fn oid_text(tlv: &Tlv<'_>) -> Option<String> {
    (tlv.tag == OID && !tlv.body.is_empty()).then_some(())?;
    oid_from_body(tlv.body)
}

pub fn oid_from_body(body: &[u8]) -> Option<String> {
    let mut parts: Vec<u128> = Vec::new();
    let mut value: u128 = 0;
    for (i, b) in body.iter().enumerate() {
        value = value.checked_mul(128)? | u128::from(b & 0x7f);
        if b & 0x80 == 0 {
            if parts.is_empty() {
                let (first, second) = if value < 40 {
                    (0, value)
                } else if value < 80 {
                    (1, value - 40)
                } else {
                    (2, value - 80)
                };
                parts.push(first);
                parts.push(second);
            } else {
                parts.push(value);
            }
            value = 0;
        } else if i + 1 == body.len() {
            return None;
        }
    }
    Some(parts.iter().map(u128::to_string).collect::<Vec<_>>().join("."))
}

pub fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let n = body.len();
    if n < 0x80 {
        out.push(n as u8);
    } else {
        let bytes: Vec<u8> = n.to_be_bytes().iter().copied().skip_while(|b| *b == 0).collect();
        out.push(0x80 | bytes.len() as u8);
        out.extend_from_slice(&bytes);
    }
    out.extend_from_slice(body);
    out
}

pub fn seq(parts: &[&[u8]]) -> Vec<u8> {
    tlv(SEQUENCE, &parts.concat())
}

pub fn uint(bytes: &[u8]) -> Vec<u8> {
    let trimmed = strip_zeros(bytes);
    let mut body = Vec::with_capacity(trimmed.len() + 1);
    if trimmed.is_empty() || trimmed[0] & 0x80 != 0 {
        body.push(0);
    }
    body.extend_from_slice(trimmed);
    tlv(INTEGER, &body)
}

pub fn small_uint(value: u64) -> Vec<u8> {
    uint(&value.to_be_bytes())
}

pub fn oid(dotted: &str) -> Vec<u8> {
    let parts: Vec<u128> = dotted.split('.').filter_map(|p| p.parse().ok()).collect();
    let mut body = Vec::new();
    if parts.len() >= 2 {
        encode_base128(&mut body, parts[0] * 40 + parts[1]);
        for part in &parts[2..] {
            encode_base128(&mut body, *part);
        }
    }
    tlv(OID, &body)
}

fn encode_base128(out: &mut Vec<u8>, mut value: u128) {
    let mut chunk = vec![(value & 0x7f) as u8];
    value >>= 7;
    while value > 0 {
        chunk.push(0x80 | (value & 0x7f) as u8);
        value >>= 7;
    }
    chunk.reverse();
    out.extend_from_slice(&chunk);
}

pub fn octets(bytes: &[u8]) -> Vec<u8> {
    tlv(OCTET_STRING, bytes)
}

pub fn bits(bytes: &[u8]) -> Vec<u8> {
    let mut body = vec![0];
    body.extend_from_slice(bytes);
    tlv(BIT_STRING, &body)
}

pub fn null() -> Vec<u8> {
    vec![NULL, 0]
}

pub struct PemBlock {
    pub label: String,
    pub headers: Vec<(String, String)>,
    pub der: Vec<u8>,
}

pub fn pem_encode(label: &str, der: &[u8]) -> String {
    let encoded = base64::engine::general_purpose::STANDARD.encode(der);
    let mut out = format!("-----BEGIN {label}-----\n");
    for line in encoded.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(line).unwrap_or_default());
        out.push('\n');
    }
    out.push_str(&format!("-----END {label}-----\n"));
    out
}

pub fn pem_blocks(input: &[u8]) -> Vec<PemBlock> {
    let text = String::from_utf8_lossy(input);
    let mut blocks = Vec::new();
    let mut rest: &str = &text;
    while let Some(start) = rest.find("-----BEGIN ") {
        let after = &rest[start + 11..];
        let Some(close) = after.find("-----") else { break };
        let label = after[..close].to_owned();
        let body_start = &after[close + 5..];
        let end_marker = format!("-----END {label}-----");
        let Some(end) = body_start.find(&end_marker) else {
            rest = body_start;
            continue;
        };
        if let Some(block) = parse_pem_body(&label, &body_start[..end]) {
            blocks.push(block);
        }
        rest = &body_start[end + end_marker.len()..];
    }
    blocks
}

fn parse_pem_body(label: &str, body: &str) -> Option<PemBlock> {
    let mut headers = Vec::new();
    let mut data = String::new();
    for line in body.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_owned(), value.trim().to_owned()));
            continue;
        }
        data.push_str(line);
    }
    let der = base64::engine::general_purpose::STANDARD.decode(data.as_bytes()).ok()?;
    Some(PemBlock { label: label.to_owned(), headers, der })
}
