use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::php::{self, Classes, is_this};
use crate::native::ast::{Arg, Body, Expr, Method, Stmt};
use crate::native::lower::Gap;
use crate::native::schema::Schema;
use crate::native::ty::Ty;
use crate::naming::{ident, rust_string, snake};

type Lowered<T> = Result<T, Gap>;

#[derive(Clone, Debug)]
struct Val {
    code: String,
    ty: Ty,
}

impl Val {
    fn new(code: impl Into<String>, ty: Ty) -> Val {
        Val { code: code.into(), ty }
    }
}

#[derive(Clone)]
pub struct Guard {
    pub module: String,
    pub function: String,
    pub name: String,
    pub attrs: Vec<(String, Ty)>,
    pub code: String,
    pub php_lines: usize,
}

impl Guard {
    pub fn attr(&self, key: &str) -> Option<&Ty> {
        self.attrs.iter().find(|(k, _)| k == key).map(|(_, t)| t)
    }

    pub fn call(&self) -> String {
        format!(
            "let api = match {}(&request).await? {{\n        Ok(api) => api,\n        Err(response) => return Ok(response),\n    }};",
            self.function
        )
    }
}

struct Lower<'a> {
    schema: &'a Schema,
    guard: Option<&'a Guard>,
    vars: BTreeMap<String, Val>,
    bound: Vec<(String, Val)>,
    writes: BTreeMap<String, Vec<(String, String)>>,
    attrs: Vec<(String, Val)>,
    mutated: Vec<String>,
    props: Vec<String>,
    lists: BTreeMap<String, Vec<(String, String)>>,
    uses: Vec<String>,
}

impl<'a> Lower<'a> {
    fn new(schema: &'a Schema, guard: Option<&'a Guard>) -> Self {
        Lower {
            schema,
            guard,
            vars: BTreeMap::new(),
            bound: Vec::new(),
            writes: BTreeMap::new(),
            attrs: Vec::new(),
            mutated: Vec::new(),
            props: Vec::new(),
            lists: BTreeMap::new(),
            uses: Vec::new(),
        }
    }

    fn key(e: &Expr) -> String {
        format!("{e:?}")
    }

    fn is_request(&self, e: &Expr) -> bool {
        match e {
            Expr::Var(v) => v == "request",
            Expr::Call(name, args) => name == "request" && args.is_empty(),
            Expr::Method(recv, name, args) => is_this(recv) && name == "instance" && args.is_empty(),
            _ => false,
        }
    }

