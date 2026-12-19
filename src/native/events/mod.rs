mod bind;
mod hooks;
mod jobs;
mod listeners;
mod passes;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use anyhow::Result;

use super::Report;
use super::ast::{self, Arg, Body, Class, Expr, Stmt};
use super::lower::{Gap, Receiver, Signature};
use super::schema::{ModelInfo, Schema};
use super::ty::Ty;
use crate::naming::{ident, snake};

pub use bind::intercept;
pub use hooks::hooks;
pub use passes::{EACH_SOURCE, closed_sets, degrade, map_expr, map_stmts, rename_reads, rewrite, without_arms};

const MODEL_EVENTS: &[(&str, &str)] = &[("created", "Created"), ("updated", "Updated"), ("deleted", "Deleted")];

const OBSERVER_METHODS: &[&str] = &[
    "retrieved",
    "creating",
    "created",
    "updating",
    "updated",
    "saving",
    "saved",
    "deleting",
    "deleted",
    "restoring",
    "restored",
    "forceDeleting",
    "forceDeleted",
];

const SENDERS: &[&str] = &["NotificationHelper", "Mail", "Notification"];

pub const FIELDS: &str = "__fields";
pub const LOGOUT: &str = "Illuminate\\Auth\\Events\\Logout";
pub const WITH_REQUEST: &str = "_with_request";

#[derive(Debug, Clone)]
struct Field {
    php: String,
    ty: Result<Ty, String>,
    default: Option<Expr>,
}

#[derive(Debug, Clone)]
struct EventClass {
    fqcn: String,
    key: String,
    group: String,
    fields: Vec<Field>,
    simple: bool,
    lines: usize,
}

