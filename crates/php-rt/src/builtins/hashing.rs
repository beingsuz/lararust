use std::sync::Mutex;

use md4::Md4;
use md5::{Digest, Md5};
use ripemd::{Ripemd128, Ripemd160, Ripemd256, Ripemd320};
use sha1::Sha1;
use sha2::{Sha224, Sha256, Sha384, Sha512, Sha512_224, Sha512_256};
use sha3::{Sha3_224, Sha3_256, Sha3_384, Sha3_512};
use whirlpool::Whirlpool;

use super::args::Args;
use super::encoding::digest_output;
use crate::{Array, BoxFuture, Error, Object, ObjectRef, Result, Value};

const CRYPTOGRAPHIC: &[&str] = &[
    "md4", "md5", "sha1", "sha224", "sha256", "sha384", "sha512/224", "sha512/256", "sha512", "sha3-224", "sha3-256", "sha3-384", "sha3-512",
    "ripemd128", "ripemd160", "ripemd256", "ripemd320", "whirlpool",
];

const CHECKSUMS: &[&str] = &[
    "adler32", "crc32", "crc32b", "crc32c", "fnv132", "fnv1a32", "fnv164", "fnv1a64", "joaat", "murmur3a", "murmur3c", "murmur3f", "xxh32", "xxh64",
    "xxh3", "xxh128",
];

pub const HASH_HMAC: i64 = 1;

fn one_shot<D: Digest>(data: &[u8]) -> Vec<u8> {
    D::digest(data).to_vec()
}

const fn crc_table(polynomial: u32, reflected: bool) -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut value = if reflected { i as u32 } else { (i as u32) << 24 };
        let mut bit = 0;
        while bit < 8 {
            value = if reflected {
                if value & 1 == 1 { (value >> 1) ^ polynomial } else { value >> 1 }
            } else if value & 0x8000_0000 != 0 {
                (value << 1) ^ polynomial
            } else {
                value << 1
            };
            bit += 1;
        }
        table[i] = value;
        i += 1;
    }
    table
}

const CRC32_BZIP2: [u32; 256] = crc_table(0x04C1_1DB7, false);
const CRC32_ZLIB: [u32; 256] = crc_table(0xEDB8_8320, true);
const CRC32_CASTAGNOLI: [u32; 256] = crc_table(0x82F6_3B78, true);

fn crc_reflected(table: &[u32; 256], data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in data {
        crc = (crc >> 8) ^ table[((crc ^ u32::from(*byte)) & 0xff) as usize];
    }
    !crc
}

