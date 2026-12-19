pub mod bind;
pub mod guards;
pub mod hints;
pub mod json;
pub mod memo;
pub mod sentinel;

use super::ast::{Arg, Expr};
use super::lower::{Ctx, Gap, V};
use super::ty::Ty;

pub fn intercept(ctx: &mut Ctx<'_>, e: &Expr, want: Option<&Ty>) -> Option<Result<V, Gap>> {
    match e {
        Expr::Call(f, args) if f == "sprintf" => bind::sprintf(ctx, args),
        Expr::Call(f, args) if f == "__" => bind::translate(ctx, args),
        Expr::Call(f, args) if f == bind::RATE_CHECK => bind::rate_limit(ctx, true, args),
        Expr::Call(f, args) if f == bind::RATE_HIT => bind::rate_limit(ctx, false, args),
        Expr::Static(class, name, args) if class.trim_start_matches('\\').rsplit('\\').next() == Some("Cookie") && name == "queue" => bind::cookie_queue(ctx, args),
        Expr::Throw(inner) => match &**inner {
            Expr::New(class, args) => bind::throw_display(ctx, class, args, want),
            _ => None,
        },
        Expr::Static(class, method, args) if matches!(class.as_str(), "self" | "static") => {
            hints::record(ctx, class, method, args);
            None
        }
        Expr::Method(recv, name, args) if matches!(&**recv, Expr::Call(f, a) if f == super::ast::NULLSAFE && a.len() == 1) => Some(nullsafe(ctx, recv, name, args, want)),
        Expr::Call(f, args) if f == super::ast::NULLSAFE && args.len() == 1 => Some(ctx.expr(&args[0].value, want)),
        Expr::Method(recv, name, args) if name == "delete" && args.is_empty() => delete(ctx, recv),
        Expr::Method(recv, name, args) if name == "exists" && args.is_empty() && matches!(probe(ctx, recv), Some(t) if matches!(t.base(), Ty::Model(m) if ctx.schema.model(m).is_some_and(|i| i.is_model))) => {
            ctx.notes.insert(format!("{}: exists() on a loaded model asks whether its table has a row, which it does", ctx.model.name));
            Some(ctx.expr(recv, None).map(|v| match v.ty {
                Ty::Opt(_) => V::new(format!("{}.is_some()", v.wrapped()), Ty::Bool),
                _ => V::new("true", Ty::Bool),
            }))
        }
        Expr::Method(recv, name, args) if name == "updateOrCreate" && matches!(&**recv, Expr::Method(..)) => match args.as_slice() {
            [Arg { value: Expr::Array(keys), .. }, Arg { value: Expr::Array(values), .. }] => {
                super::events::intercept(ctx, e, want).or_else(|| update_or_create(ctx, recv, keys, values))
            }
            _ => None,
        },
        Expr::Method(recv, name, args) if name == "update" => match (&**recv, args.as_slice()) {
            (Expr::Static(class, method, given), [Arg { value: Expr::Array(items), name: None }])
                if matches!(class.as_str(), "self" | "static") && given.is_empty() && memo::memoized(&ctx.model.name, method) =>
            {
                Some(update_memo(ctx, recv, method, items))
            }
            _ => None,
        },
        Expr::Method(recv, name, args) if name == "contains" && args.len() == 1 && !matches!(args[0].value, Expr::Closure(_)) => contains_key(ctx, recv, &args[0].value),
        Expr::Prop(recv, name, _) if name == "exists" => exists(ctx, recv),
        Expr::Prop(recv, name, false)
            if want.is_some_and(|w| !w.is_opt() && *w != Ty::Infer) && !matches!(&**recv, Expr::Var(v) if v == "this") && !ctx.model.dir.starts_with("extensions") =>
        {
            required_read(ctx, recv, name, want)
        }
        Expr::Prop(recv, name, _) if shaped_column(ctx, recv, name).is_some() => shaped_read(ctx, recv, name),
        Expr::Cast(kind, inner) if kind == "object" && probe(ctx, inner).is_some_and(|t| matches!(t.base(), Ty::Model(m) if ctx.schema.model(m).is_some_and(|i| i.plain))) => Some(ctx.expr(inner, want)),
        Expr::Call(f, args) if f == guards::UNSAVED && args.len() == 1 => Some(unsaved_read(ctx, &args[0].value, want)),
        Expr::Ternary(test, Some(then), otherwise) if matches!(&**test, Expr::Var(_)) => narrow_ternary(ctx, test, then, otherwise, want),
        Expr::Binary(op, l, r) if op == "&&" && matches!(&**l, Expr::Static(c, m, a) if c.ends_with("Auth") && m == "check" && a.is_empty()) => Some(signed_in(ctx, r)),
        Expr::Static(class, name, _) if class.trim_start_matches('\\').rsplit('\\').next() == Some("DB") && name == "transaction" => {
            super::events::intercept(ctx, e, want).or_else(|| super::extensions::payments::transaction(ctx, e))
        }
        Expr::Call(f, args) if f == guards::INSERT => insert(ctx, args),
        Expr::Call(f, args) if f == super::pricing::OBJECT_PROP => match args.as_slice() {
            [owner, Arg { value: Expr::Str(name), .. }] => object_prop(ctx, &owner.value, name),
            _ => None,
        },
        Expr::Call(f, args) if f == super::events::EACH_SOURCE && args.len() == 1 => Some(ctx.expr(&args[0].value, want).map(|v| match v.ty.clone() {
            Ty::Opt(inner) => {
                ctx.fallible = true;
                let source = if v.place { format!("{}.as_ref()", v.code) } else { v.wrapped() };
                V::new(format!("{source}.ok_or_else(|| laravel::Error::msg(\"Call to a member function each() on null\"))?"), *inner)
            }
            _ => v,
        })),
        Expr::Method(recv, name, args) if name == "load" && !args.is_empty() && args.iter().all(|a| matches!(a.value, Expr::Str(_))) => loaded(ctx, recv, args),
        _ => None,
    }
}

