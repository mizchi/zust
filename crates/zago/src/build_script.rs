//! Build scripts, as cargo runs them (mizchi/zust#28, M1):
//!
//! - **Compile.** The script is a host binary with the package's build-dependencies. zustc builds it when it can (the
//!   host libraries and the script as one zustc workspace). Otherwise rustc does: the host libraries as rlibs (proc
//!   macros as dylibs), then the script. `auto` tries zustc first.
//! - **Run** in the package's directory, with the variables cargo sets (`OUT_DIR`, `TARGET`, `HOST`, `PROFILE`,
//!   `CARGO_PKG_*`, `CARGO_FEATURE_*`, `CARGO_CFG_*`, `RUSTC`, `DEP_<links>_<key>`, ...). `RUSTC` is the real rustc,
//!   so a script's probes and version checks see what they see under cargo.
//! - **Read** its output, in both `cargo:` and `cargo::` forms: `rustc-cfg` and `rustc-env` go to the package's
//!   crates, `warning` is printed, `error` fails the build, `metadata` (and an unknown `cargo:key`) goes to the
//!   dependents' scripts as `DEP_<links>_<key>`, `rerun-if-changed` / `rerun-if-env-changed` decide when it runs
//!   again. Link directives are kept but zustc does not apply them yet.
//! - **Cache.** The output is kept in `target/zust/<profile>/build/<package>-<hash>/`, with the inputs it depends on;
//!   the script runs again only when one of them (or the script) changes. Without `rerun-if-*` lines, as cargo does,
//!   any file of the package counts.

use crate::manifest::{DepKind, Package};
use crate::metadata::extern_name;
use crate::platform::Target;
use crate::resolve::{Graph, Node, Pkg, Resolved};
use crate::toml;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use zust_core::session::{CrateSpec, Options, Session, parse_edition};

type R<T> = Result<T, String>;

/// Which compiler builds build scripts (`--build-script-compiler`)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Compiler {
    /// zustc, and rustc when zustc cannot
    #[default]
    Auto,
    Zustc,
    Rustc,
}

impl Compiler {
    pub fn parse(s: &str) -> Option<Compiler> {
        match s {
            "auto" => Some(Compiler::Auto),
            "zustc" => Some(Compiler::Zustc),
            "rustc" => Some(Compiler::Rustc),
            _ => None,
        }
    }
}

/// What a build script gave
#[derive(Clone, Debug, Default)]
pub struct Output {
    pub out_dir: PathBuf,
    pub cfgs: Vec<(String, Option<String>)>,
    pub env: Vec<(String, String)>,
    /// `metadata` (`DEP_<links>_<key>` for the dependents' scripts)
    pub metadata: Vec<(String, String)>,
    /// Link instructions emitted by the build script.
    pub link: Vec<String>,
}

fn static_archive_name(instruction: &str) -> Option<String> {
    let name = instruction.strip_prefix("rustc-link-lib=static=")?;
    (!name.is_empty() && !name.contains([':', '/', '\\'])).then(|| format!("lib{name}.a"))
}

// Only accept a library name. Other rustc link kinds and modifiers
// need target-specific handling and must never become driver options.
fn library_name(instruction: &str) -> Option<&str> {
    let value = instruction.strip_prefix("rustc-link-lib=")?;
    let name = value.strip_prefix("dylib=").unwrap_or(value);
    (!name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b))).then_some(name)
}

fn native_search(instruction: &str) -> Option<&str> {
    let value = instruction.strip_prefix("rustc-link-search=")?;
    match value.split_once('=') {
        Some(("native" | "all", path)) => Some(path),
        Some(_) => None,
        None => Some(value),
    }
}

impl Output {
    pub fn native_archives(&self, package_dir: &Path) -> Vec<PathBuf> {
        let dirs: Vec<_> = self.link.iter().filter_map(|directive| native_search(directive))
            .map(|path| package_dir.join(path)).collect();
        self.link.iter().filter_map(|directive| {
            if let Some(name) = static_archive_name(directive) {
                return Some(dirs.iter().map(|dir| dir.join(&name)).find(|path| path.is_file())
                    .unwrap_or_else(|| format!("-l:{name}").into()));
            }
            let name = library_name(directive)?;
            // A plain -l prefers shared objects to archives within each directory.
            let plain = !directive.contains("=dylib=");
            let file = dirs.iter().find_map(|dir| {
                let so = dir.join(format!("lib{name}.so"));
                if so.is_file() { return Some(so); }
                let archive = dir.join(format!("lib{name}.a"));
                (plain && archive.is_file()).then_some(archive)
            });
            Some(file.unwrap_or_else(|| format!("-l{name}").into()))
        }).collect()
    }
}

pub struct Runner<'a> {
    pub g: &'a Graph,
    pub r: &'a Resolved,
    pub target: &'a Target,
    pub host: &'a Target,
    /// target/zust/[triple/]profile
    pub out: PathBuf,
    pub release: bool,
    pub compiler: Compiler,
    /// The build's worker policy, also for host libraries and build.rs.
    pub(crate) script_workers: Option<&'a crate::compile::BuildOpts>,
    pub jobs: Option<usize>,
    pub verbose: bool,
    /// the target directory: not part of a package's files, also when it is inside the package
    skip: PathBuf,
    done: BTreeMap<Node, Option<Output>>,
    running: BTreeMap<Node, std::thread::JoinHandle<R<Output>>>,
    /// A successful script workspace for each build dependency in this run.
    script_libs: BTreeMap<Node, PathBuf>,
    /// the files of OUT_DIRs by content
    contents: std::cell::RefCell<Contents>,
    /// rustc's host libraries: what each was built from (`host_libs_rustc`), which its dependents' names hash
    ids: std::cell::RefCell<BTreeMap<PathBuf, String>>,
    /// the store shared by projects (`ZUST_STORE`): rustc's host libraries of registry packages, by their names
    pub store: Option<zust_core::store::Store>,
    /// `--time`: says which host libraries came from the store
    pub time: bool,
    stored: std::cell::Cell<bool>,
}