fn crc_bzip2(data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in data {
        crc = (crc << 8) ^ CRC32_BZIP2[(((crc >> 24) ^ u32::from(*byte)) & 0xff) as usize];
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for byte in data {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn fnv32(data: &[u8], alternate: bool) -> u32 {
    let mut hash = 0x811c_9dc5u32;
    for byte in data {
        if alternate {
            hash ^= u32::from(*byte);
            hash = hash.wrapping_mul(0x0100_0193);
        } else {
            hash = hash.wrapping_mul(0x0100_0193);
            hash ^= u32::from(*byte);
        }
    }
    hash
}

fn fnv64(data: &[u8], alternate: bool) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in data {
        if alternate {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        } else {
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            hash ^= u64::from(*byte);
        }
    }
    hash
}

fn joaat(data: &[u8]) -> u32 {
    let mut hash = 0u32;
    for byte in data {
        hash = hash.wrapping_add(u32::from(*byte));
        hash = hash.wrapping_add(hash << 10);
        hash ^= hash >> 6;
    }
    hash = hash.wrapping_add(hash << 3);
    hash ^= hash >> 11;
    hash.wrapping_add(hash << 15)
}

fn fmix32(mut h: u32) -> u32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^ (h >> 16)
}

fn fmix64(mut k: u64) -> u64 {
    k ^= k >> 33;
    k = k.wrapping_mul(0xff51_afd7_ed55_8ccd);
    k ^= k >> 33;
    k = k.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    k ^ (k >> 33)
}

fn le32(bytes: &[u8]) -> u32 {
    let mut word = [0u8; 4];
    word[..bytes.len()].copy_from_slice(bytes);
    u32::from_le_bytes(word)
}

fn le64(bytes: &[u8]) -> u64 {
    let mut word = [0u8; 8];
    word[..bytes.len()].copy_from_slice(bytes);
    u64::from_le_bytes(word)
}

fn murmur3a(data: &[u8], seed: u32) -> u32 {
    let (c1, c2) = (0xcc9e_2d51u32, 0x1b87_3593u32);
    let mut h = seed;
    let mut blocks = data.chunks_exact(4);
    for block in &mut blocks {
        let k = le32(block).wrapping_mul(c1).rotate_left(15).wrapping_mul(c2);
        h ^= k;
        h = h.rotate_left(13).wrapping_mul(5).wrapping_add(0xe654_6b64);
    }
    let tail = blocks.remainder();
    if !tail.is_empty() {
        h ^= le32(tail).wrapping_mul(c1).rotate_left(15).wrapping_mul(c2);
    }
    fmix32(h ^ data.len() as u32)
}

fn murmur3c(data: &[u8], seed: u32) -> [u32; 4] {
    let (c1, c2, c3, c4) = (0x239b_961bu32, 0xab0e_9789u32, 0x38b3_4ae5u32, 0xa1e3_8b93u32);
    let mut h = [seed; 4];
    let mut blocks = data.chunks_exact(16);
    for block in &mut blocks {
        let k1 = le32(&block[0..4]).wrapping_mul(c1).rotate_left(15).wrapping_mul(c2);
        let k2 = le32(&block[4..8]).wrapping_mul(c2).rotate_left(16).wrapping_mul(c3);
        let k3 = le32(&block[8..12]).wrapping_mul(c3).rotate_left(17).wrapping_mul(c4);
        let k4 = le32(&block[12..16]).wrapping_mul(c4).rotate_left(18).wrapping_mul(c1);
        h[0] ^= k1;
        h[0] = h[0].rotate_left(19).wrapping_add(h[1]).wrapping_mul(5).wrapping_add(0x561c_cd1b);
        h[1] ^= k2;
        h[1] = h[1].rotate_left(17).wrapping_add(h[2]).wrapping_mul(5).wrapping_add(0x0bca_a747);
        h[2] ^= k3;
        h[2] = h[2].rotate_left(15).wrapping_add(h[3]).wrapping_mul(5).wrapping_add(0x96cd_1c35);
        h[3] ^= k4;
        h[3] = h[3].rotate_left(13).wrapping_add(h[0]).wrapping_mul(5).wrapping_add(0x32ac_3b17);
    }
    let tail = blocks.remainder();
    if tail.len() > 12 {
        h[3] ^= le32(&tail[12..]).wrapping_mul(c4).rotate_left(18).wrapping_mul(c1);
    }
    if tail.len() > 8 {
        h[2] ^= le32(&tail[8..tail.len().min(12)]).wrapping_mul(c3).rotate_left(17).wrapping_mul(c4);
    }
    if tail.len() > 4 {
        h[1] ^= le32(&tail[4..tail.len().min(8)]).wrapping_mul(c2).rotate_left(16).wrapping_mul(c3);
    }
    if !tail.is_empty() {
        h[0] ^= le32(&tail[..tail.len().min(4)]).wrapping_mul(c1).rotate_left(15).wrapping_mul(c2);
    }
    let length = data.len() as u32;
    h.iter_mut().for_each(|x| *x ^= length);
    h[0] = h[0].wrapping_add(h[1]).wrapping_add(h[2]).wrapping_add(h[3]);
    h[1] = h[1].wrapping_add(h[0]);
    h[2] = h[2].wrapping_add(h[0]);
    h[3] = h[3].wrapping_add(h[0]);
    h = h.map(fmix32);
    h[0] = h[0].wrapping_add(h[1]).wrapping_add(h[2]).wrapping_add(h[3]);
    h[1] = h[1].wrapping_add(h[0]);
    h[2] = h[2].wrapping_add(h[0]);
    h[3] = h[3].wrapping_add(h[0]);
    h
}

fn murmur3f(data: &[u8], seed: u64) -> [u64; 2] {
    let (c1, c2) = (0x87c3_7b91_1142_53d5u64, 0x4cf5_ad43_2745_937fu64);
    let (mut h1, mut h2) = (seed, seed);
    let mut blocks = data.chunks_exact(16);
    for block in &mut blocks {
        let k1 = le64(&block[..8]).wrapping_mul(c1).rotate_left(31).wrapping_mul(c2);
        let k2 = le64(&block[8..]).wrapping_mul(c2).rotate_left(33).wrapping_mul(c1);
        h1 ^= k1;
        h1 = h1.rotate_left(27).wrapping_add(h2).wrapping_mul(5).wrapping_add(0x52dc_e729);
        h2 ^= k2;
        h2 = h2.rotate_left(31).wrapping_add(h1).wrapping_mul(5).wrapping_add(0x3849_5ab5);
    }
    let tail = blocks.remainder();
    if tail.len() > 8 {
        h2 ^= le64(&tail[8..]).wrapping_mul(c2).rotate_left(33).wrapping_mul(c1);
    }
    if !tail.is_empty() {
        h1 ^= le64(&tail[..tail.len().min(8)]).wrapping_mul(c1).rotate_left(31).wrapping_mul(c2);
    }
    let length = data.len() as u64;
    h1 ^= length;
    h2 ^= length;
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);
    h1 = fmix64(h1);
    h2 = fmix64(h2);
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);
    [h1, h2]
}

