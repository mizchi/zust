//! Whether macros::expand (the fast version: looks at the whole with lexer::tokenize) and the previous version (expand_reference: reads the whole with proc_macro2)
//! give the same results. Compared on the tests, examples and zustc's own sources that contain macro_rules!, and on the compiler combined for self-hosting

fn rs_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            // (tests/fuzz holds deliberately broken sources, which the reference cannot tokenize; zust-fuzz's
            // expand-diff compares the two on what it can)
            if p.ends_with("tests/fuzz") {
                continue;
            }
            rs_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn fast_expand_matches_reference() {
    let mut files = vec![];
    for d in ["tests", "examples", "crates", "out/selfhost"] {
        rs_files(std::path::Path::new(d), &mut files);
    }
    let mut n = 0;
    let mut bad = vec![];
    for p in &files {
        let Ok(src) = std::fs::read_to_string(p) else { continue };
        if !src.contains("macro_rules!") {
            continue;
        }
        n += 1;
        let a = zustc::macros::expand(&src);
        let b = zustc::macros::expand_reference(&src);
        // (Ones where both fail (unreadable sources) are not counted. Different messages are fine if the location is the same)
        match (&a, &b) {
            (Ok(x), Ok(y)) if x == y => {}
            (Err(x), Err(y)) if x.split(':').take(2).eq(y.split(':').take(2)) => {}
            _ => bad.push(format!("{}: {:?}", p.display(), (a.as_ref().map(|o| o.as_ref().map(|s| s.len())), b.as_ref().map(|o| o.as_ref().map(|s| s.len()))))),
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    assert!(n >= 5, "{n}");
}

#[test]
fn eager_concat_counts_toward_the_recursion_limit() {
    let src = r#"#![recursion_limit = "5"]
macro_rules! text {
    () => { "" };
    ($first:ident $(, $rest:ident)*) => { concat!("", text!($($rest),*)) };
}
fn main() { let _ = text!(A, A, A, A, A); }
"#;
    for result in [zustc::macros::expand(src), zustc::macros::expand_reference(src)] {
        let error = result.expect_err("eager macro calls count toward the recursion limit");
        assert!(error.contains("recursion limit reached"), "{error}");
    }
}

#[test]
fn a_local_macro_import_requires_a_visible_textual_definition() {
    let cases = [
        r#"
mod source {
    pub(crate) use message as missing;
    macro_rules! message { () => { 1u32 }; }
}
fn main() { let _ = source::missing!(); }
"#,
        r#"
mod other {
    macro_rules! message { () => { 1u32 }; }
}
mod source {
    pub(crate) use message as missing;
}
fn main() { let _ = source::missing!(); }
"#,
        r#"
mod source {
    macro_rules! message { () => { 1u32 }; }
    pub(crate) use {::message as missing};
}
fn main() { let _ = source::missing!(); }
"#,
    ];
    for src in cases {
        for result in [zustc::macros::expand(src), zustc::macros::expand_reference(src)] {
            let expanded = result.unwrap().unwrap();
            assert!(expanded.contains("source::missing!()"), "{expanded}");
        }
    }
}

#[test]
fn path_fragments_keep_generic_arguments_until_their_context_is_known() {
    for template in ["use $p;", "pub(in $p) struct A;", "#[$p] struct A;"] {
        let source = format!("macro_rules! make {{ ($p:path) => {{ {template} }} }} make!(item); make!(item<u8>);");
        let error = zustc::macros::expand(&source).unwrap_err();
        assert!(error.contains("unexpected generic arguments in path"), "{template}: {error}");
    }
    for template in ["type A = $p;", "fn make(_: $p) {}", "stringify!(use $p);"] {
        let source = format!("macro_rules! make {{ ($p:path) => {{ {template} }} }} make!(item<u8>);");
        let result = zustc::macros::expand(&source);
        assert!(result.is_ok(), "{template}: {result:?}");
    }
}

#[test]
fn absent_optional_path_fragments_do_not_validate_an_unwritten_attribute() {
    let definition = "macro_rules! generate { ($($([$attr:ty])? $variant:ident),*) => { enum E { $($(#[$attr])? $variant),* } } }";
    for input in ["", "First", "First, Second"] {
        let source = format!("{definition} generate!({input});");
        let result = zustc::macros::expand(&source);
        assert!(result.is_ok(), "{source}: {result:?}");
    }
    let source = format!("{definition} generate!(First, [default] Second);");
    assert!(zustc::macros::expand(&source).is_ok());
    let definition = definition.replace(":ty", ":expr");
    let source = format!("{definition} generate!(First, [inline] Second);");
    let error = zustc::macros::expand(&source).unwrap_err();
    assert!(error.contains("expected identifier, found metavariable"), "{error}");
}
