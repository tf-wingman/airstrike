//! Freeze the user's selection before an asynchronous turn starts.

use super::edits::valid_id;
use airstrike_discovery::redact;
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Message {
    pub id: Uuid,
    pub message: String,
    pub page: String,
    pub context: Context,
    pub image_data_url: Option<String>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Context {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub case_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub suite: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub variant: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub check_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub revision: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub focused_field: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub object_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run: Option<Uuid>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub filters: BTreeMap<String, String>,
    pub dirty: bool,
    pub draft: bool,
}

impl Message {
    /// No image data enters the database. Include it in the request identity
    /// so a retry cannot substitute another view or another target.
    pub fn digest(&self) -> Result<Vec<u8>> {
        ensure!(
            matches!(self.page.as_str(), "plan" | "suites" | "runs"),
            "Open a product view."
        );
        ensure!(
            !self.message.trim().is_empty() && self.message.len() <= 12 * 1024,
            "Send a nonempty message up to 12 KiB."
        );
        let c = &self.context;
        ensure!(
            [&c.case_id, &c.suite, &c.variant, &c.check_id]
                .iter()
                .all(|id| id.is_empty() || valid_id(id)),
            "The selection contains an invalid record ID."
        );
        ensure!(
            c.revision.is_empty()
                || (c.revision.len() == 40 && c.revision.bytes().all(|b| b.is_ascii_hexdigit())),
            "Use the full Git revision from the product view."
        );
        let context = serde_json::to_string(c)?;
        ensure!(
            context.len() <= 16 * 1024,
            "Reduce the number of active filters."
        );
        ensure!(
            !self.message.contains('\0')
                && !context.contains("\\u0000")
                && redact(&self.message) == self.message
                && redact(&context) == context,
            "Remove credentials or private values before sending this message."
        );
        if let Some(image) = &self.image_data_url {
            validate_png(image)?;
        }
        Ok(Sha256::digest(serde_json::to_vec(self)?).to_vec())
    }
}

// Only a small inline PNG from the visible workspace is supported. The UI
// draws fixed labels and masked rectangles instead of capturing a window.
fn validate_png(image: &str) -> Result<()> {
    ensure!(
        image.len() <= 1024 * 1024,
        "Attach a workspace layout under 1 MiB."
    );
    let bytes = image
        .strip_prefix("data:image/png;base64,")
        .and_then(|s| STANDARD.decode(s).ok())
        .ok_or_else(|| anyhow::anyhow!("Attach the redacted workspace layout."))?;
    ensure!(
        bytes.len() >= 57
            && bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
            && bytes.ends_with(b"\0\0\0\0IEND\xaeB`\x82"),
        "Invalid workspace PNG."
    );
    for dimension in bytes[16..24].chunks_exact(4) {
        let size = u32::from_be_bytes(dimension.try_into()?);
        ensure!((1..=2048).contains(&size), "Invalid workspace layout size.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn message() -> Message {
        serde_json::from_value(json!({
            "id":Uuid::new_v4(),"page":"suites","message":"Set the name to Draft",
            "context":{"case_id":"edit","variant":"V2","focused_field":"title"}
        }))
        .unwrap()
    }

    #[test]
    fn same_request_requires_the_same_context_and_image() {
        let mut msg = message();
        let original = msg.digest().unwrap();
        assert_eq!(original, msg.digest().unwrap());
        msg.context.variant = "V1".into();
        assert_ne!(original, msg.digest().unwrap());
        msg.context.variant = "V2".into();
        msg.image_data_url = Some("data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jRZkAAAAASUVORK5CYII=".to_owned());
        assert_ne!(original, msg.digest().unwrap());
        msg.image_data_url = Some("file:///workspace.png".into());
        assert!(msg.digest().is_err());
        msg.image_data_url = Some("data:image/png;base64,ZmFrZQ==".into());
        assert!(msg.digest().is_err());
    }

    #[test]
    fn reject_secrets_paths_and_non_product_context() {
        let mut msg = message();
        msg.context.case_id = "../profiles/run".into();
        assert!(msg.digest().is_err());
        msg.context = Context::default();
        msg.page = "profile".into();
        assert!(msg.digest().is_err());
        msg.page = "runs".into();
        msg.message = "Show token=private".into();
        assert!(msg.digest().is_err());
        msg.message = "Explain the report".into();
        msg.context
            .filters
            .insert("password".into(), "private".into());
        assert!(msg.digest().is_err());
    }
}