#[derive(Debug, Clone, PartialEq)]
enum Binding {
    Model(&'static str, String),
    Saved(String),
    Hook(String, String),
    Struct,
}

struct Observer {
    model: String,
    class: Class,
}

struct Listener {
    class: Class,
    queued: bool,
    triggers: Vec<String>,
}

struct Job {
    key: String,
    group: String,
    class: Class,
    fields: Vec<Field>,
    lines: usize,
}

#[derive(Default)]
pub struct Inventory {
    events: BTreeMap<String, EventClass>,
    bindings: BTreeMap<String, Binding>,
    observers: Vec<Observer>,
    listeners: Vec<Listener>,
    jobs: Vec<Job>,
    external: Vec<(String, String)>,
    transient: BTreeMap<String, BTreeMap<String, Expr>>,
    dispatches: BTreeMap<String, (String, String)>,
    auth_events: BTreeSet<String>,
}

pub fn load(php_app: &Path, schema: &Schema) -> Inventory {
    let mut inv = Inventory::default();
    for (path, source, class) in php_files(&php_app.join("app/Events")) {
        let fqcn = format!("{}\\{}", class.namespace, class.name);
        let group = class.namespace.strip_prefix("App\\Events").unwrap_or_default().trim_start_matches('\\').replace('\\', "");
        let key = format!("{group}{}", class.name);
        let simple = class.methods.iter().find(|m| m.name == "__construct").is_none_or(|m| m.body.is_empty());
        let fields = promoted(&source, &class, schema);
        let lines = code_lines(&source);
        let _ = path;
        inv.events.insert(fqcn.clone(), EventClass { fqcn, key, group, fields, simple, lines });
    }
    for (_, source, class) in php_files(&php_app.join("app/Models")) {
        let Some(observer) = observed_by(&source) else { continue };
        let fqcn = resolve(&observer, &class);
        let file = php_app.join("app").join(fqcn.trim_start_matches("App\\").replace('\\', "/")).with_extension("php");
        let Ok(source) = std::fs::read_to_string(&file) else { continue };
        let Some(observer) = ast::parse_class(&source) else { continue };
        inv.observers.push(Observer { model: class.name.clone(), class: observer });
    }
    for (_, source, class) in php_files(&php_app.join("app/Listeners")) {
        let Some(handle) = class.methods.iter().find(|m| m.name == "handle") else { continue };
        let triggers = handle
            .params
            .first()
            .and_then(|p| p.ty.clone())
            .map(|t| t.split('|').map(|t| resolve(t.trim(), &class)).collect())
            .unwrap_or_default();
        let queued = regex::Regex::new(r"implements\s+[\w\\, ]*ShouldQueue").is_ok_and(|r| r.is_match(&source));
        inv.listeners.push(Listener { class, queued, triggers });
    }
    for (_, _, class) in php_files(&php_app.join("app/Actions/Auth")) {
        for method in &class.methods {
            super::extensions::walk_exprs(&method.body, &mut |e| match e {
                Expr::Call(f, args) if f == "event" => {
                    if let [Arg { value: Expr::New(event, _), .. }] = args.as_slice() {
                        inv.auth_events.insert(resolve(event, &class));
                    }
                }
                Expr::Static(c, m, a) if c.rsplit('\\').next() == Some("Auth") && m == "logout" && a.is_empty() => {
                    inv.auth_events.insert(LOGOUT.to_owned());
                }
                _ => {}
            });
        }
    }
    for (_, source, class) in php_files(&php_app.join("app/Jobs")) {
        let group = class.namespace.strip_prefix("App\\Jobs").unwrap_or_default().trim_start_matches('\\').replace('\\', "");
        let fields = promoted(&source, &class, schema);
        let lines = code_lines(&source);
        inv.jobs.push(Job { key: class.name.clone(), group, class, fields, lines });
    }
    for (path, source, class) in php_files(&php_app.join("extensions")) {
        if path.components().any(|c| c.as_os_str() == "Listeners") && source.contains("function handle(") {
            inv.external.push((class.name.clone(), path.strip_prefix(php_app).unwrap_or(&path).display().to_string()));
        }
    }
    for (_, _, class) in php_files(&php_app.join("app/Models")) {
        let Some(info) = schema.model(&class.name) else { continue };
        for (prop, _, default) in &class.props {
            if prop == "dispatchesEvents"
                && let Some(Expr::Array(items)) = default
            {
                for (k, v) in items {
                    if let (Some(Expr::Str(when)), Expr::ClassConst(event, _)) = (k, v) {
                        inv.dispatches.insert(resolve(event, &class), (class.name.clone(), when.clone()));
                    }
                }
            }
        }
        for (prop, ty, default) in &class.props {
            if let (Some(_), Some(value @ (Expr::Bool(_) | Expr::Int(_) | Expr::Str(_)))) = (ty, default)
                && info.field(prop).is_none()
            {
                inv.transient.entry(class.name.clone()).or_default().insert(prop.clone(), value.clone());
            }
        }
    }
    bind_events(&mut inv);
    split_saved(&mut inv);
    inv
}

fn split_saved(inv: &mut Inventory) {
    let saved: Vec<(String, String)> = inv
        .bindings
        .iter()
        .filter_map(|(fqcn, b)| if let Binding::Saved(model) = b { Some((fqcn.clone(), model.clone())) } else { None })
        .collect();
    for (fqcn, model) in saved {
        for kind in ["Created", "Updated"] {
            let key = format!("{fqcn}#{kind}");
            if let Some(event) = inv.events.get(&fqcn).cloned() {
                inv.events.insert(key.clone(), EventClass { fqcn: key.clone(), key: format!("{}{kind}", event.key), ..event });
            }
            inv.bindings.insert(key, Binding::Model(kind, model.clone()));
        }
        for listener in &mut inv.listeners {
            if listener.triggers.contains(&fqcn) {
                listener.triggers.retain(|t| *t != fqcn);
                listener.triggers.push(format!("{fqcn}#Created"));
                listener.triggers.push(format!("{fqcn}#Updated"));
            }
        }
    }
}

pub fn morph_writes(php_app: &Path) -> BTreeMap<String, Vec<String>> {
    let patterns = [
        r#"'(\w+)_type'\s*(?:=>|,)\s*\\?([\w\\]+)::class"#,
        r#"'(\w+)_type'\s*(?:=>|,)\s*'(App\\{1,2}Models\\{1,2}\w+)'"#,
        r#"'(\w+)_type'\)\s*,\s*\[([^\]]*)\]"#,
    ];
    let res: Vec<regex::Regex> = patterns.iter().filter_map(|p| regex::Regex::new(p).ok()).collect();
    let class_re = regex::Regex::new(r"\\?([\w\\]+)::class").expect("regex");
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for dir in ["app", "extensions"] {
        for (_, source, class) in php_files(&php_app.join(dir)) {
            for (i, re) in res.iter().enumerate() {
                for c in re.captures_iter(&source) {
                    let names: Vec<String> = match i {
                        2 => class_re.captures_iter(&c[2]).map(|m| m[1].to_owned()).collect(),
                        1 => vec![c[2].replace("\\\\", "\\")],
                        _ => vec![c[2].to_owned()],
                    };
                    for name in names {
                        let fqcn = if name.starts_with("App\\") { name } else { resolve(&name, &class) };
                        let entry = out.entry(c[1].to_owned()).or_default();
                        if !entry.contains(&fqcn) {
                            entry.push(fqcn);
                        }
                    }
                }
            }
        }
    }
    out
}

fn code_lines(source: &str) -> usize {
    source
        .lines()
        .map(str::trim)
        .filter(|l| {
            !l.is_empty()
                && !l.starts_with("//")
                && !l.starts_with('*')
                && !l.starts_with("/*")
                && !l.starts_with("use ")
                && !l.starts_with("namespace ")
                && !l.starts_with("<?php")
        })
        .count()
}

fn php_files(dir: &Path) -> Vec<(std::path::PathBuf, String, Class)> {
    let mut out = Vec::new();
    for entry in walkdir::WalkDir::new(dir).sort_by_file_name().into_iter().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "php") {
            continue;
        }
        let Ok(source) = std::fs::read_to_string(path) else { continue };
        let Some(class) = ast::parse_class(&source) else { continue };
        if class.name.is_empty() {
            continue;
        }
        out.push((path.to_path_buf(), source, class));
    }
    out
}

