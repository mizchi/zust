//! A repeated native CLI build may bypass planning when its preceding
//! build reused all the workspace, worker and build-script stamps. Track
//! the files and absent paths that selected the plan as well as the
//! inputs and outputs of each of those stamps. Incomplete observations
//! (including a script that had to run) never publish a shortcut.
use crate::compile::BuildOpts;
use std::ffi::CStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use zust_core::key::{Key, KeyHasher, text_key};
use zust_core::session::{CrateSpec, WorkspaceInputs};

const FILE: &str = ".zago-build-inputs";
const FORMAT: &str = "zago-inputs-2";
type Stat = [u64; 7];
const WIDTH: usize = std::mem::size_of::<Stat>();

struct Inputs {
    out: PathBuf,
    key: Key,
    since: u128,
    paths: Vec<(PathBuf, Stat)>,
}

// Shared only by the CLI's single resolution, including its manifest
// reader threads. Library users never enable recording.
static INPUTS: OnceLock<Mutex<Option<Inputs>>> = OnceLock::new();

fn stat(path: &Path) -> Option<Stat> {
    match fs::metadata(path) {
        Ok(m) => Some([m.dev(), m.ino(), m.mode() as u64, m.len(), m.mtime() as u64, m.ctime() as u64,
            (m.mtime_nsec() as u64) << 32 | m.ctime_nsec() as u64]),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some([0; 7]),
        Err(_) => None,
    }
}

/// Use the record's already terminated path directly. This has the same
/// symlink, timestamp and missing-file semantics as stat() above.
fn recorded_stat(path: &CStr) -> Option<Stat> {
    let mut result = std::mem::MaybeUninit::<libc::stat64>::uninit();
    // SAFETY: path is terminated and result points to a writable stat64.
    if unsafe { libc::stat64(path.as_ptr(), result.as_mut_ptr()) } != 0 {
        return (std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOENT)).then_some([0; 7]);
    }
    // SAFETY: a successful stat64 initialized the metadata.
    let m = unsafe { result.assume_init() };
    Some([m.st_dev as u64, m.st_ino as u64, m.st_mode as u64, m.st_size as u64,
        m.st_mtime as u64, m.st_ctime as u64, (m.st_mtime_nsec as u64) << 32 | m.st_ctime_nsec as u64])
}

fn stable(s: Stat, since: u128) -> bool {
    let mt = s[4] as u128 * 1_000_000_000 + (s[6] >> 32) as u128;
    let ct = s[5] as u128 * 1_000_000_000 + (s[6] as u32) as u128;
    mt.max(ct) + if s[6] == 0 { 2_000_000_000 } else { 20_000_000 } < since
}

/// SAFETY: the CLI is still single-threaded. No thread may modify
/// the environment while it is borrowed here.
unsafe fn context(manifest: &Path, jobs: Option<usize>) -> Option<Key> {
    let mut h = KeyHasher::new();
    h.add(FORMAT);
    h.add(&manifest);
    h.add(&std::env::current_dir().ok()?);
    h.add(&stat(Path::new("/proc/self/exe"))?);
    h.add(&stat(&std::env::current_exe().ok()?)?);
    if jobs.is_none() {
        h.add(&std::thread::available_parallelism().ok()?.get());
    }
    for arg in std::env::args_os() {
        h.add(&arg);
    }
    // Preserve order as well as exact bytes, including duplicate keys.
    // Hash the original name=value strings together instead of
    // allocating two OS strings per environment entry.
    use std::ffi::c_char;
    unsafe extern "C" {
        static environ: *const *const c_char;
    }
    let mut env = Vec::new();
    // SAFETY: Linux's environ is a null-terminated array of C strings.
    // The startup contract keeps these valid until this loop returns.
    unsafe {
        let mut p = environ;
        while !p.is_null() && !(*p).is_null() {
            env.extend_from_slice(CStr::from_ptr(*p).to_bytes_with_nul());
            p = p.add(1);
        }
    }
    h.add(&text_key(&env));
    Some(h.finish())
}

