use std::collections::hash_map::RandomState;
use std::fs::File;
use std::hash::{BuildHasher, Hasher};
use std::io::Read;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

pub use php_rt::builtins::random::set_deterministic;

fn deterministic_next() -> Option<i64> {
    php_rt::builtins::random::deterministic_next()
}

pub fn random_bytes(count: usize) -> Vec<u8> {
    if php_rt::builtins::random::is_deterministic() {
        return (0..count).map(|_| ((deterministic_next().unwrap_or(0) >> 16) & 0xff) as u8).collect();
    }
    let mut buffer = vec![0u8; count];
    let filled = File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut buffer)).is_ok();
    if !filled {
        fallback_fill(&mut buffer);
    }
    buffer
}

fn fallback_fill(buffer: &mut [u8]) {
    for chunk in buffer.chunks_mut(8) {
        let word = RandomState::new().build_hasher().finish().to_le_bytes();
        chunk.copy_from_slice(&word[..chunk.len()]);
    }
}

pub fn random_int(max_inclusive: usize) -> usize {
    if let Some(next) = deterministic_next() {
        return (next as u64 % (max_inclusive as u64 + 1)) as usize;
    }
    let bytes = random_bytes(8);
    let word = u64::from_le_bytes(bytes.try_into().expect("eight bytes"));
    (word % (max_inclusive as u64 + 1)) as usize
}

pub fn random_string(length: usize) -> String {
    let mut out = String::new();
    while out.len() < length {
        let size = length - out.len();
        let bytes = random_bytes(size.div_ceil(3) * 3);
        let encoded: String = STANDARD.encode(bytes).chars().filter(|c| !matches!(c, '/' | '+' | '=')).collect();
        out.extend(encoded.chars().take(size));
    }
    out
}

pub fn shuffle<T>(items: &mut [T]) {
    for i in (1..items.len()).rev() {
        items.swap(i, random_int(i));
    }
}

pub fn uuid_v4() -> String {
    let mut b = random_bytes(16);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

pub fn ulid(now_millis: u64) -> String {
    const ALPHABET: &[u8] = b"0123456789abcdefghjkmnpqrstvwxyz";
    let random = random_bytes(10).iter().fold(0u128, |acc, byte| (acc << 8) | u128::from(*byte));
    let combined = ((u128::from(now_millis) & 0xFFFF_FFFF_FFFF) << 80) | random;
    (0..26).rev().map(|i| ALPHABET[((combined >> (i * 5)) & 31) as usize] as char).collect()
}

pub fn pick_keys(count: usize, requested: usize) -> Vec<usize> {
    if requested == 1 {
        return vec![random_int(count - 1)];
    }
    let mut indexes: Vec<usize> = (0..count).collect();
    shuffle(&mut indexes);
    indexes.truncate(requested);
    indexes.sort_unstable();
    indexes
}
