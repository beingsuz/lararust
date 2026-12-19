use std::collections::{BTreeMap, BTreeSet};

use super::ast::{Arg, Body, Expr, Part, Stmt};
use super::bind::{self, Binding};
use super::schema::{ModelInfo, Rel, Schema};
use super::ty::Ty;
use crate::naming::{ident, rust_string, snake};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Gap {
    Unbound(String),
    Untyped(String),
    Unsupported(String),
    Pending(String),
    Hook(String),
}

impl Gap {
    pub fn category(&self) -> &'static str {
        match self {
            Gap::Unbound(_) => "unbound symbol",
            Gap::Untyped(_) => "untyped expression",
            Gap::Unsupported(_) => "unsupported construct",
            Gap::Pending(_) => "calls a skipped method",
            Gap::Hook(_) => "framework hook",
        }
    }

    pub fn detail(&self) -> &str {
        match self {
            Gap::Unbound(s) | Gap::Untyped(s) | Gap::Unsupported(s) | Gap::Pending(s) | Gap::Hook(s) => s,
        }
    }
}

pub(crate) type Lowered<T> = Result<T, Gap>;

pub const TRANSACTION: &str = "__transaction";
pub const ROLLED_BACK: &str = "__rolled_back";

pub(crate) trait Hook {
    fn method(&self, _cx: &mut Ctx<'_>, _recv: &Expr, _name: &str, _args: &[Arg]) -> Option<Lowered<V>> {
        None
    }

    fn static_call(&self, _cx: &mut Ctx<'_>, _class: &str, _name: &str, _args: &[Arg]) -> Option<Lowered<V>> {
        None
    }

    fn call(&self, _cx: &mut Ctx<'_>, _name: &str, _args: &[Arg]) -> Option<Lowered<V>> {
        None
    }

    fn class_const(&self, _cx: &mut Ctx<'_>, _class: &str, _name: &str) -> Option<Lowered<V>> {
        None
    }
}

#[derive(Debug, Clone)]
pub struct V {
    pub code: String,
    pub ty: Ty,
    pub atom: bool,
    pub place: bool,
}

impl V {
    pub(crate) fn new(code: impl Into<String>, ty: Ty) -> V {
        V { code: code.into(), ty, atom: true, place: false }
    }

    pub(crate) fn op(code: impl Into<String>, ty: Ty) -> V {
        V { code: code.into(), ty, atom: false, place: false }
    }

    pub(crate) fn place(code: impl Into<String>, ty: Ty) -> V {
        V { code: code.into(), ty, atom: true, place: true }
    }

    pub(crate) fn wrapped(&self) -> String {
        if self.atom { self.code.clone() } else { format!("({})", self.code) }
    }

    pub(crate) fn borrowed(&self) -> String {
        if self.place && !self.ty.is_copy() { format!("&{}", self.code) } else { self.code.clone() }
    }

    pub(crate) fn owned(&self) -> String {
        match &self.ty {
            Ty::StrRef => format!("{}.to_owned()", self.wrapped()),
            Ty::Opt(inner) if **inner == Ty::StrRef => format!("{}.map(str::to_owned)", self.wrapped()),
            ty if self.place && !ty.is_copy() => format!("{}.clone()", self.code),
            _ => self.code.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Signature {
    pub name: String,
    pub is_async: bool,
    pub receiver: Receiver,
    pub params: Vec<(String, Ty)>,
    pub php_params: Vec<String>,
    pub defaults: Vec<Option<Expr>>,
    pub owned: Vec<bool>,
    pub nonnull: Vec<bool>,
    pub ambient: bool,
    pub ambient_request: bool,
    pub ambient_session: bool,
    pub fallible: bool,
    pub ret: Ty,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Receiver {
    None,
    Ref,
    Mut,
}

#[derive(Debug, Clone)]
pub struct ParamInfo {
    pub php: String,
    pub rust: String,
    pub ty: Ty,
    pub refined: bool,
}

pub struct Ctx<'a> {
    pub schema: &'a Schema,
    pub model: &'a ModelInfo,
    pub signatures: &'a BTreeMap<String, Signature>,
    pub is_static: bool,
    pub is_async: bool,
    pub mut_self: bool,
    pub inferred: Vec<(String, Ty)>,
    pub resilient: bool,
    pub params: Vec<ParamInfo>,
    pub uses: BTreeSet<String>,
    pub notes: BTreeSet<String>,
    pub returns: Vec<Ty>,
    pub ret: Option<Ty>,
    pub hoisted: Vec<(String, String)>,
    pub constructing: bool,
    pub array_kinds: BTreeMap<String, &'static str>,
    pub probing: bool,
    pub ambient: bool,
    pub ambient_request: bool,
    pub ambient_session: bool,
    pub fallible: bool,
    pub(crate) hook: Option<&'a dyn Hook>,
    loops: usize,
    scopes: Vec<BTreeMap<String, V>>,
    narrowed: BTreeMap<String, V>,
    writes: Vec<(String, String)>,
    assigned: BTreeMap<String, usize>,
    written: BTreeMap<String, bool>,
    depth: usize,
    local_writes: BTreeMap<String, Vec<(String, String, usize)>>,
    local_reads: BTreeMap<(String, String), (V, usize)>,
    pub mut_locals: BTreeSet<String>,
    float_sums: BTreeSet<String>,
    pub owned_params: BTreeSet<String>,
    pub saved: BTreeSet<String>,
}

impl<'a> Ctx<'a> {
    pub fn new(
        schema: &'a Schema,
        model: &'a ModelInfo,
        signatures: &'a BTreeMap<String, Signature>,
        is_static: bool,
        params: Vec<ParamInfo>,
        ret: Option<Ty>,
        body: &[Stmt],
    ) -> Self {
        let mut assigned = BTreeMap::new();
        count_assignments(body, &mut assigned);
        let mut written = BTreeMap::new();
        count_writes(body, 0, &mut written);
        Ctx {
            schema,
            model,
            signatures,
            is_static,
            is_async: false,
            mut_self: false,
            inferred: Vec::new(),
            resilient: false,
            params,
            uses: BTreeSet::new(),
            notes: BTreeSet::new(),
            returns: Vec::new(),
            ret,
            hoisted: Vec::new(),
            constructing: false,
            array_kinds: array_kinds(body),
            probing: false,
            ambient: false,
            ambient_request: false,
            ambient_session: false,
            loops: 0,
            fallible: false,
            hook: None,
            scopes: vec![BTreeMap::new()],
            narrowed: BTreeMap::new(),
            writes: Vec::new(),
            assigned,
            written,
            depth: 0,
            local_writes: BTreeMap::new(),
            local_reads: BTreeMap::new(),
            mut_locals: BTreeSet::new(),
            float_sums: BTreeSet::new(),
            owned_params: BTreeSet::new(),
            saved: BTreeSet::new(),
        }
    }

    fn lookup(&self, name: &str) -> Option<V> {
        for scope in self.scopes.iter().rev() {
            if let Some(v) = scope.get(name) {
                return Some(v.clone());
            }
        }
        self.params
            .iter()
            .find(|p| p.php == name)
            .map(|p| V::place(p.rust.clone(), p.ty.clone()))
    }

    pub fn push_scope(&mut self) {
        self.scopes.push(BTreeMap::new());
    }

    pub fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    pub fn bind(&mut self, name: &str, v: V) {
        self.declare(name, v);
    }

    pub(crate) fn scoped<R>(&mut self, binds: Vec<(String, V)>, f: impl FnOnce(&mut Self) -> R) -> R {
        self.scopes.push(binds.into_iter().collect());
        let out = f(self);
        self.scopes.pop();
        out
    }

    fn declare(&mut self, name: &str, v: V) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_owned(), v);
        }
    }

    fn this(&self) -> Lowered<()> {
        if self.is_static {
            Err(Gap::Unsupported("$this in a static method".into()))
        } else {
            Ok(())
        }
    }

