#[derive(Debug, Clone, thiserror::Error)]
pub enum Error {
    #[error("{class}: {message}")]
    Exception { class: String, message: String, code: i64 },
    #[error("abort {status}: {message}")]
    Abort { status: u16, message: String },
}

impl Error {
    pub fn exception(message: impl Into<String>) -> Self {
        Self::Exception { class: "Exception".into(), message: message.into(), code: 0 }
    }

    pub fn of(class: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Exception { class: class.into(), message: message.into(), code: 0 }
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

    pub fn is(&self, class: &str) -> bool {
        let own = self.class().trim_start_matches('\\');
        let class = class.trim_start_matches('\\');
        class == "Throwable"
            || class == "Exception" && !own.ends_with("Error")
            || own == class
            || own.rsplit('\\').next() == class.rsplit('\\').next()
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
