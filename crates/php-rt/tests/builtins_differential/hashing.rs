use futures::executor::block_on;
use php_rt::builtins::dispatch;
use php_rt::{Result, Value};

use crate::harness::{Case, call};

const ALGOS: &[&str] = &[
    "md4", "md5", "sha1", "sha224", "sha256", "sha384", "sha512/224", "sha512/256", "sha512", "sha3-224", "sha3-256", "sha3-384", "sha3-512", "ripemd128",
    "ripemd160", "ripemd256", "ripemd320", "whirlpool", "adler32", "crc32", "crc32b", "crc32c", "fnv132", "fnv1a32", "fnv164", "fnv1a64", "joaat", "murmur3a",
    "murmur3c", "murmur3f", "xxh32", "xxh64", "xxh3", "xxh128",
];

const CRYPTOGRAPHIC: &[&str] = &[
    "md4", "md5", "sha1", "sha224", "sha256", "sha384", "sha512/224", "sha512/256", "sha512", "sha3-224", "sha3-256", "sha3-384", "sha3-512", "ripemd128",
    "ripemd160", "ripemd256", "ripemd320", "whirlpool",
];

const INPUTS: &[&str] = &[
    "''", "'a'", "'abc'", "'The quick brown fox jumps over the lazy dog'", "\"\\x00\\xff\\x80binary\"", "str_repeat('abcdefghij', 37)", "str_repeat('z', 1000)",
    "'1234567'", "'123456789012345'", "'1234567890123456'", "'12345678901234567'", "str_repeat('q', 129)",
];

fn run(name: &'static str, args: Vec<Value>) -> Result<Value> {
    block_on(dispatch(name, args))
}

fn s(text: &str) -> Value {
    Value::from(text)
}

fn custom(label: &str, php: &str, rust: impl Fn() -> Result<Value> + 'static) -> Case {
    Case { label: label.to_owned(), php: php.to_owned(), rust: Box::new(rust) }
}

fn repeated(text: &str, times: usize) -> Value {
    Value::Str(text.repeat(times))
}

fn input_value(source: &str) -> Value {
    if let Some(rest) = source.strip_prefix("str_repeat('") {
        let (text, count) = rest.split_once("', ").unwrap_or(("", "0"));
        return repeated(text, count.trim_end_matches(')').parse().unwrap_or(0));
    }
    crate::harness::parse_args(source).remove(0)
}

fn digest_case(algo: &'static str, source: &'static str, binary: bool) -> Case {
    let php = format!("hash('{algo}', {source}, {binary})");
    custom(&format!("hash({algo},{source},{binary})"), &php, move || {
        run("hash", vec![s(algo), input_value(source), Value::Bool(binary)])
    })
}

fn hmac_case(algo: &'static str, source: &'static str, key: &'static str) -> Case {
    let php = format!("hash_hmac('{algo}', {source}, {key})");
    custom(&format!("hash_hmac({algo},{source},{key})"), &php, move || {
        run("hash_hmac", vec![s(algo), input_value(source), input_value(key)])
    })
}

fn incremental(algo: &'static str, hmac: bool) -> Case {
    let (init_php, init_args) = if hmac {
        (format!("hash_init('{algo}', HASH_HMAC, 'secret')"), vec![s(algo), Value::Int(1), s("secret")])
    } else {
        (format!("hash_init('{algo}')"), vec![s(algo)])
    };
    let php = format!(
        "(function(){{ $c = {init_php}; hash_update($c, 'hello '); $d = hash_copy($c); hash_update($c, 'world'); hash_update($d, 'there'); return [get_class($c), hash_final($c), hash_final($d, true)]; }})()"
    );
    custom(&format!("incremental({algo},{hmac})"), &php, move || {
        let c = run("hash_init", init_args.clone())?;
        run("hash_update", vec![c.clone(), s("hello ")])?;
        let d = run("hash_copy", vec![c.clone()])?;
        run("hash_update", vec![c.clone(), s("world")])?;
        run("hash_update", vec![d.clone(), s("there")])?;
        let class = match &c {
            Value::Object(o) => Value::from(o.class()),
            _ => Value::Null,
        };
        Ok(Value::from(vec![class, run("hash_final", vec![c])?, run("hash_final", vec![d, Value::Bool(true)])?]))
    })
}