impl<'a> Runner<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(g: &'a Graph, r: &'a Resolved, target: &'a Target, host: &'a Target, out: PathBuf, release: bool, compiler: Compiler, jobs: Option<usize>, verbose: bool) -> Self {
        let skip = crate::compile::target_dir(g);
        let contents = std::cell::RefCell::new(Contents::new(out.join("build").join("content-hashes")));
        Runner { g, r, target, host, out, release, compiler, script_workers: None, jobs, verbose, skip, done: BTreeMap::new(), running: BTreeMap::new(), script_libs: BTreeMap::new(), contents, ids: Default::default(), store: zust_core::store::Store::from_env(), time: false, stored: Default::default() }
    }

    /// Start scripts with build dependencies early on a cold target.
    /// Compile small host graphs first so scripts can execute while the
    /// scheduler compiles the largest graph in the last available slot.
    fn cold_script_order(&self, order: &[Node], jobs: usize) -> Vec<Node> {
        let mut scripts: Vec<_> = order.iter().copied().filter(|n| self.g.pkgs[n.0].m.build.is_some()).collect();
        let mut ranked: Vec<_> = scripts.iter().map(|&n| (n, self.host_closure(n).len())).collect();
        ranked.sort_by_key(|&(_, size)| (size == 0, size));
        let with_deps = ranked.partition_point(|&(_, size)| size != 0);
        if with_deps > jobs && ranked[jobs - 1].1 < ranked[with_deps - 1].1 {
            ranked[jobs - 1..with_deps].rotate_right(1);
        }
        // Each dependency inherits its earliest consumer's priority.
        // Preserve dependency order within a priority so run() never
        // has to start a later script synchronously to get its metadata.
        let mut priority: BTreeMap<_, _> = ranked.iter().enumerate().map(|(i, &(n, _))| (n, i)).collect();
        for &n in order.iter().rev() {
            if let Some(&rank) = priority.get(&n) {
                for (_, dep) in self.edges(n, DepKind::Normal) {
                    priority.entry(dep).and_modify(|r| *r = rank.min(*r)).or_insert(rank);
                }
            }
        }
        scripts.sort_by_key(|n| priority[n]);
        scripts
    }

    /// Start independent build scripts while the next script is being
    /// compiled. Recursive requests for normal or host dependencies use
    /// run(), which waits for their metadata before returning.
    pub fn prebuild_scripts(&mut self, order: &[Node]) -> R<()> {
        if self.jobs == Some(1) || order.iter().filter(|n| self.g.pkgs[n.0].m.build.is_some()).nth(1).is_none() {
            return Ok(());
        }
        let jobs = self.jobs.unwrap_or_else(|| std::thread::available_parallelism().map_or(1, usize::from)).max(1);
        let cold;
        let order = if self.compiler != Compiler::Rustc && !self.out.join("build").exists() {
            cold = self.cold_script_order(order, jobs);
            cold.as_slice()
        } else {
            order
        };
        let (completed, ready) = std::sync::mpsc::channel();
        let mut result = (|| {
            for &node in order {
                if self.g.pkgs[node.0].m.build.is_none() || self.done.contains_key(&node) {
                    continue;
                }
                // Refill a slot as soon as any script finishes. A
                // dependency may have already joined a reported task.
                while self.running.len() >= jobs {
                    let n = ready.recv().map_err(|_| "build script channel closed")?;
                    if self.running.contains_key(&n) {
                        self.run(n)?;
                    }
                }
                self.run_inner(node, Some(&completed))?;
            }
            Ok(())
        })();
        // Join on failure too. No process may keep modifying OUT_DIR
        // after this build has returned to its caller.
        while let Some(&n) = self.running.keys().next() {
            result = result.and(self.run(n).map(|_| ()));
        }
        result
    }

    /// The output of the build script of node n (None: the package has none). Its dependencies' scripts run first
    pub fn run(&mut self, n: Node) -> R<Option<Output>> {
        self.run_inner(n, None)
    }

    fn run_inner(&mut self, n: Node, completed: Option<&std::sync::mpsc::Sender<Node>>) -> R<Option<Output>> {
        if let Some(task) = self.running.remove(&n) {
            let output = task.join().map_err(|_| "build script worker panicked")??;
            self.done.insert(n, Some(output.clone()));
            return Ok(Some(output));
        }
        if let Some(o) = self.done.get(&n) {
            return Ok(o.clone());
        }
        let g = self.g;
        let pk = &g.pkgs[n.0].m;
        let Some(script) = pk.build.clone() else {
            self.done.insert(n, None);
            return Ok(None);
        };
        // (the scripts of the normal dependencies first: their `links` metadata is this script's `DEP_*`)
        let mut dep_env: Vec<(String, String)> = vec![];
        for (_, t) in self.edges(n, DepKind::Normal) {
            if let Some(o) = self.run(t)? {
                if let Some(l) = &g.pkgs[t.0].m.links {
                    let l = l.to_uppercase().replace('-', "_");
                    for (k, v) in &o.metadata {
                        dep_env.push((format!("DEP_{l}_{}", k.to_uppercase().replace('-', "_")), v.clone()));
                    }
                }
            }
        }
        let side = if n.1 { self.host } else { self.target };
        let feats: Vec<String> = self.r.nodes[&n].features.iter().cloned().collect();
        let h = hash(&[&g.pkgs[n.0].id, &feats.join(","), &side.triple, if self.release { "release" } else { "debug" }]);
        let dir = self.out.join("build").join(format!("{}-{h}", pk.name));
        let out_dir = dir.join("out");
        mkdir(&out_dir)?;
        // (one zago process at a time builds, runs and keeps a script's result: another one sharing the target
        //  directory waits, so a run's OUT_DIR and its stamp stay together)
        let lock = lock_dir(&dir)?;
        // A local build script also scans its package tree.
        if g.pkgs[n.0].source.is_none() {
            crate::fresh::stop();
        }
        crate::fresh::observe(dir.join("compiler"));
        let exe = self.compile(n, &script, &dir)?;
        // (the environment: cargo's variables)
        let mut env = pkg_env(pk);
        env.push(("CARGO_MANIFEST_DIR".into(), pk.dir.display().to_string()));
        env.push(("CARGO_MANIFEST_PATH".into(), pk.manifest_path.display().to_string()));
        if let Some(l) = &pk.links {
            env.push(("CARGO_MANIFEST_LINKS".into(), l.clone()));
        }
        for f in &feats {
            env.push((format!("CARGO_FEATURE_{}", f.to_uppercase().replace('-', "_")), "1".into()));
        }
        let mut keys: Vec<&str> = side.cfg.iter().map(|(k, _)| k.as_str()).collect();
        keys.dedup();
        for k in keys {
            if k == "debug_assertions" && self.release {
                continue;
            }
            env.push((format!("CARGO_CFG_{}", k.to_uppercase()), side.values(k).join(",")));
        }
        // (and the package's features, as cargo gives them: `a,b-c,default`, empty when there are none)
        env.push(("CARGO_CFG_FEATURE".into(), feats.join(",")));
        env.push(("OUT_DIR".into(), out_dir.display().to_string()));
        env.push(("TARGET".into(), side.triple.clone()));
        env.push(("HOST".into(), self.host.triple.clone()));
        env.push(("NUM_JOBS".into(), self.jobs.unwrap_or_else(|| std::thread::available_parallelism().map(|p| p.get()).unwrap_or(1)).to_string()));
        env.push(("OPT_LEVEL".into(), if self.release { "3" } else { "0" }.into()));
        env.push(("DEBUG".into(), (!self.release).to_string()));
        env.push(("PROFILE".into(), if self.release { "release" } else { "debug" }.into()));
        // (RUSTC: what selects the compiler in the run's stamp, the toolchain's own rustc (rustc()) only when the script
        //  runs: rustup's proxy takes tens of ms to name the sysroot, and a run whose stamp is fresh needs no compiler)
        env.push(("RUSTC".into(), rustc_selected()));
        env.push(("RUSTDOC".into(), std::env::var("RUSTDOC").unwrap_or_else(|_| "rustdoc".into())));
        env.push(("CARGO".into(), std::env::var("CARGO").unwrap_or_else(|_| "cargo".into())));
        env.push(("CARGO_ENCODED_RUSTFLAGS".into(), String::new()));
        env.extend(dep_env);
        // (the last run, if nothing it depends on changed: what it depends on and its stdout, in one file)
        let run_path = crate::fresh::observe(dir.join("run"));
        let exe_fp = file_fp(&exe);
        let env_fp = hash(&env.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>());
        if let Some((stamp, text)) = std::fs::read_to_string(&run_path).ok().as_deref().and_then(|t| t.split_once(RUN_SEP)) {
            if stamp_fresh(stamp, &exe_fp, &env_fp, &pk.dir, &self.skip) {
                let o = parse(text, pk, &out_dir, false)?;
                if !o.link.is_empty() {
                    crate::fresh::stop();
                }
                self.done.insert(n, Some(o.clone()));
                return Ok(Some(o));
            }
        }
        // (not that run any more: a run that fails, or changes OUT_DIR and then fails, leaves nothing to reuse. If the
        //  old result cannot be removed, the script does not run)
        crate::fresh::stop();
        match std::fs::remove_file(&run_path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{}: {e}", run_path.display())),
            _ => {}
        }
        if self.verbose {
            eprintln!("     Running build script of `{} v{}`", pk.name, pk.version);
        }
        // The worker owns the lock until both OUT_DIR and the stamp
        // are complete. It needs no further action by the scheduler to
        // release it, even if another invocation is waiting for the lock.
        let skip = self.skip.clone();
        let package = pk.clone();
        let execute = move || -> R<Output> {
            let _lock = lock;
            let pk = &package;
            let start = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
            if let Some((_, v)) = env.iter_mut().find(|(k, _)| k == "RUSTC") {
                *v = rustc();
            }
            let res = Command::new(&exe).current_dir(&pk.dir).envs(env.iter().map(|(k, v)| (k, v))).output().map_err(|e| format!("{}: {e}", exe.display()))?;
            let stdout = String::from_utf8_lossy(&res.stdout).into_owned();
            let _ = std::fs::write(dir.join("stderr"), &res.stderr);
            if !res.status.success() {
                return Err(format!(
                    "failed to run the build script of `{} v{}` ({})\n--- stdout\n{}\n--- stderr\n{}",
                    pk.name,
                    pk.version,
                    res.status,
                    tail(&stdout),
                    tail(&String::from_utf8_lossy(&res.stderr))
                ));
            }
            let o = parse(&stdout, pk, &out_dir, true)?;
            // (kept only when what it depends on did not change while it ran; written whole, then renamed into place, so
            //  two zago processes never leave one run's stdout beside the other's stamp)
            if let Some(stamp) = stamp_text(&stdout, &exe_fp, &env_fp, &pk.dir, &skip, start) {
                let tmp = dir.join(format!("run.{}", std::process::id()));
                zust_core::fsw::replace(&tmp, &run_path, format!("{stamp}{RUN_SEP}{stdout}")).map_err(|e| format!("{}: {e}", run_path.display()))?;
            }
            Ok(o)
        };
        if let Some(completed) = completed {
            // Wake the scheduler on a panic too. Joining the task
            // reports the script's result or the panic as usual.
            struct Completion(std::sync::mpsc::Sender<Node>, Node);
            impl Drop for Completion {
                fn drop(&mut self) {
                    let _ = self.0.send(self.1);
                }
            }
            let notify = Completion(completed.clone(), n);
            let task = std::thread::Builder::new().spawn(move || {
                let _notify = notify;
                execute()
            }).map_err(|e| format!("starting build script: {e}"))?;
            self.running.insert(n, task);
            return Ok(None);
        }
        let o = execute()?;
        self.done.insert(n, Some(o.clone()));
        Ok(Some(o))
    }

    /// The active edges of node n of one kind: (the declaration's index, the node)
    fn edges(&self, n: Node, kind: DepKind) -> Vec<(usize, Node)> {
        self.r.nodes[&n].edges.iter().filter(|&&(ei, _)| self.g.decl(n.0, &self.g.edges[n.0][ei]).kind == kind).copied().collect()
    }

    /// The host libraries the build script of n needs, dependencies first
    fn host_closure(&self, n: Node) -> Vec<Node> {
        self.normal_closure(self.edges(n, DepKind::Build).into_iter().map(|(_, dep)| dep))
    }

    fn normal_closure(&self, roots: impl IntoIterator<Item = Node>) -> Vec<Node> {
        self.normal_closure_until(roots, |_| false)
    }

    fn normal_closure_until(&self, roots: impl IntoIterator<Item = Node>, stop: impl Fn(Node) -> bool) -> Vec<Node> {
        fn visit(s: &Runner, m: Node, out: &mut Vec<Node>, stop: &impl Fn(Node) -> bool) {
            if out.contains(&m) {
                return;
            }
            if !stop(m) {
                for (_, t) in s.edges(m, DepKind::Normal) {
                    visit(s, t, out, stop);
                }
            }
            out.push(m);
        }
        let mut out = vec![];
        for root in roots {
            visit(self, root, &mut out, &stop);
        }
        out
    }

    /// The build script's executable: compiled by zustc or rustc (as `self.compiler` says)
    fn compile(&mut self, n: Node, script: &Path, dir: &Path) -> R<PathBuf> {
        let closure = self.host_closure(n);
        // (their own build scripts first)
        let mut outs: BTreeMap<Node, Option<Output>> = BTreeMap::new();
        for &m in &closure {
            let o = self.run(m)?;
            outs.insert(m, o);
        }
        let g = self.g;
        let pk = &g.pkgs[n.0].m;
        // (auto: the compiler that built it last time, while the sources it is built from are the same)
        let srcs = hash(&std::iter::once(n).chain(closure.iter().copied()).map(|m| self.pkg_src_fp(m)).collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>());
        let memo = dir.join("compiler");
        let last = std::fs::read_to_string(&memo).ok();
        let last_rustc = self.compiler == Compiler::Auto && last.as_deref() == Some(format!("rustc {srcs}").as_str());
        // (written when it changes: a file written over waits for the disk on ext4 (fsw))
        let note = |t: String| {
            if last.as_deref() != Some(t.as_str()) {
                let _ = zust_core::fsw::write(&memo, t);
            }
        };
        let zustc_err = if self.compiler == Compiler::Rustc || last_rustc {
            None
        } else {
            match self.compile_zustc(n, script, dir, &closure, &outs) {
                Ok(exe) => {
                    note(format!("zustc {srcs}"));
                    return Ok(exe);
                }
                Err(e) if self.compiler == Compiler::Zustc => return Err(format!("the build script of `{} v{}`: {e}", pk.name, pk.version)),
                Err(e) => Some(e),
            }
        };
        if let Some(e) = &zustc_err {
            if self.verbose {
                eprintln!("note: the build script of `{} v{}` is compiled with rustc (zustc: {})", pk.name, pk.version, e.lines().next().unwrap_or(""));
            }
        }
        crate::fresh::stop();
        let exe = self.compile_rustc(n, script, dir, &closure, &outs).map_err(|e| match zustc_err {
            Some(z) => format!("{e}\n(zustc could not compile it either: {})", z.lines().next().unwrap_or("")),
            None => e,
        })?;
        note(format!("rustc {srcs}"));
        Ok(exe)
    }

    /// The fingerprint of the sources of n's package: a registry or git package's do not change, and its id says what
    /// they are (as for its host library, and as cargo takes them); a path package's, its files' (src_fp), walked
    fn pkg_src_fp(&self, n: Node) -> String {
        let p = &self.g.pkgs[n.0];
        if p.source.is_some() { format!("id {}", p.id) } else { src_fp(&p.m.dir, &self.skip) }
    }

    /// The extern names of the build-dependencies of n (or the normal ones of a host library m), with their nodes
    fn externs(&self, n: Node, kind: DepKind) -> Vec<(String, Node)> {
        let mut v: Vec<(String, Node)> = vec![];
        for (ei, t) in self.edges(n, kind) {
            let d = self.g.decl(n.0, &self.g.edges[n.0][ei]);
            let to = &self.g.pkgs[t.0].m;
            if to.lib.is_none() {
                continue;
            }
            let e = extern_name(d, to);
            if !v.iter().any(|(x, _)| *x == e) {
                v.push((e, t));
            }
        }
        v
    }

    /// zustc's dependencies of n (externs of `kind`): the library names, and the renamed ones (the name used, the
    /// library's name; CrateSpec::aliases)
    fn zustc_deps(&self, n: Node, kind: DepKind) -> (Vec<String>, Vec<(String, String)>) {
        let mut deps: Vec<String> = vec![];
        let mut aliases: Vec<(String, String)> = vec![];
        for (e, t) in self.externs(n, kind) {
            let Some(lib) = self.g.pkgs[t.0].m.lib.as_ref() else { continue };
            if e != lib.name {
                aliases.push((e, lib.name.clone()));
            }
            if !deps.contains(&lib.name) {
                deps.push(lib.name.clone());
            }
        }
        (deps, aliases)
    }

    fn library_spec(&self, node: Node, output: Option<&Output>) -> R<CrateSpec> {
        let package = &self.g.pkgs[node.0];
        let lib = package.m.lib.as_ref().ok_or_else(|| format!("`{}` has no library", package.m.name))?;
        let (deps, aliases) = self.zustc_deps(node, DepKind::Normal);
        let (cfgs, env) = zustc_library_env(package, &lib.name, output, self.host);
        Ok(CrateSpec {
            name: lib.name.clone(),
            root: lib.path.clone(),
            display: lib.path.display().to_string(),
            lib: true,
            edition: Some(parse_edition(&lib.edition)?),
            deps,
            aliases,
            features: self.r.nodes[&node].features.iter().cloned().collect(),
            exe: None,
            cfgs,
            env,
            native_archives: output.map_or_else(Vec::new, |output| output.native_archives(&package.m.dir)),
            proc_macro: None,
            proc_macro_key: None, derive_helpers: vec![],
            shared: false,
            cap_lints: package.source.is_some(),
            test: false,
        })
    }

    fn compile_zustc(&mut self, n: Node, script: &Path, dir: &Path, closure: &[Node], outs: &BTreeMap<Node, Option<Output>>) -> R<PathBuf> {
        // The full closure above still fingerprints every source. A
        // worker links its own dependencies, so do not also expose those
        // as ordinary libraries in the script workspace.
        let direct;
        let closure = if closure.iter().any(|m| self.g.pkgs[m.0].m.is_proc_macro()) {
            let roots = self.edges(n, DepKind::Build).into_iter().map(|(_, dep)| dep);
            direct = self.normal_closure_until(roots, |m| self.g.pkgs[m.0].m.is_proc_macro());
            direct.as_slice()
        } else {
            closure
        };
        let mut workers = BTreeMap::new();
        let mut crates: Vec<CrateSpec> = vec![];
        for &m in closure {
            let p = &self.g.pkgs[m.0].m;
            let lib = p.lib.as_ref().ok_or_else(|| format!("`{}` has no library", p.name))?;
            if crates.iter().any(|c| c.name == lib.name) {
                return Err(format!("two versions of `{}` among its build-dependencies", p.name));
            }
            let mut spec = self.library_spec(m, outs.get(&m).and_then(Option::as_ref))?;
            if lib.is_proc_macro() {
                let options = self.script_workers.ok_or_else(|| format!("its build-dependency `{}` is a proc-macro crate", p.name))?;
                let artifact = crate::compile::build_proc_macro_worker(self, options, m, &mut workers, None, &[])
                    .map_err(|e| format!("build-dependency `{}`: {e}", p.name))?;
                spec.root = artifact.path().with_file_name("stub.rs");
                spec.display = spec.root.display().to_string();
                spec.deps.clear();
                spec.aliases.clear();
                // (what it links is in its own worker)
                spec.native_archives.clear();
                spec.proc_macro = Some(artifact);
            }
            crates.push(spec);
        }
        let pk = &self.g.pkgs[n.0].m;
        let (deps, aliases) = self.zustc_deps(n, DepKind::Build);
        let (cfgs, mut env) = crate_env(pk, "build_script_build", None);
        env.retain(|(k, _)| k != "OUT_DIR");
        crates.push(CrateSpec {
            name: "build_script_build".into(),
            root: script.to_path_buf(),
            display: script.display().to_string(),
            lib: false,
            edition: Some(parse_edition(&pk.edition)?),
            deps,
            aliases,
            // (the package's features: cargo compiles build.rs with them too)
            features: self.r.nodes[&n].features.iter().cloned().collect(),
            exe: Some("build-script-build".into()),
            cfgs,
            env,
            native_archives: vec![],
            proc_macro: None,
            proc_macro_key: None, derive_helpers: vec![],
            shared: false,
            cap_lints: self.g.pkgs[n.0].source.is_some(),
            test: false,
        });
        let zd = dir.join("zust");
        // As for the main build, keep Cranelift available for SIMD.
        let mut opts = Options { backend: crate::compile::native_backend(), prefer_minclif: !self.release, ..Options::default() };
        if let Some(j) = self.jobs {
            opts.jobs = j.saturating_sub(self.running.len()).max(1);
        }
        // The same host library (for example cc) can be used by many
        // scripts. A new script workspace can start with its sibling's
        // objects. Session still verifies every fingerprint as usual.
        if !self.script_libs.is_empty() && !zd.exists() && std::fs::create_dir(&zd).is_ok() {
            for (node, spec) in closure.iter().zip(&crates) {
                if let Some(previous) = self.script_libs.get(node) {
                    crate::compile::seed_library(previous, &zd, &spec.name);
                }
            }
        }
        crate::fresh::workspace(&zd, &crates);
        if !Session::new(opts).build_workspace(&crates, &zd)?.from_stamp {
            crate::fresh::stop();
        }
        for &node in closure {
            self.script_libs.entry(node).or_insert_with(|| zd.clone());
        }
        Ok(zd.join("build-script-build"))
    }

    /// Host libraries and proc-macro dependencies followed by the worker's own crate.
    /// Each dependency proc macro builds its own host libraries inside its worker.
    pub(crate) fn proc_macro_worker_specs(&mut self, pm: Node) -> R<Vec<(Node, CrateSpec)>> {
        let mut crates: Vec<(Node, CrateSpec)> = vec![];
        let inputs = self.normal_closure_until([pm], |node| node != pm && self.g.pkgs[node.0].m.is_proc_macro());
        let mut duplicates = false;
        for node in inputs {
            let package = &self.g.pkgs[node.0].m;
            let output = self.run(node)?;
            let mut spec = self.library_spec(node, output.as_ref())?;
            if spec.name == "proc_macro" || spec.aliases.iter().any(|(alias, _)| alias == "proc_macro") {
                return Err(format!("duplicate host library `{}`", spec.name));
            }
            duplicates = duplicates || crates.iter().any(|(_, c)| c.name == spec.name);
            // Use the compiler wrapper with the worker's proc_macro API. The unstable probes
            // describe the installed rustc's libproc_macro, not the worker.
            if package.name == "proc-macro2" {
                let semver_exempt = spec.cfgs.iter().any(|(name, _)| name == "procmacro2_semver_exempt");
                spec.cfgs.retain(|(name, _)| !matches!(name.as_str(),
                    "proc_macro_span" | "proc_macro_span_file" | "proc_macro_span_location" | "super_unstable")
                    && !(semver_exempt && name == "wrap_proc_macro"));
            }
            crates.push((node, spec));
        }
        if duplicates {
            // A worker can depend on multiple versions, even of a nested
            // proc macro. Rebuild the edges by package ID before writing
            // worker sources, preserving the Cargo spelling of each import.
            let (names, _) = crate::compile::library_names(self.g, crates.iter().map(|(n, _)| n));
            for (node, spec) in &mut crates {
                spec.name = names[&node.0].clone();
                (spec.deps, spec.aliases) = crate::compile::deps_of(self.g, self.r, &names, *node, false);
            }
        }
        Ok(crates)
    }

    /// A proc-macro crate (a host node) as rustc builds it: a dylib, with its dependencies as rlibs (their build scripts
    /// run first). zustc runs its macros through the toolchain's proc-macro server
    pub fn proc_macro_dylib(&mut self, pm: Node) -> R<PathBuf> {
        let closure = self.normal_closure([pm]);
        let mut outs: BTreeMap<Node, Option<Output>> = BTreeMap::new();
        for &m in &closure {
            let o = self.run(m)?;
            outs.insert(m, o);
        }
        let art = self.host_libs_rustc(&closure, &outs)?;
        art.get(&pm).cloned().ok_or_else(|| format!("`{}` was not built", self.g.pkgs[pm.0].m.name))
    }

    pub(crate) fn into_proc_macro_fallbacks(self) -> impl Fn(Node) -> zust_core::pm::DylibFallback + use<> {
        let graph = self.g.clone();
        let resolution = self.r.clone();
        let outputs = self.done;
        let target = self.target.clone();
        let host = self.host.clone();
        let out = self.out;
        let (release, compiler, jobs, verbose, time) = (self.release, self.compiler, self.jobs, self.verbose, self.time);
        let build = std::sync::Arc::new(move |node| {
            let mut runner = Runner::new(&graph, &resolution, &target, &host, out.clone(), release, compiler, jobs, verbose);
            runner.done = outputs.clone();
            runner.time = time;
            runner.proc_macro_dylib(node)
        });
        move |node| {
            let build = build.clone();
            zust_core::pm::DylibFallback::new(move || build(node))
        }
    }

    /// The host libraries of several proc-macro crates at once (their build scripts first): one graph, built in waves
    pub fn prebuild_proc_macros(&mut self, pms: &[Node]) -> R<()> {
        let closure = self.normal_closure(pms.iter().copied());
        let mut outs: BTreeMap<Node, Option<Output>> = BTreeMap::new();
        for &m in &closure {
            let o = self.run(m)?;
            outs.insert(m, o);
        }
        self.host_libs_rustc(&closure, &outs).map(|_| ())
    }

    /// What a host library rustc built was built from (its size and time if it was not built here)
    pub fn artifact_id(&self, a: &Path) -> String {
        self.ids.borrow().get(a).cloned().unwrap_or_else(|| file_fp(a))
    }

    /// Host artifacts default to level zero even for a release target.
    /// Package overrides take priority over the host build override.
    fn host_opt_level(&self, n: Node) -> R<String> {
        use crate::toml::{get, Value};
        let pkg = &self.g.pkgs[n.0];
        let profile = if self.release { "release" } else { "dev" };
        let lookup = |name: &str| get(&self.g.profiles, &[profile, "package", name, "opt-level"]);
        let value = lookup(&pkg.m.name)
            .or_else(|| if pkg.member { None } else { lookup("*") })
            .or_else(|| get(&self.g.profiles, &[profile, "build-override", "opt-level"]));
        match value {
            None => Ok("0".into()),
            Some(Value::Integer(n @ 0..=3)) => Ok(n.to_string()),
            Some(Value::String(s)) if matches!(s.as_str(), "s" | "z") => Ok(s.clone()),
            _ => Err(format!("invalid opt-level for `{}` in profile `{profile}`", pkg.m.name)),
        }
    }

    fn compile_rustc(&self, n: Node, script: &Path, dir: &Path, closure: &[Node], outs: &BTreeMap<Node, Option<Output>>) -> R<PathBuf> {
        let deps_dir = self.out.join("build").join("deps");
        let art = self.host_libs_rustc(closure, outs)?;
        let pk = &self.g.pkgs[n.0].m;
        let rd = dir.join("rustc");
        mkdir(&rd)?;
        let exe = rd.join("build-script-build");
        let mut c = rustc_command(self.g.pkgs[n.0].member);
        c.args(["--crate-name", "build_script_build", "--edition", &pk.edition, "--crate-type", "bin", "--emit=link", "--cap-lints", "allow"]);
        let da = if self.release { "debug-assertions=off" } else { "debug-assertions=on" };
        c.args(["-C", &format!("opt-level={}", self.host_opt_level(n)?), "-C", da, "-o"]).arg(&exe);
        c.arg("-L").arg(format!("dependency={}", deps_dir.display()));
        for f in &self.r.nodes[&n].features {
            c.args(["--cfg", &format!("feature=\"{f}\"")]);
        }
        let mut deps_fp: Vec<String> = vec![];
        for (e, t) in self.externs(n, DepKind::Build) {
            if let Some(a) = art.get(&t) {
                c.arg("--extern").arg(format!("{e}={}", a.display()));
                deps_fp.push(self.artifact_id(a));
            }
        }
        let (_, mut env) = crate_env(pk, "build_script_build", None);
        env.retain(|(k, _)| k != "OUT_DIR");
        c.envs(env.iter().map(|(k, v)| (k, v))).current_dir(&pk.dir).arg(script);
        // (not again while the command and the package's files are the same)
        let key = hash(&[&rustc_id(), &format!("{c:?}"), &deps_fp.join(","), &self.pkg_src_fp(n)]);
        let kp = rd.join("key");
        if exe.is_file() && std::fs::read_to_string(&kp).is_ok_and(|k| k == key) {
            return Ok(exe);
        }
        run_rustc(c, &format!("the build script of `{} v{}`", pk.name, pk.version))?;
        let _ = zust_core::fsw::write(&kp, key);
        Ok(exe)
    }

    /// Host libraries (dependencies first) as rustc builds them: rlibs, a proc macro as a dylib, each named by a hash
    /// of what it is built from
    fn host_libs_rustc(&self, closure: &[Node], outs: &BTreeMap<Node, Option<Output>>) -> R<BTreeMap<Node, PathBuf>> {
        let deps_dir = self.out.join("build").join("deps");
        mkdir(&deps_dir)?;
        let _lock = lock_file(&deps_dir.join(".rustc-lock"))?;
        let mut art: BTreeMap<Node, PathBuf> = BTreeMap::new();
        // (in waves: those whose dependencies are built, at once, up to the jobs; rustc's processes run side by side)
        let jobs = self.jobs.unwrap_or_else(|| std::thread::available_parallelism().map(|p| p.get()).unwrap_or(1))
            .saturating_sub(self.running.len()).max(1);
        let mut pending: Vec<Node> = closure.to_vec();
        while !pending.is_empty() {
            let in_closure = |t: &Node| closure.contains(t);
            let (ready, rest): (Vec<Node>, Vec<Node>) = pending.iter().partition(|&&m| self.externs(m, DepKind::Normal).iter().all(|(_, t)| !in_closure(t) || art.contains_key(t)));
            if ready.is_empty() {
                return Err(format!("a cycle among the host libraries of `{}`", self.g.pkgs[pending[0].0].m.name));
            }
            pending = rest;
            let mut plans: Vec<HostBuild> = vec![];
            for &m in &ready {
                plans.push(self.plan_host_lib(m, outs, &art, &deps_dir)?);
            }
            // (the builds, a batch of at most `jobs` at once)
            let mut runs: Vec<(usize, Command)> = plans.iter_mut().enumerate().filter_map(|(i, b)| b.cmd.take().map(|c| (i, c))).collect();
            while !runs.is_empty() {
                let batch: Vec<(usize, Command)> = runs.drain(..jobs.min(runs.len())).collect();
                let results: Vec<(usize, R<()>)> = std::thread::scope(|sc| {
                    let hs: Vec<_> = batch
                        .into_iter()
                        .map(|(i, c)| {
                            let what = plans[i].what.clone();
                            sc.spawn(move || (i, run_rustc(c, &what)))
                        })
                        .collect();
                    hs.into_iter().map(|h| h.join().unwrap_or_else(|_| (usize::MAX, Err("rustc: a thread panicked".into())))).collect()
                });
                for (i, r) in results {
                    r?;
                    plans[i].built = true;
                    // (a registry package's library, for the other projects: its name says all it was built from)
                    if let (Some(st), true) = (&self.store, plans[i].shared) {
                        if st.put_files(&host_key(&plans[i].h), &[("lib", &plans[i].file, true)]) {
                            self.stored.set(true);
                        }
                    }
                }
            }
            for b in plans {
                let m = b.m;
                let p = &self.g.pkgs[m.0].m;
                if b.built {
                    let after = src_fp(&p.dir, &self.skip);
                    let (outside, newest) = outside_fp(&b.dep_info, &p.dir);
                    if b.before == after && newest <= b.started {
                        let _ = zust_core::fsw::write(b.file.with_extension("fp"), format!("{}|{outside}", b.before));
                    } else {
                        let _ = std::fs::remove_file(b.file.with_extension("fp"));
                    }
                }
                // (a registry package's sources do not change: its name says what it is. A path package is rebuilt in
                //  place when they do, so its files count too, and those it read outside it but not under the target
                //  directory)
                let id = if self.g.pkgs[m.0].source.is_some() { b.h } else { format!("{}|{}|{}", b.h, src_fp(&p.dir, &self.skip), outside_fp_but(&b.dep_info, &p.dir, Some(&self.out)).0) };
                self.ids.borrow_mut().insert(b.file.clone(), id);
                art.insert(m, b.file);
            }
        }
        self.contents.borrow_mut().save();
        if let (Some(st), true) = (&self.store, self.stored.take()) {
            st.gc(st.max);
        }
        Ok(art)
    }

    /// How host library m is built: its name and file, and the rustc command if it is not fresh
    fn plan_host_lib(&self, m: Node, outs: &BTreeMap<Node, Option<Output>>, art: &BTreeMap<Node, PathBuf>, deps_dir: &Path) -> R<HostBuild> {
        let p = &self.g.pkgs[m.0].m;
        let lib = p.lib.as_ref().ok_or_else(|| format!("`{}` has no library", p.name))?;
        let feats: Vec<String> = self.r.nodes[&m].features.iter().cloned().collect();
        let o = outs.get(&m).cloned().flatten();
        let externs: Vec<(String, PathBuf)> = self.externs(m, DepKind::Normal).into_iter().filter_map(|(e, t)| art.get(&t).map(|a| (e, a.clone()))).collect();
        // (what it is built from: the compiler, the package, its features, what its dependencies were built from,
        //  what its build script gave, and the files that script wrote to OUT_DIR, by content. Nothing of the target
        //  directory: a new target directory, or another project, gives a registry package the same name and rustc
        //  the same command, which a cache in front of rustc (kache, sccache) can serve)
        let deps_fp: Vec<String> = externs.iter().map(|(e, a)| format!("{e}={}", self.artifact_id(a))).collect();
        let (cfgs, env) = crate_env(p, &lib.name, o.as_ref());
        let out_dir = env.iter().find(|(k, _)| k == "OUT_DIR").map(|(_, d)| d.clone());
        let out_fp = out_dir.as_deref().map(|d| self.contents.borrow_mut().dir_fp(Path::new(d))).unwrap_or_default();
        let script_out = format!("{:?}", o.as_ref().map(|o| (&o.cfgs, &o.env)));
        let script_out = match &out_dir {
            Some(d) if !d.is_empty() => script_out.replace(d.as_str(), "$OUT_DIR"),
            _ => script_out,
        };
        // An optimization override must not implicitly toggle debug assertions.
        let opt = format!("opt-level={}", self.host_opt_level(m)?);
        let da = if self.release { "debug-assertions=off" } else { "debug-assertions=on" };
        let h = hash(&[&rustc_id(), &self.g.pkgs[m.0].id, &feats.join(","), &deps_fp.join(","), &script_out, &out_fp, da, &opt]);
        let pm = lib.is_proc_macro();
        let file = deps_dir.join(format!("lib{}-{h}.{}", lib.name, if pm { "so" } else { "rlib" }));
        // (rustc's dep-info: the files it read outside the package, `include_str!("../../shared.txt")`, count too)
        let dep_info = deps_dir.join(format!("{}-{h}.d", lib.name));
        let local_fp = || format!("{}|{}", src_fp(&p.dir, &self.skip), outside_fp(&dep_info, &p.dir).0);
        let registry = self.g.pkgs[m.0].source.is_some();
        let mut fresh = file.is_file() && (registry || local_fp() == std::fs::read_to_string(file.with_extension("fp")).unwrap_or_default());
        // (a registry package's library another project built: the same name is the same file, as the path of the
        //  target directory is remapped. The remapping is of source names, not of values: a library that may keep a
        //  path under the target directory as a string (`env!("OUT_DIR")` outside an `include!`, a `rustc-env` of
        //  its build script naming it) is not shared, as the name leaves that path out)
        let shared = || {
            let target = self.out.to_string_lossy();
            registry && !o.as_ref().is_some_and(|o| o.env.iter().any(|(_, v)| v.contains(&*target))) && !out_dir.as_ref().is_some_and(|_| out_dir_as_value(&p.dir, p.build.as_deref()))
        };
        let shared = self.store.is_some() && !fresh && shared();
        if shared {
            if let Some(st) = &self.store {
                fresh = st.restore_files(&host_key(&h), &[("lib", &file, true)]);
                if fresh && self.time {
                    eprintln!("  {:<12} from the store (rustc)", lib.name);
                }
            }
        }
        let mut b = HostBuild { m, h, file, dep_info, cmd: None, what: format!("`{} v{}`", p.name, p.version), before: String::new(), started: 0, built: false, shared };
        if !fresh {
            let mut c = rustc_command(self.g.pkgs[m.0].member);
            c.args(["--crate-name", &lib.name, "--edition", &lib.edition, "--crate-type", if pm { "proc-macro" } else { "lib" }, "--emit=link,dep-info", "--cap-lints", "allow"]);
            c.args(["-C", &opt, "-C", da, "-C", &format!("metadata={}", b.h), "-C", &format!("extra-filename=-{}", b.h), "--out-dir"]).arg(deps_dir);
            c.arg("-L").arg(format!("dependency={}", deps_dir.display()));
            // (the target directory's path, under which are the OUT_DIR files it includes, as one name: the library
            //  is then the same file in every project, and one from the store fits the dependents built here)
            c.arg(format!("--remap-path-prefix={}=/zago-target", self.out.display()));
            for f in &feats {
                c.args(["--cfg", &format!("feature=\"{f}\"")]);
            }
            if pm {
                c.args(["--extern", "proc_macro"]);
            }
            for (e, a) in &externs {
                c.arg("--extern").arg(format!("{e}={}", a.display()));
            }
            for (k, v) in &cfgs {
                c.args(["--cfg", &match v {
                    Some(v) => format!("{k}=\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\"")),
                    None => k.clone(),
                }]);
            }
            c.envs(env.iter().map(|(k, v)| (k, v))).current_dir(&p.dir).arg(&lib.path);
            // (the sources as they were when rustc started: a file saved while it ran leaves the artifact stale, so
            //  its fingerprint is not written and the next build builds it again)
            // (and the files outside the package that rustc read: none of them saved after it started)
            b.before = src_fp(&p.dir, &self.skip);
            b.started = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
            b.cmd = Some(c);
        }
        Ok(b)
    }
}

