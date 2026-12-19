use std::cmp::Ordering;

use super::args::Args;
use super::support::{arity, value_error};
use crate::{Error, Result, Value};

const MAX_SCALE: i64 = 2147483647;

#[derive(Clone, Debug, Default)]
struct Num {
    neg: bool,
    mag: Vec<u8>,
    scale: usize,
}

fn trimmed(mut digits: Vec<u8>) -> Vec<u8> {
    while digits.last() == Some(&0) {
        digits.pop();
    }
    digits
}

fn cmp_mag(a: &[u8], b: &[u8]) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.iter().rev().cmp(b.iter().rev()))
}

fn add_mag(a: &[u8], b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(a.len().max(b.len()) + 1);
    let mut carry = 0;
    for i in 0..a.len().max(b.len()) {
        let sum = a.get(i).copied().unwrap_or(0) + b.get(i).copied().unwrap_or(0) + carry;
        out.push(sum % 10);
        carry = sum / 10;
    }
    if carry > 0 {
        out.push(carry);
    }
    out
}

fn sub_mag(a: &[u8], b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(a.len());
    let mut borrow = 0;
    for (i, &digit) in a.iter().enumerate() {
        let take = b.get(i).copied().unwrap_or(0) + borrow;
        if digit >= take {
            out.push(digit - take);
            borrow = 0;
        } else {
            out.push(digit + 10 - take);
            borrow = 1;
        }
    }
    trimmed(out)
}

fn mul_mag(a: &[u8], b: &[u8]) -> Vec<u8> {
    if a.is_empty() || b.is_empty() {
        return Vec::new();
    }
    let mut cells = vec![0u64; a.len() + b.len()];
    for (i, &x) in a.iter().enumerate() {
        if x == 0 {
            continue;
        }
        for (j, &y) in b.iter().enumerate() {
            cells[i + j] += u64::from(x) * u64::from(y);
        }
    }
    let mut out = Vec::with_capacity(cells.len());
    let mut carry = 0u64;
    for cell in cells {
        let total = cell + carry;
        out.push((total % 10) as u8);
        carry = total / 10;
    }
    while carry > 0 {
        out.push((carry % 10) as u8);
        carry /= 10;
    }
    trimmed(out)
}

fn divmod_mag(a: &[u8], b: &[u8]) -> (Vec<u8>, Vec<u8>) {
    if cmp_mag(a, b) == Ordering::Less {
        return (Vec::new(), a.to_vec());
    }
    let mut quotient = vec![0; a.len()];
    let mut rest: Vec<u8> = Vec::with_capacity(b.len() + 1);
    for i in (0..a.len()).rev() {
        rest.insert(0, a[i]);
        rest = trimmed(rest);
        let mut digit = 0;
        while cmp_mag(&rest, b) != Ordering::Less {
            rest = sub_mag(&rest, b);
            digit += 1;
        }
        quotient[i] = digit;
    }
    (trimmed(quotient), rest)
}

fn shifted(mag: &[u8], places: usize) -> Vec<u8> {
    if mag.is_empty() {
        return Vec::new();
    }
    let mut out = vec![0; places];
    out.extend_from_slice(mag);
    out
}

fn pow_mag(base: &[u8], mut exponent: u64) -> Vec<u8> {
    let mut result = vec![1];
    let mut square = base.to_vec();
    while exponent > 0 {
        if exponent & 1 == 1 {
            result = mul_mag(&result, &square);
        }
        exponent >>= 1;
        if exponent > 0 {
            square = mul_mag(&square, &square);
        }
    }
    result
}

fn isqrt_mag(n: &[u8]) -> Vec<u8> {
    if n.is_empty() {
        return Vec::new();
    }
    let mut x = shifted(&[1], n.len().div_ceil(2));
    loop {
        let (q, _) = divmod_mag(n, &x);
        let (next, _) = divmod_mag(&add_mag(&x, &q), &[2]);
        if cmp_mag(&next, &x) != Ordering::Less {
            return x;
        }
        x = next;
    }
}

