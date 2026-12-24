//! Keep a local macro's references to surrounding bindings distinct from
//! later bindings at the call site. An expansion can itself generate both
//! a shadowing let and a new definition, so resolve each definition in the
//! round that reads it, but rename bindings only after expansion.
use super::{Delimiter, ExpansionOrigins, Ident, Pt, Rule, TokenTree};

#[derive(Default)]
pub(super) struct Captures(Vec<Binding>);

struct Binding {
    original: String,
    marker: String,
    site: usize,
    depth: u32,
    edit: usize,
}

fn punct(t: Option<&Pt>, c: char) -> bool {
    matches!(t, Some(Pt::Tok(TokenTree::Punct(p))) if p.as_char() == c)
}

// A metavariable is supplied by the caller. Only literal uses in the
// transcriber refer back to the local at the definition.
fn mark(body: &mut [Pt], name: &str, marker: &str) -> bool {
    let mut changed = false;
    let mut i = 0;
    while i < body.len() {
        if matches!(&body[i], Pt::Tok(TokenTree::Ident(n)) if n == "fn") {
            if let Some((_, end)) = super::named_function_parts(body, i) {
                i = end + 1;
                continue;
            }
        }
        if matches!(&body[i], Pt::Tok(TokenTree::Ident(n)) if n == "let") {
            let j = i + 1 + usize::from(matches!(body.get(i + 1), Some(Pt::Tok(TokenTree::Ident(n))) if n == "mut"));
            if matches!(body.get(j), Some(Pt::Tok(TokenTree::Ident(n))) if n == name) { break; }
        }
        // A constructor pattern binds its argument only in that arm.
        if punct(body.get(i + 1), '=') && punct(body.get(i + 2), '>') {
            let mut bindings = vec![];
            super::nested_arm_names(&body[i.saturating_sub(1)..=i], &mut bindings);
            if bindings.iter().any(|n| n == name) {
                i += 4;
                continue;
            }
        }
        if i > 1 && punct(body.get(i - 1), '!') && matches!(&body[i - 2], Pt::Tok(TokenTree::Ident(n)) if n == "stringify") {
            i += 1;
            continue;
        }
        let field = i > 0 && (punct(body.get(i - 1), '.') || punct(body.get(i - 1), '\''));
        let path = super::path_segment(body, i) || punct(body.get(i + 1), ':') || punct(body.get(i + 1), '!');
        match &mut body[i] {
            Pt::Tok(TokenTree::Ident(n)) if !field && !path && *n == name => {
                *n = Ident::new(marker, n.span());
                changed = true;
            }
            Pt::Group(Delimiter::Brace | Delimiter::Bracket | Delimiter::Parenthesis, inner, _)
            | Pt::Rep(inner, _, _, _) => changed |= mark(inner, name, marker),
            _ => {}
        }
        i += 1;
    }
    changed
}

impl Captures {
    pub(super) fn is_empty(&self) -> bool { self.0.is_empty() }

    pub(super) fn collect(&mut self, rules: &mut [Rule], text: &str, tokens: &[(u8, usize, usize)], depth: &[u32], at: usize, edit: usize) {
        let token = |i: usize| &text[tokens[i].1..tokens[i].2];
        let mut seen = Vec::new();
        for i in (0..at).rev() {
            if depth[i] < depth[at] { break; }
            if depth[i] != depth[at] || token(i) != "let" { continue; }
            let j = i + 1 + usize::from(token(i + 1) == "mut");
            if j + 1 >= at || tokens[j].0 != 0 || !matches!(token(j + 1), "=" | ":" | ";") { continue; }
            let name = token(j);
            if name == "_" || name.starts_with("r#") || seen.contains(&name) || !name.chars().all(|c| c.is_alphanumeric() || c == '_') { continue; }
            seen.push(name);
            let marker = format!("__zust_def_{}_{}", self.0.len(), name);
            if text.contains(&marker) { continue; }
            let mut used = false;
            for rule in &mut *rules { used |= mark(&mut rule.body, name, &marker); }
            if used {
                self.0.push(Binding { original: name.into(), marker, site: tokens[at].1, depth: depth[at], edit });
            }
        }
    }

    pub(super) fn finish(&self, text: &mut String, origins: &mut ExpansionOrigins) {
        if self.0.is_empty() { return; }
        let tokens = crate::lexer::tokenize(text.as_bytes());
        let (_, depth) = super::brackets(text.as_bytes(), &tokens);
        let token = |i: usize| &text[tokens[i].1..tokens[i].2];
        let binder = |i: usize, name: &str| {
            if token(i) != "let" { return None; }
            let j = i + 1 + usize::from(tokens.get(i + 1).is_some_and(|_| token(i + 1) == "mut"));
            (j < tokens.len() && token(j) == name).then_some(j)
        };
        let mut edits = vec![];
        let mut renamed = super::HashMap::default();
        let mut uses = vec![];
        for b in &self.0 {
            let mut site = b.site;
            for &(at, old, new) in &origins.edits[b.edit..] {
                if at + old <= site { site = site - old + new; }
            }
            let Some(last) = (0..tokens.len()).rfind(|&k| token(k) == b.marker) else { continue };
            // An invocation before the definition can have introduced a
            // binding of its own, including through a pattern fragment.
            let at = tokens.partition_point(|t| t.1 < site);
            let binding = (0..at).rev().take_while(|&i| depth[i] >= b.depth)
                .filter(|&i| depth[i] == b.depth).find_map(|i| binder(i, &b.original));
            let shadow = (at..last).filter(|&i| depth[i] == b.depth).find_map(|i| binder(i, &b.original));
            uses.push((b, last, binding));
            if let (Some(k), Some(end_name)) = (binding, shadow) {
                renamed.entry(k).or_insert_with(|| {
                    // The initializer of the new let still sees the previous value.
                    let stop = (end_name..tokens.len()).find(|&i| depth[i] == depth[k] && token(i) == ";").unwrap_or(end_name);
                    let mut initialized = false;
                    for i in k..stop {
                        if depth[i] == depth[k] && token(i) == ";" { initialized = true; }
                        if i != k && (!initialized || i == end_name || matches!(token(i - 1), "." | "'")) { continue; }
                        if token(i) == b.original { edits.push((tokens[i].1, tokens[i].2, &b.marker)); }
                    }
                    &b.marker
                });
            }
        }
        // An earlier use and a later use of different macros may still
        // refer to the same binding. Choose its final spelling only once.
        for (b, last, binding) in uses {
            let name = binding.and_then(|k| renamed.get(&k).copied()).unwrap_or(&b.original);
            if name != &b.marker {
                for i in 0..=last {
                    if token(i) == b.marker { edits.push((tokens[i].1, tokens[i].2, name)); }
                }
            }
        }
        edits.sort_unstable_by_key(|e| std::cmp::Reverse(e.0));
        edits.dedup_by_key(|e| e.0);
        for (start, end, name) in edits {
            origins.record(start, end - start, name.len());
            text.replace_range(start..end, name);
        }
    }
}
