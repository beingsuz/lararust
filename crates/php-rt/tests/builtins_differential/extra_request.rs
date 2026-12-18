use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::OnceLock;

use futures::executor::block_on;
use php_rt::builtins::{dispatch, dispatch_outs};
use php_rt::{Result, Value};

use crate::harness::{Case, call, parse_args};

const DIR: &str = "/tmp/php-rt-extra-request";

fn run(name: &'static str, args: Vec<Value>) -> Result<Value> {
    block_on(dispatch(name, args))
}

fn s(text: &str) -> Value {
    Value::from(text)
}

fn custom(label: &str, php: impl Into<String>, rust: impl Fn() -> Result<Value> + 'static) -> Case {
    Case { label: label.to_owned(), php: php.into(), rust: Box::new(rust) }
}

fn wrapped(expression: &str) -> String {
    format!(
        "(function(){{ set_error_handler(function($n, $m) {{ throw new ErrorException($m); }}); try {{ return {expression}; }} finally {{ restore_error_handler(); }} }})()"
    )
}

fn hex_literal(bytes: &[u8]) -> String {
    format!("\"{}\"", bytes.iter().map(|b| format!("\\x{b:02x}")).collect::<String>())
}

fn encode_cases() -> Vec<Case> {
    let alphabet = "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ".repeat(3);
    let mut cases = Vec::new();
    for n in 0..=100 {
        let sample = &alphabet[..n];
        cases.push(call("convert_uuencode", &format!("'{sample}'")));
        let literal = format!("'{sample}'");
        cases.push(custom(
            &format!("uu roundtrip {n}"),
            format!("convert_uudecode(convert_uuencode({literal}))"),
            move || run("convert_uudecode", vec![run("convert_uuencode", parse_args(&literal))?]),
        ));
    }
    let every: Vec<u8> = (0..=255).collect();
    for window in [&every[..], &every[..45], &every[..46], &every[200..], &every[..1], &every[250..252]] {
        let literal = hex_literal(window);
        cases.push(call("convert_uuencode", &literal));
        let roundtrip = literal.clone();
        cases.push(custom(
            &format!("uu binary roundtrip {}", window.len()),
            format!("convert_uudecode(convert_uuencode({literal}))"),
            move || run("convert_uudecode", vec![run("convert_uuencode", parse_args(&roundtrip))?]),
        ));
    }
    for encoded in [
        "\"+22!L;W9E(%!(4\\\"$`\\n`\"",
        "\"!80``\\n`\\n\"",
        "\"#86)C\\n\"",
        "\"#86)C\"",
        "\"#86)C\\n`\"",
        "\"$86)C\\n`\\n\"",
        "\"begin 0644 x\"",
        "\"M86%A86%A86%A86%A86%A86%A86%A86%A86%A86%A86%A86%A86%A86%A86%A\\nM86%A86%A\"",
    ] {
        let source = encoded.to_owned();
        cases.push(custom(
            &format!("uudecode wrapped {encoded}"),
            wrapped(&format!("convert_uudecode({})", crate::harness::php_source(&source))),
            move || run("convert_uudecode", parse_args(&source)),
        ));
    }
    for invalid in ["\"\"", "\"garbage\"", "\"~~~~\"", "\"\\x7f\\x7f\\x7f\\x7f\""] {
        let source = invalid.to_owned();
        cases.push(custom(
            &format!("uudecode invalid {invalid}"),
            wrapped(&format!("convert_uudecode({invalid})")),
            move || run("convert_uudecode", parse_args(&source)),
        ));
    }
    for (name, args) in [("convert_uuencode", ""), ("convert_uuencode", "[]"), ("convert_uuencode", "'a', 'b'"), ("convert_uudecode", ""), ("convert_uudecode", "[]")] {
        cases.push(call(name, args));
    }
    cases
}

