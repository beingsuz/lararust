use std::io::Write;

use brotli_decompressor::DecompressorWriter;
use flate2::write::{DeflateDecoder, GzDecoder, ZlibDecoder};

pub const SUPPORTED: &str = "deflate, gzip, br";

enum Stage {
    Gzip(GzDecoder<Vec<u8>>),
    Zlib(ZlibDecoder<Vec<u8>>),
    Raw(DeflateDecoder<Vec<u8>>),
    Deflate(Vec<u8>),
    Brotli(Box<DecompressorWriter<Vec<u8>>>),
}

fn looks_like_zlib(head: &[u8]) -> bool {
    head.len() >= 2 && head[0] & 0x0f == 8 && (u16::from(head[0]) << 8 | u16::from(head[1])) % 31 == 0
}

impl Stage {
    fn new(name: &str) -> Option<Stage> {
        match name {
            "gzip" | "x-gzip" => Some(Stage::Gzip(GzDecoder::new(Vec::new()))),
            "deflate" => Some(Stage::Deflate(Vec::new())),
            "br" => Some(Stage::Brotli(Box::new(DecompressorWriter::new(Vec::new(), 4096)))),
            _ => None,
        }
    }

    fn push(&mut self, data: &[u8]) -> std::io::Result<Vec<u8>> {
        if let Stage::Deflate(pending) = self {
            pending.extend_from_slice(data);
            if pending.len() < 2 {
                return Ok(Vec::new());
            }
            let head = std::mem::take(pending);
            *self = if looks_like_zlib(&head) {
                Stage::Zlib(ZlibDecoder::new(Vec::new()))
            } else {
                Stage::Raw(DeflateDecoder::new(Vec::new()))
            };
            return self.push(&head);
        }
        match self {
            Stage::Gzip(d) => {
                d.write_all(data)?;
                Ok(std::mem::take(d.get_mut()))
            }
            Stage::Zlib(d) => {
                d.write_all(data)?;
                Ok(std::mem::take(d.get_mut()))
            }
            Stage::Raw(d) => {
                d.write_all(data)?;
                Ok(std::mem::take(d.get_mut()))
            }
            Stage::Brotli(d) => {
                d.write_all(data)?;
                Ok(std::mem::take(d.get_mut()))
            }
            Stage::Deflate(_) => Ok(Vec::new()),
        }
    }

    fn finish(self) -> std::io::Result<Vec<u8>> {
        match self {
            Stage::Gzip(d) => d.finish(),
            Stage::Zlib(d) => d.finish(),
            Stage::Raw(d) => d.finish(),
            Stage::Deflate(pending) if pending.is_empty() => Ok(Vec::new()),
            Stage::Deflate(pending) => {
                let mut d = DeflateDecoder::new(Vec::new());
                d.write_all(&pending)?;
                d.finish()
            }
            Stage::Brotli(d) => d.into_inner().map_err(|_| std::io::Error::other("brotli stream incomplete")),
        }
    }
}

pub struct Decoder {
    stages: Vec<Stage>,
}

impl Decoder {
    pub fn for_header(content_encoding: Option<&str>) -> Decoder {
        let mut stages = Vec::new();
        if let Some(value) = content_encoding {
            for name in value.split(',').map(|n| n.trim().to_ascii_lowercase()).rev() {
                if name.is_empty() || name == "identity" {
                    continue;
                }
                match Stage::new(&name) {
                    Some(stage) => stages.push(stage),
                    None => return Decoder { stages: Vec::new() },
                }
            }
        }
        Decoder { stages }
    }

    pub fn is_identity(&self) -> bool {
        self.stages.is_empty()
    }

    pub fn push(&mut self, data: &[u8]) -> std::io::Result<Vec<u8>> {
        let mut current = data.to_vec();
        for stage in &mut self.stages {
            if current.is_empty() {
                break;
            }
            current = stage.push(&current)?;
        }
        Ok(current)
    }

    pub fn finish(self) -> std::io::Result<Vec<u8>> {
        let mut carry: Vec<u8> = Vec::new();
        for mut stage in self.stages {
            let mut out = if carry.is_empty() { Vec::new() } else { stage.push(&carry)? };
            out.extend(stage.finish()?);
            carry = out;
        }
        Ok(carry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::{GzEncoder, ZlibEncoder};

    fn run(encoding: &str, data: &[u8]) -> Vec<u8> {
        let mut d = Decoder::for_header(Some(encoding));
        let mut out = Vec::new();
        for chunk in data.chunks(3) {
            out.extend(d.push(chunk).unwrap());
        }
        out.extend(d.finish().unwrap());
        out
    }

    #[test]
    fn decodes_streams() {
        let text = b"hello hello hello world".repeat(20);
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&text).unwrap();
        assert_eq!(run("gzip", &gz.finish().unwrap()), text);
        let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
        z.write_all(&text).unwrap();
        assert_eq!(run("deflate", &z.finish().unwrap()), text);
        let mut raw = flate2::write::DeflateEncoder::new(Vec::new(), Compression::default());
        raw.write_all(&text).unwrap();
        assert_eq!(run("deflate", &raw.finish().unwrap()), text);
        assert!(Decoder::for_header(Some("zstd")).is_identity());
    }
}
