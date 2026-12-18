use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use php_rt::builtins::{dispatch, var_export_float};
use php_rt::class::{class_constant, instantiate};
use php_rt::{Array, Iter, Result, Value};

pub struct Case {
    pub label: String,
    pub tree: Vec<(&'static str, &'static str)>,
    pub lines: Vec<String>,
}

pub fn case(label: &str, tree: &[(&'static str, &'static str)], lines: &[&str]) -> Case {
    Case { label: label.to_owned(), tree: tree.to_vec(), lines: lines.iter().map(|l| (*l).to_owned()).collect() }
}

pub fn one(tree: &[(&'static str, &'static str)], line: &str) -> Case {
    case(line, tree, &[line])
}

pub static SERIAL: Mutex<()> = Mutex::new(());

fn build_tree(root: &Path, tree: &[(&str, &str)]) {
    std::fs::create_dir_all(root).unwrap();
    for (path, content) in tree {
        if let Some(target) = path.split_once("->") {
            let link = root.join(target.0);
            if let Some(parent) = link.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::os::unix::fs::symlink(target.1, link).unwrap();
        } else if let Some(dir) = path.strip_suffix('/') {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        } else {
            let file = root.join(path);
            if let Some(parent) = file.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(file, content).unwrap();
        }
    }
}

struct Parser<'a> {
    chars: Vec<char>,
    at: usize,
    vars: &'a mut HashMap<String, Value>,
    root: &'a str,
}

fn block<F: std::future::Future>(f: F) -> F::Output {
    futures::executor::block_on(f)
}

pub fn callback(name: &str) -> Value {
    match name {
        "only_txt" => Value::closure(|args| async move {
            let current = args[0].call("getFilename", vec![]).await?.to_php_string();
            Ok(Value::Bool(current.ends_with(".txt")))
        }),
        "not_txt" => Value::closure(|args| async move {
            let current = args[0].call("getFilename", vec![]).await?.to_php_string();
            Ok(Value::Bool(!current.ends_with(".txt")))
        }),
        "is_dir_cb" => Value::closure(|args| async move { args[0].call("isDir", vec![]).await }),
        "not_skip" => Value::closure(|args| async move {
            let current = args[0].call("getFilename", vec![]).await?.to_php_string();
            Ok(Value::Bool(current != "skip"))
        }),
        "key_not_b" => Value::closure(|args| async move { Ok(Value::Bool(args[1].to_php_string() != "b")) }),
        "even" => Value::closure(|args| async move { Ok(Value::Bool(args[0].to_int() % 2 == 0)) }),
        other => panic!("unknown callback {other}"),
    }
}

pub fn callback_php(name: &str) -> &'static str {
    match name {
        "only_txt" => "fn($c)=>str_ends_with($c->getFilename(),'.txt')",
        "not_txt" => "fn($c)=>!str_ends_with($c->getFilename(),'.txt')",
        "is_dir_cb" => "fn($c)=>$c->isDir()",
        "not_skip" => "fn($c)=>$c->getFilename()!=='skip'",
        "key_not_b" => "fn($c,$k)=>$k!=='b'",
        "even" => "fn($c)=>$c%2==0",
        other => panic!("unknown callback {other}"),
    }
}

