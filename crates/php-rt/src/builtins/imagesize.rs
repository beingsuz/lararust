use super::diag::warning;
use super::support::{arity, bytes, value_error};
use crate::{Array, Result, Value};

#[derive(Default)]
struct Info {
    width: u32,
    height: u32,
    kind: i64,
    bits: u32,
    channels: u32,
    mime: &'static str,
    markers: Vec<(String, Vec<u8>)>,
}

fn be16(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?)))
}

fn be32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn le16(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?)))
}

fn le32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn le24(data: &[u8], at: usize) -> Option<u32> {
    let slice = data.get(at..at + 3)?;
    Some(u32::from(slice[0]) | (u32::from(slice[1]) << 8) | (u32::from(slice[2]) << 16))
}

fn png(data: &[u8]) -> Option<Info> {
    Some(Info { width: be32(data, 16)?, height: be32(data, 20)?, bits: u32::from(*data.get(24)?), kind: 3, mime: "image/png", ..Info::default() })
}

fn gif(data: &[u8]) -> Option<Info> {
    let flags = *data.get(10)?;
    let bits = if flags & 0x80 != 0 { u32::from(flags & 7) + 1 } else { 0 };
    Some(Info { width: le16(data, 6)?, height: le16(data, 8)?, bits, channels: 3, kind: 1, mime: "image/gif", ..Info::default() })
}

fn bmp(data: &[u8]) -> Option<Info> {
    let header = le32(data, 14)?;
    let (width, height, bits) = if header == 12 {
        (le16(data, 18)?, le16(data, 20)?, le16(data, 24)?)
    } else if header >= 40 {
        let height = i32::from_le_bytes(data.get(22..26)?.try_into().ok()?);
        (le32(data, 18)?, height.unsigned_abs(), le16(data, 28)?)
    } else {
        return None;
    };
    Some(Info { width, height, bits, kind: 6, mime: "image/bmp", ..Info::default() })
}

fn psd(data: &[u8]) -> Option<Info> {
    Some(Info { width: be32(data, 18)?, height: be32(data, 14)?, kind: 5, mime: "image/psd", ..Info::default() })
}

fn ico(data: &[u8]) -> Option<Info> {
    let count = le16(data, 4)? as usize;
    let mut result = Info { kind: 17, mime: "image/vnd.microsoft.icon", ..Info::default() };
    for index in 0..count {
        let entry = data.get(6 + index * 16..6 + index * 16 + 16)?;
        let bits = u32::from(entry[6]) | (u32::from(entry[7]) << 8);
        if bits >= result.bits {
            result.width = u32::from(entry[0]);
            result.height = u32::from(entry[1]);
            result.bits = bits;
        }
    }
    if result.width == 0 {
        result.width = 256;
    }
    if result.height == 0 {
        result.height = 256;
    }
    Some(result)
}

fn webp(data: &[u8]) -> Option<Info> {
    let (width, height) = match data.get(12..16)? {
        b"VP8 " => {
            if data.get(23..26)? != [0x9d, 0x01, 0x2a] {
                return None;
            }
            (le16(data, 26)? & 0x3fff, le16(data, 28)? & 0x3fff)
        }
        b"VP8L" => {
            if *data.get(20)? != 0x2f {
                return None;
            }
            let packed = le32(data, 21)?;
            ((packed & 0x3fff) + 1, ((packed >> 14) & 0x3fff) + 1)
        }
        b"VP8X" => (le24(data, 24)? + 1, le24(data, 27)? + 1),
        _ => return None,
    };
    Some(Info { width, height, bits: 8, kind: 18, mime: "image/webp", ..Info::default() })
}

fn tiff(data: &[u8], little: bool) -> Option<Info> {
    let u16_at = |at: usize| if little { le16(data, at) } else { be16(data, at) };
    let u32_at = |at: usize| if little { le32(data, at) } else { be32(data, at) };
    let directory = u32_at(4)? as usize;
    let entries = u16_at(directory)? as usize;
    let (mut width, mut height) = (None, None);
    for index in 0..entries {
        let base = directory + 2 + index * 12;
        let (tag, kind) = (u16_at(base)?, u16_at(base + 2)?);
        let value = if kind == 3 { u16_at(base + 8)? } else { u32_at(base + 8)? };
        match tag {
            256 => width = Some(value),
            257 => height = Some(value),
            _ => {}
        }
    }
    Some(Info { width: width?, height: height?, kind: if little { 7 } else { 8 }, mime: "image/tiff", ..Info::default() })
}

fn is_sof(marker: u8) -> bool {
    matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc)
}

