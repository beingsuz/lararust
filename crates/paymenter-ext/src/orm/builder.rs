use std::sync::{Arc, Mutex, Weak};

use php_rt::{Array, BoxFuture, Error, Key, Object, ObjectRef, Result, Value, arg};

use super::meta::ModelMeta;
use super::model::ModelObject;
use crate::runtime::runtime;

#[derive(Debug, Clone)]
enum Clause {
    Compare { column: String, op: String, value: Value },
    In { column: String, values: Vec<Value>, negate: bool },
    Null { column: String, negate: bool },
}

#[derive(Debug, Clone)]
pub struct Query {
    pub meta: Arc<ModelMeta>,
    clauses: Vec<(bool, Clause)>,
    orders: Vec<(String, String)>,
    limit: Option<i64>,
    offset: Option<i64>,
    pub defaults: Vec<(String, Value)>,
}

fn quote(column: &str) -> String {
    column
        .split('.')
        .map(|part| format!("`{}`", part.replace('`', "")))
        .collect::<Vec<_>>()
        .join(".")
}

fn operator(op: &str) -> Result<&'static str> {
    Ok(match op.to_ascii_lowercase().as_str() {
        "=" | "==" => "=",
        "!=" | "<>" => "!=",
        "<" => "<",
        "<=" => "<=",
        ">" => ">",
        ">=" => ">=",
        "like" => "like",
        "not like" => "not like",
        other => return Err(Error::of("InvalidArgumentException", format!("Illegal operator {other}"))),
    })
}

impl Query {
    pub fn new(meta: Arc<ModelMeta>) -> Self {
        let mut clauses = Vec::new();
        match meta.class.as_str() {
            "App\\Models\\Gateway" => {
                clauses.push((false, Clause::Compare { column: "type".into(), op: "=".into(), value: Value::from("gateway") }))
            }
            "App\\Models\\Server" => {
                clauses.push((false, Clause::Compare { column: "type".into(), op: "=".into(), value: Value::from("server") }))
            }
            _ => {}
        }
        if meta.soft_deletes {
            clauses.push((false, Clause::Null { column: "deleted_at".into(), negate: false }));
        }
        Self { meta, clauses, orders: Vec::new(), limit: None, offset: None, defaults: Vec::new() }
    }

    pub fn scoped(mut self, column: &str, value: Value) -> Self {
        self.clauses.push((false, Clause::Compare { column: column.into(), op: "=".into(), value: value.clone() }));
        self.defaults.push((column.into(), value));
        self
    }

    pub fn scoped_in(mut self, column: &str, values: Vec<Value>) -> Self {
        self.clauses.push((false, Clause::In { column: column.into(), values, negate: false }));
        self
    }

    fn add_where(&mut self, or: bool, args: &[Value]) -> Result<()> {
        if let (Value::Array(pairs), 1) = (arg(args, 0), args.len()) {
            for (k, v) in pairs.iter() {
                self.clauses.push((or, Clause::Compare { column: k.to_string(), op: "=".into(), value: v.clone() }));
            }
            return Ok(());
        }
        let column = arg(args, 0).to_php_string();
        let (op, value) = if args.len() >= 3 {
            (operator(&arg(args, 1).to_php_string())?.to_owned(), arg(args, 2))
        } else {
            ("=".to_owned(), arg(args, 1))
        };
        let clause = if value.is_null() && op == "=" {
            Clause::Null { column, negate: false }
        } else if value.is_null() && op == "!=" {
            Clause::Null { column, negate: true }
        } else {
            Clause::Compare { column, op, value }
        };
        self.clauses.push((or, clause));
        Ok(())
    }

