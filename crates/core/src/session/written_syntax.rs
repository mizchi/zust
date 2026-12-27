//! Check delimiters and edition-sensitive names before module flattening or macro expansion changes their spelling.
use super::parens;

fn denied(src: &str, pos: usize, lint: &str, group: &str) -> bool {
    level(src, pos, lint, group, 0)
}

pub(super) fn level(src: &str, pos: usize, lint: &str, group: &str, initial: u8) -> bool {
    let line = src[..pos].matches('\n').count() as u32 + 1;
    let column = src[..pos].rsplit('\n').next().unwrap_or("").chars().count() as u32;
    level_at(&super::lint_source_scopes(src, lint, group), (line, column), initial)
}

pub(super) fn level_at(scopes: &[crate::program::LintScope], pos: (u32, u32), initial: u8) -> bool {
    let mut levels = (initial, false);
    for &(start, end, level, names) in scopes {
        if start <= pos && pos < end {
            parens::apply(&mut levels, level, names);
        }
    }
    parens::denied(levels)
}

/// Do not tokenize a whole crate for an uncommon spelling. These are only
/// candidate tests. Check word boundaries and token context in the full pass.
pub(super) fn needed(src: &str, edition: u16, attrs: bool, has_await: bool, has_bang: bool, has_use: bool) -> bool {
    let b = src.as_bytes();
    let has = |word: &[u8]| memchr::memmem::find(b, word).is_some();
    let after = |word: &[u8], previous: &str| memchr::memmem::find_iter(b, word).any(|at| {
        let before = src[..at].trim_end();
        before.ends_with(previous) || before.ends_with("*/")
    });
    if edition >= 2021 && has(b"...") || has(b"Fn") && (has(b"Fn<") || has(b"FnMut<") || has(b"FnOnce<"))
        || attrs && edition >= 2018 && has(b"trait ") && after(b"#[", "(")
    {
        return true;
    }
    if has_bang && (has(b"!let") || has(b"! let")) || has(b"let self") || attrs && has(b"#![path")
        || memchr::memchr(b'\'', b).is_some() && (has(b"break '") || has(b"continue '")) && has(b"fn ")
        || has_use && has(b"use ") && has(b"fn ") && memchr::memchr(b'<', b).is_some()
            && memchr::memmem::find_iter(b, b"use ").any(|i| b.get(i + 4).is_some_and(u8::is_ascii_uppercase))
    {
        return true;
    }
    if has_use && edition >= 2018 && (has(b"as cfg") || attrs && (has(b"use inline") || has(b"use ignore") || has(b"use rustfmt") || has(b"use clippy"))) {
        return true;
    }
    if has_bang && has(b"macro_export") && has(b"crate") { return true; }
    if has_bang && has_use && has(b"use ") && (has(b"macro_export") || has(b"::*") && (has(b"macro_rules") || has(b"prelude"))) {
        return true;
    }
    if memchr::memchr(b'*', b).is_some()
        && (has(b"null") || memchr::memmem::find_iter(b, b"as").any(|i| {
            src[..i].trim_end().ends_with('0') && src[i + 2..].trim_start().starts_with('*')
        }))
    {
        return true;
    }
    if memchr::memchr(b'/', b).is_some() && (has(b"//!") || has(b"/*!")) {
        return true;
    }
    let has_upper_s = memchr::memchr(b'S', b).is_some();
    if has_await || has_upper_s && has(b"Self::<") || !src.is_ascii() || has_bang && after(b"macro_rules", "pub") {
        return true;
    }
    // Search for attribute introducers once. Only inspect the name here,
    // leaving nested inputs and comments to the token pass.
    if attrs && has(b"as derive") { return true; }
    if attrs && memchr::memchr_iter(b'#', b).any(|i| {
        let rest = src[i + 1..].trim_start();
        let rest = rest.strip_prefix('!').map(str::trim_start).unwrap_or(rest);
        let Some(input) = rest.strip_prefix('[').map(str::trim_start) else {
            return rest.starts_with('/');
        };
        if input.starts_with("derive(") {
            return input.split_once(')').is_some_and(|(paths, _)| paths.contains("::"));
        }
        if let Some(rest) = input.strip_prefix("allow") {
            let args = rest.trim_start();
            return args.starts_with(['[', '{', ':']) || args.strip_prefix('(').is_some_and(|args| {
                args.split(')').next().is_some_and(|list| list.contains(['-', ':', '=', '(', '/'])
                    || list.split(',').any(|entry| entry.trim().contains(char::is_whitespace)))
            });
        }
        input.starts_with("deny") || input.starts_with("forbid") || input.starts_with("warn")
            || input.starts_with("expect") || input.starts_with("ignore") || input.starts_with("should_panic")
            || input.starts_with("rustc_") || input.starts_with("core::prelude") || input.starts_with("std::prelude")
            || input.starts_with('/') || input.starts_with("cfg_attr")
            || input.starts_with("doc") && input[3..].trim_start().strip_prefix('=').is_some_and(|s| s.trim_start().starts_with('$'))
            || input.starts_with("macro_use") || input.starts_with("target_feature") || input.starts_with("track_caller")
            || input.starts_with("deprecated") || input.starts_with("link(") || input.starts_with("crate_type") || input.starts_with("crate_name")
            || input.starts_with("recursion_limit") || input.starts_with("type_length_limit")
            || input.starts_with("inline") && input.split_once(']').is_some_and(|(_, tail)| {
                let tail = tail.trim_start();
                tail.starts_with("struct") || tail.starts_with("enum") || tail.starts_with("union")
            })
    }) {
        return true;
    }
    if memchr::memchr(b'y', b).is_some() && (has(b"async") || has(b"try") && memchr::memmem::find_iter(b, b"try")
        .any(|i| i == 0 || !b[i - 1].is_ascii_alphanumeric()) || memchr::memmem::find_iter(b, b"dyn").any(|i| {
            src[i + 3..].trim_start().starts_with(['=', ':', ';', '(', '{', '<', ',', ')', '}'])
        })) {
        return true;
    }
    // Restrict the entry point prefilter to the extern declaration.
    // An unrelated extern block is common in binaries with a Rust main.
    if memchr::memmem::find_iter(b, b"extern").any(|at| {
        let tail = &src[at + 6..];
        let header = tail.split_once('}').map_or(tail, |(decl, _)| decl);
        header.contains("main") || header.contains("type ")
    })
        || memchr::memmem::find_iter(b, b"trait ").any(|i| {
            let body = &src[i + 6..];
            let Some((_, rest)) = body.split_once('{') else { return false };
            if edition == 2015 && rest.contains('[') { return true; }
            let start = rest.trim_start();
            let field = start.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_');
            field.len() != start.len() && field.trim_start().starts_with(':')
        })
    {
        return true;
    }
    if edition >= 2024 && memchr::memmem::find_iter(b, b"gen").any(|at| {
        let id = |ch: u8| ch == b'_' || ch.is_ascii_alphanumeric();
        (at == 0 || !id(b[at - 1])) && !b.get(at + 3).is_some_and(|&c| id(c))
    }) {
        return true;
    }
    memchr::memchr_iter(b'_', b).any(|i| {
        if b.get(i + 1).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') { return false; }
        let before = src[..i].trim_end();
        if before.ends_with("mut") || before.ends_with("const") && (before[..before.len() - 5].trim_end().ends_with('*') || has(b"trait ") || has(b"impl ")) {
            return true;
        }
        let rest = src[i + 1..].trim_start();
        before.ends_with([',', '{']) && (rest.starts_with([',', '}', '(', '{']) || rest.starts_with('=') && !rest.starts_with("=>"))
            && has(b"enum ")
    })
        || memchr::memchr_iter(b'/', b).any(|i| matches!(b.get(i + 1..i + 3), Some(b"//" | b"**" | b"/!" | b"*!")))
        || has_upper_s && after(b"Self", "let") || after(b"super", "let") || after(b"crate", "let")
        || memchr::memmem::find_iter(b, b"static").any(|i| src[i + 6..].trim_start().starts_with("fn"))
}