fn matches(mut buf: &[u8], key: Key) -> Option<()> {
    let end = buf.len().checked_sub(16)?;
    if buf.get(..16)? != key.to_le_bytes() || end <= 16 || text_key(&buf[..end]).to_le_bytes() != buf[end..] {
        return None;
    }
    buf = &buf[16..end];
    while !buf.is_empty() {
        let len = u32::from_le_bytes(buf.get(..4)?.try_into().ok()?) as usize;
        let bytes = buf[4..].get(..=len)?;
        if bytes[len] != 0 {
            return None;
        }
        // SAFETY: the slice includes its terminating zero. from_ptr uses
        // the platform strlen, and the length check rejects earlier zeros.
        let path = unsafe { CStr::from_ptr(bytes.as_ptr().cast()) };
        if path.to_bytes().len() != len {
            return None;
        }
        buf = &buf[5 + len..];
        let expected = buf.get(..WIDTH)?;
        for (bytes, word) in expected.chunks_exact(8).zip(recorded_stat(path)?) {
            if bytes != word.to_le_bytes() {
                return None;
            }
        }
        buf = &buf[WIDTH..];
    }
    Some(())
}

/// Called once, before resolution, by the native CLI build command.
///
/// # Safety
/// Must run at process startup while no other thread can modify the environment.
pub unsafe fn try_build(manifest: &Path, opts: &BuildOpts) -> bool {
    if opts.no_cache || opts.verbose || opts.time || opts.release ||
        opts.target.is_some() || std::env::var_os("ZUST_STORE").is_some() ||
        std::env::var_os("ZUSTC_NO_STAMP").is_some() {
        return false;
    }
    let Some(dir) = manifest.parent() else { return false };
    let target = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from).unwrap_or_else(|| dir.join("target"));
    let Ok(out) = std::path::absolute(target.join("zust/debug")) else { return false };
    // No directory or lock creation for an invalid manifest or cold build.
    if !out.join(".zago-lock").is_file() {
        return false;
    }
    // SAFETY: guaranteed by the caller.
    let Some(key) = (unsafe { context(manifest, opts.jobs) }) else { return false };
    if let Ok(_lock) = crate::build_script::lock_file(&out.join(".zago-lock"))
        && let Ok(bytes) = fs::read(out.join(FILE))
    {
        if matches(&bytes, key).is_some() {
            return true;
        }
        // The next build will do work. Avoid also tracing an obsolete
        // plan and collect a new one on the next unchanged build.
        let _ = fs::remove_file(out.join(FILE));
        return false;
    }
    let since = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let _ = INPUTS.set(Mutex::new(Some(Inputs { out, key, since, paths: vec![] })));
    false
}

pub(crate) fn recording() -> bool {
    INPUTS.get().is_some_and(|state| state.lock().unwrap().is_some())
}

pub(crate) fn stop() {
    if let Some(state) = INPUTS.get() {
        *state.lock().unwrap() = None;
    }
}

/// Observe a path before inspecting it, including failed lookups.
pub(crate) fn observe<P: AsRef<Path>>(path: P) -> P {
    if let Some(state) = INPUTS.get() {
        let mut state = state.lock().unwrap();
        if let Some(active) = state.as_mut() {
            match stat(path.as_ref()) {
                Some(s) if stable(s, active.since) => active.paths.push((path.as_ref().to_owned(), s)),
                _ => *state = None,
            }
        }
    }
    path
}

pub(crate) fn is_file(path: &Path) -> bool {
    observe(path).is_file()
}

pub(crate) fn sources(inputs: &WorkspaceInputs) {
    if INPUTS.get().is_some() {
        for p in &inputs.files {
            observe(p);
        }
    }
}

