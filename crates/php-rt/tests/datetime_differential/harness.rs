use php_rt::builtins::var_export_float;
use php_rt::{Key, Result, Value};

use super::eval::{Eval, PHP_CLASSES, error};

const SHAPE: &str = r"Y-m-d\TH:i:s.uP e T I U";

fn block<F: std::future::Future>(f: F) -> F::Output {
    futures::executor::block_on(f)
}

pub fn show(value: &Value) -> String {
    match value {
        Value::Null => "N".into(),
        Value::Bool(b) => if *b { "T" } else { "F" }.into(),
        Value::Int(i) => format!("i{i}"),
        Value::Float(f) => format!("f{}", var_export_float(*f)),
        Value::Str(s) => format!("s{}:{s}", s.len()),
        Value::Array(a) => {
            let body: String = a.iter().map(|(k, v)| format!("{}=>{};", show_key(k), show(v))).collect();
            format!("a{}{{{body}}}", a.len())
        }
        Value::Object(o) if o.instance_of("DateTimeInterface") => {
            let text = block(value.call("format", vec![Value::from(SHAPE)])).map_or_else(|e| error(&e), |v| v.to_php_string());
            format!("D{}{{{text}}}", o.class())
        }
        Value::Object(o) if o.instance_of("DateTimeZone") => {
            let text = block(value.call("getName", vec![])).map_or_else(|e| error(&e), |v| v.to_php_string());
            format!("Z{}{{{text}}}", o.class())
        }
        Value::Object(o) if o.instance_of("DateInterval") => {
            let body: String = ["y", "m", "d", "h", "i", "s", "f", "invert", "days"]
                .iter()
                .map(|p| format!("{p}={};", show(&value.prop(p))))
                .collect();
            format!("I{{{body}}}")
        }
        Value::Object(o) => format!("o{}", o.class()),
    }
}

fn show_key(key: &Key) -> String {
    show(&key.to_value())
}

fn show_result(result: Result<Value>) -> String {
    match result {
        Ok(v) => show(&v),
        Err(e) => error(&e),
    }
}

const PHP_PRELUDE: &str = r#"<?php error_reporting(0);
function S($v){
  if(is_null($v))return 'N'; if(is_bool($v))return $v?'T':'F'; if(is_int($v))return 'i'.$v; if(is_float($v))return 'f'.var_export($v,true);
  if(is_string($v))return 's'.strlen($v).':'.$v;
  if(is_array($v)){$o='a'.count($v).'{';foreach($v as $k=>$x)$o.=S($k).'=>'.S($x).';';return $o.'}';}
  if($v instanceof DateTimeInterface) return 'D'.get_class($v).'{'.$v->format('Y-m-d\TH:i:s.uP e T I U').'}';
  if($v instanceof DateTimeZone) return 'Z'.get_class($v).'{'.$v->getName().'}';
  if($v instanceof DateInterval){$o='I{';foreach(['y','m','d','h','i','s','f','invert','days'] as $p)$o.=$p.'='.S($v->$p).';';return $o.'}';}
  return 'o'.get_class($v);
}
function D($f){ try { return S($f()); } catch (\Throwable $e) { return 'E:'.get_class($e).':'.$e->getMessage(); } }
"#;

fn run_php(zone: &str, cases: &[String]) -> Vec<String> {
    let mut script = String::from(PHP_PRELUDE);
    script.push_str(PHP_CLASSES);
    script.push_str(&format!("date_default_timezone_set('{zone}');\n$out=[];\n"));
    for case in cases {
        let stmts: Vec<&str> = case.split(';').map(str::trim).filter(|s| !s.is_empty()).collect();
        let (last, init) = stmts.split_last().unwrap();
        let body: String = init.iter().map(|s| format!("{s}; ")).collect();
        script.push_str(&format!("$out[]=D(function(){{ {body}return {last}; }});\n"));
    }
    script.push_str("echo json_encode($out, JSON_INVALID_UTF8_SUBSTITUTE|JSON_PARTIAL_OUTPUT_ON_ERROR);\n");
    let tag: String = zone.chars().filter(char::is_ascii_alphanumeric).collect();
    let path = std::env::temp_dir().join(format!("php-rt-datetime-{tag}-{}.php", std::process::id()));
    std::fs::write(&path, script).unwrap();
    let output = std::process::Command::new(std::env::var("LARARUST_PHP").unwrap()).arg(&path).output().unwrap();
    let _ = std::fs::remove_file(&path);
    let text = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(text.trim()).unwrap_or_else(|e| panic!("php output for {zone}: {e}: {text} {}", String::from_utf8_lossy(&output.stderr)))
}

pub fn compare(zone: &str, cases: Vec<String>) -> (usize, Vec<String>) {
    assert!(php_rt::datetime::set_default_timezone(zone));
    super::eval::register();
    let expected = run_php(zone, &cases);
    assert_eq!(expected.len(), cases.len());
    let mut failures = Vec::new();
    for (case, php) in cases.iter().zip(&expected) {
        let rust = show_result(Eval::run(case));
        if &rust != php {
            failures.push(format!("[{zone}] {case}\n    php:  {php}\n    rust: {rust}"));
        }
    }
    (cases.len(), failures)
}
