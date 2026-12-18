use futures::executor::block_on;
use php_rt::builtins::{dispatch, dispatch_outs};
use php_rt::{BoxFuture, ClassDef, Ctx, MethodInfo, Result, Value, Visibility};

use crate::harness::{Case, call};

const KEY32: &str = "0123456789abcdef0123456789abcdef";
const KEY24: &str = "0123456789abcdef01234567";
const KEY16: &str = "0123456789abcdef";
const IV16: &str = "abcdefghijklmnop";
const IV12: &str = "abcdefghijkl";
const DIR: &str = "/tmp/php-rt-system-differential";

fn run(name: &'static str, args: Vec<Value>) -> Result<Value> {
    block_on(dispatch(name, args))
}

fn s(text: &str) -> Value {
    Value::from(text)
}

fn custom(label: &str, php: String, rust: impl Fn() -> Result<Value> + 'static) -> Case {
    Case { label: label.to_owned(), php, rust: Box::new(rust) }
}

fn list(items: Vec<Value>) -> Value {
    Value::from(items)
}

fn gcm_encrypt(cipher: &'static str, key: &'static str, iv: &'static str, aad: &'static str, tag_length: i64, data: &'static str) -> Case {
    let php = format!("(function(){{ $r = openssl_encrypt('{data}', '{cipher}', '{key}', 0, '{iv}', $tag, '{aad}', {tag_length}); return [$r, bin2hex($tag)]; }})()");
    custom(&format!("gcm_encrypt({cipher},{aad},{tag_length})"), php, move || {
        let mut outs = vec![Value::Null];
        let args = vec![s(data), s(cipher), s(key), Value::Int(0), s(iv), Value::Null, s(aad), Value::Int(tag_length)];
        let result = dispatch_outs("openssl_encrypt", &args, &mut outs)?;
        let tag = run("bin2hex", vec![outs.remove(0)])?;
        Ok(list(vec![result, tag]))
    })
}

fn gcm_decrypt(cipher: &'static str, key: &'static str, iv: &'static str, data: &'static str, tag_hex: &'static str, aad: &'static str) -> Case {
    let php = format!("openssl_decrypt('{data}', '{cipher}', '{key}', 0, '{iv}', hex2bin('{tag_hex}'), '{aad}')");
    custom(&format!("gcm_decrypt({cipher},{aad},{tag_hex})"), php, move || {
        let tag = run("hex2bin", vec![s(tag_hex)])?;
        run("openssl_decrypt", vec![s(data), s(cipher), s(key), Value::Int(0), s(iv), tag, s(aad)])
    })
}

fn files() -> Vec<(&'static str, Vec<u8>)> {
    let png = base64_bytes("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==");
    let gif = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;".to_vec();
    vec![
        ("a.png", png),
        ("b.gif", gif),
        ("c.pdf", b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n".to_vec()),
        ("d.txt", b"hello world\nsecond line\n".to_vec()),
        ("e.empty", Vec::new()),
        ("f.bin", vec![0, 1, 2, 3, 255, 254, 253, 0, 7, 8, 9, 10, 11, 200, 201, 202]),
        ("g.utf8", "caf\u{e9} cr\u{e8}me br\u{fb}l\u{e9}e\n".as_bytes().to_vec()),
        ("h.zip", hex_bytes(ZIP_HEX)),
    ]
}

const ZIP_HEX: &str = "504b030414000000000079b1915d86a61036050000000500000005000000612e74787468656c6c6f504b0102140314000000000079b1915d86a610360500000005000000050000000000000000000000800100000000612e747874504b0506000000000100010033000000280000000000";

fn hex_bytes(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
}

fn base64_bytes(text: &str) -> Vec<u8> {
    run("base64_decode", vec![s(text)]).map(|v| v.to_php_string().into_bytes()).unwrap_or_default()
}

fn noop(_: Ctx, _: Vec<Value>) -> BoxFuture<'static, Result<Value>> {
    Box::pin(async { Ok(Value::Null) })
}

fn method(visibility: Visibility, class: &'static str) -> Option<MethodInfo> {
    Some(MethodInfo { func: noop, is_static: false, visibility, class })
}

fn base_methods(name: &str) -> Option<MethodInfo> {
    match name {
        "foo" => method(Visibility::Public, "Lr\\Base"),
        "hidden" => method(Visibility::Private, "Lr\\Base"),
        _ => None,
    }
}