    fn expr(&mut self, e: &Expr) -> Lowered<Val> {
        let key = Self::key(e);
        if let Some((_, v)) = self.bound.iter().find(|(k, _)| *k == key) {
            return Ok(v.clone());
        }
        match e {
            Expr::Str(s) => Ok(Val::new(rust_string(s), Ty::StrRef)),
            Expr::Int(i) => Ok(Val::new(i.to_string(), Ty::Int("i64"))),
            Expr::Bool(b) => Ok(Val::new(b.to_string(), Ty::Bool)),
            Expr::Var(v) => self.vars.get(v).cloned().ok_or_else(|| Gap::Untyped(format!("${v}"))),
            Expr::Call(name, args) if name == "now" && args.is_empty() => Ok(Val::new("laravel::now()", Ty::Zoned)),
            Expr::Call(name, args) if name == "hash" => match args.as_slice() {
                [Arg { value: Expr::Str(algo), .. }, value] if algo == "sha256" => {
                    let value = self.expr(&value.value)?;
                    self.uses.push("sha2::Digest as _".into());
                    Ok(Val::new(format!("hex::encode(sha2::Sha256::digest({}))", value.code), Ty::Str))
                }
                _ => Err(Gap::Unbound("hash() with an algorithm other than sha256".into())),
            },
            Expr::Call(name, args) if name == "in_array" => {
                let [needle, haystack] = args.as_slice() else {
                    return Err(Gap::Unsupported("in_array with a strict flag".into()));
                };
                let needle = self.expr(&needle.value)?;
                let haystack = self.expr(&haystack.value)?;
                match haystack.ty {
                    Ty::Opt(inner) if *inner == Ty::Json => {}
                    other => return Err(Gap::Untyped(format!("in_array over {other}"))),
                }
                let needle = match needle.ty {
                    Ty::Str => format!("&{}", needle.code),
                    _ => needle.code,
                };
                Ok(Val::new(
                    format!("crate::http::json_api::in_array({}, {needle})?", borrow(&haystack.code)),
                    Ty::Bool,
                ))
            }
            Expr::Method(recv, name, args) if self.is_request(recv) => match (name.as_str(), args.as_slice()) {
                ("bearerToken", []) => Ok(Val::new("request.bearer_token()", Ty::Opt(Box::new(Ty::StrRef)))),
                ("ip", []) => Ok(Val::new("request.ip().to_string()", Ty::Str)),
                (other, _) => Err(Gap::Unbound(format!("Request::{other}"))),
            },
            Expr::Method(recv, name, args)
                if name == "get" && matches!(&**recv, Expr::Prop(r, p, _) if p == "attributes" && self.is_request(r)) =>
            {
                let Some(Arg { value: Expr::Str(attr), .. }) = args.first() else {
                    return Err(Gap::Unsupported("request attribute with a computed name".into()));
                };
                let guard = self.guard.ok_or_else(|| Gap::Unbound(format!("request attribute {attr} without a middleware")))?;
                let ty = guard
                    .attr(attr)
                    .cloned()
                    .ok_or_else(|| Gap::Unbound(format!("request attribute {attr} is not set by {}", guard.name)))?;
                Ok(Val::new(format!("api.{}", ident(attr)), ty))
            }
            Expr::Prop(recv, prop, _) if is_this(recv) => {
                if !self.props.contains(prop) {
                    self.props.push(prop.clone());
                }
                Ok(Val::new(ident(prop), Ty::StrRef))
            }
            Expr::Prop(recv, prop, _) => {
                let base = self.expr(recv)?;
                let Ty::Model(model) = &base.ty else {
                    return Err(Gap::Untyped(format!("->{prop} on {}", base.ty)));
                };
                let info = self.schema.model(model).ok_or_else(|| Gap::Unbound(model.clone()))?;
                let (field, ty) = info.field(prop).ok_or_else(|| Gap::Unbound(format!("{model}::${prop}")))?;
                Ok(Val::new(format!("{}.{field}", base.code), ty))
            }
            Expr::Binary(op, a, b) if op == "." => {
                let mut parts = Vec::new();
                concat(e, &mut parts);
                let mut format = String::new();
                let mut args = Vec::new();
                for part in parts {
                    match part {
                        Expr::Str(s) => format.push_str(&s.replace('{', "{{").replace('}', "}}")),
                        other => {
                            let v = self.expr(other)?;
                            if !matches!(v.ty, Ty::Str | Ty::StrRef) {
                                return Err(Gap::Untyped(format!("concatenating {}", v.ty)));
                            }
                            if v.code.chars().all(|c| c.is_alphanumeric() || c == '_') {
                                let _ = write!(format, "{{{}}}", v.code);
                            } else {
                                format.push_str("{}");
                                args.push(v.code);
                            }
                        }
                    }
                }
                let _ = (a, b);
                let args: String = args.iter().map(|a| format!(", {a}")).collect();
                Ok(Val::new(format!("format!({}{args})", rust_string(&format)), Ty::Str))
            }
            Expr::Binary(op, a, b) if op == "||" || op == "&&" => {
                let a = self.cond(a)?;
                let b = self.cond(b)?;
                Ok(Val::new(format!("({a} {op} {b})"), Ty::Bool))
            }
            Expr::Binary(op, a, b) if op == "!==" || op == "===" => {
                let left = self.expr(a)?;
                let Expr::Str(text) = &**b else {
                    return Err(Gap::Unsupported("strict comparison with a non-literal".into()));
                };
                let cmp = if op == "!==" { "!=" } else { "==" };
                match left.ty {
                    Ty::Opt(inner) if matches!(*inner, Ty::Str) => {
                        Ok(Val::new(format!("{}.as_deref() {cmp} Some({})", left.code, rust_string(text)), Ty::Bool))
                    }
                    Ty::Str | Ty::StrRef => Ok(Val::new(format!("{} {cmp} {}", left.code, rust_string(text)), Ty::Bool)),
                    other => Err(Gap::Untyped(format!("strict comparison of {other} with a string"))),
                }
            }
            Expr::Unary(op, inner) if op == "!" => {
                let inner = self.cond(inner)?;
                Ok(Val::new(format!("!{inner}"), Ty::Bool))
            }
            Expr::Index(base, Some(index)) => {
                let Expr::ClassConst(owner, name) = &**base else {
                    return Err(Gap::Unsupported("array index on a non-constant".into()));
                };
                let table = self.lists.get(name).ok_or_else(|| Gap::Unbound(format!("{owner}::{name}")))?.clone();
                let index = self.expr(index)?;
                let _ = table;
                Ok(Val::new(
                    format!("{}.iter().find(|(key, _)| *key == {}).map(|(_, value)| *value)", name, index.code),
                    Ty::Opt(Box::new(Ty::StrRef)),
                ))
            }
            Expr::Binary(op, a, b) if op == "??" => {
                let a = self.expr(a)?;
                let b = self.expr(b)?;
                match a.ty {
                    Ty::Opt(inner) if *inner == b.ty => Ok(Val::new(format!("{}.unwrap_or({})", a.code, b.code), b.ty)),
                    other => Err(Gap::Untyped(format!("?? over {other}"))),
                }
            }
            other => Err(Gap::Unsupported(format!("{other:?}").chars().take(80).collect())),
        }
    }