fn jpeg(data: &[u8], want_info: bool) -> Option<Info> {
    let mut at = 2;
    let mut found: Option<Info> = None;
    let mut markers: Vec<(String, Vec<u8>)> = Vec::new();
    loop {
        while *data.get(at)? != 0xff {
            at += 1;
        }
        while *data.get(at)? == 0xff {
            at += 1;
        }
        let marker = *data.get(at)?;
        at += 1;
        if marker == 0 || (0xd0..=0xd8).contains(&marker) || marker == 0x01 {
            continue;
        }
        if marker == 0xd9 || marker == 0xda {
            break;
        }
        let length = be16(data, at)? as usize;
        if length < 2 {
            return None;
        }
        if is_sof(marker) && found.is_none() {
            let precision = u32::from(*data.get(at + 2)?);
            let height = be16(data, at + 3)?;
            let width = be16(data, at + 5)?;
            let channels = u32::from(*data.get(at + 7)?);
            found = Some(Info { width, height, bits: precision, channels, kind: 2, mime: "image/jpeg", ..Info::default() });
            if !want_info {
                break;
            }
        } else if want_info && (0xe0..=0xef).contains(&marker) {
            let name = format!("APP{}", marker - 0xe0);
            if !markers.iter().any(|(n, _)| *n == name) {
                markers.push((name, data.get(at + 2..at + length)?.to_vec()));
            }
        }
        at += length;
    }
    let mut info = found?;
    info.markers = markers;
    Some(info)
}

fn wbmp(data: &[u8]) -> Option<Info> {
    if *data.first()? != 0 {
        return None;
    }
    let mut at = 1;
    loop {
        let byte = *data.get(at)?;
        at += 1;
        if byte & 0x80 == 0 {
            break;
        }
    }
    let mut read = || -> Option<u32> {
        let mut value = 0u32;
        loop {
            let byte = *data.get(at)?;
            at += 1;
            value = (value << 7) | u32::from(byte & 0x7f);
            if value > 2048 {
                return None;
            }
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
    };
    let width = read()?;
    let height = read()?;
    (width != 0 && height != 0).then_some(Info { width, height, kind: 15, mime: "image/vnd.wap.wbmp", ..Info::default() })
}

fn analyze(func: &str, label: &str, data: &[u8], want_info: bool) -> Result<Option<Info>> {
    let unreadable = || warning(format!("{func}(): Error reading from {label}!"));
    if data.len() < 3 {
        return Err(unreadable());
    }
    if data.starts_with(b"GIF") {
        return Ok(gif(data));
    }
    if data.starts_with(&[0xff, 0xd8, 0xff]) {
        return Ok(jpeg(data, want_info));
    }
    if data.starts_with(&[0x89, b'P', b'N']) {
        if data.len() < 8 {
            return Err(unreadable());
        }
        if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Ok(png(data));
        }
        return Err(warning(format!("{func}(): PNG file corrupted by ASCII conversion")));
    }
    if data.starts_with(b"8BPS") || data.starts_with(b"8BP") {
        return Ok(psd(data));
    }
    if data.starts_with(b"BM") {
        return Ok(bmp(data));
    }
    if data.len() < 4 {
        return Err(unreadable());
    }
    if data.starts_with(b"II*\0") {
        return Ok(tiff(data, true));
    }
    if data.starts_with(b"MM\0*") {
        return Ok(tiff(data, false));
    }
    if data.starts_with(&[0, 0, 1, 0]) {
        return Ok(ico(data));
    }
    if data.len() < 12 {
        return wbmp(data).map(Some).ok_or_else(unreadable);
    }
    if data.starts_with(b"RIFF") && &data[8..12] == b"WEBP" {
        return Ok(webp(data));
    }
    Ok(wbmp(data))
}

fn describe(info: &Info) -> Value {
    let mut out = Array::new();
    out.insert(Value::Int(0), Value::Int(i64::from(info.width)));
    out.insert(Value::Int(1), Value::Int(i64::from(info.height)));
    out.insert(Value::Int(2), Value::Int(info.kind));
    out.insert(Value::Int(3), Value::Str(format!("width=\"{}\" height=\"{}\"", info.width, info.height)));
    if info.bits != 0 {
        out.insert(Value::from("bits"), Value::Int(i64::from(info.bits)));
    }
    if info.channels != 0 {
        out.insert(Value::from("channels"), Value::Int(i64::from(info.channels)));
    }
    out.insert(Value::from("mime"), Value::from(info.mime));
    Value::from(out)
}

fn finish(func: &str, label: &str, data: &[u8], outs: &mut [Value]) -> Result<Value> {
    let found = analyze(func, label, data, true)?;
    let mut extra = Array::new();
    if let Some(info) = &found {
        for (name, payload) in &info.markers {
            extra.insert(Value::from(name.as_str()), super::util::str_value(payload.clone()));
        }
    }
    outs[0] = Value::from(extra);
    Ok(found.map_or(Value::Bool(false), |info| describe(&info)))
}

pub fn getimagesize(args: &[Value], outs: &mut [Value]) -> Result<Value> {
    let a = arity("getimagesize", args, 1, 2)?;
    let path = a.string(0, "filename")?;
    if path.is_empty() {
        return Err(value_error("Path must not be empty"));
    }
    let data = std::fs::read(&path)
        .map_err(|e| crate::fs::warning(format!("getimagesize({path}): Failed to open stream: {}", crate::fs::sys::io_text(&e))))?;
    finish("getimagesize", &path, &data, outs)
}

pub fn getimagesizefromstring(args: &[Value], outs: &mut [Value]) -> Result<Value> {
    let a = arity("getimagesizefromstring", args, 1, 2)?;
    let data = bytes(&a, 0, "string")?;
    let visible = data.iter().position(|b| *b == 0).map_or(&data[..], |end| &data[..end]);
    let label = crate::bytes::from_bytes(visible);
    finish("getimagesizefromstring", &label, &data, outs)
}