impl Parser<'_> {
    fn skip(&mut self) {
        while self.at < self.chars.len() && self.chars[self.at].is_whitespace() {
            self.at += 1;
        }
    }

    fn peek(&mut self) -> Option<char> {
        self.skip();
        self.chars.get(self.at).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn starts(&mut self, text: &str) -> bool {
        self.skip();
        text.chars().enumerate().all(|(i, c)| self.chars.get(self.at + i) == Some(&c))
    }

    fn ident(&mut self) -> String {
        self.skip();
        let start = self.at;
        while self.at < self.chars.len() && (self.chars[self.at].is_alphanumeric() || matches!(self.chars[self.at], '_' | '\\')) {
            self.at += 1;
        }
        self.chars[start..self.at].iter().collect()
    }

    fn expr(&mut self) -> Result<Value> {
        let left = self.bitor()?;
        if self.starts("===") {
            self.at += 3;
            let right = self.bitor()?;
            return Ok(Value::Bool(left.strict_eq(&right)));
        }
        if self.starts("!==") {
            self.at += 3;
            let right = self.bitor()?;
            return Ok(Value::Bool(!left.strict_eq(&right)));
        }
        if self.starts("!=") {
            self.at += 2;
            let right = self.bitor()?;
            return Ok(Value::Bool(!left.loose_eq(&right)));
        }
        if self.starts("==") {
            self.at += 2;
            let right = self.bitor()?;
            return Ok(Value::Bool(left.loose_eq(&right)));
        }
        if self.starts("instanceof") {
            self.at += 10;
            let class = self.ident();
            return Ok(Value::Bool(matches!(&left, Value::Object(o) if o.instance_of(&class))));
        }
        Ok(left)
    }

    fn bitor(&mut self) -> Result<Value> {
        let mut value = self.concat()?;
        while matches!(self.peek(), Some('|' | '&')) {
            let op = self.chars[self.at];
            self.at += 1;
            let rhs = self.concat()?;
            value = Value::Int(if op == '|' { value.to_int() | rhs.to_int() } else { value.to_int() & rhs.to_int() });
        }
        Ok(value)
    }

    fn concat(&mut self) -> Result<Value> {
        let mut value = self.unary()?;
        while self.peek() == Some('.') {
            self.at += 1;
            let rhs = self.unary()?;
            value = Value::Str(format!("{}{}", value.to_php_string(), rhs.to_php_string()));
        }
        Ok(value)
    }

    fn unary(&mut self) -> Result<Value> {
        if self.peek() == Some('-') {
            self.at += 1;
            let v = self.unary()?;
            return Ok(match v {
                Value::Float(f) => Value::Float(-f),
                other => Value::Int(-other.to_int()),
            });
        }
        if self.peek() == Some('!') {
            self.at += 1;
            let v = self.unary()?;
            return Ok(Value::Bool(!v.truthy()));
        }
        self.postfix()
    }

    fn args(&mut self) -> Result<Vec<Value>> {
        let mut out = Vec::new();
        loop {
            if self.eat(')') {
                return Ok(out);
            }
            out.push(self.expr()?);
            self.eat(',');
        }
    }

    fn postfix(&mut self) -> Result<Value> {
        self.skip();
        let missing = if self.chars.get(self.at) == Some(&'$') {
            let name: String = self.chars[self.at + 1..].iter().take_while(|c| c.is_alphanumeric() || **c == '_').collect();
            (!self.vars.contains_key(&name)).then_some(name)
        } else {
            None
        };
        let mut value = self.primary()?;
        loop {
            if self.peek() == Some('[') {
                self.at += 1;
                let key = self.expr()?;
                assert!(self.eat(']'));
                value = match &value {
                    Value::Object(o) if o.instance_of("ArrayAccess") => block(value.call("offsetGet", vec![key]))?,
                    _ => value.index(key),
                };
            } else if self.starts("->") {
                self.at += 2;
                let name = self.ident();
                if let (Some(var), Value::Null) = (&missing, &value) {
                    return Err(php_rt::Error::of("ErrorException", format!("Undefined variable ${var}")));
                }
                if self.eat('(') {
                    let args = self.args()?;
                    value = block(value.call(&name, args))?;
                } else {
                    value = value.prop(&name);
                }
            } else {
                return Ok(value);
            }
        }
    }

    fn quoted(&mut self, quote: char) -> Value {
        self.at += 1;
        let mut out = String::new();
        while self.at < self.chars.len() {
            let c = self.chars[self.at];
            self.at += 1;
            if c == quote {
                break;
            }
            if c != '\\' {
                out.push(c);
                continue;
            }
            let n = self.chars[self.at];
            self.at += 1;
            match (quote, n) {
                ('"', 'n') => out.push('\n'),
                ('"', 't') => out.push('\t'),
                ('"', 'r') => out.push('\r'),
                ('"', '0') => out.push('\0'),
                ('"', '"') | (_, '\\') | ('\'', '\'') => out.push(n),
                (_, other) => {
                    out.push('\\');
                    out.push(other);
                }
            }
        }
        let text: String = out;
        if text == "@" {
            Value::Str(self.root.to_owned())
        } else if let Some(rest) = text.strip_prefix("@/") {
            Value::Str(format!("{}/{rest}", self.root))
        } else {
            Value::Str(text)
        }
    }

    fn primary(&mut self) -> Result<Value> {
        let Some(c) = self.peek() else { return Ok(Value::Null) };
        match c {
            '\'' | '"' => Ok(self.quoted(c)),
            '(' => {
                self.at += 1;
                let v = self.expr()?;
                assert!(self.eat(')'));
                Ok(v)
            }
            '[' => {
                self.at += 1;
                let mut array = Array::new();
                loop {
                    if self.eat(']') {
                        break;
                    }
                    let first = self.expr()?;
                    if self.starts("=>") {
                        self.at += 2;
                        let v = self.expr()?;
                        array.insert(first, v);
                    } else {
                        array.push(first);
                    }
                    self.eat(',');
                }
                Ok(Value::from(array))
            }
            '$' => {
                self.at += 1;
                let name = self.ident();
                self.vars.get(&name).cloned().ok_or_else(|| php_rt::Error::of("ErrorException", format!("Undefined variable ${name}")))
            }
            '@' => {
                self.at += 1;
                let name = self.ident();
                Ok(callback(&name))
            }
            c if c.is_ascii_digit() => {
                let start = self.at;
                while self.at < self.chars.len() && (self.chars[self.at].is_ascii_alphanumeric() || self.chars[self.at] == '.') {
                    self.at += 1;
                }
                let text: String = self.chars[start..self.at].iter().collect();
                if let Some(hex) = text.strip_prefix("0x") {
                    return Ok(Value::Int(i64::from_str_radix(hex, 16).unwrap()));
                }
                if text.len() > 1 && text.starts_with('0') && text.chars().all(|c| c.is_ascii_digit()) {
                    return Ok(Value::Int(i64::from_str_radix(&text, 8).unwrap()));
                }
                Ok(match text.parse::<i64>() {
                    Ok(i) => Value::Int(i),
                    Err(_) => Value::Float(text.parse().unwrap()),
                })
            }
            _ => {
                let name = self.ident();
                assert!(!name.is_empty(), "cannot parse at {}", self.chars[self.at..].iter().collect::<String>());
                match name.as_str() {
                    "true" => return Ok(Value::Bool(true)),
                    "false" => return Ok(Value::Bool(false)),
                    "null" => return Ok(Value::Null),
                    "PHP_INT_MAX" => return Ok(Value::Int(i64::MAX)),
                    "PHP_EOL" => return Ok(Value::from("\n")),
                    "new" => {
                        let class = self.ident();
                        let args = if self.eat('(') { self.args()? } else { Vec::new() };
                        return block(instantiate(&class, args));
                    }
                    _ => {}
                }
                if self.starts("::") {
                    self.at += 2;
                    let constant = self.ident();
                    return Ok(block(class_constant(&name, &constant))?
                        .unwrap_or_else(|| panic!("no constant {name}::{constant}")));
                }
                if self.eat('(') {
                    let args = self.args()?;
                    return self.call(&name, args);
                }
                Ok(Value::Int(php_rt::constant(&name).unwrap_or_else(|| panic!("unknown constant {name}"))))
            }
        }
    }

    fn call(&mut self, name: &str, args: Vec<Value>) -> Result<Value> {
        match name {
            "RDIR" => {
                let mut names = Vec::new();
                loop {
                    let entry = block(dispatch("readdir", vec![args[0].clone()]))?;
                    if matches!(entry, Value::Bool(false)) {
                        break;
                    }
                    names.push(entry.to_php_string());
                }
                names.sort();
                Ok(Value::from(names))
            }
            "OUT" => Ok(Value::Str(php_rt::sapi::take_output())),
            "OUTN" => {
                let text = php_rt::sapi::take_output();
                let mut out = String::new();
                let mut chars = text.chars().peekable();
                while let Some(c) = chars.next() {
                    out.push(c);
                    if c == '#' && chars.peek().is_some_and(char::is_ascii_digit) {
                        while chars.peek().is_some_and(char::is_ascii_digit) {
                            chars.next();
                        }
                        out.push('N');
                    }
                }
                Ok(Value::Str(out))
            }
            "ITER" | "ITERS" | "ITERV" => {
                let mut items = Vec::new();
                let mut iter = Iter::new(args[0].clone());
                while let Some((k, v)) = block(iter.next())? {
                    items.push(if name == "ITERV" { show(&v, self.root) } else { format!("{}=>{}", show(&k, self.root), show(&v, self.root)) });
                    if items.len() > 5000 {
                        break;
                    }
                }
                if name == "ITERS" {
                    items.sort();
                }
                Ok(Value::from(items))
            }
            _ => block(dispatch(name, args)),
        }
    }
}

