//! Standalone checks have no output directory. Bound the number of entries
//! in the user's cache, including when checking short-lived generated files.
//! The slot is only a hint. Session still validates every item's key.
use std::path::{Path, PathBuf};
use crate::stamp::{Vars, stable, stamp};
use zustc::key::KeyHasher;

/// Use the complete command key to start the witness. Only the slot
/// name is truncated. A collision still requires every input to match.
pub fn slot(args: &[String]) -> Option<(PathBuf, PathBuf, KeyHasher)> {
    let home = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".cache")))?;
    if !home.is_absolute() {
        return None;
    }
    let mut h = KeyHasher::new();
    // The OS gives an absolute directory. Hash its exact bytes without
    // breaking it into components or normalizing the command's paths.
    h.add(std::env::current_dir().ok()?.as_os_str());
    h.add(args);
    let slot = h.finish() as u8;
    let (cache, witness) = slot_paths(&home, slot)?;
    Some((cache, witness, h))
}

// Share the fixed-width file name and allocate each path only once.
fn slot_paths(home: &Path, slot: u8) -> Option<(PathBuf, PathBuf)> {
    let home = home.to_str()?;
    let home = home.strip_suffix('/').unwrap_or(home);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut file = *b"00.cache";
    file[0] = HEX[usize::from(slot >> 4)];
    file[1] = HEX[usize::from(slot & 15)];
    let name = std::str::from_utf8(&file).ok()?;
    let cache = PathBuf::from([home, "/zust/check/", name].concat());
    let witness = PathBuf::from([home, "/zust/check-stamps/", name].concat());
    Some((cache, witness))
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
    h.add("standalone-check-2");
    h.add(args);
    h.add(&std::env::current_dir().ok()?);
    h.add(&vars.digest);
    Some(h)
}

/// On a successful self-contained check, keep a witness for the exact
/// input and cache file in this slot. A stale, missing or corrupt witness
/// only costs a normal content check. Never trust a racy input stamp.
pub struct Witness {
    path: PathBuf,
    input: [i128; 6],
    context: KeyHasher,
    source_key: Option<zustc::key::Key>,
}

pub enum Probe {
    Fresh,
    Read(String),
}

impl Witness {
    pub fn start(mut context: KeyHasher, vars: &Vars, input: &Path, path: PathBuf) -> Option<Self> {
        if vars.disabled {
            return None;
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as i128;
        let input = stamp(input)?;
        // A stream or virtual file can produce different bytes without
        // changing its metadata. Leave empty files to the content check.
        if input[2] == 0 || input[5] & 0o170000 != 0o100000 || !stable(&input, now) {
            return None;
        }
        context.add("check-stamp-5");
        context.add(&vars.digest);
        context.add(&stamp(&std::env::current_exe().ok()?)?);
        Some(Self { path, input, context, source_key: None })
    }

    fn cache_context(&self, cache: &Path) -> Option<KeyHasher> {
        let mut h = self.context.clone();
        h.add(&stamp(cache)?);
        Some(h)
    }

    fn metadata(&self, mut ctx: KeyHasher, content: &[u8; 16]) -> [u8; 16] {
        ctx.add(&self.input);
        ctx.add(content);
        ctx.finish().to_le_bytes()
    }

    fn content(&self, mut ctx: KeyHasher) -> Option<[u8; 16]> {
        ctx.add(&self.source_key?);
        Some(ctx.finish().to_le_bytes())
    }

    fn read(&self) -> Option<([u8; 16], [u8; 16])> {
        use std::io::Read;
        let mut file = std::fs::File::open(&self.path).ok()?;
        let mut buf = [0; 32];
        file.read_exact(&mut buf).ok()?;
        if file.read(&mut [0]).ok()? != 0 { return None; }
        let [metadata, content] = buf.as_chunks::<16>().0 else { return None };
        Some((*metadata, *content))
    }

    /// Editors and generators can replace a file with identical bytes.
    /// A metadata miss can still reuse a self-contained check if the
    /// complete raw input, compiler, environment and cache all match.
    pub fn probe(&mut self, input: &Path, cache: &Path) -> Option<Probe> {
        let saved = self.cache_context(cache).zip(self.read());
        if let Some((ctx, (metadata, content))) = &saved
            && self.metadata(ctx.clone(), content) == *metadata
        {
            return Some(Probe::Fresh);
        }
        let source = std::fs::read_to_string(input).ok()?;
        self.source_key = Some(zustc::key::text_key(source.as_bytes()));
        if let Some((ctx, (_, content))) = saved
            && self.content(ctx) == Some(content)
            && stamp(input) == Some(self.input)
        {
            self.save(input, cache);
            return Some(Probe::Fresh);
        }
        Some(Probe::Read(source))
    }

    pub fn save(&self, input: &Path, cache: &Path) {
        if stamp(input) != Some(self.input) {
            return;
        }
        let (Some(ctx), Some(dir)) = (self.cache_context(cache), self.path.parent()) else { return };
        let Some(content) = self.content(ctx.clone()) else { return };
        let metadata = self.metadata(ctx, &content);
        let mut key = [0; 32];
        key[..16].copy_from_slice(&metadata);
        key[16..].copy_from_slice(&content);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_paths_match_the_existing_cache_layout() {
        for home in ["/", "/tmp/cache", "/tmp/cache/", "/tmp/測定"] {
            let home = Path::new(home);
            for slot in 0..=u8::MAX {
                let (cache, witness) = slot_paths(home, slot).unwrap();
                let name = format!("{slot:02x}.cache");
                assert_eq!(cache.as_os_str(), home.join("zust/check").join(&name).as_os_str());
                assert_eq!(witness.as_os_str(), home.join("zust/check-stamps").join(&name).as_os_str());
            }
        }
    }
}
