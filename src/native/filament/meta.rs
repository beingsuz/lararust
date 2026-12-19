use std::collections::BTreeMap;

use super::super::ast::{Arg, Class, Expr, Stmt};
use super::super::lower::{Ctx, Gap, ParamInfo, Signature, V, indent};
use super::super::schema::Schema;
use super::super::ty::Ty;
use super::hook::{Filament, Gate};

#[derive(Debug, Clone, Default)]
pub struct Meta {
    pub badge: Option<Expr>,
    pub badge_color: Option<String>,
    pub register: Option<Vec<Stmt>>,
    pub access: Option<Vec<Stmt>>,
    pub create: Option<Vec<Stmt>>,
    pub edit: Option<(String, Vec<Stmt>)>,
    pub query: Vec<(String, Vec<Arg>)>,
    pub global_search: Vec<String>,
}

fn single_return<'a>(class: &Class, name: &str, body: &'a [Stmt]) -> Result<&'a Expr, Gap> {
    match body {
        [Stmt::Return(Some(e))] => Ok(e),
        _ => Err(Gap::Unsupported(format!("{}::{name}() is not a single return", class.name))),
    }
}

fn with_model(expr: &Expr, model: &str) -> Expr {
    match expr {
        Expr::Static(class, method, args) if class.contains("getModel()") => Expr::Static(model.to_owned(), method.clone(), args.clone()),
        Expr::Method(recv, name, args) => Expr::Method(Box::new(with_model(recv, model)), name.clone(), args.clone()),
        other => other.clone(),
    }
}

pub fn navigation(class: &Class, model: &str) -> Result<Meta, Gap> {
    let mut meta = Meta::default();
    for method in &class.methods {
        if matches!(method.name.as_str(), "getNavigationBadge" | "getNavigationBadgeColor" | "shouldRegisterNavigation" | "canAccess") {
            let single = Class { methods: vec![method.clone()], ..class.clone() };
            let part = collect(&single, model, &mut Vec::new())?;
            meta.badge = meta.badge.or(part.badge);
            meta.badge_color = meta.badge_color.or(part.badge_color);
            meta.register = meta.register.or(part.register);
            meta.access = meta.access.or(part.access);
        }
    }
    Ok(meta)
}

pub fn collect(class: &Class, model: &str, notes: &mut Vec<String>) -> Result<Meta, Gap> {
    let mut meta = Meta::default();
    for method in &class.methods {
        let body = method.body.as_slice();
        match method.name.as_str() {
            "form" | "table" | "getPages" | "getRelations" => {}
            "getNavigationBadge" => match single_return(class, &method.name, body)? {
                Expr::Ternary(count, None, otherwise) if matches!(**otherwise, Expr::Null) => meta.badge = Some(with_model(count, model)),
                _ => return Err(Gap::Unsupported(format!("{}::getNavigationBadge() other than a count or null", class.name))),
            },
            "getNavigationBadgeColor" => match single_return(class, &method.name, body)? {
                Expr::Str(color) => meta.badge_color = Some(color.clone()),
                _ => return Err(Gap::Untyped(format!("{}::getNavigationBadgeColor()", class.name))),
            },
            "shouldRegisterNavigation" => meta.register = Some(method.body.clone()),
            "canAccess" => meta.access = Some(method.body.clone()),
            "canCreate" => meta.create = Some(method.body.clone()),
            "canEdit" => {
                let [param] = method.params.as_slice() else { return Err(Gap::Unsupported(format!("{}::canEdit() arity", class.name))) };
                meta.edit = Some((param.name.clone(), method.body.clone()));
            }
            "getEloquentQuery" => {
                let mut at = single_return(class, &method.name, body)?;
                let mut calls = Vec::new();
                while let Expr::Method(recv, name, args) = at {
                    calls.push((name.clone(), args.clone()));
                    at = recv;
                }
                if !matches!(at, Expr::Static(parent, name, none) if parent == "parent" && name == "getEloquentQuery" && none.is_empty()) {
                    return Err(Gap::Unsupported(format!("{}::getEloquentQuery() that does not refine parent::getEloquentQuery()", class.name)));
                }
                calls.reverse();
                meta.query = calls;
            }
            "getGloballySearchableAttributes" => {
                let Expr::Array(items) = single_return(class, &method.name, body)? else {
                    return Err(Gap::Untyped(format!("{}::getGloballySearchableAttributes()", class.name)));
                };
                for (_, item) in items {
                    let Expr::Str(attribute) = item else { return Err(Gap::Untyped("a computed globally searchable attribute".into())) };
                    meta.global_search.push(attribute.clone());
                }
                notes.push("global search stays PHP-owned; its searchable attributes are declared only".into());
            }
            "getGlobalSearchResultTitle" | "getGlobalSearchResultDetails" | "getGlobalSearchResultUrl" => {}
            other => return Err(Gap::Unsupported(format!("{}::{other}()", class.name))),
        }
    }
    Ok(meta)
}

pub struct Lowering<'a> {
    pub schema: &'a Schema,
    pub signatures: &'a BTreeMap<String, Signature>,
    pub policies: &'a BTreeMap<String, String>,
}

impl Lowering<'_> {
    pub fn body(&self, model: &str, body: &[Stmt], record: Option<(&str, &str)>) -> Result<String, Gap> {
        let info = self.schema.model("User").ok_or_else(|| Gap::Unbound("model User".into()))?;
        let fields = BTreeMap::new();
        let hook = Filament { fields: &fields, panel: None, gate: Some(Gate { model, policies: self.policies }) };
        let mut params = Vec::new();
        if let Some((php, related)) = record {
            params.push(ParamInfo { php: php.to_owned(), rust: "record".into(), ty: Ty::Model(related.to_owned()), refined: false });
        }
        let mut ctx = Ctx::new(self.schema, info, self.signatures, true, params, Some(Ty::Bool), body);
        ctx.hook = Some(&hook);
        ctx.is_async = true;
        ctx.fallible = true;
        let mut lines = ctx.body(body)?;
        if ctx.ambient_request || ctx.ambient_session {
            return Err(Gap::Unsupported("an authorization method that reads the request or session".into()));
        }
        for (i, (local, code)) in ctx.hoisted.iter().enumerate() {
            lines.insert(i, format!("let {local} = {code};"));
        }
        for (i, u) in ctx.uses.iter().enumerate() {
            lines.insert(i, format!("use {u};"));
        }
        let auth = if ctx.ambient { "let auth_user = Some(policy_user);\n" } else { "" };
        Ok(indent(&format!("{auth}{}", lines.join("\n")), 1))
    }

    pub fn badge(&self, count: &Expr) -> Result<String, Gap> {
        let info = self.schema.model("User").ok_or_else(|| Gap::Unbound("model User".into()))?;
        let fields = BTreeMap::new();
        let hook = Filament { fields: &fields, panel: None, gate: None };
        let body = [Stmt::Return(Some(count.clone()))];
        let mut ctx = Ctx::new(self.schema, info, self.signatures, true, Vec::new(), None, &body);
        ctx.hook = Some(&hook);
        ctx.is_async = true;
        ctx.fallible = true;
        let v: V = ctx.expr(count, None)?;
        if !matches!(v.ty, Ty::Int(_)) || ctx.ambient || ctx.ambient_request || ctx.ambient_session || !ctx.hoisted.is_empty() {
            return Err(Gap::Untyped(format!("navigation badge of type {}", v.ty)));
        }
        let uses: String = ctx.uses.iter().map(|u| format!("    use {u};\n")).collect();
        Ok(format!("{uses}    let count = {};\n    Ok((count != 0).then(|| count.to_string()))", v.code))
    }
}
