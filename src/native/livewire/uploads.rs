use std::collections::BTreeMap;

use super::super::ast::{Arg, Expr};
use super::super::lower::Gap;
use super::class::LwClass;

pub const TY: &str = "livewire::TemporaryUpload";

pub fn fields(class: &LwClass) -> Result<BTreeMap<String, String>, Gap> {
    let mut rules: Vec<(String, String)> = Vec::new();
    let mut take = |items: &[(Option<Expr>, Expr)]| {
        for (k, v) in items {
            if let (Some(Expr::Str(k)), Expr::Str(v)) = (k, v) {
                rules.push((k.clone(), v.clone()));
            }
        }
    };
    for prop in &class.props {
        for attr in prop.attrs.iter().filter(|a| a.name == "Validate") {
            if let Some(Arg { value: Expr::Array(items), .. }) = attr.args.first() {
                take(items);
            }
        }
    }
    for func in &class.funcs {
        super::super::extensions::walk_exprs(&func.method.body, &mut |e| match e {
            Expr::Method(recv, name, args) if name == "validate" && matches!(&**recv, Expr::Var(v) if v == "this") => {
                if let Some(Arg { value: Expr::Array(items), .. }) = args.first() {
                    take(items);
                }
            }
            Expr::Array(items) if func.method.name == "rules" => take(items),
            _ => {}
        });
    }
    let mut out = BTreeMap::new();
    for (key, rule) in &rules {
        let Some(field) = key.strip_suffix(".*") else { continue };
        let pieces: Vec<&str> = rule.split('|').map(str::trim).collect();
        if !pieces.contains(&"file") {
            continue;
        }
        let mut code = "livewire::UploadRules::new()".to_owned();
        for piece in pieces {
            match piece.split_once(':') {
                None if piece == "file" => {}
                Some(("max", n)) => code.push_str(&format!(".max_kilobytes({})", n.parse::<u64>().map_err(|_| Gap::Unsupported(format!("upload rule `{piece}`")))?)),
                Some(("min", n)) => code.push_str(&format!(".min_kilobytes({})", n.parse::<u64>().map_err(|_| Gap::Unsupported(format!("upload rule `{piece}`")))?)),
                _ => return Err(Gap::Unsupported(format!("upload rule `{piece}` on {key}"))),
            }
        }
        if let Some((_, list)) = rules.iter().find(|(k, _)| k == field) {
            for piece in list.split('|').map(str::trim) {
                match piece.split_once(':') {
                    None if piece == "array" => {}
                    Some(("max", n)) => code.push_str(&format!(".max_items({})", n.parse::<usize>().map_err(|_| Gap::Unsupported(format!("upload rule `{piece}`")))?)),
                    _ => return Err(Gap::Unsupported(format!("upload rule `{piece}` on {field}"))),
                }
            }
        }
        out.insert(field.to_owned(), code);
    }
    Ok(out)
}

pub fn is_upload_rule(key: &str, uploads: &BTreeMap<String, String>) -> bool {
    uploads.contains_key(key) || key.strip_suffix(".*").is_some_and(|f| uploads.contains_key(f))
}
