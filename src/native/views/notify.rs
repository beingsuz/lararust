use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use super::super::ast::{self, Arg, Expr, Method, Stmt};
use super::super::lower::{Ctx, Gap, ParamInfo, Signature};
use super::super::schema::{ModelInfo, Schema};
use super::super::ty::Ty;
use super::expr::Sigs;
use crate::naming::{rust_string, snake};

pub struct Context {
    pub key: String,
    pub name: String,
    pub params: Vec<String>,
    pub needs_user: bool,
    pub shape: String,
    pub parts: BTreeMap<String, String>,
}

pub struct Seam {
    pub name: String,
    pub params: Vec<(String, String)>,
}

pub fn seams(rust_app: &Path) -> Vec<Seam> {
    let Ok(code) = std::fs::read_to_string(rust_app.join("src/notifications.rs")) else { return Vec::new() };
    let mut out = Vec::new();
    for (i, _) in code.match_indices("pub async fn ") {
        let rest = &code[i + "pub async fn ".len()..];
        let Some(open) = rest.find('(') else { continue };
        let Some(close) = super::blade::balanced(&rest[open..]) else { continue };
        let name = rest[..open].to_owned();
        let params = rest[open + 1..open + close]
            .split(',')
            .filter_map(|p| p.split_once(':'))
            .map(|(n, t)| (n.trim().trim_start_matches('_').to_owned(), t.trim().to_owned()))
            .collect();
        out.push(Seam { name, params });
    }
    out
}

struct Send {
    key: String,
    data: Vec<(String, Expr)>,
    params: Vec<String>,
}

fn helper(php_app: &Path) -> Option<ast::Class> {
    ast::parse_class(&std::fs::read_to_string(php_app.join("app/Helpers/NotificationHelper.php")).ok()?)
}

fn send_of(class: &ast::Class, method: &Method, key_override: Option<&str>) -> Option<Send> {
    let mut data = Vec::new();
    let mut key = None;
    for stmt in &method.body {
        let Stmt::Expr(e) = stmt else { continue };
        match e {
            Expr::Assign(target, value) => match (&**target, &**value) {
                (Expr::Var(v), Expr::Array(items)) if v == "data" => {
                    for (k, e) in items {
                        if let Some(Expr::Str(k)) = k {
                            data.push((k.clone(), e.clone()));
                        }
                    }
                }
                (Expr::Index(base, Some(k)), e) if matches!(&**base, Expr::Var(v) if v == "data") => {
                    if let Expr::Str(k) = &**k {
                        data.push((k.clone(), e.clone()));
                    }
                }
                _ => {}
            },
            Expr::Static(scope, name, args) if scope == "self" => {
                if name == "sendNotification" {
                    key = match args.first().map(|a| &a.value) {
                        Some(Expr::Str(k)) => Some(k.clone()),
                        Some(Expr::Var(_)) => key_override.map(str::to_owned).or_else(|| {
                            method.params.iter().find(|p| p.name == "key").and_then(|p| match &p.default {
                                Some(Expr::Str(k)) => Some(k.clone()),
                                _ => None,
                            })
                        }),
                        _ => None,
                    };
                } else if let Some(target) = class.methods.iter().find(|m| m.name == *name) {
                    let forwarded = args.iter().find_map(|a| match &a.value {
                        Expr::Str(k) => Some(k.clone()),
                        _ => None,
                    });
                    let mut inner = send_of(class, target, forwarded.as_deref())?;
                    inner.params = method.params.iter().map(|p| p.name.clone()).collect();
                    return Some(inner);
                }
            }
            _ => {}
        }
    }
    Some(Send { key: key?, data, params: method.params.iter().map(|p| p.name.clone()).collect() })
}

fn string_sigs(sigs: &Sigs) -> BTreeMap<String, Signature> {
    let mut out = BTreeMap::new();
    for ((model, method), (sig, attr)) in sigs {
        out.insert(format!("{model}::{method}"), sig.clone());
        if let Some(attr) = attr {
            out.insert(format!("{model}::attr:{attr}"), sig.clone());
        }
    }
    out
}

fn param_ty(rust: &str) -> Ty {
    let model = |t: &str| t.trim_start_matches('&').rsplit("::").next().unwrap_or(t).to_owned();
    if let Some(inner) = rust.strip_prefix("Option<").and_then(|t| t.strip_suffix('>')) {
        return Ty::Opt(Box::new(Ty::Model(model(inner))));
    }
    if rust.starts_with('&') && rust.contains("models::") {
        return Ty::Model(model(rust));
    }
    if rust == "&str" { Ty::StrRef } else { Ty::from_rust(rust) }
}

