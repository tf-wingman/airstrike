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

impl Context {
    /// The filter on the results table is independent of the expanded row.
    /// For a procedure the object ID names the source, not the execution.
    pub fn assignment(&self) -> crate::Result<Option<(&str, &str, &str)>> {
        let id = self.filters.get("assignment_case").unwrap_or(&self.case_id);
        let target = self
            .filters
            .get("assignment_target")
            .unwrap_or(&self.object_id);
        if !self.case_id.is_empty() && id != &self.case_id {
            return Err(crate::Error::conflict(
                "The selected case changed. Reload the run.",
            ));
        }
        Ok((!id.is_empty() && !self.variant.is_empty()).then_some((id, &self.variant, target)))
    }

    pub fn run_revision(&self, run: &serde_json::Value) -> crate::Result<String> {
        let revision = run["test_revision"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| crate::Error::conflict("The run has no test revision."))?;
        if !self.revision.is_empty() && revision != self.revision {
            return Err(crate::Error::conflict(
                "The selected test revision differs from the run. Reload the run.",
            ));
        }
        Ok(revision.to_owned())
    }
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
    for dimension in bytes[16..24].as_chunks::<4>().0 {
        let size = u32::from_be_bytes(*dimension);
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
    fn a_run_uses_the_expanded_row_and_its_frozen_test_revision() {
        let mut c = Context::default();
        assert!(c.assignment().unwrap().is_none());
        c.case_id = "edit".into();
        c.variant = "V2".into();
        c.object_id = "host1".into();
        c.filters.insert("target".into(), "host2".into());
        assert_eq!(c.assignment().unwrap(), Some(("edit", "V2", "host1")));
        c.filters
            .insert("assignment_case".into(), "journey.save".into());
        assert!(c.assignment().is_err());
        c.case_id.clear();
        c.object_id = "save".into();
        c.filters.insert("assignment_target".into(), "host3".into());
        assert_eq!(
            c.assignment().unwrap(),
            Some(("journey.save", "V2", "host3"))
        );
        c.filters.insert("assignment_target".into(), String::new());
        assert_eq!(c.assignment().unwrap(), Some(("journey.save", "V2", "")));
        let run = json!({"test_revision":"a".repeat(40)});
        assert_eq!(c.run_revision(&run).unwrap(), "a".repeat(40));
        c.revision = "b".repeat(40);
        assert!(c.run_revision(&run).is_err());
    }

    #[test]
    fn same_request_requires_the_same_context_and_image() {
        let mut msg = message();
        let original = msg.digest().unwrap();
        assert_eq!(original, msg.digest().unwrap());
        msg.context.variant = "V1".into();
        assert_ne!(original, msg.digest().unwrap());
        msg.context.variant = "V2".into();
        msg.image_data_url = Some("data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=".to_owned());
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
