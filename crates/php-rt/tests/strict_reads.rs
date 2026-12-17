use php_rt::{Value, arr};

fn rust_cases() -> Vec<(&'static str, php_rt::Result<Value>)> {
    let block_on = |f: std::pin::Pin<Box<dyn std::future::Future<Output = php_rt::Result<Value>>>>| futures::executor::block_on(f);
    vec![
        ("['a'=>1]['domain']", arr!["a" => 1].index_strict("domain")),
        ("[1,2][5]", arr![1, 2].index_strict(5)),
        ("[1,2]['1']", arr![1, 2].index_strict("1")),
        ("(null)['x']", Value::Null.index_strict("x")),
        ("(false)['x']", Value::Bool(false).index_strict("x")),
        ("(true)['x']", Value::Bool(true).index_strict("x")),
        ("(5)['x']", Value::Int(5).index_strict("x")),
        ("(1.5)['x']", Value::Float(1.5).index_strict("x")),
        ("'abc'[10]", Value::from("abc").index_strict(10)),
        ("'abc'[-1]", Value::from("abc").index_strict(-1)),
        ("'abc'['x']", Value::from("abc").index_strict("x")),
        ("(null)->name", block_on(Box::pin(async { Value::Null.fetch_strict("name").await }))),
        ("(5)->name", block_on(Box::pin(async { Value::Int(5).fetch_strict("name").await }))),
        ("[1]->name", block_on(Box::pin(async { arr![1].fetch_strict("name").await }))),
    ]
}

#[test]
fn strict_reads_match_laravel_warnings() {
    let Ok(php) = std::env::var("LARARUST_PHP") else {
        eprintln!("LARARUST_PHP not set; skipping");
        return;
    };
    let cases = rust_cases();
    let mut script = String::from(
        "<?php set_error_handler(function($no,$str){ throw new ErrorException($str); });\n$out=[];\n",
    );
    for (expr, _) in &cases {
        script.push_str(&format!(
            "try {{ $v = (function() {{ return {expr}; }})(); $out[] = ['v' => $v]; }} catch (Throwable $e) {{ $out[] = ['err' => get_class($e), 'msg' => $e->getMessage()]; }}\n"
        ));
    }
    script.push_str("echo json_encode($out);");
    let path = std::env::temp_dir().join(format!("php-rt-strict-{}.php", std::process::id()));
    std::fs::write(&path, script).unwrap();
    let output = std::process::Command::new(php).arg(&path).output().unwrap();
    let _ = std::fs::remove_file(&path);
    let php_results: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
    for ((expr, rust), php) in cases.iter().zip(php_results) {
        let rust = match rust {
            Ok(v) => serde_json::json!({"v": v.to_json()}),
            Err(e) => serde_json::json!({"err": e.class(), "msg": e.message()}),
        };
        assert_eq!(php, rust, "{expr}");
    }
}
