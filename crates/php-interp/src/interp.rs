use std::sync::Arc;

use php_rt::builtins::Kind;
use php_rt::{BoxFuture, Ctx, Error, Location, ObjectRef, Result, Value, VarTable};

use crate::Unit;
use crate::ast::*;
use crate::host::{Host, host};

pub enum Flow {
    Normal,
    Break(usize),
    Continue(usize),
    Return(Value),
}

#[derive(Clone)]
pub struct Frame {
    ctx: Ctx,
    vars: VarTable,
    args: Arc<Vec<Value>>,
    host: Host,
}

enum WriteBack {
    Prop(Value, String, Location),
    Offset(ObjectRef, Value, Location),
}

enum Capture {
    Value(String, Value),
    Ref(String, Location),
}

pub async fn run(unit: &Unit, ctx: Ctx, vars: VarTable) -> Result<Option<Value>> {
    let frame = Frame { ctx, vars, args: Arc::new(Vec::new()), host: host() };
    match frame.block(&unit.body).await? {
        Flow::Return(value) => Ok(Some(value)),
        _ => Ok(None),
    }
}

fn unsupported(message: &str) -> Error {
    Error::of("LararustUnsupported", message)
}

fn is_place(expr: &Expr) -> bool {
    matches!(expr, Expr::Var(_) | Expr::VarVar(_) | Expr::Index(..) | Expr::Prop { .. } | Expr::StaticProp(..) | Expr::Superglobal(_))
}

fn binary(op: BinOp, l: &Value, r: &Value) -> Result<Value> {
    Ok(match op {
        BinOp::Add => l.add(r)?,
        BinOp::Sub => l.sub(r)?,
        BinOp::Mul => l.mul(r)?,
        BinOp::Div => l.div(r)?,
        BinOp::Rem => l.rem(r)?,
        BinOp::Pow => l.pow(r)?,
        BinOp::Concat => l.concat(r)?,
        BinOp::Eq => Value::Bool(l.loose_eq(r)),
        BinOp::NotEq => Value::Bool(!l.loose_eq(r)),
        BinOp::Identical => Value::Bool(l.strict_eq(r)),
        BinOp::NotIdentical => Value::Bool(!l.strict_eq(r)),
        BinOp::Lt => Value::Bool(l.lt(r)),
        BinOp::Le => Value::Bool(l.le(r)),
        BinOp::Gt => Value::Bool(l.gt(r)),
        BinOp::Ge => Value::Bool(l.ge(r)),
        BinOp::Spaceship => Value::Int(l.spaceship(r)),
        BinOp::And => Value::Bool(l.truthy() && r.truthy()),
        BinOp::Or => Value::Bool(l.truthy() || r.truthy()),
        BinOp::Xor => Value::Bool(l.truthy() ^ r.truthy()),
        BinOp::Coalesce => {
            if l.is_null() {
                r.clone()
            } else {
                l.clone()
            }
        }
        BinOp::BitAnd => Value::Int(l.to_int() & r.to_int()),
        BinOp::BitOr => Value::Int(l.to_int() | r.to_int()),
        BinOp::BitXor => Value::Int(l.to_int() ^ r.to_int()),
        BinOp::Shl => Value::Int(l.to_int().wrapping_shl(r.to_int() as u32)),
        BinOp::Shr => Value::Int(l.to_int().wrapping_shr(r.to_int() as u32)),
    })
}

fn class_of(value: &Value) -> String {
    php_rt::class::scope_name(value)
}

impl Frame {
    fn class_name<'a>(&'a self, class: &'a ClassRef) -> BoxFuture<'a, Result<String>> {
        Box::pin(async move {
            Ok(match class {
                ClassRef::Named(name) => name.clone(),
                ClassRef::SelfRef => self.ctx.class.to_owned(),
                ClassRef::Static => self.ctx.static_class.to_string(),
                ClassRef::Parent => self.parent(),
                ClassRef::Dynamic(expr) => class_of(&self.eval(expr, false).await?),
            })
        })
    }

    fn parent(&self) -> String {
        php_rt::class::class(self.ctx.class).and_then(|def| def.parent).unwrap_or_default().to_owned()
    }

    fn block<'a>(&'a self, block: &'a [Stmt]) -> BoxFuture<'a, Result<Flow>> {
        Box::pin(async move {
            for stmt in block {
                match self.exec(stmt).await? {
                    Flow::Normal => {}
                    other => return Ok(other),
                }
            }
            Ok(Flow::Normal)
        })
    }

    fn echo(&self, value: &Value) -> Result<()> {
        (self.host.echo)(&value.try_to_string()?);
        Ok(())
    }

