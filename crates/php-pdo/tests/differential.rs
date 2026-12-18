use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

use php_rt::class::{ClassDef, MethodInfo, Visibility, block_on, put, register_class};
use php_rt::{BoxFuture, Ctx, Iter, Result, Value, arg};
use serde_json::{Value as Json, json};

const RUNNER: &str = r##"<?php
error_reporting(E_ALL & ~E_DEPRECATED);
ini_set('display_errors', 'stderr');
#[AllowDynamicProperties]
class Row {
    public $tag = 'default';
    public function __construct($a = 'none') { $this->ctor = $a . ':' . (isset($this->id) ? 'set' : 'unset'); }
}
function d($v) {
    if ($v === null) return 'NULL';
    if (is_bool($v)) return $v ? 'true' : 'false';
    if (is_int($v)) return "int($v)";
    if (is_float($v)) return 'float(' . (string)$v . '|' . bin2hex(pack('E', $v)) . ')';
    if (is_string($v)) return 'string(' . json_encode($v, JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE) . ')';
    if (is_array($v)) {
        $o = [];
        foreach ($v as $k => $x) $o[] = (is_int($k) ? $k : json_encode($k, JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES)) . '=>' . d($x);
        return '[' . implode(', ', $o) . ']';
    }
    if (is_object($v)) {
        $c = get_class($v);
        if (str_starts_with($c, 'PDO')) return "object($c)";
        $o = [];
        foreach ((array)$v as $k => $x) $o[] = json_encode((string)$k, JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES) . '=>' . d($x);
        return "object($c){" . implode(', ', $o) . '}';
    }
    return 'other';
}
function ex($e) {
    $s = 'EXC ' . get_class($e) . ': ' . $e->getMessage() . ' code=' . d($e->getCode());
    if ($e instanceof PDOException) $s .= ' info=' . d($e->errorInfo);
    return $s;
}
function res($a, &$vars) {
    if (is_string($a) && strlen($a) > 1 && $a[0] === '@') {
        $r = 0;
        foreach (explode('|', substr($a, 1)) as $c) $r |= constant('PDO::' . $c);
        return $r;
    }
    if (is_string($a) && strlen($a) > 1 && $a[0] === '$') return $vars[substr($a, 1)];
    if (is_array($a)) { $o = []; foreach ($a as $k => $x) $o[$k] = res($x, $vars); return $o; }
    return $a;
}
$out = [];
foreach (json_decode(file_get_contents($argv[1]), true) as $name => $steps) {
    $vars = [];
    $lines = [];
    foreach ($steps as $i => $s) {
        $op = $s[0];
        try {
            if ($op === 'pdo') {
                $vars['pdo'] = new PDO($s[1], $s[2], $s[3], res($s[4], $vars));
                $r = 'ok';
            } elseif ($op === 'new') {
                $vars[$s[1]] = new $s[2]();
                $r = 'ok';
            } elseif ($op === 'call') {
                $args = res($s[3], $vars);
                $v = $vars[$s[1]]->{$s[2]}(...$args);
                if (isset($s[4])) $vars[$s[4]] = $v;
                $r = d($v);
            } elseif ($op === 'static') {
                $r = d(PDO::{$s[1]}(...res($s[2], $vars)));
            } elseif ($op === 'iter') {
                $o = [];
                foreach ($vars[$s[1]] as $k => $v) $o[] = d($k) . '=>' . d($v);
                $r = implode(' ; ', $o);
            } elseif ($op === 'prop') {
                $r = d($vars[$s[1]]->{$s[2]});
            } elseif ($op === 'unset') {
                unset($vars[$s[1]]);
                $r = 'ok';
            }
        } catch (Throwable $e) {
            $r = ex($e);
        }
        $lines[] = "#$i $op " . (is_string($s[2] ?? null) ? $s[2] : '') . ': ' . $r;
    }
    $out[$name] = $lines;
}
echo json_encode($out, JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE);
"##;

fn row_construct(ctx: Ctx, args: Vec<Value>) -> BoxFuture<'static, Result<Value>> {
    Box::pin(async move {
        let a = if args.is_empty() { Value::from("none") } else { arg(&args, 0) };
        let set = if ctx.this.prop("id").is_null() { "unset" } else { "set" };
        ctx.this.set_prop("ctor", Value::Str(format!("{}:{set}", a.to_php_string())))?;
        Ok(Value::Null)
    })
}

fn row_init(this: Value) -> BoxFuture<'static, Result<()>> {
    Box::pin(async move {
        put(&this, "tag", Value::from("default"));
        Ok(())
    })
}

static ROW: ClassDef = ClassDef {
    methods: |name| match name {
        "__construct" => Some(MethodInfo { func: row_construct, is_static: false, visibility: Visibility::Public, class: "Row" }),
        _ => None,
    },
    init_props: Some(row_init),
    ..ClassDef::new("Row")
};

fn json_str(s: &str) -> String {
    serde_json::to_string(s).unwrap()
}

fn dump(v: &Value) -> String {
    match v {
        Value::Null => "NULL".into(),
        Value::Bool(b) => b.to_string(),
        Value::Int(i) => format!("int({i})"),
        Value::Float(f) => format!("float({}|{:016x})", v.to_php_string(), f.to_bits()),
        Value::Str(s) => format!("string({})", json_str(&String::from_utf8_lossy(&php_rt::bytes::to_bytes(s)))),
        Value::Array(a) => {
            let items: Vec<String> = a
                .iter()
                .map(|(k, x)| {
                    let key = match k {
                        php_rt::Key::Int(i) => i.to_string(),
                        php_rt::Key::Str(s) => json_str(s),
                    };
                    format!("{key}=>{}", dump(x))
                })
                .collect();
            format!("[{}]", items.join(", "))
        }
        Value::Object(o) => {
            let class = o.class().to_owned();
            if class.starts_with("PDO") {
                return format!("object({class})");
            }
            let props = o.to_array().unwrap_or_default();
            let items: Vec<String> = props
                .as_array()
                .map(|a| a.iter().map(|(k, x)| format!("{}=>{}", json_str(&k.to_string()), dump(x))).collect())
                .unwrap_or_default();
            format!("object({class}){{{}}}", items.join(", "))
        }
    }
}

fn exception(e: &php_rt::Error) -> String {
    let value = Value::from_error(e);
    let class = value.object().map(|o| o.class().to_owned()).unwrap_or_default();
    let message = value.prop("message").to_php_string();
    let code = match value.prop("code") {
        Value::Null => Value::Int(0),
        other => other,
    };
    let mut s = format!("EXC {class}: {message} code={}", dump(&code));
    if php_rt::class::is_a(&class, "PDOException") {
        s.push_str(&format!(" info={}", dump(&value.prop("errorInfo"))));
    }
    s
}

