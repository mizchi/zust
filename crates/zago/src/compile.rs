//! `zago build`: the packages the selected members need on the target side, as one zustc workspace
//! (`Session::build_workspace`): a library per package in dependency order, then the members' binaries.
//!
//! Build scripts run first (build_script.rs); their cfgs and environment, and cargo's `CARGO_PKG_*`, go to each
//! crate. A proc-macro dependency is a stub library (proc_macro_stub.rs): using one of its macros is an error
//! (mizchi/zust#29). A renamed dependency (`common = { package = "crypto-common" }`) is the library under another
//! name in its dependent alone (CrateSpec::aliases, rustc's `--extern common=..`). Packages that export the same
//! library name get unique workspace names, with aliases for Cargo's dependency names.

use crate::build_script::{self, Compiler, Runner};
use crate::proc_macro_stub;
use crate::metadata::extern_name;
use crate::platform::Target;
use crate::resolve::{self, Graph, Mode, Node, Opts};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use zust_core::pm::{Artifact, Kind};
use zust_core::session::{CrateCheck, CrateSpec, Options, Session, WorkspaceInputs, parse_edition};
use zust_core::store::{self, Store};

type R<T> = Result<T, String>;

#[derive(Clone, Debug, Default)]
pub struct BuildOpts {
    pub release: bool,
    pub target: Option<String>,
    pub features: Vec<String>,
    pub all_features: bool,
    pub no_default: bool,
    /// only these binaries (all of the selected packages' when empty)
    pub bins: Vec<String>,
    pub jobs: Option<usize>,
    pub verbose: bool,
    pub time: bool,
    pub no_cache: bool,
    /// `--build-script-compiler`
    pub bs_compiler: Compiler,
    /// `--proc-macro-compiler`
    pub pm_compiler: Compiler,
    /// `zago test`: also the selected packages' test crates (their lib's and bins' unit tests, their integration
    /// tests), with the dev-dependencies
    pub test: bool,
    /// `zago test --lib` / `--bin x` / `--test x` ..: only the test crates whose label contains one of these
    /// (`(lib)`, `(bin x)`, `(test x)`; empty: every one)
    pub test_targets: Vec<String>,
    /// The process exits after the call (zago's own commands): its session's memory is left to the exit
    /// (Options::exits_after)
    pub exits_after: bool,
}

pub struct Built {
    pub out_dir: PathBuf,
    /// (binary name, executable)
    pub bins: Vec<(String, PathBuf)>,
    /// `zago test`'s test executables
    pub tests: Vec<crate::test_runner::TestExe>,
    pub crates: Vec<CrateSpec>,
}

/// The packages a command works on, as cargo chooses them: a member's own manifest selects that member; the root
/// manifest of a workspace selects its default members (`default-members`, else the root package, else every member)
pub fn selection(g: &Graph) -> Vec<usize> {
    if !g.packages.is_empty() {
        return g.packages.clone();
    }
    match g.root {
        Some(r) if crate::manifest::normalize(&g.pkgs[r].m.dir) != g.ws_dir => vec![r],
        _ => g.default_members.clone(),
    }
}

/// The target directory (`CARGO_TARGET_DIR`, relative to where zago runs, else the workspace's `target/`), absolute:
/// build scripts and rustc run in other directories
pub fn target_dir(g: &Graph) -> PathBuf {
    let d = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from).unwrap_or_else(|| g.ws_dir.join("target"));
    if d.is_absolute() {
        d
    } else {
        std::env::current_dir().map(|c| c.join(&d)).unwrap_or(d)
    }
}

pub fn out_dir(g: &Graph, o: &BuildOpts) -> PathBuf {
    let mut d = target_dir(g).join("zust");
    if let Some(t) = &o.target {
        d = d.join(t);
    }
    d.join(if o.release { "release" } else { "debug" })
}

/// Keep the workspace stamp, objects and linked outputs together across feature
/// switches. Include the selected crates (which affect which bodies are
/// reachable) and dependency features, including those from dev-dependencies.
/// The directory only selects a cache. Session still validates every input.
pub(crate) fn workspace_dir(out: &Path, crates: &[CrateSpec]) -> PathBuf {
    let mut h = DefaultHasher::new();
    for c in crates {
        c.name.hash(&mut h);
        c.lib.hash(&mut h);
        c.test.hash(&mut h);
        c.features.hash(&mut h);
    }
    out.join(".zago-units").join(format!("{:016x}", h.finish()))
}

/// Under the profile lock, keep the current configuration and up to three
/// others. Only prune our own cache directories. The public binaries and
/// build script and proc-macro outputs live outside this directory.
fn prepare_workspace(units: &Path, seed: &[CrateSpec]) {
    if units.exists() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(units.parent().unwrap()) else { return };
    let mut caches: Vec<_> = entries.flatten().filter_map(|entry| {
        let name = entry.file_name();
        let name = name.to_str()?;
        if name.len() != 16 || !name.bytes().all(|b| b.is_ascii_hexdigit()) || !entry.file_type().ok()?.is_dir() {
            return None;
        }
        Some((entry.metadata().ok()?.modified().ok()?, entry.path()))
    }).collect();
    caches.sort_unstable_by(|a, b| b.cmp(a));
    for (_, path) in caches.iter().skip(3) {
        let _ = std::fs::remove_dir_all(path);
    }
    if seed.is_empty() || std::fs::create_dir(units).is_err() {
        return;
    }
    // Start with a successful build's per-crate cache. These files are replaced,
    // never modified in place. Session checks their keys as usual. Never inherit
    // the whole-workspace stamp or binaries.
    let Some((_, previous)) = caches.iter().take(3).find(|(_, p)| WorkspaceInputs::can_seed_libraries(p)) else { return };
    for c in seed {
        seed_library(previous, units, &c.name);
    }
}

/// Seed only replace-on-write, fingerprinted per-crate files. Never
/// copy the workspace stamp, executable or build script output.
pub(crate) fn seed_library(previous: &Path, units: &Path, name: &str) {
    let link = |ext: &str| {
        let file = format!("{name}.{ext}");
        std::fs::hard_link(previous.join(&file), units.join(file))
    };
    // BodyRecord validates each dependency's interface and replaces the
    // file on write. Seed it alongside the functions compiled with it.
    for ext in ["cache", "prep", "load", "bodies"] {
        let _ = link(ext);
    }
    if link("o").is_ok() && link("fp").is_ok() {
        let _ = link("fp2");
    }
}

#[cfg(unix)]
fn already_published(src: &Path, dst: &Path) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let a = std::fs::metadata(src)?;
    Ok(std::fs::symlink_metadata(dst).is_ok_and(|b| (a.dev(), a.ino()) == (b.dev(), b.ino())))
}

/// Publish the selected binary at its usual path, including on a cache hit.
/// The profile lock covers the temporary name and replacement. Never copy
/// over the previous binary in place: it may still belong to another build.
fn publish_binary(src: &Path, dst: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    if already_published(src, dst)? {
        return Ok(());
    }
    let tmp = dst.parent().unwrap().join(".zago-units/publish.tmp");
    let _ = std::fs::remove_file(&tmp);
    if std::fs::hard_link(src, &tmp).is_err() {
        std::fs::copy(src, &tmp)?;
    }
    let result = std::fs::rename(&tmp, dst);
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}

/// The workspace for zustc (also written by `-v`, in the format of `zustc build`)
pub fn plan(g: &Graph, o: &BuildOpts) -> R<Vec<CrateSpec>> {
    plan_labeled(g, o).map(|p| p.0)
}

/// plan, and each test crate: its index in the crates, its label (`pkg (lib)`, `pkg (bin x)`, `pkg (test x)`), and
/// whether it has the harness (`harness = false`: no)
pub fn plan_labeled(g: &Graph, o: &BuildOpts) -> R<(Vec<CrateSpec>, Vec<(usize, String, bool, String)>)> {
    plan_keeping(g, o, None, false)
}

/// The plan of a check from an editor (zust-analyzer): plan_labeled, with the crates' own errors kept as `zago check`
/// keeps them, (crate, error)
pub fn plan_for_check(g: &Graph, o: &BuildOpts) -> R<(Vec<CrateSpec>, Vec<(usize, String, bool, String)>, Vec<(String, String)>)> {
    let mut errs = vec![];
    let (crates, labels) = plan_keeping(g, o, Some(&mut errs), false)?;
    Ok((crates, labels, errs))
}

/// plan_labeled; with `errs` (a check), a crate the proc-macro stubs' check cannot read, or that uses a stub's
/// macro, is not an error of the plan but the crate's own: (crate, error) in errs
/// The `proc_macro` crate outside a procedural macro (its API, every function of which panics but `is_available`)
const PROC_MACRO_API: &str = include_str!("proc_macro_api.rs.in");

/// Whether a crate's root writes `extern crate proc_macro;` (by zustc's tokens: not in a comment or a string)
fn uses_proc_macro(root: &Path) -> bool {
    let Ok(src) = std::fs::read_to_string(crate::fresh::observe(root)) else { return false };
    if !src.contains("proc_macro") {
        return false;
    }
    let toks = zust_core::lexer::tokenize(src.as_bytes());
    let t = |k: usize| toks.get(k).map_or("", |x| &src[x.1..x.2]);
    (0..toks.len()).any(|k| t(k) == "extern" && t(k + 1) == "crate" && t(k + 2) == "proc_macro")
}

fn worker_stamp(stamp: &Path, configuration: &impl Hash) -> Option<(String, WorkspaceInputs)> {
    let (header, inputs) = WorkspaceInputs::read_stamp(crate::fresh::observe(stamp))?;
    crate::fresh::sources(&inputs);
    let (key, exports) = header.split_once('\t')?;
    (key == inputs.fingerprint(configuration)).then(|| (exports.to_owned(), inputs))
}

/// ListMacros omits derive helpers. Reuse the scan on a fresh build,
/// including for dylibs built by rustc. Both the source and the cfg
/// inputs must match before the stored pairs can be used.
fn derive_helpers(stub: &Path, src: &str, features: &BTreeSet<String>, cfgs: &[(String, Option<String>)], debug: bool, cache: bool) -> Vec<(String, String)> {
    if !src.contains("attributes") {
        return vec![];
    }
    let stamp = stub.with_extension("helpers");
    let configuration = ("derive helpers 2", src, features, cfgs, debug);
    if cache && let Some((pairs, _)) = worker_stamp(&stamp, &configuration)
        && let Some(helpers) = pairs.split_ascii_whitespace().map(|pair| {
            let (name, attr) = pair.split_once(':')?;
            Some((name.to_owned(), attr.to_owned()))
        }).collect::<Option<Vec<_>>>()
    {
        return helpers;
    }
    let cfg = zust_core::cfg::CfgSet { features: features.iter().cloned().collect(), cfgs: cfgs.to_vec(), debug_assertions: debug, ..Default::default() };
    let stripped = zust_core::cfg::strip(src, &cfg);
    let helpers = proc_macro_stub::macros_of(stripped.as_deref().unwrap_or(src)).helpers;
    if cache {
        let inputs = WorkspaceInputs::default();
        let key = inputs.fingerprint(&configuration);
        let pairs = helpers.iter().map(|(name, attr)| format!("{name}:{attr}")).collect::<Vec<_>>().join(" ");
        inputs.write_stamp(&stamp, format!("{key}\t{pairs}"));
    }
    helpers
}

