//! The store of per-crate outputs shared by projects (`ZUST_STORE`; docs/reports/2026-12-06-02-shared-store-design.md)
//!
//! A workspace build (`build_workspace`, zago) puts the outputs of a crate whose sources do not change (a registry
//! package: `CrateSpec::shared`) under the crate's fingerprint, which names nothing of the project, and a build of
//! another project, or of a new target directory, that needs the same crate takes them from here in place of
//! expanding and compiling it.
//!
//! - The key is the crate's fingerprint (`.fp`): the compiler, the settings, the crate's text, its environment, and
//!   its dependencies' interfaces. add_crate_cfg leaves the paths of the project out of it.
//! - An entry is a directory `v1/<k[..2]>/<key>/` with the crate's object (`o`) and its expansion (`prep`), which the
//!   crates that use it need, and `sums`: each file's size and hash. It is written under a temporary name and
//!   renamed, so a reader sees a whole entry or none.
//! - A file whose hash does not match makes the entry a miss, and the entry is removed.
//! - Files are copied out, never linked: a build rewrites its outputs in place.
//! - The directories are made `0700`. The store holds code that builds link and run: it is the user's own.
//! - `sums`'s modification time is the entry's last use; `gc` removes the least recently used entries until the store
//!   fits its budget (`ZUST_STORE_MAX`, 2 GiB by default), and runs after a build that added entries.

use crate::key::KeyHasher;
use std::path::{Path, PathBuf};

/// The files of an entry, as the extensions of the crate's files in the build's directory
const FILES: [&str; 2] = ["o", "prep"];

/// The default budget: 2 GiB
pub const DEFAULT_MAX: u64 = 2 << 30;

#[derive(Clone, Debug, PartialEq)]
pub struct Store {
    pub dir: PathBuf,
    /// the budget in bytes
    pub max: u64,
}

/// What `gc` and `stats` found
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    pub entries: usize,
    pub bytes: u64,
    /// (gc) the entries removed and their bytes
    pub removed: usize,
    pub freed: u64,
}

/// `512`, `64K`, `100M`, `2G`
pub fn parse_size(s: &str) -> Option<u64> {
    let s = s.trim();
    let (n, k) = match s.char_indices().last()? {
        (i, 'k' | 'K') => (&s[..i], 1u64 << 10),
        (i, 'm' | 'M') => (&s[..i], 1 << 20),
        (i, 'g' | 'G') => (&s[..i], 1 << 30),
        _ => (s, 1),
    };
    n.trim().parse::<u64>().ok()?.checked_mul(k)
}

/// A key of the store from its parts (32 hex digits)
pub fn key_of(parts: &[&str]) -> String {
    let mut h = KeyHasher::new();
    for p in parts {
        h.add(*p);
    }
    format!("{:032x}", h.finish())
}

fn hash_hex(b: &[u8]) -> String {
    let mut h = KeyHasher::new();
    h.add(b);
    format!("{:032x}", h.finish())
}

fn now_ns() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
}

fn mkdir_private(d: &Path) -> std::io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(d)
}

impl Store {
    /// The store the environment asks for: `ZUST_STORE=DIR`, or `ZUST_STORE=1` for `$XDG_CACHE_HOME/zust/store`
    /// (`~/.cache/zust/store`). Unset, empty or `0`: none. `ZUST_STORE_MAX` is the budget (`512M`, `4G`)
    pub fn from_env() -> Option<Store> {
        let v = std::env::var_os("ZUST_STORE")?;
        if v.is_empty() || v == "0" {
            return None;
        }
        let dir = if v == "1" {
            let base = std::env::var_os("XDG_CACHE_HOME")
                .filter(|x| !x.is_empty())
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").filter(|x| !x.is_empty()).map(|h| PathBuf::from(h).join(".cache")))?;
            base.join("zust").join("store")
        } else {
            PathBuf::from(v)
        };
        let max = std::env::var("ZUST_STORE_MAX").ok().and_then(|s| parse_size(&s)).unwrap_or(DEFAULT_MAX);
        Some(Store { dir, max })
    }

    fn entry(&self, key: &str) -> PathBuf {
        self.dir.join("v1").join(&key[..2.min(key.len())]).join(key)
    }

    /// Whether the store has an entry for key
    pub fn has(&self, key: &str) -> bool {
        self.entry(key).join("sums").is_file()
    }

