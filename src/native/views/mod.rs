pub(crate) mod blade;
mod callers;
pub(crate) mod component;
pub mod check;
pub(crate) mod context;
pub(crate) mod convert;
mod date;
mod discover;
pub(crate) mod expr;
mod helpers;
mod inventory;
mod mail;
pub(crate) mod notify;
pub(crate) mod write;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::Result;

use self::context::{Source, T, Tree};
use self::component::Library;
use self::convert::Converter;
pub use self::discover::discover;
use self::inventory::{Inventory, inventory};
use self::expr::{Env, Facts, Sigs};
use self::mail::Data;
use super::lower::Gap;
use super::schema::Schema;
use crate::probe::Probe;

const SUPPORT: &str = include_str!("support.rs.in");
const STORED: &str = include_str!("stored.rs.in");
const NOTIFY: &str = include_str!("notify.rs.in");
const AMBIENT: &str = include_str!("ambient.rs.in");
#[derive(Debug)]
pub struct Outcome {
    pub view: String,
    pub kind: String,
    pub result: Result<usize, Gap>,
}

#[derive(Debug, Default)]
pub struct Report {
    pub inventory: Inventory,
    pub roots: Vec<Outcome>,
    pub files: Vec<Outcome>,
    pub structs: usize,
    pub notes: BTreeSet<String>,
    pub sends: Vec<(String, Result<String, Gap>)>,
    pub ambient: Tree,
}

pub(crate) struct Closure {
    pub(crate) outputs: BTreeMap<String, String>,
    pub(crate) tree: Tree,
}

pub(crate) fn facts(probe: &Probe, php_app: &Path) -> Facts {
    let mut facts = Facts::default();
    for model in &probe.models {
        for (column, cast) in &model.casts {
            if let Some(places) = cast.strip_prefix("decimal:").and_then(|p| p.parse().ok()) {
                facts.decimals.insert((model.short.clone(), column.clone()), places);
            }
        }
    }
    if let Some(super::ast::Expr::Array(items)) = std::fs::read_to_string(php_app.join("config/app.php")).ok().and_then(|s| super::ast::parse_return(&s)) {
        for (k, v) in items {
            if let (Some(super::ast::Expr::Str(k)), Some(literal)) = (k, literal(&v)) {
                facts.config.insert(format!("app.{k}"), literal);
            }
        }
    }
    facts.route_keys = super::extensions::read_route_keys(php_app);
    for route in &probe.routes {
        if let Some(name) = &route.name {
            for (param, column) in &route.binding_fields {
                let key = super::ast::Expr::Prop(Box::new(super::ast::Expr::Var("this".into())), column.clone(), false);
                if let Some(index) = route.parameters.iter().position(|p| p == param) {
                    facts.route_keys.insert(format!("route:{name}:#{index}"), key.clone());
                }
                facts.route_keys.insert(format!("route:{name}:{param}"), key);
            }
        }
    }
    facts
}

