//! Prefer a mix of contracts, tests, manifests and documentation. Many
//! packages in one workspace should not crowd out all usage examples.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    Overview,
    Manifest,
    Build,
    Interface,
    Test,
    Source,
    Guide,
}

pub(super) struct Candidate {
    pub path: PathBuf,
    pub kind: Kind,
    pub language: &'static str,
}

pub(super) fn prioritize(paths: Vec<PathBuf>) -> Vec<Candidate> {
    let mut groups = BTreeMap::<Kind, Vec<Candidate>>::new();
    for path in paths {
        if let Some((kind, language)) = classify(&path) {
            groups.entry(kind).or_default().push(Candidate {
                path,
                kind,
                language,
            });
        }
    }
    let mut ordered = vec![];
    for mut group in groups.into_values() {
        group.sort_by_cached_key(|file| (file.path.components().count(), file.path.clone()));
        ordered.extend(group.into_iter().enumerate());
    }
    ordered.sort_by_key(|(rank, file)| (*rank, file.kind));
    ordered.into_iter().map(|(_, file)| file).collect()
}

fn classify(path: &Path) -> Option<(Kind, &'static str)> {
    use Kind::*;
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    let direct = match name.as_str() {
        "readme" | "readme.md" | "readme.rst" | "readme.txt" => (Overview, "docs"),
        "cargo.toml" | "rust-toolchain.toml" => (Manifest, "Rust"),
        "package.json" | "deno.json" => (Manifest, "JavaScript"),
        "go.mod" | "go.work" => (Manifest, "Go"),
        "pyproject.toml" | "requirements.txt" | "setup.cfg" => (Manifest, "Python"),
        "pom.xml" | "build.gradle" | "build.gradle.kts" => (Manifest, "JVM"),
        "gemfile" => (Manifest, "Ruby"),
        "composer.json" => (Manifest, "PHP"),
        "pubspec.yaml" => (Manifest, "Dart"),
        "package.swift" => (Manifest, "Swift"),
        "makefile"
        | "justfile"
        | "cmakelists.txt"
        | "dockerfile"
        | "build.rs"
        | "build.sh"
        | "test.sh"
        | "jenkinsfile"
        | "azure-pipelines.yml" => (Build, "build"),
        "openapi.json" | "openapi.yml" | "openapi.yaml" => (Interface, "OpenAPI"),
        _ => return classify_code(&path.to_str()?.to_ascii_lowercase(), &name),
    };
    Some(direct)
}

fn classify_code(path: &str, name: &str) -> Option<(Kind, &'static str)> {
    use Kind::*;
    let language = match name.rsplit_once('.')?.1 {
        "rs" => "Rust",
        "js" | "jsx" | "cjs" | "mjs" | "vue" | "svelte" => "JavaScript",
        "ts" | "tsx" | "mts" => "TypeScript",
        "py" | "pyi" => "Python",
        "go" => "Go",
        "java" | "kt" | "scala" => "JVM",
        "c" | "cpp" | "cc" | "h" | "hpp" => "C/C++",
        "rb" => "Ruby",
        "php" => "PHP",
        "cs" => "C#",
        "csproj" | "fsproj" => return Some((Manifest, ".NET")),
        "dart" => "Dart",
        "swift" => "Swift",
        "proto" | "graphql" | "gql" => return Some((Interface, "schema")),
        "md" | "rst" => return Some((Guide, "docs")),
        _ => return None,
    };
    let kind = if path
        .split(['/', '_', '-', '.'])
        .any(|s| matches!(s, "tests" | "test" | "spec" | "e2e"))
    {
        Test
    } else if [
        "api.", "routes.", "router.", "main.", "lib.", "index.", "server.", "app.",
    ]
    .iter()
    .any(|s| name.starts_with(s))
    {
        Interface
    } else {
        Source
    };
    Some((kind, language))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_across_file_roles_before_adding_more_package_manifests() {
        let paths = [
            "sub/package.json",
            "Cargo.toml",
            "tests/login.rs",
            "src/lib.rs",
            "README.md",
            "db.json",
            "files.zip",
            "logs.txt",
            "sub/bin/tool",
        ];
        let ordered = prioritize(paths.into_iter().map(PathBuf::from).collect());
        let names: Vec<_> = ordered.into_iter().map(|file| file.path).collect();
        assert_eq!(
            names,
            [
                "README.md",
                "Cargo.toml",
                "src/lib.rs",
                "tests/login.rs",
                "sub/package.json"
            ]
            .map(PathBuf::from)
        );
    }
}