    /// Discard an entry whose inputs no longer match. Concurrent readers can treat it as a cache miss.
    pub fn discard(&self, key: &str) {
        if key.len() == 32 && key.bytes().all(|c| c.is_ascii_hexdigit()) {
            let _ = std::fs::remove_dir_all(self.entry(key));
        }
    }

    /// Writes the entry's files as `out_dir/<name>.<ext>` (`o`, and `prep` if it has one). False when there is
    /// none, or a file of it does not match its hash (the entry is then removed); nothing is written then
    pub fn restore(&self, key: &str, out_dir: &Path, name: &str) -> bool {
        let paths: Vec<PathBuf> = FILES.iter().map(|f| out_dir.join(format!("{name}.{f}"))).collect();
        self.restore_files(key, &[("o", &paths[0], true), ("prep", &paths[1], false)])
    }

    /// Puts `out_dir/<name>.o` (and `.prep`, if there is one) under key, if it has no entry yet. True when it added
    /// one
    pub fn put(&self, key: &str, out_dir: &Path, name: &str) -> bool {
        let paths: Vec<PathBuf> = FILES.iter().map(|f| out_dir.join(format!("{name}.{f}"))).collect();
        self.put_files(key, &[("o", &paths[0], true), ("prep", &paths[1], false)])
    }

    /// Writes the entry's files to their paths: (label, path, required). False when there is no entry, it lacks a
    /// required file, or a file of it does not match its hash (the entry is then removed); nothing is written then.
    /// A label is a short name of letters (the file's name in the entry)
    pub fn restore_files(&self, key: &str, files: &[(&str, &Path, bool)]) -> bool {
        if key.len() < 3 {
            return false;
        }
        let e = self.entry(key);
        let Ok(sums) = std::fs::read_to_string(e.join("sums")) else { return false };
        let mut got: Vec<(&Path, Vec<u8>)> = vec![];
        let mut bad = false;
        for &(label, path, required) in files {
            let line = sums.lines().find(|l| l.split(' ').next() == Some(label));
            let Some(line) = line else {
                bad |= required;
                continue;
            };
            let mut it = line.split(' ').skip(1);
            let (Some(n), Some(h)) = (it.next(), it.next()) else {
                bad = true;
                break;
            };
            match std::fs::read(e.join(label)).ok().filter(|b| n.parse::<usize>().is_ok_and(|n| n == b.len()) && hash_hex(b) == h) {
                Some(b) => got.push((path, b)),
                None => {
                    bad = true;
                    break;
                }
            }
        }
        if bad {
            let _ = std::fs::remove_dir_all(&e);
            return false;
        }
        for (p, b) in &got {
            let mut tmp = p.as_os_str().to_owned();
            tmp.push(".store-tmp");
            let tmp = PathBuf::from(tmp);
            if std::fs::write(&tmp, b).and_then(|()| std::fs::rename(&tmp, p)).is_err() {
                let _ = std::fs::remove_file(&tmp);
                return false;
            }
        }
        // (its last use, for gc)
        if let Ok(f) = std::fs::File::options().append(true).open(e.join("sums")) {
            let _ = f.set_modified(std::time::SystemTime::now());
        }
        true
    }

    /// Puts files under key, if it has no entry yet: (label, path, required). True when it added one (not when a
    /// required file cannot be read)
    pub fn put_files(&self, key: &str, files: &[(&str, &Path, bool)]) -> bool {
        if key.len() < 3 || self.has(key) || files.iter().any(|(l, _, _)| l.is_empty() || !l.bytes().all(|c| c.is_ascii_alphanumeric()) || *l == "sums") {
            return false;
        }
        let tmp = self.dir.join("v1").join("tmp").join(format!("{key}.{}.{}", std::process::id(), now_ns()));
        let res = (|| -> std::io::Result<bool> {
            mkdir_private(&tmp)?;
            let mut sums = String::new();
            for &(label, path, required) in files {
                let Ok(b) = std::fs::read(path) else {
                    if required {
                        return Ok(false);
                    }
                    continue;
                };
                std::fs::write(tmp.join(label), &b)?;
                sums.push_str(&format!("{label} {} {}\n", b.len(), hash_hex(&b)));
            }
            std::fs::write(tmp.join("sums"), sums)?;
            let e = self.entry(key);
            mkdir_private(e.parent().unwrap())?;
            // (another build may have put it meanwhile: then that one stays)
            Ok(std::fs::rename(&tmp, &e).is_ok())
        })();
        let _ = std::fs::remove_dir_all(&tmp);
        res.unwrap_or(false)
    }

