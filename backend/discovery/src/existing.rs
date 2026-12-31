//! Read upstream suites only on the authorized test pass. These are source
//! hints. Collection, generated IDs, active variants and runtime checks require
//! evidence from a runner.

mod native;

use crate::{
    ExistingTest, Inventory,
    surface::{brief, stable_id},
};
use regex::Regex;
use std::{collections::BTreeSet, sync::LazyLock};
use syn::spanned::Spanned;

pub(crate) fn inspect(index: &mut Inventory, path: &str, lang: &str, text: &str) {
    if index.blind {
        return;
    }
    let mut suite = Suite {
        path,
        lines: text.lines().collect(),
        index,
        names: BTreeSet::new(),
    };
    match lang {
        "python" => suite.python(text.contains("unittest") && !text.contains("pytest")),
        "rust" if text.contains("test") || text.contains("quickcheck") => {
            if let Ok(file) = syn::parse_file(text) {
                let module = path
                    .rsplit_once("src/")
                    .map(|(_, suffix)| {
                        let mut parts: Vec<_> = suffix.trim_end_matches(".rs").split('/').collect();
                        if matches!(parts.last(), Some(&("lib" | "main" | "mod"))) {
                            parts.pop();
                        }
                        parts.join("::")
                    })
                    .unwrap_or_default();
                suite.rust(&file.items, &module);
            } else {
                suite
                    .index
                    .gap(path, "unable to inspect Rust test declarations");
            }
        }
        "typescript" | "javascript" => {
            let runner = if text.contains("playwright") {
                "playwright"
            } else if text.contains("vitest") {
                "vitest"
            } else if text.contains("jest") {
                "jest"
            } else {
                "javascript"
            };
            suite.javascript(runner);
        }
        "java" | "kotlin" | "scala" => suite.jvm(),
        "go" | "cpp" | "c" | "tcl" | "perl" => suite.native(lang),
        _ => {}
    }
}

struct Suite<'a> {
    path: &'a str,
    lines: Vec<&'a str>,
    index: &'a mut Inventory,
    names: BTreeSet<String>,
}

