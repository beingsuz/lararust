use crypto_bigint::modular::{BoxedMontyForm, BoxedMontyParams};
use crypto_bigint::{BoxedUint, Odd};

use super::args::Args;
use super::diag::warning;
use super::openssl_der as der;
use super::openssl_key::{
    self as keys, Curve, DECODER_UNSUPPORTED, ExportCipher, Key, RsaKey, UNSUPPORTED_KEYTYPE, key_of, key_value, push_error,
    push_errors, with_curve,
};
use super::util::str_value;
use crate::{Array, Error, Result, Value};

const PKCS1_PADDING: i64 = 1;
const NO_PADDING: i64 = 3;
const PKCS1_OAEP_PADDING: i64 = 4;

const RSA_LIB: &str = "error:1C880004:Provider routines::RSA lib";
const SIGNATURE_FAILURE: &str = "error:030000EA:digital envelope routines::provider signature failure";
const TOO_LARGE_FOR_KEY: &str = "error:0200006E:rsa routines::data too large for key size";
const TOO_SMALL_FOR_KEY: &str = "error:0200007A:rsa routines::data too small for key size";
const TOO_LARGE_FOR_MODULUS: &str = "error:02000084:rsa routines::data too large for modulus";
const GREATER_THAN_MOD_LEN: &str = "error:0200006C:rsa routines::data greater than mod len";
const UNKNOWN_PADDING: &str = "error:02000076:rsa routines::unknown padding type";
const ILLEGAL_PADDING: &str = "error:1C8000A5:Provider routines::illegal or unsupported padding mode";
const INVALID_DIGEST: &str = "error:1C80007A:Provider routines::invalid digest";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Md {
    Md4,
    Md5,
    Md5Sha1,
    Sha1,
    Sha224,
    Sha256,
    Sha384,
    Sha512,
    Sha512_224,
    Sha512_256,
    Sha3_224,
    Sha3_256,
    Sha3_384,
    Sha3_512,
    Ripemd160,
    Whirlpool,
    Blake2b512,
    Blake2s256,
}

pub const MD_METHODS: &[&str] = &[
    "blake2b512", "blake2s256", "md4", "md5", "md5-sha1", "ripemd160", "sha1", "sha224", "sha256", "sha3-224", "sha3-256", "sha3-384", "sha3-512", "sha384",
    "sha512", "sha512-224", "sha512-256", "whirlpool",
];

pub const MD_ALIASES: &[&str] = &[
    "RSA-MD4", "RSA-MD5", "RSA-RIPEMD160", "RSA-SHA1", "RSA-SHA1-2", "RSA-SHA224", "RSA-SHA256", "RSA-SHA3-224", "RSA-SHA3-256", "RSA-SHA3-384",
    "RSA-SHA3-512", "RSA-SHA384", "RSA-SHA512", "RSA-SHA512/224", "RSA-SHA512/256", "blake2b512", "blake2s256",
    "id-rsassa-pkcs1-v1_5-with-sha3-224", "id-rsassa-pkcs1-v1_5-with-sha3-256", "id-rsassa-pkcs1-v1_5-with-sha3-384",
    "id-rsassa-pkcs1-v1_5-with-sha3-512", "md4", "md4WithRSAEncryption", "md5", "md5-sha1", "md5WithRSAEncryption", "ripemd", "ripemd160",
    "ripemd160WithRSA", "rmd160", "sha1", "sha1WithRSAEncryption", "sha224", "sha224WithRSAEncryption", "sha256", "sha256WithRSAEncryption",
    "sha3-224", "sha3-256", "sha3-384", "sha3-512", "sha384", "sha384WithRSAEncryption", "sha512", "sha512-224", "sha512-224WithRSAEncryption",
    "sha512-256", "sha512-256WithRSAEncryption", "sha512WithRSAEncryption", "ssl3-md5", "ssl3-sha1", "whirlpool",
];

impl Md {
    pub fn by_name(name: &str) -> Option<Md> {
        let lower = name.to_ascii_lowercase();
        let lower = lower.strip_prefix("rsa-").unwrap_or(&lower);
        let lower = lower.strip_prefix("ssl3-").unwrap_or(lower);
        let lower = lower.strip_prefix("id-rsassa-pkcs1-v1_5-with-").unwrap_or(lower);
        let lower = lower.strip_prefix("ecdsa-with-").unwrap_or(lower);
        let lower = lower.strip_suffix("withrsaencryption").or_else(|| lower.strip_suffix("withrsa")).unwrap_or(lower);
        Some(match lower {
            "md4" => Md::Md4,
            "md5" => Md::Md5,
            "md5-sha1" => Md::Md5Sha1,
            "sha1" | "sha-1" | "sha1-2" => Md::Sha1,
            "sha224" | "sha2-224" | "sha-224" => Md::Sha224,
            "sha256" | "sha2-256" | "sha-256" => Md::Sha256,
            "sha384" | "sha2-384" | "sha-384" => Md::Sha384,
            "sha512" | "sha2-512" | "sha-512" => Md::Sha512,
            "sha512-224" | "sha512/224" | "sha2-512/224" | "sha-512/224" => Md::Sha512_224,
            "sha512-256" | "sha512/256" | "sha2-512/256" | "sha-512/256" => Md::Sha512_256,
            "sha3-224" => Md::Sha3_224,
            "sha3-256" => Md::Sha3_256,
            "sha3-384" => Md::Sha3_384,
            "sha3-512" => Md::Sha3_512,
            "ripemd160" | "ripemd" | "rmd160" | "ripemd-160" => Md::Ripemd160,
            "whirlpool" => Md::Whirlpool,
            "blake2b512" => Md::Blake2b512,
            "blake2s256" => Md::Blake2s256,
            _ => return None,
        })
    }

    pub fn by_algo(algo: i64) -> Option<Md> {
        Some(match algo {
            1 => Md::Sha1,
            2 => Md::Md5,
            3 => Md::Md4,
            6 => Md::Sha224,
            7 => Md::Sha256,
            8 => Md::Sha384,
            9 => Md::Sha512,
            10 => Md::Ripemd160,
            _ => return None,
        })
    }

    pub fn digest(self, data: &[u8]) -> Vec<u8> {
        let named = |name: &str| super::hashing::digest(name, data, None).unwrap_or_default();
        match self {
            Md::Md4 => named("md4"),
            Md::Md5 => named("md5"),
            Md::Md5Sha1 => [named("md5"), named("sha1")].concat(),
            Md::Sha1 => named("sha1"),
            Md::Sha224 => named("sha224"),
            Md::Sha256 => named("sha256"),
            Md::Sha384 => named("sha384"),
            Md::Sha512 => named("sha512"),
            Md::Sha512_224 => named("sha512/224"),
            Md::Sha512_256 => named("sha512/256"),
            Md::Sha3_224 => named("sha3-224"),
            Md::Sha3_256 => named("sha3-256"),
            Md::Sha3_384 => named("sha3-384"),
            Md::Sha3_512 => named("sha3-512"),
            Md::Ripemd160 => named("ripemd160"),
            Md::Whirlpool => named("whirlpool"),
            Md::Blake2b512 => super::sodium::blake2b(data, &[], 64),
            Md::Blake2s256 => {
                use blake2::Digest;
                blake2::Blake2s256::digest(data).to_vec()
            }
        }
    }

