//! Error type. Every error ends the process with exit code 1; usage errors from
//! the argument parser end it with exit code 2.

use std::fmt;

#[derive(Debug)]
pub enum AppError {
    /// A problem the user can fix, with an optional hint on how.
    User {
        message: String,
        hint: Option<String>,
    },
    /// The problem was already explained on stderr; only exit with code 1.
    Reported,
    Db(rusqlite::Error),
    Io(std::io::Error),
}

impl AppError {
    pub fn user(message: impl Into<String>) -> Self {
        AppError::User {
            message: message.into(),
            hint: None,
        }
    }

    pub fn with_hint(message: impl Into<String>, hint: impl Into<String>) -> Self {
        AppError::User {
            message: message.into(),
            hint: Some(hint.into()),
        }
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AppError::User { message, hint } => {
                write!(f, "{message}")?;
                if let Some(hint) = hint {
                    write!(f, "\nhint: {hint}")?;
                }
                Ok(())
            }
            AppError::Reported => Ok(()),
            AppError::Db(e) => write!(f, "database error: {e}"),
            AppError::Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

impl std::error::Error for AppError {}

impl From<rusqlite::Error> for AppError {
    fn from(e: rusqlite::Error) -> Self {
        AppError::Db(e)
    }
}

impl From<std::io::Error> for AppError {
    fn from(e: std::io::Error) -> Self {
        AppError::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, AppError>;
