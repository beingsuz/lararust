use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

static TEST_NOW: Mutex<Option<(i64, u32)>> = Mutex::new(None);

pub fn set_test_now(now: Option<(i64, u32)>) {
    *TEST_NOW.lock().expect("test clock") = now;
}

pub fn test_now() -> Option<(i64, u32)> {
    *TEST_NOW.lock().expect("test clock")
}

pub fn now() -> (i64, u32) {
    if let Some(frozen) = test_now() {
        return frozen;
    }
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    (elapsed.as_secs() as i64, elapsed.subsec_micros())
}
