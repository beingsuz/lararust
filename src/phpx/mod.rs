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
    pub file_id: String,
}

impl Default for Options {
    fn default() -> Self {
        Self { host: "__host".into(), file_id: "file".into() }
    }
}

#[derive(Debug, Default)]
pub struct FileOut {
    pub namespace: String,
    pub classes: Vec<ClassOut>,
    pub main: Option<String>,
    pub functions: Vec<(String, String)>,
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
        anonymous: RefCell::new(Vec::new()),
        functions: RefCell::new(Vec::new()),
        file_id: options.file_id.clone(),
    };
    let mut classes = Vec::new();
    let mut statements = Vec::new();
    file.visit_top(tree.root_node(), &mut classes, &mut statements);
    let mut main = (!statements.is_empty()).then(|| file.main(&statements));
    let functions: Vec<(String, String, String)> = file.functions.take();
    if !functions.is_empty() {
        let code: String = functions.iter().map(|(_, _, c)| c.as_str()).collect();
        main = Some(format!("{}{code}", main.unwrap_or_default()));
    }
    classes.extend(file.anonymous.take());
    FileOut {
        namespace: file.namespace.take(),
        classes,
        main,
        functions: functions.into_iter().map(|(n, i, _)| (n, i)).collect(),
        unsupported: file.unsupported.take(),
    }
}

pub(crate) struct File<'s> {
    pub src: &'s [u8],
    pub host: String,
    pub namespace: RefCell<String>,
    pub uses: RefCell<BTreeMap<String, String>>,
    pub unsupported: RefCell<Vec<String>>,
    pub anonymous: RefCell<Vec<ClassOut>>,
    pub functions: RefCell<Vec<(String, String, String)>>,
    pub file_id: String,
}

impl<'s> File<'s> {
    pub fn anonymous_class(&self, node: Node) -> String {
        let name = format!("Anon_{}_{}", rust_ident(&self.file_id), self.anonymous.borrow().len());
        let class = class::translate_named(self, node, name.clone());
        self.anonymous.borrow_mut().push(class);
        name
    }

    fn function(&self, node: Node) {
        let Some(name) = node.child_by_field_name("name").map(|n| self.text(n).to_owned()) else { return };
        let namespace = self.namespace.borrow().clone();
        let qualified = if namespace.is_empty() { name.clone() } else { format!("{namespace}\\{name}") };
        let ident = format!("fn_{}", rust_ident(&qualified.to_ascii_lowercase()));
        let params = node.child_by_field_name("parameters");
        let body = node.child_by_field_name("body");
        let mut scope = scope::Scope::new(self, String::new(), None, Default::default());
        scope.locals = class::param_names(self, params);
        if let Some(body) = body {
            scope::locals(self, body, &mut scope.locals);
            scope::by_ref_captures(self, body, &mut scope.refs);
        }
        let mut code = format!(
            "pub fn {ident}(args: Vec<php_rt::Value>) -> php_rt::BoxFuture<'static, php_rt::Result<php_rt::Value>> {{\n    Box::pin(async move {{\n"
        );
        code.push_str(&class::prologue_with(&scope, params, body, "        ", &Default::default()));
        if let Some(body) = body {
            code.push_str(&stmt::block_inner(&scope, body, "        "));
        }
        code.push_str("        #[allow(unreachable_code)]\n        Ok(php_rt::Value::Null)\n    })\n}\n");
        self.functions.borrow_mut().push((qualified, ident, code));
    }

    fn main(&self, statements: &[Node]) -> String {
        let scope = scope::Scope::new(self, String::new(), None, Default::default());
        let mut locals = std::collections::BTreeSet::new();
        for statement in statements {
            scope::locals(self, *statement, &mut locals);
        }
        let mut scope = scope;
        scope.locals = locals.clone();
        for statement in statements {
            scope::by_ref_captures(self, *statement, &mut scope.refs);
        }
        let mut body = String::new();
        for name in &locals {
            body.push_str(&format!("        {}\n", scope.declare(name, "php_rt::Value::Null")));
        }
        for statement in statements {
            body.push_str(&stmt::statement(&scope, *statement, "        "));
        }
        format!(
            "pub fn file_{}(args: Vec<php_rt::Value>) -> php_rt::BoxFuture<'static, php_rt::Result<php_rt::Value>> {{\n    Box::pin(async move {{\n        let _ = &args;\n{body}        #[allow(unreachable_code)]\n        Ok(php_rt::Value::Null)\n    }})\n}}\n",
            rust_ident(&self.file_id)
        )
    }

    pub fn text(&self, node: Node) -> &'s str {
        node.utf8_text(self.src).unwrap_or_default()
    }

    pub fn unsupported(&self, node: Node, what: &str) -> String {
        let line = node.start_position().row + 1;
        let snippet: String = self.text(node).chars().take(80).collect();
        self.unsupported
            .borrow_mut()
            .push(format!("line {line}: {what}: {}", snippet.replace('\n', " ")));
        format!("php_rt::unsupported({:?})?", format!("line {line}: {what}"))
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

    fn visit_top<'t>(&self, node: Node<'t>, classes: &mut Vec<ClassOut>, statements: &mut Vec<Node<'t>>) {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                "namespace_definition" => {
                    if let Some(name) = child.child_by_field_name("name") {
                        *self.namespace.borrow_mut() = self.text(name).to_owned();
                    }
                    if let Some(body) = child.child_by_field_name("body") {
                        self.visit_top(body, classes, statements);
                    }
                }
                "namespace_use_declaration" => self.collect_uses(child),
                "class_declaration" | "enum_declaration" => classes.push(class::translate(self, child)),
                "php_tag" | "comment" | "text_interpolation" | "declare_statement" => {}
                "function_definition" => self.function(child),
                _ => statements.push(child),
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