fn locale_cases() -> Vec<Case> {
    let mut cases = vec![
        call("localeconv", ""),
        call("localeconv", "1"),
        call("stream_get_filters", ""),
        call("stream_get_filters", "1"),
        call("stream_get_transports", ""),
        call("stream_get_transports", "1"),
        call("get_include_path", "1"),
        call("set_include_path", ""),
        call("set_include_path", "''"),
        call("set_include_path", "[]"),
        call("phpinfo", "'x'"),
        call("get_defined_constants", "1, 2"),
        call("get_defined_functions", "1, 2"),
    ];
    cases.push(custom(
        "include path roundtrip",
        "(function(){ $a = get_include_path(); $b = set_include_path('/tmp/x'); $c = get_include_path(); $d = ini_get('include_path'); set_include_path($a); return [$b === $a, $c, $d, get_include_path() === $a]; })()",
        || {
            let original = run("get_include_path", vec![])?;
            let previous = run("set_include_path", vec![s("/tmp/x")])?;
            let current = run("get_include_path", vec![])?;
            let ini = run("ini_get", vec![s("include_path")])?;
            run("set_include_path", vec![original.clone()])?;
            let restored = run("get_include_path", vec![])?;
            Ok(Value::from(vec![
                Value::Bool(previous.to_php_string() == original.to_php_string()),
                current,
                ini,
                Value::Bool(restored.to_php_string() == original.to_php_string()),
            ]))
        },
    ));
    cases.push(custom(
        "get_defined_constants flat",
        "(function(){ define('RT_USER_CONST', 5); $c = get_defined_constants(); return [$c['RT_USER_CONST'], $c['E_USER_WARNING'], $c['JSON_PRETTY_PRINT'], $c['SORT_NATURAL'], $c['PREG_SET_ORDER'], array_key_last($c)]; })()",
        || {
            run("define", vec![s("RT_USER_CONST"), Value::Int(5)])?;
            let all = run("get_defined_constants", vec![])?;
            let last = all.to_array().keys().last().map(|k| k.to_value()).unwrap_or_default();
            Ok(Value::from(vec![all.index("RT_USER_CONST"), all.index("E_USER_WARNING"), all.index("JSON_PRETTY_PRINT"), all.index("SORT_NATURAL"), all.index("PREG_SET_ORDER"), last]))
        },
    ));
    cases.push(custom(
        "get_defined_constants categorized",
        "(function(){ define('RT_USER_CONST', 5); $c = get_defined_constants(true); return [array_key_first($c), array_key_last($c), $c['user']['RT_USER_CONST'], $c['Core']['E_USER_WARNING'], $c['json']['JSON_PRETTY_PRINT'], $c['pcre']['PREG_SET_ORDER'], $c['standard']['SORT_NATURAL'], isset($c['Core']['JSON_PRETTY_PRINT'])]; })()",
        || {
            run("define", vec![s("RT_USER_CONST"), Value::Int(5)])?;
            let all = run("get_defined_constants", vec![Value::Bool(true)])?;
            let keys: Vec<Value> = all.to_array().keys().map(|k| k.to_value()).collect();
            Ok(Value::from(vec![
                keys.first().cloned().unwrap_or_default(),
                keys.last().cloned().unwrap_or_default(),
                all.index("user").index("RT_USER_CONST"),
                all.index("Core").index("E_USER_WARNING"),
                all.index("json").index("JSON_PRETTY_PRINT"),
                all.index("pcre").index("PREG_SET_ORDER"),
                all.index("standard").index("SORT_NATURAL"),
                Value::Bool(all.index("Core").to_array().contains_key(&s("JSON_PRETTY_PRINT"))),
            ]))
        },
    ));
    cases.push(custom(
        "get_defined_functions shape",
        "(function(){ $f = get_defined_functions(); return [array_keys($f), in_array('strlen', $f['internal']), in_array('fscanf', $f['internal']), in_array('request_parse_body', $f['internal']), is_array($f['user'])]; })()",
        || {
            let all = run("get_defined_functions", vec![])?;
            let internal = all.index("internal").to_array();
            let has = |name: &str| Value::Bool(internal.values().any(|v| v.to_php_string() == name));
            let keys: Vec<Value> = all.to_array().keys().map(|k| k.to_value()).collect();
            Ok(Value::from(vec![Value::from(keys), has("strlen"), has("fscanf"), has("request_parse_body"), Value::Bool(matches!(all.index("user"), Value::Array(_)))]))
        },
    ));
    cases
}

fn select_case(label: &str, php_setup: &str, php_call: &str, rust_args: fn() -> Vec<Value>) -> Case {
    let php = wrapped(&format!("(function(){{ {php_setup} $n = stream_select({php_call}); return [$n, $r, $w, $e]; }})()"));
    custom(label, php, move || {
        let mut slots = vec![Value::Null; 3];
        let args = rust_args();
        let result = dispatch_outs("stream_select", &args, &mut slots)?;
        let mut out = vec![result];
        out.extend(slots);
        Ok(Value::from(out))
    })
}

fn memory() -> Value {
    run("fopen", vec![s("php://memory"), s("r+")]).unwrap()
}

