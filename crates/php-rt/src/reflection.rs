use crate::bound::BoundClosure;
use crate::class::{
    ClassDef, Ctx, MethodInfo, MethodMeta, ParamMeta, PropMeta, Visibility, bare, class, default_props, find_method,
    find_method_meta, flags, insert_class, instantiate, is_a, put, raw_prop,
};
use crate::object::{BoxFuture, same_class};
use crate::{Array, Error, Key, Result, Value, arg};

const TARGET_CLASS: i64 = 1;
const TARGET_FUNCTION: i64 = 2;
const TARGET_METHOD: i64 = 4;
const TARGET_PROPERTY: i64 = 8;
const TARGET_CLASS_CONSTANT: i64 = 16;
const TARGET_PARAMETER: i64 = 32;
const IS_INSTANCEOF: i64 = 2;

fn reflection_error(message: String) -> Error {
    Error::of("ReflectionException", message)
}

fn class_name_of(value: &Value) -> String {
    match value {
        Value::Object(o) => o.class().to_owned(),
        other => other.to_php_string().trim_start_matches('\\').to_owned(),
    }
}

fn class_of(value: &Value) -> Result<&'static ClassDef> {
    let name = class_name_of(value);
    class(&name).ok_or_else(|| reflection_error(format!("Class \"{name}\" does not exist")))
}

fn stored_class(ctx: &Ctx) -> Result<&'static ClassDef> {
    class_of(&ctx.this.prop("name").clone().coalesce(|| ctx.this.prop("class")))
}

fn declaring(ctx: &Ctx) -> Result<&'static ClassDef> {
    class_of(&ctx.this.prop("class"))
}

async fn make(class_name: &str, props: Vec<(&str, Value)>) -> Result<Value> {
    let def = class(class_name).ok_or_else(|| reflection_error(format!("Class \"{class_name}\" does not exist")))?;
    let object = bare(def).await?;
    for (name, value) in props {
        put(&object, name, value);
    }
    Ok(object)
}

async fn reflect_class(def: &'static ClassDef) -> Result<Value> {
    make("ReflectionClass", vec![("name", Value::from(def.name))]).await
}

async fn reflect_method(def: &'static ClassDef, meta: &MethodMeta) -> Result<Value> {
    make("ReflectionMethod", vec![("name", Value::from(meta.name)), ("class", Value::from(def.name))]).await
}

async fn reflect_property(def: &'static ClassDef, prop: &PropMeta) -> Result<Value> {
    make("ReflectionProperty", vec![("name", Value::from(prop.name)), ("class", Value::from(def.name))]).await
}

async fn reflect_constant(def: &'static ClassDef, name: &str) -> Result<Value> {
    make("ReflectionClassConstant", vec![("name", Value::from(name)), ("class", Value::from(def.name))]).await
}

fn short_name(name: &str) -> &str {
    name.rsplit('\\').next().unwrap_or(name)
}

fn filter_arg(args: &[Value]) -> Option<u32> {
    match args.first() {
        None | Some(Value::Null) => None,
        Some(value) => Some(value.to_int() as u32),
    }
}

fn interned(name: &str) -> &'static str {
    static NAMES: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut names = NAMES.lock().expect("names");
    if let Some(found) = names.iter().find(|n| **n == name) {
        return found;
    }
    let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
    names.push(leaked);
    leaked
}

fn visibility_bits(visibility: Visibility) -> u32 {
    match visibility {
        Visibility::Public => flags::PUBLIC,
        Visibility::Protected => flags::PROTECTED,
        Visibility::Private => flags::PRIVATE,
    }
}

fn own_method(def: &'static ClassDef, name: &str) -> Option<MethodMeta> {
    (def.method_meta)(&name.to_ascii_lowercase())
}

fn method_flags(def: &'static ClassDef, meta: &MethodMeta) -> u32 {
    if meta.flags != 0 {
        return meta.flags;
    }
    let mut bits = if meta.is_abstract { flags::ABSTRACT } else { 0 };
    match (def.methods)(&meta.name.to_ascii_lowercase()) {
        Some(info) => {
            bits |= visibility_bits(info.visibility);
            if info.is_static {
                bits |= flags::STATIC;
            }
        }
        None => bits |= flags::PUBLIC,
    }
    bits
}