    fn digest_info(self) -> Option<&'static [u8]> {
        Some(match self {
            Md::Md4 => b"\x30\x20\x30\x0c\x06\x08\x2a\x86\x48\x86\xf7\x0d\x02\x04\x05\x00\x04\x10",
            Md::Md5 => b"\x30\x20\x30\x0c\x06\x08\x2a\x86\x48\x86\xf7\x0d\x02\x05\x05\x00\x04\x10",
            Md::Md5Sha1 => b"",
            Md::Sha1 => b"\x30\x21\x30\x09\x06\x05\x2b\x0e\x03\x02\x1a\x05\x00\x04\x14",
            Md::Ripemd160 => b"\x30\x21\x30\x09\x06\x05\x2b\x24\x03\x02\x01\x05\x00\x04\x14",
            Md::Sha224 => b"\x30\x2d\x30\x0d\x06\x09\x60\x86\x48\x01\x65\x03\x04\x02\x04\x05\x00\x04\x1c",
            Md::Sha256 => b"\x30\x31\x30\x0d\x06\x09\x60\x86\x48\x01\x65\x03\x04\x02\x01\x05\x00\x04\x20",
            Md::Sha384 => b"\x30\x41\x30\x0d\x06\x09\x60\x86\x48\x01\x65\x03\x04\x02\x02\x05\x00\x04\x30",
            Md::Sha512 => b"\x30\x51\x30\x0d\x06\x09\x60\x86\x48\x01\x65\x03\x04\x02\x03\x05\x00\x04\x40",
            Md::Sha512_224 => b"\x30\x2d\x30\x0d\x06\x09\x60\x86\x48\x01\x65\x03\x04\x02\x05\x05\x00\x04\x1c",
            Md::Sha512_256 => b"\x30\x31\x30\x0d\x06\x09\x60\x86\x48\x01\x65\x03\x04\x02\x06\x05\x00\x04\x20",
            Md::Sha3_224 => b"\x30\x2d\x30\x0d\x06\x09\x60\x86\x48\x01\x65\x03\x04\x02\x07\x05\x00\x04\x1c",
            Md::Sha3_256 => b"\x30\x31\x30\x0d\x06\x09\x60\x86\x48\x01\x65\x03\x04\x02\x08\x05\x00\x04\x20",
            Md::Sha3_384 => b"\x30\x41\x30\x0d\x06\x09\x60\x86\x48\x01\x65\x03\x04\x02\x09\x05\x00\x04\x30",
            Md::Sha3_512 => b"\x30\x51\x30\x0d\x06\x09\x60\x86\x48\x01\x65\x03\x04\x02\x0a\x05\x00\x04\x40",
            _ => return None,
        })
    }
}

fn md_arg(func: &str, value: Option<&Value>, default: Md) -> Result<Option<Md>> {
    let found = match value {
        None => return Ok(Some(default)),
        Some(Value::Str(name)) => Md::by_name(name),
        Some(Value::Int(0)) => return Ok(None),
        Some(other) => Md::by_algo(other.to_int()),
    };
    match found {
        Some(md) => Ok(Some(md)),
        None => Err(warning(format!("{func}(): Unknown digest algorithm"))),
    }
}

pub fn modpow(base: &[u8], exponent: &[u8], modulus: &[u8]) -> Option<Vec<u8>> {
    let modulus = der::strip_zeros(modulus);
    let bits = ((modulus.len() * 8).div_ceil(64) * 64).max(64) as u32;
    let n = Odd::new(BoxedUint::from_be_slice(modulus, bits).ok()?).into_option()?;
    let params = BoxedMontyParams::new_vartime(n);
    let value = BoxedUint::from_be_slice(der::strip_zeros(base), bits).ok()?;
    let exponent = der::strip_zeros(exponent);
    let exponent_bits = ((exponent.len() * 8).div_ceil(64) * 64).max(64) as u32;
    let exponent = BoxedUint::from_be_slice(exponent, exponent_bits).ok()?;
    let result = BoxedMontyForm::new(value, &params).pow(&exponent).retrieve();
    Some(der::left_pad(&result.to_be_bytes(), modulus.len()))
}

fn below_modulus(block: &[u8], rsa: &RsaKey) -> bool {
    let n = der::left_pad(&rsa.n, block.len());
    n.len() == block.len() && block < n.as_slice()
}

fn rsa_public_op(rsa: &RsaKey, block: &[u8]) -> std::result::Result<Vec<u8>, &'static str> {
    let k = rsa.size();
    if block.len() > k {
        return Err(GREATER_THAN_MOD_LEN);
    }
    let block = der::left_pad(block, k);
    if !below_modulus(&block, rsa) {
        return Err(TOO_LARGE_FOR_MODULUS);
    }
    let out = modpow(&block, &rsa.e, &rsa.n).ok_or(TOO_LARGE_FOR_MODULUS)?;
    Ok(der::left_pad(&out, k))
}

fn rsa_private_op(rsa: &RsaKey, block: &[u8]) -> std::result::Result<Vec<u8>, &'static str> {
    let k = rsa.size();
    if block.len() > k {
        return Err(GREATER_THAN_MOD_LEN);
    }
    let block = der::left_pad(block, k);
    if !below_modulus(&block, rsa) {
        return Err(TOO_LARGE_FOR_MODULUS);
    }
    let d = rsa.d.as_ref().ok_or(UNSUPPORTED_KEYTYPE)?;
    let out = modpow(&block, d, &rsa.n).ok_or(TOO_LARGE_FOR_MODULUS)?;
    Ok(der::left_pad(&out, k))
}

fn pad_type1(message: &[u8], k: usize) -> Option<Vec<u8>> {
    if message.len() + 11 > k {
        return None;
    }
    let mut out = vec![0u8, 1];
    out.extend(std::iter::repeat_n(0xffu8, k - message.len() - 3));
    out.push(0);
    out.extend_from_slice(message);
    Some(out)
}

fn unpad_type1(block: &[u8]) -> Option<Vec<u8>> {
    if block.len() < 11 || block[0] != 0 || block[1] != 1 {
        return None;
    }
    let mut i = 2;
    while i < block.len() && block[i] == 0xff {
        i += 1;
    }
    if i >= block.len() || block[i] != 0 || i < 10 {
        return None;
    }
    Some(block[i + 1..].to_vec())
}

