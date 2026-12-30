use airstrike_model::Task;
use url::{Host, Position, Url};

use super::{limits, valid_key};

mod browser;

const MAX_TEXT: usize = 64 * 1024;

/// Eligible sources for an explicit step output reference. A prior successful
/// observation from this attempt and safe content are still required.
pub fn step_output_allowed(task: &Task) -> bool {
    matches!(task, Task::Agent { .. } | Task::Http { .. })
}

/// Validate syntax after parameter expansion. The worker must still enforce
/// current operator grants, origin policy and its own resource limits.
pub fn validate_task(task: &Task) -> Result<(), String> {
    match task {
        Task::Echo { text, .. } if text.len() > MAX_TEXT => Err("Echo text exceeds 64 KiB".into()),
        Task::Script { script } if script.trim().is_empty() || script.len() > MAX_TEXT => {
            Err("A script needs nonblank content of at most 64 KiB".into())
        }
        Task::Command { command } if !valid_key(command) => {
            Err("Expected a named command binding".into())
        }
        Task::CommandMap { routes } => {
            if !(1..=limits::COMMAND_ROUTES).contains(&routes.len()) {
                return Err(format!(
                    "Expected 1 to {} command routes",
                    limits::COMMAND_ROUTES
                ));
            }
            for (index, route) in routes.iter().enumerate() {
                if !valid_key(&route.command) || route.when.is_empty() {
                    return Err(format!(
                        "Command route {} needs a fixed command and at least one condition",
                        index + 1
                    ));
                }
            }
            Ok(())
        }
        Task::Http { url, method, body } => {
            endpoint(url)?;
            match method.to_ascii_uppercase().as_str() {
                "" | "GET" | "HEAD" | "OPTIONS" if !body.is_empty() => {
                    Err("An HTTP request body requires POST, PUT, PATCH or DELETE".into())
                }
                "" | "GET" | "HEAD" | "OPTIONS" | "POST" | "PUT" | "PATCH" | "DELETE" => {
                    if body.len() > MAX_TEXT {
                        return Err("HTTP body exceeds 64 KiB".into());
                    }
                    Ok(())
                }
                _ => Err("Unsupported HTTP method".into()),
            }
        }
        Task::Browser { url, steps, .. } => {
            let initial = endpoint(url)?;
            if steps.len() > limits::BROWSER_OPERATIONS {
                return Err(format!(
                    "Browser tasks support at most {} operations",
                    limits::BROWSER_OPERATIONS
                ));
            }
            // Reserve space for both UUIDs, a 64-byte step key and the deadline
            // in the worker's 1 MiB request envelope.
            let encoded = serde_json::to_vec(task).map_err(|_| "Could not encode browser task")?;
            if encoded.len() > (1 << 20) - 256 {
                return Err("Browser task exceeds the 1 MiB worker request limit".into());
            }
            browser::check(&initial, steps)
        }
        _ => Ok(()),
    }
}

pub(crate) fn endpoint(raw: &str) -> Result<Url, String> {
    let invalid = "Expected an absolute HTTP or HTTPS URL with a canonical host and no credentials";
    if raw.len() > 8192 || raw.contains(|c: char| c == '\\' || c.is_control() || c.is_whitespace())
    {
        return Err(invalid.into());
    }
    let (scheme, rest) = raw.split_once("://").ok_or(invalid)?;
    let authority = rest.split(['/', '?', '#']).next().ok_or(invalid)?;
    let url = Url::parse(raw).map_err(|_| invalid)?;
    if !matches!(url.scheme(), "http" | "https")
        || !scheme.eq_ignore_ascii_case(url.scheme())
        || url.port() == Some(0)
    {
        return Err(invalid.into());
    }
    if let Host::Domain(domain) = url.host().ok_or(invalid)?
        && (domain.len() > 253
            || domain.split('.').any(|label| {
                !(1..=63).contains(&label.len())
                    || !label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            }))
    {
        return Err(invalid.into());
    }
    let canonical = &url[Position::BeforeHost..Position::AfterPort];
    if authority.eq_ignore_ascii_case(canonical)
        || (url.port().is_none()
            && authority.eq_ignore_ascii_case(&format!(
                "{canonical}:{}",
                url.port_or_known_default().ok_or(invalid)?
            )))
    {
        return Ok(url);
    }
    Err(invalid.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accept_only_unambiguous_http_endpoints() {
        for url in [
            "https://example.org:443/",
            "http://[::1]:8080",
            "http://localhost",
        ] {
            endpoint(url).unwrap();
        }
        for url in [
            "/relative",
            "file:///tmp",
            "http://user:secret@example.org/",
            "http://127.1",
            "https:///example.org",
            "https://example..org",
            "http://example.org:0",
        ] {
            assert!(!endpoint(url).unwrap_err().contains("secret"));
        }
    }

    #[test]
    fn allow_only_driver_and_http_output_as_adaptive_input() {
        for (task, allowed) in [
            (
                serde_json::json!({"kind":"agent","agent":"driver","goal":"x","rationale":"y"}),
                true,
            ),
            (
                serde_json::json!({"kind":"http","url":"https://example.org"}),
                true,
            ),
            (serde_json::json!({"kind":"echo","text":"hello"}), false),
            (
                serde_json::json!({"kind":"browser","url":"https://example.org","steps":[]}),
                false,
            ),
            (
                serde_json::json!({"kind":"script","script":"echo hi"}),
                false,
            ),
            (
                serde_json::json!({"kind":"command","command":"test"}),
                false,
            ),
        ] {
            let task: Task = serde_json::from_value(task).unwrap();
            assert_eq!(step_output_allowed(&task), allowed);
        }
    }

    #[test]
    fn enforce_the_worker_method_and_payload_limits_before_dispatch() {
        let http = |method: &str, body: &str| Task::Http {
            method: method.into(),
            url: "https://example.org".into(),
            body: body.into(),
        };
        validate_task(&http("", "")).unwrap();
        validate_task(&http("post", &"x".repeat(MAX_TEXT))).unwrap();
        assert!(validate_task(&http("patch", &"x".repeat(MAX_TEXT + 1))).is_err());
        assert!(validate_task(&http("HEAD", "unexpected")).is_err());
        assert!(validate_task(&http("TRACE", "")).is_err());
        assert!(
            validate_task(&Task::Command {
                command: "run --other".into()
            })
            .is_err()
        );
        assert!(
            validate_task(&Task::Script {
                script: "  ".into()
            })
            .is_err()
        );
    }
}
