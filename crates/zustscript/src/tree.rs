//! `zsc src -o dist`: every `.zsc` file of a directory, each written to its own place in the other, where the
//! JavaScript of the TypeScript files next to it goes too (`tsc` with the same `rootDir` and `outDir`). So a relative
//! import means the same file in both.
//!
//! Each file is compiled by a process of its own (this program again, with `FLAG`), a few at once.

use crate::ast::{Item, Pos};
use crate::js;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// `--in-tree SRC`: the file is one of the directory SRC, and `-o` is where that goes
pub const FLAG: &str = "--in-tree";

/// Where a file of the directory goes
pub struct Place {
    pub out_dir: PathBuf,
    /// from there to the root: `./`, `../`, ..
    pub up: String,
    root: PathBuf,
    dir: PathBuf,
}

impl Place {
    pub fn of(root: &Path, out: &Path, file: &Path) -> Place {
        let dir = file.parent().unwrap_or(Path::new(""));
        let rel = dir.strip_prefix(root).unwrap_or(Path::new(""));
        let depth = rel.components().count();
        let up = if depth == 0 { "./".into() } else { "../".repeat(depth) };
        let real = |p: &Path| p.canonicalize().unwrap_or(p.to_path_buf());
        Place { out_dir: out.join(rel), up, root: real(root), dir: real(dir) }
    }

    /// The directory from which the path to the TS file `ts` is the one to write: of a file of the tree, the source's
    pub fn like(&self, ts: &Path) -> &Path {
        if ts.starts_with(&self.root) { &self.dir } else { &self.out_dir }
    }

    /// The errors of imports that leave the directory, and find nothing from where the output is
    pub fn outside(&self, items: &[Item]) -> Vec<(Pos, String)> {
        let depth = self.dir.strip_prefix(&self.root).map_or(0, |d| d.components().count());
        let mut out = vec![];
        for it in items {
            let (Item::Extern { module: Some(m), pos, .. } | Item::ExternType { module: Some(m), pos, .. }) = it else { continue };
            if !m.starts_with("./") && !m.starts_with("../") {
                continue;
            }
            let mut at = depth as i32;
            let leaves = Path::new(m).components().any(|c| {
                at += match c {
                    Component::ParentDir => -1,
                    Component::Normal(_) => 1,
                    _ => 0,
                };
                at < 0
            });
            if leaves && !self.out_dir.join(m).exists() {
                out.push((*pos, format!("\"{m}\" is outside the directory that is built: the JavaScript would look for it at {}, and there is no such file (build a directory that holds both)", self.out_dir.join(m).display())));
            }
        }
        out
    }
}

/// The `.zsc` files under `dir`, sorted
fn files(dir: &Path, skip: Option<&Path>, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let mut all = std::fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    all.sort_by_key(|e| e.file_name());
    for e in all {
        let name = e.file_name().to_string_lossy().to_string();
        let p = e.path();
        // (a linked directory is not entered: it may lead back here)
        if e.file_type()?.is_dir() {
            if name != "node_modules" && !name.starts_with('.') && p.canonicalize().ok().as_deref() != skip {
                files(&p, skip, out)?;
            }
        } else if name.ends_with(".zsc") && p.is_file() {
            out.push(p);
        }
    }
    Ok(())
}

/// The exit code
pub fn build(src: &Path, out: &Path, args: &[String], inline_runtime: bool) -> i32 {
    let t0 = std::time::Instant::now();
    let mut all = vec![];
    if let Err(e) = files(src, out.canonicalize().ok().as_deref(), &mut all) {
        crate::die(&format!("{}: {e}", src.display()));
    }
    if all.is_empty() {
        crate::die(&format!("{}: no .zsc file in this directory", src.display()));
    }
    // (tsc would write the same file)
    let twice: Vec<String> = all
        .iter()
        .filter_map(|f| {
            let ts = ["ts", "tsx"].iter().map(|e| f.with_extension(e)).find(|t| t.is_file())?;
            Some(format!("{} and {} would both be {}", f.display(), ts.display(), out.join(f.strip_prefix(src).unwrap()).with_extension("js").display()))
        })
        .collect();
    if !twice.is_empty() {
        crate::die(&format!("{}: rename one", twice.join("\n       ")));
    }
    let rt = out.join(format!("{}.js", js::RUNTIME));
    if !inline_runtime {
        // (not over a module of that name)
        if std::fs::read_to_string(&rt).is_ok_and(|t| !t.starts_with(js::RUNTIME_HEADER)) {
            crate::die(&format!("{}: is a module, not the shared runtime: build into another directory, or use --inline-runtime", rt.display()));
        }
        std::fs::create_dir_all(out).unwrap_or_else(|e| crate::die(&format!("{}: {e}", out.display())));
        crate::write_runtime(out);
    }
    let me = std::env::current_exe().unwrap_or_else(|e| crate::die(&format!("finding zsc itself: {e}")));
    // (the same options, for one file)
    let mut opts = args.to_vec();
    let k = input_at(args, src);
    opts.remove(k);
    let next = AtomicUsize::new(0);
    let done: Mutex<Vec<Option<(bool, Vec<u8>)>>> = Mutex::new(vec![None; all.len()]);
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).min(all.len());
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                loop {
                    let k = next.fetch_add(1, Ordering::Relaxed);
                    let Some(f) = all.get(k) else { break };
                    let r = match Command::new(&me).args(&opts).arg(FLAG).arg(src).arg(f).output() {
                        Ok(o) => (o.status.success(), [o.stdout, o.stderr].concat()),
                        Err(e) => (false, format!("{}: running zsc: {e}\n", f.display()).into_bytes()),
                    };
                    done.lock().unwrap()[k] = Some(r);
                }
            });
        }
    });
    let done: Vec<(bool, Vec<u8>)> = done.into_inner().unwrap().into_iter().flatten().collect();
    for (_, text) in &done {
        eprint!("{}", String::from_utf8_lossy(text));
    }
    let bad = done.iter().filter(|d| !d.0).count();
    let n = |k: usize| format!("{k} file{}", if k == 1 { "" } else { "s" });
    if bad > 0 {
        eprintln!("zsc: {} of {} not compiled", bad, n(all.len()));
        return 1;
    }
    eprintln!("zsc: {} → {} ({}, {:.0} ms)", src.display(), out.display(), n(all.len()), t0.elapsed().as_secs_f64() * 1e3);
    0
}

/// Which argument is the input
fn input_at(args: &[String], src: &Path) -> usize {
    let mut k = 0;
    while k < args.len() {
        match args[k].as_str() {
            "-o" | "--zustc" | "--jsx-runtime" => k += 2,
            a if Path::new(a) == src => return k,
            _ => k += 1,
        }
    }
    unreachable!("the input is one of the arguments")
}