async fn resolve(a: &Json, vars: &BTreeMap<String, Value>) -> Value {
    match a {
        Json::String(s) if s.len() > 1 && s.starts_with('@') => {
            let mut r = 0;
            for c in s[1..].split('|') {
                r |= php_rt::class::class_constant("PDO", c).await.unwrap().unwrap().to_int();
            }
            Value::Int(r)
        }
        Json::String(s) if s.len() > 1 && s.starts_with('$') => vars.get(&s[1..]).cloned().unwrap_or_default(),
        Json::Array(items) => {
            let mut out = Vec::new();
            for x in items {
                out.push(Box::pin(resolve(x, vars)).await);
            }
            Value::from(out)
        }
        Json::Object(map) => {
            let mut out = php_rt::Array::new();
            for (k, x) in map {
                out.insert(Value::from(k.as_str()), Box::pin(resolve(x, vars)).await);
            }
            Value::from(out)
        }
        other => Value::from(other.clone()),
    }
}

async fn run_steps(steps: &[Json]) -> Vec<String> {
    let mut vars: BTreeMap<String, Value> = BTreeMap::new();
    let mut lines = Vec::new();
    for (i, s) in steps.iter().enumerate() {
        let s = s.as_array().unwrap();
        let op = s[0].as_str().unwrap();
        let label = s.get(2).and_then(Json::as_str).unwrap_or("");
        let r: Result<String> = async {
            match op {
                "pdo" => {
                    let mut args = Vec::new();
                    for x in &s[1..5] {
                        args.push(resolve(x, &vars).await);
                    }
                    let pdo = php_rt::class::instantiate("PDO", args).await?;
                    vars.insert("pdo".into(), pdo);
                    Ok("ok".into())
                }
                "new" => {
                    let v = php_rt::class::instantiate(s[2].as_str().unwrap(), vec![]).await?;
                    vars.insert(s[1].as_str().unwrap().into(), v);
                    Ok("ok".into())
                }
                "call" => {
                    let target = vars.get(s[1].as_str().unwrap()).cloned().unwrap_or_default();
                    let args = match resolve(&s[3], &vars).await {
                        Value::Array(a) => a.values().cloned().collect(),
                        _ => vec![],
                    };
                    let v = target.call(s[2].as_str().unwrap(), args).await?;
                    if let Some(name) = s.get(4).and_then(Json::as_str) {
                        vars.insert(name.into(), v.clone());
                    }
                    Ok(dump(&v))
                }
                "static" => {
                    let args = match resolve(&s[2], &vars).await {
                        Value::Array(a) => a.values().cloned().collect(),
                        _ => vec![],
                    };
                    Ok(dump(&php_rt::class::call_static("PDO", s[1].as_str().unwrap(), args).await?))
                }
                "iter" => {
                    let target = vars.get(s[1].as_str().unwrap()).cloned().unwrap_or_default();
                    let mut iter = Iter::new(target);
                    let mut out = Vec::new();
                    while let Some((k, v)) = iter.next().await? {
                        out.push(format!("{}=>{}", dump(&k), dump(&v)));
                    }
                    Ok(out.join(" ; "))
                }
                "prop" => {
                    let target = vars.get(s[1].as_str().unwrap()).cloned().unwrap_or_default();
                    Ok(dump(&target.prop(s[2].as_str().unwrap())))
                }
                "unset" => {
                    vars.remove(s[1].as_str().unwrap());
                    Ok("ok".into())
                }
                other => panic!("unknown op {other}"),
            }
        }
        .await;
        let r = r.unwrap_or_else(|e| exception(&e));
        lines.push(format!("#{i} {op} {label}: {r}"));
    }
    lines
}

fn php_binary() -> Option<String> {
    std::env::var("LARARUST_PHP").ok().filter(|p| !p.is_empty())
}

fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("php-pdo-diff-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_php(php: &str, scenarios: &BTreeMap<String, Vec<Json>>, tag: &str) -> BTreeMap<String, Vec<String>> {
    let dir = scratch();
    let script = dir.join(format!("runner-{tag}.php"));
    let input = dir.join(format!("scenarios-{tag}.json"));
    std::fs::write(&script, RUNNER).unwrap();
    std::fs::write(&input, serde_json::to_string(scenarios).unwrap()).unwrap();
    let output = Command::new(php).arg(&script).arg(&input).output().expect("run php");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("php output not json ({e}): {stdout}\n{}", String::from_utf8_lossy(&output.stderr)))
}

fn compare(driver: &str, scenarios: &BTreeMap<String, Vec<Json>>, php: &BTreeMap<String, Vec<String>>) {
    php_pdo::register();
    register_class(&ROW);
    let mut failures = Vec::new();
    let mut steps = 0;
    for (name, scenario) in scenarios {
        let ours = block_on(run_steps(scenario));
        let theirs = php.get(name).cloned().unwrap_or_default();
        steps += ours.len();
        for (i, line) in ours.iter().enumerate() {
            let expected = theirs.get(i).map(String::as_str).unwrap_or("<missing>");
            if line != expected {
                failures.push(format!("[{driver}/{name}]\n  php:  {expected}\n  rust: {line}"));
            }
        }
    }
    eprintln!("{driver}: {} scenarios, {steps} steps, {} mismatches", scenarios.len(), failures.len());
    assert!(failures.is_empty(), "{} mismatches:\n{}", failures.len(), failures.join("\n"));
}

fn call(target: &str, method: &str, args: Json) -> Json {
    json!(["call", target, method, args])
}

fn store(target: &str, method: &str, args: Json, var: &str) -> Json {
    json!(["call", target, method, args, var])
}

fn prepare(sql: &str) -> Json {
    store("pdo", "prepare", json!([sql]), "s")
}

fn sqlite_users() -> Vec<Json> {
    vec![
        json!(["pdo", "sqlite::memory:", null, null, null]),
        call("pdo", "exec", json!(["CREATE TABLE users (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, email TEXT UNIQUE, score REAL, n INT, data BLOB)"])),
        prepare("INSERT INTO users (name, email, score, n) VALUES (?, ?, ?, ?)"),
        call("s", "execute", json!([["alice", "a@x.io", 1.5, 10]])),
        call("pdo", "lastInsertId", json!([])),
        call("s", "rowCount", json!([])),
        call("s", "execute", json!([["bob", "b@x.io", 2.25, 20]])),
        call("s", "execute", json!([["carol", null, null, null]])),
        call("pdo", "lastInsertId", json!([])),
    ]
}