fn worker_artifact(path: &Path, exports: &str) -> Artifact {
    let macros = exports.split_ascii_whitespace().map(|export| {
        let (name, kind) = Kind::parse_worker_export(export);
        (name.to_owned(), kind)
    }).collect();
    Artifact::Worker { path: path.to_owned(), macros, fallback: None }
}

/// Unlike the target-local stamp, the shared stamp needs to detect files copied with unchanged timestamps.
fn shared_worker_fingerprint(inputs: &WorkspaceInputs, configuration: &str) -> Option<String> {
    let mut hasher = DefaultHasher::new();
    configuration.hash(&mut hasher);
    for file in &inputs.files {
        file.hash(&mut hasher);
        match std::fs::read(file) {
            Ok(bytes) => Some(bytes).hash(&mut hasher),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None::<Vec<u8>>.hash(&mut hasher),
            Err(_) => return None,
        }
    }
    inputs.env.hash(&mut hasher);
    Some(format!("{:016x}", hasher.finish()))
}

struct SharedWorker<'a> {
    store: &'a Store,
    key: String,
    /// A store entry has the executable and a stamp containing only stable inputs.
    stamp: PathBuf,
    executable: PathBuf,
}

impl<'a> SharedWorker<'a> {
    fn new(store: &'a Store, opts: &Options, crates: &[CrateSpec], spec: &CrateSpec, dir: &Path) -> Self {
        let plan: Vec<_> = crates.iter().chain([spec]).cloned().map(|mut c| {
            // A worker that actually reads OUT_DIR is kept local when it is built.
            for (name, value) in &mut c.env {
                if name == "OUT_DIR" {
                    value.clear();
                }
            }
            c
        }).collect();
        let compiler = WorkspaceInputs { files: vec![PathBuf::from("/proc/self/exe")], env: vec![] };
        let configuration = compiler.fingerprint(&(opts.backend_id(), opts.opt, plan));
        Self {
            store,
            key: store::key_of(&["zago-worker-1", &configuration]),
            stamp: dir.join("worker.shared.inputs"),
            executable: dir.join("worker.shared"),
        }
    }

    fn restore(&self, worker: &Path, stamp: &Path, stub: &Path, configuration: u64) -> Option<Artifact> {
        let result = self.restore_inner(worker, stamp, stub, configuration);
        let _ = std::fs::remove_file(&self.executable);
        let _ = std::fs::remove_file(&self.stamp);
        result
    }

    fn restore_inner(&self, worker: &Path, stamp: &Path, stub: &Path, configuration: u64) -> Option<Artifact> {
        let started = std::time::SystemTime::now();
        if !self.store.restore_files(&self.key, &[("worker", &self.executable, true), ("inputs", &self.stamp, true)]) {
            return None;
        }
        let (header, mut inputs) = WorkspaceInputs::read_stamp(&self.stamp)?;
        let (key, exports) = header.split_once('\t')?;
        if shared_worker_fingerprint(&inputs, &self.key).as_deref() != Some(key) {
            self.store.discard(&self.key);
            return None;
        }
        if !inputs.unchanged_since(started, &[]) {
            return None;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&self.executable, std::fs::Permissions::from_mode(0o755)).ok()?;
        }
        if !stub.is_file() {
            std::fs::write(stub, "").ok()?;
        }
        std::fs::rename(&self.executable, worker).ok()?;
        inputs.files.extend([PathBuf::from("/proc/self/exe"), worker.to_owned(), stub.to_owned()]);
        if !inputs.normalize() {
            return None;
        }
        let local_key = inputs.fingerprint(&configuration);
        if !inputs.unchanged_since(started, &[worker, stub]) {
            return None;
        }
        inputs.write_stamp(stamp, format!("{local_key}\t{exports}"));
        Some(worker_artifact(worker, exports))
    }

    fn put(&self, worker: &Path, inputs: WorkspaceInputs, exports: &str, loaded_at: std::time::SystemTime) {
        let Some(key) = shared_worker_fingerprint(&inputs, &self.key) else { return };
        if !inputs.unchanged_since(loaded_at, &[]) {
            return;
        }
        inputs.write_stamp(&self.stamp, format!("{key}\t{exports}"));
        if self.store.put_files(&self.key, &[("worker", worker, true), ("inputs", &self.stamp, true)]) {
            self.store.gc(self.store.max);
        }
        let _ = std::fs::remove_file(&self.stamp);
    }
}

// Keep release cfg and arithmetic semantics for host tools. The worker
// runs only during compilation, so prefer fast code generation even when
// emitting optimized code for the application.
fn worker_options(o: &BuildOpts, deps: Option<&Store>) -> Options {
    let mut opts = Options {
        backend: native_backend(), prefer_minclif: true, no_cache: o.no_cache, opt: o.release, store: deps.cloned(), ..Options::default()
    };
    if let Some(jobs) = o.jobs {
        opts.jobs = jobs;
    }
    opts
}

fn worker_dir(bs: &Runner<'_>, pm: Node, name: &str) -> PathBuf {
    let package = &bs.g.pkgs[pm.0].m;
    let mut key = DefaultHasher::new();
    (&package.dir, &package.version).hash(&mut key);
    bs.out.join("proc-macro-workers").join(format!("{name}-{:016x}", key.finish()))
}

fn worker_configuration(opts: &Options, crates: &[CrateSpec], spec: &CrateSpec) -> u64 {
    let mut configuration = DefaultHasher::new();
    ("worker inputs 4", opts.backend_id(), opts.opt, crates, spec).hash(&mut configuration);
    configuration.finish()
}

struct WorkerSource {
    entries: Vec<proc_macro_stub::WorkerEntry>,
    map: zust_core::srcmap::SrcMap,
    env: Vec<(String, Option<String>)>,
    source_out_dir: bool,
    nested_workers: Vec<PathBuf>,
}

fn write_worker_sources(
    dir: &Path, opts: &Options, crates: &mut Vec<CrateSpec>, mut spec: CrateSpec, fresh: bool, shared: bool,
) -> R<WorkerSource> {
    let stub = dir.join("stub.rs");
    let mut cfg = opts.cfg_of(&spec.features, &spec.cfgs, &spec.env);
    cfg.edition = spec.edition.unwrap_or(opts.edition);
    cfg.crate_name = Some(spec.name.clone());
    let ((source, env), source_out_dir) = zust_core::cfg::recording_out_dir_read(fresh, || zust_core::cfg::recording_env_reads(|| {
        let (src, map) = zust_core::srcmap::load_crate_keeping_externs(&spec.root, &spec.display, &cfg)?;
        let (text, entries) = proc_macro_stub::worker_input(&src, &cfg)?;
        Ok::<_, String>((text, entries, map))
    }));
    let (mut text, entries, map) = source?;
    text.push_str("\nfn __zpm_dispatch(name: &str, input: proc_macro::TokenStream, attr: proc_macro::TokenStream) -> proc_macro::TokenStream {\n    match name {\n");
    for entry in &entries {
        let args = if entry.kind == Kind::Attr { "attr, input" } else { "input" };
        text.push_str(&format!("        {:?} => crate::{}({args}),\n", entry.kind.worker_export(&entry.name), entry.function));
    }
    // Use the compiler's explicit entry point so a macro can export `main`.
    text.push_str("        _ => panic!(\"unknown proc macro requested by the compiler\"),\n    }\n}\n#[zust_test_entry]\nfn __zust_test_entry() { proc_macro::__zpm_run(__zpm_dispatch); }\n");
    let root = dir.join("main.rs");
    if std::fs::read_to_string(&root).ok().as_deref() != Some(&text) {
        std::fs::write(&root, text).map_err(|e| format!("{}: {e}", root.display()))?;
    }
    if !stub.is_file() {
        std::fs::write(&stub, "").map_err(|e| format!("{}: {e}", stub.display()))?;
    }
    let shim = include_str!("proc_macro_worker.rs.in");
    let shim_root = dir.join("proc_macro.rs");
    if std::fs::read_to_string(&shim_root).ok().as_deref() != Some(shim) {
        std::fs::write(&shim_root, shim).map_err(|e| format!("{}: {e}", shim_root.display()))?;
    }
    for c in &mut *crates {
        if uses_proc_macro(&c.root) {
            c.deps.push("proc_macro".into());
        }
    }
    let nested_workers: Vec<_> = crates.iter().filter_map(|spec| spec.proc_macro.as_ref().map(|p| p.path().to_owned())).collect();
    crates.push(CrateSpec {
        name: "proc_macro".into(),
        display: "proc_macro.rs".to_owned(),
        root: shim_root.clone(),
        lib: true,
        edition: Some(2024),
        deps: vec![],
        aliases: vec![],
        features: vec![],
        exe: None,
        cfgs: vec![],
        env: vec![],
        native_archives: vec![],
        proc_macro: None,
        proc_macro_key: None,
        derive_helpers: vec![],
        // All workers use the same compiler-provided proc_macro shim.
        shared,
        cap_lints: false,
        test: false,
    });
    // The generated wrapper carries the input crate's identity across target directories.
    spec.root = root.clone();
    spec.lib = false;
    spec.exe = Some("worker".into());
    spec.deps.push("proc_macro".into());
    crates.push(spec);
    Ok(WorkerSource { entries, map, env, source_out_dir, nested_workers })
}

pub(crate) fn library_names<'a>(g: &Graph, nodes: impl Iterator<Item = &'a Node>) -> (BTreeMap<usize, String>, BTreeSet<String>) {
    // The compiler namespace is unique per package. Preserve the Cargo
    // library name at each dependency edge, even when its target is renamed.
    let mut groups = BTreeMap::<&str, BTreeSet<usize>>::new();
    for &(package, _) in nodes {
        if let Some(lib) = &g.pkgs[package].m.lib {
            groups.entry(&lib.name).or_default().insert(package);
        }
    }
    let mut used_names: BTreeSet<String> = groups.keys().map(|name| (*name).to_string()).collect();
    let mut lib_names = BTreeMap::new();
    for (name, packages) in groups {
        if packages.len() == 1 {
            lib_names.insert(*packages.first().unwrap(), name.to_string());
            continue;
        }
        for package in packages {
            let version = g.pkgs[package].m.version.replace(|c: char| !c.is_ascii_alphanumeric(), "_");
            let stem = format!("{name}_v{version}");
            let mut name = stem.clone();
            let mut suffix = 1;
            while !used_names.insert(name.clone()) {
                suffix += 1;
                name = format!("{stem}_{suffix}");
            }
            lib_names.insert(package, name);
        }
    }
    (lib_names, used_names)
}

