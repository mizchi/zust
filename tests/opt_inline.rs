//! Builds tests/probe, examples and tests/acg with session's `-O` (inline expansion of small fns + skipping minclif's re-reads) and checks
//! that the output (stdout, stderr, exit code) is the same as without `-O`.
//! (`-O` does not check for overflow, so the ones that panic on overflow (those with overflow in their names) are excluded)
#![cfg(feature = "acg")]
use std::path::PathBuf;

#[path = "common/par.rs"]
mod par;

#[test]
fn collecting_boxed_objects_keeps_explicit_item_lifetimes() {
    let src = include_str!("acg/collect_boxed_lifetimes.rs");
    let dir = std::env::temp_dir().join(format!("drv2inl_items_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let binary = dir.join("probe");
    for opt in [false, true] {
        for invalid in [
            src.replace("Part<'_>", "Part<'static>"),
            src.replace("Part<'_>", "Part<'_> + Send"),
        ] {
            let err = zustc::session::build(&invalid, &binary, opt, None).unwrap_err();
            let expected = ["mismatched types", "lifetime may not live long enough", "cannot be built from an iterator"];
            assert!(expected.iter().any(|text| err.contains(text)), "{err}");
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn optimized_trait_object_results_keep_inferred_lifetimes() {
    let src = r#"
trait T<'a> {}
struct S<U>(U);
impl<'a, U: 'a> T<'a> for S<U> {}

fn coerce<'a>(s: &'a S<u8>) -> &'a dyn T<'a> {
    let object: &dyn T = s;
    object
}

fn main() {
    let s = S(5u8);
    let _ = coerce(&s);
    println!("ok");
}
"#;
    let dir = std::env::temp_dir().join(format!("drv2inl_dyn_bound_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let binary = dir.join("probe");
    zustc::session::build(src, &binary, true, None).unwrap();
    let output = std::process::Command::new(&binary).output().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"ok\n");
}

// (in 4 parts, each a test of its own: all of it is ~200 CPU-seconds)
mod inline_keeps_behavior {
    crate::par::shards!(super::inline_keeps_behavior; part_1, part_2, part_3, part_4);
}

fn inline_keeps_behavior(part: usize, parts: usize) {
    // (a directory of its own for each part: they run side by side in one process under cargo test)
    let dir = std::env::temp_dir().join(format!("drv2inl_{}_{part}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut files: Vec<PathBuf> = vec![];
    for d in ["tests/probe", "examples", "tests/acg"] {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_some_and(|x| x == "rs") && !p.to_string_lossy().contains("overflow") {
                files.push(p);
            }
        }
    }
    files.sort();
    let files = par::part(files, part, parts);
    let results = par::par_map(&files, |p| -> Option<Result<(), String>> {
        let name = p.file_stem().unwrap().to_string_lossy().to_string();
        let src = std::fs::read_to_string(p).unwrap();
        // (a directory of its own for each source directory: two of them have a file of the same name)
        let sub = dir.join(p.parent().unwrap().file_name().unwrap());
        std::fs::create_dir_all(&sub).unwrap();
        let (a, b) = (sub.join(format!("{name}.0")), sub.join(format!("{name}.1")));
        if zustc::session::build(&src, &a, false, None).is_err() {
            return None;
        }
        if let Err(e) = zustc::session::build(&src, &b, true, None) {
            return Some(Err(format!("{name}: -O build failed: {}", e.lines().next().unwrap_or(""))));
        }
        let run = |e: &PathBuf| std::process::Command::new(e).stdin(std::process::Stdio::null()).output().unwrap();
        let (x, y) = (run(&a), run(&b));
        if x.stdout == y.stdout && x.stderr == y.stderr && x.status.code() == y.status.code() {
            Some(Ok(()))
        } else {
            Some(Err(format!("{name}: differs (exit {:?} vs {:?})", x.status.code(), y.status.code())))
        }
    });
    let ok = results.iter().filter(|r| matches!(r, Some(Ok(())))).count();
    let bad: Vec<String> = results.into_iter().filter_map(|r| r?.err()).collect();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    // (at least 130 programs compared in all: a share of them in each part)
    assert!(ok >= par::share(130, part, parts), "{ok}");
}
