//! Whether an `extern crate`'s `#[macro_use]` brings a macro the program invokes (unused_imports' "unused
//! `#[macro_use]` import" otherwise): one of the crate's that the text invokes by name, `name!(..)`, and is no macro of
//! the program's own. std's crates export these: alloc `vec!` and `format!`, std all of core's and alloc's and its own
//! (`println!`, `dbg!`, ..), core the rest; another crate any. A derive is one (`#[derive(Debug)]` is core's macro)

/// std's own macros, which core does not export
const STD_ONLY: &[&str] = &[
    "print", "println", "eprint", "eprintln", "dbg", "thread_local", "is_x86_feature_detected",
    "is_aarch64_feature_detected", "is_arm_feature_detected", "is_riscv_feature_detected",
];

/// alloc's macros
const ALLOC: &[&str] = &["vec", "format"];

/// `tokens` the text's; `krate` the crate the item loads; `list` the names of `#[macro_use(a, b)]` (none for all)
pub(super) fn used(src: &str, tokens: &[(u8, usize, usize)], krate: &str, list: &[&str]) -> bool {
    let word = |k: usize| tokens.get(k).map_or("", |&(_, a, e)| &src[a..e]);
    if tokens.iter().any(|t| t.0 == 0 && &src[t.1..t.2] == "derive") {
        return true;
    }
    let mut own = vec![];
    let mut invoked = vec![];
    for k in 0..tokens.len() {
        if tokens[k].0 != 0 || word(k + 1) != "!" {
            continue;
        }
        if word(k) == "macro_rules" {
            own.push(word(k + 2));
        } else if matches!(word(k + 2), "(" | "[" | "{") {
            invoked.push(word(k));
        }
    }
    let invoked: Vec<&str> = invoked.into_iter().filter(|m| !own.contains(m)).collect();
    if !list.is_empty() {
        return list.iter().all(|n| invoked.contains(n));
    }
    match krate {
        "alloc" => invoked.iter().any(|m| ALLOC.contains(m)),
        "core" => invoked.iter().any(|m| !STD_ONLY.contains(m) && !ALLOC.contains(m)),
        _ => !invoked.is_empty(),
    }
}

#[cfg(test)]
mod tests {
    use super::used;

    #[test]
    fn macro_use_by_the_macros_invoked() {
        let at = |src: &str, krate: &str, list: &[&str]| used(src, &crate::lexer::tokenize_shared(src.as_bytes())[..], krate, list);
        assert!(!at("fn main() { println!(\"x\"); let v = vec![1]; }", "core", &[]));
        assert!(at("fn main() { assert!(true); }", "core", &[]));
        assert!(at("#[derive(Debug)] struct S;", "core", &[]));
        assert!(!at("macro_rules! assert { () => {} } fn main() { assert!(); }", "core", &[]));
        assert!(!at("fn main() { println!(\"x\"); }", "alloc", &[]));
        assert!(at("fn main() { let _ = format!(\"x\"); }", "alloc", &[]));
        assert!(at("fn main() { println!(\"x\"); }", "std", &[]));
        assert!(!at("fn main() { if false { panic!() } }", "core", &["panic", "assert"]));
        assert!(at("fn main() { if false { panic!() } }", "core", &["panic"]));
        assert!(!at("fn main() { let x = 1 != 2; }", "serde", &[]));
    }
}