/// Walk the topologically ordered target libraries. A proc macro's
/// stub is absent here, so we also exclude anything depending on it,
/// directly or transitively. Do not speculate on local code or archives.
fn independent_libraries(libraries: &[CrateSpec]) -> Vec<CrateSpec> {
    let mut ready = BTreeSet::new();
    let mut early = Vec::new();
    for c in libraries {
        if c.shared && c.lib && c.exe.is_none() && c.native_archives.is_empty()
            && c.deps.iter().all(|d| ready.contains(d.as_str()))
        {
            ready.insert(c.name.as_str());
            early.push(c.clone());
        }
    }
    early
}

/// Overlap independent target libraries with either a shared host
/// graph or the only worker in a fresh build.
fn compile_workers(
    o: &BuildOpts, opts: Options, all: &[CrateSpec], out: &Path,
    failed: Option<&mut Option<WorkspaceInputs>>, libraries: &[CrateSpec], profile: &Path,
) -> R<zust_core::session::WsReport> {
    if opts.jobs >= 4 && !o.no_cache && !libraries.is_empty() && !profile.join(".zago-units").exists()
        && let Ok(mut target) = session_opts(o, profile)
        && target.module_writer.is_none()
        && let early = independent_libraries(libraries)
        && early.len() >= 3
    {
        // Both builds still need enough jobs for their own dependencies.
        // Leave at least half to the workers, and bound speculative work.
        let mut host = opts;
        target.jobs = (host.jobs / 2).min(4);
        host.jobs -= target.jobs;
        let dest = workspace_dir(profile, &early);
        if o.time {
            eprintln!("  prebuilding {} independent libraries with {} jobs alongside {} host jobs", early.len(), target.jobs, host.jobs);
        }
        Session::new(host).build_workspace_with_seed(all, out, failed, target, &early, &dest)
    } else {
        Session::new(opts).build_workspace_tracking_errors(all, out, failed)
    }
}

type WorkerPlan = (PathBuf, Node, CrateSpec, Vec<(Node, CrateSpec)>);

fn attach_worker(input: &mut CrateSpec, artifact: Artifact) {
    input.root = artifact.path().with_file_name("stub.rs");
    input.display = input.root.display().to_string();
    input.deps.clear();
    input.aliases.clear();
    input.proc_macro = Some(artifact);
}

/// A single cold target can have many proc macros behind the same
/// host libraries. Build their executables in the same session so the
/// compiler only needs each resolved host node (and the bridge) once.
/// Existing targets use their independent worker stamps and caches.
fn prebuild_workers(
    bs: &mut Runner<'_>, o: &BuildOpts, pms: &[Node], deps: &Store, built: &mut BTreeMap<Node, Artifact>, libraries: &[CrateSpec],
) -> R<()> {
    let parent = bs.out.join("proc-macro-workers");
    // A build script may already have built its own proc macros before
    // we reach the target graph. Only skip those individual workers on
    // a fresh target. Existing targets use the normal per-worker stamps.
    let started_workers = parent.exists();
    if started_workers && bs.out.join(".zago-units").exists() {
        return Ok(());
    }
    let mut pending = Vec::new();
    let mut seen = BTreeSet::new();
    let mut todo: Vec<_> = pms.iter().rev().copied().collect();
    while let Some(pm) = todo.pop() {
        if !seen.insert(pm) { continue; }
        let mut inputs = bs.proc_macro_worker_specs(pm)?;
        let (_, spec) = inputs.pop().expect("the host graph contains the proc macro");
        let dir = worker_dir(bs, pm, &spec.name);
        if started_workers && dir.exists() {
            // A build script can have installed a worker required by
            // one of this wave's host libraries. Validate its normal
            // input stamp before counting it as available.
            if dir.join("worker.inputs").is_file() {
                build_proc_macro_worker(bs, o, pm, built, Some(deps), &[])?;
            }
            continue;
        }
        // Include host-only proc macros that are absent from the target graph.
        todo.extend(inputs.iter().map(|(node, _)| *node).filter(|node| bs.g.pkgs[node.0].m.is_proc_macro()));
        pending.push((dir, pm, spec, inputs));
    }
    // A worker can call only previously installed macros. Release all
    // locks between waves. A graph without a shared batch, or a failed
    // dependency, still uses the ordinary recursive worker path.
    for wave in 0.. {
        let (groups, rest): (Vec<WorkerPlan>, _) = pending.into_iter().partition(|(_, _, _, inputs)| {
            inputs.iter().all(|(node, _)| !bs.g.pkgs[node.0].m.is_proc_macro() || built.contains_key(node))
        });
        if groups.len() < 2 { break; }
        let before = built.len();
        let early = if wave == 0 { libraries } else { &[] };
        prebuild_worker_wave(bs, o, deps, built, groups, early, wave, &rest)?;
        if built.len() == before || rest.is_empty() { break; }
        pending = rest;
    }
    Ok(())
}

