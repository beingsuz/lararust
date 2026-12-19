use std::collections::{BTreeMap, BTreeSet};

use crate::native::ast::{Arg, Expr, Method, Stmt};
use crate::native::lower::Gap;
use crate::native::schema::Schema;
use crate::native::ty::Ty;
use super::shape::{
    infer_return, assigned_value, assigns, ends_in_return, indent, is_config, is_this, mentions, negate, paren_or, short_expr, truthy,
    validated_fields, walk_stmt,
};
use crate::naming::{ident, rust_string};

pub(super) type Lowered<T> = Result<T, Gap>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Middleware,
    Action,
    Component,
}

#[derive(Clone, Debug)]
pub(super) struct Val {
    pub(super) code: String,
    pub(super) ty: Ty,
}

impl Val {
    pub(super) fn new(code: impl Into<String>, ty: Ty) -> Self {
        Val { code: code.into(), ty }
    }
}

pub struct Unit<'a> {
    pub class: &'a str,
    pub uses: &'a [(String, String)],
    pub kind: Kind,
    pub method: &'a Method,
    pub props: &'a [(String, Option<String>, Option<Expr>)],
    pub helpers: &'a BTreeMap<String, String>,
    pub owned_request: bool,
}

pub struct Env<'a> {
    pub schema: &'a Schema,
    pub lang: &'a BTreeMap<String, String>,
    pub model_methods: &'a BTreeMap<String, BTreeSet<String>>,
    pub stored: &'a BTreeMap<String, Vec<(String, Ty)>>,
    pub events: &'a BTreeMap<String, (String, Vec<String>)>,
    pub actions: &'a BTreeMap<String, String>,
    pub lottery: bool,
    pub request_listeners: &'a BTreeMap<String, Vec<String>>,
}

pub struct Lowering {
    pub signature: String,
    pub param_kinds: Vec<&'static str>,
    pub body: Vec<String>,
    pub needs: BTreeSet<&'static str>,
    pub notes: Vec<String>,
}

pub struct Lower<'a> {
    pub(super) env: &'a Env<'a>,
    pub(super) unit: &'a Unit<'a>,
    pub(super) vars: BTreeMap<String, Val>,
    pub(super) throttles: Vec<(String, u32)>,
    pub(super) needs: BTreeSet<&'static str>,
    pub(super) notes: Vec<String>,
    pub(super) is_async: bool,
    pub(super) fallible: bool,
    returns: Ty,
    params: Vec<String>,
    pre: Vec<String>,
    pub(super) refs: BTreeSet<String>,
    preset: (bool, bool),
    param_kinds: Vec<&'static str>,
}

pub(super) const TRUTHY: &str = "|v| !v.is_empty() && v != \"0\"";
pub(super) const TRUTHY_FILTER: &str = "|v| !v.is_empty() && *v != \"0\"";

impl<'a> Lower<'a> {
    pub fn new(env: &'a Env<'a>, unit: &'a Unit<'a>) -> Self {
        Lower {
            env,
            unit,
            vars: BTreeMap::new(),
            throttles: Vec::new(),
            needs: BTreeSet::new(),
            notes: Vec::new(),
            is_async: false,
            fallible: false,
            returns: Ty::Unit,
            params: Vec::new(),
            pre: Vec::new(),
            refs: BTreeSet::new(),
            preset: (false, false),
            param_kinds: Vec::new(),
        }
    }

    pub fn run(self, name: &str, entry: bool) -> Lowered<Lowering> {
        let (env, unit) = (self.env, self.unit);
        let mut probe = Lower::new(env, unit);
        probe.lower(name, entry)?;
        let mut real = Lower::new(env, unit);
        real.preset = (probe.is_async, probe.fallible);
        real.lower(name, entry)
    }