    fn cond(&mut self, e: &Expr) -> Lowered<String> {
        let v = self.expr(e)?;
        match v.ty {
            Ty::Bool => Ok(v.code),
            Ty::Opt(inner) if *inner == Ty::Json => Ok(format!("crate::http::json_api::truthy(&{})", v.code)),
            other => Err(Gap::Untyped(format!("{other} as a condition"))),
        }
    }

    fn abort(e: &Expr) -> Option<String> {
        let Expr::Call(name, args) = e else { return None };
        if name != "abort" {
            return None;
        }
        match args.as_slice() {
            [Arg { value: Expr::Int(status), .. }, Arg { value: Expr::Str(message), .. }] => {
                Some(format!("laravel::abort_with({status}, {})", rust_string(message)))
            }
            [Arg { value: Expr::Int(status), .. }] => Some(format!("laravel::abort({status})")),
            _ => None,
        }
    }

    fn json_response(&mut self, e: &Expr) -> Lowered<String> {
        let (base, calls) = php::chain(e);
        match (base, calls.as_slice()) {
            (Expr::Call(response, none), [("json", [body, status])]) if response == "response" && none.is_empty() => {
                let (Expr::Array(items), Expr::Int(status)) = (&body.value, &status.value) else {
                    return Err(Gap::Unsupported("response()->json with a computed body".into()));
                };
                let mut fields = Vec::new();
                for (key, value) in items {
                    let (Some(Expr::Str(key)), Expr::Str(value)) = (key, value) else {
                        return Err(Gap::Unsupported("response()->json with a computed body".into()));
                    };
                    fields.push(format!("{}: {}", rust_string(key), rust_string(value)));
                }
                Ok(format!(
                    "crate::http::json_api::json_response({status}, serde_json::json!({{ {} }}))",
                    fields.join(", ")
                ))
            }
            _ => Err(Gap::Unsupported("early return of something other than response()->json".into())),
        }
    }

