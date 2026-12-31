//! Snapshot-relative path policy. A test pass still excludes credentials,
//! generated outputs, dependencies and repository control files.

use crate::Options;
use anyhow::{Result, ensure};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use regex::Regex;
use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
};

/// File policy for a pinned execution tree. Call on regular tracked files only.
/// This checks paths. It does not inspect credentials inside files, follow links
/// or apply local ignores. It is not an authorization mechanism for agent reads.
pub struct ExecutionScope {
    blind: bool,
    include: GlobSet,
    roots: Vec<PathBuf>,
    exclude: GlobSet,
}

impl ExecutionScope {
    pub fn new(options: &Options) -> Result<Self> {
        fn compile(patterns: &[String]) -> Result<GlobSet> {
            let mut set = GlobSetBuilder::new();
            for pattern in patterns {
                let path = pattern.trim_end_matches('/');
                ensure!(
                    !path.is_empty()
                        && !path.starts_with('/')
                        && !path.contains('\\')
                        && !path.split('/').any(|s| matches!(s, "." | ".." | "")),
                    "expected a relative path or glob"
                );
                set.add(GlobBuilder::new(path).literal_separator(true).build()?);
            }
            Ok(set.build()?)
        }
        Ok(Self {
            blind: options.blind,
            include: compile(&options.include)?,
            roots: options
                .include
                .iter()
                .map(|pattern| {
                    pattern
                        .split('/')
                        .take_while(|part| !part.contains(['*', '?', '[', '{']))
                        .collect()
                })
                .collect(),
            exclude: compile(&options.exclude)?,
        })
    }

    /// Permit tracked build inputs such as lockfiles and images even when
    /// discovery does not index their contents.
    pub fn permits(&self, path: &str) -> bool {
        if path.contains('\\')
            || path.contains(':')
            || path.chars().any(char::is_control)
            || !self.included(path)
            || self.withheld(path, false)
        {
            return false;
        }
        let mut parts = path.split('/').peekable();
        while let Some(part) = parts.next() {
            if matches!(part, "" | "." | "..") || omit(part, parts.peek().is_some()) {
                return false;
            }
        }
        !Path::new(path)
            .ancestors()
            .any(|p| self.exclude.is_match(p))
    }

    /// Avoid even opening local ignore rules outside an included subtree.
    pub(crate) fn may_enter(&self, directory: &str) -> bool {
        self.roots.is_empty()
            || self
                .roots
                .iter()
                .any(|root| root.starts_with(directory) || Path::new(directory).starts_with(root))
    }

    /// A product may keep written requirements in a directory named specs.
    /// Permit prose there only when the caller named that directory or a
    /// descendant explicitly. A broad scan still withholds the entire tree.
    pub(crate) fn withheld(&self, path: &str, directory: bool) -> bool {
        if !self.blind || !withhold(path, false) {
            return false;
        }
        if !directory && !is_prose(path) {
            return true;
        }
        let named = Path::new(path).ancestors().any(|dir| {
            dir.file_name()
                .is_some_and(|s| s.eq_ignore_ascii_case("specs"))
                && self.roots.iter().any(|root| root.starts_with(dir))
        });
        !named || withhold(path, true)
    }

    pub(crate) fn excluded(&self, path: &str) -> bool {
        self.exclude.is_match(path)
    }

    pub(crate) fn included(&self, path: &str) -> bool {
        self.include.is_empty()
            || Path::new(path)
                .ancestors()
                .any(|p| self.include.is_match(p))
    }
}

pub(crate) fn omit(name: &str, directory: bool) -> bool {
    let lower = name.to_ascii_lowercase();
    let n = lower.as_str();
    if n.starts_with('.')
        && !matches!(
            n,
            ".github" | ".circleci" | ".gitlab-ci.yml" | ".gitmodules" | ".travis.yml"
        )
    {
        return true;
    }
    if credential_component(n, directory) {
        return true;
    }
    if directory {
        return matches!(
            n,
            "node_modules"
                | "target"
                | "dist"
                | "vendor"
                | "__pycache__"
                | "venv"
                | "coverage"
                | "test-results"
                | "playwright-report"
        );
    }
    false
}

/// Detect credential locations in a validated snapshot-relative path. This
/// check also applies to package transfers where generated files are allowed.
pub fn credential_path(path: &str) -> bool {
    let mut parts = path.split('/').peekable();
    while let Some(part) = parts.next() {
        if credential_component(&part.to_ascii_lowercase(), parts.peek().is_some()) {
            return true;
        }
    }
    false
}