    fn exec<'a>(&'a self, stmt: &'a Stmt) -> BoxFuture<'a, Result<Flow>> {
        Box::pin(async move {
            match stmt {
                Stmt::Expr(expr) => {
                    self.eval(expr, false).await?;
                }
                Stmt::Echo(exprs) => {
                    for expr in exprs {
                        let value = self.eval(expr, false).await?;
                        self.echo(&value)?;
                    }
                }
                Stmt::Text(text) => (self.host.echo)(text),
                Stmt::Block(block) => return self.block(block).await,
                Stmt::If(branches) => {
                    for (condition, body) in branches {
                        let taken = match condition {
                            Some(condition) => self.eval(condition, false).await?.truthy(),
                            None => true,
                        };
                        if taken {
                            return self.block(body).await;
                        }
                    }
                }
                Stmt::Foreach { subject, key, value, by_ref, body } => return self.foreach(subject, key.as_ref(), value, *by_ref, body).await,
                Stmt::While(condition, body) => {
                    while self.eval(condition, false).await?.truthy() {
                        match self.block(body).await? {
                            Flow::Normal | Flow::Continue(1) => {}
                            Flow::Break(1) => break,
                            Flow::Break(n) => return Ok(Flow::Break(n - 1)),
                            Flow::Continue(n) => return Ok(Flow::Continue(n - 1)),
                            ret @ Flow::Return(_) => return Ok(ret),
                        }
                    }
                }
                Stmt::DoWhile(body, condition) => loop {
                    match self.block(body).await? {
                        Flow::Normal | Flow::Continue(1) => {}
                        Flow::Break(1) => break,
                        Flow::Break(n) => return Ok(Flow::Break(n - 1)),
                        Flow::Continue(n) => return Ok(Flow::Continue(n - 1)),
                        ret @ Flow::Return(_) => return Ok(ret),
                    }
                    if !self.eval(condition, false).await?.truthy() {
                        break;
                    }
                },
                Stmt::For { init, cond, update, body } => {
                    for expr in init {
                        self.eval(expr, false).await?;
                    }
                    loop {
                        let mut go = true;
                        for expr in cond {
                            go = self.eval(expr, false).await?.truthy();
                        }
                        if !go {
                            break;
                        }
                        match self.block(body).await? {
                            Flow::Normal | Flow::Continue(1) => {}
                            Flow::Break(1) => break,
                            Flow::Break(n) => return Ok(Flow::Break(n - 1)),
                            Flow::Continue(n) => return Ok(Flow::Continue(n - 1)),
                            ret @ Flow::Return(_) => return Ok(ret),
                        }
                        for expr in update {
                            self.eval(expr, false).await?;
                        }
                    }
                }
                Stmt::Switch(subject, cases) => {
                    let subject = self.eval(subject, false).await?;
                    let mut start = None;
                    for (index, (value, _)) in cases.iter().enumerate() {
                        if let Some(value) = value
                            && subject.loose_eq(&self.eval(value, false).await?)
                        {
                            start = Some(index);
                            break;
                        }
                    }
                    let start = start.or_else(|| cases.iter().position(|(value, _)| value.is_none()));
                    if let Some(start) = start {
                        for (_, body) in &cases[start..] {
                            match self.block(body).await? {
                                Flow::Normal => {}
                                Flow::Break(1) | Flow::Continue(1) => break,
                                Flow::Break(n) => return Ok(Flow::Break(n - 1)),
                                Flow::Continue(n) => return Ok(Flow::Continue(n - 1)),
                                ret @ Flow::Return(_) => return Ok(ret),
                            }
                        }
                    }
                }
                Stmt::Try { body, catches, finally } => return self.try_statement(body, catches, finally.as_deref()).await,
                Stmt::Break(levels) => return Ok(Flow::Break(*levels)),
                Stmt::Continue(levels) => return Ok(Flow::Continue(*levels)),
                Stmt::Return(value) => {
                    let value = match value {
                        Some(value) => self.eval(value, false).await?,
                        None => Value::Null,
                    };
                    return Ok(Flow::Return(value));
                }
                Stmt::Unset(targets) => {
                    for target in targets {
                        self.unset(target).await?;
                    }
                }
                Stmt::Global(names) => {
                    for name in names {
                        if php_rt::sapi::SUPERGLOBALS.contains(&name.as_str()) {
                            continue;
                        }
                        self.vars.link(name, php_rt::sapi::global("GLOBALS").child(Value::from(name.as_str())));
                    }
                }
                Stmt::Static(items) => {
                    for (name, init, site) in items {
                        let site = format!("{}:{site}", self.ctx.class);
                        let cell = php_rt::class::static_var(&site, || async {
                            match init {
                                Some(init) => self.eval(init, false).await,
                                None => Ok(Value::Null),
                            }
                        })
                        .await?;
                        self.vars.link(name, Location::cell(cell));
                    }
                }
                Stmt::Const(items) => {
                    for (name, value) in items {
                        let value = self.eval(value, false).await?;
                        php_rt::builtins::runtime::define(&[Value::from(name.as_str()), value])?;
                    }
                }
                Stmt::Unsupported(message) => return Err(unsupported(message)),
            }
            Ok(Flow::Normal)
        })
    }

    async fn try_statement(&self, body: &[Stmt], catches: &[Catch], finally: Option<&[Stmt]>) -> Result<Flow> {
        let mut outcome = self.block(body).await;
        if let Err(error) = &outcome
            && let Some(catch) = catches.iter().find(|c| c.classes.is_empty() || c.classes.iter().any(|class| error.is(class)))
        {
            let error = error.clone();
            if let Some(var) = &catch.var {
                self.vars.cell(var).set(Value::from_error(&error))?;
            }
            outcome = self.block(&catch.body).await;
        }
        if let Some(finally) = finally {
            match self.block(finally).await? {
                Flow::Normal => {}
                other => return Ok(other),
            }
        }
        outcome
    }