fn child_methods(name: &str) -> Option<MethodInfo> {
    match name {
        "own" => method(Visibility::Public, "Lr\\Child"),
        _ => None,
    }
}

fn base_props(this: Value) -> BoxFuture<'static, Result<()>> {
    Box::pin(async move {
        php_rt::class::put(&this, "title", Value::from("t"));
        php_rt::class::put(&this, "count", Value::Int(3));
        Ok(())
    })
}

static BASE: ClassDef = ClassDef {
    methods: base_methods,
    method_names: &["foo", "hidden"],
    property_names: &["title", "count"],
    init_props: Some(base_props),
    ..ClassDef::new("Lr\\Base")
};

static CHILD: ClassDef = ClassDef {
    parent: Some("Lr\\Base"),
    traits: &["Lr\\Marks"],
    methods: child_methods,
    method_names: &["own"],
    ..ClassDef::new("Lr\\Child")
};

fn register() {
    php_rt::class::register_class(&BASE);
    php_rt::class::register_class(&CHILD);
}

const PHP_CLASSES: &str = "if (!class_exists('Lr\\\\Base', false)) { eval('namespace Lr; trait Marks {} class Base { public $title = \"t\"; public $count = 3; public function foo() {} private function hidden() {} } class Child extends Base { use Marks; public function own() {} }'); }";

fn class_case(label: &str, body: &str, rust: impl Fn() -> Result<Value> + 'static) -> Case {
    custom(label, format!("(function(){{ {PHP_CLASSES} {body} }})()"), move || {
        register();
        rust()
    })
}

