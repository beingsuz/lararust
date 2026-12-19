use tree_sitter::{Node, Parser};

#[derive(Debug, Clone)]
pub enum Expr {
    Var(String),
    Prop(Box<Expr>, String, bool),
    Call(String, Vec<Arg>),
    Method(Box<Expr>, String, Vec<Arg>),
    Static(String, String, Vec<Arg>),
    ClassConst(String, String),
    Name(String),
    Str(String),
    Interp(Vec<Part>),
    Int(i64),
    Float(f64),
    Bool(bool),
    Null,
    Array(Vec<(Option<Expr>, Expr)>),
    Binary(String, Box<Expr>, Box<Expr>),
    Unary(String, Box<Expr>),
    Ternary(Box<Expr>, Option<Box<Expr>>, Box<Expr>),
    Cast(String, Box<Expr>),
    Closure(Closure),
    New(String, Vec<Arg>),
    Assign(Box<Expr>, Box<Expr>),
    AssignOp(String, Box<Expr>, Box<Expr>),
    Index(Box<Expr>, Option<Box<Expr>>),
    Throw(Box<Expr>),
    Match(Box<Expr>, Vec<(Vec<Expr>, Expr)>, Option<Box<Expr>>),
    Unsupported(String),
}

#[derive(Debug, Clone)]
pub enum Part {
    Text(String),
    Expr(Expr),
}

#[derive(Debug, Clone)]
pub struct Arg {
    pub name: Option<String>,
    pub value: Expr,
}

pub const NULLSAFE: &str = "__nullsafe";

#[derive(Debug, Clone)]
pub struct Closure {
    pub params: Vec<Param>,
    pub body: Body,
}

#[derive(Debug, Clone)]
pub enum Body {
    Expr(Box<Expr>),
    Block(Vec<Stmt>),
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Return(Option<Expr>),
    Expr(Expr),
    If(Vec<(Expr, Vec<Stmt>)>, Option<Vec<Stmt>>),
    Try(Vec<Stmt>, Vec<(Vec<String>, Option<String>, Vec<Stmt>)>),
    Foreach(Expr, Option<String>, String, Vec<Stmt>),
    While(Expr, Vec<Stmt>),
    Unsupported(String),
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub ty: Option<String>,
    pub default: Option<Expr>,
}

#[derive(Debug, Clone)]
pub struct Method {
    pub name: String,
    pub is_static: bool,
    pub params: Vec<Param>,
    pub returns: Option<String>,
    pub body: Vec<Stmt>,
    pub lines: usize,
}

#[derive(Debug, Clone)]
pub struct Const {
    pub name: String,
    pub visibility: String,
    pub value: Expr,
}

#[derive(Debug, Clone, Default)]
pub struct Class {
    pub is_enum: bool,
    pub name: String,
    pub namespace: String,
    pub extends: Option<String>,
    pub uses: Vec<(String, String)>,
    pub props: Vec<(String, Option<String>, Option<Expr>)>,
    pub methods: Vec<Method>,
    pub consts: Vec<Const>,
    pub traits: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Enum {
    pub name: String,
    pub cases: Vec<(String, Expr)>,
    pub methods: Vec<String>,
}

pub fn parse_enum(source: &str) -> Option<Enum> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_php::LANGUAGE_PHP.into())
        .ok()?;
    let tree = parser.parse(source, None)?;
    let reader = Reader { src: source.as_bytes() };
    let node = find_kind(tree.root_node(), "enum_declaration")?;
    let name = reader.text(node.child_by_field_name("name")?);
    let body = node.child_by_field_name("body")?;
    let cases = named(body)
        .filter(|c| c.kind() == "enum_case")
        .filter_map(|c| {
            let name = reader.text(c.child_by_field_name("name")?);
            let value = reader.expr(c.child_by_field_name("value")?);
            Some((name, value))
        })
        .collect();
    let methods = named(body)
        .filter(|c| c.kind() == "method_declaration")
        .filter_map(|m| m.child_by_field_name("name").map(|n| reader.text(n)))
        .collect();
    Some(Enum { name, cases, methods })
}

pub fn parse_return(source: &str) -> Option<Expr> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_php::LANGUAGE_PHP.into())
        .ok()?;
    let tree = parser.parse(source, None)?;
    let reader = Reader { src: source.as_bytes() };
    let ret = named(tree.root_node()).find(|n| n.kind() == "return_statement")?;
    named(ret).next().map(|e| reader.expr(e))
}

