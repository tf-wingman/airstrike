//! Only these worker protocol values cross a host boundary. An invocation
//! contains no command line, environment, credentials, or worker configuration.

use airstrike_model::Task;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Maximum decoded length of a single build or fixture handoff.
pub const MAX_INPUT_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Probe {
    pub identity: String,
    pub os: String,
    pub arch: String,
    pub cpu_count: u32,
    pub commands: Vec<String>,
    pub browser: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Invocation {
    pub target_id: Uuid,
    pub attempt_id: Uuid,
    pub step_id: String,
    pub task: Task,
    pub timeout_ms: u64,
    /// Verified build and fixture evidence from this attempt. Omitting the
    /// empty list preserves the digest of existing deliveries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<WorkerFile>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WorkerLog {
    pub stream: String,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeState {
    /// Observed a complete response. Only the case matcher can score it.
    Completed,
    /// A policy or missing capability prevented dispatch.
    Blocked,
    Error,
    Aborted,
    /// Reconcile effects and ownership before releasing or retrying this job.
    Uncertain,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    pub state: OutcomeState,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub http_status: Option<u16>,
    pub data: serde_json::Value,
    pub message: String,
    pub duration_ms: u64,
    pub files: Vec<WorkerFile>,
}

impl Outcome {
    fn new(state: OutcomeState, message: &str) -> Self {
        Self {
            state,
            exit_code: None,
            stdout: String::new(),
            stderr: String::new(),
            http_status: None,
            data: serde_json::Value::Null,
            message: message.into(),
            duration_ms: 0,
            files: vec![],
        }
    }

    pub fn completed() -> Self {
        Self::new(OutcomeState::Completed, "")
    }

    pub fn blocked(message: &str) -> Self {
        Self::new(OutcomeState::Blocked, message)
    }

    pub fn error(message: &str) -> Self {
        Self::new(OutcomeState::Error, message)
    }

    pub fn uncertain(message: &str) -> Self {
        Self::new(OutcomeState::Uncertain, message)
    }

    pub fn aborted(message: &str) -> Self {
        Self::new(OutcomeState::Aborted, message)
    }

    const GAP: &str = "Live log incomplete. Inspect the saved observation.";

    pub(crate) fn has_log_gap(&self) -> bool {
        self.message.ends_with(Self::GAP)
    }

    /// Preserve the product observation when a live log segment is missing.
    pub fn note_log_gap(&mut self) {
        if !self.has_log_gap() {
            if !self.message.is_empty() {
                self.message.push(' ');
            }
            self.message.push_str(Self::GAP);
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct WorkerFile {
    pub name: String,
    pub media_type: String,
    #[serde(with = "binary")]
    pub data: Vec<u8>,
}

// Serde's default struct decoder also accepts positional sequences. Require
// a map for every file, including remote outcomes and stored receipts.
impl<'de> Deserialize<'de> for WorkerFile {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};

        struct FileObject;
        impl<'de> Visitor<'de> for FileObject {
            type Value = WorkerFile;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a named worker file record")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<WorkerFile, A::Error> {
                #[derive(Deserialize)]
                #[serde(remote = "WorkerFile", deny_unknown_fields)]
                struct Fields {
                    name: String,
                    media_type: String,
                    #[serde(with = "binary")]
                    data: Vec<u8>,
                }
                Fields::deserialize(MapAccessDeserializer::new(map))
            }
        }
        d.deserialize_map(FileObject)
    }
}

mod binary {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(data: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(data))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let encoded = String::deserialize(d)?;
        STANDARD.decode(encoded).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json, to_value};

    #[test]
    fn handoff_bytes_participate_in_delivery_identity_without_changing_old_requests() {
        let legacy = format!(
            r#"{{"target_id":"{}","attempt_id":"{}","step_id":"check","task":{{"kind":"command","command":"test"}},"timeout_ms":500}}"#,
            Uuid::new_v4(),
            Uuid::new_v4()
        );
        let mut request: Invocation = serde_json::from_str(&legacy).unwrap();
        assert!(request.inputs.is_empty());
        assert_eq!(serde_json::to_string(&request).unwrap(), legacy);
        let old = airstrike_model::digest(&request);
        request.inputs.push(WorkerFile {
            name: "build.bin".into(),
            media_type: "application/octet-stream".into(),
            data: vec![0, 255],
        });
        let with_input = airstrike_model::digest(&request);
        assert_ne!(old, with_input);
        let encoded = to_value(&request).unwrap();
        assert_eq!(encoded["inputs"][0]["data"], "AP8=");
        assert_eq!(
            from_value::<Invocation>(encoded).unwrap().inputs,
            request.inputs
        );
        request.inputs[0].data[1] = 0;
        assert_ne!(with_input, airstrike_model::digest(&request));
    }

    #[test]
    fn receipts_preserve_product_refusals_and_binary_evidence() {
        let mut result = Outcome::completed();
        result.exit_code = Some(1);
        result.files.push(WorkerFile {
            name: "browser.png".into(),
            media_type: "image/png".into(),
            data: vec![0, 1, 255],
        });
        let mut encoded = to_value(&result).unwrap();
        assert_eq!(encoded["state"], "completed");
        assert_eq!(encoded["files"][0]["data"], "AAH/");
        assert_eq!(from_value::<Outcome>(encoded.clone()).unwrap(), result);
        encoded["files"][0]["data"] = json!("??");
        assert!(from_value::<Outcome>(encoded).is_err());
    }

    #[test]
    fn worker_files_require_named_fields_even_inside_a_receipt() {
        let mut outcome = to_value(Outcome::completed()).unwrap();
        outcome["files"] = json!([["build.bin", "application/octet-stream", "AA=="]]);
        let reply = json!({"kind":"outcome","outcome":outcome}).to_string();
        assert!(serde_json::from_str::<crate::ssh::Response>(&reply).is_err());
        assert!(from_value::<Outcome>(outcome).is_err());
        for malformed in [
            r#"{"name":"build.bin","media_type":"application/octet-stream","data":"AA==","path":"other"}"#,
            r#"{"name":"build.bin","media_type":"application/octet-stream","data":"AA==","d\u0061ta":"AQ=="}"#,
        ] {
            assert!(serde_json::from_str::<WorkerFile>(malformed).is_err());
        }
    }

    #[test]
    fn protocol_rejects_attempts_to_supply_command_arguments() {
        let mut invocation = json!({
            "attempt_id":Uuid::new_v4(), "target_id":Uuid::new_v4(),
            "step_id":"check", "timeout_ms":500, "task":{"kind":"command", "command":"test"}
        });
        assert!(from_value::<Invocation>(invocation.clone()).is_ok());
        invocation["task"]["args"] = json!(["--help"]);
        assert!(from_value::<Invocation>(invocation).is_err());
    }
}
