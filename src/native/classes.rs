use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::ast::{self, Arg, Body, Class, Expr, Stmt};
use super::lower::{Ctx, Gap};
use super::schema::{ModelInfo, Schema};
use super::ty::Ty;
use crate::naming::{ident, snake};

pub const DIRS: &[&str] = &["app/Classes", "app/Helpers", "app/Services", "app/Enums", "app/Http/Middleware"];

pub struct AppClass {
    pub key: String,
    pub fqcn: String,
    pub dir: String,
    pub class: Class,
}

pub fn route_aliases(php_app: &Path) -> Vec<(String, String)> {
    let routes = std::fs::read_to_string(php_app.join("routes/web.php")).unwrap_or_default();
    super::http::middleware_aliases(php_app)
        .into_iter()
        .filter(|(alias, _)| routes.contains(&format!("middleware('{alias}')")) || routes.contains(&format!("'middleware' => '{alias}'")))
        .collect()
}

fn route_aliased(php_app: &Path, fqcn: &str) -> bool {
    route_aliases(php_app).iter().any(|(_, class)| class == fqcn)
}

pub fn load(php_app: &Path, taken: &BTreeSet<String>) -> Vec<AppClass> {
    let mut out: Vec<AppClass> = Vec::new();
    for dir in DIRS {
        for entry in walkdir::WalkDir::new(php_app.join(dir)).sort_by_file_name().into_iter().flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "php") {
                continue;
            }
            let Ok(source) = std::fs::read_to_string(path) else { continue };
            let Some(class) = ast::parse_class(&source) else { continue };
            if class.name.is_empty() {
                continue;
            }
            if *dir == "app/Http/Middleware" && !route_aliased(php_app, &format!("{}\\{}", class.namespace, class.name)) {
                continue;
            }
            if class.is_enum && class.methods.is_empty() {
                continue;
            }
            let fqcn = format!("{}\\{}", class.namespace, class.name);
            let mut key = class.name.clone();
            if !class.is_enum && (taken.contains(&key) || out.iter().any(|c| c.key == key)) {
                let segment = class.namespace.rsplit('\\').next().unwrap_or("App");
                let singular = segment.strip_suffix("sses").map(|s| format!("{s}ss")).unwrap_or_else(|| segment.trim_end_matches('s').to_owned());
                key = format!("{}{}", class.name, singular);
            }
            out.push(AppClass { key, fqcn, dir: (*dir).to_owned(), class });
        }
    }
    out
}

pub fn aliases(class: &Class, schema: &Schema) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for (alias, fqcn) in &class.uses {
        if let Some(key) = schema.by_fqcn.get(fqcn) {
            map.insert(alias.clone(), key.clone());
        } else if let Some(name) = fqcn.strip_prefix("App\\Enums\\")
            && schema.enums.contains_key(name)
        {
            map.insert(alias.clone(), name.to_owned());
        }
    }
    for (fqcn, key) in &schema.by_fqcn {
        if let Some(short) = fqcn.strip_prefix(&format!("{}\\", class.namespace))
            && !short.contains('\\')
        {
            map.entry(short.to_owned()).or_insert_with(|| key.clone());
        }
    }
    map
}

#[derive(Debug, Clone)]
enum Site {
    Num,
    Bool,
    Str,
    Null,
    Object(Vec<(String, Expr)>),
    Param(String),
    Same(String),
    Deferred(Expr),
}

