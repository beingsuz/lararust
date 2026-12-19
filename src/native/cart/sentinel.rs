use super::super::ast::Expr;
use super::super::lower::{Ctx, Gap, V};
use super::super::ty::Ty;

pub fn declared(declared: &str, ty: Ty) -> Ty {
    let parts: Vec<&str> = declared.split('|').map(str::trim).collect();
    match ty {
        Ty::Opt(inner) if matches!(&*inner, Ty::Model(_)) && parts.contains(&"int") && parts.contains(&"null") => Ty::Opt(Box::new(Ty::Opt(inner))),
        other => other,
    }
}

pub fn coalesce_assign(ctx: &mut Ctx<'_>, target: &Expr, rhs: &Expr) -> Option<Result<V, Gap>> {
    let Expr::Var(name) = target else { return None };
    let probing = ctx.probing;
    ctx.probing = true;
    let current = ctx.expr(target, None);
    ctx.probing = probing;
    let current = current.ok()?;
    let Ty::Opt(flat) = &current.ty else { return None };
    if !matches!(&**flat, Ty::Opt(_)) {
        return None;
    }
    let flat = (**flat).clone();
    Some((|| {
        let v = ctx.expr(rhs, Some(&flat))?;
        let v = ctx.coerce(v, &flat)?;
        let code = format!("let {0} = match {0} {{\n    Some(given) => given,\n    None => {1},\n}}", current.code, v.code);
        ctx.bind(name, V::place(current.code.clone(), flat));
        Ok(V::new(code, Ty::Unit))
    })())
}
