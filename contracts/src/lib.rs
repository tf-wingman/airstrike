//! Shared wire contracts for AirStrike. The SDK and all clients use these names.
//! Configuration keys are local to a Target. Persisted record IDs are UUIDs.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ts_rs::TS;

macro_rules! record {
    ($(#[$meta:meta])* $name:ident { $($(#[$attribute:meta])* $field:ident: $ty:ty),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, TS)]
        #[serde(default, deny_unknown_fields)]
        pub struct $name {
            $($(#[$attribute])* pub $field: $ty),*
        }
    };
}

macro_rules! choice {
    ($name:ident { $first:ident $(, $rest:ident)* $(,)? }) => {
        #[derive(Debug, Copy, Clone, Default, Serialize, Deserialize, PartialEq, Eq, Hash, Ord, PartialOrd, TS)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { #[default] $first, $($rest),* }

        impl $name {
            pub const ALL: &'static [Self] = &[Self::$first, $(Self::$rest),*];
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                let value = serde_json::to_value(self).map_err(|_| std::fmt::Error)?;
                f.write_str(value.as_str().ok_or(std::fmt::Error)?)
            }
        }
    };
}

/// Hash the canonical JSON representation of a versioned input. Keys are
/// sorted recursively even if another dependency enables preserve_order.
pub fn digest<T: Serialize + ?Sized>(value: &T) -> String {
    let mut data = serde_json::to_value(value).expect("wire contracts are JSON-compatible");
    data.sort_all_objects();
    hex::encode(Sha256::digest(
        serde_json::to_vec(&data).expect("valid JSON"),
    ))
}

mod agent;
pub use agent::*;
mod calibration;
pub use calibration::*;
mod definition;
pub use definition::*;
mod incident;
pub use incident::*;
mod run;
pub use run::*;
mod strict_json;
pub use strict_json::{StrictJson, strict_json};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_order_does_not_change_digest() {
        use serde_json::json;
        assert_eq!(
            digest(&json!({"a":{"y":1,"x":2},"b":3})),
            digest(&json!({"b":3,"a":{"x":2,"y":1}}))
        );
        assert_ne!(digest(&json!(["a", "b"])), digest(&json!(["b", "a"])));
    }

    #[test]
    fn reject_misspelled_fields() {
        assert!(serde_json::from_str::<Definition>(r#"{"campaign": []}"#).is_err());
        assert!(serde_json::from_str::<TestCase>(r#"{"steps":[{"time_out":123}]}"#).is_err());
    }
}
