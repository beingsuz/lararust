use crate::class::{
    ClassDef, Ctx, MethodInfo, MethodMeta, ParamMeta, Visibility, ancestry, bare, class, find_method, find_method_meta,
    insert_class, instantiate, is_a, put,
};
use crate::object::BoxFuture;
use crate::{Array, Error, Result, Value, arg};

fn reflection_error(message: String) -> Error {
    Error::of("ReflectionException", message)
}

fn class_of(value: &Value) -> Result<&'static ClassDef> {
    let name = match value {
        Value::Object(o) => o.class().to_owned(),
        other => other.to_php_string().trim_start_matches('\\').to_owned(),
    };
    class(&name).ok_or_else(|| reflection_error(format!("Class \"{name}\" does not exist")))
}

fn stored_class(ctx: &Ctx) -> Result<&'static ClassDef> {
    class_of(&ctx.this.prop("name").clone().coalesce(|| ctx.this.prop("class")))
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

fn all_method_names(def: &'static ClassDef) -> Vec<&'static str> {
    let mut seen: Vec<&'static str> = Vec::new();
    for level in ancestry(def.name) {
        for name in level.method_names {
            if !seen.iter().any(|s| s.eq_ignore_ascii_case(name)) {
                seen.push(name);
            }
        }
    }
    seen
}

fn method_of(ctx: &Ctx) -> Result<(&'static ClassDef, MethodMeta)> {
    let class_name = ctx.this.prop("class").to_php_string();
    let method = ctx.this.prop("name").to_php_string();
    find_method_meta(&class_name, &method)
        .ok_or_else(|| reflection_error(format!("Method {class_name}::{method}() does not exist")))
}

fn short_name(name: &str) -> &str {
    name.rsplit('\\').next().unwrap_or(name)
}

async fn type_object(type_name: Option<&'static str>) -> Result<Value> {
    let Some(text) = type_name else { return Ok(Value::Null) };
    let nullable = text.starts_with('?');
    let bare_text = text.trim_start_matches('?');
    if bare_text.contains('|') {
        let mut types = Vec::new();
        for part in bare_text.split('|') {
            types.push(make("ReflectionNamedType", vec![("__type", Value::from(part)), ("__nullable", Value::Bool(part == "null"))]).await?);
        }
        let allows_null = bare_text.split('|').any(|p| p == "null" || p == "mixed");
        return make("ReflectionUnionType", vec![("__types", Value::from(types)), ("__nullable", Value::Bool(allows_null))]).await;
    }
    let allows_null = nullable || bare_text == "null" || bare_text == "mixed";
    make("ReflectionNamedType", vec![("__type", Value::from(bare_text)), ("__nullable", Value::Bool(allows_null))]).await
}

const BUILTIN_TYPES: &[&str] = &[
    "int", "float", "string", "bool", "array", "callable", "iterable", "object", "mixed", "void", "null", "never",
    "false", "true", "static",
];

async fn new_with_named(def: &'static ClassDef, args: Value) -> Result<Value> {
    let Some(items) = args.as_array() else { return instantiate(def.name, vec![]).await };
    if items.is_list() {
        return instantiate(def.name, items.values().cloned().collect()).await;
    }
    let params = find_method_meta(def.name, "__construct").map(|(_, m)| m).map(|m| (m.params, m.defaults));
    let Some((params, defaults)) = params else {
        return instantiate(def.name, items.values().cloned().collect()).await;
    };
    let mut ordered = Vec::new();
    let mut positional = items.iter().filter(|(k, _)| matches!(k, crate::Key::Int(_))).map(|(_, v)| v.clone());
    for (index, param) in params.iter().enumerate() {
        let named = items.get_key(&crate::Key::Str(param.name.to_owned())).cloned();
        let value = match named.or_else(|| positional.next()) {
            Some(value) => value,
            None if param.has_default => match defaults {
                Some(defaults) => defaults(index).await?,
                None => Value::Null,
            },
            None => break,
        };
        ordered.push(value);
    }
    instantiate(def.name, ordered).await
}

type Method = fn(Ctx, Vec<Value>) -> BoxFuture<'static, Result<Value>>;

fn info(func: Method, class: &'static str, is_static: bool) -> Option<MethodInfo> {
    Some(MethodInfo { func, is_static, visibility: Visibility::Public, class })
}

fn class_methods(name: &str) -> Option<MethodInfo> {
    let func: Method = match name {
        "__construct" => |ctx, args| Box::pin(async move {
            let def = class_of(&arg(&args, 0))?;
            put(&ctx.this, "name", Value::from(def.name));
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
        "isabstract" => |ctx, _| Box::pin(async move { Ok(Value::Bool(stored_class(&ctx)?.is_abstract)) }),
        "isfinal" => |ctx, _| Box::pin(async move { Ok(Value::Bool(stored_class(&ctx)?.is_final)) }),
        "isenum" => |ctx, _| Box::pin(async move { Ok(Value::Bool(stored_class(&ctx)?.interfaces.contains(&"UnitEnum"))) }),
        "isuserdefined" => |_, _| Box::pin(async { Ok(Value::Bool(true)) }),
        "isinternal" => |_, _| Box::pin(async { Ok(Value::Bool(false)) }),
        "isanonymous" => |ctx, _| Box::pin(async move { Ok(Value::Bool(stored_class(&ctx)?.name.contains("Anon_"))) }),
        "isinstantiable" => |ctx, _| Box::pin(async move {
            let def = stored_class(&ctx)?;
            let public_constructor = find_method(def.name, "__construct").is_none_or(|m| m.visibility == Visibility::Public);
            Ok(Value::Bool(!def.is_abstract && !def.is_interface && public_constructor))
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
                Value::Object(o) if o.class() == "ReflectionClass" => o.get("name").to_php_string(),
                other => other.to_php_string(),
            };
            Ok(Value::Bool(!crate::object::same_class(def.name, &target) && is_a(def.name, &target)))
        }),
        "implementsinterface" => |ctx, args| Box::pin(async move {
            Ok(Value::Bool(is_a(stored_class(&ctx)?.name, &arg(&args, 0).to_php_string())))
        }),
        "isinstance" => |ctx, args| Box::pin(async move {
            Ok(Value::Bool(matches!(arg(&args, 0), Value::Object(o) if is_a(o.class(), stored_class(&ctx)?.name))))
        }),
        "getinterfacenames" => |ctx, _| Box::pin(async move {
            let found = crate::builtins::class_implements(&[Value::from(stored_class(&ctx)?.name)])?;
            Ok(Value::from(found.iter().into_iter().map(|(_, v)| v).collect::<Vec<_>>()))
        }),
        "gettraitnames" => |ctx, _| Box::pin(async move {
            Ok(Value::from(stored_class(&ctx)?.traits.iter().map(|t| Value::from(*t)).collect::<Vec<_>>()))
        }),
        "hasmethod" => |ctx, args| Box::pin(async move {
            let def = stored_class(&ctx)?;
            let name = arg(&args, 0).to_php_string();
            Ok(Value::Bool(find_method_meta(def.name, &name).is_some() || find_method(def.name, &name).is_some()))
        }),
        "getmethod" => |ctx, args| Box::pin(async move {
            let def = stored_class(&ctx)?;
            let name = arg(&args, 0).to_php_string();
            let (owner, meta) = find_method_meta(def.name, &name)
                .ok_or_else(|| reflection_error(format!("Method {}::{name}() does not exist", def.name)))?;
            reflect_method(owner, &meta).await
        }),
        "getmethods" => |ctx, _| Box::pin(async move {
            let def = stored_class(&ctx)?;
            let mut out = Vec::new();
            for name in all_method_names(def) {
                if let Some((owner, meta)) = find_method_meta(def.name, name) {
                    out.push(reflect_method(owner, &meta).await?);
                }
            }
            Ok(Value::from(out))
        }),
        "getconstructor" => |ctx, _| Box::pin(async move {
            match find_method_meta(stored_class(&ctx)?.name, "__construct") {
                Some((owner, meta)) => reflect_method(owner, &meta).await,
                None => Ok(Value::Null),
            }
        }),
        "hasproperty" => |ctx, args| Box::pin(async move {
            let name = arg(&args, 0).to_php_string();
            Ok(Value::Bool(ancestry(stored_class(&ctx)?.name).iter().any(|d| d.property_names.contains(&name.as_str()))))
        }),
        "getproperty" => |ctx, args| Box::pin(async move {
            let def = stored_class(&ctx)?;
            make("ReflectionProperty", vec![("name", arg(&args, 0)), ("class", Value::from(def.name))]).await
        }),
        "getproperties" => |ctx, _| Box::pin(async move {
            let def = stored_class(&ctx)?;
            let mut out = Vec::new();
            for level in ancestry(def.name) {
                for name in level.property_names {
                    out.push(make("ReflectionProperty", vec![("name", Value::from(*name)), ("class", Value::from(level.name))]).await?);
                }
            }
            Ok(Value::from(out))
        }),
        "hasconstant" => |ctx, args| Box::pin(async move {
            let def = stored_class(&ctx)?;
            Ok(Value::Bool(crate::class::class_constant(def.name, &arg(&args, 0).to_php_string()).await?.is_some()))
        }),
        "getconstant" => |ctx, args| Box::pin(async move {
            let def = stored_class(&ctx)?;
            Ok(crate::class::class_constant(def.name, &arg(&args, 0).to_php_string()).await?.unwrap_or(Value::Bool(false)))
        }),
        "getconstants" => |ctx, _| Box::pin(async move {
            let def = stored_class(&ctx)?;
            let mut out = Array::new();
            for level in ancestry(def.name).into_iter().rev() {
                for name in level.constant_names {
                    if let Some(value) = crate::class::class_constant(def.name, name).await? {
                        out.insert(Value::from(*name), value);
                    }
                }
            }
            Ok(Value::from(out))
        }),
        "newinstance" => |ctx, args| Box::pin(async move { instantiate(stored_class(&ctx)?.name, args).await }),
        "newinstanceargs" => |ctx, args| Box::pin(async move { new_with_named(stored_class(&ctx)?, arg(&args, 0)).await }),
        "newinstancewithoutconstructor" => |ctx, _| Box::pin(async move { bare(stored_class(&ctx)?).await }),
        "getattributes" => |ctx, args| Box::pin(async move {
            let def = stored_class(&ctx)?;
            let filter = args.first().map(Value::to_php_string);
            let Some(attributes) = def.attributes else { return Ok(Value::from(Vec::<Value>::new())) };
            let mut out = Vec::new();
            for (_, attribute) in attributes().await?.iter() {
                let name = attribute.index(0).to_php_string();
                if filter.as_ref().is_some_and(|f| !is_a(&name, f) && !crate::object::same_class(&name, f)) {
                    continue;
                }
                out.push(make("ReflectionAttribute", vec![("__name", Value::from(name)), ("__args", attribute.index(1))]).await?);
            }
            Ok(Value::from(out))
        }),
        "getfilename" | "getdoccomment" | "getstartline" | "getendline" | "getextension" => {
            |_, _| Box::pin(async { Ok(Value::Bool(false)) })
        }
        _ => return None,
    };
    info(func, "ReflectionClass", false)
}

fn method_methods(name: &str) -> Option<MethodInfo> {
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
            let (owner, meta) = find_method_meta(&class_name, &method)
                .ok_or_else(|| reflection_error(format!("Method {class_name}::{method}() does not exist")))?;
            put(&ctx.this, "name", Value::from(meta.name));
            put(&ctx.this, "class", Value::from(owner.name));
            Ok(Value::Null)
        }),
        "getname" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("name")) }),
        "getshortname" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("name")) }),
        "getdeclaringclass" => |ctx, _| Box::pin(async move { reflect_class(method_of(&ctx)?.0).await }),
        "getparameters" => |ctx, _| Box::pin(async move {
            let (owner, meta) = method_of(&ctx)?;
            let mut out = Vec::new();
            for (position, param) in meta.params.iter().enumerate() {
                out.push(make("ReflectionParameter", vec![
                    ("name", Value::from(param.name)),
                    ("__class", Value::from(owner.name)),
                    ("__method", Value::from(meta.name)),
                    ("__position", Value::from(position)),
                ]).await?);
            }
            Ok(Value::from(out))
        }),
        "getnumberofparameters" => |ctx, _| Box::pin(async move { Ok(Value::from(method_of(&ctx)?.1.params.len())) }),
        "getnumberofrequiredparameters" => |ctx, _| Box::pin(async move {
            Ok(Value::from(method_of(&ctx)?.1.params.iter().filter(|p| !p.has_default && !p.variadic).count()))
        }),
        "getreturntype" => |ctx, _| Box::pin(async move { type_object(method_of(&ctx)?.1.return_type).await }),
        "hasreturntype" => |ctx, _| Box::pin(async move { Ok(Value::Bool(method_of(&ctx)?.1.return_type.is_some())) }),
        "isstatic" => |ctx, _| Box::pin(async move {
            let (owner, meta) = method_of(&ctx)?;
            Ok(Value::Bool(find_method(owner.name, meta.name).is_some_and(|m| m.is_static)))
        }),
        "isabstract" => |ctx, _| Box::pin(async move { Ok(Value::Bool(method_of(&ctx)?.1.is_abstract)) }),
        "isconstructor" => |ctx, _| Box::pin(async move { Ok(Value::Bool(method_of(&ctx)?.1.name.eq_ignore_ascii_case("__construct"))) }),
        "ispublic" | "isprotected" | "isprivate" => |_, _| Box::pin(async { Ok(Value::Null) }),
        "invoke" => |ctx, args| Box::pin(async move {
            let (owner, meta) = method_of(&ctx)?;
            let target = arg(&args, 0);
            let rest = args.into_iter().skip(1).collect();
            invoke_method(owner, meta, target, rest).await
        }),
        "invokeargs" => |ctx, args| Box::pin(async move {
            let (owner, meta) = method_of(&ctx)?;
            let rest = arg(&args, 1).iter().into_iter().map(|(_, v)| v).collect();
            invoke_method(owner, meta, arg(&args, 0), rest).await
        }),
        "setaccessible" => |_, _| Box::pin(async { Ok(Value::Null) }),
        "getdoccomment" | "getfilename" => |_, _| Box::pin(async { Ok(Value::Bool(false)) }),
        "getattributes" => |_, _| Box::pin(async { Ok(Value::from(Vec::<Value>::new())) }),
        _ => return None,
    };
    info(func, "ReflectionMethod", false)
}

