use chacha20::cipher::{KeyIvInit, StreamCipher};
use chacha20poly1305::aead::{AeadInOut, KeyInit};

use super::args::Args;
use super::util::str_value;
use crate::{ClassDef, Error, Result, Value};

static SODIUM_EXCEPTION: ClassDef = ClassDef { parent: Some("Exception"), ..ClassDef::new("SodiumException") };

pub fn register() {
    crate::class::insert_class(&SODIUM_EXCEPTION);
}

fn fail(message: impl Into<String>) -> Error {
    crate::builtin_classes::ensure();
    Error::of("SodiumException", message)
}

fn length_error(func: &str, position: usize, name: &str, constant: &str) -> Error {
    fail(format!("{func}(): Argument #{position} (${name}) must be {constant} bytes long"))
}

fn fixed<const N: usize>(func: &str, a: &Args<'_>, position: usize, name: &str, constant: &str) -> Result<[u8; N]> {
    let bytes = a.bytes(position - 1, name)?;
    <[u8; N]>::try_from(bytes.as_slice()).map_err(|_| length_error(func, position, name, constant))
}

fn random<const N: usize>() -> [u8; N] {
    let mut out = [0u8; N];
    out.copy_from_slice(&super::crypto::random_bytes_vec(N));
    out
}

const IV: [u64; 8] = [
    0x6a09_e667_f3bc_c908,
    0xbb67_ae85_84ca_a73b,
    0x3c6e_f372_fe94_f82b,
    0xa54f_f53a_5f1d_36f1,
    0x510e_527f_ade6_82d1,
    0x9b05_688c_2b3e_6c1f,
    0x1f83_d9ab_fb41_bd6b,
    0x5be0_cd19_137e_2179,
];

