use std::cell::RefCell;
use std::collections::VecDeque;
use std::convert::Infallible;

use super::openssl_der::{self as der, PemBlock, Tlv};
use crate::{Array, Object, Value};

thread_local! {
    static ERRORS: RefCell<VecDeque<String>> = const { RefCell::new(VecDeque::new()) };
}

pub const DECODER_UNSUPPORTED: &str = "error:1E08010C:DECODER routines::unsupported";
pub const UNSUPPORTED_KEYTYPE: &str = "error:03000096:digital envelope routines::operation not supported for this keytype";

pub fn push_error(message: &str) {
    ERRORS.with(|queue| {
        let mut queue = queue.borrow_mut();
        if queue.len() >= 16 {
            queue.pop_front();
        }
        queue.push_back(message.to_owned());
    });
}

pub fn push_errors(messages: &[&str]) {
    messages.iter().for_each(|m| push_error(m));
}

pub fn pop_error() -> Option<String> {
    ERRORS.with(|queue| queue.borrow_mut().pop_front())
}

pub fn note_rand_file() {
    let path = std::env::var_os("RANDFILE")
        .or_else(|| std::env::var_os("HOME").map(|home| std::path::Path::new(&home).join(".rnd").into_os_string()));
    if let Some(path) = path
        && std::fs::File::open(&path).is_err()
    {
        push_error("error:12000079:random number generator::Cannot open file");
    }
}

pub struct PhpRng;

impl rand_core::TryRng for PhpRng {
    type Error = Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Infallible> {
        let bytes = super::crypto::random_bytes_vec(4);
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn try_next_u64(&mut self) -> Result<u64, Infallible> {
        let bytes = super::crypto::random_bytes_vec(8);
        let mut array = [0u8; 8];
        array.copy_from_slice(&bytes);
        Ok(u64::from_le_bytes(array))
    }

    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Infallible> {
        dst.copy_from_slice(&super::crypto::random_bytes_vec(dst.len()));
        Ok(())
    }
}

impl rand_core::TryCryptoRng for PhpRng {}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Curve {
    P256,
    P384,
    P521,
}

impl Curve {
    pub fn from_name(name: &str) -> Option<Curve> {
        match name {
            "prime256v1" | "P-256" | "secp256r1" => Some(Curve::P256),
            "secp384r1" | "P-384" => Some(Curve::P384),
            "secp521r1" | "P-521" => Some(Curve::P521),
            _ => None,
        }
    }

    pub fn from_oid(oid: &str) -> Option<Curve> {
        match oid {
            der::PRIME256V1 => Some(Curve::P256),
            der::SECP384R1 => Some(Curve::P384),
            der::SECP521R1 => Some(Curve::P521),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Curve::P256 => "prime256v1",
            Curve::P384 => "secp384r1",
            Curve::P521 => "secp521r1",
        }
    }

    pub fn oid(self) -> &'static str {
        match self {
            Curve::P256 => der::PRIME256V1,
            Curve::P384 => der::SECP384R1,
            Curve::P521 => der::SECP521R1,
        }
    }

    pub fn bits(self) -> i64 {
        match self {
            Curve::P256 => 256,
            Curve::P384 => 384,
            Curve::P521 => 521,
        }
    }

    pub fn width(self) -> usize {
        match self {
            Curve::P256 => 32,
            Curve::P384 => 48,
            Curve::P521 => 66,
        }
    }
}

macro_rules! with_curve {
    ($curve:expr, $c:ident => $body:expr) => {
        match $curve {
            Curve::P256 => {
                use p256 as $c;
                $body
            }
            Curve::P384 => {
                use p384 as $c;
                $body
            }
            Curve::P521 => {
                use p521 as $c;
                $body
            }
        }
    };
}

pub(crate) use with_curve;

