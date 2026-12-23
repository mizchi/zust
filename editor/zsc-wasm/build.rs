//! The compiler is recursive, and bounds how deep a source nests (crates/zustscript/src/analysis.rs, `STACK`): wasm's
//! default stack of 1 MB does not hold the deepest one it accepts.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|a| a == "wasm32") {
        println!("cargo:rustc-link-arg=-zstack-size={}", 16 << 20);
    }
}
