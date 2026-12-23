//! unused_extern_crates (allow by default; in the `unused` group): an `extern crate` of std's own crates at the crate
//! root that nothing uses. Edition 2018 has `core` and `std` in the extern prelude already, so an `extern crate core;`
//! of the same name is unused whatever names `core` (`use core::mem;` resolves through the prelude), and "not
//! idiomatic" where a path names the item itself (`crate::core::mem`, and std's prelude import names `std`). Another (`extern crate alloc;`, `extern crate
//! core as c;`) adds its name to the prelude: unused only where nothing else names it. Not one with an attribute
//! (`#[macro_use]`, `#[cfg(..)]`, a level of its own), a `pub` one or one in a module, and not in a crate without std's
//! prelude (`#![no_std]` has no `std` there)

/// Whether the text may have one: an `extern crate` (blanked: `externs`) and a level that names the lint or its group
pub(super) fn needed(src: &str, externs: &[(usize, String)]) -> bool {
    !externs.is_empty() && memchr::memmem::find(src.as_bytes(), b"unused").is_some()
}

/// The first such item's error, as `line:col: message`. `src` is the text with the `extern crate` items blanked
/// (crate::cfg), `externs` those items, as (position, text)
pub(super) fn check(src: &str, externs: &[(usize, String)], edition: u16) -> Option<String> {
    check_declarations(src, externs, edition, false)
}

pub(super) fn check_declarations(src: &str, externs: &[(usize, String)], edition: u16, workspace: bool) -> Option<String> {
    if !super::parens::denied(super::parens::crate_levels_in_group(src, "unused_extern_crates", "unused", (0, false))) {
        return None;
    }
    let b = src.as_bytes();
    if memchr::memmem::find(b, b"no_std").is_some() || memchr::memmem::find(b, b"no_implicit_prelude").is_some() {
        return None;
    }
    // (a level set again anywhere: an item's or a module's own is not looked at)
    let allowed = ["allow", "expect", "warn"].iter().any(|l| {
        src.match_indices(l).any(|(at, _)| {
            let rest = src[at + l.len()..].trim_start();
            rest.starts_with('(') && rest[1..].split(')').next().is_some_and(|names| names.split(',').map(str::trim).any(|name| matches!(name, "unused" | "unused_extern_crates")))
        })
    });
    if allowed {
        return None;
    }
    let tokens = crate::lexer::tokenize_shared(b);
    let word = |k: usize| tokens.get(k).map_or("", |&(_, a, e)| &src[a..e]);
    let ident = |k: usize| tokens.get(k).is_some_and(|t| t.0 == 0);
    let sym = |k: usize, c: &str| tokens.get(k).is_some_and(|t| t.0 == 1) && word(k) == c;
    for (at, text) in externs {
        let at = *at;
        if at >= src.len() {
            continue;
        }
        let w: Vec<&str> = text.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).collect();
        let (krate, name) = match w.as_slice() {
            ["extern", "crate", krate] => (*krate, *krate),
            ["extern", "crate", krate, "as", alias] => (*krate, *alias),
            _ => continue,
        };
        let standard = matches!(krate, "core" | "alloc" | "std");
        if !standard && (!workspace || krate == "self") || name == "_" || (krate == "std" && edition < 2018) {
            continue;
        }
        // (at the crate root, the item alone: no attribute or visibility before it)
        let k = tokens.partition_point(|t| t.1 < at);
        let depth = tokens[..k].iter().fold(0i64, |d, t| d + match (t.0, &b[t.1..t.2]) {
            (1, b"{") => 1,
            (1, b"}") => -1,
            _ => 0,
        });
        if depth != 0 || k > 0 && !(sym(k - 1, ";") || sym(k - 1, "}") || sym(k - 1, "]") && inner_attribute_end(&tokens, src, k - 1)) {
            continue;
        }
        let named = |j: usize| ident(j) && word(j) == name;
        let line = memchr::memchr_iter(b'\n', &b[..at]).count() + 1;
        let col = src[src[..at].rfind('\n').map_or(0, |n| n + 1)..at].chars().count() + 1;
        if standard && edition >= 2018 && name == krate && krate != "alloc" {
            // (a path through the item: `crate::core`, `self::core` at the root; std's prelude, which the crate root
            // imports, is one)
            let item_path = krate == "std" || (3..tokens.len()).any(|j| {
                named(j) && sym(j - 1, ":") && sym(j - 2, ":") && matches!(word(j - 3), "crate" | "self" | "super")
            });
            let msg = if item_path { "`extern crate` is not idiomatic in the new edition" } else { "unused extern crate" };
            return Some(format!("{line}:{col}: {msg}"));
        }
        if !(0..tokens.len()).any(|j| named(j) && !(at..at + text.len()).contains(&tokens[j].1)) {
            return Some(format!("{line}:{col}: unused extern crate"));
        }
    }
    None
}