#[derive(Clone, Debug, Default)]
pub struct RsaKey {
    pub n: Vec<u8>,
    pub e: Vec<u8>,
    pub d: Option<Vec<u8>>,
    pub p: Option<Vec<u8>>,
    pub q: Option<Vec<u8>>,
    pub dmp1: Option<Vec<u8>>,
    pub dmq1: Option<Vec<u8>>,
    pub iqmp: Option<Vec<u8>>,
}

impl RsaKey {
    pub fn size(&self) -> usize {
        bit_length(&self.n).div_ceil(8)
    }
}

#[derive(Clone, Debug)]
pub enum Key {
    Rsa(RsaKey),
    Ec { curve: Curve, point: Vec<u8>, secret: Option<Vec<u8>>, compressed: bool },
    Ed25519 { public: [u8; 32], secret: Option<[u8; 32]> },
    X25519 { public: [u8; 32], secret: Option<[u8; 32]> },
}

pub const KEYTYPE_RSA: i64 = 0;
pub const KEYTYPE_EC: i64 = 3;
pub const KEYTYPE_X25519: i64 = 4;
pub const KEYTYPE_ED25519: i64 = 5;

pub fn bit_length(bytes: &[u8]) -> usize {
    let bytes = der::strip_zeros(bytes);
    match bytes.first() {
        None => 0,
        Some(first) => bytes.len() * 8 - first.leading_zeros() as usize,
    }
}

fn arr32(bytes: &[u8]) -> Option<[u8; 32]> {
    bytes.try_into().ok()
}

pub fn ec_public_from_secret(curve: Curve, secret: &[u8]) -> Option<Vec<u8>> {
    with_curve!(curve, c => {
        let key = c::SecretKey::from_slice(secret).ok()?;
        Some(uncompressed_point(curve, &key.public_key().to_sec1_bytes())?)
    })
}

pub fn uncompressed_point(curve: Curve, sec1: &[u8]) -> Option<Vec<u8>> {
    with_curve!(curve, c => {
        use c::elliptic_curve::sec1::ToSec1Point;
        let key = c::PublicKey::from_sec1_bytes(sec1).ok()?;
        let point = key.to_sec1_point(false);
        Some(point.as_bytes().to_vec())
    })
}

pub fn x25519_public(secret: &[u8; 32]) -> [u8; 32] {
    curve25519_dalek::MontgomeryPoint::mul_base_clamped(*secret).to_bytes()
}

pub fn ed25519_public(secret: &[u8; 32]) -> [u8; 32] {
    ed25519_dalek::SigningKey::from_bytes(secret).verifying_key().to_bytes()
}

impl Key {
    pub fn is_private(&self) -> bool {
        match self {
            Key::Rsa(rsa) => rsa.d.is_some(),
            Key::Ec { secret, .. } => secret.is_some(),
            Key::Ed25519 { secret, .. } | Key::X25519 { secret, .. } => secret.is_some(),
        }
    }

    pub fn bits(&self) -> i64 {
        match self {
            Key::Rsa(rsa) => bit_length(&rsa.n) as i64,
            Key::Ec { curve, .. } => curve.bits(),
            Key::Ed25519 { .. } => 256,
            Key::X25519 { .. } => 253,
        }
    }

    pub fn type_id(&self) -> i64 {
        match self {
            Key::Rsa(_) => KEYTYPE_RSA,
            Key::Ec { .. } => KEYTYPE_EC,
            Key::X25519 { .. } => KEYTYPE_X25519,
            Key::Ed25519 { .. } => KEYTYPE_ED25519,
        }
    }

    fn encoded_point(&self) -> Vec<u8> {
        match self {
            Key::Ec { curve, point, compressed: true, .. } => {
                let width = curve.width();
                let mut out = vec![0x02 | (point[point.len() - 1] & 1)];
                out.extend_from_slice(&point[1..1 + width]);
                out
            }
            Key::Ec { point, .. } => point.clone(),
            _ => Vec::new(),
        }
    }

