use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use php_rt::Value;
use tree_sitter::Node;

use crate::ast::*;

pub struct Source {
    pub path: String,
    pub dir: String,
    pub eval: bool,
}

pub fn parse(code: &str, source: &Source) -> Block {
    let mut parser = tree_sitter::Parser::new();
    let language: tree_sitter::Language = tree_sitter_php::LANGUAGE_PHP.into();
    if parser.set_language(&language).is_err() {
        return vec![Stmt::Unsupported("tree-sitter-php grammar failed to load".into())];
    }
    let Some(tree) = parser.parse(code, None) else {
        return vec![Stmt::Unsupported(format!("could not parse {}", source.path))];
    };
    let mut lower = Lower {
        src: code.as_bytes(),
        source,
        namespace: String::new(),
        uses: BTreeMap::new(),
        function_uses: BTreeMap::new(),
        echo_starts: HashSet::new(),
        in_closure: false,
    };
    lower.find_short_echo(tree.root_node());
    let mut out = Vec::new();
    lower.top(tree.root_node(), &mut out);
    out
}

struct Lower<'s> {
    src: &'s [u8],
    source: &'s Source,
    namespace: String,
    uses: BTreeMap<String, String>,
    function_uses: BTreeMap<String, String>,
    echo_starts: HashSet<usize>,
    in_closure: bool,
}

fn named(node: Node) -> Vec<Node> {
    node.named_children(&mut node.walk()).filter(|n| n.kind() != "comment").collect()
}

fn inner(node: Node) -> Option<Node> {
    node.named_children(&mut node.walk()).find(|n| n.kind() != "comment")
}

fn boxed(expr: Expr) -> Box<Expr> {
    Box::new(expr)
}

fn null() -> Expr {
    Expr::Lit(Value::Null)
}

