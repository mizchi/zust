//! `zustc --test`: a crate's `#[test]` functions with the harness of zust_syntax::test_harness (a test per process,
//! libtest's command line), against what rustc's `--test` build of the same file does. And `--cfg`.

use std::path::{Path, PathBuf};
use std::process::Command;

const ZUSTC: &str = env!("CARGO_BIN_EXE_zustc");

fn dir(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn out(exe: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let o = Command::new(exe).args(args).output().unwrap();
    (o.status.code(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
}

/// The tests rustc's harness lists, each with what it reports: "ok", "FAILED" or "ignored"
fn outcomes(stdout: &str) -> Vec<(String, String)> {
    stdout
        .lines()
        .filter_map(|l| l.strip_prefix("test ")?.split_once(" ... ").map(|(n, r)| (n.trim_end_matches(" - should panic").to_string(), r.to_string())))
        .collect::<std::collections::BTreeMap<_, _>>()
        .into_iter()
        .collect()
}

#[test]
fn harness_like_rustc() {
    let d = dir("test_harness");
    let src = Path::new("tests/test_harness/lib.rs");
    let z = d.join("z");
    let o = Command::new(ZUSTC).args(["--test", "--no-cache"]).arg(src).arg("-o").arg(&z).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let r = d.join("r");
    let o = Command::new("rustc").args(["--test", "--edition", "2021", "-Awarnings"]).arg(src).arg("-o").arg(&r).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    // (the default list and libtest's terse form, with and without --ignored)
    for a in [&["--list"][..], &["--list", "--format", "terse"][..], &["--list", "--format", "terse", "--ignored"][..]] {
        assert_eq!(out(&z, a).1, out(&r, a).1, "{a:?}");
    }
    // (the whole run, each test in a child: the same outcomes and the same exit code)
    let (zc, zo, _) = out(&z, &[]);
    let (rc, ro, _) = out(&r, &[]);
    assert_eq!(outcomes(&zo), outcomes(&ro), "\n{zo}\n---\n{ro}");
    assert_eq!(zc, rc);
    let tail = |s: &str| s.lines().rfind(|l| l.starts_with("test result:")).map(|l| l.split("; finished").next().unwrap().to_string());
    assert_eq!(tail(&zo), tail(&ro));
    let seconds = zo.lines().rfind(|l| l.starts_with("test result:")).unwrap().split_once("; finished in ").unwrap().1;
    assert!(seconds.strip_suffix('s').unwrap().parse::<f64>().is_ok(), "{zo}");
    // (one test, as nextest and zago run them: the exit code says it)
    for (name, extra) in [("tests::adds", &[][..]), ("tests::fails", &[]), ("tests::panics", &[]), ("tests::panics_wrong", &[]), ("tests::result", &[]), ("tests::slow", &["--ignored"][..])] {
        let mut a = vec![name, "--exact", "--nocapture"];
        a.extend(extra);
        assert_eq!(out(&z, &a).0 == Some(0), out(&r, &a).0 == Some(0), "{name}");
    }
    // (`--ignored` with `--exact`: a test that is not ignored does not run)
    assert_eq!(out(&z, &["tests::fails", "--exact", "--ignored"]).0, out(&r, &["tests::fails", "--exact", "--ignored"]).0);
    // (multiple substring filters are combined as alternatives)
    for a in [&["panic"][..], &["adds", "result"][..]] {
        assert_eq!(outcomes(&out(&z, a).1), outcomes(&out(&r, a).1));
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A `#[test]` that a `macro_rules!` makes runs too: the tests are collected from the expanded source
#[test]
fn macro_made_tests_run() {
    let d = dir("test_harness_macro");
    let src = d.join("m.rs");
    std::fs::write(&src, "macro_rules! make {\n    () => {\n        #[test]\n        fn generated() {}\n    };\n}\nmake!();\nmacro_rules! named {\n    ($attr:ident) => {\n        #[$attr]\n        fn generated2() { panic!(\"ran\") }\n    };\n}\nnamed!(test);\n#[test]\nfn plain() {}\n").unwrap();
    let o = Command::new(ZUSTC).args(["--test", "--no-cache"]).arg(&src).arg("-o").arg(d.join("m")).output().unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{err}");
    assert!(!err.contains("not run yet"), "{err}");
    assert_eq!(out(&d.join("m"), &["--list", "--format", "terse"]).1, "generated: test\ngenerated2: test\nplain: test\n");
    assert_eq!(out(&d.join("m"), &["generated2", "--exact"]).0, Some(101));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn test_attributes_outside_the_harness() {
    let d = dir("test_attr_normal");
    let src = d.join("main.rs");
    std::fs::write(&src, r#"
        #[test] fn direct() { unknown_test_helper(); }
        #[cfg_attr(all(), test)] fn configured() { unknown_test_helper(); }
        macro_rules! make_test {
            () => { #[test] fn generated() { unknown_test_helper(); } }
        }
        make_test!();
        #[cfg(test)] fn message() -> &'static str { "cfg enabled" }
        #[cfg(not(test))] fn message() -> &'static str { "cfg disabled" }
        fn main() { println!("{}", message()); }
    "#).unwrap();
    for cfg in [&[][..], &["--cfg", "test"][..]] {
        let z = d.join("z");
        let r = d.join("r");
        let o = Command::new(ZUSTC).args(["--no-cache"]).args(cfg).arg(&src).arg("-o").arg(&z).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let o = Command::new("rustc").args(["--edition", "2021"]).args(cfg).arg(&src).arg("-o").arg(&r).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(out(&z, &[]), out(&r, &[]));
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A `#[should_panic]` test passes on a panic only: an exit with 101 and no panic fails it. (Not in the comparison
/// with rustc: there, `exit` ends every test of the process)
#[test]
fn should_panic_needs_a_panic() {
    let d = dir("test_harness_exit");
    let src = d.join("e.rs");
    std::fs::write(&src, "#[test]\n#[should_panic]\nfn exits() {\n    std::process::exit(101);\n}\n#[test]\n#[should_panic]\nfn panics_empty() {\n    panic!(\"\");\n}\n").unwrap();
    let o = Command::new(ZUSTC).args(["--test", "--no-cache"]).arg(&src).arg("-o").arg(d.join("e")).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_ne!(out(&d.join("e"), &["exits", "--exact"]).0, Some(0));
    assert_eq!(out(&d.join("e"), &["panics_empty", "--exact"]).0, Some(0));
    let _ = std::fs::remove_dir_all(&d);
}

/// Under `--test` the crate's `main` is an ordinary function, whatever its signature: a test may call one with
/// parameters. Built on its own, the same `main` is an error
#[test]
fn main_with_parameters() {
    let d = dir("test_harness_main_params");
    let src = d.join("p.rs");
    std::fs::write(&src, "fn main(value: i32) -> i32 {\n    value\n}\n#[test]\nfn calls() {\n    assert_eq!(main(3), 3);\n}\n").unwrap();
    let o = Command::new(ZUSTC).args(["--test", "--no-cache"]).arg(&src).arg("-o").arg(d.join("p")).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(out(&d.join("p"), &["calls", "--exact"]).0, Some(0));
    let o = Command::new(ZUSTC).args(["--no-cache"]).arg(&src).arg("-o").arg(d.join("q")).output().unwrap();
    assert!(!o.status.success() && String::from_utf8_lossy(&o.stderr).contains("`main` must be `fn main()`"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn main_with_result_alias() {
    let d = dir("main_with_result_alias");
    let src = d.join("main.rs");
    for (prelude, result) in [
        ("", "Ok(())"),
        ("", r#"Err("alias failure")"#),
        ("#![no_std]\nextern crate std;\n", r#"Err("alias failure")"#),
    ] {
        std::fs::write(&src, format!("{prelude}type R<T> = Result<T, &'static str>;\nfn main /* entry */ ()->R<()> {{ {result} }}\n")).unwrap();
        let z = d.join("zust");
        let r = d.join("rust");
        let o = Command::new(ZUSTC).arg("--no-cache").arg(&src).arg("-o").arg(&z).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let o = Command::new("rustc").arg("--edition=2021").arg(&src).arg("-o").arg(&r).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(out(&z, &[]), out(&r, &[]));
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// `--cfg name` and `--cfg name="value"`, as rustc takes them
#[test]
fn cfg_flag() {
    let d = dir("cfg_flag");
    let src = d.join("c.rs");
    std::fs::write(&src, "fn main() {\n    #[cfg(foo)]\n    println!(\"foo\");\n    #[cfg(level = \"2\")]\n    println!(\"level 2\");\n    #[cfg(not(test))]\n    println!(\"not test\");\n}\n").unwrap();
    let e = d.join("c");
    let o = Command::new(ZUSTC).args(["--no-cache", "--cfg", "foo", "--cfg=level=\"2\""]).arg(&src).arg("-o").arg(&e).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(out(&e, &[]).1, "foo\nlevel 2\nnot test\n");
    let _ = std::fs::remove_dir_all(&d);
}

/// A name a feature's `#[cfg]` branches re-export, `DefaultFormatter` as clap_builder's error module has it, used from
/// another module and as a default generic argument: each branch's type, under the feature and without it
#[test]
fn cfg_selected_reexport_both_branches() {
    let d = dir("cfg_selected_reexport");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/acg/reexport_bare_import_alias.rs");
    for (cfg, want) in [(&[][..], "compact"), (&["--cfg", "feature=\"rich\""][..], "rich")] {
        let e = d.join(want);
        let o = Command::new(ZUSTC).arg("--no-cache").args(cfg).arg(&src).arg("-o").arg(&e).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(out(&e, &[]).1, format!("selected formatter: {want}\n"));
    }
    let _ = std::fs::remove_dir_all(&d);
}
