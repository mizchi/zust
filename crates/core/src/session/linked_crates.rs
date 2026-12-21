//! The names a program's `extern crate` items of std's own crates bind, for its `use` paths: `extern crate alloc;`
//! binds `alloc`, `extern crate core as iso;` binds `iso`. Not another crate's, which may be none (`extern crate
//! fake_crate as extra;` is E0463, which cfg rewrote to a `use` for the import check to find). In edition 2015 only
//! the crate root's: a `use` path starts there, not in the module or block of the item (`mod a { extern crate alloc;
//! use alloc::vec::Vec; }` is E0432)

/// The bound names; `externs` are the items the configuring blanked in `src`, as (position, text)
pub(super) fn names<'a>(src: &str, externs: &'a [(usize, String)], edition: u16) -> Vec<&'a str> {
    let mut depths = None;
    let mut out = vec![];
    for (at, text) in externs {
        let w: Vec<&str> = text.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).collect();
        let Some(k) = w.iter().position(|&x| x == "crate") else { continue };
        let Some(&name) = w.get(k + 1) else { continue };
        if !matches!(name, "core" | "alloc" | "std") {
            continue;
        }
        if edition < 2018 {
            let toks = depths.get_or_insert_with(|| crate::lexer::tokenize_shared(src.as_bytes()));
            let depth = toks.iter().take_while(|t| t.1 < *at).fold(0i32, |d, t| {
                d + match (t.0, &src.as_bytes()[t.1..t.2]) {
                    (1, b"{") => 1,
                    (1, b"}") => -1,
                    _ => 0,
                }
            });
            if depth != 0 {
                continue;
            }
        }
        match (w.get(k + 2), w.get(k + 3)) {
            (Some(&"as"), Some(&alias)) => {
                if alias != "_" {
                    out.push(alias);
                }
            }
            _ => out.push(name),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::names;

    #[test]
    fn names_of_std_crates_at_the_root() {
        let src = "extern crate alloc;\nextern crate core as iso;\nextern crate fake as f;\nmod a { extern crate std as s; }\nfn main() {}\n";
        let at = |w: &str| src.find(w).unwrap();
        let externs: Vec<(usize, String)> = ["extern crate alloc;", "extern crate core as iso;", "extern crate fake as f;", "extern crate std as s;"]
            .iter().map(|t| (at(t), t.to_string())).collect();
        assert_eq!(names(src, &externs, 2015), ["alloc", "iso"]);
        assert_eq!(names(src, &externs, 2021), ["alloc", "iso", "s"]);
    }
}