impl Suite<'_> {
    fn candidate(&self, runner: &str, native_id: String, i: usize) -> ExistingTest {
        ExistingTest {
            path: self.path.to_owned(),
            line: i + 1,
            evidence: brief(self.lines.get(i).copied().unwrap_or_default()),
            runner: runner.to_owned(),
            native_id,
            limits: vec!["Source only. Collection and execution are unknown.".into()],
            ..ExistingTest::default()
        }
    }

    fn block_end(&self, i: usize) -> usize {
        let indent = self.lines[i].len() - self.lines[i].trim_start().len();
        self.lines
            .iter()
            .enumerate()
            .skip(i + 1)
            .find(|(_, s)| !s.trim().is_empty() && s.len() - s.trim_start().len() <= indent)
            .map_or(self.lines.len(), |(i, _)| i)
    }

    fn record(&mut self, mut test: ExistingTest, start: usize, end: usize) {
        static ASSERT: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
            r"^\s*(?:ok|is|isnt)\s*\(|\b(?:t\.(?:Errorf?|Fatalf?)|assert\w*|debug_assert\w*|prop_assert\w*|expect|raises|fail|require|check|EXPECT_\w+|ASSERT_\w+)\b\s*(?:[!(.]|\s)"
        ).unwrap()
        });
        static VARIANT: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
            r"\b(?:TEST_P|TYPED_TEST)\b|parametrize\(|#\[(?:case|test_case|values)\b|\.each\(|@(?:ValueSource|CsvSource|MethodSource)\b"
        ).unwrap()
        });
        static METHOD: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
            [
            ("property", r"@(?:given|Property)\b|\bhypothesis\.|\b(?:proptest|quickcheck|prop_assert\w*|fastcheck|fc\.property)\b"),
            ("pairwise", r"\b(?:allpairspy|AllPairs|PICT|pairwise_testing)\b"),
            ("reference", r"\b(?:toMatchSnapshot|toMatchInlineSnapshot|assert_snapshot|assert_json_snapshot|assert_matches_snapshot)\b"),
            ("fuzz", r"\b(?:fuzz_target|Fuzz\w+|fuzzing)\b"),
            ("performance", r"\b(?:benchmark|bench_function|Benchmark\w+)\b"),
        ].into_iter().map(|(method, pattern)| (method, Regex::new(pattern).unwrap())).collect()
        });
        test.id = stable_id("test", &[self.path, &test.runner, &test.native_id]);
        if !self.names.insert(test.id.clone()) {
            self.index.gap(
                self.path,
                format!(
                    "line {}: duplicate candidate native ID requires collection",
                    test.line
                ),
            );
            return;
        }
        for line in self.lines.get(start..end).unwrap_or_default() {
            if ASSERT.is_match(line) {
                test.checks.push(brief(line));
            }
            if VARIANT.is_match(line) {
                test.variants.push(brief(line));
            }
            for (method, regex) in METHOD.iter() {
                if regex.is_match(line) && !test.methods.iter().any(|v| v == method) {
                    test.methods.push(method.to_string());
                }
            }
        }
        if !test.variants.is_empty() {
            test.limits
                .push("Generated native IDs require collection.".into());
        }
        if test.checks.is_empty() {
            test.limits.push("No direct assertion recognized.".into());
        }
        self.index.tests.push(test);
    }

    fn python(&mut self, unittest: bool) {
        static CLASS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^class\s+(\w+)").unwrap());
        static DEF: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^(?:async\s+)?def\s+(test\w*)\s*\(([^)]*)").unwrap());
        static PARAM: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r#"parametrize\(\s*["']([^"']+)"#).unwrap());
        let mut class = None;
        let mut decorators = None;
        for i in 0..self.lines.len() {
            let raw = self.lines[i];
            let line = raw.trim_start();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let indent = raw.len() - line.len();
            if indent == 0 {
                class = None;
            }
            if let Some(c) = CLASS.captures(line) {
                class = Some(c[1].to_owned());
            }
            if line.starts_with('@') {
                decorators.get_or_insert(i);
                continue;
            }
            let start = decorators.take().unwrap_or(i);
            let Some(c) = DEF.captures(line) else {
                continue;
            };
            let prefix = class.as_ref().map(|s| format!("{s}::")).unwrap_or_default();
            let name = format!("{}::{prefix}{}", self.path, &c[1]);
            let mut test = self.candidate(if unittest { "unittest" } else { "pytest" }, name, i);
            let args = self.lines[start..i].join(" ");
            let params: BTreeSet<_> = PARAM
                .captures_iter(&args)
                .flat_map(|c| {
                    c[1].split(',')
                        .map(|s| s.trim().to_string())
                        .collect::<Vec<_>>()
                })
                .collect();
            for arg in c[2].split(',') {
                let name = arg.split([':', '=']).next().unwrap_or_default().trim();
                if !matches!(name, "" | "self" | "cls")
                    && !params.contains(name)
                    && !args.contains("@given(")
                {
                    test.fixtures.push(name.to_owned());
                }
            }
            let end = self.block_end(i);
            self.record(test, start, end);
        }
    }

    fn rust(&mut self, items: &[syn::Item], module: &str) {
        let qualify = |name: &syn::Ident| {
            if module.is_empty() {
                name.to_string()
            } else {
                format!("{module}::{name}")
            }
        };
        for item in items {
            match item {
                syn::Item::Mod(m) => {
                    if let Some((_, items)) = &m.content {
                        self.rust(items, &qualify(&m.ident));
                    }
                }
                syn::Item::Fn(f)
                    if f.attrs.iter().any(|attr| {
                        attr.path().segments.last().is_some_and(|s| {
                            matches!(
                                s.ident.to_string().as_str(),
                                "test"
                                    | "rstest"
                                    | "quickcheck"
                                    | "test_case"
                                    | "proptest"
                                    | "bench"
                            )
                        })
                    }) =>
                {
                    let i = f.sig.ident.span().start().line.saturating_sub(1);
                    let mut test = self.candidate("cargo", qualify(&f.sig.ident), i);
                    if f.attrs.iter().any(|a| a.path().is_ident("ignore")) {
                        test.limits.push("Marked ignored in source.".into());
                    }
                    let start = f
                        .attrs
                        .first()
                        .map_or(i, |a| a.span().start().line.saturating_sub(1));
                    self.record(test, start, f.block.brace_token.span.close().end().line);
                }
                syn::Item::Macro(m)
                    if m.mac.path.is_ident("proptest") || m.mac.path.is_ident("quickcheck") =>
                {
                    self.index.gap(
                        self.path,
                        format!(
                            "line {}: property macro needs runner collection",
                            m.mac.span().start().line
                        ),
                    );
                }
                _ => {}
            }
        }
    }

    fn javascript(&mut self, runner: &str) {
        static TITLE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
            r#"^(test\.describe|describe|suite|it|test)(?:\.(?:only|skip|fixme|serial|parallel))?\s*\(\s*["'`]([^"'`]+)["'`]"#
        ).unwrap()
        });
        static FIXTURES: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\(\s*\{([^{}]*)\}\s*\)\s*=>").unwrap());
        let mut scopes = Vec::<(usize, String)>::new();
        for i in 0..self.lines.len() {
            let raw = self.lines[i];
            let line = raw.trim_start();
            let Some(c) = TITLE.captures(line) else {
                continue;
            };
            let indent = raw.len() - line.len();
            while scopes.last().is_some_and(|(n, _)| *n >= indent) {
                scopes.pop();
            }
            if !matches!(&c[1], "it" | "test") {
                scopes.push((indent, c[2].to_owned()));
                continue;
            }
            let groups: String = scopes.iter().map(|(_, n)| format!(" › {n}")).collect();
            let mut test = self.candidate(runner, format!("{}{groups} › {}", self.path, &c[2]), i);
            if let Some(fields) = FIXTURES.captures(line) {
                test.fixtures = fields[1]
                    .split(',')
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .collect();
            }
            if line.contains(".skip(") || line.contains(".fixme(") {
                test.limits.push("Declared skipped in source.".into());
            }
            let end = self.block_end(i);
            self.record(test, i, end);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Inventory, Options, scan};
    use std::fs;

    fn fixtures() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let files = [
            (
                "test_api.py",
                r#"import pytest
class TestAPI:
    @pytest.mark.parametrize("count", [0, 1])
    def test_count(self, count, client):
        assert client.count() == count

    @given(data=values())
    def test_property(self, data):
        assert stable(data)
"#,
            ),
            (
                "src/editor.rs",
                r#"pub fn save() {}
#[cfg(test)]
mod tests {
    #[tokio::test]
    #[ignore]
    async fn persists() {
        assert_eq!(1, 1);
    }
}
"#,
            ),
            (
                "editor.spec.ts",
                r#"import { test, expect } from "@playwright/test";
test.describe("Editor", () => {
    test("saves", async ({page, request}) => {
        await expect(page).toHaveTitle("Saved");
    });
    test.skip("opens", async ({page}) => {});
});"#,
            ),
        ];
        fs::create_dir(root.path().join("src")).unwrap();
        for (path, text) in files {
            fs::write(root.path().join(path), text).unwrap();
        }
        root
    }

    #[test]
    fn upstream_scan_preserves_static_ids_fixtures_methods_and_limits() {
        let root = fixtures();
        let index = scan(
            root.path(),
            &Options {
                blind: false,
                ..Options::default()
            },
        )
        .unwrap();
        assert_eq!(index.tests.len(), 5);
        let test = |id: &str| index.tests.iter().find(|t| t.native_id == id).unwrap();
        let python = test("test_api.py::TestAPI::test_count");
        assert_eq!(python.runner, "pytest");
        assert_eq!(python.fixtures, ["client"]);
        assert_eq!(python.checks, ["assert client.count() == count"]);
        assert_eq!(python.variants.len(), 1);
        assert_eq!(
            test("test_api.py::TestAPI::test_property").methods,
            ["property"]
        );
        let rust = test("editor::tests::persists");
        assert_eq!(rust.runner, "cargo");
        assert!(rust.limits.iter().any(|s| s.contains("ignored")));
        assert_eq!(rust.checks, ["assert_eq!(1, 1);"]);
        let browser = test("editor.spec.ts › Editor › saves");
        assert_eq!(browser.runner, "playwright");
        assert_eq!(browser.fixtures, ["page", "request"]);
        assert_eq!(browser.checks.len(), 1);
        assert!(test("editor.spec.ts › Editor › opens").checks.is_empty());
    }

    #[test]
    fn test_access_never_adds_test_symbols_to_the_product_inventory() {
        let root = fixtures();
        let blind = scan(root.path(), &Options::default()).unwrap();
        let names = |i: &Inventory| {
            i.surfaces
                .iter()
                .map(|s| s.name.clone())
                .collect::<Vec<_>>()
        };
        assert!(blind.tests.is_empty());
        assert_eq!(names(&blind), ["save"]);
        assert!(!serde_json::to_string(&blind).unwrap().contains("persists"));
        let full = scan(
            root.path(),
            &Options {
                blind: false,
                ..Options::default()
            },
        )
        .unwrap();
        assert_eq!(names(&blind), names(&full));
    }
}