fn prebuild_worker_wave(
    bs: &Runner<'_>, o: &BuildOpts, deps: &Store, built: &mut BTreeMap<Node, Artifact>,
    mut groups: Vec<WorkerPlan>, libraries: &[CrateSpec], wave: usize, rest: &[WorkerPlan],
) -> R<()> {
    let parent = bs.out.join("proc-macro-workers");
    let mut nodes = BTreeSet::new();
    let mut common = false;
    for (_, _, _, inputs) in &mut groups {
        for (node, input) in inputs {
            if let Some(artifact) = built.get(node) {
                attach_worker(input, artifact.clone());
            }
            input.shared = input.proc_macro.is_none()
                && bs.g.pkgs[node.0].source.as_deref().is_some_and(crate::lock::is_registry);
            common |= !nodes.insert(*node);
        }
    }
    if !common {
        return Ok(());
    }
    // Acquire worker locks in a fixed order. A simultaneous ordinary
    // build may already have created a worker while we ran build scripts.
    groups.sort_by(|a, b| a.0.cmp(&b.0));
    if groups.windows(2).any(|p| p[0].0 == p[1].0) || !parent.exists() && std::fs::create_dir(&parent).is_err() {
        return Ok(());
    }
    // Retain every lock until all the workers and stamps are installed.
    let mut locks = Vec::new();
    for (dir, ..) in &groups {
        if std::fs::create_dir(dir).is_err() {
            return Ok(());
        }
        locks.push(build_script::lock_file(&dir.join("lock"))?);
        if dir.join("worker").exists() || dir.join("worker.inputs").exists() {
            return Ok(());
        }
    }
    crate::fresh::stop();
    let started = std::time::Instant::now();
    let loaded_at = std::time::SystemTime::now();
    let opts = worker_options(o, Some(deps));
    let (mut names, _) = library_names(bs.g, nodes.iter().chain(groups.iter().map(|g| &g.1)));
    // When only one version is needed in later waves, give it its
    // public name here too. A different name misses the object store
    // and nested macro expansions can refer to the public name.
    // library_names reserves all public names before adding suffixes.
    let (later, _) = library_names(bs.g, rest.iter().flat_map(|(_, pm, _, inputs)| {
        inputs.iter().map(|(node, _)| node).chain(std::iter::once(pm))
    }));
    for (id, name) in later {
        if let Some(current) = names.get_mut(&id)
            && bs.g.pkgs[id].m.lib.as_ref().is_some_and(|lib| lib.name == name)
        {
            *current = name;
        }
    }
    if names.values().any(|name| name == "proc_macro") {
        return Ok(());
    }
    let mut workers = Vec::new();
    let mut all = Vec::new();
    let mut seen = BTreeSet::new();
    for (dir, pm, spec, inputs) in groups {
        let (ordered, mut crates): (Vec<_>, Vec<_>) = inputs.into_iter().unzip();
        let configuration = worker_configuration(&opts, &crates, &spec);
        // Restore individual workers before assigning shared graph
        // indices. A hit must not leave a hole in the executable list.
        // Never restore a worker that executes another macro from the global store.
        let shared = bs.store.as_ref().filter(|_| crates.iter().all(|c| c.proc_macro.is_none()))
            .map(|st| SharedWorker::new(st, &opts, &crates, &spec, &dir));
        if let Some(cache) = &shared
            && let Some(artifact) = cache.restore(&dir.join("worker"), &dir.join("worker.inputs"), &dir.join("stub.rs"), configuration)
        {
            if o.time {
                eprintln!("  proc-macro worker {} from the store", spec.name);
            }
            built.insert(pm, artifact);
            continue;
        }
        let index = workers.len();
        let source = write_worker_sources(&dir, &opts, &mut crates, spec, shared.is_some(), true)?;
        let shared = shared.filter(|_| !source.source_out_dir && source.nested_workers.is_empty());
        let mut inputs = WorkspaceInputs::default();
        inputs.add_source_map(&source.map);
        inputs.files.extend(source.nested_workers);
        inputs.env = source.env;
        let exports = source.entries.iter().map(|e| e.kind.worker_export(&e.name)).collect::<Vec<_>>().join(" ");
        let mut exe = crates.pop().unwrap();
        let shim = crates.pop().unwrap();
        if index == 0 {
            all.push(shim);
        }
        // As for target libraries, disambiguate different versions in
        // the compiler's namespace and keep the original extern names.
        let renames: BTreeMap<_, _> = ordered.iter().zip(&crates).filter_map(|(node, c)| {
            let name = &names[&node.0];
            (name != &c.name).then_some((c.name.clone(), name.clone()))
        }).collect();
        let rename_deps = |c: &mut CrateSpec| {
            for dep in &mut c.deps {
                if let Some(name) = renames.get(dep) {
                    let mut aliases = false;
                    for (_, actual) in &mut c.aliases {
                        if actual == dep {
                            *actual = name.clone();
                            aliases = true;
                        }
                    }
                    if !aliases {
                        c.aliases.push((dep.clone(), name.clone()));
                    }
                    *dep = name.clone();
                }
            }
        };
        for (node, mut c) in ordered.into_iter().zip(crates) {
            if seen.insert(node) {
                rename_deps(&mut c);
                c.name = names[&node.0].clone();
                all.push(c);
            }
        }
        rename_deps(&mut exe);
        let name = exe.name.clone();
        exe.name = names[&pm.0].clone();
        exe.exe = Some(format!("worker-{index}"));
        all.push(exe);
        workers.push((pm, name, dir, configuration, inputs, exports, shared));
    }
    if workers.is_empty() { return Ok(()); }
    let out = if wave == 0 { parent.join("shared") } else { parent.join(format!("shared-{wave}")) };
    std::fs::create_dir(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut ready = None;
    let compile = || compile_workers(o, opts.clone(), &all, &out, None, libraries, &bs.out);
    let track = workers.iter().any(|(.., cache)| cache.is_some());
    let ((result, env), used_out_dir) = zust_core::cfg::recording_out_dir_read(track, || {
        if track { zust_core::cfg::recording_env_reads(compile) } else { (compile(), vec![]) }
    });
    if let Err(error) = result {
        // Linking follows compilation. One bad macro can leave many
        // complete workers waiting for the linker. Retry the closed
        // subset once, letting the session validate the fingerprints
        // and regenerate the input manifest for this smaller graph.
        let mut available = BTreeSet::new();
        let mut exes = BTreeSet::new();
        all.retain(|c| {
            if !c.deps.iter().all(|d| available.contains(d)) || !out.join(format!("{}.o", c.name)).is_file() {
                return false;
            }
            available.insert(c.name.clone());
            if let Some(exe) = &c.exe {
                exes.insert(exe.clone());
            }
            true
        });
        if exes.is_empty() || exes.len() == workers.len() {
            return Err(error);
        }
        if o.time {
            eprintln!("  linking {} completed proc-macro workers after {error}", exes.len());
        }
        Session::new(opts).build_workspace(&all, &out)?;
        ready = Some(exes);
    }
    let generated: Vec<_> = all.iter().filter(|c| !c.lib || c.name == "proc_macro").map(|c| c.root.as_path()).collect();
    if o.time {
        let count = ready.as_ref().map_or(workers.len(), BTreeSet::len);
        eprintln!("  built {count} proc-macro workers together: {:.2} ms", started.elapsed().as_secs_f64() * 1000.0);
    }
    let common_inputs = WorkspaceInputs::from_workspace(&out);
    for (index, (pm, name, dir, configuration, mut inputs, exports, shared)) in workers.into_iter().enumerate() {
        let exe = format!("worker-{index}");
        if ready.as_ref().is_some_and(|ready| !ready.contains(&exe)) { continue; }
        let worker = dir.join("worker");
        std::fs::rename(out.join(exe), &worker).map_err(|e| format!("{}: {e}", worker.display()))?;
        // Include all host dependencies in the stamp. A later change to
        // any one of them can only result in an ordinary per-worker build.
        if let Some(common) = &common_inputs {
            let compiler = Path::new("/proc/self/exe");
            let stub = dir.join("stub.rs");
            inputs.files.extend(common.files.iter().cloned());
            inputs.env.extend(common.env.iter().chain(&env).cloned());
            inputs.files.extend([compiler.to_owned(), worker.clone(), stub.clone()]);
            let mut exempt = generated.clone();
            exempt.extend([compiler, &worker, &stub]);
            if inputs.normalize() && inputs.unchanged_since(loaded_at, &exempt) {
                let key = inputs.fingerprint(&configuration);
                inputs.write_stamp(&dir.join("worker.inputs"), format!("{key}\t{exports}"));
                // Only a complete host build with stable source inputs
                // can be reused in another target directory. Retain all
                // host dependencies, but omit generated shims and stubs.
                if !used_out_dir && ready.is_none() && let Some(cache) = shared {
                    inputs.files.retain(|p| !exempt.contains(&p.as_path()));
                    if inputs.files.iter().all(|p| !p.starts_with(&bs.out)) {
                        cache.put(&worker, inputs, &exports, loaded_at);
                    }
                }
            }
        }
        if o.time {
            eprintln!("  proc-macro worker {name} built by zustc (shared host graph)");
        }
        built.insert(pm, worker_artifact(&worker, &exports));
    }
    Ok(())
}


pub(crate) fn build_proc_macro_worker(
    bs: &mut Runner<'_>, o: &BuildOpts, pm: Node, built: &mut BTreeMap<Node, Artifact>, deps: Option<&Store>, libraries: &[CrateSpec],
) -> R<Artifact> {
    if let Some(artifact) = built.get(&pm) {
        return Ok(artifact.clone());
    }
    let mut inputs = bs.proc_macro_worker_specs(pm)?;
    let (_, spec) = inputs.pop().expect("the host graph contains the proc macro");
    let mut crates = Vec::with_capacity(inputs.len() + 2);
    let mut wrapped = Vec::new();
    for (node, mut input) in inputs {
        let package = &bs.g.pkgs[node.0].m;
        if package.name == "proc-macro2" && input.cfgs.iter().any(|(name, _)| name == "wrap_proc_macro") {
            wrapped.push(crates.len());
        }
        if package.is_proc_macro() {
            let artifact = build_proc_macro_worker(bs, o, node, built, deps, &[])
                .map_err(|e| format!("host proc macro `{}`: {e}", package.name))?;
            attach_worker(&mut input, artifact);
        }
        // Registry host libraries are immutable. Path dependencies and
        // nested macro executables retain their own input tracking.
        input.shared = deps.is_some() && input.proc_macro.is_none()
            && bs.g.pkgs[node.0].source.as_deref().is_some_and(crate::lock::is_registry);
        crates.push(input);
    }
    let opts = worker_options(o, deps);
    let name = spec.name.clone();
    let dir = worker_dir(bs, pm, &name);
    let worker = dir.join("worker");
    let stamp = dir.join("worker.inputs");
    let stub = dir.join("stub.rs");
    // Use the unmodified plan as the key, so a cache hit avoids reading and transforming the sources.
    let configuration = worker_configuration(&opts, &crates, &spec);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let _lock = build_script::lock_file(&dir.join("lock"))?;
    let started = std::time::Instant::now();
    if !o.no_cache && let Some((exports, _)) = worker_stamp(&stamp, &configuration) {
        crate::fresh::observe(&worker);
        crate::fresh::observe(&stub);
        let artifact = worker_artifact(&worker, &exports);
        if o.time {
            eprintln!("  proc-macro worker {name} reused: {:.2} ms", started.elapsed().as_secs_f64() * 1000.0);
        }
        built.insert(pm, artifact.clone());
        return Ok(artifact);
    }
    crate::fresh::stop();
    // A failed native build with a working rustc fallback can be as
    // expensive as checking the whole app. Only auto mode may reuse
    // this decision. The dylib still goes through its usual checks.
    let fallback = dir.join("worker.fallback");
    let remember = !o.no_cache && o.pm_compiler == Compiler::Auto;
    if remember && let Some((reason, _)) = worker_stamp(&fallback, &configuration)
        && zust_core::pm::server_path().is_some()
    {
        return Err(format!("cached worker failure: {reason}"));
    }
    let _ = std::fs::remove_file(&fallback);
    let _ = std::fs::remove_file(&stamp);
    // A nested proc macro can read inputs through its own process while compiling this worker.
    let shared = bs.store.as_ref().filter(|_| !o.no_cache && crates.iter().all(|c| c.proc_macro.is_none()))
        .map(|store| SharedWorker::new(store, &opts, &crates, &spec, &dir));
    // A partially built workspace can reuse prepared sources without re-reading their OUT_DIR.
    let fresh = shared.is_some() && std::fs::read_dir(&dir).is_ok_and(|entries| {
        entries.into_iter().all(|entry| entry.is_ok_and(|entry| entry.file_name() == "lock"))
    });
    if let Some(cache) = &shared && let Some(artifact) = cache.restore(&worker, &stamp, &stub, configuration) {
        if o.time {
            eprintln!("  proc-macro worker {name} from the store: {:.2} ms", started.elapsed().as_secs_f64() * 1000.0);
        }
        built.insert(pm, artifact.clone());
        return Ok(artifact);
    }
    let loaded_at = std::time::SystemTime::now();
    let WorkerSource { entries, map, env, source_out_dir, nested_workers } =
        write_worker_sources(&dir, &opts, &mut crates, spec, fresh, deps.is_some())?;
    let root = dir.join("main.rs");
    let shim_root = dir.join("proc_macro.rs");
    let mut failure = None;
    let compile = || match compile_workers(o, opts.clone(), &crates, &dir, remember.then_some(&mut failure), libraries, &bs.out) {
        Err(wrapper_error) if !wrapped.is_empty() => {
            if o.time {
                eprintln!("  proc-macro worker {name}: retrying with proc-macro2's text bridge: {wrapper_error}");
            }
            for index in wrapped {
                crates[index].cfgs.retain(|(name, _)| name != "wrap_proc_macro");
            }
            let mut retry = None;
            let report = Session::new(opts).build_workspace_tracking_errors(&crates, &dir, remember.then_some(&mut retry));
            failure = failure.take().zip(retry).map(|(mut first, second)| {
                first.files.extend(second.files);
                first.env.extend(second.env);
                first
            });
            report.map_err(|error| format!("{wrapper_error}; proc-macro2 text bridge: {error}"))
        }
        report => report,
    };
    let ((report, compile_env), compile_out_dir) = zust_core::cfg::recording_out_dir_read(fresh, || {
        if fresh {
            zust_core::cfg::recording_env_reads(compile)
        } else {
            (compile(), vec![])
        }
    });
    if let (Err(error), Some(mut inputs)) = (&report, failure) {
        let compiler = Path::new("/proc/self/exe");
        inputs.add_source_map(&map);
        inputs.files.extend(nested_workers.iter().cloned());
        inputs.files.push(compiler.to_owned());
        inputs.env.extend(env.iter().chain(&compile_env).cloned());
        if inputs.normalize() && inputs.unchanged_since(loaded_at, &[&root, &shim_root, &stub, compiler])
            && map.inputs.iter().all(|p| p.is_file()) && zust_core::pm::server_path().is_some()
        {
            let key = inputs.fingerprint(&configuration);
            let reason = error.lines().next().unwrap_or_default();
            inputs.write_stamp(&fallback, format!("{key}\t{reason}"));
        }
    }
    let report = report?;
    if o.time {
        if report.from_store != 0 {
            eprintln!("  proc-macro worker {name} reused host libraries: {}", report.from_store);
        }
        let action = if report.linked != 0 { "built by zustc" } else { "reused" };
        eprintln!("  proc-macro worker {name} {action}: {:.2} ms", started.elapsed().as_secs_f64() * 1000.0);
    }
    if !o.no_cache && let Some(mut inputs) = WorkspaceInputs::from_workspace(&dir)
    {
        let compiler = Path::new("/proc/self/exe");
        inputs.add_source_map(&map);
        inputs.files.extend(nested_workers);
        inputs.files.extend([compiler.to_owned(), worker.clone(), stub.clone()]);
        inputs.env.extend(env.into_iter().chain(compile_env));
        if inputs.normalize() {
            let key = inputs.fingerprint(&configuration);
            // The generated files can be newer than the source inputs.
            if inputs.unchanged_since(loaded_at, &[&root, &shim_root, &worker, &stub, compiler])
                && worker.is_file() && map.inputs.iter().all(|p| p.is_file())
            {
                let exports = entries.iter().map(|entry| entry.kind.worker_export(&entry.name)).collect::<Vec<_>>().join(" ");
                inputs.write_stamp(&stamp, format!("{key}\t{exports}"));
                if fresh && !source_out_dir && !compile_out_dir && let Some(cache) = shared {
                    inputs.files.retain(|file| ![root.as_path(), shim_root.as_path(), worker.as_path(), stub.as_path(), compiler].contains(&file.as_path()));
                    if inputs.files.iter().all(|p| !p.starts_with(&bs.out)) {
                        cache.put(&worker, inputs, &exports, loaded_at);
                    }
                }
            }
        }
    }
    let artifact = Artifact::Worker { path: worker, macros: entries.into_iter().map(|entry| (entry.name, entry.kind)).collect(), fallback: None };
    built.insert(pm, artifact.clone());
    Ok(artifact)
}

/// Use the same target, feature and dev-dependency selection for the CLI's
/// source check as for compilation. Inactive packages may be absent.
pub fn active_packages(g: &Graph, o: &BuildOpts) -> R<(Target, Target, Vec<usize>, resolve::Resolved)> {
    let host = Target::host();
    let target = match &o.target {
        Some(t) => Target::by_triple(t).ok_or_else(|| format!("unknown target `{t}` (x86_64-unknown-linux-gnu, wasm32-unknown-unknown)"))?,
        None => host.clone(),
    };
    // (the members to build. Their features alone are activated: another member's do not leak into this build)
    let selected = selection(g);
    let r = resolve::features(
        g,
        &Opts {
            mode: Mode::Split,
            dev: o.test,
            target: Some(&target),
            host: &host,
            features: o.features.clone(),
            all_features: o.all_features,
            no_default: o.no_default,
            only: Some(selected.clone()),
        },
    );
    Ok((host, target, selected, r))
}

fn plan_keeping(g: &Graph, o: &BuildOpts, mut errs: Option<&mut Vec<(String, String)>>, build: bool) -> R<(Vec<CrateSpec>, Vec<(usize, String, bool, String)>)> {
    let (host, target, selected, r) = active_packages(g, o)?;
    r.check_sources(g)?;
    // (the target side, dependencies first)
    let mut order: Vec<Node> = vec![];
    let mut state: BTreeMap<Node, u8> = BTreeMap::new();
    // (proc-macro dependencies: stubs, before the crates that use them)
    let mut pms: Vec<Node> = vec![];
    fn visit(g: &Graph, r: &resolve::Resolved, n: Node, order: &mut Vec<Node>, state: &mut BTreeMap<Node, u8>, pms: &mut Vec<Node>) -> R<()> {
        match state.get(&n) {
            Some(2) => return Ok(()),
            Some(_) => return Err(format!("dependency cycle at `{}`", g.pkgs[n.0].m.name)),
            None => {}
        }
        state.insert(n, 1);
        for &(ei, t) in &r.nodes[&n].edges {
            let d = g.decl(n.0, &g.edges[n.0][ei]);
            if d.kind != crate::manifest::DepKind::Normal {
                continue;
            }
            if g.pkgs[t.0].m.is_proc_macro() {
                if !pms.iter().any(|p| p.0 == t.0) {
                    pms.push(t);
                }
                continue;
            }
            visit(g, r, t, order, state, pms)?;
        }
        state.insert(n, 2);
        order.push(n);
        Ok(())
    }
    for &m in &selected {
        visit(g, &r, (m, false), &mut order, &mut state, &mut pms)?;
    }
    // (`zago test`: the members' dev-dependencies too, and what they need)
    if o.test {
        for &m in &selected {
            let n = (m, false);
            for &(ei, t) in &r.nodes[&n].edges {
                let d = g.decl(n.0, &g.edges[n.0][ei]);
                if d.kind != crate::manifest::DepKind::Dev || t.0 == m {
                    continue;
                }
                if g.pkgs[t.0].m.is_proc_macro() {
                    if !pms.iter().any(|p| p.0 == t.0) {
                        pms.push(t);
                    }
                    continue;
                }
                visit(g, &r, t, &mut order, &mut state, &mut pms)?;
            }
        }
    }
    let display = |p: &Path| -> String {
        // (cargo gives rustc the members' paths from the workspace root, and the others' as they are)
        p.strip_prefix(&g.ws_dir).map(|x| x.display().to_string()).unwrap_or_else(|_| p.display().to_string())
    };
    // (the bins asked for: they exist and their required features are on, before any build script runs)
    if !o.bins.is_empty() {
        let mut seen: Vec<&String> = vec![];
        for &m in &selected {
            for b in g.pkgs[m].m.bins.iter().filter(|b| o.bins.contains(&b.name)) {
                seen.push(&b.name);
                let missing = missing_features(g, &r, (m, false), b);
                if !missing.is_empty() {
                    return Err(format!(
                        "the bin `{}` needs the features `{}` (`required-features`): turn them on with `--features`",
                        b.name,
                        missing.iter().map(|f| f.as_str()).collect::<Vec<_>>().join("`, `")
                    ));
                }
            }
        }
        let missing: Vec<&String> = o.bins.iter().filter(|b| !seen.contains(b)).collect();
        if !missing.is_empty() {
            return Err(format!("no bin target named `{}`", missing.iter().map(|b| b.as_str()).collect::<Vec<_>>().join("`, `")));
        }
    }
    let (lib_names, used_names) = library_names(g, order.iter().chain(&pms));
    let native_host = cfg!(all(target_os = "linux", target_arch = "x86_64"));
    if !native_host && !pms.is_empty() && o.pm_compiler == Compiler::Zustc {
        return Err("zustc proc-macro workers require a Linux x86-64 host".into());
    }
    let mut server_available = None;
    let mut can_run_dylib = || o.pm_compiler != Compiler::Zustc
        && *server_available.get_or_insert_with(|| zust_core::pm::server_path().is_some());
    let native_pms = match o.pm_compiler {
        // Registry dylibs already have cross-project store keys. Keep using
        // those keys when the user has opted into the store.
        Compiler::Auto => native_host && !o.release
            && !(zust_core::store::Store::from_env().is_some() && can_run_dylib()),
        Compiler::Zustc => true,
        Compiler::Rustc => false,
    };
    // (build scripts, dependencies first)
    let mut bs = Runner::new(g, &r, &target, &host, out_dir(g, o), o.release, o.bs_compiler, o.jobs, o.verbose);
    bs.time = o.time;
    bs.script_workers = native_pms.then_some(o);
    // Keep collecting independent errors per crate for workspace checks.
    if errs.is_none() {
        bs.prebuild_scripts(&order)?;
    }
    let mut bs_out: BTreeMap<Node, build_script::Output> = BTreeMap::new();
    // (a check: a build script that fails is the error of its package's crates (below))
    let mut bs_err: BTreeMap<Node, String> = BTreeMap::new();
    for &n in &order {
        match bs.run(n) {
            Ok(Some(x)) => {
                bs_out.insert(n, x);
            }
            Ok(None) => {}
            Err(e) if errs.is_some() => {
                bs_err.insert(n, e);
            }
            Err(e) => return Err(e),
        }
    }
    let mut crates: Vec<CrateSpec> = vec![];
    // (a stub for each proc-macro dependency; a crate of the build that uses one of their derives or attributes is
    //  an error, as zustc would drop the attribute)
    // (the proc macros of each stub, checked against the crates once they are all planned)
    let mut pm_macros: Vec<(usize, proc_macro_stub::Macros)> = vec![];
    // (`proc_macro` for the crates that write `extern crate proc_macro;` and are no proc-macro crates themselves,
    //  proc-macro2's `wrap_proc_macro`: the API outside a procedural macro, which is not available there
    //  (proc_macro_api.rs.in). Not when a package of the graph gives a library of that name. An integration test's
    //  root counts too where tests are built: it may be the only one that uses it)
    let pm_api = !g.pkgs.iter().any(|p| p.m.lib.as_ref().is_some_and(|l| l.name == "proc_macro"))
        && order.iter().any(|n| {
            let m = &g.pkgs[n.0].m;
            !m.is_proc_macro()
                && (m.lib.as_ref().is_some_and(|l| uses_proc_macro(&l.path))
                    || m.bins.iter().any(|b| uses_proc_macro(&b.path))
                    || (o.test && m.tests.iter().any(|t| uses_proc_macro(&t.path))))
        });
    if pm_api {
        let dir = out_dir(g, o).join("proc-macro-api");
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let root = dir.join("lib.rs");
        if std::fs::read_to_string(&root).ok().as_deref() != Some(PROC_MACRO_API) {
            std::fs::write(&root, PROC_MACRO_API).map_err(|e| format!("{}: {e}", root.display()))?;
        }
        crates.push(CrateSpec {
            name: "proc_macro".into(),
            display: root.display().to_string(),
            root,
            lib: true,
            edition: None,
            deps: vec![],
            aliases: vec![],
            features: vec![],
            exe: None,
            cfgs: vec![],
            env: vec![],
            native_archives: vec![],
            proc_macro: None,
            proc_macro_key: None,
            derive_helpers: vec![],
            shared: false,
            cap_lints: false,
            test: false,
        });
    }
    // Make library specs available to the host build before adding
    // the worker stubs. Their final order in the plan stays the same.
    let mut libraries = Vec::new();
    let mut node_of: Vec<Node> = vec![];
    for &n in &order {
        let pk = &g.pkgs[n.0];
        let Some(lib) = &pk.m.lib else { continue };
        let (cfgs, env) = build_script::zustc_library_env(pk, &lib.name, bs_out.get(&n), &target);
        let (mut deps, aliases) = deps_of(g, &r, &lib_names, n, false);
        if pm_api && uses_proc_macro(&lib.path) {
            deps.push("proc_macro".into());
        }
        node_of.push(n);
        libraries.push(CrateSpec {
            name: lib_names[&n.0].clone(),
            root: lib.path.clone(),
            display: display(&lib.path),
            lib: true,
            edition: Some(parse_edition(&lib.edition)?),
            deps,
            aliases,
            features: r.nodes[&n].features.iter().cloned().collect(),
            exe: (target.triple == "wasm32-unknown-unknown" && o.bins.is_empty()
                && selected.contains(&n.0) && lib.crate_types.iter().any(|kind| kind == "cdylib"))
                .then(|| lib.name.clone()),
            cfgs,
            env,
            native_archives: bs_out.get(&n).map_or_else(Vec::new, |output| output.native_archives(&pk.m.dir)),
            proc_macro: None,
            proc_macro_key: None,
            derive_helpers: vec![],
            // (a registry package's sources do not change: its crate may come from the store shared by projects)
            shared: pk.source.is_some(),
            // (and its lints fail nothing, as cargo's `--cap-lints allow` for a package that is not a path one)
            cap_lints: pk.source.is_some(),
            test: false,
        });
    }
    if !pms.is_empty() {
        if !native_pms {
            crate::fresh::stop();
        }
        let stub_dir = out_dir(g, o).join("proc-macro-stubs");
        std::fs::create_dir_all(&stub_dir).map_err(|e| format!("{}: {e}", stub_dir.display()))?;
        // (all their host libraries first, as one graph, so that rustc builds those of different proc macros side by
        //  side. A failure is left for each proc macro's own build below to report)
        if !native_pms && pms.len() > 1 && can_run_dylib() {
            let _ = bs.prebuild_proc_macros(&pms);
        }
        // Native workers have separate build directories but often use
        // the same host libraries. Use the ordinary crate fingerprints
        // (including features and dependency interfaces) within this target.
        let worker_deps = (native_pms && !o.no_cache && pms.len() > 1).then(|| Store {
            dir: bs.out.join("proc-macro-deps"),
            max: store::DEFAULT_MAX,
        });
        let mut built_workers = BTreeMap::new();
        if let Some(deps) = &worker_deps
            && let Err(e) = prebuild_workers(&mut bs, o, &pms, deps, &mut built_workers, if build { &libraries } else { &[] })
            && (o.time || o.verbose)
        {
            eprintln!("  retrying proc-macro workers individually: {e}");
        }
        let mut fallback_workers = Vec::new();
        let single = build && pms.len() == 1 && bs.store.is_none() && !bs.out.join("proc-macro-workers").exists();
        for &pn in &pms {
            let p = pn.0;
            let pk = &g.pkgs[p].m;
            let Some(lib) = &pk.lib else { continue };
            let name = &lib_names[&p];
            // (a check: one whose root cannot be read, or that does not build, is its crate's error; it is not a stub
            //  then, whose uses would be errors of their own)
            let mut failed = false;
            let src = match std::fs::read_to_string(crate::fresh::observe(&lib.path)) {
                Ok(t) => t,
                Err(e) => {
                    let e = format!("{}: {e}", lib.path.display());
                    match errs.as_mut() {
                        Some(v) => {
                            v.push((name.clone(), e));
                            failed = true;
                            String::new()
                        }
                        None => return Err(e),
                    }
                }
            };
            let stub = stub_dir.join(format!("{name}.rs"));
            let built = if failed {
                None
            } else if native_pms {
                Some(match build_proc_macro_worker(&mut bs, o, pn, &mut built_workers, worker_deps.as_ref(), if single { &libraries } else { &[] }) {
                    Err(error) if can_run_dylib() => {
                        if o.time || o.verbose {
                            eprintln!("  proc-macro {} falling back to rustc: {error}", pk.name);
                        }
                        bs.proc_macro_dylib(pn).map(Artifact::Dylib)
                    }
                    outcome => outcome.map_err(|e| format!("proc-macro worker `{}`: {e}", pk.name)),
                })
            } else {
                can_run_dylib().then(|| bs.proc_macro_dylib(pn).map(Artifact::Dylib))
            };
            let artifact = match built {
                Some(Ok(d)) => Some(d),
                Some(Err(e)) => match errs.as_mut() {
                    Some(v) => {
                        v.push((name.clone(), e));
                        failed = true;
                        None
                    }
                    None => return Err(e),
                },
                None => None,
            };
            let derive_helpers = if artifact.is_some() {
                // Host proc macros may be absent from the target order.
                // Runner retains their completed build-script outputs.
                let output = bs.run(pn)?;
                let cfgs = output.as_ref().map_or(&[][..], |o| o.cfgs.as_slice());
                derive_helpers(&stub, &src, &r.nodes[&pn].features, cfgs, !o.release, !o.no_cache)
            } else { vec![] };
            let mut stub_macros = None;
            let text = match &artifact {
                Some(Artifact::Dylib(_)) => format!("// (zago: `{}` is a proc-macro crate: rustc builds it, the toolchain's proc-macro server runs its macros)\n", pk.name),
                Some(Artifact::Worker { .. }) => format!("// (zago: `{}` is a proc-macro crate run by a zustc-built worker)\n", pk.name),
                None => {
                    let cfg = zust_core::cfg::CfgSet { features: r.nodes[&pn].features.iter().cloned().collect(), debug_assertions: !o.release, ..Default::default() };
                    let src = zust_core::cfg::strip(&src, &cfg).unwrap_or(src);
                    let macros = proc_macro_stub::macros_of(&src);
                    let text = proc_macro_stub::stub_text(&pk.name, &macros);
                    stub_macros = Some(macros);
                    text
                }
            };
            if std::fs::read_to_string(&stub).ok().as_deref() != Some(text.as_str()) {
                std::fs::write(&stub, &text).map_err(|e| format!("{}: {e}", stub.display()))?;
            }
            if o.verbose {
                match &artifact {
                    Some(d) => eprintln!("note: `{} v{}` is a proc-macro crate: {}", pk.name, pk.version, d.path().display()),
                    None => eprintln!("note: `{} v{}` is a proc-macro crate: built as a stub, as the toolchain has no proc-macro server (mizchi/zust#29)", pk.name, pk.version),
                }
            }
            let proc_macro_key = match &artifact {
                Some(Artifact::Dylib(path)) => Some(bs.artifact_id(path)),
                _ => None,
            };
            if !failed && let Some(macros) = stub_macros {
                pm_macros.push((p, macros));
            }
            if o.pm_compiler == Compiler::Auto && matches!(&artifact, Some(Artifact::Worker { .. })) {
                fallback_workers.push((crates.len(), pn));
            }
            crates.push(CrateSpec {
                name: name.clone(),
                root: stub.clone(),
                display: stub.display().to_string(),
                lib: true,
                edition: None,
                deps: vec![],
                aliases: vec![],
                features: vec![],
                exe: None,
                cfgs: vec![],
                env: vec![],
                native_archives: vec![],
                proc_macro: artifact,
                proc_macro_key,
                derive_helpers,
                shared: false,
                cap_lints: false,
                test: false,
            });
        }
        if !fallback_workers.is_empty() {
            let make_fallback = bs.into_proc_macro_fallbacks();
            for (i, node) in fallback_workers {
                if let Some(Artifact::Worker { fallback, .. }) = &mut crates[i].proc_macro {
                    *fallback = Some(make_fallback(node));
                }
            }
        }
    }
    let n_stubs = crates.len();
    crates.extend(libraries);
    // (the requested binaries, over all the selected packages)
    let mut found: Vec<&String> = vec![];
    for &m in &selected {
        let pk = &g.pkgs[m];
        let n = (m, false);
        for b in &pk.m.bins {
            let asked = o.bins.contains(&b.name);
            if !o.bins.is_empty() && !asked {
                continue;
            }
            found.extend(o.bins.iter().filter(|x| **x == b.name));
            // (`zago test`: a bin is built as cargo builds it then, only for an integration test of its package to run
            //  (`CARGO_BIN_EXE_<name>`); its unit tests are a test crate of their own, below)
            if o.test && !pk.m.tests.iter().any(|t| missing_features(g, &r, n, t).is_empty() && test_unit_selected(o, &format!("{} (test {})", pk.m.name, t.name), t)) {
                continue;
            }
            // (`required-features`: a bin is built only when they are all on; asking for it by name says which miss:
            //  checked before any build script runs, with the names asked for)
            if !missing_features(g, &r, n, b).is_empty() {
                continue;
            }
            let (mut deps, mut aliases) = deps_of(g, &r, &lib_names, n, false);
            if let Some(l) = &pk.m.lib {
                let actual = &lib_names[&m];
                deps.insert(0, actual.clone());
                if &l.name != actual {
                    aliases.push((l.name.clone(), actual.clone()));
                }
            }
            if pm_api && uses_proc_macro(&b.path) {
                deps.push("proc_macro".into());
            }
            // (a crate name of its own when another crate has the bin's name: the package's library, or another
            //  bin's crate name)
            let mut name = b.name.clone();
            let mut k = 0;
            while used_names.contains(&name) || crates.iter().any(|c| c.name == name) {
                k += 1;
                name = if k == 1 { format!("{}-bin", b.name) } else { format!("{}-bin{k}", b.name) };
            }
            let (cfgs, mut env) = build_script::crate_env(&pk.m, &b.name, bs_out.get(&n));
            env.push(("CARGO_BIN_NAME".into(), b.name.clone()));
            env.push(("CARGO_PRIMARY_PACKAGE".into(), "1".into()));
            node_of.push(n);
            crates.push(CrateSpec {
                name,
                root: b.path.clone(),
                display: display(&b.path),
                lib: false,
                edition: Some(parse_edition(&b.edition)?),
                deps,
                aliases,
                features: r.nodes[&n].features.iter().cloned().collect(),
                exe: Some(b.name.clone()),
                cfgs,
                env,
                native_archives: bs_out.get(&n).filter(|_| pk.m.lib.is_none())
                    .map_or_else(Vec::new, |output| output.native_archives(&pk.m.dir)),
                proc_macro: None,
                proc_macro_key: None,
                derive_helpers: vec![],
                shared: false,
                cap_lints: pk.source.is_some(),
                test: false,
            });
        }
    }
    let missing: Vec<&String> = o.bins.iter().filter(|b| !found.contains(b)).collect();
    if !missing.is_empty() {
        return Err(format!("no bin target named `{}`", missing.iter().map(|b| b.as_str()).collect::<Vec<_>>().join("`, `")));
    }
    // (`zago test`: a test crate for the lib's unit tests, each bin's, and each integration test. Each is a bin
    //  crate built with `test` (zustc's harness), with the dev-dependencies; an integration test also with the lib)
    // (each test crate: its index in crates, its label, whether it has the harness)
    let mut labels: Vec<(usize, String, bool, String)> = vec![];
    if o.test {
        let built_bins: Vec<(String, String)> = crates.iter().filter_map(|c| c.exe.clone().map(|e| (e.clone(), e))).collect();
        for &m in &selected {
            let pk = &g.pkgs[m];
            let n = (m, false);
            let (dev, dev_aliases) = deps_of(g, &r, &lib_names, n, true);
            let lib = pk.m.lib.as_ref().filter(|l| !l.is_proc_macro());
            let mut units: Vec<(String, &crate::manifest::Target, bool)> = vec![];
            if let Some(l) = lib {
                units.push((format!("{} (lib)", pk.m.name), l, false));
            }
            for b in &pk.m.bins {
                if missing_features(g, &r, n, b).is_empty() {
                    units.push((format!("{} (bin {})", pk.m.name, b.name), b, true));
                }
            }
            for t in &pk.m.tests {
                if missing_features(g, &r, n, t).is_empty() {
                    units.push((format!("{} (test {})", pk.m.name, t.name), t, true));
                }
            }
            units.retain(|u| test_unit_selected(o, &u.0, u.1));
            for (label, t, with_lib) in units {
                let mut deps = dev.clone();
                if lib.is_some() {
                    let actual = &lib_names[&m];
                    // A library's own unit tests do not depend on itself.
                    deps.retain(|d| d != actual);
                    if with_lib {
                        deps.insert(0, actual.clone());
                    }
                }
                // (a test crate whose root writes `extern crate proc_macro;`: the API too, as its lib or bin has it)
                if pm_api && uses_proc_macro(&t.path) && !deps.iter().any(|d| d == "proc_macro") {
                    deps.push("proc_macro".into());
                }
                let mut aliases: Vec<(String, String)> = dev_aliases.iter().filter(|x| deps.contains(&x.1)).cloned().collect();
                if let (true, Some(l)) = (with_lib, lib) {
                    let actual = &lib_names[&m];
                    if &l.name != actual {
                        aliases.push((l.name.clone(), actual.clone()));
                    }
                }
                let kind = if t.kind.iter().any(|k| k == "test") { "test" } else if t.kind.iter().any(|k| k == "bin") { "bin" } else { "lib" };
                let mut name = format!("{}_{kind}_test", t.name.replace('-', "_"));
                while used_names.contains(&name) || crates.iter().any(|c| c.name == name) {
                    name.push('_');
                }
                // (the executable is named after the crate's unique name: two packages' targets cannot share it)
                let exe = name.clone();
                let (mut cfgs, mut env) = build_script::crate_env(&pk.m, &t.name, bs_out.get(&n));
                // (`cfg(test)` with the harness or without it (`harness = false`), as cargo builds a test target)
                if !t.harness {
                    cfgs.push(("test".into(), None));
                }
                if kind == "bin" {
                    env.push(("CARGO_BIN_NAME".into(), t.name.clone()));
                }
                env.push(("CARGO_PRIMARY_PACKAGE".into(), "1".into()));
                env.push(("CARGO_CRATE_NAME".into(), t.name.replace('-', "_")));
                // (an integration test finds the package's binaries by `CARGO_BIN_EXE_<name>`)
                if kind == "test" {
                    let out = out_dir(g, o);
                    for (b, e) in &built_bins {
                        if pk.m.bins.iter().any(|x| &x.name == b) {
                            let wasm = o.target.as_deref() == Some("wasm32-unknown-unknown");
                            env.push((format!("CARGO_BIN_EXE_{b}"), if wasm { out.join(format!("{e}.wasm")) } else { out.join(e) }.display().to_string()));
                        }
                    }
                }
                node_of.push(n);
                crates.push(CrateSpec {
                    name,
                    root: t.path.clone(),
                    display: display(&t.path),
                    lib: false,
                    edition: Some(parse_edition(&t.edition)?),
                    deps,
                    aliases,
                    features: r.nodes[&n].features.iter().cloned().collect(),
                    exe: Some(format!("{exe}.test")),
                    cfgs,
                    env,
                    // (`harness = false`: its own `main`; `cfg(test)` comes from `cfgs` above)
                    native_archives: bs_out.get(&n).filter(|_| !with_lib)
                        .map_or_else(Vec::new, |output| output.native_archives(&pk.m.dir)),
                    proc_macro: None,
                    proc_macro_key: None,
                    derive_helpers: vec![],
                    shared: false,
                    cap_lints: pk.source.is_some(),
                    test: t.harness,
                });
                labels.push((crates.len() - 1, label, t.harness, t.name.clone()));
            }
        }
    }
    // (a crate that uses one of a stub's derives or attributes: an error, as zustc would drop the attribute. Each crate
    //  is read as zustc reads it: its module tree, with its features and cfgs. Only the proc-macro crates it reaches
    //  count, directly or through the libraries that re-export them)
    if !pm_macros.is_empty() {
        // (zustc's target for the crate's cfg: zago's Target is cargo's view of the same triple)
        let zt = zust_core::target::Target::by_triple(&target.triple).unwrap_or_default();
        let mut reach: BTreeMap<Node, Vec<usize>> = BTreeMap::new();
        // (the test crates, with or without a harness: they link the dev-dependencies)
        let test_crates: Vec<usize> = labels.iter().map(|l| l.0).collect();
        for (k, (c, &n)) in crates[n_stubs..].iter().zip(&node_of).enumerate() {
            let is_test_crate = test_crates.contains(&(n_stubs + k));
            let mut pm_deps = pm_reach(g, &r, n, &mut reach);
            // (a test crate also links the package's dev-dependencies: the proc macros they are or reach count too.
            //  Added here, not in the memo, which holds the normal dependencies' reach)
            if is_test_crate {
                for &(ei, t) in &r.nodes[&n].edges {
                    if g.decl(n.0, &g.edges[n.0][ei]).kind != crate::manifest::DepKind::Dev || t.0 == n.0 {
                        continue;
                    }
                    let more = if g.pkgs[t.0].m.is_proc_macro() { vec![t.0] } else { pm_reach(g, &r, t, &mut reach) };
                    for p in more {
                        if !pm_deps.contains(&p) {
                            pm_deps.push(p);
                        }
                    }
                }
            }
            if pm_deps.is_empty() {
                continue;
            }
            // (a test crate is configured with `test`, as zustc builds it (one without a harness has it in its cfgs))
            let mut cfgs = c.cfgs.clone();
            if c.test && !cfgs.iter().any(|x| x.0 == "test" && x.1.is_none()) {
                cfgs.push(("test".to_string(), None));
            }
            let cfg = zust_core::cfg::CfgSet { features: c.features.clone(), debug_assertions: !o.release, target: zt, cfgs, env: c.env.clone(), test_harness: c.test, ..Default::default() };
            let text = match zust_core::srcmap::load_crate(&c.root, &c.display, &cfg) {
                Ok((t, _)) => t,
                Err(e) => match errs.as_mut() {
                    Some(v) => {
                        v.push((c.name.clone(), e));
                        continue;
                    }
                    None => return Err(e),
                },
            };
            let u = proc_macro_stub::uses_in(&text);
            for (p, m) in pm_macros.iter().filter(|(p, _)| pm_deps.contains(p)) {
                if let Some(h) = u.hit(m) {
                    let pk = &g.pkgs[*p].m;
                    let why = format!("uses {h} of the proc-macro crate `{} v{}`: proc macros cannot run yet (mizchi/zust#29)", pk.name, pk.version);
                    match errs.as_mut() {
                        Some(v) => {
                            v.push((c.name.clone(), why));
                            break;
                        }
                        None => return Err(format!("`{}` {why}", c.name)),
                    }
                }
            }
        }
    }
    if let Some(v) = errs.as_mut() {
        for (c, n) in crates[n_stubs..].iter().zip(&node_of) {
            if let Some(e) = bs_err.get(n) {
                v.push((c.name.clone(), e.clone()));
            }
        }
    }
    Ok((crates, labels))
}

/// The `required-features` of a bin that are off (`dep/feat` is a feature of the dependency `dep`, on the node this
/// package's edge reaches)
/// `zago test`: whether the test crate of a target is built (label: `pkg (lib)`, `pkg (bin x)`, `pkg (test x)`). With
/// `--lib`, `--bin x`, `--test x` .. (BuildOpts::test_targets) only those are; `test = false` leaves a target out,
/// unless it is named (`--lib`, `--bin x`, `--test x`), as cargo runs it then; `--bins` and `--tests` do not name one
fn test_unit_selected(o: &BuildOpts, label: &str, t: &crate::manifest::Target) -> bool {
    let named = |w: &str| w == "(lib)" || (w.ends_with(')') && (w.starts_with("(bin ") || w.starts_with("(test ")));
    if o.test_targets.is_empty() {
        return t.test;
    }
    o.test_targets.iter().any(|w| label.contains(w.as_str()) && (t.test || named(w)))
}

fn missing_features<'a>(g: &Graph, r: &resolve::Resolved, n: Node, b: &'a crate::manifest::Target) -> Vec<&'a String> {
    let on = |f: &String| -> bool {
        match f.split_once('/') {
            Some((dep, feat)) => r.nodes[&n].edges.iter().any(|&(ei, t)| {
                g.decl(n.0, &g.edges[n.0][ei]).name == dep.trim_end_matches('?') && r.nodes.get(&t).is_some_and(|s| s.features.contains(feat))
            }),
            None => r.nodes[&n].features.contains(f),
        }
    };
    b.required_features.iter().filter(|f| !on(f)).collect()
}

