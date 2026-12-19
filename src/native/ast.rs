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
    pub visibility: String,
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
    pub props: Vec<(String, Option<String>)>,
    pub methods: Vec<Method>,
    pub consts: Vec<Const>,
}

#[derive(Debug, Clone)]
pub struct Enum {
    pub name: String,
    pub cases: Vec<(String, Expr)>,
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
    Some(Enum { name, cases })
}

pub fn parse_class(source: &str) -> Option<Class> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_php::LANGUAGE_PHP.into())
        .ok()?;
    let tree = parser.parse(source, None)?;
    let reader = Reader { src: source.as_bytes() };
    let class = find_kind(tree.root_node(), "class_declaration")?;
    let mut out = Class::default();
    let body = class.child_by_field_name("body")?;
    for member in named(body) {
        match member.kind() {
            "method_declaration" => {
                if let Some(method) = reader.method(member) {
                    out.methods.push(method);
                }
            }
            "property_declaration" => {
                let ty = member.child_by_field_name("type").map(|t| reader.text(t));
                for element in named(member).filter(|c| c.kind() == "property_element") {
                    if let Some(name) = element.child_by_field_name("name") {
                        out.props.push((reader.var_name(name), ty.clone()));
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
        let visibility = named(node)
            .find(|c| c.kind() == "visibility_modifier")
            .map(|v| self.text(v))
            .unwrap_or_else(|| "public".into());
        Some(Method {
            name: self.text(node.child_by_field_name("name")?),
            is_static: named(node).any(|c| c.kind() == "static_modifier"),
            visibility,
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
                match field("name").filter(|n| n.kind() == "name") {
                    Some(name) => Expr::Method(sub("object"), self.text(name), self.args(field("arguments"))),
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
                _ => Expr::Unsupported("dynamic function call".into()),
            },
            "name" | "qualified_name" => Expr::Name(self.text(node)),
            "string" | "encapsed_string" => self.string(node),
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
