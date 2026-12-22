//! A path that starts with `::` and then `super`, `self` or `crate` (`use ::super::S;`, `::crate::f()`, `let _:
//! ::super::S`): rustc's E0433 "global paths cannot start with `super`", at the keyword. In a `use`, `::self::S` is
//! "`self` in paths can only be used in start position or last position" instead. Not in a macro's definition, whose
//! body is resolved where it expands

/// Whether the source may have one: `::` and then, past any spaces, `super`, `self` or `crate`. Not a `::` after a
/// segment, a type or a call (`io::{self}`, `<T>::`, `f()::`), which starts no path
pub(super) fn needed(src: &str) -> bool {
    let b = src.as_bytes();
    memchr::memmem::find_iter(b, b"::").any(|at| {
        if at > 0 && (b[at - 1].is_ascii_alphanumeric() || matches!(b[at - 1], b'_' | b'>' | b')')) {
            return false;
        }
        if !b.get(at + 2).is_some_and(|c| matches!(c, b's' | b'c' | b'{' | b' ' | b'\t' | b'\n' | b'\r' | b'/')) {
            return false;
        }
        let rest = src[at + 2..].trim_start();
        let rest = rest.strip_prefix('{').map(str::trim_start).unwrap_or(rest);
        ["super", "self", "crate"].iter().any(|k| {
            rest.strip_prefix(k).is_some_and(|tail| !tail.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
        })
    })
}

/// The first such path's error, as `line:col: message`
pub(super) fn check(src: &str) -> Option<String> {
    let b = src.as_bytes();
    let tokens = crate::lexer::tokenize_shared(b);
    let word = |k: usize| tokens.get(k).map_or("", |&(_, a, e)| &src[a..e]);
    let ident = |k: usize| tokens.get(k).is_some_and(|t| t.0 == 0);
    let sym = |k: usize, c: &str| tokens.get(k).is_some_and(|t| t.0 == 1) && word(k) == c;
    // (a `::` of 2 adjacent `:`, not the end of a `:::`)
    let colons = |k: usize| sym(k, ":") && sym(k + 1, ":") && tokens[k].2 == tokens[k + 1].1;
    // (the token before a `::` that starts a path: no segment, type or call before it)
    let starts_path = |k: usize| {
        if k == 0 {
            return true;
        }
        let p = k - 1;
        if ident(p) {
            return super::reserved_word(word(p).as_bytes()) && !matches!(word(p), "self" | "super" | "crate" | "Self");
        }
        // (a `:` before it only as a type's, `x: ::super::S`, not one of a `:::`)
        let joined_colon = sym(p, ":") && tokens[p].2 == tokens[k].1;
        !(sym(p, ">") || sym(p, ")") || sym(p, "]") || joined_colon || sym(p, "'") || sym(p, "$") || tokens[p].0 == 2)
    };
    let pos = |k: usize| {
        let at = tokens[k].1;
        let line = memchr::memchr_iter(b'\n', &b[..at]).count() + 1;
        let col = src[src[..at].rfind('\n').map_or(0, |n| n + 1)..at].chars().count() + 1;
        (line, col)
    };
    let mut close = None;
    let mut in_use = false;
    let mut k = 0;
    while k < tokens.len() {
        // (a macro's definition: its body is no path of the program's)
        if word(k) == "macro_rules" && sym(k + 1, "!") {
            let open = (k + 2..tokens.len()).find(|&j| sym(j, "{") || sym(j, "(") || sym(j, "["));
            let Some(open) = open else { break };
            let close = close.get_or_insert_with(|| super::delimiter_ends(b, &tokens))[open];
            if close == usize::MAX {
                break;
            }
            k = close + 1;
            continue;
        }
        if ident(k) && word(k) == "use" && (k == 0 || !sym(k - 1, "$")) {
            in_use = true;
        } else if sym(k, ";") || sym(k, "{") && !in_use {
            in_use = false;
        }
        if colons(k) && starts_path(k) {
            // (`::super::S`, or the first segments of a group, `use ::{super::S, self::T}`)
            let mut heads = vec![];
            if sym(k + 2, "{") {
                let mut depth = 0usize;
                let mut j = k + 2;
                let mut first = true;
                while j < tokens.len() {
                    if sym(j, "{") {
                        depth += 1;
                        first = depth == 1;
                    } else if sym(j, "}") {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    } else if depth == 1 && sym(j, ",") {
                        first = true;
                    } else if first {
                        if depth == 1 {
                            heads.push(j);
                        }
                        first = false;
                    }
                    j += 1;
                }
            } else {
                heads.push(k + 2);
            }
            for h in heads {
                let kw = word(h);
                if !ident(h) || !matches!(kw, "super" | "self" | "crate") {
                    continue;
                }
                let (line, col) = pos(h);
                return Some(if kw == "self" && in_use {
                    format!("{line}:{col}: `self` in paths can only be used in start position or last position")
                } else {
                    format!("{line}:{col}: global paths cannot start with `{kw}` (E0433)")
                });
            }
        }
        k += 1;
    }
    None
}
