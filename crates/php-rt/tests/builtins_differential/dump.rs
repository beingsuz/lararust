use futures::executor::block_on;
use php_rt::builtins::dispatch;
use php_rt::{Result, Value};

use crate::harness::{Case, parse_args, php_source};

fn capture(php_call: &str, wrap_result: bool) -> String {
    if wrap_result {
        format!("(function(){{ ob_start(); $n = {php_call}; return [$n, ob_get_clean()]; }})()")
    } else {
        format!("(function(){{ ob_start(); {php_call}; return ob_get_clean(); }})()")
    }
}

fn dump(args: &'static str) -> Case {
    Case {
        label: format!("var_dump({args})"),
        php: capture(&format!("var_dump({})", php_source(args)), false),
        rust: Box::new(move || {
            php_rt::sapi::take_output();
            block_on(dispatch("var_dump", parse_args(args)))?;
            Ok(Value::Str(php_rt::sapi::take_output()))
        }),
    }
}

fn formatted(name: &'static str, args: &'static str) -> Case {
    Case {
        label: format!("{name}({args})"),
        php: capture(&format!("{name}({})", php_source(args)), true),
        rust: Box::new(move || {
            php_rt::sapi::take_output();
            let result = block_on(dispatch(name, parse_args(args)))?;
            Ok(Value::from(vec![result, Value::Str(php_rt::sapi::take_output())]))
        }),
    }
}

fn normalized(php: &str, rust: impl Fn() -> Result<Value> + 'static, label: &str) -> Case {
    let php_text = format!("preg_replace('/#\\d+/', '#N', {php})");
    Case {
        label: label.to_owned(),
        php: php_text,
        rust: Box::new(move || {
            let text = rust()?.to_php_string();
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
        }),
    }
}

fn dump_json(json: &'static str) -> Case {
    normalized(
        &capture(&format!("var_dump(json_decode('{json}'))"), false),
        move || {
            php_rt::sapi::take_output();
            let value = block_on(dispatch("json_decode", vec![Value::from(json)]))?;
            block_on(dispatch("var_dump", vec![value]))?;
            Ok(Value::Str(php_rt::sapi::take_output()))
        },
        &format!("var_dump(json_decode({json}))"),
    )
}

pub fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    for args in [
        "null", "true", "false", "0", "-1", "PHP_INT_MAX", "PHP_INT_MIN", "1.5", "0.1", "-0.0", "0.0", "1.0", "100.0", "1e15", "1e14", "1e16", "1e17", "1e25", "1e100", "-1.5e-10", "0.00001",
        "0.0001", "123456789.12345678", "0.30000000000000004", "INF", "-INF", "NAN", "''", "'a'", "'hello world'", "'日本語'", "\"nul\\0byte\"", "\"bin\\xff\\x80\"", "\"line\\nbreak\"",
        "[]", "[1, 2, 3]", "['a' => 1, 'b' => 'two']", "[[]]", "[[1, [2, [3]]], 'x' => 'y']", "[1 => 'a', 5 => 'b', 'k' => null]", "[true, false, null, 1.5]", "['é' => 'ü']",
        "[-1 => 'neg']", "1, 'a'", "[1], [2], 3", "['k' => ['n' => ['d' => ['e' => 1]]]]", "\"\\xff\"", "['bin' => \"\\xfe\\xfd\"]",
    ] {
        out.push(dump(args));
    }
    out.push(Case { label: "var_dump()".into(), php: "var_dump()".into(), rust: Box::new(|| block_on(dispatch("var_dump", vec![]))) });
    for json in [
        "{\"a\":1}", "{}", "{\"a\":{\"b\":[1,2,{\"c\":null}]},\"d\":1.5,\"e\":\"s\",\"f\":true}", "[{\"x\":1},{\"y\":2}]",
    ] {
        out.push(dump_json(json));
    }
    for (name, args) in [
        ("printf", "'%s'"),
        ("printf", "'%d items', 5"),
        ("printf", "'%05.1f|%-6s|%6s|%x|%X|%o|%b|%c|%e|%u', 3.14159, 'ab', 'cd', 255, 255, 8, 5, 65, 1234.5678, -1"),
        ("printf", "'%2\\$s %1\\$s', 'a', 'b'"),
        ("printf", "'%%'"),
        ("printf", "'no format'"),
        ("printf", "''"),
        ("printf", "'%s %s', 'only'"),
        ("printf", "'%'"),
        ("printf", "'%z', 1"),
        ("printf", "\"%s\", \"\\xff\\xfe\""),
        ("printf", "'%s', '日本語'"),
        ("printf", "'%\\'*10s', 'x'"),
        ("printf", "'%+d %+d', 5, -5"),
        ("vprintf", "'%s-%s', ['a', 'b']"),
        ("vprintf", "'%d%%', [50]"),
        ("vprintf", "'%s', []"),
        ("vprintf", "'x', []"),
        ("vprintf", "\"%s\", [\"\\xff\"]"),
    ] {
        out.push(formatted(name, args));
    }
    out.push(Case { label: "printf()".into(), php: "printf()".into(), rust: Box::new(|| block_on(dispatch("printf", vec![]))) });
    out.push(Case { label: "vprintf('x')".into(), php: "vprintf('x')".into(), rust: Box::new(|| block_on(dispatch("vprintf", vec![Value::from("x")]))) });
    out
}
