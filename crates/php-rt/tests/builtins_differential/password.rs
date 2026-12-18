use futures::executor::block_on;
use php_rt::builtins::dispatch;
use php_rt::{Result, Value};

use crate::harness::{Case, call};

fn run(name: &'static str, args: Vec<Value>) -> Result<Value> {
    block_on(dispatch(name, args))
}

fn s(text: &str) -> Value {
    Value::from(text)
}

fn custom(label: &str, php: &str, rust: impl Fn() -> Result<Value> + 'static) -> Case {
    Case { label: label.to_owned(), php: php.to_owned(), rust: Box::new(rust) }
}

const BCRYPT_4: &str = "$2y$04$aBkBE/k0HKS5hyUKYOcA2OrmjchlCZ3pW5itp8hsm1P1DkK7ApakS";
const BCRYPT_5_UTF8: &str = "$2y$05$FihRR377XBU0gW0TklDIiOu8t.Mr6iGjJ0G.oDzKUW.is2seK1KEK";
const BCRYPT_LONG: &str = "$2y$04$/4NSw2V9nc9a3xPaPGr6VuYfjUtbARpzBmJWNz.h4dQdyhHz9MhmS";
const ARGON2I: &str = "$argon2i$v=19$m=1024,t=2,p=1$RHYyU0tzYmZaWTdyT3FpYg$FencR9taUpA6rB0O20TwLhwIz+QMVEdUOVQVUgGS8XU";
const ARGON2ID: &str = "$argon2id$v=19$m=2048,t=3,p=2$d3ljT2s0Q2cvWEFxbUJLUQ$bkmswPTbJ/SjNyI3NxOz8GuK7A2UgfdcmzCu0IB0X50";
const ARGON2ID_EMPTY: &str = "$argon2id$v=19$m=64,t=1,p=1$Yml5OElrbzg4S2w5dlZ2dw$N9bby23h0+FK/WqnPU6IUde9FaU0qtdnNOWTSGPuTi8";
const CRYPT_2A: &str = "$2a$04$abcdefghijklmnopqrstuu2r9OfJnfCsdneAXAGHnS4UpFFP8WIrW";

fn verify_case(password: &'static str, hash: &'static str) -> Case {
    let php_password = format!("{password:?}").replace('$', "\\$");
    let php = format!("password_verify({php_password}, '{hash}')");
    custom(&format!("password_verify({password},{hash})"), &php, move || run("password_verify", vec![s(password), s(hash)]))
}

fn info_case(hash: &'static str) -> Case {
    custom(&format!("password_get_info({hash})"), &format!("password_get_info('{hash}')"), move || run("password_get_info", vec![s(hash)]))
}

fn round_trip(label: &str, algo_php: &str, algo: &'static str, options_php: &str, options: fn() -> Value) -> Case {
    let php = format!(
        "(function(){{ $h = password_hash('s3cret', {algo_php}, {options_php}); return [password_verify('s3cret', $h), password_verify('s3cre', $h), password_verify('', $h), substr($h, 0, strpos($h, '$', 1)), strlen($h) > 50, password_get_info($h), password_needs_rehash($h, {algo_php}, {options_php}), password_needs_rehash($h, {algo_php}), password_needs_rehash($h, '2y', ['cost' => 5])]; }})()"
    );
    custom(label, &php, move || {
        let hash = run("password_hash", vec![s("s3cret"), s(algo), options()])?;
        let prefix = {
            let text = hash.to_php_string();
            let end = text[1..].find('$').map_or(text.len(), |p| p + 1);
            s(&text[..end])
        };
        Ok(Value::from(vec![
            run("password_verify", vec![s("s3cret"), hash.clone()])?,
            run("password_verify", vec![s("s3cre"), hash.clone()])?,
            run("password_verify", vec![s(""), hash.clone()])?,
            prefix,
            Value::Bool(hash.to_php_string().len() > 50),
            run("password_get_info", vec![hash.clone()])?,
            run("password_needs_rehash", vec![hash.clone(), s(algo), options()])?,
            run("password_needs_rehash", vec![hash.clone(), s(algo)])?,
            run("password_needs_rehash", vec![hash, s("2y"), php_rt::arr!["cost" => 5]])?,
        ]))
    })
}

fn bcrypt_options() -> Value {
    php_rt::arr!["cost" => 4]
}

fn argon_options() -> Value {
    php_rt::arr!["memory_cost" => 256, "time_cost" => 2, "threads" => 2]
}

