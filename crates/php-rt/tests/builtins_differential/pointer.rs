use futures::executor::block_on;
use php_rt::builtins::{dispatch, dispatch_ref};
use php_rt::{Value, arr};

use crate::harness::{Case, by_ref, parse_args};

fn walk(label: &str, array_src: &'static str, ops: &'static [&'static str]) -> Case {
    let mut php = format!("(function(){{ $a = {array_src}; $o = []; ");
    for op in ops {
        match *op {
            "current" | "key" => php.push_str(&format!("$o[] = {op}($a); ")),
            "next" | "prev" | "reset" | "end" => php.push_str(&format!("$o[] = {op}($a); ")),
            "pop" => php.push_str("array_pop($a); "),
            "copy" => php.push_str("$b = $a; $o[] = current($b); next($b); $o[] = current($b); $o[] = current($a); "),
            "push" => php.push_str("$a[] = 'pushed'; "),
            "unset0" => php.push_str("unset($a[array_key_first($a)]); "),
            "foreach" => php.push_str("foreach ($a as $v) {} $o[] = current($a); "),
            _ => {}
        }
    }
    php.push_str("return $o; })()");
    let array_src = array_src.to_owned();
    custom(label, php, move || {
        let mut a = parse_args(&array_src).remove(0);
        let mut out = Vec::new();
        for op in ops {
            match *op {
                "current" | "key" => out.push(block_on(dispatch(op, vec![a.clone()]))?),
                "next" | "prev" | "reset" | "end" => out.push(block_on(dispatch_ref(op, &mut a, &[]))?),
                "pop" => {
                    block_on(dispatch_ref("array_pop", &mut a, &[]))?;
                }
                "copy" => {
                    let mut b = a.clone();
                    out.push(block_on(dispatch("current", vec![b.clone()]))?);
                    block_on(dispatch_ref("next", &mut b, &[]))?;
                    out.push(block_on(dispatch("current", vec![b]))?);
                    out.push(block_on(dispatch("current", vec![a.clone()]))?);
                }
                "push" => {
                    a.push(Value::from("pushed"))?;
                }
                "unset0" => {
                    let first = block_on(dispatch("array_key_first", vec![a.clone()]))?;
                    php_rt::unset_index(&mut a, first)?;
                }
                "foreach" => out.push(block_on(dispatch("current", vec![a.clone()]))?),
                _ => {}
            }
        }
        Ok(Value::from(out))
    })
}

fn custom(label: &str, php: String, rust: impl Fn() -> php_rt::Result<Value> + 'static) -> Case {
    Case { label: label.to_owned(), php, rust: Box::new(rust) }
}

pub fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    for array in ["[1, 2, 3]", "[]", "['a' => 1, 'b' => 2, 'c' => 3]", "[7]", "[null, false, 0]"] {
        for (name, ops) in [
            ("fresh", &["current", "key"][..]),
            ("forward", &["next", "current", "key", "next", "next", "current", "key", "next", "current"][..]),
            ("backward", &["end", "current", "prev", "key", "prev", "prev", "current", "key", "prev"][..]),
            ("reset", &["next", "next", "reset", "current", "key", "end", "key", "reset", "key"][..]),
            ("past_end", &["end", "next", "key", "prev", "current", "reset", "current"][..]),
            ("copy", &["next", "copy"][..]),
            ("pop", &["end", "pop", "current", "key"][..]),
            ("push_after_end", &["end", "next", "push", "current", "key"][..]),
            ("unset_first", &["next", "unset0", "current", "key"][..]),
            ("unset_current", &["unset0", "current", "key"][..]),
            ("foreach", &["next", "foreach", "key"][..]),
        ] {
            out.push(walk(&format!("pointer_{name}({array})"), array, ops));
        }
    }
    for array in [
        "['img12.png', 'img10.png', 'IMG2.png', 'img1.png']",
        "['a10', 'a9', 'A1', 'a01', 'a1', 'b', '10', '9', 1, 2.5]",
        "['x' => 'file2', 'y' => 'file10', 'z' => 'File1']",
        "[]",
        "['1.5', '1.10', '1.9', '01', '1', 'a 1', 'a  1']",
        "['abc', 'ABC', 'abd']",
    ] {
        out.push(by_ref("natsort", array, ""));
        out.push(by_ref("natcasesort", array, ""));
    }
    out.push(by_ref("next", "5", ""));
    out.push(by_ref("reset", "'x'", ""));
    out.push(Case { label: "current_scalar".into(), php: "current(5)".into(), rust: Box::new(|| block_on(dispatch("current", vec![Value::Int(5)]))) });
    let _ = arr![1];
    out
}