fn site(e: &Expr) -> Site {
    match e {
        Expr::Int(_) | Expr::Float(_) => Site::Num,
        Expr::Cast(t, inner) if t == "object" => match &**inner {
            Expr::Array(items) => Site::Object(
                items
                    .iter()
                    .filter_map(|(k, v)| match k {
                        Some(Expr::Str(k)) => Some((k.clone(), v.clone())),
                        _ => None,
                    })
                    .collect(),
            ),
            other => Site::Deferred(other.clone()),
        },
        Expr::Cast(t, _) if matches!(t.as_str(), "float" | "double" | "int" | "integer") => Site::Num,
        Expr::Cast(t, _) if matches!(t.as_str(), "bool" | "boolean") => Site::Bool,
        Expr::Call(f, _) if matches!(f.as_str(), "number_format" | "round" | "abs") => Site::Num,
        Expr::Binary(op, _, _) if matches!(op.as_str(), "+" | "-" | "*" | "/") => Site::Num,
        Expr::Bool(_) => Site::Bool,
        Expr::Binary(op, _, _) if matches!(op.as_str(), "==" | "===" | "!=" | "!==" | "<" | ">" | "<=" | ">=" | "&&" | "||") => {
            Site::Bool
        }
        Expr::Unary(op, _) if op == "!" => Site::Bool,
        Expr::Ternary(_, Some(a), b) => match (site(a), site(b)) {
            (Site::Bool, Site::Bool) => Site::Bool,
            (Site::Num, Site::Num) => Site::Num,
            (a, _) => a,
        },
        Expr::Str(_) | Expr::Interp(_) => Site::Str,
        Expr::Binary(op, _, _) if op == "." => Site::Str,
        Expr::Null => Site::Null,
        Expr::Var(v) => Site::Param(v.clone()),
        Expr::Prop(recv, name, _) if matches!(&**recv, Expr::Var(v) if v == "this") => Site::Same(name.clone()),
        other => Site::Deferred(other.clone()),
    }
}

fn collect_writes(stmts: &[Stmt], out: &mut BTreeMap<String, Vec<Expr>>) {
    for stmt in stmts {
        match stmt {
            Stmt::Expr(Expr::Assign(target, value)) => {
                if let Expr::Prop(recv, name, _) = &**target
                    && matches!(&**recv, Expr::Var(v) if v == "this")
                {
                    out.entry(name.clone()).or_default().push((**value).clone());
                }
            }
            Stmt::If(arms, otherwise) => {
                for (cond, body) in arms {
                    if is_array_check(cond) {
                        continue;
                    }
                    collect_writes(body, out);
                }
                if let Some(body) = otherwise {
                    collect_writes(body, out);
                }
            }
            Stmt::Try(body, catches) => {
                collect_writes(body, out);
                for (_, _, body) in catches {
                    collect_writes(body, out);
                }
            }
            _ => {}
        }
    }
}

pub fn is_array_check(cond: &Expr) -> bool {
    matches!(cond, Expr::Call(f, _) if f == "is_array" || f == "is_object")
}

pub struct ClassPlan {
    pub info: ModelInfo,
    pub structs: Vec<(String, Vec<(String, String, Ty)>)>,
    pub field_order: Vec<String>,
    pub notes: Vec<String>,
    pub blocked: Option<Gap>,
}

