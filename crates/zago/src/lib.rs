//! zago: a Cargo-compatible build driver for zustc (mizchi/zust#28).
//!
//! It reads Cargo.toml and Cargo.lock, finds the sources (workspace members, path dependencies, and crates.io
//! packages that `cargo fetch` unpacked), activates features as cargo does, and builds the graph with zustc's
//! workspace build, in process. `zago metadata` writes the JSON of `cargo metadata`.
//!
//! - `toml`: the TOML parser (no crates.io dependency); `json`: a JSON reader, for cargo's index cache
//! - `manifest`: Cargo.toml (targets, dependencies, features, workspace inheritance)
//! - `lock`: Cargo.lock, and where locked sources are
//! - `semver`: versions and requirements
//! - `platform`: targets and `cfg(..)` platform keys
//! - `resolve`: the package graph and feature activation
//! - `metadata`: `zago metadata`
//! - `compile`: `zago build` / `run`

pub mod build_script;
pub mod compile;
#[doc(hidden)]
#[cfg(target_os = "linux")]
pub mod fresh;
#[doc(hidden)]
#[cfg(not(target_os = "linux"))]
pub mod fresh {
    use std::path::Path;
    pub unsafe fn try_build(_: &Path, _: &crate::compile::BuildOpts) -> bool { false }
    pub(crate) fn stop() {}
    pub(crate) fn observe<P: AsRef<Path>>(p: P) -> P { p }
    pub(crate) fn is_file(p: &Path) -> bool { p.is_file() }
    pub(crate) fn sources(_: &zust_core::session::WorkspaceInputs) {}
    pub(crate) fn workspace(_: &Path, _: &[zust_core::session::CrateSpec]) {}
    pub(crate) fn finish(_: &Path) {}
}
pub mod json;
pub mod lock;
#[cfg(all(feature = "cli-allocator", target_os = "linux", target_env = "gnu"))]
pub mod allocator;
pub mod manifest;
pub mod metadata;
pub mod platform;
pub mod proc_macro_stub;
pub mod resolve;
pub mod semver;
pub mod test_runner;
pub mod toml;