pub fn emit(php_app: &Path, rust_app: &Path, schema: &Schema, sigs: &Sigs, contexts: &[Context], notes: &mut Vec<String>) -> anyhow::Result<Vec<(String, Result<String, Gap>)>> {
    let seams = seams(rust_app);
    let Some(class) = helper(php_app) else { return Ok(Vec::new()) };
    let signatures = string_sigs(sigs);
    let fallback = ModelInfo { name: "NotificationHelper".into(), ..Default::default() };
    let info = schema.model("NotificationHelper").unwrap_or(&fallback);
    let mut code = String::new();
    let mut outcomes = Vec::new();
    for seam in &seams {
        let php_name = seam.name.split('_').enumerate().map(|(i, w)| if i == 0 { w.to_owned() } else { format!("{}{}", &w[..1].to_uppercase(), &w[1..]) }).collect::<String>();
        let body = class
            .methods
            .iter()
            .find(|m| m.name == php_name)
            .ok_or_else(|| Gap::Unbound(format!("NotificationHelper::{php_name}")))
            .and_then(|m| send_of(&class, m, None).ok_or_else(|| Gap::Unsupported(format!("NotificationHelper::{php_name} sends no stored template"))))
            .and_then(|send| seam_body(seam, &send, contexts, schema, info, &signatures));
        let params: Vec<String> = seam
            .params
            .iter()
            .map(|(n, t)| {
                let used = body.as_ref().is_ok_and(|b| b.contains(n.as_str()));
                format!("{}{n}: {t}", if used { "" } else { "_" })
            })
            .collect();
        let text = body.clone().unwrap_or_else(|_| "Ok(())".into());
        let _ = write!(code, "pub async fn {}({}) -> laravel::Result<()> {{\n{}\n}}\n\n", seam.name, params.join(", "), super::super::lower::indent(&text, 1));
        outcomes.push((seam.name.clone(), body));
    }
    std::fs::write(rust_app.join("src/notifications.rs"), code)?;
    let mut consts = String::new();
    for ctx in contexts {
        let part = |p: &str| ctx.parts.get(p).map(|s| rust_string(s));
        let opt = |p: &str| part(p).map_or_else(|| "None".to_owned(), |s| format!("Some({s})"));
        let _ = write!(
            consts,
            "pub const {}: Template = Template {{\n    key: {},\n    shape: {},\n    subject: {},\n    body: {},\n    in_app_title: {},\n    in_app_body: {},\n    in_app_url: {},\n}};\n\n",
            ctx.key.to_uppercase(),
            rust_string(&ctx.key),
            rust_string(&ctx.shape),
            part("subject").unwrap_or_else(|| "\"\"".into()),
            part("body").unwrap_or_else(|| "\"\"".into()),
            opt("in_app_title"),
            opt("in_app_body"),
            opt("in_app_url"),
        );
    }
    for (name, source) in super::mail::stored_settings(php_app) {
        let _ = write!(consts, "pub const {}: &str = {};\n\n", snake(name.trim_start_matches("settings.")).to_uppercase(), rust_string(&source));
    }
    std::fs::write(rust_app.join("src/views/notifications.rs"), format!("use super::notify::Template;\n\n{consts}"))?;
    let _ = notes;
    Ok(outcomes)
}

fn seam_body(seam: &Seam, send: &Send, contexts: &[Context], schema: &Schema, info: &ModelInfo, sigs: &BTreeMap<String, Signature>) -> Result<String, Gap> {
    let ctx_info = contexts.iter().find(|c| c.key == send.key).ok_or_else(|| Gap::Pending(format!("notifications.{} was not converted", send.key)))?;
    let mut params = Vec::new();
    for (i, (name, rust)) in seam.params.iter().enumerate() {
        let php = send.params.get(i).cloned().unwrap_or_else(|| name.clone());
        let ty = match param_ty(rust) {
            Ty::Opt(inner) if php == "user" => *inner,
            other => other,
        };
        params.push(ParamInfo { php, rust: name.clone(), ty, refined: false });
    }
    let user = seam.params.iter().position(|(_, t)| t.contains("models::User")).ok_or_else(|| Gap::Unsupported("no user to notify".into()))?;
    let (user_name, user_ty) = &seam.params[user];
    let mut lines = Vec::new();
    if user_ty.starts_with("Option<") {
        lines.push(format!("let Some({user_name}) = {user_name} else {{ return Ok(()) }};"));
    }
    let mut args = Vec::new();
    for root in &ctx_info.params {
        if !send.data.iter().any(|(k, _)| super::Env::var_name(k) == *root)
            && let Some((name, _)) = seam.params.iter().find(|(n, t)| n == root && t == "String")
        {
            args.push(name.clone());
            continue;
        }
        let (_, value) = send
            .data
            .iter()
            .find(|(k, _)| super::Env::var_name(k) == *root)
            .ok_or_else(|| Gap::Untyped(format!("{} needs ${root}, which NotificationHelper does not pass", send.key)))?;
        let arg = data_arg(value, root, &params, schema, info, sigs, &mut lines)?;
        args.push(arg);
    }
    if ctx_info.needs_user {
        args.push("None".into());
    }
    lines.push(format!("let context = crate::views::context::{}::load({}).await?;", ctx_info.name, args.join(", ")));
    lines.push(format!("crate::views::notify::send(&crate::views::notifications::{}, {user_name}, &context).await", send.key.to_uppercase()));
    Ok(lines.join("\n"))
}