fn pad_type2(message: &[u8], k: usize) -> Option<Vec<u8>> {
    if message.len() + 11 > k {
        return None;
    }
    let mut out = vec![0u8, 2];
    let needed = k - message.len() - 3;
    while out.len() < 2 + needed {
        out.extend(super::crypto::random_bytes_vec(needed).into_iter().filter(|b| *b != 0).take(2 + needed - out.len()));
    }
    out.push(0);
    out.extend_from_slice(message);
    Some(out)
}

fn hmac_sha256(key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    super::hashing::hmac("sha256", key, &parts.concat()).unwrap_or_default()
}

fn rsa_prf(kdk: &[u8], label: &[u8], length: usize) -> Vec<u8> {
    let bit_length = ((length * 8) as u16).to_be_bytes();
    let mut out = Vec::with_capacity(length + 32);
    let mut iteration = 0u16;
    while out.len() < length {
        out.extend(hmac_sha256(kdk, &[&iteration.to_be_bytes(), label, &bit_length]));
        iteration = iteration.wrapping_add(1);
    }
    out.truncate(length);
    out
}

fn unpad_type2_implicit(rsa: &RsaKey, ciphertext: &[u8], block: &[u8]) -> Vec<u8> {
    let k = block.len();
    let d_hash = Md::Sha256.digest(&der::left_pad(rsa.d.as_deref().unwrap_or_default(), k));
    let kdk = hmac_sha256(&d_hash, &[&der::left_pad(ciphertext, k)]);
    let synthetic = rsa_prf(&kdk, b"message", k);
    let candidates = rsa_prf(&kdk, b"length", 256);
    let max_sep_offset = (k - 10) as u16;
    let mut mask = max_sep_offset;
    mask |= mask >> 1;
    mask |= mask >> 2;
    mask |= mask >> 4;
    mask |= mask >> 8;
    let mut synthetic_length = 0usize;
    for pair in candidates.chunks(2) {
        let candidate = u16::from_be_bytes([pair[0], pair[1]]) & mask;
        if candidate < max_sep_offset {
            synthetic_length = usize::from(candidate);
        }
    }
    let mut good = block[0] == 0 && block[1] == 2;
    let zero_index = block.iter().enumerate().skip(2).find(|(_, b)| **b == 0).map_or(0, |(i, _)| i);
    good &= zero_index >= 10;
    if good { block[zero_index + 1..].to_vec() } else { synthetic[k - synthetic_length..].to_vec() }
}

fn mgf1_sha1(seed: &[u8], length: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(length + 20);
    let mut counter = 0u32;
    while out.len() < length {
        out.extend(Md::Sha1.digest(&[seed, &counter.to_be_bytes()].concat()));
        counter += 1;
    }
    out.truncate(length);
    out
}

fn oaep_encode(message: &[u8], k: usize) -> Option<Vec<u8>> {
    if message.len() + 42 > k {
        return None;
    }
    let label_hash = Md::Sha1.digest(b"");
    let mut db = label_hash;
    db.extend(std::iter::repeat_n(0u8, k - message.len() - 42));
    db.push(1);
    db.extend_from_slice(message);
    let seed = super::crypto::random_bytes_vec(20);
    let db_mask = mgf1_sha1(&seed, k - 21);
    db.iter_mut().zip(&db_mask).for_each(|(a, b)| *a ^= b);
    let seed_mask = mgf1_sha1(&db, 20);
    let masked_seed: Vec<u8> = seed.iter().zip(&seed_mask).map(|(a, b)| a ^ b).collect();
    Some([vec![0u8], masked_seed, db].concat())
}

fn oaep_decode(block: &[u8]) -> Option<Vec<u8>> {
    let k = block.len();
    if k < 42 || block[0] != 0 {
        return None;
    }
    let (masked_seed, masked_db) = block[1..].split_at(20);
    let seed_mask = mgf1_sha1(masked_db, 20);
    let seed: Vec<u8> = masked_seed.iter().zip(&seed_mask).map(|(a, b)| a ^ b).collect();
    let db_mask = mgf1_sha1(&seed, k - 21);
    let db: Vec<u8> = masked_db.iter().zip(&db_mask).map(|(a, b)| a ^ b).collect();
    if db[..20] != Md::Sha1.digest(b"")[..] {
        return None;
    }
    let rest = &db[20..];
    let one = rest.iter().position(|b| *b != 0)?;
    (rest[one] == 1).then(|| rest[one + 1..].to_vec())
}

fn file_bytes(text: &str) -> Option<std::result::Result<Vec<u8>, ()>> {
    let path = text.strip_prefix("file://").filter(|_| text.len() > 7)?;
    Some(std::fs::read(path).map_err(|_| {
        push_errors(&["error:FFFFFFFF80000002:system library::No such file or directory", "error:10000080:BIO routines::no such file"]);
    }))
}

fn key_text(value: &Value) -> Option<String> {
    match value {
        Value::Str(s) => Some(s.clone()),
        Value::Object(o) => o.to_string(),
        _ => None,
    }
}

pub fn resolve(func: &str, value: &Value, public: bool, passphrase: Option<Vec<u8>>) -> Result<Option<Key>> {
    let (value, passphrase) = match value {
        Value::Array(parts) => {
            let shape = || Error::of("ValueError", "Key array must be of the form array(0 => key, 1 => phrase)");
            let phrase = parts.get(&Value::Int(1)).ok_or_else(shape)?;
            let inner = parts.get(&Value::Int(0)).ok_or_else(shape)?.clone();
            (inner, Some(crate::bytes::into_bytes(phrase.to_php_string())))
        }
        other => (other.clone(), passphrase),
    };
    if let Some(key) = key_of(&value) {
        if !public && !key.is_private() {
            return Err(warning(format!("{func}(): Supplied key param is a public key")));
        }
        if public && key.is_private() {
            return Err(warning(format!("{func}(): Don't know how to get public key from this private key")));
        }
        return Ok(Some(key.clone()));
    }
    if let Some(der) = super::openssl_x509::cert_der_of(&value) {
        return Ok(if public { super::openssl_x509::public_key_of(&der) } else { None });
    }
    let Some(text) = key_text(&value) else { return Ok(None) };
    let input = match file_bytes(&text) {
        Some(Ok(bytes)) => bytes,
        Some(Err(())) => return Ok(None),
        None => crate::bytes::into_bytes(text),
    };
    if public {
        if let Some(cert) = super::openssl_x509::pem_certificate(&input) {
            return Ok(super::openssl_x509::public_key_of(&cert));
        }
        let key = keys::public_from_pem(&input);
        if key.is_none() {
            push_error(DECODER_UNSUPPORTED);
        }
        return Ok(key);
    }
    match keys::private_from_pem(&input, passphrase.as_deref()) {
        Ok(key) => Ok(Some(key)),
        Err(error) => {
            error.report();
            Ok(None)
        }
    }
}

fn set_out(outs: &mut [Value], value: Value) {
    if let Some(slot) = outs.first_mut() {
        *slot = value;
    }
}

