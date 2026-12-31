//! Parse Rust declarations without compiling or loading procedural macros.

mod registrations;

use super::{Source, role};
use heck::ToKebabCase;
use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use std::ops::Range;
use syn::{
    Attribute, Expr, Ident, Lit, Meta, Token, Type, UseTree, Visibility,
    punctuated::Punctuated,
    visit::{self, Visit},
};

pub(super) fn inspect(source: &mut Source<'_>, text: &str, masked: Option<Range<usize>>) {
    let file = match syn::parse_file(text) {
        Ok(file) => file,
        Err(error) => {
            source.gap(
                error.span().start().line,
                "Rust declarations could not be parsed in full",
            );
            let Some(file) = declarations(text, masked) else {
                return;
            };
            file
        }
    };
    Rust {
        source,
        scope: String::new(),
        caller: String::new(),
        public_trait: false,
    }
    .visit_file(&file);
}

fn declarations(text: &str, masked: Option<Range<usize>>) -> Option<syn::File> {
    let tokens = match text.parse::<TokenStream>() {
        Ok(tokens) => tokens,
        Err(error) => {
            // A withheld line can remove one delimiter. Omit the damaged
            // region, including nested declarations, and require valid Rust
            // on either side. Only the filtered text is available here.
            let span = masked?;
            let location = error.span();
            let at = text.as_bytes().get(location.byte_range().start)?;
            if !b"{}()[]".contains(at) {
                return None;
            }
            let n = location.start().line.checked_sub(1)?;
            let skipped = span.start.min(n)..span.end.max(n + 1);
            let mut remaining = String::new();
            for (i, line) in text.lines().enumerate() {
                // A dangling attribute must not bind to the next function.
                if i == skipped.start {
                    syn::parse_file(&remaining).ok()?;
                }
                if !skipped.contains(&i) {
                    remaining.push_str(line);
                }
                remaining.push('\n');
            }
            return syn::parse_file(&remaining).ok();
        }
    };
    // Withholding a line can leave an incomplete expression. Keep only
    // top-level declarations from the already filtered token stream.
    let outer = tokens
        .into_iter()
        .map(|item| match item {
            TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => {
                TokenTree::Group(Group::new(Delimiter::Brace, TokenStream::new()))
            }
            token => token,
        })
        .collect();
    syn::parse2(outer).ok()
}

struct Rust<'a, 's> {
    source: &'a mut Source<'s>,
    scope: String,
    caller: String,
    public_trait: bool,
}

fn exported(vis: &Visibility) -> bool {
    matches!(vis, Visibility::Public(_))
}

fn literal(value: &Expr) -> Option<String> {
    match value {
        Expr::Lit(lit) => match &lit.lit {
            Lit::Str(s) => Some(s.value()),
            Lit::Char(c) => Some(c.value().to_string()),
            _ => None,
        },
        _ => None,
    }
}

fn name(path: &syn::Path) -> String {
    path.segments
        .iter()
        .map(|part| part.ident.to_string())
        .collect::<Vec<_>>()
        .join("::")
}

fn has(attrs: &[Attribute], needle: &str) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|s| s.ident == needle)
            || (attr.path().is_ident("derive")
                && attr.meta.require_list().is_ok_and(|l| {
                    l.tokens
                        .to_string()
                        .split([' ', ',', ':'])
                        .any(|s| s == needle)
                }))
    })
}

fn values(attrs: &[Attribute], keys: &[&str]) -> Vec<String> {
    let mut values = Vec::new();
    for attr in attrs {
        let Ok(items) = attr.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        else {
            continue;
        };
        for item in items {
            if !keys.iter().any(|key| item.path().is_ident(key)) {
                continue;
            }
            match item {
                Meta::NameValue(v) => match v.value {
                    Expr::Array(list) => values.extend(list.elems.iter().filter_map(literal)),
                    other => values.extend(literal(&other)),
                },
                Meta::Path(_) => values.push(String::new()),
                _ => {}
            }
        }
    }
    values
}

fn aliases(attrs: &[Attribute]) -> Vec<String> {
    values(
        attrs,
        &["alias", "aliases", "visible_alias", "visible_aliases"],
    )
}

impl Rust<'_, '_> {
    fn qualify(&self, name: &str) -> String {
        if self.scope.is_empty() {
            name.to_owned()
        } else {
            format!("{}::{name}", self.scope)
        }
    }