fn select_cases() -> Vec<Case> {
    let nulls = || vec![Value::Null, Value::Null, Value::Null, Value::Int(0)];
    vec![
        select_case("select none", "$r = null; $w = null; $e = null;", "$r, $w, $e, 0", nulls),
        select_case("select empty", "$r = []; $w = []; $e = [];", "$r, $w, $e, 0", || vec![Value::from(Vec::<Value>::new()), Value::from(Vec::<Value>::new()), Value::from(Vec::<Value>::new()), Value::Int(0)]),
        select_case("select non resource", "$r = [1]; $w = null; $e = null;", "$r, $w, $e, 0", || vec![Value::from(vec![Value::Int(1)]), Value::Null, Value::Null, Value::Int(0)]),
        select_case("select negative seconds", "$r = [STDIN]; $w = null; $e = null;", "$r, $w, $e, -1", || vec![Value::from(vec![memory()]), Value::Null, Value::Null, Value::Int(-1)]),
        select_case("select negative micro", "$r = [STDIN]; $w = null; $e = null;", "$r, $w, $e, 0, -1", || vec![Value::from(vec![memory()]), Value::Null, Value::Null, Value::Int(0), Value::Int(-1)]),
        select_case("select bad type", "$r = 'x'; $w = null; $e = null;", "$r, $w, $e, 0", || vec![s("x"), Value::Null, Value::Null, Value::Int(0)]),
        select_case("select too few", "$r = null; $w = null; $e = null;", "$r, $w, $e", || vec![Value::Null, Value::Null, Value::Null]),
    ]
}

fn stream_cases() -> Vec<Case> {
    let mut cases = Vec::new();
    let scan_input = "12 apples\\n34 pears\\n\\nlast one\\n";
    for format in ["%d %s", "%d", "%s %s", "%[a-z] %d", "%d%s", "%c"] {
        let format = format.to_owned();
        cases.push(custom(
            &format!("fscanf {format}"),
            format!(
                "(function(){{ $f = fopen('php://memory', 'r+'); fwrite($f, \"{scan_input}\"); rewind($f); $o = []; for ($i = 0; $i < 6; $i++) {{ $o[] = fscanf($f, '{format}'); }} return $o; }})()"
            ),
            move || {
                let handle = memory();
                run("fwrite", vec![handle.clone(), s("12 apples\n34 pears\n\nlast one\n")])?;
                run("rewind", vec![handle.clone()])?;
                let mut out = Vec::new();
                for _ in 0..6 {
                    out.push(run("fscanf", vec![handle.clone(), s(&format)])?);
                }
                Ok(Value::from(out))
            },
        ));
    }
    cases.push(call("fscanf", "'x', '%d'"));
    cases.push(call("fscanf", "'%d'"));
    for (algo, length) in [("sha256", "-1"), ("md5", "5"), ("sha1", "0"), ("crc32b", "1000"), ("sha512", "3")] {
        cases.push(custom(
            &format!("hash_update_stream {algo} {length}"),
            format!(
                "(function(){{ $c = hash_init('{algo}'); $m = fopen('php://memory', 'w+'); fwrite($m, 'hello world, this is a stream'); rewind($m); $a = hash_update_stream($c, $m, {length}); $b = hash_update_stream($c, $m); $d = hash_update_stream($c, $m); return [$a, $b, $d, hash_final($c)]; }})()"
            ),
            move || {
                let context = run("hash_init", vec![s(algo)])?;
                let handle = memory();
                run("fwrite", vec![handle.clone(), s("hello world, this is a stream")])?;
                run("rewind", vec![handle.clone()])?;
                let first = run("hash_update_stream", vec![context.clone(), handle.clone(), Value::Int(length.parse().unwrap())])?;
                let second = run("hash_update_stream", vec![context.clone(), handle.clone()])?;
                let third = run("hash_update_stream", vec![context.clone(), handle])?;
                Ok(Value::from(vec![first, second, third, run("hash_final", vec![context])?]))
            },
        ));
    }
    cases.push(call("hash_update_stream", "'x', 'y'"));
    cases.push(custom(
        "hash_update_stream bad stream",
        wrapped("hash_update_stream(hash_init('md5'), 'y')"),
        || run("hash_update_stream", vec![run("hash_init", vec![s("md5")])?, s("y")]),
    ));
    cases
}