pub fn openssl_pkey_get_private(args: &[Value]) -> Result<Value> {
    let a = Args::new("openssl_pkey_get_private", args);
    let passphrase = if a.present(1) { Some(a.bytes(1, "passphrase")?) } else { None };
    let key = resolve("openssl_pkey_get_private", &a.value(0), false, passphrase)?;
    Ok(key.map_or(Value::Bool(false), key_value))
}

pub fn openssl_pkey_get_public(args: &[Value]) -> Result<Value> {
    let key = resolve("openssl_pkey_get_public", &Args::new("openssl_pkey_get_public", args).value(0), true, None)?;
    Ok(key.map_or(Value::Bool(false), key_value))
}

pub fn openssl_get_privatekey(args: &[Value]) -> Result<Value> {
    let a = Args::new("openssl_get_privatekey", args);
    let passphrase = if a.present(1) { Some(a.bytes(1, "passphrase")?) } else { None };
    let key = resolve("openssl_get_privatekey", &a.value(0), false, passphrase)?;
    Ok(key.map_or(Value::Bool(false), key_value))
}

pub fn openssl_get_publickey(args: &[Value]) -> Result<Value> {
    let key = resolve("openssl_get_publickey", &Args::new("openssl_get_publickey", args).value(0), true, None)?;
    Ok(key.map_or(Value::Bool(false), key_value))
}

fn key_object_arg<'a>(func: &str, args: &'a [Value]) -> Result<&'a Key> {
    let value = args.first();
    value.and_then(key_of).ok_or_else(|| {
        Error::type_error(format!(
            "{func}(): Argument #1 ($key) must be of type OpenSSLAsymmetricKey, {} given",
            value.map(super::args::given_name).unwrap_or_else(|| "null".into())
        ))
    })
}

pub fn openssl_pkey_get_details(args: &[Value]) -> Result<Value> {
    Ok(key_object_arg("openssl_pkey_get_details", args)?.details())
}

pub fn openssl_pkey_free(args: &[Value]) -> Result<Value> {
    key_object_arg("openssl_pkey_free", args)?;
    Ok(Value::Null)
}

pub fn openssl_free_key(args: &[Value]) -> Result<Value> {
    key_object_arg("openssl_free_key", args)?;
    Ok(Value::Null)
}

fn option<'a>(options: Option<&'a Array>, name: &str) -> Option<&'a Value> {
    options?.get(&Value::from(name))
}

fn export_cipher(options: Option<&Array>) -> ExportCipher {
    match option(options, "encrypt_key_cipher").map(Value::to_int) {
        Some(5) => ExportCipher::Aes128,
        Some(6) => ExportCipher::Aes192,
        Some(7) => ExportCipher::Aes256,
        _ => ExportCipher::Des3,
    }
}

fn export_pem(key: &Key, passphrase: Option<&[u8]>, options: Option<&Array>) -> Option<String> {
    let plain = key.pkcs8_der()?;
    let encrypt = option(options, "encrypt_key").is_none_or(Value::truthy);
    match passphrase {
        Some(passphrase) if encrypt => {
            let encrypted = keys::encrypt_pkcs8(&plain, passphrase, export_cipher(options))?;
            Some(der::pem_encode("ENCRYPTED PRIVATE KEY", &encrypted))
        }
        _ => Some(der::pem_encode("PRIVATE KEY", &plain)),
    }
}

fn options_arg(a: &Args<'_>, i: usize) -> Option<std::sync::Arc<Array>> {
    match a.get(i) {
        Some(Value::Array(options)) => Some(options.clone()),
        _ => None,
    }
}

pub fn openssl_pkey_export(args: &[Value], outs: &mut [Value]) -> Result<Value> {
    let a = Args::new("openssl_pkey_export", args);
    let passphrase = if a.present(2) { Some(a.bytes(2, "passphrase")?) } else { None };
    let Some(key) = resolve("openssl_pkey_export", &a.value(0), false, passphrase.clone())? else {
        return Err(warning("openssl_pkey_export(): Cannot get key from parameter 1"));
    };
    let options = options_arg(&a, 3);
    match export_pem(&key, passphrase.as_deref(), options.as_deref()) {
        Some(pem) => {
            set_out(outs, Value::Str(pem));
            Ok(Value::Bool(true))
        }
        None => Ok(Value::Bool(false)),
    }
}

pub fn openssl_pkey_export_to_file(args: &[Value]) -> Result<Value> {
    let a = Args::new("openssl_pkey_export_to_file", args);
    let path = a.string(1, "output_filename")?;
    let passphrase = if a.present(2) { Some(a.bytes(2, "passphrase")?) } else { None };
    let Some(key) = resolve("openssl_pkey_export_to_file", &a.value(0), false, passphrase.clone())? else {
        return Err(warning("openssl_pkey_export_to_file(): Cannot get key from parameter 1"));
    };
    let options = options_arg(&a, 3);
    let Some(pem) = export_pem(&key, passphrase.as_deref(), options.as_deref()) else { return Ok(Value::Bool(false)) };
    Ok(Value::Bool(std::fs::write(&path, pem).is_ok()))
}

fn component(parts: &Array, name: &str) -> Option<Vec<u8>> {
    match parts.get(&Value::from(name)) {
        Some(Value::Str(s)) => Some(der::strip_zeros(&crate::bytes::to_bytes(s)).to_vec()),
        _ => None,
    }
}

fn init_rsa(parts: &Array) -> Option<Key> {
    let n = component(parts, "n")?;
    let d = component(parts, "d")?;
    let e = component(parts, "e").unwrap_or_default();
    let p = component(parts, "p");
    let q = component(parts, "q");
    if p.is_some() != q.is_some() {
        return None;
    }
    let crt = [component(parts, "dmp1"), component(parts, "dmq1"), component(parts, "iqmp")];
    let count = crt.iter().filter(|c| c.is_some()).count();
    if count != 0 && count != 3 {
        return None;
    }
    let [dmp1, dmq1, iqmp] = crt;
    if n.is_empty() || n.last().is_some_and(|b| b & 1 == 0) {
        return None;
    }
    Some(Key::Rsa(RsaKey { n, e, d: Some(d), p, q, dmp1, dmq1, iqmp }))
}

fn init_ec(parts: &Array) -> Option<Key> {
    let curve = match parts.get(&Value::from("curve_name")) {
        Some(name) => Curve::from_name(&name.to_php_string())?,
        None => Curve::from_oid(&parts.get(&Value::from("curve_oid"))?.to_php_string())?,
    };
    let width = curve.width();
    if let Some(secret) = component(parts, "d") {
        let secret = der::left_pad(&secret, width);
        let point = keys::ec_public_from_secret(curve, &secret)?;
        return Some(Key::Ec { curve, point, secret: Some(secret), compressed: false });
    }
    let x = der::left_pad(&component(parts, "x")?, width);
    let y = der::left_pad(&component(parts, "y")?, width);
    let point = keys::uncompressed_point(curve, &[&[4u8][..], &x, &y].concat())?;
    push_error("error:080C0102:elliptic curve routines::passed a null parameter");
    Some(Key::Ec { curve, point, secret: None, compressed: false })
}