/// The proc-macro packages a node reaches through its normal dependencies (a library may re-export them)
fn pm_reach(g: &Graph, r: &resolve::Resolved, n: Node, memo: &mut BTreeMap<Node, Vec<usize>>) -> Vec<usize> {
    if let Some(v) = memo.get(&n) {
        return v.clone();
    }
    let mut v: Vec<usize> = vec![];
    for &(ei, t) in &r.nodes[&n].edges {
        if g.decl(n.0, &g.edges[n.0][ei]).kind != crate::manifest::DepKind::Normal {
            continue;
        }
        let more = if g.pkgs[t.0].m.is_proc_macro() { vec![t.0] } else { pm_reach(g, r, t, memo) };
        for p in more {
            if !v.contains(&p) {
                v.push(p);
            }
        }
    }
    memo.insert(n, v.clone());
    v
}

/// A node's normal dependencies, as zustc's workspace names them (the library names), and those it renames: (the
/// name it uses, the library's name), rustc's `--extern common=..` (`common = { package = "crypto-common" }`)
/// (`dev`: the dev-dependencies too, for a test crate)
pub(crate) fn deps_of(g: &Graph, r: &resolve::Resolved, lib_names: &BTreeMap<usize, String>, n: Node, dev: bool) -> (Vec<String>, Vec<(String, String)>) {
    let mut out: Vec<String> = vec![];
    let mut aliases: Vec<(String, String)> = vec![];
    for &(ei, t) in &r.nodes[&n].edges {
        let d = g.decl(n.0, &g.edges[n.0][ei]);
        if d.kind != crate::manifest::DepKind::Normal && !(dev && d.kind == crate::manifest::DepKind::Dev) {
            continue;
        }
        let to = &g.pkgs[t.0].m;
        let Some(actual) = lib_names.get(&t.0) else { continue };
        let name = extern_name(d, to);
        if &name != actual && !aliases.iter().any(|x| x.0 == name) {
            aliases.push((name, actual.clone()));
        }
        if !out.contains(actual) {
            out.push(actual.clone());
        }
    }
    (out, aliases)
}

