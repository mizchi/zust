//! Whether the locations in panic messages (`panicked at <file>:<line>:<col>:`) are the same as rustc's.
//! Builds tests/panic_loc/cases.rs with rustc and with zustc (the session, minclif) and compares the cases for arguments 0 to 7
//! (out-of-range indexing (Vec / array), overflow, unwrap, assert!, division by 0, isqrt of a negative number, expect inside
//! a format macro's arguments).
#![cfg(feature = "acg")]

fn location(stderr: &[u8]) -> Option<String> {
    let s = String::from_utf8_lossy(stderr);
    let line = s.lines().find(|l| l.contains("panicked at "))?;
    // Only the line and column of `<file>:<line>:<col>:`
    let rest = line.split("panicked at ").nth(1)?.trim_end_matches(':');
    let mut parts = rest.rsplitn(3, ':');
    let col = parts.next()?;
    let ln = parts.next()?;
    Some(format!("{ln}:{col}"))
}

/// A new directory only this user can enter, made where nothing was: a directory that is there already (another
/// user's, made before the test started) is never reused, so nothing the test writes goes through it. It is removed
/// when the guard is dropped, a failing assertion's unwinding too
struct PrivateDir(std::path::PathBuf);

impl std::ops::Deref for PrivateDir {
    type Target = std::path::Path;
    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}