pub fn cases() -> Vec<Case> {
    std::fs::create_dir_all(DIR).unwrap();
    for (name, bytes) in files() {
        std::fs::write(format!("{DIR}/{name}"), bytes).unwrap();
    }
    let mut out = Vec::new();

    for (cipher, key, iv) in [("aes-256-cbc", KEY32, IV16), ("AES-256-CBC", KEY32, IV16), ("aes-128-cbc", KEY16, IV16), ("aes-192-cbc", KEY24, IV16), ("aes256", KEY32, IV16)] {
        for data in ["''", "'a'", "'hello'", "'exactly16bytes!!'", "'a longer plaintext spanning several blocks of sixteen bytes'", "'caf\u{e9} \u{65e5}\u{672c}\u{8a9e}'"] {
            for options in [0, 2] {
                out.push(call("openssl_encrypt", &format!("{data}, '{cipher}', '{key}', {options}, '{iv}'")));
            }
        }
    }
    out.push(call("openssl_encrypt", &format!("'x', 'aes-256-cbc', 'short', 0, '{IV16}'")));
    out.push(call("openssl_encrypt", &format!("'x', 'aes-256-cbc', '{KEY32}extra-ignored-bytes', 0, '{IV16}'")));
    out.push(call("openssl_encrypt", &format!("'x', 'aes-256-cbc', 'short', 4, '{IV16}'")));
    out.push(call("openssl_encrypt", &format!("'exactly16bytes!!', 'aes-256-cbc', '{KEY32}', 2, '{IV16}'")));
    out.push(call("openssl_encrypt", &format!("'not aligned', 'aes-256-cbc', '{KEY32}', 2, '{IV16}'")));

    let hello = "aRyXOIIhJzBhh+BthfFstw==";
    out.push(call("openssl_decrypt", &format!("'{hello}', 'aes-256-cbc', '{}', 0, '{}'", "k".repeat(32), "i".repeat(16))));
    out.push(call("openssl_decrypt", &format!("'{hello}', 'AES-256-CBC', '{}', 0, '{}'", "k".repeat(32), "i".repeat(16))));
    out.push(call("openssl_decrypt", &format!("'{hello}', 'aes-256-cbc', '{}x', 0, '{}'", "k".repeat(31), "i".repeat(16))));
    out.push(call("openssl_decrypt", &format!("'{hello}', 'aes-256-cbc', '{}', 0, '{}'", "k".repeat(32), "j".repeat(16))));
    out.push(call("openssl_decrypt", &format!("'zzz', 'aes-256-cbc', '{KEY32}', 0, '{IV16}'")));
    out.push(call("openssl_decrypt", &format!("'', 'aes-256-cbc', '{KEY32}', 0, '{IV16}'")));
    for data in ["'hello'", "'exactly16bytes!!'", "'a longer plaintext spanning several blocks of sixteen bytes'"] {
        for (cipher, key) in [("aes-256-cbc", KEY32), ("aes-128-cbc", KEY16), ("aes-192-cbc", KEY24)] {
            let php = format!("openssl_decrypt(openssl_encrypt({data}, '{cipher}', '{key}', 0, '{IV16}'), '{cipher}', '{key}', 0, '{IV16}')");
            let rust_data = data.trim_matches('\'').to_owned();
            out.push(custom(&format!("cbc_roundtrip({cipher},{data})"), php, move || {
                let sealed = run("openssl_encrypt", vec![s(&rust_data), s(cipher), s(key), Value::Int(0), s(IV16)])?;
                run("openssl_decrypt", vec![sealed, s(cipher), s(key), Value::Int(0), s(IV16)])
            }));
        }
    }

    out.push(gcm_encrypt("aes-256-gcm", KEY32, IV12, "a25433", 16, "hello gcm"));
    out.push(gcm_encrypt("aes-256-gcm", KEY32, IV12, "a25433", 4, "hello gcm"));
    out.push(gcm_encrypt("aes-256-gcm", KEY32, IV12, "a25433", 12, "hello gcm"));
    out.push(gcm_encrypt("aes-128-gcm", KEY16, IV12, "b206550", 16, "hello gcm"));
    out.push(gcm_decrypt("aes-256-gcm", KEY32, IV12, "Aaml06TFCrAO", "14466d395f3b6931100f67620f6b631e", "a25433"));
    out.push(gcm_decrypt("aes-256-gcm", KEY32, IV12, "Aaml06TFCrAO", "14466d395f3b6931100f67620f6b631e", "a25434"));
    out.push(gcm_decrypt("aes-256-gcm", KEY32, IV12, "Aaml06TFCrAO", "14466d395f3b6931100f67620f6b631f", "a25433"));
    out.push(gcm_decrypt("aes-256-gcm", KEY32, IV12, "Aaml06TFCrAO", "14466d39", "a25433"));
    out.push(gcm_decrypt("aes-256-gcm", KEY32, IV12, "Aaml06TFCrAO", "14466d3a", "a25433"));
    out.push(gcm_decrypt("aes-256-gcm", KEY32, IV12, "Aaml06TFCrAO", "14", "a25433"));
    out.push(gcm_decrypt("aes-256-gcm", KEY32, IV12, "Aaml06TFCrAP", "14466d395f3b6931100f67620f6b631e", "a25433"));
    out.push(gcm_decrypt("aes-128-gcm", KEY16, IV12, "jbcQ2TyFPsY0", "4a1007212a023d2b121c67202266397f", "b206550"));
    for aad in ["a93050", "a228627"] {
        out.push(gcm_decrypt("aes-256-gcm", KEY32, IV12, "Aaml06TFCrAO", if aad == "a93050" { "55534c681e6a793a71011407204b5219" } else { "0340045d593b68035c3375770d4c743e" }, aad));
    }

    for cipher in ["aes-256-gcm", "AES-128-CBC", "aes-192-cbc", "aes-128-ecb", "aes-256-cbc"] {
        out.push(call("openssl_cipher_iv_length", &format!("'{cipher}'")));
    }

    out.push(call("random_bytes", "0"));
    out.push(call("random_bytes", "-5"));
    out.push(custom("random_bytes type", "is_string(random_bytes(16))".into(), || Ok(Value::Bool(matches!(run("random_bytes", vec![Value::Int(16)])?, Value::Str(_))))));
    out.push(custom(
        "random_bytes ascii length",
        "strlen(bin2hex(random_bytes(8))) === 16".into(),
        || Ok(Value::Bool(run("random_bytes", vec![Value::Int(8)])?.to_php_string().len() >= 8)),
    ));

    for algo in ["md5", "sha1", "sha256", "sha512", "crc32b", "SHA256"] {
        for file in ["a.png", "d.txt", "e.empty", "f.bin"] {
            out.push(call("hash_file", &format!("'{algo}', '{DIR}/{file}'")));
        }
    }
    out.push(call("hash_file", &format!("'nope', '{DIR}/d.txt'")));
    for file in ["a.png", "d.txt", "e.empty", "f.bin", "g.utf8"] {
        out.push(call("md5_file", &format!("'{DIR}/{file}'")));
    }

    for flags in [16, 1024, 1040] {
        for (file, _) in files() {
            let php = format!("(function(){{ $f = finfo_open({flags}); return finfo_file($f, '{DIR}/{file}'); }})()");
            out.push(custom(&format!("finfo_file({flags},{file})"), php, move || {
                let handle = run("finfo_open", vec![Value::Int(flags)])?;
                run("finfo_file", vec![handle, s(&format!("{DIR}/{file}"))])
            }));
        }
    }
    for file in ["a.png", "c.pdf", "d.txt", "e.empty"] {
        let php = format!("(function(){{ $f = new finfo(FILEINFO_MIME_TYPE); return $f->file('{DIR}/{file}'); }})()");
        out.push(custom(&format!("finfo_method({file})"), php, move || {
            let handle = run("finfo_open", vec![Value::Int(16)])?;
            block_on(handle.call("file", vec![s(&format!("{DIR}/{file}"))]))
        }));
    }
    out.push(custom("finfo_file directory", format!("(function(){{ $f = finfo_open(FILEINFO_MIME_TYPE); return finfo_file($f, '{DIR}'); }})()"), || {
        let handle = run("finfo_open", vec![Value::Int(16)])?;
        run("finfo_file", vec![handle, s(DIR)])
    }));

    for (seed, mode) in [(1, 0), (42, 0), (0, 0), (123_456_789, 0), (-5, 0), (3, 1), (4_294_967_297, 0)] {
        let php = format!("(function(){{ mt_srand({seed}, {mode}); return [mt_rand(), mt_rand(), mt_rand(1, 100), mt_rand(-5, 5), mt_rand(0, 4294967295), mt_rand(1, 1000000000000), mt_rand(0, 1), mt_rand(), rand(5, 15), mt_getrandmax()]; }})()");
        out.push(custom(&format!("mt_srand({seed},{mode})"), php, move || {
            run("mt_srand", vec![Value::Int(seed), Value::Int(mode)])?;
            let mut result = Vec::new();
            result.push(run("mt_rand", vec![])?);
            result.push(run("mt_rand", vec![])?);
            for (low, high) in [(1, 100), (-5, 5), (0, 4_294_967_295), (1, 1_000_000_000_000), (0, 1)] {
                result.push(run("mt_rand", vec![Value::Int(low), Value::Int(high)])?);
            }
            result.push(run("mt_rand", vec![])?);
            result.push(run("rand", vec![Value::Int(5), Value::Int(15)])?);
            result.push(run("mt_getrandmax", vec![])?);
            Ok(list(result))
        }));
    }
    out.push(custom("mt_srand str_shuffle", "(function(){ mt_srand(7); return str_shuffle('abcdefghij'); })()".into(), || {
        run("mt_srand", vec![Value::Int(7)])?;
        run("str_shuffle", vec![s("abcdefghij")])
    }));
    out.push(custom("srand alias", "(function(){ srand(9); return [rand(), mt_rand(1, 6)]; })()".into(), || {
        run("srand", vec![Value::Int(9)])?;
        Ok(list(vec![run("rand", vec![])?, run("mt_rand", vec![Value::Int(1), Value::Int(6)])?]))
    }));

    out.push(class_case("class_alias", "class_alias('Lr\\\\Base', 'Lr\\\\AliasOne'); return [class_exists('Lr\\\\AliasOne'), get_class(new \\Lr\\AliasOne), (new \\Lr\\Child) instanceof \\Lr\\AliasOne, is_a(new \\Lr\\Child, 'Lr\\\\AliasOne'), is_subclass_of('Lr\\\\Child', 'Lr\\\\AliasOne'), class_exists('Lr\\\\Nope')];", || {
        register();
        run("class_alias", vec![s("Lr\\Base"), s("Lr\\AliasOne")])?;
        let exists = run("class_exists", vec![s("Lr\\AliasOne")])?;
        let made = block_on(php_rt::class::instantiate("Lr\\AliasOne", vec![]))?;
        let name = run("get_class", vec![made])?;
        let child = block_on(php_rt::class::instantiate("Lr\\Child", vec![]))?;
        let instance = Value::Bool(matches!(&child, Value::Object(o) if o.instance_of("Lr\\AliasOne")));
        let is_a = run("is_a", vec![child, s("Lr\\AliasOne")])?;
        let sub = run("is_subclass_of", vec![s("Lr\\Child"), s("Lr\\AliasOne")])?;
        let missing = run("class_exists", vec![s("Lr\\Nope")])?;
        Ok(list(vec![exists, name, instance, is_a, sub, missing]))
    }));
    out.push(class_case("class_alias result", "return class_alias('Lr\\\\Child', 'Lr\\\\AliasTwo');", || {
        run("class_alias", vec![s("Lr\\Child"), s("Lr\\AliasTwo")])
    }));
    out.push(class_case("class_parents", "return [class_parents('Lr\\\\Child'), class_parents('Lr\\\\Base'), class_parents(new \\Lr\\Child)];", || {
        let child = block_on(php_rt::class::instantiate("Lr\\Child", vec![]))?;
        Ok(list(vec![run("class_parents", vec![s("Lr\\Child")])?, run("class_parents", vec![s("Lr\\Base")])?, run("class_parents", vec![child])?]))
    }));
    out.push(class_case("class_uses", "return [class_uses('Lr\\\\Child'), class_uses('Lr\\\\Base')];", || {
        Ok(list(vec![run("class_uses", vec![s("Lr\\Child")])?, run("class_uses", vec![s("Lr\\Base")])?]))
    }));
    out.push(class_case("trait_exists", "return [trait_exists('Lr\\\\Marks'), trait_exists('Lr\\\\Base'), trait_exists('Lr\\\\Missing')];", || {
        Ok(list(vec![run("trait_exists", vec![s("Lr\\Marks")])?, run("trait_exists", vec![s("Lr\\Base")])?, run("trait_exists", vec![s("Lr\\Missing")])?]))
    }));
    out.push(class_case("get_class_methods", "return [get_class_methods('Lr\\\\Child'), get_class_methods('Lr\\\\Base'), get_class_methods(new \\Lr\\Child)];", || {
        let child = block_on(php_rt::class::instantiate("Lr\\Child", vec![]))?;
        Ok(list(vec![run("get_class_methods", vec![s("Lr\\Child")])?, run("get_class_methods", vec![s("Lr\\Base")])?, run("get_class_methods", vec![child])?]))
    }));
    out.push(class_case("get_class_vars", "return [get_class_vars('Lr\\\\Child'), get_class_vars('Lr\\\\Base'), get_class_vars('Lr\\\\Missing')];", || {
        Ok(list(vec![run("get_class_vars", vec![s("Lr\\Child")])?, run("get_class_vars", vec![s("Lr\\Base")])?, run("get_class_vars", vec![s("Lr\\Missing")])?]))
    }));

    for arg in ["'plain'", "''", "'it\\'s'", "'a b\"c'", "'$HOME `x`'", "'\u{e9}'", "123", "'multi\nline'"] {
        out.push(call("escapeshellarg", arg));
    }
    out.push(custom("escapeshellarg nul", "escapeshellarg(\"a\\0b\")".into(), || run("escapeshellarg", vec![s("a\0b")])));

    for mode in ["'a'", "'s'", "'n'", "'r'", "'v'", "'m'", "'z'", "''", "'ab'", "'A'"] {
        out.push(call("php_uname", mode));
    }
    out.push(call("php_uname", ""));

    out.push(custom("posix_getpwuid shape", "(function(){ $u = posix_getpwuid(0); return [array_keys($u), $u['name'], $u['uid'], $u['gid']]; })()".into(), || {
        let user = run("posix_getpwuid", vec![Value::Int(0)])?;
        let keys = run("array_keys", vec![user.clone()])?;
        Ok(list(vec![keys, user.index("name"), user.index("uid"), user.index("gid")]))
    }));
    out.push(call("posix_getpwuid", "54321"));
    out.push(custom("posix_getgrgid shape", "(function(){ $g = posix_getgrgid(0); return [array_keys($g), $g['name'], is_array($g['members']), $g['gid']]; })()".into(), || {
        let group = run("posix_getgrgid", vec![Value::Int(0)])?;
        let keys = run("array_keys", vec![group.clone()])?;
        Ok(list(vec![keys, group.index("name"), Value::Bool(matches!(group.index("members"), Value::Array(_))), group.index("gid")]))
    }));
    out.push(call("posix_getgrgid", "54321"));

    for args in ["LC_ALL, 'C'", "LC_ALL, 'en_US.UTF-8'", "LC_ALL, 'nonexistent'", "LC_ALL, 'C', 'POSIX'", "LC_ALL, 'xx_XX', 'C'"] {
        let php = format!("setlocale({args})");
        let rust_args: Vec<Value> = std::iter::once(Value::Int(6)).chain(args.split(", ").skip(1).map(|a| s(a.trim_matches('\''))) ).collect();
        out.push(custom(&format!("setlocale({args})"), php, move || run("setlocale", rust_args.clone())));
    }

    out.push(custom("gc state", "(function(){ $a = gc_enabled(); gc_disable(); $b = gc_enabled(); gc_enable(); return [$a, $b, gc_enabled()]; })()".into(), || {
        let a = run("gc_enabled", vec![])?;
        run("gc_disable", vec![])?;
        let b = run("gc_enabled", vec![])?;
        run("gc_enable", vec![])?;
        Ok(list(vec![a, b, run("gc_enabled", vec![])?]))
    }));
    out.push(call("usleep", "1"));
    out.push(call("usleep", "-1"));
    out.push(call("flush", ""));
    out.push(call("connection_aborted", ""));
    out.push(call("ignore_user_abort", ""));
    out.push(custom("ignore_user_abort set", "(function(){ $a = ignore_user_abort(true); $b = ignore_user_abort(); ignore_user_abort(false); return [$a, $b, ignore_user_abort()]; })()".into(), || {
        let a = run("ignore_user_abort", vec![Value::Bool(true)])?;
        let b = run("ignore_user_abort", vec![])?;
        run("ignore_user_abort", vec![Value::Bool(false)])?;
        Ok(list(vec![a, b, run("ignore_user_abort", vec![])?]))
    }));
    out.push(call("opcache_invalidate", "'x.php'"));
    out.push(call("get_cfg_var", "'memory_limit'"));
    out.push(call("memory_reset_peak_usage", ""));
    out.push(custom("session_create_id shape", "(function(){ $i = session_create_id('ab-'); return [strlen($i), substr($i, 0, 3), ctype_xdigit(substr($i, 3))]; })()".into(), || {
        let id = run("session_create_id", vec![s("ab-")])?.to_php_string();
        Ok(list(vec![Value::Int(id.len() as i64), s(&id[..3]), Value::Bool(id[3..].bytes().all(|b| b.is_ascii_hexdigit()))]))
    }));
    out.push(custom("stream_resolve_include_path", "stream_resolve_include_path('/tmp/php-rt-system-differential/d.txt')".into(), || {
        run("stream_resolve_include_path", vec![s("/tmp/php-rt-system-differential/d.txt")])
    }));
    out.push(call("stream_resolve_include_path", "'/definitely/not/here.txt'"));

    for (label, command) in [
        ("printf 'a\\nb  \\n\\nc\\n'", "printf 'a\\nb  \\n\\nc\\n'"),
        ("echo hi", "echo hi"),
        ("exit 3", "exit 3"),
        ("true", "true"),
        ("printf no-newline", "printf no-newline"),
    ] {
        let php = format!("(function(){{ $out = ['seed']; $r = exec(\"{}\", $out, $code); return [$r, $out, $code]; }})()", command.replace('\\', "\\\\").replace('"', "\\\""));
        out.push(custom(&format!("exec({label})"), php, move || {
            let mut outs = vec![list(vec![s("seed")]), Value::Null];
            let args = vec![s(command), Value::Null, Value::Null];
            let result = dispatch_outs("exec", &args, &mut outs)?;
            Ok(list(vec![result, outs.remove(0), outs.remove(0)]))
        }));
    }
    out.push(call("exec", "''"));
    out
}

