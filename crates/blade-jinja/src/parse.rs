#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Var(String),
    Name(String),
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Null,
    Array(Vec<(Option<Expr>, Expr)>),
    Prop(Box<Expr>, String),
    Method(Box<Expr>, String, Vec<Expr>),
    Call(String, Vec<Expr>),
    Static(String, String, Vec<Expr>),
    Index(Box<Expr>, Box<Expr>),
    Unary(String, Box<Expr>),
    Binary(String, Box<Expr>, Box<Expr>),
    Ternary(Box<Expr>, Option<Box<Expr>>, Box<Expr>),
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Var(String),
    Name(String),
    Str(String),
    Num(String),
    Op(String),
}

fn tokens(src: &str) -> Result<Vec<Tok>, String> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '$' {
            let start = i + 1;
            i = start;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            if i == start {
                return Err("`$` without a variable name".into());
            }
            out.push(Tok::Var(chars[start..i].iter().collect()));
        } else if c.is_alphabetic() || c == '_' || c == '\\' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '\\') {
                i += 1;
            }
            out.push(Tok::Name(chars[start..i].iter().collect::<String>().trim_start_matches('\\').to_owned()));
        } else if c.is_ascii_digit() {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            out.push(Tok::Num(chars[start..i].iter().collect()));
        } else if c == '\'' || c == '"' {
            let mut text = String::new();
            i += 1;
            loop {
                let Some(&d) = chars.get(i) else { return Err("unterminated string".into()) };
                i += 1;
                match d {
                    '\\' => {
                        let next = chars.get(i).copied().unwrap_or('\\');
                        i += 1;
                        match (c, next) {
                            ('"', 'n') => text.push('\n'),
                            ('"', 't') => text.push('\t'),
                            (_, n) if n == c || n == '\\' => text.push(n),
                            (_, n) => {
                                text.push('\\');
                                text.push(n);
                            }
                        }
                    }
                    '$' if c == '"' => return Err("variables inside double-quoted strings are not supported".into()),
                    d if d == c => break,
                    d => text.push(d),
                }
            }
            out.push(Tok::Str(text));
        } else {
            let three: String = chars[i..chars.len().min(i + 3)].iter().collect();
            let two: String = chars[i..chars.len().min(i + 2)].iter().collect();
            let op = if ["===", "!==", "?->"].contains(&three.as_str()) {
                three
            } else if ["==", "!=", "<=", ">=", "&&", "||", "??", "->", "::", "=>", "<>"].contains(&two.as_str()) {
                two
            } else if "()[],.?:!<>+-*/%".contains(c) {
                c.to_string()
            } else {
                return Err(format!("unexpected `{c}`"));
            };
            i += op.chars().count();
            out.push(Tok::Op(op));
        }
    }
    Ok(out)
}

pub fn parse(src: &str) -> Result<Expr, String> {
    let toks = tokens(src)?;
    let mut p = Parser { toks, i: 0 };
    let e = p.expr(0)?;
    if p.i < p.toks.len() {
        return Err(format!("unexpected {:?}", p.toks[p.i]));
    }
    Ok(e)
}

struct Parser {
    toks: Vec<Tok>,
    i: usize,
}

fn precedence(op: &str) -> Option<u8> {
    Some(match op {
        "?" => 1,
        "??" => 2,
        "||" | "or" => 3,
        "&&" | "and" => 4,
        "==" | "!=" | "===" | "!==" | "<>" => 5,
        "<" | ">" | "<=" | ">=" => 6,
        "." | "+" | "-" => 7,
        "*" | "/" | "%" => 8,
        _ => return None,
    })
}

impl Parser {
    fn peek_op(&self) -> Option<&str> {
        match self.toks.get(self.i) {
            Some(Tok::Op(op)) => Some(op),
            Some(Tok::Name(n)) if n == "and" || n == "or" => Some(n),
            _ => None,
        }
    }

