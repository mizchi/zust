//! A no-op build that reads no source: `<output>.stamp` keeps the stat stamps (device, inode, size, mtime, ctime,
//! mode) of every file the last successful build read, of the places `mod x;` looked (present or not), of the zustc
//! binary and of the output. When the command line, the environment that steers zustc and every one of those stamps
//! are as kept, the output is fresh and nothing else is read (the way blaze's file watcher skips a file whose stamp
//! did not move, crates/blaze-vfs/src/watch.rs).
//!
//! - Racy stamps (git's rule, by the file system's clock as blaze-vfs's `window_ns`): a stamp taken within the
//!   window of its file's change could be left by a second write in the same clock tick. A build that read such a
//!   file keeps no stamp file, so the next build does the whole work and keeps one then.
//! - A crate whose result depends on more than its files (`include!`, `env!`) keeps none.
//! - The stamp file goes before a build that does the work and comes back only after it succeeded, so a failed or
//!   interrupted build never leaves a stale one.

use std::fmt::Write;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const HEAD: &str = "zustc-stamp 1";
/// whole-second stamps (a coarse clock): 2 s, else twice the slowest kernel tick
const COARSE_NS: i128 = 2_000_000_000;
const FINE_NS: i128 = 20_000_000;

/// (dev, ino, size, mtime ns, ctime ns, mode), or None when the path does not exist
pub(super) fn stamp(p: &Path) -> Option<[i128; 6]> {
    let m = std::fs::metadata(p).ok()?;
    Some([
        m.dev() as i128,
        m.ino() as i128,
        m.size() as i128,
        m.mtime() as i128 * 1_000_000_000 + m.mtime_nsec() as i128,
        m.ctime() as i128 * 1_000_000_000 + m.ctime_nsec() as i128,
        m.mode() as i128,
    ])
}

/// Do not reuse an input that could still change in the same clock tick.
pub(super) fn stable(st: &[i128; 6], now: i128) -> bool {
    let window = if st[3] % 1_000_000_000 == 0 && st[4] % 1_000_000_000 == 0 { COARSE_NS } else { FINE_NS };
    now - st[3].max(st[4]) >= window
}

fn write_stamp(out: &mut String, stamp: Option<[i128; 6]>) {
    match stamp {
        Some([dev, ino, size, mtime, ctime, mode]) => write!(out, "{dev} {ino} {size} {mtime} {ctime} {mode}").unwrap(),
        None => out.push('-'),
    }
}

/// Only copy variables the compiler reads. In particular, do not allocate
/// a name and a value for each unrelated variable just to filter them out.
/// Snapshot only the information used by the command. No pointer into
/// the environment escapes startup, even for a long PATH.
pub(super) struct Vars {
    pub digest: zustc::key::Key,
    pub build_context: zustc::key::Key,
    pub disabled: bool,
    pub backend: bool,
}

/// # Safety
/// Called once at CLI startup, before any other threads or environment
/// mutations. Never retain pointers into the process environment.
pub(super) unsafe fn startup_vars() -> Vars {
    let relevant = |n: &[u8]| {
        n == b"PATH" || n == b"RUSTC" || n.starts_with(b"ZUSTC_") || n.starts_with(b"ACG_") || n.starts_with(b"MINCLIF_")
    };
    #[cfg(target_os = "linux")]
    let mut vars = {
        use std::ffi::{CStr, OsStr, c_char};
        use std::os::unix::ffi::OsStrExt;
        unsafe extern "C" {
            static environ: *const *const c_char;
        }
        let mut vars = Vec::new();
        // SAFETY: environ is a null-terminated list of C strings. By
        // the caller's contract it cannot change during this traversal.
        unsafe {
            let mut entries = environ;
            while !entries.is_null() && !(*entries).is_null() {
                // Test the key before scanning the value. In particular,
                // ignore long unrelated variables without calling strlen.
                let entry = *entries;
                entries = entries.add(1);
                // A nonzero first byte guarantees at least one more
                // byte in this C string, possibly the terminating NUL.
                let second = match *entry as u8 {
                    b'P' => b'A', b'R' | b'Z' => b'U', b'A' => b'C', b'M' => b'I',
                    _ => continue,
                };
                if *entry.add(1) as u8 != second {
                    continue;
                }
                let bytes = CStr::from_ptr(entry).to_bytes();
                if let Some(i) = bytes.iter().position(|b| *b == b'=') && relevant(&bytes[..i]) {
                    vars.push((OsStr::from_bytes(&bytes[..i]), OsStr::from_bytes(&bytes[i + 1..])));
                }
            }
        }
        vars
    };
    #[cfg(not(target_os = "linux"))]
    let owned: Vec<_> = std::env::vars_os().filter(|(name, _)| relevant(name.as_encoded_bytes())).collect();
    #[cfg(not(target_os = "linux"))]
    let mut vars: Vec<_> = owned.iter().map(|(k, v)| (k.as_os_str(), v.as_os_str())).collect();
    vars.sort_unstable();
    let digest = digest_vars(&vars);
    let backend = !cfg!(unix) || vars.iter().any(|(k, _)| *k == "ZUSTC_BACKEND");
    let disabled = if cfg!(unix) {
        vars.iter().any(|(k, _)| *k == "ZUSTC_NO_STAMP")
    } else {
        std::env::var_os("ZUSTC_NO_STAMP").is_some()
    };
    // Forcing a stamp miss changes freshness only. Keep the compiler
    // and environment identity of a newly written object unchanged.
    let build_context = if disabled {
        vars.retain(|(k, _)| *k != "ZUSTC_NO_STAMP");
        digest_vars(&vars)
    } else {
        digest
    };
    Vars { digest, build_context, disabled, backend }
}

