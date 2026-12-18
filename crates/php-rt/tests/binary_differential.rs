use php_rt::builtins::{dispatch, dispatch_matches, var_export_float};
use php_rt::{Array, Key, Result, Value};

struct Parser<'a> {
    src: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn skip(&mut self) {
        while self.src.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.skip();
        if self.src.get(self.at) == Some(&c) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn eat_str(&mut self, token: &str) -> bool {
        self.skip();
        if self.src[self.at..].starts_with(token.as_bytes()) {
            self.at += token.len();
            true
        } else {
            false
        }
    }

    fn expr(&mut self) -> Result<Value> {
        let mut value = self.term()?;
        loop {
            if self.eat_str("===") {
                value = Value::Bool(value.strict_eq(&self.term()?));
            } else if self.eat_str("==") {
                value = Value::Bool(value.loose_eq(&self.term()?));
            } else if self.eat(b'<') {
                value = Value::Bool(value.lt(&self.term()?));
            } else if self.eat(b'|') {
                value = Value::Int(value.to_int() | self.term()?.to_int());
            } else if self.eat_str(". ") {
                value = value.concat(&self.term()?)?;
            } else {
                return Ok(value);
            }
        }
    }

    fn list(&mut self, close: u8) -> Result<Vec<Value>> {
        let mut items = Vec::new();
        while !self.eat(close) {
            items.push(self.expr()?);
            self.eat(b',');
        }
        Ok(items)
    }

    fn string(&mut self, quote: u8) -> Value {
        self.at += 1;
        let mut out = Vec::new();
        while let Some(&c) = self.src.get(self.at) {
            self.at += 1;
            if c == quote {
                break;
            }
            if c != b'\\' {
                out.push(c);
                continue;
            }
            let e = self.src[self.at];
            self.at += 1;
            match (quote, e) {
                (b'"', b'n') => out.push(b'\n'),
                (b'"', b't') => out.push(b'\t'),
                (b'"', b'r') => out.push(b'\r'),
                (b'"', b'0') => out.push(0),
                (b'"', b'x') => {
                    let hex = std::str::from_utf8(&self.src[self.at..self.at + 2]).unwrap();
                    out.push(u8::from_str_radix(hex, 16).unwrap());
                    self.at += 2;
                }
                (_, b'\\') | (b'"', b'"') | (b'\'', b'\'') | (b'"', b'$') => out.push(e),
                _ => out.extend_from_slice(&[b'\\', e]),
            }
        }
        Value::Str(php_rt::bytes::from_vec(out))
    }

    fn term(&mut self) -> Result<Value> {
        self.skip();
        let c = self.src[self.at];
        if c == b'\'' || c == b'"' {
            return Ok(self.string(c));
        }
        if c == b'[' {
            self.at += 1;
            let mut array = Array::new();
            while !self.eat(b']') {
                let first = self.expr()?;
                if self.eat_str("=>") {
                    array.insert(first, self.expr()?);
                } else {
                    array.push(first);
                }
                self.eat(b',');
            }
            return Ok(Value::from(array));
        }
        let start = self.at;
        while self.src.get(self.at).is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.') && !(*b == b'.' && self.src.get(self.at + 1) == Some(&b' '))) {
            self.at += 1;
        }
        let word = std::str::from_utf8(&self.src[start..self.at]).unwrap().to_owned();
        if self.eat(b'(') {
            let args = self.list(b')')?;
            if word.starts_with("preg_match") {
                return dispatch_matches(&word, &args, None);
            }
            return futures::executor::block_on(dispatch(&word, args));
        }
        Ok(match word.as_str() {
            "null" => Value::Null,
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            w if w.starts_with("0x") => Value::Int(i64::from_str_radix(&w[2..], 16).unwrap()),
            w => w
                .parse::<i64>()
                .map(Value::Int)
                .or_else(|_| w.parse::<f64>().map(Value::Float))
                .unwrap_or_else(|_| Value::Int(php_rt::constant(w).unwrap_or_else(|| panic!("unknown word {w}")))),
        })
    }
}