impl<'s> Lower<'s> {
    fn text(&self, node: Node) -> &'s str {
        node.utf8_text(self.src).unwrap_or_default()
    }

    fn unsupported(&self, node: Node, what: &str) -> String {
        let snippet: String = self.text(node).chars().take(80).collect();
        format!("{}:{}: {what}: {}", self.source.path, node.start_position().row + 1, snippet.replace('\n', " "))
    }

    fn find_short_echo(&mut self, node: Node) {
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            if child.kind() == "php_tag" && self.text(child) == "<?=" {
                let mut at = child.end_byte();
                while self.src.get(at).is_some_and(u8::is_ascii_whitespace) {
                    at += 1;
                }
                self.echo_starts.insert(at);
            }
            self.find_short_echo(child);
        }
    }

    fn top(&mut self, node: Node, out: &mut Block) {
        for child in node.named_children(&mut node.walk()) {
            match child.kind() {
                "namespace_definition" => {
                    self.namespace = child.child_by_field_name("name").map(|n| self.text(n).to_owned()).unwrap_or_default();
                    self.uses.clear();
                    self.function_uses.clear();
                    if let Some(body) = child.child_by_field_name("body") {
                        self.top(body, out);
                    }
                }
                "namespace_use_declaration" => self.collect_uses(child),
                "compound_statement" if node.kind() == "namespace_definition" => self.top(child, out),
                _ => self.statement(child, out),
            }
        }
    }

    fn collect_uses(&mut self, node: Node) {
        let kind = self.text(node).trim_start().get(3..).unwrap_or_default().trim_start().to_ascii_lowercase();
        let is_function = kind.starts_with("function ") || kind.starts_with("function\t");
        if kind.starts_with("const ") {
            return;
        }
        let text = self.text(node);
        if let (Some(open), Some(close)) = (text.find('{'), text.rfind('}')) {
            let head = text[..open].trim().trim_start_matches("use").trim_start();
            let head = head.strip_prefix("function").map(str::trim_start).unwrap_or(head);
            let prefix = head.trim().trim_start_matches('\\').trim_end_matches('\\').to_owned();
            for item in text[open + 1..close].split(',') {
                let item = item.trim();
                if item.is_empty() {
                    continue;
                }
                let (path, alias) = match item.split_once(" as ") {
                    Some((path, alias)) => (path.trim(), alias.trim().to_owned()),
                    None => (item, item.rsplit('\\').next().unwrap_or(item).to_owned()),
                };
                let path = path.strip_prefix("function ").unwrap_or(path).trim();
                let full = format!("{prefix}\\{}", path.trim_start_matches('\\'));
                let map = if is_function { &mut self.function_uses } else { &mut self.uses };
                map.insert(alias.to_ascii_lowercase(), full);
            }
            return;
        }
        for clause in node.named_children(&mut node.walk()) {
            if clause.kind() != "namespace_use_clause" {
                continue;
            }
            let parts = named(clause);
            let Some(first) = parts.first() else { continue };
            let full = self.text(*first).trim_start_matches('\\').to_owned();
            let alias = match parts.get(1) {
                Some(alias) => self.text(*alias).to_owned(),
                None => full.rsplit('\\').next().unwrap_or(&full).to_owned(),
            };
            let map = if is_function { &mut self.function_uses } else { &mut self.uses };
            map.insert(alias.to_ascii_lowercase(), full);
        }
    }

    fn resolve(&self, name: &str) -> String {
        let name = name.trim();
        if let Some(rest) = name.strip_prefix('\\') {
            return rest.to_owned();
        }
        let name = name.strip_prefix("namespace\\").map(|rest| format!("{}\\{rest}", self.namespace)).unwrap_or_else(|| name.to_owned());
        let (head, tail) = match name.split_once('\\') {
            Some((h, t)) => (h, Some(t)),
            None => (name.as_str(), None),
        };
        if let Some(full) = self.uses.get(&head.to_ascii_lowercase()) {
            return match tail {
                Some(t) => format!("{full}\\{t}"),
                None => full.clone(),
            };
        }
        if self.namespace.is_empty() { name.clone() } else { format!("{}\\{name}", self.namespace) }
    }

    fn class_ref(&mut self, node: Node) -> ClassRef {
        match node.kind() {
            "name" | "qualified_name" | "relative_scope" | "relative_name" => match self.text(node).to_ascii_lowercase().as_str() {
                "self" => ClassRef::SelfRef,
                "static" => ClassRef::Static,
                "parent" => ClassRef::Parent,
                _ => ClassRef::Named(self.resolve(self.text(node))),
            },
            _ => ClassRef::Dynamic(boxed(self.expr(node))),
        }
    }

    fn body(&mut self, node: Node) -> Block {
        let mut out = Vec::new();
        self.body_into(node, &mut out);
        out
    }

    fn body_into(&mut self, node: Node, out: &mut Block) {
        match node.kind() {
            "compound_statement" | "colon_block" => {
                for child in node.named_children(&mut node.walk()) {
                    self.statement(child, out);
                }
            }
            _ => self.statement(node, out),
        }
    }

    fn statements(&mut self, nodes: &[Node]) -> Block {
        let mut out = Vec::new();
        for node in nodes {
            self.statement(*node, &mut out);
        }
        out
    }

    fn text_of(&self, node: Node) -> String {
        let children = named(node);
        let mut start = match children.iter().find(|c| c.kind() == "php_end_tag") {
            Some(end_tag) => end_tag.end_byte(),
            None if node.kind() == "text" && node.prev_sibling().is_none() => 0,
            None => node.start_byte(),
        };
        let end = match children.iter().find(|c| c.kind() == "php_tag") {
            Some(tag) => tag.start_byte(),
            None if self.src[node.end_byte()..].iter().all(u8::is_ascii_whitespace) => self.src.len(),
            None => node.end_byte(),
        };
        if children.iter().any(|c| c.kind() == "php_end_tag") {
            if self.src[start..].starts_with(b"\r\n") {
                start += 2;
            } else if self.src[start..].starts_with(b"\n") {
                start += 1;
            }
        }
        if start >= end {
            return String::new();
        }
        php_rt::bytes::from_bytes(&self.src[start..end])
    }

    fn statement(&mut self, node: Node, out: &mut Block) {
        let stmt = match node.kind() {
            "comment" | "empty_statement" | "php_tag" | "php_end_tag" | "named_label_statement" | "declare_statement" => return,
            "text_interpolation" | "text" => {
                let text = self.text_of(node);
                if text.is_empty() {
                    return;
                }
                Stmt::Text(text)
            }
            "namespace_use_declaration" => {
                self.collect_uses(node);
                return;
            }
            "compound_statement" | "colon_block" => Stmt::Block(self.body(node)),
            "expression_statement" => {
                let Some(e) = inner(node) else { return };
                if self.echo_starts.contains(&node.start_byte()) {
                    Stmt::Echo(self.echo_list(e))
                } else {
                    Stmt::Expr(self.expr(e))
                }
            }
            "return_statement" => Stmt::Return(inner(node).map(|e| self.expr(e))),
            "echo_statement" => Stmt::Echo(inner(node).map(|e| self.echo_list(e)).unwrap_or_default()),
            "if_statement" => self.if_statement(node),
            "foreach_statement" => self.foreach_statement(node),
            "while_statement" => {
                let cond = node.child_by_field_name("condition").map(|c| self.expr(c)).unwrap_or_else(null);
                Stmt::While(cond, self.loop_body(node))
            }
            "do_statement" => {
                let cond = node.child_by_field_name("condition").map(|c| self.expr(c)).unwrap_or_else(null);
                Stmt::DoWhile(self.loop_body(node), cond)
            }
            "for_statement" => self.for_statement(node),
            "switch_statement" => self.switch_statement(node),
            "try_statement" => self.try_statement(node),
            "break_statement" | "continue_statement" => {
                let levels = inner(node).and_then(|n| self.text(n).parse::<usize>().ok()).unwrap_or(1).max(1);
                if node.kind() == "break_statement" { Stmt::Break(levels) } else { Stmt::Continue(levels) }
            }
            "unset_statement" => Stmt::Unset(named(node).into_iter().map(|t| self.expr(t)).collect()),
            "global_declaration" => Stmt::Global(
                named(node)
                    .into_iter()
                    .filter(|c| c.kind() == "variable_name")
                    .map(|c| self.text(c).trim_start_matches('$').to_owned())
                    .collect(),
            ),
            "function_static_declaration" => {
                let mut items = Vec::new();
                for declaration in named(node) {
                    let Some(name) = declaration.child_by_field_name("name") else { continue };
                    let name = self.text(name).trim_start_matches('$').to_owned();
                    let init = declaration.child_by_field_name("value").map(|v| self.expr(v));
                    let site = format!("interp:{}:{}:{name}", self.source.path, declaration.start_byte());
                    items.push((name, init, site));
                }
                Stmt::Static(items)
            }
            "const_declaration" => {
                let mut items = Vec::new();
                for element in named(node).into_iter().filter(|e| e.kind() == "const_element") {
                    let parts = named(element);
                    let (Some(name), Some(value)) = (parts.first(), parts.last()) else { continue };
                    let name = self.text(*name);
                    let qualified = if self.namespace.is_empty() { name.to_owned() } else { format!("{}\\{name}", self.namespace) };
                    items.push((qualified, self.expr(*value)));
                }
                Stmt::Const(items)
            }
            "exit_statement" => Stmt::Expr(Expr::Exit(inner(node).map(|e| boxed(self.expr(e))))),
            "class_declaration" | "interface_declaration" | "trait_declaration" | "enum_declaration" => {
                Stmt::Unsupported(self.unsupported(node, "class declarations are not supported in interpreted PHP"))
            }
            "function_definition" => Stmt::Unsupported(self.unsupported(node, "function declarations are not supported in interpreted PHP")),
            "namespace_definition" => {
                let mut nested = Vec::new();
                self.top(node, &mut nested);
                Stmt::Block(nested)
            }
            other => Stmt::Unsupported(self.unsupported(node, &format!("statement {other}"))),
        };
        out.push(stmt);
    }

    fn echo_list(&mut self, node: Node) -> Vec<Expr> {
        if node.kind() == "sequence_expression" {
            let mut out = Vec::new();
            for child in named(node) {
                out.extend(self.echo_list(child));
            }
            out
        } else {
            vec![self.expr(node)]
        }
    }

    fn if_statement(&mut self, node: Node) -> Stmt {
        let mut branches: Vec<(Option<Expr>, Block)> = Vec::new();
        let condition = node.child_by_field_name("condition").map(|c| self.expr(c));
        branches.push((Some(condition.unwrap_or(Expr::Lit(Value::Bool(false)))), Vec::new()));
        let mut cursor = node.walk();
        let children: Vec<(Option<&str>, Node)> =
            node.children(&mut cursor).enumerate().map(|(i, c)| (node.field_name_for_child(i as u32), c)).collect();
        for (field, child) in children {
            match field {
                Some("body") => {
                    let block = self.body(child);
                    if let Some(last) = branches.last_mut() {
                        last.1.extend(block);
                    }
                }
                Some("alternative") => {
                    let condition = match child.kind() {
                        "else_if_clause" => Some(child.child_by_field_name("condition").map(|c| self.expr(c)).unwrap_or_else(null)),
                        _ => None,
                    };
                    let mut block = Vec::new();
                    let mut seen_body = false;
                    let mut inner_cursor = child.walk();
                    let parts: Vec<(Option<&str>, Node)> = child
                        .children(&mut inner_cursor)
                        .enumerate()
                        .map(|(i, c)| (child.field_name_for_child(i as u32), c))
                        .collect();
                    for (inner_field, part) in parts {
                        if inner_field == Some("body") {
                            self.body_into(part, &mut block);
                            seen_body = true;
                        } else if seen_body && part.kind() == "text_interpolation" {
                            self.statement(part, &mut block);
                        }
                    }
                    branches.push((condition, block));
                }
                None if child.kind() == "text_interpolation" => {
                    if let Some(last) = branches.last_mut() {
                        let mut extra = Vec::new();
                        self.statement(child, &mut extra);
                        last.1.extend(extra);
                    }
                }
                _ => {}
            }
        }
        Stmt::If(branches)
    }

    fn loop_body(&mut self, node: Node) -> Block {
        let mut block = Vec::new();
        let mut in_body = false;
        let mut cursor = node.walk();
        let children: Vec<(Option<&str>, Node)> =
            node.children(&mut cursor).enumerate().map(|(i, c)| (node.field_name_for_child(i as u32), c)).collect();
        for (field, child) in children {
            if field == Some("body") {
                self.body_into(child, &mut block);
                in_body = true;
            } else if !child.is_named() && self.text(child) == ":" {
                in_body = true;
            } else if in_body && child.kind() == "text_interpolation" {
                self.statement(child, &mut block);
            }
        }
        block
    }

    fn foreach_statement(&mut self, node: Node) -> Stmt {
        let body_node = node.child_by_field_name("body");
        let parts: Vec<Node> = named(node).into_iter().filter(|c| c.kind() != "text_interpolation" && Some(*c) != body_node).collect();
        let (Some(subject), Some(binding)) = (parts.first().copied(), parts.get(1).copied()) else {
            return Stmt::Unsupported(self.unsupported(node, "foreach shape"));
        };
        let subject = self.expr(subject);
        let (key, value) = match binding.kind() {
            "pair" => {
                let kv = named(binding);
                match (kv.first(), kv.last()) {
                    (Some(k), Some(v)) if kv.len() == 2 => (Some(self.target(*k)), *v),
                    _ => return Stmt::Unsupported(self.unsupported(node, "foreach pair")),
                }
            }
            _ => (None, binding),
        };
        let by_ref = value.kind() == "by_ref";
        let value = if by_ref { inner(value).map(|v| self.target(v)).unwrap_or_else(null) } else { self.target(value) };
        let body = self.loop_body(node);
        Stmt::Foreach { subject, key, value, by_ref, body }
    }

    fn sequence(&mut self, node: Node, field: &str) -> Vec<Expr> {
        let mut cursor = node.walk();
        let nodes: Vec<Node> = node.children_by_field_name(field, &mut cursor).collect();
        let mut out = Vec::new();
        for n in nodes {
            if n.kind() == "sequence_expression" {
                for part in named(n) {
                    out.extend(self.sequence_flat(part));
                }
            } else {
                out.push(self.expr(n));
            }
        }
        out
    }

    fn sequence_flat(&mut self, node: Node) -> Vec<Expr> {
        if node.kind() == "sequence_expression" {
            named(node).into_iter().flat_map(|n| self.sequence_flat(n)).collect()
        } else {
            vec![self.expr(node)]
        }
    }

    fn for_statement(&mut self, node: Node) -> Stmt {
        let init = self.sequence(node, "initialize");
        let cond = self.sequence(node, "condition");
        let update = self.sequence(node, "update");
        let body = self.loop_body(node);
        Stmt::For { init, cond, update, body }
    }

    fn switch_statement(&mut self, node: Node) -> Stmt {
        let subject = node.child_by_field_name("condition").map(|c| self.expr(c)).unwrap_or_else(null);
        let mut cases: Vec<(Option<Expr>, Block)> = Vec::new();
        if let Some(block) = node.child_by_field_name("body") {
            for case in named(block) {
                match case.kind() {
                    "case_statement" | "default_statement" => {
                        let value_node = case.child_by_field_name("value");
                        let value = value_node.map(|v| self.expr(v));
                        let statements: Vec<Node> = named(case).into_iter().filter(|c| Some(*c) != value_node).collect();
                        let body = self.statements(&statements);
                        let value = if case.kind() == "case_statement" { Some(value.unwrap_or_else(null)) } else { None };
                        cases.push((value, body));
                    }
                    "text_interpolation" => {
                        if let Some(last) = cases.last_mut() {
                            let mut extra = Vec::new();
                            self.statement(case, &mut extra);
                            last.1.extend(extra);
                        }
                    }
                    _ => {}
                }
            }
        }
        Stmt::Switch(subject, cases)
    }

    fn try_statement(&mut self, node: Node) -> Stmt {
        let body = node.child_by_field_name("body").map(|b| self.body(b)).unwrap_or_default();
        let mut catches = Vec::new();
        let mut finally = None;
        for clause in named(node) {
            match clause.kind() {
                "catch_clause" => {
                    let classes = clause
                        .child_by_field_name("type")
                        .map(|t| named(t).into_iter().map(|n| self.resolve(self.text(n))).collect())
                        .unwrap_or_default();
                    let var = clause.child_by_field_name("name").map(|n| self.text(n).trim_start_matches('$').to_owned());
                    let body = clause.child_by_field_name("body").map(|b| self.body(b)).unwrap_or_default();
                    catches.push(Catch { classes, var, body });
                }
                "finally_clause" => {
                    finally = Some(clause.child_by_field_name("body").or_else(|| inner(clause)).map(|b| self.body(b)).unwrap_or_default());
                }
                _ => {}
            }
        }
        Stmt::Try { body, catches, finally }
    }

    fn target(&mut self, node: Node) -> Expr {
        match node.kind() {
            "list_literal" | "array_creation_expression" => self.destructure(node),
            "by_ref" => inner(node).map(|n| self.target(n)).unwrap_or_else(null),
            _ => self.expr(node),
        }
    }

    fn destructure(&mut self, node: Node) -> Expr {
        let mut targets = Vec::new();
        let mut cursor = node.walk();
        let children: Vec<Node> = node.children(&mut cursor).collect();
        let mut pending: Option<Expr> = None;
        let mut filled = false;
        let mut i = 0;
        while i < children.len() {
            let child = children[i];
            i += 1;
            if !child.is_named() {
                if self.text(child) == "," {
                    if !filled {
                        targets.push(ListTarget::Skip);
                    }
                    filled = false;
                }
                continue;
            }
            if child.kind() == "comment" {
                continue;
            }
            if children.get(i).is_some_and(|n| !n.is_named() && self.text(*n) == "=>") {
                pending = Some(self.expr(child));
                i += 1;
                continue;
            }
            if child.kind() == "array_element_initializer" {
                let parts = named(child);
                match parts.as_slice() {
                    [value] => targets.push(ListTarget::Item(None, self.target(*value))),
                    [key, value] => {
                        let key = self.expr(*key);
                        targets.push(ListTarget::Item(Some(key), self.target(*value)));
                    }
                    _ => targets.push(ListTarget::Skip),
                }
                filled = true;
                continue;
            }
            let target = self.target(child);
            targets.push(ListTarget::Item(pending.take(), target));
            filled = true;
        }
        Expr::List(targets)
    }

    fn arguments(&mut self, node: Option<Node>) -> Vec<Arg> {
        let Some(node) = node else { return Vec::new() };
        let mut out = Vec::new();
        for argument in named(node) {
            if argument.kind() != "argument" {
                continue;
            }
            let name_node = argument.child_by_field_name("name");
            let values: Vec<Node> = named(argument).into_iter().filter(|c| Some(*c) != name_node && c.kind() != "reference_modifier").collect();
            let Some(value) = values.last() else { continue };
            let name = name_node.map(|n| self.text(n).to_owned());
            if value.kind() == "variadic_unpacking" {
                let inner = inner(*value).map(|n| self.expr(n)).unwrap_or_else(null);
                out.push(Arg { name, value: inner, spread: true });
            } else {
                out.push(Arg { name, value: self.expr(*value), spread: false });
            }
        }
        out
    }

    fn member(&mut self, node: Option<Node>) -> Member {
        match node {
            Some(n) if n.kind() == "name" => Member::Static(self.text(n).to_owned()),
            Some(n) => Member::Dynamic(boxed(self.expr(n))),
            None => Member::Static(String::new()),
        }
    }

    fn is_first_class(node: Node) -> bool {
        node.child_by_field_name("arguments").is_some_and(|args| {
            let children = named(args);
            children.len() == 1 && children[0].kind() == "variadic_placeholder"
        })
    }

    fn qualified_function(&self, raw: &str, fully_qualified: bool) -> String {
        let imported = if fully_qualified { None } else { self.function_uses.get(&raw.to_ascii_lowercase()).cloned() };
        match imported {
            Some(full) => full,
            None if fully_qualified || self.namespace.is_empty() => raw.to_owned(),
            None => format!("{}\\{raw}", self.namespace),
        }
    }

    pub fn expr(&mut self, node: Node) -> Expr {
        match node.kind() {
            "parenthesized_expression" => inner(node).map(|n| self.expr(n)).unwrap_or_else(null),
            "dynamic_variable_name" => match inner(node) {
                Some(n) if n.kind() == "name" => Expr::Var(self.text(n).to_owned()),
                Some(n) => Expr::VarVar(boxed(self.expr(n))),
                None => null(),
            },
            "variable_name" => {
                let name = self.text(node).trim_start_matches('$');
                if name == "this" {
                    Expr::This
                } else if php_rt::sapi::SUPERGLOBALS.contains(&name) {
                    Expr::Superglobal(name.to_owned())
                } else {
                    Expr::Var(name.to_owned())
                }
            }
            "integer" => Expr::Lit(integer(self.text(node))),
            "float" => Expr::Lit(Value::Float(self.text(node).replace('_', "").parse::<f64>().unwrap_or(0.0))),
            "boolean" => Expr::Lit(Value::Bool(self.text(node).eq_ignore_ascii_case("true"))),
            "null" => null(),
            "string" => Expr::Lit(Value::from(string_literal(self.text(node)))),
            "encapsed_string" => self.interpolated(node),
            "heredoc" | "nowdoc" => self.heredoc(node),
            "array_creation_expression" => self.array(node),
            "binary_expression" => self.binary(node),
            "unary_op_expression" => {
                let operator = node.child_by_field_name("operator").map(|o| self.text(o)).unwrap_or_else(|| {
                    node.children(&mut node.walk()).find(|c| !c.is_named()).map(|c| self.text(c)).unwrap_or_default()
                });
                let Some(argument) = node.child_by_field_name("argument").or_else(|| inner(node)) else {
                    return Expr::Unsupported(self.unsupported(node, "unary expression"));
                };
                let value = boxed(self.expr(argument));
                match operator {
                    "!" => Expr::Unary(UnOp::Not, value),
                    "-" => Expr::Unary(UnOp::Neg, value),
                    "+" => Expr::Unary(UnOp::Plus, value),
                    "~" => Expr::Unary(UnOp::BitNot, value),
                    "@" => Expr::Silence(value, false),
                    other => Expr::Unsupported(self.unsupported(node, &format!("unary {other}"))),
                }
            }
            "cast_expression" => {
                let kind = node.child_by_field_name("type").map(|t| self.text(t).to_ascii_lowercase()).unwrap_or_default();
                let value = boxed(node.child_by_field_name("value").map(|v| self.expr(v)).unwrap_or_else(null));
                let cast = match kind.trim() {
                    "int" | "integer" => Cast::Int,
                    "float" | "double" | "real" => Cast::Float,
                    "bool" | "boolean" => Cast::Bool,
                    "string" | "binary" => Cast::String,
                    "array" => Cast::Array,
                    "object" => Cast::Object,
                    "unset" => Cast::Unset,
                    other => return Expr::Unsupported(self.unsupported(node, &format!("cast {other}"))),
                };
                Expr::Cast(cast, value)
            }
            "conditional_expression" => {
                let condition = boxed(node.child_by_field_name("condition").map(|c| self.expr(c)).unwrap_or_else(null));
                let body = node.child_by_field_name("body").map(|b| boxed(self.expr(b)));
                let alternative = boxed(node.child_by_field_name("alternative").map(|c| self.expr(c)).unwrap_or_else(null));
                Expr::Ternary(condition, body, alternative)
            }
            "assignment_expression" => {
                let (Some(left), Some(right)) = (node.child_by_field_name("left"), node.child_by_field_name("right")) else {
                    return Expr::Unsupported(self.unsupported(node, "assignment"));
                };
                Expr::Assign(boxed(self.target(left)), boxed(self.expr(right)))
            }
            "reference_assignment_expression" => {
                let (Some(left), Some(right)) = (node.child_by_field_name("left"), node.child_by_field_name("right")) else {
                    return Expr::Unsupported(self.unsupported(node, "reference assignment"));
                };
                Expr::AssignRef(boxed(self.target(left)), boxed(self.expr(right)))
            }
            "augmented_assignment_expression" => {
                let (Some(left), Some(right), Some(op)) =
                    (node.child_by_field_name("left"), node.child_by_field_name("right"), node.child_by_field_name("operator"))
                else {
                    return Expr::Unsupported(self.unsupported(node, "compound assignment"));
                };
                let op = match self.text(op) {
                    "+=" => BinOp::Add,
                    "-=" => BinOp::Sub,
                    "*=" => BinOp::Mul,
                    "/=" => BinOp::Div,
                    "%=" => BinOp::Rem,
                    "**=" => BinOp::Pow,
                    ".=" => BinOp::Concat,
                    "|=" => BinOp::BitOr,
                    "&=" => BinOp::BitAnd,
                    "^=" => BinOp::BitXor,
                    "<<=" => BinOp::Shl,
                    ">>=" => BinOp::Shr,
                    "??=" => BinOp::Coalesce,
                    other => return Expr::Unsupported(self.unsupported(node, &format!("operator {other}"))),
                };
                Expr::AssignOp(op, boxed(self.expr(left)), boxed(self.expr(right)))
            }
            "update_expression" => {
                let Some(argument) = node.child_by_field_name("argument") else {
                    return Expr::Unsupported(self.unsupported(node, "update expression"));
                };
                let operator = node.child_by_field_name("operator").map(|o| self.text(o)).unwrap_or("++");
                let prefix = node.child(0).is_some_and(|c| !c.is_named());
                Expr::IncDec { prefix, increment: operator == "++", target: boxed(self.expr(argument)) }
            }
            "function_call_expression" | "member_call_expression" | "nullsafe_member_call_expression" | "scoped_call_expression"
                if Self::is_first_class(node) =>
            {
                self.first_class(node)
            }
            "function_call_expression" => self.function_call(node),
            "member_call_expression" | "nullsafe_member_call_expression" => {
                let object = boxed(node.child_by_field_name("object").map(|o| self.expr(o)).unwrap_or_else(null));
                let method = self.member(node.child_by_field_name("name"));
                let args = self.arguments(node.child_by_field_name("arguments"));
                Expr::MethodCall { object, method, args, nullsafe: node.kind() == "nullsafe_member_call_expression" }
            }
            "member_access_expression" | "nullsafe_member_access_expression" => {
                let object = boxed(node.child_by_field_name("object").map(|o| self.expr(o)).unwrap_or_else(null));
                let name = self.member(node.child_by_field_name("name"));
                Expr::Prop { object, name, nullsafe: node.kind() == "nullsafe_member_access_expression" }
            }
            "scoped_call_expression" => {
                let (Some(class), Some(name)) = (node.child_by_field_name("scope"), node.child_by_field_name("name")) else {
                    return Expr::Unsupported(self.unsupported(node, "static call"));
                };
                let class = self.class_ref(class);
                let method = self.member(Some(name));
                let args = self.arguments(node.child_by_field_name("arguments"));
                Expr::StaticCall { class, method, args }
            }
            "class_constant_access_expression" => {
                let parts = named(node);
                let (Some(class), Some(name)) = (parts.first(), parts.last()) else {
                    return Expr::Unsupported(self.unsupported(node, "class constant"));
                };
                Expr::ClassConst(self.class_ref(*class), self.text(*name).to_owned())
            }
            "scoped_property_access_expression" => {
                let class = node.child_by_field_name("scope").map(|c| self.class_ref(c)).unwrap_or(ClassRef::SelfRef);
                let name = node.child_by_field_name("name").map(|n| self.text(n).trim_start_matches('$').to_owned()).unwrap_or_default();
                Expr::StaticProp(class, name)
            }
            "object_creation_expression" => {
                let children = named(node);
                let args = self.arguments(children.iter().find(|c| c.kind() == "arguments").copied());
                let Some(class) = children.iter().find(|c| c.kind() != "arguments") else {
                    return Expr::Unsupported(self.unsupported(node, "new"));
                };
                if class.kind() == "anonymous_class" {
                    return Expr::Unsupported(self.unsupported(node, "anonymous classes are not supported in interpreted PHP"));
                }
                Expr::New(self.class_ref(*class), args)
            }
            "anonymous_function" | "arrow_function" => self.closure(node),
            "throw_expression" => Expr::Throw(boxed(inner(node).map(|n| self.expr(n)).unwrap_or_else(null))),
            "match_expression" => self.match_expression(node),
            "print_intrinsic" => Expr::Print(boxed(inner(node).map(|n| self.expr(n)).unwrap_or_else(null))),
            "sequence_expression" => Expr::Seq(named(node).into_iter().map(|n| self.expr(n)).collect()),
            "by_ref" => inner(node).map(|n| self.expr(n)).unwrap_or_else(null),
            "clone_expression" => Expr::Clone(boxed(inner(node).map(|n| self.expr(n)).unwrap_or_else(null))),
            "error_suppression_expression" => {
                let operand = inner(node);
                let call = operand.is_some_and(|n| n.kind() == "function_call_expression");
                Expr::Silence(boxed(operand.map(|n| self.expr(n)).unwrap_or_else(null)), call)
            }
            "subscript_expression" => {
                let parts = named(node);
                match (parts.first(), parts.get(1)) {
                    (Some(base), Some(key)) => {
                        let in_string = node.parent().is_some_and(|p| matches!(p.kind(), "encapsed_string" | "heredoc_body"));
                        let key = if in_string && key.kind() == "name" { Expr::Lit(Value::from(self.text(*key))) } else { self.expr(*key) };
                        Expr::Index(boxed(self.expr(*base)), Some(boxed(key)))
                    }
                    (Some(base), None) => Expr::Index(boxed(self.expr(*base)), None),
                    _ => Expr::Unsupported(self.unsupported(node, "subscript")),
                }
            }
            "name" | "qualified_name" | "relative_name" => match self.text(node) {
                "__DIR__" => Expr::Lit(Value::from(self.source.dir.as_str())),
                "__FILE__" => Expr::Lit(Value::from(self.source.path.as_str())),
                "__LINE__" => Expr::Lit(Value::Int(node.start_position().row as i64 + 1)),
                "__CLASS__" if self.source.eval => Expr::MagicClass,
                "__CLASS__" => Expr::Lit(Value::from("")),
                "__NAMESPACE__" => Expr::Lit(Value::from(self.namespace.as_str())),
                "__FUNCTION__" | "__METHOD__" => Expr::Lit(Value::from(if self.in_closure { "{closure}" } else { "" })),
                text => self.constant(text),
            },
            "require_expression" | "require_once_expression" | "include_expression" | "include_once_expression" => {
                let kind = match node.kind() {
                    "require_expression" => Include::Require,
                    "require_once_expression" => Include::RequireOnce,
                    "include_expression" => Include::Include,
                    _ => Include::IncludeOnce,
                };
                Expr::Include(kind, boxed(inner(node).map(|n| self.expr(n)).unwrap_or_else(null)))
            }
            "list_literal" => self.destructure(node),
            "exit_statement" => Expr::Exit(inner(node).map(|e| boxed(self.expr(e)))),
            other => Expr::Unsupported(self.unsupported(node, &format!("expression {other}"))),
        }
    }

    fn constant(&self, name: &str) -> Expr {
        let bare = name.trim_start_matches('\\');
        let literal = match bare.to_ascii_uppercase().as_str() {
            "PHP_EOL" => Value::from("\n"),
            "PHP_INT_MAX" => Value::Int(i64::MAX),
            "PHP_INT_MIN" => Value::Int(i64::MIN),
            "PHP_INT_SIZE" => Value::Int(8),
            "PHP_FLOAT_EPSILON" => Value::Float(f64::EPSILON),
            "M_PI" => Value::Float(std::f64::consts::PI),
            "NAN" => Value::Float(f64::NAN),
            "INF" => Value::Float(f64::INFINITY),
            "TRUE" => Value::Bool(true),
            "FALSE" => Value::Bool(false),
            "NULL" => Value::Null,
            upper => match php_rt::constant(upper) {
                Some(value) => Value::Int(value),
                None => {
                    let lookup = if name.starts_with('\\') || name.contains('\\') || self.namespace.is_empty() {
                        bare.to_owned()
                    } else {
                        format!("{}\\{bare}", self.namespace)
                    };
                    return Expr::Const(lookup);
                }
            },
        };
        Expr::Lit(literal)
    }

    fn binary(&mut self, node: Node) -> Expr {
        let (Some(left), Some(right), Some(op)) =
            (node.child_by_field_name("left"), node.child_by_field_name("right"), node.child_by_field_name("operator"))
        else {
            return Expr::Unsupported(self.unsupported(node, "binary expression"));
        };
        let op = self.text(op).to_ascii_lowercase();
        if op == "instanceof" {
            let class = self.class_ref(right);
            return Expr::InstanceOf(boxed(self.expr(left)), class);
        }
        let op = match op.as_str() {
            "+" => BinOp::Add,
            "-" => BinOp::Sub,
            "*" => BinOp::Mul,
            "/" => BinOp::Div,
            "%" => BinOp::Rem,
            "**" => BinOp::Pow,
            "." => BinOp::Concat,
            "==" => BinOp::Eq,
            "!=" | "<>" => BinOp::NotEq,
            "===" => BinOp::Identical,
            "!==" => BinOp::NotIdentical,
            "<" => BinOp::Lt,
            "<=" => BinOp::Le,
            ">" => BinOp::Gt,
            ">=" => BinOp::Ge,
            "<=>" => BinOp::Spaceship,
            "&&" | "and" => BinOp::And,
            "||" | "or" => BinOp::Or,
            "xor" => BinOp::Xor,
            "??" => BinOp::Coalesce,
            "&" => BinOp::BitAnd,
            "|" => BinOp::BitOr,
            "^" => BinOp::BitXor,
            "<<" => BinOp::Shl,
            ">>" => BinOp::Shr,
            other => return Expr::Unsupported(self.unsupported(node, &format!("operator {other}"))),
        };
        Expr::Binary(op, boxed(self.expr(left)), boxed(self.expr(right)))
    }

    fn function_call(&mut self, node: Node) -> Expr {
        let Some(function) = node.child_by_field_name("function") else {
            return Expr::Unsupported(self.unsupported(node, "call"));
        };
        let args_node = node.child_by_field_name("arguments");
        if !matches!(function.kind(), "name" | "qualified_name" | "relative_name") {
            let callee = boxed(self.expr(function));
            return Expr::CallValue(callee, self.arguments(args_node));
        }
        let written = self.text(function);
        let fully_qualified = written.starts_with('\\');
        let raw = written.trim_start_matches('\\');
        let namespaced =
            raw.contains('\\') || (!fully_qualified && self.function_uses.get(&raw.to_ascii_lowercase()).is_some_and(|full| full.contains('\\')));
        let bare = (!namespaced).then(|| raw.to_ascii_lowercase());
        let args = self.arguments(args_node);
        match bare.as_deref() {
            Some("isset") => return Expr::Isset(args.into_iter().map(|a| a.value).collect()),
            Some("empty") => return Expr::Empty(boxed(args.into_iter().next().map(|a| a.value).unwrap_or_else(null))),
            Some("exit" | "die") => return Expr::Exit(args.into_iter().next().map(|a| boxed(a.value))),
            _ => {}
        }
        let qualified = self.qualified_function(raw, fully_qualified);
        Expr::Call(FunctionName { qualified, builtin: bare }, args)
    }

    fn first_class(&mut self, node: Node) -> Expr {
        match node.kind() {
            "function_call_expression" => {
                let Some(function) = node.child_by_field_name("function") else {
                    return Expr::Unsupported(self.unsupported(node, "first-class callable"));
                };
                if matches!(function.kind(), "name" | "qualified_name") {
                    let written = self.text(function);
                    let bare = written.trim_start_matches('\\').to_owned();
                    let raw = match self.function_uses.get(&bare.to_ascii_lowercase()) {
                        Some(full) if !written.starts_with('\\') => full.clone(),
                        _ if written.starts_with('\\') || bare.contains('\\') || self.namespace.is_empty() => bare.clone(),
                        _ if php_rt::builtins::is_known_function(&bare) => bare.clone(),
                        _ => format!("{}\\{bare}", self.namespace),
                    };
                    Expr::FirstClass(Callable::Function(raw))
                } else {
                    Expr::FirstClass(Callable::Value(boxed(self.expr(function))))
                }
            }
            "scoped_call_expression" => {
                let (Some(class), Some(name)) = (node.child_by_field_name("scope"), node.child_by_field_name("name")) else {
                    return Expr::Unsupported(self.unsupported(node, "first-class callable"));
                };
                Expr::FirstClass(Callable::Static(self.class_ref(class), self.text(name).to_owned()))
            }
            _ => {
                let (Some(object), Some(name)) = (node.child_by_field_name("object"), node.child_by_field_name("name")) else {
                    return Expr::Unsupported(self.unsupported(node, "first-class callable"));
                };
                Expr::FirstClass(Callable::Method(boxed(self.expr(object)), self.text(name).to_owned()))
            }
        }
    }

    fn array(&mut self, node: Node) -> Expr {
        let mut items = Vec::new();
        for element in named(node) {
            if element.kind() != "array_element_initializer" {
                continue;
            }
            let parts = named(element);
            match parts.as_slice() {
                [spread] if spread.kind() == "variadic_unpacking" => {
                    let value = inner(*spread).map(|n| self.expr(n)).unwrap_or_else(null);
                    items.push(Item { key: None, value, spread: true });
                }
                [value] => {
                    items.push(Item { key: None, value: self.expr(*value), spread: false });
                }
                [key, value] => {
                    let key = self.expr(*key);
                    items.push(Item { key: Some(key), value: self.expr(*value), spread: false });
                }
                _ => return Expr::Unsupported(self.unsupported(element, "array element")),
            }
        }
        Expr::Array(items)
    }

    fn interpolated(&mut self, node: Node) -> Expr {
        let mut parts = Vec::new();
        for part in named(node) {
            match part.kind() {
                "string_content" => parts.push(Part::Text(self.text(part).to_owned())),
                "escape_sequence" => parts.push(Part::Text(unescape_double(self.text(part)))),
                _ => parts.push(Part::Expr(self.expr(part))),
            }
        }
        literal_parts(parts)
    }

    fn heredoc(&mut self, node: Node) -> Expr {
        let source = self.text(node);
        let base = node.start_byte();
        let Some(body) = named(node).into_iter().find(|c| c.kind() == "heredoc_body" || c.kind() == "nowdoc_body") else {
            return Expr::Lit(Value::from(""));
        };
        let nowdoc = node.kind() == "nowdoc";
        let indent = named(node)
            .into_iter()
            .find(|c| c.kind() == "heredoc_end")
            .map(|end| {
                let before = &source[..end.start_byte() - base];
                before[before.rfind('\n').map_or(0, |i| i + 1)..].to_owned()
            })
            .filter(|prefix| prefix.chars().all(|c| c == ' ' || c == '\t'))
            .unwrap_or_default();
        enum Piece<'t> {
            Text(String),
            Node(Node<'t>),
        }
        let mut pieces: Vec<Piece> = Vec::new();
        let push_text = |pieces: &mut Vec<Piece>, text: &str| match pieces.last_mut() {
            Some(Piece::Text(existing)) => existing.push_str(text),
            _ => pieces.push(Piece::Text(text.to_owned())),
        };
        let mut cursor = body.start_byte();
        if !nowdoc {
            for child in named(body) {
                if matches!(child.kind(), "string_content" | "escape_sequence" | "nowdoc_string") {
                    continue;
                }
                let gap = &source[cursor - base..child.start_byte() - base];
                let braced = gap.ends_with('{') && source[child.end_byte() - base..].starts_with('}');
                push_text(&mut pieces, if braced { &gap[..gap.len() - 1] } else { gap });
                pieces.push(Piece::Node(child));
                cursor = child.end_byte() + usize::from(braced);
            }
        }
        push_text(&mut pieces, &source[cursor - base..body.end_byte() - base]);
        let count = pieces.len();
        let mut line_start = true;
        let mut parts = Vec::new();
        for (index, piece) in pieces.into_iter().enumerate() {
            match piece {
                Piece::Node(child) => {
                    line_start = false;
                    parts.push(Part::Expr(self.expr(child)));
                }
                Piece::Text(mut text) => {
                    if index == 0
                        && let Some(rest) = text.strip_prefix('\n')
                    {
                        text = rest.to_owned();
                    }
                    if index + 1 == count {
                        let cut = text.rfind('\n').filter(|i| text[i + 1..].chars().all(|c| c == ' ' || c == '\t'));
                        match cut {
                            Some(i) => text.truncate(i),
                            None if text.chars().all(|c| c == ' ' || c == '\t') => text.clear(),
                            None => {}
                        }
                    }
                    let mut out = String::with_capacity(text.len());
                    for (n, line) in text.split('\n').enumerate() {
                        if n > 0 {
                            out.push('\n');
                        }
                        let at_start = n > 0 || line_start;
                        out.push_str(if at_start { line.strip_prefix(indent.as_str()).unwrap_or(line) } else { line });
                    }
                    line_start = out.ends_with('\n');
                    let value = if nowdoc { out } else { unescape_double(&out) };
                    if !value.is_empty() {
                        parts.push(Part::Text(value));
                    }
                }
            }
        }
        literal_parts(parts)
    }

    fn closure(&mut self, node: Node) -> Expr {
        let arrow = node.kind() == "arrow_function";
        let params = self.params(node.child_by_field_name("parameters"));
        let uses: Vec<(String, bool)> = named(node)
            .into_iter()
            .filter(|c| c.kind() == "anonymous_function_use_clause")
            .flat_map(|u| named(u))
            .filter(|v| matches!(v.kind(), "variable_name" | "by_ref"))
            .map(|v| (self.text(v).trim_start_matches(['&', ' ']).trim_start_matches('$').to_owned(), v.kind() == "by_ref"))
            .collect();
        let is_static = node.child_by_field_name("static_modifier").is_some() || named(node).iter().any(|c| c.kind() == "static_modifier");
        let return_type = node.child_by_field_name("return_type").map(|t| self.resolve_type(self.text(t)));
        let body_node = node.child_by_field_name("body");
        let generator = body_node.is_some_and(|b| b.kind() == "yield_expression" || contains_yield(b));
        let mut free = BTreeSet::new();
        if arrow && let Some(body) = body_node {
            if body.kind() == "variable_name" {
                free.insert(self.text(body).trim_start_matches('$').to_owned());
            }
            self.free_variables(body, &mut free);
            for param in &params {
                free.remove(&param.name);
            }
        }
        let outer = self.in_closure;
        self.in_closure = true;
        let body = match body_node {
            Some(b) if arrow => Body::Expr(self.expr(b)),
            Some(b) => Body::Block(self.body(b)),
            None => Body::Block(Vec::new()),
        };
        self.in_closure = outer;
        Expr::Closure(Arc::new(Function { params, uses, body, is_static, arrow, generator, free: free.into_iter().collect(), return_type, meta: Default::default() }))
    }

    fn params(&mut self, node: Option<Node>) -> Vec<Param> {
        let Some(node) = node else { return Vec::new() };
        let mut out = Vec::new();
        for param in named(node) {
            let Some(name) = param.child_by_field_name("name") else { continue };
            let default_node = param.child_by_field_name("default_value");
            let type_name = param
                .child_by_field_name("type")
                .map(|t| implicitly_nullable(self.resolve_type(self.text(t)), default_node.map(|d| self.text(d))));
            out.push(Param {
                name: self.text(name).trim_start_matches(['&', '$']).to_owned(),
                default: default_node.map(|d| self.expr(d)),
                by_ref: param.child_by_field_name("reference_modifier").is_some(),
                variadic: param.kind() == "variadic_parameter",
                type_name,
            });
        }
        out
    }

    fn resolve_type(&self, text: &str) -> String {
        let mut out = String::new();
        let mut token = String::new();
        let flush = |token: &mut String, out: &mut String| {
            if token.is_empty() {
                return;
            }
            let lower = token.to_ascii_lowercase();
            if BUILTIN_TYPES.contains(&lower.as_str()) {
                out.push_str(&lower);
            } else {
                out.push_str(&self.resolve(token));
            }
            token.clear();
        };
        for c in text.chars() {
            if c.is_alphanumeric() || c == '_' || c == '\\' {
                token.push(c);
            } else {
                flush(&mut token, &mut out);
                if !c.is_whitespace() {
                    out.push(c);
                }
            }
        }
        flush(&mut token, &mut out);
        out
    }

    fn free_variables(&self, node: Node, out: &mut BTreeSet<String>) {
        for child in node.named_children(&mut node.walk()) {
            if child.kind() == "variable_name" {
                let name = self.text(child).trim_start_matches('$').to_owned();
                if name != "this" {
                    out.insert(name);
                }
            } else {
                self.free_variables(child, out);
            }
        }
    }

    fn match_expression(&mut self, node: Node) -> Expr {
        let subject = boxed(node.child_by_field_name("condition").map(|c| self.expr(c)).unwrap_or_else(null));
        let mut arms = Vec::new();
        if let Some(block) = node.child_by_field_name("body") {
            for arm in named(block) {
                let result = arm.child_by_field_name("return_expression").map(|r| self.expr(r)).unwrap_or_else(null);
                match arm.kind() {
                    "match_conditional_expression" => {
                        let conditions = arm
                            .child_by_field_name("conditional_expressions")
                            .map(|list| named(list).into_iter().map(|c| self.expr(c)).collect())
                            .unwrap_or_default();
                        arms.push((Some(conditions), result));
                    }
                    "match_default_expression" => arms.push((None, result)),
                    _ => {}
                }
            }
        }
        Expr::Match(subject, arms)
    }
}

