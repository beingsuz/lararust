mod array;
pub mod bound;
mod builder;
pub mod sapi;
pub mod reflection;
mod builtin_classes;
pub mod clock;
pub mod datetime;
pub mod dom;
pub mod intl;
pub mod class;
pub mod fs;
pub mod net;
pub mod spl;
pub mod coerce;
mod consts;
mod exception;
mod generator;
mod iter;
mod literal;
mod location;
mod callable;
mod convert;
mod error;
pub mod object;
mod ops;
mod value;
mod vars;
mod weak;
mod fiber;
pub mod frames;
pub mod named;

pub mod builtins;
pub mod bytes;

pub use array::{Array, Key};
pub use literal::{literal, literal_with};
pub use class::{ClassDef, Ctx, Instance, MethodFn, MethodInfo, Visibility};
pub use builder::{ArrayBuilder, spread_args};
pub use coerce::coerce_return;
pub use consts::constant;
pub use exception::ExceptionObject;
pub use generator::{Generator, Yielder};
pub use iter::Iter;
pub use location::{Location, LocationGuard};
pub use callable::{Closure, Resolver, arg, invoke, invoke_ref, invoke_refs, set_function_exists, set_function_list, set_resolver};
pub use error::{Error, Result, throw_value, unsupported};
pub use object::{BoxFuture, Object, ObjectRef};
pub use value::{Value, dim_slot, dim_take, set_index, unset_index};
pub use vars::VarTable;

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

#[derive(Debug, Clone)]
pub enum Flow {
    Normal,
    Return(Value),
    Jump(usize),
}
