//! Static JavaScript and TypeScript interfaces. Do not execute package scripts,
//! transpile a module or turn a dynamic expression into a literal path.

use super::{Source, role};
use regex::Regex;
use std::sync::LazyLock;

static DECL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"^(export\s+)?(?:default\s+)?(?:declare\s+)?(?:async\s+)?(class|interface|type|function\*?|const|let|var|enum)\s+([\w$]+)"
).unwrap()
});
static EXPORT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^export\s*\{([^}]+)\}").unwrap());
static COMMON: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:module\.)?exports\.([\w$]+)\s*=\s*([\w$]*)").unwrap());
static ROUTE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?i)\b(?:app|application|router|api|server|express|fastify|routes)\.(get|post|put|patch|delete|options|head|all|route|ws)\s*\(\s*"
).unwrap()
});
static LITERAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^['"`]([^'"`]+)['"`]\s*(?:,\s*([\w$.]+)?|\)|$)"#).unwrap());
static REGISTRATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"\b(addEventListener|listen|on|emit|subscribe|handle|command|registerCommand|invoke|setAction|new\s+Worker)\s*\(\s*"
).unwrap()
});
static SCREEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"<(?:Route|Screen)\b[^>]*\b(?:path|name)\s*=\s*["']([^"']+)["'][^>]*?(?:element|component)\s*=\s*\{?\s*<?([\w$.]+)"#
).unwrap()
});
static ACTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(onClick|onSubmit|onChange|onPress|onSelect|onDrop)\s*=\s*\{\s*([\w$.]+)\s*\}")
        .unwrap()
});

pub(super) fn inspect(file: &mut Source<'_>) {
    let jsx = file.path.ends_with("sx");
    for i in 0..file.lines.len() {
        let text = file.lines[i].trim();
        if text.is_empty()
            || ["//", "/*", "*"]
                .iter()
                .any(|prefix| text.starts_with(prefix))
        {
            continue;
        }
        let line = i + 1;
        if let Some(c) = DECL.captures(text) {
            let name = &c[3];
            let kind = match &c[2] {
                "interface" => "interface",
                "class" | "type" | "enum" => "type",
                "function" | "function*" => "function",
                _ if text.contains("=>") => "function",
                _ => "export",
            };
            let component = jsx && kind == "function" && name.starts_with(char::is_uppercase);
            let role = role(name).or_else(|| component.then_some("screen"));
            if c.get(1).is_some() || role.is_some() || kind == "function" {
                file.symbol(line, kind, name);
                if c.get(1).is_some() || role.is_some() {
                    file.op(line, role.unwrap_or(kind), name, name, vec![]);
                }
            }
        } else if let Some(c) = EXPORT.captures(text) {
            for item in c[1].split(',') {
                let item = item.trim().trim_start_matches("type ");
                let (symbol, name) = item.split_once(" as ").unwrap_or((item, item));
                file.op(line, "export", name, symbol, vec![symbol.to_owned()]);
            }
        } else if let Some(c) = COMMON.captures(text) {
            let symbol = if matches!(&c[2], "" | "async" | "function") {
                &c[1]
            } else {
                &c[2]
            };
            file.op(line, "export", &c[1], symbol, vec![symbol.to_owned()]);
        }

        for call in ROUTE.captures_iter(text) {
            let args = &text[call.get(0).unwrap().end()..];
            if let Some(c) = LITERAL.captures(args)
                && !c[1].contains("${")
            {
                let route = format!("{} {}", call[1].to_uppercase(), &c[1]);
                file.op(line, "route", &route, handler(&c), vec![]);
            } else {
                file.gap(line, "dynamic or multiline HTTP route");
            }
        }
        for call in REGISTRATION.captures_iter(text) {
            let args = &text[call.get(0).unwrap().end()..];
            let Some(c) = LITERAL.captures(args) else {
                if matches!(&call[1], "registerCommand" | "command" | "invoke") {
                    file.gap(line, "dynamic command registration");
                }
                continue;
            };
            if c[1].contains("${") {
                file.gap(line, "dynamic registration");
                continue;
            }
            let kind = match &call[1] {
                "invoke" | "registerCommand" | "command" | "handle" => "command",
                "setAction" => "action",
                name if name.starts_with("new") => "job",
                _ => "event",
            };
            file.op(line, kind, &c[1], handler(&c), vec![]);
        }
        for c in SCREEN.captures_iter(text) {
            file.op(line, "screen", &c[1], &c[2], vec![]);
        }
        for c in ACTION.captures_iter(text) {
            file.op(
                line,
                "action",
                &format!("{} {}", &c[1], &c[2]),
                &c[2],
                vec![],
            );
        }
    }
}

fn handler<'a>(captures: &regex::Captures<'a>) -> &'a str {
    captures
        .get(2)
        .map(|m| m.as_str())
        .filter(|s| !matches!(*s, "async" | "function"))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use crate::{Inventory, surface::Calls};

    #[test]
    fn records_web_exports_screens_and_registered_handlers() {
        let mut index = Inventory::default();
        let mut calls = Calls::default();
        let text = r#"
export function EditorPage() {
    return <form onSubmit={save}><Route path="/notes" element={<NotesPage/>} /></form>;
}
export { save as submit };
router.post("/notes", save);
api.get(computedPath, show);
api.get("/" + computedPath, show);
ipcMain.handle("create", createNote);
window.addEventListener("load", loadPage);
new Worker("worker.js");
"#;
        calls.index(&mut index, "editor.tsx", "typescript", text);
        calls.finish(&mut index);
        for (kind, name, symbol) in [
            ("screen", "EditorPage", "EditorPage"),
            ("action", "onSubmit save", "save"),
            ("screen", "/notes", "NotesPage"),
            ("export", "submit", "save"),
            ("route", "POST /notes", "save"),
            ("command", "create", "createNote"),
            ("event", "load", "loadPage"),
            ("job", "worker.js", ""),
        ] {
            assert!(
                index
                    .surfaces
                    .iter()
                    .any(|s| s.kind == kind && s.name == name && s.symbol == symbol),
                "{name}"
            );
        }
        assert_eq!(index.gaps.len(), 2);
    }
}
