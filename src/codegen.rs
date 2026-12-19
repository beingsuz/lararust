//! `scaffold`: a Laravel for Rust app generated from a Laravel PHP one, with every route pending
//! behind the front door until it is ported.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::migrations::{self, TableDef};
use crate::models_gen;
use crate::naming::{class_basename, ident, rust_string, snake};
use crate::probe::{Probe, Route};
use crate::rules;
use crate::state::{State, Status, Unit};

pub const FRONT_DOOR: &str = include_str!("../assets/front_door.rs");
pub const PENDING: &str = "// lararust: pending";
pub const PROXY_NOTE: &str = "The front door forwards unported routes to PHP, so PHP sees every client at the front door's address. Add that address to the PHP app's trusted proxies (Laravel's trustProxies, or the app's own setting such as Paymenter's trusted_proxies) so request()->ip() is the client's again: IP rate limits, API key IP allowlists, session IP pinning and audit and login IPs all depend on it.";

pub struct Report {
    pub files: Vec<String>,
    pub notes: Vec<String>,
}

pub fn scaffold(php_app: &Path, rust_app: &Path, skeleton: &Path, probe: &Probe) -> Result<Report> {
    if rust_app.join("Cargo.toml").exists() {
        bail!("{} already holds a Cargo project", rust_app.display());
    }
    copy_dir(skeleton, rust_app)?;
    let mut report = Report {
        files: Vec::new(),
        notes: Vec::new(),
    };
    patch_project(php_app, rust_app)?;
    crate::php_time::apply(php_app, rust_app)?;

    let migrations = migrations::load_all(php_app)?;
    let tables = migrations::replay(&migrations);
    for entry in std::fs::read_dir(rust_app.join("database/migrations"))? {
        let path = entry?.path();
        let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        if path.extension().is_some_and(|e| e == "rs") && stem != "mod" {
            std::fs::remove_file(&path)?;
        }
    }
    for migration in &migrations {
        let (code, notes) = migrations::to_rust(migration);
        let file = format!("database/migrations/{}.rs", migration.name);
        write(rust_app, &file, &code, &mut report)?;
        report
            .notes
            .extend(notes.into_iter().map(|n| format!("{file}: {n}")));
    }

    let mut model_mods = Vec::new();
    for model in &probe.models {
        if !tables.contains_key(&model.table) {
            report.notes.push(format!(
                "{}: no migration creates table `{}`; skipped",
                model.short, model.table
            ));
            continue;
        }
        if model.authenticatable
            && tables[&model.table].column("remember_token").is_none()
        {
            write(
                rust_app,
                "database/migrations/9999_12_31_235959_lararust_remember_token.rs",
                &format!(
                    "use laravel::db::Transaction;\n\npub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {{\n    tx.schema()\n        .alter({}, |table| {{\n            table.remember_token();\n        }})\n        .await\n}}\n",
                    crate::naming::rust_string(&model.table)
                ),
                &mut report,
            )?;
        }
        let generated = models_gen::generate(model, probe, &tables);
        write(rust_app, &generated.file, &generated.code, &mut report)?;
        report.notes.extend(generated.notes);
        model_mods.push(models_gen::module_name(model));
    }
    let mut mods = String::new();
    for m in &model_mods {
        let _ = writeln!(mods, "mod {m};");
    }
    mods.push('\n');
    for (m, model) in model_mods
        .iter()
        .zip(probe.models.iter().filter(|m| tables.contains_key(&m.table)))
    {
        let _ = writeln!(mods, "pub use {m}::{};", model.short);
    }
    write(rust_app, "src/models/mod.rs", &mods, &mut report)?;
    if !model_mods.iter().any(|m| m == "user") {
        let _ = std::fs::remove_file(rust_app.join("src/models/user.rs"));
    }
    write(
        rust_app,
        "database/seeders/mod.rs",
        "use laravel::db::seeder;\n\n#[seeder(default, without_events)]\npub async fn database() -> laravel::Result<()> {\n    Ok(())\n}\n",
        &mut report,
    )?;

    let inputs = inputs(probe, &tables, &mut report.notes);
    write(rust_app, "src/http/inputs.rs", &inputs, &mut report)?;
    write(rust_app, "src/http/front_door.rs", FRONT_DOOR, &mut report)?;
    write(
        rust_app,
        "src/http/mod.rs",
        "pub mod front_door;\npub mod handlers;\npub mod inputs;\npub mod middleware;\n",
        &mut report,
    )?;

    let units = units(probe);
    let mut handler_files: BTreeMap<String, Vec<&Unit>> = BTreeMap::new();
    for unit in &units {
        handler_files
            .entry(unit.file.clone())
            .or_default()
            .push(unit);
    }
    let mut handler_mods = vec!["welcome".to_owned()];
    for (file, units) in &handler_files {
        let mut code = String::from("use laravel::prelude::*;\n");
        let mut seen = Vec::new();
        for unit in units {
            let function = unit.handler.rsplit("::").next().unwrap_or_default();
            if seen.contains(&function) {
                continue;
            }
            seen.push(function);
            code.push('\n');
            code.push_str(&pending_handler(function, unit.php_source.as_deref()));
        }
        write(rust_app, file, &code, &mut report)?;
        let module = Path::new(file)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if !handler_mods.contains(&module) {
            handler_mods.push(module);
        }
    }
    handler_mods.sort();
    let handlers_mod: String = handler_mods
        .iter()
        .map(|m| format!("pub mod {m};\n"))
        .collect();
    write(
        rust_app,
        "src/http/handlers/mod.rs",
        &handlers_mod,
        &mut report,
    )?;
    write(
        rust_app,
        "src/routes/api.rs",
        &api_routes(&units),
        &mut report,
    )?;
    write(
        rust_app,
        "src/routes/web.rs",
        WEB_ROUTES,
        &mut report,
    )?;
    write(
        rust_app,
        "src/routes/front_door.rs",
        &front_door_routes(&units),
        &mut report,
    )?;
    register_front_door(rust_app)?;
    yield_public_files(php_app, rust_app)?;

    for route in probe.app_routes() {
        if route.uri.contains('?') {
            report.notes.push(format!(
                "{}: optional route parameters need two Rust routes",
                route.key()
            ));
        }
        if route.domain.is_some() {
            report.notes.push(format!(
                "{}: domain routing needs porting by hand",
                route.key()
            ));
        }
    }
    for (kind, classes) in [
        ("job", &probe.jobs),
        ("mail", &probe.mails),
        ("notification", &probe.notifications),
        ("event", &probe.events),
        ("listener", &probe.listeners),
        ("policy", &probe.policies),
        ("command", &probe.commands),
    ] {
        for class in classes {
            report.notes.push(format!(
                "{kind} {}: port with the agent (`lararust port`) or by hand",
                class.short
            ));
        }
    }

    let state = State {
        php_app: php_app.canonicalize()?,
        units,
        rules: Vec::new(),
        ignore: crate::state::Ignore::defaults(),
    };
    state.save(rust_app)?;
    report.files.push(crate::state::FILE.to_owned());
    Ok(report)
}

