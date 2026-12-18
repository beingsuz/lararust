use aes::{Aes128, Aes192, Aes256};
use aes_gcm::AesGcm;
use aes_gcm::aead::AeadInOut;
use aes_gcm::aead::KeyInit;
use aes_gcm::aead::array::Array;
use aes_gcm::aead::consts::{U12, U16};
use base64::Engine;
use cbc::cipher::block_padding::{NoPadding, Pkcs7};
use cbc::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit, StreamCipher};
use md5::{Digest, Md5};

use super::args::Args;
use super::diag::warning;
use super::util::str_value;
use crate::{Error, Result, Value};

const RAW_DATA: i64 = 1;
const ZERO_PADDING: i64 = 2;
const DONT_ZERO_PAD_KEY: i64 = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Cbc,
    Gcm,
    Ecb,
}

#[derive(Clone, Copy)]
struct Cipher {
    bits: usize,
    mode: Mode,
}

impl Cipher {
    fn key_len(self) -> usize {
        self.bits / 8
    }

    fn iv_len(self) -> usize {
        match self.mode {
            Mode::Cbc => 16,
            Mode::Gcm => 12,
            Mode::Ecb => 0,
        }
    }
}

fn parse_cipher(name: &str) -> Option<Cipher> {
    let lower = name.to_ascii_lowercase();
    let (bits, mode) = match lower.as_str() {
        "aes-128-cbc" | "aes128" => (128, Mode::Cbc),
        "aes-192-cbc" => (192, Mode::Cbc),
        "aes-256-cbc" | "aes256" => (256, Mode::Cbc),
        "aes-128-gcm" => (128, Mode::Gcm),
        "aes-192-gcm" => (192, Mode::Gcm),
        "aes-256-gcm" => (256, Mode::Gcm),
        "aes-128-ecb" => (128, Mode::Ecb),
        "aes-192-ecb" => (192, Mode::Ecb),
        "aes-256-ecb" => (256, Mode::Ecb),
        _ => return None,
    };
    Some(Cipher { bits, mode })
}

pub fn random_bytes_vec(count: usize) -> Vec<u8> {
    if super::random::is_deterministic() {
        return (0..count).map(|_| ((super::random::deterministic_next().unwrap_or(0) >> 16) & 0xff) as u8).collect();
    }
    let mut buffer = vec![0u8; count];
    let mut filled = 0;
    while filled < count {
        // SAFETY: the pointer and length describe the unfilled tail of `buffer`.
        let n = unsafe { libc::getrandom(buffer[filled..].as_mut_ptr().cast(), count - filled, 0) };
        if n <= 0 {
            let fallback = std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut buffer[filled..]));
            if fallback.is_err() {
                buffer[filled..].fill(0);
            }
            break;
        }
        filled += n as usize;
    }
    buffer
}

pub fn random_bytes(args: &[Value]) -> Result<Value> {
    let length = Args::checked("random_bytes", args)?.int(0, "length")?;
    if length < 1 {
        return Err(Error::of("ValueError", "random_bytes(): Argument #1 ($length) must be greater than 0"));
    }
    Ok(str_value(random_bytes_vec(length as usize)))
}

fn finish(bytes: Vec<u8>, options: i64) -> Value {
    if options & RAW_DATA != 0 {
        str_value(bytes)
    } else {
        Value::Str(base64::engine::general_purpose::STANDARD.encode(bytes))
    }
}

fn fit_key(cipher: Cipher, key: &[u8], options: i64) -> Option<Vec<u8>> {
    let need = cipher.key_len();
    if key.len() < need && options & DONT_ZERO_PAD_KEY != 0 {
        return None;
    }
    let mut fitted = key.to_vec();
    fitted.resize(need, 0);
    Some(fitted)
}

fn fit_iv(func: &str, cipher: Cipher, iv: &[u8]) -> Result<Vec<u8>> {
    let need = cipher.iv_len();
    if need == 0 || cipher.mode == Mode::Gcm {
        return Ok(iv.to_vec());
    }
    if iv.is_empty() {
        return Err(warning(format!("{func}(): Using an empty Initialization Vector (iv) is potentially insecure and not recommended")));
    }
    if iv.len() < need {
        return Err(warning(format!(
            "{func}(): IV passed is only {} bytes long, cipher expects an IV of precisely {need} bytes, padding with \\0",
            iv.len()
        )));
    }
    if iv.len() > need {
        return Err(warning(format!(
            "{func}(): IV passed is {} bytes long which is longer than the {need} expected by selected cipher, truncating",
            iv.len()
        )));
    }
    Ok(iv.to_vec())
}

macro_rules! by_bits {
    ($bits:expr, $aes:ident => $body:expr) => {
        match $bits {
            128 => {
                type $aes = Aes128;
                $body
            }
            192 => {
                type $aes = Aes192;
                $body
            }
            _ => {
                type $aes = Aes256;
                $body
            }
        }
    };
}

