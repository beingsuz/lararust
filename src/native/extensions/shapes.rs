use std::collections::BTreeMap;

use super::super::ast::{Arg, Expr, Method, Stmt};
use super::super::classes::studly;
use super::super::ty::Ty;
use super::{map_stmts, walk_exprs};

pub const MARK: &str = "__shape:";

#[derive(Default, Clone, Debug)]
struct Node {
    fields: BTreeMap<String, Node>,
    item: Option<Box<Node>>,
    number: bool,
}

pub struct ShapeDef {
    pub name: String,
    pub fields: Vec<(String, String, Ty)>,
}

#[derive(Clone)]
enum Key {
    Field(String),
    Item,
}

pub const DEFAULT: &str = "__default";

fn is_source(e: &Expr) -> bool {
    match e {
        Expr::Method(_, name, args) if name == "json" => match args.as_slice() {
            [] => true,
            [Arg { value: Expr::Str(s), .. }] => s == DEFAULT,
            _ => false,
        },
        _ => false,
    }
}

fn path(e: &Expr, roots: &BTreeMap<String, (String, Vec<Key>)>) -> Option<(String, Vec<Key>)> {
    match e {
        Expr::Var(v) => roots.get(v).cloned(),
        Expr::Index(base, Some(key)) => {
            let (root, mut keys) = path(base, roots)?;
            keys.push(match &**key {
                Expr::Str(k) => Key::Field(k.clone()),
                Expr::Int(_) => Key::Item,
                _ => return None,
            });
            Some((root, keys))
        }
        _ => None,
    }
}

fn anon_root(e: &Expr) -> Option<&Expr> {
    match e {
        Expr::Index(base, Some(_)) if is_source(base) => Some(base),
        Expr::Index(base, Some(_)) => anon_root(base),
        _ => None,
    }
}

fn compared_with_int(e: &Expr) -> Option<&Expr> {
    match e {
        Expr::Binary(op, l, r) if matches!(op.as_str(), "==" | "===" | "!=" | "!==" | "<" | ">" | "<=" | ">=") => match (&**l, &**r) {
            (side, Expr::Int(_)) | (Expr::Int(_), side) => Some(side),
            _ => None,
        },
        _ => None,
    }
}

fn mark_number(node: &mut Node, keys: &[Key]) {
    let Some((first, rest)) = keys.split_first() else {
        node.number = true;
        return;
    };
    let child = match first {
        Key::Field(k) => node.fields.entry(k.clone()).or_default(),
        Key::Item => node.item.get_or_insert_with(Default::default),
    };
    mark_number(child, rest);
}

fn index_keys(mut e: &Expr) -> Vec<Key> {
    let mut keys = Vec::new();
    while let Expr::Index(base, Some(key)) = e {
        keys.push(match &**key {
            Expr::Str(k) => Key::Field(k.clone()),
            _ => Key::Item,
        });
        e = base;
    }
    keys.reverse();
    keys
}

fn insert(node: &mut Node, keys: &[Key]) {
    let Some((first, rest)) = keys.split_first() else { return };
    let child = match first {
        Key::Field(k) => node.fields.entry(k.clone()).or_default(),
        Key::Item => node.item.get_or_insert_with(Default::default),
    };
    insert(child, rest);
}

fn collect(stmts: &[Stmt], roots: &mut BTreeMap<String, (String, Vec<Key>)>, trees: &mut BTreeMap<String, Node>, prefix: &str) {
    for stmt in stmts {
        if let Stmt::Expr(Expr::Assign(target, value)) = stmt
            && let Expr::Var(v) = &**target
            && is_source(value)
        {
            roots.insert(v.clone(), (format!("{prefix}{}", studly(v)), Vec::new()));
            trees.entry(format!("{prefix}{}", studly(v))).or_default();
        }
        if let Stmt::Foreach(subject, None, item, _) = stmt
            && let Some((root, mut keys)) = path(subject, roots)
        {
            keys.push(Key::Item);
            roots.insert(item.clone(), (root, keys));
        }
        let mut uses = Vec::new();
        let mut numbers = Vec::new();
        walk_exprs(std::slice::from_ref(stmt), &mut |e| {
            if let Some(found) = path(e, roots) {
                uses.push(found);
            }
            if let Some(found) = compared_with_int(e).and_then(|side| path(side, roots)) {
                numbers.push(found);
            }
        });
        for (root, keys) in uses {
            if let Some(tree) = trees.get_mut(&root) {
                insert(tree, &keys);
            }
        }
        for (root, keys) in numbers {
            if let Some(tree) = trees.get_mut(&root) {
                mark_number(tree, &keys);
            }
        }
        match stmt {
            Stmt::If(arms, otherwise) => {
                for (_, body) in arms {
                    collect(body, roots, trees, prefix);
                }
                if let Some(body) = otherwise {
                    collect(body, roots, trees, prefix);
                }
            }
            Stmt::Foreach(_, _, _, body) => collect(body, roots, trees, prefix),
            Stmt::Try(body, catches) => {
                collect(body, roots, trees, prefix);
                for (_, _, body) in catches {
                    collect(body, roots, trees, prefix);
                }
            }
            _ => {}
        }
    }
}