fn data_arg(value: &Expr, root: &str, params: &[ParamInfo], schema: &Schema, info: &ModelInfo, sigs: &BTreeMap<String, Signature>, lines: &mut Vec<String>) -> Result<String, Gap> {
    if let Expr::Var(v) = value
        && let Some(p) = params.iter().find(|p| p.php == *v)
    {
        return Ok(p.rust.clone());
    }
    if let Some(signed) = signed_route(value, params) {
        lines.push(format!("let {root} = {signed};"));
        return Ok(root.to_owned());
    }
    let mut ctx = Ctx::new(schema, info, sigs, true, params.to_vec(), None, &[]);
    let value = class_names(value, schema);
    let v = ctx.expr(&value, None)?;
    for used in &ctx.uses {
        lines.push(format!("use {used};"));
    }
    for (local, load) in &ctx.hoisted {
        lines.push(format!("let {local} = {load};"));
    }
    let code = match &v.ty {
        Ty::Str => v.code.clone(),
        Ty::StrRef => format!("{}.to_owned()", v.code),
        Ty::Bool => v.code.clone(),
        Ty::Model(name) if !schema.model(name).is_some_and(|m| m.is_model) => format!("{}.to_string()", v.code),
        Ty::Models(_) | Ty::Model(_) => v.code.clone(),
        other => return Err(Gap::Untyped(format!("${root} of type {other}"))),
    };
    lines.push(format!("let {root} = {code};"));
    Ok(match &v.ty {
        Ty::Models(_) | Ty::Model(_) if schema.model(match &v.ty {
            Ty::Models(n) | Ty::Model(n) => n,
            _ => unreachable!(),
        })
        .is_some_and(|m| m.is_model) => format!("&{root}"),
        _ => root.to_owned(),
    })
}

fn signed_route(value: &Expr, params: &[ParamInfo]) -> Option<String> {
    let Expr::Static(class, method, args) = value else { return None };
    if !class.ends_with("URL") || method != "temporarySignedRoute" {
        return None;
    }
    let [Arg { value: Expr::Str(name), .. }, _, Arg { value: Expr::Array(items), .. }] = args.as_slice() else { return None };
    let user = params.iter().find(|p| p.php == "user")?;
    let mut pairs = Vec::new();
    for (k, v) in items {
        let Some(Expr::Str(k)) = k else { return None };
        let value = match v {
            Expr::Method(recv, m, a) if m == "getKey" && a.is_empty() && matches!(&**recv, Expr::Var(u) if *u == user.php) => format!("{}.id.to_string()", user.rust),
            Expr::Call(f, a) if f == "sha1" && matches!(a.first().map(|a| &a.value), Some(Expr::Prop(recv, p, _)) if p == "email" && matches!(&**recv, Expr::Var(u) if *u == user.php)) => {
                format!("crate::views::notify::sha1(&{}.email)", user.rust)
            }
            _ => return None,
        };
        pairs.push(format!("({}, {value})", rust_string(k)));
    }
    Some(format!("crate::views::notify::signed_route({}, 60, &[{}])?", rust_string(name), pairs.join(", ")))
}

fn class_names(e: &Expr, schema: &Schema) -> Expr {
    let fqcn = |short: &str| schema.by_fqcn.iter().find(|(_, s)| *s == short).map(|(f, _)| f.clone());
    match e {
        Expr::ClassConst(class, c) if c == "class" => fqcn(class.rsplit('\\').next().unwrap_or(class)).map_or_else(|| e.clone(), Expr::Str),
        Expr::Binary(op, l, r) => Expr::Binary(op.clone(), Box::new(class_names(l, schema)), Box::new(class_names(r, schema))),
        Expr::Method(recv, name, args) => Expr::Method(
            Box::new(class_names(recv, schema)),
            name.clone(),
            args.iter().map(|a| Arg { name: a.name.clone(), value: class_names(&a.value, schema) }).collect(),
        ),
        Expr::Closure(c) => {
            let mut c = c.clone();
            if let ast::Body::Expr(body) = &c.body {
                c.body = ast::Body::Expr(Box::new(class_names(body, schema)));
            }
            Expr::Closure(c)
        }
        other => other.clone(),
    }
}
