use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;
use tree_sitter::{Node, Parser};

struct Unit {
    file: usize,
    class: Option<String>,
    name: Option<String>,
    bytes: usize,
    refs: HashSet<String>,
}

struct Source {
    package: String,
    vendor: bool,
}

pub struct Report {
    pub packages: BTreeMap<String, (usize, usize, usize, usize)>,
}

fn identifier(text: &str) -> Option<String> {
    let last = text.rsplit(['\\', '@', ':']).next().unwrap_or(text);
    let valid = !last.is_empty()
        && last.len() <= 80
        && last.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !last.starts_with(|c: char| c.is_ascii_digit());
    valid.then(|| last.to_ascii_lowercase())
}

fn collect_refs(node: Node, source: &str, refs: &mut HashSet<String>) {
    match node.kind() {
        "name" | "string_content" => {
            if let Some(id) = identifier(&source[node.byte_range()]) {
                refs.insert(id);
            }
        }
        "method_declaration" | "function_definition" => return,
        _ => {}
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_refs(child, source, refs);
    }
}

fn body_refs(node: Node, source: &str) -> HashSet<String> {
    let mut refs = HashSet::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_refs(child, source, &mut refs);
    }
    refs
}

fn declared_name(node: Node, source: &str) -> Option<String> {
    node.child_by_field_name("name").map(|n| source[n.byte_range()].to_ascii_lowercase())
}

fn collect_units(node: Node, source: &str, file: usize, class: Option<&str>, units: &mut Vec<Unit>) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "class_declaration" | "trait_declaration" | "interface_declaration" | "enum_declaration" => {
                let name = declared_name(child, source);
                units.push(Unit { file, class: name.clone(), name: None, bytes: 0, refs: body_refs(child, source) });
                collect_units(child, source, file, name.as_deref(), units);
            }
            "method_declaration" | "function_definition" => {
                units.push(Unit {
                    file,
                    class: class.map(str::to_owned),
                    name: declared_name(child, source),
                    bytes: child.byte_range().len(),
                    refs: body_refs(child, source),
                });
                collect_units(child, source, file, class, units);
            }
            _ => collect_units(child, source, file, class, units),
        }
    }
}

fn package_of(php_app: &Path, path: &Path) -> (String, bool) {
    match path.strip_prefix(php_app.join("vendor")) {
        Ok(rest) => {
            let parts: Vec<String> = rest.components().take(2).map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
            (parts.join("/"), true)
        }
        Err(_) => ("(app)".to_owned(), false),
    }
}

fn php_files(dir: &Path) -> Vec<PathBuf> {
    walkdir::WalkDir::new(dir)
        .into_iter()
        .filter_map(Result::ok)
        .map(|e| e.into_path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "php"))
        .collect()
}

pub fn run(php_app: &Path) -> Result<Report> {
    let dev = crate::compile_app::dev_packages(php_app);
    let mut paths = Vec::new();
    for root in ["app", "extensions", "routes", "config", "database", "bootstrap", "themes", "resources", "storage/framework/views"] {
        paths.extend(php_files(&php_app.join(root)));
    }
    paths.extend(php_files(&php_app.join("vendor")).into_iter().filter(|p| crate::compile_app::production_file(php_app, &dev, p)));
    let mut parser = Parser::new();
    parser.set_language(&tree_sitter_php::LANGUAGE_PHP.into())?;
    let mut sources = Vec::new();
    let mut units = Vec::new();
    for path in &paths {
        let Ok(text) = std::fs::read_to_string(path) else { continue };
        let Some(tree) = parser.parse(&text, None) else { continue };
        let (package, vendor) = package_of(php_app, path);
        let file = sources.len();
        sources.push(Source { package, vendor });
        let root = tree.root_node();
        units.push(Unit { file, class: None, name: None, bytes: 0, refs: if vendor { HashSet::new() } else { body_refs(root, &text) } });
        collect_units(root, &text, file, None, &mut units);
    }
    let mut live = vec![false; units.len()];
    let mut names: HashSet<String> = HashSet::new();
    let mut pending: Vec<usize> = (0..units.len()).filter(|&i| !sources[units[i].file].vendor).collect();
    loop {
        for index in pending.drain(..) {
            if !live[index] {
                live[index] = true;
                names.extend(units[index].refs.iter().cloned());
            }
        }
        for (index, unit) in units.iter().enumerate() {
            if live[index] {
                continue;
            }
            let class_live = unit.class.as_ref().is_none_or(|c| names.contains(c));
            let wanted = match (&unit.class, &unit.name) {
                (None, None) => false,
                (Some(_), None) => class_live,
                (_, Some(name)) => class_live && (names.contains(name) || name.starts_with("__")),
            };
            if wanted {
                pending.push(index);
            }
        }
        if pending.is_empty() {
            break;
        }
    }
    let mut packages: BTreeMap<String, (usize, usize, usize, usize)> = BTreeMap::new();
    for (index, unit) in units.iter().enumerate() {
        if unit.name.is_none() {
            continue;
        }
        let entry = packages.entry(sources[unit.file].package.clone()).or_default();
        entry.0 += 1;
        entry.1 += unit.bytes;
        if live[index] {
            entry.2 += 1;
            entry.3 += unit.bytes;
        }
    }
    Ok(Report { packages })
}

pub fn print(report: &Report) {
    let mut rows: Vec<_> = report.packages.iter().collect();
    rows.sort_by_key(|(_, counts)| std::cmp::Reverse(counts.3));
    let total = rows.iter().fold((0, 0, 0, 0), |acc, (_, c)| (acc.0 + c.0, acc.1 + c.1, acc.2 + c.2, acc.3 + c.3));
    println!("{:<44} {:>8} {:>8} {:>10} {:>10}", "package", "methods", "live", "bytes", "live bytes");
    for (package, counts) in rows.iter().take(40) {
        println!("{:<44} {:>8} {:>8} {:>10} {:>10}", package, counts.0, counts.2, counts.1, counts.3);
    }
    println!("{:<44} {:>8} {:>8} {:>10} {:>10}", "total", total.0, total.2, total.1, total.3);
}
