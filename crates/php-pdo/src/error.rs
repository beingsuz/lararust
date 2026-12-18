use php_rt::{Error, Value};

#[derive(Clone, Debug)]
pub enum DbError {
    Driver { state: String, native: Option<(i64, String)> },
    Impl { state: String, supp: String },
    Connect { state: String, code: i64, message: String },
    Plain(String),
    Php(Error),
}

impl DbError {
    pub fn driver(state: &str, code: i64, message: impl Into<String>) -> Self {
        Self::Driver { state: state.to_owned(), native: Some((code, message.into())) }
    }

    pub fn bare(state: &str) -> Self {
        Self::Driver { state: state.to_owned(), native: None }
    }

    pub fn implementation(state: &str, supp: impl Into<String>) -> Self {
        Self::Impl { state: state.to_owned(), supp: supp.into() }
    }

    pub fn native(&self) -> Option<(i64, String)> {
        match self {
            Self::Driver { native, .. } => native.clone(),
            _ => None,
        }
    }

    pub fn state(&self) -> String {
        match self {
            Self::Driver { state, .. } | Self::Impl { state, .. } | Self::Connect { state, .. } => state.clone(),
            Self::Plain(_) | Self::Php(_) => String::new(),
        }
    }

    pub fn info(&self) -> Vec<Value> {
        match self {
            Self::Driver { state, native: Some((code, message)) } => {
                vec![Value::from(state.as_str()), Value::Int(*code), Value::from(message.as_str())]
            }
            Self::Driver { state, native: None } => vec![Value::from(state.as_str())],
            Self::Impl { state, .. } => vec![Value::from(state.as_str()), Value::Int(0)],
            Self::Connect { state, code, message } => {
                vec![Value::from(state.as_str()), Value::Int(*code), Value::from(message.as_str())]
            }
            Self::Plain(_) | Self::Php(_) => Vec::new(),
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::Driver { state, native } => {
                let desc = describe(state);
                match native {
                    Some((code, message)) if *code != 0 => format!("SQLSTATE[{state}]: {desc}: {code} {message}"),
                    Some((_, message)) => format!("SQLSTATE[{state}]: {desc}: {message}"),
                    None => format!("SQLSTATE[{state}]: {desc}"),
                }
            }
            Self::Impl { state, supp } => format!("SQLSTATE[{state}]: {}: {supp}", describe(state)),
            Self::Connect { state, code, message } => format!("SQLSTATE[{state}] [{code}] {message}"),
            Self::Plain(message) => message.clone(),
            Self::Php(error) => error.message().to_owned(),
        }
    }

    pub async fn into_error(self) -> Error {
        if let Self::Php(error) = self {
            return error;
        }
        match exception(&self).await {
            Ok(value) => Error::from_value(&value),
            Err(error) => error,
        }
    }
}

fn describe(state: &str) -> &'static str {
    crate::sqlstate::describe(state).unwrap_or("<<Unknown error>>")
}

pub async fn exception(error: &DbError) -> php_rt::Result<Value> {
    crate::register();
    let object = php_rt::class::bare(php_rt::class::class("PDOException").expect("PDOException registered")).await?;
    php_rt::class::put(&object, "message", Value::Str(error.message()));
    let code = match error {
        DbError::Connect { code, .. } => Value::Int(*code),
        DbError::Plain(_) | DbError::Php(_) => Value::Int(0),
        other => Value::Str(other.state()),
    };
    php_rt::class::put(&object, "code", code);
    let info = error.info();
    if !info.is_empty() {
        php_rt::class::put(&object, "errorInfo", Value::from(info));
    }
    Ok(object)
}

pub fn php(error: Error) -> DbError {
    DbError::Php(error)
}
