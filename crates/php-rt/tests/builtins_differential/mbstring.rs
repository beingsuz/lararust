use crate::harness::{Case, call};

const VALID: &[&str] = &[
    r#"'Hello World'"#,
    r#"''"#,
    r#"'ABC def'"#,
    r#"'ΑΣ ΑΣΑ ΟΔΥΣΣΕΥΣ'"#,
    r#"'ΟΔΥΣΣΕΥΣ. ΑΣ, ΣΑ'"#,
    r#"'İstanbul Iİıi'"#,
    r#"'straße STRASSE ẞ'"#,
    r#"'ﬁ ﬂ ﬃ ǆ ǅ Ǆ ŉ ǰ ΐ'"#,
    r#"'日本語テキスト'"#,
    r#"'😀 emoji'"#,
    r#""e\u{301} a\u{308}""#,
    r#"'ΣΑΣ Σ Σ.'"#,
    r#"'ὈΔΥΣΣΕΎΣ ᾈ ᾳ'"#,
    r#"'ǅungla'"#,
    r#"'ALL CAPS and lower'"#,
    r#"'  spaced  '"#,
    r#"'élève Ünïcödé Ñandú'"#,
    r#"'Привет Мир'"#,
    r#"'ԱԲԳ և'"#,
    r#"'ß'"#,
    r#"'ʰb ʻa'"#,
    r#"'o\'neil john\'s it\'s 3rd a-b'"#,
    r#"'hello wORLD fOO-bar baz_qux'"#,
    r#""line1\nline2\ttab""#,
    r#"'ｆｕｌｌｗｉｄｔｈ ＡＢＣ'"#,
    r#"'한국어 한글'"#,
    r#"'ΑΣ‍Σ'"#,
];

const INVALID: &[&str] = &[
    r#""a\xffb""#,
    r#""\xE3\x81x""#,
    r#""\xC0\x80""#,
    r#""\xED\xA0\x80""#,
    r#""\xF0\x9F\x98""#,
    r#""ab\xE3""#,
    r#""\xE3\x81\x82\xE3\x81""#,
    r#""\x80""#,
    r#""\xF4\x90\x80\x80x""#,
    r#""\xE0\x80\x80""#,
];

