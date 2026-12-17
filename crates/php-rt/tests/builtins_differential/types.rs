use crate::harness::{Case, call};

pub fn cases() -> Vec<Case> {
    let values = [
        "null", "true", "false", "0", "1", "-1", "1.5", "0.0", "''", "'0'", "'abc'", "'1'", "'1.5'", "' 1'", "'1 '", "'1e3'", "'.5'", "'5.'", "'0x1A'", "'-'", "'+1'", "'1_000'", "'  '", "'1 2'", "'0b11'",
        "[]", "[1]", "PHP_INT_MAX", "NAN", "INF", "'-1.5e-3'", "'e3'", "'1e'", "'--1'", "\"1\\n\"", "\"\\n1\"", "'９'", "'١'", "'00'", "'-0'", "'+.5'", "'1.'", "'.'",
    ];
    let mut out = Vec::new();
    for name in [
        "is_array", "is_string", "is_int", "is_integer", "is_float", "is_bool", "is_null", "is_numeric", "gettype", "is_scalar", "get_debug_type", "boolval",
    ] {
        for value in values {
            out.push(call(name, value));
        }
    }
    for value in ["'strtoupper'", "'nonexistent_function'", "'count'", "[]", "null", "'a::b'", "@double", "@upper", "'trim'", "123"] {
        out.push(call("is_callable", value));
    }
    out.push(call("is_numeric", ""));
    out.push(call("strlen", ""));
    out.push(call("is_array", "1, 2"));
    out.push(call("gettype", ""));
    out
}
