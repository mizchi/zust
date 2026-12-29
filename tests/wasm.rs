//! wasm32-unknown-unknown output (`zustc --target wasm32-unknown-unknown`), run in a sandbox: Node's WebAssembly,
//! with only the imports tests/wasm/run.mjs gives. Needs node (skipped without it) and rustc (the oracle).
//!
//! - `wasm_runs_like_rustc`: examples/*.rs and the runtime cases of tests/security (the std CVE cases among them)
//!   match rustc's output and exit codes. Pointer-width-sensitive examples use rustc's wasm32-wasip1 target.
//! - `wasm_module_shape`: a module imports only functions of `env`, and exports only `memory` and `main`.
//! - `wasm_host_denies`: tests/wasm/deny/*.rs ask for what the host does not give (processes, files, the
//!   environment) and get nothing: a module that imports fork / exec is not run, file access fails, no host file is
//!   written, no variable is visible.
//! - `wasm_contains_faults`: tests/wasm/contain/*.rs do what unsafe code should not (addresses past 4 GiB that would
//!   wrap onto other memory, the null page, past the end of memory, an integer called as a function, a call through a
//!   pointer of another signature, a stack overflow, an allocation larger than memory). Each run must end in a trap
//!   or an abort before printing `after`.
#![cfg(feature = "acg")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

struct PrivateDir(PathBuf);

impl Drop for PrivateDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn private_dir(prefix: &str) -> PrivateDir {
    use std::os::unix::fs::DirBuilderExt;
    let base = std::env::temp_dir();
    for k in 0..100u32 {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
        let dir = base.join(format!("{prefix}_{}_{t}_{k}", std::process::id()));
        match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => return PrivateDir(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => panic!("{}: {e}", dir.display()),
        }
    }
    panic!("no new directory under {}", base.display());
}

fn have(tool: &str) -> bool {
    Command::new(tool).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

fn run_limited(mut cmd: Command, limit: Duration) -> Option<Output> {
    use std::os::unix::process::CommandExt;
    // (its own process group, killed as a whole on a timeout: zustc's forked workers hold the pipes too)
    cmd.process_group(0);
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut so = child.stdout.take().unwrap();
    let mut se = child.stderr.take().unwrap();
    let to = std::thread::spawn(move || {
        let mut b = vec![];
        std::io::Read::read_to_end(&mut so, &mut b).ok();
        b
    });
    let te = std::thread::spawn(move || {
        let mut b = vec![];
        std::io::Read::read_to_end(&mut se, &mut b).ok();
        b
    });
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break Some(s);
        }
        if start.elapsed() > limit {
            let _ = Command::new("kill").args(["-KILL", "--", &format!("-{}", child.id())]).status();
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let stdout = to.join().unwrap();
    let stderr = te.join().unwrap();
    status.map(|status| Output { status, stdout, stderr })
}

const RUNNER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/wasm/run.mjs");

/// Builds src as a wasm module at out; Err(zustc's message)
fn build_wasm(src: &Path, out: &Path) -> Result<(), String> {
    let o = Command::new(env!("CARGO_BIN_EXE_zustc")).args(["--target", "wasm32-unknown-unknown", "--no-cache"]).arg(src).arg("-o").arg(out).output().unwrap();
    if o.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
}

/// Runs a module in the sandbox (in dir, as its working directory)
fn run_wasm(module: &Path, args: &[&str], dir: &Path) -> Option<Output> {
    let mut cmd = Command::new("node");
    cmd.arg(RUNNER).arg(module).args(args).current_dir(dir);
    run_limited(cmd, Duration::from_secs(60))
}

fn ready() -> bool {
    if !have("node") || !have("rustc") {
        eprintln!("wasm: node or rustc not found, skipped");
        return false;
    }
    true
}

/// A caller that sets the wasm writer and backend alone (not `target`) still evaluates cfg as wasm32, as before
/// targets were explicit: Session::new takes the target from the writer
#[test]
fn wasm_writer_alone_selects_the_wasm_target() {
    let o = zustc::Options { backend: Some(zustc::wasm_backend::compile), module_writer: Some(zustc::wasm_backend::write_module), ..zustc::Options::default() };
    assert_eq!(o.target, zustc::target::Target::X86_64Linux);
    let s = zustc::Session::new(o);
    assert!(s.opts.target.is_wasm());
    assert!(s.opts.cfg_with(&[]).target.is_wasm());
}

#[test]
fn wasm_process_abort_terminates_without_running_drops() {
    if !ready() {
        return;
    }
    let dir = private_dir("zust_wasm_abort");
    let src = Path::new("tests/acg/process_abort.rs");
    let module = dir.0.join("abort.wasm");
    build_wasm(src, &module).unwrap();
    let output = run_wasm(&module, &[], &dir.0).expect("process::abort did not terminate");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(134), "{stderr}");
    assert_eq!(stderr, "before abort\n");
}

