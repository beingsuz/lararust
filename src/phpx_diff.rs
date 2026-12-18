use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::phpx;

const PHP_HARNESS: &str = r#"<?php
set_error_handler(function ($no, $str) { if (!(error_reporting() & $no)) { return false; } throw new ErrorException($str); });
function lararust_norm($v) {
    if (is_float($v)) { return ['__float' => var_export($v, true)]; }
    if (is_array($v)) { return array_map('lararust_norm', $v); }
    if ($v instanceof UnitEnum) { return ['__enum' => get_class($v) . '::' . $v->name]; }
    if (is_object($v)) { return ['__class' => get_class($v)]; }
    return $v;
}
$out = [];
foreach (array_slice($argv, 1) as $file) {
    require_once $file;
}
foreach (get_declared_classes() as $class) {
    if (!str_starts_with($class, 'Cases\\') || !method_exists($class, 'run')) { continue; }
    try { $out[$class] = ['result' => lararust_norm((new $class())->run())]; }
    catch (Throwable $e) { $out[$class] = ['exception' => ['class' => get_class($e), 'message' => $e->getMessage()]]; }
}
ksort($out);
echo "\n__LARARUST__" . json_encode($out);
"#;

const RUST_MAIN: &str = r#"
fn norm<'a>(value: php_rt::Value) -> php_rt::BoxFuture<'a, serde_json::Value> {
    Box::pin(async move {
        match &value {
            php_rt::Value::Float(f) => serde_json::json!({"__float": php_rt::builtins::var_export_float(*f)}),
            php_rt::Value::Array(items) => {
                let mut pairs = Vec::new();
                for (k, v) in items.iter() {
                    pairs.push((k.to_string(), norm(v.clone()).await));
                }
                if items.is_list() {
                    serde_json::Value::Array(pairs.into_iter().map(|(_, v)| v).collect())
                } else {
                    serde_json::Value::Object(pairs.into_iter().collect())
                }
            }
            php_rt::Value::Object(o) if o.get("__enum_case").truthy() => {
                serde_json::json!({"__enum": format!("{}::{}", o.class(), o.get("name").to_php_string())})
            }
            php_rt::Value::Object(o) => serde_json::json!({"__class": o.class()}),
            other => other.to_json(),
        }
    })
}

fn main() {
    paymenter_ext::install(std::sync::Arc::new(paymenter_ext::runtime::NullRuntime));
    php_rt::sapi::set_root("__ROOT__");
    register();
    let mut out = serde_json::Map::new();
    pollster::block_on(async {
        for file in TOP_FILES {
            let _ = paymenter_ext::host::require_once(file).await;
        }
        for class in CASES {
            let outcome = async {
                let object = paymenter_ext::host::new_object(class, vec![]).await?;
                object.call("run", vec![]).await
            }
            .await;
            let entry = match outcome {
                Ok(v) => serde_json::json!({"result": norm(v).await}),
                Err(e) => serde_json::json!({"exception": {"class": e.class(), "message": e.message()}}),
            };
            out.insert(class.to_string(), entry);
        }
    });
    println!("\n__LARARUST__{}", serde_json::Value::Object(out));
}
"#;

fn marker(stdout: &[u8]) -> Result<Value> {
    let text = String::from_utf8_lossy(stdout);
    let payload = text.rsplit_once("__LARARUST__").map(|(_, p)| p.trim()).with_context(|| text.to_string())?;
    Ok(serde_json::from_str(payload)?)
}

