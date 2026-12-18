use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::{php, phpx};

const TRACE_PHP: &str = r#"<?php
[$script, $app, $uris] = $argv;
define('LARAVEL_START', microtime(true));
require $app . '/vendor/autoload.php';
$application = require $app . '/bootstrap/app.php';
$kernel = $application->make(Illuminate\Contracts\Http\Kernel::class);
foreach (json_decode($uris, true) as $uri) {
    $request = Illuminate\Http\Request::create($uri, 'GET');
    try {
        $response = $kernel->handle($request);
        $kernel->terminate($request, $response);
    } catch (Throwable $e) {
    }
}
echo "\n__LARARUST__" . json_encode(get_included_files());
"#;

const MAIN_RS: &str = include_str!("../assets/app_main.rs");

pub struct Built {
    pub files: usize,
    pub packages: usize,
    pub unsupported: usize,
}

fn trace(php_app: &Path, uris: &[String]) -> Result<Vec<PathBuf>> {
    let script = std::env::temp_dir().join(format!("lararust-trace-{}.php", std::process::id()));
    std::fs::write(&script, TRACE_PHP)?;
    let database = std::env::temp_dir().join(format!("lararust-trace-{}.sqlite", std::process::id()));
    php::fresh_database(php_app, &database, true)?;
    let output = php::command(php_app, &database)
        .arg(&script)
        .arg(php_app)
        .arg(serde_json::to_string(uris)?)
        .output()?;
    let _ = std::fs::remove_file(&script);
    let text = String::from_utf8_lossy(&output.stdout);
    let payload = text
        .rsplit_once("__LARARUST__")
        .map(|(_, p)| p.trim())
        .with_context(|| format!("trace failed:\n{}", String::from_utf8_lossy(&output.stderr)))?;
    let files: Vec<String> = serde_json::from_str(payload)?;
    Ok(files.into_iter().map(PathBuf::from).collect())
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    walkdir::WalkDir::new(dir)
        .into_iter()
        .filter_map(Result::ok)
        .map(|e| e.into_path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "php"))
        .collect()
}

fn package_of(relative: &str) -> String {
    let parts: Vec<&str> = relative.split('/').collect();
    match parts.as_slice() {
        ["vendor", vendor, package, ..] => format!("{vendor}/{package}"),
        _ => "app".to_owned(),
    }
}

fn crate_name(package: &str) -> String {
    format!("phpapp-{}", package.replace(['/', '.', '_'], "-").to_ascii_lowercase())
}