    fn lower(&mut self, name: &str, entry: bool) -> Lowered<Lowering> {
        (self.is_async, self.fallible) = self.preset;
        self.is_async |= entry && self.unit.kind == Kind::Middleware;
        let method = self.unit.method;
        self.bind_params(entry)?;
        let mut stmts: &[Stmt] = &method.body;
        if self.unit.kind == Kind::Component {
            self.needs.insert("outcome");
            while let [Stmt::Expr(Expr::Method(this, call, _)), rest @ ..] = stmts
                && is_this(this)
                && matches!(call.as_str(), "captcha" | "validate")
            {
                self.notes.push(format!(
                    "{}::{} leaves $this->{call}() to the Livewire component, which runs it before calling {name}",
                    self.unit.class, method.name
                ));
                stmts = rest;
            }
        }
        let mut body = self.block(stmts, true)?;
        let tail = match (self.unit.kind, &self.returns) {
            (Kind::Component, _) if !ends_in_return(stmts) => Some("Ok(super::Outcome::Done)".to_owned()),
            (Kind::Component, _) => None,
            (_, Ty::Unit) if !ends_in_return(stmts) => Some(if self.fallible || self.is_async { "Ok(())".into() } else { String::new() }),
            _ => None,
        };
        if let Some(tail) = tail.filter(|t| !t.is_empty()) {
            body.push(tail);
        }
        let text = body.join("\n");
        if !entry && !text.contains("request") {
            self.params.retain(|p| !p.starts_with("request:"));
            self.param_kinds.retain(|k| *k != "implicit");
        }
        let ret = self.signature_return();
        let asyncness = if self.is_async { "async " } else { "" };
        let attr = if entry && self.unit.kind == Kind::Middleware { "#[laravel::http::middleware]\n" } else { "" };
        let vis = if entry { "pub " } else { "" };
        Ok(Lowering {
            signature: format!("{attr}{vis}{asyncness}fn {name}({}){ret}", self.params.join(", ")),
            param_kinds: std::mem::take(&mut self.param_kinds),
            body,
            needs: std::mem::take(&mut self.needs),
            notes: std::mem::take(&mut self.notes),
        })
    }

    fn signature_return(&self) -> String {
        let inner = match (self.unit.kind, &self.returns) {
            (Kind::Component, _) => "super::Outcome".to_owned(),
            (_, Ty::Unit) => "()".to_owned(),
            (_, Ty::Bool) => "bool".to_owned(),
            (_, Ty::Other(o)) if o == "Response" => "laravel::http::Response".to_owned(),
            (_, Ty::Other(o)) if o == "OptResponse" => "Option<laravel::http::Response>".to_owned(),
            (_, other) => format!("{other:?}"),
        };
        if self.fallible || self.is_async || self.unit.kind == Kind::Component {
            format!(" -> laravel::Result<{inner}>")
        } else if inner == "()" {
            String::new()
        } else {
            format!(" -> {inner}")
        }
    }

    fn bind_params(&mut self, entry: bool) -> Lowered<()> {
        let method = self.unit.method;
        self.returns = match method.returns.as_deref().map(|r| r.trim_start_matches('?')) {
            None if self.unit.kind == Kind::Middleware => infer_return(&method.body),
            Some("void") | None => Ty::Unit,
            Some("bool") => Ty::Bool,
            Some("Response") => Ty::Other("Response".into()),
            Some(other) => return Err(Gap::Unbound(format!("return type {other}"))),
        };
        let request_owned = entry && self.unit.kind == Kind::Middleware;
        let declared = method.params.iter().any(|p| p.name == "request");
        if request_owned {
            let mutability = if self.unit.owned_request { "mut " } else { "" };
            self.params.push(format!("{mutability}request: laravel::http::Request"));
        } else if entry || !declared {
            self.params.push("request: &laravel::http::Request".into());
            if !entry {
                self.param_kinds.push("implicit");
            }
        }
        self.vars.insert("request".into(), Val::new("request", Ty::Other(if request_owned { "OwnedRequest".into() } else { "Request".into() })));
        for param in &method.params {
            let written = param.ty.as_deref().map(|t| t.trim_start_matches('?')).unwrap_or_default();
            let resolved = self.resolve(written);
            let ty = resolved.as_str();
            let short = ty.rsplit('\\').next().unwrap_or(ty);
            self.param_kinds.push(match (short, param.name.as_str()) {
                ("Request" | "", "request") => "request",
                ("Session", _) => "session",
                ("string", _) => "str",
                ("bool", _) => "bool",
                ("User", _) => "user",
                _ => "other",
            });
            match (short, param.name.as_str()) {
                ("Request" | "", "request") if !entry => self.params.push("request: &laravel::http::Request".into()),
                ("Request" | "", "request") => {}
                ("Closure", "next") if entry && self.unit.kind == Kind::Middleware => {
                    self.params.push("next: laravel::http::Next".into());
                    self.vars.insert("next".into(), Val::new("next", Ty::Other("Next".into())));
                }
                (_, name) if self.env.actions.contains_key(ty) => {
                    self.vars.insert(name.to_owned(), Val::new(self.env.actions[ty].clone(), Ty::Other("Action".into())));
                }
                ("User", name) => {
                    self.refs.insert(ident(name));
                    self.params.push(format!("{}: &crate::models::User", ident(name)));
                    self.vars.insert(name.to_owned(), Val::new(ident(name), Ty::Model("User".into())));
                }
                ("bool", name) => {
                    self.params.push(format!("{}: bool", ident(name)));
                    self.vars.insert(name.to_owned(), Val::new(ident(name), Ty::Bool));
                }
                ("Session", name) => {
                    self.refs.insert(ident(name));
                    self.params.push(format!("{}: &laravel::session::Session", ident(name)));
                    self.vars.insert(name.to_owned(), Val::new(ident(name), Ty::Other("Session".into())));
                }
                ("string", name) => {
                    self.params.push(format!("{}: &str", ident(name)));
                    self.vars.insert(name.to_owned(), Val::new(ident(name), Ty::StrRef));
                }
                (other, name) => return Err(Gap::Untyped(format!("parameter ${name} of type {other}"))),
            }
        }
        if self.unit.kind == Kind::Component {
            for (prop, ty) in self.used_props()? {
                let rust = ident(&prop);
                self.params.push(format!("{rust}: {}", if ty == Ty::Bool { "bool" } else { "&str" }));
                self.vars.insert(format!("this.{prop}"), Val::new(rust, ty));
            }
        }
        Ok(())
    }