    pub fn spki_der(&self) -> Vec<u8> {
        match self {
            Key::Rsa(rsa) => {
                let inner = der::seq(&[&der::uint(&rsa.n), &der::uint(&rsa.e)]);
                der::seq(&[&der::seq(&[&der::oid(der::RSA_ENCRYPTION), &der::null()]), &der::bits(&inner)])
            }
            Key::Ec { curve, .. } => der::seq(&[
                &der::seq(&[&der::oid(der::EC_PUBLIC_KEY), &der::oid(curve.oid())]),
                &der::bits(&self.encoded_point()),
            ]),
            Key::Ed25519 { public, .. } => der::seq(&[&der::seq(&[&der::oid(der::ED25519)]), &der::bits(public)]),
            Key::X25519 { public, .. } => der::seq(&[&der::seq(&[&der::oid(der::X25519)]), &der::bits(public)]),
        }
    }

    pub fn public_pem(&self) -> String {
        der::pem_encode("PUBLIC KEY", &self.spki_der())
    }

    pub fn pkcs1_private_der(rsa: &RsaKey) -> Vec<u8> {
        let empty = Vec::new();
        let parts = [
            der::small_uint(0),
            der::uint(&rsa.n),
            der::uint(&rsa.e),
            der::uint(rsa.d.as_ref().unwrap_or(&empty)),
            der::uint(rsa.p.as_ref().unwrap_or(&empty)),
            der::uint(rsa.q.as_ref().unwrap_or(&empty)),
            der::uint(rsa.dmp1.as_ref().unwrap_or(&empty)),
            der::uint(rsa.dmq1.as_ref().unwrap_or(&empty)),
            der::uint(rsa.iqmp.as_ref().unwrap_or(&empty)),
        ];
        let refs: Vec<&[u8]> = parts.iter().map(Vec::as_slice).collect();
        der::seq(&refs)
    }

    pub fn pkcs8_der(&self) -> Option<Vec<u8>> {
        let version = der::small_uint(0);
        Some(match self {
            Key::Rsa(rsa) => {
                rsa.d.as_ref()?;
                let algorithm = der::seq(&[&der::oid(der::RSA_ENCRYPTION), &der::null()]);
                der::seq(&[&version, &algorithm, &der::octets(&Self::pkcs1_private_der(rsa))])
            }
            Key::Ec { curve, secret, .. } => {
                let secret = secret.as_ref()?;
                let algorithm = der::seq(&[&der::oid(der::EC_PUBLIC_KEY), &der::oid(curve.oid())]);
                let public = der::tlv(0xa1, &der::bits(&self.encoded_point()));
                let inner = der::seq(&[&der::small_uint(1), &der::octets(&der::left_pad(secret, curve.width())), &public]);
                der::seq(&[&version, &algorithm, &der::octets(&inner)])
            }
            Key::Ed25519 { secret, .. } => {
                let secret = secret.as_ref()?;
                der::seq(&[&version, &der::seq(&[&der::oid(der::ED25519)]), &der::octets(&der::octets(secret))])
            }
            Key::X25519 { secret, .. } => {
                let secret = secret.as_ref()?;
                der::seq(&[&version, &der::seq(&[&der::oid(der::X25519)]), &der::octets(&der::octets(secret))])
            }
        })
    }