fn modpow_mag(base: &[u8], exponent: &[u8], modulus: &[u8]) -> Vec<u8> {
    let reduce = |value: &[u8]| divmod_mag(value, modulus).1;
    let base = reduce(base);
    let mut powers = vec![reduce(&[1])];
    for i in 1..10 {
        let next = reduce(&mul_mag(&powers[i - 1], &base));
        powers.push(next);
    }
    let mut result = powers[0].clone();
    for &digit in exponent.iter().rev() {
        result = reduce(&pow_mag(&result, 10));
        result = reduce(&mul_mag(&result, &powers[usize::from(digit)]));
    }
    result
}

impl Num {
    fn one() -> Self {
        Self { neg: false, mag: vec![1], scale: 0 }
    }

    fn parse(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        let mut at = 0;
        let mut neg = false;
        if let Some(sign @ (b'+' | b'-')) = bytes.first() {
            neg = *sign == b'-';
            at = 1;
        }
        let whole_start = at;
        while bytes.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        let whole = &bytes[whole_start..at];
        let mut fraction: &[u8] = &[];
        if bytes.get(at) == Some(&b'.') {
            at += 1;
            let fraction_start = at;
            while bytes.get(at).is_some_and(u8::is_ascii_digit) {
                at += 1;
            }
            fraction = &bytes[fraction_start..at];
        }
        if at != bytes.len() {
            return None;
        }
        let mag = whole.iter().chain(fraction).rev().map(|d| d - b'0').collect();
        Some(Self { neg, mag: trimmed(mag), scale: fraction.len() })
    }

    fn is_zero(&self) -> bool {
        self.mag.is_empty()
    }

    fn fraction_is_zero(&self) -> bool {
        self.mag.iter().take(self.scale).all(|d| *d == 0)
    }

    fn at_scale(&self, scale: usize) -> Self {
        let mag = if scale >= self.scale {
            shifted(&self.mag, scale - self.scale)
        } else {
            let drop = self.scale - scale;
            if drop >= self.mag.len() { Vec::new() } else { self.mag[drop..].to_vec() }
        };
        Self { neg: self.neg, mag, scale }
    }

    fn negated(&self) -> Self {
        Self { neg: !self.neg, ..self.clone() }
    }

    fn add(&self, other: &Self) -> Self {
        let scale = self.scale.max(other.scale);
        let (x, y) = (self.at_scale(scale).mag, other.at_scale(scale).mag);
        if self.neg == other.neg {
            return Self { neg: self.neg, mag: add_mag(&x, &y), scale };
        }
        match cmp_mag(&x, &y) {
            Ordering::Greater => Self { neg: self.neg, mag: sub_mag(&x, &y), scale },
            Ordering::Less => Self { neg: other.neg, mag: sub_mag(&y, &x), scale },
            Ordering::Equal => Self { neg: false, mag: Vec::new(), scale },
        }
    }

    fn sub(&self, other: &Self) -> Self {
        self.add(&other.negated())
    }

    fn mul(&self, other: &Self) -> Self {
        Self { neg: self.neg != other.neg, mag: mul_mag(&self.mag, &other.mag), scale: self.scale + other.scale }
    }

    fn div(&self, other: &Self, scale: usize) -> Self {
        let numerator = shifted(&self.mag, scale + other.scale);
        let denominator = shifted(&other.mag, self.scale);
        Self { neg: self.neg != other.neg, mag: divmod_mag(&numerator, &denominator).0, scale }
    }

    fn rem(&self, other: &Self) -> (Self, Self) {
        let quotient = self.div(other, 0);
        let rest = self.sub(&other.mul(&quotient));
        (quotient, rest)
    }