fn observed_by(source: &str) -> Option<String> {
    let re = regex::Regex::new(r"#\[ObservedBy\(\[?\s*([\w\\]+)::class").ok()?;
    re.captures(source).map(|c| c[1].to_owned())
}

fn resolve(name: &str, class: &Class) -> String {
    let name = name.trim_start_matches('?');
    if let Some(full) = name.strip_prefix('\\') {
        return full.to_owned();
    }
    let (first, rest) = match name.split_once('\\') {
        Some((a, b)) => (a, Some(b)),
        None => (name, None),
    };
    if let Some((_, fqcn)) = class.uses.iter().find(|(alias, _)| alias == first) {
        return match rest {
            Some(rest) => format!("{fqcn}\\{rest}"),
            None => fqcn.clone(),
        };
    }
    format!("{}\\{name}", class.namespace)
}

fn promoted(source: &str, class: &Class, schema: &Schema) -> Vec<Field> {
    let Some(start) = source.find("function __construct(") else { return Vec::new() };
    let rest = &source[start + "function __construct(".len()..];
    let Some(end) = rest.find(')') else { return Vec::new() };
    let param = regex::Regex::new(r"^\s*(?:public|protected|private)\s+(?:readonly\s+)?(?:(\??[\w\\]+)\s+)?\$(\w+)(?:\s*=\s*(.+?))?\s*$")
        .expect("regex");
    let mut out = Vec::new();
    for part in rest[..end].split(',').filter(|p| !p.trim().is_empty()) {
        let Some(c) = param.captures(part) else {
            out.push(Field { php: part.trim().to_owned(), ty: Err("constructor parameter that is not promoted".into()), default: None });
            continue;
        };
        let default = c.get(3).map(|d| match d.as_str().trim() {
            "true" => Expr::Bool(true),
            "false" => Expr::Bool(false),
            "null" => Expr::Null,
            other => other.parse().map(Expr::Int).unwrap_or_else(|_| Expr::Unsupported(other.to_owned())),
        });
        let ty = match (c.get(1).map(|t| t.as_str()), &default) {
            (Some(t), _) => field_ty(t, class, schema),
            (None, Some(Expr::Bool(_))) => Ok(Ty::Bool),
            (None, Some(Expr::Int(_))) => Ok(Ty::Int("i64")),
            (None, _) => Err(format!("${} has no declared type", &c[2])),
        };
        out.push(Field { php: c[2].to_owned(), ty, default });
    }
    out
}

