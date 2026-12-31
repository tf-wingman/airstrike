//! Stage outputs have separate write authorities. A single Git ref update publishes
//! all groups, with a commit per suite, linked procedure or native runner profile.
use super::state::{Assignment, Kind};
use airstrike_repo::{Change, Repo};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

use Kind::*;

pub(super) const SOFTWARE: &str = "inventories/software.json";
pub(super) const EXISTING: &str = "inventories/existing.json";
pub(super) const ASSESSMENT: &str = "analysis/assessment.json";
pub(super) const PLAN: &str = "scope/plan.json";
pub(super) const MAINTENANCE: &str = "analysis/maintenance.json";
const DESIGN: &str = "inventories/design.json";

/// Snapshot input paths double as optimistic locks. The independent inventories
/// never receive one another's output or the prior test workspace.
pub(super) fn inputs(stage: Kind) -> &'static [&'static str] {
    match stage {
        Understand | Inspect => &[],
        Scope => &[SOFTWARE, ASSESSMENT, EXISTING, PLAN],
        Describe => &[
            SOFTWARE,
            ASSESSMENT,
            EXISTING,
            PLAN,
            DESIGN,
            "cases",
            "suites",
            "procedures",
            "fixtures",
        ],
        Implement => &[
            SOFTWARE,
            ASSESSMENT,
            EXISTING,
            PLAN,
            DESIGN,
            "cases",
            "suites",
            "procedures",
            "profiles",
            "bindings",
            "templates",
            "fixtures",
            "tests",
        ],
        Maintain => &[
            SOFTWARE,
            ASSESSMENT,
            PLAN,
            "cases",
            "suites",
            "procedures",
            "fixtures",
            "bindings",
            MAINTENANCE,
        ],
    }
}

pub(super) fn permits_input(stage: Kind, path: &str) -> bool {
    inputs(stage)
        .iter()
        .any(|&p| path == p || path.split_once('/').is_some_and(|(dir, _)| dir == p))
}

#[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
enum Group {
    Inventory,
    Support,
    Suite(String),
    Profile(String),
    Procedure(String),
    Index,
    Report,
}

impl Group {
    fn message(&self, item: &Assignment) -> String {
        let summary = match self {
            Self::Inventory => match item.stage {
                Understand => "Assess product operations and record evidence",
                Inspect => "Record the available testing evidence",
                Scope => "Select obligations and record scope decisions",
                Maintain => "Propose follow-up work for affected cases",
                _ => unreachable!(),
            }
            .to_owned(),
            Self::Suite(id) => format!("Describe draft cases for {id}"),
            Self::Profile(id) => format!("Implement tests and bind the {id} profile"),
            Self::Procedure(id) => format!("Link case steps in procedure {id}"),
            Self::Support => "Supply shared test support".into(),
            Self::Report => "Define the product report template".into(),
            Self::Index => "Index the generated case descriptions".into(),
        };
        format!("{summary} [assignment {}]", item.id)
    }
}

fn id(value: &str) -> Result<String> {
    ensure!(
        !value.is_empty()
            && value.len() <= 128
            && !value.starts_with('.')
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)),
        "Invalid record ID"
    );
    Ok(value.to_owned())
}

