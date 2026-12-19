use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use anyhow::Result;

use super::super::ast::{self, Expr};
use super::{Report, SUPPORT};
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
    let code = std::fs::read_to_string(&path)?;
    if code.contains("crate::views::configure") {
        return Ok(());
    }
    let code = code.replacen("Application::configure()\n", "Application::configure()\n        .with_views(crate::views::configure)\n", 1);
    std::fs::write(path, code)?;
    Ok(())
}

fn dependencies(rust_app: &Path) -> Result<()> {
    let path = rust_app.join("Cargo.toml");
    let mut manifest = std::fs::read_to_string(&path)?;
    for (name, line) in [("comrak", "comrak = { version = \"1\", default-features = false }"), ("regex", "regex = \"1\""), ("form_urlencoded", "form_urlencoded = \"1\"")] {
        if !manifest.lines().any(|l| l.starts_with(&format!("{name} ="))) {
            manifest = manifest.replacen("[dependencies]\n", &format!("[dependencies]\n{line}\n"), 1);
        }
    }
    std::fs::write(path, manifest)?;
    Ok(())
}

fn write_lang(php_app: &Path, rust_app: &Path) -> Result<Vec<String>> {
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
