mod blade;
mod component;
pub mod check;
mod context;
mod convert;
mod date;
mod discover;
mod expr;
mod helpers;
mod inventory;
mod mail;
mod write;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::Result;

use self::context::{Source, T, Tree};
use self::component::Library;
use self::convert::Converter;
pub use self::discover::discover;
use self::inventory::{Inventory, inventory};
use self::expr::{Env, Sigs};
use self::mail::Data;
use super::lower::Gap;
use super::schema::Schema;
use crate::probe::Probe;

const SUPPORT: &str = include_str!("support.rs.in");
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
}

pub(super) struct Closure {
    pub(super) outputs: BTreeMap<String, String>,
    tree: Tree,
}

pub(super) fn decimal_casts(probe: &Probe) -> BTreeMap<(String, String), i64> {
    let mut out = BTreeMap::new();
    for model in &probe.models {
        for (column, cast) in &model.casts {
            if let Some(places) = cast.strip_prefix("decimal:").and_then(|p| p.parse().ok()) {
                out.insert((model.short.clone(), column.clone()), places);
            }
        }
    }
    out
}

pub(super) fn convert_root(
    lib: &Library,
    schema: &Schema,
    sigs: &Sigs,
    views: &[String],
    roots: &BTreeMap<String, T>,
    fixed: &BTreeMap<String, String>,
    scope: BTreeMap<String, T>,
    mixed: bool,
    decimals: &BTreeMap<(String, String), i64>,
) -> Result<Closure, Gap> {
    let mut tree = Tree::default();
    for (name, ty) in roots {
        tree.root(name, ty.clone());
    }
    for (name, value) in fixed {
        let id = tree.add(None, name, Source::Fixed(value.clone()), T::ViewName);
        let _ = id;
    }
    let mut helpers = BTreeSet::new();
    let env = Env { schema, sigs, tree: &mut tree, scopes: vec![scope], helpers: &mut helpers, mixed_vars: mixed, decimals };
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
    let decimals = decimal_casts(&probe);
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
    let accept = |closure: Closure, root: &str, kind: &str, report: &mut Report, outputs: &mut BTreeMap<String, String>, contexts: &mut String, emit_context: bool| {
        if emit_context {
            match context::emit(root, &closure.tree, schema) {
                Ok(emitted) => {
                    contexts.push_str(&emitted.code);
                    contexts.push('\n');
                    report.structs += emitted.structs;
                }
                Err(gap) => {
                    report.roots.push(Outcome { view: root.to_owned(), kind: kind.to_owned(), result: Err(gap) });
                    return;
                }
            }
        }
        let lines = closure.outputs.values().map(|t| t.lines().count()).sum();
        for (view, text) in closure.outputs {
            outputs.insert(view, text);
        }
        report.roots.push(Outcome { view: root.to_owned(), kind: kind.to_owned(), result: Ok(lines) });
    };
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
        let fixed = BTreeMap::from([("body".to_owned(), format!("notifications.{}.body", n.key))]);
        let mut views = vec!["components.mail.base".to_owned()];
        views.extend(n.parts.keys().map(|part| format!("notifications.{}.{part}", n.key)));
        match convert_root(lib, schema, sigs, &views, &roots, &fixed, BTreeMap::new(), false, &decimals) {
            Ok(closure) => accept(closure, &root, "mail", &mut report, &mut outputs, &mut contexts, true),
            Err(gap) => report.roots.push(Outcome { view: root, kind: "mail".into(), result: Err(gap) }),
        }
    }
    for (view, kind) in &found.kinds {
        if !matches!(kind.as_str(), "page" | "layout" | "extension view") || view.starts_with("notifications.") {
            continue;
        }
        match convert_root(lib, schema, sigs, std::slice::from_ref(view), &BTreeMap::new(), &BTreeMap::new(), BTreeMap::new(), false, &decimals) {
            Ok(closure) => accept(closure, view, kind, &mut report, &mut outputs, &mut contexts, true),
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
        let result = if kind == "anonymous component" || kind == "mail" {
            standalone(lib, schema, sigs, view, &decimals)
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
    write::write(rust_app, php_app, &outputs, &contexts, &probe, &mut report)?;
    Ok(report)
}

fn standalone(lib: &Library, schema: &Schema, sigs: &Sigs, view: &str, decimals: &BTreeMap<(String, String), i64>) -> Result<String, Gap> {
    let source = lib.source(view).ok_or_else(|| Gap::Unbound(view.to_owned()))?;
    let mut scope = BTreeMap::from([("slot".to_owned(), T::Html), ("attrs".to_owned(), T::Attrs)]);
    for (prop, _) in component::props_of(&source)? {
        scope.insert(Env::var_name(&prop), T::Mixed);
    }
    let closure = convert_root(lib, schema, sigs, &[view.to_owned()], &BTreeMap::new(), &BTreeMap::new(), scope, true, decimals)?;
    closure.outputs.get(view).cloned().ok_or_else(|| Gap::Unsupported("no output".into()))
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
