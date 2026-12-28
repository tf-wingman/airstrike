use crate::Error;
use std::{env, ffi::OsString, fs::File, io::Read, path::Path};

const MAX_TOKEN_BYTES: usize = 8192;

/// Load one bearer token. On Unix, protect token files with mode 0600 or 0400.
pub fn token_from_env() -> Result<String, Error> {
    read_source(
        env::var_os("AIRSTRIKE_TOKEN"),
        env::var_os("AIRSTRIKE_TOKEN_FILE"),
    )
}

fn read_source(direct: Option<OsString>, path: Option<OsString>) -> Result<String, Error> {
    let token = match (direct, path) {
        (Some(value), None) => value.into_string().map_err(|_| invalid_token())?,
        (None, Some(path)) => read_token_file(Path::new(&path))?,
        _ => {
            return Err(Error::local(
                "credentials",
                "set exactly one of AIRSTRIKE_TOKEN or AIRSTRIKE_TOKEN_FILE",
            ));
        }
    };
    validate_token(&token)?;
    Ok(token)
}

fn read_token_file(path: &Path) -> Result<String, Error> {
    let unavailable = || Error::local("credentials", "cannot read AIRSTRIKE_TOKEN_FILE");
    if !path.is_file() {
        return Err(unavailable());
    }
    let file = File::open(path).map_err(|_| unavailable())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let metadata = file.metadata().map_err(|_| unavailable())?;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(Error::local(
                "credentials",
                "restrict AIRSTRIKE_TOKEN_FILE to its owner (chmod 600)",
            ));
        }
    }
    let mut value = String::new();
    file.take(MAX_TOKEN_BYTES as u64 + 3)
        .read_to_string(&mut value)
        .map_err(|_| unavailable())?;
    if value.ends_with('\n') {
        value.pop();
        if value.ends_with('\r') {
            value.pop();
        }
    }
    Ok(value)
}

fn invalid_token() -> Error {
    Error::local("credentials", "expected a single nonempty AirStrike token")
}

pub(crate) fn validate_token(token: &str) -> Result<(), Error> {
    if token.is_empty()
        || token.len() > MAX_TOKEN_BYTES
        || !token.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err(invalid_token());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn one_source_only_and_invalid_values_never_echo() {
        assert!(read_source(None, None).is_err());
        assert!(read_source(Some("test".into()), Some("test".into())).is_err());
        assert_eq!(read_source(Some("abc".into()), None).unwrap(), "abc");
        for token in ["", "secret\ninjection", "secret x", "secret\r"] {
            let error = read_source(Some(token.into()), None).unwrap_err();
            assert!(!format!("{error:?} {error}").contains("secret"));
            assert!(!error.is_uncertain());
            assert!(error.request_key().is_none());
        }
        assert!(validate_token(&"x".repeat(MAX_TOKEN_BYTES + 1)).is_err());
    }

    #[test]
    fn token_file_accepts_a_line_ending_and_rejects_extra_lines() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let token = || read_source(None, Some(file.path().into()));
        let mut writer = file.reopen().unwrap();
        writer.write_all(b"test\r\n").unwrap();
        assert_eq!(token().unwrap(), "test");
        writer.write_all(b"other\n").unwrap();
        assert!(token().is_err());
    }

    #[test]
    #[cfg(unix)]
    fn exposed_token_file_is_rejected() {
        use std::os::unix::fs::PermissionsExt;
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), b"test").unwrap();
        std::fs::set_permissions(file.path(), std::fs::Permissions::from_mode(0o644)).unwrap();
        let error = read_source(None, Some(file.path().into())).unwrap_err();
        assert!(error.message().contains("chmod 600"));
    }
}
