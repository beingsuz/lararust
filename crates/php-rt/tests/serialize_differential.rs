#[path = "fs_differential/harness.rs"]
mod harness;
#[path = "serialize_differential/cases.rs"]
mod cases;
#[path = "serialize_differential/classes.rs"]
mod classes;

use php_rt::Value;

pub fn prepare_environment() {
    classes::register();
}

#[test]
fn serialize_scalars_match_php() {
    harness::compare("ser-scalars", cases::scalars(), classes::PHP_CLASSES);
}

#[test]
fn serialize_arrays_match_php() {
    harness::compare("ser-arrays", cases::arrays(), classes::PHP_CLASSES);
}

#[test]
fn serialize_objects_match_php() {
    harness::compare("ser-objects", cases::objects(), classes::PHP_CLASSES);
}

#[test]
fn serialize_enums_match_php() {
    harness::compare("ser-enums", cases::enums(), classes::PHP_CLASSES);
}

#[test]
fn serialize_dates_match_php() {
    harness::compare("ser-dates", cases::dates(), classes::PHP_CLASSES);
}

#[test]
fn unserialize_payloads_match_php() {
    harness::compare("ser-payloads", cases::payloads(), classes::PHP_CLASSES);
}

#[test]
fn unserialize_mangled_names_match_php() {
    harness::compare("ser-mangled", cases::mangled(), classes::PHP_CLASSES);
}

#[test]
fn unserialize_malformed_input_matches_php() {
    harness::compare("ser-malformed", cases::malformed(), classes::PHP_CLASSES);
}

#[test]
fn unserialize_options_match_php() {
    harness::compare("ser-options", cases::options(), classes::PHP_CLASSES);
}

#[test]
fn anonymous_classes_refuse_serialization() {
    static ANON: php_rt::ClassDef = php_rt::ClassDef { parent: Some("ArrayObject"), ..php_rt::ClassDef::new("Anon_test_0") };
    static BARE_ANON: php_rt::ClassDef = php_rt::ClassDef::new("Anon_test_1");
    php_rt::class::register_class(&ANON);
    php_rt::class::register_class(&BARE_ANON);
    for (def, shown) in [(&ANON, "ArrayObject@anonymous"), (&BARE_ANON, "class@anonymous")] {
        let object = futures::executor::block_on(php_rt::class::bare(def)).unwrap();
        let error = futures::executor::block_on(php_rt::builtins::serialize(&[object])).unwrap_err();
        assert_eq!(error.class(), "Exception");
        assert_eq!(error.message(), format!("Serialization of '{shown}' is not allowed"));
    }
}

#[test]
fn dispatch_reaches_serialize_builtins() {
    let text = futures::executor::block_on(php_rt::builtins::dispatch("serialize", vec![php_rt::arr![1, "a"]])).unwrap();
    assert_eq!(text.to_php_string(), "a:2:{i:0;i:1;i:1;s:1:\"a\";}");
    let back = futures::executor::block_on(php_rt::builtins::dispatch("\\unserialize", vec![text])).unwrap();
    assert_eq!(back.index(1).to_php_string(), "a");
    let incomplete = futures::executor::block_on(php_rt::builtins::unserialize(&[Value::from("O:3:\"Zzz\":1:{s:1:\"k\";i:1;}")])).unwrap();
    assert_eq!(incomplete.object().unwrap().class(), "__PHP_Incomplete_Class");
}

#[test]
fn deep_nesting_fits_a_small_stack() {
    let depth = 4096;
    let text = format!("{}i:1;{}", "a:1:{i:0;".repeat(depth), "}".repeat(depth));
    let worker = std::thread::Builder::new().stack_size(2 << 20).spawn(move || {
        let value = futures::executor::block_on(php_rt::builtins::unserialize(&[Value::from(text.clone())])).unwrap();
        let again = futures::executor::block_on(php_rt::builtins::serialize(&[value])).unwrap();
        again.to_php_string() == text
    });
    assert!(worker.unwrap().join().unwrap());
}

#[test]
fn binary_strings_keep_their_byte_lengths() {
    use php_rt::bytes::{from_bytes, to_bytes};
    let raw: &[u8] = b"a\xff\x00\xc3b";
    let text = futures::executor::block_on(php_rt::builtins::serialize(&[Value::Str(from_bytes(raw))])).unwrap().to_php_string();
    assert_eq!(to_bytes(&text).as_ref(), b"s:5:\"a\xff\x00\xc3b\";");
    let back = futures::executor::block_on(php_rt::builtins::unserialize(&[Value::Str(text)])).unwrap().to_php_string();
    assert_eq!(to_bytes(&back).as_ref(), raw);
    let payload = from_bytes(b"a:1:{i:0;s:2:\"\xfe\xfd\";}x");
    let error = futures::executor::block_on(php_rt::builtins::unserialize(&[Value::Str(payload)])).unwrap_err();
    assert_eq!(error.message(), "unserialize(): Extra data starting at offset 19 of 20 bytes");
}