const BUILTIN_TYPES: &[&str] = &[
    "int", "float", "string", "bool", "array", "callable", "iterable", "object", "mixed", "void", "null", "never", "false", "true", "static",
    "self", "parent",
];

fn implicitly_nullable(type_name: String, default: Option<&str>) -> String {
    let null_default = default.is_some_and(|d| d.trim().eq_ignore_ascii_case("null"));
    let nullable = type_name.starts_with('?') || type_name == "mixed" || type_name.split('|').any(|p| p == "null");
    if !null_default || nullable {
        return type_name;
    }
    if type_name.contains('|') || type_name.contains('&') {
        let wrapped = if type_name.contains('&') && !type_name.contains('|') { format!("({type_name})") } else { type_name };
        format!("{wrapped}|null")
    } else {
        format!("?{type_name}")
    }
}

fn literal_parts(parts: Vec<Part>) -> Expr {
    if parts.iter().all(|p| matches!(p, Part::Text(_))) {
        let text: String = parts
            .into_iter()
            .map(|p| match p {
                Part::Text(t) => t,
                Part::Expr(_) => String::new(),
            })
            .collect();
        return Expr::Lit(Value::Str(text));
    }
    Expr::Interp(parts)
}

fn contains_yield(node: Node) -> bool {
    for child in node.named_children(&mut node.walk()) {
        match child.kind() {
            "anonymous_function" | "arrow_function" | "class_declaration" | "function_definition" => {}
            "yield_expression" => return true,
            _ => {
                if contains_yield(child) {
                    return true;
                }
            }
        }
    }
    false
}

