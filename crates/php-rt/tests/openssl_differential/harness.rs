use std::collections::HashMap;
use std::sync::Arc;

use php_rt::builtins::{Kind, dispatch, dispatch_outs, dispatch_ref, kind_of};
use php_rt::{Array, Result, Value};

pub struct Case {
    pub label: String,
    pub lines: Vec<String>,
}

pub fn case(label: &str, lines: &[&str]) -> Case {
    Case { label: label.to_owned(), lines: lines.iter().map(|l| (*l).to_owned()).collect() }
}

pub fn fixtures() -> String {
    format!("{}/tests/openssl_differential/fixtures", env!("CARGO_MANIFEST_DIR"))
}

fn block<F: std::future::Future>(f: F) -> F::Output {
    futures::executor::block_on(f)
}

enum Arg {
    Value(Value),
    Out(String),
}

struct Parser<'a> {
    chars: Vec<char>,
    at: usize,
    vars: &'a mut HashMap<String, Value>,
}

impl Parser<'_> {
    fn skip(&mut self) {
        while self.chars.get(self.at).is_some_and(|c| c.is_whitespace()) {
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
        while self.chars.get(self.at).is_some_and(|c| c.is_alphanumeric() || *c == '_') {
            self.at += 1;
        }
        self.chars[start..self.at].iter().collect()
    }

    fn expr(&mut self) -> Result<Value> {
        let left = self.concat()?;
        if self.starts("===") {
            self.at += 3;
            let right = self.concat()?;
            return Ok(Value::Bool(left.strict_eq(&right)));
        }
        Ok(left)
    }

    fn concat(&mut self) -> Result<Value> {
        let mut value = self.postfix()?;
        while self.peek() == Some('.') {
            self.at += 1;
            let rhs = self.postfix()?;
            value = Value::Str(php_rt::bytes::concat(&value.to_php_string(), &rhs.to_php_string()));
        }
        Ok(value)
    }

    fn postfix(&mut self) -> Result<Value> {
        let mut value = self.primary()?;
        while self.peek() == Some('[') {
            self.at += 1;
            let key = self.expr()?;
            assert!(self.eat(']'));
            value = value.index(key);
        }
        Ok(value)
    }

    fn quoted(&mut self, quote: char) -> Value {
        self.at += 1;
        let mut out: Vec<u8> = Vec::new();
        while let Some(&c) = self.chars.get(self.at) {
            self.at += 1;
            if c == quote {
                break;
            }
            if c != '\\' {
                let mut buf = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                continue;
            }
            let n = self.chars[self.at];
            self.at += 1;
            match (quote, n) {
                ('"', 'n') => out.push(b'\n'),
                ('"', '0') => out.push(0),
                ('"', 'x') => {
                    let hex: String = self.chars[self.at..self.at + 2].iter().collect();
                    self.at += 2;
                    out.push(u8::from_str_radix(&hex, 16).unwrap());
                }
                (_, '\\') | ('"', '"') | ('\'', '\'') => out.push(n as u8),
                (_, other) => {
                    out.push(b'\\');
                    out.push(other as u8);
                }
            }
        }
        Value::Str(php_rt::bytes::from_vec(out))
    }

    fn args(&mut self) -> Result<Vec<Arg>> {
        let mut out = Vec::new();
        loop {
            if self.eat(')') {
                return Ok(out);
            }
            if self.eat('&') {
                assert!(self.eat('$'));
                out.push(Arg::Out(self.ident()));
            } else {
                out.push(Arg::Value(self.expr()?));
            }
            self.eat(',');
        }
    }

    fn primary(&mut self) -> Result<Value> {
        let c = self.peek().expect("expression");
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
                Ok(Value::Array(Arc::new(array)))
            }
            '$' => {
                self.at += 1;
                let name = self.ident();
                Ok(self.vars.get(&name).cloned().unwrap_or(Value::Null))
            }
            '-' => {
                self.at += 1;
                Ok(Value::Int(-self.primary()?.to_int()))
            }
            c if c.is_ascii_digit() => {
                let start = self.at;
                while self.chars.get(self.at).is_some_and(char::is_ascii_digit) {
                    self.at += 1;
                }
                Ok(Value::Int(self.chars[start..self.at].iter().collect::<String>().parse().unwrap()))
            }
            _ => {
                let name = self.ident();
                assert!(!name.is_empty(), "cannot parse at {}", self.chars[self.at..].iter().collect::<String>());
                match name.as_str() {
                    "true" => return Ok(Value::Bool(true)),
                    "false" => return Ok(Value::Bool(false)),
                    "null" => return Ok(Value::Null),
                    _ => {}
                }
                if self.eat('(') {
                    let args = self.args()?;
                    return self.call(&name, args);
                }
                Ok(Value::Int(php_rt::constant(&name).unwrap_or_else(|| panic!("unknown constant {name}"))))
            }
        }
    }

    fn call(&mut self, name: &str, args: Vec<Arg>) -> Result<Value> {
        match name {
            "F" => {
                let file = match &args[0] {
                    Arg::Value(v) => v.to_php_string(),
                    Arg::Out(_) => unreachable!(),
                };
                return Ok(Value::Str(php_rt::bytes::from_vec(std::fs::read(format!("{}/{file}", fixtures())).unwrap())));
            }
            "P" => {
                let file = match &args[0] {
                    Arg::Value(v) => v.to_php_string(),
                    Arg::Out(_) => unreachable!(),
                };
                return Ok(Value::Str(format!("{}/{file}", fixtures())));
            }
            _ => {}
        }
        let values: Vec<Value> = args
            .iter()
            .map(|a| match a {
                Arg::Value(v) => v.clone(),
                Arg::Out(name) => self.vars.get(name).cloned().unwrap_or(Value::Null),
            })
            .collect();
        match kind_of(name) {
            Some(Kind::Outs(positions)) => {
                let mut outs: Vec<Value> = positions.iter().map(|p| values.get(*p).cloned().unwrap_or(Value::Null)).collect();
                let result = dispatch_outs(name, &values, &mut outs);
                for (slot, position) in positions.iter().enumerate() {
                    if let Some(Arg::Out(var)) = args.get(*position) {
                        self.vars.insert(var.clone(), outs[slot].clone());
                    }
                }
                result
            }
            Some(Kind::RefFirst) => {
                let Some(Arg::Out(var)) = args.first() else { panic!("{name} needs &$var") };
                let mut target = values[0].clone();
                let result = block(dispatch_ref(name, &mut target, &values[1..]));
                self.vars.insert(var.clone(), target);
                result
            }
            _ => block(dispatch(name, values)),
        }
    }
}

