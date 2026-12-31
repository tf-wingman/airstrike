//! Python declarations and decorator registrations. No imports are evaluated.

use super::{Source, role};
use regex::Regex;
use std::sync::LazyLock;

static DECL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:async\s+)?(def|class)\s+([\w]+)").unwrap());
static CALL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b([\w.]+)\s*\(").unwrap());

pub(super) fn inspect(file: &mut Source<'_>) {
    let mut scope: Vec<(usize, String, bool)> = Vec::new();
    let mut attrs = Vec::new();
    for i in 0..file.lines.len() {
        let raw = file.lines[i];
        let text = raw.trim_start();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        let indent = raw.len() - text.len();
        while scope.last().is_some_and(|(n, _, _)| *n >= indent) {
            scope.pop();
        }
        if text.starts_with('@') {
            attrs.push((i + 1, text));
            continue;
        }
        if let Some(decl) = DECL.captures(text) {
            let class = &decl[1] == "class";
            let name = &decl[2];
            let symbol = match scope.last() {
                Some((_, owner, _)) => format!("{owner}.{name}"),
                None => name.to_owned(),
            };
            let kind = if class {
                "class"
            } else if scope.is_empty() {
                "function"
            } else {
                "method"
            };
            file.symbol(i + 1, kind, &symbol);
            let mut exposed = false;
            for (line, attr) in attrs.drain(..) {
                exposed |= decorator(file, line, attr, name, &symbol);
            }
            if !exposed && !name.starts_with('_') && scope.iter().all(|(_, _, class)| *class) {
                let kind = if class {
                    role(name).unwrap_or("type")
                } else {
                    kind
                };
                file.op(i + 1, kind, &symbol, &symbol, vec![]);
            }
            scope.push((indent, symbol, class));
        } else if let Some((_, caller, false)) = scope.last() {
            for call in CALL.captures_iter(text) {
                let name = &call[1];
                if let Some(method) = name.strip_prefix("self.") {
                    if let Some((owner, _)) = caller.rsplit_once('.') {
                        file.call(caller, &format!("{owner}.{method}"));
                    }
                } else if !name.contains('.') {
                    file.call(caller, name);
                }
            }
        }
    }
}

fn decorator(file: &mut Source<'_>, line: usize, attr: &str, name: &str, symbol: &str) -> bool {
    static STRING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"["']([^"']*)["']"#).unwrap());
    static ARG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"^\s*(?:(?:name|path|rule)\s*=\s*)?["']([^"']*)["']"#).unwrap()
    });
    let (path, args) = attr
        .trim_start_matches('@')
        .split_once('(')
        .unwrap_or((attr.trim_start_matches('@'), ""));
    let key = path.rsplit('.').next().unwrap_or_default();
    let value = ARG.captures(args).map(|c| c[1].to_owned());
    match key {
        "route" | "get" | "post" | "put" | "delete" | "patch" | "head" | "options"
        | "websocket" => {
            let Some(route) = value else {
                file.gap(line, "dynamic or multiline route path");
                return false;
            };
            let mut verbs = vec![key.to_uppercase()];
            if let Some((_, after)) = args.split_once("methods") {
                let list = after.split(']').next().unwrap_or_default();
                let explicit: Vec<_> = STRING
                    .captures_iter(list)
                    .map(|c| c[1].to_uppercase())
                    .collect();
                if explicit.is_empty() {
                    file.gap(line, "dynamic HTTP methods");
                } else {
                    verbs = explicit;
                }
            }
            for verb in verbs {
                file.op(line, "route", &format!("{verb} {route}"), symbol, vec![]);
            }
        }
        "command" | "group" => {
            let command = value.unwrap_or_else(|| name.replace('_', "-"));
            file.op(line, "command", &command, symbol, vec![]);
        }
        "option" => {
            let mut flags = STRING
                .captures_iter(args)
                .map(|c| c[1].to_owned())
                .take_while(|s| s.starts_with('-'));
            if let Some(primary) = flags.next() {
                file.op(line, "option", &primary, symbol, flags.collect());
            }
            return false;
        }
        "task" | "shared_task" | "periodic_task" | "actor" | "job" => {
            file.op(
                line,
                "job",
                value.as_deref().unwrap_or(symbol),
                symbol,
                vec![],
            );
        }
        "on_event" | "receiver" | "listener" | "handler" => {
            file.op(
                line,
                "event",
                value.as_deref().unwrap_or(symbol),
                symbol,
                vec![],
            );
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use crate::{Inventory, surface::Calls};

    #[test]
    fn links_decorators_to_implementation_and_preserves_dynamic_gaps() {
        let src = r#"
@app.route("/entries", methods=["GET", "POST"])
async def records():
    return read()

def read():
    return 3

@cli.command()
@click.option("--dry-run", "-n")
def get_items():
    pass

@shared_task(name="queue.sync")
def background():
    pass

@router.post(PREFIX + "/users")
def dynamic():
    pass

class EditorPage:
    def _private(self):
        pass
    def save(self):
        pass
"#;
        let mut index = Inventory::default();
        let mut calls = Calls::default();
        calls.index(&mut index, "app.py", "python", src);
        calls.finish(&mut index);
        let op = |name: &str| index.surfaces.iter().find(|s| s.name == name).unwrap();
        assert_eq!(op("GET /entries").symbol, "records");
        assert_eq!(op("POST /entries").symbol, "records");
        assert_eq!(op("read").callers.len(), 2);
        assert_eq!(op("get-items").kind, "command");
        assert_eq!(op("--dry-run").aliases, ["-n"]);
        assert_eq!(op("queue.sync").kind, "job");
        assert_eq!(op("EditorPage").kind, "screen");
        assert_eq!(op("EditorPage.save").kind, "method");
        assert!(!index.surfaces.iter().any(|s| s.name.contains("private")));
        assert_eq!(index.gaps.len(), 1);
        assert!(index.gaps[0].reason.contains("dynamic"));
    }
}
