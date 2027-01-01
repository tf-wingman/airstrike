//! Declaration hints for additional languages. Keep the source line available
//! for review when package visibility or overloads need semantic analysis.

use super::{Source, role};
use regex::Regex;
use std::sync::LazyLock;

static NATIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^(?:extern\s+"C"\s+)?(?:[\w:]+(?:<[^;{}()]*>)?[\s*&]+)+([\w:]+)\s*\("#).unwrap()
});
static GO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^func\s+(?:\(\w+\s+\*?(\w+)\)\s+)?(\w+)\s*[\[(]").unwrap());
static TYPE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"^(?:(?:public|private|final|abstract|static|sealed|open|data|internal|partial)\s+)*(class|interface|record|enum|struct|trait|object)\s+(\w+)"
).unwrap()
});
static MEMBER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"^(?:(?:public|private|final|abstract|static|open|override|async|suspend|export|inline|internal|protected|virtual)\s+)*(?:func|fun|function|proc|def|sub|fn)\s+([\w.:!?]+)"
).unwrap()
});
static SQL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)^create\s+(?:or\s+replace\s+)?(function|procedure|trigger|view)\s+["\x60]?([\w.]+)"#,
    )
    .unwrap()
});
static RPC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^rpc\s+(\w+)\s*\(").unwrap());
static JAVA_NON_CODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"//[^\n]*|(?s:/\*.*?\*/|""".*?""")|"(?:[^"\\\n]|\\.)*"|'(?:[^'\\\n]|\\.)*'"#)
        .unwrap()
});

pub(super) fn inspect(file: &mut Source<'_>, lang: &str, source: &str) {
    // Ignore braces in comments and literals while keeping evidence line numbers.
    let java = (lang == "java").then(|| {
        JAVA_NON_CODE.replace_all(source, |c: &regex::Captures<'_>| {
            format!(" {}", "\n".repeat(c[0].matches('\n').count()))
        })
    });
    let mut depth = 0usize;
    let mut parents = Vec::new();
    let mut owner = String::new();
    for (i, raw) in java.as_deref().unwrap_or(source).lines().enumerate() {
        let line = i + 1;
        let text = raw.trim();
        if text.is_empty() || (lang != "java" && text.starts_with(['#', '/', '*', '-'])) {
            continue;
        }
        let hidden = text
            .split_whitespace()
            .take(3)
            .any(|s| matches!(s, "private" | "internal" | "protected"));
        if lang == "go" {
            if let Some(c) = GO.captures(text) {
                let raw = &c[2];
                let (kind, symbol) = if let Some(receiver) = c.get(1) {
                    ("method", format!("{}.{}", receiver.as_str(), raw))
                } else if raw == "main" {
                    ("entrypoint", raw.to_owned())
                } else {
                    ("function", raw.to_owned())
                };
                file.symbol(line, kind, &symbol);
                if raw.starts_with(char::is_uppercase) || raw == "main" {
                    file.op(line, kind, &symbol, &symbol, vec![]);
                }
            }
        } else if lang == "sql" {
            if let Some(c) = SQL.captures(text) {
                let kind = if c[1].eq_ignore_ascii_case("trigger") {
                    "event"
                } else {
                    "interface"
                };
                file.op(line, kind, &c[2], &c[2], vec![]);
            }
        } else if lang == "schema" {
            if let Some(c) = RPC.captures(text) {
                file.op(line, "interface", &c[1], &c[1], vec![]);
            }
        } else if matches!(lang, "c" | "cpp" | "objective-c") {
            if raw.starts_with(char::is_whitespace) || text.starts_with("return ") {
                continue;
            }
            if let Some(c) = NATIVE.captures(text) {
                let name = &c[1];
                let kind = if matches!(name, "main" | "wmain" | "WinMain" | "wWinMain") {
                    "entrypoint"
                } else {
                    "function"
                };
                file.symbol(line, kind, name);
                if !text.starts_with("static ") {
                    file.op(line, kind, name, name, vec![]);
                }
            }
        } else if let Some(c) = TYPE.captures(text) {
            if lang == "java" {
                parents.push((depth, std::mem::take(&mut owner)));
            }
            owner = c[2].to_owned();
            file.symbol(line, &c[1], &owner);
            if !hidden && (lang != "java" || text.starts_with("public ")) {
                let kind = if &c[1] == "interface" {
                    "interface"
                } else {
                    role(&owner).unwrap_or("type")
                };
                file.op(line, kind, &owner, &owner, vec![]);
            }
        } else {
            let declaration = MEMBER.captures(text).or_else(|| {
                if text.starts_with("public ") {
                    NATIVE.captures(text)
                } else {
                    None
                }
            });
            if let Some(c) = declaration {
                let name = &c[1];
                let symbol = if owner.is_empty() {
                    name.to_owned()
                } else {
                    format!("{owner}.{name}")
                };
                let kind = if name == "main" {
                    "entrypoint"
                } else if owner.is_empty() {
                    "function"
                } else {
                    "method"
                };
                file.symbol(line, kind, &symbol);
                if !hidden && !name.starts_with('_') {
                    file.op(line, kind, &symbol, &symbol, vec![]);
                }
            }
        }
        if lang == "java" {
            for ch in text.bytes() {
                match ch {
                    b'{' => depth += 1,
                    b'}' => {
                        depth = depth.saturating_sub(1);
                        if let Some((_, parent)) = parents.pop_if(|(d, _)| *d == depth) {
                            owner = parent;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Inventory, surface::Calls};

    #[test]
    fn java_restores_the_enclosing_owner_after_nested_types() {
        let source = r#"
public class Editor {
    private record Reply(int status) {}
    public void open() {}
    public static class Options
    {
        private String marker = "}"; // }
        /* }
        } */
        public void reset() { if (true) {} }
    }
    public void save() {}
}
"#;
        let mut calls = Calls::default();
        let mut index = Inventory::default();
        calls.index(&mut index, "Editor.java", "java", source);
        calls.finish(&mut index);
        let names: Vec<_> = index.surfaces.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Editor",
                "Editor.open",
                "Options",
                "Options.reset",
                "Editor.save"
            ]
        );
    }

    #[test]
    fn declaration_hints_exclude_private_helpers() {
        let mut calls = Calls::default();
        let mut index = Inventory::default();
        for (lang, source) in [
            (
                "go",
                "func (s *Server) Open(name string) {}\nfunc helper() {}",
            ),
            (
                "java",
                "public class Editor {\n public void save() {}\n private void helper() {}\n}",
            ),
            (
                "c",
                "extern int load(const char *path);\nstatic int helper(void) {}",
            ),
            ("cpp", "int main(int argc, char **argv) {}"),
            ("sql", "CREATE OR REPLACE FUNCTION app.fetch() RETURNS INT"),
            ("schema", "rpc Edit (Request) returns (Reply);"),
        ] {
            calls.index(&mut index, lang, lang, source);
        }
        calls.finish(&mut index);
        let names: Vec<_> = index.surfaces.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "load",
                "main",
                "Server.Open",
                "Editor",
                "Editor.save",
                "Edit",
                "app.fetch"
            ]
        );
    }
}