fn eval(source: &str) -> Result<Value> {
    Parser { src: source.as_bytes(), at: 0 }.expr()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn show(value: &Value) -> String {
    match value {
        Value::Null => "N".into(),
        Value::Bool(b) => if *b { "T" } else { "F" }.into(),
        Value::Int(i) => format!("i{i}"),
        Value::Float(f) => format!("f{}", var_export_float(*f)),
        Value::Str(s) => {
            let raw = php_rt::bytes::to_bytes(s);
            format!("s{}:{}", raw.len(), hex(&raw))
        }
        Value::Array(a) => {
            let body: String = a
                .iter()
                .map(|(k, v)| {
                    let key = match k {
                        Key::Int(i) => Value::Int(*i),
                        Key::Str(s) => Value::Str(s.clone()),
                    };
                    format!("{}=>{};", show(&key), show(v))
                })
                .collect();
            format!("a{}{{{body}}}", a.len())
        }
        Value::Object(o) => format!("o{}", o.class()),
    }
}

const PRELUDE: &str = r#"<?php error_reporting(0);
function S($v){ if(is_null($v))return 'N'; if(is_bool($v))return $v?'T':'F'; if(is_int($v))return 'i'.$v; if(is_float($v))return 'f'.var_export($v,true); if(is_string($v))return 's'.strlen($v).':'.bin2hex($v); if(is_array($v)){$o='a'.count($v).'{';foreach($v as $k=>$x)$o.=S($k).'=>'.S($x).';';return $o.'}';} return 'o'.get_class($v); }
function D($f){ try { return S($f()); } catch (\Throwable $e) { return 'E:'.get_class($e).':'.$e->getMessage(); } }
set_error_handler(function($no, $msg) { throw new ErrorException($msg, 0, $no); });
$out=[];
"#;

fn tmp_dir(side: &str) -> String {
    let dir = std::env::temp_dir().join(format!("php-rt-binary-{side}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.display().to_string()
}

fn run_php(tag: &str, cases: &[String]) -> Vec<String> {
    let dir = tmp_dir(&format!("php-{tag}"));
    let mut script = String::from(PRELUDE);
    for case in cases {
        script.push_str(&format!("$out[]=D(function(){{ return {}; }});\n", case.replace("@TMP@", &dir)));
    }
    script.push_str("echo json_encode($out);\n");
    let path = std::env::temp_dir().join(format!("php-rt-binary-{tag}-{}.php", std::process::id()));
    std::fs::write(&path, script).unwrap();
    let output = std::process::Command::new(std::env::var("LARARUST_PHP").unwrap()).arg(&path).output().unwrap();
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(text.trim()).unwrap_or_else(|e| panic!("php output: {e}: {text} {}", String::from_utf8_lossy(&output.stderr)))
}

fn compare(tag: &str, cases: Vec<String>) {
    if std::env::var("LARARUST_PHP").is_err() {
        eprintln!("LARARUST_PHP not set; skipping {tag}");
        return;
    }
    let expected = run_php(tag, &cases);
    let dir = tmp_dir(&format!("rust-{tag}"));
    let mut failures = Vec::new();
    for (case, php) in cases.iter().zip(&expected) {
        let rust = match eval(&case.replace("@TMP@", &dir)) {
            Ok(v) => show(&v),
            Err(e) => format!("E:{}:{}", e.class(), e.message()),
        };
        if &rust != php {
            failures.push(format!("{case}\n    php:  {php}\n    rust: {rust}"));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    eprintln!("{tag}: {} cases, {} differ", cases.len(), failures.len());
    assert!(failures.is_empty(), "{} of {} {tag} cases differ:\n{}", failures.len(), cases.len(), failures.join("\n"));
}

const KEY: &str = "base64_decode('q6Qb0E5r3m0yH1t8Xm8x6V4cQm2Jq2Yl8eBz2nqZ9xI=')";
const IV: &str = "hex2bin('000102030405060708090a0b0c0d0eff')";

fn encrypter_cases() -> Vec<String> {
    let enc_raw = format!("openssl_encrypt('s:5:\"hello\";', 'aes-256-cbc', {KEY}, OPENSSL_RAW_DATA, {IV})");
    let enc_b64 = format!("openssl_encrypt('s:5:\"hello\";', 'aes-256-cbc', {KEY}, 0, {IV})");
    let iv_b64 = format!("base64_encode({IV})");
    vec![
        KEY.to_owned(),
        format!("strlen({KEY})"),
        format!("mb_strlen({KEY}, '8bit')"),
        format!("mb_strlen({KEY})"),
        format!("base64_encode({KEY})"),
        format!("bin2hex({KEY})"),
        IV.to_owned(),
        iv_b64.clone(),
        format!("base64_decode({iv_b64})"),
        enc_raw.clone(),
        enc_b64.clone(),
        format!("base64_encode({enc_raw})"),
        format!("openssl_decrypt({enc_b64}, 'aes-256-cbc', {KEY}, 0, {IV})"),
        format!("openssl_decrypt({enc_raw}, 'aes-256-cbc', {KEY}, OPENSSL_RAW_DATA, {IV})"),
        format!("hash_hmac('sha256', {iv_b64} . {enc_b64}, {KEY})"),
        format!("hash_hmac('sha256', {iv_b64} . {enc_b64}, {KEY}, true)"),
        format!("bin2hex(hash_hmac('sha256', {iv_b64} . {enc_b64}, {KEY}, true))"),
        format!("hash_equals(hash_hmac('sha256', 'x', {KEY}, true), hash_hmac('sha256', 'x', {KEY}, true))"),
        format!("json_encode(['iv' => 1, 'value' => {enc_b64}])"),
        "strlen(random_bytes(16))".into(),
        "strlen(bin2hex(random_bytes(16)))".into(),
        "mb_strlen(random_bytes(32), '8bit')".into(),
        "strlen(base64_decode(base64_encode(random_bytes(40))))".into(),
        "md5(\"\\xff\\x00\\x80\", true)".into(),
        "sha1(\"\\xff\\x00\\x80\", true)".into(),
        "hash('sha256', \"\\xc3\\x28\", true)".into(),
        "hash('crc32b', \"\\x80\\x81\")".into(),
        "crc32(\"\\xfe\\xff\")".into(),
        "md5(md5('a', true))".into(),
        "base64_encode(md5('a', true) . sha1('b', true))".into(),
    ]
}

fn chr_ord_cases() -> Vec<String> {
    let mut out = Vec::new();
    for i in 0..=256 {
        out.push(format!("chr({i})"));
        out.push(format!("ord(chr({i}))"));
        out.push(format!("strlen(chr({i}) . chr({}))", 255 - i % 256));
    }
    out.push("chr(-1)".into());
    out.push("ord('')".into());
    out.push("ord(\"\\xe2\\x82\\xac\")".into());
    out.push("chr(0xC3) . chr(0xA9)".into());
    out.push("strlen(chr(0xC3) . chr(0xA9))".into());
    out.push("mb_strlen(chr(0xC3) . chr(0xA9))".into());
    out.push("chr(0xE2) . chr(0x82) . chr(0xAC)".into());
    out
}

fn pack_cases() -> Vec<String> {
    [
        "pack('N', 1)", "pack('N', 4294967295)", "pack('n', 258)", "pack('n*', 1, 2, 3)", "pack('C*', 0, 127, 128, 255)", "pack('c', -1)",
        "pack('H*', 'deadbeef')", "pack('H*', 'abc')", "pack('h*', 'abc')", "pack('H4', 'abcdef')", "pack('a5', 'ab')", "pack('A5', 'ab')", "pack('Z5', 'ab')", "pack('Z*', 'ab')",
        "pack('a*', \"\\xff\\x00\")", "pack('V', 305419896)", "pack('v', 4660)", "pack('J', 1234567890123)", "pack('P', 1234567890123)", "pack('q', -2)", "pack('Q', 7)",
        "pack('NnC', 1, 2, 3)", "pack('x3')", "pack('a2X1a1', 'ab', 'z')", "pack('@4')", "pack('E', 1.5)", "pack('e', -2.25)", "pack('G', 0.5)", "pack('g', 0.5)", "pack('d', 3.0)",
        "pack('N')", "pack('Q')", "pack('N', 1, 2)",
        "unpack('N', \"\\x00\\x00\\x01\\x02\")", "unpack('Nlen', \"\\xff\\xff\\xff\\xff\")", "unpack('n*', \"\\x00\\x01\\x00\\x02\")", "unpack('C*', \"\\x00\\x7f\\x80\\xff\")",
        "unpack('c2chars', \"\\xff\\x01\")", "unpack('H*', \"\\xde\\xad\")", "unpack('h*', \"\\xde\\xad\")", "unpack('H3', \"\\xde\\xad\")", "unpack('a3', \"ab\\x00cd\")", "unpack('A*', \"ab  \\x00\")",
        "unpack('Z*', \"ab\\x00cd\")", "unpack('Nfirst/nsecond/C2rest', \"\\x00\\x00\\x00\\x01\\x00\\x02\\x03\\x04\")", "unpack('V', \"\\x78\\x56\\x34\\x12\")", "unpack('J', pack('J', 1234567890123))",
        "unpack('P', pack('P', 99))", "unpack('q', pack('q', -5))", "unpack('E', pack('E', 1.5))", "unpack('N', \"\\x00\")", "unpack('N', \"\\x00\\x00\\x00\\x05\", 0)",
        "unpack('n', \"\\x00\\x00\\x01\\x02\", 2)", "unpack('C', \"\\x01\\x02\", 1)", "unpack('x2/Cv', \"\\x01\\x02\\x03\")", "unpack('C*', pack('H*', '0102ff'))", "unpack('N2', pack('N2', 7, 8))",
        "unpack('Nhi/Nlo', pack('NN', 1, 2))", "unpack('a*', random_bytes(0))", "bin2hex(pack('N', 1) . pack('n', 2))",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

fn string_cases() -> Vec<String> {
    let bin = "\"\\x89PNG\\r\\n\\x1a\\n\\x00\\x00\\x00\\rIHDR\\xff\\xfe\"";
    let mut out: Vec<String> = [
        "strlen(BIN)", "substr(BIN, 1, 3)", "substr(BIN, -4)", "substr(BIN, 8, 2)", "strpos(BIN, 'IHDR')", "strpos(BIN, \"\\xff\")", "strrpos(BIN, \"\\x00\")", "str_pad(\"\\xff\", 4, \"\\x00\")",
        "str_pad(\"\\xff\", 5, \"\\xee\", STR_PAD_LEFT)", "strrev(BIN)", "str_split(\"\\xff\\xfe\\xfd\", 2)", "str_contains(BIN, \"\\x1a\")", "str_starts_with(BIN, \"\\x89P\")", "str_ends_with(BIN, \"\\xfe\")",
        "strcmp(\"\\xff\", \"\\x80\")", "strcmp(\"a\", \"\\xff\")", "strcmp(\"\\xc3\\xa9\", \"\\xff\")", "\"\\xff\" < \"\\x80\"", "\"\\xff\" == \"\\xff\"", "\"\\xc3\" . \"\\xa9\" === \"\\xc3\\xa9\"",
        "str_replace(\"\\xff\", 'X', BIN)", "trim(\"\\x00\\xff\\x00\")", "ucfirst(\"\\xe9t\\xe9\")", "strtoupper(\"\\xe9abc\")", "str_repeat(\"\\xff\", 3)", "implode(\"\\xff\", ['a', 'b'])",
        "explode(\"\\x00\", BIN)", "substr(\"\\xc3\\xa9\", 0, 1)", "substr(\"\\xc3\\xa9\", 1)", "substr(\"\\xc3\\xa9\", 0, 1) . substr(\"\\xc3\\xa9\", 1)", "strlen(\"\\xef\\x9e\\x80\")",
        "bin2hex(\"\\xef\\x9e\\x80\")", "\"\\xef\\x9e\\x80\"", "mb_strlen(\"\\xef\\x9e\\x80\")", "mb_strlen(\"a\\xffb\")", "mb_strlen(\"\\xe2\\x82\")", "mb_strlen(\"caf\\xc3\\xa9\")", "mb_strlen(\"caf\\xc3\\xa9\", '8bit')",
        "mb_substr(\"caf\\xc3\\xa9!\", 3, 1)", "mb_substr(\"caf\\xc3\\xa9!\", -2)", "mb_substr(\"a\\xffb\", 1, 1)", "mb_substr(BIN, 0, 4, '8bit')", "mb_substr(\"abc\", 5)", "mb_check_encoding(\"\\xff\")",
        "mb_check_encoding(\"\\xff\", '8bit')", "mb_check_encoding(\"caf\\xc3\\xa9\")", "mb_check_encoding(\"caf\\xc3\\xa9\", 'ASCII')", "mb_check_encoding(['a' => \"\\xff\"])", "mb_strlen('x', 'nope')",
        "urldecode('%FF')", "rawurldecode('%FF%00%C3%A9')", "urlencode(urldecode('%FF'))", "rawurlencode(\"\\xff\\xfe a\")", "urlencode(chr(200))",
        "json_encode(\"\\xff\")", "json_encode(\"a\\xffb\", JSON_INVALID_UTF8_IGNORE)", "json_encode(\"a\\xffb\", JSON_INVALID_UTF8_SUBSTITUTE)", "json_encode(\"a\\xffb\", JSON_INVALID_UTF8_SUBSTITUTE | JSON_UNESCAPED_UNICODE)",
        "json_encode(\"a\\xe2\\x82b\", JSON_INVALID_UTF8_SUBSTITUTE)", "json_encode(['k' => \"\\xff\", 'ok' => 1], JSON_PARTIAL_OUTPUT_ON_ERROR)", "json_encode(\"\\xef\\x9e\\x80\")", "json_encode(\"caf\\xc3\\xa9\")",
        "json_decode('\"\\\\uf780\"')", "strlen(json_decode('\"\\\\uf780\"'))", "json_decode(\"\\\"\\xff\\\"\")",
        "htmlspecialchars(\"a\\xffb<\")", "htmlspecialchars(\"a\\xffb<\", ENT_QUOTES | ENT_SUBSTITUTE)", "htmlspecialchars(\"a\\xffb<\", ENT_QUOTES | ENT_IGNORE)", "htmlspecialchars(\"caf\\xc3\\xa9 & <b>\")",
        "preg_match('/a/u', \"a\\xff\")", "preg_match('/a/', \"a\\xff\")", "preg_replace('/a/u', 'b', \"a\\xff\")", "preg_replace('/a/', 'b', \"a\\xff\")", "preg_split('/,/u', \"a,\\xff\")", "preg_match('/\\\\w+/u', 'caf' . chr(0xC3) . chr(0xA9))",
        "base64_encode(\"\\x00\\xff\\xfe\\x80\")", "base64_decode('AP/+gA==')", "bin2hex(base64_decode('AP/+gA=='))", "hex2bin('00ff80')", "strlen(hex2bin('00ff80'))", "md5(hex2bin('00ff80'))",
        "serialize(\"\\xff\\x00\")",
    ]
    .into_iter()
    .map(|c| c.replace("BIN", bin))
    .collect();
    out.push(format!("[file_put_contents('@TMP@/a.png', {bin}), filesize('@TMP@/a.png'), file_get_contents('@TMP@/a.png'), md5_file('@TMP@/a.png'), strlen(file_get_contents('@TMP@/a.png'))]"));
    out.push("[file_put_contents('@TMP@/b.bin', pack('N*', 1, 2, 3) . random_bytes(0)), unpack('N3', file_get_contents('@TMP@/b.bin')), file('@TMP@/b.bin')]".into());
    out
}

#[test]
fn encrypter_flow_matches_php() {
    compare("encrypter", encrypter_cases());
}

#[test]
fn chr_ord_match_php() {
    compare("chr_ord", chr_ord_cases());
}

#[test]
fn pack_unpack_match_php() {
    compare("pack", pack_cases());
}

#[test]
fn binary_strings_match_php() {
    compare("binary_strings", string_cases());
}

#[test]
fn output_buffer_is_raw_bytes() {
    php_rt::sapi::take_output_bytes();
    php_rt::sapi::write(&php_rt::bytes::from_bytes(b"\x89PNG\xff"));
    php_rt::sapi::write("\u{e9}");
    assert_eq!(php_rt::sapi::take_output_bytes(), b"\x89PNG\xff\xc3\xa9");
}
