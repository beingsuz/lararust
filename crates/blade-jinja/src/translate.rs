use std::collections::BTreeMap;

use crate::lex::{Located, Token};
use crate::parse::{Expr, parse};
use crate::{Kind, Node, Problem, Shape};

#[derive(Debug, Clone, PartialEq)]
enum Ty {
    Leaf(Kind),
    Object(Shape),
    List(Box<Ty>),
    Opt(Box<Ty>),
    Loop,
    Lit,
}

impl Ty {
    fn from_node(node: &Node) -> Ty {
        match node {
            Node::Leaf(kind) => Ty::Leaf(*kind),
            Node::Object(shape) => Ty::Object(shape.clone()),
            Node::List(inner) => Ty::List(Box::new(Ty::from_node(inner))),
            Node::Optional(inner) => Ty::Opt(Box::new(Ty::from_node(inner))),
        }
    }

    fn base(&self) -> &Ty {
        match self {
            Ty::Opt(inner) => inner.base(),
            other => other,
        }
    }
}

struct Out {
    code: String,
    ty: Ty,
    atom: bool,
}

impl Out {
    fn new(code: impl Into<String>, ty: Ty) -> Out {
        Out { code: code.into(), ty, atom: true }
    }

    fn op(code: impl Into<String>, ty: Ty) -> Out {
        Out { code: code.into(), ty, atom: false }
    }

    fn wrapped(&self) -> String {
        if self.atom { self.code.clone() } else { format!("({})", self.code) }
    }
}

type R = Result<Out, String>;

pub struct Translator<'a> {
    shape: &'a Shape,
    scopes: Vec<BTreeMap<String, Ty>>,
    problems: Vec<Problem>,
    line: usize,
}