fn has_name<T>(list: &[(&'static ClassDef, T)], name: &str, get: impl Fn(&T) -> &str) -> bool {
    list.iter().any(|(_, item)| get(item).eq_ignore_ascii_case(name))
}

fn ordered_methods(def: &'static ClassDef) -> Vec<(&'static ClassDef, MethodMeta)> {
    let own: Vec<MethodMeta> = def.method_names.iter().filter_map(|n| own_method(def, n)).collect();
    let mut out: Vec<(&'static ClassDef, MethodMeta)> = Vec::new();
    for meta in own.iter().filter(|m| m.flags & flags::FROM_TRAIT == 0) {
        if !has_name(&out, meta.name, |m| m.name) {
            out.push((def, *meta));
        }
    }
    if let Some(parent) = def.parent.and_then(class) {
        for (owner, meta) in ordered_methods(parent) {
            if method_flags(owner, &meta) & flags::PRIVATE != 0 || has_name(&out, meta.name, |m| m.name) {
                continue;
            }
            match own.iter().find(|o| o.name.eq_ignore_ascii_case(meta.name)) {
                Some(mine) => out.push((def, *mine)),
                None => out.push((owner, meta)),
            }
        }
    }
    for meta in &own {
        if !has_name(&out, meta.name, |m| m.name) {
            out.push((def, *meta));
        }
    }
    for interface in def.interfaces.iter().filter_map(|i| class(i)) {
        for (owner, meta) in ordered_methods(interface) {
            if !has_name(&out, meta.name, |m| m.name) {
                out.push((owner, meta));
            }
        }
    }
    out
}

fn lookup_method(def: &'static ClassDef, name: &str) -> Option<(&'static ClassDef, MethodMeta)> {
    if let Some(found) = ordered_methods(def).into_iter().find(|(_, m)| m.name.eq_ignore_ascii_case(name)) {
        return Some(found);
    }
    if let Some(found) = find_method_meta(def.name, name) {
        return Some(found);
    }
    let info = find_method(def.name, name)?;
    let owner = class(info.class).unwrap_or(def);
    let mut bits = visibility_bits(info.visibility);
    if info.is_static {
        bits |= flags::STATIC;
    }
    let meta = MethodMeta { name: interned(name), params: &[], return_type: None, defaults: None, is_abstract: false, flags: bits };
    Some((owner, meta))
}

fn own_props(def: &'static ClassDef) -> Vec<PropMeta> {
    if !def.properties.is_empty() {
        return def.properties.to_vec();
    }
    def.property_names
        .iter()
        .map(|name| {
            let visibility = def
                .property_visibility
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| visibility_bits(*v))
                .unwrap_or(flags::PUBLIC);
            PropMeta::new(name, visibility | flags::HAS_DEFAULT, None)
        })
        .collect()
}

fn ordered_props(def: &'static ClassDef) -> Vec<(&'static ClassDef, PropMeta)> {
    let own = own_props(def);
    let mut out: Vec<(&'static ClassDef, PropMeta)> = Vec::new();
    let present = |out: &Vec<(&'static ClassDef, PropMeta)>, name: &str| out.iter().any(|(_, p)| p.name == name);
    for prop in own.iter().filter(|p| !p.has(flags::FROM_TRAIT)) {
        if !present(&out, prop.name) {
            out.push((def, *prop));
        }
    }
    if let Some(parent) = def.parent.and_then(class) {
        for (owner, prop) in ordered_props(parent) {
            if prop.has(flags::PRIVATE) || present(&out, prop.name) {
                continue;
            }
            match own.iter().find(|o| o.name == prop.name) {
                Some(mine) => out.push((def, *mine)),
                None => out.push((owner, prop)),
            }
        }
    }
    for prop in &own {
        if !present(&out, prop.name) {
            out.push((def, *prop));
        }
    }
    out
}

fn declared_anywhere(def: &'static ClassDef, name: &str) -> bool {
    crate::class::ancestry(def.name).iter().any(|level| own_props(level).iter().any(|p| p.name == name))
}

fn lookup_property(def: &'static ClassDef, name: &str) -> Option<(&'static ClassDef, PropMeta)> {
    ordered_props(def).into_iter().find(|(_, p)| p.name == name)
}

fn constant_modifiers(def: &'static ClassDef, name: &str) -> u32 {
    def.constant_flags.iter().find(|(n, _)| *n == name).map(|(_, f)| *f).unwrap_or(flags::PUBLIC)
}

fn ordered_constants(def: &'static ClassDef) -> Vec<(&'static ClassDef, &'static str)> {
    let mut out: Vec<(&'static ClassDef, &'static str)> = def.constant_names.iter().map(|n| (def, *n)).collect();
    let present = |out: &Vec<(&'static ClassDef, &'static str)>, name: &str| out.iter().any(|(_, n)| *n == name);
    let mut inherited: Vec<&'static ClassDef> = def.parent.and_then(class).into_iter().collect();
    inherited.extend(def.interfaces.iter().filter_map(|i| class(i)));
    for source in inherited {
        for (owner, name) in ordered_constants(source) {
            if constant_modifiers(owner, name) & flags::PRIVATE == 0 && !present(&out, name) {
                out.push((owner, name));
            }
        }
    }
    out
}

async fn constant_value(def: &'static ClassDef, name: &str) -> Result<Value> {
    Ok((def.constants)(name.to_owned()).await?.unwrap_or_default())
}

fn is_enum(def: &'static ClassDef) -> bool {
    def.interfaces.contains(&"UnitEnum")
}

fn is_abstract_class(def: &'static ClassDef) -> bool {
    def.is_abstract || def.method_names.iter().filter_map(|n| own_method(def, n)).any(|m| m.is_abstract)
}

async fn attribute_list(source: Option<BoxFuture<'static, Result<Value>>>) -> Result<Vec<(String, Value)>> {
    let Some(source) = source else { return Ok(Vec::new()) };
    Ok(source.await?.iter().into_iter().map(|(_, item)| (item.index(0).to_php_string(), item.index(1))).collect())
}

async fn class_attribute_list(def: &'static ClassDef) -> Result<Vec<(String, Value)>> {
    attribute_list(def.attributes.map(|f| f())).await
}

async fn member_attribute_list(def: &'static ClassDef, key: String) -> Result<Vec<(String, Value)>> {
    attribute_list(def.member_attributes.map(|f| f(key))).await
}

async fn attribute_objects(list: Vec<(String, Value)>, args: &[Value], target: i64) -> Result<Value> {
    let filter = match args.first() {
        None | Some(Value::Null) => None,
        Some(value) => Some(value.to_php_string().trim_start_matches('\\').to_owned()),
    };
    let instance_of = args.get(1).is_some_and(|f| f.to_int() & IS_INSTANCEOF != 0);
    let mut out = Vec::new();
    for (name, arguments) in &list {
        if let Some(filter) = &filter {
            let matched = if instance_of { is_a(name, filter) } else { same_class(name, filter) };
            if !matched {
                continue;
            }
        }
        let repeated = list.iter().filter(|(other, _)| same_class(other, name)).count() > 1;
        out.push(
            make(
                "ReflectionAttribute",
                vec![
                    ("__name", Value::from(name.as_str())),
                    ("__args", arguments.clone()),
                    ("__target", Value::from(target)),
                    ("__repeated", Value::Bool(repeated)),
                ],
            )
            .await?,
        );
    }
    Ok(Value::from(out))
}

fn split_top(text: &str, separator: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0;
    let mut start = 0;
    for (i, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            c if c == separator && depth == 0 => {
                parts.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
}

const BUILTIN_TYPES: &[&str] = &[
    "int", "float", "string", "bool", "array", "callable", "iterable", "object", "mixed", "void", "null", "never",
    "false", "true",
];

const BUILTIN_ORDER: &[&str] = &[
    "static", "callable", "iterable", "object", "array", "string", "int", "float", "bool", "false", "true", "void",
    "never",
];

async fn named_type(name: &str, nullable: bool) -> Result<Value> {
    make("ReflectionNamedType", vec![("__type", Value::from(name)), ("__nullable", Value::Bool(nullable))]).await
}

async fn intersection_type(text: &str) -> Result<Value> {
    let mut types = Vec::new();
    for part in text.trim_matches(|c| c == '(' || c == ')').split('&') {
        types.push(named_type(part, false).await?);
    }
    make("ReflectionIntersectionType", vec![("__types", Value::from(types)), ("__nullable", Value::Bool(false))]).await
}

async fn type_object(type_name: Option<&str>) -> Result<Value> {
    let Some(text) = type_name else { return Ok(Value::Null) };
    if let Some(inner) = text.strip_prefix('?') {
        return named_type(inner, true).await;
    }
    let parts = split_top(text, '|');
    if parts.len() == 1 {
        if text.contains('&') {
            return intersection_type(text).await;
        }
        return named_type(text, text == "null" || text == "mixed").await;
    }
    let has_null = parts.contains(&"null");
    let others: Vec<&str> = parts.iter().copied().filter(|p| *p != "null").collect();
    if has_null && others.len() == 1 && !others[0].contains('&') {
        return named_type(others[0], true).await;
    }
    let mut ordered: Vec<&str> = others.iter().copied().filter(|p| !BUILTIN_ORDER.contains(p)).collect();
    ordered.extend(BUILTIN_ORDER.iter().copied().filter(|b| others.contains(b)));
    let mut types = Vec::new();
    for part in ordered {
        types.push(if part.contains('&') { intersection_type(part).await? } else { named_type(part, false).await? });
    }
    if has_null {
        types.push(named_type("null", true).await?);
    }
    make("ReflectionUnionType", vec![("__types", Value::from(types)), ("__nullable", Value::Bool(has_null))]).await
}

fn type_string(value: &Value) -> String {
    let Value::Object(o) = value else { return String::new() };
    match o.class() {
        "ReflectionNamedType" => {
            let name = value.prop("__type").to_php_string();
            if value.prop("__nullable").truthy() && name != "mixed" && name != "null" {
                format!("?{name}")
            } else {
                name
            }
        }
        "ReflectionIntersectionType" => {
            let names: Vec<String> = value.prop("__types").iter().into_iter().map(|(_, t)| type_string(&t)).collect();
            names.join("&")
        }
        _ => {
            let names: Vec<String> = value
                .prop("__types")
                .iter()
                .into_iter()
                .map(|(_, t)| match t.object().map(|o| o.class().to_owned()).as_deref() {
                    Some("ReflectionIntersectionType") => format!("({})", type_string(&t)),
                    _ => type_string(&t),
                })
                .collect();
            names.join("|")
        }
    }
}

pub(crate) fn ordered_args(params: &[ParamMeta], items: &Array) -> Option<Vec<(usize, Option<Value>)>> {
    if items.is_list() {
        return None;
    }
    let mut positional = items.iter().filter(|(k, _)| matches!(k, Key::Int(_))).map(|(_, v)| v.clone());
    let mut out = Vec::new();
    for (index, param) in params.iter().enumerate() {
        if param.variadic {
            out.extend(positional.by_ref().map(|v| (index, Some(v))));
            let mut extra = Array::new();
            for (key, value) in items.iter() {
                if let Key::Str(name) = key
                    && !params.iter().any(|p| p.name == name.as_str())
                {
                    extra.insert(Value::from(key.clone()), value.clone());
                }
            }
            if !extra.is_empty() {
                out.push((index, Some(crate::named::sentinel(extra))));
            }
            break;
        }
        let named = items.get_key(&Key::Str(param.name.to_owned())).cloned();
        out.push((index, named.or_else(|| positional.next())));
    }
    Some(out)
}

async fn resolve_args(routine: &Routine, items: &Array) -> Result<Vec<Value>> {
    let Some(slots) = ordered_args(routine.params, items) else {
        return Ok(items.values().cloned().collect());
    };
    let last = slots.iter().rposition(|(_, v)| v.is_some()).map(|i| i + 1).unwrap_or(0);
    let mut values = Vec::new();
    for (index, value) in slots.into_iter().take(last) {
        values.push(match value {
            Some(value) => value,
            None => routine.default(index).await?,
        });
    }
    Ok(values)
}

pub async fn order_named(class_name: &str, method: &str, args: Value) -> Result<Vec<Value>> {
    let Some(items) = args.as_array() else { return Ok(Vec::new()) };
    match crate::class::find_method_meta(class_name, method) {
        Some((owner, meta)) => {
            if !meta.params.iter().any(|p| p.variadic)
                && let Some(Key::Str(unknown)) = items.keys().find(|k| matches!(k, Key::Str(name) if !meta.params.iter().any(|p| p.name == name.as_str())))
            {
                return Err(crate::Error::of("Error", format!("Unknown named parameter ${unknown}")));
            }
            resolve_args(&Routine::method(owner, meta), items).await
        }
        None if items.is_list() => Ok(items.values().cloned().collect()),
        None => {
            let (mut positional, named) = crate::named::split_spread(items);
            positional.extend(named);
            Ok(positional)
        }
    }
}

type FunctionMeta = (&'static [ParamMeta], crate::class::Defaults);

static FUNCTION_META: std::sync::LazyLock<std::sync::RwLock<std::collections::HashMap<String, FunctionMeta>>> =
    std::sync::LazyLock::new(Default::default);

pub fn register_function_meta(name: &str, params: &'static [ParamMeta], defaults: crate::class::Defaults) {
    FUNCTION_META.write().expect("function meta").insert(name.trim_start_matches('\\').to_ascii_lowercase(), (params, defaults));
}

fn function_meta(name: &str) -> Option<FunctionMeta> {
    let lower = name.trim_start_matches('\\').to_ascii_lowercase();
    let registry = FUNCTION_META.read().expect("function meta");
    registry.get(&lower).copied().or_else(|| lower.rsplit_once('\\').and_then(|(_, bare)| registry.get(bare).copied()))
}

pub async fn order_named_function(name: &str, args: Value) -> Result<Vec<Value>> {
    let Some(items) = args.as_array() else { return Ok(Vec::new()) };
    match function_meta(name) {
        Some((params, defaults)) => {
            if !params.iter().any(|p| p.variadic)
                && let Some(Key::Str(unknown)) = items.keys().find(|k| matches!(k, Key::Str(name) if !params.iter().any(|p| p.name == name.as_str())))
            {
                return Err(crate::Error::of("Error", format!("Unknown named parameter ${unknown}")));
            }
            let routine = Routine { params, defaults: Some(defaults), ..Routine::empty() };
            resolve_args(&routine, items).await
        }
        None => match crate::builtins::signatures::params(&builtin_name(name)) {
            Some(params) => order_builtin(name, params, items),
            None => Ok(items.values().cloned().collect()),
        },
    }
}

fn builtin_name(name: &str) -> String {
    let name = name.trim_start_matches('\\');
    name.rsplit('\\').next().unwrap_or(name).to_ascii_lowercase()
}

fn order_builtin(name: &str, params: &[(&str, crate::builtins::signatures::Param)], items: &Array) -> Result<Vec<Value>> {
    use crate::builtins::signatures::Param;
    let mut positional = items.iter().filter(|(k, _)| matches!(k, Key::Int(_))).map(|(_, v)| v.clone());
    let mut slots: Vec<Option<Value>> = Vec::new();
    for (param, kind) in params {
        if matches!(kind, Param::Variadic) {
            slots.extend(positional.by_ref().map(Some));
            break;
        }
        let named = items.get_key(&Key::Str((*param).to_owned())).cloned();
        slots.push(named.or_else(|| positional.next()));
    }
    if let Some(Key::Str(unknown)) = items.keys().find(|k| matches!(k, Key::Str(n) if !params.iter().any(|(p, _)| *p == n.as_str()))) {
        return Err(crate::Error::of("Error", format!("Unknown named parameter ${unknown}")));
    }
    let last = slots.iter().rposition(Option::is_some).map_or(0, |i| i + 1);
    let mut values = Vec::with_capacity(last);
    for (index, slot) in slots.into_iter().take(last).enumerate() {
        values.push(match (slot, params.get(index).map(|(_, kind)| *kind)) {
            (Some(value), _) => value,
            (None, Some(Param::Default(default))) => default.value(),
            (None, _) => {
                let missing = params.get(index).map_or("", |(p, _)| *p);
                return Err(crate::Error::of("ArgumentCountError", format!("{}(): Argument #{} (${missing}) not passed", builtin_name(name), index + 1)));
            }
        });
    }
    Ok(values)
}

pub async fn instantiate_named(class_name: &str, args: Value) -> Result<Value> {
    let def = crate::class::class(class_name).ok_or_else(|| crate::Error::of("Error", format!("Class \"{class_name}\" not found")))?;
    new_with_named(def, args).await
}

async fn new_with_named(def: &'static ClassDef, args: Value) -> Result<Value> {
    let Some(items) = args.as_array() else { return instantiate(def.name, vec![]).await };
    let values = match lookup_method(def, "__construct") {
        Some((owner, meta)) => resolve_args(&Routine::method(owner, meta), items).await?,
        None => items.values().cloned().collect(),
    };
    instantiate(def.name, values).await
}

#[derive(Clone)]
struct Routine {
    params: &'static [ParamMeta],
    return_type: Option<&'static str>,
    method: Option<(&'static ClassDef, MethodMeta)>,
    closure: Option<Value>,
    scope: Option<&'static ClassDef>,
    defaults: Option<crate::class::Defaults>,
}

impl Routine {
    fn method(owner: &'static ClassDef, meta: MethodMeta) -> Self {
        Self { params: meta.params, return_type: meta.return_type, method: Some((owner, meta)), closure: None, scope: Some(owner), defaults: None }
    }

    fn empty() -> Self {
        Self { params: &[], return_type: None, method: None, closure: None, scope: None, defaults: None }
    }

    async fn default(&self, index: usize) -> Result<Value> {
        if let Some(defaults) = self.defaults {
            return defaults(index).await;
        }
        if let Some((_, meta)) = &self.method {
            return match meta.defaults {
                Some(defaults) => defaults(index).await,
                None => Ok(Value::Null),
            };
        }
        match self.closure.as_ref().and_then(bound_of) {
            Some(bound) => bound.default_value(index).await,
            None => Ok(Value::Null),
        }
    }
}

fn bound_of(value: &Value) -> Option<&BoundClosure> {
    match value {
        Value::Object(o) => o.0.as_bound_closure(),
        _ => None,
    }
}

fn origin_method(origin: &Value) -> Option<(&'static ClassDef, MethodMeta)> {
    let (target, method) = match origin {
        Value::Array(items) if items.len() == 2 => {
            let values: Vec<Value> = items.values().cloned().collect();
            (values[0].clone(), values[1].to_php_string())
        }
        Value::Str(spec) => {
            let (c, m) = spec.split_once("::")?;
            (Value::from(c), m.to_owned())
        }
        _ => return None,
    };
    lookup_method(class(&class_name_of(&target))?, &method)
}

fn closure_routine(closure: &Value) -> Routine {
    let Some(bound) = bound_of(closure) else { return Routine::empty() };
    let Some(signature) = bound.signature() else {
        return Routine { closure: Some(closure.clone()), scope: class(bound.ctx().class), ..Routine::empty() };
    };
    if let Some(origin) = &signature.origin {
        if let Some((owner, meta)) = origin_method(origin) {
            return Routine::method(owner, meta);
        }
        if bound_of(origin).is_some() {
            return closure_routine(origin);
        }
        return Routine { closure: Some(closure.clone()), ..Routine::empty() };
    }
    Routine {
        params: signature.params,
        return_type: signature.return_type,
        method: None,
        closure: Some(closure.clone()),
        scope: class(bound.ctx().class),
        defaults: None,
    }
}

fn method_of_value(this: &Value) -> Result<(&'static ClassDef, MethodMeta)> {
    let class_name = this.prop("class").to_php_string();
    let method = this.prop("name").to_php_string();
    class(&class_name)
        .and_then(|def| own_method(def, &method).map(|meta| (def, meta)).or_else(|| lookup_method(def, &method)))
        .ok_or_else(|| reflection_error(format!("Method {class_name}::{method}() does not exist")))
}

fn routine_of(this: &Value) -> Result<Routine> {
    if matches!(this, Value::Object(o) if is_a(o.class(), "ReflectionMethod")) {
        let (owner, meta) = method_of_value(this)?;
        return Ok(Routine::method(owner, meta));
    }
    Ok(closure_routine(&this.prop("__closure")))
}

async fn parameters(owner: Value) -> Result<Value> {
    let routine = routine_of(&owner)?;
    let mut out = Vec::new();
    for (position, param) in routine.params.iter().enumerate() {
        out.push(
            make(
                "ReflectionParameter",
                vec![("name", Value::from(param.name)), ("__position", Value::from(position)), ("__owner", owner.clone())],
            )
            .await?,
        );
    }
    Ok(Value::from(out))
}

fn required_count(params: &[ParamMeta]) -> usize {
    params.iter().rposition(|p| !p.has_default && !p.variadic).map(|i| i + 1).unwrap_or(0)
}

async fn invoke_method(owner: &'static ClassDef, meta: MethodMeta, target: Value, args: Vec<Value>) -> Result<Value> {
    let info = find_method(owner.name, meta.name)
        .ok_or_else(|| reflection_error(format!("Trying to invoke abstract method {}::{}()", owner.name, meta.name)))?;
    let static_class = match &target {
        Value::Object(o) => o.class().to_owned(),
        _ => owner.name.to_owned(),
    };
    let ctx = Ctx { this: if info.is_static { Value::Null } else { target }, class: info.class, static_class: static_class.as_str().into() };
    (info.func)(ctx, args).await
}

async fn invoke_routine(this: &Value, target: Option<Value>, args: Vec<Value>) -> Result<Value> {
    if matches!(this, Value::Object(o) if is_a(o.class(), "ReflectionMethod")) {
        let (owner, meta) = method_of_value(this)?;
        return invoke_method(owner, meta, target.unwrap_or_default(), args).await;
    }
    let closure = this.prop("__closure");
    if closure.is_null() {
        return crate::invoke(&this.prop("name"), args).await;
    }
    crate::invoke(&closure, args).await
}

type Method = fn(Ctx, Vec<Value>) -> BoxFuture<'static, Result<Value>>;

fn info(func: Method, class: &'static str) -> Option<MethodInfo> {
    Some(MethodInfo { func, is_static: false, visibility: Visibility::Public, class })
}

fn modifiers_value(bits: u32) -> Value {
    Value::from((bits & flags::MODIFIERS) as i64)
}

async fn properties_of(ctx: &Ctx, filter: Option<u32>) -> Result<Vec<Value>> {
    let def = stored_class(ctx)?;
    let mut out = Vec::new();
    for (owner, prop) in ordered_props(def) {
        if filter.is_none_or(|f| prop.flags & f != 0) {
            out.push(reflect_property(owner, &prop).await?);
        }
    }
    let object = ctx.this.prop("__object");
    if filter.is_none_or(|f| f & flags::PUBLIC != 0)
        && is_a(ctx.this.object().map(|o| o.class()).unwrap_or_default(), "ReflectionObject")
        && let Some(Value::Array(raw)) = crate::class::declared_props(&object)
    {
        for (key, _) in raw.iter() {
            let name = key.to_value().to_php_string();
            if !declared_anywhere(def, &name) && !name.starts_with('\0') {
                out.push(make("ReflectionProperty", vec![("name", Value::from(name)), ("class", Value::from(def.name)), ("__dynamic", Value::Bool(true))]).await?);
            }
        }
    }
    Ok(out)
}

async fn property_for(target: &Value, name: &str) -> Result<Value> {
    let def = class_of(target)?;
    if let Some((owner, prop)) = lookup_property(def, name) {
        return reflect_property(owner, &prop).await;
    }
    if raw_prop(target, name).is_some() && !declared_anywhere(def, name) {
        return make("ReflectionProperty", vec![("name", Value::from(name)), ("class", Value::from(def.name)), ("__dynamic", Value::Bool(true))]).await;
    }
    Err(reflection_error(format!("Property {}::${name} does not exist", def.name)))
}

fn class_methods(name: &str) -> Option<MethodInfo> {
    let func: Method = match name {
        "__construct" => |ctx, args| Box::pin(async move {
            let target = arg(&args, 0);
            let def = class_of(&target)?;
            put(&ctx.this, "name", Value::from(def.name));
            if matches!(target, Value::Object(_)) {
                put(&ctx.this, "__object", target);
            }
            Ok(Value::Null)
        }),
        "getname" => |ctx, _| Box::pin(async move { Ok(Value::from(stored_class(&ctx)?.name)) }),
        "getshortname" => |ctx, _| Box::pin(async move { Ok(Value::from(short_name(stored_class(&ctx)?.name))) }),
        "getnamespacename" => |ctx, _| Box::pin(async move {
            let name = stored_class(&ctx)?.name;
            Ok(Value::from(name.rsplit_once('\\').map(|(ns, _)| ns).unwrap_or("")))
        }),
        "innamespace" => |ctx, _| Box::pin(async move { Ok(Value::Bool(stored_class(&ctx)?.name.contains('\\'))) }),
        "isinterface" => |ctx, _| Box::pin(async move { Ok(Value::Bool(stored_class(&ctx)?.is_interface)) }),
        "isabstract" => |ctx, _| Box::pin(async move { Ok(Value::Bool(is_abstract_class(stored_class(&ctx)?))) }),
        "isfinal" => |ctx, _| Box::pin(async move {
            let def = stored_class(&ctx)?;
            Ok(Value::Bool(def.is_final || is_enum(def)))
        }),
        "isreadonly" => |ctx, _| Box::pin(async move {
            let def = stored_class(&ctx)?;
            Ok(Value::Bool(!def.properties.is_empty() && def.properties.iter().filter(|p| !p.has(flags::STATIC)).all(|p| p.has(flags::READONLY))))
        }),
        "getmodifiers" => |ctx, _| Box::pin(async move {
            let def = stored_class(&ctx)?;
            let mut bits = 0;
            if def.is_abstract {
                bits |= 64;
            } else if is_abstract_class(def) {
                bits |= 16;
            }
            if def.is_final || is_enum(def) {
                bits |= 32;
            }
            Ok(Value::from(bits))
        }),
        "isenum" => |ctx, _| Box::pin(async move { Ok(Value::Bool(is_enum(stored_class(&ctx)?))) }),
        "istrait" => |_, _| Box::pin(async { Ok(Value::Bool(false)) }),
        "isuserdefined" => |_, _| Box::pin(async { Ok(Value::Bool(true)) }),
        "isinternal" => |_, _| Box::pin(async { Ok(Value::Bool(false)) }),
        "isanonymous" => |ctx, _| Box::pin(async move {
            let name = stored_class(&ctx)?.name;
            Ok(Value::Bool(name.contains("Anon_") || name.contains("@anonymous")))
        }),
        "iscloneable" => |ctx, _| Box::pin(async move {
            let def = stored_class(&ctx)?;
            let public_clone = find_method(def.name, "__clone").is_none_or(|m| m.visibility == Visibility::Public);
            Ok(Value::Bool(!is_abstract_class(def) && !def.is_interface && !is_enum(def) && public_clone))
        }),
        "isiterable" | "isiterateable" => |ctx, _| Box::pin(async move {
            let def = stored_class(&ctx)?;
            Ok(Value::Bool(!def.is_interface && !is_abstract_class(def) && is_a(def.name, "Traversable")))
        }),
        "isinstantiable" => |ctx, _| Box::pin(async move {
            let def = stored_class(&ctx)?;
            let public_constructor = find_method(def.name, "__construct").is_none_or(|m| m.visibility == Visibility::Public);
            Ok(Value::Bool(!is_abstract_class(def) && !def.is_interface && !is_enum(def) && public_constructor))
        }),
        "getparentclass" => |ctx, _| Box::pin(async move {
            match stored_class(&ctx)?.parent.and_then(class) {
                Some(parent) => reflect_class(parent).await,
                None => Ok(Value::Bool(false)),
            }
        }),
        "issubclassof" => |ctx, args| Box::pin(async move {
            let def = stored_class(&ctx)?;
            let target = match arg(&args, 0) {
                Value::Object(o) if is_a(o.class(), "ReflectionClass") => o.get("name").to_php_string(),
                other => other.to_php_string(),
            };
            let target = target.trim_start_matches('\\');
            if class(target).is_none() {
                return Err(reflection_error(format!("Class \"{target}\" does not exist")));
            }
            Ok(Value::Bool(!same_class(def.name, target) && is_a(def.name, target)))
        }),
        "implementsinterface" => |ctx, args| Box::pin(async move {
            let target = match arg(&args, 0) {
                Value::Object(o) if is_a(o.class(), "ReflectionClass") => o.get("name").to_php_string(),
                other => other.to_php_string(),
            };
            let target = target.trim_start_matches('\\');
            match class(target) {
                None => Err(reflection_error(format!("Interface \"{target}\" does not exist"))),
                Some(interface) if !interface.is_interface => {
                    Err(reflection_error(format!("{} is not an interface", interface.name)))
                }
                Some(interface) => Ok(Value::Bool(is_a(stored_class(&ctx)?.name, interface.name))),
            }
        }),
        "isinstance" => |ctx, args| Box::pin(async move {
            Ok(Value::Bool(matches!(arg(&args, 0), Value::Object(o) if is_a(o.class(), stored_class(&ctx)?.name))))
        }),
        "getinterfacenames" => |ctx, _| Box::pin(async move {
            let found = crate::builtins::class_implements(&[Value::from(stored_class(&ctx)?.name)])?;
            Ok(Value::from(found.iter().into_iter().map(|(_, v)| v).collect::<Vec<_>>()))
        }),
        "getinterfaces" => |ctx, _| Box::pin(async move {
            let found = crate::builtins::class_implements(&[Value::from(stored_class(&ctx)?.name)])?;
            let mut out = Array::new();
            for (_, name) in found.iter() {
                if let Some(def) = class(&name.to_php_string()) {
                    out.insert(Value::from(def.name), reflect_class(def).await?);
                }
            }
            Ok(Value::from(out))
        }),
        "gettraitnames" => |ctx, _| Box::pin(async move {
            Ok(Value::from(stored_class(&ctx)?.traits.iter().map(|t| Value::from(*t)).collect::<Vec<_>>()))
        }),
        "gettraits" => |ctx, _| Box::pin(async move {
            let mut out = Array::new();
            for name in stored_class(&ctx)?.traits {
                out.insert(Value::from(*name), make("ReflectionClass", vec![("name", Value::from(*name))]).await?);
            }
            Ok(Value::from(out))
        }),
        "gettraitaliases" => |_, _| Box::pin(async { Ok(Value::from(Array::new())) }),
        "hasmethod" => |ctx, args| Box::pin(async move {
            Ok(Value::Bool(lookup_method(stored_class(&ctx)?, &arg(&args, 0).to_php_string()).is_some()))
        }),
        "getmethod" => |ctx, args| Box::pin(async move {
            let def = stored_class(&ctx)?;
            let name = arg(&args, 0).to_php_string();
            let (owner, meta) = lookup_method(def, &name)
                .ok_or_else(|| reflection_error(format!("Method {}::{name}() does not exist", def.name)))?;
            reflect_method(owner, &meta).await
        }),
        "getmethods" => |ctx, args| Box::pin(async move {
            let filter = filter_arg(&args);
            let mut out = Vec::new();
            for (owner, meta) in ordered_methods(stored_class(&ctx)?) {
                if filter.is_none_or(|f| method_flags(owner, &meta) & f != 0) {
                    out.push(reflect_method(owner, &meta).await?);
                }
            }
            Ok(Value::from(out))
        }),
        "getconstructor" => |ctx, _| Box::pin(async move {
            match lookup_method(stored_class(&ctx)?, "__construct") {
                Some((owner, meta)) => reflect_method(owner, &meta).await,
                None => Ok(Value::Null),
            }
        }),
        "hasproperty" => |ctx, args| Box::pin(async move {
            let name = arg(&args, 0).to_php_string();
            let def = stored_class(&ctx)?;
            let dynamic = raw_prop(&ctx.this.prop("__object"), &name).is_some() && !declared_anywhere(def, &name);
            Ok(Value::Bool(lookup_property(def, &name).is_some() || dynamic))
        }),
        "getproperty" => |ctx, args| Box::pin(async move {
            let name = arg(&args, 0).to_php_string();
            let object = ctx.this.prop("__object");
            let target = if object.is_null() { Value::from(stored_class(&ctx)?.name) } else { object };
            property_for(&target, &name).await
        }),
        "getproperties" => |ctx, args| Box::pin(async move { Ok(Value::from(properties_of(&ctx, filter_arg(&args)).await?)) }),
        "getdefaultproperties" => |ctx, _| Box::pin(async move {
            let def = stored_class(&ctx)?;
            let props = ordered_props(def);
            let mut out = Array::new();
            for (owner, prop) in props.iter().filter(|(_, p)| p.has(flags::STATIC)) {
                out.insert(Value::from(prop.name), (owner.statics)(prop.name.to_owned()).await?.unwrap_or_default());
            }
            for (owner, prop) in props.iter().filter(|(_, p)| !p.has(flags::STATIC) && !p.starts_uninitialized()) {
                out.insert(Value::from(prop.name), property_default(owner, prop).await?);
            }
            Ok(Value::from(out))
        }),
        "getstaticproperties" => |ctx, _| Box::pin(async move {
            let def = stored_class(&ctx)?;
            let mut out = Array::new();
            for (owner, prop) in ordered_props(def).into_iter().filter(|(_, p)| p.has(flags::STATIC)) {
                out.insert(Value::from(prop.name), crate::class::static_prop(owner.name, prop.name).await?);
            }
            Ok(Value::from(out))
        }),
        "getstaticpropertyvalue" => |ctx, args| Box::pin(async move {
            let def = stored_class(&ctx)?;
            let name = arg(&args, 0).to_php_string();
            match crate::class::static_prop(def.name, &name).await {
                Ok(value) => Ok(value),
                Err(_) if args.len() > 1 => Ok(arg(&args, 1)),
                Err(_) => Err(reflection_error(format!("Property {}::${name} does not exist", def.name))),
            }
        }),
        "setstaticpropertyvalue" => |ctx, args| Box::pin(async move {
            let def = stored_class(&ctx)?;
            let name = arg(&args, 0).to_php_string();
            crate::class::set_static_prop(def.name, &name, arg(&args, 1))
                .await
                .map_err(|_| reflection_error(format!("Class {} does not have a property named {name}", def.name)))?;
            Ok(Value::Null)
        }),
        "hasconstant" => |ctx, args| Box::pin(async move {
            let name = arg(&args, 0).to_php_string();
            Ok(Value::Bool(ordered_constants(stored_class(&ctx)?).iter().any(|(_, n)| *n == name)))
        }),
        "getconstant" => |ctx, args| Box::pin(async move {
            let name = arg(&args, 0).to_php_string();
            match ordered_constants(stored_class(&ctx)?).into_iter().find(|(_, n)| *n == name) {
                Some((owner, name)) => constant_value(owner, name).await,
                None => Ok(Value::Bool(false)),
            }
        }),
        "getconstants" => |ctx, args| Box::pin(async move {
            let filter = filter_arg(&args);
            let mut out = Array::new();
            for (owner, name) in ordered_constants(stored_class(&ctx)?) {
                if filter.is_none_or(|f| constant_modifiers(owner, name) & f != 0) {
                    out.insert(Value::from(name), constant_value(owner, name).await?);
                }
            }
            Ok(Value::from(out))
        }),
        "getreflectionconstants" => |ctx, args| Box::pin(async move {
            let filter = filter_arg(&args);
            let mut out = Vec::new();
            for (owner, name) in ordered_constants(stored_class(&ctx)?) {
                if filter.is_none_or(|f| constant_modifiers(owner, name) & f != 0) {
                    out.push(reflect_constant(owner, name).await?);
                }
            }
            Ok(Value::from(out))
        }),
        "getreflectionconstant" => |ctx, args| Box::pin(async move {
            let name = arg(&args, 0).to_php_string();
            match ordered_constants(stored_class(&ctx)?).into_iter().find(|(_, n)| *n == name) {
                Some((owner, name)) => reflect_constant(owner, name).await,
                None => Ok(Value::Bool(false)),
            }
        }),
        "newinstance" => |ctx, args| Box::pin(async move { instantiate(stored_class(&ctx)?.name, args).await }),
        "newinstanceargs" => |ctx, args| Box::pin(async move { new_with_named(stored_class(&ctx)?, arg(&args, 0)).await }),
        "newinstancewithoutconstructor" => |ctx, _| Box::pin(async move { bare(stored_class(&ctx)?).await }),
        "newlazyproxy" => |ctx, args| Box::pin(async move {
            let placeholder = bare(stored_class(&ctx)?).await?;
            crate::invoke(&arg(&args, 0), vec![placeholder]).await
        }),
        "newlazyghost" => |ctx, args| Box::pin(async move {
            let object = bare(stored_class(&ctx)?).await?;
            crate::invoke(&arg(&args, 0), vec![object.clone()]).await?;
            Ok(object)
        }),
        "isuninitializedlazyobject" => |_, _| Box::pin(async { Ok(Value::Bool(false)) }),
        "initializelazyobject" | "marklazyobjectasinitialized" => |_, args| Box::pin(async move { Ok(arg(&args, 0)) }),
        "getlazyinitializer" => |_, _| Box::pin(async { Ok(Value::Null) }),
        "getattributes" => |ctx, args| Box::pin(async move {
            attribute_objects(class_attribute_list(stored_class(&ctx)?).await?, &args, TARGET_CLASS).await
        }),
        "getfilename" => |ctx, _| Box::pin(async move {
            let def = stored_class(&ctx)?;
            Ok(if def.file.is_empty() { Value::Bool(false) } else { Value::from(crate::sapi::path(def.file)) })
        }),
        "getdoccomment" | "getstartline" | "getendline" | "getextension" | "getextensionname" => {
            |_, _| Box::pin(async { Ok(Value::Bool(false)) })
        }
        _ => return None,
    };
    info(func, "ReflectionClass")
}

async fn enum_cases(def: &'static ClassDef) -> Result<Vec<(&'static str, Value)>> {
    let mut out = Vec::new();
    for name in def.constant_names {
        let value = constant_value(def, name).await?;
        let is_case = matches!(&value, Value::Object(o) if same_class(o.class(), def.name))
            && value.prop("__enum_case").truthy()
            && value.prop("name").to_php_string() == *name;
        if is_case {
            out.push((*name, value));
        }
    }
    Ok(out)
}

async fn reflect_case(def: &'static ClassDef, name: &str) -> Result<Value> {
    let kind = if def.interfaces.contains(&"BackedEnum") { "ReflectionEnumBackedCase" } else { "ReflectionEnumUnitCase" };
    make(kind, vec![("name", Value::from(name)), ("class", Value::from(def.name))]).await
}

fn enum_methods(name: &str) -> Option<MethodInfo> {
    let func: Method = match name {
        "__construct" => |ctx, args| Box::pin(async move {
            let def = class_of(&arg(&args, 0))?;
            if !is_enum(def) {
                return Err(reflection_error(format!("Class \"{}\" is not an enum", def.name)));
            }
            put(&ctx.this, "name", Value::from(def.name));
            Ok(Value::Null)
        }),
        "isbacked" => |ctx, _| Box::pin(async move { Ok(Value::Bool(stored_class(&ctx)?.interfaces.contains(&"BackedEnum"))) }),
        "getbackingtype" => |ctx, _| Box::pin(async move {
            let def = stored_class(&ctx)?;
            match def.enum_backing {
                Some(backing) if def.interfaces.contains(&"BackedEnum") => named_type(backing, false).await,
                _ => Ok(Value::Null),
            }
        }),
        "getcases" => |ctx, _| Box::pin(async move {
            let def = stored_class(&ctx)?;
            let mut out = Vec::new();
            for (name, _) in enum_cases(def).await? {
                out.push(reflect_case(def, name).await?);
            }
            Ok(Value::from(out))
        }),
        "hascase" => |ctx, args| Box::pin(async move {
            let wanted = arg(&args, 0).to_php_string();
            Ok(Value::Bool(enum_cases(stored_class(&ctx)?).await?.iter().any(|(n, _)| *n == wanted)))
        }),
        "getcase" => |ctx, args| Box::pin(async move {
            let def = stored_class(&ctx)?;
            let wanted = arg(&args, 0).to_php_string();
            if !enum_cases(def).await?.iter().any(|(n, _)| *n == wanted) {
                return Err(reflection_error(format!("Case {}::{wanted} does not exist", def.name)));
            }
            reflect_case(def, &wanted).await
        }),
        _ => return None,
    };
    info(func, "ReflectionEnum")
}

fn constant_methods(name: &str) -> Option<MethodInfo> {
    let func: Method = match name {
        "__construct" => |ctx, args| Box::pin(async move {
            let def = class_of(&arg(&args, 0))?;
            let name = arg(&args, 1).to_php_string();
            let (owner, name) = ordered_constants(def)
                .into_iter()
                .find(|(_, n)| *n == name)
                .ok_or_else(|| reflection_error(format!("Constant {}::{name} does not exist", def.name)))?;
            put(&ctx.this, "name", Value::from(name));
            put(&ctx.this, "class", Value::from(owner.name));
            Ok(Value::Null)
        }),
        "getname" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("name")) }),
        "getvalue" => |ctx, _| Box::pin(async move { constant_value(declaring(&ctx)?, &ctx.this.prop("name").to_php_string()).await }),
        "getdeclaringclass" => |ctx, _| Box::pin(async move { reflect_class(declaring(&ctx)?).await }),
        "getmodifiers" => |ctx, _| Box::pin(async move {
            Ok(modifiers_value(constant_modifiers(declaring(&ctx)?, &ctx.this.prop("name").to_php_string())))
        }),
        "ispublic" => |ctx, _| Box::pin(async move { constant_has(&ctx, flags::PUBLIC) }),
        "isprotected" => |ctx, _| Box::pin(async move { constant_has(&ctx, flags::PROTECTED) }),
        "isprivate" => |ctx, _| Box::pin(async move { constant_has(&ctx, flags::PRIVATE) }),
        "isfinal" => |ctx, _| Box::pin(async move { constant_has(&ctx, flags::FINAL) }),
        "isenumcase" => |ctx, _| Box::pin(async move {
            let def = declaring(&ctx)?;
            let name = ctx.this.prop("name").to_php_string();
            Ok(Value::Bool(is_enum(def) && enum_cases(def).await?.iter().any(|(n, _)| *n == name)))
        }),
        "isdeprecated" => |_, _| Box::pin(async { Ok(Value::Bool(false)) }),
        "hastype" => |_, _| Box::pin(async { Ok(Value::Bool(false)) }),
        "gettype" => |_, _| Box::pin(async { Ok(Value::Null) }),
        "getattributes" => |ctx, args| Box::pin(async move {
            let def = declaring(&ctx)?;
            let list = member_attribute_list(def, ctx.this.prop("name").to_php_string()).await?;
            attribute_objects(list, &args, TARGET_CLASS_CONSTANT).await
        }),
        "getdoccomment" => |_, _| Box::pin(async { Ok(Value::Bool(false)) }),
        "getenum" => |ctx, _| Box::pin(async move { make("ReflectionEnum", vec![("name", ctx.this.prop("class"))]).await }),
        "getbackingvalue" => |ctx, _| Box::pin(async move {
            Ok(constant_value(declaring(&ctx)?, &ctx.this.prop("name").to_php_string()).await?.prop("value"))
        }),
        _ => return None,
    };
    info(func, "ReflectionClassConstant")
}

fn constant_has(ctx: &Ctx, bit: u32) -> Result<Value> {
    Ok(Value::Bool(constant_modifiers(declaring(ctx)?, &ctx.this.prop("name").to_php_string()) & bit != 0))
}

fn method_has(ctx: &Ctx, bit: u32) -> Result<Value> {
    let (owner, meta) = method_of_value(&ctx.this)?;
    Ok(Value::Bool(method_flags(owner, &meta) & bit != 0))
}

fn routine_common(name: &str) -> Option<Method> {
    Some(match name {
        "getparameters" => |ctx, _| Box::pin(async move { parameters(ctx.this.clone()).await }),
        "getnumberofparameters" => |ctx, _| Box::pin(async move { Ok(Value::from(routine_of(&ctx.this)?.params.len())) }),
        "getnumberofrequiredparameters" => |ctx, _| Box::pin(async move { Ok(Value::from(required_count(routine_of(&ctx.this)?.params))) }),
        "getreturntype" => |ctx, _| Box::pin(async move { type_object(routine_of(&ctx.this)?.return_type).await }),
        "hasreturntype" => |ctx, _| Box::pin(async move { Ok(Value::Bool(routine_of(&ctx.this)?.return_type.is_some())) }),
        "isvariadic" => |ctx, _| Box::pin(async move { Ok(Value::Bool(routine_of(&ctx.this)?.params.iter().any(|p| p.variadic))) }),
        "returnsreference" | "isgenerator" | "isdeprecated" | "isinternal" => |_, _| Box::pin(async { Ok(Value::Bool(false)) }),
        "isuserdefined" => |_, _| Box::pin(async { Ok(Value::Bool(true)) }),
        "getdoccomment" | "getfilename" | "getstartline" | "getendline" | "getextension" | "getextensionname" => {
            |_, _| Box::pin(async { Ok(Value::Bool(false)) })
        }
        "getstaticvariables" | "getclosureusedvariables" => |_, _| Box::pin(async { Ok(Value::from(Array::new())) }),
        "setaccessible" => |_, _| Box::pin(async { Ok(Value::Null) }),
        _ => return None,
    })
}

fn method_methods(name: &str) -> Option<MethodInfo> {
    if name == "getfilename" {
        let func: Method = |ctx, _| Box::pin(async move {
            let file = ctx.this.prop("__file").to_php_string();
            Ok(if file.is_empty() { Value::Bool(false) } else { Value::from(crate::sapi::path(&file)) })
        });
        return info(func, "ReflectionMethod");
    }
    if let Some(func) = routine_common(name) {
        return info(func, "ReflectionMethod");
    }
    let func: Method = match name {
        "__construct" => |ctx, args| Box::pin(async move {
            let (class_name, method) = match (arg(&args, 0), args.get(1)) {
                (target, Some(method)) => (class_of(&target)?.name.to_owned(), method.to_php_string()),
                (Value::Str(spec), None) => {
                    let (c, m) = spec.split_once("::").ok_or_else(|| reflection_error(format!("Method {spec}() does not exist")))?;
                    (class_of(&Value::from(c))?.name.to_owned(), m.to_owned())
                }
                (other, None) => (class_of(&other)?.name.to_owned(), String::new()),
            };
            let def = class_of(&Value::from(class_name.as_str()))?;
            let lower = method.to_ascii_lowercase();
            if def.is_trait && lookup_method(def, &method).is_none() {
                let user = crate::class::all_classes()
                    .into_iter()
                    .find(|c| c.method_origins.iter().any(|(m, t, _)| *m == lower && t.eq_ignore_ascii_case(def.name)))
                    .ok_or_else(|| reflection_error(format!("Method {class_name}::{method}() does not exist")))?;
                let (_, meta) = lookup_method(user, &method).ok_or_else(|| reflection_error(format!("Method {class_name}::{method}() does not exist")))?;
                let file = user.method_origins.iter().find(|(m, _, _)| *m == lower).map(|(_, _, f)| *f).unwrap_or(def.file);
                put(&ctx.this, "name", Value::from(meta.name));
                put(&ctx.this, "class", Value::from(user.name));
                put(&ctx.this, "__file", Value::from(file));
                return Ok(Value::Null);
            }
            let (owner, meta) = lookup_method(def, &method)
                .ok_or_else(|| reflection_error(format!("Method {class_name}::{method}() does not exist")))?;
            let file = owner.method_origins.iter().find(|(m, _, _)| *m == lower).map(|(_, _, f)| *f).unwrap_or(owner.file);
            put(&ctx.this, "name", Value::from(meta.name));
            put(&ctx.this, "class", Value::from(owner.name));
            put(&ctx.this, "__file", Value::from(file));
            Ok(Value::Null)
        }),
        "getname" | "getshortname" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("name")) }),
        "getnamespacename" => |_, _| Box::pin(async { Ok(Value::from("")) }),
        "innamespace" | "isclosure" => |_, _| Box::pin(async { Ok(Value::Bool(false)) }),
        "getdeclaringclass" => |ctx, _| Box::pin(async move { reflect_class(method_of_value(&ctx.this)?.0).await }),
        "isstatic" => |ctx, _| Box::pin(async move { method_has(&ctx, flags::STATIC) }),
        "isabstract" => |ctx, _| Box::pin(async move { method_has(&ctx, flags::ABSTRACT) }),
        "isfinal" => |ctx, _| Box::pin(async move { method_has(&ctx, flags::FINAL) }),
        "ispublic" => |ctx, _| Box::pin(async move { method_has(&ctx, flags::PUBLIC) }),
        "isprotected" => |ctx, _| Box::pin(async move { method_has(&ctx, flags::PROTECTED) }),
        "isprivate" => |ctx, _| Box::pin(async move { method_has(&ctx, flags::PRIVATE) }),
        "getmodifiers" => |ctx, _| Box::pin(async move {
            let (owner, meta) = method_of_value(&ctx.this)?;
            Ok(modifiers_value(method_flags(owner, &meta)))
        }),
        "isconstructor" => |ctx, _| Box::pin(async move { Ok(Value::Bool(method_of_value(&ctx.this)?.1.name.eq_ignore_ascii_case("__construct"))) }),
        "isdestructor" => |ctx, _| Box::pin(async move { Ok(Value::Bool(method_of_value(&ctx.this)?.1.name.eq_ignore_ascii_case("__destruct"))) }),
        "invoke" => |ctx, args| Box::pin(async move {
            let target = arg(&args, 0);
            let rest = args.into_iter().skip(1).collect();
            invoke_routine(&ctx.this, Some(target), rest).await
        }),
        "invokeargs" => |ctx, args| Box::pin(async move {
            let routine = routine_of(&ctx.this)?;
            let values = match arg(&args, 1).as_array() {
                Some(items) => resolve_args(&routine, items).await?,
                None => Vec::new(),
            };
            invoke_routine(&ctx.this, Some(arg(&args, 0)), values).await
        }),
        "getclosure" => |ctx, args| Box::pin(async move {
            let (owner, meta) = method_of_value(&ctx.this)?;
            let target = arg(&args, 0);
            let origin = match &target {
                Value::Null => Value::from(format!("{}::{}", owner.name, meta.name)),
                object => Value::from(vec![object.clone(), Value::from(meta.name)]),
            };
            let scope = Ctx { this: target.clone(), class: owner.name, static_class: class_name_of(&target).as_str().into() };
            let closure = Value::closure_ctx(scope, target.is_null(), move |_, args| {
                let target = target.clone();
                async move { invoke_method(owner, meta, target, args).await }
            });
            Ok(closure.with_origin(origin))
        }),
        "getattributes" => |ctx, args| Box::pin(async move {
            let (owner, meta) = method_of_value(&ctx.this)?;
            let list = member_attribute_list(owner, format!("{}()", meta.name.to_ascii_lowercase())).await?;
            attribute_objects(list, &args, TARGET_METHOD).await
        }),
        "hasprototype" => |_, _| Box::pin(async { Ok(Value::Bool(false)) }),
        _ => return None,
    };
    info(func, "ReflectionMethod")
}

fn function_methods(name: &str) -> Option<MethodInfo> {
    if let Some(func) = routine_common(name) {
        return info(func, "ReflectionFunction");
    }
    let func: Method = match name {
        "__construct" => |ctx, args| Box::pin(async move {
            let mut target = arg(&args, 0);
            while let Some(origin) = bound_of(&target).and_then(|b| b.signature()).and_then(|s| s.origin.clone()) {
                if bound_of(&origin).is_none() {
                    break;
                }
                target = origin;
            }
            match &target {
                Value::Object(o) if o.class() == "Closure" => {
                    let origin = bound_of(&target).and_then(|b| b.signature()).and_then(|s| s.origin.clone());
                    let name = match (closure_routine(&target).method, origin) {
                        (Some((_, meta)), _) => meta.name.to_owned(),
                        (None, Some(Value::Str(function))) => function,
                        _ => "{closure}".to_owned(),
                    };
                    put(&ctx.this, "name", Value::from(name));
                    put(&ctx.this, "__closure", target);
                }
                Value::Str(name) => {
                    let name = name.trim_start_matches('\\');
                    if !crate::callable::user_function_exists(name) && !crate::builtins::is_known_function(name) {
                        return Err(reflection_error(format!("Function {name}() does not exist")));
                    }
                    put(&ctx.this, "name", Value::from(name));
                }
                other => return Err(reflection_error(format!("Function {}() does not exist", other.to_php_string()))),
            }
            Ok(Value::Null)
        }),
        "getname" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("name")) }),
        "getshortname" => |ctx, _| Box::pin(async move { Ok(Value::from(short_name(&ctx.this.prop("name").to_php_string()))) }),
        "getnamespacename" => |ctx, _| Box::pin(async move {
            let name = ctx.this.prop("name").to_php_string();
            Ok(Value::from(name.rsplit_once('\\').map(|(ns, _)| ns).unwrap_or("")))
        }),
        "innamespace" => |ctx, _| Box::pin(async move { Ok(Value::Bool(ctx.this.prop("name").to_php_string().contains('\\'))) }),
        "isclosure" => |ctx, _| Box::pin(async move { Ok(Value::Bool(!ctx.this.prop("__closure").is_null())) }),
        "isanonymous" => |ctx, _| Box::pin(async move {
            let closure = ctx.this.prop("__closure");
            Ok(Value::Bool(!closure.is_null() && bound_of(&closure).and_then(|b| b.signature()).is_none_or(|s| s.origin.is_none())))
        }),
        "isstatic" => |ctx, _| Box::pin(async move {
            let closure = ctx.this.prop("__closure");
            let routine = closure_routine(&closure);
            if let Some((owner, meta)) = routine.method {
                return Ok(Value::Bool(method_flags(owner, &meta) & flags::STATIC != 0));
            }
            Ok(Value::Bool(bound_of(&closure).is_some_and(|b| b.is_static())))
        }),
        "getclosurethis" => |ctx, _| Box::pin(async move {
            let closure = ctx.this.prop("__closure");
            let Some(bound) = bound_of(&closure) else { return Ok(Value::Null) };
            if let Some(origin) = bound.signature().and_then(|s| s.origin.clone()) {
                return Ok(match origin.as_array().and_then(|a| a.values().next().cloned()) {
                    Some(object @ Value::Object(_)) => object,
                    _ => Value::Null,
                });
            }
            Ok(bound.ctx().this.clone())
        }),
        "getclosurescopeclass" => |ctx, _| Box::pin(async move {
            match closure_routine(&ctx.this.prop("__closure")).scope {
                Some(def) => reflect_class(def).await,
                None => Ok(Value::Null),
            }
        }),
        "getclosurecalledclass" => |ctx, _| Box::pin(async move {
            let closure = ctx.this.prop("__closure");
            let called = bound_of(&closure).and_then(|b| class(&b.ctx().static_class));
            match called.or(closure_routine(&closure).scope) {
                Some(def) => reflect_class(def).await,
                None => Ok(Value::Null),
            }
        }),
        "invoke" => |ctx, args| Box::pin(async move { invoke_routine(&ctx.this, None, args).await }),
        "invokeargs" => |ctx, args| Box::pin(async move {
            let routine = routine_of(&ctx.this)?;
            let values = match arg(&args, 0).as_array() {
                Some(items) => resolve_args(&routine, items).await?,
                None => Vec::new(),
            };
            invoke_routine(&ctx.this, None, values).await
        }),
        "getclosure" => |ctx, _| Box::pin(async move {
            let closure = ctx.this.prop("__closure");
            if !closure.is_null() {
                return Ok(closure);
            }
            let name = ctx.this.prop("name");
            let origin = name.clone();
            let made = Value::closure_ctx(Ctx::for_static("", ""), false, move |_, args| {
                let name = name.clone();
                async move { crate::invoke(&name, args).await }
            });
            Ok(made.with_origin(origin))
        }),
        "getattributes" => |_, _| Box::pin(async { Ok(Value::from(Vec::<Value>::new())) }),
        _ => return None,
    };
    info(func, "ReflectionFunction")
}