#[test]
fn wasm_memory_size_tracks_the_current_module() {
    let dir = private_dir("zust_wasm_memory_size");
    let src = dir.0.join("memory.rs");
    let module = dir.0.join("memory.wasm");
    for index in ["(1)", "::<1>()", "(n)", "(0u64)", "::<{0u64}>()", "()", "::<0>(0)"] {
        std::fs::write(&src, format!(
            "fn pages(n: u32) -> usize {{ core::arch::wasm32::memory_size{index} }} fn main() {{ let _ = pages(0); }}"
        )).unwrap();
        let err = build_wasm(&src, &module).expect_err(index);
        assert!(err.contains("memory_size") || err.contains("cannot find constant"), "{index}: {err}");
    }
    std::fs::write(&src, r#"
const MEMORY: u32 = 0;
fn main() {
    let before: usize = core::arch::wasm32::memory_size::<MEMORY>();
    assert_eq!(before, std::arch::wasm32::memory_size(0));
    let mut bytes = vec![0u8; 10_000_000];
    bytes[0] = 42;
    assert!(core::arch::wasm32::memory_size::<0>() > before);
    assert_eq!(bytes[0], 42);
}
"#).unwrap();
    build_wasm(&src, &module).unwrap();
    if ready() {
        let output = run_wasm(&module, &[], &dir.0).expect("memory_size probe timed out");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    }
}

#[test]
fn wasm_rotates_and_counts_across_both_integer_halves() {
    if !ready() { return; }
    let dir = private_dir("zust_wasm_bits128");
    let module = dir.0.join("bits128.wasm");
    let src = dir.0.join("bits128.rs");
    std::fs::write(&src, r#"
fn show(x: u128, n: u32) {
    let a = x.rotate_left(n);
    let b = (x as i128).rotate_right(n) as u128;
    println!("{} {} {} {} {} {} {}", a as u64, (a >> 64) as u64, b as u64, (b >> 64) as u64,
             x.leading_zeros(), x.trailing_zeros(), x.count_ones());
}
fn main() {
    for x in [0u128, 1, 1 << 64, 1 << 127, !0, 0xfedcba98765432100123456789abcdef] {
        for n in 0..260 { show(x, n); }
    }
}
"#).unwrap();
    build_wasm(&src, &module).unwrap();
    let output = run_wasm(&module, &[], &dir.0).expect("wide integer probe timed out");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let mut lines = std::str::from_utf8(&output.stdout).unwrap().lines();
    for x in [0u128, 1, 1 << 64, 1 << 127, !0, 0xfedcba98765432100123456789abcdef] {
        for n in 0..260 {
            let (a, b) = (x.rotate_left(n), x.rotate_right(n));
            let expected = format!("{} {} {} {} {} {} {}", a as u64, a >> 64, b as u64, b >> 64,
                x.leading_zeros(), x.trailing_zeros(), x.count_ones());
            assert_eq!(lines.next(), Some(expected.as_str()), "value {x}, amount {n}");
        }
    }
    assert_eq!(lines.next(), None);
}

#[test]
fn wasm_overaligned_allocations_use_the_module_heap() {
    if !ready() {
        return;
    }
    let dir = private_dir("zust_wasm_aligned_alloc");
    let module = dir.0.join("aligned-alloc.wasm");
    build_wasm(Path::new("tests/wasm/aligned_alloc.rs"), &module).unwrap();
    let output = run_wasm(&module, &[], &dir.0).expect("aligned allocation probe timed out");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn wasm_takes_an_opaque_address_of_an_aggregate_c_function() {
    if !ready() {
        return;
    }
    let dir = private_dir("zust_wasm_aggregate_function_address");
    let src = Path::new("tests/wasm/aggregate_function_address.rs");
    let module = dir.0.join("aggregate_function_address.wasm");
    build_wasm(src, &module).unwrap();
    let output = run_wasm(&module, &[], &dir.0).expect("function address probe timed out");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn wasm_variadic_calls_pass_a_single_aligned_argument_area() {
    if !ready() {
        return;
    }
    let dir = private_dir("zust_wasm_variadic");
    let module = dir.0.join("variadic.wasm");
    build_wasm(Path::new("tests/wasm/c_variadic.rs"), &module).unwrap();
    let output = Command::new("node").arg("-e").arg(r#"
        const m = new WebAssembly.Module(require('node:fs').readFileSync(process.argv[1]));
        const env = Object.fromEntries(WebAssembly.Module.imports(m).map(({ name }) => [name, () => { throw new Error(name) }]));
        const seen = [];
        env.sum = function(n, args) {
            if (arguments.length !== 2 || typeof args !== 'number') throw new Error('expected a memory32 pointer');
            seen.push(n);
            if (n === 0) return 0;
            const mem = new DataView(instance.exports.memory.buffer);
            const i32 = p => mem.getInt32(p, true);
            if (n === 2) return i32(args) + i32(args + 4);
            if (n !== 4 || args % 8 !== 0) throw new Error('unaligned varargs');
            return i32(args) + Number(mem.getBigInt64(args + 8, true))
                + Math.trunc(mem.getFloat64(args + 16, true)) + i32(i32(args + 24));
        };
        const instance = new WebAssembly.Instance(m, {env});
        if (instance.exports.check() !== 19 || seen.join() !== '2,4,0') throw new Error('wrong arguments');
    "#).arg(&module).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn wasm_c_scalar_abi() {
    if !ready() {
        return;
    }
    let dir = private_dir("zust_wasm_c_scalar_result");
    let module = dir.0.join("scalar-result.wasm");
    build_wasm(Path::new("tests/wasm/c_scalar_result.rs"), &module).unwrap();
    let output = Command::new("node").arg("-e").arg(
        "const m = new WebAssembly.Module(require('node:fs').readFileSync(process.argv[1]));
         const env = Object.fromEntries(WebAssembly.Module.imports(m).map(({ name }) => [name, () => { throw new Error(name) }]));
         let hostCalls = 0;
         const host = {
             give: value => value + 1,
             bump_wrapped: value => {
                 if (value !== 41) throw new Error('wrong scalar record on host import');
                 return value + 1;
             },
             make_pair(result, value) {
                 if (value !== 42) throw new Error('wrong argument after hidden result pointer');
                 const pair = new DataView(instance.exports.memory.buffer, result, 8);
                 pair.setUint32(0, value, true);
                 pair.setUint32(4, 1, true);
             },
             adjust(pointer, count, offset, wide) {
                 hostCalls++;
                 if (pointer >>> 0 !== 0x80000000 || count !== 7 || offset !== -2 || wide !== 0x100000017n) {
                     throw new Error('wrong memory32 argument on host import');
                 }
                 return -42;
             },
         };
         const instance = new WebAssembly.Instance(m, { env, host });
         const { bump_nested, call_aggregate_imports, pair_address, export_pair, sum_pair } = instance.exports;
         if (bump_nested.length !== 1 || bump_nested(41) !== 42 || call_aggregate_imports() !== 43) {
             throw new Error('wrong ABI for a scalar record argument or result');
         }
         const address = pair_address();
         if (export_pair.length !== 2 || sum_pair.length !== 1) throw new Error('wrong pair ABI');
         export_pair(address, 41);
         if (sum_pair(address) !== 83) throw new Error('wrong indirect pair argument or result');
         for (const name of ['export', 'direct', 'imported', 'via_pointer']) {
             if (instance.exports[name].length !== 1 || instance.exports[name](41) !== 42) {
                 throw new Error(`wrong ABI for ${name}`);
             }
         }
         if (instance.exports.memory32(19, -1, 0x80000000, 0x100000017n) !== 42
             || instance.exports.call_memory32_from_rust() !== 42) {
             throw new Error('wrong memory32 ABI at the module boundary or in the Rust call');
         }
         if (instance.exports.call_memory32_import(0x80000000n) !== 42 || hostCalls !== 1) {
             throw new Error('wrong memory32 return on host import');
         }
         require('node:assert/strict').throws(
             () => instance.exports.call_memory32_import(0x180000000n), WebAssembly.RuntimeError
         );
         if (hostCalls !== 1) {
             throw new Error('out-of-range pointer reached the host');
         }"
    ).arg(module).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn wasm_preserves_custom_sections_and_import_modules() {
    if !ready() {
        return;
    }
    let dir = private_dir("zust_wasm_module_metadata");
    let src = Path::new("tests/wasm/module_metadata.rs");
    let module = dir.0.join("metadata.wasm");
    build_wasm(src, &module).unwrap();

    let (imports, _, _) = interface(&std::fs::read(&module).unwrap());
    assert!(imports.iter().all(|(_, name, _)| name != "__wasm_call_ctors"));
    let named: Vec<_> = imports.into_iter().filter(|(_, name, _)| name == "same").collect();
    assert_eq!(named, vec![("alpha".into(), "same".into(), 0), ("beta".into(), "same".into(), 0)]);

    let output = Command::new("node").arg("-e").arg(
        "const module = new WebAssembly.Module(require('node:fs').readFileSync(process.argv[1]));
         const sections = WebAssembly.Module.customSections(module, 'fixture_metadata');
         if (sections.length !== 1) throw new Error('expected one combined custom section');
         process.stdout.write(new Uint8Array(sections[0]));"
    ).arg(module).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(output.stdout, b"sectionfallback");
}

fn files(dir: &str, prefix: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "rs") && p.file_name().unwrap().to_string_lossy().starts_with(prefix))
        .collect();
    v.sort();
    v
}

#[derive(Clone, Copy)]
enum Reference {
    Native,
    Wasi,
    Diagnostic(&'static str),
}

struct Prog {
    path: PathBuf,
    edition: Option<&'static str>,
    args: Vec<String>,
    safe: bool,
    reference: Reference,
}

#[test]
fn wasm_runs_like_rustc() {
    if !ready() {
        return;
    }
    let wasi = have_wasip1();
    if !wasi {
        eprintln!("wasm_runs_like_rustc: install wasm32-wasip1 to compare the pointer-width fixtures with rustc");
    }
    let mut progs: Vec<Prog> = vec![];
    if wasi {
        progs.push(Prog {
            path: PathBuf::from("tests/acg/option_niche_layout.rs"),
            edition: Some("2024"),
            args: vec![],
            safe: false,
            reference: Reference::Wasi,
        });
        progs.push(Prog {
            path: PathBuf::from("tests/wasm/const_layout.rs"),
            edition: Some("2024"),
            args: vec![],
            safe: false,
            reference: Reference::Wasi,
        });
    }
    for p in files("examples", "") {
        // (no_std programs have no `main` of the usual kind: they are native only)
        if std::fs::read_to_string(&p).unwrap().contains("#![no_std]") {
            continue;
        }
        let reference = match p.file_stem().and_then(|name| name.to_str()) {
            Some("dst_review" | "dst_structs") if wasi => Reference::Wasi,
            Some("dst_review" | "dst_structs") => continue,
            Some("generic_args") => Reference::Diagnostic("attempt to shift left"),
            Some("literal_inference") => Reference::Diagnostic("literal out of range for `isize`"),
            _ => Reference::Native,
        };
        progs.push(Prog { path: p, edition: Some("2021"), args: vec![], safe: false, reference });
    }
    // the runtime cases of the security tests (the CVE cases among them), except the TODOs (a `todo(valgrind)` one is
    // run: its failure is a leak, which nothing here sees)
    for p in files("tests/security", "") {
        let src = std::fs::read_to_string(&p).unwrap();
        let expect = src.lines().find_map(|l| l.strip_prefix("//@ expect:")).unwrap_or("").trim().to_string();
        // (threads need swapcontext, which the sandbox does not give: such a module is not run)
        if !matches!(expect.as_str(), "run" | "panic" | "safe") || src.contains("thread::spawn") {
            continue;
        }
        if src.lines().any(|l| l.starts_with("//@ todo:")) {
            continue;
        }
        let args = src.lines().find_map(|l| l.strip_prefix("//@ args:")).map(|a| a.split_whitespace().map(str::to_string).collect()).unwrap_or_default();
        progs.push(Prog { path: p, edition: Some("2024"), args, safe: expect == "safe", reference: Reference::Native });
    }
    progs.push(Prog {
        path: PathBuf::from("tests/wasm/float_decimal.rs"),
        edition: Some("2021"),
        args: vec![],
        safe: false,
        reference: Reference::Native,
    });
    let dir = private_dir("wasm_cmp");
    let next = std::sync::atomic::AtomicUsize::new(0);
    let bad = std::sync::Mutex::new(vec![]);
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).min(8);
    std::thread::scope(|s| {
        for _ in 0..n {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(p) = progs.get(i) else { break };
                    if let Err(e) = compare(p, &dir.0, wasi) {
                        bad.lock().unwrap().push(format!("{}: {e}", p.path.display()));
                    }
                }
            });
        }
    });
    let mut bad = bad.into_inner().unwrap();
    bad.sort();
    assert!(bad.is_empty(), "{} of {} differ from rustc:\n{}", bad.len(), progs.len(), bad.join("\n"));
}

fn compare(p: &Prog, dir: &Path, wasi: bool) -> Result<(), String> {
    let name = p.path.file_stem().unwrap().to_string_lossy().into_owned();
    let rbin = dir.join(format!("{name}.rustc"));
    let module = dir.join(format!("{name}.wasm"));
    let mut rc = Command::new("rustc");
    rc.arg("-Awarnings");
    if !matches!(p.reference, Reference::Native) {
        rc.args(["--target", "wasm32-wasip1"]);
    }
    if let Some(e) = p.edition {
        rc.args(["--edition", e]);
    }
    if let Reference::Diagnostic(expected) = p.reference {
        match build_wasm(&p.path, &module) {
            Err(e) if e.contains(expected) => {}
            Err(e) => return Err(format!("zustc: expected {expected:?}, got {e}")),
            Ok(()) => return Err(format!("zustc: expected {expected:?}, compilation succeeded")),
        }
        if wasi {
            let reference = rc.arg(&p.path).arg("-o").arg(&rbin).output().unwrap();
            let errors = String::from_utf8_lossy(&reference.stderr);
            if reference.status.success() || !errors.contains(expected) {
                return Err(format!("rustc: expected {expected:?}, got {errors}"));
            }
        }
        return Ok(());
    }
    let r = rc.arg(&p.path).arg("-o").arg(&rbin).output().unwrap();
    if !r.status.success() {
        return Err(format!("rustc: {}", String::from_utf8_lossy(&r.stderr)));
    }
    build_wasm(&p.path, &module).map_err(|e| format!("zustc: {e}"))?;
    let runs: Vec<Vec<&str>> = if p.args.is_empty() { vec![vec![]] } else { p.args.iter().map(|a| vec![a.as_str()]).collect() };
    for a in runs {
        let want = run_limited({
            let mut c = if matches!(p.reference, Reference::Wasi) {
                let mut c = Command::new("node");
                c.arg(WASI_RUNNER).arg(&rbin);
                c
            } else {
                Command::new(&rbin)
            };
            c.args(&a).current_dir(dir);
            c
        }, Duration::from_secs(60))
        .ok_or("rustc's build timed out")?;
        let got = run_wasm(&module, &a, dir).ok_or("the module timed out")?;
        let (wc, gc) = (want.status.code(), got.status.code());
        if p.safe {
            let ok = matches!(gc, Some(101)) || (gc == Some(0) && String::from_utf8_lossy(&got.stdout).lines().all(|l| l.starts_with("ok")));
            if !ok {
                return Err(format!("args {a:?}: exit {gc:?}, stdout {:?}", String::from_utf8_lossy(&got.stdout)));
            }
            continue;
        }
        if wc != gc || want.stdout != got.stdout {
            return Err(format!(
                "args {a:?}: rustc exit {wc:?}, wasm exit {gc:?}\n  rustc: {:?}\n  wasm:  {:?}\n  stderr: {}",
                String::from_utf8_lossy(&want.stdout),
                String::from_utf8_lossy(&got.stdout),
                String::from_utf8_lossy(&got.stderr).trim()
            ));
        }
    }
    Ok(())
}

// --- the module's interface ----------------------------------------------------------------------------------

fn uleb(b: &[u8], i: &mut usize) -> u64 {
    let (mut v, mut s) = (0u64, 0);
    loop {
        let x = b[*i];
        *i += 1;
        v |= ((x & 0x7F) as u64) << s;
        s += 7;
        if x & 0x80 == 0 {
            return v;
        }
    }
}

fn name(b: &[u8], i: &mut usize) -> String {
    let n = uleb(b, i) as usize;
    let s = String::from_utf8_lossy(&b[*i..*i + n]).into_owned();
    *i += n;
    s
}

/// (imports as (module, name, kind), exports as (name, kind), has a start function)
fn interface(m: &[u8]) -> (Vec<(String, String, u8)>, Vec<(String, u8)>, bool) {
    assert_eq!(&m[..8], b"\0asm\x01\0\0\0");
    let (mut imports, mut exports, mut start) = (vec![], vec![], false);
    let mut i = 8;
    while i < m.len() {
        let id = m[i];
        i += 1;
        let len = uleb(m, &mut i) as usize;
        let end = i + len;
        let mut j = i;
        match id {
            2 => {
                for _ in 0..uleb(m, &mut j) {
                    let md = name(m, &mut j);
                    let nm = name(m, &mut j);
                    let kind = m[j];
                    j += 1;
                    match kind {
                        0 => {
                            uleb(m, &mut j);
                        }
                        // (a table, memory or global import: not expected; stop reading)
                        _ => {
                            imports.push((md, nm, kind));
                            break;
                        }
                    }
                    imports.push((md, nm, kind));
                }
            }
            7 => {
                for _ in 0..uleb(m, &mut j) {
                    let nm = name(m, &mut j);
                    let kind = m[j];
                    j += 1;
                    uleb(m, &mut j);
                    exports.push((nm, kind));
                }
            }
            8 => start = true,
            _ => {}
        }
        i = end;
    }
    (imports, exports, start)
}

/// What tests/wasm/run.mjs gives (a module may import only these to run)
const HOST: &[&str] = &[
    "write", "putchar", "open", "read", "close", "exit", "_exit", "abort", "sigaction", "fflush", "getenv", "strtod", "strtof", "memmem",
];

/// A workspace (tests/workspace: two libraries and a bin, trait objects and generics across crates) built for wasm32
/// is one module that prints what its native build prints, and stops where it does (a panic in a library's generic
/// function, an `unwrap`, a division by zero in a dependency)
#[test]
fn wasm_workspace_runs_like_native() {
    if !ready() {
        return;
    }
    let d = private_dir("zust_wasm_ws");
    let ws = d.0.join("ws");
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let p = e.unwrap().path();
            let t = to.join(p.file_name().unwrap());
            if p.is_dir() { copy(&p, &t) } else { std::fs::copy(&p, &t).map(|_| ()).unwrap() }
        }
    }
    copy(Path::new("tests/workspace"), &ws);
    let build = |out: &str, wasm: bool| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_zustc"));
        c.arg("build").arg(ws.join("workspace.txt")).arg("-o").arg(d.0.join(out)).arg("--no-cache");
        if wasm {
            c.args(["--target", "wasm32-unknown-unknown"]);
        }
        let o = c.output().unwrap();
        assert!(o.status.success(), "zustc build ({out}): {}", String::from_utf8_lossy(&o.stderr));
    };
    build("native", false);
    build("wasm", true);
    assert!(!d.0.join("wasm/app").exists() && d.0.join("wasm/app.wasm").is_file());
    // (the runs: the argument count picks the path, as in tests/workspace.rs; 2 reads a file, which the sandbox denies)
    for n in [0usize, 1, 3, 5] {
        let args: Vec<String> = (0..n).map(|i| i.to_string()).collect();
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        let native = Command::new(d.0.join("native/app")).args(&a).current_dir(&ws).output().unwrap();
        let wasm = run_wasm(&d.0.join("wasm/app.wasm"), &a, &ws).expect("the module ran too long");
        assert_eq!(String::from_utf8_lossy(&wasm.stdout), String::from_utf8_lossy(&native.stdout), "args {n}");
        assert_eq!(wasm.status.code(), native.status.code(), "args {n}: {}", String::from_utf8_lossy(&wasm.stderr));
    }
}