pub fn show(value: &Value, root: &str) -> String {
    match value {
        Value::Null => "N".into(),
        Value::Bool(b) => if *b { "T" } else { "F" }.into(),
        Value::Int(i) => format!("i{i}"),
        Value::Float(f) => format!("f{}", var_export_float(*f)),
        Value::Str(s) => {
            let s = s.replace(root, "<R>");
            format!("s{}:{s}", s.len())
        }
        Value::Array(a) => {
            let body: String = a.iter().map(|(k, v)| format!("{}=>{};", show(&k.to_value(), root), show(v, root))).collect();
            format!("a{}{{{body}}}", a.len())
        }
        Value::Object(o) => {
            if o.class() == "__StreamResource" {
                return format!("res:{}", if php_rt::builtins::is_resource(&[value.clone()]).unwrap().truthy() { "stream" } else { "Unknown" });
            }
            if o.instance_of("SplFileInfo") {
                let path = block(value.call("getPathname", vec![])).map(|v| v.to_php_string()).unwrap_or_default();
                return format!("o:{}:{}", o.class(), path.replace(root, "<R>"));
            }
            format!("o:{}", o.class())
        }
    }
}

pub const PRELUDE: &str = r#"<?php
error_reporting(E_ALL); ob_start();
set_error_handler(function ($no, $str) { if ($no & (E_DEPRECATED | E_USER_DEPRECATED)) return true; throw new ErrorException($str); });
umask(022);
function S($v) { global $R;
  if (is_resource($v)) return 'res:'.get_resource_type($v);
  if (gettype($v) === 'resource (closed)') return 'res:Unknown';
  if (is_null($v)) return 'N'; if (is_bool($v)) return $v ? 'T' : 'F'; if (is_int($v)) return 'i'.$v;
  if (is_float($v)) return 'f'.var_export($v, true);
  if (is_string($v)) { $v = str_replace($R, '<R>', $v); return 's'.strlen($v).':'.$v; }
  if (is_array($v)) { $o = 'a'.count($v).'{'; foreach ($v as $k => $x) $o .= S($k).'=>'.S($x).';'; return $o.'}'; }
  if ($v instanceof SplFileInfo) return 'o:'.get_class($v).':'.str_replace($R, '<R>', $v->getPathname());
  return 'o:'.get_class($v);
}
function ITER($it, $mode = 0) { $out = []; $n = 0;
  foreach ($it as $k => $v) { $out[] = $mode == 2 ? S($v) : S($k).'=>'.S($v); if (++$n > 5000) break; }
  if ($mode == 1) sort($out);
  return $out; }