pub fn infer(schema: &Schema, app: &AppClass, base: ModelInfo, call_sites: &[CallSite]) -> ClassPlan {
    let mut info = base;
    let mut structs = Vec::new();
    let mut notes = Vec::new();
    let mut field_order = Vec::new();
    let mut writes: BTreeMap<String, Vec<Expr>> = BTreeMap::new();
    for method in &app.class.methods {
        collect_writes(&method.body, &mut writes);
    }
    let ctor = app.class.methods.iter().find(|m| m.name == "__construct");
    let mut input_params = BTreeMap::new();
    if let Some(ctor) = ctor {
        for (index, p) in ctor.params.iter().enumerate() {
            if p.ty.is_some() || !uses_members(&ctor.body, &p.name) {
                continue;
            }
            let name = format!("{}{}", app.key, studly(&p.name));
            let mut fields: Vec<String> = Vec::new();
            members(&ctor.body, &p.name, &mut fields);
            let mut typed: BTreeMap<String, Ty> = BTreeMap::new();
            for site in call_sites.iter().filter(|s| s.class == app.key) {
                let Some(Expr::Array(items)) = site.arg(index, &p.name) else { continue };
                for (k, v) in items {
                    let Some(Expr::Str(k)) = k else { continue };
                    if !fields.contains(&k) {
                        fields.push(k.clone());
                    }
                    let Some(caller) = schema.model(&site.caller) else { continue };
                    if let Some(ty) = expr_ty(schema, caller, &v) {
                        let ty = money(&ty);
                        let merged = match typed.remove(&k) {
                            None => Some(ty),
                            Some(prev) => unify(&prev, &ty),
                        };
                        match merged {
                            Some(t) => {
                                typed.insert(k.clone(), t);
                            }
                            None => notes.push(format!("{}::new: call sites disagree on the type of `{k}`", app.key)),
                        }
                    }
                }
            }
            input_params.insert(p.name.clone(), (name, fields, typed));
        }
    }
    let mut deferred = Vec::new();
    for (prop, declared, default) in &app.class.props {
        let field = ident(&snake(prop));
        field_order.push(prop.clone());
        if let Some(declared) = declared.as_deref().filter(|d| *d != "object") {
            match declared_ty(schema, &info, declared) {
                Some(ty) => {
                    info.fields.insert(prop.clone(), (field, ty));
                }
                None => deferred.push((prop.clone(), Gap::Unbound(format!("property type {declared}")))),
            }
            continue;
        }
        let mut sites: Vec<Site> = default.iter().map(site).collect();
        sites.extend(writes.get(prop).into_iter().flatten().map(site));
        let mut object = None;
        let (mut num, mut boolean, mut string, mut null, mut other) = (false, false, false, default.is_none(), Vec::new());
        for s in &sites {
            match s {
                Site::Num => num = true,
                Site::Bool => boolean = true,
                Site::Str => string = true,
                Site::Null => null = true,
                Site::Object(fields) => object = Some(fields.clone()),
                Site::Param(p) => other.push(Site::Param(p.clone())),
                Site::Same(q) => other.push(Site::Same(q.clone())),
                Site::Deferred(e) => other.push(Site::Deferred(e.clone())),
            }
        }
        let ty = if let Some(fields) = object {
            let name = format!("{}{}", app.key, studly(prop));
            let mut struct_fields = Vec::new();
            for (k, v) in &fields {
                let ty = match site(v) {
                    Site::Num => Ty::Decimal,
                    Site::Bool => Ty::Bool,
                    _ => Ty::Str,
                };
                struct_fields.push((k.clone(), ident(&snake(k)), ty));
            }
            structs.push((name.clone(), struct_fields));
            Some(Ty::Model(name))
        } else if num && !boolean && !string {
            Some(Ty::Decimal)
        } else if boolean && !num && !string {
            Some(Ty::Bool)
        } else if string && !num && !boolean {
            Some(if null { Ty::Opt(Box::new(Ty::Str)) } else { Ty::Str })
        } else {
            None
        };
        match ty {
            Some(ty) => {
                info.fields.insert(prop.clone(), (field, ty));
            }
            None => deferred.push((prop.clone(), Gap::Untyped(format!("property ${prop}")))),
        }
    }
    for (param, (name, fields, typed)) in &input_params {
        let mut struct_fields = Vec::new();
        for f in fields {
            let ty = typed
                .get(f)
                .cloned()
                .or_else(|| ctor.and_then(|c| c.params.iter().find(|p| &p.name == f)).and_then(|p| p.ty.as_deref()).and_then(|t| declared_ty(schema, &info, t)))
                .or_else(|| info.fields.get(f).map(|(_, t)| t.clone()));
            match ty {
                Some(ty) => struct_fields.push((f.clone(), ident(&snake(f)), Ty::Opt(Box::new(strip_opt(&ty))))),
                None => notes.push(format!("{}: input field `{f}` of ${param} stays untyped", app.key)),
            }
        }
        structs.push((name.clone(), struct_fields.clone()));
        info.inputs.insert(param.clone(), name.clone());
    }
    let mut blocked = None;
    let ctor_ctx_params = input_params.clone();
    for (prop, gap) in deferred {
        let sites: Vec<Expr> = writes.get(&prop).cloned().unwrap_or_default();
        let mut found: Option<Ty> = None;
        for e in &sites {
            let ty = match site(e) {
                Site::Same(q) => info.fields.get(&q).map(|(_, t)| t.clone()),
                Site::Param(p) => ctor
                    .and_then(|c| c.params.iter().find(|x| x.name == p))
                    .and_then(|x| x.ty.as_deref().and_then(|t| declared_ty(schema, &info, t)).or_else(|| default_ty(x.default.as_ref()))),
                Site::Deferred(e) => member_ty(&e, &ctor_ctx_params, &structs).or_else(|| expr_ty(schema, &info, &e)),
                Site::Null => None,
                _ => None,
            };
            if let Some(ty) = ty {
                found = Some(match found {
                    None => ty,
                    Some(prev) => unify(&prev, &ty).unwrap_or(prev),
                });
            }
        }
        match found {
            Some(ty) => {
                let field = ident(&snake(&prop));
                info.fields.insert(prop.clone(), (field, ty));
            }
            None => {
                notes.push(format!("{}: property ${prop} has no typed assignment", app.key));
                blocked.get_or_insert(gap);
            }
        }
    }
    ClassPlan { info, structs, field_order, notes, blocked }
}

