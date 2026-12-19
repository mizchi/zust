//! Crate-level diagnostics: the open document's crate checked with its modules and dependencies, as `zago check`
//! checks it.
//!
//! [`Ws::plan`] reads the Cargo workspace with zago (features, build scripts and proc macros as a build has them,
//! dev-dependencies too) and remembers which files each of the workspace's crates reads. A library and a binary are
//! checked as their test crates, with `cfg(test)` on, so that a `#[cfg(test)] mod tests` gets diagnostics too.
//! [`Ws::check`] checks only the crates of the changed files (`Session::check_workspace_with`'s `only`), with the
//! open documents in place of their files; the dependencies are read for their interfaces. One Session is kept, so
//! an edit checks again only the functions it changed.
//!
//! What is shown: the errors in the workspace's files. A dependency's own errors are not (they are zustc's limits,
//! not the user's code), and neither is a crate that cannot be checked because a dependency cannot be read.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use zust_core::fxhash::{FxMap as HashMap, FxSet as HashSet};
use zust_core::session::{CrateSpec, Options, Session};

/// The types the check gave a file's expressions: a part for each top-level fn, at the file's lines, by place
/// (Session::type_at's; seg_type_at looks one up)
pub type Types = Vec<TypeSeg>;
pub use zust_core::session::TypeSeg;

/// An error at a file's line and column (1-based, as zustc reports them)
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Diag {
    pub line: u32,
    pub col: u32,
    pub msg: String,
}

pub type CheckResult = (Vec<(PathBuf, Vec<Diag>)>, HashMap<PathBuf, Option<Types>>);

pub struct Ws {
    /// The workspace's directory: a crate's file names are relative to it
    pub dir: PathBuf,
    crates: Vec<CrateSpec>,
    /// The crates the plan already found an error in (their check has it)
    failed: Vec<(String, String)>,
    /// The workspace's crates that are checked (test crates), by name → the files each reads
    files_of: HashMap<String, Arc<[PathBuf]>>,
    /// Their indices in `crates`
    checked: Vec<usize>,
    /// A file → the checked crates that read it
    owners: HashMap<PathBuf, Vec<String>>,
    out: PathBuf,
    s: Session,
    /// The files last shown with errors (an empty list clears them)
    shown: HashSet<PathBuf>,
}

/// File membership and diagnostics at the last check the client accepted. Share the file lists
/// with the worker so retaining them during a check does not copy every workspace path.
pub(crate) struct Published {
    files_of: HashMap<String, Arc<[PathBuf]>>,
    shown: HashSet<PathBuf>,
}