fn integer(text: &str) -> Value {
    let clean = text.replace('_', "");
    let lower = clean.to_ascii_lowercase();
    let parsed = if let Some(hex) = lower.strip_prefix("0x") {
        i64::from_str_radix(hex, 16)
    } else if let Some(bin) = lower.strip_prefix("0b") {
        i64::from_str_radix(bin, 2)
    } else if let Some(oct) = lower.strip_prefix("0o") {
        i64::from_str_radix(oct, 8)
    } else if lower.len() > 1 && lower.starts_with('0') {
        i64::from_str_radix(&lower[1..], 8)
    } else {
        lower.parse::<i64>()
    };
    match parsed {
        Ok(i) => Value::Int(i),
        Err(_) => Value::Float(clean.parse::<f64>().unwrap_or(0.0)),
    }
}

fn string_literal(text: &str) -> String {
    let text = text.strip_prefix(['b', 'B']).unwrap_or(text);
    if let Some(inner) = text.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')) {
        let mut out = String::new();
        let mut chars = inner.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\\' && matches!(chars.peek(), Some('\\' | '\'')) {
                out.push(chars.next().unwrap_or_default());
            } else {
                out.push(c);
            }
        }
        out
    } else if let Some(inner) = text.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
        unescape_double(inner)
    } else {
        text.to_owned()
    }
}