const LATIN: &[&str] = &[r#""caf\xe9""#, r#""\x80\x81\x9f\xa0\xff""#, r#""abc""#, r#""\xe4\xf6\xfc\xdf""#];

fn each(name: &'static str, inputs: &[&str]) -> Vec<Case> {
    inputs.iter().map(|a| call(name, a)).collect()
}

fn each_enc(name: &'static str, inputs: &[&str], encodings: &[&str]) -> Vec<Case> {
    let mut out = Vec::new();
    for input in inputs {
        for enc in encodings {
            out.push(call(name, &format!("{input}, {enc}")));
        }
    }
    out
}

fn seq(label: &str, steps: &[(&'static str, &str)]) -> Case {
    let steps: Vec<(&'static str, String)> = steps.iter().map(|(n, a)| (*n, (*a).to_owned())).collect();
    let php_steps: String = steps.iter().map(|(n, a)| format!("$o[]={n}({});", crate::harness::php_source(a))).collect();
    Case {
        label: format!("seq {label}"),
        php: format!("(function(){{ $o=[]; {php_steps} return $o; }})()"),
        rust: Box::new(move || {
            let mut out = Vec::new();
            for (name, args) in &steps {
                out.push(futures::executor::block_on(php_rt::builtins::dispatch(name, crate::harness::parse_args(args)))?);
            }
            Ok(php_rt::Value::from(out))
        }),
    }
}

fn case_functions() -> Vec<Case> {
    let mut out = Vec::new();
    for name in ["mb_strtolower", "mb_strtoupper", "mb_ucfirst", "mb_lcfirst"] {
        out.extend(each(name, VALID));
        out.extend(each(name, INVALID));
    }
    for mode in 0..8 {
        for text in VALID.iter().chain(INVALID.iter()) {
            out.push(call("mb_convert_case", &format!("{text}, {mode}")));
        }
    }
    for mode in ["MB_CASE_UPPER", "MB_CASE_LOWER", "MB_CASE_TITLE", "MB_CASE_FOLD", "MB_CASE_UPPER_SIMPLE", "MB_CASE_LOWER_SIMPLE", "MB_CASE_TITLE_SIMPLE", "MB_CASE_FOLD_SIMPLE"] {
        out.push(call("mb_convert_case", &format!("'ǆ ß ﬁ Σ', {mode}")));
    }
    for bad in ["8", "-1", "100"] {
        out.push(call("mb_convert_case", &format!("'a', {bad}")));
    }
    for enc in ["'ISO-8859-1'", "'ASCII'", "'UTF-16LE'", "'Windows-1252'", "'nope'", "null", "'UTF-8'"] {
        out.push(call("mb_strtoupper", &format!(r#""caf\xe9 stra\xdfe", {enc}"#)));
        out.push(call("mb_strtolower", &format!(r#""CAF\xc9 \xd6", {enc}"#)));
        out.push(call("mb_convert_case", &format!(r#""caf\xe9 \xff", MB_CASE_TITLE, {enc}"#)));
    }
    out
}

fn length_functions() -> Vec<Case> {
    let mut out = Vec::new();
    for name in ["mb_strlen", "mb_strwidth", "mb_check_encoding", "mb_scrub", "mb_str_split", "mb_trim", "mb_ltrim", "mb_rtrim"] {
        out.extend(each(name, VALID));
        out.extend(each(name, INVALID));
    }
    let encodings = ["'UTF-8'", "'ASCII'", "'ISO-8859-1'", "'latin1'", "'Windows-1252'", "'8bit'", "'7bit'", "'UTF-16'", "'UTF-16BE'", "'UTF-16LE'", "'UCS-2'", "'UCS-2LE'", "'UTF-32'", "'UCS-4BE'", "'ISO-8859-5'", "'KOI8-R'", "'nope'", "'utf8'", "'US-ASCII'"];
    for name in ["mb_strlen", "mb_strwidth", "mb_check_encoding", "mb_scrub", "mb_str_split"] {
        out.extend(each_enc(name, &["'Hello'", r#""h\xe9llo""#, r#""\xff\xfeA\0B\0""#, r#""\0A\0B\0C""#, r#""\xd8\x3d\xde\x00""#, r#""\xd8\x3d""#, r#""\0\0\0A\0\0\0B""#, r#""\0\0\0""#, "'日本語'"], &encodings));
    }
    out.extend(each_enc("mb_strlen", LATIN, &encodings));
    out.push(call("mb_strlen", "[]"));
    out.push(call("mb_strlen", "123"));
    out.push(call("mb_strlen", "null"));
    out.push(call("mb_strlen", "'a', 'x'"));
    out.push(call("mb_strlen", ""));
    out.push(call("mb_strlen", "'a', 'UTF-8', 1"));
    out
}

fn substr_functions() -> Vec<Case> {
    let mut out = Vec::new();
    let texts = ["'日本語テキスト'", "'ΑΣ ΑΣΑ'", "'abc'", "''", "'😀a😀'", r#""a\xffb\xE3\x81x""#, r#""\xE3\x81\x82\xE3""#];
    let ranges = ["0", "1", "2, 2", "-2", "-3, 2", "1, -1", "-100, 2", "100", "0, 0", "0, null", "-1, -1", "2, -100", "3, 100", "1, -2, 'UTF-8'", "0, 2, null", "-2, null, 'UTF-8'"];
    for text in texts {
        for range in ranges {
            out.push(call("mb_substr", &format!("{text}, {range}")));
        }
    }
    let enc_texts = ["'abcdef'", r#""h\xe9llo w\xf6rld""#, r#""\xff\xfeA\0B\0C\0D\0""#, r#""\0A\0B\0C\0D""#, r#""\xd8\x3d\xde\x00\0A""#, r#""\0\0\0A\0\0\0B\0\0\0C""#];
    for text in enc_texts {
        for enc in ["'UTF-8'", "'ASCII'", "'ISO-8859-1'", "'UTF-16'", "'UTF-16LE'", "'UCS-2'", "'UTF-32'", "'UCS-4'", "'Windows-1251'"] {
            for range in ["1, 2", "-2", "0, -1", "2"] {
                out.push(call("mb_substr", &format!("{text}, {range}, {enc}")));
            }
        }
    }
    out.push(call("mb_substr", "'abc', PHP_INT_MIN"));
    out.push(call("mb_substr", "'abc', 0, PHP_INT_MIN"));
    out.push(call("mb_substr", "'abc', PHP_INT_MAX"));
    out.push(call("mb_substr", "'abc', 1, PHP_INT_MAX"));
    out.push(call("mb_substr", "'abc', -1, PHP_INT_MAX"));
    out.push(call("mb_substr", "'abc', 0, 1, 'nope'"));
    out.push(call("mb_substr", "'abc'"));
    out.push(call("mb_substr", "['a'], 0"));
    out
}

fn split_functions() -> Vec<Case> {
    let mut out = Vec::new();
    for text in ["'日本語テキスト'", "'abc'", "''", "'😀a😀b'", r#""a\xffb\xE3\x81x\xC0\x80""#, r#""\xE3\x81\x82\xE3""#] {
        for len in ["1", "2", "3", "5", "100", "0", "-1", "1, 'UTF-8'", "2, 'ASCII'", "2, 'ISO-8859-1'", "2, 'UTF-16LE'", "2, 'UCS-2'", "3, 'UTF-32'", "2, 'nope'", "1, null", "4294967296", "1073741823", "1073741824"] {
            out.push(call("mb_str_split", &format!("{text}, {len}")));
        }
    }
    out.push(call("mb_str_split", "'ab\\xE9cd', 2, 'ISO-8859-1'"));
    out
}

fn position_functions() -> Vec<Case> {
    let mut out = Vec::new();
    let pairs = [
        ("'日本語日本'", "'本'"),
        ("'日本語日本'", "'日本'"),
        ("'日本語日本'", "'語'"),
        ("'abcabc'", "'bc'"),
        ("'abcabc'", "''"),
        ("''", "''"),
        ("''", "'a'"),
        ("'abc'", "'abcd'"),
        ("'ÄÖÜäöü'", "'ö'"),
        ("'ÄÖÜäöü'", "'Ö'"),
        ("'ΑΣΣΑ ΟΔΥΣΣΕΥΣ'", "'σ'"),
        ("'straße'", "'SS'"),
        ("'STRASSE'", "'ß'"),
        ("'ǅǆǄ'", "'ǆ'"),
        ("'İi'", "'i'"),
        ("'😀a😀'", "'😀'"),
        (r#""a\xffb\xffc""#, r#""\xff""#),
        (r#""a\xffb""#, "'b'"),
        (r#""\xE3\x81xa""#, "'a'"),
        ("'aaaa'", "'aa'"),
    ];
    let offsets = ["", ", 0", ", 1", ", 2", ", -1", ", -2", ", -3", ", 3", ", 5", ", -5", ", 10", ", -10", ", 1, 'UTF-8'", ", 0, null"];
    for name in ["mb_strpos", "mb_strrpos", "mb_stripos", "mb_strripos"] {
        for (h, n) in pairs {
            for off in offsets {
                out.push(call(name, &format!("{h}, {n}{off}")));
            }
        }
    }
    for name in ["mb_strpos", "mb_strrpos", "mb_stripos", "mb_strripos"] {
        out.push(call(name, "'abc', 'b', 0, 'nope'"));
        out.push(call(name, "'abc'"));
        out.push(call(name, "'aéb', 'b', 0, 'ISO-8859-1'"));
        out.push(call(name, "'a\\x00b', 'b', 0, 'UTF-16BE'"));
        out.push(call(name, "'abc', 'b', 0, 'ASCII'"));
    }
    for name in ["mb_strstr", "mb_strrchr", "mb_stristr", "mb_strrichr"] {
        for (h, n) in pairs {
            out.push(call(name, &format!("{h}, {n}")));
            out.push(call(name, &format!("{h}, {n}, true")));
            out.push(call(name, &format!("{h}, {n}, false, 'UTF-8'")));
        }
        out.push(call(name, "'user@example.com', '@'"));
        out.push(call(name, "'a/b/c', '/', true"));
        out.push(call(name, "'abc', 'b', false, 'nope'"));
        out.push(call(name, "'abc', 'B', false, 'ISO-8859-1'"));
    }
    for (h, n) in pairs {
        out.push(call("mb_substr_count", &format!("{h}, {n}")));
        out.push(call("mb_substr_count", &format!("{h}, {n}, 'UTF-8'")));
        out.push(call("mb_substr_count", &format!("{h}, {n}, 'ISO-8859-1'")));
    }
    out.push(call("mb_substr_count", "'aaaa', 'aa'"));
    out.push(call("mb_substr_count", "'abc', 'b', 'nope'"));
    out.push(call("mb_substr_count", "'abc', ''"));
    out.push(call("mb_substr_count", "'abc', '', 'nope'"));
    out.push(call("mb_substr_count", "'ab', 'a', 'UTF-16BE'"));
    out
}

fn width_pad_ord() -> Vec<Case> {
    let mut out = Vec::new();
    for text in ["'abc'", "'日本語abc'", "'😀e\u{301}'", "'ｆｕｌｌ'", "'한국어'", "'ｱｲｳ'", "'\\u{2329}x\\u{232a}'", r#""a\xffb""#, "'─│┌'", "'⌚⏩'", "''"] {
        out.push(call("mb_strwidth", text));
        out.push(call("mb_strwidth", &format!("{text}, 'UTF-8'")));
    }
    out.push(call("mb_strwidth", "'ab', 'UTF-16BE'"));
    out.push(call("mb_strwidth", "'ab', 'nope'"));
    for text in ["'日本'", "'abc'", "''", "'😀'", r#""a\xffb""#] {
        for len in ["6", "7", "1", "0", "-3", "10"] {
            for pad in ["", ", 'ab'", ", 'あい'", ", '日'", ", ' ', STR_PAD_LEFT", ", 'ab', STR_PAD_LEFT", ", 'ab', STR_PAD_BOTH", ", 'あい', STR_PAD_BOTH", ", 'ab', STR_PAD_RIGHT", ", '', STR_PAD_LEFT", ", 'ab', 7", ", 'ab', -1", ", 'ab', STR_PAD_RIGHT, 'UTF-8'", ", 'ab', STR_PAD_BOTH, 'UTF-16BE'"] {
                out.push(call("mb_str_pad", &format!("{text}, {len}{pad}")));
            }
        }
    }
    out.push(call("mb_str_pad", "'a', 5, 'x', STR_PAD_LEFT, 'nope'"));
    out.push(call("mb_str_pad", "'日本', 5, 'é', STR_PAD_BOTH, 'ISO-8859-1'"));
    out.push(call("mb_str_pad", "'a', 5, \"\\xff\", STR_PAD_BOTH"));
    out.push(call("mb_str_pad", "'a'"));
    for text in ["'日'", "'a'", "'😀x'", "'é'", "''", r#""\xff""#, r#""\xE3\x81""#, r#""\xE3\x81\x82""#, r#""\xC0""#, "'ab'", "'ǅ'"] {
        out.push(call("mb_ord", text));
        for enc in ["'UTF-8'", "'ISO-8859-1'", "'Windows-1252'", "'ASCII'", "'UTF-16BE'", "'UTF-16LE'", "'UCS-2'", "'UTF-32'", "'UCS-4'", "'8bit'", "'nope'", "'BASE64'", "'UTF-7'", "'KOI8-R'"] {
            out.push(call("mb_ord", &format!("{text}, {enc}")));
        }
    }
    out.push(call("mb_ord", r#""\x80", 'Windows-1252'"#));
    out.push(call("mb_ord", r#""\x81", 'Windows-1252'"#));
    out.push(call("mb_ord", r#""\xff\xfeA\0", 'UTF-16'"#));
    out.push(call("mb_ord", r#""\xd8\x3d\xde\x00", 'UTF-16'"#));
    for cp in ["0", "65", "233", "65", "128", "255", "256", "26085", "55295", "55296", "57343", "57344", "65535", "65536", "128512", "1114111", "1114112", "-1", "PHP_INT_MAX", "PHP_INT_MIN"] {
        out.push(call("mb_chr", cp));
        for enc in ["'UTF-8'", "'ISO-8859-1'", "'Windows-1252'", "'ASCII'", "'UTF-16BE'", "'UTF-16LE'", "'UTF-16'", "'UCS-2'", "'UTF-32'", "'UCS-4LE'", "'8bit'", "'7bit'", "'KOI8-R'", "'ISO-8859-15'", "'nope'", "'BASE64'", "'UTF-7'"] {
            out.push(call("mb_chr", &format!("{cp}, {enc}")));
        }
    }
    out.push(call("mb_chr", ""));
    out
}

fn encoding_functions() -> Vec<Case> {
    let mut out = Vec::new();
    let encodings = [
        "'UTF-8'", "'ASCII'", "'ISO-8859-1'", "'Windows-1252'", "'8bit'", "'7bit'", "'UTF-16'", "'UTF-16BE'", "'UTF-16LE'", "'UCS-2'", "'UCS-2BE'", "'UCS-2LE'", "'UTF-32'", "'UTF-32BE'", "'UTF-32LE'", "'UCS-4'", "'UCS-4BE'", "'UCS-4LE'",
        "'ISO-8859-2'", "'ISO-8859-5'", "'ISO-8859-7'", "'ISO-8859-9'", "'ISO-8859-15'", "'Windows-1251'", "'Windows-1254'", "'KOI8-R'", "'KOI8-U'", "'CP866'", "'CP850'", "'ArmSCII-8'", "'latin1'", "'binary'", "'utf8'", "'US-ASCII'", "'cp1252'", "'UCS2'", "'UTF16'",
    ];
    let texts = ["'Hello'", "'café ñ ü ß'", "'日本語'", "'Привет'", "'€ ‚ „ … † ‡ ˆ ‰ Š'", "'😀 emoji'", "'ΑΣ Ωμέγα'", "''", "'Ąą Łł Žž'", r#""a\xffb""#, "'ǆ ﬁ Ω'"];
    for text in texts {
        for to in encodings {
            out.push(call("mb_convert_encoding", &format!("{text}, {to}")));
            out.push(call("mb_convert_encoding", &format!("{text}, {to}, 'UTF-8'")));
        }
    }
    let raws = [r#""caf\xe9""#, r#""\x80\x81\x82\x9f""#, r#""\xa4\xa5\xc4""#, r#""\xff\xfeH\0i\0""#, r#""\xfe\xff\0H\0i""#, r#""\0H\0i""#, r#""H\0i\0""#, r#""\xd8\x3d\xde\x00""#, r#""\xd8\x3d""#, r#""\xde\x00\xd8\x3d""#, r#""\xd8\x3d\0a""#, r#""\xd8\x3d\xd8\x3d""#, r#""\0\0\0H\0\0\0i""#, r#""\0\0\xd8\0""#, r#""\0\x11\0\0""#, r#""\xff\xff\xff\xff""#, r#""\0\0\0""#, r#""\0H\0""#];
    for raw in raws {
        for from in encodings {
            out.push(call("mb_convert_encoding", &format!("{raw}, 'UTF-8', {from}")));
        }
        for to in ["'UTF-16'", "'UTF-8'", "'ISO-8859-1'", "'ASCII'"] {
            out.push(call("mb_convert_encoding", &format!("{raw}, {to}, 'UTF-16'")));
            out.push(call("mb_convert_encoding", &format!("{raw}, {to}, 'UTF-32'")));
            out.push(call("mb_convert_encoding", &format!("{raw}, {to}, 'UCS-2'")));
        }
    }
    out.push(call("mb_convert_encoding", "'a', 'nope'"));
    out.push(call("mb_convert_encoding", "'a', 'UTF-8', 'nope'"));
    out.push(call("mb_convert_encoding", "'a', 'UTF-8', ''"));
    out.push(call("mb_convert_encoding", "'a', 'UTF-8', []"));
    out.push(call("mb_convert_encoding", "'a', 'UTF-8', ['nope']"));
    out.push(call("mb_convert_encoding", "'a', 'UTF-8', 'UTF-8,nope'"));
    out.push(call("mb_convert_encoding", "'a', 'UTF-8', 'UTF-8,'"));
    out.push(call("mb_convert_encoding", "'a', 'UTF-8', 'auto'"));
    out.push(call("mb_convert_encoding", r#""caf\xe9", 'UTF-8', 'ASCII, UTF-8, ISO-8859-1'"#));
    out.push(call("mb_convert_encoding", r#""caf\xe9", 'UTF-8', ['ASCII', 'UTF-8', 'ISO-8859-1']"#));
    out.push(call("mb_convert_encoding", r#""caf\xe9", 'UTF-8', 'UTF-8, ISO-8859-1'"#));
    out.push(call("mb_convert_encoding", r#""café", 'ISO-8859-1', 'auto'"#));
    out.push(call("mb_convert_encoding", r#""\xe9\xe9\xe9", 'UTF-8', 'ASCII,UTF-8'"#));
    out.push(call("mb_convert_encoding", r#""\xe9", 'UTF-8', 'ASCII,UTF-8,ISO-8859-1,Windows-1252'"#));
    out.push(call("mb_convert_encoding", r#""日本語", 'UTF-16BE', 'ASCII,UTF-8,ISO-8859-1'"#));
    out.push(call("mb_convert_encoding", r#""abc", 'UTF-8', '"UTF-8,ASCII"'"#));
    out.push(call("mb_convert_encoding", r#""abc", 'UTF-8', ' UTF-8 ,\tASCII'"#));
    out.push(call("mb_convert_encoding", "['a' => 'é', 'b' => ['c' => 'ü', 'd' => 1], 'é' => null, 3 => true, 4 => 1.5], 'ISO-8859-1', 'UTF-8'"));
    out.push(call("mb_convert_encoding", "['é', ['ü']], 'UTF-16BE'"));
    out.push(call("mb_convert_encoding", "[], 'UTF-8'"));
    out.push(call("mb_convert_encoding", "['a' => 'x'], 'nope'"));
    out.push(call("mb_convert_encoding", "123, 'UTF-8'"));
    out.push(call("mb_convert_encoding", "null, 'UTF-8'"));
    out.push(call("mb_convert_encoding", "'a'"));
    out
}

fn detect_functions() -> Vec<Case> {
    let mut out = Vec::new();
    let texts = [
        "'Hello'", "''", "'café'", "'日本語'", "'Привет'", r#""caf\xe9""#, r#""\xe4\xf6\xfc""#, r#""a\xffb""#, r#""\xff\xfeH\0i\0""#, r#""\xfe\xff\0H\0i""#, r#""\0H\0i""#, "'😀'", r#""\xEF\xBB\xBFabc""#, r#""\x80\x81""#, "'abc!!!???'", r#""\xe9""#, "'Ünïcödé Ñ'", r#""\x1b\$B\$3\x1b(B""#, r#""\x41\x00""#,
    ];
    let lists = [
        "", ", ['ASCII', 'UTF-8']", ", 'ASCII,UTF-8'", ", ['UTF-8', 'ISO-8859-1']", ", ['ISO-8859-1', 'UTF-8']", ", 'UTF-8'", ", ['ASCII']", ", ['UTF-8', 'UTF-16', 'UTF-16LE', 'UTF-16BE']", ", ['ASCII', 'UTF-8', 'ISO-8859-1', 'Windows-1252']", ", 'auto'", ", ['Windows-1251', 'KOI8-R', 'UTF-8']",
        ", ['UTF-8', 'Windows-1252']", ", ['UCS-2', 'UTF-16BE', 'UTF-8']", ", ['ISO-8859-15', 'ISO-8859-1']", ", ['ISO-8859-7', 'ISO-8859-5', 'ISO-8859-2']",
    ];
    for text in texts {
        for list in lists {
            out.push(call("mb_detect_encoding", &format!("{text}{list}")));
            if !list.is_empty() {
                out.push(call("mb_detect_encoding", &format!("{text}{list}, true")));
                out.push(call("mb_detect_encoding", &format!("{text}{list}, false")));
            }
        }
    }
    out.push(call("mb_detect_encoding", "'a', []"));
    out.push(call("mb_detect_encoding", "'a', ''"));
    out.push(call("mb_detect_encoding", "'a', ['nope']"));
    out.push(call("mb_detect_encoding", "'a', 'UTF-8,nope'"));
    out.push(call("mb_detect_encoding", "'a', ['BASE64']"));
    out.push(call("mb_detect_encoding", "'a', ['BASE64', '8bit']"));
    out.push(call("mb_detect_encoding", "'a', ['BASE64', 'UTF-8']"));
    out.push(call("mb_detect_encoding", "'é', ['BASE64', 'UTF-8'], true"));
    out.push(call("mb_detect_encoding", r#""\xe9", ['UTF-8'], true"#));
    out.push(call("mb_detect_encoding", r#""\xe9", ['UTF-8']"#));
    out.push(call("mb_detect_encoding", "'abc', 'nope'"));
    out.push(call("mb_detect_encoding", "123"));
    out.push(call("mb_detect_encoding", "[]"));
    for text in ["'Hello'", "'café'", "'日本語'", r#""caf\xe9""#, r#""a\xffb""#, "''"] {
        for enc in ["null", "'UTF-8'", "'ASCII'", "'ISO-8859-1'", "'UTF-16'", "'nope'", "'8bit'"] {
            out.push(call("mb_check_encoding", &format!("{text}, {enc}")));
        }
    }
    out.push(call("mb_check_encoding", ""));
    out.push(call("mb_check_encoding", "null, 'UTF-8'"));
    out.push(call("mb_check_encoding", "['a', 'é', ['日', 1, null, true, 1.5]]"));
    out.push(call("mb_check_encoding", r#"['a', "\xff"]"#));
    out.push(call("mb_check_encoding", r#"["\xff" => 'a']"#));
    out.push(call("mb_check_encoding", r#"['a' => ['b' => "\xe9"]]"#));
    out.push(call("mb_check_encoding", r#"['é'], 'ASCII'"#));
    out.push(call("mb_check_encoding", "123"));
    out.push(call("mb_check_encoding", "1.5, 'UTF-8'"));
    out
}

fn registry_functions() -> Vec<Case> {
    let mut out = Vec::new();
    out.push(call("mb_list_encodings", ""));
    out.push(call("mb_list_encodings", "1"));
    for name in [
        "UTF-8", "utf8", "ASCII", "latin1", "ISO-8859-1", "Windows-1252", "cp1252", "8bit", "binary", "7bit", "UTF-16", "utf16", "UCS-2", "UNICODE", "UTF-32", "UCS-4", "BASE64", "EUC-JP", "SJIS", "KOI8-R", "ISO-8859-15", "US-ASCII", "ISO646-US", "Shift_JIS", "x-sjis", "nope", "", "pass", "auto", "UTF-7", "mUTF-7", "UTF7-IMAP", "html", "HTML-ENTITIES", "Windows-1251", "cp866", "ArmSCII-8", "windows-1254", "latin2", "iso-8859-2", "ISO8859-1", "Quoted-Printable", "qprint", "uuencode",
    ] {
        out.push(call("mb_encoding_aliases", &format!("'{name}'")));
    }
    out.push(call("mb_encoding_aliases", ""));
    out.push(call("mb_encoding_aliases", "[]"));
    out.push(seq("internal encoding roundtrip", &[("mb_internal_encoding", ""), ("mb_internal_encoding", "'ISO-8859-1'"), ("mb_internal_encoding", ""), ("mb_strlen", r#""caf\xc3\xa9""#), ("mb_substr", r#""caf\xc3\xa9", 3"#), ("mb_strtoupper", r#""caf\xe9""#), ("mb_internal_encoding", "'utf8'"), ("mb_internal_encoding", "")]));
    out.push(seq("internal encoding errors", &[("mb_internal_encoding", "'nope'"), ("mb_internal_encoding", "")]));
    out.push(seq("internal encoding null", &[("mb_internal_encoding", "null"), ("mb_internal_encoding", "'UTF-16LE'"), ("mb_strlen", "\"a\\0b\\0\""), ("mb_internal_encoding", "'UTF-8'")]));
    out.push(seq("internal encoding ascii", &[("mb_internal_encoding", "'ASCII'"), ("mb_strlen", "'日本'"), ("mb_str_split", "'日'"), ("mb_internal_encoding", "'UTF-8'")]));
    out.push(seq("internal encoding case", &[("mb_internal_encoding", "'WINDOWS-1252'"), ("mb_internal_encoding", ""), ("mb_internal_encoding", "'UTF-8'")]));
    out.push(seq("substitute default", &[("mb_substitute_character", "")]));
    out.push(seq("substitute char", &[("mb_substitute_character", "65"), ("mb_substitute_character", ""), ("mb_convert_encoding", "'a日b', 'ASCII', 'UTF-8'"), ("mb_scrub", r#""a\xffb""#), ("mb_substr", r#""a\xffb", 0, 3"#), ("mb_strtolower", r#""A\xffB""#), ("mb_substitute_character", "63")]));
    out.push(seq("substitute none", &[("mb_substitute_character", "'none'"), ("mb_substitute_character", ""), ("mb_convert_encoding", "'a日b', 'ASCII', 'UTF-8'"), ("mb_scrub", r#""a\xffb""#), ("mb_substr", r#""a\xffb", 0, 3"#), ("mb_substitute_character", "63")]));
    out.push(seq("substitute long", &[("mb_substitute_character", "'long'"), ("mb_substitute_character", ""), ("mb_convert_encoding", "'a日b😀', 'ASCII', 'UTF-8'"), ("mb_scrub", r#""a\xffb""#), ("mb_convert_encoding", r#""a\xffb", 'ISO-8859-1', 'UTF-8'"#), ("mb_convert_encoding", "'Ω', 'ISO-8859-1', 'UTF-8'"), ("mb_substitute_character", "63")]));
    out.push(seq("substitute entity", &[("mb_substitute_character", "'ENTITY'"), ("mb_substitute_character", ""), ("mb_convert_encoding", "'a日b😀', 'ASCII', 'UTF-8'"), ("mb_scrub", r#""a\xffb""#), ("mb_convert_encoding", "'Ω€', 'ISO-8859-1', 'UTF-8'"), ("mb_convert_encoding", "'Ω', 'KOI8-R', 'UTF-8'"), ("mb_substitute_character", "63")]));
    out.push(seq("substitute 0x3042", &[("mb_substitute_character", "12354"), ("mb_convert_encoding", "'é', 'ASCII', 'UTF-8'"), ("mb_convert_encoding", "'é', 'ISO-8859-1', 'UTF-8'"), ("mb_convert_encoding", r#""\xff", 'UTF-8', 'UTF-8'"#), ("mb_convert_encoding", r#""\xff", 'ASCII', 'UTF-8'"#), ("mb_substitute_character", "63")]));
    out.push(seq("substitute 0x41 entity back", &[("mb_substitute_character", "65"), ("mb_substitute_character", "'entity'"), ("mb_substitute_character", ""), ("mb_convert_encoding", r#""\xff日", 'ASCII', 'UTF-8'"#), ("mb_substitute_character", "66"), ("mb_convert_encoding", r#""\xff日", 'ASCII', 'UTF-8'"#), ("mb_substitute_character", "63")]));
    out.push(seq("substitute invalid string", &[("mb_substitute_character", "'nope'")]));
    out.push(seq("substitute invalid cp", &[("mb_substitute_character", "1114112")]));
    out.push(seq("substitute surrogate", &[("mb_substitute_character", "55296")]));
    out.push(seq("substitute negative", &[("mb_substitute_character", "-1")]));
    out.push(seq("substitute array", &[("mb_substitute_character", "[]")]));
    out.push(seq("substitute null", &[("mb_substitute_character", "null")]));
    out.push(seq("substitute zero", &[("mb_substitute_character", "0"), ("mb_convert_encoding", "'é', 'ASCII', 'UTF-8'"), ("mb_substitute_character", "63")]));
    out.push(seq("substitute 8bit", &[("mb_substitute_character", "233"), ("mb_convert_encoding", "'日', 'ISO-8859-1', 'UTF-8'"), ("mb_convert_encoding", "'日', 'ASCII', 'UTF-8'"), ("mb_substitute_character", "63")]));
    out.push(seq("language", &[("mb_language", ""), ("mb_language", "'Japanese'"), ("mb_language", ""), ("mb_language", "'ja'"), ("mb_language", "'uni'"), ("mb_language", ""), ("mb_language", "'universal'"), ("mb_language", ""), ("mb_language", "'DEUTSCH'"), ("mb_language", ""), ("mb_language", "'neutral'")]));
    out.push(seq("language english", &[("mb_language", "'en'"), ("mb_language", ""), ("mb_language", "'Simplified Chinese'"), ("mb_language", ""), ("mb_language", "'zh-tw'"), ("mb_language", ""), ("mb_language", "'neutral'")]));
    out.push(seq("language invalid", &[("mb_language", "'Japanese'"), ("mb_language", "'nope'")]));
    out.push(seq("language reset after invalid", &[("mb_language", "'Russian'"), ("mb_language", "'nope'")]));
    out.push(seq("language null", &[("mb_language", "null"), ("mb_language", "'ru'"), ("mb_language", ""), ("mb_language", "'neutral'")]));
    out.push(seq("detect order", &[("mb_detect_order", ""), ("mb_detect_order", "'ASCII,UTF-8,ISO-8859-1'"), ("mb_detect_order", ""), ("mb_detect_encoding", r#""caf\xe9""#), ("mb_detect_order", "['UTF-8']"), ("mb_detect_order", ""), ("mb_detect_order", "'ASCII,UTF-8'")]));
    out.push(seq("detect order errors", &[("mb_detect_order", "'nope'")]));
    out.push(seq("detect order empty", &[("mb_detect_order", "''")]));
    out.push(seq("detect order empty array", &[("mb_detect_order", "[]")]));
    out.push(seq("detect order auto", &[("mb_detect_order", "'auto'"), ("mb_detect_order", ""), ("mb_detect_order", "['UTF-8','auto']"), ("mb_detect_order", ""), ("mb_detect_order", "'ASCII,UTF-8'")]));
    out.push(seq("detect order language auto", &[("mb_language", "'ru'"), ("mb_detect_order", "'auto'"), ("mb_detect_order", ""), ("mb_language", "'neutral'"), ("mb_detect_order", "'ASCII,UTF-8'")]));
    out.push(seq("detect order default for convert", &[("mb_detect_order", "'ASCII,UTF-8,ISO-8859-1'"), ("mb_convert_encoding", r#""caf\xe9", 'UTF-8', 'auto'"#), ("mb_detect_order", "'ASCII,UTF-8'")]));
    out
}

fn boundary_cases() -> Vec<Case> {
    let mut out = Vec::new();
    for pad in 55..75 {
        let filler = "a".repeat(pad);
        out.push(call("mb_strtolower", &format!("'{filler}ΑΣ.'")));
        out.push(call("mb_strtolower", &format!("'{filler}ΑΣ'")));
        out.push(call("mb_strtolower", &format!("'{filler}ΑΣ ΑΣ'")));
        out.push(call("mb_strtolower", &format!("'Α{filler}Σ'")));
        out.push(call("mb_convert_case", &format!("'{filler} ΑΣ ΟΔΥΣΣΕΥΣ', MB_CASE_TITLE")));
        out.push(call("mb_convert_case", &format!("'{filler}\\'s ΑΣ', MB_CASE_TITLE")));
        out.push(call("mb_strlen", &format!("'{}'", "日".repeat(pad))));
        out.push(call("mb_substr", &format!("'{}', {}, 7", "日本語".repeat(pad), pad)));
        out.push(call("mb_strpos", &format!("'{}日', '日', {}", "本".repeat(pad), pad / 2)));
        out.push(call("mb_strrpos", &format!("'{}日{}', '日'", "本".repeat(pad), "語".repeat(pad))));
    }
    let long = "ΑΣ ΟΔΥΣΣΕΥΣ ῼ ΐ ǅ ǆ Ǆ ﬁ ß ΣΑΣ. ";
    out.push(call("mb_strtolower", &format!("'{}'", long.repeat(40))));
    out.push(call("mb_strtoupper", &format!("'{}'", long.repeat(40))));
    out.push(call("mb_convert_case", &format!("'{}', MB_CASE_TITLE", long.repeat(40))));
    out.push(call("mb_convert_case", &format!("'{}', MB_CASE_FOLD", long.repeat(40))));
    out
}

pub fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    out.extend(case_functions());
    out.extend(length_functions());
    out.extend(substr_functions());
    out.extend(split_functions());
    out.extend(position_functions());
    out.extend(width_pad_ord());
    out.extend(encoding_functions());
    out.extend(detect_functions());
    out.extend(registry_functions());
    out.extend(boundary_cases());
    out
}