    pub fn details(&self) -> Value {
        let mut out = Array::new();
        out.insert(Value::from("bits"), Value::Int(self.bits()));
        out.insert(Value::from("key"), Value::Str(self.public_pem()));
        let bin = |bytes: &[u8]| super::util::str_value(der::strip_zeros(bytes).to_vec());
        match self {
            Key::Rsa(rsa) => {
                let mut parts = Array::new();
                parts.insert(Value::from("n"), bin(&rsa.n));
                parts.insert(Value::from("e"), bin(&rsa.e));
                let optional = [("d", &rsa.d), ("p", &rsa.p), ("q", &rsa.q), ("dmp1", &rsa.dmp1), ("dmq1", &rsa.dmq1), ("iqmp", &rsa.iqmp)];
                for (name, value) in optional {
                    if let Some(value) = value {
                        parts.insert(Value::from(name), bin(value));
                    }
                }
                out.insert(Value::from("rsa"), Value::from(parts));
            }
            Key::Ec { curve, point, secret, .. } => {
                let width = curve.width();
                let mut parts = Array::new();
                parts.insert(Value::from("curve_name"), Value::from(curve.name()));
                parts.insert(Value::from("curve_oid"), Value::from(curve.oid()));
                parts.insert(Value::from("x"), bin(&point[1..1 + width]));
                parts.insert(Value::from("y"), bin(&point[1 + width..]));
                if let Some(secret) = secret {
                    parts.insert(Value::from("d"), bin(secret));
                }
                out.insert(Value::from("ec"), Value::from(parts));
            }
            Key::Ed25519 { public, secret } | Key::X25519 { public, secret } => {
                let mut parts = Array::new();
                if let Some(secret) = secret {
                    parts.insert(Value::from("priv_key"), super::util::str_value(secret.to_vec()));
                }
                parts.insert(Value::from("pub_key"), super::util::str_value(public.to_vec()));
                let name = if matches!(self, Key::Ed25519 { .. }) { "ed25519" } else { "x25519" };
                out.insert(Value::from(name), Value::from(parts));
            }
        }
        out.insert(Value::from("type"), Value::Int(self.type_id()));
        Value::from(out)
    }
}

fn opt_uint(tlv: Option<&Tlv<'_>>) -> Option<Vec<u8>> {
    der::uint_bytes(tlv?)
}

pub fn parse_pkcs1_private(input: &[u8]) -> Option<Key> {
    let items = der::sequence(input)?;
    if items.len() < 9 || der::small_int(&items[0])? != 0 {
        return None;
    }
    let rsa = RsaKey {
        n: der::uint_bytes(&items[1])?,
        e: der::uint_bytes(&items[2])?,
        d: Some(der::uint_bytes(&items[3])?),
        p: opt_uint(items.get(4)),
        q: opt_uint(items.get(5)),
        dmp1: opt_uint(items.get(6)),
        dmq1: opt_uint(items.get(7)),
        iqmp: opt_uint(items.get(8)),
    };
    valid_rsa(rsa)
}

fn valid_rsa(rsa: RsaKey) -> Option<Key> {
    (bit_length(&rsa.n) >= 2 && rsa.n.last().is_some_and(|b| b & 1 == 1) && !rsa.e.is_empty()).then_some(Key::Rsa(rsa))
}

pub fn parse_pkcs1_public(input: &[u8]) -> Option<Key> {
    let items = der::sequence(input)?;
    if items.len() != 2 {
        return None;
    }
    valid_rsa(RsaKey { n: der::uint_bytes(&items[0])?, e: der::uint_bytes(&items[1])?, ..RsaKey::default() })
}

pub fn parse_sec1(input: &[u8], curve: Option<Curve>) -> Option<Key> {
    let items = der::sequence(input)?;
    if items.len() < 2 || der::small_int(&items[0])? != 1 || items[1].tag != der::OCTET_STRING {
        return None;
    }
    let mut curve = curve;
    let mut public = None;
    for item in &items[2..] {
        match item.tag {
            0xa0 => {
                let oid = der::read_exact(item.body).and_then(|t| der::oid_text(&t))?;
                curve = Some(Curve::from_oid(&oid)?);
            }
            0xa1 => public = der::read_exact(item.body).and_then(|t| der::bit_string_bytes(&t)),
            _ => return None,
        }
    }
    let curve = curve?;
    let secret = der::left_pad(items[1].body, curve.width());
    if secret.len() != curve.width() {
        return None;
    }
    let derived = ec_public_from_secret(curve, &secret)?;
    let compressed = public.as_ref().is_some_and(|p| matches!(p.first(), Some(2 | 3)));
    Some(Key::Ec { curve, point: derived, secret: Some(secret), compressed })
}