pub const DYNAMIC_METHOD: &str = "__dynamic_method";

thread_local! {
    static INVOCATIONS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn parse_class_with_invocations(source: &str) -> Option<Class> {
    INVOCATIONS.with(|flag| flag.set(true));
    let class = parse_class(source);
    INVOCATIONS.with(|flag| flag.set(false));
    class
}

pub fn parse_class(source: &str) -> Option<Class> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_php::LANGUAGE_PHP.into())
        .ok()?;
    let tree = parser.parse(source, None)?;
    let reader = Reader { src: source.as_bytes() };
    let class = find_kind(tree.root_node(), "class_declaration")
        .or_else(|| find_kind(tree.root_node(), "enum_declaration"))
        .or_else(|| find_kind(tree.root_node(), "trait_declaration"))?;
    let mut out = Class { is_enum: class.kind() == "enum_declaration", ..Default::default() };
    out.name = class.child_by_field_name("name").map(|n| reader.text(n)).unwrap_or_default();
    out.extends = named(class)
        .find(|c| c.kind() == "base_clause")
        .and_then(|b| named(b).next())
        .map(|n| reader.text(n).trim_start_matches('\\').to_owned());
    for top in named(tree.root_node()) {
        match top.kind() {
            "namespace_definition" => {
                if let Some(name) = top.child_by_field_name("name") {
                    out.namespace = reader.text(name);
                }
            }
            "namespace_use_declaration" => {
                for clause in named(top).filter(|c| c.kind() == "namespace_use_clause") {
                    let Some(path) = named(clause).find(|c| matches!(c.kind(), "qualified_name" | "name")) else { continue };
                    let fqcn = reader.text(path).trim_start_matches('\\').to_owned();
                    let alias = clause
                        .child_by_field_name("alias")
                        .map(|a| reader.text(a))
                        .unwrap_or_else(|| fqcn.rsplit('\\').next().unwrap_or(&fqcn).to_owned());
                    out.uses.push((alias, fqcn));
                }
            }
            _ => {}
        }
    }
    let body = class.child_by_field_name("body")?;
    for member in named(body) {
        match member.kind() {
            "method_declaration" => {
                if let Some(method) = reader.method(member) {
                    out.methods.push(method);
                }
            }
            "use_declaration" => {
                for name in named(member).filter(|c| matches!(c.kind(), "name" | "qualified_name")) {
                    out.traits.push(reader.text(name).trim_start_matches('\\').to_owned());
                }
            }
            "property_declaration" => {
                let ty = member.child_by_field_name("type").map(|t| reader.text(t));
                for element in named(member).filter(|c| c.kind() == "property_element") {
                    if let Some(name) = element.child_by_field_name("name") {
                        let default = element.child_by_field_name("default_value").map(|d| reader.expr(d));
                        out.props.push((reader.var_name(name), ty.clone(), default));
                    }
                }
            }
            "const_declaration" => {
                let visibility = named(member)
                    .find(|c| c.kind() == "visibility_modifier")
                    .map(|v| reader.text(v))
                    .unwrap_or_else(|| "public".into());
                for element in named(member).filter(|c| c.kind() == "const_element") {
                    let mut parts = named(element);
                    if let (Some(name), Some(value)) = (parts.next(), parts.next()) {
                        out.consts.push(Const {
                            name: reader.text(name),
                            visibility: visibility.clone(),
                            value: reader.expr(value),
                        });
                    }
                }
            }
            _ => {}
        }
    }
    Some(out)
}

fn heredoc(raw: &str, nowdoc: bool) -> Expr {
    let lines: Vec<&str> = raw.lines().collect();
    let [_, body @ .., closing] = lines.as_slice() else { return Expr::Unsupported("heredoc".into()) };
    let indent = &closing[..closing.len() - closing.trim_start().len()];
    let text = body
        .iter()
        .map(|line| line.strip_prefix(indent).unwrap_or_else(|| line.trim_start()))
        .collect::<Vec<_>>()
        .join("\n");
    if !nowdoc && (text.contains('$') || text.contains('\\')) {
        return Expr::Unsupported("heredoc with interpolation".into());
    }
    Expr::Str(text)
}

fn find_kind<'a>(node: Node<'a>, kind: &str) -> Option<Node<'a>> {
    if node.kind() == kind {
        return Some(node);
    }
    named(node).find_map(|c| find_kind(c, kind))
}