/// The workspace as `zustc build` reads it (`-v`)
pub fn ws_text(crates: &[CrateSpec]) -> String {
    ws_text_in(crates, false)
}

/// ws_text, with the environment's values left out when `redact` (for a log: a build script's `rustc-env` may pass a
/// secret on)
fn ws_text_in(crates: &[CrateSpec], redact: bool) -> String {
    let mut s = String::new();
    for c in crates {
        let f = if c.features.is_empty() { String::new() } else { format!(" features={}", c.features.join(",")) };
        let mut e = match &c.exe {
            Some(e) if *e != c.name => format!(" exe={e}"),
            _ => String::new(),
        };
        if let Some(edition) = c.edition {
            e.push_str(&format!(" edition={edition}"));
        }
        let esc = zust_core::session::ws_escape;
        for (k, v) in &c.cfgs {
            match v {
                Some(v) => e.push_str(&format!(" cfg={}={}", esc(k), esc(v))),
                None => e.push_str(&format!(" cfg={}", esc(k))),
            }
        }
        for (k, v) in &c.env {
            e.push_str(&format!(" env={}={}", esc(k), if redact { "…".to_string() } else { esc(v) }));
        }
        for archive in &c.native_archives {
            e.push_str(&format!(" native-archive={}", esc(&archive.to_string_lossy())));
        }
        match &c.proc_macro {
            Some(Artifact::Dylib(p)) => e.push_str(&format!(" pm={}", esc(&p.display().to_string()))),
            Some(Artifact::Worker { path, macros, .. }) => {
                let exports = macros.iter().map(|(name, kind)| kind.worker_export(name)).collect::<Vec<_>>().join(",");
                e.push_str(&format!(" pm-worker={}={}", esc(&exports), esc(&path.display().to_string())));
            }
            None => {}
        }
        if c.test {
            e.push_str(" test=true");
        }
        if c.cap_lints {
            e.push_str(" cap-lints=allow");
        }
        // (a dependency under another name: `extern=common=crypto_common`, in its place)
        let deps: Vec<String> = c
            .deps
            .iter()
            .map(|d| match c.aliases.iter().filter(|x| x.1 == *d).map(|x| format!("extern={}={d}", x.0)).collect::<Vec<_>>() {
                v if v.is_empty() => d.clone(),
                v => v.join(" "),
            })
            .collect();
        s.push_str(&format!("{} {} {} {}{f}{e}\n", if c.lib { "lib" } else { "bin" }, c.name, c.root.display(), deps.join(" ")));
    }
    s
}

