use std::collections::HashMap;

use super::tree::{Kind, Tree};

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Slash,
    DoubleSlash,
    LBracket,
    RBracket,
    LParen,
    RParen,
    At,
    Comma,
    Pipe,
    Dot,
    DotDot,
    Axis(String),
    Star,
    Op(String),
    Literal(String),
    Number(f64),
    Name(String),
    Function(String),
    NodeType(String),
    Variable(String),
}

#[derive(Clone, Debug)]
enum Test {
    Any,
    Name(Option<String>, String),
    AnyIn(String),
    Node,
    Text,
    Comment,
    Pi(Option<String>),
}

#[derive(Clone, Debug)]
struct Step {
    axis: String,
    test: Test,
    predicates: Vec<Expr>,
}

#[derive(Clone, Debug)]
enum Expr {
    Or(Box<Expr>, Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Compare(String, Box<Expr>, Box<Expr>),
    Arith(String, Box<Expr>, Box<Expr>),
    Neg(Box<Expr>),
    Union(Box<Expr>, Box<Expr>),
    Path { absolute: bool, steps: Vec<Step> },
    Filter { base: Box<Expr>, predicates: Vec<Expr>, steps: Vec<Step> },
    Literal(String),
    Number(f64),
    Call(String, Vec<Expr>),
    Variable,
}

#[derive(Clone, Debug)]
pub enum Value {
    Nodes(Vec<usize>),
    Bool(bool),
    Num(f64),
    Str(String),
}

pub struct ErrorKind(pub &'static str);

fn tokenize(src: &str) -> Result<Vec<Token>, ErrorKind> {
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut out: Vec<Token> = Vec::new();
    let invalid = ErrorKind("Invalid expression");
    while i < chars.len() {
        let c = chars[i];
        let operator_context = matches!(
            out.last(),
            Some(t) if !matches!(t, Token::At | Token::Axis(_) | Token::LParen | Token::LBracket | Token::Comma | Token::Op(_) | Token::Slash | Token::DoubleSlash | Token::Pipe)
        );
        match c {
            ' ' | '\t' | '\n' | '\r' => i += 1,
            '/' => {
                if chars.get(i + 1) == Some(&'/') {
                    out.push(Token::DoubleSlash);
                    i += 2;
                } else {
                    out.push(Token::Slash);
                    i += 1;
                }
            }
            '[' => {
                out.push(Token::LBracket);
                i += 1;
            }
            ']' => {
                out.push(Token::RBracket);
                i += 1;
            }
            '(' => {
                out.push(Token::LParen);
                i += 1;
            }
            ')' => {
                out.push(Token::RParen);
                i += 1;
            }
            '@' => {
                out.push(Token::At);
                i += 1;
            }
            ',' => {
                out.push(Token::Comma);
                i += 1;
            }
            '|' => {
                out.push(Token::Pipe);
                i += 1;
            }
            '.' if chars.get(i + 1) == Some(&'.') => {
                out.push(Token::DotDot);
                i += 2;
            }
            '.' if !chars.get(i + 1).is_some_and(char::is_ascii_digit) => {
                out.push(Token::Dot);
                i += 1;
            }
            '"' | '\'' => {
                let end = chars[i + 1..].iter().position(|x| *x == c).ok_or(ErrorKind("Unfinished literal"))?;
                out.push(Token::Literal(chars[i + 1..i + 1 + end].iter().collect()));
                i += end + 2;
            }
            '0'..='9' | '.' => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                    i += 1;
                }
                let text: String = chars[start..i].iter().collect();
                out.push(Token::Number(text.parse().map_err(|_| ErrorKind("Invalid number"))?));
            }
            '*' => {
                out.push(if operator_context { Token::Op("*".into()) } else { Token::Star });
                i += 1;
            }
            '=' | '+' | '-' => {
                out.push(Token::Op(c.to_string()));
                i += 1;
            }
            '!' | '<' | '>' => {
                if chars.get(i + 1) == Some(&'=') {
                    out.push(Token::Op(format!("{c}=")));
                    i += 2;
                } else if c == '!' {
                    return Err(invalid);
                } else {
                    out.push(Token::Op(c.to_string()));
                    i += 1;
                }
            }
            '$' => {
                i += 1;
                let start = i;
                while i < chars.len() && (chars[i].is_alphanumeric() || matches!(chars[i], '_' | '-' | '.' | ':')) {
                    i += 1;
                }
                out.push(Token::Variable(chars[start..i].iter().collect()));
            }
            c if c.is_alphabetic() || c == '_' => {
                let start = i;
                while i < chars.len() && (chars[i].is_alphanumeric() || matches!(chars[i], '_' | '-' | '.')) {
                    i += 1;
                }
                let mut name: String = chars[start..i].iter().collect();
                if chars.get(i) == Some(&':') && chars.get(i + 1) != Some(&':') {
                    if chars.get(i + 1) == Some(&'*') {
                        out.push(Token::Name(format!("{name}:*")));
                        i += 2;
                        continue;
                    }
                    let rest = i + 1;
                    let mut j = rest;
                    while j < chars.len() && (chars[j].is_alphanumeric() || matches!(chars[j], '_' | '-' | '.')) {
                        j += 1;
                    }
                    if j > rest {
                        name = chars[start..j].iter().collect();
                        i = j;
                    }
                }
                if operator_context && matches!(name.as_str(), "and" | "or" | "div" | "mod") {
                    out.push(Token::Op(name));
                    continue;
                }
                let mut j = i;
                while j < chars.len() && chars[j].is_whitespace() {
                    j += 1;
                }
                if chars.get(j) == Some(&':') && chars.get(j + 1) == Some(&':') {
                    out.push(Token::Axis(name));
                    i = j + 2;
                } else if chars.get(j) == Some(&'(') {
                    if matches!(name.as_str(), "node" | "text" | "comment" | "processing-instruction") {
                        out.push(Token::NodeType(name));
                    } else {
                        out.push(Token::Function(name));
                    }
                    i = j;
                } else {
                    out.push(Token::Name(name));
                }
            }
            _ => return Err(invalid),
        }
    }
    Ok(out)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn bump(&mut self) -> Option<Token> {
        let t = self.tokens.get(self.pos).cloned();
        self.pos += 1;
        t
    }