/// The file a path names, for comparisons (symbolic links resolved; as it is when it does not exist)
pub fn norm(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

impl Ws {
    /// The workspace whose root manifest is `manifest`. Runs the build scripts and builds the proc-macro crates, as
    /// `zago check` does: this may take seconds, so the server runs it off its main thread
    pub fn plan(manifest: &Path) -> Result<Ws, String> {
        let manifest = zago::resolve::find_manifest(Some(manifest))?;
        // (as `cargo metadata` under rust-analyzer: a dependency just added that the lock has a package for gets its
        //  edge written into Cargo.lock)
        let g = zago::resolve::load(&manifest, false)?;
        let o = zago::compile::BuildOpts { test: true, ..Default::default() };
        let (crates, labels, failed) = zago::compile::plan_for_check(&g, &o)?;
        let dir = norm(&g.ws_dir);
        let checked: Vec<usize> = labels.iter().map(|l| l.0).filter(|&i| norm(&crates[i].root).starts_with(&dir)).collect();
        let out = zago::compile::target_dir(&g).join("zust").join("analyzer");
        let mut s = Session::new(Options { jobs: 1, ..Default::default() });
        // (the types of the checked crates' expressions: hover's and zustc/typeAt's)
        s.record_types = true;
        let mut w = Ws { dir, crates, failed, files_of: HashMap::default(), checked, owners: HashMap::default(), out, s, shown: HashSet::default() };
        w.refresh(None, &[]);
        Ok(w)
    }

    pub(crate) fn published(&self) -> Published {
        Published { files_of: self.files_of.clone(), shown: self.shown.clone() }
    }

    pub(crate) fn restore_published(&mut self, published: Published) {
        self.files_of = published.files_of;
        self.shown = published.shown;
        self.index_owners();
    }

    /// Finds again which files the checked crates read (all of them, or those named), with `overlay` read in place
    /// of its files: a `mod b;` added or taken out since the plan
    pub fn refresh(&mut self, only: Option<&[String]>, overlay: &[(PathBuf, String)]) {
        let opts = Options::default();
        for &i in &self.checked {
            let c = &self.crates[i];
            if only.is_some_and(|o| !o.contains(&c.name)) {
                continue;
            }
            let mut cfgs = c.cfgs.clone();
            if !cfgs.iter().any(|x| x.0 == "test" && x.1.is_none()) {
                cfgs.push(("test".to_string(), None));
            }
            let cfg = opts.cfg_of(&c.features, &cfgs, &c.env);
            let mut fs = match zust_core::srcmap::load_crate_overlay(&c.root, &c.display, &cfg, overlay) {
                // (and the files whose code `include!` put in: the check names them in its errors and types)
                Ok((_, map)) => map.inputs.iter().chain(&map.included_code).map(|p| norm(p)).collect::<Vec<_>>(),
                // (a file it cannot read now, such as a `mod b;` whose file is not written yet: what it read before)
                Err(_) => match self.files_of.get(&c.name) {
                    Some(v) => v.to_vec(),
                    None => vec![],
                },
            };
            let root = norm(&c.root);
            if !fs.contains(&root) {
                fs.push(root);
            }
            self.files_of.insert(c.name.clone(), fs.into());
        }
        self.index_owners();
    }

    fn index_owners(&mut self) {
        self.owners.clear();
        for &i in &self.checked {
            let name = &self.crates[i].name;
            for f in self.files_of.get(name).map(AsRef::as_ref).unwrap_or_default() {
                self.owners.entry(f.clone()).or_default().push(name.clone());
            }
        }
    }

    /// Whether one of the checked crates reads the file
    pub fn owns(&self, p: &Path) -> bool {
        self.owners.contains_key(&norm(p))
    }

    /// Checks the crates that read `changed`, with `overlay` (path, text) read in place of those files. Returns each
    /// file to show (with its errors, none to clear it): the open ones among those crates' files, those shown
    /// before, and those with errors now; and the types of those crates' files (each one's, none too; None for a file
    /// they read before and no longer do, whose table is not theirs now). None when no checked crate reads any of
    /// `changed`
    pub fn check(&mut self, changed: &[PathBuf], overlay: &[(PathBuf, String)]) -> Option<CheckResult> {
        self.check_since(changed, overlay, &self.published())
    }

    /// Module discovery may already have advanced past the tree the client last saw.
    pub(crate) fn check_since(&mut self, changed: &[PathBuf], overlay: &[(PathBuf, String)], previous: &Published) -> Option<CheckResult> {
        let mut only: Vec<String> = vec![];
        for p in changed {
            for c in self.owners.get(&norm(p)).map(Vec::as_slice).unwrap_or(&[]) {
                if !only.contains(c) {
                    only.push(c.clone());
                }
            }
        }
        if only.is_empty() {
            return None;
        }
        std::fs::create_dir_all(&self.out).ok();
        // (the open documents' generic fns shown with their parameters' names: the others' are not checked for the
        // table, a cost the crates' other files would add to every check)
        self.s.record_files = Some(
            overlay
                .iter()
                .map(|(p, _)| {
                    let p = norm(p);
                    p.strip_prefix(&self.dir).map_or_else(|_| p.display().to_string(), |r| r.display().to_string())
                })
                .collect(),
        );
        let checks = match self.s.check_workspace_with(&self.crates, &self.out, self.failed.clone(), Some(&only), overlay) {
            Ok(v) => v,
            // (an error of the whole check, such as a cycle: nothing to show at a file)
            Err(_) => vec![],
        };
        // (the module tree may have changed with the edit: which files these crates read now. A file they read before
        // and was shown with errors is cleared, also when it left their module trees)
        let read_before: Vec<PathBuf> = only.iter().flat_map(|c| previous.files_of[c].iter().cloned()).collect();
        let before = read_before.iter().filter(|f| previous.shown.contains(*f)).cloned().collect::<Vec<_>>();
        self.refresh(Some(&only), overlay);
        let mut types: HashMap<PathBuf, Option<Types>> = self.types_of(&only).into_iter().map(|(f, t)| (f, Some(t))).collect();
        // (a file these crates no longer read (its `mod` taken out), unless another crate reads it)
        for f in read_before {
            if !self.owners.contains_key(&f) {
                types.entry(f).or_insert(None);
            }
        }
        let mut found: HashMap<PathBuf, Vec<Diag>> = HashMap::default();
        for c in &checks {
            for e in &c.errors {
                if let Some((p, d)) = parse_error(e) {
                    let abs = norm(&self.dir.join(p));
                    // (only the workspace's own files: not a dependency's)
                    if abs.starts_with(&self.dir) {
                        let v = found.entry(abs).or_default();
                        if !v.contains(&d) {
                            v.push(d);
                        }
                    }
                }
            }
        }
        let open: HashSet<PathBuf> = overlay.iter().map(|(p, _)| norm(p)).collect();
        let mut show: Vec<PathBuf> = vec![];
        for c in &only {
            for f in self.files_of.get(c).map(AsRef::as_ref).unwrap_or_default() {
                if (open.contains(f) || self.shown.contains(f) || found.contains_key(f)) && !show.contains(f) {
                    show.push(f.clone());
                }
            }
        }
        for f in found.keys().chain(before.iter()) {
            if !show.contains(f) {
                show.push(f.clone());
            }
        }
        let out: Vec<(PathBuf, Vec<Diag>)> = show.into_iter().map(|f| {
            let d = found.remove(&f).unwrap_or_default();
            (f, d)
        }).collect();
        for (f, d) in &out {
            if d.is_empty() {
                self.shown.remove(f);
            } else {
                self.shown.insert(f.clone());
            }
        }
        Some((out, types))
    }

    /// The last check's types, by file of the crates named: each of their files has a table (an empty one too)
    fn types_of(&mut self, only: &[String]) -> HashMap<PathBuf, Types> {
        let mut out: HashMap<PathBuf, Types> = HashMap::default();
        for c in only {
            for f in self.files_of.get(c).map(AsRef::as_ref).unwrap_or_default() {
                out.entry(f.clone()).or_default();
            }
        }
        for (_, t) in self.s.take_ws_types() {
            for (file, v) in t {
                // (only the checked crates' own files: a dependency's lines it read are not of its check)
                if let Some(o) = out.get_mut(&norm(&self.dir.join(&file))) {
                    o.extend(v);
                }
            }
        }
        // (by place; a file two checked crates read, its parts once: the same fn at the same place)
        for v in out.values_mut() {
            v.sort_by(|a, b| (a.start, &a.root).cmp(&(b.start, &b.root)));
            v.dedup_by(|a, b| a.start == b.start && a.root == b.root);
            zust_core::session::seg_sort(v);
        }
        out
    }
}

/// `file:line:col: message` (a check's error) → (file, its place and message). An error with no place is at 1:1
fn parse_error(e: &str) -> Option<(&str, Diag)> {
    // (the first `:N:N: ` after a file name: a path may hold a colon, a message too)
    let b = e.as_bytes();
    let mut i = 0;
    while let Some(k) = e[i..].find(':') {
        let a = i + k;
        let num = |from: usize| -> Option<(u32, usize)> {
            let mut j = from;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j == from { None } else { Some((e[from..j].parse().ok()?, j)) }
        };
        if let Some((line, j)) = num(a + 1) {
            if b.get(j) == Some(&b':') {
                if let Some((col, k2)) = num(j + 1) {
                    if b.get(k2) == Some(&b':') {
                        return Some((&e[..a], Diag { line, col, msg: e[k2 + 1..].trim().to_string() }));
                    }
                }
            }
        }
        i = a + 1;
    }
    let (f, m) = e.split_once(": ")?;
    f.ends_with(".rs").then(|| (f, Diag { line: 1, col: 1, msg: m.to_string() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_parse() {
        let (f, d) = parse_error("src/a.rs:2:18: mismatched types: expected `u32`, found `char`").unwrap();
        assert_eq!((f, d.line, d.col, d.msg.as_str()), ("src/a.rs", 2, 18, "mismatched types: expected `u32`, found `char`"));
        let (f, d) = parse_error("/x/y:z/b.rs:10:1: e").unwrap();
        assert_eq!((f, d.line, d.col), ("/x/y:z/b.rs", 10, 1));
        let (f, d) = parse_error("src/lib.rs: circular modules: a -> b").unwrap();
        assert_eq!((f, d.line, d.msg.as_str()), ("src/lib.rs", 1, "circular modules: a -> b"));
        assert!(parse_error("the proc-macro crate `x`: no dylib").is_none());
    }
}