    fn query(&mut self, e: &Expr) -> Lowered<Val> {
        let (base, calls) = php::chain(e);
        let Expr::Static(class, first, first_args) = base else {
            return Err(Gap::Unsupported("query that does not start at a model".into()));
        };
        let model = php::short(class).to_owned();
        let info = self.schema.model(&model).filter(|m| m.is_model).ok_or_else(|| Gap::Unbound(class.clone()))?;
        let mut conditions = Vec::new();
        let mut steps: Vec<(&str, &[Arg])> = vec![(first.as_str(), first_args.as_slice())];
        steps.extend(calls);
        let mut tail = None;
        for (name, args) in steps {
            match (name, args) {
                ("where", [Arg { value: Expr::Str(column), .. }, value]) => {
                    let (field, ty) = info.field(column).ok_or_else(|| Gap::Unbound(format!("{model}::${column}")))?;
                    let value = self.expr(&value.value)?;
                    let _ = ty;
                    conditions.push(format!("{model}::{field}.eq({})", value.code));
                    let import = format!("crate::models::{model}");
                    if !self.uses.contains(&import) {
                        self.uses.push(import);
                    }
                }
                ("firstOr", [Arg { value: Expr::Closure(closure), .. }]) => {
                    let stmts = match &closure.body {
                        Body::Block(stmts) => stmts.clone(),
                        Body::Expr(e) => vec![Stmt::Expr((**e).clone())],
                    };
                    let [Stmt::Expr(call)] = stmts.as_slice() else {
                        return Err(Gap::Unsupported("firstOr callback that does more than abort".into()));
                    };
                    let abort = Self::abort(call).ok_or_else(|| Gap::Unsupported("firstOr callback that does more than abort".into()))?;
                    tail = Some(format!(".first()\n        .await?\n        .ok_or_else(|| {abort})?"));
                }
                (other, _) => return Err(Gap::Unbound(format!("Builder::{other}"))),
            }
        }
        let tail = tail.ok_or_else(|| Gap::Unsupported("query without a terminal call".into()))?;
        Ok(Val::new(
            format!("{model}::query()\n        .filter({})\n        {tail}", conditions.join(" & ")),
            Ty::Model(model),
        ))
    }