async fn invoke_method(owner: &'static ClassDef, meta: MethodMeta, target: Value, args: Vec<Value>) -> Result<Value> {
    let info = find_method(owner.name, meta.name)
        .ok_or_else(|| reflection_error(format!("Method {}::{}() does not exist", owner.name, meta.name)))?;
    let static_class = match &target {
        Value::Object(o) => o.class().to_owned(),
        _ => owner.name.to_owned(),
    };
    let ctx = Ctx { this: if info.is_static { Value::Null } else { target }, class: info.class, static_class: static_class.as_str().into() };
    (info.func)(ctx, args).await
}

fn param_of(ctx: &Ctx) -> Result<(ParamMeta, MethodMeta, usize)> {
    let class_name = ctx.this.prop("__class").to_php_string();
    let method = ctx.this.prop("__method").to_php_string();
    let position = ctx.this.prop("__position").to_int() as usize;
    let (_, meta) = find_method_meta(&class_name, &method)
        .ok_or_else(|| reflection_error(format!("Method {class_name}::{method}() does not exist")))?;
    let param = *meta.params.get(position).ok_or_else(|| reflection_error("The parameter specified by its offset could not be found".into()))?;
    Ok((param, meta, position))
}

fn parameter_methods(name: &str) -> Option<MethodInfo> {
    let func: Method = match name {
        "getname" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("name")) }),
        "getposition" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("__position")) }),
        "gettype" => |ctx, _| Box::pin(async move { type_object(param_of(&ctx)?.0.type_name).await }),
        "hastype" => |ctx, _| Box::pin(async move { Ok(Value::Bool(param_of(&ctx)?.0.type_name.is_some())) }),
        "allowsnull" => |ctx, _| Box::pin(async move {
            Ok(Value::Bool(param_of(&ctx)?.0.type_name.is_none_or(|t| t.starts_with('?') || t.split('|').any(|p| p == "null" || p == "mixed"))))
        }),
        "isoptional" => |ctx, _| Box::pin(async move {
            let (param, meta, position) = param_of(&ctx)?;
            Ok(Value::Bool(param.variadic || meta.params[position..].iter().all(|p| p.has_default || p.variadic)))
        }),
        "isdefaultvalueavailable" => |ctx, _| Box::pin(async move { Ok(Value::Bool(param_of(&ctx)?.0.has_default)) }),
        "getdefaultvalue" => |ctx, _| Box::pin(async move {
            let (param, meta, position) = param_of(&ctx)?;
            if !param.has_default {
                return Err(reflection_error("Internal error: Failed to retrieve the default value".into()));
            }
            match meta.defaults {
                Some(defaults) => defaults(position).await,
                None => Ok(Value::Null),
            }
        }),
        "isvariadic" => |ctx, _| Box::pin(async move { Ok(Value::Bool(param_of(&ctx)?.0.variadic)) }),
        "ispassedbyreference" => |ctx, _| Box::pin(async move { Ok(Value::Bool(param_of(&ctx)?.0.by_ref)) }),
        "ispromoted" => |ctx, _| Box::pin(async move { Ok(Value::Bool(param_of(&ctx)?.0.promoted)) }),
        "getdeclaringclass" => |ctx, _| Box::pin(async move { reflect_class(class_of(&ctx.this.prop("__class"))?).await }),
        "getdeclaringfunction" => |ctx, _| Box::pin(async move {
            make("ReflectionMethod", vec![("name", ctx.this.prop("__method")), ("class", ctx.this.prop("__class"))]).await
        }),
        "getclass" => |ctx, _| Box::pin(async move {
            match param_of(&ctx)?.0.type_name.map(|t| t.trim_start_matches('?')) {
                Some(t) if !BUILTIN_TYPES.contains(&t) && !t.contains('|') => reflect_class(class_of(&Value::from(t))?).await,
                _ => Ok(Value::Null),
            }
        }),
        "getattributes" => |_, _| Box::pin(async { Ok(Value::from(Vec::<Value>::new())) }),
        _ => return None,
    };
    info(func, "ReflectionParameter", false)
}