fn algorithm(tlv: &Tlv<'_>) -> Option<(String, Option<String>)> {
    (tlv.tag == der::SEQUENCE).then_some(())?;
    let parts = der::children(tlv.body)?;
    let oid = der::oid_text(parts.first()?)?;
    let parameter = parts.get(1).and_then(der::oid_text);
    Some((oid, parameter))
}

pub fn parse_pkcs8(input: &[u8]) -> Option<Key> {
    let items = der::sequence(input)?;
    if items.len() < 3 || !matches!(der::small_int(&items[0])?, 0 | 1) || items[2].tag != der::OCTET_STRING {
        return None;
    }
    let (oid, parameter) = algorithm(&items[1])?;
    let body = items[2].body;
    match oid.as_str() {
        der::RSA_ENCRYPTION => parse_pkcs1_private(body),
        der::EC_PUBLIC_KEY => parse_sec1(body, Curve::from_oid(parameter.as_deref()?)),
        der::ED25519 | der::X25519 => {
            let inner = der::read_exact(body)?;
            (inner.tag == der::OCTET_STRING).then_some(())?;
            let secret = arr32(inner.body)?;
            Some(if oid == der::ED25519 {
                Key::Ed25519 { public: ed25519_public(&secret), secret: Some(secret) }
            } else {
                Key::X25519 { public: x25519_public(&secret), secret: Some(secret) }
            })
        }
        _ => None,
    }
}

pub fn parse_spki(input: &[u8]) -> Option<Key> {
    let items = der::sequence(input)?;
    if items.len() != 2 {
        return None;
    }
    let (oid, parameter) = algorithm(&items[0])?;
    let bits = der::bit_string_bytes(&items[1])?;
    match oid.as_str() {
        der::RSA_ENCRYPTION => parse_pkcs1_public(&bits),
        der::EC_PUBLIC_KEY => {
            let curve = Curve::from_oid(parameter.as_deref()?)?;
            let point = uncompressed_point(curve, &bits)?;
            Some(Key::Ec { curve, point, secret: None, compressed: matches!(bits.first(), Some(2 | 3)) })
        }
        der::ED25519 => {
            let public = arr32(&bits)?;
            ed25519_dalek::VerifyingKey::from_bytes(&public).ok()?;
            Some(Key::Ed25519 { public, secret: None })
        }
        der::X25519 => Some(Key::X25519 { public: arr32(&bits)?, secret: None }),
        _ => None,
    }
}

pub enum LoadError {
    Unsupported,
    BadDecrypt,
}

impl LoadError {
    pub fn report(&self) {
        match self {
            LoadError::Unsupported => push_error(DECODER_UNSUPPORTED),
            LoadError::BadDecrypt => push_errors(&[
                "error:1C800064:Provider routines::bad decrypt",
                "error:11800074:PKCS12 routines::pkcs12 cipherfinal error",
                "error:1C800064:Provider routines::bad decrypt",
                "error:11800074:PKCS12 routines::pkcs12 cipherfinal error",
            ]),
        }
    }
}

pub fn private_from_pem(input: &[u8], passphrase: Option<&[u8]>) -> Result<Key, LoadError> {
    for block in der::pem_blocks(input) {
        let parsed = match block.label.as_str() {
            "PRIVATE KEY" => parse_pkcs8(&block.der),
            "RSA PRIVATE KEY" | "EC PRIVATE KEY" => {
                let plain = match legacy_decrypt(&block, passphrase) {
                    Some(Ok(plain)) => plain,
                    Some(Err(e)) => return Err(e),
                    None => block.der.clone(),
                };
                if block.label == "RSA PRIVATE KEY" { parse_pkcs1_private(&plain) } else { parse_sec1(&plain, None) }
            }
            "ENCRYPTED PRIVATE KEY" => {
                let plain = decrypt_pkcs8(&block.der, passphrase.unwrap_or_default()).ok_or(LoadError::BadDecrypt)?;
                parse_pkcs8(&plain)
            }
            _ => continue,
        };
        if let Some(key) = parsed {
            return Ok(key);
        }
    }
    Err(LoadError::Unsupported)
}

