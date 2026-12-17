use php_rt::{Result, Value};

pub async fn function(name: &str, args: Vec<Value>) -> Option<Result<Value>> {
    laravel_rt::function(name, args).await
}

pub async fn static_call(class: &str, method: &str, args: Vec<Value>) -> Option<Result<Value>> {
    laravel_rt::static_call(class, method, args).await
}

pub async fn new_object(class: &str, args: Vec<Value>) -> Option<Result<Value>> {
    match class.trim_start_matches('\\') {
        "Illuminate\\Support\\Collection" | "Illuminate\\Database\\Eloquent\\Collection" => {
            Some(Ok(laravel_rt::collection(args.into_iter().next().unwrap_or_default())))
        }
        "Carbon\\Carbon" | "Illuminate\\Support\\Carbon" | "DateTime" | "Carbon\\CarbonImmutable" => {
            let method = if args.is_empty() { "now" } else { "parse" };
            laravel_rt::static_call("Carbon\\Carbon", method, args).await
        }
        _ => None,
    }
}