    fn stmts(&mut self, body: &[Stmt], out: &mut Vec<String>, ret: &mut Option<String>) -> Lowered<()> {
        for (i, stmt) in body.iter().enumerate() {
            let last = i + 1 == body.len();
            match stmt {
                Stmt::If(arms, None) if arms.len() == 1 => {
                    let (condition, then) = &arms[0];
                    if let (Expr::Unary(op, inner), [Stmt::Return(Some(response))]) = (condition, then.as_slice())
                        && op == "!"
                    {
                        let v = self.expr(inner)?;
                        if let Ty::Opt(ty) = v.ty {
                            let name = match &**inner {
                                Expr::Method(_, method, _) => snake(method),
                                _ => "value".into(),
                            };
                            let response = self.json_response(response)?;
                            out.push(format!("let Some({name}) = {} else {{\n        return Ok(Err({response}));\n    }};", v.code));
                            self.bound.push((Self::key(inner), Val::new(name, *ty)));
                            continue;
                        }
                    }
                    if let [Stmt::Expr(call)] = then.as_slice()
                        && let Some(abort) = Self::abort(call)
                    {
                        let condition = strip_parens(&self.cond(condition)?);
                        out.push(format!("if {condition} {{\n        return Err({abort});\n    }}"));
                        continue;
                    }
                    if let [Stmt::Expr(Expr::Assign(target, value))] = then.as_slice()
                        && let Expr::Index(list, None) = &**target
                        && let Expr::Var(list) = &**list
                    {
                        let condition = self.cond(condition)?;
                        let value = self.expr(value)?;
                        out.push(format!("if {condition} {{\n            {}.push({});\n        }}", ident(list), deref(&value)));
                        continue;
                    }
                    return Err(Gap::Unsupported("if statement shape".into()));
                }
                Stmt::Expr(Expr::Assign(target, value)) => match &**target {
                    Expr::Var(name) if matches!(&**value, Expr::Array(items) if items.is_empty()) => {
                        out.push(format!("let mut {} = Vec::new();", ident(name)));
                        self.vars.insert(name.clone(), Val::new(ident(name), Ty::List(Box::new(Ty::StrRef))));
                    }
                    Expr::Var(name) => {
                        let v = match &**value {
                            Expr::Method(..) if matches!(php::chain(value).0, Expr::Static(..)) => self.query(value)?,
                            _ => self.expr(value)?,
                        };
                        out.push(format!("let {} = {};", ident(name), v.code));
                        self.vars.insert(name.clone(), Val::new(ident(name), v.ty));
                    }
                    Expr::Prop(recv, prop, _) => {
                        let Expr::Var(var) = &**recv else {
                            return Err(Gap::Unsupported("property write on a non-variable".into()));
                        };
                        let base = self.expr(recv)?;
                        let Ty::Model(model) = &base.ty else {
                            return Err(Gap::Untyped(format!("->{prop} on {}", base.ty)));
                        };
                        let info = self.schema.model(model).ok_or_else(|| Gap::Unbound(model.clone()))?;
                        let (field, ty) = info.field(prop).ok_or_else(|| Gap::Unbound(format!("{model}::${prop}")))?;
                        let v = self.expr(value)?;
                        let code = match (&ty, &v.ty) {
                            (Ty::Opt(inner), Ty::Zoned) if **inner == Ty::Timestamp => format!("Some({}.timestamp())", v.code),
                            (Ty::Timestamp, Ty::Zoned) => format!("{}.timestamp()", v.code),
                            (a, b) if a == b => v.code,
                            (a, b) => return Err(Gap::Untyped(format!("assigning {b} to {a}"))),
                        };
                        self.writes.entry(var.clone()).or_default().push((field, code));
                    }
                    _ => return Err(Gap::Unsupported("assignment target".into())),
                },
                Stmt::Expr(Expr::Method(recv, name, args)) if args.is_empty() && (name == "saveQuietly" || name == "save") => {
                    let Expr::Var(var) = &**recv else {
                        return Err(Gap::Unsupported("save on a non-variable".into()));
                    };
                    let writes = self.writes.remove(var).unwrap_or_default();
                    if writes.is_empty() {
                        continue;
                    }
                    let fields: Vec<String> = writes.iter().map(|(f, c)| format!("{f}: {c}")).collect();
                    out.push(format!("laravel::model::update!({} {{ {} }}).await?;", ident(var), fields.join(", ")));
                    self.mutated.push(var.clone());
                }
                Stmt::Expr(Expr::Method(recv, name, args))
                    if name == "set" && matches!(&**recv, Expr::Prop(r, p, _) if p == "attributes" && self.is_request(r)) =>
                {
                    let [Arg { value: Expr::Str(key), .. }, value] = args.as_slice() else {
                        return Err(Gap::Unsupported("request attribute with a computed name".into()));
                    };
                    let v = self.expr(&value.value)?;
                    self.attrs.push((key.clone(), v));
                }
                Stmt::Foreach(subject, None, item, inner) => {
                    let list = self.expr(subject)?;
                    let element = match &list.ty {
                        Ty::List(inner) => (**inner).clone(),
                        other => return Err(Gap::Untyped(format!("foreach over {other}"))),
                    };
                    self.vars.insert(item.clone(), Val::new(format!("*{}", ident(item)), element));
                    let mut body = Vec::new();
                    self.stmts(inner, &mut body, &mut None)?;
                    out.push(format!(
                        "for {} in {} {{\n{}\n    }}",
                        ident(item),
                        list.code,
                        body.iter().map(|l| format!("        {l}")).collect::<Vec<_>>().join("\n")
                    ));
                }
                Stmt::Return(Some(Expr::Unsupported(kind))) if last && kind == "dynamic function call" => {
                    *ret = Some("next".into());
                }
                Stmt::Return(Some(value)) if last => {
                    let v = self.expr(value)?;
                    *ret = Some(v.code);
                }
                other => return Err(Gap::Unsupported(format!("{other:?}").chars().take(60).collect())),
            }
        }
        Ok(())
    }
}

fn strip_parens(code: &str) -> String {
    let Some(inner) = code.strip_prefix('(').and_then(|c| c.strip_suffix(')')) else {
        return code.to_owned();
    };
    let mut depth = 0i32;
    for c in inner.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return code.to_owned();
        }
    }
    inner.to_owned()
}

fn borrow(code: &str) -> String {
    if code.starts_with('&') { code.to_owned() } else { format!("&{code}") }
}

fn deref(v: &Val) -> String {
    v.code.clone()
}

fn concat<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
    match e {
        Expr::Binary(op, a, b) if op == "." => {
            concat(a, out);
            concat(b, out);
        }
        other => out.push(other),
    }
}

