use std::sync::Arc;

use php_rt::builtins::{dispatch, dispatch_matches, dispatch_ref, var_export_float};
use php_rt::{Array, Key, Result, Value};

pub struct Case {
    pub label: String,
    pub php: String,
    pub rust: Box<dyn Fn() -> Result<Value>>,
}

struct Callback {
    name: &'static str,
    php: &'static str,
    rust: fn() -> Value,
}

fn callbacks() -> Vec<Callback> {
    vec![
        Callback { name: "@double", php: "fn($x)=>$x*2", rust: || Value::sync_closure(|a| a[0].mul(&Value::Int(2))) },
        Callback { name: "@odd", php: "fn($x)=>$x%2==1", rust: || Value::sync_closure(|a| Ok(Value::Bool(a[0].rem(&Value::Int(2))?.to_int() == 1))) },
        Callback { name: "@upper", php: "fn($x)=>strtoupper($x)", rust: || Value::sync_closure(|a| Ok(Value::Str(a[0].to_php_string().to_ascii_uppercase()))) },
        Callback { name: "@cmp", php: "fn($a,$b)=>$a<=>$b", rust: || Value::sync_closure(|a| Ok(Value::Int(a[0].spaceship(&a[1])))) },
        Callback { name: "@rcmp", php: "fn($a,$b)=>$b<=>$a", rust: || Value::sync_closure(|a| Ok(Value::Int(a[1].spaceship(&a[0])))) },
        Callback { name: "@gt", php: "fn($a,$b)=>$a>$b", rust: || Value::sync_closure(|a| Ok(Value::Bool(a[0].gt(&a[1])))) },
        Callback { name: "@lencmp", php: "fn($a,$b)=>strlen($a)<=>strlen($b)", rust: || Value::sync_closure(|a| Ok(Value::Int((a[0].to_php_string().len() as i64 - a[1].to_php_string().len() as i64).signum()))) },
        Callback { name: "@add", php: "fn($c,$x)=>$c+$x", rust: || Value::sync_closure(|a| a[0].add(&a[1])) },
        Callback { name: "@concat", php: "fn($c,$x)=>$c.$x", rust: || Value::sync_closure(|a| a[0].concat(&a[1])) },
        Callback { name: "@pair", php: "fn($a,$b)=>$a.'-'.$b", rust: || Value::sync_closure(|a| a[0].concat(&Value::Str("-".into()))?.concat(&a[1])) },
        Callback { name: "@idx_gt", php: "fn($v,$k)=>$v>$k", rust: || Value::sync_closure(|a| Ok(Value::Bool(a[0].gt(&a[1])))) },
        Callback { name: "@key_not_a", php: "fn($k)=>$k!=='a'", rust: || Value::sync_closure(|a| Ok(Value::Bool(a[0].to_php_string() != "a"))) },
        Callback { name: "@first_upper", php: "fn($m)=>strtoupper($m[0])", rust: || Value::sync_closure(|a| Ok(Value::Str(a[0].index(0).to_php_string().to_ascii_uppercase()))) },
        Callback { name: "@bracket", php: "fn($m)=>'['.$m[1].']'", rust: || Value::sync_closure(|a| Ok(Value::Str(format!("[{}]", a[0].index(1).to_php_string())))) },
        Callback { name: "@count_groups", php: "fn($m)=>count($m)", rust: || Value::sync_closure(|a| Ok(Value::Int(a[0].to_array().len() as i64))) },
        Callback { name: "@throws", php: "function(){ throw new Exception('boom'); }", rust: || Value::sync_closure(|_| Err(php_rt::Error::exception("boom"))) },
        Callback { name: "@sum_all", php: "fn(...$a)=>array_sum($a)", rust: || Value::sync_closure(|a| a.iter().try_fold(Value::Int(0), |t, v| t.add(v))) },
        Callback { name: "@double_first", php: "fn($m)=>$m[0]*2", rust: || Value::sync_closure(|a| a[0].index(0).mul(&Value::Int(2))) },
        Callback {
            name: "@bump",
            php: "function(&$v,$k){ if (is_int($v)) { $v++; } }",
            rust: || {
                Value::closure_ref(|args| async move {
                    let mut out = args.clone();
                    if let Some(Value::Int(n)) = out.first().cloned() {
                        out[0] = Value::Int(n + 1);
                    }
                    Ok((Value::Null, out))
                })
            },
        },
        Callback { name: "@ident", php: "fn($x)=>$x", rust: || Value::sync_closure(|a| Ok(a[0].clone())) },
    ]
}

