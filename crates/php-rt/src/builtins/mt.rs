use std::cell::RefCell;

use super::args::Args;
use crate::{Result, Value};

const N: usize = 624;
const M: usize = 397;

struct Engine {
    state: [u32; N],
    next: usize,
    left: usize,
    legacy: bool,
}

thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
}

fn twist(m: u32, u: u32, v: u32, legacy: bool) -> u32 {
    let mixed = (u & 0x8000_0000) | (v & 0x7fff_ffff);
    let low = if legacy { u } else { v };
    m ^ (mixed >> 1) ^ ((0u32.wrapping_sub(low & 1)) & 0x9908_b0df)
}

impl Engine {
    fn seeded(seed: u32, legacy: bool) -> Self {
        let mut state = [0u32; N];
        state[0] = seed;
        for i in 1..N {
            state[i] = 1_812_433_253u32.wrapping_mul(state[i - 1] ^ (state[i - 1] >> 30)).wrapping_add(i as u32);
        }
        let mut engine = Self { state, next: 0, left: 0, legacy };
        engine.reload();
        engine
    }

    fn reload(&mut self) {
        let s = &mut self.state;
        let legacy = self.legacy;
        for i in 0..N - M {
            s[i] = twist(s[i + M], s[i], s[i + 1], legacy);
        }
        for i in N - M..N - 1 {
            s[i] = twist(s[i + M - N], s[i], s[i + 1], legacy);
        }
        s[N - 1] = twist(s[M - 1], s[N - 1], s[0], legacy);
        self.left = N;
        self.next = 0;
    }

    fn next_u32(&mut self) -> u32 {
        if self.left == 0 {
            self.reload();
        }
        self.left -= 1;
        let mut s1 = self.state[self.next];
        self.next += 1;
        s1 ^= s1 >> 11;
        s1 ^= (s1 << 7) & 0x9d2c_5680;
        s1 ^= (s1 << 15) & 0xefc6_0000;
        s1 ^ (s1 >> 18)
    }

    fn next_u64(&mut self) -> u64 {
        let low = u64::from(self.next_u32());
        (u64::from(self.next_u32()) << 32) | low
    }

    fn range32(&mut self, umax: u32) -> u32 {
        let mut result = self.next_u32();
        if umax == u32::MAX {
            return result;
        }
        let umax = umax + 1;
        if umax & (umax - 1) == 0 {
            return result & (umax - 1);
        }
        let limit = u32::MAX - (u32::MAX % umax) - 1;
        while result > limit {
            result = self.next_u32();
        }
        result % umax
    }

    fn range64(&mut self, umax: u64) -> u64 {
        let mut result = self.next_u64();
        if umax == u64::MAX {
            return result;
        }
        let umax = umax + 1;
        if umax & (umax - 1) == 0 {
            return result & (umax - 1);
        }
        let limit = u64::MAX - (u64::MAX % umax) - 1;
        while result > limit {
            result = self.next_u64();
        }
        result % umax
    }
}

pub fn is_seeded() -> bool {
    ENGINE.with(|e| e.borrow().is_some())
}

pub fn reset() {
    ENGINE.with(|e| *e.borrow_mut() = None);
}

pub fn next_31() -> Option<i64> {
    ENGINE.with(|e| e.borrow_mut().as_mut().map(|engine| i64::from(engine.next_u32() >> 1)))
}

pub fn range(min: i64, max: i64) -> Option<i64> {
    ENGINE.with(|e| {
        let mut slot = e.borrow_mut();
        let engine = slot.as_mut()?;
        if engine.legacy {
            let n = f64::from(engine.next_u32() >> 1);
            let scaled = ((max as f64) - (min as f64) + 1.0) * (n / 2_147_483_648.0);
            return Some(min.wrapping_add(scaled as i64));
        }
        let umax = (max as i128 - min as i128) as u64;
        let offset = if umax > u64::from(u32::MAX) { engine.range64(umax) } else { u64::from(engine.range32(umax as u32)) };
        Some((min as i128 + i128::from(offset)) as i64)
    })
}

pub fn mt_srand(args: &[Value]) -> Result<Value> {
    let a = Args::new("mt_srand", args);
    let seed = if a.present(0) { a.int(0, "seed")? as u32 } else { super::crypto::random_bytes_vec(4).iter().fold(0u32, |acc, b| (acc << 8) | u32::from(*b)) };
    let legacy = a.int_or(1, "mode", 0)? == 1;
    ENGINE.with(|e| *e.borrow_mut() = Some(Engine::seeded(seed, legacy)));
    Ok(Value::Null)
}

pub fn mt_getrandmax(_: &[Value]) -> Result<Value> {
    Ok(Value::Int(2_147_483_647))
}
