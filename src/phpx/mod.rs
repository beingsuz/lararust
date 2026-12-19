mod class;
mod expr;
mod scope;
mod stmt;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use tree_sitter::{Node, Parser};

pub use class::ClassOut;

#[derive(Debug, Clone, Default)]
pub struct TraitSource {
    pub body: String,
    pub uses: BTreeMap<String, String>,
    pub file: String,
}

pub type Traits = BTreeMap<String, TraitSource>;

pub struct Options {
    pub host: String,
    pub file_id: String,
    pub traits: Traits,
    pub runtime_requires: bool,
    pub ref_methods: std::sync::Arc<BTreeSet<String>>,
}

impl Default for Options {
    fn default() -> Self {
        Self { host: "__host".into(), file_id: "file".into(), traits: Traits::new(), runtime_requires: false, ref_methods: Default::default() }
    }
}

pub fn collect_ref_methods(source: &str, into: &mut BTreeSet<String>) {
    let tree = parse(source);
    let file = scan(source);
    let mut stack = vec![tree.root_node()];
    while let Some(node) = stack.pop() {
        if matches!(node.kind(), "method_declaration" | "function_definition")
            && let (Some(name), Some(params)) = (node.child_by_field_name("name"), node.child_by_field_name("parameters"))
            && params.named_children(&mut params.walk()).any(|p| p.child_by_field_name("reference_modifier").is_some())
        {
            into.insert(file.text(name).to_ascii_lowercase());
        }
        let mut cursor = node.walk();
        stack.extend(node.named_children(&mut cursor));
    }
}

fn parse(source: &str) -> tree_sitter::Tree {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_php::LANGUAGE_PHP.into())
        .expect("php grammar");
    parser.parse(source, None).expect("parse")
}

fn scan<'s>(source: &'s str) -> File<'s> {
    File {
        src: source.as_bytes(),
        host: String::new(),
        namespace: RefCell::new(String::new()),
        uses: RefCell::new(BTreeMap::new()),
        function_uses: RefCell::new(BTreeMap::new()),
        unsupported: RefCell::new(Vec::new()),
        anonymous: RefCell::new(Vec::new()),
        functions: RefCell::new(Vec::new()),
        ref_functions: RefCell::new(Vec::new()),
        nested_functions: RefCell::new(Vec::new()),
        pending_uses: RefCell::new(BTreeMap::new()),
        file_id: String::new(),
        runtime_requires: false,
        ref_methods: Default::default(),
    }
}

fn walk_declarations<'t>(file: &File, node: Node<'t>, found: &mut Vec<Node<'t>>, kind: &str) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "namespace_definition" => {
                if let Some(name) = child.child_by_field_name("name") {
                    *file.namespace.borrow_mut() = file.text(name).to_owned();
                }
                if let Some(body) = child.child_by_field_name("body") {
                    walk_declarations(file, body, found, kind);
                }
            }
            "namespace_use_declaration" => file.collect_uses(child),
            k if k == kind => found.push(child),
            _ => {}
        }
    }
}

pub fn referenced_classes(source: &str) -> BTreeSet<String> {
    let tree = parse(source);
    let file = scan(source);
    let mut out = BTreeSet::new();
    collect_references(&file, tree.root_node(), &mut out);
    out
}

fn collect_references(file: &File, node: Node, out: &mut BTreeSet<String>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "namespace_definition" => {
                if let Some(name) = child.child_by_field_name("name") {
                    *file.namespace.borrow_mut() = file.text(name).to_owned();
                }
                if let Some(body) = child.child_by_field_name("body") {
                    collect_references(file, body, out);
                }
                continue;
            }
            "namespace_use_declaration" => {
                file.collect_uses(child);
                continue;
            }
            "string" | "encapsed_string" if child.named_children(&mut child.walk()).all(|c| matches!(c.kind(), "string_content" | "string_value" | "escape_sequence")) => {
                let text = expr::string_literal(file, child);
                let trimmed = text.trim_start_matches('\\');
                if trimmed.contains('\\')
                    && trimmed.len() < 200
                    && trimmed.split('\\').all(|part| !part.is_empty() && part.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
                {
                    out.insert(trimmed.to_owned());
                }
            }
            "name" | "qualified_name" => {
                let parent = child.parent().map(|p| p.kind()).unwrap_or_default();
                if matches!(
                    parent,
                    "object_creation_expression"
                        | "scoped_call_expression"
                        | "class_constant_access_expression"
                        | "scoped_property_access_expression"
                        | "base_clause"
                        | "class_interface_clause"
                        | "use_declaration"
                        | "named_type"
                        | "type_list"
                        | "binary_expression"
                        | "attribute"
                        | "catch_clause"
                ) {
                    let text = file.text(child);
                    if !matches!(text.to_ascii_lowercase().as_str(), "self" | "static" | "parent") {
                        out.insert(file.resolve(text));
                    }
                }
            }
            _ => {}
        }
        collect_references(file, child, out);
    }
}