struct Literal<'a> {
    chars: Vec<char>,
    at: usize,
    callbacks: &'a [Callback],
}

impl Literal<'_> {
    fn skip(&mut self) {
        while self.at < self.chars.len() && self.chars[self.at].is_whitespace() {
            self.at += 1;
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        self.skip();
        if self.peek() == Some(c) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn starts_with(&self, text: &str) -> bool {
        text.chars().enumerate().all(|(i, c)| self.chars.get(self.at + i) == Some(&c))
    }

    fn minus_operator(&mut self) -> bool {
        self.skip();
        self.peek() == Some('-') && self.chars.get(self.at + 1).is_some_and(|c| c.is_whitespace())
    }

    fn expression(&mut self) -> Value {
        let mut value = self.term();
        loop {
            if self.eat('|') {
                value = Value::Int(value.to_int() | self.term().to_int());
            } else if self.minus_operator() {
                self.at += 1;
                value = value.sub(&self.term()).unwrap_or_default();
            } else if self.eat('+') {
                value = value.add(&self.term()).unwrap_or_default();
            } else {
                return value;
            }
        }
    }

    fn list(&mut self, close: char) -> Value {
        let mut array = Array::new();
        loop {
            self.skip();
            if self.eat(close) {
                break;
            }
            let first = self.expression();
            self.skip();
            if self.starts_with("=>") {
                self.at += 2;
                let value = self.expression();
                array.insert(first, value);
            } else {
                array.push(first);
            }
            self.skip();
            self.eat(',');
        }
        Value::Array(Arc::new(array))
    }

    fn quoted(&mut self, quote: char) -> Value {
        self.at += 1;
        let mut out = String::new();
        while let Some(c) = self.peek() {
            self.at += 1;
            if c == quote {
                break;
            }
            if c != '\\' {
                out.push(c);
                continue;
            }
            let escaped = self.peek().unwrap_or('\\');
            self.at += 1;
            match (quote, escaped) {
                ('"', 'n') => out.push('\n'),
                ('"', 't') => out.push('\t'),
                ('"', 'r') => out.push('\r'),
                ('"', '0') => out.push('\0'),
                ('"', 'v') => out.push('\x0b'),
                ('"', 'e') => out.push('\x1b'),
                ('"', '$') => out.push('$'),
                ('"', '"') | (_, '\\') | ('\'', '\'') => out.push(escaped),
                ('"', 'x') => {
                    let hex: String = self.chars[self.at..self.at + 2].iter().collect();
                    let byte = u32::from_str_radix(&hex, 16).unwrap_or(63);
                    if byte >= 0x80 {
                        out.push_str(&php_rt::bytes::from_bytes(&[byte as u8]));
                    } else {
                        out.push(char::from_u32(byte).unwrap_or('?'));
                    }
                    self.at += 2;
                }
                ('"', 'u') => {
                    self.at += 1;
                    let end = self.chars[self.at..].iter().position(|c| *c == '}').unwrap_or(0);
                    let hex: String = self.chars[self.at..self.at + end].iter().collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).unwrap_or(63)).unwrap_or('?'));
                    self.at += end + 1;
                }
                (_, other) => {
                    out.push('\\');
                    out.push(other);
                }
            }
        }
        Value::Str(out)
    }

    fn term(&mut self) -> Value {
        self.skip();
        let Some(c) = self.peek() else { return Value::Null };
        if c == '[' {
            self.at += 1;
            return self.list(']');
        }
        if c == '\'' || c == '"' {
            return self.quoted(c);
        }
        if c == '@' {
            let rest: String = self.chars[self.at..].iter().take_while(|c| c.is_alphanumeric() || **c == '@' || **c == '_').collect();
            self.at += rest.chars().count();
            let callback = self.callbacks.iter().find(|cb| cb.name == rest).unwrap_or_else(|| panic!("unknown callback {rest}"));
            return (callback.rust)();
        }
        let word: String = self.chars[self.at..]
            .iter()
            .take_while(|c| c.is_alphanumeric() || matches!(**c, '_' | '.' | '-' | '+'))
            .collect();
        self.at += word.chars().count();
        word_value(&word)
    }
}