fn sqlite_scenarios() -> BTreeMap<String, Vec<Json>> {
    let mut m = BTreeMap::new();
    let users = sqlite_users();
    let with = |extra: Vec<Json>| -> Vec<Json> { users.iter().cloned().chain(extra).collect() };

    m.insert("crud".into(), with(vec![
        store("pdo", "query", json!(["SELECT * FROM users ORDER BY id"]), "q"),
        call("q", "fetchAll", json!([])),
        store("pdo", "query", json!(["SELECT id, name FROM users ORDER BY id"]), "q"),
        call("q", "fetch", json!(["@FETCH_ASSOC"])),
        call("q", "fetch", json!(["@FETCH_NUM"])),
        call("q", "fetch", json!(["@FETCH_OBJ"])),
        call("q", "fetch", json!([])),
        call("q", "rowCount", json!([])),
        prepare("UPDATE users SET score = score + 1 WHERE score IS NOT NULL"),
        call("s", "execute", json!([])),
        call("s", "rowCount", json!([])),
        call("pdo", "exec", json!(["DELETE FROM users WHERE name = 'bob'"])),
        store("pdo", "query", json!(["SELECT * FROM users WHERE id > 100"]), "q"),
        call("q", "rowCount", json!([])),
        call("q", "fetch", json!([])),
        call("q", "fetchAll", json!([])),
        store("pdo", "query", json!(["SELECT name, score FROM users ORDER BY id"]), "q"),
        call("q", "fetchAll", json!(["@FETCH_OBJ"])),
        prop("q", "queryString"),
        call("q", "columnCount", json!([])),
    ]));

    m.insert("named_params".into(), with(vec![
        prepare("SELECT name, email FROM users WHERE name = :name OR email = :email"),
        call("s", "execute", json!([{"name": "alice", ":email": "b@x.io"}])),
        call("s", "fetchAll", json!(["@FETCH_ASSOC"])),
        call("s", "bindValue", json!([":name", "carol"])),
        call("s", "bindValue", json!(["email", "nobody"])),
        call("s", "execute", json!([])),
        call("s", "fetchAll", json!(["@FETCH_ASSOC"])),
        call("s", "execute", json!([{"nope": 1}])),
        prepare("SELECT ? AS a, ? AS b"),
        call("s", "bindValue", json!([1, 5, "@PARAM_INT"])),
        call("s", "bindValue", json!([2, "x"])),
        call("s", "execute", json!([])),
        call("s", "fetch", json!(["@FETCH_ASSOC"])),
        call("s", "execute", json!([[1, 2, 3]])),
        call("s", "bindValue", json!([0, 1])),
        call("s", "bindValue", json!(["", 1])),
    ]));

    m.insert("binding_types".into(), vec![
        json!(["pdo", "sqlite::memory:", null, null, null]),
        prepare("SELECT ? AS v, typeof(?) AS t"),
        call("s", "execute", json!([[5, 5]])),
        call("s", "fetch", json!(["@FETCH_ASSOC"])),
        call("s", "execute", json!([[1.5, 1.5]])),
        call("s", "fetch", json!(["@FETCH_ASSOC"])),
        call("s", "execute", json!([[true, true]])),
        call("s", "fetch", json!(["@FETCH_ASSOC"])),
        call("s", "execute", json!([[false, false]])),
        call("s", "fetch", json!(["@FETCH_ASSOC"])),
        call("s", "execute", json!([[null, null]])),
        call("s", "fetch", json!(["@FETCH_ASSOC"])),
        call("s", "execute", json!([[0.1, 0.30000000000000004]])),
        call("s", "fetch", json!(["@FETCH_NUM"])),
        call("s", "bindValue", json!([1, 7, "@PARAM_INT"])),
        call("s", "bindValue", json!([2, 7, "@PARAM_INT"])),
        call("s", "execute", json!([])),
        call("s", "fetch", json!(["@FETCH_ASSOC"])),
        call("s", "bindValue", json!([1, "12abc", "@PARAM_INT"])),
        call("s", "bindValue", json!([2, true, "@PARAM_BOOL"])),
        call("s", "execute", json!([])),
        call("s", "fetch", json!(["@FETCH_ASSOC"])),
        call("s", "bindValue", json!([1, "blob\u{1}data", "@PARAM_LOB"])),
        call("s", "bindValue", json!([2, "abc", "@PARAM_LOB"])),
        call("s", "execute", json!([])),
        call("s", "fetch", json!(["@FETCH_ASSOC"])),
        call("s", "bindValue", json!([1, "x", "@PARAM_NULL"])),
        call("s", "bindValue", json!([2, 3.75, "@PARAM_STR"])),
        call("s", "execute", json!([])),
        call("s", "fetch", json!(["@FETCH_ASSOC"])),
        call("s", "bindValue", json!([1, 0, "@PARAM_BOOL"])),
        call("s", "bindValue", json!([2, false, "@PARAM_INT"])),
        call("s", "execute", json!([])),
        call("s", "fetch", json!(["@FETCH_ASSOC"])),
        store("pdo", "query", json!(["SELECT 9223372036854775807 AS big, -42 AS neg, 1e100 AS e, 'héllo ✓' AS u, x'00ff41' AS b, 3.0 AS f, 1/3.0 AS third"]), "q"),
        call("q", "fetch", json!(["@FETCH_ASSOC"])),
    ]);

    m.insert("errors".into(), with(vec![
        call("pdo", "prepare", json!(["SELEC 1"])),
        call("pdo", "query", json!(["SELECT * FROM missing"])),
        call("pdo", "exec", json!(["INSERT INTO users (name, email) VALUES ('dup', 'a@x.io')"])),
        call("pdo", "exec", json!(["INSERT INTO users (email) VALUES ('z@x.io')"])),
        prepare("INSERT INTO users (name, email) VALUES (?, ?)"),
        call("s", "execute", json!([["eve", "a@x.io"]])),
        call("s", "errorCode", json!([])),
        call("s", "errorInfo", json!([])),
        call("pdo", "errorCode", json!([])),
        call("pdo", "setAttribute", json!(["@ATTR_ERRMODE", "@ERRMODE_SILENT"])),
        call("s", "execute", json!([["eve", "a@x.io"]])),
        call("s", "errorCode", json!([])),
        call("s", "errorInfo", json!([])),
        call("pdo", "prepare", json!(["SELECT nope FROM users"])),
        call("pdo", "errorCode", json!([])),
        call("pdo", "errorInfo", json!([])),
        call("pdo", "exec", json!(["SELECT 1"])),
        call("pdo", "errorCode", json!([])),
        call("pdo", "errorInfo", json!([])),
        call("pdo", "query", json!(["SELECT * FROM missing"])),
        call("pdo", "errorInfo", json!([])),
        call("pdo", "setAttribute", json!(["@ATTR_ERRMODE", 7])),
        call("pdo", "setAttribute", json!(["@ATTR_ERRMODE", "@ERRMODE_EXCEPTION"])),
        call("pdo", "getAttribute", json!(["@ATTR_EMULATE_PREPARES"])),
        call("pdo", "setAttribute", json!(["@ATTR_EMULATE_PREPARES", false])),
        call("pdo", "query", json!([""])),
    ]));

    m.insert("connect_errors".into(), vec![
        json!(["pdo", "sqlite:/nonexistent-dir/x/y.db", null, null, null]),
        json!(["pdo", "nodriver:foo", null, null, null]),
        json!(["pdo", "garbage", null, null, null]),
        json!(["static", "getAvailableDrivers", []]),
    ]);

    m.insert("transactions".into(), with(vec![
        call("pdo", "inTransaction", json!([])),
        call("pdo", "beginTransaction", json!([])),
        call("pdo", "inTransaction", json!([])),
        call("pdo", "beginTransaction", json!([])),
        call("pdo", "exec", json!(["DELETE FROM users"])),
        call("pdo", "rollBack", json!([])),
        call("pdo", "inTransaction", json!([])),
        store("pdo", "query", json!(["SELECT COUNT(*) FROM users"]), "q"),
        call("q", "fetchColumn", json!([])),
        call("pdo", "commit", json!([])),
        call("pdo", "rollBack", json!([])),
        call("pdo", "beginTransaction", json!([])),
        call("pdo", "exec", json!(["DELETE FROM users WHERE id = 1"])),
        call("pdo", "commit", json!([])),
        store("pdo", "query", json!(["SELECT COUNT(*) FROM users"]), "q"),
        call("q", "fetchColumn", json!([])),
        call("pdo", "exec", json!(["BEGIN"])),
        call("pdo", "inTransaction", json!([])),
        call("pdo", "commit", json!([])),
    ]));

    m.insert("fetch_modes".into(), with(vec![
        call("pdo", "exec", json!(["INSERT INTO users (name, email, score, n) VALUES ('alice', 'a2@x.io', 9, 30)"])),
        store("pdo", "query", json!(["SELECT name, id, email FROM users ORDER BY id"]), "q"),
        call("q", "fetchAll", json!(["@FETCH_GROUP|FETCH_ASSOC"])),
        store("pdo", "query", json!(["SELECT name, id, email FROM users ORDER BY id"]), "q"),
        call("q", "fetchAll", json!(["@FETCH_UNIQUE|FETCH_ASSOC"])),
        store("pdo", "query", json!(["SELECT name, id FROM users ORDER BY id"]), "q"),
        call("q", "fetchAll", json!(["@FETCH_GROUP|FETCH_COLUMN"])),
        store("pdo", "query", json!(["SELECT name, id FROM users ORDER BY id"]), "q"),
        call("q", "fetchAll", json!(["@FETCH_KEY_PAIR"])),
        store("pdo", "query", json!(["SELECT id, name, email FROM users ORDER BY id"]), "q"),
        call("q", "fetchAll", json!(["@FETCH_KEY_PAIR"])),
        store("pdo", "query", json!(["SELECT id, name, email FROM users ORDER BY id"]), "q"),
        call("q", "fetchAll", json!(["@FETCH_COLUMN", 1])),
        store("pdo", "query", json!(["SELECT id, name AS x, email AS x FROM users ORDER BY id"]), "q"),
        call("q", "fetchAll", json!(["@FETCH_NAMED"])),
        store("pdo", "query", json!(["SELECT id, name AS x, email AS x FROM users ORDER BY id"]), "q"),
        call("q", "fetch", json!(["@FETCH_BOTH"])),
        store("pdo", "query", json!(["SELECT id, name FROM users ORDER BY id"]), "q"),
        call("q", "fetchAll", json!(["@FETCH_CLASS", "Row"])),
        store("pdo", "query", json!(["SELECT id, name FROM users ORDER BY id"]), "q"),
        call("q", "fetchAll", json!(["@FETCH_CLASS|FETCH_PROPS_LATE", "Row", ["arg"]])),
        store("pdo", "query", json!(["SELECT id, name FROM users ORDER BY id"]), "q"),
        call("q", "fetchObject", json!(["Row", ["x"]])),
        call("q", "fetchObject", json!([])),
        call("q", "fetchObject", json!([])),
        call("q", "fetchObject", json!([])),
        store("pdo", "query", json!(["SELECT id, n, score FROM users WHERE n IS NOT NULL ORDER BY id"]), "q"),
        call("q", "fetchAll", json!(["@FETCH_FUNC", "max"])),
        store("pdo", "query", json!(["SELECT id, name FROM users ORDER BY id"]), "q"),
        call("q", "setFetchMode", json!(["@FETCH_COLUMN", 1])),
        call("q", "fetch", json!([])),
        call("q", "fetchAll", json!([])),
        store("pdo", "query", json!(["SELECT id, name FROM users ORDER BY id"]), "q"),
        call("q", "setFetchMode", json!(["@FETCH_CLASS", "Row", ["c"]])),
        call("q", "fetch", json!([])),
        call("q", "fetchAll", json!([])),
        json!(["new", "target", "Row"]),
        store("pdo", "query", json!(["SELECT id, name FROM users ORDER BY id"]), "q"),
        call("q", "setFetchMode", json!(["@FETCH_INTO", "$target"])),
        call("q", "fetch", json!([])),
        store("pdo", "query", json!(["SELECT id, name FROM users ORDER BY id"]), "q"),
        call("q", "fetchColumn", json!([1])),
        call("q", "fetchColumn", json!([5])),
        call("q", "fetch", json!([99])),
        call("q", "fetchAll", json!(["@FETCH_ASSOC", 1])),
        call("q", "setFetchMode", json!(["@FETCH_COLUMN"])),
        call("pdo", "query", json!(["SELECT name FROM users ORDER BY id", "@FETCH_COLUMN", 0])),
        store("pdo", "query", json!(["SELECT name, id FROM users ORDER BY id", "@FETCH_KEY_PAIR"]), "q"),
        call("q", "fetchAll", json!([])),
        call("pdo", "setAttribute", json!(["@ATTR_DEFAULT_FETCH_MODE", "@FETCH_OBJ"])),
        call("pdo", "getAttribute", json!(["@ATTR_DEFAULT_FETCH_MODE"])),
        store("pdo", "query", json!(["SELECT id, name FROM users ORDER BY id LIMIT 1"]), "q"),
        call("q", "fetchAll", json!([])),
        call("pdo", "setAttribute", json!(["@ATTR_DEFAULT_FETCH_MODE", "@FETCH_CLASS"])),
    ]));

    m.insert("attributes".into(), with(vec![
        call("pdo", "getAttribute", json!(["@ATTR_DRIVER_NAME"])),
        call("pdo", "getAttribute", json!(["@ATTR_ERRMODE"])),
        call("pdo", "getAttribute", json!(["@ATTR_CASE"])),
        call("pdo", "getAttribute", json!(["@ATTR_ORACLE_NULLS"])),
        call("pdo", "getAttribute", json!(["@ATTR_STRINGIFY_FETCHES"])),
        call("pdo", "getAttribute", json!(["@ATTR_PERSISTENT"])),
        call("pdo", "getAttribute", json!(["@ATTR_STATEMENT_CLASS"])),
        call("pdo", "getAttribute", json!(["@ATTR_DEFAULT_FETCH_MODE"])),
        call("pdo", "setAttribute", json!(["@ATTR_CASE", "@CASE_UPPER"])),
        store("pdo", "query", json!(["SELECT id, Name FROM users ORDER BY id LIMIT 1"]), "q"),
        call("q", "fetch", json!(["@FETCH_ASSOC"])),
        call("pdo", "setAttribute", json!(["@ATTR_CASE", "@CASE_LOWER"])),
        store("pdo", "query", json!(["SELECT id, Name FROM users ORDER BY id LIMIT 1"]), "q"),
        call("q", "fetch", json!(["@FETCH_OBJ"])),
        call("pdo", "setAttribute", json!(["@ATTR_CASE", "@CASE_NATURAL"])),
        call("pdo", "setAttribute", json!(["@ATTR_STRINGIFY_FETCHES", true])),
        store("pdo", "query", json!(["SELECT id, score, email, 0.1 + 0.2 AS f, NULL AS z FROM users ORDER BY id"]), "q"),
        call("q", "fetchAll", json!(["@FETCH_ASSOC"])),
        call("pdo", "setAttribute", json!(["@ATTR_STRINGIFY_FETCHES", false])),
        call("pdo", "setAttribute", json!(["@ATTR_ORACLE_NULLS", "@NULL_TO_STRING"])),
        store("pdo", "query", json!(["SELECT email, '' AS e FROM users ORDER BY id"]), "q"),
        call("q", "fetchAll", json!(["@FETCH_NUM"])),
        call("pdo", "setAttribute", json!(["@ATTR_ORACLE_NULLS", "@NULL_EMPTY_STRING"])),
        store("pdo", "query", json!(["SELECT email, '' AS e FROM users ORDER BY id"]), "q"),
        call("q", "fetchAll", json!(["@FETCH_NUM"])),
        call("pdo", "setAttribute", json!(["@ATTR_ORACLE_NULLS", 9])),
        call("pdo", "setAttribute", json!(["@ATTR_CASE", 9])),
        call("pdo", "setAttribute", json!(["@ATTR_TIMEOUT", 5])),
        call("pdo", "setAttribute", json!([12345, 5])),
        call("pdo", "getAttribute", json!(["@ATTR_SERVER_INFO"])),
        call("pdo", "quote", json!(["it's \"q\""])),
        call("pdo", "quote", json!(["a\u{0}b"])),
        call("pdo", "quote", json!(["x", "@PARAM_INT"])),
    ]));

    m.insert("options".into(), vec![
        json!(["pdo", "sqlite::memory:", null, null, {"3": 0, "8": 2, "17": true, "19": 2, "11": 0, "20": false}]),
        call("pdo", "getAttribute", json!(["@ATTR_ERRMODE"])),
        store("pdo", "query", json!(["SELECT 1 AS One, 2.5 AS Two"]), "q"),
        call("q", "fetch", json!([])),
        call("pdo", "query", json!(["SELECT * FROM nope"])),
        call("pdo", "errorInfo", json!([])),
        json!(["pdo", "sqlite::memory:", null, null, {"3": 42}]),
    ]);

    m.insert("iteration".into(), with(vec![
        store("pdo", "query", json!(["SELECT id, name FROM users ORDER BY id"]), "q"),
        json!(["iter", "q"]),
        call("pdo", "setAttribute", json!(["@ATTR_DEFAULT_FETCH_MODE", "@FETCH_ASSOC"])),
        store("pdo", "query", json!(["SELECT id, name FROM users ORDER BY id"]), "q"),
        call("q", "fetch", json!([])),
        json!(["iter", "q"]),
        prepare("SELECT name FROM users WHERE id > ? ORDER BY id"),
        call("s", "execute", json!([[1]])),
        json!(["iter", "s"]),
        call("s", "execute", json!([[2]])),
        call("s", "fetchAll", json!([])),
        call("s", "closeCursor", json!([])),
        call("s", "fetch", json!([])),
        call("s", "execute", json!([[0]])),
        call("s", "fetchColumn", json!([])),
    ]));

    m.insert("meta".into(), with(vec![
        prepare("SELECT id, name, score, email, data, 1 + 1 AS calc FROM users ORDER BY id"),
        call("s", "columnCount", json!([])),
        call("s", "getColumnMeta", json!([0])),
        call("s", "execute", json!([])),
        call("s", "columnCount", json!([])),
        call("s", "getColumnMeta", json!([0])),
        call("s", "getColumnMeta", json!([1])),
        call("s", "getColumnMeta", json!([2])),
        call("s", "getColumnMeta", json!([4])),
        call("s", "getColumnMeta", json!([5])),
        call("s", "getColumnMeta", json!([9])),
        call("s", "getColumnMeta", json!([-1])),
        call("s", "errorCode", json!([])),
        prepare("SELECT 1"),
        call("s", "errorCode", json!([])),
        call("s", "errorInfo", json!([])),
        call("s", "rowCount", json!([])),
    ]));

    let file = scratch().join("file.db");
    let _ = std::fs::remove_file(&file);
    let dsn = format!("sqlite:{}", file.display());
    m.insert("file_db".into(), vec![
        json!(["pdo", dsn, null, null, null]),
        call("pdo", "exec", json!(["DROP TABLE IF EXISTS t; CREATE TABLE t (a, b); INSERT INTO t VALUES (1, 'x'); INSERT INTO t VALUES (2, 'y')"])),
        call("pdo", "exec", json!(["UPDATE t SET b = 'z'"])),
        store("pdo", "query", json!(["SELECT * FROM t"]), "q"),
        call("q", "fetchAll", json!(["@FETCH_NUM"])),
        call("pdo", "lastInsertId", json!([])),
        call("pdo", "exec", json!(["DROP TABLE t"])),
    ]);
    m
}