pub fn required_prefixes(source: &str) -> BTreeSet<String> {
    let tree = parse(source);
    let file = scan(source);
    let mut out = BTreeSet::new();
    collect_requires(&file, tree.root_node(), &mut out);
    out
}

fn literal_prefix(file: &File, node: Node, out: &mut String) -> bool {
    match node.kind() {
        "parenthesized_expression" => node.named_child(0).is_some_and(|n| literal_prefix(file, n, out)),
        "name" if file.text(node) == "__DIR__" => {
            out.push_str("__DIR__");
            true
        }
        "string" | "encapsed_string" if node.named_children(&mut node.walk()).all(|c| matches!(c.kind(), "string_content" | "string_value")) => {
            out.push_str(&expr::string_literal(file, node));
            true
        }
        "binary_expression" if node.child_by_field_name("operator").is_some_and(|o| file.text(o) == ".") => {
            let Some(left) = node.child_by_field_name("left") else { return false };
            if !literal_prefix(file, left, out) {
                return false;
            }
            node.child_by_field_name("right").is_some_and(|r| literal_prefix(file, r, out))
        }
        _ => false,
    }
}

fn leftmost_concat<'t>(file: &File, node: Node<'t>) -> Node<'t> {
    let mut current = node;
    loop {
        let literal = |n: Node| {
            let mut probe = String::new();
            literal_prefix(file, n, &mut probe)
        };
        if literal(current) {
            return current;
        }
        match current.child_by_field_name("left") {
            Some(left) if current.kind() == "binary_expression" => current = left,
            _ => return current,
        }
    }
}

fn collect_requires(file: &File, node: Node, out: &mut BTreeSet<String>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        let target = match child.kind() {
            "require_expression" | "require_once_expression" | "include_expression" | "include_once_expression" => child.named_child(0),
            "binary_expression" => Some(child),
            _ => None,
        };
        if let Some(target) = target {
            let mut prefix = String::new();
            literal_prefix(file, leftmost_concat(file, target), &mut prefix);
            if prefix.starts_with("__DIR__") && prefix.len() > "__DIR__".len() {
                out.insert(prefix);
            }
        }
        collect_requires(file, child, out);
    }
}

pub fn collect_traits(source: &str, into: &mut Traits) {
    collect_traits_from(source, "", into);
}

