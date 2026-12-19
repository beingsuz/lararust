mod passes;
mod specialize;

pub use passes::{OBJECT_PROP, OPTIONAL, rewrite};
pub use specialize::specialize;

use std::collections::BTreeSet;

use super::ast::{Arg, Class, Expr, Stmt};
use super::events::map_stmts;
use super::schema::{ModelInfo, Schema};
use super::lower::{Ctx, Gap, V};
use super::ty::Ty;
use crate::naming::rust_string;

pub fn intercept(ctx: &mut Ctx<'_>, e: &Expr, want: Option<&Ty>) -> Option<Result<V, Gap>> {
    let _ = want;
    match e {
        Expr::Call(f, args) if f == "session" && matches!(args.first().map(|a| &a.value), Some(Expr::Str(_))) && args.len() <= 2 => Some(session(ctx, args)),
        Expr::Call(f, args) if f == "session" && ctx.hook.is_none() && matches!(args.as_slice(), [Arg { value: Expr::Array(_), .. }]) => Some(session_put(ctx, args)),
        Expr::Call(f, args) if f == OPTIONAL && args.len() == 1 => Some(match &args[0].value {
            Expr::Prop(recv, name, _) => optional_relation(ctx, recv, name).unwrap_or_else(|| ctx.expr(&args[0].value, want)),
            other => ctx.expr(other, want),
        }),
        Expr::Prop(recv, name, _) if matches!(want, Some(Ty::Opt(inner)) if matches!(&**inner, Ty::Model(_))) => optional_relation(ctx, recv, name),
        Expr::New(class, args) if resolves_to(ctx, class, PRICE_CLASS) => price_row(ctx, class, args),
        Expr::Binary(op, l, r) if op == "??" && plain_prop(ctx, l).is_some() => {
            let default = plain_prop(ctx, l)?;
            Some(ctx.expr(default.as_ref().unwrap_or(r), want))
        }
        Expr::Binary(op, l, r) if matches!(op.as_str(), "<" | ">") && object_order(ctx, op, l, r, true).is_some() => object_order(ctx, op, l, r, false),
        Expr::Binary(op, l, r) if matches!(op.as_str(), "<" | "<=" | ">" | ">=") => null_order(ctx, op, l, r),
        Expr::Method(recv, name, args) if name == "where" && matches!(args.as_slice(), [Arg { value: Expr::Str(_), .. }, Arg { value: Expr::ClassConst(_, c), .. }] if c == "class") => {
            morph_where(ctx, recv, args)
        }
        Expr::Method(recv, name, args) if name == "is" && args.len() == 1 => same_model(ctx, recv, &args[0].value),
        Expr::Method(recv, name, args) if name == "copy" && args.is_empty() => Some(ctx.expr(recv, want)),
        Expr::Method(recv, name, args) if name == "diffInDays" && matches!(args.as_slice(), [_, Arg { value: Expr::Bool(false), .. }]) => {
            Some(ctx.expr(&Expr::Method(recv.clone(), name.clone(), args[..1].to_vec()), want))
        }
        Expr::Method(recv, name, args) if !matches!(&**recv, Expr::Var(v) if v == "this") && !matches!(&**recv, Expr::Call(f, _) if f == super::ast::NULLSAFE) => {
            on_optional(ctx, recv, name, args, want)
        }
        _ => None,
    }
}

const PRICE_CLASS: &str = "PriceClass";

fn optional_relation(ctx: &mut Ctx<'_>, recv: &Expr, name: &str) -> Option<Result<V, Gap>> {
    let this = matches!(recv, Expr::Var(v) if v == "this");
    let model = if this {
        (ctx.model.is_model && !ctx.is_static && !ctx.constructing).then(|| ctx.model.name.clone())?
    } else {
        match probe(ctx, recv)? {
            Ty::Model(m) => m,
            _ => return None,
        }
    };
    let rel = ctx.schema.model(&model)?.relation(name).filter(|r| r.kind == "BelongsTo" && !r.nullable)?.clone();
    Some((|| {
        let owner = if this { "self".to_owned() } else { wrap(&ctx.expr(recv, None)?) };
        ctx.is_async = true;
        ctx.fallible = true;
        let field = &rel.field;
        Ok(value(
            format!("match {owner}.{field}.try_loaded() {{\n    Some(found) => Some(found.clone()),\n    None => {owner}.{field}().first().await?,\n}}"),
            Ty::Opt(Box::new(Ty::Model(rel.related.clone()))),
        ))
    })())
}