/// Preserve the name and the length of each value. PATH can be several
/// KiB on a developer machine. Use the bulk byte hasher for long values.
fn digest_vars(vars: &[(&std::ffi::OsStr, &std::ffi::OsStr)]) -> zustc::key::Key {
    let mut key = zustc::key::KeyHasher::new();
    key.add(&vars.len());
    for (name, value) in vars {
        key.add(name);
        let bytes = value.as_encoded_bytes();
        key.add(&bytes.len());
        if bytes.len() >= 128 {
            key.add(&zustc::key::text_key(bytes));
        } else {
            key.add(value);
        }
    }
    key.finish()
}

/// what else decides the output: the command line, the working directory, the environment zustc reads, the binary
pub fn key(args: &[String], vars: zustc::key::Key) -> String {
    // Hash the exact bytes with field boundaries, even for non-UTF-8
    // paths or values. --time only reports.
    let mut key = zustc::key::KeyHasher::new();
    key.add("standalone-build-4");
    for arg in args.iter().filter(|a| *a != "--time") {
        key.add(arg);
    }
    key.add(&std::env::current_dir().ok().map(PathBuf::into_os_string));
    key.add(&vars);
    key.add(&std::env::current_exe().ok().as_deref().and_then(stamp));
    format!("{:032x}", key.finish())
}

/// is the output as the stamp file says (nothing it names moved)?
pub fn fresh(file: &Path, key: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(file) else { return false };
    let mut lines = text.lines();
    if lines.next() != Some(HEAD) || lines.next() != Some(key) {
        return false;
    }
    let mut expected = String::with_capacity(128);
    let mut any = false;
    for l in lines {
        let Some((st, p)) = l.split_once('\t') else { return false };
        expected.clear();
        write_stamp(&mut expected, stamp(Path::new(p)));
        if expected != st {
            return false;
        }
        any = true;
    }
    any
}

/// keep the stamps after a successful build (none when one of them is racy or the paths can't be written)
pub fn save(file: &Path, key: &str, inputs: &[PathBuf], probes: &[PathBuf], output: &Path) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as i128)
        .unwrap_or(0);
    let mut out = format!("{HEAD}\n{key}\n");
    // (the output is this build's own: only the inputs can be racy)
    let n_in = inputs.len() + probes.len();
    for (i, p) in inputs.iter().chain(probes).map(|p| p.as_path()).chain([output]).enumerate() {
        let s = p.to_str().unwrap_or("\n");
        if s.contains('\n') || s.contains('\t') {
            return;
        }
        let st = stamp(p);
        if let Some(a) = st.filter(|_| i < n_in) {
            if !stable(&a, now) {
                return;
            }
        }
        write_stamp(&mut out, st);
        out.push('\t');
        out.push_str(s);
        out.push('\n');
    }
    // (a tmp name of this process's own: another zustc saving the same stamp must not write into the file we rename)
    let tmp = file.with_extension(format!("stamp.{}.tmp", std::process::id()));
    if std::fs::write(&tmp, out).is_err() || std::fs::rename(&tmp, file).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}
