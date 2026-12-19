mod ast;
mod auth;
mod bind;
mod cart;
mod classes;
mod clock;
pub mod dialect;
pub mod diff;
mod events;
pub mod expect;
pub mod ext_check;
mod extensions;
pub mod filament;
pub mod http;
pub mod livewire;
mod lower;
mod pricing;
mod schema;
pub mod session;
mod traits;
mod ty;
pub mod views;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result};

use self::ast::{Arg, Body, Class, Expr, Method, Stmt};
use self::lower::{Ctx, Gap, ParamInfo, Receiver, Signature, indent, method_name};
use self::schema::{ModelInfo, Schema};
use self::ty::Ty;
use crate::migrations;
use crate::models_gen;
use crate::naming::{ident, rust_string, snake};
use crate::probe::Probe;

#[derive(Debug, Default)]
pub struct Report {
    pub models: usize,
    pub total: usize,
    pub relations: usize,
    pub emitted: Vec<(String, String, usize, usize)>,
    pub skipped: Vec<(String, String, Gap)>,
    pub consts: usize,
    pub enums: usize,
    pub hooks: Vec<(String, String, String)>,
    pub signatures: BTreeMap<(String, String), (Signature, Option<String>)>,
    pub schema: Schema,
    pub dirs: BTreeMap<String, String>,
    pub dir_totals: BTreeMap<String, usize>,
    pub notes: BTreeSet<String>,
}

enum Kind {
    Relation,
    Hook,
    Accessor(String),
    Plain,
}

struct Emitted {
    code: String,
    php_lines: usize,
}