pub fn middleware(schema: &Schema, classes: &Classes, fqcn: &str) -> Lowered<Guard> {
    let (_, method) = classes.method(fqcn, "handle").ok_or_else(|| Gap::Unbound(format!("{fqcn}::handle")))?;
    let name = php::short(fqcn).to_owned();
    let function = snake(&name);
    let mut lower = Lower::new(schema, None);
    let mut out = Vec::new();
    let mut ret = None;
    lower.stmts(&method.body, &mut out, &mut ret)?;
    if ret.as_deref() != Some("next") {
        return Err(Gap::Unsupported(format!("{name}::handle does not end by passing the request on")));
    }
    let mut fields = Vec::new();
    let mut tail = Vec::new();
    let mut inits = Vec::new();
    let mut attrs = Vec::new();
    for (key, v) in &lower.attrs {
        let field = ident(key);
        let ty = match &v.ty {
            Ty::Model(m) => m.clone(),
            other => other.to_string(),
        };
        fields.push(format!("    pub {field}: {ty},"));
        attrs.push((key.clone(), v.ty.clone()));
        if v.code.chars().all(|c| c.is_alphanumeric() || c == '_') {
            inits.push(format!("{field}: {}", v.code));
        } else {
            tail.push(format!("let {field} = {}.clone();", v.code));
            inits.push(field);
        }
    }
    let mut body = out.join("\n    ");
    for var in &lower.mutated {
        body = body.replacen(&format!("let {} = ", ident(var)), &format!("let mut {} = ", ident(var)), 1);
    }
    let mut code = String::from("use laravel::prelude::*;\n");
    for u in lower.uses.iter().collect::<std::collections::BTreeSet<_>>() {
        let _ = writeln!(code, "use {u};");
    }
    let _ = write!(
        code,
        "\npub struct {name} {{\n{}\n}}\n\npub async fn {function}(request: &Request) -> laravel::Result<Result<{name}, Response>> {{\n    {body}\n{}    Ok(Ok({name} {{ {} }}))\n}}\n",
        fields.join("\n"),
        tail.iter().map(|t| format!("    {t}\n")).collect::<String>(),
        inits.join(", ")
    );
    Ok(Guard { module: function.clone(), function, name, attrs, code, php_lines: classes.lines(fqcn) })
}

pub struct Authorizer {
    pub module: String,
    pub props: Vec<String>,
    pub code: String,
    pub php_lines: usize,
}

pub fn authorizer(schema: &Schema, classes: &Classes, guard: &Guard, fqcn: &str) -> Lowered<Authorizer> {
    let chain = classes.chain(fqcn);
    let (owner, authorize) = classes.method(fqcn, "authorize").ok_or_else(|| Gap::Unbound(format!("{fqcn}::authorize")))?;
    if let Some((_, rules)) = classes.method(fqcn, "rules")
        && !matches!(rules.body.as_slice(), [Stmt::Return(Some(Expr::Array(items)))] if items.is_empty())
    {
        return Err(Gap::Unsupported(format!("{} declares validation rules", php::short(fqcn))));
    }
    let _ = chain;
    let module = snake(php::short(&owner));
    let mut code = String::new();
    let mut php_lines = 0;
    let mut props = Vec::new();
    let mut helpers = vec![("authorize".to_owned(), authorize)];
    let mut done = Vec::new();
    while let Some((name, method)) = helpers.pop() {
        if done.contains(&name) {
            continue;
        }
        let mut lower = Lower::new(schema, Some(guard));
        let mut params = vec!["api: &crate::http::middleware::".to_owned() + &guard.module + "::" + &guard.name];
        for p in &method.params {
            if p.ty.as_deref() != Some("string") {
                return Err(Gap::Untyped(format!("{name}(${})", p.name)));
            }
            lower.vars.insert(p.name.clone(), Val::new(ident(&p.name), Ty::StrRef));
            params.push(format!("{}: &str", ident(&p.name)));
        }
        let [Stmt::Return(Some(value))] = method.body.as_slice() else {
            return Err(Gap::Unsupported(format!("{name} is more than one return")));
        };
        let value = match value {
            Expr::Method(recv, callee, args) if is_this(recv) => {
                let (_, helper) = classes.method(fqcn, callee).ok_or_else(|| Gap::Unbound(format!("{fqcn}::{callee}")))?;
                helpers.push((callee.clone(), helper));
                let mut lowered = vec!["api".to_owned()];
                for arg in args {
                    let v = lower.expr(&arg.value)?;
                    lowered.push(if v.ty == Ty::Str { format!("&{}", v.code) } else { v.code });
                }
                Val::new(format!("{}({})?", snake(callee), lowered.join(", ")), Ty::Bool)
            }
            other => lower.expr(other)?,
        };
        if value.ty != Ty::Bool {
            return Err(Gap::Untyped(format!("{name} returns {}", value.ty)));
        }
        for prop in &lower.props {
            if !props.contains(prop) {
                props.push(prop.clone());
            }
            params.push(format!("{}: &str", ident(prop)));
        }
        let body = value.code.strip_suffix('?').map(str::to_owned).unwrap_or(format!("Ok({})", value.code));
        let vis = if name == "authorize" { "pub " } else { "" };
        let _ = write!(code, "\n    {vis}fn {}({}) -> laravel::Result<bool> {{\n        {body}\n    }}\n", snake(&name), params.join(", "));
        php_lines += method.lines;
        done.push(name);
    }
    let code = format!("pub mod {module} {{{code}}}\n");
    let php_lines = php_lines.max(classes.lines(&owner));
    Ok(Authorizer { module, props, code, php_lines })
}