fn field_ty(declared: &str, class: &Class, schema: &Schema) -> Result<Ty, String> {
    if let Some(inner) = declared.strip_prefix('?') {
        return field_ty(inner, class, schema).map(|t| Ty::Opt(Box::new(t)));
    }
    match declared {
        "bool" => return Ok(Ty::Bool),
        "int" => return Ok(Ty::Int("i64")),
        "string" => return Ok(Ty::Str),
        "float" => return Ok(Ty::Float),
        _ => {}
    }
    let fqcn = resolve(declared, class);
    match schema.by_fqcn.get(&fqcn).and_then(|k| schema.model(k)) {
        Some(info) if info.is_model => Ok(Ty::Model(info.name.clone())),
        _ => Err(format!("field type {declared}")),
    }
}

fn dispatched(stmt: &Stmt, class: &Class) -> Option<(String, Vec<Arg>)> {
    let Stmt::Expr(Expr::Call(f, args)) = stmt else { return None };
    let [Arg { value: Expr::New(event, args), .. }] = args.as_slice() else { return None };
    (f == "event").then(|| (resolve(event, class), args.clone()))
}

fn bind_events(inv: &mut Inventory) {
    let mut sites: BTreeMap<String, Vec<(String, String, String)>> = BTreeMap::new();
    for observer in &inv.observers {
        for method in &observer.class.methods {
            let param = method.params.first().map(|p| p.name.clone()).unwrap_or_default();
            for stmt in all_stmts(&method.body) {
                if let Some((event, args)) = dispatched(stmt, &observer.class)
                    && matches!(args.as_slice(), [Arg { value: Expr::Var(v), .. }] if *v == param)
                {
                    sites.entry(event).or_default().push((observer.model.clone(), method.name.clone(), String::new()));
                } else if let Some((event, _)) = dispatched(stmt, &observer.class) {
                    sites.entry(event).or_default().push((observer.model.clone(), method.name.clone(), "args".into()));
                }
            }
        }
    }
    for (fqcn, event) in &inv.events {
        if let Some((model, when)) = inv.dispatches.get(fqcn) {
            let binding = match MODEL_EVENTS.iter().find(|(m, _)| m == when) {
                Some((_, kind)) => Binding::Model(kind, model.clone()),
                None if when == "saved" => Binding::Saved(model.clone()),
                None => Binding::Hook(when.clone(), model.clone()),
            };
            inv.bindings.insert(fqcn.clone(), binding);
            continue;
        }
        let binding = match sites.get(fqcn).map(Vec::as_slice) {
            Some([(model, method, extra)]) if extra.is_empty() && event.simple && event.fields.len() == 1 => {
                match MODEL_EVENTS.iter().find(|(m, _)| m == method) {
                    Some((_, kind)) => Binding::Model(kind, model.clone()),
                    None => Binding::Hook(method.clone(), model.clone()),
                }
            }
            Some(list) if list.iter().all(|(_, m, _)| !MODEL_EVENTS.iter().any(|(e, _)| e == m)) && !list.is_empty() => {
                Binding::Hook(list[0].1.clone(), list[0].0.clone())
            }
            _ => Binding::Struct,
        };
        inv.bindings.insert(fqcn.clone(), binding);
    }
}

