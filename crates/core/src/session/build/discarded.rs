//! Cache a successful CLI check across in-range changes to explicitly
//! typed integers in discarded expressions. Keep both the loaded input
//! and the actual expansion in the key. Builds, editor checks, and the
//! cache of diagnostics always use the original source.
use crate::key::{Key, KeyHasher, text_key};

/// Only the first statement of a regular free function. In particular
/// an identical line in a macro input, a string, a const context, or a
/// conditional item cannot match. Inspect the enclosing token trees,
/// not just the current line.
pub(super) fn in_function(s: &[u8], at: usize) -> bool {
    let toks = crate::lexer::tokenize(&s[..at + 3]);
    if toks.last() != Some(&(0, at, at + 3)) {
        return false;
    }
    let word = |i: usize| &s[toks[i].1..toks[i].2];
    let mut open = vec![];
    for i in 0..toks.len() - 1 {
        match word(i) {
            b"{" | b"(" | b"[" => open.push(i),
            b"}" | b")" | b"]" => {
                let Some(j) = open.pop() else { return false };
                if !matches!(
                    (word(j), word(i)),
                    (b"{", b"}") | (b"(", b")") | (b"[", b"]")
                ) {
                    return false;
                }
            }
            _ => {}
        }
    }
    let Some(body) = open.pop() else {
        return false;
    };
    if body + 2 != toks.len() || word(body) != b"{" {
        return false;
    }
    let start = |i| i == 0 || matches!(word(i - 1), b";" | b"{" | b"}");
    let public = |i| {
        if i != 0 && word(i - 1) == b"pub" {
            i - 1
        } else if i >= 4
            && word(i - 4) == b"pub"
            && word(i - 3) == b"("
            && matches!(word(i - 2), b"self" | b"crate" | b"super")
            && word(i - 1) == b")"
        {
            i - 4
        } else {
            i
        }
    };
    for i in open {
        if i < 2
            || word(i) != b"{"
            || toks[i - 1].0 != 0
            || word(i - 2) != b"mod"
            || !start(public(i - 2))
        {
            return false;
        }
    }
    let mut p = body;
    while p != 0 && !matches!(word(p - 1), b";" | b"{" | b"}" | b"!" | b"#" | b"=") {
        p -= 1;
    }
    let mut f = p;
    if f < body && word(f) == b"pub" {
        f += 1;
    }
    if f < body && word(f) == b"async" {
        f += 1;
    }
    start(p) && f + 3 < body && word(f) == b"fn" && toks[f + 1].0 == 0 && word(f + 2) == b"("
}

fn digits(stmt: &str) -> Option<(usize, usize)> {
    let expr = stmt
        .strip_prefix("let _")?
        .trim_start()
        .strip_prefix('=')?
        .trim_start();
    let expr = expr.strip_suffix(';')?.trim_end();
    let literal = if let Some((path, args)) = expr.split_once('(') {
        if !path.trim().split("::").all(|s| {
            let s = s.trim().as_bytes();
            s.first().is_some_and(u8::is_ascii_alphabetic)
                && s.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_')
        }) {
            return None;
        }
        args.strip_suffix(')')?.trim()
    } else {
        expr
    };
    let end = integer(literal)?;
    Some((stmt.rfind(literal)?, end))
}

pub(super) fn integer(literal: &str) -> Option<usize> {
    let end = literal.bytes().take_while(u8::is_ascii_digit).count();
    let value = literal[..end].parse::<u128>().ok()?;
    let ty = &literal[end..];
    let bits: u32 = match ty.get(1..)? {
        "8" => 8,
        "16" => 16,
        "32" => 32,
        "64" => 64,
        "128" => 128,
        _ => return None,
    };
    let bits = match ty.as_bytes()[0] {
        b'u' => bits,
        b'i' => bits - 1,
        _ => return None,
    };
    if bits < 128 && value >= (1u128 << bits) {
        return None;
    }
    Some(end)
}