    async fn foreach(&self, subject: &Expr, key: Option<&Expr>, value: &Expr, by_ref: bool, body: &[Stmt]) -> Result<Flow> {
        if by_ref {
            let (location, writebacks) = self.container(subject).await?;
            let keys: Vec<Value> = location.get().iter().into_iter().map(|(k, _)| k).collect();
            let mut flow = Flow::Normal;
            for k in keys {
                let element = location.child(k.clone());
                match value {
                    Expr::Var(name) => self.vars.link(name, element),
                    Expr::VarVar(name) => {
                        let name = self.eval(name, false).await?.to_php_string();
                        self.vars.link(&name, element);
                    }
                    other => self.assign(other, element.get()).await?,
                }
                if let Some(key) = key {
                    self.assign(key, k).await?;
                }
                match self.block(body).await? {
                    Flow::Normal | Flow::Continue(1) => {}
                    Flow::Break(1) => break,
                    Flow::Break(n) => {
                        flow = Flow::Break(n - 1);
                        break;
                    }
                    Flow::Continue(n) => {
                        flow = Flow::Continue(n - 1);
                        break;
                    }
                    ret @ Flow::Return(_) => {
                        flow = ret;
                        break;
                    }
                }
            }
            self.write_back(writebacks).await?;
            return Ok(flow);
        }
        let subject = self.eval(subject, false).await?;
        let mut iter = php_rt::Iter::new(subject);
        while let Some((k, v)) = iter.next().await? {
            self.assign(value, v).await?;
            if let Some(key) = key {
                self.assign(key, k).await?;
            }
            match self.block(body).await? {
                Flow::Normal | Flow::Continue(1) => {}
                Flow::Break(1) => break,
                Flow::Break(n) => return Ok(Flow::Break(n - 1)),
                Flow::Continue(n) => return Ok(Flow::Continue(n - 1)),
                ret @ Flow::Return(_) => return Ok(ret),
            }
        }
        Ok(Flow::Normal)
    }

    fn member_name<'a>(&'a self, member: &'a Member) -> BoxFuture<'a, Result<String>> {
        Box::pin(async move {
            match member {
                Member::Static(name) => Ok(name.clone()),
                Member::Dynamic(expr) => Ok(self.eval(expr, false).await?.to_php_string()),
            }
        })
    }

