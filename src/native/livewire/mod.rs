pub(crate) mod blade;
mod class;
mod emit;
mod hook;
mod rules;
mod runtime;
mod types;
mod view;

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use anyhow::Result;

use self::class::LwClass;
use self::emit::Unit;
use super::lower::Gap;
use crate::naming::{ident, rust_string};
use crate::probe::Probe;

const SUPPORT: &str = include_str!("support.rs.in");

#[derive(Debug)]
pub struct Outcome {
    pub class: String,
    pub name: String,
    pub php_lines: usize,
    pub result: Result<Generated, Gap>,
}

#[derive(Debug)]
pub struct Generated {
    pub rust_lines: usize,
    pub route: Option<Result<String, Gap>>,
}

#[derive(Debug, Default)]
pub struct Report {
    pub outcomes: Vec<Outcome>,
    pub notes: BTreeSet<String>,
}

struct PageRoute {
    registration: String,
    handler: String,
}

pub fn run(php_app: &Path, rust_app: &Path) -> Result<Report> {
    super::views::run(php_app, rust_app)?;
    let models = super::run(php_app, rust_app)?;
    let probe: Probe = serde_json::from_str(&std::fs::read_to_string(rust_app.join(".lararust/probe.json"))?)?;
    let found = super::views::discover(php_app);
    let facts = super::views::facts(&probe, php_app);
    let views = view::Views::new(&found.lib, &models.schema, &models.signatures, &facts);
    let listened = listened(php_app);
    let numbers = number_settings(php_app);
    let env = emit::Env { numbers: &numbers, schema: &models.schema, views: &views, listened: &listened };
    let mut report = Report::default();
    let mut units = Vec::new();
    let mut classes: Vec<LwClass> = class::load_all(php_app);
    classes.extend(class::load_extensions(php_app));
    let mut counted = BTreeSet::new();
    for class in &classes {
        let name = emit::livewire_name(&class.fqcn);
        let php_lines = class.php_lines + view_lines(php_app, class);
        let result = if class.fqcn.starts_with("App\\Livewire\\") {
            emit::component(&env, class)
        } else {
            Err(Gap::Unsupported("an extension component, registered by its extension's service provider, which the native extension pipeline does not load".into()))
        };
        let outcome = match result {
            Ok(unit) => {
                report.notes.extend(unit.notes.iter().cloned());
                let page = probe
                    .routes
                    .iter()
                    .find(|r| r.controller.as_deref() == Some(class.fqcn.as_str()) && r.methods.iter().any(|m| m == "GET"))
                    .map(|route| page_route(route, &unit));
                let route = page.as_ref().map(|p| p.as_ref().map(|p| p.registration.clone()).map_err(Clone::clone));
                let fresh: usize = unit.templates.iter().filter(|(v, _)| counted.insert((*v).clone())).map(|(_, t)| t.lines().count()).sum();
                let lines = unit.lines + fresh + page.as_ref().and_then(|p| p.as_ref().ok()).map_or(0, |p| p.handler.lines().count() + 1);
                units.push((unit, page.and_then(Result::ok)));
                Ok(Generated { rust_lines: lines, route })
            }
            Err(gap) => Err(gap),
        };
        report.outcomes.push(Outcome { class: class.fqcn.clone(), name, php_lines, result: outcome });
    }
    let page = views.page().map_err(|gap| anyhow::anyhow!("layouts.app for Livewire pages: {}: {}", gap.category(), gap.detail()))?;
    write(rust_app, &probe, &units, &page)?;
    Ok(report)
}