#[test]
fn wasm_workspace_keeps_explicit_exports_and_removes_unreachable_imports() {
    if !ready() {
        return;
    }
    let dir = private_dir("zust_wasm_export_roots");
    std::fs::write(dir.0.join("library.rs"), r#"
unsafe extern "C" { fn unused_import() -> u32; }
pub fn unused() -> u32 { unsafe { unused_import() } }
fn value() -> u32 { 42 }
static CALLBACK: fn() -> u32 = value;
pub fn from_rust() -> u32 { CALLBACK() }
#[unsafe(export_name = "linked_shim")]
pub extern "C" fn from_host() -> u32 { from_rust() }
"#).unwrap();
    std::fs::write(dir.0.join("main.rs"), "fn main() { let _ = library::from_rust(); }").unwrap();
    let workspace = dir.0.join("workspace.txt");
    std::fs::write(&workspace, "lib library library.rs\nbin app main.rs library\n").unwrap();
    let out = dir.0.join("out");
    let built = Command::new(env!("CARGO_BIN_EXE_zustc")).arg("build").arg(&workspace)
        .args(["--target", "wasm32-unknown-unknown", "-o"]).arg(&out).output().unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let module = out.join("app.wasm");
    let (imports, exports, _) = interface(&std::fs::read(&module).unwrap());
    assert!(!imports.iter().any(|(_, name, _)| name == "unused_import"), "{imports:?}");
    let mut names: Vec<_> = exports.iter().map(|(name, _)| name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["linked_shim", "main", "memory"]);
    let run = Command::new("node").arg("-e").arg(
        "const m = new WebAssembly.Module(require('node:fs').readFileSync(process.argv[1]));
         const env = Object.fromEntries(WebAssembly.Module.imports(m).map(({ name }) => [name, () => { throw new Error(name) }]));
         const instance = new WebAssembly.Instance(m, { env });
         if (instance.exports.linked_shim() !== 42) throw new Error('wrong linked result');"
    ).arg(module).output().unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
}

#[test]
fn wasm_module_shape() {
    if !ready() {
        return;
    }
    let dir = private_dir("wasm_shape");
    for p in ["examples/hello.rs", "examples/collections.rs", "examples/floats.rs", "tests/wasm/float_decimal.rs", "examples/dyn_trait.rs"] {
        let module = dir.0.join("m.wasm");
        build_wasm(Path::new(p), &module).unwrap();
        let (imports, exports, start) = interface(&std::fs::read(&module).unwrap());
        for (md, nm, kind) in &imports {
            assert!(md == "env" && *kind == 0, "{p}: imports {md}.{nm} (kind {kind}): only functions of `env`");
            assert!(!matches!(nm.as_str(), "strtod" | "strtof"), "{p} needs host float conversion");
            let math = nm.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
            assert!(HOST.contains(&nm.as_str()) || math, "{p}: imports env.{nm}, which the sandbox's host does not give");
        }
        let mut ex: Vec<&str> = exports.iter().map(|e| e.0.as_str()).collect();
        ex.sort();
        assert_eq!(ex, ["main", "memory"], "{p}: exports");
        assert!(!start, "{p}: a start function would run before the host calls main");
    }
}

#[test]
fn wasm_stdout_flush() {
    if !ready() {
        return;
    }
    let dir = private_dir("wasm_stdout_flush");
    let source = dir.0.join("main.rs");
    std::fs::write(&source, r#"use std::io::{self, Write};
fn main() {
    let mut out = io::stdout();
    out.write_all(b"hello").unwrap();
    out.flush().unwrap();
}
"#).unwrap();
    let module = dir.0.join("main.wasm");
    build_wasm(&source, &module).unwrap();
    let output = run_wasm(&module, &[], &dir.0).expect("the module ran too long");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(output.stdout, b"hello");
}

#[test]
fn wasm_host_denies() {
    if !ready() {
        return;
    }
    let dir = private_dir("wasm_deny");
    let want: &[(&str, Option<i32>, &str)] = &[
        // (a module that imports what the host does not give is not run: 126, and nothing printed)
        ("spawn_process", Some(126), ""),
        ("read_host_file", Some(0), "denied\ndenied\n"),
        ("write_host_file", Some(0), "denied\n"),
        ("env_vars", Some(0), "None None\n"),
    ];
    for (n, code, out) in want {
        let module = dir.0.join(format!("{n}.wasm"));
        build_wasm(&Path::new("tests/wasm/deny").join(format!("{n}.rs")), &module).unwrap();
        let o = run_wasm(&module, &[], &dir.0).expect("timed out");
        assert_eq!((o.status.code(), String::from_utf8_lossy(&o.stdout).as_ref()), (*code, *out), "{n}: stderr {}", String::from_utf8_lossy(&o.stderr));
    }
    assert!(!dir.0.join("zust_wasm_sandbox_probe.txt").exists(), "a host file was written from the sandbox");
    // (the module that spawns asks for exactly the process functions)
    let (imports, _, _) = interface(&std::fs::read(dir.0.join("spawn_process.wasm")).unwrap());
    assert!(imports.iter().any(|i| i.1 == "fork") && imports.iter().any(|i| i.1 == "execvp"));
}

#[test]
fn wasm_contains_faults() {
    if !ready() {
        return;
    }
    let dir = private_dir("wasm_contain");
    let mut bad = vec![];
    let cases = files("tests/wasm/contain", "");
    assert!(cases.len() >= 7);
    for p in &cases {
        let n = p.file_stem().unwrap().to_string_lossy().into_owned();
        let module = dir.0.join(format!("{n}.wasm"));
        if let Err(e) = build_wasm(p, &module) {
            bad.push(format!("{n}: zustc: {e}"));
            continue;
        }
        let o = run_wasm(&module, &[], &dir.0).expect("timed out");
        let out = String::from_utf8_lossy(&o.stdout);
        // a trap (101 at unreachable, 139 out of bounds, 134 other traps / abort), before `after`
        if !matches!(o.status.code(), Some(101 | 134 | 139)) || out.contains("after") {
            bad.push(format!("{n}: exit {:?}, stdout {out:?}, stderr {}", o.status.code(), String::from_utf8_lossy(&o.stderr).trim()));
        }
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

// --- SIMD (core::arch::wasm32, issue #30) --------------------------------------------------------------------

const WASI_RUNNER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/wasm/wasi.mjs");

/// Whether rustc can build for wasm32-wasip1 (the oracle of the SIMD tests: core::arch::wasm32 exists only on wasm)
fn have_wasip1() -> bool {
    let o = Command::new("rustc").args(["--print", "target-libdir", "--target", "wasm32-wasip1"]).output();
    o.is_ok_and(|o| o.status.success() && Path::new(String::from_utf8_lossy(&o.stdout).trim()).is_dir())
}

/// tests/wasm/simd/*.rs print what rustc's wasm32-wasip1 builds print. rustc's build is unoptimized: with -O, LLVM
/// folds `f32x4_pmin` / `f32x4_pmax` of constants as if the operands were swapped (NaN and ±0 lanes differ from
/// its own definition and from the wasm spec). Relaxed SIMD (relaxed.rs) is checked on inputs where every allowed
/// result agrees, and by whether a result is one of the allowed ones
#[test]
fn wasm_simd_like_rustc() {
    if !ready() {
        return;
    }
    if !have_wasip1() {
        eprintln!("wasm_simd_like_rustc: rustc has no wasm32-wasip1 target (rustup target add wasm32-wasip1), skipped");
        return;
    }
    let dir = private_dir("wasm_simd");
    let progs = files("tests/wasm/simd", "");
    assert!(progs.len() >= 5);
    let mut bad = vec![];
    for p in &progs {
        let n = p.file_stem().unwrap().to_string_lossy().into_owned();
        let rmod = dir.0.join(format!("{n}.rustc.wasm"));
        let r = Command::new("rustc")
            .args(["-Awarnings", "--edition", "2021", "--target", "wasm32-wasip1", "-C", "target-feature=+simd128,+relaxed-simd"])
            .arg(p)
            .arg("-o")
            .arg(&rmod)
            .output()
            .unwrap();
        if !r.status.success() {
            bad.push(format!("{n}: rustc: {}", String::from_utf8_lossy(&r.stderr)));
            continue;
        }
        let zmod = dir.0.join(format!("{n}.wasm"));
        if let Err(e) = build_wasm(p, &zmod) {
            bad.push(format!("{n}: zustc: {e}"));
            continue;
        }
        let mut c = Command::new("node");
        c.arg(WASI_RUNNER).arg(&rmod).current_dir(&dir.0);
        let want = run_limited(c, Duration::from_secs(60)).expect("rustc's module timed out");
        let got = run_wasm(&zmod, &[], &dir.0).expect("the module timed out");
        // (both must run to the end: two runs that fail alike would compare nothing)
        if !want.status.success() || !got.status.success() {
            bad.push(format!(
                "{n}: rustc exit {:?}, zustc exit {:?}\n  rustc's stderr: {}\n  zustc's stderr: {}",
                want.status.code(),
                got.status.code(),
                String::from_utf8_lossy(&want.stderr).trim(),
                String::from_utf8_lossy(&got.stderr).trim()
            ));
        } else if want.stdout != got.stdout {
            let (w, g) = (String::from_utf8_lossy(&want.stdout).into_owned(), String::from_utf8_lossy(&got.stdout).into_owned());
            let first = w.lines().zip(g.lines()).find(|(a, b)| a != b).map(|(a, b)| format!("rustc: {a}\n  zustc: {b}")).unwrap_or_default();
            bad.push(format!(
                "{n}: rustc exit {:?}, zustc exit {:?}, first difference:\n  {first}\n  stderr: {}",
                want.status.code(),
                got.status.code(),
                String::from_utf8_lossy(&got.stderr).trim()
            ));
        }
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

/// The same programs built natively (the Cranelift backend; core::arch::wasm32's intrinsics are lowered to the same
/// IR instructions on every target) print what rustc's wasm32 builds print: Cranelift's vector instructions have
/// wasm's semantics
#[test]
fn simd_natively_like_rustc_wasm() {
    if !ready() || !have_wasip1() {
        return;
    }
    let dir = private_dir("simd_native");
    let mut bad = vec![];
    for p in &files("tests/wasm/simd", "") {
        let n = p.file_stem().unwrap().to_string_lossy().into_owned();
        let rmod = dir.0.join(format!("{n}.rustc.wasm"));
        let r = Command::new("rustc")
            .args(["-Awarnings", "--edition", "2021", "--target", "wasm32-wasip1", "-C", "target-feature=+simd128,+relaxed-simd"])
            .arg(p)
            .arg("-o")
            .arg(&rmod)
            .output()
            .unwrap();
        assert!(r.status.success(), "{n}: rustc: {}", String::from_utf8_lossy(&r.stderr));
        let mut c = Command::new("node");
        c.arg(WASI_RUNNER).arg(&rmod).current_dir(&dir.0);
        let want = run_limited(c, Duration::from_secs(60)).expect("rustc's module timed out");
        for opt in [false, true] {
            let exe = dir.0.join(format!("{n}{}", if opt { "_o" } else { "" }));
            let mut c = Command::new(env!("CARGO_BIN_EXE_zustc"));
            c.arg("--no-cache");
            if opt {
                c.arg("-O");
            }
            let o = c.arg(p).arg("-o").arg(&exe).output().unwrap();
            if !o.status.success() {
                bad.push(format!("{n} (-O {opt}): zustc: {}", String::from_utf8_lossy(&o.stderr).trim()));
                continue;
            }
            let got = run_limited(Command::new(&exe), Duration::from_secs(60)).expect("timed out");
            if !want.status.success() || !got.status.success() {
                bad.push(format!(
                    "{n} (-O {opt}): exit {:?} / {:?}\n  rustc's stderr: {}\n  zustc's stderr: {}",
                    want.status.code(),
                    got.status.code(),
                    String::from_utf8_lossy(&want.stderr).trim(),
                    String::from_utf8_lossy(&got.stderr).trim()
                ));
            } else if got.stdout != want.stdout {
                let (w, g) = (String::from_utf8_lossy(&want.stdout).into_owned(), String::from_utf8_lossy(&got.stdout).into_owned());
                let first = w.lines().zip(g.lines()).find(|(a, b)| a != b).map(|(a, b)| format!("rustc: {a}\n  zustc: {b}")).unwrap_or_default();
                bad.push(format!("{n} (-O {opt}): exit {:?} / {:?}, first difference:\n  {first}", want.status.code(), got.status.code()));
            }
        }
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

/// The wasm SIMD module has v128 in function signatures and locals, and imports and exports what any module does
#[test]
fn wasm_simd_module_shape() {
    if !ready() {
        return;
    }
    let dir = private_dir("wasm_simd_shape");
    let module = dir.0.join("m.wasm");
    build_wasm(Path::new("tests/wasm/simd/usage.rs"), &module).unwrap();
    let m = std::fs::read(&module).unwrap();
    let (imports, exports, _) = interface(&m);
    assert!(imports.iter().all(|(md, nm, k)| md == "env" && *k == 0 && HOST.contains(&nm.as_str())), "{imports:?}");
    let mut ex: Vec<&str> = exports.iter().map(|e| e.0.as_str()).collect();
    ex.sort();
    assert_eq!(ex, ["main", "memory"]);
    assert!(type_params(&m).iter().any(|ps| ps.contains(&0x7B)), "no function type with a v128 parameter");
}

/// The parameter types of each function type in a module's type section (section 1)
fn type_params(m: &[u8]) -> Vec<Vec<u8>> {
    let mut out = vec![];
    let mut i = 8;
    while i < m.len() {
        let id = m[i];
        i += 1;
        let len = uleb(m, &mut i) as usize;
        let end = i + len;
        if id == 1 {
            let mut j = i;
            for _ in 0..uleb(m, &mut j) {
                assert_eq!(m[j], 0x60, "a type that is not a function type");
                j += 1;
                let np = uleb(m, &mut j) as usize;
                out.push(m[j..j + np].to_vec());
                j += np;
                let nr = uleb(m, &mut j) as usize;
                j += nr;
            }
        }
        i = end;
    }
    out
}
