mod array;
mod builder;
mod coerce;
mod consts;
mod exception;
mod callable;
mod convert;
mod error;
pub mod object;
mod ops;
mod value;

pub mod builtins;

pub use array::{Array, Key};
pub use builder::{ArrayBuilder, spread_args};
pub use coerce::coerce_return;
pub use consts::constant;
pub use exception::ExceptionObject;
pub use callable::{Closure, arg, invoke, invoke_ref};
pub use error::{Error, Result, unsupported};
pub use object::{BoxFuture, Object, ObjectRef};
pub use value::Value;

#[macro_export]
macro_rules! arr {
    () => { $crate::Value::Array(::std::sync::Arc::new($crate::Array::new())) };
    ($($k:expr => $v:expr),+ $(,)?) => {{
        let mut a = $crate::Array::new();
        $(a.insert($crate::Value::from($k), $crate::Value::from($v));)+
        $crate::Value::Array(::std::sync::Arc::new(a))
    }};
    ($($v:expr),+ $(,)?) => {{
        let mut a = $crate::Array::new();
        $(a.push($crate::Value::from($v));)+
        $crate::Value::Array(::std::sync::Arc::new(a))
    }};
}