    fn eat(&mut self, op: &str) -> bool {
        if self.peek_op() == Some(op) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, op: &str) -> Result<(), String> {
        if self.eat(op) { Ok(()) } else { Err(format!("expected `{op}`")) }
    }

    fn expr(&mut self, min: u8) -> Result<Expr, String> {
        let mut left = self.unary()?;
        while let Some(op) = self.peek_op().map(str::to_owned) {
            let Some(prec) = precedence(&op) else { break };
            if prec < min {
                break;
            }
            self.i += 1;
            if op == "?" {
                let then = if self.eat(":") {
                    None
                } else {
                    let t = self.expr(0)?;
                    self.expect(":")?;
                    Some(Box::new(t))
                };
                let otherwise = self.expr(prec)?;
                left = Expr::Ternary(Box::new(left), then, Box::new(otherwise));
                continue;
            }
            let next = if op == "??" { prec } else { prec + 1 };
            let right = self.expr(next)?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        if self.eat("!") {
            return Ok(Expr::Unary("!".into(), Box::new(self.unary()?)));
        }
        if self.eat("-") {
            return Ok(Expr::Unary("-".into(), Box::new(self.unary()?)));
        }
        let mut e = self.primary()?;
        loop {
            if self.eat("->") || self.eat("?->") {
                let Some(Tok::Name(name)) = self.toks.get(self.i).cloned() else { return Err("expected a property name".into()) };
                self.i += 1;
                e = if self.eat("(") { Expr::Method(Box::new(e), name, self.args()?) } else { Expr::Prop(Box::new(e), name) };
            } else if self.eat("[") {
                let key = self.expr(0)?;
                self.expect("]")?;
                e = Expr::Index(Box::new(e), Box::new(key));
            } else {
                return Ok(e);
            }
        }
    }

    fn args(&mut self) -> Result<Vec<Expr>, String> {
        let mut args = Vec::new();
        if self.eat(")") {
            return Ok(args);
        }
        loop {
            args.push(self.expr(0)?);
            if self.eat(")") {
                return Ok(args);
            }
            self.expect(",")?;
            if self.eat(")") {
                return Ok(args);
            }
        }
    }

    fn primary(&mut self) -> Result<Expr, String> {
        let tok = self.toks.get(self.i).cloned().ok_or("expression ends early")?;
        self.i += 1;
        Ok(match tok {
            Tok::Var(v) => Expr::Var(v),
            Tok::Str(s) => Expr::Str(s),
            Tok::Num(n) if n.contains('.') => Expr::Float(n.parse().map_err(|_| format!("bad number {n}"))?),
            Tok::Num(n) => Expr::Int(n.parse().map_err(|_| format!("bad number {n}"))?),
            Tok::Op(op) if op == "(" => {
                let e = self.expr(0)?;
                self.expect(")")?;
                e
            }
            Tok::Op(op) if op == "[" => {
                let mut items = Vec::new();
                while !self.eat("]") {
                    let first = self.expr(0)?;
                    if self.eat("=>") {
                        items.push((Some(first), self.expr(0)?));
                    } else {
                        items.push((None, first));
                    }
                    if !self.eat(",") {
                        self.expect("]")?;
                        break;
                    }
                }
                Expr::Array(items)
            }
            Tok::Name(name) => match name.to_ascii_lowercase().as_str() {
                "true" => Expr::Bool(true),
                "false" => Expr::Bool(false),
                "null" => Expr::Null,
                _ if self.eat("(") => Expr::Call(name, self.args()?),
                _ if self.eat("::") => {
                    let Some(Tok::Name(method)) = self.toks.get(self.i).cloned() else { return Err("expected a static method".into()) };
                    self.i += 1;
                    self.expect("(")?;
                    Expr::Static(name, method, self.args()?)
                }
                _ => Expr::Name(name),
            },
            other => return Err(format!("unexpected {other:?}")),
        })
    }
}
