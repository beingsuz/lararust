use futures::executor::block_on;
use php_rt::builtins::{dispatch, dispatch_outs};
use php_rt::{Result, Value};

use crate::harness::{Case, call, parse_args, php_source};

const DIR: &str = "/tmp/php-rt-extra-system";

const IMAGES: &[(&str, &str)] = &[
    ("a.png", "89504e470d0a1a0a0000000d4948445200000005000000030802000000d45452af000000097048597300000ec400000ec401952b0e1b0000001249444154089963fcdfc1800c981818f0f2014801018ded7a67c00000000049454e44ae426082"),
    ("b.jpg", "ffd8ffe000104a46494600010100000100010000ffe1000a4578696600000000fffe000661626364ffc00011080003000503011100011100011100ffda0002ffd9"),
    ("b2.jpg", "ffd8ffc0000b08012c019001011100ffd9"),
    ("b4.jpg", "ffd8ffe000104a46494600010100000100010000ffc0001408000a001404011100011100011100011100ffd9"),
    ("b5.jpg", "ffd8ffc2000b0c0009000801011100ffd9"),
    ("c.gif", "47494638376105000300800000fc8a040000002c0000000005000300000203848f59003b"),
    ("d1.webp", "52494646220000005745425056503820160000003001009d012a010001000ec0fe25a400037000000000"),
    ("d2.webp", "524946461a000000574542505650384c0d0000002f00000010071011118888fe0700"),
    ("d3.webp", "524946461600000057454250565038580a00000010000000630000310000"),
    ("e.bmp", "424d63000000000000003600000028000000050000000300000001001800000000002d000000000000000000000000000000000000000088ff0088ff0088ff0088ff0088ff000088ff0088ff0088ff0088ff0088ff000088ff0088ff0088ff0088ff0088ff00"),
    ("f.png", "89504e470d0a1a0a0000000d49484452000000070000000401030000007808b73e00000003504c54450102030d8764d5000000097048597300000ec400000ec401952b0e1b0000000b494441540899636080000000080001af53ea220000000049454e44ae426082"),
    ("g.gif", "474946383761070004008000000102030000002c0000000007000400000204848fa95b003b"),
    ("h.bmp", "424d4c000000000000003a0000002800000007000000040000000100080001000000120000000000000000000000010000000000000003020100070000000700000007000000070000000001"),
    ("i.ico", "00000100010010200000010020000000000000000000"),
    ("k.png", "89504e470d0a1a0a0000000d4948445200000005000000030802000000d45452af000000097048597300000ec400000ec401952b0e1b0000001249444154089963fcdfc1800c981818f0f2014801018ded7a67c00000000049454e44ae426082"),
    ("p.psd", "38425053000100000000000000030000000a0000001400080003"),
    ("t.png", "89504e470d0a1a0a0000000d4948445200000005"),
    ("w.wbmp", "00000503"),
    ("x.tiff", "49492a0008000000020000010300010000000500000001010300010000000300000000000000"),
    ("z.bin", "4e4f54414e494d4147452d4e4f54414e494d4147452d4e4f54414e494d414745"),
];

fn run(name: &'static str, args: Vec<Value>) -> Result<Value> {
    block_on(dispatch(name, args))
}

fn s(text: &str) -> Value {
    Value::from(text)
}

fn custom(label: &str, php: impl Into<String>, rust: impl Fn() -> Result<Value> + 'static) -> Case {
    Case { label: label.to_owned(), php: php.into(), rust: Box::new(rust) }
}

fn hex_bytes(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
}