fn param_of(ctx: &Ctx) -> Result<(ParamMeta, Routine, usize)> {
    let routine = routine_of(&ctx.this.prop("__owner"))?;
    let position = ctx.this.prop("__position").to_int() as usize;
    let param = *routine
        .params
        .get(position)
        .ok_or_else(|| reflection_error("The parameter specified by its offset could not be found".into()))?;
    Ok((param, routine, position))
}

fn type_allows_null(type_name: Option<&str>) -> bool {
    type_name.is_none_or(|t| t.starts_with('?') || split_top(t, '|').iter().any(|p| *p == "null" || *p == "mixed"))
}

fn default_repr(value: &Value) -> String {
    match value {
        Value::Null => "NULL".into(),
        Value::Bool(b) => b.to_string(),
        Value::Str(s) => format!("'{s}'"),
        Value::Array(a) if a.is_empty() => "[]".into(),
        Value::Array(_) => "[...]".into(),
        Value::Object(o) => format!("new \\{}()", o.class()),
        other => other.to_php_string(),
    }
}

fn parameter_methods(name: &str) -> Option<MethodInfo> {
    let func: Method = match name {
        "__construct" => |ctx, args| Box::pin(async move {
            let function = arg(&args, 0);
            let owner = match &function {
                Value::Array(items) if items.len() == 2 => {
                    let values: Vec<Value> = items.values().cloned().collect();
                    make_owner_method(&values[0], &values[1].to_php_string()).await?
                }
                Value::Str(spec) if spec.contains("::") => {
                    let (c, m) = spec.split_once("::").unwrap_or_default();
                    make_owner_method(&Value::from(c), m).await?
                }
                other => instantiate("ReflectionFunction", vec![other.clone()]).await?,
            };
            let routine = routine_of(&owner)?;
            let wanted = arg(&args, 1);
            let position = match &wanted {
                Value::Int(i) => (*i as usize).min(usize::MAX),
                other => {
                    let name = other.to_php_string();
                    routine
                        .params
                        .iter()
                        .position(|p| p.name == name)
                        .ok_or_else(|| reflection_error("The parameter specified by its name could not be found".into()))?
                }
            };
            let param = routine
                .params
                .get(position)
                .ok_or_else(|| reflection_error("The parameter specified by its offset could not be found".into()))?;
            put(&ctx.this, "name", Value::from(param.name));
            put(&ctx.this, "__position", Value::from(position));
            put(&ctx.this, "__owner", owner);
            Ok(Value::Null)
        }),
        "getname" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("name")) }),
        "getposition" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("__position")) }),
        "gettype" => |ctx, _| Box::pin(async move { type_object(param_of(&ctx)?.0.type_name).await }),
        "hastype" => |ctx, _| Box::pin(async move { Ok(Value::Bool(param_of(&ctx)?.0.type_name.is_some())) }),
        "allowsnull" => |ctx, _| Box::pin(async move { Ok(Value::Bool(type_allows_null(param_of(&ctx)?.0.type_name))) }),
        "isoptional" => |ctx, _| Box::pin(async move {
            let (param, routine, position) = param_of(&ctx)?;
            Ok(Value::Bool(param.variadic || routine.params[position..].iter().all(|p| p.has_default || p.variadic)))
        }),
        "isdefaultvalueavailable" => |ctx, _| Box::pin(async move { Ok(Value::Bool(param_of(&ctx)?.0.has_default)) }),
        "getdefaultvalue" => |ctx, _| Box::pin(async move {
            let (param, routine, position) = param_of(&ctx)?;
            if !param.has_default {
                return Err(reflection_error("Internal error: Failed to retrieve the default value".into()));
            }
            routine.default(position).await
        }),
        "isdefaultvalueconstant" => |_, _| Box::pin(async { Ok(Value::Bool(false)) }),
        "getdefaultvalueconstantname" => |_, _| Box::pin(async { Ok(Value::Null) }),
        "isvariadic" => |ctx, _| Box::pin(async move { Ok(Value::Bool(param_of(&ctx)?.0.variadic)) }),
        "ispassedbyreference" => |ctx, _| Box::pin(async move { Ok(Value::Bool(param_of(&ctx)?.0.by_ref)) }),
        "canbepassedbyvalue" => |ctx, _| Box::pin(async move { Ok(Value::Bool(!param_of(&ctx)?.0.by_ref)) }),
        "ispromoted" => |ctx, _| Box::pin(async move { Ok(Value::Bool(param_of(&ctx)?.0.promoted)) }),
        "isarray" => |ctx, _| Box::pin(async move {
            Ok(Value::Bool(param_of(&ctx)?.0.type_name.is_some_and(|t| t.trim_start_matches('?') == "array")))
        }),
        "iscallable" => |ctx, _| Box::pin(async move {
            Ok(Value::Bool(param_of(&ctx)?.0.type_name.is_some_and(|t| t.trim_start_matches('?') == "callable")))
        }),
        "getdeclaringclass" => |ctx, _| Box::pin(async move {
            match param_of(&ctx)?.1.scope {
                Some(def) => reflect_class(def).await,
                None => Ok(Value::Null),
            }
        }),
        "getdeclaringfunction" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("__owner")) }),
        "getclass" => |ctx, _| Box::pin(async move {
            let (param, routine, _) = param_of(&ctx)?;
            match param.type_name.map(|t| t.trim_start_matches('?')) {
                Some("self") => match routine.scope {
                    Some(def) => reflect_class(def).await,
                    None => Ok(Value::Null),
                },
                Some(t) if !BUILTIN_TYPES.contains(&t) && t != "static" && !t.contains('|') && !t.contains('&') => reflect_class(class_of(&Value::from(t))?).await,
                _ => Ok(Value::Null),
            }
        }),
        "getattributes" => |ctx, args| Box::pin(async move {
            let (param, routine, _) = param_of(&ctx)?;
            let Some((owner, meta)) = routine.method else { return Ok(Value::from(Vec::<Value>::new())) };
            let key = format!("{}()${}", meta.name.to_ascii_lowercase(), param.name);
            attribute_objects(member_attribute_list(owner, key).await?, &args, TARGET_PARAMETER).await
        }),
        "__tostring" => |ctx, _| Box::pin(async move {
            let (param, routine, position) = param_of(&ctx)?;
            let optional = param.variadic || routine.params[position..].iter().all(|p| p.has_default || p.variadic);
            let mut out = format!("Parameter #{position} [ <{}> ", if optional { "optional" } else { "required" });
            if param.type_name.is_some() {
                out.push_str(&type_string(&type_object(param.type_name).await?));
                out.push(' ');
            }
            if param.by_ref {
                out.push('&');
            }
            if param.variadic {
                out.push_str("...");
            }
            out.push('$');
            out.push_str(param.name);
            if param.has_default {
                out.push_str(" = ");
                out.push_str(&default_repr(&routine.default(position).await?));
            }
            out.push_str(" ]");
            Ok(Value::from(out))
        }),
        _ => return None,
    };
    info(func, "ReflectionParameter")
}

