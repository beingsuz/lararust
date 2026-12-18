use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::phpx::{self, ClassOut};

const SKIP_DIRS: &[&str] = &["vendor", "node_modules", "resources", "views", "lang", "tests", "public"];

#[derive(Debug, Serialize)]
pub struct Report {
    pub extension: String,
    pub kind: String,
    pub crate_name: String,
    pub classes: Vec<String>,
    pub class: String,
    pub methods: Vec<String>,
    pub meta: std::collections::BTreeMap<String, String>,
    pub unsupported: Vec<String>,
}

fn php_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = walkdir::WalkDir::new(dir)
        .into_iter()
        .filter_entry(|e| !(e.file_type().is_dir() && SKIP_DIRS.contains(&e.file_name().to_string_lossy().as_ref())))
        .filter_map(Result::ok)
        .map(|e| e.into_path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "php") && !p.to_string_lossy().ends_with(".blade.php"))
        .collect();
    files.sort();
    files
}

fn kind_of(class: &ClassOut) -> Option<&'static str> {
    match class.parent.as_deref()? {
        p if p.eq_ignore_ascii_case("App\\Classes\\Extension\\Server") => Some("Server"),
        p if p.eq_ignore_ascii_case("App\\Classes\\Extension\\Gateway") => Some("Gateway"),
        p if p.eq_ignore_ascii_case("App\\Classes\\Extension\\Extension") => Some("Other"),
        _ => None,
    }
}

fn crate_name(kind: &str, name: &str) -> String {
    format!("pext-{}-{}", kind.to_ascii_lowercase(), crate::naming::snake(name).replace('_', "-"))
}

pub fn convert(dir: &Path, out: &Path, runtime_crates: &Path) -> Result<Report> {
    let files = php_files(dir);
    if files.is_empty() {
        bail!("no PHP files in {}", dir.display());
    }
    let mut classes = Vec::new();
    let mut mains = Vec::new();
    let mut functions: Vec<(String, String)> = Vec::new();
    let mut unsupported = Vec::new();
    let mut traits = phpx::Traits::new();
    for file in &files {
        phpx::collect_traits(&String::from_utf8_lossy(&std::fs::read(file).unwrap_or_default()), &mut traits);
    }
    for file in &files {
        let source = String::from_utf8_lossy(&std::fs::read(file).with_context(|| format!("reading {}", file.display()))?).into_owned();
        let relative = file.strip_prefix(dir).unwrap_or(file).display().to_string();
        let options = phpx::Options { host: "__host".into(), file_id: relative.clone(), traits: traits.clone(), runtime_requires: false, ref_methods: Default::default() };
        let translated = phpx::translate(&source, &options);
        unsupported.extend(translated.unsupported.into_iter().map(|u| format!("{relative}: {u}")));
        classes.extend(translated.classes);
        for (qualified, ident) in &translated.functions {
            functions.push((qualified.clone(), ident.clone()));
        }
        if let Some(main) = translated.main {
            mains.push((relative, main));
        }
    }
    let main = classes
        .iter()
        .find(|c| kind_of(c).is_some())
        .with_context(|| format!("no class extending Server, Gateway or Extension in {}", dir.display()))?;
    let kind = kind_of(main).unwrap_or("Other").to_owned();
    let name = main.name.clone();
    let crate_name = crate_name(&kind, &name);
    let meta = main.meta.clone();
    let main_class = main.fqcn.clone();
    let main_methods = main.methods.clone();
    std::fs::create_dir_all(out.join("src"))?;
    let runtime_crates = std::path::absolute(runtime_crates)?;
    std::fs::write(
        out.join("Cargo.toml"),
        format!(
            "[package]\nname = \"{crate_name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n[workspace]\n\n[dependencies]\nphp-rt = {{ path = {:?} }}\npaymenter-ext = {{ path = {:?} }}\n",
            runtime_crates.join("php-rt").display().to_string(),
            runtime_crates.join("paymenter-ext").display().to_string()
        ),
    )?;
    std::fs::write(out.join("src/lib.rs"), lib_rs(&classes, &mains, &functions, &meta, &kind))?;
    let report = Report {
        extension: name,
        kind,
        crate_name,
        classes: classes.iter().map(|c| c.fqcn.clone()).collect(),
        class: main_class,
        methods: main_methods,
        meta,
        unsupported,
    };
    std::fs::write(out.join("lararust-report.json"), serde_json::to_string_pretty(&report)?)?;
    Ok(report)
}

fn lib_rs(
    classes: &[ClassOut],
    mains: &[(String, String)],
    functions: &[(String, String)],
    meta: &std::collections::BTreeMap<String, String>,
    kind: &str,
) -> String {
    let mut out = String::from(
        "#![allow(unused_mut, unused_variables, unused_assignments, unreachable_code, unused_braces, unused_parens, non_snake_case, clippy::all)]\n\nuse paymenter_ext::host as __host;\n\n",
    );
    for class in classes {
        out.push_str(&class.rust);
        out.push('\n');
    }
    for (_, main) in mains {
        out.push_str(main);
        out.push('\n');
    }
    let files: Vec<String> = mains
        .iter()
        .map(|(path, _)| format!("({path:?}, file_{} as paymenter_ext::classes::Constructor)", phpx::rust_ident(path)))
        .collect();
    let _ = writeln!(out, "pub const FILES: &[(&str, paymenter_ext::classes::Constructor)] = &[{}];", files.join(", "));
    let _ = writeln!(out, "pub const KIND: &str = {kind:?};");
    let main = classes.iter().find(|c| kind_of(c).is_some());
    let _ = writeln!(out, "pub const CLASS: &str = {:?};", main.map(|c| c.fqcn.as_str()).unwrap_or_default());
    let meta_items: Vec<String> = meta.iter().map(|(k, v)| format!("({k:?}, {v:?})")).collect();
    let _ = writeln!(out, "pub const META: &[(&str, &str)] = &[{}];\n", meta_items.join(", "));
    out.push_str("pub fn register() {\n    for (path, run) in FILES {\n        paymenter_ext::classes::register_file(path, *run);\n    }\n");
    for (qualified, ident) in functions {
        let _ = writeln!(out, "    paymenter_ext::classes::register_function({qualified:?}, {ident});");
        let _ = writeln!(out, "    {ident}_meta();");
    }
    for class in classes {
        let ident = class.rust_name.clone();
        let _ = writeln!(
            out,
            "    {ident}::register();"
        );
    }
    out.push_str("}\n");
    out
}