fn string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn snake(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn raw_text(text: &str) -> String {
    if text.contains("{{") || text.contains("{%") || text.contains("{#") { format!("{{% raw %}}{text}{{% endraw %}}") } else { text.to_owned() }
}

impl<'a> Translator<'a> {
    pub fn new(shape: &'a Shape) -> Self {
        Translator { shape, scopes: Vec::new(), problems: Vec::new(), line: 1 }
    }

    pub fn template(mut self, tokens: &[Located]) -> Result<String, Vec<Problem>> {
        let mut i = 0;
        let (out, end) = self.block(tokens, &mut i, &[]);
        if let Some(end) = end {
            self.fail(format!("@{end} without a matching opening directive"));
        }
        if self.problems.is_empty() { Ok(out) } else { Err(self.problems) }
    }

    fn fail(&mut self, message: impl Into<String>) {
        self.problems.push(Problem { line: self.line, message: message.into() });
    }

    fn block(&mut self, tokens: &[Located], i: &mut usize, ends: &[&str]) -> (String, Option<String>) {
        let mut out = String::new();
        while *i < tokens.len() {
            let located = &tokens[*i];
            self.line = located.line;
            *i += 1;
            match &located.token {
                Token::Text(text) => {
                    let after = *i >= 2 && matches!(tokens[*i - 2].token, Token::Directive(..) | Token::Php);
                    let text = if after { text.strip_prefix('\n').unwrap_or(text) } else { text };
                    out.push_str(&raw_text(text));
                }
                Token::Literal(text) => out.push_str(&format!("{{% raw %}}{text}{{% endraw %}}")),
                Token::Echo(php, raw) => match self.echo(php, *raw) {
                    Ok(code) => out.push_str(&code),
                    Err(message) => self.fail(format!("{message} in `{php}`")),
                },
                Token::Php => self.fail("@php blocks are not allowed in stored templates"),
                Token::Component(name) => self.fail(format!("<{name}> components are not available in stored templates")),
                Token::Directive(name, args) => {
                    if ends.contains(&name.as_str()) {
                        *i -= 1;
                        return (out, Some(name.clone()));
                    }
                    let code = self.directive(tokens, i, name, args.as_deref());
                    out.push_str(&code);
                }
            }
        }
        (out, None)
    }

    fn close(&mut self, i: &mut usize, end: &str, term: Option<String>) -> bool {
        if term.as_deref() == Some(end) {
            *i += 1;
            true
        } else {
            self.fail(format!("missing @{end}"));
            false
        }
    }

    fn directive(&mut self, tokens: &[Located], i: &mut usize, name: &str, args: Option<&str>) -> String {
        match name {
            "if" | "unless" => {
                let end = if name == "if" { "endif" } else { "endunless" };
                let cond = self.condition(args);
                let mut out = if name == "if" { format!("{{% if {cond} %}}") } else { format!("{{% if not ({cond}) %}}") };
                loop {
                    let (body, term) = self.block(tokens, i, &["elseif", "else", end]);
                    out.push_str(&body);
                    match term.as_deref() {
                        Some("elseif") => {
                            let args = match &tokens[*i].token {
                                Token::Directive(_, a) => a.clone(),
                                _ => None,
                            };
                            *i += 1;
                            let cond = self.condition(args.as_deref());
                            out.push_str(&format!("{{% elif {cond} %}}"));
                        }
                        Some("else") => {
                            *i += 1;
                            out.push_str("{% else %}");
                        }
                        term => {
                            self.close(i, end, term.map(str::to_owned));
                            out.push_str("{% endif %}");
                            return out;
                        }
                    }
                }
            }
            "isset" | "empty" => {
                let test = match args.map(parse) {
                    Some(Ok(e)) => self.defined(&e).map(|t| if name == "isset" { t } else { format!("not ({t})") }),
                    Some(Err(e)) => Err(e),
                    None => Err(format!("@{name} needs an argument")),
                };
                let test = test.unwrap_or_else(|e| {
                    self.fail(e);
                    "false".into()
                });
                let end = format!("end{name}");
                let (body, term) = self.block(tokens, i, &[end.as_str()]);
                self.close(i, &end, term);
                format!("{{% if {test} %}}{body}{{% endif %}}")
            }
            "foreach" | "forelse" => self.foreach(tokens, i, name, args.unwrap_or_default()),
            other => {
                self.fail(format!("@{other} is not allowed in stored templates"));
                String::new()
            }
        }
    }

    fn foreach(&mut self, tokens: &[Located], i: &mut usize, name: &str, args: &str) -> String {
        let end = format!("end{name}");
        let parsed = args.split_once(" as ").map(|(s, v)| (s.trim(), v.trim()));
        let head = match parsed {
            Some((subject, var)) if var.starts_with('$') && !var.contains("=>") => match parse(subject).map_err(|e| e).and_then(|e| self.expr(&e)) {
                Ok(v) => match v.ty.base().clone() {
                    Ty::List(element) => {
                        let var = snake(var.trim_start_matches('$'));
                        self.scopes.push(BTreeMap::from([(var.clone(), *element), ("loop".to_owned(), Ty::Loop)]));
                        Some(format!("{{% for {var} in {} %}}", v.wrapped()))
                    }
                    _ => {
                        self.fail(format!("@{name} over `{subject}`, which is not a list"));
                        None
                    }
                },
                Err(e) => {
                    self.fail(format!("{e} in @{name}"));
                    None
                }
            },
            _ => {
                self.fail(format!("@{name}({args}) is not of the form `$list as $item`"));
                None
            }
        };
        let (body, term) = self.block(tokens, i, &["empty", end.as_str()]);
        if head.is_some() {
            self.scopes.pop();
        }
        let mut out = format!("{}{body}", head.unwrap_or_else(|| "{% for _ in [] %}".into()));
        if term.as_deref() == Some("empty") && name == "forelse" {
            *i += 1;
            let (otherwise, term) = self.block(tokens, i, &[end.as_str()]);
            out.push_str(&format!("{{% else %}}{otherwise}"));
            self.close(i, &end, term);
        } else {
            self.close(i, &end, term);
        }
        out.push_str("{% endfor %}");
        out
    }

    fn condition(&mut self, args: Option<&str>) -> String {
        let result = args.ok_or_else(|| "a condition is missing".to_owned()).and_then(parse).and_then(|e| self.truth(&e));
        result.unwrap_or_else(|e| {
            self.fail(e);
            "false".into()
        })
    }

    fn truth(&mut self, e: &Expr) -> Result<String, String> {
        let v = self.expr(e)?;
        Ok(match v.ty.base() {
            Ty::Leaf(Kind::Str) => format!("({} and {} != \"0\")", v.wrapped(), v.wrapped()),
            _ => v.code,
        })
    }

    fn echo(&mut self, php: &str, raw: bool) -> Result<String, String> {
        let e = parse(php)?;
        let v = self.expr(&e)?;
        Ok(match (v.ty.base(), raw) {
            (Ty::Leaf(Kind::Bool), _) => format!("{{{{ \"1\" if {} else \"\" }}}}", v.wrapped()),
            (Ty::Leaf(Kind::Float), _) => format!("{{{{ {}|php_float }}}}", v.wrapped()),
            (Ty::Object(_) | Ty::List(_) | Ty::Loop, _) => return Err("a model or list cannot be printed".into()),
            (Ty::Leaf(Kind::Html | Kind::Template), _) | (_, false) => format!("{{{{ {} }}}}", v.code),
            (_, true) => format!("{{{{ {}|safe }}}}", v.wrapped()),
        })
    }

    fn lookup(&self, name: &str) -> Option<Ty> {
        for scope in self.scopes.iter().rev() {
            if let Some(ty) = scope.get(name) {
                return Some(ty.clone());
            }
        }
        self.shape.fields.get(name).map(Ty::from_node)
    }

    fn defined(&mut self, e: &Expr) -> Result<String, String> {
        let v = self.expr(e)?;
        Ok(format!("{} is defined and {} is not none", v.wrapped(), v.wrapped()))
    }

    fn expr(&mut self, e: &Expr) -> R {
        match e {
            Expr::Var(name) => {
                let var = snake(name);
                match self.lookup(&var) {
                    Some(ty) => Ok(Out::new(var, ty)),
                    None => Err(format!("unknown variable ${name}; this template can use {}", self.shape.describe())),
                }
            }
            Expr::Str(s) => Ok(Out::new(string(s), Ty::Lit)),
            Expr::Int(n) => Ok(Out::new(n.to_string(), Ty::Leaf(Kind::Int))),
            Expr::Float(f) => Ok(Out::new(f.to_string(), Ty::Leaf(Kind::Float))),
            Expr::Bool(b) => Ok(Out::new(b.to_string(), Ty::Leaf(Kind::Bool))),
            Expr::Null => Ok(Out::new("none", Ty::Lit)),
            Expr::Prop(base, name) => {
                let b = self.expr(base)?;
                match b.ty.base() {
                    Ty::Object(shape) => {
                        let key = snake(name);
                        match shape.fields.get(&key) {
                            Some(node) => Ok(Out::new(format!("{}.{key}", b.wrapped()), Ty::from_node(node))),
                            None => Err(format!("->{name} is not available here; available: {}", shape.describe())),
                        }
                    }
                    Ty::Loop => {
                        let (field, ty) = match name.as_str() {
                            "index" => ("index0", Kind::Int),
                            "iteration" => ("index", Kind::Int),
                            "count" => ("length", Kind::Int),
                            "first" => ("first", Kind::Bool),
                            "last" => ("last", Kind::Bool),
                            other => return Err(format!("$loop->{other} is not supported")),
                        };
                        Ok(Out::new(format!("{}.{field}", b.code), Ty::Leaf(ty)))
                    }
                    _ => Err(format!("->{name} on a value that has no properties")),
                }
            }
            Expr::Method(base, name, args) => self.method(base, name, args),
            Expr::Call(name, args) => self.call(name, args),
            Expr::Static(class, name, args) => self.static_call(class, name, args),
            Expr::Unary(op, inner) => {
                if op == "!" {
                    Ok(Out::op(format!("not {}", self.truth(inner).map(|t| format!("({t})"))?), Ty::Leaf(Kind::Bool)))
                } else {
                    let v = self.expr(inner)?;
                    Ok(Out::op(format!("-{}", v.wrapped()), v.ty))
                }
            }
            Expr::Binary(op, l, r) => self.binary(op, l, r),
            Expr::Ternary(cond, then, otherwise) => {
                let o = self.expr(otherwise)?;
                match then {
                    Some(t) => {
                        let c = self.truth(cond)?;
                        let t = self.expr(t)?;
                        Ok(Out::op(format!("{} if {c} else {}", t.wrapped(), o.wrapped()), t.ty))
                    }
                    None => {
                        let c = self.truth(cond)?;
                        let a = self.expr(cond)?;
                        Ok(Out::op(format!("{} if {c} else {}", a.wrapped(), o.wrapped()), a.ty))
                    }
                }
            }
            Expr::Array(_) => Err("arrays are only allowed as helper arguments".into()),
            Expr::Index(..) => Err("array access is not supported".into()),
            Expr::Name(name) => Err(format!("constant {name} is not available")),
        }
    }

    fn binary(&mut self, op: &str, l: &Expr, r: &Expr) -> R {
        if op == "??" {
            let a = self.expr(l)?;
            let b = self.expr(r)?;
            return Ok(Out::op(format!("{} if {} is defined and {} is not none else {}", a.wrapped(), a.wrapped(), a.wrapped(), b.wrapped()), a.ty));
        }
        if matches!(op, "&&" | "and" | "||" | "or") {
            let a = self.truth(l)?;
            let b = self.truth(r)?;
            let jinja = if matches!(op, "&&" | "and") { "and" } else { "or" };
            return Ok(Out::op(format!("({a}) {jinja} ({b})"), Ty::Leaf(Kind::Bool)));
        }
        let a = self.expr(l)?;
        let b = self.expr(r)?;
        let (jinja, ty) = match op {
            "." => ("~", Ty::Leaf(Kind::Str)),
            "==" | "===" => ("==", Ty::Leaf(Kind::Bool)),
            "!=" | "!==" | "<>" => ("!=", Ty::Leaf(Kind::Bool)),
            "<" | ">" | "<=" | ">=" => (op, Ty::Leaf(Kind::Bool)),
            "+" | "-" | "*" | "/" | "%" => (op, a.ty.clone()),
            other => return Err(format!("operator {other} is not supported")),
        };
        let (left, right) = loose(op, &a, &b);
        Ok(Out::op(format!("{left} {jinja} {right}"), ty))
    }

    fn method(&mut self, base: &Expr, name: &str, args: &[Expr]) -> R {
        let b = self.expr(base)?;
        match (b.ty.base(), name) {
            (Ty::Leaf(Kind::Time), "format") => {
                let [Expr::Str(format)] = args else { return Err("->format() needs a literal format".into()) };
                let pattern = strftime(format).ok_or_else(|| format!("date format `{format}` is not supported"))?;
                Ok(Out::op(format!("{}|date({}, tz=app_tz())", b.wrapped(), string(&pattern)), Ty::Leaf(Kind::Str)))
            }
            (Ty::Leaf(Kind::Time), "diffForHumans") => Ok(Out::op(format!("{}|for_humans", b.wrapped()), Ty::Leaf(Kind::Str))),
            (Ty::List(_), "count") => Ok(Out::op(format!("{}|length", b.wrapped()), Ty::Leaf(Kind::Int))),
            (Ty::List(_), "isEmpty") => Ok(Out::op(format!("{}|length == 0", b.wrapped()), Ty::Leaf(Kind::Bool))),
            (Ty::List(_), "isNotEmpty") => Ok(Out::op(format!("{}|length > 0", b.wrapped()), Ty::Leaf(Kind::Bool))),
            _ => Err(format!("->{name}() is not available in stored templates")),
        }
    }

    fn literal(&self, args: &[Expr], i: usize, what: &str) -> Result<String, String> {
        match args.get(i) {
            Some(Expr::Str(s)) => Ok(s.clone()),
            _ => Err(format!("{what} must be a string literal")),
        }
    }

    fn call(&mut self, name: &str, args: &[Expr]) -> R {
        match name {
            "__" | "trans" => {
                let key = self.literal(args, 0, "the translation key")?;
                let mut call = vec![string(&key)];
                if let Some(Expr::Array(items)) = args.get(1) {
                    for (k, v) in items {
                        let Some(Expr::Str(k)) = k else { return Err("translation replacements need string keys".into()) };
                        call.push(format!("{k}={}", self.expr(v)?.code));
                    }
                }
                Ok(Out::new(format!("trans({})", call.join(", ")), Ty::Leaf(Kind::Str)))
            }
            "route" => {
                let route = self.literal(args, 0, "the route name")?;
                let mut call = vec![string(&route)];
                match args.get(1) {
                    None => {}
                    Some(Expr::Array(items)) => {
                        for (k, v) in items {
                            let Some(Expr::Str(k)) = k else { return Err("route parameters need string keys".into()) };
                            call.push(format!("{k}={}", self.route_param(v)?));
                        }
                    }
                    Some(other) => call.push(self.route_param(other)?),
                }
                Ok(Out::new(format!("named_route({})", call.join(", ")), Ty::Leaf(Kind::Str)))
            }
            "url" | "asset" => {
                let path = self.expr(args.first().ok_or("url() needs a path")?)?;
                Ok(Out::new(format!("url_to({})", path.code), Ty::Leaf(Kind::Str)))
            }
            "config" => {
                let key = self.literal(args, 0, "the config key")?;
                let read = match key.as_str() {
                    "app.name" => Out::new("app_name", Ty::Leaf(Kind::Str)),
                    "app.url" => Out::new("app_url", Ty::Leaf(Kind::Str)),
                    other => match other.strip_prefix("settings.") {
                        Some(setting) => self.expr(&Expr::Prop(Box::new(Expr::Var("settings".into())), setting.to_owned()))?,
                        None => return Err(format!("config('{other}') is not available")),
                    },
                };
                match args.get(1) {
                    Some(Expr::Null) | None => Ok(read),
                    Some(d) => {
                        let d = self.expr(d)?;
                        Ok(Out::op(format!("{} if {} is not none else {}", read.wrapped(), read.wrapped(), d.wrapped()), read.ty))
                    }
                }
            }
            "date" => {
                let format = self.literal(args, 0, "the date format")?;
                let pattern = strftime(&format).ok_or_else(|| format!("date format `{format}` is not supported"))?;
                Ok(Out::op(format!("now()|date({}, tz=app_tz())", string(&pattern)), Ty::Leaf(Kind::Str)))
            }
            "count" => {
                let v = self.expr(args.first().ok_or("count() needs a value")?)?;
                Ok(Out::op(format!("{}|length", v.wrapped()), Ty::Leaf(Kind::Int)))
            }
            "isset" => {
                let tests: Result<Vec<String>, String> = args.iter().map(|a| self.defined(a)).collect();
                Ok(Out::op(tests?.join(" and "), Ty::Leaf(Kind::Bool)))
            }
            "empty" => {
                let a = args.first().ok_or("empty() needs a value")?;
                let test = self.defined(a)?;
                let truth = self.truth(a)?;
                Ok(Out::op(format!("not ({test} and {truth})"), Ty::Leaf(Kind::Bool)))
            }
            "ucfirst" | "strtoupper" | "strtolower" | "trim" | "e" | "nl2br" => {
                let v = self.expr(args.first().ok_or_else(|| format!("{name}() needs a value"))?)?;
                let filter = match name {
                    "strtoupper" => "upper",
                    "strtolower" => "lower",
                    other => other,
                };
                Ok(Out::op(format!("{}|{filter}", v.wrapped()), Ty::Leaf(if name == "e" || name == "nl2br" { Kind::Html } else { Kind::Str })))
            }
            other => Err(format!("{other}() is not available in stored templates")),
        }
    }

    fn route_param(&mut self, e: &Expr) -> Result<String, String> {
        let v = self.expr(e)?;
        match v.ty.base() {
            Ty::Object(shape) if shape.fields.contains_key("id") => Ok(format!("{}.id", v.wrapped())),
            Ty::Object(_) => Err("this model has no id in the template context".into()),
            _ => Ok(v.code),
        }
    }

    fn static_call(&mut self, class: &str, name: &str, args: &[Expr]) -> R {
        let short = class.rsplit('\\').next().unwrap_or(class);
        match (short, name) {
            ("Str", "markdown") => {
                let v = self.expr(args.first().ok_or("Str::markdown() needs a value")?)?;
                let mut options = Vec::new();
                if let Some(Expr::Array(items)) = args.get(1) {
                    for (k, value) in items {
                        let (Some(Expr::Str(k)), value) = (k, value) else { return Err("markdown options need string keys".into()) };
                        options.push(format!("{k}={}", self.expr(value)?.code));
                    }
                }
                let options = if options.is_empty() { String::new() } else { format!("({})", options.join(", ")) };
                Ok(Out::op(format!("{}|markdown{options}", v.wrapped()), Ty::Leaf(Kind::Html)))
            }
            ("Storage", "url") => {
                let v = self.expr(args.first().ok_or("Storage::url() needs a path")?)?;
                Ok(Out::new(format!("storage_url({})", v.code), Ty::Leaf(Kind::Str)))
            }
            ("BladeCompiler", "render") => {
                let v = self.expr(args.first().ok_or("BladeCompiler::render() needs a template")?)?;
                if v.ty.base() != &Ty::Leaf(Kind::Template) {
                    return Err("BladeCompiler::render() only renders stored templates".into());
                }
                match args.get(1) {
                    None => {}
                    Some(Expr::Index(base, key))
                        if matches!(&**base, Expr::Call(f, a) if f == "get_defined_vars" && a.is_empty())
                            && matches!(&**key, Expr::Str(k) if k == "__data") => {}
                    Some(_) => return Err("BladeCompiler::render() takes the current data only".into()),
                }
                Ok(Out::new(v.code, Ty::Leaf(Kind::Html)))
            }
            _ => Err(format!("{short}::{name}() is not available in stored templates")),
        }
    }
}

fn loose(op: &str, a: &Out, b: &Out) -> (String, String) {
    if !matches!(op, "==" | "!=" | "<>") {
        return (a.wrapped(), b.wrapped());
    }
    let numeric = |o: &Out| matches!(o.ty.base(), Ty::Leaf(Kind::Int | Kind::Float));
    let numeric_literal = |o: &Out| o.ty == Ty::Lit && o.code.trim_matches('"').parse::<f64>().is_ok();
    match (numeric(a), numeric(b)) {
        (true, false) if numeric_literal(b) => (a.wrapped(), b.code.trim_matches('"').to_owned()),
        (false, true) if numeric_literal(a) => (a.code.trim_matches('"').to_owned(), b.wrapped()),
        _ => (a.wrapped(), b.wrapped()),
    }
}

pub fn strftime(php: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = php.chars();
    while let Some(c) = chars.next() {
        let spec = match c {
            '\\' => {
                let next = chars.next()?;
                if next == '%' { out.push_str("%%") } else { out.push(next) }
                continue;
            }
            'd' => "%d",
            'D' => "%a",
            'j' => "%-d",
            'l' => "%A",
            'N' => "%u",
            'w' => "%w",
            'F' => "%B",
            'm' => "%m",
            'M' => "%b",
            'n' => "%-m",
            'Y' => "%Y",
            'y' => "%y",
            'a' => "%P",
            'A' => "%p",
            'g' => "%-I",
            'G' => "%-H",
            'h' => "%I",
            'H' => "%H",
            'i' => "%M",
            's' => "%S",
            'T' => "%Z",
            'P' => "%:z",
            'O' => "%z",
            'U' => "%s",
            'c' => "%Y-%m-%dT%H:%M:%S%:z",
            c if c.is_ascii_alphabetic() => return None,
            '%' => "%%",
            c => {
                out.push(c);
                continue;
            }
        };
        out.push_str(spec);
    }
    Some(out)
}