async fn make_owner_method(target: &Value, method: &str) -> Result<Value> {
    instantiate("ReflectionMethod", vec![target.clone(), Value::from(method)]).await
}

fn named_type_methods(name: &str) -> Option<MethodInfo> {
    let func: Method = match name {
        "getname" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("__type")) }),
        "__tostring" => |ctx, _| Box::pin(async move { Ok(Value::from(type_string(&ctx.this))) }),
        "allowsnull" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("__nullable")) }),
        "isbuiltin" => |ctx, _| Box::pin(async move {
            Ok(Value::Bool(BUILTIN_TYPES.contains(&ctx.this.prop("__type").to_php_string().as_str())))
        }),
        _ => return None,
    };
    info(func, "ReflectionNamedType")
}

fn compound_type_methods(name: &str) -> Option<MethodInfo> {
    let func: Method = match name {
        "gettypes" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("__types")) }),
        "allowsnull" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("__nullable")) }),
        "__tostring" => |ctx, _| Box::pin(async move { Ok(Value::from(type_string(&ctx.this))) }),
        _ => return None,
    };
    info(func, "ReflectionUnionType")
}

fn attribute_methods(name: &str) -> Option<MethodInfo> {
    let func: Method = match name {
        "getname" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("__name")) }),
        "getarguments" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("__args")) }),
        "gettarget" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("__target")) }),
        "isrepeated" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("__repeated")) }),
        "newinstance" => |ctx, _| Box::pin(async move {
            let name = ctx.this.prop("__name").to_php_string();
            let def = class(&name).ok_or_else(|| Error::of("Error", format!("Attribute class \"{name}\" not found")))?;
            new_with_named(def, ctx.this.prop("__args")).await
        }),
        _ => return None,
    };
    info(func, "ReflectionAttribute")
}

