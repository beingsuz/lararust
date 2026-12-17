use php_rt::{Error, Result, Value, arg};

pub const EXTENSION: &str = "App\\Classes\\Extension\\Extension";
pub const SERVER: &str = "App\\Classes\\Extension\\Server";
pub const GATEWAY: &str = "App\\Classes\\Extension\\Gateway";

fn is_base(class: &str) -> bool {
    [EXTENSION, SERVER, GATEWAY].iter().any(|b| b.eq_ignore_ascii_case(class))
}

fn not_implemented() -> Result<Value> {
    Err(Error::exception("Not implemented"))
}

async fn load_config(this: &Value, parent: &str) -> Result<Value> {
    let class = this.object().map(|o| o.class().to_owned()).unwrap_or_default();
    let basename = class.rsplit('\\').next().unwrap_or(&class).to_owned();
    let model = if parent.eq_ignore_ascii_case(GATEWAY) {
        "App\\Models\\Gateway"
    } else if parent.eq_ignore_ascii_case(SERVER) {
        "App\\Models\\Server"
    } else {
        "App\\Models\\Extension"
    };
    let found = crate::host::static_call(model, "where", vec![Value::from("extension"), Value::from(basename)])
        .await?
        .call("first", vec![])
        .await?;
    if found.is_null() {
        return Err(Error::of("Error", "Attempt to read property \"settings\" on null"));
    }
    let settings = found.fetch("settings").await?;
    settings
        .call("pluck", vec![Value::from("value"), Value::from("key")])
        .await?
        .call("toArray", vec![])
        .await
}

pub async fn call(this: &Value, parent: &str, method: &str, args: Vec<Value>) -> Option<Result<Value>> {
    if !is_base(parent) {
        return None;
    }
    let gateway = parent.eq_ignore_ascii_case(GATEWAY);
    Some(match method.to_ascii_lowercase().as_str() {
        "__construct" => this.set_prop("config", if args.is_empty() { php_rt::arr![] } else { arg(&args, 0) }).map(|_| Value::Null),
        "config" => {
            let mut config = this.fetch("config").await.unwrap_or_default();
            if !config.truthy() {
                match load_config(this, parent).await {
                    Ok(loaded) => {
                        config = loaded;
                        if let Err(e) = this.set_prop("config", config.clone()) {
                            return Some(Err(e));
                        }
                    }
                    Err(e) => return Some(Err(e)),
                }
            }
            Ok(config.index(arg(&args, 0)))
        }
        "getconfig" => Ok(php_rt::arr![]),
        "installed" | "uninstalled" | "upgraded" | "boot" => Ok(Value::Null),
        "supportsbillingagreements" | "supportsrefunds" if gateway => Ok(Value::Bool(false)),
        "createbillingagreement" | "cancelbillingagreement" | "charge" | "refund" if gateway => not_implemented(),
        "pay" if gateway => Err(Error::of("Error", "Cannot call abstract method App\\Classes\\Extension\\Gateway::pay()")),
        _ => return None,
    })
}
