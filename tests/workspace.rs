//! Builds a multi-crate, multi-file workspace (tests/workspace) with `Session::build_workspace`, and checks whether
//! the output, exit code and panic messages (locations across crates and files) are the same as those of the one built with rustc (rlib + link).
//! Also, whether changing only a fn body in a crate that others depend on recompiles only that crate
#![cfg(feature = "acg")]

use std::path::{Path, PathBuf};
use std::process::Command;

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let p = e.path();
        let q = to.join(e.file_name());
        if p.is_dir() {
            copy_dir(&p, &q);
        } else {
            std::fs::copy(&p, &q).unwrap();
        }
    }
}

fn run(exe: &Path, dir: &Path, n: usize) -> (String, String, Option<i32>) {
    let o = Command::new(exe).args(std::iter::repeat("x").take(n)).current_dir(dir).env_remove("RUST_BACKTRACE").output().unwrap();
    // (newer rustc prints the thread ID: `thread 'main' (1234) panicked`)
    let mut err = String::from_utf8_lossy(&o.stderr).into_owned();
    if let Some(i) = err.find("thread 'main' (") {
        if let Some(j) = err[i..].find(") ") {
            err.replace_range(i + 13..i + j + 1, "");
        }
    }
    (String::from_utf8_lossy(&o.stdout).into_owned(), err, o.status.code())
}