fn prop_of(ctx: &Ctx) -> Result<(&'static ClassDef, PropMeta)> {
    let def = declaring(ctx)?;
    let name = ctx.this.prop("name").to_php_string();
    if ctx.this.prop("__dynamic").truthy() {
        return Ok((def, PropMeta::new(interned(&name), flags::PUBLIC, None)));
    }
    let found = own_props(def).into_iter().find(|p| p.name == name).map(|p| (def, p)).or_else(|| lookup_property(def, &name));
    found.ok_or_else(|| reflection_error(format!("Property {}::${name} does not exist", def.name)))
}

fn prop_has(ctx: &Ctx, bit: u32) -> Result<Value> {
    Ok(Value::Bool(prop_of(ctx)?.1.has(bit)))
}

async fn property_default(owner: &'static ClassDef, prop: &PropMeta) -> Result<Value> {
    if !prop.has(flags::HAS_DEFAULT) {
        return Ok(Value::Null);
    }
    if prop.has(flags::STATIC) {
        return Ok((owner.statics)(prop.name.to_owned()).await?.unwrap_or_default());
    }
    Ok(default_props(owner).await?.get_key(&Key::from_str(prop.name)).cloned().unwrap_or_default())
}

fn property_methods(name: &str) -> Option<MethodInfo> {
    let func: Method = match name {
        "__construct" => |ctx, args| Box::pin(async move {
            let made = property_for(&arg(&args, 0), &arg(&args, 1).to_php_string()).await?;
            for key in ["name", "class", "__dynamic"] {
                let value = made.prop(key);
                if !value.is_null() {
                    put(&ctx.this, key, value);
                }
            }
            Ok(Value::Null)
        }),
        "getname" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("name")) }),
        "getvalue" => |ctx, args| Box::pin(async move {
            let (owner, prop) = prop_of(&ctx)?;
            if prop.has(flags::STATIC) {
                return crate::class::static_prop(owner.name, prop.name).await;
            }
            let target = arg(&args, 0);
            if let Some(value) = raw_prop(&target, prop.name) {
                return Ok(value);
            }
            if target.object().is_some_and(|o| o.0.as_instance().is_some()) {
                if prop.starts_uninitialized() {
                    return Err(Error::of(
                        "Error",
                        format!("Typed property {}::${} must not be accessed before initialization", owner.name, prop.name),
                    ));
                }
                return target.fetch(prop.name).await;
            }
            Ok(target.prop(prop.name))
        }),
        "setvalue" => |ctx, args| Box::pin(async move {
            let (owner, prop) = prop_of(&ctx)?;
            if prop.has(flags::STATIC) {
                let value = if args.len() > 1 { arg(&args, 1) } else { arg(&args, 0) };
                crate::class::set_static_prop(owner.name, prop.name, value).await?;
                return Ok(Value::Null);
            }
            let target = arg(&args, 0);
            if target.object().is_some_and(|o| o.0.as_instance().is_some()) {
                put(&target, prop.name, arg(&args, 1));
            } else {
                target.set_prop(prop.name, arg(&args, 1))?;
            }
            Ok(Value::Null)
        }),
        "isinitialized" => |ctx, args| Box::pin(async move {
            let (_, prop) = prop_of(&ctx)?;
            if prop.has(flags::STATIC) {
                return Ok(Value::Bool(true));
            }
            let target = arg(&args, 0);
            match target.object().and_then(|o| o.0.as_instance()) {
                Some(instance) => Ok(Value::Bool(instance.is_initialized(prop.name))),
                None => Ok(Value::Bool(true)),
            }
        }),
        "getdeclaringclass" => |ctx, _| Box::pin(async move { reflect_class(declaring(&ctx)?).await }),
        "setaccessible" => |_, _| Box::pin(async { Ok(Value::Null) }),
        "ispublic" => |ctx, _| Box::pin(async move { prop_has(&ctx, flags::PUBLIC) }),
        "isprotected" => |ctx, _| Box::pin(async move { prop_has(&ctx, flags::PROTECTED) }),
        "isprivate" => |ctx, _| Box::pin(async move { prop_has(&ctx, flags::PRIVATE) }),
        "isstatic" => |ctx, _| Box::pin(async move { prop_has(&ctx, flags::STATIC) }),
        "isreadonly" => |ctx, _| Box::pin(async move { prop_has(&ctx, flags::READONLY) }),
        "ispromoted" => |ctx, _| Box::pin(async move { prop_has(&ctx, flags::PROMOTED) }),
        "isfinal" => |ctx, _| Box::pin(async move { prop_has(&ctx, flags::FINAL) }),
        "isabstract" => |ctx, _| Box::pin(async move { prop_has(&ctx, flags::ABSTRACT) }),
        "isprotectedset" => |ctx, _| Box::pin(async move { prop_has(&ctx, flags::PROTECTED_SET) }),
        "isprivateset" => |ctx, _| Box::pin(async move { prop_has(&ctx, flags::PRIVATE_SET) }),
        "isdefault" => |ctx, _| Box::pin(async move { Ok(Value::Bool(!ctx.this.prop("__dynamic").truthy())) }),
        "isvirtual" | "hashooks" | "islazy" => |_, _| Box::pin(async { Ok(Value::Bool(false)) }),
        "isdynamic" => |ctx, _| Box::pin(async move { Ok(Value::Bool(ctx.this.prop("__dynamic").truthy())) }),
        "gethooks" => |_, _| Box::pin(async { Ok(Value::from(Array::new())) }),
        "gethook" => |_, _| Box::pin(async { Ok(Value::Null) }),
        "getmodifiers" => |ctx, _| Box::pin(async move { Ok(modifiers_value(prop_of(&ctx)?.1.flags)) }),
        "hastype" => |ctx, _| Box::pin(async move { Ok(Value::Bool(prop_of(&ctx)?.1.type_name.is_some())) }),
        "gettype" => |ctx, _| Box::pin(async move { type_object(prop_of(&ctx)?.1.type_name).await }),
        "getsettabletype" => |ctx, _| Box::pin(async move { type_object(prop_of(&ctx)?.1.type_name).await }),
        "hasdefaultvalue" => |ctx, _| Box::pin(async move { prop_has(&ctx, flags::HAS_DEFAULT) }),
        "getdefaultvalue" => |ctx, _| Box::pin(async move {
            let (owner, prop) = prop_of(&ctx)?;
            property_default(owner, &prop).await
        }),
        "getattributes" => |ctx, args| Box::pin(async move {
            let (owner, prop) = prop_of(&ctx)?;
            let list = member_attribute_list(owner, format!("${}", prop.name)).await?;
            attribute_objects(list, &args, TARGET_PROPERTY).await
        }),
        "getdoccomment" => |_, _| Box::pin(async { Ok(Value::Bool(false)) }),
        _ => return None,
    };
    info(func, "ReflectionProperty")
}