fn credential_component(n: &str, directory: bool) -> bool {
    if matches!(
        n,
        ".ssh"
            | ".aws"
            | ".azure"
            | ".kube"
            | ".gnupg"
            | ".docker"
            | ".gcloud"
            | ".npmrc"
            | ".pypirc"
            | ".netrc"
            | ".pgpass"
            | ".git-credentials"
            | "secrets"
            | "credentials"
            | "private_keys"
    ) || n == ".env"
        || n.starts_with(".env.")
    {
        return true;
    }
    // A product module named password.rs is ordinary source.
    !directory
        && !is_source(n)
        && n.split(['.', '-', '_']).any(|s| {
            matches!(
                s,
                "secret"
                    | "secrets"
                    | "credentials"
                    | "credential"
                    | "password"
                    | "passwd"
                    | "token"
                    | "apikey"
                    | "key"
                    | "pem"
                    | "pfx"
                    | "p12"
                    | "keystore"
                    | "env"
                    | "netrc"
                    | "rsa"
                    | "ed25519"
            )
        })
}

pub(crate) fn generated(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let n = lower.as_str();
    n.ends_with(".min.js")
        || n.ends_with(".min.css")
        || matches!(
            n,
            "cargo.lock" | "package-lock.json" | "yarn.lock" | "pnpm-lock.yaml"
        )
}

fn is_test(name: &str) -> bool {
    static TEST: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)(?:^|[._-])(?:__)?(?:tests?|testsuites?|testing|unittests?|gtests?|pytest|conftest|specs?|e2e|fixtures?|snapshots?|mocks?|benches|benchmarks?|fuzz|regress|regression|doctests?|testdata|testcases?|testkit|harness|cypress|playwright|jest|vitest|golden)(?:__)?(?:$|[._-])"
    ).unwrap()
    });
    static CAMEL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"^(?:Test[A-Z]|.*(?:Tests?|TestCase|Specs?|Suite|IT)\.(?:java|kt|scala|php|cs|swift|go|cpp|rs|py|[jt]sx?))"
    ).unwrap()
    });
    TEST.is_match(name)
        || CAMEL.is_match(name)
        || matches!(name, "t" | "tox.ini" | "nose.cfg" | "qa")
}

fn is_source(name: &str) -> bool {
    matches!(
        language(name),
        "rust"
            | "python"
            | "javascript"
            | "typescript"
            | "java"
            | "scala"
            | "kotlin"
            | "go"
            | "c"
            | "cpp"
            | "csharp"
            | "ruby"
            | "php"
            | "swift"
            | "lua"
            | "perl"
            | "tcl"
            | "elixir"
            | "objective-c"
            | "dart"
            | "zig"
            | "vue"
            | "slint"
            | "qml"
            | "svelte"
    )
}

fn language(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or(name) {
        "rs" => "rust",
        "py" | "pyi" | "pyx" => "python",
        "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "ts" | "tsx" | "mts" | "cts" => "typescript",
        "vue" => "vue",
        "svelte" => "svelte",
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "scala" => "scala",
        "go" => "go",
        "c" | "h" => "c",
        "cc" | "cpp" | "cxx" | "hxx" | "hh" | "hpp" => "cpp",
        "m" | "mm" => "objective-c",
        "cs" => "csharp",
        "rb" => "ruby",
        "php" => "php",
        "swift" => "swift",
        "lua" => "lua",
        "pl" | "pm" | "t" => "perl",
        "tcl" | "test" => "tcl",
        "ex" | "exs" => "elixir",
        "dart" => "dart",
        "zig" => "zig",
        "sql" => "sql",
        "sh" | "bash" | "zsh" | "ps1" | "bat" | "cmd" => "shell",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "json" | "jsonc" => "json",
        "md" | "mdx" | "markdown" | "rst" | "adoc" | "txt" => "text",
        "slint" => "slint",
        "qml" => "qml",
        "xml" | "xaml" | "ui" | "html" => "markup",
        "proto" | "graphql" | "gql" | "wit" | "idl" => "schema",
        "cmake" | "mk" | "mak" | "gradle" | "makefile" | "dockerfile" => "build",
        "ini" | "properties" | "conf" | "cfg" | "gitmodules" => "config",
        _ => "unknown",
    }
}

fn is_ci(path: &str) -> bool {
    path.starts_with(".github/workflows/")
        || path.starts_with(".github/actions/")
        || path.starts_with(".circleci/")
        || path.starts_with("ci/")
        || matches!(
            path,
            ".gitlab-ci.yml" | ".travis.yml" | "Jenkinsfile" | "azure-pipelines.yml"
        )
}