    fn where_sql(&self, bindings: &mut Vec<Value>) -> String {
        let mut sql = String::new();
        for (i, (or, clause)) in self.clauses.iter().enumerate() {
            if i > 0 {
                sql.push_str(if *or { " or " } else { " and " });
            }
            match clause {
                Clause::Compare { column, op, value } => {
                    sql.push_str(&format!("{} {op} ?", quote(column)));
                    bindings.push(value.clone());
                }
                Clause::In { column, values, negate } => {
                    if values.is_empty() {
                        sql.push_str(if *negate { "1 = 1" } else { "0 = 1" });
                    } else {
                        let marks = vec!["?"; values.len()].join(", ");
                        let not = if *negate { "not " } else { "" };
                        sql.push_str(&format!("{} {not}in ({marks})", quote(column)));
                        bindings.extend(values.iter().cloned());
                    }
                }
                Clause::Null { column, negate } => {
                    sql.push_str(&format!("{} is {}null", quote(column), if *negate { "not " } else { "" }));
                }
            }
        }
        if sql.is_empty() { sql } else { format!(" where {sql}") }
    }

    fn select_sql(&self, columns: &str) -> (String, Vec<Value>) {
        let mut bindings = Vec::new();
        let mut sql = format!("select {columns} from {}{}", quote(&self.meta.table), self.where_sql(&mut bindings));
        if !self.orders.is_empty() {
            let orders: Vec<String> = self.orders.iter().map(|(c, d)| format!("{} {d}", quote(c))).collect();
            sql.push_str(&format!(" order by {}", orders.join(", ")));
        }
        if let Some(limit) = self.limit {
            sql.push_str(&format!(" limit {limit}"));
        }
        if let Some(offset) = self.offset {
            if self.limit.is_none() {
                sql.push_str(" limit -1");
            }
            sql.push_str(&format!(" offset {offset}"));
        }
        (sql, bindings)
    }

    pub async fn rows(&self) -> Result<Vec<Value>> {
        let (sql, bindings) = self.select_sql("*");
        runtime()?.select(sql, bindings).await
    }

    pub async fn models(&self) -> Result<Vec<Value>> {
        let rows = self.rows().await?;
        Ok(rows.into_iter().map(|row| ModelObject::hydrate(self.meta.clone(), row)).collect())
    }

    pub async fn get(&self) -> Result<Value> {
        Ok(laravel_rt::collection(Value::from(self.models().await?)))
    }

    pub async fn first(&self) -> Result<Value> {
        let mut limited = self.clone();
        limited.limit = Some(1);
        Ok(limited.models().await?.into_iter().next().unwrap_or_default())
    }

    async fn aggregate(&self, expression: &str) -> Result<Value> {
        let (sql, bindings) = self.select_sql(&format!("{expression} as aggregate"));
        let rows = runtime()?.select(sql, bindings).await?;
        Ok(rows.first().map(|r| r.index("aggregate")).unwrap_or_default())
    }

    pub async fn delete(&self) -> Result<Value> {
        if self.meta.soft_deletes {
            let now = super::now_string().await?;
            let mut values = Array::new();
            values.insert_key(Key::from_str("deleted_at"), now.clone());
            values.insert_key(Key::from_str("updated_at"), now);
            return self.update(&Value::from(values)).await;
        }
        let mut bindings = Vec::new();
        let sql = format!("delete from {}{}", quote(&self.meta.table), self.where_sql(&mut bindings));
        Ok(Value::Int(runtime()?.execute(sql, bindings).await?.affected as i64))
    }

    pub async fn update(&self, values: &Value) -> Result<Value> {
        let mut sets = Vec::new();
        let mut bindings = Vec::new();
        let mut values = values.clone();
        if self.meta.timestamps && !values.as_array().is_some_and(|a| a.contains_key(&Value::from("updated_at"))) {
            values.index_mut("updated_at")?.clone_from(&super::now_string().await?);
        }
        for (column, value) in values.iter() {
            let column = column.to_php_string();
            sets.push(format!("{} = ?", quote(&column)));
            bindings.push(super::cast::set(&self.meta, &column, value).await?);
        }
        let mut where_bindings = Vec::new();
        let sql = format!(
            "update {} set {}{}",
            quote(&self.meta.table),
            sets.join(", "),
            self.where_sql(&mut where_bindings)
        );
        bindings.extend(where_bindings);
        Ok(Value::Int(runtime()?.execute(sql, bindings).await?.affected as i64))
    }