fn constant(word: &str) -> Option<Value> {
    Some(match word {
        "null" | "NULL" => Value::Null,
        "true" | "TRUE" => Value::Bool(true),
        "false" | "FALSE" => Value::Bool(false),
        "PHP_INT_MAX" => Value::Int(i64::MAX),
        "PHP_INT_MIN" => Value::Int(i64::MIN),
        "INF" => Value::Float(f64::INFINITY),
        "-INF" => Value::Float(f64::NEG_INFINITY),
        "NAN" => Value::Float(f64::NAN),
        "JSON_PRETTY_PRINT" => Value::Int(128),
        "JSON_UNESCAPED_SLASHES" => Value::Int(64),
        "JSON_UNESCAPED_UNICODE" => Value::Int(256),
        "JSON_THROW_ON_ERROR" => Value::Int(4_194_304),
        "JSON_PRESERVE_ZERO_FRACTION" => Value::Int(1024),
        "JSON_FORCE_OBJECT" => Value::Int(16),
        "JSON_NUMERIC_CHECK" => Value::Int(32),
        "JSON_HEX_TAG" => Value::Int(1),
        "JSON_HEX_AMP" => Value::Int(2),
        "JSON_HEX_APOS" => Value::Int(4),
        "JSON_HEX_QUOT" => Value::Int(8),
        "JSON_OBJECT_AS_ARRAY" => Value::Int(1),
        "JSON_BIGINT_AS_STRING" => Value::Int(2),
        "ARRAY_FILTER_USE_KEY" => Value::Int(2),
        "ARRAY_FILTER_USE_BOTH" => Value::Int(1),
        "SORT_REGULAR" => Value::Int(0),
        "SORT_NUMERIC" => Value::Int(1),
        "SORT_STRING" => Value::Int(2),
        "SORT_FLAG_CASE" => Value::Int(8),
        "SORT_NATURAL" => Value::Int(6),
        "STR_PAD_LEFT" => Value::Int(0),
        "STR_PAD_RIGHT" => Value::Int(1),
        "STR_PAD_BOTH" => Value::Int(2),
        "ENT_QUOTES" => Value::Int(3),
        "ENT_COMPAT" => Value::Int(2),
        "ENT_NOQUOTES" => Value::Int(0),
        "ENT_HTML5" => Value::Int(48),
        "ENT_SUBSTITUTE" => Value::Int(8),
        "PREG_OFFSET_CAPTURE" => Value::Int(256),
        "PREG_UNMATCHED_AS_NULL" => Value::Int(512),
        "PREG_SET_ORDER" => Value::Int(2),
        "PREG_PATTERN_ORDER" => Value::Int(1),
        "PREG_SPLIT_NO_EMPTY" => Value::Int(1),
        "PREG_SPLIT_DELIM_CAPTURE" => Value::Int(2),
        "PREG_SPLIT_OFFSET_CAPTURE" => Value::Int(4),
        "PHP_ROUND_HALF_UP" => Value::Int(1),
        "PHP_ROUND_HALF_DOWN" => Value::Int(2),
        "PHP_ROUND_HALF_EVEN" => Value::Int(3),
        "PHP_ROUND_HALF_ODD" => Value::Int(4),
        "COUNT_RECURSIVE" => Value::Int(1),
        "M_PI" => Value::Float(std::f64::consts::PI),
        "PHP_QUERY_RFC3986" => Value::Int(2),
        "PHP_QUERY_RFC1738" => Value::Int(1),
        _ => return None,
    })
}

