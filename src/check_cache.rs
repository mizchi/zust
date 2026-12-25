//! Standalone checks have no output directory. Bound the number of entries
//! in the user's cache, including when checking short-lived generated files.
//! The slot is only a hint. Session still validates every item's key.
use std::path::PathBuf;
use zustc::key::KeyHasher;

pub fn path(args: &[String]) -> Option<PathBuf> {
    let home = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".cache")))?;
    if !home.is_absolute() || home.to_str().is_none() {
        return None;
    }
    let dir = home.join("zust/check");
    std::fs::create_dir_all(&dir).ok()?;
    let mut h = KeyHasher::new();
    h.add(&std::env::current_dir().ok()?);
    h.add(args);
    Some(dir.join(format!("{:02x}.cache", h.finish() as u8)))
}

/// The loader has already validated cfg syntax and expanded the source.
/// Keep the shortcut local to checks with no other files or module probes.
pub fn fingerprint(args: &[String], src: &str, map: &zustc::srcmap::SrcMap) -> Option<zustc::key::Key> {
    if map.inputs.len() != 1 || map.volatile || !map.probes.is_empty() || !map.included.is_empty()
        || map.cfg_err.is_some() || std::env::var_os("ZUSTC_NO_STAMP").is_some()
    {
        return None;
    }
    let mut h = KeyHasher::new();
    h.add("standalone-check-1");
    h.add(args);
    h.add(&std::env::current_dir().ok()?);
    let mut vars: Vec<_> = std::env::vars_os().filter(|(name, _)| {
        let n = name.as_encoded_bytes();
        n == b"PATH" || n == b"RUSTC" || n.starts_with(b"ZUSTC_") || n.starts_with(b"ACG_") || n.starts_with(b"MINCLIF_")
    }).collect();
    vars.sort();
    h.add(&vars);
    h.add(&map.externs);
    h.add(&zustc::key::text_key(src.as_bytes()));
    Some(h.finish())
}