fn fixtures() {
    std::fs::create_dir_all(DIR).unwrap();
    for (name, hex) in IMAGES {
        std::fs::write(format!("{DIR}/{name}"), hex_bytes(hex)).unwrap();
    }
    for (name, data) in [
        ("note.txt", &b"hello world\nsecond line\n"[..]),
        ("script.php", b"<?php echo 1;\n"),
        ("empty.dat", b""),
        ("doc.pdf", b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n"),
        ("blob.bin", &[0, 1, 2, 3, 255, 254, 253, 0, 7, 8, 9, 10, 11, 200, 201, 202]),
        ("page.html", b"<!DOCTYPE html><html><body>x</body></html>"),
    ] {
        std::fs::write(format!("{DIR}/{name}"), data).unwrap();
    }
}

fn wrapped(expression: &str) -> String {
    format!(
        "(function(){{ set_error_handler(function($n, $s) {{ throw new ErrorException($s); }}); try {{ return {expression}; }} finally {{ restore_error_handler(); }} }})()"
    )
}

fn outs_case(name: &'static str, args: String, wrap: bool) -> Case {
    let php_args = php_source(&args);
    let expression = format!("(function(){{ $r = {name}({php_args}{}$p); return [$r, $p]; }})()", if args.is_empty() { "" } else { ", " });
    let php = if wrap { wrapped(&expression) } else { expression };
    let label = format!("{name}({args})");
    custom(&label, php, move || {
        let mut values = parse_args(&args);
        values.push(Value::Null);
        let mut slots = vec![Value::Null];
        let result = php_rt::builtins::dispatch_outs(name, &values, &mut slots)?;
        Ok(Value::from(vec![result, slots.remove(0)]))
    })
}

fn image_case(name: &'static str, file: &str, from_string: bool) -> Case {
    let file = file.to_owned();
    let path = format!("{DIR}/{file}");
    let (function, php_source) = if from_string {
        ("getimagesizefromstring", format!("file_get_contents('{path}')"))
    } else {
        ("getimagesize", format!("'{path}'"))
    };
    let php = wrapped(&format!("(function(){{ $r = {function}({php_source}, $info); return [$r, array_map('bin2hex', $info)]; }})()"));
    custom(&format!("{name}({file})"), php, move || {
        let argument = if from_string { Value::Str(php_rt::bytes::from_vec(std::fs::read(format!("{DIR}/{file}")).unwrap())) } else { s(&format!("{DIR}/{file}")) };
        let mut slots = vec![Value::Null];
        let result = dispatch_outs(function, &[argument, Value::Null], &mut slots)?;
        let info = run("array_map", vec![s("bin2hex"), slots.remove(0)]).unwrap_or_default();
        Ok(Value::from(vec![result, info]))
    })
}

fn memory_stream(php_setup: &str) -> String {
    format!("$f = fopen('php://memory', 'r+'); fwrite($f, {php_setup}); rewind($f);")
}

fn line_case(label: &str, data: &'static str, calls: &'static [&'static str]) -> Case {
    let php_calls: Vec<String> = calls.iter().map(|c| format!("stream_get_line($f, {c})")).collect();
    let php = wrapped(&format!("(function(){{ {} return [{}]; }})()", memory_stream(&php_source(data)), php_calls.join(", ")));
    custom(label, php, move || {
        let handle = run("fopen", vec![s("php://memory"), s("r+")])?;
        run("fwrite", vec![handle.clone(), parse_args(data).remove(0)])?;
        run("rewind", vec![handle.clone()])?;
        let mut out = Vec::new();
        for c in calls {
            let mut args = vec![handle.clone()];
            args.extend(parse_args(c));
            out.push(run("stream_get_line", args)?);
        }
        Ok(Value::from(out))
    })
}

fn each(name: &'static str, inputs: &[&str]) -> Vec<Case> {
    inputs.iter().map(|a| call(name, a)).collect()
}

pub fn cases() -> Vec<Case> {
    fixtures();
    let mut out = Vec::new();

    for args in [
        "'World', 'Word'", "'', ''", "'a', ''", "'abc', 'abc'", "'Hello World', 'Hallo Welt'", "'PHP IS GREAT', 'WITH MYSQL'", "'WITH MYSQL', 'PHP IS GREAT'", "'aaaa', 'aa'",
        "'日本語', '日本'", "\"a\\xffb\", \"a\\xfeb\"", "'similar', 'simile'", "'abcdef', 'fedcba'", "'xyxyxy', 'yxyxyx'",
    ] {
        out.push(outs_case("similar_text", args.to_owned(), false));
    }
    out.extend(each("stripslashes", &[
        r#"'a\\b'"#, r#"'a\'b'"#, r#""a\0b""#, r#"'trailing\\'"#, "''", "'no slashes'", r#"'\\\\'"#, r#"'\n'"#, r#""\\\"""#, r#"'\0'"#, r#"'a\\\\'"#,
    ]));
    out.extend(each("stripcslashes", &[
        r#"'a\nb'"#, r#"'\x41\x4a\x4'"#, r#"'\101\60\7'"#, r#"'\\q'"#, r#"'\a\b\f\r\t\v'"#, r#"'\0\08\777'"#, r#"'tail\\'"#, r#"'\xZ'"#, "''", r#"'\q\w'"#,
        r#"'\x'"#, r#"'\xg1'"#, r#"'\1234'"#, r#"'a\\nb'"#,
    ]));
    out.extend(each("chunk_split", &[
        "'abcdefg', 3", "'abcdefg', 3, '-'", "'abc'", "'abc', 10", "'', 2, '|'", "'abcdef', 2, '|'", "'abcdef', 0", "'abcdef', -1", "'abcdef', 6", "'abcdef', 7", "'日本語', 2, '#'",
        "\"\\xff\\xfe\\xfd\", 1, '.'", "'abc', 1, ''",
    ]));
    out.extend(each("quoted_printable_encode", &[
        "''", "'plain text'", "'caf\\u{e9}'", "'a=b'", "\"line1\\r\\nline2\\nline3\"", "'trailing space \\r\\nx'", "'tab\\ttab'", "\"\\x00\\x01\\x7f\"", "str_repeat('a', 100)", "'h\\u{e9}llo=w\\u{f6}rld \\r\\n trailing '",
        "'\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}\\u{20ac}'",
        "'ends with space '", "'cr\\rx'", "\"a\\r\\n\"", "'='",
    ].iter().map(|c| *c).filter(|c| !c.contains("str_repeat")).collect::<Vec<_>>()));
    out.push(custom("quoted_printable_encode(long)", "quoted_printable_encode(str_repeat('a', 160) . ' ' . str_repeat('b=', 40))", || {
        run("quoted_printable_encode", vec![Value::Str(format!("{} {}", "a".repeat(160), "b=".repeat(40)))])
    }));
    out.push(custom("quoted_printable_encode(utf8 long)", "quoted_printable_encode(str_repeat(\"\\u{e9}\", 60))", || {
        run("quoted_printable_encode", vec![Value::Str("\u{e9}".repeat(60))])
    }));
    out.extend(each("quoted_printable_decode", &[
        "''", "'plain'", "'h=C3=A9llo'", "'a=3Db'", "\"soft=\\r\\nbreak\"", "\"soft=\\nbreak\"", "\"soft=  \\r\\nbreak\"", "'bad=zz'", "'bad=4'", "'end='", "'end=  '", "'=41=42=4a=4A'", "'x=\\ty'", "\"=\\rx\"",
        "\"a\\0b\"", "'=3d=3D'", "\"=\\r\\n=\\r\\n\"",
    ]));
    out.extend(each("utf8_encode", &["''", "'abc'", "\"\\xe9\\xff\\x80\"", "\"a\\x00b\"", "'\\u{e9}'"]));
    out.extend(each("utf8_decode", &[
        "''", "'abc'", "'\\u{e9}'", "'\\u{20ac}'", "'a\\u{e9}b\\u{20ac}c\\u{1f600}'", "\"\\xff\"", "\"\\xc3\"", "\"\\xc3(\"", "\"\\xe2\\x82\"", "\"\\xe2(\\x82\"", "\"\\xf0\\x9f\\x98\"", "\"\\xf0\\x9f(\\x98\"",
        "\"\\xc0\\x80\"", "\"\\xed\\xa0\\x80\"", "\"\\xf4\\x90\\x80\\x80\"", "\"\\x80\"", "\"\\xe0\\x80\\x80\"", "\"\\xf8\\x88\\x80\\x80\\x80\"", "\"a\\xc3\"", "\"\\xc3\\xa9\\xc3\\xa9\"",
    ]));

    out.extend(each("base_convert", &[
        "'ff', 16, 2", "'255', 10, 16", "'zz', 36, 10", "'0xff', 16, 10", "'0b101', 2, 10", "'0o17', 8, 10", "'', 16, 10", "'-ff', 16, 10", "'FF', 16, 10", "'ffffffffffffffff', 16, 10",
        "'ffffffffffffffffff', 16, 10", "'7fffffffffffffff', 16, 10", "'8000000000000000', 16, 2", "'ff', 1, 10", "'ff', 16, 37", "'ff', 16, 1", "'12', 3, 36", "'9', 8, 10", "255, 10, 16",
        "'1e3', 10, 10", "' 12', 10, 10", "'zzzzzzzzzzzzzzzz', 36, 36", "'zzzzzzzzzzzzzzzz', 36, 2", "[], 10, 10", "'1'", "'a.b', 16, 10",
    ]));
    out.extend(each("bindec", &["'101'", "'0b101'", "''", "'2'", "'1111111111111111111111111111111111111111111111111111111111111111'", "'111111111111111111111111111111111111111111111111111111111111111'", "'1 0 1'", "101", "true", "[]"]));
    out.extend(each("octdec", &["'17'", "'0o17'", "'777777777777777777777'", "'1777777777777777777777'", "'8'", "''", "'-7'", "17", "null"]));
    out.extend(each("decbin", &["0", "5", "255", "-1", "PHP_INT_MAX", "PHP_INT_MIN", "'12'", "1.9", "'x'", "[]", "true", "null"]));
    out.extend(each("decoct", &["0", "8", "64", "-1", "PHP_INT_MAX", "PHP_INT_MIN", "'12'", "1.9", "'x'", "[]"]));
    for name in ["tan", "asin", "acos", "atan", "sinh", "cosh", "tanh", "asinh", "acosh", "atanh", "exp", "expm1", "log10", "log1p"] {
        out.extend(each(name, &[
            "0", "1", "-1", "0.5", "-0.5", "2", "10", "100", "710", "-745", "1e-10", "1.5707963267948966", "3.141592653589793", "INF", "-INF", "NAN", "'2'", "'x'", "[]", "true", "null", "", "1, 2", "-0.0", "0.999999",
        ]));
    }
    out.extend(each("log", &[
        "8, 2", "100, 10", "M_PI", "1", "0", "-1", "8, 0", "8, -1", "8, 1", "8, 3", "27, 3", "1000, 10", "2.5, 1.5", "8, 2.0", "'8', '2'", "INF", "INF, 2", "8, INF", "NAN", "8, NAN", "[]", "", "1, 2, 3", "0.5, 0.5",
        "exp(1)", "7, 7",
    ].iter().copied().filter(|c| *c != "M_PI" && *c != "exp(1)").collect::<Vec<_>>()));
    out.extend(each("hypot", &["3, 4", "0, 0", "-3, -4", "1e200, 1e200", "INF, NAN", "NAN, 1", "'3', '4'", "1", "[], 1", "5, 12.5"]));
    out.extend(each("fdiv", &["1, 0", "-1, 0", "0, 0", "10, 4", "7, 2", "-0.0, 1", "1, -0.0", "'9', '3'", "1", "INF, INF", "[], 1", "PHP_INT_MAX, 1", "5, 0.5", "NAN, 1"]));
    out.extend(each("pi", &["", "1"]));
    out.extend(each("intdiv", &["7, 2", "-7, 2", "7, 0", "PHP_INT_MIN, -1"]));

    out.push(custom(
        "hrtime_shapes",
        "(function(){ $a = hrtime(); $n = hrtime(true); return [count($a), gettype($a[0]), gettype($a[1]), gettype($n), $a[1] >= 0 && $a[1] < 1000000000, $n > 0]; })()",
        || {
            let a = run("hrtime", vec![])?;
            let n = run("hrtime", vec![Value::Bool(true)])?;
            let ty = |v: Value| run("gettype", vec![v]);
            Ok(Value::from(vec![
                Value::Int(a.to_array().len() as i64),
                ty(a.index(0))?,
                ty(a.index(1))?,
                ty(n.clone())?,
                Value::Bool(a.index(1).to_int() >= 0 && a.index(1).to_int() < 1_000_000_000),
                Value::Bool(n.to_int() > 0),
            ]))
        },
    ));
    out.push(custom(
        "gettimeofday_shapes",
        "(function(){ $a = gettimeofday(); $f = gettimeofday(true); return [array_keys($a), array_map('gettype', $a), gettype($f), abs($f - microtime(true)) < 5, $a['minuteswest'], $a['dsttime']]; })()",
        || {
            let a = run("gettimeofday", vec![])?;
            let f = run("gettimeofday", vec![Value::Bool(true)])?;
            let keys = run("array_keys", vec![a.clone()])?;
            let types = run("array_map", vec![s("gettype"), a.clone()])?;
            let micro = run("microtime", vec![Value::Bool(true)])?.to_float();
            Ok(Value::from(vec![keys, types, run("gettype", vec![f.clone()])?, Value::Bool((f.to_float() - micro).abs() < 5.0), a.index("minuteswest"), a.index("dsttime")]))
        },
    ));
    out.push(custom("getmypid_type", "[gettype(getmypid()), getmypid() > 0]", || {
        let pid = run("getmypid", vec![])?;
        Ok(Value::from(vec![run("gettype", vec![pid.clone()])?, Value::Bool(pid.to_int() > 0)]))
    }));
    out.push(custom("gethostname_type", "[gettype(gethostname()), gethostname() !== '']", || {
        let host = run("gethostname", vec![])?;
        Ok(Value::from(vec![run("gettype", vec![host.clone()])?, Value::Bool(!host.to_php_string().is_empty())]))
    }));
    out.extend(each("sleep", &["0", "-1", "'x'", "[]"]));
    out.extend(each("time_nanosleep", &["0, 1000", "-1, 0", "0, -1", "0, 1000000000", "0, 999999999", "'a', 0"].iter().copied().filter(|c| !c.contains("999999999")).collect::<Vec<_>>()));
    out.push(custom(
        "error_log_file",
        "(function(){ $f = '/tmp/php-rt-extra-errlog'; @unlink($f); $r = [error_log('hello', 3, $f), error_log(\"a\\n\", 3, $f), file_get_contents($f)]; unlink($f); return $r; })()",
        || {
            let f = "/tmp/php-rt-extra-errlog";
            let _ = std::fs::remove_file(f);
            let r = vec![
                run("error_log", vec![s("hello"), Value::Int(3), s(f)])?,
                run("error_log", vec![s("a\n"), Value::Int(3), s(f)])?,
                run("file_get_contents", vec![s(f)])?,
            ];
            let _ = std::fs::remove_file(f);
            Ok(Value::from(r))
        },
    ));
    out.push(custom("error_log_failure", wrapped("error_log('x', 3, '/nonexistent-dir/x.log')"), || run("error_log", vec![s("x"), Value::Int(3), s("/nonexistent-dir/x.log")])));
    out.push(custom("error_log_email", "error_log('x', 1)", || run("error_log", vec![s("x"), Value::Int(1)])));
    out.push(custom("error_clear_last", "error_clear_last()", || run("error_clear_last", vec![])));
    out.push(custom("spl_autoload_functions", "spl_autoload_functions()", || run("spl_autoload_functions", vec![])));
    out.push(custom("get_included_files_type", "is_array(get_included_files())", || Ok(Value::Bool(run("get_included_files", vec![])?.as_array().is_some()))));
    out.push(custom(
        "get_declared_classes_contains",
        "(function(){ $c = get_declared_classes(); return [in_array('stdClass', $c), in_array('ArrayObject', $c), in_array('Exception', $c), in_array('NoSuchClassAnywhere', $c), in_array('Countable', $c)]; })()",
        || {
            let all = run("get_declared_classes", vec![])?;
            let has = |name: &str| run("in_array", vec![s(name), all.clone()]);
            Ok(Value::from(vec![has("stdClass")?, has("ArrayObject")?, has("Exception")?, has("NoSuchClassAnywhere")?, has("Countable")?]))
        },
    ));
    out.push(custom("get_declared_interfaces_contains", "(function(){ $c = get_declared_interfaces(); return [in_array('Countable', $c), in_array('stdClass', $c)]; })()", || {
        let all = run("get_declared_interfaces", vec![])?;
        Ok(Value::from(vec![run("in_array", vec![s("Countable"), all.clone()])?, run("in_array", vec![s("stdClass"), all])?]))
    }));
    out.extend(each("get_mangled_object_vars", &["5", "'x'", "[]", "null"]));
    out.push(custom("syslog_family", "[openlog('x', LOG_PID, LOG_USER), syslog(LOG_INFO, 'hello'), closelog()]", || {
        Ok(Value::from(vec![
            run("openlog", vec![s("x"), Value::Int(1), Value::Int(8)])?,
            run("syslog", vec![Value::Int(6), s("hello")])?,
            run("closelog", vec![])?,
        ]))
    }));
    out.push(custom(
        "constants",
        "[LOG_EMERG, LOG_ERR, LOG_DEBUG, LOG_USER, LOG_LOCAL7, LOG_PID, LOG_PERROR, IMAGETYPE_GIF, IMAGETYPE_PNG, IMAGETYPE_BMP, IMAGETYPE_WEBP, IMAGETYPE_ICO, IMAGETYPE_WBMP, HASH_HMAC]",
        || {
            let names = ["LOG_EMERG", "LOG_ERR", "LOG_DEBUG", "LOG_USER", "LOG_LOCAL7", "LOG_PID", "LOG_PERROR", "IMAGETYPE_GIF", "IMAGETYPE_PNG", "IMAGETYPE_BMP", "IMAGETYPE_WEBP", "IMAGETYPE_ICO", "IMAGETYPE_WBMP", "HASH_HMAC"];
            Ok(Value::from(names.iter().map(|n| php_rt::constant(n).map(Value::Int).unwrap_or_default()).collect::<Vec<_>>()))
        },
    ));
    out.extend(each("escapeshellcmd", &[
        "'ls -la'", "'echo \"hi\"'", "\"echo 'hi'\"", "\"a'b\\\"c ; ls \\\"x\\\" 'y' #~\"", "\"echo 'unpaired\"", "'a&b|c;d`e`f$g'", "'*?[]{}()<>^~'", "\"line\\nbreak\"", "'back\\\\slash'", "''", "\"a\\0b\"",
        "'\"one\" \"two\"'", "\"'one' 'two'\"", "\"'\\\"'\"", "'caf\\u{e9} #x'", "'#!/bin/sh'",
    ]));
    out.extend(each("shell_exec", &["'echo hi'", "'printf \"a\\\\nb\"'", "'true'", "'exit 3'", "''", "'printf \"\\\\377\\\\376\"'", "'echo -n x'", "[]"]));
    for command in ["'echo hi'", "'printf abc'", "'true'", "'exit 3'", "''", "'printf \"\\\\377\"'"] {
        let php = format!("(function(){{ ob_start(); $r = passthru({command}, $rc); return [$r, $rc, ob_get_clean()]; }})()");
        out.push(custom(&format!("passthru({command})"), php, move || {
            php_rt::sapi::take_output();
            let mut args = parse_args(command);
            args.push(Value::Null);
            let mut slots = vec![Value::Null];
            let result = dispatch_outs("passthru", &args, &mut slots)?;
            Ok(Value::from(vec![result, slots.remove(0), Value::Str(php_rt::sapi::take_output())]))
        }));
    }
    out.extend(each("inet_pton", &[
        "'127.0.0.1'", "'0.0.0.0'", "'255.255.255.255'", "'::1'", "'::'", "'2001:db8::ff00:42:8329'", "'::ffff:1.2.3.4'", "'1:2:3:4:5:6:7:8'", "'1.2.3'", "'256.1.1.1'", "'x'", "''", "'1.2.3.4.5'", "'fe80::1%eth0'", "'01.2.3.4'", "[]",
    ]));
    out.extend(each("inet_ntop", &[
        "\"\\x7f\\x00\\x00\\x01\"", "\"\\x00\\x00\\x00\\x00\"", "\"\\xff\\xff\\xff\\xff\"", "'abc'", "''", "\"\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x01\"",
        "\"\\x20\\x01\\x0d\\xb8\\x00\\x00\\x00\\x00\\x00\\x00\\xff\\x00\\x00\\x42\\x83\\x29\"", "\"\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\xff\\xff\\x01\\x02\\x03\\x04\"", "\"\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\"",
        "\"\\x20\\x01\\x00\\x00\\x00\\x01\\x00\\x00\\x00\\x01\\x00\\x00\\x00\\x01\\x00\\x00\"", "'12345'", "[]",
    ]));
    out.extend(each("is_uploaded_file", &["'/tmp/nonexistent'", "'/etc/hostname'", "''", "[]"]));
    out.extend(each("move_uploaded_file", &["'/etc/hostname', '/tmp/php-rt-extra-moved'", "'', ''", "'/nonexistent', '/tmp/x'"]));
    for file in ["a.png", "c.gif", "note.txt", "script.php", "empty.dat", "doc.pdf", "blob.bin", "page.html", "e.bmp", "b.jpg"] {
        let path = format!("{DIR}/{file}");
        out.push(custom(&format!("mime_content_type({file})"), format!("mime_content_type('{path}')"), move || run("mime_content_type", vec![s(&path)])));
    }
    out.push(custom("mime_content_type(dir)", format!("mime_content_type('{DIR}')"), || run("mime_content_type", vec![s(DIR)])));
    out.push(custom("mime_content_type(empty)", "mime_content_type('')", || run("mime_content_type", vec![s("")])));
    out.push(custom("mime_content_type(missing)", wrapped("mime_content_type('/nonexistent/file')"), || run("mime_content_type", vec![s("/nonexistent/file")])));

    for file in ["a.png", "b.jpg", "b2.jpg", "b4.jpg", "b5.jpg", "c.gif", "d1.webp", "d2.webp", "d3.webp", "e.bmp", "f.png", "g.gif", "h.bmp", "i.ico", "p.psd", "t.png", "w.wbmp", "x.tiff", "z.bin"] {
        out.push(image_case("getimagesize", file, false));
        out.push(image_case("getimagesizefromstring", file, true));
    }
    out.push(custom("getimagesize(missing)", wrapped("getimagesize('/nonexistent/img.png')"), || {
        dispatch_outs("getimagesize", &[s("/nonexistent/img.png"), Value::Null], &mut [Value::Null])
    }));
    out.push(custom("getimagesize(empty)", wrapped("getimagesize('')"), || dispatch_outs("getimagesize", &[s("")], &mut [Value::Null])));
    for length in [0usize, 1, 2, 3, 4, 7, 11, 12, 13] {
        let php = wrapped(&format!("getimagesizefromstring(str_repeat(\"\\x00\", {length}))"));
        out.push(custom(&format!("getimagesizefromstring(zeros {length})"), php, move || {
            dispatch_outs("getimagesizefromstring", &[Value::Str("\0".repeat(length)), Value::Null], &mut [Value::Null])
        }));
    }
    for (prefix, label) in [("G", "G"), ("GI", "GI"), ("II*", "II*"), ("BM", "BM"), ("abc", "abc"), ("abcdefg", "abcdefg"), ("abcdefghijk", "abcdefghijk")] {
        let php = wrapped(&format!("getimagesizefromstring('{prefix}')"));
        out.push(custom(&format!("getimagesizefromstring(text {label})"), php, move || {
            dispatch_outs("getimagesizefromstring", &[Value::from(prefix), Value::Null], &mut [Value::Null])
        }));
    }
    out.push(line_case("stream_get_line_delims", "\"line1\\nline2\\r\\nline3||line4\"", &["100, \"\\n\"", "100, \"\\r\\n\"", "100, '||'", "100, '||'", "100, '||'"]));
    out.push(line_case("stream_get_line_limits", "'abcdefghij'", &["3", "3, 'd'", "0", "1"]));
    out.push(line_case("stream_get_line_eof_delim", "\"ab\\n\"", &["3, \"\\n\"", "3, \"\\n\""]));
    out.push(line_case("stream_get_line_negative", "'x'", &["-1"]));
    out.push(line_case("stream_get_line_one", "'x'", &["1, 'x'", "5"]));
    out.push(line_case("stream_get_line_edge", "'abcx'", &["3, 'x'", "5, 'x'"]));
    out.push(line_case("stream_get_line_multibyte", "'a--b--c'", &["10, '--'", "10, '--'", "10, '--'", "10, '--'"]));
    out.push(line_case("stream_get_line_no_ending", "'abc'", &["2", "2", "2"]));
    out.push(line_case("stream_get_line_long_ending", "'abc'", &["2, 'bcd'", "5, 'bcd'"]));
    out.push(line_case("stream_get_line_binary", "\"a\\x00b\\xffc\"", &["10, \"\\x00\"", "10, \"\\xff\"", "10"]));

    let tmp_php = "(function(){ $t = tmpfile(); return $t; })()";
    let _ = tmp_php;
    for (label, open_php, open_args) in [
        ("memory", "fopen('php://memory', 'r+')", vec![s("php://memory"), s("r+")]),
        ("temp", "fopen('php://temp', 'r+')", vec![s("php://temp"), s("r+")]),
        ("file", "fopen('/etc/hostname', 'r')", vec![s("/etc/hostname"), s("r")]),
    ] {
        let php = format!(
            "(function(){{ $f = {open_php}; return [stream_set_blocking($f, true), stream_set_blocking($f, false), stream_set_timeout($f, 5), stream_set_timeout($f, 5, 100), stream_set_write_buffer($f, 0), stream_set_write_buffer($f, 4096), stream_set_read_buffer($f, 0), stream_set_chunk_size($f, 100), stream_set_chunk_size($f, 8192), stream_set_chunk_size($f, 1)]; }})()"
        );
        out.push(custom(&format!("stream_set_stubs({label})"), php, move || {
            let handle = run("fopen", open_args.clone())?;
            let h = || handle.clone();
            Ok(Value::from(vec![
                run("stream_set_blocking", vec![h(), Value::Bool(true)])?,
                run("stream_set_blocking", vec![h(), Value::Bool(false)])?,
                run("stream_set_timeout", vec![h(), Value::Int(5)])?,
                run("stream_set_timeout", vec![h(), Value::Int(5), Value::Int(100)])?,
                run("stream_set_write_buffer", vec![h(), Value::Int(0)])?,
                run("stream_set_write_buffer", vec![h(), Value::Int(4096)])?,
                run("stream_set_read_buffer", vec![h(), Value::Int(0)])?,
                run("stream_set_chunk_size", vec![h(), Value::Int(100)])?,
                run("stream_set_chunk_size", vec![h(), Value::Int(8192)])?,
                run("stream_set_chunk_size", vec![h(), Value::Int(1)])?,
            ]))
        }));
    }
    out.push(custom("stream_set_chunk_size(0)", wrapped("stream_set_chunk_size(fopen('php://memory', 'r'), 0)"), || {
        run("stream_set_chunk_size", vec![run("fopen", vec![s("php://memory"), s("r")])?, Value::Int(0)])
    }));
    out.push(custom("stream_set_blocking(non-resource)", wrapped("stream_set_blocking(5, true)"), || run("stream_set_blocking", vec![Value::Int(5), Value::Bool(true)])));
    out.push(custom("stream_get_line(closed)", wrapped("(function(){ $f = fopen('php://memory', 'r'); fclose($f); return stream_get_line($f, 5); })()"), || {
        let handle = run("fopen", vec![s("php://memory"), s("r")])?;
        run("fclose", vec![handle.clone()])?;
        run("stream_get_line", vec![handle, Value::Int(5)])
    }));

    out.extend(each("preg_filter", &[
        "'/a/', 'b', ['a', 'c', 'ca']", "'/a/', 'b', 'xyz'", "'/a/', 'b', 'xax'", "['/a/', '/x/'], ['b', 'y'], ['k1' => 'xa', 'k2' => 'zz']", "'/a/', 'a', 'a'", "'/(\\\\d+)/', '[$1]', ['a1', 'b', 'c22']",
        "'/a/', 'b', 'aaa', 2", "'/a/', 'b', ['aaa', 'a'], 1", "'/[/', 'b', 'a'", "['/a/', '/b/'], 'X', 'ab'", "['/a/', '/b/'], ['X'], 'ab'", "'/a/u', 'b', \"\\xff\"", "'/a/', 'b', []", "'/a/', ['b'], 'a'",
        "'/x/', 'y', ['a' => 'a', 'b' => 'b']", "'/a/'", "'/a/', 'b', 5", "'/5/', 'x', 5",
    ]));
    out.extend(each("preg_replace_callback_array", &[
        "['/a/' => @first_upper, '/b/' => @bracket], 'aabb'", "['/(a)/' => @bracket], ['xa', 'b', 'aa']", "['/a/' => @first_upper], 'aaa', 2", "[], 'abc'", "['/a/' => @first_upper, '/A/' => @bracket], 'a'",
        "['/a/' => 'strtoupper'], 'abc'", "['/a/' => 'no_such_function'], 'abc'", "['/[/' => @first_upper], 'abc'", "['/x/' => @first_upper], 'abc'", "'x', 'y'", "['/(a)(b)?/' => @count_groups], 'ab a'",
        "['/a/' => @first_upper], ['k' => 'a', 'j' => 'b']", "['/a/' => @throws], 'a'",
    ]));
    out.extend(each("array_intersect_ukey", &[
        "['a' => 1, 'b' => 2, 'c' => 3], ['A' => 1, 'c' => 9], 'strcasecmp'", "['a' => 1, 'b' => 2], ['b' => 5, 'z' => 1], @cmp", "['a' => 1], ['b' => 1], @cmp", "[], [], @cmp",
        "['x' => 1, 'y' => 2, 'z' => 3], ['x' => 0], ['z' => 0], 'strcmp'", "[1, 2, 3], [1 => 'a', 2 => 'b'], @cmp", "['a' => 1], @cmp", "['a' => 1], ['a' => 2]", "5, ['a' => 1], @cmp",
        "['a' => 1, 'b' => 2], ['b' => 1, 'a' => 2], @rcmp",
    ]));
    out
}

#[test]
fn image_uploaded_and_moved_files_follow_the_php_temp_naming_rule() {
    use php_rt::builtins::{is_uploaded_file, move_uploaded_file};
    let temp = std::env::temp_dir();
    let pid = std::process::id();
    let upload = temp.join(format!("phpUPLOAD{pid}"));
    let other = temp.join(format!("notphp{pid}"));
    let target = temp.join(format!("moved-upload-{pid}"));
    std::fs::write(&upload, b"payload").unwrap();
    std::fs::write(&other, b"payload").unwrap();
    assert!(is_uploaded_file(&[s(&upload.display().to_string())]).unwrap().truthy());
    assert!(!is_uploaded_file(&[s(&other.display().to_string())]).unwrap().truthy());
    assert!(!is_uploaded_file(&[s(&format!("{}/php-missing-{pid}", temp.display()))]).unwrap().truthy());
    assert!(!move_uploaded_file(&[s(&other.display().to_string()), s(&target.display().to_string())]).unwrap().truthy());
    assert!(other.exists());
    assert!(move_uploaded_file(&[s(&upload.display().to_string()), s(&target.display().to_string())]).unwrap().truthy());
    assert!(!upload.exists());
    assert_eq!(std::fs::read(&target).unwrap(), b"payload");
    let _ = std::fs::remove_file(other);
    let _ = std::fs::remove_file(target);
}