pub struct Helper {
    pub name: String,
    pub code: String,
    pub php_lines: usize,
}

pub fn includes_helper(schema: &Schema, classes: &Classes, guard: &Guard, owner: &str, method: &Method) -> Lowered<Helper> {
    let mut lower = Lower::new(schema, Some(guard));
    let mut consts = String::new();
    collect_consts(&method.body, &mut |name| {
        if let Some(value) = classes.constant(owner, name)
            && let Some(map) = php::string_map(&value)
        {
            let rows: Vec<String> = map.iter().map(|(k, v)| format!("    ({}, {}),", rust_string(k), rust_string(v))).collect();
            let _ = writeln!(consts, "const {name}: &[(&str, &str)] = &[\n{}\n];\n", rows.join("\n"));
            lower.lists.insert(name.to_owned(), map);
        }
    });
    let [param] = method.params.as_slice() else {
        return Err(Gap::Unsupported(format!("{} takes more than one parameter", method.name)));
    };
    lower.vars.insert(param.name.clone(), Val::new(ident(&param.name), Ty::List(Box::new(Ty::StrRef))));
    let mut out = Vec::new();
    let mut ret = None;
    lower.stmts(&method.body, &mut out, &mut ret)?;
    let ret = ret.ok_or_else(|| Gap::Unsupported(format!("{} returns nothing", method.name)))?;
    let name = snake(&method.name);
    let code = format!(
        "{consts}pub fn {name}(api: &crate::http::middleware::{}::{}, {}: &[&'static str]) -> laravel::Result<Vec<&'static str>> {{\n    {}\n    Ok({ret})\n}}\n",
        guard.module,
        guard.name,
        ident(&param.name),
        out.join("\n    ")
    );
    Ok(Helper { name, code, php_lines: classes.lines(owner) })
}

fn collect_consts(body: &[Stmt], found: &mut dyn FnMut(&str)) {
    fn walk(e: &Expr, found: &mut dyn FnMut(&str)) {
        match e {
            Expr::ClassConst(owner, name) if owner == "self" || owner == "static" => found(name),
            Expr::Binary(_, a, b) | Expr::Assign(a, b) => {
                walk(a, found);
                walk(b, found);
            }
            Expr::Index(a, b) => {
                walk(a, found);
                if let Some(b) = b {
                    walk(b, found);
                }
            }
            Expr::Unary(_, a) => walk(a, found),
            Expr::Call(_, args) | Expr::Method(_, _, args) => args.iter().for_each(|a| walk(&a.value, found)),
            _ => {}
        }
    }
    for stmt in body {
        match stmt {
            Stmt::Expr(e) | Stmt::Return(Some(e)) => walk(e, found),
            Stmt::If(arms, otherwise) => {
                for (c, b) in arms {
                    walk(c, found);
                    collect_consts(b, found);
                }
                if let Some(b) = otherwise {
                    collect_consts(b, found);
                }
            }
            Stmt::Foreach(e, _, _, b) => {
                walk(e, found);
                collect_consts(b, found);
            }
            _ => {}
        }
    }
}
