//! Standalone checks have no output directory. Bound the number of entries
//! in the user's cache, including when checking short-lived generated files.
//! The slot is only a hint. Session still validates every item's key.
use std::path::{Path, PathBuf};
use crate::stamp::{Vars, stable, stamp};
use zustc::key::KeyHasher;

/// Use the complete command key to start the witness. Only the slot
/// name is truncated. A collision still requires every input to match.
pub fn slot(args: &[String]) -> Option<(PathBuf, KeyHasher)> {
    let home = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".cache")))?;
    if !home.is_absolute() || home.to_str().is_none() {
        return None;
    }
    let dir = home.join("zust/check");
    let mut h = KeyHasher::new();
    h.add(&std::env::current_dir().ok()?);
    h.add(args);
    Some((dir.join(format!("{:02x}.cache", h.finish() as u8)), h))
}

/// The loader has already validated cfg syntax and expanded the source.
/// Keep the shortcut local to checks with no other files or module probes.
pub fn fingerprint(args: &[String], vars: &Vars, src: &str, map: &zustc::srcmap::SrcMap) -> Option<zustc::key::Key> {
    if map.inputs.len() != 1 || map.volatile || !map.probes.is_empty() || !map.included.is_empty()
        || map.cfg_err.is_some() || std::env::var_os("ZUSTC_NO_STAMP").is_some()
    {
        return None;
    }
    let mut h = context(args, vars)?;
    h.add(&map.externs);
    h.add(&zustc::key::text_key(src.as_bytes()));
    Some(h.finish())
}

fn context(args: &[String], vars: &Vars) -> Option<KeyHasher> {
    let mut h = KeyHasher::new();
    h.add("standalone-check-1");
    h.add(args);
    h.add(&std::env::current_dir().ok()?);
    h.add(vars);
    Some(h)
}

/// On a successful self-contained check, keep a witness for the exact
/// input and cache file in this slot. A stale, missing or corrupt witness
/// only costs a normal content check. Never trust a racy input stamp.
pub struct Witness {
    path: PathBuf,
    input: [i128; 6],
    context: KeyHasher,
}

impl Witness {
    pub fn start(mut context: KeyHasher, vars: &Vars, input: &Path, cache: &Path) -> Option<Self> {
        if crate::stamp::disabled(vars) {
            return None;
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as i128;
        let input = stamp(input)?;
        // A stream or virtual file can produce different bytes without
        // changing its metadata. Leave empty files to the content check.
        if input[2] == 0 || input[5] & 0o170000 != 0o100000 || !stable(&input, now) {
            return None;
        }
        let path = cache.parent()?.with_file_name("check-stamps").join(cache.file_name()?);
        context.add("check-stamp-2");
        context.add(vars);
        context.add(&input);
        context.add(&stamp(&std::env::current_exe().ok()?)?);
        Some(Self { path, input, context })
    }

    fn digest(&self, cache: &Path) -> Option<[u8; 16]> {
        let mut h = self.context.clone();
        h.add(&stamp(cache)?);
        Some(h.finish().to_le_bytes())
    }

    pub fn fresh(&self, cache: &Path) -> bool {
        self.digest(cache).is_some_and(|key| std::fs::read(&self.path).is_ok_and(|v| v == key))
    }

    pub fn save(&self, input: &Path, cache: &Path) {
        if stamp(input) != Some(self.input) {
            return;
        }
        let (Some(key), Some(dir)) = (self.digest(cache), self.path.parent()) else { return };
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
        let tmp = self.path.with_extension(format!("{}.tmp", std::process::id()));
        use std::io::Write;
        let Ok(mut file) = std::fs::File::create_new(&tmp) else { return };
        if file.write_all(&key).is_err() || std::fs::rename(&tmp, &self.path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}