fn named_type_methods(name: &str) -> Option<MethodInfo> {
    let func: Method = match name {
        "getname" | "__tostring" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("__type")) }),
        "allowsnull" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("__nullable")) }),
        "isbuiltin" => |ctx, _| Box::pin(async move {
            Ok(Value::Bool(BUILTIN_TYPES.contains(&ctx.this.prop("__type").to_php_string().as_str())))
        }),
        _ => return None,
    };
    info(func, "ReflectionNamedType", false)
}

fn union_type_methods(name: &str) -> Option<MethodInfo> {
    let func: Method = match name {
        "gettypes" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("__types")) }),
        "allowsnull" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("__nullable")) }),
        "__tostring" => |ctx, _| Box::pin(async move {
            let names: Vec<String> = ctx.this.prop("__types").iter().into_iter().map(|(_, t)| t.prop("__type").to_php_string()).collect();
            Ok(Value::from(names.join("|")))
        }),
        _ => return None,
    };
    info(func, "ReflectionUnionType", false)
}

fn attribute_methods(name: &str) -> Option<MethodInfo> {
    let func: Method = match name {
        "getname" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("__name")) }),
        "getarguments" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("__args")) }),
        "newinstance" => |ctx, _| Box::pin(async move {
            let def = class_of(&ctx.this.prop("__name"))?;
            new_with_named(def, ctx.this.prop("__args")).await
        }),
        _ => return None,
    };
    info(func, "ReflectionAttribute", false)
}

