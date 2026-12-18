use std::cell::RefCell;

use crate::{Array, Value};

struct Frame {
    class: &'static str,
    function: &'static str,
    file: &'static str,
    line: u32,
    this: Value,
}

thread_local! {
    static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
}

pub struct Guard(usize);

impl Drop for Guard {
    fn drop(&mut self) {
        FRAMES.with(|frames| frames.borrow_mut().truncate(self.0));
    }
}

pub fn enter(class: &'static str, function: &'static str, file: &'static str, line: u32, this: &Value) -> Guard {
    FRAMES.with(|frames| {
        let mut frames = frames.borrow_mut();
        let depth = frames.len();
        frames.push(Frame { class, function, file, line, this: this.clone() });
        Guard(depth)
    })
}

pub fn reset() {
    FRAMES.with(|frames| frames.borrow_mut().clear());
}

pub fn backtrace(options: i64, limit: usize) -> Value {
    let with_object = options & 1 != 0;
    let with_args = options & 2 == 0;
    FRAMES.with(|frames| {
        let frames = frames.borrow();
        let mut out = Array::new();
        for frame in frames.iter().rev() {
            if limit > 0 && out.len() >= limit {
                break;
            }
            let mut entry = Array::new();
            entry.insert(Value::from("file"), Value::from(crate::sapi::path(frame.file)));
            entry.insert(Value::from("line"), Value::Int(frame.line as i64));
            entry.insert(Value::from("function"), Value::from(frame.function));
            if !frame.class.is_empty() {
                entry.insert(Value::from("class"), Value::from(frame.class));
                if with_object && matches!(frame.this, Value::Object(_)) {
                    entry.insert(Value::from("object"), frame.this.clone());
                }
                entry.insert(Value::from("type"), Value::from(if matches!(frame.this, Value::Object(_)) { "->" } else { "::" }));
            }
            if with_args {
                entry.insert(Value::from("args"), Value::from(Array::new()));
            }
            out.push(Value::from(entry));
        }
        Value::from(out)
    })
}
