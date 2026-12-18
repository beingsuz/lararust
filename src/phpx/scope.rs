use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use tree_sitter::Node;

use super::File;

#[derive(Clone)]
pub struct Breakable {
    pub label: String,
    pub continue_to: String,
    pub before_break: String,
}

#[derive(Clone)]
pub struct Scope<'f, 's> {
    pub file: &'f File<'s>,
    pub class: String,
    pub parent: Option<String>,
    pub methods: BTreeSet<String>,
    pub privates: BTreeSet<String>,
    pub params: Rc<BTreeMap<String, Vec<(String, Option<String>)>>>,
    pub ref_params: Rc<BTreeMap<String, Vec<usize>>>,
    pub this: &'static str,
    pub try_depth: usize,
    pub breakables: Vec<Breakable>,
    pub try_boundaries: Vec<usize>,
    pub in_closure: bool,
    pub locals: BTreeSet<String>,
    pub refs: BTreeSet<String>,
    pub quiet: bool,
    pub tmp: Rc<Cell<usize>>,
}

impl<'f, 's> Scope<'f, 's> {
    pub fn new(file: &'f File<'s>, class: String, parent: Option<String>, methods: BTreeSet<String>) -> Self {
        Self {
            file,
            class,
            parent,
            methods,
            privates: BTreeSet::new(),
            params: Rc::new(BTreeMap::new()),
            ref_params: Rc::new(BTreeMap::new()),
            this: "self",
            try_depth: 0,
            breakables: Vec::new(),
            try_boundaries: Vec::new(),
            in_closure: false,
            locals: BTreeSet::new(),
            refs: BTreeSet::new(),
            quiet: false,
            tmp: Rc::new(Cell::new(0)),
        }
    }

    fn is_ref(&self, name: &str) -> bool {
        let bare = name.trim_start_matches('$');
        self.refs.contains(bare) || php_rt::sapi::SUPERGLOBALS.contains(&bare)
    }

    fn cell(name: &str) -> String {
        let bare = name.trim_start_matches('$');
        if php_rt::sapi::SUPERGLOBALS.contains(&bare) {
            return format!("php_rt::sapi::global({bare:?})");
        }
        format!("__ref_{}", super::rust_ident(bare))
    }

    pub fn read(&self, name: &str) -> String {
        if self.is_ref(name) {
            format!("{}.get()", Self::cell(name))
        } else {
            format!("{}.clone()", super::var(name))
        }
    }

    pub fn write(&self, name: &str, value: &str) -> String {
        if self.is_ref(name) {
            format!("{{ let __written = {value}; {}.set(__written)?; }}", Self::cell(name))
        } else {
            format!("{} = {value};", super::var(name))
        }
    }

    pub fn place_var(&self, name: &str) -> String {
        if self.is_ref(name) {
            format!("(&mut *{}.lock()?)", Self::cell(name))
        } else {
            format!("(&mut {})", super::var(name))
        }
    }

    pub fn declare(&self, name: &str, value: &str) -> String {
        if php_rt::sapi::SUPERGLOBALS.contains(&name.trim_start_matches('$')) {
            return String::new();
        }
        if self.is_ref(name) {
            format!("let mut {} = php_rt::Location::new({value});", Self::cell(name))
        } else {
            format!("let mut {} = {value};", super::var(name))
        }
    }

    pub fn location(&self, name: &str) -> String {
        Self::cell(name)
    }

    pub fn quietly(&self) -> Self {
        let mut s = self.clone();
        s.quiet = true;
        s
    }

    pub fn tmp(&self, prefix: &str) -> String {
        let n = self.tmp.get();
        self.tmp.set(n + 1);
        format!("__{prefix}{n}")
    }

    pub fn this_value(&self) -> String {
        "ctx.this.clone()".into()
    }

    pub fn arc(&self) -> String {
        "ctx.clone()".into()
    }

    pub fn ret(&self, value: &str) -> String {
        if self.try_depth > 0 {
            format!("return Ok(php_rt::Flow::Return({value}))")
        } else {
            format!("return Ok({value})")
        }
    }

    pub fn in_try(&self) -> Self {
        let mut s = self.clone();
        s.try_depth += 1;
        s.try_boundaries.push(s.breakables.len());
        s
    }

    pub fn in_breakable(&self, label: &str, continue_to: &str) -> Self {
        let mut s = self.clone();
        s.breakables.push(Breakable { label: label.into(), continue_to: continue_to.into(), before_break: String::new() });
        s
    }

