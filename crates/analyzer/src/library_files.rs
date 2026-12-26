use std::path::{Path, PathBuf};

/// Files left out of the std index (paths relative to library)
pub(crate) fn skip_lib(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.iter().any(|p| matches!(*p, "tests" | "benches" | "sys" | "sys_common")) {
        return true;
    }
    // std/src/os/<os>/: only the OS in use (unix / linux) and the common ones
    if parts.len() > 4 && parts[0] == "std" && parts[2] == "os" {
        let keep = if cfg!(target_os = "linux") { ["unix", "linux", "fd", "raw", "net"] } else { ["unix", "fd", "raw", "net", "windows"] };
        return !keep.contains(&parts[3]);
    }
    false
}

/// The .rs files under dir (hidden directories, target, out and node_modules are not looked at; up to 20000 in total)
pub(crate) fn rs_files(dir: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    if depth > 16 || out.len() >= 20000 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut es: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    es.sort();
    for p in es {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if p.is_dir() {
            if !name.starts_with('.') && name != "target" && name != "out" && name != "node_modules" {
                rs_files(&p, out, depth + 1);
            }
        } else if name.ends_with(".rs") {
            out.push(p);
        }
    }
}
