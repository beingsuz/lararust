use php_rt::Value;
use php_rt::builtins::dispatch;

fn show(result: php_rt::Result<Value>) -> String {
    match result {
        Ok(Value::Int(n)) => format!("i{n}"),
        Ok(Value::Array(items)) => format!("a:{}", items.values().map(Value::to_php_string).collect::<Vec<_>>().join("|")),
        Ok(other) => other.to_php_string(),
        Err(e) => format!("E:{}:{}", e.class(), e.message()),
    }
}

fn run(name: &str, args: Vec<Value>) -> String {
    show(futures::executor::block_on(dispatch(name, args)))
}

#[test]
fn arithmetic_matches_php_outputs() {
    let cases: &[(&str, &[&str], Option<i64>, &str)] = &[
        ("bcadd", &["1", "2"], None, "3"),
        ("bcadd", &["1.5", "1.25"], Some(1), "2.7"),
        ("bcadd", &["1", "2"], Some(3), "3.000"),
        ("bcadd", &["-0", "0"], Some(2), "0.00"),
        ("bcadd", &["0001.2300", "0"], Some(6), "1.230000"),
        ("bcadd", &["99999999999999999999999999999.999", "0.001"], Some(3), "100000000000000000000000000000.000"),
        ("bcadd", &["", "1"], None, "1"),
        ("bcadd", &[".5", "1"], Some(2), "1.50"),
        ("bcadd", &["-", "."], Some(2), "0.00"),
        ("bcadd", &["1e5", "1"], Some(2), "E:ValueError:bcadd(): Argument #1 ($num1) is not well-formed"),
        ("bcadd", &["1", "x"], Some(2), "E:ValueError:bcadd(): Argument #2 ($num2) is not well-formed"),
        ("bcadd", &["1", "2"], Some(-1), "E:ValueError:bcadd(): Argument #3 ($scale) must be between 0 and 2147483647"),
        ("bcadd", &["-.5", "+.5"], Some(2), "0.00"),
        ("bcsub", &["0", "0.0001"], Some(2), "0.00"),
        ("bcsub", &["1", "2.5"], Some(1), "-1.5"),
        ("bcsub", &["-0.5", "-0.5"], Some(1), "0.0"),
        ("bcsub", &["5", "5.000"], Some(2), "0.00"),
        ("bcmul", &["-0.001", "1"], Some(2), "0.00"),
        ("bcmul", &["2", "3"], Some(2), "6.00"),
        ("bcmul", &["1.25", "1.25"], None, "1"),
        ("bcmul", &["-0.5", "0.5"], Some(1), "-0.2"),
        ("bcmul", &["-0.5", "0.5"], Some(2), "-0.25"),
        ("bcmul", &["123456789123456789", "987654321987654321"], None, "121932631356500531347203169112635269"),
        ("bcmul", &["-3", "0"], None, "0"),
        ("bcdiv", &["10", "3"], Some(5), "3.33333"),
        ("bcdiv", &["-10", "3"], Some(5), "-3.33333"),
        ("bcdiv", &["-1", "3"], None, "0"),
        ("bcdiv", &["5", "0"], None, "E:DivisionByZeroError:Division by zero"),
        ("bcdiv", &["1", "0.0"], None, "E:DivisionByZeroError:Division by zero"),
        ("bcdiv", &["-0.01", "3"], Some(2), "0.00"),
        ("bcdiv", &["x", "0"], None, "E:ValueError:bcdiv(): Argument #1 ($num1) is not well-formed"),
        ("bcdiv", &["22", "7"], Some(30), "3.142857142857142857142857142857"),
        ("bcdiv", &["1", "8"], Some(2), "0.12"),
        ("bcmod", &["10", "3"], None, "1"),
        ("bcmod", &["-10", "3"], None, "-1"),
        ("bcmod", &["10", "-3"], None, "1"),
        ("bcmod", &["5.7", "1.3"], Some(2), "0.50"),
        ("bcmod", &["5.7", "1.3"], None, "0"),
        ("bcmod", &["5", "0"], None, "E:DivisionByZeroError:Modulo by zero"),
        ("bcmod", &["-0.5", "1"], Some(1), "-0.5"),
        ("bcdivmod", &["10", "3"], None, "a:3|1"),
        ("bcdivmod", &["-10.5", "3"], Some(2), "a:-3|-1.50"),
        ("bcdivmod", &["-0.5", "1"], Some(2), "a:0|-0.50"),
        ("bcdivmod", &["1", "0"], None, "E:DivisionByZeroError:Division by zero"),
        ("bccomp", &["1.001", "1"], Some(2), "i0"),
        ("bccomp", &["1.001", "1"], Some(3), "i1"),
        ("bccomp", &["-1", "1"], None, "i-1"),
        ("bccomp", &["-0.0", "0"], None, "i0"),
        ("bccomp", &["12", "2"], None, "i1"),
        ("bccomp", &["0.0001", "-0.0001"], Some(3), "i0"),
        ("bccomp", &["-2", "-10"], None, "i1"),
        ("bcpow", &["2", "3"], Some(2), "8.00"),
        ("bcpow", &["2", "-2"], Some(4), "0.2500"),
        ("bcpow", &["2", "1.5"], Some(4), "E:ValueError:bcpow(): Argument #2 ($exponent) cannot have a fractional part"),
        ("bcpow", &["0", "-1"], Some(4), "E:DivisionByZeroError:Negative power of zero"),
        ("bcpow", &["2", "2.0"], Some(4), "4.0000"),
        ("bcpow", &["1.5", "3"], None, "3"),
        ("bcpow", &["-1.5", "3"], Some(10), "-3.3750000000"),
        ("bcpow", &["1.11", "10"], Some(30), "2.839420986069015656010000000000"),
        ("bcpow", &["2", "0"], Some(2), "1.00"),
        ("bcpow", &["2.5", "-3"], Some(5), "0.06400"),
        ("bcpow", &["0", "0"], None, "1"),
        ("bcpow", &["2", "99999999999999999999"], None, "E:ValueError:bcpow(): Argument #2 ($exponent) is too large"),
        ("bcpow", &["2", "100"], None, "1267650600228229401496703205376"),
        ("bcsqrt", &["4"], Some(3), "2.000"),
        ("bcsqrt", &["2"], Some(10), "1.4142135623"),
        ("bcsqrt", &["-1"], Some(3), "E:ValueError:bcsqrt(): Argument #1 ($num) must be greater than or equal to 0"),
        ("bcsqrt", &["0.0004"], Some(1), "0.0"),
        ("bcsqrt", &["15"], None, "3"),
        ("bcsqrt", &["0.5"], Some(3), "0.707"),
        ("bcsqrt", &["-0"], Some(3), "0.000"),
        ("bcpowmod", &["4", "3", "5"], None, "4"),
        ("bcpowmod", &["4", "3", "5"], Some(2), "4.00"),
        ("bcpowmod", &["4", "-3", "5"], None, "E:ValueError:bcpowmod(): Argument #2 ($exponent) must be greater than or equal to 0"),
        ("bcpowmod", &["4", "3", "0"], None, "E:DivisionByZeroError:Modulo by zero"),
        ("bcpowmod", &["4.5", "3", "5"], None, "E:ValueError:bcpowmod(): Argument #1 ($num) cannot have a fractional part"),
        ("bcpowmod", &["-4", "3", "5"], None, "-4"),
        ("bcpowmod", &["4", "0", "1"], None, "0"),
        ("bcpowmod", &["123456789", "987654321", "1000000007"], None, "652541198"),
    ];
    let mut failures = Vec::new();
    for (name, operands, scale, expected) in cases {
        let mut args: Vec<Value> = operands.iter().map(|s| Value::from(*s)).collect();
        args.extend(scale.map(Value::Int));
        let actual = run(name, args);
        if actual != *expected {
            failures.push(format!("{name}({operands:?}, {scale:?}): expected {expected}, got {actual}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn rounding_matches_php_outputs() {
    let cases: &[(&str, &str, Option<i64>, &str)] = &[
        ("bcfloor", "-1.5", None, "-2"),
        ("bcfloor", "1.5", None, "1"),
        ("bcfloor", "-0.5", None, "-1"),
        ("bcceil", "-0.5", None, "0"),
        ("bcceil", "1.0001", None, "2"),
        ("bcceil", "00012.000", None, "12"),
        ("bcfloor", "x", None, "E:ValueError:bcfloor(): Argument #1 ($num) is not well-formed"),
        ("bcround", "1.55", Some(1), "1.6"),
        ("bcround", "-1.55", Some(1), "-1.6"),
        ("bcround", "1234.5", Some(-2), "1200"),
        ("bcround", "1250", Some(-2), "1300"),
        ("bcround", "-0.4", None, "0"),
        ("bcround", "0.004", Some(2), "0.00"),
        ("bcround", "1.5", Some(3), "1.500"),
        ("bcround", "-1.005", Some(2), "-1.01"),
        ("bcround", "9.99", Some(1), "10.0"),
        ("bcround", "999", Some(-3), "1000"),
        ("bcround", "5", Some(-10), "0"),
        ("bcround", "x", None, "E:ValueError:bcround(): Argument #1 ($num) is not well-formed"),
    ];
    let mut failures = Vec::new();
    for (name, num, precision, expected) in cases {
        let mut args = vec![Value::from(*num)];
        args.extend(precision.map(Value::Int));
        let actual = run(name, args);
        if actual != *expected {
            failures.push(format!("{name}({num}, {precision:?}): expected {expected}, got {actual}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn scale_setting_drives_defaults() {
    let s = |text: &str| Value::from(text);
    assert_eq!(run("bcscale", vec![]), "i0");
    assert_eq!(run("bcscale", vec![Value::Int(3)]), "i0");
    assert_eq!(run("bcadd", vec![s("1"), s("2")]), "3.000");
    assert_eq!(run("ini_get", vec![s("bcmath.scale")]), "3");
    assert_eq!(run("bcscale", vec![Value::Int(-1)]), "E:ValueError:bcscale(): Argument #1 ($scale) must be between 0 and 2147483647");
    assert_eq!(run("ini_set", vec![s("bcmath.scale"), s("-3")]), "");
    assert_eq!(run("bcscale", vec![Value::Int(0)]), "i3");
    assert_eq!(run("bcdiv", vec![s("1"), s("3")]), "0");
}