fn group(kind: Kind, path: &str, body: &str) -> Result<Group> {
    ensure!(
        !path.contains([':', '\\'])
            && !path.chars().any(char::is_control)
            && !path.split('/').any(|s| s.is_empty() || s.starts_with('.'))
            && !body.contains('\0'),
        "Invalid asset"
    );
    let parts: Vec<_> = path.split('/').collect();
    let suffix = path.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
    let record = |name: &str| -> Result<String> {
        id(name
            .strip_suffix(".json")
            .context("Expected a JSON record")?)
    };
    Ok(match (kind, path) {
        (Understand, SOFTWARE | ASSESSMENT)
        | (Inspect, EXISTING)
        | (Scope, PLAN)
        | (Maintain, MAINTENANCE) => Group::Inventory,
        (Describe, DESIGN) => Group::Index,
        (Implement, "templates/report.json") => Group::Report,
        _ => match (kind, parts.as_slice()) {
            (Describe, [category @ ("cases" | "suites" | "procedures"), name]) => {
                let record_id = record(name)?;
                let value: Value = serde_json::from_str(body)?;
                ensure!(value["id"] == record_id, "Record ID and path disagree");
                match *category {
                    "cases" => {
                        Group::Suite(id(value["suite_id"].as_str().context("No suite ID")?)?)
                    }
                    "suites" => Group::Suite(record_id),
                    _ => Group::Procedure(record_id),
                }
            }
            (Implement, ["bindings" | "profiles", name]) => Group::Profile(record(name)?),
            (Implement, ["fixtures", profile, _])
                if !profile.eq_ignore_ascii_case("rules")
                    && matches!(
                        suffix,
                        "txt" | "json" | "csv" | "xml" | "html" | "yaml" | "dat"
                    ) =>
            {
                Group::Profile(id(profile)?)
            }
            (Implement, ["tests", profile, _, ..])
                if matches!(
                    suffix,
                    "py" | "ts" | "js" | "cjs" | "mjs" | "json" | "toml" | "rs" | "lock"
                ) =>
            {
                if *profile == "support" {
                    Group::Support
                } else {
                    Group::Profile(id(profile)?)
                }
            }
            _ => bail!("The {} stage cannot write {path}", kind.name()),
        },
    })
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) struct Proposal {
    pub groups: Vec<(String, Vec<Change>)>,
    pub receipt: Value,
}

impl Proposal {
    pub fn prepare(item: &Assignment, files: BTreeMap<String, String>) -> Result<Self> {
        let mut grouped = BTreeMap::<Group, Vec<Change>>::new();
        let mut receipt = BTreeMap::new();
        for (path, body) in files {
            let group = group(item.stage, &path, &body)?;
            receipt.insert(path.clone(), digest(body.as_bytes()));
            grouped
                .entry(group)
                .or_default()
                .push(Change::write(path, body));
        }
        Ok(Self {
            groups: grouped
                .into_iter()
                .map(|(group, edits)| (group.message(item), edits))
                .collect(),
            receipt: serde_json::to_value(receipt)?,
        })
    }
}