pub(crate) fn workspace(dir: &Path, crates: &[CrateSpec]) {
    if !recording() {
        return;
    }
    observe(dir.join("zust-ws.stamp"));
    let Some(inputs) = WorkspaceInputs::from_workspace(dir) else { return stop() };
    let changing = WorkspaceInputs::changing_files(crates);
    for path in inputs.files {
        if changing(&path) {
            observe(path);
        }
    }
    for c in crates {
        observe(dir.join(format!("{}.fp", c.name)));
        observe(dir.join(format!("{}.o", c.name)));
        if !c.lib {
            let name = c.exe.as_deref().unwrap_or(&c.name);
            observe(dir.join(name));
            observe(dir.join(format!("{name}.linked")));
        }
    }
}

/// Called under the same profile lock as a build and binary publication.
pub(crate) fn finish(out: &Path) {
    let Some(input) = INPUTS.get().and_then(|s| s.lock().unwrap().take()) else { return };
    if out != input.out || input.paths.is_empty() {
        return;
    }
    let mut paths = input.paths;
    // Deduplicate identical observations by their exact filesystem
    // spelling. Path::cmp would split shared prefixes into components
    // for every comparison, and could merge two different spellings.
    paths.sort_unstable_by(|(a, sa), (b, sb)| a.as_os_str().cmp(b.as_os_str()).then_with(|| sa.cmp(sb)));
    paths.dedup_by(|(a, sa), (b, sb)| a.as_os_str() == b.as_os_str() && sa == sb);
    // Look at local work before registry inputs so edits miss early.
    let registry = crate::lock::cargo_home().join("registry");
    paths.sort_by_key(|(path, _)| path.starts_with(&registry));
    let mut bytes = input.key.to_le_bytes().to_vec();
    for (p, s) in paths {
        if stat(&p) != Some(s) {
            return;
        }
        let path = p.as_os_str().as_bytes();
        bytes.extend_from_slice(&(path.len() as u32).to_le_bytes());
        bytes.extend_from_slice(path);
        bytes.push(0);
        for word in s {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
    }
    bytes.extend_from_slice(&text_key(&bytes).to_le_bytes());
    let to = out.join(FILE);
    let tmp = to.with_extension(format!("{}.tmp", std::process::id()));
    let _ = zust_core::fsw::replace(&tmp, &to, bytes);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_stamps_keep_distinct_path_spellings() {
        let mut inputs = WorkspaceInputs::default();
        let paths = ["dir/file", "dir/./file", "dir/file", "dir/file/", "dir//file"];
        inputs.files.extend(paths.map(PathBuf::from));
        assert!(inputs.normalize());
        let stored = inputs.files.iter().map(|p| p.to_str().unwrap()).collect::<Vec<_>>();
        assert_eq!(stored, ["dir/./file", "dir//file", "dir/file", "dir/file/"]);
        inputs.env = vec![("FEATURE".into(), Some("a".into())), ("FEATURE".into(), None)];
        assert!(!inputs.normalize());
    }

    #[test]
    fn recorded_metadata_matches_std() {
        let exe = std::env::current_exe().unwrap();
        for path in [exe.clone(), exe.with_file_name("missing-zago-input"), PathBuf::from("/proc/self/exe"), PathBuf::from("/")] {
            let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
            assert_eq!(recorded_stat(&name), stat(&path));
        }
    }

    #[test]
    fn malformed_path_is_a_cache_miss() {
        fn record(len: u32, path: &[u8]) -> Vec<u8> {
            let mut bytes = 0u128.to_le_bytes().to_vec();
            bytes.extend_from_slice(&len.to_le_bytes());
            bytes.extend_from_slice(path);
            bytes.extend_from_slice(&[0; WIDTH]);
            bytes.extend_from_slice(&text_key(&bytes).to_le_bytes());
            bytes
        }
        assert!(matches(&record(4, b"test!"), 0).is_none());
        assert!(matches(&record(4, b"t\0st\0"), 0).is_none());
        assert!(matches(&record(u32::MAX, b"test\0"), 0).is_none());
    }
}