fn define(name: &str, node: &Node, out: &mut Vec<ShapeDef>) {
    let mut fields = Vec::new();
    for (key, child) in &node.fields {
        fields.push((key.clone(), super::field_ident(key), field_ty(&format!("{name}{}", studly(super::field_ident(key).trim_start_matches("r#"))), child, out)));
    }
    out.push(ShapeDef { name: name.to_owned(), fields });
}

fn field_ty(name: &str, node: &Node, out: &mut Vec<ShapeDef>) -> Ty {
    if let Some(item) = &node.item {
        let inner = if item.fields.is_empty() && item.item.is_none() {
            Ty::Opt(Box::new(Ty::Str))
        } else {
            let item_name = format!("{name}Item");
            define(&item_name, item, out);
            Ty::Model(item_name)
        };
        return Ty::List(Box::new(inner));
    }
    if node.fields.is_empty() {
        return Ty::Opt(Box::new(if node.number { Ty::Int("i64") } else { Ty::Str }));
    }
    define(name, node, out);
    Ty::Opt(Box::new(Ty::Model(name.to_owned())))
}

fn mark(e: &Expr, shape: &str) -> Expr {
    let Expr::Method(recv, name, args) = e else { return e.clone() };
    let suffix = if args.is_empty() { "" } else { "|default" };
    Expr::Method(recv.clone(), name.clone(), vec![Arg { name: None, value: Expr::Str(format!("{MARK}{shape}{suffix}")) }])
}

pub fn infer(unit: &str, method: &mut Method, out: &mut Vec<ShapeDef>) {
    let prefix = format!("{unit}{}", studly(&method.name));
    let mut roots = BTreeMap::new();
    let mut trees = BTreeMap::new();
    collect(&method.body, &mut roots, &mut trees, &prefix);
    let mut anon: Vec<(*const Expr, Node)> = Vec::new();
    let mut anon_numbers: Vec<(*const Expr, Vec<Key>)> = Vec::new();
    walk_exprs(&method.body, &mut |e| {
        if let Some(side) = compared_with_int(e)
            && let Some(root) = anon_root(side)
        {
            anon_numbers.push((root as *const Expr, index_keys(side)));
        }
        let Some(root) = anon_root(e) else { return };
        let mut keys = Vec::new();
        let mut cursor = e;
        while let Expr::Index(base, Some(key)) = cursor {
            keys.push(match &**key {
                Expr::Str(k) => Key::Field(k.clone()),
                _ => Key::Item,
            });
            cursor = base;
        }
        keys.reverse();
        let ptr = root as *const Expr;
        let slot = match anon.iter().position(|(p, _)| *p == ptr) {
            Some(i) => i,
            None => {
                anon.push((ptr, Node::default()));
                anon.len() - 1
            }
        };
        insert(&mut anon[slot].1, &keys);
    });
    for (ptr, keys) in anon_numbers {
        if let Some((_, node)) = anon.iter_mut().find(|(p, _)| *p == ptr) {
            mark_number(node, &keys);
        }
    }
    for (root, node) in &trees {
        define(root, node, out);
    }
    let anon_names: Vec<String> = (0..anon.len()).map(|i| format!("{prefix}Json{}", if i == 0 { String::new() } else { (i + 1).to_string() })).collect();
    for ((_, node), name) in anon.iter().zip(&anon_names) {
        define(name, node, out);
    }
    let assigned: BTreeMap<String, String> = roots
        .iter()
        .filter(|(_, (_, keys))| keys.is_empty())
        .map(|(var, (root, _))| (var.clone(), root.clone()))
        .collect();
    let mut rewrite = |e: &Expr| {
        if let Expr::Assign(target, value) = e
            && let Expr::Var(v) = &**target
            && is_source(value)
            && let Some(shape) = assigned.get(v)
        {
            return Some(Expr::Assign(target.clone(), Box::new(mark(value, shape))));
        }
        let ptr = e as *const Expr;
        anon.iter().position(|(p, _)| *p == ptr).map(|i| mark(e, &anon_names[i]))
    };
    method.body = map_stmts(&method.body, &mut rewrite);
}
