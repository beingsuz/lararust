use futures::executor::block_on;
use laravel_rt::{carbon_from_timestamp, collection, function, set_test_now, static_call};
use php_rt::{Array, Value};

fn list(values: Vec<Value>) -> Value {
    Value::from(Array::from_values(values))
}

#[test]
fn unknown_class_is_not_handled() {
    assert!(block_on(static_call("App\\Models\\User", "find", vec![])).is_none());
    assert!(block_on(function("not_a_helper", vec![])).is_none());
}

#[test]
fn unknown_method_on_known_class_errors() {
    let result = block_on(static_call("Illuminate\\Support\\Str", "noSuchMethod", vec![])).expect("handled");
    assert!(result.is_err());
}

#[test]
fn leading_backslash_and_alias_are_accepted() {
    let slug = block_on(static_call("\\Illuminate\\Support\\Str", "slug", vec![Value::from("A B")])).expect("handled");
    assert_eq!(slug.expect("ok").to_php_string(), "a-b");
    set_test_now(Some(1_710_498_645));
    let a = block_on(static_call("Illuminate\\Support\\Carbon", "now", vec![])).expect("handled").expect("ok");
    let b = block_on(static_call("Carbon\\Carbon", "now", vec![])).expect("handled").expect("ok");
    assert_eq!(a.prop("timestamp").to_int(), b.prop("timestamp").to_int());
    assert_eq!(a.prop("timestamp").to_int(), 1_710_498_645);
}

#[test]
fn collections_iterate_and_convert_to_arrays() {
    let items = collection(list(vec![Value::Int(1), Value::Int(2), Value::Int(3)]));
    let pairs = items.iter();
    assert_eq!(pairs.len(), 3);
    assert_eq!(items.to_array().len(), 3);
    let nested = collection(list(vec![collection(list(vec![Value::Int(1)]))]));
    let converted = nested.to_array();
    assert!(matches!(converted.values().next(), Some(Value::Array(_))));
}

#[test]
fn collections_share_state_like_php_objects() {
    let items = collection(list(vec![Value::Int(1)]));
    let same = block_on(items.call("push", vec![Value::Int(2)])).expect("push");
    assert_eq!(same.to_array().len(), 2);
    assert_eq!(items.to_array().len(), 2);
}

#[test]
fn collection_supports_offset_reads() {
    let items = collection(list(vec![Value::from("a"), Value::from("b")]));
    assert_eq!(items.index(1).to_php_string(), "b");
}

#[test]
fn carbon_from_timestamp_formats_in_utc() {
    let moment = carbon_from_timestamp(1_700_000_000);
    let text = block_on(moment.call("toDateTimeString", vec![])).expect("format");
    assert_eq!(text.to_php_string(), "2023-11-14 22:13:20");
    assert_eq!(moment.prop("timestamp").to_int(), 1_700_000_000);
    assert_eq!(moment.prop("year").to_int(), 2023);
}

#[test]
fn carbon_is_mutable_like_php() {
    let moment = carbon_from_timestamp(0);
    let same = block_on(moment.call("addDays", vec![Value::Int(2)])).expect("add");
    assert_eq!(moment.prop("day").to_int(), 3);
    assert_eq!(same.prop("day").to_int(), 3);
    let copy = block_on(moment.call("copy", vec![])).expect("copy");
    block_on(copy.call("addDay", vec![])).expect("add");
    assert_eq!(moment.prop("day").to_int(), 3);
    assert_eq!(copy.prop("day").to_int(), 4);
}

#[test]
fn closures_are_invoked_for_callbacks() {
    let doubled = Value::sync_closure(|args| args[0].mul(&Value::Int(2)));
    let items = collection(list(vec![Value::Int(1), Value::Int(2)]));
    let mapped = block_on(items.call("map", vec![doubled])).expect("map");
    let json = mapped.to_array().values().map(Value::to_int).collect::<Vec<_>>();
    assert_eq!(json, vec![2, 4]);
}