fn builtin_attribute_methods(name: &str) -> Option<MethodInfo> {
    let func: Method = match name {
        "__construct" => |ctx, args| Box::pin(async move {
            put(&ctx.this, "flags", if args.is_empty() { Value::from(63) } else { arg(&args, 0) });
            Ok(Value::Null)
        }),
        _ => return None,
    };
    info(func, "Attribute")
}

macro_rules! constants_fn {
    ($ident:ident, $($name:literal => $value:expr),* $(,)?) => {
        fn $ident(name: String) -> BoxFuture<'static, Result<Option<Value>>> {
            Box::pin(async move {
                Ok(match name.as_str() {
                    $($name => Some(Value::from($value as i64)),)*
                    _ => None,
                })
            })
        }
    };
}

constants_fn!(method_constants, "IS_STATIC" => 16, "IS_PUBLIC" => 1, "IS_PROTECTED" => 2, "IS_PRIVATE" => 4, "IS_ABSTRACT" => 64, "IS_FINAL" => 32);
constants_fn!(
    property_constants,
    "IS_STATIC" => 16, "IS_READONLY" => 128, "IS_PUBLIC" => 1, "IS_PROTECTED" => 2, "IS_PRIVATE" => 4, "IS_ABSTRACT" => 64,
    "IS_PROTECTED_SET" => 2048, "IS_PRIVATE_SET" => 4096, "IS_VIRTUAL" => 512, "IS_FINAL" => 32,
);
constants_fn!(
    class_constants,
    "IS_IMPLICIT_ABSTRACT" => 16, "IS_EXPLICIT_ABSTRACT" => 64, "IS_FINAL" => 32, "IS_READONLY" => 65536,
    "SKIP_INITIALIZATION_ON_SERIALIZE" => 8, "SKIP_DESTRUCTOR" => 16,
);
constants_fn!(attribute_constants, "IS_INSTANCEOF" => IS_INSTANCEOF);
constants_fn!(class_constant_constants, "IS_PUBLIC" => 1, "IS_PROTECTED" => 2, "IS_PRIVATE" => 4, "IS_FINAL" => 32);
constants_fn!(function_constants, "IS_DEPRECATED" => 2048);
constants_fn!(
    builtin_attribute_constants,
    "TARGET_CLASS" => TARGET_CLASS, "TARGET_FUNCTION" => TARGET_FUNCTION, "TARGET_METHOD" => TARGET_METHOD,
    "TARGET_PROPERTY" => TARGET_PROPERTY, "TARGET_CLASS_CONSTANT" => TARGET_CLASS_CONSTANT,
    "TARGET_PARAMETER" => TARGET_PARAMETER, "TARGET_ALL" => 63, "IS_REPEATABLE" => 64,
);

