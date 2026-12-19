#[path = "builtins_differential/harness.rs"]
mod harness;
#[path = "builtins_differential/arrays.rs"]
mod arrays;
#[path = "builtins_differential/encoding.rs"]
mod encoding;
#[path = "builtins_differential/json.rs"]
mod json;
#[path = "builtins_differential/math.rs"]
mod math;
#[path = "builtins_differential/bcmath.rs"]
mod bcmath;
#[path = "builtins_differential/regex.rs"]
mod regex;
#[path = "builtins_differential/strings.rs"]
mod strings;
#[path = "builtins_differential/system.rs"]
mod system;
#[path = "builtins_differential/types.rs"]
mod types;
#[path = "builtins_differential/extra_arrays.rs"]
mod extra_arrays;
#[path = "builtins_differential/extra_filter.rs"]
mod extra_filter;
#[path = "builtins_differential/extra_misc.rs"]
mod extra_misc;
#[path = "builtins_differential/extra_strings.rs"]
mod extra_strings;
#[path = "builtins_differential/extra_url.rs"]
mod extra_url;
#[path = "builtins_differential/mbstring.rs"]
mod mbstring;
#[path = "builtins_differential/iconv.rs"]
mod iconv;
#[path = "builtins_differential/hashing.rs"]
mod hashing;
#[path = "builtins_differential/password.rs"]
mod password;
#[path = "builtins_differential/pointer.rs"]
mod pointer;
#[path = "builtins_differential/dump.rs"]
mod dump;
#[path = "builtins_differential/extra_system.rs"]
mod extra_system;
#[path = "builtins_differential/extra_request.rs"]
mod extra_request;

#[test]
fn extra_functions_are_registered_and_exported() {
    use php_rt::{Result, Value};
    for name in extra_misc::exported_names() {
        assert!(php_rt::builtins::kind_of(name).is_some(), "{name} missing from REGISTRY");
    }
    let direct: &[fn(&[Value]) -> Result<Value>] = &[
        php_rt::builtins::addcslashes, php_rt::builtins::array_change_key_case, php_rt::builtins::array_diff_assoc, php_rt::builtins::array_intersect_assoc,
        php_rt::builtins::array_replace_recursive, php_rt::builtins::atan2, php_rt::builtins::chr, php_rt::builtins::cos, php_rt::builtins::count_chars, php_rt::builtins::dechex,
        php_rt::builtins::deg2rad, php_rt::builtins::filter_var, php_rt::builtins::fmod, php_rt::builtins::hexdec, php_rt::builtins::htmlentities, php_rt::builtins::ip2long,
        php_rt::builtins::is_countable, php_rt::builtins::is_finite, php_rt::builtins::is_iterable, php_rt::builtins::is_nan, php_rt::builtins::levenshtein, php_rt::builtins::long2ip,
        php_rt::builtins::mb_strcut, php_rt::builtins::mb_strimwidth, php_rt::builtins::ord, php_rt::builtins::parse_url, php_rt::builtins::pow, php_rt::builtins::preg_grep,
        php_rt::builtins::preg_last_error, php_rt::builtins::preg_last_error_msg, php_rt::builtins::print_r, php_rt::builtins::rad2deg, php_rt::builtins::sin, php_rt::builtins::sqrt,
        php_rt::builtins::sscanf, php_rt::builtins::str_word_count, php_rt::builtins::strcoll, php_rt::builtins::strcspn, php_rt::builtins::strnatcasecmp, php_rt::builtins::strnatcmp,
        php_rt::builtins::strncasecmp, php_rt::builtins::strncmp, php_rt::builtins::strpbrk, php_rt::builtins::strrchr, php_rt::builtins::strspn, php_rt::builtins::strstr,
        php_rt::builtins::strtok, php_rt::builtins::strtr, php_rt::builtins::substr_compare, php_rt::builtins::substr_count, php_rt::builtins::substr_replace, php_rt::builtins::var_export,
    ];
    assert!(direct.len() > 50);
}

#[test]
fn print_r_and_var_export_write_to_output_without_return_flag() {
    use php_rt::{Value, builtins, sapi};
    sapi::take_output();
    assert!(matches!(builtins::print_r(&[php_rt::arr![1, 2]]).unwrap(), Value::Bool(true)));
    assert!(matches!(builtins::var_export(&[php_rt::arr!["a" => 1.0]]).unwrap(), Value::Null));
    assert_eq!(sapi::take_output(), "Array\n(\n    [0] => 1\n    [1] => 2\n)\narray (\n  'a' => 1.0,\n)");
}

#[test]
fn extra_string_builtins_match_php() {
    harness::compare("extra_strings", extra_strings::cases());
}

#[test]
fn extra_array_builtins_match_php() {
    harness::compare("extra_arrays", extra_arrays::cases());
}

#[test]
fn extra_misc_builtins_match_php() {
    harness::compare("extra_misc", extra_misc::cases());
}

#[test]
fn extra_filter_builtins_match_php() {
    harness::compare("extra_filter", extra_filter::cases());
}

#[test]
fn iconv_builtins_match_php() {
    harness::compare("iconv", iconv::cases());
}

#[test]
fn hashing_builtins_match_php() {
    harness::compare("hashing", hashing::cases());
}

#[test]
fn password_builtins_match_php() {
    harness::compare("password", password::cases());
}

#[test]
fn pointer_builtins_match_php() {
    harness::compare("pointer", pointer::cases());
}

#[test]
fn dump_builtins_match_php() {
    harness::compare("dump", dump::cases());
}