fn init_ecx(parts: &Array, edwards: bool) -> Option<Key> {
    let raw = |name: &str| match parts.get(&Value::from(name)) {
        Some(Value::Str(s)) => <[u8; 32]>::try_from(crate::bytes::to_bytes(s).as_ref()).ok(),
        _ => None,
    };
    if let Some(secret) = raw("priv_key") {
        return Some(if edwards {
            Key::Ed25519 { public: keys::ed25519_public(&secret), secret: Some(secret) }
        } else {
            Key::X25519 { public: keys::x25519_public(&secret), secret: Some(secret) }
        });
    }
    let public = raw("pub_key")?;
    Some(if edwards { Key::Ed25519 { public, secret: None } } else { Key::X25519 { public, secret: None } })
}

fn generate(kind: i64, bits: i64, curve: Option<Curve>) -> Result<Option<Key>> {
    let mut rng = keys::PhpRng;
    Ok(Some(match kind {
        keys::KEYTYPE_RSA => {
            use rsa::pkcs1::EncodeRsaPrivateKey;
            let bits = bits as usize;
            let generated = if bits >= 1024 {
                rsa::PrivateKey::new(&mut rng, bits)
            } else {
                rsa::PrivateKey::new_with_exp_unchecked(&mut rng, bits, rsa::BoxedUint::from(65537u64))
            };
            let Ok(private) = generated else { return Ok(None) };
            let Ok(document) = private.to_pkcs1_der() else { return Ok(None) };
            let Some(key) = keys::parse_pkcs1_private(document.as_bytes()) else { return Ok(None) };
            key
        }
        keys::KEYTYPE_EC => {
            let Some(curve) = curve else {
                return Err(warning("openssl_pkey_new(): Missing configuration value: \"curve_name\" not set"));
            };
            let secret = with_curve!(curve, c => {
                use c::elliptic_curve::Generate;
                c::SecretKey::generate_from_rng(&mut rng).to_bytes().to_vec()
            });
            let Some(point) = keys::ec_public_from_secret(curve, &secret) else { return Ok(None) };
            Key::Ec { curve, point, secret: Some(secret), compressed: false }
        }
        keys::KEYTYPE_X25519 | keys::KEYTYPE_ED25519 => {
            let mut secret = [0u8; 32];
            secret.copy_from_slice(&super::crypto::random_bytes_vec(32));
            if kind == keys::KEYTYPE_ED25519 {
                Key::Ed25519 { public: keys::ed25519_public(&secret), secret: Some(secret) }
            } else {
                Key::X25519 { public: keys::x25519_public(&secret), secret: Some(secret) }
            }
        }
        _ => return Err(warning("openssl_pkey_new(): Unsupported private key type")),
    }))
}

pub fn openssl_pkey_new(args: &[Value]) -> Result<Value> {
    let a = Args::new("openssl_pkey_new", args);
    let options = options_arg(&a, 0);
    if let Some(options) = options.as_deref() {
        let nested = |name: &str| match options.get(&Value::from(name)) {
            Some(Value::Array(parts)) => Some(parts.clone()),
            _ => None,
        };
        let built = if let Some(parts) = nested("rsa") {
            Some(init_rsa(&parts))
        } else if let Some(parts) = nested("ec") {
            Some(init_ec(&parts))
        } else if let Some(parts) = nested("x25519") {
            Some(init_ecx(&parts, false))
        } else if let Some(parts) = nested("ed25519") {
            Some(init_ecx(&parts, true))
        } else {
            None
        };
        if let Some(built) = built {
            return Ok(built.map_or(Value::Bool(false), key_value));
        }
    }
    let options = options.as_deref();
    let curve = match option(options, "curve_name") {
        Some(name) => {
            let name = name.to_php_string();
            match Curve::from_name(&name).filter(|_| matches!(name.as_str(), "prime256v1" | "secp384r1" | "secp521r1")) {
                Some(curve) => Some(curve),
                None => return Err(warning(format!("openssl_pkey_new(): Unknown elliptic curve (short) name {name}"))),
            }
        }
        None => None,
    };
    let bits = option(options, "private_key_bits").map_or(2048, Value::to_int);
    let kind = option(options, "private_key_type").map_or(keys::KEYTYPE_RSA, Value::to_int);
    if bits < 384 {
        return Err(warning(format!("openssl_pkey_new(): Private key length must be at least 384 bits, configured to {bits}")));
    }
    if !(0..=7).contains(&kind) {
        return Err(warning("openssl_pkey_new(): Unsupported private key type"));
    }
    keys::note_rand_file();
    Ok(generate(kind, bits, curve)?.map_or(Value::Bool(false), key_value))
}

fn ec_prehash(curve: Curve, hash: &[u8]) -> Vec<u8> {
    let width = curve.width();
    if hash.len() >= width {
        return hash.to_vec();
    }
    let shift = (width * 8) as i64 - curve.bits();
    let mut out = der::left_pad(hash, width);
    for _ in 0..shift {
        let mut carry = 0u8;
        for byte in out.iter_mut().rev() {
            let next = *byte >> 7;
            *byte = (*byte << 1) | carry;
            carry = next;
        }
    }
    out
}


pub fn sign_with(key: &Key, md: Option<Md>, data: &[u8]) -> std::result::Result<Vec<u8>, &'static [&'static str]> {
    match key {
        Key::Rsa(rsa) => {
            let md = md.unwrap_or(Md::Sha256);
            let prefix = md.digest_info().ok_or(&[INVALID_DIGEST][..])?;
            let message = [prefix, &md.digest(data)].concat();
            let block = pad_type1(&message, rsa.size()).ok_or(&["error:02000070:rsa routines::digest too big for rsa key"][..])?;
            rsa_private_op(rsa, &block).map_err(|_| &[RSA_LIB][..])
        }
        Key::Ec { curve, secret: Some(secret), .. } => {
            let hash = md.unwrap_or(Md::Sha256).digest(data);
            let prehash = ec_prehash(*curve, &hash);
            with_curve!(*curve, c => {
                use c::ecdsa::signature::hazmat::PrehashSigner;
                let signer = c::ecdsa::SigningKey::from_slice(secret).map_err(|_| &[SIGNATURE_FAILURE][..])?;
                let signature: c::ecdsa::DerSignature = signer.sign_prehash(&prehash).map_err(|_| &[SIGNATURE_FAILURE][..])?;
                Ok(signature.as_bytes().to_vec())
            })
        }
        Key::Ed25519 { secret: Some(secret), .. } => {
            if md.is_some() {
                return Err(&[INVALID_DIGEST]);
            }
            use ed25519_dalek::Signer;
            Ok(ed25519_dalek::SigningKey::from_bytes(secret).sign(data).to_bytes().to_vec())
        }
        _ => Err(&[UNSUPPORTED_KEYTYPE]),
    }
}