    fn model_named(&self, class: &str) -> Option<&'a ModelInfo> {
        match class {
            "self" | "static" => Some(self.model),
            other => {
                let other = other.trim_start_matches('\\');
                if let Some(key) = self.model.aliases.get(other).or_else(|| self.schema.by_fqcn.get(other)) {
                    return self.schema.model(key);
                }
                self.schema.model(other.rsplit('\\').next()?).filter(|m| m.is_model)
            }
        }
    }

    fn model_literal(&mut self, target: &ModelInfo, args: &[Arg]) -> Lowered<V> {
        let given: BTreeMap<String, &Expr> = match args {
            [] => BTreeMap::new(),
            [Arg { value: Expr::Array(items), .. }] => {
                let mut map = BTreeMap::new();
                for (k, v) in items {
                    let Some(Expr::Str(k)) = k else { return Err(Gap::Untyped("model attribute key".into())) };
                    map.insert(k.clone(), v);
                }
                map
            }
            _ => return Err(Gap::Untyped(format!("new {} with computed attributes", target.name))),
        };
        let mut fields = Vec::new();
        for (php, (rust, ty)) in &target.fields {
            let value = match given.get(php) {
                Some(v) => {
                    let v = self.expr(v, Some(ty))?;
                    let v = match (&v.ty, ty) {
                        (Ty::Opt(inner), t) if **inner == *t => {
                            let source = if v.place && !v.ty.is_copy() { format!("{}.clone()", v.code) } else { v.wrapped() };
                            V::new(format!("{source}.unwrap_or_default()"), t.clone())
                        }
                        _ => self.coerce(v, ty)?,
                    };
                    v.owned()
                }
                None => match ty {
                    Ty::Opt(_) => "None".into(),
                    Ty::Int(_) | Ty::Float | Ty::Bool | Ty::Str | Ty::Decimal => "Default::default()".into(),
                    other => return Err(Gap::Untyped(format!("unsaved {} needs `{php}` of {other}", target.name))),
                },
            };
            fields.push(format!("{rust}: {value}"));
        }
        for rel in target.relations.values() {
            fields.push(format!("{}: Default::default()", rel.field));
        }
        fields.push("__connection: Default::default()".into());
        self.notes.insert(format!("{}: new {} becomes an unsaved model value", self.model.name, target.name));
        let path = self.schema.path(&target.name);
        self.uses.insert(path);
        Ok(V::new(format!("{} {{ {} }}", target.name, fields.join(", ")), Ty::Model(target.name.clone())))
    }

    fn new_object(&mut self, class: &str, args: &[Arg]) -> Lowered<V> {
        let Some(target) = self.model_named(class) else {
            return Err(Gap::Unbound(format!("new {class}")));
        };
        if target.is_model {
            return self.model_literal(target, args);
        }
        let name = target.name.clone();
        let Some(sig) = self.other_signature(&name, "__construct")? else {
            return Err(Gap::Unbound(format!("new {name}: no constructor")));
        };
        let values = self.call_args(&sig, args)?;
        let path = self.schema.path(&name);
        self.uses.insert(path);
        self.call_on(&sig, values, &format!("{name}::"))
    }

    fn model_path(&mut self, model: &ModelInfo) -> String {
        if model.name == self.model.name {
            "Self".into()
        } else {
            self.uses.insert(self.schema.path(&model.name));
            model.name.clone()
        }
    }

    pub fn body(&mut self, stmts: &[Stmt]) -> Lowered<Vec<String>> {
        let mut out = Vec::new();
        if self.depth == 0 && self.model.is_model {
            out.extend(self.write_prelude()?);
        }
        self.learn_nulls(stmts);
        let last = stmts.len().saturating_sub(1);
        for (i, stmt) in stmts.iter().enumerate() {
            let tail = i == last && self.depth == 0;
            if let Some(guard) = self.guard(stmt, &stmts[i + 1..])? {
                out.push(guard);
                continue;
            }
            if let Some(widened) = self.widen_numeric(stmt, &stmts[i + 1..])? {
                out.push(widened);
                continue;
            }
            match self.stmt(stmt, tail) {
                Ok(lines) => out.extend(lines),
                Err(_) if self.resilient => {
                    for inner in probe_blocks(stmt) {
                        let _ = self.block(inner);
                    }
                }
                Err(gap) => return Err(gap),
            }
            if matches!(stmt, Stmt::Expr(Expr::Assign(_, value)) if matches!(**value, Expr::Null)) {
                self.learn_nulls(&stmts[i + 1..]);
            }
        }
        if self.depth > 0 {
            let written: Vec<String> = self.local_writes.values().flatten().filter(|(_, _, d)| *d == self.depth).map(|(_, l, _)| l.clone()).collect();
            super::cart::guards::dead_block_writes(&mut out, &written);
        }
        if self.depth == 0 {
            for (php, v) in self.scopes.first().into_iter().flat_map(|s| s.iter()) {
                let from = format!("let mut {} = None;", v.code);
                if matches!(&v.ty, Ty::Opt(inner) if **inner != Ty::Infer)
                    && stmts.iter().any(|s| matches!(s, Stmt::Expr(Expr::Assign(t, n)) if matches!(**n, Expr::Null) && matches!(&**t, Expr::Var(x) if x == php)))
                    && let Some(line) = out.iter_mut().find(|l| **l == from)
                {
                    *line = format!("let mut {}: {} = None;", v.code, v.ty);
                    if let Ty::Model(model) = v.ty.base()
                        && *model != self.model.name
                    {
                        self.uses.insert(self.schema.path(model));
                    }
                }
            }
            self.float_sums.clear();
            for name in std::mem::take(&mut self.mut_locals) {
                let narrowed = format!("let Some({name}) = {name} else");
                if let Some(line) = out.iter_mut().find(|l| l.contains(&narrowed)) {
                    *line = line.replacen(&narrowed, &format!("let Some(mut {name}) = {name} else"), 1);
                    continue;
                }
                let from = format!("let {name} = ");
                let guarded = format!("let Some({name}) = ");
                if let Some(line) = out.iter_mut().find(|l| l.trim_start().starts_with(&guarded)) {
                    *line = line.replacen(&guarded, &format!("let Some(mut {name}) = "), 1);
                } else if let Some(line) = out.iter_mut().find(|l| l.contains(&from)) {
                    *line = line.replacen(&from, &format!("let mut {name} = "), 1);
                }
            }
        }
        Ok(out)
    }

    fn stmt(&mut self, stmt: &Stmt, tail: bool) -> Lowered<Vec<String>> {
        match stmt {
            Stmt::Return(Some(Expr::Call(f, args))) if f == ROLLED_BACK && args.is_empty() => Ok(vec!["return Ok(None);".into()]),
            Stmt::Return(value) => self.ret_stmt(value.as_ref(), tail),
            Stmt::Expr(Expr::Call(f, args)) if f == TRANSACTION => self.manual_transaction(args),
            Stmt::Expr(Expr::Static(class, name, args)) if class.trim_start_matches('\\').rsplit('\\').next() == Some("DB") && name == "beginTransaction" && args.is_empty() => {
                self.is_async = true;
                self.fallible = true;
                Ok(vec!["let mut transaction = laravel::db::begin().await?;".into()])
            }
            Stmt::Expr(Expr::Assign(target, value)) => self.assign(target, value),
            Stmt::Expr(Expr::AssignOp(op, target, value)) => self.assign_op(op, target, value),
            Stmt::Expr(Expr::Method(recv, name, args))
                if matches!(&**recv, Expr::Var(v) if v == "this") && name == "save" && args.is_empty() =>
            {
                self.save().map(|s| vec![s])
            }
            Stmt::Expr(Expr::Method(recv, name, args)) if name == "refresh" && args.is_empty() && matches!(&**recv, Expr::Var(v) if v != "this") => {
                let Expr::Var(var) = &**recv else { unreachable!() };
                let owner = self.lookup(var).ok_or_else(|| Gap::Untyped(format!("${var}")))?;
                if !matches!(owner.ty, Ty::Model(_)) || self.params.iter().any(|p| p.php == *var) {
                    return Err(Gap::Unbound(format!("{}::refresh()", owner.ty)));
                }
                self.local_reads.retain(|(v, _), _| v != var);
                self.mut_locals.insert(owner.code.clone());
                self.is_async = true;
                Ok(vec![format!("{}.refresh().await?;", owner.code)])
            }
            Stmt::Expr(Expr::Method(recv, name, args)) if name == "save" && args.is_empty() && matches!(&**recv, Expr::Var(v) if v != "this") => {
                let Expr::Var(var) = &**recv else { unreachable!() };
                self.save_local(var).map(|s| vec![s])
            }
            Stmt::Expr(e) => {
                let v = self.expr(e, None)?;
                if let Ty::Query(_) = v.ty
                    && let Some(root) = chain_root(e)
                    && let Some(local) = self.lookup(root)
                    && matches!(local.ty, Ty::Query(_))
                    && !self.params.iter().any(|p| p.php == root)
                {
                    self.mut_locals.insert(local.code.clone());
                    return Ok(vec![format!("{} = {};", local.code, v.code)]);
                }
                Ok(vec![format!("{};", v.code)])
            }
            Stmt::If(arms, otherwise) => {
                if let Some(code) = self.assign_chain(arms, otherwise.as_deref())? {
                    return Ok(vec![code]);
                }
                self.if_stmt(arms, otherwise.as_deref())
            }
            Stmt::Try(body, catches) => self.try_stmt(body, catches, tail),
            Stmt::Foreach(subject, key, value, body) => {
                if let Some(key) = key {
                    let map = self.expr(subject, None)?;
                    if matches!(map.ty.base(), Ty::Json) {
                        let source = if map.ty.is_opt() { format!("{}.as_ref().and_then(|v| v.as_object())", map.wrapped()) } else { format!("{}.as_object()", map.wrapped()) };
                        let (kname, vname) = (ident(key), ident(value));
                        self.scopes.push(BTreeMap::new());
                        self.declare(key, V::place(kname.clone(), Ty::Str));
                        self.declare(value, V::place(vname.clone(), Ty::Json));
                        let block = self.block(body);
                        self.scopes.pop();
                        return Ok(vec![format!("for ({kname}, {vname}) in {source}.into_iter().flatten() {}", block?)]);
                    }
                    let Ty::Map(k, v) = map.ty.clone() else {
                        return Err(Gap::Untyped(format!("foreach with keys over {}", map.ty)));
                    };
                    let (kname, vname) = (ident(key), ident(value));
                    self.scopes.push(BTreeMap::new());
                    self.declare(key, V::place(kname.clone(), *k));
                    self.declare(value, V::place(vname.clone(), *v));
                    let block = self.block(body);
                    self.scopes.pop();
                    return Ok(vec![format!("for ({kname}, {vname}) in {}.iter() {}", map.wrapped(), block?)]);
                }
                let list = self.expr(subject, None)?;
                let item = ident(value);
                let (element, flatten) = match list.ty.clone() {
                    Ty::Models(model) => (Ty::Model(model), ""),
                    Ty::List(inner) => (*inner, ""),
                    Ty::Opt(inner) if matches!(*inner, Ty::Models(_)) => {
                        let Ty::Models(model) = *inner else { unreachable!() };
                        (Ty::Model(model), ".flatten()")
                    }
                    Ty::Opt(inner) if matches!(*inner, Ty::List(_)) => {
                        let Ty::List(element) = *inner else { unreachable!() };
                        (*element, ".flatten()")
                    }
                    other => return Err(Gap::Untyped(format!("foreach over {other}"))),
                };
                self.scopes.push(BTreeMap::new());
                self.declare(value, V::place(item.clone(), element));
                self.loops += 1;
                let block = self.block(body);
                self.loops -= 1;
                self.scopes.pop();
                Ok(vec![format!("for {item} in {}.iter(){flatten} {}", list.wrapped(), block?)])
            }
            Stmt::While(cond, body) => {
                if let Expr::Var(name) = cond
                    && let Some(local) = self.lookup(name)
                    && let Ty::Opt(inner) = local.ty.clone()
                    && matches!(*inner, Ty::Model(_))
                {
                    let current = format!("{name}Current");
                    let renamed = super::events::rename_reads(body, name, &current);
                    self.scopes.push(BTreeMap::new());
                    self.declare(&current, V::place(ident(&current), *inner));
                    let block = self.block(&renamed);
                    self.scopes.pop();
                    return Ok(vec![format!("while let Some({}) = {}.clone() {}", ident(&current), local.code, block?)]);
                }
                let c = self.expr(cond, Some(&Ty::Bool))?;
                let c = self.truthy(&c)?;
                let block = self.block(body)?;
                Ok(vec![format!("while {c} {block}")])
            }
            Stmt::Unsupported(kind) if kind == "break statement" && self.loops > 0 => Ok(vec!["break;".into()]),
            Stmt::Unsupported(kind) if kind == "continue statement" && self.loops > 0 => Ok(vec!["continue;".into()]),
            Stmt::Unsupported(kind) => Err(Gap::Unsupported(kind.clone())),
        }
    }

    fn ret_stmt(&mut self, value: Option<&Expr>, tail: bool) -> Lowered<Vec<String>> {
        if let Some(Expr::Method(recv, name, args)) = value
            && matches!(&**recv, Expr::Var(v) if v == "this")
            && name == "save"
            && args.is_empty()
        {
            let save = self.save()?;
            self.returns.push(Ty::Bool);
            return Ok(vec![save, self.wrap_return("true".into(), tail)]);
        }
        if matches!(value, Some(Expr::Array(items)) if items.is_empty()) && self.ret.is_none() {
            self.returns.push(Ty::Other("empty array".into()));
            return Ok(vec![self.wrap_return("Default::default()".into(), tail)]);
        }
        if matches!(value, Some(Expr::Null)) && self.ret.is_none() {
            self.returns.push(Ty::Opt(Box::new(Ty::Infer)));
            return Ok(vec![self.wrap_return("None".into(), tail)]);
        }
        let v = match value {
            Some(e) => self.expr(e, self.ret.clone().as_ref())?,
            None if self.constructing => V::new("this", Ty::Model(self.model.name.clone())),
            None => V::new("()", Ty::Unit),
        };
        let v = match self.ret.clone() {
            Some(ret) if !ret.is_opt() && v.ty == Ty::Opt(Box::new(ret.clone())) && !self.constructing => {
                self.fallible = true;
                V::new(
                    format!("{}.ok_or_else(|| laravel::Error::msg(\"return value must not be null\"))?", v.wrapped()),
                    ret,
                )
            }
            Some(ret) => self.coerce(v, &ret)?,
            None => v,
        };
        self.returns.push(v.ty.clone());
        let local = matches!(value, Some(Expr::Var(name)) if self.scopes.iter().any(|s| s.contains_key(name)) && !self.params.iter().any(|p| &p.php == name));
        let code = if local && v.ty != Ty::StrRef {
            v.code.clone()
        } else if self.ret.as_ref().is_some_and(|r| !r.is_copy()) || v.ty == Ty::StrRef {
            v.owned()
        } else {
            v.code.clone()
        };
        Ok(vec![self.wrap_return(code, tail)])
    }

    fn wrap_return(&self, code: String, tail: bool) -> String {
        let code = if self.is_async || self.fallible { format!("Ok({code})") } else { code };
        if tail { code } else { format!("return {code};") }
    }

    fn quietly<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let saved = (self.uses.clone(), self.is_async, self.fallible, self.hoisted.len(), self.ambient, self.ambient_request, self.ambient_session);
        let out = f(self);
        (self.uses, self.is_async, self.fallible) = (saved.0, saved.1, saved.2);
        (self.ambient, self.ambient_request, self.ambient_session) = (saved.4, saved.5, saved.6);
        self.hoisted.truncate(saved.3);
        out
    }

    fn learn_nulls(&mut self, stmts: &[Stmt]) {
        let pending: Vec<String> = self
            .scopes
            .iter()
            .flat_map(|s| s.iter())
            .filter(|(_, v)| matches!(&v.ty, Ty::Opt(inner) if **inner == Ty::Infer))
            .map(|(name, _)| name.clone())
            .collect();
        for name in pending {
            let found = self.quietly(|ctx| {
                let mut found = Vec::new();
                ctx.assigned_tys(stmts, &name, &mut found);
                found.into_iter().next()
            });
            if let Some(ty) = found.filter(|t| !t.to_string().contains('_')) {
                let ty = match ty.owned() {
                    Ty::Opt(inner) => Ty::Opt(inner),
                    other => Ty::Opt(Box::new(other)),
                };
                self.refine(&name, ty);
            }
        }
    }

    fn widen_numeric(&mut self, stmt: &Stmt, rest: &[Stmt]) -> Lowered<Option<String>> {
        let Stmt::Expr(Expr::Assign(target, value)) = stmt else { return Ok(None) };
        let Expr::Var(name) = &**target else { return Ok(None) };
        if self.lookup(name).is_some() {
            return Ok(None);
        }
        let later = self.quietly(|ctx| {
            let mut found = Vec::new();
            ctx.assigned_tys(rest, name, &mut found);
            found
        });
        let rust = ident(name);
        if let Expr::Int(n) = &**value {
            let (ty, code) = match later.first().map(Ty::base) {
                Some(Ty::Float) => (Ty::Float, format!("{n}.0")),
                Some(Ty::Decimal) => (Ty::Decimal, format!("laravel::numeric::Decimal::from({n})")),
                _ => return Ok(None),
            };
            self.declare(name, V::place(rust.clone(), ty));
            return Ok(Some(format!("let mut {rust} = {code};")));
        }
        if !later.iter().any(|t| *t == Ty::Float) || self.quietly(|ctx| ctx.expr(value, None).map(|v| v.ty)).ok() != Some(Ty::Decimal) {
            return Ok(None);
        }
        let v = self.expr(value, None)?;
        let v = self.coerce(v, &Ty::Float)?;
        self.declare(name, V::place(rust.clone(), Ty::Float));
        Ok(Some(format!("let mut {rust} = {};", v.code)))
    }

    fn assigned_tys(&mut self, stmts: &[Stmt], name: &str, found: &mut Vec<Ty>) {
        for stmt in stmts {
            match stmt {
                Stmt::Expr(Expr::Assign(target, value) | Expr::AssignOp(_, target, value))
                    if matches!(&**target, Expr::Var(v) if v == name) && !matches!(&**value, Expr::Null | Expr::Int(_)) =>
                {
                    match &**value {
                        Expr::Cast(kind, _) if matches!(kind.as_str(), "float" | "double") => found.push(Ty::Float),
                        Expr::Static(class, method, _) if method == "create" && self.schema.model(class.rsplit('\\').next().unwrap_or(class)).is_some_and(|m| m.is_model) => {
                            found.push(Ty::Model(class.rsplit('\\').next().unwrap_or(class).to_owned()));
                        }
                        _ => {
                            if let Ok(v) = self.expr(value, None) {
                                found.push(v.ty);
                            }
                        }
                    }
                }
                Stmt::If(arms, otherwise) => {
                    for body in arms.iter().map(|(_, b)| b).chain(otherwise.iter()) {
                        self.assigned_tys(body, name, found);
                    }
                }
                Stmt::Try(body, _) => self.assigned_tys(body, name, found),
                Stmt::Expr(Expr::Call(f, args)) if f == TRANSACTION => {
                    if let Some(Arg { value: Expr::Closure(closure), .. }) = args.first()
                        && let Body::Block(body) = &closure.body
                    {
                        self.assigned_tys(body, name, found);
                    }
                }
                Stmt::Foreach(subject, None, var, body) => {
                    let element = match self.expr(subject, None).ok().map(|v| v.ty) {
                        Some(Ty::Models(model)) => Some(Ty::Model(model)),
                        Some(Ty::List(inner)) => Some(*inner),
                        _ => None,
                    };
                    if let Some(element) = element {
                        self.scopes.push(BTreeMap::new());
                        self.declare(var, V::place(ident(var), element));
                        self.assigned_tys(body, name, found);
                        self.scopes.pop();
                    }
                }
                _ => {}
            }
        }
    }

    fn assign(&mut self, target: &Expr, value: &Expr) -> Lowered<Vec<String>> {
        match target {
            Expr::Var(name) if name != "this" && matches!(value, Expr::Null) && self.lookup(name).is_none() && self.depth == 0 => {
                let rust = ident(name);
                self.declare(name, V::place(rust.clone(), Ty::Opt(Box::new(Ty::Infer))));
                Ok(vec![format!("let mut {rust} = None;")])
            }

            Expr::Var(name) if name != "this" && matches!(value, Expr::Array(items) if items.is_empty()) && self.lookup(name).is_none() => {
                let rust = ident(name);
                let (init, ty) = match self.array_kinds.get(name).copied() {
                    Some("list") => ("Vec::new()", Ty::List(Box::new(Ty::Infer))),
                    Some("map") => ("indexmap::IndexMap::new()", Ty::Map(Box::new(Ty::Infer), Box::new(Ty::Infer))),
                    _ => return Err(Gap::Untyped(format!("${name} = [] is never filled"))),
                };
                self.declare(name, V::place(rust.clone(), ty));
                Ok(vec![format!("let mut {rust} = {init};")])
            }
            Expr::Index(base, key) => {
                let Expr::Var(name) = &**base else { return Err(Gap::Unsupported("assignment into a nested array".into())) };
                let local = self.lookup(name).ok_or_else(|| Gap::Untyped(format!("${name}")))?;
                match (&local.ty, key) {
                    (Ty::List(inner), None) => {
                        let want = if **inner == Ty::Infer { None } else { Some((**inner).clone()) };
                        let v = self.expr(value, want.as_ref())?;
                        let v = match &want {
                            Some(t) => self.coerce(v, t)?,
                            None => v,
                        };
                        self.refine(name, Ty::List(Box::new(v.ty.owned())));
                        Ok(vec![format!("{}.push({});", local.code, v.owned())])
                    }
                    (Ty::Map(k, val), Some(key)) => {
                        let kw = if **k == Ty::Infer { None } else { Some((**k).clone()) };
                        let vw = if **val == Ty::Infer { None } else { Some((**val).clone()) };
                        let kv = self.expr(key, kw.as_ref())?;
                        let kv = match (&kw, &kv.ty) {
                            (Some(t), Ty::Opt(inner)) if **inner == *t => {
                                let source = if kv.place { format!("{}.clone()", kv.code) } else { kv.wrapped() };
                                V::new(format!("{source}.unwrap_or_default()"), t.clone())
                            }
                            (Some(t), _) => self.coerce(kv, t)?,
                            (None, _) => kv,
                        };
                        let vv = self.expr(value, vw.as_ref())?;
                        let vv = match &vw {
                            Some(t) => self.coerce(vv, t)?,
                            None => vv,
                        };
                        self.refine(name, Ty::Map(Box::new(kv.ty.owned()), Box::new(vv.ty.owned())));
                        Ok(vec![format!("{}.insert({}, {});", local.code, kv.owned(), vv.owned())])
                    }
                    (other, _) => Err(Gap::Untyped(format!("writing an element of {other}"))),
                }
            }
            Expr::Var(name) if name != "this" => {
                let existing = self.lookup(name);
                let v = self.expr(value, existing.as_ref().map(|e| &e.ty))?;
                match existing {
                    Some(local) => {
                        if v.code == local.code {
                            return Ok(Vec::new());
                        }
                        if self.depth == 0 && matches!(&local.ty, Ty::Opt(inner) if **inner == v.ty || (**inner == Ty::StrRef && v.ty == Ty::Str)) {
                            let code = if v.place && !v.ty.is_copy() { v.owned() } else { v.code.clone() };
                            self.declare(name, V::place(local.code.clone(), v.ty.owned()));
                            return Ok(vec![format!("let {} = {code};", local.code)]);
                        }
                        let v = match &v.ty {
                            Ty::Opt(inner) if **inner == local.ty && matches!(local.ty, Ty::Float | Ty::Decimal) => {
                                let source = if v.place && !v.ty.is_copy() { format!("{}.clone()", v.code) } else { v.wrapped() };
                                V::new(format!("{source}.unwrap_or_default()"), local.ty.clone())
                            }
                            _ => self.coerce(v, &local.ty)?,
                        };
                        Ok(vec![format!("{} = {};", local.code, v.owned())])
                    }
                    None => {
                        let mut rust = ident(name);
                        if self.scopes.iter().flat_map(|s| s.values()).any(|v| v.code == rust) || self.params.iter().any(|p| p.rust == rust) {
                            rust = format!("{rust}_{}", snake(name).len());
                        }
                        let mutable = self.assigned.get(name).copied().unwrap_or(0) > 1;
                        let ty = v.ty.owned();
                        let code = if v.ty == Ty::StrRef && mutable { v.owned() } else if v.place && !v.ty.is_copy() { v.owned() } else { v.code.clone() };
                        let kw = if mutable { "let mut" } else { "let" };
                        let ty = if v.ty == Ty::StrRef && !mutable { Ty::StrRef } else { ty };
                        if ty == Ty::Decimal && is_arithmetic(value) {
                            self.float_sums.insert(name.to_owned());
                        }
                        self.declare(name, V::place(rust.clone(), ty));
                        Ok(vec![format!("{kw} {rust} = {code};")])
                    }
                }
            }
            Expr::Prop(recv, field, _) if matches!(&**recv, Expr::Var(v) if v == "this") => {
                self.this()?;
                let (rust, ty) = self
                    .model
                    .field(field)
                    .ok_or_else(|| Gap::Unbound(format!("{}::${field}", self.model.name)))?;
                let v = self.expr(value, Some(&ty))?;
                if ty == Ty::Infer {
                    self.inferred.push((field.clone(), v.ty.owned()));
                }
                let v = match &v.ty {
                    Ty::Opt(inner) if !ty.is_opt() && self.model.declared.contains(&format!("prop:{field}")) => {
                        self.fallible = true;
                        let message = rust_string(&format!("Cannot assign null to property ${field} of type {ty}"));
                        let unwrapped = V::new(format!("{}.ok_or_else(|| laravel::Error::msg({message}))?", v.wrapped()), (**inner).clone());
                        self.coerce(unwrapped, &ty)?
                    }
                    _ => self.coerce(v, &ty)?,
                };
                if !self.model.is_model {
                    if !self.constructing {
                        self.mut_self = true;
                    }
                    let value = match (self.model.wrapped.get(field.as_str()), ty.is_opt()) {
                        (Some(wrapper), true) => format!("{}.map({wrapper})", v.owned()),
                        (Some(wrapper), false) => format!("{wrapper}({})", v.owned()),
                        _ => v.owned(),
                    };
                    return Ok(vec![format!("{}.{rust} = {value};", self.this_name())]);
                }
                let local = self.write_local(field);
                if self.written.get(field).copied().unwrap_or(false) {
                    return Ok(vec![format!("{local} = {};", v.owned())]);
                }
                self.narrowed.insert(field.clone(), V::place(local.clone(), ty));
                self.writes.push((rust, local.clone()));
                Ok(vec![format!("let {local} = {};", v.owned())])
            }
            Expr::Prop(recv, field, _) if matches!(&**recv, Expr::Var(v) if v != "this") => {
                let Expr::Var(var) = &**recv else { unreachable!() };
                self.write_on_local(var, field, value)
            }
            _ => Err(Gap::Unsupported("assignment target".into())),
        }
    }

    fn write_on_local(&mut self, var: &str, field: &str, value: &Expr) -> Lowered<Vec<String>> {
        let owner = self.lookup(var).ok_or_else(|| Gap::Untyped(format!("${var}")))?;
        if let Ty::Opt(inner) = owner.ty.clone()
            && matches!(&*inner, Ty::Model(m) if self.schema.model(m).is_some_and(|i| i.is_model))
            && self.depth > 0
            && !self.params.iter().any(|p| p.php == var)
        {
            self.fallible = true;
            let outer = owner.code.clone();
            let name = format!("{}_row", outer.trim_start_matches("r#"));
            self.declare(var, V::place(name.clone(), *inner));
            let mut lines = vec![format!("let Some(mut {name}) = {outer}.clone() else {{\n    return Err(laravel::Error::msg(\"Attempt to assign property \\\"{field}\\\" on null\"));\n}};")];
            lines.extend(self.write_on_local(var, field, value)?);
            return Ok(lines);
        }
        let Ty::Model(model) = owner.ty.clone() else {
            return Err(Gap::Unsupported(format!("writing ->{field} of {}", owner.ty)));
        };
        let info = self.schema.model(&model).filter(|i| i.is_model).ok_or_else(|| Gap::Unsupported("assignment target".into()))?;
        let (rust, ty) = info.field(field).ok_or_else(|| Gap::Unbound(format!("{model}::${field}")))?;
        let v = self.expr(value, Some(&ty))?;
        let v = self.coerce(v, &ty)?;
        let local = format!("{}_{}", owner.code.trim_start_matches("r#"), rust.trim_start_matches("r#"));
        let depth = self.depth;
        let writes = self.local_writes.entry(var.to_owned()).or_default();
        writes.retain(|(f, _, _)| *f != rust);
        writes.push((rust, local.clone(), depth));
        self.local_reads.insert((var.to_owned(), field.to_owned()), (V::place(local.clone(), ty.clone()), depth));
        if v.code == "None" {
            return Ok(vec![format!("let {local}: {ty} = None;")]);
        }
        Ok(vec![format!("let {local} = {};", v.owned())])
    }

    fn save_local(&mut self, var: &str) -> Lowered<String> {
        let owner = self.lookup(var).ok_or_else(|| Gap::Untyped(format!("${var}")))?;
        if !matches!(owner.ty, Ty::Model(_)) {
            return Err(Gap::Unbound(format!("{}::save()", owner.ty)));
        }
        let writes = self.local_writes.remove(var).ok_or_else(|| Gap::Unsupported("save() without attribute writes".into()))?;
        if writes.iter().any(|(_, _, d)| *d != self.depth) {
            return Err(Gap::Unsupported("attribute writes and save() in different blocks".into()));
        }
        if self.params.iter().any(|p| p.php == var) && !self.owned_params.contains(var) {
            let local = format!("mut {}", owner.code);
            if !self.hoisted.iter().any(|(l, _)| *l == local) {
                self.hoisted.push((local, format!("{}.clone()", owner.code)));
                self.notes.insert(format!("{}: saving parameter ${var} updates a local copy; the caller's value is not refreshed", self.model.name));
            }
        }
        if !self.params.iter().any(|p| p.php == var) {
            self.mut_locals.insert(owner.code.clone());
        }
        self.saved.insert(owner.code.clone());
        self.is_async = true;
        self.local_reads.retain(|(v, _), _| v != var);
        let fields: Vec<String> = writes.iter().map(|(f, l, _)| format!("{f}: {l}")).collect();
        Ok(format!("laravel::model::update!({} {{ {} }}).await?;", owner.code, fields.join(", ")))
    }

    fn manual_transaction(&mut self, args: &[Arg]) -> Lowered<Vec<String>> {
        let [Arg { value: Expr::Closure(closure), .. }, Arg { value: Expr::Array(names), .. }] = args else {
            return Err(Gap::Unsupported("transaction marker shape".into()));
        };
        let Body::Block(body) = &closure.body else { return Err(Gap::Unsupported("transaction marker shape".into())) };
        let names: Vec<String> = names.iter().filter_map(|(_, v)| if let Expr::Str(s) = v { Some(s.clone()) } else { None }).collect();
        let (saved_returns, saved_ret) = (std::mem::take(&mut self.returns), self.ret.take());
        self.depth += 1;
        self.scopes.push(BTreeMap::new());
        let lines = self.body(body);
        let escaping: Option<Vec<V>> = names.iter().map(|n| self.lookup(n)).collect();
        self.scopes.pop();
        self.depth -= 1;
        self.returns = saved_returns;
        self.ret = saved_ret;
        self.is_async = true;
        self.fallible = true;
        let lines = lines?;
        let escaping = escaping.ok_or_else(|| Gap::Untyped("a local the transaction hands to the code after its commit".into()))?;
        let codes: Vec<String> = escaping.iter().map(|v| v.code.clone()).collect();
        for (name, v) in names.iter().zip(&escaping) {
            self.declare(name, V::place(v.code.clone(), v.ty.clone()));
        }
        let tuple = if codes.len() == 1 { codes[0].clone() } else { format!("({})", codes.join(", ")) };
        let inner: Vec<String> = lines.iter().map(|l| indent(l, 1)).collect();
        Ok(vec![
            format!("let Some({tuple}) = transaction\n    .scope(async |_tx| crate::support::boxed(|| async {{\n{}\n        Ok::<_, laravel::Error>(Some({tuple}))\n    }}).await)\n    .await? else {{\n    transaction.rollback().await?;\n    return Ok(());\n}};", inner.iter().map(|l| indent(l, 1)).collect::<Vec<_>>().join("\n")),
            "transaction.commit().await?;".into(),
        ])
    }

    fn try_value(&mut self, name: &str, value: &Expr, display: bool, var: Option<&str>, handler: &[Stmt]) -> Lowered<Vec<String>> {
        let (async_before, fallible_before) = (self.is_async, self.fallible);
        self.is_async = false;
        self.fallible = false;
        let v = self.expr(value, None);
        let inner_async = self.is_async;
        self.is_async = async_before || inner_async;
        self.fallible = fallible_before;
        let v = v?;
        let ty = v.ty.owned();
        let code = if v.place && !v.ty.is_copy() { format!("{}.clone()", v.code) } else { v.code.clone() };
        let annotation = match &ty {
            Ty::Model(model) => self.schema.path(model),
            Ty::Opt(inner) if matches!(&**inner, Ty::Model(_)) => format!("Option<{}>", self.schema.path(&inner.base().to_string())),
            other => other.to_string(),
        };
        let attempt = if inner_async {
            format!("let attempt: laravel::Result<{annotation}> = async {{ Ok({code}) }}.await;")
        } else {
            format!("let attempt: laravel::Result<{annotation}> = (|| Ok({code}))();")
        };
        self.scopes.push(BTreeMap::new());
        let error = var.map(ident).unwrap_or_else(|| "error".to_owned());
        if let Some(v) = var {
            self.declare(v, V::place(error.clone(), Ty::Other("laravel::Error".into())));
        }
        let handler = self.block(handler);
        self.scopes.pop();
        let handler = handler?;
        let handler = handler.trim_start_matches('{').trim_end_matches('}').trim_end();
        let rethrow = if display { format!("\n        if {error}.downcast_ref::<crate::support::DisplayException>().is_none() {{\n            return Err({error});\n        }}") } else { String::new() };
        let local = ident(name);
        self.declare(name, V::place(local.clone(), ty));
        self.fallible = true;
        Ok(vec![attempt, format!("let {local} = match attempt {{\n    Ok(value) => value,\n    Err({error}) => {{{rethrow}{}\n    }}\n}};", handler.replace("\n", "\n    "))])
    }

    fn try_stmt(&mut self, body: &[Stmt], catches: &[(Vec<String>, Option<String>, Vec<Stmt>)], tail: bool) -> Lowered<Vec<String>> {
        let [(types, var, handler)] = catches else {
            return Err(Gap::Unsupported("try with several catch clauses".into()));
        };
        let broad = types.iter().all(|t| matches!(t.rsplit('\\').next().unwrap_or(t), "Exception" | "Throwable" | "Error"));
        let display = types.iter().all(|t| t.rsplit('\\').next() == Some("DisplayException"));
        if !broad && !display {
            return Err(Gap::Unsupported(format!("catching only {}", types.join("|"))));
        }
        if let [Stmt::Expr(Expr::Assign(target, value))] = body
            && let Expr::Var(name) = &**target
            && self.lookup(name).is_none()
            && matches!(handler.last(), Some(Stmt::Return(_)))
        {
            return self.try_value(name, value, display, var.as_deref(), handler);
        }
        let contained = tail && self.ret.as_ref().is_none_or(|r| *r == Ty::Unit);
        if !contained && body.iter().any(|s| matches!(s, Stmt::Return(_)) || matches!(s, Stmt::Expr(Expr::Assign(t, _)) if matches!(&**t, Expr::Var(v) if self.lookup(v).is_none()))) {
            return Err(Gap::Unsupported("try body that returns or declares locals".into()));
        }
        if contained {
            self.scopes.push(BTreeMap::new());
        }
        let (async_before, fallible_before) = (self.is_async, self.fallible);
        self.is_async = false;
        self.fallible = false;
        self.depth += 1;
        let lines = self.body(body);
        self.depth -= 1;
        if contained {
            self.scopes.pop();
        }
        let inner_async = self.is_async;
        self.is_async = async_before || inner_async;
        self.fallible = fallible_before;
        let lines = lines?;
        let inner: Vec<String> = lines.iter().map(|l| indent(l, 1)).collect();
        let done = if always_returns(body) { "" } else { "\n    Ok(())" };
        let attempt = if inner_async {
            format!("let attempt: laravel::Result<()> = async {{\n{}{done}\n}}\n.await;", inner.join("\n"))
        } else {
            format!("let attempt: laravel::Result<()> = (|| {{\n{}{done}\n}})();", inner.join("\n"))
        };
        self.scopes.push(BTreeMap::new());
        let binding = match var {
            Some(v) => {
                self.declare(v, V::place(ident(v), Ty::Other("laravel::Error".into())));
                ident(v)
            }
            None => "_".into(),
        };
        let handler = self.block(handler);
        self.scopes.pop();
        if display {
            let error = if binding == "_" { "error".to_owned() } else { binding.clone() };
            let handler = handler?;
            let handler = handler.trim_start_matches('{').trim_end_matches('}').trim_end();
            return Ok(vec![
                attempt,
                format!("if let Err({error}) = attempt {{\n    if {error}.downcast_ref::<crate::support::DisplayException>().is_none() {{\n        return Err({error});\n    }}{handler}\n}}"),
            ]);
        }
        Ok(vec![attempt, format!("if let Err({binding}) = attempt {}", handler?)])
    }

    pub(crate) fn block_with(&mut self, binds: Vec<(String, V)>, body: &[Stmt]) -> Lowered<Vec<String>> {
        self.depth += 1;
        self.scopes.push(binds.into_iter().collect());
        let lines = self.body(body);
        self.scopes.pop();
        self.depth -= 1;
        lines
    }

    fn refine(&mut self, name: &str, ty: Ty) {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(v) = scope.get_mut(name) {
                v.ty = ty;
                return;
            }
        }
    }

    fn index(&mut self, base: &Expr, key: Option<&Expr>) -> Lowered<V> {
        let Some(key) = key else { return Err(Gap::Unsupported("reading $x[]".into())) };
        if let Expr::Call(config, args) = base
            && config == "config"
            && let [Arg { value: Expr::Str(name), .. }] = args.as_slice()
            && let Some(table) = self.schema.config_tables.get(name).cloned()
        {
            let v = self.text(key)?;
            let needle = if v.ty == Ty::Str { format!("{}.as_str()", v.wrapped()) } else { v.code };
            return Ok(V::new(format!("crate::support::{table}.iter().find(|(key, _)| *key == {needle}).map(|(_, value)| *value)"), Ty::Opt(Box::new(Ty::StrRef))));
        }
        let list = self.expr(base, None)?;
        match list.ty.clone() {
            Ty::List(inner) => {
                let i = self.expr(key, Some(&Ty::Int("usize")))?;
                let i = self.coerce(i, &Ty::Int("usize"))?;
                Ok(V::new(format!("{}.get({}).cloned()", list.wrapped(), i.code), Ty::Opt(inner)))
            }
            Ty::Map(k, v) => {
                let kv = self.expr(key, Some(&k))?;
                let code = if *k == Ty::Str && kv.ty.is_str() { if kv.ty == Ty::Str { format!("{}.as_str()", kv.wrapped()) } else { kv.code.clone() } } else { kv.borrowed() };
                Ok(V::new(format!("{}.get({code}).cloned()", list.wrapped()), Ty::Opt(v)))
            }
            other => Err(Gap::Untyped(format!("index into {other}"))),
        }
    }

    fn assign_op(&mut self, op: &str, target: &Expr, value: &Expr) -> Lowered<Vec<String>> {
        if matches!(op, "+" | "-" | "*" | "/" | ".")
            && let Expr::Prop(recv, _, false) = target
            && let Expr::Var(var) = &**recv
            && var != "this"
            && self.lookup(var).is_some_and(|v| matches!(v.ty.base(), Ty::Model(m) if self.schema.model(m).is_some_and(|i| i.is_model)))
        {
            return self.assign(target, &Expr::Binary(op.to_owned(), Box::new(target.clone()), Box::new(value.clone())));
        }
        let place = match target {
            Expr::Var(name) if name != "this" => self.lookup(name).ok_or_else(|| Gap::Untyped(format!("${name}")))?,
            Expr::Prop(recv, field, _) if matches!(&**recv, Expr::Var(v) if v == "this") && !self.model.is_model => {
                self.this()?;
                let (rust, ty) = self.model.field(field).ok_or_else(|| Gap::Unbound(format!("{}::${field}", self.model.name)))?;
                self.mut_self = true;
                V::place(format!("{}.{rust}", self.this_name()), ty)
            }
            Expr::Prop(recv, field, _) if matches!(&**recv, Expr::Var(v) if v != "this" && self.scopes.iter().any(|s| s.contains_key(v))) => {
                let Expr::Var(var) = &**recv else { unreachable!() };
                let owner = self.lookup(var).ok_or_else(|| Gap::Untyped(format!("${var}")))?;
                let info = match &owner.ty {
                    Ty::Model(m) => self.schema.model(m).filter(|i| !i.is_model),
                    _ => None,
                }
                .ok_or_else(|| Gap::Unsupported(format!("{op}= target")))?;
                let (rust, ty) = info.field(field).ok_or_else(|| Gap::Unbound(format!("{}::${field}", info.name)))?;
                self.mut_locals.insert(owner.code.clone());
                V::place(format!("{}.{rust}", owner.code), ty)
            }
            _ => return Err(Gap::Unsupported(format!("{op}= target"))),
        };
        match op {
            "??" => {
                if let Some(done) = super::cart::sentinel::coalesce_assign(self, target, value) {
                    return done.map(|v| vec![format!("{};", v.code)]);
                }
                let Ty::Opt(inner) = place.ty.clone() else {
                    return Err(Gap::Untyped(format!("??= on {}", place.ty)));
                };
                let v = self.expr(value, Some(&place.ty))?;
                let v = if v.ty == place.ty { v } else { self.coerce(v, &inner).map(|v| V::new(format!("Some({})", v.owned()), place.ty.clone()))? };
                Ok(vec![format!("if {}.is_none() {{\n    {} = {};\n}}", place.code, place.code, v.code)])
            }
            "." => {
                let v = self.text(value)?;
                Ok(vec![format!("{}.push_str(&{});", place.code, v.wrapped())])
            }
            "+" | "-" | "*" | "/" => {
                let v = self.expr(value, Some(&place.ty))?;
                let v = self.coerce(v, &place.ty)?;
                Ok(vec![format!("{} {op}= {};", place.code, v.owned())])
            }
            other => Err(Gap::Unsupported(format!("{other}= operator"))),
        }
    }

    pub fn this_name(&self) -> &'static str {
        if self.constructing { "this" } else { "self" }
    }

    fn write_local(&self, field: &str) -> String {
        let local = ident(field);
        if self.assigned.contains_key(field) { format!("{local}_value") } else { local }
    }

    fn write_prelude(&mut self) -> Lowered<Vec<String>> {
        let mut out = Vec::new();
        let fields: Vec<String> = self.written.iter().filter(|(_, c)| **c).map(|(f, _)| f.clone()).collect();
        for field in fields {
            self.this()?;
            let (rust, ty) = self
                .model
                .field(&field)
                .ok_or_else(|| Gap::Unbound(format!("{}::${field}", self.model.name)))?;
            let local = self.write_local(&field);
            let read = if ty.is_copy() { format!("self.{rust}") } else { format!("self.{rust}.clone()") };
            out.push(format!("let mut {local} = {read};"));
            self.narrowed.insert(field.clone(), V::place(local.clone(), ty));
            self.writes.push((rust, local));
        }
        Ok(out)
    }

    fn save(&mut self) -> Lowered<String> {
        self.this()?;
        if self.writes.is_empty() {
            return Err(Gap::Unsupported("save() without attribute writes".into()));
        }
        self.is_async = true;
        self.mut_self = true;
        let fields: Vec<String> = self
            .writes
            .drain(..)
            .map(|(field, value)| if field == value { field } else { format!("{field}: {value}") })
            .collect();
        Ok(format!("laravel::model::update!(self {{ {} }}).await?;", fields.join(", ")))
    }

    fn block(&mut self, stmts: &[Stmt]) -> Lowered<String> {
        let mut own = BTreeMap::new();
        count_assignments(stmts, &mut own);
        let own: Vec<(String, usize)> = own.into_iter().filter(|(name, n)| self.lookup(name).is_none() && self.assigned.get(name).is_some_and(|total| total > n)).collect();
        let fresh: Vec<(String, Option<usize>)> = own.into_iter().map(|(name, n)| (name.clone(), self.assigned.insert(name, n))).collect();
        self.depth += 1;
        self.scopes.push(BTreeMap::new());
        let outer_narrowed: Vec<String> = self.narrowed.keys().filter(|k| k.contains("->")).cloned().collect();
        let result = self.body(stmts);
        self.narrowed.retain(|k, _| !k.contains("->") || outer_narrowed.contains(k));
        self.scopes.pop();
        self.depth -= 1;
        for (name, before) in fresh {
            if let Some(before) = before {
                self.assigned.insert(name, before);
            }
        }
        let depth = self.depth;
        self.local_reads.retain(|_, (_, d)| *d <= depth);
        let lines = result?;
        if lines.is_empty() {
            return Ok("{}".into());
        }
        let inner: Vec<String> = lines.iter().map(|l| indent(l, 1)).collect();
        Ok(format!("{{\n{}\n}}", inner.join("\n")))
    }

    fn if_stmt(&mut self, arms: &[(Expr, Vec<Stmt>)], otherwise: Option<&[Stmt]>) -> Lowered<Vec<String>> {
        if let ([(cond, body)], None) = (arms, otherwise)
            && let Some((var, rest)) = null_guard(cond)
            && self.lookup(&var).is_some_and(|l| matches!(&l.ty, Ty::Opt(inner) if matches!(**inner, Ty::Model(_))))
        {
            let inner = match rest {
                Some(rest) => vec![Stmt::If(vec![(Expr::Unary("!".into(), Box::new(rest)), body.clone())], None)],
                None => body.clone(),
            };
            return self.if_stmt(&[(Expr::Var(var), inner)], None);
        }
        if let ([(cond, body)], None) = (arms, otherwise)
            && let Some((var, rest)) = and_guard(cond)
            && self.lookup(&var).is_some_and(|l| matches!(&l.ty, Ty::Opt(inner) if matches!(**inner, Ty::Model(_))))
        {
            let inner = match rest {
                Some(rest) => vec![Stmt::If(vec![(rest, body.clone())], None)],
                None => body.clone(),
            };
            return self.if_stmt(&[(Expr::Var(var), inner)], None);
        }
        let mut code = String::new();
        let mut first = true;
        for (cond, body) in arms {
            if let Expr::Var(name) = cond
                && let Some(local) = self.lookup(name)
                && let Ty::Opt(inner) = local.ty.clone()
                && matches!(*inner, Ty::Model(_))
            {
                if !first {
                    code.push_str(" else ");
                }
                first = false;
                self.scopes.push(BTreeMap::new());
                self.declare(name, V::place(local.code.clone(), *inner));
                let block = self.block(body);
                self.scopes.pop();
                let block = block?;
                let used = regex::Regex::new(&format!(r"(^|[^.\w]){}\b", regex::escape(&local.code))).is_ok_and(|r| r.is_match(&block));
                if !used {
                    code.push_str(&format!("if {0}.is_some() {1}", local.code, block));
                } else if block.contains(&format!("laravel::model::update!({} ", local.code)) {
                    self.mut_locals.insert(local.code.clone());
                    code.push_str(&format!("if let Some({0}) = {0}.as_mut() {1}", local.code, block));
                } else {
                    code.push_str(&format!("if let Some({0}) = {0}.as_ref() {1}", local.code, block));
                }
                continue;
            }
            if let Some((field, source, ty)) = self.narrow_this(cond, body) {
                if !first {
                    code.push_str(" else ");
                }
                first = false;
                let local = ident(&field);
                let previous = self.narrowed.insert(field.clone(), V::new(local.clone(), ty));
                let block = self.block(body);
                match previous {
                    Some(p) => self.narrowed.insert(field, p),
                    None => self.narrowed.remove(&field),
                };
                code.push_str(&format!("if let Some({local}) = {source} {}", block?));
                continue;
            }
            let c = self.expr(cond, Some(&Ty::Bool))?;
            let c = self.truthy(&c)?;
            if c == "false" {
                continue;
            }
            if !first {
                code.push_str(" else ");
            }
            first = false;
            code.push_str(&format!("if {c} {}", self.block(body)?));
        }
        if let Some(body) = otherwise {
            if first {
                self.depth += 1;
                let lines = self.body(body);
                self.depth -= 1;
                return lines;
            }
            code.push_str(&format!(" else {}", self.block(body)?));
        }
        if first {
            return Ok(Vec::new());
        }
        Ok(vec![code])
    }

    pub(crate) fn narrow_field(&mut self, field: &str, v: V) {
        self.narrowed.insert(field.to_owned(), v);
    }

    fn narrow_this(&self, cond: &Expr, body: &[Stmt]) -> Option<(String, String, Ty)> {
        let Expr::Prop(recv, field, _) = cond else { return None };
        if self.is_static || !matches!(&**recv, Expr::Var(v) if v == "this") || self.narrowed.contains_key(field) {
            return None;
        }
        let (rust, Ty::Opt(inner)) = self.model.field(field)? else { return None };
        if format!("{body:?}").contains(&format!("Assign(Prop(Var(\"this\"), \"{field}\"")) {
            return None;
        }
        let (source, ty) = match *inner {
            Ty::Str => (format!("self.{rust}.as_deref().filter(|v| !v.is_empty() && *v != \"0\")"), Ty::StrRef),
            Ty::Int(w) => (format!("self.{rust}.filter(|v| *v != 0)"), Ty::Int(w)),
            Ty::Model(m) => (format!("self.{rust}.as_ref()"), Ty::Model(m)),
            _ => return None,
        };
        Some((field.clone(), source, ty))
    }

    fn assign_chain(&mut self, arms: &[(Expr, Vec<Stmt>)], otherwise: Option<&[Stmt]>) -> Lowered<Option<String>> {
        let single = |stmts: &[Stmt]| match stmts {
            [Stmt::Expr(Expr::Assign(target, value))] => match &**target {
                Expr::Var(name) if name != "this" => Some((name.clone(), (**value).clone())),
                _ => None,
            },
            _ => None,
        };
        let Some(otherwise) = otherwise else {
            return self.retyping_chain(arms, &single);
        };
        let single = |stmts: &[Stmt]| match stmts {
            [Stmt::Expr(Expr::Assign(target, value))] => match &**target {
                Expr::Var(name) if name != "this" => Some((name.clone(), (**value).clone())),
                _ => None,
            },
            _ => None,
        };
        let Some((name, _)) = single(otherwise) else { return Ok(None) };
        if self.lookup(&name).is_some() || self.assigned.get(&name).copied().unwrap_or(0) != arms.len() + 1 {
            return Ok(None);
        }
        if let [(cond, body)] = arms
            && let (Some((n, then_value)), Some((_, else_value))) = (single(body), single(otherwise))
            && n == name
            && let Some(code) = self.present_chain(&name, cond, &then_value, &else_value)?
        {
            return Ok(Some(code));
        }
        let mut values = Vec::new();
        for (cond, body) in arms {
            match single(body) {
                Some((n, value)) if n == name => values.push((Some(cond), value)),
                _ => return Ok(None),
            }
        }
        if let Some((_, value)) = single(otherwise) {
            values.push((None, value));
        }
        let mut lowered = Vec::new();
        for (cond, value) in &values {
            let c = match cond {
                Some(c) => {
                    let v = self.expr(c, Some(&Ty::Bool))?;
                    Some(self.truthy(&v)?)
                }
                None => None,
            };
            lowered.push((c, self.expr(value, None)?));
        }
        let ty = lowered[0].1.ty.clone();
        if lowered.iter().any(|(_, v)| v.ty != ty) {
            return Err(Gap::Untyped(format!("${name} takes values of different types")));
        }
        let mut code = String::new();
        for (i, (c, v)) in lowered.iter().enumerate() {
            match c {
                Some(c) if i == 0 => code.push_str(&format!("if {c} {{\n    {}\n}}", v.code)),
                Some(c) => code.push_str(&format!(" else if {c} {{\n    {}\n}}", v.code)),
                None => code.push_str(&format!(" else {{\n    {}\n}}", v.code)),
            }
        }
        let rust = ident(&name);
        self.declare(&name, V::place(rust.clone(), ty));
        Ok(Some(format!("let {rust} = {code};")))
    }

    fn present_chain(&mut self, name: &str, cond: &Expr, absent: &Expr, present: &Expr) -> Lowered<Option<String>> {
        let (subject, rest) = match cond {
            Expr::Unary(op, x) if op == "!" => (&**x, None),
            Expr::Binary(op, l, r) if op == "||" => match &**l {
                Expr::Unary(op, x) if op == "!" => (&**x, Some(&**r)),
                _ => return Ok(None),
            },
            _ => return Ok(None),
        };
        let (Expr::Prop(owner, field, _), Expr::Prop(owner2, field2, _)) = (subject, present) else { return Ok(None) };
        if field != field2 || !matches!((&**owner, &**owner2), (Expr::Var(a), Expr::Var(b)) if a == "this" && b == "this") {
            return Ok(None);
        }
        let read = self.expr(subject, None)?;
        let Ty::Opt(inner) = read.ty.clone() else { return Ok(None) };
        let local = ident(field);
        let guard = match rest {
            Some(r) => {
                let c = self.expr(r, Some(&Ty::Bool))?;
                format!(" if !({})", self.truthy(&c)?)
            }
            None => String::new(),
        };
        let fallback = self.expr(absent, None)?;
        let previous = self.narrowed.insert(field.clone(), V::place(local.clone(), (*inner).clone()));
        let value = self.expr(present, None);
        match previous {
            Some(p) => {
                self.narrowed.insert(field.clone(), p);
            }
            None => {
                self.narrowed.remove(field);
            }
        }
        let mut value = value?;
        let mut fallback = fallback;
        if value.ty != fallback.ty {
            if fallback.ty == Ty::Zoned || fallback.ty == Ty::Timestamp {
                value = self.coerce(value, &fallback.ty)?;
            } else {
                fallback = self.coerce(fallback, &value.ty)?;
            }
        }
        let source = if inner.is_copy() { read.code.clone() } else { format!("{}.clone()", read.code) };
        let ty = value.ty.clone();
        let rust = ident(name);
        self.declare(name, V::place(rust.clone(), ty));
        Ok(Some(format!(
            "let {rust} = match {source} {{\n    Some({local}){guard} => {},\n    _ => {},\n}};",
            value.owned(),
            fallback.owned()
        )))
    }

    fn retyping_chain(
        &mut self,
        arms: &[(Expr, Vec<Stmt>)],
        single: &dyn Fn(&[Stmt]) -> Option<(String, Expr)>,
    ) -> Lowered<Option<String>> {
        let Some((name, _)) = arms.first().and_then(|(_, b)| single(b)) else { return Ok(None) };
        let Some(current) = self.lookup(&name) else { return Ok(None) };
        let mut lowered = Vec::new();
        for (cond, body) in arms {
            let Some((n, value)) = single(body) else { return Ok(None) };
            if n != name {
                return Ok(None);
            }
            let Ok(c) = self.expr(cond, Some(&Ty::Bool)) else { return Ok(None) };
            let Ok(c) = self.truthy(&c) else { return Ok(None) };
            if c == "false" {
                return Ok(None);
            }
            let Ok(v) = self.expr(&value, None) else { return Ok(None) };
            lowered.push((c, v));
        }
        let ty = lowered[0].1.ty.clone();
        if ty == current.ty || current.ty == Ty::Opt(Box::new(ty.clone())) || lowered.iter().any(|(_, v)| v.ty != ty) {
            return Ok(None);
        }
        let fallback = match (&current.ty, &ty) {
            (Ty::Decimal, Ty::Str) => format!("crate::support::number_string(&{})", current.code),
            (Ty::Int(_) | Ty::Float, Ty::Str) => format!("{}.to_string()", current.code),
            _ => return Err(Gap::Untyped(format!("${name} changes from {} to {ty}", current.ty))),
        };
        let mut code = String::new();
        for (i, (c, v)) in lowered.iter().enumerate() {
            let kw = if i == 0 { "if" } else { " else if" };
            code.push_str(&format!("{kw} {c} {{\n    {}\n}}", v.code));
        }
        code.push_str(&format!(" else {{\n    {fallback}\n}}"));
        let rust = ident(&name);
        self.declare(&name, V::place(rust.clone(), ty));
        Ok(Some(format!("let {rust} = {code};")))
    }

    fn guard(&mut self, stmt: &Stmt, rest: &[Stmt]) -> Lowered<Option<String>> {
        let Stmt::If(arms, None) = stmt else { return Ok(None) };
        let [(cond, body)] = arms.as_slice() else { return Ok(None) };
        let continues = matches!(body.last(), Some(Stmt::Unsupported(kind)) if kind == "continue statement") && self.loops > 0;
        if !continues && !matches!(body.last(), Some(Stmt::Return(_) | Stmt::Expr(Expr::Throw(_)))) {
            return Ok(None);
        }
        let tested = match cond {
            Expr::Unary(op, inner) if op == "!" => Some(&**inner),
            Expr::Call(f, args) if f == "is_null" && args.len() == 1 => Some(&args[0].value),
            _ => None,
        };
        if let Some(Expr::Var(var)) = tested
            && let Some(local) = self.lookup(var)
            && self.depth == 0
            && !rest.is_empty()
            && let Ty::Opt(model) = &local.ty
            && matches!(**model, Ty::Model(_))
            && !self.params.iter().any(|p| p.php == *var)
        {
            let model = (**model).clone();
            self.depth += 1;
            self.scopes.push(BTreeMap::new());
            let ret = self.body(body);
            self.scopes.pop();
            self.depth -= 1;
            let ret = ret?.join("\n    ");
            let name = local.code.clone();
            self.declare(var, V::place(name.clone(), model));
            return Ok(Some(format!("let Some({name}) = {name} else {{\n    {ret}\n}};")));
        }
        if let Expr::Unary(op, inner) = cond
            && op == "!"
            && let Expr::Prop(owner, field, _) = &**inner
            && let Expr::Var(name) = &**owner
            && !rest.is_empty()
            && let Some(local) = self.lookup(name)
            && let Ty::Opt(model) = local.ty.clone()
            && matches!(*model, Ty::Model(_))
        {
            self.depth += 1;
            let ret = self.stmt(&body[0], false);
            self.depth -= 1;
            let ret = ret?.join(" ");
            let rust = local.code.clone();
            self.declare(name, V::place(rust.clone(), *model));
            let check = Stmt::If(vec![(Expr::Unary("!".into(), Box::new(Expr::Prop(owner.clone(), field.clone(), false))), body.clone())], None);
            let rest_check = self.stmt(&check, false)?.join("\n");
            return Ok(Some(format!("let Some({rust}) = {rust} else {{\n    {ret}\n}};\n{rest_check}")));
        }
        let unset = match cond {
            Expr::Binary(op, l, r) if op == "||" && matches!(&**r, Expr::Binary(eq, a, b) if eq == "===" && matches!(&**b, Expr::Null) && matches!(&**l, Expr::Unary(_, i) if matches!(&**i, Expr::Call(f, x) if f == "isset" && x.len() == 1 && format!("{:?}", x[0].value) == format!("{a:?}")))) => &**l,
            other => other,
        };
        if let Expr::Unary(op, inner) = unset
            && op == "!"
            && let Expr::Call(f, args) = &**inner
            && f == "isset"
            && let [Arg { value: Expr::Prop(owner, field, false), .. }] = args.as_slice()
            && let Expr::Var(var) = &**owner
            && var != "this"
            && body.len() == 1
            && !rest.is_empty()
            && let Ok(read) = self.expr(&args[0].value, None)
            && let Ty::Opt(inner) = read.ty.clone()
        {
            self.depth += 1;
            let ret = self.stmt(&body[0], false);
            self.depth -= 1;
            let ret = ret?.join(" ");
            let local = format!("{}_{}", ident(var).trim_start_matches("r#"), snake(field));
            let source = if inner.is_copy() || !read.place { read.code.clone() } else { format!("{}.clone()", read.code) };
            self.narrowed.insert(format!("{var}->{field}"), V::place(local.clone(), *inner));
            return Ok(Some(format!("let Some({local}) = {source} else {{\n    {ret}\n}};")));
        }
        let (field, zero) = match cond {
            Expr::Call(f, args) if f == "empty" || f == "is_null" => match args.as_slice() {
                [Arg { value: Expr::Prop(recv, field, _), .. }] if matches!(&**recv, Expr::Var(v) if v == "this") => {
                    (field.clone(), f == "empty")
                }
                _ => return Ok(None),
            },
            _ => return Ok(None),
        };
        if self.is_static || rest.is_empty() || body.len() != 1 {
            return Ok(None);
        }
        let Some((rust, Ty::Opt(inner))) = self.model.field(&field) else { return Ok(None) };
        let inner = *inner;
        let filter = match (&inner, zero) {
            (_, false) => String::new(),
            (Ty::Int(_), true) => ".filter(|v| *v != 0)".into(),
            (Ty::Str, true) => ".filter(|v| !v.is_empty() && *v != \"0\")".into(),
            (Ty::Bool, true) => ".filter(|v| *v)".into(),
            (Ty::Timestamp | Ty::Date, true) => String::new(),
            _ => return Ok(None),
        };
        let source = match &inner {
            Ty::Str => format!("self.{rust}.as_deref()"),
            ty if ty.is_copy() => format!("self.{rust}"),
            _ => format!("self.{rust}.as_ref()"),
        };
        self.depth += 1;
        let ret = self.stmt(&body[0], false);
        self.depth -= 1;
        let ret = ret?.join(" ");
        let local = ident(&field);
        let ty = if inner == Ty::Str { Ty::StrRef } else { inner };
        self.narrowed.insert(field, V::new(local.clone(), ty));
        Ok(Some(format!("let Some({local}) = {source}{filter} else {{\n    {ret}\n}};")))
    }

    pub fn expr(&mut self, e: &Expr, want: Option<&Ty>) -> Lowered<V> {
        if let Expr::Prop(recv, name, _) = e
            && let Expr::Var(var) = &**recv
            && let Some(v) = self.narrowed.get(&format!("{var}->{name}"))
        {
            return Ok(v.clone());
        }
        if let Some(v) = super::extensions::intercept(self, e, want) {
            return v;
        }
        if let Some(v) = super::pricing::intercept(self, e, want) {
            return v;
        }
        if let Some(v) = super::cart::intercept(self, e, want) {
            return v;
        }
        if let Some(v) = super::events::intercept(self, e, want) {
            return v;
        }
        match e {
            Expr::Int(n) => Ok(match want.map(Ty::base) {
                Some(Ty::Float) => V::new(format!("{n}.0"), Ty::Float),
                Some(Ty::Int(k)) => V::new(n.to_string(), Ty::Int(k)),
                Some(Ty::Decimal) => V::new(format!("laravel::numeric::Decimal::from({n})"), Ty::Decimal),
                _ => V::new(n.to_string(), Ty::Int("i64")),
            }),
            Expr::Float(f) => Ok(V::new(format!("{f:?}"), Ty::Float)),
            Expr::Bool(b) => Ok(V::new(b.to_string(), Ty::Bool)),
            Expr::Str(s) => Ok(V::new(rust_string(s), Ty::StrRef)),
            Expr::Null => match want {
                Some(ty @ Ty::Opt(_)) => Ok(V::new("None", ty.clone())),
                Some(Ty::Other(t)) if t.starts_with("livewire::Input<") => Ok(V::new("livewire::Input::Empty", Ty::Other(t.clone()))),
                _ => Err(Gap::Untyped("null".into())),
            },
            Expr::Interp(parts) => self.interp(parts),
            Expr::Var(name) if name == "this" && self.model.enum_unit && !self.is_static => {
                Ok(V::new("*self", Ty::Enum(self.model.name.clone())))
            }
            Expr::Var(name) if name == "this" => Err(Gap::Unsupported("$this as a value".into())),
            Expr::Var(name) => self
                .lookup(name)
                .ok_or_else(|| Gap::Untyped(format!("${name}"))),
            Expr::Prop(recv, name, nullsafe) => self.prop(recv, name, *nullsafe),
            Expr::Method(recv, name, args) => self.method(recv, name, args),
            Expr::Static(class, method, args) => self.static_call(class, method, args),
            Expr::ClassConst(class, name) => self.class_const(class, name),
            Expr::Call(name, args) => self.call(name, args, want),
            Expr::Binary(op, l, r) => self.binary(op, l, r, want),
            Expr::Unary(op, inner) => self.unary(op, inner),
            Expr::Ternary(c, Some(then), otherwise) => self.ternary(c, then, otherwise, want),
            Expr::Ternary(c, None, otherwise) => self.elvis(c, otherwise, want),
            Expr::Cast(t, _) if t == "object" && matches!(want, Some(Ty::Model(_) | Ty::Opt(_))) => {
                let want = want.cloned().unwrap_or(Ty::Infer);
                self.arg_value(e, &want)
            }
            Expr::Cast(t, inner) if matches!(t.as_str(), "float" | "double") && want == Some(&Ty::Decimal) => {
                let v = self.expr(inner, Some(&Ty::Decimal))?;
                self.decimal(v)
            }
            Expr::Cast(ty, inner) => self.cast(ty, inner),
            Expr::Closure(_) => Err(Gap::Unsupported("closure outside a query".into())),
            Expr::New(class, args) => self.new_object(class, args),
            Expr::Name(name) => Err(Gap::Unbound(format!("constant {name}"))),
            Expr::Array(items) if !items.is_empty() && items.iter().all(|(k, _)| k.is_none()) => {
                let want_inner = match want {
                    Some(Ty::List(inner)) => Some((**inner).clone()),
                    _ => None,
                };
                let mut values = Vec::new();
                for (_, item) in items {
                    let v = self.expr(item, want_inner.as_ref().or(values.first().map(|v: &V| &v.ty)))?;
                    values.push(v);
                }
                let ty = want_inner.clone().unwrap_or_else(|| values[0].ty.owned());
                let mut codes = Vec::new();
                for v in values {
                    let v = self.coerce(v, &ty)?;
                    codes.push(v.owned());
                }
                Ok(V::new(format!("vec![{}]", codes.join(", ")), Ty::List(Box::new(ty.owned()))))
            }
            Expr::Array(items) if !items.is_empty() && items.iter().all(|(k, _)| matches!(k, Some(Expr::Str(_)))) && matches!(want, None | Some(Ty::Map(..))) => {
                let mut pairs = Vec::new();
                for (k, v) in items {
                    let Some(Expr::Str(k)) = k else { unreachable!() };
                    let v = self.text(v)?;
                    pairs.push(format!("({}.to_owned(), {})", rust_string(k), v.owned()));
                }
                Ok(V::new(format!("indexmap::IndexMap::from([{}])", pairs.join(", ")), Ty::Map(Box::new(Ty::Str), Box::new(Ty::Str))))
            }
            Expr::Array(_) => Err(Gap::Untyped("array literal".into())),
            Expr::Assign(..) | Expr::AssignOp(..) => Err(Gap::Unsupported("assignment inside an expression".into())),
            Expr::Index(base, key) => self.index(base, key.as_deref()),
            Expr::Throw(inner) => {
                let message = match &**inner {
                    Expr::New(_, args) => match args.first() {
                        Some(arg) => {
                            let m = self.text(&arg.value)?;
                            m.code
                        }
                        None => rust_string(""),
                    },
                    _ => return Err(Gap::Unsupported("throwing a value that is not new Exception(..)".into())),
                };
                if let Expr::New(class, _) = &**inner {
                    self.notes.insert(format!("{}: throw new {class} becomes laravel::Error::msg", self.model.name));
                }
                self.fallible = true;
                Ok(V { code: format!("return Err(laravel::Error::msg({message}))"), ty: want.cloned().unwrap_or(Ty::Unit), atom: false, place: false })
            }
            Expr::Match(subject, arms, default) => self.match_expr(subject, arms, default.as_deref(), want),
            Expr::Unsupported(kind) => Err(Gap::Unsupported(kind.clone())),
        }
    }

    fn interp(&mut self, parts: &[Part]) -> Lowered<V> {
        let mut format = String::new();
        let mut args = Vec::new();
        for part in parts {
            match part {
                Part::Text(t) => format.push_str(&t.replace('{', "{{").replace('}', "}}")),
                Part::Expr(e) => {
                    let v = self.expr(e, None)?;
                    let float_sum = v.ty == Ty::Decimal && (is_arithmetic(e) || matches!(e, Expr::Var(name) if self.float_sums.contains(name)));
                    let shown = if float_sum { format!("crate::support::number_string(&{})", v.code) } else { self.display(&v)? };
                    if shown.chars().all(|c| c.is_alphanumeric() || c == '_') {
                        format.push_str(&format!("{{{shown}}}"));
                    } else {
                        format.push_str("{}");
                        args.push(shown);
                    }
                }
            }
        }
        Ok(V::new(format_call(&format, &args), Ty::Str))
    }

    fn display(&mut self, v: &V) -> Lowered<String> {
        match &v.ty {
            Ty::Str | Ty::StrRef | Ty::Int(_) | Ty::Decimal | Ty::Ulid | Ty::Uuid | Ty::Ip => Ok(v.code.clone()),
            Ty::Opt(inner) if **inner == Ty::StrRef => Ok(format!("{}.unwrap_or_default()", v.wrapped())),
            Ty::Opt(inner) if **inner == Ty::Str => Ok(format!("{}.as_deref().unwrap_or_default()", v.wrapped())),
            Ty::Opt(inner) if matches!(**inner, Ty::Int(_) | Ty::Decimal) => Ok(format!(
                "{}.as_ref().map(ToString::to_string).unwrap_or_default()",
                v.wrapped()
            )),
            Ty::Bool => Ok(format!("if {} {{ \"1\" }} else {{ \"\" }}", v.code)),
            other => Err(Gap::Untyped(format!("{other} in a string"))),
        }
    }

    pub(crate) fn text(&mut self, e: &Expr) -> Lowered<V> {
        let v = self.expr(e, Some(&Ty::Str))?;
        match &v.ty {
            Ty::Str | Ty::StrRef => Ok(v),
            Ty::Opt(inner) if matches!(**inner, Ty::Str | Ty::StrRef) => Ok(V {
                code: if **inner == Ty::StrRef {
                    format!("{}.unwrap_or_default()", v.wrapped())
                } else {
                    format!("{}.as_deref().unwrap_or_default()", v.wrapped())
                },
                ty: Ty::StrRef,
                atom: true,
                place: false,
            }),
            Ty::Int(_) | Ty::Decimal | Ty::Ulid | Ty::Uuid => {
                Ok(V::new(format!("{}.to_string()", v.wrapped()), Ty::Str))
            }
            other => Err(Gap::Untyped(format!("{other} used as a string"))),
        }
    }

    fn prop(&mut self, recv: &Expr, name: &str, nullsafe: bool) -> Lowered<V> {
        if let Expr::Var(var) = recv
            && let Some(v) = self.narrowed.get(&format!("{var}->{name}"))
        {
            return Ok(v.clone());
        }
        if matches!(recv, Expr::Var(v) if v == "this") {
            self.this()?;
            if let Some(v) = self.narrowed.get(name) {
                return Ok(v.clone());
            }
            if let Some((rust, ty)) = self.model.field(name) {
                return Ok(V::place(format!("{}.{rust}", self.this_name()), ty));
            }
            if let Some(rel) = self.model.relation(name) {
                return self.loaded(rel);
            }
            let model = self.model.name.clone();
            if let Some(sig) = self.other_signature(&model, &format!("attr:{}", snake(name)))? {
                return self.call_signature(&sig, Vec::new());
            }
            return Err(Gap::Unbound(format!("{}::${name}", self.model.name)));
        }
        let _ = nullsafe;
        if let Expr::Var(var) = recv
            && let Some((v, _)) = self.local_reads.get(&(var.clone(), name.to_owned()))
        {
            return Ok(v.clone());
        }
        let owner = self.expr(recv, None)?;
        match owner.ty.clone() {
            Ty::Enum(_) if name == "value" => return Ok(V::new(format!("{}.value()", owner.wrapped()), Ty::StrRef)),
            Ty::Opt(inner) if matches!(*inner, Ty::Enum(_)) && name == "value" => {
                return Ok(V::new(format!("{}.map(|e| e.value())", owner.wrapped()), Ty::Opt(Box::new(Ty::StrRef))));
            }
            _ => {}
        }
        match owner.ty.clone() {
            Ty::Model(model) => {
                let info = self.schema.model(&model).ok_or_else(|| Gap::Unbound(model.clone()))?;
                if let Some(rel) = info.relation(name).cloned() {
                    return self.loaded_on(&owner.wrapped(), info, &rel);
                }
                if info.field(name).is_some()
                    && let Some(sig) = self.signatures.get(&format!("{model}::attr:{name}")).cloned()
                    && sig.receiver == Receiver::Ref
                {
                    return self.call_on(&sig, Vec::new(), &format!("{}.", owner.wrapped()));
                }
                if let Some((rust, ty)) = info.field(name) {
                    return Ok(V::place(format!("{}.{rust}", owner.wrapped()), ty));
                }
                match self.other_signature(&model, &format!("attr:{name}"))? {
                    Some(sig) if sig.receiver == Receiver::Ref => self.call_on(&sig, Vec::new(), &format!("{}.", owner.wrapped())),
                    _ => Err(Gap::Unbound(format!("{model}::${name}"))),
                }
            }
            Ty::Opt(inner) if matches!(*inner, Ty::Model(_)) => {
                let Ty::Model(model) = *inner else { unreachable!() };
                let info = self.schema.model(&model).ok_or_else(|| Gap::Unbound(model.clone()))?;
                if let Some(rel) = info.relation(name).cloned() {
                    let inner = self.loaded_on("m", info, &rel);
                    let inner = inner?;
                    let (method, ty) = match inner.ty.clone() {
                        ty @ Ty::Opt(_) => ("and_then", ty),
                        other => ("map", Ty::Opt(Box::new(other))),
                    };
                    let some = if method == "and_then" { inner.code.clone() } else { format!("Some({})", inner.code) };
                    let scrutinee = if owner.place { format!("{}.as_ref()", owner.code) } else { owner.wrapped() };
                    return Ok(V::new(
                        format!("match {scrutinee} {{\n    Some(m) => {some},\n    None => None,\n}}"),
                        if method == "and_then" { ty } else { ty },
                    ));
                }
                let Some((rust, ty)) = info.field(name) else {
                    let sig = self
                        .other_signature(&model, &format!("attr:{name}"))?
                        .filter(|s| s.receiver == Receiver::Ref)
                        .ok_or_else(|| Gap::Unbound(format!("{model}::${name}")))?;
                    let call = self.call_on(&sig, Vec::new(), "m.")?;
                    let (method, ty) = match sig.ret.clone() {
                        ty @ Ty::Opt(_) => ("and_then", ty),
                        other => ("map", Ty::Opt(Box::new(other))),
                    };
                    if sig.is_async {
                        let some = if method == "and_then" { call.code.clone() } else { format!("Some({})", call.code) };
                        return Ok(V::new(format!("match {}.as_ref() {{\n    Some(m) => {some},\n    None => None,\n}}", owner.wrapped()), ty));
                    }
                    return Ok(V::new(format!("{}.as_ref().{method}(|m| {})", owner.wrapped(), call.code), ty));
                };
                if ty == Ty::Str {
                    return Ok(V::new(format!("{}.as_ref().map(|m| m.{rust}.as_str())", owner.wrapped()), Ty::Opt(Box::new(Ty::StrRef))));
                }
                let read = if ty.is_copy() { format!("m.{rust}") } else { format!("m.{rust}.clone()") };
                let (method, ty) = match ty {
                    Ty::Opt(_) => ("and_then", ty),
                    other => ("map", Ty::Opt(Box::new(other))),
                };
                Ok(V::new(format!("{}.as_ref().{method}(|m| {read})", owner.wrapped()), ty))
            }
            other => Err(Gap::Untyped(format!("property ->{name} of {other}"))),
        }
    }

    fn loaded(&mut self, rel: &Rel) -> Lowered<V> {
        let model = self.model;
        self.loaded_on("self", model, rel)
    }

    fn loaded_on(&mut self, owner: &str, model: &ModelInfo, rel: &Rel) -> Lowered<V> {
        self.notes.insert(format!("reads {}::{} loaded", model.name, rel.field));
        let ty = match rel.kind.as_str() {
            "BelongsTo" if rel.nullable => Ty::Opt(Box::new(Ty::Model(rel.related.clone()))),
            "BelongsTo" => Ty::Model(rel.related.clone()),
            "HasOne" | "MorphOne" => Ty::Opt(Box::new(Ty::Model(rel.related.clone()))),
            "HasMany" | "BelongsToMany" | "MorphMany" | "HasManyThrough" => Ty::Models(rel.related.clone()),
            _ => return Err(Gap::Unsupported(format!("reading loaded {} relation", rel.kind))),
        };
        let field = &rel.field;
        let (helper, query) = match rel.kind.as_str() {
            "HasMany" | "BelongsToMany" | "MorphMany" | "HasManyThrough" => ("relation_list", "get"),
            "BelongsTo" if !rel.nullable => ("relation", "first_or_fail"),
            _ => ("relation", "first"),
        };
        let load = format!("{helper}({owner}.{field}.try_loaded(), {owner}.{field}().{query}()).await?");
        self.uses.insert(format!("crate::support::{helper}"));
        self.is_async = true;
        if owner != "self" && !self.hoisted.iter().any(|(l, _)| l == owner) {
            return Ok(V::new(load, ty));
        }
        let local = if owner == "self" { field.clone() } else { format!("{owner}_{field}") };
        if !self.hoisted.iter().any(|(l, _)| *l == local) {
            self.hoisted.push((local.clone(), load));
        }
        self.is_async = true;
        Ok(V::place(local, ty))
    }

    fn call_args(&mut self, sig: &Signature, args: &[Arg]) -> Lowered<Vec<V>> {
        let mut slots: Vec<Option<&Expr>> = vec![None; sig.params.len()];
        for (i, arg) in args.iter().enumerate() {
            let index = match &arg.name {
                Some(name) => sig
                    .php_params
                    .iter()
                    .position(|p| p == name)
                    .ok_or_else(|| Gap::Unbound(format!("{}() argument {name}", sig.name)))?,
                None => i,
            };
            let slot = slots
                .get_mut(index)
                .ok_or_else(|| Gap::Unsupported(format!("{}() with extra arguments", sig.name)))?;
            *slot = Some(&arg.value);
        }
        let mut values = Vec::new();
        for (i, slot) in slots.into_iter().enumerate() {
            let expr = match slot {
                Some(e) => e,
                None => sig.defaults[i]
                    .as_ref()
                    .ok_or_else(|| Gap::Unsupported(format!("{}() missing an argument", sig.name)))?,
            };
            let ty = sig.params[i].1.clone();
            if ty == Ty::Unit {
                continue;
            }
            if matches!(ty.base(), Ty::Int(_) | Ty::Bool | Ty::Float) {
                self.refine_param(expr, &ty);
            }
            if sig.nonnull.get(i).copied().unwrap_or(false)
                && !ty.is_opt()
                && let Ok(v) = self.expr(expr, None)
                && let Ty::Opt(inner) = &v.ty
                && (inner.owned() == ty.owned() || (inner.is_str() && ty.is_str()))
            {
                self.fallible = true;
                let source = if inner.is_str() { format!("{}.as_deref()", v.wrapped()) } else { v.wrapped() };
                let unwrapped = format!("{source}.ok_or_else(|| laravel::Error::msg(\"TypeError: {}(): Argument #{} must not be null\"))?", sig.name, i + 1);
                values.push(V::new(unwrapped, if inner.is_str() { Ty::StrRef } else { (**inner).clone() }));
                continue;
            }
            if ty == Ty::StrRef
                && let Ok(v) = self.expr(expr, None)
                && matches!(&v.ty, Ty::Opt(inner) if inner.is_str())
            {
                self.notes.insert(format!("{}: null passed to {}() reads as empty text", self.model.name, sig.name));
                values.push(V::new(format!("{}.as_deref().unwrap_or_default()", v.wrapped()), Ty::StrRef));
                continue;
            }
            values.push(self.arg_value(expr, &ty)?);
        }
        Ok(values)
    }

    fn arg_value(&mut self, expr: &Expr, ty: &Ty) -> Lowered<V> {
        let items = match expr {
            Expr::Array(items) => Some(items),
            Expr::Cast(t, inner) if t == "object" => match &**inner {
                Expr::Array(items) => Some(items),
                _ => None,
            },
            _ => None,
        };
        let target = match ty {
            Ty::Opt(inner) => match &**inner {
                Ty::Model(m) => Some((m.clone(), true)),
                _ => None,
            },
            Ty::Model(m) => Some((m.clone(), false)),
            _ => None,
        };
        if let (Some(items), Some((name, optional))) = (items, target)
            && let Some(info) = self.schema.model(&name).filter(|i| i.plain)
        {
            let mut given: BTreeMap<String, &Expr> = BTreeMap::new();
            for (k, v) in items {
                let Some(Expr::Str(k)) = k else { return Err(Gap::Untyped("array key".into())) };
                if info.field(k).is_none() {
                    return Err(Gap::Unbound(format!("{name} has no field `{k}`")));
                }
                given.insert(k.clone(), v);
            }
            let mut fields = Vec::new();
            for (php, (rust, fty)) in &info.fields {
                let value = match given.get(php) {
                    Some(v) => {
                        let v = self.expr(v, Some(fty))?;
                        let v = self.coerce(v, fty)?;
                        v.owned()
                    }
                    None if fty.is_opt() => continue,
                    None => return Err(Gap::Untyped(format!("{name} needs `{php}`"))),
                };
                fields.push(format!("{rust}: {value}"));
            }
            if fields.len() < info.fields.len() {
                fields.push("..Default::default()".into());
            }
            let path = self.schema.path(&name);
            self.uses.insert(path);
            let literal = format!("{name} {{ {} }}", fields.join(", "));
            return Ok(if optional { V::new(format!("Some({literal})"), ty.clone()) } else { V::new(literal, ty.clone()) });
        }
        self.expr(expr, Some(ty))
    }

    fn call_signature(&mut self, sig: &Signature, args: Vec<V>) -> Lowered<V> {
        let recv = if sig.receiver == Receiver::None { "Self::".to_string() } else { format!("{}.", self.this_name()) };
        self.call_on(sig, args, &recv)
    }

    fn other_signature(&self, model: &str, key: &str) -> Lowered<Option<Signature>> {
        if let Some(sig) = self.signatures.get(&format!("{model}::{key}")) {
            return Ok(Some(sig.clone()));
        }
        if self.schema.model(model).is_some_and(|m| m.declared.contains(key)) {
            return Err(Gap::Pending(format!("{model}::{}", key.trim_start_matches("attr:"))));
        }
        Ok(None)
    }

    fn call_on(&mut self, sig: &Signature, args: Vec<V>, recv: &str) -> Lowered<V> {
        if sig.receiver == Receiver::Mut && (recv.starts_with("self") || recv.starts_with("Self") || recv.starts_with("this")) {
            return Err(Gap::Unsupported("call to a mutating method".into()));
        }
        let mut lowered = Vec::new();
        for (i, (v, (_, ty))) in args.into_iter().zip(sig.params.iter().filter(|(_, t)| *t != Ty::Unit)).enumerate() {
            let temporary = v.ty == Ty::Str && !v.place;
            let v = self.coerce(v, ty)?;
            if temporary && *ty == Ty::StrRef {
                lowered.push(format!("&{}", v.wrapped()));
                continue;
            }
            let owned = sig.owned.get(i).copied().unwrap_or(false);
            let code = match ty {
                Ty::Opt(inner) if matches!(**inner, Ty::Model(_)) && !owned => {
                    let borrowed_param = self.params.iter().any(|p| p.rust == v.code && p.ty == v.ty) && !self.owned_params.iter().any(|p| ident(p) == v.code);
                    if v.code == "None" || borrowed_param { v.code.clone() } else { format!("{}.as_ref()", v.wrapped()) }
                }
                _ if owned => v.owned(),
                Ty::Model(_) if !v.place => format!("&{}", v.wrapped()),
                Ty::Model(_) | Ty::StrRef => v.borrowed(),
                _ if !ty.is_copy() => v.owned(),
                _ => v.code.clone(),
            };
            lowered.push(code);
        }
        if sig.ambient {
            self.ambient = true;
            lowered.push("auth_user".into());
        }
        if sig.ambient_request {
            self.ambient_request = true;
            lowered.push("request".into());
        }
        if sig.ambient_session {
            self.ambient_session = true;
            lowered.push("session".into());
        }
        let mut code = format!("{recv}{}({})", sig.name, lowered.join(", "));
        if sig.is_async {
            self.is_async = true;
            let simple = |text: &str| {
                let text = text.trim_start_matches('&');
                let text = text.strip_suffix(".as_ref()").or_else(|| text.strip_suffix(".clone()")).unwrap_or(text);
                !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':'))
            };
            if lowered.iter().all(|a| simple(a)) && (recv.is_empty() || simple(recv.trim_end_matches('.'))) {
                code = format!("crate::support::boxed(|| {code})");
            }
            code.push_str(".await?");
        } else if sig.fallible {
            self.fallible = true;
            code.push('?');
        }
        Ok(V::new(code, sig.ret.clone()))
    }

    fn method(&mut self, recv: &Expr, name: &str, args: &[Arg]) -> Lowered<V> {
        if let Some(hook) = self.hook
            && let Some(lowered) = hook.method(self, recv, name, args)
        {
            return lowered;
        }
        if matches!(recv, Expr::Var(v) if v == "this") {
            self.this()?;
            if let Some(rel) = self.model.relation(name) {
                let related = self.schema.model(&rel.related).ok_or_else(|| Gap::Unbound(rel.related.clone()))?;
                if !args.is_empty() {
                    return Err(Gap::Unsupported("relation call with arguments".into()));
                }
                self.uses.insert(self.schema.path(&related.name));
                let call = format!("self.{}()", rel.field);
                let call = if matches!(rel.kind.as_str(), "HasMany" | "HasOne" | "MorphMany" | "MorphOne" | "BelongsTo") { call } else { format!("laravel::db::Builder::clone(&{call})") };
                return Ok(V::new(call, Ty::Query(related.name.clone())));
            }
            if self.model.is_raw_relation(name) {
                return Err(Gap::Unbound(format!("{}::{name}() relation without a scaffold field", self.model.name)));
            }
            let Some(sig) = self.signatures.get(&format!("{}::{name}", self.model.name)).cloned() else {
                return Err(Gap::Pending(format!("{}::{name}", self.model.name)));
            };
            let values = self.call_args(&sig, args)?;
            return self.call_signature(&sig, values);
        }
        let receiver = self.expr(recv, None)?;
        if name == "exists" && args.is_empty() {
            match &receiver.ty {
                Ty::Opt(inner) if matches!(**inner, Ty::Model(_)) => return Ok(V::new(format!("{}.is_some()", receiver.wrapped()), Ty::Bool)),
                Ty::Model(_) => return Ok(V::new("true", Ty::Bool)),
                _ => {}
            }
        }
        if let Ty::Model(model) | Ty::Enum(model) = &receiver.ty
            && let Some(sig) = self.other_signature(model, name)?
            && (sig.receiver == Receiver::Ref || (sig.receiver == Receiver::Mut && receiver.place && matches!(recv, Expr::Var(_))))
        {
            if sig.receiver == Receiver::Mut {
                self.mut_locals.insert(receiver.code.clone());
            }
            let values = self.call_args(&sig, args)?;
            return self.call_on(&sig, values, &format!("{}.", receiver.wrapped()));
        }
        if let Ty::Model(model) = &receiver.ty
            && name == "fresh"
            && args.is_empty()
            && let Some(info) = self.schema.model(model).filter(|i| i.is_model)
        {
            let (key, key_ty) = info.field(&info.key).ok_or_else(|| Gap::Unbound(format!("{model} key")))?;
            let key = if key_ty.is_copy() { format!("{}.{key}", receiver.wrapped()) } else { format!("{}.{key}.clone()", receiver.wrapped()) };
            self.is_async = true;
            return Ok(V::new(format!("{}::find({key}).await?", self.schema.path(model)), Ty::Opt(Box::new(Ty::Model(model.clone())))));
        }
        if let Ty::Model(model) = receiver.ty.base()
            && self.schema.model(model).and_then(|m| m.scope.as_ref()).is_some_and(|s| s.soft_deletes())
            && matches!(name, "delete" | "forceDelete" | "restore" | "trashed")
        {
            if !args.is_empty() {
                return Err(Gap::Unsupported(format!("{name}() with arguments")));
            }
            if name == "trashed" {
                return Ok(V::new(format!("{}.trashed()", receiver.wrapped()), Ty::Bool));
            }
            if !receiver.place || matches!(receiver.ty, Ty::Opt(_)) {
                return Err(Gap::Unsupported(format!("{name}() on a soft-deleting model that isn't a local")));
            }
            self.is_async = true;
            let call = match name {
                "delete" => "soft_delete",
                "forceDelete" => "delete",
                _ => "restore",
            };
            return Ok(V::new(format!("{}.{call}().await?", receiver.code), Ty::Unit));
        }
        match receiver.ty.clone() {
            Ty::Query(model) => self.query_method(receiver, &model, name, args),
            Ty::Zoned | Ty::Timestamp | Ty::Date => self.date_method(receiver, name, args),
            Ty::Models(model) => self.collection_method(receiver, &model, name, args),
            Ty::List(inner) => self.list_method(receiver, &inner, name, args),
            Ty::Map(_, _) if matches!(name, "all" | "toArray") && args.is_empty() => Ok(receiver),
            Ty::Opt(inner) if matches!(*inner, Ty::Models(_)) => {
                let Ty::Models(model) = *inner else { unreachable!() };
                let item = V::place("items", Ty::Models(model.clone()));
                let inner = self.collection_method(item, &model, name, args)?;
                let (method, ty) = match inner.ty.clone() {
                    ty @ Ty::Opt(_) => ("and_then", ty),
                    other => ("map", Ty::Opt(Box::new(other))),
                };
                if inner.code.contains(".await") || inner.code.contains('?') {
                    let some = if method == "map" { format!("Some({})", inner.code) } else { inner.code.clone() };
                    return Ok(V::new(format!("match {} {{\n    Some(items) => {some},\n    None => None,\n}}", receiver.wrapped()), ty));
                }
                Ok(V::new(format!("{}.{method}(|items| {})", receiver.wrapped(), inner.code), ty))
            }
            Ty::Other(t) if t == bind::REQUEST => {
                let binding = bind::REQUEST_METHODS
                    .iter()
                    .filter(|b| b.php == name)
                    .min_by_key(|b| b.args.len() != args.len())
                    .ok_or_else(|| Gap::Unbound(format!("Request::{name}()")))?;
                if args.len() != binding.args.len() {
                    return Err(Gap::Unsupported(format!("Request::{name}() arity")));
                }
                let mut values = Vec::new();
                for (arg, kind) in args.iter().zip(binding.args) {
                    values.push(self.arg(&arg.value, *kind)?);
                }
                Ok(self.apply(binding, Some(&receiver), &values))
            }
            other => Err(Gap::Unbound(format!("{other}::{name}()"))),
        }
    }

    fn list_method(&mut self, receiver: V, element: &Ty, name: &str, args: &[Arg]) -> Lowered<V> {
        let list = receiver.wrapped();
        let closure = |args: &[Arg]| match args {
            [Arg { value: Expr::Closure(c), .. }] => match (&c.params.as_slice(), &c.body) {
                ([p], Body::Expr(e)) => Some((p.name.clone(), (**e).clone())),
                ([p], Body::Block(b)) => match b.as_slice() {
                    [Stmt::Return(Some(e))] => Some((p.name.clone(), e.clone())),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        };
        match (name, args) {
            ("all" | "toArray" | "values", []) => Ok(receiver),
            ("count", []) => Ok(V::new(format!("{list}.len()"), Ty::Int("usize"))),
            ("isEmpty", []) => Ok(V::new(format!("{list}.is_empty()"), Ty::Bool)),
            ("isNotEmpty", []) => Ok(V::op(format!("!{list}.is_empty()"), Ty::Bool)),
            ("first", []) => Ok(V::new(format!("{list}.first().cloned()"), Ty::Opt(Box::new(element.clone())))),
            ("map" | "filter" | "mapWithKeys", _) => {
                let (param, body) = closure(args).ok_or_else(|| Gap::Unsupported(format!("{name} closure")))?;
                let item = ident(&param);
                self.scopes.push(BTreeMap::new());
                let binding = if element.is_copy() { format!("&{item}") } else { item.clone() };
                self.declare(&param, V::place(item.clone(), element.clone()));
                let result = match (name, &body) {
                    ("mapWithKeys", Expr::Array(items)) if items.len() == 1 && items[0].0.is_some() => {
                        let (k, v) = &items[0];
                        let k = self.expr(k.as_ref().expect("checked"), None);
                        let v = self.expr(v, None);
                        match (k, v) {
                            (Ok(k), Ok(v)) => Ok(V::new(
                                format!("{list}.iter().map(|{binding}| ({}, {})).collect::<indexmap::IndexMap<_, _>>()", k.owned(), v.owned()),
                                Ty::Map(Box::new(k.ty.owned()), Box::new(v.ty.owned())),
                            )),
                            (Err(e), _) | (_, Err(e)) => Err(e),
                        }
                    }
                    ("mapWithKeys", _) => Err(Gap::Unsupported("mapWithKeys closure that is not one pair".into())),
                    ("map", _) => self.expr(&body, None).map(|v| {
                        V::new(format!("{list}.iter().map(|{binding}| {}).collect::<Vec<_>>()", v.owned()), Ty::List(Box::new(v.ty.owned())))
                    }),
                    _ => self.expr(&body, Some(&Ty::Bool)).and_then(|v| {
                        let t = self.truthy(&v)?;
                        Ok(V::new(format!("{list}.iter().filter(|{binding}| {t}).cloned().collect::<Vec<_>>()"), Ty::List(Box::new(element.clone()))))
                    }),
                };
                self.scopes.pop();
                result
            }
            _ => Err(Gap::Unbound(format!("Collection::{name}()"))),
        }
    }

    fn collection_method(&mut self, receiver: V, model: &str, name: &str, args: &[Arg]) -> Lowered<V> {
        let list = receiver.wrapped();
        let filtered = list.strip_suffix(".cloned().collect::<Vec<_>>()").and_then(|head| {
            let at = head.rfind(".iter().filter(|m| ")?;
            let test = head[at + ".iter().filter(|m| ".len()..].strip_suffix(')')?;
            let balanced = |t: &str| t.matches('(').count() == t.matches(')').count() && t.matches('{').count() == t.matches('}').count();
            (balanced(test) && balanced(&head[..at])).then(|| (head[..at].to_owned(), test.to_owned()))
        });
        match (name, args, &filtered) {
            ("first", [], Some((source, test))) => {
                return Ok(V::new(format!("{source}.iter().find(|m| {test}).cloned()"), Ty::Opt(Box::new(Ty::Model(model.to_owned())))));
            }
            ("isEmpty" | "isNotEmpty", [], Some((source, test))) => {
                let negate = if name == "isEmpty" { "!" } else { "" };
                return Ok(V::op(format!("{negate}{source}.iter().any(|m| {test})"), Ty::Bool));
            }
            _ => {}
        }
        match (name, args) {
            ("count", []) => Ok(V::new(format!("{list}.len()"), Ty::Int("usize"))),
            ("first", []) => Ok(V::new(format!("{list}.first().cloned()"), Ty::Opt(Box::new(Ty::Model(model.to_owned()))))),
            ("filter" | "map" | "contains" | "every", [Arg { value: Expr::Closure(closure), .. }]) => {
                let [param] = closure.params.as_slice() else {
                    return Err(Gap::Unsupported(format!("{name} closure parameters")));
                };
                let body = match &closure.body {
                    Body::Expr(e) => (**e).clone(),
                    Body::Block(stmts) => match stmts.as_slice() {
                        [Stmt::Return(Some(e))] => e.clone(),
                        _ => return Err(Gap::Unsupported(format!("{name} closure with statements"))),
                    },
                };
                let item = ident(&param.name);
                self.scopes.push(BTreeMap::new());
                self.declare(&param.name, V::place(item.clone(), Ty::Model(model.to_owned())));
                let value = self.expr(&body, None);
                self.scopes.pop();
                let value = value?;
                match name {
                    "map" => {
                        let ty = match &value.ty {
                            Ty::Model(m) => Ty::Models(m.clone()),
                            other => Ty::List(Box::new(other.owned())),
                        };
                        Ok(V::new(format!("{list}.iter().map(|{item}| {}).collect::<Vec<_>>()", value.owned()), ty))
                    }
                    _ => {
                        let test = self.truthy(&value)?;
                        match name {
                            "filter" if test.contains(".await") => Ok(V::new(
                                format!("{{\n    let mut kept = Vec::new();\n    for {item} in {list}.iter() {{\n        if {test} {{\n            kept.push({item}.clone());\n        }}\n    }}\n    kept\n}}"),
                                Ty::Models(model.to_owned()),
                            )),
                            "filter" => Ok(V::new(
                                format!("{list}.iter().filter(|{item}| {test}).cloned().collect::<Vec<_>>()"),
                                Ty::Models(model.to_owned()),
                            )),
                            "contains" => Ok(V::new(format!("{list}.iter().any(|{item}| {test})"), Ty::Bool)),
                            _ => Ok(V::new(format!("{list}.iter().all(|{item}| {test})"), Ty::Bool)),
                        }
                    }
                }
            }
            ("firstWhere", [column, value]) => {
                let filtered = self.collection_method(receiver, model, "where", &[column.clone(), value.clone()])?;
                self.collection_method(filtered, model, "first", &[])
            }
            ("where", [Arg { value: Expr::Str(column), .. }, value]) => {
                let info = self.schema.model(model).ok_or_else(|| Gap::Unbound(model.to_owned()))?;
                let (field, fty) = info.field(column).ok_or_else(|| Gap::Unbound(format!("{model}::${column}")))?;
                let v = self.enum_value(&value.value, fty.base())?;
                if v.code.contains('?') {
                    self.scopes.push(BTreeMap::new());
                    self.declare("__wanted", V { code: "wanted".into(), atom: true, place: true, ty: v.ty.clone() });
                    let done = self.collection_method(receiver.clone(), model, name, &[Arg { name: None, value: Expr::Str(column.clone()) }, Arg { name: None, value: Expr::Var("__wanted".into()) }]);
                    self.scopes.pop();
                    let done = done?;
                    return Ok(V { code: format!("{{\n    let wanted = {};\n    {}\n}}", v.code, done.code), atom: true, ..done });
                }
                let test = match (&fty, &v.ty) {
                    (Ty::Str, Ty::StrRef) | (Ty::Str, Ty::Str) => format!("m.{field} == {}", v.code),
                    (Ty::Opt(i), Ty::StrRef) if **i == Ty::Str => format!("m.{field}.as_deref() == Some({})", v.code),
                    (Ty::Opt(i), Ty::Opt(j)) if **i == Ty::Str && **j == Ty::StrRef => format!("m.{field}.as_deref() == {}", v.code),
                    (Ty::Opt(i), b) if **i == *b && b.is_copy() => format!("m.{field} == Some({})", v.code),
                    (a, Ty::Opt(j)) if **j == *a && a.is_copy() => format!("Some(m.{field}) == {}", v.code),
                    (Ty::Str, Ty::Opt(j)) if **j == Ty::StrRef => format!("Some(m.{field}.as_str()) == {}", v.code),
                    (a, b) if a == b && a.is_copy() => format!("m.{field} == {}", v.code),
                    (Ty::Int(_), Ty::Opt(j)) if matches!(**j, Ty::Str | Ty::StrRef) => format!("{}.as_deref().is_some_and(|v| v == m.{field}.to_string())", v.wrapped()),
                    (a, b) => return Err(Gap::Untyped(format!("Collection::where of {a} with {b}"))),
                };
                if let Some((source, previous)) = &filtered {
                    return Ok(V::new(format!("{source}.iter().filter(|m| {previous} && {test}).cloned().collect::<Vec<_>>()"), Ty::Models(model.to_owned())));
                }
                Ok(V::new(format!("{list}.iter().filter(|m| {test}).cloned().collect::<Vec<_>>()"), Ty::Models(model.to_owned())))
            }
            ("value" | "pluck", [Arg { value: Expr::Str(column), .. }]) => {
                let info = self.schema.model(model).ok_or_else(|| Gap::Unbound(model.to_owned()))?;
                let (field, fty) = info.field(column).ok_or_else(|| Gap::Unbound(format!("{model}::${column}")))?;
                let read = if fty.is_copy() { format!("m.{field}") } else { format!("m.{field}.clone()") };
                if name == "value" {
                    let (method, ty) = match fty.clone() {
                        ty @ Ty::Opt(_) => ("and_then", ty),
                        other => ("map", Ty::Opt(Box::new(other))),
                    };
                    return Ok(V::new(format!("{list}.first().{method}(|m| {read})"), ty));
                }
                Ok(V::new(format!("{list}.iter().map(|m| {read}).collect::<Vec<_>>()"), Ty::Other(format!("Vec<{fty}>"))))
            }
            ("isEmpty", []) => Ok(V::new(format!("{list}.is_empty()"), Ty::Bool)),
            ("isNotEmpty", []) => Ok(V::op(format!("!{list}.is_empty()"), Ty::Bool)),
            ("sum", [Arg { value: Expr::Closure(closure), .. }]) => {
                let [param] = closure.params.as_slice() else {
                    return Err(Gap::Unsupported("sum closure parameters".into()));
                };
                let body = match &closure.body {
                    Body::Expr(e) => e.clone(),
                    Body::Block(stmts) => match stmts.as_slice() {
                        [Stmt::Return(Some(e))] => Box::new(e.clone()),
                        _ => return Err(Gap::Unsupported("sum closure with statements".into())),
                    },
                };
                let body = &body;
                let item = ident(&param.name);
                self.scopes.push(BTreeMap::new());
                self.declare(&param.name, V::place(item.clone(), Ty::Model(model.to_owned())));
                let value = self.expr(body, None);
                self.scopes.pop();
                let value = value?;
                if !value.ty.is_number() {
                    return Err(Gap::Untyped(format!("sum of {}", value.ty)));
                }
                let ty = value.ty.clone();
                if value.code.contains(".await") || value.code.contains('?') {
                    return Ok(V::new(format!("{{\n    let mut total = {ty}::default();\n    for {item} in {list}.iter() {{\n        total += {};\n    }}\n    total\n}}", value.code), ty));
                }
                Ok(V::new(format!("{list}.iter().map(|{item}| {}).sum::<{ty}>()", value.code), ty))
            }
            ("sum", [Arg { value: Expr::Str(column), .. }]) => {
                let info = self.schema.model(model).ok_or_else(|| Gap::Unbound(model.to_owned()))?;
                let (field, ty) = info.field(column).ok_or_else(|| Gap::Unbound(format!("{model}::${column}")))?;
                if !ty.is_number() {
                    return Err(Gap::Untyped(format!("sum of {ty}")));
                }
                let read = if ty.is_copy() { format!("m.{field}") } else { format!("&m.{field}") };
                Ok(V::new(format!("{list}.iter().map(|m| {read}).sum::<{ty}>()"), ty))
            }
            _ => Err(Gap::Unbound(format!("Collection::{name}()"))),
        }
    }

    fn date_method(&mut self, receiver: V, name: &str, args: &[Arg]) -> Lowered<V> {
        if let Some((sign, unit)) = month_shift(name) {
            let receiver = match receiver.ty {
                Ty::Zoned => receiver,
                Ty::Timestamp => V::new(format!("{}.to_zoned_datetime(crate::clock::time_zone())", receiver.wrapped()), Ty::Zoned),
                _ => return Err(Gap::Unbound(format!("{}::{name}()", receiver.ty))),
            };
            let amount = match args {
                [] => "1".to_owned(),
                [arg] => {
                    let v = self.arg(&arg.value, bind::Arg::Int)?;
                    v.wrapped()
                }
                _ => return Err(Gap::Unsupported(format!("{name}() arity"))),
            };
            let months = if unit == "year" { format!("{sign}{amount} * 12") } else { format!("{sign}{amount}") };
            self.fallible = true;
            return Ok(V::new(format!("crate::support::add_months_with_overflow(&{}, {months})?", receiver.wrapped()), Ty::Zoned));
        }
        if matches!(name, "startOfDay" | "endOfDay") && args.is_empty() {
            return match receiver.ty {
                Ty::Zoned => {
                    self.fallible = true;
                    let method = if name == "startOfDay" { "start_of_day" } else { "end_of_day" };
                    Ok(V::new(format!("{}.{method}()?", receiver.wrapped()), Ty::Zoned))
                }
                Ty::Date if name == "startOfDay" => Ok(receiver),
                Ty::Timestamp => {
                    self.fallible = true;
                    let method = if name == "startOfDay" { "start_of_day" } else { "end_of_day" };
                    Ok(V::new(format!("{}.to_zoned_datetime(crate::clock::time_zone()).{method}()?", receiver.wrapped()), Ty::Zoned))
                }
                ref other => Err(Gap::Unbound(format!("{other}::{name}()"))),
            };
        }
        if name == "format" {
            let [Arg { value: Expr::Str(php), .. }] = args else {
                return Err(Gap::Untyped("date format".into()));
            };
            let format = bind::date_format(php).ok_or_else(|| Gap::Unbound(format!("date format '{php}'")))?;
            self.uses.insert("laravel::time::Dates as _".into());
            return Ok(V::new(format!("{}.format({})", receiver.wrapped(), rust_string(&format)), Ty::Str));
        }
        if name.starts_with("sub") || name.starts_with("add") {
            if let [arg] = args {
                let amount = self.expr(&arg.value, Some(&Ty::Int("i64")))?;
                if amount.ty == Ty::Duration && name.ends_with("Minutes") {
                    let op = if name.starts_with("sub") { "-" } else { "+" };
                    let base = if receiver.ty == Ty::Zoned && receiver.place {
                        format!("&{}", receiver.code)
                    } else {
                        receiver.wrapped()
                    };
                    return Ok(V::op(format!("{base} {op} {}", amount.code), receiver.ty.clone()));
                }
            }
        }
        let binding = bind::DATE_METHODS
            .iter()
            .find(|b| b.php == name)
            .ok_or_else(|| Gap::Unbound(format!("Carbon::{name}()")))?;
        let receiver_ty = receiver.ty.clone();
        let mut values = Vec::new();
        for (arg, kind) in args.iter().zip(binding.args) {
            let v = match kind {
                bind::Arg::Same => {
                    let v = self.expr(&arg.value, Some(&receiver_ty))?;
                    self.coerce(v, &receiver_ty)?
                }
                _ => self.arg(&arg.value, *kind)?,
            };
            values.push(v);
        }
        if values.len() != binding.args.len() {
            return Err(Gap::Unsupported(format!("Carbon::{name}() arity")));
        }
        Ok(self.apply(binding, Some(&receiver), &values))
    }

    fn apply(&mut self, binding: &Binding, receiver: Option<&V>, values: &[V]) -> V {
        let mut code = binding.rust.to_owned();
        if let Some(r) = receiver {
            code = code.replace("{r}", &r.wrapped());
        }
        for (i, v) in values.iter().enumerate() {
            let rendered = if binding.rust.contains(&format!("{{{i}}}.")) { v.wrapped() } else { v.code.clone() };
            code = code.replace(&format!("{{{i}}}"), &rendered);
        }
        for u in binding.uses {
            self.uses.insert((*u).to_owned());
        }
        let ty = binding.ret.ty(receiver.map(|r| &r.ty), values.first().map(|v| &v.ty));
        let mut v = V::new(code, ty);
        if binding.rust == "{r}" {
            if let Some(r) = receiver {
                v = r.clone();
            }
        }
        if v.ty == Ty::StrRef && receiver.is_none() && values.first().is_some_and(|f| !f.place && f.ty == Ty::Str) {
            v = V::new(format!("{}.to_owned()", v.code), Ty::Str);
        }
        v
    }

    fn arg(&mut self, e: &Expr, kind: bind::Arg) -> Lowered<V> {
        match kind {
            bind::Arg::Text => self.text(e),
            bind::Arg::Int => {
                let v = self.expr(e, Some(&Ty::Int("i64")))?;
                match v.ty {
                    Ty::Int(_) => Ok(v),
                    Ty::Opt(ref inner) if matches!(**inner, Ty::Int(_)) => Ok(V::new(format!("{}.unwrap_or_default()", v.wrapped()), (**inner).clone())),
                    other => Err(Gap::Untyped(format!("{other} where an integer is expected"))),
                }
            }
            bind::Arg::Num => {
                let v = self.expr(e, None)?;
                if v.ty.is_number() { Ok(v) } else { Err(Gap::Untyped(format!("{} where a number is expected", v.ty))) }
            }
            bind::Arg::Same => self.expr(e, None),
        }
    }

    fn static_call(&mut self, class: &str, method: &str, args: &[Arg]) -> Lowered<V> {
        if let Some(hook) = self.hook
            && let Some(lowered) = hook.static_call(self, class, method, args)
        {
            return lowered;
        }
        let short = class.trim_start_matches('\\').rsplit('\\').next().unwrap_or(class);
        if let Some(binding) = bind::STATICS.iter().find(|b| b.php == format!("{short}::{method}")) {
            if args.len() != binding.args.len() {
                return Err(Gap::Unsupported(format!("{short}::{method}() arity")));
            }
            let mut values = Vec::new();
            for (arg, kind) in args.iter().zip(binding.args) {
                values.push(self.arg(&arg.value, *kind)?);
            }
            return Ok(self.apply(binding, None, &values));
        }
        let enum_name = if matches!(short, "self" | "static") && self.model.enum_unit {
            Some(self.model.name.clone())
        } else {
            let key = self.model.aliases.get(short).cloned().unwrap_or_else(|| short.to_owned());
            self.schema.enums.contains_key(&key).then_some(key)
        };
        if let Some(name) = enum_name.filter(|_| matches!(method, "tryFrom" | "from" | "cases")) {
            self.uses.insert(format!("crate::enums::{name}"));
            if method == "cases" {
                return Ok(V::new(format!("{name}::CASES.to_vec()"), Ty::List(Box::new(Ty::Enum(name)))));
            }
            let [arg] = args else { return Err(Gap::Unsupported(format!("{method} arity"))) };
            let v = self.text(&arg.value)?;
            let value = if v.ty == Ty::Str { format!("&{}", v.wrapped()) } else { v.code.clone() };
            if method == "tryFrom" {
                return Ok(V::new(format!("{name}::try_from_value({value})"), Ty::Opt(Box::new(Ty::Enum(name)))));
            }
            self.fallible = true;
            return Ok(V::new(
                format!("{name}::try_from_value({value}).ok_or_else(|| laravel::Error::msg(\"not a valid backing value\"))?"),
                Ty::Enum(name),
            ));
        }
        if short == "Auth" && matches!(method, "check" | "guest" | "id") && args.is_empty() {
            self.ambient = true;
            return Ok(match method {
                "check" => V::new("auth_user.is_some()", Ty::Bool),
                "guest" => V::new("auth_user.is_none()", Ty::Bool),
                _ => V::new("auth_user.map(|user| user.id)", Ty::Opt(Box::new(Ty::Int("u64")))),
            });
        }
        if short == "Cookie" && matches!(method, "has" | "get") {
            let Some(key) = args.first() else { return Err(Gap::Unsupported("Cookie arity".into())) };
            let key = self.text(&key.value)?;
            self.ambient_request = true;
            let read = format!("request.cookie({})", key.code);
            return Ok(if method == "has" {
                V::new(format!("{read}.is_some()"), Ty::Bool)
            } else {
                V::new(read, Ty::Opt(Box::new(Ty::Str)))
            });
        }
        if short == "DB" && method == "transaction" {
            let [Arg { value: Expr::Closure(closure), .. }] = args else {
                return Err(Gap::Unsupported("DB::transaction arity".into()));
            };
            let Body::Block(body) = &closure.body else {
                return Err(Gap::Unsupported("DB::transaction with an arrow closure".into()));
            };
            let returns_value = body.iter().any(|s| matches!(s, Stmt::Return(Some(_))));
            let fallible_before = self.fallible;
            let (saved_returns, saved_ret) = (std::mem::take(&mut self.returns), self.ret.take());
            self.depth += 1;
            self.scopes.push(BTreeMap::new());
            let lines = self.body(body);
            self.scopes.pop();
            self.depth -= 1;
            let returned = std::mem::replace(&mut self.returns, saved_returns);
            self.ret = saved_ret;
            self.fallible = fallible_before;
            self.is_async = true;
            let lines = lines?;
            let ty = match returned.first() {
                Some(t) if returns_value && returned.iter().all(|r| r == t) && matches!(body.last(), Some(Stmt::Return(Some(_)))) => t.owned(),
                _ if returns_value => return Err(Gap::Unsupported("DB::transaction closure with mixed returns".into())),
                _ => Ty::Unit,
            };
            let mut inner: Vec<String> = lines.iter().map(|l| indent(l, 1)).collect();
            if ty == Ty::Unit {
                inner.push("    Ok(())".into());
            }
            return Ok(V::new(format!("laravel::db::transaction(async |_tx| {{\n{}\n}})\n.await?", inner.join("\n")), ty));
        }
        if short == "Auth" && method == "user" && args.is_empty() {
            self.ambient = true;
            return Ok(V::new("auth_user.cloned()", Ty::Opt(Box::new(Ty::Model("User".into())))));
        }
        if short == "Cache" && matches!(method, "flush" | "forget") {
            self.is_async = true;
            if method == "flush" && args.is_empty() {
                return Ok(V::new("laravel::cache::flush().await?", Ty::Unit));
            }
            if let [key] = args {
                let key = self.text(&key.value)?;
                return Ok(V::new(format!("laravel::cache::forget({}).await?", key.code), Ty::Bool));
            }
        }
        if short == "Str" && method == "startsWith" {
            let [subject, prefixes] = args else { return Err(Gap::Unsupported("Str::startsWith arity".into())) };
            let subject = self.text(&subject.value)?;
            return self.any_of(&subject, &prefixes.value, "starts_with");
        }
        if let Some(model) = self.model_named(class) {
            if matches!(class, "self" | "static") || model.name != self.model.name || short == self.model.name {
                let path = self.model_path(model);
                if let Some(sig) = self.other_signature(&model.name, method)?.filter(|s| s.receiver == Receiver::None) {
                    let values = self.call_args(&sig, args)?;
                    return self.call_on(&sig, values, &format!("{path}::"));
                }
                if !model.is_model {
                    return Err(Gap::Unbound(format!("{}::{method}()", model.name)));
                }
                let soft = model.scope.as_ref().is_some_and(|s| s.soft_deletes());
                let entry = match method {
                    "withTrashed" | "onlyTrashed" if soft && args.is_empty() => snake(method),
                    _ if model.scope.is_some() => "scoped".to_owned(),
                    _ => "query".to_owned(),
                };
                let base = V::new(format!("{path}::{entry}()"), Ty::Query(model.name.clone()));
                if matches!(method, "query" | "withTrashed" | "onlyTrashed") && args.is_empty() {
                    return Ok(base);
                }
                if method == "all" && args.is_empty() {
                    self.is_async = true;
                    return Ok(V::new(format!("{}.get().await?", base.code), Ty::Models(model.name.clone())));
                }
                if method == "find" {
                    let [arg] = args else { return Err(Gap::Unsupported("find() arity".into())) };
                    let key_ty = model.key_ty();
                    let key = self.expr(&arg.value, Some(&key_ty))?;
                    let key = self.coerce(key, &key_ty)?;
                    self.is_async = true;
                    let find = if model.scope.is_some() { format!("{path}::scoped().find({})", key.code) } else { format!("{path}::find({})", key.code) };
                    return Ok(V::new(format!("{find}.await?"), Ty::Opt(Box::new(Ty::Model(model.name.clone())))));
                }
                return self.query_method(base, &model.name, method, args);
            }
        }
        Err(Gap::Unbound(format!("{short}::{method}()")))
    }

    fn any_of(&mut self, subject: &V, list: &Expr, method: &str) -> Lowered<V> {
        let items = match list {
            Expr::Array(items) => items.iter().map(|(_, v)| v.clone()).collect::<Vec<_>>(),
            other => vec![other.clone()],
        };
        let mut lits = Vec::new();
        for item in &items {
            match item {
                Expr::Str(s) => lits.push(rust_string(s)),
                _ => return Err(Gap::Untyped("non-literal needle list".into())),
            }
        }
        if let [single] = lits.as_slice() {
            return Ok(V::new(format!("{}.{method}({single})", subject.wrapped()), Ty::Bool));
        }
        Ok(V::new(
            format!("[{}].iter().any(|p| {}.{method}(p))", lits.join(", "), subject.wrapped()),
            Ty::Bool,
        ))
    }

    fn class_const(&mut self, class: &str, name: &str) -> Lowered<V> {
        if let Some(hook) = self.hook
            && let Some(lowered) = hook.class_const(self, class, name)
        {
            return lowered;
        }
        let short = class.trim_start_matches('\\').rsplit('\\').next().unwrap_or(class);
        let short = if matches!(short, "self" | "static") && self.model.enum_unit { self.model.name.as_str() } else { short };
        let short = self.model.aliases.get(short).map(String::as_str).unwrap_or(short);
        if let Some(cases) = self.schema.enums.get(short) {
            if !cases.iter().any(|(c, _)| c == name) {
                return Err(Gap::Unbound(format!("{short}::{name}")));
            }
            self.uses.insert(format!("crate::enums::{short}"));
            return Ok(V::new(format!("{short}::{name}"), Ty::Enum(short.to_owned())));
        }
        if name == "class"
            && let Some((fqcn, _)) = self.schema.by_fqcn.iter().find(|(fqcn, key)| **key == short && fqcn.starts_with("App\\Models\\"))
        {
            return Ok(V::new(rust_string(fqcn), Ty::StrRef));
        }
        let model = self.model_named(class).ok_or_else(|| Gap::Unbound(format!("{class}::{name}")))?;
        let (ty, _) = model
            .consts
            .get(name)
            .cloned()
            .ok_or_else(|| Gap::Unbound(format!("{class}::{name}")))?;
        let path = self.model_path(model);
        Ok(V::new(format!("{path}::{name}"), ty))
    }

    fn call(&mut self, name: &str, args: &[Arg], want: Option<&Ty>) -> Lowered<V> {
        if let Some(hook) = self.hook
            && let Some(lowered) = hook.call(self, name, args)
        {
            return lowered;
        }
        let lower = name.to_ascii_lowercase();
        if let Some(binding) = bind::FUNCTIONS.iter().find(|b| b.php == lower) {
            if args.len() != binding.args.len() {
                return Err(Gap::Unsupported(format!("{name}() arity")));
            }
            let mut values = Vec::new();
            for (arg, kind) in args.iter().zip(binding.args) {
                values.push(self.arg(&arg.value, *kind)?);
            }
            return Ok(self.apply(binding, None, &values));
        }
        match lower.as_str() {
            "config" => {
                let Some(Arg { value: Expr::Str(key), .. }) = args.first() else {
                    return Err(Gap::Untyped("config() with a computed key".into()));
                };
                if let Some(name) = key.strip_prefix("settings.") {
                    return self.setting(name, args.get(1).map(|a| &a.value));
                }
                if key == "app.locale" {
                    return Ok(V::new("crate::support::locale()", Ty::Str));
                }
                let (code, ty) = bind::config(key).ok_or_else(|| Gap::Unbound(format!("config('{key}')")))?;
                Ok(V::op(code, ty))
            }
            "number_format" => {
                let value = args.first().ok_or_else(|| Gap::Unsupported("number_format arity".into()))?;
                let decimals = match args.get(1).map(|a| &a.value) {
                    None => 0,
                    Some(Expr::Int(n)) => *n,
                    _ => return Err(Gap::Untyped("number_format precision".into())),
                };
                let text = |e: Option<&Arg>, default: &str| match e.map(|a| &a.value) {
                    None => Some(default.to_owned()),
                    Some(Expr::Str(s)) => Some(s.clone()),
                    _ => None,
                };
                let (Some(point), Some(sep)) = (text(args.get(2), "."), text(args.get(3), ",")) else {
                    return Err(Gap::Untyped("number_format separators".into()));
                };
                let v = self.expr(&value.value, Some(&Ty::Decimal))?;
                let v = self.decimal(v)?;
                if point == "." && sep.is_empty() {
                    return Ok(V::new(format!("{}.round({decimals})", v.wrapped()), Ty::Decimal));
                }
                Ok(V::new(
                    format!("crate::support::number_format(&{}, {decimals}, {}, {})", v.wrapped(), rust_string(&point), rust_string(&sep)),
                    Ty::Str,
                ))
            }
            "array_key_exists" => {
                let [needle, Arg { value: Expr::Call(config, cargs), .. }] = args else {
                    return Err(Gap::Untyped("array_key_exists over a computed list".into()));
                };
                let Some(Arg { value: Expr::Str(key), .. }) = cargs.first().filter(|_| config == "config") else {
                    return Err(Gap::Untyped("array_key_exists over a computed list".into()));
                };
                let table = self.schema.config_tables.get(key).cloned().ok_or_else(|| Gap::Unbound(format!("config('{key}') is not a literal table")))?;
                let v = self.text(&needle.value)?;
                let needle = if v.ty == Ty::Str { format!("{}.as_str()", v.wrapped()) } else { v.code };
                Ok(V::new(format!("crate::support::{table}.iter().any(|(key, _)| *key == {needle})"), Ty::Bool))
            }
            "array_search" if !matches!(args, [_, Arg { value: Expr::Call(config, _), .. }] if config == "config") => {
                let [needle, list] = args else { return Err(Gap::Unsupported("array_search arity".into())) };
                let list = self.expr(&list.value, None)?;
                let Ty::List(item) = list.ty.clone() else { return Err(Gap::Untyped(format!("array_search over {}", list.ty))) };
                let v = self.expr(&needle.value, None)?;
                let test = match (&v.ty, &*item) {
                    (a, b) if a == b && a.is_copy() => format!("*item == {}", v.code),
                    (Ty::Opt(a), b) if **a == *b && b.is_copy() => format!("Some(*item) == {}", v.code),
                    (Ty::Str | Ty::StrRef, Ty::Str) => format!("*item == {}", v.code),
                    (a, b) => return Err(Gap::Untyped(format!("array_search of {a} in a list of {b}"))),
                };
                Ok(V::new(format!("{}.iter().position(|item| {test})", list.wrapped()), Ty::Opt(Box::new(Ty::Int("usize")))))
            }
            "array_column" => {
                let [list, Arg { value: Expr::Str(column), .. }] = args else { return Err(Gap::Untyped("array_column of a computed column".into())) };
                let list = self.expr(&list.value, None)?;
                let model = match list.ty.clone() {
                    Ty::Models(model) => model,
                    Ty::List(item) if matches!(*item, Ty::Model(_)) => {
                        let Ty::Model(model) = *item else { unreachable!() };
                        model
                    }
                    other => return Err(Gap::Untyped(format!("array_column over {other}"))),
                };
                let info = self.schema.model(&model).ok_or_else(|| Gap::Unbound(model.clone()))?;
                let (field, ty) = info.field(column).ok_or_else(|| Gap::Unbound(format!("{model}::${column}")))?;
                let read = if ty.is_copy() { format!("m.{field}") } else { format!("m.{field}.clone()") };
                Ok(V::new(format!("{}.iter().map(|m| {read}).collect::<Vec<_>>()", list.wrapped()), Ty::List(Box::new(ty))))
            }
            "array_search" => {
                let [needle, Arg { value: Expr::Call(config, cargs), .. }] = args else {
                    return Err(Gap::Untyped("array_search over a computed list".into()));
                };
                let Some(Arg { value: Expr::Str(key), .. }) = cargs.first().filter(|_| config == "config") else {
                    return Err(Gap::Untyped("array_search over a computed list".into()));
                };
                let table = self
                    .schema
                    .config_tables
                    .get(key)
                    .cloned()
                    .ok_or_else(|| Gap::Unbound(format!("config('{key}') is not a literal table")))?;
                let v = self.expr(&needle.value, None)?;
                let find = |x: &str| format!("crate::support::{table}.iter().find(|(_, value)| *value == {x}).map(|(key, _)| *key)");
                match &v.ty {
                    Ty::Opt(inner) if inner.is_str() => {
                        let source = if **inner == Ty::Str { format!("{}.as_deref()", v.wrapped()) } else { v.wrapped() };
                        Ok(V::new(format!("{source}.and_then(|needle| {})", find("needle")), Ty::Opt(Box::new(Ty::StrRef))))
                    }
                    Ty::Str => Ok(V::new(find(&format!("{}.as_str()", v.wrapped())), Ty::Opt(Box::new(Ty::StrRef)))),
                    Ty::StrRef => Ok(V::new(find(&v.code), Ty::Opt(Box::new(Ty::StrRef)))),
                    other => Err(Gap::Untyped(format!("array_search for {other}"))),
                }
            }
            "isset" => {
                let mut tests = Vec::new();
                for arg in args {
                    let v = self.expr(&arg.value, None)?;
                    if v.ty.is_opt() {
                        tests.push(format!("{}.is_some()", v.wrapped()));
                    }
                }
                if tests.is_empty() {
                    return Ok(V::new("true", Ty::Bool));
                }
                Ok(V::op(tests.join(" && "), Ty::Bool))
            }
                        "collect" => {
                let [arg] = args else { return Err(Gap::Unsupported("collect arity".into())) };
                let v = self.expr(&arg.value, None)?;
                match v.ty {
                    Ty::List(_) | Ty::Models(_) | Ty::Map(_, _) => Ok(v),
                    other => Err(Gap::Untyped(format!("collect of {other}"))),
                }
            }
            "request" if args.is_empty() => {
                self.ambient_request = true;
                Ok(V::place("request", Ty::Other(bind::REQUEST.to_owned())))
            }
            "method_exists" => {
                let [object, Arg { value: Expr::Str(method), .. }] = args else {
                    return Err(Gap::Untyped("method_exists with a computed name".into()));
                };
                let v = self.expr(&object.value, None)?;
                let Ty::Model(model) = v.ty.base().clone() else {
                    return Err(Gap::Untyped(format!("method_exists on {}", v.ty)));
                };
                let info = self.schema.model(&model).ok_or_else(|| Gap::Unbound(model.clone()))?;
                let found = info.declared.contains(method.as_str()) || info.relation(method).is_some() || (info.is_model && super::bind::MODEL_METHODS.contains(&method.as_str()));
                Ok(V::new(found.to_string(), Ty::Bool))
            }
            "is_array" | "is_object" => {
                let [arg] = args else { return Err(Gap::Unsupported(format!("{name} arity"))) };
                let v = self.expr(&arg.value, None)?;
                if lower == "is_object" && matches!(&v.ty, Ty::Opt(inner) if matches!(**inner, Ty::Model(_))) {
                    return Ok(V::new(format!("{}.is_some()", v.wrapped()), Ty::Bool));
                }
                let object = matches!(v.ty, Ty::Model(_));
                Ok(V::new(if lower == "is_object" && object { "true" } else { "false" }, Ty::Bool))
            }
            "is_string" => {
                let [arg] = args else { return Err(Gap::Unsupported("is_string arity".into())) };
                let v = self.expr(&arg.value, None)?;
                match &v.ty {
                    Ty::Str | Ty::StrRef => Ok(V::new("true", Ty::Bool)),
                    Ty::Opt(inner) if inner.is_str() => Ok(V::new(format!("{}.is_some()", v.wrapped()), Ty::Bool)),
                    Ty::Model(_) | Ty::Models(_) | Ty::Int(_) | Ty::Float | Ty::Decimal | Ty::Bool | Ty::List(_) | Ty::Map(..) => Ok(V::new("false", Ty::Bool)),
                    other => Err(Gap::Untyped(format!("is_string() of {other}"))),
                }
            }
            "is_null" => {
                let [arg] = args else { return Err(Gap::Unsupported("is_null arity".into())) };
                let v = self.expr(&arg.value, None)?;
                match v.ty {
                    Ty::Opt(_) => Ok(V::new(format!("{}.is_none()", v.wrapped()), Ty::Bool)),
                    other => Err(Gap::Untyped(format!("is_null on {other}"))),
                }
            }
            "array_values" => {
                let [arg] = args else { return Err(Gap::Unsupported("array_values arity".into())) };
                let v = self.expr(&arg.value, None)?;
                match &v.ty {
                    Ty::List(_) => Ok(v),
                    Ty::Map(_, item) => Ok(V::new(format!("{}.values().cloned().collect::<Vec<_>>()", v.wrapped()), Ty::List(item.clone()))),
                    other => Err(Gap::Untyped(format!("array_values of {other}"))),
                }
            }
            "count" => {
                let [arg] = args else { return Err(Gap::Unsupported("count arity".into())) };
                let v = self.expr(&arg.value, None)?;
                match v.ty {
                    Ty::List(_) | Ty::Map(_, _) | Ty::Models(_) => Ok(V::new(format!("{}.len()", v.wrapped()), Ty::Int("usize"))),
                    other => Err(Gap::Untyped(format!("count of {other}"))),
                }
            }
            "implode" | "join" => {
                let [sep, list] = args else { return Err(Gap::Unsupported("implode arity".into())) };
                let sep = self.text(&sep.value)?;
                let list = self.expr(&list.value, None)?;
                match &list.ty {
                    Ty::List(inner) if inner.is_str() => Ok(V::new(format!("{}.join({})", list.wrapped(), sep.borrowed()), Ty::Str)),
                    other => Err(Gap::Untyped(format!("implode of {other}"))),
                }
            }
            "empty" => {
                let [arg] = args else { return Err(Gap::Unsupported("empty arity".into())) };
                let v = self.expr(&arg.value, None)?;
                let t = self.truthy(&v)?;
                Ok(V::op(format!("!{}", paren(&t)), Ty::Bool))
            }
            "in_array" => {
                let [needle, list, ..] = args else { return Err(Gap::Unsupported("in_array arity".into())) };
                self.in_array(&needle.value, &list.value)
            }
            "substr" | "mb_substr" => {
                let (subject, start, len) = match args {
                    [s, b, l] => (s, b, Some(l)),
                    [s, b] => (s, b, None),
                    _ => return Err(Gap::Unsupported("substr arity".into())),
                };
                if !matches!(start.value, Expr::Int(0)) {
                    return Err(Gap::Unsupported("substr with a non-zero start".into()));
                }
                let s = self.text(&subject.value)?;
                let Some(len) = len else { return Ok(s) };
                let n = self.arg(&len.value, bind::Arg::Int)?;
                let len = if n.code.parse::<usize>().is_ok() { n.code.clone() } else { format!("{} as usize", n.wrapped()) };
                let subject = s.wrapped();
                if s.place {
                    return Ok(V::op(format!("&{subject}[..{subject}.floor_char_boundary({len})]"), Ty::StrRef));
                }
                Ok(V::new(
                    format!("{{\n    let subject = {subject};\n    subject[..subject.floor_char_boundary({len})].to_owned()\n}}"),
                    Ty::Str,
                ))
            }
            "str_replace" => {
                let [search, replace, subject] = args else { return Err(Gap::Unsupported("str_replace arity".into())) };
                let subject = self.text(&subject.value)?;
                let replace = self.text(&replace.value)?;
                let searches = match &search.value {
                    Expr::Array(items) => items.iter().map(|(_, v)| v.clone()).collect(),
                    other => vec![other.clone()],
                };
                let mut chars = Vec::new();
                for s in &searches {
                    match s {
                        Expr::Str(s) if s.chars().count() == 1 => chars.push(format!("{:?}", s.chars().next().unwrap_or_default())),
                        _ => return Err(Gap::Untyped("str_replace search list".into())),
                    }
                }
                let pattern = if let [one] = chars.as_slice() { one.clone() } else { format!("[{}]", chars.join(", ")) };
                Ok(V::new(format!("{}.replace({pattern}, {})", subject.wrapped(), replace.code), Ty::Str))
            }
            "preg_match" => {
                let [pattern, subject] = args else { return Err(Gap::Unsupported("preg_match with matches".into())) };
                let Expr::Str(pattern) = &pattern.value else { return Err(Gap::Untyped("computed regex".into())) };
                let (words, insensitive) = literal_alternatives(pattern)
                    .ok_or_else(|| Gap::Unbound(format!("preg_match('{pattern}')")))?;
                let subject = self.text(&subject.value)?;
                let mut haystack = if insensitive { format!("{}.to_ascii_lowercase()", subject.wrapped()) } else { subject.code.clone() };
                if insensitive && self.written.is_empty() {
                    if let Some(field) = subject.code.strip_prefix("self.").and_then(|f| f.split('.').next()) {
                        let local = format!("{field}_lowercase");
                        if !self.hoisted.iter().any(|(l, _)| *l == local) {
                            self.hoisted.push((local.clone(), haystack.clone()));
                        }
                        haystack = local;
                    }
                }
                let words: Vec<String> = words.iter().map(|w| rust_string(&if insensitive { w.to_ascii_lowercase() } else { w.clone() })).collect();
                if let [word] = words.as_slice() {
                    return Ok(V::new(format!("{haystack}.contains({word})"), Ty::Bool));
                }
                Ok(V::new(format!("[{}].iter().any(|w| {haystack}.contains(w))", words.join(", ")), Ty::Bool))
            }
            "round" => {
                let v = self.expr(&args.first().ok_or_else(|| Gap::Unsupported("round arity".into()))?.value, Some(&Ty::Float))?;
                let v = self.coerce(v, &Ty::Float)?;
                match args.get(1).map(|a| &a.value) {
                    None | Some(Expr::Int(0)) => Ok(V::new(format!("{}.round()", v.wrapped()), Ty::Float)),
                    Some(Expr::Int(n)) => {
                        let scale = format!("1e{n}");
                        Ok(V::op(format!("({} * {scale}).round() / {scale}", v.wrapped()), Ty::Float))
                    }
                    _ => Err(Gap::Untyped("round precision".into())),
                }
            }
            "max" | "min" => {
                let [a, b] = args else { return Err(Gap::Unsupported(format!("{name} arity"))) };
                let a = self.expr(&a.value, want)?;
                let b = self.expr(&b.value, Some(&a.ty))?;
                let (a, b) = self.unify_numbers(a, b)?;
                Ok(V::new(format!("{}.{lower}({})", a.wrapped(), b.code), a.ty))
            }
            _ => Err(Gap::Unbound(format!("{name}()"))),
        }
    }

    fn setting(&mut self, name: &str, default: Option<&Expr>) -> Lowered<V> {
        let kind = self
            .schema
            .settings
            .get(name)
            .ok_or_else(|| Gap::Unbound(format!("setting {name} without a definition")))?;
        let (accessor, inner) = match kind.as_str() {
            "boolean" => ("flag", Ty::Bool),
            "" | "string" | "text" => ("text", Ty::Str),
            "array" => ("list", Ty::List(Box::new(Ty::Str))),
            other => return Err(Gap::Unbound(format!("setting {name} of database type {other}"))),
        };
        self.is_async = true;
        let read = format!("crate::settings::{accessor}({}).await?", rust_string(name));
        let Some(default) = default else {
            return Ok(V::new(read, Ty::Opt(Box::new(inner))));
        };
        let opt = Ty::Opt(Box::new(inner.clone()));
        let fallback = self.expr(default, Some(&inner))?;
        if fallback.ty == opt {
            return Ok(V::new(format!("{read}.or({})", fallback.code), opt));
        }
        let fallback = self.coerce(fallback, &inner)?;
        let code = if inner.is_copy() {
            format!("{read}.unwrap_or({})", fallback.code)
        } else {
            format!("{read}.unwrap_or_else(|| {})", fallback.owned())
        };
        Ok(V::new(code, inner))
    }

    fn enum_value(&mut self, value: &Expr, column: &Ty) -> Lowered<V> {
        if let (Ty::Enum(name), Expr::Prop(recv, prop, _)) = (column, value)
            && prop == "value"
            && let Expr::ClassConst(_, _) = &**recv
        {
            let v = self.expr(recv, None)?;
            if v.ty == Ty::Enum(name.clone()) {
                return Ok(v);
            }
        }
        self.expr(value, Some(column))
    }

    fn decimal(&mut self, v: V) -> Lowered<V> {
        match &v.ty {
            Ty::Decimal => Ok(v),
            Ty::Opt(inner) if **inner == Ty::Decimal => {
                let source = if v.place { format!("{}.clone()", v.code) } else { v.wrapped() };
                Ok(V::new(format!("{source}.unwrap_or_default()"), Ty::Decimal))
            }
            Ty::Int(_) => Ok(V::new(format!("laravel::numeric::Decimal::from({})", v.code), Ty::Decimal)),
            Ty::Float => Ok(V::new(format!("{}.to_string().parse::<laravel::numeric::Decimal>().unwrap_or_default()", v.wrapped()), Ty::Decimal)),
            other => Err(Gap::Untyped(format!("{other} where a decimal is expected"))),
        }
    }

    fn in_array(&mut self, needle: &Expr, list: &Expr) -> Lowered<V> {
        let Expr::Array(items) = list else {
            let haystack = self.expr(list, None)?;
            let v = self.expr(needle, None)?;
            return match (&haystack.ty, &v.ty) {
                (Ty::List(item), Ty::Str | Ty::StrRef) if **item == Ty::Str => Ok(V::new(format!("{}.iter().any(|item| *item == {})", haystack.wrapped(), v.code), Ty::Bool)),
                (Ty::List(item), Ty::Int(_)) if matches!(**item, Ty::Int(_)) => Ok(V::new(format!("{}.contains(&{})", haystack.wrapped(), v.code), Ty::Bool)),
                (list, needle) => Err(Gap::Untyped(format!("in_array of {needle} in {list}"))),
            };
        };
        let v = self.expr(needle, None)?;
        let mut lits = Vec::new();
        for (_, item) in items {
            let lit = self.expr(item, Some(v.ty.base()))?;
            if !matches!(item, Expr::Str(_) | Expr::Int(_) | Expr::Float(_) | Expr::Bool(_)) {
                let target = if *v.ty.base() == Ty::Str && lit.ty == Ty::StrRef { Ty::StrRef } else { v.ty.base().clone() };
                let lit = self.coerce(lit, &target)?;
                lits.push(lit.code);
                continue;
            }
            lits.push(lit.code);
        }
        let list = format!("[{}]", lits.join(", "));
        match &v.ty {
            Ty::Str => Ok(V::new(format!("{list}.contains(&{}.as_str())", v.wrapped()), Ty::Bool)),
            Ty::StrRef => Ok(V::new(format!("{list}.contains(&{})", v.code), Ty::Bool)),
            Ty::Opt(inner) if **inner == Ty::Str => Ok(V::new(
                format!("{}.as_deref().is_some_and(|v| {list}.contains(&v))", v.wrapped()),
                Ty::Bool,
            )),
            Ty::Int(_) | Ty::Bool | Ty::Enum(_) => Ok(V::new(format!("{list}.contains(&{})", v.code), Ty::Bool)),
            other => Err(Gap::Untyped(format!("in_array on {other}"))),
        }
    }

    fn query_method(&mut self, builder: V, model: &str, name: &str, args: &[Arg]) -> Lowered<V> {
        let info = self.schema.model(model).ok_or_else(|| Gap::Unbound(model.to_owned()))?;
        if let Some((_, rust)) = bind::ELOQUENT_TERMINALS.iter().find(|(php, _)| *php == name) {
            if !args.is_empty() {
                return Err(Gap::Unsupported(format!("{name}() with arguments")));
            }
            self.is_async = true;
            let ty = match *rust {
                "first" => Ty::Opt(Box::new(Ty::Model(model.to_owned()))),
                "first_or_fail" => Ty::Model(model.to_owned()),
                "get" => Ty::Models(model.to_owned()),
                "count" | "delete" => Ty::Int("u64"),
                _ => Ty::Bool,
            };
            let sep = if builder.code.contains('\n') { "\n    ." } else { "." };
            let code = format!("{}{sep}{rust}().await?", builder.code);
            return Ok(if name == "doesntExist" { V::op(format!("!{code}"), ty) } else { V::new(code, ty) });
        }
        let path = self.model_path(info);
        let filter = |cond: String| V::new(format!("{}\n    .filter({})", builder.code, strip_outer(&cond)), Ty::Query(model.to_owned()));
        match name {
            "where" | "whereNull" | "whereNotNull" | "whereIn" | "whereNotIn" | "whereHas" | "whereDoesntHave" | "has" | "doesntHave" => {
                let cond = self.condition(info, &path, name, args)?;
                Ok(filter(cond))
            }
            "with" => {
                let mut loads = Vec::new();
                let names: Vec<&Expr> = match args {
                    [Arg { value: Expr::Array(items), .. }] => items.iter().map(|(_, v)| v).collect(),
                    other => other.iter().map(|a| &a.value).collect(),
                };
                for name in names {
                    let Expr::Str(rel) = name else { return Err(Gap::Untyped("with() of a computed relation".into())) };
                    if rel.contains('.') {
                        return Err(Gap::Unsupported("nested with()".into()));
                    }
                    let r = info.relation(rel).ok_or_else(|| Gap::Unbound(format!("{model}::{rel} relation")))?;
                    loads.push(format!("{path}::{}", r.field));
                }
                let arg = if loads.len() == 1 { loads[0].clone() } else { format!("({})", loads.join(", ")) };
                Ok(V::new(format!("{}\n    .with({arg})", builder.code), Ty::Query(model.to_owned())))
            }
            "create" if builder.code.trim() == format!("{path}::query()") => {
                let [Arg { value: Expr::Array(items), .. }] = args else { return Err(Gap::Untyped(format!("{model}::create() with computed attributes"))) };
                let mut fields = Vec::new();
                for (k, v) in items {
                    let Some(Expr::Str(k)) = k else { return Err(Gap::Untyped("create() attribute key".into())) };
                    let (rust, ty) = info.field(k).ok_or_else(|| Gap::Unbound(format!("{model}::${k}")))?;
                    let v = self.expr(v, Some(&ty))?;
                    let v = self.coerce(v, &ty)?;
                    fields.push(format!("{rust}: {}", v.owned()));
                }
                self.is_async = true;
                self.fallible = true;
                Ok(V::new(format!("laravel::model::create!({path} {{ {} }}).await?", fields.join(", ")), Ty::Model(model.to_owned())))
            }
            "whereKey" => {
                let [value] = args else { return Err(Gap::Unsupported("whereKey() arity".into())) };
                let key = Arg { name: None, value: Expr::Str(info.key.clone()) };
                let cond = self.condition(info, &path, "where", &[key, value.clone()])?;
                Ok(filter(cond))
            }
            "lockForUpdate" | "sharedLock" if args.is_empty() => {
                let lock = if name == "lockForUpdate" { "lock_for_update" } else { "shared_lock" };
                Ok(V::new(format!("{}\n    .{lock}()", builder.code), Ty::Query(model.to_owned())))
            }
            "limit" | "take" => {
                let [Arg { value: Expr::Int(n), .. }] = args else { return Err(Gap::Untyped(format!("{name}() of a computed count"))) };
                Ok(V::new(format!("{}\n    .limit({n})", builder.code), Ty::Query(model.to_owned())))
            }
            "orderByRaw" => {
                let Some(Arg { value: Expr::Str(sql), .. }) = args.first() else {
                    return Err(Gap::Untyped("orderByRaw with computed SQL".into()));
                };
                let bindings: Vec<String> = match args.get(1).map(|a| &a.value) {
                    None => Vec::new(),
                    Some(Expr::Array(items)) => {
                        let mut names = Vec::new();
                        for (_, item) in items {
                            let Expr::Var(name) = item else { return Err(Gap::Untyped("orderByRaw binding that is not a variable".into())) };
                            let v = self.lookup(name).ok_or_else(|| Gap::Untyped(format!("${name}")))?;
                            names.push(v.code);
                        }
                        names
                    }
                    _ => return Err(Gap::Untyped("orderByRaw bindings".into())),
                };
                let mut text = sql.trim().to_owned();
                let lower = text.to_ascii_lowercase();
                let desc = lower.ends_with(" desc");
                if desc || lower.ends_with(" asc") {
                    text = text[..text.rfind(' ').unwrap_or(text.len())].trim_end().to_owned();
                }
                let mut parts = text.split('?');
                let mut raw = parts.next().unwrap_or_default().replace('{', "{{").replace('}', "}}");
                for (part, binding) in parts.zip(bindings.iter().chain(std::iter::repeat(&String::new()))) {
                    if binding.is_empty() {
                        return Err(Gap::Untyped("orderByRaw placeholder without a binding".into()));
                    }
                    raw.push_str(&format!("{{{binding}}}"));
                    raw.push_str(&part.replace('{', "{{").replace('}', "}}"));
                }
                let order = format!("laravel::db::raw!({}){}", rust_string(&raw), if desc { ".desc()" } else { "" });
                Ok(V::new(format!("{}\n    .order_by({order})", builder.code), Ty::Query(model.to_owned())))
            }
            "orderBy" | "orderByDesc" | "latest" | "oldest" => {
                let column = match args.first().map(|a| &a.value) {
                    Some(Expr::Str(c)) => c.clone(),
                    None if matches!(name, "latest" | "oldest") => "created_at".into(),
                    _ => return Err(Gap::Untyped(format!("{name} column"))),
                };
                let (field, _) = info.field(&column).ok_or_else(|| Gap::Unbound(format!("{model}::${column}")))?;
                let desc = match (name, args.get(1).map(|a| &a.value)) {
                    ("orderByDesc" | "latest", _) => true,
                    (_, Some(Expr::Str(d))) => d.eq_ignore_ascii_case("desc"),
                    _ => false,
                };
                let order = if desc { format!("{path}::{field}.desc()") } else { format!("{path}::{field}") };
                Ok(V::new(format!("{}\n    .order_by({order})", builder.code), Ty::Query(model.to_owned())))
            }
            _ => Err(Gap::Unbound(format!("Builder::{name}()"))),
        }
    }

    fn condition(&mut self, info: &ModelInfo, path: &str, name: &str, args: &[Arg]) -> Lowered<String> {
        if matches!(name, "whereHas" | "has" | "whereDoesntHave" | "doesntHave") {
            let Some(Arg { value: Expr::Str(rel), .. }) = args.first() else { return Err(Gap::Untyped(format!("{name}() of a computed relation"))) };
            let r = info.relation(rel).ok_or_else(|| Gap::Unbound(format!("{}::{rel} relation", info.name)))?;
            let negate = if name.contains("oesnt") { "!" } else { "" };
            self.uses.insert("laravel::model::Relation as _".into());
            let related = self.schema.model(&r.related).filter(|m| m.is_model).ok_or_else(|| Gap::Unbound(format!("{} model", r.related)))?;
            return match args.get(1).map(|a| &a.value) {
                None => Ok(format!("{negate}{path}::{}.exists()", r.field)),
                Some(Expr::Closure(closure)) => {
                    let [param] = closure.params.as_slice() else { return Err(Gap::Unsupported(format!("{name}() closure parameters"))) };
                    let chain = match &closure.body {
                        Body::Expr(e) => (**e).clone(),
                        Body::Block(stmts) => match stmts.as_slice() {
                            [Stmt::Expr(e)] | [Stmt::Return(Some(e))] => e.clone(),
                            _ => return Err(Gap::Unsupported(format!("{name}() closure with statements"))),
                        },
                    };
                    let related_path = self.model_path(related);
                    let cond = self.fold(related, &related_path, &param.name, &chain)?;
                    Ok(format!("{negate}{path}::{}.exists_where({})", r.field, strip_outer(&cond)))
                }
                Some(_) => Err(Gap::Unsupported(format!("{name}() with a count"))),
            };
        }
        if let ("where", [Arg { value: Expr::Closure(closure), .. }]) = (name, args) {
            let [param] = closure.params.as_slice() else { return Err(Gap::Unsupported("where closure parameters".into())) };
            let chain = match &closure.body {
                Body::Expr(e) => (**e).clone(),
                Body::Block(stmts) => match stmts.as_slice() {
                    [Stmt::Expr(e)] | [Stmt::Return(Some(e))] => e.clone(),
                    _ => return Err(Gap::Unsupported("where closure with statements".into())),
                },
            };
            return self.fold(info, path, &param.name, &chain);
        }
        let column = match args.first().map(|a| &a.value) {
            Some(Expr::Str(c)) => c.clone(),
            _ => return Err(Gap::Untyped(format!("{name} column"))),
        };
        let column = column.rsplit('.').next().unwrap_or(&column).to_owned();
        let (field, ty) = info
            .field(&column)
            .ok_or_else(|| Gap::Unbound(format!("{}::${column}", info.name)))?;
        let col = format!("{path}::{field}");
        match name {
            "whereNull" | "whereNotNull" => {
                if !ty.is_opt() {
                    return Err(Gap::Untyped(format!("{name} on non-null column {column}")));
                }
                Ok(format!("{col}.{}()", if name == "whereNull" { "is_null" } else { "is_not_null" }))
            }
            "whereIn" | "whereNotIn" => {
                let Some(Arg { value: Expr::Array(items), .. }) = args.get(1) else {
                    return Err(Gap::Untyped(format!("{name} over a computed list")));
                };
                let mut values = Vec::new();
                let mut optional = Vec::new();
                for (_, item) in items {
                    let v = self.expr(item, Some(ty.base()))?;
                    if v.ty.is_opt() && !ty.is_opt() {
                        let inner = if v.ty == Ty::Opt(Box::new(Ty::Str)) { format!("{}.as_deref()", v.wrapped()) } else { v.wrapped() };
                        optional.push(inner);
                        continue;
                    }
                    values.push(self.column_value(v, &ty, &column)?);
                }
                let method = if name == "whereIn" { "is_in" } else { "is_not_in" };
                if optional.is_empty() {
                    return Ok(format!("{col}.{method}([{}])", values.join(", ")));
                }
                let chain: Vec<String> = optional.iter().map(|o| format!(".chain({o})")).collect();
                Ok(format!("{col}.{method}([{}].into_iter(){})", values.join(", "), chain.join("")))
            }
            _ => {
                let (op, value) = match args {
                    [_, value] => ("=".to_owned(), value),
                    [_, Arg { value: Expr::Str(op), .. }, value] => (op.clone(), value),
                    _ => return Err(Gap::Untyped("where operator".into())),
                };
                let method = match op.as_str() {
                    "=" | "==" => "eq",
                    "!=" | "<>" => "ne",
                    "<" => "lt",
                    "<=" => "le",
                    ">" => "gt",
                    ">=" => "ge",
                    "like" => "like",
                    other => return Err(Gap::Unbound(format!("where operator '{other}'"))),
                };
                if matches!(value.value, Expr::Null) {
                    return Ok(format!("{col}.{}()", if method == "eq" { "is_null" } else { "is_not_null" }));
                }
                self.refine_param(&value.value, &ty);
                let v = self.expr(&value.value, Some(ty.base()))?;
                if matches!(ty.base(), Ty::Ulid | Ty::Uuid) && matches!(v.ty.base(), Ty::Str | Ty::StrRef) {
                    return Ok(format!("laravel::db::col({}).{method}({})", rust_string(&column), v.borrowed()));
                }
                let v = self.column_value(v, &ty, &column)?;
                Ok(format!("{col}.{method}({v})"))
            }
        }
    }

    fn refine_param(&mut self, value: &Expr, column: &Ty) {
        let Expr::Var(name) = value else { return };
        let Some(param) = self.params.iter_mut().find(|p| &p.php == name) else { return };
        let base = column.base().clone();
        match (&param.ty, &base) {
            (Ty::Infer, _) => {
                param.ty = base;
                param.refined = true;
            }
            (Ty::StrRef, Ty::Ulid | Ty::Uuid) => {
                param.ty = base;
                param.refined = true;
            }
            _ => {}
        }
    }

    fn column_value(&mut self, v: V, column: &Ty, name: &str) -> Lowered<String> {
        let base = column.base();
        let ok = match (&v.ty, base) {
            (a, b) if a == b => true,
            (Ty::StrRef, Ty::Str) => true,
            (Ty::Zoned, Ty::Timestamp) => true,
            (Ty::Int(_), Ty::Int(_)) => true,
            (Ty::Opt(inner), b) if &**inner == b && column.is_opt() => true,
            _ => false,
        };
        if !ok {
            return Err(Gap::Untyped(format!("{} compared with column {name} ({column})", v.ty)));
        }
        Ok(v.borrowed())
    }

    fn fold(&mut self, info: &ModelInfo, path: &str, var: &str, chain: &Expr) -> Lowered<String> {
        let mut calls = Vec::new();
        let mut cursor = chain;
        loop {
            match cursor {
                Expr::Method(recv, name, args) => {
                    calls.push((name.clone(), args.clone()));
                    cursor = recv;
                }
                Expr::Var(v) if v == var => break,
                _ => return Err(Gap::Unsupported("where closure that is not a condition chain".into())),
            }
        }
        calls.reverse();
        let mut out = String::new();
        let terms = calls.len();
        for (i, (name, args)) in calls.iter().enumerate() {
            let (or, base) = match name.strip_prefix("orWhere") {
                Some(rest) => (true, format!("where{rest}")),
                None => (false, name.clone()),
            };
            let term = self.condition(info, path, &base, args)?;
            let term = if terms > 1 && term.contains(" | ") { format!("({term})") } else { term };
            if i == 0 {
                out = term;
            } else {
                out = format!("{out} {} {term}", if or { "|" } else { "&" });
            }
        }
        if out.contains(" | ") || out.contains(" & ") {
            Ok(format!("({out})"))
        } else {
            Ok(out)
        }
    }

    fn binary(&mut self, op: &str, l: &Expr, r: &Expr, want: Option<&Ty>) -> Lowered<V> {
        match op {
            "instanceof" => {
                let v = self.expr(l, None)?;
                let class = match r {
                    Expr::Name(name) | Expr::Var(name) => name.clone(),
                    Expr::ClassConst(name, _) => name.clone(),
                    _ => return Err(Gap::Untyped("instanceof a computed class".into())),
                };
                let short = class.trim_start_matches('\\').rsplit('\\').next().unwrap_or(&class).to_owned();
                match (&v.ty, short.as_str()) {
                    (Ty::Other(t), "DisplayException") if t == "laravel::Error" => {
                        Ok(V::op(format!("{}.downcast_ref::<crate::support::DisplayException>().is_some()", v.wrapped()), Ty::Bool))
                    }
                    (Ty::Other(t), "Exception" | "Throwable") if t == "laravel::Error" => Ok(V::new("true", Ty::Bool)),
                    (ty, _) => Err(Gap::Untyped(format!("{ty} instanceof {short}"))),
                }
            }
            "." => {
                let mut parts = Vec::new();
                flatten_concat(l, &mut parts);
                flatten_concat(r, &mut parts);
                let mut format = String::new();
                let mut args = Vec::new();
                for part in parts {
                    match part {
                        Expr::Str(s) => format.push_str(&s.replace('{', "{{").replace('}', "}}")),
                        other => {
                            let v = self.expr(&other, Some(&Ty::Str))?;
                            let shown = self.display(&v)?;
                            if shown.chars().all(|c| c.is_alphanumeric() || c == '_') {
                                format.push_str(&format!("{{{shown}}}"));
                            } else {
                                format.push_str("{}");
                                args.push(shown);
                            }
                        }
                    }
                }
                Ok(V::new(format_call(&format, &args), Ty::Str))
            }
            "&&" | "||" | "and" | "or" => {
                let a = self.expr(l, Some(&Ty::Bool))?;
                let b = self.expr(r, Some(&Ty::Bool))?;
                let and = op == "&&" || op == "and";
                let (ta, tb) = (self.truthy(&a)?, self.truthy(&b)?);
                let identity = if and { "true" } else { "false" };
                if ta == identity {
                    return Ok(V { code: tb, ty: Ty::Bool, atom: b.atom, place: false });
                }
                if tb == identity {
                    return Ok(V { code: ta, ty: Ty::Bool, atom: a.atom, place: false });
                }
                let rust = if and { "&&" } else { "||" };
                let group = |t: String, v: &V| if and && !v.atom && t.contains(" || ") { format!("({t})") } else { t };
                let (ta, tb) = (group(ta, &a), group(tb, &b));
                Ok(V::op(format!("{ta} {rust} {tb}"), Ty::Bool))
            }
            "===" | "==" | "!==" | "!=" | "<>" | "<" | "<=" | ">" | ">=" => self.compare(op, l, r),
            "??" => {
                let a = match self.expr(l, None) {
                    Err(Gap::Untyped(reason)) if reason.starts_with("property ->") => return self.expr(r, want),
                    other => other?,
                };
                if matches!(r, Expr::Null) && a.ty.is_opt() || !a.ty.is_opt() && a.place {
                    return Ok(a);
                }
                let Ty::Opt(inner) = a.ty.clone() else { return Err(Gap::Untyped(format!("?? on {}", a.ty))) };
                if !matches!(r, Expr::Str(_) | Expr::Int(_) | Expr::Float(_) | Expr::Bool(_)) {
                    let b = self.expr(r, Some(&a.ty))?;
                    if b.ty == a.ty {
                        let src = if a.place && !a.ty.is_copy() { format!("{}.clone()", a.code) } else { a.wrapped() };
                        return Ok(V::new(format!("{src}.or({})", b.owned()), a.ty.clone()));
                    }
                }
                let want_inner = if *inner == Ty::Str { Ty::StrRef } else { (*inner).clone() };
                let b = self.expr(r, Some(&want_inner))?;
                if *inner == Ty::Timestamp && b.ty == Ty::Zoned {
                    return Ok(V::new(format!("match {} {{\n    Some(value) => value.to_zoned_datetime(crate::clock::time_zone()),\n    None => {},\n}}", a.wrapped(), b.code), Ty::Zoned));
                }
                if *inner == Ty::Str && b.ty == Ty::StrRef {
                    return Ok(V::new(format!("{}.as_deref().unwrap_or({})", a.wrapped(), b.code), Ty::StrRef));
                }
                if *inner == Ty::StrRef && b.ty == Ty::Str {
                    return Ok(V::new(format!("match {} {{\n    Some(value) => value.to_owned(),\n    None => {},\n}}", a.wrapped(), b.code), Ty::Str));
                }
                let b = self.coerce(b, &inner)?;
                let src = if a.place && !a.ty.is_copy() { format!("{}.clone()", a.code) } else { a.wrapped() };
                let fallback = if inner.is_copy() { b.code.clone() } else { b.owned() };
                if fallback.contains(".await") || fallback.contains('?') {
                    return Ok(V::new(format!("match {src} {{\n    Some(value) => value,\n    None => {fallback},\n}}"), *inner));
                }
                Ok(V::new(format!("{src}.unwrap_or({fallback})"), *inner))
            }
            "+" | "-" | "*" | "/" | "%" => {
                let a = self.expr(l, want)?;
                let b = self.expr(r, Some(&a.ty.clone()))?;
                let a = if matches!(l, Expr::Int(_)) { self.expr(l, Some(&b.ty.clone()))? } else { a };
                let (a, b) = self.unify_numbers(a, b)?;
                if op == "/" && matches!(a.ty, Ty::Int(_)) {
                    return Ok(V::op(format!("{} as f64 / {} as f64", a.wrapped(), b.wrapped()), Ty::Float));
                }
                let ty = a.ty.clone();
                let operand = |v: &V| if ty == Ty::Decimal && v.place && v.atom { v.borrowed() } else { v.wrapped() };
                let right = operand(&b);
                let left = operand(&a);
                Ok(V::op(format!("{left} {op} {right}"), ty))
            }
            other => Err(Gap::Unsupported(format!("operator {other}"))),
        }
    }

    fn unify_numbers(&mut self, a: V, b: V) -> Lowered<(V, V)> {
        match (&a.ty, &b.ty) {
            (x, y) if x == y && x.is_number() => Ok((a, b)),
            (Ty::Int(_), Ty::Int(_)) => {
                let cast = |v: V| if v.ty == Ty::Int("i64") { v } else { V::op(format!("{} as i64", v.wrapped()), Ty::Int("i64")) };
                Ok((cast(a), cast(b)))
            }
            (Ty::Int(_), Ty::Float) => Ok((V::op(format!("{} as f64", a.wrapped()), Ty::Float), b)),
            (Ty::Opt(x), _) if x.is_number() => {
                let source = if a.place && !a.ty.is_copy() { format!("{}.clone()", a.code) } else { a.wrapped() };
                let a = V::new(format!("{source}.unwrap_or_default()"), (**x).clone());
                self.unify_numbers(a, b)
            }
            (_, Ty::Opt(y)) if y.is_number() => {
                let source = if b.place && !b.ty.is_copy() { format!("{}.clone()", b.code) } else { b.wrapped() };
                let b = V::new(format!("{source}.unwrap_or_default()"), (**y).clone());
                self.unify_numbers(a, b)
            }
            (Ty::Float, Ty::Decimal) => {
                let b = V::new(format!("{}.to_f64().unwrap_or_default()", b.wrapped()), Ty::Float);
                Ok((a, b))
            }
            (Ty::Decimal, Ty::Float) => Ok((V::new(format!("{}.to_f64().unwrap_or_default()", a.wrapped()), Ty::Float), b)),
            (Ty::Decimal, Ty::Int(_)) => {
                let b = V::new(format!("laravel::numeric::Decimal::from({})", b.code), Ty::Decimal);
                Ok((a, b))
            }
            (Ty::Int(_), Ty::Decimal) => Ok((V::new(format!("laravel::numeric::Decimal::from({})", a.code), Ty::Decimal), b)),
            (Ty::Float, Ty::Int(_)) => {
                let b = V::op(format!("{} as f64", b.wrapped()), Ty::Float);
                Ok((a, b))
            }
            (x, y) => Err(Gap::Untyped(format!("arithmetic on {x} and {y}"))),
        }
    }

    fn compare(&mut self, op: &str, l: &Expr, r: &Expr) -> Lowered<V> {
        let negate = matches!(op, "!==" | "!=" | "<>");
        if matches!(r, Expr::Null) || matches!(l, Expr::Null) {
            let side = if matches!(r, Expr::Null) { l } else { r };
            let v = self.expr(side, None)?;
            if !v.ty.is_opt() && v.place {
                return Ok(V::new(if negate { "true" } else { "false" }, Ty::Bool));
            }
            if !v.ty.is_opt() {
                return Err(Gap::Untyped(format!("{} compared with null", v.ty)));
            }
            return Ok(V::new(format!("{}.{}()", v.wrapped(), if negate { "is_some" } else { "is_none" }), Ty::Bool));
        }
        let a = self.expr(l, None)?;
        let b = self.expr(r, Some(&a.ty.clone()))?;
        let a = if matches!(l, Expr::Int(_) | Expr::Str(_)) { self.expr(l, Some(&b.ty.clone()))? } else { a };
        let rust = match op {
            "===" | "==" => "==",
            "!==" | "!=" | "<>" => "!=",
            other => other,
        };
        let ordering = !matches!(rust, "==" | "!=");
        match (&a.ty, &b.ty) {
            (Ty::Opt(x), Ty::Opt(y)) if x == y && x.is_copy() => {
                if matches!(op, "==" | "!=") && x.is_number() {
                    return Ok(V::op(format!("{}.unwrap_or_default() {rust} {}.unwrap_or_default()", a.wrapped(), b.wrapped()), Ty::Bool));
                }
                Ok(V::op(format!("{} {rust} {}", a.wrapped(), b.wrapped()), Ty::Bool))
            }
            (Ty::Opt(inner), other) | (other, Ty::Opt(inner)) if matches!(op, "==" | "!=") && inner.is_number() && **inner == *other => {
                let (opt, plain) = if a.ty.is_opt() { (&a, &b) } else { (&b, &a) };
                let source = if opt.place && !opt.ty.is_copy() { format!("{}.clone()", opt.code) } else { opt.wrapped() };
                Ok(V::op(format!("{source}.unwrap_or_default() {rust} {}", plain.wrapped()), Ty::Bool))
            }
            (Ty::Opt(inner), other) | (other, Ty::Opt(inner)) if !ordering && inner.base() == other.base() || (matches!(**inner, Ty::Str) && *other == Ty::StrRef) => {
                let (opt, plain) = if a.ty.is_opt() { (&a, &b) } else { (&b, &a) };
                let opt_code = if matches!(**inner, Ty::Str) { format!("{}.as_deref()", opt.wrapped()) } else { opt.wrapped() };
                let plain_code = if matches!(**inner, Ty::Str) && plain.ty == Ty::Str { format!("{}.as_str()", plain.wrapped()) } else { plain.code.clone() };
                Ok(V::op(format!("{opt_code} {rust} Some({plain_code})"), Ty::Bool))
            }
            (x, y) if x == y && !matches!(x, Ty::Opt(_) | Ty::Models(_) | Ty::Query(_) | Ty::Json) => {
                Ok(V::op(format!("{} {rust} {}", a.wrapped(), b.wrapped()), Ty::Bool))
            }
            (x, y) if x.is_str() && y.is_str() => Ok(V::op(format!("{} {rust} {}", a.wrapped(), b.wrapped()), Ty::Bool)),
            (Ty::Timestamp, Ty::Zoned) => Ok(V::op(format!("{} {rust} {}.timestamp()", a.wrapped(), b.wrapped()), Ty::Bool)),
            (Ty::Zoned, Ty::Timestamp) => Ok(V::op(format!("{}.timestamp() {rust} {}", a.wrapped(), b.wrapped()), Ty::Bool)),
            (x, y) if x.is_number() && y.is_number() => {
                let (a, b) = self.unify_numbers(a, b)?;
                Ok(V::op(format!("{} {rust} {}", a.wrapped(), b.wrapped()), Ty::Bool))
            }
            (Ty::Decimal, Ty::Opt(inner)) if ordering && **inner == Ty::Str => {
                let text = if b.place { format!("{}.as_deref()", b.code) } else { format!("{}.as_deref()", b.wrapped()) };
                Ok(V::op(format!("crate::support::compare_decimal_text(&{}, {text}) {rust} std::cmp::Ordering::Equal", a.wrapped()), Ty::Bool))
            }
            (x, y) => Err(Gap::Untyped(format!("comparison of {x} with {y}"))),
        }
    }

    fn enum_match(&mut self, s: &V, name: &str, arms: &[(Vec<Expr>, Expr)], default: Option<&Expr>, want: Option<&Ty>) -> Lowered<V> {
        let mut covered = BTreeSet::new();
        let mut lowered = Vec::new();
        for (conditions, value) in arms {
            let mut alts = Vec::new();
            for c in conditions {
                let Expr::ClassConst(class, case) = c else {
                    return Err(Gap::Untyped("enum match arm that is not a case".into()));
                };
                let v = self.class_const(class, case)?;
                if v.ty != Ty::Enum(name.to_owned()) {
                    return Err(Gap::Untyped("enum match arm of another enum".into()));
                }
                covered.insert(case.clone());
                alts.push(v.code);
            }
            let v = self.expr(value, want.or(lowered.first().map(|(_, v): &(String, V)| &v.ty)))?;
            lowered.push((alts.join(" | "), v));
        }
        let all = self.schema.enums.get(name).is_some_and(|cases| cases.iter().all(|(c, _)| covered.contains(c)));
        let fallback = match default {
            Some(d) => Some(self.expr(d, lowered.first().map(|(_, v)| v.ty.clone()).as_ref())?),
            None if all => None,
            None => {
                self.fallible = true;
                Some(V::new("return Err(laravel::Error::msg(\"Unhandled match case\"))", Ty::Infer))
            }
        };
        let ty = lowered.first().map(|(_, v)| v.ty.owned()).ok_or_else(|| Gap::Untyped("empty match".into()))?;
        let mut code = format!("match {} {{\n", s.code);
        for (pattern, v) in lowered {
            let v = self.coerce(v, &ty)?;
            code.push_str(&format!("    {pattern} => {},\n", v.owned()));
        }
        if let Some(f) = fallback {
            let f = if f.code.starts_with("return ") { f } else { self.coerce(f, &ty)? };
            code.push_str(&format!("    _ => {},\n", f.owned()));
        }
        code.push('}');
        Ok(V::new(code, ty))
    }

    fn match_expr(&mut self, subject: &Expr, arms: &[(Vec<Expr>, Expr)], default: Option<&Expr>, want: Option<&Ty>) -> Lowered<V> {
        let unhandled = Expr::Throw(Box::new(Expr::New("UnhandledMatchError".into(), vec![Arg { name: None, value: Expr::Str("Unhandled match case".into()) }])));
        let s = self.expr(subject, None)?;
        if let Ty::Enum(name) = s.ty.clone() {
            return self.enum_match(&s, &name, arms, default, want);
        }
        let default = default.unwrap_or(&unhandled);
        let (scrutinee, wrap) = match &s.ty {
            Ty::Str => (format!("{}.as_str()", s.wrapped()), false),
            Ty::StrRef | Ty::Int(_) | Ty::Bool => (s.code.clone(), false),
            Ty::Opt(inner) if matches!(**inner, Ty::Str) => (format!("{}.as_deref()", s.wrapped()), true),
            Ty::Opt(inner) if matches!(**inner, Ty::Int(_)) => (s.code.clone(), true),
            other => return Err(Gap::Untyped(format!("match over {other}"))),
        };
        let mut values = Vec::new();
        let mut patterns = Vec::new();
        for (conditions, value) in arms {
            let mut alts = Vec::new();
            for c in conditions {
                let lit = match c {
                    Expr::Str(t) => rust_string(t),
                    Expr::Int(n) => n.to_string(),
                    Expr::Bool(b) => b.to_string(),
                    _ => return Err(Gap::Untyped("match arm that is not a literal".into())),
                };
                alts.push(if wrap { format!("Some({lit})") } else { lit });
            }
            patterns.push(alts.join(" | "));
            values.push(self.expr(value, want)?);
        }
        let mut fallback = self.expr(default, values.first().map(|v| v.ty.clone()).as_ref().or(want))?;
        let mut ty = fallback.ty.clone();
        if let Some(opt) = values.iter().map(|v| &v.ty).chain(std::iter::once(&fallback.ty)).find(|t| t.is_opt()).cloned()
            && values.iter().map(|v| &v.ty).chain(std::iter::once(&fallback.ty)).all(|t| *t == opt || Ty::Opt(Box::new(t.clone())) == opt || fallback.code.starts_with("return "))
        {
            ty = opt.clone();
            if fallback.ty != opt && !fallback.code.starts_with("return ") {
                fallback = self.coerce(fallback, &opt)?;
            }
            fallback.ty = opt.clone();
            let mut coerced = Vec::new();
            for v in values {
                coerced.push(if v.ty == opt { v } else { self.coerce(v, &opt)? });
            }
            values = coerced;
        }
        for v in &values {
            if v.ty != ty {
                if v.ty.is_number() && ty.is_number() {
                    let (_, unified) = self.unify_numbers(v.clone(), fallback.clone())?;
                    ty = unified.ty.clone();
                    fallback = unified;
                } else {
                    return Err(Gap::Untyped(format!("match arms of {} and {ty}", v.ty)));
                }
            }
        }
        let mut code = format!("match {scrutinee} {{\n");
        for (pattern, v) in patterns.iter().zip(&values) {
            let v = self.coerce(v.clone(), &ty)?;
            code.push_str(&format!("    {pattern} => {},\n", v.owned()));
        }
        code.push_str(&format!("    _ => {},\n}}", fallback.owned()));
        Ok(V::new(code, ty))
    }

    fn unary(&mut self, op: &str, inner: &Expr) -> Lowered<V> {
        match op {
            "!" => {
                let v = self.expr(inner, Some(&Ty::Bool))?;
                let t = self.truthy(&v)?;
                Ok(V::op(format!("!{}", paren(&t)), Ty::Bool))
            }
            "-" => {
                let v = self.expr(inner, None)?;
                if !v.ty.is_number() {
                    return Err(Gap::Untyped(format!("negation of {}", v.ty)));
                }
                Ok(V::op(format!("-{}", v.wrapped()), v.ty))
            }
            other => Err(Gap::Unsupported(format!("unary {other}"))),
        }
    }

    fn ternary(&mut self, c: &Expr, then: &Expr, otherwise: &Expr, want: Option<&Ty>) -> Lowered<V> {
        let cond = self.expr(c, Some(&Ty::Bool))?;
        let cond = self.truthy(&cond)?;
        if cond == "true" {
            return self.expr(then, want);
        }
        if cond == "false" {
            return self.expr(otherwise, want);
        }
        if let Some(Ty::Opt(inner)) = want
            && (matches!(then, Expr::Null) != matches!(otherwise, Expr::Null))
        {
            let value = if matches!(then, Expr::Null) { otherwise } else { then };
            let value = self.expr(value, Some(inner))?;
            let some = if value.ty.is_opt() {
                self.coerce(value, &Ty::Opt(inner.clone()))?.owned()
            } else {
                format!("Some({})", self.coerce(value, inner)?.owned())
            };
            let (a, b) = if matches!(then, Expr::Null) { ("None".to_owned(), some) } else { (some, "None".to_owned()) };
            return Ok(V::op(format!("if {cond} {{ {a} }} else {{ {b} }}"), Ty::Opt(inner.clone())));
        }
        if let Some(Ty::Opt(inner)) = want {
            let a = self.expr(then, want)?;
            let b = self.expr(otherwise, want)?;
            if a.ty.is_opt() != b.ty.is_opt() {
                let mut wrap = |v: V| -> Lowered<String> {
                    if v.ty.is_opt() {
                        let v = self.coerce(v, &Ty::Opt(inner.clone()))?;
                        Ok(v.owned())
                    } else {
                        let v = self.coerce(v, inner)?;
                        Ok(format!("Some({})", v.owned()))
                    }
                };
                let (a, b) = (wrap(a)?, wrap(b)?);
                return Ok(V::op(format!("if {cond} {{ {a} }} else {{ {b} }}"), Ty::Opt(inner.clone())));
            }
        }
        let a = self.expr(then, want)?;
        if matches!(otherwise, Expr::Null) && !a.ty.is_opt() && a.ty != Ty::Infer {
            let wanted = Ty::Opt(Box::new(a.ty.owned()));
            let a = self.coerce(a, &wanted)?;
            return Ok(V::op(format!("if {cond} {{ {} }} else {{ None }}", a.code), wanted));
        }
        let b = self.expr(otherwise, Some(&a.ty.clone()))?;
        let (a, b) = if want == Some(&Ty::Str) && a.ty != b.ty {
            let (sa, sb) = (self.display(&a)?, self.display(&b)?);
            (V::new(format!("{sa}.to_string()"), Ty::Str), V::new(format!("{sb}.to_string()"), Ty::Str))
        } else {
            self.unify(a, b)?
        };
        let branch = |v: &V| if v.place && !v.ty.is_copy() { v.owned() } else { v.code.clone() };
        Ok(V::op(format!("if {cond} {{ {} }} else {{ {} }}", branch(&a), branch(&b)), a.ty))
    }

    fn elvis(&mut self, c: &Expr, otherwise: &Expr, want: Option<&Ty>) -> Lowered<V> {
        let a = self.expr(c, want)?;
        let b = self.expr(otherwise, None)?;
        let filter = |t: &str| t.to_owned();
        match (&a.ty, &b.ty) {
            (Ty::Str, Ty::Str | Ty::StrRef) | (Ty::StrRef, Ty::StrRef) => {
                let value = if a.place { format!("{}.clone()", a.code) } else { a.code.clone() };
                let fallback = if a.ty == Ty::Str { b.owned() } else { b.code.clone() };
                Ok(V::new(
                    format!("Some({value}).filter(|v| {}).unwrap_or_else(|| {fallback})", filter("!v.is_empty() && v != \"0\"")),
                    a.ty.clone(),
                ))
            }
            (Ty::Opt(inner), _) if **inner == Ty::Str && b.ty.is_str() => Ok(V::new(
                format!(
                    "{}.as_deref().filter(|v| !v.is_empty() && *v != \"0\").unwrap_or({})",
                    a.wrapped(),
                    if b.ty == Ty::Str { format!("&{}", b.code) } else { b.code.clone() }
                ),
                Ty::StrRef,
            )),
            (Ty::Str, Ty::Int(_)) if want == Some(&Ty::Str) => {
                let value = if a.place { format!("{}.clone()", a.code) } else { a.code.clone() };
                Ok(V::new(
                    format!("Some({value}).filter(|v| !v.is_empty() && v != \"0\").unwrap_or_else(|| {}.to_string())", b.wrapped()),
                    Ty::Str,
                ))
            }
            (Ty::Opt(inner), Ty::Int(_)) if **inner == Ty::Str && want == Some(&Ty::Str) => Ok(V::new(
                format!(
                    "{}.clone().filter(|v| !v.is_empty() && v != \"0\").unwrap_or_else(|| {}.to_string())",
                    a.wrapped(),
                    b.wrapped()
                ),
                Ty::Str,
            )),
            (Ty::Opt(x), Ty::Opt(y)) if x.is_str() && y.is_str() => {
                let first = if **x == Ty::Str { format!("{}.as_deref()", a.wrapped()) } else { a.wrapped() };
                let second = if **y == Ty::Str { b.owned() } else { format!("{}.map(str::to_owned)", b.wrapped()) };
                Ok(V::new(
                    format!("{first}.filter(|v| !v.is_empty() && *v != \"0\").map(str::to_owned).or({second})"),
                    Ty::Opt(Box::new(Ty::Str)),
                ))
            }
            (Ty::Opt(x), _) if matches!(**x, Ty::Model(_)) && matches!(otherwise, Expr::Int(0) | Expr::Bool(false) | Expr::Null) => Ok(a),
            (x, y) => Err(Gap::Untyped(format!("?: over {x} and {y}"))),
        }
    }

    fn cast(&mut self, ty: &str, inner: &Expr) -> Lowered<V> {
        if ty == "array" {
            let v = self.expr(inner, None)?;
            return match &v.ty {
                Ty::List(_) | Ty::Map(..) => Ok(v),
                Ty::Opt(item) if matches!(**item, Ty::List(_) | Ty::Map(..)) => Ok(V::new(format!("{}.unwrap_or_default()", v.wrapped()), (**item).clone())),
                other => Err(Gap::Untyped(format!("(array) cast of {other}"))),
            };
        }
        let want = match ty {
            "string" => Ty::Str,
            "int" | "integer" => Ty::Int("i64"),
            "float" | "double" => Ty::Float,
            "bool" | "boolean" => Ty::Bool,
            other => return Err(Gap::Unsupported(format!("({other}) cast"))),
        };
        let v = self.expr(inner, Some(&want))?;
        match (&want, &v.ty) {
            (a, b) if a == b => Ok(v),
            (Ty::Str, _) => {
                let t = self.text(inner)?;
                Ok(V::new(t.owned(), Ty::Str))
            }
            (Ty::Float, Ty::Int(_)) => Ok(V::op(format!("{} as f64", v.wrapped()), Ty::Float)),
            (Ty::Float, Ty::Decimal) => Ok(V::new(format!("{}.to_f64().unwrap_or_default()", v.wrapped()), Ty::Float)),
            (Ty::Int(_), Ty::Float) => Ok(V::op(format!("{} as i64", v.wrapped()), Ty::Int("i64"))),
            (Ty::Int(_), Ty::Int(_)) => Ok(V::op(format!("{} as i64", v.wrapped()), Ty::Int("i64"))),
            (Ty::Int(_), Ty::Str | Ty::StrRef) => Ok(V::new(
                format!("{}.trim_start().chars().enumerate().take_while(|(i, c)| c.is_ascii_digit() || (*i == 0 && matches!(c, '-' | '+'))).map(|(_, c)| c).collect::<String>().parse::<i64>().unwrap_or(0)", v.wrapped()),
                Ty::Int("i64"),
            )),
            (Ty::Bool, _) => Ok(V::op(self.truthy(&v)?, Ty::Bool)),
            (Ty::Int(_), Ty::Opt(inner)) if matches!(**inner, Ty::Int(_)) => Ok(V::new(format!("{}.map_or(0, |v| v as i64)", v.wrapped()), Ty::Int("i64"))),
            (a, b) => Err(Gap::Untyped(format!("({a}) cast of {b}"))),
        }
    }

    fn unify(&mut self, a: V, b: V) -> Lowered<(V, V)> {
        match (&a.ty, &b.ty) {
            (x, y) if x == y => Ok((a, b)),
            (Ty::Str, Ty::StrRef) => {
                let b = V::new(b.owned(), Ty::Str);
                Ok((a, b))
            }
            (Ty::StrRef, Ty::Str) => Ok((V::new(a.owned(), Ty::Str), b)),
            (x, y) if x.is_number() && y.is_number() => self.unify_numbers(a, b),
            (x, y) => Err(Gap::Untyped(format!("branches of {x} and {y}"))),
        }
    }

    pub fn insert_value(&mut self, v: V, to: &Ty, owner: &str, column: &str) -> Lowered<V> {
        if let Some(morph) = column.strip_suffix("_type")
            && self.schema.model(owner).and_then(|i| i.relation(morph)).is_some_and(|r| r.kind == "MorphTo")
            && let Some(model) = v.code.strip_prefix("\"App\\\\Models\\\\").and_then(|c| c.strip_suffix('"'))
            && self.schema.model(model).is_some_and(|m| m.is_model)
        {
            let code = format!("laravel::model::MorphType::of::<{}>()", self.schema.path(model));
            return Ok(V::new(if to.is_opt() { format!("Some({code})") } else { code }, to.clone()));
        }
        match (&v.ty, to) {
            (Ty::Opt(inner), Ty::Int(k)) if matches!(**inner, Ty::Int(_)) => {
                self.fallible = true;
                Ok(V::new(format!("({}.ok_or_else(|| laravel::Error::msg(\"NOT NULL constraint failed: {column}\"))? as {k})", v.wrapped()), to.clone()))
            }
            (Ty::Str | Ty::StrRef, Ty::Int(k)) => {
                self.fallible = true;
                Ok(V::new(format!("{}.trim().parse::<{k}>().map_err(|e| laravel::Error::msg(e.to_string()))?", v.wrapped()), to.clone()))
            }
            _ => self.coerce(v, to),
        }
    }

    pub fn coerce(&mut self, v: V, to: &Ty) -> Lowered<V> {
        if v.place
            && matches!((&v.ty, to), (Ty::Opt(a), Ty::Opt(b)) if **a == Ty::Infer && **b != Ty::Infer)
            && let Some(name) = self.scopes.iter().flat_map(|s| s.iter()).find(|(_, l)| l.code == v.code).map(|(n, _)| n.clone())
        {
            self.refine(&name, to.clone());
            return Ok(V { ty: to.clone(), ..v });
        }
        match (&v.ty, to) {
            (a, b) if a == b => Ok(v),
            (Ty::Other(t), Ty::Str) if t.starts_with("livewire::Input<") => Ok(V::new(format!("{}.text()", v.wrapped()), Ty::Str)),
            (Ty::Other(t), Ty::StrRef) if t.starts_with("livewire::Input<") => Ok(V::new(format!("&{}.text()", v.wrapped()), Ty::StrRef)),
            (Ty::Model(_) | Ty::Opt(_), Ty::Other(t)) if t.starts_with("livewire::Input<") && matches!(v.ty.base(), Ty::Model(_)) => {
                Ok(V::new(format!("livewire::Input::from({})", v.owned()), to.clone()))
            }
            (Ty::StrRef, Ty::Str) => Ok(V::new(v.owned(), Ty::Str)),
            (Ty::Str, Ty::StrRef) => Ok(V { ty: Ty::StrRef, code: if v.place { v.code.clone() } else { v.code.clone() }, ..v }),
            (Ty::Json, Ty::Str | Ty::Opt(_)) if matches!(to.base(), Ty::Str) => {
                self.fallible = true;
                let text = format!("crate::support::json_column_text(&{})?", v.wrapped());
                Ok(V::new(if to.is_opt() { text } else { format!("{text}.unwrap_or_default()") }, to.clone()))
            }
            (Ty::Zoned, Ty::Timestamp) => Ok(V::new(format!("{}.timestamp()", v.wrapped()), Ty::Timestamp)),
            (Ty::Int(_), Ty::Int(k)) => Ok(V::op(format!("{} as {k}", v.wrapped()), Ty::Int(k))),
            (Ty::Int(_), Ty::Float) => Ok(V::op(format!("{} as f64", v.wrapped()), Ty::Float)),
            (Ty::Int(_) | Ty::Float, Ty::Decimal) => self.decimal(v),
            (Ty::Decimal, Ty::Float) => Ok(V::new(format!("{}.to_f64().unwrap_or_default()", v.wrapped()), Ty::Float)),
            (Ty::Str, Ty::Opt(inner)) if **inner == Ty::StrRef => Ok(V::new(format!("Some({}.as_str())", v.wrapped()), to.clone())),
            (_, Ty::Opt(inner)) if !v.ty.is_opt() => {
                let inner_v = self.coerce(v, inner)?;
                Ok(V::new(format!("Some({})", inner_v.owned()), to.clone()))
            }
            (Ty::Opt(a), Ty::Opt(b)) if **a == Ty::StrRef && **b == Ty::Str => Ok(V::new(v.owned(), to.clone())),
            (Ty::Opt(_), Ty::Opt(b)) if **b == v.ty => Ok(V::new(format!("Some({})", v.owned()), to.clone())),
            (Ty::Json, Ty::Map(..) | Ty::List(_)) => {
                self.fallible = true;
                Ok(V::new(format!("serde_json::from_value::<{to}>({}.clone())?", v.wrapped()), to.clone()))
            }
            (Ty::Opt(inner), Ty::Map(..) | Ty::List(_)) if **inner == Ty::Json => {
                self.fallible = true;
                Ok(V::new(format!("{}.clone().map(serde_json::from_value::<{to}>).transpose()?.unwrap_or_default()", v.wrapped()), to.clone()))
            }
            (Ty::Models(m), Ty::Json) if self.schema.model(m).is_some_and(|i| i.plain) => {
                self.fallible = true;
                Ok(V::new(format!("serde_json::to_value(&{})?", v.wrapped()), Ty::Json))
            }
            (Ty::Map(..) | Ty::List(_), Ty::Json) => {
                self.fallible = true;
                Ok(V::new(format!("if {0}.is_empty() {{ serde_json::Value::Array(Vec::new()) }} else {{ serde_json::to_value(&{0})? }}", v.wrapped()), Ty::Json))
            }
            (Ty::Date, Ty::Zoned) => {
                self.fallible = true;
                Ok(V::new(format!("{}.to_zoned_datetime(crate::clock::time_zone())?", v.wrapped()), Ty::Zoned))
            }
            (Ty::Zoned, Ty::Date) => Ok(V::new(format!("{}.date()", v.wrapped()), Ty::Date)),
            (Ty::Timestamp, Ty::Zoned) => Ok(V::new(format!("{}.to_zoned_datetime(crate::clock::time_zone())", v.wrapped()), Ty::Zoned)),
            (Ty::Opt(a), Ty::Opt(b)) if **a == Ty::Zoned && **b == Ty::Timestamp => Ok(V::new(format!("{}.map(|d| d.timestamp())", v.wrapped()), to.clone())),
            (Ty::Opt(a), Ty::Opt(b)) if **a == Ty::Zoned && **b == Ty::Date => Ok(V::new(format!("{}.map(|d| d.date())", v.wrapped()), to.clone())),
            (Ty::Opt(a), Ty::Opt(b)) if **a == Ty::Str && **b == Ty::StrRef => Ok(V::new(format!("{}.as_deref()", v.wrapped()), to.clone())),
            (Ty::Opt(a), Ty::Opt(b)) if matches!((&**a, &**b), (Ty::Int(x), Ty::Int(y)) if x != y) => {
                let Ty::Int(k) = &**b else { unreachable!() };
                Ok(V::new(format!("{}.map(|v| v as {k})", v.wrapped()), to.clone()))
            }
            (_, Ty::Infer) => Ok(v),
            (Ty::Opt(a), Ty::Model(b)) if self.hook.is_some() && matches!(&**a, Ty::Model(x) if x == b) && !v.place => {
                self.fallible = true;
                Ok(V::new(format!("{}.ok_or_else(|| laravel::Error::msg(\"Attempt to read property on null\"))?", v.wrapped()), to.clone()))
            }
            (a, b) => Err(Gap::Untyped(format!("{a} where {b} is expected"))),
        }
    }

    pub fn truthy(&mut self, v: &V) -> Lowered<String> {
        Ok(match &v.ty {
            Ty::Bool => v.code.clone(),
            Ty::Int(_) => format!("{} != 0", v.wrapped()),
            Ty::Float => format!("{} != 0.0", v.wrapped()),
            Ty::Decimal => format!("!{}.is_zero()", v.wrapped()),
            Ty::Str | Ty::StrRef => format!("!{0}.is_empty() && {0} != \"0\"", v.wrapped()),
            Ty::Opt(inner) => match &**inner {
                Ty::Str | Ty::StrRef => format!("{}.as_deref().is_some_and(|v| !v.is_empty() && v != \"0\")", v.wrapped()),
                Ty::Int(_) => format!("{}.is_some_and(|v| v != 0)", v.wrapped()),
                Ty::Bool => format!("{}.unwrap_or(false)", v.wrapped()),
                Ty::Model(_) | Ty::Timestamp | Ty::Date | Ty::Ulid | Ty::Uuid | Ty::Ip | Ty::Enum(_) => format!("{}.is_some()", v.wrapped()),
                Ty::Json => format!("{}.as_ref().is_some_and({JSON_TRUTHY})", v.wrapped()),
                other => return Err(Gap::Untyped(format!("truthiness of Option<{other}>"))),
            },
            Ty::Model(_) | Ty::Timestamp | Ty::Zoned | Ty::Date | Ty::Ulid | Ty::Uuid | Ty::Ip | Ty::Enum(_) => "true".into(),
            Ty::List(_) | Ty::Map(_, _) | Ty::Models(_) => format!("!{}.is_empty()", v.wrapped()),
            Ty::Json => format!("({JSON_TRUTHY})(&{})", v.wrapped()),
            Ty::Other(t) if t.starts_with("livewire::Input<") => format!("{}.is_truthy()", v.wrapped()),
            other => return Err(Gap::Untyped(format!("truthiness of {other}"))),
        })
    }
}

fn is_arithmetic(e: &Expr) -> bool {
    matches!(e, Expr::Binary(op, ..) if matches!(op.as_str(), "+" | "-" | "*" | "/"))
}

const JSON_TRUTHY: &str = "|v: &serde_json::Value| match v { serde_json::Value::Null => false, serde_json::Value::Bool(b) => *b, serde_json::Value::Array(a) => !a.is_empty(), serde_json::Value::Object(o) => !o.is_empty(), serde_json::Value::String(s) => !s.is_empty() && s != \"0\", serde_json::Value::Number(n) => n.as_f64() != Some(0.0) }";

fn month_shift(name: &str) -> Option<(&'static str, &'static str)> {
    let (sign, rest) = if let Some(r) = name.strip_prefix("sub") { ("-", r) } else { ("", name.strip_prefix("add")?) };
    let unit = match rest {
        "Month" | "Months" => "month",
        "Year" | "Years" => "year",
        _ => return None,
    };
    Some((sign, unit))
}

fn strip_outer(code: &str) -> &str {
    let Some(inner) = code.strip_prefix('(').and_then(|c| c.strip_suffix(')')) else { return code };
    let mut depth = 0i32;
    for c in inner.chars() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return code;
                }
            }
            _ => {}
        }
    }
    if depth == 0 { inner } else { code }
}