fn strip_opt(ty: &Ty) -> Ty {
    match ty {
        Ty::Opt(inner) => strip_opt(inner),
        other => other.clone(),
    }
}

fn default_ty(e: Option<&Expr>) -> Option<Ty> {
    match e? {
        Expr::Bool(_) => Some(Ty::Bool),
        Expr::Int(_) | Expr::Float(_) => Some(Ty::Decimal),
        Expr::Str(_) => Some(Ty::Str),
        _ => None,
    }
}

fn member_ty(
    e: &Expr,
    inputs: &BTreeMap<String, (String, Vec<String>, BTreeMap<String, Ty>)>,
    structs: &[(String, Vec<(String, String, Ty)>)],
) -> Option<Ty> {
    match e {
        Expr::Binary(op, l, r) if op == "??" => member_ty(l, inputs, structs).or_else(|| member_ty(r, inputs, structs)),
        Expr::Prop(recv, key, _) => {
            let Expr::Var(param) = &**recv else { return None };
            let (name, _, _) = inputs.get(param)?;
            let (_, fields) = structs.iter().find(|(n, _)| n == name)?;
            fields.iter().find(|(k, _, _)| k == key).map(|(_, _, t)| t.clone())
        }
        _ => None,
    }
}

fn uses_members(stmts: &[Stmt], param: &str) -> bool {
    let mut found = Vec::new();
    members(stmts, param, &mut found);
    !found.is_empty()
}

fn members(stmts: &[Stmt], param: &str, out: &mut Vec<String>) {
    fn walk(e: &Expr, param: &str, out: &mut Vec<String>) {
        match e {
            Expr::Prop(recv, name, _) => {
                if matches!(&**recv, Expr::Var(v) if v == param) && !out.contains(name) {
                    out.push(name.clone());
                }
                walk(recv, param, out);
            }
            Expr::Method(recv, _, args) => {
                walk(recv, param, out);
                args.iter().for_each(|a| walk(&a.value, param, out));
            }
            Expr::Binary(_, l, r) | Expr::Assign(l, r) | Expr::AssignOp(_, l, r) => {
                walk(l, param, out);
                walk(r, param, out);
            }
            Expr::Unary(_, x) | Expr::Cast(_, x) | Expr::Throw(x) => walk(x, param, out),
            Expr::Ternary(c, a, b) => {
                walk(c, param, out);
                if let Some(a) = a {
                    walk(a, param, out);
                }
                walk(b, param, out);
            }
            Expr::Call(_, args) | Expr::Static(_, _, args) | Expr::New(_, args) => {
                args.iter().for_each(|a| walk(&a.value, param, out))
            }
            Expr::Array(items) => items.iter().for_each(|(_, v)| walk(v, param, out)),
            Expr::Closure(c) => match &c.body {
                Body::Expr(e) => walk(e, param, out),
                Body::Block(b) => members(b, param, out),
            },
            _ => {}
        }
    }
    for stmt in stmts {
        match stmt {
            Stmt::Expr(e) | Stmt::Return(Some(e)) => walk(e, param, out),
            Stmt::If(arms, otherwise) => {
                for (c, b) in arms {
                    walk(c, param, out);
                    members(b, param, out);
                }
                if let Some(b) = otherwise {
                    members(b, param, out);
                }
            }
            Stmt::Try(b, catches) => {
                members(b, param, out);
                catches.iter().for_each(|(_, _, b)| members(b, param, out));
            }
            Stmt::Foreach(e, _, _, b) => {
                walk(e, param, out);
                members(b, param, out);
            }
            _ => {}
        }
    }
}

