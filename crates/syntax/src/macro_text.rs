//! The text produced by literal macros and the token groups used to evaluate them.

use crate::lit::{self, Lit};
use crate::parse::{Expr, TokKind, tokenize};

/// Evaluate a string attribute value after declarative macro expansion.
pub fn literal_string(value: &str) -> Option<String> {
    if let Some(text) = crate::cfg::str_value(value) {
        return Some(text);
    }
    if !value.contains('!') {
        return None;
    }
    let Expr::Macro(path, group, _) = crate::parse::parse_expr(value.trim()).ok()? else { return None };
    lit_macro_text(path.literal_macro_name()?, &group).ok()
}

/// The contents of `( .. )` / `[ .. ]` / `{ .. }`
pub fn strip_delims(g: &str) -> Option<&str> {
    let t = g.trim();
    let first = t.chars().next()?;
    let last = t.chars().last()?;
    if !matches!(first, '(' | '[' | '{') || !matches!(last, ')' | ']' | '}') || t.len() < 2 {
        return None;
    }
    Some(&t[1..t.len() - 1])
}

/// Splits on the top-level symbol sep (not inside brackets or strings)
pub fn split_top(s: &str, sep: &str) -> Option<Vec<String>> {
    let toks = tokenize(s).ok()?;
    let mut parts = Vec::new();
    let mut depth = 0;
    let mut start = 0usize;
    for t in &toks {
        match t.kind {
            TokKind::Open => depth += 1,
            TokKind::Close => depth -= 1,
            TokKind::Punct if depth == 0 && t.text == sep => {
                parts.push(s[start..t.lo as usize].to_string());
                start = t.lo as usize + t.text.len();
            }
            _ => {}
        }
    }
    parts.push(s[start..].to_string());
    Some(parts)
}

pub fn lit_macro_text(name: &str, g: &str) -> Result<String, String> {
    if name == "stringify" {
        return Ok(tokens_text(strip_delims(g).unwrap_or("")));
    }
    let mut out = String::new();
    let expected = || "expected a literal (only literals, like `\"foo\"`, `-42` and `3.14`, can be passed to `concat!()`)".to_string();
    for a in macro_arg_texts(g) {
        let expr = crate::parse::parse_expr(a.trim()).map_err(|_| expected())?;
        if let Expr::Macro(path, group, _) = &expr && let Some(inner) = path.literal_macro_name() {
            out.push_str(&lit_macro_text(inner, group)?);
            continue;
        }
        let (token, negative) = match expr {
            Expr::Lit(token, _) => (token, false),
            Expr::Unary(op, inner, _) if op == "-" => match *inner {
                Expr::Lit(token, _) => (token, true),
                _ => return Err(expected()),
            },
            _ => return Err(expected()),
        };
        let literal = lit::lit(&token).ok_or_else(expected)?;
        if negative {
            if !matches!(literal, Lit::Int(_) | Lit::Float(_)) {
                return Err(expected());
            }
            out.push('-');
        }
        match literal {
            Lit::Int(n) => out.push_str(n.base10_digits()),
            Lit::Float(_) => out.extend(token.trim_end_matches("f32").trim_end_matches("f64").chars().filter(|&ch| ch != '_')),
            Lit::Bool(value) => out.push_str(if value { "true" } else { "false" }),
            Lit::Char(ch) => out.push(ch),
            Lit::Str(text) => out.push_str(&text),
            Lit::Byte(_) | Lit::ByteStr(_) => return Err("cannot concatenate a byte string literal".into()),
            Lit::CStr(_) => return Err("cannot concatenate a C string literal".into()),
        }
    }
    Ok(out)
}

/// Split a macro invocation into its arguments, allowing a trailing comma.
pub fn macro_arg_texts(g: &str) -> Vec<String> {
    let Some(inner) = strip_delims(g) else { return vec![] };
    let mut v = split_top(inner, ",").unwrap_or_default();
    if v.last().is_some_and(|s| s.trim().is_empty()) {
        v.pop();
    }
    v
}

/// Prints source text with the same spacing as proc_macro2's Display (the same as parse.rs's tokens_text)
pub fn tokens_text(src: &str) -> String {
    let Ok(toks) = tokenize(src) else { return src.trim().to_string() };
    let mut s = String::new();
    for k in 0..toks.len() {
        let t = &toks[k];
        if k > 0 && space_between(&toks, k, src) {
            s.push(' ');
        }
        // (a raw identifier as written: `stringify!(r#foo)` is "r#foo")
        if t.is_raw() {
            s.push_str("r#");
        }
        s.push_str(&t.text);
    }
    s
}

/// `stringify!`: whether a space goes between two tokens. Tokens next to each other in the text stay together; else
/// rustc's printer's rules: none inside a path (`a::b`), before `,` `;` `.`, after `.`, between a name and its `(`
/// (`f(3)`), after `#` before `[`, just inside `(..)` / `[..]`, and between joined symbols (`->`, `>=`)
fn space_between(toks: &[crate::parse::Tok], k: usize, src: &str) -> bool {
    let (a, b) = (&toks[k - 1], &toks[k]);
    // (`::` is two `:` tokens: the one before a joined `:`, and the one after)
    let colon2_starts = |i: usize| toks.get(i).is_some_and(|t| t.text == ":" && t.joint) && toks.get(i + 1).is_some_and(|t| t.text == ":");
    if colon2_starts(k) || (k >= 2 && colon2_starts(k - 2)) {
        return false;
    }
    let end = a.lo as usize + a.text.len() + if a.is_raw() { 2 } else { 0 };
    if src.get(end..b.lo as usize).is_some_and(|g| g.is_empty()) {
        return false;
    }
    if a.kind == TokKind::Punct && a.joint && b.kind == TokKind::Punct {
        return false;
    }
    let (x, y) = (a.text.as_str(), b.text.as_str());
    if y == "!" && a.kind == TokKind::Ident && (a.is_raw() || !crate::parse::reserved_kw(x, false))
        && toks.get(k + 1).is_some_and(|token| token.kind == TokKind::Open)
    {
        return false;
    }
    if x == "::" || y == "::" || matches!(y, "," | ";" | ".") || x == "." || (x == "#" && y == "[") {
        return false;
    }
    if (a.kind == TokKind::Open && x != "{") || (b.kind == TokKind::Close && y != "}") {
        return false;
    }
    if y == "(" && a.kind == TokKind::Ident && (!crate::parse::reserved_kw(x, false) || matches!(x, "fn" | "Self" | "pub")) {
        return false;
    }
    true
}