    fn compare(&self, other: &Self) -> Ordering {
        let sign = |n: &Self| if n.is_zero() { 0 } else if n.neg { -1 } else { 1 };
        let (left, right) = (sign(self), sign(other));
        if left != right || left == 0 {
            return left.cmp(&right);
        }
        let scale = self.scale.max(other.scale);
        let order = cmp_mag(&self.at_scale(scale).mag, &other.at_scale(scale).mag);
        if left < 0 { order.reverse() } else { order }
    }

    fn exponent(&self) -> Option<i64> {
        let whole = self.at_scale(0).mag;
        if whole.len() > 19 {
            return None;
        }
        let magnitude = whole.iter().rev().fold(0u64, |acc, d| acc * 10 + u64::from(*d));
        let magnitude = i64::try_from(magnitude).ok()?;
        Some(if self.neg { -magnitude } else { magnitude })
    }

    fn render(&self, scale: usize) -> String {
        let n = self.at_scale(scale);
        let mut digits = n.mag.clone();
        digits.resize(digits.len().max(scale + 1), 0);
        let mut out = String::with_capacity(digits.len() + 2);
        if n.neg && !n.is_zero() {
            out.push('-');
        }
        out.extend(digits[scale..].iter().rev().map(|d| char::from(b'0' + d)));
        if scale > 0 {
            out.push('.');
            out.extend(digits[..scale].iter().rev().map(|d| char::from(b'0' + d)));
        }
        out
    }
}

fn number(a: &Args, i: usize, name: &str) -> Result<Num> {
    let text = a.string(i, name)?;
    Num::parse(&text).ok_or_else(|| value_error(format!("{}(): Argument #{} (${name}) is not well-formed", a.func, i + 1)))
}

fn checked_scale(a: &Args, i: usize, value: i64) -> Result<usize> {
    if (0..=MAX_SCALE).contains(&value) {
        Ok(value as usize)
    } else {
        Err(value_error(format!("{}(): Argument #{} ($scale) must be between 0 and {MAX_SCALE}", a.func, i + 1)))
    }
}

fn explicit_scale(a: &Args, i: usize) -> Result<i64> {
    a.int(i, "scale").map_err(|_| a.mismatch(i, "scale", "?int"))
}

fn default_scale() -> usize {
    let configured = super::runtime::ini_get(&[Value::from("bcmath.scale")]).map(|v| v.to_php_string()).unwrap_or_default();
    let digits: String = configured.trim_start().chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<i64>().unwrap_or(0).min(MAX_SCALE) as usize
}

fn scale(a: &Args, i: usize) -> Result<usize> {
    if !a.present(i) {
        return Ok(default_scale());
    }
    let value = explicit_scale(a, i)?;
    checked_scale(a, i, value)
}

fn binary(name: &'static str, args: &[Value], apply: fn(&Num, &Num, usize) -> Result<Num>) -> Result<Value> {
    let a = arity(name, args, 2, 3)?;
    let scale = scale(&a, 2)?;
    let left = number(&a, 0, "num1")?;
    let right = number(&a, 1, "num2")?;
    Ok(Value::from(apply(&left, &right, scale)?.render(scale)))
}

fn division_by_zero(message: &str) -> Error {
    Error::of("DivisionByZeroError", message)
}

pub fn bcadd(args: &[Value]) -> Result<Value> {
    binary("bcadd", args, |x, y, _| Ok(x.add(y)))
}

pub fn bcsub(args: &[Value]) -> Result<Value> {
    binary("bcsub", args, |x, y, _| Ok(x.sub(y)))
}

pub fn bcmul(args: &[Value]) -> Result<Value> {
    binary("bcmul", args, |x, y, _| Ok(x.mul(y)))
}

pub fn bcdiv(args: &[Value]) -> Result<Value> {
    binary("bcdiv", args, |x, y, scale| if y.is_zero() { Err(division_by_zero("Division by zero")) } else { Ok(x.div(y, scale)) })
}

