//! A parallel build (forked children) writes the same .o as `-j 1` (#192).
//!
//! The case that once differed: a fn compiled in a child that coerces a closure with no captures to a fn pointer
//! (examples/coercions.rs). Its Blob named the closure's fn-pointer instance (request_fnptr), which the encoding writes
//! as the closure's own: the parent's code called the closure through a fn pointer with the environment's parameter,
//! and the program panicked ("attempt to multiply with overflow") where `-j 1`'s printed its results. A Blob that names
//! such an instance is now compiled again by the parent (sendable), as check_many does.

/// examples/coercions.rs with enough fns before it that the first wave (main among them) is split across 4 children at
/// the default threshold (16 per child)
fn program() -> String {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/coercions.rs")).unwrap();
    let mut pads = String::new();
    let mut calls = String::from("    let mut acc = 0u64;\n");
    for k in 0..96 {
        pads.push_str(&format!("fn pad{k}(x: u64) -> u64 {{ x.wrapping_mul({}) ^ {k} }}\n", k + 3));
        calls.push_str(&format!("    acc = acc.wrapping_add(pad{k}(acc));\n"));
    }
    calls.push_str("    if acc == 1 { println!(\"{}\", acc); }\n");
    let i = src.find("fn main() {").unwrap();
    let j = i + src[i..].find('\n').unwrap() + 1;
    format!("{pads}{}{calls}{}", &src[..j], &src[j..])
}

#[test]
fn parallel_builds_write_the_object_of_one_job() {
    let dir = std::env::temp_dir().join(format!("zust_build_parallel_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("p.rs");
    std::fs::write(&src, program()).unwrap();
    // (the object and what the program prints, built with this number of jobs; `split`: every wave split)
    let build = |jobs: &str, split: bool| -> (Vec<u8>, String) {
        let out = dir.join(format!("p_{jobs}_{split}"));
        let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_zustc"));
        c.args(["--no-cache", "--keep-obj", "-j", jobs]).arg(&src).arg("-o").arg(&out).env_remove("ZUSTC_BUILD_PAR_MIN");
        if split {
            c.env("ZUSTC_BUILD_PAR_MIN", "1");
        }
        let o = c.output().unwrap();
        assert!(o.status.success(), "-j{jobs}: {}", String::from_utf8_lossy(&o.stderr));
        let obj = std::fs::read(out.with_extension("o")).unwrap();
        let run = std::process::Command::new(&out).output().unwrap();
        (obj, format!("{:?} {}", run.status.code(), String::from_utf8_lossy(&run.stdout)))
    };
    let one = build("1", false);
    assert!(one.1.starts_with("Some(0) 20 4 25 12 3"), "{}", one.1);
    for split in [false, true] {
        let many = build("4", split);
        assert_eq!(many.1, one.1, "-j4 (split {split}): what the program prints");
        assert!(many.0 == one.0, "-j4 (split {split}): the .o differs from -j1's");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A closure of a method of a generic impl for a tuple, built with every wave split across children: its struct's
/// name starts with the self type's (`#tuple2::go::{closure#0}`), which was taken for a tuple's, so a child wrote the
/// closure as a tuple of its captures and its result, and the parent could not read the fn back ("internal: cannot
/// decode a compiled function"; in a check, tokio's `lookup_host` gave errors -j1 does not, #743)
#[test]
fn closure_of_an_impl_for_a_tuple_is_sent_as_a_closure() {
    let dir = std::env::temp_dir().join(format!("zust_build_parallel_tuple_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("t.rs");
    std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/acg/closure_in_tuple_impl.rs"), &src).unwrap();
    let out = dir.join("t");
    let o = std::process::Command::new(env!("CARGO_BIN_EXE_zustc"))
        .args(["--no-cache", "-j", "4"])
        .arg(&src)
        .arg("-o")
        .arg(&out)
        .env("ZUSTC_BUILD_PAR_MIN", "1")
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let run = std::process::Command::new(&out).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout), "1002 3004 (5, 6)\n");
    let _ = std::fs::remove_dir_all(&dir);
}