const SIGMA: [[usize; 16]; 12] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
    [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
    [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
    [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
    [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
    [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
    [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
    [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
    [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
];

fn compress(h: &mut [u64; 8], block: &[u8], counter: u128, last: bool) {
    let mut m = [0u64; 16];
    for (i, word) in m.iter_mut().enumerate() {
        *word = u64::from_le_bytes(block[i * 8..i * 8 + 8].try_into().unwrap_or([0; 8]));
    }
    let mut v = [0u64; 16];
    v[..8].copy_from_slice(h);
    v[8..].copy_from_slice(&IV);
    v[12] ^= counter as u64;
    v[13] ^= (counter >> 64) as u64;
    if last {
        v[14] = !v[14];
    }
    let g = |v: &mut [u64; 16], a: usize, b: usize, c: usize, d: usize, x: u64, y: u64| {
        v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
        v[d] = (v[d] ^ v[a]).rotate_right(32);
        v[c] = v[c].wrapping_add(v[d]);
        v[b] = (v[b] ^ v[c]).rotate_right(24);
        v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
        v[d] = (v[d] ^ v[a]).rotate_right(16);
        v[c] = v[c].wrapping_add(v[d]);
        v[b] = (v[b] ^ v[c]).rotate_right(63);
    };
    for s in &SIGMA {
        g(&mut v, 0, 4, 8, 12, m[s[0]], m[s[1]]);
        g(&mut v, 1, 5, 9, 13, m[s[2]], m[s[3]]);
        g(&mut v, 2, 6, 10, 14, m[s[4]], m[s[5]]);
        g(&mut v, 3, 7, 11, 15, m[s[6]], m[s[7]]);
        g(&mut v, 0, 5, 10, 15, m[s[8]], m[s[9]]);
        g(&mut v, 1, 6, 11, 12, m[s[10]], m[s[11]]);
        g(&mut v, 2, 7, 8, 13, m[s[12]], m[s[13]]);
        g(&mut v, 3, 4, 9, 14, m[s[14]], m[s[15]]);
    }
    for i in 0..8 {
        h[i] ^= v[i] ^ v[i + 8];
    }
}

pub fn blake2b_params(data: &[u8], key: &[u8], length: usize, salt: &[u8; 16], personal: &[u8; 16]) -> Vec<u8> {
    let mut h = IV;
    h[0] ^= 0x0101_0000 ^ ((key.len() as u64) << 8) ^ length as u64;
    h[4] ^= u64::from_le_bytes(salt[..8].try_into().unwrap_or([0; 8]));
    h[5] ^= u64::from_le_bytes(salt[8..].try_into().unwrap_or([0; 8]));
    h[6] ^= u64::from_le_bytes(personal[..8].try_into().unwrap_or([0; 8]));
    h[7] ^= u64::from_le_bytes(personal[8..].try_into().unwrap_or([0; 8]));
    let mut input = Vec::with_capacity(data.len() + 128);
    if !key.is_empty() {
        let mut block = [0u8; 128];
        block[..key.len()].copy_from_slice(key);
        input.extend_from_slice(&block);
    }
    input.extend_from_slice(data);
    let mut counter: u128 = 0;
    if input.is_empty() {
        compress(&mut h, &[0u8; 128], 0, true);
    } else {
        let blocks = input.len().div_ceil(128);
        for (i, chunk) in input.chunks(128).enumerate() {
            counter += chunk.len() as u128;
            let mut block = [0u8; 128];
            block[..chunk.len()].copy_from_slice(chunk);
            compress(&mut h, &block, counter, i + 1 == blocks);
        }
    }
    h.iter().flat_map(|w| w.to_le_bytes()).take(length).collect()
}

pub fn blake2b(data: &[u8], key: &[u8], length: usize) -> Vec<u8> {
    blake2b_params(data, key, length, &[0; 16], &[0; 16])
}

pub fn sodium_crypto_generichash(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_generichash";
    let a = Args::new(func, args);
    let message = a.bytes(0, "message")?;
    let key = a.bytes_or(1, "key", "")?;
    let length = a.int_or(2, "length", 32)?;
    if !(16..=64).contains(&length) {
        return Err(fail("unsupported output length"));
    }
    if !key.is_empty() && !(16..=64).contains(&key.len()) {
        return Err(fail("unsupported key length"));
    }
    Ok(str_value(blake2b(&message, &key, length as usize)))
}

pub fn sodium_crypto_generichash_keygen(_args: &[Value]) -> Result<Value> {
    Ok(str_value(random::<32>().to_vec()))
}

pub fn sodium_crypto_kdf_keygen(_args: &[Value]) -> Result<Value> {
    Ok(str_value(random::<32>().to_vec()))
}

pub fn sodium_crypto_kdf_derive_from_key(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_kdf_derive_from_key";
    let a = Args::new(func, args);
    let length = a.int(0, "subkey_length")?;
    let id = a.int(1, "subkey_id")?;
    let context = a.bytes(2, "context")?;
    let key = a.bytes(3, "key")?;
    if length < 16 {
        return Err(fail(format!("{func}(): Argument #1 ($subkey_length) must be greater than or equal to SODIUM_CRYPTO_KDF_BYTES_MIN")));
    }
    if length > 64 {
        return Err(fail(format!("{func}(): Argument #1 ($subkey_length) must be less than or equal to SODIUM_CRYPTO_KDF_BYTES_MAX")));
    }
    if id < 0 {
        return Err(fail(format!("{func}(): Argument #2 ($subkey_id) must be greater than or equal to 0")));
    }
    if context.len() != 8 {
        return Err(length_error(func, 3, "context", "SODIUM_CRYPTO_KDF_CONTEXTBYTES"));
    }
    if key.len() != 32 {
        return Err(length_error(func, 4, "key", "SODIUM_CRYPTO_KDF_KEYBYTES"));
    }
    let mut salt = [0u8; 16];
    salt[..8].copy_from_slice(&(id as u64).to_le_bytes());
    let mut personal = [0u8; 16];
    personal[..8].copy_from_slice(&context);
    Ok(str_value(blake2b_params(&[], &key, length as usize, &salt, &personal)))
}

fn ed25519_expand(seed: &[u8; 32]) -> ([u8; 64], [u8; 32]) {
    let public = super::openssl_key::ed25519_public(seed);
    let mut secret = [0u8; 64];
    secret[..32].copy_from_slice(seed);
    secret[32..].copy_from_slice(&public);
    (secret, public)
}

pub fn sodium_crypto_sign_keypair(_args: &[Value]) -> Result<Value> {
    let (secret, public) = ed25519_expand(&random::<32>());
    Ok(str_value([&secret[..], &public].concat()))
}

pub fn sodium_crypto_sign_seed_keypair(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_sign_seed_keypair";
    let seed: [u8; 32] = fixed(func, &Args::new(func, args), 1, "seed", "SODIUM_CRYPTO_SIGN_SEEDBYTES")?;
    let (secret, public) = ed25519_expand(&seed);
    Ok(str_value([&secret[..], &public].concat()))
}

pub fn sodium_crypto_sign_secretkey(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_sign_secretkey";
    let pair: [u8; 96] = fixed(func, &Args::new(func, args), 1, "key_pair", "SODIUM_CRYPTO_SIGN_KEYPAIRBYTES")?;
    Ok(str_value(pair[..64].to_vec()))
}

pub fn sodium_crypto_sign_publickey(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_sign_publickey";
    let pair: [u8; 96] = fixed(func, &Args::new(func, args), 1, "key_pair", "SODIUM_CRYPTO_SIGN_KEYPAIRBYTES")?;
    Ok(str_value(pair[64..].to_vec()))
}

pub fn sodium_crypto_sign_publickey_from_secretkey(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_sign_publickey_from_secretkey";
    let secret: [u8; 64] = fixed(func, &Args::new(func, args), 1, "secret_key", "SODIUM_CRYPTO_SIGN_SECRETKEYBYTES")?;
    Ok(str_value(secret[32..].to_vec()))
}

pub fn sodium_crypto_sign_keypair_from_secretkey_and_publickey(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_sign_keypair_from_secretkey_and_publickey";
    let a = Args::new(func, args);
    let secret: [u8; 64] = fixed(func, &a, 1, "secret_key", "SODIUM_CRYPTO_SIGN_SECRETKEYBYTES")?;
    let public: [u8; 32] = fixed(func, &a, 2, "public_key", "SODIUM_CRYPTO_SIGN_PUBLICKEYBYTES")?;
    Ok(str_value([&secret[..], &public].concat()))
}

fn ed25519_sign(secret: &[u8; 64], message: &[u8]) -> Result<[u8; 64]> {
    use sha2::Digest;
    let expanded = sha2::Sha512::digest(&secret[..32]);
    let mut scalar_bytes = [0u8; 32];
    scalar_bytes.copy_from_slice(&expanded[..32]);
    scalar_bytes[0] &= 248;
    scalar_bytes[31] &= 127;
    scalar_bytes[31] |= 64;
    let scalar = curve25519_dalek::Scalar::from_bytes_mod_order(scalar_bytes);
    let mut hasher = sha2::Sha512::new();
    hasher.update(&expanded[32..]);
    hasher.update(message);
    let r = curve25519_dalek::Scalar::from_bytes_mod_order_wide(&hasher.finalize().into());
    let big_r = curve25519_dalek::EdwardsPoint::mul_base(&r).compress().to_bytes();
    let mut hasher = sha2::Sha512::new();
    hasher.update(big_r);
    hasher.update(&secret[32..]);
    hasher.update(message);
    let k = curve25519_dalek::Scalar::from_bytes_mod_order_wide(&hasher.finalize().into());
    let s = k * scalar + r;
    let mut out = [0u8; 64];
    out[..32].copy_from_slice(&big_r);
    out[32..].copy_from_slice(s.as_bytes());
    Ok(out)
}

fn ed25519_verify(signature: &[u8; 64], message: &[u8], public: &[u8; 32]) -> bool {
    let Ok(key) = ed25519_dalek::VerifyingKey::from_bytes(public) else { return false };
    key.verify_strict(message, &ed25519_dalek::Signature::from_bytes(signature)).is_ok()
}

pub fn sodium_crypto_sign_detached(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_sign_detached";
    let a = Args::new(func, args);
    let message = a.bytes(0, "message")?;
    let secret: [u8; 64] = fixed(func, &a, 2, "secret_key", "SODIUM_CRYPTO_SIGN_SECRETKEYBYTES")?;
    Ok(str_value(ed25519_sign(&secret, &message)?.to_vec()))
}

pub fn sodium_crypto_sign_verify_detached(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_sign_verify_detached";
    let a = Args::new(func, args);
    let signature: [u8; 64] = fixed(func, &a, 1, "signature", "SODIUM_CRYPTO_SIGN_BYTES")?;
    let message = a.bytes(1, "message")?;
    let public: [u8; 32] = fixed(func, &a, 3, "public_key", "SODIUM_CRYPTO_SIGN_PUBLICKEYBYTES")?;
    Ok(Value::Bool(ed25519_verify(&signature, &message, &public)))
}

pub fn sodium_crypto_sign(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_sign";
    let a = Args::new(func, args);
    let message = a.bytes(0, "message")?;
    let secret: [u8; 64] = fixed(func, &a, 2, "secret_key", "SODIUM_CRYPTO_SIGN_SECRETKEYBYTES")?;
    let signature = ed25519_sign(&secret, &message)?;
    Ok(str_value([&signature[..], &message].concat()))
}

pub fn sodium_crypto_sign_open(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_sign_open";
    let a = Args::new(func, args);
    let signed = a.bytes(0, "signed_message")?;
    let public: [u8; 32] = fixed(func, &a, 2, "public_key", "SODIUM_CRYPTO_SIGN_PUBLICKEYBYTES")?;
    if signed.len() < 64 {
        return Ok(Value::Bool(false));
    }
    let (signature, message) = signed.split_at(64);
    let signature: [u8; 64] = signature.try_into().unwrap_or([0; 64]);
    Ok(if ed25519_verify(&signature, message, &public) { str_value(message.to_vec()) } else { Value::Bool(false) })
}

pub fn sodium_crypto_sign_ed25519_pk_to_curve25519(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_sign_ed25519_pk_to_curve25519";
    let public: [u8; 32] = fixed(func, &Args::new(func, args), 1, "public_key", "SODIUM_CRYPTO_SIGN_PUBLICKEYBYTES")?;
    let point = curve25519_dalek::edwards::CompressedEdwardsY(public).decompress();
    match point {
        Some(point) if !point.is_small_order() && point.is_torsion_free() => Ok(str_value(point.to_montgomery().to_bytes().to_vec())),
        _ => Err(fail("conversion failed")),
    }
}

pub fn sodium_crypto_sign_ed25519_sk_to_curve25519(args: &[Value]) -> Result<Value> {
    use sha2::Digest;
    let func = "sodium_crypto_sign_ed25519_sk_to_curve25519";
    let secret: [u8; 64] = fixed(func, &Args::new(func, args), 1, "secret_key", "SODIUM_CRYPTO_SIGN_SECRETKEYBYTES")?;
    let mut out: Vec<u8> = sha2::Sha512::digest(&secret[..32])[..32].to_vec();
    out[0] &= 248;
    out[31] &= 127;
    out[31] |= 64;
    Ok(str_value(out))
}

fn x25519(scalar: [u8; 32], point: [u8; 32]) -> [u8; 32] {
    curve25519_dalek::MontgomeryPoint(point).mul_clamped(scalar).to_bytes()
}

fn x25519_base(scalar: [u8; 32]) -> [u8; 32] {
    curve25519_dalek::MontgomeryPoint::mul_base_clamped(scalar).to_bytes()
}

pub fn sodium_crypto_box_keypair(_args: &[Value]) -> Result<Value> {
    let secret = random::<32>();
    Ok(str_value([secret, x25519_base(secret)].concat()))
}

pub fn sodium_crypto_box_seed_keypair(args: &[Value]) -> Result<Value> {
    use sha2::Digest;
    let func = "sodium_crypto_box_seed_keypair";
    let seed: [u8; 32] = fixed(func, &Args::new(func, args), 1, "seed", "SODIUM_CRYPTO_BOX_SEEDBYTES")?;
    let mut secret = [0u8; 32];
    secret.copy_from_slice(&sha2::Sha512::digest(seed)[..32]);
    Ok(str_value([secret, x25519_base(secret)].concat()))
}

pub fn sodium_crypto_box_secretkey(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_box_secretkey";
    let pair: [u8; 64] = fixed(func, &Args::new(func, args), 1, "key_pair", "SODIUM_CRYPTO_BOX_KEYPAIRBYTES")?;
    Ok(str_value(pair[..32].to_vec()))
}

pub fn sodium_crypto_box_publickey(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_box_publickey";
    let pair: [u8; 64] = fixed(func, &Args::new(func, args), 1, "key_pair", "SODIUM_CRYPTO_BOX_KEYPAIRBYTES")?;
    Ok(str_value(pair[32..].to_vec()))
}

pub fn sodium_crypto_box_publickey_from_secretkey(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_box_publickey_from_secretkey";
    let secret: [u8; 32] = fixed(func, &Args::new(func, args), 1, "secret_key", "SODIUM_CRYPTO_BOX_SECRETKEYBYTES")?;
    Ok(str_value(x25519_base(secret).to_vec()))
}

pub fn sodium_crypto_box_keypair_from_secretkey_and_publickey(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_box_keypair_from_secretkey_and_publickey";
    let a = Args::new(func, args);
    let secret: [u8; 32] = fixed(func, &a, 1, "secret_key", "SODIUM_CRYPTO_BOX_SECRETKEYBYTES")?;
    let public: [u8; 32] = fixed(func, &a, 2, "public_key", "SODIUM_CRYPTO_BOX_PUBLICKEYBYTES")?;
    Ok(str_value([secret, public].concat()))
}

pub fn sodium_crypto_scalarmult(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_scalarmult";
    let a = Args::new(func, args);
    let n: [u8; 32] = fixed(func, &a, 1, "n", "SODIUM_CRYPTO_SCALARMULT_SCALARBYTES")?;
    let p: [u8; 32] = fixed(func, &a, 2, "p", "SODIUM_CRYPTO_SCALARMULT_BYTES")?;
    let shared = x25519(n, p);
    if shared.iter().all(|b| *b == 0) {
        return Err(fail("internal error"));
    }
    Ok(str_value(shared.to_vec()))
}

pub fn sodium_crypto_scalarmult_base(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_scalarmult_base";
    let n: [u8; 32] = fixed(func, &Args::new(func, args), 1, "n", "SODIUM_CRYPTO_SCALARMULT_SCALARBYTES")?;
    Ok(str_value(x25519_base(n).to_vec()))
}

fn xsalsa_keystream_xor(key: &[u8; 32], nonce: &[u8; 24], data: &mut [u8]) {
    let mut cipher = salsa20::XSalsa20::new(key.into(), nonce.into());
    cipher.apply_keystream(data);
}

fn secretbox_seal(message: &[u8], nonce: &[u8; 24], key: &[u8; 32]) -> Vec<u8> {
    let mut buffer = vec![0u8; 32];
    buffer.extend_from_slice(message);
    xsalsa_keystream_xor(key, nonce, &mut buffer);
    let poly_key: [u8; 32] = buffer[..32].try_into().unwrap_or([0; 32]);
    let tag = poly1305::Poly1305::new(&poly_key.into()).compute_unpadded(&buffer[32..]);
    [tag.as_slice(), &buffer[32..]].concat()
}

fn secretbox_open(sealed: &[u8], nonce: &[u8; 24], key: &[u8; 32]) -> Option<Vec<u8>> {
    if sealed.len() < 16 {
        return None;
    }
    let (tag, ciphertext) = sealed.split_at(16);
    let mut block = [0u8; 32];
    xsalsa_keystream_xor(key, nonce, &mut block);
    let expected = poly1305::Poly1305::new(&block.into()).compute_unpadded(ciphertext);
    if !constant_eq(expected.as_slice(), tag) {
        return None;
    }
    let mut buffer = vec![0u8; 32];
    buffer.extend_from_slice(ciphertext);
    xsalsa_keystream_xor(key, nonce, &mut buffer);
    Some(buffer[32..].to_vec())
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub fn sodium_crypto_secretbox(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_secretbox";
    let a = Args::new(func, args);
    let message = a.bytes(0, "message")?;
    let nonce: [u8; 24] = fixed(func, &a, 2, "nonce", "SODIUM_CRYPTO_SECRETBOX_NONCEBYTES")?;
    let key: [u8; 32] = fixed(func, &a, 3, "key", "SODIUM_CRYPTO_SECRETBOX_KEYBYTES")?;
    Ok(str_value(secretbox_seal(&message, &nonce, &key)))
}

pub fn sodium_crypto_secretbox_open(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_secretbox_open";
    let a = Args::new(func, args);
    let sealed = a.bytes(0, "ciphertext")?;
    let nonce: [u8; 24] = fixed(func, &a, 2, "nonce", "SODIUM_CRYPTO_SECRETBOX_NONCEBYTES")?;
    let key: [u8; 32] = fixed(func, &a, 3, "key", "SODIUM_CRYPTO_SECRETBOX_KEYBYTES")?;
    Ok(secretbox_open(&sealed, &nonce, &key).map_or(Value::Bool(false), str_value))
}

pub fn sodium_crypto_secretbox_keygen(_args: &[Value]) -> Result<Value> {
    Ok(str_value(random::<32>().to_vec()))
}

fn box_key(secret: &[u8], public: &[u8]) -> Option<[u8; 32]> {
    let shared = x25519(secret.try_into().ok()?, public.try_into().ok()?);
    if shared.iter().all(|b| *b == 0) {
        return None;
    }
    let derived = salsa20::hsalsa::<chacha20poly1305::consts::U10>(&shared.into(), &[0u8; 16].into());
    derived.as_slice().try_into().ok()
}

pub fn sodium_crypto_box(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_box";
    let a = Args::new(func, args);
    let message = a.bytes(0, "message")?;
    let nonce: [u8; 24] = fixed(func, &a, 2, "nonce", "SODIUM_CRYPTO_BOX_NONCEBYTES")?;
    let pair: [u8; 64] = fixed(func, &a, 3, "key_pair", "SODIUM_CRYPTO_BOX_KEYPAIRBYTES")?;
    let key = box_key(&pair[..32], &pair[32..]).ok_or_else(|| fail("internal error"))?;
    Ok(str_value(secretbox_seal(&message, &nonce, &key)))
}

pub fn sodium_crypto_box_open(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_box_open";
    let a = Args::new(func, args);
    let sealed = a.bytes(0, "ciphertext")?;
    let nonce: [u8; 24] = fixed(func, &a, 2, "nonce", "SODIUM_CRYPTO_BOX_NONCEBYTES")?;
    let pair: [u8; 64] = fixed(func, &a, 3, "key_pair", "SODIUM_CRYPTO_BOX_KEYPAIRBYTES")?;
    let Some(key) = box_key(&pair[..32], &pair[32..]) else { return Ok(Value::Bool(false)) };
    Ok(secretbox_open(&sealed, &nonce, &key).map_or(Value::Bool(false), str_value))
}

fn seal_nonce(ephemeral: &[u8], recipient: &[u8]) -> [u8; 24] {
    blake2b(&[ephemeral, recipient].concat(), &[], 24).try_into().unwrap_or([0; 24])
}

pub fn sodium_crypto_box_seal(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_box_seal";
    let a = Args::new(func, args);
    let message = a.bytes(0, "message")?;
    let public: [u8; 32] = fixed(func, &a, 2, "public_key", "SODIUM_CRYPTO_BOX_PUBLICKEYBYTES")?;
    let secret = random::<32>();
    let ephemeral = x25519_base(secret);
    let key = box_key(&secret, &public).ok_or_else(|| fail("internal error"))?;
    let sealed = secretbox_seal(&message, &seal_nonce(&ephemeral, &public), &key);
    Ok(str_value([&ephemeral[..], &sealed].concat()))
}

pub fn sodium_crypto_box_seal_open(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_box_seal_open";
    let a = Args::new(func, args);
    let sealed = a.bytes(0, "ciphertext")?;
    let pair: [u8; 64] = fixed(func, &a, 2, "key_pair", "SODIUM_CRYPTO_BOX_KEYPAIRBYTES")?;
    if sealed.len() < 48 {
        return Ok(Value::Bool(false));
    }
    let (ephemeral, body) = sealed.split_at(32);
    let Some(key) = box_key(&pair[..32], ephemeral) else { return Ok(Value::Bool(false)) };
    Ok(secretbox_open(body, &seal_nonce(ephemeral, &pair[32..]), &key).map_or(Value::Bool(false), str_value))
}

#[derive(Clone, Copy)]
enum Aead {
    Aes256Gcm,
    ChaCha,
    ChaChaIetf,
    XChaChaIetf,
}

impl Aead {
    fn nonce_len(self) -> usize {
        match self {
            Aead::Aes256Gcm | Aead::ChaChaIetf => 12,
            Aead::ChaCha => 8,
            Aead::XChaChaIetf => 24,
        }
    }

    fn constant(self) -> &'static str {
        match self {
            Aead::Aes256Gcm => "SODIUM_CRYPTO_AEAD_AES256GCM",
            Aead::ChaCha => "SODIUM_CRYPTO_AEAD_CHACHA20POLY1305",
            Aead::ChaChaIetf => "SODIUM_CRYPTO_AEAD_CHACHA20POLY1305_IETF",
            Aead::XChaChaIetf => "SODIUM_CRYPTO_AEAD_XCHACHA20POLY1305_IETF",
        }
    }

    fn seal(self, key: &[u8], nonce: &[u8], ad: &[u8], message: &[u8]) -> Option<Vec<u8>> {
        let mut buffer = message.to_vec();
        let tag = match self {
            Aead::Aes256Gcm => {
                let cipher = aes_gcm::Aes256Gcm::new_from_slice(key).ok()?;
                cipher.encrypt_inout_detached(nonce.try_into().ok()?, ad, buffer.as_mut_slice().into()).ok()?.to_vec()
            }
            Aead::ChaChaIetf => {
                let cipher = chacha20poly1305::ChaCha20Poly1305::new_from_slice(key).ok()?;
                cipher.encrypt_inout_detached(nonce.try_into().ok()?, ad, buffer.as_mut_slice().into()).ok()?.to_vec()
            }
            Aead::XChaChaIetf => {
                let cipher = chacha20poly1305::XChaCha20Poly1305::new_from_slice(key).ok()?;
                cipher.encrypt_inout_detached(nonce.try_into().ok()?, ad, buffer.as_mut_slice().into()).ok()?.to_vec()
            }
            Aead::ChaCha => legacy_chacha(key, nonce, ad, &mut buffer, true)?,
        };
        buffer.extend_from_slice(&tag);
        Some(buffer)
    }

    fn open(self, key: &[u8], nonce: &[u8], ad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
        if sealed.len() < 16 {
            return None;
        }
        let (body, tag) = sealed.split_at(sealed.len() - 16);
        let mut buffer = body.to_vec();
        let ok = match self {
            Aead::Aes256Gcm => {
                let cipher = aes_gcm::Aes256Gcm::new_from_slice(key).ok()?;
                cipher.decrypt_inout_detached(nonce.try_into().ok()?, ad, buffer.as_mut_slice().into(), tag.try_into().ok()?).is_ok()
            }
            Aead::ChaChaIetf => {
                let cipher = chacha20poly1305::ChaCha20Poly1305::new_from_slice(key).ok()?;
                cipher.decrypt_inout_detached(nonce.try_into().ok()?, ad, buffer.as_mut_slice().into(), tag.try_into().ok()?).is_ok()
            }
            Aead::XChaChaIetf => {
                let cipher = chacha20poly1305::XChaCha20Poly1305::new_from_slice(key).ok()?;
                cipher.decrypt_inout_detached(nonce.try_into().ok()?, ad, buffer.as_mut_slice().into(), tag.try_into().ok()?).is_ok()
            }
            Aead::ChaCha => {
                let expected = legacy_chacha(key, nonce, ad, &mut buffer, false)?;
                constant_eq(&expected, tag)
            }
        };
        ok.then_some(buffer)
    }
}

fn legacy_chacha(key: &[u8], nonce: &[u8], ad: &[u8], buffer: &mut [u8], encrypt: bool) -> Option<Vec<u8>> {
    let key: [u8; 32] = key.try_into().ok()?;
    let nonce: [u8; 8] = nonce.try_into().ok()?;
    let mut stream = chacha20::ChaCha20Legacy::new(&key.into(), &nonce.into());
    let mut poly_key = [0u8; 64];
    stream.apply_keystream(&mut poly_key);
    if encrypt {
        stream.apply_keystream(buffer);
    }
    let mut mac_input = ad.to_vec();
    mac_input.extend_from_slice(&(ad.len() as u64).to_le_bytes());
    mac_input.extend_from_slice(buffer);
    mac_input.extend_from_slice(&(buffer.len() as u64).to_le_bytes());
    let poly: [u8; 32] = poly_key[..32].try_into().ok()?;
    let tag = poly1305::Poly1305::new(&poly.into()).compute_unpadded(&mac_input).to_vec();
    if !encrypt {
        stream.apply_keystream(buffer);
    }
    Some(tag)
}

fn aead_encrypt(func: &'static str, args: &[Value], aead: Aead) -> Result<Value> {
    let a = Args::new(func, args);
    let message = a.bytes(0, "message")?;
    let ad = a.bytes(1, "additional_data")?;
    let nonce = a.bytes(2, "nonce")?;
    let key = a.bytes(3, "key")?;
    if nonce.len() != aead.nonce_len() {
        return Err(length_error(func, 3, "nonce", &format!("{}_NPUBBYTES", aead.constant())));
    }
    if key.len() != 32 {
        return Err(length_error(func, 4, "key", &format!("{}_KEYBYTES", aead.constant())));
    }
    aead.seal(&key, &nonce, &ad, &message).map(str_value).ok_or_else(|| fail("internal error"))
}

fn aead_decrypt(func: &'static str, args: &[Value], aead: Aead) -> Result<Value> {
    let a = Args::new(func, args);
    let sealed = a.bytes(0, "ciphertext")?;
    let ad = a.bytes(1, "additional_data")?;
    let nonce = a.bytes(2, "nonce")?;
    let key = a.bytes(3, "key")?;
    if nonce.len() != aead.nonce_len() {
        return Err(length_error(func, 3, "nonce", &format!("{}_NPUBBYTES", aead.constant())));
    }
    if key.len() != 32 {
        return Err(length_error(func, 4, "key", &format!("{}_KEYBYTES", aead.constant())));
    }
    Ok(aead.open(&key, &nonce, &ad, &sealed).map_or(Value::Bool(false), str_value))
}

pub fn sodium_crypto_aead_aes256gcm_is_available(_args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(true))
}

pub fn sodium_crypto_aead_aes256gcm_encrypt(args: &[Value]) -> Result<Value> {
    aead_encrypt("sodium_crypto_aead_aes256gcm_encrypt", args, Aead::Aes256Gcm)
}

pub fn sodium_crypto_aead_aes256gcm_decrypt(args: &[Value]) -> Result<Value> {
    aead_decrypt("sodium_crypto_aead_aes256gcm_decrypt", args, Aead::Aes256Gcm)
}

pub fn sodium_crypto_aead_chacha20poly1305_encrypt(args: &[Value]) -> Result<Value> {
    aead_encrypt("sodium_crypto_aead_chacha20poly1305_encrypt", args, Aead::ChaCha)
}

pub fn sodium_crypto_aead_chacha20poly1305_decrypt(args: &[Value]) -> Result<Value> {
    aead_decrypt("sodium_crypto_aead_chacha20poly1305_decrypt", args, Aead::ChaCha)
}

pub fn sodium_crypto_aead_chacha20poly1305_ietf_encrypt(args: &[Value]) -> Result<Value> {
    aead_encrypt("sodium_crypto_aead_chacha20poly1305_ietf_encrypt", args, Aead::ChaChaIetf)
}

pub fn sodium_crypto_aead_chacha20poly1305_ietf_decrypt(args: &[Value]) -> Result<Value> {
    aead_decrypt("sodium_crypto_aead_chacha20poly1305_ietf_decrypt", args, Aead::ChaChaIetf)
}

pub fn sodium_crypto_aead_xchacha20poly1305_ietf_encrypt(args: &[Value]) -> Result<Value> {
    aead_encrypt("sodium_crypto_aead_xchacha20poly1305_ietf_encrypt", args, Aead::XChaChaIetf)
}

pub fn sodium_crypto_aead_xchacha20poly1305_ietf_decrypt(args: &[Value]) -> Result<Value> {
    aead_decrypt("sodium_crypto_aead_xchacha20poly1305_ietf_decrypt", args, Aead::XChaChaIetf)
}

pub fn sodium_crypto_aead_aes256gcm_keygen(_args: &[Value]) -> Result<Value> {
    Ok(str_value(random::<32>().to_vec()))
}

pub fn sodium_crypto_aead_chacha20poly1305_keygen(_args: &[Value]) -> Result<Value> {
    Ok(str_value(random::<32>().to_vec()))
}

pub fn sodium_crypto_aead_chacha20poly1305_ietf_keygen(_args: &[Value]) -> Result<Value> {
    Ok(str_value(random::<32>().to_vec()))
}

pub fn sodium_crypto_aead_xchacha20poly1305_ietf_keygen(_args: &[Value]) -> Result<Value> {
    Ok(str_value(random::<32>().to_vec()))
}

pub fn sodium_crypto_auth(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_auth";
    let a = Args::new(func, args);
    let message = a.bytes(0, "message")?;
    let key: [u8; 32] = fixed(func, &a, 2, "key", "SODIUM_CRYPTO_AUTH_KEYBYTES")?;
    let mac = super::hashing::hmac("sha512", &key, &message).unwrap_or_default();
    Ok(str_value(mac[..32].to_vec()))
}

pub fn sodium_crypto_auth_verify(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_auth_verify";
    let a = Args::new(func, args);
    let mac: [u8; 32] = fixed(func, &a, 1, "mac", "SODIUM_CRYPTO_AUTH_BYTES")?;
    let message = a.bytes(1, "message")?;
    let key: [u8; 32] = fixed(func, &a, 3, "key", "SODIUM_CRYPTO_AUTH_KEYBYTES")?;
    let expected = super::hashing::hmac("sha512", &key, &message).unwrap_or_default();
    Ok(Value::Bool(constant_eq(&expected[..32], &mac)))
}

pub fn sodium_crypto_auth_keygen(_args: &[Value]) -> Result<Value> {
    Ok(str_value(random::<32>().to_vec()))
}

pub fn sodium_bin2hex(args: &[Value]) -> Result<Value> {
    let bytes = Args::new("sodium_bin2hex", args).bytes(0, "string")?;
    Ok(Value::Str(bytes.iter().map(|b| format!("{b:02x}")).collect()))
}

pub fn sodium_hex2bin(args: &[Value]) -> Result<Value> {
    let a = Args::new("sodium_hex2bin", args);
    let text = a.bytes(0, "string")?;
    let ignore = a.bytes_or(1, "ignore", "")?;
    let mut out = Vec::new();
    let mut high: Option<u8> = None;
    for c in &text {
        let digit = (*c as char).to_digit(16);
        match (digit, high) {
            (Some(d), None) => high = Some(d as u8),
            (Some(d), Some(h)) => {
                out.push((h << 4) | d as u8);
                high = None;
            }
            (None, None) if ignore.contains(c) => {}
            _ => return Err(fail("sodium_hex2bin(): Argument #1 ($string) must be a valid hexadecimal string")),
        }
    }
    if high.is_some() {
        return Err(fail("sodium_hex2bin(): Argument #1 ($string) must be a valid hexadecimal string"));
    }
    Ok(str_value(out))
}

fn base64_alphabet(variant: i64) -> &'static [u8; 64] {
    if variant & 4 != 0 {
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_"
    } else {
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
    }
}

fn valid_variant(variant: i64) -> bool {
    (variant as u64) & !0x6 == 0x1
}

pub fn sodium_bin2base64(args: &[Value]) -> Result<Value> {
    let a = Args::new("sodium_bin2base64", args);
    let bytes = a.bytes(0, "string")?;
    let variant = a.int(1, "id")?;
    if !valid_variant(variant) {
        return Err(fail("sodium_bin2base64(): Argument #2 ($id) must be a valid base64 variant identifier"));
    }
    let alphabet = base64_alphabet(variant);
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |acc, (i, b)| acc | (u32::from(*b) << (16 - 8 * i)));
        let chars = chunk.len() + 1;
        for i in 0..chars {
            out.push(char::from(alphabet[((n >> (18 - 6 * i)) & 63) as usize]));
        }
        if variant & 2 == 0 {
            out.extend(std::iter::repeat_n('=', 4 - chars));
        }
    }
    Ok(Value::Str(out))
}

pub fn sodium_base642bin(args: &[Value]) -> Result<Value> {
    let a = Args::new("sodium_base642bin", args);
    let text = a.bytes(0, "string")?;
    let variant = a.int(1, "id")?;
    let ignore = a.bytes_or(2, "ignore", "")?;
    if !valid_variant(variant) {
        return Err(fail("sodium_base642bin(): Argument #2 ($id) must be a valid base64 variant identifier"));
    }
    let invalid = || fail("sodium_base642bin(): Argument #1 ($string) must be a valid base64 string");
    let alphabet = base64_alphabet(variant);
    let mut out = Vec::new();
    let mut acc: u32 = 0;
    let mut acc_len = 0u32;
    let mut at = 0;
    while at < text.len() {
        let c = text[at];
        match alphabet.iter().position(|x| *x == c) {
            Some(d) => {
                acc = (acc << 6) | d as u32;
                acc_len += 6;
                if acc_len >= 8 {
                    acc_len -= 8;
                    out.push((acc >> acc_len) as u8);
                }
            }
            None if ignore.contains(&c) => {}
            None => break,
        }
        at += 1;
    }
    if acc_len > 4 || acc & ((1 << acc_len) - 1) != 0 {
        return Err(invalid());
    }
    if variant & 2 == 0 {
        let mut padding = acc_len / 2;
        while padding > 0 {
            match text.get(at) {
                Some(b'=') => padding -= 1,
                Some(c) if ignore.contains(c) => {}
                _ => return Err(invalid()),
            }
            at += 1;
        }
    }
    while at < text.len() {
        if !ignore.contains(&text[at]) {
            return Err(invalid());
        }
        at += 1;
    }
    Ok(str_value(out))
}

pub fn sodium_increment(target: &mut Value, _args: &[Value]) -> Result<Value> {
    if !matches!(target, Value::Str(_)) {
        return Err(Error::type_error(format!("sodium_increment(): Argument #1 ($string) must be of type string, {} given", super::args::given_name(target))));
    }
    let mut bytes = crate::bytes::into_bytes(target.to_php_string());
    for b in bytes.iter_mut() {
        let (value, carry) = b.overflowing_add(1);
        *b = value;
        if !carry {
            break;
        }
    }
    *target = str_value(bytes);
    Ok(Value::Null)
}

pub fn sodium_add(target: &mut Value, args: &[Value]) -> Result<Value> {
    if !matches!(target, Value::Str(_)) {
        return Err(Error::type_error(format!("sodium_add(): Argument #1 ($string1) must be of type string, {} given", super::args::given_name(target))));
    }
    let mut bytes = crate::bytes::into_bytes(target.to_php_string());
    let other = crate::bytes::into_bytes(args.first().map(Value::to_php_string).unwrap_or_default());
    if bytes.len() != other.len() {
        return Err(fail("sodium_add(): Argument #1 ($string1) and argument #2 ($string_2) must have the same length"));
    }
    let mut carry = 0u16;
    for (a, b) in bytes.iter_mut().zip(&other) {
        let sum = u16::from(*a) + u16::from(*b) + carry;
        *a = sum as u8;
        carry = sum >> 8;
    }
    *target = str_value(bytes);
    Ok(Value::Null)
}

pub fn sodium_compare(args: &[Value]) -> Result<Value> {
    let a = Args::new("sodium_compare", args);
    let left = a.bytes(0, "string1")?;
    let right = a.bytes(1, "string2")?;
    if left.len() != right.len() {
        return Err(fail("sodium_compare(): Argument #1 ($string1) and argument #2 ($string_2) must have the same length"));
    }
    let ordering = left.iter().rev().cmp(right.iter().rev());
    Ok(Value::Int(ordering as i64))
}

pub fn sodium_memcmp(args: &[Value]) -> Result<Value> {
    let a = Args::new("sodium_memcmp", args);
    let left = a.bytes(0, "string1")?;
    let right = a.bytes(1, "string2")?;
    if left.len() != right.len() {
        return Err(fail("sodium_memcmp(): Argument #1 ($string1) and argument #2 ($string_2) must have the same length"));
    }
    Ok(Value::Int(if constant_eq(&left, &right) { 0 } else { -1 }))
}

pub fn sodium_memzero(target: &mut Value, _args: &[Value]) -> Result<Value> {
    if !matches!(target, Value::Str(_)) {
        return Err(Error::type_error(format!("sodium_memzero(): Argument #1 ($string) must be of type string, {} given", super::args::given_name(target))));
    }
    *target = Value::Null;
    Ok(Value::Null)
}

pub fn sodium_pad(args: &[Value]) -> Result<Value> {
    let a = Args::new("sodium_pad", args);
    let mut bytes = a.bytes(0, "string")?;
    let block = a.int(1, "block_size")?;
    if block <= 0 {
        return Err(fail("sodium_pad(): Argument #2 ($block_size) must be greater than 0"));
    }
    let block = block as usize;
    let padding = block - bytes.len() % block;
    bytes.push(0x80);
    bytes.extend(std::iter::repeat_n(0u8, padding - 1));
    Ok(str_value(bytes))
}

pub fn sodium_unpad(args: &[Value]) -> Result<Value> {
    let a = Args::new("sodium_unpad", args);
    let bytes = a.bytes(0, "string")?;
    let block = a.int(1, "block_size")?;
    if block <= 0 {
        return Err(fail("sodium_unpad(): Argument #2 ($block_size) must be greater than 0"));
    }
    let block = block as usize;
    if bytes.len() < block {
        return Err(fail("sodium_unpad(): Argument #1 ($string) must be at least as long as the block size"));
    }
    let tail = &bytes[bytes.len() - block..];
    let Some(marker) = tail.iter().rposition(|b| *b != 0) else { return Err(fail("invalid padding")) };
    if tail[marker] != 0x80 {
        return Err(fail("invalid padding"));
    }
    Ok(str_value(bytes[..bytes.len() - block + marker].to_vec()))
}

fn pwhash_params(func: &str, a: &Args<'_>, base: usize) -> Result<(u32, u32, argon2::Algorithm)> {
    let opslimit = a.int(base, "opslimit")?;
    let memlimit = a.int(base + 1, "memlimit")?;
    let algo = a.int_or(base + 2, "algo", 2)?;
    if opslimit <= 0 {
        return Err(fail(format!("{func}(): Argument #{} ($opslimit) must be greater than 0", base + 1)));
    }
    if memlimit <= 0 {
        return Err(fail(format!("{func}(): Argument #{} ($memlimit) must be greater than 0", base + 2)));
    }
    let algorithm = match algo {
        1 => argon2::Algorithm::Argon2i,
        2 => argon2::Algorithm::Argon2id,
        _ => return Err(fail(format!("{func}(): Argument #{} ($algo) must be a valid password hashing algorithm", base + 3))),
    };
    if opslimit < 1 || (algo == 1 && opslimit < 3) {
        return Err(fail(format!("{func}(): Argument #{} ($opslimit) must be greater than or equal to {}", base + 1, if algo == 1 { 3 } else { 1 })));
    }
    if memlimit < 8192 {
        return Err(fail(format!("{func}(): Argument #{} ($memlimit) must be greater than or equal to 8192", base + 2)));
    }
    Ok((opslimit as u32, (memlimit / 1024) as u32, algorithm))
}

pub fn sodium_crypto_pwhash(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_pwhash";
    let a = Args::new(func, args);
    let length = a.int(0, "length")?;
    let password = a.bytes(1, "password")?;
    let salt = a.bytes(2, "salt")?;
    if length <= 0 {
        return Err(fail(format!("{func}(): Argument #1 ($length) must be greater than 0")));
    }
    if length < 16 {
        return Err(fail(format!("{func}(): Argument #1 ($length) must be greater than or equal to 16")));
    }
    if salt.len() != 16 {
        return Err(length_error(func, 3, "salt", "SODIUM_CRYPTO_PWHASH_SALTBYTES"));
    }
    let (ops, mem, algorithm) = pwhash_params(func, &a, 3)?;
    let params = argon2::Params::new(mem, ops, 1, Some(length as usize)).map_err(|_| fail("internal error"))?;
    let mut out = vec![0u8; length as usize];
    argon2::Argon2::new(algorithm, argon2::Version::V0x13, params)
        .hash_password_into(&password, &salt, &mut out)
        .map_err(|_| fail("internal error"))?;
    Ok(str_value(out))
}

pub fn sodium_crypto_pwhash_str(args: &[Value]) -> Result<Value> {
    use base64::Engine;
    let func = "sodium_crypto_pwhash_str";
    let a = Args::new(func, args);
    let password = a.bytes(0, "password")?;
    let (ops, mem, _) = pwhash_params(func, &a, 1)?;
    let salt = super::crypto::random_bytes_vec(16);
    let params = argon2::Params::new(mem, ops, 1, Some(32)).map_err(|_| fail("internal error"))?;
    let mut out = vec![0u8; 32];
    argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params)
        .hash_password_into(&password, &salt, &mut out)
        .map_err(|_| fail("internal error"))?;
    let b64 = base64::engine::general_purpose::STANDARD_NO_PAD;
    Ok(Value::Str(format!("$argon2id$v=19$m={mem},t={ops},p=1${}${}", b64.encode(&salt), b64.encode(&out))))
}

pub fn sodium_crypto_pwhash_str_verify(args: &[Value]) -> Result<Value> {
    let a = Args::new("sodium_crypto_pwhash_str_verify", args);
    let hash = a.string(0, "hash")?;
    let password = a.bytes(1, "password")?;
    super::password::password_verify(&[str_value(password), Value::Str(hash)])
}

pub fn sodium_crypto_stream_xchacha20(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_stream_xchacha20";
    let a = Args::new(func, args);
    let length = a.int(0, "length")?;
    if length <= 0 {
        return Err(fail(format!("{func}(): Argument #1 ($length) must be greater than 0")));
    }
    let nonce: [u8; 24] = fixed(func, &a, 2, "nonce", "SODIUM_CRYPTO_STREAM_XCHACHA20_NONCEBYTES")?;
    let key: [u8; 32] = fixed(func, &a, 3, "key", "SODIUM_CRYPTO_STREAM_XCHACHA20_KEYBYTES")?;
    let mut out = vec![0u8; length as usize];
    chacha20::XChaCha20::new(&key.into(), &nonce.into()).apply_keystream(&mut out);
    Ok(str_value(out))
}

pub fn sodium_crypto_stream_xchacha20_xor(args: &[Value]) -> Result<Value> {
    let func = "sodium_crypto_stream_xchacha20_xor";
    let a = Args::new(func, args);
    let mut message = a.bytes(0, "message")?;
    let nonce: [u8; 24] = fixed(func, &a, 2, "nonce", "SODIUM_CRYPTO_STREAM_XCHACHA20_NONCEBYTES")?;
    let key: [u8; 32] = fixed(func, &a, 3, "key", "SODIUM_CRYPTO_STREAM_XCHACHA20_KEYBYTES")?;
    chacha20::XChaCha20::new(&key.into(), &nonce.into()).apply_keystream(&mut message);
    Ok(str_value(message))
}

pub fn sodium_constant(name: &str) -> Option<i64> {
    Some(match name {
        "SODIUM_LIBRARY_MAJOR_VERSION" => 10,
        "SODIUM_LIBRARY_MINOR_VERSION" => 3,
        "SODIUM_CRYPTO_AEAD_AES256GCM_KEYBYTES"
        | "SODIUM_CRYPTO_AEAD_CHACHA20POLY1305_KEYBYTES"
        | "SODIUM_CRYPTO_AEAD_CHACHA20POLY1305_IETF_KEYBYTES"
        | "SODIUM_CRYPTO_AEAD_XCHACHA20POLY1305_IETF_KEYBYTES" => 32,
        "SODIUM_CRYPTO_AEAD_AES256GCM_NSECBYTES"
        | "SODIUM_CRYPTO_AEAD_CHACHA20POLY1305_NSECBYTES"
        | "SODIUM_CRYPTO_AEAD_CHACHA20POLY1305_IETF_NSECBYTES"
        | "SODIUM_CRYPTO_AEAD_XCHACHA20POLY1305_IETF_NSECBYTES" => 0,
        "SODIUM_CRYPTO_AEAD_AES256GCM_NPUBBYTES" | "SODIUM_CRYPTO_AEAD_CHACHA20POLY1305_IETF_NPUBBYTES" => 12,
        "SODIUM_CRYPTO_AEAD_CHACHA20POLY1305_NPUBBYTES" => 8,
        "SODIUM_CRYPTO_AEAD_XCHACHA20POLY1305_IETF_NPUBBYTES" => 24,
        "SODIUM_CRYPTO_AEAD_AES256GCM_ABYTES"
        | "SODIUM_CRYPTO_AEAD_CHACHA20POLY1305_ABYTES"
        | "SODIUM_CRYPTO_AEAD_CHACHA20POLY1305_IETF_ABYTES"
        | "SODIUM_CRYPTO_AEAD_XCHACHA20POLY1305_IETF_ABYTES" => 16,
        "SODIUM_CRYPTO_AUTH_BYTES" | "SODIUM_CRYPTO_AUTH_KEYBYTES" => 32,
        "SODIUM_CRYPTO_BOX_SEALBYTES" => 48,
        "SODIUM_CRYPTO_BOX_SECRETKEYBYTES" | "SODIUM_CRYPTO_BOX_PUBLICKEYBYTES" | "SODIUM_CRYPTO_BOX_SEEDBYTES" => 32,
        "SODIUM_CRYPTO_BOX_KEYPAIRBYTES" => 64,
        "SODIUM_CRYPTO_BOX_MACBYTES" => 16,
        "SODIUM_CRYPTO_BOX_NONCEBYTES" => 24,
        "SODIUM_CRYPTO_KDF_BYTES_MIN" => 16,
        "SODIUM_CRYPTO_KDF_BYTES_MAX" => 64,
        "SODIUM_CRYPTO_KDF_CONTEXTBYTES" => 8,
        "SODIUM_CRYPTO_KDF_KEYBYTES" => 32,
        "SODIUM_CRYPTO_KX_SEEDBYTES" | "SODIUM_CRYPTO_KX_SESSIONKEYBYTES" | "SODIUM_CRYPTO_KX_PUBLICKEYBYTES" | "SODIUM_CRYPTO_KX_SECRETKEYBYTES" => 32,
        "SODIUM_CRYPTO_KX_KEYPAIRBYTES" => 64,
        "SODIUM_CRYPTO_SECRETSTREAM_XCHACHA20POLY1305_ABYTES" => 17,
        "SODIUM_CRYPTO_SECRETSTREAM_XCHACHA20POLY1305_HEADERBYTES" => 24,
        "SODIUM_CRYPTO_SECRETSTREAM_XCHACHA20POLY1305_KEYBYTES" => 32,
        "SODIUM_CRYPTO_SECRETSTREAM_XCHACHA20POLY1305_MESSAGEBYTES_MAX" => 274_877_906_816,
        "SODIUM_CRYPTO_SECRETSTREAM_XCHACHA20POLY1305_TAG_MESSAGE" => 0,
        "SODIUM_CRYPTO_SECRETSTREAM_XCHACHA20POLY1305_TAG_PUSH" => 1,
        "SODIUM_CRYPTO_SECRETSTREAM_XCHACHA20POLY1305_TAG_REKEY" => 2,
        "SODIUM_CRYPTO_SECRETSTREAM_XCHACHA20POLY1305_TAG_FINAL" => 3,
        "SODIUM_CRYPTO_GENERICHASH_BYTES" | "SODIUM_CRYPTO_GENERICHASH_KEYBYTES" => 32,
        "SODIUM_CRYPTO_GENERICHASH_BYTES_MIN" | "SODIUM_CRYPTO_GENERICHASH_KEYBYTES_MIN" => 16,
        "SODIUM_CRYPTO_GENERICHASH_BYTES_MAX" | "SODIUM_CRYPTO_GENERICHASH_KEYBYTES_MAX" => 64,
        "SODIUM_CRYPTO_PWHASH_ALG_ARGON2I13" => 1,
        "SODIUM_CRYPTO_PWHASH_ALG_ARGON2ID13" | "SODIUM_CRYPTO_PWHASH_ALG_DEFAULT" => 2,
        "SODIUM_CRYPTO_PWHASH_SALTBYTES" => 16,
        "SODIUM_CRYPTO_PWHASH_OPSLIMIT_INTERACTIVE" => 2,
        "SODIUM_CRYPTO_PWHASH_MEMLIMIT_INTERACTIVE" => 67_108_864,
        "SODIUM_CRYPTO_PWHASH_OPSLIMIT_MODERATE" => 3,
        "SODIUM_CRYPTO_PWHASH_MEMLIMIT_MODERATE" => 268_435_456,
        "SODIUM_CRYPTO_PWHASH_OPSLIMIT_SENSITIVE" => 4,
        "SODIUM_CRYPTO_PWHASH_MEMLIMIT_SENSITIVE" => 1_073_741_824,
        "SODIUM_CRYPTO_PWHASH_SCRYPTSALSA208SHA256_SALTBYTES" => 32,
        "SODIUM_CRYPTO_PWHASH_SCRYPTSALSA208SHA256_OPSLIMIT_INTERACTIVE" => 524_288,
        "SODIUM_CRYPTO_PWHASH_SCRYPTSALSA208SHA256_MEMLIMIT_INTERACTIVE" => 16_777_216,
        "SODIUM_CRYPTO_PWHASH_SCRYPTSALSA208SHA256_OPSLIMIT_SENSITIVE" => 33_554_432,
        "SODIUM_CRYPTO_PWHASH_SCRYPTSALSA208SHA256_MEMLIMIT_SENSITIVE" => 1_073_741_824,
        "SODIUM_CRYPTO_SCALARMULT_BYTES" | "SODIUM_CRYPTO_SCALARMULT_SCALARBYTES" => 32,
        "SODIUM_CRYPTO_SHORTHASH_BYTES" => 8,
        "SODIUM_CRYPTO_SHORTHASH_KEYBYTES" => 16,
        "SODIUM_CRYPTO_SECRETBOX_KEYBYTES" => 32,
        "SODIUM_CRYPTO_SECRETBOX_MACBYTES" => 16,
        "SODIUM_CRYPTO_SECRETBOX_NONCEBYTES" => 24,
        "SODIUM_CRYPTO_SIGN_BYTES" => 64,
        "SODIUM_CRYPTO_SIGN_SEEDBYTES" | "SODIUM_CRYPTO_SIGN_PUBLICKEYBYTES" => 32,
        "SODIUM_CRYPTO_SIGN_SECRETKEYBYTES" => 64,
        "SODIUM_CRYPTO_SIGN_KEYPAIRBYTES" => 96,
        "SODIUM_CRYPTO_STREAM_NONCEBYTES" | "SODIUM_CRYPTO_STREAM_XCHACHA20_NONCEBYTES" => 24,
        "SODIUM_CRYPTO_STREAM_KEYBYTES" | "SODIUM_CRYPTO_STREAM_XCHACHA20_KEYBYTES" => 32,
        "SODIUM_BASE64_VARIANT_ORIGINAL" => 1,
        "SODIUM_BASE64_VARIANT_ORIGINAL_NO_PADDING" => 3,
        "SODIUM_BASE64_VARIANT_URLSAFE" => 5,
        "SODIUM_BASE64_VARIANT_URLSAFE_NO_PADDING" => 7,
        "SODIUM_CRYPTO_SCALARMULT_RISTRETTO255_BYTES"
        | "SODIUM_CRYPTO_SCALARMULT_RISTRETTO255_SCALARBYTES"
        | "SODIUM_CRYPTO_CORE_RISTRETTO255_BYTES"
        | "SODIUM_CRYPTO_CORE_RISTRETTO255_SCALARBYTES" => 32,
        "SODIUM_CRYPTO_CORE_RISTRETTO255_HASHBYTES" | "SODIUM_CRYPTO_CORE_RISTRETTO255_NONREDUCEDSCALARBYTES" => 64,
        _ => return None,
    })
}
