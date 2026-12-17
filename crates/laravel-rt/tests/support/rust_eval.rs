use std::collections::HashMap;

use futures::executor::block_on;
use php_rt::Value;

use super::expr::Expr;

pub fn callbacks() -> HashMap<&'static str, Value> {
    let mut map = HashMap::new();
    let mut add = |name: &'static str, f: fn(&[Value]) -> php_rt::Result<Value>| {
        map.insert(name, Value::sync_closure(move |args| f(&args)));
    };
    add("double", |a| a[0].mul(&Value::Int(2)));
    add("inc", |a| a[0].add(&Value::Int(1)));
    add("isEven", |a| Ok(Value::Bool(a[0].rem(&Value::Int(2))?.loose_eq(&Value::Int(0)))));
    add("gt2", |a| Ok(Value::Bool(a[0].gt(&Value::Int(2)))));
    add("upper", |a| Ok(Value::Str(a[0].to_php_string().to_uppercase())));
    add("concatKey", |a| a[0].concat(&a[1]));
    add("idName", |a| Ok(Value::array([(Some(a[0].index("id")), a[0].index("name"))])));
    add("nameLen", |a| Ok(Value::Int(a[0].index("name").to_php_string().len() as i64)));
    add("cmpDesc", |a| Ok(Value::Int(a[1].spaceship(&a[0]))));
    add("cmpAsc", |a| Ok(Value::Int(a[0].spaceship(&a[1]))));
    add("add", |a| a[0].add(&a[1]));
    add("age", |a| Ok(a[0].index("age")));
    add("firstChar", |a| Ok(a[0].index("name").index(0)));
    add("alwaysTrue", |_| Ok(Value::Bool(true)));
    add("alwaysFalse", |_| Ok(Value::Bool(false)));
    add("not3", |a| Ok(Value::Bool(!a[0].strict_eq(&Value::Int(3)))));
    add("keyGt1", |a| Ok(Value::Bool(a[1].gt(&Value::Int(1)))));
    add("countOf", |a| Ok(Value::Int(a[0].to_array().len() as i64)));
    add("prefixItem", |a| Ok(Value::Str(format!("item-{}", a[0].to_php_string()))));
    add("longerThan3", |a| Ok(Value::Bool(a[0].to_php_string().len() > 3)));
    add("ucfirstCb", |a| {
        let s = a[0].to_php_string();
        let mut chars = s.chars();
        Ok(Value::Str(chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()))
    });
    add("pairSelf", |a| Ok(Value::from(vec![a[0].clone(), a[0].clone()])));
    add("keyTimesValue", |a| a[0].mul(&a[1]));
    add("default42", |_| Ok(Value::Int(42)));
    add("mod3", |a| a[0].rem(&Value::Int(3)));
    add("lenKey", |a| Ok(Value::Int(a[0].to_php_string().len() as i64)));
    add("userTag", |a| Ok(a[0].index("tags")));
    add("wrapBang", |a| Ok(Value::Str(format!("{}!", a[0].to_php_string()))));
    add("valueIsOne", |a| Ok(Value::Bool(a[0].loose_eq(&Value::Int(1)))));
    add("secondThenFirst", |a| Ok(Value::Int(a[0].index("age").spaceship(&a[1].index("age")))));
    add("sizeCmp", |a| Ok(Value::Int((a[0].to_php_string().len() as i64).cmp(&(a[1].to_php_string().len() as i64)) as i64)));
    map.insert("greetCb", push_callback(Some("x")));
    map.insert("pushCb", push_callback(None));
    map
}

fn push_callback(fixed: Option<&'static str>) -> Value {
    Value::closure(move |args| async move {
        let value = match fixed {
            Some(v) => Value::from(v),
            None => args.get(1).cloned().unwrap_or_default(),
        };
        args[0].call("push", vec![value]).await
    })
}

fn eval_args(args: &[Expr], env: &mut HashMap<&'static str, Value>, cbs: &HashMap<&'static str, Value>) -> Vec<Value> {
    args.iter().map(|a| eval(a, env, cbs)).collect()
}

fn eval(expr: &Expr, env: &mut HashMap<&'static str, Value>, cbs: &HashMap<&'static str, Value>) -> Value {
    match expr {
        Expr::Lit(json) => Value::from(serde_json::from_str::<serde_json::Value>(json).expect("literal json")),
        Expr::Cb(name) => cbs.get(name).cloned().unwrap_or_else(|| panic!("callback {name}")),
        Expr::Static(class, method, args) => {
            let args = eval_args(args, env, cbs);
            let full = super::expr::php_class(class);
            match block_on(laravel_rt::static_call(full, method, args)) {
                Some(Ok(v)) => v,
                Some(Err(e)) => error_marker(&e),
                None => panic!("unhandled static {class}::{method}"),
            }
        }
        Expr::Func(name, args) => {
            let args = eval_args(args, env, cbs);
            match block_on(laravel_rt::function(name, args)) {
                Some(Ok(v)) => v,
                Some(Err(e)) => error_marker(&e),
                None => panic!("unhandled function {name}"),
            }
        }
        Expr::Call(target, method, args) => {
            let target = eval(target, env, cbs);
            if is_error(&target) {
                return target;
            }
            let args = eval_args(args, env, cbs);
            match block_on(target.call(method, args)) {
                Ok(v) => v,
                Err(e) => error_marker(&e),
            }
        }
        Expr::Prop(target, name) => eval(target, env, cbs).prop(name),
        Expr::Let(name, value, then) => {
            let v = eval(value, env, cbs);
            env.insert(name, v);
            eval(then, env, cbs)
        }
        Expr::Var(name) => env.get(name).cloned().unwrap_or_default(),
        Expr::ByRef(class, method, target, rest) => {
            let mut args = vec![eval(target, env, cbs)];
            args.extend(eval_args(rest, env, cbs));
            let full = super::expr::php_class(class);
            match block_on(laravel_rt::static_call(full, method, args)) {
                Some(Ok(v)) => v,
                Some(Err(e)) => error_marker(&e),
                None => panic!("unhandled static {class}::{method}"),
            }
        }
    }
}

fn error_marker(error: &php_rt::Error) -> Value {
    Value::array([(Some(Value::from("__error")), Value::from(error.to_string()))])
}

fn is_error(value: &Value) -> bool {
    value.as_array().is_some_and(|a| a.contains_key(&Value::from("__error")))
}

pub fn normalize(value: &Value) -> serde_json::Value {
    match value {
        Value::Object(o) if o.class() == "Illuminate\\Support\\Collection" => normalize(&o.to_array().unwrap_or_default()),
        Value::Object(o) if o.class() == "Carbon\\Carbon" => {
            let rendered = block_on(value.call("format", vec![Value::from("Y-m-d H:i:s.u P")])).unwrap_or_default();
            let _ = o;
            serde_json::Value::String(rendered.to_php_string())
        }
        Value::Object(o) => serde_json::Value::String(o.to_string().unwrap_or_default()),
        Value::Array(a) if is_error(value) => {
            let _ = a;
            serde_json::json!({"__error": true})
        }
        Value::Array(a) if a.is_list() => serde_json::Value::Array(a.values().map(normalize).collect()),
        Value::Array(a) => serde_json::Value::Object(a.iter().map(|(k, v)| (k.to_string(), normalize(v))).collect()),
        other => other.to_json(),
    }
}

pub fn evaluate(expr: &Expr) -> serde_json::Value {
    let cbs = callbacks();
    let mut env = HashMap::new();
    normalize(&eval(expr, &mut env, &cbs))
}