pub fn verify_with(key: &Key, md: Option<Md>, data: &[u8], signature: &[u8]) -> (i64, &'static [&'static str]) {
    match key {
        Key::Rsa(rsa) => {
            let md = md.unwrap_or(Md::Sha256);
            if signature.len() != rsa.size() {
                return (0, &["error:02000077:rsa routines::wrong signature length", RSA_LIB]);
            }
            let Some(prefix) = md.digest_info() else { return (0, &[INVALID_DIGEST]) };
            let Ok(block) = rsa_public_op(rsa, signature) else { return (0, &["error:02000068:rsa routines::bad signature", RSA_LIB]) };
            let Some(message) = unpad_type1(&block) else {
                return (0, &["error:0200008A:rsa routines::invalid padding", "error:02000072:rsa routines::padding check failed", RSA_LIB]);
            };
            let expected = [prefix, &md.digest(data)].concat();
            if message == expected { (1, &[]) } else { (0, &["error:02000068:rsa routines::bad signature", RSA_LIB]) }
        }
        Key::Ec { curve, point, .. } => {
            if signature.is_empty() {
                return (0, &[SIGNATURE_FAILURE]);
            }
            let hash = md.unwrap_or(Md::Sha256).digest(data);
            let prehash = ec_prehash(*curve, &hash);
            with_curve!(*curve, c => {
                use c::ecdsa::signature::hazmat::PrehashVerifier;
                let Ok(parsed) = c::ecdsa::DerSignature::from_bytes(signature) else { return (-1, &[]) };
                let Ok(verifier) = c::ecdsa::VerifyingKey::from_sec1_bytes(point) else { return (-1, &[]) };
                match verifier.verify_prehash(&prehash, &parsed) {
                    Ok(()) => (1, &[]),
                    Err(_) => (0, &[SIGNATURE_FAILURE]),
                }
            })
        }
        Key::Ed25519 { public, .. } => {
            if md.is_some() {
                return (0, &[INVALID_DIGEST]);
            }
            let Ok(signature) = <[u8; 64]>::try_from(signature) else { return (0, &[SIGNATURE_FAILURE]) };
            let Ok(verifier) = ed25519_dalek::VerifyingKey::from_bytes(public) else { return (0, &[SIGNATURE_FAILURE]) };
            match verifier.verify_strict(data, &ed25519_dalek::Signature::from_bytes(&signature)) {
                Ok(()) => (1, &[]),
                Err(_) => (0, &[SIGNATURE_FAILURE]),
            }
        }
        Key::X25519 { .. } => (-1, &[UNSUPPORTED_KEYTYPE]),
    }
}

pub fn openssl_sign(args: &[Value], outs: &mut [Value]) -> Result<Value> {
    let a = Args::new("openssl_sign", args);
    let data = a.bytes(0, "data")?;
    let Some(key) = resolve("openssl_sign", &a.value(2), false, None)? else {
        return Err(warning("openssl_sign(): Supplied key param cannot be coerced into a private key"));
    };
    let md = md_arg("openssl_sign", a.get(3), Md::Sha1)?;
    match sign_with(&key, md, &data) {
        Ok(signature) => {
            set_out(outs, str_value(signature));
            Ok(Value::Bool(true))
        }
        Err(errors) => {
            push_errors(errors);
            Ok(Value::Bool(false))
        }
    }
}

pub fn openssl_verify(args: &[Value]) -> Result<Value> {
    let a = Args::new("openssl_verify", args);
    let data = a.bytes(0, "data")?;
    let signature = a.bytes(1, "signature")?;
    let Some(key) = resolve("openssl_verify", &a.value(2), true, None)? else {
        return Err(warning("openssl_verify(): Supplied key param cannot be coerced into a public key"));
    };
    let md = md_arg("openssl_verify", a.get(3), Md::Sha1)?;
    let (result, errors) = verify_with(&key, md, &data, &signature);
    push_errors(errors);
    Ok(Value::Int(result))
}

fn padding_arg(a: &Args<'_>) -> Result<i64> {
    a.int_or(3, "padding", PKCS1_PADDING)
}

fn finish_crypt(outs: &mut [Value], result: std::result::Result<Vec<u8>, &'static [&'static str]>) -> Value {
    match result {
        Ok(bytes) => {
            set_out(outs, str_value(bytes));
            Value::Bool(true)
        }
        Err(errors) => {
            push_errors(errors);
            Value::Bool(false)
        }
    }
}

fn rsa_of(key: &Key) -> std::result::Result<&RsaKey, &'static [&'static str]> {
    match key {
        Key::Rsa(rsa) => Ok(rsa),
        _ => Err(&[UNSUPPORTED_KEYTYPE]),
    }
}

fn single(error: &'static str) -> &'static [&'static str] {
    match error {
        GREATER_THAN_MOD_LEN => &[GREATER_THAN_MOD_LEN],
        TOO_LARGE_FOR_MODULUS => &[TOO_LARGE_FOR_MODULUS],
        UNSUPPORTED_KEYTYPE => &[UNSUPPORTED_KEYTYPE],
        _ => &[RSA_LIB],
    }
}

fn exact_block(data: &[u8], k: usize) -> std::result::Result<(), &'static [&'static str]> {
    if data.len() > k {
        return Err(&[TOO_LARGE_FOR_KEY]);
    }
    if data.len() < k {
        return Err(&[TOO_SMALL_FOR_KEY]);
    }
    Ok(())
}

fn public_encrypt(key: &Key, data: &[u8], padding: i64) -> std::result::Result<Vec<u8>, &'static [&'static str]> {
    let rsa = rsa_of(key)?;
    let k = rsa.size();
    let block = match padding {
        PKCS1_PADDING => pad_type2(data, k).ok_or(&[TOO_LARGE_FOR_KEY][..])?,
        PKCS1_OAEP_PADDING => oaep_encode(data, k).ok_or(&[TOO_LARGE_FOR_KEY][..])?,
        NO_PADDING => {
            exact_block(data, k)?;
            data.to_vec()
        }
        _ => return Err(&[UNKNOWN_PADDING]),
    };
    rsa_public_op(rsa, &block).map_err(single)
}

fn private_decrypt(key: &Key, data: &[u8], padding: i64) -> std::result::Result<Vec<u8>, &'static [&'static str]> {
    let rsa = rsa_of(key)?;
    if !matches!(padding, PKCS1_PADDING | PKCS1_OAEP_PADDING | NO_PADDING) {
        return Err(&[UNKNOWN_PADDING]);
    }
    let block = rsa_private_op(rsa, data).map_err(single)?;
    match padding {
        PKCS1_PADDING => Ok(unpad_type2_implicit(rsa, data, &block)),
        PKCS1_OAEP_PADDING => oaep_decode(&block).ok_or(&["error:02000079:rsa routines::oaep decoding error"][..]),
        _ => Ok(block),
    }
}