#[test]
fn constructor_addresses_are_local_to_each_workspace_library() {
    let dir = std::env::temp_dir().join(format!("zust_ctor_workspace_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("workspace"), "lib a a.rs\nlib b b.rs\nbin app app.rs a b\n").unwrap();
    let src = r#"pub struct Pair(pub u32);
pub fn call(n: u32) -> u32 {
    let f: fn(u32) -> Pair = Pair;
    let p = Pair as *const ();
    assert!(f as *const () == p);
    f(n).0
}
"#;
    for file in ["a.rs", "b.rs"] { std::fs::write(dir.join(file), src).unwrap(); }
    std::fs::write(dir.join("app.rs"), r#"fn main() { println!("{} {}", a::call(7), b::call(9)); }"#).unwrap();
    for _ in 0..2 {
        let output = Command::new(env!("CARGO_BIN_EXE_zustc"))
            .args(["build", "workspace", "-o", "target"]).current_dir(&dir).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(run(&dir.join("target/app"), &dir, 0), ("7 9\n".to_owned(), String::new(), Some(0)));
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_dependency_crate_name_does_not_rename_local_types() {
    let dir = std::env::temp_dir().join(format!("zust_type_name_workspace_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("workspace"), "lib other dep.rs\nbin app app.rs other\n").unwrap();
    std::fs::write(dir.join("dep.rs"), "#![crate_name=\"other\"]\npub fn number() -> u32 { 5 }\n").unwrap();
    for (attr, name) in [("", "app"), ("#![crate_name=\"renamed\"]", "renamed"), ("", "app")] {
        let src = format!("{attr}\nstruct Flag;\nfn main() {{ println!(\"{{}} {{}}\", other::number(), std::any::type_name::<Flag>()); }}\n");
        std::fs::write(dir.join("app.rs"), src).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_zustc"))
            .args(["build", "workspace", "-o", "target"]).current_dir(&dir).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(run(&dir.join("target/app"), &dir, 0), (format!("5 {name}::Flag\n"), String::new(), Some(0)));
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn adding_a_line_before_another_file_preserves_the_files_line_numbers() {
    let dir = std::env::temp_dir().join(format!("zustc_splice_lines_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("workspace"), "bin app app.rs\n").unwrap();
    std::fs::write(dir.join("helper.rs"), "\npub fn here() -> u32 { line!() }\n").unwrap();
    std::fs::write(dir.join("more.rs"), "pub fn add() -> u32 { 1 }\n").unwrap();
    for tail in ["", "fn local() -> u32 { line!() }\n", "include!(\"more.rs\");\nfn local() -> u32 { line!() }\n"] {
        for (count, added) in [(0, false), (1, true), (2, true), (1, false)] {
            let insert = "    let _ = 7u32;\n".repeat(count);
            let value = if tail.is_empty() { "value" } else { "local()" };
            let source = format!("fn main() {{\n{insert}    let value = helper::here();\n    println!(\"{{}} {{}}\", value, {value});\n}}\nmod helper;\n{tail}");
            std::fs::write(dir.join("app.rs"), &source).unwrap();
            let output = Command::new(env!("CARGO_BIN_EXE_zustc"))
                .args(["build", "workspace", "-o", "target"]).current_dir(&dir)
                .env("ZUSTC_SPLICE_VERIFY", "1").env("ZUSTC_SPLICE_LOG", "1")
                .env_remove("ZUSTC_NO_SPLICE").output().unwrap();
            let log = String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success(), "{log}");
            let spliced = log.lines().any(|l| l.starts_with("splice app:") && l.ends_with("spliced true"));
            assert_eq!(spliced, tail.is_empty() && added, "{log}");
            let line = source.split_once("line!()").map_or(2, |(before, _)| before.lines().count());
            assert_eq!(run(&dir.join("target/app"), &dir, 0), (format!("2 {line}\n"), String::new(), Some(0)));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn generic_formatter_uses_its_defining_crates_imports() {
    use zustc::session::{Options, Session, read_workspace};
    let dir = std::env::temp_dir().join(format!("zustc_fmt_scopes_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("fmtdep.rs"), r#"
use std::fmt;
pub struct Flag<T>(pub bool, pub T);
impl<T> Flag<T> {
    fn value(&self) -> bool { self.0 }
}
impl<T> fmt::Display for Flag<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.value().fmt(f)
    }
}
"#).unwrap();
    std::fs::write(dir.join("ext.rs"), r#"
pub trait Fragment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result;
}
impl Fragment for bool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("extension")
    }
}
"#).unwrap();
    // Neither import extends into the formatter instantiated by this crate.
    std::fs::write(dir.join("app.rs"), r#"
use std::fmt::Debug;
use ext::Fragment;
fn main() { println!("{}", fmtdep::Flag(true, 0)); }
"#).unwrap();
    let spec = dir.join("workspace.txt");
    std::fs::write(&spec, "lib fmtdep fmtdep.rs\nlib ext ext.rs\nbin app app.rs fmtdep ext\n").unwrap();
    let crates = read_workspace(&spec).unwrap();
    let mut session = Session::new(Options { no_cache: true, ..Options::default() });
    session.build_workspace(&crates, &dir.join("target")).unwrap();
    assert_eq!(run(&dir.join("target/app"), &dir, 0), ("true\n".into(), String::new(), Some(0)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn field_check_records_require_complete_renames_and_prior_success() {
    use zustc::session::{Options, Session, read_workspace};
    let dir = std::env::temp_dir().join(format!("zustc_field_changes_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ws = dir.join("workspace.txt");
    let out = dir.join("target");
    let file = dir.join("app.rs");
    std::fs::write(&ws, "bin app app.rs\n").unwrap();
    let crates = read_workspace(&ws).unwrap();
    let check = |declaration: &str, init: &str, value: &str, tail: &str, fresh: bool| {
        let mut session = Session::new(Options { no_cache: fresh, edition: 2021, ..Options::default() });
        std::fs::write(&file, format!("pub struct Event {{ pub {declaration}: u32, pub tail: bool }}\nfn main() {{ let x = Event {{ {init}: {value}, tail: false }}; {tail} }}\n")).unwrap();
        session.check_workspace(&crates, &out, vec![]).unwrap().into_iter().flat_map(|x| x.errors).collect::<Vec<_>>()
    };
    let record = out.join("app.check-fields");
    let bad = |decl, init, value, tail| {
        let expected = check(decl, init, value, tail, true);
        assert!(!expected.is_empty(), "{decl} {init} {value} {tail}");
        assert_eq!(check(decl, init, value, tail, false), expected);
    };
    bad("balance","balance","false","");
    assert!(!record.exists());
    assert!(check("balance","balance","3","",false).is_empty());
    let data = std::fs::read(&record).unwrap();
    assert!(check("credits","credits","3","",false).is_empty());
    bad("credits","balance","3","");
    bad("balance","credits","3","");
    bad("credits","credits","false","");
    bad("credits","credits","3","let _: bool = x.credits;");
    std::fs::write(&record, &data[..data.len()-1]).unwrap();
    assert!(check("amounts","amounts","3","",false).is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn reexported_attributes_and_tools_cannot_be_invoked_through_an_import() {
    use zustc::session::{Options, Session, read_workspace};
    let dir = std::env::temp_dir().join(format!("zustc_attr_reexports_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ws = dir.join("workspace.txt");
    std::fs::write(&ws, "lib defs defs.rs\nbin app app.rs defs\n").unwrap();
    std::fs::write(dir.join("defs.rs"), "pub use ignore as attr;\npub use rustfmt as tool;\npub type Byte = u8;\n").unwrap();
    let crates = read_workspace(&ws).unwrap();
    let mut session = Session::new(Options { edition: 2021, ..Options::default() });
    for (input, kind) in [("#[attr]", "built-in attribute"), ("#[tool::skip]", "tool module"), ("", "")] {
        std::fs::write(dir.join("app.rs"), format!("use defs::*;\n{input}\nfn main() {{ let _: Byte = 1; }}\n")).unwrap();
        let checks = session.check_workspace(&crates, &dir.join("target"), vec![]).unwrap();
        if kind.is_empty() {
            assert!(checks.iter().all(|c| c.errors.is_empty()), "{checks:?}");
        } else {
            let message = format!("app.rs:2:3: cannot use a {kind} through an import");
            assert!(checks[1].errors.iter().any(|e| e.contains(&message)), "{checks:?}");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn reexported_builtin_macros_in_static_data() {
    use zustc::session::{Options, Session, read_workspace};

    let dir = std::env::temp_dir().join(format!("zustc_builtin_reexports_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let workspace = dir.join("workspace.txt");
    std::fs::write(&workspace, "lib location_defs helper.rs\nbin app app.rs location_defs\n").unwrap();
    std::fs::write(dir.join("helper.rs"), r#"
pub mod location {
    pub use core::{file, line as source_line, module_path, concat as join_text, stringify as describe_text};
}

#[macro_export]
macro_rules! describe {
    () => { ($crate::location::file!(), $crate::location::source_line!(), $crate::location::module_path!()) };
}

#[macro_export]
macro_rules! describe_text {
    () => { $crate::location::join_text!("call ", $crate::location::describe_text!(unexpanded!()), ":", 31u32) };
}
"#).unwrap();
    std::fs::write(dir.join("app.rs"), "mod inner;\nfn main() { inner::print(); }\n").unwrap();
    std::fs::write(dir.join("inner.rs"), r#"
static LOCATION: (&str, u32, &str) = location_defs::describe!();
const LABEL: &str = location_defs::describe_text!();
static SIZE: usize = LABEL.len();
static LABEL_BYTES: &[u8] = LABEL.as_bytes();
pub fn print() {
    println!("{} {} {}", LOCATION.0, LOCATION.1, LOCATION.2);
    println!("{} {} {}", LABEL, SIZE, LABEL_BYTES[0]);
}
"#).unwrap();

    let rustc_lib = Command::new("rustc").current_dir(&dir)
        .args(["--edition=2021", "--crate-name", "location_defs", "--crate-type=rlib", "helper.rs"])
        .status().unwrap();
    assert!(rustc_lib.success());
    let rustc_app = Command::new("rustc").current_dir(&dir)
        .args(["--edition=2021", "--extern", "location_defs=liblocation_defs.rlib", "app.rs", "-o", "app-rustc"])
        .status().unwrap();
    assert!(rustc_app.success());

    let crates = read_workspace(&workspace).unwrap();
    let target = dir.join("target");
    let mut session = Session::new(Options { no_cache: true, ..Options::default() });
    session.build_workspace(&crates, &target).unwrap();
    assert_eq!(run(&target.join("app"), &dir, 0), run(&dir.join("app-rustc"), &dir, 0));
    std::fs::remove_dir_all(dir).unwrap();
}

/// `cap-lints=allow` (zago: a registry or git dependency, as cargo's `--cap-lints allow`): the lints the crate denies or
/// forbids fail nothing, in a cfg_attr too, and a level a dependency's macro writes in it (`#[$level(..)]`); the same
/// crate without it fails on them. Only lint attributes are capped: another attribute's input a macro matches
/// (`#[policy(deny(rule))]`) is kept, as are comments and strings
#[test]
fn capped_crate_lints_fail_no_build() {
    use zustc::session::{Options, Session, read_workspace};

    let dir = std::env::temp_dir().join(format!("zustc_cap_lints_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let workspace = dir.join("workspace.txt");
    std::fs::write(dir.join("lv.rs"), r#"
#[macro_export]
macro_rules! make {
    ($level:ident) => {
        #[$level(unused_parens)]
        pub fn both(x: bool) -> bool { if (x) { true } else { false } }
    };
}
"#).unwrap();
    std::fs::write(dir.join("dep.rs"), r##"#![/* " */ deny(unused)]
#![cfg_attr(all(), /* " */ forbid(unused_parens))]
//! #![deny(missing_docs)] in a comment, and in a string below, stay as written
pub fn pick(x: u32) -> u32 {
    if (x > 1) { x } else { 0 }
}
pub const TEXT: &str = "#[deny(unused)]";
lv::make!(deny);
macro_rules! policy {
    (#[policy(deny(rule))] $name:ident) => { pub const $name: &str = "deny"; };
    (#[policy($other:ident(rule))] $name:ident) => { pub const $name: &str = "other"; };
}
policy!(#[policy(deny(rule))] POLICY);
"##).unwrap();
    std::fs::write(dir.join("app.rs"), "fn main() { println!(\"{} {} {} {}\", dep::pick(3), dep::TEXT, dep::both(true), dep::POLICY); }\n").unwrap();
    let target = dir.join("target");

    std::fs::write(&workspace, "lib lv lv.rs\nlib dep dep.rs lv\nbin app app.rs dep\n").unwrap();
    let crates = read_workspace(&workspace).unwrap();
    assert!(!crates[1].cap_lints);
    let mut session = Session::new(Options { no_cache: true, ..Options::default() });
    let error = session.build_workspace(&crates, &target).unwrap_err();
    assert!(error.contains("dep.rs:11:5: rule #2 of macro `policy` is never used"), "{error}");

    std::fs::write(&workspace, "lib lv lv.rs\nlib dep dep.rs lv cap-lints=allow\nbin app app.rs dep\n").unwrap();
    let crates = read_workspace(&workspace).unwrap();
    assert!(crates[1].cap_lints && !crates[0].cap_lints && !crates[2].cap_lints);
    let mut session = Session::new(Options { no_cache: true, ..Options::default() });
    let check = session.check_workspace(&crates, &target, vec![]).unwrap();
    assert!(check.iter().all(|crate_check| crate_check.errors.is_empty()), "{check:?}");
    session.build_workspace(&crates, &target).unwrap();
    assert_eq!(run(&target.join("app"), &dir, 0).0, "3 #[deny(unused)] true deny\n");

    // Both libraries now have wholly capped dependency graphs. The
    // same session must still enforce the application's own lint level.
    let mut crates = crates;
    crates[0].cap_lints = true;
    session.build_workspace(&crates, &target).unwrap();
    assert_eq!(run(&target.join("app"), &dir, 0).0, "3 #[deny(unused)] true deny\n");
    std::fs::write(dir.join("app.rs"), "#![deny(unused_parens)]\nfn main() { let x = (1); }\n").unwrap();
    let error = session.build_workspace(&crates, &target).unwrap_err();
    assert!(error.contains("app.rs:2:") && error.contains("unnecessary parentheses around assigned value"), "{error}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// A dependency's macros are expanded in a crate's own text before its analysis: the lints rustc runs on the code as
/// written read what was written. A `ready!`-like macro that writes `match $e` (as futures-core's) is no parenthesized
/// scrutinee (hyper-util under `#![deny(unused)]`), and an import is used where its name is written: a macro's call
/// (`use anyhow::bail;` and `bail!(..)`), a dependency's type that the flattening renames (`use log::Level;`)
#[test]
fn lints_read_the_text_as_written_not_dependency_expansions() {
    use zustc::session::{Options, Session, read_workspace};

    let dir = std::env::temp_dir().join(format!("zustc_lints_as_written_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let workspace = dir.join("workspace.txt");
    std::fs::write(&workspace, "lib mac mac.rs\nlib mid mid.rs mac\nbin app app.rs mac mid\n").unwrap();
    std::fs::write(dir.join("mac.rs"), r#"
#[macro_export]
macro_rules! ready {
    ($e:expr $(,)?) => {
        match $e {
            Some(t) => t,
            None => return None,
        }
    };
}

pub struct Level(pub u8);
"#).unwrap();
    std::fs::write(dir.join("mid.rs"), r#"#![deny(unused)]
//! Uses mac's macro.
use mac::ready;

/// The next value
pub fn next(x: Option<u8>) -> Option<u8> {
    let v = ready!(x.map(|v| v + 1));
    Some(v)
}
"#).unwrap();
    let app = dir.join("app.rs");
    let body = r#"#![deny(unused)]
use mac::{ready, Level};

fn twice(x: Option<u8>) -> Option<u8> {
    let v = ready!(mid::next(x));
    Some(v * 2)
}

fn main() {
    println!("{:?} {:?} {}", twice(Some(1)), twice(None), Level(3).0);
}
"#;
    std::fs::write(&app, body).unwrap();

    for (name, src, args) in [("mac", "mac.rs", vec![]), ("mid", "mid.rs", vec!["--extern", "mac=libmac.rlib"])] {
        let status = Command::new("rustc").current_dir(&dir)
            .args(["--edition=2021", "--crate-name", name, "--crate-type=rlib", src]).args(args)
            .status().unwrap();
        assert!(status.success(), "rustc {src}");
    }
    let status = Command::new("rustc").current_dir(&dir)
        .args(["--edition=2021", "--extern", "mac=libmac.rlib", "--extern", "mid=libmid.rlib", "-L", ".", "app.rs", "-o", "app-rustc"])
        .status().unwrap();
    assert!(status.success(), "rustc app.rs");

    let crates = read_workspace(&workspace).unwrap();
    let target = dir.join("target");
    let mut session = Session::new(Options { no_cache: true, ..Options::default() });
    let check = session.check_workspace(&crates, &target, vec![]).unwrap();
    assert!(check.iter().all(|crate_check| crate_check.errors.is_empty()), "{check:?}");
    session.build_workspace(&crates, &target).unwrap();
    assert_eq!(run(&target.join("app"), &dir, 0), run(&dir.join("app-rustc"), &dir, 0));

    // (what is written unused or in parentheses still is)
    std::fs::write(&app, body.replace("use mac::{ready, Level};", "use mac::{ready, Level};\nuse std::cmp::Ordering;")).unwrap();
    let check = session.check_workspace(&crates, &target, vec![]).unwrap();
    assert!(check[2].errors.iter().any(|error| error.contains("app.rs:3:1: unused import: `std::cmp::Ordering`")), "{check:?}");
    // (an alias is used by its own name: its original name written in another path is not a use of it)
    std::fs::write(&app, body.replace("use mac::{ready, Level};", "use mac::{ready, Level};\nuse mac::Level as NeverUsed;")).unwrap();
    let check = session.check_workspace(&crates, &target, vec![]).unwrap();
    assert!(check[2].errors.iter().any(|error| error.contains("app.rs:3:1: unused import: `mac::Level as NeverUsed`")), "{check:?}");
    std::fs::write(&app, body.replace("Some(v * 2)", "Some((v * 2))")).unwrap();
    let check = session.check_workspace(&crates, &target, vec![]).unwrap();
    assert!(check[2].errors.iter().any(|error| error.contains("app.rs:6:10: unnecessary parentheses around function argument")), "{check:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn dependency_deny_warnings_does_not_deny_consumer_imports() {
    use zustc::session::{Options, Session, read_workspace};

    let dir = std::env::temp_dir().join(format!("zustc_dependency_import_lint_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let workspace = dir.join("workspace.txt");
    let app = dir.join("app.rs");
    let target = dir.join("target");
    std::fs::write(&workspace, "lib helper helper.rs\nbin app app.rs helper\n").unwrap();
    std::fs::write(dir.join("helper.rs"), "#![deny(warnings)]\npub fn answer() -> u32 { 42 }\n").unwrap();
    let body = "use std::cmp::Ordering;\nfn main() { println!(\"{}\", helper::answer()); }\n";
    std::fs::write(&app, body).unwrap();
    let crates = read_workspace(&workspace).unwrap();
    let mut session = Session::new(Options { no_cache: true, ..Options::default() });
    let check = session.check_workspace(&crates, &target, vec![]).unwrap();
    assert!(check.iter().all(|crate_check| crate_check.errors.is_empty()), "{check:?}");
    session.build_workspace(&crates, &target).unwrap();
    assert_eq!((run(&target.join("app"), &dir, 0).0).trim(), "42");

    std::fs::write(&app, format!("#![deny(unused_imports)]\n{body}")).unwrap();
    let check = session.check_workspace(&crates, &target, vec![]).unwrap();
    assert!(check[1].errors.iter().any(|error| error.contains("app.rs:2:1: unused import: `std::cmp::Ordering`")), "{check:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn registry_objects_follow_features_and_keep_editable_dependency_caches() {
    use zustc::session::{read_workspace, Options, Session};
    let dir = std::env::temp_dir().join(format!("zustc_registry_edits_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("target");
    let ws = dir.join("ws.txt");
    std::fs::write(&ws, "lib fixed fixed.rs\nlib local local.rs\nlib bridge bridge.rs local\nbin app app.rs fixed bridge\n").unwrap();
    std::fs::write(dir.join("fixed.rs"), r#"
#[cfg(feature = "extra")]
pub fn value() -> i32 { 10 }
#[cfg(not(feature = "extra"))]
pub fn value() -> i32 { 1 }
"#).unwrap();
    let local = dir.join("local.rs");
    std::fs::write(&local, "pub fn value() -> i32 { 2 }\n").unwrap();
    std::fs::write(dir.join("bridge.rs"), "pub fn pass() -> i32 { local::value() }\n").unwrap();
    std::fs::write(dir.join("app.rs"), "fn main() { println!(\"{}\", fixed::value() + bridge::pass()); }\n").unwrap();
    let mut crates = read_workspace(&ws).unwrap();
    for c in &mut crates {
        c.shared = matches!(c.name.as_str(), "fixed" | "bridge");
        // A lint cap alone does not make a local dependency immutable.
        c.cap_lints = c.name == "local";
    }
    let build = |crates: &[_], expected: &str| {
        let mut session = Session::new(Options { jobs: 1, ..Default::default() });
        let report = session.build_workspace(crates, &target).unwrap();
        assert_eq!(run(&target.join("app"), &dir, 0).0, expected);
        report
    };
    build(&crates, "3\n");
    assert!(target.join("fixed.o").is_file());
    assert!(target.join("fixed.fp").is_file());
    for suffix in ["pspec", "prog", "front-deps", "sum-keys"] {
        assert!(!target.join(format!("fixed.{suffix}")).exists(), "{suffix}");
    }
    assert!(target.join("bridge.pspec").is_file());
    assert!(target.join("local.pspec").is_file());
    let fresh = build(&crates, "3\n");
    assert_eq!(fresh.objects_written, 0);
    assert_eq!(fresh.linked, 0);
    crates[0].features.push("extra".to_owned());
    build(&crates, "12\n");
    std::fs::write(&local, "pub fn value() -> i32 { 7 }\n").unwrap();
    build(&crates, "17\n");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn workspace_matches_rustc_and_rebuilds_incrementally() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy_dir(Path::new("tests/workspace"), &dir);
    let rs: PathBuf = dir.join("target_rustc");
    std::fs::create_dir_all(&rs).unwrap();
    let st = Command::new("bash").arg(dir.join("build_rustc.sh")).arg(&rs).status().unwrap();
    assert!(st.success());
    let crates = zustc::session::read_workspace(&dir.join("workspace.txt")).unwrap();
    let out = dir.join("target");
    let mut s = zustc::session::Session::new(zustc::session::Options::default());
    let r = s.build_workspace(&crates, &out).unwrap();
    assert_eq!(r.linked, 1);
    // (by the number of arguments: 0 = division by 0 inside a dependency crate, 1 = normal, 2 = an index in a file of a bin's module, 3 = unwrap,
    // 4 / 6 = a panic in a dependency's `#[track_caller]` fn / method, at the bin's call)
    for n in [0, 1, 2, 3, 4, 5, 6] {
        let a = run(&out.join("app"), &dir, n);
        let b = run(&rs.join("app"), &dir, n);
        assert_eq!(a, b, "args {n}");
    }
    // Without any change, it does nothing
    let r = s.build_workspace(&crates, &out).unwrap();
    assert_eq!((r.objects_written, r.linked), (0, 0));
    assert!(r.crates.iter().all(|(_, c)| c.fns_compiled == 0 && c.fns_hit == 0));
    // Change only a fn body in util: only util is recompiled (geom / app are not looked at since the interface is the same)
    let lib = dir.join("util/src/lib.rs");
    let t = std::fs::read_to_string(&lib).unwrap().replace("x * 2", "x * 3");
    std::fs::write(&lib, t).unwrap();
    let r = s.build_workspace(&crates, &out).unwrap();
    let compiled: Vec<&str> = r.crates.iter().filter(|(_, c)| c.fns_compiled > 0).map(|(n, _)| n.as_str()).collect();
    assert_eq!(compiled, ["util"]);
    assert_eq!(r.linked, 1);
    let (o, _, _) = run(&out.join("app"), &dir, 1);
    assert!(o.starts_with("(9, -12)"), "{o}");
    // Changing a signature recompiles only its users (geom is not looked at since it does not use calls)
    let t = std::fs::read_to_string(&lib).unwrap().replace("pub fn calls() -> u32 { unsafe { CALLS } }", "pub fn calls() -> u64 { unsafe { CALLS as u64 } }");
    std::fs::write(&lib, t).unwrap();
    let r = s.build_workspace(&crates, &out).unwrap();
    let rebuilt: Vec<&str> = r.crates.iter().filter(|(_, c)| c.fns_compiled + c.fns_hit > 0).map(|(n, _)| n.as_str()).collect();
    assert_eq!(rebuilt, ["util", "app"]);
    let (o, _, _) = run(&out.join("app"), &dir, 1);
    assert!(o.contains("calls 2"), "{o}");
    // Changing only a body: only util
    let t = std::fs::read_to_string(&lib).unwrap().replace("pub fn helper(x: i64) -> i64 { unsafe { CALLS += 1; } x * 3 }", "pub fn helper(x: i64) -> i64 { unsafe { CALLS += 2; } x * 3 }");
    std::fs::write(&lib, t).unwrap();
    let r = s.build_workspace(&crates, &out).unwrap();
    let compiled: Vec<&str> = r.crates.iter().filter(|(_, c)| c.fns_compiled > 0).map(|(n, _)| n.as_str()).collect();
    assert_eq!(compiled, ["util"]);
    let t = std::fs::read_to_string(&lib).unwrap().replace("pub fn helper(x: i64) -> i64 {", "pub fn helper(x: i64) -> i64 { let _ = 0u8;");
    std::fs::write(&lib, t).unwrap();
    let r = s.build_workspace(&crates, &out).unwrap();
    let rebuilt: Vec<&str> = r.crates.iter().filter(|(_, c)| c.fns_compiled + c.fns_hit > 0).map(|(n, _)| n.as_str()).collect();
    assert_eq!(rebuilt, ["util"], "body change only");
    // A comment: the objects come out the same, and the executable linked from them is kept, but not one replaced
    // since its link
    let t0 = std::fs::read_to_string(&lib).unwrap();
    std::fs::write(&lib, t0.replace("pub fn calls() -> u32 { unsafe { CALLS } }", "pub fn calls() -> u32 { unsafe { CALLS } } // the same")).unwrap();
    let r = s.build_workspace(&crates, &out).unwrap();
    assert_eq!((r.objects_written, r.linked), (0, 0), "a comment: {r:?}");
    std::fs::write(out.join("app"), b"not the program").unwrap();
    let r = s.build_workspace(&crates, &out).unwrap();
    assert_eq!((r.objects_written, r.linked), (0, 1), "the executable replaced");
    let (o, _, _) = run(&out.join("app"), &dir, 1);
    assert!(o.starts_with("(9, -12)"), "{o}");
    std::fs::write(&lib, t0).unwrap();
    // Changing the signature of a fn that geom uses recompiles geom too (the same behavior as the one built with rustc)
    let geom = dir.join("geom/src/lib.rs");
    let t = std::fs::read_to_string(&lib).unwrap().replace("pub fn helper(x: i64) -> i64 { let _ = 0u8; unsafe { CALLS += 2; } x * 3 }", "pub fn helper(x: i32) -> i64 { unsafe { CALLS += 2; } x as i64 * 3 }");
    std::fs::write(&lib, t).unwrap();
    let g = std::fs::read_to_string(&geom).unwrap().replace("P::new(util::helper(self.x), util::helper(self.y))", "P::new(util::helper(self.x as i32), util::helper(self.y as i32))");
    std::fs::write(&geom, g).unwrap();
    let r = s.build_workspace(&crates, &out).unwrap();
    let rebuilt: Vec<&str> = r.crates.iter().filter(|(_, c)| c.fns_compiled + c.fns_hit > 0).map(|(n, _)| n.as_str()).collect();
    assert!(rebuilt.contains(&"util") && rebuilt.contains(&"geom"), "{rebuilt:?}");
    let (a, _, _) = run(&out.join("app"), &dir, 1);
    let rs2 = dir.join("target_rustc2");
    std::fs::create_dir_all(&rs2).unwrap();
    let st = Command::new("bash").arg(dir.join("build_rustc.sh")).arg(&rs2).status().unwrap();
    assert!(st.success());
    let (b, _, _) = run(&rs2.join("app"), &dir, 1);
    assert_eq!(a, b);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn thread_runtime_state_is_shared_with_dependencies() {
    let (actual, expected) = zustc_and_rustc(
        "shared_thread_runtime",
        &[
            ("ws.txt", "lib views views.rs edition=2021\nbin app app.rs views edition=2021\n"),
            ("views.rs", r#"
use std::thread::{self, ThreadId};

thread_local! {
    static ID: ThreadId = thread::current().id();
}

pub fn thread_ids() -> (ThreadId, ThreadId) {
    (thread::current().id(), ID.with(|id| *id))
}
"#),
            ("app.rs", r#"
use std::thread;

thread_local! {
    static NUMBER: u32 = 42;
}

fn compare() {
    let this = thread::current().id();
    let (other, cached) = views::thread_ids();
    println!("{} {} {}", this == other, this == cached, NUMBER.with(|n| *n));
}

fn main() {
    compare();
    thread::spawn(compare).join().unwrap();
}
"#),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "true true 42\ntrue true 42\n");
}

#[test]
fn panic_function_imports_resolve_in_dependencies() {
    let (actual, expected) = zustc_and_rustc(
        "panic_function_imports",
        &[
            ("ws.txt", "lib worker worker.rs edition=2021\nbin app app.rs worker edition=2021\n"),
            ("worker.rs", r#"
mod first {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    pub fn run() -> u32 {
        match catch_unwind(AssertUnwindSafe(|| 31)) { Ok(value) => value, Err(_) => 0 }
    }
}
mod second {
    use std::panic::catch_unwind as attempt;
    pub fn run() -> u32 {
        match attempt(|| 32) { Ok(value) => value, Err(_) => 0 }
    }
}
pub fn results() -> (u32, u32) { (first::run(), second::run()) }
"#),
            ("app.rs", r#"
fn main() { println!("{:?}", worker::results()); }
"#),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "(31, 32)\n");
}

/// serde_with's duration impls: a library's generic impl calls a trait's function through a where clause on the type
/// the path names (`Secs::<F, S>::de(v)` under `where Secs<F, S>: De<Signed>`), beside an impl of the trait with other
/// arguments for an instance of that type, which comes first (`impl De<Duration> for Secs<u64, Strict>`). The bound's
/// impl is the one called, also in the check of the generic body, whose type arguments are placeholders
#[test]
fn dependency_impl_projection_by_trait_args_in_fields_and_bodies() {
    // brotli-decompressor: alloc-no-stdlib's `trait Allocator<T> { type AllocatedMemory; }`, alloc-stdlib's
    // `impl<T> Allocator<T> for StandardAlloc { type AllocatedMemory = WrapBox<T>; }`, and the decompressor's struct
    // field `<StandardAlloc as Allocator<u8>>::AllocatedMemory` and generic body `AHC::AllocatedMemory`
    let (actual, expected) = zustc_and_rustc(
        "dependency_impl_projection_targs",
        &[
            ("ws.txt", "lib api api.rs edition=2021\nlib stdalloc stdalloc.rs api edition=2021\nlib decomp decomp.rs api stdalloc edition=2021\nbin app app.rs api stdalloc decomp edition=2021\n"),
            ("api.rs", r#"
pub trait SliceWrapper<T> {
    fn slice(&self) -> &[T];
}
pub trait Allocator<T> {
    type AllocatedMemory: SliceWrapper<T> + Default;
    fn alloc_cell(&mut self, len: usize) -> Self::AllocatedMemory;
}
"#),
            ("stdalloc.rs", r#"
use api::{Allocator, SliceWrapper};
#[derive(Default)]
pub struct WrapBox<T>(Box<[T]>);
impl<T> SliceWrapper<T> for WrapBox<T> {
    fn slice(&self) -> &[T] {
        &self.0
    }
}
#[derive(Default, Clone, Copy)]
pub struct StandardAlloc {}
impl<T: Clone + Default> Allocator<T> for StandardAlloc {
    type AllocatedMemory = WrapBox<T>;
    fn alloc_cell(&mut self, len: usize) -> WrapBox<T> {
        WrapBox(vec![T::default(); len].into_boxed_slice())
    }
}
"#),
            ("decomp.rs", r#"
use api::{Allocator, SliceWrapper};
use stdalloc::StandardAlloc;

pub struct Decompressor<R>(Custom<R, <StandardAlloc as Allocator<u8>>::AllocatedMemory, StandardAlloc>);
pub struct Custom<R, B: SliceWrapper<u8>, A: Allocator<u8>>(R, B, A);
impl<R> Decompressor<R> {
    pub fn new(r: R, n: usize) -> Self {
        let mut alloc = StandardAlloc::default();
        let buffer = <StandardAlloc as Allocator<u8>>::alloc_cell(&mut alloc, n);
        Decompressor(Custom(r, buffer, alloc))
    }
    pub fn len(&self) -> usize {
        (self.0).1.slice().len()
    }
}

#[derive(Clone, Copy, Default)]
pub struct HuffmanCode {
    pub bits: u8,
}
pub struct State<A8: Allocator<u8>, AHC: Allocator<HuffmanCode>> {
    pub a8: A8,
    pub ahc: AHC,
    pub codes: AHC::AllocatedMemory,
    pub bytes: A8::AllocatedMemory,
}
pub fn decode<A8: Allocator<u8>, AHC: Allocator<HuffmanCode>>(s: &mut State<A8, AHC>) -> usize {
    let codes: AHC::AllocatedMemory = core::mem::replace(&mut s.codes, AHC::AllocatedMemory::default());
    let n = codes.slice().len();
    s.codes = s.ahc.alloc_cell(n + 2);
    n * 10 + s.bytes.slice().len()
}
"#),
            ("app.rs", r#"
use api::{Allocator, SliceWrapper};
use decomp::{decode, Decompressor, HuffmanCode, State};
use stdalloc::StandardAlloc;
fn main() {
    println!("{}", Decompressor::new((), 6).len());
    let (mut a8, mut ahc) = (StandardAlloc::default(), StandardAlloc::default());
    let codes = <StandardAlloc as Allocator<HuffmanCode>>::alloc_cell(&mut ahc, 3);
    let bytes = <StandardAlloc as Allocator<u8>>::alloc_cell(&mut a8, 4);
    let mut s = State { a8, ahc, codes, bytes };
    println!("{} {}", decode(&mut s), s.codes.slice().len());
}
"#),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "6\n34 5\n");
}

#[test]
fn where_clause_on_a_path_type_picks_the_impl_with_its_trait_arguments() {
    let (actual, expected) = zustc_and_rustc(
        "where_clause_trait_args",
        &[
            ("ws.txt", "lib dur dur.rs edition=2021\nbin app app.rs dur edition=2021\n"),
            ("dur.rs", r#"
use std::marker::PhantomData;
use std::time::Duration;

#[derive(Copy, Clone, Debug)]
pub struct Signed {
    pub neg: bool,
    pub d: Duration,
}

impl Signed {
    fn checked_div(mut self, rhs: u32) -> Option<Self> {
        self.d = self.d.checked_div(rhs)?;
        Some(self)
    }
}

pub trait De<T> {
    fn de(v: i64) -> Result<T, String>;
}

pub struct Strict;
pub struct Secs<F, S>(PhantomData<(F, S)>);
pub struct Milli<F, S>(PhantomData<(F, S)>);

impl De<Duration> for Secs<u64, Strict> {
    fn de(v: i64) -> Result<Duration, String> {
        u64::try_from(v).map(Duration::from_secs).map_err(|_| "negative".to_string())
    }
}

impl De<Signed> for Secs<u64, Strict> {
    fn de(v: i64) -> Result<Signed, String> {
        Ok(Signed { neg: v < 0, d: Duration::from_secs(v.unsigned_abs()) })
    }
}

impl<F, S> De<Signed> for Milli<F, S>
where
    Secs<F, S>: De<Signed>,
{
    fn de(v: i64) -> Result<Signed, String> {
        let dur = Secs::<F, S>::de(v)?;
        let dur = dur.checked_div(1000).ok_or_else(|| "div".to_string())?;
        Ok(dur)
    }
}
"#),
            ("app.rs", r#"
use dur::{De, Milli, Secs, Signed, Strict};
use std::time::Duration;

fn main() {
    let s = <Milli<u64, Strict> as De<Signed>>::de(-3000).unwrap();
    println!("{} {:?}", s.neg, s.d);
    println!("{:?}", <Secs<u64, Strict> as De<Duration>>::de(5));
}
"#),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "true 3s\nOk(5s)\n");
}

/// tungstenite's util: an impl of a trait for `Result` under the name a `use` gives it (`use std::result::Result as
/// StdResult;`), whose method a library's generic fn calls (`buf.read_from(&mut self.stream).no_block()`), is reached
/// by the method's name when another crate instantiates the fn, as one written for `Result<T, E>` is
#[test]
fn blanket_impl_for_an_imported_std_type_name_reaches_dependents() {
    let (actual, expected) = zustc_and_rustc(
        "imported_std_type_impl",
        &[
            ("ws.txt", "lib nonblock nonblock.rs edition=2021\nbin app app.rs nonblock edition=2021\n"),
            ("nonblock.rs", r#"
mod util {
    use std::{io::{Error as IoError, ErrorKind as IoErrorKind}, result::Result as StdResult};
    pub trait NonBlockingError: Sized { fn into_non_blocking(self) -> Option<Self>; }
    impl NonBlockingError for IoError {
        fn into_non_blocking(self) -> Option<Self> { match self.kind() { IoErrorKind::WouldBlock => None, _ => Some(self) } }
    }
    pub trait NonBlockingResult { type Result; fn no_block(self) -> Self::Result; }
    impl<T, E> NonBlockingResult for StdResult<T, E> where E: NonBlockingError {
        type Result = StdResult<Option<T>, E>;
        fn no_block(self) -> Self::Result {
            match self { Ok(x) => Ok(Some(x)), Err(e) => match e.into_non_blocking() { Some(e) => Err(e), None => Ok(None) } }
        }
    }
}
pub mod machine {
    use std::io::Read;
    use crate::util::NonBlockingResult;
    pub struct Machine<Stream> { pub stream: Stream }
    impl<Stream: Read> Machine<Stream> {
        pub fn round(mut self) -> std::io::Result<Option<usize>> {
            let mut buf = [0u8; 8];
            let read = self.stream.read(&mut buf).no_block()?;
            Ok(read)
        }
    }
}
"#),
            ("app.rs", r#"
fn main() {
    let machine = nonblock::machine::Machine { stream: std::io::Cursor::new(vec![1u8, 2, 3]) };
    println!("{:?}", machine.round().unwrap());
}
"#),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "Some(3)\n");
}

#[test]
fn a_renamed_trait_reexport_is_visible_only_at_its_imports() {
    use zustc::session::{read_workspace, Options, Session};
    let dir = std::env::temp_dir().join(format!("zustc_trait_reexport_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ws = dir.join("ws.txt");
    std::fs::write(&ws, "lib detail detail.rs edition=2021\nlib facade facade.rs detail edition=2021\nbin app app.rs facade edition=2021\n").unwrap();
    std::fs::write(dir.join("detail.rs"), r#"
pub trait Explain<T> { fn explain(self, msg: &str) -> T; }
impl<T> Explain<T> for Option<T> {
    fn explain(self, msg: &str) -> T { self.expect(msg) }
}
"#).unwrap();
    std::fs::write(dir.join("facade.rs"), r#"
mod api { pub use detail::{Explain as Hint}; }
pub use api::*;
"#).unwrap();
    let mut session = Session::new(Options { jobs: 1, ..Default::default() });
    let out = dir.join("target");
    let mut build = |import: &str| {
        let main = r#"fn main() { println!("{}", Some(42u32).explain("number")); }"#;
        std::fs::write(dir.join("app.rs"), format!("{import}\n{main}\n")).unwrap();
        session.build_workspace(&read_workspace(&ws).unwrap(), &out)
    };
    build("use facade::Hint;").unwrap();
    assert_eq!(run(&out.join("app"), &dir, 0).0, "42\n");
    let error = build("mod other { use facade::Hint; }").unwrap_err();
    assert!(error.contains("no method named `explain`"), "{error}");
    build("use facade::Hint as _;").unwrap();
    assert_eq!(run(&out.join("app"), &dir, 0).0, "42\n");
    // Changing the dependency must invalidate the alias candidates.
    std::fs::write(dir.join("facade.rs"), "pub mod empty {} // pub use detail::Explain as Advice;\n").unwrap();
    let error = build("use facade::*;").unwrap_err();
    assert!(error.contains("no method named `explain`"), "{error}");
    std::fs::write(dir.join("facade.rs"), "pub use detail::Explain as Advice;\n").unwrap();
    build("use facade::Advice;").unwrap();
    assert_eq!(run(&out.join("app"), &dir, 0).0, "42\n");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn same_named_reference_traits_resolve_in_library_scope() {
    let (actual, expected) = zustc_and_rustc(
        "reference_trait_scope",
        &[
            ("ws.txt", "lib views views.rs edition=2021\nbin app app.rs views edition=2021\n"),
            ("views.rs", r#"
mod first {
    pub trait Sealed { fn view(self) -> u8; }
    impl Sealed for &str { fn view(self) -> u8 { 1 } }
    pub fn run(text: &str) -> u8 { text.view() }
}

mod second {
    pub trait Sealed { fn view(self) -> u16; }
    impl Sealed for &str { fn view(self) -> u16 { 2 } }
    impl Sealed for String { fn view(self) -> u16 { self.as_str().view() } }
    pub fn run(text: String) -> u16 { text.view() }
}

mod imported {
    use crate::second::Sealed;
    pub fn run(text: &str) -> u16 { text.view() }
}

pub fn run() -> (u8, u16, u16) {
    (first::run("one"), second::run(String::from("two")), imported::run("three"))
}
"#),
            ("app.rs", "fn main() { println!(\"{:?}\", views::run()); }\n"),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "(1, 2, 2)\n");
}

// (a method two crates' traits give a number and a slice, `ct_eq` of subtle's `ConstantTimeEq` and of ctutils'
// generic `CtEq<Rhs = Self>`, in a crate that implements subtle's for a type of its own: the one of the trait the
// module has in scope, as rustc's probe takes it, not subtle's everywhere (crypto-bigint's jacobi.rs))
#[test]
fn a_method_of_two_crates_traits_on_a_number_is_the_one_in_scope() {
    let (actual, expected) = zustc_and_rustc(
        "number_method_trait_scope",
        &[
            ("ws.txt", "lib subtle subtle.rs edition=2021\nlib ctutils ctutils.rs edition=2021\nbin app app.rs subtle ctutils edition=2021\n"),
            ("subtle.rs", r#"
#[derive(Clone, Copy, Debug)] pub struct Choice(pub u8);
pub trait ConstantTimeEq { fn ct_eq(&self, other: &Self) -> Choice; }
impl ConstantTimeEq for i8 { fn ct_eq(&self, o: &i8) -> Choice { Choice(20 + (*self == *o) as u8) } }
impl<T: ConstantTimeEq> ConstantTimeEq for [T] { fn ct_eq(&self, o: &[T]) -> Choice { Choice(20 + (self.len() == o.len()) as u8) } }
"#),
            ("ctutils.rs", r#"
#[derive(Clone, Copy, Debug)] pub struct Choice(pub u8);
pub trait CtEq<Rhs: ?Sized = Self> { fn ct_eq(&self, other: &Rhs) -> Choice; }
impl CtEq for i8 { fn ct_eq(&self, o: &i8) -> Choice { Choice(10 + (*self == *o) as u8) } }
impl CtEq for u32 { fn ct_eq(&self, o: &u32) -> Choice { Choice(10 + (*self == *o) as u8) } }
impl<T: CtEq> CtEq for [T] { fn ct_eq(&self, o: &[T]) -> Choice { Choice(10 + (self.len() == o.len()) as u8) } }
"#),
            ("app.rs", r#"
pub struct W(pub u8);
impl subtle::ConstantTimeEq for W { fn ct_eq(&self, o: &W) -> subtle::Choice { subtle::Choice(30 + (self.0 == o.0) as u8) } }
mod jacobi {
    use ctutils::{Choice, CtEq};
    pub fn a(x: i8, y: i8) -> Choice { x.ct_eq(&y) }
    pub fn b(x: &[i8], y: &[i8]) -> Choice { x.ct_eq(y) }
    pub fn c(x: u32) -> Choice { x.ct_eq(&x) }
}
mod other {
    use subtle::{Choice, ConstantTimeEq};
    pub fn a(x: i8, y: i8) -> Choice { x.ct_eq(&y) }
    pub fn b(x: &[i8], y: &[i8]) -> Choice { x.ct_eq(y) }
}
fn main() {
    use subtle::ConstantTimeEq;
    println!("{:?} {:?} {:?}", jacobi::a(1, 1), jacobi::b(&[1, 2], &[3]), jacobi::c(4));
    println!("{:?} {:?}", other::a(1, 2), other::b(&[1], &[2]));
    println!("{:?}", W(1).ct_eq(&W(1)));
}
"#),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "Choice(11) Choice(10) Choice(11)\nChoice(20) Choice(21)\nChoice(31)\n");
}

// (lzma-rust2's ppmd7 / ppmd8: each module's private `Records`, implemented for the same generic type with methods
// of the same names; a dependent's program holds the library after its own lines, where each call still takes the
// trait in its module's scope (`m.stamp(4) != EMPTY` a u32, not ppmd7's u16))
#[test]
fn same_named_private_traits_resolve_in_a_dependency_part() {
    let (actual, expected) = zustc_and_rustc(
        "private_trait_scope_dep",
        &[
            ("ws.txt", "lib ppmd ppmd.rs edition=2021\nbin app app.rs ppmd edition=2021\n"),
            ("ppmd.rs", r#"
pub struct Memory<B> {
    bytes: B,
}

pub fn memory(n: usize) -> Memory<Vec<u8>> {
    Memory { bytes: vec![0; n] }
}

pub fn bytes(m: &Memory<Vec<u8>>) -> &[u8] {
    &m.bytes
}

pub mod ppmd7 {
    use super::Memory;

    trait Records {
        fn stamp(&self, at: usize) -> u16;
        fn set_stamp(&mut self, at: usize, v: u16);
    }

    impl<B: AsRef<[u8]> + AsMut<[u8]>> Records for Memory<B> {
        fn stamp(&self, at: usize) -> u16 {
            let b = self.bytes.as_ref();
            u16::from_le_bytes([b[at], b[at + 1]])
        }
        fn set_stamp(&mut self, at: usize, v: u16) {
            self.bytes.as_mut()[at..at + 2].copy_from_slice(&v.to_le_bytes());
        }
    }

    pub fn run<B: AsRef<[u8]> + AsMut<[u8]>>(m: &mut Memory<B>) -> u16 {
        m.set_stamp(0, 0xfffe);
        if m.stamp(0) != 0xffff { m.stamp(0) + 1 } else { 0 }
    }
}

pub mod ppmd8 {
    use super::Memory;

    trait Records {
        fn stamp(&self, at: usize) -> u32;
        fn set_stamp(&mut self, at: usize, v: u32);
    }

    impl<B: AsRef<[u8]> + AsMut<[u8]>> Records for Memory<B> {
        fn stamp(&self, at: usize) -> u32 {
            let b = self.bytes.as_ref();
            u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
        }
        fn set_stamp(&mut self, at: usize, v: u32) {
            self.bytes.as_mut()[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
    }

    const EMPTY: u32 = 0xffff_ffff;

    pub fn run<B: AsRef<[u8]> + AsMut<[u8]>>(m: &mut Memory<B>) -> u32 {
        m.set_stamp(4, 70000);
        let mut n = 0;
        while m.stamp(4) != EMPTY && n < 3 {
            n += 1;
        }
        m.stamp(4) + n
    }
}
"#),
            ("app.rs", r#"
fn main() {
    let mut m = ppmd::memory(8);
    println!("{} {}", ppmd::ppmd7::run(&mut m), ppmd::ppmd8::run(&mut m));
    println!("{:?}", ppmd::bytes(&m));
}
"#),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "65535 70003\n[254, 255, 0, 0, 112, 17, 1, 0]\n");
}

// (tracing-subscriber's program: sharded-slab's `C::validate()` of `impl<C: Config> CfgPrivate for C {}` in its
// generic `Pool::new_with_config`, compiled in the dependent's program beside tracing-core's and tracing-log's
// `trait Sealed`, two crates' traits of one name, which collide in no crate)
#[test]
fn blanket_trait_default_of_a_parameter_beside_same_named_traits_of_two_dependencies() {
    let (actual, expected) = zustc_and_rustc(
        "blanket_default_beside_two_crates_sealed",
        &[
            ("ws.txt", "lib core1 core1.rs edition=2021\nlib log1 log1.rs edition=2021\nlib slab slab.rs edition=2021\nbin app app.rs core1 log1 slab edition=2021\n"),
            ("core1.rs", r#"
mod private {
    pub trait Sealed {}
    impl Sealed for u8 {}
}
pub trait Field: private::Sealed {
    fn get(&self) -> u8;
}
impl Field for u8 {
    fn get(&self) -> u8 {
        *self + 1
    }
}
pub fn first<T: Field>(xs: &[T]) -> u8 {
    xs[0].get()
}
"#),
            ("log1.rs", r#"
mod sealed {
    pub trait Sealed {}
    impl Sealed for u16 {}
}
pub trait Level: sealed::Sealed {
    fn rank(&self) -> u16;
}
impl Level for u16 {
    fn rank(&self) -> u16 {
        *self * 2
    }
}
pub fn top<T: Level>(xs: &[T]) -> u16 {
    xs.iter().map(|x| x.rank()).max().unwrap_or(0)
}
"#),
            ("slab.rs", r#"
use std::marker::PhantomData;

pub trait Config: Sized {
    const PAGE: usize = 4;
}

pub(crate) trait CfgPrivate: Config {
    const SIZE: usize = Self::PAGE * 2;
    fn validate() {
        assert!(Self::SIZE.is_power_of_two(), "invalid config");
    }
    fn size() -> usize {
        Self::SIZE
    }
}

impl<C: Config> CfgPrivate for C {}

pub struct DefaultConfig;
impl Config for DefaultConfig {}

pub struct Pool<C> {
    pub size: usize,
    _cfg: PhantomData<C>,
}

pub fn new_with_config<C: Config>() -> Pool<C> {
    C::validate();
    Pool { size: C::size(), _cfg: PhantomData }
}
"#),
            ("app.rs", r#"
struct Big;
impl slab::Config for Big {
    const PAGE: usize = 16;
}
fn main() {
    let p = slab::new_with_config::<Big>();
    let q = slab::new_with_config::<slab::DefaultConfig>();
    println!("{} {} {} {}", p.size, q.size, core1::first(&[3u8, 4]), log1::top(&[5u16, 9, 2]));
}
"#),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "32 8 4 18\n");
}

// (js-sys's program: wasm-bindgen's `T::Abi::join(..)` of `impl<T: WasmPrimitive> WasmAbi for T` in its convert::slices,
// compiled in the dependent's program, where a crate's own two `Sealed` (futures-core's) give the part scopes of the
// traits whose names collide: WasmAbi's collides with none, so no scope hides it)
#[test]
fn crate_paths_and_a_blanket_assoc_fn_on_a_primitive_in_a_dependency_part() {
    let (actual, expected) = zustc_and_rustc(
        "crate_path_blanket_assoc_fn_dep",
        &[
            ("ws.txt", "lib wb wb.rs edition=2021\nbin app app.rs wb edition=2021\n"),
            ("wb.rs", r#"
pub mod sealed_a {
    pub trait Sealed {
        fn tag(&self) -> u8 {
            1
        }
    }
    impl Sealed for u32 {}
}

pub mod sealed_b {
    pub trait Sealed {
        fn tag(&self) -> u8 {
            2
        }
    }
    impl Sealed for u32 {}
}

pub mod convert {
    mod traits {
        pub trait Prim: Copy {}
        impl Prim for u32 {}
        pub trait WasmAbi {
            fn join(p: u32) -> Self;
        }
        impl<T: Prim + From<u32>> WasmAbi for T {
            fn join(p: u32) -> Self {
                T::from(p + 1)
            }
        }
        pub trait FromWasmAbi {
            type Abi: WasmAbi;
            fn from_abi(a: Self::Abi) -> Self;
        }
    }
    pub use self::traits::*;

    pub mod slices {
        use crate::convert::{FromWasmAbi, WasmAbi};

        pub fn decode<T: FromWasmAbi>(ps: &[u32]) -> Vec<T> {
            ps.iter().map(|&p| T::from_abi(T::Abi::join(p))).collect()
        }
    }
}
"#),
            ("app.rs", r#"
use wb::convert::FromWasmAbi;

struct W(u32);
impl FromWasmAbi for W {
    type Abi = u32;
    fn from_abi(a: u32) -> W {
        W(a * 10)
    }
}

fn main() {
    let v: Vec<W> = wb::convert::slices::decode(&[1, 2]);
    println!("{:?}", v.iter().map(|w| w.0).collect::<Vec<_>>());
}
"#),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "[20, 30]\n");
}

// (clap's `impl From<OsStr> for std::ffi::OsString` beside the prelude's `String::from(&str)`, OsString being String
// here: the overload group's numbering is a crate's, so `String::from` is the prelude's in `first` and the library's
// impl in `names`. `__CowStr::into_owned` compiled in `first` and read from the cache by `names` and `app` called the
// impl with a &str ("<>" for "borrowed"; clap printed `invalid value ''`) where the callee is now told by its symbol)
#[test]
fn cached_callee_of_an_overload_group_is_the_one_compiled() {
    let (actual, expected) = zustc_and_rustc(
        "cached_overload_callee",
        &[
            ("ws.txt", "lib first first.rs edition=2021\nlib names names.rs first edition=2021\nbin app app.rs names edition=2021\n"),
            ("first.rs", r#"
use std::borrow::Cow;
pub fn owned(c: Cow<'_, str>) -> String {
    c.into_owned()
}
"#),
            ("names.rs", r#"
use std::borrow::Cow;
pub struct Name(&'static str);
impl From<Name> for std::ffi::OsString {
    fn from(name: Name) -> Self {
        std::ffi::OsString::from(format!("<{}>", name.0))
    }
}
pub fn owned(c: Cow<'_, str>) -> String {
    let s = first::owned(c.clone());
    let t = c.into_owned();
    format!("{s}/{t}")
}
pub fn name(s: &'static str) -> std::ffi::OsString {
    Name(s).into()
}
"#),
            ("app.rs", r#"
use std::borrow::Cow;
fn owned(c: Cow<'_, str>) -> String {
    c.into_owned()
}
fn main() {
    let a = names::owned(Cow::Borrowed("borrowed"));
    let c = owned(Cow::Borrowed("direct"));
    println!("{a} {c} {:?}", names::name("n"));
}
"#),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "borrowed/borrowed direct \"<n>\"\n");
}

// (darling_core's `use self::Override::*;`: a library's enums are named by their module path, and another module's
// enum has variants of the same names)
#[test]
fn glob_imported_variant_constructors_resolve_in_library_scope() {
    let (actual, expected) = zustc_and_rustc(
        "glob_variant_scope",
        &[
            ("ws.txt", "lib opts opts.rs edition=2021\nbin app app.rs opts edition=2021\n"),
            ("opts.rs", r#"
pub mod options {
    pub enum DefaultExpression { Inherit, Explicit(u32), Trait }
    pub fn f(d: &DefaultExpression) -> u32 {
        match d { DefaultExpression::Explicit(v) => *v, DefaultExpression::Inherit => 1, DefaultExpression::Trait => 2 }
    }
}

pub mod util {
    pub mod over_ride {
        use self::Override::*;
        pub enum Override<T> { Inherit, Explicit(T) }
        impl<T> Override<T> {
            pub fn as_ref(&self) -> Override<&T> { match *self { Inherit => Inherit, Explicit(ref val) => Explicit(val) } }
            pub fn get(self) -> Option<T> { match self { Explicit(v) => Some(v), Inherit => None } }
        }
        impl<T> From<Option<T>> for Override<T> {
            fn from(v: Option<T>) -> Self { match v { None => Inherit, Some(val) => Explicit(val) } }
        }
    }
    pub use self::over_ride::Override;
}

pub fn run() -> (Option<u8>, Option<u8>, u32) {
    let o: util::Override<u8> = Some(3).into();
    (util::Override::Explicit(4u8).as_ref().get().copied(), o.get(), options::f(&options::DefaultExpression::Explicit(7)))
}
"#),
            ("app.rs", "fn main() { println!(\"{:?}\", opts::run()); }\n"),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "(Some(4), Some(3), 7)\n");
}

#[test]
fn glob_imported_module_shadows_an_extern_crate_of_its_name() {
    // (prost's `mod string { use super::*; .. bytes::merge_one_copy(..) }`: `bytes` is the sibling module the glob
    //  brings in, not the crate `bytes` the library depends on)
    let (actual, expected) = zustc_and_rustc(
        "glob_module_over_extern_crate",
        &[
            ("ws.txt", "lib bytes bytes.rs edition=2021\nlib codec codec.rs bytes edition=2021\nbin app app.rs codec edition=2021\n"),
            ("bytes.rs", r#"
pub trait Buf {
    fn remaining(&self) -> usize;
}
pub fn merge_one_copy() -> &'static str {
    "the crate's"
}
"#),
            ("codec.rs", r#"
pub mod encoding {
    pub trait Buf {
        fn take_byte(&mut self) -> u8;
    }
    impl Buf for &[u8] {
        fn take_byte(&mut self) -> u8 {
            let b = self[0];
            *self = &self[1..];
            b
        }
    }
    pub mod bytes {
        use super::Buf;
        pub(super) fn merge_one_copy<B: Buf>(value: &mut Vec<u8>, buf: &mut B) -> Result<(), String> {
            let n = buf.take_byte();
            for _ in 0..n {
                value.push(buf.take_byte());
            }
            Ok(())
        }
    }
    pub mod string {
        use super::*;
        #[allow(unused_imports)]
        use ::bytes::Buf as _;
        pub fn merge<B: Buf>(value: &mut String, buf: &mut B) -> Result<(), String> {
            let mut v = std::mem::take(value).into_bytes();
            bytes::merge_one_copy(&mut v, buf)?;
            *value = String::from_utf8(v).map_err(|e| e.to_string())?;
            Ok(())
        }
    }
}
"#),
            ("app.rs", r#"
fn main() {
    let mut s = String::from("ab");
    let mut buf: &[u8] = &[3, b'x', b'y', b'z'];
    codec::encoding::string::merge(&mut s, &mut buf).unwrap();
    println!("{s}");
}
"#),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "abxyz\n");
}

#[test]
fn root_extern_crate_by_super_and_crate_paths_in_a_library() {
    // (dirs-sys's `mod target_unix { use super::libc; .. libc::sysconf(..) }` beside the root's `extern crate libc;`,
    //  edition 2015: `super` / `crate` reach the crate the root's item names)
    let (actual, expected) = zustc_and_rustc(
        "root_extern_crate_by_super",
        &[
            ("ws.txt", "lib sys sys.rs edition=2015\nlib dirsys dirsys.rs sys edition=2015\nbin app app.rs dirsys edition=2021\n"),
            ("sys.rs", r#"
pub const SC: i32 = 70;
pub unsafe fn sysconf(n: i32) -> i64 {
    n as i64 * 2
}
"#),
            ("dirsys.rs", r#"
extern crate sys;
mod unix {
    use super::sys;
    pub fn home() -> i64 {
        return fallback();
        fn fallback() -> i64 {
            unsafe { sys::sysconf(sys::SC) }
        }
    }
    pub fn twice() -> i64 {
        ::sys::SC as i64 + crate::sys::SC as i64 + self::super::sys::SC as i64
    }
}
pub use self::unix::{home, twice};
"#),
            ("app.rs", r#"
fn main() {
    println!("{} {}", dirsys::home(), dirsys::twice());
}
"#),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "140 210\n");
}

#[test]
fn blanket_trait_of_a_crate_the_body_does_not_see_is_not_its_method() {
    // (tower's `self.inner.get_mut().call(request)` in BoxService, instantiated by tonic, whose `impl<T: Service<..>, ..>
    //  GrpcService<ReqBody> for T` gives a `call` too: a dependency's body does not see the trait of a crate it does not
    //  depend on, and calls the Box's `Service::call`)
    let (actual, expected) = zustc_and_rustc(
        "blanket_trait_of_an_unseen_crate",
        &[
            ("ws.txt", "lib svc svc.rs edition=2021\nlib boxed boxed.rs svc edition=2021\nbin app app.rs boxed svc edition=2021\n"),
            ("svc.rs", r#"
pub trait Service<R> {
    type Response;
    fn call(&mut self, req: R) -> Self::Response;
}
impl<S: Service<R> + ?Sized, R> Service<R> for Box<S> {
    type Response = S::Response;
    fn call(&mut self, req: R) -> S::Response {
        (**self).call(req)
    }
}
"#),
            ("boxed.rs", r#"
use svc::Service;
pub struct Wrapper<T>(T);
impl<T> Wrapper<T> {
    pub fn get_mut(&mut self) -> &mut T {
        &mut self.0
    }
}
pub struct BoxService<R, U> {
    inner: Wrapper<Box<dyn Service<R, Response = U>>>,
}
impl<R, U> BoxService<R, U> {
    pub fn new<S: Service<R, Response = U> + 'static>(s: S) -> Self {
        BoxService { inner: Wrapper(Box::new(s)) }
    }
}
impl<R, U> Service<R> for BoxService<R, U> {
    type Response = U;
    fn call(&mut self, req: R) -> U {
        self.inner.get_mut().call(req)
    }
}
"#),
            ("app.rs", r#"
use svc::Service;
pub struct Resp<B>(B);
trait Grpc<B> {
    type Body;
    fn call(&mut self, req: B) -> Self::Body;
}
impl<T, B, Body> Grpc<B> for T
where
    T: Service<B, Response = Resp<Body>>,
{
    type Body = Body;
    fn call(&mut self, req: B) -> Body {
        Service::call(self, req).0
    }
}
struct Echo;
impl Service<u32> for Echo {
    type Response = Resp<u64>;
    fn call(&mut self, req: u32) -> Resp<u64> {
        Resp(req as u64 * 3)
    }
}
fn main() {
    let mut b = boxed::BoxService::new(Echo);
    let r: Resp<u64> = Service::call(&mut b, 5);
    println!("{}", r.0);
    let via: u64 = Grpc::call(&mut b, 7);
    println!("{via}");
}
"#),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "15\n21\n");
}

#[test]
fn same_length_edits_to_disabled_items_invalidate_workspace_validation() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_disabled_items_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = dir.join("workspace.txt");
    let input = dir.join("main.rs");
    let target = dir.join("target");
    std::fs::write(&manifest, "bin app main.rs\n").unwrap();
    let valid = "fn main() {}\n#[cfg(any())] fn hidden() { let _ = 0; }\n";
    std::fs::write(&input, valid).unwrap();
    let crates = zustc::session::read_workspace(&manifest).unwrap();
    let mut session = zustc::session::Session::new(zustc::session::Options::default());

    assert_eq!(session.build_workspace(&crates, &target).unwrap().linked, 1);
    assert_eq!(session.build_workspace(&crates, &target).unwrap().linked, 0);

    let changed = valid.replace("= 0;", "=  ;");
    assert_eq!(valid.len(), changed.len());
    std::fs::write(&input, changed).unwrap();
    let error = session.build_workspace(&crates, &target).err().unwrap();
    assert!(error.contains("main.rs:2:") && error.contains("expected an expression"), "{error}");

    std::fs::write(&input, valid).unwrap();
    assert_eq!(session.build_workspace(&crates, &target).unwrap().linked, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn workspace_harness_mode_changes_fingerprint() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_test_mode_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("workspace.txt"), "bin app main.rs\n").unwrap();
    std::fs::write(dir.join("main.rs"), r#"
        macro_rules! make_test {
            () => { #[test] fn generated() {} }
        }
        make_test!();
        fn main() {}
    "#).unwrap();
    let crates = zustc::session::read_workspace(&dir.join("workspace.txt")).unwrap();
    let target = dir.join("target");
    let fingerprint = target.join("app.fp");
    let mut session = zustc::session::Session::new(zustc::session::Options::default());
    session.build_workspace(&crates, &target).unwrap();
    let ordinary = std::fs::read_to_string(&fingerprint).unwrap();

    session.opts.test = true;
    session.build_workspace(&crates, &target).unwrap();
    let harness = std::fs::read_to_string(&fingerprint).unwrap();
    assert_ne!(harness, ordinary);

    session.opts.test = false;
    session.build_workspace(&crates, &target).unwrap();
    assert_eq!(std::fs::read_to_string(&fingerprint).unwrap(), ordinary);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn workspace_test_errors_map_hoisted_items() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_test_error_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("workspace.txt"), "bin app main.rs test=true\n").unwrap();
    std::fs::write(dir.join("main.rs"), "#[test]\nfn works() {\n    struct Nested { field: MissingType }\n}\n").unwrap();
    let crates = zustc::session::read_workspace(&dir.join("workspace.txt")).unwrap();
    let mut session = zustc::session::Session::new(zustc::session::Options::default());
    let error = session.build_workspace(&crates, &dir.join("target")).unwrap_err();
    assert!(error.contains("main.rs:3:") && error.contains("cannot find type `MissingType`"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// An executable whose name moves between bin crates (`exe=`, as zago writes it) is linked again when the crate it
/// comes from changes, though that crate's object is fresh and the file exists
#[test]
fn exe_moved_between_crates_relinks() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_exe_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.rs"), "fn main() {\n    println!(\"a\");\n}\n").unwrap();
    std::fs::write(dir.join("b.rs"), "fn main() {\n    println!(\"b\");\n}\n").unwrap();
    let out = dir.join("t");
    let spec = |name: &str| zustc::session::CrateSpec {
        name: name.to_string(),
        root: dir.join(format!("{name}.rs")),
        display: format!("{name}.rs"),
        lib: false,
        edition: None,
        deps: vec![],
        aliases: vec![],
        features: vec![],
        exe: Some("one".to_string()),
        cfgs: vec![],
        env: vec![],
        native_archives: vec![],
        proc_macro: None,
        proc_macro_key: None, derive_helpers: vec![],
        shared: false,
        cap_lints: false,
        test: false,
    };
    let mut s = zustc::session::Session::new(zustc::session::Options::default());
    for (name, want) in [("a", "a\n"), ("b", "b\n"), ("a", "a\n")] {
        s.build_workspace(&[spec(name)], &out).unwrap();
        let (got, _, code) = run(&out.join("one"), &dir, 0);
        assert_eq!((got.as_str(), code), (want, Some(0)), "after building `{name}` as `one`");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A crate's own cfgs and compile-time environment (`cfg=` / `env=`, what a build script and cargo give): `cfg!`,
/// `#[cfg]`, `env!`, `option_env!` and `include!(concat!(env!(..), ..))` see them, and a change rebuilds the crate
#[test]
fn crate_cfgs_and_env() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_env_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let put = |p: &str, t: &str| {
        let f = dir.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, t).unwrap();
    };
    put("out/gen.rs", "pub fn gen() -> &'static str { \"generated\" }\npub fn gen_name() -> &'static str { env!(\"CARGO_PKG_NAME\") }\n");
    put(
        "lib/lib.rs",
        "include!(concat!(env!(\"OUT_DIR\"), \"/gen.rs\"));\npub const RAW: &str = r#\"env!(\"CARGO_PKG_NAME\")\"#;\n#[cfg(big)]\npub const SIZE: &str = \"big\";\n#[cfg(not(big))]\npub const SIZE: &str = \"small\";\npub fn hi() -> String {\n    let mut s = String::from(env!(\"CARGO_PKG_NAME\"));\n    if cfg!(kind = \"x y\") {\n        s.push_str(\" kind\");\n    }\n    s\n}\n",
    );
    put(
        "m/lib.rs",
        "macro_rules! big {\n    () => {\n        cfg!(big)\n    };\n}\nmacro_rules! label {\n    ($k:literal) => {\n        env!($k)\n    };\n}\npub fn is_big() -> bool {\n    big!()\n}\npub fn big_of<T>() -> bool {\n    big!()\n}\npub fn label() -> &'static str {\n    label!(\"M_LABEL\")\n}\npub fn spaced() -> &'static str {\n    env ! (\"M_LABEL\")\n}\n",
    );
    put(
        "app/main.rs",
        "fn main() {\n    println!(\"{} {} {} {:?} {:?}\", lib::hi(), lib::SIZE, lib::gen(), option_env!(\"APP_NOTE\"), option_env!(\"ZUST_SURELY_UNSET\"));\n    println!(\"{} {} {}\", lib::gen_name(), lib::RAW, m::is_big());\n    println!(\"{} {} {}\", m::big_of::<u8>(), m::label(), m::spaced());\n}\n",
    );
    let ws = |big: bool, m_big: bool| {
        let out = zustc::session::ws_escape(dir.join("out").to_str().unwrap());
        let cfg = if big { " cfg=big" } else { "" };
        let m_cfg = if m_big { " cfg=big" } else { "" };
        format!(
            "lib lib lib/lib.rs cfg=kind={}{cfg} env=OUT_DIR={out} env=CARGO_PKG_NAME=my%20lib\nlib m m/lib.rs{m_cfg} env=M_LABEL=m%20label\nbin app app/main.rs lib m env=APP_NOTE=a%23b\n",
            zustc::session::ws_escape("x y")
        )
    };
    let target = dir.join("target");
    // (`env!` in the included file; text in a raw string left alone; a cfg only a macro's body reads: a change of it
    //  alone rebuilds the crate, and the crate whose code a generic function of it is compiled in; `env!($k)` in a
    //  macro's body; `env !`)
    let raw = "env!(\"CARGO_PKG_NAME\")";
    // (`option_env!` of a name nothing sets: None, unless the runner's own environment has it)
    let unset = std::env::var("ZUST_SURELY_UNSET").map(|v| format!("Some({v:?})")).unwrap_or_else(|_| "None".into());
    for (big, m_big, want) in [
        (true, true, format!("my lib kind big generated Some(\"a#b\") {unset}\nmy lib {raw} true\ntrue m label m label\n")),
        (false, false, format!("my lib kind small generated Some(\"a#b\") {unset}\nmy lib {raw} false\nfalse m label m label\n")),
        // (only m's cfg: nothing of the app's text or of m's changes)
        (false, true, format!("my lib kind small generated Some(\"a#b\") {unset}\nmy lib {raw} true\ntrue m label m label\n")),
    ] {
        put("ws.txt", &ws(big, m_big));
        let crates = zustc::session::read_workspace(&dir.join("ws.txt")).unwrap();
        // (no forked workers: the other tests of this file run in threads beside this one)
        let mut s = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
        s.build_workspace(&crates, &target).unwrap();
        let (out, err, code) = run(&target.join("app"), &dir, 0);
        assert_eq!((out.as_str(), code), (want.as_str(), Some(0)), "{err}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Workers can finish out of order and refill slots between batches.
/// The output and the first reported error must match a serial build.
#[test]
fn parallel_workspace_refills_preserve_diagnostic_order() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_refill_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let put = |file: &str, source: &str| std::fs::write(dir.join(file), source).unwrap();
    let mut ws = String::new();
    let mut calls = vec![];
    for i in 0..7 {
        ws.push_str(&format!("lib part{i} part{i}.rs edition=2021\n"));
        put(&format!("part{i}.rs"), &format!("pub fn value{i}() -> u32 {{ {i} }}"));
        calls.push(format!("part{i}::value{i}()"));
    }
    ws.push_str("bin app app.rs part0 part1 part2 part3 part4 part5 part6 edition=2021\n");
    put("ws.txt", &ws);
    put("app.rs", &format!("fn main() {{ println!(\"{{}}\", {}); }}", calls.join(" + ")));
    let build = |out: &str, jobs: &str| Command::new(env!("CARGO_BIN_EXE_zustc"))
        .current_dir(&dir).env_remove("ZUSTC_RMETA")
        .args(["build", "ws.txt", "-o", out, "-j", jobs]).output().unwrap();
    for (out, jobs) in [("serial", "1"), ("parallel", "2")] {
        let result = build(out, jobs);
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        let (got, _, code) = run(&dir.join(out).join("app"), &dir, 0);
        assert_eq!((got.as_str(), code), ("21\n", Some(0)));
    }
    put("part0.rs", "pub fn value0() -> u32 { false }");
    put("part6.rs", "pub fn value6() -> u32 { let a = 100; let b = a + 1; true }");
    let first = build("error1", "1");
    let next = build("error2", "2");
    assert!(!first.status.success() && !next.status.success());
    let message = String::from_utf8(first.stderr).unwrap();
    assert!(message.contains("part0"), "{message}");
    assert_eq!(String::from_utf8(next.stderr).unwrap(), message);
    let _ = std::fs::remove_dir_all(&dir);
}


/// Use a standalone process so the parallel scheduler can fork. The test
/// runner itself has other threads and deliberately takes the serial path.
#[test]
fn parallel_workspace_interfaces_follow_the_dependency_graph() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_parallel_meta_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let put = |file: &str, source: &str| std::fs::write(dir.join(file), source).unwrap();
    put("ws.txt", "lib leaf leaf.rs edition=2021\nlib left left.rs leaf edition=2021\nlib right right.rs leaf edition=2021\nbin app app.rs left right edition=2021\n");
    put("leaf.rs", "pub fn leaf() -> u32 { 42 }");
    put("left.rs", "pub fn left() -> u32 { leaf::leaf() + 1 }");
    put("right.rs", "pub fn right() -> u32 { leaf::leaf() * 2 }");
    put("app.rs", r#"fn main() { println!("{}", left::left() + right::right()); }"#);
    let build = |out: &str, jobs: &str, extra: &[&str], expected: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_zustc"))
            .current_dir(&dir)
            .env("ZUSTC_RMETA", "1")
            .env("ZUSTC_RMETA_VERIFY", "1")
            .args(["build", "ws.txt", "-o", out, "-j", jobs])
            .args(extra).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let (got, _, code) = run(&dir.join(out).join("app"), &dir, 0);
        assert_eq!((got.as_str(), code), (expected, Some(0)));
    };
    build("serial", "1", &[], "127\n");
    build("parallel", "4", &[], "127\n");
    build("uncached", "4", &["--no-cache"], "127\n");
    for file in ["leaf.rmeta", "left.rmeta", "right.rmeta"] {
        let bytes = |out: &str| std::fs::read(dir.join(out).join(file)).unwrap();
        assert!(bytes("serial") == bytes("parallel"), "{file}");
        assert!(!dir.join("uncached").join(file).exists());
    }
    // Only the application is stale. Two fresh siblings need their
    // interfaces reconstructed from the same cached dependency.
    for file in ["left.rmeta", "right.rmeta"] {
        std::fs::remove_file(dir.join("parallel").join(file)).unwrap();
    }
    put("app.rs", r#"fn main() { println!("{}", left::left() + right::right() + 1); }"#);
    build("parallel", "4", &[], "128\n");
    assert!(dir.join("parallel/left.rmeta").exists() && dir.join("parallel/right.rmeta").exists());
    put("leaf.rs", "pub fn leaf() -> u32 { 11 }");
    build("parallel", "4", &[], "35\n");
    let _ = std::fs::remove_dir_all(dir);
}

/// What serde_core's lib.rs does with its modules: a `#[macro_use] mod` whose macros the rest of the root calls (it
/// goes where it is declared), and a macro that declares `pub mod de;` (de.rs beside the file that calls it).
/// `zustc check` reports a line of the root as the root's own line, past the module put in its place; and edition
/// 2021's reserved prefixes (`demo!(foo#bar)`) are an error before the macro reads its input
#[test]
fn macro_use_modules_and_check_lines() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_macro_use_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let put = |p: &str, t: &str| std::fs::write(dir.join(p), t).unwrap();
    put("crate_root.rs", "// 😀 mod de; (a comment: no declaration)\n#[cfg(any())]\nmod de;\nmacro_rules! crate_root [\n    () => {\n        pub mod de;\n    };\n];\nmacro_rules! twice {\n    ($e:expr) => {\n        $e * 2\n    };\n}\n");
    put("de.rs", "pub fn name() -> &'static str {\n    \"de\"\n}\n");
    put("main.rs", "#[macro_use]\nmod crate_root;\n\ncrate_root!();\n\nfn main() {\n    println!(\"{} {}\", twice!(4), de::name());\n}\n");
    let zustc = env!("CARGO_BIN_EXE_zustc");
    let exe = dir.join("main");
    let o = Command::new(zustc).arg("--no-cache").arg(dir.join("main.rs")).arg("-o").arg(&exe).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let (got, _, code) = run(&exe, &dir, 0);
    assert_eq!((got.as_str(), code), ("8 de\n", Some(0)));
    // (the error on line 7 of main.rs, past the lines of crate_root.rs inlined at line 2)
    put("main.rs", "#[macro_use]\nmod crate_root;\n\ncrate_root!();\n\nfn main() {\n    let x: u8 = \"s\";\n    println!(\"{} {} {x}\", twice!(4), de::name());\n}\n");
    let o = Command::new(zustc).arg("check").arg(dir.join("main.rs")).output().unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("main.rs:7:17: mismatched types"), "{err}");
    put("p.rs", "macro_rules! demo {\n    ($a:tt $b:tt $c:tt) => {};\n}\nfn main() {\n    demo!(foo#bar);\n}\n");
    let o = Command::new(zustc).arg("check").arg(dir.join("p.rs")).output().unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains(":5:11: prefix `foo` is unknown"), "{err}");
    let o = Command::new(zustc).arg("check").arg("--edition=2018").arg(dir.join("p.rs")).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    // (a raw identifier before `#`: `r#let#foo` is three tokens in 2021 too)
    put("q.rs", "macro_rules! demo {\n    ($a:tt $b:tt $c:tt) => {};\n}\nfn main() {\n    demo!(r#let#foo);\n}\n");
    let o = Command::new(zustc).arg("check").arg(dir.join("q.rs")).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    // (`#[macro_use] #[path = ..] mod`: the path beside the declaring file, the module where it is declared)
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    put("sub/outer.rs", "#[macro_use]\n#[path = \"helpers.rs\"]\nmod helpers;\npub fn four() -> u8 {\n    two!() * 2\n}\n");
    put("sub/helpers.rs", "macro_rules! two {\n    () => {\n        2\n    };\n}\n");
    put("r.rs", "#[path = \"sub/outer.rs\"]\nmod outer;\nfn main() {\n    println!(\"{}\", outer::four());\n}\n");
    let exe = dir.join("r");
    let o = Command::new(zustc).arg("--no-cache").arg(dir.join("r.rs")).arg("-o").arg(&exe).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(run(&exe, &dir, 0).0, "4\n");
    // (`mod r#ref;` in a macro's body: ref.rs, as for a plain name (#464 review))
    put("ref.rs", "pub fn f() -> i32 {\n    42\n}\n");
    put("raw.rs", "macro_rules! declare {\n    () => {\n        mod r#ref;\n    };\n}\ndeclare!();\nfn main() {\n    println!(\"{}\", r#ref::f());\n}\n");
    let exe = dir.join("raw");
    let o = Command::new(zustc).arg("--no-cache").arg(dir.join("raw.rs")).arg("-o").arg(&exe).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(run(&exe, &dir, 0).0, "42\n");
    let _ = std::fs::remove_dir_all(&dir);
}

/// unused_variables denied by a binary is not applied to the code of a crate it depends on (rustc caps a dependency's
/// lints): byteorder's `#[inline] fn extend_sign(val: u64, ..)`, whose text a crate with `#![deny(warnings)]` (hash32)
/// carries, was reported there
#[test]
fn denied_unused_variables_skip_dependency_code() {
    let (actual, expected) = zustc_and_rustc(
        "dep_unused_vars",
        &[
            ("ws.txt", "lib dep dep.rs edition=2021\nbin app app.rs dep edition=2021\n"),
            ("dep.rs", r#"
#[inline]
fn extend_sign(val: u64, nbytes: usize) -> i64 {
    let shift = (8 - nbytes) * 8;
    (val << shift) as i64 >> shift
}
pub trait ByteOrder {
    fn read_int(buf: &[u8], nbytes: usize) -> i64 {
        extend_sign(buf[0] as u64, nbytes)
    }
}
pub enum LE {}
impl ByteOrder for LE {}
"#),
            ("app.rs", "#![deny(unused_variables)]\nuse dep::ByteOrder;\nfn main() { println!(\"{}\", dep::LE::read_int(&[0xff], 1)); }\n"),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "-1\n");
}

/// unused_parens (#175) in a workspace: a library's own `#![deny(unused_parens)]` is followed (rustc: lib.rs:3:13),
/// and a binary's is not applied to the code of the crates it depends on (rustc builds it: the dependency only warns)
#[test]
fn unused_parens_in_a_library_and_not_in_dependencies() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_parens_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let put = |p: &str, t: &str| std::fs::write(dir.join(p), t).unwrap();
    put("lib.rs", "#![deny(unused_parens)]\npub fn f() -> i32 {\n    let x = (1);\n    x\n}\n");
    put("dep.rs", "pub fn g() -> i32 {\n    let x = (2);\n    x\n}\n");
    put("main.rs", "#![deny(unused_parens)]\nfn main() {\n    println!(\"{}\", dep::g());\n}\n");
    let spec = |name: &str, lib: bool, deps: &[&str]| zustc::session::CrateSpec {
        name: name.to_string(),
        root: dir.join(format!("{name}.rs")),
        display: format!("{name}.rs"),
        lib,
        edition: None,
        deps: deps.iter().map(|d| d.to_string()).collect(),
        aliases: vec![],
        features: vec![],
        exe: (!lib).then(|| name.to_string()),
        cfgs: vec![],
        env: vec![],
        native_archives: vec![],
        proc_macro: None,
        proc_macro_key: None, derive_helpers: vec![],
        shared: false,
        cap_lints: false,
        test: false,
    };
    let out = dir.join("t");
    let mut s = zustc::session::Session::new(zustc::session::Options::default());
    let e = s.build_workspace(&[spec("lib", true, &[])], &out).err().unwrap_or_default();
    assert!(e.contains("lib.rs:3:13: unnecessary parentheses around assigned value"), "{e}");
    s.build_workspace(&[spec("dep", true, &[]), spec("main", false, &["dep"])], &out).unwrap();
    let (stdout, stderr, code) = run(&out.join("main"), &dir, 0);
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(stdout, "2\n");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Renamed dependencies (`extern=ALIAS=NAME`; a Cargo `common = { package = "crypto-common" }`, rustc's `--extern
/// common=..`): the dependent names the library otherwise in each of its modules (a fn, a type, a trait, `use
/// alias::..` of a module's item and of an item, `::alias::..`, in a module of another file), re-exports it (`pub use
/// common;`) and names it in `extern crate` (`extern crate lock_api_crate as la;`); a module of the library's own name
/// beside the renamed library (spin's `lock_api` with `lock_api_crate`); a bin's names, from a module of its own. The
/// output is rustc's
#[test]
fn renamed_dependencies_match_rustc() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_renamed_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let put = |p: &str, t: &str| {
        let f = dir.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, t).unwrap();
    };
    put(
        "cc/lib.rs",
        "pub mod hazmat;\npub struct Block(pub u32);\npub fn make(x: u32) -> Block {\n    Block(x * 2)\n}\npub mod inner {\n    pub fn hello() -> &'static str {\n        \"hello\"\n    }\n}\npub trait Tr {\n    fn get(&self) -> u32;\n}\nimpl Tr for Block {\n    fn get(&self) -> u32 {\n        self.0 + 1\n    }\n}\n",
    );
    put("cc/hazmat.rs", "pub struct State<T>(pub T);\npub fn state<T>(t: T) -> State<T> {\n    State(t)\n}\n");
    put(
        "lock_api/lib.rs",
        "pub unsafe trait RawMutex {\n    const INIT: Self;\n    fn lock(&self) -> u32;\n}\npub struct Mutex<R: RawMutex, T> {\n    pub raw: R,\n    pub data: T,\n}\nimpl<R: RawMutex, T: Copy> Mutex<R, T> {\n    pub fn get(&self) -> (u32, T) {\n        (self.raw.lock(), self.data)\n    }\n}\n",
    );
    put(
        "dig/lib.rs",
        "extern crate lock_api_crate as la;\npub use common;\npub use common::Block;\nmod sub;\n// (a module of the library's name: `lock_api` is this one, `lock_api_crate` the library)\npub mod lock_api {\n    pub type Mutex<T> = lock_api_crate::Mutex<crate::Raw, T>;\n    pub fn new<T>(data: T) -> Mutex<T> {\n        lock_api_crate::Mutex { raw: <crate::Raw as lock_api_crate::RawMutex>::INIT, data }\n    }\n}\npub struct Raw(pub u32);\nunsafe impl la::RawMutex for Raw {\n    const INIT: Self = Raw(100);\n    fn lock(&self) -> u32 {\n        self.0 + 1\n    }\n}\npub fn all() -> String {\n    let m = lock_api::new(7u8);\n    format!(\"{} {} {:?}\", sub::f(), common::make(1).0, m.get())\n}\n",
    );
    put(
        "dig/sub.rs",
        "use common::hazmat::State;\nuse common::inner::hello;\nuse common::Tr;\npub fn f() -> String {\n    let s: State<&str> = common::hazmat::state(\"st\");\n    let b: ::common::Block = common::make(3);\n    format!(\"{} {} {}\", hello(), b.get(), s.0)\n}\n",
    );
    put(
        "app/main.rs",
        "mod show {\n    use cc::Tr;\n    pub fn line() -> String {\n        let b: d::Block = cc::Block(9);\n        format!(\"{} {} {} {}\", d::all(), cc::make(5).0, d::common::inner::hello(), b.get())\n    }\n}\nfn main() {\n    println!(\"{}\", show::line());\n}\n",
    );
    put(
        "ws.txt",
        "lib crypto_common cc/lib.rs\nlib lock_api lock_api/lib.rs\nlib dig dig/lib.rs extern=common=crypto_common extern=lock_api_crate=lock_api\nbin app app/main.rs extern=d=dig extern=cc=crypto_common\n",
    );
    let crates = zustc::session::read_workspace(&dir.join("ws.txt")).unwrap();
    assert_eq!(crates[2].deps, ["crypto_common", "lock_api"]);
    let alias = |a: &str, n: &str| (a.to_string(), n.to_string());
    assert_eq!(crates[2].aliases, [alias("common", "crypto_common"), alias("lock_api_crate", "lock_api")]);
    let out = dir.join("target");
    let mut s = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
    s.build_workspace(&crates, &out).unwrap();
    let rs = dir.join("target_rustc");
    rustc_build(&crates, &rs);
    let a = run(&out.join("app"), &dir, 0);
    assert_eq!(a, run(&rs.join("app"), &dir, 0));
    assert_eq!(a.0, "hello 7 st 2 (101, 7) 10 hello 10\n");
    // (`extern=` with no crate)
    put("bad.txt", "lib crypto_common cc/lib.rs\nlib dig dig/lib.rs extern=common\n");
    let e = zustc::session::read_workspace(&dir.join("bad.txt")).err().unwrap_or_default();
    assert!(e.contains("expected `extern=ALIAS=NAME`"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `extern crate dep as serde;` at a library's root (serde_json's `extern crate serde_core as serde;`): the name is the
/// crate's in each of its modules, those of other files too (`use serde::de::{self, Unexpected};`, `serde::ser::Error`
/// in a path), and in a dependent's own root (`extern crate lib as l;` in a bin). The output is rustc's
#[test]
fn extern_crate_alias_reaches_modules_like_rustc() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_extern_alias_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let put = |p: &str, t: &str| {
        let f = dir.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, t).unwrap();
    };
    put(
        "dep/lib.rs",
        "pub mod de {\n    pub enum Unexpected<'a> {\n        Unit,\n        Str(&'a str),\n        Bool(bool),\n    }\n    pub trait Expected {\n        fn name(&self) -> &str;\n    }\n    pub trait Error: Sized {\n        fn custom(msg: &str) -> Self;\n        fn invalid_type(unexp: Unexpected, exp: &dyn Expected) -> Self {\n            let _ = unexp;\n            Self::custom(exp.name())\n        }\n    }\n}\npub mod ser {\n    pub trait Error: Sized {\n        fn custom(msg: &str) -> Self;\n    }\n}\n",
    );
    put("js/lib.rs", "extern crate dep as serde;\npub use crate::de::bad;\npub use crate::error::Error;\npub mod de;\npub mod error;\n");
    put(
        "js/de.rs",
        "use crate::error::Error;\nuse serde::de::{self, Expected, Unexpected};\nstruct Map;\nimpl Expected for Map {\n    fn name(&self) -> &str {\n        \"a map\"\n    }\n}\npub fn bad(n: u8) -> Error {\n    match n {\n        0 => de::Error::invalid_type(Unexpected::Unit, &Map),\n        1 => de::Error::invalid_type(Unexpected::Str(\"x\"), &Map),\n        2 => de::Error::invalid_type(Unexpected::Bool(true), &Map),\n        _ => <Error as serde::ser::Error>::custom(\"ser\"),\n    }\n}\n",
    );
    put(
        "js/error.rs",
        "use core::fmt::{self, Display};\nuse serde::{de, ser};\npub struct Error(pub String);\nimpl de::Error for Error {\n    fn custom(msg: &str) -> Error {\n        Error(msg.to_string())\n    }\n    fn invalid_type(unexp: de::Unexpected, exp: &dyn de::Expected) -> Self {\n        Error(format!(\"invalid type: {}, expected {}\", JsonUnexpected(unexp), exp.name()))\n    }\n}\nimpl ser::Error for Error {\n    fn custom(msg: &str) -> Error {\n        Error(format!(\"ser: {msg}\"))\n    }\n}\nstruct JsonUnexpected<'a>(de::Unexpected<'a>);\nimpl<'a> Display for JsonUnexpected<'a> {\n    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {\n        match self.0 {\n            de::Unexpected::Unit => formatter.write_str(\"null\"),\n            de::Unexpected::Str(s) => write!(formatter, \"string {:?}\", s),\n            de::Unexpected::Bool(b) => write!(formatter, \"bool {}\", b),\n        }\n    }\n}\n",
    );
    put(
        "app/main.rs",
        "extern crate js as json;\nmod show {\n    pub fn line(n: u8) -> String {\n        json::bad(n).0\n    }\n}\nfn main() {\n    for n in 0..4 {\n        println!(\"{}\", show::line(n));\n    }\n    let e: json::Error = json::de::bad(0);\n    println!(\"{}\", e.0.len());\n}\n",
    );
    put("ws.txt", "lib dep dep/lib.rs\nlib js js/lib.rs dep\nbin app app/main.rs js\n");
    let crates = zustc::session::read_workspace(&dir.join("ws.txt")).unwrap();
    let out = dir.join("target");
    let mut s = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
    s.build_workspace(&crates, &out).unwrap();
    let rs = dir.join("target_rustc");
    rustc_build(&crates, &rs);
    let a = run(&out.join("app"), &dir, 0);
    assert_eq!(a, run(&rs.join("app"), &dir, 0));
    assert_eq!(a.0, "invalid type: null, expected a map\ninvalid type: string \"x\", expected a map\ninvalid type: bool true, expected a map\nser: ser\n34\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn changing_a_raw_extern_crate_alias_rebuilds_its_users() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_raw_alias_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let put = |name, source| std::fs::write(dir.join(name), source).unwrap();
    put("dep_a.rs", "pub fn value() -> u32 { 11 }");
    put("dep_b.rs", "pub fn value() -> u32 { 22 }");
    put("main.rs", "fn main() { println!(\"{}\", bridge::child::value::<u32>()); }");
    put("child.rs", "pub fn value<T>() -> u32 { api::value() }");
    put("bridge.rs", "extern crate dep_a as r#api; pub mod child;");
    put("ws.txt", "lib dep_a dep_a.rs\nlib dep_b dep_b.rs\nlib bridge bridge.rs dep_a dep_b\nbin app main.rs bridge\n");
    let crates = zustc::session::read_workspace(&dir.join("ws.txt")).unwrap();
    let out = dir.join("target");
    let mut session = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
    for (source, stdout) in [
        ("extern crate dep_a as r#api; pub mod child;", "11\n"),
        ("extern crate dep_b as r#api; pub mod child;", "22\n"),
    ] {
        put("bridge.rs", source);
        session.build_workspace(&crates, &out).unwrap();
        assert_eq!(run(&out.join("app"), &dir, 0), (stdout.into(), String::new(), Some(0)));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn builtin_string_parse_preserved_with_workspace_trait_scopes() {
    let (got, want) = zustc_and_rustc(
        "string_parse_with_trait_scopes",
        &[
            ("lib.rs", r#"mod first { pub trait Other {} }
mod second { pub trait Other {} }

pub trait Parser {
    fn parse(self, value: u8) -> u8;
}
impl<F: FnOnce(u8) -> u8> Parser for F {
    fn parse(self, value: u8) -> u8 { self(value) }
}
pub fn read(text: &str) -> u8 {
    let number: u8 = text.parse().unwrap();
    let parse = |byte: u8| byte + 1;
    number + parse.parse(2)
}
"#),
            ("app.rs", r#"fn main() { println!("{}", parser::read("42")); }
"#),
            ("ws.txt", "lib parser lib.rs\nbin app app.rs parser\n"),
        ],
    );
    assert_eq!(want, "45\n");
    assert_eq!(got, want);
}

/// A workspace's crates built by rustc into rs, as zustc builds them: `--extern` for each dependency, a renamed one
/// under its name (`--extern common=libcrypto_common.rlib`)
fn rustc_build(crates: &[zustc::session::CrateSpec], rs: &Path) {
    std::fs::create_dir_all(rs).unwrap();
    let rlib = |n: &str| rs.join(format!("lib{n}.rlib"));
    for c in crates {
        let mut cmd = Command::new("rustc");
        cmd.arg("--edition").arg(c.edition.unwrap_or(2021).to_string()).args(["-Awarnings", "--crate-name", &c.name]).arg(&c.root).arg("-L").arg(rs);
        if c.lib {
            cmd.args(["--crate-type", "rlib"]).arg("-o").arg(rlib(&c.name));
        } else {
            cmd.arg("-o").arg(rs.join(&c.name));
        }
        for d in c.deps.iter().filter(|d| !c.aliases.iter().any(|x| x.1 == **d)) {
            cmd.arg("--extern").arg(format!("{d}={}", rlib(d).display()));
        }
        for (a, n) in &c.aliases {
            cmd.arg("--extern").arg(format!("{a}={}", rlib(n).display()));
        }
        let o = cmd.output().unwrap();
        assert!(o.status.success(), "rustc {}: {}", c.name, String::from_utf8_lossy(&o.stderr));
    }
}

/// The files (with `ws.txt`) built by zustc and by rustc: what the bin `app` prints in each
fn zustc_and_rustc(name: &str, files: &[(&str, &str)]) -> (String, String) {
    let dir = std::env::temp_dir().join(format!("zustc_ws_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (p, t) in files {
        let f = dir.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, t).unwrap();
    }
    let crates = zustc::session::read_workspace(&dir.join("ws.txt")).unwrap();
    let out = dir.join("target");
    let mut s = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
    let built = s.build_workspace(&crates, &out);
    rustc_build(&crates, &dir.join("target_rustc"));
    let want = run(&dir.join("target_rustc/app"), &dir, 0).0;
    let got = match built {
        Ok(_) => run(&out.join("app"), &dir, 0).0,
        Err(e) => format!("zustc: {e}"),
    };
    let _ = std::fs::remove_dir_all(&dir);
    (got, want)
}

#[test]
fn array_iterator_selects_collect_impl_from_dependency() {
    let (actual, expected) = zustc_and_rustc(
        "array_iterator_collect_impl",
        &[
            ("ws.txt", "lib stream stream.rs edition=2021\nbin app app.rs stream edition=2021\n"),
            ("stream.rs", r#"
pub struct Tree(pub String);
pub struct Stream(pub String);

impl core::str::FromStr for Stream {
    type Err = ();
    fn from_str(text: &str) -> Result<Self, Self::Err> { Ok(Self(text.to_string())) }
}

impl FromIterator<Tree> for Stream {
    fn from_iter<I: IntoIterator<Item = Tree>>(items: I) -> Self {
        for tree in items {
            return Self(tree.0);
        }
        Self(String::new())
    }
}

impl FromIterator<Stream> for Stream {
    fn from_iter<I: IntoIterator<Item = Stream>>(items: I) -> Self {
        let mut output = String::new();
        for stream in items {
            output.push_str(&stream.0);
        }
        Self(output)
    }
}
"#),
            ("app.rs", r#"
use stream::Stream;

fn collect_streams() -> Result<Stream, ()> {
    let first = "a".parse::<Stream>()?;
    let second = "b".parse::<Stream>()?;
    Ok(IntoIterator::into_iter([first, second]).collect())
}

fn main() {
    println!("{}", collect_streams().unwrap().0);
}
"#),
        ],
    );
    assert_eq!(expected, "ab\n");
    assert_eq!(actual, expected);
}

#[test]
fn iterator_supertrait_vtable_is_shared_across_crates() {
    let (got, want) = zustc_and_rustc(
        "iterator_supertrait_vtable",
        &[
            ("ws.txt", "lib counter counter.rs edition=2021\nbin app app.rs counter edition=2021\n"),
            ("counter.rs", r#"
pub trait Both: Iterator<Item = u32> + DoubleEndedIterator + ExactSizeIterator {}
impl<T: Iterator<Item = u32> + DoubleEndedIterator + ExactSizeIterator> Both for T {}
pub fn counter() -> Box<dyn Both> { Box::new(vec![11u32, 22u32].into_iter()) }
"#),
            ("app.rs", r#"
fn main() {
    let mut iter = counter::counter();
    println!("{:?} {:?} {:?}", iter.next_back(), iter.next(), iter.next());
}
"#),
        ],
    );
    assert_eq!(got, want);
}

#[test]
fn reference_type_argument_uses_supertrait_method() {
    let (got, want) = zustc_and_rustc(
        "reference_supertrait_method",
        &[
            ("lib.rs", r#"pub struct Table<T>(pub T);

mod keys {
    use crate::Table;

    pub trait Key: Lookup {}

    pub trait Lookup {
        fn find<T>(&self, table: &Table<T>) -> Option<(usize, usize)>;
    }

    impl Key for &str {}

    impl Lookup for &str {
        fn find<T>(&self, table: &Table<T>) -> Option<(usize, usize)> {
            let _ = table;
            (!self.is_empty()).then_some((0, 0))
        }
    }
}

impl<T> Table<T> {
    pub fn get_mut<K>(&mut self, key: K) -> Option<&mut T>
    where
        K: keys::Key,
    {
        match key.find(self) {
            Some((_, _)) => Some(&mut self.0),
            None => None,
        }
    }

    pub fn find(&self, offset: u32) -> u32 {
        offset
    }
}
"#),
            ("app.rs", r#"fn main() {
    let mut table = store::Table(String::from("value"));
    table.get_mut("key").unwrap().push('!');
    let offset = "word".find("or").unwrap();
    println!("{} {} {}", table.0, table.find(8), offset);
}
"#),
            ("ws.txt", "lib store lib.rs\nbin app app.rs store\n"),
        ],
    );
    assert_eq!(want, "value! 8 1\n");
    assert_eq!(got, want);
}

/// `::common::..` is the renamed dependency past a module `common` of the crate's own (edition 2018 on): in a `use` of an
/// item, of the crate itself (`as c`) and of its module (`as i`), and in an expression; `common::..` is the module
#[test]
fn renamed_dependency_absolute_paths_past_a_module_of_its_name() {
    let (got, want) = zustc_and_rustc(
        "renamed_abs",
        &[
            ("cc.rs", "pub fn make() -> u32 {\n    1\n}\npub mod inner {\n    pub fn hi() -> u32 {\n        3\n    }\n}\n"),
            (
                "dig.rs",
                "mod common {\n    pub fn make() -> u32 {\n        2\n    }\n}\nuse ::common::make;\nuse ::common as c;\nuse ::common::inner as i;\npub fn f() -> u32 {\n    i::hi() * 10000 + make() * 1000 + ::common::make() * 100 + c::make() * 10 + common::make()\n}\n",
            ),
            ("app.rs", "fn main() {\n    println!(\"{}\", dig::f());\n}\n"),
            ("ws.txt", "lib cc cc.rs\nlib dig dig.rs extern=common=cc\nbin app app.rs dig\n"),
        ],
    );
    assert_eq!(want, "31112\n");
    assert_eq!(got, want);
}

/// A dependency's macro (quote's `quote!` on proc-macro2): its `$crate` is that crate, by its name, also in a match
/// arm after `=>` (`Some(_x) => $crate::__private::RepInterp(_x)`) and through its alias of another crate's type
/// (`$crate::__private::TokenStream::new()`). And a crate's trait impl for another crate's type, with a method of the
/// name of the type's inherent one (quote's `IdentFragment::span` for proc-macro2's `Ident::span`): a symbol each,
/// the same in every crate's build
#[test]
fn dependency_macro_crate_paths_and_foreign_trait_impls() {
    let (got, want) = zustc_and_rustc(
        "dep_macro_paths",
        &[
            (
                "inner.rs",
                "#[derive(Debug, Default)]\npub struct TokenStream(pub Vec<u8>);\nimpl TokenStream {\n    pub fn new() -> TokenStream {\n        TokenStream(vec![])\n    }\n}\npub struct Ident(pub u32);\nimpl Ident {\n    pub fn span(&self) -> u32 {\n        self.0 + 1\n    }\n}\n",
            ),
            (
                "outer.rs",
                "pub mod __private {\n    pub type TokenStream = inner::TokenStream;\n    pub struct Wrap<T>(pub T);\n    pub fn push(s: &mut TokenStream, b: u8) {\n        s.0.push(b);\n    }\n}\npub trait Frag {\n    fn span(&self) -> Option<u32>;\n}\nimpl Frag for inner::Ident {\n    fn span(&self) -> Option<u32> {\n        Some(inner::Ident::span(self) * 10)\n    }\n}\npub fn both(i: &inner::Ident) -> (u32, Option<u32>) {\n    (i.span(), Frag::span(i))\n}\n#[macro_export]\nmacro_rules! mk {\n    ($($x:expr),*) => {{\n        let mut _s = $crate::__private::TokenStream::new();\n        let mut it = vec![$($x),*].into_iter();\n        loop {\n            let w = match it.next() {\n                Some(_x) => $crate::__private::Wrap(_x),\n                None => break,\n            };\n            $crate::__private::push(&mut _s, w.0);\n        }\n        _s\n    }};\n}\n",
            ),
            (
                "app.rs",
                "use outer::Frag;\nfn main() {\n    let t = outer::mk!(7u8, 8);\n    println!(\"{:?}\", t);\n    let i = inner::Ident(4);\n    println!(\"{} {:?} {:?}\", inner::Ident::span(&i), Frag::span(&i), outer::both(&i));\n}\n",
            ),
            ("ws.txt", "lib inner inner.rs\nlib outer outer.rs inner\nbin app app.rs outer inner\n"),
        ],
    );
    assert_eq!(want, "TokenStream([7, 8])\n5 Some(50) (5, Some(50))\n");
    assert_eq!(got, want);
}

#[test]
fn dependency_macro_paths_allow_whitespace_after_dollar() {
    let (got, want) = zustc_and_rustc(
        "spaced_macro_crate_path",
        &[
            ("dep.rs", r#"
pub mod hidden {
    pub fn value() -> u8 { 17 }
}
#[macro_export]
macro_rules! make {
    () => { ($ /* separated tokens */ crate::hidden::value(), "$crate") };
}
"#),
            ("app.rs", r#"
mod hidden {
    pub fn value() -> u8 { 99 }
}
fn main() {
    let (value, text) = dep::make!();
    println!("{} {} {}", value, text, hidden::value());
}
"#),
            ("ws.txt", "lib dep dep.rs\nbin app app.rs dep\n"),
        ],
    );
    assert_eq!(want, "17 $crate 99\n");
    assert_eq!(got, want);
}

/// An exported macro can be invoked through either spelling of a dependency. Its
/// `$crate` must reach the defining module even when both callers define their own `m`.
#[test]
fn exported_macro_uses_defining_crate_with_a_renamed_dependency() {
    let (got, want) = zustc_and_rustc(
        "renamed_macro_defining_crate",
        &[
            ("lib1.rs", "pub mod m { pub fn f() -> u8 { 7 } }\n#[macro_export] macro_rules! call { () => { $crate::m::f() } }"),
            ("direct.rs", "mod m { pub fn f() -> u8 { 11 } }\npub fn result() -> (u8, u8) { (lib1::call!(), m::f()) }"),
            ("app.rs", "mod m { pub fn f() -> u8 { 19 } }\nfn main() { println!(\"{:?} {} {}\", direct::result(), aliased::call!(), m::f()); }"),
            ("ws.txt", "lib lib1 lib1.rs\nlib direct direct.rs lib1\nbin app app.rs direct extern=aliased=lib1\n"),
        ],
    );
    assert_eq!(want, "(7, 11) 7 19\n");
    assert_eq!(got, want);
}

#[test]
fn generated_macro_exports_survive_workspace_cache_hits() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_generated_exports_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let put = |name: &str, source: &str| std::fs::write(dir.join(name), source).unwrap();
    put("provider.rs", r#"
pub fn base() -> u32 { 40 }

#[macro_export]
macro_rules! add_base {
    ($value:expr) => { $crate::base() + $value };
}

macro_rules! define_macro {
    ($name:ident) => {
        #[macro_export]
        macro_rules! $name {
            ($value:expr) => { $crate::add_base!($value) };
        }
    };
}
define_macro!(generated);

macro_rules! forward {
    ($($tokens:tt)*) => { $($tokens)* };
}

forward! {
    #[macro_export]
    macro_rules! forwarded {
        ($value:expr) => { ($crate::base() + $value, "$crate") };
    }
}
"#);
    put("ws.txt", "lib provider provider.rs\nbin app app.rs provider\n");
    let crates = zustc::session::read_workspace(&dir.join("ws.txt")).unwrap();
    let out = dir.join("target");
    let rustc_out = dir.join("rustc");
    for value in [2, 3] {
        put("app.rs", &format!("fn base() -> u32 {{ 100 }}\nfn main() {{ println!(\"{{}} {{:?}}\", provider::generated!({value}), provider::forwarded!({value})); }}"));
        let mut session = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
        session.build_workspace(&crates, &out).unwrap();
        rustc_build(&crates, &rustc_out);
        assert_eq!(run(&out.join("app"), &dir, 0), run(&rustc_out.join("app"), &dir, 0));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn nested_standard_crate_reexports_resolve_across_crates() {
    let (got, want) = zustc_and_rustc(
        "nested_standard_crate_reexports",
        &[
            ("shim.rs", r#"#[doc(hidden)]
pub mod __private {
    pub use core;
}

#[macro_export]
macro_rules! forward_fmt {
    ($value:expr, $formatter:expr) => {{
        $crate::__private::core::fmt::Display::fmt($value, $formatter)
    }};
}

pub mod aliases {
    pub mod core {
        pub fn local_value() -> u8 { 9 }
    }

    pub use ::core as external;
    pub use core as local;
}
"#),
            ("app.rs", r#"use std::fmt::{Debug, Display, Formatter};

struct Word;

impl Display for Word {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str("word")
    }
}

impl Debug for Word {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        shim::forward_fmt!(self, f)
    }
}

fn main() {
    let size = ::shim::__private::core::mem::size_of::<u32>();
    let external = shim::aliases::external::mem::size_of::<u64>();
    let local = shim::aliases::local::local_value();
    println!("{:?} {} {} {}", Word, size, external, local);
}
"#),
            ("ws.txt", "lib shim shim.rs\nbin app app.rs shim\n"),
        ],
    );
    assert_eq!(want, "word 4 8 9\n");
    assert_eq!(got, want);
}

#[test]
fn reexports_of_modules_through_dependency_aliases() {
    let (got, want) = zustc_and_rustc(
        "modules_through_dependency_aliases",
        &[
            ("numbers.rs", r#"mod generated {
    pub mod constants { pub type Small = u16; }
}
pub use crate::generated::constants;
"#),
            ("wrapper.rs", r#"pub use numbers;
"#),
            ("common.rs", r#"pub use wrapper::numbers;
"#),
            ("consumer.rs", r#"pub use common::{numbers, numbers::constants};
"#),
            ("app.rs", r#"use consumer::constants::Small;
fn main() {
    let number: Small = 513;
    println!("{}", number);
}
"#),
            ("ws.txt", r#"lib numbers numbers.rs
lib wrapper wrapper.rs numbers
lib common common.rs wrapper
lib consumer consumer.rs common
bin app app.rs consumer
"#),
        ],
    );
    assert_eq!(want, "513\n");
    assert_eq!(got, want);
}

/// A dependency a library exports as it is, `pub extern crate ga;` (addr2line's `pub extern crate gimli;`): a dependent
/// reaches its items through the library, in a path and through an alias of it (backtrace's `use addr2line::gimli;`
/// and `use self::gimli::read::EndianSlice;`), and the library itself through `crate::ga`
#[test]
fn dependency_exported_by_pub_extern_crate() {
    let (got, want) = zustc_and_rustc(
        "pub_extern_crate",
        &[
            ("ga.rs", r#"pub mod read {
    mod slice {
        pub struct Slice<'a, E> { pub data: &'a [u8], pub endian: E }
        impl<'a, E> Slice<'a, E> {
            pub fn new(data: &'a [u8], endian: E) -> Self { Slice { data, endian } }
        }
        impl<'a, E: Copy> super::Reader for Slice<'a, E> {
            fn len(&self) -> usize { self.data.len() }
        }
    }
    pub use self::slice::*;
    pub trait Reader { fn len(&self) -> usize; }
}
pub use read::*;
#[derive(Clone, Copy)]
pub struct Native;
"#),
            ("ad.rs", r#"pub extern crate ga;
use ga::Reader;
pub struct Context<R: Reader> { r: R }
impl<R: Reader> Context<R> {
    pub fn new(r: R) -> Self { Context { r } }
    pub fn size(&self) -> usize { self.r.len() }
}
pub fn own() -> usize { crate::ga::Slice::new(&[1], crate::ga::Native).len() }
"#),
            ("app.rs", r#"mod sym {
    use self::gimli::Native as Endian;
    use self::gimli::read::Slice;
    use ad::ga as gimli;
    use ad::ga::Reader;
    struct Context<'a> { dwarf: ad::Context<Slice<'a, Endian>> }
    pub fn go(data: &[u8]) -> usize {
        let cx = Context { dwarf: ad::Context::new(Slice::new(data, Endian)) };
        cx.dwarf.size() * 10 + ad::ga::read::Slice::new(&data[1..], ad::ga::Native).len()
    }
}
fn main() {
    println!("{} {}", sym::go(&[1, 2, 3]), ad::own());
}
"#),
            ("ws.txt", "lib ga ga.rs edition=2021\nlib ad ad.rs ga edition=2021\nbin app app.rs ad edition=2021\n"),
        ],
    );
    assert_eq!(want, "32 1\n");
    assert_eq!(got, want);
}

/// A dependency's generic body, instantiated in the root crate's program, whose module imports bytes' Buf alone:
/// `(&mut self.buf).chain(frame)` of a `Cursor<Vec<u8>>`, which is a std Read too, is Buf::chain (`impl<T: Buf +
/// ?Sized> Buf for &mut T`), not std's Read::chain beside it, which the root crate's imports give the prelude, nor
/// the blanket AsyncReadExt's (h2's framed_write.rs in tonic's and reqwest's programs)
#[test]
fn buf_chain_of_a_cursor_in_a_dependency_beside_std_read() {
    let (got, want) = zustc_and_rustc(
        "buf_chain_cursor",
        &[
            ("bytes.rs", r#"pub trait Buf {
    fn remaining(&self) -> usize;
    fn chain<U: Buf>(self, next: U) -> Chain<Self, U> where Self: Sized { Chain { a: self, b: next } }
}
pub struct Chain<T, U> { pub a: T, pub b: U }
impl<T: Buf, U: Buf> Buf for Chain<T, U> {
    fn remaining(&self) -> usize { self.a.remaining() + self.b.remaining() }
}
impl<T: Buf + ?Sized> Buf for &mut T {
    fn remaining(&self) -> usize { (**self).remaining() }
}
impl<T: AsRef<[u8]>> Buf for std::io::Cursor<T> {
    fn remaining(&self) -> usize { self.get_ref().as_ref().len() - self.position() as usize }
}
"#),
            ("tokio.rs", r#"pub mod io {
    pub trait AsyncRead { fn poll(&mut self) -> usize; }
    pub struct Chain<T, U> { pub a: T, pub b: U }
    pub trait AsyncReadExt: AsyncRead {
        fn chain<R: AsyncRead>(self, next: R) -> Chain<Self, R> where Self: Sized { Chain { a: self, b: next } }
    }
    impl<R: AsyncRead + ?Sized> AsyncReadExt for R {}
    impl<T: AsRef<[u8]> + Unpin> AsyncRead for std::io::Cursor<T> {
        fn poll(&mut self) -> usize { 0 }
    }
    impl<T: AsyncRead + ?Sized + Unpin> AsyncRead for &mut T {
        fn poll(&mut self) -> usize { (**self).poll() }
    }
}
"#),
            ("h2.rs", r#"use bytes::Buf;
use std::io::Cursor;
use tokio::io::AsyncRead;
pub struct Prioritized<B> { inner: B }
impl<B: Buf> Buf for Prioritized<B> {
    fn remaining(&self) -> usize { self.inner.remaining() }
}
pub struct Payload(pub Vec<u8>);
impl Buf for Payload {
    fn remaining(&self) -> usize { self.0.len() }
}
pub struct FramedWrite<B> { buf: Cursor<Vec<u8>>, next: Option<Prioritized<B>> }
impl<B: Buf> FramedWrite<B> {
    pub fn new(b: B) -> Self {
        FramedWrite { buf: Cursor::new(vec![1u8, 2, 3]), next: Some(Prioritized { inner: b }) }
    }
    pub fn flush(&mut self) -> usize {
        match self.next {
            Some(ref mut frame) => (&mut self.buf).chain(frame).remaining(),
            None => self.buf.remaining(),
        }
    }
}
pub fn poll<R: AsyncRead>(r: &mut R) -> usize { r.poll() }
"#),
            ("app.rs", r#"use std::io::Read;
use tokio::io::AsyncReadExt;
struct Zeros;
impl tokio::io::AsyncRead for Zeros {
    fn poll(&mut self) -> usize { 7 }
}
fn main() {
    let c = Zeros.chain(std::io::Cursor::new(vec![1u8]));
    let mut s = String::new();
    (&b"ab"[..]).chain(&b"c"[..]).read_to_string(&mut s).unwrap();
    let mut w = h2::FramedWrite::new(h2::Payload(vec![4, 5]));
    println!("{} {} {} {}", w.flush(), c.b.into_inner().len(), s, h2::poll(&mut Zeros));
}
"#),
            ("ws.txt", "lib bytes bytes.rs edition=2021\nlib tokio tokio.rs edition=2021\nlib h2 h2.rs bytes tokio edition=2021\nbin app app.rs h2 tokio edition=2021\n"),
        ],
    );
    assert_eq!(want, "5 1 abc 7\n");
    assert_eq!(got, want);
}

/// A fn of the renamed dependency's name does not hide it: the fn is a value, `common::..` a path from a type or module
#[test]
fn renamed_dependency_beside_a_fn_of_its_name() {
    let (got, want) = zustc_and_rustc(
        "renamed_fn",
        &[
            ("cc.rs", "pub fn make() -> u32 {\n    1\n}\n"),
            ("dig.rs", "fn common() -> u32 {\n    5\n}\npub fn f() -> u32 {\n    common::make() * 10 + common()\n}\n"),
            ("app.rs", "fn main() {\n    println!(\"{}\", dig::f());\n}\n"),
            ("ws.txt", "lib cc cc.rs\nlib dig dig.rs extern=common=cc\nbin app app.rs dig\n"),
        ],
    );
    assert_eq!(want, "15\n");
    assert_eq!(got, want);
}

/// A module of the renamed dependency's name shadows it where it is in scope, also for a path through the module's
/// re-export (`common::inner` with `pub use crate::local::inner;` in it); a module beneath does not see it
#[test]
fn renamed_dependency_shadowed_by_a_module_that_reexports() {
    let (got, want) = zustc_and_rustc(
        "renamed_shadow",
        &[
            ("cc.rs", "pub mod inner {\n    pub fn make() -> u32 {\n        1\n    }\n}\n"),
            (
                "dig.rs",
                "mod local {\n    pub mod inner {\n        pub fn make() -> u32 {\n            2\n        }\n    }\n}\nmod common {\n    pub use crate::local::inner;\n}\nmod sub {\n    pub fn g() -> u32 {\n        common::inner::make()\n    }\n}\npub fn f() -> u32 {\n    common::inner::make() * 10 + sub::g()\n}\n",
            ),
            ("app.rs", "fn main() {\n    println!(\"{}\", dig::f());\n}\n"),
            ("ws.txt", "lib cc cc.rs\nlib dig dig.rs extern=common=cc\nbin app app.rs dig\n"),
        ],
    );
    assert_eq!(want, "21\n");
    assert_eq!(got, want);
}

/// A name another crate gives a dependency is that crate's alone: the bin names `other` `common`, and a generic fn of
/// `dig`, which depends on the crate `common` and which the bin instantiates, still means `common` by `::common::..` and
/// by `common::..`
#[test]
fn renamed_dependency_of_a_bin_does_not_reach_a_library() {
    let (got, want) = zustc_and_rustc(
        "renamed_leak",
        &[
            ("common.rs", "pub fn make() -> u32 {\n    1\n}\n"),
            ("other.rs", "pub fn make() -> u32 {\n    2\n}\n"),
            ("dig.rs", "pub fn f<T>() -> u32 {\n    ::common::make() * 10 + common::make()\n}\n"),
            ("app.rs", "fn main() {\n    println!(\"{} {}\", dig::f::<u8>(), common::make());\n}\n"),
            ("ws.txt", "lib common common.rs\nlib other other.rs\nlib dig dig.rs common\nbin app app.rs dig extern=common=other\n"),
        ],
    );
    assert_eq!(want, "11 2\n");
    assert_eq!(got, want);
}

#[test]
fn unrenamed_dependency_is_visible_beside_a_crate_root_module() {
    let (got, want) = zustc_and_rustc(
        "unrenamed_extern_prelude",
        &[
            ("support.rs", "pub struct Value(pub u32); pub fn value() -> Value { Value(11) }"),
            ("consumer.rs", r#"
                pub mod support {
                    use support::{value, Value};
                    pub fn result() -> Value { value() }
                    pub fn local() -> u32 { 20 }
                }
                pub fn f() -> u32 {
                    crate::support::result().0 + support::local()
                }
                mod nested {
                    mod support {
                        pub fn local() -> u32 { 40 }
                    }
                    pub fn local() -> u32 { support::local() }
                }
                pub fn shadowed() -> u32 { nested::local() }
            "#),
            ("app.rs", "fn main() { println!(\"{} {}\", consumer::f(), consumer::shadowed()); }"),
            ("ws.txt", "lib support support.rs\nlib consumer consumer.rs support\nbin app app.rs consumer\n"),
        ],
    );
    assert_eq!(want, "31 40\n");
    assert_eq!(got, want);
}

/// Only a dependency's renamed dependency changes (`chosen=a` to `chosen=b`, the texts the same): its generic fn, which
/// the bin instantiates, names the other crate now, so the bin is compiled again though the items it reaches are the same
#[test]
fn a_dependency_renaming_another_crate_recompiles_its_users() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_renamed_fp_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let put = |p: &str, t: &str| std::fs::write(dir.join(p), t).unwrap();
    put("a.rs", "pub fn val() -> u32 {\n    1\n}\n");
    put("b.rs", "pub fn val() -> u32 {\n    2\n}\n");
    put("middle.rs", "pub fn get<T>() -> u32 {\n    chosen::val()\n}\n");
    put("app.rs", "fn main() {\n    println!(\"{}\", middle::get::<u8>());\n}\n");
    let out = dir.join("target");
    for (alias, want) in [("a", "1\n"), ("b", "2\n"), ("a", "1\n")] {
        put("ws.txt", &format!("lib a a.rs\nlib b b.rs\nlib middle middle.rs a b extern=chosen={alias}\nbin app app.rs middle\n"));
        let crates = zustc::session::read_workspace(&dir.join("ws.txt")).unwrap();
        let mut s = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
        s.build_workspace(&crates, &out).unwrap();
        assert_eq!(run(&out.join("app"), &dir, 0).0, want, "chosen={alias}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A crate's own items that zustc lost (#254). The flattening renames every item of a crate (`rng__u32`), and
/// - a fn named like a primitive type (getrandom's `pub fn u32() -> Result<u32, Error>`, fastrand's macro-made `u8`
///   that the root's `pub use global_rng::*;` brings) took the type `u32`, a number's suffix (`0u8`) and `u32::MAX`
///   with it;
/// - `self` first in a `use` tree (`use crate::unicode::Sign::{self, Minus}`, num-bigint) brings the enum, and a path in
///   a tree's braces (`pub use crate::{hir::visitor::visit, unicode::Sign as S};` beside `use crate::unicode;`,
///   regex-syntax) goes on from the tree's prefix;
/// - a macro's body that passes `*self => $i` to another macro (num-traits) keeps its `self`.
/// The expected output is rustc's
#[test]
fn crate_items_named_like_primitives_and_use_trees() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_254_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let put = |p: &str, t: &str| {
        let f = dir.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, t).unwrap();
    };
    put(
        "rng/lib.rs",
        r#"mod global_rng;
pub mod hir;
mod unicode;
pub use global_rng::*;

#[derive(Debug)]
pub struct Error(u8);

pub fn u32() -> Result<u32, Error> {
    if u8(1..3) == 2 { Ok(u32::MAX) } else { Err(Error(0u8)) }
}

pub fn show() -> String {
    let c = 0x41u8 as char;
    format!("{c} {:?} {:?} {}", u32(), char('c'), u16(0..7))
}
"#,
    );
    put(
        "rng/global_rng.rs",
        r#"macro_rules! integer {
    ($t:tt) => {
        pub fn $t(range: core::ops::Range<$t>) -> $t {
            range.end - 1 as $t
        }
    };
}

integer!(u8);
integer!(u16);

pub fn char(c: char) -> char {
    if c > 'z' { 0u8 as char } else { c }
}
"#,
    );
    put(
        "rng/unicode.rs",
        r#"#[derive(Debug)]
pub struct CaseFoldError(());

#[derive(Clone, Copy, Debug)]
pub enum Sign {
    Minus,
    Plus,
}

pub fn fold(n: u8) -> Result<u8, CaseFoldError> {
    if n > 3 { Err(CaseFoldError(())) } else { Ok(n) }
}
"#,
    );
    put(
        "rng/hir.rs",
        r#"use crate::unicode;
use crate::unicode::Sign::{self, Minus, Plus};

pub use crate::unicode::CaseFoldError;
pub use crate::{hir::visitor::visit, unicode::Sign as S};

mod visitor {
    pub fn visit(n: u8) -> u8 {
        n * 2
    }
}

pub trait ToInt {
    fn to_i8(&self) -> Option<i8>;
}

macro_rules! unchecked {
    ($float:expr => $int:ty) => {
        $float as $int
    };
}

macro_rules! impl_to_int {
    ($f:ident : $(fn $method:ident -> $i:ident;)*) => {
        impl ToInt for $f {
            $(
                fn $method(&self) -> Option<$i> {
                    if *self < 128.0 { Some(unchecked!(*self => $i)) } else { None }
                }
            )*
        }
    };
}

impl_to_int!(f32: fn to_i8 -> i8;);

pub fn fold(n: u8) -> core::result::Result<Sign, CaseFoldError> {
    unicode::fold(visit(n)).map(|x| if x > 1 { Plus } else { Minus })
}

pub fn flip(s: S) -> Sign {
    match s {
        Sign::Minus => Plus,
        Sign::Plus => Minus,
    }
}
"#,
    );
    put(
        "app/main.rs",
        r#"use rng::hir::ToInt;

fn main() {
    println!("{}", rng::show());
    println!("{:?} {:?} {:?}", rng::hir::fold(1), rng::hir::fold(2).is_err(), rng::hir::flip(rng::hir::S::Plus));
    println!("{:?} {:?} {}", 3.5f32.to_i8(), 200.0f32.to_i8(), rng::u8(4..9));
}
"#,
    );
    let spec = |name: &str, root: &str, deps: &[&str]| zustc::session::CrateSpec {
        name: name.to_string(),
        root: dir.join(root),
        display: root.to_string(),
        lib: deps.is_empty(),
        edition: None,
        deps: deps.iter().map(|d| d.to_string()).collect(),
        aliases: vec![],
        features: vec![],
        exe: (!deps.is_empty()).then(|| name.to_string()),
        cfgs: vec![],
        env: vec![],
        native_archives: vec![],
        proc_macro: None,
        proc_macro_key: None, derive_helpers: vec![],
        shared: false,
        cap_lints: false,
        test: false,
    };
    let out = dir.join("t");
    // (no forked workers: the other tests of this file run in threads beside this one)
    let mut s = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
    s.build_workspace(&[spec("rng", "rng/lib.rs", &[]), spec("app", "app/main.rs", &["rng"])], &out).unwrap();
    let (got, err, code) = run(&out.join("app"), &dir, 0);
    assert_eq!((got.as_str(), code), ("A Ok(4294967295) 'c' 6\nOk(Plus) true Minus\nSome(3) None 8\n", Some(0)), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A leading `::` path whose first segment names no crate or module is an item of its crate's root, as in 2015: in a
/// dependency, that crate's root (where its items are renamed for the build), not the root of the build, which has
/// items of the names too (CodeRabbit on #224). (zustc's alone: rustc reads these crates as 2021, where `::E` is a
/// crate's name)
#[test]
fn leading_colons_in_a_dependency_name_its_own_root() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_leading_colons_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let files = [
        ("dep.rs", "pub enum E {\n    V(u32),\n    W,\n}\npub fn f() -> u32 {\n    5\n}\npub fn get() -> u32 {\n    match ::E::V(3) {\n        ::E::V(n) => n + ::f(),\n        ::E::W => 0,\n    }\n}\n"),
        ("app.rs", "enum E {\n    X,\n}\nfn f() -> u32 {\n    100\n}\nfn main() {\n    let _ = E::X;\n    println!(\"{} {}\", dep::get(), f());\n}\n"),
        ("ws.txt", "lib dep dep.rs\nbin app app.rs dep\n"),
    ];
    for (p, t) in files {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(p), t).unwrap();
    }
    let crates = zustc::session::read_workspace(&dir.join("ws.txt")).unwrap();
    let out = dir.join("target");
    let mut s = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
    let built = s.build_workspace(&crates, &out);
    let got = match built {
        Ok(_) => run(&out.join("app"), &dir, 0).0,
        Err(e) => format!("zustc: {e}"),
    };
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(got, "8 100\n");
}

/// A library's impls whose method bounds name the trait's by other paths (#264). zustc expands a crate's macros before
/// it renames std's `fmt::Write` (`__FWr`), so a macro's `core :: fmt :: Write` kept its name where the trait's became
/// `fmt::__FWr`: writeable 0.6.4's `core::fmt::Write + ?Sized` and bitflags 2.13.2's `impl_bits!` were "stricter".
/// The probe tests/probe/impl_bound_paths.rs as a library (also `std::fmt::Write`, an imported `Write`, `$crate::`
/// paths, where clauses for inline bounds, a `?Sized` parameter whose trait is Sized by its `where Self: Sized`), and
/// its output is rustc's. A macro's bound of another trait of that name (`std::io::Write`), or a parameter it leaves
/// Sized where the trait's is `?Sized`, is still E0276 (rustc 1.97: at 10:21 and 9:18, in the macro's body)
#[test]
fn macro_written_impl_bounds_by_the_trait_they_name() {
    let lib = include_str!("probe/impl_bound_paths.rs").replace("fn main() {", "pub fn demo() {");
    let (got, want) = zustc_and_rustc(
        "impl_bounds",
        &[("wr.rs", &lib), ("app.rs", "fn main() {\n    wr::demo();\n}\n"), ("ws.txt", "lib wr wr.rs\nbin app app.rs wr\n")],
    );
    assert_eq!(want, "7 <-3> ab[cd]n!\nff 1000 6869\n6 6\n");
    assert_eq!(got, want);
    let dir = std::env::temp_dir().join(format!("zustc_ws_impl_bounds_e0276_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let head = "use core::fmt;\npub trait Tr {\n    fn f<W: fmt::Write + ?Sized>(&self, w: &mut W) -> fmt::Result;\n    fn g<W: fmt::Write>(&self, w: W);\n}\nmacro_rules! imp {\n    ($u:ty) => {\n        impl $crate::Tr for $u {\n";
    for (name, f, g) in [
        ("io_write", "fn f<W: core::fmt::Write + ?Sized>(&self, w: &mut W) -> core::fmt::Result { write!(w, \"\") }", "fn g<W: std::io::Write>(&self, _w: W) {}"),
        ("sized", "fn f<W: core::fmt::Write>(&self, w: &mut W) -> core::fmt::Result { write!(w, \"\") }", "fn g<W: fmt::Write>(&self, _w: W) {}"),
    ] {
        std::fs::write(dir.join(format!("{name}.rs")), format!("{head}            {f}\n            {g}\n        }}\n    }};\n}}\nimp!(u8);\n")).unwrap();
        let spec = zustc::session::CrateSpec {
            name: name.to_string(),
            root: dir.join(format!("{name}.rs")),
            display: format!("{name}.rs"),
            lib: true,
            edition: None,
            deps: vec![],
            aliases: vec![],
            features: vec![],
            exe: None,
            cfgs: vec![],
            env: vec![],
            native_archives: vec![],
            proc_macro: None,
            proc_macro_key: None, derive_helpers: vec![],
            shared: false,
            cap_lints: false,
            test: false,
        };
        let mut s = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
        let e = s.build_workspace(&[spec], &dir.join("t")).err().unwrap_or_default();
        // (on the line of the macro's call, where zustc puts its expansion; rustc points into the macro's body)
        assert!(e.contains(&format!("{name}.rs:14:")) && e.contains("impl has stricter requirements than trait (E0276)"), "{name}: {e}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// E0601 of a binary crate of one file with an unsaved document (the overlay): at the end of the unsaved text, not of
/// the saved file's
#[test]
fn check_workspace_with_overlay_no_main_at_unsaved_end() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_overlay_main_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("solo")).unwrap();
    std::fs::write(dir.join("solo/main.rs"), "fn main() {}\n").unwrap();
    let spec = zustc::session::CrateSpec {
        name: "solo".to_string(),
        root: dir.join("solo/main.rs"),
        display: "solo/main.rs".to_string(),
        lib: false,
        edition: None,
        deps: vec![],
        aliases: vec![],
        features: vec![],
        exe: Some("solo".to_string()),
        cfgs: vec![],
        env: vec![],
        native_archives: vec![],
        proc_macro: None,
        proc_macro_key: None, derive_helpers: vec![],
        shared: false,
        cap_lints: false,
        test: false,
    };
    let crates = [spec];
    let out = dir.join("t");
    let only = ["solo".to_string()];
    let mut s = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
    let ov = [(dir.join("solo/main.rs"), "\n\nfn helper() {}\n".to_string())];
    let r = s.check_workspace_with(&crates, &out, vec![], Some(&only), &ov).unwrap();
    assert!(r[0].errors.len() == 1 && r[0].errors[0].contains("3:15: no `main` function"), "{:?}", r[0].errors);
    let _ = std::fs::remove_dir_all(&dir);
}

/// check_workspace_with, as an editor uses it: an unsaved document (the overlay) is read in place of its file, a
/// module's too; only the crates named are checked and reported (a dependency with an error in a fn body is read for
/// its interface, and its error is not reported); and the same Session checks again after another edit
#[test]
fn check_workspace_with_overlay_and_only() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_overlay_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let put = |p: &str, t: &str| {
        let f = dir.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, t).unwrap();
    };
    put("dep/lib.rs", "pub fn three() -> u32 {\n    let s: u32 = \"not a number\";\n    3\n}\n");
    put("app/main.rs", "mod a;\nfn main() {\n    println!(\"{}\", a::f() + dep::three());\n}\n");
    put("app/a.rs", "pub fn f() -> u32 {\n    1\n}\n");
    let spec = |name: &str, root: &str, lib: bool, deps: &[&str]| zustc::session::CrateSpec {
        name: name.to_string(),
        root: dir.join(root),
        display: root.to_string(),
        lib,
        edition: None,
        deps: deps.iter().map(|d| d.to_string()).collect(),
        aliases: vec![],
        features: vec![],
        exe: (!lib).then(|| name.to_string()),
        cfgs: vec![],
        env: vec![],
        native_archives: vec![],
        proc_macro: None,
        proc_macro_key: None, derive_helpers: vec![],
        shared: false,
        cap_lints: false,
        test: false,
    };
    let crates = [spec("dep", "dep/lib.rs", true, &[]), spec("app", "app/main.rs", false, &["dep"])];
    let out = dir.join("t");
    let only = ["app".to_string()];
    let mut s = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
    // (on disk: no errors in app; dep's is not reported)
    let r = s.check_workspace_with(&crates, &out, vec![], Some(&only), &[]).unwrap();
    assert_eq!(r.iter().map(|c| (c.name.as_str(), c.errors.len())).collect::<Vec<_>>(), [("app", 0)], "{:?}", r.iter().map(|c| &c.errors).collect::<Vec<_>>());
    // (an unsaved a.rs with an error: at its own line in a.rs)
    let ov = [(dir.join("app/a.rs"), "pub fn f() -> u32 {\n    let x: u32 = 'c';\n    x\n}\n".to_string())];
    let r = s.check_workspace_with(&crates, &out, vec![], Some(&only), &ov).unwrap();
    assert_eq!(r.len(), 1);
    assert!(r[0].errors.len() == 1 && r[0].errors[0].starts_with("app/a.rs:2:18: mismatched types"), "{:?}", r[0].errors);
    // (the overlay fixed again: no errors; the file on disk was never written)
    let ov = [(dir.join("app/a.rs"), "pub fn f() -> u32 {\n    2\n}\n".to_string())];
    let r = s.check_workspace_with(&crates, &out, vec![], Some(&only), &ov).unwrap();
    assert!(r[0].errors.is_empty(), "{:?}", r[0].errors);
    assert_eq!(std::fs::read_to_string(dir.join("app/a.rs")).unwrap(), "pub fn f() -> u32 {\n    1\n}\n");
    // (without `only`: dep's error is reported too)
    let r = s.check_workspace(&crates, &out, vec![]).unwrap();
    assert!(r.iter().any(|c| c.name == "dep" && c.errors.iter().any(|e| e.contains("dep/lib.rs:2:18: mismatched types"))), "{:?}", r.iter().map(|c| (&c.name, &c.errors)).collect::<Vec<_>>());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two crates' impls of `From<..>` for one type of the first (zago's proc_macro has `From<TokenTree> for TokenStream`,
/// proc-macro2 `From<fallback::TokenStream> for proc_macro::TokenStream`): each has a symbol of its own in every build.
/// An overload's number (`from#1`) depends on the build's crates and items, so two objects defined one symbol and the
/// link failed ("Duplicate symbols detected: _xa__T.from")
#[test]
fn from_impls_of_one_type_in_two_crates_link() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_from_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let put = |p: &str, t: &str| {
        let f = dir.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, t).unwrap();
    };
    put(
        "a/lib.rs",
        "#[derive(Debug)]\npub struct T(pub String);\nimpl From<u8> for T {\n    fn from(x: u8) -> T {\n        T(format!(\"u8 {x}\"))\n    }\n}\nimpl From<bool> for T {\n    fn from(x: bool) -> T {\n        T(format!(\"bool {x}\"))\n    }\n}\npub fn of_u8(x: u8) -> T {\n    T::from(x)\n}\n",
    );
    put(
        "b/lib.rs",
        "pub struct X(pub i32);\npub struct Y(pub char);\nimpl From<X> for a::T {\n    fn from(x: X) -> a::T {\n        a::T(format!(\"X {}\", x.0))\n    }\n}\nimpl From<Y> for a::T {\n    fn from(y: Y) -> a::T {\n        a::T(format!(\"char {}\", y.0))\n    }\n}\npub fn both(c: char) -> (a::T, a::T) {\n    (a::T::from(Y(c)), a::T::from(true))\n}\n",
    );
    put(
        "app/main.rs",
        "fn main() {\n    let t: a::T = b::X(3).into();\n    println!(\"{:?} {:?} {:?}\", t, a::T::from(7u8), a::of_u8(1));\n    println!(\"{:?} {:?}\", b::both('z'), a::T::from(false));\n}\n",
    );
    put("ws.txt", "lib a a/lib.rs\nlib b b/lib.rs a\nbin app app/main.rs a b\n");
    let crates = zustc::session::read_workspace(&dir.join("ws.txt")).unwrap();
    let target = dir.join("target");
    let mut s = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
    s.build_workspace(&crates, &target).unwrap();
    let (out, err, code) = run(&target.join("app"), &dir, 0);
    let want = "T(\"X 3\") T(\"u8 7\") T(\"u8 1\")\n(T(\"char z\"), T(\"bool true\")) T(\"bool false\")\n";
    assert_eq!((out.as_str(), code), (want, Some(0)), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn boxed_trait_object_impls_keep_distinct_symbols_across_crates() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("workspace_box_clone_symbols");
    std::fs::create_dir_all(&dir).unwrap();
    let workspace = dir.join("workspace.txt");
    std::fs::write(&workspace, "lib common common.rs\nlib a a.rs common\nlib b b.rs common\nbin app app.rs a b\n").unwrap();
    std::fs::write(dir.join("common.rs"), "pub use std::boxed::Box as Owned;\n").unwrap();
    let implementation = r#"
trait Value { fn read(&self) -> u32; }
struct Number(u32);
impl Value for Number { fn read(&self) -> u32 { self.0 } }
impl Clone for common::Owned<dyn Value> {
    fn clone(&self) -> Self { Box::new(Number(self.read() + DELTA)) }
}
pub fn read() -> u32 {
    let value: common::Owned<dyn Value> = Box::new(Number(10));
    let values = vec![value].clone();
    values[0].read()
}
"#;
    std::fs::write(dir.join("a.rs"), implementation.replace("DELTA", "1")).unwrap();
    std::fs::write(dir.join("b.rs"), implementation.replace("DELTA", "2")).unwrap();
    std::fs::write(dir.join("app.rs"), "fn main() { println!(\"{} {}\", a::read(), b::read()); }\n").unwrap();

    let target = dir.join("target");
    let crates = zustc::session::read_workspace(&workspace).unwrap();
    let mut session = zustc::session::Session::new(zustc::session::Options { no_cache: true, ..Default::default() });
    session.build_workspace(&crates, &target).unwrap();
    assert_eq!(run(&target.join("app"), &dir, 0), ("11 12\n".to_string(), String::new(), Some(0)));
}

#[test]
fn private_dependency_method_does_not_hide_reference_impl() {
    use zustc::session::{Options, Session, read_workspace};
    let dir = std::env::temp_dir().join(format!("zustc_ws_ref_visibility_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let workspace = dir.join("workspace.txt");
    std::fs::write(&workspace, "lib arena arena.rs\nbin app app.rs arena\n").unwrap();
    std::fs::write(dir.join("arena.rs"), r#"
pub struct B;
impl B {
    fn grow(&self) -> u8 { 1 }
    #[inline]
    pub fn size(&self) -> u8 { 3 }
}
pub trait Alloc { fn grow(&self) -> u32; fn size(&self) -> u32; }
impl Alloc for &B {
    fn grow(&self) -> u32 { 2 }
    fn size(&self) -> u32 { 4 }
}
pub fn inside(b: &B) -> u8 { b.grow() }
"#).unwrap();
    std::fs::write(dir.join("app.rs"), r#"
use arena::Alloc;
fn main() {
    let b = &arena::B;
    let outside: u32 = b.grow();
    let size: u8 = b.size();
    println!("{} {} {}", arena::inside(b), outside, size);
}
"#).unwrap();
    let target = dir.join("target");
    let crates = read_workspace(&workspace).unwrap();
    let mut session = Session::new(Options { no_cache: true, edition: 2021, ..Options::default() });
    session.build_workspace(&crates, &target).unwrap();
    assert_eq!(run(&target.join("app"), &dir, 0), ("1 2 3\n".to_string(), String::new(), Some(0)));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn inherent_and_consumer_trait_methods_keep_distinct_symbols() {
    use zustc::session::{Options, Session, read_workspace};

    let dir = std::env::temp_dir().join(format!("zustc_ws_inherent_and_trait_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let workspace = dir.join("workspace.txt");
    std::fs::write(&workspace, "lib fields fields.rs\nbin app app.rs fields\n").unwrap();
    std::fs::write(dir.join("fields.rs"), r#"
pub struct Fields(pub usize);
impl Fields {
    pub fn len(&self) -> usize { self.0 }
}
"#).unwrap();
    std::fs::write(dir.join("app.rs"), r#"
trait Len {
    fn len(&self) -> usize;
}
impl Len for fields::Fields {
    fn len(&self) -> usize { Self::len(self) + 1 }
}
fn main() {
    let fields = fields::Fields(6);
    println!("{} {}", fields.len(), Len::len(&fields));
}
"#).unwrap();

    let target = dir.join("target");
    let crates = read_workspace(&workspace).unwrap();
    let mut session = Session::new(Options { no_cache: true, ..Options::default() });
    session.build_workspace(&crates, &target).unwrap();
    assert_eq!(run(&target.join("app"), &dir, 0), ("6 7\n".to_string(), String::new(), Some(0)));
    std::fs::remove_dir_all(dir).unwrap();
}

/// A `#![no_std]` library that uses std all the same (`extern crate std;`, as proc-macro2 does): its panics in a std
/// program print their messages, a formatted one too, as rustc's build does. The prelude left the trap runtime and
/// the formatted panic out of every build whose text said `no_std`, so its overflow ended the program by a silent
/// SIGILL, and `panic!("{:?} ..", s)` printed "explicit panic"
#[test]
fn no_std_lib_with_std_panics_with_messages() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_nostd_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let put = |p: &str, t: &str| {
        let f = dir.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, t).unwrap();
    };
    put(
        "a/lib.rs",
        "#![no_std]\nextern crate std;\nuse std::string::String;\npub fn check(s: &str) -> String {\n    if s.is_empty() {\n        panic!(\"{:?} is not a valid name\", s);\n    }\n    String::from(s)\n}\npub fn add(a: u8, b: u8) -> u8 {\n    a + b\n}\n",
    );
    put(
        "app/main.rs",
        "fn main() {\n    println!(\"{}\", a::check(\"ok\"));\n    let n = std::env::args().count();\n    if n > 1 {\n        println!(\"{}\", a::add(200, 100));\n    }\n    a::check(\"\");\n}\n",
    );
    put("ws.txt", "lib a a/lib.rs\nbin app app/main.rs a\n");
    let crates = zustc::session::read_workspace(&dir.join("ws.txt")).unwrap();
    let target = dir.join("target");
    let mut s = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
    s.build_workspace(&crates, &target).unwrap();
    let (out, err, code) = run(&target.join("app"), &dir, 0);
    assert_eq!((out.as_str(), code), ("ok\n", Some(101)), "{err}");
    assert!(err.contains("panicked at a/lib.rs:6:9:\n\"\" is not a valid name"), "{err}");
    let (out, err, code) = run(&target.join("app"), &dir, 1);
    assert_eq!((out.as_str(), code), ("ok\n", Some(101)), "{err}");
    assert!(err.contains("panicked at a/lib.rs:11:5:\nattempt to add with overflow"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

// A workspace crate is checked at the session's edition (2021): a bare trait object is no type there (E0782), as rustc
// says, also in a workspace of one binary
#[test]
fn bare_trait_object_in_a_2021_workspace_crate() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_bare21_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("app.rs"), "trait Object {}\nfn f(_arg: &Object) {}\nfn main() {}\n").unwrap();
    let spec = zustc::session::CrateSpec {
        name: "app".to_string(),
        root: dir.join("app.rs"),
        display: "app.rs".to_string(),
        lib: false,
        edition: None,
        deps: vec![],
        aliases: vec![],
        features: vec![],
        exe: Some("app".to_string()),
        cfgs: vec![],
        env: vec![],
        native_archives: vec![],
        proc_macro: None,
        proc_macro_key: None, derive_helpers: vec![],
        shared: false,
        cap_lints: false,
        test: false,
    };
    let mut s = zustc::session::Session::new(zustc::session::Options::default());
    let r = s.build_workspace(&[spec], &dir.join("t"));
    assert!(r.is_err(), "a bare trait object accepted at 2021");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn qualified_shift_uses_the_imported_trait_bound() {
    use zustc::session::{Options, Session, read_workspace};

    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("qualified_shift_bound");
    std::fs::create_dir_all(&dir).unwrap();
    let workspace = dir.join("workspace.txt");
    std::fs::write(&workspace, "lib shift_bound lib.rs edition=2021\n").unwrap();
    std::fs::write(dir.join("lib.rs"), "#![no_std]\nmod numbers;\npub use numbers::shift;\n").unwrap();
    let numbers = r#"
use core::ops::Shl;
pub struct Number<T>(T);
pub type One = Number<u8>;
impl<T> Shl<()> for Number<T> {
    type Output = Self;
    fn shl(self, _: ()) -> Self { self }
}
pub fn shift<I>(lhs: One, rhs: I) -> <One as Shl<I>>::Output
where
    One: Shl<I>,
{
    <One as Shl<I>>::shl(lhs, rhs)
}
"#;
    let module = dir.join("numbers.rs");
    std::fs::write(&module, numbers).unwrap();

    let crates = read_workspace(&workspace).unwrap();
    let mut session = Session::new(Options { jobs: 1, no_cache: true, ..Options::default() });
    let report = session.check_workspace(&crates, &dir.join("target"), vec![]).unwrap();
    assert!(report.iter().all(|c| c.errors.is_empty() && c.blocked_by.is_none()), "{report:?}");

    std::fs::write(&module, numbers.replace("shl(lhs, rhs)", "shl(lhs, ())")).unwrap();
    let report = session.check_workspace(&crates, &dir.join("target"), vec![]).unwrap();
    assert!(report[0].errors.iter().any(|error| error.contains("mismatched types")), "{report:?}");
}

#[test]
fn workspace_opaque_lifetime_capture_uses_the_defining_edition() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("opaque_capture_editions");
    std::fs::create_dir_all(&dir).unwrap();
    let ws = dir.join("ws.txt");
    std::fs::write(&ws, "lib dep dep.rs edition=2021\nbin app app.rs dep edition=2024\n").unwrap();
    std::fs::write(dir.join("dep.rs"), "use std::fmt::Debug;\npub fn opaque(_: &u8) -> impl Debug { 0u8 }\n").unwrap();
    std::fs::write(dir.join("app.rs"), "fn main() {\n    let mut value = 1u8;\n    let hidden = dep::opaque(&value);\n    value = 2;\n    println!(\"{hidden:?} {value}\");\n}\n").unwrap();
    let mut crates = zustc::session::read_workspace(&ws).unwrap();
    let mut session = zustc::session::Session::new(zustc::session::Options { jobs: 1, no_cache: true, ..Default::default() });
    let target = dir.join("caller2024");
    let check = session.check_workspace(&crates, &target, vec![]).unwrap();
    assert!(check.iter().all(|c| c.errors.is_empty() && c.blocked_by.is_none()), "{check:?}");
    session.build_workspace(&crates, &target).unwrap();
    let (stdout, stderr, code) = run(&target.join("app"), &dir, 0);
    assert_eq!((stdout.as_str(), code), ("0 2\n", Some(0)), "{stderr}");

    crates[0].edition = Some(2024);
    crates[1].edition = Some(2021);
    let target = dir.join("caller2021");
    let check = session.check_workspace(&crates, &target, vec![]).unwrap();
    assert!(check[0].errors.is_empty(), "{check:?}");
    assert!(check[1].errors.iter().any(|e| e.contains("cannot assign to `value` because it is borrowed")), "{check:?}");
}

#[test]
fn workspace_legacy_dyn_fn_signatures_resolve_in_the_declaring_crate() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("legacy_dyn_fn_editions");
    std::fs::create_dir_all(&dir).unwrap();
    let ws = dir.join("ws.txt");
    std::fs::write(&ws, "lib legacy legacy.rs edition=2015\nbin app app.rs legacy edition=2024\n").unwrap();
    std::fs::write(dir.join("legacy.rs"), r#"
pub fn from_argument() -> Box<dyn Fn(&std::fmt::Debug) -> u8> { Box::new(|_| 7u8) }
pub fn with_result() -> Box<dyn Fn() -> &'static std::fmt::Debug> { Box::new(|| &8u8) }
"#).unwrap();
    std::fs::write(dir.join("app.rs"), r#"
fn main() {
    let from_argument = legacy::from_argument();
    let with_result = legacy::with_result();
    println!("{} {:?}", from_argument(&1u8), with_result());
}
"#).unwrap();
    let crates = zustc::session::read_workspace(&ws).unwrap();
    let mut session = zustc::session::Session::new(zustc::session::Options { jobs: 1, no_cache: true, ..Default::default() });
    let target = dir.join("target");
    let check = session.check_workspace(&crates, &target, vec![]).unwrap();
    assert!(check.iter().all(|crate_| crate_.errors.is_empty() && crate_.blocked_by.is_none()), "{check:?}");
    session.build_workspace(&crates, &target).unwrap();
    let (out, err, code) = run(&target.join("app"), &dir, 0);
    assert_eq!((out.as_str(), code), ("7 8\n", Some(0)), "{err}");
}

#[test]
fn workspace_generated_private_macro_can_be_imported_across_editions() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("generated_private_macro");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("macros.rs"), r#"
#[macro_export]
macro_rules! make {
    () => { macro_rules! made { () => { 17 }; } };
}
"#).unwrap();
    std::fs::write(dir.join("app.rs"), r#"
macros::make!();
use made as result;

fn main() {
    println!("{}", result!());
}
"#).unwrap();
    let ws = dir.join("ws.txt");
    std::fs::write(&ws, "lib macros macros.rs edition=2021\nbin app app.rs macros edition=2024\n").unwrap();
    let crates = zustc::session::read_workspace(&ws).unwrap();
    let target = dir.join("target");
    let mut session = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
    session.build_workspace(&crates, &target).unwrap();
    let (out, err, code) = run(&target.join("app"), &dir, 0);
    assert_eq!((out.as_str(), code), ("17\n", Some(0)), "{err}");
}

#[test]
fn workspace_macro_tail_temporaries_use_the_braces_edition() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("macro_tail_editions");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("macros.rs"), r#"
#[macro_export]
macro_rules! wrap {
    ($value:expr) => {{ $value }};
}
#[macro_export]
macro_rules! forward {
    ($value:expr) => { $value };
}
"#).unwrap();
    let ws = dir.join("ws.txt");
    for (definition, consumer) in [(2021, 2024), (2024, 2021)] {
        std::fs::write(&ws, format!("lib fixtures macros.rs edition={definition}\nbin app app.rs fixtures edition={consumer}\n")).unwrap();
        let crates = zustc::session::read_workspace(&ws).unwrap();
        for (mode, expression, edition) in [
            ("wrapped", "fixtures::wrap!(pass(&String::from(\"hello\")))", definition),
            ("forwarded", "fixtures::forward!({ pass(&String::from(\"hello\")) })", consumer),
        ] {
            std::fs::write(dir.join("app.rs"), format!(r#"
fn pass(s: &String) -> &str {{ s.as_str() }}
fn consume(s: &str) {{ println!("{{}}", s); }}
fn main() {{ consume({expression}); }}
"#)).unwrap();
            let target = dir.join(format!("{definition}-{consumer}-{mode}"));
            let mut session = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
            let check = session.check_workspace(&crates, &target, vec![]).unwrap();
            assert!(check[0].errors.is_empty() && check[1].blocked_by.is_none(), "{mode}: {check:?}");
            if edition >= 2024 {
                assert_eq!(check[1].errors.len(), 1, "{mode}: {check:?}");
                assert!(format!("{:?}", check[1].errors[0]).contains("E0716"), "{mode}: {check:?}");
            } else {
                assert!(check[1].errors.is_empty(), "{mode}: {check:?}");
                session.build_workspace(&crates, &target).unwrap();
                let (out, err, code) = run(&target.join("app"), &dir, 0);
                assert_eq!((out.as_str(), code), ("hello\n", Some(0)), "{mode}: {err}");
            }
        }
    }
}

#[test]
fn workspace_environment_calls_use_macro_span_edition() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("env_call_macro_editions");
    std::fs::create_dir_all(&dir).unwrap();
    let ws = dir.join("ws.txt");
    std::fs::write(dir.join("macros.rs"), r#"
#[macro_export]
macro_rules! template {
    () => { std::env::set_var("ZUST_MACRO_TEST", "example") };
}
#[macro_export]
macro_rules! assemble {
    ($function:path, $name:expr, $value:expr) => { $function($name, $value) };
}
#[macro_export]
macro_rules! forward {
    ($expression:expr) => { $expression };
}
#[macro_export]
macro_rules! hoisted {
    () => {{
        fn run() { std::env::remove_var("ZUST_MACRO_TEST"); }
        run();
    }};
}
#[macro_export]
macro_rules! assertion {
    () => { assert!({ std::env::remove_var("ZUST_MACRO_TEST"); true }) };
}
"#).unwrap();
    let mut options = zustc::session::Options::default();
    options.jobs = 1;
    let mut session = zustc::session::Session::new(options);
    for (definition, consumer) in [(2021, 2024), (2024, 2021)] {
        std::fs::write(&ws, format!("lib fixtures macros.rs edition={definition}\nbin app app.rs fixtures edition={consumer}\n")).unwrap();
        let crates = zustc::session::read_workspace(&ws).unwrap();
        for (kind, invocation, edition) in [
            ("template", "fixtures::template!()", definition),
            ("assembled", "fixtures::assemble!(std::env::set_var, \"ZUST_MACRO_TEST\", \"example\")", definition),
            ("forwarded", "fixtures::forward!(std::env::set_var(\"ZUST_MACRO_TEST\", \"example\"))", consumer),
            ("hoisted", "fixtures::hoisted!()", definition),
            ("assertion", "fixtures::assertion!()", definition),
        ] {
            std::fs::write(dir.join("app.rs"), format!("fn main() {{\n    {invocation};\n}}\n")).unwrap();
            let target = dir.join(kind);
            for _ in 0..2 {
                let check = session.check_workspace(&crates, &target, vec![]).unwrap();
                assert!(check[0].errors.is_empty() && check[1].blocked_by.is_none(), "{kind}: {check:?}");
                if edition == 2024 {
                    assert!(check[1].errors.iter().any(|e| e.contains("E0133") && (e.contains("set_var") || e.contains("remove_var"))), "{kind}: {check:?}");
                } else {
                    assert!(check[1].errors.is_empty(), "{kind}: {check:?}");
                }
            }
            let build = session.build_workspace(&crates, &target);
            if edition == 2024 {
                let error = build.err().unwrap_or_else(|| panic!("{kind}: built an unsafe call"));
                assert!(error.contains("E0133"), "{kind}: {error}");
            } else {
                build.unwrap_or_else(|e| panic!("{kind}: {e}"));
                session.build_workspace(&crates, &target).unwrap();
            }
        }
    }
    for consumer in [2021, 2024] {
        std::fs::write(&ws, format!("lib fixtures macros.rs edition=2021\nbin app app.rs fixtures edition={consumer}\n")).unwrap();
        let crates = zustc::session::read_workspace(&ws).unwrap();
        for (invocation, should_error) in [
            ("fixtures::template!()", false),
            ("fixtures::forward!(std::env::set_var(\"ZUST_MACRO_TEST\", \"example\"))", true),
        ] {
            std::fs::write(dir.join("app.rs"), format!("#![deny(deprecated_safe_2024)]\nfn main() {{ {invocation}; }}\n")).unwrap();
            let check = session.check_workspace(&crates, &dir.join("deny-lint"), vec![]).unwrap();
            assert!(check[0].errors.is_empty() && check[1].blocked_by.is_none(), "{check:?}");
            if should_error {
                let error = if consumer == 2021 { "deprecated safe function" } else { "E0133" };
                assert!(check[1].errors.iter().any(|e| e.contains(error)), "{check:?}");
            } else {
                assert!(check[1].errors.is_empty(), "{check:?}");
            }
        }
    }
}

// A dependency that expands another edition's macros keeps their spans in its cached expansion (`<crate>.prep`): when
// the binary changes, the library's expansion comes from the cache (the file is not written again), and the 2021
// macro's `set_var` in its generic fn, checked in the 2024 binary, still needs no `unsafe`
#[test]
fn workspace_cached_expansion_keeps_macro_spans() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cached_expansion_macro_spans");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ws = dir.join("ws.txt");
    std::fs::write(&ws, "lib macros macros.rs edition=2021\nlib wrapper wrapper.rs macros edition=2024\nbin app app.rs wrapper edition=2024\n").unwrap();
    std::fs::write(dir.join("macros.rs"), "#[macro_export]\nmacro_rules! template {\n    ($value:expr) => { std::env::set_var(\"ZUST_SPAN_CACHE\", $value) };\n}\n").unwrap();
    std::fs::write(dir.join("wrapper.rs"), "pub fn set<T: std::fmt::Display>(value: T) {\n    macros::template!(value.to_string());\n}\n").unwrap();
    let crates = zustc::session::read_workspace(&ws).unwrap();
    let mut session = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
    let target = dir.join("target");
    let mut written = None;
    for (k, line) in ["", "    let _edited = 1;\n", "    let _edited = 2;\n"].iter().enumerate() {
        std::fs::write(dir.join("app.rs"), format!("fn main() {{\n{line}    wrapper::set({k});\n    println!(\"{{}}\", std::env::var(\"ZUST_SPAN_CACHE\").unwrap());\n}}\n")).unwrap();
        session.build_workspace(&crates, &target).unwrap_or_else(|e| panic!("build {k}: {e}"));
        let (out, err, code) = run(&target.join("app"), &dir, 0);
        assert_eq!((out.as_str(), code), (format!("{k}\n").as_str(), Some(0)), "build {k}: {err}");
        // (the library's expansion is cached, with its spans after the key: a line of their lengths, then the own
        // text's spans in their byte form)
        let cached = std::fs::read(target.join("wrapper.prep")).unwrap_or_else(|e| panic!("build {k}: {e}"));
        let mut parts = cached.splitn(3, |&c| c == b'\n').skip(1);
        let (lengths, rest) = (std::str::from_utf8(parts.next().unwrap()).unwrap(), parts.next().unwrap());
        let own: usize = lengths.split(' ').next().unwrap().parse().unwrap_or_else(|e| panic!("build {k}: {lengths:?}: {e}"));
        let spans = zustc::macro_spans::MacroSpans::from_bytes(&rest[..own]).unwrap_or_else(|| panic!("build {k}: the spans do not read back")).to_text();
        assert!(spans.contains("2021."), "build {k}: {}", &spans[..spans.len().min(300)]);
        let modified = std::fs::metadata(target.join("wrapper.prep")).and_then(|m| m.modified()).unwrap();
        if k > 0 {
            assert_eq!(Some(modified), written, "build {k}: the library's expansion was made again, not read from its cache");
        }
        written = Some(modified);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// A no-op build of a workspace is proved by the stamp the last build left (zust-ws.stamp), without loading a crate:
// and every input the loading read takes it back. A module's file, a file `include_str!` reads, a variable
// `option_env!` reads from the process's environment, a file at a place `mod x;` looks, the executable, and a build
// that fails
#[test]
fn workspace_stamp_proves_a_no_op_and_each_input_takes_it_back() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("workspace_stamp");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    let var = format!("ZUST_WS_STAMP_TEST_{}", std::process::id());
    // (the files written an hour back, as an editor writes them before a build: a file changed while the loading
    // runs gives no stamp. Each change below another minute back, so its time differs)
    let mut back = 3600;
    let mut write = |path: &Path, text: &str| {
        std::fs::write(path, text).unwrap();
        let t = std::time::SystemTime::now() - std::time::Duration::from_secs(back);
        back -= 60;
        std::fs::File::options().write(true).open(path).unwrap().set_modified(t).unwrap();
    };
    write(&dir.join("ws.txt"), "lib lib lib/lib.rs edition=2021\nbin app app.rs lib edition=2021\n");
    write(&dir.join("lib/lib.rs"), "mod part;\npub fn text() -> String { format!(\"{} {}\", part::PART, include_str!(\"note.txt\").trim()) }\n");
    write(&dir.join("lib/part.rs"), "pub const PART: &str = \"one\";\n");
    write(&dir.join("lib/note.txt"), "first\n");
    write(&dir.join("app.rs"), &format!("fn main() {{\n    println!(\"{{}} {{}}\", lib::text(), option_env!(\"{var}\").unwrap_or(\"unset\"));\n}}\n"));
    let crates = zustc::session::read_workspace(&dir.join("ws.txt")).unwrap();
    let target = dir.join("target");
    let build = |want: &str, from_stamp: bool, step: &str| {
        let mut session = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
        let rep = session.build_workspace(&crates, &target).unwrap_or_else(|e| panic!("{step}: {e}"));
        assert_eq!(rep.from_stamp, from_stamp, "{step}: {rep:?}");
        let (out, err, code) = run(&target.join("app"), &dir, 0);
        assert_eq!((out.as_str(), code), (format!("{want}\n").as_str(), Some(0)), "{step}: {err}");
    };
    build("one first unset", false, "first build");
    build("one first unset", true, "no-op");
    write(&dir.join("lib/part.rs"), "pub const PART: &str = \"two\";\n");
    build("two first unset", false, "a module's file edited");
    build("two first unset", true, "no-op after it");
    write(&dir.join("lib/note.txt"), "second\n");
    build("two second unset", false, "an included file edited");
    build("two second unset", true, "no-op after it");
    // SAFETY: the variable is this test's own (its name has the process's id); no other thread reads it
    unsafe { std::env::set_var(&var, "set") };
    build("two second set", false, "a variable option_env! reads set");
    build("two second set", true, "no-op after it");
    unsafe { std::env::remove_var(&var) };
    build("two second unset", false, "the variable removed");
    // (a file where `mod part;` looks besides part.rs: rustc reports both; here the build must look again)
    std::fs::create_dir_all(dir.join("lib/part")).unwrap();
    write(&dir.join("lib/part/mod.rs"), "pub const PART: &str = \"three\";\n");
    let mut session = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
    let probed = session.build_workspace(&crates, &target);
    assert!(probed.as_ref().is_err() || !probed.as_ref().unwrap().from_stamp, "a file at a probed place: {probed:?}");
    std::fs::remove_dir_all(dir.join("lib/part")).unwrap();
    build("two second unset", false, "the probed file removed");
    std::fs::remove_file(target.join("app")).unwrap();
    build("two second unset", false, "the executable removed");
    build("two second unset", true, "no-op after it");
    // (a build that fails leaves no stamp: fixing the file back to what it was builds again)
    write(&dir.join("lib/part.rs"), "pub const PART: &str = 2;\n");
    let mut session = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
    assert!(session.build_workspace(&crates, &target).is_err(), "a type error built");
    assert!(!target.join("zust-ws.stamp").exists());
    write(&dir.join("lib/part.rs"), "pub const PART: &str = \"two\";\n");
    build("two second unset", false, "fixed after a failed build");
    build("two second unset", true, "no-op after it");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn workspace_uses_the_edition_of_each_crate() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("mixed_editions");
    std::fs::create_dir_all(&dir).unwrap();
    let ws = dir.join("ws.txt");
    std::fs::write(&ws, "lib legacy legacy.rs edition=2015\nbin app app.rs legacy edition=2024\n").unwrap();
    std::fs::write(dir.join("legacy.rs"), r#"
mod args {
    trait DisplayArg {}
    impl DisplayArg for u8 {}
    fn as_base(s: &u8) -> &DisplayArg { s }
    pub fn check() { let _ = as_base(&1); }
}
pub fn legacy_object() { args::check(); }
pub type Object<'a> = &'a std::fmt::Debug;
pub type ObjectWithDefault<T = &'static std::fmt::Debug> = (T,);
pub struct WrapperWithDefault<T = &'static std::fmt::Debug>(pub T);
pub fn one(_: &std::fmt::Debug) -> u8 { 1 }
pub fn two(object: Object<'_>) -> u8 {
    let _: &std::fmt::Debug = object;
    2
}
#[macro_export]
macro_rules! count_patterns {
    ($a:pat | $b:pat) => { 3u8 };
}
#[macro_export]
macro_rules! pass_item {
    ($item:item) => { $item };
}
#[macro_export]
macro_rules! hold_item {
    ($item:item) => { macro_rules! emit_item { () => { $item }; } };
}
#[macro_export]
macro_rules! generate_patterns {
    () => {
        $crate::pass_item! {
            macro_rules! generated_patterns {
                ($a:pat) => { 99u8 };
                ($a:pat | $b:pat) => { 5u8 };
            }
        }
    };
}
"#).unwrap();
    let app = dir.join("app.rs");
    std::fs::write(&app, r#"
legacy::generate_patterns!();
legacy::pass_item! {
    macro_rules! forwarded_patterns {
        ($a:pat) => { 6u8 };
        ($($rest:tt)*) => { 99u8 };
    }
}
legacy::hold_item! {
    macro_rules! emitted_patterns {
        ($a:pat) => { 99u8 };
        ($a:tt | $b:tt) => { 7u8 };
    }
}
emit_item!();

fn with_defaults(_: legacy::ObjectWithDefault, _: legacy::WrapperWithDefault) -> u8 { 4 }

fn main() {
    legacy::legacy_object();
    let debug: &'static dyn std::fmt::Debug = &0u8;
    println!("{} {} {}", legacy::one(debug), legacy::two(debug), legacy::count_patterns!(Some(_) | None));
    println!("{} {} {}", with_defaults((debug,), legacy::WrapperWithDefault(debug)),
        generated_patterns!(Some(_) | None), forwarded_patterns!(Some(_) | None));
    println!("{}", emitted_patterns!(A | B));
}
"#).unwrap();
    let mut crates = zustc::session::read_workspace(&ws).unwrap();
    let mut s = zustc::session::Session::new(zustc::session::Options { jobs: 1, edition: 2018, ..Default::default() });
    let target = dir.join("t");
    let check = s.check_workspace(&crates, &target, vec![]).unwrap();
    assert!(check.iter().all(|c| c.errors.is_empty()), "{check:?}");
    s.build_workspace(&crates, &target).unwrap();
    let (out, err, code) = run(&target.join("app"), &dir, 0);
    assert_eq!((out.as_str(), code), ("1 2 3\n4 5 6\n7\n", Some(0)), "{err}");

    crates[0].edition = Some(2024);
    let err = s.build_workspace(&crates, &target).unwrap_err();
    assert!(err.contains("legacy"), "{err}");
    let single = "fn allowed(_: &std::fmt::Debug) {}\nfn main() {}\n";
    assert!(s.check(single).is_empty());

    crates[0].edition = Some(2015);
    std::fs::write(&app, "fn wrong(_: &std::fmt::Debug) {}\nfn main() {}\n").unwrap();
    let check = s.check_workspace(&crates, &target, vec![]).unwrap();
    assert!(check[0].errors.is_empty(), "{check:?}");
    assert!(check[1].errors.iter().any(|e| e.contains("Debug")), "{check:?}");
}

/// Items written inside fn bodies of library crates (#847): two libraries with a `fn imp`, a `struct Local` with a
/// method and a `static BASE` inside fns of the same shape, in a plain fn, a generic fn, a method, a trait's default
/// method, two blocks of one fn and a nested fn of a nested fn's name. Each has one symbol, the same in its crate's
/// build and in the builds of the crates that instantiate the generic fn around it (a library and the bin), and no
/// two crates share one
#[test]
fn items_nested_in_library_fns_have_one_name_in_every_build() {
    let (got, want) = zustc_and_rustc(
        "nested_names",
        &[
            ("first.rs", "pub fn f(x: u32) -> u32 {\n    fn imp(x: u32) -> u32 {\n        x + 3\n    }\n    imp(x)\n}\npub fn g<T: Into<u64>>(x: T) -> u64 {\n    fn imp(x: u64) -> u64 {\n        x + 30\n    }\n    struct Local(u64);\n    impl Local {\n        fn get(&self) -> u64 {\n            self.0 + 2\n        }\n    }\n    static BASE: u64 = 3000;\n    imp(Local(x.into()).get()) + BASE\n}\npub struct S(pub u64);\nimpl S {\n    pub fn m<T: Into<u64>>(&self, x: T) -> u64 {\n        fn imp(x: u64) -> u64 {\n            x + 300\n        }\n        let a = {\n            fn inner() -> u64 {\n                3\n            }\n            inner()\n        };\n        let b = {\n            fn inner() -> u64 {\n                30\n            }\n            inner()\n        };\n        imp(x.into() + self.0) + a + b\n    }\n}\npub trait Tr {\n    fn d<T: Into<u64>>(&self, x: T) -> u64 {\n        fn imp(x: u64) -> u64 {\n            x + 7\n        }\n        imp(x.into())\n    }\n}\nimpl Tr for S {}\npub mod deep {\n    pub fn two<T: Into<u64>>(x: T) -> u64 {\n        fn imp<U: Into<u64>>(u: U) -> u64 {\n            fn imp(x: u64) -> u64 {\n                x + 3\n            }\n            imp(u.into())\n        }\n        imp(x)\n    }\n}\n"),
            ("second.rs", "pub fn f(x: u32) -> u32 {\n    fn imp(x: u32) -> u32 {\n        x * 5\n    }\n    imp(x)\n}\npub fn g<T: Into<u64>>(x: T) -> u64 {\n    fn imp(x: u64) -> u64 {\n        x * 50\n    }\n    struct Local(u64);\n    impl Local {\n        fn get(&self) -> u64 {\n            self.0 * 2\n        }\n    }\n    static BASE: u64 = 5000;\n    imp(Local(x.into()).get()) + BASE\n}\npub struct S(pub u64);\nimpl S {\n    pub fn m<T: Into<u64>>(&self, x: T) -> u64 {\n        fn imp(x: u64) -> u64 {\n            x * 500\n        }\n        let a = {\n            fn inner() -> u64 {\n                5\n            }\n            inner()\n        };\n        let b = {\n            fn inner() -> u64 {\n                50\n            }\n            inner()\n        };\n        imp(x.into() + self.0) + a + b\n    }\n}\npub trait Tr {\n    fn d<T: Into<u64>>(&self, x: T) -> u64 {\n        fn imp(x: u64) -> u64 {\n            x * 7\n        }\n        imp(x.into())\n    }\n}\nimpl Tr for S {}\npub mod deep {\n    pub fn two<T: Into<u64>>(x: T) -> u64 {\n        fn imp<U: Into<u64>>(u: U) -> u64 {\n            fn imp(x: u64) -> u64 {\n                x * 5\n            }\n            imp(u.into())\n        }\n        imp(x)\n    }\n}\n"),
            ("mid.rs", "use first::Tr;\npub fn via(x: u8) -> u64 {\n    fn imp(x: u64) -> u64 {\n        x + 1\n    }\n    imp(first::g(x)) + first::deep::two(x) + first::S(1).m(x) + first::S(2).d(x)\n}\n"),
            ("app.rs", "use first::Tr as _;\nuse second::Tr as _;\nfn main() {\n    fn imp(x: u32) -> u32 {\n        x + 9\n    }\n    println!(\"{} {} {}\", first::f(1), second::f(1), imp(1));\n    println!(\"{} {} {}\", first::g(2u32), second::g(2u8), mid::via(2));\n    println!(\"{} {} {} {}\", first::S(1).m(4u8), second::S(1).m(4u16), first::S(0).d(6u32), second::S(0).d(6u8));\n    println!(\"{} {}\", first::deep::two(8u8), second::deep::two(8u64));\n}\n"),
            ("ws.txt", "lib first first.rs\nlib second second.rs\nlib mid mid.rs first\nbin app app.rs first second mid\n"),
        ],
    );
    assert_eq!(got, want);
}

/// A library's statics that its own compiled code does not name: `pub static` read by its dependents, a private one
/// and one written in a generic fn's body, which only the instances the dependents make read. They are in the
/// library's object, once (the counter two crates add to is one). And a format string's capture of a const and a
/// static written in a fn's body, which take the names the hoisting gives them
#[test]
fn library_statics_only_its_dependents_name() {
    let (got, want) = zustc_and_rustc(
        "lib_statics",
        &[
            ("first.rs", "use std::sync::atomic::{AtomicU32, Ordering};\nstatic BASE: u64 = 3000;\nstatic TABLE: &[u64] = &[1, 20, 300];\npub static PUB: u64 = 11;\npub static NAMES: [&str; 2] = [\"left\", \"right\"];\npub static COUNT: AtomicU32 = AtomicU32::new(5);\npub static UNUSED: AtomicU32 = AtomicU32::new(0);\npub fn g<T: Into<u64>>(x: T) -> u64 {\n    static STEP: u64 = 7;\n    x.into() + BASE + TABLE[1] + STEP\n}\npub fn bump() -> u32 {\n    COUNT.fetch_add(1, Ordering::Relaxed)\n}\npub fn label() -> String {\n    const NAME: &str = \"lib\";\n    static WIDTH: usize = 5;\n    format!(\"{NAME}:{NAME:>WIDTH$}\")\n}\n"),
            ("mid.rs", "pub fn via(x: u8) -> u64 {\n    first::COUNT.fetch_add(10, std::sync::atomic::Ordering::Relaxed);\n    first::g(x) + first::PUB\n}\n"),
            ("app.rs", "use std::sync::atomic::Ordering;\nfn main() {\n    println!(\"{} {} {} {}\", first::g(2u8), first::PUB, first::NAMES[1], mid::via(1));\n    println!(\"{} {}\", first::bump(), first::COUNT.load(Ordering::Relaxed));\n    println!(\"{}\", std::ptr::eq(&first::PUB, &first::PUB));\n    println!(\"{}\", first::label());\n}\n"),
            ("ws.txt", "lib first first.rs\nlib mid mid.rs first\nbin app app.rs first mid\n"),
        ],
    );
    assert_eq!(want, "3029 11 right 3039\n15 16\ntrue\nlib:  lib\n");
    assert_eq!(got, want);
}

#[test]
fn stable_hoisting_preserves_nested_format_captures() {
    let (got, want) = zustc_and_rustc(
        "nested_format_capture",
        &[
            ("dep.rs", r##"
pub fn captured() -> String {
    const NAME: &str = "lib";
    #[allow(non_upper_case_globals)]
    const width: usize = 5;
    #[allow(non_upper_case_globals)]
    const label: &str = "low";
    format!(r#"{NAME}:{NAME:>width$}:{label }"#)
}

pub fn quoted() -> String {
    const NAME: &str = "lib";
    assert_eq!(NAME, "lib");
    stringify!(format!("{NAME}")).to_string()
}
"##),
            ("app.rs", "fn main() { println!(\"{}\", dep::captured()); println!(\"{}\", dep::quoted()); }"),
            ("ws.txt", "lib dep dep.rs\nbin app app.rs dep\n"),
        ],
    );
    assert_eq!(got, want);
}

/// A pattern's identifier that names another crate's unit struct or constant (its name here is
/// `dep__de__IgnoredAny`, in lower case at its start): the scrutinee takes the item's type, so the call it is
/// (`map.next_entry()?` with `Some((IgnoredAny, IgnoredAny))`, serde's `IgnoredAny::visit_map`) has its type
/// parameters. In the item's own crate and in a dependent.
#[test]
fn pattern_names_of_another_crates_unit_struct_and_const() {
    let (got, want) = zustc_and_rustc(
        "pattern_item_names",
        &[
            ("dep.rs", r##"
pub mod de {
    pub mod ignored {
        #[derive(Debug, Default, Clone, Copy, PartialEq)]
        pub struct IgnoredAny;
        impl super::Make for IgnoredAny {
            fn make(_: usize) -> Self {
                IgnoredAny
            }
        }
        pub fn gobble(mut map: super::Map) -> Result<usize, String> {
            let mut n = 0;
            while let Some((IgnoredAny, IgnoredAny)) = map.next_entry()? {
                n += 1;
            }
            Ok(n)
        }
    }
    pub const MASK: u64 = !0 as u16 as u64;
    pub trait Make: Sized {
        fn make(i: usize) -> Self;
    }
    impl Make for u64 {
        fn make(i: usize) -> Self {
            if i == 1 { MASK } else { i as u64 }
        }
    }
    impl Make for u8 {
        fn make(i: usize) -> Self {
            i as u8
        }
    }
    pub struct Map(pub usize);
    impl Map {
        pub fn next_entry<K: Make, V: Make>(&mut self) -> Result<Option<(K, V)>, String> {
            if self.0 == 0 {
                return Ok(None);
            }
            self.0 -= 1;
            Ok(Some((K::make(self.0), V::make(self.0))))
        }
        pub fn one<K: Make>(&mut self) -> K {
            self.0 -= 1;
            K::make(self.0)
        }
    }
    pub fn masks(mut map: Map) -> usize {
        let mut n = 0;
        while map.0 > 0 {
            match map.one() {
                MASK => n += 100,
                _ => n += 1,
            }
        }
        n
    }
}
"##),
            ("app.rs", r##"
use dep::de::ignored::IgnoredAny;
use dep::de::{Map, MASK};
fn main() {
    println!("{:?} {}", dep::de::ignored::gobble(Map(3)), dep::de::masks(Map(4)));
    let mut m = Map(2);
    while let Ok(Some((IgnoredAny, IgnoredAny))) = m.next_entry() {
        println!("entry");
    }
    let mut m = Map(3);
    while m.0 > 0 {
        match m.one() {
            MASK => println!("mask"),
            n => println!("{n}"),
        }
    }
    let mut m = Map(1);
    if let Ok(Some((IgnoredAny, n))) = m.next_entry() {
        let n: u8 = n;
        println!("{n}");
    }
}
"##),
            ("ws.txt", "lib dep dep.rs\nbin app app.rs dep\n"),
        ],
    );
    assert_eq!(want, "Ok(3) 103\nentry\nentry\n2\nmask\n0\n0\n");
    assert_eq!(got, want);
}

#[test]
fn workspace_blanket_method_prefers_crate_when_scope_has_no_candidate() {
    let (got, want) = zustc_and_rustc(
        "blanket_scope_crate_fallback",
        &[
            ("peer.rs", r#"pub(crate) trait Pull: Iterator + Sized {
    fn pull(self) -> u8 { 9 }
}
impl<I: Iterator> Pull for I {}
pub fn peer_answer<I: Iterator>(values: I) -> u8 { values.pull() }
"#),
            ("library.rs", r#"mod odd { pub(crate) trait Marker {} }
mod even { pub(crate) trait Marker {} }

pub(crate) trait Pull: Iterator + Sized {
    fn pull(self) -> u8 { 17 }
}
impl<I: Iterator> Pull for I {}
pub fn library_answer<I: Iterator>(values: I) -> u8 { values.pull() }
pub fn through_peer<I: Iterator>(values: I) -> u8 { peer::peer_answer(values) }
"#),
            ("app.rs", r#"mod upper { pub trait Marker {} }
mod lower { pub trait Marker {} }

fn main() {
    let data = [1u8, 2];
    println!("{} {}", library::library_answer(data.iter()), library::through_peer(data.iter()));
}
"#),
            ("ws.txt", "lib peer peer.rs\nlib library library.rs peer\nbin app app.rs library\n"),
        ],
    );
    assert_eq!(want, "17 9\n");
    assert_eq!(got, want);
}

#[test]
fn workspace_blanket_overloads_keep_the_imported_trait() {
    let (got, want) = zustc_and_rustc(
        "blanket_lexical_dispatch",
        &[
            ("extensions.rs", r#"pub trait Marker {}
pub struct Value;
impl Marker for Value {}

pub trait First { fn select(self) -> u16; }
impl<T: Marker> First for T {
    fn select(self) -> u16 { 11 }
}

pub trait Second { fn select(self) -> u16; }
impl<T: Marker> Second for T {
    fn select(self) -> u16 { 22 }
}
"#),
            ("worker.rs", r#"pub trait OtherBound {}
pub trait Own { fn select(self) -> u16; }
impl<T: OtherBound> Own for T {
    fn select(self) -> u16 { 33 }
}

mod first {
    use extensions::{First, Value};
    pub fn run() -> u16 { Value.select() }
}
mod second {
    use extensions::{Second, Value};
    pub fn run() -> u16 { Value.select() }
}
pub fn run() -> (u16, u16) { (first::run(), second::run()) }
"#),
            ("app.rs", r#"fn main() { println!("{:?}", worker::run()); }"#),
            ("ws.txt", "lib extensions extensions.rs edition=2021\nlib worker worker.rs extensions edition=2021\nbin app app.rs worker edition=2021\n"),
        ],
    );
    assert_eq!(want, "(11, 22)\n");
    assert_eq!(got, want);
}

#[test]
fn inaccessible_tuple_field_is_skipped_across_crates() {
    let (got, want) = zustc_and_rustc(
        "private_tuple_field",
        &[
            ("wrapper.rs", r#"pub struct Hidden<T>(T);
pub struct Visible<T>(pub T);

impl<T> Hidden<T> {
    pub fn new(value: T) -> Self { Self(value) }
    pub fn inner(&self) -> &T { &self.0 }
}

impl<T> std::ops::Deref for Hidden<T> {
    type Target = T;
    fn deref(&self) -> &T { &self.0 }
}

impl<T> std::ops::Deref for Visible<T> {
    type Target = T;
    fn deref(&self) -> &T { &self.0 }
}

pub mod nested {
    struct Private([u8; 4]);
    pub fn first() -> u8 {
        fn value(bytes: Private) -> u8 { bytes.0[0] }
        value(Private([7, 0, 0, 0]))
    }
}
"#),
            ("app.rs", r#"struct Payload(pub Vec<u8>);

fn main() {
    let hidden = wrapper::Hidden::new(Payload(vec![11u8, 13]));
    let visible = wrapper::Visible(Payload(vec![23u8, 29]));
    let bytes: &[u8] = hidden.0.as_ref();
    println!("{} {} {} {}", bytes[1], hidden.inner().0[0], visible.0.0[1], wrapper::nested::first());
}
"#),
            ("ws.txt", "lib wrapper wrapper.rs\nbin app app.rs wrapper\n"),
        ],
    );
    assert_eq!(want, "13 11 29 7\n");
    assert_eq!(got, want);
}

#[test]
fn projected_bound_selects_pinned_trait_method() {
    let (got, want) = zustc_and_rustc(
        "pinned_trait_projection",
        &[
            ("streams.rs", r#"pub trait Stream {
    fn size_hint(&self) -> (usize, Option<usize>) { (0, None) }
}
impl<P> Stream for std::pin::Pin<P>
where
    P: Unpin + std::ops::DerefMut,
    P::Target: Stream,
{
    fn size_hint(&self) -> (usize, Option<usize>) { self.as_ref().size_hint() }
}
"#),
            ("headers.rs", r#"pub struct Hint(pub u32);
pub trait Body {
    type Data;
    fn size_hint(&self) -> Hint;
}
impl<P> Body for std::pin::Pin<P>
where
    P: Unpin + std::ops::DerefMut,
    P::Target: Body,
{
    type Data = <P::Target as Body>::Data;
    fn size_hint(&self) -> Hint { self.as_ref().size_hint() }
}
"#),
            ("app.rs", r#"use headers::{Body, Hint};
use std::pin::Pin;

struct Bytes(u32);
impl Body for Bytes {
    type Data = u8;
    fn size_hint(&self) -> Hint { Hint(self.0) }
}
struct BoxBody<D> {
    inner: Pin<Box<dyn Body<Data = D> + Send>>,
}
impl<D> Body for BoxBody<D> {
    type Data = D;
    fn size_hint(&self) -> Hint { self.inner.size_hint() }
}
fn main() {
    let boxed: Box<dyn Body<Data = u8> + Send> = Box::new(Bytes(42));
    let body = BoxBody::<u8> { inner: unsafe { Pin::new_unchecked(boxed) } };
    println!("{}", body.size_hint().0);
}
"#),
            ("ws.txt", "lib streams streams.rs\nlib headers headers.rs\nbin app app.rs streams headers\n"),
        ],
    );
    assert_eq!(want, "42\n");
    assert_eq!(got, want);
}

#[test]
fn crate_exported_macro_follows_module_reexports() {
    let (got, want) = zustc_and_rustc(
        "exported_macro_reexport_chain",
        &[
            ("app.rs", r#"mod preferences {
    pub mod unicode {
        mod macros {
            mod names {
                #[macro_export]
                macro_rules! make_value {
                    ($name:ident, $value:expr) => {
                        pub const $name: u32 = $value;
                    };
                }
                pub use make_value as make_keyword;
            }
            pub use names::make_keyword;
        }
        pub use macros::*;
    }
}
mod keywords {
    use crate::preferences::unicode::make_keyword;
    make_keyword!(DAY, 42);
}

fn main() {
    println!("{}", keywords::DAY);
}
"#),
            ("ws.txt", "bin app app.rs\n"),
        ],
    );
    assert_eq!(want, "42\n");
    assert_eq!(got, want);
}

#[test]
fn imported_macros_prefer_the_direct_dependency_over_transitive_exports() {
    let (got, want) = zustc_and_rustc(
        "direct_macro_import",
        &[
            ("older.rs", r#"
#[macro_export]
macro_rules! read { () => { $crate::get() } }
pub fn get() -> u32 { 21 }
pub fn value() -> u32 { 23 }
"#),
            ("newer.rs", r#"
#[macro_export]
macro_rules! read { () => { $crate::get() } }
pub fn get() -> u32 { 31 }
"#),
            ("mid.rs", "pub fn value() -> u32 { newer::get() }"),
            ("app.rs", r#"
use api::{value, read};
mod glob {
    use api::*;
    pub fn run() -> u32 { read!() }
}
mod renamed {
    use api as local;
    use local::read;
    pub fn run() -> u32 { read!() }
}
fn main() {
    let before = read!();
    macro_rules! read { () => { 41 } }
    println!("{} {} {} {} {} {} {}", value(), mid::value(), before, glob::run(), renamed::run(), read!(), api::read!());
}
"#),
            ("ws.txt", "lib older older.rs\nlib newer newer.rs\nlib mid mid.rs newer\nbin app app.rs mid extern=api=older\n"),
        ],
    );
    assert_eq!(want, "23 31 21 21 21 41 21\n");
    assert_eq!(got, want);
}

#[test]
fn dependency_macro_reexports_keep_their_defining_crate() {
    let (got, want) = zustc_and_rustc(
        "dependency_macro_reexports",
        &[
            ("first.rs", "include!(\"data.rs\");"),
            ("data.rs", r#"include!("first.data");"#),
            ("first.data", r#"
#[macro_export]
macro_rules! hidden {
    ($provider:ty) => { impl $provider { const VALUE: u32 = 31; } };
}
pub use hidden as provide;
"#),
            ("second.rs", r#"
#[macro_export]
macro_rules! hidden {
    () => {{ $crate::visible::resume_expansion!(@inner) }};
    (@inner) => { 41u32 };
}
pub use hidden as provide;
mod internal {
    pub use crate::hidden as call;
}
pub mod visible {
    pub use super::internal::call;
    pub use crate::hidden as resume_expansion;
}
pub mod deeper {
    pub mod child {
        pub use crate::hidden as call;
    }
}
"#),
            ("third.rs", r#"
#[macro_export]
macro_rules! answer { () => { 59u32 }; }
"#),
            ("app.rs", r#"
struct Baked;
const _: () = {
    use first::*;
    provide!(Baked);
};
use ::second::provide as imported;
use second::hidden as direct;
use third::answer as plain;
use second::visible::{self, call as nested};
use second::deeper::{self as imported_parent};
use second as imported_crate;
mod local {
    pub use second::visible::call;
}
use crate::local::{self as local_alias};
fn main() {
    println!("{} {} {} {} {} {} {}", Baked::VALUE, second::provide!(), imported!(), second::visible::call!(), nested!(), direct!(), plain!());
    println!("{} {} {} {} {}", visible::call!(), imported_parent::child::call!(), imported_crate::visible::call!(), local_alias::call!(), ::second::visible::call!());
}
"#),
            ("ws.txt", "lib first first.rs\nlib second second.rs\nlib third third.rs\nbin app app.rs first second third\n"),
        ],
    );
    assert_eq!(want, "31 41 41 41 41 41 59\n41 41 41 41 41\n");
    assert_eq!(got, want);
}

/// A binary can keep its full item layout while the caller gains local
/// names. It must still see newly referenced dependency methods and
/// rebuild when a reached method changes.
#[test]
fn binary_edits_reach_new_methods_with_multiple_dependencies() {
    use zustc::session::{Options, Session, read_workspace};

    let dir = std::env::temp_dir().join(format!("zustc_more_methods_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("target");
    let workspace = dir.join("workspace.txt");
    std::fs::write(&workspace, "lib dep dep.rs\nlib more more.rs\nbin app app.rs dep more\n").unwrap();
    std::fs::write(dir.join("more.rs"), "pub fn value() -> u32 { 4 }\n").unwrap();
    let dep = "pub struct A;\nimpl A { pub fn first(self) -> u32 { 1 } pub fn second(self) -> u32 { 2 } }\n";
    std::fs::write(dir.join("dep.rs"), dep).unwrap();
    let crates = read_workspace(&workspace).unwrap();
    let build = |code: &str, expected: &str| {
        let src = format!("fn main() {{ let result = {{ {code} }}; println!(\"{{}}\", result + more::value()); }}\n");
        std::fs::write(dir.join("app.rs"), src).unwrap();
        let mut session = Session::new(Options::default());
        session.build_workspace(&crates, &target).unwrap();
        assert_eq!(run(&target.join("app"), &dir, 0).0, expected);
    };
    build("dep::A.first()", "5\n");
    build("let tmp = dep::A.first(); tmp + 3", "8\n");
    let changed = "let tmp = dep::A.first(); tmp + dep::A.second()";
    build(changed, "7\n");
    std::fs::write(dir.join("dep.rs"), dep.replace("{ 2 }", "{ 7 }")).unwrap();
    build(changed, "12\n");
    std::fs::remove_dir_all(dir).unwrap();
}

/// The dependency bodies a crate's build reached none of are left out of its next build (session/bodies.rs): the
/// output is the same; a body it then needs makes it build again with every body, and an error of its own is
/// still the one shown
#[test]
fn unreached_dependency_bodies_are_left_out() {
    use zustc::session::{Options, Session, read_workspace};

    let dir = std::env::temp_dir().join(format!("zustc_dropped_bodies_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let workspace = dir.join("workspace.txt");
    let app = dir.join("app.rs");
    let target = dir.join("target");
    std::fs::write(&workspace, "lib helper helper.rs\nbin app app.rs helper\n").unwrap();
    std::fs::write(dir.join("helper.rs"), r#"
pub fn twice<T: Clone>(x: T) -> (T, T) { (x.clone(), x) }
pub fn thrice<T: Clone + std::fmt::Debug>(x: T) -> String {
    format!("{:?}{:?}{:?}", x.clone(), x.clone(), x)
}
pub fn opaque<T: Clone>(x: T) -> impl Iterator<Item = T> { std::iter::repeat(x).take(2) }
pub fn spare<T: Clone>(x: T) -> Vec<T> { vec![x.clone(), x] }
pub fn __zust_dropped_body() -> String { String::from("original name") }
pub struct Wrap<T>(pub T);
impl<T: std::fmt::Display> Wrap<T> {
    pub fn show(&self) -> String { format!("<{}>", self.0) }
    pub fn unused(&self) -> String { format!("[{}]", self.0) }
}
"#).unwrap();
    let crates = read_workspace(&workspace).unwrap();
    // (each build in a session of its own, as zago's are)
    let build = |src: &str| {
        std::fs::write(&app, src).unwrap();
        let mut session = Session::new(Options::default());
        session.build_workspace(&crates, &target).map(|rep| rep.crates.into_iter().find(|(n, _)| n == "app").unwrap().1)
    };
    // (`later` names the fns v2 calls, so that they are not pruned, but is not compiled: their bodies are left out)
    // The dependency can use the name of the earlier placeholder as an ordinary function.
    let v1 = "fn main() { let (a, b) = helper::twice(1u8); println!(\"{a} {b} {} {}\", helper::Wrap(3).show(), helper::__zust_dropped_body()); }\n\
              #[allow(dead_code)]\nfn later() -> String { helper::spare(0u8); helper::thrice(1u8) + &helper::Wrap(2).unused() }\n";
    let r = build(v1).unwrap();
    assert_eq!(r.bodies_dropped, 0, "{r:?}");
    let r = build(&format!("{v1}// edited\n")).unwrap();
    assert!(r.bodies_dropped >= 3 && !r.bodies_retried, "{r:?}");
    assert_eq!(run(&target.join("app"), &dir, 0).0, "1 1 <3> original name\n");
    // (a fn whose body the last build left out)
    let v2 = "fn main() { println!(\"{} {} {}\", helper::thrice(7u8), helper::Wrap('x').unused(), helper::__zust_dropped_body()); }\n\
              #[allow(dead_code)]\nfn later() { helper::spare(0u8); }\n";
    let r = build(v2).unwrap();
    assert!(r.bodies_retried, "{r:?}");
    assert_eq!(run(&target.join("app"), &dir, 0).0, "777 [x] original name\n");
    let r = build(&format!("{v2}// edited\n")).unwrap();
    assert!(r.bodies_dropped >= 1 && !r.bodies_retried, "{r:?}");
    assert_eq!(run(&target.join("app"), &dir, 0).0, "777 [x] original name\n");
    // (`spare` is left out still: while the dependency's text is the same, the bodies left out only become fewer)
    // (an error of the crate's own code: shown from the build that left bodies out, as a build with every body shows it)
    let e = build("fn main() { let x: u8 = helper::thrice(7u8); println!(\"{x}\"); }\n").unwrap_err();
    assert!(e.contains("app.rs:1:") && e.contains("mismatched types"), "{e}");
    std::fs::write(&app, "fn main() { let x: u8 = helper::thrice(7u8); println!(\"{x}\"); }\n").unwrap();
    let all = Session::new(Options { no_cache: true, ..Options::default() }).build_workspace(&crates, &target).unwrap_err();
    assert_eq!(e, all);
    std::fs::remove_dir_all(dir).unwrap();
}

// (axum-core's `impl IntoResponse for ()` called as `().into_response()` in the crate's other impls: the unit
// receiver's method is looked up among the traits the library declares, whose names the crate's flattening mangles
// (`resp__IntoResp`); "no method `into_resp` on type `()`")
#[test]
fn unit_receiver_methods_of_library_traits() {
    let (actual, expected) = zustc_and_rustc(
        "unit_receiver_library_trait",
        &[
            ("ws.txt", "lib resp resp.rs edition=2021\nbin app app.rs resp edition=2021\n"),
            ("resp.rs", r#"
mod into_response {
    pub trait IntoResp { fn into_resp(self) -> String; }
    impl IntoResp for () { fn into_resp(self) -> String { "unit".into() } }
}
pub use into_response::IntoResp;

pub struct Code(pub u16);
impl IntoResp for Code {
    fn into_resp(self) -> String { let r = ().into_resp(); format!("{} {}", self.0, r) }
}
pub fn run(c: u16) -> String { Code(c).into_resp() }
"#),
            ("app.rs", "fn main() { println!(\"{}\", resp::run(204)); }\n"),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "204 unit\n");
}

// (of two library traits implemented for `()` with a method of one name, the one the calling module imports: `use
// b::B;` beside `mod a`'s `A`, in either order; a module importing `a::A` gets A's)
#[test]
fn unit_receiver_method_of_the_trait_in_scope() {
    let (actual, expected) = zustc_and_rustc(
        "unit_receiver_trait_in_scope",
        &[
            ("ws.txt", "lib picks picks.rs edition=2021\nbin app app.rs picks edition=2021\n"),
            ("picks.rs", r#"
mod a {
    pub trait A { fn pick(self) -> u32; }
    impl A for () { fn pick(self) -> u32 { 1 } }
}
mod b {
    pub trait B { fn pick(self) -> u32; }
    impl B for () { fn pick(self) -> u32 { 2 } }
}
mod c {
    use crate::a::A;
    pub fn run() -> u32 { ().pick() }
}
use b::B;
pub fn run() -> u32 { ().pick() * 10 + c::run() }
"#),
            ("app.rs", "fn main() { println!(\"{}\", picks::run()); }\n"),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "21\n");
}

/// The same inside another trait's impl for `()`: only the imported trait's method, as rustc
#[test]
fn unit_receiver_method_in_an_impl_of_the_trait_in_scope() {
    let (actual, expected) = zustc_and_rustc(
        "unit_receiver_trait_in_scope_impl",
        &[
            ("ws.txt", "lib picks picks.rs edition=2021\nbin app app.rs picks edition=2021\n"),
            ("picks.rs", r#"
mod a {
    pub trait A { fn pick(self) -> u32; }
    impl A for () { fn pick(self) -> u32 { 1 } }
}
mod b {
    pub trait B { fn pick(self) -> u32; }
    impl B for () { fn pick(self) -> u32 { 2 } }
}
mod c {
    use crate::a::A;
    pub trait Run2 { fn run2(self) -> u32; }
    impl Run2 for () { fn run2(self) -> u32 { ().pick() } }
}
use b::B;
use c::Run2;
pub trait Run { fn run(self) -> u32; }
impl Run for () {
    fn run(self) -> u32 { ().pick() }
}
pub fn run() -> u32 { ().run() * 10 + ().run2() }
"#),
            ("app.rs", "fn main() { println!(\"{}\", picks::run()); }\n"),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "21\n");
}

/// An inherent impl's associated constant whose fields are captureless closures as fn pointers (ccusage's
/// `ReadPolicy::PLAIN` in its adapters' common crate), read by the dependents directly and through a generic fn of
/// the library that fills the rest of a struct from it: each closure is a callback of its own, not an "unknown closure"
/// of the fn the constant is read in
#[test]
fn associated_constant_closures_are_callbacks_in_dependents() {
    let (actual, expected) = zustc_and_rustc(
        "associated_constant_closures",
        &[
            ("ws.txt", "lib policy policy.rs edition=2021\nbin app app.rs policy edition=2021\n"),
            ("policy.rs", r#"
#[derive(Clone, Copy)]
pub struct ReadPolicy {
    pub capacity: usize,
    pub keep_tail: fn(u32) -> bool,
    pub interrupted: fn(&str) -> String,
    pub stage: bool,
}

impl ReadPolicy {
    pub const PLAIN: Self = Self {
        capacity: 8,
        keep_tail: |_| false,
        interrupted: |reason| format!("rejected: {reason}"),
        stage: false,
    };
}

pub fn read(policy: ReadPolicy, line: u32) -> String {
    format!("{} {} {} {}", policy.capacity, (policy.keep_tail)(line), (policy.interrupted)("torn"), policy.stage)
}

pub fn read_file(mut fold: impl FnMut(u32)) -> String {
    fold(3);
    read(ReadPolicy { stage: true, ..ReadPolicy::PLAIN }, 3)
}
"#),
            ("app.rs", r#"
use policy::ReadPolicy;
fn main() {
    let mut lines = 0;
    println!("{}", policy::read_file(|line| lines += line));
    println!("{}", policy::read(ReadPolicy { capacity: 16, ..ReadPolicy::PLAIN }, 1));
    println!("{} {}", lines, (ReadPolicy::PLAIN.keep_tail)(2));
}
"#),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "8 false rejected: torn true\n16 false rejected: torn false\n3 false\n");
}

#[test]
fn bare_library_imports_start_at_the_library_root() {
    for (edition, import) in [(2015, "Ext"), (2015, "::Ext"), (2015, "{Ext}"), (2024, "self::super::Ext")] {
        let spec = format!("lib ext ext.rs edition={edition}\nbin app app.rs ext edition={edition}\n");
        let lib = format!(r#"
mod imp {{
    use {import};
    impl Ext for u32 {{ fn twice(&self) -> u32 {{ *self * 2 }} }}
}}
pub trait Ext {{ fn twice(&self) -> u32; }}
"#);
        let (actual, expected) = zustc_and_rustc("library_root_use", &[
            ("ws.txt", &spec),
            ("ext.rs", &lib),
            ("app.rs", r#"extern crate ext; use ext::Ext; fn main() { println!("{}", 21u32.twice()); }"#),
        ]);
        assert_eq!(actual, expected, "edition {edition}, use {import}");
    }
}

#[test]
fn transitive_macro_export_does_not_shadow_println() {
    let (actual, expected) = zustc_and_rustc("indirect_println", &[
        ("ws.txt", "lib inner inner.rs edition=2021\nlib dep dep.rs inner edition=2021\nbin app app.rs dep edition=2021\n"),
        ("inner.rs", r#"#[macro_export] macro_rules! println { () => { std::println!("inner") }; }"#),
        ("dep.rs", "pub fn f() { inner::println!(); }"),
        ("app.rs", r#"fn main() { dep::f(); println!("outer"); }"#),
    ]);
    assert_eq!(actual, expected);
}

#[test]
fn each_version_has_its_own_extern_crate_self_alias() {
    let lib = r#"
extern crate self as syn;
pub mod parse { pub struct ParseStream(pub u8); }
mod child {
    use syn::parse::ParseStream;
    pub fn scan(x: ParseStream) -> u8 { x.0 }
}
pub fn get() -> u8 { child::scan(parse::ParseStream(21)) }
"#;
    let (actual, expected) = zustc_and_rustc("two_versions_self", &[
        ("ws.txt", "lib v_old old.rs edition=2021\nlib v_new new.rs edition=2021\nbin app app.rs v_old v_new edition=2021\n"),
        ("old.rs", lib),
        ("new.rs", &lib.replace("(21)", "(42)")),
        ("app.rs", r#"fn main() { println!("{} {}", v_old::get(), v_new::get()); }"#),
    ]);
    assert_eq!(actual, expected);
}

#[test]
fn cfg_disabled_logging_macro_keeps_its_local_definition() {
    let (actual, expected) = zustc_and_rustc("disabled_log_macro", &[
        ("ws.txt", "lib tracing tracing.rs edition=2021\nlib outer outer.rs tracing edition=2021\nlib client client.rs outer edition=2021\nbin app app.rs client edition=2021\n"),
        ("tracing.rs", r#"
#[macro_export]
macro_rules! error {
    ($($arg:tt)+) => {{ use $crate::field::{error, display}; let _: DefaultCallsite = (); }};
}
"#),
        ("outer.rs", "pub fn f() {}"),
        ("client.rs", r#"
use std::error::Error;
#[macro_use] mod trace;
macro_rules! cfg_proto { ($($item:item)*) => { $($item)* }; }
cfg_proto! { mod proto; }
pub fn run() { proto::run(); }
"#),
        ("trace.rs", r#"
macro_rules! error {
    ($($arg:tt)+) => { #[cfg(feature = "tracing")] { tracing::error!($($arg)+); } }
}
"#),
        ("proto.rs", r#"pub fn run() { error!("unused"); }"#),
        ("app.rs", r#"fn main() { client::run(); println!("ok"); }"#),
    ]);
    assert_eq!(actual, expected);
}

#[test]
fn dyn_error_formatting_across_crates_with_different_downcast_usage() {
    let (actual, expected) = zustc_and_rustc("error_slots", &[
        ("ws.txt", "lib report report.rs edition=2021\nbin app app.rs report edition=2021\n"),
        ("report.rs", r#"
use std::error::Error;
pub fn show(e: &(dyn Error + 'static)) {
    let _ = e.downcast_ref::<std::num::ParseIntError>();
    println!("{} {:?}", e, e);
}
"#),
        ("app.rs", r#"
use std::error::Error;
#[derive(Debug)]
struct Demo;
impl std::fmt::Display for Demo {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "message") }
}
impl Error for Demo {}
fn main() { report::show(&Demo); }
"#),
    ]);
    assert_eq!(actual, expected);
}

#[test]
fn extension_impl_in_raw_named_library_module_is_visible() {
    let (actual, expected) = zustc_and_rustc("raw_impl_mod", &[
        ("ws.txt", "lib ext ext.rs edition=2015\nbin app app.rs ext edition=2024\n"),
        ("ext.rs", "mod r#impl; pub trait Ext<T> { fn has(&self, key: &T) -> bool; }"),
        ("impl.rs", "use Ext; impl<T: PartialEq> Ext<T> for Option<T> { fn has(&self, key: &T) -> bool { self.as_ref() == Some(key) } }"),
        ("app.rs", r#"use ext::Ext; fn main() { println!("{}", Some("hi").has(&"hi")); }"#),
    ]);
    assert_eq!(actual, expected);
}

// (tungstenite's `impl<T, E> NonBlockingResult for StdResult<T, E>`, std's Result by a `use` alias, whose `no_block`
// a generic fn of the library calls on an `io::Result`: the interface's pruning keeps the impl for the trait's methods
// in the crate that instantiates the fn, as it keeps one written `Result<T, E>`, and one written by its path)
#[test]
fn an_impl_for_an_aliased_std_type_survives_pruning_in_dependents() {
    let (actual, expected) = zustc_and_rustc("std_alias_impl", &[
        ("ws.txt", "lib nb nb.rs edition=2021\nbin app app.rs nb edition=2021\n"),
        ("nb.rs", r#"
mod util;
use std::io::Read;
use util::{NonBlockingResult, Peek};
pub struct Machine<S> { pub stream: S, chunk: Vec<u8> }
impl<S: Read> Machine<S> {
    pub fn new(stream: S) -> Self { Machine { stream, chunk: vec![0; 4] } }
    fn read_from(&mut self) -> std::io::Result<usize> { self.stream.read(&mut self.chunk) }
    pub fn round(&mut self) -> std::io::Result<Option<usize>> {
        let read = self.read_from().no_block()?;
        Ok(read)
    }
    pub fn first(&self, at: usize) -> u8 { self.chunk.get(at).copied().peek() }
}
"#),
        ("util.rs", r#"
use std::{io::{Error as IoError, ErrorKind as IoErrorKind}, result::Result as StdResult};
pub trait NonBlockingError: Sized {
    fn into_non_blocking(self) -> Option<Self>;
}
impl NonBlockingError for IoError {
    fn into_non_blocking(self) -> Option<Self> {
        match self.kind() {
            IoErrorKind::WouldBlock => None,
            _ => Some(self),
        }
    }
}
pub trait NonBlockingResult {
    type Result;
    fn no_block(self) -> Self::Result;
}
impl<T, E: NonBlockingError> NonBlockingResult for StdResult<T, E> {
    type Result = StdResult<Option<T>, E>;
    fn no_block(self) -> Self::Result {
        match self {
            Ok(x) => Ok(Some(x)),
            Err(e) => match e.into_non_blocking() {
                Some(e) => Err(e),
                None => Ok(None),
            },
        }
    }
}
pub trait Peek<T> {
    fn peek(self) -> T;
}
impl<T: Default> Peek<T> for std::option::Option<T> {
    fn peek(self) -> T { self.unwrap_or_default() }
}
"#),
        ("app.rs", r#"
struct Wrap(std::io::Cursor<Vec<u8>>);
impl std::io::Read for Wrap {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> { self.0.read(b) }
}
fn main() {
    let mut m = nb::Machine::new(Wrap(std::io::Cursor::new(vec![1, 2, 3, 4, 5])));
    println!("{:?} {:?} {:?} {} {}", m.round(), m.round(), m.round(), m.first(0), m.first(9));
}
"#),
    ]);
    assert_eq!(actual, expected);
    assert_eq!(actual, "Ok(Some(4)) Ok(Some(1)) Ok(Some(0)) 5 0\n");
}

#[test]
fn workspace_orphans_and_extern_bindings() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_foreign_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = dir.join("workspace.txt");
    std::fs::write(&manifest, "lib dep dep.rs edition=2015\nbin app app.rs dep edition=2015\n").unwrap();
    std::fs::write(dir.join("dep.rs"), "pub trait Trait<T> {} pub struct Pair<T>(pub T); pub trait Remote {}").unwrap();
    let app = dir.join("app.rs");
    std::fs::write(&app, "fn main() {}").unwrap();
    let crates = zustc::session::read_workspace(&manifest).unwrap();
    let mut session = zustc::session::Session::new(zustc::session::Options::default());
    for (item, code) in [
        ("use dep::Remote; trait Tag {} impl<T: Remote> Tag for T {} impl Tag for i16 {}", "E0119"),
        ("use dep::Remote; trait Tag {} impl<T: Remote> Tag for T {} impl Tag for Local {}", ""),
        ("impl<T> Trait<Local> for T {}", "E0210"),
        ("impl<T> Trait<T> for u32 {}", "E0210"),
        ("impl Trait<dep::Pair<Local>> for u32 {}", "E0117"),
        ("impl Trait<i32> for Vec<Local> {}", "E0117"),
        ("extern crate dep as dep;", "E0259"),
        ("use std as dep;", "E0254"),
        ("impl Trait<Local> for u32 {}", ""),
        ("impl<T> Trait<T> for &Local {}", ""),
        ("impl<T> Trait<Local> for Vec<T> {}", ""),
        ("#[cfg(any())] extern crate dep; extern crate dep as _;", ""),
    ] {
        let src = format!("extern crate dep; use dep::Trait; struct Local;\n{item}\nfn main() {{}}");
        let result = session.check_workspace_with(&crates, &dir.join("target"), vec![], None, &[(app.clone(), src)]).unwrap();
        let errors: Vec<_> = result.iter().flat_map(|c| &c.errors).collect();
        if code.is_empty() {
            assert!(errors.is_empty(), "{item}: {errors:?}");
        } else {
            assert!(errors.iter().any(|e| e.contains("app.rs:2:") && e.contains(code)), "{item}: {errors:?}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn extern_macro_lists_and_qualified_calls() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_macro_lists_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = dir.join("workspace.txt");
    std::fs::write(&manifest, "lib dep dep.rs edition=2015\nbin app app.rs dep edition=2015\n").unwrap();
    std::fs::write(dir.join("dep.rs"), "#[macro_export] macro_rules! one { () => {} } #[macro_export] macro_rules! two { () => {} }").unwrap();
    let app = dir.join("app.rs");
    std::fs::write(&app, "fn main() {}").unwrap();
    let crates = zustc::session::read_workspace(&manifest).unwrap();
    let mut session = zustc::session::Session::new(zustc::session::Options::default());
    for (imports, body, expected) in [
        ("extern crate dep;", "two!();", "cannot find macro `two`"),
        ("#[macro_use(one)] extern crate dep;", "two!();", "cannot find macro `two`"),
        ("#[macro_use()] extern crate dep;", "one!();", "cannot find macro `one`"),
        ("#[macro_use(nope)] extern crate dep;", "", "E0469"),
        ("mod sub { #[macro_use] extern crate dep; }", "", "E0468"),
        ("#[macro_use] extern crate dep as d;", "two!();", ""),
        ("#[macro_use(one)] extern crate dep;", "one!(); dep::two!();", ""),
        ("extern crate dep; use dep::two;", "two!();", ""),
        ("extern crate dep; macro_rules! two { () => {} }", "two!();", ""),
    ] {
        let src = format!("{imports}\nfn main() {{ {body} }}");
        let result = session.check_workspace_with(&crates, &dir.join("target"), vec![], None, &[(app.clone(), src)]).unwrap();
        let errors: Vec<_> = result.iter().flat_map(|c| &c.errors).collect();
        if expected.is_empty() {
            assert!(errors.is_empty(), "{imports}: {errors:?}");
        } else {
            assert!(errors.iter().any(|e| e.contains(expected)), "{imports}: {errors:?}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn workspace_checks_allocator_conflicts_per_binary_and_unused_dependencies() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_allocators_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = dir.join("workspace.txt");
    let allocator = "#[global_allocator] static A: std::alloc::System = std::alloc::System;";
    for name in ["left", "right"] {
        std::fs::write(dir.join(format!("{name}.rs")), allocator).unwrap();
    }
    let app = dir.join("app.rs");
    let mut session = zustc::session::Session::new(zustc::session::Options::default());
    for (deps, src, expected) in [
        ("left", "extern crate left; #[cfg(any())] #[global_allocator] static B: () = ();", ""),
        ("left", "extern crate left; macro_rules! m { () => { #[global_allocator] static B: () = (); } }", ""),
        ("left", "#![deny(unused_extern_crates)] extern crate left;", "unused extern crate"),
        ("left", "#![deny(unused_crate_dependencies)]", "extern crate `left` is unused"),
        ("left", "#![deny(unused_crate_dependencies)] extern crate left as _;", ""),
        ("left right", "extern crate left; extern crate right;", "in left conflicts with global allocator in: right"),
        ("left", allocator, "in this crate conflicts with global allocator in: left"),
    ] {
        let spec = format!("lib left left.rs\nlib right right.rs\nbin app app.rs {deps} edition=2018\n");
        std::fs::write(&manifest, spec).unwrap();
        std::fs::write(&app, format!("{src}\nfn main() {{}}")).unwrap();
        let crates = zustc::session::read_workspace(&manifest).unwrap();
        let result = session.check_workspace_with(&crates, &dir.join("target"), vec![], None, &[]).unwrap();
        let errors: Vec<_> = result.iter().flat_map(|c| &c.errors).collect();
        if expected.is_empty() {
            assert!(errors.is_empty(), "{src}: {errors:?}");
        } else {
            assert!(errors.iter().any(|e| e.contains(expected)), "{src}: {errors:?}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn workspace_globs_use_the_exporting_crates_root() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_glob_privacy_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = dir.join("workspace.txt");
    std::fs::write(&manifest, "lib dep dep.rs edition=2015\nbin app app.rs dep edition=2015\n").unwrap();
    std::fs::write(dir.join("dep.rs"), "mod inner { pub struct Value(u8); pub trait Tag {} } pub use inner::*;").unwrap();
    let app = dir.join("app.rs");
    std::fs::write(&app, "fn main() {}").unwrap();
    let crates = zustc::session::read_workspace(&manifest).unwrap();
    let mut session = zustc::session::Session::new(zustc::session::Options::default());
    for (src, code) in [
        ("use dep::Tag; fn main() {}", "E0432"),
        ("fn main() { extern crate dep; use dep::Tag; }", "E0432"),
        ("extern crate dep; fn main() { let _ = dep::Value(1); }", "E0423"),
        ("extern crate dep; mod local { pub trait Tag {} } use local::*; use dep::*; fn f<T: Tag>() {} fn main() {}", "E0659"),
        ("extern crate dep; use dep::Tag; fn f<T: Tag>() {} fn main() {}", ""),
        ("extern crate dep; mod local { pub trait Tag {} } use local::*; use dep::Tag; fn f<T: Tag>() {} fn main() {}", ""),
        ("extern crate dep; use dep::Value; fn f(_: Value) {} fn main() {}", ""),
    ] {
        let result = session.check_workspace_with(&crates, &dir.join("target"), vec![], None, &[(app.clone(), src.to_owned())]).unwrap();
        let errors: Vec<_> = result.iter().flat_map(|c| &c.errors).collect();
        if code.is_empty() {
            assert!(errors.is_empty(), "{src}: {errors:?}");
        } else {
            assert!(errors.iter().any(|e| e.contains("app.rs:1:") && e.contains(code)), "{src}: {errors:?}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn workspace_imports_and_bounds_use_the_expanded_tokens_origin() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("macro_token_origins");
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = dir.join("workspace.txt");
    std::fs::write(dir.join("dep.rs"), r#"
#[macro_export]
macro_rules! imports { () => { fn check() { enum Choice { A } use Choice::*; } }; }
#[macro_export]
macro_rules! lifetime { ($name:ident) => { $name! { 'a } }; }
"#).unwrap();
    let app = dir.join("app.rs");
    std::fs::write(&app, "fn main() {}").unwrap();
    for edition in [2015, 2018] {
        std::fs::write(&manifest, format!("lib dep dep.rs edition={edition}\nbin app app.rs dep edition=2018\n")).unwrap();
        let crates = zustc::session::read_workspace(&manifest).unwrap();
        let mut session = zustc::session::Session::new(zustc::session::Options::default());
        let mut check = |source: &str| {
            let result = session.check_workspace_with(&crates, &dir.join(format!("target-{edition}")), vec![], None, &[(app.clone(), source.to_owned())]).unwrap();
            assert!(result[0].errors.is_empty() && result[1].blocked_by.is_none(), "{result:?}");
            result[1].errors.clone()
        };
        let errors = check("#[macro_use] extern crate dep;\nmod inner { imports!(); }\nfn main() {}");
        if edition == 2015 {
            assert!(errors.iter().any(|e| e.contains("app.rs:2:") && e.contains("unresolved import `Choice`")), "{errors:?}");
        } else {
            assert!(errors.is_empty(), "{errors:?}");
        }
        let src = r#"#![deny(explicit_outlives_requirements)]
#[macro_use] extern crate dep;
macro_rules! make { ($a:lifetime) => { struct Record<$a, 'b: $a> { x: &$a &'b () } }; }
lifetime!(make);
fn main() {}"#;
        let errors = check(src);
        assert!(errors.is_empty(), "{errors:?}");
        let errors = check(&src.replace("lifetime!(make)", "make!('a)"));
        assert!(errors.iter().any(|e| e.contains("outlives requirements can be inferred")), "{errors:?}");
    }
}

#[test]
fn workspace_macro_keywords_follow_the_definition_edition() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_macro_editions_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = dir.join("workspace.txt");
    std::fs::write(&manifest, "lib dep dep.rs edition=2018\nbin app app.rs dep edition=2015\n").unwrap();
    std::fs::write(dir.join("dep.rs"), r#"
#[macro_export]
macro_rules! declare {
    () => { pub fn async() {} };
    (raw) => { pub fn r#async() {} };
    ($name:ident) => { pub fn $name() {} };
}
"#).unwrap();
    let app = dir.join("app.rs");
    std::fs::write(&app, "fn main() {}").unwrap();
    let crates = zustc::session::read_workspace(&manifest).unwrap();
    let mut session = zustc::session::Session::new(zustc::session::Options::default());
    for (arg, reserved) in [("", true), ("raw", false), ("async", false)] {
        let src = format!("#[macro_use] extern crate dep;\ndeclare!({arg});\nfn main() {{}}");
        let result = session.check_workspace_with(&crates, &dir.join("target"), vec![], None, &[(app.clone(), src)]).unwrap();
        let errors: Vec<_> = result.iter().flat_map(|c| &c.errors).collect();
        if reserved {
            assert!(errors.iter().any(|e| e.contains("app.rs:2:") && e.contains("keyword `async`")), "{errors:?}");
        } else {
            assert!(errors.is_empty(), "{arg}: {errors:?}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn workspace_non_exhaustive_applies_only_outside_the_defining_crate() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_non_exhaustive_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = dir.join("workspace.txt");
    std::fs::write(&manifest, "lib dep dep.rs edition=2021\nbin app app.rs dep edition=2021\n").unwrap();
    let dep = dir.join("dep.rs");
    let app = dir.join("app.rs");
    let lib = r#"
#[non_exhaustive] pub enum State { Ready }
#[non_exhaustive] pub struct Data { pub n: u8 }
#[non_exhaustive] pub struct Hidden { pub n: u8, other: u8 }
pub enum Event { #[non_exhaustive] Record { n: u8 }, Done }
pub fn local(s: State) -> Data { match s { State::Ready => Data { n: 0 } } }
"#;
    std::fs::write(&dep, lib).unwrap();
    std::fs::write(&app, "fn main() {}").unwrap();
    let crates = zustc::session::read_workspace(&manifest).unwrap();
    let mut session = zustc::session::Session::new(zustc::session::Options::default());
    let nested = "fn f(x: Option<State>) { match x { Some(State::Ready) => (), None => () } }";
    for (body, open, error) in [
        (nested, true, "E0004"),
        (nested, false, ""),
        (nested, true, "E0004"),
        ("fn f(x: State) { match x { State::Ready => (), _ => () } }", true, ""),
        ("fn f() { let _ = Data { n: 0 }; }", true, "E0639"),
        ("extern crate dep; fn f() { let _ = dep::Hidden { n: 0 }; }", true, "E0639"),
        ("extern crate dep; fn f() { let _ = dep::Hidden { n: 0 }; }", false, "private fields"),
        ("fn f() { let _ = Event::Record { n: 1 }; }", true, "E0639"),
        ("fn f(x: Event) { match x { Event::Record { .. } => (), Event::Done => () } }", true, ""),
    ] {
        let src = format!("use dep::{{State, Data, Event}};\n{body}\nfn main() {{}}");
        let decls = if open { lib.to_owned() } else { lib.replace("#[non_exhaustive]", "") };
        let overlays = [(app.clone(), src), (dep.clone(), decls)];
        let result = session.check_workspace_with(&crates, &dir.join("target"), vec![], None, &overlays).unwrap();
        let errors: Vec<_> = result.iter().flat_map(|c| &c.errors).collect();
        if error.is_empty() {
            assert!(errors.is_empty(), "{body}: {errors:?}");
        } else {
            assert!(errors.iter().any(|e| e.contains("app.rs:2:") && e.contains(error)), "{body}: {errors:?}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn workspace_aliases_and_records_keep_private_members() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_visibility_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = dir.join("workspace.txt");
    std::fs::write(&manifest, "lib dep dep.rs edition=2015\nbin app app.rs dep edition=2015\n").unwrap();
    std::fs::write(dir.join("dep.rs"), r#"
extern "C" { fn hidden(); pub fn visible(); }
pub mod records {
    mod sealed { pub trait Marker {} }
    pub struct token { key: usize, pub tag: usize }
    pub fn token() -> token { token { key: 1, tag: 2 } }
}
"#).unwrap();
    let app = dir.join("app.rs");
    std::fs::write(&app, "fn main() {}").unwrap();
    let crates = zustc::session::read_workspace(&manifest).unwrap();
    let mut session = zustc::session::Session::new(zustc::session::Options::default());
    for (body, message) in [
        ("fn main() { unsafe { lib::hidden(); } }", "function `hidden` is private"),
        ("fn main() { unsafe { lib::visible(); } }", ""),
        ("use lib::records::sealed::Marker; fn main() {}", "module `sealed` is private"),
        ("use lib::records::token; fn main() { let t: token = token(); let _ = t.key; }", "is private (E0616)"),
        ("use lib::records::token; fn main() { let t: token = token(); let _ = t.tag; }", ""),
    ] {
        let src = format!("extern crate dep as lib;\n{body}\n");
        let result = session.check_workspace_with(&crates, &dir.join("target"), vec![], None, &[(app.clone(), src)]).unwrap();
        let errors: Vec<_> = result.iter().flat_map(|c| &c.errors).collect();
        if message.is_empty() {
            assert!(errors.is_empty(), "{body}: {errors:?}");
        } else {
            assert!(errors.iter().any(|e| e.contains(message)), "{body}: {errors:?}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn workspace_hidden_members_are_distinct_from_missing_names() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_hidden_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = dir.join("workspace.txt");
    std::fs::write(&manifest, "lib dep dep.rs edition=2021\nbin app app.rs dep edition=2021\n").unwrap();
    std::fs::write(dir.join("dep.rs"), r#"
trait Secret {}
enum Hidden { Value }
pub mod inner {
    pub struct Handle { pub n: u8 }
    impl Handle {
        fn read(&self) -> u8 { self.n }
        fn new() -> Self { Handle { n: 0 } }
        pub fn access(&self) -> u8 { self.read() }
    }
}
pub struct Handle { pub n: u8 }
"#).unwrap();
    let app = dir.join("app.rs");
    std::fs::write(&app, "fn main() {}").unwrap();
    let crates = zustc::session::read_workspace(&manifest).unwrap();
    let mut session = zustc::session::Session::new(zustc::session::Options::default());
    for (body, expected) in [
        ("fn main() { lib::inner::Handle { n: 1 }.read(); }", "method `read` is private (E0624)"),
        ("fn main() { lib::inner::Handle::new(); }", "associated function `new` is private (E0624)"),
        ("fn main() { lib::inner::Handle { n: 1 }.access(); }", ""),
        ("fn main() { lib::Handle { n: 1 }.read(); }", "no method named `read`"),
        ("fn main() { lib::inner::Handle { n: 1 }.unknown(); }", "no method named `unknown`"),
        ("fn main() { let _ = lib::Hidden::Value; }", "enum `Hidden` is private (E0603)"),
        ("struct S;\nimpl lib::Secret for S {}\nfn main() {}", "trait `Secret` is private (E0603)"),
    ] {
        let src = format!("extern crate dep as lib;\n{body}\n");
        let result = session.check_workspace_with(&crates, &dir.join("target"), vec![], None, &[(app.clone(), src)]).unwrap();
        let errors: Vec<_> = result.iter().flat_map(|c| &c.errors).collect();
        if expected.is_empty() {
            assert!(errors.is_empty(), "{body}: {errors:?}");
        } else {
            assert!(errors.iter().any(|e| e.contains(expected)), "{body}: {errors:?}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn workspace_macro_semicolon_lint_is_scoped_at_the_invocation() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_semicolon_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = dir.join("workspace.txt");
    std::fs::write(&manifest, "lib dep dep.rs edition=2021\nbin app app.rs dep edition=2021\n").unwrap();
    std::fs::write(dir.join("dep.rs"), "#[macro_export] macro_rules! flag { () => { true; } }").unwrap();
    let app = dir.join("app.rs");
    std::fs::write(&app, "fn main() {}").unwrap();
    let crates = zustc::session::read_workspace(&manifest).unwrap();
    let mut session = zustc::session::Session::new(zustc::session::Options::default());
    for (body, fail) in [
        ("fn main() { let _ = dep::flag!(); }", true),
        ("fn main() { dep::flag!(); }", false),
        ("#[allow(semicolon_in_expressions_from_non_local_macros)] fn main() { let _ = dep::flag!(); }", false),
    ] {
        let src = format!("#![deny(semicolon_in_expressions_from_non_local_macros)]\n{body}\n");
        let result = session.check_workspace_with(&crates, &dir.join("target"), vec![], None, &[(app.clone(), src)]).unwrap();
        let errors: Vec<_> = result.iter().flat_map(|c| &c.errors).collect();
        if fail {
            assert!(errors.iter().any(|e| e.contains("trailing semicolon in macro")), "{body}: {errors:?}");
        } else {
            assert!(errors.is_empty(), "{body}: {errors:?}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn crate_relative_glob_reexports_preserve_the_original_type() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_root_extern_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = dir.join("workspace.txt");
    std::fs::write(&manifest, "lib leaf leaf.rs edition=2015\nlib facade facade.rs leaf edition=2015\nbin app app.rs facade edition=2015\n").unwrap();
    std::fs::write(dir.join("leaf.rs"), "pub struct Token;").unwrap();
    let facade = dir.join("facade.rs");
    let app = dir.join("app.rs");
    std::fs::write(&facade, "").unwrap();
    std::fs::write(&app, "").unwrap();
    let crates = zustc::session::read_workspace(&manifest).unwrap();
    let mut session = zustc::session::Session::new(zustc::session::Options::default());
    for (declaration, path) in [("leaf", "leaf"), ("leaf as upstream", "upstream")] {
        let lib = format!("extern crate {declaration};\nmod inner {{ pub use crate::{path}::Token; }}\npub mod api {{ pub use crate::inner::*; }}");
        for (value, mismatch) in [("Token", true), ("facade::api::Token", false)] {
            let src = format!("extern crate facade;\nstruct Token;\nfn main() {{ let _: facade::api::Token = {value}; }}");
            let overlays = [(app.clone(), src), (facade.clone(), lib.clone())];
            let result = session.check_workspace_with(&crates, &dir.join("target"), vec![], None, &overlays).unwrap();
            let errors: Vec<_> = result.iter().flat_map(|c| &c.errors).collect();
            if mismatch {
                assert!(errors.iter().any(|e| e.contains("app.rs:3:") && e.contains("mismatched types")), "{declaration}: {errors:?}");
            } else {
                assert!(errors.is_empty(), "{declaration}: {errors:?}");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cast_lints_distinguish_external_templates_from_callers() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cast_macro_spans");
    std::fs::create_dir_all(&dir).unwrap();
    let ws = dir.join("ws.txt");
    std::fs::write(&ws, "lib fixtures macros.rs edition=2021\nbin app app.rs fixtures edition=2021\n").unwrap();
    std::fs::write(dir.join("macros.rs"), r#"
#[macro_export]
macro_rules! as_ptr { ($x:ident) => { $x as *const i32 } }
#[macro_export]
macro_rules! forward { ($e:expr) => { $e } }
"#).unwrap();
    let crates = zustc::session::read_workspace(&ws).unwrap();
    let mut session = zustc::session::Session::new(zustc::session::Options::default());
    for (call, reject) in [
        ("fixtures::as_ptr!(x)", false),
        ("fixtures::forward!(x as *const i32)", true),
        ("x as *const i32", true),
    ] {
        let src = format!("#![deny(trivial_casts)]\nfn main() {{ let x = &1i32; let _ = {call}; }}");
        std::fs::write(dir.join("app.rs"), src).unwrap();
        for _ in 0..2 {
            let check = session.check_workspace(&crates, &dir.join("target"), vec![]).unwrap();
            assert!(check[0].errors.is_empty() && check[1].blocked_by.is_none(), "{check:?}");
            if reject {
                assert!(check[1].errors.iter().any(|e| e.contains("trivial cast")), "{call} {check:?}");
            } else {
                assert!(check[1].errors.is_empty(), "{call} {check:?}");
            }
        }
    }
}

#[test]
fn deref_exposes_visible_fields_and_methods_in_workspace_builds() {
    let (got, want) = zustc_and_rustc(
        "deref_members",
        &[
            ("app.rs", r#"
pub struct Target { pub n: i32 }
impl Target { pub fn value(&self) -> i32 { self.n } }
mod inner {
    pub struct Outer { n: crate::Target }
    impl Outer {
        pub fn new() -> Self { Self { n: crate::Target { n: 7 } } }
        fn value(&self) -> i32 { 42 }
    }
    impl std::ops::Deref for Outer {
        type Target = crate::Target;
        fn deref(&self) -> &crate::Target { &self.n }
    }
    pub fn own(x: &Outer) -> i32 { x.value() }
}
fn main() {
    let x = inner::Outer::new();
    let n: i32 = x.n;
    println!("{} {} {}", n, x.value(), inner::own(&x));
}
"#),
            ("ws.txt", "bin app app.rs\n"),
        ],
    );
    assert_eq!(want, "7 7 42\n");
    assert_eq!(got, want);
}

#[test]
fn copied_static_references_reuse_the_original_allocation() {
    let (got, want) = zustc_and_rustc(
        "static_reference_copies",
        &[
            ("ws.txt", "lib store store.rs edition=2021\nbin app app.rs store edition=2021\n"),
            ("store.rs", r#"
pub static mut VALUE: &mut i32 = &mut 21;
pub static mut COPY: &mut i32 = unsafe { VALUE };
pub static PAIR: &&i32 = &&33;
"#),
            ("app.rs", r#"
use std::ptr::NonNull;
use std::slice::from_raw_parts;
static mut LOCAL: &mut i32 = unsafe { store::COPY };
static FIRST: &i32 = *store::PAIR;
const DATA: *const u16 = NonNull::dangling().as_ptr();
static EMPTY: &[u16] = unsafe { from_raw_parts(DATA, 0) };
fn main() {
    unsafe {
        println!("{}", store::VALUE as *const i32 == LOCAL as *const i32);
    }
    println!("{}", std::ptr::eq(FIRST, *store::PAIR));
    println!("{}", EMPTY.as_ptr() == DATA && EMPTY.is_empty());
}
"#),
        ],
    );
    assert_eq!(want, "true\ntrue\ntrue\n");
    assert_eq!(got, want);
}

#[test]
fn a_marker_bound_infers_an_unnamed_dependency_type() {
    let (actual, expected) = zustc_and_rustc("marker_bound", &[
        ("ws.txt", "lib widget lib.rs edition=2021\nbin app main.rs widget edition=2021\n"),
        ("lib.rs", r#"
mod inner {
    pub struct Token;
    impl Token { pub fn number(self) -> u32 { 1 } }
}
pub trait Marker {}
impl Marker for Option<inner::Token> {}
"#),
        ("main.rs", r#"
fn infer<T: widget::Marker>(x: T) -> T { x }
fn main() {
    let x = infer(None);
    if let Some(t) = x { println!("{}", t.number()); } else { println!("empty"); }
}
"#),
    ]);
    assert_eq!(actual, expected);
}

#[test]
fn competing_scalar_methods_follow_imports_across_crates() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_scalar_traits_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = dir.join("workspace.txt");
    std::fs::write(&manifest, "lib dep dep.rs edition=2021\nbin app app.rs dep edition=2021\n").unwrap();
    std::fs::write(dir.join("dep.rs"), r#"
pub trait Remote { fn pick(&self) -> u32; }
impl Remote for usize { fn pick(&self) -> u32 { 1 } }
"#).unwrap();
    let app = dir.join("app.rs");
    std::fs::write(&app, "fn main() {}").unwrap();
    let crates = zustc::session::read_workspace(&manifest).unwrap();
    let mut session = zustc::session::Session::new(zustc::session::Options::default());
    for (imports, expr, ambiguous) in [
        ("", "1usize.pick()", false),
        ("use dep::Remote;", "1usize.pick()", true),
        // The same imports and lexical scopes, with a different body.
        ("use dep::Remote;", "23usize.pick()", true),
        ("use dep::Remote;", "Remote::pick(&1usize)", false),
        ("", "1usize.pick()", false),
    ] {
        let src = format!("{imports}\ntrait Local {{ fn pick(&self) -> u32; }}\nimpl Local for usize {{ fn pick(&self) -> u32 {{ 2 }} }}\nfn main() {{ let _ = {expr}; }}");
        let result = session.check_workspace_with(&crates, &dir.join("target"), vec![], None, &[(app.clone(), src)]).unwrap();
        let errors: Vec<_> = result.iter().flat_map(|c| &c.errors).collect();
        if ambiguous {
            assert!(errors.iter().any(|e| e.contains("E0034")), "{errors:?}");
        } else {
            assert!(errors.is_empty(), "{expr} {errors:?}");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn qualified_impl_does_not_import_an_associated_function() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_assoc_scope_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = dir.join("workspace.txt");
    std::fs::write(&manifest, "lib dep dep.rs edition=2021\nbin app app.rs dep edition=2021\n").unwrap();
    std::fs::write(dir.join("dep.rs"), "pub trait Build { fn make() -> u32; }").unwrap();
    let app = dir.join("app.rs");
    std::fs::write(&app, "fn main() {}").unwrap();
    let crates = zustc::session::read_workspace(&manifest).unwrap();
    let mut session = zustc::session::Session::new(zustc::session::Options::default());
    for (imports, call, visible) in [
        // Two implementations in the same reference group. The import
        // only changes resolution on A. Keep the line layout unchanged.
        ("struct B; impl B { fn make() -> u32 { 2 } } use dep::Build;", "A::make()", true),
        ("struct B; impl B { fn make() -> u32 { 2 } }", "A::make()", false),
        ("struct B; impl B { fn make() -> u32 { 2 } }", "B::make()", true),
        ("", "A::make()", false),
        ("use dep::Build;", "A::make()", true),
        ("use dep::Build as _;", "A::make()", true),
        ("", "<A as dep::Build>::make()", true),
        ("", "A::make()", false),
    ] {
        let src = format!("{imports}\nstruct A;\nimpl dep::Build for A {{ fn make() -> u32 {{ 1 }} }}\nfn main() {{ let _ = {call}; }}");
        let result = session.check_workspace_with(&crates, &dir.join("target"), vec![], None, &[(app.clone(), src)]).unwrap();
        let errors: Vec<_> = result.iter().flat_map(|c| &c.errors).collect();
        if visible {
            assert!(errors.is_empty(), "{imports} {call} {errors:?}");
        } else {
            assert!(errors.iter().any(|e| e.contains("E0599")), "{call} {errors:?}");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}


#[test]
fn nested_function_keeps_its_private_method_scope() {
    let (got, want) = zustc_and_rustc(
        "nested_method_scope",
        &[
            ("ws.txt", "lib dep dep.rs edition=2021\nbin app app.rs dep edition=2021\n"),
            ("dep.rs", "pub fn public() {}"),
            ("app.rs", r#"
mod private {
    pub struct Visitor;
    impl Visitor {
        fn visit(&self) -> u8 { 1 }
        pub fn walk(&self) -> u8 {
            fn inner(v: &Visitor) -> u8 {
                v.visit()
            }
            inner(self)
        }
    }
}
mod other {
    pub fn run() -> u8 { crate::private::Visitor.walk() }
}
fn main() { println!("{}", other::run()); }
trait Other {
    fn other(&self) -> u8;
}
impl Other for private::Visitor {
    fn other(&self) -> u8 { 2 }
}
impl private::Visitor {
    fn other(&self) -> u8 { 3 }
}
"#),
        ],
    );
    assert_eq!(want, "1\n");
    assert_eq!(got, want);
}

#[test]
fn unsafe_op_lint_tracks_external_macro_call_origins() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("unsafe_op_macro_origins");
    std::fs::create_dir_all(&dir).unwrap();
    let ws = dir.join("ws.txt");
    std::fs::write(&ws, "lib fixtures macros.rs edition=2021\nbin app app.rs fixtures edition=2021\n").unwrap();
    std::fs::write(dir.join("macros.rs"), r#"
#[macro_export]
macro_rules! call { () => { op() }; }
#[macro_export]
macro_rules! forward { ($e:expr) => { $e }; }
"#).unwrap();
    let crates = zustc::session::read_workspace(&ws).unwrap();
    let mut session = zustc::session::Session::new(zustc::session::Options::default());
    for (body, error) in [
        ("unsafe fn test(){fixtures::call!();}", false),
        ("fn test(){fixtures::call!();}", true),
        ("unsafe fn test(){fixtures::forward!(op());}", true),
        ("unsafe fn test(){op();}", true),
        ("unsafe fn test(){fixtures::call!();}", false),
    ] {
        let src = format!("#![deny(unsafe_op_in_unsafe_fn)]\nunsafe fn op(){{}}\n{body}\nfn main(){{}}");
        std::fs::write(dir.join("app.rs"), src).unwrap();
        let results = session.check_workspace(&crates, &dir.join("target"), vec![]).unwrap();
        assert!(results[0].errors.is_empty() && results[1].blocked_by.is_none(), "{body}: {results:?}");
        if error {
            assert!(results[1].errors.iter().any(|e| e.contains("E0133")), "{body}: {results:?}");
        } else {
            assert!(results[1].errors.is_empty(), "{body}: {results:?}");
        }
    }
}

#[test]
fn reexported_extension_traits_reach_impls_for_type_aliases() {
    let (actual, expected) = zustc_and_rustc(
        "extension_aliases",
        &[
            ("ws.txt", "lib ext ext.rs edition=2021\nbin app app.rs ext edition=2021\n"),
            ("ext.rs", r#"
mod inner {
    type Handle = Box<()>;
    pub trait Inspect { fn code(&self) -> u8; }
    impl Inspect for Handle { fn code(&self) -> u8 { 11 } }
}
pub use inner::Inspect;
pub struct Rows<T>(pub Vec<T>);
impl<T> Rows<T> {
    pub fn prepare(&mut self) {
        let _read = self.0.iter();
        let _write = self.0.iter_mut();
    }
}
"#),
            ("app.rs", r#"
use ext::Inspect;
fn main() {
    let handle = Box::new(());
    ext::Rows(vec![1]).prepare();
    println!("{}", handle.code());
}
"#),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "11\n");
}

// (rgb's `pub use formats::rgb::Rgb as RGB;` with `impl<T: Add> Add for RGB<T>`: a dependent that names neither still
// takes the impls written for the new name)
#[test]
fn impls_for_a_renamed_reexport_reach_dependents() {
    let (actual, expected) = zustc_and_rustc(
        "renamed_reexport_impls",
        &[
            ("ws.txt", "lib color color.rs edition=2021\nbin app app.rs color edition=2021\n"),
            ("color.rs", r#"
mod formats {
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct Rgb<T> { pub r: T, pub g: T }
}
pub use formats::Rgb as RGB;
mod ops {
    use super::RGB;
    use std::ops::Add;
    impl<T: Add> Add for RGB<T> {
        type Output = RGB<<T as Add>::Output>;
        fn add(self, other: RGB<T>) -> Self::Output {
            RGB { r: self.r + other.r, g: self.g + other.g }
        }
    }
    impl<T> From<(T, T)> for RGB<T> {
        fn from((r, g): (T, T)) -> Self { RGB { r, g } }
    }
}
pub fn gray(v: u8) -> formats::Rgb<u8> { formats::Rgb { r: v, g: v } }
"#),
            ("app.rs", r#"
fn main() {
    let sum = color::gray(3) + color::gray(4);
    println!("{:?} {:?}", sum, color::RGB::from((1u16, 2)));
}
"#),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "Rgb { r: 7, g: 7 } Rgb { r: 1, g: 2 }\n");
}

// (`mod tests { #![cfg(test)] .. }` in the middle of a crate: the module goes, what follows it stays)
#[test]
fn a_false_inner_cfg_of_a_module_keeps_the_rest_of_the_crate() {
    let (actual, expected) = zustc_and_rustc(
        "inner_cfg_module",
        &[
            ("ws.txt", "lib dep dep.rs edition=2021\nbin app app.rs dep edition=2021\n"),
            ("dep.rs", r#"
mod before { pub fn one() -> u8 { 1 } }
mod tests {
    #![cfg(test)]
    use super::*;
    fn unused() -> Missing { missing() }
}
pub fn two() -> u8 { before::one() + 1 }
"#),
            ("app.rs", "fn main() { println!(\"{}\", dep::two()); }\n"),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "2\n");
}

#[test]
fn explicit_2015_extern_uses_prior_workspace_library() {
    use zustc::session::{Options, Session};
    let dir = std::env::temp_dir().join(format!("zustc_2015_lookup_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ws = dir.join("workspace.txt");
    std::fs::write(&ws, "lib unused unused.rs edition=2015\nlib source source.rs edition=2015\nlib middle middle.rs edition=2015\nbin app app.rs middle edition=2015\n").unwrap();
    std::fs::write(dir.join("unused.rs"), "pub fn unused() {}").unwrap();
    std::fs::write(dir.join("source.rs"), r#"
        pub trait Read<'a, T> { fn read(&'a self) -> T; }
        pub fn read<'a, T>(v: &'a dyn Read<'a, T>) -> T { v.read() }
        pub trait Label<'a>: 'a {}
        impl<'a> dyn Label<'a> { pub fn label(&self) -> usize { 9 } }
    "#).unwrap();
    std::fs::write(dir.join("middle.rs"), r#"
        extern crate source as api;
        #[cfg(any())] extern crate unused;
        struct Value;
        impl<'a> api::Read<'a, usize> for Value { fn read(&self) -> usize { 7 } }
        impl<'a> api::Label<'a> for Value {}
        pub fn check() {
            assert_eq!(api::read(&Value), 7);
            let v: &dyn api::Label = &Value;
            assert_eq!(v.label(), 9);
        }
    "#).unwrap();
    std::fs::write(dir.join("app.rs"), "extern crate middle; fn main() { middle::check(); }").unwrap();
    let opts = Options { no_cache: true, ..Options::default() };
    let crates = opts.read_workspace(&ws).unwrap();
    assert_eq!(crates[2].deps, ["source"]);
    assert_eq!(crates[3].deps, ["middle"]);
    let target = dir.join("target");
    Session::new(opts).build_workspace(&crates, &target).unwrap();
    assert!(Command::new(target.join("app")).status().unwrap().success());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn global_allocation_is_independent_of_other_allocator_traits_on_system() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("global_and_system_allocators");
    std::fs::create_dir_all(&dir).unwrap();
    let ws = dir.join("ws.txt");
    std::fs::write(&ws, "bin app app.rs edition=2024\n").unwrap();
    std::fs::write(dir.join("app.rs"), r#"
use std::alloc::{Allocator, Global, Layout, System};
use std::ptr::NonNull;

struct LocalError;
unsafe trait LocalAllocator {
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, LocalError>;
    unsafe fn deallocate(&self, ptr: NonNull<u8>, layout: Layout);
}
unsafe impl LocalAllocator for System {
    fn allocate(&self, _: Layout) -> Result<NonNull<[u8]>, LocalError> { Err(LocalError) }
    unsafe fn deallocate(&self, _: NonNull<u8>, _: Layout) { panic!("wrong allocator") }
}
fn main() {
    let layout = Layout::new::<u64>();
    let block = Global.allocate(layout).unwrap();
    unsafe { Global.deallocate(block.cast::<u8>(), layout); }
}
"#).unwrap();
    let crates = zustc::session::read_workspace(&ws).unwrap();
    let mut session = zustc::session::Session::new(zustc::session::Options { jobs: 1, no_cache: true, ..Default::default() });
    let target = dir.join("target");
    session.build_workspace(&crates, &target).unwrap();
    let (_, err, code) = run(&target.join("app"), &dir, 0);
    assert_eq!(code, Some(0), "{err}");
}

// A dependency's generic body instantiated by another crate is compiled with its lines tagged from that crate's start
// (Analysis::line_base_for): `x.borrow()` there is std's Borrow's by the program's import, as in its own crate, not by
// a scope of the combined source's lines (plotters' `RefCell::borrow(backend.borrow())` of an `Rc<RefCell<DB>>`, with
// criterion's SVGBackend)
#[test]
fn dependency_generic_body_borrow_uses_its_own_borrow_import() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("dependency_borrow_import");
    std::fs::create_dir_all(&dir).unwrap();
    let ws = dir.join("ws.txt");
    std::fs::write(&ws, "lib plot plot.rs\nlib svg svg.rs plot\nbin app app.rs plot svg\n").unwrap();
    std::fs::write(dir.join("plot.rs"), r#"
pub mod area {
    use crate::Backend;
    use std::borrow::Borrow;
    use std::cell::RefCell;
    use std::rc::Rc;
    pub struct Area<B> {
        pub backend: Rc<RefCell<B>>,
        pub width: u32,
    }
    impl<B: Backend> Area<B> {
        fn with_rc_cell(backend: Rc<RefCell<B>>) -> Self {
            let (x, y) = RefCell::borrow(backend.borrow()).size();
            Area { backend, width: x + y }
        }
    }
    impl<B: Backend> From<B> for Area<B> {
        fn from(backend: B) -> Self {
            Self::with_rc_cell(Rc::new(RefCell::new(backend)))
        }
    }
}
pub trait Backend {
    fn size(&self) -> (u32, u32);
}
pub trait IntoArea: Backend + Sized {
    fn into_area(self) -> area::Area<Self> {
        self.into()
    }
}
impl<T: Backend> IntoArea for T {}
"#).unwrap();
    std::fs::write(dir.join("svg.rs"), "pub struct Svg;\nimpl plot::Backend for Svg {\n    fn size(&self) -> (u32, u32) {\n        (1, 2)\n    }\n}\n").unwrap();
    std::fs::write(dir.join("app.rs"), "use plot::{Backend, IntoArea};\nfn main() {\n    let area = svg::Svg.into_area();\n    println!(\"{} {}\", area.width, area.backend.borrow().size().0);\n}\n").unwrap();
    let crates = zustc::session::read_workspace(&ws).unwrap();
    let mut session = zustc::session::Session::new(zustc::session::Options { jobs: 1, no_cache: true, ..Default::default() });
    let target = dir.join("target");
    let check = session.check_workspace(&crates, &target, vec![]).unwrap();
    assert!(check.iter().all(|c| c.errors.is_empty() && c.blocked_by.is_none()), "{check:?}");
    session.build_workspace(&crates, &target).unwrap();
    let (stdout, stderr, code) = run(&target.join("app"), &dir, 0);
    assert_eq!((stdout.as_str(), code), ("3 1\n", Some(0)), "{stderr}");
}

#[test]
fn blanket_imports_resolve_at_each_call_in_the_same_body() {
    let (actual, expected) = zustc_and_rustc(
        "local_blankets",
        &[
            ("ws.txt", "lib left left.rs edition=2021\nlib right right.rs edition=2021\nlib bridge bridge.rs left right edition=2021\nbin app app.rs bridge left right edition=2021\n"),
            ("left.rs", "pub trait Code { fn code(self) -> u32; }\nimpl<T> Code for T { fn code(self) -> u32 { 11 } }\n"),
            ("right.rs", "pub trait Code { fn code(self) -> u32; }\nimpl<T> Code for T { fn code(self) -> u32 { 22 } }\n"),
            ("bridge.rs", r#"
pub fn call<T: Copy>(x: T) -> u32 {
    let a = { use right::Code; x.code() };
    let b = { use left::Code; x.code() };
    a * 100 + b
}
"#),
            ("app.rs", r#"
fn main() {
    let a = { use left::Code; Some(4u8).code() };
    let b = { use right::Code; Some(4u8).code() };
    println!("{} {} {}", a, b, bridge::call(1u8));
}
"#),
        ],
    );
    assert_eq!(expected, "11 22 2211\n");
    assert_eq!(actual, expected);
}

#[test]
fn dependency_instance_uses_its_local_trait_import_with_tagged_lines() {
    // The app's glob would shadow the extension if we looked up the call
    // using the crate-relative line encoded for the dependency's object.
    let (actual, expected) = zustc_and_rustc(
        "dep_local_trait_import",
        &[
            ("ws.txt", "lib ext ext.rs edition=2021\nlib dep dep.rs ext edition=2021\nbin app app.rs dep edition=2021\n"),
            ("ext.rs", r#"
pub trait ByteExt { fn extend_byte(self) -> u32; }
impl ByteExt for u8 { fn extend_byte(self) -> u32 { self as u32 + 10 } }
"#),
            ("dep.rs", r#"
pub fn decode<T>(byte: u8, _: T) -> u32 {
    use ext::ByteExt;
    byte.extend_byte()
}
"#),
            ("app.rs", r#"
mod extra { pub trait ByteExt {} }
use extra::*;
fn main() { println!("{}", dep::decode(4, 1u32)); }
"#),
        ],
    );
    assert_eq!(actual, expected);
    assert_eq!(actual, "14\n");
}

#[test]
fn dependency_blanket_imports_follow_moved_lines_and_changed_imports() {
    let dir = std::env::temp_dir().join(format!("zustc_ws_dep_blankets_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let put = |name: &str, source: &str| std::fs::write(dir.join(name), source).unwrap();
    for (file, value) in [("left.rs", 11), ("right.rs", 22)] {
        put(file, &format!("pub trait Code {{ fn code(self) -> u32; }}\nimpl<T> Code for T {{ fn code(self) -> u32 {{ {value} }} }}\n"));
    }
    put("ws.txt", "lib left left.rs edition=2021\nlib right right.rs edition=2021\nlib bridge bridge.rs left right edition=2021\nbin app app.rs bridge edition=2021\n");
    let crates = zustc::session::read_workspace(&dir.join("ws.txt")).unwrap();
    let out = dir.join("target");
    for (lines, import, n, expected) in [(0, "left", 1, 11), (8, "left", 2, 11), (2, "right", 3, 22), (1, "right", 4, 22)] {
        put("bridge.rs", &format!("use {import}::Code;\npub fn call<T>(x: T) -> u32 {{\n    x.code()\n}}\n"));
        put("app.rs", &format!("{}fn main() {{ println!(\"{{}}\", bridge::call({n}u8)); }}\n", "\n".repeat(lines)));
        // Reopen the cache on every build, including after the app has shrunk.
        let mut session = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
        session.build_workspace(&crates, &out).unwrap();
        assert_eq!(run(&out.join("app"), &dir, 0), (format!("{expected}\n"), String::new(), Some(0)));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn same_named_extensions_on_result_follow_the_callers_import() {
    let (got, want) = zustc_and_rustc(
        "result_extension_imports",
        &[
            ("reader.rs", r#"pub struct Error;
pub type Result<T> = core::result::Result<T, Error>;
pub(crate) trait Context { fn code(self) -> u16; }
impl<T> Context for Result<T> {
    fn code(self) -> u16 { 11 }
}
pub fn own() -> u16 { let r: Result<u8> = Ok(1); r.code() }
"#),
            ("report.rs", r#"pub trait Context { fn code(self) -> u16; }
impl<T, E> Context for Result<T, E> {
    fn code(self) -> u16 { 22 }
}
"#),
            ("app.rs", r#"use report::Context;
fn main() {
    let value: reader::Result<u8> = Ok(2);
    println!("{} {}", reader::own(), value.code());
}"#),
            ("ws.txt", "lib reader reader.rs edition=2021\nlib report report.rs edition=2021\nbin app app.rs reader report edition=2021\n"),
        ],
    );
    assert_eq!(want, "11 22\n");
    assert_eq!(got, want);
}

#[test]
fn callback_tokens_keep_their_defining_crate_in_generated_exports() {
    let (got, want) = zustc_and_rustc(
        "callback_generated_export",
        &[
            ("provider.rs", r#"pub struct Tag(pub u32);
macro_rules! describe {
    ($callback:ident) => { $callback! { $crate::Tag } };
}
macro_rules! make {
    ($($tokens:tt)*) => {
        #[macro_export]
        macro_rules! visit {
            ($cb:ident) => { $cb!($($tokens)*); };
        }
    };
}
describe!(make);
"#),
            ("app.rs", r#"struct Tag;
mod nested {
    macro_rules! handler {
        ($ty:ty) => { pub fn run(value: $ty) -> u32 { value.0 } };
    }
    provider::visit!(handler);
}
fn main() { println!("{}", nested::run(provider::Tag(42))); }"#),
            ("ws.txt", "lib provider provider.rs edition=2021\nbin app app.rs provider edition=2021\n"),
        ],
    );
    assert_eq!(want, "42\n");
    assert_eq!(got, want);
}

#[test]
fn local_dependency_field_positions_and_names_invalidate_callers() {
    use zustc::session::{Options, Session, read_workspace};
    let dir = std::env::temp_dir().join(format!("zustc_dependent_fields_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ws = dir.join("ws.txt");
    std::fs::write(&ws, "lib data data.rs\nbin app app.rs data\n").unwrap();
    std::fs::write(dir.join("app.rs"), r#"
fn value(p: data::Pair) -> i32 { p.x }
fn main() { println!("{}", value(data::get())); }
"#).unwrap();
    let out = dir.join("target");
    let crates = read_workspace(&ws).unwrap();
    let session = || Session::new(Options { edition: 2021, ..Options::default() });
    for (fields, init, valid) in [
        ("pub x: i32, pub y: i32", "x: 1, y: 2", true),
        ("pub y: i32, pub x: i32", "x: 1, y: 2", true),
        ("pub y: i32, pub z: i32", "z: 1, y: 2", false),
        ("pub y: i32, pub x: i32", "x: 1, y: 2", true),
    ] {
        std::fs::write(dir.join("data.rs"), format!(
            "pub struct Pair {{ {fields} }}\npub fn get() -> Pair {{ Pair {{ {init} }} }}\n"
        )).unwrap();
        let checks = session().check_workspace(&crates, &out, vec![]).unwrap();
        let build = session().build_workspace(&crates, &out);
        if valid {
            assert!(checks.iter().all(|c| c.errors.is_empty()), "{checks:?}");
            build.unwrap();
            let (stdout, stderr, status) = run(&out.join("app"), &dir, 0);
            assert_eq!(status, Some(0), "{stderr}");
            assert_eq!(stdout, "1\n");
        } else {
            assert!(checks[1].errors.iter().any(|e| e.contains("field") && e.contains('x')), "{checks:?}");
            assert!(build.is_err(), "field removal reused stale code");
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn check_after_build_revalidates_previous_checks_and_live_inputs() {
    use zustc::session::{Options, Session, read_workspace};
    let dir = std::env::temp_dir().join(format!("zustc_check_inputs_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("target");
    let ws = dir.join("workspace.txt");
    let dep = dir.join("dep.rs");
    let app = dir.join("app.rs");
    let input = out.join("zust-ws.check-inputs");
    std::fs::write(&ws, "lib dep dep.rs\nbin app app.rs dep\n").unwrap();
    let crates = read_workspace(&ws).unwrap();
    let session = || Session::new(Options { edition: 2021, ..Options::default() });
    let check = || session().check_workspace(&crates, &out, vec![]).unwrap();
    let write_app = |n| std::fs::write(&app, format!("fn main() {{\n    let _ = dep::use_it({n}u8);\n}}\n")).unwrap();
    std::fs::write(&dep, "pub fn use_it(x: u8) -> u8 { x }").unwrap();
    write_app(14);
    session().build_workspace(&crates, &out).unwrap();
    assert!(!input.exists());
    assert!(check().iter().all(|c| c.errors.is_empty()));
    let old = std::fs::read(out.join("app.chk")).unwrap();

    write_app(15);
    session().build_workspace(&crates, &out).unwrap();
    assert!(input.exists());
    assert_eq!(std::fs::read(out.join("app.chk")).unwrap(), old);
    assert!(check().iter().all(|c| c.errors.is_empty()));
    assert_ne!(std::fs::read(out.join("app.chk")).unwrap(), old);

    let failed = vec![("dep".to_string(), "plan failed".to_string())];
    let reports = session().check_workspace(&crates, &out, failed).unwrap();
    assert_eq!(reports[0].errors, ["plan failed"]);
    assert!(reports[1].blocked_by.is_some());
    let overlay = [(app.clone(), "fn main() { let _: u32 = false; }".to_string())];
    let reports = session().check_workspace_with(&crates, &out, vec![], None, &overlay).unwrap();
    assert!(!reports[1].errors.is_empty());

    // A build alone cannot replace missing check results, and an
    // incomplete hint must never be necessary to check a workspace.
    std::fs::remove_file(out.join("dep.chk")).unwrap();
    assert!(check().iter().all(|c| c.errors.is_empty()));
    assert!(out.join("dep.chk").exists());
    std::fs::write(&input, b"incomplete").unwrap();
    assert!(check().iter().all(|c| c.errors.is_empty()));
    write_app(16);
    session().build_workspace(&crates, &out).unwrap();
    std::fs::write(dep, "pub fn use_it(x: bool) -> bool { x }").unwrap();
    let reports = check();
    assert!(!reports[1].errors.is_empty(), "{reports:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn discarded_integer_checks_require_success_and_matching_dependencies() {
    use zustc::session::{Options, Session, read_workspace};
    let dir = std::env::temp_dir().join(format!("zustc_discarded_args_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ws = dir.join("workspace.txt");
    let out = dir.join("target");
    let record = out.join("app.check-discarded");
    std::fs::write(&ws, "lib dep dep.rs\nbin app app.rs dep\n").unwrap();
    std::fs::write(dir.join("dep.rs"), "pub fn use_it(x: u8) -> u8 { x }").unwrap();
    let crates = read_workspace(&ws).unwrap();
    let check = |arg: &str, extra: &str, fresh: bool| {
        let mut s = Session::new(Options { edition: 2021, no_cache: fresh, ..Options::default() });
        std::fs::write(dir.join("app.rs"), format!("fn main() {{\n    let _ = dep::use_it({arg});\n    {extra}\n}}\n")).unwrap();
        let checks = s.check_workspace(&crates, &out, vec![]).unwrap();
        checks.into_iter().flat_map(|x| x.errors).collect::<Vec<_>>()
    };
    let bad = |arg: &str, extra: &str| {
        let errors = check(arg, extra, false);
        assert!(!errors.is_empty(), "{arg} {extra}");
        assert_eq!(errors, check(arg, extra, true));
    };
    bad("14u32", "");
    assert!(!record.exists());
    assert!(check("14u8", "", false).is_empty());
    let key = std::fs::read(&record).unwrap();
    assert!(check("15u8", "", false).is_empty());
    assert_eq!(std::fs::read(&record).unwrap(), key);
    bad("16u32", "");
    bad("16u8", "let x: bool = 1u8;");
    bad("256u8", "");
    std::fs::write(dir.join("dep.rs"), "pub fn use_it(x: bool) -> bool { x }").unwrap();
    bad("16u8", "");
    std::fs::remove_dir_all(dir).unwrap();
}

/// Two crates' traits with a method of one name for one type (ctutils' CtEq and subtle's ConstantTimeEq, elliptic-curve):
/// a path's trait gives the method, in a dependency's impl, and a method call takes the one in scope
#[test]
fn a_methods_trait_across_crates() {
    let (got, want) = zustc_and_rustc(
        "method_trait",
        &[
            ("ws.txt", "lib ctu ctu.rs edition=2021\nlib subtle subtle.rs ctu edition=2021\nlib form form.rs ctu subtle edition=2021\nlib elem elem.rs ctu subtle form edition=2021\nbin app app.rs ctu subtle form elem edition=2021\n"),
            ("ctu.rs", r#"#[derive(Clone, Copy, Debug)]
pub struct Choice(pub u8);
pub trait CtEq<Rhs = Self> where Rhs: ?Sized { fn ct_eq(&self, o: &Rhs) -> Choice; }
impl CtEq for u32 { fn ct_eq(&self, o: &Self) -> Choice { Choice((*self == *o) as u8) } }
"#),
            ("subtle.rs", r#"#[derive(Clone, Copy, Debug)]
pub struct Choice(pub u8);
impl From<Choice> for ctu::Choice { fn from(c: Choice) -> Self { ctu::Choice(c.0 + 40) } }
impl From<ctu::Choice> for Choice { fn from(c: ctu::Choice) -> Self { Choice(c.0 + 20) } }
pub trait ConstantTimeEq { fn ct_eq(&self, o: &Self) -> Choice; }
impl ConstantTimeEq for u32 { fn ct_eq(&self, o: &Self) -> Choice { Choice((*self == *o) as u8 + 10) } }
"#),
            ("form.rs", r#"use ctu::{Choice, CtEq};
use std::marker::PhantomData;
pub trait Params<const L: usize> {}
pub struct Form<M: Params<L>, const L: usize> { pub f: u32, pub p: PhantomData<M> }
impl<M, const L: usize> CtEq for Form<M, L> where M: Params<L> {
    fn ct_eq(&self, o: &Self) -> Choice { CtEq::ct_eq(&self.f, &o.f) }
}
impl<M, const L: usize> subtle::ConstantTimeEq for Form<M, L> where M: Params<L> {
    fn ct_eq(&self, o: &Self) -> subtle::Choice { CtEq::ct_eq(&self.f, &o.f).into() }
}
"#),
            ("elem.rs", r#"use form::{Form as MontyForm, Params};
use subtle::{Choice, ConstantTimeEq};
pub trait FieldParams<const L: usize>: Params<L> {}
pub struct Elem<M: FieldParams<L>, const L: usize> { pub inner: MontyForm<M, L> }
impl<M, const L: usize> ConstantTimeEq for Elem<M, L> where M: FieldParams<L> {
    fn ct_eq(&self, other: &Self) -> Choice { self.inner.ct_eq(&other.inner) }
}
impl<M, const L: usize> ctu::CtEq for Elem<M, L> where M: FieldParams<L> {
    fn ct_eq(&self, other: &Self) -> ctu::Choice { ConstantTimeEq::ct_eq(self, other).into() }
}
pub struct Pair<T>(pub T, pub T);
impl<T: ctu::CtEq> Pair<T> {
    pub fn same(&self) -> ctu::Choice { self.0.ct_eq(&self.1) }
}
pub fn bounded<T: ctu::CtEq>(a: &T, b: &T) -> u8 { a.ct_eq(b).0 }
pub fn bounded_where<T>(a: T, b: T) -> u8 where T: ctu::CtEq { a.ct_eq(&b).0 }
"#),
            ("app.rs", r#"struct P;
impl form::Params<4> for P {}
impl elem::FieldParams<4> for P {}
fn main() {
    use subtle::ConstantTimeEq;
    let m = |f| elem::Elem::<P, 4> { inner: form::Form { f, p: std::marker::PhantomData } };
    println!("{:?} {:?}", m(3).ct_eq(&m(3)), m(3).ct_eq(&m(4)));
    println!("{:?}", ctu::CtEq::ct_eq(&m(3), &m(3)));
    println!("{:?} {} {}", elem::Pair(m(3), m(3)).same(), elem::bounded(&m(1), &m(1)), elem::bounded_where(m(1), m(2)));
}
"#),
        ],
    );
    assert_eq!(want, "Choice(21) Choice(20)\nChoice(61)\nChoice(61) 61 60\n");
    assert_eq!(got, want);
}

/// The method a path's trait gives, `CtLt::ct_lt(uint, &P::M)`, beside a provided one of another crate's trait, and the
/// conversion of its result to the parameter's type (primefield)
#[test]
fn a_paths_trait_beside_a_provided_method() {
    let (got, want) = zustc_and_rustc(
        "path_trait",
        &[
            ("ws.txt", "lib ctu ctu.rs edition=2021\nlib subtle subtle.rs ctu edition=2021\nlib big big.rs ctu subtle edition=2021\nlib elem elem.rs ctu subtle big edition=2021\nbin app app.rs ctu subtle big elem edition=2021\n"),
            ("ctu.rs", r#"#[derive(Clone, Copy, Debug)]
pub struct Choice(pub u8);
pub trait CtLt { fn ct_lt(&self, o: &Self) -> Choice; }
impl CtLt for u32 { fn ct_lt(&self, o: &Self) -> Choice { Choice((*self < *o) as u8) } }
"#),
            ("subtle.rs", r#"#[derive(Clone, Copy, Debug)]
pub struct Choice(pub u8);
#[derive(Clone, Copy, Debug)]
pub struct CtOption<T>(pub T, pub Choice);
impl<T> CtOption<T> { pub fn new(t: T, c: Choice) -> Self { CtOption(t, c) } }
impl From<Choice> for ctu::Choice { fn from(c: Choice) -> Self { ctu::Choice(c.0 + 40) } }
impl From<ctu::Choice> for Choice { fn from(c: ctu::Choice) -> Self { Choice(c.0 + 20) } }
pub trait ConstantTimeGreater { fn ct_gt(&self, o: &Self) -> Choice; }
pub trait ConstantTimeLess: ConstantTimeGreater { fn ct_lt(&self, o: &Self) -> Choice { Choice(self.ct_gt(o).0 ^ 1) } }
"#),
            ("big.rs", r#"use ctu::{Choice, CtLt};
#[derive(Clone, Copy, Debug)]
pub struct Uint<const L: usize>(pub [u32; L]);
impl<const L: usize> CtLt for Uint<L> { fn ct_lt(&self, o: &Self) -> Choice { self.0[0].ct_lt(&o.0[0]) } }
impl<const L: usize> subtle::ConstantTimeGreater for Uint<L> { fn ct_gt(&self, o: &Self) -> subtle::Choice { subtle::Choice((self.0[0] > o.0[0]) as u8) } }
impl<const L: usize> subtle::ConstantTimeLess for Uint<L> { fn ct_lt(&self, o: &Self) -> subtle::Choice { CtLt::ct_lt(self, o).into() } }
"#),
            ("elem.rs", r#"use big::Uint;
use std::marker::PhantomData;
use subtle::{Choice, ConstantTimeLess, CtOption};
pub trait Params<const L: usize> { const M: Uint<L>; fn modulus() -> &'static Uint<L>; }
#[derive(Debug)]
pub struct Elem<P: Params<L>, const L: usize>(pub Uint<L>, PhantomData<P>);
impl<P: Params<L>, const L: usize> Elem<P, L> {
    pub fn from_uint(uint: &Uint<L>) -> CtOption<Self> {
        let is_some = ctu::CtLt::ct_lt(uint, &P::M);
        CtOption::new(Elem(*uint, PhantomData), is_some.into())
    }
    pub fn less(&self, uint: &Uint<L>) -> Choice { self.0.ct_lt(uint) }
}
"#),
            ("app.rs", r#"struct Q;
impl elem::Params<4> for Q { const M: big::Uint<4> = big::Uint([7; 4]); fn modulus() -> &'static big::Uint<4> { static M: big::Uint<4> = big::Uint([7; 4]); &M } }
fn main() {
    let e = elem::Elem::<Q, 4>::from_uint(&big::Uint([3; 4]));
    println!("{:?} {:?} {:?}", e.0.0, e.1, e.0.less(&big::Uint([4; 4])));
}
"#),
        ],
    );
    assert_eq!(want, "Uint([3, 3, 3, 3]) Choice(21) Choice(21)\n");
    assert_eq!(got, want);
}

/// A const argument in braces in a dependency's signature, `-> Words<{ <P as Params>::LIMBS }> {`, is not the fn's body,
/// which is left out of what its users read (p256's `to_bytes`)
#[test]
fn a_const_argument_in_a_dependencys_return_type() {
    let (got, want) = zustc_and_rustc(
        "brace_argument",
        &[
            ("ws.txt", "lib a a.rs edition=2021\nbin app app.rs a edition=2021\n"),
            ("a.rs", r#"pub trait Params {
    const LIMBS: usize;
}
#[derive(Clone, Copy)]
pub struct P;
impl Params for P {
    const LIMBS: usize = 3;
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Words<const N: usize>(pub [u8; N]);
#[derive(Clone, Copy)]
pub struct Elem(pub u8);
impl Elem {
    pub fn words(self) -> Words<{ <P as Params>::LIMBS }> {
        Words([self.0; 3])
    }
}
pub fn two(x: u8) -> Words<{ 1 + 1 }> {
    Words([x, x + 1])
}
"#),
            ("app.rs", r#"fn main() {
    println!("{:?} {:?}", a::Elem(7).words(), a::two(4));
}
"#),
        ],
    );
    assert_eq!(want, "Words([7, 7, 7]) Words([4, 5])\n");
    assert_eq!(got, want);
}

/// Lengths that only running a library's `const fn`s gives (a number read from hexadecimal digits, a match on an
/// Option), in the library and in the program that uses it (primefield's `MODULUS.bits()`, p256)
#[test]
fn a_length_from_a_librarys_const_fns() {
    let (got, want) = zustc_and_rustc(
        "run_constants",
        &[
            ("ws.txt", "lib a a.rs edition=2021\nbin app app.rs a edition=2021\n"),
            ("a.rs", r#"#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Uint<const N: usize> {
    pub limbs: [u64; N],
}

impl<const N: usize> Uint<N> {
    pub const ZERO: Self = Uint { limbs: [0; N] };

    /// The number that hexadecimal digits write, the most significant first
    pub const fn from_hex(text: &str) -> Self {
        let digits = text.as_bytes();
        let mut out = Self::ZERO;
        let mut k = 0;
        while k < digits.len() {
            let digit = match digits[digits.len() - 1 - k] {
                d @ b'0'..=b'9' => d - b'0',
                d @ b'a'..=b'f' => d - b'a' + 10,
                _ => panic!("not a digit"),
            };
            out.limbs[k / 16] |= (digit as u64) << (4 * (k % 16));
            k += 1;
        }
        out
    }

    pub const fn bits(&self) -> u32 {
        let mut k = N;
        while k > 0 {
            k -= 1;
            if self.limbs[k] != 0 {
                return 64 * k as u32 + 64 - self.limbs[k].leading_zeros();
            }
        }
        0
    }
}

#[derive(Clone, Copy)]
pub struct Odd<T>(pub T);

impl<const N: usize> Odd<Uint<N>> {
    pub const fn new(value: Uint<N>) -> Option<Self> {
        if value.limbs[0] & 1 == 1 { Some(Odd(value)) } else { None }
    }
}

impl<T> Odd<T> {
    pub const fn as_ref(&self) -> &T {
        &self.0
    }
}

pub struct Params<const N: usize> {
    modulus: Odd<Uint<N>>,
    pub shift: u32,
}

impl<const N: usize> Params<N> {
    pub const fn new(modulus: Odd<Uint<N>>) -> Self {
        let shift = 64 * N as u32 - modulus.as_ref().bits();
        Params { modulus, shift }
    }

    pub const fn modulus(&self) -> &Odd<Uint<N>> {
        &self.modulus
    }
}

pub const PARAMS: Params<4> = match Odd::new(Uint::from_hex("1ffffffffffffffffffffffffffffffebaaedce6af48a03bbfd25e8cd0364141")) {
    Some(modulus) => Params::new(modulus),
    None => panic!("an even modulus"),
};
pub const LENGTH: usize = PARAMS.modulus().as_ref().bits().div_ceil(8) as usize;

pub struct Bytes<const N: usize>(pub [u8; N]);

impl<const N: usize> Bytes<N> {
    pub const SIZE: usize = N;
}

pub type Repr = Bytes<{ PARAMS.modulus().as_ref().bits().div_ceil(8) as usize }>;

pub struct Element {
    pub bytes: [u8; LENGTH],
    pub extra: [u16; (PARAMS.shift as usize) + 1],
}

pub fn repr(x: &Uint<4>) -> Repr {
    let mut out = Bytes([0; Repr::SIZE]);
    for (k, byte) in out.0.iter_mut().enumerate() {
        *byte = (x.limbs[k / 8] >> (8 * (k % 8))) as u8;
    }
    out
}
"#),
            ("app.rs", r#"use a::{Element, LENGTH, PARAMS, Repr};

fn first(bytes: &[u8; LENGTH]) -> u8 {
    bytes[0]
}

fn main() {
    let r: Repr = a::repr(PARAMS.modulus().as_ref());
    println!("{} {} {:02x?}", Repr::SIZE, std::mem::size_of::<Repr>(), r.0);
    let e = Element { bytes: r.0, extra: [7; PARAMS.shift as usize + 1] };
    println!("{} {:?} {} {}", e.bytes.len(), e.extra, std::mem::size_of::<Element>(), first(&e.bytes));
}
"#),
        ],
    );
    assert_eq!(want.lines().last(), Some("32 [7, 7, 7, 7] 40 65"));
    assert_eq!(got, want);
}

/// Two crates' traits with a method of one name for one type (tracing-core's Subscriber and tracing-subscriber's Layer),
/// in the impl of the one that the module does not import: it is in scope there, so a call may be of either
#[test]
fn a_method_of_the_trait_being_implemented() {
    let (got, want) = zustc_and_rustc(
        "own_trait_method",
        &[
            ("ws.txt", "lib ev ev.rs edition=2021\nlib sub sub.rs ev edition=2021\nbin app app.rs ev sub edition=2021\n"),
            ("ev.rs", r#"pub trait Subscriber {
    fn enabled(&self, level: u32) -> bool;
    fn hint(&self) -> Option<u32> {
        None
    }
}
"#),
            ("sub.rs", r#"pub mod layer {
    use ev::Subscriber;

    pub struct Context(pub u32);

    pub trait Layer<S: Subscriber> {
        fn enabled(&self, level: u32, context: Context) -> bool {
            level > context.0
        }
        fn hint(&self) -> Option<u32> {
            Some(100)
        }
    }

    pub struct Layered<L, I> {
        pub layer: L,
        pub inner: I,
    }

    impl<L: Layer<S>, S: Subscriber> Subscriber for Layered<L, S> {
        fn enabled(&self, level: u32) -> bool {
            self.layer.enabled(level, Context(2)) && self.inner.enabled(level)
        }
        fn hint(&self) -> Option<u32> {
            self.inner.hint().map(|hint| hint + 1)
        }
    }

    impl<S: Subscriber, A: Layer<S>, B: Layer<S>> Layer<S> for Layered<A, B> {
        fn enabled(&self, level: u32, context: Context) -> bool {
            self.layer.enabled(level, Context(context.0)) || self.inner.enabled(level, context)
        }
        fn hint(&self) -> Option<u32> {
            self.layer.hint()
        }
    }
}

pub mod fmt {
    use crate::layer::{Layer as _, Layered};

    pub struct Formatter;

    impl ev::Subscriber for Formatter {
        fn enabled(&self, level: u32) -> bool {
            level < 9
        }
        fn hint(&self) -> Option<u32> {
            Some(9)
        }
    }

    pub struct Filter;

    impl<S: ev::Subscriber> crate::layer::Layer<S> for Filter {}

    pub struct Subscriber<F = Filter> {
        inner: Layered<F, Formatter>,
    }

    pub fn subscriber() -> Subscriber {
        Subscriber { inner: Layered { layer: Filter, inner: Formatter } }
    }

    impl<F> ev::Subscriber for Subscriber<F>
    where
        Layered<F, Formatter>: ev::Subscriber,
    {
        fn enabled(&self, level: u32) -> bool {
            self.inner.enabled(level)
        }
        fn hint(&self) -> Option<u32> {
            self.inner.hint()
        }
    }
}
"#),
            ("app.rs", r#"fn main() {
    use ev::Subscriber;
    let subscriber = sub::fmt::subscriber();
    println!("{} {} {}", subscriber.enabled(1), subscriber.enabled(5), subscriber.enabled(10));
    println!("{:?}", subscriber.hint());
}
"#),
        ],
    );
    assert_eq!(want, "false true false\nSome(10)\n");
    assert_eq!(got, want);
}

#[test]
fn std_module_import_beside_a_glob_and_a_fn_of_its_name() {
    // cexpr's `use std::char;`, `use nom::character::complete::{char, ..};` and `use nom::*;`: the module, the fn and
    // the primitive type are three things of one name
    let (got, want) = zustc_and_rustc(
        "std_module_beside_glob",
        &[
            ("ws.txt", "lib nomx nomx.rs edition=2018\nlib cex cex.rs nomx edition=2018\nbin app app.rs cex edition=2021\n"),
            ("nomx.rs", r#"
pub mod character {
    pub mod complete {
        pub fn char(c: char) -> impl Fn(&str) -> Option<char> {
            move |text| text.chars().next().filter(|&d| d == c)
        }
        pub fn one_of(set: &'static str) -> impl Fn(&str) -> Option<char> {
            move |text| text.chars().next().filter(|&d| set.contains(d))
        }
    }
}
pub mod internal {
    pub enum Needed {
        Size(usize),
    }
}
pub use self::internal::*;
"#),
            ("cex.rs", r#"
pub mod literal {
    use nomx::character::complete::{char, one_of};
    use nomx::*;
    use std::char;
    use std::str::{self, FromStr};
    #[derive(Debug)]
    pub enum CChar {
        Char(char),
        Raw(u64),
    }
    pub fn escaped(text: &str) -> Option<CChar> {
        let found = char('\\')(text)?;
        char::from_u32(found as u32 + 1).map(CChar::Char)
    }
    pub fn show() {
        let _ = Needed::Size(1);
        println!("{:?} {:?} {:?}", escaped("\\x"), escaped("y"), one_of("ab")("b"));
        println!("{:?} {:?} {:?}", str::from_utf8(b"a"), u8::from_str("3"), CChar::Raw(1));
    }
}
"#),
            ("app.rs", r#"
fn main() {
    cex::literal::show();
}
"#),
        ],
    );
    assert_eq!(want, "Some(Char(']')) None Some('b')\nOk(\"a\") Ok(3) Raw(1)\n");
    assert_eq!(got, want);
}

#[test]
fn where_clause_with_the_traits_default_argument_meets_a_dependency_impl() {
    // elliptic-curve and p256: `where Self: CtEq` with `trait CtEq<Rhs = Self>`, for a fn of a trait another crate
    // declares under the same name (the generic body, which only a check looks at)
    let dir = std::env::temp_dir().join(format!("zustc_ws_where_default_argument_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (file, text) in [
        ("ws.txt", "lib a a.rs edition=2018\nlib b b.rs a edition=2021\nbin app app.rs b a edition=2021\n"),
        ("a.rs", r#"
pub trait ConstantTimeEq {
    fn ct_eq(&self, other: &Self) -> bool;
}
"#),
        ("b.rs", r#"
pub trait CtEq<Rhs = Self>
where
    Rhs: ?Sized,
{
    fn ct_eq(&self, other: &Rhs) -> u8;
}
pub trait CtEqSlice: CtEq + Sized {}
impl CtEq for u8 {
    fn ct_eq(&self, other: &u8) -> u8 {
        (self == other) as u8
    }
}
impl CtEqSlice for u8 {}
impl<T: CtEqSlice> CtEq for [T] {
    fn ct_eq(&self, other: &[T]) -> u8 {
        self.iter().zip(other).all(|(a, b)| a.ct_eq(b) != 0) as u8
    }
}
impl<T, const N: usize> CtEq for [T; N]
where
    T: CtEqSlice,
{
    fn ct_eq(&self, other: &[T; N]) -> u8 {
        self.as_slice().ct_eq(other.as_slice())
    }
}
pub struct CtOption<T> {
    value: T,
    some: u8,
}
impl<T> CtOption<T> {
    pub fn new(value: T) -> Self {
        CtOption { value, some: 1 }
    }
}
impl<T: CtEq> CtEq for CtOption<T> {
    fn ct_eq(&self, other: &CtOption<T>) -> u8 {
        (self.some & other.some & self.value.ct_eq(&other.value)) | ((1 - self.some) & (1 - other.some))
    }
}
impl<T: CtEq> CtEqSlice for CtOption<T> {}
impl<T> a::ConstantTimeEq for CtOption<T>
where
    Self: CtEq,
{
    fn ct_eq(&self, other: &Self) -> bool {
        CtEq::ct_eq(self, other) != 0
    }
}
"#),
        ("app.rs", r#"
use a::ConstantTimeEq;
fn main() {
    let some = b::CtOption::new([1u8, 2]);
    println!("{} {}", some.ct_eq(&b::CtOption::new([1u8, 2])), some.ct_eq(&b::CtOption::new([1u8, 3])));
}
"#),
    ] {
        std::fs::write(dir.join(file), text).unwrap();
    }
    let crates = zustc::session::read_workspace(&dir.join("ws.txt")).unwrap();
    rustc_build(&crates, &dir.join("target_rustc"));
    let mut session = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
    let checks = session.check_workspace(&crates, &dir.join("target"), vec![]).unwrap();
    let errors: Vec<_> = checks.into_iter().flat_map(|x| x.errors).collect();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(errors.is_empty(), "{errors:?}");
}
