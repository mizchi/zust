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
    let src = "struct P {\n    x: u32,\n}\nfn f(p: &P) -> u32 {\n    let v = vec![1u8, 2];\n    let n = v.len();\n    let c = |y: u32| y + p.x;\n    c(n as u32)\n}\nfn g<T: Clone>(t: &T) -> T {\n    let h = |u: &T| u.clone();\n    h(t)\n}\nfn main() {\n    let p = P { x: 1 };\n    let k = f(&p);\n    let q = g(&k);\n    println!(\"{}\", q);\n}\n";
    let mut s = Session::new(Options { jobs: 1, no_cache: true, ..Default::default() });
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
}