impl AsRef<std::path::Path> for PrivateDir {
    fn as_ref(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn private_dir(prefix: &str) -> PrivateDir {
    use std::os::unix::fs::DirBuilderExt;
    let base = std::env::temp_dir();
    for k in 0..100u32 {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
        let dir = base.join(format!("{prefix}_{}_{t}_{k}", std::process::id()));
        match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => return PrivateDir(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => panic!("{}: {e}", dir.display()),
        }
    }
    panic!("no new directory under {}", base.display());
}

#[test]
fn panic_locations_like_rustc() {
    let dir = private_dir("panic_loc");
    let src_path = "tests/panic_loc/cases.rs";
    let src = std::fs::read_to_string(src_path).unwrap();
    let r = dir.join("r");
    let st = std::process::Command::new("rustc").args(["-Awarnings", "--edition", "2024", src_path, "-o"]).arg(&r).status().unwrap();
    assert!(st.success());
    let d = dir.join("d");
    zustc::session::build(&src, &d, false, None).unwrap();
    let mut bad = vec![];
    for k in 0..8 {
        let a = std::process::Command::new(&r).arg(k.to_string()).output().unwrap();
        let b = std::process::Command::new(&d).arg(k.to_string()).output().unwrap();
        let (la, lb) = (location(&a.stderr), location(&b.stderr));
        if la.is_none() || la != lb || a.status.code() != b.status.code() {
            bad.push(format!("case {k}: rustc {la:?} (exit {:?}) vs session {lb:?} (exit {:?})", a.status.code(), b.status.code()));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn custom_handler_location_matches_rustc() {
    let dir = private_dir("panic_handler_loc");
    let src = "tests/panic_loc/custom_handler.rs";
    let native = dir.join("native");
    let status = std::process::Command::new("rustc")
        .args(["--edition", "2024", "-C", "panic=abort", "-C", "link-arg=-lc", "-C", "link-arg=-Wl,--defsym=rust_eh_personality=0", src, "-o"])
        .arg(&native)
        .status()
        .unwrap();
    assert!(status.success());
    let binary = dir.join("zust");
    let mut session = zustc::session::Session::new(zustc::session::Options::default());
    session.build_path(std::path::Path::new(src), src, &binary).unwrap();
    for args in [&[][..], &["tracked"][..], &["tracked", "erased"][..]] {
        let expected = std::process::Command::new(&native).args(args).output().unwrap();
        assert!(!expected.stdout.is_empty());
        let actual = std::process::Command::new(&binary).args(args).output().unwrap();
        assert_eq!(actual.status.code(), Some(42));
        assert_eq!(actual.stdout, expected.stdout, "{args:?}");
    }
}

/// After `include!("consts.rs")` (tests/panic_loc/include), `line!()` and a panic's location are the including file's
/// lines, not those of the source with the included code in it (#2167): built as `zustc run_line.rs` builds it
#[test]
fn include_keeps_the_lines_after_it() {
    let dir = private_dir("panic_include");
    let src = "tests/panic_loc/include/run_line.rs";
    let native = dir.join("native");
    let status = std::process::Command::new("rustc").args(["-Awarnings", "--edition", "2021", src, "-o"]).arg(&native).status().unwrap();
    assert!(status.success());
    let binary = dir.join("zust");
    let options = zustc::session::Options { edition: 2021, ..zustc::session::Options::default() };
    zustc::session::Session::new(options).build_path(std::path::Path::new(src), "src/main.rs", &binary).unwrap();
    let (expected, actual) = (std::process::Command::new(&native).output().unwrap(), std::process::Command::new(&binary).output().unwrap());
    assert_eq!(String::from_utf8_lossy(&expected.stdout), format!("1 {src} 4\n"));
    assert_eq!(String::from_utf8_lossy(&actual.stdout), String::from_utf8_lossy(&expected.stdout));
    assert_eq!(location(&expected.stderr).as_deref(), Some("6:9"));
    assert_eq!(location(&actual.stderr), location(&expected.stderr), "{}", String::from_utf8_lossy(&actual.stderr));
    assert_eq!((actual.status.code(), message(&actual.stderr).as_deref()), (Some(101), Some("boom")));
}

/// A `line!` a local `mod std` exports is that macro, also where `include!` moved the lines after it and `line!()` is
/// resolved where the code is expanded (#2167): `std::line!()` is 123. (The source is written here, not kept in
/// tests/: macros_expand compares the expansion with expand_reference, which does not resolve a local `mod std`)
#[test]
fn include_keeps_a_local_std_line_macro() {
    let dir = private_dir("panic_include_local_std");
    std::fs::copy("tests/panic_loc/include/consts.rs", dir.join("consts.rs")).unwrap();
    let source = "include!(\"consts.rs\");\n\nmod std {\n    macro_rules! line { () => { 123u32 } }\n    pub(crate) use line;\n}\n\nfn main() {\n    println!(\"{} {}\", A, std::line!());\n}\n";
    let src = dir.join("local_std_line.rs");
    std::fs::write(&src, source).unwrap();
    let native = dir.join("native");
    let status = std::process::Command::new("rustc").args(["-Awarnings", "--edition", "2021"]).arg(&src).arg("-o").arg(&native).status().unwrap();
    assert!(status.success());
    let binary = dir.join("zust");
    let options = zustc::session::Options { edition: 2021, ..zustc::session::Options::default() };
    zustc::session::Session::new(options).build_path(&src, "src/main.rs", &binary).unwrap();
    let (expected, actual) = (std::process::Command::new(&native).output().unwrap(), std::process::Command::new(&binary).output().unwrap());
    assert_eq!(String::from_utf8_lossy(&expected.stdout), "1 123\n");
    assert_eq!(String::from_utf8_lossy(&actual.stdout), String::from_utf8_lossy(&expected.stdout));
}

/// The message of a panic: the line after `panicked at <location>:`
fn message(stderr: &[u8]) -> Option<String> {
    let s = String::from_utf8_lossy(stderr);
    let mut lines = s.lines().skip_while(|l| !l.contains("panicked at "));
    lines.next()?;
    lines.next().map(str::to_string)
}

/// Panics std raises in its own source, whose location rustc gives in library/core: their messages and exit codes are
/// rustc's (tests/panic_loc/messages.rs; the last case does not panic)
#[test]
fn std_panic_messages_like_rustc() {
    let dir = private_dir("panic_msg");
    let src_path = "tests/panic_loc/messages.rs";
    let src = std::fs::read_to_string(src_path).unwrap();
    let r = dir.join("r");
    let st = std::process::Command::new("rustc").args(["-Awarnings", "--edition", "2024", src_path, "-o"]).arg(&r).status().unwrap();
    assert!(st.success());
    let d = dir.join("d");
    zustc::session::build(&src, &d, false, None).unwrap();
    let mut bad = vec![];
    for k in 0..19 {
        let a = std::process::Command::new(&r).arg(k.to_string()).output().unwrap();
        let b = std::process::Command::new(&d).arg(k.to_string()).output().unwrap();
        let (ma, mb) = (message(&a.stderr), message(&b.stderr));
        if ma != mb || a.stdout != b.stdout || a.status.code() != b.status.code() {
            bad.push(format!("case {k}: rustc {ma:?} (exit {:?}) vs session {mb:?} (exit {:?})", a.status.code(), b.status.code()));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