pub fn bcmod(args: &[Value]) -> Result<Value> {
    binary("bcmod", args, |x, y, _| if y.is_zero() { Err(division_by_zero("Modulo by zero")) } else { Ok(x.rem(y).1) })
}

pub fn bcdivmod(args: &[Value]) -> Result<Value> {
    let a = arity("bcdivmod", args, 2, 3)?;
    let scale = scale(&a, 2)?;
    let left = number(&a, 0, "num1")?;
    let right = number(&a, 1, "num2")?;
    if right.is_zero() {
        return Err(division_by_zero("Division by zero"));
    }
    let (quotient, rest) = left.rem(&right);
    Ok(Value::from(vec![Value::from(quotient.render(0)), Value::from(rest.render(scale))]))
}

pub fn bccomp(args: &[Value]) -> Result<Value> {
    let a = arity("bccomp", args, 2, 3)?;
    let scale = scale(&a, 2)?;
    let left = number(&a, 0, "num1")?.at_scale(scale);
    let right = number(&a, 1, "num2")?.at_scale(scale);
    Ok(Value::Int(match left.compare(&right) {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }))
}

pub fn bcpow(args: &[Value]) -> Result<Value> {
    let a = arity("bcpow", args, 2, 3)?;
    let scale = scale(&a, 2)?;
    let base = number(&a, 0, "num")?;
    let exponent = number(&a, 1, "exponent")?;
    if !exponent.fraction_is_zero() {
        return Err(value_error("bcpow(): Argument #2 ($exponent) cannot have a fractional part"));
    }
    let Some(exponent) = exponent.exponent() else {
        return Err(value_error("bcpow(): Argument #2 ($exponent) is too large"));
    };
    if exponent == 0 {
        return Ok(Value::from(Num::one().render(scale)));
    }
    let times = exponent.unsigned_abs();
    let power = Num { neg: base.neg && times % 2 == 1, mag: pow_mag(&base.mag, times), scale: base.scale.saturating_mul(times as usize) };
    let result = if exponent < 0 {
        if base.is_zero() {
            return Err(division_by_zero("Negative power of zero"));
        }
        Num::one().div(&power, scale)
    } else {
        power
    };
    Ok(Value::from(result.render(scale)))
}

pub fn bcsqrt(args: &[Value]) -> Result<Value> {
    let a = arity("bcsqrt", args, 1, 2)?;
    let scale = scale(&a, 1)?;
    let num = number(&a, 0, "num")?;
    if num.neg && !num.is_zero() {
        return Err(value_error("bcsqrt(): Argument #1 ($num) must be greater than or equal to 0"));
    }
    let working = scale.max(num.scale);
    let radicand = shifted(&num.mag, 2 * working - num.scale);
    Ok(Value::from(Num { neg: false, mag: isqrt_mag(&radicand), scale: working }.render(scale)))
}

pub fn bcpowmod(args: &[Value]) -> Result<Value> {
    let a = arity("bcpowmod", args, 3, 4)?;
    let scale = scale(&a, 3)?;
    let base = number(&a, 0, "num")?;
    let exponent = number(&a, 1, "exponent")?;
    let modulus = number(&a, 2, "modulus")?;
    if !base.fraction_is_zero() {
        return Err(value_error("bcpowmod(): Argument #1 ($num) cannot have a fractional part"));
    }
    if !exponent.fraction_is_zero() {
        return Err(value_error("bcpowmod(): Argument #2 ($exponent) cannot have a fractional part"));
    }
    if exponent.neg && !exponent.is_zero() {
        return Err(value_error("bcpowmod(): Argument #2 ($exponent) must be greater than or equal to 0"));
    }
    if !modulus.fraction_is_zero() {
        return Err(value_error("bcpowmod(): Argument #3 ($modulus) cannot have a fractional part"));
    }
    let (base, exponent, modulus) = (base.at_scale(0), exponent.at_scale(0), modulus.at_scale(0));
    if modulus.is_zero() {
        return Err(division_by_zero("Modulo by zero"));
    }
    let mag = modpow_mag(&base.mag, &exponent.mag, &modulus.mag);
    let odd = exponent.mag.first().is_some_and(|d| d % 2 == 1);
    Ok(Value::from(Num { neg: base.neg && odd, mag, scale: 0 }.render(scale)))
}

