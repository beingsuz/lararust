use std::sync::Arc;

use crate::{Error, Result, Value, arg};

fn class_name_of(value: &Value) -> Option<String> {
    match value {
        Value::Object(o) => Some(o.class().to_owned()),
        Value::Str(s) => Some(s.trim_start_matches('\\').to_owned()),
        _ => None,
    }
}

pub fn get_class(args: &[Value]) -> Result<Value> {
    match args.first() {
        Some(Value::Object(o)) => Ok(Value::from(o.class())),
        Some(other) => Err(Error::type_error(format!(
            "get_class(): Argument #1 ($object) must be of type object, {} given",
            other.type_name()
        ))),
        None => Err(Error::of("Error", "get_class() without arguments must be called from within a class")),
    }
}

pub fn get_parent_class(args: &[Value]) -> Result<Value> {
    let parent = class_name_of(&arg(args, 0))
        .and_then(|name| crate::class::class(&name))
        .and_then(|def| def.parent);
    Ok(parent.map_or(Value::Bool(false), Value::from))
}

pub fn method_exists(args: &[Value]) -> Result<Value> {
    let Some(class) = class_name_of(&arg(args, 0)) else { return Ok(Value::Bool(false)) };
    let method = arg(args, 1).to_php_string();
    Ok(Value::Bool(
        crate::class::find_method(&class, &method).is_some() || crate::class::find_method_meta(&class, &method).is_some(),
    ))
}

pub fn property_exists(args: &[Value]) -> Result<Value> {
    let name = arg(args, 1).to_php_string();
    let subject = arg(args, 0);
    let declared = |class_name: &str| crate::class::ancestry(class_name).iter().any(|def| def.property_names.contains(&name.as_str()));
    Ok(Value::Bool(match &subject {
        Value::Object(o) => {
            declared(o.class())
                || crate::class::raw_props(&subject)
                    .or_else(|| o.to_array())
                    .is_some_and(|props| props.as_array().is_some_and(|a| a.contains_key(&Value::from(name.as_str()))))
        }
        Value::Str(class_name) => declared(class_name),
        _ => false,
    }))
}

pub fn class_exists(args: &[Value]) -> Result<Value> {
    let name = arg(args, 0).to_php_string();
    Ok(Value::Bool(crate::class::class(&name).is_some_and(|d| !d.is_interface && !d.is_trait)))
}

pub fn interface_exists(args: &[Value]) -> Result<Value> {
    let name = arg(args, 0).to_php_string();
    Ok(Value::Bool(crate::class::class(&name).is_some_and(|d| d.is_interface)))
}

pub fn enum_exists(args: &[Value]) -> Result<Value> {
    let name = arg(args, 0).to_php_string();
    Ok(Value::Bool(crate::class::class(&name).is_some_and(|d| d.interfaces.contains(&"UnitEnum"))))
}

pub fn is_a(args: &[Value]) -> Result<Value> {
    let target = arg(args, 1).to_php_string();
    let allow_string = arg(args, 2).truthy();
    Ok(Value::Bool(match arg(args, 0) {
        Value::Object(o) => o.instance_of(&target) || crate::class::is_a(o.class(), &target),
        Value::Str(name) if allow_string => crate::class::is_a(&name, &target),
        _ => false,
    }))
}

pub fn is_subclass_of(args: &[Value]) -> Result<Value> {
    let target = arg(args, 1).to_php_string();
    let Some(class) = class_name_of(&arg(args, 0)) else { return Ok(Value::Bool(false)) };
    Ok(Value::Bool(!crate::object::same_class(&class, &target) && crate::class::is_a(&class, &target)))
}

pub fn get_object_vars(args: &[Value]) -> Result<Value> {
    match arg(args, 0) {
        ref value @ Value::Object(ref o) => Ok(crate::class::declared_props(value)
            .or_else(|| o.to_array())
            .unwrap_or_else(|| Value::from(Vec::<Value>::new()))),
        other => Err(Error::type_error(format!(
            "get_object_vars(): Argument #1 ($object) must be of type object, {} given",
            other.type_name()
        ))),
    }
}

pub fn spl_object_id(args: &[Value]) -> Result<Value> {
    match arg(args, 0) {
        Value::Object(o) => Ok(Value::Int(Arc::as_ptr(&o.0) as *const () as usize as i64)),
        other => Err(Error::type_error(format!(
            "spl_object_id(): Argument #1 ($object) must be of type object, {} given",
            other.type_name()
        ))),
    }
}

pub fn spl_object_hash(args: &[Value]) -> Result<Value> {
    let id = spl_object_id(args)?.to_int();
    Ok(Value::Str(format!("{id:032x}")))
}

pub fn class_implements(args: &[Value]) -> Result<Value> {
    let Some(class) = class_name_of(&arg(args, 0)) else { return Ok(Value::Bool(false)) };
    let mut found = crate::Array::new();
    let mut pending: Vec<String> = crate::class::ancestry(&class).iter().flat_map(|d| d.interfaces.iter().map(|i| (*i).to_owned())).collect();
    while let Some(interface) = pending.pop() {
        if found.contains_key(&Value::from(interface.as_str())) {
            continue;
        }
        found.insert(Value::from(interface.as_str()), Value::from(interface.as_str()));
        if let Some(def) = crate::class::class(&interface) {
            pending.extend(def.interfaces.iter().map(|i| (*i).to_owned()));
        }
    }
    Ok(Value::from(found))
}