fn probe(ctx: &mut Ctx<'_>, e: &Expr) -> Option<Ty> {
    let probing = ctx.probing;
    ctx.probing = true;
    let saved = (ctx.uses.clone(), ctx.is_async, ctx.fallible, ctx.ambient, ctx.ambient_request, ctx.ambient_session);
    let ty = ctx.expr(e, None).ok().map(|v| v.ty);
    (ctx.uses, ctx.is_async, ctx.fallible, ctx.ambient, ctx.ambient_request, ctx.ambient_session) = saved;
    ctx.probing = probing;
    ty
}

fn is_model(ctx: &Ctx<'_>, ty: &Ty) -> bool {
    matches!(ty.base(), Ty::Model(m) if ctx.schema.model(m).is_some_and(|i| i.is_model))
}

fn exists(ctx: &mut Ctx<'_>, recv: &Expr) -> Option<Result<V, Gap>> {
    let ty = probe(ctx, recv)?;
    let Ty::Model(model) = ty.base() else { return None };
    if !is_model(ctx, &ty) || ctx.schema.model(model).is_some_and(|m| m.field("exists").is_some()) {
        return None;
    }
    Some(ctx.expr(recv, None).map(|v| match v.ty {
        Ty::Opt(_) => V::new(format!("{}.is_some()", v.wrapped()), Ty::Bool),
        _ => V::new("true", Ty::Bool),
    }))
}

fn loaded(ctx: &mut Ctx<'_>, recv: &Expr, args: &[Arg]) -> Option<Result<V, Gap>> {
    let ty = probe(ctx, recv)?;
    if !is_model(ctx, &ty) {
        return None;
    }
    let names: Vec<String> = args.iter().filter_map(|a| if let Expr::Str(s) = &a.value { Some(s.clone()) } else { None }).collect();
    ctx.notes.insert(format!("{}: load({}) is left to the lazy relation reads, which query when first read", ctx.model.name, names.join(", ")));
    Some(ctx.expr(recv, None))
}

