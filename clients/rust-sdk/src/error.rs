use uuid::Uuid;

/// An API rejection, local input error, or transport failure.
///
/// Call [Self::is_uncertain] before retrying a write. Preserve the request key
/// and the exact original request if its outcome is unknown.
#[derive(Clone, Debug, thiserror::Error)]
#[error("{code}: {message}")]
pub struct Error {
    pub(crate) code: String,
    pub(crate) message: String,
    pub(crate) status: Option<u16>,
    pub(crate) key: Option<Uuid>,
    pub(crate) uncertain: bool,
}

impl Error {
    pub(crate) fn local(code: &str, message: &str) -> Self {
        Self {
            code: code.to_owned(),
            message: message.to_owned(),
            status: None,
            key: None,
            uncertain: false,
        }
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn status(&self) -> Option<u16> {
        self.status
    }

    pub fn request_key(&self) -> Option<Uuid> {
        self.key
    }

    pub fn is_conflict(&self) -> bool {
        matches!(self.status, Some(409 | 412))
    }

    pub fn is_unauthorized(&self) -> bool {
        self.status == Some(401)
    }

    pub fn is_forbidden(&self) -> bool {
        self.status == Some(403)
    }

    pub fn is_uncertain(&self) -> bool {
        self.uncertain
    }
}