fn normalized(src: &str) -> Option<Key> {
    if src.len() > 1024 * 1024 {
        return None;
    }
    let mut edits = vec![];
    let mut candidates = 0;
    for i in memchr::memmem::find_iter(src.as_bytes(), b"let _") {
        let tail = &src.as_bytes()[i..];
        let end = memchr::memchr(b'\n', &tail[..tail.len().min(513)]).unwrap_or(tail.len());
        if end > 512 {
            continue;
        }
        let line = src[i..i + end].trim_end();
        let Some((offset, n)) = digits(line) else {
            continue;
        };
        candidates += 1;
        if candidates > 16 {
            return None;
        }
        if in_function(src.as_bytes(), i) {
            edits.push((i + offset, n));
        }
    }
    if edits.is_empty() {
        return None;
    }
    let mut text = src.as_bytes().to_owned();
    let mut h = KeyHasher::new();
    h.add(&edits);
    for (at, count) in edits {
        text[at..at + count].fill(b'0');
    }
    h.add(&text_key(&text));
    Some(h.finish())
}

pub(super) fn key(ctx: Key, loaded: &str, expanded: &str) -> Option<Key> {
    let a = normalized(loaded)?;
    let b = if loaded == expanded {
        a
    } else {
        normalized(expanded)?
    };
    let mut h = KeyHasher::new();
    h.add("checked discarded integers");
    h.add(&ctx);
    h.add(&a);
    h.add(&b);
    Some(h.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_runtime_discarded_integer_values_are_ignored() {
        let input =
            "pub mod a {\npub fn run(x: u32) -> bool {\n let _ = a::pass(17u32);\n true\n}\n}";
        let edit = |s: &str| s.replace("17u32", "53u32");
        assert!(normalized(input).is_some());
        for vis in ["pub(self)", "pub(crate)", "pub(super)"] {
            let nested = input.replace("pub mod", &format!("{vis} mod"));
            assert!(normalized(&nested).is_some());
            assert_eq!(normalized(&nested), normalized(&edit(&nested)));
        }
        assert_eq!(normalized(input), normalized(&edit(input)));
        assert_ne!(
            normalized(input),
            normalized(&input.replace("17u32", "53i32"))
        );
        assert_ne!(
            normalized(input),
            normalized(&input.replace("17u32", "1u32"))
        );
        assert_ne!(key(3, input, input), key(2, input, input));
        assert_ne!(
            key(3, input, input),
            key(3, input, &input.replace("true", "false"))
        );
        for stmt in [
            "let _ = 17i8;",
            "let _= pass( 1234u64 );",
            "let _ = x::f(0u8);",
        ] {
            assert!(digits(stmt).is_some(), "{stmt}");
        }
        for stmt in [
            "let x = 17u8;",
            "let _ = 128i8;",
            "let _ = 256u8;",
            "let _ = x(1-5u8);",
            "let _ = a!(17u32);",
            "let _ = 3;",
            "let _ = a(1u8) + b(8u8);",
            "let _ = 0xffu8;",
            "let _ = a(4u32); f();",
            "let _ = [1; 15u32];",
        ] {
            assert_eq!(digits(stmt), None, "{stmt}");
        }
        for src in [
            input.replace("pub fn", "const fn"),
            input.replace("pub fn", "#[run]\npub fn"),
            format!("invoke! {{ {input} }}"),
            format!("macro_rules! a {{ () => {{ {input} }} }}"),
            format!("/*{input}*/"),
            format!("const T: &str = r#\"{input}\"#;"),
            input.replace("let _", "let answer"),
            input.replace("let _", "const { let _"),
            input.replace("pass(17", "pass!(17"),
            input.replace("17u32", "4294967296u32"),
        ] {
            assert_eq!(normalized(&src), None, "{src}");
        }
        assert_ne!(
            normalized(&input.replace("pass", "f17u32")),
            normalized(&input.replace("pass", "f53u32"))
        );
    }
}