/// The key of a host library of rustc in the store, from the hash it is named by
fn host_key(h: &str) -> String {
    zust_core::store::key_of(&["zago-host-1", h])
}

/// A host library to build (host_libs_rustc)
struct HostBuild {
    m: Node,
    /// the hash it is named by
    h: String,
    file: PathBuf,
    dep_info: PathBuf,
    /// rustc's command, if it is not fresh
    cmd: Option<Command>,
    what: String,
    /// (when it was built) the package's files before, and when rustc started
    before: String,
    started: u128,
    built: bool,
    /// it is put in the store when built (a registry package that keeps no path of the target directory)
    shared: bool,
}

/// Whether a package's sources may keep the path of `OUT_DIR` as a value: they name `OUT_DIR` other than in an
/// `include!`, `include_str!` or `include_bytes!` of the same statement (a comment that names it counts too). Not
/// the build script, which is compiled on its own (nor, when it is in a directory of its own, `build/main.rs`, that
/// directory)
fn out_dir_as_value(dir: &Path, script: Option<&Path>) -> bool {
    let mut files = vec![];
    list_files(dir, &mut files, 0);
    let script_dir = script.and_then(Path::parent).filter(|d| *d != dir);
    let of_script = |f: &Path| Some(f) == script || script_dir.is_some_and(|d| f.starts_with(d));
    files.iter().filter(|f| f.extension().is_some_and(|e| e == "rs") && !of_script(f)).any(|f| {
        let Ok(t) = std::fs::read_to_string(f) else { return true };
        t.match_indices("OUT_DIR").any(|(i, _)| {
            let before = &t[..i];
            let inc = ["include!", "include_str!", "include_bytes!"].iter().filter_map(|m| before.rfind(m)).max();
            !inc.is_some_and(|j| !before[j..].contains([';', '}']))
        })
    })
}