pub fn normalize(algorithm: &str) -> String {
    algorithm.to_ascii_lowercase()
}

pub fn is_cryptographic(algorithm: &str) -> bool {
    CRYPTOGRAPHIC.contains(&normalize(algorithm).as_str())
}

pub fn is_supported(algorithm: &str) -> bool {
    let name = normalize(algorithm);
    CRYPTOGRAPHIC.contains(&name.as_str()) || CHECKSUMS.contains(&name.as_str())
}

pub fn all_algorithms() -> Vec<&'static str> {
    CRYPTOGRAPHIC.iter().chain(CHECKSUMS).copied().collect()
}

pub fn block_size(algorithm: &str) -> Option<usize> {
    Some(match normalize(algorithm).as_str() {
        "md4" | "md5" | "sha1" | "sha224" | "sha256" | "ripemd128" | "ripemd160" | "ripemd256" | "ripemd320" | "whirlpool" => 64,
        "sha384" | "sha512/224" | "sha512/256" | "sha512" => 128,
        "sha3-224" => 144,
        "sha3-256" => 136,
        "sha3-384" => 104,
        "sha3-512" => 72,
        _ => return None,
    })
}

pub fn digest(algorithm: &str, data: &[u8], seed: Option<i64>) -> Option<Vec<u8>> {
    let seed = seed.unwrap_or(0);
    Some(match normalize(algorithm).as_str() {
        "md4" => one_shot::<Md4>(data),
        "md5" => one_shot::<Md5>(data),
        "sha1" => one_shot::<Sha1>(data),
        "sha224" => one_shot::<Sha224>(data),
        "sha256" => one_shot::<Sha256>(data),
        "sha384" => one_shot::<Sha384>(data),
        "sha512/224" => one_shot::<Sha512_224>(data),
        "sha512/256" => one_shot::<Sha512_256>(data),
        "sha512" => one_shot::<Sha512>(data),
        "sha3-224" => one_shot::<Sha3_224>(data),
        "sha3-256" => one_shot::<Sha3_256>(data),
        "sha3-384" => one_shot::<Sha3_384>(data),
        "sha3-512" => one_shot::<Sha3_512>(data),
        "ripemd128" => one_shot::<Ripemd128>(data),
        "ripemd160" => one_shot::<Ripemd160>(data),
        "ripemd256" => one_shot::<Ripemd256>(data),
        "ripemd320" => one_shot::<Ripemd320>(data),
        "whirlpool" => one_shot::<Whirlpool>(data),
        "adler32" => adler32(data).to_be_bytes().to_vec(),
        "crc32" => crc_bzip2(data).to_le_bytes().to_vec(),
        "crc32b" => crc_reflected(&CRC32_ZLIB, data).to_be_bytes().to_vec(),
        "crc32c" => crc_reflected(&CRC32_CASTAGNOLI, data).to_be_bytes().to_vec(),
        "fnv132" => fnv32(data, false).to_be_bytes().to_vec(),
        "fnv1a32" => fnv32(data, true).to_be_bytes().to_vec(),
        "fnv164" => fnv64(data, false).to_be_bytes().to_vec(),
        "fnv1a64" => fnv64(data, true).to_be_bytes().to_vec(),
        "joaat" => joaat(data).to_be_bytes().to_vec(),
        "murmur3a" => murmur3a(data, seed as u32).to_be_bytes().to_vec(),
        "murmur3c" => murmur3c(data, seed as u32).iter().flat_map(|w| w.to_be_bytes()).collect(),
        "murmur3f" => murmur3f(data, seed as u64).iter().flat_map(|w| w.to_be_bytes()).collect(),
        "xxh32" => xxhash_rust::xxh32::xxh32(data, seed as u32).to_be_bytes().to_vec(),
        "xxh64" => xxhash_rust::xxh64::xxh64(data, seed as u64).to_be_bytes().to_vec(),
        "xxh3" => xxhash_rust::xxh3::xxh3_64_with_seed(data, seed as u64).to_be_bytes().to_vec(),
        "xxh128" => xxhash_rust::xxh3::xxh3_128_with_seed(data, seed as u64).to_be_bytes().to_vec(),
        _ => return None,
    })
}