    /// The entries (path, bytes, last use), oldest first
    fn entries(&self) -> Vec<(PathBuf, u64, std::time::SystemTime)> {
        let mut v = vec![];
        let Ok(rd) = std::fs::read_dir(self.dir.join("v1")) else { return v };
        for d in rd.flatten() {
            if d.file_name() == "tmp" || !d.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let Ok(rd) = std::fs::read_dir(d.path()) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                let used = std::fs::metadata(p.join("sums")).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
                let bytes = std::fs::read_dir(&p).map(|rd| rd.flatten().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum()).unwrap_or(0);
                v.push((p, bytes, used));
            }
        }
        v.sort_by_key(|x| x.2);
        v
    }

    pub fn stats(&self) -> Usage {
        let es = self.entries();
        Usage { entries: es.len(), bytes: es.iter().map(|e| e.1).sum(), ..Default::default() }
    }

    /// Removes the least recently used entries until the store holds at most max bytes, and what an interrupted put
    /// left (temporary directories older than an hour)
    pub fn gc(&self, max: u64) -> Usage {
        if let Ok(rd) = std::fs::read_dir(self.dir.join("v1").join("tmp")) {
            for t in rd.flatten() {
                let old = t.metadata().and_then(|m| m.modified()).ok().and_then(|m| m.elapsed().ok()).is_some_and(|d| d.as_secs() > 3600);
                if old {
                    let _ = std::fs::remove_dir_all(t.path());
                }
            }
        }
        let es = self.entries();
        let mut u = Usage { entries: es.len(), bytes: es.iter().map(|e| e.1).sum(), ..Default::default() };
        for (p, n, _) in es {
            if u.bytes <= max {
                break;
            }
            if std::fs::remove_dir_all(&p).is_ok() {
                u.bytes -= n;
                u.entries -= 1;
                u.removed += 1;
                u.freed += n;
            }
        }
        u
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("zust-store-{name}-{}-{}", std::process::id(), now_ns()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn put_restore_verify_gc() {
        let root = scratch("t");
        let s = Store { dir: root.join("store"), max: DEFAULT_MAX };
        let a = root.join("a");
        let b = root.join("b");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        // (no object: nothing put)
        assert!(!s.put("abcdef", &a, "c"));
        std::fs::write(a.join("c.o"), b"object").unwrap();
        std::fs::write(a.join("c.prep"), b"key\nexpansion").unwrap();
        assert!(s.put("abcdef", &a, "c"));
        assert!(!s.put("abcdef", &a, "c"), "a second put of the same key adds nothing");
        assert!(s.restore("abcdef", &b, "c"));
        assert_eq!(std::fs::read(b.join("c.o")).unwrap(), b"object");
        assert_eq!(std::fs::read(b.join("c.prep")).unwrap(), b"key\nexpansion");
        assert!(!s.restore("abcdeg", &b, "c"));
        // (a file changed in the store: a miss, and the entry goes)
        std::fs::write(s.entry("abcdef").join("o"), b"tampered").unwrap();
        std::fs::remove_file(b.join("c.o")).unwrap();
        assert!(!s.restore("abcdef", &b, "c"));
        assert!(!b.join("c.o").exists());
        assert!(!s.has("abcdef"));
        // (gc: the oldest go first)
        assert!(s.put("aaa111", &a, "c"));
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(s.put("bbb222", &a, "c"));
        let per = s.stats().bytes / 2;
        let u = s.gc(per);
        assert_eq!((u.removed, u.entries), (1, 1));
        assert!(!s.has("aaa111") && s.has("bbb222"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(s.dir.join("v1")).unwrap().permissions().mode() & 0o777, 0o700);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sizes() {
        assert_eq!(parse_size("512"), Some(512));
        assert_eq!(parse_size("64K"), Some(64 << 10));
        assert_eq!(parse_size("2G"), Some(2 << 30));
        assert_eq!(parse_size("x"), None);
    }
}