/// Whether the `]` at k ends an inner attribute (`#![deny(unused)]`), which is no attribute of the next item
fn inner_attribute_end(tokens: &[(u8, usize, usize)], src: &str, k: usize) -> bool {
    let word = |j: usize| tokens.get(j).map_or("", |&(_, a, e)| &src[a..e]);
    let mut depth = 0usize;
    let mut j = k;
    loop {
        match word(j) {
            "]" => depth += 1,
            "[" => {
                depth -= 1;
                if depth == 0 {
                    return j >= 2 && word(j - 1) == "!" && word(j - 2) == "#";
                }
            }
            _ => {}
        }
        if j == 0 {
            return false;
        }
        j -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::check;

    #[test]
    fn unused_extern_crates_of_std() {
        // (as the configuring leaves the text: each `extern crate` item blanked, and listed)
        let at = |src: &str, edition| {
            let mut text = src.to_string();
            let mut externs = vec![];
            for (k, _) in src.match_indices("extern crate") {
                let end = k + src[k..].find(';').unwrap() + 1;
                externs.push((k, src[k..end].to_string()));
                text.replace_range(k..end, &" ".repeat(end - k));
            }
            check(&text, &externs, edition)
        };
        assert_eq!(at("#![deny(unused)]\nextern crate core;\nfn main() {}\n", 2015).as_deref(), Some("2:1: unused extern crate"));
        let used_2018 = "#![deny(unused_extern_crates)]\nextern crate core;\nuse core::mem;\nfn main() { mem::drop(1); }\n";
        assert_eq!(at(used_2018, 2018).as_deref(), Some("2:1: unused extern crate"));
        assert_eq!(at(used_2018, 2015), None);
        let item = "#![deny(unused_extern_crates)]\nextern crate core;\nfn main() { let _ = crate::core::mem::size_of::<u8>(); }\n";
        assert_eq!(at(item, 2018).as_deref(), Some("2:1: `extern crate` is not idiomatic in the new edition"));
        assert_eq!(at("#![deny(unused)]\nextern crate core as c2;\nfn main() {}\n", 2018).as_deref(), Some("2:1: unused extern crate"));
        assert_eq!(at("#![deny(unused)]\nextern crate std;\nfn main() {}\n", 2018).as_deref(), Some("2:1: `extern crate` is not idiomatic in the new edition"));
        for src in [
            "#![deny(unused)]\nextern crate alloc;\nmod m { pub use alloc::vec::Vec; }\nfn main() {}\n",
            "#![deny(unused)]\nextern crate core as c2;\nfn main() { let _ = c2::mem::size_of::<u8>(); }\n",
            "#![deny(unused)]\n#[macro_use]\nextern crate core;\nfn main() {}\n",
            "#![deny(unused)]\npub extern crate core;\nfn main() {}\n",
            "#![deny(warnings)]\nextern crate core;\nfn main() {}\n",
            "#![deny(unused)]\n#![no_std]\nextern crate std;\nfn main() {}\n",
            "#![deny(unused)]\nextern crate core;\n#[allow(unused_extern_crates)]\nmod m {}\nfn main() {}\n",
            "#![deny(unused)]\nmod m { extern crate core; }\nfn main() {}\n",
            "extern crate core;\nfn main() {}\n",
        ] {
            assert_eq!(at(src, 2018), None, "{src}");
        }
    }
}
