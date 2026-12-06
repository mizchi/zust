use std::path::{Path, PathBuf};
use std::process::Command;

const ZUSTC: &str = env!("CARGO_BIN_EXE_zustc");

fn directory(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("native-archive-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn standalone_library_links_as_a_native_archive() {
    let dir = directory("library");
    let src = dir.join("library.rs");
    let archive = dir.join("library.rlib");
    std::fs::write(&src, r#"
#![cfg_attr(native_archive, crate_type = "rlib")]

fn helper(value: i32) -> i32 { value * 2 }

#[unsafe(no_mangle)]
pub extern "C" fn scaled(value: i32) -> i32 { helper(value) + 1 }

fn main() { assert_eq!(scaled(3), 7); }

#[test]
fn smoke() { main(); }
"#).unwrap();
    let build = |out: &Path, flags: &[&str]| {
        let result = Command::new(ZUSTC)
            .args(["--edition=2024", "--no-cache"]).args(flags).arg(&src).arg("-o").arg(out).output().unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    };
    build(&archive, &["--cfg", "native_archive"]);
    assert!(std::fs::read(&archive).unwrap().starts_with(b"!<arch>\n"));

    let caller = dir.join("caller.c");
    let exe = dir.join("caller");
    std::fs::write(&caller, "extern int scaled(int);\nint main(void) { return scaled(20) != 41; }\n").unwrap();
    let link = Command::new("cc").arg(&caller).arg(&archive).arg("-o").arg(&exe).output().unwrap();
    assert!(link.status.success(), "{}", String::from_utf8_lossy(&link.stderr));
    assert!(Command::new(&exe).status().unwrap().success());

    let harness = dir.join("harness");
    build(&harness, &["--cfg", "native_archive", "--test"]);
    let result = Command::new(&harness).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert!(String::from_utf8_lossy(&result.stdout).contains("test smoke ... ok"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn standalone_archives_keep_panic_tables_private() {
    let dir = directory("panic");
    let mut archives = Vec::new();
    for (name, value) in [("first", 10), ("second", 20)] {
        let src = dir.join(format!("{name}.rs"));
        let archive = dir.join(format!("{name}.a"));
        std::fs::write(&src, format!(r#"
#![crate_type = "staticlib"]
#[no_mangle]
pub extern "C" fn {name}(i: usize) -> i32 {{ [{value}, {value} + 1][i] }}
"#)).unwrap();
        let result = Command::new(ZUSTC).arg("--no-cache").arg(&src).arg("-o").arg(&archive).output().unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        archives.push(archive);
    }
    let caller = dir.join("caller.c");
    let exe = dir.join("caller");
    std::fs::write(&caller, r#"
#include <stddef.h>
extern int first(size_t);
extern int second(size_t);
int main(void) { return first(0) + second(1) != 31; }
"#).unwrap();
    let link = Command::new("cc").arg(&caller).args(&archives).arg("-o").arg(&exe).output().unwrap();
    assert!(link.status.success(), "{}", String::from_utf8_lossy(&link.stderr));
    assert!(Command::new(&exe).status().unwrap().success());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rebuilding_to_the_same_path_can_change_the_output_kind() {
    let dir = directory("output");
    let src = dir.join("input.rs");
    let out = dir.join("output");
    let body = "#[no_mangle] pub extern \"C\" fn main() -> i32 { 0 }\n";
    let build = |attrs: &str| {
        std::fs::write(&src, format!("{attrs}{body}")).unwrap();
        let result = Command::new(ZUSTC).args(["--no-cache", "--keep-obj"]).arg(&src).arg("-o").arg(&out).output().unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    };
    build("");
    assert!(Command::new(&out).status().unwrap().success());
    let obj = std::fs::read(out.with_extension("o")).unwrap();
    build("#![crate_type = \"staticlib\"]\n");
    assert_eq!(obj, std::fs::read(out.with_extension("o")).unwrap());
    assert!(std::fs::read(&out).unwrap().starts_with(b"!<arch>\n"));
    build("");
    assert!(Command::new(&out).status().unwrap().success());
    let _ = std::fs::remove_dir_all(&dir);
}
