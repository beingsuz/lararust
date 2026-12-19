use std::path::Path;

use super::ast::{self, Class};

pub fn merge(php_app: &Path, mut class: Class) -> Class {
    for name in class.traits.clone() {
        let fqcn = resolve(&class, &name);
        let Some(relative) = fqcn.strip_prefix("App\\") else { continue };
        let path = php_app.join("app").join(format!("{}.php", relative.replace('\\', "/")));
        let Some(source) = std::fs::read_to_string(path).ok() else { continue };
        let Some(found) = ast::parse_class(&source) else { continue };
        if found.traits.iter().any(|t| !resolve(&found, t).starts_with("App\\")) {
            continue;
        }
        let found = merge(php_app, found);
        for (alias, path) in found.uses {
            if !class.uses.iter().any(|(a, _)| *a == alias) {
                class.uses.push((alias, path));
            }
        }
        for method in found.methods {
            if !class.methods.iter().any(|m| m.name == method.name) {
                class.methods.push(method);
            }
        }
    }
    class
}

fn resolve(class: &Class, name: &str) -> String {
    let (head, rest) = name.split_once('\\').map_or((name, None), |(h, r)| (h, Some(r)));
    if let Some((_, fqcn)) = class.uses.iter().find(|(alias, _)| alias == head) {
        return rest.map_or_else(|| fqcn.clone(), |rest| format!("{fqcn}\\{rest}"));
    }
    if class.namespace.is_empty() { name.to_owned() } else { format!("{}\\{name}", class.namespace) }
}