/// Resolve macro names that a glob makes visible at a call site. A macro
/// definition's body is opaque here, as are the inputs to other macros.
/// Keep block imports separate from those of an adjacent function.
fn macro_glob_error(src: &str, tokens: &[(u8, usize, usize)], ends: &[usize]) -> Option<String> {
    let word = |i: usize| tokens.get(i).map_or("", |&(_, a, b)| &src[a..b]);
    let mut scope = vec![0usize];
    let mut modules = Vec::new();
    let mut exports = Vec::new();
    let mut members = Vec::new();
    let mut explicit = Vec::new();
    let mut imports = Vec::new();
    let mut defs = Vec::new();
    let mut generated_exports = Vec::new();
    let mut calls = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let k = i;
        i += 1;
        let current = *scope.last()?;
        match word(k) {
            "macro_rules" if word(k + 1) == "!" => {
                defs.push((current, word(k + 2), k));
                if k >= 4 && word(k - 4) == "#" && word(k - 2) == "macro_export" && word(k - 1) == "]" {
                    exports.push((current, word(k + 2)));
                }
                // A single-arm definition that always exports a nested
                // macro creates a macro-expanded root binding on invocation.
                let end = *ends.get(k + 3)?;
                let arm = ends.get(k + 4).copied().unwrap_or(usize::MAX);
                if arm < end && word(arm+1) == "=" && word(arm+2) == ">"
                    && ends.get(arm+3).is_some_and(|&close| close < end && (close+1..end).all(|j| matches!(word(j), ";" | ",")))
                {
                    for j in arm+4..end {
                        if word(j) == "macro_export" && word(j+1) == "]" && word(j+2) == "macro_rules"
                            && word(j+3) == "!" && tokens.get(j+4).is_some_and(|t| t.0 == 0)
                        {
                            generated_exports.push((word(k+2), word(j+4)));
                        }
                    }
                }
                i = ends.get(k + 3)?.checked_add(1)?;
            }
            "mod" if word(k + 2) == "{" => {
                modules.push((word(k + 1), k + 2));
                members.push((current, word(k + 1)));
            }
            "struct" | "enum" | "fn" | "const" | "type" | "union" | "trait" | "static" => members.push((current, word(i))),
            "{" => scope.push(k + 1),
            "}" => { scope.pop()?; }
            "#" if word(i) == "[" => i = ends[i].checked_add(1)?,
            "use" => {
                let mut leaves = vec![];
                let start = if word(i) == ":" && word(i + 1) == ":" { i + 2 } else { i };
                i = super::use_leaves(src.as_bytes(), tokens, ends, start, &mut vec![], &mut leaves, None);
                for leaf in leaves {
                    let path: Vec<_> = leaf.segs.iter().map(|&j| word(j)).collect();
                    let binding = if leaf.glob == 2 { "*" } else { word(leaf.end - 1) };
                    if binding != "*" && path.len() >= 2 {
                        explicit.push((current, path.clone(), leaf.start));
                    }
                    imports.push((current, path, binding));
                }
            }
            "!" if k > 0 && tokens[k - 1].0 == 0 && matches!(word(i), "(" | "[" | "{") => {
                if k < 2 || word(k - 2) != ":" {
                    calls.push((k - 1, scope.clone()));
                } else if k >= 4 && word(k - 4) == "crate" && word(k - 3) == ":" {
                    explicit.push((current, vec!["crate", word(k - 1)], k - 4));
                }
                i = ends[i].checked_add(1)?;
            }
            _ => {}
        }
    }
    // A macro_export definition lives at the crate root. A parent's
    // textual macro scope does not create a named module member.
    for (from, path, at) in explicit {
        let (name, prefix) = path.split_last()?;
        if prefix == ["crate"] && generated_exports.iter().any(|&(outer, inner)| {
            inner == *name && calls.iter().any(|(idx, _)| word(*idx) == outer)
        }) && level(src, tokens[at].1, "macro_expanded_macro_exports_accessed_by_absolute_paths", "future_incompatible", 2) {
            let pos = crate::parse::pos_at(src, tokens[at].1, crate::parse::Pos { line: 1, col: 0 });
            return Some(format!("{}:{}: macro-expanded `macro_export` macros from the current crate cannot be referred to by absolute paths", pos.line, pos.col + 1));
        }
        if !exports.iter().any(|(_, n)| n == name) { continue; }
        let target = match prefix {
            ["super"] => modules.iter().filter(|&&(_, open)| open + 1 < from && from < ends[open])
                .map(|&(_, open)| open + 1).max().unwrap_or(0),
            ["self", module] => modules.iter().find(|&&(n, open)| n == *module && open + 1 > from && from > 0 && open < ends[from - 1])
                .map(|&(_, open)| open + 1).unwrap_or(0),
            _ => continue,
        };
        if target == 0 || !exports.contains(&(target, *name)) || members.contains(&(target, *name))
            || imports.iter().any(|&(s, _, n)| s == target && (n == *name || n == "*")) { continue; }
        let line = src[..tokens[at].1].matches('\n').count() + 1;
        return Some(format!("{line}:1: unresolved import `{}` (E0432)", path.join("::")));
    }
    let prelude = |p: &[&str]| matches!(p, ["std" | "core"] | ["std" | "core", "prelude", "v1" | "rust_2015" | "rust_2018" | "rust_2021" | "rust_2024"]);
    for (call, scopes) in calls {
        let name = word(call);
        let start = scopes.iter().rposition(|&s| modules.iter().any(|&(_, open)| open + 1 == s)).unwrap_or(0);
        let local = &scopes[start..];
        if defs.iter().any(|&(s, n, k)| scopes.contains(&s) && n == name && k < call)
            || imports.iter().any(|(s, _, n)| local.contains(s) && *n == name) { continue; }
        let mut origins = Vec::new();
        for (s, path, binding) in &imports {
            if !local.contains(s) || *binding != "*" { continue; }
            if prelude(path) && name == "panic" {
                origins.push((path[0], name));
                continue;
            }
            let [module] = path.as_slice() else { continue };
            let mut matching = modules.iter().filter(|(n, _)| n == module);
            let Some(&(_, open)) = matching.next() else { continue };
            if matching.next().is_some() { continue; }
            for (from, export, alias) in &imports {
                if *from != open + 1 { continue; }
                if *alias == "*" && name == "panic" && prelude(export) {
                    origins.push((export[0], name));
                } else if *alias == name && let Some((&item, prefix)) = export.split_last() {
                    if prelude(prefix) && matches!(item, "panic" | "env" | "assert" | "todo" | "unreachable" | "unimplemented" | "stringify" | "concat" | "format_args") {
                        origins.push((prefix[0], item));
                    } else if prefix.is_empty() && defs.iter().any(|&(s, n, _)| s == *from && n == item) {
                        origins.push((*module, item));
                    }
                }
            }
        }
        origins.sort_unstable();
        origins.dedup();
        let pos = tokens[call].1;
        if origins.len() > 1 || name == "panic" && origins.first().is_some_and(|&(root, item)| {
            item != "panic" || !matches!(root, "std" | "core")
                || root != (if src.contains("no_std") { "core" } else { "std" })
                    && level(src, pos, "ambiguous_panic_imports", "", 1)
        }) {
            let line = src[..pos].matches('\n').count() + 1;
            let col = src[..pos].rsplit('\n').next()?.chars().count() + 1;
            return Some(format!("{line}:{col}: `{name}` is ambiguous (E0659)"));
        }
    }
    None
}

// This pass runs before cfg expansion. Only diagnose an unconditional
// root entry point. Library crates may export a function named main.
fn entry_point(src: &str) -> bool {
    !src.contains("cfg(") && !crate::cfg::leading_inner_attrs(src).iter().any(|&(_, attr)| {
        let attr = crate::cfg::trim_trivia(attr);
        attr == "no_main" || attr.strip_prefix("crate_type").is_some_and(|tail| {
            tail.trim_start().strip_prefix('=').is_some_and(|kind| kind.trim() != "\"bin\"")
        })
    })
}

pub(super) fn prelude_attribute(name: &str) -> bool {
    matches!(name, "allow" | "warn" | "deny" | "forbid" | "expect" | "ignore" | "inline" | "deprecated")
}