fn private_encrypt(key: &Key, data: &[u8], padding: i64) -> std::result::Result<Vec<u8>, &'static [&'static str]> {
    let rsa = rsa_of(key)?;
    let k = rsa.size();
    let block = match padding {
        PKCS1_PADDING => pad_type1(data, k).ok_or(&[TOO_LARGE_FOR_KEY][..])?,
        NO_PADDING => {
            exact_block(data, k)?;
            data.to_vec()
        }
        _ => return Err(&[ILLEGAL_PADDING]),
    };
    rsa_private_op(rsa, &block).map_err(single)
}

fn public_decrypt(key: &Key, data: &[u8], padding: i64) -> std::result::Result<Vec<u8>, &'static [&'static str]> {
    let rsa = rsa_of(key)?;
    if !matches!(padding, PKCS1_PADDING | NO_PADDING) {
        return Err(&[ILLEGAL_PADDING]);
    }
    let block = rsa_public_op(rsa, data).map_err(single)?;
    if padding == NO_PADDING {
        return Ok(block);
    }
    unpad_type1(&block).ok_or(
        &[
            "error:0200008A:rsa routines::invalid padding",
            "error:02000072:rsa routines::padding check failed",
            RSA_LIB,
            SIGNATURE_FAILURE,
        ][..],
    )
}

pub fn openssl_public_encrypt(args: &[Value], outs: &mut [Value]) -> Result<Value> {
    let a = Args::new("openssl_public_encrypt", args);
    let data = a.bytes(0, "data")?;
    let Some(key) = resolve("openssl_public_encrypt", &a.value(2), true, None)? else {
        return Err(warning("openssl_public_encrypt(): key parameter is not a valid public key"));
    };
    let padding = padding_arg(&a)?;
    Ok(finish_crypt(outs, public_encrypt(&key, &data, padding)))
}

pub fn openssl_private_decrypt(args: &[Value], outs: &mut [Value]) -> Result<Value> {
    let a = Args::new("openssl_private_decrypt", args);
    let data = a.bytes(0, "data")?;
    let Some(key) = resolve("openssl_private_decrypt", &a.value(2), false, None)? else {
        return Err(warning("openssl_private_decrypt(): key parameter is not a valid private key"));
    };
    let padding = padding_arg(&a)?;
    Ok(finish_crypt(outs, private_decrypt(&key, &data, padding)))
}

pub fn openssl_private_encrypt(args: &[Value], outs: &mut [Value]) -> Result<Value> {
    let a = Args::new("openssl_private_encrypt", args);
    let data = a.bytes(0, "data")?;
    let Some(key) = resolve("openssl_private_encrypt", &a.value(2), false, None)? else {
        return Err(warning("openssl_private_encrypt(): key param is not a valid private key"));
    };
    let padding = padding_arg(&a)?;
    Ok(finish_crypt(outs, private_encrypt(&key, &data, padding)))
}

pub fn openssl_public_decrypt(args: &[Value], outs: &mut [Value]) -> Result<Value> {
    let a = Args::new("openssl_public_decrypt", args);
    let data = a.bytes(0, "data")?;
    let Some(key) = resolve("openssl_public_decrypt", &a.value(2), true, None)? else {
        return Err(warning("openssl_public_decrypt(): key parameter is not a valid public key"));
    };
    let padding = padding_arg(&a)?;
    Ok(finish_crypt(outs, public_decrypt(&key, &data, padding)))
}

fn derive(private: &Key, public: &Key) -> std::result::Result<Vec<u8>, &'static str> {
    match (private, public) {
        (Key::Ec { curve, secret: Some(secret), .. }, Key::Ec { curve: peer, point, .. }) => {
            if curve != peer {
                return Err("error:1C8000CB:Provider routines::mismatching domain parameters");
            }
            with_curve!(*curve, c => {
                let secret = c::SecretKey::from_slice(secret).map_err(|_| UNSUPPORTED_KEYTYPE)?;
                let peer = c::PublicKey::from_sec1_bytes(point).map_err(|_| UNSUPPORTED_KEYTYPE)?;
                Ok(secret.diffie_hellman(&peer).raw_secret_bytes().to_vec())
            })
        }
        (Key::X25519 { secret: Some(secret), .. }, Key::X25519 { public, .. }) => {
            let shared = curve25519_dalek::MontgomeryPoint(*public).mul_clamped(*secret).to_bytes();
            if shared.iter().all(|b| *b == 0) {
                return Err("error:1C80009C:Provider routines::failed during derivation");
            }
            Ok(shared.to_vec())
        }
        (Key::Ec { .. } | Key::X25519 { .. }, Key::Ec { .. } | Key::X25519 { .. }) => {
            Err("error:03000065:digital envelope routines::different key types")
        }
        _ => Err(UNSUPPORTED_KEYTYPE),
    }
}

pub fn openssl_pkey_derive(args: &[Value]) -> Result<Value> {
    let a = Args::new("openssl_pkey_derive", args);
    let length = a.int_or(2, "key_length", 0)?;
    if length < 0 {
        return Err(Error::of("ValueError", "openssl_pkey_derive(): Argument #3 ($key_length) must be greater than or equal to 0"));
    }
    let Some(private) = resolve("openssl_pkey_derive", &a.value(1), false, Some(Vec::new()))? else { return Ok(Value::Bool(false)) };
    let Some(public) = resolve("openssl_pkey_derive", &a.value(0), true, None)? else { return Ok(Value::Bool(false)) };
    match derive(&private, &public) {
        Ok(mut secret) => {
            if length > 0 && (length as usize) < secret.len() {
                secret.truncate(length as usize);
            }
            Ok(str_value(secret))
        }
        Err(error) => {
            push_error(error);
            Ok(Value::Bool(false))
        }
    }
}

pub fn openssl_error_string(_args: &[Value]) -> Result<Value> {
    Ok(keys::pop_error().map_or(Value::Bool(false), Value::Str))
}

pub fn openssl_random_pseudo_bytes(args: &[Value], outs: &mut [Value]) -> Result<Value> {
    let length = Args::new("openssl_random_pseudo_bytes", args).int(0, "length")?;
    if length < 1 {
        return Err(Error::of("ValueError", "openssl_random_pseudo_bytes(): Argument #1 ($length) must be greater than 0"));
    }
    set_out(outs, Value::Bool(true));
    Ok(str_value(super::crypto::random_bytes_vec(length as usize)))
}

pub fn openssl_digest(args: &[Value]) -> Result<Value> {
    let a = Args::new("openssl_digest", args);
    let data = a.bytes(0, "data")?;
    let name = a.string(1, "digest_algo")?;
    let binary = a.bool_or(2, "binary", false)?;
    let Some(md) = Md::by_name(&name) else { return Err(warning("openssl_digest(): Unknown digest algorithm")) };
    if md == Md::Whirlpool {
        push_error("error:0308010C:digital envelope routines::unsupported");
        return Ok(Value::Bool(false));
    }
    Ok(super::encoding::digest_output(md.digest(&data), binary))
}