fn all_stmts(body: &[Stmt]) -> Vec<&Stmt> {
    let mut out = Vec::new();
    for stmt in body {
        out.push(stmt);
        match stmt {
            Stmt::If(arms, otherwise) => {
                for (_, b) in arms {
                    out.extend(all_stmts(b));
                }
                if let Some(b) = otherwise {
                    out.extend(all_stmts(b));
                }
            }
            Stmt::Foreach(_, _, _, b) => out.extend(all_stmts(b)),
            Stmt::While(_, b) => out.extend(all_stmts(b)),
            Stmt::Try(b, catches) => {
                out.extend(all_stmts(b));
                for (_, _, b) in catches {
                    out.extend(all_stmts(b));
                }
            }
            Stmt::Expr(Expr::Method(recv, _, _)) => {
                if let Expr::Call(f, args) = &**recv
                    && f == "dispatch"
                    && let [Arg { value: Expr::Closure(c), .. }] = args.as_slice()
                    && let Body::Block(b) = &c.body
                {
                    out.extend(all_stmts(b));
                }
            }
            _ => {}
        }
    }
    out
}

fn struct_event(event: &EventClass) -> bool {
    event.simple && event.fields.iter().all(|f| f.ty.is_ok())
}

pub fn register(schema: &mut Schema, inv: &Inventory) -> BTreeMap<String, Signature> {
    let mut seed = BTreeMap::new();
    let mut units: Vec<(&str, String, &[Field])> = Vec::new();
    for event in inv.events.values() {
        if inv.bindings.get(&event.fqcn) == Some(&Binding::Struct) && struct_event(event) {
            units.push((&event.fqcn, event.key.clone(), &event.fields));
        }
    }
    let job_fqcns: Vec<String> = inv.jobs.iter().map(|j| format!("{}\\{}", j.class.namespace, j.class.name)).collect();
    for (job, fqcn) in inv.jobs.iter().zip(&job_fqcns) {
        if job.fields.iter().all(|f| f.ty.is_ok()) {
            units.push((fqcn, job.key.clone(), &job.fields));
        }
    }
    for (fqcn, key, fields) in units {
        let dir = if fqcn.starts_with("App\\Jobs") { "app/Jobs" } else { "app/Events" };
        let mut info = ModelInfo { name: key.clone(), dir: dir.into(), plain: true, ..Default::default() };
        for f in fields {
            info.fields.insert(f.php.clone(), (ident(&snake(&f.php)), f.ty.clone().expect("typed")));
        }
        schema.models.insert(key.clone(), info);
        schema.by_fqcn.insert(fqcn.to_owned(), key.clone());
        seed.insert(
            format!("{key}::{FIELDS}"),
            Signature {
                name: key.clone(),
                is_async: false,
                receiver: Receiver::None,
                params: fields.iter().map(|f| (ident(&snake(&f.php)), f.ty.clone().expect("typed"))).collect(),
                php_params: fields.iter().map(|f| f.php.clone()).collect(),
                defaults: fields.iter().map(|f| f.default.clone()).collect(),
                owned: fields.iter().map(|_| true).collect(),
                nonnull: Vec::new(),
                ambient: false,
                ambient_request: false,
                ambient_session: false,
                fallible: false,
                ret: Ty::Unit,
            },
        );
    }
    seed
}