pub fn collect_traits_from(source: &str, file_id: &str, into: &mut Traits) {
    let tree = parse(source);
    let file = scan(source);
    let mut found = Vec::new();
    walk_declarations(&file, tree.root_node(), &mut found, "trait_declaration");
    for node in found {
        let Some(name) = node.child_by_field_name("name") else { continue };
        let Some(body) = node.child_by_field_name("body") else { continue };
        let mut qualified = file.text(body).to_owned();
        let mut edits = Vec::new();
        let mut stack = vec![body];
        while let Some(current) = stack.pop() {
            let mut cursor = current.walk();
            for child in current.named_children(&mut cursor) {
                if matches!(child.kind(), "name" | "qualified_name") {
                    let parent = child.parent().map(|p| p.kind()).unwrap_or_default();
                    let written = file.text(child);
                    let reserved = matches!(written.to_ascii_lowercase().as_str(), "self" | "static" | "parent" | "array" | "callable" | "iterable" | "mixed" | "void" | "never" | "null" | "false" | "true" | "bool" | "int" | "float" | "string" | "object");
                    let is_class_ref = matches!(
                        parent,
                        "object_creation_expression"
                            | "scoped_call_expression"
                            | "class_constant_access_expression"
                            | "scoped_property_access_expression"
                            | "use_declaration"
                            | "named_type"
                            | "type_list"
                            | "attribute"
                            | "catch_clause"
                            | "base_clause"
                            | "class_interface_clause"
                    ) || (parent == "binary_expression" && child.prev_sibling().is_some_and(|op| file.text(op) == "instanceof"));
                    let scoped_target = parent == "scoped_call_expression" || parent == "class_constant_access_expression" || parent == "scoped_property_access_expression";
                    let is_scope_side = !scoped_target || child.parent().and_then(|p| p.child_by_field_name("scope")).is_some_and(|s| s.id() == child.id()) || (parent == "class_constant_access_expression" && child.prev_named_sibling().is_none());
                    if is_class_ref && is_scope_side && !reserved && !written.starts_with('\\') {
                        edits.push((child.start_byte() - body.start_byte(), child.end_byte() - body.start_byte(), format!("\\{}", file.resolve(written))));
                        continue;
                    }
                    if parent == "function_call_expression"
                        && child.parent().and_then(|p| p.child_by_field_name("function")).is_some_and(|f| f.id() == child.id())
                        && let Some(full) = file.function_uses.borrow().get(&written.to_ascii_lowercase())
                    {
                        edits.push((child.start_byte() - body.start_byte(), child.end_byte() - body.start_byte(), format!("\\{full}")));
                        continue;
                    }
                }
                stack.push(child);
            }
        }
        edits.sort_by(|a, b| b.0.cmp(&a.0));
        for (start, end, replacement) in edits {
            qualified.replace_range(start..end, &replacement);
        }
        let text = qualified.as_str();
        let inner = text.strip_prefix('{').and_then(|t| t.strip_suffix('}')).unwrap_or(text);
        let namespace = file.namespace.borrow().clone();
        let fqcn = if namespace.is_empty() { file.text(name).to_owned() } else { format!("{namespace}\\{}", file.text(name)) };
        let mut uses = file.uses.borrow().clone();
        uses.insert(file.text(name).to_ascii_lowercase(), fqcn.clone());
        into.insert(fqcn.to_ascii_lowercase(), TraitSource { body: inner.to_owned(), uses, file: file_id.to_owned() });
    }
}

fn member_name(file: &File, member: Node) -> Option<String> {
    match member.kind() {
        "method_declaration" => member.child_by_field_name("name").map(|n| file.text(n).to_ascii_lowercase()),
        "property_declaration" => member
            .named_children(&mut member.walk())
            .find(|c| c.kind() == "property_element")
            .and_then(|e| e.child_by_field_name("name"))
            .map(|n| format!("${}", file.text(n).trim_start_matches('$'))),
        _ => None,
    }
}

struct TraitRules {
    excluded: BTreeSet<(String, String)>,
    aliases: Vec<(Option<String>, String, String)>,
}

fn trait_rules(file: &File, declaration: Node) -> TraitRules {
    let mut rules = TraitRules { excluded: BTreeSet::new(), aliases: Vec::new() };
    let Some(list) = declaration.named_children(&mut declaration.walk()).find(|c| c.kind() == "use_list") else {
        return rules;
    };
    for clause in list.named_children(&mut list.walk()) {
        let text = file.text(clause).trim().trim_end_matches(';').to_owned();
        if let Some((left, right)) = text.split_once(" insteadof ") {
            let method = left.rsplit("::").next().unwrap_or(left).trim().to_ascii_lowercase();
            for loser in right.split(',') {
                rules.excluded.insert((file.resolve(loser.trim()).to_ascii_lowercase(), method.clone()));
            }
        } else if let Some((left, right)) = text.split_once(" as ") {
            let (owner, method) = match left.split_once("::") {
                Some((owner, method)) => (Some(file.resolve(owner.trim()).to_ascii_lowercase()), method.trim().to_owned()),
                None => (None, left.trim().to_owned()),
            };
            let alias = right.split_whitespace().last().unwrap_or("").to_owned();
            if !alias.is_empty() && !matches!(alias.as_str(), "public" | "protected" | "private") {
                rules.aliases.push((owner, method.to_ascii_lowercase(), alias));
            }
        }
    }
    rules
}