fn number_settings(php_app: &Path) -> std::collections::BTreeMap<String, i64> {
    let mut out = std::collections::BTreeMap::new();
    let Ok(source) = std::fs::read_to_string(php_app.join("app/Classes/Settings.php")) else { return out };
    let mut rest = source.as_str();
    while let Some(i) = rest.find("'name' => '") {
        rest = &rest[i + 11..];
        let name = rest.split('\'').next().unwrap_or_default().to_owned();
        let block = &rest[..rest.find("'name' => '").unwrap_or(rest.len())];
        if block.contains("'type' => 'number'")
            && let Some(j) = block.find("'default' => ")
            && let Ok(value) = block[j + 13..].split(|c: char| !c.is_ascii_digit() && c != '-').next().unwrap_or_default().parse()
        {
            out.insert(name, value);
        }
    }
    out
}

fn listened(php_app: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for dir in ["app/Listeners", "app/Providers", "app/Observers", "extensions"] {
        for entry in walkdir::WalkDir::new(php_app.join(dir)).into_iter().flatten() {
            if entry.path().extension().is_none_or(|e| e != "php") {
                continue;
            }
            let Ok(source) = std::fs::read_to_string(entry.path()) else { continue };
            for line in source.lines() {
                if let Some(name) = line.trim().strip_prefix("use ").and_then(|l| l.strip_suffix(';')) {
                    out.insert(name.split(" as ").next().unwrap_or(name).trim_start_matches('\\').to_owned());
                }
            }
        }
    }
    out
}

fn view_lines(php_app: &Path, class: &LwClass) -> usize {
    let Some(render) = class.func("render") else { return 0 };
    let text = format!("{:?}", render.method.body);
    let marker = "Call(\"view\", [Arg { name: None, value: Str(\"";
    let Some(start) = text.find(marker) else { return 0 };
    let Some(view) = text[start + marker.len()..].split('"').next() else { return 0 };
    let path = php_app.join("themes/default/views").join(format!("{}.blade.php", view.replace('.', "/")));
    std::fs::read_to_string(path).map(|s| s.lines().filter(|l| !l.trim().is_empty()).count()).unwrap_or(0)
}

fn page_route(route: &crate::probe::Route, unit: &Unit) -> Result<PageRoute, Gap> {
    if !route.binding_fields.is_empty() {
        return Err(Gap::Unsupported(format!("route model binding on /{}", route.uri)));
    }
    let mut guards = Vec::new();
    let mut auth = false;
    for middleware in &route.middleware {
        match middleware.rsplit('\\').next().unwrap_or(middleware) {
            "web" => {}
            "guest" => guards.push("crate::livewire::guest(&request)"),
            "auth" => auth = true,
            "MustVerfiyEmail" => guards.push("crate::livewire::must_verify_email(&request)"),
            other => return Err(Gap::Unbound(format!("route middleware {other} on /{}", route.uri))),
        }
    }
    let function = ident(&unit.module);
    let mut args = Vec::new();
    match route.parameters.as_slice() {
        [] => {}
        [one] => args.push(format!("Params({}): Params<String>", ident(one))),
        many => {
            let names: Vec<String> = many.iter().map(|p| ident(p)).collect();
            args.push(format!("Params(({})): Params<({})>", names.join(", "), vec!["String"; many.len()].join(", ")));
        }
    }
    args.push("request: Request".into());
    let mut body = String::new();
    for guard in &guards {
        let _ = writeln!(body, "    if let Some(response) = {guard}.await? {{\n        return Ok(response);\n    }}");
    }
    let map = if route.parameters.is_empty() {
        "serde_json::Map::new()".to_owned()
    } else {
        let entries: Vec<String> = route.parameters.iter().map(|p| format!("({}.to_owned(), serde_json::Value::String({}))", rust_string(p), ident(p))).collect();
        format!("serde_json::Map::from_iter([{}])", entries.join(", "))
    };
    let title = unit.layout.title.clone().map_or_else(|| "None".to_owned(), |t| format!("Some({t})"));
    let _ = write!(
        body,
        "    let layout = crate::livewire::Layout {{ title: {title}, sidebar: {} }};\n    crate::livewire::page(request, components::{}::{}::default(), {map}, layout).await",
        unit.layout.sidebar, unit.module, unit.rust
    );
    let marker = if route.name.as_deref() == Some("login") { "#[laravel::auth::page(login)]\n" } else { "" };
    let handler = format!("{marker}pub async fn {function}({}) -> laravel::Result<Response> {{\n{body}\n}}\n", args.join(", "));
    let path = rust_string(&format!("/{}", route.uri.trim_start_matches('/')));
    let registration = if auth { format!("route.get({path}, handlers::{function}).middleware(Authenticate);") } else { format!("route.get({path}, handlers::{function});") };
    Ok(PageRoute { registration, handler })
}