pub fn bcscale(args: &[Value]) -> Result<Value> {
    let a = arity("bcscale", args, 0, 1)?;
    let current = default_scale() as i64;
    if !a.present(0) {
        return Ok(Value::Int(current));
    }
    let value = explicit_scale(&a, 0)?;
    checked_scale(&a, 0, value)?;
    super::runtime::ini_set(&[Value::from("bcmath.scale"), Value::from(value.to_string())])?;
    Ok(Value::Int(current))
}

fn to_integer(name: &'static str, args: &[Value], upward: bool) -> Result<Value> {
    let a = arity(name, args, 1, 1)?;
    let num = number(&a, 0, "num")?;
    let mut whole = num.at_scale(0);
    if !num.fraction_is_zero() && num.neg != upward {
        whole.mag = add_mag(&whole.mag, &[1]);
    }
    Ok(Value::from(whole.render(0)))
}

pub fn bcfloor(args: &[Value]) -> Result<Value> {
    to_integer("bcfloor", args, false)
}

pub fn bcceil(args: &[Value]) -> Result<Value> {
    to_integer("bcceil", args, true)
}

fn rounding_mode(a: &Args) -> Result<String> {
    match a.get(2) {
        None | Some(Value::Null) => Ok("HalfAwayFromZero".into()),
        Some(mode @ Value::Object(o)) if o.class().eq_ignore_ascii_case("RoundingMode") => Ok(mode.prop("name").to_php_string()),
        Some(_) => Err(a.mismatch(2, "mode", "RoundingMode")),
    }
}

fn rounds_up(mode: &str, neg: bool, odd: bool, half: Ordering, inexact: bool) -> bool {
    match mode {
        "HalfTowardsZero" => half == Ordering::Greater,
        "HalfEven" => half == Ordering::Greater || (half == Ordering::Equal && odd),
        "HalfOdd" => half == Ordering::Greater || (half == Ordering::Equal && !odd),
        "TowardsZero" => false,
        "AwayFromZero" => inexact,
        "NegativeInfinity" => inexact && neg,
        "PositiveInfinity" => inexact && !neg,
        _ => half != Ordering::Less,
    }
}

pub fn bcround(args: &[Value]) -> Result<Value> {
    let a = arity("bcround", args, 1, 3)?;
    let num = number(&a, 0, "num")?;
    let precision = a.int_or(1, "precision", 0)?;
    let mode = rounding_mode(&a)?;
    let output_scale = precision.max(0) as usize;
    let drop = num.scale as i128 - i128::from(precision);
    if drop <= 0 {
        return Ok(Value::from(num.render(output_scale)));
    }
    let drop = drop as usize;
    let (kept, dropped, half) = if drop > num.mag.len() {
        (Vec::new(), num.mag.clone(), Ordering::Less)
    } else {
        let dropped = trimmed(num.mag[..drop].to_vec());
        let half = shifted(&[5], drop - 1);
        let order = cmp_mag(&dropped, &half);
        (num.mag[drop..].to_vec(), dropped, order)
    };
    let odd = kept.first().is_some_and(|d| d % 2 == 1);
    let mut mag = kept;
    if rounds_up(&mode, num.neg, odd, half, !dropped.is_empty()) {
        mag = add_mag(&mag, &[1]);
    }
    let rounded = if precision >= 0 {
        Num { neg: num.neg, mag, scale: output_scale }
    } else {
        Num { neg: num.neg, mag: shifted(&mag, precision.unsigned_abs() as usize), scale: 0 }
    };
    Ok(Value::from(rounded.render(output_scale)))
}
