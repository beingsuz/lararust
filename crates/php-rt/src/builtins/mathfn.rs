use super::support::{arity, float, value_error};
use crate::{Result, Value};

fn unary(name: &'static str, args: &[Value], apply: fn(f64) -> f64) -> Result<Value> {
    let a = arity(name, args, 1, 1)?;
    Ok(Value::Float(apply(float(&a, 0, "num")?)))
}

const LN2: f64 = 6.931_471_805_599_453_094_172_321_214_581_765_680_755e-1;
const OVERFLOW_LN: f64 = 7.097_827_128_933_839_730_96e2;

fn fd_sinh(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let half = if x < 0.0 { -0.5 } else { 0.5 };
    let a = x.abs();
    if a < 22.0 {
        if a < 3.725_290_298_461_914e-9 {
            return x;
        }
        let t = a.exp_m1();
        if a < 1.0 {
            return half * (2.0 * t - t * t / (t + 1.0));
        }
        return half * (t + t / (t + 1.0));
    }
    if a < OVERFLOW_LN {
        return half * a.exp();
    }
    if a <= 7.104_758_600_739_439e2 {
        let w = (0.5 * a).exp();
        let t = half * w;
        return t * w;
    }
    x * 1.0e307
}

fn fd_cosh(x: f64) -> f64 {
    if !x.is_finite() {
        return x.abs();
    }
    let a = x.abs();
    if a < 0.346_573_590_279_972_65 {
        let t = a.exp_m1();
        let w = 1.0 + t;
        if a < 5.551_115_123_125_783e-17 {
            return w;
        }
        return 1.0 + (t * t) / (w + w);
    }
    if a < 22.0 {
        let t = a.exp();
        return 0.5 * t + 0.5 / t;
    }
    if a < OVERFLOW_LN {
        return 0.5 * a.exp();
    }
    if a <= 7.104_758_600_739_439e2 {
        let w = (0.5 * a).exp();
        let t = 0.5 * w;
        return t * w;
    }
    f64::INFINITY
}

fn fd_tanh(x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    if x.is_infinite() {
        return x.signum();
    }
    let a = x.abs();
    let z = if a < 22.0 {
        if a < 2.775_557_561_562_891_4e-17 {
            return x;
        }
        if a >= 1.0 {
            let t = (2.0 * a).exp_m1();
            1.0 - 2.0 / (t + 2.0)
        } else {
            let t = (-2.0 * a).exp_m1();
            -t / (t + 2.0)
        }
    } else {
        1.0
    };
    if x >= 0.0 { z } else { -z }
}

fn fd_asinh(x: f64) -> f64 {
    if !x.is_finite() {
        return x + x;
    }
    let a = x.abs();
    if a < 3.725_290_298_461_914e-9 {
        return x;
    }
    let w = if a > 268_435_456.0 {
        a.ln() + LN2
    } else if a > 2.0 {
        (2.0 * a + 1.0 / ((x * x + 1.0).sqrt() + a)).ln()
    } else {
        let t = x * x;
        (a + t / (1.0 + (1.0 + t).sqrt())).ln_1p()
    };
    if x > 0.0 { w } else { -w }
}

fn fd_acosh(x: f64) -> f64 {
    if x < 1.0 || x.is_nan() {
        return f64::NAN;
    }
    if x >= 268_435_456.0 {
        if x.is_infinite() {
            return x + x;
        }
        return x.ln() + LN2;
    }
    if x == 1.0 {
        return 0.0;
    }
    if x > 2.0 {
        let t = x * x;
        return (2.0 * x - 1.0 / (x + (t - 1.0).sqrt())).ln();
    }
    let t = x - 1.0;
    (t + (2.0 * t + t * t).sqrt()).ln_1p()
}

fn fd_atanh(x: f64) -> f64 {
    let a = x.abs();
    if a > 1.0 || x.is_nan() {
        return f64::NAN;
    }
    if a == 1.0 {
        return x / 0.0;
    }
    if a < 3.725_290_298_461_914e-9 {
        return x;
    }
    let t = if a < 0.5 {
        let t = a + a;
        0.5 * (t + t * a / (1.0 - a)).ln_1p()
    } else {
        0.5 * ((a + a) / (1.0 - a)).ln_1p()
    };
    if x >= 0.0 { t } else { -t }
}

pub fn tan(args: &[Value]) -> Result<Value> {
    unary("tan", args, f64::tan)
}

pub fn asin(args: &[Value]) -> Result<Value> {
    unary("asin", args, f64::asin)
}

pub fn acos(args: &[Value]) -> Result<Value> {
    unary("acos", args, f64::acos)
}

pub fn atan(args: &[Value]) -> Result<Value> {
    unary("atan", args, f64::atan)
}

pub fn sinh(args: &[Value]) -> Result<Value> {
    unary("sinh", args, fd_sinh)
}

pub fn cosh(args: &[Value]) -> Result<Value> {
    unary("cosh", args, fd_cosh)
}

pub fn tanh(args: &[Value]) -> Result<Value> {
    unary("tanh", args, fd_tanh)
}

pub fn asinh(args: &[Value]) -> Result<Value> {
    unary("asinh", args, fd_asinh)
}

pub fn acosh(args: &[Value]) -> Result<Value> {
    unary("acosh", args, fd_acosh)
}

pub fn atanh(args: &[Value]) -> Result<Value> {
    unary("atanh", args, fd_atanh)
}