fn literal(e: &super::ast::Expr) -> Option<String> {
    use super::ast::Expr;
    Some(match e {
        Expr::Str(s) => expr::string(s),
        Expr::Int(i) => i.to_string(),
        Expr::Bool(b) => b.to_string(),
        Expr::Array(items) if items.iter().all(|(k, _)| k.is_none()) => {
            format!("[{}]", items.iter().map(|(_, v)| literal(v)).collect::<Option<Vec<_>>>()?.join(", "))
        }
        Expr::Array(items) if !items.is_empty() && items.iter().all(|(k, v)| matches!(k, Some(Expr::Str(_))) && matches!(v, Expr::Str(_))) => {
            let pairs: Vec<String> = items.iter().filter_map(|(k, v)| Some(format!("{}: {}", literal(k.as_ref()?)?, literal(v)?))).collect();
            format!("{{{}}}", pairs.join(", "))
        }
        _ => return None,
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn convert_root(
    lib: &Library,
    schema: &Schema,
    sigs: &Sigs,
    views: &[String],
    roots: &BTreeMap<String, T>,
    fixed: &BTreeSet<String>,
    scope: BTreeMap<String, T>,
    mixed: bool,
    facts: &Facts,
) -> Result<Closure, Gap> {
    convert_lowered(lib, schema, sigs, views, roots, fixed, scope, mixed, facts, None)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn convert_lowered(
    lib: &Library,
    schema: &Schema,
    sigs: &Sigs,
    views: &[String],
    roots: &BTreeMap<String, T>,
    fixed: &BTreeSet<String>,
    scope: BTreeMap<String, T>,
    mixed: bool,
    facts: &Facts,
    lowerer: Option<expr::Lowerer<'_>>,
) -> Result<Closure, Gap> {
    let mut tree = Tree::default();
    for (name, ty) in roots {
        tree.root(name, ty.clone());
    }
    for name in fixed {
        let id = tree.add(None, name, Source::Fixed, T::ViewName);
        let _ = id;
    }
    let mut helpers = BTreeSet::new();
    let env = Env { schema, sigs, tree: &mut tree, scopes: vec![scope], helpers: &mut helpers, mixed_vars: mixed, facts, sets: None, mapped: 0, lowerer };
    let mut converter = Converter { lib, env, outputs: BTreeMap::new(), stack: Vec::new(), blocks: Vec::new() };
    for view in views {
        converter.view(view)?;
    }
    let outputs = converter.outputs;
    Ok(Closure { outputs, tree })
}

pub fn run(php_app: &Path, rust_app: &Path) -> Result<Report> {
    let models = super::run(php_app, rust_app)?;
    let probe: Probe = serde_json::from_str(&std::fs::read_to_string(rust_app.join(".lararust/probe.json"))?)?;
    let schema = &models.schema;
    let sigs: &Sigs = &models.signatures;
    let facts = facts(&probe, php_app);
    let mut found = discover(php_app);
    let notifications = mail::notifications(php_app, schema, sigs);
    for n in &notifications {
        for (part, source) in &n.parts {
            let view = format!("notifications.{}.{part}", n.key);
            found.kinds.insert(view.clone(), "stored notification template (DB)".into());
            found.lib.sources.insert(view, source.clone());
        }
    }
    let mut report = Report { inventory: inventory(&found, 0), ..Default::default() };
    let lib = &found.lib;
    let mut outputs: BTreeMap<String, String> = BTreeMap::new();
    let mut contexts = String::new();
    let mut ambient = Tree::default();
    let callers = callers::view_data(php_app, schema);
    let accept = |closure: Closure, root: &str, kind: &str, report: &mut Report, outputs: &mut BTreeMap<String, String>, contexts: &mut String, ambient: &mut Tree| {
        if let Some(&id) = closure.tree.roots.get("ambient") {
            context::merge(&closure.tree, id, ambient, None, "ambient");
        }
        let shape = context::shape(&closure.tree);
        let emitted = match context::emit(root, &closure.tree, schema) {
            Ok(emitted) => {
                contexts.push_str(&emitted.code);
                contexts.push('\n');
                report.structs += emitted.structs;
                emitted
            }
            Err(gap) => {
                report.roots.push(Outcome { view: root.to_owned(), kind: kind.to_owned(), result: Err(gap) });
                return None;
            }
        };
        let lines = closure.outputs.values().map(|t| t.lines().count()).sum();
        for (view, text) in closure.outputs {
            if !view.starts_with("notifications.") && !view.starts_with("settings.") {
                outputs.insert(view, text);
            }
        }
        report.roots.push(Outcome { view: root.to_owned(), kind: kind.to_owned(), result: Ok(lines) });
        Some((emitted, shape))
    };
    let mut sends = Vec::new();
    for n in &notifications {
        let root = format!("notifications.{}", n.key);
        let data = match &n.data {
            Ok(data) => data,
            Err(gap) => {
                report.roots.push(Outcome { view: root, kind: "mail".into(), result: Err(gap.clone()) });
                continue;
            }
        };
        let mut roots = BTreeMap::new();
        for (name, data) in data {
            let ty = match data {
                Data::Model(m) => T::Model(m.clone(), 0),
                Data::Models(m) => T::List(Box::new(T::Model(m.clone(), 0))),
                Data::Str => T::Str,
                Data::Bool => T::Bool,
            };
            roots.insert(Env::var_name(name), ty);
        }
        let fixed = BTreeSet::from(["body".to_owned()]);
        let mut views = vec!["components.mail.base".to_owned()];
        views.extend(n.parts.keys().map(|part| format!("notifications.{}.{part}", n.key)));
        match convert_root(lib, schema, sigs, &views, &roots, &fixed, BTreeMap::new(), false, &facts) {
            Ok(closure) => {
                if let Some((emitted, shape)) = accept(closure, &root, "mail", &mut report, &mut outputs, &mut contexts, &mut ambient) {
                    sends.push(notify::Context {
                        key: n.key.clone(),
                        name: emitted.name,
                        params: emitted.params,
                        needs_user: emitted.needs_user,
                        shape,
                        parts: n.parts.clone(),
                    });
                }
            }
            Err(gap) => report.roots.push(Outcome { view: root, kind: "mail".into(), result: Err(gap) }),
        }
    }
    for (view, kind) in &found.kinds {
        if !matches!(kind.as_str(), "page" | "layout" | "extension view") || view.starts_with("notifications.") {
            continue;
        }
        let roots = match callers.get(view) {
            Some(Ok(roots)) => roots.clone(),
            _ => BTreeMap::new(),
        };
        match convert_root(lib, schema, sigs, std::slice::from_ref(view), &roots, &BTreeSet::new(), BTreeMap::new(), false, &facts) {
            Ok(closure) => {
                accept(closure, view, kind, &mut report, &mut outputs, &mut contexts, &mut ambient);
            }
            Err(gap) => report.roots.push(Outcome { view: view.clone(), kind: kind.clone(), result: Err(gap) }),
        }
    }
    for (view, kind) in &found.kinds {
        let gap = match kind.as_str() {
            "Livewire view" | "extension Livewire view" => Some(Gap::Unsupported("Livewire component view (out of scope)".into())),
            "Filament view" => Some(Gap::Unsupported("Filament view (out of scope)".into())),
            _ => None,
        };
        if let Some(gap) = gap {
            report.files.push(Outcome { view: view.clone(), kind: kind.clone(), result: Err(gap) });
            continue;
        }
        if outputs.contains_key(view) {
            let lines = outputs[view].lines().count();
            report.files.push(Outcome { view: view.clone(), kind: kind.clone(), result: Ok(lines) });
            continue;
        }
        if kind.starts_with("stored") {
            let root = view.rsplit_once('.').map(|(r, _)| r.to_owned()).unwrap_or_default();
            let rendered = view.starts_with("settings.") || report.roots.iter().any(|r| r.view == root && r.result.is_ok());
            let result = if rendered {
                Ok(lib.source(view).map_or(0, |s| s.lines().count()))
            } else {
                Err(Gap::Pending("its notification was not converted".into()))
            };
            report.files.push(Outcome { view: view.clone(), kind: format!("{kind}, rendered at run time"), result });
            continue;
        }
        let result = if kind == "anonymous component" || kind == "mail" {
            standalone(lib, schema, sigs, view, &facts).map(|(text, tree)| {
                if let Some(&id) = tree.roots.get("ambient") {
                    context::merge(&tree, id, &mut ambient, None, "ambient");
                }
                text
            })
        } else {
            report.roots.iter().find(|r| r.view == *view).and_then(|r| r.result.clone().err()).map_or_else(
                || Err(Gap::Pending(format!("only reached from views that were skipped"))),
                Err,
            )
        };
        match result {
            Ok(text) => {
                report.files.push(Outcome { view: view.clone(), kind: kind.clone(), result: Ok(text.lines().count()) });
                outputs.insert(view.clone(), text);
            }
            Err(gap) => report.files.push(Outcome { view: view.clone(), kind: kind.clone(), result: Err(gap) }),
        }
    }
    for (view, text) in &lib.jinja {
        outputs.entry(view.clone()).or_insert_with(|| text.clone());
    }
    report.ambient = ambient.clone();
    match context::emit_ambient(&ambient, schema) {
        Ok(code) => contexts.push_str(&code),
        Err(gap) => {
            report.notes.insert(format!("ambient context: {}: {}", gap.category(), gap.detail()));
            contexts.push_str(&context::emit_ambient(&Tree::default(), schema).unwrap_or_default());
        }
    }
    write::write(rust_app, php_app, &outputs, &contexts, &probe, &mut report)?;
    let mut notes = Vec::new();
    report.sends = notify::emit(php_app, rust_app, schema, sigs, &sends, &mut notes)?;
    report.notes.extend(notes);
    Ok(report)
}

fn standalone(lib: &Library, schema: &Schema, sigs: &Sigs, view: &str, facts: &Facts) -> Result<(String, Tree), Gap> {
    let source = lib.source(view).ok_or_else(|| Gap::Unbound(view.to_owned()))?;
    let mut scope = BTreeMap::from([("slot".to_owned(), T::Html), ("attrs".to_owned(), T::Attrs)]);
    for (prop, _) in component::props_of(&source)? {
        scope.insert(Env::var_name(&prop), T::Mixed);
    }
    let closure = convert_root(lib, schema, sigs, &[view.to_owned()], &BTreeMap::new(), &BTreeSet::new(), scope, true, facts)?;
    let text = closure.outputs.get(view).cloned().ok_or_else(|| Gap::Unsupported("no output".into()))?;
    Ok((text, closure.tree))
}

pub fn print(report: &Report) {
    let inv = &report.inventory;
    println!("Templates by kind:");
    for (kind, n) in &inv.kinds {
        println!("  {n:>4}  {kind}");
    }
    println!("Echoes: {} escaped {{{{ }}}}, {} raw {{!! !!}}", inv.echoes.0, inv.echoes.1);
    let top = |map: &BTreeMap<String, usize>, limit: usize| {
        let mut items: Vec<_> = map.iter().collect();
        items.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        items.into_iter().take(limit).map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(", ")
    };
    println!("Directives: {}", top(&inv.directives, 200));
    println!("Helpers and calls: {}", top(&inv.helpers, 80));
    println!("Component tags: {}", top(&inv.components, 80));
    let ok = report.roots.iter().filter(|r| r.result.is_ok()).count();
    println!("\nRoot views: {}, converted {ok}, skipped {}; context structs {}", report.roots.len(), report.roots.len() - ok, report.structs);
    for r in &report.roots {
        match &r.result {
            Ok(lines) => println!("  ok    {} ({}) {lines} Jinja lines", r.view, r.kind),
            Err(gap) => println!("  skip  {} ({}): {}: {}", r.view, r.kind, gap.category(), gap.detail()),
        }
    }
    if !report.sends.is_empty() {
        let ok = report.sends.iter().filter(|s| s.1.is_ok()).count();
        println!("\nNotification senders: {}, filled {ok}, left as no-ops {}", report.sends.len(), report.sends.len() - ok);
        for (name, result) in &report.sends {
            match result {
                Ok(_) => println!("  ok    {name}"),
                Err(gap) => println!("  skip  {name}: {}: {}", gap.category(), gap.detail()),
            }
        }
    }
    let mut by_kind: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for f in &report.files {
        let e = by_kind.entry(&f.kind).or_default();
        if f.result.is_ok() {
            e.0 += 1;
        } else {
            e.1 += 1;
        }
    }
    println!("\nTemplate files by kind (converted / skipped):");
    for (kind, (ok, skipped)) in &by_kind {
        println!("  {kind}: {ok} / {skipped}");
    }
    let mut reasons: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for f in &report.files {
        if let Err(gap) = &f.result {
            reasons.entry(format!("{}: {}", gap.category(), gap.detail())).or_default().push(f.view.clone());
        }
    }
    println!("\nSkipped files by reason:");
    let mut reasons: Vec<_> = reasons.into_iter().collect();
    reasons.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
    for (reason, views) in reasons {
        println!("  {:>3}  {reason}  [{}]", views.len(), views.join(", "));
    }
    if !report.notes.is_empty() {
        println!("\nNotes:");
        for note in &report.notes {
            println!("  - {note}");
        }
    }
}