fn filtered_trait_body(source: &TraitSource, fqcn: &str, taken: &mut BTreeSet<String>, rules: &TraitRules) -> String {
    let wrapped = format!("<?php class __Trait {{{}}}", source.body);
    let tree = parse(&wrapped);
    let file = scan(&wrapped);
    let mut classes = Vec::new();
    walk_declarations(&file, tree.root_node(), &mut classes, "class_declaration");
    let Some(body) = classes.first().and_then(|c| c.child_by_field_name("body")) else {
        return source.body.clone();
    };
    let mut out = String::new();
    let mut aliased = String::new();
    for member in body.named_children(&mut body.walk()) {
        let text = file.text(member);
        if let Some(name) = member_name(&file, member) {
            for (owner, method, alias) in &rules.aliases {
                if *method == name && owner.as_deref().is_none_or(|o| o.eq_ignore_ascii_case(fqcn)) && !taken.contains(&alias.to_ascii_lowercase()) {
                    if let Some(name_node) = member.child_by_field_name("name") {
                        let start = name_node.start_byte() - member.start_byte();
                        let end = name_node.end_byte() - member.start_byte();
                        aliased.push_str(&format!("{}{alias}{}\n", &text[..start], &text[end..]));
                        taken.insert(alias.to_ascii_lowercase());
                    }
                }
            }
            if taken.contains(&name) || rules.excluded.contains(&(fqcn.to_ascii_lowercase(), name.clone())) {
                continue;
            }
            taken.insert(name);
        }
        if member.kind() == "method_declaration" {
            out.push_str(&format!("/*lararust-trait:{fqcn}|{}*/\n", source.file));
        }
        out.push_str(text);
        out.push('\n');
    }
    out.push_str(&aliased);
    out
}

fn inline_traits(source: &str, traits: &Traits, merged_uses: &mut BTreeMap<String, String>) -> Option<String> {
    let tree = parse(source);
    let file = scan(source);
    let mut classes = Vec::new();
    walk_declarations(&file, tree.root_node(), &mut classes, "class_declaration");
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for class in classes {
        let Some(body) = class.child_by_field_name("body") else { continue };
        let mut taken: BTreeSet<String> = body
            .named_children(&mut body.walk())
            .filter(|m| m.kind() != "use_declaration")
            .filter_map(|m| member_name(&file, m))
            .collect();
        for member in body.named_children(&mut body.walk()).filter(|m| m.kind() == "use_declaration") {
            let rules = trait_rules(&file, member);
            let mut replacement = String::new();
            let mut all_known = true;
            for name in member.named_children(&mut member.walk()).filter(|n| matches!(n.kind(), "name" | "qualified_name")) {
                let fqcn = file.resolve(file.text(name));
                match traits.get(&fqcn.to_ascii_lowercase()) {
                    Some(trait_source) => {
                        replacement.push_str(&format!("/*@trait {fqcn}*/\n"));
                        replacement.push_str(&filtered_trait_body(trait_source, &fqcn, &mut taken, &rules));
                        replacement.push_str("\n/*@endtrait*/\n");
                        for (alias, full) in &trait_source.uses {
                            merged_uses.entry(alias.clone()).or_insert_with(|| full.clone());
                        }
                    }
                    None => all_known = false,
                }
            }
            if all_known && !replacement.is_empty() {
                edits.push((member.start_byte(), member.end_byte(), replacement));
            }
        }
    }
    if edits.is_empty() {
        return None;
    }
    let mut out = source.to_owned();
    edits.sort_by(|a, b| b.0.cmp(&a.0));
    for (start, end, text) in edits {
        out.replace_range(start..end, &text);
    }
    Some(out)
}

#[derive(Debug, Default)]
pub struct FileOut {
    pub classes: Vec<ClassOut>,
    pub main: Option<String>,
    pub functions: Vec<(String, String)>,
    pub ref_functions: Vec<(String, String, String)>,
    pub unsupported: Vec<String>,
}

