mod ast;
mod bind;
pub mod diff;
mod lower;
mod schema;
mod ty;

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
    let enums = load_enums(php_app);
    for model in &mut probe.models {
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
    write_support(rust_app)?;
    let mut report = Report::default();
    write_enums(&schema, rust_app, &mut report)?;
    let mut classes = BTreeMap::new();
    for model in &probe.models {
        if !schema.models.contains_key(&model.short) {
            continue;
        }
        let path = php_app.join("app/Models").join(format!("{}.php", model.short));
        let Ok(source) = std::fs::read_to_string(&path) else { continue };
        if let Some(class) = ast::parse_class(&source) {
            if let Some(info) = schema.models.get_mut(&model.short) {
                declare(info, &class);
                for c in &class.consts {
                    if let Some(value) = const_value(&c.value) {
                        info.consts.insert(c.name.clone(), value);
                    }
                }
            }
            classes.insert(model.short.clone(), class);
        }
    }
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
    let units: Vec<(&ModelInfo, &Pending<'_>)> = plans.iter().map(|(_, info, _, pending, _)| (*info, pending)).collect();
    let mut state = lower_all(&schema, &units, &mut report);
    for (model, info, class, pending, hooks) in plans {
        let impl_block = emit_unit(info, class, &pending, hooks, &mut state, rust_app, &mut report);
        let generated = models_gen::generate(model, &probe, &tables);
        let code = merge(&generated.code, impl_block);
        let file = rust_app.join(&generated.file);
        std::fs::write(&file, code).with_context(|| format!("writing {}", file.display()))?;
    }
    let mut input_notes = Vec::new();
    std::fs::write(
        rust_app.join("src/http/inputs.rs"),
        crate::codegen::inputs(&probe, &tables, &mut input_notes),
    )?;
    report.schema = schema;
    Ok(report)
}

fn load_enums(php_app: &Path) -> BTreeMap<String, Vec<(String, String)>> {
    let mut enums = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(php_app.join("app/Enums")) else { return enums };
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
        if let Some(cases) = cases.filter(|c| !c.is_empty()) {
            enums.insert(parsed.name, cases);
        }
    }
    enums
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

const SETTINGS_RS: &str = "use crate::models::Setting;

async fn value(key: &str) -> laravel::Result<Option<String>> {
    let Some(setting) = Setting::query()
        .filter(Setting::key.eq(key) & Setting::settingable_type.is_null())
        .first()
        .await?
    else {
        return Ok(None);
    };
    Ok(match setting.value {
        Some(value) if setting.encrypted => laravel::crypt::decrypt_string(&value).ok(),
        value => value,
    })
}

pub async fn text(key: &str) -> laravel::Result<Option<String>> {
    value(key).await
}

pub async fn flag(key: &str) -> laravel::Result<Option<bool>> {
    Ok(value(key).await?.map(|v| !v.is_empty() && v != \"0\"))
}
";

const SUPPORT_RS: &str = "pub fn ucfirst(text: &str) -> String {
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

fn write_support(rust_app: &Path) -> Result<()> {
    std::fs::write(rust_app.join("src/support.rs"), SUPPORT_RS)?;
    add_module(rust_app, "support")
}

fn write_settings(schema: &Schema, rust_app: &Path) -> Result<()> {
    if schema.settings.is_empty() || !schema.models.contains_key("Setting") {
        return Ok(());
    }
    std::fs::write(rust_app.join("src/settings.rs"), SETTINGS_RS)?;
    add_module(rust_app, "settings")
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
        let _ = writeln!(code, "}}\n\nimpl {name} {{\n    pub fn value(self) -> &'static str {{\n        match self {{");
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

fn lower_all(schema: &Schema, units: &[(&ModelInfo, &Pending<'_>)], report: &mut Report) -> Lowered {
    let mut state = Lowered { signatures: BTreeMap::new(), done: BTreeMap::new(), failures: BTreeMap::new() };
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
        if !progress {
            break;
        }
    }
    state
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
    if !out.creating.is_empty() {
        let mut code = format!(
            "impl laravel::model::Hooks for {} {{\n    async fn creating(draft: &mut laravel::model::Draft<Self>) -> laravel::Result<()> {{\n",
            info.name
        );
        for line in &out.creating {
            code.push_str(&indent(line, 2));
            code.push('\n');
        }
        code.push_str("        Ok(())\n    }\n}");
        extra.push(code);
    }
    extra.extend(out.listeners);
    let extra = extra.iter().map(|e| rustfmt_item(e, rust_app)).collect();
    Generated { items, uses, extra, hooks: !out.creating.is_empty() }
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
    if declared == "Attribute" {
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

fn accessor_body(stmts: &[Stmt]) -> Result<Vec<Stmt>, Gap> {
    let mut out = Vec::new();
    for stmt in stmts {
        match stmt {
            Stmt::Return(Some(Expr::Static(class, make, args))) if class == "Attribute" && make == "make" => {
                out.extend(getter(args)?);
            }
            Stmt::Return(Some(Expr::New(class, args))) if class == "Attribute" => out.extend(getter(args)?),
            Stmt::If(arms, otherwise) => {
                let mut new_arms = Vec::new();
                for (c, body) in arms {
                    new_arms.push((c.clone(), accessor_body(body)?));
                }
                let otherwise = match otherwise {
                    Some(b) => Some(accessor_body(b)?),
                    None => None,
                };
                out.push(Stmt::If(new_arms, otherwise));
            }
            other => out.push(other.clone()),
        }
    }
    Ok(out)
}

fn getter(args: &[Arg]) -> Result<Vec<Stmt>, Gap> {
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
    if !closure.params.is_empty() {
        return Err(Gap::Unsupported("accessor reading the raw attribute value".into()));
    }
    Ok(match &closure.body {
        Body::Expr(e) => vec![Stmt::Return(Some((**e).clone()))],
        Body::Block(stmts) => stmts.clone(),
    })
}

type LoweredMethod = (Signature, Emitted, BTreeSet<String>, BTreeSet<String>);

fn lower_method(
    schema: &Schema,
    info: &ModelInfo,
    method: &Method,
    attr: Option<&str>,
    signatures: &BTreeMap<String, Signature>,
) -> Result<LoweredMethod, Gap> {
    let body = if attr.is_some() { accessor_body(&method.body)? } else { method.body.clone() };
    let mut params = Vec::new();
    for p in &method.params {
        let mut ty = param_ty(p.ty.as_deref(), &info.name)?;
        if ty == Ty::Infer {
            ty = match &p.default {
                Some(Expr::Str(_)) => Ty::StrRef,
                Some(Expr::Int(_)) => Ty::Int("i64"),
                Some(Expr::Float(_)) => Ty::Float,
                Some(Expr::Bool(_)) => Ty::Bool,
                _ => Ty::Infer,
            };
        }
        if let (Some(Expr::Int(_)), Ty::Float | Ty::Opt(_)) | (Some(Expr::Null), Ty::Opt(_)) = (&p.default, &ty) {
        } else if p.default.is_some() && !matches!(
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
    let declared = return_ty(method.returns.as_deref(), &info.name)?;
    let declared = declared.map(|t| match t {
        Ty::Model(m) if m == "Self" => Ty::Model(info.name.clone()),
        Ty::Opt(inner) if matches!(&*inner, Ty::Model(m) if m == "Self") => Ty::Opt(Box::new(Ty::Model(info.name.clone()))),
        other => other,
    });
    let mut first = Ctx::new(schema, info, signatures, method.is_static, params, declared.clone(), &body);
    first.body(&body)?;
    let is_async = first.is_async;
    let params = first.params.clone();
    if let Some(p) = params.iter().find(|p| p.ty == Ty::Infer) {
        return Err(Gap::Untyped(format!("parameter ${}", p.php)));
    }
    let ret = match &declared {
        Some(t) => t.clone(),
        None => unify_returns(&first.returns)?,
    };
    let mut ctx = Ctx::new(schema, info, signatures, method.is_static, params.clone(), Some(ret.clone()), &body);
    ctx.is_async = is_async;
    let mut lines = ctx.body(&body)?;
    for (i, (local, code)) in ctx.hoisted.iter().enumerate() {
        lines.insert(i, format!("let {local} = {code};"));
    }
    if ret != Ty::Unit && !matches!(body.last(), Some(Stmt::Return(_))) && !ends_in_returns(&body) {
        return Err(Gap::Unsupported("implicit null return".into()));
    }
    if ret == Ty::Unit && is_async {
        lines.push("Ok(())".into());
    }
    let receiver = if method.is_static {
        Receiver::None
    } else if ctx.mut_self {
        Receiver::Mut
    } else {
        Receiver::Ref
    };
    let mut name = method_name(attr.unwrap_or(&method.name));
    if info.taken(&name) {
        name = format!("{name}_{}", if attr.is_some() { "attribute" } else { "value" });
    }
    let mut args: Vec<String> = match receiver {
        Receiver::None => Vec::new(),
        Receiver::Ref => vec!["&self".into()],
        Receiver::Mut => vec!["&mut self".into()],
    };
    for p in &params {
        args.push(format!("{}: {}", p.rust, signature_ty(&p.ty, &info.name)));
    }
    let ret_code = signature_ty(&ret, &info.name);
    let ret_code = if is_async { format!("laravel::Result<{ret_code}>") } else { ret_code };
    let vis = if method.visibility == "public" { "pub " } else { "" };
    let asyncness = if is_async { "async " } else { "" };
    let arrow = if ret_code == "()" { String::new() } else { format!(" -> {ret_code}") };
    let mut code = format!("{vis}{asyncness}fn {name}({}){arrow} {{\n", args.join(", "));
    for line in &lines {
        code.push_str(&indent(line, 1));
        code.push('\n');
    }
    code.push('}');
    let mut uses = ctx.uses.clone();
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
        ret,
    };
    Ok((sig, Emitted { code, php_lines: method.lines }, uses, notes))
}

fn ends_in_returns(body: &[Stmt]) -> bool {
    match body.last() {
        Some(Stmt::Return(_)) => true,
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
            "pub async fn find_valid(ulid: laravel::str::Ulid) -> laravel::Result<Option<Self>> {\n    Ok(Self::query()\n        .filter(Self::ulid.eq(ulid))\n        .filter(Self::expires_at.gt(laravel::now()))\n        .first().await?)\n}"
        );
    }

    #[test]
    fn skips_an_unbound_call_instead_of_emitting_it() {
        let gap = lower("public function f() { return md5($this->ulid); }").expect_err("skipped");
        assert_eq!(gap, Gap::Unbound("md5()".into()));
    }
}