    pub fn in_breakable_with(&self, label: &str, continue_to: &str, before_break: &str) -> Self {
        let mut s = self.clone();
        s.breakables.push(Breakable {
            label: label.into(),
            continue_to: continue_to.into(),
            before_break: before_break.into(),
        });
        s
    }

    pub fn jump_index(&self, levels: usize) -> Option<(usize, bool)> {
        let index = self.breakables.len().checked_sub(levels)?;
        let boundary = self.try_boundaries.last().copied().unwrap_or(0);
        Some((index, index < boundary))
    }

    pub fn jump_arms(&self) -> String {
        let boundary = self.try_boundaries.last().copied().unwrap_or(0);
        let mut arms = String::new();
        for (index, target) in self.breakables.iter().enumerate() {
            for (id, is_continue) in [(index * 2, false), (index * 2 + 1, true)] {
                let action = if index < boundary {
                    format!("return Ok(php_rt::Flow::Jump({id}))")
                } else if is_continue {
                    format!("{{ {} }}", target.continue_to)
                } else {
                    format!("{{ {} break '{}; }}", target.before_break, target.label)
                };
                arms.push_str(&format!("Ok(php_rt::Flow::Jump({id})) => {action}, "));
            }
        }
        arms
    }

    pub fn nested_closure(&self) -> Self {
        let mut s = self.clone();
        s.this = "this";
        s.try_depth = 0;
        s.breakables.clear();
        s.try_boundaries.clear();
        s.in_closure = true;
        s
    }
}

pub fn locals(file: &File, body: Node, out: &mut BTreeSet<String>) {
    let mut cursor = body.walk();
    for child in body.named_children(&mut cursor) {
        match child.kind() {
            "arrow_function" => {}
            "anonymous_function" => {
                if let Some(uses) = child
                    .named_children(&mut child.walk())
                    .find(|c| c.kind() == "anonymous_function_use_clause")
                {
                    locals(file, uses, out);
                }
            }
            "variable_name" => {
                let name = file.text(child).trim_start_matches('$').to_owned();
                if name != "this" {
                    out.insert(name);
                }
            }
            _ => locals(file, child, out),
        }
    }
}

pub fn free_variables(file: &File, node: Node, out: &mut BTreeSet<String>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "variable_name" {
            let name = file.text(child).trim_start_matches('$').to_owned();
            if name != "this" {
                out.insert(name);
            }
        } else {
            free_variables(file, child, out);
        }
    }
}

pub fn by_ref_captures(file: &File, node: Node, out: &mut BTreeSet<String>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "foreach_statement" {
            for part in child.named_children(&mut child.walk()) {
                let by_ref = if part.kind() == "pair" {
                    part.named_children(&mut part.walk()).find(|c| c.kind() == "by_ref")
                } else if part.kind() == "by_ref" {
                    Some(part)
                } else {
                    None
                };
                if let Some(by_ref) = by_ref {
                    out.insert(file.text(by_ref).trim_start_matches(['&', ' ']).trim_start_matches('$').to_owned());
                }
            }
        }
        if child.kind() == "reference_assignment_expression" {
            for side in ["left", "right"] {
                let mut target = child.child_by_field_name(side);
                while let Some(node) = target {
                    match node.kind() {
                        "variable_name" => {
                            let name = file.text(node).trim_start_matches('$').to_owned();
                            if name != "this" {
                                out.insert(name);
                            }
                            break;
                        }
                        "subscript_expression" => target = node.named_child(0),
                        _ => break,
                    }
                }
            }
        }
        if child.kind() == "global_declaration" {
            for variable in child.named_children(&mut child.walk()).filter(|c| c.kind() == "variable_name") {
                out.insert(file.text(variable).trim_start_matches('$').to_owned());
            }
        }
        if child.kind() == "static_variable_declaration"
            && let Some(name) = child.child_by_field_name("name")
        {
            out.insert(file.text(name).trim_start_matches('$').to_owned());
        }
        if child.kind() == "anonymous_function_use_clause" {
            let mut inner = child.walk();
            for part in child.named_children(&mut inner).filter(|p| p.kind() == "by_ref") {
                let name = file.text(part).trim_start_matches(['&', ' ']).trim_start_matches('$').to_owned();
                out.insert(name);
            }
        }
        by_ref_captures(file, child, out);
    }
}

pub fn contains_yield(node: Node) -> bool {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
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
