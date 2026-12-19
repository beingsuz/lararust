mod passes;

pub use passes::rewrite;

use super::ast::{Arg, Expr};
use super::lower::{Ctx, Gap, V};
use super::ty::Ty;
use crate::naming::rust_string;

pub fn intercept(ctx: &mut Ctx<'_>, e: &Expr, _want: Option<&Ty>) -> Option<Result<V, Gap>> {
    match e {
        Expr::Call(f, args) if f == "session" && !args.is_empty() && args.len() <= 2 => Some(session(ctx, args)),
        _ => None,
    }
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
        Ty::Str | Ty::StrRef => value(format!("{read}.unwrap_or_else(|| {}.to_owned())", wrap(&default)), Ty::Str),
        other => return Err(Gap::Untyped(format!("session() default of {other}"))),
    })
}

fn value(code: impl Into<String>, ty: Ty) -> V {
    V { code: code.into(), ty, atom: false, place: false }
}

fn wrap(v: &V) -> String {
    if v.atom { v.code.clone() } else { format!("({})", v.code) }
}
