use std::collections::BTreeMap;
use std::path::Path;

use super::super::ast::{self, Stmt};
use super::super::lower::{Ctx, Gap, ParamInfo, Receiver, Signature, V, indent};
use super::super::schema::{ModelInfo, Schema};
use super::super::ty::Ty;
use super::hook::Filament;

pub struct Lowered {
    pub unguarded: Vec<String>,
    pub has_permission: Result<String, Gap>,
    pub policies: BTreeMap<String, String>,
    pub notes: Vec<String>,
}

fn has_permission(php_app: &Path, schema: &Schema, signatures: &BTreeMap<String, Signature>) -> Result<String, Gap> {
    let source = std::fs::read_to_string(php_app.join("app/Models/User.php")).map_err(|_| Gap::Unbound("app/Models/User.php".into()))?;
    let class = ast::parse_class(&source).ok_or_else(|| Gap::Untyped("User model".into()))?;
    let method = class.methods.iter().find(|m| m.name == "hasPermission").ok_or_else(|| Gap::Unbound("User::hasPermission()".into()))?;
    let [param] = method.params.as_slice() else { return Err(Gap::Unsupported("User::hasPermission() arity".into())) };
    let info = schema.model("User").ok_or_else(|| Gap::Unbound("model User".into()))?;
    let fields = BTreeMap::new();
    let hook = Filament { fields: &fields, panel: None, gate: None };
    let params = vec![ParamInfo { php: param.name.clone(), rust: param.name.clone(), ty: Ty::StrRef, refined: false }];
    let mut ctx = Ctx::new(schema, info, signatures, false, params, Some(Ty::Bool), &method.body);
    ctx.hook = Some(&hook);
    ctx.is_async = true;
    ctx.fallible = true;
    let mut lines = ctx.body(&method.body)?;
    for (i, (local, code)) in ctx.hoisted.iter().enumerate() {
        lines.insert(i, format!("let {local} = {code};"));
    }
    let uses: Vec<String> = ctx.uses.iter().map(|u| format!("        use {u};\n")).collect();
    if ctx.ambient || ctx.ambient_request || ctx.ambient_session {
        return Err(Gap::Unsupported("User::hasPermission() reads ambient state".into()));
    }
    Ok(format!(
        "impl crate::models::User {{\n    pub async fn has_permission(&self, {}: &str) -> laravel::Result<bool> {{\n{}{}\n    }}\n}}\n",
        param.name,
        uses.concat(),
        indent(&lines.join("\n"), 2)
    ))
}

pub fn signature() -> Signature {
    Signature {
        name: "has_permission".into(),
        is_async: true,
        receiver: Receiver::Ref,
        params: vec![("permission".into(), Ty::StrRef)],
        php_params: vec!["permission".into()],
        defaults: vec![None],
        owned: vec![false],
        nonnull: vec![false],
        ambient: false,
        ambient_request: false,
        ambient_session: false,
        fallible: true,
        ret: Ty::Bool,
    }
}

pub fn load(php_app: &Path, schema: &Schema, signatures: &BTreeMap<String, Signature>, models: &[String]) -> Lowered {
    let mut signatures = signatures.clone();
    let has_permission = has_permission(php_app, schema, &signatures);
    if has_permission.is_ok() {
        signatures.insert("User::hasPermission".into(), signature());
    }
    let mut policies = BTreeMap::new();
    let mut notes = Vec::new();
    let mut unguarded = Vec::new();
    for model in models {
        let path = php_app.join(format!("app/Policies/{model}Policy.php"));
        let Ok(source) = std::fs::read_to_string(&path) else {
            unguarded.push(model.clone());
            continue;
        };
        let Some(class) = ast::parse_class(&source) else { continue };
        for method in &class.methods {
            let [Stmt::Return(Some(cond))] = method.body.as_slice() else {
                notes.push(format!("{}::{}() is not a single return", class.name, method.name));
                continue;
            };
            let mut binds = Vec::new();
            for (index, param) in method.params.iter().enumerate() {
                let (code, ty) = if index == 0 { ("policy_user", Ty::Model("User".into())) } else { ("policy_target", Ty::Model(model.clone())) };
                binds.push((param.name.clone(), V::place(code, ty)));
            }
            if method.params.len() > 1 && format!("{cond:?}").contains(&format!("Var(\"{}\")", method.params[1].name)) {
                notes.push(format!("{}::{}() reads the record and is not lowered", class.name, method.name));
                continue;
            }
            binds.truncate(1);
            let info = ModelInfo { name: class.name.clone(), ..Default::default() };
            let body = [Stmt::Return(Some(cond.clone()))];
            let fields = BTreeMap::new();
            let hook = Filament { fields: &fields, panel: None, gate: None };
            let mut ctx = Ctx::new(schema, &info, &signatures, true, Vec::new(), Some(Ty::Bool), &body);
            ctx.hook = Some(&hook);
            ctx.is_async = true;
            ctx.fallible = true;
            match ctx.scoped(binds, |ctx| ctx.expr(cond, Some(&Ty::Bool))) {
                Ok(v) if v.ty == Ty::Bool => {
                    policies.insert(format!("{model}::{}", method.name), v.code);
                }
                Ok(v) => notes.push(format!("{}::{}() is not a plain condition ({})", class.name, method.name, v.ty)),
                Err(gap) => notes.push(format!("{}::{}(): {}", class.name, method.name, gap.detail())),
            }
        }
    }
    Lowered { unguarded, has_permission, policies, notes }
}