    pub async fn create(&self, attributes: Value) -> Result<Value> {
        let model = ModelObject::fresh(self.meta.clone());
        for (column, value) in &self.defaults {
            model.set_prop(column, value.clone())?;
        }
        model.call("fill", vec![attributes]).await?;
        model.call("save", vec![]).await?;
        Ok(model)
    }
}

pub struct BuilderObject {
    me: Weak<Self>,
    query: Mutex<Query>,
}

impl BuilderObject {
    pub fn wrap(query: Query) -> Value {
        Value::Object(ObjectRef(Arc::new_cyclic(|me| Self { me: me.clone(), query: Mutex::new(query) })))
    }

    fn this(&self) -> Value {
        Value::Object(ObjectRef(self.me.upgrade().expect("builder alive")))
    }

    fn snapshot(&self) -> Query {
        self.query.lock().expect("query").clone()
    }

    fn chain(&self, change: impl FnOnce(&mut Query) -> Result<()>) -> Result<Value> {
        change(&mut self.query.lock().expect("query"))?;
        Ok(self.this())
    }

    async fn dispatch(&self, method: &str, args: Vec<Value>) -> Result<Value> {
        match method {
            "where" => self.chain(|q| q.add_where(false, &args)),
            "orwhere" => self.chain(|q| q.add_where(true, &args)),
            "wherein" | "wherenotin" => self.chain(|q| {
                let values = arg(&args, 1).iter().into_iter().map(|(_, v)| v).collect();
                q.clauses.push((false, Clause::In { column: arg(&args, 0).to_php_string(), values, negate: method == "wherenotin" }));
                Ok(())
            }),
            "wherenull" | "wherenotnull" => self.chain(|q| {
                q.clauses.push((false, Clause::Null { column: arg(&args, 0).to_php_string(), negate: method == "wherenotnull" }));
                Ok(())
            }),
            "wherekey" => {
                let key = self.snapshot().meta.key.clone();
                self.chain(|q| q.add_where(false, &[Value::from(key), arg(&args, 0)]))
            }
            "orderby" | "orderbydesc" => self.chain(|q| {
                let direction = if method == "orderbydesc" { "desc".to_owned() } else { arg(&args, 1).to_php_string() };
                let direction = if direction.eq_ignore_ascii_case("desc") { "desc" } else { "asc" };
                q.orders.push((arg(&args, 0).to_php_string(), direction.into()));
                Ok(())
            }),
            "latest" | "oldest" => self.chain(|q| {
                let column = if args.is_empty() { "created_at".into() } else { arg(&args, 0).to_php_string() };
                q.orders.push((column, if method == "latest" { "desc".into() } else { "asc".into() }));
                Ok(())
            }),
            "limit" | "take" => self.chain(|q| {
                q.limit = Some(arg(&args, 0).to_int());
                Ok(())
            }),
            "skip" | "offset" => self.chain(|q| {
                q.offset = Some(arg(&args, 0).to_int());
                Ok(())
            }),
            "with" | "withcount" | "select" | "lockforupdate" | "sharedlock" | "withoutglobalscopes" | "query" => Ok(self.this()),
            _ => self.terminal(method, args).await,
        }
    }

