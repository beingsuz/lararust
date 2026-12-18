#[path = "openssl_differential/harness.rs"]
mod harness;
#[path = "openssl_differential/cases.rs"]
mod cases;
#[path = "openssl_differential/cross.rs"]
mod cross;

#[test]
fn openssl_keys_match_php() {
    harness::compare("keys", cases::keys());
}

#[test]
fn openssl_signatures_match_php() {
    harness::compare("signatures", cases::signatures());
}

#[test]
fn openssl_encryption_matches_php() {
    harness::compare("encryption", cases::encryption());
}

#[test]
fn openssl_certificates_match_php() {
    harness::compare("certificates", cases::certificates());
}

#[test]
fn sodium_matches_php() {
    harness::compare("sodium", cases::sodium());
}

#[test]
fn php_signatures_verify_in_rust() {
    cross::php_to_rust();
}

#[test]
fn rust_signatures_verify_in_php() {
    cross::rust_to_php();
}

#[test]
fn jwt_rs256_round_trip() {
    cross::jwt_round_trip();
}
