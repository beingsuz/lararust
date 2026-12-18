use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use base64::engine::general_purpose::STANDARD_NO_PAD;

use super::args::Args;
use crate::{Array, Error, Result, Value};

const BCRYPT_DEFAULT_COST: i64 = 12;
const ARGON_DEFAULT_MEMORY: i64 = 65536;
const ARGON_DEFAULT_TIME: i64 = 4;
const ARGON_DEFAULT_THREADS: i64 = 1;

pub fn constant(name: &str) -> Option<i64> {
    Some(match name {
        "PASSWORD_BCRYPT_DEFAULT_COST" => BCRYPT_DEFAULT_COST,
        "PASSWORD_ARGON2_DEFAULT_MEMORY_COST" => ARGON_DEFAULT_MEMORY,
        "PASSWORD_ARGON2_DEFAULT_TIME_COST" => ARGON_DEFAULT_TIME,
        "PASSWORD_ARGON2_DEFAULT_THREADS" => ARGON_DEFAULT_THREADS,
        "HASH_HMAC" => super::hashing::HASH_HMAC,
        _ => return None,
    })
}

pub fn string_constant(name: &str) -> Option<&'static str> {
    Some(match name {
        "PASSWORD_DEFAULT" | "PASSWORD_BCRYPT" => "2y",
        "PASSWORD_ARGON2I" => "argon2i",
        "PASSWORD_ARGON2ID" => "argon2id",
        "PASSWORD_ARGON2_PROVIDER" => "standard",
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Algo {
    Bcrypt,
    Argon2i,
    Argon2id,
}

impl Algo {
    fn id(self) -> &'static str {
        match self {
            Algo::Bcrypt => "2y",
            Algo::Argon2i => "argon2i",
            Algo::Argon2id => "argon2id",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Algo::Bcrypt => "bcrypt",
            Algo::Argon2i => "argon2i",
            Algo::Argon2id => "argon2id",
        }
    }

    fn argon(self) -> Option<Algorithm> {
        match self {
            Algo::Bcrypt => None,
            Algo::Argon2i => Some(Algorithm::Argon2i),
            Algo::Argon2id => Some(Algorithm::Argon2id),
        }
    }
}

fn invalid_algo(func: &str, position: usize) -> Error {
    Error::of("ValueError", format!("{func}(): Argument #{position} ($algo) must be a valid password hashing algorithm"))
}

fn parse_algo(func: &str, position: usize, value: Option<&Value>) -> Result<Algo> {
    match value {
        None | Some(Value::Null) => Ok(Algo::Bcrypt),
        Some(Value::Int(1)) => Ok(Algo::Bcrypt),
        Some(Value::Int(2)) => Ok(Algo::Argon2i),
        Some(Value::Int(3)) => Ok(Algo::Argon2id),
        Some(Value::Str(s)) => match s.as_str() {
            "2y" => Ok(Algo::Bcrypt),
            "argon2i" => Ok(Algo::Argon2i),
            "argon2id" => Ok(Algo::Argon2id),
            _ => Err(invalid_algo(func, position)),
        },
        Some(_) => Err(invalid_algo(func, position)),
    }
}

struct Argon {
    algo: Algo,
    memory: u32,
    time: u32,
    threads: u32,
    version: Version,
}

struct Bcrypt {
    cost: u32,
}

enum Parsed {
    Bcrypt(Bcrypt),
    Argon(Argon),
}

fn parse_hash(hash: &str) -> Option<Parsed> {
    let bytes = hash.as_bytes();
    if bytes.len() == 60 && bytes.starts_with(b"$2y$") {
        let cost: u32 = hash.get(4..6)?.parse().ok()?;
        return Some(Parsed::Bcrypt(Bcrypt { cost }));
    }
    let parts: Vec<&str> = hash.split('$').collect();
    if parts.len() < 5 || !parts[0].is_empty() {
        return None;
    }
    let algo = match parts[1] {
        "argon2i" => Algo::Argon2i,
        "argon2id" => Algo::Argon2id,
        _ => return None,
    };
    let (version, params) = match parts[2].strip_prefix("v=") {
        Some(v) if parts.len() >= 6 => (v.parse::<u32>().ok()?, parts[3]),
        _ => (0x10, parts[2]),
    };
    let version = Version::try_from(version).ok()?;
    let (mut memory, mut time, mut threads) = (None, None, None);
    for pair in params.split(',') {
        let (key, value) = pair.split_once('=')?;
        let value: u32 = value.parse().ok()?;
        match key {
            "m" => memory = Some(value),
            "t" => time = Some(value),
            "p" => threads = Some(value),
            _ => return None,
        }
    }
    Some(Parsed::Argon(Argon { algo, memory: memory?, time: time?, threads: threads?, version }))
}

fn option_int(options: &Value, key: &str) -> Option<i64> {
    match options {
        Value::Array(a) => a.get(&Value::from(key)).map(Value::to_int),
        _ => None,
    }
}

fn options_arg(a: &Args, at: usize) -> Result<Value> {
    match a.get(at) {
        None => Ok(Value::from(Array::new())),
        Some(v @ Value::Array(_)) => Ok(v.clone()),
        Some(_) => Err(a.mismatch(at, "options", "array")),
    }
}

fn argon_params(options: &Value) -> (i64, i64, i64) {
    (
        option_int(options, "memory_cost").unwrap_or(ARGON_DEFAULT_MEMORY),
        option_int(options, "time_cost").unwrap_or(ARGON_DEFAULT_TIME),
        option_int(options, "threads").unwrap_or(ARGON_DEFAULT_THREADS),
    )
}

fn argon_error(error: argon2::Error) -> Error {
    let message = match error {
        argon2::Error::MemoryTooLittle | argon2::Error::MemoryTooMuch => "Memory cost is outside of allowed memory range",
        argon2::Error::TimeTooSmall => "Time cost is outside of allowed time range",
        _ => "Invalid number of threads",
    };
    Error::of("ValueError", message)
}

struct Cost {
    memory: u32,
    time: u32,
    threads: u32,
}

fn argon_compute(algo: Algorithm, version: Version, cost: &Cost, password: &[u8], salt: &[u8], length: usize) -> Result<Vec<u8>> {
    let params = Params::new(cost.memory, cost.time, cost.threads, Some(length)).map_err(argon_error)?;
    let mut out = vec![0u8; length];
    Argon2::new(algo, version, params).hash_password_into(password, salt, &mut out).map_err(argon_error)?;
    Ok(out)
}

fn in_u32(value: i64, message: &'static str) -> Result<u32> {
    u32::try_from(value).map_err(|_| Error::of("ValueError", message))
}

pub fn password_hash(args: &[Value]) -> Result<Value> {
    if args.len() < 2 {
        return Err(Error::of("ArgumentCountError", format!("password_hash() expects at least 2 arguments, {} given", args.len())));
    }
    let a = Args::new("password_hash", args);
    let password = a.bytes(0, "password")?;
    let algo = parse_algo("password_hash", 2, a.get(1))?;
    let options = options_arg(&a, 2)?;
    let salt = super::crypto::random_bytes_vec(16);
    match algo.argon() {
        None => {
            let cost = option_int(&options, "cost").unwrap_or(BCRYPT_DEFAULT_COST);
            if !(4..=31).contains(&cost) {
                return Err(Error::of("ValueError", format!("Invalid bcrypt cost parameter specified: {cost}")));
            }
            if password.contains(&0) {
                return Err(Error::of("ValueError", "Bcrypt password must not contain null character"));
            }
            let salt: [u8; 16] = salt.try_into().unwrap_or([0; 16]);
            let parts = bcrypt::hash_with_salt(&password, cost as u32, salt)
                .map_err(|_| Error::of("ValueError", "Password hashing failed for unknown reason"))?;
            Ok(Value::Str(parts.format_for_version(bcrypt::Version::TwoY)))
        }
        Some(kind) => {
            let (memory, time, threads) = argon_params(&options);
            let cost = Cost {
                memory: in_u32(memory, "Memory cost is outside of allowed memory range")?,
                time: in_u32(time, "Time cost is outside of allowed time range")?,
                threads: in_u32(threads, "Invalid number of threads")?,
            };
            let derived = argon_compute(kind, Version::V0x13, &cost, &password, &salt, 32)?;
            Ok(Value::Str(format!(
                "${}$v=19$m={},t={},p={}${}${}",
                algo.id(),
                cost.memory,
                cost.time,
                cost.threads,
                STANDARD_NO_PAD.encode(&salt),
                STANDARD_NO_PAD.encode(&derived)
            )))
        }
    }
}

fn verify_argon(parsed: &Argon, hash: &str, password: &[u8]) -> bool {
    let parts: Vec<&str> = hash.split('$').collect();
    let (salt, digest) = match parts.len() {
        6 => (parts[4], parts[5]),
        5 => (parts[3], parts[4]),
        _ => return false,
    };
    let (Ok(salt), Ok(expected)) = (STANDARD_NO_PAD.decode(salt), STANDARD_NO_PAD.decode(digest)) else { return false };
    let Some(kind) = parsed.algo.argon() else { return false };
    let cost = Cost { memory: parsed.memory, time: parsed.time, threads: parsed.threads };
    match argon_compute(kind, parsed.version, &cost, password, &salt, expected.len()) {
        Ok(actual) => actual.len() == expected.len() && actual.iter().zip(&expected).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0,
        Err(_) => false,
    }
}

pub fn password_verify(args: &[Value]) -> Result<Value> {
    if args.len() != 2 {
        return Err(Error::of("ArgumentCountError", format!("password_verify() expects exactly 2 arguments, {} given", args.len())));
    }
    let a = Args::new("password_verify", args);
    let mut password = a.bytes(0, "password")?;
    let hash = a.string(1, "hash")?;
    if let Some(end) = password.iter().position(|b| *b == 0) {
        password.truncate(end);
    }
    let bytes = hash.as_bytes();
    let is_bcrypt = bytes.len() == 60 && bytes.starts_with(b"$2") && matches!(bytes[2], b'a' | b'b' | b'x' | b'y') && bytes[3] == b'$';
    if is_bcrypt {
        return Ok(Value::Bool(bcrypt::verify(&password, &hash).unwrap_or(false)));
    }
    Ok(Value::Bool(match parse_hash(&hash) {
        Some(Parsed::Argon(argon)) => verify_argon(&argon, &hash, &password),
        _ => false,
    }))
}

pub fn password_needs_rehash(args: &[Value]) -> Result<Value> {
    if args.len() < 2 {
        return Err(Error::of("ArgumentCountError", format!("password_needs_rehash() expects at least 2 arguments, {} given", args.len())));
    }
    let a = Args::new("password_needs_rehash", args);
    let hash = a.string(0, "hash")?;
    let algo = parse_algo("password_needs_rehash", 2, a.get(1))?;
    let options = options_arg(&a, 2)?;
    Ok(Value::Bool(match parse_hash(&hash) {
        Some(Parsed::Bcrypt(found)) => {
            algo != Algo::Bcrypt || i64::from(found.cost) != option_int(&options, "cost").unwrap_or(BCRYPT_DEFAULT_COST)
        }
        Some(Parsed::Argon(found)) => {
            let (memory, time, threads) = argon_params(&options);
            algo != found.algo || i64::from(found.memory) != memory || i64::from(found.time) != time || i64::from(found.threads) != threads
        }
        None => true,
    }))
}

pub fn password_get_info(args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(Error::of("ArgumentCountError", format!("password_get_info() expects exactly 1 argument, {} given", args.len())));
    }
    let hash = Args::new("password_get_info", args).string(0, "hash")?;
    let mut options = Array::new();
    let (algo, name) = match parse_hash(&hash) {
        Some(Parsed::Bcrypt(found)) => {
            options.insert(Value::from("cost"), Value::Int(i64::from(found.cost)));
            (Value::from(Algo::Bcrypt.id()), Algo::Bcrypt.name())
        }
        Some(Parsed::Argon(found)) => {
            options.insert(Value::from("memory_cost"), Value::Int(i64::from(found.memory)));
            options.insert(Value::from("time_cost"), Value::Int(i64::from(found.time)));
            options.insert(Value::from("threads"), Value::Int(i64::from(found.threads)));
            (Value::from(found.algo.id()), found.algo.name())
        }
        None => (Value::Null, "unknown"),
    };
    let mut info = Array::new();
    info.insert(Value::from("algo"), algo);
    info.insert(Value::from("algoName"), Value::from(name));
    info.insert(Value::from("options"), Value::from(options));
    Ok(Value::from(info))
}

pub fn password_algos(_: &[Value]) -> Result<Value> {
    Ok(Value::from(vec!["2y", "argon2i", "argon2id"]))
}