fn prop(target: &str, name: &str) -> Json {
    json!(["prop", target, name])
}

#[test]
fn sqlite_matches_php() {
    let Some(php) = php_binary() else {
        eprintln!("LARARUST_PHP not set; skipping");
        return;
    };
    let scenarios = sqlite_scenarios();
    let expected = run_php(&php, &scenarios, "sqlite");
    compare("sqlite", &scenarios, &expected);
}

const MYSQL_DSN: &str = "mysql:host=127.0.0.1;port=33306;dbname=test";

fn mysql_open(options: Json) -> Json {
    json!(["pdo", MYSQL_DSN, "root", "pw", options])
}

fn mysql_types_setup() -> Vec<Json> {
    vec![
        call("pdo", "exec", json!(["DROP TABLE IF EXISTS types"])),
        call("pdo", "exec", json!(["CREATE TABLE types (id INT AUTO_INCREMENT PRIMARY KEY, ti TINYINT, si SMALLINT, mi MEDIUMINT, i INT, bi BIGINT, ubi BIGINT UNSIGNED, f FLOAT, d DOUBLE, dc DECIMAL(10,2), vc VARCHAR(50), t TEXT, b BLOB, dt DATE, dtm DATETIME, dtm3 DATETIME(3), ts TIMESTAMP NULL, tm TIME, tm2 TIME(2), y YEAR, bit8 BIT(8), j JSON, e ENUM('a','b'), zf INT(5) ZEROFILL, flag TINYINT(1), ui INT UNSIGNED)"])),
        call("pdo", "exec", json!(["INSERT INTO types VALUES (NULL, -5, 300, -70000, 2147483647, -9223372036854775808, 18446744073709551615, 1.1, 0.30000000000000004, 12345.67, 'héllo', 'long text', 0x00FF41, '2024-02-29', '2024-02-29 13:14:15', '2024-02-29 13:14:15.123', '2024-01-01 00:00:00', '-838:59:59', '12:34:56.78', 2024, b'101', '{\"a\": 1}', 'b', 42, 1, 4294967295)"])),
        call("pdo", "exec", json!(["INSERT INTO types (id) VALUES (NULL)"])),
        call("pdo", "lastInsertId", json!([])),
    ]
}