pub fn exp(args: &[Value]) -> Result<Value> {
    unary("exp", args, f64::exp)
}

pub fn expm1(args: &[Value]) -> Result<Value> {
    unary("expm1", args, f64::exp_m1)
}

pub fn log10(args: &[Value]) -> Result<Value> {
    unary("log10", args, f64::log10)
}

pub fn log1p(args: &[Value]) -> Result<Value> {
    unary("log1p", args, f64::ln_1p)
}

pub fn pi(args: &[Value]) -> Result<Value> {
    arity("pi", args, 0, 0)?;
    Ok(Value::Float(std::f64::consts::PI))
}

pub fn hypot(args: &[Value]) -> Result<Value> {
    let a = arity("hypot", args, 2, 2)?;
    Ok(Value::Float(float(&a, 0, "x")?.hypot(float(&a, 1, "y")?)))
}

pub fn fdiv(args: &[Value]) -> Result<Value> {
    let a = arity("fdiv", args, 2, 2)?;
    Ok(Value::Float(float(&a, 0, "num1")? / float(&a, 1, "num2")?))
}

pub fn log(args: &[Value]) -> Result<Value> {
    let a = arity("log", args, 1, 2)?;
    let num = float(&a, 0, "num")?;
    if args.len() == 1 {
        return Ok(Value::Float(num.ln()));
    }
    let base = float(&a, 1, "base")?;
    if base == 2.0 {
        return Ok(Value::Float(num.log2()));
    }
    if base == 10.0 {
        return Ok(Value::Float(num.log10()));
    }
    if base == 1.0 {
        return Ok(Value::Float(f64::NAN));
    }
    if base <= 0.0 {
        return Err(value_error("log(): Argument #2 ($base) must be greater than 0"));
    }
    Ok(Value::Float(num.ln() / base.ln()))
}

fn base_to_value(input: &[u8], base: u32) -> Value {
    let mut digits = input;
    if digits.len() >= 2 && digits[0] == b'0' {
        let prefixed = matches!((base, digits[1]), (16, b'x' | b'X') | (8, b'o' | b'O') | (2, b'b' | b'B'));
        if prefixed {
            digits = &digits[2..];
        }
    }
    let cutoff = i64::MAX / i64::from(base);
    let cutlim = i64::MAX % i64::from(base);
    let (mut int, mut float, mut floating) = (0i64, 0f64, false);
    for byte in digits {
        let Some(digit) = (*byte as char).to_digit(36).filter(|d| *d < base) else { continue };
        let digit = i64::from(digit);
        if !floating && (int < cutoff || (int == cutoff && digit <= cutlim)) {
            int = int * i64::from(base) + digit;
            continue;
        }
        if !floating {
            float = int as f64;
            floating = true;
        }
        float = float * f64::from(base) + digit as f64;
    }
    if floating { Value::Float(float) } else { Value::Int(int) }
}

const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

fn value_to_base(value: &Value, base: u32) -> Result<String> {
    match value {
        Value::Float(f) => {
            let mut remaining = f.floor();
            if remaining.is_infinite() {
                return Err(value_error(format!("An infinite value cannot be converted to base {base}")));
            }
            let mut out = Vec::new();
            loop {
                out.push(DIGITS[((remaining % f64::from(base)) as i64).unsigned_abs() as usize % 36]);
                remaining /= f64::from(base);
                if remaining.abs() < 1.0 {
                    break;
                }
            }
            out.reverse();
            Ok(String::from_utf8_lossy(&out).into_owned())
        }
        other => Ok(int_to_base(other.to_int() as u64, base)),
    }
}

fn int_to_base(mut value: u64, base: u32) -> String {
    let mut out = Vec::new();
    loop {
        out.push(DIGITS[(value % u64::from(base)) as usize]);
        value /= u64::from(base);
        if value == 0 {
            break;
        }
    }
    out.reverse();
    String::from_utf8_lossy(&out).into_owned()
}

pub fn base_convert(args: &[Value]) -> Result<Value> {
    let a = arity("base_convert", args, 3, 3)?;
    let number = super::support::bytes(&a, 0, "num")?;
    let (from, to) = (a.int(1, "from_base")?, a.int(2, "to_base")?);
    if !(2..=36).contains(&from) {
        return Err(value_error("base_convert(): Argument #2 ($from_base) must be between 2 and 36 (inclusive)"));
    }
    if !(2..=36).contains(&to) {
        return Err(value_error("base_convert(): Argument #3 ($to_base) must be between 2 and 36 (inclusive)"));
    }
    Ok(Value::Str(value_to_base(&base_to_value(&number, from as u32), to as u32)?))
}

pub fn bindec(args: &[Value]) -> Result<Value> {
    let a = arity("bindec", args, 1, 1)?;
    Ok(base_to_value(&super::support::bytes(&a, 0, "binary_string")?, 2))
}

pub fn octdec(args: &[Value]) -> Result<Value> {
    let a = arity("octdec", args, 1, 1)?;
    Ok(base_to_value(&super::support::bytes(&a, 0, "octal_string")?, 8))
}

pub fn decbin(args: &[Value]) -> Result<Value> {
    let a = arity("decbin", args, 1, 1)?;
    Ok(Value::Str(int_to_base(a.int(0, "num")? as u64, 2)))
}

pub fn decoct(args: &[Value]) -> Result<Value> {
    let a = arity("decoct", args, 1, 1)?;
    Ok(Value::Str(int_to_base(a.int(0, "num")? as u64, 8)))
}