fn property_methods(name: &str) -> Option<MethodInfo> {
    let func: Method = match name {
        "getname" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("name")) }),
        "getvalue" => |ctx, args| Box::pin(async move { Ok(arg(&args, 0).prop(&ctx.this.prop("name").to_php_string())) }),
        "setvalue" => |ctx, args| Box::pin(async move {
            put(&arg(&args, 0), &ctx.this.prop("name").to_php_string(), arg(&args, 1));
            Ok(Value::Null)
        }),
        "getdeclaringclass" => |ctx, _| Box::pin(async move { reflect_class(class_of(&ctx.this.prop("class"))?).await }),
        "setaccessible" => |_, _| Box::pin(async { Ok(Value::Null) }),
        "ispublic" => |_, _| Box::pin(async { Ok(Value::Bool(true)) }),
        "isstatic" | "isreadonly" | "ispromoted" => |_, _| Box::pin(async { Ok(Value::Bool(false)) }),
        "getattributes" => |_, _| Box::pin(async { Ok(Value::from(Vec::<Value>::new())) }),
        _ => return None,
    };
    info(func, "ReflectionProperty", false)
}

macro_rules! reflection_class {
    ($ident:ident, $name:literal, $methods:expr) => {
        static $ident: ClassDef = ClassDef { methods: $methods, ..ClassDef::new($name) };
    };
}