fn unsaved_read(ctx: &mut Ctx<'_>, e: &Expr, want: Option<&Ty>) -> Result<V, Gap> {
    if let Expr::Method(recv, name, args) = e
        && args.is_empty()
        && let Some(done) = unsaved_relation(ctx, recv, name)
    {
        return done;
    }
    let Expr::Prop(recv, name, _) = e else { return ctx.expr(e, want) };
    let Some(Ty::Opt(inner)) = probe(ctx, recv) else { return ctx.expr(e, want) };
    let Ty::Model(model) = *inner else { return ctx.expr(e, want) };
    let Some(rel) = ctx.schema.model(&model).and_then(|m| m.relation(name)).cloned() else { return ctx.expr(e, want) };
    if !matches!(rel.kind.as_str(), "HasMany" | "BelongsToMany" | "MorphMany" | "HasManyThrough") {
        return ctx.expr(e, want);
    }
    let owner = ctx.expr(recv, None)?;
    ctx.is_async = true;
    ctx.fallible = true;
    ctx.uses.insert("crate::support::relation_list".into());
    ctx.notes.insert(format!("{}: {model}::{name} of a model that does not exist yet reads as empty, as Eloquent's query on a null key does", ctx.model.name));
    let field = &rel.field;
    let source = if owner.place { format!("{}.as_ref()", owner.code) } else { owner.wrapped() };
    Ok(V::new(
        format!("match {source} {{\n    Some(m) => relation_list(m.{field}.try_loaded(), m.{field}().get()).await?,\n    None => Vec::new(),\n}}"),
        Ty::Models(rel.related.clone()),
    ))
}

fn unsaved_relation(ctx: &mut Ctx<'_>, recv: &Expr, name: &str) -> Option<Result<V, Gap>> {
    let Ty::Opt(inner) = probe(ctx, recv)? else { return None };
    let Ty::Model(model) = *inner else { return None };
    let info = ctx.schema.model(&model)?;
    let rel = info.relation(name).filter(|r| r.kind == "HasMany")?.clone();
    let (key, _) = info.field(&info.key)?;
    let related = ctx.schema.model(&rel.related)?;
    let (fk, _) = related.field(&format!("{}_id", crate::naming::snake(&model)))?;
    Some((|| {
        let owner = ctx.expr(recv, None)?;
        let source = if owner.place { format!("{}.as_ref()", owner.code) } else { owner.wrapped() };
        let path = ctx.schema.path(&rel.related);
        ctx.uses.insert(path);
        let related = rel.related.clone();
        Ok(V::new(format!("{related}::query().filter({related}::{fk}.is_in({source}.map(|m| m.{key})))"), Ty::Query(related)))
    })())
}

fn narrow_ternary(ctx: &mut Ctx<'_>, test: &Expr, then: &Expr, otherwise: &Expr, want: Option<&Ty>) -> Option<Result<V, Gap>> {
    let Expr::Var(name) = test else { return None };
    let Ty::Opt(inner) = probe(ctx, test)? else { return None };
    if !inner.is_copy() || !matches!(*inner, Ty::Int(_) | Ty::Bool) {
        return None;
    }
    Some((|| {
        let v = ctx.expr(test, None)?;
        let truthy = match *inner {
            Ty::Bool => "found".to_owned(),
            _ => "found != 0".to_owned(),
        };
        ctx.push_scope();
        ctx.bind(name, V::new("found", (*inner).clone()));
        let a = ctx.expr(then, want);
        ctx.pop_scope();
        let a = a?;
        let b = ctx.expr(otherwise, Some(&a.ty))?;
        let b = ctx.coerce(b, &a.ty)?;
        Ok(V::new(format!("match {} {{\n    Some(found) if {truthy} => {},\n    _ => {},\n}}", v.wrapped(), a.code, b.code), a.ty))
    })())
}

fn signed_in(ctx: &mut Ctx<'_>, rhs: &Expr) -> Result<V, Gap> {
    let rhs = super::events::map_expr(rhs, &mut |e| {
        matches!(e, Expr::Static(c, m, a) if c.ends_with("Auth") && m == "id" && a.is_empty()).then(|| Expr::Var("__signed_in_id".into()))
    });
    ctx.ambient = true;
    ctx.push_scope();
    ctx.bind("__signed_in_id", V::new("signed_in.id", Ty::Int("u64")));
    let v = ctx.expr(&rhs, Some(&Ty::Bool));
    ctx.pop_scope();
    let v = v?;
    let test = ctx.truthy(&v)?;
    let binding = if test.contains("signed_in") { "signed_in" } else { "_" };
    Ok(V::new(format!("match auth_user {{\n    Some({binding}) => {test},\n    None => false,\n}}"), Ty::Bool))
}