pub fn declared_ty(schema: &Schema, info: &ModelInfo, declared: &str) -> Option<Ty> {
    let declared = declared.trim_start_matches('\\');
    if let Some(inner) = declared.strip_prefix('?') {
        return Some(Ty::Opt(Box::new(strip_opt(&declared_ty(schema, info, inner)?))));
    }
    if declared.contains('|') {
        let parts: Vec<&str> = declared.split('|').map(str::trim).collect();
        let classes: Vec<&str> = parts
            .iter()
            .copied()
            .filter(|p| !matches!(*p, "null" | "int" | "false" | "bool"))
            .collect();
        if let [class] = classes.as_slice()
            && parts.iter().all(|p| matches!(*p, "null" | "int" | "false") || p == class)
        {
            return Some(Ty::Opt(Box::new(strip_opt(&declared_ty(schema, info, class)?))));
        }
        return None;
    }
    Some(match declared {
        "string" => Ty::Str,
        "int" => Ty::Int("i64"),
        "float" => Ty::Float,
        "bool" => Ty::Bool,
        "CarbonInterface" | "Carbon" | "CarbonImmutable" | "Carbon\\Carbon" | "Carbon\\CarbonInterface" => Ty::Zoned,
        other => {
            let key = info.aliases.get(other).cloned().or_else(|| schema.by_fqcn.get(other).cloned())?;
            if schema.enums.contains_key(&key) {
                Ty::Enum(key)
            } else {
                Ty::Model(key)
            }
        }
    })
}

fn money(ty: &Ty) -> Ty {
    match ty {
        Ty::Int(_) | Ty::Float => Ty::Decimal,
        Ty::Opt(inner) => Ty::Opt(Box::new(money(inner))),
        Ty::StrRef => Ty::Str,
        other => other.clone(),
    }
}

fn unify(a: &Ty, b: &Ty) -> Option<Ty> {
    if a == b {
        return Some(a.clone());
    }
    match (a, b) {
        (Ty::Opt(x), y) | (y, Ty::Opt(x)) if strip_opt(x) == strip_opt(y) => Some(Ty::Opt(Box::new(strip_opt(y)))),
        _ => None,
    }
}

pub fn expr_ty(schema: &Schema, info: &ModelInfo, e: &Expr) -> Option<Ty> {
    let empty = BTreeMap::new();
    let mut ctx = Ctx::new(schema, info, &empty, false, Vec::new(), None, &[]);
    ctx.probing = true;
    ctx.expr(e, None).ok().map(|v| v.ty.owned())
}

pub struct CallSite {
    pub caller: String,
    pub class: String,
    pub args: Vec<Arg>,
}

impl CallSite {
    pub fn arg(&self, index: usize, name: &str) -> Option<Expr> {
        self.args
            .iter()
            .find(|a| a.name.as_deref() == Some(name))
            .or_else(|| self.args.get(index).filter(|a| a.name.is_none()))
            .map(|a| match &a.value {
                Expr::Cast(t, inner) if t == "object" => (**inner).clone(),
                other => other.clone(),
            })
    }
}

