use aes::cipher::block_padding::Pkcs7;
use aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt, BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use aes::{Aes128, Aes256};
use aes_gcm::aead::{AeadInOut, KeyInit, Nonce, Tag};
use aes_gcm::{Aes128Gcm, Aes256Gcm};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, Mac};
use serde_json::{Map, Value as Json};
use sha2::Sha256;

const IV_CBC: usize = 16;
const IV_GCM: usize = 12;
const TAG: usize = 16;

pub fn decrypt_bytes<'a>(keys: impl IntoIterator<Item = &'a [u8]>, payload: &str) -> Option<Vec<u8>> {
    let json: Map<String, Json> = serde_json::from_slice(&STANDARD.decode(payload).ok()?).ok()?;
    let field = |name: &str| json.get(name).and_then(Json::as_str).unwrap_or_default();
    let (iv_text, value_text, mac) = (field("iv"), field("value"), field("mac"));
    let iv = STANDARD.decode(iv_text).ok()?;
    let ciphertext = STANDARD.decode(value_text).ok()?;
    let tag = STANDARD.decode(field("tag")).ok()?;
    keys.into_iter().find_map(|key| {
        if tag.is_empty() {
            if iv.len() != IV_CBC || !verify_mac(key, iv_text, value_text, mac) {
                return None;
            }
            match key.len() {
                16 => cbc_decrypt::<Aes128>(key, &iv, &ciphertext),
                32 => cbc_decrypt::<Aes256>(key, &iv, &ciphertext),
                _ => None,
            }
        } else {
            if iv.len() != IV_GCM || tag.len() != TAG {
                return None;
            }
            match key.len() {
                16 => gcm_decrypt::<Aes128Gcm>(key, &iv, &ciphertext, &tag),
                32 => gcm_decrypt::<Aes256Gcm>(key, &iv, &ciphertext, &tag),
                _ => None,
            }
        }
    })
}

pub fn encrypt_bytes(key: &[u8], gcm: bool, plaintext: &[u8]) -> Option<String> {
    let mut iv = vec![0; if gcm { IV_GCM } else { IV_CBC }];
    getrandom::fill(&mut iv).ok()?;
    let (ciphertext, tag) = match (gcm, key.len()) {
        (false, 16) => (cbc_encrypt::<Aes128>(key, &iv, plaintext)?, Vec::new()),
        (false, 32) => (cbc_encrypt::<Aes256>(key, &iv, plaintext)?, Vec::new()),
        (true, 16) => gcm_encrypt::<Aes128Gcm>(key, &iv, plaintext)?,
        (true, 32) => gcm_encrypt::<Aes256Gcm>(key, &iv, plaintext)?,
        _ => return None,
    };
    let iv = STANDARD.encode(iv);
    let value = STANDARD.encode(ciphertext);
    let mac = if gcm { String::new() } else { mac(key, &iv, &value) };
    let mut json = Map::new();
    json.insert("iv".into(), Json::String(iv));
    json.insert("value".into(), Json::String(value));
    json.insert("mac".into(), Json::String(mac));
    json.insert("tag".into(), Json::String(STANDARD.encode(tag)));
    Some(STANDARD.encode(serde_json::to_vec(&json).ok()?))
}

fn mac(key: &[u8], iv: &str, value: &str) -> String {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("HMAC accepts keys of any size");
    mac.update(iv.as_bytes());
    mac.update(value.as_bytes());
    mac.finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

fn verify_mac(key: &[u8], iv: &str, value: &str, given: &str) -> bool {
    let expected = mac(key, iv, value);
    expected.len() == given.len() && expected.bytes().zip(given.bytes()).fold(0, |acc, (a, b)| acc | (a ^ b)) == 0
}

fn cbc_encrypt<C>(key: &[u8], iv: &[u8], plaintext: &[u8]) -> Option<Vec<u8>>
where
    C: BlockCipherEncrypt,
    cbc::Encryptor<C>: KeyIvInit + BlockModeEncrypt,
{
    Some(cbc::Encryptor::<C>::new_from_slices(key, iv).ok()?.encrypt_padded_vec::<Pkcs7>(plaintext))
}

fn cbc_decrypt<C>(key: &[u8], iv: &[u8], ciphertext: &[u8]) -> Option<Vec<u8>>
where
    C: BlockCipherDecrypt,
    cbc::Decryptor<C>: KeyIvInit + BlockModeDecrypt,
{
    cbc::Decryptor::<C>::new_from_slices(key, iv).ok()?.decrypt_padded_vec::<Pkcs7>(ciphertext).ok()
}

fn gcm_encrypt<C: KeyInit + AeadInOut>(key: &[u8], iv: &[u8], plaintext: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let cipher = C::new_from_slice(key).ok()?;
    let nonce = Nonce::<C>::try_from(iv).ok()?;
    let mut buffer = plaintext.to_vec();
    let tag = cipher.encrypt_inout_detached(&nonce, b"", buffer.as_mut_slice().into()).ok()?;
    Some((buffer, tag.to_vec()))
}

fn gcm_decrypt<C: KeyInit + AeadInOut>(key: &[u8], iv: &[u8], ciphertext: &[u8], tag: &[u8]) -> Option<Vec<u8>> {
    let cipher = C::new_from_slice(key).ok()?;
    let nonce = Nonce::<C>::try_from(iv).ok()?;
    let tag = Tag::<C>::try_from(tag).ok()?;
    let mut buffer = ciphertext.to_vec();
    cipher.decrypt_inout_detached(&nonce, b"", buffer.as_mut_slice().into(), &tag).ok()?;
    Some(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &[u8; 32] = b"0123456789abcdef0123456789abcdef";

    #[test]
    fn round_trips_bytes_that_are_not_utf8() {
        let plaintext = b"s:9:\"a\xff\xfe\x00bcdef\";";
        for gcm in [false, true] {
            let payload = encrypt_bytes(KEY, gcm, plaintext).expect("encrypts");
            assert_eq!(decrypt_bytes([KEY.as_slice()], &payload).as_deref(), Some(plaintext.as_slice()));
        }
    }

    #[test]
    fn tries_previous_keys_and_rejects_a_forged_mac() {
        let old = b"fedcba9876543210fedcba9876543210";
        let payload = encrypt_bytes(old, false, b"\xff").expect("encrypts");
        assert_eq!(decrypt_bytes([KEY.as_slice(), old.as_slice()], &payload), Some(vec![0xff]));
        assert_eq!(decrypt_bytes([KEY.as_slice()], &payload), None);
    }

    #[test]
    fn decrypts_a_payload_php_encrypted() {
        let key = STANDARD.decode("Bnv7QYCLQnFxyVXh7GHbo29iPUhp6CKe/0iHtZdfyJA=").expect("key");
        let payload = include_str!("../tests/fixtures/encrypted-binary.txt").trim();
        assert_eq!(decrypt_bytes([key.as_slice()], payload), Some(b"s:4:\"\xff\x00\xfeA\";".to_vec()));
    }
}