pub fn translate(source: &str, options: &Options) -> FileOut {
    let mut merged_uses = BTreeMap::new();
    let mut expanded = source.to_owned();
    for _ in 0..8 {
        match inline_traits(&expanded, &options.traits, &mut merged_uses) {
            Some(next) => expanded = next,
            None => break,
        }
    }
    let source = expanded.as_str();
    let tree = parse(source);
    let file = File {
        src: source.as_bytes(),
        host: options.host.clone(),
        namespace: RefCell::new(String::new()),
        uses: RefCell::new(BTreeMap::new()),
        function_uses: RefCell::new(BTreeMap::new()),
        unsupported: RefCell::new(Vec::new()),
        anonymous: RefCell::new(Vec::new()),
        functions: RefCell::new(Vec::new()),
        ref_functions: RefCell::new(Vec::new()),
        nested_functions: RefCell::new(Vec::new()),
        pending_uses: RefCell::new(BTreeMap::new()),
        file_id: options.file_id.clone(),
        runtime_requires: options.runtime_requires,
        ref_methods: options.ref_methods.clone(),
    };
    let mut classes = Vec::new();
    let mut statements = Vec::new();
    let _ = merged_uses;
    file.visit_top(tree.root_node(), &mut classes, &mut statements);
    let mut main = (!statements.is_empty()).then(|| file.main(&statements));
    let mut functions: Vec<(String, String, String)> = file.functions.take();
    if !functions.is_empty() {
        let body = main.take().unwrap_or_else(|| file.main(&[]));
        functions.extend(file.functions.take());
        let code: String = functions.iter().map(|(_, _, c)| c.as_str()).collect();
        main = Some(format!("{body}{code}"));
    }
    classes.extend(file.anonymous.take());
    FileOut {
        classes,
        main,
        ref_functions: {
            let nested = file.nested_functions.borrow().clone();
            file.ref_functions.take().into_iter().filter(|(_, i, _)| !nested.iter().any(|n| format!("{n}_refs") == *i)).collect()
        },
        functions: {
            let nested = file.nested_functions.take();
            functions.into_iter().filter(|(_, i, _)| !nested.contains(i)).map(|(n, i, _)| (n, i)).collect()
        },
        unsupported: file.unsupported.take(),
    }
}

pub(crate) struct File<'s> {
    pub src: &'s [u8],
    pub host: String,
    pub namespace: RefCell<String>,
    pub uses: RefCell<BTreeMap<String, String>>,
    pub function_uses: RefCell<BTreeMap<String, String>>,
    pub unsupported: RefCell<Vec<String>>,
    pub anonymous: RefCell<Vec<ClassOut>>,
    pub functions: RefCell<Vec<(String, String, String)>>,
    pub ref_functions: RefCell<Vec<(String, String, String)>>,
    pub nested_functions: RefCell<Vec<String>>,
    pub pending_uses: RefCell<BTreeMap<String, String>>,
    pub file_id: String,
    pub runtime_requires: bool,
    pub ref_methods: std::sync::Arc<BTreeSet<String>>,
}

impl<'s> File<'s> {
    pub fn anonymous_class(&self, node: Node) -> String {
        let name = format!("Anon_{}_{}", rust_ident(&self.file_id), self.anonymous.borrow().len());
        let class = class::translate_named(self, node, name.clone());
        self.anonymous.borrow_mut().push(class);
        name
    }

