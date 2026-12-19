pub mod memo;
pub mod sentinel;

use super::ast::Expr;
use super::lower::{Ctx, Gap, V};
use super::ty::Ty;

pub fn intercept(_ctx: &mut Ctx<'_>, e: &Expr, want: Option<&Ty>) -> Option<Result<V, Gap>> {
    let _ = want;
    match e {
        _ => None,
    }
}