fn contains_key(ctx: &mut Ctx<'_>, recv: &Expr, key: &Expr) -> Option<Result<V, Gap>> {
    let Ty::Models(model) = probe(ctx, recv)? else { return None };
    let info = ctx.schema.model(&model)?;
    let (field, key_ty) = info.field(&info.key)?;
    if !matches!(key_ty, Ty::Int(_)) {
        return None;
    }
    Some((|| {
        let list = ctx.expr(recv, None)?;
        let k = ctx.expr(key, None)?;
        let test = match &k.ty {
            Ty::Int(_) => format!("m.{field} == {}", k.code),
            Ty::Opt(inner) if matches!(**inner, Ty::Int(_)) => format!("{}.is_some_and(|k| m.{field} == k)", k.wrapped()),
            other => return Err(Gap::Untyped(format!("contains() of {other}"))),
        };
        Ok(V::new(format!("{}.iter().any(|m| {test})", list.wrapped()), Ty::Bool))
    })())
}

fn update_memo(ctx: &mut Ctx<'_>, recv: &Expr, method: &str, items: &[(Option<Expr>, Expr)]) -> Result<V, Gap> {
    let owner = ctx.expr(recv, None)?;
    let (model, optional) = match &owner.ty {
        Ty::Model(m) => (m.clone(), false),
        Ty::Opt(inner) if matches!(&**inner, Ty::Model(_)) => (inner.base().to_string(), true),
        other => return Err(Gap::Untyped(format!("update() on {other}"))),
    };
    let info = ctx.schema.model(&model).filter(|i| i.is_model).ok_or_else(|| Gap::Unbound(format!("{model}::update()")))?;
    let mut fields = Vec::new();
    for (key, value) in items {
        let Some(Expr::Str(column)) = key else { return Err(Gap::Unsupported("update() with a computed column".into())) };
        let (rust, ty) = info.field(column).ok_or_else(|| Gap::Unbound(format!("{model}::${column}")))?;
        let v = ctx.expr(value, Some(&ty))?;
        let v = ctx.coerce(v, &ty)?;
        fields.push(format!("{rust}: {}", v.owned()));
    }
    ctx.is_async = true;
    ctx.fallible = true;
    ctx.notes.insert(format!("{}::{method}: updating the memoized value stores it back, as PHP's once() hands out one shared object", ctx.model.name));
    let key = format!("({},)", crate::naming::rust_string(&format!("{}::{method}", ctx.model.name)));
    let write = format!("laravel::model::update!(memoized {{ {} }}).await?;", fields.join(", "));
    Ok(V::new(
        if optional {
            format!("if let Some(mut memoized) = {} {{\n    {write}\n    crate::support::remember(&crate::support::memo({key}).await, Some(memoized))?;\n}}", owner.code)
        } else {
            format!("{{\n    let mut memoized = {};\n    {write}\n    crate::support::remember(&crate::support::memo({key}).await, memoized)?;\n}}", owner.code)
        },
        Ty::Unit,
    ))
}

fn shaped_column(ctx: &mut Ctx<'_>, recv: &Expr, column: &str) -> Option<String> {
    let model = if matches!(recv, Expr::Var(v) if v == "this") {
        ctx.model.name.clone()
    } else {
        match probe(ctx, recv)? {
            Ty::Model(m) => m,
            _ => return None,
        }
    };
    json::shaped(&model, column)
}

fn shaped_read(ctx: &mut Ctx<'_>, recv: &Expr, column: &str) -> Option<Result<V, Gap>> {
    let shape = shaped_column(ctx, recv, column)?;
    let raw = Expr::Prop(Box::new(recv.clone()), column.to_owned(), false);
    Some((|| {
        let marker = json::bypass(true);
        let v = ctx.expr(&raw, None);
        json::bypass(marker);
        let v = v?;
        ctx.fallible = true;
        let source = if v.place { format!("{}.clone()", v.code) } else { v.wrapped() };
        let code = match &v.ty {
            Ty::Opt(_) => format!("{source}.map(serde_json::from_value::<Vec<{shape}>>).transpose()?.unwrap_or_default()"),
            _ => format!("serde_json::from_value::<Vec<{shape}>>({source})?"),
        };
        ctx.uses.insert(ctx.schema.path(&shape));
        Ok(V::new(code, Ty::Models(shape.clone())))
    })())
}

