use std::collections::{BTreeMap, BTreeSet};

use super::super::ast::{self, Arg, Expr};
use super::super::lower::{Gap, Signature};
use super::super::schema::Schema;
use super::context::{Source, T, Tree, retarget};
use super::date::strftime;

pub type Sigs = BTreeMap<(String, String), (Signature, Option<String>)>;

pub struct Lowering {
    pub code: String,
    pub ty: super::super::ty::Ty,
    pub session: bool,
}

pub type Lowerer<'a> = &'a dyn Fn(&Expr, Option<(&str, &str)>) -> Result<Lowering, Gap>;

#[derive(Debug, Clone)]
pub struct Out {
    pub code: String,
    pub ty: T,
    pub atom: bool,
}

impl Out {
    pub fn new(code: impl Into<String>, ty: T) -> Out {
        Out { code: code.into(), ty, atom: true }
    }

    pub(super) fn op(code: impl Into<String>, ty: T) -> Out {
        Out { code: code.into(), ty, atom: false }
    }

    pub fn wrapped(&self) -> String {
        if self.atom { self.code.clone() } else { format!("({})", self.code) }
    }
}

pub struct Env<'a> {
    pub schema: &'a Schema,
    pub sigs: &'a Sigs,
    pub tree: &'a mut Tree,
    pub scopes: Vec<BTreeMap<String, T>>,
    pub helpers: &'a mut BTreeSet<String>,
    pub mixed_vars: bool,
    pub facts: &'a Facts,
    pub sets: Option<Vec<String>>,
    pub mapped: usize,
    pub lowerer: Option<Lowerer<'a>>,
}

#[derive(Debug, Default)]
pub struct Facts {
    pub decimals: BTreeMap<(String, String), i64>,
    pub config: BTreeMap<String, String>,
    pub route_keys: BTreeMap<String, Expr>,
}

type R = Result<Out, Gap>;

pub fn parse(php: &str) -> Result<Expr, Gap> {
    let source = format!("<?php return ({php});");
    match ast::parse_return(&source) {
        Some(Expr::Unsupported(what)) => Err(Gap::Unsupported(format!("PHP {what} in `{php}`"))),
        Some(e) => Ok(e),
        None => Err(Gap::Unsupported(format!("unparsable PHP `{php}`"))),
    }
}

pub fn string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