pub fn emit(
    schema: &Schema,
    inv: &Inventory,
    signatures: &BTreeMap<String, Signature>,
    rust_app: &Path,
    report: &mut Report,
) -> Result<()> {
    let mut queued_events = BTreeSet::new();
    let mut items = listeners::listeners(schema, inv, signatures, &mut queued_events);
    items.extend(listeners::observers(schema, inv, signatures, report));
    let jobs = jobs::jobs(schema, inv, signatures);
    let mut files: BTreeMap<(String, String), (Vec<String>, BTreeSet<String>)> = BTreeMap::new();
    for item in items.into_iter().chain(jobs) {
        report.total += 1;
        *report.dir_totals.entry(item.dir.into()).or_default() += 1;
        report.dirs.insert(item.unit.clone(), item.dir.into());
        for (part, gap) in &item.parts {
            report.skipped.push((item.unit.clone(), format!("{} {part}", item.method), gap.clone()));
        }
        for send in &item.sends {
            report.skipped.push((
                item.unit.clone(),
                format!("{} send {send}", item.method),
                Gap::Unsupported("mail and notification rendering waits for the template milestone; the call goes to a no-op seam in crate::notifications".into()),
            ));
        }
        match item.code {
            Ok((code, uses)) => {
                let code = super::rustfmt_item(&code, rust_app);
                report.emitted.push((item.unit.clone(), item.method.clone(), item.php_lines, code.lines().count()));
                let module = if item.dir == "app/Jobs" { "jobs" } else { "listeners" };
                let entry = files.entry((module.into(), item.file.clone())).or_default();
                entry.0.push(code);
                entry.1.extend(uses);
            }
            Err(gap) => report.skipped.push((item.unit, item.method, gap)),
        }
    }
    if files.values().any(|(codes, _)| codes.iter().any(|c| c.contains("let auth_user"))) {
        report.notes.insert("listeners and jobs that reach Auth::user() run with no signed-in user (auth_user = None), as PHP does on a queue worker".into());
    }
    emit_events(schema, inv, &queued_events, rust_app, report, &mut files)?;
    write_seams(rust_app)?;
    for module in ["events", "listeners", "jobs"] {
        let dir = rust_app.join("src").join(module);
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
        let mine: Vec<_> = files.iter().filter(|((m, _), _)| m == module).collect();
        std::fs::create_dir_all(&dir)?;
        let mut mods = String::new();
        let mut exports = String::new();
        for ((_, file), (codes, uses)) in mine {
            let mut head = String::new();
            let body = codes.join("\n\n");
            for u in uses {
                let name = u.rsplit("::").next().unwrap_or(u);
                if u.ends_with(" as _") || regex::Regex::new(&format!(r"\b{}\b", regex::escape(name))).is_ok_and(|r| r.is_match(&body)) {
                    let _ = writeln!(head, "use {u};");
                }
            }
            std::fs::write(dir.join(format!("{file}.rs")), format!("{head}\n{}\n", codes.join("\n\n")))?;
            let _ = writeln!(mods, "mod {file};");
            let _ = writeln!(exports, "pub use {file}::*;");
        }
        std::fs::write(dir.join("mod.rs"), format!("{mods}\n{exports}"))?;
        super::add_module(rust_app, module)?;
    }
    for (name, path) in &inv.external {
        report.skipped.push((
            name.clone(),
            "handle".into(),
            Gap::Unsupported(format!("{path}: listener registered by an Others extension's boot(); Others extensions are not translated")),
        ));
        report.dirs.insert(name.clone(), "extensions/Others".into());
        *report.dir_totals.entry("extensions/Others".into()).or_default() += 1;
        report.total += 1;
    }
    Ok(())
}

struct Item {
    unit: String,
    method: String,
    dir: &'static str,
    php_lines: usize,
    file: String,
    code: Result<(String, BTreeSet<String>), Gap>,
    sends: Vec<String>,
    parts: Vec<(String, Gap)>,
}

fn unit_info(schema: &Schema, class: &Class, dir: &str) -> ModelInfo {
    ModelInfo {
        name: class.name.clone(),
        dir: dir.into(),
        plain: true,
        aliases: super::classes::aliases(class, schema),
        ..Default::default()
    }
}

