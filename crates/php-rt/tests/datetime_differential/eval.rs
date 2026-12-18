use std::collections::HashMap;
use std::sync::Arc;

use php_rt::class::{ClassDef, Ctx, MethodInfo, Visibility};
use php_rt::{Array, BoxFuture, Error, Result, Value};

#[derive(Debug, Clone)]
enum Tok {
    Var(String),
    Name(String),
    Str(String),
    Int(i64),
    Float(f64),
    Sym(&'static str),
}

fn lex(src: &str) -> Vec<Tok> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    const SYMS: [&str; 19] = ["<=>", "===", "==", "->", "::", "=>", "<", ">", "=", "(", ")", "[", "]", ",", ";", "-", ".", "+", "|"];
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '$' {
            let name: String = chars[i + 1..].iter().take_while(|c| c.is_alphanumeric() || **c == '_').collect();
            i += 1 + name.chars().count();
            out.push(Tok::Var(name));
            continue;
        }
        if c == '\'' || c == '"' {
            let mut s = String::new();
            i += 1;
            while i < chars.len() && chars[i] != c {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    let next = chars[i + 1];
                    match (c, next) {
                        ('\'', '\'') | (_, '\\') => {
                            s.push(next);
                            i += 2;
                            continue;
                        }
                        ('"', 'n') => {
                            s.push('\n');
                            i += 2;
                            continue;
                        }
                        ('"', 't') => {
                            s.push('\t');
                            i += 2;
                            continue;
                        }
                        ('"', '"') | ('"', '$') => {
                            s.push(next);
                            i += 2;
                            continue;
                        }
                        _ => {}
                    }
                }
                s.push(chars[i]);
                i += 1;
            }
            i += 1;
            out.push(Tok::Str(s));
            continue;
        }
        if c.is_ascii_digit() {
            let text: String = chars[i..].iter().take_while(|c| c.is_ascii_digit() || **c == '.' || **c == 'e' || **c == '_').collect();
            i += text.chars().count();
            let text = text.replace('_', "");
            if text.contains(['.', 'e']) {
                out.push(Tok::Float(text.parse().unwrap()));
            } else {
                out.push(Tok::Int(text.parse().unwrap()));
            }
            continue;
        }
        if c.is_alphabetic() || c == '_' || c == '\\' {
            let name: String = chars[i..].iter().take_while(|c| c.is_alphanumeric() || **c == '_' || **c == '\\').collect();
            i += name.chars().count();
            out.push(Tok::Name(name));
            continue;
        }
        let rest: String = chars[i..].iter().take(3).collect();
        let sym = SYMS.iter().find(|s| rest.starts_with(**s)).unwrap_or_else(|| panic!("unexpected {c} in {src}"));
        i += sym.len();
        out.push(Tok::Sym(sym));
    }
    out
}

pub struct Eval {
    toks: Vec<Tok>,
    at: usize,
    vars: HashMap<String, Value>,
}

fn block<F: std::future::Future>(f: F) -> F::Output {
    futures::executor::block_on(f)
}

fn constant(name: &str) -> Option<Value> {
    Some(match name {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        "null" => Value::Null,
        "PHP_INT_MAX" => Value::Int(i64::MAX),
        "PHP_INT_MIN" => Value::Int(i64::MIN),
        _ => return None,
    })
}