#[test]
fn absent_extension_functions_stay_undefined() {
    for name in [
        "fastcgi_finish_request", "litespeed_finish_request", "apcu_fetch", "apcu_store", "ldap_connect", "socket_create", "uopz_set_return", "intl_get_error_code",
        "locale_get_default", "transliterator_transliterate", "token_get_all", "pcntl_signal", "pcntl_fork", "pcntl_signal_get_handler", "readline_info", "readline",
        "cli_set_process_title", "setproctitle", "sapi_windows_vt100_support",
    ] {
        assert!(!php_rt::builtins::is_known_function(name), "{name} must not exist");
        assert_eq!(run("function_exists", vec![s(name)]).unwrap().truthy(), false, "{name}");
    }
}

#[test]
fn new_runtime_functions_are_registered() {
    for name in [
        "openssl_encrypt", "openssl_decrypt", "openssl_cipher_iv_length", "random_bytes", "md5_file", "hash_file", "finfo_open", "finfo_file", "mt_srand", "class_alias",
        "class_parents", "class_uses", "trait_exists", "get_class_methods", "get_class_vars", "debug_backtrace", "error_get_last", "trigger_error", "user_error",
        "spl_autoload_unregister", "gc_enable", "gc_disable", "gc_enabled", "setlocale", "php_uname", "posix_getpwuid", "posix_getgrgid", "usleep", "flush",
        "ignore_user_abort", "connection_aborted", "escapeshellarg", "exec", "proc_open", "proc_close", "session_create_id", "stream_isatty",
        "stream_resolve_include_path", "stream_context_set_option", "opcache_invalidate", "memory_reset_peak_usage", "get_cfg_var", "curl_version",
    ] {
        assert!(php_rt::builtins::is_known_function(name), "{name} missing");
    }
}