fn write_seams(rust_app: &Path) -> Result<()> {
    let seams = bind::SEAMS.with(|s| s.take());
    let mut code = String::new();
    for (name, params) in &seams {
        let mut names = BTreeSet::new();
        let args: Vec<String> = params
            .iter()
            .enumerate()
            .map(|(i, ty)| {
                let base = ty.rsplit("::").next().unwrap_or(ty).trim_end_matches('>').trim_start_matches('&');
                let base = format!("_{}", snake(base.trim_start_matches("Option<&")));
                let arg = if names.insert(base.clone()) { base } else { format!("{base}_{i}") };
                format!("{arg}: {ty}")
            })
            .collect();
        let _ = write!(code, "pub async fn {name}({}) -> laravel::Result<()> {{\n    Ok(())\n}}\n\n", args.join(", "));
    }
    let file = rust_app.join("src/notifications.rs");
    let existing = std::fs::read_to_string(&file).unwrap_or_default();
    let filled = existing.contains("crate::views::notify::send") && seams.iter().all(|(name, _)| existing.contains(&format!("pub async fn {name}(")));
    if !filled {
        std::fs::write(file, super::rustfmt_source(&code, rust_app).unwrap_or(code))?;
    }
    super::add_module(rust_app, "notifications")
}

fn emit_events(
    schema: &Schema,
    inv: &Inventory,
    queued: &BTreeSet<String>,
    rust_app: &Path,
    report: &mut Report,
    files: &mut BTreeMap<(String, String), (Vec<String>, BTreeSet<String>)>,
) -> Result<()> {
    for event in inv.events.values().filter(|e| !e.fqcn.contains('#')) {
        report.total += 1;
        *report.dir_totals.entry("app/Events".into()).or_default() += 1;
        report.dirs.insert(event.key.clone(), "app/Events".into());
        match inv.bindings.get(&event.fqcn) {
            Some(Binding::Model(kind, model)) => {
                report.hooks.push((
                    event.key.clone(),
                    "event".into(),
                    format!("bound to laravel::model::{kind}<{model}>, so no struct is emitted"),
                ));
                continue;
            }
            Some(Binding::Hook(hook, model)) => {
                report.hooks.push((event.key.clone(), "event".into(), format!("raised in {model}'s {hook}() hook; its listeners run inside laravel-rust's {hook} hook")));
                continue;
            }
            Some(Binding::Saved(model)) => {
                report.hooks.push((
                    event.key.clone(),
                    "event".into(),
                    format!("bound to laravel::model::Created<{model}> and Updated<{model}>; its constructor's config refresh is the crate::settings cache flush"),
                ));
                continue;
            }
            _ => {}
        }
        if !struct_event(event) {
            let reason = if !event.simple {
                "constructor runs code".to_owned()
            } else {
                event.fields.iter().filter_map(|f| f.ty.clone().err()).collect::<Vec<_>>().join(", ")
            };
            report.skipped.push((event.key.clone(), "event".into(), Gap::Untyped(reason)));
            continue;
        }
        let path = schema.path(&event.key);
        let derive = if queued.contains(&path) { "laravel::event::Event, laravel::queue::Queueable" } else { "laravel::event::Event" };
        let mut code = format!("#[derive({derive})]\npub struct {} {{\n", event.key);
        let mut uses = BTreeSet::new();
        for f in &event.fields {
            let ty = f.ty.clone().expect("typed");
            if let Ty::Model(m) = &ty {
                uses.insert(schema.path(m));
            }
            let _ = writeln!(code, "    pub {}: {ty},", ident(&snake(&f.php)));
        }
        code.push('}');
        let code = super::rustfmt_item(&code, rust_app);
        report.emitted.push((event.key.clone(), "event".into(), event.lines, code.lines().count()));
        let entry = files.entry(("events".into(), snake(&event.group))).or_default();
        entry.0.push(code);
        entry.1.extend(uses);
    }
    Ok(())
}