fn mysql_users_setup() -> Vec<Json> {
    vec![
        call("pdo", "exec", json!(["DROP TABLE IF EXISTS users"])),
        call("pdo", "exec", json!(["CREATE TABLE users (id INT AUTO_INCREMENT PRIMARY KEY, name VARCHAR(20) NOT NULL, email VARCHAR(50) UNIQUE, score DOUBLE, n INT) ENGINE=InnoDB"])),
        prepare("INSERT INTO users (name, email, score, n) VALUES (?, ?, ?, ?)"),
        call("s", "execute", json!([["alice", "a@x.io", 1.5, 10]])),
        call("pdo", "lastInsertId", json!([])),
        call("s", "rowCount", json!([])),
        call("s", "execute", json!([["bob", "b@x.io", 2.25, 20]])),
        call("s", "execute", json!([["carol", null, null, null]])),
        call("pdo", "lastInsertId", json!([])),
    ]
}

fn mysql_variant(m: &mut BTreeMap<String, Vec<Json>>, tag: &str, options: Json) {
    let open = mysql_open(options);
    let mut steps = vec![open.clone()];
    steps.extend(mysql_types_setup());
    steps.extend(vec![
        store("pdo", "query", json!(["SELECT * FROM types ORDER BY id"]), "q"),
        call("q", "fetchAll", json!(["@FETCH_ASSOC"])),
        prepare("SELECT * FROM types WHERE id = ?"),
        call("s", "execute", json!([[1]])),
        call("s", "fetch", json!(["@FETCH_ASSOC"])),
        call("s", "rowCount", json!([])),
        call("s", "getColumnMeta", json!([0])),
        call("s", "getColumnMeta", json!([7])),
        call("s", "getColumnMeta", json!([9])),
        call("s", "getColumnMeta", json!([40])),
        store("pdo", "query", json!(["SELECT 1 AS one, 1.5 AS dec_lit, 1.5e0 AS dbl, 'x' AS s, NULL AS z, 0.1 + 0.2 AS sum_dec, CAST(1 AS UNSIGNED) AS u, -1 AS neg, 9223372036854775807 AS big, CAST('2024-01-02' AS DATE) AS d"]), "q"),
        call("q", "fetch", json!(["@FETCH_ASSOC"])),
        prepare("SELECT ? AS a, ? AS b, ? AS c, ? AS d, ? AS e, ? AS f"),
        call("s", "execute", json!([[5, 1.5, true, false, null, "x"]])),
        call("s", "fetch", json!(["@FETCH_ASSOC"])),
        call("s", "bindValue", json!([1, 5, "@PARAM_INT"])),
        call("s", "bindValue", json!([2, "7", "@PARAM_INT"])),
        call("s", "bindValue", json!([3, true, "@PARAM_BOOL"])),
        call("s", "bindValue", json!([4, 0, "@PARAM_BOOL"])),
        call("s", "bindValue", json!([5, "it's", "@PARAM_LOB"])),
        call("s", "bindValue", json!([6, "x", "@PARAM_NULL"])),
        call("s", "execute", json!([])),
        call("s", "fetch", json!(["@FETCH_ASSOC"])),
        call("s", "bindValue", json!([1, 2.5, "@PARAM_INT"])),
        call("s", "bindValue", json!([2, 1.25])),
        call("s", "bindValue", json!([3, "a\\b\"c'd\n"])),
        call("s", "bindValue", json!([4, false, "@PARAM_INT"])),
        call("s", "bindValue", json!([5, null, "@PARAM_INT"])),
        call("s", "bindValue", json!([6, 3, "@PARAM_BOOL"])),
        call("s", "execute", json!([])),
        call("s", "fetch", json!(["@FETCH_NUM"])),
        call("s", "execute", json!([[1, 2]])),
        call("s", "execute", json!([[1, 2, 3, 4, 5, 6, 7]])),
        call("s", "execute", json!([{"a": 1, "b": 2, "c": 3, "d": 4, "e": 5, "f": 6}])),
    ]);
    m.insert(format!("{tag}_types"), steps);

    let mut steps = vec![open.clone()];
    steps.extend(mysql_users_setup());
    steps.extend(vec![
        store("pdo", "query", json!(["SELECT * FROM users ORDER BY id"]), "q"),
        call("q", "fetchAll", json!([])),
        call("q", "rowCount", json!([])),
        call("pdo", "lastInsertId", json!([])),
        prepare("SELECT name, email FROM users WHERE name = :name OR email = :email ORDER BY id"),
        call("s", "execute", json!([{"name": "alice", ":email": "b@x.io"}])),
        call("s", "fetchAll", json!(["@FETCH_ASSOC"])),
        call("s", "bindValue", json!([":name", "carol"])),
        call("s", "bindValue", json!(["email", "nobody"])),
        call("s", "execute", json!([])),
        call("s", "fetchAll", json!(["@FETCH_OBJ"])),
        call("s", "bindValue", json!([":nope", 1])),
        call("s", "execute", json!([{"name": "x"}])),
        call("pdo", "prepare", json!(["SELECT :a, ?"])),
        prepare("SELECT :a AS x, :a AS y"),
        call("s", "execute", json!([{"a": 1}])),
        call("s", "fetch", json!(["@FETCH_ASSOC"])),
        prepare("UPDATE users SET score = 9 WHERE n IS NOT NULL"),
        call("s", "execute", json!([])),
        call("s", "rowCount", json!([])),
        call("s", "execute", json!([])),
        call("s", "rowCount", json!([])),
        call("pdo", "exec", json!(["DELETE FROM users WHERE name = 'bob'"])),
        call("pdo", "exec", json!(["SELECT 1"])),
        call("pdo", "exec", json!(["INSERT INTO users (name) VALUES ('dan'); INSERT INTO users (name) VALUES ('eve')"])),
        call("pdo", "lastInsertId", json!([])),
        store("pdo", "query", json!(["SELECT name, id FROM users ORDER BY id"]), "q"),
        call("q", "fetchAll", json!(["@FETCH_KEY_PAIR"])),
        store("pdo", "query", json!(["SELECT id, name FROM users ORDER BY id"]), "q"),
        call("q", "fetchAll", json!(["@FETCH_CLASS", "Row"])),
        store("pdo", "query", json!(["SELECT id, name FROM users ORDER BY id"]), "q"),
        json!(["iter", "q"]),
        call("pdo", "lastInsertId", json!([])),
        prepare("SELECT id FROM users WHERE id > ?"),
        call("s", "columnCount", json!([])),
        call("s", "execute", json!([[0]])),
        call("s", "columnCount", json!([])),
        call("s", "fetchColumn", json!([])),
        call("s", "closeCursor", json!([])),
        call("s", "fetch", json!([])),
    ]);
    m.insert(format!("{tag}_users"), steps);

    let mut steps = vec![open.clone()];
    steps.extend(mysql_users_setup());
    steps.extend(vec![
        call("pdo", "prepare", json!(["SELEC 1"])),
        call("pdo", "query", json!(["SELEC 1"])),
        call("pdo", "prepare", json!(["SELECT * FROM missing"])),
        call("pdo", "query", json!(["SELECT * FROM missing"])),
        call("pdo", "exec", json!(["INSERT INTO users (name, email) VALUES ('dup', 'a@x.io')"])),
        call("pdo", "exec", json!(["INSERT INTO users (name) VALUES (NULL)"])),
        call("pdo", "exec", json!(["INSERT INTO users (name) VALUES ('waytoolongforthiscolumn')"])),
        prepare("INSERT INTO users (name, email) VALUES (?, ?)"),
        call("s", "execute", json!([["eve", "a@x.io"]])),
        call("s", "errorCode", json!([])),
        call("s", "errorInfo", json!([])),
        call("pdo", "errorCode", json!([])),
        call("pdo", "errorInfo", json!([])),
        call("pdo", "setAttribute", json!(["@ATTR_ERRMODE", "@ERRMODE_SILENT"])),
        call("s", "execute", json!([["eve", "a@x.io"]])),
        call("s", "errorInfo", json!([])),
        call("pdo", "query", json!(["SELECT * FROM missing"])),
        call("pdo", "errorCode", json!([])),
        call("pdo", "errorInfo", json!([])),
        call("pdo", "exec", json!(["BOGUS"])),
        call("pdo", "errorInfo", json!([])),
        call("pdo", "setAttribute", json!(["@ATTR_ERRMODE", "@ERRMODE_EXCEPTION"])),
        call("pdo", "inTransaction", json!([])),
        call("pdo", "beginTransaction", json!([])),
        call("pdo", "inTransaction", json!([])),
        call("pdo", "exec", json!(["DELETE FROM users"])),
        call("pdo", "rollBack", json!([])),
        store("pdo", "query", json!(["SELECT COUNT(*) FROM users"]), "q"),
        call("q", "fetchColumn", json!([])),
        call("pdo", "beginTransaction", json!([])),
        call("pdo", "beginTransaction", json!([])),
        call("pdo", "exec", json!(["CREATE TABLE implicit_commit (a INT)"])),
        call("pdo", "inTransaction", json!([])),
        call("pdo", "commit", json!([])),
        call("pdo", "exec", json!(["DROP TABLE implicit_commit"])),
        call("pdo", "beginTransaction", json!([])),
        call("pdo", "exec", json!(["DELETE FROM users WHERE id = 1"])),
        call("pdo", "commit", json!([])),
        store("pdo", "query", json!(["SELECT COUNT(*) FROM users"]), "q"),
        call("q", "fetchColumn", json!([])),
        call("pdo", "getAttribute", json!(["@ATTR_DRIVER_NAME"])),
        call("pdo", "getAttribute", json!(["@ATTR_SERVER_VERSION"])),
        call("pdo", "getAttribute", json!(["@ATTR_CLIENT_VERSION"])),
        call("pdo", "getAttribute", json!(["@ATTR_CONNECTION_STATUS"])),
        call("pdo", "getAttribute", json!(["@ATTR_EMULATE_PREPARES"])),
        call("pdo", "getAttribute", json!(["@ATTR_AUTOCOMMIT"])),
        call("pdo", "getAttribute", json!(["@ATTR_STRINGIFY_FETCHES"])),
        call("pdo", "getAttribute", json!(["@ATTR_TIMEOUT"])),
        call("pdo", "quote", json!(["it's \"q\" \\ \n \r \u{0} \u{1a}"])),
        call("pdo", "quote", json!(["bin", "@PARAM_LOB"])),
        call("pdo", "quote", json!(["nat", "@PARAM_STR|PARAM_STR_NATL"])),
        call("pdo", "setAttribute", json!(["@ATTR_CASE", "@CASE_UPPER"])),
        store("pdo", "query", json!(["SELECT id, name FROM users ORDER BY id LIMIT 1"]), "q"),
        call("q", "fetch", json!(["@FETCH_ASSOC"])),
        call("pdo", "setAttribute", json!(["@ATTR_ORACLE_NULLS", "@NULL_TO_STRING"])),
        store("pdo", "query", json!(["SELECT email, '' AS e FROM users ORDER BY id"]), "q"),
        call("q", "fetchAll", json!(["@FETCH_NUM"])),
    ]);
    m.insert(format!("{tag}_errors"), steps);

    let mut steps = vec![open];
    steps.extend(vec![
        call("pdo", "exec", json!(["use `test`;"])),
        store("pdo", "prepare", json!(["set names 'utf8mb4' collate 'utf8mb4_unicode_ci'"]), "s"),
        call("s", "execute", json!([])),
        store("pdo", "prepare", json!(["set session sql_mode='ONLY_FULL_GROUP_BY,STRICT_TRANS_TABLES,NO_ZERO_IN_DATE,NO_ZERO_DATE,ERROR_FOR_DIVISION_BY_ZERO,NO_ENGINE_SUBSTITUTION'"]), "s"),
        call("s", "execute", json!([])),
        call("pdo", "exec", json!(["DROP TABLE IF EXISTS posts"])),
        call("pdo", "exec", json!(["CREATE TABLE posts (id BIGINT UNSIGNED AUTO_INCREMENT PRIMARY KEY, title VARCHAR(255) NOT NULL, votes INT NOT NULL DEFAULT 0, rating DECIMAL(3,1) NULL, created_at TIMESTAMP NULL)"])),
        store("pdo", "prepare", json!(["insert into `posts` (`title`, `votes`, `rating`, `created_at`) values (?, ?, ?, ?)"]), "s"),
        call("s", "bindValue", json!([1, "Hello", "@PARAM_STR"])),
        call("s", "bindValue", json!([2, 3, "@PARAM_INT"])),
        call("s", "bindValue", json!([3, "4.5", "@PARAM_STR"])),
        call("s", "bindValue", json!([4, "2024-05-06 07:08:09", "@PARAM_STR"])),
        call("s", "execute", json!([])),
        call("pdo", "lastInsertId", json!([])),
        store("pdo", "prepare", json!(["select * from `posts` where `votes` > ? limit 1"]), "s"),
        call("s", "setFetchMode", json!(["@FETCH_OBJ"])),
        call("s", "bindValue", json!([1, 0, "@PARAM_INT"])),
        call("s", "execute", json!([])),
        call("s", "fetchAll", json!([])),
        store("pdo", "prepare", json!(["update `posts` set `votes` = `votes` + 1 where `id` = ?"]), "s"),
        call("s", "bindValue", json!([1, 1, "@PARAM_INT"])),
        call("s", "execute", json!([])),
        call("s", "rowCount", json!([])),
        store("pdo", "prepare", json!(["select count(*) as aggregate from `posts`"]), "s"),
        call("s", "setFetchMode", json!(["@FETCH_OBJ"])),
        call("s", "execute", json!([])),
        call("s", "fetchAll", json!([])),
    ]);
    m.insert(format!("{tag}_laravel"), steps);
}