fn word_value(word: &str) -> Value {
    if let Some(value) = constant(word) {
        return value;
    }
    if let Ok(i) = word.parse::<i64>() {
        return Value::Int(i);
    }
    if let Some(code) = php_rt::constant(word) {
        return Value::Int(code);
    }
    match word.parse::<f64>() {
        Ok(f) => Value::Float(f),
        Err(_) => panic!("cannot parse literal word {word}"),
    }
}

pub fn parse_args(source: &str) -> Vec<Value> {
    let callbacks = callbacks();
    let mut literal = Literal { chars: format!("{source}]").chars().collect(), at: 0, callbacks: &callbacks };
    literal.list(']').to_array().values().cloned().collect()
}

pub fn php_source(source: &str) -> String {
    let mut out = source.to_owned();
    let mut all = callbacks();
    all.sort_by_key(|c| std::cmp::Reverse(c.name.len()));
    for callback in all {
        out = out.replace(callback.name, &format!("({})", callback.php));
    }
    out
}

pub fn call(name: &'static str, args: &str) -> Case {
    let parsed = args.to_owned();
    Case {
        label: format!("{name}({args})"),
        php: format!("{name}({})", php_source(args)),
        rust: Box::new(move || futures::executor::block_on(dispatch(name, parse_args(&parsed)))),
    }
}

pub fn by_ref(name: &'static str, target: &str, rest: &str) -> Case {
    let (target_src, rest_src) = (target.to_owned(), rest.to_owned());
    let joined = if rest.is_empty() { String::new() } else { format!(", {}", php_source(rest)) };
    Case {
        label: format!("{name}(&{target}{}{rest})", if rest.is_empty() { "" } else { ", " }),
        php: format!("(function(){{ $t = {}; $r = {name}($t{joined}); return [$r, $t]; }})()", php_source(target)),
        rust: Box::new(move || {
            let mut value = parse_args(&target_src).remove(0);
            let result = futures::executor::block_on(dispatch_ref(name, &mut value, &parse_args(&rest_src)))?;
            Ok(Value::from(vec![result, value]))
        }),
    }
}

pub fn matches(name: &'static str, pattern: &str, subject: &str, extra: &str) -> Case {
    let (pattern_src, subject_src, extra_src) = (pattern.to_owned(), subject.to_owned(), extra.to_owned());
    let joined = if extra.is_empty() { String::new() } else { format!(", {extra}") };
    Case {
        label: format!("{name}({pattern}, {subject}{joined})"),
        php: format!("(function(){{ $r = {name}({pattern}, {subject}, $m{joined}); return [$r, $m]; }})()"),
        rust: Box::new(move || {
            let mut args = parse_args(&format!("{pattern_src}, {subject_src}"));
            args.extend(parse_args(&extra_src));
            let mut found = Value::Null;
            let result = dispatch_matches(name, &args, Some(&mut found))?;
            Ok(Value::from(vec![result, found]))
        }),
    }
}