/// `CARGO_PKG_*` of a package (what cargo gives rustc and build scripts)
pub fn pkg_env(pk: &Package) -> Vec<(String, String)> {
    let s = |k: &str| toml::get_str(&pk.meta, &[k]).unwrap_or("").to_string();
    let (core, pre) = pk.version.split_once('-').unwrap_or((&pk.version, ""));
    let core = core.split_once('+').map(|x| x.0).unwrap_or(core);
    let mut parts = core.split('.');
    let mut env: Vec<(String, String)> = vec![
        ("CARGO_PKG_NAME".into(), pk.name.clone()),
        ("CARGO_PKG_VERSION".into(), pk.version.clone()),
        ("CARGO_PKG_VERSION_MAJOR".into(), parts.next().unwrap_or("0").into()),
        ("CARGO_PKG_VERSION_MINOR".into(), parts.next().unwrap_or("0").into()),
        ("CARGO_PKG_VERSION_PATCH".into(), parts.next().unwrap_or("0").into()),
        ("CARGO_PKG_VERSION_PRE".into(), pre.split_once('+').map(|x| x.0).unwrap_or(pre).into()),
        ("CARGO_PKG_AUTHORS".into(), pk.meta.get("authors").map(|v| v.str_list().join(":")).unwrap_or_default()),
        ("CARGO_PKG_DESCRIPTION".into(), s("description")),
        ("CARGO_PKG_HOMEPAGE".into(), s("homepage")),
        ("CARGO_PKG_REPOSITORY".into(), s("repository")),
        ("CARGO_PKG_LICENSE".into(), s("license")),
        ("CARGO_PKG_LICENSE_FILE".into(), s("license-file")),
        ("CARGO_PKG_RUST_VERSION".into(), s("rust-version")),
    ];
    let readme = match pk.meta.get("readme") {
        Some(toml::Value::String(r)) => r.clone(),
        _ if pk.dir.join("README.md").is_file() => "README.md".into(),
        _ => String::new(),
    };
    env.push(("CARGO_PKG_README".into(), readme));
    env
}