pub(super) fn check(src: &str, edition: u16, externs: &[(usize, String)]) -> Option<String> {
    let migration = edition < 2024 && (src.contains("keyword_idents") || src.contains("_compatibility"));
    let paths = edition < 2018 && (src.contains("absolute_paths_not_starting_with_crate") || src.contains("rust_2018_compatibility"));
    let intrinsic = src.contains("rustc_intrinsic") && !src.contains("feature(intrinsics)");
    let docs = src.contains("///") || src.contains("/**") || src.contains("//!") || src.contains("/*!");

    let tokens = crate::lexer::tokenize_shared(src.as_bytes());
    if let Some(e) = crate::lexer::delimiter_error(src.as_bytes(), &tokens) {
        return Some(e);
    }
    let word = |i: usize| tokens.get(i).and_then(|&(_, a, b)| src.get(a..b)).unwrap_or("");
    if src.contains("missing_docs") && !src.contains("//!") && !src.contains("/*!") && !src.contains("doc =") && !src.contains("doc=")
        && parens::denied(parens::crate_levels_in_group(src, "missing_docs", "", (0, false)))
    {
        let start = tokens.first()?.1;
        let line = src[..start].matches('\n').count() + 1;
        return Some(format!("{line}:1: missing documentation for the crate"));
    }
    if src.contains("missing_copy_implementations") && let Some(issue) = missing_copy(src) {
        return Some(issue);
    }
    let unused_unsafe = src.contains("unsafe") && (src.contains("unused") || src.contains("warnings"));
    let has_imports = src.contains("use ");
    let shadows_derive = src.contains("as derive");
    let snake_modules = src.contains("non_snake_case") || src.contains("nonstandard_style");
    let upper_consts = src.contains("non_upper_case_globals") || src.contains("nonstandard_style");
    let redundant = src.contains("redundant_imports");
    let shorthand = src.contains("non_shorthand_field_patterns");
    let mut close = None;
    if src.contains('!') && (src.contains("macro_export") && (src.contains("use ") || src.contains("crate"))
        || src.contains("use ") && src.contains("::*") && (src.contains("prelude") || src.contains("macro_rules")))
        && let Some(msg) = macro_glob_error(src, &tokens, close.get_or_insert_with(|| super::delimiter_ends(src.as_bytes(), &tokens)))
    {
        return Some(msg);
    }
    let mut bodies = Vec::new();
    let mut builtin_imports = Vec::new();
    let async_trait_lint = src.contains("async_fn_in_trait") || src.contains("warnings");
    let async_closure_lint = src.contains("closure_returning_async_block");
    let redundant_semis = src.contains("redundant_semicolons");
    let unused_parens = src.contains("unused_parens");
    let inspect_groups = src.contains("extern") || src.contains("enum ") || src.contains("trait ") || src.contains("impl ");
    let features = std::cell::OnceCell::new();
    let mut i = 0;
    while i < tokens.len() {
        let k = i;
        i += 1;
        let name = word(k);
        let prev = word(k.wrapping_sub(1));
        let before = word(k.wrapping_sub(2));
        let next = word(k + 1);
        if docs {
            let start = if k == 0 { 0 } else { tokens[k - 1].2 };
            if let Some(e) = misplaced_doc(src, start, tokens[k].1, prev, before, name, next) {
                return Some(e);
            }
        }
        // Built-in attributes and tool modules can be named in imports,
        // but invoking them through an alias is not allowed.
        if name == "use" && edition >= 2018 && matches!(next, "inline" | "ignore" | "cfg_attr" | "non_exhaustive" | "rustfmt" | "clippy") && word(k + 2) == "as"
            && !(0..tokens.len()).any(|j| matches!(word(j), "mod" | "crate" | "macro") && word(j + 1) == next)
        {
            let attr = !matches!(next, "rustfmt" | "clippy");
            let alias = word(k + 3);
            if attr && matches!(alias, "cfg" | "cfg_attr") && alias != next {
                let pos = crate::parse::pos_at(src, tokens[k + 3].1, crate::parse::Pos { line: 1, col: 0 });
                return Some(format!("{}:{}: name `{alias}` is reserved in attribute namespace", pos.line, pos.col + 1));
            }
            let ends = close.get_or_insert_with(|| super::delimiter_ends(src.as_bytes(), &tokens));
            let end = (0..k).rev().find(|&j| word(j) == "{" && ends[j] > k).map_or(tokens.len(), |j| ends[j]);
            builtin_imports.push((alias, end, attr));
        }
        if name == "[" && prev == "#" {
            for &(alias, end, attr) in &builtin_imports {
                if k < end && next == alias && (attr || word(k + 2) == ":" && word(k + 3) == ":") {
                    let line = src[..tokens[k].1].matches('\n').count() + 1;
                    let what = if attr { "built-in attribute" } else { "tool module" };
                    return Some(format!("{line}:1: cannot use a {what} through an import"));
                }
            }
        }
        // Attributes and token trees have their own grammar. A raw identifier is three tokens.
        if matches!(name, "(" | "[" | "{") && (prev == "!" && (before == "#" || k >= 2 && tokens[k - 2].0 == 0) || prev == "#" || before == "!" && word(k.wrapping_sub(3)) == "macro_rules") {
            let ends = close.get_or_insert_with(|| super::delimiter_ends(src.as_bytes(), &tokens));
            i = ends[k].saturating_add(1);
            // Formatting inputs are expressions. A gated declaration in an
            // argument block must be reported before the format parser
            // turns that block's failure into an argument-list diagnostic.
            if before == "thread_local" && prev == "!" && !src.contains("used_with_arg")
                && (k + 1..ends[k].min(tokens.len())).any(|j| word(j) == "#" && word(j + 1) == "[" && word(j + 2) == "used"
                    && word(j + 3) == "(" && matches!(word(j + 4), "linker" | "compiler"))
            {
                let line = src[..tokens[k - 2].1].matches('\n').count() + 1;
                return Some(format!("{line}:1: the `#[used(linker)]` attribute is currently unstable (E0658)"));
            }
            if before == "thread_local" && prev == "!" && src.contains("rustc_align_static")
                && !super::enabled_features(src).iter().any(|f| f == "static_align")
                && (k + 1..ends[k].min(tokens.len())).any(|j| word(j) == "#" && word(j + 1) == "[" && word(j + 2) == "rustc_align_static")
            {
                let line = src[..tokens[k - 2].1].matches('\n').count() + 1;
                return Some(format!("{line}:1: the `rustc_align_static` attribute is an experimental feature (E0658)"));
            }
            if intrinsic && prev == "!" && matches!(before, "format" | "format_args" | "print" | "println" | "eprint" | "eprintln" | "write" | "writeln")
                && !src.contains("macro_rules")
            {
                let mut j = k + 1;
                while j < ends[k].min(tokens.len()) {
                    if word(j) == "#" && word(j + 1) == "[" && word(j + 2) == "rustc_intrinsic" && word(j + 3) == "]" {
                        let line = src[..tokens[j].1].matches('\n').count() + 1;
                        return Some(format!("{line}:1: the `rustc_intrinsic` attribute is used to declare intrinsics as function items (E0658)"));
                    }
                    if word(j) == "!" && matches!(word(j + 1), "(" | "[" | "{") {
                        j = ends[j + 1].saturating_add(1);
                    } else {
                        j += 1;
                    }
                }
            }
            if name == "[" && (prev == "#" || prev == "!" && before == "#") && i <= tokens.len() {
                let input = &src[tokens[k].2..tokens[ends[k]].1];
                let attr = word(k + 1);
                let issue = |at: usize, msg: &str| {
                    let line = src[..tokens[at].1].matches('\n').count() + 1;
                    Some(format!("{line}:1: {msg}"))
                };
                if attr == "path" && word(k + 2) == "=" && word(k + 4) == "!" && prev == "!"
                    && !matches!(word(k + 3), "concat" | "env" | "include_str" | "stringify" | "file" | "module_path")
                    && externs.is_empty() && !src.contains("macro_use")
                    && !(0..tokens.len()).any(|j| word(j) == "macro_rules" && word(j + 2) == word(k + 3)
                        || word(j) == "macro" && word(j + 1) == word(k + 3) || word(j) == "use")
                {
                    return issue(k + 3, &format!("cannot find macro `{}` in this scope", word(k + 3)));
                }
                if attr == "derive" && word(k + 2) == "(" {
                    if shadows_derive && (0..tokens.len()).any(|j| {
                        word(j) == "use" && matches!(word(j + 1), "std" | "core" | "alloc")
                            && word(j + 2) == "as" && word(j + 3) == "derive"
                    }) {
                        return issue(k + 1, "cannot determine resolution for the attribute macro `derive`");
                    }
                    for root in k + 3..ends[k] {
                        if matches!(word(root - 1), "(" | ",") && word(root + 1) == ":" && word(root + 2) == ":"
                            && (0..tokens.len()).any(|j| word(j) == "trait" && word(j + 1) == word(root))
                            && !(0..tokens.len()).any(|j| word(j) == "mod" && word(j + 1) == word(root))
                        {
                            return issue(root, &format!("cannot find derive macro `{}` in trait `{}`", word(root + 3), word(root)));
                        }
                    }
                }
                if attr == "doc" && word(k + 2) == "=" && word(k + 3) == "$" {
                    return issue(k + 3, "expected expression, found `$`");
                }
                // cfg has already blanked extern crate declarations in place.
                if attr == "macro_use"
                    && let Some((_, item)) = externs.iter().find(|(at, _)| tokens[ends[k]].2 <= *at && *at < tokens.get(i).map_or(src.len(), |tok| tok.1))
                    && parens::levels_around_in_group(src, 0, "unused_imports", "unused", true).is_some_and(|scopes| {
                        let mut level = parens::crate_levels_in_group(src, "unused_imports", "unused", (1, false));
                        parens::apply_surrounding(&mut level, &scopes, tokens[k].1);
                        parens::denied(level)
                    })
                    // (by the macros it brings that the program invokes: super::macro_use)
                    && !{
                        let krate = item.split_whitespace().nth(2).map_or("", |w| w.trim_end_matches(';'));
                        let list: Vec<&str> = if word(k + 2) == "(" {
                            (k + 3..ends[k + 2].min(tokens.len())).map(word).filter(|w| *w != ",").collect()
                        } else {
                            vec![]
                        };
                        super::macro_use::used(src, &tokens, krate, &list)
                    }
                {
                    return issue(k, "unused `#[macro_use]` import");
                }
                if attr == "macro_use" && word(k + 2) == "(" && word(i) == "mod" {
                    return issue(k, "arguments to `macro_use` are not allowed here");
                }
                if matches!(attr, "track_caller" | "target_feature") {
                    let mut f = i;
                    let mut foreign = false;
                    let mut unsafe_fn = false;
                    while f < tokens.len() {
                        match word(f) {
                            "pub" | "async" | "const" | "default" => f += 1,
                            "unsafe" => { unsafe_fn = true; f += 1; }
                            "(" if f > i && word(f - 1) == "pub" => f = ends[f] + 1,
                            "extern" => {
                                foreign = word(f + 1) != "\"Rust\"";
                                f += 1;
                                if tokens.get(f).is_some_and(|t| t.0 == 2) { f += 1; }
                            }
                            _ => break,
                        }
                    }
                    if word(f) == "fn" {
                        if attr == "track_caller" && (foreign || bodies.last() == Some(&"foreign")) {
                            return issue(k, "`#[track_caller]` can only be used with the Rust ABI");
                        }
                        if attr == "target_feature" {
                            if bodies.is_empty() && word(f + 1) == "main" && entry_point(src) {
                                return issue(f, "`main` function is not allowed to have `#[target_feature]`");
                            }
                            if !unsafe_fn && matches!(bodies.last(), Some(&"trait" | &"trait impl")) {
                                return issue(k, "`#[target_feature]` cannot be applied to safe trait method");
                            }
                        }
                    }
                }
                if attr == "inline" && matches!(word(i), "struct" | "enum" | "union") {
                    return issue(k, &format!("the `inline` attribute cannot be used on {}s", word(i)));
                }
                // A lint list takes paths, with an optional trailing reason.
                // Check the tokens before whitespace is removed from lint names.
                if matches!(attr, "allow" | "warn" | "deny" | "forbid" | "expect") && word(k + 2) == "(" {
                    let mut j = k + 3;
                    while j + 1 < ends[k + 2] {
                        if matches!(word(j), "(" | "{" | "[") { j = ends[j].saturating_add(1); continue; }
                        if tokens[j].0 == 0 && tokens[j + 1].0 == 0 {
                            let pos = crate::parse::pos_at(src, tokens[j + 1].1, crate::parse::Pos { line: 1, col: 0 });
                            return Some(format!("{}:{}: expected one of `(`, `,`, `::`, or `=`, found `{}`", pos.line, pos.col + 1, word(j + 1)));
                        }
                        j += 1;
                    }
                }
                if matches!(attr, "deprecated" | "link") && word(k + 2) == "(" {
                    let mut j = k + 3;
                    while j + 3 < ends[k] {
                        if matches!(word(j), "(" | "{" | "[") { j = ends[j].saturating_add(1); continue; }
                        if word(j) == "=" && tokens[j + 1].0 == 2 && tokens[j + 2].0 == 0 && word(j + 3) == "=" {
                            return issue(j + 1, "attribute items not separated with `,`");
                        }
                        j += 1;
                    }
                }
                if matches!(attr, "crate_type" | "crate_name" | "recursion_limit" | "type_length_limit") && word(k + 2) == "=" && word(k + 4) == "!" {
                    // Crate identity must be a literal even if a macro of
                    // this name would otherwise be available for expansion.
                    if prev == "!" {
                        let pos = crate::parse::pos_at(src, tokens[k + 3].1, crate::parse::Pos { line: 1, col: 0 });
                        return Some(format!("{}:{}: attribute value must be a literal", pos.line, pos.col + 1));
                    }
                    if word(i) == "macro_rules" && word(i + 2) == word(k + 3)
                        && !src[..tokens[k].1].contains("macro_rules")
                    {
                        return issue(k, &format!("cannot find macro `{}` in this scope", word(k + 3)));
                    }
                }
                // A macro definition is gone by the time gated_attr checks other items.
                if word(i) == "macro_rules" && word(k + 1).starts_with("rustc_") && !src.contains("rustc_attrs") {
                    let line = src[..tokens[k].1].matches('\n').count() + 1;
                    return Some(format!("{line}:1: attributes starting with `rustc` are reserved for use by the `rustc` compiler"));
                }
                if let Some((at, message)) = super::lint_names::diagnostic(src, input) {
                    let line = src[..tokens[k].2 + at].matches('\n').count() + 1;
                    return Some(format!("{line}:1: {message}"));
                }
                if let Some(message) = super::lint_names::attribute(src, tokens[k - 1].1, prev == "!", input) {
                    let line = src[..tokens[k].1].matches('\n').count() + 1;
                    return Some(format!("{line}:1: {message}"));
                }
            }
            continue;
        }
        if prev == "#" && before == "r" || src[..tokens[k].1].ends_with("'") {
            continue;
        }
        let pos = tokens[k].1;
        let error_at = |pos: usize, msg: &str| {
            let line = src[..pos].matches('\n').count() + 1;
            let col = pos - src[..pos].rfind('\n').map_or(0, |p| p + 1) + 1;
            Some(format!("{line}:{col}: {msg}"))
        };
        let error = |msg: &str| error_at(pos, msg);
        if edition >= 2021 && name == "." && next == "." && word(k + 2) == "."
            && tokens[k].2 == tokens[k + 1].1 && tokens[k + 1].2 == tokens[k + 2].1
            && !matches!(prev, "(" | "," | "[" | "{" | "=" | ":" | ";" | ">" | "return")
            && (k + 3..tokens.len()).take_while(|&j| !matches!(word(j), ";" | "," | "{" | "}"))
                .any(|j| word(j) == "=" && word(j + 1) == ">")
        {
            return error("`...` range patterns are deprecated (E0783)");
        }
        if matches!(name, "Fn" | "FnMut" | "FnOnce") && next == "<"
            && matches!(prev, "dyn" | "impl" | ":" | "+")
            && !features.get_or_init(|| super::enabled_features(src)).iter().any(|f| f == "unboxed_closures")
            && !(0..tokens.len()).any(|j| word(j) == "trait" && word(j + 1) == name)
        {
            return error("the precise format of `Fn`-family traits' type parameters is subject to change (E0658)");
        }
        if edition >= 2018 && name == "fn" && word(k + 2) == "(" && matches!(bodies.last(), Some(&"trait")) {
            let ends = close.get_or_insert_with(|| super::delimiter_ends(src.as_bytes(), &tokens));
            let mut j = k + 3;
            while word(j) == "#" && word(j + 1) == "[" && ends[j + 1] < tokens.len() { j = ends[j + 1] + 1; }
            if j > k + 3 && tokens.get(j).is_some_and(|t| t.0 == 0) && word(j) != "self" && matches!(word(j + 1), "," | ")") {
                return error("expected one of `:`, `@`, or `|` after parameter name");
            }
        }
        if name == "let" && prev == "!" {
            return error("expected expression, found `let` statement");
        }
        if name == "self" && prev == "let" && matches!(next, "=" | ";" | ":") && word(k + 2) != ":" {
            return error("expected unit struct, unit variant or constant, found local variable `self` (E0530)");
        }
        if name == "fn" && word(k + 2) == "<" && has_imports {
            let ends = close.get_or_insert_with(|| super::delimiter_ends(src.as_bytes(), &tokens));
            let mut params = Vec::new();
            let mut depth = 1;
            let mut j = k + 3;
            while j < tokens.len() && depth > 0 {
                match word(j) {
                    "<" => depth += 1,
                    ">" if word(j - 1) != "-" => depth -= 1,
                    "(" | "{" | "[" => j = ends[j].min(tokens.len()),
                    n if depth == 1 && matches!(word(j - 1), "<" | ",") && tokens[j].0 == 0 && n != "const" => params.push(n),
                    _ => {}
                }
                j += 1;
            }
            while j < tokens.len() && !matches!(word(j), ";" | "{") {
                if matches!(word(j), "(" | "[") { j = ends[j].min(tokens.len()); }
                j += 1;
            }
            if word(j) == "{" {
                let end = ends[j].min(tokens.len());
                let mut at = j + 1;
                while at < end {
                    if word(at) == "use" && params.contains(&word(at + 1)) {
                        let line = src[..tokens[at + 1].1].matches('\n').count() + 1;
                        return Some(format!("{line}:1: imports cannot refer to type parameters (E0401)"));
                    }
                    if matches!(word(at), "(" | "[" | "{") { at = ends[at].min(end); }
                    at += 1;
                }
            }
        }
        if matches!(name, "break" | "continue") && tokens.get(k + 1).is_some_and(|t| src[..t.1].ends_with('\'')) {
            // Labels are lexical, but functions cannot break out of an
            // enclosing function's loop. Respect a nearer label of the same name.
            let ends = close.get_or_insert_with(|| super::delimiter_ends(src.as_bytes(), &tokens));
            let mut crossed = false;
            for j in (0..k).rev() {
                if word(j) != "{" || ends[j] < k { continue; }
                let start = (0..j).rev().find(|&b| matches!(word(b), "{" | "}" | ";")).map_or(0, |p| p + 1);
                if (start..j).any(|b| word(b) == next && src[..tokens[b].1].ends_with('\'') && word(b + 1) == ":"
                    && matches!(word(b + 2), "loop" | "for" | "while" | "{"))
                {
                    if crossed { return error(&format!("use of unreachable label `'{next}`")); }
                    break;
                }
                crossed |= (start..j).any(|b| word(b) == "fn" && tokens[b + 1].0 == 0);
            }
        }
        if name == "Self" && next == ":" && word(k + 2) == ":" && word(k + 3) == "<" {
            let mut depth = 1;
            for j in k + 4..tokens.len() {
                match word(j) {
                    "<" => depth += 1,
                    ">" if word(j - 1) != "-" => {
                        depth -= 1;
                        if depth == 0 {
                            if word(j + 1) == "(" {
                                return error("type arguments are not allowed on self constructor (E0109)");
                            }
                            break;
                        }
                    }
                    ";" => break,
                    _ => {}
                }
            }
        }
        // Method selection needs the pointee type before the fallback that
        // would unify a cast hole with the source reference's pointee.
        if name == "_" && matches!(prev, "const" | "mut") && before == "*" && word(k.wrapping_sub(3)) == "as" && next == ";" {
            let start = (0..k).rev().take_while(|&j| !matches!(word(j), "{" | "}" | ";")).last().unwrap_or(k);
            let binding = start + 1 + usize::from(word(start + 1) == "mut");
            if word(start) == "let" && tokens.get(binding).is_some_and(|t| t.0 == 0) && word(binding + 1) == "="
                && let Some(site) = (k + 2..tokens.len()).take_while(|&j| !matches!(word(j), "{" | "}"))
                    .find(|&j| word(j) == word(binding))
                && word(site + 1) == "." && word(site + 3) == "("
                && !matches!(word(site - 1), "." | ":" | "let")
            {
                if edition >= 2018 {
                    return error("type annotations needed for the raw pointer (E0282)");
                }
                if level(src, tokens[site].1, "tyvar_behind_raw_pointer", "rust_2018_compatibility", 1) {
                    let line = src[..tokens[site].1].matches('\n').count() + 1;
                    return Some(format!("{line}:1: type annotations needed (tyvar_behind_raw_pointer)"));
                }
            }
        }
        if name == "async" && edition >= 2018 {
            if next == "fn" && async_trait_lint && bodies.as_slice() == ["trait"] {
                let header = (0..k).rev().find(|&j| word(j) == "trait");
                if let Some(j) = header && j > 0 && (word(j - 1) == "pub"
                    || word(j - 1) == "unsafe" && j > 1 && word(j - 2) == "pub")
                    && level(src, pos, "async_fn_in_trait", "", 1)
                {
                    return error("use of `async fn` in public traits is discouraged as auto trait bounds cannot be specified");
                }
            }
            if async_closure_lint && (next == "{" || next == "move" && word(k + 2) == "{") {
                let mut j = k;
                while j > 0 && word(j - 1) == "{" { j -= 1; }
                if j >= 2 && word(j - 1) == "|" && word(j - 2) == "|"
                    && !matches!(word(j.wrapping_sub(3)), "async")
                    && !(word(j.wrapping_sub(3)) == "move" && word(j.wrapping_sub(4)) == "async")
                    && level(src, pos, "closure_returning_async_block", "", 0)
                {
                    return error("closure returning async block can be made into an async closure");
                }
            }
            // The ? operator inside an async function targets its output,
            // not the future itself. An unconstrained output parameter has
            // no FromResidual bound. Inspect only the outer statements.
            if next == "fn" && word(k + 3) == "<" && matches!(word(k + 5), "," | ">")
                && let Some(open) = (k + 5..tokens.len()).find(|&j| matches!(word(j), "{" | ";" | "where"))
                && word(open) == "{" && word(open - 1) == word(k + 4) && word(open - 2) == ">" && word(open - 3) == "-"
            {
                let ends = close.get_or_insert_with(|| super::delimiter_ends(src.as_bytes(), &tokens));
                let mut j = open + 1;
                while j < ends[open].min(tokens.len()) {
                    if matches!(word(j), "{" | "(" | "[") {
                        j = ends[j].saturating_add(1);
                    } else if word(j) == "|" {
                        break;
                    } else if word(j) == "?" && word(j + 1) == ";" {
                        let line = src[..tokens[j].1].matches('\n').count() + 1;
                        return Some(format!("{line}:1: the `?` operator can only be used in an async function that returns a compatible type (E0277)"));
                    } else { j += 1; }
                }
            }
        }
        if inspect_groups && name == "{" {
            let owner = if prev == "extern" || before == "extern" && tokens[k - 1].0 == 2 {
                if prev == "\"Rust\"" { "extern" } else { "foreign" }
            } else {
                let header = (0..k).rev().take_while(|&j| !matches!(word(j), "{" | "}" | ";" | "=")).map(word);
                let mut trait_impl = false;
                let mut owner = "";
                let mut header = header.peekable();
                while let Some(w) = header.next() {
                    if w == "for" { trait_impl = true; }
                    if w == "impl" && header.peek() == Some(&">") { continue; }
                    if matches!(w, "impl" | "trait" | "enum" | "fn") {
                        owner = if w == "impl" && trait_impl { "trait impl" } else { w };
                        break;
                    }
                }
                owner
            };
            bodies.push(owner);
        } else if inspect_groups && name == "}" {
            bodies.pop();
        }
        if tokens[k].0 == 0 && next == ":" && word(k + 2) != ":" && prev == "{"
            && bodies.last() == Some(&"trait")
        {
            return error("fields are not allowed in trait definitions");
        }
        // In edition 2015 a trait parameter starting with a bracket
        // is parsed as an anonymous slice or array type.
        if edition == 2015 && name == "[" && matches!(prev, "(" | ",") && bodies.last() == Some(&"trait") {
            let ends = close.get_or_insert_with(|| super::delimiter_ends(src.as_bytes(), &tokens));
            let end = ends[k];
            if end < tokens.len() && word(end + 1) == ":" && word(end + 2) != ":" {
                let mut j = k + 1;
                while j < end {
                    match word(j) {
                        "(" | "[" | "{" => j = ends[j].saturating_add(1),
                        "," => {
                            let line = src[..tokens[j].1].matches('\n').count() + 1;
                            return Some(format!("{line}:1: expected `;` or `]`, found `,`"));
                        }
                        _ => j += 1,
                    }
                }
            }
        }
        if name == "fn" && next == "main"
            && (prev == "extern" || before == "extern" || matches!(bodies.as_slice(), ["extern" | "foreign"]))
            && entry_point(src)
        {
            if matches!(bodies.as_slice(), ["extern" | "foreign"]) {
                return error("the `main` function cannot be declared in an `extern` block");
            }
            if bodies.is_empty() && (prev == "extern" || before == "extern" && prev != "\"Rust\"") {
                // An explicitly exported symbol is an ordinary native function
                // (see summarize_fn), even when it provides the C entry point.
                let mut start = k - if prev == "extern" { 1 } else { 2 };
                while start > 0 && matches!(word(start - 1), "unsafe" | "pub") { start -= 1; }
                let mut exported = false;
                if start > 0 && word(start - 1) == "]" {
                    let ends = close.get_or_insert_with(|| super::delimiter_ends(src.as_bytes(), &tokens));
                    for j in (1..start).rev() {
                        if word(j) != "[" || ends[j] != start.saturating_sub(1) || word(j - 1) != "#" { continue; }
                        if word(j + 1) == "no_mangle" || word(j + 1) == "unsafe" && word(j + 3) == "no_mangle" {
                            exported = true;
                            break;
                        }
                        start = j - 1;
                        if start == 0 || word(start - 1) != "]" { break; }
                    }
                }
                if !exported {
                    return error("`main` function has wrong type (E0580)");
                }
            }
        }
        if name == "type" && matches!(bodies.last(), Some(&"extern" | &"foreign")) {
            if word(k + 2) == "=" {
                return error("incorrect `type` inside `extern` block");
            }
            if !features.get_or_init(|| super::enabled_features(src)).iter().any(|x| x == "extern_types") {
                return error("extern types are experimental (E0658)");
            }
        }
        if name == "_" && prev == "const" && next == ":" && matches!(bodies.last(), Some(&"impl" | &"trait impl" | &"trait")) {
            return error("`const` items in this context need a name");
        }
        if name == "_" && matches!(prev, "{" | ",") && matches!(next, "=" | "," | "}" | "{" | "(")
            && bodies.last() == Some(&"enum")
            && !features.get_or_init(|| super::enabled_features(src)).iter().any(|x| x == "unnamed_enum_variants")
        {
            return error("unnamed enum variants are experimental (E0658)");
        }
        // The byte lexer can include the UTF-8 signature in the first token.
        let ident = if pos == 0 { name.trim_start_matches('\u{feff}') } else { name };
        if tokens[k].0 == 0 && !ident.is_ascii() && let Some(ch) = crate::parse::invalid_identifier_char(ident) {
            return error(&format!("unknown start of token: {ch:?}"));
        }
        // A braced item ends at its closing delimiter. A following
        // semicolon in a block is an independent empty statement.
        if redundant_semis && matches!(name, "fn" | "struct" | "enum" | "union" | "trait" | "impl")
            && prev != "!" && (name != "fn" || tokens.get(k + 1).is_some_and(|t| t.0 == 0))
        {
            let ends = close.get_or_insert_with(|| super::delimiter_ends(src.as_bytes(), &tokens));
            let mut j = k + 1;
            while j < tokens.len() && !matches!(word(j), ";" | "}" | "{") {
                j = if matches!(word(j), "(" | "[") { ends[j] + 1 } else { j + 1 };
            }
            if word(j) == "{" && word(ends[j] + 1) == ";" {
                let at = tokens[ends[j] + 1].1;
                if level(src, at, "redundant_semicolons", "unused", 1) {
                    let line = src[..at].matches('\n').count() + 1;
                    return Some(format!("{line}:1: unnecessary trailing semicolon"));
                }
            }
        }
        // let-else needs parentheses around a value ending in a brace.
        // Other assignments can directly contain a braced macro invocation.
        if unused_parens && name == "(" && prev == "=" && word(k + 2) == "!" && word(k + 3) == "{" {
            let ends = close.get_or_insert_with(|| super::delimiter_ends(src.as_bytes(), &tokens));
            if ends[k + 3] + 1 == ends[k] && word(ends[k] + 1) == ";"
                && level(src, pos, "unused_parens", "unused", 1)
            {
                return error("unnecessary parentheses around assigned value");
            }
        }
        // A direct zero cast to a primitive pointer is known null. Raw
        // borrows form an address without accessing the pointee.
        if name == "*" && matches!(prev, "=" | "(" | "{" | ";" | "&" | "return")
            && matches!(next, "(" | "std" | "core" | "ptr")
        {
            let zero_cast = next == "(" && word(k + 2) == "0" && word(k + 3) == "as"
                && word(k + 4) == "*" && matches!(word(k + 5), "const" | "mut")
                && crate::types::Ty::prim(word(k + 6)).is_some() && word(k + 7) == ")";
            let j = if matches!(next, "std" | "core") && word(k + 2) == ":" && word(k + 3) == ":" {
                k + 4
            } else { k + 1 };
            let null_call = word(j) == "ptr" && word(j + 1) == ":" && word(j + 2) == ":"
                && matches!(word(j + 3), "null" | "null_mut")
                && word(j + 4) == ":" && word(j + 5) == ":" && word(j + 6) == "<"
                && crate::types::Ty::prim(word(j + 7)).is_some()
                && word(j + 8) == ">" && word(j + 9) == "(" && word(j + 10) == ")"
                && (j != k + 1 || src.contains("use std::ptr;") || src.contains("use core::ptr;"));
            if (zero_cast || null_call) && level(src, pos, "deref_nullptr", "", 2) {
                return error("dereferencing a null pointer");
            }
        }
        if unused_unsafe && name == "unsafe" && next == "{" {
            let ends = close.get_or_insert_with(|| super::delimiter_ends(src.as_bytes(), &tokens));
            if let Some(issue) = unsafe_block_lint(src, &tokens, ends, k) { return Some(issue); }
        }
        if name == "c_void" && prev == ">" && before == "-" && src.contains("c_void_returns")
            && (src.contains("ffi::c_void") || src.contains("raw::c_void"))
            && level(src, pos, "c_void_returns", "", 1)
        {
            return error("`c_void` should not be used as a return type");
        }
        // An extern function pointer has an ABI even inside a Rust item.
        // A reference to a slice still carries metadata across that ABI.
        if name == "extern" && next == "\"C\"" && word(k + 2) == "fn" && word(k + 3) == "("
            && src.contains("improper_ctypes_definitions")
        {
            let ends = close.get_or_insert_with(|| super::delimiter_ends(src.as_bytes(), &tokens));
            let mut j = k + 4;
            while j < ends[k + 3] {
                if word(j) == "[" && ends[j] == j + 2 && tokens[j + 1].0 == 0
                    && matches!(word(j - 1), "(" | "," | "&" | "mut" | "const" | ":")
                    && level(src, pos, "improper_ctypes_definitions", "", 1)
                {
                    return error(&format!("`extern` fn uses type `[{}]`, which is not FFI-safe", word(j + 1)));
                }
                if matches!(word(j), "(" | "{" | "[") { j = ends[j] + 1; } else { j += 1; }
            }
        }
        if redundant && name == "use" && prev != "pub" {
            // The primitive namespace is already in scope. A block-local import
            // of a top-level declaration is also redundant in the same module.
            let primitive = matches!(next, "std" | "core") && word(k + 2) == ":" && word(k + 3) == ":"
                && word(k + 4) == "primitive" && word(k + 5) == ":" && word(k + 6) == ":" && word(k + 8) == ";"
                && matches!(word(k + 7), "bool" | "char" | "str" | "u8" | "u16" | "u32" | "u64" | "u128" | "usize"
                    | "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "f32" | "f64");
            let local = word(k + 2) == ";" && !src.contains("mod ") && {
                let ends = close.get_or_insert_with(|| super::delimiter_ends(src.as_bytes(), &tokens));
                let mut j = 0;
                let mut declared = false;
                while j < k {
                    if matches!(word(j), "struct" | "enum" | "fn" | "const" | "static" | "type" | "trait") && word(j + 1) == next {
                        declared = true;
                    }
                    if matches!(word(j), "(" | "[" | "{") { j = ends[j].saturating_add(1); } else { j += 1; }
                }
                declared && j > k
            };
            if edition >= 2018 && word(k + 2) == ";"
                && prelude_attribute(next)
                && !(0..tokens.len()).any(|j| matches!(word(j), "mod" | "crate" | "macro" | "fn" | "struct" | "enum" | "trait" | "type") && word(j + 1) == next)
                && level(src, pos, "redundant_imports", "", 1)
            {
                let at = crate::parse::pos_at(src, tokens[k + 1].1, crate::parse::Pos { line: 1, col: 0 });
                return Some(format!("{}:{}: the item `{next}` is imported redundantly", at.line, at.col + 1));
            }
            if (primitive || local) && level(src, pos, "redundant_imports", "", 1) {
                let imported = if primitive { word(k + 7) } else { next };
                return error(&format!("the item `{imported}` is imported redundantly"));
            }
            // `use std::convert::TryFrom;` / `use core::convert::{Into, TryInto};` of a trait of the edition's prelude
            // that the program uses, by its name or its method's (rustc counts a method call's trait import as used): the
            // prelude's already. Not with a glob import, which the import would shadow, nor without the implicit
            // prelude; an unused import is unused_imports's
            if matches!(next, "std" | "core") && word(k + 2) == ":" && word(k + 3) == ":" && word(k + 4) == "convert"
                && word(k + 5) == ":" && word(k + 6) == ":" && !src.contains("::*") && !src.contains("no_implicit_prelude")
            {
                let mut names = Vec::new();
                if word(k + 7) == "{" {
                    let mut j = k + 8;
                    while tokens.get(j).is_some_and(|t| t.0 == 0) && matches!(word(j + 1), "," | "}") {
                        names.push(j);
                        if word(j + 1) == "}" { break; }
                        j += 2;
                    }
                    if word(j + 1) != "}" || word(j + 2) != ";" { names.clear(); }
                } else if tokens.get(k + 7).is_some_and(|t| t.0 == 0) && word(k + 8) == ";" {
                    names.push(k + 7);
                }
                for j in names {
                    let imported = word(j);
                    let method = match imported {
                        "Into" => "into",
                        "From" => "from",
                        "AsRef" => "as_ref",
                        "AsMut" => "as_mut",
                        "TryFrom" if edition >= 2021 => "try_from",
                        "TryInto" if edition >= 2021 => "try_into",
                        _ => continue,
                    };
                    let used = (0..tokens.len()).any(|t| t != j && tokens[t].0 == 0 && (word(t) == imported || word(t) == method));
                    let declared = (1..tokens.len()).any(|t| word(t) == imported
                        && matches!(word(t - 1), "trait" | "struct" | "enum" | "fn" | "type" | "mod" | "as"));
                    if used && !declared && level(src, tokens[j].1, "redundant_imports", "", 1) {
                        // (rustc's place: the path of a single import, the name in a list)
                        let at = if word(k + 7) == "{" { tokens[j].1 } else { tokens[k + 1].1 };
                        let line = src[..at].matches('\n').count() + 1;
                        let col = at - src[..at].rfind('\n').map_or(0, |p| p + 1) + 1;
                        return Some(format!("{line}:{col}: the item `{imported}` is imported redundantly"));
                    }
                }
            }
        }
        if snake_modules && name == "mod" && next.chars().any(char::is_uppercase)
            && level(src, pos, "non_snake_case", "nonstandard_style", 1)
        {
            return error(&format!("module `{next}` should have a snake case name"));
        }
        if upper_consts && name == "const" && matches!(prev, "<" | ",")
            && word(k + 2) == ":" && next.chars().any(char::is_lowercase)
            && level(src, pos, "non_upper_case_globals", "nonstandard_style", 1)
        {
            return error_at(tokens[k + 1].1, &format!("const parameter `{next}` should have an upper case name"));
        }
        // In a destructuring let, a same-name binding may be written once,
        // even when the pattern has `ref` or `mut`. Exclude value expressions.
        if shorthand && name == "let" && word(k + 2) == "{" {
            let ends = close.get_or_insert_with(|| super::delimiter_ends(src.as_bytes(), &tokens));
            let end = ends[k + 2].min(tokens.len());
            let mut j = k + 3;
            while j < end {
                if matches!(word(j), "{" | "[" | "(") { j = ends[j].saturating_add(1); continue; }
                if matches!(word(j - 1), "{" | ",") && word(j + 1) == ":" && word(j).starts_with(char::is_lowercase) {
                    let mut value = j + 2;
                    if word(value) == "ref" { value += 1; }
                    if word(value) == "mut" { value += 1; }
                    if word(value) == word(j) && matches!(word(value + 1), "," | "}")
                        && !tokens.iter().enumerate().any(|(x, _)| matches!(word(x), "const" | "struct") && word(x + 1) == word(j))
                        && level(src, tokens[j].1, "non_shorthand_field_patterns", "", 1)
                    {
                        let line = src[..tokens[j].1].matches('\n').count() + 1;
                        return Some(format!("{line}:1: the `{}:` in this pattern is redundant", word(j)));
                    }
                }
                j += 1;
            }
        }
        if name == "while" && next == "true" && word(k + 2) == "{" && level(src, pos, "while_true", "", 1) {
            return error("denote infinite loops with `loop { ... }`");
        }
        if name == "{" && prev == ":" && before == ":" && word(k + 2) == "}" && next != "self"
            && src.contains("unused_import_braces") && (0..k).rev().take_while(|&j| !matches!(word(j), ";" | "{" | "}")).any(|j| word(j) == "use")
            && denied(src, pos, "unused_import_braces", "")
        {
            return error(&format!("braces around {next} are unnecessary"));
        }
        if tokens[k].0 == 0 && !name.is_ascii() && src.contains("non_ascii_idents") && denied(src, pos, "non_ascii_idents", "") {
            return error("identifier contains non-ASCII characters");
        }
        if name == "macro_rules" && next == "!" && prev == "pub" {
            return error("can't qualify macro_rules invocation with `pub`");
        }
        if prev == "let" && matches!(next, "=" | ":" | ";") && !(next == ":" && word(k + 2) == ":") {
            match name {
                "crate" => return error("cannot find unit struct, unit variant or constant `crate` in this scope (E0531)"),
                "Self" if !src.contains("impl") && !src.contains("trait") =>
                    return error("cannot find unit struct, unit variant or constant `Self` in this scope (E0531)"),
                "super" => return error("`super` cannot be used as a binding"),
                _ => {}
            }
        }
        if before == "let" && prev == "mut" && name == "_" {
            return error("`mut` must be followed by a named binding");
        }
        if prev == "static" && name == "fn" && !src[..tokens[k - 1].1].ends_with("'") {
            return error("expected identifier, found keyword `fn`");
        }
        if paths && (prev == "use" || prev == ":" && before == ":" && matches!(word(k.wrapping_sub(3)), "<" | "as" | "=" | "use" | "("))
            && tokens[k].0 == 0 && !matches!(name, "crate" | "super" | "self")
            && (tokens.windows(2).any(|w| &src.as_bytes()[w[0].1..w[0].2] == b"mod" && &src.as_bytes()[w[1].1..w[1].2] == name.as_bytes())
                || externs.iter().any(|(_, decl)| decl.trim_end_matches(';').split_whitespace().rev().take(2).eq([name, "as"])))
            && denied(src, pos, "absolute_paths_not_starting_with_crate", "rust_2018_compatibility")
        {
            return error("absolute paths must start with `self`, `super`, `crate`, or an external crate name in the 2018 edition");
        }
        let since = match name {
            "gen" => 2024,
            "async" | "await" | "try" | "dyn" => 2018,
            _ => continue,
        };
        if edition < 2018 && name == "async" {
            if matches!(next, "fn" | "unsafe" | "extern") {
                return error("`async fn` is not permitted in Rust 2015 (E0670)");
            }
            if next == "move" && word(k + 2) == "{" {
                return error("`async move` blocks are only allowed in Rust 2018 or later");
            }
        }
        if name == "dyn" && !matches!(next, "=" | ":" | ";" | "(" | "{" | "<" | "," | ")" | "}") {
            continue;
        }
        let declaration = name == "dyn" && prev == ":" && before == ":"
            || matches!(prev, "mod" | "struct" | "fn" | "enum" | "trait" | "type" | "union" | "let" | "ref" | "static")
            || prev == "mut" && matches!(before, "let" | "ref" | "static")
            || prev == "const" && next == ":"
            || prev == "!" && before == "macro_rules"
            || matches!(prev, "(" | "," | "{") && next == ":" && word(k + 2) != ":";
        if !declaration && !(name == "await" && next == "!") {
            continue;
        }
        if edition >= since {
            let kind = if matches!(name, "try" | "gen") { "reserved keyword" } else { "keyword" };
            return error(&format!("expected identifier, found {kind} `{name}`"));
        }
        if migration {
            let (lint, group) = if since == 2018 { ("keyword_idents_2018", "rust_2018_compatibility") }
                else { ("keyword_idents_2024", "rust_2024_compatibility") };
            if denied(src, pos, lint, group) || denied(src, pos, lint, "keyword_idents") {
                return error(&format!("`{name}` is a keyword in the {since} edition"));
            }
        }
    }
    None
}

/// Only the gaps between tokens can contain a doc comment. Skip whole comments, including
/// nested block comments, so examples inside an ordinary comment are never parsed as docs.
fn misplaced_doc(src: &str, mut start: usize, end: usize, prev: &str, before: &str, name: &str, next: &str) -> Option<String> {
    let b = src.as_bytes();
    while start < end {
        let at = start + b[start..end].iter().position(|&c| c == b'/')?;
        start = super::comment_end(b, at)?;
        let doc = src.get(at..start)?;
        let inner = doc.starts_with("//!") || doc.starts_with("/*!");
        if !inner && !(doc.starts_with("///") && !doc.starts_with("////")
            || doc.starts_with("/**") && !doc.starts_with("/***") && doc != "/**/") {
            continue;
        }
        let message = if doc.chars().any(|c| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
            && !src.contains("text_direction_codepoint_in_comment") {
            "unicode codepoint changing visible direction of text present in doc comment"
        } else if inner {
            if matches!(prev, "" | "{" | "]" | "(" | "[") {
                continue;
            }
            "expected outer doc comment"
        } else if prev == "fn" {
            "expected identifier, found doc comment"
        } else if prev == "(" && before == "<" {
            "doc comments cannot be applied to types"
        } else if name == "}" || next == ":" && !matches!(prev, "{" | "," | "(" | "]" | "<" | ";" | "}") {
            "found a documentation comment that doesn't document anything (E0585)"
        } else {
            continue;
        };
        let line = src[..at].matches('\n').count() + 1;
        let col = at - src[..at].rfind('\n').map_or(0, |p| p + 1) + 1;
        return Some(format!("{line}:{col}: {message}"));
    }
    None
}

/// A public struct can escape a private module through a public signature
/// or an impl of a public trait. Restrict suggestions to simple value types
/// with known small, Copy fields. Stateful and opaque handles are excluded.
fn missing_copy(src: &str) -> Option<String> {
    use crate::parse::{Fields, GArg, Item, ItemKind, Ty};
    fn leaf(ty: &Ty) -> Option<&str> {
        let Ty::Path(None, p) = ty else { return None };
        Some(&p.segs.last()?.name)
    }
    fn small(ty: &Ty) -> bool {
        matches!(leaf(ty), Some("bool" | "char" | "u8" | "u16" | "u32" | "u64" | "usize"
            | "i8" | "i16" | "i32" | "i64" | "isize" | "f32" | "f64"))
    }
    fn collect<'a>(items: &'a [Item], public: bool, all: &mut Vec<(&'a Item, bool)>) {
        for item in items {
            if let ItemKind::Mod(_, Some(inner)) = &item.kind {
                collect(inner, public && item.vis, all);
            } else {
                all.push((item, public && item.vis));
            }
        }
    }
    let file = crate::parse::parse_file(src).ok()?;
    let mut all = Vec::new();
    collect(&file.items, true, &mut all);
    let starts = super::line_starts(src);
    for &(item, public) in &all {
        let ItemKind::Struct(name, generics, fields) = &item.kind else { continue };
        if !item.vis || !generics.params.is_empty() || item.attrs.iter().any(|a| a.contains("non_exhaustive")
            || a.contains("derive") && a.split(|c: char| !c.is_alphanumeric()).any(|p| p == "Copy"))
        { continue; }
        let eligible = match fields {
            Fields::Unit => true,
            Fields::Tuple(ts) => ts.len() <= 2 && ts.iter().all(small),
            Fields::Named(ns) => ns.len() <= 2 && ns.iter().all(|(_, ty)| small(ty)),
        };
        if !eligible { continue; }
        let mut reachable = public;
        let mut excluded = false;
        for &(other, exported) in &all {
            match &other.kind {
                ItemKind::Fn(sig, _) if exported => {
                    reachable |= sig.params.iter().map(|(_, ty)| ty).chain(&sig.ret).any(|ty| leaf(ty) == Some(name));
                }
                ItemKind::Impl(_, Some((_, path)), ty, _) => {
                    let Some(tr) = path.segs.last() else { continue };
                    excluded |= leaf(ty) == Some(name) && matches!(tr.name.as_str(), "Copy" | "Drop" | "Iterator");
                    reachable |= small(ty) && tr.args.iter().any(|a| matches!(a, GArg::Ty(t) if leaf(t) == Some(name)));
                }
                _ => {}
            }
        }
        if !reachable || excluded { continue; }
        let start = *starts.get((item.line as usize).saturating_sub(1))?;
        let offset = start + src[start..].chars().take(item.col as usize).map(char::len_utf8).sum::<usize>();
        if level(src, offset, "missing_copy_implementations", "", 0) {
            return Some(format!("{}:1: type could implement `Copy`; consider adding `impl Copy`", item.line));
        }
    }
    None
}

/// Check explicit unsafe blocks at their written locations. Only diagnose
/// blocks whose operations are known safe; leave unknown macros, field
/// accesses, dereferences and calls to the type checker.
fn unsafe_block_lint(src: &str, toks: &[(u8, usize, usize)], ends: &[usize], k: usize) -> Option<String> {
    let word = |i: usize| toks.get(i).map_or("", |&(_, a, b)| &src[a..b]);
    let end = *ends.get(k + 1)?;
    if end >= toks.len() { return None; }
    let mut nested = vec![];
    let mut required = false;
    let mut unknown = false;
    let mut j = k + 2;
    while j < end {
        match word(j) {
            "unsafe" if word(j + 1) == "{" => {
                nested.push(j);
                j = ends[j + 1].saturating_add(1);
                continue;
            }
            "println" | "print" | "eprintln" | "eprint" if word(j + 1) == "!" && word(j + 2) == "("
                && toks.get(j + 3).is_some_and(|t| t.0 == 2) && word(j + 4) == ")"
                && !word(j + 3).contains('{') && !src.contains("macro_rules!") => {
                j += 5;
                continue;
            }
            "set_len" | "get_unchecked" | "get_unchecked_mut" | "unwrap_unchecked"
                if word(j - 1) == "." && word(j + 1) == "(" => required = true,
            "let" if toks[j + 1].0 == 0 && word(j + 2) == "=" => {
                // Still inspect the initializer for operations requiring unsafe.
                j += 3;
                continue;
            }
            _ if toks[j].0 == 1 && src.as_bytes()[toks[j].1].is_ascii_digit() => {}
            "async" | "await" | "{" | "}" | ";" | "(" | ")" | "," | "true" | "false" => {}
            "." if word(j + 1) == "await" => {}
            _ if toks[j].0 == 2 => {}
            _ => unknown = true,
        }
        j += 1;
    }
    // When the outer block is needed, nested blocks in closures inherit
    // its permission. A nested function starts its own safety context.
    let at = if !unknown && !required { k }
        else if required && !(k + 2..end).any(|i| matches!(word(i), "fn" | "const" | "static")) { *nested.first()? }
        else { return None };
    if !level(src, toks[at].1, "unused_unsafe", "unused", 1) { return None; }
    let line = src[..toks[at].1].matches('\n').count() + 1;
    let col = src[..toks[at].1].rsplit_once('\n').map_or(&src[..toks[at].1], |(_, row)| row).chars().count() + 1;
    Some(format!("{line}:{col}: unnecessary `unsafe` block"))
}

/// Resolve imports against modules introduced by expansion. A written
/// module shadows the extern prelude directly. A macro-generated module
/// competing with an existing import makes the root ambiguous.
pub(super) fn expanded_module_error(src: &str, expanded: &str, edition: u16) -> Option<String> {
    if memchr::memmem::find(src.as_bytes(), b"macro_rules").is_none() { return None; }
    if expanded.contains("super") && expanded.contains("pub") {
        let tokens = crate::lexer::tokenize_shared(expanded.as_bytes());
        let word = |k: usize| tokens.get(k).map_or("", |&(_, a, b)| &expanded[a..b]);
        let ends = super::delimiter_ends(expanded.as_bytes(), &tokens);
        let mut k = 0;
        while k < tokens.len() {
            if word(k) == "mod" && word(k+2) == "{" {
                k = ends[k+2].checked_add(1)?;
                continue;
            }
            if word(k) == "pub" && word(k+1) == "(" && word(k+2) == "super" && word(k+3) == ")" {
                // A forwarded visibility retains its input location.
                let mut line = expanded[..tokens[k].1].matches('\n').count()+1;
                let input = crate::lexer::tokenize_shared(src.as_bytes());
                let ends = super::delimiter_ends(src.as_bytes(), &input);
                let spelling = |i: usize| input.get(i).map_or("", |&(_, a, b)| &src[a..b]);
                if let Some(open) = (1..input.len()).find(|&i| {
                    spelling(i-1) == "!" && matches!(spelling(i), "(" | "[" | "{")
                        && src[..input[i].1].matches('\n').count()+1 == line
                }) && let Some(at) = (open+1..ends[open].min(input.len())).find(|&i| {
                    (0..4).all(|j| spelling(i+j) == word(k+j))
                }) {
                    line = src[..input[at].1].matches('\n').count()+1;
                }
                return Some(format!("{line}:1: too many leading `super` keywords within `crate` (E0433)"));
            }
            k += 1;
        }
    }
    if edition < 2018 || memchr::memmem::find(src.as_bytes(), b"use ").is_none() { return None; }
    if !["std", "core", "alloc"].iter().any(|n| expanded.contains(&format!("mod {n}"))) { return None; }
    let tokens = crate::lexer::tokenize_shared(expanded.as_bytes());
    let word = |k: usize| tokens.get(k).map_or("", |&(_, a, b)| &expanded[a..b]);
    let mut scopes = vec![0];
    let mut modules = Vec::new();
    let mut imports = Vec::new();
    for (i, &(_, start, _)) in tokens.iter().enumerate() {
        let scope = *scopes.last()?;
        match word(i) {
            "{" => scopes.push(i + 1),
            "}" => { scopes.pop(); }
            "use" if word(i + 2) == ":" && word(i + 3) == ":" => imports.push((scope, word(i + 1), start)),
            "mod" if matches!(word(i + 1), "std" | "core" | "alloc") && word(i + 2) == "{" => {
                let line = expanded[..start].matches('\n').count();
                if src.lines().nth(line).is_some_and(|l| l.contains('!') && !l.contains("mod ")) {
                    modules.push((scope, word(i + 1)));
                }
            }
            _ => {}
        }
    }
    imports.into_iter().find_map(|(scope, name, offset)| {
        if !modules.contains(&(scope, name)) { return None; }
        let line = expanded[..offset].matches('\n').count() + 1;
        Some(format!("{line}:1: `{name}` is ambiguous (E0659)"))
    })
}

/// An item with its own deprecation attribute has a distinct origin from
/// the enclosing module. Other members of the module share its deprecation
/// and may use one another without a warning.
pub(super) fn deprecated_members(src: &str) -> Option<String> {
    let toks = crate::lexer::tokenize_shared(src.as_bytes());
    let end = super::delimiter_ends(src.as_bytes(), &toks);
    let w = |k: usize| toks.get(k).map_or("", |&(_, a, b)| &src[a..b]);
    let mut modules = Vec::new();
    let mut aliases = Vec::new();
    let mut scopes = Vec::new();
    for k in 0..toks.len() {
        match w(k) {
            "{" => scopes.push(k),
            "}" => { scopes.pop(); }
            "#" if w(k + 1) == "[" && w(k + 2) == "deprecated" && end[k + 1] < toks.len() => {
                let mut i = end[k + 1] + 1;
                while w(i) == "#" && w(i + 1) == "[" && end[i + 1] < toks.len() {
                    i = end[i + 1] + 1;
                }
                if w(i) == "pub" { i += 1; }
                match w(i) {
                    "mod" if w(i + 2) == "{" => modules.push((w(i + 1), i + 2, end[i + 2])),
                    "type" if w(i + 2) == "=" => aliases.push((w(i + 1), scopes.last().copied(), i + 1)),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    let report = |k: usize, msg: String| {
        let pos = toks[k].1;
        let line = src[..pos].matches('\n').count() + 1;
        let col = pos - src[..pos].rfind('\n').map_or(0, |p| p + 1) + 1;
        level(src, pos, "deprecated", "", 1).then(|| format!("{line}:{col}: use of deprecated {msg}"))
    };
    for k in 1..toks.len() {
        if w(k - 1) == "use" && w(k + 1) == ":" && w(k + 2) == ":" {
            for &(module, start, stop) in &modules {
                if w(k) != module || (start..stop).contains(&k) { continue; }
                let member = w(k + 3);
                let Some(i) = (start..stop.min(toks.len())).find(|&i| w(i) == "struct" && w(i + 1) == member) else { continue };
                let kind = match w(i + 2) { ";" => "unit struct", "(" => "tuple struct", _ => "struct" };
                if let Some(msg) = report(k, format!("{kind} `{module}::{member}`")) { return Some(msg); }
            }
        }
        // A field of another type can name a deprecated alias in the same module.
        if !matches!(w(k - 1), "(" | ":" | ",") { continue; }
        for &(name, scope, decl) in &aliases {
            if w(k) != name || k == decl || scope.is_some_and(|s| k <= s || k >= end[s]) { continue; }
            let Some(head) = (0..k).rev().find(|&i| matches!(w(i), "struct" | "fn" | "enum" | "impl" | ";" | "}")) else { continue };
            if w(head) == "struct" && !matches!(w(head.saturating_sub(1)), "]") {
                if let Some(msg) = report(k, format!("type alias `{name}`")) { return Some(msg); }
            }
        }
    }
    None
}