pub fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    for (password, hash) in [
        ("secret", BCRYPT_4),
        ("wrong", BCRYPT_4),
        ("", BCRYPT_4),
        ("p\u{e4}ssw\u{f6}rd", BCRYPT_5_UTF8),
        ("xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx", BCRYPT_LONG),
        ("xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx", BCRYPT_LONG),
        ("secret", ARGON2I),
        ("secreT", ARGON2I),
        ("secret", ARGON2ID),
        ("secret ", ARGON2ID),
        ("", ARGON2ID_EMPTY),
        ("x", ARGON2ID_EMPTY),
        ("secret", CRYPT_2A),
        ("secret", "$2y$04$short"),
        ("secret", ""),
        ("secret", "plaintext"),
        ("secret", "$argon2id$v=19$m=1024,t=2,p=1$bad$bad"),
        ("secret", "$argon2d$v=19$m=1024,t=2,p=1$RHYyU0tzYmZaWTdyT3FpYg$FencR9taUpA6rB0O20TwLhwIz+QMVEdUOVQVUgGS8XU"),
    ] {
        out.push(verify_case(password, hash));
    }
    for hash in [BCRYPT_4, BCRYPT_5_UTF8, ARGON2I, ARGON2ID, ARGON2ID_EMPTY, CRYPT_2A, "", "x", "$2y$04$short"] {
        out.push(info_case(hash));
    }
    out.push(custom("password_verify_nul", "password_verify(\"secret\\0tail\", '$2y$04$aBkBE/k0HKS5hyUKYOcA2OrmjchlCZ3pW5itp8hsm1P1DkK7ApakS')", || {
        run("password_verify", vec![Value::Str("secret\0tail".into()), s(BCRYPT_4)])
    }));
    for (hash, algo, options) in [
        (BCRYPT_4, "'2y'", "['cost' => 4]"),
        (BCRYPT_4, "'2y'", "['cost' => 5]"),
        (BCRYPT_4, "'2y'", ""),
        (BCRYPT_4, "'argon2id'", ""),
        (BCRYPT_4, "null", "['cost' => 4]"),
        (CRYPT_2A, "'2y'", "['cost' => 4]"),
        (ARGON2I, "'argon2i'", "['memory_cost' => 1024, 'time_cost' => 2, 'threads' => 1]"),
        (ARGON2I, "'argon2i'", "['memory_cost' => 1024, 'time_cost' => 3, 'threads' => 1]"),
        (ARGON2I, "'argon2id'", "['memory_cost' => 1024, 'time_cost' => 2, 'threads' => 1]"),
        (ARGON2I, "'argon2i'", ""),
        (ARGON2ID, "'argon2id'", "['memory_cost' => 2048, 'time_cost' => 3, 'threads' => 2]"),
        ("", "'2y'", ""),
        ("garbage", "'2y'", "['cost' => 12]"),
    ] {
        out.push(call("password_needs_rehash", &format!("'{hash}', {algo}{}{options}", if options.is_empty() { "" } else { ", " })));
    }
    out.push(call("password_algos", ""));
    out.push(call("password_hash", "'x', 'nope'"));
    out.push(call("password_hash", "'x', '2y', ['cost' => 3]"));
    out.push(call("password_hash", "'x', '2y', ['cost' => 32]"));
    out.push(call("password_hash", "\"a\\0b\", '2y', ['cost' => 4]"));
    out.push(call("password_hash", "'x', 'argon2id', ['memory_cost' => 1]"));
    out.push(call("password_hash", "'x', 'argon2id', ['time_cost' => 0]"));
    out.push(call("password_hash", "'x', 'argon2id', ['threads' => 0]"));
    out.push(call("password_hash", "'x'"));
    out.push(call("password_verify", "'x'"));
    out.push(round_trip("bcrypt_round_trip", "'2y'", "2y", "['cost' => 4]", bcrypt_options));
    out.push(round_trip("argon2i_round_trip", "'argon2i'", "argon2i", "['memory_cost' => 256, 'time_cost' => 2, 'threads' => 2]", argon_options));
    out.push(round_trip("argon2id_round_trip", "'argon2id'", "argon2id", "['memory_cost' => 256, 'time_cost' => 2, 'threads' => 2]", argon_options));
    out.push(custom(
        "password_default_round_trip",
        "(function(){ $h = password_hash('pw', PASSWORD_DEFAULT, ['cost' => 4]); return [password_verify('pw', $h), substr($h, 0, 7), PASSWORD_DEFAULT, PASSWORD_BCRYPT, PASSWORD_ARGON2I, PASSWORD_ARGON2ID, PASSWORD_BCRYPT_DEFAULT_COST, PASSWORD_ARGON2_DEFAULT_MEMORY_COST, PASSWORD_ARGON2_DEFAULT_TIME_COST, PASSWORD_ARGON2_DEFAULT_THREADS]; })()",
        || {
            let hash = run("password_hash", vec![s("pw"), Value::Null, php_rt::arr!["cost" => 4]])?;
            let prefix = s(&hash.to_php_string()[..7]);
            let int = |name: &str| php_rt::constant(name).map(Value::Int).unwrap_or_default();
            Ok(Value::from(vec![
                run("password_verify", vec![s("pw"), hash])?,
                prefix,
                s("2y"),
                s("2y"),
                s("argon2i"),
                s("argon2id"),
                int("PASSWORD_BCRYPT_DEFAULT_COST"),
                int("PASSWORD_ARGON2_DEFAULT_MEMORY_COST"),
                int("PASSWORD_ARGON2_DEFAULT_TIME_COST"),
                int("PASSWORD_ARGON2_DEFAULT_THREADS"),
            ]))
        },
    ));
    out
}