pub fn model_defaults(info: &mut ModelInfo, class: &Class) {
    for (name, _, default) in &class.props {
        if let Some(value @ (Expr::Bool(_) | Expr::Int(_) | Expr::Float(_) | Expr::Str(_))) = default
            && info.field(name).is_none()
        {
            info.defaults.insert(name.clone(), value.clone());
        }
    }
}

fn plain_prop(ctx: &Ctx<'_>, e: &Expr) -> Option<Option<Expr>> {
    let Expr::Prop(recv, name, _) = e else { return None };
    if !matches!(&**recv, Expr::Var(v) if v == "this") || !ctx.model.is_model || ctx.model.field(name).is_some() || ctx.model.relation(name).is_some() {
        return None;
    }
    if ctx.schema.models.get(&ctx.model.name).is_some_and(|m| m.declared.contains(name) || m.declared.contains(&format!("attr:{name}"))) {
        return None;
    }
    Some(ctx.model.defaults.get(name).cloned())
}

fn object_order(ctx: &mut Ctx<'_>, op: &str, l: &Expr, r: &Expr, check: bool) -> Option<Result<V, Gap>> {
    let (scalar, object) = if op == "<" { (l, r) } else { (r, l) };
    let probing = ctx.probing;
    ctx.probing = true;
    let object_ty = ctx.expr(object, None).map(|v| v.ty);
    let scalar_ty = ctx.expr(scalar, None).map(|v| v.ty);
    ctx.probing = probing;
    let (Ok(object_ty), Ok(scalar_ty)) = (object_ty, scalar_ty) else { return None };
    if !matches!(object_ty.base(), Ty::Model(_)) || matches!(scalar_ty.base(), Ty::Model(_)) {
        return None;
    }
    if check {
        return Some(Ok(value("", Ty::Bool)));
    }
    Some(match object_ty {
        Ty::Opt(_) => ctx.expr(object, None).map(|v| value(format!("{}.is_some()", wrap(&v)), Ty::Bool)),
        _ => Ok(value("true", Ty::Bool)),
    })
}

fn resolves_to(ctx: &Ctx<'_>, class: &str, key: &str) -> bool {
    let class = class.trim_start_matches('\\');
    ctx.model.aliases.get(class).or_else(|| ctx.schema.by_fqcn.get(class)).is_some_and(|k| k == key)
}

fn price_row(ctx: &mut Ctx<'_>, class: &str, args: &[Arg]) -> Option<Result<V, Gap>> {
    let first = args.first().filter(|a| a.name.is_none())?;
    let (items, object) = match &first.value {
        Expr::Array(items) => (items, false),
        Expr::Cast(kind, inner) if kind == "object" => match &**inner {
            Expr::Array(items) => (items, true),
            _ => return None,
        },
        _ => return None,
    };
    let row = items.iter().find_map(|(k, v)| matches!(k, Some(Expr::Str(k)) if k == "price").then_some(v))?;
    let probing = ctx.probing;
    ctx.probing = true;
    let ty = ctx.expr(row, None).map(|v| v.ty);
    ctx.probing = probing;
    if !matches!(ty.ok()?.base(), Ty::Model(m) if m == "Price") {
        return None;
    }
    let read = |field: &str| Expr::Prop(Box::new(row.clone()), field.to_owned(), true);
    let given_fee = items.iter().find_map(|(k, v)| matches!(k, Some(Expr::Str(k)) if k == "setup_fee").then_some(v.clone()));
    let same = |e: &Expr| matches!(e, Expr::Prop(r, f, _) if f == "setup_fee" && format!("{r:?}") == format!("{row:?}"));
    let fee = match given_fee {
        Some(given) if !same(&given) => Expr::Binary("??".into(), Box::new(read("setup_fee")), Box::new(given)),
        _ => read("setup_fee"),
    };
    let mut rewritten: Vec<(Option<Expr>, Expr)> = items
        .iter()
        .filter(|(k, _)| !matches!(k, Some(Expr::Str(k)) if k == "setup_fee"))
        .map(|(k, v)| match k {
            Some(Expr::Str(name)) if name == "price" => (k.clone(), read("price")),
            _ => (k.clone(), v.clone()),
        })
        .collect();
    rewritten.push((Some(Expr::Str("setup_fee".into())), fee));
    let array = Expr::Array(rewritten);
    let mut args = args.to_vec();
    args[0].value = if object { Expr::Cast("object".into(), Box::new(array)) } else { array };
    Some(ctx.expr(&Expr::New(class.to_owned(), args), None))
}

