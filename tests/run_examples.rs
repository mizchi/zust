//! Builds and runs tests/probe, examples and tests/acg with session (minclif), and checks whether the output (stdout, stderr, exit code) is
//! the same as tests/expected/<directory>.<name>.{stdout,stderr,code}. The expected values were made with the first syn + Cranelift driver
//! (that driver was removed). The Cranelift backend is compared with minclif by tests/cranelift_backend.rs.
//! DRIVER2_FILE=path for just 1 file.
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;

#[path = "common/par.rs"]
mod par;

/// A new directory only this user can enter, made where nothing was: a directory that is there already (another
/// user's, made before the test started) is never reused, so nothing the test writes goes through it. It is removed
/// when the guard is dropped, a failing assertion's unwinding too
struct PrivateDir(std::path::PathBuf);

impl std::ops::Deref for PrivateDir {
    type Target = std::path::Path;
    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}

impl AsRef<std::path::Path> for PrivateDir {
    fn as_ref(&self) -> &std::path::Path {
        &self.0
    }
}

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

// A generic callback and a qualified call both have to select an impl using
// the entire Self type. A different Result instantiation has its own method.
#[test]
fn qualified_result_chooses_between_concrete_and_blanket_impls() {
    let dir = private_dir("zust_blanket_result");
    let source = dir.join("main.rs");
    let binary = dir.join("main");
    std::fs::write(&source, r#"
trait Deliver<Marker, Out = ()>: Sized { fn deliver(self) -> Out; }
impl<T> Deliver<(), T> for T { fn deliver(self) -> T { self } }
impl Deliver<()> for Result<(), u8> {
    fn deliver(self) { assert_eq!(self, Err(7)); }
}
// The shared name makes the generic call require a trait lookup.
struct Other;
impl Other { fn deliver(self) {} }

struct Hook<A, R>(Box<dyn FnMut(A) -> R>);
impl<A: 'static, R: 'static> Hook<A, R> {
    fn new<T: Deliver<M, R>, M>(mut f: impl FnMut(A) -> T + 'static) -> Self {
        Hook(Box::new(move |x: A| f(x).deliver()))
    }
}
fn main() {
    let mut echo: Hook<u32, Result<u32, u16>> = Hook::new(|x| Ok::<u32, u16>(x));
    let mut consume: Hook<u8, ()> = Hook::new(|x| Err::<(), u8>(x));
    assert_eq!((echo.0)(42).unwrap(), 42);
    (consume.0)(7);
    let v = <Result<u32, u16> as Deliver<(), Result<u32, u16>>>::deliver(Ok::<u32, u16>(11));
    assert_eq!(v.unwrap(), 11);
    <Result<(), u8> as Deliver<()>>::deliver(Err::<(), u8>(7));
    let other = <Result<(), u8> as Deliver<(), Result<(), u8>>>::deliver(Err::<(), u8>(9));
    assert_eq!(other.unwrap_err(), 9);
    Other.deliver();
}
"#).unwrap();
    let compiled = std::process::Command::new(env!("CARGO_BIN_EXE_zustc"))
        .arg(&source).arg("-o").arg(&binary).output().unwrap();
    assert!(compiled.status.success(), "{}", String::from_utf8_lossy(&compiled.stderr));
    let run = std::process::Command::new(&binary).output().unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
}

#[test]
fn panic_any_reports_string_and_opaque_payloads() {
    let dir = private_dir("zust_panic_any");
    let source = dir.join("main.rs");
    let binary = dir.join("panic-any");
    std::fs::write(&source, r#"
fn main() {
    let selector = std::env::args().nth(1).unwrap();
    match selector.as_str() {
        "borrowed" => std::panic::panic_any("borrowed payload"),
        "owned" => std::panic::panic_any(String::from("owned payload")),
        _ => std::panic::panic_any(77u8),
    }
}
"#).unwrap();
    let compiled = std::process::Command::new(env!("CARGO_BIN_EXE_zustc"))
        .arg(&source).arg("-o").arg(&binary).output().unwrap();
    assert!(compiled.status.success(), "{}", String::from_utf8_lossy(&compiled.stderr));
    for (argument, message) in [("borrowed", "borrowed payload"), ("owned", "owned payload"), ("opaque", "Box<dyn Any>")] {
        let result = std::process::Command::new(&binary).arg(argument).output().unwrap();
        assert_eq!(result.status.code(), Some(101));
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(message), "{stderr}");
    }
}

#[test]
fn file_macro_uses_its_invocation_source_path() {
    let dir = private_dir("zust_file_macro");
    let root = dir.join("root.rs");
    let child = dir.join("child.rs");
    std::fs::write(&root, r#"
use core::file as location;
macro_rules! at_call_site { () => { file!() }; }
mod child;
const TOP: &str = concat!("top ", file!());
fn main() {
    println!("{}", TOP);
    println!("{}", child::where_am_i());
    println!("{}", at_call_site!());
    println!("{}", location!());
    macro_rules! file { () => { "local" }; }
    println!("{}", file!());
    println!("{}", ::std::file!());
}
"#).unwrap();
    std::fs::write(&child, "pub fn where_am_i() -> &'static str { at_call_site!() }").unwrap();
    let compile_and_run = |compiler: &str, args: &[&str], name| {
        let executable = dir.join(name);
        let compiled = std::process::Command::new(compiler).args(args)
            .arg(&root).arg("-o").arg(&executable).output().unwrap();
        assert!(compiled.status.success(), "{compiler}: {}", String::from_utf8_lossy(&compiled.stderr));
        let ran = std::process::Command::new(executable).output().unwrap();
        assert!(ran.status.success(), "{compiler}: {}", String::from_utf8_lossy(&ran.stderr));
        ran.stdout
    };
    let expected = compile_and_run("rustc", &["--edition=2024"], "rustc");
    for backend in ["--backend=cranelift", "--backend=minclif"] {
        let actual = compile_and_run(env!("CARGO_BIN_EXE_zustc"), &["--no-cache", backend], "zustc");
        assert_eq!(String::from_utf8_lossy(&actual), String::from_utf8_lossy(&expected));
    }
}

#[test]
fn workspace_file_macro_tracks_a_renamed_source() {
    let dir = private_dir("zust_workspace_file_macro");
    for path in ["location.rs", "moved.rs"] {
        std::fs::write(dir.join(path), "pub const LOCATION: &str = file!();").unwrap();
    }
    std::fs::write(dir.join("main.rs"), r#"
fn main() { println!("{} {}", location::LOCATION, file!()); }
"#).unwrap();

    for path in ["location.rs", "moved.rs"] {
        std::fs::write(dir.join("ws.txt"),
            format!("lib location {path} edition=2024\nbin app main.rs location edition=2024\n")).unwrap();
        let compiled = std::process::Command::new(env!("CARGO_BIN_EXE_zustc"))
            .args(["build", "ws.txt", "-o", "target"]).current_dir(&dir).output().unwrap();
        assert!(compiled.status.success(), "{}", String::from_utf8_lossy(&compiled.stderr));
        let actual = std::process::Command::new(dir.join("target/app")).output().unwrap();
        assert!(actual.status.success(), "{}", String::from_utf8_lossy(&actual.stderr));
        assert_eq!(String::from_utf8_lossy(&actual.stdout), format!("{path} main.rs\n"));
    }
}

#[test]
fn check_workspace_reports_each_crate_s_errors_in_its_file() {
    // (`zustc check --workspace`: as bench/rust_ui.py checks a test with auxiliary crates. An error of the library and
    // one of the program that uses it, each at its file, line and column; accepted once both are fixed)
    let dir = private_dir("zust_check_workspace");
    std::fs::write(dir.join("aux.rs"), "pub fn f() -> u32 { 1 }\npub fn g() -> u32 { true }\n").unwrap();
    std::fs::write(dir.join("main.rs"), "extern crate aux;\nfn main() {\n    let x: i32 = aux::f();\n}\n").unwrap();
    std::fs::write(dir.join("ws.txt"), "lib aux aux.rs edition=2015\nbin app main.rs aux edition=2015\n").unwrap();
    let check = || std::process::Command::new(env!("CARGO_BIN_EXE_zustc"))
        .args(["check", "--workspace", "ws.txt", "-o", "target"]).current_dir(&dir).output().unwrap();
    let r = check();
    let stderr = String::from_utf8_lossy(&r.stderr);
    assert!(!r.status.success(), "{stderr}");
    assert!(stderr.contains("error: aux.rs:2:21: mismatched types: expected `u32`, found `bool`"), "{stderr}");
    assert!(stderr.contains("error: main.rs:3:18: mismatched types: expected `i32`, found `u32`"), "{stderr}");
    std::fs::write(dir.join("aux.rs"), "pub fn f() -> i32 { 1 }\n").unwrap();
    let r = check();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert!(!dir.join("target/app").exists(), "a check builds no program");
}

// (in 2 parts, each a test of its own: all of it is ~80 CPU-seconds)
mod outputs_match_expected {
    crate::par::shards!(super::outputs_match_expected; part_1, part_2);
}

fn outputs_match_expected(part: usize, parts: usize) {
    let dir = private_dir("drv2");
    let mut files: Vec<PathBuf> = vec![];
    for d in ["tests/probe", "examples", "tests/acg"] {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_some_and(|x| x == "rs") {
                files.push(p);
            }
        }
    }
    files.sort();
    // (DRIVER2_FILE=path tries just one file: in the first part)
    if let Ok(f) = std::env::var("DRIVER2_FILE") {
        files = vec![PathBuf::from(f)];
    }
    let files = par::part(files, part, parts);
    let results = par::par_map(&files, |p| -> Result<(), String> {
        let name = p.file_stem().unwrap().to_string_lossy().to_string();
        let d = p.parent().unwrap().file_name().unwrap().to_string_lossy().to_string();
        let exp = |ext: &str| PathBuf::from("tests/expected").join(format!("{d}.{name}.{ext}"));
        let (Ok(want_out), Ok(want_err), Ok(want_code)) = (std::fs::read(exp("stdout")), std::fs::read(exp("stderr")), std::fs::read_to_string(exp("code"))) else {
            return Err(format!("{d}/{name}: no expected output in tests/expected"));
        };
        let src = std::fs::read_to_string(p).unwrap();
        // (a directory of its own for each source directory: two of them have a file of the same name)
        let exe = dir.join(&d).join(&name);
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        // File includes resolve relative to the fixture's own directory.
        let result = if src.contains("include!") {
            let opts = zustc::session::Options { no_cache: true, jobs: 1, ..Default::default() };
            zustc::session::Session::new(opts).build_path(p, &p.display().to_string(), &exe).map(|_| ())
        } else {
            zustc::session::build(&src, &exe, false, None)
        };
        if let Err(e) = result {
            return Err(format!("{name}: {}", e.lines().next().unwrap_or("")));
        }
        let a = std::process::Command::new(&exe).current_dir("tests/expected").stdin(std::process::Stdio::null()).output().unwrap();
        let code = a.status.code().unwrap_or_else(|| 128 + a.status.signal().unwrap_or(0));
        // A fixture may have a second exact output for a restricted runtime environment.
        let stdout_ok = a.stdout == want_out
            || std::fs::read(exp("stdout.alt")).is_ok_and(|alternate| a.stdout == alternate);
        if stdout_ok && a.stderr == want_err && code.to_string() == want_code.trim() {
            Ok(())
        } else {
            let why = if !stdout_ok { "stdout" } else if a.stderr != want_err { "stderr" } else { "exit code" };
            Err(format!("{d}/{name}: {why} differs (exit {code} vs {})", want_code.trim()))
        }
    });
    let ok = results.iter().filter(|r| r.is_ok()).count();
    let bad: Vec<String> = results.into_iter().filter_map(|r| r.err()).collect();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(bad.is_empty(), "{ok} same\n{}", bad.join("\n"));
}

/// tests/editions/NAME.rs, built at each edition E that tests/expected/editions.NAME.E.stdout is given for, prints that
/// (rustc's output at that edition)
#[test]
fn edition_dependent_programs_print_rustc_s_output_at_each_edition() {
    let dir = private_dir("zust_editions");
    let mut bad = vec![];
    let mut n = 0;
    for ent in std::fs::read_dir("tests/editions").unwrap() {
        let p = ent.unwrap().path();
        let name = p.file_stem().unwrap().to_string_lossy().to_string();
        let src = std::fs::read_to_string(&p).unwrap();
        for edition in [2015u16, 2018, 2021, 2024] {
            let Ok(want) = std::fs::read(format!("tests/expected/editions.{name}.{edition}.stdout")) else { continue };
            n += 1;
            let exe = dir.join(format!("{name}_{edition}"));
            let mut s = zustc::session::Session::new(zustc::session::Options { no_cache: true, jobs: 1, edition, ..Default::default() });
            if let Err(e) = s.build(&src, &exe) {
                bad.push(format!("{name} ({edition}): {}", e.lines().next().unwrap_or("")));
                continue;
            }
            let a = std::process::Command::new(&exe).output().unwrap();
            if a.stdout != want || !a.status.success() {
                bad.push(format!("{name} ({edition}): stdout differs (exit {:?})", a.status.code()));
            }
        }
    }
    assert!(n >= 2 && bad.is_empty(), "{n} runs\n{}", bad.join("\n"));
}

#[test]
fn panic_hooks_observe_payloads_locations_and_thread_panics() {
    let dir = private_dir("zust_panic_hooks");
    let source = dir.join("main.rs");
    let binary = dir.join("panic-hooks");
    std::fs::write(&source, r#"
fn main() {
    let arg = std::env::args().nth(1).unwrap();
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if info.payload().is::<usize>() {
            println!("{:?}", info.payload().downcast_ref::<usize>());
        } else {
            println!("hook {} {}", info.location().is_some(), info);
        }
    }));
    match arg.as_str() {
        "remove" => { let _ = std::panic::take_hook(); println!("ok"); }
        "remove-catch" => {
            assert!(std::panic::catch_unwind(|| panic!("before")).is_err());
            drop(std::panic::take_hook());
            assert!(std::panic::catch_unwind(|| panic!("after")).is_err());
            println!("caught");
        }
        "default" => { std::panic::set_hook(default_hook); panic!("original"); }
        "index" => { let v: Vec<i32> = vec![]; let _ = v[0]; }
        "payload" => std::panic::panic_any(77usize),
        "thread" => { let child = std::thread::spawn(|| panic!("child")); println!("joined {}", child.join().is_err()); }
        "recursive" => { std::panic::set_hook(Box::new(|_| panic!("again"))); panic!("first"); }
        _ => panic!("message {}", arg),
    }
}
"#).unwrap();
    let compiled = std::process::Command::new(env!("CARGO_BIN_EXE_zustc"))
        .arg(&source).arg("-o").arg(&binary).output().unwrap();
    assert!(compiled.status.success(), "{}", String::from_utf8_lossy(&compiled.stderr));
    for (arg, code, message) in [
        ("remove", 0, "ok"),
        ("index", 101, "index out of bounds: the len is 0 but the index is 0"),
        ("payload", 101, "Some(77)"),
        ("thread", 0, "child\njoined true"),
        ("custom", 101, "message custom"),
    ] {
        let run = std::process::Command::new(&binary).arg(arg).output().unwrap();
        assert_eq!(run.status.code(), Some(code), "{arg}: {run:?}");
        let out = String::from_utf8_lossy(&run.stdout);
        assert!(out.contains(message), "{arg}: {run:?}");
        if matches!(arg, "custom" | "thread" | "index") {
            assert!(out.contains("hook true panicked at "), "{arg}: {run:?}");
        }
        assert!(run.stderr.is_empty(), "{arg}: {run:?}");
    }
    let run = std::process::Command::new(&binary).arg("remove-catch").output().unwrap();
    assert!(run.status.success(), "{run:?}");
    let out = String::from_utf8_lossy(&run.stdout);
    assert!(out.contains("before") && !out.contains("after") && out.ends_with("caught\n"), "{run:?}");
    assert!(String::from_utf8_lossy(&run.stderr).contains("after"), "{run:?}");
    let run = std::process::Command::new(&binary).arg("default").output().unwrap();
    assert_eq!(run.status.code(), Some(101));
    assert!(String::from_utf8_lossy(&run.stderr).contains("original"), "{run:?}");
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        let run = std::process::Command::new(&binary).current_dir(&dir).arg("recursive").output().unwrap();
        assert_eq!(run.status.signal(), Some(6), "{run:?}");
    }
}

