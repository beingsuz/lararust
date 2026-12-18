use php_rt::Value;
use php_rt::builtins::{Kind, dispatch, dispatch_outs, kind_of};

use super::harness::{PRELUDE, available, fixtures, run_php};

fn call(name: &str, args: Vec<Value>) -> Value {
    futures::executor::block_on(dispatch(name, args)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn call_out(name: &str, args: Vec<Value>) -> (Value, Value) {
    let Some(Kind::Outs(positions)) = kind_of(name) else { panic!("{name} has no outs") };
    let mut outs = vec![Value::Null; positions.len()];
    let result = dispatch_outs(name, &args, &mut outs).unwrap_or_else(|e| panic!("{name}: {e}"));
    (result, outs.remove(0))
}

fn fixture(name: &str) -> Value {
    Value::Str(php_rt::bytes::from_vec(std::fs::read(format!("{}/{name}", fixtures())).unwrap()))
}

fn bin(value: &Value) -> Vec<u8> {
    php_rt::bytes::to_bytes(&value.to_php_string()).into_owned()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Value {
    let bytes: Vec<u8> = (0..text.len() / 2).map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).unwrap()).collect();
    Value::Str(php_rt::bytes::from_vec(bytes))
}

fn php_json(body: &str, tag: &str) -> serde_json::Value {
    let script = format!("{PRELUDE}$FIX = '{}';\n{body}", fixtures());
    let text = run_php(&script, tag);
    serde_json::from_str(text.trim()).unwrap_or_else(|e| panic!("{tag}: {e}: {text}"))
}

pub fn php_to_rust() {
    if !available() {
        return;
    }
    let out = php_json(
        r#"
$r = [];
foreach (['ec256', 'ec384', 'ec521'] as $c) { openssl_sign('payload', $s, openssl_pkey_get_private(F("$c.pem")), OPENSSL_ALGO_SHA256); $r["sig_$c"] = bin2hex($s); }
openssl_sign('payload', $s, openssl_pkey_get_private(F('ec384.pem')), OPENSSL_ALGO_SHA384); $r['sig_ec384_384'] = bin2hex($s);
openssl_public_encrypt('pkcs1 secret', $c1, F('rsa2048_pub.pem')); $r['pkcs1'] = bin2hex($c1);
openssl_public_encrypt('oaep secret', $c2, F('rsa2048_pub.pem'), OPENSSL_PKCS1_OAEP_PADDING); $r['oaep'] = bin2hex($c2);
$r['seal'] = bin2hex(sodium_crypto_box_seal('sealed', sodium_crypto_box_publickey(sodium_crypto_box_seed_keypair(str_repeat("\x09", 32)))));
foreach (['ec' => ['private_key_type' => OPENSSL_KEYTYPE_EC, 'curve_name' => 'prime256v1'], 'ed' => ['private_key_type' => OPENSSL_KEYTYPE_ED25519], 'x' => ['private_key_type' => OPENSSL_KEYTYPE_X25519], 'rsa' => ['private_key_bits' => 1024]] as $name => $opts) {
  $k = openssl_pkey_new($opts); openssl_pkey_export($k, $pem); $r["new_$name"] = $pem; $r["new_{$name}_pub"] = openssl_pkey_get_details($k)['key'];
}
openssl_pkey_export(openssl_pkey_get_private(F('ec256.pem')), $enc, 'pass'); $r['enc_des3'] = $enc;
openssl_pkey_export(openssl_pkey_get_private(F('ec256.pem')), $enc2, 'pass', ['encrypt_key_cipher' => OPENSSL_CIPHER_AES_128_CBC]); $r['enc_aes'] = $enc2;
$r['xchacha'] = bin2hex(sodium_crypto_aead_xchacha20poly1305_ietf_encrypt('aead text', 'ad', str_repeat('n', 24), str_repeat('k', 32)));
echo json_encode($r);
"#,
        "php2rust",
    );
    let text = |k: &str| out[k].as_str().unwrap_or_else(|| panic!("missing {k}")).to_owned();
    for (curve, public) in [("ec256", "ec256_pub.pem"), ("ec384", "ec384_pub.pem"), ("ec521", "ec521_pub.pem")] {
        let result = call("openssl_verify", vec![Value::from("payload"), unhex(&text(&format!("sig_{curve}"))), fixture(public), Value::Int(7)]);
        assert_eq!(result.to_int(), 1, "{curve}");
    }
    let result = call("openssl_verify", vec![Value::from("payload"), unhex(&text("sig_ec384_384")), fixture("ec384_pub.pem"), Value::Int(8)]);
    assert_eq!(result.to_int(), 1);
    let private = fixture("rsa2048.pem");
    let (ok, plain) = call_out("openssl_private_decrypt", vec![unhex(&text("pkcs1")), Value::Null, private.clone()]);
    assert!(ok.truthy());
    assert_eq!(plain.to_php_string(), "pkcs1 secret");
    let (ok, plain) = call_out("openssl_private_decrypt", vec![unhex(&text("oaep")), Value::Null, private, Value::Int(4)]);
    assert!(ok.truthy());
    assert_eq!(plain.to_php_string(), "oaep secret");
    let pair = call("sodium_crypto_box_seed_keypair", vec![unhex(&"09".repeat(32))]);
    assert_eq!(call("sodium_crypto_box_seal_open", vec![unhex(&text("seal")), pair]).to_php_string(), "sealed");
    for name in ["ec", "ed", "x", "rsa"] {
        let key = call("openssl_pkey_get_private", vec![Value::from(text(&format!("new_{name}")))]);
        let details = call("openssl_pkey_get_details", vec![key.clone()]);
        assert_eq!(details.index("key").to_php_string(), text(&format!("new_{name}_pub")), "{name}");
        let (_, exported) = call_out("openssl_pkey_export", vec![key, Value::Null]);
        assert_eq!(exported.to_php_string(), text(&format!("new_{name}")), "{name}");
    }
    for name in ["enc_des3", "enc_aes"] {
        let key = call("openssl_pkey_get_private", vec![Value::from(text(name)), Value::from("pass")]);
        let (_, exported) = call_out("openssl_pkey_export", vec![key, Value::Null]);
        assert_eq!(exported.to_php_string(), fixture("ec256.pem").to_php_string(), "{name}");
    }
    let opened = call(
        "sodium_crypto_aead_xchacha20poly1305_ietf_decrypt",
        vec![unhex(&text("xchacha")), Value::from("ad"), Value::from("n".repeat(24)), Value::from("k".repeat(32))],
    );
    assert_eq!(opened.to_php_string(), "aead text");
}

pub fn rust_to_php() {
    if !available() {
        return;
    }
    let mut lines = Vec::new();
    let mut push = |label: &str, expr: String| lines.push(format!("$r['{label}'] = {expr};"));
    for (curve, key, public, algo) in [("ec256", "ec256.pem", "ec256_pub.pem", 7), ("ec384", "ec384.pem", "ec384_pub.pem", 8), ("ec521", "ec521.pem", "ec521_pub.pem", 9)] {
        let (ok, signature) = call_out("openssl_sign", vec![Value::from("payload"), Value::Null, fixture(key), Value::Int(algo)]);
        assert!(ok.truthy());
        push(curve, format!("openssl_verify('payload', hex2bin('{}'), F('{public}'), {algo}) === 1", hex(&bin(&signature))));
    }
    let (_, ed) = call_out("openssl_sign", vec![Value::from("payload"), Value::Null, fixture("ed25519.pem"), Value::Int(0)]);
    push("ed", format!("openssl_verify('payload', hex2bin('{}'), F('ed25519_pub.pem'), 0) === 1", hex(&bin(&ed))));
    let (_, pkcs1) = call_out("openssl_public_encrypt", vec![Value::from("rust pkcs1"), Value::Null, fixture("rsa2048_pub.pem")]);
    push("pkcs1", format!("(openssl_private_decrypt(hex2bin('{}'), $p, F('rsa2048.pem')) ? $p : null) === 'rust pkcs1'", hex(&bin(&pkcs1))));
    let (_, oaep) = call_out("openssl_public_encrypt", vec![Value::from("rust oaep"), Value::Null, fixture("rsa2048_pub.pem"), Value::Int(4)]);
    push("oaep", format!("(openssl_private_decrypt(hex2bin('{}'), $q, F('rsa2048.pem'), OPENSSL_PKCS1_OAEP_PADDING) ? $q : null) === 'rust oaep'", hex(&bin(&oaep))));
    let pair = call("sodium_crypto_box_seed_keypair", vec![unhex(&"0a".repeat(32))]);
    let public = call("sodium_crypto_box_publickey", vec![pair]);
    let sealed = call("sodium_crypto_box_seal", vec![Value::from("rust sealed"), public]);
    push("seal", format!("sodium_crypto_box_seal_open(hex2bin('{}'), sodium_crypto_box_seed_keypair(str_repeat(\"\\x0a\", 32))) === 'rust sealed'", hex(&bin(&sealed))));
    let secret = call("sodium_crypto_sign_secretkey", vec![call("sodium_crypto_sign_keypair", vec![])]);
    let signature = call("sodium_crypto_sign_detached", vec![Value::from("msg"), secret.clone()]);
    let signer_public = call("sodium_crypto_sign_publickey_from_secretkey", vec![secret]);
    push("sodium_sign", format!("sodium_crypto_sign_verify_detached(hex2bin('{}'), 'msg', hex2bin('{}'))", hex(&bin(&signature)), hex(&bin(&signer_public))));
    for (label, cipher) in [("des3", Value::Null), ("aes256", Value::Int(7))] {
        let mut args = vec![fixture("rsa2048.pem"), Value::Null, Value::from("pw")];
        if !cipher.is_null() {
            args.push(php_rt::arr!["encrypt_key_cipher" => cipher]);
        }
        let (_, pem) = call_out("openssl_pkey_export", args);
        assert!(pem.to_php_string().starts_with("-----BEGIN ENCRYPTED PRIVATE KEY-----"));
        push(label, format!("(function() {{ openssl_pkey_export(openssl_pkey_get_private(hex2bin('{}'), 'pw'), $o); return $o === F('rsa2048.pem'); }})()", hex(&bin(&pem))));
    }
    for (label, options) in [
        ("new_ec", php_rt::arr!["private_key_type" => 3, "curve_name" => "secp384r1"]),
        ("new_rsa", php_rt::arr!["private_key_bits" => 1024]),
        ("new_ed", php_rt::arr!["private_key_type" => 5]),
        ("new_x", php_rt::arr!["private_key_type" => 4]),
    ] {
        let key = call("openssl_pkey_new", vec![options]);
        let (_, pem) = call_out("openssl_pkey_export", vec![key.clone(), Value::Null]);
        let public = call("openssl_pkey_get_details", vec![key]).index("key");
        push(label, format!("openssl_pkey_get_details(openssl_pkey_get_private(hex2bin('{}')))['key'] === hex2bin('{}')", hex(&bin(&pem)), hex(&bin(&public))));
    }
    let (_, rsa_new) = call_out("openssl_pkey_export", vec![call("openssl_pkey_new", vec![php_rt::arr!["private_key_bits" => 1024]]), Value::Null]);
    push(
        "rsa_new_consistent",
        format!("(function() {{ $k = openssl_pkey_get_private(hex2bin('{}')); openssl_sign('x', $s, $k, OPENSSL_ALGO_SHA256); return openssl_verify('x', $s, openssl_pkey_get_details($k)['key'], OPENSSL_ALGO_SHA256) === 1; }})()", hex(&bin(&rsa_new))),
    );
    let body = format!("$r = [];\n{}\necho json_encode($r);\n", lines.join("\n"));
    let out = php_json(&body, "rust2php");
    let failures: Vec<String> = out.as_object().unwrap().iter().filter(|(_, v)| **v != serde_json::Value::Bool(true)).map(|(k, v)| format!("{k}: {v}")).collect();
    assert!(failures.is_empty(), "php rejected rust output: {failures:?}");
}

fn b64url(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

pub fn jwt_round_trip() {
    let header = b64url(br#"{"typ":"JWT","alg":"RS256"}"#);
    let claims = b64url(br#"{"aud":"client","jti":"abc123","iat":1700000000,"exp":1700003600,"sub":"42","scopes":[]}"#);
    let payload = format!("{header}.{claims}");
    let private = call("openssl_pkey_get_private", vec![fixture("rsa2048.pem"), Value::from("")]);
    let details = call("openssl_pkey_get_details", vec![private.clone()]);
    assert_eq!(details.index("type").to_int(), 0);
    assert_eq!(details.index("bits").to_int(), 2048);
    let (ok, signature) = call_out("openssl_sign", vec![Value::from(payload.clone()), Value::Null, private, Value::Int(7)]);
    assert!(ok.truthy());
    let token = format!("{payload}.{}", b64url(&bin(&signature)));
    let public = call("openssl_pkey_get_public", vec![fixture("rsa2048_pub.pem")]);
    assert_eq!(call("openssl_verify", vec![Value::from(payload.clone()), signature.clone(), public.clone(), Value::Int(7)]).to_int(), 1);
    assert_eq!(call("openssl_verify", vec![Value::from(format!("{payload}x")), signature, public, Value::Int(7)]).to_int(), 0);
    if !available() {
        return;
    }
    let out = php_json(
        &format!(
            r#"
$token = '{token}';
[$h, $c, $s] = explode('.', $token);
$sig = base64_decode(strtr($s, '-_', '+/'));
$r = ['verify' => openssl_verify("$h.$c", $sig, openssl_pkey_get_public(F('rsa2048_pub.pem')), OPENSSL_ALGO_SHA256)];
openssl_sign("$h.$c", $mine, openssl_pkey_get_private(F('rsa2048.pem'), ''), OPENSSL_ALGO_SHA256);
$r['same'] = $mine === $sig;
echo json_encode($r);
"#
        ),
        "jwt",
    );
    assert_eq!(out["verify"], serde_json::json!(1));
    assert_eq!(out["same"], serde_json::json!(true));
}