    async fn terminal(&self, method: &str, args: Vec<Value>) -> Result<Value> {
        let query = self.snapshot();
        match method {
            "get" | "all" => query.get().await,
            "first" => query.first().await,
            "each" => {
                let callback = arg(&args, 0);
                for (index, model) in query.models().await?.into_iter().enumerate() {
                    let outcome = php_rt::invoke(&callback, vec![model, Value::Int(index as i64)]).await?;
                    if matches!(outcome, Value::Bool(false)) {
                        break;
                    }
                }
                Ok(Value::Bool(true))
            }
            "firstorfail" | "findorfail" | "find" => {
                let query = if method == "firstorfail" {
                    query
                } else {
                    let key = query.meta.key.clone();
                    let mut q = query.clone();
                    q.add_where(false, &[Value::from(key), arg(&args, 0)])?;
                    q
                };
                let found = query.first().await?;
                if found.is_null() && method != "find" {
                    let message = if method == "findorfail" {
                        format!("No query results for model [{}] {}", query.meta.class, arg(&args, 0).to_php_string())
                    } else {
                        format!("No query results for model [{}].", query.meta.class)
                    };
                    return Err(Error::of("Illuminate\\Database\\Eloquent\\ModelNotFoundException", message));
                }
                Ok(found)
            }
            "exists" => Ok(Value::Bool(!query.first().await?.is_null())),
            "doesntexist" => Ok(Value::Bool(query.first().await?.is_null())),
            "count" => Ok(Value::Int(query.aggregate("count(*)").await?.to_int())),
            "sum" => query.aggregate(&format!("sum({})", quote(&arg(&args, 0).to_php_string()))).await,
            "max" | "min" | "avg" => {
                query.aggregate(&format!("{method}({})", quote(&arg(&args, 0).to_php_string()))).await
            }
            "value" => {
                let first = query.first().await?;
                if first.is_null() { Ok(first) } else { first.fetch(&arg(&args, 0).to_php_string()).await }
            }
            "pluck" => {
                let mut out = php_rt::Array::new();
                for model in query.models().await? {
                    let value = model.fetch(&arg(&args, 0).to_php_string()).await?;
                    match args.get(1) {
                        Some(key) => out.insert(model.fetch(&key.to_php_string()).await?, value),
                        None => out.push(value),
                    }
                }
                Ok(laravel_rt::collection(Value::from(out)))
            }
            "delete" => query.delete().await,
            "update" => query.update(&arg(&args, 0)).await,
            "create" => query.create(arg(&args, 0)).await,
            "make" | "newmodelinstance" => {
                let model = ModelObject::fresh(query.meta.clone());
                for (column, value) in &query.defaults {
                    model.set_prop(column, value.clone())?;
                }
                model.call("fill", vec![arg(&args, 0)]).await?;
                Ok(model)
            }
            "firstornew" | "firstorcreate" | "updateorcreate" => {
                let mut lookup = query.clone();
                lookup.add_where(false, &[arg(&args, 0)])?;
                let found = lookup.first().await?;
                let values = arg(&args, 1);
                if !found.is_null() {
                    if method == "updateorcreate" && values.as_array().is_some_and(|a| !a.is_empty()) {
                        found.call("fill", vec![values]).await?;
                        found.call("save", vec![]).await?;
                    }
                    return Ok(found);
                }
                let mut merged = (*arg(&args, 0).to_array()).clone();
                for (k, v) in values.iter() {
                    merged.insert(k, v);
                }
                if method == "firstornew" {
                    return Box::pin(self.terminal("make", vec![Value::from(merged)])).await;
                }
                query.create(Value::from(merged)).await
            }
            "increment" | "decrement" => {
                let column = arg(&args, 0).to_php_string();
                let amount = if args.len() > 1 { arg(&args, 1).to_int() } else { 1 };
                let amount = if method == "decrement" { -amount } else { amount };
                let mut bindings = vec![Value::Int(amount)];
                let sql = format!(
                    "update {} set {} = {} + ?{}",
                    quote(&query.meta.table),
                    quote(&column),
                    quote(&column),
                    query.where_sql(&mut bindings)
                );
                Ok(Value::Int(runtime()?.execute(sql, bindings).await?.affected as i64))
            }
            "tosql" => Ok(Value::Str(query.select_sql("*").0)),
            other => Err(Error::of(
                "BadMethodCallException",
                format!("Call to undefined method Illuminate\\Database\\Eloquent\\Builder::{other}()"),
            )),
        }
    }
}

impl Object for BuilderObject {
    fn class(&self) -> &str {
        "Illuminate\\Database\\Eloquent\\Builder"
    }

    fn call<'a>(&'a self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move { self.dispatch(&method.to_ascii_lowercase(), args).await })
    }
}