static REFLECTION_CLASS: ClassDef =
    ClassDef { methods: class_methods, constants: class_constants, interfaces: &["Reflector"], ..ClassDef::new("ReflectionClass") };
static REFLECTION_OBJECT: ClassDef = ClassDef { parent: Some("ReflectionClass"), ..ClassDef::new("ReflectionObject") };
static REFLECTION_ENUM: ClassDef = ClassDef { parent: Some("ReflectionClass"), methods: enum_methods, ..ClassDef::new("ReflectionEnum") };
static REFLECTION_FUNCTION_ABSTRACT: ClassDef =
    ClassDef { is_abstract: true, interfaces: &["Reflector"], ..ClassDef::new("ReflectionFunctionAbstract") };
static REFLECTION_METHOD: ClassDef = ClassDef {
    parent: Some("ReflectionFunctionAbstract"),
    methods: method_methods,
    constants: method_constants,
    ..ClassDef::new("ReflectionMethod")
};
static REFLECTION_FUNCTION: ClassDef = ClassDef {
    parent: Some("ReflectionFunctionAbstract"),
    methods: function_methods,
    constants: function_constants,
    ..ClassDef::new("ReflectionFunction")
};
static REFLECTION_PARAMETER: ClassDef =
    ClassDef { methods: parameter_methods, interfaces: &["Reflector"], ..ClassDef::new("ReflectionParameter") };