/// A saved result is identified by its assignment and content. Do not repeat
/// a worker turn merely because PostgreSQL missed the final Git acknowledgement.
pub(super) fn recover(repo: &Repo, item: &Assignment) -> Result<Option<String>> {
    let Some(receipt) = item.pending_write.as_ref().and_then(Value::as_object) else {
        return Ok(None);
    };
    let marker = format!("[assignment {}]", item.id);
    let saved = repo
        .history("", 4096)?
        .into_iter()
        .find(|entry| {
            entry
                .message
                .lines()
                .next()
                .is_some_and(|line| line.ends_with(&marker))
        })
        .map(|entry| entry.revision);
    let revision = match saved {
        Some(revision) => revision,
        None if item.base == repo.head()? => item.base.clone(),
        None => return Ok(None),
    };
    for (path, fingerprint) in receipt {
        let Ok(bytes) = repo.read(&revision, path) else {
            return Ok(None);
        };
        if *fingerprint != digest(&bytes) {
            return Ok(None);
        }
    }
    Ok(Some(revision))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_requires_the_exact_assignment_and_content() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("app");
        std::fs::create_dir(&root)?;
        let repo = Repo::open(&root, None, &dir.path().join("product-tests"))?;
        let mut item = Assignment::new(Scope);
        item.base = repo.init()?;
        let proposed = Proposal::prepare(&item, [(PLAN.into(), "{}".into())].into())?;
        item.pending_write = Some(proposed.receipt);
        assert_eq!(recover(&repo, &item)?, None);
        let (message, changes) = &proposed.groups[0];
        let revision = repo.commit(&item.base, "Analyst", message, changes)?;
        repo.commit(
            &revision,
            "Analyst",
            "Add text",
            &[Change::write("README.md", "Note")],
        )?;
        assert_eq!(recover(&repo, &item)?, Some(revision));
        item.pending_write = Some(serde_json::json!({(PLAN): "unrelated"}));
        assert_eq!(recover(&repo, &item)?, None);
        Ok(())
    }

    #[test]
    fn role_boundary_is_exact_and_traversal_is_rejected() {
        for stage in Kind::ALL {
            for path in [
                "runs/id/results.json",
                "tests/a/../../conf/site.conf",
                ".git/config",
                "tests/person/.git/index.py",
                "tests/profile/log.txt",
                "fixtures/p/key.pem",
            ] {
                assert!(group(stage, path, "").is_err(), "{stage:?} {path}");
            }
        }
        assert!(group(Implement, "cases/abc.json", "{}").is_err());
        assert!(group(Implement, "fixtures/rules/release.json", "{}").is_err());
        assert!(group(Understand, EXISTING, "{}").is_err());
        assert!(group(Describe, "cases/one.json", r#"{"id":"two","suite_id":"s"}"#).is_err());
        assert!(!permits_input(Understand, SOFTWARE));
        assert!(!permits_input(Inspect, ASSESSMENT));
        assert!(permits_input(Describe, "cases/existing.json"));
        assert!(!permits_input(Describe, "cases-hidden/existing.json"));
        assert!(permits_input(Maintain, "procedures/rename.json"));
        assert!(group(Maintain, "procedures/rename.json", "{}").is_err());
    }

    #[test]
    fn commit_each_procedure_after_the_suite_and_before_the_design_index() {
        let item = Assignment::new(Describe);
        let files = [
            ("suites/books.json", r#"{"id":"books"}"#),
            ("cases/read.json", r#"{"id":"read","suite_id":"books"}"#),
            ("cases/write.json", r#"{"id":"write","suite_id":"books"}"#),
            ("procedures/reopen.json", r#"{"id":"reopen"}"#),
            ("procedures/archive.json", r#"{"id":"archive"}"#),
            (DESIGN, "{}"),
        ];
        let proposal =
            Proposal::prepare(&item, files.map(|(p, c)| (p.into(), c.into())).into()).unwrap();
        assert_eq!(proposal.groups.len(), 4);
        assert_eq!(proposal.groups[0].1.len(), 3);
        for (commit, name) in proposal.groups[1..3].iter().zip(["archive", "reopen"]) {
            assert_eq!(commit.1.len(), 1);
            assert!(commit.0.contains(&format!("procedure {name} ")));
        }
        assert!(proposal.groups[3].0.starts_with("Index"));
        assert_eq!(proposal.receipt.as_object().unwrap().len(), 6);
    }

    #[test]
    fn bindings_and_code_travel_with_the_profile() {
        let item = Assignment::new(Implement);
        let files = [
            "tests/support/fixtures.py",
            "tests/p/test_p.py",
            "bindings/p.json",
            "fixtures/p/doc.json",
            "profiles/p.json",
            "templates/report.json",
        ];
        let proposal =
            Proposal::prepare(&item, files.map(|p| (p.into(), "{}".into())).into()).unwrap();
        assert_eq!(
            proposal
                .groups
                .iter()
                .map(|(_, g)| g.len())
                .collect::<Vec<_>>(),
            [1, 4, 1]
        );
        assert!(proposal.groups[1].0.contains(" p profile"));
        assert_eq!(proposal.receipt.as_object().unwrap().len(), 6);
    }

    #[test]
    fn publishing_aborts_if_the_writer_read_an_older_description() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("app");
        std::fs::create_dir(&root)?;
        let repo = Repo::open(&root, None, &dir.path().join("product-tests"))?;
        let mut item = Assignment::new(Implement);
        item.base = repo.init()?;
        let proposal = Proposal::prepare(
            &item,
            [
                ("tests/support/observe.py".into(), "pass".into()),
                ("tests/profile/test_module.py".into(), "pass".into()),
            ]
            .into(),
        )?;
        let edited = repo.commit(
            &item.base,
            "Reviewer",
            "Edit a case",
            &[Change::write("cases/one.json", "{}")],
        )?;
        let protected = inputs(item.stage)
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>();
        assert!(
            repo.commit_groups_if(&item.base, "Writer", &proposal.groups, &protected)
                .is_err()
        );
        assert_eq!(repo.head()?, edited);
        assert!(repo.list(&edited, "tests")?.is_empty());
        let revision = repo.commit_groups_if(&edited, "Writer", &proposal.groups, &protected)?;
        item.pending_write = Some(proposal.receipt);
        assert_eq!(recover(&repo, &item)?, Some(revision));
        Ok(())
    }
}
