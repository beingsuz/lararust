use super::args::Args;
use super::diag::warning;
use crate::class::{class, registered_classes};
use crate::{Array, Error, Result, Value, Visibility};

fn name_of(value: &Value) -> Option<String> {
    match value {
        Value::Object(o) => Some(o.class().to_owned()),
        Value::Str(s) => Some(s.trim_start_matches('\\').to_owned()),
        _ => None,
    }
}

fn names_map(names: impl IntoIterator<Item = String>) -> Value {
    let mut out = Array::new();
    for name in names {
        out.insert(Value::from(name.as_str()), Value::from(name.as_str()));
    }
    Value::from(out)
}

pub fn class_alias(args: &[Value]) -> Result<Value> {
    let a = Args::new("class_alias", args);
    let original = a.string(0, "class")?;
    let alias = a.string(1, "alias")?;
    let alias = alias.trim_start_matches('\\');
    if class(&original).is_none() {
        return Err(warning(format!("class_alias(): Class \"{}\" not found", original.trim_start_matches('\\'))));
    }
    if class(alias).is_some() {
        return Err(warning(format!("Cannot declare class {alias}, because the name is already in use")));
    }
    Ok(Value::Bool(crate::class::alias_class(&original, alias)))
}

pub fn class_parents(args: &[Value]) -> Result<Value> {
    let subject = args.first().cloned().unwrap_or_default();
    let Some(name) = name_of(&subject) else {
        return Err(Error::type_error(format!(
            "class_parents(): Argument #1 ($object_or_class) must be of type object|string, {} given",
            subject.type_name()
        )));
    };
    let Some(def) = class(&name) else {
        return Err(warning(format!("class_parents(): Class {name} does not exist and could not be loaded")));
    };
    let mut parents = Vec::new();
    let mut current = def.parent;
    while let Some(parent) = current {
        if parents.len() > 64 {
            break;
        }
        parents.push(class(parent).map_or(parent, |d| d.name).to_owned());
        current = class(parent).and_then(|d| d.parent);
    }
    Ok(names_map(parents))
}

pub fn class_uses(args: &[Value]) -> Result<Value> {
    let subject = args.first().cloned().unwrap_or_default();
    let Some(name) = name_of(&subject) else {
        return Err(Error::type_error(format!(
            "class_uses(): Argument #1 ($object_or_class) must be of type object|string, {} given",
            subject.type_name()
        )));
    };
    let Some(def) = class(&name) else {
        return Err(warning(format!("class_uses(): Class {name} does not exist and could not be loaded")));
    };
    Ok(names_map(def.traits.iter().map(|t| (*t).to_owned())))
}

pub fn trait_exists(args: &[Value]) -> Result<Value> {
    let name = Args::new("trait_exists", args).string(0, "trait")?;
    let wanted = name.trim_start_matches('\\');
    Ok(Value::Bool(
        class(wanted).is_some_and(|def| def.is_trait)
            || registered_classes().iter().any(|def| def.traits.iter().any(|t| t.trim_start_matches('\\').eq_ignore_ascii_case(wanted))),
    ))
}

pub fn get_class_methods(args: &[Value]) -> Result<Value> {
    let subject = args.first().cloned().unwrap_or_default();
    let known = name_of(&subject).filter(|name| class(name).is_some());
    let Some(name) = known else {
        return match &subject {
            Value::Object(_) => Ok(Value::from(Vec::<Value>::new())),
            other => Err(Error::type_error(format!(
                "get_class_methods(): Argument #1 ($object_or_class) must be an object or a valid class name, {} given",
                other.type_name()
            ))),
        };
    };
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for def in crate::class::ancestry(&name) {
        for method in def.method_names {
            let lower = method.to_ascii_lowercase();
            if seen.contains(&lower) {
                continue;
            }
            seen.push(lower.clone());
            if (def.methods)(&lower).is_none_or(|info| info.visibility == Visibility::Public) {
                out.push(Value::from(*method));
            }
        }
    }
    Ok(Value::from(out))
}

pub fn get_class_vars(args: &[Value]) -> Result<Value> {
    let name = Args::new("get_class_vars", args).string(0, "class")?;
    let Some(def) = class(&name) else {
        return Err(Error::type_error(format!("get_class_vars(): Argument #1 ($class) must be a valid class name, {name} given")));
    };
    let instance = crate::class::block_on(crate::class::bare(def))?;
    let props = crate::class::declared_props(&instance).map(|v| v.to_array()).unwrap_or_default();
    let mut out = Array::new();
    for declared in crate::class::ancestry(def.name).iter().rev().flat_map(|d| d.property_names.iter()) {
        if let Some(value) = props.get_key(&crate::Key::from_str(declared)) {
            out.insert(Value::from(*declared), value.clone());
        }
    }
    Ok(Value::from(out))
}
