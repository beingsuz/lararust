pub mod constants;
pub mod args;
pub mod csv;
pub mod funcs;
pub mod path;
pub mod sys;
pub mod stream;
pub mod spl_file;
pub mod spl_iter;
pub mod spl_dir;

use crate::class::insert_class;
use crate::Error;

pub fn register() {
    spl_iter::register();
    spl_file::register();
    spl_dir::register();
}

pub fn warning(message: impl Into<String>) -> Error {
    Error::of("ErrorException", message)
}

pub fn text(bytes: Vec<u8>) -> String {
    match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    }
}

#[allow(dead_code)]
pub(crate) fn insert(def: &'static crate::ClassDef) {
    insert_class(def);
}

macro_rules! native {
    (|$c:pat_param, $a:pat_param| $body:expr) => {
        (|$c: crate::Ctx, $a: Vec<crate::Value>| -> crate::BoxFuture<'static, crate::Result<crate::Value>> {
            Box::pin(async move { $body })
        }) as crate::class::MethodFn
    };
}

pub(crate) use native;

pub(crate) fn method(class: &'static str, func: crate::class::MethodFn) -> Option<crate::MethodInfo> {
    Some(crate::MethodInfo { func, is_static: false, visibility: crate::Visibility::Public, class })
}

pub(crate) fn arg(args: &[crate::Value], i: usize) -> crate::Value {
    args.get(i).cloned().unwrap_or_default()
}

pub(crate) fn bool_value(value: bool) -> crate::Value {
    crate::Value::Bool(value)
}

pub(crate) fn prop_array(this: &crate::Value, name: &str) -> crate::Array {
    match this.prop(name) {
        crate::Value::Array(a) => (*a).clone(),
        _ => crate::Array::new(),
    }
}

pub(crate) fn exception(class: &str, message: impl Into<String>) -> Error {
    Error::of(class, message)
}

macro_rules! constants_of {
    ($class:literal) => {
        |name: String| -> crate::BoxFuture<'static, crate::Result<Option<crate::Value>>> {
            Box::pin(async move { Ok(crate::fs::constants::class_constant($class, &name).map(crate::Value::Int)) })
        }
    };
}

pub(crate) use constants_of;
