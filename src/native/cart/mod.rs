pub mod bind;
pub mod guards;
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
        Expr::Prop(recv, name, _) if name == "exists" => exists(ctx, recv),
        Expr::Call(f, args) if f == guards::INSERT => insert(ctx, args),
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
    format!("{}\n{}", memo::SUPPORT, bind::SUPPORT)
}
