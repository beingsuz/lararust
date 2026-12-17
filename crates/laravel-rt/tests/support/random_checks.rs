use futures::executor::block_on;
use php_rt::Value;

fn call(class: &str, method: &str, args: Vec<Value>) -> Value {
    block_on(laravel_rt::static_call(class, method, args)).expect("handled").expect("ok")
}

fn text(value: Value) -> String {
    value.to_php_string()
}

pub fn run() {
    random_strings();
    passwords();
    identifiers();
}

fn random_strings() {
    for length in [0usize, 1, 5, 16, 40, 100] {
        let value = text(call("Illuminate\\Support\\Str", "random", vec![Value::Int(length as i64)]));
        assert_eq!(value.len(), length);
        assert!(value.chars().all(|c| c.is_ascii_alphanumeric()), "random chars: {value}");
    }
    let a = text(call("Illuminate\\Support\\Str", "random", vec![Value::Int(32)]));
    let b = text(call("Illuminate\\Support\\Str", "random", vec![Value::Int(32)]));
    assert_ne!(a, b);
    let default = text(call("Illuminate\\Support\\Str", "random", vec![]));
    assert_eq!(default.len(), 16);
}

fn passwords() {
    const SYMBOLS: &str = "~!#$%^&*()-_.,<>?/\\{}[]|:;";
    for length in [8usize, 16, 32, 64] {
        let value = text(call("Illuminate\\Support\\Str", "password", vec![Value::Int(length as i64)]));
        assert_eq!(value.chars().count(), length);
        assert!(value.chars().all(|c| c.is_ascii_alphanumeric() || SYMBOLS.contains(c)), "password chars: {value}");
        assert!(value.chars().any(|c| c.is_ascii_alphabetic()));
        assert!(value.chars().any(|c| c.is_ascii_digit()));
        assert!(value.chars().any(|c| SYMBOLS.contains(c)));
    }
    let default = text(call("Illuminate\\Support\\Str", "password", vec![]));
    assert_eq!(default.chars().count(), 32);
    let letters_only = text(call(
        "Illuminate\\Support\\Str",
        "password",
        vec![Value::Int(20), Value::Bool(true), Value::Bool(false), Value::Bool(false)],
    ));
    assert!(letters_only.chars().all(|c| c.is_ascii_alphabetic()), "{letters_only}");
    let with_spaces = text(call(
        "Illuminate\\Support\\Str",
        "password",
        vec![Value::Int(30), Value::Bool(true), Value::Bool(true), Value::Bool(true), Value::Bool(true)],
    ));
    assert!(with_spaces.contains(' ') || with_spaces.chars().count() == 30);
}

fn identifiers() {
    for _ in 0..20 {
        let uuid = text(call("Illuminate\\Support\\Str", "uuid", vec![]));
        assert_eq!(uuid.len(), 36);
        assert!(call("Illuminate\\Support\\Str", "isUuid", vec![Value::Str(uuid.clone())]).truthy());
        assert_eq!(uuid.as_bytes()[14], b'4');
        assert!(matches!(uuid.as_bytes()[19], b'8' | b'9' | b'a' | b'b'));
        let ulid = text(call("Illuminate\\Support\\Str", "ulid", vec![]));
        assert_eq!(ulid.len(), 26);
        assert!(call("Illuminate\\Support\\Str", "isUlid", vec![Value::Str(ulid.clone())]).truthy());
        assert_eq!(ulid, ulid.to_lowercase());
    }
    assert_ne!(
        text(call("Illuminate\\Support\\Str", "uuid", vec![])),
        text(call("Illuminate\\Support\\Str", "uuid", vec![]))
    );
}