    fn function(
        &mut self,
        ident: &Ident,
        attrs: &[Attribute],
        public: bool,
        body: Option<&syn::Block>,
    ) {
        let raw = ident.to_string();
        let symbol = self.qualify(&raw);
        let line = ident.span().start().line;
        let kind = if self.scope.is_empty() {
            "function"
        } else {
            "method"
        };
        self.source.symbol(line, kind, &symbol);
        let mut exposed = false;
        for attr in attrs {
            let verb = attr
                .path()
                .segments
                .last()
                .map(|s| s.ident.to_string())
                .unwrap_or_default();
            if matches!(
                verb.as_str(),
                "get" | "post" | "put" | "delete" | "head" | "patch" | "route"
            ) {
                let Ok(path) = attr.parse_args::<syn::LitStr>() else {
                    self.source.gap(line, "route arguments require inspection");
                    continue;
                };
                let route = format!("{} {}", verb.to_uppercase(), path.value());
                self.source.op(
                    attr.path().segments[0].ident.span().start().line,
                    "route",
                    &route,
                    &symbol,
                    Vec::new(),
                );
                exposed = true;
            }
        }
        if !exposed {
            let role = if ident == "main" && self.scope.is_empty() {
                Some("entrypoint")
            } else if has(attrs, "command") {
                Some("command")
            } else if has(attrs, "wasm_bindgen") || has(attrs, "no_mangle") {
                Some("export")
            } else {
                public.then_some(kind)
            };
            if let Some(role) = role {
                self.source.op(line, role, &symbol, &symbol, aliases(attrs));
            }
        }
        if let Some(block) = body {
            let old = std::mem::replace(&mut self.caller, symbol);
            self.visit_block(block);
            self.caller = old;
        }
    }

    fn reexport(&mut self, prefix: &str, tree: &UseTree) {
        let (symbol, alias, line) = match tree {
            UseTree::Path(p) => return self.reexport(&format!("{prefix}{}::", p.ident), &p.tree),
            UseTree::Group(g) => {
                for item in &g.items {
                    self.reexport(prefix, item);
                }
                return;
            }
            UseTree::Glob(g) => {
                return self.source.gap(
                    g.star_token.span.start().line,
                    "wildcard export requires resolution",
                );
            }
            UseTree::Name(n) => (
                format!("{prefix}{}", n.ident),
                n.ident.to_string(),
                n.ident.span().start().line,
            ),
            UseTree::Rename(n) => (
                format!("{prefix}{}", n.ident),
                n.rename.to_string(),
                n.ident.span().start().line,
            ),
        };
        self.source.op(
            line,
            "export",
            &self.qualify(&alias),
            &symbol,
            vec![symbol.clone()],
        );
    }
}