fn paren(code: &str) -> String {
    if code.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | ':' | '(' | ')')) && !code.contains(' ') {
        code.to_owned()
    } else {
        format!("({code})")
    }
}

fn format_call(format: &str, args: &[String]) -> String {
    if args.is_empty() {
        format!("format!({})", rust_string_raw(format))
    } else {
        format!("format!({}, {})", rust_string_raw(format), args.join(", "))
    }
}

fn rust_string_raw(format: &str) -> String {
    let mut out = String::from("\"");
    for c in format.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn flatten_concat(e: &Expr, out: &mut Vec<Expr>) {
    match e {
        Expr::Binary(op, l, r) if op == "." => {
            flatten_concat(l, out);
            flatten_concat(r, out);
        }
        Expr::Interp(parts) => {
            for part in parts {
                match part {
                    Part::Text(t) => out.push(Expr::Str(t.clone())),
                    Part::Expr(e) => out.push(e.clone()),
                }
            }
        }
        other => out.push(other.clone()),
    }
}

fn literal_alternatives(pattern: &str) -> Option<(Vec<String>, bool)> {
    let delimiter = pattern.chars().next()?;
    let end = pattern.rfind(delimiter)?;
    if end == 0 {
        return None;
    }
    let body = &pattern[1..end];
    let flags = &pattern[end + 1..];
    if !flags.chars().all(|f| f == 'i') {
        return None;
    }
    let body = body.strip_prefix('(').and_then(|b| b.strip_suffix(')')).unwrap_or(body);
    let mut words = Vec::new();
    for alt in body.split('|') {
        let mut word = String::new();
        let mut chars = alt.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    let next = chars.next()?;
                    if next.is_alphanumeric() {
                        return None;
                    }
                    word.push(next);
                }
                c if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' || c == '/' => word.push(c),
                _ => return None,
            }
        }
        if word.is_empty() {
            return None;
        }
        words.push(word);
    }
    Some((words, flags.contains('i')))
}

