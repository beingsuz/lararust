use std::collections::BTreeMap;
use std::path::Path;

use super::super::ast::{self, Arg, Expr, Stmt};
use super::super::lower::{Ctx, V};
use super::super::schema::{ModelInfo, Schema};
use super::super::ty::Ty;

pub fn load(php_app: &Path, schema: &Schema, signatures: &BTreeMap<String, super::super::lower::Signature>) -> (BTreeMap<String, String>, Vec<String>) {
    let mut out = BTreeMap::new();
    let mut notes = Vec::new();
    let Ok(entries) = std::fs::read_dir(php_app.join("app/Policies")) else { return (out, notes) };
    for entry in entries.flatten() {
        let Ok(source) = std::fs::read_to_string(entry.path()) else { continue };
        let Some(class) = ast::parse_class(&source) else { continue };
        let Some(model) = class.name.strip_suffix("Policy").filter(|m| schema.model(m).is_some_and(|i| i.is_model)) else { continue };
        for method in &class.methods {
            let ([user, target], [Stmt::Return(Some(cond))]) = (method.params.as_slice(), method.body.as_slice()) else { continue };
            let cond = client_area(cond);
            let info = ModelInfo { name: class.name.clone(), ..Default::default() };
            let binds = vec![(user.name.clone(), V::place("policy_user", Ty::Model("User".into()))), (target.name.clone(), V::place("policy_target", Ty::Model(model.to_owned())))];
            let body = [Stmt::Return(Some(cond.clone()))];
            let mut ctx = Ctx::new(schema, &info, signatures, true, Vec::new(), None, &body);
            match ctx.scoped(binds, |ctx| ctx.expr(&cond, Some(&Ty::Bool))) {
                Ok(v) if !ctx.is_async && v.ty == Ty::Bool => {
                    out.insert(format!("{model}::{}", method.name), v.code);
                }
                Ok(v) => notes.push(format!("{}::{}() is not a plain condition ({})", class.name, method.name, v.ty)),
                Err(gap) => notes.push(format!("{}::{}(): {}", class.name, method.name, gap.detail())),
            }
        }
    }
    (out, notes)
}

fn client_area(cond: &Expr) -> Expr {
    match cond {
        Expr::Method(this, name, args) if name == "adminPermission" && matches!(&**this, Expr::Var(v) if v == "this") => match args.as_slice() {
            [_, _, Arg { value, .. }] => value.clone(),
            _ => Expr::Bool(false),
        },
        other => other.clone(),
    }
}