/// The cfgs and environment of one of a package's crates (lib or bin): cargo's variables, and what its build script
/// gave (`rustc-cfg`, `rustc-env`, `OUT_DIR`)
pub fn crate_env(pk: &Package, crate_name: &str, bs: Option<&Output>) -> (Vec<(String, Option<String>)>, Vec<(String, String)>) {
    let mut env = pkg_env(pk);
    env.push(("CARGO_MANIFEST_DIR".into(), pk.dir.display().to_string()));
    env.push(("CARGO_MANIFEST_PATH".into(), pk.manifest_path.display().to_string()));
    env.push(("CARGO_CRATE_NAME".into(), crate_name.replace('-', "_")));
    let mut cfgs = vec![];
    if let Some(o) = bs {
        env.push(("OUT_DIR".into(), o.out_dir.display().to_string()));
        env.extend(o.env.iter().cloned());
        cfgs = o.cfgs.clone();
    }
    (cfgs, env)
}

/// Package-specific cfgs for library sources compiled by zustc.
pub(crate) fn zustc_library_env(pk: &Pkg, crate_name: &str, bs: Option<&Output>, target: &Target) -> (Vec<(String, Option<String>)>, Vec<(String, String)>) {
    let (mut cfgs, env) = crate_env(&pk.m, crate_name, bs);
    // The baseline x86-64 target has no native 128-bit atomics in zustc. The published
    // portable-atomic crate can use its own fallback without compiling the asm paths.
    if target.triple == "x86_64-unknown-linux-gnu"
        && pk.m.name == "portable-atomic" && pk.m.version.starts_with("1.")
        && pk.source.as_deref().is_some_and(crate::lock::is_registry)
        && !cfgs.iter().any(|(key, value)| key == "portable_atomic_no_asm" && value.is_none())
    {
        cfgs.push(("portable_atomic_no_asm".into(), None));
    }
    (cfgs, env)
}

