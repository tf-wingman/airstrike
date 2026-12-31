use super::*;
use serde_json::json;

pub(crate) fn campaign() -> Campaign {
    serde_json::from_value(json!({
        "run_id":"run1","test_revision":"tests-3","source_revision":"app-2",
        "cases":[{
            "schema_version":1,"id":"rename","revision":3,"title":"Rename","suite_id":"docs",
            "variants":[{"id":"viewer","inputs":{"reply":403}}],
            "steps":[{"id":"read","captures":["key"]},{"id":"request","checks":[
                {"id":"status","comparison":"eq","expected":{"$input":"reply"}}
            ]}]
        }],
        "bindings":[{"case_id":"rename","revision":3,"variant_id":"viewer",
            "profile_id":"api","native_id":"test_api.py::test_rename","check_ids":["status"]}],
        "profiles":[{"schema_version":1,"id":"api","runner":"pytest"}],
        "targets":[Target::local("app-2")],
        "selected":[{"case_id":"rename","variant_id":"viewer"}],"limits":{}
    }))
    .unwrap()
}

pub(crate) fn observation() -> ManualObservation {
    ManualObservation {
        case_id: "rename".into(),
        revision: 3,
        variant_id: "viewer".into(),
        target: "local".into(),
        attempt: 1,
        check_id: "status".into(),
        observer: "reviewer".into(),
        time: Utc::now(),
        action: "Inspect status".into(),
        actual: json!(403),
        evidence: "screenshot".into(),
        judgment: Some(true),
    }
}