#[test]
fn extra_request_builtins_match_php() {
    harness::compare("extra_request", extra_request::cases());
}

#[test]
fn extra_system_builtins_match_php() {
    harness::compare("extra_system", extra_system::cases());
}

#[test]
fn mbstring_builtins_match_php() {
    harness::compare("mbstring", mbstring::cases());
}

#[test]
fn extra_url_builtins_match_php() {
    harness::compare("extra_url", extra_url::cases());
}

#[test]
fn string_builtins_match_php() {
    harness::compare("strings", strings::cases());
}

#[test]
fn array_builtins_match_php() {
    harness::compare("arrays", arrays::cases());
}

#[test]
fn math_builtins_match_php() {
    harness::compare("math", math::cases());
}

#[test]
fn bcmath_builtins_match_php() {
    harness::compare("bcmath", bcmath::cases());
}

#[test]
fn type_builtins_match_php() {
    harness::compare("types", types::cases());
}

#[test]
fn encoding_builtins_match_php() {
    harness::compare("encoding", encoding::cases());
}

#[test]
fn json_builtins_match_php() {
    harness::compare("json", json::cases());
}

#[test]
fn system_builtins_match_php() {
    harness::compare("system", system::cases());
}

#[test]
fn regex_builtins_match_php() {
    harness::compare("regex", regex::cases());
}

const REQUIRED_FUNCTIONS: &[&str] = &[
    "count", "sizeof", "strlen", "strtolower", "strtoupper", "ucfirst", "lcfirst", "ucwords", "trim", "ltrim", "rtrim", "substr", "str_repeat", "str_replace", "str_ireplace",
    "str_contains", "str_starts_with", "str_ends_with", "strpos", "stripos", "strrpos", "str_pad", "str_split", "implode", "join", "explode", "sprintf", "vsprintf", "number_format",
    "nl2br", "htmlspecialchars", "strip_tags", "addslashes", "wordwrap", "strrev", "strcmp", "strcasecmp", "md5", "sha1", "hash", "hash_hmac", "base64_encode", "base64_decode",
    "bin2hex", "urlencode", "rawurlencode", "urldecode", "http_build_query", "json_encode", "json_decode", "intval", "floatval", "strval", "boolval", "is_array", "is_string",
    "is_int", "is_integer", "is_float", "is_bool", "is_null", "is_numeric", "is_callable", "gettype", "round", "ceil", "floor", "abs", "min", "max", "intdiv", "array_keys",
    "array_values", "array_merge", "array_merge_recursive", "array_replace", "array_combine", "array_flip", "array_fill", "array_fill_keys", "array_key_exists", "key_exists",
    "array_key_first", "array_key_last", "in_array", "array_search", "array_slice", "array_splice", "array_unique", "array_reverse", "array_sum", "array_product", "array_column",
    "array_chunk", "array_pad", "array_diff", "array_diff_key", "array_intersect", "array_intersect_key", "array_count_values", "range", "array_map", "array_filter", "array_reduce",
    "array_walk", "usort", "uasort", "uksort", "sort", "rsort", "ksort", "krsort", "asort", "arsort", "array_push", "array_pop", "array_shift", "array_unshift", "end", "reset",
    "preg_match", "preg_match_all", "preg_replace", "preg_replace_callback", "preg_split", "preg_quote", "call_user_func", "call_user_func_array", "uniqid", "random_int", "mt_rand",
    "rand", "time", "microtime",
];

#[test]
fn registry_lists_every_required_function() {
    for name in REQUIRED_FUNCTIONS {
        assert!(php_rt::builtins::kind_of(name).is_some(), "{name} missing from REGISTRY");
    }
}

#[test]
fn dispatch_routes_plain_and_async_functions_by_name() {
    use php_rt::{Value, builtins::dispatch};
    let upper = futures::executor::block_on(dispatch("\\StrToUpper", vec![Value::from("abc")])).unwrap();
    assert_eq!(upper.to_php_string(), "ABC");
    let mapped = futures::executor::block_on(dispatch("array_map", vec![Value::from("strtoupper"), php_rt::arr!["a", "b"]])).unwrap();
    assert_eq!(mapped.index(1).to_php_string(), "B");
    assert!(futures::executor::block_on(dispatch("sort", vec![])).is_err());
}

#[test]
fn clock_and_random_functions_are_sane() {
    use php_rt::{Value, builtins};
    assert!(builtins::time(&[]).unwrap().to_int() > 1_700_000_000);
    assert!(matches!(builtins::microtime(&[Value::Bool(true)]).unwrap(), Value::Float(_)));
    assert_eq!(builtins::uniqid(&[]).unwrap().to_php_string().len(), 13);
    for _ in 0..50 {
        let n = builtins::random_int(&[Value::Int(3), Value::Int(5)]).unwrap().to_int();
        assert!((3..=5).contains(&n));
        let m = builtins::mt_rand(&[Value::Int(1), Value::Int(2)]).unwrap().to_int();
        assert!((1..=2).contains(&m));
    }
}

#[test]
fn json_objects_round_trip_through_std_class() {
    use php_rt::{Value, builtins};
    let decoded = builtins::json_decode(&[Value::from("{\"a\":{\"b\":[1,2]}}")]).unwrap();
    assert_eq!(decoded.prop("a").prop("b").index(1).to_int(), 2);
    let encoded = builtins::json_encode(&[decoded]).unwrap();
    assert_eq!(encoded.to_php_string(), "{\"a\":{\"b\":[1,2]}}");
}