/// A build script's stdout. `fresh`: it just ran (warnings are printed then)
fn parse(text: &str, pk: &Package, out_dir: &Path, fresh: bool) -> R<Output> {
    let mut o = Output { out_dir: out_dir.to_path_buf(), ..Default::default() };
    let mut errors = vec![];
    for line in text.lines() {
        let (key, val, new) = if let Some(r) = line.strip_prefix("cargo::") {
            match r.split_once('=') {
                Some((k, v)) => (k, v, true),
                None => continue,
            }
        } else if let Some(r) = line.strip_prefix("cargo:") {
            match r.split_once('=') {
                Some((k, v)) => (k, v, false),
                None => continue,
            }
        } else {
            continue;
        };
        match key {
            "rustc-cfg" => o.cfgs.push(match val.split_once('=') {
                Some((k, v)) => (k.trim().to_string(), Some(unquote(v.trim()))),
                None => (val.trim().to_string(), None),
            }),
            "rustc-env" => {
                if let Some((k, v)) = val.split_once('=') {
                    o.env.push((k.to_string(), v.to_string()));
                }
            }
            "warning" => {
                if fresh {
                    eprintln!("warning: {}@{}: {val}", pk.name, pk.version);
                }
            }
            "error" => errors.push(val.to_string()),
            "rerun-if-changed" | "rerun-if-env-changed" | "rustc-check-cfg" => {}
            "rustc-link-lib" | "rustc-link-search" | "rustc-flags" | "rustc-cdylib-link-arg" => o.link.push(format!("{key}={val}")),
            k if k.starts_with("rustc-link-arg") => o.link.push(format!("{key}={val}")),
            "metadata" if new => {
                if let Some((k, v)) = val.split_once('=') {
                    o.metadata.push((k.to_string(), v.to_string()));
                }
            }
            // (the old form: any other key is metadata)
            k if !new => o.metadata.push((k.to_string(), val.to_string())),
            k => return Err(format!("the build script of `{} v{}` printed an unknown instruction `cargo::{k}`", pk.name, pk.version)),
        }
    }
    if !errors.is_empty() {
        return Err(format!("the build script of `{} v{}` failed:\n{}", pk.name, pk.version, errors.join("\n")));
    }
    if fresh {
        let unapplied: Vec<_> = o.link.iter().filter(|directive| {
            static_archive_name(directive).is_none() && library_name(directive).is_none() && native_search(directive).is_none()
        }).map(String::as_str).collect();
        if !unapplied.is_empty() {
            eprintln!("warning: {}@{}: link instructions of its build script are not applied yet: {}", pk.name, pk.version, unapplied.join(", "));
        }
    }
    Ok(o)
}

/// The line between the stamp and the stdout in the `run` file
const RUN_SEP: &str = "--- stdout\n";

/// What a run depends on: the script, its environment, and the files (and variables) its `rerun-if-*` lines name;
/// without them, every file of the package. One line each: `exe <fp>`, `env <fp>`, `all <fp>`, `file <path>\t<fp>`,
/// `var <name>\t<-|=value>` (the value escaped). None: the run cannot be reused, as an input changed after `start` (while
/// it ran), a directory could not be read, or a file it names does not exist (cargo reruns such a script every time)
fn stamp_text(stdout: &str, exe_fp: &str, env_fp: &str, pkg_dir: &Path, skip: &Path, start: u128) -> Option<String> {
    let mut s = format!("exe {exe_fp}\nenv {env_fp}\n");
    let mut files: Vec<PathBuf> = vec![];
    let mut vars: Vec<String> = vec![];
    for line in stdout.lines() {
        let r = line.strip_prefix("cargo::").or_else(|| line.strip_prefix("cargo:"));
        match r.and_then(|r| r.split_once('=')) {
            Some(("rerun-if-changed", p)) => files.push(pkg_dir.join(p)),
            Some(("rerun-if-env-changed", v)) => vars.push(v.to_string()),
            _ => {}
        }
    }
    if files.is_empty() && vars.is_empty() {
        let sc = scan(pkg_dir, Some(skip), false);
        if !sc.complete || sc.newest >= start {
            return None;
        }
        s.push_str(&format!("all {}\n", sc.fp()));
    }
    for f in files {
        let (fp, newest, complete) = if f.is_dir() {
            let sc = scan(&f, None, true);
            (sc.fp(), sc.newest, sc.complete)
        } else {
            (file_fp(&f), mtime(&f).unwrap_or(u128::MAX), f.is_file())
        };
        if !complete || newest >= start {
            return None;
        }
        s.push_str(&format!("file {}\t{fp}\n", f.display()));
    }
    for v in vars {
        s.push_str(&format!("var {v}\t{}\n", var_text(&v)));
    }
    Some(s)
}