/// Returns (role, language). No guess from the contents of unauthorized files.
pub(crate) fn classify(path: &str) -> Option<(&'static str, &'static str)> {
    let name = path.rsplit('/').next()?.to_ascii_lowercase();
    let lang = language(&name);
    let role = if is_ci(path) {
        "ci"
    } else if test_path(path, is_prose(path)) {
        if path.split('/').any(|n| {
            matches!(
                n,
                "fixture" | "fixtures" | "testdata" | "golden" | "__snapshots__"
            )
        }) {
            "fixture"
        } else {
            "test"
        }
    } else if matches!(
        name.as_str(),
        "cargo.toml"
            | "pyproject.toml"
            | "setup.py"
            | "setup.cfg"
            | "requirements.txt"
            | "package.json"
            | "go.mod"
            | "pom.xml"
            | "gemfile"
            | "composer.json"
            | "cmakelists.txt"
            | "meson.build"
            | ".gitmodules"
            | "build.rs"
            | "rakefile"
            | "justfile"
            | "build"
            | "configure"
            | "configure.ac"
            | "build.gradle.kts"
    ) || lang == "build"
    {
        "manifest"
    } else if matches!(name.as_str(), "readme" | "contributing" | "changelog") || lang == "text" {
        "documentation"
    } else if lang == "shell" {
        "script"
    } else if matches!(lang, "yaml" | "toml" | "json" | "config") {
        "configuration"
    } else if lang != "unknown" {
        "source"
    } else {
        return None;
    };
    Some((role, lang))
}

pub(crate) fn is_prose(path: &str) -> bool {
    matches!(
        path.rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "md" | "markdown" | "adoc" | "rst"
    )
}

fn test_path(path: &str, allow_specs: bool) -> bool {
    path.split('/')
        .any(|s| is_test(s) && !(allow_specs && s.eq_ignore_ascii_case("specs")))
}

pub(crate) fn withhold(path: &str, allow_specs: bool) -> bool {
    is_ci(path)
        || test_path(path, allow_specs)
        || path
            .split('/')
            .any(|s| matches!(s, "assessments" | "patches" | "solutions"))
        || path.ends_with(".patch")
        || path.ends_with(".diff")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credential_paths_do_not_depend_on_discovery_file_kinds() {
        for path in [
            "dist/.env",
            "vendor/secrets/demo",
            ".aws/config",
            "src/.npmrc",
            ".env.local",
            "certs/server.PEM",
            "auth/id_ed25519",
            "tmp/.ssh/identity",
        ] {
            assert!(credential_path(path), "{path}");
        }
        for path in [
            "dist/app",
            "vendor/ui/css",
            "src/password.rs",
            "ui/change-password.slint",
            "ui/reset-token.qml",
            "tests/test_secret.py",
        ] {
            assert!(!credential_path(path), "{path}");
        }
    }

    #[test]
    fn execution_permits_build_inputs_without_exposing_ignored_trees() {
        let opts = Options {
            include: vec!["src/".into(), "Cargo.lock".into(), "assets/**".into()],
            exclude: vec!["src/private".into(), "**/skip.*".into()],
            ..Options::default()
        };
        let policy = ExecutionScope::new(&opts).unwrap();
        for path in [
            "src/main.rs",
            "src/native/api.h",
            "Cargo.lock",
            "assets/img.png",
        ] {
            assert!(policy.permits(path), "{path}");
        }
        for path in [
            "src/../elsewhere",
            "src//invalid",
            "/src/file",
            "src/.git/config",
            "src/secret.json",
            "src/Credentials.ini",
            "src/nested/skip.rs",
            "src/private/mod.rs",
            "src/Tests/first.rs",
            "src/x.spec.ts",
            "outside/Cargo.toml",
            "assets/testdata/values.csv",
        ] {
            assert!(!policy.permits(path), "{path}");
        }
        let tests = ExecutionScope::new(&Options {
            blind: false,
            ..opts
        })
        .unwrap();
        assert!(tests.permits("src/Tests/first.rs"));
        assert!(!tests.permits("src/private/test.rs"));
    }

    #[test]
    fn classification_distinguishes_manifests_fixtures_and_test_sources() {
        for (path, role) in [
            ("Cargo.toml", "manifest"),
            ("build.gradle.kts", "manifest"),
            ("src/target.rs", "source"),
            ("src/Tests.java", "test"),
            ("widget.test.ts", "test"),
            ("tests/fixtures/valid.json", "fixture"),
            (".github/workflows/check.yml", "ci"),
            ("docs/intro.md", "documentation"),
        ] {
            assert_eq!(classify(path).unwrap().0, role);
        }
    }
}