    pub fn function(&self, node: Node, top_level: bool) -> (String, String) {
        let name = node.child_by_field_name("name").map(|n| self.text(n).to_owned()).unwrap_or_default();
        let namespace = self.namespace.borrow().clone();
        let qualified = if namespace.is_empty() { name.clone() } else { format!("{namespace}\\{name}") };
        let base = format!("fn_{}", rust_ident(&qualified.to_ascii_lowercase()));
        let taken = self.functions.borrow().iter().filter(|(_, i, _)| i == &base || i.starts_with(&format!("{base}_v"))).count();
        let ident = if taken == 0 { base } else { format!("{base}_v{taken}") };
        if !top_level {
            self.nested_functions.borrow_mut().push(ident.clone());
        }
        let params = node.child_by_field_name("parameters");
        let body = node.child_by_field_name("body");
        let mut scope = scope::Scope::new(self, String::new(), None, Default::default());
        scope.locals = class::param_names(self, params);
        if let Some(body) = body {
            scope::locals(self, body, &mut scope.locals);
            scope::by_ref_captures(self, body, &mut scope.refs);
            scope.dynamic = scope::needs_dynamic(self, body);
        }
        let param_nodes: Vec<Node> = params.map(|p| p.named_children(&mut p.walk()).collect()).unwrap_or_default();
        let by_ref: Vec<(usize, String)> = param_nodes
            .iter()
            .enumerate()
            .filter(|(_, p)| p.child_by_field_name("reference_modifier").is_some())
            .filter_map(|(i, p)| p.child_by_field_name("name").map(|n| (i, self.text(n).trim_start_matches('$').to_owned())))
            .collect();
        let mut code = if by_ref.is_empty() {
            format!(
                "pub fn {ident}(args: Vec<php_rt::Value>) -> php_rt::BoxFuture<'static, php_rt::Result<php_rt::Value>> {{\n    Box::pin(async move {{\n        let ctx = php_rt::Ctx::for_static(\"\", \"\");\n        let _ = &ctx;\n"
            )
        } else {
            format!(
                "pub fn {ident}(args: Vec<php_rt::Value>) -> php_rt::BoxFuture<'static, php_rt::Result<php_rt::Value>> {{\n    Box::pin(async move {{ Ok({ident}_refs(args).await?.0) }})\n}}\n\npub fn {ident}_refs(args: Vec<php_rt::Value>) -> php_rt::BoxFuture<'static, php_rt::Result<(php_rt::Value, Vec<php_rt::Value>)>> {{\n    Box::pin(async move {{\n        let mut args = args;\n        let ctx = php_rt::Ctx::for_static(\"\", \"\");\n        let _ = &ctx;\n"
            )
        };
        if scope.dynamic {
            code.push_str("        let __vars = php_rt::VarTable::new();\n");
        }
        code.push_str(&format!(
            "        let __frame = php_rt::frames::enter(\"\", {qualified:?}, {:?}, {}, &php_rt::Value::Null);\n",
            self.file_id,
            node.start_position().row + 1
        ));
        code.push_str(&class::prologue_with(&scope, params, body, "        ", &Default::default()));
        if by_ref.is_empty() {
            if let Some(body) = body {
                code.push_str(&stmt::block_inner(&scope, body, "        "));
            }
            code.push_str("        #[allow(unreachable_code)]\n        Ok(php_rt::Value::Null)\n    })\n}\n");
        } else {
            let mut rooted = std::collections::BTreeSet::new();
            for (_, param) in &by_ref {
                if scope.is_ref(param) && !scope.dynamic {
                    code.push_str(&format!("        let __root_{0} = __ref_{0}.clone();\n", rust_ident(param)));
                    rooted.insert(param.clone());
                }
            }
            code.push_str("        let __outcome: php_rt::Result<php_rt::Value> = async {\n");
            if let Some(body) = body {
                code.push_str(&stmt::block_inner(&scope, body, "        "));
            }
            code.push_str("        #[allow(unreachable_code)]\n        Ok(php_rt::Value::Null)\n        }.await;\n");
            for (position, param) in &by_ref {
                let value = if rooted.contains(param) { format!("__root_{}.get()", rust_ident(param)) } else { scope.read(param) };
                code.push_str(&format!("        if args.len() > {position} {{ args[{position}] = {value}; }}\n"));
            }
            code.push_str("        Ok((__outcome?, args))\n    })\n}\n");
            let mask: Vec<String> = by_ref.iter().map(|(i, _)| i.to_string()).collect();
            self.ref_functions.borrow_mut().push((qualified.clone(), format!("{ident}_refs"), mask.join(", ")));
        }
        let meta_scope = scope::Scope::new(self, String::new(), None, Default::default());
        let (meta, default_arms) = class::param_meta(&meta_scope, params);
        code.push_str(&format!(
            "\npub fn {ident}_meta() {{\n    php_rt::reflection::register_function_meta({qualified:?}, &[{}], |index| Box::pin(async move {{\n        let ctx = php_rt::Ctx::for_static(\"\", \"\");\n        let _ = &ctx;\n        Ok(match index {{\n{default_arms}            _ => php_rt::Value::Null,\n        }})\n    }}));\n}}\n",
            meta.join(", ")
        ));
        self.functions.borrow_mut().push((qualified.clone(), ident.clone(), code));
        (qualified, ident)
    }