pub fn run(dir: &Path, runtime_crates: &Path) -> Result<(usize, usize)> {
    let mut files: Vec<_> = walkdir::WalkDir::new(dir)
        .into_iter()
        .filter_map(|e| e.ok().map(|e| e.into_path()))
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "php"))
        .collect();
    files.sort();
    let top_level: Vec<_> = files.iter().filter(|p| p.parent() == Some(dir)).cloned().collect();
    let work = std::env::temp_dir().join("lararust-phpx-diff");
    std::fs::create_dir_all(work.join("src"))?;
    let mut code = String::from(
        "#![allow(unused_mut, unused_variables, unused_assignments, unreachable_code, unused_braces, unused_parens, non_snake_case, non_camel_case_types, dead_code, clippy::all)]\nuse paymenter_ext::host as __host;\n",
    );
    let mut cases = Vec::new();
    let mut registrations = String::new();
    let mut unsupported = Vec::new();
    let mut top_files = Vec::new();
    let mut traits = phpx::Traits::new();
    let mut ref_methods = std::collections::BTreeSet::new();
    for file in &files {
        let source = std::fs::read_to_string(file)?;
        let id = file.strip_prefix(dir).unwrap_or(file).display().to_string();
        phpx::collect_traits_from(&source, &id, &mut traits);
        phpx::collect_ref_methods(&source, &mut ref_methods);
    }
    let ref_methods = std::sync::Arc::new(ref_methods);
    for file in &files {
        let source = std::fs::read_to_string(file)?;
        let id = file.strip_prefix(dir).unwrap_or(file).display().to_string();
        let translated = phpx::translate(&source, &phpx::Options { host: "__host".into(), file_id: id.clone(), traits: traits.clone(), runtime_requires: false, ref_methods: ref_methods.clone() });
        unsupported.extend(translated.unsupported.iter().map(|u| format!("{id}: {u}")));
        let module = phpx::rust_ident(&id);
        let _ = writeln!(code, "pub mod {module} {{\nuse super::__host;\n");
        for class in &translated.classes {
            code.push_str(&class.rust);
            let ident = class.rust_name.clone();
            let _ = writeln!(
                registrations,
                "    {module}::{ident}::register();"
            );
            if class.fqcn.starts_with("Cases\\") && class.methods.iter().any(|m| m == "run") {
                cases.push(class.fqcn.clone());
            }
        }
        if let Some(main) = &translated.main {
            code.push_str(main);
            if file.parent() == Some(dir) {
                top_files.push(id.clone());
            }
            let _ = writeln!(registrations, "    paymenter_ext::classes::register_file({id:?}, {module}::file_{});", phpx::rust_ident(&id));
        }
        for (qualified, ident, mask) in &translated.ref_functions {
            let _ = writeln!(registrations, "    paymenter_ext::classes::register_function_refs({qualified:?}, {module}::{ident}, &[{mask}]);");
        }
        for (qualified, ident) in &translated.functions {
            let _ = writeln!(registrations, "    paymenter_ext::classes::register_function({qualified:?}, {module}::{ident});");
            let _ = writeln!(registrations, "    {module}::{ident}_meta();");
        }
        code.push_str("}\n");
    }
    for item in &unsupported {
        println!("unsupported: {item}");
    }
    cases.sort();
    let _ = writeln!(code, "fn register() {{\n{registrations}}}");
    let _ = writeln!(code, "const TOP_FILES: &[&str] = &[{}];", top_files.iter().map(|c| format!("{c:?}")).collect::<Vec<_>>().join(", "));
    let _ = writeln!(code, "const CASES: &[&str] = &[{}];", cases.iter().map(|c| format!("{c:?}")).collect::<Vec<_>>().join(", "));
    code.push_str(&RUST_MAIN.replace("__ROOT__", &std::path::absolute(dir)?.display().to_string()));
    std::fs::write(work.join("src/main.rs"), code)?;
    let crates = std::path::absolute(runtime_crates)?;
    std::fs::write(
        work.join("Cargo.toml"),
        format!(
            "[package]\nname = \"phpx-diff\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n[workspace]\n\n[dependencies]\nphp-rt = {{ path = {:?} }}\npaymenter-ext = {{ path = {:?} }}\nserde_json = {{ version = \"1\", features = [\"preserve_order\"] }}\npollster = \"0.4\"\n",
            crates.join("php-rt").display().to_string(),
            crates.join("paymenter-ext").display().to_string()
        ),
    )?;
    let build = Command::new("cargo").args(["build", "--quiet"]).current_dir(&work).output()?;
    if !build.status.success() {
        bail!("translated cases do not compile:\n{}", String::from_utf8_lossy(&build.stderr));
    }
    let rust = marker(&Command::new(work.join("target/debug/phpx-diff")).output()?.stdout)?;
    let harness = work.join("harness.php");
    std::fs::write(&harness, PHP_HARNESS)?;
    let absolute: Vec<_> = top_level.iter().map(|f| std::path::absolute(f)).collect::<std::io::Result<_>>()?;
    let php = marker(&Command::new(crate::php::php_binary()).arg(&harness).args(&absolute).output()?.stdout)?;
    let (mut passed, mut failed) = (0, 0);
    for (class, expected) in php.as_object().into_iter().flatten() {
        let actual = rust.get(class).cloned().unwrap_or(Value::Null);
        if &actual == expected {
            passed += 1;
            println!("PASS {class}");
        } else {
            failed += 1;
            println!("FAIL {class}\n       php:  {expected}\n       rust: {actual}");
        }
    }
    println!("\n{passed} of {} cases match", passed + failed);
    Ok((passed, failed))
}