impl Env<'_> {
    pub fn lookup(&mut self, name: &str) -> Option<T> {
        for scope in self.scopes.iter().rev() {
            if let Some(ty) = scope.get(name) {
                return Some(ty.clone());
            }
        }
        let id = *self.tree.roots.get(name)?;
        self.tree.used.insert(name.to_owned());
        Some(retarget(&self.tree.nodes[id].ty, id))
    }

    pub fn bind(&mut self, name: &str, ty: T) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_owned(), ty);
        }
    }

    pub fn php(&mut self, php: &str) -> R {
        let e = parse(php)?;
        self.top(&e)
    }

    pub fn var_name(name: &str) -> String {
        match name {
            "loop" => "loop".into(),
            "attributes" => "attrs".into(),
            other => crate::naming::snake(other),
        }
    }

    pub fn expr(&mut self, e: &Expr) -> R {
        match e {
            Expr::Var(name) => self.var(name),
            Expr::Str(s) => Ok(Out::new(string(s), T::Str)),
            Expr::Int(i) => Ok(Out::new(i.to_string(), T::Int)),
            Expr::Float(f) => Ok(Out::new(f.to_string(), T::Float)),
            Expr::Bool(b) => Ok(Out::new(if *b { "true" } else { "false" }, T::Bool)),
            Expr::Null => Ok(Out::new("none", T::Opt(Box::new(T::Mixed)))),
            Expr::Interp(parts) => {
                let mut pieces = Vec::new();
                for part in parts {
                    match part {
                        ast::Part::Text(t) => pieces.push(string(t)),
                        ast::Part::Expr(e) => pieces.push(self.expr(e)?.wrapped()),
                    }
                }
                Ok(Out::op(pieces.join(" ~ "), T::Str))
            }
            Expr::Array(items) => self.array(items),
            Expr::Prop(recv, name, _) => self.prop(recv, name),
            Expr::Method(recv, name, args) => self.method(recv, name, args),
            Expr::Call(name, args) => self.call(name, args),
            Expr::Static(class, name, args) => self.static_call(class, name, args),
            Expr::Binary(op, l, r) => self.binary(op, l, r),
            Expr::Unary(op, inner) => {
                let v = self.expr(inner)?;
                match op.as_str() {
                    "!" => {
                        let v = self.condition(inner)?;
                        Ok(Out::op(format!("not {}", v.wrapped()), T::Bool))
                    }
                    "-" => Ok(Out::op(format!("-{}", v.wrapped()), v.ty)),
                    other => Err(Gap::Unsupported(format!("unary {other}"))),
                }
            }
            Expr::Ternary(cond, then, otherwise) => {
                let c = self.condition(cond)?;
                let o = self.expr(otherwise)?;
                match then {
                    Some(t) => {
                        let t = self.expr(t)?;
                        let ty = if t.ty == o.ty { t.ty.clone() } else { T::Mixed };
                        Ok(Out::op(format!("{} if {} else {}", t.wrapped(), c.wrapped(), o.wrapped()), ty))
                    }
                    None => {
                        let a = self.expr(cond)?;
                        Ok(Out::op(format!("{} or {}", a.wrapped(), o.wrapped()), a.ty))
                    }
                }
            }
            Expr::Index(base, Some(key)) if matches!(&**base, Expr::Method(_, name, args) if name == "firstWhere" && args.len() == 2) => {
                let Expr::Method(list, _, args) = &**base else { unreachable!() };
                let found = self.first_where(list, args)?;
                let k = self.expr(key)?;
                let ty = match found.ty.base() {
                    T::Map(inner) => T::Opt(inner.clone()),
                    _ => T::Mixed,
                };
                Ok(Out::new(format!("({}|map(attribute={})|first)", found.code, k.code), ty))
            }
            Expr::Index(base, Some(key)) => {
                let b = self.expr(base)?;
                let k = self.expr(key)?;
                if b.ty == T::Attrs {
                    return Ok(Out::new(format!("{}.get({})", b.wrapped(), k.code), T::Mixed));
                }
                let ty = match b.ty.base() {
                    T::List(inner) | T::Map(inner) => (**inner).clone(),
                    _ => T::Mixed,
                };
                Ok(Out::new(format!("{}[{}]", b.wrapped(), k.code), ty))
            }
            Expr::Cast(kind, inner) => {
                let v = self.expr(inner)?;
                match kind.trim_matches(|c| c == '(' || c == ')').trim() {
                    "string" => Ok(Out::op(format!("{}|string", v.wrapped()), T::Str)),
                    "int" | "integer" => Ok(Out::op(format!("{}|int", v.wrapped()), T::Int)),
                    "bool" | "boolean" => Ok(Out::op(format!("{} is true", v.wrapped()), T::Bool)),
                    other => Err(Gap::Unsupported(format!("({other}) cast"))),
                }
            }
            Expr::ClassConst(class, name) => {
                let short = class.rsplit('\\').next().unwrap_or(class);
                match self.schema.model(short).and_then(|m| m.consts.get(name)) {
                    Some((_, value)) => Ok(Out::new(string(value.trim_matches('"')), T::Str)),
                    None => Err(Gap::Unbound(format!("{short}::{name}"))),
                }
            }
            other => Err(Gap::Unsupported(format!("PHP expression {}", kind(other)))),
        }
    }

    pub fn top(&mut self, e: &Expr) -> R {
        match self.expr(e) {
            Ok(v) => Ok(v),
            Err(gap) => match self.lowered(e) {
                Some(Ok(v)) => Ok(v),
                _ => Err(gap),
            },
        }
    }

    fn lowered(&mut self, e: &Expr) -> Option<R> {
        let lowerer = self.lowerer?;
        let mut vars = BTreeSet::new();
        free_vars(e, &mut vars);
        let mut bound = Vec::new();
        for var in &vars {
            let jinja = Self::var_name(var);
            if let Some(ty) = self.scopes.iter().rev().find_map(|s| s.get(&jinja)) {
                bound.push((var.clone(), jinja, ty.clone()));
            }
        }
        let (lowered, parent, prefix) = match bound.as_slice() {
            [] => (lowerer(e, None), None, String::new()),
            [(var, jinja, T::Model(model, node))] => (lowerer(e, Some((var, model))), Some(*node), format!("{jinja}.")),
            _ => return None,
        };
        let lowered = match lowered {
            Ok(l) => l,
            Err(gap) => return Some(Err(gap)),
        };
        let records = match (&lowered.ty, parent) {
            (super::super::ty::Ty::Models(model), None) => Some(T::List(Box::new(T::Model(model.clone(), 0)))),
            _ => None,
        };
        let ty = match records {
            Some(list) => list,
            None => T::from_ty(&lowered.ty)?,
        };
        self.mapped += 1;
        let key = format!("computed_{}", self.mapped);
        let id = self.tree.add(parent, &key, Source::Lowered(lowered.code, lowered.session), ty.clone());
        let ty = retarget(&ty, id);
        if parent.is_none() {
            self.tree.used.insert(key.clone());
        }
        Some(Ok(Out::new(format!("{prefix}{key}"), ty)))
    }

    pub fn condition(&mut self, e: &Expr) -> R {
        let v = self.top(e)?;
        Ok(match v.ty.base() {
            T::Str | T::Mixed => Out::op(format!("{} and {} != \"0\"", v.wrapped(), v.wrapped()), T::Bool),
            _ => v,
        })
    }

    fn var(&mut self, name: &str) -> R {
        let jinja = Self::var_name(name);
        match self.lookup(&jinja) {
            Some(ty) => Ok(Out::new(jinja, ty)),
            None if self.mixed_vars => Ok(Out::new(jinja, T::Mixed)),
            None => Err(Gap::Untyped(format!("${name}"))),
        }
    }

    fn array(&mut self, items: &[(Option<Expr>, Expr)]) -> R {
        if items.iter().all(|(k, _)| k.is_none()) {
            let mut values = Vec::new();
            let mut ty = None;
            for (_, v) in items {
                let v = self.expr(v)?;
                ty = Some(match ty {
                    None => v.ty.clone(),
                    Some(t) if t == v.ty => t,
                    Some(_) => T::Mixed,
                });
                values.push(v.code);
            }
            return Ok(Out::new(format!("[{}]", values.join(", ")), T::List(Box::new(ty.unwrap_or(T::Mixed)))));
        }
        let mut pairs = Vec::new();
        for (k, v) in items {
            let key = match k {
                Some(k) => self.expr(k)?.code,
                None => return Err(Gap::Unsupported("array mixing keyed and positional items".into())),
            };
            pairs.push(format!("{key}: {}", self.expr(v)?.code));
        }
        Ok(Out::new(format!("{{{}}}", pairs.join(", ")), T::Map(Box::new(T::Mixed))))
    }

    fn prop(&mut self, recv: &Expr, name: &str) -> R {
        let base = self.expr(recv)?;
        match base.ty.base().clone() {
            T::Model(model, node) => self.model_prop(&base, &model, node, name),
            T::Loop => {
                let (field, ty) = match name {
                    "index" => ("index0", T::Int),
                    "iteration" => ("index", T::Int),
                    "remaining" => ("revindex0", T::Int),
                    "count" => ("length", T::Int),
                    "first" => ("first", T::Bool),
                    "last" => ("last", T::Bool),
                    "even" => return Ok(Out::op(format!("{}.index is even", base.code), T::Bool)),
                    "odd" => return Ok(Out::op(format!("{}.index is odd", base.code), T::Bool)),
                    other => return Err(Gap::Unsupported(format!("$loop->{other}"))),
                };
                Ok(Out::new(format!("{}.{field}", base.code), ty))
            }
            T::Mixed => Ok(Out::new(format!("{}.{}", base.wrapped(), crate::naming::snake(name)), T::Mixed)),
            other => Err(Gap::Untyped(format!("->{name} on {other:?}"))),
        }
    }

    fn model_prop(&mut self, base: &Out, model: &str, node: usize, name: &str) -> R {
        let info = self.schema.model(model).ok_or_else(|| Gap::Untyped(format!("model {model}")))?;
        let key = crate::naming::snake(name);
        let code = format!("{}.{key}", base.wrapped());
        let overridden = self.sigs.iter().any(|((m, _), (_, attr))| m == model && attr.as_deref() == Some(key.as_str()));
        if let Some((rust, ty)) = info.field(name).filter(|_| !overridden) {
            if let (super::super::ty::Ty::Decimal, Some(places)) = (ty.base(), self.facts.decimals.get(&(model.to_owned(), name.to_owned()))) {
                let t = if ty.is_opt() { T::Opt(Box::new(T::Str)) } else { T::Str };
                self.tree.add(Some(node), &key, Source::Decimal(rust, *places, ty.is_opt()), t.clone());
                return Ok(Out::new(code, t));
            }
            let t = T::from_ty(&ty).ok_or_else(|| Gap::Untyped(format!("{model}::{name} of type {ty}")))?;
            self.tree.add(Some(node), &key, Source::Field(rust, ty), t.clone());
            return Ok(Out::new(code, t));
        }
        if let Some(rel) = info.relation(name) {
            let element = T::Model(rel.related.clone(), 0);
            let ty = match rel.kind.as_str() {
                "BelongsTo" if !rel.nullable => element,
                "BelongsTo" | "HasOne" | "MorphOne" => T::Opt(Box::new(element)),
                "HasMany" | "BelongsToMany" | "MorphMany" | "HasManyThrough" => T::List(Box::new(element)),
                other => return Err(Gap::Unsupported(format!("{other} relation {model}::{name} in a view"))),
            };
            let id = self.tree.add(Some(node), &key, Source::Relation(rel.clone()), ty.clone());
            return Ok(Out::new(code, retarget(&ty, id)));
        }
        let accessor = self
            .sigs
            .iter()
            .find(|((m, _), (_, attr))| m == model && attr.as_deref() == Some(key.as_str()))
            .map(|(_, (sig, _))| sig.clone());
        if let Some(sig) = accessor {
            let ret = sig.ret.clone();
            let (t, display) = match T::from_ty(&ret) {
                Some(t) => (t, false),
                None => match ret.base() {
                    super::super::ty::Ty::Other(class) | super::super::ty::Ty::Model(class) if self.stringable(class) => (T::Str, true),
                    other => return Err(Gap::Untyped(format!("{model}::{name} returns {other}"))),
                },
            };
            self.tree.add(Some(node), &key, Source::Accessor(sig, display), t.clone());
            return Ok(Out::new(code, t));
        }
        if info.is_raw_relation(name) {
            return Err(Gap::Unsupported(format!("relation {model}::{name} has no laravel-rust field")));
        }
        Err(Gap::Pending(format!("{model}::{name} was not emitted")))
    }

    fn relation_query(&mut self, recv: &Expr, terminal: &str, args: &[Arg]) -> Result<Option<Out>, Gap> {
        if !matches!(terminal, "count" | "exists" | "first" | "get") || !args.is_empty() {
            return Ok(None);
        }
        let mut calls = Vec::new();
        let mut cursor = recv;
        while let Expr::Method(inner, name, args) = cursor {
            calls.push((name.as_str(), args.as_slice()));
            cursor = inner;
        }
        let Some((relation, [])) = calls.pop() else { return Ok(None) };
        let base = self.expr(cursor)?;
        let T::Model(model, node) = base.ty.base().clone() else { return Ok(None) };
        let Some(rel) = self.schema.model(&model).and_then(|m| m.relation(relation)) else { return Ok(None) };
        let related = self.schema.model(&rel.related).ok_or_else(|| Gap::Untyped(format!("model {}", rel.related)))?;
        let path = self.schema.path(&rel.related);
        let mut chain = String::new();
        let mut key = crate::naming::snake(relation);
        calls.reverse();
        for (name, args) in calls {
            let literal = |e: &Expr| match e {
                Expr::Str(s) => Some(string(s)),
                Expr::Int(i) => Some(i.to_string()),
                Expr::Bool(b) => Some(b.to_string()),
                _ => None,
            };
            let column = |e: Option<&Arg>| match e.map(|a| &a.value) {
                Some(Expr::Str(c)) => related.field(c).map(|(rust, _)| (c.clone(), rust)).ok_or_else(|| Gap::Unbound(format!("{}::${c}", rel.related))),
                _ => Err(Gap::Untyped(format!("->{name}() of a computed column"))),
            };
            match (name, args) {
                ("where", [c, v]) | ("where", [c, _, v]) => {
                    let (php, rust) = column(Some(c))?;
                    let op = match args {
                        [_, Arg { value: Expr::Str(op), .. }, _] => match op.as_str() {
                            "=" | "==" => "eq",
                            "!=" | "<>" => "ne",
                            ">" => "gt",
                            ">=" => "ge",
                            "<" => "lt",
                            "<=" => "le",
                            other => return Err(Gap::Unsupported(format!("where() operator {other} in a view"))),
                        },
                        [_, _] => "eq",
                        _ => return Err(Gap::Untyped("where() of a computed operator in a view".into())),
                    };
                    let value = literal(&v.value).ok_or_else(|| Gap::Untyped("where() of a computed value in a view".into()))?;
                    chain.push_str(&format!(".filter({path}::{rust}.{op}({value}))"));
                    key.push_str(&format!("_{}_{op}_{}", crate::naming::snake(&php), value.trim_matches('"').chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase()));
                }
                ("orderBy" | "orderByDesc" | "latest" | "oldest", _) => {
                    let (php, rust) = if matches!(name, "latest" | "oldest") && args.is_empty() { ("created_at".to_owned(), related.field("created_at").map(|(r, _)| r).unwrap_or_default()) } else { column(args.first())? };
                    let desc = matches!(name, "orderByDesc" | "latest") || matches!(args.get(1).map(|a| &a.value), Some(Expr::Str(d)) if d.eq_ignore_ascii_case("desc"));
                    chain.push_str(&format!(".order_by({path}::{rust}{})", if desc { ".desc()" } else { "" }));
                    key.push_str(&format!("_by_{}{}", crate::naming::snake(&php), if desc { "_desc" } else { "" }));
                }
                ("with", _) => {}
                (other, _) => return Err(Gap::Unsupported(format!("->{other}() on a relation query in a view"))),
            }
        }
        key.push_str(&format!("_{terminal}"));
        let element = T::Model(rel.related.clone(), 0);
        let ty = match terminal {
            "count" => T::Int,
            "exists" => T::Bool,
            "first" => T::Opt(Box::new(element)),
            _ => T::List(Box::new(element)),
        };
        let id = self.tree.add(Some(node), &key, Source::Query(rel.clone(), chain, terminal.to_owned()), ty.clone());
        Ok(Some(Out::new(format!("{}.{key}", base.wrapped()), retarget(&ty, id))))
    }

    fn stringable(&self, class: &str) -> bool {
        let short = class.rsplit("::").next().unwrap_or(class);
        self.sigs.contains_key(&(short.to_owned(), "stringValue".into()))
    }

    fn method(&mut self, recv: &Expr, name: &str, args: &[Arg]) -> R {
        if let (Expr::Call(f, fargs), true) = (recv, true)
            && f == "app"
            && fargs.is_empty()
            && name == "getLocale"
        {
            self.helpers.insert("locale".into());
            return Ok(Out::new("locale()", T::Str));
        }
        if let Some(out) = self.ambient_method(recv, name, args)? {
            return Ok(out);
        }
        if let Some(out) = self.relation_query(recv, name, args)? {
            return Ok(out);
        }
        let base = self.expr(recv)?;
        match (base.ty.base().clone(), name) {
            (T::Time | T::Date, "format") => {
                let format = self.literal_arg(args, 0, "date format")?;
                let pattern = strftime(&format).ok_or_else(|| Gap::Unsupported(format!("date format `{format}`")))?;
                let zone = if base.ty.base() == &T::Time { ", tz=app_tz()" } else { "" };
                Ok(Out::op(format!("{}|date({}{zone})", base.wrapped(), string(&pattern)), T::Str))
            }
            (T::Time | T::Date, "longAbsoluteDiffForHumans") if args.is_empty() => Ok(Out::op(format!("{}|absolute_for_humans", base.wrapped()), T::Str)),
            (T::Time, "diffForHumans") if args.is_empty() => Ok(Out::op(format!("{}|for_humans|carbon_relative", base.wrapped()), T::Str)),
            (T::Date, "diffForHumans") if args.is_empty() => Ok(Out::op(format!("{}|for_humans", base.wrapped()), T::Str)),
            (T::Time, "toDateString") => Ok(Out::op(format!("{}|date(\"%Y-%m-%d\", tz=app_tz())", base.wrapped()), T::Str)),
            (T::List(inner), "where") => {
                let T::Model(model, node) = inner.base().clone() else { return Err(Gap::Untyped("->where() on a list of values".into())) };
                let column = self.literal_arg(args, 0, "where() column")?;
                let field = self.model_prop(&Out::new("item", (*inner).clone()), &model, node, &column)?;
                let key = field.code.trim_start_matches("item.").to_owned();
                let test = match args.get(1).map(|a| &a.value) {
                    Some(Expr::Null) => format!("selectattr({}, \"none\")", string(&key)),
                    Some(other) => format!("selectattr({}, \"eq\", {})", string(&key), self.expr(other)?.wrapped()),
                    None => return Err(Gap::Unsupported("where() arity in a view".into())),
                };
                Ok(Out::new(format!("({}|{test}|list)", base.wrapped()), T::List(inner)))
            }
            (T::List(_), "values" | "toArray" | "all") if args.is_empty() => Ok(base),
            (T::List(_), "firstWhere") if args.len() == 2 => {
                let found = self.first_where(recv, args)?;
                Ok(Out::op(format!("{}|first", found.code), T::Opt(Box::new(found.ty.base().clone()))))
            }
            (T::List(inner), "map") => self.mapped(&base, &inner, args),
            (T::List(_), "count") => Ok(Out::op(format!("{}|length", base.wrapped()), T::Int)),
            (T::List(_), "isEmpty") => Ok(Out::op(format!("{}|length == 0", base.wrapped()), T::Bool)),
            (T::List(_), "isNotEmpty") => Ok(Out::op(format!("{}|length > 0", base.wrapped()), T::Bool)),
            (T::List(inner), "first") if args.is_empty() => Ok(Out::op(format!("{}|first", base.wrapped()), T::Opt(inner))),
            (T::Html, "isEmpty") => Ok(Out::op(format!("{} == \"\"", base.wrapped()), T::Bool)),
            (T::Html, "isNotEmpty") => Ok(Out::op(format!("{} != \"\"", base.wrapped()), T::Bool)),
            (T::Html, "toHtml") => Ok(base),
            (T::Attrs, method) => self.attributes(&base, method, args),
            (T::Model(model, node), method) if args.is_empty() && self.sigs.iter().any(|((m, k), (_, attr))| *m == model && attr.is_none() && (k == method || *k == crate::naming::snake(method))) => {
                let sig = self.sigs.iter().find(|((m, k), (_, attr))| *m == model && attr.is_none() && (k == method || *k == crate::naming::snake(method))).map(|(_, (sig, _))| sig.clone()).unwrap_or_else(|| unreachable!());
                let t = T::from_ty(&sig.ret).ok_or_else(|| Gap::Untyped(format!("{model}::{method}() returns {}", sig.ret)))?;
                let key = crate::naming::snake(method);
                self.tree.add(Some(node), &key, Source::Accessor(sig, false), t.clone());
                Ok(Out::new(format!("{}.{key}", base.wrapped()), t))
            }
            (T::Mixed, _) => Err(Gap::Untyped(format!("->{name}() on an untyped value"))),
            (other, _) => Err(Gap::Unsupported(format!("->{name}() on {other:?}"))),
        }
    }

    fn first_where(&mut self, list: &Expr, args: &[Arg]) -> R {
        let base = self.expr(list)?;
        let T::List(inner) = base.ty.base().clone() else { return Err(Gap::Untyped("->firstWhere() on a value that is not a list".into())) };
        let key = self.literal_arg(args, 0, "firstWhere() key")?;
        let value = self.expr(&args[1].value)?;
        Ok(Out::new(format!("{}|selectattr({}, \"eq\", {})", base.wrapped(), string(&key), value.wrapped()), *inner))
    }

    fn mapped(&mut self, base: &Out, inner: &T, args: &[Arg]) -> R {
        let [Arg { value: Expr::Closure(closure), .. }] = args else { return Err(Gap::Unsupported("->map() without a closure in a view".into())) };
        let ([param], ast::Body::Expr(body)) = (closure.params.as_slice(), &closure.body) else { return Err(Gap::Unsupported("->map() closure shape in a view".into())) };
        if self.sets.is_none() {
            return Err(Gap::Unsupported("->map() outside an echo or a component attribute".into()));
        }
        let var = Self::var_name(&param.name);
        self.scopes.push(BTreeMap::from([(var.clone(), inner.clone())]));
        let value = self.expr(body);
        self.scopes.pop();
        let value = value?;
        self.mapped += 1;
        let ns = format!("mapped_{}", self.mapped);
        let set = format!("{{% set {ns} = namespace(items=[]) %}}{{% for {var} in {} %}}{{% set {ns}.items = {ns}.items + [{}] %}}{{% endfor %}}", base.wrapped(), value.code);
        self.sets.get_or_insert_with(Vec::new).push(set);
        Ok(Out::new(format!("{ns}.items"), T::List(Box::new(value.ty))))
    }

    pub fn defined(&mut self, e: &Expr) -> Result<String, Gap> {
        let v = self.expr(e)?;
        let local = match e {
            Expr::Var(name) => {
                let jinja = Self::var_name(name);
                self.scopes.iter().any(|s| s.contains_key(&jinja)) || self.tree.roots.contains_key(&jinja)
            }
            Expr::Index(..) => false,
            _ => true,
        };
        Ok(if local && !self.mixed_vars {
            format!("{} is not none", v.wrapped())
        } else {
            format!("{} is defined and {} is not none", v.wrapped(), v.wrapped())
        })
    }

    fn binary(&mut self, op: &str, l: &Expr, r: &Expr) -> R {
        if op == "??" {
            let test = self.defined(l)?;
            let a = self.expr(l)?;
            let b = self.expr(r)?;
            let ty = if a.ty.base() == b.ty.base() { b.ty.clone() } else { T::Mixed };
            return Ok(Out::op(format!("{} if {test} else {}", a.wrapped(), b.wrapped()), ty));
        }
        let logical = matches!(op, "&&" | "and" | "||" | "or");
        let a = if logical { self.condition(l)? } else { self.expr(l)? };
        let b = if logical { self.condition(r)? } else { self.expr(r)? };
        let (jinja, ty) = match op {
            "." => ("~", T::Str),
            "&&" | "and" => ("and", T::Bool),
            "||" | "or" => ("or", T::Bool),
            "===" | "==" => ("==", T::Bool),
            "!==" | "!=" | "<>" => ("!=", T::Bool),
            "<" | ">" | "<=" | ">=" => (op, T::Bool),
            "+" | "-" | "*" | "%" => (op, if a.ty == T::Int && b.ty == T::Int { T::Int } else { T::Float }),
            "/" => ("/", T::Float),
            other => return Err(Gap::Unsupported(format!("operator {other}"))),
        };
        let numeric = |o: &Out| matches!(o.ty.base(), T::Int | T::Float);
        let literal = |o: &Out| o.ty == T::Str && o.code.starts_with('"') && o.code.trim_matches('"').parse::<f64>().is_ok();
        let (left, right) = match (jinja, numeric(&a), numeric(&b)) {
            ("==" | "!=", true, false) if literal(&b) && op != "===" && op != "!==" => (a.wrapped(), b.code.trim_matches('"').to_owned()),
            ("==" | "!=", false, true) if literal(&a) && op != "===" && op != "!==" => (a.code.trim_matches('"').to_owned(), b.wrapped()),
            _ => (a.wrapped(), b.wrapped()),
        };
        Ok(Out::op(format!("{left} {jinja} {right}"), ty))
    }
}

fn free_vars(e: &Expr, out: &mut BTreeSet<String>) {
    let stmt = super::super::ast::Stmt::Expr(e.clone());
    super::super::extensions::walk_exprs(std::slice::from_ref(&stmt), &mut |inner| {
        if let Expr::Var(v) = inner
            && v != "this"
        {
            out.insert(v.clone());
        }
    });
}

fn kind(e: &Expr) -> &'static str {
    match e {
        Expr::Closure(_) => "closure",
        Expr::New(..) => "new",
        Expr::Assign(..) | Expr::AssignOp(..) => "assignment",
        Expr::Match(..) => "match",
        Expr::Throw(_) => "throw",
        Expr::Name(_) => "constant",
        Expr::Unsupported(_) => "unsupported",
        _ => "expression",
    }
}