fn write(root: &Path, file: &str, code: &str, report: &mut Report) -> Result<()> {
    let path = root.join(file);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, code).with_context(|| format!("writing {}", path.display()))?;
    report.files.push(file.to_owned());
    Ok(())
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    for entry in walkdir::WalkDir::new(from).into_iter().filter_entry(|e| {
        let name = e.file_name().to_string_lossy();
        !(e.depth() > 0
            && matches!(
                name.as_ref(),
                ".git" | "target" | "node_modules" | "vendor" | ".env"
            ))
    }) {
        let entry = entry?;
        let relative = entry.path().strip_prefix(from)?;
        let target = to.join(relative);
        if entry.file_type().is_dir() {
            std::fs::create_dir_all(&target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

fn patch_project(php_app: &Path, rust_app: &Path) -> Result<()> {
    let cargo = rust_app.join("Cargo.toml");
    let mut text = std::fs::read_to_string(&cargo)?;
    let name = php_app
        .canonicalize()?
        .file_name()
        .map(|n| snake(&n.to_string_lossy()).replace('_', "-"))
        .unwrap_or_else(|| "app".into());
    text = regex::Regex::new(r#"(?m)^name = ".*"$"#)?
        .replacen(&text, 1, format!("name = \"{name}\""))
        .into_owned();
    for feature in ["database-sqlite", "database-mysql"] {
        if !text.contains(feature) {
            text = text.replacen(
                "\"database-postgres\"",
                &format!("\"database-postgres\", \"{feature}\""),
                1,
            );
        }
    }
    std::fs::write(&cargo, text)?;

    let database = rust_app.join("src/config/database.rs");
    if database.exists() {
        let text = std::fs::read_to_string(&database)?;
        let text = regex::Regex::new(r#"ConnectionConfig::new\("postgres[^"]*"\)"#)?
            .replace(
                &text,
                "ConnectionConfig::new(\"sqlite://storage/app/database.sqlite?mode=rwc\")",
            )
            .replace("\"postgres\",", "\"sqlite\",");
        std::fs::write(&database, text)?;
    }

    let example = rust_app.join(".env.example");
    let mut env = std::fs::read_to_string(&example).unwrap_or_default();
    let set = |env: &mut String, key: &str, value: &str| {
        let re = regex::Regex::new(&format!(r"(?m)^{key}=.*$")).expect("valid regex");
        if re.is_match(env) {
            *env = re.replace(env, format!("{key}={value}")).into_owned();
        } else {
            env.push_str(&format!("\n{key}={value}\n"));
        }
    };
    set(&mut env, "DB_CONNECTION", "sqlite");
    set(
        &mut env,
        "DATABASE_URL",
        "sqlite://storage/app/database.sqlite?mode=rwc",
    );
    set(&mut env, "LARAVEL_PHP_URL", "http://127.0.0.1:8001");
    if !regex::Regex::new(r"(?m)^APP_KEY=\S+")?.is_match(&env) {
        set(&mut env, "APP_KEY", &app_key()?);
    }
    std::fs::write(&example, &env)?;
    std::fs::write(rust_app.join(".env"), &env)?;
    std::fs::create_dir_all(rust_app.join("storage/app"))?;
    for test in ["tests/welcome.rs", "tests/api.rs"] {
        let _ = std::fs::remove_file(rust_app.join(test));
    }
    Ok(())
}

fn app_key() -> Result<String> {
    use base64::Engine as _;
    let mut bytes = [0u8; 32];
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom")?, &mut bytes)?;
    Ok(format!(
        "base64:{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

/// One unit per application route, each with its handler file and function.
pub fn units(probe: &Probe) -> Vec<Unit> {
    let mut units = Vec::new();
    let mut closures = 0;
    for route in probe.app_routes() {
        let (file, function) = match (route.controller.as_deref(), route.method.as_deref()) {
            (Some(controller), Some(method)) => {
                let resource = snake(class_basename(controller).trim_end_matches("Controller"));
                let resource = if resource.is_empty() {
                    "home".to_owned()
                } else {
                    crate::naming::plural(&resource)
                };
                let function = if method == "__invoke" {
                    "show".to_owned()
                } else {
                    ident(method)
                };
                (format!("src/http/handlers/{resource}.rs"), function)
            }
            _ => {
                closures += 1;
                let path: Vec<&str> = route
                    .uri
                    .split('/')
                    .filter(|s| !s.is_empty() && !s.starts_with('{') && *s != "api")
                    .collect();
                let base = if path.is_empty() {
                    "home".to_owned()
                } else {
                    snake(&path.join("_"))
                };
                let verb = route
                    .verbs()
                    .first()
                    .map(|v| v.to_lowercase())
                    .unwrap_or_default();
                let _ = closures;
                (
                    "src/http/handlers/closures.rs".to_owned(),
                    ident(&format!("{verb}_{base}")),
                )
            }
        };
        let module = Path::new(&file)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        units.push(Unit {
            key: route.key(),
            methods: route.verbs().iter().map(|s| s.to_string()).collect(),
            uri: route.uri.clone(),
            rust_path: rust_path(route),
            handler: format!("{module}::{function}"),
            file,
            php_source: route
                .source
                .as_ref()
                .map(|s| format!("{}:{}-{}", s.file, s.start, s.end)),
            status: Status::Pending,
        });
    }
    units
}

fn rust_path(route: &Route) -> String {
    let uri = route.uri.trim_start_matches('/');
    let uri = if route.is_api() {
        uri.strip_prefix("api").unwrap_or(uri)
    } else {
        uri
    };
    let uri = uri.replace('?', "");
    format!("/{}", uri.trim_start_matches('/'))
}

pub fn pending_handler(function: &str, php_source: Option<&str>) -> String {
    let source = php_source
        .map(|s| format!("// Ported from {s}\n"))
        .unwrap_or_default();
    format!(
        "{source}pub async fn {function}(request: laravel::axum::extract::Request) -> laravel::Result<Response> {{\n    {PENDING}\n    crate::http::front_door::forward(request).await\n}}\n"
    )
}

fn route_lines(units: &[Unit], api: bool, indent: &str) -> (String, String) {
    let mut body = String::new();
    let mut imports = std::collections::BTreeSet::new();
    for unit in units {
        let is_api = unit.uri == "api" || unit.uri.starts_with("api/");
        if is_api != api {
            continue;
        }
        imports.insert(unit.handler.split("::").next().unwrap_or_default().to_owned());
        for method in &unit.methods {
            let _ = writeln!(
                body,
                "{indent}route.{}({}, {});",
                method.to_lowercase(),
                rust_string(&unit.rust_path),
                unit.handler
            );
        }
    }
    let imports = if imports.is_empty() {
        String::new()
    } else {
        let list: Vec<String> = imports.into_iter().collect();
        format!("\nuse crate::http::handlers::{{{}}};\n", list.join(", "))
    };
    (body, imports)
}

fn api_routes(units: &[Unit]) -> String {
    let (body, imports) = route_lines(units, true, "    ");
    format!(
        "use laravel::prelude::*;\n{imports}\npub fn routes(route: &mut Router) {{\n{body}\n    route.fallback(crate::http::front_door::forward);\n}}\n"
    )
}

pub const WEB_ROUTES: &str = "use laravel::prelude::*;\n\npub fn routes(_route: &mut Router) {}\n";

fn front_door_routes(units: &[Unit]) -> String {
    let (body, imports) = route_lines(units, false, "        ");
    let mut code = String::from("use laravel::http::middleware::LimitBody;\nuse laravel::prelude::*;\n\nuse crate::http::front_door::forward;");
    code.push_str(&imports);
    code.push_str("\npub fn routes(route: &mut Router) {\n    route.middleware(LimitBody::megabytes(64)).group(|route| {\n");
    code.push_str(&body);
    code.push_str("        route.any(\"/{*path}\", forward);\n");
    code.push_str("        route.fallback(forward);\n    });\n}\n");
    code
}

fn yield_public_files(php_app: &Path, rust_app: &Path) -> Result<()> {
    for entry in std::fs::read_dir(rust_app.join("public"))? {
        let path = entry?.path();
        if path.is_file() && path.file_name().is_some_and(|name| php_app.join("public").join(name).is_file()) {
            std::fs::remove_file(path)?;
        }
    }
    Ok(())
}

fn register_front_door(rust_app: &Path) -> Result<()> {
    let app = rust_app.join("src/app.rs");
    let code = std::fs::read_to_string(&app)?;
    if !code.contains("routes::front_door::routes") {
        let api = regex::Regex::new(r"(?m)^([ \t]*)\.api\(routes::api::routes\)")?;
        let Some(found) = api.captures(&code) else {
            bail!("{} doesn't register routes::api::routes", app.display());
        };
        let line = format!("{}\n{}.routes(routes::front_door::routes)", &found[0], &found[1]);
        std::fs::write(&app, code.replacen(&found[0], &line, 1))?;
    }
    let code = std::fs::read_to_string(&app)?;
    let anchor = ".with_middleware(|middleware, _| {\n";
    if !code.contains("crate::http::front_door::root") && code.contains(anchor) {
        let line = format!("{anchor}            middleware.prepend(crate::http::front_door::root);\n");
        std::fs::write(&app, code.replacen(anchor, &line, 1))?;
    }
    let mods = rust_app.join("src/routes/mod.rs");
    let code = std::fs::read_to_string(&mods)?;
    let mut lines: Vec<&str> = code.lines().filter(|l| !l.trim().is_empty()).collect();
    if !lines.contains(&"pub mod front_door;") {
        lines.push("pub mod front_door;");
        lines.sort_unstable();
        std::fs::write(&mods, format!("{}\n", lines.join("\n")))?;
    }
    Ok(())
}

pub fn inputs(probe: &Probe, tables: &BTreeMap<String, TableDef>, notes: &mut Vec<String>) -> String {
    let mut code = String::from("#![allow(dead_code)]\n");
    let mut uses = std::collections::BTreeSet::new();
    let mut structs = String::new();
    let mut taken = std::collections::BTreeSet::new();
    for request in &probe.form_requests {
        let mut name = request.short.trim_end_matches("Request").to_owned();
        if taken.contains(&name) {
            let prefix = request
                .class
                .split('\\')
                .rev()
                .skip(1)
                .find(|s| !matches!(*s, "Requests" | "Http"))
                .unwrap_or("Other");
            name = format!("{prefix}{name}");
        }
        taken.insert(name.clone());
        let model = guess_model(&name, probe);
        let types = model
            .map(|m| models_gen::field_types(m, probe, tables))
            .unwrap_or_default();
        let fills = model.filter(|_| request.rules.keys().all(|field| types.contains_key(field)));
        let mut fields = String::new();
        for (field, rules) in &request.rules {
            if field.contains('.') || field.contains('*') {
                notes.push(format!(
                    "{}: nested field `{field}` needs a nested input struct",
                    request.short
                ));
                continue;
            }
            let column = types
                .get(field)
                .filter(|(t, _)| !t.contains("PasswordHash"))
                .map(|(t, n)| (t.as_str(), *n));
            let translated = rules::field(field, rules, probe, column);
            for note in &translated.notes {
                notes.push(format!("{}: {note}", request.short));
            }
            for attr in &translated.attrs {
                for model in probe
                    .models
                    .iter()
                    .filter(|m| attr.contains(&format!("({}::", m.short)))
                {
                    uses.insert(model.short.clone());
                }
            }
            if !translated.attrs.is_empty() {
                let _ = writeln!(fields, "    #[validate({})]", translated.attrs.join(", "));
            }
            if translated.rust_name.trim_start_matches("r#") != field {
                let _ = writeln!(fields, "    #[serde(rename = {})]", rust_string(field));
            }
            let _ = writeln!(
                fields,
                "    pub {}: {},",
                translated.rust_name,
                translated
                    .ty
                    .replace("Sometimes<", "laravel::validation::Sometimes<")
            );
        }
        let authorize = request.authorize.as_deref().unwrap_or("return true;");
        let authorization = if authorize.contains("return true") {
            "anyone"
        } else if authorize.contains("auth()") || authorize.contains("user()") {
            "authenticated"
        } else {
            "anyone"
        };
        if authorization == "anyone" && !authorize.contains("return true") {
            notes.push(format!(
                "{}: authorize() needs porting into ValidatesRequest",
                request.short
            ));
        }
        let input = match fills {
            Some(model) => {
                uses.insert(model.short.clone());
                format!("#[laravel::input(fills = {})]", model.short)
            }
            None => "#[laravel::input]".to_owned(),
        };
        let _ = write!(
            structs,
            "\n{input}\n#[validate({authorization})]\npub struct {name} {{\n{fields}}}\n"
        );
    }
    if !uses.is_empty() {
        let _ = writeln!(
            code,
            "\nuse crate::models::{{{}}};",
            uses.into_iter().collect::<Vec<_>>().join(", ")
        );
    }
    if structs.contains("Timestamp>") || structs.contains(": Timestamp") {
        code.push_str("\nuse laravel::time::Timestamp;\n");
    }
    code.push_str(&structs);
    code
}

fn guess_model<'a>(input: &str, probe: &'a Probe) -> Option<&'a crate::probe::Model> {
    let mut best: Option<&crate::probe::Model> = None;
    for model in &probe.models {
        if input.ends_with(&model.short) && best.is_none_or(|b| model.short.len() > b.short.len()) {
            best = Some(model);
        }
    }
    best
}

pub fn default_skeleton() -> PathBuf {
    std::env::var("LARARUST_SKELETON")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            let home = std::env::var("HOME").unwrap_or_default();
            PathBuf::from(home).join(".cache/lararust/skeleton")
        })
}