    fn unset<'a>(&'a self, target: &'a Expr) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            match target {
                Expr::Var(name) => self.vars.unset(name),
                Expr::VarVar(name) => {
                    let name = self.eval(name, false).await?.to_php_string();
                    self.vars.unset(&name);
                }
                Expr::Index(base, Some(key)) => {
                    let key = self.eval(key, false).await?;
                    let (location, writebacks) = self.container(base).await?;
                    let object = match location.get() {
                        Value::Object(o) => Some(o),
                        Value::Array(_) => None,
                        _ => return Ok(()),
                    };
                    match object {
                        Some(o) => {
                            o.call("offsetUnset", vec![key]).await?;
                        }
                        None => {
                            let mut guard = location.lock()?;
                            php_rt::unset_index(&mut guard, key)?;
                        }
                    }
                    self.write_back(writebacks).await?;
                }
                Expr::Prop { object, name, .. } => {
                    let object = self.eval(object, false).await?;
                    let name = self.member_name(name).await?;
                    object.unset_prop_in(&name, self.ctx.class).await?;
                }
                Expr::StaticProp(..) => return Err(Error::of("Error", "Attempt to unset static property")),
                _ => {}
            }
            Ok(())
        })
    }

    fn container<'a>(&'a self, expr: &'a Expr) -> BoxFuture<'a, Result<(Location, Vec<WriteBack>)>> {
        Box::pin(async move {
            Ok(match expr {
                Expr::Var(name) => (self.vars.cell(name), Vec::new()),
                Expr::VarVar(name) => {
                    let name = self.eval(name, false).await?.to_php_string();
                    (self.vars.cell(&name), Vec::new())
                }
                Expr::Superglobal(name) => (php_rt::sapi::global(name), Vec::new()),
                Expr::StaticProp(class, name) => {
                    let class = self.class_name(class).await?;
                    (Location::cell(php_rt::class::static_prop_cell(&class, name).await?), Vec::new())
                }
                Expr::Prop { object, name, .. } => {
                    let object = self.eval(object, false).await?;
                    let name = self.member_name(name).await?;
                    let current = object.fetch_in(&name, self.ctx.class).await?;
                    if matches!(current, Value::Object(_)) {
                        (Location::new(current), Vec::new())
                    } else {
                        let temp = Location::new(current);
                        (temp.clone(), vec![WriteBack::Prop(object, name, temp)])
                    }
                }
                Expr::Index(base, key) => {
                    let key = match key {
                        Some(key) => Some(self.eval(key, false).await?),
                        None => None,
                    };
                    let (location, mut writebacks) = self.container(base).await?;
                    let object = match location.get() {
                        Value::Object(o) => Some(o),
                        _ => None,
                    };
                    match (object, key) {
                        (Some(o), key) => {
                            let key = key.unwrap_or_default();
                            let current = o.call("offsetGet", vec![key.clone()]).await?;
                            if matches!(current, Value::Object(_)) {
                                (Location::new(current), writebacks)
                            } else {
                                let temp = Location::new(current);
                                writebacks.push(WriteBack::Offset(o, key, temp.clone()));
                                (temp, writebacks)
                            }
                        }
                        (None, Some(key)) => (location.child(key), writebacks),
                        (None, None) => (location.append()?, writebacks),
                    }
                }
                Expr::This => return Err(Error::of("Error", "Cannot re-assign $this")),
                other => (Location::new(self.eval(other, false).await?), Vec::new()),
            })
        })
    }

    async fn write_back(&self, writebacks: Vec<WriteBack>) -> Result<()> {
        for writeback in writebacks.into_iter().rev() {
            match writeback {
                WriteBack::Prop(object, name, temp) => object.set_prop_in(&name, temp.get(), self.ctx.class).await?,
                WriteBack::Offset(object, key, temp) => {
                    object.call("offsetSet", vec![key, temp.get()]).await?;
                }
            }
        }
        Ok(())
    }

    async fn write_index(&self, location: &Location, key: Option<Value>, value: Value) -> Result<()> {
        let object = match location.get() {
            Value::Object(o) => Some(o),
            _ => None,
        };
        match object {
            Some(o) => {
                o.call("offsetSet", vec![key.unwrap_or_default(), value]).await?;
            }
            None => {
                let mut guard = location.lock()?;
                php_rt::set_index(&mut guard, key, value)?;
            }
        }
        Ok(())
    }

    fn assign<'a>(&'a self, target: &'a Expr, value: Value) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            match target {
                Expr::Var(name) => self.vars.cell(name).set(value)?,
                Expr::VarVar(name) => {
                    let name = self.eval(name, false).await?.to_php_string();
                    self.vars.cell(&name).set(value)?;
                }
                Expr::Superglobal(name) => php_rt::sapi::global(name).set(value)?,
                Expr::This => return Err(Error::of("Error", "Cannot re-assign $this")),
                Expr::Prop { object, name, .. } => {
                    let object = self.eval(object, false).await?;
                    let name = self.member_name(name).await?;
                    object.set_prop_in(&name, value, self.ctx.class).await?;
                }
                Expr::StaticProp(class, name) => {
                    let class = self.class_name(class).await?;
                    php_rt::class::set_static_prop(&class, name, value).await?;
                }
                Expr::Index(base, key) => {
                    let key = match key {
                        Some(key) => Some(self.eval(key, false).await?),
                        None => None,
                    };
                    let (location, writebacks) = self.container(base).await?;
                    self.write_index(&location, key, value).await?;
                    self.write_back(writebacks).await?;
                }
                Expr::List(targets) => {
                    let mut position = 0i64;
                    for target in targets {
                        if let ListTarget::Item(key, target) = target {
                            let key = match key {
                                Some(key) => self.eval(key, false).await?,
                                None => Value::Int(position),
                            };
                            let item = value.fetch_index(key).await?;
                            self.assign(target, item).await?;
                        }
                        position += 1;
                    }
                }
                Expr::Lit(Value::Null) => {}
                _ => return Err(Error::of("Error", "Cannot assign to this expression")),
            }
            Ok(())
        })
    }

    fn location<'a>(&'a self, expr: &'a Expr) -> BoxFuture<'a, Result<Location>> {
        Box::pin(async move {
            Ok(match expr {
                Expr::Var(name) => self.vars.cell(name),
                Expr::VarVar(name) => {
                    let name = self.eval(name, false).await?.to_php_string();
                    self.vars.cell(&name)
                }
                Expr::Superglobal(name) => php_rt::sapi::global(name),
                Expr::Index(base, key) => {
                    let base = self.location(base).await?;
                    match key {
                        Some(key) => base.child(self.eval(key, false).await?),
                        None => base.append()?,
                    }
                }
                Expr::Prop { object, name, .. } => {
                    let object = self.eval(object, false).await?;
                    let name = self.member_name(name).await?;
                    Location::prop(&object, &name)?
                }
                Expr::StaticProp(class, name) => {
                    let class = self.class_name(class).await?;
                    Location::cell(php_rt::class::static_prop_cell(&class, name).await?)
                }
                other => Location::new(self.eval(other, false).await?),
            })
        })
    }

    async fn args(&self, args: &[Arg], quiet: bool) -> Result<Vec<Value>> {
        let mut out = Vec::with_capacity(args.len());
        for arg in args {
            let value = self.eval(&arg.value, quiet).await?;
            if arg.spread {
                out.extend(php_rt::spread_args(&value).await?);
            } else {
                out.push(value);
            }
        }
        Ok(out)
    }

    async fn named_args(&self, args: &[Arg], quiet: bool) -> Result<Option<Value>> {
        if !args.iter().any(|a| a.name.is_some()) {
            return Ok(None);
        }
        let mut builder = php_rt::ArrayBuilder::default();
        for arg in args {
            let value = self.eval(&arg.value, quiet).await?;
            match &arg.name {
                Some(name) => builder.entry(Some(Value::from(name.as_str())), value),
                None if arg.spread => builder.spread(value).await?,
                None => builder.entry(None, value),
            }
        }
        Ok(Some(builder.build()))
    }

    fn has_places(args: &[Arg]) -> bool {
        args.iter().any(|a| !a.spread && is_place(&a.value))
    }

    async fn write_refs(&self, args: &[Arg], updated: &[Value], mask: &[bool]) -> Result<()> {
        for (index, arg) in args.iter().enumerate() {
            if mask.get(index).copied().unwrap_or(false) && is_place(&arg.value) {
                self.assign(&arg.value, updated.get(index).cloned().unwrap_or_default()).await?;
            }
        }
        Ok(())
    }

    async fn call(&self, function: &FunctionName, args: &[Arg], quiet: bool) -> Result<Value> {
        if let Some(bare) = function.builtin.as_deref() {
            match bare {
                "func_get_args" => return Ok(Value::from(self.args.to_vec())),
                "func_num_args" => return Ok(Value::Int(self.args.len() as i64)),
                "func_get_arg" if args.len() == 1 => {
                    let index = self.eval(&args[0].value, quiet).await?.to_int();
                    return Ok(self.args.get(index as usize).cloned().unwrap_or_default());
                }
                "assert" => return Ok(Value::Bool(true)),
                "get_called_class" if args.is_empty() => return Ok(Value::from(&*self.ctx.static_class)),
                "get_object_vars" if args.len() == 1 => {
                    let target = self.eval(&args[0].value, quiet).await?;
                    return match php_rt::class::visible_props(&target, self.ctx.class) {
                        Some(v) => Ok(v),
                        None => php_rt::builtins::get_object_vars(&[target]),
                    };
                }
                "extract" => {
                    let values = self.args(args, quiet).await?;
                    let flags = values.get(1).map(Value::to_int).unwrap_or(0);
                    return self.vars.extract(&values.first().cloned().unwrap_or_default(), flags == 1);
                }
                "compact" => {
                    let values = self.args(args, quiet).await?;
                    return Ok(self.vars.compact(&values));
                }
                "get_defined_vars" => return Ok(self.vars.defined()),
                _ => {}
            }
        }
        let kind = function.builtin.as_deref().and_then(php_rt::builtins::kind_of);
        if let Some(named) = self.named_args(args, quiet).await? {
            let target = match (&function.builtin, kind) {
                (Some(bare), Some(_)) => bare.clone(),
                _ => function.qualified.clone(),
            };
            return (self.host.function_named)(target, named).await;
        }
        let (Some(bare), Some(kind)) = (function.builtin.as_deref(), kind) else {
            if Self::has_places(args) && !args.iter().any(|a| a.spread) {
                let values = self.args(args, true).await?;
                let (result, updated, mask) = (self.host.function_refs)(function.qualified.clone(), values).await?;
                self.write_refs(args, &updated, &mask).await?;
                return Ok(result);
            }
            let values = self.args(args, quiet).await?;
            return (self.host.function)(function.qualified.clone(), values).await;
        };
        match kind {
            Kind::Plain | Kind::Async => {
                let values = self.args(args, quiet).await?;
                php_rt::builtins::dispatch(bare, values).await
            }
            Kind::RefFirst | Kind::AsyncRefFirst => {
                let Some(first) = args.first() else {
                    return Err(Error::type_error(format!("{bare}() expects at least 1 argument, 0 given")));
                };
                let (location, writebacks) = self.container(&first.value).await?;
                let rest = self.args(&args[1..], quiet).await?;
                let mut held = {
                    let mut guard = location.lock()?;
                    std::mem::take(&mut *guard)
                };
                let result = php_rt::builtins::dispatch_ref(bare, &mut held, &rest).await;
                location.set(held)?;
                self.write_back(writebacks).await?;
                result
            }
            Kind::OutSecond => {
                let values = self.args(&args[..args.len().min(1)], quiet).await?;
                let Some(target) = args.get(1) else {
                    let mut out = Value::Null;
                    return php_rt::builtins::dispatch_out_second(bare, &values, &mut out);
                };
                let mut out = self.eval(&target.value, true).await?;
                let result = php_rt::builtins::dispatch_out_second(bare, &values, &mut out)?;
                self.assign(&target.value, out).await?;
                Ok(result)
            }
            Kind::Matches => {
                let mut values = Vec::new();
                for (index, arg) in args.iter().enumerate() {
                    if index != 2 {
                        values.push(self.eval(&arg.value, quiet).await?);
                    }
                }
                match args.get(2) {
                    Some(target) => {
                        let mut matches = self.eval(&target.value, true).await?;
                        let result = php_rt::builtins::dispatch_matches(bare, &values, Some(&mut matches))?;
                        self.assign(&target.value, matches).await?;
                        Ok(result)
                    }
                    None => php_rt::builtins::dispatch_matches(bare, &values, None),
                }
            }
            Kind::Outs(positions) => {
                let mut values = self.args(args, quiet).await?;
                let mut outs = Vec::with_capacity(positions.len());
                for position in positions {
                    outs.push(values.get(*position).cloned().unwrap_or_default());
                    if let Some(slot) = values.get_mut(*position) {
                        *slot = Value::Null;
                    }
                }
                let result = php_rt::builtins::dispatch_outs(bare, &values, &mut outs)?;
                for (slot, position) in positions.iter().enumerate() {
                    if let Some(target) = args.get(*position) {
                        self.assign(&target.value, std::mem::take(&mut outs[slot])).await?;
                    }
                }
                Ok(result)
            }
        }
    }

    async fn method_call(&self, object: &Expr, method: &Member, args: &[Arg], nullsafe: bool, quiet: bool) -> Result<Value> {
        let target = self.eval(object, quiet).await?;
        if nullsafe && target.is_null() {
            return Ok(Value::Null);
        }
        let method = self.member_name(method).await?;
        if let Some(named) = self.named_args(args, quiet).await? {
            let class = target.object().map(|o| o.class().to_owned()).unwrap_or_default();
            let ordered = php_rt::reflection::order_named(&class, &method, named).await?;
            return target.call_in(&method, ordered, self.ctx.class).await;
        }
        if Self::has_places(args) && !args.iter().any(|a| a.spread) && matches!(target, Value::Object(_)) {
            let values = self.args(args, true).await?;
            let (result, updated, mask) = php_rt::class::call_method_refs(&target, &method, values, self.ctx.class).await?;
            self.write_refs(args, &updated, &mask).await?;
            return Ok(result);
        }
        let values = self.args(args, quiet).await?;
        target.call_in(&method, values, self.ctx.class).await
    }

    async fn static_call(&self, class: &ClassRef, method: &Member, args: &[Arg], quiet: bool) -> Result<Value> {
        let method = self.member_name(method).await?;
        let class_name = self.class_name(class).await?;
        if let ClassRef::Parent = class {
            let values = self.args(args, quiet).await?;
            return (self.host.call_parent)(self.ctx.clone(), class_name, method, values).await;
        }
        if let Some(named) = self.named_args(args, quiet).await? {
            let ordered = php_rt::reflection::order_named(&class_name, &method, named).await?;
            return (self.host.scoped_call)(self.ctx.clone(), class_name, method, ordered).await;
        }
        if matches!(class, ClassRef::SelfRef | ClassRef::Static) && php_rt::class::find_method(&class_name, &method).is_some() {
            let values = self.args(args, quiet).await?;
            return php_rt::class::call_in(&self.ctx, &class_name, &method, values).await;
        }
        if Self::has_places(args) && !args.iter().any(|a| a.spread) {
            let values = self.args(args, true).await?;
            let (result, updated, mask) = (self.host.scoped_call_refs)(self.ctx.clone(), class_name, method, values).await?;
            self.write_refs(args, &updated, &mask).await?;
            return Ok(result);
        }
        let values = self.args(args, quiet).await?;
        (self.host.scoped_call)(self.ctx.clone(), class_name, method, values).await
    }

    async fn class_constant(&self, class: &ClassRef, name: &str) -> Result<Value> {
        let class_name = self.class_name(class).await?;
        if name.eq_ignore_ascii_case("class") {
            return Ok(Value::from(class_name));
        }
        match class {
            ClassRef::SelfRef | ClassRef::Static if php_rt::class::class(&class_name).is_some() => {
                Ok(php_rt::class::class_constant(&class_name, name).await?.unwrap_or_default())
            }
            _ => (self.host.class_const)(class_name, name.to_owned()).await,
        }
    }

    async fn new_object(&self, class: &ClassRef, args: &[Arg], quiet: bool) -> Result<Value> {
        let class_name = self.class_name(class).await?;
        if let Some(named) = self.named_args(args, quiet).await? {
            return php_rt::reflection::instantiate_named(&class_name, named).await;
        }
        let values = self.args(args, quiet).await?;
        match class {
            ClassRef::SelfRef | ClassRef::Static => php_rt::class::instantiate(&class_name, values).await,
            _ => (self.host.new_object)(class_name, values).await,
        }
    }

    fn closure(&self, function: &Arc<Function>) -> Result<Value> {
        let mut captures = Vec::new();
        if function.arrow {
            for name in &function.free {
                if self.vars.has(name) {
                    captures.push(Capture::Value(name.clone(), self.vars.get(name)));
                }
            }
        } else {
            for (name, by_ref) in &function.uses {
                if *by_ref {
                    captures.push(Capture::Ref(name.clone(), self.vars.cell(name)));
                } else {
                    captures.push(Capture::Value(name.clone(), self.vars.get(name)));
                }
            }
        }
        let captures = Arc::new(captures);
        let bound = if function.is_static {
            Ctx { this: Value::Null, class: self.ctx.class, static_class: self.ctx.static_class.clone() }
        } else {
            self.ctx.clone()
        };
        let host = self.host;
        let has_refs = !function.arrow && function.params.iter().any(|p| p.by_ref);
        let closure = if has_refs {
            let function = function.clone();
            Value::closure_ref_ctx(bound, function.is_static, move |ctx, args| {
                let function = function.clone();
                let captures = captures.clone();
                async move { invoke(&function, &captures, ctx, args, host).await }
            })
        } else {
            let function = function.clone();
            Value::closure_ctx(bound, function.is_static, move |ctx, args| {
                let function = function.clone();
                let captures = captures.clone();
                async move { Ok(invoke(&function, &captures, ctx, args, host).await?.0) }
            })
        };
        let (params, return_type) = *function.meta.get_or_init(|| signature(function));
        if params.is_empty() && return_type.is_none() {
            return Ok(closure);
        }
        let closure = closure.with_signature(params, return_type);
        if !function.params.iter().any(|p| p.default.is_some()) {
            return Ok(closure);
        }
        let defaults = function.clone();
        Ok(closure.with_defaults(move |ctx, index| {
            let function = defaults.clone();
            async move {
                let frame = Frame { ctx, vars: VarTable::new(), args: Arc::new(Vec::new()), host };
                match function.params.get(index).and_then(|p| p.default.as_ref()) {
                    Some(default) => frame.eval(default, false).await,
                    None => Ok(Value::Null),
                }
            }
        }))
    }

    fn first_class<'a>(&'a self, callable: &'a Callable) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            let host = self.host;
            Ok(match callable {
                Callable::Function(name) => {
                    let name = name.clone();
                    let origin = Value::from(name.as_str());
                    Value::closure_ctx(self.ctx.clone(), false, move |_, args| {
                        let name = name.clone();
                        async move { (host.function)(name, args).await }
                    })
                    .with_origin(origin)
                }
                Callable::Value(expr) => {
                    let target = self.eval(expr, false).await?;
                    let origin = target.clone();
                    Value::closure_ctx(self.ctx.clone(), false, move |_, args| {
                        let target = target.clone();
                        async move { php_rt::invoke(&target, args).await }
                    })
                    .with_origin(origin)
                }
                Callable::Method(object, method) => {
                    let target = self.eval(object, false).await?;
                    let origin = Value::from(vec![target.clone(), Value::from(method.as_str())]);
                    let method = method.clone();
                    Value::closure_ctx(self.ctx.clone(), false, move |_, args| {
                        let target = target.clone();
                        let method = method.clone();
                        async move { target.call(&method, args).await }
                    })
                    .with_origin(origin)
                }
                Callable::Static(class, method) => {
                    let class = self.class_name(class).await?;
                    let origin = Value::from(format!("{class}::{method}"));
                    let method = method.clone();
                    Value::closure_ctx(self.ctx.clone(), false, move |ctx, args| {
                        let class = class.clone();
                        let method = method.clone();
                        async move { (host.scoped_call)(ctx, class, method, args).await }
                    })
                    .with_origin(origin)
                }
            })
        })
    }

    pub fn eval<'a>(&'a self, expr: &'a Expr, quiet: bool) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            Ok(match expr {
                Expr::Lit(value) => value.clone(),
                Expr::Var(name) => self.vars.get(name),
                Expr::VarVar(name) => {
                    let name = self.eval(name, false).await?.to_php_string();
                    self.vars.get(&name)
                }
                Expr::This => self.ctx.this.clone(),
                Expr::Superglobal(name) => php_rt::sapi::global(name).get(),
                Expr::Interp(parts) => {
                    let mut out = String::new();
                    for part in parts {
                        match part {
                            Part::Text(text) => php_rt::bytes::push(&mut out, text),
                            Part::Expr(expr) => php_rt::bytes::push(&mut out, &self.eval(expr, quiet).await?.try_to_string()?),
                        }
                    }
                    Value::Str(out)
                }
                Expr::Array(items) => {
                    if items.iter().any(|i| i.spread) {
                        let mut builder = php_rt::ArrayBuilder::default();
                        for item in items {
                            let value = self.eval(&item.value, quiet).await?;
                            if item.spread {
                                builder.spread(value).await?;
                            } else {
                                let key = match &item.key {
                                    Some(key) => Some(self.eval(key, quiet).await?),
                                    None => None,
                                };
                                builder.entry(key, value);
                            }
                        }
                        builder.build()
                    } else {
                        let mut pairs = Vec::with_capacity(items.len());
                        for item in items {
                            let key = match &item.key {
                                Some(key) => Some(self.eval(key, quiet).await?),
                                None => None,
                            };
                            pairs.push((key, self.eval(&item.value, quiet).await?));
                        }
                        Value::array(pairs)
                    }
                }
                Expr::Binary(op, left, right) => match op {
                    BinOp::And => Value::Bool(self.eval(left, quiet).await?.truthy() && self.eval(right, quiet).await?.truthy()),
                    BinOp::Or => Value::Bool(self.eval(left, quiet).await?.truthy() || self.eval(right, quiet).await?.truthy()),
                    BinOp::Coalesce => {
                        let left = self.eval(left, true).await?;
                        if left.is_null() { self.eval(right, quiet).await? } else { left }
                    }
                    op => {
                        let l = self.eval(left, quiet).await?;
                        let r = self.eval(right, quiet).await?;
                        binary(*op, &l, &r)?
                    }
                },
                Expr::InstanceOf(value, class) => {
                    let value = self.eval(value, quiet).await?;
                    let class = self.class_name(class).await?;
                    Value::Bool((self.host.instance_of)(&value, &class))
                }
                Expr::Unary(op, value) => {
                    let value = self.eval(value, quiet).await?;
                    match op {
                        UnOp::Not => Value::Bool(!value.truthy()),
                        UnOp::Neg => value.neg()?,
                        UnOp::Plus => value.add(&Value::Int(0))?,
                        UnOp::BitNot => Value::Int(!value.to_int()),
                    }
                }
                Expr::Cast(cast, value) => {
                    let value = self.eval(value, quiet).await?;
                    match cast {
                        Cast::Int => Value::Int(value.to_int()),
                        Cast::Float => Value::Float(value.to_float()),
                        Cast::Bool => Value::Bool(value.truthy()),
                        Cast::String => Value::Str(value.try_to_string()?),
                        Cast::Array => Value::Array(value.to_array()),
                        Cast::Object => (self.host.to_object)(value),
                        Cast::Unset => Value::Null,
                    }
                }
                Expr::Ternary(condition, body, alternative) => {
                    let condition = self.eval(condition, quiet).await?;
                    match body {
                        Some(body) if condition.truthy() => self.eval(body, quiet).await?,
                        None if condition.truthy() => condition,
                        _ => self.eval(alternative, quiet).await?,
                    }
                }
                Expr::Assign(target, value) => {
                    let value = self.eval(value, false).await?;
                    self.assign(target, value.clone()).await?;
                    value
                }
                Expr::AssignRef(target, source) => match target.as_ref() {
                    Expr::Var(name) => {
                        let location = self.location(source).await?;
                        self.vars.link(name, location);
                        self.vars.get(name)
                    }
                    Expr::VarVar(name) => {
                        let name = self.eval(name, false).await?.to_php_string();
                        let location = self.location(source).await?;
                        self.vars.link(&name, location);
                        self.vars.get(&name)
                    }
                    other => {
                        let value = self.eval(source, false).await?;
                        self.assign(other, value.clone()).await?;
                        value
                    }
                },
                Expr::AssignOp(op, target, value) => {
                    if *op == BinOp::Coalesce {
                        let current = self.eval(target, true).await?;
                        if !current.is_null() {
                            return Ok(current);
                        }
                        let value = self.eval(value, false).await?;
                        self.assign(target, value.clone()).await?;
                        return Ok(value);
                    }
                    let current = self.eval(target, false).await?;
                    let rhs = self.eval(value, false).await?;
                    let computed = binary(*op, &current, &rhs)?;
                    self.assign(target, computed.clone()).await?;
                    computed
                }
                Expr::IncDec { prefix, increment, target } => {
                    let old = self.eval(target, false).await?;
                    let new = if old.is_null() && *increment {
                        Value::Int(1)
                    } else if *increment {
                        old.add(&Value::Int(1))?
                    } else {
                        old.sub(&Value::Int(1))?
                    };
                    self.assign(target, new.clone()).await?;
                    if *prefix { new } else { old }
                }
                Expr::Call(function, args) => self.call(function, args, quiet).await?,
                Expr::CallValue(callee, args) => {
                    let callee = self.eval(callee, quiet).await?;
                    let values = self.args(args, quiet).await?;
                    php_rt::invoke(&callee, values).await?
                }
                Expr::MethodCall { object, method, args, nullsafe } => self.method_call(object, method, args, *nullsafe, quiet).await?,
                Expr::StaticCall { class, method, args } => self.static_call(class, method, args, quiet).await?,
                Expr::Prop { object, name, nullsafe } => {
                    let object = self.eval(object, quiet).await?;
                    if *nullsafe && object.is_null() {
                        return Ok(Value::Null);
                    }
                    let name = self.member_name(name).await?;
                    if quiet || *nullsafe {
                        object.fetch_in(&name, self.ctx.class).await?
                    } else {
                        object.fetch_strict_in(&name, self.ctx.class).await?
                    }
                }
                Expr::StaticProp(class, name) => {
                    let class = self.class_name(class).await?;
                    php_rt::class::static_prop(&class, name).await?
                }
                Expr::ClassConst(class, name) => self.class_constant(class, name).await?,
                Expr::Const(name) => (self.host.constant)(name),
                Expr::New(class, args) => self.new_object(class, args, quiet).await?,
                Expr::Closure(function) => self.closure(function)?,
                Expr::FirstClass(callable) => self.first_class(callable).await?,
                Expr::Match(subject, arms) => {
                    let subject = self.eval(subject, quiet).await?;
                    let mut default = None;
                    for (conditions, result) in arms {
                        match conditions {
                            Some(conditions) => {
                                for condition in conditions {
                                    if subject.strict_eq(&self.eval(condition, quiet).await?) {
                                        return self.eval(result, quiet).await;
                                    }
                                }
                            }
                            None => default = Some(result),
                        }
                    }
                    match default {
                        Some(result) => self.eval(result, quiet).await?,
                        None => return Err(Error::of("UnhandledMatchError", format!("Unhandled match case {}", subject.to_json()))),
                    }
                }
                Expr::Throw(value) => {
                    let value = self.eval(value, false).await?;
                    return php_rt::throw_value(&value);
                }
                Expr::Print(value) => {
                    let value = self.eval(value, quiet).await?;
                    self.echo(&value)?;
                    Value::Int(1)
                }
                Expr::Seq(exprs) => {
                    let mut last = Value::Null;
                    for expr in exprs {
                        last = self.eval(expr, quiet).await?;
                    }
                    last
                }
                Expr::Clone(value) => self.eval(value, quiet).await?.clone_value().await?,
                Expr::Silence(inner, call) => match self.eval(inner, true).await {
                    Ok(value) => value,
                    Err(error) if error.class() == "ErrorException" => {
                        if *call {
                            Value::Bool(false)
                        } else {
                            Value::Null
                        }
                    }
                    Err(error) => return Err(error),
                },
                Expr::Index(base, Some(key)) => {
                    let base = self.eval(base, quiet).await?;
                    let key = self.eval(key, false).await?;
                    if quiet { base.fetch_index(key).await? } else { base.fetch_index_strict(key).await? }
                }
                Expr::Index(_, None) => return Err(Error::of("Error", "Cannot use [] for reading")),
                Expr::List(_) => return Err(Error::of("Error", "Cannot use list() outside an assignment")),
                Expr::Include(kind, path) => {
                    let path = self.eval(path, false).await?.to_php_string();
                    let once = matches!(kind, Include::IncludeOnce | Include::RequireOnce);
                    (self.host.require)(self.ctx.clone(), self.vars.clone(), path, once).await?
                }
                Expr::Isset(exprs) => {
                    let mut set = !exprs.is_empty();
                    for expr in exprs {
                        if self.eval(expr, true).await?.is_null() {
                            set = false;
                            break;
                        }
                    }
                    Value::Bool(set)
                }
                Expr::Empty(value) => Value::Bool(!self.eval(value, true).await?.truthy()),
                Expr::Exit(code) => {
                    let code = match code {
                        Some(code) => self.eval(code, false).await?,
                        None => Value::Int(0),
                    };
                    if let Value::Str(text) = &code {
                        (self.host.echo)(text);
                    }
                    let status = if matches!(code, Value::Str(_)) { "0".to_owned() } else { code.to_php_string() };
                    return Err(Error::of("LararustExit", status));
                }
                Expr::MagicClass => Value::from(self.ctx.class),
                Expr::Unsupported(message) => return Err(unsupported(message)),
            })
        })
    }
}

