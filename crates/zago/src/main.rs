//! The `zago` command: `build`, `run`, `test`, `metadata`, `clean` (cargo's flags for them).

use std::path::PathBuf;
use zago::compile::{self, BuildOpts};
use zago::platform::Target;
use zago::resolve::{self, Mode, Opts};

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

const USAGE: &str = "usage: zago <command> [options]

commands:
  build     build the package (or every member of a virtual workspace) with zustc
  run       build, then run a binary (arguments after `--` go to it)
  check     check every crate a build compiles, and report each one's errors (all the fns' bodies' errors of a
            crate, not only the first); writes no objects
  test      build the test crates (unit tests of the lib and bins, tests/*.rs) and run every test in a process
            of its own, all at once: `zago test [filter] [-- libtest args]`
  metadata  the package graph as JSON, as `cargo metadata --format-version 1` writes it
  clean     remove target/zust
  store     the store of registry crates' outputs shared by projects (ZUST_STORE, below):
            `zago store stats`, `zago store gc [--max <size>]` (512M, 4G; default ZUST_STORE_MAX)

options:
  --manifest-path <Cargo.toml>   the package (default: the nearest Cargo.toml)
  -p, --package <name>           only this member of the workspace (again for more; `name@version` too)
  --workspace                    every member of the workspace
  -r, --release                  optimize (zustc -O); output in target/zust/release
  -F, --features <a,b>           features of the package (`dep/feat` for a dependency's)
  --all-features, --no-default-features
  --target <triple>              x86_64-unknown-linux-gnu (default) or wasm32-unknown-unknown
  --bin <name>                   only this binary (build) / the binary to run (run)
  -j <n>                         parallel jobs
  -v                             print the zustc workspace (also written to target/zust/<profile>/zago-ws.txt)
  --build-script-compiler <c>    auto (zustc, else rustc; default), zustc or rustc
  --proc-macro-compiler <c>      auto (zustc first on Linux x86-64 debug builds), zustc or rustc
  --time                         zustc's timings
  --filter-platform <triple>     (metadata) only the dependencies of that platform
  --doc                          (test) only the selected libraries' doc tests
  --lib / --test <name>          (test) only the lib's unit tests / that integration test (also --bin <name>,
                                 --bins, --tests)
  --no-run                       (test) build the tests, do not run them
  --no-fail-fast / --fail-fast   (test) run every test (the default) / stop starting tests after a failure
  after `--` (test): <filter>, --exact, --skip <s>, --ignored, --include-ignored, --list, --test-threads <n>
    (--nocapture, --show-output are accepted: a failure's output is always shown)
  ZAGO_TEST_TIMEOUT=<secs> (300) stops a test, ZAGO_TEST_SLOW=<secs> (60) marks it slow
  ZUST_STORE=1 (or a directory) shares the outputs of registry crates between projects, in
    $XDG_CACHE_HOME/zust/store (~/.cache/zust/store); ZUST_STORE_MAX=<size> (2G) is its budget
  --locked / --frozen       fail where Cargo.lock lacks a dependency the manifests declare (zago adds it otherwise,
                            when the lock has a package that fits)
  --offline                 pass --offline to Cargo for lock resolution and source fetching
  --frozen                  combine --locked and --offline";

fn die(m: &str) -> ! {
    eprintln!("error: {m}");
    std::process::exit(1)
}

/// `zago store stats` / `zago store gc [--max <size>]`
fn store_cmd(args: Vec<String>) {
    let Some(st) = zust_core::store::Store::from_env() else { die("no store: set ZUST_STORE=1 (or a directory)") };
    let mib = |b: u64| b as f64 / (1u64 << 20) as f64;
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["stats"] => {
            let u = st.stats();
            println!("{}: {} entries, {:.1} MiB of {:.1} MiB", st.dir.display(), u.entries, mib(u.bytes), mib(st.max));
        }
        ["gc"] | ["gc", "--max", _] => {
            let max = match args.get(2) {
                Some(m) => zust_core::store::parse_size(m).unwrap_or_else(|| die(&format!("`{m}` is not a size (512M, 4G)"))),
                None => st.max,
            };
            let u = st.gc(max);
            println!("removed {} entries ({:.1} MiB): {} entries, {:.1} MiB left", u.removed, mib(u.freed), u.entries, mib(u.bytes));
        }
        _ => die(&format!("usage: zago store stats | zago store gc [--max <size>]\n\n{USAGE}")),
    }
}

/// glibc's malloc as a build wants it: transparent huge pages for the heap, which grows 64 MiB at a time, and
/// allocations up to 64 MiB taken from it, not mapped one by one. A check reads and writes a few hundred megabytes of
/// short-lived memory: most of its kernel time went to faulting in fresh pages (an edited check of a crate with a
/// large dependency graph had 100k minor faults; these settings leave a few thousand)
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const MALLOC_TUNABLES: &str = "glibc.malloc.hugetlb=1:glibc.malloc.mmap_threshold=67108864:glibc.malloc.top_pad=67108864";

/// The process again with MALLOC_TUNABLES, which glibc reads at its start only (GLIBC_TUNABLES); the started one
/// puts back the environment it was given, for the processes it starts. The user's own tunables come after these
/// and win. `ZAGO_NO_MALLOC_TUNING=1`: not done
fn tune_malloc() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        use std::os::unix::process::CommandExt;
        // (the environment's GLIBC_TUNABLES before these were put first: empty when it had none)
        const GIVEN: &str = "ZAGO_GIVEN_GLIBC_TUNABLES";
        if let Some(given) = std::env::var_os(GIVEN) {
            // SAFETY: the first thing the process does, before any other thread starts
            unsafe {
                if given.is_empty() {
                    std::env::remove_var("GLIBC_TUNABLES");
                } else {
                    std::env::set_var("GLIBC_TUNABLES", &given);
                }
                std::env::remove_var(GIVEN);
            }
            return;
        }
        if std::env::var_os("ZAGO_NO_MALLOC_TUNING").is_some() {
            return;
        }
        // (not under valgrind: its client's /proc/self/exe is valgrind's tool, which refuses to be started so, and the
        //  process it would start runs without it. The client's environment preloads valgrind's core library)
        if std::env::var_os("LD_PRELOAD").is_some_and(|p| p.to_string_lossy().contains("vgpreload")) {
            return;
        }
        let given = std::env::var_os("GLIBC_TUNABLES").unwrap_or_default();
        let mut tunables = std::ffi::OsString::from(MALLOC_TUNABLES);
        if !given.is_empty() {
            tunables.push(":");
            tunables.push(&given);
        }
        let mut args = std::env::args_os();
        let Some(arg0) = args.next() else { return };
        // (on a failure the process goes on as it is)
        let _ = std::process::Command::new("/proc/self/exe").arg0(arg0).args(args).env("GLIBC_TUNABLES", tunables).env(GIVEN, given).exec();
    }
}

fn main() {
    tune_malloc();
    let mut args = std::env::args().skip(1).collect::<Vec<_>>().into_iter().peekable();
    let cmd = match args.next() {
        Some(c) if !c.starts_with('-') => c,
        Some(c) if c == "--version" || c == "-V" => {
            println!("zago {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2)
        }
    };
    if cmd == "store" {
        store_cmd(args.collect());
        return;
    }
    let mut manifest: Option<PathBuf> = None;
    let mut o = BuildOpts::default();
    let mut filter: Option<String> = None;
    let mut rest: Vec<String> = vec![];
    // (`zago test`: the test name before `--`, which targets, --no-run, fail-fast)
    let mut test_filter: Vec<String> = vec![];
    let mut only: Vec<String> = vec![];
    let mut docs_only = false;
    let mut no_run = false;
    let mut fail_fast = false;
    // (`-p` / `--package`, `--workspace`: the members to build in place of the default selection)
    let mut packages: Vec<String> = vec![];
    let mut workspace = false;
    let mut locked = false;
    let mut offline = false;
    while let Some(a) = args.next() {
        let mut val = |name: &str| args.next().unwrap_or_else(|| die(&format!("`{name}` needs a value")));
        match a.as_str() {
            "--" => {
                rest.extend(args.by_ref());
                break;
            }
            "--manifest-path" => manifest = Some(val(&a).into()),
            "-p" | "--package" => packages.push(val(&a)),
            "--workspace" | "--all" => workspace = true,
            "-r" | "--release" => o.release = true,
            "-F" | "--features" => o.features.extend(val(&a).split([',', ' ']).filter(|f| !f.is_empty()).map(str::to_string)),
            "--all-features" => o.all_features = true,
            "--no-default-features" => o.no_default = true,
            "--target" => o.target = Some(val(&a)),
            // (`zago test --bin x`: that bin's unit tests; the bins are built only for the integration tests that run,
            //  for `CARGO_BIN_EXE_`, as cargo builds them)
            "--bin" if cmd == "test" || cmd == "t" => only.push(format!("(bin {})", val(&a))),
            "--bin" => o.bins.push(val(&a)),
            "-j" | "--jobs" => o.jobs = Some(val(&a).parse().unwrap_or_else(|_| die("`-j` needs a number"))),
            "-v" | "--verbose" => o.verbose = true,
            "--time" => o.time = true,
            "--build-script-compiler" => {
                o.bs_compiler = zago::build_script::Compiler::parse(&val(&a)).unwrap_or_else(|| die("`--build-script-compiler` is auto, zustc or rustc"))
            }
            "--proc-macro-compiler" => {
                o.pm_compiler = zago::build_script::Compiler::parse(&val(&a)).unwrap_or_else(|| die("`--proc-macro-compiler` is auto, zustc or rustc"))
            }
            "--no-cache" => o.no_cache = true,
            "--filter-platform" => filter = Some(val(&a)),
            "--format-version" => {
                if val(&a) != "1" {
                    die("only `--format-version 1` exists");
                }
            }
            "--locked" => locked = true,
            "--offline" => offline = true,
            "--frozen" => {
                locked = true;
                offline = true;
            }
            "-q" | "--quiet" => {}
            "--doc" if cmd == "test" || cmd == "t" => docs_only = true,
            "--lib" if cmd == "test" || cmd == "t" => only.push("(lib)".into()),
            "--bins" if cmd == "test" || cmd == "t" => only.push("(bin ".into()),
            // (cargo's `--tests`: every target that has tests, unit tests too)
            "--tests" if cmd == "test" || cmd == "t" => only.push(String::new()),
            "--test" if cmd == "test" || cmd == "t" => only.push(format!("(test {})", val(&a))),
            "--no-run" if cmd == "test" || cmd == "t" => no_run = true,
            "--no-fail-fast" if cmd == "test" || cmd == "t" => fail_fast = false,
            "--fail-fast" if cmd == "test" || cmd == "t" => fail_fast = true,
            s if (cmd == "test" || cmd == "t") && !s.starts_with('-') => test_filter.push(s.to_string()),
            s if s.starts_with("--manifest-path=") => manifest = Some(s["--manifest-path=".len()..].into()),
            s if s.starts_with("--package=") => packages.push(s["--package=".len()..].to_string()),
            s if s.starts_with("-p") && s.len() > 2 => packages.push(s[2..].to_string()),
            s if s.starts_with("--features=") => o.features.extend(s["--features=".len()..].split(',').filter(|f| !f.is_empty()).map(str::to_string)),
            s if s.starts_with("--target=") => o.target = Some(s["--target=".len()..].to_string()),
            s if s.starts_with("--filter-platform=") => filter = Some(s["--filter-platform=".len()..].to_string()),
            s if s.starts_with("-j") && s.len() > 2 => o.jobs = Some(s[2..].parse().unwrap_or_else(|_| die("`-j` needs a number"))),
            s => die(&format!("unknown option `{s}`\n\n{USAGE}")),
        }
    }
    let path = resolve::find_manifest(manifest.as_deref()).unwrap_or_else(|e| die(&e));
    let builds = matches!(cmd.as_str(), "build" | "b" | "check" | "c" | "run" | "r" | "test" | "t");
    o.test = matches!(cmd.as_str(), "test" | "t");
    let prepare = |action: &str, original: &str| {
        let mut cargo = std::process::Command::new("cargo");
        cargo.arg(action).arg("--manifest-path").arg(&path);
        if offline { cargo.arg("--offline"); }
        if locked { cargo.arg("--locked"); }
        eprintln!("    Running `cargo {action}` for {}", path.display());
        match cargo.status() {
            Ok(s) if s.success() => Ok(()),
            Ok(s) => Err(format!("`cargo {action}` failed ({s})")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(original.to_string()),
            Err(e) => Err(format!("running `cargo {action}`: {e}")),
        }
    };
    let select = |mut graph: resolve::Graph| {
        if !packages.is_empty() || workspace {
            graph.select(&packages, workspace).unwrap_or_else(|e| die(&e));
        }
        graph
    };
    let graph = if builds { resolve::load_or_prepare(&path, locked, prepare) } else { resolve::load(&path, locked) };
    let mut g = select(graph.unwrap_or_else(|e| die(&e)));
    if builds && g.pkgs.iter().any(|p| p.missing) {
        let (_, _, _, active) = compile::active_packages(&g, &o).unwrap_or_else(|e| die(&e));
        if let Err(missing) = active.check_sources(&g) {
            prepare("fetch", &missing).unwrap_or_else(|e| die(&e));
            g = select(resolve::load(&path, locked).unwrap_or_else(|e| die(&e)));
        }
    }
    match cmd.as_str() {
        "build" | "b" => {
            let t0 = std::time::Instant::now();
            o.exits_after = true;
            compile::build(&g, &o).unwrap_or_else(|e| die(&e));
            eprintln!("    Finished `{}` profile in {:.2}s (zustc)", if o.release { "release" } else { "dev" }, t0.elapsed().as_secs_f64());
        }
        "check" | "c" => {
            let t0 = std::time::Instant::now();
            o.exits_after = true;
            let checks = compile::check(&g, &o).unwrap_or_else(|e| die(&e));
            let n: usize = checks.iter().map(|c| c.errors.len()).sum();
            for c in &checks {
                for d in &c.errors {
                    eprintln!("error: crate `{}`: {d}", c.name);
                }
                if let Some(dep) = &c.blocked_by {
                    eprintln!("warning: crate `{}` not checked: its dependency `{dep}` could not be read or expanded", c.name);
                }
            }
            if n > 0 {
                let bad = checks.iter().filter(|c| !c.errors.is_empty()).count();
                eprintln!("error: {n} error{} in {bad} crate{}", if n == 1 { "" } else { "s" }, if bad == 1 { "" } else { "s" });
                std::process::exit(1);
            }
            eprintln!("    Finished checking {} crate{} in {:.2}s (zustc)", checks.len(), if checks.len() == 1 { "" } else { "s" }, t0.elapsed().as_secs_f64());
        }
        "run" | "r" => {
            // (without `--bin`: the `default-run` of the selected package, as cargo chooses)
            if o.bins.is_empty() {
                if let [p] = compile::selection(&g).as_slice() {
                    if let Some(d) = g.pkgs[*p].m.default_run.clone() {
                        o.bins.push(d);
                    }
                }
            }
            let built = compile::build(&g, &o).unwrap_or_else(|e| die(&e));
            let exe = match built.bins.as_slice() {
                [] => die("no binary to run"),
                [(_, e)] => e.clone(),
                many => die(&format!("several binaries ({}): choose one with `--bin`", many.iter().map(|b| b.0.as_str()).collect::<Vec<_>>().join(", "))),
            };
            // (a wasm32 module runs under the runner cargo's variable names, as `cargo run` runs it)
            let mut cmd = if exe.extension().is_some_and(|x| x == "wasm") {
                let var = "CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER";
                let runner = std::env::var(var).unwrap_or_default();
                let mut words = runner.split_whitespace();
                let Some(prog) = words.next() else {
                    die(&format!("{} is a wasm32 module: set {var} to a program that runs it (`node tests/wasm/run.mjs` in this repository)", exe.display()))
                };
                let mut c = std::process::Command::new(prog);
                c.args(words).arg(&exe);
                c
            } else {
                std::process::Command::new(&exe)
            };
            let st = cmd.args(&rest).status().unwrap_or_else(|e| die(&format!("{}: {e}", exe.display())));
            std::process::exit(st.code().unwrap_or(101));
        }
        "test" | "t" => {
            if docs_only && (!only.is_empty() || no_run) {
                die("`--doc` cannot be combined with other test targets or `--no-run`");
            }
            if docs_only && !compile::selection(&g).iter().any(|&i| g.pkgs[i].m.lib.is_some()) {
                die("no library targets found");
            }
            o.test_targets = if docs_only { vec!["(doc)".into()] } else { only.clone() };
            let t0 = std::time::Instant::now();
            let built = compile::build(&g, &o).unwrap_or_else(|e| die(&e));
            eprintln!("    Finished `{}` profile in {:.2}s (zustc)", if o.release { "release" } else { "dev" }, t0.elapsed().as_secs_f64());
            // (the targets asked for: `--lib`, `--bins`, `--tests`, `--test x`)
            // (`--test x` and `--bin x` name targets that must exist)
            for w in only.iter().filter(|w| w.ends_with(')')) {
                if !built.tests.iter().any(|t| t.label.ends_with(w.as_str())) {
                    let (what, name) = w[1..w.len() - 1].split_once(' ').unwrap_or(("test", ""));
                    die(&format!("no {what} target named `{name}`"));
                }
            }
            let exes: Vec<_> = built.tests.iter().filter(|t| only.is_empty() || only.iter().any(|w| t.label.contains(w.as_str()))).cloned().collect();
            if no_run {
                for t in &exes {
                    eprintln!("  Executable {} ({})", t.label, t.exe.display());
                }
                return;
            }
            let mut ro = zago::test_runner::RunOpts { filters: test_filter, fail_fast, ..Default::default() };
            let secs = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<f64>().ok()).map(std::time::Duration::from_secs_f64);
            if let Some(t) = secs("ZAGO_TEST_TIMEOUT") {
                ro.timeout = t;
            }
            if let Some(t) = secs("ZAGO_TEST_SLOW") {
                ro.slow = t;
            }
            // (libtest's arguments, after `--`)
            let mut it = rest.iter();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--exact" => ro.exact = true,
                    "--ignored" => ro.ignored = true,
                    "--include-ignored" => ro.include_ignored = true,
                    "--list" => ro.list = true,
                    "--skip" => ro.skip.extend(it.next().cloned()),
                    "--test-threads" => ro.threads = it.next().and_then(|n| n.parse().ok()).unwrap_or_else(|| die("`--test-threads` needs a number")),
                    s if s.starts_with("--test-threads=") => ro.threads = s[15..].parse().unwrap_or_else(|_| die("`--test-threads` needs a number")),
                    "--nocapture" | "--show-output" | "-q" | "--quiet" => {}
                    "--format" | "--color" => {
                        it.next();
                    }
                    s if s.starts_with('-') => die(&format!("unknown test option `{s}`")),
                    s => ro.filters.push(s.to_string()),
                }
            }
            let units_ok = docs_only || zago::test_runner::run(&exes, &ro, &built.out_dir.join("test-times"))
                .unwrap_or_else(|e| die(&e)).ok();
            let mut ok = units_ok;
            if only.is_empty() && (units_ok || !ro.fail_fast) {
                ok &= zago::test_runner::run_docs(&g, &o, &built, &ro).unwrap_or_else(|e| die(&e)).ok();
            }
            std::process::exit(if ok { 0 } else { 101 });
        }
        "metadata" => {
            let host = Target::host();
            let t = filter.as_deref().map(|t| Target::by_triple(t).unwrap_or_else(|| die(&format!("unknown platform `{t}`"))));
            let r = resolve::features(
                &g,
                &Opts {
                    mode: Mode::Unified,
                    dev: true,
                    target: t.as_ref(),
                    host: &host,
                    features: o.features.clone(),
                    all_features: o.all_features,
                    no_default: o.no_default,
                    only: None,
                },
            );
            println!("{}", zago::metadata::json(&g, &r, &compile::target_dir(&g), t.as_ref()));
        }
        "clean" => {
            let d = compile::target_dir(&g).join("zust");
            if d.exists() {
                std::fs::remove_dir_all(&d).unwrap_or_else(|e| die(&format!("{}: {e}", d.display())));
            }
        }
        c => die(&format!("unknown command `{c}`\n\n{USAGE}")),
    }
}