/// The backend for native code: Cranelift with the `backends` feature (the zago binary, as the zustc binary), else
/// `None`, which is minclif, the backend zust-core has (a library user such as zust-analyzer, which does not link
/// Cranelift)
pub fn native_backend() -> Option<zust_core::session::Backend> {
    #[cfg(feature = "backends")]
    return Some(zustc::clif_backend::compile);
    #[cfg(not(feature = "backends"))]
    None
}

/// zustc's options for a build (or a check) with `o`: the target's backend and module writer
pub(crate) fn session_opts(o: &BuildOpts, out: &Path) -> R<Options> {
    // (the store of registry crates' outputs shared by projects: `ZUST_STORE=1` or a directory)
    let mut opts = Options { opt: o.release, time: o.time, no_cache: o.no_cache, store: zust_core::store::Store::from_env(), exits_after: o.exits_after, ..Options::default() };
    opts.workspace_output_root = Some(out.to_owned());
    if let Some(j) = o.jobs {
        opts.jobs = j;
    }
    match o.target.as_deref() {
        None | Some("x86_64-unknown-linux-gnu") => {
            opts.backend = native_backend();
            opts.prefer_minclif = !o.release;
        }
        #[cfg(feature = "backends")]
        Some("wasm32-unknown-unknown") => {
            opts.backend = Some(zustc::wasm_backend::compile);
            opts.module_writer = Some(zustc::wasm_backend::write_module);
            opts.module_archive_linker = Some(zust_wasm::link_archives);
            opts.component_module_writer = Some(zust_wasm::write_component_module);
            opts.target = zustc::target::Target::Wasm32;
        }
        #[cfg(not(feature = "backends"))]
        Some("wasm32-unknown-unknown") => return Err("the target `wasm32-unknown-unknown` needs zago's `backends` feature".to_string()),
        Some(t) => return Err(format!("unknown target `{t}`")),
    }
    Ok(opts)
}