#[test]
fn trigger_error_raises_error_exception_with_severity() {
    for (level, message) in [(256, "fatal"), (512, "warn"), (1024, "note"), (16384, "old")] {
        let error = block_on(dispatch("trigger_error", vec![s(message), Value::Int(level)])).unwrap_err();
        assert_eq!(error.class(), "ErrorException");
        assert_eq!(error.message(), message);
        let thrown = Value::from_error(&error);
        assert_eq!(block_on(thrown.call("getSeverity", vec![])).unwrap().to_int(), level);
    }
    let default = block_on(dispatch("trigger_error", vec![s("default")])).unwrap_err();
    assert_eq!(block_on(Value::from_error(&default).call("getSeverity", vec![])).unwrap().to_int(), 1024);
    let invalid = block_on(dispatch("user_error", vec![s("x"), Value::Int(5)])).unwrap_err();
    assert_eq!(invalid.class(), "ValueError");
}

#[test]
fn trigger_error_defers_to_handler_and_error_reporting() {
    php_rt::class::reset_request_state();
    run("error_reporting", vec![Value::Int(0)]).unwrap();
    assert!(block_on(dispatch("trigger_error", vec![s("quiet"), Value::Int(512)])).unwrap().truthy());
    php_rt::class::reset_request_state();
    let handler = Value::sync_closure(|args| {
        assert_eq!(args[0].to_int(), 512);
        assert_eq!(args[1].to_php_string(), "handled");
        Ok(Value::Bool(true))
    });
    run("set_error_handler", vec![handler]).unwrap();
    assert!(block_on(dispatch("trigger_error", vec![s("handled"), Value::Int(512)])).unwrap().truthy());
    php_rt::class::reset_request_state();
}

