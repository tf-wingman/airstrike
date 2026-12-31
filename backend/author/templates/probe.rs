// The trial inputs and observed fields are JSON text so the wrapper only
// needs the Rust standard library. Write evidence before raising an assertion.
#![allow(dead_code)]

use std::{cell::RefCell, collections::BTreeMap, env, fs, io::Write, path::PathBuf};

type Field = &'static str;
type Check = (Field, Field, Field, Option<Field>);

pub struct Probe {
    pub variant: Field,
    pub source: PathBuf,
    pub product: PathBuf,
    pub tmp: PathBuf,
    pub fixtures: PathBuf,
    native: Field,
    inputs: &'static [(Field, Field)],
    checks: &'static [Check],
    outputs: RefCell<BTreeMap<String, String>>,
}

impl Probe {
    pub fn new(
        native: Field,
        variant: Field,
        inputs: &'static [(Field, Field)],
        checks: &'static [Check],
    ) -> Self {
        let path = |key: &str, default: &str| {
            env::var_os(key)
                .map(PathBuf::from)
                .unwrap_or_else(|| default.into())
        };
        let probe = Self {
            native,
            variant,
            inputs,
            checks,
            source: path("AIRSTRIKE_SOURCE", "/source"),
            product: path("AIRSTRIKE_PRODUCT", "/product"),
            tmp: env::temp_dir().join(native),
            fixtures: PathBuf::from("/work/fixtures").join(env!("CARGO_PKG_NAME")),
            outputs: RefCell::default(),
        };
        probe.event("\"started\":true");
        fs::create_dir(&probe.tmp).unwrap();
        probe
    }

    fn event(&self, data: &str) {
        if let Some(path) = env::var_os("AIRSTRIKE_EVENTS") {
            let mut log = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .unwrap();
            writeln!(log, "{{\"native_id\":\"{}\",{data}}}", self.native).unwrap();
        }
    }

    pub fn input(&self, key: &str) -> Field {
        self.inputs
            .iter()
            .find(|x| x.0 == key)
            .expect("unknown input")
            .1
    }

    fn entry(&self, id: &str) -> Check {
        *self
            .checks
            .iter()
            .find(|x| x.0 == id)
            .expect("unbound check")
    }

    pub fn expected(&self, id: &str) -> String {
        let (_, _, expected, output) = self.entry(id);
        match output {
            Some(key) => self.outputs.borrow()[key].clone(),
            None => expected.to_owned(),
        }
    }

    pub fn string(text: &str) -> String {
        let mut encoded = String::from("\"");
        for c in text.chars() {
            match c {
                '"' => encoded.push_str("\\\""),
                '\\' => encoded.push_str("\\\\"),
                '\0'..='\u{1f}' => encoded.push_str(&format!("\\u{:04x}", c as u32)),
                _ => encoded.push(c),
            }
        }
        encoded + "\""
    }

    pub fn capture(&self, step: &str, name: &str, actual_json: &str) {
        self.outputs
            .borrow_mut()
            .insert(format!("{step}.{name}"), actual_json.into());
        self.event(&format!(
            "\"step_id\":{},\"capture\":{},\"actual\":{actual_json}",
            Self::string(step),
            Self::string(name)
        ));
    }

    pub fn check(&self, id: &str, actual_json: &str, passed: bool) {
        let step = self.entry(id).1;
        let outcome = if passed { "passed" } else { "failed" };
        self.event(&format!("\"step_id\":\"{step}\",\"check_id\":\"{id}\",\"actual\":{actual_json},\"outcome\":\"{outcome}\""));
        assert!(passed, "Observation {id} did not match");
    }

    // Rust's test harness has no runtime skip. Return from exercise after
    // this event. The executor reports this required observation as blocked.
    pub fn blocked(&self, id: &str, reason: &str) {
        let step = self.entry(id).1;
        self.event(&format!(
            "\"step_id\":\"{step}\",\"check_id\":\"{id}\",\"actual\":null,\"outcome\":\"blocked\",\"reason\":{}",
            Self::string(reason)
        ));
    }
}
