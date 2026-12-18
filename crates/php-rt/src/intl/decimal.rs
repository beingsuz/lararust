#[derive(Clone, Debug, PartialEq)]
pub struct Dec {
    pub neg: bool,
    pub digits: Vec<u8>,
    pub point: i32,
}

pub const CEILING: i64 = 0;
pub const FLOOR: i64 = 1;
pub const DOWN: i64 = 2;
pub const UP: i64 = 3;
pub const HALF_EVEN: i64 = 4;
pub const HALF_DOWN: i64 = 5;
pub const HALF_UP: i64 = 6;
pub const HALF_ODD: i64 = 8;

impl Dec {
    pub fn zero(neg: bool) -> Self {
        Self { neg, digits: Vec::new(), point: 0 }
    }

    pub fn from_i64(value: i64) -> Self {
        let magnitude = value.unsigned_abs();
        let digits: Vec<u8> = magnitude.to_string().bytes().map(|b| b - b'0').collect();
        let mut dec = Self { neg: value < 0, point: digits.len() as i32, digits };
        dec.normalize();
        dec
    }

    pub fn from_f64(value: f64) -> Self {
        let neg = value.is_sign_negative();
        let magnitude = value.abs();
        if magnitude == 0.0 {
            return Self::zero(neg);
        }
        let text = format!("{magnitude:e}");
        let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        let digits: Vec<u8> = mantissa.bytes().filter(u8::is_ascii_digit).map(|b| b - b'0').collect();
        let exponent: i32 = exponent.parse().unwrap_or(0);
        let mut dec = Self { neg, digits, point: exponent + 1 };
        dec.normalize();
        dec
    }

    pub fn is_zero(&self) -> bool {
        self.digits.is_empty()
    }

    pub fn normalize(&mut self) {
        let leading = self.digits.iter().take_while(|d| **d == 0).count();
        if leading > 0 {
            self.digits.drain(..leading);
            self.point -= leading as i32;
        }
        while self.digits.last() == Some(&0) {
            self.digits.pop();
        }
        if self.digits.is_empty() {
            self.point = 0;
        }
    }

    pub fn shift(&mut self, places: i32) {
        if !self.is_zero() {
            self.point += places;
        }
    }

    pub fn multiply(&mut self, factor: u64) {
        if self.is_zero() || factor == 1 {
            return;
        }
        if factor == 0 {
            self.digits.clear();
            self.normalize();
            return;
        }
        let mut carry: u128 = 0;
        for digit in self.digits.iter_mut().rev() {
            let product = *digit as u128 * factor as u128 + carry;
            *digit = (product % 10) as u8;
            carry = product / 10;
        }
        let mut prefix = Vec::new();
        while carry > 0 {
            prefix.push((carry % 10) as u8);
            carry /= 10;
        }
        prefix.reverse();
        self.point += prefix.len() as i32;
        prefix.extend_from_slice(&self.digits);
        self.digits = prefix;
        self.normalize();
    }

    pub fn round(&mut self, fraction_digits: i32, mode: i64) {
        let keep = self.point + fraction_digits;
        if keep >= self.digits.len() as i32 || self.is_zero() {
            return;
        }
        let keep_clamped = keep.max(0) as usize;
        let ordering = if keep < 0 {
            std::cmp::Ordering::Less
        } else {
            let first = self.digits[keep_clamped];
            let tail_nonzero = self.digits[keep_clamped + 1..].iter().any(|d| *d != 0);
            match first.cmp(&5) {
                std::cmp::Ordering::Equal if tail_nonzero => std::cmp::Ordering::Greater,
                other => other,
            }
        };
        let last_odd = keep_clamped > 0 && self.digits[keep_clamped - 1] % 2 == 1;
        let up = match mode {
            CEILING => !self.neg,
            FLOOR => self.neg,
            DOWN => false,
            UP => true,
            HALF_DOWN => ordering == std::cmp::Ordering::Greater,
            HALF_UP => ordering != std::cmp::Ordering::Less,
            HALF_ODD => match ordering {
                std::cmp::Ordering::Greater => true,
                std::cmp::Ordering::Equal => !last_odd,
                std::cmp::Ordering::Less => false,
            },
            _ => match ordering {
                std::cmp::Ordering::Greater => true,
                std::cmp::Ordering::Equal => last_odd,
                std::cmp::Ordering::Less => false,
            },
        };
        let unit_point = -fraction_digits + 1;
        self.digits.truncate(keep_clamped);
        if up {
            if keep_clamped == 0 {
                self.digits = vec![1];
                self.point = unit_point;
            } else {
                let mut index = keep_clamped;
                loop {
                    if index == 0 {
                        self.digits.insert(0, 1);
                        self.point += 1;
                        break;
                    }
                    index -= 1;
                    if self.digits[index] == 9 {
                        self.digits[index] = 0;
                    } else {
                        self.digits[index] += 1;
                        break;
                    }
                }
            }
        }
        self.normalize();
    }

    pub fn integer_digits(&self) -> String {
        if self.point <= 0 {
            return String::new();
        }
        (0..self.point as usize).map(|i| (b'0' + self.digits.get(i).copied().unwrap_or(0)) as char).collect()
    }

    pub fn fraction_digits(&self) -> String {
        let mut out = String::new();
        for _ in 0..(-self.point).max(0) {
            out.push('0');
        }
        let start = self.point.max(0) as usize;
        out.extend(self.digits.iter().skip(start).map(|d| (b'0' + d) as char));
        out
    }

    pub fn to_f64(&self) -> f64 {
        if self.is_zero() {
            return if self.neg { -0.0 } else { 0.0 };
        }
        let digits: String = self.digits.iter().map(|d| (b'0' + d) as char).collect();
        let value = format!("0.{digits}e{}", self.point).parse::<f64>().unwrap_or(0.0);
        if self.neg { -value } else { value }
    }

    pub fn to_i128(&self) -> Option<i128> {
        let mut value: i128 = 0;
        for i in 0..self.point.max(0) as usize {
            value = value.checked_mul(10)?.checked_add(self.digits.get(i).copied().unwrap_or(0) as i128)?;
        }
        Some(if self.neg { -value } else { value })
    }
}