#[test]
fn debug_backtrace_and_misc_stubs_have_php_shapes() {
    assert_eq!(run("debug_backtrace", vec![]).unwrap().to_array().len(), 0);
    assert!(run("error_get_last", vec![]).unwrap().is_null());
    assert!(run("spl_autoload_unregister", vec![s("x")]).unwrap().truthy());
    let context = run("stream_context_create", vec![]).unwrap();
    assert!(run("stream_context_set_option", vec![context, s("http"), s("a"), Value::Int(1)]).unwrap().truthy());
    assert!(run("stream_context_set_option", vec![Value::Null, s("http"), s("a"), Value::Int(1)]).is_err());
    assert!(!run("stream_isatty", vec![Value::Int(1)]).unwrap().truthy());
    let version = run("curl_version", vec![]).unwrap();
    assert!(version.isset("version"));
    assert!(version.isset("ssl_version"));
}

#[test]
fn reset_request_state_clears_seeded_generator_and_flags() {
    run("mt_srand", vec![Value::Int(5)]).unwrap();
    let first = run("mt_rand", vec![]).unwrap().to_int();
    run("mt_srand", vec![Value::Int(5)]).unwrap();
    assert_eq!(run("mt_rand", vec![]).unwrap().to_int(), first);
    run("gc_disable", vec![]).unwrap();
    run("ignore_user_abort", vec![Value::Bool(true)]).unwrap();
    php_rt::class::reset_request_state();
    assert!(!php_rt::builtins::mt::is_seeded());
    assert!(run("gc_enabled", vec![]).unwrap().truthy());
    assert_eq!(run("ignore_user_abort", vec![]).unwrap().to_int(), 0);
}

