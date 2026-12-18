use futures::executor::block_on;
use php_rt::builtins::{StdClass, dispatch};
use php_rt::{Value, arr};

use crate::harness::{Case, call};

fn each(name: &'static str, inputs: &[&str]) -> Vec<Case> {
    inputs.iter().map(|a| call(name, a)).collect()
}

fn std_object(pairs: Vec<(&'static str, Value)>) -> Value {
    let object = StdClass::new();
    for (key, value) in pairs {
        object.set_prop(key, value);
    }
    object.into_value()
}

fn object_case(name: &'static str, label: &str, php_object: &str, build: fn() -> Value) -> Case {
    Case {
        label: format!("{name}({label})"),
        php: format!("{name}({php_object}, true)"),
        rust: Box::new(move || block_on(dispatch(name, vec![build(), Value::Bool(true)]))),
    }
}

fn sequence(label: &str, php: &str, steps: Vec<(&'static str, Vec<Value>)>) -> Case {
    Case {
        label: label.to_owned(),
        php: format!("(function(){{ $o = []; {php} return $o; }})()"),
        rust: Box::new(move || {
            let mut results = Vec::new();
            for (name, args) in steps.clone() {
                results.push(if name == "preg_match" {
                    php_rt::builtins::dispatch_matches(name, &args, None)?
                } else {
                    block_on(dispatch(name, args))?
                });
            }
            Ok(Value::from(results))
        }),
    }
}

pub fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    for name in ["sin", "cos", "sqrt", "deg2rad", "rad2deg", "is_finite", "is_nan", "is_infinite"] {
        out.extend(each(name, &[
            "0", "1", "-1", "0.5", "90", "180", "360", "1.5707963267948966", "3.141592653589793", "100", "-0.0", "INF", "-INF", "NAN", "'2'", "'2.5'", "' 3'", "'x'", "'3x'", "''", "true", "false", "null", "[]", "[1]",
            "PHP_INT_MAX", "PHP_INT_MIN", "1e308", "1e-320", "2, 3", "", "4",
        ]));
    }
    out.extend(each("atan2", &["1, 1", "0, 0", "-1, -1", "1, 0", "0, -1", "-0.0, -1", "'1', '2'", "'a', 1", "[], 1", "1", "1, 2, 3", "INF, INF", "NAN, 1", "10, 3", "0.5, 0.25", "null, null", "true, false"]));
    out.extend(each("fmod", &[
        "10, 3", "-10, 3", "10, -3", "10.5, 3", "10, 0", "0, 10", "INF, 2", "2, INF", "NAN, 1", "5.5, 1.5", "'7', '2'", "'x', 1", "1", "1e20, 3", "-0.0, 5", "8, 2", "0.3, 0.1", "[], 1",
    ]));
    out.extend(each("pow", &[
        "2, 3", "2, -1", "2, 0", "0, 0", "-2, 3", "-2, 2", "2.5, 2", "2, 0.5", "-1, 0.5", "10, 20", "10, 19", "2, 62", "2, 63", "2, 64", "-2, 63", "-2, 64", "0, -1", "'3', '2'", "'x', 2", "'2', 'y'",
        "[], 2", "2, []", "null, 2", "2, null", "true, 3", "1", "INF, 2", "2, INF", "0.1, 3", "'1.5', 2", "7, 2", "PHP_INT_MAX, 2", "3, 40", "3, 39", "5, -2", "-8, 1", "1, 1000", "0.5, -2",
    ]));
    out.extend(each("dechex", &["255", "0", "-1", "16", "4096", "PHP_INT_MAX", "PHP_INT_MIN", "'255'", "255.9", "'x'", "[]", "null", "true", "1", "'0x1f'", "3735928559"]));
    out.extend(each("hexdec", &[
        "'ff'", "'FF'", "'0xff'", "'0'", "''", "'ffffffffffffffff'", "'7fffffffffffffff'", "'8000000000000000'", "'ffff ffff'", "'xyz'", "'1g2'", "255", "'deadbeef'", "'DEADBEEF'", "true", "null", "[]", "'-ff'", "'1.5'",
        "'fffffffffffffffff'",
    ]));
    out.extend(each("is_countable", &["[]", "[1]", "'a'", "5", "null", "true", "1.5", "[[]]"]));
    out.extend(each("is_iterable", &["[]", "[1]", "'a'", "5", "null", "true", "1.5", "[[]]"]));

    for text in [
        "1", "'abc'", "[1, 2]", "['a' => 1, 'b' => [true, null]]", "[]", "[[]]", "[[1, [2, [3]]], 'x' => 'y']", "1.5", "-0.0", "true", "false", "null", "''", "'a b'", "[null, false, true, 1.0, 2.50]",
        "['k' => []]", "[[1, 2], [3, 4]]", "100000000000000000000", "0.1 + 0.2", "1e100", "-1.5e-10", "123456789012345678", "[1 => 'a', 5 => 'b']", "['a' => ['b' => ['c' => ['d' => 1]]]]",
    ] {
        out.push(call("print_r", &format!("{text}, true")));
    }
    out.extend(each("print_r", &["[], true", "'x', 1", "[1], 'yes'", "1, true, 2"]));
    for text in [
        "1", "'abc'", "[1, 2]", "['a' => 1, 'b' => [true, null]]", "[]", "[[]]", "[[1, [2, [3]]], 'x' => 'y']", "1.5", "-0.0", "true", "false", "null", "''", "'it\\'s'", "\"a\\\\b\"", "\"nul\\0byte\"", "\"line\\nbreak\"",
        "[null, false, true, 1.0, 2.50]", "['k' => []]", "[[1, 2], [3, 4]]", "100000000000000000000", "0.1 + 0.2", "1e100", "-1.5e-10", "1e15", "1e14", "123456789012345678", "PHP_INT_MAX", "PHP_INT_MIN", "INF", "-INF", "NAN",
        "[1 => 'a', 5 => 'b']", "['a' => ['b' => ['c' => ['d' => 1]]]]", "['1' => 'x', '01' => 'y']", "[-1 => 1]", "'日本語'", "0.00001", "1.0E-10", "100.0", "7.0E+25", "'\\\\'", "\"'\"",
    ] {
        out.push(call("var_export", &format!("{text}, true")));
    }
    out.extend(each("var_export", &["[], true", "'x', 1", "1, true, 2"]));
    out.push(object_case("print_r", "stdClass{}", "new stdClass", || std_object(vec![])));
    out.push(object_case("print_r", "stdClass{a,b}", "(object)['a' => 1, 'b' => [1, 2]]", || std_object(vec![("a", Value::Int(1)), ("b", arr![1, 2])])));
    out.push(object_case("print_r", "nested", "(object)['a' => (object)['b' => 'c']]", || std_object(vec![("a", std_object(vec![("b", Value::from("c"))]))])));
    out.push(object_case("var_export", "stdClass{}", "new stdClass", || std_object(vec![])));
    out.push(object_case("var_export", "stdClass{a,b}", "(object)['a' => 1, 'b' => [1, 2]]", || std_object(vec![("a", Value::Int(1)), ("b", arr![1, 2])])));
    out.push(object_case("var_export", "nested", "(object)['a' => (object)['b' => 'c']]", || std_object(vec![("a", std_object(vec![("b", Value::from("c"))]))])));
    out.push(object_case("var_export", "in array", "[1, (object)['a' => 1], 'k' => [(object)['z' => null]]]", || {
        let mut list = php_rt::Array::new();
        list.push(Value::Int(1));
        list.push(std_object(vec![("a", Value::Int(1))]));
        list.insert(Value::from("k"), arr![std_object(vec![("z", Value::Null)])]);
        Value::from(list)
    }));
    out.push(object_case("print_r", "in array", "[1, (object)['a' => 1], 'k' => [(object)['z' => null]]]", || {
        let mut list = php_rt::Array::new();
        list.push(Value::Int(1));
        list.push(std_object(vec![("a", Value::Int(1))]));
        list.insert(Value::from("k"), arr![std_object(vec![("z", Value::Null)])]);
        Value::from(list)
    }));

    out.push(sequence(
        "strtok sequence",
        "$o[] = strtok('a b  c', ' '); $o[] = strtok(' '); $o[] = strtok(' '); $o[] = strtok(' '); $o[] = strtok(' ');",
        vec![
            ("strtok", vec![Value::from("a b  c"), Value::from(" ")]),
            ("strtok", vec![Value::from(" ")]),
            ("strtok", vec![Value::from(" ")]),
            ("strtok", vec![Value::from(" ")]),
            ("strtok", vec![Value::from(" ")]),
        ],
    ));
    out.push(sequence(
        "strtok multi delimiters",
        "$o[] = strtok('/path//to?x=1&y', '/?&'); $o[] = strtok('/?&'); $o[] = strtok('/?&'); $o[] = strtok('/?&'); $o[] = strtok('/?&'); $o[] = strtok('/?&');",
        vec![
            ("strtok", vec![Value::from("/path//to?x=1&y"), Value::from("/?&")]),
            ("strtok", vec![Value::from("/?&")]),
            ("strtok", vec![Value::from("/?&")]),
            ("strtok", vec![Value::from("/?&")]),
            ("strtok", vec![Value::from("/?&")]),
            ("strtok", vec![Value::from("/?&")]),
        ],
    ));
    out.push(sequence(
        "strtok restart and empty",
        "$o[] = strtok('', ','); $o[] = strtok('a,b', ','); $o[] = strtok('x;y', ';'); $o[] = strtok(';'); $o[] = strtok(';'); $o[] = strtok(',,,', ',');",
        vec![
            ("strtok", vec![Value::from(""), Value::from(",")]),
            ("strtok", vec![Value::from("a,b"), Value::from(",")]),
            ("strtok", vec![Value::from("x;y"), Value::from(";")]),
            ("strtok", vec![Value::from(";")]),
            ("strtok", vec![Value::from(";")]),
            ("strtok", vec![Value::from(",,,"), Value::from(",")]),
        ],
    ));
    out.push(sequence(
        "strtok change delimiters",
        "$o[] = strtok('a-b_c', '-'); $o[] = strtok('_'); $o[] = strtok('_');",
        vec![
            ("strtok", vec![Value::from("a-b_c"), Value::from("-")]),
            ("strtok", vec![Value::from("_")]),
            ("strtok", vec![Value::from("_")]),
        ],
    ));
    out.push(sequence(
        "preg_last_error",
        "$o[] = preg_last_error(); $o[] = preg_last_error_msg(); $o[] = preg_match('/(/', 'a'); $o[] = preg_last_error(); $o[] = preg_last_error_msg(); $o[] = preg_match('/a/', 'a'); $o[] = preg_last_error(); $o[] = preg_last_error_msg();",
        vec![
            ("preg_last_error", vec![]),
            ("preg_last_error_msg", vec![]),
            ("preg_match", vec![Value::from("/(/"), Value::from("a")]),
            ("preg_last_error", vec![]),
            ("preg_last_error_msg", vec![]),
            ("preg_match", vec![Value::from("/a/"), Value::from("a")]),
            ("preg_last_error", vec![]),
            ("preg_last_error_msg", vec![]),
        ],
    ));
    out.extend(each("preg_last_error", &["1"]));
    out.extend(each("preg_grep", &[
        "'/^\\d+$/', ['1', 'a', '22', 'b3']", "'/^\\d+$/', ['1', 'a', '22', 'b3'], PREG_GREP_INVERT", "'/a/', []", "'/a/', ['x' => 'a', 'y' => 'b', 'z' => 'ca']", "'/a/i', ['A', 'b']", "'/(/', ['a']", "'/1/', [1, 2, 11]", "'/1/', [1, 2, 11], 1",
        "'/./', [null, '', 'a']", "'/^$/', [null, '', 'a']", "'/a/', 'x'", "'/a/'", "'/a/', [true, false]", "'/^1$/', [true, false]", "'/\\./', [1.5, 2]", "'/x/', [['x']]", "'/Array/', [['x']]", "'/b/', ['abc', 'xyz'], 2", "'/b/', ['abc', 'xyz'], 3",
        "'#^/a#', ['/a/b', 'c/a']", "'/é/u', ['café', 'cafe']",
    ]));
    out
}

pub fn exported_names() -> Vec<&'static str> {
    vec![
        "addcslashes", "array_change_key_case", "array_diff_assoc", "array_diff_uassoc", "array_diff_ukey", "array_intersect_assoc", "array_intersect_uassoc", "array_replace_recursive", "array_udiff",
        "array_uintersect", "array_walk_recursive", "atan2", "chr", "cos", "count_chars", "dechex", "deg2rad", "filter_var", "fmod", "hexdec", "htmlentities", "ip2long", "is_countable", "is_finite",
        "is_iterable", "is_nan", "levenshtein", "long2ip", "mb_strcut", "mb_strimwidth", "ord", "parse_url", "pow", "preg_grep", "preg_last_error", "preg_last_error_msg", "print_r", "rad2deg", "settype",
        "sin", "sqrt", "sscanf", "str_word_count", "strcoll", "strcspn", "strnatcasecmp", "strnatcmp", "strncasecmp", "strncmp", "strpbrk", "strrchr", "strspn", "strstr", "strtok", "strtr", "substr_compare",
        "substr_count", "substr_replace", "var_export",
    ]
}
