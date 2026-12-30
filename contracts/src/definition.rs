use super::*;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::collections::BTreeMap;
use uuid::Uuid;

mod case_links;
mod changes;
pub use changes::{CellState, ChangeKind, MatrixChange, matrix_changes};
mod coordinates;
pub use coordinates::{CoordinateBuilder, CoordinateIndex};
mod decode;
mod generate;
pub use generate::{generate_product, supported_coordinates};
mod pages;
mod product;
mod profiles;
pub use profiles::{MatrixProfiles, ProfileMatches};

/// Collection limits shared by the JSON reader and in-memory validation.
pub mod definition_limits;
use definition_limits::*;

// Decode only named fields. Attributed collections preserve the original
// wire shape when provenance is absent, including in frozen plan digests.
macro_rules! declaration {
    ($name:ident { $($fields:tt)* }) => {
        declaration!(@decode [] #[serde(default)] $name { $($fields)* });
    };
    (attributed $name:ident { $($fields:tt)* }) => {
        declaration!(@decode [origin] #[serde(default)] $name { $($fields)* });
    };
    (required $name:ident { $($fields:tt)* }) => {
        declaration!(@decode [] $name { $($fields)* });
    };
    (@decode [$($origin:ident)?] $(#[$attr:meta])* $name:ident { $($(#[serde($($field_attr:tt)*)])* $(#[ts($($ts_attr:tt)*)])? $field:ident: $ty:ty),* $(,)? }) => {
        #[derive(Debug, Clone, Default, Serialize, PartialEq, TS)]
        pub struct $name {
            $(
                // Treat missing provenance in existing records as manual.
                #[serde(skip_serializing_if = "Option::is_none")]
                #[ts(optional)]
                pub $origin: Option<Origin>,
            )?
            $($(#[serde($($field_attr)*)])* $(#[ts($($ts_attr)*)])? pub $field: $ty),*
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
                #[derive(Default, Deserialize)]
                #[serde(deny_unknown_fields)]
                $(#[$attr])*
                struct Fields {
                    $($origin: Option<Origin>,)?
                    $($(#[serde($($field_attr)*)])* $field: $ty),*
                }
                let Fields { $($origin,)? $($field),* } = decode::object(input)?;
                Ok(Self { $($origin,)? $($field),* })
            }
        }
    };
}

pub type Labels = BTreeMap<String, String>;
pub type Filters = BTreeMap<String, Vec<String>>;
pub type Quantities = BTreeMap<String, u32>;

choice!(Access {
    Viewer,
    Operator,
    Owner
});
choice!(Transport { Local, Ssh });
choice!(Origin {
    Manual,
    Inferred,
    Approved
});
choice!(CellIntent {
    Off,
    Required,
    NotApplicable
});
choice!(Expectation {
    Allow,
    Refuse,
    NotApplicable,
    Unspecified
});
choice!(Field {
    ExitCode,
    Stdout,
    Stderr,
    HttpStatus,
    Body,
    Json,
    DurationMs,
    Status,
    Grade
});
choice!(Comparison {
    Equals,
    Contains,
    Matches,
    LessOrEqual,
    GreaterOrEqual,
    NotContains,
    NotEquals,
    Exists
});
choice!(Provider { Codex, Opencode });
choice!(Coverage {
    Exhaustive,
    Pairwise,
    Boundary,
    Regression,
    Risk,
    Change
});
choice!(ProgramKind {
    Collector,
    Parser,
    Renderer,
    Recovery
});
choice!(AgentRole {
    Coordinator,
    Discovery,
    Specification,
    CaseAuthor,
    ProgramAuthor,
    TestDriver,
    Judge,
    Analyst,
    Solver,
    IncidentReviewer
});

record!(Me {
    id: Uuid,
    name: String,
    admin: bool
});
record!(Target {
    id: Uuid, name: String, description: String, source: String, source_revision: String,
    revision: i32, access: Access, archived: bool, created_at: DateTime<Utc>, updated_at: DateTime<Utc>
});
record!(CreateTarget {
    name: String,
    description: String,
    source: String,
    source_revision: String
});
record!(UpdateTarget {
    revision: i32,
    name: String,
    description: String,
    source: String,
    source_revision: String,
    archived: bool
});
record!(TargetDetail {
    target: Target,
    definition: Definition
});
declaration!(required SaveDefinition {
    revision: i32,
    definition: Definition,
    reason: String
});
record!(Revision { revision: i32, reason: String, actor: String, created_at: DateTime<Utc>, digest: String });
declaration!(Definition {
    #[serde(deserialize_with = "decode::list::<_, _, HOSTS>")]
    hosts: Vec<Host>,
    #[serde(deserialize_with = "decode::list::<_, _, RESOURCES>")]
    resources: Vec<Resource>,
    #[serde(deserialize_with = "decode::list::<_, _, DIMENSIONS>")]
    dimensions: Vec<Dimension>,
    // Keep pre-matrix definitions byte-compatible in frozen plan digests.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde(deserialize_with = "decode::list::<_, _, MATRICES>")]
    matrices: Vec<SpecMatrix>,
    #[serde(deserialize_with = "decode::list::<_, _, EXCLUSIONS>")]
    exclusions: Vec<Exclusion>,
    #[serde(deserialize_with = "decode::list::<_, _, ACTIONS>")]
    actions: Vec<Action>,
    #[serde(deserialize_with = "decode::list::<_, _, BEHAVIORS>")]
    behaviors: Vec<Behavior>,
    #[serde(deserialize_with = "decode::list::<_, _, CASES>")]
    cases: Vec<TestCase>,
    #[serde(deserialize_with = "decode::list::<_, _, CAMPAIGNS>")]
    campaigns: Vec<Campaign>,
    #[serde(deserialize_with = "decode::list::<_, _, AGENTS>")]
    agents: Vec<Agent>,
    #[serde(deserialize_with = "decode::list::<_, _, PROGRAMS>")]
    programs: Vec<Program>,
});

declaration!(attributed Host {
    key: String,
    name: String,
    binding: String,
    transport: Transport,
    platform: String,
    architecture: String,
    labels: Labels,
    capacity: Quantities,
    disabled: bool,
    build: bool,
    test: bool,
    parallelism: u32,
    notes: String
});
declaration!(attributed Resource {
    key: String,
    name: String,
    kind: String,
    #[serde(deserialize_with = "decode::list::<_, _, HOSTS>")]
    hosts: Vec<String>,
    capacity: u32,
    unit: String,
    disabled: bool,
    notes: String
});
record!(Binding {
    key: String, name: String, transport: Transport, platform: String, architecture: String,
    commands: Vec<String>, origins: Vec<String>, browser: bool, sandbox: bool, enabled: bool
});
record!(ProbeRequest { host: String });
record!(ProbeResult {
    host: String, available: bool, message: String, platform: String, architecture: String,
    observed_at: DateTime<Utc>
});
declaration!(attributed Dimension {
    key: String,
    name: String,
    #[serde(deserialize_with = "decode::list::<_, _, DIMENSION_VALUES>")]
    values: Vec<String>
});
declaration!(attributed SpecMatrix {
    key: String,
    name: String,
    description: String,
    #[serde(deserialize_with = "decode::list::<_, _, DIMENSIONS>")]
    dimensions: Vec<String>,
    #[serde(deserialize_with = "decode::filters")]
    values: Filters,
    // An absent or empty list preserves the unrestricted domain and the
    // original serialized shape of previously accepted plans.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde(deserialize_with = "decode::list::<_, _, MATRIX_PROFILES>")]
    profiles: Vec<MatrixProfile>,
    #[serde(deserialize_with = "decode::list::<_, _, MATRIX_COLUMNS>")]
    columns: Vec<String>,
    // Omission retains the historical, handpicked row semantics.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "decode::present")]
    #[ts(optional)]
    product: Option<MatrixProduct>,
    #[serde(deserialize_with = "decode::list::<_, _, MATRIX_VARIANTS>")]
    variants: Vec<MatrixVariant>
});
declaration!(required MatrixProfile {
    #[serde(default)]
    name: String,
    #[serde(deserialize_with = "decode::filters")]
    when: Filters
});
declaration!(MatrixVariant {
    #[serde(deserialize_with = "decode::map::<_, _, DIMENSIONS>")]
    config: Labels,
    // Missing cells are undecided. An explicit Off is a durable decision.
    #[serde(deserialize_with = "decode::map::<_, _, MATRIX_COLUMNS>")]
    cells: BTreeMap<String, CellIntent>
});

// In an explicit row an absent cell means undecided. Product cells need
// to distinguish an explicit undecided decision from inheriting a default.
choice!(ProductIntent {
    Undecided,
    Required,
    Off,
    NotApplicable
});
declaration!(CellExpectation {
    text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "decode::list::<_, _, BEHAVIORS>")]
    behaviors: Vec<String>
});
declaration!(ProductCell {
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "decode::present")]
    #[ts(optional)]
    intent: Option<ProductIntent>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "decode::present")]
    #[ts(optional)]
    expected: Option<CellExpectation>
});
declaration!(required ProductRow {
    #[serde(deserialize_with = "decode::map::<_, _, DIMENSIONS>")]
    config: Labels,
    #[serde(deserialize_with = "decode::map::<_, _, MATRIX_COLUMNS>")]
    cells: BTreeMap<String, ProductCell>
});
declaration!(required MatrixProduct {
    default: ProductIntent,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "decode::map::<_, _, MATRIX_COLUMNS>")]
    columns: BTreeMap<String, ProductCell>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "product::read", serialize_with = "product::write")]
    #[ts(as = "Vec<ProductRow>")]
    overrides: BTreeMap<Labels, BTreeMap<String, ProductCell>>
});
declaration!(required MatrixPageRequest {
    revision: i32,
    matrix: String,
    offset: u64,
    limit: u32,
    #[serde(default, deserialize_with = "decode::filters")]
    when: Filters,
    #[serde(default, deserialize_with = "decode::list::<_, _, MATRIX_COLUMNS>")]
    columns: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "decode::present")]
    #[ts(optional)]
    focus: Option<Labels>
});
declaration!(required MatrixDraftPage {
    definition: Definition,
    query: MatrixPageRequest
});
declaration!(required MatrixProductRequest {
    revision: i32,
    matrix: String,
    default: ProductIntent
});
record!(MatrixProductPreview {
    revision: i32,
    matrix: SpecMatrix,
    totals: MatrixTotals,
    added: u64
});
declaration!(required ProductCaseQuery {
    revision: i32,
    #[serde(default)]
    matrix: String,
    #[serde(default)]
    case: String,
    offset: u64
});
record!(ProductCaseLink {
    matrix: String,
    case: String,
    behavior: String,
    // Only a unique match is safe to link directly to an individual cell.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    config: Option<Labels>
});
record!(ProductCasePage {
    revision: i32,
    offset: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    next_offset: Option<u64>,
    links: Vec<ProductCaseLink>
});
record!(MatrixTotals {
    rows: u64,
    required: u64,
    off: u64,
    not_applicable: u64,
    undecided: u64
});
record!(MatrixPage {
    revision: i32,
    matrix: String,
    offset: u64,
    total: u64,
    // Counts for the filtered coordinates and requested columns, across pages.
    totals: MatrixTotals,
    // Full saved scope, omitted when a filtered view is the only exact count.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    matrix_totals: Option<MatrixTotals>,
    columns: Vec<String>,
    rows: Vec<ProductRow>
});
declaration!(required MatrixCellEdit {
    matrix: String,
    #[serde(deserialize_with = "decode::map::<_, _, DIMENSIONS>")]
    config: Labels,
    column: String,
    #[serde(deserialize_with = "Option::deserialize")]
    from: Option<CellIntent>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "decode::present")]
    #[ts(optional)]
    intent: Option<ProductIntent>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "decode::present")]
    #[ts(optional)]
    expected: Option<CellExpectation>,
    #[serde(default)]
    reset_expected: bool
});
declaration!(required SaveMatrixCells {
    revision: i32,
    reason: String,
    #[serde(deserialize_with = "decode::list::<_, _, MATRIX_COLUMNS>")]
    edits: Vec<MatrixCellEdit>
});
declaration!(Exclusion {
    key: String,
    #[serde(deserialize_with = "decode::filters")]
    when: Filters,
    reason: String,
    invalid: bool
});
declaration!(Action {
    key: String,
    name: String,
    description: String,
    precondition: String,
    origin: Origin,
    source: String
});
declaration!(Behavior {
    key: String,
    action: String,
    name: String,
    description: String,
    #[serde(deserialize_with = "decode::filters")]
    when: Filters,
    expectation: Expectation,
    check: Matcher,
    origin: Origin,
    source: String,
    critical: bool
});
declaration!(Matcher {
    field: Field,
    comparison: Comparison,
    value: String,
    pointer: String,
    judge: String,
    rubric: String
});
declaration!(TestCase {
    key: String,
    name: String,
    description: String,
    #[serde(deserialize_with = "decode::filters")]
    when: Filters,
    tags: Vec<String>,
    labels: Labels,
    claims: Quantities,
    #[serde(deserialize_with = "decode::list::<_, _, HOSTS>")]
    hosts: Vec<String>,
    #[serde(deserialize_with = "decode::list::<_, _, CASES>")]
    requires: Vec<String>,
    build: String,
    fixture: String,
    #[serde(deserialize_with = "decode::list::<_, _, STEPS>")]
    steps: Vec<Step>,
    trials: u32,
    min_pass: u32,
    exclusive: bool,
    disabled: bool,
    origin: Origin,
    source: String
});
// Missing task data must never turn an imported step into a successful echo.
declaration!(required Step {
    key: String,
    #[serde(default)]
    name: String,
    action: String,
    #[serde(default, deserialize_with = "decode::list::<_, _, BEHAVIORS>")]
    behaviors: Vec<String>,
    #[serde(default, deserialize_with = "decode::list::<_, _, STEPS>")]
    requires: Vec<String>,
    #[serde(default)]
    timeout_ms: u32,
    task: Task,
    #[serde(default)]
    parser: String,
});