fn listing(names: &[&str]) -> Value {
    Value::from(names.iter().map(|n| Value::from(*n)).collect::<Vec<_>>())
}

pub fn openssl_get_md_methods(args: &[Value]) -> Result<Value> {
    let aliases = Args::new("openssl_get_md_methods", args).bool_or(0, "aliases", false)?;
    Ok(listing(if aliases { MD_ALIASES } else { MD_METHODS }))
}

pub fn openssl_get_cipher_methods(args: &[Value]) -> Result<Value> {
    let aliases = Args::new("openssl_get_cipher_methods", args).bool_or(0, "aliases", false)?;
    let base: &[&str] = &["aes-128-cbc", "aes-128-gcm", "aes-192-cbc", "aes-192-gcm", "aes-256-cbc", "aes-256-gcm"];
    let with_aliases: &[&str] = &["aes-128-cbc", "aes-128-gcm", "aes-192-cbc", "aes-192-gcm", "aes-256-cbc", "aes-256-gcm", "aes128", "aes256"];
    Ok(listing(if aliases { with_aliases } else { base }))
}

pub fn openssl_get_curve_names(_args: &[Value]) -> Result<Value> {
    Ok(listing(&["secp384r1", "secp521r1", "prime256v1"]))
}

pub fn constant(name: &str) -> Option<i64> {
    Some(match name {
        "OPENSSL_VERSION_NUMBER" => 810_549_392,
        "X509_PURPOSE_SSL_CLIENT" => 1,
        "X509_PURPOSE_SSL_SERVER" => 2,
        "X509_PURPOSE_NS_SSL_SERVER" => 3,
        "X509_PURPOSE_SMIME_SIGN" => 4,
        "X509_PURPOSE_SMIME_ENCRYPT" => 5,
        "X509_PURPOSE_CRL_SIGN" => 6,
        "X509_PURPOSE_ANY" => 7,
        "X509_PURPOSE_OCSP_HELPER" => 8,
        "X509_PURPOSE_TIMESTAMP_SIGN" => 9,
        "OPENSSL_ALGO_SHA1" => 1,
        "OPENSSL_ALGO_MD5" => 2,
        "OPENSSL_ALGO_MD4" => 3,
        "OPENSSL_ALGO_SHA224" => 6,
        "OPENSSL_ALGO_SHA256" => 7,
        "OPENSSL_ALGO_SHA384" => 8,
        "OPENSSL_ALGO_SHA512" => 9,
        "OPENSSL_ALGO_RMD160" => 10,
        "PKCS7_DETACHED" | "OPENSSL_CMS_DETACHED" => 64,
        "PKCS7_TEXT" | "OPENSSL_CMS_TEXT" => 1,
        "PKCS7_NOINTERN" | "OPENSSL_CMS_NOINTERN" => 16,
        "PKCS7_NOVERIFY" | "OPENSSL_CMS_NOVERIFY" => 32,
        "PKCS7_NOCHAIN" => 8,
        "PKCS7_NOCERTS" | "OPENSSL_CMS_NOCERTS" => 2,
        "PKCS7_NOATTR" | "OPENSSL_CMS_NOATTR" => 256,
        "PKCS7_BINARY" | "OPENSSL_CMS_BINARY" => 128,
        "PKCS7_NOSIGS" => 4,
        "OPENSSL_CMS_NOSIGS" => 12,
        "PKCS7_NOOLDMIMETYPE" | "OPENSSL_CMS_OLDMIMETYPE" => 1024,
        "OPENSSL_PKCS1_PADDING" => PKCS1_PADDING,
        "OPENSSL_NO_PADDING" => NO_PADDING,
        "OPENSSL_PKCS1_OAEP_PADDING" => PKCS1_OAEP_PADDING,
        "OPENSSL_CIPHER_RC2_40" => 0,
        "OPENSSL_CIPHER_RC2_128" => 1,
        "OPENSSL_CIPHER_RC2_64" => 2,
        "OPENSSL_CIPHER_DES" => 3,
        "OPENSSL_CIPHER_3DES" => 4,
        "OPENSSL_CIPHER_AES_128_CBC" => 5,
        "OPENSSL_CIPHER_AES_192_CBC" => 6,
        "OPENSSL_CIPHER_AES_256_CBC" => 7,
        "OPENSSL_KEYTYPE_RSA" => 0,
        "OPENSSL_KEYTYPE_DSA" => 1,
        "OPENSSL_KEYTYPE_DH" => 2,
        "OPENSSL_KEYTYPE_EC" => 3,
        "OPENSSL_KEYTYPE_X25519" => 4,
        "OPENSSL_KEYTYPE_ED25519" => 5,
        "OPENSSL_KEYTYPE_X448" => 6,
        "OPENSSL_KEYTYPE_ED448" => 7,
        "OPENSSL_TLSEXT_SERVER_NAME" => 1,
        "OPENSSL_ENCODING_DER" => 0,
        "OPENSSL_ENCODING_SMIME" => 1,
        "OPENSSL_ENCODING_PEM" => 2,
        _ => return super::sodium::sodium_constant(name),
    })
}

pub fn string_constant(name: &str) -> Option<&'static str> {
    Some(match name {
        "OPENSSL_VERSION_TEXT" => "OpenSSL 3.5.9 29 Sep 2026",
        "OPENSSL_DEFAULT_STREAM_CIPHERS" => {
            "ECDHE-RSA-AES128-GCM-SHA256:ECDHE-ECDSA-AES128-GCM-SHA256:ECDHE-RSA-AES256-GCM-SHA384:ECDHE-ECDSA-AES256-GCM-SHA384:DHE-RSA-AES128-GCM-SHA256:DHE-DSS-AES128-GCM-SHA256:kEDH+AESGCM:ECDHE-RSA-AES128-SHA256:ECDHE-ECDSA-AES128-SHA256:ECDHE-RSA-AES128-SHA:ECDHE-ECDSA-AES128-SHA:ECDHE-RSA-AES256-SHA384:ECDHE-ECDSA-AES256-SHA384:ECDHE-RSA-AES256-SHA:ECDHE-ECDSA-AES256-SHA:DHE-RSA-AES128-SHA256:DHE-RSA-AES128-SHA:DHE-DSS-AES128-SHA256:DHE-RSA-AES256-SHA256:DHE-DSS-AES256-SHA:DHE-RSA-AES256-SHA:AES128-GCM-SHA256:AES256-GCM-SHA384:AES128:AES256:HIGH:!SSLv2:!aNULL:!eNULL:!EXPORT:!DES:!MD5:!RC4:!ADH"
        }
        "SODIUM_LIBRARY_VERSION" => "1.0.18",
        "SODIUM_CRYPTO_PWHASH_STRPREFIX" => "$argon2id$",
        "SODIUM_CRYPTO_PWHASH_SCRYPTSALSA208SHA256_STRPREFIX" => "$7$",
        _ => return None,
    })
}
