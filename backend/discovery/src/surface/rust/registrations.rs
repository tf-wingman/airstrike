//! Static registration sites are stronger evidence than a function name.

use super::{Rust, literal, name};
use syn::{Expr, ExprMethodCall, Lit, Pat, Stmt, spanned::Spanned};

fn target(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Path(p) => Some(name(&p.path)),
        Expr::Call(c) => target(&c.func),
        Expr::Await(a) => target(&a.base),
        Expr::Closure(c) => target(&c.body),
        Expr::Async(block) => match block.block.stmts.first()? {
            Stmt::Expr(e, _) => target(e),
            _ => None,
        },
        _ => None,
    }
}

fn cli_input(expr: &Expr) -> bool {
    let named = |name: &str| {
        matches!(
            name,
            "arg" | "args" | "argv" | "flag" | "cmd" | "command" | "subcommand"
        )
    };
    match expr {
        Expr::Path(p) => p
            .path
            .segments
            .last()
            .is_some_and(|p| named(&p.ident.to_string())),
        Expr::Index(index) => cli_input(&index.expr),
        Expr::MethodCall(m) => cli_input(&m.receiver),
        Expr::Reference(r) => cli_input(&r.expr),
        Expr::Field(f) => matches!(&f.member, syn::Member::Named(n) if named(&n.to_string())),
        _ => false,
    }
}

impl Rust<'_, '_> {
    pub(super) fn dispatch(&mut self, node: &syn::ExprMatch) {
        if !cli_input(&node.expr) {
            return;
        }
        for arm in &node.arms {
            let patterns = match &arm.pat {
                Pat::Or(p) => p.cases.iter().collect::<Vec<_>>(),
                other => vec![other],
            };
            let mut labels = patterns.into_iter().filter_map(|pattern| match pattern {
                Pat::Lit(lit) => match &lit.lit {
                    Lit::Str(text) => Some(text.value()),
                    _ => None,
                },
                _ => None,
            });
            if let Some(label) = labels.next() {
                let kind = if label.starts_with('-') {
                    "option"
                } else {
                    "command"
                };
                let handler = target(&arm.body).unwrap_or_else(|| self.caller.clone());
                self.source.op(
                    arm.pat.span().start().line,
                    kind,
                    &label,
                    &handler,
                    labels.collect(),
                );
            }
        }
    }

    pub(super) fn call_registration(&mut self, line: usize, callee: &str, argument: Option<&Expr>) {
        let Some(argument) = argument else {
            return;
        };
        if matches!(
            callee.rsplit("::").next(),
            Some("spawn" | "spawn_local" | "spawn_blocking")
        ) {
            if let Some(job) = target(argument) {
                self.source.op(line, "job", &job, &job, vec![]);
                self.source.call(&self.caller, &job);
            } else {
                self.source
                    .gap(line, "background callback requires inspection");
            }
        } else if callee.ends_with("SimpleAction::new") || callee.ends_with("Button::with_label") {
            if let Some(label) = literal(argument) {
                self.source.op(line, "action", &label, &self.caller, vec![]);
            }
        } else if callee.ends_with("clap::Command::new")
            && let Some(command) = literal(argument)
        {
            self.source
                .op(line, "command", &command, &self.caller, vec![]);
        }
    }

    pub(super) fn method_registration(&mut self, call: &ExprMethodCall) {
        let line = call.method.span().start().line;
        let method = call.method.to_string();
        if method.starts_with("on_") || method.starts_with("invoke_") {
            self.source.symbol(line, "callback_binding", &method);
            self.source.call(&self.caller, &method);
        }
        let Some(argument) = call.args.first() else {
            return;
        };
        match method.as_str() {
            "route" | "route_service" | "nest" | "nest_service" => {
                let Some(route) = literal(argument) else {
                    self.source.gap(line, "dynamic route path");
                    return;
                };
                let handler = call.args.get(1);
                if method == "route"
                    && let Some(handler) = handler
                    && self.verbs(line, &route, handler, None)
                {
                    return;
                }
                let symbol = handler.and_then(target).unwrap_or_default();
                self.source.op(line, "route", &route, &symbol, vec![]);
                if symbol.is_empty() {
                    self.source.gap(line, "route handler requires inspection");
                }
            }
            "listen" | "listen_global" | "subscribe" | "emit" | "emit_all" | "on" => {
                if let Some(event) = literal(argument) {
                    let handler = if method.starts_with("emit") {
                        None
                    } else {
                        call.args.get(1).and_then(target)
                    };
                    self.source.op(
                        line,
                        "event",
                        &event,
                        handler.as_deref().unwrap_or(&self.caller),
                        vec![],
                    );
                }
            }
            "button" | "menu_button" | "toggle_button" => {
                if let Some(label) = literal(argument) {
                    self.source.op(line, "action", &label, &self.caller, vec![]);
                }
            }
            "subcommand" => {
                let mut builder = argument;
                let mut aliases = Vec::new();
                while let Expr::MethodCall(m) = builder {
                    if matches!(m.method.to_string().as_str(), "alias" | "visible_alias") {
                        aliases.extend(m.args.first().and_then(literal));
                    }
                    builder = &m.receiver;
                }
                if let Expr::Call(command) = builder
                    && let Some(label) = command.args.first().and_then(literal)
                {
                    self.source
                        .op(line, "command", &label, &self.caller, aliases);
                } else {
                    self.source.gap(line, "dynamic command registration");
                }
            }
            _ => {}
        }
    }