fn write(rust_app: &Path, probe: &Probe, units: &[(Unit, Option<PageRoute>)], page: &view::Converted) -> Result<()> {
    let dir = rust_app.join("src/livewire");
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    std::fs::create_dir_all(dir.join("components"))?;
    let views_dir = rust_app.join("resources/views/livewire");
    if views_dir.exists() {
        std::fs::remove_dir_all(&views_dir)?;
    }
    std::fs::write(dir.join("support.rs"), SUPPORT)?;
    runtime::ship(rust_app)?;
    let mut mods = String::new();
    for (unit, _) in units {
        std::fs::write(dir.join(format!("components/{}.rs", unit.module)), &unit.code)?;
        let _ = writeln!(mods, "pub mod {};", unit.module);
        for (view, text) in &unit.templates {
            let path = rust_app.join("resources/views").join(format!("{}.html", view.replace('.', "/")));
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(path, text)?;
        }
    }
    std::fs::write(dir.join("components/mod.rs"), mods)?;
    for (view, text) in &page.outputs {
        let path = rust_app.join("resources/views").join(format!("{}.html", view.replace('.', "/")));
        if !path.exists() || view == &page.view {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(path, text)?;
        }
    }
    let user = if page.call.contains("auth_user") { "    let auth_user: Option<crate::models::User> = request.user().await?;\n    let auth_user = auth_user.as_ref();\n" } else { "" };
    std::fs::write(
        dir.join("page.rs"),
        format!(
            "use laravel::prelude::*;\n{}\nuse super::Layout;\n\npub async fn layout({}: &Request, layout: &Layout) -> laravel::Result<laravel::view::View> {{\n{user}    let context = {};\n    Ok(view(LivewirePage::VIEW, context))\n}}\n{}",
            if page.code.contains("Timestamp") { "use laravel::time::Timestamp;\n" } else { "" },
            if user.is_empty() { "_request" } else { "request" },
            page.call,
            page.code
        ),
    )?;
    let pages: Vec<&PageRoute> = units.iter().filter_map(|(_, p)| p.as_ref()).collect();
    let mut code = String::from("pub mod components;\nmod handlers;\nmod page;\nmod support;\n\n");
    if pages.iter().any(|p| p.registration.contains("Authenticate")) {
        code.push_str("use laravel::auth::Authenticate;\n");
    }
    code.push_str("use laravel::prelude::*;\n\npub use support::*;\n\n");
    let registered: Vec<String> = units.iter().map(|(u, _)| format!("        components::{}::{},", u.module, u.rust)).collect();
    let _ = write!(code, "livewire::components! {{\n    pub struct Components {{\n{}\n    }}\n}}\n\n", registered.join("\n"));
    code.push_str("pub const ROUTES: &[(&str, &str)] = &[\n");
    let mut seen = BTreeSet::new();
    for route in &probe.routes {
        if let Some(name) = &route.name
            && !name.starts_with("filament.")
            && !name.starts_with("livewire.")
            && seen.insert(name.clone())
        {
            let _ = writeln!(code, "    ({}, {}),", rust_string(name), rust_string(&format!("/{}", route.uri.trim_start_matches('/'))));
        }
    }
    code.push_str("];\n\npub fn routes(route: &mut Router) {\n");
    let mut handlers = String::from("use laravel::prelude::*;\n\nuse super::components;\n");
    for page in &pages {
        let _ = writeln!(code, "    {}", page.registration);
        let _ = write!(handlers, "\n{}", page.handler);
    }
    code.push_str("}\n");
    std::fs::write(dir.join("mod.rs"), code)?;
    std::fs::write(dir.join("handlers.rs"), handlers)?;
    add_module(rust_app)?;
    hook_routes(rust_app)?;
    bind_view_seams(rust_app)?;
    Ok(())
}