fn signature(function: &Function) -> (&'static [php_rt::class::ParamMeta], Option<&'static str>) {
    let params: Vec<php_rt::class::ParamMeta> = function
        .params
        .iter()
        .map(|p| php_rt::class::ParamMeta {
            name: Box::leak(p.name.clone().into_boxed_str()),
            type_name: p.type_name.as_ref().map(|t| &*Box::leak(t.clone().into_boxed_str())),
            by_ref: p.by_ref,
            variadic: p.variadic,
            has_default: p.default.is_some(),
            promoted: false,
        })
        .collect();
    let return_type = function.return_type.as_ref().map(|t| &*Box::leak(t.clone().into_boxed_str()));
    (Box::leak(params.into_boxed_slice()), return_type)
}

async fn invoke(function: &Function, captures: &[Capture], ctx: Ctx, args: Vec<Value>, host: Host) -> Result<(Value, Vec<Value>)> {
    if function.generator {
        return Err(unsupported("generators are not supported in interpreted PHP"));
    }
    let vars = VarTable::new();
    for capture in captures {
        match capture {
            Capture::Value(name, value) => {
                vars.bind(name, value.clone());
            }
            Capture::Ref(name, location) => vars.link(name, location.clone()),
        }
    }
    let frame = Frame { ctx, vars, args: Arc::new(args.clone()), host };
    for (index, param) in function.params.iter().enumerate() {
        let value = if param.variadic {
            php_rt::named::variadic_args(&args, index)
        } else {
            match args.get(index) {
                Some(value) => value.clone(),
                None => match &param.default {
                    Some(default) => frame.eval(default, false).await?,
                    None => Value::Null,
                },
            }
        };
        frame.vars.bind(&param.name, value);
    }
    let result = match &function.body {
        Body::Expr(expr) => frame.eval(expr, false).await?,
        Body::Block(block) => match frame.block(block).await? {
            Flow::Return(value) => value,
            _ => Value::Null,
        },
    };
    let params = function.params.iter().map(|p| frame.vars.get(&p.name)).collect();
    Ok((result, params))
}