pub fn hmac(algorithm: &str, key: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    let block = block_size(algorithm)?;
    let mut padded = if key.len() > block { digest(algorithm, key, None)? } else { key.to_vec() };
    padded.resize(block, 0);
    let mut inner: Vec<u8> = padded.iter().map(|b| b ^ 0x36).collect();
    inner.extend_from_slice(data);
    let inner_digest = digest(algorithm, &inner, None)?;
    let mut outer: Vec<u8> = padded.iter().map(|b| b ^ 0x5c).collect();
    outer.extend_from_slice(&inner_digest);
    digest(algorithm, &outer, None)
}

fn seed_option(a: &Args, at: usize) -> Option<i64> {
    match a.get(at) {
        Some(Value::Array(options)) => options.get(&Value::from("seed")).map(Value::to_int),
        _ => None,
    }
}

pub fn seed_of(args: &[Value], at: usize) -> Option<i64> {
    seed_option(&Args::new("hash", args), at)
}

fn invalid_algorithm(func: &str, cryptographic: bool) -> Error {
    let kind = if cryptographic { "cryptographic hashing" } else { "hashing" };
    Error::of("ValueError", format!("{func}(): Argument #1 ($algo) must be a valid {kind} algorithm"))
}

fn finished_error(func: &str) -> Error {
    Error::type_error(format!("{func}(): Argument #1 ($context) must be a valid, non-finalized HashContext"))
}

struct State {
    algorithm: String,
    key: Option<Vec<u8>>,
    seed: Option<i64>,
    data: Vec<u8>,
}

impl State {
    fn finish(&self) -> Vec<u8> {
        match &self.key {
            Some(key) => hmac(&self.algorithm, key, &self.data).unwrap_or_default(),
            None => digest(&self.algorithm, &self.data, self.seed).unwrap_or_default(),
        }
    }
}

struct HashContext {
    state: Mutex<Option<State>>,
}

impl Object for HashContext {
    fn class(&self) -> &str {
        "HashContext"
    }

    fn to_array(&self) -> Option<Value> {
        Some(Value::from(Array::new()))
    }

    fn clone_object(&self) -> Option<Value> {
        let copy = self.state.lock().expect("hash").as_ref().map(|s| State {
            algorithm: s.algorithm.clone(),
            key: s.key.clone(),
            seed: s.seed,
            data: s.data.clone(),
        });
        Some(Value::Object(ObjectRef::new(HashContext { state: Mutex::new(copy) })))
    }

    fn call<'a>(&'a self, method: &'a str, _args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move { Err(Error::of("Error", format!("Call to undefined method HashContext::{method}()"))) })
    }
}

fn context_arg<'a>(func: &str, args: &'a [Value]) -> Result<&'a ObjectRef> {
    match args.first() {
        Some(Value::Object(o)) if o.class() == "HashContext" => Ok(o),
        other => Err(Error::type_error(format!(
            "{func}(): Argument #1 ($context) must be of type HashContext, {} given",
            other.map(super::args::given_name).unwrap_or_else(|| "null".into())
        ))),
    }
}

fn with_state<R>(func: &str, args: &[Value], f: impl FnOnce(&mut State) -> R) -> Result<R> {
    let object = context_arg(func, args)?;
    let context = downcast(object).ok_or_else(|| finished_error(func))?;
    let mut guard = context.state.lock().expect("hash");
    let state = guard.as_mut().ok_or_else(|| finished_error(func))?;
    Ok(f(state))
}

fn downcast(object: &ObjectRef) -> Option<&HashContext> {
    let pointer = std::sync::Arc::as_ptr(&object.0).cast::<HashContext>();
    // SAFETY: the class name check above guarantees the concrete type is HashContext.
    (object.class() == "HashContext").then(|| unsafe { &*pointer })
}