#[test]
fn proc_open_captures_piped_output_and_exit_code() {
    let spec = php_rt::arr![
        0 => php_rt::arr!["pipe", "r"],
        1 => php_rt::arr!["pipe", "w"],
        2 => php_rt::arr!["pipe", "w"]
    ];
    let mut outs = vec![Value::Null];
    let args = vec![s("echo out; echo err 1>&2; exit 4"), spec, Value::Null];
    let process = dispatch_outs("proc_open", &args, &mut outs).unwrap();
    assert!(!matches!(process, Value::Bool(false)));
    let code = run("proc_close", vec![process]).unwrap().to_int();
    assert_eq!(code, 4);
    let pipes = outs.remove(0);
    assert_eq!(run("stream_get_contents", vec![pipes.index(1)]).unwrap().to_php_string(), "out\n");
    assert_eq!(run("stream_get_contents", vec![pipes.index(2)]).unwrap().to_php_string(), "err\n");
}

#[test]
fn proc_open_array_command_and_failures() {
    let spec = php_rt::arr![1 => php_rt::arr!["pipe", "w"]];
    let mut outs = vec![Value::Null];
    let args = vec![php_rt::arr!["echo", "a b"], spec.clone(), Value::Null];
    let process = dispatch_outs("proc_open", &args, &mut outs).unwrap();
    run("proc_close", vec![process]).unwrap();
    assert_eq!(run("stream_get_contents", vec![outs.remove(0).index(1)]).unwrap().to_php_string(), "a b\n");
    let mut outs = vec![Value::Null];
    let missing = dispatch_outs("proc_open", &[php_rt::arr!["/definitely/missing/binary"], spec, Value::Null], &mut outs).unwrap();
    assert!(matches!(missing, Value::Bool(false)));
}