#[test]
fn imports_require_a_real_task() {
    let parse = serde_json::from_str::<Step>;
    assert!(parse(r#"{"key":"a","action":"act"}"#).is_err());
    assert!(parse(r#"{"key":"a","action":"act","task":["command","build"]}"#).is_err());
    assert!(parse(r#"{"key":"a","action":"act","task":["echo",""]}"#).is_err());
    assert!(parse(r#"{"key":"a","action":"act","task":{"kind":"echo","text":""}}"#).is_ok());
}

// A dimension selects among named grants. Neither keys nor arguments are
// templated, and an unmatched selection never falls back to a command.
declaration!(required CommandRoute {
    command: String,
    #[serde(deserialize_with = "decode::filters")]
    when: Filters
});

// Internally tagged enums also accept positional sequences by default.
// Keep one variant list for Step imports and standalone worker requests.
macro_rules! tasks {
    ($(#[$attr:meta])* pub enum $name:ident {
        $($kind:ident { $($(#[$field_attr:meta])* $field:ident: $ty:ty),* $(,)? }),* $(,)?
    }) => {
        /// Operator-owned command bindings are the only way to invoke preinstalled
        /// host executables. Untrusted scripts always require a separate sandbox.
        #[derive(Debug, Clone, Serialize, PartialEq, TS)]
        $(#[$attr])*
        pub enum $name {
            $($kind { $($field: $ty),* }),*
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
                #[derive(Deserialize)]
                $(#[$attr])*
                enum Fields {
                    $($kind { $($(#[$field_attr])* $field: $ty),* }),*
                }
                Ok(match decode::object(input)? {
                    $(Fields::$kind { $($field),* } => Self::$kind { $($field),* }),*
                })
            }
        }
    };
}

tasks! {
    #[serde(rename_all = "snake_case", tag = "kind", deny_unknown_fields)]
    pub enum Task {
        Echo {
            text: String,
            #[serde(default)]
            delay_ms: u32,
        },
        Command {
            command: String,
        },
        CommandMap {
            #[serde(deserialize_with = "decode::list::<_, _, COMMAND_ROUTES>")]
            routes: Vec<CommandRoute>,
        },
        Http {
            url: String,
            #[serde(default)]
            method: String,
            #[serde(default)]
            body: String,
        },
        Browser {
            url: String,
            #[serde(deserialize_with = "decode::list::<_, _, BROWSER_OPERATIONS>")]
            steps: Vec<Value>,
            #[serde(default)]
            screenshot: bool,
        },
        Script {
            script: String,
        },
        Agent {
            agent: String,
            goal: String,
            rationale: String,
        },
    }
}

impl Default for Task {
    fn default() -> Self {
        Self::Echo {
            text: String::new(),
            delay_ms: 0,
        }
    }
}

declaration!(attributed Campaign {
    key: String,
    name: String,
    description: String,
    #[serde(deserialize_with = "decode::list::<_, _, CASES>")]
    cases: Vec<String>,
    #[serde(deserialize_with = "decode::list::<_, _, BEHAVIORS>")]
    behaviors: Vec<String>,
    #[serde(deserialize_with = "decode::filters")]
    when: Filters,
    policy: Coverage,
    retired: bool
});
declaration!(Agent {
    key: String,
    name: String,
    role: AgentRole,
    provider: Provider,
    model: String,
    effort: String,
    instructions: String,
    disabled: bool
});
declaration!(attributed Program {
    key: String,
    name: String,
    kind: ProgramKind,
    parent: String,
    content: String,
    active: bool
});
record!(ProgramRole {
    key: String,
    name: String,
    description: String,
    caller: String,
    ownership: String,
    kind: String,
    content: String,
    digest: String
});
record!(Catalog { roles: Vec<ProgramRole> });

#[test]
fn optional_provenance_keeps_historical_wire_shapes() {
    use serde_json::{from_value, json, to_value};
    let data = json!({
        "hosts":[{}], "resources":[{}], "dimensions":[{}],
        "campaigns":[{}], "programs":[{}]
    });
    let legacy: Definition = from_value(data).unwrap();
    let original = to_value(&legacy).unwrap();
    let mut draft = original.clone();
    for group in ["hosts", "resources", "dimensions", "campaigns", "programs"] {
        assert!(original[group][0].get("origin").is_none());
        draft[group][0]["origin"] = json!("inferred");
    }
    let tagged: Definition = from_value(draft.clone()).unwrap();
    assert_eq!(to_value(&tagged).unwrap(), draft);
    assert_ne!(digest(&legacy), digest(&tagged));
}