pub fn run(php_app: &Path, rust_app: &Path) -> Result<Report> {
    crate::php_time::apply(php_app, rust_app)?;
    let saved = rust_app.join(".lararust/probe.json");
    let mut probe: Probe = if saved.exists() {
        serde_json::from_str(&std::fs::read_to_string(&saved)?).context("reading probe.json")?
    } else {
        Probe::run(
            php_app,
            &std::env::temp_dir().join(format!("lararust-native-{}.sqlite", std::process::id())),
        )?
    };
    let tables = migrations::replay(&migrations::load_all(php_app)?);
    crate::morphs::set_written_parents(events::morph_writes(php_app));
    let (enums, enum_methods) = load_enums(php_app);
    for model in &mut probe.models {
        model.authenticatable &= tables.get(&model.table).is_some_and(|t| t.column("remember_token").is_some());
        for cast in model.casts.values_mut() {
            if let Some(name) = cast.strip_prefix("App\\Enums\\")
                && enums.contains_key(name)
            {
                *cast = format!("crate::enums::{name}");
            }
        }
    }
    let mut schema = Schema::build(&probe, &tables);
    schema.enums = enums;
    schema.classes = app_classes(php_app);
    schema.settings = setting_definitions(php_app);
    write_settings(&schema, rust_app)?;
    clock::write(php_app, rust_app, rust_app.join("src/settings.rs").exists())?;
    let tables_code = config_tables(php_app, &mut schema);
    write_support(rust_app, &tables_code)?;
    views::write::write_lang(php_app, rust_app)?;
    let mut report = Report::default();
    write_enums(&schema, rust_app, &mut report)?;
    *report.dir_totals.entry("app/Enums".into()).or_default() += 0;
    let _ = &enum_methods;
    let closed = events::closed_sets(&tables);
    let mut classes = BTreeMap::new();
    for model in &probe.models {
        if !schema.models.contains_key(&model.short) {
            continue;
        }
        let path = php_app.join("app/Models").join(format!("{}.php", model.short));
        let Ok(source) = std::fs::read_to_string(&path) else { continue };
        if let Some(class) = ast::parse_class(&source).map(|c| events::rewrite(pricing::rewrite(cart::guards::hoist(traits::merge(php_app, c))), &closed)) {
            if let Some(info) = schema.models.get_mut(&model.short) {
                declare(info, &class);
                pricing::model_defaults(info, &class);
                for c in &class.consts {
                    if let Some(value) = const_value(&c.value) {
                        info.consts.insert(c.name.clone(), value);
                    }
                }
            }
            classes.insert(model.short.clone(), class);
        }
    }
    let shapes = cart::json::infer(php_app, &schema);
    cart::json::register(&mut schema, &shapes);
    cart::json::remember(&shapes);
    let taken: BTreeSet<String> = schema.models.keys().chain(schema.enums.keys()).cloned().collect();
    let apps: Vec<_> = classes::load(php_app, &taken)
        .into_iter()
        .map(|mut app| {
            app.class = cart::guards::rewrite(app.class);
            app
        })
        .collect();
    let (apps, bases) = extensions::split_bases(apps);
    let mut exts = extensions::load(php_app);
    extensions::register(&mut schema, &exts, &probe.routes, php_app);
    let inventory = events::load(php_app, &schema);
    let event_seed = events::register(&mut schema, &inventory);
    for app in &apps {
        schema.by_fqcn.insert(app.fqcn.clone(), app.key.clone());
        schema.models.insert(
            app.key.clone(),
            ModelInfo {
                name: app.key.clone(),
                key: String::new(),
                dir: app.dir.clone(),
                enum_unit: app.class.is_enum,
                ..Default::default()
            },
        );
    }
    pricing::specialize(&schema, &mut classes);
    for (short, class) in &classes {
        let aliases = classes::aliases(class, &schema);
        if let Some(info) = schema.models.get_mut(short) {
            info.aliases = aliases;
        }
    }
    for (short, class) in &classes {
        if let Some(info) = schema.model(short) {
            let hints = classes::param_hints(&schema, info, class);
            if let Some(info) = schema.models.get_mut(short) {
                info.param_hints = hints;
            }
        }
    }
    for app in &apps {
        let aliases = classes::aliases(&app.class, &schema);
        if let Some(info) = schema.models.get_mut(&app.key) {
            info.aliases = aliases;
            declare(info, &app.class);
            for c in &app.class.consts {
                if let Some(value) = const_value(&c.value) {
                    info.consts.insert(c.name.clone(), value);
                }
            }
        }
    }
    let mut sites = Vec::new();
    for (short, class) in &classes {
        if let Some(info) = schema.model(short) {
            classes::call_sites(short, class, &info.aliases, &mut sites);
        }
    }
    for app in &apps {
        if let Some(info) = schema.model(&app.key) {
            classes::call_sites(&app.key, &app.class, &info.aliases, &mut sites);
        }
    }
    let mut class_plans = Vec::new();
    for app in &apps {
        let base = schema.models[&app.key].clone();
        let mut plan = classes::infer(&schema, app, base, &sites);
        for (prop, _, default) in &app.class.props {
            if let Some(default) = default {
                plan.info.defaults.insert(prop.clone(), default.clone());
            }
        }
        for (name, fields) in &plan.structs {
            let mut info = ModelInfo { name: name.clone(), dir: app.dir.clone(), plain: true, ..Default::default() };
            for (php, rust, ty) in fields {
                info.fields.insert(php.clone(), (rust.clone(), ty.clone()));
            }
            schema.models.insert(name.clone(), info);
        }
        report.notes.extend(plan.notes.iter().cloned());
        schema.models.insert(app.key.clone(), plan.info.clone());
        let hints = classes::param_hints(&schema, &plan.info, &app.class);
        plan.info.param_hints = hints.clone();
        if let Some(info) = schema.models.get_mut(&app.key) {
            info.param_hints = hints;
        }
        class_plans.push((app, plan, events::rewrite(synthetic(&app.class), &closed)));
    }
    let helper_plan = extensions::adjust(&mut schema, &mut class_plans);
    let prepared = extensions::prepare_all(&mut schema, &mut exts);
    let schema = schema;
    let mut plans = Vec::new();
    for model in &probe.models {
        let (Some(class), Some(info)) = (classes.get(&model.short), schema.model(&model.short)) else {
            continue;
        };
        report.models += 1;
        let (pending, hooks) = plan_unit(&schema, info, class, &mut report);
        plans.push((model, info, class, pending, hooks));
    }
    let mut class_units = Vec::new();
    for (app, plan, class) in &class_plans {
        let info = schema.model(&app.key).expect("inserted");
        let mut pending: Pending<'_> = Vec::new();
        for method in &class.methods {
            report.total += 1;
            *report.dir_totals.entry(app.dir.clone()).or_default() += 1;
            report.dirs.insert(info.name.clone(), app.dir.clone());
            if let Some(gap) = &plan.blocked {
                report.skipped.push((info.name.clone(), method.name.clone(), gap.clone()));
                continue;
            }
            match classify(info, method) {
                Kind::Accessor(attr) => pending.push((method, Some(attr))),
                _ => pending.push((method, None)),
            }
        }
        class_units.push((*app, plan, class, info, pending));
    }
    let mut units: Vec<(&ModelInfo, &Pending<'_>)> = plans.iter().map(|(_, info, _, pending, _)| (*info, pending)).collect();
    units.extend(class_units.iter().map(|(_, _, _, info, pending)| (*info, pending)));
    let ext_units = extensions::pending(&schema, &exts, &prepared, &mut report);
    units.extend(ext_units.iter().map(|(info, _, pending)| (*info, pending)));
    let mut seed = extensions::seed();
    seed.extend(event_seed);
    let mut state = lower_all(&schema, &units, &mut report, seed);
    for (key, sig) in &state.signatures {
        if let Some(unit) = key.strip_suffix(&format!("::{}", events::FIELDS)) {
            report.signatures.insert((unit.to_owned(), events::FIELDS.to_owned()), (sig.clone(), None));
        }
    }
    let mut class_mods = Vec::new();
    for (app, plan, class, info, pending) in &class_units {
        if plan.blocked.is_some() {
            continue;
        }
        let generated = emit_unit(info, class, pending, Hooks::default(), &mut state, rust_app, &mut report);
        if info.enum_unit {
            let file = rust_app.join(format!("src/enums/{}.rs", snake(&app.key)));
            let mut code = std::fs::read_to_string(&file)?;
            let mut head = String::new();
            for u in generated.uses.iter().filter(|u| !u.ends_with(&format!("::{}", app.key))) {
                let _ = writeln!(head, "use {u};");
            }
            let items: Vec<String> = generated.items.iter().map(|i| indent(i, 1)).collect();
            if !items.is_empty() {
                let _ = write!(code, "\nimpl {} {{\n{}\n}}\n", app.key, items.join("\n\n"));
            }
            std::fs::write(&file, format!("{head}{code}"))?;
            continue;
        }
        let code = class_file(&schema, info, plan, class, generated, &report);
        let module = snake(&app.key);
        std::fs::create_dir_all(rust_app.join("src/classes"))?;
        std::fs::write(rust_app.join(format!("src/classes/{module}.rs")), code)?;
        class_mods.push((module, app.key.clone()));
    }
    if !shapes.is_empty() {
        std::fs::create_dir_all(rust_app.join("src/classes"))?;
        std::fs::write(rust_app.join("src/classes/json_shapes.rs"), cart::json::emit(&shapes))?;
        class_mods.push(("json_shapes".into(), String::new()));
    }
    if !class_mods.is_empty() {
        let mut mods = String::new();
        for (m, _) in &class_mods {
            let _ = writeln!(mods, "mod {m};");
        }
        mods.push('\n');
        for (m, key) in &class_mods {
            let _ = writeln!(mods, "pub use {m}::*;");
            let _ = key;
        }
        std::fs::write(rust_app.join("src/classes/mod.rs"), mods)?;
        add_module(rust_app, "classes")?;
    }
    extensions::emit(&schema, &exts, &ext_units, &bases, helper_plan, &mut state, rust_app, &mut report)?;
    let mut model_hooks = events::hooks(&schema, &inventory, &state.signatures, &mut report);
    for (model, info, class, pending, mut hooks) in plans {
        if let Some(extra) = model_hooks.remove(&info.name) {
            hooks.creating.extend(extra.creating);
            hooks.updating.extend(extra.updating);
            hooks.uses.extend(extra.uses);
        }
        let impl_block = emit_unit(info, class, &pending, hooks, &mut state, rust_app, &mut report);
        let generated = models_gen::generate(model, &probe, &tables);
        let code = merge(&generated.code, impl_block);
        let file = rust_app.join(&generated.file);
        std::fs::write(&file, code).with_context(|| format!("writing {}", file.display()))?;
    }
    if probe.models.iter().any(|m| m.short == "User" && !m.authenticatable) {
        let app = rust_app.join("src/app.rs");
        if let Some(code) = std::fs::read_to_string(&app).ok().and_then(|code| without_session_auth(&code)) {
            std::fs::write(&app, code)?;
            report.notes.insert("src/app.rs: dropped the model::Users<User> session guard; users has no remember_token column".into());
        }
    }
    events::emit(&schema, &inventory, &state.signatures, rust_app, &mut report)?;
    livewire::senders::extend(php_app, rust_app)?;
    auth::emit(&schema, php_app, rust_app, &mut report)?;
    let mut input_notes = Vec::new();
    std::fs::write(
        rust_app.join("src/http/inputs.rs"),
        crate::codegen::inputs(&probe, &tables, &mut input_notes),
    )?;
    ensure_indexmap(rust_app)?;
    report.schema = schema;
    Ok(report)
}

type EnumMethods = BTreeMap<String, Vec<String>>;

fn load_enums(php_app: &Path) -> (BTreeMap<String, Vec<(String, String)>>, EnumMethods) {
    let mut enums = BTreeMap::new();
    let mut methods = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(php_app.join("app/Enums")) else { return (enums, methods) };
    for entry in entries.flatten() {
        let Ok(source) = std::fs::read_to_string(entry.path()) else { continue };
        let Some(parsed) = ast::parse_enum(&source) else { continue };
        let cases: Option<Vec<(String, String)>> = parsed
            .cases
            .iter()
            .map(|(name, value)| match value {
                Expr::Str(v) => Some((name.clone(), v.clone())),
                _ => None,
            })
            .collect();
        if !parsed.methods.is_empty() {
            methods.insert(parsed.name.clone(), parsed.methods.clone());
        }
        if let Some(cases) = cases.filter(|c| !c.is_empty()) {
            enums.insert(parsed.name, cases);
        }
    }
    (enums, methods)
}

fn app_classes(php_app: &Path) -> BTreeMap<String, String> {
    let mut classes = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(php_app.join("app/Classes")) else { return classes };
    for entry in entries.flatten() {
        let Ok(source) = std::fs::read_to_string(entry.path()) else { continue };
        let Some(class) = ast::parse_class(&source) else { continue };
        let Some(name) = entry.path().file_stem().map(|s| s.to_string_lossy().into_owned()) else { continue };
        let untyped: Vec<String> = class.props.iter().filter(|(_, t, _)| t.is_none()).map(|(p, _, _)| format!("${p}")).collect();
        let magic: Vec<&str> = class
            .methods
            .iter()
            .map(|m| m.name.as_str())
            .filter(|m| matches!(*m, "__get" | "__set" | "__call"))
            .collect();
        let mut reasons = Vec::new();
        if !untyped.is_empty() {
            reasons.push(format!("{} of {} properties have no declared type ({})", untyped.len(), class.props.len(), untyped.join(", ")));
        }
        if !magic.is_empty() {
            reasons.push(format!("magic {}", magic.join(", ")));
        }
        if reasons.is_empty() {
            reasons.push("typed app classes are not translated yet".into());
        }
        classes.insert(name, reasons.join("; "));
    }
    classes
}

fn setting_definitions(php_app: &Path) -> BTreeMap<String, String> {
    fn walk(e: &Expr, out: &mut BTreeMap<String, String>) {
        match e {
            Expr::Array(items) => {
                let field = |key: &str| {
                    items.iter().find_map(|(k, v)| match (k, v) {
                        (Some(Expr::Str(k)), Expr::Str(v)) if k == key => Some(v.clone()),
                        _ => None,
                    })
                };
                if let Some(name) = field("name") {
                    out.insert(name, field("database_type").unwrap_or_default());
                }
                for (_, v) in items {
                    walk(v, out);
                }
            }
            Expr::Ternary(_, then, otherwise) => {
                if let Some(then) = then {
                    walk(then, out);
                }
                walk(otherwise, out);
            }
            _ => {}
        }
    }
    fn stmts(body: &[Stmt], out: &mut BTreeMap<String, String>) {
        for stmt in body {
            match stmt {
                Stmt::Expr(Expr::Assign(_, e)) => walk(e, out),
                Stmt::Return(Some(e)) | Stmt::Expr(e) => walk(e, out),
                Stmt::If(arms, otherwise) => {
                    for (_, b) in arms {
                        stmts(b, out);
                    }
                    if let Some(b) = otherwise {
                        stmts(b, out);
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = BTreeMap::new();
    let Ok(source) = std::fs::read_to_string(php_app.join("app/Classes/Settings.php")) else { return out };
    let Some(class) = ast::parse_class(&source) else { return out };
    for method in class.methods.iter().filter(|m| m.name == "settings") {
        stmts(&method.body, &mut out);
    }
    out
}

const SETTINGS_RS: &str = "use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::models::Setting;

type Values = std::collections::BTreeMap<String, Option<String>>;

static GENERATION: AtomicU64 = AtomicU64::new(0);

async fn values() -> laravel::Result<Arc<Values>> {
    laravel::once_for(GENERATION.load(Ordering::Acquire), async |_| {
        let mut values = Values::new();
        for setting in Setting::query().filter(Setting::settingable_type.is_null()).get().await? {
            let value = match setting.value {
                Some(value) if setting.encrypted => laravel::crypt::decrypt_string(&value).ok(),
                value => value,
            };
            values.insert(setting.key, value);
        }
        Ok(Arc::new(values))
    })
    .await
}

async fn value(key: &str) -> laravel::Result<Option<String>> {
    Ok(values().await?.get(key).cloned().flatten())
}

pub async fn flush() -> laravel::Result<()> {
    GENERATION.fetch_add(1, Ordering::AcqRel);
    if std::env::var(\"PHP_CACHE_STORE\").is_ok_and(|store| store == \"database\") {
        let table = std::env::var(\"PHP_CACHE_TABLE\").unwrap_or_else(|_| \"cache\".to_owned());
        let key = format!(\"{}settings\", std::env::var(\"PHP_CACHE_PREFIX\").unwrap_or_default());
        laravel::db::table(table.as_str()).filter(laravel::db::col(\"key\").eq(key)).delete().await?;
    }
    Ok(())
}

pub async fn text(key: &str) -> laravel::Result<Option<String>> {
    value(key).await
}

pub async fn flag(key: &str) -> laravel::Result<Option<bool>> {
    Ok(value(key).await?.map(|v| !v.is_empty() && v != \"0\"))
}

pub async fn list(key: &str) -> laravel::Result<Option<Vec<String>>> {
    Ok(value(key).await?.and_then(|v| serde_json::from_str(&v).ok()))
}
";

const SUPPORT_RS: &str = "pub fn add_months_with_overflow(
    value: &laravel::time::ZonedDateTime,
    months: i64,
) -> laravel::Result<laravel::time::ZonedDateTime> {
    use laravel::time::ToSpan as _;
    let day = i64::from(value.day());
    let first = value.with().day(1).build()?;
    let shifted = first.checked_add(months.months())?;
    Ok(shifted.checked_add((day - 1).days())?)
}

pub async fn relation<T: Clone>(
    loaded: Option<&T>,
    query: impl std::future::Future<Output = laravel::Result<T>>,
) -> laravel::Result<T> {
    match loaded {
        Some(value) => Ok(value.clone()),
        None => query.await,
    }
}

pub async fn relation_list<T: Clone>(
    loaded: Option<&[T]>,
    query: impl std::future::Future<Output = laravel::Result<Vec<T>>>,
) -> laravel::Result<Vec<T>> {
    match loaded {
        Some(values) => Ok(values.to_vec()),
        None => query.await,
    }
}

pub fn number_string(value: &laravel::numeric::Decimal) -> String {
    let text = value.to_string();
    match text.split_once('.') {
        Some((whole, fraction)) => {
            let fraction = fraction.trim_end_matches('0');
            if fraction.is_empty() { whole.to_owned() } else { format!(\"{whole}.{fraction}\") }
        }
        None => text,
    }
}

pub fn number_format(value: &laravel::numeric::Decimal, decimals: i64, point: &str, separator: &str) -> String {
    let rounded = value.round(decimals).to_string();
    let (negative, digits) = match rounded.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, rounded.as_str()),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, \"\"));
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            grouped.push_str(separator);
        }
        grouped.push(c);
    }
    let zero = digits.chars().all(|c| c == '0' || c == '.');
    let mut out = String::new();
    if negative && !zero {
        out.push('-');
    }
    out.push_str(&grouped);
    if decimals > 0 {
        out.push_str(point);
        out.push_str(fraction);
    }
    out
}

pub fn ucfirst(text: &str) -> String {
    let mut text = text.to_owned();
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    text
}

pub fn lcfirst(text: &str) -> String {
    let mut text = text.to_owned();
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_lowercase();
    }
    text
}
";

fn config_tables(php_app: &Path, schema: &mut Schema) -> String {
    let mut code = String::new();
    let Ok(entries) = std::fs::read_dir(php_app.join("config")) else { return code };
    let mut files: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    files.sort();
    for path in files {
        let Some(file) = path.file_stem().map(|s| s.to_string_lossy().into_owned()) else { continue };
        let Ok(source) = std::fs::read_to_string(&path) else { continue };
        let Some(Expr::Array(items)) = ast::parse_return(&source) else { continue };
        for (key, value) in &items {
            let (Some(Expr::Str(key)), Expr::Array(rows)) = (key, value) else { continue };
            let pairs: Option<Vec<(String, String)>> = rows
                .iter()
                .map(|(k, v)| match (k, v) {
                    (Some(Expr::Str(k)), Expr::Str(v)) => Some((k.clone(), v.clone())),
                    _ => None,
                })
                .collect();
            let Some(pairs) = pairs.filter(|p| !p.is_empty()) else { continue };
            let name = format!("{}_{}", file, key).to_uppercase().replace(['-', '.'], "_");
            let rows: Vec<String> = pairs.iter().map(|(k, v)| format!("    ({}, {}),", rust_string(k), rust_string(v))).collect();
            let _ = writeln!(code, "pub const {name}: &[(&str, &str)] = &[\n{}\n];\n", rows.join("\n"));
            schema.config_tables.insert(format!("{file}.{key}"), name);
        }
    }
    code
}

fn ensure_indexmap(rust_app: &Path) -> Result<()> {
    let mut needed = false;
    let mut md5 = false;
    for dir in ["src/models", "src/classes"] {
        for entry in std::fs::read_dir(rust_app.join(dir)).into_iter().flatten().flatten() {
            let code = std::fs::read_to_string(entry.path()).unwrap_or_default();
            needed |= code.contains("indexmap::");
            md5 |= code.contains("md5::compute");
        }
    }
    let manifest = rust_app.join("Cargo.toml");
    let code = std::fs::read_to_string(&manifest)?;
    let mut code = code;
    if needed && !code.lines().any(|l| l.starts_with("indexmap")) {
        code = code.replacen("[dependencies]\n", "[dependencies]\nindexmap = { version = \"2\", features = [\"serde\"] }\n", 1);
    }
    if md5 && !code.lines().any(|l| l.starts_with("md5 =")) {
        code = code.replacen("[dependencies]\n", "[dependencies]\nmd5 = \"0.7\"\n", 1);
    }
    std::fs::write(&manifest, code)?;
    Ok(())
}

fn write_support(rust_app: &Path, tables: &str) -> Result<()> {
    std::fs::write(rust_app.join("src/support.rs"), format!("{SUPPORT_RS}\n{}\n{tables}", cart::support()))?;
    add_module(rust_app, "support")
}

fn write_settings(schema: &Schema, rust_app: &Path) -> Result<()> {
    if schema.settings.is_empty() || !schema.models.contains_key("Setting") {
        return Ok(());
    }
    std::fs::write(rust_app.join("src/settings.rs"), SETTINGS_RS)?;
    add_module(rust_app, "settings")
}

fn without_session_auth(code: &str) -> Option<String> {
    let wiring = "        .with_auth(|auth, _| {\n            auth.session::<model::Users<User>>();\n        })\n";
    if !code.contains(wiring) {
        return None;
    }
    let mut code = code.replacen(wiring, "", 1);
    if !code.contains("model::") {
        code = code.replacen(", model}", "}", 1);
    }
    if code.matches("User").count() == 1 {
        code = code.replacen("use crate::models::User;\n", "", 1);
    }
    Some(code)
}

fn add_module(rust_app: &Path, module: &str) -> Result<()> {
    let lib = rust_app.join("src/lib.rs");
    let code = std::fs::read_to_string(&lib)?;
    let line = format!("pub mod {module};");
    if !code.lines().any(|l| l.trim() == line) {
        std::fs::write(&lib, format!("{line}\n{code}"))?;
    }
    Ok(())
}

fn write_enums(schema: &Schema, rust_app: &Path, report: &mut Report) -> Result<()> {
    if schema.enums.is_empty() {
        return Ok(());
    }
    let dir = rust_app.join("src/enums");
    std::fs::create_dir_all(&dir)?;
    let mut mods = String::new();
    let mut exports = String::new();
    for (name, cases) in &schema.enums {
        let module = snake(name);
        let mut code = String::from(
            "use laravel::Enum;\nuse serde::{Deserialize, Serialize};\n\n#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]\n",
        );
        let _ = writeln!(code, "pub enum {name} {{");
        for (case, value) in cases {
            let _ = writeln!(code, "    #[serde(rename = {})]\n    {case},", rust_string(value));
        }
        let list: Vec<String> = cases.iter().map(|(c, _)| format!("Self::{c}")).collect();
        let _ = writeln!(
            code,
            "}}\n\nimpl {name} {{\n    pub const CASES: &[Self] = &[{}];\n\n    pub fn try_from_value(value: &str) -> Option<Self> {{\n        Self::CASES.iter().copied().find(|case| case.value() == value)\n    }}\n\n    pub fn value(self) -> &'static str {{\n        match self {{",
            list.join(", ")
        );
        for (case, value) in cases {
            let _ = writeln!(code, "            Self::{case} => {},", rust_string(value));
        }
        code.push_str("        }\n    }\n}\n");
        std::fs::write(dir.join(format!("{module}.rs")), code)?;
        let _ = writeln!(mods, "mod {module};");
        let _ = writeln!(exports, "pub use {module}::{name};");
        report.enums += 1;
    }
    std::fs::write(dir.join("mod.rs"), format!("{mods}\n{exports}"))?;
    add_module(rust_app, "enums")
}

fn synthetic(class: &Class) -> Class {
    let mut out = class.clone();
    out.methods.clear();
    for method in &class.methods {
        match method.name.as_str() {
            "__get" => {
                if let [Stmt::Return(Some(Expr::Match(subject, arms, _)))] = method.body.as_slice()
                    && matches!(&**subject, Expr::Var(_))
                {
                    for (conditions, value) in arms {
                        let [Expr::Str(name)] = conditions.as_slice() else { continue };
                        out.methods.push(Method {
                            name: format!("get{}Attribute", classes::studly(name)),
                            is_static: false,
                            params: Vec::new(),
                            returns: None,
                            body: vec![Stmt::Return(Some(value.clone()))],
                            lines: 1,
                        });
                    }
                    continue;
                }
                out.methods.push(method.clone());
            }
            "__toString" => out.methods.push(Method { name: "stringValue".into(), ..method.clone() }),
            _ => out.methods.push(method.clone()),
        }
    }
    out
}

fn class_file(schema: &Schema, info: &ModelInfo, plan: &classes::ClassPlan, class: &Class, generated: Generated, report: &Report) -> String {
    let mut uses: BTreeSet<String> = generated.uses.clone();
    let mut code = String::new();
    let mut structs = vec![(info.name.clone(), plan.field_order.clone(), false)];
    for (name, fields) in &plan.structs {
        structs.push((name.clone(), fields.iter().map(|(k, _, _)| k.clone()).collect(), true));
    }
    for (name, order, plain) in &structs {
        let Some(sinfo) = schema.model(name) else { continue };
        let derives = if *plain { "Clone, Debug, Default, serde::Serialize" } else { "Clone, Debug, serde::Serialize" };
        let _ = writeln!(code, "#[derive({derives})]\npub struct {name} {{");
        for php in order {
            let Some((rust, ty)) = sinfo.fields.get(php) else { continue };
            for model in models_in(ty) {
                uses.insert(schema.path(&model));
            }
            let _ = writeln!(code, "    pub {rust}: {ty},");
        }
        code.push_str("}\n\n");
    }
    let items: Vec<String> = generated.items.iter().map(|i| indent(i, 1)).collect();
    if !items.is_empty() {
        let _ = writeln!(code, "impl {} {{\n{}\n}}\n", info.name, items.join("\n\n"));
    }
    if class.methods.iter().any(|m| m.name == "stringValue")
        && report.signatures.contains_key(&(info.name.clone(), "stringValue".into()))
    {
        let _ = writeln!(
            code,
            "impl std::fmt::Display for {} {{\n    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {{\n        f.write_str(&self.string_value())\n    }}\n}}",
            info.name
        );
    }
    let mut head = String::new();
    let local: BTreeSet<String> = structs.iter().map(|(n, _, _)| n.clone()).collect();
    for u in uses.iter().filter(|u| !local.contains(u.rsplit("::").next().unwrap_or(u))) {
        let _ = writeln!(head, "use {u};");
    }
    if !head.is_empty() {
        head.push('\n');
    }
    format!("{head}{code}")
}

fn models_in(ty: &Ty) -> Vec<String> {
    match ty {
        Ty::Opt(inner) | Ty::List(inner) => models_in(inner),
        Ty::Model(m) | Ty::Models(m) => vec![m.clone()],
        _ => Vec::new(),
    }
}

fn declare(info: &mut ModelInfo, class: &Class) {
    for method in &class.methods {
        info.declared.insert(method.name.clone());
        if let Kind::Accessor(attr) = classify(info, method) {
            info.declared.insert(format!("attr:{attr}"));
        }
    }
}

fn const_value(e: &Expr) -> Option<(Ty, String)> {
    match e {
        Expr::Str(s) => Some((Ty::StrRef, rust_string(s))),
        Expr::Int(n) => Some((Ty::Int("i64"), n.to_string())),
        Expr::Float(f) => Some((Ty::Float, format!("{f:?}"))),
        Expr::Bool(b) => Some((Ty::Bool, b.to_string())),
        _ => None,
    }
}

fn classify(info: &ModelInfo, method: &Method) -> Kind {
    if bind::FRAMEWORK_HOOKS.contains(&method.name.as_str()) {
        return Kind::Hook;
    }
    if let [Stmt::Return(Some(e))] = method.body.as_slice()
        && innermost_relation(e)
    {
        return Kind::Relation;
    }
    if info.relation(&method.name).is_some() || info.is_raw_relation(&method.name) {
        return Kind::Relation;
    }
    if let Some(attr) = method
        .name
        .strip_prefix("get")
        .and_then(|n| n.strip_suffix("Attribute"))
        .filter(|n| !n.is_empty())
    {
        return Kind::Accessor(snake(attr));
    }
    if method.returns.as_deref() == Some("Attribute") {
        return Kind::Accessor(snake(&method.name));
    }
    Kind::Plain
}

fn innermost_relation(e: &Expr) -> bool {
    match e {
        Expr::Method(recv, name, _) => {
            if matches!(&**recv, Expr::Var(v) if v == "this") {
                bind::RELATIONS.contains(&name.as_str())
            } else {
                innermost_relation(recv)
            }
        }
        _ => false,
    }
}

#[derive(Default)]
struct Hooks {
    creating: Vec<String>,
    updating: Vec<String>,
    listeners: Vec<String>,
    uses: BTreeSet<String>,
}

fn signatures_empty() -> &'static BTreeMap<String, Signature> {
    static EMPTY: std::sync::OnceLock<BTreeMap<String, Signature>> = std::sync::OnceLock::new();
    EMPTY.get_or_init(BTreeMap::new)
}

fn hook(
    schema: &Schema,
    info: &ModelInfo,
    method: &Method,
    signatures: &BTreeMap<String, Signature>,
    out: &mut Hooks,
) -> Result<String, Gap> {
    match method.name.as_str() {
        "casts" => Ok("types come from the scaffold's casts".into()),
        "uniqueIds" => {
            let [Stmt::Return(Some(Expr::Array(items)))] = method.body.as_slice() else {
                return Err(Gap::Unsupported("uniqueIds() that is not a literal list".into()));
            };
            for (_, item) in items {
                let Expr::Str(column) = item else { return Err(Gap::Untyped("uniqueIds() entry".into())) };
                let (field, ty) = info.field(column).ok_or_else(|| Gap::Unbound(format!("{}::${column}", info.name)))?;
                let make = match ty {
                    Ty::Ulid => "laravel::str::ulid()",
                    Ty::Uuid => "laravel::str::uuid7()",
                    other => return Err(Gap::Untyped(format!("unique id column {column} of {other}"))),
                };
                if info.key == *column {
                    continue;
                }
                out.creating.push(format!(
                    "if draft.get(Self::{field}).is_none() {{\n    draft.set(Self::{field}, {make});\n}}"
                ));
            }
            Ok("creating hook fills the unique ids".into())
        }
        "booted" => {
            let mut done = Vec::new();
            for stmt in &method.body {
                let Stmt::Expr(Expr::Static(class, event, args)) = stmt else {
                    return Err(Gap::Unsupported("booted() statement that is not a model event".into()));
                };
                if !matches!(class.as_str(), "static" | "self") {
                    return Err(Gap::Unsupported("booted() statement that is not a model event".into()));
                }
                let [ast::Arg { value: Expr::Closure(closure), .. }] = args.as_slice() else {
                    return Err(Gap::Unsupported(format!("{event}() without a closure")));
                };
                let Body::Block(body) = &closure.body else {
                    return Err(Gap::Unsupported(format!("{event}() arrow closure")));
                };
                match event.as_str() {
                    "creating" => {
                        let var = closure.params.first().map(|p| p.name.clone()).unwrap_or_default();
                        for stmt in body {
                            out.creating.push(draft_write(schema, info, signatures, &var, stmt)?);
                        }
                    }
                    "created" | "saved" | "updated" | "deleted" => {
                        let mut ctx = Ctx::new(schema, info, signatures, true, Vec::new(), Some(Ty::Unit), body);
                        ctx.is_async = true;
                        let lines = ctx.body(body)?;
                        out.uses.extend(ctx.uses);
                        let events: &[&str] = match event.as_str() {
                            "saved" => &["Created", "Updated"],
                            "created" => &["Created"],
                            "updated" => &["Updated"],
                            _ => &["Deleted"],
                        };
                        for e in events {
                            let name = format!("on_{}_{}_{}", snake(&info.name), snake(event), snake(e));
                            let name = if *event == snake(e) { format!("on_{}_{}", snake(&info.name), snake(e)) } else { name };
                            let mut code = format!(
                                "#[laravel::event::listener]\npub async fn {name}(_event: laravel::event::Event<laravel::model::{e}<{}>>) -> laravel::Result<()> {{\n",
                                info.name
                            );
                            for line in &lines {
                                code.push_str(&indent(line, 1));
                                code.push('\n');
                            }
                            code.push_str("    Ok(())\n}");
                            out.listeners.push(code);
                        }
                    }
                    other => return Err(Gap::Unsupported(format!("model event {other}"))),
                }
                done.push(event.clone());
            }
            Ok(format!("{} as model hooks and listeners", done.join(", ")))
        }
        "getRouteKey" => Err(Gap::Hook("getRouteKey(): laravel-rust's route_key names one column, not a computed key".into())),
        "resolveRouteBinding" => Err(Gap::Hook("resolveRouteBinding(): laravel-rust has no custom route binding resolver".into())),
        "newQuery" => Err(Gap::Hook("newQuery(): laravel-rust models have no global scope".into())),
        "newEloquentBuilder" => Err(Gap::Hook("newEloquentBuilder(): custom query builder class".into())),
        "getAttributeModifiers" => Err(Gap::Hook("getAttributeModifiers(): audit package attribute modifiers".into())),
        other => Err(Gap::Hook(format!("{other}()"))),
    }
}

fn draft_write(
    schema: &Schema,
    info: &ModelInfo,
    signatures: &BTreeMap<String, Signature>,
    var: &str,
    stmt: &Stmt,
) -> Result<String, Gap> {
    let Stmt::Expr(Expr::Assign(target, value)) = stmt else {
        return Err(Gap::Unsupported("creating() statement that is not an attribute write".into()));
    };
    let Expr::Prop(recv, column, _) = &**target else {
        return Err(Gap::Unsupported("creating() assignment target".into()));
    };
    if !matches!(&**recv, Expr::Var(v) if v == var) {
        return Err(Gap::Unsupported("creating() assignment target".into()));
    }
    let (field, ty) = info.field(column).ok_or_else(|| Gap::Unbound(format!("{}::${column}", info.name)))?;
    let body = [stmt.clone()];
    let mut ctx = Ctx::new(schema, info, signatures, true, Vec::new(), None, &body);
    let value = match ctx.expr(value, Some(&ty)) {
        Ok(v) if v.ty == ty => v,
        first => match &**value {
            Expr::Cast(_, inner) => {
                let v = ctx.expr(inner, Some(&ty))?;
                if v.ty != ty {
                    return Err(Gap::Untyped(format!("{} where {ty} is expected", v.ty)));
                }
                v
            }
            _ => ctx.coerce(first?, &ty)?,
        },
    };
    if ctx.is_async {
        return Err(Gap::Unsupported("awaiting inside creating()".into()));
    }
    Ok(format!("draft.set(Self::{field}, {});", value.code))
}

type Pending<'c> = Vec<(&'c Method, Option<String>)>;

fn plan_unit<'c>(schema: &Schema, info: &ModelInfo, class: &'c Class, report: &mut Report) -> (Pending<'c>, Hooks) {
    let mut out = Hooks::default();
    let mut pending: Pending<'c> = Vec::new();
    for method in &class.methods {
        report.total += 1;
        *report.dir_totals.entry(info.dir.clone()).or_default() += 1;
        match classify(info, method) {
            Kind::Relation => {
                if info.relation(&method.name).is_some() {
                    report.relations += 1;
                } else {
                    let kind = relation_kind(method).unwrap_or_else(|| "relation".into());
                    let reason = info.raw_relations.get(&method.name).cloned().unwrap_or_else(|| "not in the probe".into());
                    report.skipped.push((
                        info.name.clone(),
                        method.name.clone(),
                        Gap::Unbound(format!("{kind} relation: {reason}")),
                    ));
                }
            }
            Kind::Hook => match hook(schema, info, method, signatures_empty(), &mut out) {
                Ok(how) => report.hooks.push((info.name.clone(), method.name.clone(), how)),
                Err(gap) => report.skipped.push((info.name.clone(), method.name.clone(), gap)),
            },
            Kind::Accessor(attr) => pending.push((method, Some(attr))),
            Kind::Plain => pending.push((method, None)),
        }
    }
    (pending, out)
}

struct Lowered {
    signatures: BTreeMap<String, Signature>,
    done: BTreeMap<String, (Emitted, BTreeSet<String>)>,
    failures: BTreeMap<String, Gap>,
}

fn lower_all(schema: &Schema, units: &[(&ModelInfo, &Pending<'_>)], report: &mut Report, seed: BTreeMap<String, Signature>) -> Lowered {
    let mut state = Lowered { signatures: seed, done: BTreeMap::new(), failures: BTreeMap::new() };
    loop {
        let mut progress = false;
        for (info, pending) in units {
            for (method, attr) in pending.iter() {
                let key = format!("{}::{}", info.name, method.name);
                if state.done.contains_key(&key) {
                    continue;
                }
                match lower_method(schema, info, method, attr.as_deref(), &state.signatures) {
                    Ok((sig, emitted, method_uses, notes)) => {
                        if let Some(attr) = attr {
                            state.signatures.insert(format!("{}::attr:{attr}", info.name), sig.clone());
                        }
                        state.signatures.insert(key.clone(), sig);
                        state.done.insert(key.clone(), (emitted, method_uses));
                        state.failures.remove(&key);
                        report.notes.extend(notes);
                        progress = true;
                    }
                    Err(gap) => {
                        state.failures.insert(key, gap);
                    }
                }
            }
        }
        if !progress && !degrade(schema, units, report, &mut state) {
            break;
        }
    }
    state
}

fn degrade(schema: &Schema, units: &[(&ModelInfo, &Pending<'_>)], report: &mut Report, state: &mut Lowered) -> bool {
    for (info, pending) in units.iter().filter(|(i, _)| i.dir == "app/Services") {
        for (method, attr) in pending.iter() {
            let key = format!("{}::{}", info.name, method.name);
            let Some(gap) = state.failures.get(&key).cloned() else { continue };
            for (variant, arms) in events::degrade(method, &format!("{}::{}", info.name, method.name)) {
                let Ok((sig, emitted, method_uses, notes)) = lower_method(schema, info, &variant, attr.as_deref(), &state.signatures) else { continue };
                state.signatures.insert(key.clone(), sig);
                state.done.insert(key.clone(), (emitted, method_uses));
                state.failures.remove(&key);
                report.notes.extend(notes);
                for arm in &arms {
                    let others: Vec<usize> = arms.iter().copied().filter(|a| a != arm).collect();
                    let alone = events::without_arms(method, &key, &others);
                    let reason = lower_method(schema, info, &alone, attr.as_deref(), &state.signatures).err().unwrap_or_else(|| gap.clone());
                    report.skipped.push((info.name.clone(), format!("{} branch {arm}", method.name), reason));
                }
                return true;
            }
        }
    }
    false
}

fn emit_unit(
    info: &ModelInfo,
    class: &Class,
    pending: &Pending<'_>,
    out: Hooks,
    state: &mut Lowered,
    rust_app: &Path,
    report: &mut Report,
) -> Generated {
    let mut items = Vec::new();
    let mut uses = BTreeSet::new();
    for (method, attr) in pending {
        let key = format!("{}::{}", info.name, method.name);
        match state.done.remove(&key) {
            Some((mut emitted, method_uses)) => {
                uses.extend(method_uses);
                if let Some(sig) = state.signatures.get(&key) {
                    report
                        .signatures
                        .insert((info.name.clone(), method.name.clone()), (sig.clone(), attr.clone()));
                }
                if let Some(formatted) = rustfmt(&emitted.code, rust_app) {
                    emitted.code = formatted;
                }
                let rust_lines = emitted.code.lines().count();
                report.emitted.push((info.name.clone(), method.name.clone(), emitted.php_lines, rust_lines));
                items.push(emitted.code);
            }
            None => {
                let gap = state
                    .failures
                    .remove(&key)
                    .unwrap_or_else(|| Gap::Unsupported("not lowered".into()));
                report.skipped.push((info.name.clone(), method.name.clone(), gap));
            }
        }
    }
    let mut consts = Vec::new();
    for c in &class.consts {
        let Some((ty, value)) = info.consts.get(&c.name) else { continue };
        let public = c.visibility == "public";
        if !public && !items.iter().any(|i| i.contains(&format!("Self::{}", c.name))) {
            continue;
        }
        let vis = if public { "pub " } else { "" };
        let ty = if *ty == Ty::StrRef { "&str".to_owned() } else { ty.to_string() };
        consts.push(format!("{vis}const {}: {ty} = {value};", c.name));
        report.consts += 1;
    }
    if !consts.is_empty() {
        items.insert(0, consts.join("\n"));
    }
    uses.extend(out.uses);
    let mut extra = Vec::new();
    let hooked = !out.creating.is_empty() || !out.updating.is_empty();
    if hooked {
        let mut code = format!("impl laravel::model::Hooks for {} {{\n", info.name);
        for (lines, head) in [
            (&out.creating, "async fn creating(draft: &mut laravel::model::Draft<Self>)"),
            (&out.updating, "async fn updating(&mut self, changes: &laravel::model::Changes<Self>)"),
        ] {
            if lines.is_empty() {
                continue;
            }
            let _ = writeln!(code, "    {head} -> laravel::Result<()> {{");
            for line in lines {
                code.push_str(&indent(line, 2));
                code.push('\n');
            }
            code.push_str("        Ok(())\n    }\n");
        }
        code.push('}');
        extra.push(code);
    }
    extra.extend(out.listeners);
    let extra = extra.iter().map(|e| rustfmt_item(e, rust_app)).collect();
    Generated { items, uses, extra, hooks: hooked }
}

struct Generated {
    items: Vec<String>,
    uses: BTreeSet<String>,
    extra: Vec<String>,
    hooks: bool,
}

fn rustfmt_item(code: &str, rust_app: &Path) -> String {
    rustfmt_source(&format!("{code}\n"), rust_app).map_or_else(|| code.to_owned(), |c| c.trim_end().to_owned())
}

fn rustfmt(code: &str, rust_app: &Path) -> Option<String> {
    let text = rustfmt_source(&format!("impl Formatted {{\n{}\n}}\n", indent(code, 1)), rust_app)?;
    let body = text.trim_end().strip_prefix("impl Formatted {\n")?.strip_suffix('}')?;
    Some(
        body.trim_end()
            .lines()
            .map(|l| l.strip_prefix("    ").unwrap_or(l))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

fn rustfmt_source(source: &str, rust_app: &Path) -> Option<String> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    let mut command = Command::new("rustfmt");
    command.args(["--edition", "2024", "--emit", "stdout"]);
    if rust_app.join("rustfmt.toml").exists() {
        command.arg("--config-path").arg(rust_app);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    child
        .stdin
        .take()?
        .write_all(source.as_bytes())
        .ok()?;
    let output = child.wait_with_output().ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

fn relation_kind(method: &Method) -> Option<String> {
    fn find(e: &Expr) -> Option<String> {
        match e {
            Expr::Method(recv, name, _) if matches!(&**recv, Expr::Var(v) if v == "this") => Some(name.clone()),
            Expr::Method(recv, _, _) => find(recv),
            _ => None,
        }
    }
    match method.body.as_slice() {
        [Stmt::Return(Some(e))] => find(e),
        _ => None,
    }
}

fn param_ty(declared: Option<&str>, model: &str) -> Result<Ty, Gap> {
    let Some(declared) = declared else { return Ok(Ty::Infer) };
    if let Some(inner) = declared.strip_prefix('?') {
        return Ok(Ty::Opt(Box::new(param_ty(Some(inner), model)?)));
    }
    Ok(match declared {
        "string" => Ty::StrRef,
        "int" => Ty::Int("i64"),
        "float" => Ty::Float,
        "bool" => Ty::Bool,
        "self" | "static" => Ty::Model(model.to_owned()),
        "Request" | "\\Illuminate\\Http\\Request" => Ty::Other(bind::REQUEST.to_owned()),
        other => return Err(Gap::Unbound(format!("parameter type {other}"))),
    })
}

fn return_ty(declared: Option<&str>, model: &str) -> Result<Option<Ty>, Gap> {
    let Some(declared) = declared else { return Ok(None) };
    if declared == "Attribute" || declared == "array" || declared == "iterable" {
        return Ok(None);
    }
    if let Some(inner) = declared.strip_prefix('?') {
        return Ok(return_ty(Some(inner), model)?.map(|t| Ty::Opt(Box::new(t))));
    }
    Ok(Some(match declared {
        "string" => Ty::Str,
        "int" => Ty::Int("i64"),
        "float" => Ty::Float,
        "bool" => Ty::Bool,
        "void" => Ty::Unit,
        "self" | "static" => Ty::Model("Self".to_owned()),
        other => return Err(Gap::Unbound(format!("return type {other}"))),
    }))
}

fn accessor_body(stmts: &[Stmt], attr: &str) -> Result<Vec<Stmt>, Gap> {
    let mut out = Vec::new();
    for stmt in stmts {
        match stmt {
            Stmt::Return(Some(Expr::Static(class, make, args))) if class == "Attribute" && make == "make" => {
                out.extend(getter(args, attr)?);
            }
            Stmt::Return(Some(Expr::New(class, args))) if class == "Attribute" => out.extend(getter(args, attr)?),
            Stmt::If(arms, otherwise) => {
                let mut new_arms = Vec::new();
                for (c, body) in arms {
                    new_arms.push((c.clone(), accessor_body(body, attr)?));
                }
                let otherwise = match otherwise {
                    Some(b) => Some(accessor_body(b, attr)?),
                    None => None,
                };
                out.push(Stmt::If(new_arms, otherwise));
            }
            other => out.push(other.clone()),
        }
    }
    Ok(out)
}

fn getter(args: &[Arg], attr: &str) -> Result<Vec<Stmt>, Gap> {
    let get = args
        .iter()
        .find(|a| a.name.as_deref() == Some("get") || a.name.is_none())
        .ok_or_else(|| Gap::Unsupported("Attribute without a getter".into()))?;
    if args.iter().any(|a| a.name.as_deref() == Some("set")) {
        return Err(Gap::Unsupported("Attribute with a setter".into()));
    }
    let Expr::Closure(closure) = &get.value else {
        return Err(Gap::Unsupported("Attribute getter that is not a closure".into()));
    };
    let raw = match closure.params.as_slice() {
        [] => None,
        [value] => Some(value.name.clone()),
        _ => return Err(Gap::Unsupported("accessor reading the raw attributes array".into())),
    };
    let column = Expr::Prop(Box::new(Expr::Var("this".into())), snake(attr), false);
    let swap = |e: &Expr| match &raw {
        Some(name) => raw_value(e, name, &column),
        None => Ok(e.clone()),
    };
    Ok(match &closure.body {
        Body::Expr(e) => vec![Stmt::Return(Some(swap(e)?))],
        Body::Block(stmts) => match stmts.as_slice() {
            [Stmt::Return(Some(e))] => vec![Stmt::Return(Some(swap(e)?))],
            _ if raw.is_some() => return Err(Gap::Unsupported("accessor reading the raw attribute value in a block".into())),
            _ => stmts.clone(),
        },
    })
}

fn raw_value(e: &Expr, name: &str, column: &Expr) -> Result<Expr, Gap> {
    let go = |e: &Expr| raw_value(e, name, column);
    Ok(match e {
        Expr::Var(v) if v == name => column.clone(),
        Expr::Var(_) | Expr::Str(_) | Expr::Int(_) | Expr::Float(_) | Expr::Bool(_) | Expr::Null | Expr::Name(_) | Expr::ClassConst(..) => e.clone(),
        Expr::Prop(recv, prop, nullsafe) => Expr::Prop(Box::new(go(recv)?), prop.clone(), *nullsafe),
        Expr::Binary(op, a, b) => Expr::Binary(op.clone(), Box::new(go(a)?), Box::new(go(b)?)),
        Expr::Unary(op, a) => Expr::Unary(op.clone(), Box::new(go(a)?)),
        Expr::Ternary(c, t, f) => Expr::Ternary(Box::new(go(c)?), t.as_ref().map(|t| go(t)).transpose()?.map(Box::new), Box::new(go(f)?)),
        Expr::Cast(t, a) => Expr::Cast(t.clone(), Box::new(go(a)?)),
        Expr::Call(f, args) => Expr::Call(f.clone(), raw_args(args, name, column)?),
        Expr::Method(recv, m, args) => Expr::Method(Box::new(go(recv)?), m.clone(), raw_args(args, name, column)?),
        Expr::Static(c, m, args) => Expr::Static(c.clone(), m.clone(), raw_args(args, name, column)?),
        _ => return Err(Gap::Unsupported("accessor reading the raw attribute value".into())),
    })
}

fn raw_args(args: &[Arg], name: &str, column: &Expr) -> Result<Vec<Arg>, Gap> {
    args.iter().map(|a| Ok(Arg { name: a.name.clone(), value: raw_value(&a.value, name, column)? })).collect()
}

type LoweredMethod = (Signature, Emitted, BTreeSet<String>, BTreeSet<String>);

fn lower_method(
    schema: &Schema,
    info: &ModelInfo,
    method: &Method,
    attr: Option<&str>,
    signatures: &BTreeMap<String, Signature>,
) -> Result<LoweredMethod, Gap> {
    let body = match attr {
        Some(attr) => accessor_body(&method.body, attr)?,
        None => method.body.clone(),
    };
    let names: Vec<String> = method.params.iter().map(|p| p.name.clone()).collect();
    let once = cart::memo::split(&body, &names);
    let body = once.as_ref().map_or(body, |o| o.body.clone());
    let mut params = Vec::new();
    let body_text = format!("{body:?}");
    for (index, p) in method.params.iter().enumerate() {
        let mut ty = match (p.ty.as_deref(), info.inputs.get(&p.name)) {
            (None, Some(input)) => Ty::Opt(Box::new(Ty::Model(input.clone()))),
            (Some(declared), _) if param_ty(Some(declared), &info.name).is_err() => {
                let ty = classes::declared_ty(schema, info, declared)
                    .map(|ty| cart::sentinel::declared(declared, ty))
                    .ok_or_else(|| Gap::Unbound(format!("parameter type {declared}")))?;
                match ty {
                    Ty::Str => Ty::StrRef,
                    other => other,
                }
            }
            (declared, _) => param_ty(declared, &info.name)?,
        };
        if ty == Ty::Infer {
            if let Some(hint) = assigned_prop(&body, &p.name).and_then(|prop| info.field(&prop)).map(|(_, t)| t)
                .or_else(|| info.param_hints.get(&format!("{}:{index}", method.name)).cloned())
            {
                ty = match hint {
                    Ty::Str => Ty::StrRef,
                    Ty::Opt(inner) if *inner == Ty::Str => Ty::Opt(Box::new(Ty::StrRef)),
                    other => other,
                };
            }
        }
        if ty == Ty::Infer {
            ty = body_use_ty(&body, &p.name).unwrap_or(Ty::Infer);
        }
        if ty == Ty::Infer && p.default.is_none() {
            ty = cart::hints::hint(&info.name, &method.name, index)
                .or_else(|| cart::hints::column(schema, &body, &p.name))
                .or_else(|| cart::hints::passed(signatures, &info.name, &body, &p.name))
                .or_else(|| cart::hints::json_param(schema, &body, &p.name))
                .unwrap_or(Ty::Infer);
        }
        if ty == Ty::Infer && matches!(p.default, Some(Expr::Null)) && coalesced_with_text(&body, &p.name) {
            ty = Ty::Opt(Box::new(Ty::StrRef));
        }
        if ty == Ty::Infer && matches!(p.default, Some(Expr::Null)) {
            ty = cart::hints::column(schema, &body, &p.name)
                .map(|t| Ty::Opt(Box::new(t)))
                .or_else(|| pricing::nullable_param(schema, &body, &p.name))
                .unwrap_or(Ty::Infer);
        }
        if ty == Ty::Infer && p.default.is_none() {
            ty = pricing::operand_param(info, &body, &p.name).unwrap_or(Ty::Infer);
        }
        if ty == Ty::Infer {
            ty = match &p.default {
                Some(Expr::Str(_)) => Ty::StrRef,
                Some(Expr::Int(_)) => Ty::Int("i64"),
                Some(Expr::Float(_)) => Ty::Float,
                Some(Expr::Bool(_)) => Ty::Bool,
                _ => Ty::Infer,
            };
        }
        if ty == Ty::Infer && p.ty.is_none() && !body_text.contains(&format!("Var({:?})", p.name)) {
            params.push(ParamInfo { php: p.name.clone(), rust: ident(&p.name), ty: Ty::Unit, refined: false });
            continue;
        }
        let lenient = info.param_hints.contains_key(&format!("{}:{index}:default", method.name));
        if let (Some(Expr::Int(_)), Ty::Float | Ty::Opt(_)) | (Some(Expr::Null), Ty::Opt(_)) = (&p.default, &ty) {
        } else if p.default.is_some() && !lenient && !matches!(
            (&p.default, &ty),
            (Some(Expr::Str(_)), Ty::StrRef) | (Some(Expr::Int(_)), Ty::Int(_)) | (Some(Expr::Float(_)), Ty::Float) | (Some(Expr::Bool(_)), Ty::Bool)
        ) {
            return Err(Gap::Untyped(format!("default value of ${}", p.name)));
        }
        params.push(ParamInfo {
            php: p.name.clone(),
            rust: ident(&p.name),
            ty,
            refined: false,
        });
    }
    let hinted = info.param_hints.get(&format!("{}:return", method.name)).cloned();
    let declared = match return_ty(method.returns.as_deref(), &info.name) {
        _ if hinted.is_some() => hinted,
        Err(gap) => method
            .returns
            .as_deref()
            .and_then(|r| classes::declared_ty(schema, info, r))
            .filter(|t| !matches!(t, Ty::Str | Ty::Int(_) | Ty::Float | Ty::Bool))
            .map(Some)
            .ok_or(gap)?,
        Ok(t) => t,
    };
    let declared = declared.map(|t| match t {
        Ty::Model(m) if m == "Self" && info.enum_unit => Ty::Enum(info.name.clone()),
        Ty::Model(m) if m == "Self" => Ty::Model(info.name.clone()),
        Ty::Opt(inner) if matches!(&*inner, Ty::Model(m) if m == "Self") => Ty::Opt(Box::new(Ty::Model(info.name.clone()))),
        other => other,
    });
    let constructing = method.name == "__construct";
    let declared = if constructing { Some(Ty::Model(info.name.clone())) } else { declared };
    let mut first = Ctx::new(schema, info, signatures, method.is_static, params, declared.clone(), &body);
    first.constructing = constructing;
    first.body(&body)?;
    let is_async = first.is_async || once.is_some();
    let fallible = first.fallible || is_async;
    let params = first.params.clone();
    if let Some(p) = params.iter().find(|p| p.ty == Ty::Infer) {
        return Err(Gap::Untyped(format!("parameter ${}", p.php)));
    }
    let ret = match &declared {
        Some(t) => t.clone(),
        None => unify_returns(&first.returns)?,
    };
    let shown = ret.to_string();
    if shown == "_" || shown.contains("<_") || shown.contains(", _") {
        return Err(Gap::Untyped("array element type never known".into()));
    }
    let mut ctx = Ctx::new(schema, info, signatures, method.is_static, params.clone(), Some(ret.clone()), &body);
    ctx.is_async = is_async;
    ctx.fallible = fallible;
    ctx.constructing = constructing;
    let mut lines = ctx.body(&body)?;
    for (i, (local, code)) in ctx.hoisted.iter().enumerate() {
        lines.insert(i, format!("let {local} = {code};"));
    }
    if let Some(once) = &once {
        let key = cart::memo::key(schema, info, &method.name, &params, &once.uses)?;
        if once.uses.is_empty() {
            cart::memo::register(&info.name, &method.name);
        }
        lines = cart::memo::wrap(lines, &key, &signature_ty(&ret, &info.name));
    }
    if constructing {
        let mutable = if lines.iter().any(|l| l.contains("this.")) { "mut " } else { "" };
        lines.insert(0, format!("let {mutable}this = Self {{ {} }};", field_defaults(schema, info)?));
        if !matches!(body.last(), Some(Stmt::Return(_))) {
            lines.push(if fallible { "Ok(this)".into() } else { "this".into() });
        }
    } else if ret != Ty::Unit && !matches!(body.last(), Some(Stmt::Return(_))) && !ends_in_returns(&body) {
        return Err(Gap::Unsupported("implicit null return".into()));
    }
    if ret == Ty::Unit && fallible && !matches!(body.last(), Some(Stmt::Expr(Expr::Throw(_)) | Stmt::Return(Some(_)))) {
        lines.push("Ok(())".into());
    }
    let receiver = if method.is_static || constructing {
        Receiver::None
    } else if ctx.mut_self {
        Receiver::Mut
    } else {
        Receiver::Ref
    };
    let mut name = if constructing { "new".to_owned() } else { method_name(attr.unwrap_or(&method.name)) };
    if info.taken(&name) {
        name = format!("{name}_{}", if attr.is_some() { "attribute" } else { "value" });
    }
    let mut args: Vec<String> = match receiver {
        Receiver::None => Vec::new(),
        Receiver::Ref => vec!["&self".into()],
        Receiver::Mut => vec!["&mut self".into()],
    };
    let assigned = assigned_names(&body);
    let body_code = lines.join("\n");
    let mut owned = Vec::new();
    for p in params.iter().filter(|p| p.ty != Ty::Unit) {
        let without_lets = body_code.replace(&format!("let {} =", p.rust), "");
        let written = regex::Regex::new(&format!(r"(^|[^.\w]){}( [-+*/]?= [^=]|\.push_str\()", regex::escape(&p.rust)))
            .is_ok_and(|r| r.is_match(&without_lets));
        let mutable = if assigned.contains(&p.php) && written { "mut " } else { "" };
        let ty = if mutable.is_empty() { param_signature_ty(&p.ty, &info.name) } else { signature_ty(&p.ty, &info.name) };
        owned.push(!mutable.is_empty());
        let captures = regex::Regex::new(r"\{(\w+)").expect("regex");
        let code_only = regex::Regex::new(r#""(?:[^"\\]|\\.)*""#)
            .map(|r| {
                r.replace_all(&body_code, |c: &regex::Captures<'_>| {
                    captures.captures_iter(&c[0]).map(|m| format!(" {} ", &m[1])).collect::<String>()
                })
                .into_owned()
            })
            .unwrap_or_else(|_| body_code.clone());
        let used = regex::Regex::new(&format!(r"(^|[^.\w]){}\b", regex::escape(&p.rust))).is_ok_and(|r| r.is_match(&code_only));
        let name = if used { p.rust.clone() } else { format!("_{}", p.rust.trim_start_matches("r#")) };
        args.push(format!("{mutable}{name}: {ty}"));
    }
    if ctx.ambient {
        args.push("auth_user: Option<&crate::models::User>".into());
    }
    let request_param = params.iter().any(|p| p.rust == "request" && p.ty == Ty::Other(bind::REQUEST.into()));
    if request_param {
        ctx.ambient_request = false;
    }
    if ctx.ambient_request {
        args.push("request: &laravel::http::Request".into());
    }
    if ctx.ambient_session {
        args.push("session: Option<&laravel::session::Session>".into());
    }
    let ret_code = signature_ty(&ret, &info.name);
    let ret_code = if fallible { format!("laravel::Result<{ret_code}>") } else { ret_code };
    let vis = "pub ";
    let asyncness = if is_async { "async " } else { "" };
    let arrow = if ret_code == "()" { String::new() } else { format!(" -> {ret_code}") };
    let mut code = format!("{vis}{asyncness}fn {name}({}){arrow} {{\n", args.join(", "));
    for line in &lines {
        code.push_str(&indent(line, 1));
        code.push('\n');
    }
    code.push('}');
    let mut uses = ctx.uses.clone();
    for ty in params.iter().map(|p| &p.ty).chain(std::iter::once(&ret)) {
        for model in models_in(ty).into_iter().filter(|m| *m != info.name) {
            uses.insert(schema.path(&model));
        }
    }
    if code.contains("Timestamp") {
        uses.insert("laravel::time::Timestamp".into());
    }
    let mut notes = ctx.notes.clone();
    for p in params.iter().filter(|p| p.refined) {
        notes.insert(format!("{}::{} types ${} as {} from the column it is compared with", info.name, method.name, p.php, p.ty));
    }
    let sig = Signature {
        name,
        is_async,
        receiver,
        params: params.iter().map(|p| (p.rust.clone(), p.ty.clone())).collect(),
        php_params: method.params.iter().map(|p| p.name.clone()).collect(),
        defaults: method.params.iter().map(|p| p.default.clone()).collect(),
        owned,
        nonnull: method.params.iter().map(|p| p.ty.as_deref().is_some_and(|t| matches!(t.trim(), "string" | "int" | "bool" | "float"))).collect(),
        ambient: ctx.ambient,
        ambient_request: ctx.ambient_request,
        ambient_session: ctx.ambient_session,
        fallible,
        ret,
    };
    if sig.ambient {
        notes.insert(format!("{}::{} takes the signed-in user as `auth_user` for Auth::user()", info.name, method.name));
    }
    if sig.ambient_session {
        notes.insert(format!("{}::{} takes the current session as `session` for session()", info.name, method.name));
    }
    if sig.ambient_request {
        notes.insert(format!("{}::{} takes the current request as `request` for request()/Cookie", info.name, method.name));
    }
    if let Some(once) = &once {
        let keyed = if once.uses.is_empty() { String::new() } else { format!(" keyed by ${}", once.uses.join(", $")) };
        notes.insert(format!("{}::{} memoizes once() for the request{keyed}", info.name, method.name));
    }
    Ok((sig, Emitted { code, php_lines: method.lines }, uses, notes))
}

fn coalesced_with_text(body: &[Stmt], param: &str) -> bool {
    let text = format!("{body:?}");
    text.contains(&format!("Binary(\"??\", Var(\"{param}\"), Str(")) || text.contains(&format!("Binary(\"??\", Var(\"{param}\"), Call(\"session\""))
}

fn body_use_ty(body: &[Stmt], param: &str) -> Option<Ty> {
    fn walk(e: &Expr, param: &str, out: &mut Vec<Option<Ty>>) {
        match e {
            Expr::Cast(t, inner) if matches!(&**inner, Expr::Var(v) if v == param) => out.push(match t.as_str() {
                "float" | "double" => Some(Ty::Float),
                "int" | "integer" => Some(Ty::Int("i64")),
                "string" => Some(Ty::StrRef),
                "bool" | "boolean" => Some(Ty::Bool),
                _ => None,
            }),
            Expr::Var(v) if v == param => out.push(None),
            Expr::Prop(r, _, _) | Expr::Unary(_, r) | Expr::Cast(_, r) | Expr::Throw(r) => walk(r, param, out),
            Expr::Method(r, _, args) => {
                walk(r, param, out);
                args.iter().for_each(|a| walk(&a.value, param, out));
            }
            Expr::Binary(_, l, r) | Expr::Assign(l, r) | Expr::AssignOp(_, l, r) => {
                walk(l, param, out);
                walk(r, param, out);
            }
            Expr::Ternary(c, a, b) => {
                walk(c, param, out);
                if let Some(a) = a {
                    walk(a, param, out);
                }
                walk(b, param, out);
            }
            Expr::Call(_, args) | Expr::Static(_, _, args) | Expr::New(_, args) => args.iter().for_each(|a| walk(&a.value, param, out)),
            Expr::Array(items) => items.iter().for_each(|(_, v)| walk(v, param, out)),
            _ => {}
        }
    }
    fn stmts(body: &[Stmt], param: &str, out: &mut Vec<Option<Ty>>) {
        for stmt in body {
            match stmt {
                Stmt::Expr(e) | Stmt::Return(Some(e)) => walk(e, param, out),
                Stmt::If(arms, otherwise) => {
                    for (c, b) in arms {
                        walk(c, param, out);
                        stmts(b, param, out);
                    }
                    if let Some(b) = otherwise {
                        stmts(b, param, out);
                    }
                }
                Stmt::Foreach(e, _, _, b) => {
                    walk(e, param, out);
                    stmts(b, param, out);
                }
                Stmt::Try(b, c) => {
                    stmts(b, param, out);
                    c.iter().for_each(|(_, _, b)| stmts(b, param, out));
                }
                _ => {}
            }
        }
    }
    let mut uses = Vec::new();
    stmts(body, param, &mut uses);
    let first = uses.first()?.clone()?;
    uses.iter().all(|u| u.as_ref() == Some(&first)).then_some(first)
}

fn assigned_prop(body: &[Stmt], param: &str) -> Option<String> {
    body.iter().find_map(|stmt| match stmt {
        Stmt::Expr(Expr::Assign(target, value)) => match (&**target, &**value) {
            (Expr::Prop(recv, prop, _), Expr::Var(v)) if v == param && matches!(&**recv, Expr::Var(t) if t == "this") => Some(prop.clone()),
            _ => None,
        },
        _ => None,
    })
}

fn assigned_names(body: &[Stmt]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    fn walk(stmts: &[Stmt], out: &mut BTreeSet<String>) {
        for stmt in stmts {
            match stmt {
                Stmt::Expr(Expr::Assign(t, _) | Expr::AssignOp(_, t, _)) => {
                    if let Expr::Var(v) = &**t {
                        out.insert(v.clone());
                    }
                }
                Stmt::If(arms, otherwise) => {
                    arms.iter().for_each(|(_, b)| walk(b, out));
                    if let Some(b) = otherwise {
                        walk(b, out);
                    }
                }
                Stmt::Try(b, c) => {
                    walk(b, out);
                    c.iter().for_each(|(_, _, b)| walk(b, out));
                }
                Stmt::Foreach(_, _, _, b) => walk(b, out),
                _ => {}
            }
        }
    }
    walk(body, &mut out);
    out
}

fn field_defaults(schema: &Schema, info: &ModelInfo) -> Result<String, Gap> {
    let mut fields = Vec::new();
    for (php, (rust, ty)) in &info.fields {
        let default = info.defaults.get(php);
        let value = match (ty, default) {
            (Ty::Decimal, Some(Expr::Int(n))) => format!("laravel::numeric::Decimal::from({n})"),
            (Ty::Decimal, Some(Expr::Float(f))) => format!("{:?}.parse::<laravel::numeric::Decimal>().unwrap_or_default()", f.to_string()),
            (Ty::Bool, Some(Expr::Bool(b))) => b.to_string(),
            (Ty::Str, Some(Expr::Str(v))) => format!("{}.to_owned()", rust_string(v)),
            (Ty::Decimal | Ty::Bool | Ty::Str | Ty::Int(_) | Ty::Float, _) => "Default::default()".into(),
            (Ty::Opt(_), _) => "None".into(),
            (Ty::Model(m), _) if schema.model(m).is_some_and(|i| i.plain) => "Default::default()".into(),
            (other, _) => return Err(Gap::Untyped(format!("no starting value for ${php} of {other}"))),
        };
        fields.push(format!("{rust}: {value}"));
    }
    Ok(fields.join(", "))
}

fn param_signature_ty(ty: &Ty, model: &str) -> String {
    match ty {
        Ty::Model(m) if m != model => format!("&{m}"),
        Ty::Opt(inner) if matches!(&**inner, Ty::Model(m) if m != model) => {
            let Ty::Model(m) = &**inner else { unreachable!() };
            format!("Option<&{m}>")
        }
        other => signature_ty(other, model),
    }
}

fn ends_in_returns(body: &[Stmt]) -> bool {
    match body.last() {
        Some(Stmt::Return(_) | Stmt::Expr(Expr::Throw(_))) => true,
        Some(Stmt::If(arms, Some(otherwise))) => arms.iter().all(|(_, b)| ends_in_returns(b)) && ends_in_returns(otherwise),
        _ => false,
    }
}

fn unify_returns(returns: &[Ty]) -> Result<Ty, Gap> {
    let mut ty: Option<Ty> = None;
    for r in returns {
        let r = r.owned();
        ty = match ty {
            None => Some(r),
            Some(t) if t == r => Some(t),
            Some(Ty::Other(e)) if e == "empty array" && matches!(r, Ty::Map(..) | Ty::List(_)) => Some(r),
            Some(t @ (Ty::Map(..) | Ty::List(_))) if matches!(&r, Ty::Other(e) if e == "empty array") => Some(t),
            Some(Ty::Json) if matches!(r, Ty::Map(..) | Ty::List(_)) => Some(r),
            Some(Ty::Opt(inner)) if *inner == Ty::Json && matches!(r, Ty::Map(..) | Ty::List(_)) => Some(r),
            Some(t @ (Ty::Map(..) | Ty::List(_))) if r == Ty::Json => Some(t),
            Some(Ty::Opt(inner)) if *inner == Ty::Infer => Some(if r.is_opt() { r } else { Ty::Opt(Box::new(r)) }),
            Some(t) if r == Ty::Opt(Box::new(Ty::Infer)) => Some(if t.is_opt() { t } else { Ty::Opt(Box::new(t)) }),
            Some(Ty::Opt(inner)) if *inner == r => Some(Ty::Opt(inner)),
            Some(t) if Ty::Opt(Box::new(t.clone())) == r => Some(r),
            Some(Ty::Int(_)) if matches!(r, Ty::Float | Ty::Decimal) => Some(r),
            Some(t @ (Ty::Float | Ty::Decimal)) if matches!(r, Ty::Int(_)) => Some(t),
            Some(t) => return Err(Gap::Untyped(format!("returns both {t} and {r}"))),
        };
    }
    Ok(ty.unwrap_or(Ty::Unit))
}

fn signature_ty(ty: &Ty, model: &str) -> String {
    match ty {
        Ty::Model(m) if m == model => "Self".into(),
        Ty::Opt(inner) => format!("Option<{}>", signature_ty(inner, model)),
        Ty::Models(m) if m == model => "Vec<Self>".into(),
        other => other.to_string(),
    }
}

fn merge(scaffold: &str, generated: Generated) -> String {
    let Generated { items, uses, extra, hooks } = generated;
    let scaffold = if hooks { with_hooks(scaffold) } else { scaffold.to_owned() };
    let scaffold = scaffold.as_str();
    if items.is_empty() && extra.is_empty() {
        return scaffold.to_owned();
    }
    let name = scaffold
        .lines()
        .find_map(|l| l.strip_prefix("pub struct "))
        .and_then(|l| l.split_whitespace().next())
        .unwrap_or_default()
        .to_owned();
    let existing: BTreeSet<String> = scaffold
        .lines()
        .filter_map(|l| l.strip_prefix("use ").and_then(|l| l.strip_suffix(';')))
        .map(str::to_owned)
        .collect();
    let (head, rest) = match scaffold.find("\n\n") {
        Some(i) => scaffold.split_at(i + 1),
        None => ("", scaffold),
    };
    let body: Vec<String> = items.iter().map(|i| indent(i, 1)).collect();
    let mut code = format!("{head}{extra_uses}{rest}", extra_uses = extra_uses(&extra_lines(&uses, &existing, &name)));
    if !body.is_empty() {
        let _ = write!(code, "\nimpl {name} {{\n{}\n}}\n", body.join("\n\n"));
    }
    for item in &extra {
        let _ = write!(code, "\n{item}\n");
    }
    code
}

fn extra_lines(uses: &BTreeSet<String>, existing: &BTreeSet<String>, name: &str) -> Vec<String> {
    uses.iter()
        .filter(|u| {
            let short = u.rsplit("::").next().unwrap_or(u);
            short != name && !existing.contains(*u) && !existing.contains(&format!("super::{short}"))
        })
        .map(|u| format!("use {u};\n"))
        .collect()
}

fn extra_uses(lines: &[String]) -> String {
    lines.concat()
}

fn with_hooks(scaffold: &str) -> String {
    if let Some(i) = scaffold.find("#[model(") {
        let mut code = scaffold.to_owned();
        code.insert_str(i + "#[model(".len(), "hooks, ");
        return code;
    }
    scaffold.replacen("#[model]", "#[model(hooks)]", 1)
}

pub fn print(report: &Report) {
    let emitted = report.emitted.len();
    let skipped = report.skipped.len();
    let php: usize = report.emitted.iter().map(|e| e.2).sum();
    let rust: usize = report.emitted.iter().map(|e| e.3).sum();
    println!("Models: {}", report.models);
    println!("Methods: {}", report.total);
    println!("  relationships covered by scaffold fields: {}", report.relations);
    println!("  emitted as typed Rust: {emitted}");
    println!("  framework hooks mapped to laravel-rust: {}", report.hooks.len());
    println!("  skipped: {skipped}");
    println!("Constants emitted: {}", report.consts);
    println!("Enums emitted: {}", report.enums);
    println!(
        "Lines: {php} PHP -> {rust} Rust ({:.2} Rust per PHP line)",
        if php == 0 { 0.0 } else { rust as f64 / php as f64 }
    );
    let dir_of = |unit: &str| report.dirs.get(unit).cloned().unwrap_or_else(|| "app/Models".into());
    println!("\nBy directory:");
    for (dir, total) in &report.dir_totals {
        let emitted: Vec<_> = report.emitted.iter().filter(|e| dir_of(&e.0) == *dir).collect();
        let php: usize = emitted.iter().map(|e| e.2).sum();
        let rust: usize = emitted.iter().map(|e| e.3).sum();
        let mut cats: BTreeMap<&str, usize> = BTreeMap::new();
        for (_, _, gap) in report.skipped.iter().filter(|s| dir_of(&s.0) == *dir) {
            *cats.entry(gap.category()).or_default() += 1;
        }
        let skipped: usize = cats.values().sum();
        let cats: Vec<String> = cats.iter().map(|(c, n)| format!("{c} {n}")).collect();
        let hooks = report.hooks.iter().filter(|h| dir_of(&h.0) == *dir).count();
        let extra = if dir == "app/Enums" {
            format!(", enums emitted {}", report.enums)
        } else if dir == "app/Models" {
            format!(", relationships {}, hooks mapped {hooks}", report.relations)
        } else if hooks > 0 {
            format!(", mapped to model events {hooks}")
        } else {
            String::new()
        };
        println!(
            "  {dir}: methods {total}, emitted {}{extra}, skipped {skipped} ({}), lines {php} PHP -> {rust} Rust ({:.2})",
            emitted.len(),
            cats.join(", "),
            if php == 0 { 0.0 } else { rust as f64 / php as f64 }
        );
    }
    let mut by_category: BTreeMap<&str, usize> = BTreeMap::new();
    let mut by_reason: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (model, method, gap) in &report.skipped {
        *by_category.entry(gap.category()).or_default() += 1;
        by_reason
            .entry(format!("{}: {}", gap.category(), gap.detail()))
            .or_default()
            .push(format!("{model}::{method}"));
    }
    println!("\nSkipped by category:");
    let mut categories: Vec<_> = by_category.into_iter().collect();
    categories.sort_by(|a, b| b.1.cmp(&a.1));
    for (category, n) in categories {
        println!("  {n:>3}  {category}");
    }
    println!("\nSkipped by reason:");
    let mut reasons: Vec<_> = by_reason.into_iter().collect();
    reasons.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
    for (reason, methods) in reasons {
        println!("  {:>3}  {reason}  [{}]", methods.len(), methods.join(", "));
    }
    println!("\nEmitted:");
    for (model, method, php, rust) in &report.emitted {
        println!("  {model}::{method}  ({php} PHP -> {rust} Rust lines)");
    }
    if !report.hooks.is_empty() {
        println!("\nFramework hooks mapped:");
        for (model, method, how) in &report.hooks {
            println!("  {model}::{method}: {how}");
        }
    }
    if !report.notes.is_empty() {
        println!("\nNotes:");
        for note in &report.notes {
            println!("  - {note}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session_schema() -> Schema {
        let mut info = ModelInfo {
            name: "UserSession".into(),
            key: "id".into(),
            is_model: true,
            ..Default::default()
        };
        info.fields.insert("id".into(), ("id".into(), Ty::Int("u64")));
        info.fields.insert("ulid".into(), ("ulid".into(), Ty::Ulid));
        info.fields.insert("expires_at".into(), ("expires_at".into(), Ty::Opt(Box::new(Ty::Timestamp))));
        let mut schema = Schema::default();
        schema.models.insert(info.name.clone(), info);
        schema
    }

    fn lower(php: &str) -> Result<String, Gap> {
        let schema = session_schema();
        let class = ast::parse_class(&format!("<?php class UserSession extends Model {{ {php} }}")).expect("class");
        let info = schema.model("UserSession").expect("model");
        lower_method(&schema, info, &class.methods[0], None, &BTreeMap::new()).map(|(_, e, _, _)| e.code)
    }

    #[test]
    fn lowers_a_static_finder_to_one_typed_query() {
        let code = lower(
            "public static function findValid(string $ulid): ?self { return self::where('ulid', $ulid)->where('expires_at', '>', now())->first(); }",
        )
        .expect("lowered");
        assert_eq!(
            code,
            "pub async fn find_valid(ulid: laravel::str::Ulid) -> laravel::Result<Option<Self>> {\n    Ok(Self::query()\n        .filter(Self::ulid.eq(ulid))\n        .filter(Self::expires_at.gt(crate::clock::now()))\n        .first().await?)\n}"
        );
    }

    #[test]
    fn drops_the_session_guard_and_its_imports() {
        let app = "use laravel::foundation::ApplicationBuilder;\nuse laravel::{Application, inertia, model};\n\nuse crate::models::User;\nuse crate::routes;\n\npub fn configure() -> ApplicationBuilder {\n    Application::configure()\n        .with_auth(|auth, _| {\n            auth.session::<model::Users<User>>();\n        })\n        .with_routing(routes::configure)\n}\n";
        assert_eq!(
            without_session_auth(app).expect("unwired"),
            "use laravel::foundation::ApplicationBuilder;\nuse laravel::{Application, inertia};\n\nuse crate::routes;\n\npub fn configure() -> ApplicationBuilder {\n    Application::configure()\n        .with_routing(routes::configure)\n}\n"
        );
        assert_eq!(without_session_auth("pub fn configure() {}\n"), None);
    }

    #[test]
    fn skips_an_unbound_call_instead_of_emitting_it() {
        let gap = lower("public function f() { return crc32($this->ulid); }").expect_err("skipped");
        assert_eq!(gap, Gap::Unbound("crc32()".into()));
    }
}