reflection_class!(REFLECTION_CLASS, "ReflectionClass", class_methods);
reflection_class!(REFLECTION_METHOD, "ReflectionMethod", method_methods);
reflection_class!(REFLECTION_PARAMETER, "ReflectionParameter", parameter_methods);
reflection_class!(REFLECTION_NAMED_TYPE, "ReflectionNamedType", named_type_methods);
reflection_class!(REFLECTION_UNION_TYPE, "ReflectionUnionType", union_type_methods);
reflection_class!(REFLECTION_ATTRIBUTE, "ReflectionAttribute", attribute_methods);
reflection_class!(REFLECTION_PROPERTY, "ReflectionProperty", property_methods);

static REFLECTION_OBJECT: ClassDef = ClassDef { parent: Some("ReflectionClass"), ..ClassDef::new("ReflectionObject") };
static REFLECTION_EXCEPTION: ClassDef = ClassDef { parent: Some("Exception"), ..ClassDef::new("ReflectionException") };

pub fn register() {
    for def in [
        &REFLECTION_CLASS,
        &REFLECTION_OBJECT,
        &REFLECTION_METHOD,
        &REFLECTION_PARAMETER,
        &REFLECTION_NAMED_TYPE,
        &REFLECTION_UNION_TYPE,
        &REFLECTION_ATTRIBUTE,
        &REFLECTION_PROPERTY,
        &REFLECTION_EXCEPTION,
    ] {
        insert_class(def);
    }
}