fn mysql_scenarios() -> BTreeMap<String, Vec<Json>> {
    let mut m = BTreeMap::new();
    mysql_variant(&mut m, "emulated", json!(null));
    mysql_variant(&mut m, "native", json!({"20": false}));
    mysql_variant(&mut m, "stringify", json!({"17": true}));
    mysql_variant(&mut m, "native_stringify", json!({"20": false, "17": true}));
    let big = "xy".repeat(40_000);
    for (tag, options) in [("emulated", json!(null)), ("native", json!({"20": false}))] {
        m.insert(format!("{tag}_large"), vec![
            mysql_open(options),
            store("pdo", "query", json!(["SELECT REPEAT('ab', 40000) AS r, REPEAT('c', 300) AS m, LENGTH(REPEAT('d', 17000000)) AS l"]), "q"),
            call("q", "fetch", json!(["@FETCH_NUM"])),
            prepare("SELECT LENGTH(?) AS n, ? = REPEAT('xy', 40000) AS same, ? AS echo"),
            call("s", "execute", json!([[big, big, "z".repeat(300)]])),
            call("s", "fetch", json!(["@FETCH_ASSOC"])),
        ]);
    }
    m.insert("connect".into(), vec![
        json!(["pdo", MYSQL_DSN, "root", "wrong", null]),
        json!(["pdo", "mysql:host=127.0.0.1;port=33306;dbname=nope", "root", "pw", null]),
        json!(["pdo", "mysql:host=127.0.0.1;port=1;dbname=test", "root", "pw", null]),
        json!(["pdo", "mysql:host=127.0.0.1;port=33306;dbname=test;charset=utf8mb4", "root", "pw", {"1002": "SET @x = 5"}]),
        store("pdo", "query", json!(["SELECT @x, @@character_set_client, @@collation_connection"]), "q"),
        call("q", "fetch", json!(["@FETCH_NUM"])),
        json!(["pdo", "mysql:host=127.0.0.1;port=33306;dbname=test;user=root;password=pw", null, null, null]),
        call("pdo", "getAttribute", json!(["@ATTR_DRIVER_NAME"])),
    ]);
    m
}

