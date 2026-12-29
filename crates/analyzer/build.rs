use std::path::PathBuf;

#[path = "src/library_files.rs"]
mod library_files;

// rust-src is optional. Every record is checked against the current
// sysroot at run time, including when a different toolchain is selected.
fn bundle() -> Option<Vec<u8>> {
    let rc = std::env::var_os("RUSTC")?;
    let result = std::process::Command::new(rc).args(["--print", "sysroot"]).output().ok()?;
    if !result.status.success() { return None; }
    let root = String::from_utf8(result.stdout).ok()?;
    let lib = PathBuf::from(root.trim()).join("lib/rustlib/src/rust/library");
    let mut bundle = Vec::new();
    for krate in ["core", "alloc", "std"] {
        let mut paths = vec![];
        library_files::rs_files(&lib.join(krate).join("src"), &mut paths, 0);
        for p in paths {
            let Ok(rel) = p.strip_prefix(&lib) else { continue };
            let rel = rel.to_string_lossy();
            if library_files::skip_lib(&rel) { continue; }
            let Ok(src) = std::fs::read_to_string(&p) else { continue };
            let module = zust_ide::navigate::module_of(&rel);
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                zust_ide::navigate::LibraryCache::bundle(&mut bundle, src, module)
            }));
        }
    }
    Some(bundle)
}

fn main() {
    // The executables are linked non-PIE on x86-64 Linux: a PIE spends ~10% of a no-op build (~0.17M instructions) on the
    // dynamic loader's relocations at every start. Only this package's binaries: proc-macro crates must stay shared
    // objects
    let target = std::env::var("TARGET").unwrap_or_default();
    if target == "x86_64-unknown-linux-gnu" {
        println!("cargo:rustc-link-arg-bins=-no-pie");
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/library_files.rs");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out.join("sysroot.idx"), bundle().unwrap_or_default()).unwrap();
}
