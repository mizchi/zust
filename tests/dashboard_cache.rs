//! Cache hits must agree with a fresh invocation on the same input.
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("zust-{name}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn cli(dir: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_zustc"))
        .args(args)
        .current_dir(dir)
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env("ZUSTC_SPLIT_VERIFY", "1")
        .env("ZUSTC_PROG_ROUNDTRIP", "1")
        .output()
        .unwrap()
}

#[test]
fn release_workspace_reuses_reach_and_tracks_new_dependency_calls() {
    let dir = scratch("release-reach");
    fs::write(dir.join("ws.txt"), "lib a a.rs\nlib b b.rs a\nbin app app.rs a b\n").unwrap();
    fs::write(dir.join("a.rs"), "pub fn one() -> i32 { 1 }\n").unwrap();
    let dep = dir.join("b.rs");
    fs::write(&dep, "pub fn two() -> i32 { a::one() + 1 }\n").unwrap();
    let build = |expr: &str, expected: Option<&str>, verify: bool| {
        fs::write(dir.join("app.rs"), format!(r#"fn main() {{ println!("{{}}", {expr}); }}"#)).unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_zustc"));
        cmd.args(["build", "ws.txt", "-O", "-o", "out", "-j", "1"])
            .current_dir(&dir)
            .env("XDG_CACHE_HOME", dir.join("cache"))
            .env("ZUSTC_DEBUG_REACH", "1")
            .env_remove("ZUSTC_DEP_PART_VERIFY");
        if verify {
            cmd.env("ZUSTC_DEP_PART_VERIFY", "1");
        }
        let result = cmd.output().unwrap();
        let trace = String::from_utf8(result.stderr).unwrap();
        assert_eq!(result.status.success(), expected.is_some(), "{trace}");
        if let Some(value) = expected {
            let output = Command::new(dir.join("out/app")).output().unwrap();
            assert!(output.status.success());
            assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), value);
        }
        trace
    };
    assert!(build("a::one() + 2", Some("3"), false).contains("reach app:"));
    assert!(!build("a::one() + 4", Some("5"), false).contains("reach app:"));
    build("b::two() + 4", Some("6"), true);
    build("b::two() + 5", Some("7"), true);
    fs::write(&dep, "pub fn two() -> i32 { a::one() + 7 }\n").unwrap();
    build("b::two() + 5", Some("13"), true);
    build("b::missing()", None, true);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn optimized_format_updates_only_its_own_fixed_width_prefix() {
    let dir = scratch("format-prefix");
    fs::write(dir.join("ws.txt"), "lib dep dep.rs\nbin app app.rs dep\n").unwrap();
    fs::write(dir.join("dep.rs"), "pub const N: u32 = 1;").unwrap();
    #[derive(Debug, PartialEq)]
    enum Reuse { None, Format, Previous }
    let build = |fmt: &str, extra: &str, reuse: Reuse, expected: &str| {
        let source = format!(r#"fn main() {{
    let label = std::format!("{fmt}", dep::N);
    println!("{{}}", label);
    {extra}
}}
"#);
        fs::write(dir.join("app.rs"), source).unwrap();
        let result = cli(&dir, &["build", "ws.txt", "-O", "-o", "out", "--time", "-j", "1"]);
        let trace = String::from_utf8(result.stderr).unwrap();
        assert!(result.status.success(), "{trace}");
        let used = match (trace.contains("updated message data"), trace.contains("fresh (previous source)")) {
            (true, false) => Reuse::Format,
            (false, true) => Reuse::Previous,
            (false, false) => Reuse::None,
            (true, true) => panic!("{trace}"),
        };
        assert_eq!(used, reuse, "{fmt}\n{trace}");
        assert!(!trace.contains("updated message data before expansion"), "{trace}");
        let output = Command::new(dir.join("out/app")).output().unwrap();
        assert!(output.status.success());
        assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
    };
    build("Count: {}", "", Reuse::None, "Count: 1\n");
    build("Value: {}", "", Reuse::Format, "Value: 1\n");
    build("Count: {}", "", Reuse::Previous, "Count: 1\n");
    // Restoring an object must keep its format slots usable by a new edit.
    build("Tally: {}", "", Reuse::Format, "Tally: 1\n");
    fs::write(dir.join("out/app.messages"), "bad").unwrap();
    build("Label: {}", "", Reuse::None, "Label: 1\n");
    build("Value: {}", "", Reuse::Format, "Value: 1\n");
    let obj = dir.join("out/app.o");
    let mut data = fs::read(&obj).unwrap();
    data.push(0);
    fs::write(obj, data).unwrap();
    build("Title: {}", "", Reuse::None, "Title: 1\n");
    fs::write(dir.join("dep.rs"), "pub const N: u32 = 2;").unwrap();
    build("Label: {}", "", Reuse::None, "Label: 2\n");
    build("Value: {:02}", "", Reuse::None, "Value: 02\n");
    build("Longer: {:02}", "", Reuse::None, "Longer: 02\n");
    build("Longer: {:03}", "", Reuse::None, "Longer: 002\n");
    // The same bytes in a separate literal must stay untouched.
    let again = r#"println!("{}", "Count: ");"#;
    build("Count: {}", again, Reuse::None, "Count: 2\nCount: \n");
    build("Value: {}", again, Reuse::None, "Value: 2\nCount: \n");
    let escaped = r#"println!("{}", "\x43ount: ");"#;
    build("Count: {}", escaped, Reuse::None, "Count: 2\nCount: \n");
    build("Value: {}", escaped, Reuse::None, "Value: 2\nCount: \n");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn standalone_backend_override_is_checked_before_cache_lookup() {
    let dir = scratch("backend-override");
    fs::write(dir.join("main.rs"), "fn main() {}").unwrap();
    let check = |backend: &std::ffi::OsStr, args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_zustc"))
            .current_dir(&dir)
            .env("XDG_CACHE_HOME", dir.join("cache"))
            .env("ZUSTC_BACKEND", backend)
            .arg("check").args(args).arg("main.rs")
            .output().unwrap()
    };
    assert!(check("cranelift".as_ref(), &[]).status.success());
    let invalid = check("unknown".as_ref(), &[]);
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("unknown backend"));
    assert!(check("unknown".as_ref(), &["--backend=minclif"]).status.success());
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        assert!(check(std::ffi::OsStr::from_bytes(&[0xff]), &[]).status.success());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn standalone_check_revalidates_bodies_signatures_and_options() {
    let dir = scratch("single-check");
    let ok = "fn value() -> u32 { 42 }\nfn main() { let x: u32 = value(); }\n";
    fs::write(dir.join("a.rs"), ok).unwrap();
    assert!(cli(&dir, &["check", "--no-cache", "a.rs"]).status.success());
    assert!(!dir.join("cache").exists());
    assert!(cli(&dir, &["check", "a.rs"]).status.success());
    let entry = fs::read_dir(dir.join("cache/zust/check"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::File::open(&entry)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH)
        .unwrap();
    assert!(cli(&dir, &["check", "a.rs"]).status.success());
    assert_eq!(fs::metadata(&entry).unwrap().modified().unwrap(), std::time::UNIX_EPOCH);
    fs::write(&entry, b"bad header").unwrap();
    assert!(cli(&dir, &["check", "a.rs"]).status.success());
    assert!(fs::metadata(&entry).unwrap().len() > 10);
    for src in [
        ok.to_string(),
        ok.replace("42", "false"),
        ok.replace("-> u32", "-> i32"),
        format!("#[cfg(feature = \"other\")] fn bad() {{ let x: bool = 1; }}\n{ok}"),
    ] {
        fs::write(dir.join("a.rs"), &src).unwrap();
        for feature in ["--features=", "--features=other"] {
            let fresh = cli(&dir, &["check", "--no-cache", feature, "a.rs"]);
            let cached = cli(&dir, &["check", feature, "a.rs"]);
            assert_eq!(fresh.status, cached.status, "{src}");
            assert_eq!(fresh.stderr, cached.stderr, "{src}");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn large_file_decimal_edits_match_full_preparation() {
    let dir = scratch("decimal-edit");
    let source = format!("{}fn main() {{ let n = 9; let _ = n / 2; }}\n", "\n".repeat(132_000));
    for value in ["9", "11", "0", "false", "7"] {
        fs::write(dir.join("a.rs"), source.replace("= 9;", &format!("= {value};"))).unwrap();
        let cached = cli(&dir, &["a.rs", "-o", "a"]);
        let fresh = cli(&dir, &["a.rs", "-o", "b", "--no-cache"]);
        assert_eq!(fresh.status, cached.status, "{value}");
        assert_eq!(fresh.stderr, cached.stderr, "{value}");
        if value == "9" {
            fs::copy(dir.join("a.front"), dir.join("first.front")).unwrap();
        }
        if value == "11" {
            assert_eq!(
                fs::read(dir.join("first.front")).unwrap(),
                fs::read(dir.join("a.front")).unwrap()
            );
            fs::write(dir.join("a.front"), b"truncated").unwrap();
        }
    }
    // The truncated file must have been replaced by a complete table.
    // The payload is compressed and starts after its fixed-size header.
    let front = fs::read(dir.join("a.front")).unwrap();
    assert!(front.len() < source.len());
    let decoded = zust_core::cache_codec::unpack(&front[49..], 1 << 20).unwrap();
    assert!(decoded.starts_with(source.replace("= 9;", "= 7;").as_bytes()));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn standalone_check_reuses_layouts_and_rechecks_changed_code() {
    let dir = scratch("check-layout");
    let padding = "// padding\n".repeat(6400);
    let run = |field: &str, body: &str, valid| {
        let source = format!("{padding}struct S {{ v: {field} }}\nfn take(s: &S) -> u32 {{\n{body}\n}}\nfn main() {{}}\n");
        fs::write(dir.join("lib.rs"), source).unwrap();
        let clean = cli(&dir, &["check", "--no-cache", "lib.rs"]);
        let cached = cli(&dir, &["check", "lib.rs"]);
        assert_eq!(clean.status.success(), valid, "{}", String::from_utf8_lossy(&clean.stderr));
        assert_eq!(clean.status, cached.status);
        assert_eq!(clean.stderr, cached.stderr);
    };
    run("u32", "s.v", true);
    let layout = fs::read_dir(dir.join("cache/zust/check")).unwrap().flatten()
        .map(|f| f.path()).find(|p| p.extension().is_some_and(|e| e == "prog")).unwrap();
    fs::File::open(&layout).unwrap().set_modified(std::time::UNIX_EPOCH).unwrap();
    run("u32", "if s.v == 0 { return 1; }\ns.v", true);
    assert_eq!(fs::metadata(&layout).unwrap().modified().unwrap(), std::time::UNIX_EPOCH);
    run("u32", "false", false);
    run("bool", "s.v", false);
    run("bool", "if s.v { 1 } else { 2 }", true);
    let mut saved = fs::read(&layout).unwrap();
    *saved.last_mut().unwrap() ^= 1;
    fs::write(&layout, saved).unwrap();
    run("bool", "s.v", false);
    fs::write(&layout, "unrelated").unwrap();
    run("bool", "0", true);
    assert_eq!(fs::read_to_string(&layout).unwrap(), "unrelated");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn standalone_layouts_recheck_bodies_and_validate_saved_bytes() {
    let dir = scratch("layout-edits");
    let mut prefix = "// padding\n".repeat(6500);
    // Exercise a packed program, including an unchanged key, a damaged
    // payload, and a field type change which invalidates the layout.
    for i in 0..800 {
        prefix.push_str(&format!("fn unused{i}() {{}}\n"));
    }
    let build = |field: &str, value: &str, output: &str| {
        let src = format!("{prefix}struct S {{ x: {field} }}\nfn main() {{ let _ = S {{ x: {value} }}; }}\n");
        fs::write(dir.join("app.rs"), src).unwrap();
        let cached = cli(&dir, &["app.rs", "-o", output]);
        let fresh = cli(&dir, &["app.rs", "-o", "fresh", "--no-cache"]);
        assert_eq!(fresh.status, cached.status, "{value}");
        assert_eq!(fresh.stderr, cached.stderr, "{value}");
        assert!(!dir.join("fresh.prog").exists());
        cached.status.success()
    };
    let path = dir.join("app.prog");
    assert!(build("u32", "1", "app"));
    let first = fs::read(&path).unwrap();
    assert!(first.starts_with(b"zust-program-3\n"));
    assert!(build("u32", "2", "app"));
    assert_eq!(fs::read(&path).unwrap(), first);
    assert!(!build("u32", "false", "app"));
    let mut damaged = first.clone();
    let mid = damaged.len() / 2;
    damaged[mid] ^= 1;
    fs::write(&path, &damaged).unwrap();
    assert!(build("u32", "3", "app"));
    assert_ne!(fs::read(&path).unwrap(), damaged);
    assert!(build("bool", "true", "app"));
    assert_ne!(fs::read(&path).unwrap(), first);
    fs::write(dir.join("other.prog"), b"unrelated file").unwrap();
    assert!(build("bool", "false", "other"));
    assert_eq!(fs::read(dir.join("other.prog")).unwrap(), b"unrelated file");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn prepared_file_keeps_associated_type_diagnostics() {
    let dir = scratch("assoc-binding");
    let src = format!(
        "fn bad<I: Iterator<NoSuch = u8>>() {{}}\nfn main() {{ let n = 1; }}\n{}",
        "\n".repeat(132_000)
    );
    // Run without split verification. It would repopulate the selection state.
    for value in ["1", "1", "22"] {
        fs::write(dir.join("a.rs"), src.replace("= 1;", &format!("= {value};"))).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_zustc"))
            .args(["a.rs", "-o", "a"])
            .current_dir(&dir)
            .env_remove("ZUSTC_SPLIT_VERIFY")
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("E0220"));
        assert!(dir.join("a.front").exists());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn documentation_edits_keep_source_locations_in_the_right_file() {
    let dir = scratch("doc-locations");
    fs::write(dir.join("ws.txt"), "lib dep dep.rs\nbin app app.rs dep\n").unwrap();
    fs::write(dir.join("dep.rs"), "#[track_caller]\npub fn at() -> u32 { std::panic::Location::caller().line() }\n").unwrap();
    fs::write(dir.join("app.rs"), "mod left;\nmod right;\nfn main() { left::run(); right::run(); }\n").unwrap();
    fs::write(dir.join("right.rs"), "pub fn run() { panic!(\"other file\"); }\n").unwrap();
    let code = "pub struct Value;\npub fn run() {\n    println!(\"{} {}\", dep::at(), std::panic::Location::caller().line());\n}\n";
    let run = |out: &str, expect_reuse: bool| {
        let p = cli(&dir, &["build", "ws.txt", "-j", "1", "-o", out, "--time"]);
        let log = String::from_utf8_lossy(&p.stderr);
        assert!(p.status.success(), "{log}");
        assert_eq!(log.contains("updated source map for documentation"), expect_reuse, "{log}");
        let p = Command::new(dir.join(out).join("app")).env_remove("RUST_BACKTRACE").output().unwrap();
        assert!(!p.status.success());
        assert!(String::from_utf8_lossy(&p.stderr).contains("right.rs:1:"), "{p:?}");
        (p.stdout, p.stderr)
    };
    fs::write(dir.join("left.rs"), format!("\n{code}")).unwrap();
    assert_eq!(run("out", false).0, b"4 4\n");
    fs::write(dir.join("left.rs"), format!("\n/// A value.\n{code}")).unwrap();
    let edited = run("out", true);
    assert_eq!(edited.0, b"5 5\n");
    assert_eq!(edited, run("clean", false));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn documentation_edits_validate_code_dependencies_and_records() {
    let dir = scratch("doc-record");
    fs::write(dir.join("ws.txt"), "lib dep dep.rs\nbin app app.rs dep\n").unwrap();
    let dep = "pub fn value() -> u32 { 1 }\n";
    let app = "\npub enum Choice { Yes }\nfn main() {\n    println!(\"{}\", dep::value());\n}\n";
    let run = |out: &str, text: &str, expect_reuse: bool| {
        fs::write(dir.join("app.rs"), text).unwrap();
        let p = cli(&dir, &["build", "ws.txt", "-o", out, "--time"]);
        let log = String::from_utf8_lossy(&p.stderr);
        assert_eq!(log.contains("updated source map for documentation"), expect_reuse, "{log}");
        if !p.status.success() {
            assert!(log.contains("E0061"), "{log}");
            return Vec::new();
        }
        let p = Command::new(dir.join(out).join("app")).output().unwrap();
        assert!(p.status.success());
        p.stdout
    };
    let docs = |s: &str| s.replace("pub enum", "/// Public choice.\npub enum");
    fs::write(dir.join("dep.rs"), dep).unwrap();
    let tail = app.replace("dep::value()", "line /* current line */ !()");
    assert_eq!(run("line", &tail, false), b"4\n");
    assert_eq!(run("line", &docs(&tail), false), b"5\n");
    for out in ["bad-record", "bad-object", "code", "dependency", "location"] {
        assert_eq!(run(out, app, false), b"1\n");
    }
    fs::write(dir.join("bad-record/app.docs"), b"truncated").unwrap();
    fs::write(dir.join("bad-object/app.o"), b"corrupt").unwrap();
    assert_eq!(run("bad-record", &docs(app), false), b"1\n");
    assert_eq!(run("bad-object", &docs(app), false), b"1\n");
    let changed = docs(&app.replace("dep::value()", "dep::value() + 4"));
    assert_eq!(run("code", &changed, false), b"5\n");
    assert_eq!(run("location", &docs(app), true), b"1\n");
    fs::write(dir.join("dep.rs"), "pub fn value(n: u32) -> u32 { n }\n").unwrap();
    assert!(run("dependency", &docs(app), false).is_empty());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn message_stamp_validates_all_readers_and_linked_output() {
    let dir = scratch("message-stamp");
    fs::write(dir.join("ws.txt"), "lib dep dep.rs\nbin app app.rs dep\n").unwrap();
    let build = |msg: &str, included: bool, stamped: bool| {
        let app = format!("fn main() {{\n    println!(\"{msg}\");\n    println!(\"{{}}\", dep::text());\n}}\n");
        fs::write(dir.join("app.rs"), &app).unwrap();
        let result = cli(&dir, &["build", "ws.txt", "-o", "out", "--time", "-j", "1"]);
        let trace = String::from_utf8(result.stderr).unwrap();
        assert!(result.status.success(), "{trace}");
        assert_eq!(trace.contains("updated message data before expansion (workspace stamp)"), stamped, "{trace}");
        let output = Command::new(dir.join("out/app")).output().unwrap();
        assert!(output.status.success());
        assert_eq!(String::from_utf8(output.stdout).unwrap(), format!("{msg}\n{}\n", if included { &app } else { "dep" }));
    };
    fs::write(dir.join("dep.rs"), "pub fn text() -> &'static str { \"dep\" }\n").unwrap();
    build("first", false, false);
    build("second", false, true);
    fs::remove_file(dir.join("out/app")).unwrap();
    build("third", false, false);
    build("fourth", false, true);
    // One write changes both the app and the data embedded in the dependency.
    fs::write(dir.join("dep.rs"), "pub fn text() -> &'static str { include_str!(\"app.rs\") }\n").unwrap();
    build("fifth", true, false);
    build("sixth", true, false);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn message_after_an_unrelated_expansion_keeps_the_raw_fingerprint() {
    let dir = scratch("expanded-message");
    fs::write(dir.join("ws.txt"), "lib dep dep.rs\nbin app app.rs dep\n").unwrap();
    let library = "#[macro_export] macro_rules! make { () => { fn n() -> u32 { 42 } } }\n";
    fs::write(dir.join("dep.rs"), library).unwrap();
    let build = |msg: &str, hit: bool| {
        let src = format!("dep::make!();\nfn main() {{\n    println!(\"{{}}\", n());\n    println!(\"{msg}\");\n}}\n");
        fs::write(dir.join("app.rs"), src).unwrap();
        let output = cli(&dir, &["build", "ws.txt", "-o", "out", "--time", "-j", "1"]);
        let trace = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{trace}");
        assert_eq!(trace.contains("updated message data before expansion (workspace stamp)"), hit, "{trace}");
        let output = Command::new(dir.join("out/app")).output().unwrap();
        assert!(output.status.success());
        assert_eq!(String::from_utf8(output.stdout).unwrap(), format!("42\n{msg}\n"));
    };
    build("first", false);
    build("second", true);
    build("a longer third", true);
    // Non-literal syntax or macro definitions invalidate the shortcut.
    build("fourth!", false);
    fs::write(dir.join("dep.rs"), format!("{library}#[macro_export] macro_rules! logger {{ () => {{ println!(\"hi\"); }} }}\n")).unwrap();
    build("fifth", false);
    build("sixth", false);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn message_edits_preserve_distinct_records_and_validate_dependencies() {
    let dir = scratch("message-edit");
    fs::write(dir.join("ws.txt"), "lib dep dep.rs\nbin app app.rs dep\n").unwrap();
    let build = |msg: &str, n: u32, hit: bool| {
        fs::write(dir.join("app.rs"), format!("fn main() {{\n    println!(\"hello\");\n    println!(\"{msg}\");\n    println!(\"{{}}\", dep::N);\n}}\n")).unwrap();
        let result = cli(&dir, &["build", "ws.txt", "-o", "out", "--time", "-j", "1"]);
        let trace = String::from_utf8(result.stderr).unwrap();
        assert!(result.status.success(), "{trace}");
        assert_eq!(trace.contains("updated message data"), hit, "{trace}");
        assert_eq!(trace.contains("updated message data before expansion"), hit, "{trace}");
        if hit {
            assert!(!dir.join("out/app.fp2").exists());
        }
        let output = Command::new(dir.join("out/app")).output().unwrap();
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("hello\n{msg}\n{n}\n")
        );
    };
    fs::write(dir.join("dep.rs"), "pub const N: u32 = 1;").unwrap();
    build("hello", 1, false);
    build("こんにちは", 1, true);
    build("ok", 1, true);
    fs::write(dir.join("out/app.messages"), "bad").unwrap();
    build("other", 1, false);
    build("updated", 1, true);
    // An intact record for the wrong object must never authorize an update.
    let obj = dir.join("out/app.o");
    let mut data = fs::read(&obj).unwrap();
    data.push(0);
    fs::write(obj, data).unwrap();
    build("recompiled", 1, false);
    build("updated again", 1, true);
    fs::write(dir.join("dep.rs"), "pub const N: u32 = 2;").unwrap();
    build("new", 2, false);
    build(&"a".repeat(57), 2, false);
    fs::write(dir.join("app.rs"), "fn main() {\n    println!(\"{missing}\");\n}\n").unwrap();
    assert!(!cli(&dir, &["build", "ws.txt", "-o", "out"]).status.success());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn shared_closure_types_do_not_expand_exponentially_in_the_check_cache() {
    let dir = scratch("nested-closures");
    let source = format!(
        "fn wrap(f: impl Fn(i32) -> i32) -> impl Fn(i32) -> i32 {{ move |i| f(i + 1) }}\n\
        fn main() {{ let f = |i| i; {} let _ = f(0); }}\n",
        "let f = wrap(f);\n".repeat(30)
    );
    fs::write(dir.join("a.rs"), source).unwrap();
    for _ in 0..2 {
        let out = cli(&dir, &["check", "-j", "1", "a.rs"]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn parallel_codegen_keeps_editable_message_slots() {
    let dir = scratch("parallel-messages");
    fs::write(dir.join("ws.txt"), "lib dep dep.rs\nbin app app.rs dep\n").unwrap();
    fs::write(dir.join("dep.rs"), "pub const N: u32 = 1;").unwrap();
    let mut src = String::from("fn status() {\n    println!(\"TEXT\");\n}\n");
    for i in 0..40 {
        src.push_str(&format!("fn f{i}() -> u32 {{ dep::N + {i} }}\n"));
    }
    src.push_str("fn main() {\n");
    for i in 0..40 {
        src.push_str(&format!("assert_eq!(f{i}(), {});\n", i + 1));
    }
    for (message, expected, hit) in [
        ("before", "before", false), ("after", "after", true),
        (r"first\n", "first\n", true), (r"next\trow\\end", "next\trow\\end", true),
        (r"value\x21", "value!", false),
    ] {
        fs::write(dir.join("app.rs"), format!("{src}    status();\n}}\n").replace("TEXT", message)).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_zustc"))
            .args(["build", "ws.txt", "-o", "out", "--time", "-j", "4"])
            .env("ZUSTC_BUILD_PAR_MIN", "1")
            .current_dir(&dir)
            .output()
            .unwrap();
        let trace = String::from_utf8(result.stderr).unwrap();
        assert!(result.status.success(), "{trace}");
        assert_eq!(trace.contains("updated message data"), hit, "{trace}");
        // The other macro calls require the precise, post-expansion check.
        assert!(!trace.contains("updated message data before expansion"), "{trace}");
        assert!(dir.join("out/app.fp2").exists());
        let output = Command::new(dir.join("out/app")).output().unwrap();
        assert!(output.status.success());
        assert_eq!(String::from_utf8(output.stdout).unwrap(), format!("{expected}\n"));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn object_cache_skips_oversized_calls_but_links_their_code() {
    let dir = scratch("nested-object-calls");
    let source = format!(
        "fn wrap(f: impl Fn(i32) -> i32) -> impl Fn(i32) -> i32 {{ move |i| f(i + 1) }}\n\
        fn main() {{ let f = |i| i; {} println!(\"{{}}\", f(0)); }}\n",
        "let f = wrap(f);\n".repeat(15)
    );
    for (arg, expected) in [(0, "15\n"), (1, "16\n")] {
        fs::write(dir.join("a.rs"), source.replace("f(0)", &format!("f({arg})"))).unwrap();
        let out = cli(&dir, &["-j", "1", "a.rs", "-o", "a"]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let run = Command::new(dir.join("a")).output().unwrap();
        assert!(run.status.success());
        assert_eq!(run.stdout, expected.as_bytes());
        // Unbounded expansion of the shared closure arguments writes over 4 MiB.
        assert!(fs::metadata(dir.join("a.cache")).unwrap().len() < 1024 * 1024);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn successful_check_reuses_only_identical_self_contained_inputs() {
    let dir = scratch("unchanged-check");
    let check = || cli(&dir, &["check", "--time", "a.rs"]);
    let hit = |out: &Output| String::from_utf8_lossy(&out.stderr).contains("fresh (unchanged check input)");
    let source = dir.join("a.rs");
    fs::write(&source, "fn main() { let _: u8 = 1; }").unwrap();
    let first = check();
    assert!(first.status.success() && !hit(&first));
    let second = check();
    assert!(second.status.success() && hit(&second));
    let bypass = cli(&dir, &["check", "--time", "--no-cache", "a.rs"]);
    assert!(bypass.status.success() && !hit(&bypass));

    // A changed source with the same path, size and mtime is a miss.
    let modified = fs::metadata(&source).unwrap().modified().unwrap();
    fs::write(&source, "fn main() { let _: u8 = x; }").unwrap();
    fs::File::open(&source).unwrap().set_modified(modified).unwrap();
    for _ in 0..2 {
        let out = check();
        assert!(!out.status.success() && !hit(&out));
    }

    for (root, file) in [
        ("mod x; fn main() { x::f(); }", "x.rs"),
        ("include!(\"item.rs\"); fn main() { f(); }", "item.rs"),
    ] {
        fs::write(&source, root).unwrap();
        fs::write(dir.join(file), "pub fn f() {}").unwrap();
        for _ in 0..2 {
            let out = check();
            assert!(out.status.success() && !hit(&out), "{root} {out:?}");
        }
        fs::write(dir.join(file), "pub fn f() { let _: u8 = false; }").unwrap();
        assert!(!check().status.success(), "{root}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn check_stamp_revalidates_replaced_files_by_raw_content() {
    let dir = scratch("check-replaced");
    let input = dir.join("a.rs");
    let check = || cli(&dir, &["check", "--time", "a.rs"]);
    let replace = |contents: &str| {
        let next = dir.join("temp.rs");
        fs::write(&next, contents).unwrap();
        fs::rename(next, &input).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(40));
    };
    let source = "#[cfg(bad)] fn bad() { let _: u8 = false; } fn main() {}";
    replace(source);
    assert!(check().status.success());
    let witness = fs::read_dir(dir.join("cache/zust/check-stamps")).unwrap().next().unwrap().unwrap().path();
    let before = fs::read(&witness).unwrap();
    replace(source);
    let out = check();
    assert!(out.status.success() && String::from_utf8_lossy(&out.stderr).contains("fresh (unchanged check input)"), "{out:?}");
    let after = fs::read(&witness).unwrap();
    // Only the metadata digest changes for a new inode holding the same bytes.
    assert_ne!(before[..16], after[..16]);
    assert_eq!(before[16..], after[16..]);
    let mut corrupt = after.clone();
    corrupt[31] ^= 0x80;
    fs::write(&witness, corrupt).unwrap();
    assert!(check().status.success());
    assert_eq!(fs::read(&witness).unwrap(), after);
    // This edit keeps the size but enables the ill-typed item.
    replace(&source.replace("cfg(bad)", "cfg(all())").replace("fn bad()", "fn b()"));
    assert_eq!(fs::metadata(&input).unwrap().len() as usize, source.len());
    assert!(!check().status.success());
    fs::remove_dir_all(&dir).unwrap();
}

/// Exercise the metadata shortcut, including timestamps outside the
/// racy-write window and a damaged slot with its witness still in place.
#[test]
fn check_stamp_tracks_source_flags_environment_and_cache() {
    let dir = scratch("check-stamp");
    let source = dir.join("a.rs");
    let check = || cli(&dir, &["check", "--time", "a.rs"]);
    let stamp = dir.join("cache/zust/check-stamps");
    let entry = |p| fs::read_dir(p).unwrap().next().unwrap().unwrap().path();
    let hit = |out: &Output| String::from_utf8_lossy(&out.stderr).contains("fresh (unchanged check input)");
    fs::write(&source, "#[cfg(bad)] fn bad() { let _: u8 = false; } fn main() {}").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(40));
    assert!(check().status.success());
    assert!(hit(&check()));
    for args in [
        &["check", "-j", "1", "--time", "a.rs"][..],
        &["check", "--time", "-j", "2", "a.rs", "-j", "3"],
    ] {
        let out = cli(&dir, args);
        assert!(out.status.success() && hit(&out), "{out:?}");
    }
    let witness = entry(stamp);
    assert_eq!(fs::metadata(&witness).unwrap().len(), 32);
    let slot = entry(dir.join("cache/zust/check"));
    fs::write(&slot, b"bad header").unwrap();
    let rebuilt = check();
    assert!(rebuilt.status.success() && !hit(&rebuilt));
    assert!(fs::metadata(&slot).unwrap().len() > 10);
    fs::write(&witness, b"bad").unwrap();
    assert!(check().status.success());
    assert_eq!(fs::metadata(&witness).unwrap().len(), 32);
    let mut bytes = fs::read(&witness).unwrap();
    bytes.push(0);
    fs::write(&witness, bytes).unwrap();
    let extra = check();
    // The content hit must replace the invalid witness, even when its prefix matched.
    assert!(extra.status.success(), "{extra:?}");
    assert_eq!(fs::metadata(&witness).unwrap().len(), 32);
    assert!(!cli(&dir, &["check", "--time", "--cfg", "bad", "a.rs"]).status.success());
    for name in ["ZUSTC_NO_STAMP", "ACG_TEST_CACHE_VAR"] {
        let out = Command::new(env!("CARGO_BIN_EXE_zustc"))
            .args(["check", "--time", "a.rs"])
            .current_dir(&dir)
            .env("XDG_CACHE_HOME", dir.join("cache"))
            .env("ZUSTC_SPLIT_VERIFY", "1")
            .env(name, "1")
            .output()
            .unwrap();
        assert!(out.status.success() && !hit(&out), "{out:?}");
    }
    // Keep the length constant and change only the last byte.
    for (suffix, fresh) in [('x', false), ('x', true), ('y', false), ('y', true)] {
        let out = Command::new(env!("CARGO_BIN_EXE_zustc"))
            .args(["check", "--time", "a.rs"])
            .current_dir(&dir)
            .env("XDG_CACHE_HOME", dir.join("cache"))
            .env("ZUSTC_SPLIT_VERIFY", "1")
            .env("ACG_TEST_CACHE_VAR", format!("{}{suffix}", "a".repeat(1024)))
            .output()
            .unwrap();
        assert!(out.status.success() && hit(&out) == fresh, "{out:?}");
    }
    assert!(check().status.success());
    fs::write(&source, "fn main(){let _: u8 = false;}").unwrap();
    assert!(!check().status.success());
    fs::remove_file(&source).unwrap();
    assert!(!check().status.success());
    fs::remove_dir_all(dir).unwrap();
}

// A dev build can retain immediate offsets in the object for simple
// integer edits. Run the same cases with serial and forked lowering.
#[test]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn repeated_recordings_bind_their_own_callees_and_edits() {
    use std::fmt::Write;

    let dir = scratch("repeated-recordings");
    let mut src = String::new();
    for i in 0..64 {
        writeln!(src, "fn leaf{i}(n: u32) -> u32 {{ n + {i} }}").unwrap();
        writeln!(src, "fn wrap{i}(n: u32) -> u32 {{").unwrap();
        writeln!(src, "    let mut k: u32 = 5;").unwrap();
        writeln!(src, "    for j in 0..n {{ k += j * j; }}").unwrap();
        writeln!(src, "    leaf{i}(k) + 2\n}}").unwrap();
    }
    src.push_str("fn main() {\n");
    for i in 0..64 {
        writeln!(src, "    println!(\"{{}}\", wrap{i}(3));").unwrap();
    }
    writeln!(src, "}}\n// {}", "padding ".repeat(8300)).unwrap();
    for jobs in ["1", "3"] {
        let run = |src: &str, increment: u32| {
            fs::write(dir.join("rep.rs"), src).unwrap();
            let build = cli(&dir, &["rep.rs", "-j", jobs, "-o", jobs]);
            assert!(build.status.success(), "{}", String::from_utf8_lossy(&build.stderr));
            let out = Command::new(dir.join(jobs)).output().unwrap();
            assert!(out.status.success());
            let values = String::from_utf8(out.stdout).unwrap();
            let expected: String = (0..64).map(|i| format!("{}\n", 12 + i + if i == 47 { increment } else { 0 })).collect();
            assert_eq!(values, expected);
        };
        run(&src, 0);
        let (before, after) = src.split_once("fn wrap47").unwrap();
        let edited = format!("{before}fn wrap47{}", after.replacen(" = 5;", " = 9;", 1));
        run(&edited, 4);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn standalone_literal_edits_match_clean_objects() {
    let dir = scratch("integer-edits");
    let main = r#"
trait Scale {
    fn scaled(&self, x: u64) -> u64 {
        x + 6
    }
}
struct A;
struct B;
impl Scale for A {}
impl Scale for B {}
fn pick(n: Option<u64>) -> u64 {
    n.unwrap_or(6)
}
fn main() {
    let mut acc: u64 = 6;
    let next: u8 = 11;
    acc += A.scaled(1) + B.scaled(2);
    println!("{} {} {} {}", acc, pick(None), next, 6);
}
"#;
    let original = format!("{main}// {}\n", "padding ".repeat(8250));
    for jobs in ["1", "3"] {
        let invoke = |out: &str, uncached: bool| {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_zustc"));
            if uncached {
                cmd.arg("--no-cache");
            }
            let result = cmd
                .current_dir(&dir)
                .env("ZUSTC_BUILD_PAR_MIN", "1")
                .args(["--time", "--keep-obj", "-j", jobs, "a.rs", "-o", out])
                .output()
                .unwrap();
            let log = String::from_utf8_lossy(&result.stderr);
            assert!(result.status.success(), "{log}");
            let run = Command::new(dir.join(out)).output().unwrap();
            assert!(run.status.success());
            (log.contains("edit: reused object"), run.stdout)
        };
        let file = format!("test-{jobs}");
        for (i, (old, new)) in [
            ("", ""),
            ("+ 6", "+ 0"),
            ("(6)", "(3)"),
            ("= 6;", "= 7;"),
            ("11;", "09;"),
            ("= 6;", "= 8;"),
            ("6", "6"),
            ("= 6;", "= 15;"),
            ("11;", "5;"),
            ("= 6;", "= 98;"),
            ("+ 6", "+ 100"),
        ]
        .iter()
        .enumerate()
        {
            let mut source = original.replace(old, new);
            if i == 5 {
                source = source.replace("+ 6", "+ 4").replace("(6)", "(2)");
            }
            if i == 9 {
                source = source.replace("+ 6", "+ 40").replace("(6)", "(25)").replace("11;", "2;");
            }
            fs::write(dir.join("a.rs"), source).unwrap();
            let (hit, stdout) = invoke(&file, false);
            assert_eq!(hit, (1..10).contains(&i), "{jobs} jobs: {i}");
            let fresh = format!("fresh-{jobs}-{i}");
            assert_eq!(invoke(&fresh, false), (false, stdout.clone()), "{i}");
            assert_eq!(invoke("uncached", true), (false, stdout), "{i}");
            if hit {
                let obj = |name: &str| fs::read(dir.join(format!("{name}.o"))).unwrap();
                assert!(obj(&file) == obj(&fresh), "{jobs} jobs: {i}");
            }
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn standalone_literal_cache_rejects_invalid_context_and_unrelated_files() {
    let dir = scratch("integer-edits-invalid");
    let extra = format!("// {}\n", "padding ".repeat(8300));
    let write = |value: &str| {
        fs::write(
            dir.join("a.rs"),
            format!(
                "fn main() {{\n    let n: u8 = {value};\n    println!(\"{{}}\", n);\n}}\n{extra}"
            ),
        )
        .unwrap();
    };
    let build = |name: &str, flag: &str| {
        let result = cli(&dir, &["--time", flag, "a.rs", "-o", name]);
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(!stderr.contains("edit: reused object"), "{stderr}");
        result.status.success()
    };
    write("9");
    let unrelated = dir.join("a.literals");
    fs::write(&unrelated, b"unrelated").unwrap();
    assert!(build("a", "--features="));
    assert_eq!(fs::read(unrelated).unwrap(), b"unrelated");
    assert!(build("b", "--features="));
    let path = dir.join("b.literals");
    let data = fs::read(&path).unwrap();
    write("4");
    assert!(build("b", "--features=other"));
    fs::write(&path, &data[..data.len() - 1]).unwrap();
    assert!(build("b", "--features="));
    fs::write(&path, &data).unwrap();
    for invalid in ["false", "300", "-", "missing"] {
        write(invalid);
        assert!(!build("b", "--features="));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn direct_object_reuse_requires_unmodified_single_file_input() {
    let dir = scratch("literal-map");
    let base = format!("fn main() {{\n    let mut x = 3;\n    x += 1;\n    println!(\"{{}}\", x);\n}}\n// {}\n", "p".repeat(66000));
    let build = |extra: &str, out: &str| {
        fs::write(dir.join("a.rs"), format!("{extra}\n{base}")).unwrap();
        let r = cli(&dir, &["a.rs", "-o", out, "--time"]);
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        assert!(!dir.join(format!("{out}.literals")).exists());
    };
    fs::write(dir.join("dep.rs"), "pub fn value() -> u8 { 1 }").unwrap();
    build("mod dep;", "module");
    build("include!(\"dep.rs\");", "inc");
    build("const NAME: Option<&str> = option_env!(\"TEST_NAME\");", "env");
    build("#[cfg(any())] fn absent() {}", "cfg");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn optimized_workspace_snapshot_rechecks_edits_and_preserves_summary_cache() {
    let dir = scratch("opt-bodies");
    fs::write(dir.join("ws.txt"), "lib dep dep.rs\nbin app app.rs dep\n").unwrap();
    fs::write(dir.join("dep.rs"), "pub fn value() -> u32 { 9 }\n").unwrap();
    let source = r#"#[inline(always)]
fn value() -> u32 { let v = 1; dep::value() + v }
fn main() { let count = value(); let text = format!("Count: {count}"); println!("{}", text); }
"#;
    let run = |src: &str, expected: Option<&str>, hit: bool| {
        fs::write(dir.join("app.rs"), src).unwrap();
        let build = |dest: &str, extra: &[&str]| {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_zustc"));
            cmd.args(["build", "ws.txt", "-o", dest, "-j", "1", "-O"])
                .args(extra)
                .current_dir(&dir)
                .env("XDG_CACHE_HOME", dir.join("cache"));
            if dest == "out" {
                cmd.env("ZUSTC_PROG_CACHE_LOG", "1").arg("--time");
            }
            cmd.output().unwrap()
        };
        let result = build("out", &[]);
        let fresh = build("fresh", &["--no-cache"]);
        let trace = String::from_utf8(result.stderr).unwrap();
        assert_eq!(result.status, fresh.status, "{trace}");
        assert_eq!(result.status.success(), expected.is_some(), "{trace}");
        assert_eq!(trace.contains("program: restored body snapshot"), hit, "{trace}");
        if let Some(value) = expected {
            for path in ["out/app", "fresh/app"] {
                let output = Command::new(dir.join(path)).output().unwrap();
                assert!(output.status.success());
                assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), value, "{trace}");
            }
        } else {
            assert!(trace.contains(String::from_utf8_lossy(&fresh.stderr).trim()), "{trace}");
        }
        trace
    };
    run(source, Some("Count: 10"), false);
    let label = source.replace("Count", "Value");
    run(&label.replace("1;", "3;"), Some("Value: 12"), true);
    run(&label.replace("1;", "8;"), Some("Value: 17"), true);
    // An ordinary edit after the fast path should still find the unchanged summaries.
    let change = source.replace("1;", "4;").replace("+ v", "- v");
    let trace = run(&change, Some("Count: 5"), false);
    assert!(trace.contains("1 items parsed"), "{trace}");
    run(&change.replace("4;", "5;"), Some("Count: 4"), true);
    fs::write(dir.join("dep.rs"), "pub fn value() -> u32 { 8 }\n").unwrap();
    // Only the declaration of this non-inlined dependency enters the
    // binary's analysis. Its new object must still be linked.
    run(&change.replace("4;", "3;"), Some("Count: 5"), true);
    fs::write(dir.join("dep.rs"), "pub fn value() -> bool { false }\n").unwrap();
    run(&change.replace("4;", "6;"), None, false);
    fs::write(dir.join("dep.rs"), "pub fn value() -> u32 { 8 }\n").unwrap();
    let cache = dir.join("out/app.bprog");
    let mut bytes = fs::read(&cache).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&cache, bytes).unwrap();
    run(&change.replace("4;", "2;"), Some("Count: 6"), false);
    run(&change.replace("4;", "1;"), Some("Count: 7"), true);
    run(&change.replace("4;", "false;"), None, false);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn optimized_workspace_reuses_declarations_and_rebuilds_changed_bodies() {
    let dir = scratch("opt-declarations");
    fs::write(dir.join("ws.txt"), "lib dep dep.rs\nbin app app.rs dep\n").unwrap();
    fs::write(dir.join("dep.rs"), "pub const BASE: u32 = 9;\n").unwrap();
    let source = r#"#[inline(always)]
fn value() -> u32 { dep::BASE + 1 }
fn main() { println!("{}", value()); }
"#;
    let run = |src: &str, expected: Option<&str>, reuse: bool| {
        fs::write(dir.join("app.rs"), src).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_zustc"))
            .args(["build", "ws.txt", "-o", "out", "-j", "1", "-O"])
            .current_dir(&dir)
            .env("XDG_CACHE_HOME", dir.join("cache"))
            .env("ZUSTC_PROG_CACHE_LOG", "1")
            .output()
            .unwrap();
        let trace = String::from_utf8(result.stderr).unwrap();
        assert_eq!(result.status.success(), expected.is_some(), "{trace}");
        assert_eq!(trace.contains("program: read"), reuse, "{trace}");
        if let Some(value) = expected {
            let output = Command::new(dir.join("out/app")).output().unwrap();
            assert!(output.status.success());
            assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), value);
        }
    };
    run(source, Some("10"), false);
    run(&source.replace("+ 1", "- 1"), Some("8"), true);
    run(&source.replace("dep::BASE + 1", "false"), None, true);
    run(&source.replace("u32 { dep::BASE + 1", "bool { false"), Some("false"), false);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn workspace_declaration_checks_keep_headers_separate_from_body_errors() {
    let dir = scratch("workspace-declaration-checks");
    fs::write(dir.join("ws.txt"), "lib dep dep.rs\nbin app app.rs dep\n").unwrap();
    fs::write(dir.join("dep.rs"), "pub const N: u32 = 9;\n").unwrap();
    let source = r#"trait Marker {}
struct Good;
impl Marker for Good {}
struct Wrap<T: Marker = Good>(T);
trait Get { type Value; }
impl Get for Good { type Value = u32; }
fn main() { let x: u32 = dep::N + 1; println!("{}", x); }
"#;
    let run = |src: &str, reused: bool, error: &str| {
        fs::write(dir.join("app.rs"), src).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_zustc"))
            .args(["build", "ws.txt", "-o", "out", "-j", "1"])
            .current_dir(&dir)
            .env("XDG_CACHE_HOME", dir.join("cache"))
            .env("ZUSTC_PROG_CACHE_LOG", "1")
            .env_remove("ZUSTC_DEP_PART_VERIFY")
            .output()
            .unwrap();
        let trace = String::from_utf8(result.stderr).unwrap();
        assert_eq!(trace.contains("program: reused declaration checks"), reused, "{src}: {trace}");
        assert_eq!(result.status.success(), error.is_empty(), "{trace}");
        assert!(trace.contains(error), "{trace}");
        let fresh = cli(&dir, &["build", "ws.txt", "-o", "fresh", "-j", "1", "--no-cache"]);
        assert_eq!(result.status, fresh.status, "{trace}");
        assert!(trace.ends_with(&String::from_utf8(fresh.stderr).unwrap()), "{trace}");
    };
    run(source, false, "");
    run(&source.replace("+ 1", "- 1"), true, "");
    run(&source.replace("dep::N + 1", "false"), true, "mismatched types");
    run(&source.replace("= Good>", "= u32>"), false, "E0277");
    run(&source.replace("impl Marker for Good {}", ""), false, "E0277");
    run(&source.replace("type Value = u32;", ""), false, "E0046");
    run(&source.replace("fn main()", "fn main() /* { */"), false, "");
    run(&source.replace("fn main()", "fn main() /* { */").replace("+ 1", "- 1"), false, "");
    run(&source.replace("type Value =", "/* marker */ type Value ="), false, "");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn workspace_impl_members_revalidate_owners_declarations_and_cycles() {
    let dir = scratch("workspace-impl-members");
    fs::write(dir.join("ws.txt"), "lib dep dep.rs\nbin app app.rs dep\n").unwrap();
    fs::write(dir.join("dep.rs"), "pub const N: u32 = 9;\n").unwrap();
    let original = "trait Get { type Value; }\nstruct S;\nimpl Get for S { type Value = u32; }\nfn main() { let x: u32 = dep::N + 1; println!(\"{}\", x); }\n";
    let check = |source: &str, reuse: bool, diagnostic: &str| {
        fs::write(dir.join("app.rs"), source).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_zustc"))
            .args(["build", "ws.txt", "-o", "out", "-j", "1"])
            .current_dir(&dir)
            .env("XDG_CACHE_HOME", dir.join("cache"))
            .env("ZUSTC_PROG_CACHE_LOG", "1")
            .env_remove("ZUSTC_DEP_PART_VERIFY")
            .output()
            .unwrap();
        let trace = String::from_utf8(result.stderr).unwrap();
        assert_eq!(trace.contains("program: reused impl member checks"), reuse, "{trace}");
        assert_eq!(result.status.success(), diagnostic.is_empty(), "{trace}");
        assert!(trace.contains(diagnostic), "{trace}");
        let fresh = cli(&dir, &["build", "ws.txt", "-o", "fresh", "-j", "1", "--no-cache"]);
        assert_eq!(result.status, fresh.status, "{trace}");
        assert!(trace.ends_with(&String::from_utf8(fresh.stderr).unwrap()), "{trace}");
    };
    check(original, false, "");
    check(&original.replace("+ 1", "- 1"), true, "");
    check(&original.replace("dep::N + 1", "false"), true, "mismatched types");
    let extra = original.replace("type Value =", "type Extra =");
    check(&extra, false, "E0437");
    check(&extra.replace("+ 1", "+ 2"), false, "E0437");
    check(&original.replace("type Value =", "type Value = u32; type Value ="), false, "E0201");
    check(&original.replace("type Value;", "type Extra;"), false, "E0437");
    let cycle = original.replace("impl Get for S {", "impl Get for S where Self::Value: Copy {");
    check(&cycle, false, "E0275");
    check(&cycle.replace("+ 1", "+ 2"), false, "E0275");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn workspace_impl_bounds_revalidate_declarations_and_changed_bodies() {
    let dir = scratch("workspace-impl-bounds");
    fs::write(dir.join("ws.txt"), "lib dep dep.rs\nbin app app.rs dep\n").unwrap();
    fs::write(dir.join("dep.rs"), "pub const N: u32 = 9;\n").unwrap();
    let original = r#"trait Marker {}
trait Need: Marker {
    type Value: Marker;
}
struct Good;
struct Other;
impl Marker for Good {}
impl Need for Good {
    type Value = Good;
}
fn main() {
    let x: u32 = dep::N + 1;
    println!("{}", x);
}
"#;
    let check = |source: &str, success: bool, reuse: bool| {
        fs::write(dir.join("app.rs"), source).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_zustc"))
            .args(["build", "ws.txt", "-o", "out", "-j", "1"])
            .current_dir(&dir)
            .env("XDG_CACHE_HOME", dir.join("cache"))
            .env("ZUSTC_PROG_CACHE_LOG", "1")
            .env_remove("ZUSTC_DEP_PART_VERIFY")
            .output()
            .unwrap();
        let trace = String::from_utf8(result.stderr).unwrap();
        assert_eq!(result.status.success(), success, "{trace}");
        assert_eq!(trace.contains("program: reused impl bounds"), reuse, "{trace}");
        let fresh = cli(&dir, &["build", "ws.txt", "-o", "fresh", "-j", "1", "--no-cache"]);
        assert_eq!(result.status, fresh.status, "{trace}");
        assert!(trace.ends_with(&String::from_utf8(fresh.stderr).unwrap()), "{trace}");
    };
    check(original, true, false);
    check(&original.replace("dep::N + 1", "dep::N - 1"), true, true);
    check(&original.replace("dep::N + 1", "false"), false, true);
    let wrong_super = original.replace("Need for Good", "Need for Other");
    check(&wrong_super, false, false);
    check(&wrong_super.replace("dep::N + 1", "dep::N - 1"), false, false);
    check(&original.replace("Value = Good", "Value = Other"), false, false);
    // A failure after checking the impl bounds must not record success.
    let overlap = original.replace("struct Other;", "struct Other; impl Marker for Good {}");
    check(&overlap, false, false);
    check(&overlap.replace("dep::N + 1", "dep::N + 2"), false, false);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_repeated_literal_error_preserves_the_fresh_diagnostic() {
    let dir = scratch("literal-mismatch");
    fs::write(dir.join("ws.txt"), "lib dep dep.rs\nbin app app.rs dep\n").unwrap();
    fs::write(dir.join("dep.rs"), "pub const N: u32 = 7;\n").unwrap();
    let build = |prefix: &str, expr: &str, hit: bool, success: bool| {
        let src = format!("{prefix}fn main() {{\n    let n: u32 = {expr};\n    println!(\"{{}}\", n + dep::N);\n}}\n");
        fs::write(dir.join("app.rs"), src).unwrap();
        let args = ["build", "ws.txt", "-o", "out", "--time", "-j", "1"];
        let result = cli(&dir, &args);
        let trace = String::from_utf8(result.stderr).unwrap();
        assert_eq!(result.status.success(), success, "{trace}");
        assert_eq!(trace.contains("reused literal type mismatch"), hit, "{trace}");
        let fresh = cli(&dir, &["build", "ws.txt", "-o", "fresh", "--no-cache", "-j", "1"]);
        assert_eq!(fresh.status, result.status, "{trace}");
        assert!(trace.ends_with(&String::from_utf8(fresh.stderr).unwrap()), "{trace}");
    };
    build("", "\"foo\"", false, false);
    assert!(!dir.join("out/app.fp").exists());
    build("", "\"bar\"", true, false);
    build("", "\"different length\"", false, false);
    build("", "122i16", false, false);
    build("", "123i16", true, false);
    fs::write(dir.join("out/app.build-error"), "bad").unwrap();
    build("", "124i16", false, false);
    build("\n", "125i16", false, false);
    build("fn other() { let bad: i32 = false; }\n", "126i16", false, false);
    // Expansion changes the source. Only actual lint levels require
    // retaining the original text and comparing it byte for byte.
    let expansion = "macro_rules! one { () => { 1 } }\nfn extra() -> u32 { one!() }\n";
    let ordinary = format!("#[allow(dead_code)]\nfn deny_unknown_fields() {{}}\n{expansion}");
    build(&ordinary, "\"first\"", false, false);
    build(&ordinary, "\"other\"", true, false);
    let denied = format!("#![deny(unused_must_use)]\n{expansion}");
    build(&denied, "\"first\"", false, false);
    build(&denied, "\"other\"", false, false);
    build("", "3u32", false, true);
    assert_eq!(Command::new(dir.join("out/app")).output().unwrap().stdout, b"10\n");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn standalone_added_statements_still_check_the_changed_body() {
    let dir = scratch("scalar-statements");
    let old = format!("{}fn pick(n: i32) -> i32 {{\n    if n < 0 {{ 0 }} else {{ n }}\n}}\nfn main() {{ let x: i32 = pick(4); }}\n", "\n".repeat(140_000));
    let run = |body: &str, valid: bool| {
        let src = old.replacen("{\n", &format!("{{\n{body}"), 1);
        fs::write(dir.join("main.rs"), src).unwrap();
        for args in [&["check", "main.rs"][..], &["main.rs", "-o", "app"][..]] {
            let p = cli(&dir, args);
            let stderr = String::from_utf8_lossy(&p.stderr);
            assert_eq!(p.status.success(), valid, "{stderr}");
            if !valid {
                assert!(stderr.contains("140002:") && stderr.contains("mismatched types"), "{stderr}");
            }
        }
    };
    run("", true);
    run("    if n == 8 { return 3; }\n", true);
    run("    if n == true { return 3; }\n", false);
    assert!(dir.join("app.front").is_file());
    assert!(fs::read_dir(dir.join("cache/zust/check")).unwrap()
        .any(|f| f.unwrap().path().extension().is_some_and(|ext| ext == "front")));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn standalone_entry_checks_require_the_original_success_and_type_check_the_prefix() {
    let dir = scratch("entry-guards");
    let run = |header: &str, add: &str, tail: &str, valid: bool, reuse: bool| {
        let text = format!("{}{header}\n{add}{tail}", "\n".repeat(66_000));
        fs::write(dir.join("guards.rs"), text).unwrap();
        let warmed = cli(&dir, &["check", "--time", "guards.rs"]);
        let fresh = cli(&dir, &["check", "--no-cache", "--time", "guards.rs"]);
        let stderr = String::from_utf8_lossy(&warmed.stderr);
        assert_eq!(warmed.status.success(), valid, "{stderr}");
        assert_eq!(warmed.status.success(), fresh.status.success(), "{stderr}");
        assert_eq!(stderr.contains("checked independent function prefix"), reuse, "{add}\n{stderr}");
        if !valid {
            assert_eq!(warmed.stderr, fresh.stderr, "{stderr}");
        }
    };
    let head = "fn choose(v: u8, limit: u8) -> u8 {";
    let tail = "    v\n}\nfn main() { let _ = choose(0, 4); }\n";
    run(head, "", tail, true, false);
    run(head, "    if v > limit && limit != 0 { return limit; }\n    if v == 0 { return 1; }\n", tail, true, true);
    run(head, "    if v == true { return 9; }\n", tail, false, false);
    run(head, "    if v > 0 { return false; }\n", tail, false, false);
    run(head, "    if v > 0 { return 511; }\n", tail, false, false);
    run(head, "    if v > 0 { return v; }\n", &tail.replacen("    v", "    false", 1), false, false);
    run(head, "    if v > 0 { return v; } let v = false;\n", tail, false, false);
    let head = "fn size(xs: &mut Vec<u32>) -> usize {";
    let tail = "    xs.len()\n}\nfn main() {}\n";
    run(head, "", tail, true, false);
    run(head, "    if xs.is_empty() { return 0; }\n", tail, true, true);
    run(head, "    if xs.len() > true { return 1; }\n", tail, false, false);
    run(head, "    if xs.pop() == None { return 0; }\n", tail, true, false);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn standalone_prefixes_in_macro_inputs_and_position_sensitive_code_are_not_separable() {
    let dir = scratch("guard-context");
    for (start, end) in [
        ("macro_rules! pass { ($($t:tt)*) => {$($t)*}; }\npass! {\n", "}\n"),
        ("", "const LINE: u32 = line!();\n"),
        ("", "fn another() { let _ = column!(); }\n"),
    ] {
        for add in ["", "    if z == 1 { return 2; }\n"] {
            let text = format!("{}{start}fn read(z: i32) -> i32 {{\n{add}    z\n}}\n{end}fn main() {{}}\n", "\n".repeat(66_000));
            fs::write(dir.join("nested.rs"), text).unwrap();
            let p = cli(&dir, &["check", "--time", "nested.rs"]);
            let stderr = String::from_utf8_lossy(&p.stderr);
            assert!(p.status.success(), "{stderr}");
            assert!(!stderr.contains("checked independent function prefix"), "{stderr}");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn standalone_build_edits_all_instances_and_preserves_panic_positions() {
    let dir = scratch("body-insertion");
    let program = r#"trait Read {
    fn read(&self, x: u8) -> u8 {
        x + 1
    }
}
impl Read for u16 {}
impl Read for u32 {}
fn trip(x: usize) {
    let a = [1u8, 2];
    if x == 0 {
        let missing: Option<u8> = None;
        println!("{}", missing.unwrap());
    }
    println!("{}", a[x]);
}
fn main() {
    let n = 7;
    let x = 10u16.read(n);
    let y = 12u32.read(n);
    println!("{} {}", x, y);
    trip(y as usize);
}
"#;
    let base = format!("{program}// {}\n", "a".repeat(66_000));
    for jobs in ["1", "3"] {
        let output = format!("warm-{jobs}");
        let build = |name: &str, fresh: bool| {
            let mut args = vec!["a.rs", "-o", name, "--time", "--keep-obj", "-j", jobs];
            if fresh {
                args.push("--no-cache");
            }
            let p = cli(&dir, &args);
            let stderr = String::from_utf8_lossy(&p.stderr);
            assert!(p.status.success(), "{stderr}");
            assert!(dir.join(format!("{name}.o")).exists());
            let result = Command::new(dir.join(name)).output().unwrap();
            (stderr.contains("recompiled edited function"), result)
        };
        fs::write(dir.join("a.rs"), &base).unwrap();
        assert!(!build(&output, false).0);
        for (value, padding) in [(1, ""), (8, "\n"), (0, "\n\n")] {
            let guard = format!("    if x == 7 {{ return {value}; }}\n{padding}        x + 1");
            fs::write(dir.join("a.rs"), base.replace("    x + 1", &guard)).unwrap();
            let (hit, result) = build(&output, false);
            assert!(hit);
            let (fresh_hit, clean) = build("clean", true);
            assert!(!fresh_hit);
            assert_eq!(result, clean);
            assert_eq!(result.status.success(), value == 1);
            if value == 1 {
                assert!(result.stdout.starts_with(b"1 1\n"));
            }
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn standalone_body_reuse_requires_matching_context_and_a_valid_edit() {
    let dir = scratch("body-insertion-misses");
    let input = dir.join("a.rs");
    let sidecar = dir.join("app.bodies");
    let base = format!("fn inc(x: u8) -> u8 {{\n    x + 1\n}}\nfn main() {{ println!(\"{{}}\", inc(7)); }}\n// {}\n", "a".repeat(66_000));
    let try_build = |source: &str, option: &str, ok: bool| {
        fs::write(&input, source).unwrap();
        let result = cli(&dir, &["a.rs", "--time", "-o", "app", option]);
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.success(), ok, "{stderr}");
        assert!(!stderr.contains("recompiled edited function"), "{stderr}");
    };
    let option = "--features=";
    let unrelated = dir.join("other.bodies");
    fs::write(&input, &base).unwrap();
    fs::write(&unrelated, b"user file").unwrap();
    assert!(cli(&dir, &["a.rs", "-o", "other"]).status.success());
    assert_eq!(fs::read(&unrelated).unwrap(), b"user file");
    try_build(&base, option, true);
    let bytes = fs::read(&sidecar).unwrap();
    let edit = |prefix: &str| base.replace("    x + 1", &format!("    {prefix}\n    x + 1"));
    let good = edit("if x == 7 { return 3; }");
    try_build(&good, "--features=other", true);
    fs::write(&sidecar, &bytes[..bytes.len() - 1]).unwrap();
    try_build(&good, option, true);
    fs::write(&sidecar, &bytes).unwrap();
    try_build(&good.replace("inc(7)", "inc(9)"), option, true);
    for bad in ["if x == true { return 1; }", "if x == 7 { return false; }", "if x == 7 { return missing; }"] {
        try_build(&edit(bad), option, false);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn workspace_insertions_preserve_caller_and_panic_locations_after_doc_edits() {
    let dir = scratch("workspace-insert");
    fs::write(dir.join("ws.txt"), "lib dep dep.rs\nlib num num.rs\nbin app app.rs dep num\n").unwrap();
    fs::write(dir.join("dep.rs"), "#[track_caller]\npub fn at() -> u32 { std::panic::Location::caller().line() }\n").unwrap();
    fs::write(dir.join("num.rs"), "pub fn sample() -> u32 { 41 }\n").unwrap();
    let src = r#"
pub struct Value;
fn main() {
    println!("{} {} {}", dep::at(), num::sample(), std::panic::Location::caller().line());
    other();
    panic!("stop");
}
pub struct After;
fn other() {
    println!("{}", dep::at());
}
"#;
    let run = |out: &str, source: &str, body: bool, docs: bool| {
        fs::write(dir.join("app.rs"), source).unwrap();
        let p = cli(&dir, &["build", "ws.txt", "-o", out, "--time"]);
        let log = String::from_utf8_lossy(&p.stderr);
        assert!(p.status.success(), "{log}");
        assert_eq!(log.contains("recompiled edited function from workspace image"), body, "{log}");
        assert_eq!(log.contains("updated source map for documentation"), docs, "{log}");
        let p = Command::new(dir.join(out).join("app")).env_remove("RUST_BACKTRACE").output().unwrap();
        assert!(!p.status.success());
        assert!(String::from_utf8_lossy(&p.stderr).contains("app.rs:"), "{p:?}");
        (p.stdout, p.stderr)
    };
    for (i, (function, item)) in [("main", "Value"), ("main", "After"), ("other", "Value")].iter().enumerate() {
        let inc = format!("inc{i}");
        assert_eq!(run(&inc, src, false, false).0, b"4 41 4\n10\n");
        let header = format!("fn {function}() {{\n");
        let edited = src.replace(&header, &format!("{header}    let _ = 1234u32;\n"));
        assert_eq!(run(&inc, &edited, true, false), run(&format!("full{i}"), &edited, false, false));
        let name = format!("pub struct {item}");
        let documented = edited.replace(&name, &format!("/// Current name.\n{name}"));
        assert_eq!(run(&inc, &documented, false, true), run(&format!("docs{i}"), &documented, false, false));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn workspace_insertions_reject_stale_images_and_invalid_statements() {
    let dir = scratch("workspace-invalid");
    fs::write(dir.join("ws.txt"), "lib dep dep.rs\nlib num num.rs\nbin app app.rs dep num\n").unwrap();
    fs::write(dir.join("dep.rs"), "pub fn get() -> u32 { 3 }\n").unwrap();
    fs::write(dir.join("num.rs"), "pub fn value() -> u32 { 10 }\n").unwrap();
    let build = |out: &str, line: &str, error: Option<&str>| {
        let code = format!("fn main() {{\n{line}    println!(\"{{}}\", dep::get() + num::value());\n}}\n");
        fs::write(dir.join("app.rs"), code).unwrap();
        let p = cli(&dir, &["build", "ws.txt", "-o", out, "--time"]);
        let log = String::from_utf8_lossy(&p.stderr);
        assert!(!log.contains("recompiled edited function from workspace image"), "{log}");
        assert_eq!(p.status.success(), error.is_none(), "{log}");
        if let Some(msg) = error {
            assert!(log.contains(msg), "{log}");
        }
    };
    build("inc", "", None);
    build("inc", "    let _ = 300u8;\n", Some("out of range"));
    build("inc", "    let _ = core::convert::missing(3u32);\n", Some("missing"));
    build("cut", "", None);
    let path = dir.join("cut/app.wimage");
    let mut bytes = fs::read(&path).unwrap();
    bytes.truncate(bytes.len() / 2);
    fs::write(path, bytes).unwrap();
    build("cut", "    let _ = 1;\n", None);
    build("dep", "", None);
    fs::write(dir.join("num.rs"), "pub fn value(n: u32) -> u32 { n }\n").unwrap();
    build("dep", "    let _ = 2;\n", Some("E0061"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn standalone_literal_edits_keep_previous_inodes_and_match_clean_links() {
    let dir = scratch("integer-links");
    let src = |value: &str| format!(
        "fn main() {{\n    let n: u64 = {value};\n    println!(\"{{}}\", n);\n}}\n// {}\n",
        "padding ".repeat(8350)
    );
    let build = |out: &str, cached: bool| {
        let arg = if cached { "--time" } else { "--no-cache" };
        let result = cli(&dir, &[arg, "sample.rs", "-o", out]);
        let trace = String::from_utf8(result.stderr).unwrap();
        assert!(result.status.success(), "{trace}");
        trace
    };
    fs::write(dir.join("sample.rs"), src("8")).unwrap();
    let initial = build("sample", true);
    assert!(!initial.contains("cached link"), "{initial}");
    fs::hard_link(dir.join("sample"), dir.join("first")).unwrap();
    for value in ["24", "9", "8"] {
        fs::write(dir.join("sample.rs"), src(value)).unwrap();
        let trace = build("sample", true);
        assert!(trace.contains("reused object with integer literals"), "{trace}");
        if trace.contains("cached link") {
            let before = fs::read(dir.join("first")).unwrap();
            let after = fs::read(dir.join("sample")).unwrap();
            assert_eq!(before.len(), after.len());
            let changed = before.iter().zip(&after).filter(|(a, b)| a != b).count();
            assert_eq!(changed, usize::from(value != "8"));
        }
        build("fresh", false);
        for (name, expected) in [("sample", value), ("fresh", value), ("first", "8")] {
            let o = Command::new(dir.join(name)).output().unwrap();
            assert!(o.status.success());
            assert_eq!(o.stdout, format!("{expected}\n").as_bytes(), "{trace}");
        }
        assert!(!dir.join("sample.o").exists());
    }
    fs::write(dir.join("sample.rs"), src("17")).unwrap();
    let with_object = cli(&dir, &["--time", "--keep-obj", "sample.rs", "-o", "sample"]);
    assert!(with_object.status.success());
    assert!(!String::from_utf8_lossy(&with_object.stderr).contains("cached link"));
    assert!(dir.join("sample.o").is_file());
    fs::remove_dir_all(&dir).unwrap();
}