    fn expect(&mut self, token: Token) -> Result<(), ErrorKind> {
        if self.bump() == Some(token) { Ok(()) } else { Err(ErrorKind("Invalid expression")) }
    }

    fn is_op(&self, ops: &[&str]) -> Option<String> {
        match self.peek() {
            Some(Token::Op(op)) if ops.contains(&op.as_str()) => Some(op.clone()),
            _ => None,
        }
    }

    fn expr(&mut self) -> Result<Expr, ErrorKind> {
        let mut left = self.and()?;
        while self.is_op(&["or"]).is_some() {
            self.bump();
            left = Expr::Or(Box::new(left), Box::new(self.and()?));
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<Expr, ErrorKind> {
        let mut left = self.equality()?;
        while self.is_op(&["and"]).is_some() {
            self.bump();
            left = Expr::And(Box::new(left), Box::new(self.equality()?));
        }
        Ok(left)
    }

    fn equality(&mut self) -> Result<Expr, ErrorKind> {
        let mut left = self.relational()?;
        while let Some(op) = self.is_op(&["=", "!="]) {
            self.bump();
            left = Expr::Compare(op, Box::new(left), Box::new(self.relational()?));
        }
        Ok(left)
    }

    fn relational(&mut self) -> Result<Expr, ErrorKind> {
        let mut left = self.additive()?;
        while let Some(op) = self.is_op(&["<", ">", "<=", ">="]) {
            self.bump();
            left = Expr::Compare(op, Box::new(left), Box::new(self.additive()?));
        }
        Ok(left)
    }

    fn additive(&mut self) -> Result<Expr, ErrorKind> {
        let mut left = self.multiplicative()?;
        while let Some(op) = self.is_op(&["+", "-"]) {
            self.bump();
            left = Expr::Arith(op, Box::new(left), Box::new(self.multiplicative()?));
        }
        Ok(left)
    }

    fn multiplicative(&mut self) -> Result<Expr, ErrorKind> {
        let mut left = self.unary()?;
        while let Some(op) = self.is_op(&["*", "div", "mod"]) {
            self.bump();
            left = Expr::Arith(op, Box::new(left), Box::new(self.unary()?));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr, ErrorKind> {
        if self.is_op(&["-"]).is_some() {
            self.bump();
            return Ok(Expr::Neg(Box::new(self.unary()?)));
        }
        let mut left = self.path()?;
        while self.peek() == Some(&Token::Pipe) {
            self.bump();
            left = Expr::Union(Box::new(left), Box::new(self.path()?));
        }
        Ok(left)
    }

    fn path(&mut self) -> Result<Expr, ErrorKind> {
        match self.peek() {
            Some(Token::Slash) => {
                self.bump();
                let steps = if self.starts_step() { self.relative()? } else { Vec::new() };
                Ok(Expr::Path { absolute: true, steps })
            }
            Some(Token::DoubleSlash) => {
                self.bump();
                let mut steps = vec![descendant_or_self()];
                steps.extend(self.relative()?);
                Ok(Expr::Path { absolute: true, steps })
            }
            Some(Token::LParen | Token::Literal(_) | Token::Number(_) | Token::Function(_) | Token::Variable(_)) => {
                let base = self.primary()?;
                let mut predicates = Vec::new();
                while self.peek() == Some(&Token::LBracket) {
                    predicates.push(self.predicate()?);
                }
                let mut steps = Vec::new();
                match self.peek() {
                    Some(Token::Slash) => {
                        self.bump();
                        steps = self.relative()?;
                    }
                    Some(Token::DoubleSlash) => {
                        self.bump();
                        steps.push(descendant_or_self());
                        steps.extend(self.relative()?);
                    }
                    _ => {}
                }
                if predicates.is_empty() && steps.is_empty() {
                    Ok(base)
                } else {
                    Ok(Expr::Filter { base: Box::new(base), predicates, steps })
                }
            }
            _ => Ok(Expr::Path { absolute: false, steps: self.relative()? }),
        }
    }

    fn starts_step(&self) -> bool {
        matches!(self.peek(), Some(Token::Dot | Token::DotDot | Token::At | Token::Axis(_) | Token::Star | Token::Name(_) | Token::NodeType(_)))
    }

    fn relative(&mut self) -> Result<Vec<Step>, ErrorKind> {
        let mut steps = vec![self.step()?];
        loop {
            match self.peek() {
                Some(Token::Slash) => {
                    self.bump();
                    steps.push(self.step()?);
                }
                Some(Token::DoubleSlash) => {
                    self.bump();
                    steps.push(descendant_or_self());
                    steps.push(self.step()?);
                }
                _ => return Ok(steps),
            }
        }
    }

    fn step(&mut self) -> Result<Step, ErrorKind> {
        let axis = match self.peek() {
            Some(Token::Dot) => {
                self.bump();
                return Ok(Step { axis: "self".into(), test: Test::Node, predicates: Vec::new() });
            }
            Some(Token::DotDot) => {
                self.bump();
                return Ok(Step { axis: "parent".into(), test: Test::Node, predicates: Vec::new() });
            }
            Some(Token::At) => {
                self.bump();
                "attribute".to_owned()
            }
            Some(Token::Axis(name)) => {
                let name = name.clone();
                self.bump();
                if !AXES.contains(&name.as_str()) {
                    return Err(ErrorKind("Invalid expression"));
                }
                name
            }
            _ => "child".to_owned(),
        };
        let test = match self.bump() {
            Some(Token::Star) => Test::Any,
            Some(Token::Name(name)) => match name.split_once(':') {
                Some((prefix, "*")) => Test::AnyIn(prefix.to_owned()),
                Some((prefix, local)) => Test::Name(Some(prefix.to_owned()), local.to_owned()),
                None => Test::Name(None, name),
            },
            Some(Token::NodeType(kind)) => {
                self.expect(Token::LParen)?;
                let test = match kind.as_str() {
                    "node" => Test::Node,
                    "text" => Test::Text,
                    "comment" => Test::Comment,
                    _ => match self.peek() {
                        Some(Token::Literal(target)) => {
                            let target = target.clone();
                            self.bump();
                            Test::Pi(Some(target))
                        }
                        _ => Test::Pi(None),
                    },
                };
                self.expect(Token::RParen)?;
                test
            }
            _ => return Err(ErrorKind("Invalid expression")),
        };
        let mut predicates = Vec::new();
        while self.peek() == Some(&Token::LBracket) {
            predicates.push(self.predicate()?);
        }
        Ok(Step { axis, test, predicates })
    }

    fn predicate(&mut self) -> Result<Expr, ErrorKind> {
        self.expect(Token::LBracket)?;
        let expr = self.expr()?;
        self.expect(Token::RBracket)?;
        Ok(expr)
    }

    fn primary(&mut self) -> Result<Expr, ErrorKind> {
        match self.bump() {
            Some(Token::LParen) => {
                let expr = self.expr()?;
                self.expect(Token::RParen)?;
                Ok(expr)
            }
            Some(Token::Literal(s)) => Ok(Expr::Literal(s)),
            Some(Token::Number(n)) => Ok(Expr::Number(n)),
            Some(Token::Variable(_)) => Ok(Expr::Variable),
            Some(Token::Function(name)) => {
                self.expect(Token::LParen)?;
                let mut args = Vec::new();
                if self.peek() != Some(&Token::RParen) {
                    args.push(self.expr()?);
                    while self.peek() == Some(&Token::Comma) {
                        self.bump();
                        args.push(self.expr()?);
                    }
                }
                self.expect(Token::RParen)?;
                Ok(Expr::Call(name, args))
            }
            _ => Err(ErrorKind("Invalid expression")),
        }
    }
}

const AXES: &[&str] = &[
    "ancestor", "ancestor-or-self", "attribute", "child", "descendant", "descendant-or-self", "following", "following-sibling",
    "namespace", "parent", "preceding", "preceding-sibling", "self",
];

fn descendant_or_self() -> Step {
    Step { axis: "descendant-or-self".into(), test: Test::Node, predicates: Vec::new() }
}

pub struct Compiled(Expr);

impl Compiled {
    pub fn evaluate(&self, ctx: &Context) -> Result<Value, ErrorKind> {
        ctx.eval(&self.0, ctx.node, 1, 1)
    }
}

pub fn compile(src: &str) -> Result<Compiled, ErrorKind> {
    let tokens = tokenize(src)?;
    if tokens.is_empty() {
        return Err(ErrorKind("Invalid expression"));
    }
    let mut parser = Parser { tokens, pos: 0 };
    let expr = parser.expr()?;
    if parser.pos != parser.tokens.len() {
        return Err(ErrorKind("Invalid expression"));
    }
    Ok(Compiled(expr))
}

pub struct Context<'a> {
    pub tree: &'a Tree,
    pub node: usize,
    pub namespaces: HashMap<String, String>,
    order: HashMap<usize, usize>,
}

impl<'a> Context<'a> {
    pub fn new(tree: &'a Tree, node: usize, namespaces: HashMap<String, String>) -> Self {
        let mut order = HashMap::new();
        let root = tree.root(node);
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            order.insert(id, order.len());
            for attr in &tree.node(id).attrs {
                order.insert(*attr, order.len());
            }
            stack.extend(tree.node(id).children.iter().rev().copied());
        }
        Self { tree, node, namespaces, order }
    }

    fn sort(&self, nodes: &mut Vec<usize>) {
        nodes.sort_by_key(|id| self.order.get(id).copied().unwrap_or(usize::MAX));
        nodes.dedup();
    }

    fn eval(&self, expr: &Expr, node: usize, position: usize, size: usize) -> Result<Value, ErrorKind> {
        Ok(match expr {
            Expr::Or(a, b) => Value::Bool(self.boolean(&self.eval(a, node, position, size)?) || self.boolean(&self.eval(b, node, position, size)?)),
            Expr::And(a, b) => Value::Bool(self.boolean(&self.eval(a, node, position, size)?) && self.boolean(&self.eval(b, node, position, size)?)),
            Expr::Compare(op, a, b) => Value::Bool(self.compare(op, &self.eval(a, node, position, size)?, &self.eval(b, node, position, size)?)),
            Expr::Arith(op, a, b) => {
                let x = self.number(&self.eval(a, node, position, size)?);
                let y = self.number(&self.eval(b, node, position, size)?);
                Value::Num(match op.as_str() {
                    "+" => x + y,
                    "-" => x - y,
                    "*" => x * y,
                    "div" => x / y,
                    _ => x % y,
                })
            }
            Expr::Neg(a) => Value::Num(-self.number(&self.eval(a, node, position, size)?)),
            Expr::Union(a, b) => {
                let (Value::Nodes(mut x), Value::Nodes(y)) = (self.eval(a, node, position, size)?, self.eval(b, node, position, size)?) else {
                    return Err(ErrorKind("Invalid type"));
                };
                x.extend(y);
                self.sort(&mut x);
                Value::Nodes(x)
            }
            Expr::Path { absolute, steps } => {
                let start = if *absolute { self.tree.root(node) } else { node };
                Value::Nodes(self.steps(vec![start], steps)?)
            }
            Expr::Filter { base, predicates, steps } => {
                let Value::Nodes(mut nodes) = self.eval(base, node, position, size)? else {
                    return Err(ErrorKind("Invalid type"));
                };
                self.sort(&mut nodes);
                for predicate in predicates {
                    nodes = self.filter(nodes, predicate)?;
                }
                Value::Nodes(self.steps(nodes, steps)?)
            }
            Expr::Literal(s) => Value::Str(s.clone()),
            Expr::Number(n) => Value::Num(*n),
            Expr::Variable => return Err(ErrorKind("Undefined variable")),
            Expr::Call(name, args) => self.call(name, args, node, position, size)?,
        })
    }

    fn steps(&self, mut nodes: Vec<usize>, steps: &[Step]) -> Result<Vec<usize>, ErrorKind> {
        for step in steps {
            let mut next = Vec::new();
            for node in &nodes {
                let mut candidates: Vec<usize> = self.axis(&step.axis, *node).into_iter().filter(|n| self.matches(&step.axis, &step.test, *n)).collect();
                for predicate in &step.predicates {
                    candidates = self.filter(candidates, predicate)?;
                }
                next.extend(candidates);
            }
            self.sort(&mut next);
            nodes = next;
        }
        Ok(nodes)
    }

    fn filter(&self, nodes: Vec<usize>, predicate: &Expr) -> Result<Vec<usize>, ErrorKind> {
        let size = nodes.len();
        let mut out = Vec::new();
        for (i, node) in nodes.into_iter().enumerate() {
            let keep = match self.eval(predicate, node, i + 1, size)? {
                Value::Num(n) => n == (i + 1) as f64,
                other => self.boolean(&other),
            };
            if keep {
                out.push(node);
            }
        }
        Ok(out)
    }

    fn parent_of(&self, id: usize) -> Option<usize> {
        let node = self.tree.node(id);
        if node.kind() == Kind::Attr { node.owner } else { node.parent }
    }

    fn axis(&self, axis: &str, id: usize) -> Vec<usize> {
        let tree = self.tree;
        let is_attr = tree.kind(id) == Kind::Attr;
        match axis {
            "self" => vec![id],
            "child" if is_attr => Vec::new(),
            "child" => tree.node(id).children.clone(),
            "attribute" => tree.node(id).attrs.clone(),
            "descendant" => tree.descendants(id),
            "descendant-or-self" => std::iter::once(id).chain(tree.descendants(id)).collect(),
            "parent" => self.parent_of(id).into_iter().collect(),
            "ancestor" | "ancestor-or-self" => {
                let mut out = if axis == "ancestor-or-self" { vec![id] } else { Vec::new() };
                let mut current = id;
                while let Some(parent) = self.parent_of(current) {
                    out.push(parent);
                    current = parent;
                }
                out
            }
            "following-sibling" | "preceding-sibling" if is_attr => Vec::new(),
            "following-sibling" => match (tree.parent(id), tree.index_in_parent(id)) {
                (Some(p), Some(i)) => tree.node(p).children[i + 1..].to_vec(),
                _ => Vec::new(),
            },
            "preceding-sibling" => match (tree.parent(id), tree.index_in_parent(id)) {
                (Some(p), Some(i)) => tree.node(p).children[..i].iter().rev().copied().collect(),
                _ => Vec::new(),
            },
            "following" => {
                let anchor = if is_attr { tree.node(id).owner.unwrap_or(id) } else { id };
                let base = self.order.get(&anchor).copied().unwrap_or(0);
                let skip: Vec<usize> = tree.descendants(anchor);
                let mut out: Vec<usize> = self
                    .order
                    .iter()
                    .filter(|(n, o)| **o > base && tree.kind(**n) != Kind::Attr && !skip.contains(n))
                    .map(|(n, _)| *n)
                    .collect();
                self.sort(&mut out);
                out
            }
            "preceding" => {
                let anchor = if is_attr { tree.node(id).owner.unwrap_or(id) } else { id };
                let base = self.order.get(&anchor).copied().unwrap_or(0);
                let ancestors = self.axis("ancestor", anchor);
                let mut out: Vec<usize> = self
                    .order
                    .iter()
                    .filter(|(n, o)| **o < base && tree.kind(**n) != Kind::Attr && !ancestors.contains(n))
                    .map(|(n, _)| *n)
                    .collect();
                self.sort(&mut out);
                out.reverse();
                out
            }
            _ => Vec::new(),
        }
    }

    fn namespace_of(&self, id: usize) -> Option<String> {
        let node = self.tree.node(id);
        match node.kind() {
            Kind::Element => node.ns.clone(),
            Kind::Attr => node.prefix.as_deref().and_then(|p| self.tree.lookup_ns(id, Some(p))),
            _ => None,
        }
    }

    fn resolve(&self, prefix: &str) -> Option<String> {
        let anchor = if self.tree.kind(self.node) == Kind::Document { self.tree.document_element().unwrap_or(self.node) } else { self.node };
        self.namespaces.get(prefix).cloned().or_else(|| self.tree.lookup_ns(anchor, Some(prefix)))
    }

    fn matches(&self, axis: &str, test: &Test, id: usize) -> bool {
        let node = self.tree.node(id);
        let principal = if axis == "attribute" { Kind::Attr } else { Kind::Element };
        match test {
            Test::Node => true,
            Test::Text => matches!(node.kind(), Kind::Text | Kind::CData),
            Test::Comment => node.kind() == Kind::Comment,
            Test::Pi(target) => node.kind() == Kind::Pi && target.as_ref().is_none_or(|t| *t == node.name),
            Test::Any => node.kind() == principal,
            Test::AnyIn(prefix) => node.kind() == principal && self.namespace_of(id).is_some() && self.namespace_of(id) == self.resolve(prefix),
            Test::Name(prefix, local) => {
                if node.kind() != principal {
                    return false;
                }
                if self.tree.html && prefix.is_none() {
                    return node.qualified() == *local;
                }
                let wanted = prefix.as_deref().and_then(|p| self.resolve(p));
                if prefix.is_some() && wanted.is_none() {
                    return false;
                }
                node.name == *local && self.namespace_of(id) == wanted
            }
        }
    }

    pub fn string_value(&self, id: usize) -> String {
        self.tree.text_content(id)
    }

    fn string(&self, value: &Value) -> String {
        match value {
            Value::Nodes(nodes) => nodes.first().map(|n| self.string_value(*n)).unwrap_or_default(),
            Value::Bool(b) => if *b { "true".into() } else { "false".into() },
            Value::Num(n) => format_number(*n),
            Value::Str(s) => s.clone(),
        }
    }

    fn number(&self, value: &Value) -> f64 {
        match value {
            Value::Num(n) => *n,
            Value::Bool(b) => f64::from(u8::from(*b)),
            other => parse_number(&self.string(other)),
        }
    }

    fn boolean(&self, value: &Value) -> bool {
        match value {
            Value::Nodes(nodes) => !nodes.is_empty(),
            Value::Bool(b) => *b,
            Value::Num(n) => *n != 0.0 && !n.is_nan(),
            Value::Str(s) => !s.is_empty(),
        }
    }

    fn compare(&self, op: &str, a: &Value, b: &Value) -> bool {
        if matches!(a, Value::Bool(_)) || matches!(b, Value::Bool(_)) {
            return self.compare_atoms(op, &Value::Bool(self.boolean(a)), &Value::Bool(self.boolean(b)));
        }
        match (a, b) {
            (Value::Nodes(x), Value::Nodes(y)) => {
                let ys: Vec<String> = y.iter().map(|n| self.string_value(*n)).collect();
                x.iter().any(|n| {
                    let sx = self.string_value(*n);
                    ys.iter().any(|sy| self.compare_atoms(op, &Value::Str(sx.clone()), &Value::Str(sy.clone())))
                })
            }
            (Value::Nodes(x), other) => x.iter().any(|n| self.compare_atoms(op, &self.atom_for(*n, other), other)),
            (other, Value::Nodes(y)) => y.iter().any(|n| self.compare_atoms(op, other, &self.atom_for(*n, other))),
            _ => self.compare_atoms(op, a, b),
        }
    }

    fn atom_for(&self, node: usize, other: &Value) -> Value {
        let s = self.string_value(node);
        match other {
            Value::Num(_) => Value::Num(parse_number(&s)),
            _ => Value::Str(s),
        }
    }

    fn compare_atoms(&self, op: &str, a: &Value, b: &Value) -> bool {
        match op {
            "=" | "!=" => {
                let equal = if matches!(a, Value::Bool(_)) || matches!(b, Value::Bool(_)) {
                    self.boolean(a) == self.boolean(b)
                } else if matches!(a, Value::Num(_)) || matches!(b, Value::Num(_)) {
                    self.number(a) == self.number(b)
                } else {
                    self.string(a) == self.string(b)
                };
                if op == "=" { equal } else { !equal }
            }
            _ => {
                let (x, y) = (self.number(a), self.number(b));
                match op {
                    "<" => x < y,
                    ">" => x > y,
                    "<=" => x <= y,
                    _ => x >= y,
                }
            }
        }
    }

    fn call(&self, name: &str, args: &[Expr], node: usize, position: usize, size: usize) -> Result<Value, ErrorKind> {
        let values: Vec<Value> = args.iter().map(|a| self.eval(a, node, position, size)).collect::<Result<_, _>>()?;
        let arg_str = |i: usize| values.get(i).map(|v| self.string(v)).unwrap_or_else(|| self.string_value(node));
        let nodes_arg = |i: usize| -> Option<Vec<usize>> {
            match values.get(i) {
                Some(Value::Nodes(n)) => Some(n.clone()),
                Some(_) => None,
                None => Some(vec![node]),
            }
        };
        Ok(match name {
            "last" => Value::Num(size as f64),
            "position" => Value::Num(position as f64),
            "count" => match values.first() {
                Some(Value::Nodes(n)) => Value::Num(n.len() as f64),
                _ => return Err(ErrorKind("Invalid type")),
            },
            "local-name" | "name" | "namespace-uri" => {
                let Some(nodes) = nodes_arg(0) else { return Err(ErrorKind("Invalid type")) };
                let Some(first) = nodes.first() else { return Ok(Value::Str(String::new())) };
                let n = self.tree.node(*first);
                Value::Str(match (name, n.kind()) {
                    (_, Kind::Text | Kind::CData | Kind::Comment | Kind::Document | Kind::Fragment | Kind::Doctype) => String::new(),
                    ("local-name", _) => n.name.clone(),
                    ("name", _) => n.qualified(),
                    _ => self.namespace_of(*first).unwrap_or_default(),
                })
            }
            "string" => Value::Str(arg_str(0)),
            "concat" => Value::Str(values.iter().map(|v| self.string(v)).collect()),
            "starts-with" => Value::Bool(arg_str(0).starts_with(&arg_str(1))),
            "ends-with" => Value::Bool(arg_str(0).ends_with(&arg_str(1))),
            "contains" => Value::Bool(arg_str(0).contains(&arg_str(1))),
            "substring-before" => {
                let (s, p) = (arg_str(0), arg_str(1));
                Value::Str(s.find(&p).map(|i| s[..i].to_owned()).unwrap_or_default())
            }
            "substring-after" => {
                let (s, p) = (arg_str(0), arg_str(1));
                Value::Str(s.find(&p).map(|i| s[i + p.len()..].to_owned()).unwrap_or_default())
            }
            "substring" => {
                let s: Vec<char> = arg_str(0).chars().collect();
                let start = round(self.number(&values[1]));
                let end = match values.get(2) {
                    Some(len) => start + round(self.number(len)),
                    None => f64::INFINITY,
                };
                Value::Str(s.iter().enumerate().filter(|(i, _)| {
                    let p = (*i + 1) as f64;
                    p >= start && p < end
                }).map(|(_, c)| *c).collect())
            }
            "string-length" => Value::Num(arg_str(0).chars().count() as f64),
            "normalize-space" => Value::Str(arg_str(0).split_whitespace().collect::<Vec<_>>().join(" ")),
            "translate" => {
                let (s, from, to) = (arg_str(0), arg_str(1), arg_str(2));
                let from: Vec<char> = from.chars().collect();
                let to: Vec<char> = to.chars().collect();
                Value::Str(s.chars().filter_map(|c| match from.iter().position(|f| *f == c) {
                    Some(i) => to.get(i).copied(),
                    None => Some(c),
                }).collect())
            }
            "boolean" => Value::Bool(values.first().is_some_and(|v| self.boolean(v))),
            "not" => Value::Bool(!values.first().is_some_and(|v| self.boolean(v))),
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            "number" => Value::Num(match values.first() {
                Some(v) => self.number(v),
                None => parse_number(&self.string_value(node)),
            }),
            "sum" => match values.first() {
                Some(Value::Nodes(n)) => Value::Num(n.iter().map(|x| parse_number(&self.string_value(*x))).sum()),
                _ => return Err(ErrorKind("Invalid type")),
            },
            "floor" => Value::Num(self.number(&values[0]).floor()),
            "ceiling" => Value::Num(self.number(&values[0]).ceil()),
            "round" => Value::Num(round(self.number(&values[0]))),
            "id" => {
                let wanted = arg_str(0);
                let mut out: Vec<usize> = wanted.split_whitespace().filter_map(|w| self.tree.element_by_id(w)).collect();
                self.sort(&mut out);
                Value::Nodes(out)
            }
            "lang" => Value::Bool(false),
            _ => return Err(ErrorKind("Unregistered function")),
        })
    }
}

fn round(n: f64) -> f64 {
    if n.is_nan() || n.is_infinite() { n } else { (n + 0.5).floor() }
}

pub fn parse_number(s: &str) -> f64 {
    let t = s.trim_matches([' ', '\t', '\n', '\r']);
    let valid = !t.is_empty() && t.trim_start_matches('-').chars().all(|c| c.is_ascii_digit() || c == '.') && t.matches('.').count() <= 1 && t != "-" && t != "." && t != "-.";
    if valid { t.parse().unwrap_or(f64::NAN) } else { f64::NAN }
}

pub fn format_number(n: f64) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    if n == n.trunc() && n.abs() < 1e15 {
        return format!("{}", n as i64);
    }
    let s = format!("{:.15}", n);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_owned()
}
