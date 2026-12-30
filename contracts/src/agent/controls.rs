//! A direct action must consume the entire human request. No search through
//! attachments, quoted examples, instructions to the model or substrings.

use super::ChatAction;

impl ChatAction {
    /// Recognize a request before a control has been selected. This alone
    /// does not establish that the selected control matches the request.
    pub fn from_request(content: &str) -> Option<Self> {
        parse(content, None)
    }

    /// Match a direct request to the kind of control picked in the client.
    /// The server must also validate its identity, state, revision and access.
    pub fn for_view(content: &str, kind: &str) -> Option<Self> {
        parse(content, Some(kind))
    }
}

fn parse(content: &str, kind: Option<&str>) -> Option<ChatAction> {
    use ChatAction::*;

    if !matches!(
        kind,
        None | Some(
            "cell" | "row" | "host" | "resource" | "case" | "agent" | "campaign" | "program"
        )
    ) {
        return None;
    }
    let text = content.split_whitespace().collect::<Vec<_>>().join(" ");
    if !text.is_ascii() {
        return None;
    }
    // Slash commands remain case sensitive, just like the chat mode parser.
    let text = text
        .strip_prefix("/edit ")
        .unwrap_or(&text)
        .to_ascii_lowercase();
    let text = text.strip_suffix(['!', '.']).unwrap_or(&text).trim_end();
    let text = text
        .strip_prefix("please, ")
        .or_else(|| text.strip_prefix("please "))
        .or_else(|| text.strip_prefix("kindly "))
        .unwrap_or(text);
    let text = text
        .strip_suffix(", please")
        .or_else(|| text.strip_suffix(" please"))
        .unwrap_or(text);
    let (verb, rest) = text.split_once(' ')?;
    let matrix = [" in this matrix", " in the matrix", " in this spec matrix"]
        .into_iter()
        .find_map(|suffix| rest.strip_suffix(suffix));
    let rest = matrix.unwrap_or(rest);
    let (action, object) = match verb {
        "enable" | "tick" | "check" => (Enable, rest),
        "disable" | "untick" | "uncheck" => (Disable, rest),
        "turn" | "switch" | "toggle" | "set" => {
            if let Some(what) = rest
                .strip_prefix("on ")
                .or_else(|| rest.strip_suffix(" on"))
            {
                (Enable, what)
            } else if let Some(what) = rest
                .strip_prefix("off ")
                .or_else(|| rest.strip_suffix(" off"))
            {
                (Disable, what)
            } else if verb == "toggle" {
                (Toggle, rest)
            } else {
                return None;
            }
        }
        _ => return None,
    };
    let noun = match object {
        "it" | "this" | "that" => "",
        _ => ["this ", "that ", "the selected ", "the highlighted "]
            .into_iter()
            .find_map(|prefix| object.strip_prefix(prefix))?,
    };
    let required = match noun {
        "" | "one" | "button" | "control" | "setting" | "option" | "toggle" | "switch" | "box"
        | "checkbox" | "check box" | "tick box" => None,
        "cell" | "matrix cell" => Some("cell"),
        "row" | "configuration" | "variant" => Some("row"),
        "case" | "test case" => Some("case"),
        "host" | "resource" | "agent" | "campaign" | "program" => Some(noun),
        _ => return None,
    };
    // "Check this Host" is a request to inspect it, not permission to enable it.
    if (matrix.is_some() || verb == "check")
        && !matches!(required.or(kind), None | Some("cell" | "row"))
    {
        return None;
    }
    if required.is_some() && kind.is_some() && required != kind {
        return None;
    }
    Some(action)
}

#[cfg(test)]
mod tests {
    use super::ChatAction;

    #[test]
    fn explicit_requests_match_the_web_client_for_each_kind() {
        let examples: Vec<(Option<ChatAction>, String, String)> = serde_json::from_str(
            include_str!("../../../clients/web/src/features/agents/controlRequests.json"),
        )
        .unwrap();
        for (action, accepts, request) in examples {
            assert_eq!(ChatAction::from_request(&request), action, "{request:?}");
            for kind in [
                "cell", "row", "host", "resource", "case", "agent", "campaign", "program",
            ] {
                let valid = accepts == "*" || accepts.split_whitespace().any(|k| k == kind);
                let expected = if valid { action } else { None };
                assert_eq!(
                    ChatAction::for_view(&request, kind),
                    expected,
                    "{kind} {request:?}"
                );
            }
            for kind in ["", "matrix", "run", "job", "unknown"] {
                assert_eq!(
                    ChatAction::for_view(&request, kind),
                    None,
                    "{kind} {request:?}"
                );
            }
        }
    }
}