fn cbc_encrypt(bits: usize, key: &[u8], iv: &[u8], data: &[u8], pad: bool) -> Option<Vec<u8>> {
    if !pad && data.len() % 16 != 0 {
        return None;
    }
    by_bits!(bits, A => {
        let encryptor = cbc::Encryptor::<A>::new_from_slices(key, iv).ok()?;
        Some(if pad { encryptor.encrypt_padded_vec::<Pkcs7>(data) } else { encryptor.encrypt_padded_vec::<NoPadding>(data) })
    })
}

fn cbc_decrypt(bits: usize, key: &[u8], iv: &[u8], data: &[u8], pad: bool) -> Option<Vec<u8>> {
    by_bits!(bits, A => {
        let decryptor = cbc::Decryptor::<A>::new_from_slices(key, iv).ok()?;
        if pad { decryptor.decrypt_padded_vec::<Pkcs7>(data).ok() } else { decryptor.decrypt_padded_vec::<NoPadding>(data).ok() }
    })
}

fn gcm_seal(bits: usize, key: &[u8], iv: &[u8], aad: &[u8], buffer: &mut [u8]) -> Option<Vec<u8>> {
    macro_rules! seal {
        ($aes:ty, $nonce:ty) => {{
            let cipher = AesGcm::<$aes, $nonce>::new_from_slice(key).ok()?;
            let nonce = Array::<u8, $nonce>::try_from(iv).ok()?;
            cipher.encrypt_inout_detached(&nonce, aad, (&mut *buffer).into()).ok().map(|tag| tag.to_vec())
        }};
    }
    match (bits, iv.len()) {
        (128, 12) => seal!(Aes128, U12),
        (192, 12) => seal!(Aes192, U12),
        (256, 12) => seal!(Aes256, U12),
        (128, 16) => seal!(Aes128, U16),
        (192, 16) => seal!(Aes192, U16),
        (256, 16) => seal!(Aes256, U16),
        _ => None,
    }
}

fn gcm_open_full(bits: usize, key: &[u8], iv: &[u8], aad: &[u8], buffer: &mut [u8], tag: &[u8]) -> bool {
    macro_rules! open {
        ($aes:ty, $nonce:ty) => {{
            let Ok(cipher) = AesGcm::<$aes, $nonce>::new_from_slice(key) else { return false };
            let Ok(nonce) = Array::<u8, $nonce>::try_from(iv) else { return false };
            let Ok(tag) = Array::<u8, U16>::try_from(tag) else { return false };
            cipher.decrypt_inout_detached(&nonce, aad, (&mut *buffer).into(), &tag).is_ok()
        }};
    }
    match (bits, iv.len()) {
        (128, 12) => open!(Aes128, U12),
        (192, 12) => open!(Aes192, U12),
        (256, 12) => open!(Aes256, U12),
        (128, 16) => open!(Aes128, U16),
        (192, 16) => open!(Aes192, U16),
        (256, 16) => open!(Aes256, U16),
        _ => false,
    }
}

fn ctr_apply(bits: usize, key: &[u8], iv: &[u8], buffer: &mut [u8]) -> Option<()> {
    let mut counter = [0u8; 16];
    counter[..12].copy_from_slice(iv);
    counter[15] = 2;
    by_bits!(bits, A => {
        let mut stream = ctr::Ctr32BE::<A>::new_from_slices(key, &counter).ok()?;
        stream.apply_keystream(buffer);
        Some(())
    })
}

fn gcm_open(bits: usize, key: &[u8], iv: &[u8], aad: &[u8], data: &[u8], tag: &[u8]) -> Option<Vec<u8>> {
    let mut buffer = data.to_vec();
    if tag.len() == 16 {
        return gcm_open_full(bits, key, iv, aad, &mut buffer, tag).then_some(buffer);
    }
    if iv.len() != 12 || tag.is_empty() || tag.len() > 16 {
        return None;
    }
    ctr_apply(bits, key, iv, &mut buffer)?;
    let mut again = buffer.clone();
    let full = gcm_seal(bits, key, iv, aad, &mut again)?;
    let difference = full.iter().zip(tag).fold(0u8, |acc, (a, b)| acc | (a ^ b));
    (difference == 0).then_some(buffer)
}