pub fn public_from_pem(input: &[u8]) -> Option<Key> {
    der::pem_blocks(input).into_iter().find_map(|block| match block.label.as_str() {
        "PUBLIC KEY" => parse_spki(&block.der),
        "RSA PUBLIC KEY" => parse_pkcs1_public(&block.der),
        _ => None,
    })
}

fn decrypt_pkcs8(input: &[u8], passphrase: &[u8]) -> Option<Vec<u8>> {
    use pkcs8::der::Decode;
    let info = pkcs8::EncryptedPrivateKeyInfoRef::from_der(input).ok()?;
    info.decrypt(passphrase).ok().map(|doc| doc.as_bytes().to_vec())
}

fn evp_bytes_to_key(passphrase: &[u8], salt: &[u8], length: usize) -> Vec<u8> {
    use md5::{Digest, Md5};
    let mut out = Vec::new();
    let mut previous: Vec<u8> = Vec::new();
    while out.len() < length {
        let mut hasher = Md5::new();
        hasher.update(&previous);
        hasher.update(passphrase);
        hasher.update(salt);
        previous = hasher.finalize().to_vec();
        out.extend_from_slice(&previous);
    }
    out.truncate(length);
    out
}

fn legacy_decrypt(block: &PemBlock, passphrase: Option<&[u8]>) -> Option<Result<Vec<u8>, LoadError>> {
    let encrypted = block.headers.iter().any(|(k, v)| k == "Proc-Type" && v.contains("ENCRYPTED"));
    if !encrypted {
        return None;
    }
    let info = block.headers.iter().find(|(k, _)| k == "DEK-Info").map(|(_, v)| v.clone()).unwrap_or_default();
    let (cipher, iv_hex) = info.split_once(',').unwrap_or((&info, ""));
    let iv: Vec<u8> = (0..iv_hex.len() / 2).filter_map(|i| u8::from_str_radix(iv_hex.get(i * 2..i * 2 + 2)?, 16).ok()).collect();
    if iv.len() < 8 {
        return Some(Err(LoadError::Unsupported));
    }
    let passphrase = passphrase.unwrap_or_default();
    let result = match cipher.to_ascii_uppercase().as_str() {
        "AES-128-CBC" => cbc_decrypt::<aes::Aes128>(&evp_bytes_to_key(passphrase, &iv[..8], 16), &iv, &block.der),
        "AES-192-CBC" => cbc_decrypt::<aes::Aes192>(&evp_bytes_to_key(passphrase, &iv[..8], 24), &iv, &block.der),
        "AES-256-CBC" => cbc_decrypt::<aes::Aes256>(&evp_bytes_to_key(passphrase, &iv[..8], 32), &iv, &block.der),
        "DES-EDE3-CBC" => cbc_decrypt::<des::TdesEde3>(&evp_bytes_to_key(passphrase, &iv[..8], 24), &iv, &block.der),
        "DES-CBC" => cbc_decrypt::<des::Des>(&evp_bytes_to_key(passphrase, &iv[..8], 8), &iv, &block.der),
        _ => return Some(Err(LoadError::Unsupported)),
    };
    Some(result.ok_or(LoadError::BadDecrypt))
}

pub fn cbc_decrypt<C>(key: &[u8], iv: &[u8], data: &[u8]) -> Option<Vec<u8>>
where
    C: cbc::cipher::BlockCipherDecrypt + cbc::cipher::KeyInit,
{
    use cbc::cipher::{BlockModeDecrypt, KeyIvInit};
    use cbc::cipher::block_padding::Pkcs7;
    cbc::Decryptor::<C>::new_from_slices(key, iv).ok()?.decrypt_padded_vec::<Pkcs7>(data).ok()
}

