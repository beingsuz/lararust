use php_serial::{Bridge, DateKind, Dates, Key, Value, serialize, session_from_json, session_to_json, unserialize};
use proptest::prelude::*;
use serde_json::json;

const FIXTURES: &[(&str, &[u8])] = &[
    ("objects", include_bytes!("fixtures/objects.ser")),
    ("client-login", include_bytes!("fixtures/client-login.ser")),
    ("admin-tables", include_bytes!("fixtures/admin-tables.ser")),
    ("tfa-pending", include_bytes!("fixtures/tfa-pending.ser")),
];

fn bridge() -> Bridge {
    Bridge::new(b"test key")
}

#[test]
fn captured_payloads_reserialize_byte_for_byte() {
    for (name, bytes) in FIXTURES {
        let value = unserialize(bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(serialize(&value), *bytes, "{name}");
    }
}

#[test]
fn captured_payloads_survive_the_json_bridge_byte_for_byte() {
    for (name, bytes) in FIXTURES {
        let value = unserialize(bytes).unwrap();
        let mut dates = Dates::new();
        let map = session_to_json(&value, &bridge(), &mut dates).unwrap();
        let back = session_from_json(&map, &bridge(), &dates);
        assert_eq!(String::from_utf8_lossy(&serialize(&back)), String::from_utf8_lossy(bytes), "{name}");
    }
}

#[test]
fn captured_payloads_read_as_plain_json() {
    let value = unserialize(include_bytes!("fixtures/tfa-pending.ser")).unwrap();
    let mut dates = Dates::new();
    let map = session_to_json(&value, &bridge(), &mut dates).unwrap();
    assert_eq!(map["2fa"]["user_id"], json!(4));
    assert_eq!(map["2fa"]["remember"], json!(false));
    let expires: jiff::Timestamp = map["2fa"]["expires"].as_str().unwrap().parse().unwrap();
    assert!(expires.as_second() > 1_700_000_000);
    assert_eq!(dates.get("2fa.expires"), Some(&DateKind::carbon("UTC")));

    let value = unserialize(include_bytes!("fixtures/objects.ser")).unwrap();
    let map = session_to_json(&value, &bridge(), &mut Dates::new()).unwrap();
    assert_eq!(map["errors"], json!({ "default": { "email": ["bad email"], "name": ["n1", "n2"] } }));
    assert_eq!(map["mixed"], json!({ "3": "a", "x": { "y": null, "0": true } }));
    assert_eq!(map["fl"], json!([1.5, 0.1, 2.0, -0.0, 1e25, 1e-7]));
    assert_eq!(map["dt"], json!("2026-01-02T03:04:05.678+01:00"));
}

#[test]
fn floats_are_written_as_php_writes_them() {
    let expected = include_str!("fixtures/floats.txt");
    let floats = [
        0.1, 0.5, 1.5, 2.0, -0.0, 0.0, 1e25, 1e-7, 1e15, 1e16, 1e17, 1e18, 123456789012345678.0, 0.0001, 0.00001, 0.001234,
        std::f64::consts::PI, -2.5e-10, f64::MAX, 5e-324, 100000.0, 1234567.125, 0.30000000000000004, 1e21, 9007199254740993.0,
        12345678901234567890.0,
    ];
    let written: Vec<String> = floats.iter().map(|f| String::from_utf8(serialize(&Value::Float(*f))).unwrap()).collect();
    assert_eq!(written, expected.lines().collect::<Vec<_>>());
    for line in expected.lines() {
        assert!(unserialize(line.as_bytes()).is_ok(), "{line}");
    }
}

#[test]
fn references_objects_and_binary_strings_round_trip() {
    let bytes = include_bytes!("fixtures/values.ser");
    let value = unserialize(bytes).unwrap();
    let refs = value.prop(b"refs").unwrap();
    let Value::Array(items) = refs else { panic!() };
    assert_eq!(items[0].1, items[1].1);

    let mut dates = Dates::new();
    let json = bridge().to_json(&value, "", &mut dates);
    assert!(json["obj"]["@php"].is_string());
    assert!(json["enum_less"]["k"]["@php"].is_string());
    assert_eq!(json["enum_less"]["-5"], json!("neg"));
    assert_eq!(json["enum_less"]["05"], json!("lead"));
    assert_eq!(json["carbon_tz"], json!("2026-03-29T01:30:00.123456+01:00"));
    assert_eq!(json["carbon_off"], json!("2026-01-02T03:04:05.000001+05:30"));
    let back = bridge().from_json(&json, "", &dates);
    let again = unserialize(&serialize(&back)).unwrap();
    assert_eq!(again.prop(b"obj"), value.prop(b"obj"));
    assert_eq!(again.prop(b"enum_less"), value.prop(b"enum_less"));
    assert_eq!(again.prop(b"carbon_tz"), value.prop(b"carbon_tz"));
    assert_eq!(again.prop(b"carbon_off"), value.prop(b"carbon_off"));
}

#[test]
fn forged_seals_stay_plain_arrays() {
    let sealed = bridge().to_json(&Value::Object { class: b"Evil".to_vec(), props: vec![] }, "", &mut Dates::new());
    let other = Bridge::new(b"other key");
    assert_eq!(other.from_json(&sealed, "", &Dates::new()), Value::Array(vec![
        (Key::Str(b"@php".to_vec()), Value::Str(sealed["@php"].as_str().unwrap().as_bytes().to_vec())),
        (Key::Str(b"@mac".to_vec()), Value::Str(sealed["@mac"].as_str().unwrap().as_bytes().to_vec())),
    ]));
    let mut tampered = sealed.clone();
    tampered["@php"] = json!("Tzo0OiJFdmlsIjoxOnt9");
    assert!(matches!(bridge().from_json(&tampered, "", &Dates::new()), Value::Array(_)));
    assert!(matches!(bridge().from_json(&sealed, "", &Dates::new()), Value::Object { .. }));
}

#[test]
fn rust_written_values_become_php_values() {
    let mut dates = Dates::new();
    dates.insert("2fa.expires".into(), DateKind::carbon("UTC"));
    let map = json!({
        "_token": "t",
        "2fa": { "user_id": 4, "remember": true, "expires": "2026-12-19T12:51:45.979176Z" },
        "errors": { "default": { "email": ["bad"] } },
        "list": [1, "2"],
        "keys": { "7": "x", "07": "y", "-1": "z" },
    });
    let value = session_from_json(map.as_object().unwrap(), &bridge(), &dates);
    let text = String::from_utf8(serialize(&value)).unwrap();
    assert!(text.contains(r#"s:7:"expires";O:25:"Illuminate\Support\Carbon":3:{s:4:"date";s:26:"2026-12-19 12:51:45.979176";s:13:"timezone_type";i:3;s:8:"timezone";s:3:"UTC";}"#), "{text}");
    assert!(text.contains(r#"s:6:"errors";O:31:"Illuminate\Support\ViewErrorBag":1:{s:7:""#), "{text}");
    assert!(text.contains(r#"s:4:"keys";a:3:{i:7;s:1:"x";s:2:"07";s:1:"y";i:-1;s:1:"z";}"#), "{text}");
    assert!(text.contains(r#"s:4:"list";a:2:{i:0;i:1;i:1;s:1:"2";}"#), "{text}");
}

#[test]
fn malformed_input_is_rejected() {
    for bad in [&b""[..], b"s:5:\"abc\";", b"a:1:{i:0;}", b"i:;", b"R:9;", b"x:1;", b"s:-1:\"\";", b"N;N;", b"a:99999999999:{}"] {
        assert!(unserialize(bad).is_err(), "{}", String::from_utf8_lossy(bad));
    }
    let deep = format!("{}N;{}", "a:1:{i:0;".repeat(200), "}".repeat(200));
    assert!(unserialize(deep.as_bytes()).is_err());
}

fn key() -> impl Strategy<Value = Key> {
    prop_oneof![any::<i64>().prop_map(Key::Int), "[a-z0-9_.é-]{0,8}".prop_map(|s| Key::from_text(&s))]
}

fn value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::Int),
        any::<f64>().prop_filter("NaN never equals itself", |f| !f.is_nan()).prop_map(Value::Float),
        proptest::collection::vec(any::<u8>(), 0..12).prop_map(Value::Str),
    ];
    leaf.prop_recursive(4, 48, 6, |inner| {
        prop_oneof![
            proptest::collection::vec((key(), inner.clone()), 0..6).prop_map(|entries| Value::Array(dedup(entries))),
            ("[A-Za-z\\\\]{1,12}", proptest::collection::vec((key(), inner), 0..4))
                .prop_map(|(class, props)| Value::Object { class: class.into_bytes(), props: dedup(props) }),
        ]
    })
}

fn dedup(entries: Vec<(Key, Value)>) -> Vec<(Key, Value)> {
    let mut out: Vec<(Key, Value)> = Vec::new();
    for (key, value) in entries {
        if !out.iter().any(|(k, _)| *k == key) {
            out.push((key, value));
        }
    }
    out
}

proptest! {
    #[test]
    fn serialize_then_unserialize_is_identity(value in value()) {
        let bytes = serialize(&value);
        prop_assert_eq!(unserialize(&bytes).unwrap(), value);
    }

    #[test]
    fn the_json_bridge_preserves_every_value(value in value()) {
        let mut dates = Dates::new();
        let json = bridge().to_json(&value, "", &mut dates);
        let back = bridge().from_json(&json, "", &dates);
        prop_assert_eq!(serialize(&back), serialize(&value));
    }

    #[test]
    fn unserialize_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..64)) {
        let _ = unserialize(&bytes);
    }
}
