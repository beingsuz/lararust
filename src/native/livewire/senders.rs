use std::fmt::Write as _;
use std::path::Path;

use super::super::ast::{self, Expr};
use super::class::LwClass;
use crate::naming::{ident, snake};

pub fn extend(php_app: &Path, rust_app: &Path) -> anyhow::Result<()> {
    let mut classes: Vec<LwClass> = super::class::load_all(php_app);
    classes.extend(super::class::load_extensions(php_app));
    let path = rust_app.join("src/notifications.rs");
    let Ok(mut code) = std::fs::read_to_string(&path) else { return Ok(()) };
    let Some(helper) = std::fs::read_to_string(php_app.join("app/Helpers/NotificationHelper.php")).ok().and_then(|s| ast::parse_class(&s)) else { return Ok(()) };
    let mut added = false;
    for class in &classes {
        for func in &class.funcs {
            super::super::extensions::walk_exprs(&func.method.body, &mut |e| {
                let Expr::Static(scope, name, args) = e else { return };
                if scope.rsplit('\\').next() != Some("NotificationHelper") {
                    return;
                }
                let sender = snake(name);
                if code.contains(&format!("pub async fn {sender}(")) {
                    return;
                }
                let Some(method) = helper.methods.iter().find(|m| m.name == *name) else { return };
                let Some(params) = params(&method.params, args) else { return };
                let _ = write!(code, "pub async fn {sender}({}) -> laravel::Result<()> {{\n    Ok(())\n}}\n\n", params.join(", "));
                added = true;
            });
        }
    }
    if added {
        std::fs::write(path, code)?;
    }
    Ok(())
}

fn params(declared: &[ast::Param], args: &[ast::Arg]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for (param, arg) in declared.iter().zip(args) {
        match (param.ty.as_deref(), &arg.value) {
            (Some("array"), Expr::Array(items)) => {
                for (key, _) in items {
                    let Some(Expr::Str(key)) = key else { return None };
                    out.push(format!("_{}: String", ident(&snake(key)).trim_start_matches("r#")));
                }
            }
            (Some(ty), _) if ty.starts_with(|c: char| c.is_ascii_uppercase()) => out.push(format!("_{}: &crate::models::{ty}", snake(&param.name))),
            (Some(ty), _) if ty.starts_with("?") => out.push(format!("_{}: Option<&crate::models::{}>", snake(&param.name), &ty[1..])),
            _ => return None,
        }
    }
    (args.len() <= declared.len()).then_some(out)
}
