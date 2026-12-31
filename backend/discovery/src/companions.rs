//! Evidence of a possible companion suite. Never fetch a URL or infer the
//! contents, access rights or results of a referenced CI job.

use crate::{Companion, Inventory, surface::brief};
use regex::Regex;
use std::sync::LazyLock;

pub(crate) fn inspect(index: &mut Inventory, path: &str, kind: &str, text: &str) {
    static REPO: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?ix)
            (?:
                (?:https?|ssh|git)://(?:git@)?[a-z0-9.-]+[:/](?:repos/)?
                | git@[a-z0-9.-]+:
                | \b(?:repository|project|uses)\s*:\s*["']?
                | \b(?:repos|projects)/
            )
            ([a-z0-9_.-]+)/([a-z0-9_.-]+)
        "#,
        )
        .unwrap()
    });
    static SUITE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:^|[^a-z])(?:tests?|testsuites?|testing|e2e|qa|harness|fixtures?|regression|integration|conformance|validation|benchmarks?|fuzz)(?:$|[^a-z])").unwrap()
    });
    static UNAVAILABLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:private|in-house|internal|restricted|external|proprietary)\b")
            .unwrap()
    });
    if index.blind
        || !matches!(
            kind,
            "ci" | "manifest" | "documentation" | "script" | "fixture" | "test"
        )
    {
        return;
    }
    for (i, line) in text.lines().enumerate() {
        let suite = SUITE.is_match(line);
        let mut found = false;
        for components in REPO.captures_iter(line) {
            let owner = &components[1];
            let repo = components[2].trim_end_matches('.').trim_end_matches(".git");
            let reference = format!("{owner}/{repo}");
            let dispatch = kind == "ci"
                && (line.contains("repository:")
                    || line.contains("/.github/workflows/")
                    || line.contains("/dispatches"));
            if matches!(owner, "actions" | "github" | "." | "..")
                || repo.is_empty()
                || repo.starts_with('.')
                || !(suite || dispatch || SUITE.is_match(&reference))
            {
                continue;
            }
            index.companions.push(Companion {
                reference,
                owner: owner.to_owned(),
                access: "unknown".into(),
                path: path.to_owned(),
                line: i + 1,
                evidence: brief(line),
            });
            found = true;
        }
        if !found && suite && UNAVAILABLE.is_match(line) && matches!(kind, "ci" | "documentation") {
            index.gap(
                path,
                format!(
                    "line {}: possible external suite, location and contents unknown",
                    i + 1
                ),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_locations_do_not_imply_access_or_coverage() {
        let source = r#"
- uses: actions/checkout@v4
  with:
    repository: sample/service-tests
- uses: sample/infra/.github/workflows/verify.yml@main
- run: git clone git@gitlab.com:acme/fixtures.git
- run: curl https://api.github.com/repos/other/regression/dispatches
"#;
        let mut index = Inventory::default();
        inspect(&mut index, "ci/build.yml", "ci", source);
        assert!(index.companions.is_empty());
        index.blind = false;
        inspect(&mut index, "ci/build.yml", "ci", source);
        inspect(
            &mut index,
            "README.md",
            "documentation",
            "Our integration tests use https://github.com/team/integration-kit.\nPrivate regression runs nightly.\nSee https://github.com/team/product.",
        );
        let refs: Vec<_> = index
            .companions
            .iter()
            .map(|r| r.reference.as_str())
            .collect();
        assert_eq!(
            refs,
            [
                "sample/service-tests",
                "sample/infra",
                "acme/fixtures",
                "other/regression",
                "team/integration-kit"
            ]
        );
        assert!(index.companions.iter().all(|r| r.access == "unknown"));
        assert_eq!(index.gaps.len(), 1);
        assert!(index.gaps[0].reason.contains("line 2"));
    }
}
