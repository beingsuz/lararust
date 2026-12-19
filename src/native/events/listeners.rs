use std::collections::{BTreeMap, BTreeSet};

use super::super::Report;
use super::super::lower::{Ctx, Gap, ParamInfo, Signature, indent};
use super::super::schema::{ModelInfo, Schema};
use super::super::ty::Ty;
use super::ast::{Arg, Expr, Stmt};
use super::bind::SHARED;
use super::passes::{EVENT_FIELD, Prepared, effectful, prepare, shared_tail, subject, alias};
use super::{Binding, Inventory, Item, MODEL_EVENTS, OBSERVER_METHODS, all_stmts, dispatched, struct_event, unit_info};
use crate::naming::{ident, snake};

pub(super) struct Source<'a> {
    pub(super) php: &'a str,
    pub(super) rust: String,
    pub(super) ty: Ty,
    pub(super) from: String,
}

pub(super) struct Lowering {
    pub(super) lines: Vec<String>,
    pub(super) uses: BTreeSet<String>,
    pub(super) saved: BTreeSet<String>,
}

pub(super) fn lower_body(
    schema: &Schema,
    info: &ModelInfo,
    signatures: &BTreeMap<String, Signature>,
    body: &[Stmt],
    sources: &[Source<'_>],
    receiver: bool,
) -> Result<Lowering, Gap> {
    let params: Vec<ParamInfo> =
        sources.iter().map(|s| ParamInfo { php: s.php.to_owned(), rust: s.rust.clone(), ty: s.ty.clone(), refined: false }).collect();
    let mut ctx = Ctx::new(schema, info, signatures, !receiver, params, Some(Ty::Unit), body);
    ctx.is_async = true;
    ctx.owned_params = sources.iter().map(|s| s.php.to_owned()).collect();
    let lines = ctx.body(body)?;
    let mut lines = lines;
    for (i, (local, code)) in ctx.hoisted.iter().enumerate() {
        lines.insert(i, format!("let {local} = {code};"));
    }
    if ctx.ambient && !ctx.ambient_request {
        lines.insert(0, "let auth_user: Option<&'static crate::models::User> = None;".into());
    }
    if ctx.ambient_session {
        lines.insert(0, "let session: Option<&'static laravel::session::Session> = None;".into());
    }
    if ctx.ambient_request {
        return Err(Gap::Unsupported(REQUEST_GAP.into()));
    }
    let mut uses = ctx.uses.clone();
    for s in sources {
        if let Ty::Model(m) = &s.ty {
            uses.insert(schema.path(m));
        }
    }
    Ok(Lowering { lines, uses, saved: ctx.saved.clone() })
}

const REQUEST_GAP: &str = "reads the current request, which a listener or job does not receive";

fn request_scoped(schema: &Schema, info: &ModelInfo, signatures: &BTreeMap<String, Signature>, name: &str, ty: Option<&str>, body: &[Stmt], sources: &[Source<'_>]) -> Result<(String, BTreeSet<String>), Gap> {
    let params: Vec<ParamInfo> = sources.iter().map(|s| ParamInfo { php: s.php.to_owned(), rust: s.from.clone(), ty: s.ty.clone(), refined: false }).collect();
    let mut ctx = Ctx::new(schema, info, signatures, true, params, Some(Ty::Unit), body);
    ctx.is_async = true;
    let lines = ctx.body(body)?;
    if ctx.ambient || ctx.ambient_session {
        return Err(Gap::Unsupported("a request-scoped listener that reads the signed-in user or the session".into()));
    }
    let event = match ty {
        Some(ty) => format!(", {}: &{ty}", if lines.iter().any(|l| l.contains("event.")) { "event" } else { "_event" }),
        None => String::new(),
    };
    let mut code = format!("pub async fn {name}{}(request: &laravel::http::Request{event}) -> laravel::Result<()> {{\n", super::WITH_REQUEST);
    for line in &lines {
        code.push_str(&indent(line, 1));
        code.push('\n');
    }
    code.push_str("    Ok(())\n}");
    Ok((code, ctx.uses.clone()))
}

pub(super) fn with_prelude(sources: &[Source<'_>], lowering: &Lowering) -> Vec<String> {
    let mut out = Vec::new();
    let code = lowering.lines.join("\n");
    for s in sources {
        let used = regex::Regex::new(&format!(r"(^|[^.\w]){}\b", regex::escape(&s.rust))).is_ok_and(|r| r.is_match(&code));
        if !used {
            continue;
        }
        if lowering.saved.contains(&s.rust) {
            out.push(format!("let mut {} = {}.clone();", s.rust, s.from));
        } else if s.ty.is_copy() {
            out.push(format!("let {} = {};", s.rust, s.from));
        } else {
            out.push(format!("let {} = &{};", s.rust, s.from));
        }
    }
    out.extend(lowering.lines.iter().cloned());
    out
}

pub(super) fn lower_sourced(
    schema: &Schema,
    info: &ModelInfo,
    signatures: &BTreeMap<String, Signature>,
    body: &[Stmt],
    sources: &[Source<'_>],
) -> Result<(Vec<String>, BTreeSet<String>), Gap> {
    let deferred = format!("{body:?}").contains("afterCommit");
    let direct: Vec<Source<'_>> = sources.iter().map(|s| Source { php: s.php, rust: s.from.clone(), ty: s.ty.clone(), from: s.from.clone() }).collect();
    if !deferred
        && let Ok(lowering) = lower_body(schema, info, signatures, body, &direct, false)
        && lowering.saved.is_empty()
    {
        return Ok((lowering.lines, lowering.uses));
    }
    let lowering = lower_body(schema, info, signatures, body, sources, false)?;
    Ok((with_prelude(sources, &lowering), lowering.uses))
}

pub(super) fn tail_call(lines: &mut [String]) {
    if let Some(last) = lines.last_mut()
        && tail_safe(last)
        && let Some(call) = last.strip_suffix("?;")
    {
        *last = call.to_owned();
    }
}

fn tail_safe(line: &str) -> bool {
    line.starts_with("crate::notifications::") || line.split('(').next().is_some_and(|f| !f.is_empty() && f.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
}

pub(super) fn expr_ty(
    schema: &Schema,
    info: &ModelInfo,
    signatures: &BTreeMap<String, Signature>,
    sources: &[Source<'_>],
    e: &Expr,
) -> Result<Ty, Gap> {
    let params: Vec<ParamInfo> =
        sources.iter().map(|s| ParamInfo { php: s.php.to_owned(), rust: s.rust.clone(), ty: s.ty.clone(), refined: false }).collect();
    let body = [Stmt::Expr(e.clone())];
    let mut ctx = Ctx::new(schema, info, signatures, true, params, Some(Ty::Unit), &body);
    ctx.is_async = true;
    Ok(ctx.expr(e, None)?.ty)
}

pub(super) fn trigger(inv: &Inventory, fqcn: &str, schema: &Schema) -> Result<(String, Vec<(String, Ty, String)>, bool), Gap> {
    let event = inv.events.get(fqcn).ok_or_else(|| Gap::Unbound(format!("event {fqcn} is not an app event")))?;
    match inv.bindings.get(fqcn) {
        Some(Binding::Model(kind, model)) => {
            let field = &event.fields[0];
            Ok((
                format!("laravel::model::{kind}<{model}>"),
                vec![(field.php.clone(), Ty::Model(model.clone()), "event.model".into())],
                *kind == "Deleted",
            ))
        }
        Some(Binding::Hook(hook, model)) => Err(Gap::Hook(format!(
            "{} fires from {model}'s {hook}() observer hook; laravel-rust runs before-write code as Hooks on a Draft, not as event listeners",
            event.key
        ))),
        _ => {
            if !struct_event(event) {
                let reason = if !event.simple {
                    "its constructor runs code".to_owned()
                } else {
                    event.fields.iter().filter_map(|f| f.ty.clone().err()).collect::<Vec<_>>().join(", ")
                };
                return Err(Gap::Untyped(format!("event {}: {reason}", event.key)));
            }
            let fields = event
                .fields
                .iter()
                .map(|f| (f.php.clone(), f.ty.clone().expect("typed"), format!("event.{}", ident(&snake(&f.php)))))
                .collect();
            Ok((schema.path(&event.key), fields, false))
        }
    }
}

pub(super) fn wrap_listener(attr: &str, name: &str, ty: &str, lines: &[String]) -> String {
    let used = lines.iter().any(|l| l.contains("event."));
    let event = if used { "event" } else { "_event" };
    let mut code = format!("{attr}\npub async fn {name}({event}: laravel::event::Event<{ty}>) -> laravel::Result<()> {{\n");
    for line in lines {
        code.push_str(&indent(line, 1));
        code.push('\n');
    }
    if !matches!(lines.last(), Some(l) if l.starts_with("return ") || l.ends_with(".await")) {
        code.push_str("    Ok(())\n");
    }
    code.push('}');
    code
}

pub(super) fn listeners(
    schema: &Schema,
    inv: &Inventory,
    signatures: &BTreeMap<String, Signature>,
    queued_events: &mut BTreeSet<String>,
) -> Vec<Item> {
    let mut items = Vec::new();
    for listener in &inv.listeners {
        let class = &listener.class;
        let info = unit_info(schema, class, "app/Listeners");
        let handle = class.methods.iter().find(|m| m.name == "handle").expect("handle");
        let var = handle.params.first().map(|p| p.name.clone()).unwrap_or_default();
        let share = handle.lines.div_ceil(listener.triggers.len().max(1));
        let base = snake(class.name.trim_end_matches("Listener"));
        let prepared: Vec<Result<Prepared, Gap>> =
            listener.triggers.iter().map(|fqcn| prepare(&handle.body, class, inv, Some((&var, fqcn)))).collect();
        let bodies: Option<Vec<Vec<Stmt>>> = prepared.iter().map(|p| p.as_ref().ok().map(|p| p.body.clone())).collect();
        let shared = bodies.as_deref().and_then(shared_tail);
        let mut shared_code = None;
        for (index, fqcn) in listener.triggers.iter().enumerate() {
            if matches!(inv.bindings.get(fqcn), Some(Binding::Hook(..))) {
                continue;
            }
            let short = inv.events.get(fqcn).map(|e| e.key.clone()).unwrap_or_else(|| fqcn.rsplit('\\').next().unwrap_or(fqcn).to_owned());
            let name = format!("{base}_on_{}", snake(&short));
            let mut item = Item {
                unit: class.name.clone(),
                method: format!("handle[{short}]"),
                dir: "app/Listeners",
                php_lines: share,
                file: snake(&class.name),
                code: Err(Gap::Unsupported("not lowered".into())),
                sends: Vec::new(),
                parts: Vec::new(),
            };
            item.code = (|| {
                if inv.auth_events.contains(fqcn) && let Ok(prepared) = &prepared[index] {
                    let typed = if fqcn == super::LOGOUT { Ok((None, Vec::new())) } else { trigger(inv, fqcn, schema).map(|(ty, fields, _)| (Some(ty), fields)) };
                    if let Ok((ty, fields)) = typed {
                        let php_names: Vec<String> = fields.iter().map(|(php, _, _)| format!("{EVENT_FIELD}{php}")).collect();
                        let sources: Vec<Source<'_>> = fields.iter().zip(&php_names).map(|((php, ty, from), p)| Source { php: p, rust: ident(&snake(php)), ty: ty.clone(), from: from.clone() }).collect();
                        let direct = lower_sourced(schema, &info, signatures, &prepared.body, &sources);
                        if matches!(&direct, Err(gap) if gap.detail() == REQUEST_GAP) || fqcn == super::LOGOUT {
                            return request_scoped(schema, &info, signatures, &name, ty.as_deref(), &prepared.body, &sources);
                        }
                    }
                }
                let (ty, fields, deleted) = trigger(inv, fqcn, schema)?;
                if listener.queued && deleted {
                    return Err(Gap::Unsupported("queued listener on a Deleted model event".into()));
                }
                let prepared = prepared[index].as_ref().map_err(Clone::clone)?;
                item.sends = prepared.sends.clone();
                if !effectful(&prepared.body) {
                    return Err(Gap::Unsupported("nothing left after the deferred mail and notification sends".into()));
                }
                let php_names: Vec<String> = fields.iter().map(|(php, _, _)| format!("{EVENT_FIELD}{php}")).collect();
                let sources: Vec<Source<'_>> = fields
                    .iter()
                    .zip(&php_names)
                    .map(|((php, ty, from), p)| Source { php: p, rust: ident(&snake(php)), ty: ty.clone(), from: from.clone() })
                    .collect();
                let mut body = prepared.body.clone();
                let mut extra = String::new();
                if let Some((x, tail)) = &shared {
                    let Stmt::Expr(Expr::Assign(_, init)) = &body[0] else { unreachable!() };
                    let init = (**init).clone();
                    if shared_code.is_none() {
                        let ty = expr_ty(schema, &info, signatures, &sources, &init)?;
                        let param = [Source { php: x, rust: ident(&snake(x)), ty: ty.clone(), from: String::new() }];
                        let lowering = lower_body(schema, &info, signatures, tail, &param, false)?;
                        let mutable = if lowering.saved.contains(&param[0].rust) { "mut " } else { "" };
                        let mut code = format!("async fn {base}({mutable}{}: {ty}) -> laravel::Result<()> {{\n", param[0].rust);
                        for line in &lowering.lines {
                            code.push_str(&indent(line, 1));
                            code.push('\n');
                        }
                        code.push_str("    Ok(())\n}\n\n");
                        shared_code = Some((code, lowering.uses));
                        extra = shared_code.as_ref().map(|(c, _)| c.clone()).unwrap_or_default();
                    }
                    body = vec![Stmt::Expr(Expr::Call(format!("{SHARED}{base}"), vec![Arg { name: None, value: init }]))];
                }
                if let Some(model) = ty.strip_prefix("laravel::model::").and_then(|t| t.split_once('<')).map(|(k, m)| (k == "Updated", m.trim_end_matches('>')))
                    && let Some((field, _, _)) = fields.first()
                {
                    body = subject(&body, &format!("{EVENT_FIELD}{field}"), model.1, model.0.then_some("event.changes"), inv);
                }
                let (mut lines, mut uses) = lower_sourced(schema, &info, signatures, &body, &sources)?;
                tail_call(&mut lines);
                if !extra.is_empty() {
                    uses.extend(shared_code.as_ref().map(|(_, u)| u.clone()).unwrap_or_default());
                }
                let attr = if listener.queued { "#[laravel::event::listener(queued)]" } else { "#[laravel::event::listener(at_dispatch)]" };
                if listener.queued && !ty.starts_with("laravel::model::") {
                    queued_events.insert(ty.clone());
                }
                Ok((format!("{extra}{}", wrap_listener(attr, &name, &ty, &lines)), uses))
            })();
            items.push(item);
        }
    }
    items
}

pub(super) fn observers(schema: &Schema, inv: &Inventory, signatures: &BTreeMap<String, Signature>, report: &mut Report) -> Vec<Item> {
    let mut items = Vec::new();
    for observer in &inv.observers {
        let class = &observer.class;
        let info = unit_info(schema, class, "app/Observers");
        for method in class.methods.iter().filter(|m| OBSERVER_METHODS.contains(&m.name.as_str()) && !super::hooks::handles(&m.name)) {
            let mut item = Item {
                unit: class.name.clone(),
                method: method.name.clone(),
                dir: "app/Observers",
                php_lines: method.lines,
                file: snake(&class.name),
                code: Err(Gap::Unsupported("not lowered".into())),
                sends: Vec::new(),
                parts: Vec::new(),
            };
            let prepared = prepare(&method.body, class, inv, None);
            let bound: Vec<String> = all_stmts(&method.body)
                .iter()
                .filter_map(|s| dispatched(s, class))
                .filter(|(e, _)| matches!(inv.bindings.get(e), Some(Binding::Model(..) | Binding::Hook(..))))
                .map(|(e, _)| inv.events.get(&e).map(|e| e.key.clone()).unwrap_or(e))
                .collect();
            if let Ok(p) = &prepared
                && p.body.is_empty()
            {
                let how = match MODEL_EVENTS.iter().find(|(m, _)| *m == method.name) {
                    Some((_, kind)) => format!("{} bound to laravel::model::{kind}<{}>", bound.join(", "), observer.model),
                    None => format!("{} raised from the {} hook; nothing else runs", bound.join(", "), method.name),
                };
                report.hooks.push((class.name.clone(), method.name.clone(), how));
                report.dirs.insert(class.name.clone(), "app/Observers".into());
                *report.dir_totals.entry("app/Observers".into()).or_default() += 1;
                report.total += 1;
                continue;
            }
            item.code = (|| {
                let prepared = prepared?;
                item.sends = prepared.sends.clone();
                let Some((_, kind)) = MODEL_EVENTS.iter().find(|(m, _)| *m == method.name) else {
                    return Err(Gap::Hook(format!(
                        "{}(): before-write observer code runs on the unsaved model; laravel-rust's Hooks take a Draft",
                        method.name
                    )));
                };
                let param = method.params.first().map(|p| p.name.clone()).unwrap_or_default();
                let sources = [Source {
                    php: &param,
                    rust: ident(&snake(&param)),
                    ty: Ty::Model(observer.model.clone()),
                    from: "event.model".into(),
                }];
                let changes = (*kind == "Updated").then_some("event.changes");
                let body = alias(&subject(&prepared.body, &param, &observer.model, changes, inv));
                let (mut lines, uses) = match lower_sourced(schema, &info, signatures, &body, &sources) {
                    Ok(done) => done,
                    Err(whole) => {
                        let mut kept: Vec<Stmt> = Vec::new();
                        for (n, stmt) in body.iter().enumerate() {
                            let mut trial = kept.clone();
                            trial.push(stmt.clone());
                            match lower_sourced(schema, &info, signatures, &trial, &sources) {
                                Ok(_) => kept = trial,
                                Err(gap) => item.parts.push((format!("statement {}", n + 1), gap)),
                            }
                        }
                        if !effectful(&kept) {
                            item.parts.clear();
                            return Err(whole);
                        }
                        lower_sourced(schema, &info, signatures, &kept, &sources)?
                    }
                };
                tail_call(&mut lines);
                let name = format!("{}_observer_{}", snake(&observer.model), method.name);
                let ty = format!("laravel::model::{kind}<{}>", observer.model);
                Ok((wrap_listener("#[laravel::event::listener(at_dispatch)]", &name, &ty, &lines), uses))
            })();
            items.push(item);
        }
    }
    items
}