fn stamp_fresh(stamp: &str, exe_fp: &str, env_fp: &str, pkg_dir: &Path, skip: &Path) -> bool {
    let mut lines = stamp.lines();
    if lines.next() != Some(&format!("exe {exe_fp}")) || lines.next() != Some(&format!("env {env_fp}")) {
        return false;
    }
    lines.all(|l| {
        if let Some(fp) = l.strip_prefix("all ") {
            crate::fresh::stop();
            return fp == scan(pkg_dir, Some(skip), false).fp();
        }
        if let Some((p, fp)) = l.strip_prefix("file ").and_then(|r| r.split_once('\t')) {
            let p = crate::fresh::observe(Path::new(p));
            if p.is_dir() {
                crate::fresh::stop();
            }
            return if p.is_dir() { scan(p, None, true).fp() } else { file_fp(p) } == fp;
        }
        if let Some((v, val)) = l.strip_prefix("var ").and_then(|r| r.split_once('\t')) {
            return var_text(v) == val;
        }
        false
    })
}

/// A variable's value for the stamp (var_value)
fn var_text(name: &str) -> String {
    var_value(std::env::var_os(name).as_deref())
}

/// `-` when it is not set; `=` and the value with `\`, newlines and tabs escaped; `~` and its bytes in hex when it is
/// not UTF-8 (so no two values give one text)
fn var_value(v: Option<&std::ffi::OsStr>) -> String {
    match v.map(|v| (v.to_str(), v)) {
        None => "-".into(),
        Some((Some(v), _)) => format!("={}", v.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t")),
        Some((None, raw)) => format!("~{}", raw.as_encoded_bytes().iter().map(|b| format!("{b:02x}")).collect::<String>()),
    }
}

/// An exclusive lock on a build directory (released when the file is dropped)
fn lock_dir(dir: &Path) -> R<std::fs::File> {
    lock_file(&dir.join("lock"))
}

/// An exclusive lock on the file p, made if missing (released when the file is dropped)
pub(crate) fn lock_file(p: &Path) -> R<std::fs::File> {
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(p).map_err(|e| format!("{}: {e}", p.display()))?;
    f.lock().map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(f)
}

/// The value of a `rustc-cfg` `key="value"`: a string literal (`\"` and `\\` unescaped), or the text as it is
fn unquote(v: &str) -> String {
    let Some(inner) = v.strip_prefix('"').and_then(|r| r.strip_suffix('"')) else { return v.to_string() };
    let mut out = String::with_capacity(inner.len());
    let mut it = inner.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('0') => out.push('\0'),
                Some(x) => out.push(x),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// A file's size and modification time ("-" when it does not exist)
/// The files rustc's dep-info (`--emit=dep-info`) lists outside the package's directory, with their sizes and times
fn outside_fp(dep_info: &Path, pkg_dir: &Path) -> (String, u128) {
    outside_fp_but(dep_info, pkg_dir, None)
}

/// outside_fp, without the files under `but` (OUT_DIRs: their contents count elsewhere)
fn outside_fp_but(dep_info: &Path, pkg_dir: &Path, but: Option<&Path>) -> (String, u128) {
    let Ok(t) = std::fs::read_to_string(dep_info) else { return (String::new(), 0) };
    let dir = std::fs::canonicalize(pkg_dir).unwrap_or_else(|_| pkg_dir.to_path_buf());
    let mut v: Vec<String> = vec![];
    // (and the newest modification time among them)
    let mut newest = 0;
    // (each file it read is a line `path:` of its own, spaces written `\ `)
    for l in t.lines() {
        let Some(f) = l.strip_suffix(':') else { continue };
        let f = f.replace("\\ ", " ");
        let fp = Path::new(&f);
        let real = std::fs::canonicalize(fp).unwrap_or_else(|_| fp.to_path_buf());
        if real.starts_with(&dir) || real.starts_with(pkg_dir) || but.is_some_and(|b| fp.starts_with(b) || real.starts_with(b)) {
            continue;
        }
        v.push(format!("{f}={}", file_fp(fp)));
        newest = newest.max(mtime(fp).unwrap_or(0));
    }
    (v.join(","), newest)
}

fn file_fp(p: &Path) -> String {
    match std::fs::metadata(p) {
        Ok(m) => format!("{}:{}", m.len(), mtime(p).unwrap_or(0)),
        Err(_) => "-".into(),
    }
}

/// Files' contents by hash, remembered by path, size and modification time (`build/content-hashes`), so that a file
/// is read again only when it changed
struct Contents {
    path: PathBuf,
    loaded: bool,
    dirty: bool,
    /// path → (size, mtime, hash of the contents)
    map: BTreeMap<PathBuf, (u64, u128, String)>,
}

impl Contents {
    fn new(path: PathBuf) -> Self {
        Contents { path, loaded: false, dirty: false, map: BTreeMap::new() }
    }

    /// A file's size and the hash of its contents ("-" if it cannot be read)
    fn fp(&mut self, p: &Path) -> String {
        if !self.loaded {
            self.loaded = true;
            for l in std::fs::read_to_string(&self.path).unwrap_or_default().lines() {
                let mut it = l.splitn(4, '\t');
                if let (Some(n), Some(t), Some(h), Some(f)) = (it.next(), it.next(), it.next(), it.next()) {
                    if let (Ok(n), Ok(t)) = (n.parse(), t.parse()) {
                        self.map.insert(PathBuf::from(f), (n, t, h.to_string()));
                    }
                }
            }
        }
        let Ok(m) = std::fs::metadata(p) else { return "-".into() };
        let (n, t) = (m.len(), mtime(p).unwrap_or(0));
        if let Some((n0, t0, h)) = self.map.get(p) {
            if (*n0, *t0) == (n, t) {
                return format!("{n}:{h}");
            }
        }
        let Ok(b) = std::fs::read(p) else { return "-".into() };
        let h = hash_bytes(&b);
        self.map.insert(p.to_path_buf(), (n, t, h.clone()));
        self.dirty = true;
        format!("{n}:{h}")
    }

    /// The files under a directory: each one's path relative to it and its contents
    fn dir_fp(&mut self, dir: &Path) -> String {
        let mut files = vec![];
        list_files(dir, &mut files, 0);
        files.sort();
        let parts: Vec<String> = files.iter().map(|f| format!("{} {}", f.strip_prefix(dir).unwrap_or(f).display(), self.fp(f))).collect();
        hash(&parts.iter().map(String::as_str).collect::<Vec<_>>())
    }

    /// Write the table if it gained entries (those of files that are gone are dropped)
    fn save(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        self.map.retain(|f, _| f.is_file());
        let mut t = String::new();
        for (f, (n, m, h)) in &self.map {
            if let Some(f) = f.to_str().filter(|f| !f.contains('\n')) {
                t.push_str(&format!("{n}\t{m}\t{h}\t{f}\n"));
            }
        }
        let _ = zust_core::fsw::replace(self.path.with_extension("tmp"), &self.path, t);
    }
}

/// Every file under a directory (symbolic links to directories are not followed)
fn list_files(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if depth < 64 {
                list_files(&e.path(), out, depth + 1);
            }
        } else {
            out.push(e.path());
        }
    }
}

