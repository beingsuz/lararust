use std::sync::Mutex;

static DETERMINISTIC: Mutex<Option<i64>> = Mutex::new(None);

pub fn set_deterministic(seed: Option<i64>) {
    *DETERMINISTIC.lock().expect("rng") = seed;
}

pub fn is_deterministic() -> bool {
    DETERMINISTIC.lock().expect("rng").is_some()
}

pub fn deterministic_next() -> Option<i64> {
    let mut state = DETERMINISTIC.lock().expect("rng");
    let current = (*state)?;
    let next = (current * 1_103_515_245 + 12_345) & 0x7fff_ffff;
    *state = Some(next);
    Some(next)
}
