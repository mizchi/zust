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
