//! Session::type_at with record_types (zust-analyzer's hover): the types the check gives the user's expressions, at
//! the token each starts at; a generic fn's in its parameters' names; kept for the fns a later check does not check
//! again, at their new lines
#![cfg(feature = "acg")]

use zustc::session::{Options, Session};

fn table(s: &Session, src: &str, want: &[(&str, &str, &str)]) -> Vec<String> {
    let mut bad = vec![];
    for (line_has, tok, ty) in want {
        let (l, text) = src.lines().enumerate().find(|(_, t)| t.contains(line_has)).unwrap();
        let c = text.find(line_has).unwrap() + line_has.find(tok).unwrap();
        let got = s.type_at(l as u32 + 1, c as u32);
        if got != Some(*ty) {
            bad.push(format!("{line_has} / {tok}: want {ty}, got {got:?}"));
        }
    }
    bad
}

#[test]
fn types_at_expressions() {
    // (with the cache and without: a check from the record or the cache, and one that lowers everything)
    for no_cache in [true, false] {
        types_at_expressions_with(no_cache);
    }
}

fn types_at_expressions_with(no_cache: bool) {
    let src = "struct P {\n    x: u32,\n}\nfn f(p: &P) -> u32 {\n    let v = vec![1u8, 2];\n    let n = v.len();\n    let c = |y: u32| y + p.x;\n    c(n as u32)\n}\nfn g<T: Clone>(t: &T) -> T {\n    let h = |u: &T| u.clone();\n    h(t)\n}\nfn main() {\n    let p = P { x: 1 };\n    let k = f(&p);\n    let q = g(&k);\n    println!(\"{}\", q);\n}\n";
    let mut s = Session::new(Options { jobs: 1, no_cache, ..Default::default() });
    s.record_types = true;
    assert!(s.check(src).is_empty());
    let want = [("v.len()", "v", "Vec<u8>"), ("v.len()", "len", "usize"), ("y + p.x", "y", "u32"), ("y + p.x", "p", "&P"), ("y + p.x", "x", "u32"), ("c(n as", "n", "usize"), ("u.clone()", "u", "&T"), ("u.clone()", "clone", "T"), ("h(t)", "t", "&T"), ("g(&k)", "k", "u32")];
    let bad = table(&s, src, &want);
    assert!(bad.is_empty(), "{bad:#?}");
    // (an edit above f: f is not checked again, its types move down a line with it)
    let src2 = src.replacen("struct P {\n", "// a comment\nstruct P {\n", 1);
    assert!(s.check(&src2).is_empty());
    let bad = table(&s, &src2, &want);
    assert!(bad.is_empty(), "after the edit: {bad:#?}");
    // (a line put in f, its tokens the same: its types move with what follows)
    let src3 = src2.replacen("    let n = v.len();\n", "\n    let n = v.len();\n", 1);
    assert!(s.check(&src3).is_empty());
    let bad = table(&s, &src3, &want);
    assert!(bad.is_empty(), "after a line put in f: {bad:#?}");
    // (a change in f only: f's part made again, g's kept as it was)
    let src4 = src3.replacen("vec![1u8, 2]", "vec![1u16, 2]", 1);
    assert!(s.check(&src4).is_empty());
    let want4: Vec<(&str, &str, &str)> = want.iter().map(|&(l, t, ty)| (l, t, if ty == "Vec<u8>" { "Vec<u16>" } else { ty })).collect();
    let bad = table(&s, &src4, &want4);
    assert!(bad.is_empty(), "after a change in f: {bad:#?}");
}

/// A field read as a place (`&s.x`, `s.x = ..`): its type at its name
#[test]
fn types_at_field_places() {
    let src = "struct S {\n    x: u16,\n}\nfn main() {\n    let mut s = S { x: 1 };\n    s.x = 2;\n    let r = &s.x;\n    println!(\"{}\", r);\n}\n";
    let mut s = Session::new(Options { jobs: 1, ..Default::default() });
    s.record_types = true;
    assert!(s.check(src).is_empty());
    let bad = table(&s, src, &[("s.x = 2", "x", "u16"), ("s.x = 2", "s", "S"), ("&s.x", "x", "u16")]);
    assert!(bad.is_empty(), "{bad:#?}");
}