pub fn openssl_encrypt(args: &[Value], outs: &mut [Value]) -> Result<Value> {
    let a = Args::new("openssl_encrypt", args);
    let data = a.string(0, "data")?;
    let Some(cipher) = parse_cipher(&a.string(1, "cipher_algo")?) else {
        return Err(warning("openssl_encrypt(): Unknown cipher algorithm"));
    };
    let key = a.string(2, "passphrase")?;
    let options = a.int_or(3, "options", 0)?;
    let iv = a.string(4, "iv")?;
    let aad = a.string(6, "aad")?;
    let tag_length = a.int_or(7, "tag_length", 16)?;
    let Some(key) = fit_key(cipher, key.as_bytes(), options) else { return Ok(Value::Bool(false)) };
    let iv = fit_iv("openssl_encrypt", cipher, iv.as_bytes())?;
    match cipher.mode {
        Mode::Cbc => {
            let mut iv = iv;
            iv.resize(16, 0);
            Ok(cbc_encrypt(cipher.bits, &key, &iv, data.as_bytes(), options & ZERO_PADDING == 0)
                .map_or(Value::Bool(false), |bytes| finish(bytes, options)))
        }
        Mode::Gcm => {
            if args.len() < 6 {
                return Err(warning("openssl_encrypt(): A tag should be provided when using AEAD mode"));
            }
            if !(1..=16).contains(&tag_length) {
                return Err(Error::of("ValueError", "openssl_encrypt(): Argument #8 ($tag_length) must be between 1 and 16"));
            }
            let mut buffer = data.into_bytes();
            let Some(tag) = gcm_seal(cipher.bits, &key, &iv, aad.as_bytes(), &mut buffer) else { return Ok(Value::Bool(false)) };
            if let Some(slot) = outs.first_mut() {
                *slot = str_value(tag[..tag_length as usize].to_vec());
            }
            Ok(finish(buffer, options))
        }
        Mode::Ecb => Err(warning("openssl_encrypt(): Unknown cipher algorithm")),
    }
}

pub fn openssl_decrypt(args: &[Value]) -> Result<Value> {
    let a = Args::new("openssl_decrypt", args);
    let data = a.string(0, "data")?;
    let Some(cipher) = parse_cipher(&a.string(1, "cipher_algo")?) else {
        return Err(warning("openssl_decrypt(): Unknown cipher algorithm"));
    };
    let key = a.string(2, "passphrase")?;
    let options = a.int_or(3, "options", 0)?;
    let iv = a.string(4, "iv")?;
    let tag = a.string(5, "tag")?;
    let aad = a.string(6, "aad")?;
    let Some(key) = fit_key(cipher, key.as_bytes(), options) else { return Ok(Value::Bool(false)) };
    let raw = if options & RAW_DATA != 0 {
        data.into_bytes()
    } else {
        match decode_strict(&data) {
            Some(bytes) => bytes,
            None => return Ok(Value::Bool(false)),
        }
    };
    let iv = fit_iv("openssl_decrypt", cipher, iv.as_bytes())?;
    let plain = match cipher.mode {
        Mode::Cbc => {
            let mut iv = iv;
            iv.resize(16, 0);
            cbc_decrypt(cipher.bits, &key, &iv, &raw, options & ZERO_PADDING == 0)
        }
        Mode::Gcm => {
            if tag.is_empty() {
                return Err(warning("openssl_decrypt(): A tag should be provided when using AEAD mode"));
            }
            gcm_open(cipher.bits, &key, &iv, aad.as_bytes(), &raw, tag.as_bytes())
        }
        Mode::Ecb => return Err(warning("openssl_decrypt(): Unknown cipher algorithm")),
    };
    Ok(plain.map_or(Value::Bool(false), str_value))
}

fn decode_strict(text: &str) -> Option<Vec<u8>> {
    let squeezed: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let config = base64::engine::GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true);
    base64::engine::GeneralPurpose::new(&base64::alphabet::STANDARD, config).decode(squeezed).ok()
}

pub fn openssl_cipher_iv_length(args: &[Value]) -> Result<Value> {
    let name = Args::new("openssl_cipher_iv_length", args).string(0, "cipher_algo")?;
    match parse_cipher(&name) {
        Some(cipher) => Ok(Value::Int(cipher.iv_len() as i64)),
        None => Err(warning("openssl_cipher_iv_length(): Unknown cipher algorithm")),
    }
}

fn read_file(func: &str, path: &str) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|e| {
        crate::fs::warning(format!("{func}({path}): Failed to open stream: {}", crate::fs::sys::io_text(&e)))
    })
}

pub fn md5_file(args: &[Value]) -> Result<Value> {
    let a = Args::new("md5_file", args);
    let path = a.string(0, "filename")?;
    let bytes = read_file("md5_file", &path)?;
    Ok(super::encoding::digest_output(Md5::digest(&bytes).to_vec(), a.bool_or(1, "binary", false)?))
}

pub fn hash_file(args: &[Value]) -> Result<Value> {
    let a = Args::new("hash_file", args);
    let algorithm = a.string(0, "algo")?;
    super::encoding::hash_bytes("hash_file", &algorithm, &[])?;
    let path = a.string(1, "filename")?;
    let bytes = read_file("hash_file", &path)?;
    let digest = super::encoding::hash_bytes("hash_file", &algorithm, &bytes)?;
    Ok(super::encoding::digest_output(digest, a.bool_or(2, "binary", false)?))
}