/// FNV-1a over bytes, 8 at a time, as 16 hex digits
fn hash_bytes(b: &[u8]) -> String {
    let mut h: u64 = 0xcbf29ce484222325 ^ b.len() as u64;
    let mut ch = b.chunks_exact(8);
    for c in &mut ch {
        h = (h ^ u64::from_le_bytes(c.try_into().unwrap())).wrapping_mul(0x100000001b3).rotate_left(23);
    }
    for &x in ch.remainder() {
        h = (h ^ x as u64).wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn mtime(p: &Path) -> Option<u128> {
    std::fs::metadata(p).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_nanos())
}

/// The files under a directory: each one's path, size and modification time; the newest time (of the files and the
/// directories); whether every directory could be read
struct Scan {
    entries: Vec<String>,
    newest: u128,
    complete: bool,
}

impl Scan {
    fn fp(&self) -> String {
        hash(&self.entries.iter().map(String::as_str).collect::<Vec<_>>())
    }
}

/// A package's files (skip: the target directory, also `target/` and hidden directories), or every file under a
/// directory a script names (`hidden`: hidden ones too)
fn scan(dir: &Path, skip: Option<&Path>, hidden: bool) -> Scan {
    let mut sc = Scan { entries: vec![], newest: 0, complete: true };
    let skip = skip.map(crate::manifest::normalize);
    walk(dir, skip.as_deref(), hidden, &mut sc, &mut vec![]);
    sc
}

/// Every file of a package, for the cache keys of rustc's builds
fn src_fp(dir: &Path, skip: &Path) -> String {
    scan(dir, Some(skip), false).fp()
}

/// (active: the directories being walked, resolved: a symlink back to one of them is not walked again)
fn walk(dir: &Path, skip: Option<&Path>, hidden: bool, sc: &mut Scan, active: &mut Vec<PathBuf>) {
    let real = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if active.contains(&real) {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        sc.complete = false;
        return;
    };
    active.push(real);
    // (a directory's own time too: a file removed while a script ran changes only that)
    sc.newest = sc.newest.max(mtime(dir).unwrap_or(0));
    let mut es: Vec<PathBuf> = vec![];
    for e in rd {
        match e {
            Ok(e) => es.push(e.path()),
            Err(_) => sc.complete = false,
        }
    }
    es.sort();
    for e in es {
        let name = e.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if e.is_dir() {
            let pruned = skip.is_some() && (name == "target" || skip.is_some_and(|s| crate::manifest::normalize(&e) == s));
            if !pruned && (hidden || !name.starts_with('.')) {
                walk(&e, skip, hidden, sc, active);
            }
        } else {
            let t = mtime(&e).unwrap_or(0);
            sc.newest = sc.newest.max(t);
            sc.entries.push(format!("{} {}", e.display(), file_fp(&e)));
        }
    }
    active.pop();
}

/// FNV-1a over the parts, as 16 hex digits
pub fn hash(parts: &[&str]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for p in parts {
        for b in p.bytes().chain([0xff]) {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    format!("{h:016x}")
}

/// rustc as cargo runs it: through `RUSTC_WRAPPER` (sccache, kache: `wrapper rustc args`), and for a member of the
/// workspace also through `RUSTC_WORKSPACE_WRAPPER`, inside `RUSTC_WRAPPER` when both are set
fn rustc_command(member: bool) -> Command {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
    let mut chain: Vec<std::ffi::OsString> = vec![];
    chain.extend(var("RUSTC_WRAPPER"));
    if member {
        chain.extend(var("RUSTC_WORKSPACE_WRAPPER"));
    }
    chain.push(rustc().into());
    let mut c = Command::new(&chain[0]);
    c.args(&chain[1..]);
    c
}

/// What selects the rustc a build script is given (rustc()): `RUSTC`, or rustup's `rustc`
fn rustc_selected() -> String {
    std::env::var("RUSTC").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "rustc".into())
}

/// `RUSTC`, or the toolchain's own rustc as the directory zago runs in selects it. rustup's `rustc` is a proxy that
/// picks the toolchain from the directory it runs in, and zago runs rustc in each package's directory: a registry
/// package with a `rust-toolchain.toml` of its own (convert_case 0.10 pins 1.83.0) would get that toolchain, which
/// cannot read the rlibs the others wrote. Under cargo the rustup proxy puts the toolchain's `bin` first on the PATH,
/// so every rustc cargo starts is that one; the path in the sysroot does the same here
fn rustc() -> String {
    static RUSTC: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    RUSTC
        .get_or_init(|| {
            if let Some(r) = std::env::var("RUSTC").ok().filter(|s| !s.is_empty()) {
                return r;
            }
            let out = Command::new("rustc").args(["--print", "sysroot"]).stderr(std::process::Stdio::null()).output();
            let root = out.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
            let exe = root.map(|r| Path::new(&r).join("bin").join("rustc")).filter(|p| p.is_file());
            exe.map(|p| p.display().to_string()).unwrap_or_else(|| "rustc".into())
        })
        .clone()
}

/// Which rustc builds the host libraries and scripts (`rustc -vV`, hashed): a part of their cache keys, so a new
/// toolchain, also at the same path, builds them again
fn rustc_id() -> String {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        let out = Command::new(rustc()).arg("-vV").output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        hash(&[&rustc(), &out])
    })
    .clone()
}

fn run_rustc(mut c: Command, what: &str) -> R<()> {
    let o = c.output().map_err(|e| format!("rustc ({what}): {e}"))?;
    if !o.status.success() {
        let mut message = format!("rustc could not compile {what} ({})", o.status);
        if !o.stderr.is_empty() {
            message.push_str(":\n");
            message.push_str(&tail(&String::from_utf8_lossy(&o.stderr)));
        }
        return Err(message);
    }
    Ok(())
}

fn mkdir(d: &Path) -> R<()> {
    std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))
}

/// The last lines of a process's output
fn tail(s: &str) -> String {
    let lines: Vec<&str> = s.lines().collect();
    lines[lines.len().saturating_sub(40)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn out_dir_kept_as_a_value() {
        let d = std::env::temp_dir().join(format!("zago-outdir-{}", std::process::id()));
        let case = |src: &str| {
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(d.join("src")).unwrap();
            std::fs::write(d.join("src/lib.rs"), src).unwrap();
            // (the build script names it, as it reads it)
            std::fs::write(d.join("build.rs"), "fn main() { let _ = std::env::var(\"OUT_DIR\"); }\n").unwrap();
            out_dir_as_value(&d, Some(&d.join("build.rs")))
        };
        assert!(!case("pub fn f() {}\n"));
        assert!(!case("include!(concat!(env!(\"OUT_DIR\"), \"/a.rs\"));\n"));
        assert!(!case("include!(concat!(\n    env!(\"OUT_DIR\"),\n    \"/a.rs\"\n));\nstatic S: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/b\"));\n"));
        assert!(case("pub const DIR: &str = env!(\"OUT_DIR\");\n"));
        assert!(case("include!(concat!(env!(\"OUT_DIR\"), \"/a.rs\"));\npub fn dir() -> &'static str { env!(\"OUT_DIR\") }\n"));
        assert!(case("fn f() { let _ = include_str!(\"x\"); }\nfn g() -> Option<&'static str> { option_env!(\"OUT_DIR\") }\n"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn cfg_values_and_watched_variables() {
        assert_eq!(unquote("\"a\\\"b\""), "a\"b");
        assert_eq!(unquote("\"plain\""), "plain");
        assert_eq!(unquote("bare"), "bare");
        // (a value with a newline stays one line of the stamp; unset, empty and a value that is not UTF-8 all differ)
        let t = var_value(Some(std::ffi::OsStr::new("two\nlines\tand\\")));
        assert_eq!(t, "=two\\nlines\\tand\\\\");
        assert_eq!(var_value(None), "-");
        assert_eq!(var_value(Some(std::ffi::OsStr::new(""))), "=");
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            assert_eq!(var_value(Some(std::ffi::OsStr::from_bytes(b"a\xff"))), "~61ff");
        }
    }

    #[test]
    fn a_symlink_back_to_a_directory_is_walked_once() {
        let d = std::env::temp_dir().join(format!("zago-loop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("a")).unwrap();
        std::fs::write(d.join("a/f.txt"), "x").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&d, d.join("a/up")).unwrap();
            std::os::unix::fs::symlink(&d, d.join("a/up2")).unwrap();
        }
        let sc = scan(&d, None, false);
        assert!(sc.complete);
        assert_eq!(sc.entries.len(), 1, "{:?}", sc.entries);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_run_whose_input_changed_is_not_kept() {
        let d = std::env::temp_dir().join(format!("zago-stamp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("cfg/.hidden")).unwrap();
        std::fs::write(d.join("schema.txt"), "v1").unwrap();
        std::fs::write(d.join("cfg/.hidden/x"), "a").unwrap();
        let stdout = "cargo:rerun-if-changed=schema.txt\ncargo:rerun-if-changed=cfg\n";
        // (started after the files were written: kept; started before (they changed while it ran): not)
        let later = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() + 1;
        let stamp = stamp_text(stdout, "e", "v", &d, Path::new("/nonexistent"), later).expect("kept");
        assert!(stamp_fresh(&stamp, "e", "v", &d, Path::new("/nonexistent")));
        assert!(stamp_text(stdout, "e", "v", &d, Path::new("/nonexistent"), 0).is_none());
        // (a hidden file inside a watched directory counts)
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(d.join("cfg/.hidden/x"), "bb").unwrap();
        assert!(!stamp_fresh(&stamp, "e", "v", &d, Path::new("/nonexistent")));
        // (a watched file that does not exist: never kept)
        assert!(stamp_text("cargo:rerun-if-changed=missing.txt\n", "e", "v", &d, Path::new("/nonexistent"), later).is_none());
        // (a file of a watched directory removed while it ran: the directory's time says so)
        std::fs::create_dir_all(d.join("data")).unwrap();
        std::fs::write(d.join("data/schema.txt"), "v1").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let start = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::remove_file(d.join("data/schema.txt")).unwrap();
        assert!(stamp_text("cargo:rerun-if-changed=data\n", "e", "v", &d, Path::new("/nonexistent"), start).is_none());
        assert!(stamp_text("", "e", "v", &d, Path::new("/nonexistent"), start).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }
}
