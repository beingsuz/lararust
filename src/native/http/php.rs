use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::native::ast::{self, Arg, Class, Expr, Method};

pub struct Classes {
    root: PathBuf,
    cache: RefCell<BTreeMap<String, Option<Class>>>,
}

impl Classes {
    pub fn new(php_app: &Path) -> Self {
        Classes { root: php_app.to_path_buf(), cache: RefCell::new(BTreeMap::new()) }
    }

    pub fn load(&self, fqcn: &str) -> Option<Class> {
        let fqcn = fqcn.trim_start_matches('\\');
        if let Some(cached) = self.cache.borrow().get(fqcn) {
            return cached.clone();
        }
        let class = fqcn
            .strip_prefix("App\\")
            .map(|rest| self.root.join("app").join(format!("{}.php", rest.replace('\\', "/"))))
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|source| ast::parse_class(&source));
        self.cache.borrow_mut().insert(fqcn.to_owned(), class.clone());
        class
    }

    pub fn lines(&self, fqcn: &str) -> usize {
        fqcn.trim_start_matches('\\')
            .strip_prefix("App\\")
            .map(|rest| self.root.join("app").join(format!("{}.php", rest.replace('\\', "/"))))
            .and_then(|path| std::fs::read_to_string(path).ok())
            .map_or(0, |source| source.lines().filter(|l| !l.trim().is_empty()).count())
    }

    pub fn chain(&self, fqcn: &str) -> Vec<(String, Class)> {
        let mut out = Vec::new();
        let mut next = Some(fqcn.trim_start_matches('\\').to_owned());
        while let Some(name) = next.take() {
            let Some(class) = self.load(&name) else { break };
            next = class.extends.as_deref().map(|parent| resolve(&class, parent));
            out.push((name, class));
        }
        out
    }

    pub fn method(&self, fqcn: &str, name: &str) -> Option<(String, Method)> {
        self.chain(fqcn)
            .into_iter()
            .find_map(|(owner, class)| class.methods.iter().find(|m| m.name == name).cloned().map(|m| (owner, m)))
    }

    pub fn constant(&self, fqcn: &str, name: &str) -> Option<Expr> {
        self.chain(fqcn)
            .into_iter()
            .find_map(|(_, class)| class.consts.iter().find(|c| c.name == name).map(|c| c.value.clone()))
    }

    pub fn property(&self, fqcn: &str, name: &str) -> Option<Expr> {
        self.chain(fqcn).into_iter().find_map(|(_, class)| {
            class.props.iter().find(|(p, _, _)| p == name).and_then(|(_, _, default)| default.clone())
        })
    }
}

pub fn resolve(class: &Class, name: &str) -> String {
    if let Some(full) = name.strip_prefix('\\') {
        return full.to_owned();
    }
    let (head, rest) = name.split_once('\\').map_or((name, None), |(h, r)| (h, Some(r)));
    if let Some((_, fqcn)) = class.uses.iter().find(|(alias, _)| alias == head) {
        return match rest {
            Some(rest) => format!("{fqcn}\\{rest}"),
            None => fqcn.clone(),
        };
    }
    if class.namespace.is_empty() { name.to_owned() } else { format!("{}\\{name}", class.namespace) }
}

pub fn short(fqcn: &str) -> &str {
    fqcn.rsplit('\\').next().unwrap_or(fqcn)
}

pub fn strings(e: &Expr) -> Option<Vec<String>> {
    let Expr::Array(items) = e else { return None };
    items
        .iter()
        .map(|(key, value)| match (key, value) {
            (None, Expr::Str(s)) => Some(s.clone()),
            _ => None,
        })
        .collect()
}

pub fn string_map(e: &Expr) -> Option<Vec<(String, String)>> {
    let Expr::Array(items) = e else { return None };
    items
        .iter()
        .map(|(key, value)| match (key, value) {
            (Some(Expr::Str(k)), Expr::Str(v)) => Some((k.clone(), v.clone())),
            _ => None,
        })
        .collect()
}

pub fn chain(e: &Expr) -> (&Expr, Vec<(&str, &[Arg])>) {
    let mut calls = Vec::new();
    let mut cursor = e;
    while let Expr::Method(recv, name, args) = cursor {
        calls.push((name.as_str(), args.as_slice()));
        cursor = recv;
    }
    calls.reverse();
    (cursor, calls)
}

pub fn is_this(e: &Expr) -> bool {
    matches!(e, Expr::Var(v) if v == "this")
}

pub fn studly(name: &str) -> String {
    name.split(['_', '-', '.', ' '])
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut chars = p.chars();
            chars.next().map(|c| c.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default()
        })
        .collect()
}

pub fn camel(name: &str) -> String {
    let studly = studly(name);
    let mut chars = studly.chars();
    chars.next().map(|c| c.to_lowercase().chain(chars).collect()).unwrap_or_default()
}
