// Ask the native linker driver for its own archive. Unsupported drivers
// or installations without the archive keep the default unwind linkage.
fn has_unwinder() -> bool {
    let cc = std::env::var_os("RUSTC_LINKER").unwrap_or_else(|| "cc".into());
    let Ok(output) = std::process::Command::new(cc)
        .arg("-print-file-name=libgcc_eh.a")
        .output()
    else {
        return false;
    };
    let Ok(path) = std::str::from_utf8(&output.stdout) else {
        return false;
    };
    let path = std::path::Path::new(path.trim());
    output.status.success() && path.is_absolute() && path.is_file()
}

// The executables are linked non-PIE on x86-64 Linux: a PIE spends ~10% of a no-op build (~0.17M instructions) on the
// dynamic loader's relocations at every start. Only this package's binaries: proc-macro crates must stay shared
// objects
fn main() {
    println!("cargo:rustc-check-cfg=cfg(zust_gcc_eh)");
    let target = std::env::var("TARGET").unwrap_or_default();
    if target == "x86_64-unknown-linux-gnu" {
        println!("cargo:rustc-link-arg-bins=-no-pie");
        if std::env::var("HOST").as_deref() == Ok(target.as_str()) && has_unwinder() {
            println!("cargo:rustc-cfg=zust_gcc_eh");
        }
    }
    println!("cargo:rerun-if-changed=build.rs");
}
