use aes::Aes256;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use hmac::{Hmac, KeyInit, Mac};
use php_rt::{Error, Result, Value};
use sha2::Sha256;

use crate::runtime::runtime;

const DECRYPT: &str = "Illuminate\\Contracts\\Encryption\\DecryptException";
const ENCRYPT: &str = "Illuminate\\Contracts\\Encryption\\EncryptException";

async fn key() -> Result<Vec<u8>> {
    let raw = runtime()?
        .function("config", vec![Value::from("app.key")])
        .await
        .transpose()?
        .unwrap_or_default()
        .to_php_string();
    let encoded = raw.strip_prefix("base64:").unwrap_or(&raw);
    STANDARD
        .decode(encoded)
        .map_err(|_| Error::of("RuntimeException", "No application encryption key has been specified."))
}

fn mac(iv: &str, value: &str, key: &[u8]) -> Result<String> {
    let mut hmac = <Hmac<Sha256> as KeyInit>::new_from_slice(key)
        .map_err(|_| Error::of("RuntimeException", "Unsupported cipher or incorrect key length."))?;
    hmac.update(format!("{iv}{value}").as_bytes());
    Ok(hmac.finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect())
}

fn serialized(value: &Value) -> String {
    let text = value.to_php_string();
    format!("s:{}:\"{}\";", php_rt::bytes::byte_len(&text), text)
}

fn unserialized(text: &str) -> Value {
    if let Some(rest) = text.strip_prefix("s:")
        && let Some((_, body)) = rest.split_once(":\"")
    {
        return Value::Str(body.strip_suffix("\";").unwrap_or(body).to_owned());
    }
    Value::Null
}

pub async fn encrypt(value: &Value, serialize: bool) -> Result<Value> {
    let key = key().await?;
    let iv_bytes = laravel_rt::random_bytes(16);
    let plain = if serialize { serialized(value) } else { value.to_php_string() };
    let encryptor = cbc::Encryptor::<Aes256>::new_from_slices(&key, &iv_bytes)
        .map_err(|_| Error::of("RuntimeException", "Unsupported cipher or incorrect key length."))?;
    let cipher = encryptor.encrypt_padded_vec::<Pkcs7>(&php_rt::bytes::to_bytes(&plain));
    let value = STANDARD.encode(cipher);
    let iv = STANDARD.encode(&iv_bytes);
    let mac = mac(&iv, &value, &key)?;
    let json = serde_json::json!({"iv": iv, "value": value, "mac": mac, "tag": ""});
    let encoded = serde_json::to_string(&json).map_err(|_| Error::of(ENCRYPT, "Could not encrypt the data."))?;
    Ok(Value::Str(STANDARD.encode(encoded)))
}

pub async fn decrypt(payload: &Value, unserialize: bool) -> Result<Value> {
    let key = key().await?;
    let invalid = || Error::of(DECRYPT, "The payload is invalid.");
    let decoded = STANDARD.decode(payload.to_php_string()).map_err(|_| invalid())?;
    let json: serde_json::Value = serde_json::from_slice(&decoded).map_err(|_| invalid())?;
    let field = |name: &str| json.get(name).and_then(|v| v.as_str()).map(str::to_owned);
    let (Some(iv), Some(value), Some(given_mac)) = (field("iv"), field("value"), field("mac")) else {
        return Err(invalid());
    };
    let iv_bytes = STANDARD.decode(&iv).map_err(|_| invalid())?;
    if iv_bytes.len() != 16 {
        return Err(invalid());
    }
    if mac(&iv, &value, &key)? != given_mac {
        return Err(Error::of(DECRYPT, "The MAC is invalid."));
    }
    let cipher = STANDARD.decode(&value).map_err(|_| invalid())?;
    let decryptor = cbc::Decryptor::<Aes256>::new_from_slices(&key, &iv_bytes).map_err(|_| invalid())?;
    let plain = decryptor
        .decrypt_padded_vec::<Pkcs7>(&cipher)
        .map_err(|_| Error::of(DECRYPT, "Could not decrypt the data."))?;
    let text = php_rt::bytes::from_vec(plain);
    Ok(if unserialize { unserialized(&text) } else { Value::Str(text) })
}

pub async fn static_call(method: &str, args: &[Value]) -> Option<Result<Value>> {
    let first = args.first().cloned().unwrap_or_default();
    Some(match method.to_ascii_lowercase().as_str() {
        "encryptstring" => encrypt(&first, false).await,
        "encrypt" => encrypt(&first, true).await,
        "decryptstring" => decrypt(&first, false).await,
        "decrypt" => decrypt(&first, true).await,
        _ => return None,
    })
}