pub fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    for algo in ALGOS {
        for input in INPUTS {
            out.push(digest_case(algo, input, false));
        }
        out.push(digest_case(algo, "'abc'", true));
        out.push(digest_case(algo, "\"\\x00\\xff\\x80binary\"", true));
    }
    for algo in ["xxh32", "xxh64", "xxh3", "xxh128", "murmur3a", "murmur3c", "murmur3f"] {
        let php = format!("hash('{algo}', 'seeded input value', false, ['seed' => 42])");
        out.push(custom(&format!("hash_seed({algo})"), &php, move || {
            run("hash", vec![s(algo), s("seeded input value"), Value::Bool(false), php_rt::arr!["seed" => 42]])
        }));
    }
    for algo in CRYPTOGRAPHIC {
        for (input, key) in [("'abc'", "'key'"), ("''", "''"), ("'The quick brown fox'", "str_repeat('k', 200)"), ("str_repeat('z', 1000)", "'k'")] {
            out.push(hmac_case(algo, input, key));
        }
        out.push(incremental(algo, false));
        out.push(incremental(algo, true));
    }
    for algo in ["crc32", "adler32", "xxh3", "nope", "md5"] {
        let php = format!("hash_hmac('{algo}', 'a', 'b')");
        out.push(custom(&format!("hash_hmac_invalid({algo})"), &php, move || run("hash_hmac", vec![s(algo), s("a"), s("b")])));
    }
    out.push(call("hash", "'nope', 'a'"));
    out.push(call("hash", "'md5', ['x']"));
    out.push(custom("hash_algos_contains", "(function(){ $a = hash_algos(); return [in_array('sha256', $a), in_array('xxh3', $a), in_array('murmur3f', $a), in_array('whirlpool', $a), in_array('nope', $a)]; })()", || {
        let all = run("hash_algos", vec![])?;
        let has = |name: &str| run("in_array", vec![s(name), all.clone()]);
        Ok(Value::from(vec![has("sha256")?, has("xxh3")?, has("murmur3f")?, has("whirlpool")?, has("nope")?]))
    }));
    out.push(custom("hash_hmac_algos_contains", "(function(){ $a = hash_hmac_algos(); return [in_array('sha256', $a), in_array('crc32', $a), in_array('sha3-512', $a)]; })()", || {
        let all = run("hash_hmac_algos", vec![])?;
        let has = |name: &str| run("in_array", vec![s(name), all.clone()]);
        Ok(Value::from(vec![has("sha256")?, has("crc32")?, has("sha3-512")?]))
    }));
    for (algo, password, salt, iterations, extra) in [
        ("sha1", "'password'", "'salt'", "1", ""),
        ("sha1", "'password'", "'salt'", "2", ""),
        ("sha1", "'password'", "'salt'", "4096", ""),
        ("sha256", "'password'", "'salt'", "1000", ""),
        ("sha256", "'password'", "'salt'", "1000", ", 20"),
        ("sha256", "'password'", "'salt'", "1000", ", 20, true"),
        ("sha256", "'password'", "'salt'", "10", ", 100"),
        ("sha256", "'password'", "'salt'", "10", ", 33, true"),
        ("sha256", "'password'", "'salt'", "10", ", 7"),
        ("sha512", "'passwordPASSWORDpassword'", "'saltSALTsaltSALTsaltSALTsaltSALTsalt'", "50", ", 64"),
        ("sha512", "''", "''", "3", ""),
        ("sha3-256", "'pw'", "'sa'", "5", ""),
        ("md5", "'pw'", "'sa'", "5", ", 0, true"),
        ("whirlpool", "'pw'", "'sa'", "3", ", 40"),
        ("sha256", "'p'", "'s'", "0", ""),
        ("sha256", "'p'", "'s'", "-1", ""),
        ("sha256", "'p'", "'s'", "1", ", -1"),
        ("crc32", "'p'", "'s'", "1", ""),
        ("nope", "'p'", "'s'", "1", ""),
    ] {
        out.push(call("hash_pbkdf2", &format!("'{algo}', {password}, {salt}, {iterations}{extra}")));
    }
    for args in [
        "'sha256', 'key'",
        "'sha256', 'key', 0, 'info', 'salt'",
        "'sha256', 'key', 42",
        "'sha256', 'key', 100, 'ctx'",
        "'sha512', 'key', 200, '', 'salt'",
        "'sha1', 'key', 5, 'x', ''",
        "'md5', 'key', 4080",
        "'md5', 'key', 4081",
        "'sha256', ''",
        "'sha256', 'k', -1",
        "'crc32', 'k'",
        "'nope', 'k'",
        "'sha3-256', 'k', 70",
    ] {
        out.push(call("hash_hkdf", args));
    }
    out.push(custom("hash_final_twice", "(function(){ $c = hash_init('md5'); hash_final($c); return hash_final($c); })()", || {
        let c = run("hash_init", vec![s("md5")])?;
        run("hash_final", vec![c.clone()])?;
        run("hash_final", vec![c])
    }));
    out.push(custom("hash_update_after_final", "(function(){ $c = hash_init('md5'); hash_final($c); return hash_update($c, 'x'); })()", || {
        let c = run("hash_init", vec![s("md5")])?;
        run("hash_final", vec![c.clone()])?;
        run("hash_update", vec![c, s("x")])
    }));
    out.push(custom("hash_copy_after_final", "(function(){ $c = hash_init('md5'); hash_final($c); return hash_copy($c); })()", || {
        let c = run("hash_init", vec![s("md5")])?;
        run("hash_final", vec![c.clone()])?;
        run("hash_copy", vec![c])
    }));
    out.push(call("hash_init", "'nope'"));
    out.push(call("hash_init", "'crc32', 1, 'k'"));
    out.push(call("hash_init", "'md5', 1, ''"));
    out.push(call("hash_update", "'x', 'y'"));

    out
}