struct Container;

impl Drop for Container {
    fn drop(&mut self) {
        let _ = Command::new("docker").args(["stop", "lararust-pdo-mysql"]).output();
    }
}

fn start_mariadb() -> Option<Container> {
    let ok = Command::new("docker").arg("info").output().is_ok_and(|o| o.status.success());
    if !ok {
        return None;
    }
    let _ = Command::new("docker").args(["rm", "-f", "lararust-pdo-mysql"]).output();
    let started = Command::new("docker")
        .args([
            "run", "-d", "--rm", "--name", "lararust-pdo-mysql", "-e", "MARIADB_ROOT_PASSWORD=pw", "-e", "MARIADB_DATABASE=test",
            "-p", "127.0.0.1:33306:3306", "mariadb:11",
        ])
        .output()
        .ok()?;
    assert!(started.status.success(), "docker run failed: {}", String::from_utf8_lossy(&started.stderr));
    let container = Container;
    php_pdo::register();
    for _ in 0..120 {
        let args = vec![Value::from(MYSQL_DSN), Value::from("root"), Value::from("pw")];
        if block_on(php_rt::class::instantiate("PDO", args)).is_ok() {
            return Some(container);
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    panic!("mariadb did not become ready");
}

#[test]
fn mysql_matches_php() {
    let Some(php) = php_binary() else {
        eprintln!("LARARUST_PHP not set; skipping");
        return;
    };
    let Some(_container) = start_mariadb() else {
        eprintln!("docker unavailable; skipping mysql");
        return;
    };
    let scenarios = mysql_scenarios();
    let expected = run_php(&php, &scenarios, "mysql");
    compare("mysql", &scenarios, &expected);
}