fn on_optional(ctx: &mut Ctx<'_>, recv: &Expr, name: &str, args: &[Arg], want: Option<&Ty>) -> Option<Result<V, Gap>> {
    let probing = ctx.probing;
    ctx.probing = true;
    let owner = ctx.expr(recv, None);
    ctx.probing = probing;
    let owner = owner.ok()?;
    let Ty::Opt(inner) = &owner.ty else { return None };
    let unwrapped_ty = match &**inner {
        Ty::Model(model) if ctx.schema.model(model).is_some_and(|m| m.declared.contains(name)) => (**inner).clone(),
        Ty::Timestamp | Ty::Zoned | Ty::Date if name != "copy" => (**inner).clone(),
        _ => return None,
    };
    let owner = ctx.expr(recv, None).ok()?;
    ctx.fallible = true;
    let unwrapped = format!(
        "{}.as_ref().ok_or_else(|| laravel::Error::msg(\"Call to a member function {name}() on null\"))?",
        wrap(&owner)
    );
    let local = format!("__unwrapped_{name}");
    ctx.push_scope();
    ctx.bind(&local, V { code: format!("({unwrapped})"), ty: unwrapped_ty, atom: true, place: false });
    let receiver = format!("{recv:?}");
    let args: Vec<Arg> = args
        .iter()
        .map(|a| {
            let stmt = super::ast::Stmt::Expr(a.value.clone());
            let mapped = super::extensions::map_stmts(std::slice::from_ref(&stmt), &mut |e| (format!("{e:?}") == receiver).then(|| Expr::Var(local.clone())));
            match mapped.into_iter().next() {
                Some(super::ast::Stmt::Expr(value)) => Arg { name: a.name.clone(), value },
                _ => a.clone(),
            }
        })
        .collect();
    let result = ctx.expr(&Expr::Method(Box::new(Expr::Var(local)), name.to_owned(), args), want);
    ctx.pop_scope();
    Some(result)
}

fn probe(ctx: &mut Ctx<'_>, e: &Expr) -> Option<Ty> {
    let probing = ctx.probing;
    ctx.probing = true;
    let saved = (ctx.uses.clone(), ctx.is_async, ctx.fallible);
    let ty = ctx.expr(e, None).ok().map(|v| v.ty);
    (ctx.uses, ctx.is_async, ctx.fallible) = saved;
    ctx.probing = probing;
    ty
}

