//! Stable HTTP errors. Database details and connection options stay private.
use airstrike_repo::Conflict;
use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub struct Error(StatusCode, String);

impl Error {
    pub fn bad(msg: impl Into<String>) -> Self {
        Self(StatusCode::BAD_REQUEST, msg.into())
    }
    pub fn not_found(msg: impl Into<String>) -> Self {
        Self(StatusCode::NOT_FOUND, msg.into())
    }
    pub fn conflict(msg: impl Into<String>) -> Self {
        Self(StatusCode::CONFLICT, msg.into())
    }
    pub fn forbidden(msg: impl Into<String>) -> Self {
        Self(StatusCode::FORBIDDEN, msg.into())
    }
    pub fn internal(msg: impl Into<String>) -> Self {
        Self(StatusCode::INTERNAL_SERVER_ERROR, msg.into())
    }
    pub fn status(&self) -> StatusCode {
        self.0
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}
impl std::error::Error for Error {}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":self.1}))).into_response()
    }
}

impl From<anyhow::Error> for Error {
    fn from(error: anyhow::Error) -> Self {
        if error.is::<Conflict>() {
            return Self::conflict("This record changed. Refresh it before saving.");
        }
        if error.is::<sqlx::Error>() {
            return Self::internal("Database operation failed");
        }
        if let Some(known) = error.downcast_ref::<Self>() {
            return Self(known.0, known.1.clone());
        }
        Self::bad(error.to_string())
    }
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        match error {
            sqlx::Error::RowNotFound => Self::not_found("Record not found"),
            sqlx::Error::Database(e) if e.is_unique_violation() => {
                Self::conflict("This record already exists")
            }
            sqlx::Error::Database(e) if e.is_check_violation() || e.is_foreign_key_violation() => {
                Self::bad("Invalid record or reference")
            }
            e => {
                tracing::error!(sqlstate=?e.as_database_error().and_then(|db|db.code()),"Database operation failed");
                Self::internal("Database operation failed")
            }
        }
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::bad(format!(
            "Invalid JSON at line {}, column {}",
            error.line(),
            error.column()
        ))
    }
}
impl From<tokio::task::JoinError> for Error {
    fn from(_: tokio::task::JoinError) -> Self {
        Self::internal("The worker did not finish")
    }
}
impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        if error.kind() == std::io::ErrorKind::NotFound {
            Self::not_found("File unavailable")
        } else {
            Self::internal(format!("File operation failed ({})", error.kind()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maps_revision_conflicts_and_hides_private_database_details() {
        assert_eq!(
            Error::from(anyhow::Error::new(Conflict)).status(),
            StatusCode::CONFLICT
        );
        let db = sqlx::Error::Protocol("private endpoint".into());
        assert!(!Error::from(db).to_string().contains("private"));
        let db = anyhow::Error::new(sqlx::Error::Protocol("private endpoint".into()));
        assert!(!Error::from(db).to_string().contains("private"));
    }
}
