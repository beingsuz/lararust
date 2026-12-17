mod class;
mod expr;
mod scope;
mod stmt;

use std::cell::RefCell;
use std::collections::BTreeMap;

use tree_sitter::{Node, Parser};

pub use class::ClassOut;

pub struct Options {
    pub host: String,
}

impl Default for Options {
    fn default() -> Self {
        Self { host: "__host".into() }
    }
}

#[derive(Debug, Default)]
pub struct FileOut {
    pub namespace: String,
    pub classes: Vec<ClassOut>,
    pub unsupported: Vec<String>,
}

pub fn translate(source: &str, options: &Options) -> FileOut {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_php::LANGUAGE_PHP.into())
        .expect("php grammar");
    let tree = parser.parse(source, None).expect("parse");
    let file = File {
        src: source.as_bytes(),
        host: options.host.clone(),
        namespace: RefCell::new(String::new()),
        uses: RefCell::new(BTreeMap::new()),
        unsupported: RefCell::new(Vec::new()),
    };
    let mut classes = Vec::new();
    file.visit_top(tree.root_node(), &mut classes);
    FileOut {
        namespace: file.namespace.take(),
        classes,
        unsupported: file.unsupported.take(),
    }
}

pub(crate) struct File<'s> {
    pub src: &'s [u8],
    pub host: String,
    pub namespace: RefCell<String>,
    pub uses: RefCell<BTreeMap<String, String>>,
    pub unsupported: RefCell<Vec<String>>,
}

impl<'s> File<'s> {
    pub fn text(&self, node: Node) -> &'s str {
        node.utf8_text(self.src).unwrap_or_default()
    }

    pub fn unsupported(&self, node: Node, what: &str) -> String {
        let line = node.start_position().row + 1;
        let snippet: String = self.text(node).chars().take(80).collect();
        self.unsupported
            .borrow_mut()
            .push(format!("line {line}: {what}: {}", snippet.replace('\n', " ")));
        format!("{{ return Err(php_rt::Error::of(\"LararustUnsupported\", {:?})) }}", format!("line {line}: {what}"))
    }

    pub fn resolve(&self, name: &str) -> String {
        let name = name.trim();
        if let Some(rest) = name.strip_prefix('\\') {
            return rest.to_owned();
        }
        let (head, tail) = match name.split_once('\\') {
            Some((h, t)) => (h, Some(t)),
            None => (name, None),
        };
        if let Some(full) = self.uses.borrow().get(&head.to_ascii_lowercase()) {
            return match tail {
                Some(t) => format!("{full}\\{t}"),
                None => full.clone(),
            };
        }
        let namespace = self.namespace.borrow();
        if namespace.is_empty() {
            name.to_owned()
        } else {
            format!("{namespace}\\{name}")
        }
    }

    fn visit_top(&self, node: Node, classes: &mut Vec<ClassOut>) {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                "namespace_definition" => {
                    if let Some(name) = child.child_by_field_name("name") {
                        *self.namespace.borrow_mut() = self.text(name).to_owned();
                    }
                    if let Some(body) = child.child_by_field_name("body") {
                        self.visit_top(body, classes);
                    }
                }
                "namespace_use_declaration" => self.collect_uses(child),
                "class_declaration" => classes.push(class::translate(self, child)),
                "php_tag" | "comment" | "text_interpolation" => {}
                "expression_statement" if self.text(child).contains("require") => {}
                other => {
                    self.unsupported(child, &format!("top-level {other}"));
                }
            }
        }
    }

    fn collect_uses(&self, node: Node) {
        let mut cursor = node.walk();
        for clause in node.named_children(&mut cursor) {
            if clause.kind() != "namespace_use_clause" {
                continue;
            }
            let mut inner = clause.walk();
            let parts: Vec<Node> = clause.named_children(&mut inner).collect();
            let Some(first) = parts.first() else { continue };
            let full = self.text(*first).trim_start_matches('\\').to_owned();
            let alias = match parts.get(1) {
                Some(alias) => self.text(*alias).to_owned(),
                None => full.rsplit('\\').next().unwrap_or(&full).to_owned(),
            };
            self.uses.borrow_mut().insert(alias.to_ascii_lowercase(), full);
        }
    }
}

pub(crate) fn rust_ident(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect();
    if out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out
}

pub(crate) fn var(name: &str) -> String {
    format!("v_{}", rust_ident(name.trim_start_matches('$')))
}

pub(crate) fn method_fn(name: &str) -> String {
    format!("m_{}", rust_ident(&name.to_ascii_lowercase()))
}