pub fn run(php_app: &Path, out: &Path, uris: &[String], runtime_crates: &Path) -> Result<Built> {
    let php_app = php_app.canonicalize()?;
    println!("Generating Laravel's caches in PHP");
    for command in ["package:discover", "config:cache", "view:cache"] {
        let _ = Command::new(php::php_binary()).arg("artisan").arg(command).current_dir(&php_app).output();
    }
    println!("Tracing the files real requests load");
    let traced = trace(&php_app, uris);
    let _ = Command::new(php::php_binary()).arg("artisan").arg("config:clear").current_dir(&php_app).output();
    let traced = traced?;
    let mut files: BTreeSet<PathBuf> = traced.into_iter().filter(|p| p.starts_with(&php_app)).collect();
    for dir in ["app", "config", "routes", "bootstrap", "lang", "extensions", "storage/framework/views", "themes"] {
        let root = php_app.join(dir);
        files.extend(walk(&root).into_iter().filter(|p| !p.to_string_lossy().ends_with(".blade.php")));
    }
    files.insert(php_app.join("public/index.php"));
    files.retain(|p| p.exists());
    let mut traits = phpx::Traits::new();
    for file in &files {
        phpx::collect_traits(&String::from_utf8_lossy(&std::fs::read(file).unwrap_or_default()), &mut traits);
    }
    let mut packages: BTreeMap<String, Vec<(String, phpx::FileOut)>> = BTreeMap::new();
    let mut unsupported = 0;
    for file in &files {
        let relative = file.strip_prefix(&php_app)?.display().to_string();
        let source = String::from_utf8_lossy(&std::fs::read(file)?).into_owned();
        let options = phpx::Options {
            host: "__host".into(),
            file_id: relative.clone(),
            traits: traits.clone(),
            runtime_requires: true,
        };
        let translated = phpx::translate(&source, &options);
        unsupported += translated.unsupported.len();
        for item in &translated.unsupported {
            eprintln!("{relative}: {item}");
        }
        packages.entry(package_of(&relative)).or_default().push((relative, translated));
    }
    if packages.is_empty() {
        bail!("no PHP files found");
    }
    let out = std::path::absolute(out)?;
    let crates = std::path::absolute(runtime_crates)?;
    std::fs::create_dir_all(out.join("packages"))?;
    let mut members = Vec::new();
    let mut dependencies = String::new();
    let mut registrations = String::new();
    for (package, translated) in &packages {
        let name = crate_name(package);
        write_package(&out.join("packages").join(&name), &name, translated, &crates)?;
        members.push(format!("\"packages/{name}\""));
        let _ = writeln!(dependencies, "{name} = {{ path = \"packages/{name}\" }}");
        let _ = writeln!(registrations, "    {}::register();", name.replace('-', "_"));
    }
    std::fs::create_dir_all(out.join("src"))?;
    std::fs::write(
        out.join("Cargo.toml"),
        format!(
            "[package]\nname = \"php-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n[workspace]\nmembers = [\".\", {}]\n\n[dependencies]\nphp-rt = {{ path = {:?} }}\npaymenter-ext = {{ path = {:?} }}\nphp-pdo = {{ path = {:?} }}\ntiny_http = \"0.12\"\ntokio = {{ version = \"1\", features = [\"rt\"] }}\n{dependencies}\n[profile.dev]\ndebug = 0\n",
            members.join(", "),
            crates.join("php-rt").display().to_string(),
            crates.join("paymenter-ext").display().to_string(),
            crates.join("php-pdo").display().to_string()
        ),
    )?;
    std::fs::write(
        out.join("src/main.rs"),
        MAIN_RS.replace("__REGISTER__", &registrations).replace("__ROOT__", &php_app.display().to_string()),
    )?;
    Ok(Built { files: files.len(), packages: packages.len(), unsupported })
}

fn write_package(dir: &Path, name: &str, translated: &[(String, phpx::FileOut)], crates: &Path) -> Result<()> {
    std::fs::create_dir_all(dir.join("src"))?;
    std::fs::write(
        dir.join("Cargo.toml"),
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n[dependencies]\nphp-rt = {{ path = {:?} }}\npaymenter-ext = {{ path = {:?} }}\n",
            crates.join("php-rt").display().to_string(),
            crates.join("paymenter-ext").display().to_string()
        ),
    )?;
    let mut lib = String::from(
        "#![allow(unused_mut, unused_variables, unused_assignments, unreachable_code, unused_braces, unused_parens, non_snake_case, non_camel_case_types, dead_code, unused_imports, clippy::all)]\nuse paymenter_ext::host as __host;\n\n",
    );
    let mut register = String::from("pub fn register() {\n");
    for (relative, file) in translated {
        let module = format!("f_{}", phpx::rust_ident(relative));
        let _ = writeln!(lib, "pub mod {module} {{\nuse super::__host;\n");
        for class in &file.classes {
            lib.push_str(&class.rust);
            let _ = writeln!(register, "    {module}::{}::register();", phpx::rust_ident(&class.name));
        }
        if let Some(main) = &file.main {
            lib.push_str(main);
            let _ = writeln!(
                register,
                "    paymenter_ext::classes::register_file({relative:?}, {module}::file_{});",
                phpx::rust_ident(relative)
            );
        } else {
            let _ = writeln!(register, "    paymenter_ext::classes::register_file({relative:?}, paymenter_ext::classes::declarations_only);");
        }
        for (qualified, ident) in &file.functions {
            let _ = writeln!(register, "    paymenter_ext::classes::register_function({qualified:?}, {module}::{ident});");
        }
        lib.push_str("}\n\n");
    }
    register.push_str("}\n");
    lib.push_str(&register);
    std::fs::write(dir.join("src/lib.rs"), lib)?;
    Ok(())
}

pub fn build(out: &Path) -> Result<()> {
    let status = Command::new("cargo")
        .args(["build", "--release", "--jobs", "4"])
        .current_dir(out)
        .status()?;
    if !status.success() {
        bail!("the compiled app does not build");
    }
    Ok(())
}
