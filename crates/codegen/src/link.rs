//! Linking.
//!
//! Going through the `cc` driver starts 3 levels of processes every time: gcc driver → collect2 → ld.
//! Only the first time, `cc -###` is used to get the ld command line the driver builds, which is
//! saved to `<out>.link`, and after that the linker (wild / ld.lld / ld) is exec'd directly.
//! (In a 1000-fn example, cc+lld 21ms → wild directly 5ms)

use std::path::{Path, PathBuf};
use std::process::Command;

pub fn which(name: &str) -> Option<PathBuf> {
    if Path::new(name).is_absolute() {
        return Some(name.into());
    }
    let p = std::env::var_os("PATH")?;
    find_in_path(&p, name)
}

#[cfg(unix)]
fn find_in_path(path: &std::ffi::OsStr, name: &str) -> Option<PathBuf> {
    find_in_dirs(path, name, |_| true)
}

#[cfg(unix)]
fn find_in_dirs(path: &std::ffi::OsStr, name: &str, include: impl Fn(&[u8]) -> bool) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    // Unix PATH entries are unquoted byte strings. Borrow each directory
    // and reuse the candidate buffer when probing a long search path.
    let mut candidate = PathBuf::new();
    for dir in path.as_bytes().split(|&b| b == b':') {
        if !include(dir) {
            continue;
        }
        candidate.clear();
        candidate.push(std::ffi::OsStr::from_bytes(dir));
        candidate.push(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(not(unix))]
fn find_in_path(path: &std::ffi::OsStr, name: &str) -> Option<PathBuf> {
    std::env::split_paths(path).map(|d| d.join(name)).find(|p| p.is_file())
}

#[cfg(target_os = "linux")]
fn wsl_drive(dir: &[u8]) -> bool {
    matches!(dir.strip_prefix(b"/mnt/"), Some([drive] | [drive, b'/', ..]) if drive.is_ascii_alphabetic())
}

/// The linker executable to use. The default is wild > mold > rustup's rust-lld > ld.lld > ld.
pub fn pick(requested: Option<&str>) -> Result<PathBuf, String> {
    // WSL appends the Windows PATH. Probing two absent tools on every
    // mounted drive directory can cost more than the entire build. Try
    // Linux paths and rustup's bundled linker first. Keep the complete
    // search below for explicit requests and when rustup is absent.
    #[cfg(target_os = "linux")]
    if requested.is_none() && std::env::var_os("WSL_DISTRO_NAME").is_some() {
        if let Some(path) = std::env::var_os("PATH") {
            let native = ["wild", "mold"].iter()
                .find_map(|name| find_in_dirs(&path, name, |dir| !wsl_drive(dir)));
            if let Some(found) = native.or_else(rust_lld) {
                return Ok(found);
            }
        }
    }
    let cands: &[&str] = match &requested {
        Some("lld") => &["rust-lld", "ld.lld"],
        Some("bfd") => &["ld.bfd", "ld"],
        Some(l) => std::slice::from_ref(l),
        None => &["wild", "mold", "rust-lld", "ld.lld", "ld"],
    };
    cands
        .iter()
        .find_map(|&c| if c == "rust-lld" { rust_lld() } else { which(c) })
        .ok_or_else(|| format!("linker not found: {cands:?}"))
}

/// rustup's lld for the host (`<toolchain>/lib/rustlib/<host>/bin/rust-lld`), of the default toolchain (settings.toml)
/// or else of any toolchain: it is linked statically, where a system's ld.lld loads libLLVM.so, which takes as long as
/// linking a small program does (10 ms of the 20 an edit build's link took)
fn rust_lld() -> Option<PathBuf> {
    if std::env::consts::OS != "linux" {
        return None;
    }
    let home = match std::env::var_os("RUSTUP_HOME") {
        Some(h) => PathBuf::from(h),
        None => Path::new(&std::env::var_os("HOME")?).join(".rustup"),
    };
    let host = format!("{}-unknown-linux-gnu", std::env::consts::ARCH);
    let at = |toolchain: &str| -> Option<PathBuf> {
        let p = home.join("toolchains").join(toolchain).join("lib").join("rustlib").join(&host).join("bin").join("rust-lld");
        if p.is_file() { Some(p) } else { None }
    };
    let settings = std::fs::read_to_string(home.join("settings.toml")).unwrap_or_default();
    for line in settings.lines() {
        if let Some(v) = line.trim().strip_prefix("default_toolchain") {
            let v = v.trim().trim_start_matches('=').trim().trim_matches('"');
            if !v.is_empty() {
                if let Some(p) = at(v).or_else(|| at(&format!("{v}-{host}"))) {
                    return Some(p);
                }
            }
        }
    }
    let mut names: Vec<String> = std::fs::read_dir(home.join("toolchains")).ok()?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .collect();
    names.sort();
    names.iter().find_map(|n| at(n))
}

// (libm is needed only when floating-point fns are used: with --as-needed it is not linked if unused)
const DRIVER_FLAGS: &[&str] = &["-no-pie", "-s", "-Wl,--gc-sections", "-Wl,--build-id=none", "-Wl,--as-needed", "-lm"];

/// Extracts collect2's arguments from the output of `cc -###` and returns them with the plugin-related ones removed.
fn driver_args(objs: &[&Path], out: &Path) -> Result<Vec<String>, String> {
    let o = Command::new("cc")
        .arg("-###")
        .args(objs)
        .arg("-o")
        .arg(out)
        .args(DRIVER_FLAGS)
        .output()
        .map_err(|e| format!("failed to run cc: {e}"))?;
    let text = String::from_utf8_lossy(&o.stderr);
    let line = text
        .lines()
        .find(|l| l.contains("collect2") || l.trim_start().starts_with("\"/") && l.contains(" -o "))
        .ok_or("could not find the link line in `cc -###` output")?;
    let mut args = vec![];
    let mut skip = false;
    for (i, a) in shell_split(line).into_iter().enumerate() {
        if i == 0 || std::mem::take(&mut skip) {
            continue;
        }
        if a == "-plugin" {
            skip = true;
            continue;
        }
        if a.starts_with("-plugin-opt") || a.starts_with("-fuse-ld") {
            continue;
        }
        args.push(a);
    }
    Ok(args)
}

/// The output of `cc -###` mixes arguments enclosed in `"..."` and bare arguments.
fn shell_split(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut in_q = false;
    let mut any = false;
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                in_q = !in_q;
                any = true;
            }
            '\\' if in_q => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            c if c.is_whitespace() && !in_q => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn link(requested: Option<&str>, obj: &Path, out: &Path) -> Result<String, String> {
    link_many(requested, &[obj], out)
}

/// Makes several .o files into one executable
pub fn link_many(requested: Option<&str>, objs: &[&Path], out: &Path) -> Result<String, String> {
    let linker = pick(requested)?;
    let mut lpath = out.as_os_str().to_owned();
    lpath.push(".link");
    let lpath = PathBuf::from(lpath);
    // The saved link line depends only on the (obj, out) paths
    use std::fmt::Write;
    let mut header = String::new();
    for path in objs.iter().copied().chain(std::iter::once(out)) {
        let _ = writeln!(header, "{}", path.display());
    }
    let mut command = Command::new(&linker);
    if linker.file_name().is_some_and(|n| n == "rust-lld") {
        command.args(["-flavor", "gnu"]);
    }
    // Command owns each argument. On a hit, feed it the saved lines
    // directly, without allocating a second copy of every string.
    let keep = std::env::var_os("ZUSTC_NO_STRIP").is_some();
    let mut add = |arg: &str| {
        if !keep || arg != "-s" {
            command.arg(arg);
        }
    };
    match std::fs::read_to_string(&lpath) {
        Ok(s) if s.starts_with(&header) => s[header.len()..].lines().for_each(add),
        _ => {
            let args = driver_args(objs, out)?;
            let _ = std::fs::write(&lpath, format!("{header}{}", args.join("\n")));
            for arg in &args {
                add(arg);
            }
        }
    }
    // (the last build's executable removed first: lld renames its output onto `out`, and a rename onto a file that has
    // data waits on ext4 until the new file is on its way to the disk (fsw))
    let _ = std::fs::remove_file(out);
    let st = command
        .status()
        .map_err(|e| format!("failed to run {}: {e}", linker.display()))?;
    if !st.success() {
        let _ = std::fs::remove_file(&lpath);
        return Err(format!("{} failed: {st}", linker.display()));
    }
    Ok(linker.file_name().unwrap().to_string_lossy().into_owned())
}

/// The C compiler driver that links for target triple, when it is not the host's: `ZUSTC_CC_<ARCH>` (e.g.
/// ZUSTC_CC_AARCH64), else `<arch>-linux-gnu-gcc`. None for the host's own architecture (`link_many`'s path)
pub fn cross_cc(arch: &str) -> Option<String> {
    if arch == std::env::consts::ARCH {
        return None;
    }
    let var = format!("ZUSTC_CC_{}", arch.to_ascii_uppercase());
    Some(std::env::var(var).unwrap_or_else(|_| format!("{arch}-linux-gnu-gcc")))
}

/// link_many for another architecture: its C compiler driver links, with the same flags (no saved link line: a
/// cross build is not the edit loop the direct linker call is for). `requested` is passed as `-fuse-ld=`
pub fn link_many_with(cc: &str, requested: Option<&str>, objs: &[&Path], out: &Path) -> Result<String, String> {
    let mut c = Command::new(cc);
    // (ZUSTC_NO_STRIP keeps the symbols, as link_many does)
    let keep = std::env::var_os("ZUSTC_NO_STRIP").is_some();
    c.args(objs).arg("-o").arg(out).args(DRIVER_FLAGS.iter().filter(|f| !(keep && **f == "-s")));
    if let Some(l) = requested {
        // (the driver takes a linker by its -fuse-ld name, not its executable's: ld.lld is lld)
        let name = std::path::Path::new(l).file_name().and_then(|n| n.to_str()).unwrap_or(l);
        let sel = match name.strip_prefix("ld.").unwrap_or(name) {
            s @ ("bfd" | "gold" | "lld" | "mold" | "wild") => s,
            _ => return Err(format!("the linker `{l}` cannot be selected through {cc} (-fuse-ld takes bfd, gold, lld, mold or wild)")),
        };
        c.arg(format!("-fuse-ld={sel}"));
    }
    // (the last build's output removed first, as link_many does)
    let _ = std::fs::remove_file(out);
    let st = c.status().map_err(|e| format!("failed to run {cc}: {e}"))?;
    if !st.success() {
        return Err(format!("{cc} failed: {st}"));
    }
    Ok(cc.to_string())
}

#[cfg(all(test, unix))]
#[test]
fn linker_search_preserves_path_components() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    for bytes in [b"missing::src".as_slice(), b"/missing/\xff:src/:other", b"src:src"] {
        let path = OsStr::from_bytes(bytes);
        for name in ["link.rs", "Cargo.toml", "missing.rs"] {
            let expected = std::env::split_paths(path).map(|d| d.join(name)).find(|path| path.is_file());
            assert_eq!(find_in_path(path, name), expected);
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn wsl_skips_only_mounted_drives_for_automatic_probes() {
    use std::ffi::OsStr;
    for dir in [b"/mnt/c".as_slice(), b"/mnt/D/", b"/mnt/z/Program Files/\xff"] {
        assert!(wsl_drive(dir));
    }
    for dir in [b"".as_slice(), b"/mnt", b"/mnt/wsl", b"/mnt/ci", b"/mnt/1/bin", b"mnt/c"] {
        assert!(!wsl_drive(dir));
    }
    let path = OsStr::new("/mnt/c/Windows:src:/mnt/d/bin");
    assert_eq!(find_in_dirs(path, "link.rs", |d| !wsl_drive(d)), Some("src/link.rs".into()));
    assert_eq!(find_in_dirs(path, "link.rs", |_| false), None);
    assert_eq!(find_in_path(path, "link.rs"), Some("src/link.rs".into()));
}