#[test]
fn openssl_rejects_unknown_ciphers_and_missing_tags() {
    let unknown = run("openssl_encrypt", vec![s("x"), s("rot13"), s(KEY32), Value::Int(0), s(IV16)]).unwrap_err();
    assert_eq!(unknown.class(), "ErrorException");
    assert!(unknown.message().contains("Unknown cipher algorithm"));
    let no_tag = run("openssl_encrypt", vec![s("x"), s("aes-256-gcm"), s(KEY32), Value::Int(0), s(IV12)]).unwrap_err();
    assert!(no_tag.message().contains("A tag should be provided"));
    let no_decrypt_tag = run("openssl_decrypt", vec![s("AAAA"), s("aes-256-gcm"), s(KEY32), Value::Int(0), s(IV12)]).unwrap_err();
    assert!(no_decrypt_tag.message().contains("A tag should be provided"));
    let bad_iv = run("openssl_encrypt", vec![s("x"), s("aes-256-cbc"), s(KEY32), Value::Int(0), s("short")]).unwrap_err();
    assert!(bad_iv.message().contains("IV passed is only 5 bytes long"));
}

#[test]
fn laravel_style_cbc_payload_round_trips() {
    let key = "0123456789abcdef0123456789abcdef";
    let iv = run("random_bytes", vec![Value::Int(16)]).unwrap();
    assert!(matches!(iv, Value::Str(_)));
    let fixed = "abcdefghijklmnop";
    let sealed = run("openssl_encrypt", vec![s("serialized payload"), s("aes-256-cbc"), s(key), Value::Int(0), s(fixed)]).unwrap();
    let opened = run("openssl_decrypt", vec![sealed, s("aes-256-cbc"), s(key), Value::Int(0), s(fixed)]).unwrap();
    assert_eq!(opened.to_php_string(), "serialized payload");
}