pub fn hash_init(args: &[Value]) -> Result<Value> {
    let a = Args::new("hash_init", args);
    if args.is_empty() {
        return Err(Error::of("ArgumentCountError", "hash_init() expects at least 1 argument, 0 given"));
    }
    let algorithm = normalize(&a.string(0, "algo")?);
    if !is_supported(&algorithm) {
        return Err(invalid_algorithm("hash_init", false));
    }
    let flags = a.int_or(1, "flags", 0)?;
    let key = a.bytes_or(2, "key", "")?;
    let hmac_requested = flags & HASH_HMAC != 0;
    if hmac_requested {
        if !is_cryptographic(&algorithm) {
            return Err(Error::of("ValueError", "hash_init(): Argument #1 ($algo) must be a cryptographic hashing algorithm if HMAC is requested"));
        }
        if key.is_empty() {
            return Err(Error::of("ValueError", "hash_init(): Argument #3 ($key) must not be empty when HMAC is requested"));
        }
    }
    let state = State { algorithm, key: hmac_requested.then_some(key), seed: seed_option(&a, 3), data: Vec::new() };
    Ok(Value::Object(ObjectRef::new(HashContext { state: Mutex::new(Some(state)) })))
}

pub fn hash_update(args: &[Value]) -> Result<Value> {
    let a = Args::new("hash_update", args);
    context_arg("hash_update", args)?;
    let data = a.bytes(1, "data")?;
    with_state("hash_update", args, |state| state.data.extend_from_slice(&data))?;
    Ok(Value::Bool(true))
}

pub fn hash_update_file(args: &[Value]) -> Result<Value> {
    let a = Args::new("hash_update_file", args);
    context_arg("hash_update_file", args)?;
    let path = a.string(1, "filename")?;
    let data = match std::fs::read(&path) {
        Ok(data) => data,
        Err(e) => {
            return Err(crate::fs::warning(format!("hash_update_file({path}): Failed to open stream: {}", crate::fs::sys::io_text(&e))));
        }
    };
    with_state("hash_update_file", args, |state| state.data.extend_from_slice(&data))?;
    Ok(Value::Bool(true))
}

pub fn hash_update_stream(args: &[Value]) -> Result<Value> {
    let a = super::support::arity("hash_update_stream", args, 2, 3)?;
    context_arg("hash_update_stream", args)?;
    let handle = match args.get(1) {
        Some(v) if crate::fs::stream::resource_kind(v).is_some() => {
            if !crate::fs::stream::is_open(v) {
                return Err(Error::type_error("hash_update_stream(): supplied resource is not a valid stream resource"));
            }
            v.clone()
        }
        _ => return Err(a.mismatch(1, "stream", "resource")),
    };
    let length = a.int_or(2, "length", -1)?;
    let mut remaining = if length < 0 { usize::MAX } else { length as usize };
    let mut total = 0usize;
    while remaining > 0 {
        let want = remaining.min(8192);
        let chunk = crate::fs::stream::with(&handle, |s| s.read(want)).and_then(Result::ok).unwrap_or_default();
        if chunk.is_empty() {
            break;
        }
        with_state("hash_update_stream", args, |state| state.data.extend_from_slice(&chunk))?;
        total += chunk.len();
        remaining = remaining.saturating_sub(chunk.len());
    }
    Ok(Value::Int(total as i64))
}

pub fn hash_final(args: &[Value]) -> Result<Value> {
    let a = Args::new("hash_final", args);
    let object = context_arg("hash_final", args)?;
    let binary = a.bool_or(1, "binary", false)?;
    let context = downcast(object).ok_or_else(|| finished_error("hash_final"))?;
    let state = context.state.lock().expect("hash").take().ok_or_else(|| finished_error("hash_final"))?;
    Ok(digest_output(state.finish(), binary))
}

pub fn hash_copy(args: &[Value]) -> Result<Value> {
    let object = context_arg("hash_copy", args)?;
    let context = downcast(object).ok_or_else(|| finished_error("hash_copy"))?;
    if context.state.lock().expect("hash").is_none() {
        return Err(finished_error("hash_copy"));
    }
    context.clone_object().ok_or_else(|| finished_error("hash_copy"))
}

pub fn hash_algos(_: &[Value]) -> Result<Value> {
    Ok(Value::from(all_algorithms()))
}

pub fn hash_hmac_algos(_: &[Value]) -> Result<Value> {
    Ok(Value::from(CRYPTOGRAPHIC.to_vec()))
}