pub fn call_sites(caller: &str, class: &Class, aliases: &BTreeMap<String, String>, out: &mut Vec<CallSite>) {
    fn walk(e: &Expr, caller: &str, aliases: &BTreeMap<String, String>, out: &mut Vec<CallSite>) {
        if let Expr::New(class, args) = e
            && let Some(key) = aliases.get(class.trim_start_matches('\\'))
        {
            out.push(CallSite { caller: caller.to_owned(), class: key.clone(), args: args.clone() });
        }
        match e {
            Expr::Prop(r, _, _) => walk(r, caller, aliases, out),
            Expr::Method(r, _, args) => {
                walk(r, caller, aliases, out);
                args.iter().for_each(|a| walk(&a.value, caller, aliases, out));
            }
            Expr::Binary(_, l, r) | Expr::Assign(l, r) | Expr::AssignOp(_, l, r) => {
                walk(l, caller, aliases, out);
                walk(r, caller, aliases, out);
            }
            Expr::Unary(_, x) | Expr::Cast(_, x) | Expr::Throw(x) => walk(x, caller, aliases, out),
            Expr::Ternary(c, a, b) => {
                walk(c, caller, aliases, out);
                if let Some(a) = a {
                    walk(a, caller, aliases, out);
                }
                walk(b, caller, aliases, out);
            }
            Expr::Call(_, args) | Expr::Static(_, _, args) | Expr::New(_, args) => {
                args.iter().for_each(|a| walk(&a.value, caller, aliases, out))
            }
            Expr::Array(items) => items.iter().for_each(|(_, v)| walk(v, caller, aliases, out)),
            Expr::Closure(c) => match &c.body {
                Body::Expr(e) => walk(e, caller, aliases, out),
                Body::Block(b) => stmts(b, caller, aliases, out),
            },
            _ => {}
        }
    }
    fn stmts(body: &[Stmt], caller: &str, aliases: &BTreeMap<String, String>, out: &mut Vec<CallSite>) {
        for stmt in body {
            match stmt {
                Stmt::Expr(e) | Stmt::Return(Some(e)) => walk(e, caller, aliases, out),
                Stmt::If(arms, otherwise) => {
                    for (c, b) in arms {
                        walk(c, caller, aliases, out);
                        stmts(b, caller, aliases, out);
                    }
                    if let Some(b) = otherwise {
                        stmts(b, caller, aliases, out);
                    }
                }
                Stmt::Try(b, catches) => {
                    stmts(b, caller, aliases, out);
                    catches.iter().for_each(|(_, _, b)| stmts(b, caller, aliases, out));
                }
                Stmt::Foreach(e, _, _, b) => {
                    walk(e, caller, aliases, out);
                    stmts(b, caller, aliases, out);
                }
                _ => {}
            }
        }
    }
    for method in &class.methods {
        stmts(&method.body, caller, aliases, out);
    }
}

pub fn studly(name: &str) -> String {
    let mut out = String::new();
    let mut upper = true;
    for c in name.chars() {
        if c == '_' {
            upper = true;
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

pub fn param_hints(schema: &Schema, info: &ModelInfo, class: &Class) -> BTreeMap<String, Ty> {
    fn walk(e: &Expr, found: &mut Vec<(String, Vec<Arg>)>) {
        match e {
            Expr::Method(recv, name, args) => {
                if matches!(&**recv, Expr::Var(v) if v == "this") {
                    found.push((name.clone(), args.clone()));
                }
                walk(recv, found);
                args.iter().for_each(|a| walk(&a.value, found));
            }
            Expr::Prop(r, _, _) | Expr::Unary(_, r) | Expr::Cast(_, r) => walk(r, found),
            Expr::Binary(_, l, r) | Expr::Assign(l, r) | Expr::AssignOp(_, l, r) => {
                walk(l, found);
                walk(r, found);
            }
            Expr::Ternary(c, a, b) => {
                walk(c, found);
                if let Some(a) = a {
                    walk(a, found);
                }
                walk(b, found);
            }
            Expr::Call(_, args) | Expr::Static(_, _, args) | Expr::New(_, args) => args.iter().for_each(|a| walk(&a.value, found)),
            Expr::Array(items) => items.iter().for_each(|(_, v)| walk(v, found)),
            _ => {}
        }
    }
    fn stmts(body: &[Stmt], found: &mut Vec<(String, Vec<Arg>)>) {
        for stmt in body {
            match stmt {
                Stmt::Expr(e) | Stmt::Return(Some(e)) => walk(e, found),
                Stmt::If(arms, otherwise) => {
                    for (c, b) in arms {
                        walk(c, found);
                        stmts(b, found);
                    }
                    if let Some(b) = otherwise {
                        stmts(b, found);
                    }
                }
                Stmt::Try(b, c) => {
                    stmts(b, found);
                    c.iter().for_each(|(_, _, b)| stmts(b, found));
                }
                _ => {}
            }
        }
    }
    let mut found = Vec::new();
    for method in &class.methods {
        stmts(&method.body, &mut found);
    }
    let mut hints: BTreeMap<String, Option<Ty>> = BTreeMap::new();
    for (name, args) in found {
        for (i, arg) in args.iter().enumerate() {
            let Some(ty) = expr_ty(schema, info, &arg.value) else { continue };
            let key = format!("{name}:{i}");
            let merged = match hints.get(&key) {
                None => Some(ty),
                Some(None) => None,
                Some(Some(prev)) => unify(prev, &ty),
            };
            hints.insert(key, merged);
        }
    }
    hints.into_iter().filter_map(|(k, v)| v.map(|v| (k, v))).collect()
}
