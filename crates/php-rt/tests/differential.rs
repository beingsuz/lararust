use php_rt::{Result, Value};

fn php_type(v: &Value) -> &'static str {
    match v {
        Value::Null => "NULL",
        Value::Bool(_) => "boolean",
        Value::Int(_) => "integer",
        Value::Float(_) => "double",
        Value::Str(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn describe(result: Result<Value>) -> serde_json::Value {
    match result {
        Ok(v) => {
            let shown = match &v {
                Value::Float(f) => serde_json::Value::String(php_rt::builtins::var_export_float(*f)),
                other => other.to_json(),
            };
            serde_json::json!({"t": php_type(&v), "v": shown})
        }
        Err(e) => serde_json::json!({"err": e.class(), "msg": e.message()}),
    }
}

const PHP_SCALARS: &[&str] = &[
    "null", "true", "false", "0", "1", "-1", "42", "0.0", "-0.0", "1.5", "0.1", "1e20", "1e-7",
    "PHP_INT_MAX", "\"\"", "\"0\"", "\"1\"", "\"abc\"", "\"1abc\"", "\" 12 \"", "\"1e3\"", "\"0.0\"",
    "\"00\"", "\"-5\"", "\".5\"", "[]", "[1,2]", "['a'=>1]",
];

fn rust_scalar(src: &str) -> Value {
    match src {
        "null" => Value::Null,
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        "PHP_INT_MAX" => Value::Int(i64::MAX),
        "-0.0" => Value::Float(-0.0),
        "[]" => php_rt::arr![],
        "[1,2]" => php_rt::arr![1, 2],
        "['a'=>1]" => php_rt::arr!["a" => 1],
        s if s.starts_with('"') => Value::Str(s.trim_matches('"').to_owned()),
        s if s.contains(['.', 'e']) => Value::Float(s.parse().unwrap()),
        s => Value::Int(s.parse().unwrap()),
    }
}

type Op = (&'static str, fn(&Value, &Value) -> Result<Value>);

const BINARY: &[Op] = &[
    ("==", |a, b| Ok(Value::Bool(a.loose_eq(b)))),
    ("===", |a, b| Ok(Value::Bool(a.strict_eq(b)))),
    ("<", |a, b| Ok(Value::Bool(a.lt(b)))),
    ("<=>", |a, b| Ok(Value::Int(a.spaceship(b)))),
    ("+", |a, b| a.add(b)),
    ("-", |a, b| a.sub(b)),
    ("*", |a, b| a.mul(b)),
    ("/", |a, b| a.div(b)),
    ("%", |a, b| a.rem(b)),
    (".", |a, b| a.concat(b)),
];

const UNARY: &[Op] = &[
    ("(string)", |a, _| a.try_to_string().map(Value::Str)),
    ("(int)", |a, _| Ok(Value::Int(a.to_int()))),
    ("(float)", |a, _| Ok(Value::Float(a.to_float()))),
    ("(bool)", |a, _| Ok(Value::Bool(a.truthy()))),
];

fn php() -> Option<String> {
    std::env::var("LARARUST_PHP").ok()
}

fn run_php(cases: &[String]) -> Vec<serde_json::Value> {
    let mut script = String::from(
        "<?php error_reporting(0); function d($f){ try { $v=$f(); return ['t'=>gettype($v),'v'=>is_float($v)?var_export($v,true):$v]; } catch (\\Throwable $e) { return ['err'=>get_class($e),'msg'=>$e->getMessage()]; } }\n$out=[];\n",
    );
    for case in cases {
        script.push_str(&format!("$out[]=d(fn()=>{case});\n"));
    }
    script.push_str("echo json_encode($out);\n");
    let path = std::env::temp_dir().join(format!("php-rt-diff-{}.php", std::process::id()));
    std::fs::write(&path, script).unwrap();
    let output = std::process::Command::new(php().unwrap()).arg(&path).output().unwrap();
    let _ = std::fs::remove_file(&path);
    let text = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(text.trim()).unwrap_or_else(|e| panic!("php output: {e}: {text}"))
}

#[test]
fn operators_match_php() {
    if php().is_none() {
        eprintln!("LARARUST_PHP not set; skipping");
        return;
    }
    let mut php_cases = Vec::new();
    let mut rust_results = Vec::new();
    for a in PHP_SCALARS {
        for (cast, f) in UNARY {
            php_cases.push(format!("{cast}{a}"));
            rust_results.push(describe(f(&rust_scalar(a), &Value::Null)));
        }
        for b in PHP_SCALARS {
            for (op, f) in BINARY {
                php_cases.push(format!("{a} {op} {b}"));
                rust_results.push(describe(f(&rust_scalar(a), &rust_scalar(b))));
            }
        }
    }
    let php_results = run_php(&php_cases);
    let mut failures = Vec::new();
    for ((case, php), rust) in php_cases.iter().zip(&php_results).zip(&rust_results) {
        let same = if php.get("err").is_some() {
            rust.get("err").is_some() && php["msg"] == rust["msg"]
        } else {
            php == rust
        };
        if !same {
            failures.push(format!("{case}\n    php:  {php}\n    rust: {rust}"));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} cases differ:\n{}",
        failures.len(),
        php_cases.len(),
        failures.iter().take(400).cloned().collect::<Vec<_>>().join("\n")
    );
}
