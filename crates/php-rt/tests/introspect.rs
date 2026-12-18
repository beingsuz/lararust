use futures::executor::block_on;
use php_rt::builtins::{self, dispatch, dispatch_outs};
use php_rt::{Value, arr, sapi};

fn run(name: &'static str, args: Vec<Value>) -> php_rt::Result<Value> {
    block_on(dispatch(name, args))
}

#[test]
fn include_path_defaults_and_resets_per_request() {
    builtins::runtime::reset();
    assert_eq!(builtins::get_include_path(&[]).unwrap().to_php_string(), ".:/usr/share/php");
    let previous = builtins::set_include_path(&[Value::from("/srv/lib")]).unwrap();
    assert_eq!(previous.to_php_string(), ".:/usr/share/php");
    assert_eq!(builtins::get_include_path(&[]).unwrap().to_php_string(), "/srv/lib");
    assert!(matches!(builtins::set_include_path(&[Value::from("")]).unwrap(), Value::Bool(false)));
    builtins::runtime::reset();
    assert_eq!(builtins::get_include_path(&[]).unwrap().to_php_string(), ".:/usr/share/php");
}

#[test]
fn stream_select_marks_given_streams_ready() {
    let a = run("fopen", vec![Value::from("php://memory"), Value::from("r+")]).unwrap();
    let b = run("fopen", vec![Value::from("php://memory"), Value::from("r+")]).unwrap();
    let mut slots = vec![Value::Null; 3];
    let args = [arr!["x" => a.clone(), "y" => b.clone()], arr![b.clone()], arr![a.clone()], Value::Int(0)];
    let count = dispatch_outs("stream_select", &args, &mut slots).unwrap();
    assert_eq!(count.to_int(), 3);
    assert_eq!(slots[0].to_array().len(), 2);
    assert!(slots[0].to_array().contains_key(&Value::from("y")));
    assert_eq!(slots[1].to_array().len(), 1);
    assert_eq!(slots[2].to_array().len(), 0);
    let mut slots = vec![Value::Null; 3];
    let args = [Value::Null, Value::Null, Value::Null, Value::Int(0)];
    let error = dispatch_outs("stream_select", &args, &mut slots).unwrap_err();
    assert_eq!((error.class(), error.message()), ("ValueError", "No stream arrays were passed"));
}

#[test]
fn phpinfo_writes_a_short_block() {
    sapi::take_output();
    assert!(builtins::phpinfo(&[]).unwrap().truthy());
    let output = sapi::take_output();
    assert!(output.starts_with("phpinfo()\nPHP Version => "), "{output}");
}

#[test]
fn defined_functions_include_user_hook_and_registry() {
    php_rt::set_function_list(|| vec!["App\\Helper".into(), "plain_fn".into()]);
    let all = builtins::get_defined_functions(&[]).unwrap();
    let user: Vec<String> = all.index("user").to_array().values().map(Value::to_php_string).collect();
    assert_eq!(user, ["app\\helper", "plain_fn"]);
    assert!(all.index("internal").to_array().values().any(|v| v.to_php_string() == "dir"));
}

#[test]
fn defined_constants_keep_user_definition_order() {
    builtins::runtime::reset();
    run("define", vec![Value::from("RT_B"), Value::Int(2)]).unwrap();
    run("define", vec![Value::from("RT_A"), Value::Int(1)]).unwrap();
    let flat = builtins::get_defined_constants(&[]).unwrap().to_array();
    let tail: Vec<String> = flat.iter().rev().take(2).map(|(k, _)| k.to_string()).collect();
    assert_eq!(tail, ["RT_A", "RT_B"]);
    let grouped = builtins::get_defined_constants(&[Value::Bool(true)]).unwrap();
    let user: Vec<String> = grouped.index("user").to_array().keys().map(|k| k.to_string()).collect();
    assert_eq!(user, ["RT_B", "RT_A"]);
    builtins::runtime::reset();
}

#[test]
fn uudecode_rejects_invalid_input_with_a_warning() {
    for bad in ["", "garbage"] {
        let error = builtins::convert_uudecode(&[Value::from(bad)]).unwrap_err();
        assert_eq!(error.class(), "ErrorException");
        assert_eq!(error.message(), "convert_uudecode(): Argument #1 ($data) is not a valid uuencoded string");
    }
}