pub fn show(value: &Value) -> String {
    match value {
        Value::Null => "N".into(),
        Value::Bool(b) => if *b { "T" } else { "F" }.into(),
        Value::Int(i) => format!("i{i}"),
        Value::Float(f) => format!("f{f}"),
        Value::Str(s) => {
            let bytes = php_rt::bytes::to_bytes(s);
            format!("s{}:{}", bytes.len(), bytes.iter().map(|b| format!("{b:02x}")).collect::<String>())
        }
        Value::Array(a) => {
            let body: String = a.iter().map(|(k, v)| format!("{}=>{};", show(&k.to_value()), show(v))).collect();
            format!("a{}{{{body}}}", a.len())
        }
        Value::Object(o) => format!("o:{}", o.class()),
    }
}

pub const PRELUDE: &str = r#"<?php
error_reporting(E_ALL);
set_error_handler(function ($no, $str) { if ($no & (E_DEPRECATED | E_USER_DEPRECATED)) return true; throw new ErrorException($str); });
function S($v) {
  if (is_null($v)) return 'N'; if (is_bool($v)) return $v ? 'T' : 'F'; if (is_int($v)) return 'i'.$v;
  if (is_float($v)) return 'f'.$v;
  if (is_string($v)) return 's'.strlen($v).':'.bin2hex($v);
  if (is_array($v)) { $o = 'a'.count($v).'{'; foreach ($v as $k => $x) $o .= S($k).'=>'.S($x).';'; return $o.'}'; }
  return 'o:'.get_class($v);
}
function F($n) { global $FIX; return file_get_contents($FIX.'/'.$n); }
function P($n) { global $FIX; return $FIX.'/'.$n; }
"#;