function RDIR($h) { $o = []; while (($e = readdir($h)) !== false) $o[] = $e; sort($o); return $o; }
function OUT() { $s = ob_get_clean(); ob_start(); return $s; }
function OUTN() { return preg_replace('/#\d+/', '#N', OUT()); }
function ITERS($it) { return ITER($it, 1); }
function ITERV($it) { return ITER($it, 2); }
"#;

pub fn php_expr(line: &str) -> String {
    let mut out = line.replace("'@'", "$R").replace("'@/", "$R.'/");
    let mut at = 0;
    while let Some(i) = out[at..].find('@') {
        let start = at + i;
        let rest = &out[start + 1..];
        let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(rest.len());
        let name = rest[..end].to_owned();
        if name.is_empty() || start > 0 && matches!(out.as_bytes()[start - 1], b'\'' | b'"' | b'/') {
            at = start + 1;
            continue;
        }
        let replacement = format!("({})", callback_php(&name));
        out.replace_range(start..start + 1 + end, &replacement);
        at = start + replacement.len();
    }
    out
}

fn php_case_source(index: usize, case: &Case) -> String {
    let mut src = format!("function c{index}($ROOT) {{ global $R, $all; $R = $ROOT.'/c{index}'; $o = [];\n");
    for line in &case.lines {
        let code = php_expr(line.trim().trim_end_matches(';'));
        let body = match code.split_once(" := ") {
            Some((name, expr)) => format!("S(({name} = {expr}) !== null)"),
            None => format!("S({code})"),
        };
        src.push_str(&format!(
            "try {{ $o[] = {body}; }} catch (\\Throwable $e) {{ $o[] = 'E:'.get_class($e).':'.str_replace($R, '<R>', $e->getMessage()); }}\n"
        ));
    }
    src.push_str(&format!("$all[{index}] = $o; }}\nc{index}($ROOT);\n"));
    src
}