/// `zago check`: the crates a build would compile (build scripts and proc macros run as for a build), each one
/// checked (Session::check_workspace) and none compiled to an object. Each crate's errors (`file:line:col:
/// message`), in dependency order. A crate's errors do not stop the check of the crates after it
pub fn check(g: &Graph, o: &BuildOpts) -> R<Vec<CrateCheck>> {
    let out = out_dir(g, o);
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let _lock = build_script::lock_file(&out.join(".zago-lock"))?;
    let mut errs = vec![];
    let (crates, _) = plan_keeping(g, o, Some(&mut errs), false)?;
    let mut s = Session::new(session_opts(o, &out)?);
    let units = workspace_dir(&out, &crates);
    prepare_workspace(&units, &[]);
    let r = s.check_workspace(&crates, &units, errs);
    s.finish();
    r
}

pub fn build(g: &Graph, o: &BuildOpts) -> R<Built> {
    let out = out_dir(g, o);
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    // (one zago build at a time in a target directory, as cargo locks its build directory: the OUT_DIR a build script
    //  filled stays the one this build's crates read)
    let _lock = build_script::lock_file(&out.join(".zago-lock"))?;
    let (crates, labels) = plan_keeping(g, o, None, true)?;
    if o.verbose {
        let ws = ws_text(&crates);
        let p = out.join("zago-ws.txt");
        let _ = std::fs::write(&p, &ws);
        eprint!("{}", ws_text_in(&crates, true));
        eprintln!("(written to {}, with the environment's values)", p.display());
    }
    let opts = session_opts(o, &out)?;
    let wasm = opts.module_writer.is_some();
    // (its writes finished, and, for a process that exits after it (BuildOpts::exits_after), what it holds left to the
    // exit, the error's too)
    let mut s = Session::new(opts);
    let units = workspace_dir(&out, &crates);
    prepare_workspace(&units, if o.no_cache { &[] } else { &crates });
    if crates.iter().any(|c| !c.native_archives.is_empty()) {
        crate::fresh::stop();
    }
    // Switching features can select an already built unit but replace
    // the public executable. Its pre-publication observations would
    // fail revalidation, so avoid collecting them in the first place.
    #[cfg(target_os = "linux")]
    if crate::fresh::recording() && crates.iter().filter_map(|c| c.exe.as_ref())
        .any(|name| !already_published(&units.join(name), &out.join(name)).unwrap_or(false))
    {
        crate::fresh::stop();
    }
    crate::fresh::workspace(&units, &crates);
    let r = s.build_workspace(&crates, &units);
    s.finish();
    if !r?.from_stamp {
        crate::fresh::stop();
    }
    for exe in crates.iter().filter_map(|c| c.exe.as_ref()) {
        let file = if wasm { format!("{exe}.wasm") } else { exe.clone() };
        let dst = out.join(&file);
        crate::fresh::observe(&dst);
        publish_binary(&units.join(&file), &dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    }
    crate::fresh::finish(&out);
    // (wasm32: a bin is the module `<name>.wasm`)
    let is_test: Vec<usize> = labels.iter().map(|l| l.0).collect();
    let bins = crates
        .iter()
        .enumerate()
        .filter(|(i, _)| !is_test.contains(i))
        .filter_map(|(_, c)| c.exe.as_ref().map(|e| (e.clone(), if wasm { out.join(format!("{e}.wasm")) } else { out.join(e) })))
        .collect();
    let tests = labels
        .into_iter()
        .filter_map(|(i, label, harness, target)| {
            let c = &crates[i];
            let dir = c.env.iter().find(|(k, _)| k == "CARGO_MANIFEST_DIR").map(|(_, v)| PathBuf::from(v)).unwrap_or_else(|| g.ws_dir.clone());
            c.exe.as_ref().map(|e| crate::test_runner::TestExe { label, target, exe: if wasm { out.join(format!("{e}.wasm")) } else { out.join(e) }, dir, harness })
        })
        .collect();
    Ok(Built { out_dir: out, bins, tests, crates })
}

#[test]
fn cached_derive_helpers_follow_source_and_cfg() {
    let stub = std::env::temp_dir().join(format!("zago-helpers-{}.rs", std::process::id()));
    let stamp = stub.with_extension("helpers");
    let src = r#"#[cfg(feature = "enabled")]
#[proc_macro_derive(First, attributes(a, b))]
pub fn derive_first() {}
#[cfg(debug_assertions)]
#[proc_macro_derive(Second, attributes(c))]
pub fn derive_second() {}"#;
    let enabled = BTreeSet::from(["enabled".to_string()]);
    let first = vec![("First".to_string(), "a".to_string()), ("First".to_string(), "b".to_string())];
    assert_eq!(derive_helpers(&stub, src, &enabled, &[], false, true), first);
    assert!(stamp.exists());
    assert_eq!(derive_helpers(&stub, src, &enabled, &[], false, true), first);
    assert!(derive_helpers(&stub, src, &BTreeSet::new(), &[], false, true).is_empty());
    assert_eq!(derive_helpers(&stub, src, &enabled, &[], true, true).len(), 3);
    let changed = src.replace("a, b", "other");
    assert_eq!(derive_helpers(&stub, &changed, &enabled, &[], true, true).len(), 2);
    std::fs::write(&stamp, "bad stamp").unwrap();
    assert_eq!(derive_helpers(&stub, src, &enabled, &[], false, true), first);
    let gated = src.replace("feature = \"enabled\"", "host_mode");
    let cfgs = [("host_mode".into(), None)];
    assert_eq!(derive_helpers(&stub, &gated, &enabled, &cfgs, false, true), first);
    assert!(derive_helpers(&stub, &gated, &enabled, &[], false, true).is_empty());
    std::fs::remove_file(stamp).unwrap();
}

#[cfg(all(test, feature = "backends"))]
#[test]
fn native_dev_backend_has_its_own_cache_identity() {
    let opts = session_opts(&BuildOpts::default(), Path::new("target")).unwrap();
    let pure = Options { prefer_minclif: false, ..opts.clone() };
    assert_ne!(opts.backend_id(), pure.backend_id());
    assert_ne!(opts.backend_id(), Options::default().backend_id());
    let release = session_opts(&BuildOpts { release: true, ..BuildOpts::default() }, Path::new("target")).unwrap();
    assert_eq!(release.backend_id(), pure.backend_id());
    let worker = worker_options(&BuildOpts { release: true, ..BuildOpts::default() }, None);
    assert!(worker.opt);
    assert_eq!(worker.backend_id(), opts.backend_id());
    assert_ne!(worker.backend_id(), release.backend_id());
    let mut other = opts;
    other.target = zust_core::target::Target::Aarch64Linux;
    let arm = other.backend_id();
    other.prefer_minclif = false;
    assert_eq!(other.backend_id(), arm);
}
