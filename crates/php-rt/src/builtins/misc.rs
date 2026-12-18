use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::time::{SystemTime, UNIX_EPOCH};

use super::args::Args;
use crate::{Error, Result, Value};

fn random_u64() -> u64 {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u128(now().as_nanos());
    hasher.finish()
}

fn now() -> std::time::Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

fn random_in(min: i64, max: i64) -> i64 {
    super::mt::range(min, max).unwrap_or_else(|| unseeded_in(min, max))
}

fn unseeded_in(min: i64, max: i64) -> i64 {
    let span = (max as i128 - min as i128 + 1) as u128;
    if let Some(next) = super::random::deterministic_next() {
        return (min as i128 + (next as u128 % span) as i128) as i64;
    }
    (min as i128 + (u128::from(random_u64()) % span) as i128) as i64
}

pub fn random_int(args: &[Value]) -> Result<Value> {
    let a = Args::checked("random_int", args)?;
    let (min, max) = (a.int(0, "min")?, a.int(1, "max")?);
    if min > max {
        return Err(Error::of("ValueError", "random_int(): Argument #1 ($min) must be less than or equal to argument #2 ($max)"));
    }
    Ok(Value::Int(unseeded_in(min, max)))
}

fn bounded_random(name: &'static str, args: &[Value]) -> Result<Value> {
    let a = Args::checked(name, args)?;
    match args.len() {
        0 => Ok(Value::Int(super::mt::next_31().unwrap_or_else(|| unseeded_in(0, 2_147_483_647)))),
        2 => {
            let (min, max) = (a.int(0, "min")?, a.int(1, "max")?);
            if max < min {
                return Err(Error::of("ValueError", format!("{name}(): Argument #2 ($max) must be greater than or equal to argument #1 ($min)")));
            }
            Ok(Value::Int(random_in(min, max)))
        }
        n => Err(Error::of("ArgumentCountError", format!("{name}() expects exactly 2 arguments, {n} given"))),
    }
}

pub fn mt_rand(args: &[Value]) -> Result<Value> {
    bounded_random("mt_rand", args)
}

pub fn rand(args: &[Value]) -> Result<Value> {
    bounded_random("rand", args)
}

pub fn uniqid(args: &[Value]) -> Result<Value> {
    let a = Args::checked("uniqid", args)?;
    let prefix = a.string(0, "prefix")?;
    if let Some(next) = super::random::deterministic_next() {
        return Ok(Value::Str(format!("{prefix}{next:013x}")));
    }
    let elapsed = now();
    let mut id = format!("{prefix}{:08x}{:05x}", elapsed.as_secs(), elapsed.subsec_micros());
    if a.bool_or(1, "more_entropy", false)? {
        id.push_str(&format!("{:.8}", (random_u64() % 100_000_000) as f64 / 10_000_000.0));
    }
    Ok(Value::Str(id))
}

pub fn time(_args: &[Value]) -> Result<Value> {
    Ok(Value::Int(crate::clock::now().0))
}

pub fn microtime(args: &[Value]) -> Result<Value> {
    let (secs, micros) = crate::clock::now();
    if Args::checked("microtime", args)?.bool_or(0, "as_float", false)? {
        return Ok(Value::Float(secs as f64 + f64::from(micros) / 1_000_000.0));
    }
    Ok(Value::Str(format!("{:.8} {}", f64::from(micros) / 1_000_000.0, secs)))
}

pub fn str_shuffle(args: &[Value]) -> Result<Value> {
    let a = Args::checked("str_shuffle", args)?;
    let mut bytes = a.string(0, "string")?.into_bytes();
    for i in (1..bytes.len()).rev() {
        let j = random_in(0, i as i64) as usize;
        bytes.swap(i, j);
    }
    Ok(super::util::str_value(bytes))
}
