mod dll;
mod fixed;
mod heap;
mod storage;

use std::any::Any;
use std::sync::Mutex;

use crate::class::{ClassDef, MethodFn, insert_class, put, raw_prop};
use crate::{Array, Error, Key, MethodInfo, Object, ObjectRef, Value, Visibility};

pub struct Holder<T>(Mutex<T>);

impl<T: Clone + Send + 'static> Object for Holder<T> {
    fn class(&self) -> &str {
        "__SplState"
    }

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn clone_object(&self) -> Option<Value> {
        let copy = self.0.lock().expect("spl state").clone();
        Some(Value::Object(ObjectRef::new(Holder(Mutex::new(copy)))))
    }
}

pub fn with<T: Default + Clone + Send + 'static, R>(this: &Value, f: impl FnOnce(&mut T) -> R) -> R {
    let holder = match raw_prop(this, "__state") {
        Some(Value::Object(o)) => o,
        _ => {
            let created = ObjectRef::new(Holder(Mutex::new(T::default())));
            put(this, "__state", Value::Object(created.clone()));
            created
        }
    };
    let cell = holder.0.as_any().and_then(|any| any.downcast_ref::<Holder<T>>()).expect("spl state type");
    let mut guard = cell.0.lock().expect("spl state");
    f(&mut guard)
}

pub fn runtime(message: impl Into<String>) -> Error {
    Error::of("RuntimeException", message)
}

pub fn given(value: &Value) -> String {
    crate::fs::args::given(value)
}

pub fn public(class: &'static str, func: MethodFn) -> Option<MethodInfo> {
    Some(MethodInfo { func, is_static: false, visibility: Visibility::Public, class })
}

pub fn protected(class: &'static str, func: MethodFn) -> Option<MethodInfo> {
    Some(MethodInfo { func, is_static: false, visibility: Visibility::Protected, class })
}

pub fn static_method(class: &'static str, func: MethodFn) -> Option<MethodInfo> {
    Some(MethodInfo { func, is_static: true, visibility: Visibility::Public, class })
}

pub fn int_index(value: &Value) -> Option<i64> {
    match value {
        Value::Int(i) => Some(*i),
        Value::Bool(b) => Some(i64::from(*b)),
        Value::Float(f) if f.is_finite() => Some(*f as i64),
        Value::Str(s) => match Key::from_str(s) {
            Key::Int(i) => Some(i),
            Key::Str(_) => None,
        },
        _ => None,
    }
}

fn unmangled(name: &str) -> &str {
    match name.strip_prefix('\0') {
        Some(rest) => rest.split_once('\0').map_or(rest, |(_, plain)| plain),
        None => name,
    }
}

pub fn members(this: &Value) -> Array {
    let class = this.object().map(|o| o.class().to_owned()).unwrap_or_default();
    let mut out = Array::new();
    if let Some(Value::Array(props)) = crate::class::declared_props(this) {
        for (key, value) in props.iter() {
            let name = key.to_string();
            let shown = if name.starts_with('\0') { name } else { crate::class::mangled_property(&class, &name) };
            out.insert_key(Key::Str(shown), value.clone());
        }
    }
    out
}

pub fn restore_members(this: &Value, members: &Value) {
    if let Value::Array(items) = members {
        for (key, value) in items.iter() {
            put(this, unmangled(&key.to_string()), value.clone());
        }
    }
}

pub fn class_of(this: &Value) -> String {
    this.object().map(|o| o.class().to_owned()).unwrap_or_default()
}

pub fn is_native_method(this: &Value, method: &str, natives: &[&str]) -> bool {
    crate::class::find_method(&class_of(this), method).is_none_or(|info| natives.contains(&info.class))
}

macro_rules! interface {
    ($ident:ident, $name:literal $(, $parent:literal)*) => {
        static $ident: ClassDef = ClassDef { is_interface: true, interfaces: &[$($parent),*], ..ClassDef::new($name) };
    };
}

interface!(SPL_SUBJECT, "SplSubject");
interface!(SPL_OBSERVER, "SplObserver");

pub fn register() {
    insert_class(&SPL_SUBJECT);
    insert_class(&SPL_OBSERVER);
    dll::register();
    heap::register();
    storage::register();
    fixed::register();
}