fn unescape_double(s: &str) -> String {
    let mut out: Vec<u8> = Vec::new();
    let push = |out: &mut Vec<u8>, c: char| out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c != '\\' || i + 1 >= chars.len() {
            push(&mut out, c);
            i += 1;
            continue;
        }
        let next = chars[i + 1];
        i += 2;
        match next {
            'n' => out.push(b'\n'),
            't' => out.push(b'\t'),
            'r' => out.push(b'\r'),
            'v' => out.push(b'\x0b'),
            'e' => out.push(b'\x1b'),
            'f' => out.push(b'\x0c'),
            '\\' => out.push(b'\\'),
            '$' => out.push(b'$'),
            '"' => out.push(b'"'),
            'x' => {
                let hex: String = chars[i..].iter().take(2).take_while(|c| c.is_ascii_hexdigit()).collect();
                if hex.is_empty() {
                    out.extend_from_slice(b"\\x");
                } else {
                    i += hex.len();
                    out.push(u8::from_str_radix(&hex, 16).unwrap_or(0));
                }
            }
            'u' if chars.get(i) == Some(&'{') => {
                let code: String = chars[i + 1..].iter().take_while(|c| **c != '}').collect();
                i += code.len() + 2;
                push(&mut out, u32::from_str_radix(&code, 16).ok().and_then(char::from_u32).unwrap_or('\u{fffd}'));
            }
            '0'..='7' => {
                let oct: String = std::iter::once(next).chain(chars[i..].iter().copied().take(2).take_while(|c| ('0'..='7').contains(c))).collect();
                i += oct.len() - 1;
                out.push(u16::from_str_radix(&oct, 8).unwrap_or(0) as u8);
            }
            other => {
                push(&mut out, '\\');
                push(&mut out, other);
            }
        }
    }
    php_rt::bytes::from_vec(out)
}