fn array_kinds(stmts: &[Stmt]) -> BTreeMap<String, &'static str> {
    fn walk(stmts: &[Stmt], out: &mut BTreeMap<String, &'static str>) {
        for stmt in stmts {
            match stmt {
                Stmt::Expr(Expr::Assign(target, _)) => {
                    if let Expr::Index(base, key) = &**target
                        && let Expr::Var(name) = &**base
                    {
                        let kind = if key.is_some() { "map" } else { "list" };
                        match out.get(name) {
                            Some(prev) if *prev != kind => {
                                out.insert(name.clone(), "mixed");
                            }
                            _ => {
                                out.insert(name.clone(), kind);
                            }
                        }
                    }
                }
                Stmt::If(arms, otherwise) => {
                    arms.iter().for_each(|(_, b)| walk(b, out));
                    if let Some(b) = otherwise {
                        walk(b, out);
                    }
                }
                Stmt::Foreach(_, _, _, b) => walk(b, out),
                Stmt::Try(b, c) => {
                    walk(b, out);
                    c.iter().for_each(|(_, _, b)| walk(b, out));
                }
                _ => {}
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(stmts, &mut out);
    out
}

fn count_writes(stmts: &[Stmt], depth: usize, out: &mut BTreeMap<String, bool>) {
    for stmt in stmts {
        match stmt {
            Stmt::Expr(Expr::Assign(target, _)) => {
                if let Expr::Prop(recv, field, _) = &**target
                    && matches!(&**recv, Expr::Var(v) if v == "this")
                {
                    let seen = out.contains_key(field);
                    out.insert(field.clone(), depth > 0 || seen);
                }
            }
            Stmt::If(arms, otherwise) => {
                for (_, body) in arms {
                    count_writes(body, depth + 1, out);
                }
                if let Some(body) = otherwise {
                    count_writes(body, depth + 1, out);
                }
            }
            _ => {}
        }
    }
}

fn chain_root(e: &Expr) -> Option<&str> {
    match e {
        Expr::Method(recv, _, _) => match &**recv {
            Expr::Var(v) if v != "this" => Some(v),
            inner => chain_root(inner),
        },
        _ => None,
    }
}

fn always_returns(stmts: &[Stmt]) -> bool {
    match stmts.last() {
        Some(Stmt::Return(_)) => true,
        Some(Stmt::If(arms, Some(otherwise))) => arms.iter().all(|(_, body)| always_returns(body)) && always_returns(otherwise),
        _ => false,
    }
}

fn count_assignments(stmts: &[Stmt], out: &mut BTreeMap<String, usize>) {
    for stmt in stmts {
        match stmt {
            Stmt::Expr(Expr::Assign(target, _) | Expr::AssignOp(_, target, _)) => {
                if let Expr::Var(name) = &**target {
                    *out.entry(name.clone()).or_default() += 1;
                }
            }
            Stmt::If(arms, otherwise) => {
                for (_, body) in arms {
                    count_assignments(body, out);
                }
                if let Some(body) = otherwise {
                    count_assignments(body, out);
                }
            }
            Stmt::Foreach(_, _, _, body) | Stmt::While(_, body) => {
                let mut inner = BTreeMap::new();
                count_assignments(body, &mut inner);
                for (name, n) in inner {
                    let entry = out.entry(name).or_default();
                    *entry += if *entry > 0 || n > 1 { n + 1 } else { n };
                }
            }
            Stmt::Try(body, catches) => {
                count_assignments(body, out);
                for (_, _, b) in catches {
                    count_assignments(b, out);
                }
            }
            Stmt::Expr(Expr::Call(f, args)) if f == TRANSACTION => {
                if let Some(Arg { value: Expr::Closure(closure), .. }) = args.first()
                    && let Body::Block(body) = &closure.body
                {
                    count_assignments(body, out);
                }
            }
            _ => {}
        }
    }
}

fn and_guard(cond: &Expr) -> Option<(String, Option<Expr>)> {
    fn conjuncts(e: &Expr, out: &mut Vec<Expr>) {
        match e {
            Expr::Binary(op, l, r) if op == "&&" => {
                conjuncts(l, out);
                conjuncts(r, out);
            }
            other => out.push(other.clone()),
        }
    }
    let mut parts = Vec::new();
    conjuncts(cond, &mut parts);
    if parts.len() < 2 {
        return None;
    }
    let Expr::Var(var) = parts.first()? else { return None };
    let rest = parts[1..]
        .iter()
        .filter(|p| !matches!(p, Expr::Var(v) if v == var))
        .cloned()
        .reduce(|a, b| Expr::Binary("&&".into(), Box::new(a), Box::new(b)));
    Some((var.clone(), rest))
}

fn null_guard(cond: &Expr) -> Option<(String, Option<Expr>)> {
    fn disjuncts(e: &Expr, out: &mut Vec<Expr>) {
        match e {
            Expr::Binary(op, l, r) if op == "||" => {
                disjuncts(l, out);
                disjuncts(r, out);
            }
            other => out.push(other.clone()),
        }
    }
    let Expr::Unary(op, inner) = cond else { return None };
    if op != "!" {
        return None;
    }
    let mut parts = Vec::new();
    disjuncts(inner, &mut parts);
    let Expr::Unary(not, var) = parts.first()? else { return None };
    let Expr::Var(var) = &**var else { return None };
    if not != "!" {
        return None;
    }
    let rest = parts[1..].iter().cloned().reduce(|a, b| Expr::Binary("||".into(), Box::new(a), Box::new(b)));
    Some((var.clone(), rest))
}

pub fn indent(code: &str, levels: usize) -> String {
    let pad = "    ".repeat(levels);
    code.lines()
        .map(|l| if l.is_empty() { String::new() } else { format!("{pad}{l}") })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn method_name(php: &str) -> String {
    ident(&snake(php))
}

fn probe_blocks(stmt: &Stmt) -> Vec<&[Stmt]> {
    match stmt {
        Stmt::If(arms, otherwise) => arms.iter().map(|(_, body)| body.as_slice()).chain(otherwise.as_deref()).collect(),
        Stmt::Try(body, catches) => std::iter::once(body.as_slice()).chain(catches.iter().map(|(_, _, b)| b.as_slice())).collect(),
        Stmt::While(_, body) => vec![body.as_slice()],
        _ => Vec::new(),
    }
}
