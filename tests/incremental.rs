//! session's cache and parallelism: a second build reads everything from the cache and gives the same .o,
//! a change to one fn recompiles only that fn, and compiling in parallel with fork gives the same .o as one process.
#![cfg(feature = "acg")]
use zustc::session::{Options, Session};

fn program(k: u32) -> String {
    let mut s = String::new();
    for i in 0..120 {
        let m = if i == 7 { k } else { 31 };
        s.push_str(&format!("fn f{i}(x: u64) -> u64 {{ let mut s = x; for j in 0..{} {{ s = s.wrapping_mul({m}).wrapping_add(j * {i}); }} s % 1000 }}\n", i % 5 + 2));
    }
    s.push_str("fn main() { let mut t = 1u64; let v: Vec<u64> = (0..10).collect();\n");
    for i in 0..120 {
        s.push_str(&format!("    t = t.wrapping_add(f{i}(t + v[{}]));\n", i % 10));
    }
    s.push_str("    println!(\"{t}\");\n}\n");
    s
}

#[test]
fn cache_and_parallel() {
    let dir = std::env::temp_dir().join(format!("d2cache_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("p");
    let cp = dir.join("p.cache");
    let run = |src: &str, jobs: usize, cache: bool| {
        let mut s = Session::new(Options { jobs, no_cache: !cache, keep_obj: true, ..Default::default() });
        if cache {
            s.load_cache(&cp);
        }
        let rep = s.build(src, &out).unwrap();
        if cache {
            s.save_cache(&cp).unwrap();
        }
        let obj = std::fs::read(out.with_extension("o")).unwrap();
        let o = std::process::Command::new(&out).output().unwrap();
        (rep, obj, o.stdout)
    };
    let src = program(31);
    let (r1, o1, s1) = run(&src, 1, true);
    assert!(r1.fns_compiled > 120 && r1.fns_hit == 0, "{r1:?}");
    let (r2, o2, s2) = run(&src, 1, true);
    assert_eq!(r2.fns_compiled, 0, "{r2:?}");
    assert_eq!(r2.items_parsed, 0, "{r2:?}");
    assert!(o1 == o2 && s1 == s2);
    // Change just one fn
    let src2 = program(37);
    let (r3, o3, s3) = run(&src2, 1, true);
    assert_eq!(r3.fns_compiled, 1, "{r3:?}");
    // The same .o and output in parallel (fork) and in one process without a cache
    let (_, o4, s4) = run(&src2, 4, false);
    let (_, o5, s5) = run(&src2, 1, false);
    assert!(o3 == o4 && o4 == o5, "objects differ");
    assert!(s3 == s4 && s4 == s5);
}

/// The object is not kept next to the output (only its hash, in the cache), and the link is still skipped when the
/// object is the one the output was linked from: not after an edit, nor when the output changed since
#[test]
fn object_not_kept_link_skipped() {
    let dir = std::env::temp_dir().join(format!("d2cache_obj_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("p");
    let cp = dir.join("p.cache");
    let obj = dir.join("p.o");
    let run = |src: &str, keep_obj: bool| {
        let mut s = Session::new(Options { jobs: 1, keep_obj, ..Default::default() });
        s.load_cache(&cp);
        let rep = s.build(src, &out).unwrap();
        s.save_cache(&cp).unwrap();
        rep.linked
    };
    let src = program(31);
    assert!(run(&src, false));
    assert!(!obj.exists(), "the object stays after linking");
    assert!(!run(&src, false), "an unchanged object is linked again");
    // a changed fn: a new object, linked
    assert!(run(&program(37), false));
    assert!(!run(&program(37), false));
    // the output replaced since the last link: linked again
    std::fs::remove_file(&out).unwrap();
    std::fs::write(&out, b"not the program").unwrap();
    assert!(run(&program(37), false));
    assert!(!std::process::Command::new(&out).output().unwrap().stdout.is_empty());
    // --keep-obj keeps it, also when the link is skipped; without it, a kept one goes
    assert!(!run(&program(37), true));
    assert!(obj.exists());
    assert!(!run(&program(37), false));
    assert!(!obj.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A constant's cast through a type alias: changing the alias changes the constant, and the function that uses
/// it is compiled again (its body and the constant's text are the same)
#[test]
fn alias_in_a_constant_invalidates() {
    let dir = std::env::temp_dir().join(format!("d2cache_alias_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("p");
    let cp = dir.join("p.cache");
    let run = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Default::default() });
        s.load_cache(&cp);
        s.build(src, &out).unwrap();
        s.save_cache(&cp).unwrap();
        String::from_utf8(std::process::Command::new(&out).output().unwrap().stdout).unwrap()
    };
    let src = |lane: &str| {
        format!(
            "type Lane = {lane};\nconst INDEX: usize = (((257u32 as Lane) as u32) / 256) as usize;\nfn pick() -> u32 {{ let t = [10u32, 11, 12]; t[INDEX] }}\nfn main() {{ println!(\"{{}}\", pick()); }}\n"
        )
    };
    assert_eq!(run(&src("u8")), "10\n");
    assert_eq!(run(&src("u16")), "11\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reference_impl_signature_invalidates_callers() {
    let dir = std::env::temp_dir().join(format!("d2cache_ref_impl_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = |arg: &str, value: &str| format!(r#"
trait Raise<R> {{ fn raise(self, r: R) -> u32; }}
impl<'a> Raise<{arg}> for &'a u32 {{
    fn raise(self, r: {arg}) -> u32 {{ *self + {value} }}
}}
fn main() {{
    let x = 5u32;
    println!("{{}}", (&x).raise(Default::default()));
}}
"#);
    for opt in [false, true] {
        let out = dir.join(if opt { "release" } else { "debug" });
        let cache = out.with_extension("cache");
        let run = |src: String| {
            let mut session = Session::new(Options { opt, jobs: 1, edition: 2021, ..Default::default() });
            session.load_cache(&cache);
            session.build(&src, &out).unwrap();
            session.save_cache(&cache).unwrap();
            let output = std::process::Command::new(&out).output().unwrap();
            assert!(output.status.success(), "{output:?}");
            output.stdout
        };
        assert_eq!(run(source("u32", "r + 1000")), b"1005\n");
        assert_eq!(run(source("String", "r.len() as u32 + 3000")), b"3005\n");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn nested_trait_object_default_invalidates() {
    let dir = std::env::temp_dir().join(format!("d2cache_nested_dyn_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("p");
    let cache = dir.join("p.cache");
    let run = |bound: &str| {
        let src = format!("trait Outer<'a,'b,U: {bound} + ?Sized> {{}} trait Inner {{}} fn take<'x,'y>(_: Box<dyn Outer<'x,'y,dyn Inner>>) {{}} pub fn f<'a,'b>(x: Box<dyn Outer<'a,'b,dyn Inner+'a>>) {{ take(x) }} fn main() {{}}");
        let mut session = Session::new(Options { jobs: 1, ..Default::default() });
        session.load_cache(&cache);
        let result = session.build(&src, &out);
        session.save_cache(&cache).unwrap();
        result
    };
    run("'a").unwrap();
    assert!(run("'a").unwrap().fns_hit > 0);
    let error = run("'b").unwrap_err().to_string();
    assert!(error.contains("lifetime may not live long enough"), "{error}");
    run("'a").unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// `s.fmt(f)` of a str takes the fmt trait the program imports (#256): changing `use std::fmt::{self, Debug};` to
/// Display, the fn that calls it the same, compiles it again (its cache key holds the program's fmt imports)
#[test]
fn fmt_import_invalidates() {
    let dir = std::env::temp_dir().join(format!("d2cache_fmt_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("p");
    let cp = dir.join("p.cache");
    let run = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Default::default() });
        s.load_cache(&cp);
        s.build(src, &out).unwrap();
        s.save_cache(&cp).unwrap();
        String::from_utf8(std::process::Command::new(&out).output().unwrap().stdout).unwrap()
    };
    let src = |tr: &str| {
        format!(
            "use std::fmt::{{self, {tr}}};\nfn show(s: &str, f: &mut fmt::Formatter<'_>) -> fmt::Result {{ s.fmt(f) }}\nstruct W;\nimpl fmt::Display for W {{ fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {{ show(\"text\", f) }} }}\nfn main() {{ println!(\"{{}}\", W); }}\n"
        )
    };
    assert_eq!(run(&src("Debug")), "\"text\"\n");
    assert_eq!(run(&src("Display")), "text\n");
    assert_eq!(run(&src("Debug")), "\"text\"\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hoisted_fmt_uses_the_imports_of_the_enclosing_function() {
    let dir = std::env::temp_dir().join(format!("zust_hoisted_fmt_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("p");
    let cache = dir.join("p.cache");
    let source = r#"
mod unrelated {
    use std::fmt::Display;
    pub fn marker<T:Display>(_: T) {}
}
fn main() {
    struct Wrap(&'static str);
    impl std::fmt::Debug for Wrap {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            self.0.fmt(f)
        }
    }
    unrelated::marker(1);
    println!("{:?}", Wrap("inner"));
}
"#;
    for local in [false, true, false] {
        let mut session = Session::new(Options { jobs: 1, ..Default::default() });
        session.load_cache(&cache);
        if local {
            let ambiguous = source.replace("fn main() {", "fn main() { use std::fmt::Display;");
            let error = session.build(&ambiguous, &out).err().expect("both traits in scope");
            assert!(error.contains("E0034"), "{error}");
        } else {
            session.build(source, &out).unwrap();
            let run = std::process::Command::new(&out).output().unwrap();
            assert!(run.status.success());
            assert_eq!(run.stdout, b"\"inner\"\n");
        }
        session.save_cache(&cache).unwrap();
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn closure_body_edits_recompile_inlined_generic_calls() {
    let dir = std::env::temp_dir().join(format!("zust_inline_closure_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("p");
    let cache = dir.join("p.cache");
    let source = r#"
fn init<T: Copy + 'static>(f: impl FnOnce() -> T + 'static) -> T {
    let read: Box<dyn Fn() -> T> = Box::new({
        let value = f();
        move || value
    });
    read()
}

fn main() {
    println!("{}", init(|| VALUE));
}
"#;
    for value in ["0", "7", "7", "12", "0"] {
        let mut session = Session::new(Options { opt: true, jobs: 1, ..Default::default() });
        session.load_cache(&cache);
        session.build(&source.replace("VALUE", value), &out).unwrap();
        session.save_cache(&cache).unwrap();
        let run = std::process::Command::new(&out).output().unwrap();
        assert!(run.status.success());
        assert_eq!(String::from_utf8(run.stdout).unwrap().trim(), value);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn fmt_import_invalidates_an_inlined_helper() {
    let dir = std::env::temp_dir().join(format!("d2cache_inline_fmt_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("p");
    let cache = dir.join("p.cache");
    let source = r#"
mod helper {
    use std::fmt::{self, TRAIT};

    #[inline(always)]
    fn render(f: &mut fmt::Formatter<'_>) -> fmt::Result {
        "text".fmt(f)
    }

    #[inline(always)]
    pub fn show(f: &mut fmt::Formatter<'_>) -> fmt::Result {
        render(f)
    }

    // Both paths inline render and must see the new import on each edit.
    #[inline(always)]
    pub fn echo(f: &mut fmt::Formatter<'_>) -> fmt::Result {
        render(f)
    }
}

mod other {
    use std::fmt::{self, Debug, Display};
    fn format_both(f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Debug::fmt(&"debug", f)?;
        Display::fmt(&"display", f)
    }
}

struct Render;
impl std::fmt::Display for Render {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        helper::show(f)?;
        helper::echo(f)
    }
}
fn main() { println!("{}", Render); }
"#;
    let run = |name: &str| {
        let mut session = Session::new(Options { opt: true, jobs: 4, ..Default::default() });
        session.load_cache(&cache);
        session.build(&source.replace("TRAIT", name), &out).unwrap();
        session.save_cache(&cache).unwrap();
        std::process::Command::new(&out).output().unwrap().stdout
    };
    assert_eq!(run("Debug"), b"\"text\"\"text\"\n");
    assert_eq!(run("Display"), b"texttext\n");
    assert_eq!(run("Debug"), b"\"text\"\"text\"\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn scalar_extension_import_invalidates_cached_calls() {
    let dir = std::env::temp_dir().join(format!("d2cache_scalar_extension_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = r#"
mod choices {
    pub trait Generic { fn flavor(self) -> u8; }
    impl<T> Generic for T { fn flavor(self) -> u8 { 1 } }

    pub trait Concrete { fn flavor(self) -> u8; }
    impl Concrete for u16 { fn flavor(self) -> u8 { 2 } }
}
mod selected {
    use super::choices::TRAIT as _;

    #[inline(always)]
    pub fn result() -> u8 { 5u16.flavor() }
}
fn main() { println!("{}", selected::result()); }
"#;
    for opt in [false, true] {
        let out = dir.join(if opt { "optimized" } else { "debug" });
        let cache = out.with_extension("cache");
        let run = |name: &str| {
            let mut session = Session::new(Options { opt, jobs: 1, ..Default::default() });
            session.load_cache(&cache);
            session.build(&source.replace("TRAIT", name), &out).unwrap();
            session.save_cache(&cache).unwrap();
            std::process::Command::new(&out).output().unwrap().stdout
        };
        assert_eq!(run("Generic"), b"1\n");
        assert_eq!(run("Concrete"), b"2\n");
        assert_eq!(run("Generic"), b"1\n");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Whether a module imports std's trait decides which method a call in it is of, with no other change to the module
#[test]
fn std_trait_import_invalidates_cached_calls() {
    let dir = std::env::temp_dir().join(format!("zust_std_trait_import_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = r#"
mod w {
    pub struct W;
    impl std::ops::Add<i32> for W { type Output = i32; fn add(self, o: i32) -> i32 { o } }
    impl W { pub fn add(&self, o: i32) -> i32 { o + 10 } }
}
mod selected {
    use IMPORT;

    pub fn result() -> i32 { super::w::W.add(1) }
}
fn main() { println!("{}", selected::result()); }
"#;
    for opt in [false, true] {
        let out = dir.join(if opt { "optimized" } else { "debug" });
        let cache = out.with_extension("cache");
        let run = |name: &str| {
            let mut session = Session::new(Options { opt, jobs: 1, ..Default::default() });
            session.load_cache(&cache);
            session.build(&source.replace("IMPORT", name), &out).unwrap();
            session.save_cache(&cache).unwrap();
            std::process::Command::new(&out).output().unwrap().stdout
        };
        assert_eq!(run("std::ops::Add as _"), b"1\n");
        assert_eq!(run("std::ops::Sub as _"), b"11\n");
        assert_eq!(run("std::ops::Add as _"), b"1\n");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hoisted_impl_reuses_moved_scopes_but_not_a_changed_import() {
    let dir = std::env::temp_dir().join(format!("zust_hoisted_trait_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("app");
    let cache = out.with_extension("cache");
    let src = r#"
mod choices {
    pub trait Generic { fn flavor(self) -> u8; }
    impl<T> Generic for T { fn flavor(self) -> u8 { 1 } }
    pub trait Concrete { fn flavor(self) -> u8; }
    impl Concrete for u16 { fn flavor(self) -> u8 { 2 } }
}
fn main() {
    use choices::TRAIT as _;
    struct X;
    impl X {
        fn result() -> u8 { 5u16.flavor() }
    }
    println!("{}", X::result());
}
"#;
    for (name, lines, expected) in [("Generic", 0, "1\n"), ("Generic", 3, "1\n"), ("Concrete", 3, "2\n"), ("Generic", 1, "1\n")] {
        let mut s = Session::new(Options { jobs: 1, ..Default::default() });
        s.load_cache(&cache);
        let source = "\n".repeat(lines) + &src.replace("TRAIT", name);
        let report = s.build(&source, &out).unwrap();
        if lines == 3 && name == "Generic" {
            assert_eq!(report.fns_compiled, 0, "{report:?}");
        }
        s.save_cache(&cache).unwrap();
        let output = std::process::Command::new(&out).output().unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, expected.as_bytes());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn variant_import_invalidates_only_referencing_functions() {
    let dir = std::env::temp_dir().join(format!("d2cache_variant_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("p");
    let cache = dir.join("p.cache");
    let run = |import: &str| {
        let src = format!(r#"
#![allow(bindings_with_variant_name, unreachable_patterns, non_snake_case, unused_variables)]
enum E {{ Acquire, Other }}
struct Acquire {{ n: u8 }}
{import}
fn pick(value: E) -> u8 {{
    match value {{ Acquire => 1, _ => 2 }}
}}
fn unrelated(n: u8) -> u8 {{ n + 10 }}
fn main() {{ println!("{{}}", unrelated(pick(E::Other))); }}
"#);
        let mut session = Session::new(Options { jobs: 1, ..Default::default() });
        session.load_cache(&cache);
        let report = session.build(&src, &out).unwrap();
        session.save_cache(&cache).unwrap();
        let result = std::process::Command::new(&out).output().unwrap();
        assert!(result.status.success());
        (report.fns_compiled, result.stdout)
    };
    assert_eq!(run("").1, b"11\n");
    assert_eq!(run("use E::*;"), (1, b"12\n".to_vec()));
    assert_eq!(run("use E::*;"), (0, b"12\n".to_vec()));
    assert_eq!(run(""), (1, b"11\n".to_vec()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn variant_import_invalidates_constant_users() {
    let dir = std::env::temp_dir().join(format!("d2cache_variant_const_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("p");
    for opt in [false, true] {
        let cache = dir.join(if opt { "opt.cache" } else { "debug.cache" });
        let run = |import: &str| {
            let src = format!(r#"
#![allow(bindings_with_variant_name, unreachable_patterns, non_snake_case, unused_variables)]
enum E {{ Acquire, Other }}
struct Acquire {{ n: u8 }}
{import}
const PICK: u8 = match E::Other {{ Acquire => 1, _ => 2 }};
const INDIRECT: u8 = PICK;
fn direct() -> u8 {{ PICK }}
fn indirect() -> u8 {{ INDIRECT }}
fn main() {{ println!("{{}} {{}}", direct(), indirect()); }}
"#);
            let mut session = Session::new(Options { jobs: 1, opt, ..Default::default() });
            session.load_cache(&cache);
            let report = session.build(&src, &out).unwrap();
            session.save_cache(&cache).unwrap();
            let result = std::process::Command::new(&out).output().unwrap();
            assert!(result.status.success());
            (report.fns_compiled, result.stdout)
        };
        assert_eq!(run("use E::*;").1, b"2 2\n");
        assert_eq!(run("").1, b"1 1\n");
        assert_eq!(run(""), (0, b"1 1\n".to_vec()));
        assert_eq!(run("use E::*;").1, b"2 2\n");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn imported_variant_discriminant_invalidates() {
    let dir = std::env::temp_dir().join(format!("d2cache_variant_discr_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("p");
    let cache = dir.join("p.cache");
    let run = |discr: i64| {
        let src = format!(r#"
enum E {{ Acquire = {discr}, Other }}
struct Acquire {{ n: u8 }}
use E::*;
fn pick() -> isize {{ Acquire as isize }}
fn main() {{ println!("{{}}", pick()); }}
"#);
        let mut session = Session::new(Options { jobs: 1, ..Default::default() });
        session.load_cache(&cache);
        let report = session.build(&src, &out).unwrap();
        session.save_cache(&cache).unwrap();
        let result = std::process::Command::new(&out).output().unwrap();
        assert!(result.status.success());
        (report.fns_compiled, result.stdout)
    };
    assert_eq!(run(1).1, b"1\n");
    assert_eq!(run(9), (1, b"9\n".to_vec()));
    assert_eq!(run(9), (0, b"9\n".to_vec()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// An associated type's value changed, the function that writes the projection the same: it is compiled and checked
/// again (`type Out = u32;` to `u64` changes its size; `&'a u32` to `&'static u32` makes its `let` an error)
#[test]
fn associated_type_invalidates() {
    let dir = std::env::temp_dir().join(format!("d2cache_assoc_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("p");
    let cp = dir.join("p.cache");
    let run = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Default::default() });
        s.load_cache(&cp);
        let r = s.build(src, &out);
        s.save_cache(&cp).unwrap();
        r.map(|_| String::from_utf8(std::process::Command::new(&out).output().unwrap().stdout).unwrap())
    };
    let size = |t: &str| {
        format!(
            "trait Foo {{ type Out; }}\nimpl Foo for () {{ type Out = {t}; }}\nfn f() -> usize {{ let x: <() as Foo>::Out = 3; std::mem::size_of_val(&x) }}\nfn main() {{ println!(\"{{}}\", f()); }}\n"
        )
    };
    assert_eq!(run(&size("u32")).unwrap(), "4\n");
    assert_eq!(run(&size("u64")).unwrap(), "8\n");
    let lt = |t: &str| {
        format!(
            "trait Foo {{ type Out; }}\nimpl<'a> Foo for &'a () {{ type Out = {t}; }}\nfn f<'b>(r: &'b u32) -> u32 {{ let x: <&'b () as Foo>::Out = r; *x }}\nfn main() {{ let v = 3; println!(\"{{}}\", f(&v)); }}\n"
        )
    };
    assert_eq!(run(&lt("&'a u32")).unwrap(), "3\n");
    let e = run(&lt("&'static u32")).unwrap_err().to_string();
    assert!(e.contains("lifetime may not live long enough"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The reference graph refers to names, not to each fn of a name (#188): a change to the signature of one of a
/// name's fns (`S3::area`) compiles again every fn that names it, as before: `uses_area`, which calls `S0::area` and
/// `S1::area` only (the over-approximation by the name's last segment), main, and each `area` (its definition names
/// it). Not `other`
#[test]
fn a_names_signature_change_reaches_its_callers() {
    let program = |ret: &str| {
        let mut s = String::new();
        for i in 0..6 {
            let r = if i == 3 { ret } else { "u64" };
            s.push_str(&format!("struct S{i}(u64);\nimpl S{i} {{\n    fn area(&self) -> {r} {{ (self.0 * {}) as {r} }}\n}}\n", i + 2));
        }
        s.push_str("fn uses_area(x: u64) -> u64 { S0(x).area() + S1(x).area() }\n");
        s.push_str("fn other(x: u64) -> u64 { x.wrapping_mul(3) }\n");
        s.push_str("fn main() {\n    let v = uses_area(2) + other(5) + S3(1).area() as u64;\n    println!(\"{v}\");\n}\n");
        s
    };
    let dir = std::env::temp_dir().join(format!("d2names_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("p");
    let cp = dir.join("p.cache");
    let run = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Default::default() });
        s.load_cache(&cp);
        let rep = s.build(src, &out).unwrap();
        s.save_cache(&cp).unwrap();
        let o = std::process::Command::new(&out).output().unwrap();
        (rep, String::from_utf8_lossy(&o.stdout).into_owned())
    };
    let (_, a) = run(&program("u64"));
    assert_eq!(a, "30\n");
    let (r, b) = run(&program("u64"));
    assert_eq!((r.fns_compiled, b.as_str()), (0, "30\n"), "{r:?}");
    // (the six `area`s, uses_area and main)
    let (r, c) = run(&program("u32"));
    assert_eq!((r.fns_compiled, c.as_str()), (8, "30\n"), "{r:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A promoted constant that holds fn pointers, the address of a static and a trait object (`&VTABLE`) read back from
/// the cache: what the data points to is in the blob (the fns, the static by its name, the vtable by its index), so
/// a build that compiles only another fn gives the same program
#[test]
fn promoted_data_pointers_come_back_from_the_cache() {
    let dir = std::env::temp_dir().join(format!("d2cache_datasyms_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("p");
    let cp = dir.join("p.cache");
    let run = |src: &str| {
        let mut s = Session::new(Options { jobs: 1, ..Default::default() });
        s.load_cache(&cp);
        let rep = s.build(src, &out).unwrap();
        s.save_cache(&cp).unwrap();
        (rep, String::from_utf8(std::process::Command::new(&out).output().unwrap().stdout).unwrap())
    };
    let src = |k: u32| {
        format!(
            "use std::fmt::Debug;\nstatic LIMIT: u32 = 9;\n\
             struct Vt {{ add: fn(u32, u32) -> u32, name: &'static str, neg: fn(i64) -> i64, limit: &'static u32, show: &'static dyn Debug }}\n\
             fn add(a: u32, b: u32) -> u32 {{ a + b }}\nfn neg(a: i64) -> i64 {{ -a }}\n\
             const VT: Vt = Vt {{ add, name: \"ops\", neg, limit: &LIMIT, show: &(1u8, 'c') }};\n\
             fn table() -> &'static Vt {{ &VT }}\n\
             fn local() -> &'static Vt {{ &Vt {{ add, name: \"own\", neg, limit: &7, show: &\"text\" }} }}\n\
             fn noise() -> u32 {{ {k} }}\n\
             fn main() {{ let (t, l) = (table(), local()); println!(\"{{}} {{}} {{}} {{}} {{:?}} {{}} {{}} {{}} {{}} {{:?}}\", t.name, (t.add)(noise(), 2), (t.neg)(5), t.limit, t.show, l.name, (l.add)(1, 2), (l.neg)(-7), l.limit, l.show); }}\n"
        )
    };
    let (_, a) = run(&src(40));
    assert_eq!(a, "ops 42 -5 9 (1, 'c') own 3 7 7 \"text\"\n");
    let (r, b) = run(&src(41));
    assert_eq!(r.fns_compiled, 1, "{r:?}");
    assert_eq!(b, "ops 43 -5 9 (1, 'c') own 3 7 7 \"text\"\n");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A field renamed leaves the layout's part of the keys as it was (SrcItem::shape): only the fns that name the field
/// are compiled again. A field moved where the types keep their order (the same shape) compiles again the fns that
/// name the fields that moved, and a field renamed that a fn still names is its error, the fn's check not reused
#[test]
fn field_renamed_or_moved_invalidates_its_namers() {
    let dir = std::env::temp_dir().join(format!("d2cache_fields_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("p");
    let cache = dir.join("p.cache");
    let run = |def: &str, make: &str| {
        let src = format!(r#"
{def}
fn first(t: &T) -> u32 {{ t.a }}
fn second(t: &T) -> u32 {{ t.b }}
fn total(t: &T) -> u32 {{ first(t) * 10 + second(t) }}
fn other(n: u32) -> u32 {{ n + 1 }}
fn make() -> T {{ {make} }}
fn main() {{ let t = make(); println!("{{}} {{}} {{}}", total(&t), other(3), t.a + t.b); }}
"#);
        let mut session = Session::new(Options { jobs: 1, ..Default::default() });
        session.load_cache(&cache);
        let report = session.build(&src, &out);
        session.save_cache(&cache).unwrap();
        report.map(|r| {
            let result = std::process::Command::new(&out).output().unwrap();
            assert!(result.status.success());
            (r.fns_compiled, String::from_utf8(result.stdout).unwrap())
        })
    };
    let (n, o) = run("struct T { a: u32, b: u32, x1: u32 }", "T { a: 1, b: 2, x1: 0 }").unwrap();
    assert!(n > 4, "{n}");
    assert_eq!(o, "12 4 3\n");
    // (renamed: make only)
    assert_eq!(run("struct T { a: u32, b: u32, x2: u32 }", "T { a: 1, b: 2, x2: 0 }").unwrap(), (1, "12 4 3\n".into()));
    // (a and b swapped: their readers, main and make, and the same output)
    let (n, o) = run("struct T { b: u32, a: u32, x2: u32 }", "T { a: 1, b: 2, x2: 0 }").unwrap();
    assert_eq!(o, "12 4 3\n");
    assert!((3..=4).contains(&n), "{n}");
    // (b renamed while `second` reads it)
    let e = run("struct T { c: u32, a: u32, x2: u32 }", "T { a: 1, c: 2, x2: 0 }").unwrap_err();
    assert!(e.contains("b"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two variants swapped (the same shape): the fns that name them are compiled again, with their discriminants
#[test]
fn variants_swapped_invalidate_their_namers() {
    let dir = std::env::temp_dir().join(format!("d2cache_variants_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("p");
    let cache = dir.join("p.cache");
    let run = |def: &str| {
        let src = format!(r#"
#![allow(dead_code)]
{def}
fn is_p(e: &E) -> bool {{ matches!(e, E::P) }}
fn q(e: &E) -> u32 {{ if let E::Q {{ n }} = e {{ *n }} else {{ 0 }} }}
fn tag(e: E) -> u32 {{ (std::mem::discriminant(&e) == std::mem::discriminant(&E::R)) as u32 }}
fn main() {{ println!("{{}} {{}} {{}}", is_p(&E::P), q(&E::Q {{ n: 5 }}), tag(E::R)); }}
"#);
        let mut session = Session::new(Options { jobs: 1, ..Default::default() });
        session.load_cache(&cache);
        let report = session.build(&src, &out).unwrap();
        session.save_cache(&cache).unwrap();
        let result = std::process::Command::new(&out).output().unwrap();
        assert!(result.status.success());
        (report.fns_compiled, String::from_utf8(result.stdout).unwrap())
    };
    assert_eq!(run("enum E { P, R, Q { n: u32 } }").1, "true 5 1\n");
    let (n, o) = run("enum E { R, P, Q { n: u32 } }");
    assert_eq!(o, "true 5 1\n");
    assert!(n >= 3, "{n}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A method of an impl for a reference type is named `X::__ref_m` (`impl Raise<u32> for &u32`'s `u32::__ref_raise`),
/// and a call names `m`: the callers' keys hold its signature (#2198). With the impl's header changed, `main`, the
/// same, is compiled again (it called the old impl from the cache: a crash, or with -O the old output); and an edit
/// that makes the call an error is one
#[test]
fn reference_impl_header_invalidates_its_callers() {
    let dir = std::env::temp_dir().join(format!("d2cache_ref_impl_header_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("p");
    let cache = dir.join("p.cache");
    let run = |src: &str, opt: bool, cached: bool| -> Result<String, String> {
        let mut session = Session::new(Options { jobs: 1, opt, no_cache: !cached, ..Default::default() });
        if cached {
            session.load_cache(&cache);
        }
        let built = session.build(src, &out).map_err(|e| e.to_string());
        if cached {
            session.save_cache(&cache).unwrap();
        }
        built?;
        let result = std::process::Command::new(&out).output().unwrap();
        assert!(result.status.success(), "{result:?}");
        Ok(String::from_utf8(result.stdout).unwrap())
    };
    let src = |impls: &[(&str, &str)], call: &str| {
        let mut s = String::from("trait Raise<R> { fn raise(self, r: R) -> u32; }\n");
        for (ty, body) in impls {
            s.push_str(&format!("impl<'a> Raise<{ty}> for &'a u32 {{ fn raise(self, r: {ty}) -> u32 {{ *self + {body} }} }}\n"));
        }
        s.push_str(&format!("fn main() {{ let x = 5u32; println!(\"{{}}\", {call}); }}\n"));
        s
    };
    let by_default = "(&x).raise(Default::default())";
    let p1 = src(&[("u32", "r + 1000")], by_default);
    let p3 = src(&[("String", "r.len() as u32 + 3000")], by_default);
    for opt in [false, true] {
        let _ = std::fs::remove_file(&cache);
        assert_eq!(run(&p1, opt, true).unwrap(), "1005\n");
        assert_eq!(run(&p3, opt, true).unwrap(), "3005\n");
        assert_eq!(run(&p1, opt, true).unwrap(), "1005\n");
    }
    // (rustc: E0308, `3u16` for the impl's `u8`)
    assert_eq!(run(&src(&[("u16", "r as u32 + 1000")], "(&x).raise(3u16)"), false, true).unwrap(), "1008\n");
    let error = run(&src(&[("u8", "r as u32 + 1000")], "(&x).raise(3u16)"), false, true).unwrap_err();
    assert!(error.contains("mismatched types"), "{error}");
    // (two impls the other way round: what a build without the cache makes of the program, whatever that is)
    let call = "<&u32 as Raise<u16>>::raise(&x, 3u16)";
    let (a, b) = (("u8", "r as u32"), ("u16", "r as u32 + 1000"));
    assert_eq!(run(&src(&[b, a], call), false, true).unwrap(), "1008\n");
    let ab = src(&[a, b], call);
    assert_eq!(run(&ab, false, true), run(&ab, false, false));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn generic_body_cache_keeps_distinct_instantiations() {
    let dir = std::env::temp_dir().join(format!("generic_body_keys_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("p");
    let cache = dir.join("p.cache");
    let build = |extra: u32, expected: &[u8]| {
        let src = format!(r#"
            fn size<T>() -> usize {{ std::mem::size_of::<T>() + {extra} }}
            fn main() {{ println!("{{}} {{}} {{}}", size::<u8>(), size::<u64>(), size::<[u8; 3]>()); }}
        "#);
        let mut session = Session::new(Options { jobs: 1, ..Default::default() });
        session.load_cache(&cache);
        let result = session.build(&src, &out).unwrap();
        session.save_cache(&cache).unwrap();
        let run = std::process::Command::new(&out).output().unwrap();
        assert!(run.status.success());
        assert_eq!(run.stdout, expected);
        result
    };
    build(0, b"1 8 3\n");
    assert_eq!(build(0, b"1 8 3\n").fns_compiled, 0);
    assert!(build(1, b"2 9 4\n").fns_compiled >= 3);
    assert_eq!(build(1, b"2 9 4\n").fns_compiled, 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn write_cache_observes_lexical_trait_imports() {
    let src = |import: &str, name: &str| format!(r#"
        {import}
        fn render() {{ let mut s = String::new(); let _ = {name}!(s, "hi"); }}
        fn main() {{ render(); }}
    "#);
    let mut s = Session::new(Options { jobs: 1, edition: 2021, ..Default::default() });
    for name in ["write", "write /* gap */ ", "writeln // gap\n"] {
        let valid = src("use std::fmt::Write;", name);
        assert!(s.check(&valid).is_empty());
        assert!(s.check(&valid).is_empty());
        for wrong in ["use std::io::Write;", "mod other { use std::fmt::Write; }", ""] {
            let ds = s.check(&src(wrong, name));
            assert!(ds.iter().any(|d| d.msg.contains("write_fmt") || d.msg.contains("cannot write")), "{name} {wrong}: {ds:?}");
            assert!(s.check(&valid).is_empty());
        }
    }
}

#[test]
fn indexed_references_agree_with_direct_lookup() {
    let src = r#"
        struct Counter { n: usize }
        type Alias = Counter;
        impl Counter {
            const LIMIT: usize = 3;
            fn count(&self) -> usize { self.n }
        }
        const LIMIT: usize = 5;
        fn count(c: Alias) -> usize {
            let mut result = c.count();
            for n in 0..Counter::LIMIT { result += n; }
            result + LIMIT
        }
        fn main() { let _ = count(Counter { n: 2 }); }
    "#;
    let a = Session::new(Options { jobs: 1, ..Default::default() }).analyze(src).unwrap();
    let index = a.prog.ref_index();
    for item in &a.items {
        assert_eq!(index.lookup(&a.src, item), a.prog.refs_in(&a.src, item, None), "line {}", item.line);
    }
}

#[test]
fn projected_impl_tracks_the_associated_type_across_cache_hits() {
    let dir = std::env::temp_dir().join(format!("zust_projection_cache_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let cache = dir.join("p.cache");
    let src = "trait Project { type Output; }
        struct S;
        impl Project for S { type Output = i32; }
        trait Value { fn value(self) -> i32; }
        impl Value for <S as Project>::Output { fn value(self) -> i32 { self } }
        fn main() { assert_eq!(Value::value(42i32), 42); }";
    for (output, ok) in [("i32", true), ("i32", true), ("u32", false), ("i32", true)] {
        let mut session = Session::new(Options { jobs: 1, ..Default::default() });
        session.load_cache(&cache);
        let source = src.replace("Output = i32", &format!("Output = {output}"));
        let result = session.build(&source, &dir.join("p"));
        session.save_cache(&cache).unwrap();
        if ok {
            result.unwrap();
        } else {
            assert!(result.is_err(), "using the old implementation of Value for i32");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_new_catch_boundary_in_a_caller_rebuilds_drop_sites() {
    let dir = std::env::temp_dir().join(format!("d2cache_unwind_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = r#"
struct Guard;
impl Drop for Guard {
    fn drop(&mut self) { println!("dropped"); }
}
fn callee(fail: bool) {
    let _guard = Guard;
    if fail { panic!("boom"); }
}
fn main() { BODY }
"#;
    for opt in [false, true] {
        let out = dir.join(if opt { "optimized" } else { "debug" });
        let cache = out.with_extension("cache");
        let run = |body: &str| {
            let mut session = Session::new(Options { opt, jobs: 1, ..Default::default() });
            session.load_cache(&cache);
            session.build(&source.replace("BODY", body), &out).unwrap();
            session.save_cache(&cache).unwrap();
            let result = std::process::Command::new(&out).output().unwrap();
            assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
            assert_eq!(result.stdout, b"dropped\n");
        };
        let catch = "assert!(std::panic::catch_unwind(|| callee(true)).is_err());";
        run("callee(false);");
        run(catch);
        run(catch);
        run("callee(false);");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn type_name_uses_the_crate_and_formats_only_declared_const_arguments_as_values() {
    let dir = std::env::temp_dir().join(format!("d2cache_type_name_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = r#"
#![crate_name = "ROOT"]
struct Tag<T, const N: usize>(T);
fn main() {
    println!("{}", std::any::type_name::<Tag<[(); 3], 7>>());
}
"#;
    let out = dir.join("names");
    let cache = dir.join("names.cache");
    for root in ["one", "two", "two"] {
        let mut session = Session::new(Options::default());
        session.load_cache(&cache);
        session.build(&source.replace("ROOT", root), &out).unwrap();
        session.save_cache(&cache).unwrap();
        let result = std::process::Command::new(&out).output().unwrap();
        assert!(result.status.success());
        assert_eq!(result.stdout, format!("{root}::Tag<[(); 3], 7>\n").as_bytes());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn new_marker_impl_makes_the_cached_handler_ambiguous() {
    let dir = std::env::temp_dir().join(format!("handler_cache_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("handler");
    let cache = dir.join("handler.cache");
    let source = include_str!("acg/async_handler_default.rs");
    let options = || Options { jobs: 1, edition: 2021, ..Default::default() };
    let mut initial = Session::new(options());
    initial.build(source, &out).unwrap();
    initial.save_cache(&cache).unwrap();

    let changed = format!("{source}\nimpl<T, S> FromParts<S> for Json<T> {{}}\n");
    let mut warm = Session::new(options());
    warm.load_cache(&cache);
    let fresh = Session::new(options()).build(&changed, &out).unwrap_err();
    assert!(fresh.contains("cannot infer type parameter `T`"), "{fresh}");
    assert_eq!(warm.build(&changed, &out).unwrap_err(), fresh);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn changed_unused_allocation_scope_rechecks_box_calls() {
    let dir = std::env::temp_dir().join(format!("allocation_scope_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let output = dir.join("app");
    let cache = dir.join("app.cache");
    let source = r#"
struct Data(i32);
impl Data { fn value(&self) -> i32 { self.0 } }
#[allow(unused_allocation)]
fn main() { let _ = Box::new(Data(42)).value(); }
"#;
    let mut first = Session::new(Options::default());
    first.build(source, &output).unwrap();
    first.save_cache(&cache).unwrap();
    let mut next = Session::new(Options::default());
    next.load_cache(&cache);
    let error = next.build(&source.replace("allow(", "deny("), &output).unwrap_err();
    assert!(error.contains("unnecessary allocation"), "{error}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn moving_allocation_lint_keeps_unrelated_constructors() {
    let dir = std::env::temp_dir().join(format!("other_constructors_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let output = dir.join("app");
    let cache = dir.join("saved.cache");
    let src = r#"
fn values() -> Vec<u32> { Vec::new() }
fn main() { let _ = values(); }
#[deny(unused_allocation)]
fn other() {}
"#;
    let mut first = Session::new(Options::default());
    first.load_cache(&cache);
    first.build(src, &output).unwrap();
    first.save_cache(&cache).unwrap();
    let mut next = Session::new(Options::default());
    next.load_cache(&cache);
    let report = next.build(&src.replace("#[deny(", "// documentation\n#[deny("), &output).unwrap();
    assert_eq!(report.fns_compiled, 0, "{report:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// A call's own body is unchanged where the block of the trait it calls through closes before it: the fn is checked
/// again (E0599), and where only lines are added before the block, or in it, the build is as the first
#[test]
fn a_moved_block_of_a_trait_checks_its_calls_again() {
    let dir = std::env::temp_dir().join(format!("moved_block_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("app");
    let cache = dir.join("app.cache");
    let source = r#"
fn one() -> u8 {
    {
        trait T { fn t(&self) -> u8; }
        impl T for u8 { fn t(&self) -> u8 { *self + 1 } }
        let n = 1u8.t();
        n
    }
}
fn two() -> u8 {
    trait T { fn t(&self) -> u8; }
    impl T for u8 { fn t(&self) -> u8 { *self + 10 } }
    1u8.t()
}
fn main() { print!("{} {}", one(), two()); }
"#;
    let build = |source: &str| {
        let mut session = Session::new(Options::default());
        session.load_cache(&cache);
        let result = session.build(source, &out);
        if result.is_ok() {
            session.save_cache(&cache).unwrap();
        }
        result.map(|_| String::from_utf8(std::process::Command::new(&out).output().unwrap().stdout).unwrap())
    };
    assert_eq!(build(source).unwrap(), "2 11");
    let lines = source.replace("fn one() -> u8 {\n", "fn one() -> u8 {\n    // a line\n").replace("        let n", "\n\n        let n");
    assert_eq!(build(&lines).unwrap(), "2 11");
    let closed = source.replace("        let n = 1u8.t();\n        n\n    }\n", "    }\n    let n = 1u8.t();\n    n\n");
    assert_ne!(closed, source);
    let fresh = Session::new(Options::default()).build(&closed, &out).unwrap_err();
    assert!(fresh.contains("no method `t` on type `u8`"), "{fresh}");
    assert_eq!(build(&closed).unwrap_err(), fresh);
    assert_eq!(build(source).unwrap(), "2 11");
    std::fs::remove_dir_all(dir).unwrap();
}

/// A call's own body is unchanged where an impl for a reference to its receiver's type is added: the method is that
/// impl's now, `&String`'s before `&str`'s, and the first again once the impl is gone
#[test]
fn an_added_impl_for_a_reference_checks_its_calls_again() {
    let dir = std::env::temp_dir().join(format!("reference_impl_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("app");
    let cache = dir.join("app.cache");
    let source = r#"
trait T { fn t(self) -> u8; }
impl T for &str { fn t(self) -> u8 { 1 } }
fn call(s: String) -> u8 { s.t() }
fn main() { print!("{}", call(String::from("a"))); }
"#;
    let build = |source: &str| {
        let mut session = Session::new(Options::default());
        session.load_cache(&cache);
        session.build(source, &out).unwrap();
        session.save_cache(&cache).unwrap();
        String::from_utf8(std::process::Command::new(&out).output().unwrap().stdout).unwrap()
    };
    assert_eq!(build(source), "1");
    let added = format!("{source}impl T for &String {{ fn t(self) -> u8 {{ 2 }} }}\n");
    assert_eq!(build(&added), "2");
    assert_eq!(build(source), "1");
    std::fs::remove_dir_all(dir).unwrap();
}