#[test]
fn pointer_ordering_and_address_equality_distinguish_metadata() {
    let dir = private_dir("zust_ptr_metadata");
    let source = dir.join("main.rs");
    std::fs::write(&source, r#"
fn main() {
    let bytes = [0u8, 1];
    let a: *const [u8] = &bytes[..1];
    let b: *const [u8] = &bytes[..];
    assert!(std::ptr::addr_eq(a, b));
    assert!(!std::ptr::eq(a, b));
    assert!(a.lt(&b));
    assert!(b.ge(&a));
    assert!(a.le(&b));
    assert!(b.gt(&a));
    let mut n = 2;
    let p = &mut n as *mut i32;
    let c = p.cast() as *const i32;
    assert!(std::ptr::eq(c, &n));
}
"#).unwrap();
    for backend in ["--backend=cranelift", "--backend=minclif"] {
        let exe = dir.join("ptr");
        let built = std::process::Command::new(env!("CARGO_BIN_EXE_zustc"))
            .args(["--no-cache", backend]).arg(&source).arg("-o").arg(&exe).output().unwrap();
        assert!(built.status.success(), "{backend}: {}", String::from_utf8_lossy(&built.stderr));
        let run = std::process::Command::new(&exe).output().unwrap();
        assert!(run.status.success(), "{backend}: {}", String::from_utf8_lossy(&run.stderr));
    }
}

#[test]
fn let_chains_drop_bound_values_once_before_fallback() {
    let dir = private_dir("zust_guard_drop");
    let source = dir.join("main.rs");
    std::fs::write(&source, r#"
struct Item(i32);
impl Drop for Item {
    fn drop(&mut self) { println!("drop {}", self.0); }
}
fn unwrap(value: Option<Option<Item>>) {
    if let Some(value) = value && let Some(value) = value {
        println!("got {}", value.0);
    } else {
        println!("empty");
    }
}
fn main() {
    unwrap(Some(Some(Item(1))));
    unwrap(Some(None));
    let item = 7;
    if let Some(item) = Some(Item(2)) && item.0 == 0 {
        panic!("unexpected branch");
    } else {
        println!("else {}", item);
    }
    match () {
        () if let Some(x) = Some(Item(3)) && x.0 == 0 => panic!("unexpected arm"),
        _ => println!("fallback"),
    }
}
"#).unwrap();
    for backend in ["--backend=cranelift", "--backend=minclif"] {
        let exe = dir.join("chain");
        let built = std::process::Command::new(env!("CARGO_BIN_EXE_zustc"))
            .args(["--no-cache", "--edition=2024", backend]).arg(&source).arg("-o").arg(&exe).output().unwrap();
        assert!(built.status.success(), "{backend}: {}", String::from_utf8_lossy(&built.stderr));
        let run = std::process::Command::new(&exe).output().unwrap();
        assert!(run.status.success(), "{backend}: {}", String::from_utf8_lossy(&run.stderr));
        assert_eq!(String::from_utf8_lossy(&run.stdout),
            "got 1\ndrop 1\nempty\ndrop 2\nelse 7\ndrop 3\nfallback\n", "{backend}");
    }
}

#[test]
fn while_let_chains_stop_at_the_first_failed_condition() {
    let dir = private_dir("zust_while_let");
    let source = dir.join("main.rs");
    std::fs::write(&source, r#"
fn next(n: i32) -> Option<Option<i32>> {
    if n < 3 { Some(Some(n + 1)) } else { Some(None) }
}

fn main() {
    let mut n = 0;
    let mut checks = 0;
    while let Some(a) = next(n) && let Some(b) = a && { checks += 1; b < 10 } {
        n = b;
        if n == 2 { continue; }
    }
    assert_eq!(n, 3);
    assert_eq!(checks, 3);
}
"#).unwrap();
    for backend in ["--backend=cranelift", "--backend=minclif"] {
        let exe = dir.join("chain");
        let built = std::process::Command::new(env!("CARGO_BIN_EXE_zustc"))
            .args(["--no-cache", "--edition=2024", backend]).arg(&source).arg("-o").arg(&exe).output().unwrap();
        assert!(built.status.success(), "{backend}: {}", String::from_utf8_lossy(&built.stderr));
        let run = std::process::Command::new(&exe).output().unwrap();
        assert!(run.status.success(), "{backend}: {}", String::from_utf8_lossy(&run.stderr));
    }
}

#[test]
fn array_and_box_into_iter_edition_boundaries() {
    let dir = private_dir("zust_into_iter_editions");
    let source = dir.join("main.rs");
    for edition in [2018, 2021, 2024] {
        let array = if edition < 2021 { "&1" } else { "1" };
        let slice = if edition < 2024 { "&5" } else { "5" };
        std::fs::write(&source, format!(r#"
fn owned<I: IntoIterator>(i: I) -> I::IntoIter {{ i.into_iter() }}
fn main() {{
    assert_eq!(owned([1, 2]).next(), Some(1));
    let a = [1, 2];
    let mut i = a.into_iter();
    assert_eq!(i.next(), Some({array}));
    let mut j = IntoIterator::into_iter(a);
    assert_eq!(j.next(), Some(1));
    let mut b = Box::new([3, 4]).into_iter();
    assert_eq!(b.len(), 2);
    assert_eq!(b.next(), Some(3));
    assert_eq!(b.next_back(), Some(4));
    assert_eq!(b.next(), None);
    let s = vec![5, 6].into_boxed_slice();
    let mut it = s.into_iter();
    assert_eq!(it.next(), Some({slice}));
    let mut k = IntoIterator::into_iter(vec![7, 8].into_boxed_slice());
    assert_eq!(k.next(), Some(7));
}}
"#)).unwrap();
        for backend in ["--backend=cranelift", "--backend=minclif"] {
            let exe = dir.join("iter");
            let built = std::process::Command::new(env!("CARGO_BIN_EXE_zustc"))
                .args(["--no-cache", backend]).arg(format!("--edition={edition}")).arg(&source).arg("-o").arg(&exe).output().unwrap();
            assert!(built.status.success(), "{edition} {backend} {}", String::from_utf8_lossy(&built.stderr));
            let run = std::process::Command::new(&exe).output().unwrap();
            assert!(run.status.success(), "{edition} {backend} {}", String::from_utf8_lossy(&run.stderr));
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn used_init_array_entries_run_before_main() {
    let dir = private_dir("zust_init_array");
    let source = dir.join("init.rs");
    let binary = dir.join("init");
    std::fs::write(&source, r#"
        #[used]
        #[unsafe(link_section = ".init_array")]
        static INIT: extern "C" fn() = hello;
        extern "C" fn hello() { println!("hello"); }

        #[used]
        #[unsafe(link_section = ".init_array")]
        static OTHER: extern "C" fn() = again;
        extern "C" fn again() { println!("again"); }

        #[used] static ORDINARY: extern "C" fn() = unused;
        extern "C" fn unused() { println!("unused"); }
        fn main() { println!("main"); }
    "#).unwrap();
    let compiled = std::process::Command::new(env!("CARGO_BIN_EXE_zustc"))
        .arg(&source).arg("-o").arg(&binary).output().unwrap();
    assert!(compiled.status.success(), "{}", String::from_utf8_lossy(&compiled.stderr));
    let result = std::process::Command::new(&binary).output().unwrap();
    assert!(result.status.success(), "{result:?}");
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(matches!(text.as_str(), "hello\nagain\nmain\n" | "again\nhello\nmain\n"), "{text:?}");
}

#[test]
fn tracked_calls_keep_file_names_and_reset_indirect_locations() {
    let dir = private_dir("zust_tracked");
    let root = dir.join("caller.rs");
    std::fs::write(&root, r#"
use std::panic::Location;
unsafe extern "Rust" {
    #[track_caller]
    safe fn site() -> &'static Location<'static>;
}
mod provider {
    #[unsafe(no_mangle)]
    #[track_caller]
    fn site() -> &'static std::panic::Location<'static> {
        std::panic::Location::caller()
    }
}
trait Report { fn report(&self); }
impl Report for () {
    #[track_caller]
    fn report(&self) {
        let location = Location::caller();
        println!("{} {}", location.file(), location.line());
    }
}
fn main() {
    let direct = site();
    println!("{} {}", direct.file(), direct.line());
    let f = site as fn() -> &'static Location<'static>;
    println!("{}", f().line());
    let value: &dyn Report = &();
    value.report();
}
"#).unwrap();
    let run = |compiler: &str, args: &[&str]| {
        let out = dir.join("report");
        let compiled = std::process::Command::new(compiler).args(args)
            .arg(&root).arg("-o").arg(&out).output().unwrap();
        assert!(compiled.status.success(), "{}", String::from_utf8_lossy(&compiled.stderr));
        let result = std::process::Command::new(out).output().unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        String::from_utf8(result.stdout).unwrap()
    };
    let expected = run("rustc", &["--edition=2024"]);
    for backend in ["--backend=cranelift", "--backend=minclif"] {
        assert_eq!(run(env!("CARGO_BIN_EXE_zustc"), &["--no-cache", backend]), expected);
    }
}