pub fn show(value: &Value) -> String {
    match value {
        Value::Null => "N".into(),
        Value::Bool(b) => if *b { "T" } else { "F" }.into(),
        Value::Int(i) => format!("i{i}"),
        Value::Float(f) => format!("f{}", var_export_float(*f)),
        Value::Str(s) => {
            let raw = php_rt::bytes::to_bytes(s);
            match std::str::from_utf8(&raw) {
                Ok(valid) => format!("s{}:{valid}", raw.len()),
                Err(_) => format!("s{}:HEX:{}", raw.len(), raw.iter().map(|b| format!("{b:02x}")).collect::<String>()),
            }
        }
        Value::Array(a) => {
            let body: String = a.iter().map(|(k, v)| format!("{}=>{};", show_key(k), show(v))).collect();
            format!("a{}{{{body}}}", a.len())
        }
        Value::Object(o) => {
            let props = o.to_array().map(|v| v.to_array()).unwrap_or_default();
            let body: String = props.iter().map(|(k, v)| format!("{}=>{};", show_key(k), show(v))).collect();
            format!("o{}{{{body}}}", o.class())
        }
    }
}

fn show_key(key: &Key) -> String {
    show(&key.to_value())
}

pub fn show_result(result: Result<Value>) -> String {
    match result {
        Ok(v) => show(&v),
        Err(e) => format!("E:{}:{}", e.class(), e.message()),
    }
}

const PHP_PRELUDE: &str = r#"<?php error_reporting(0);
function S($v){ if(is_null($v))return 'N'; if(is_bool($v))return $v?'T':'F'; if(is_int($v))return 'i'.$v; if(is_float($v))return 'f'.var_export($v,true); if(is_string($v))return 's'.strlen($v).':'.(mb_check_encoding($v,'UTF-8')?$v:'HEX:'.bin2hex($v)); if(is_array($v)){$o='a'.count($v).'{';foreach($v as $k=>$x)$o.=S($k).'=>'.S($x).';';return $o.'}';} $o='o'.get_class($v).'{';foreach((array)$v as $k=>$x)$o.=S($k).'=>'.S($x).';';return $o.'}'; }
function D($f){ try { return S($f()); } catch (\Throwable $e) { return 'E:'.get_class($e).':'.$e->getMessage(); } }
$out=[];
"#;

pub fn php_binary() -> Option<String> {
    std::env::var("LARARUST_PHP").ok()
}

fn run_php(cases: &[Case], tag: &str) -> Vec<String> {
    let mut script = String::from(PHP_PRELUDE);
    for case in cases {
        script.push_str(&format!("$out[]=D(function(){{ return {}; }});\n", case.php));
    }
    script.push_str("echo json_encode($out, JSON_INVALID_UTF8_SUBSTITUTE|JSON_PARTIAL_OUTPUT_ON_ERROR);\n");
    let path = std::env::temp_dir().join(format!("php-rt-builtins-{tag}-{}.php", std::process::id()));
    std::fs::write(&path, script).unwrap();
    let output = std::process::Command::new(php_binary().unwrap()).arg(&path).output().unwrap();
    let _ = std::fs::remove_file(&path);
    let text = String::from_utf8_lossy(&output.stdout);
    let errors = String::from_utf8_lossy(&output.stderr);
    serde_json::from_str(text.trim()).unwrap_or_else(|e| panic!("php output for {tag}: {e}: {text} {errors}"))
}

pub fn compare(tag: &str, cases: Vec<Case>) {
    if php_binary().is_none() {
        eprintln!("LARARUST_PHP not set; skipping {tag}");
        return;
    }
    let expected = run_php(&cases, tag);
    assert_eq!(expected.len(), cases.len(), "php produced {} results for {} cases", expected.len(), cases.len());
    let mut failures = Vec::new();
    for (case, php) in cases.iter().zip(&expected) {
        let rust = show_result((case.rust)());
        if &rust != php {
            failures.push(format!("{}\n    php:  {php}\n    rust: {rust}", case.label));
        }
    }
    eprintln!("{tag}: {} cases, {} differ", cases.len(), failures.len());
    assert!(failures.is_empty(), "{} of {} {tag} cases differ:\n{}", failures.len(), cases.len(), failures.join("\n"));
}