fn null_order(ctx: &mut Ctx<'_>, op: &str, l: &Expr, r: &Expr) -> Option<Result<V, Gap>> {
    let numeric = |t: &Ty| matches!(t, Ty::Int(_) | Ty::Float | Ty::Decimal);
    let (lt, rt) = (probe(ctx, l)?, probe(ctx, r)?);
    let (optional_right, optional, other) = match (&lt, &rt) {
        (a, Ty::Opt(b)) if numeric(a) && numeric(b) => (true, r, l),
        (Ty::Opt(a), b) if numeric(a) && numeric(b) => (false, l, r),
        _ => return None,
    };
    Some((|| {
        let opt = ctx.expr(optional, None)?;
        let inner = match &opt.ty {
            Ty::Opt(inner) => (**inner).clone(),
            _ => unreachable!(),
        };
        let found = "__found".to_owned();
        ctx.push_scope();
        ctx.bind(&found, V { code: "found".into(), ty: inner.clone(), atom: true, place: !inner.is_copy() });
        let (a, b) = if optional_right { (other.clone(), Expr::Var(found.clone())) } else { (Expr::Var(found.clone()), other.clone()) };
        let some = ctx.expr(&Expr::Binary(op.to_owned(), Box::new(a), Box::new(b)), Some(&Ty::Bool));
        ctx.pop_scope();
        let some = some?;
        let mut truthy = || -> Result<String, Gap> {
            let v = ctx.expr(other, None)?;
            ctx.truthy(&v)
        };
        let none = match (optional_right, op) {
            (true, "<") | (false, ">") => "false".to_owned(),
            (true, ">=") | (false, "<=") => "true".to_owned(),
            (true, "<=") | (false, ">=") => format!("!({})", truthy()?),
            _ => truthy()?,
        };
        let source = if opt.place && !opt.ty.is_copy() { format!("{}.as_ref()", opt.code) } else { wrap(&opt) };
        Ok(value(format!("match {source} {{ Some(found) => {}, None => {none} }}", some.code), Ty::Bool))
    })())
}

fn morph_where(ctx: &mut Ctx<'_>, recv: &Expr, args: &[Arg]) -> Option<Result<V, Gap>> {
    let [Arg { value: Expr::Str(column), .. }, Arg { value: Expr::ClassConst(class, _), .. }] = args else { return None };
    let Ty::Query(model) = probe(ctx, recv)? else { return None };
    let info = ctx.schema.model(&model)?;
    let (field, _) = info.field(column)?;
    let morph = column.strip_suffix("_type").and_then(|rel| info.relation(rel)).is_some_and(|r| r.kind == "MorphTo");
    if !morph {
        return None;
    }
    let class = class.trim_start_matches('\\');
    let target = ctx.model.aliases.get(class).or_else(|| ctx.schema.by_fqcn.get(class)).cloned().or_else(|| ctx.schema.model(class).map(|m| m.name.clone()))?;
    ctx.schema.model(&target).filter(|m| m.is_model)?;
    Some((|| {
        let q = ctx.expr(recv, None)?;
        ctx.uses.insert(ctx.schema.path(&target));
        ctx.uses.insert(ctx.schema.path(&model));
        Ok(V { code: format!("{}.filter({model}::{field}.eq(laravel::model::MorphType::of::<{target}>()))", wrap(&q)), ty: Ty::Query(model.clone()), atom: true, place: false })
    })())
}

fn same_model(ctx: &mut Ctx<'_>, recv: &Expr, other: &Expr) -> Option<Result<V, Gap>> {
    let (a, b) = (probe(ctx, recv)?, probe(ctx, other)?);
    let (Ty::Model(m), Ty::Model(n)) = (a.base(), b.base()) else { return None };
    if m != n {
        return Some(Ok(value("false", Ty::Bool)));
    }
    let info = ctx.schema.model(m)?;
    let (key, _) = info.field(&info.key)?;
    Some((|| {
        let a = ctx.expr(recv, None)?;
        let b = ctx.expr(other, None)?;
        let read = |v: &V| match &v.ty {
            Ty::Opt(_) => format!("{}.as_ref().map(|m| &m.{key})", wrap(v)),
            _ => format!("Some(&{}.{key})", wrap(v)),
        };
        let (ra, rb) = (read(&a), read(&b));
        Ok(value(format!("{ra}.is_some_and(|k| {rb} == Some(k))"), Ty::Bool))
    })())
}

fn value(code: impl Into<String>, ty: Ty) -> V {
    V { code: code.into(), ty, atom: false, place: false }
}

