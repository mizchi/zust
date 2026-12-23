//! The plugins for Vite, Rolldown and esbuild (node/). `BUNDLERS`: a directory whose `node_modules` holds `vite` and
//! `esbuild`; skipped without it.

use std::path::Path;
use std::process::Command;

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().map(|e| e.unwrap().path()) {
        let to = to.join(e.file_name().unwrap());
        if e.is_dir() { copy(&e, &to) } else { std::fs::copy(&e, &to).map(|_| ()).unwrap() }
    }
}

#[cfg(unix)]
#[test]
fn bundlers_read_zsc_files() {
    let Some(modules) = std::env::var_os("BUNDLERS") else {
        eprintln!("skipped: no bundlers (set BUNDLERS)");
        return;
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let d = root.join("target/test-out/bundlers");
    let _ = std::fs::remove_dir_all(&d);
    copy(&root.join("tests/node"), &d);
    copy(&root.join("node"), &d.join("node_modules/zustscript"));
    for e in std::fs::read_dir(Path::new(&modules).join("node_modules")).unwrap().map(|e| e.unwrap()) {
        std::os::unix::fs::symlink(e.path(), d.join("node_modules").join(e.file_name())).unwrap();
    }
    std::fs::write(d.join("package.json"), "{ \"type\": \"module\" }").unwrap();
    std::fs::copy(root.join("tests/bundlers.mjs"), d.join("run.mjs")).unwrap();
    let tmp = d.join("tmp");
    std::fs::create_dir(&tmp).unwrap();
    let o = Command::new("node").current_dir(&d).env("ZSC", env!("CARGO_BIN_EXE_zsc")).env("TMPDIR", &tmp).arg("run.mjs").output().unwrap();
    assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    let left: Vec<_> = std::fs::read_dir(&tmp).unwrap().map(|e| e.unwrap().file_name()).filter(|n| n.to_string_lossy().starts_with("zsc-")).collect();
    assert!(left.is_empty(), "{left:?}");
}