static REFLECTION_TYPE: ClassDef = ClassDef { is_abstract: true, ..ClassDef::new("ReflectionType") };
static REFLECTION_NAMED_TYPE: ClassDef =
    ClassDef { parent: Some("ReflectionType"), methods: named_type_methods, ..ClassDef::new("ReflectionNamedType") };
static REFLECTION_UNION_TYPE: ClassDef =
    ClassDef { parent: Some("ReflectionType"), methods: compound_type_methods, ..ClassDef::new("ReflectionUnionType") };
static REFLECTION_INTERSECTION_TYPE: ClassDef =
    ClassDef { parent: Some("ReflectionType"), methods: compound_type_methods, ..ClassDef::new("ReflectionIntersectionType") };
static REFLECTION_ATTRIBUTE: ClassDef = ClassDef {
    methods: attribute_methods,
    constants: attribute_constants,
    interfaces: &["Reflector"],
    ..ClassDef::new("ReflectionAttribute")
};
static REFLECTION_PROPERTY: ClassDef = ClassDef {
    methods: property_methods,
    constants: property_constants,
    interfaces: &["Reflector"],
    ..ClassDef::new("ReflectionProperty")
};
static REFLECTION_CLASS_CONSTANT: ClassDef = ClassDef {
    methods: constant_methods,
    constants: class_constant_constants,
    interfaces: &["Reflector"],
    ..ClassDef::new("ReflectionClassConstant")
};
static REFLECTION_ENUM_UNIT_CASE: ClassDef =
    ClassDef { parent: Some("ReflectionClassConstant"), ..ClassDef::new("ReflectionEnumUnitCase") };
static REFLECTION_ENUM_BACKED_CASE: ClassDef =
    ClassDef { parent: Some("ReflectionEnumUnitCase"), ..ClassDef::new("ReflectionEnumBackedCase") };
fn reference_methods(name: &str) -> Option<MethodInfo> {
    let func: Method = match name {
        "fromarrayelement" => |_, args| Box::pin(async move {
            let array = arg(&args, 0);
            let key = arg(&args, 1);
            if !matches!(array, Value::Array(_)) {
                return Err(crate::Error::type_error("ReflectionReference::fromArrayElement(): Argument #1 ($array) must be of type array"));
            }
            if array.as_array().is_some_and(|items| items.get(&key).is_none()) {
                return Err(crate::Error::of("ReflectionException", "Array key not found"));
            }
            Ok(Value::Null)
        }),
        _ => return None,
    };
    Some(MethodInfo { func, is_static: true, visibility: Visibility::Public, class: "ReflectionReference" })
}

static REFLECTION_REFERENCE: ClassDef = ClassDef { is_final: true, methods: reference_methods, ..ClassDef::new("ReflectionReference") };
static REFLECTOR: ClassDef = ClassDef { is_interface: true, interfaces: &["Stringable"], ..ClassDef::new("Reflector") };
static REFLECTION_EXCEPTION: ClassDef = ClassDef { parent: Some("Exception"), ..ClassDef::new("ReflectionException") };
static ATTRIBUTE: ClassDef = ClassDef {
    methods: builtin_attribute_methods,
    constants: builtin_attribute_constants,
    is_final: true,
    ..ClassDef::new("Attribute")
};
static OVERRIDE: ClassDef = ClassDef { is_final: true, ..ClassDef::new("Override") };
static RETURN_TYPE_WILL_CHANGE: ClassDef = ClassDef { is_final: true, ..ClassDef::new("ReturnTypeWillChange") };
static ALLOW_DYNAMIC_PROPERTIES: ClassDef = ClassDef { is_final: true, ..ClassDef::new("AllowDynamicProperties") };
static SENSITIVE_PARAMETER: ClassDef = ClassDef { is_final: true, ..ClassDef::new("SensitiveParameter") };

pub fn register() {
    for def in [
        &REFLECTOR,
        &REFLECTION_CLASS,
        &REFLECTION_OBJECT,
        &REFLECTION_ENUM,
        &REFLECTION_FUNCTION_ABSTRACT,
        &REFLECTION_METHOD,
        &REFLECTION_FUNCTION,
        &REFLECTION_PARAMETER,
        &REFLECTION_TYPE,
        &REFLECTION_NAMED_TYPE,
        &REFLECTION_UNION_TYPE,
        &REFLECTION_INTERSECTION_TYPE,
        &REFLECTION_ATTRIBUTE,
        &REFLECTION_PROPERTY,
        &REFLECTION_CLASS_CONSTANT,
        &REFLECTION_ENUM_UNIT_CASE,
        &REFLECTION_ENUM_BACKED_CASE,
        &REFLECTION_EXCEPTION,
        &REFLECTION_REFERENCE,
        &ATTRIBUTE,
        &OVERRIDE,
        &RETURN_TYPE_WILL_CHANGE,
        &ALLOW_DYNAMIC_PROPERTIES,
        &SENSITIVE_PARAMETER,
    ] {
        insert_class(def);
    }
}
