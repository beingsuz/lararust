use std::process::Command;

use super::expr::{Case, Expr, php_class};

const VENDOR: &str = "/home/aiko/Documents/GitHub/paymenter-src/vendor/autoload.php";

const PRELUDE: &str = r#"<?php
error_reporting(0);
require '__VENDOR__';
use Carbon\Carbon;
Carbon::setTestNow(Carbon::parse('2024-03-15 10:30:45'));
function J($s) { return json_decode($s, true); }
$cb = [
    'double' => fn($x) => $x * 2,
    'inc' => fn($x) => $x + 1,
    'isEven' => fn($x) => $x % 2 == 0,
    'gt2' => fn($x) => $x > 2,
    'upper' => fn($x) => strtoupper($x),
    'concatKey' => fn($v, $k) => $v . $k,
    'idName' => fn($i) => [$i['id'] => $i['name']],
    'nameLen' => fn($i) => strlen($i['name']),
    'cmpDesc' => fn($a, $b) => $b <=> $a,
    'cmpAsc' => fn($a, $b) => $a <=> $b,
    'add' => fn($c, $v) => $c + $v,
    'age' => fn($i) => $i['age'],
    'firstChar' => fn($i) => $i['name'][0],
    'alwaysTrue' => fn() => true,
    'alwaysFalse' => fn() => false,
    'not3' => fn($v) => $v !== 3,
    'keyGt1' => fn($v, $k) => $k > 1,
    'countOf' => fn($c) => $c->count(),
    'prefixItem' => fn($x) => "item-$x",
    'longerThan3' => fn($s) => strlen($s) > 3,
    'ucfirstCb' => fn($s) => ucfirst($s),
    'pairSelf' => fn($x) => [$x, $x],
    'keyTimesValue' => fn($v, $k) => $v * $k,
    'default42' => fn() => 42,
    'mod3' => fn($x) => $x % 3,
    'lenKey' => fn($x) => strlen($x),
    'userTag' => fn($u) => $u['tags'],
    'greetCb' => fn($c) => $c->push('x'),
    'wrapBang' => fn($s) => $s . '!',
    'pushCb' => fn($c, $v) => $c->push($v),
    'sizeCmp' => fn($a, $b) => strlen($a) <=> strlen($b),
    'valueIsOne' => fn($v) => $v == 1,
    'secondThenFirst' => fn($a, $b) => $a['age'] <=> $b['age'],
];
function norm($v) {
    if ($v instanceof Illuminate\Support\Collection) { return norm($v->toArray()); }
    if ($v instanceof Illuminate\Support\Stringable) { return (string) $v; }
    if ($v instanceof Carbon) { return $v->format('Y-m-d H:i:s.u P'); }
    if (is_object($v) && method_exists($v, '__toString')) { return (string) $v; }
    if (is_array($v)) { return array_map('norm', $v); }
    return $v;
}
function run($fn) {
    try { return norm($fn()); } catch (\Throwable $e) { return ['__error' => true]; }
}
$out = [];
"#;

fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn args_php(args: &[Expr], vars: &[&'static str]) -> String {
    args.iter().map(|a| to_php_with(a, vars)).collect::<Vec<_>>().join(", ")
}

pub fn to_php(expr: &Expr) -> String {
    to_php_with(expr, &[])
}

fn captures(vars: &[&'static str]) -> String {
    let names: Vec<String> = vars.iter().map(|v| format!("${v}")).collect();
    if names.is_empty() { "$cb".to_owned() } else { format!("$cb, {}", names.join(", ")) }
}

fn to_php_with(expr: &Expr, vars: &[&'static str]) -> String {
    match expr {
        Expr::Lit(json) => format!("J({})", quote(json)),
        Expr::Cb(name) => format!("$cb['{name}']"),
        Expr::Static(class, method, args) => format!("\\{}::{method}({})", php_class(class), args_php(args, vars)),
        Expr::Func(name, args) => format!("\\{name}({})", args_php(args, vars)),
        Expr::Call(target, method, args) => format!("({})->{method}({})", to_php_with(target, vars), args_php(args, vars)),
        Expr::Prop(target, name) => format!("({})->{name}", to_php_with(target, vars)),
        Expr::Let(name, value, then) => {
            let mut inner: Vec<&'static str> = vars.to_vec();
            inner.push(name);
            format!(
                "(function() use ({}) {{ ${name} = {}; return {}; }})()",
                captures(vars),
                to_php_with(value, vars),
                to_php_with(then, &inner)
            )
        }
        Expr::Var(name) => format!("${name}"),
        Expr::ByRef(class, method, target, rest) => {
            let mut all = vec![Expr::Var("t")];
            all.extend(rest.iter().cloned());
            format!(
                "(function() use ({}) {{ $t = {}; \\{}::{method}({}); return $t; }})()",
                captures(vars),
                to_php_with(target, vars),
                php_class(class),
                args_php(&all, vars)
            )
        }
    }
}

pub fn run(php: &str, group: &str, cases: &[Case]) -> Vec<serde_json::Value> {
    let mut script = PRELUDE.replace("__VENDOR__", super::php_script::VENDOR);
    for case in cases {
        script.push_str(&format!("$out[] = run(function() use ($cb) {{ return {}; }});\n", to_php(&case.expr)));
    }
    script.push_str("echo json_encode($out, JSON_PRESERVE_ZERO_FRACTION | JSON_PARTIAL_OUTPUT_ON_ERROR | JSON_INVALID_UTF8_SUBSTITUTE);\n");
    let path = std::env::temp_dir().join(format!("laravel-rt-diff-{group}.php"));
    std::fs::write(&path, script).expect("write php script");
    let output = Command::new(php).arg(&path).output().expect("run php");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value = serde_json::from_str(stdout.trim())
        .unwrap_or_else(|e| panic!("php output is not json ({e}):\n{stdout}\n{}", String::from_utf8_lossy(&output.stderr)));
    parsed
        .as_array()
        .expect("php output array")
        .iter()
        .cloned()
        .map(normalize_errors)
        .collect()
}

fn normalize_errors(value: serde_json::Value) -> serde_json::Value {
    match value.get("__error") {
        Some(_) => serde_json::json!({"__error": true}),
        None => value,
    }
}