pub fn hash_hmac_file(args: &[Value]) -> Result<Value> {
    let a = Args::new("hash_hmac_file", args);
    let algorithm = a.string(0, "algo")?;
    if !is_cryptographic(&algorithm) {
        return Err(invalid_algorithm("hash_hmac_file", true));
    }
    let path = a.string(1, "filename")?;
    let key = a.bytes(2, "key")?;
    let data = match std::fs::read(&path) {
        Ok(data) => data,
        Err(e) => {
            return Err(crate::fs::warning(format!("hash_hmac_file({path}): Failed to open stream: {}", crate::fs::sys::io_text(&e))));
        }
    };
    let bytes = hmac(&algorithm, &key, &data).unwrap_or_default();
    Ok(digest_output(bytes, a.bool_or(3, "binary", false)?))
}

pub fn hash_pbkdf2(args: &[Value]) -> Result<Value> {
    let a = Args::new("hash_pbkdf2", args);
    if args.len() < 4 {
        return Err(Error::of("ArgumentCountError", format!("hash_pbkdf2() expects at least 4 arguments, {} given", args.len())));
    }
    let algorithm = a.string(0, "algo")?;
    if !is_cryptographic(&algorithm) {
        return Err(invalid_algorithm("hash_pbkdf2", true));
    }
    let password = a.bytes(1, "password")?;
    let salt = a.bytes(2, "salt")?;
    let iterations = a.int(3, "iterations")?;
    let length = a.int_or(4, "length", 0)?;
    let raw = a.bool_or(5, "binary", false)?;
    if iterations <= 0 {
        return Err(Error::of("ValueError", "hash_pbkdf2(): Argument #4 ($iterations) must be greater than 0"));
    }
    if length < 0 {
        return Err(Error::of("ValueError", "hash_pbkdf2(): Argument #5 ($length) must be greater than or equal to 0"));
    }
    let size = digest(&algorithm, b"", None).map_or(0, |d| d.len());
    let mut length = length as usize;
    if length == 0 {
        length = if raw { size } else { size * 2 };
    }
    let wanted = if raw { length } else { length.div_ceil(2) };
    let mut derived = Vec::with_capacity(wanted + size);
    let mut block = 1u32;
    while derived.len() < wanted {
        let mut message = salt.clone();
        message.extend_from_slice(&block.to_be_bytes());
        let mut u = hmac(&algorithm, &password, &message).unwrap_or_default();
        let mut total = u.clone();
        for _ in 1..iterations {
            u = hmac(&algorithm, &password, &u).unwrap_or_default();
            total.iter_mut().zip(&u).for_each(|(t, x)| *t ^= x);
        }
        derived.extend_from_slice(&total);
        block += 1;
    }
    derived.truncate(wanted);
    if raw {
        return Ok(super::util::str_value(derived));
    }
    let mut text: String = derived.iter().map(|b| format!("{b:02x}")).collect();
    text.truncate(length);
    Ok(Value::Str(text))
}

pub fn hash_hkdf(args: &[Value]) -> Result<Value> {
    let a = Args::new("hash_hkdf", args);
    if args.len() < 2 {
        return Err(Error::of("ArgumentCountError", format!("hash_hkdf() expects at least 2 arguments, {} given", args.len())));
    }
    let algorithm = a.string(0, "algo")?;
    if !is_cryptographic(&algorithm) {
        return Err(invalid_algorithm("hash_hkdf", true));
    }
    let key = a.bytes(1, "key")?;
    if key.is_empty() {
        return Err(Error::of("ValueError", "hash_hkdf(): Argument #2 ($key) must not be empty"));
    }
    let length = a.int_or(2, "length", 0)?;
    let info = a.bytes_or(3, "info", "")?;
    let salt = a.bytes_or(4, "salt", "")?;
    let size = digest(&algorithm, b"", None).map_or(0, |d| d.len());
    if length < 0 {
        return Err(Error::of("ValueError", "hash_hkdf(): Argument #3 ($length) must be greater than or equal to 0"));
    }
    if length as usize > size * 255 {
        return Err(Error::of("ValueError", format!("hash_hkdf(): Argument #3 ($length) must be less than or equal to {}", size * 255)));
    }
    let length = if length == 0 { size } else { length as usize };
    let salt = if salt.is_empty() { vec![0u8; size] } else { salt };
    let prk = hmac(&algorithm, &salt, &key).unwrap_or_default();
    let mut output = Vec::with_capacity(length + size);
    let mut previous: Vec<u8> = Vec::new();
    let mut counter = 1u8;
    while output.len() < length {
        let mut message = previous.clone();
        message.extend_from_slice(&info);
        message.push(counter);
        previous = hmac(&algorithm, &prk, &message).unwrap_or_default();
        output.extend_from_slice(&previous);
        counter = counter.wrapping_add(1);
    }
    output.truncate(length);
    Ok(super::util::str_value(output))
}
