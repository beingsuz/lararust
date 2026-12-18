use crate::Value;

#[derive(Debug, Clone, thiserror::Error)]
pub enum Error {
    #[error("{class}: {message}")]
    Exception { class: String, message: String, code: i64, response: Option<Box<Value>>, thrown: Option<Box<Value>> },
    #[error("abort {status}: {message}")]
    Abort { status: u16, message: String },
}

impl Error {
    pub fn exception(message: impl Into<String>) -> Self {
        Self::Exception { class: "Exception".into(), message: message.into(), code: 0, response: None, thrown: None }
    }

    pub fn of(class: impl Into<String>, message: impl Into<String>) -> Self {
        let (class, message) = (class.into(), message.into());
        crate::exception::trace(&class, &message);
        Self::Exception { class, message, code: 0, response: None, thrown: None }
    }

    pub fn with_response(self, response: Value) -> Self {
        match self {
            Self::Exception { class, message, code, thrown, .. } => {
                Self::Exception { class, message, code, response: Some(Box::new(response)), thrown }
            }
            other => other,
        }
    }

    pub fn response(&self) -> Option<&Value> {
        match self {
            Self::Exception { response, .. } => response.as_deref(),
            Self::Abort { .. } => None,
        }
    }

    pub fn type_error(message: impl Into<String>) -> Self {
        Self::of("TypeError", message)
    }

    pub fn class(&self) -> &str {
        match self {
            Self::Exception { class, .. } => class,
            Self::Abort { .. } => "Symfony\\Component\\HttpKernel\\Exception\\HttpException",
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Exception { message, .. } | Self::Abort { message, .. } => message,
        }
    }

    pub fn thrown(&self) -> Option<&Value> {
        match self {
            Self::Exception { thrown, .. } => thrown.as_deref(),
            Self::Abort { .. } => None,
        }
    }

    pub fn is(&self, class: &str) -> bool {
        let own = self.class().trim_start_matches('\\');
        let class = class.trim_start_matches('\\');
        if crate::class::class(own).is_some() {
            return crate::class::is_a(own, class);
        }
        class == "Throwable"
            || class == "Exception" && !own.ends_with("Error")
            || own == class
            || own.rsplit('\\').next() == class.rsplit('\\').next()
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

pub fn unsupported(what: &str) -> Result<Value> {
    Err(Error::of("LararustUnsupported", what))
}

pub fn throw_value(value: &Value) -> Result<Value> {
    Err(Error::from_value(value))
}