fn php_line(line: &str) -> String {
    let code = line.trim().trim_end_matches(';').replace("&$", "$");
    let body = match code.strip_prefix('$').and_then(|rest| rest.split_once(" = ")) {
        Some((name, expr)) if name.chars().all(|c| c.is_alphanumeric() || c == '_') => format!("S(${name} = {expr})"),
        _ => format!("S({code})"),
    };
    format!("try {{ $__o[] = {body}; }} catch (\\Throwable $e) {{ $__o[] = 'E:'.get_class($e).':'.$e->getMessage(); }}\n")
}

pub fn run_php(script: &str, tag: &str) -> String {
    let path = std::env::temp_dir().join(format!("ossldiff-{tag}-{}.php", std::process::id()));
    std::fs::write(&path, script).unwrap();
    let output = std::process::Command::new(std::env::var("LARARUST_PHP").unwrap()).arg(&path).output().unwrap();
    let _ = std::fs::remove_file(&path);
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    if text.trim().is_empty() {
        panic!("php produced nothing for {tag}: {}", String::from_utf8_lossy(&output.stderr));
    }
    text
}

fn run_rust(case: &Case, vars: &mut HashMap<String, Value>) -> Vec<String> {
    let mut out = Vec::new();
    while !matches!(php_rt::builtins::openssl_error_string(&[]), Ok(Value::Bool(false))) {}
    for line in &case.lines {
        let line = line.trim().trim_end_matches(';');
        let (target, body) = match line.strip_prefix('$').and_then(|rest| rest.split_once(" = ")) {
            Some((name, expr)) if name.chars().all(|c| c.is_alphanumeric() || c == '_') => (Some(name.to_owned()), expr),
            _ => (None, line),
        };
        let mut parser = Parser { chars: body.chars().collect(), at: 0, vars };
        match parser.expr() {
            Ok(value) => {
                out.push(show(&value));
                if let Some(name) = target {
                    vars.insert(name, value);
                }
            }
            Err(e) => out.push(format!("E:{}:{}", e.class(), e.message())),
        }
    }
    out
}

pub fn available() -> bool {
    std::env::var("LARARUST_PHP").is_ok()
}

pub fn compare(tag: &str, cases: Vec<Case>) {
    if !available() {
        eprintln!("LARARUST_PHP not set; skipping {tag}");
        return;
    }
    let mut script = String::from(PRELUDE);
    script.push_str(&format!("$FIX = '{}'; $all = [];\n", fixtures()));
    for (i, case) in cases.iter().enumerate() {
        script.push_str(&format!("function c{i}() {{ $__o = []; while (openssl_error_string() !== false); \n"));
        for line in &case.lines {
            script.push_str(&php_line(line));
        }
        script.push_str(&format!("return $__o; }}\n$all[{i}] = c{i}();\n"));
    }
    script.push_str("echo json_encode($all);\n");
    let text = run_php(&script, tag);
    let parsed: serde_json::Value = serde_json::from_str(text.trim()).unwrap_or_else(|e| panic!("bad php output {tag}: {e}: {text}"));
    let mut failures = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        let expected: Vec<String> = parsed[i].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect();
        let mut vars = HashMap::new();
        let actual = run_rust(case, &mut vars);
        for (j, line) in case.lines.iter().enumerate() {
            if expected.get(j) != actual.get(j) {
                failures.push(format!("[{}] {line}\n  php:  {:?}\n  rust: {:?}", case.label, expected.get(j), actual.get(j)));
            }
        }
    }
    assert!(failures.is_empty(), "{} mismatches in {tag}:\n{}", failures.len(), failures.join("\n"));
}