impl Eval {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.at)
    }

    fn is_sym(&self, s: &str) -> bool {
        matches!(self.peek(), Some(Tok::Sym(x)) if *x == s)
    }

    fn eat(&mut self, s: &str) -> bool {
        if self.is_sym(s) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, s: &str) {
        assert!(self.eat(s), "expected {s} at {:?}", self.peek());
    }

    fn args(&mut self) -> Result<Vec<Value>> {
        self.expect("(");
        let mut out = Vec::new();
        while !self.eat(")") {
            out.push(self.expr()?);
            self.eat(",");
        }
        Ok(out)
    }

    fn primary(&mut self) -> Result<Value> {
        let tok = self.peek().cloned().expect("token");
        self.at += 1;
        match tok {
            Tok::Str(s) => Ok(Value::Str(s)),
            Tok::Int(i) => Ok(Value::Int(i)),
            Tok::Float(f) => Ok(Value::Float(f)),
            Tok::Var(v) => {
                if self.eat("=") {
                    let value = self.expr()?;
                    self.vars.insert(v, value.clone());
                    return Ok(value);
                }
                Ok(self.vars.get(&v).cloned().unwrap_or_default())
            }
            Tok::Sym("-") => match self.primary()? {
                Value::Int(i) => Ok(Value::Int(-i)),
                Value::Float(f) => Ok(Value::Float(-f)),
                other => Ok(other),
            },
            Tok::Sym("(") => {
                let v = self.expr()?;
                self.expect(")");
                Ok(v)
            }
            Tok::Sym("[") => {
                let mut a = Array::new();
                while !self.eat("]") {
                    let first = self.expr()?;
                    if self.eat("=>") {
                        let second = self.expr()?;
                        a.insert(first, second);
                    } else {
                        a.push(first);
                    }
                    self.eat(",");
                }
                Ok(Value::Array(Arc::new(a)))
            }
            Tok::Name(n) if n == "new" => {
                let Some(Tok::Name(class)) = self.peek().cloned() else { panic!("class name") };
                self.at += 1;
                let args = self.args()?;
                block(php_rt::class::instantiate(&class, args))
            }
            Tok::Name(n) if n == "clone" => {
                let v = self.primary()?;
                block(v.clone_value())
            }
            Tok::Name(n) => {
                if let Some(c) = constant(&n) {
                    return Ok(c);
                }
                if self.eat("::") {
                    let Some(Tok::Name(member)) = self.peek().cloned() else { panic!("member") };
                    self.at += 1;
                    if self.is_sym("(") {
                        let args = self.args()?;
                        return block(php_rt::class::call_static(&n, &member, args));
                    }
                    return Ok(block(php_rt::class::class_constant(&n, &member))?.unwrap_or_default());
                }
                let args = self.args()?;
                block(php_rt::builtins::dispatch(&n, args))
            }
            other => panic!("unexpected token {other:?}"),
        }
    }

    fn postfix(&mut self) -> Result<Value> {
        let mut v = self.primary()?;
        loop {
            if self.eat("->") {
                let Some(Tok::Name(member)) = self.peek().cloned() else { panic!("member") };
                self.at += 1;
                if self.is_sym("(") {
                    let args = self.args()?;
                    v = block(v.call(&member, args))?;
                } else if self.eat("=") {
                    let value = self.expr()?;
                    v.set_prop(&member, value.clone())?;
                    v = value;
                } else {
                    v = block(v.fetch(&member))?;
                }
            } else if self.eat("[") {
                let key = self.expr()?;
                self.expect("]");
                v = v.index(key);
            } else {
                return Ok(v);
            }
        }
    }

    fn concat(&mut self) -> Result<Value> {
        let mut v = self.postfix()?;
        while self.eat(".") {
            let r = self.postfix()?;
            v = Value::Str(format!("{}{}", v.to_php_string(), r.to_php_string()));
        }
        Ok(v)
    }

    fn expr(&mut self) -> Result<Value> {
        let mut left = self.concat()?;
        while self.eat("|") {
            let right = self.concat()?;
            left = Value::Int(left.to_int() | right.to_int());
        }
        if matches!(self.peek(), Some(Tok::Name(n)) if n == "instanceof") {
            self.at += 1;
            let Some(Tok::Name(class)) = self.peek().cloned() else { panic!("class name") };
            self.at += 1;
            return Ok(Value::Bool(left.object().is_some_and(|o| o.instance_of(&class))));
        }
        for op in ["<=>", "===", "==", "<", ">"] {
            if self.eat(op) {
                let right = self.concat()?;
                return Ok(match op {
                    "<=>" => Value::Int(left.spaceship(&right)),
                    "===" => Value::Bool(left.strict_eq(&right)),
                    "==" => Value::Bool(left.loose_eq(&right)),
                    "<" => Value::Bool(left.lt(&right)),
                    _ => Value::Bool(left.gt(&right)),
                });
            }
        }
        Ok(left)
    }

    pub fn run(src: &str) -> Result<Value> {
        let mut e = Eval { toks: lex(src), at: 0, vars: HashMap::new() };
        let mut last = Value::Null;
        while e.at < e.toks.len() {
            last = e.expr()?;
            e.eat(";");
        }
        Ok(last)
    }
}

fn hello(ctx: Ctx, _: Vec<Value>) -> BoxFuture<'static, Result<Value>> {
    Box::pin(async move { Ok(Value::Str(format!("hi {}", ctx.this.call("format", vec![Value::from("Y")]).await?.to_php_string()))) })
}

fn tomorrow(ctx: Ctx, _: Vec<Value>) -> BoxFuture<'static, Result<Value>> {
    Box::pin(async move { ctx.this.call("modify", vec![Value::from("+1 day")]).await })
}

fn my_date_methods(name: &str) -> Option<MethodInfo> {
    match name {
        "hello" => Some(MethodInfo { func: hello, is_static: false, visibility: Visibility::Public, class: "MyDate" }),
        _ => None,
    }
}

fn my_imm_methods(name: &str) -> Option<MethodInfo> {
    match name {
        "tomorrow" => Some(MethodInfo { func: tomorrow, is_static: false, visibility: Visibility::Public, class: "MyImm" }),
        _ => None,
    }
}

fn my_date_props(this: Value) -> BoxFuture<'static, Result<()>> {
    Box::pin(async move {
        php_rt::class::put(&this, "extra", Value::from("x"));
        Ok(())
    })
}

static MY_DATE: ClassDef =
    ClassDef { parent: Some("DateTime"), methods: my_date_methods, init_props: Some(my_date_props), ..ClassDef::new("MyDate") };
fn lazy_methods(name: &str) -> Option<MethodInfo> {
    match name {
        "__construct" => Some(MethodInfo { func: |_, _| Box::pin(async { Ok(Value::Null) }), is_static: false, visibility: Visibility::Public, class: "Lazy" }),
        _ => None,
    }
}

static LAZY: ClassDef = ClassDef { parent: Some("DateTime"), methods: lazy_methods, ..ClassDef::new("Lazy") };
static MY_IMM: ClassDef = ClassDef { parent: Some("DateTimeImmutable"), methods: my_imm_methods, ..ClassDef::new("MyImm") };

pub const PHP_CLASSES: &str = r#"
class MyDate extends DateTime { public $extra = 'x'; function hello() { return 'hi ' . $this->format('Y'); } }
class MyImm extends DateTimeImmutable { function tomorrow() { return $this->modify('+1 day'); } }
class Lazy extends DateTime { function __construct() {} }
"#;

pub fn register() {
    php_rt::class::register_class(&MY_DATE);
    php_rt::class::register_class(&MY_IMM);
    php_rt::class::register_class(&LAZY);
}

pub fn error(e: &Error) -> String {
    format!("E:{}:{}", e.class(), e.message())
}
