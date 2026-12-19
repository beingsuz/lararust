use crate::harness::{Case, call};

const OPERANDS: &[&str] = &[
    "'0'", "'-0'", "'1'", "'-1'", "'0.5'", "'-0.5'", "'3'", "'-7'", "'123.456'", "'-123.456'", "'0001.2300'", "'-0.0001'", "'99999999999999999999.99999'", "'.5'", "'5.'", "''",
    "'+2.25'", "'1000000007'", "'0.000000000123'", "'-'", "'.'",
];

const MALFORMED: &[&str] = &["'1e5'", "' 1'", "'1 '", "'abc'", "'--1'", "'1..2'", "'1.2.3'", "'0x1A'", "1e20", "'+'"];

const SCALES: &[&str] = &["", ", 0", ", 2", ", 7"];

fn with_scale(args: &str, scale: &str) -> String {
    format!("{args}{scale}")
}

pub fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    for name in ["bcadd", "bcsub", "bcmul", "bcdiv", "bcmod", "bccomp", "bcdivmod"] {
        for left in OPERANDS {
            for right in OPERANDS {
                for scale in SCALES {
                    out.push(call(name, &with_scale(&format!("{left}, {right}"), scale)));
                }
            }
        }
        for bad in MALFORMED {
            out.push(call(name, &format!("{bad}, '1'")));
            out.push(call(name, &format!("'1', {bad}")));
        }
        for extra in ["'1', '2', -1", "'x', '2', -1", "'1', '2', 2147483648", "'1', '2', 'x'", "'1', '2', '3'", "'1', '2', 1.5", "'1', '2', null", "[], '1'", "'1'", "5, 3, 2", "1.25, true, 3", "null, '2'"] {
            out.push(call(name, extra));
        }
    }
    for value in OPERANDS.iter().chain(MALFORMED) {
        for scale in SCALES {
            out.push(call("bcsqrt", &with_scale(value, scale)));
        }
        out.push(call("bcfloor", value));
        out.push(call("bcceil", value));
        for precision in ["", ", 0", ", 1", ", 2", ", 5", ", -1", ", -2", ", -30"] {
            out.push(call("bcround", &format!("{value}{precision}")));
        }
    }
    for value in ["'2'", "'15'", "'1.21'", "'0.0004'", "'0.5'", "'1000000'", "'123456789012345678901234567890'", "'0.01'", "'99.9999'"] {
        for scale in ["", ", 1", ", 3", ", 10", ", 25"] {
            out.push(call("bcsqrt", &format!("{value}{scale}")));
        }
    }
    for value in ["'1.55'", "'-1.55'", "'1.45'", "'-1.005'", "'9.99'", "'-9.95'", "'2.5'", "'-2.5'", "'1234.5'", "'1250'", "'999'", "'499'", "'0.0049'", "'-0.4'"] {
        for precision in ["0", "1", "2", "-1", "-2", "-3", "4"] {
            out.push(call("bcround", &format!("{value}, {precision}")));
        }
    }
    for extra in ["'1.5', 'x'", "'1.5', 0, 1"] {
        out.push(call("bcround", extra));
    }
    for base in ["'0'", "'1'", "'-1'", "'2'", "'-2'", "'1.5'", "'-1.5'", "'1.11'", "'0.1'", "'10'", "'-0.5'", "'abc'"] {
        for exponent in ["'0'", "'1'", "'2'", "'3'", "'10'", "'-1'", "'-2'", "'-3'", "'2.0'", "'1.5'", "'-0'", "'99999999999999999999'", "'9223372036854775808'", "'x'"] {
            for scale in ["", ", 0", ", 4", ", 30"] {
                out.push(call("bcpow", &format!("{base}, {exponent}{scale}")));
            }
        }
    }
    for args in [
        "'4', '3', '5'", "'4', '3', '5', 2", "'4', '-3', '5'", "'4', '3', '0'", "'4.5', '3', '5'", "'4', '3.5', '5'", "'4', '3', '5.5'", "'4.0', '3.0', '5.0', 2", "'-4', '3', '5'",
        "'4', '3', '-5'", "'4', '0', '1'", "'4', '0', '5', 3", "'123456789', '987654321', '1000000007'", "'x', '1', '1'", "'4.5', '-3', '0'", "'4', '-3', '0'", "'4', '-3.5', '0'",
        "'4', '3', '0.0'", "'4', '-3', '5.5'", "'0', '0', '7'", "'-3', '4', '7'", "'2', '100', '1'", "'98765432109876543210', '12345678901234567890', '1234567891011'", "'4', '3', '5', -1",
    ] {
        out.push(call("bcpowmod", args));
    }
    for args in ["", "null", "-1", "2147483648", "'x'", "[]"] {
        out.push(call("bcscale", args));
    }
    out.push(Case {
        label: "bcscale round trip".into(),
        php: "(function(){ $a = bcscale(4); $b = bcadd('1', '2'); $c = bcscale(); $d = ini_get('bcmath.scale'); $e = bcdiv('1', '3'); bcscale($a); return [$a, $b, $c, $d, $e, bcscale()]; })()".into(),
        rust: Box::new(|| {
            let run = |name: &str, args: Vec<php_rt::Value>| futures::executor::block_on(php_rt::builtins::dispatch(name, args));
            let s = |text: &str| php_rt::Value::from(text);
            let a = run("bcscale", vec![php_rt::Value::Int(4)])?;
            let b = run("bcadd", vec![s("1"), s("2")])?;
            let c = run("bcscale", vec![])?;
            let d = run("ini_get", vec![s("bcmath.scale")])?;
            let e = run("bcdiv", vec![s("1"), s("3")])?;
            run("bcscale", vec![a.clone()])?;
            let f = run("bcscale", vec![])?;
            Ok(php_rt::Value::from(vec![a, b, c, d, e, f]))
        }),
    });
    out
}
