//! Preflight the declarative protocol in workers/browser/src/protocol.mjs.
//! Worker-side origin grants are intentionally independent of input syntax.
use std::collections::BTreeSet;

use serde_json::Value;
use url::Url;

pub(super) fn check(initial: &Url, steps: &[Value]) -> Result<(), String> {
    let mut ids = BTreeSet::new();
    for (i, step) in steps.iter().enumerate() {
        if !valid_operation(initial, step, &mut ids) {
            return Err(format!("Invalid browser operation at position {}", i + 1));
        }
    }
    Ok(())
}

fn text(value: &Value, max: usize) -> bool {
    // Browser string lengths count UTF-16 code units.
    value
        .as_str()
        .is_some_and(|s| !s.is_empty() && s.encode_utf16().count() <= max)
}

fn selector(value: &Value) -> bool {
    if let Some(css) = value.as_str() {
        return text(value, 4096) && !css.contains(">>");
    }
    let Some(obj) = value.as_object() else {
        return false;
    };
    if text(&value["role"], 64) {
        return obj.keys().all(|k| matches!(k.as_str(), "role" | "name"))
            && obj.get("name").is_none_or(|s| text(s, 4096));
    }
    obj.len() == 1
        && ["label", "text", "placeholder", "test_id"]
            .iter()
            .any(|&k| text(&value[k], 4096))
}

fn valid_operation<'a>(initial: &Url, step: &'a Value, ids: &mut BTreeSet<&'a str>) -> bool {
    let Some(fields) = step.as_object() else {
        return false;
    };
    let op = step["op"].as_str().unwrap_or_default();
    let allowed: &[&str] = match op {
        "click" | "visible" | "hidden" | "media" => &["selector", "nth"],
        "fill" | "text" => &["selector", "nth", "value"],
        "press" => &["selector", "nth", "key"],
        "upload" => &["selector", "nth", "file"],
        "goto" => &["url"],
        "url" => &["value"],
        _ => return false,
    };
    if fields.keys().any(|k| {
        !matches!(k.as_str(), "op" | "id" | "timeout_ms") && !allowed.contains(&k.as_str())
    }) {
        return false;
    }
    if let Some(value) = fields.get("id") {
        let Some(id) = value.as_str() else {
            return false;
        };
        if !(1..=64).contains(&id.len())
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
            || !ids.insert(id)
        {
            return false;
        }
    }
    if let Some(value) = fields.get("timeout_ms")
        && !matches!(value.as_u64(), Some(1..=120000))
    {
        return false;
    }
    if allowed.contains(&"selector")
        && (op != "press" || fields.contains_key("selector"))
        && !selector(&step["selector"])
    {
        return false;
    }
    if let Some(nth) = fields.get("nth")
        && (!fields.contains_key("selector")
            || !matches!(nth.as_u64(), Some(0..=9_007_199_254_740_991)))
    {
        return false;
    }
    match op {
        "goto" => {
            text(&step["url"], 16384)
                && initial
                    .join(step["url"].as_str().unwrap_or_default())
                    .is_ok_and(|url| {
                        matches!(url.scheme(), "http" | "https")
                            && url.username().is_empty()
                            && url.password().is_none()
                    })
        }
        "press" => text(&step["key"], 128),
        "upload" => step["file"].as_str().is_some_and(|file| {
            (1..=240).contains(&file.len())
                && !file.starts_with(['.', ' '])
                && file
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_. -".contains(&b))
        }),
        "fill" if step["value"] == "" => true,
        "url" | "text" | "fill" => text(&step["value"], 65536),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn allow_locator_variants_and_reject_ambiguous_fields() {
        let initial = Url::parse("https://example.org/").unwrap();
        let steps = [
            json!({"op":"goto","url":"./app"}),
            json!({"op":"fill","selector":{"label":"Search"},"value":""}),
            json!({"op":"press","key":"Enter"}),
            json!({"op":"click","selector":{"role":"button","name":"Submit"},"nth":0}),
            json!({"op":"url","value":"/confirmation"}),
            json!({"op":"upload","selector":"input","file":"image 1.png"}),
        ];
        check(&initial, &steps).unwrap();
        for step in [
            json!({"op":"fill","selector":"input"}),
            json!({"op":"fill","selector":"input","value":"sample","data_only":true}),
            json!({"op":"click","selector":"button","value":"x"}),
            json!({"op":"visible","selector":{"text":"x","label":"y"}}),
            json!({"op":"press","nth":0,"key":"Enter"}),
            json!({"op":"upload","selector":"input","file":"../sample"}),
            json!({"op":"goto","url":"file:///tmp"}),
            json!({"op":"click","selector":"a","timeout_ms":0}),
            json!({"op":"unknown"}),
        ] {
            assert!(check(&initial, &[step]).is_err());
        }
        let step = json!({"op":"hidden","selector":"button","id":"check"});
        assert!(check(&initial, &[step.clone(), step]).is_err());
    }
}