fn nullsafe(ctx: &mut Ctx<'_>, recv: &Expr, name: &str, args: &[Arg], want: Option<&Ty>) -> Result<V, Gap> {
    let Expr::Call(_, inner) = recv else { unreachable!() };
    let owner = &inner[0].value;
    let Some(Ty::Opt(found)) = probe(ctx, owner) else {
        return ctx.expr(&Expr::Method(Box::new(owner.clone()), name.to_owned(), args.to_vec()), want);
    };
    let o = ctx.expr(owner, None)?;
    let source = if o.place && !o.ty.is_copy() { format!("{}.as_ref()", o.code) } else { o.wrapped() };
    let local = "__nullsafe_found".to_owned();
    ctx.push_scope();
    let bound = if found.is_copy() { V::new("found", (*found).clone()) } else { V::place("found", (*found).clone()) };
    ctx.bind(&local, bound);
    let call = ctx.expr(&Expr::Method(Box::new(Expr::Var(local)), name.to_owned(), args.to_vec()), None);
    ctx.pop_scope();
    let call = match call {
        Ok(call) if !matches!(call.ty, Ty::Query(_)) => call,
        _ => return ctx.expr(&Expr::Method(Box::new(owner.clone()), name.to_owned(), args.to_vec()), want),
    };
    let binding = if call.code.contains("found") { "found" } else { "_" };
    let (some, ty) = match &call.ty {
        Ty::Opt(_) => (call.owned(), call.ty.clone()),
        other => (format!("Some({})", call.owned()), Ty::Opt(Box::new(other.owned()))),
    };
    Ok(V::new(format!("match {source} {{\n    Some({binding}) => {some},\n    None => None,\n}}"), ty))
}

fn update_or_create(ctx: &mut Ctx<'_>, recv: &Expr, keys: &[(Option<Expr>, Expr)], values: &[(Option<Expr>, Expr)]) -> Option<Result<V, Gap>> {
    let Ty::Query(model) = probe(ctx, recv)? else { return None };
    let info = ctx.schema.model(&model).filter(|i| i.is_model)?.clone();
    Some((|| {
        let q = ctx.expr(recv, None)?;
        let mut lines = Vec::new();
        let mut lookup = String::new();
        let mut optional = Vec::new();
        let mut fields = Vec::new();
        for (i, (key, value)) in keys.iter().chain(values).enumerate() {
            let Some(Expr::Str(column)) = key else { return Err(Gap::Unsupported("updateOrCreate() with a computed column".into())) };
            let (rust, ty) = info.field(column).ok_or_else(|| Gap::Unbound(format!("{model}::${column}")))?;
            let is_key = i < keys.len();
            let v = ctx.expr(value, Some(&ty))?;
            let local = format!("given_{rust}");
            if is_key && v.ty.is_opt() && !ty.is_opt() && *column == info.key {
                lines.push(format!("let {local} = {};", v.owned()));
                optional.push(format!("{model}::{rust}.eq({local})"));
                continue;
            }
            let v = match &v.ty {
                Ty::Opt(inner) if !ty.is_opt() && inner.owned() == ty.owned() => V::new(
                    format!("{}.ok_or_else(|| laravel::Error::msg(\"NOT NULL constraint failed: {}.{column}\"))?", v.wrapped(), crate::naming::snake(&model)),
                    (**inner).clone(),
                ),
                _ => v,
            };
            let v = ctx.coerce(v, &ty)?;
            lines.push(format!("let {local} = {};", v.owned()));
            if is_key {
                lookup.push_str(&format!(".filter({model}::{rust}.eq({local}.clone()))"));
            }
            fields.push(format!("{rust}: {local}"));
        }
        ctx.is_async = true;
        ctx.fallible = true;
        ctx.uses.insert(ctx.schema.path(&model));
        let found = match optional.as_slice() {
            [] => format!("{}{lookup}.first().await?", q.code),
            [test] => {
                let name = test.split(".eq(").nth(1).unwrap_or_default().trim_end_matches(')');
                let filter = test.replace(&format!(".eq({name})"), ".eq(key)");
                format!("match {name} {{\n    Some(key) => {}{lookup}.filter({filter}).first().await?,\n    None => None,\n}}", q.code)
            }
            _ => return Err(Gap::Unsupported("updateOrCreate() with several optional keys".into())),
        };
        ctx.notes.insert(format!("{}: updateOrCreate() through a relation looks the row up by its keys and lets the database assign a key it does not find", ctx.model.name));
        let set = fields.join(", ");
        let set_cloned: Vec<String> = fields.iter().map(|f| format!("{f}.clone()")).collect();
        lines.push(format!(
            "match {found} {{\n    Some(mut existing) => {{\n        laravel::model::update!(existing {{ {} }}).await?;\n        existing\n    }}\n    None => laravel::model::create!({} {{ {set} }}).await?,\n}}",
            set_cloned.join(", "),
            q.code
        ));
        Ok(V::new(format!("{{\n{}\n}}", lines.iter().map(|l| super::lower::indent(l, 1)).collect::<Vec<_>>().join("\n")), Ty::Model(model.clone())))
    })())
}

