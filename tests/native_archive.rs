use std::path::{Path, PathBuf};
use std::process::Command;

const ZUSTC: &str = env!("CARGO_BIN_EXE_zustc");

fn directory() -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("native-archive-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn standalone_library_links_as_a_native_archive() {
    let dir = directory();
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