impl<'ast> Visit<'ast> for Rust<'_, '_> {
    fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
        self.function(
            &node.sig.ident,
            &node.attrs,
            exported(&node.vis),
            Some(&node.block),
        );
    }

    fn visit_impl_item_fn(&mut self, node: &'ast syn::ImplItemFn) {
        self.function(
            &node.sig.ident,
            &node.attrs,
            exported(&node.vis),
            Some(&node.block),
        );
    }

    fn visit_trait_item_fn(&mut self, node: &'ast syn::TraitItemFn) {
        self.function(
            &node.sig.ident,
            &node.attrs,
            self.public_trait,
            node.default.as_ref(),
        );
    }

    fn visit_item_trait(&mut self, node: &'ast syn::ItemTrait) {
        let symbol = self.qualify(&node.ident.to_string());
        let line = node.ident.span().start().line;
        self.source.symbol(line, "trait", &symbol);
        self.public_trait = exported(&node.vis);
        if self.public_trait {
            self.source.op(line, "interface", &symbol, &symbol, vec![]);
        }
        let old = std::mem::replace(&mut self.scope, symbol);
        visit::visit_item_trait(self, node);
        self.scope = old;
        self.public_trait = false;
    }

    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        let symbol = self.qualify(&node.ident.to_string());
        let old = std::mem::replace(&mut self.scope, symbol);
        visit::visit_item_mod(self, node);
        self.scope = old;
    }

    fn visit_item_impl(&mut self, node: &'ast syn::ItemImpl) {
        let Type::Path(ty) = node.self_ty.as_ref() else {
            return;
        };
        let symbol = self.qualify(&name(&ty.path));
        let old = std::mem::replace(&mut self.scope, symbol);
        visit::visit_item_impl(self, node);
        self.scope = old;
    }

    fn visit_item_use(&mut self, node: &'ast syn::ItemUse) {
        if exported(&node.vis) {
            self.reexport("", &node.tree);
        }
    }

    fn visit_item_struct(&mut self, node: &'ast syn::ItemStruct) {
        let raw = node.ident.to_string();
        let symbol = self.qualify(&raw);
        let line = node.ident.span().start().line;
        self.source.symbol(line, "struct", &symbol);
        let cli = has(&node.attrs, "Parser") || has(&node.attrs, "Args");
        if cli || exported(&node.vis) || role(&raw).is_some() {
            let kind = if cli {
                "interface"
            } else {
                role(&raw).unwrap_or("type")
            };
            self.source.op(line, kind, &symbol, &symbol, vec![]);
        }
        for field in &node.fields {
            let Some(ident) = &field.ident else {
                continue;
            };
            if !has(&field.attrs, "arg") && !has(&field.attrs, "clap") {
                continue;
            }
            let option = |key: &str, prefix: &str, default: String| {
                values(&field.attrs, &[key]).first().map(|value| {
                    format!(
                        "{prefix}{}",
                        if value.is_empty() { &default } else { value }
                    )
                })
            };
            let mut names = [
                option("long", "--", ident.to_string().to_kebab_case()),
                option("short", "-", ident.to_string().chars().take(1).collect()),
            ]
            .into_iter()
            .flatten();
            if let Some(primary) = names.next() {
                let mut other: Vec<_> = names.collect();
                other.extend(aliases(&field.attrs).into_iter().map(|s| format!("--{s}")));
                self.source.op(
                    ident.span().start().line,
                    "option",
                    &primary,
                    &format!("{symbol}::{ident}"),
                    other,
                );
            }
        }
    }

    fn visit_item_enum(&mut self, node: &'ast syn::ItemEnum) {
        let raw = node.ident.to_string();
        let symbol = self.qualify(&raw);
        let line = node.ident.span().start().line;
        let clap = has(&node.attrs, "Subcommand");
        let category = if clap { Some("command") } else { role(&raw) };
        self.source.symbol(line, "enum", &symbol);
        if exported(&node.vis) && category.is_none() {
            self.source.op(line, "type", &symbol, &symbol, vec![]);
        }
        for variant in &node.variants {
            let qualified = format!("{symbol}::{}", variant.ident);
            let line = variant.ident.span().start().line;
            self.source.symbol(line, "variant", &qualified);
            if let Some(kind) = category {
                let name = values(&variant.attrs, &["name", "rename"])
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| {
                        if clap {
                            variant.ident.to_string().to_kebab_case()
                        } else {
                            qualified.clone()
                        }
                    });
                self.source
                    .op(line, kind, &name, &qualified, aliases(&variant.attrs));
            }
        }
    }

    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        if let Some(last) = node.path.segments.last()
            && last.ident == "generate_handler"
        {
            match node.parse_body_with(Punctuated::<syn::Path, Token![,]>::parse_terminated) {
                Ok(paths) => {
                    for path in paths {
                        if let Some(part) = path.segments.last() {
                            self.source.op(
                                part.ident.span().start().line,
                                "command",
                                &part.ident.to_string(),
                                &name(&path),
                                vec![],
                            );
                        }
                    }
                }
                Err(_) => self
                    .source
                    .gap(last.ident.span().start().line, "dynamic command registry"),
            }
        }
        visit::visit_macro(self, node);
    }

    fn visit_expr_path(&mut self, path: &'ast syn::ExprPath) {
        if path.path.segments.len() > 1 {
            self.source.call(&self.caller, &name(&path.path));
        }
        visit::visit_expr_path(self, path);
    }

    fn visit_expr_match(&mut self, node: &'ast syn::ExprMatch) {
        self.dispatch(node);
        visit::visit_expr_match(self, node);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(path) = call.func.as_ref() {
            let called = name(&path.path);
            self.source.call(&self.caller, &called);
            self.call_registration(
                call.paren_token.span.open().start().line,
                &called,
                call.args.first(),
            );
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if matches!(&*call.receiver, Expr::Path(p) if p.path.is_ident("self")) {
            self.source
                .call(&self.caller, &self.qualify(&call.method.to_string()));
        }
        self.method_registration(call);
        visit::visit_expr_method_call(self, call);
    }
}
