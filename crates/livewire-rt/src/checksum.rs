use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Map, Value};
use sha2::Sha256;

use crate::php_json;

pub fn generate(key: &[u8], snapshot: &Map<String, Value>) -> String {
    hex::encode(mac(key, snapshot).finalize().into_bytes())
}

pub fn verify(key: &[u8], snapshot: &Map<String, Value>, checksum: &str) -> bool {
    hex::decode(checksum).is_ok_and(|expected| mac(key, snapshot).verify_slice(&expected).is_ok())
}

fn mac(key: &[u8], snapshot: &Map<String, Value>) -> Hmac<Sha256> {
    let mut signed = snapshot.clone();
    signed.remove("checksum");
    if let Some(Value::Object(memo)) = signed.get_mut("memo") {
        memo.shift_remove("children");
    }
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts keys of any length");
    mac.update(php_json::encode(&Value::Object(signed)).as_bytes());
    mac
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_a_checksum_php_computed_over_the_snapshot_the_browser_sends_back() {
        let sent = r#"{"data":{"name":"Zoë/é 😀","n":1.5,"items":[["a","b"],{"s":"arr"}],"m":[[],{"s":"arr"}],"o":[{"k":"v"},{"s":"arr"}]},"memo":{"id":"abc","name":"x.y","path":"a/b","children":{"k":["div","zzz"]},"errors":[],"route":{"uri":"a\/b","domain":null}},"checksum":"?"}"#;
        let snapshot: Map<String, Value> = serde_json::from_str(sent).unwrap();
        let expected = "36ea148a2b99fafb41e55e6dffbe9ad603fd2f76dd0ac4963d7908eac8ec98e7";
        assert_eq!(generate(&[b'k'; 32], &snapshot), expected);
        assert!(verify(&[b'k'; 32], &snapshot, expected));
        assert!(!verify(&[b'j'; 32], &snapshot, expected));
    }
}