    // Retain all verbs in a chain such as get(list).post(create). A .to(handler)
    // adapter can supply the callback for a method declared earlier.
    fn verbs(&mut self, line: usize, route: &str, expr: &Expr, callback: Option<String>) -> bool {
        let (method, handler, previous) = match expr {
            Expr::Call(call) => (
                target(&call.func).unwrap_or_default(),
                call.args.first(),
                None,
            ),
            Expr::MethodCall(call) => (
                call.method.to_string(),
                call.args.first(),
                Some(&*call.receiver),
            ),
            _ => return false,
        };
        let verb = method.rsplit("::").next().unwrap_or_default();
        let callback = callback.or_else(|| handler.and_then(target));
        let mut found = false;
        if matches!(
            verb,
            "get" | "put" | "post" | "patch" | "delete" | "options" | "head" | "any"
        ) {
            let name = format!("{} {route}", verb.to_uppercase());
            self.source.op(
                line,
                "route",
                &name,
                callback.as_deref().unwrap_or_default(),
                vec![],
            );
            if let Some(handler) = &callback {
                self.source.call(&self.caller, handler);
            } else {
                self.source.gap(line, "route callback requires inspection");
            }
            found = true;
        }
        if let Some(previous) = previous {
            found |= self.verbs(
                line,
                route,
                previous,
                if verb == "to" { callback } else { None },
            );
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use crate::{Inventory, surface::Calls};
    #[test]
    fn literal_cli_branches_and_builder_chains_link_aliases_to_commands() {
        let text = r#"
fn main() {
    Command::new("app").subcommand(Command::new("import").visible_alias("load").about("Read a file"));
    match args[1].as_str() {
        "show" | "ls" => list(),
        "--version" | "-V" => print_version(),
        _ => usage(),
    }
    match unrelated { "ignore" => run(), _ => return }
}
"#;
        let mut calls = Calls::default();
        let mut index = Inventory::default();
        calls.index(&mut index, "src/main.rs", "rust", text);
        calls.finish(&mut index);
        let op = |name: &str| index.surfaces.iter().find(|s| s.name == name).unwrap();
        assert_eq!(op("import").aliases, ["load"]);
        assert_eq!(op("show").aliases, ["ls"]);
        assert_eq!(op("show").symbol, "list");
        assert_eq!(op("--version").kind, "option");
        assert!(!index.surfaces.iter().any(|s| s.name == "ignore"));
    }

    #[test]
    fn records_chained_routes_and_callbacks_from_multiple_clients() {
        let text = r#"
fn configure() {
    Router::new().route("/items", get(list).post(create))
                 .route("/health", web::get().to(health))
                 .route(dynamic(), get(run));
    tokio::spawn(sync_queue());
    ui.button("Save");
    app.listen("finished", refresh);
    tauri::generate_handler![start, bridge::stop];
}
"#;
        let mut calls = Calls::default();
        let mut index = Inventory::default();
        calls.index(&mut index, "src/lib.rs", "rust", text);
        calls.finish(&mut index);
        for (kind, name, symbol) in [
            ("route", "GET /items", "list"),
            ("route", "POST /items", "create"),
            ("route", "GET /health", "health"),
            ("action", "Save", "configure"),
            ("job", "sync_queue", "sync_queue"),
            ("event", "finished", "refresh"),
            ("command", "stop", "bridge::stop"),
        ] {
            assert!(
                index
                    .surfaces
                    .iter()
                    .any(|s| s.kind == kind && s.name == name && s.symbol == symbol),
                "{name}"
            );
        }
        assert_eq!(index.gaps.len(), 1);
        assert!(index.gaps[0].reason.contains("dynamic route"));
    }
}
