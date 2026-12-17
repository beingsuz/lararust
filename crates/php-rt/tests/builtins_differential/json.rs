use crate::harness::{Case, call};

fn each(name: &'static str, inputs: &[&str]) -> Vec<Case> {
    inputs.iter().map(|a| call(name, a)).collect()
}

pub fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    out.extend(each("json_encode", &[
        "null", "true", "false", "0", "-5", "1.0", "1.5", "0.1", "1e25", "1e-7", "-0.0", "100000.0", "0.30000000000000004", "123456789012345678", "1.0E+25", "PHP_INT_MAX", "1e15", "1e16", "1e17", "12345678901234567890.0", "0.00001", "'str'", "''", "'a/b'", "'a\"b\\\\c'", "\"line\\nfeed\\ttab\\r\\x08\\x0c\"", "\"\\x01\\x1f\"",
        "'é日本語😀'", "'é日本語😀', JSON_UNESCAPED_UNICODE", "'a/b', JSON_UNESCAPED_SLASHES", "\"\\u{2028}\\u{2029}\", JSON_UNESCAPED_UNICODE", "'<>&\\'\"', JSON_HEX_TAG | JSON_HEX_AMP | JSON_HEX_APOS | JSON_HEX_QUOT", "'<tag>'",
        "[]", "[1, 2, 3]", "[1 => 'a', 2 => 'b']", "[0 => 'a', 2 => 'b']", "['a' => 1, 'b' => [true, null]]", "['a' => []]", "[[]]", "[[], [[]]]", "[3 => 1, 0 => 2]", "['0' => 'a', '1' => 'b']", "['1' => 'a', '0' => 'b']", "['' => 1]", "[1.5, 'x', false]",
        "[], JSON_FORCE_OBJECT", "[1, 2], JSON_FORCE_OBJECT", "[1, [2, 3]], JSON_FORCE_OBJECT", "['a' => 1, 'b' => [1, 2], 'c' => [], 'd' => ['e' => null]], JSON_PRETTY_PRINT", "[], JSON_PRETTY_PRINT", "[[]], JSON_PRETTY_PRINT", "[1, [2, [3]]], JSON_PRETTY_PRINT", "['a/b' => 'é'], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE",
        "['a' => 1.0, 'b' => 2.5], JSON_PRESERVE_ZERO_FRACTION", "[1.0, 0.0, -0.0, 1e25], JSON_PRESERVE_ZERO_FRACTION", "['1', '1.5', 'abc', '1e2', ' 1', '0x1'], JSON_NUMERIC_CHECK", "NAN", "INF", "-INF", "[1, NAN]", "NAN, JSON_THROW_ON_ERROR", "[INF], JSON_THROW_ON_ERROR", "1.5, JSON_THROW_ON_ERROR",
        "['x' => 'y'], 0, 1", "['a' => ['b' => ['c' => 1]]]", "'\\u{7f}'", "[true, false, null, 0, '0', '']", "['k' => 'v'], JSON_PRETTY_PRINT",
    ]));
    out.extend(each("json_decode", &[
        "'null'", "'true'", "'false'", "'0'", "'-0'", "'-0.0'", "'1.5'", "'1e2'", "'1E2'", "'-1e-2'", "'123456789012345678901234567890'", "'123456789012345678901234567890', false, 512, JSON_BIGINT_AS_STRING", "'9223372036854775807'", "'9223372036854775808'", "'-9223372036854775808'", "'0.1'", "'1.0'", "'\"str\"'", "'\"\"'",
        "'\"a\\\\nb\"'", "'\"\\\\u00e9\\\\u65e5\"'", "'\"\\\\ud83d\\\\ude00\"'", "'\"\\\\ud83d\"'", "'\"\\\\u00\"'", "'\"\\\\x\"'", "'[]'", "'[1,2,3]'", "'[1,[2,[3]]]'", "'{}'", "'{\"a\":1}'", "'{\"a\":1}', true", "'{\"a\":{\"b\":[1,2]}}', true", "'{\"a\":{\"b\":[1,2]}}'", "'{\"a\":{\"b\":[1,2]}}', false",
        "'{\"0\":\"x\",\"1\":\"y\"}', true", "'{\"0\":\"x\",\"1\":\"y\"}'", "'{\"a\":1,\"a\":2}', true", "'{\"b\":1,\"a\":2}', true", "'{\"\":1}', true", "'{\"\":1}'", "'{\"1\":1,\"01\":2,\"-1\":3}', true", "' [1] '", "'[1,]'", "'{\"a\":1,}'", "'[1 2]'", "''", "' '", "'nul'", "'tru'", "'True'", "'NULL'", "'01'", "'1.'", "'.5'", "'+1'", "'[1]]'", "'{'", "'[\"a\"'", "\"'a'\"", "'{a:1}'", "\"[\\\"\\x01\\\"]\"", "\"\\\"\\x09\\\"\"", "'[[1]]', true, 1", "'[[1]]', true, 2", "'[1]', true, 1", "'1', true, 1", "'{\"a\":[]}', true, 2", "'{\"a\":[]}', true, 3", "'[]', true, 0",
        "'{\"a\":1}', null, 512, JSON_OBJECT_AS_ARRAY", "'{\"a\":1}', false, 512, JSON_OBJECT_AS_ARRAY", "'[1', false, 512, JSON_THROW_ON_ERROR", "'{', true, 512, JSON_THROW_ON_ERROR", "'', false, 512, JSON_THROW_ON_ERROR", "'[1]', true, 512, JSON_THROW_ON_ERROR", "'\"\\\\ud83d\"', false, 512, JSON_THROW_ON_ERROR", "'[[1]]', true, 1, JSON_THROW_ON_ERROR", "123", "null", "true",
        "'{\"a\":null,\"b\":[null,{}]}'", "'[1.0,2.50,-3e2]'", "'  {\"k\" : [ 1 , 2 ] }  ', true", "'\"\\\\/\"'", "'\"\\\\b\\\\f\\\\n\\\\r\\\\t\"'", "'[\"é\",\"日本\"]'", "'[1e999]'",
    ]));
    out.extend(each("json_last_error_msg", &[""]));
    out
}