fn session_put(ctx: &mut Ctx<'_>, args: &[Arg]) -> Result<V, Gap> {
    let [Arg { value: Expr::Array(items), .. }] = args else { return Err(Gap::Unsupported("session() arity".into())) };
    ctx.ambient_session = true;
    ctx.fallible = true;
    let mut puts = Vec::new();
    for (k, v) in items {
        let Some(Expr::Str(k)) = k else { return Err(Gap::Untyped("session() with a computed key".into())) };
        let v = ctx.expr(v, None)?;
        let value = if v.place && !v.ty.is_copy() { format!("&{}", v.code) } else { v.code.clone() };
        puts.push(format!("store.put({}, {value});", rust_string(k)));
    }
    Ok(V { code: format!("{{\n    let store = session.ok_or_else(|| laravel::Error::msg(\"Session store not set on request.\"))?;\n    {}\n}}", puts.join("\n    ")), ty: Ty::Unit, atom: true, place: false })
}

fn session(ctx: &mut Ctx<'_>, args: &[Arg]) -> Result<V, Gap> {
    let Expr::Str(key) = &args[0].value else { return Err(Gap::Untyped("session() with a computed key".into())) };
    ctx.ambient_session = true;
    let read = format!("session.and_then(|s| s.get::<String>({}))", rust_string(key));
    let Some(default) = args.get(1) else { return Ok(value(read, Ty::Opt(Box::new(Ty::Str)))) };
    let default = ctx.expr(&default.value, None)?;
    Ok(match default.ty.clone() {
        Ty::Opt(inner) if matches!(*inner, Ty::Str | Ty::StrRef) => {
            let fallback = if *inner == Ty::Str { wrap(&default) } else { format!("{}.map(str::to_owned)", wrap(&default)) };
            value(format!("match {read} {{ Some(v) => v, None => {fallback}.unwrap_or_default() }}"), Ty::Str)
        }
        Ty::Str | Ty::StrRef if default.code.contains(".await") => {
            let fallback = if default.ty == Ty::Str { default.code.clone() } else { format!("{}.to_owned()", wrap(&default)) };
            value(format!("match {read} {{ Some(v) => v, None => {fallback} }}"), Ty::Str)
        }
        Ty::Str | Ty::StrRef => value(format!("{read}.unwrap_or_else(|| {}.to_owned())", wrap(&default)), Ty::Str),
        other => return Err(Gap::Untyped(format!("session() default of {other}"))),
    })
}

fn wrap(v: &V) -> String {
    if v.atom { v.code.clone() } else { format!("({})", v.code) }
}

pub fn nullable_param(schema: &Schema, body: &[Stmt], name: &str) -> Option<Ty> {
    let column_ty = |column: &str| {
        let mut found = schema.models.values().filter(|m| m.is_model).filter_map(|m| m.field(column)).map(|(_, t)| t.base().clone());
        let first = found.next()?;
        found.all(|t| t == first).then_some(first)
    };
    let compared = || {
        let mut columns = BTreeSet::new();
        map_stmts(body, &mut |e| {
            if let Expr::Method(_, m, args) = e
                && m == "where"
                && let [Arg { value: Expr::Str(column), .. }, Arg { value: Expr::Var(v), .. }] = args.as_slice()
                && v == name
            {
                columns.insert(column.clone());
            }
            None
        });
        let mut types = columns.iter().filter_map(|c| column_ty(c));
        let first = types.next()?;
        types.all(|t| t == first).then_some(first)
    };
    let base = column_ty(name).or_else(compared)?;
    Some(Ty::Opt(Box::new(if base == Ty::Str { Ty::StrRef } else { base })))
}

pub fn operand_param(info: &ModelInfo, body: &[Stmt], name: &str) -> Option<Ty> {
    let mut found = Vec::new();
    map_stmts(body, &mut |e| {
        if let Expr::Binary(op, l, r) = e
            && matches!(op.as_str(), "*" | "/" | "+" | "-" | "<" | ">" | "<=" | ">=")
        {
            for (a, b) in [(l, r), (r, l)] {
                if matches!(&**a, Expr::Var(v) if v == name)
                    && let Expr::Prop(owner, field, _) = &**b
                    && matches!(&**owner, Expr::Var(v) if v == "this")
                    && let Some((_, ty)) = info.field(field)
                {
                    found.push(ty.base().clone());
                }
            }
        }
        None
    });
    let first = found.first()?.clone();
    (matches!(first, Ty::Int(_) | Ty::Float | Ty::Decimal) && found.iter().all(|t| *t == first)).then_some(first)
}