fn add_module(rust_app: &Path) -> Result<()> {
    let lib = rust_app.join("src/lib.rs");
    let code = std::fs::read_to_string(&lib)?;
    if !code.lines().any(|l| l.trim() == "pub mod livewire;") {
        std::fs::write(&lib, format!("pub mod livewire;\n{code}"))?;
    }
    let app = rust_app.join("src/app.rs");
    let code = std::fs::read_to_string(&app)?;
    if !code.contains("LivewireServiceProvider") {
        let provider = "        .with_providers(|providers| {\n            providers.add(\n                livewire::LivewireServiceProvider::<crate::livewire::Components>::new()\n                    .update_uri(\"/paymenter/update\")\n                    .release(\"a-a-a\")\n                    .progress_color(\"hsl(var(--color-primary))\"),\n            );\n        })\n";
        std::fs::write(&app, code.replacen("Application::configure()\n", &format!("Application::configure()\n{provider}"), 1))?;
    }
    Ok(())
}

pub(crate) fn bind_view_seams(rust_app: &Path) -> Result<()> {
    if !rust_app.join("src/livewire/mod.rs").exists() {
        return Ok(());
    }
    let path = rust_app.join("src/views/mod.rs");
    let Ok(code) = std::fs::read_to_string(&path) else { return Ok(()) };
    let kept: Vec<&str> = code
        .lines()
        .filter(|l| !["\"livewire_styles\"", "\"livewire_scripts\"", "\"livewire_script_config\""].iter().any(|seam| l.contains(&format!("add_function({seam}"))))
        .collect();
    std::fs::write(path, format!("{}\n", kept.join("\n")))?;
    Ok(())
}

fn hook_routes(rust_app: &Path) -> Result<()> {
    let path = rust_app.join("src/routes/web.rs");
    let Ok(code) = std::fs::read_to_string(&path) else { return Ok(()) };
    if code.contains("crate::livewire::routes(route);") {
        return Ok(());
    }
    let code = code.replacen("(_route: &mut Router) {}", "(route: &mut Router) {\n}", 1);
    let Some(i) = code.rfind('}') else { return Ok(()) };
    std::fs::write(path, format!("{}    crate::livewire::routes(route);\n{}", &code[..i], &code[i..]))?;
    Ok(())
}

pub fn print(report: &Report) {
    let generated = report.outcomes.iter().filter(|o| o.result.is_ok()).count();
    println!("Livewire components: {}, generated {generated}, skipped {}", report.outcomes.len(), report.outcomes.len() - generated);
    let (mut php, mut rust) = (0, 0);
    for outcome in &report.outcomes {
        match &outcome.result {
            Ok(done) => {
                php += outcome.php_lines;
                rust += done.rust_lines;
                let route = match &done.route {
                    None => "no page route".to_owned(),
                    Some(Ok(_)) => "native page route".to_owned(),
                    Some(Err(gap)) => format!("page route forwarded to PHP: {}", gap.detail()),
                };
                println!("  ok    {} ({}): {} PHP lines -> {} lines; {route}", outcome.name, outcome.class, outcome.php_lines, done.rust_lines);
            }
            Err(gap) => println!("  skip  {} ({}): {}: {}", outcome.name, outcome.class, gap.category(), gap.detail()),
        }
    }
    if php > 0 {
        println!("\nGenerated Rust and template lines per PHP line (class + view): {rust} / {php} = {:.2}", rust as f64 / php as f64);
    }
    if !report.notes.is_empty() {
        println!("\nNotes:");
        for note in &report.notes {
            println!("  - {note}");
        }
    }
}