    fn main(&self, statements: &[Node]) -> String {
        let scope = scope::Scope::new(self, String::new(), None, Default::default());
        let mut locals = std::collections::BTreeSet::new();
        for statement in statements {
            scope::locals(self, *statement, &mut locals);
        }
        let mut scope = scope;
        scope.locals = locals.clone();
        scope.dynamic = true;
        for statement in statements {
            scope::by_ref_captures(self, *statement, &mut scope.refs);
        }
        let mut body = String::from("        let __vars = php_rt::VarTable::current_or_new();\n");
        for name in &locals {
            body.push_str(&format!("        {}\n", scope.declare(name, "php_rt::Value::Null")));
        }
        for statement in statements {
            body.push_str(&stmt::statement(&scope, *statement, "        "));
        }
        format!(
            "pub fn file_{}(args: Vec<php_rt::Value>) -> php_rt::BoxFuture<'static, php_rt::Result<php_rt::Value>> {{\n    Box::pin(async move {{\n        let _ = &args;\n        let ctx = php_rt::VarTable::including_ctx();\n        let _ = &ctx;\n{body}        #[allow(unreachable_code)]\n        Ok(php_rt::Value::Null)\n    }})\n}}\n",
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
                "class_declaration" | "enum_declaration" | "interface_declaration" => {
                    let extra = self.pending_uses.borrow().clone();
                    for (alias, full) in extra {
                        self.uses.borrow_mut().entry(alias).or_insert(full);
                    }
                    classes.push(class::translate(self, child))
                }
                "trait_declaration" => {
                    if let Some(name) = child.child_by_field_name("name") {
                        let name = self.text(name).to_owned();
                        let namespace = self.namespace.borrow().clone();
                        let fqcn = if namespace.is_empty() { name.clone() } else { format!("{namespace}\\{name}") };
                        let used: Vec<String> = child
                            .child_by_field_name("body")
                            .map(|body| {
                                body.named_children(&mut body.walk())
                                    .filter(|m| m.kind() == "use_declaration")
                                    .flat_map(|m| {
                                        m.named_children(&mut m.walk())
                                            .filter(|n| matches!(n.kind(), "name" | "qualified_name"))
                                            .map(|n| format!("{:?}", self.resolve(self.text(n))))
                                            .collect::<Vec<_>>()
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        let ident = class::class_ident(&name);
                        let rust = format!(
                            "pub struct {ident};\n\npub static DEF_{ident}: php_rt::ClassDef = php_rt::ClassDef {{\n    is_trait: true,\n    is_abstract: true,\n    traits: &[{}],\n    ..php_rt::ClassDef::new({fqcn:?})\n}};\n\nimpl {ident} {{\n    pub fn register() {{\n        php_rt::class::register_class(&DEF_{ident});\n    }}\n}}\n\n",
                            used.join(", ")
                        );
                        classes.push(class::ClassOut { name: name.clone(), fqcn, parent: None, meta: Default::default(), methods: Vec::new(), rust, rust_name: ident });
                    }
                }
                "php_tag" | "comment" | "declare_statement" => {}
                "function_definition" => {
                    self.function(child, true);
                }
                _ => statements.push(child),
            }
        }
    }

    fn collect_uses(&self, node: Node) {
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
                if is_function {
                    self.function_uses.borrow_mut().insert(alias.to_ascii_lowercase(), full);
                } else {
                    self.uses.borrow_mut().insert(alias.to_ascii_lowercase(), full);
                }
            }
            return;
        }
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
            if is_function {
                self.function_uses.borrow_mut().insert(alias.to_ascii_lowercase(), full);
            } else {
                self.uses.borrow_mut().insert(alias.to_ascii_lowercase(), full);
            }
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
    if RESERVED.contains(&out.as_str()) {
        out.push('_');
    }
    out
}

const RESERVED: &[&str] = &[
    "Option", "Some", "None", "Result", "Ok", "Err", "Box", "Vec", "String", "Send", "Sync", "Sized", "Copy", "Clone",
    "Default", "Drop", "Fn", "FnMut", "FnOnce", "Iterator", "IntoIterator", "Extend", "ToString", "ToOwned", "Into",
    "From", "AsRef", "AsMut", "Eq", "PartialEq", "Ord", "PartialOrd", "Unpin", "Self", "self", "super", "crate",
];

pub(crate) fn var(name: &str) -> String {
    format!("v_{}", rust_ident(name.trim_start_matches('$')))
}

pub(crate) fn method_fn(name: &str) -> String {
    format!("m_{}", rust_ident(&name.to_ascii_lowercase()))
}