fn run_php(script_extra: &str, cases: &[Case], root: &Path, tag: &str) -> Vec<Vec<String>> {
    let mut script = String::from(PRELUDE);
    script.push_str(script_extra);
    script.push_str(&format!("$ROOT = '{}'; $all = [];\n", root.display()));
    for (i, c) in cases.iter().enumerate() {
        script.push_str(&php_case_source(i, c));
    }
    script.push_str("ob_end_clean(); echo json_encode($all, JSON_INVALID_UTF8_SUBSTITUTE|JSON_PARTIAL_OUTPUT_ON_ERROR);\n");
    let path = std::env::temp_dir().join(format!("fsdiff-{tag}-{}.php", std::process::id()));
    std::fs::write(&path, script).unwrap();
    let output = std::process::Command::new(std::env::var("LARARUST_PHP").unwrap()).arg(&path).output().unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let errors = String::from_utf8_lossy(&output.stderr).into_owned();
    if std::env::var("FSDIFF_KEEP").is_err() {
        let _ = std::fs::remove_file(&path);
    }
    let parsed: serde_json::Value = serde_json::from_str(text.trim()).unwrap_or_else(|e| panic!("php output for {tag}: {e}: {text} {errors}"));
    parsed
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_owned()).collect())
        .collect()
}

fn run_rust(case: &Case, root: &str) -> Vec<String> {
    let mut vars: HashMap<String, Value> = HashMap::new();
    let mut out = Vec::new();
    for line in &case.lines {
        let line = line.trim().trim_end_matches(';').to_owned();
        let mut target = None;
        let silent = line.contains(" := ");
        let mut body = line.as_str();
        if let Some(rest) = line.strip_prefix('$')
            && let Some((name, expr)) = rest.split_once(" = ").or_else(|| rest.split_once(" := "))
            && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        {
            target = Some(name.to_owned());
            body = expr;
        }
        let mut parser = Parser { chars: body.chars().collect(), at: 0, vars: &mut vars, root };
        let result = parser.expr();
        match result {
            Ok(value) => {
                out.push(if silent { "T".to_owned() } else { show(&value, root) });
                if let Some(name) = target {
                    vars.insert(name, value);
                }
            }
            Err(e) => out.push(format!("E:{}:{}", e.class(), e.message().replace(root, "<R>"))),
        }
    }
    out
}

pub fn compare(tag: &str, cases: Vec<Case>, php_extra: &str) {
    let Ok(_) = std::env::var("LARARUST_PHP") else {
        eprintln!("LARARUST_PHP not set; skipping {tag}");
        return;
    };
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    super::prepare_environment();
    let base: PathBuf = std::env::temp_dir().join(format!("fsdiff-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (php_root, rust_root) = (base.join("pp"), base.join("rr"));
    for (i, c) in cases.iter().enumerate() {
        build_tree(&php_root.join(format!("c{i}")), &c.tree);
        build_tree(&rust_root.join(format!("c{i}")), &c.tree);
    }
    let expected = run_php(php_extra, &cases, &php_root, tag);
    assert_eq!(expected.len(), cases.len());
    let mut failures = Vec::new();
    for (i, c) in cases.iter().enumerate() {
        let root = rust_root.join(format!("c{i}")).display().to_string();
        let actual = run_rust(c, &root);
        let php_root_text = php_root.join(format!("c{i}")).display().to_string();
        let _ = php_root_text;
        for (n, line) in c.lines.iter().enumerate() {
            let (a, e) = (actual.get(n), expected[i].get(n));
            if a != e {
                failures.push(format!("[{}] {}\n    php:  {}\n    rust: {}", c.label, line, e.map_or("-", |s| s.as_str()), a.map_or("-", |s| s.as_str())));
            }
        }
    }
    let total: usize = cases.iter().map(|c| c.lines.len()).sum();
    eprintln!("{tag}: {} cases, {total} checks, {} differ", cases.len(), failures.len());
    let _ = std::fs::remove_dir_all(&base);
    assert!(failures.is_empty(), "{} of {} {tag} checks differ:\n{}", failures.len(), total, failures.join("\n"));
}