    fn used_props(&mut self) -> Lowered<Vec<(String, Ty)>> {
        let mut used = BTreeSet::new();
        for stmt in &self.unit.method.body {
            walk_stmt(stmt, &mut |e| {
                if let Expr::Prop(recv, name, _) = e
                    && is_this(recv)
                {
                    used.insert(name.clone());
                }
            });
        }
        let validated = validated_fields(&self.unit.method.body);
        let mut out = Vec::new();
        for name in used {
            let Some((_, ty, _)) = self.unit.props.iter().find(|(p, _, _)| *p == name) else {
                return Err(Gap::Unbound(format!("$this->{name}")));
            };
            let ty = match ty.as_deref() {
                Some("string") => Ty::StrRef,
                Some("bool") => Ty::Bool,
                None if validated.contains(&name) => {
                    self.notes.push(format!(
                        "{}::${name} is untyped in PHP; it is taken as &str, the input its own validate() rules accept",
                        self.unit.class
                    ));
                    Ty::StrRef
                }
                other => return Err(Gap::Untyped(format!("property ${name} of type {}", other.unwrap_or("mixed")))),
            };
            out.push((name, ty));
        }
        Ok(out)
    }

    fn block(&mut self, stmts: &[Stmt], top: bool) -> Lowered<Vec<String>> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < stmts.len() {
            if self.unit.kind == Kind::Component
                && let Stmt::Expr(Expr::Method(this, name, args)) = &stmts[i]
                && is_this(this)
                && name == "addError"
            {
                if !matches!(stmts.get(i + 1), Some(Stmt::Return(None))) {
                    return Err(Gap::Unsupported("addError without a return after it".into()));
                }
                let outcome = self.add_error(args)?;
                out.extend(std::mem::take(&mut self.pre));
                let last = top && i + 2 == stmts.len();
                out.push(if last { format!("Ok({outcome})") } else { format!("return Ok({outcome});") });
                i += 2;
                continue;
            }
            let rest = &stmts[i + 1..];
            let lines = self.stmt(&stmts[i], rest, top && i + 1 == stmts.len())?;
            out.extend(std::mem::take(&mut self.pre));
            out.extend(lines);
            i += 1;
        }
        Ok(out)
    }

    fn stmt(&mut self, stmt: &Stmt, rest: &[Stmt], last: bool) -> Lowered<Vec<String>> {
        match stmt {
            Stmt::Expr(Expr::Assign(target, value)) => self.assign(target, value, rest),
            Stmt::Expr(e) => {
                let v = self.expr(e)?;
                Ok(if v.code.is_empty() { Vec::new() } else { vec![format!("{};", v.code)] })
            }
            Stmt::Return(value) => self.ret(value.as_ref(), last),
            Stmt::If(arms, otherwise) => self.if_stmt(arms, otherwise.as_deref(), rest),
            Stmt::Unsupported(what) => Err(Gap::Unsupported(what.clone())),
            other => Err(Gap::Unsupported(format!("{other:?}").chars().take(40).collect())),
        }
    }

    fn ret(&mut self, value: Option<&Expr>, last: bool) -> Lowered<Vec<String>> {
        let kw = if last { "" } else { "return " };
        let semi = if last { "" } else { ";" };
        if self.unit.kind == Kind::Component {
            let outcome = match value {
                None => "super::Outcome::Done".to_owned(),
                Some(e) => self.outcome(e)?,
            };
            return Ok(vec![format!("{kw}Ok({outcome}){semi}")]);
        }
        let Some(value) = value else {
            return Ok(vec![format!("{kw}{}{semi}", if self.fallible || self.is_async { "Ok(())" } else { "" })]);
        };
        if self.unit.kind == Kind::Middleware
            && matches!(value, Expr::Unsupported(w) if w == "dynamic function call")
            && self.vars.contains_key("next")
        {
            return Ok(vec![format!("{kw}Ok(next.run(request).await){semi}")]);
        }
        if self.returns == Ty::Other("OptResponse".into()) {
            if matches!(value, Expr::Null) {
                return Ok(vec![format!("{kw}Ok(None){semi}")]);
            }
            let v = self.expr(value)?;
            let code = match &v.ty {
                Ty::Other(o) if o == "ResultResponse" => format!("{}.map(Some)", v.code),
                Ty::Other(o) if o == "Response" => format!("Ok(Some({}))", v.code),
                other => return Err(Gap::Untyped(format!("return of {other:?}"))),
            };
            return Ok(vec![format!("{kw}{code}{semi}")]);
        }
        let v = self.expr(value)?;
        let code = match &v.ty {
            Ty::Other(o) if o == "ResultResponse" => v.code,
            Ty::Other(o) if o == "Response" => {
                self.fallible = true;
                format!("Ok({})", v.code)
            }
            Ty::Bool if self.returns == Ty::Bool => v.code,
            other => return Err(Gap::Untyped(format!("return of {other:?}"))),
        };
        Ok(vec![format!("{kw}{code}{semi}")])
    }

    fn outcome(&mut self, e: &Expr) -> Lowered<String> {
        match e {
            Expr::Method(this, name, args) if is_this(this) && name == "redirect" => {
                let url = args.first().ok_or_else(|| Gap::Unsupported("redirect without a url".into()))?;
                let url = self.owned_string(&url.value)?;
                let navigate = match args.get(1) {
                    Some(arg) => self.cond(&arg.value)?,
                    None => "false".into(),
                };
                Ok(format!("super::Outcome::Redirect({url}, {navigate})"))
            }
            Expr::Method(this, name, args) if is_this(this) && name == "addError" => self.add_error(args),
            Expr::Call(name, args) if name == "redirect" && args.len() == 1 => {
                let url = self.url(&args[0].value)?;
                Ok(format!("super::Outcome::Redirect({url}, false)"))
            }
            other => Err(Gap::Unsupported(format!("component return {}", short_expr(other)))),
        }
    }

    pub(super) fn add_error(&mut self, args: &[Arg]) -> Lowered<String> {
        let [Arg { value: Expr::Str(field), .. }, message] = args else {
            return Err(Gap::Unsupported("addError without a literal field".into()));
        };
        let message = self.owned_string(&message.value)?;
        Ok(format!("super::Outcome::Error({}, {message})", rust_string(field)))
    }

    fn assign(&mut self, target: &Expr, value: &Expr, rest: &[Stmt]) -> Lowered<Vec<String>> {
        match target {
            Expr::Var(name) => {
                if let Expr::New(class, _) = value
                    && class.ends_with("TwoFactorAuth")
                {
                    self.vars.insert(name.clone(), Val::new("", Ty::Other("TwoFactorAuth".into())));
                    return Ok(Vec::new());
                }
                let local = ident(name);
                if let Some(existing) = self.vars.get(name).cloned() {
                    let v = self.expr_as(value, &existing.ty)?;
                    return Ok(vec![format!("{} = {};", existing.code, v.code)]);
                }
                let reassigned = rest.iter().any(|s| assigns(s, name));
                let mutability = if reassigned { "mut " } else { "" };
                if matches!(value, Expr::Null) {
                    let ty = rest.iter().find_map(|s| assigned_value(s, name)).ok_or_else(|| Gap::Untyped(format!("${name} = null")))?;
                    let probe = self.expr(ty)?;
                    let ty = match probe.ty {
                        Ty::Opt(_) => probe.ty,
                        other => Ty::Opt(Box::new(other)),
                    };
                    self.vars.insert(name.clone(), Val::new(local.clone(), ty));
                    return Ok(vec![format!("let {mutability}{local} = None;")]);
                }
                let v = self.expr(value)?;
                let ty = match v.ty {
                    Ty::Other(ref o) if o == "SessionRef" => Ty::Other("Session".into()),
                    ref t => t.clone(),
                };
                let code = if ty == Ty::Other("Session".into()) && !v.code.ends_with(".clone()") { format!("{}.clone()", v.code) } else { v.code };
                self.vars.insert(name.clone(), Val::new(local.clone(), ty));
                Ok(vec![format!("let {mutability}{local} = {code};")])
            }
            Expr::Unsupported(what) if what == "list literal" => {
                if is_config(value, "session.lottery") && self.env.lottery {
                    self.vars.insert("@lottery".into(), Val::new("", Ty::Other("Lottery".into())));
                    return Ok(Vec::new());
                }
                Err(Gap::Unsupported("list destructuring".into()))
            }
            other => Err(Gap::Unsupported(format!("assignment to {}", short_expr(other)))),
        }
    }

    fn if_stmt(&mut self, arms: &[(Expr, Vec<Stmt>)], otherwise: Option<&[Stmt]>, rest: &[Stmt]) -> Lowered<Vec<String>> {
        if let [(Expr::Assign(target, value), body)] = arms
            && otherwise.is_none()
            && let Expr::Var(var) = &**target
        {
            let v = self.expr(value)?;
            let Ty::Opt(inner) = v.ty else { return Err(Gap::Untyped(format!("assignment in a condition of {:?}", v.ty))) };
            let local = ident(var);
            let mut out = std::mem::take(&mut self.pre);
            let saved = self.vars.clone();
            self.vars.insert(var.clone(), Val::new(local.clone(), *inner));
            let lines = self.block(body, false)?;
            self.vars = saved;
            out.push(format!("if let Some({local}) = {} {{", v.code));
            out.extend(lines.into_iter().map(indent));
            out.push("}".into());
            return Ok(out);
        }
        if let [(cond, body)] = arms
            && otherwise.is_none()
        {
            if let Some(lines) = self.narrowing_if(cond, body, rest)? {
                return Ok(lines);
            }
            if let Some(lines) = self.option_if(cond, body, rest)? {
                return Ok(lines);
            }
        }
        let mut out = Vec::new();
        for (i, (cond, body)) in arms.iter().enumerate() {
            let c = self.cond(cond)?;
            let pre = std::mem::take(&mut self.pre);
            if i > 0 && !pre.is_empty() {
                return Err(Gap::Unsupported("elseif with a hoisted check".into()));
            }
            out.extend(pre);
            let saved = self.vars.clone();
            let inner = self.block(body, false)?;
            self.vars = saved;
            let head = if i == 0 { format!("if {c} {{") } else { format!("}} else if {c} {{") };
            out.push(head);
            out.extend(inner.into_iter().map(indent));
        }
        if let Some(body) = otherwise {
            let saved = self.vars.clone();
            let inner = self.block(body, false)?;
            self.vars = saved;
            out.push("} else {".into());
            out.extend(inner.into_iter().map(indent));
        }
        out.push("}".into());
        Ok(out)
    }

    fn narrowing_if(&mut self, cond: &Expr, body: &[Stmt], rest: &[Stmt]) -> Lowered<Option<Vec<String>>> {
        let (var, extra) = match cond {
            Expr::Unary(op, inner) if op == "!" => match &**inner {
                Expr::Var(v) => (v.clone(), None),
                _ => return Ok(None),
            },
            Expr::Binary(op, left, right) if op == "||" => match &**left {
                Expr::Unary(op, inner) if op == "!" && matches!(&**inner, Expr::Var(_)) => {
                    let Expr::Var(v) = &**inner else { unreachable!() };
                    (v.clone(), Some(&**right))
                }
                _ => return Ok(None),
            },
            _ => return Ok(None),
        };
        let Some(Val { code, ty: Ty::Opt(inner) }) = self.vars.get(&var).cloned() else {
            return Ok(None);
        };
        if !ends_in_return(body) {
            return Ok(None);
        }
        let saved = self.vars.clone();
        let otherwise = self.block(body, false)?;
        self.vars = saved;
        self.vars.insert(var.clone(), Val::new(code.clone(), (*inner).clone()));
        let guard = match extra {
            Some(e) => {
                let c = self.cond(e)?;
                if !self.pre.is_empty() {
                    return Err(Gap::Unsupported("hoisted check inside a guard".into()));
                }
                format!(" if {}", negate(&c))
            }
            None => String::new(),
        };
        let used = rest.iter().any(|s| mentions(s, &var));
        let mut out = Vec::new();
        if used {
            out.push(format!("let {code} = match {code} {{"));
            out.push(format!("    Some({code}){guard} => {code},"));
        } else {
            out.push(format!("match {code} {{"));
            out.push(format!("    Some({code}){guard} => {{}}"));
        }
        out.push("    _ => {".into());
        out.extend(otherwise.into_iter().map(|l| format!("        {l}")));
        out.push("    }".into());
        out.push(if used { "};".into() } else { "}".into() });
        if !used {
            self.vars.insert(var, Val::new(code, Ty::Opt(inner)));
        }
        Ok(Some(out))
    }

    fn option_if(&mut self, cond: &Expr, body: &[Stmt], rest: &[Stmt]) -> Lowered<Option<Vec<String>>> {
        let Expr::Var(var) = cond else { return Ok(None) };
        let Some(Val { code, ty: Ty::Opt(inner) }) = self.vars.get(var).cloned() else {
            return Ok(None);
        };
        let later = rest.iter().any(|s| mentions(s, var));
        let saved = self.vars.clone();
        let (head, bound) = match *inner {
            Ty::Str | Ty::StrRef => (format!("if let Some({code}) = {code}.as_deref().filter({TRUTHY_FILTER}) {{"), Ty::StrRef),
            Ty::Model(_) if later => (format!("if let Some({code}) = &mut {code} {{"), (*inner).clone()),
            Ty::Model(_) => (format!("if let Some({code}) = {code} {{"), (*inner).clone()),
            _ => return Ok(None),
        };
        let is_ref = head.contains("&mut ");
        if is_ref {
            self.refs.insert(code.clone());
        }
        self.vars.insert(var.clone(), Val::new(code.clone(), bound));
        let lines = self.block(body, false)?;
        self.vars = saved;
        if is_ref {
            self.refs.remove(&code);
        }
        let mut out = vec![head];
        out.extend(lines.into_iter().map(indent));
        out.push("}".into());
        Ok(Some(out))
    }

    pub(super) fn cond(&mut self, e: &Expr) -> Lowered<String> {
        match e {
            Expr::Unary(op, inner) if op == "!" => {
                let c = self.cond(inner)?;
                Ok(negate(&c))
            }
            Expr::Binary(op, a, b) if op == "||" || op == "&&" => {
                let a = self.cond(a)?;
                let b = self.cond(b)?;
                Ok(format!("{} {op} {}", paren_or(&a, op), paren_or(&b, op)))
            }
            Expr::Static(class, name, args) if class == "RateLimiter" && name == "tooManyAttempts" => {
                let [key, max] = args.as_slice() else { return Err(Gap::Unsupported("tooManyAttempts arity".into())) };
                let Expr::Int(max) = max.value else { return Err(Gap::Untyped("tooManyAttempts limit".into())) };
                let key = self.string(&key.value)?;
                self.is_async = true;
                self.fallible = true;
                self.throttles.push((key.code.clone(), max as u32));
                let var = if self.throttles.len() == 1 { "throttle".to_owned() } else { format!("throttle_{}", self.throttles.len()) };
                self.pre.push(format!(
                    "let {var} = laravel::rate_limit::check(&{}, laravel::rate_limit::Limit::per_minute({max})).await?;",
                    key.code
                ));
                self.vars.insert(format!("@throttle:{}", key.code), Val::new(var.clone(), Ty::Other("Throttle".into())));
                Ok(format!("{var}.is_err()"))
            }
            _ => {
                let v = self.expr(e)?;
                truthy(v)
            }
        }
    }

    pub(super) fn session(&mut self) -> String {
        self.fallible = true;
        "request.session()?".into()
    }

    pub fn lottery(method: &Method) -> bool {
        matches!(
            method.body.as_slice(),
            [Stmt::Expr(Expr::Assign(l, v)), Stmt::Return(Some(Expr::Binary(op, a, b)))]
                if matches!(&**l, Expr::Unsupported(w) if w == "list literal")
                    && is_config(v, "session.lottery")
                    && op == "<="
                    && matches!(&**a, Expr::Call(f, args) if f == "random_int" && matches!(args.first(), Some(Arg { value: Expr::Int(1), .. })))
                    && matches!(&**b, Expr::Var(_))
        )
    }
}

pub(super) enum HelperKind {
    Sync(Ty),
    Async(Ty),
}