pub fn cbc_encrypt<C>(key: &[u8], iv: &[u8], data: &[u8]) -> Option<Vec<u8>>
where
    C: cbc::cipher::BlockCipherEncrypt + cbc::cipher::KeyInit,
{
    use cbc::cipher::{BlockModeEncrypt, KeyIvInit};
    use cbc::cipher::block_padding::Pkcs7;
    Some(cbc::Encryptor::<C>::new_from_slices(key, iv).ok()?.encrypt_padded_vec::<Pkcs7>(data))
}

pub fn pbkdf2_sha256(passphrase: &[u8], salt: &[u8], iterations: u32, length: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(length);
    let mut block = 1u32;
    while out.len() < length {
        let mut input = salt.to_vec();
        input.extend_from_slice(&block.to_be_bytes());
        let mut u = super::hashing::hmac("sha256", passphrase, &input).unwrap_or_default();
        let mut t = u.clone();
        for _ in 1..iterations {
            u = super::hashing::hmac("sha256", passphrase, &u).unwrap_or_default();
            t.iter_mut().zip(&u).for_each(|(a, b)| *a ^= b);
        }
        out.extend_from_slice(&t);
        block += 1;
    }
    out.truncate(length);
    out
}

#[derive(Clone, Copy)]
pub enum ExportCipher {
    Des3,
    Aes128,
    Aes192,
    Aes256,
}

pub fn encrypt_pkcs8(plain: &[u8], passphrase: &[u8], cipher: ExportCipher) -> Option<Vec<u8>> {
    let salt = super::crypto::random_bytes_vec(16);
    let (oid, key_len, iv_len) = match cipher {
        ExportCipher::Des3 => ("1.2.840.113549.3.7", 24, 8),
        ExportCipher::Aes128 => ("2.16.840.1.101.3.4.1.2", 16, 16),
        ExportCipher::Aes192 => ("2.16.840.1.101.3.4.1.22", 24, 16),
        ExportCipher::Aes256 => ("2.16.840.1.101.3.4.1.42", 32, 16),
    };
    let iv = super::crypto::random_bytes_vec(iv_len);
    let key = pbkdf2_sha256(passphrase, &salt, 2048, key_len);
    let encrypted = match cipher {
        ExportCipher::Des3 => cbc_encrypt::<des::TdesEde3>(&key, &iv, plain)?,
        ExportCipher::Aes128 => cbc_encrypt::<aes::Aes128>(&key, &iv, plain)?,
        ExportCipher::Aes192 => cbc_encrypt::<aes::Aes192>(&key, &iv, plain)?,
        ExportCipher::Aes256 => cbc_encrypt::<aes::Aes256>(&key, &iv, plain)?,
    };
    let prf = der::seq(&[&der::oid("1.2.840.113549.2.9"), &der::null()]);
    let kdf_params = der::seq(&[&der::octets(&salt), &der::small_uint(2048), &prf]);
    let kdf = der::seq(&[&der::oid("1.2.840.113549.1.5.12"), &kdf_params]);
    let scheme = der::seq(&[&der::oid(oid), &der::octets(&iv)]);
    let pbes2 = der::seq(&[&der::oid("1.2.840.113549.1.5.13"), &der::seq(&[&kdf, &scheme])]);
    Some(der::seq(&[&pbes2, &der::octets(&encrypted)]))
}

pub struct OpenSslKey {
    pub key: Key,
}

impl Object for OpenSslKey {
    fn class(&self) -> &str {
        "OpenSSLAsymmetricKey"
    }

    fn to_array(&self) -> Option<Value> {
        Some(Value::from(Array::new()))
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

pub fn key_value(key: Key) -> Value {
    Value::Object(crate::ObjectRef::new(OpenSslKey { key }))
}

pub fn key_of(value: &Value) -> Option<&Key> {
    match value {
        Value::Object(o) => o.0.as_any()?.downcast_ref::<OpenSslKey>().map(|k| &k.key),
        _ => None,
    }
}
