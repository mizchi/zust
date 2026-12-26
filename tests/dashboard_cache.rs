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
        .output()
        .unwrap()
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
    assert!(fs::metadata(dir.join("a.front")).unwrap().len() > 132_000);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn standalone_layouts_recheck_bodies_and_validate_saved_bytes() {
    let dir = scratch("layout-edits");
    let prefix = "// padding\n".repeat(6500);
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
    for (message, hit) in [("before", false), ("after", true)] {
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
        assert_eq!(String::from_utf8(output.stdout).unwrap(), format!("{message}\n"));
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
    let witness = entry(stamp);
    assert_eq!(fs::metadata(&witness).unwrap().len(), 16);
    let slot = entry(dir.join("cache/zust/check"));
    fs::write(&slot, b"bad header").unwrap();
    let rebuilt = check();
    assert!(rebuilt.status.success() && !hit(&rebuilt));
    assert!(fs::metadata(&slot).unwrap().len() > 10);
    fs::write(&witness, b"bad").unwrap();
    assert!(check().status.success());
    assert_eq!(fs::metadata(&witness).unwrap().len(), 16);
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
    assert!(check().status.success());
    fs::write(&source, "fn main(){let _: u8 = false;}").unwrap();
    assert!(!check().status.success());
    fs::remove_file(&source).unwrap();
    assert!(!check().status.success());
    fs::remove_dir_all(dir).unwrap();
}