fn directory_cases() -> Vec<Case> {
    let setup = || {
        let _ = std::fs::remove_dir_all(DIR);
        std::fs::create_dir_all(format!("{DIR}/dir/sub")).unwrap();
        for name in ["a.txt", "b.txt", "c.log"] {
            std::fs::write(format!("{DIR}/dir/{name}"), name).unwrap();
        }
    };
    setup();
    let path = format!("{DIR}/dir");
    let missing = format!("{DIR}/missing");
    let php_path = path.clone();
    let rust_path = path.clone();
    vec![
        custom(
            "dir read all",
            format!(
                "(function(){{ $d = dir('{php_path}'); $names = []; while (($e = $d->read()) !== false) {{ $names[] = $e; }} sort($names); $d->rewind(); $first = $d->read(); $open = is_resource($d->handle); $d->close(); return [get_class($d), $d->path, $open, $names, $first !== false]; }})()"
            ),
            move || {
                let object = run("dir", vec![s(&rust_path)])?;
                let mut names = Vec::new();
                loop {
                    let entry = block_on(object.call("read", vec![]))?;
                    if matches!(entry, Value::Bool(false)) {
                        break;
                    }
                    names.push(entry);
                }
                let mut texts: Vec<String> = names.iter().map(Value::to_php_string).collect();
                texts.sort();
                block_on(object.call("rewind", vec![]))?;
                let first = block_on(object.call("read", vec![]))?;
                block_on(object.call("close", vec![]))?;
                Ok(Value::from(vec![
                    s(object.object().map(|o| o.class()).unwrap_or("")),
                    object.prop("path"),
                    Value::Bool(true),
                    Value::from(texts.iter().map(|t| s(t)).collect::<Vec<_>>()),
                    Value::Bool(!matches!(first, Value::Bool(false))),
                ]))
            },
        ),
        custom(
            "dir missing",
            wrapped(&format!("dir('{missing}')")),
            {
                let missing = missing.clone();
                move || run("dir", vec![s(&missing)])
            },
        ),
        custom("dir no args", "dir()", || run("dir", vec![])),
        custom("dir too many", "dir('a', null, 3)", || run("dir", vec![s("a"), Value::Null, Value::Int(3)])),
        custom("dir bad type", "dir([])", || run("dir", vec![Value::from(Vec::<Value>::new())])),
    ]
}

struct Served {
    port: u16,
}

fn served() -> &'static Served {
    static SERVED: OnceLock<Served> = OnceLock::new();
    SERVED.get_or_init(|| {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                std::thread::spawn(move || {
                    let mut request = Vec::new();
                    let mut chunk = [0u8; 1024];
                    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                        match stream.read(&mut chunk) {
                            Ok(0) | Err(_) => return,
                            Ok(n) => request.extend_from_slice(&chunk[..n]),
                        }
                    }
                    let line = String::from_utf8_lossy(&request).lines().next().unwrap_or("").to_owned();
                    let path = line.split(' ').nth(1).unwrap_or("/").to_owned();
                    let response: &str = match path.as_str() {
                        "/ok" => "HTTP/1.1 200 OK\r\nX-Dup: a\r\nX-Dup: b\r\nX-Dup: c\r\nContent-Type: text/plain\r\nSet-Cookie: a=1\r\nSet-Cookie: b=2\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi",
                        "/redirect" => "HTTP/1.1 302 Found\r\nLocation: /ok\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        "/redirect2" => "HTTP/1.1 301 Moved Permanently\r\nLocation: /redirect\r\nX-Hop:  first\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        "/colon" => "HTTP/1.1 200 OK\r\nX-Value: a:b: c\r\nX-Empty:\r\nX-Spaced:    padded\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        _ => "HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found",
                    };
                    let _ = stream.write_all(response.as_bytes());
                });
            }
        });
        Served { port }
    })
}

fn headers_cases() -> Vec<Case> {
    let port = served().port;
    let mut cases = Vec::new();
    for path in ["ok", "redirect", "redirect2", "colon", "missing"] {
        for format in ["", ", 1", ", true", ", false"] {
            let url = format!("http://127.0.0.1:{port}/{path}");
            let php = format!("get_headers('{url}'{format})");
            let flag = format.contains("1") || format.contains("true");
            let label = format!("get_headers {path}{format}");
            cases.push(custom(&label, php, move || {
                let mut args = vec![s(&url)];
                if !format.is_empty() {
                    args.push(Value::Bool(flag));
                }
                run("get_headers", args)
            }));
        }
    }
    let url = format!("http://127.0.0.1:{port}/ok");
    let php_url = url.clone();
    cases.push(custom(
        "get_headers context",
        format!("get_headers('{php_url}', true, stream_context_create(['http' => ['method' => 'HEAD', 'header' => 'X-Test: 1']]))"),
        move || {
            let context = run("stream_context_create", vec![php_rt::arr!["http" => php_rt::arr!["method" => "HEAD", "header" => "X-Test: 1"]]])?;
            run("get_headers", vec![s(&url), Value::Bool(true), context])
        },
    ));
    cases.push(custom(
        "get_headers non url",
        wrapped("get_headers('/etc/hostname')"),
        || run("get_headers", vec![s("/etc/hostname")]),
    ));
    cases.push(call("get_headers", ""));
    cases.push(call("get_headers", "[]"));
    cases
}

pub fn cases() -> Vec<Case> {
    let mut all = encode_cases();
    all.extend(locale_cases());
    all.extend(select_cases());
    all.extend(stream_cases());
    all.extend(directory_cases());
    all.extend(headers_cases());
    all
}
