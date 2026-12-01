use std::fmt;
use std::io;

#[derive(Debug)]
pub enum AppError {
    Io(io::Error),
    Json(serde_json::Error),
    NotFound(String),
    Conflict(String),
    Invalid(String),
    Capture(String),
    Poisoned,
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "{err}"),
            Self::Json(err) => write!(f, "{err}"),
            Self::NotFound(msg) | Self::Conflict(msg) | Self::Invalid(msg) | Self::Capture(msg) => {
                write!(f, "{msg}")
            }
            Self::Poisoned => write!(f, "app state lock poisoned"),
        }
    }
}

impl std::error::Error for AppError {}

impl From<io::Error> for AppError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<serde_json::Error> for AppError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value)
    }
}

pub type AppResult<T> = Result<T, AppError>;