fn required_read(ctx: &mut Ctx<'_>, recv: &Expr, name: &str, want: Option<&Ty>) -> Option<Result<V, Gap>> {
    let Ty::Opt(inner) = probe(ctx, recv)? else { return None };
    let Ty::Model(model) = *inner else { return None };
    let (field, ty) = ctx.schema.model(&model)?.field(name)?;
    if ty.is_opt() {
        return None;
    }
    Some((|| {
        let owner = ctx.expr(recv, None)?;
        let source = if owner.place { format!("{}.as_ref()", owner.code) } else { owner.wrapped() };
        ctx.fallible = true;
        let message = crate::naming::rust_string(&format!("Attempt to read property \"{name}\" on null"));
        let read = format!("{source}.ok_or_else(|| laravel::Error::msg({message}))?.{field}");
        let v = if ty.is_copy() { V::new(read, ty.clone()) } else { V::new(format!("{read}.clone()"), ty.clone()) };
        match want {
            Some(w) => ctx.coerce(v, w),
            None => Ok(v),
        }
    })())
}

fn object_prop(ctx: &mut Ctx<'_>, owner: &Expr, name: &str) -> Option<Result<V, Gap>> {
    let ty = probe(ctx, owner)?;
    let Ty::Model(model) = ty.base().clone() else { return None };
    let (field, field_ty) = ctx.schema.model(&model)?.field(name)?;
    Some((|| {
        let v = ctx.expr(owner, None)?;
        if !v.ty.is_opt() {
            return Ok(V::place(format!("{}.{field}", v.wrapped()), field_ty));
        }
        ctx.fallible = true;
        let source = if v.place { format!("{}.as_ref()", v.code) } else { v.wrapped() };
        let message = crate::naming::rust_string(&format!("Undefined property: stdClass::${name}"));
        Ok(V::new(format!("{source}.ok_or_else(|| laravel::Error::msg({message}))?.{field}.clone()"), field_ty))
    })())
}

fn delete(ctx: &mut Ctx<'_>, recv: &Expr) -> Option<Result<V, Gap>> {
    if !matches!(recv, Expr::Var(v) if v != "this") || !matches!(probe(ctx, recv)?, Ty::Model(_)) {
        return None;
    }
    Some(ctx.expr(recv, None).map(|v| {
        ctx.is_async = true;
        ctx.fallible = true;
        V::new(format!("{}.delete().await?", v.owned()), Ty::Unit)
    }))
}

fn insert(ctx: &mut Ctx<'_>, args: &[Arg]) -> Option<Result<V, Gap>> {
    let [owner, fields] = args else { return None };
    let ty = probe(ctx, &owner.value)?;
    let Ty::Model(model) = ty.base().clone() else { return None };
    ctx.notes.insert(format!("{}: saving a new {model} inserts it, as Eloquent's save() does for a model that does not exist", ctx.model.name));
    let class = ctx.schema.by_fqcn.iter().find(|(_, short)| **short == model).map(|(fqcn, _)| format!("\\{fqcn}"))?;
    let create = Expr::Method(Box::new(Expr::Static(class, "query".into(), Vec::new())), "create".into(), vec![fields.clone()]);
    Some(ctx.expr(&create, None))
}

pub fn support() -> String {
    format!("{}\n{}\n{}", memo::SUPPORT, bind::SUPPORT, LENIENT)
}

const LENIENT: &str = "#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Scalar {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
}

pub fn lenient<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: std::str::FromStr,
{
    let text = match <Option<Scalar> as serde::Deserialize>::deserialize(deserializer)? {
        None => return Ok(None),
        Some(Scalar::Bool(b)) => if b { \"1\".to_owned() } else { String::new() },
        Some(Scalar::Int(i)) => i.to_string(),
        Some(Scalar::Float(f)) => f.to_string(),
        Some(Scalar::Text(t)) => t,
    };
    Ok(text.parse().ok())
}
";