fn named<'a>(node: Node<'a>) -> impl Iterator<Item = Node<'a>> {
    let mut cursor = node.walk();
    let children: Vec<Node<'a>> = node.named_children(&mut cursor).collect();
    children.into_iter().filter(|c| c.kind() != "comment")
}

struct Reader<'s> {
    src: &'s [u8],
}

impl Reader<'_> {
    fn text(&self, node: Node) -> String {
        node.utf8_text(self.src).unwrap_or_default().to_owned()
    }

    fn method(&self, node: Node) -> Option<Method> {
        let body = node.child_by_field_name("body")?;
        Some(Method {
            name: self.text(node.child_by_field_name("name")?),
            is_static: named(node).any(|c| c.kind() == "static_modifier"),
            params: node
                .child_by_field_name("parameters")
                .map(|p| self.params(p))
                .unwrap_or_default(),
            returns: node.child_by_field_name("return_type").map(|t| self.text(t)),
            body: self.block(body),
            lines: node.end_position().row - node.start_position().row + 1,
        })
    }

    fn params(&self, node: Node) -> Vec<Param> {
        named(node)
            .filter(|p| p.kind() == "simple_parameter")
            .map(|p| Param {
                name: p
                    .child_by_field_name("name")
                    .map(|n| self.var_name(n))
                    .unwrap_or_default(),
                ty: p.child_by_field_name("type").map(|t| self.text(t)),
                default: p.child_by_field_name("default_value").map(|d| self.expr(d)),
            })
            .collect()
    }

    fn var_name(&self, node: Node) -> String {
        self.text(node).trim_start_matches('$').to_owned()
    }

    fn block(&self, node: Node) -> Vec<Stmt> {
        if node.kind() == "compound_statement" {
            named(node).map(|s| self.stmt(s)).collect()
        } else {
            vec![self.stmt(node)]
        }
    }

    fn stmt(&self, node: Node) -> Stmt {
        match node.kind() {
            "return_statement" => Stmt::Return(named(node).next().map(|e| self.expr(e))),
            "expression_statement" => match named(node).next() {
                Some(e) => Stmt::Expr(self.expr(e)),
                None => Stmt::Unsupported("empty statement".into()),
            },
            "unset_statement" => Stmt::Expr(Expr::Call("unset".into(), named(node).map(|e| Arg { name: None, value: self.expr(e) }).collect())),
            "if_statement" => {
                let mut arms = Vec::new();
                let mut otherwise = None;
                let condition = node.child_by_field_name("condition");
                let body = node.child_by_field_name("body");
                match (condition, body) {
                    (Some(c), Some(b)) => arms.push((self.expr(c), self.block(b))),
                    _ => return Stmt::Unsupported("if without body".into()),
                }
                let mut cursor = node.walk();
                for (i, child) in node.children(&mut cursor).enumerate() {
                    if node.field_name_for_child(i as u32) != Some("alternative") {
                        continue;
                    }
                    let body = child.child_by_field_name("body");
                    match (child.kind(), child.child_by_field_name("condition"), body) {
                        ("else_if_clause", Some(c), Some(b)) => {
                            arms.push((self.expr(c), self.block(b)))
                        }
                        ("else_clause", _, Some(b)) => otherwise = Some(self.block(b)),
                        (kind, _, _) => return Stmt::Unsupported(kind.into()),
                    }
                }
                Stmt::If(arms, otherwise)
            }
            "compound_statement" => Stmt::Unsupported("nested block".into()),
            "switch_statement" => {
                let (Some(subject), Some(body)) = (node.child_by_field_name("condition"), node.child_by_field_name("body")) else {
                    return Stmt::Unsupported("switch".into());
                };
                let subject = self.expr(subject);
                let mut arms: Vec<(Expr, Vec<Stmt>)> = Vec::new();
                let mut pending: Option<Expr> = None;
                let mut otherwise = None;
                for case in named(body) {
                    let value = case.child_by_field_name("value");
                    let mut stmts: Vec<Stmt> = named(case)
                        .filter(|c| Some(c.id()) != value.map(|v| v.id()))
                        .map(|c| if c.kind() == "break_statement" { Stmt::Unsupported("break".into()) } else { self.stmt(c) })
                        .collect();
                    let ends_with_break = matches!(stmts.last(), Some(Stmt::Unsupported(k)) if k == "break");
                    if ends_with_break {
                        stmts.pop();
                    }
                    if stmts.iter().any(|s| matches!(s, Stmt::Unsupported(k) if k == "break")) {
                        return Stmt::Unsupported("break inside a switch case".into());
                    }
                    let terminated = ends_with_break || matches!(stmts.last(), Some(Stmt::Return(_)));
                    match (case.kind(), value) {
                        ("case_statement", Some(v)) => {
                            let test = Expr::Binary("==".into(), Box::new(subject.clone()), Box::new(self.expr(v)));
                            let cond = match pending.take() {
                                Some(prev) => Expr::Binary("||".into(), Box::new(prev), Box::new(test)),
                                None => test,
                            };
                            if stmts.is_empty() && !terminated {
                                pending = Some(cond);
                                continue;
                            }
                            if !terminated {
                                return Stmt::Unsupported("switch case falling through".into());
                            }
                            arms.push((cond, stmts));
                        }
                        ("default_statement", _) => {
                            if pending.is_some() {
                                return Stmt::Unsupported("switch case falling into default".into());
                            }
                            otherwise = Some(stmts);
                        }
                        _ => return Stmt::Unsupported("switch".into()),
                    }
                }
                if arms.is_empty() {
                    return Stmt::Unsupported("empty switch".into());
                }
                Stmt::If(arms, otherwise)
            }
            "try_statement" => {
                let Some(body) = node.child_by_field_name("body") else { return Stmt::Unsupported("try".into()) };
                let mut catches = Vec::new();
                for clause in named(node) {
                    match clause.kind() {
                        "catch_clause" => {
                            let types = clause
                                .child_by_field_name("type")
                                .map(|t| {
                                    named(t)
                                        .map(|n| self.text(n).trim_start_matches('\\').to_owned())
                                        .chain(std::iter::once(self.text(t).trim_start_matches('\\').to_owned()).filter(|_| t.named_child_count() == 0))
                                        .collect()
                                })
                                .unwrap_or_default();
                            let var = clause.child_by_field_name("name").map(|n| self.var_name(n));
                            let body = clause.child_by_field_name("body").map(|b| self.block(b)).unwrap_or_default();
                            catches.push((types, var, body));
                        }
                        "finally_clause" => return Stmt::Unsupported("finally".into()),
                        _ => {}
                    }
                }
                Stmt::Try(self.block(body), catches)
            }
            "while_statement" => match (node.child_by_field_name("condition"), node.child_by_field_name("body")) {
                (Some(c), Some(b)) => Stmt::While(self.expr(c), self.block(b)),
                _ => Stmt::Unsupported("while statement".into()),
            },
            "foreach_statement" => {
                let items: Vec<Node> = named(node).collect();
                let Some(body) = node.child_by_field_name("body") else { return Stmt::Unsupported("foreach".into()) };
                match items.as_slice() {
                    [subject, value, ..] if value.kind() == "variable_name" => {
                        Stmt::Foreach(self.expr(*subject), None, self.var_name(*value), self.block(body))
                    }
                    [subject, pair, ..] if pair.kind() == "pair" => {
                        let parts: Vec<Node> = named(*pair).collect();
                        match parts.as_slice() {
                            [k, v] if k.kind() == "variable_name" && v.kind() == "variable_name" => Stmt::Foreach(
                                self.expr(*subject),
                                Some(self.var_name(*k)),
                                self.var_name(*v),
                                self.block(body),
                            ),
                            _ => Stmt::Unsupported("foreach by reference".into()),
                        }
                    }
                    _ => Stmt::Unsupported("foreach".into()),
                }
            }
            other => Stmt::Unsupported(other.replace('_', " ")),
        }
    }

    fn args(&self, node: Option<Node>) -> Vec<Arg> {
        let Some(node) = node else { return Vec::new() };
        named(node)
            .filter(|a| a.kind() == "argument")
            .map(|a| {
                let name = a.child_by_field_name("name").map(|n| self.text(n));
                let value = named(a)
                    .filter(|c| Some(c.id()) != a.child_by_field_name("name").map(|n| n.id()))
                    .last()
                    .map(|v| self.expr(v))
                    .unwrap_or(Expr::Unsupported("argument".into()));
                Arg { name, value }
            })
            .collect()
    }

    fn string(&self, node: Node) -> Expr {
        let raw = self.text(node);
        let single = raw.starts_with('\'');
        let mut parts = Vec::new();
        let mut text = String::new();
        for child in named(node) {
            match child.kind() {
                "string_content" | "string_value" => {
                    let content = self.text(child);
                    if single {
                        text.push_str(&content.replace("\\'", "'").replace("\\\\", "\\"));
                    } else {
                        text.push_str(&content);
                    }
                }
                "escape_sequence" if single => match self.text(child).as_str() {
                    "\\'" => text.push('\''),
                    "\\\\" => text.push('\\'),
                    other => text.push_str(other),
                },
                "escape_sequence" => match self.text(child).as_str() {
                    "\\n" => text.push('\n'),
                    "\\t" => text.push('\t'),
                    "\\\\" => text.push('\\'),
                    "\\$" => text.push('$'),
                    "\\\"" => text.push('"'),
                    other => text.push_str(other),
                },
                _ => {
                    if !text.is_empty() {
                        parts.push(Part::Text(std::mem::take(&mut text)));
                    }
                    parts.push(Part::Expr(self.expr(child)));
                }
            }
        }
        if parts.is_empty() {
            return Expr::Str(text);
        }
        if !text.is_empty() {
            parts.push(Part::Text(text));
        }
        Expr::Interp(parts)
    }

    fn expr(&self, node: Node) -> Expr {
        let field = |name: &str| node.child_by_field_name(name);
        let sub = |name: &str| {
            field(name)
                .map(|n| Box::new(self.expr(n)))
                .unwrap_or_else(|| Box::new(Expr::Unsupported(format!("missing {name}"))))
        };
        match node.kind() {
            "parenthesized_expression" => named(node)
                .next()
                .map(|e| self.expr(e))
                .unwrap_or(Expr::Unsupported("()".into())),
            "variable_name" => Expr::Var(self.var_name(node)),
            "member_access_expression" | "nullsafe_member_access_expression" => Expr::Prop(
                sub("object"),
                field("name").map(|n| self.text(n)).unwrap_or_default(),
                node.kind().starts_with("nullsafe"),
            ),
            "member_call_expression" | "nullsafe_member_call_expression" => {
                let object = sub("object");
                let object = if node.kind().starts_with("nullsafe") && matches!(*object, Expr::Method(..)) {
                    Box::new(Expr::Call(NULLSAFE.into(), vec![Arg { name: None, value: *object }]))
                } else {
                    object
                };
                match field("name") {
                    Some(name) if name.kind() == "name" => Expr::Method(object, self.text(name), self.args(field("arguments"))),
                    Some(name) if name.kind() == "variable_name" => {
                        Expr::Method(sub("object"), format!("${}", self.var_name(name)), self.args(field("arguments")))
                    }
                    Some(name) => {
                        let inner = if name.kind().ends_with("expression") { name } else { named(name).next().unwrap_or(name) };
                        let mut args = vec![Arg { name: None, value: self.expr(field("object").unwrap_or(name)) }, Arg { name: None, value: self.expr(inner) }];
                        args.extend(self.args(field("arguments")));
                        Expr::Call(DYNAMIC_METHOD.into(), args)
                    }
                    None => Expr::Unsupported("dynamic method name".into()),
                }
            }
            "scoped_call_expression" => Expr::Static(
                field("scope").map(|n| self.text(n)).unwrap_or_default(),
                field("name").map(|n| self.text(n)).unwrap_or_default(),
                self.args(field("arguments")),
            ),
            "class_constant_access_expression" => {
                let mut parts = named(node);
                match (parts.next(), parts.next()) {
                    (Some(class), Some(name)) => {
                        Expr::ClassConst(self.text(class), self.text(name))
                    }
                    _ => Expr::Unsupported("class constant".into()),
                }
            }
            "function_call_expression" => match field("function") {
                Some(f) if matches!(f.kind(), "name" | "qualified_name") => Expr::Call(
                    self.text(f).trim_start_matches('\\').to_owned(),
                    self.args(field("arguments")),
                ),
                Some(f) if f.kind() == "variable_name" && INVOCATIONS.with(std::cell::Cell::get) => Expr::Call(self.text(f), self.args(field("arguments"))),
                _ => Expr::Unsupported("dynamic function call".into()),
            },
            "name" | "qualified_name" => Expr::Name(self.text(node)),
            "string" | "encapsed_string" => self.string(node),
            "nowdoc" | "heredoc" => heredoc(&self.text(node), node.kind() == "nowdoc"),
            "integer" => self
                .text(node)
                .replace('_', "")
                .parse()
                .map(Expr::Int)
                .unwrap_or(Expr::Unsupported("integer literal".into())),
            "float" => self
                .text(node)
                .parse()
                .map(Expr::Float)
                .unwrap_or(Expr::Unsupported("float literal".into())),
            "boolean" => Expr::Bool(self.text(node).eq_ignore_ascii_case("true")),
            "null" => Expr::Null,
            "array_creation_expression" => Expr::Array(
                named(node)
                    .filter(|e| e.kind() == "array_element_initializer")
                    .map(|e| {
                        let items: Vec<Node> = named(e).collect();
                        match items.as_slice() {
                            [k, v] => (Some(self.expr(*k)), self.expr(*v)),
                            [v] => (None, self.expr(*v)),
                            _ => (None, Expr::Unsupported("array element".into())),
                        }
                    })
                    .collect(),
            ),
            "binary_expression" => Expr::Binary(
                field("operator").map(|o| self.text(o)).unwrap_or_default(),
                sub("left"),
                sub("right"),
            ),
            "update_expression" => {
                let text = self.text(node);
                let op = if text.contains("--") { "-" } else { "+" };
                match named(node).next() {
                    Some(target) => Expr::AssignOp(op.into(), Box::new(self.expr(target)), Box::new(Expr::Int(1))),
                    None => Expr::Unsupported("update_expression".into()),
                }
            }
            "unary_op_expression" => {
                let op = field("operator").map(|o| self.text(o)).unwrap_or_default();
                Expr::Unary(op, sub("argument"))
            }
            "conditional_expression" => Expr::Ternary(
                sub("condition"),
                field("body").map(|b| Box::new(self.expr(b))),
                sub("alternative"),
            ),
            "cast_expression" => Expr::Cast(
                field("type").map(|t| self.text(t)).unwrap_or_default(),
                sub("value"),
            ),
            "assignment_expression" => Expr::Assign(sub("left"), sub("right")),
            "subscript_expression" => {
                let parts: Vec<Node> = named(node).collect();
                match parts.as_slice() {
                    [base] => Expr::Index(Box::new(self.expr(*base)), None),
                    [base, key] => Expr::Index(Box::new(self.expr(*base)), Some(Box::new(self.expr(*key)))),
                    _ => Expr::Unsupported("subscript expression".into()),
                }
            }
            "augmented_assignment_expression" => Expr::AssignOp(
                field("operator").map(|o| self.text(o).trim_end_matches('=').to_owned()).unwrap_or_default(),
                sub("left"),
                sub("right"),
            ),
            "throw_expression" => Expr::Throw(Box::new(
                named(node).next().map(|e| self.expr(e)).unwrap_or(Expr::Unsupported("throw".into())),
            )),
            "arrow_function" => Expr::Closure(Closure {
                params: field("parameters").map(|p| self.params(p)).unwrap_or_default(),
                body: Body::Expr(sub("body")),
            }),
            "anonymous_function" => {
                Expr::Closure(Closure {
                    params: field("parameters").map(|p| self.params(p)).unwrap_or_default(),
                    body: Body::Block(field("body").map(|b| self.block(b)).unwrap_or_default()),
                })
            }
            "match_expression" => {
                let mut arms = Vec::new();
                let mut default = None;
                for arm in field("body").map(|b| named(b).collect::<Vec<_>>()).unwrap_or_default() {
                    let value = arm
                        .child_by_field_name("return_expression")
                        .map(|v| self.expr(v))
                        .unwrap_or(Expr::Unsupported("match arm".into()));
                    match arm.kind() {
                        "match_default_expression" => default = Some(Box::new(value)),
                        _ => {
                            let conditions = arm
                                .child_by_field_name("conditional_expressions")
                                .map(|c| named(c).map(|e| self.expr(e)).collect())
                                .unwrap_or_default();
                            arms.push((conditions, value));
                        }
                    }
                }
                Expr::Match(sub("condition"), arms, default)
            }
            "object_creation_expression" => {
                let class = named(node)
                    .find(|c| matches!(c.kind(), "name" | "qualified_name"))
                    .map(|c| self.text(c))
                    .unwrap_or_default();
                let args = named(node).find(|c| c.kind() == "arguments");
                Expr::New(class, self.args(args))
            }
            other => Expr::Unsupported(other.replace('_', " ")),
        }
    }
}
