use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use anyhow::Result;

use super::super::ast::{self, Expr};
use super::{AMBIENT, NOTIFY, Report, STORED, SUPPORT};
use crate::naming::rust_string;
use crate::probe::Probe;

pub(super) fn write(rust_app: &Path, php_app: &Path, outputs: &BTreeMap<String, String>, contexts: &str, probe: &Probe, report: &mut Report) -> Result<()> {
    let views = rust_app.join("resources/views");
    for (view, text) in outputs {
        let path = views.join(format!("{}.html", view.replace("::", "/").replace('.', "/")));
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, text)?;
    }
    let dir = rust_app.join("src/views");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("mod.rs"), SUPPORT)?;
    super::super::livewire::bind_view_seams(rust_app)?;
    std::fs::write(dir.join("stored.rs"), STORED)?;
    std::fs::write(dir.join("notify.rs"), NOTIFY)?;
    std::fs::write(dir.join("ambient.rs"), AMBIENT)?;
    if !dir.join("notifications.rs").exists() {
        std::fs::write(dir.join("notifications.rs"), "use super::notify::Template;\n")?;
    }
    let crate_dir = rust_app.join("crates/blade-jinja");
    std::fs::create_dir_all(crate_dir.join("src"))?;
    for (name, text) in BLADE_JINJA {
        std::fs::write(crate_dir.join(name), text)?;
    }
    let mut code = String::new();
    if contexts.contains("Option<Timestamp>") || contexts.contains(": Timestamp") {
        code.push_str("use laravel::time::Timestamp;\n\n");
    }
    code.push_str("pub const ROUTES: &[(&str, &str)] = &[\n");
    let mut seen = BTreeSet::new();
    for route in &probe.routes {
        if let Some(name) = &route.name
            && seen.insert(name.clone())
        {
            let _ = writeln!(code, "    ({}, {}),", rust_string(name), rust_string(&route.uri));
        }
    }
    code.push_str("];\n\n");
    code.push_str(contexts);
    std::fs::write(dir.join("context.rs"), code)?;
    add_module(rust_app, "views")?;
    configure_app(rust_app)?;
    dependencies(rust_app)?;
    copy_theme_builds(php_app, rust_app)?;
    let notes = write_lang(php_app, rust_app)?;
    report.notes.extend(notes);
    Ok(())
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

fn configure_app(rust_app: &Path) -> Result<()> {
    let path = rust_app.join("src/app.rs");
    let mut code = std::fs::read_to_string(&path)?;
    if !code.contains("crate::views::ambient::share_user") {
        code = code
            .replacen("            middleware.web(|web| {\n                web.append(", "            middleware.append(crate::views::ambient::share_guest);\n            middleware.web(|web| {\n                web.append(crate::views::ambient::share_user)\n                    .append(", 1);
    }
    if !code.contains("crate::views::configure") {
        code = code.replacen("Application::configure()\n", "Application::configure()\n        .with_views(crate::views::configure)\n", 1);
    }
    std::fs::write(path, code)?;
    Ok(())
}

const BLADE_JINJA: &[(&str, &str)] = &[
    ("Cargo.toml", include_str!("../../../crates/blade-jinja/Cargo.toml")),
    ("src/lib.rs", include_str!("../../../crates/blade-jinja/src/lib.rs")),
    ("src/lex.rs", include_str!("../../../crates/blade-jinja/src/lex.rs")),
    ("src/parse.rs", include_str!("../../../crates/blade-jinja/src/parse.rs")),
    ("src/translate.rs", include_str!("../../../crates/blade-jinja/src/translate.rs")),
];

fn dependencies(rust_app: &Path) -> Result<()> {
    let path = rust_app.join("Cargo.toml");
    let mut manifest = std::fs::read_to_string(&path)?;
    for (name, line) in [
        ("blade-jinja", "blade-jinja = { path = \"crates/blade-jinja\" }"),
        ("hmac", "hmac = \"0.12\""),
        ("sha1", "sha1 = \"0.10\""),
        ("sha2", "sha2 = \"0.10\""),
        ("hex", "hex = \"0.4\""),("comrak", "comrak = { version = \"1\", default-features = false }"), ("regex", "regex = \"1\""), ("form_urlencoded", "form_urlencoded = \"1\"")] {
        if !manifest.lines().any(|l| l.starts_with(&format!("{name} ="))) {
            manifest = manifest.replacen("[dependencies]\n", &format!("[dependencies]\n{line}\n"), 1);
        }
    }
    std::fs::write(path, manifest)?;
    Ok(())
}

pub(crate) fn write_lang(php_app: &Path, rust_app: &Path) -> Result<Vec<String>> {
    let mut notes = Vec::new();
    let dir = php_app.join("lang");
    let out = rust_app.join("lang");
    std::fs::create_dir_all(&out)?;
    let Ok(entries) = std::fs::read_dir(&dir) else { return Ok(notes) };
    let mut locales: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        if path.is_dir() {
            let lines = locales.entry(name.clone()).or_default();
            for file in std::fs::read_dir(&path).into_iter().flatten().flatten() {
                let file = file.path();
                if file.extension().is_none_or(|e| e != "php") {
                    continue;
                }
                let group = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let Ok(source) = std::fs::read_to_string(&file) else { continue };
                match ast::parse_return(&source) {
                    Some(Expr::Array(items)) => flatten(&group, &items, lines, &mut notes),
                    _ => notes.push(format!("lang/{name}/{group}.php is not a literal array")),
                }
            }
        } else if path.extension().is_some_and(|e| e == "json") {
            let text = std::fs::read_to_string(&path)?;
            let map: BTreeMap<String, serde_json::Value> = serde_json::from_str(&text).unwrap_or_default();
            let lines = locales.entry(name).or_default();
            for (k, v) in map {
                if let serde_json::Value::String(s) = v {
                    lines.insert(k, s);
                }
            }
        }
    }
    for (locale, lines) in locales {
        std::fs::write(out.join(format!("{locale}.json")), serde_json::to_string_pretty(&lines)?)?;
    }
    Ok(notes)
}

fn flatten(prefix: &str, items: &[(Option<Expr>, Expr)], out: &mut BTreeMap<String, String>, notes: &mut Vec<String>) {
    for (k, v) in items {
        let key = match k {
            Some(Expr::Str(k)) => k.clone(),
            Some(Expr::Int(i)) => i.to_string(),
            _ => continue,
        };
        let full = format!("{prefix}.{key}");
        match v {
            Expr::Str(s) => {
                out.insert(full, s.clone());
            }
            Expr::Array(inner) => flatten(&full, inner, out, notes),
            _ => notes.push(format!("translation {full} is not a literal string")),
        }
    }
}

fn copy_theme_builds(php_app: &Path, rust_app: &Path) -> Result<()> {
    for entry in std::fs::read_dir(php_app.join("public")).into_iter().flatten().flatten() {
        let dir = entry.path();
        if dir.join("manifest.json").is_file() {
            copy_dir(&dir, &rust_app.join("public").join(entry.file_name()))?;
        }
    }
    Ok(())
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_dir(&path, &to.join(entry.file_name()))?;
        } else {
            std::fs::copy(&path, to.join(entry.file_name()))?;
        }
    }
    Ok(())
}