/// The table after edits whose fns a check does not lower again: an edit undone (its item's check from the cache) and
/// a closure taken out (its records go with it, a new expression at its place has its own type)
#[test]
fn types_at_after_undo_and_removal() {
    let at = |s: &Session, src: &str, line_has: &str, tok: &str| -> Option<String> {
        let (l, text) = src.lines().enumerate().find(|(_, t)| t.contains(line_has)).unwrap();
        let c = text.find(line_has).unwrap() + line_has.find(tok).unwrap();
        s.type_at(l as u32 + 1, c as u32).map(str::to_string)
    };
    let mut s = Session::new(Options { jobs: 1, ..Default::default() });
    s.record_types = true;
    let a = "fn f() -> u64 {\n    let x: u32 = 1;\n    let y = x;\n    y as u64\n}\nfn main() {\n    println!(\"{}\", f());\n}\n";
    let b = a.replace("let x: u32", "let x: u64");
    for (src, want) in [(a, "u32"), (b.as_str(), "u64"), (a, "u32")] {
        assert!(s.check(src).is_empty());
        assert_eq!(at(&s, src, "let y = x", "x").as_deref(), Some(want), "{src}");
    }
    // (a declaration out of the fn changed and changed back: the fn's item is the same, its types are not)
    let e = "struct P {\n    x: u32,\n}\nfn g(p: P) -> u64 {\n    let v = p.x;\n    v as u64\n}\nfn main() {\n    println!(\"{}\", g(P { x: 1 }));\n}\n";
    let e2 = e.replace("x: u32", "x: u64");
    for (src, want) in [(e, "u32"), (e2.as_str(), "u64"), (e, "u32")] {
        assert!(s.check(src).is_empty());
        assert_eq!(at(&s, src, "v as u64", "v").as_deref(), Some(want), "{src}");
    }
    let c = "fn f() -> u8 {\n    let k = |b: bool| b;\n    let _ = k(true);\n    1\n}\nfn main() {\n    println!(\"{}\", f());\n}\n";
    assert!(s.check(c).is_empty());
    let (l, col) = (2, c.lines().nth(1).unwrap().rfind("b;").unwrap() as u32);
    assert_eq!(s.type_at(l, col), Some("bool"));
    // (the closure taken out, the line kept: nothing of it is left at its place)
    let d = c.replace("    let k = |b: bool| b;\n    let _ = k(true);\n", "    let k = 5u8;\n    let _ = k;\n");
    assert!(s.check(&d).is_empty());
    assert_eq!(s.type_at(l, col), None, "{d}");
    assert_eq!(at(&s, &d, "let _ = k", "k").as_deref(), Some("u8"));
}

/// Fns whose lines overlap (two on one line; a fn written in another's body): each one's types found
#[test]
fn types_at_overlapping_fns() {
    let src = "fn f(x: u8) -> u8 { x } fn g(y: u16) -> u16 { y }\nfn h() -> u32 {\n    fn inner(z: u64) -> u64 {\n        z\n    }\n    let w = inner(1) as u32;\n    w\n}\nfn main() {\n    println!(\"{} {} {}\", f(1), g(2), h());\n}\n";
    let mut s = Session::new(Options { jobs: 1, ..Default::default() });
    s.record_types = true;
    assert!(s.check(src).is_empty());
    let bad = table(&s, src, &[("-> u8 { x }", "x", "u8"), ("-> u16 { y }", "y", "u16"), ("        z", "z", "u64"), ("    w", "w", "u32")]);
    assert!(bad.is_empty(), "{bad:#?}");
}

/// A fn written in another's body (hoisted): its first line's types at the columns it was written at
#[test]
fn types_at_hoisted_first_line() {
    let src = "fn h() -> u32 {\nfn inner(z: u64) -> u64 { z }\n    fn inner2(q: u8) -> u8 { q }\n    inner(1) as u32 + inner2(2) as u32\n}\nfn main() {\n    println!(\"{}\", h());\n}\n";
    let mut s = Session::new(Options { jobs: 1, ..Default::default() });
    s.record_types = true;
    assert!(s.check(src).is_empty());
    let bad = table(&s, src, &[("-> u64 { z }", "z }", "u64"), ("-> u8 { q }", "q }", "u8")]);
    assert!(bad.is_empty(), "{bad:#?}");
}

/// A fn after the names of the items of its body, on their line: its first line's types at the columns as written
#[test]
fn types_at_fn_after_renamed_items() {
    let src = "fn main() { struct A(u8); let _a = (A(1), A(2)); fn f(x: u8) -> u8 { x } f(0); }\n";
    let mut s = Session::new(Options { jobs: 1, ..Default::default() });
    s.record_types = true;
    assert!(s.check(src).is_empty());
    let bad = table(&s, src, &[("-> u8 { x }", "x }", "u8")]);
    assert!(bad.is_empty(), "{bad:#?}");
}
