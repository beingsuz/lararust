use std::collections::{BTreeMap, BTreeSet};

use super::super::Report;
use super::super::lower::{Ctx, Gap, Signature};
use super::ast::{Arg, Expr, Stmt};
use super::bind::{DRAFT_GET, DRAFT_SET};
use super::passes::{EVENT_FIELD, map_stmts, prepare, subject, substitute};
use super::{Binding, Inventory, dispatched};
use super::super::schema::Schema;
use super::super::ty::Ty;

#[derive(Default)]
pub struct ModelHooks {
    pub creating: Vec<String>,
    pub updating: Vec<String>,
    pub uses: BTreeSet<String>,
}

pub(super) fn handles(name: &str) -> bool {
    matches!(name, "creating" | "updating")
}

fn expand(
    body: &[Stmt],
    observer: &super::Observer,
    param: &str,
    inv: &Inventory,
    inlined: &mut Vec<(String, String, usize)>,
) -> Result<Vec<Stmt>, Gap> {
    let mut out = Vec::new();
    for stmt in body {
        let Some((fqcn, args)) = dispatched(stmt, &observer.class) else {
            out.push(stmt.clone());
            continue;
        };
        if !matches!(inv.bindings.get(&fqcn), Some(Binding::Hook(..))) || !matches!(args.as_slice(), [Arg { value: Expr::Var(v), .. }] if v == param) {
            out.push(stmt.clone());
            continue;
        }
        let Some(event) = inv.events.get(&fqcn) else { continue };
        let field = event.fields.first().map(|f| f.php.clone()).unwrap_or_default();
        for listener in inv.listeners.iter().filter(|l| l.triggers.contains(&fqcn)) {
            let handle = listener.class.methods.iter().find(|m| m.name == "handle").expect("handle");
            let var = handle.params.first().map(|p| p.name.clone()).unwrap_or_default();
            let lines = handle.lines.div_ceil(listener.triggers.len().max(1));
            inlined.push((listener.class.name.clone(), event.key.clone(), lines));
            let prepared = prepare(&handle.body, &listener.class, inv, Some((&var, &fqcn)))?;
            out.extend(substitute(&prepared.body, &format!("{EVENT_FIELD}{field}"), &Expr::Var(param.to_owned())));
        }
    }
    Ok(out)
}

fn draft(body: &[Stmt], param: &str) -> Vec<Stmt> {
    map_stmts(body, &mut |e| match e {
        Expr::Assign(l, r) => match &**l {
            Expr::Prop(owner, column, _) if matches!(&**owner, Expr::Var(v) if v == param) => {
                let value = map_stmts(&[Stmt::Expr((**r).clone())], &mut |_| None);
                let Stmt::Expr(value) = value.into_iter().next()? else { return None };
                let value = draft(&[Stmt::Expr(value)], param).into_iter().next()?;
                let Stmt::Expr(value) = value else { return None };
                Some(Expr::Call(DRAFT_SET.into(), vec![Arg { name: None, value: Expr::Str(column.clone()) }, Arg { name: None, value }]))
            }
            _ => None,
        },
        Expr::Prop(owner, column, _) if matches!(&**owner, Expr::Var(v) if v == param) => {
            Some(Expr::Call(DRAFT_GET.into(), vec![Arg { name: None, value: Expr::Str(column.clone()) }]))
        }
        _ => None,
    })
}

fn lower(schema: &Schema, model: &str, signatures: &BTreeMap<String, Signature>, body: &[Stmt], updating: bool) -> Result<(Vec<String>, BTreeSet<String>), Gap> {
    let mut info = schema.model(model).cloned().ok_or_else(|| Gap::Unbound(model.to_owned()))?;
    info.is_model = false;
    let mut ctx = Ctx::new(schema, &info, signatures, !updating, Vec::new(), Some(Ty::Unit), body);
    ctx.is_async = true;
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
        return Err(Gap::Unsupported("reads the current request, which a model hook does not receive".into()));
    }
    Ok((lines, ctx.uses.clone()))
}

pub fn hooks(schema: &Schema, inv: &Inventory, signatures: &BTreeMap<String, Signature>, report: &mut Report) -> BTreeMap<String, ModelHooks> {
    let mut out: BTreeMap<String, ModelHooks> = BTreeMap::new();
    for observer in &inv.observers {
        let class = &observer.class;
        for method in class.methods.iter().filter(|m| handles(&m.name)) {
            report.total += 1;
            *report.dir_totals.entry("app/Observers".into()).or_default() += 1;
            report.dirs.insert(class.name.clone(), "app/Observers".into());
            let param = method.params.first().map(|p| p.name.clone()).unwrap_or_default();
            let updating = method.name == "updating";
            let mut inlined = Vec::new();
            let result = (|| {
                let expanded = expand(&method.body, observer, &param, inv, &mut inlined)?;
                let prepared = prepare(&expanded, class, inv, None)?;
                if prepared.body.is_empty() {
                    return Ok(None);
                }
                if !prepared.sends.is_empty() {
                    return Err(Gap::Unsupported("mail or notification send inside a before-write hook".into()));
                }
                let changes = updating.then_some("changes");
                let body = subject(&prepared.body, &param, &observer.model, changes, inv);
                let body = if updating { substitute(&body, &param, &Expr::Var("this".into())) } else { draft(&body, &param) };
                lower(schema, &observer.model, signatures, &body, updating).map(Some)
            })();
            let php = method.lines + inlined.iter().map(|i| i.2).sum::<usize>();
            match result {
                Ok(None) => {
                    report.hooks.push((class.name.clone(), method.name.clone(), format!("raised from the {} hook; nothing else runs", method.name)));
                }
                Ok(Some((lines, uses))) => {
                    let entry = out.entry(observer.model.clone()).or_default();
                    let rust = lines.iter().map(|l| l.lines().count()).sum::<usize>() + 3;
                    if updating {
                        entry.updating.extend(lines);
                    } else {
                        entry.creating.extend(lines);
                    }
                    entry.uses.extend(uses);
                    report.emitted.push((class.name.clone(), method.name.clone(), php, rust));
                    for (listener, event, _) in &inlined {
                        report.hooks.push((listener.clone(), format!("handle[{event}]"), format!("inlined into {}::{}", observer.model, method.name)));
                    }
                }
                Err(gap) => {
                    for (listener, event, _) in &inlined {
                        report.skipped.push((listener.clone(), format!("handle[{event}]"), gap.clone()));
                        report.dirs.insert(listener.clone(), "app/Listeners".into());
                    }
                    report.skipped.push((class.name.clone(), method.name.clone(), gap));
                }
            }
        }
    }
    out
}
