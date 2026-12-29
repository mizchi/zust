//! zago against cargo:
//! - `path_workspace`: a workspace of path packages (a lib and a bin of one name, features through `default`,
//!   `features = [..]` and `dep:`, a dev-dependency that must not be built) runs as its cargo build does;
//! - `registry_crates_run_like_cargo`: the cratebench crates from crates.io (fnv, adler2, hex, itoa, rustc-hash,
//!   cfg-if; thiserror, with its build script and a stub for its proc-macro crate), built by zago, print what their
//!   cargo builds print;
//! - `metadata_matches_cargo`: `zago metadata` and `cargo metadata` give the same graph (packages, targets, ids,
//!   enabled features, edges and their kinds) for those packages and for cratebench/ui's dioxus and leptos apps;
//! - `build_scripts_match_cargo`: build scripts (a build-dependency, `links` metadata as `DEP_*`, code written to
//!   `OUT_DIR`, `rustc-cfg`, `rustc-env`, cargo's variables) give what they give under cargo, whichever compiler builds
//!   them, and run again only when what they depend on changes;
//! - `proc_macros_run_like_cargo`: a proc-macro crate (attribute, derive, function-like) is built by rustc and run by
//!   the toolchain's proc-macro server, and its users print what their cargo builds print;
//! - `errors`: what M0 does not do yet is an error that says so (proc macros without the server among them).
//!
//! The registry tests need cargo and the network (`cargo fetch`), as the rest of zust's tests do.

use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../../../tests/common/par.rs"]
mod par;

const ZAGO: &str = env!("CARGO_BIN_EXE_zago");

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// A target directory of the test's own (zago and cargo honor `CARGO_TARGET_DIR`)
fn tdir(name: &str) -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("zago").join(name)
}

/// A directory of this invocation alone (two runs of the tests at once do not share it), removed when dropped
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join("zago").join(format!("{name}-{}-{t}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
    fn write(&self, files: &[(&str, &str)]) {
        for (p, text) in files {
            let f = self.0.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, text).unwrap();
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(cmd: &mut Command) -> (bool, String, String) {
    let o = cmd.output().unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
}

fn zago(args: &[&str], manifest: &Path, target_dir: &Path) -> (bool, String, String) {
    run(Command::new(ZAGO).args(args).arg("--manifest-path").arg(manifest).env("CARGO_TARGET_DIR", target_dir))
}

/// Run without the toolchain's proc-macro server to exercise native workers.
fn zago_no_server(args: &[&str], manifest: &Path, target_dir: &Path) -> (bool, String, String) {
    run(Command::new(ZAGO).args(args).arg("--manifest-path").arg(manifest).env("CARGO_TARGET_DIR", target_dir).env("ZUSTC_PROC_MACRO_SRV", ""))
}

fn zago_macro_stubs(args: &[&str], manifest: &Path, target_dir: &Path) -> (bool, String, String) {
    let mut args = args.to_vec();
    args.extend(["--proc-macro-compiler", "rustc"]);
    zago_no_server(&args, manifest, target_dir)
}

fn cargo(args: &[&str], manifest: &Path, target_dir: &Path) -> (bool, String, String) {
    run(Command::new("cargo").args(args).arg("--manifest-path").arg(manifest).env("CARGO_TARGET_DIR", target_dir))
}

#[test]
fn dependency_raw_format_captures() {
    let project = Scratch::new("raw-captures");
    project.write(&[
        ("Cargo.toml", "[workspace]\nmembers = [\"app\", \"lib\"]\nresolver = \"2\"\n"),
        ("app/Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\ncfglib = { path = \"../lib\" }\n"),
        ("lib/Cargo.toml", "[package]\nname = \"cfglib\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("lib/src/lib.rs", r####"
pub const ASSET_ROOT_ENV: &str = "DIOXUS_ASSET_ROOT";
pub const FIRST: &str = "first";
pub const LAST: &str = "last";
pub fn meta(path: &str) -> String {
    let start = format!(r"{FIRST}");
    let end = format!(r###"{LAST}"###);
    format!(r#"{start} <meta name="{ASSET_ROOT_ENV}" content="{path}"> {end}"#,)
}
"####),
        ("app/src/main.rs", r#"fn main() { println!("{}", cfglib::meta("/app")); }"#),
    ]);
    let manifest = project.0.join("Cargo.toml");
    let args = ["run", "-p", "app"];
    let (ok, expected, err) = cargo(&args, &manifest, &project.0.join("cargo"));
    assert!(ok, "{err}");
    let (ok, actual, err) = zago(&args, &manifest, &project.0.join("zust"));
    assert!(ok, "{err}");
    assert_eq!(actual, expected);
}

#[test]
fn a_dependencys_width_constant_is_its_modules() {
    let project = Scratch::new("width-constant");
    project.write(&[
        ("Cargo.toml", "[workspace]\nmembers = [\"app\", \"lib\"]\nresolver = \"2\"\n"),
        ("app/Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\nprinter = { path = \"../lib\" }\n"),
        ("lib/Cargo.toml", "[package]\nname = \"printer\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("lib/src/lib.rs", r#"
#![no_std]
#[macro_use]
extern crate std;
pub mod print {
    use core::ffi::c_void;
    use core::fmt;
    const HEX_WIDTH: usize = 2 + 2 * core::mem::size_of::<usize>();
    pub struct Frame<'a, 'b> {
        pub fmt: &'a mut fmt::Formatter<'b>,
        pub symbol: usize,
    }
    impl Frame<'_, '_> {
        pub fn line(&mut self, ip: *mut c_void) -> fmt::Result {
            if self.symbol == 0 {
                write!(self.fmt, "{ip:HEX_WIDTH$?} - ")?;
            } else {
                write!(self.fmt, "{:1$}", "", HEX_WIDTH + 3)?;
            }
            self.symbol += 1;
            Ok(())
        }
    }
}
"#),
        ("app/src/main.rs", r#"
use printer::print::Frame;
struct Trace;
impl std::fmt::Debug for Trace {
    fn fmt(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut frame = Frame { fmt, symbol: 0 };
        frame.line(std::ptr::null_mut())?;
        frame.line(std::ptr::null_mut())
    }
}
fn main() { println!("{Trace:?}|"); }
"#),
    ]);
    let manifest = project.0.join("Cargo.toml");
    let args = ["run", "-p", "app"];
    let (ok, expected, err) = cargo(&args, &manifest, &project.0.join("cargo"));
    assert!(ok, "{err}");
    let (ok, actual, err) = zago(&args, &manifest, &project.0.join("zust"));
    assert!(ok, "{err}");
    assert_eq!(actual, expected);
}

#[test]
fn tokio_pinned_read_infers_callback_output_with_futures_io_present() {
    let project = Scratch::new("tokio-pinned-read");
    project.write(&[
        ("Cargo.toml", r#"[package]
name = "tokio-pinned-read"
version = "0.1.0"
edition = "2024"

[dependencies]
# Its AsyncRead implementation for Pin competes with Tokio's method on the pointee.
futures-io = "=0.3.34"
tokio = { version = "=1.54.1", features = ["io-util"] }

[workspace]
"#),
        ("src/main.rs", r#"
use std::io::{self, ErrorKind, Read};
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

struct Adapter<S>(S);

impl<S: Unpin> Adapter<S> {
    fn with_context<F, R>(&mut self, callback: F) -> Poll<io::Result<R>>
    where
        F: FnOnce(&mut Context<'_>, Pin<&mut S>) -> Poll<io::Result<R>>,
    {
        let mut context = Context::from_waker(Waker::noop());
        callback(&mut context, Pin::new(&mut self.0))
    }
}

impl<S: AsyncRead + Unpin> Read for Adapter<S> {
    fn read(&mut self, destination: &mut [u8]) -> io::Result<usize> {
        let mut buffer = ReadBuf::new(destination);
        match self.with_context(|context, stream| stream.poll_read(context, &mut buffer)) {
            Poll::Ready(Ok(_)) => Ok(buffer.filled().len()),
            Poll::Ready(Err(error)) => Err(error),
            Poll::Pending => Err(io::Error::from(ErrorKind::WouldBlock)),
        }
    }
}

fn main() {
    let (mut writer, reader) = tokio::io::duplex(64);
    let mut context = Context::from_waker(Waker::noop());
    assert!(matches!(Pin::new(&mut writer).poll_write(&mut context, b"abc"), Poll::Ready(Ok(3))));
    let mut buffer = [0; 3];
    println!("{:?}", Adapter(reader).read(&mut buffer));
    println!("{buffer:?}");
}
"#),
    ]);
    let manifest = project.0.join("Cargo.toml");
    std::fs::copy(repo().join("cratebench/survey/Cargo.lock"), project.0.join("Cargo.lock")).unwrap();
    let (ok, _, error) = cargo(&["fetch"], &manifest, &project.0.join("cargo"));
    assert!(ok, "cargo fetch: {error}");
    let (ok, output, error) = zago(&["run", "--offline", "-j1"], &manifest, &project.0.join("zust"));
    assert!(ok, "{error}");
    assert_eq!(output, "Ok(3)\n[97, 98, 99]\n");
}

#[test]
fn primitive_try_from_resolves_a_dependency_impl() {
    let project = Scratch::new("primitive-try-from-dependency");
    project.write(&[
        ("Cargo.toml", r#"[package]
name = "convert-app"
version = "0.1.0"
edition = "2021"
[dependencies]
convert-value = { path = "value" }
[workspace]
"#),
        ("value/Cargo.toml", r#"[package]
name = "convert-value"
version = "0.1.0"
edition = "2021"
"#),
        ("value/src/lib.rs", r#"
pub struct Value(pub i64);

impl TryFrom<Value> for i64 {
    type Error = Value;

    fn try_from(value: Value) -> Result<Self, Self::Error> {
        if value.0 > 0 { Ok(value.0) } else { Err(value) }
    }
}
"#),
        ("src/main.rs", r#"
use convert_value::Value;

struct BigInt(Value);

impl From<BigInt> for Value {
    fn from(value: BigInt) -> Self { value.0 }
}

impl TryFrom<BigInt> for i64 {
    type Error = BigInt;

    fn try_from(value: BigInt) -> Result<Self, Self::Error> {
        Self::try_from(Value::from(value)).map_err(BigInt)
    }
}

fn main() {
    assert_eq!(i64::try_from(BigInt(Value(3))).ok(), Some(3));
    assert_eq!(i64::try_from(BigInt(Value(-2))).err().unwrap().0.0, -2);
}
"#),
    ]);
    let manifest = project.0.join("Cargo.toml");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &manifest, &project.0);
    assert!(ok, "cargo generate-lockfile: {err}");
    let (ok, _, err) = zago(&["run", "--offline", "--locked"], &manifest, &project.0);
    assert!(ok, "zago run: {err}");
}

// A library's glob import of one of its own modules, `use crate::other::*`, brings the traits that module has, not a
// dependency's that no module it reaches names: `r.end().saturating_add(1)` of a `&usize` is usize's own method, not
// the dependency's `SaturatingAdd::saturating_add(&self, &Self)`, which `ext` imports (proptest's collection.rs, whose
// library the program writes as `pub mod proptest { .. }`, the `crate::` of its globs)
#[test]
fn library_glob_of_its_own_module_brings_only_that_modules_traits() {
    let project = Scratch::new("library-glob-own-module");
    project.write(&[
        ("Cargo.toml", r#"[package]
name = "glob-lib"
version = "0.1.0"
edition = "2021"
[dependencies]
sat-trait = { path = "sat" }
[workspace]
"#),
        ("sat/Cargo.toml", r#"[package]
name = "sat-trait"
version = "0.1.0"
edition = "2021"
"#),
        ("sat/src/lib.rs", r#"
pub trait SaturatingAdd: Sized {
    fn saturating_add(&self, v: &Self) -> Self;
}
impl SaturatingAdd for usize {
    fn saturating_add(&self, v: &Self) -> Self {
        usize::saturating_add(*self, *v)
    }
}
"#),
        ("src/lib.rs", r#"
pub mod other;
pub mod user;
pub mod ext {
    pub use sat_trait::SaturatingAdd;
    pub fn bump(r: &usize) -> usize {
        r.saturating_add(&2)
    }
}
"#),
        ("src/other.rs", r#"
pub fn helper() -> usize {
    1
}
"#),
        ("src/user.rs", r#"
use crate::other::*;
pub fn end(r: core::ops::RangeInclusive<usize>) -> usize {
    r.end().saturating_add(helper())
}
"#),
    ]);
    let manifest = project.0.join("Cargo.toml");
    let target = project.0.join("zust");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &manifest, &project.0);
    assert!(ok, "cargo generate-lockfile: {err}");
    let (ok, _, err) = zago(&["check", "--offline", "--locked"], &manifest, &target);
    assert!(ok, "zago check: {err}");
}

#[test]
fn cast_lints_do_not_apply_to_dependency_bodies() {
    let project = Scratch::new("cast-lints-dependency");
    project.write(&[
        ("Cargo.toml", r#"[package]
name = "cast-app"
version = "0.1.0"
edition = "2024"

[dependencies]
cast-lib = { path = "cast-lib" }

[workspace]
"#),
        ("cast-lib/Cargo.toml", r#"[package]
name = "cast-lib"
version = "0.1.0"
edition = "2024"
"#),
        ("cast-lib/src/lib.rs", r#"
pub const POINTER: *const u8 = &7u8 as *const u8;

pub fn pointer<T>(value: &mut T) -> *mut T {
    value as *mut T
}

pub fn number<T>(_: T, value: u32) -> u32 {
    value as u32
}

pub trait AssociatedPointer {
    const POINTER: *const u8;
}

pub fn associated_pointer<T: AssociatedPointer>() -> *const u8 {
    T::POINTER
}
"#),
        ("src/main.rs", r#"
#![deny(trivial_casts, trivial_numeric_casts)]
fn main() {
    let mut value = 7;
    let pointer = cast_lib::pointer(&mut value);
    assert!(!cast_lib::POINTER.is_null());
    println!("{} {}", unsafe { *pointer }, cast_lib::number((), 9));
}
"#),
    ]);
    let manifest = project.0.join("Cargo.toml");
    let target = project.0.join("zust");
    let (ok, _, error) = cargo(&["generate-lockfile", "--offline"], &manifest, &project.0);
    assert!(ok, "cargo generate-lockfile: {error}");
    let (ok, output, error) = zago(&["run", "--offline", "--locked"], &manifest, &target);
    assert!(ok, "{error}");
    assert_eq!(output, "7 9\n");

    project.write(&[("src/main.rs", r#"
#![deny(trivial_casts)]
fn main() {
    let mut value = 7;
    let pointer = &mut value as *mut i32;
    println!("{}", unsafe { *pointer });
}
"#)]);
    let (ok, _, error) = zago(&["build", "--offline"], &manifest, &target);
    assert!(!ok && error.contains("trivial cast"), "{error}");

    project.write(&[("src/main.rs", r#"
#![deny(trivial_numeric_casts)]
const UNUSED: u32 = 7u32 as u32;
fn main() {}
"#)]);
    let (ok, _, error) = zago(&["check", "--offline"], &manifest, &target);
    assert!(!ok && error.contains("trivial numeric cast"), "check of unused app constant: {error}");

    let app = r#"
struct App;
impl cast_lib::AssociatedPointer for App {
    const POINTER: *const u8 = &7u8 as *const u8;
}

fn main() {
    assert!(!cast_lib::associated_pointer::<App>().is_null());
}
"#;
    project.write(&[("src/main.rs", app)]);
    let (ok, _, error) = zago(&["build", "--offline"], &manifest, &target);
    assert!(ok, "build before enabling the lint: {error}");

    let denied_app = format!("#![deny(trivial_casts)]\n{app}");
    project.write(&[("src/main.rs", &denied_app)]);
    let (ok, _, error) = zago(&["build", "--offline"], &manifest, &target);
    assert!(!ok && error.contains("trivial cast"), "app constant read through a dependency generic: {error}");
}

/// A registry dependency's lints fail nothing, as cargo's `--cap-lints allow` (hyper-util's `#![deny(unused)]`): its crate
/// is `cap-lints=allow` in the workspace, and neither the package's own crates nor a path dependency's are. Under
/// `#![deny(unused)]`, an import of a dependency's macro or type is used where the package writes its name
/// (`use anyhow::bail;` with `bail!(..)`, `use log::Level;`)
#[test]
fn registry_dependency_lints_are_capped() {
    let project = Scratch::new("cap-lints");
    project.write(&[
        ("Cargo.toml", r#"[package]
name = "cap-app"
version = "0.1.0"
edition = "2024"

[dependencies]
anyhow = "=1.0.105"
log = "=0.4.35"
helper = { path = "helper" }

[workspace]
"#),
        ("helper/Cargo.toml", "[package]\nname = \"helper\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"),
        ("helper/src/lib.rs", "#![deny(unused)]\npub fn answer() -> u32 { 42 }\n"),
        ("src/main.rs", r#"#![deny(unused)]
use anyhow::bail;
use log::Level;

fn check(x: u32) -> anyhow::Result<u32> {
    if x > 100 {
        bail!("too big: {x}");
    }
    Ok(x)
}

fn main() {
    println!("{:?} {} {:?}", check(helper::answer()).ok(), check(500).is_err(), Level::Info);
}
"#),
    ]);
    let manifest = project.0.join("Cargo.toml");
    std::fs::copy(repo().join("cratebench/survey/Cargo.lock"), project.0.join("Cargo.lock")).unwrap();
    let (ok, _, error) = cargo(&["fetch"], &manifest, &project.0.join("cargo"));
    assert!(ok, "cargo fetch: {error}");
    let (ok, expected, error) = cargo(&["run", "-q", "--offline"], &manifest, &project.0.join("cargo"));
    assert!(ok, "cargo run: {error}");
    let target = project.0.join("zust");
    let (ok, output, error) = zago(&["run", "--offline", "-v"], &manifest, &target);
    assert!(ok, "{error}");
    assert_eq!(output, expected);
    let ws = std::fs::read_to_string(target.join("zust/debug/zago-ws.txt")).unwrap();
    let capped = |name: &str| {
        let line = ws.lines().find(|l| l.split_whitespace().nth(1) == Some(name)).unwrap_or_else(|| panic!("{name}:\n{ws}"));
        line.split_whitespace().any(|w| w == "cap-lints=allow")
    };
    assert!(capped("anyhow") && capped("log"), "{ws}");
    assert!(!capped("helper") && !capped("cap-app"), "{ws}");

    // (the package's own lints still fail it)
    project.write(&[("src/main.rs", "#![deny(unused)]\nuse log::Level;\nfn main() {}\n")]);
    let (ok, _, error) = zago(&["build", "--offline"], &manifest, &target);
    assert!(!ok && error.contains("unused import: `log::Level`"), "{error}");
}

#[test]
fn futures_lazy_outputs_type_subsequent_callbacks() {
    let project = Scratch::new("futures-lazy-output");
    project.write(&[
        ("Cargo.toml", r#"[package]
name = "futures-lazy-probe"
version = "0.1.0"
edition = "2024"
[dependencies]
futures = "=0.3.34"
[workspace]
"#),
        ("src/main.rs", r#"
use futures::executor::block_on;
use futures::future::{self, FutureExt, TryFutureExt};

fn main() {
    let value = future::lazy(|_| 2u8).map(|value| value * 10);
    println!("{}", block_on(value));

    let error = future::lazy(|_| Err::<u8, String>("bad".into()))
        .map_err(|err| println!("error: {err}"))
        .map(|_| ());
    block_on(error);
    println!("done");

    let annotated = future::lazy(|_: &mut std::task::Context<'_>| Err::<u8, String>("annotated".into()))
        .map_err(|err| println!("error: {err}"))
        .map(|_| ());
    block_on(annotated);
}
"#),
    ]);
    let manifest = project.0.join("Cargo.toml");
    std::fs::copy(repo().join("cratebench/survey/Cargo.lock"), project.0.join("Cargo.lock")).unwrap();
    let cargo_target = project.0.join("cargo");
    let (ok, _, err) = cargo(&["fetch"], &manifest, &cargo_target);
    assert!(ok, "cargo fetch: {err}");
    let (ok, actual, err) = zago(&["run", "--offline", "-j1"], &manifest, &project.0.join("zust"));
    assert!(ok, "{err}");
    assert_eq!(actual, "20\nerror: bad\ndone\nerror: annotated\n");
}

#[test]
fn tokio_framed_read_polls_with_a_discarded_ready_value() {
    let project = Scratch::new("tokio-framed-read");
    project.write(&[
        ("Cargo.toml", r#"[package]
name = "tokio-codec-probe"
version = "0.1.0"
edition = "2024"
[dependencies]
futures = "=0.3.34"
tokio-util = { version = "=0.7.20", features = ["codec"] }
[workspace]
"#),
        ("src/main.rs", r#"
use futures::StreamExt;
use tokio_util::codec::{FramedRead, LinesCodec};

fn main() {
    let data: &[u8] = b"ab\ncd\n";
    let mut lines = FramedRead::new(data, LinesCodec::new());
    println!("{:?}", futures::executor::block_on(lines.next()));
}
"#),
    ]);
    let manifest = project.0.join("Cargo.toml");
    std::fs::copy(repo().join("cratebench/survey/Cargo.lock"), project.0.join("Cargo.lock")).unwrap();
    let cargo_target = project.0.join("cargo");
    let (ok, _, err) = cargo(&["fetch"], &manifest, &cargo_target);
    assert!(ok, "cargo fetch: {err}");
    let (ok, actual, err) = zago(&["run", "--offline", "-j1"], &manifest, &project.0.join("zust"));
    assert!(ok, "{err}");
    assert_eq!(actual, "Some(Ok(\"ab\"))\n");
}

#[test]
fn tokio_framed_flush_uses_the_write_frame_borrow_impl() {
    let project = Scratch::new("tokio-framed-flush");
    project.write(&[
        ("Cargo.toml", r#"[package]
name = "tokio-framed-flush"
version = "0.1.0"
edition = "2024"
[dependencies]
futures = "=0.3.34"
tokio = { version = "=1.54.1", features = ["io-util"] }
tokio-util = { version = "=0.7.20", features = ["codec"] }
[workspace]
"#),
        ("src/main.rs", r#"
use futures::{Sink, SinkExt};
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use tokio::io::{AsyncReadExt, DuplexStream};
use tokio_util::codec::{Framed, LinesCodec};

type LineSink = Framed<DuplexStream, LinesCodec>;

fn main() {
    let (stream, mut peer) = tokio::io::duplex(32);
    let mut lines = Framed::new(stream, LinesCodec::new());
    let mut cx = Context::from_waker(Waker::noop());
    let ready = <LineSink as Sink<String>>::poll_ready(Pin::new(&mut lines), &mut cx);
    assert!(matches!(ready, Poll::Ready(Ok(()))));
    <LineSink as Sink<String>>::start_send(Pin::new(&mut lines), String::from("ab")).unwrap();
    let flushed = <LineSink as Sink<String>>::poll_flush(Pin::new(&mut lines), &mut cx);
    assert!(matches!(flushed, Poll::Ready(Ok(()))));
    let mut bytes = [0; 3];
    futures::executor::block_on(peer.read_exact(&mut bytes)).unwrap();
    assert_eq!(&bytes, b"ab\n");
    println!("{bytes:?}");

    futures::executor::block_on(lines.send(String::from("cd"))).unwrap();
    futures::executor::block_on(peer.read_exact(&mut bytes)).unwrap();
    assert_eq!(&bytes, b"cd\n");
}
"#),
    ]);
    let manifest = project.0.join("Cargo.toml");
    std::fs::copy(repo().join("cratebench/survey/Cargo.lock"), project.0.join("Cargo.lock")).unwrap();
    let (ok, _, err) = cargo(&["fetch"], &manifest, &project.0.join("cargo"));
    assert!(ok, "cargo fetch: {err}");
    let (ok, actual, err) = zago(&["run", "--offline", "-j1"], &manifest, &project.0.join("zust"));
    assert!(ok, "{err}");
    assert_eq!(actual, "[97, 98, 10]\n");
}

#[test]
fn path_workspace() {
    let m = fixture("path-ws/Cargo.toml");
    let t = tdir("path-ws");
    for (args, want) in [(&[][..], "app HELLO, ZAGO\nno extra\n"), (&["--features", "with-extra"][..], "app HELLO, ZAGO\nextra: 42\n")] {
        let mut a = vec!["run"];
        a.extend_from_slice(args);
        let (ok, out, err) = zago(&a, &m, &t);
        assert!(ok, "zago {a:?}: {err}");
        assert_eq!(out, want, "zago {a:?}");
    }
    // (the same build again compiles and links nothing)
    let (ok, _, err) = zago(&["build"], &m, &t);
    assert!(ok, "{err}");
    let (ok, _, err) = zago(&["build", "--time"], &m, &t);
    assert!(ok, "{err}");
    assert!(err.contains("fresh") && !err.contains("fns compiled") && !err.contains("link "), "a no-op build did work:\n{err}");
}

/// `-p` builds, checks and tests the members it names alone, with the features they activate (as cargo's resolver 2:
/// b turns on a's `extra`, so a's test sees it off with `-p a` and on in the whole workspace); `name@version` and
/// `--package=` name one too, `--workspace` selects every member, and a name no member has is an error
#[test]
fn package_flag_selects_members_like_cargo() {
    let ws = Scratch::new("package-flag");
    ws.write(&[
        ("Cargo.toml", "[workspace]\nmembers = [\"a\", \"b\", \"c\"]\nresolver = \"2\"\n"),
        ("a/Cargo.toml", "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\nextra = []\n"),
        ("a/src/lib.rs", "pub fn mode() -> &'static str {\n    if cfg!(feature = \"extra\") { \"extra\" } else { \"plain\" }\n}\n\n#[test]\nfn extra_off() {\n    assert_eq!(mode(), \"plain\");\n}\n"),
        ("b/Cargo.toml", "[package]\nname = \"b\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\na = { path = \"../a\", features = [\"extra\"] }\n"),
        ("b/src/main.rs", "fn main() {\n    println!(\"b {}\", a::mode());\n}\n"),
        ("c/Cargo.toml", "[package]\nname = \"c\"\nversion = \"0.2.0\"\nedition = \"2021\"\n"),
        ("c/src/lib.rs", "#[test]\nfn c_works() {\n    assert_eq!(1 + 1, 2);\n}\n"),
        (
            "Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"a\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"b\"\nversion = \"0.1.0\"\ndependencies = [\n \"a\",\n]\n\n[[package]]\nname = \"c\"\nversion = \"0.2.0\"\n",
        ),
    ]);
    let m = ws.0.join("Cargo.toml");
    let t = ws.0.join("target");
    let (ok, _, err) = zago(&["build", "-p", "a"], &m, &t);
    assert!(ok, "build -p a: {err}");
    assert!(!t.join("zust/debug/b").exists(), "build -p a built b");
    let (ok, _, err) = zago(&["test", "-p", "a"], &m, &t);
    assert!(ok, "test -p a (a's extra off): {err}");
    let (ok, _, _) = zago(&["test"], &m, &t);
    assert!(!ok, "test of the whole workspace: b turns on a's extra, and a's test fails then");
    // (`c@0.2` is a partial version, as cargo takes it: the first components of c's 0.2.0)
    for args in [&["test", "-p", "c@0.2.0"][..], &["test", "-p", "c@0.2"], &["test", "--package=c"], &["test", "-pc"]] {
        let (ok, _, err) = zago(args, &m, &t);
        assert!(ok, "{args:?}: {err}");
    }
    let (ok, out, err) = zago(&["run", "-p", "b"], &m, &t);
    assert!(ok, "run -p b: {err}");
    assert_eq!(out, "b extra\n");
    let (ok, _, err) = zago(&["build", "-p", "nosuch"], &m, &t);
    assert!(!ok && err.contains("package ID specification `nosuch` did not match any packages"), "{err}");
    // (a member's name with another version matches nothing, as in cargo)
    let (ok, _, err) = zago(&["build", "-p", "c@9.9.9"], &m, &t);
    assert!(!ok && err.contains("package ID specification `c@9.9.9` did not match any packages"), "{err}");
    let (ok, _, err) = zago(&["build", "--workspace"], &m, &t);
    assert!(ok, "build --workspace: {err}");
}

/// A member's dev-dependencies count only when that member is tested: x depends on y, and y's dev-dependency on x
/// turns on x's `extra`. `test -p x` builds y as x's dependency, not y's tests, so x's `extra` stays off, as in cargo
#[test]
fn package_flag_leaves_other_members_dev_dependencies_off() {
    let ws = Scratch::new("package-flag-dev");
    ws.write(&[
        ("Cargo.toml", "[workspace]\nmembers = [\"x\", \"y\"]\nresolver = \"2\"\n"),
        ("x/Cargo.toml", "[package]\nname = \"x\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\ny = { path = \"../y\" }\n\n[features]\nextra = []\n"),
        ("x/src/lib.rs", "pub fn mode() -> &'static str {\n    if cfg!(feature = \"extra\") { \"extra\" } else { y::name() }\n}\n\n#[test]\nfn extra_off() {\n    assert_eq!(mode(), \"y\");\n}\n"),
        ("y/Cargo.toml", "[package]\nname = \"y\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dev-dependencies]\nx = { path = \"../x\", features = [\"extra\"] }\n"),
        ("y/src/lib.rs", "pub fn name() -> &'static str {\n    \"y\"\n}\n"),
        (
            "Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"x\"\nversion = \"0.1.0\"\ndependencies = [\n \"y\",\n]\n\n[[package]]\nname = \"y\"\nversion = \"0.1.0\"\ndependencies = [\n \"x\",\n]\n",
        ),
    ]);
    let m = ws.0.join("Cargo.toml");
    let t = ws.0.join("target");
    let (ok, _, err) = zago(&["test", "-p", "x"], &m, &t);
    assert!(ok, "test -p x (x's extra off): {err}");
    // (testing y too turns it on, and x's test fails then, as cargo's does)
    let (ok, _, _) = zago(&["test", "--workspace"], &m, &t);
    assert!(!ok, "test --workspace: y's dev-dependency turns on x's extra");
}

/// A dependency just added to a manifest that Cargo.lock has a package for: zago takes the locked package and adds
/// the edge to the lock, as cargo does offline (text byte for byte), and `--locked` refuses to change the lock
#[test]
fn new_dependency_the_lock_has_a_package_for() {
    let ws = Scratch::new("lock-new-dep");
    let lock = "# This file is automatically @generated by Cargo.\n# It is not intended for manual editing.\nversion = 4\n\n\
                [[package]]\nname = \"a\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"b\"\nversion = \"0.1.0\"\n\
                dependencies = [\n \"a\",\n]\n\n[[package]]\nname = \"c\"\nversion = \"0.2.0\"\n";
    ws.write(&[
        ("Cargo.toml", "[workspace]\nmembers = [\"a\", \"b\", \"c\"]\nresolver = \"2\"\n"),
        ("a/Cargo.toml", "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("a/src/lib.rs", "pub fn one() -> u32 {\n    1\n}\n"),
        ("b/Cargo.toml", "[package]\nname = \"b\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\na = { path = \"../a\" }\n"),
        ("b/src/main.rs", "fn main() {\n    println!(\"{}\", a::one());\n}\n"),
        (
            "c/Cargo.toml",
            "[package]\nname = \"c\"\nversion = \"0.2.0\"\nedition = \"2021\"\n\n[dependencies]\na = { path = \"../a\" }\n\n[dev-dependencies]\na = { path = \"../a\" }\n",
        ),
        ("c/src/lib.rs", "pub fn two() -> u32 {\n    a::one() + 1\n}\n\n#[test]\nfn two_is_two() {\n    assert_eq!(two(), 2);\n}\n"),
        ("Cargo.lock", lock),
    ]);
    let m = ws.0.join("Cargo.toml");
    let t = ws.0.join("target");
    let read = || std::fs::read_to_string(ws.0.join("Cargo.lock")).unwrap();
    let (ok, _, err) = zago(&["build", "--locked"], &m, &t);
    assert!(!ok && err.contains("needs to be updated but --locked was passed"), "{err}");
    assert_eq!(read(), lock);
    let (ok, _, err) = zago(&["test", "-p", "c"], &m, &t);
    assert!(ok, "{err}");
    let want = lock.replacen("name = \"c\"\nversion = \"0.2.0\"\n", "name = \"c\"\nversion = \"0.2.0\"\ndependencies = [\n \"a\",\n]\n", 1);
    assert_eq!(read(), want);
    // (and the lock is now as the manifests want it)
    let (ok, _, err) = zago(&["build", "--locked"], &m, &t);
    assert!(ok, "{err}");
    // (a registry dependency named like a member is not that member: it needs a package the lock does not have)
    ws.write(&[(
        "b/Cargo.toml",
        "[package]\nname = \"b\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\na = { path = \"../a\" }\nc = \"0.2\"\n",
    )]);
    let (ok, _, err) = zago(&["build", "--locked"], &m, &t);
    assert!(!ok && err.contains("Cargo.lock does not resolve `c` for `b v0.1.0`"), "{err}");
    assert_eq!(read(), want);
    // (nor is a path whose manifest does not load: the locked member of its name is not taken in its place)
    ws.write(&[(
        "b/Cargo.toml",
        "[package]\nname = \"b\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\na = { path = \"../a\" }\nc = { path = \"../nope\" }\n",
    )]);
    let (ok, _, err) = zago(&["build", "--locked"], &m, &t);
    assert!(!ok && err.contains("Cargo.lock does not resolve `c` for `b v0.1.0`"), "{err}");
    assert_eq!(read(), want);
}

#[test]
fn futures_executor_returns_tokio_lock_guards() {
    let project = Scratch::new("futures-executor-tokio-rwlock");
    project.write(&[
        ("Cargo.toml", r#"[package]
name = "tokio-rwlock-probe"
version = "0.1.0"
edition = "2021"
[dependencies]
futures = "=0.3.34"
tokio = { version = "=1.54.1", features = ["sync"] }
[workspace]
"#),
        ("src/main.rs", r#"
use futures::executor::block_on;
use tokio::sync::RwLock;

fn main() {
    let lock = RwLock::new(5u32);
    let reader = block_on(lock.read());
    println!("{}", *reader);
    drop(reader);

    let mut writer = block_on(lock.write());
    *writer += 1;
    println!("{}", *writer);
}
"#),
    ]);
    let manifest = project.0.join("Cargo.toml");
    std::fs::copy(repo().join("cratebench/survey/Cargo.lock"), project.0.join("Cargo.lock")).unwrap();
    let cargo_target = project.0.join("cargo");
    let (ok, expected, err) = cargo(&["run", "--quiet"], &manifest, &cargo_target);
    assert!(ok, "cargo run: {err}");
    assert_eq!(expected, "5\n6\n");
    let (ok, actual, err) = zago(&["run", "--offline", "-j1"], &manifest, &project.0.join("zust"));
    assert!(ok, "zago run: {err}");
    assert_eq!(actual, expected);
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let p = e.unwrap().path();
        let q = to.join(p.file_name().unwrap());
        if p.is_dir() {
            if p.file_name().unwrap() != "target" {
                copy_dir(&p, &q);
            }
        } else {
            std::fs::copy(&p, &q).unwrap();
        }
    }
}

#[test]
fn independent_build_scripts_overlap_before_their_consumer() {
    let project = Scratch::new("script-jobs");
    let script = r#"
fn main() {
    let name = env!("CARGO_PKG_NAME");
    let peer = if name == "left" { "right" } else { "left" };
    println!("cargo:rerun-if-changed=build.rs");
    std::fs::write(format!("../{name}.ready"), "").unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !std::path::Path::new(&format!("../{peer}.ready")).exists() {
        assert!(std::time::Instant::now() < until, "peer did not start");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    println!("cargo:tag={name}");
}
"#;
    project.write(&[
        ("Cargo.toml", "[package]\nname = \"consumer\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\nleft = { path = \"left\" }\nmiddle = { path = \"middle\" }\nright = { path = \"right\" }\n[build-dependencies]\nhelper = { path = \"helper\" }\n[workspace]\n"),
        ("src/main.rs", "fn main() {}\n"),
        ("build.rs", r#"
fn main() {
    assert_eq!(std::env::var("DEP_LEFT_TAG").unwrap(), "left");
    assert_eq!(std::env::var("DEP_RIGHT_TAG").unwrap(), "right");
    println!("cargo:rerun-if-changed=build.rs");
}
"#),
        ("left/Cargo.toml", "[package]\nname = \"left\"\nversion = \"0.1.0\"\nedition = \"2021\"\nlinks = \"left\"\n"),
        // The consumer would rank first by build dependencies alone.
        // Its normal dependencies must run before it needs their tags.
        ("helper/Cargo.toml", "[package]\nname='helper'\nversion='0.1.0'\nedition='2021'\n"),
        ("helper/src/lib.rs", ""),
        ("left/src/lib.rs", ""),
        ("left/build.rs", script),
        // With only two slots, completing the middle script must
        // unblock the right one even while the left one waits.
        ("middle/Cargo.toml", "[package]\nname = \"middle\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("middle/src/lib.rs", ""),
        ("middle/build.rs", "fn main() { std::thread::sleep(std::time::Duration::from_millis(80)); }"),
        ("right/Cargo.toml", "[package]\nname = \"right\"\nversion = \"0.1.0\"\nedition = \"2021\"\nlinks = \"right\"\n"),
        ("right/src/lib.rs", ""),
        ("right/build.rs", script),
    ]);
    for compiler in ["rustc", "zustc"] {
        let target = project.0.join(compiler);
        let manifest = project.0.join("Cargo.toml");
        let args = ["build", "--build-script-compiler", compiler, "-j", "2"];
        let (ok, _, err) = zago(&args, &manifest, &target);
        assert!(ok, "{err}");
        for name in ["left", "right"] {
            std::fs::remove_file(project.0.join(format!("{name}.ready"))).unwrap();
        }
        let (ok, _, err) = zago(&args, &manifest, &target);
        assert!(ok, "{err}");
        assert!(!project.0.join("left.ready").exists());
        assert!(!project.0.join("right.ready").exists());
    }
}

#[test]
#[cfg(target_os = "linux")]
fn script_workspaces_reuse_only_valid_host_library_files() {
    use std::os::unix::fs::MetadataExt;

    let project = Scratch::new("script-host-cache");
    let package = |name| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[build-dependencies]\ngen = {{ path = \"../gen\" }}\n");
    let script = r#"fn main() { println!("cargo:rustc-env=VALUE={}", gen::value()); }"#;
    let library = r#"pub fn value() -> &'static str { env!("VALUE") }"#;
    project.write(&[
        ("Cargo.toml", "[package]\nname = \"consumer\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\nleft = { path = \"left\" }\nright = { path = \"right\" }\n[workspace]\n"),
        ("src/main.rs", r#"fn main() { println!("{} {}", left::value(), right::value()); }"#),
        ("gen/Cargo.toml", "[package]\nname = \"gen\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("gen/src/lib.rs", "pub fn value() -> u32 { 42 }"),
        ("left/Cargo.toml", &package("left")),
        ("left/src/lib.rs", library),
        ("left/build.rs", script),
        ("right/Cargo.toml", &package("right")),
        ("right/src/lib.rs", library),
        ("right/build.rs", script),
    ]);
    let manifest = project.0.join("Cargo.toml");
    let target = project.0.join("target");
    let build = |expected| {
        let (ok, actual, log) = zago(&["run", "--offline", "--build-script-compiler", "zustc", "-j", "2"], &manifest, &target);
        assert!(ok, "{log}");
        assert_eq!(actual, expected, "{log}");
    };
    build("42 42\n");
    let files: Vec<_> = std::fs::read_dir(target.join("zust/debug/build")).unwrap()
        .filter_map(|e| e.unwrap().path().join("zust/gen.o").metadata().ok())
        .collect();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].ino(), files[1].ino());
    project.write(&[("gen/src/lib.rs", "pub fn value() -> u32 { 170 }")]);
    build("170 170\n");
}

#[test]
fn proc_macro_in_build_script_and_host_library() {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return;
    }
    let project = Scratch::new("script-worker");
    let inner = |value| format!(r#"extern crate proc_macro;
#[proc_macro]
pub fn number(_: proc_macro::TokenStream) -> proc_macro::TokenStream {{
    "{value}u32".parse().unwrap()
}}
"#);
    project.write(&[
        ("Cargo.toml", "[package]\nname = \"consumer\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[build-dependencies]\nhelper = { path = \"helper\" }\nversion = { package = \"generator\", path = \"generator\" }\n[workspace]\n"),
        ("build.rs", r#"fn main() { println!("cargo:rustc-env=ANSWER={}", version::number!() + helper::number()); }"#),
        ("src/main.rs", r#"fn main() { println!("{}", env!("ANSWER")); }"#),
        ("helper/Cargo.toml", "[package]\nname = \"helper\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\ngenerator = { path = \"../generator\" }\n"),
        ("helper/src/lib.rs", "pub fn number() -> u32 { generator::number!() }"),
        ("generator/Cargo.toml", "[package]\nname = \"generator\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[lib]\nproc-macro = true\n"),
        ("generator/src/lib.rs", &inner(21)),
    ]);
    let manifest = project.0.join("Cargo.toml");
    let target = project.0.join("target");
    let build = |expected| {
        let args = ["run", "--offline", "--proc-macro-compiler", "zustc", "--build-script-compiler", "zustc"];
        let (ok, actual, log) = zago_no_server(&args, &manifest, &target);
        assert!(ok, "{log}");
        assert_eq!(actual, expected, "{log}");
    };
    build("42\n");
    build("42\n");
    project.write(&[("generator/src/lib.rs", &inner(31))]);
    build("62\n");
}

#[test]
fn build_scripts_match_cargo() {
    let sc = Scratch::new("build-script");
    copy_dir(&fixture("build-script"), &sc.0);
    let m = sc.0.join("Cargo.toml");
    let (ok, want, err) = cargo(&["run", "-q", "--offline"], &m, &sc.0.join("cargo-target"));
    assert!(ok, "cargo run: {err}");
    // (rustc for every script; auto: zustc for gen's (it can), rustc for the app's (a CString's `c[..]`))
    for c in ["rustc", "auto"] {
        let t = sc.0.join(format!("t-{c}"));
        let (ok, got, err) = zago(&["run", "--build-script-compiler", c], &m, &t);
        assert!(ok, "zago run ({c}): {err}");
        assert_eq!(got, want, "{c}");
        let compilers: Vec<String> = std::fs::read_dir(t.join("zust/debug/build"))
            .unwrap()
            .filter_map(|e| std::fs::read_to_string(e.unwrap().path().join("compiler")).ok())
            .map(|s| s.split(' ').next().unwrap().to_string())
            .collect();
        let mut compilers = compilers;
        compilers.sort();
        assert_eq!(compilers, if c == "rustc" { ["rustc", "rustc"] } else { ["rustc", "zustc"] }, "{c}");
    }
    // (again: no script runs; after an edit of build.rs (its rerun-if-changed) only the app's runs)
    let t = sc.0.join("t-auto");
    let (ok, _, err) = zago(&["build", "-v"], &m, &t);
    assert!(ok && !err.contains("Running build script"), "{err}");
    std::fs::write(sc.0.join("build.rs"), std::fs::read_to_string(sc.0.join("build.rs")).unwrap() + "\n// edited\n").unwrap();
    let (ok, _, err) = zago(&["build", "-v"], &m, &t);
    assert!(ok && err.contains("Running build script of `bsapp") && !err.contains("Running build script of `gen"), "{err}");
    // (a script that fails stops the build with its output)
    std::fs::write(sc.0.join("gen/build.rs"), "fn main() {\n    eprintln!(\"gen says no\");\n    std::process::exit(3);\n}\n").unwrap();
    let (ok, _, err) = zago(&["build"], &m, &t);
    assert!(!ok && err.contains("failed to run the build script of `gen v1.0.0`") && err.contains("gen says no"), "{err}");
}

#[test]
fn macros_in_dependency_modules_use_the_defining_crates_features() {
    let sc = Scratch::new("macro-features");
    sc.write(&[
        ("Cargo.toml", r#"
[package]
name = "app"
version = "0.1.0"
edition = "2024"
[features]
default = ["tracing"]
tracing = []
[dependencies]
client = { path = "client" }
[workspace]
"#),
        ("src/main.rs", r#"fn main() { println!("{} {}", cfg!(feature = "tracing"), client::enabled()); }"#),
        ("client/Cargo.toml", "[package]\nname = \"client\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[features]\ntracing = []\n"),
        ("client/src/lib.rs", r#"
macro_rules! debug {
    ($($arg:tt)+) => { #[cfg(feature = "tracing")] { absent_crate::debug!($($arg)+); } };
}
macro_rules! cfg_proto { ($($item:item)*) => { $($item)* }; }
cfg_proto! { mod proto; }
pub fn enabled() -> bool { proto::enabled() }
"#),
        ("client/src/proto.rs", r#"pub fn enabled() -> bool { debug!("off"); cfg!(feature = "tracing") }"#),
    ]);
    let (ok, out, err) = zago(&["run", "--offline"], &sc.0.join("Cargo.toml"), &sc.0.join("target"));
    assert!(ok, "{err}");
    assert_eq!(out, "true false\n");
}

#[test]
#[cfg(target_os = "linux")]
fn build_script_plain_and_dynamic_libraries_reach_the_linker() {
    let sc = Scratch::new("native-dynamic");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n"),
        ("src/main.rs", "unsafe extern \"C\" { fn app_value() -> i32; }\nfn main() { println!(\"{}\", unsafe { app_value() }); }\n"),
        ("value.c", "int app_value(void) { return 42; }\n"),
        ("build.rs", r#"
fn main() {
    let dir = std::env::var("OUT_DIR").unwrap();
    assert!(std::process::Command::new("cc").args(["-shared", "-fPIC", "value.c", "-o"])
        .arg(format!("{dir}/libapp_value.so")).status().unwrap().success());
    println!("cargo:rustc-link-search=native={dir}");
    println!("cargo:rustc-link-lib=app_value");
    println!("cargo:rustc-link-lib=dylib=m");
}
"#),
    ]);
    let (ok, out, err) = zago(&["run", "--offline", "--build-script-compiler", "rustc"], &sc.0.join("Cargo.toml"), &sc.0.join("target"));
    assert!(ok && !err.contains("not applied"), "{err}");
    assert_eq!(out, "42\n");
}

#[test]
fn build_script_archives_link_through_a_library_and_trigger_relink() {
    let sc = Scratch::new("native-archives");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nnative = { path = \"native\" }\n[workspace]\n"),
        ("src/main.rs", "fn main() { println!(\"{}\", native::value()); }\n"),
        ("native/Cargo.toml", "[package]\nname = \"native\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"),
        ("native/src/lib.rs", "unsafe extern \"C\" { fn native_value() -> i32; }\npub fn value() -> i32 { unsafe { native_value() } }\n"),
        ("native/outer.c", "extern int native_add(int);\nint native_value(void) { return native_add(40); }\n"),
        ("native/inner.c", "int native_add(int value) { return value + 2; }\n"),
        ("native/build.rs", r#"
use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("native archives");
    fs::create_dir_all(&dir).unwrap();
    println!("cargo:rustc-link-search=native={}", dir.display());
    for name in ["outer", "inner"] {
        let source = format!("{name}.c");
        let object = dir.join(format!("{name}.o"));
        let archive = dir.join(format!("lib{name}.a"));
        println!("cargo:rerun-if-changed={source}");
        assert!(Command::new("cc").args(["-c", &source, "-o"]).arg(&object).status().unwrap().success());
        assert!(Command::new("ar").arg("crs").arg(&archive).arg(&object).status().unwrap().success());
        println!("cargo:rustc-link-lib=static={name}");
    }
}
"#),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let (ok, expected, err) = cargo(&["run", "-q", "--offline"], &manifest, &sc.0.join("cargo-target"));
    assert!(ok, "{err}");
    assert_eq!(expected, "42\n");
    let target = sc.0.join("target");
    let args = ["run", "--offline", "--time", "--build-script-compiler", "rustc"];
    let (ok, out, err) = zago(&args, &manifest, &target);
    assert!(ok, "{err}");
    assert_eq!(out, "42\n");

    let (ok, out, err) = zago(&args, &manifest, &target);
    assert!(ok && !err.contains("link app"), "{err}");
    assert_eq!(out, "42\n");

    std::fs::write(sc.0.join("native/inner.c"), "int native_add(int value) { return value + 7; }\n").unwrap();
    let (ok, out, err) = zago(&args, &manifest, &target);
    assert!(ok, "{err}");
    assert_eq!(out, "47\n");
}

#[test]
fn wasm_static_archive_resolves_calls_and_exports_forwarders() {
    let sc = Scratch::new("wasm-archives");
    let probe = sc.0.join("probe.o");
    if !Command::new("clang").args(["--target=wasm32-unknown-unknown", "-x", "c", "-c", "/dev/null", "-o"])
        .arg(probe).output().is_ok_and(|o| o.status.success())
        || !Command::new("node").arg("--version").output().is_ok_and(|o| o.status.success())
    {
        return;
    }
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"archive-client\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\ncrate-type = [\"cdylib\"]\n[workspace]\n"),
        ("src/lib.rs", r#"
unsafe extern "C" {
    fn bridge(value: u32) -> u32;
    fn address_only(value: u32) -> u32;
    fn unused(ptr: *const i32) -> i32;
}
#[used]
static ARCHIVE_REF: unsafe extern "C" fn(u32) -> u32 = address_only;
#[unsafe(no_mangle)]
pub extern "C" fn rust_length(value: usize) -> u32 { value as u32 + 1 }
#[unsafe(no_mangle)]
pub extern "C" fn entry(value: u32) -> u32 { unsafe { bridge(value) } }
pub unsafe fn dead_code(ptr: *const i32) -> i32 { unsafe { unused(ptr) } }
"#),
        ("bridge.c", r#"
extern unsigned int inner(unsigned int);
__attribute__((weak, export_name("exposed_bridge")))
unsigned int bridge(unsigned int value) { return inner(value); }
"#),
        ("inner.c", "extern unsigned int rust_length(unsigned int);\nunsigned int inner(unsigned int value) { return rust_length(value); }\n"),
        ("address_only.c", "__attribute__((export_name(\"used_bridge\"))) unsigned int address_only(unsigned int value) { return value * 2; }\n"),
        ("unused.c", "int unused(int *ptr) { return *ptr; }\n"),
        ("build.rs", r#"
use std::{env, path::PathBuf, process::Command};

fn main() {
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut ar = Command::new("ar");
    ar.arg("crs").arg(dir.join("libhelpers.a"));
    for source in ["bridge.c", "inner.c", "address_only.c", "unused.c"] {
        let object = dir.join(format!("{source}.o"));
        assert!(Command::new("clang").args(["--target=wasm32-unknown-unknown", "-O2", "-c", source, "-o"])
            .arg(&object).status().unwrap().success());
        ar.arg(object);
        println!("cargo:rerun-if-changed={source}");
    }
    assert!(ar.status().unwrap().success());
    println!("cargo:rustc-link-search=native={}", dir.display());
    println!("cargo:rustc-link-lib=static=helpers");
}
"#),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let target = sc.0.join("target");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &manifest, &target);
    assert!(ok, "{err}");
    let args = ["build", "--release", "--offline", "--target", "wasm32-unknown-unknown", "--build-script-compiler", "rustc"];
    let (ok, _, err) = zago(&args, &manifest, &target);
    assert!(ok, "{err}");
    let module = target.join("zust/wasm32-unknown-unknown/release/archive_client.wasm");
    let run_module = |expected: &str| {
        let (ok, _, err) = run(Command::new("node").arg("-e").arg(r#"
const m = new WebAssembly.Module(require('node:fs').readFileSync(process.argv[1]));
if (WebAssembly.Module.imports(m).length) throw new Error('archive functions must be linked');
const e = new WebAssembly.Instance(m).exports;
const expected = Number(process.argv[2]);
const got = [e.entry(41), e.exposed_bridge(41), e.used_bridge(21)];
if (got[0] !== expected || got[1] !== expected || got[2] !== 42 || 'unused' in e) {
    throw new Error(`archive results ${got}, expected ${expected},${expected},42. Exports ${Object.keys(e)}`);
}
"#).arg(&module).arg(expected));
        assert!(ok, "{err}");
    };
    run_module("42");
    sc.write(&[("inner.c", "extern unsigned int rust_length(unsigned int);\nunsigned int inner(unsigned int value) { return rust_length(value) + 5; }\n")]);
    let (ok, _, err) = zago(&args, &manifest, &target);
    assert!(ok, "{err}");
    run_module("47");
}

#[test]
fn wasm_component_runtime_keeps_explicit_host_imports() {
    if !Command::new("node").arg("--version").output().is_ok_and(|o| o.status.success()) {
        return;
    }
    let sc = Scratch::new("wasm-component-runtime");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"component-runtime\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\ncrate-type = [\"cdylib\"]\n[workspace]\n"),
        ("src/lib.rs", r#"
#[used]
#[unsafe(link_section = "component-type:runtime-fixture")]
static METADATA: [u8; 1] = [0];

#[link(wasm_import_module = "host")]
unsafe extern "C" {
    #[link_name = "write"]
    fn explicit_write() -> u32;
}

#[unsafe(no_mangle)]
pub extern "C" fn probe() -> u32 {
    println!("stdout");
    eprintln!("stderr");
    unsafe { explicit_write() }
}

#[unsafe(no_mangle)]
pub extern "C" fn stop() {
    std::process::abort();
}
"#),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let target = sc.0.join("target");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &manifest, &target);
    assert!(ok, "{err}");
    let (ok, _, err) = zago(&["build", "--offline", "--target", "wasm32-unknown-unknown"], &manifest, &target);
    assert!(ok, "{err}");
    let module = target.join("zust/wasm32-unknown-unknown/debug/component_runtime.wasm");
    let (ok, _, err) = run(Command::new("node").arg("-e").arg(r#"
const m = new WebAssembly.Module(require('node:fs').readFileSync(process.argv[1]));
const imports = WebAssembly.Module.imports(m).map(({module, name}) => `${module}.${name}`);
if (imports.join() !== 'host.write') throw new Error(`unexpected imports: ${imports}`);
const e = new WebAssembly.Instance(m, {host: {write: () => 42}}).exports;
if (e.probe() !== 42) throw new Error('explicit host import did not run');
try { e.stop(); } catch (error) {
    if (error instanceof WebAssembly.RuntimeError) process.exit(0);
    throw error;
}
throw new Error('abort returned');
"#).arg(module));
    assert!(ok, "{err}");
}

/// The same programs built for wasm32 and run under the repository's sandbox host print what their native builds print:
/// the build scripts run on the host, the crates are one module
#[test]
fn futures_then_infers_a_range_from_the_callback() {
    let project = Scratch::new("futures-then-range");
    project.write(&[
        ("Cargo.toml", r#"[package]
name = "futures-then-range"
version = "0.1.0"
edition = "2024"
[dependencies]
futures = "=0.3.34"
[workspace]
"#),
        ("src/main.rs", r#"
use futures::executor::block_on;
use futures::stream::{self, StreamExt};

async fn request(id: u32) -> String {
    format!("r{id}")
}

fn main() {
    let result = block_on(
        stream::iter(1..=4)
            .then(request)
            .fold(String::new(), |a, s| async move { a + &s }),
    );
    println!("{result}");
}
"#),
    ]);
    let manifest = project.0.join("Cargo.toml");
    std::fs::copy(repo().join("cratebench/survey/Cargo.lock"), project.0.join("Cargo.lock")).unwrap();
    let (ok, _, err) = cargo(&["fetch"], &manifest, &project.0.join("cargo"));
    assert!(ok, "cargo fetch: {err}");
    let (ok, actual, err) = zago(&["run", "--offline", "-j1"], &manifest, &project.0.join("zust"));
    assert!(ok, "{err}");
    assert_eq!(actual, "r1r2r3r4\n");
}

#[test]
fn proc_macros_run_like_cargo() {
    // (a proc-macro crate of the workspace: an attribute with arguments, used through a library that re-exports it; a
    //  derive with a helper attribute, whose output calls that library; function-like macros as an item and in an
    //  expression; doc comments as `#[doc]`; the expansion's environment; paths from the crate and from the library
    //  beside `macro_rules!` of their names, and in `stringify!`. rustc builds it, the toolchain's proc-macro server
    //  runs it)
    let sc = Scratch::new("proc-macro");
    copy_dir(&fixture("proc-macro"), &sc.0);
    let m = sc.0.join("Cargo.toml");
    let (ok, want, err) = cargo(&["run", "-q", "--offline"], &m, &sc.0.join("cargo-target"));
    assert!(ok, "cargo run: {err}");
    let t = sc.0.join("zago-target");
    let (ok, got, err) = zago(&["run", "--proc-macro-compiler", "rustc"], &m, &t);
    assert!(ok, "zago run: {err}");
    assert_eq!(got, want);
    // (again: nothing rebuilt, the dylib and the expansions are kept)
    let (ok, _, err) = zago(&["build", "--time", "--proc-macro-compiler", "rustc"], &m, &t);
    assert!(ok, "{err}");
    assert!(err.contains("fresh") && !err.contains("fns compiled"), "a no-op build did work:\n{err}");
    // (a change to the proc macro: rebuilt, and the crates that use it see its new output)
    let lib = sc.0.join("pm/src/lib.rs");
    let src = std::fs::read_to_string(&lib).unwrap();
    std::fs::write(&lib, src.replace("{n}() * {k}", "{n}() * {k} + 1")).unwrap();
    let (ok, got, err) = zago(&["run", "--proc-macro-compiler", "rustc"], &m, &t);
    assert!(ok, "zago run: {err}");
    assert_eq!(got.lines().next(), Some("7 22"), "{got}");
    // (a file the proc macro includes from outside its package: rustc's dep-info has it)
    std::fs::write(sc.0.join("shared.txt"), "shared v2\n").unwrap();
    let (ok, got, err) = zago(&["run"], &m, &t);
    assert!(ok, "zago run: {err}");
    assert_eq!(got.lines().last(), Some("shared v2"), "{got}");
}

#[test]
fn derive_output_uses_compile_time_environment() {
    let sc = Scratch::new("derive-env");
    copy_dir(&fixture("proc-macro"), &sc.0);
    std::fs::write(sc.0.join("src/main.rs"), r#"
use re::Describe;

#[derive(Describe)]
struct Example;

fn main() {
    let (required, optional) = Example::package();
    println!("{required} {}", optional.unwrap());
}
"#).unwrap();
    let manifest = sc.0.join("Cargo.toml");
    let (ok, want, err) = cargo(&["run", "-q", "--offline"], &manifest, &sc.0.join("cargo-target"));
    assert!(ok, "cargo run: {err}");
    let (ok, got, err) = zago(&["run", "--proc-macro-compiler", "rustc"], &manifest, &sc.0.join("zago-target"));
    assert!(ok, "zago run: {err}");
    assert_eq!(got, want);
}

// Exercise the same wire format at sizes that do not fit in a real
// macro fixture, including the longest possible decimal span record.
#[allow(dead_code)]
mod worker_encoding {
    include!("../src/proc_macro_worker.rs.in");

    #[test]
    fn span_records_and_hex_input() {
        let mut records = String::new();
        let mut expected = String::new();
        for attr in [false, true] {
            let source = if attr { "a" } else { "b" };
            for (offset, start, end) in [(0, 9, 10), (100, 0, 99), (usize::MAX, usize::MAX, usize::MAX)] {
                __zpm_span(&mut records, offset, Span { request: 1, attr, start, end });
                expected.push_str(&format!("{offset}:{source}:{start}:{end};"));
            }
        }
        assert_eq!(records, expected);
        assert_eq!(__zpm_decode("6142c39FE697a5E69CACe8aa9e"), "aBß日本語");
        assert_eq!(__zpm_decode(""), "");
        assert_eq!(__zpm_decode("000A09"), "\0\n\t");
    }
}

#[test]
fn zustc_proc_macro_worker_matches_cargo() {
    let sc = Scratch::new("proc-macro-worker");
    let app = "use describe::Describe;\n#[derive(Describe)] struct Alpha { value: core::primitive::u8 }\n#[derive(Describe)] struct Beta;\nmod marker;\nfn main() { let _ = line!(); println!(\"{} {}\", Alpha::describe(), Beta::describe()); }\n";
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\ndescribe = { path = \"describe\" }\n[workspace]\n"),
        ("src/main.rs", app),
        ("src/marker.rs", "pub fn marker() {}\n"),
        ("describe/Cargo.toml", "[package]\nname = \"describe\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n"),
        ("describe/src/suffix.rs", "pub fn value() -> &'static str { include_str!(\"../suffix.txt\") }\n"),
        ("describe/suffix.txt", ""),
        ("describe/src/lib.rs", r#"
extern crate proc_macro;
use proc_macro::{Delimiter, Spacing, TokenStream, TokenTree};
mod suffix;

#[proc_macro_derive(Describe)]
pub fn describe(input: TokenStream) -> TokenStream {
    let mut tokens = input.into_iter();
    tokens.next();
    if let Some(TokenTree::Ident(ident)) = tokens.next() {
        let name = format!("{}", &proc_macro::Ident::new(&ident.to_string(), ident.span()));
        if name == "Alpha" {
            let mut joint = false;
            if let Some(TokenTree::Group(group)) = tokens.next() {
                if group.delimiter() == Delimiter::Brace {
                    for token in group.stream() {
                        if let TokenTree::Punct(punct) = token {
                            joint |= punct.as_char() == ':' && punct.spacing() == Spacing::Joint;
                        }
                    }
                }
            }
            if !joint {
                return "compile_error!(\"Describe lost a joint colon\");".parse().unwrap();
            }
        }
        if name != "Invalid" {
            return format!("impl {name} {{ pub fn describe() -> &'static str {{ concat!(stringify!({name}), {:?}) }} }}", suffix::value()).parse().unwrap();
        }
    }
    "compile_error!(\"Describe requires a valid name\");".parse().unwrap()
}
"#),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let cargo_target = sc.0.join("cargo-target");
    let toolchain_target = sc.0.join("toolchain-target");
    let zust_target = sc.0.join("zust-target");
    let (ok, want, err) = cargo(&["run", "-q", "--offline"], &manifest, &cargo_target);
    assert!(ok, "cargo run: {err}");
    let (ok, toolchain, err) = zago(&["run", "--proc-macro-compiler", "rustc"], &manifest, &toolchain_target);
    assert!(ok, "zago toolchain server: {err}");
    let (ok, got, err) = zago_no_server(&["run", "--time"], &manifest, &zust_target);
    assert!(ok, "zago worker: {err}");
    assert_eq!(toolchain, want);
    assert_eq!(got, want);
    assert!(err.contains("built by zustc") && err.matches("expanded Describe").count() == 2, "{err}");
    assert_eq!(err.matches("started proc-macro worker").count(), 1, "{err}");
    let exp = |target: &Path| {
        let files = files_with(&target.join("zust/debug/.zago-units"), "/app.prep");
        assert_eq!(files.len(), 1);
        let prep = std::fs::read_to_string(&files[0]).unwrap();
        let mut parts = prep.splitn(4, '\n');
        let own_len: usize = parts.nth(1).unwrap().parse().unwrap();
        let own = &parts.nth(1).unwrap()[..own_len];
        own.lines().filter_map(|line| line.split_once(zust_core::pm::MARK)).map(|(_, expanded)| {
            zust_core::lexer::tokenize(expanded.as_bytes()).into_iter()
                .map(|(_, start, end)| expanded[start..end].to_string()).collect::<Vec<_>>()
        }).collect::<Vec<_>>()
    };
    let expansion = exp(&zust_target);
    assert_eq!(expansion.len(), 2, "{expansion:?}");
    assert_eq!(expansion, exp(&toolchain_target));

    let (ok, _, err) = zago_no_server(&["build", "--time"], &manifest, &zust_target);
    assert!(ok && !err.contains("built by zustc") && !err.contains("expanded Describe") && !err.contains("started proc-macro worker"), "{err}");

    // Moving the second invocation must not invalidate it. Reuse the
    // first invocation on the next edit, even though it was a miss here.
    // The extra line moves a module boundary and changes the crate's
    // line! mapping, which must not invalidate the other invocation.
    let edited = app.replace("primitive::u8", "primitive::u16,\n extra: u8");
    sc.write(&[("src/main.rs", &edited)]);
    let (ok, got, err) = zago_no_server(&["run", "--time"], &manifest, &zust_target);
    assert!(ok && err.matches("expanded Describe").count() == 1, "{err}");
    assert_eq!(got, want);
    sc.write(&[("src/main.rs", &edited.replace("Beta", "Gamma"))]);
    let (ok, got, err) = zago_no_server(&["run", "--time"], &manifest, &zust_target);
    assert!(ok && err.matches("expanded Describe").count() == 1, "{err}");
    assert_eq!(got, "Alpha Gamma\n");

    // Touch a caller after both derives. Force fresh expansion too.
    sc.write(&[("src/main.rs", &edited.replace("Beta", "Gamma").replace("{} {}", "{} + {}"))]);
    let (ok, got, err) = zago_no_server(&["run", "--time"], &manifest, &zust_target);
    assert!(ok && !err.contains("expanded Describe") && !err.contains("started proc-macro worker"), "{err}");
    assert_eq!(got, "Alpha + Gamma\n");
    let (ok, fresh, err) = zago_no_server(&["run", "--time", "--no-cache"], &manifest, &zust_target);
    assert!(ok && err.matches("expanded Describe").count() == 2, "{err}");
    assert_eq!(got, fresh);

    sc.write(&[("src/main.rs", app)]);
    sc.write(&[("describe/suffix.txt", "+")]);
    let (ok, changed, err) = zago_no_server(&["run", "--time"], &manifest, &zust_target);
    assert!(ok && err.contains("built by zustc") && err.matches("expanded Describe").count() == 2, "{err}");
    assert_eq!(changed, "Alpha+ Beta+\n");

    sc.write(&[("src/main.rs", &app.replace("Alpha", "Invalid"))]);
    let (cargo_ok, _, cargo_err) = cargo(&["check", "--offline"], &manifest, &cargo_target);
    let (zust_ok, _, zust_err) = zago_no_server(&["build"], &manifest, &zust_target);
    assert!(!cargo_ok && cargo_err.contains("Describe requires a valid name"), "{cargo_err}");
    assert!(!zust_ok && zust_err.contains("Describe requires a valid name"), "{zust_err}");
}

#[test]
fn multiple_proc_macro_workers_run_without_the_toolchain_server() {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return;
    }
    let sc = Scratch::new("multiple-proc-macro-workers");
    let macro_manifest = |name| {
        format!(
            r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2024"
[lib]
proc-macro = true
"#
        )
    };
    let macro_source = |name, value| {
        format!(
            r#"extern crate proc_macro;
use proc_macro::TokenStream;

#[proc_macro]
pub fn {name}(_: TokenStream) -> TokenStream {{ "{value}u32".parse().unwrap() }}
"#
        )
    };
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nfirst_macro = { path = \"first_macro\" }\nsecond_macro = { path = \"second_macro\" }\n[workspace]\n"),
        ("src/main.rs", r#"fn main() { println!("{}", first_macro::first!() + second_macro::second!()); }"#),
        ("first_macro/Cargo.toml", &macro_manifest("first_macro")),
        ("first_macro/src/lib.rs", &macro_source("first", 19)),
        ("second_macro/Cargo.toml", &macro_manifest("second_macro")),
        ("second_macro/src/lib.rs", &macro_source("second", 23)),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let (cargo_ok, expected, cargo_err) = cargo(&["run", "--offline", "-q"], &manifest, &sc.0.join("cargo"));
    assert!(cargo_ok, "{cargo_err}");
    assert_eq!(expected, "42\n");
    let (ok, got, err) = zago_no_server(
        &["run", "--offline", "--time"],
        &manifest,
        &sc.0.join("zust"),
    );
    assert!(ok, "{err}");
    assert_eq!(got, expected);
    assert!(err.contains("proc-macro worker first_macro built by zustc"), "{err}");
    assert!(err.contains("proc-macro worker second_macro built by zustc"), "{err}");
    // Both workers need the compiler's shim. Neither needs the other
    // worker's object or its generated dispatch code.
    assert_eq!(err.matches("reused host libraries: 1").count(), 1, "{err}");
    let target = sc.0.join("uncached");
    let (ok, got, err) = zago_no_server(&["run", "--offline", "--time", "--no-cache"], &manifest, &target);
    assert!(ok, "{err}");
    assert_eq!(got, expected);
    assert!(!target.join("zust/debug/proc-macro-deps").exists());
    assert!(!err.contains("reused host libraries: 1"), "{err}");
}

#[test]
fn cold_workers_share_host_dependencies_but_keep_distinct_externs() {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return;
    }
    let sc = Scratch::new("worker-host-graph");
    let worker = |name, dep| format!(r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2024"
[lib]
proc-macro = true
[dependencies]
shared = {{ path = "../shared" }}
numbers = {{ package = "{dep}", path = "../{dep}" }}
"#);
    let helper = |name, version| format!(r#"[package]
name = "{name}"
version = "{version}"
edition = "2024"
[lib]
name = "helper"
"#);
    let code = r#"extern crate proc_macro;
use proc_macro::TokenStream;
#[proc_macro]
pub fn answer(_: TokenStream) -> TokenStream {
    format!("{}u32", shared::adjust(numbers::base())).parse().unwrap()
}
"#;
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nleft = { path = \"left\" }\nright = { path = \"right\" }\n[workspace]\n"),
        ("src/main.rs", r#"fn main() { println!("{} {}", left::answer!(), right::answer!()); }"#),
        ("shared/Cargo.toml", "[package]\nname = \"shared\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"),
        ("shared/src/lib.rs", "pub fn adjust(x: u32) -> u32 { x + 1 }"),
        ("first/Cargo.toml", &helper("first", "1.0.0")),
        ("second/Cargo.toml", &helper("second", "2.0.0")),
        ("first/src/lib.rs", "pub fn base() -> u32 { 11 }"),
        ("second/src/lib.rs", "pub fn base() -> u32 { 22 }"),
        ("left/Cargo.toml", &worker("left", "first")),
        ("left/src/lib.rs", code),
        ("right/Cargo.toml", &worker("right", "second")),
        ("right/src/lib.rs", code),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let compile = |expected: &str, cold: bool| {
        let (ok, got, log) = zago_no_server(
            &["run", "--offline", "--time", "--proc-macro-compiler", "zustc"],
            &manifest, &sc.0.join("zust"),
        );
        assert!(ok, "{log}");
        assert_eq!(got, expected, "{log}");
        assert_eq!(log.matches("shared host graph").count(), if cold { 2 } else { 0 }, "{log}");
        log
    };
    let (ok, expected, err) = cargo(&["run", "--offline", "-q"], &manifest, &sc.0.join("cargo"));
    assert!(ok, "{err}");
    assert_eq!(expected, "12 23\n");
    compile(&expected, true);
    let log = compile(&expected, false);
    assert!(!log.contains("built by zustc"), "{log}");
    sc.write(&[("shared/src/lib.rs", "pub fn adjust(x: u32) -> u32 { x + 9 }")]);
    compile("20 31\n", false);
    sc.write(&[("first/src/lib.rs", "pub fn base() -> u32 { 33 }")]);
    compile("42 31\n", false);

    // A build dependency has already created the worker directory.
    // The two target macros must still share their release host graph.
    let mut app = std::fs::read_to_string(&manifest).unwrap();
    app.push_str("\n[build-dependencies]\nbootstrap = { path = \"bootstrap\" }\n");
    sc.write(&[
        ("Cargo.toml", &app),
        ("build.rs", "fn main() { assert_eq!(bootstrap::number!(), 7u32); }"),
        ("bootstrap/Cargo.toml", "[package]\nname = \"bootstrap\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n"),
        ("bootstrap/src/lib.rs", r#"extern crate proc_macro;
use proc_macro::TokenStream;
#[proc_macro]
pub fn number(_: TokenStream) -> TokenStream { "7u32".parse().unwrap() }
"#),
    ]);
    for cold in [true, false] {
        let (ok, got, log) = zago_no_server(
            &["run", "--release", "--offline", "--time", "--proc-macro-compiler", "zustc", "--build-script-compiler", "zustc"],
            &manifest, &sc.0.join("zust"),
        );
        assert!(ok, "{log}");
        assert_eq!(got, "42 31\n", "{log}");
        assert_eq!(log.matches("shared host graph").count(), if cold { 2 } else { 0 }, "{log}");
        assert_eq!(log.matches("built by zustc").count(), if cold { 3 } else { 0 }, "{log}");
    }
}

#[test]
fn shared_workers_survive_nested_and_failed_siblings() {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) { return; }
    let sc = Scratch::new("partial-worker-graph");
    let worker = |name, dependency| format!(r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2024"
[lib]
proc-macro = true
[dependencies]
{dependency} = {{ path = "../{dependency}" }}
"#);
    let app = |last: &str| format!(r#"[package]
name = "app"
version = "0.1.0"
edition = "2024"
[dependencies]
left = {{ path = "left" }}
right = {{ path = "right" }}
outer = {{ path = "outer" }}
{last}
[workspace]
"#);
    let code = |value| format!(r#"extern crate proc_macro;
use proc_macro::TokenStream;
#[proc_macro]
pub fn value(_: TokenStream) -> TokenStream {{
    let n: u32 = {value};
    format!("{{n}}u32").parse().unwrap()
}}
"#);
    sc.write(&[
        ("Cargo.toml", &app("")),
        ("src/main.rs", r#"fn main() { println!("{} {} {}", left::value!(), right::value!(), outer::value!()); }"#),
        ("shared/Cargo.toml", "[package]\nname = \"shared\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"),
        ("shared/src/lib.rs", "pub fn base() -> u32 { 7 }"),
        ("left/Cargo.toml", &worker("left", "shared")),
        ("left/src/lib.rs", &code("shared::base()")),
        ("right/Cargo.toml", &worker("right", "shared")),
        ("right/src/lib.rs", &code("shared::base() + 1")),
        ("outer/Cargo.toml", &worker("outer", "left")),
        ("outer/src/lib.rs", &code("left::value!() + 2")),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let args = ["run", "--offline", "-j", "1", "--time", "--proc-macro-compiler", "zustc"];
    let target = sc.0.join("target-good");
    let (ok, got, log) = zago_no_server(&args, &manifest, &target);
    assert!(ok, "{log}");
    assert_eq!(got, "7 8 9\n");
    assert_eq!(log.matches("shared host graph").count(), 2, "{log}");
    assert!(log.contains("proc-macro worker outer built by zustc"), "{log}");
    sc.write(&[("shared/src/lib.rs", "pub fn base() -> u32 { 17 }")]);
    let (ok, got, log) = zago_no_server(&args, &manifest, &target);
    assert!(ok, "{log}");
    assert_eq!(got, "17 18 19\n");

    sc.write(&[
        ("Cargo.toml", &app(r#"zzbroken = { path = "zzbroken" }"#)),
        ("zzbroken/Cargo.toml", &worker("zzbroken", "shared")),
        ("zzbroken/src/lib.rs", &code("false")),
    ]);
    let target = sc.0.join("target-bad");
    let (ok, _, log) = zago_no_server(&args, &manifest, &target);
    assert!(!ok && log.contains("zzbroken"), "{log}");
    assert!(log.contains("completed proc-macro workers"), "{log}");
    sc.write(&[("zzbroken/src/lib.rs", &code("1"))]);
    let (ok, got, log) = zago_no_server(&args, &manifest, &target);
    assert!(ok, "{log}");
    assert_eq!(got, "17 18 19\n");
    assert!(log.contains("proc-macro worker left reused"), "{log}");
}

#[test]
fn nested_workers_share_ready_dependencies_and_track_inner_edits() {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) { return; }
    let sc = Scratch::new("nested-worker-waves");
    let worker = |name, deps| format!(r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2024"
[lib]
proc-macro = true
[dependencies]
{deps}
"#);
    let code = |expr| format!(r#"extern crate proc_macro;
use proc_macro::TokenStream;
#[proc_macro]
pub fn value(_: TokenStream) -> TokenStream {{
    let n: u32 = {expr};
    format!("{{n}}u32").parse().unwrap()
}}
"#);
    // Both waves depend on base 0.1. Only the inner workers also
    // use another library named base, from a different package.
    let left = "common = { path = \"../common\" }\nbase = { path = \"../base\" }";
    let right = "common = { path = \"../common\" }\nlegacy = { path = \"../legacy\" }";
    let nested = "left = { path = \"../left\" }\nright = { path = \"../right\" }\nbase = { path = \"../base\" }";
    sc.write(&[
        ("Cargo.toml", r#"[package]
name = "app"
version = "0.1.0"
edition = "2024"
[dependencies]
first = { path = "first" }
second = { path = "second" }
[workspace]
"#),
        ("src/main.rs", r#"fn main() { println!("{} {}", first::value!(), second::value!()); }"#),
        ("base/Cargo.toml", "[package]\nname = \"base\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"),
        ("base/src/lib.rs", "pub fn number() -> u32 { 7 }"),
        ("legacy/Cargo.toml", "[package]\nname = \"legacy\"\nversion = \"0.2.0\"\nedition = \"2024\"\n[lib]\nname = \"base\"\n"),
        ("legacy/src/lib.rs", "pub fn number() -> u32 { 8 }"),
        ("common/Cargo.toml", "[package]\nname = \"common\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"),
        ("common/src/lib.rs", "pub fn id(n: u32) -> u32 { n }"),
        ("left/Cargo.toml", &worker("left", left)),
        ("left/src/lib.rs", &code("common::id(base::number())")),
        ("right/Cargo.toml", &worker("right", right)),
        ("right/src/lib.rs", &code("common::id(base::number())")),
        ("first/Cargo.toml", &worker("first", nested)),
        ("first/src/lib.rs", &code("left::value!() + right::value!() + base::number()")),
        ("second/Cargo.toml", &worker("second", nested)),
        ("second/src/lib.rs", &code("left::value!() * right::value!()")),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let args = ["run", "--offline", "-j", "2", "--time", "--proc-macro-compiler", "zustc"];
    let target = sc.0.join("target");
    let run = || zago_no_server(&args, &manifest, &target);
    let (ok, got, log) = run();
    assert!(ok, "{log}");
    assert_eq!(got, "22 56\n");
    assert_eq!(log.matches("shared host graph").count(), 4, "{log}");
    assert_eq!(log.matches("built 2 proc-macro workers together").count(), 2, "{log}");
    let workers = target.join("zust/debug/proc-macro-workers");
    assert!(workers.join("shared/base_v0_2_0.o").is_file(), "{log}");
    for group in ["shared", "shared-1"] {
        assert!(workers.join(group).join("base.o").is_file(), "{group}: {log}");
    }
    let (ok, got, log) = run();
    assert!(ok && !log.contains("built by zustc"), "{log}");
    assert_eq!(got, "22 56\n");
    sc.write(&[("left/src/lib.rs", &code("base::number() + 2"))]);
    let (ok, got, log) = run();
    assert!(ok, "{log}");
    assert_eq!(got, "24 72\n", "{log}");
    sc.write(&[("base/src/lib.rs", "pub fn number() -> u32 { 8 }")]);
    let (ok, got, log) = run();
    assert!(ok, "{log}");
    assert_eq!(got, "26 80\n", "{log}");
}

#[test]
fn shared_workers_restore_individually_across_targets() {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) { return; }
    let sc = Scratch::new("shared-worker-store");
    let worker = |name| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n[dependencies]\nshared = {{ path = \"../shared\" }}\n");
    let code = |offset| format!(r#"extern crate proc_macro;
use proc_macro::TokenStream;
#[proc_macro]
pub fn value(_: TokenStream) -> TokenStream {{
    let n = shared::base() + {offset};
    format!("{{n}}u32").parse().unwrap()
}}
"#);
    sc.write(&[
        ("Cargo.toml", r#"[package]
name = "app"
version = "0.1.0"
edition = "2024"
[dependencies]
left = { path = "left" }
right = { path = "right" }
[workspace]
"#),
        ("src/main.rs", r#"fn main() { println!("{} {}", left::value!(), right::value!()); }"#),
        ("shared/Cargo.toml", "[package]\nname = \"shared\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"),
        ("shared/src/lib.rs", "pub fn base() -> u32 { 7 }"),
        ("left/Cargo.toml", &worker("left")),
        ("left/src/lib.rs", &code(0)),
        ("right/Cargo.toml", &worker("right")),
        ("right/src/lib.rs", &code(1)),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &manifest, &tdir("shared-worker-store"));
    assert!(ok, "{err}");
    let build = |target: &str, expected: &str, restored: usize| {
        let (ok, out, err) = run(Command::new(ZAGO)
            .args(["run", "-j", "4", "--time", "--offline", "--locked", "--proc-macro-compiler", "zustc", "--manifest-path"])
            .arg(&manifest).env("CARGO_TARGET_DIR", sc.0.join(target)).env("ZUST_STORE", sc.0.join("store"))
            .env("ZUSTC_PROC_MACRO_SRV", ""));
        assert!(ok, "{target}: {err}");
        assert_eq!(out, expected, "{target}: {err}");
        assert_eq!(err.matches("from the store").count(), restored, "{target}: {err}");
        assert_eq!(err.matches("shared host graph").count(), 2 - restored, "{target}: {err}");
    };
    build("cold", "7 8\n", 0);
    build("restored", "7 8\n", 2);
    // A hit before the missing worker must not displace its executable.
    sc.write(&[("right/src/lib.rs", &code(3))]);
    build("mixed", "7 10\n", 1);
    sc.write(&[("shared/src/lib.rs", "pub fn base() -> u32 { 9 }")]);
    build("edited", "9 12\n", 0);
    sc.write(&[
        ("shared/build.rs", "fn main() {}"),
        ("shared/src/lib.rs", r#"pub fn base() -> u32 {
            if env!("OUT_DIR").contains("first-dir") { 3 } else { 5 }
        }"#),
    ]);
    build("first-dir", "3 6\n", 0);
    build("second-dir", "5 8\n", 0);
}

#[test]
fn cold_workers_can_overlap_a_closed_set_of_target_libraries() {
    check_target_overlap("worker-target-libraries", &["left", "right"], false);
}

#[test]
fn cold_single_worker_can_overlap_independent_target_libraries() {
    check_target_overlap("single-worker-target-libraries", &["left"], false);
}

#[test]
fn cold_target_outnumbers_slots_with_worker_stubs() {
    // Four worker stubs and the application share four target jobs.
    check_target_overlap("worker-stub-refill", &["first", "second", "third", "fourth"], false);
}

#[test]
fn prebuilt_libraries_survive_a_source_newer_than_the_build() {
    check_target_overlap("worker-target-clock-skew", &["left", "right"], true);
}

fn check_target_overlap(name: &str, workers: &[&str], newer_source: bool) {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) { return; }
    let project = Scratch::new(name);
    let mut lock = String::from("version = 4\n");
    let mut package = |name: &str, deps: &str, registry: bool| {
        lock.push_str(&format!("\n[[package]]\nname = \"{name}\"\nversion = \"1.0.0\"\n"));
        if registry { lock.push_str("source = \"registry+https://github.com/rust-lang/crates.io-index\"\n"); }
        if !deps.is_empty() { lock.push_str(&format!("dependencies = [{deps}]\n")); }
    };
    let deps = workers.iter().map(|n| format!("\"{n}\", ")).collect::<String>();
    package("app", &format!("{deps}\"total\""), false);
    let mut paths = String::new();
    let mut calls = String::new();
    for &name in workers {
        paths.push_str(&format!("{name} = {{ path = \"{name}\" }}\n"));
        calls.push_str(&format!("{name}::value!() + "));
        package(name, "\"shared\"", false);
        project.write(&[
            (&format!("{name}/Cargo.toml"), &format!(r#"[package]
name = "{name}"
version = "1.0.0"
edition = "2024"
[lib]
proc-macro = true
[dependencies]
shared = "1"
"#)),
            (&format!("{name}/src/lib.rs"), r#"extern crate proc_macro;
use proc_macro::TokenStream;
#[proc_macro]
pub fn value(_: TokenStream) -> TokenStream {
    format!("{}u32", shared::val()).parse().unwrap()
}
"#),
        ]);
    }
    for (name, value) in [("shared", "5"), ("extra", "7"), ("total", "shared::val() + extra::val()")] {
        let dir = format!("home/registry/src/index.crates.io-1949cf8c6b5b557f/{name}-1.0.0");
        let mut toml = format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\nedition = \"2024\"\n");
        if name == "total" {
            package(name, "\"extra\", \"shared\"", true);
            toml.push_str("[dependencies]\nshared = \"1\"\nextra = \"1\"\n");
        } else {
            package(name, "", true);
        }
        project.write(&[
            (&format!("{dir}/Cargo.toml"), &toml),
            (&format!("{dir}/src/lib.rs"), &format!("pub fn val() -> u32 {{ {value} }}")),
        ]);
    }
    project.write(&[
        ("Cargo.toml", &format!(r#"[workspace]
[package]
name = "app"
version = "1.0.0"
edition = "2024"
[dependencies]
{paths}total = "1"
"#)),
        ("Cargo.lock", &lock),
        ("src/main.rs", &format!(r#"fn main() {{ println!("{{}}", {calls}total::val()); }}"#)),
    ]);
    let build = |jobs: &str| {
        let (ok, out, log) = run(Command::new(ZAGO)
            .args(["run", "--frozen", "--time", "-j", jobs, "--proc-macro-compiler", "zustc"])
            .current_dir(&project.0).env("CARGO_HOME", project.0.join("home")).env("CARGO_TARGET_DIR", project.0.join(jobs))
            .env("ZUSTC_PROC_MACRO_SRV", "").env_remove("ZUST_STORE").env_remove("ZUSTC_NO_STAMP"));
        assert!(ok, "{log}");
        assert_eq!(out, format!("{}\n", 12 + workers.len() * 5), "{log}");
        log
    };
    if newer_source {
        let file = project.0.join("home/registry/src/index.crates.io-1949cf8c6b5b557f/extra-1.0.0/src/lib.rs");
        let future = std::time::SystemTime::now() + std::time::Duration::from_secs(3600);
        std::fs::File::open(file).unwrap().set_modified(future).unwrap();
    }
    let log = build("4");
    assert!(log.contains("3 independent libraries with 2 jobs alongside 2 host jobs"), "{log}");
    if newer_source {
        // No workspace stamp can be trusted here. The ordinary build still
        // validates the object produced in parallel with the host graph.
        let units = project.0.join("4/zust/debug/.zago-units");
        assert!(std::fs::read_dir(units).unwrap().all(|p| !p.unwrap().path().join("zust-ws.stamp").exists()));
        assert!(log.lines().any(|line| line.split_whitespace().eq(["total", "fresh"])), "{log}");
        return;
    }
    let units = project.0.join("4/zust/debug/.zago-units");
    let seeds = std::fs::read_dir(units).unwrap().map(|e| e.unwrap().path())
        .filter(|p| !p.join("app").exists() && p.join("zust-ws.stamp").is_file()).collect::<Vec<_>>();
    assert_eq!(seeds.len(), 1, "{log}");
    assert!(seeds[0].join("total.o").exists(), "{log}");
    assert!(!build("4").contains("independent libraries"));
    assert!(!build("1").contains("independent libraries"));
}

#[test]
fn one_worker_keeps_both_versions_of_a_nested_macro() {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return;
    }
    let sc = Scratch::new("two-host-macro-versions");
    let inner = |value| format!(r#"extern crate proc_macro;
#[proc_macro]
pub fn value(_: proc_macro::TokenStream) -> proc_macro::TokenStream {{ "{value}u32".parse().unwrap() }}
"#);
    sc.write(&[
        ("Cargo.toml", r#"[package]
name = "app"
version = "0.1.0"
edition = "2021"
[dependencies]
outer = { path = "outer" }
[workspace]
exclude = ["old", "new"]
"#),
        ("src/main.rs", r#"fn main() { println!("{}", outer::both!()); }"#),
        ("outer/Cargo.toml", r#"[package]
name = "outer"
version = "0.1.0"
edition = "2021"
[lib]
proc-macro = true
[dependencies]
left = { path = "../left" }
right = { path = "../right" }
"#),
        ("outer/src/lib.rs", r#"extern crate proc_macro;
#[proc_macro]
pub fn both(_: proc_macro::TokenStream) -> proc_macro::TokenStream {
    (left::get() * 100 + right::get()).to_string().parse().unwrap()
}
"#),
        ("left/Cargo.toml", r#"[package]
name = "left"
version = "0.1.0"
edition = "2021"
[dependencies]
old_macro = { package = "inner", path = "../old" }
"#),
        ("left/src/lib.rs", "pub fn get() -> u32 { old_macro::value!() }"),
        ("right/Cargo.toml", r#"[package]
name = "right"
version = "0.1.0"
edition = "2021"
[dependencies]
inner = { path = "../new" }
"#),
        ("right/src/lib.rs", "pub fn get() -> u32 { inner::value!() }"),
        ("old/Cargo.toml", r#"[package]
name = "inner"
version = "1.0.0"
edition = "2021"
[lib]
proc-macro = true
"#),
        ("new/Cargo.toml", r#"[package]
name = "inner"
version = "2.0.0"
edition = "2021"
[lib]
proc-macro = true
"#),
        ("old/src/lib.rs", &inner(17)),
        ("new/src/lib.rs", &inner(29)),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let (ok, expected, err) = cargo(&["run", "--offline", "-q"], &manifest, &sc.0.join("cargo"));
    assert!(ok, "{err}");
    assert_eq!(expected, "1729\n");
    let target = sc.0.join("zust");
    let args = ["run", "--offline", "--time", "--proc-macro-compiler", "zustc"];
    let (ok, got, err) = zago_no_server(&args, &manifest, &target);
    assert!(ok, "{err}");
    assert_eq!(got, expected);
    sc.write(&[("new/src/lib.rs", &inner(41))]);
    let (ok, got, err) = zago_no_server(&args, &manifest, &target);
    assert!(ok, "{err}");
    assert_eq!(got, "1741\n");
}

#[test]
fn proc_macro_worker_expands_macros_in_host_dependencies() {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return;
    }
    let sc = Scratch::new("nested-proc-macro-workers");
    let inner = |value| format!(r#"extern crate proc_macro;
use proc_macro::TokenStream;

#[proc_macro]
pub fn answer(_: TokenStream) -> TokenStream {{ "{value}u32".parse().unwrap() }}
"#);
    sc.write(&[
        ("Cargo.toml", r#"[package]
name = "app"
version = "0.1.0"
edition = "2024"
[dependencies]
outer = { path = "outer" }
[workspace]
"#),
        ("src/main.rs", r#"fn main() { println!("{}", outer::answer!()); }"#),
        ("outer/Cargo.toml", r#"[package]
name = "outer"
version = "0.1.0"
edition = "2024"
[lib]
proc-macro = true
[dependencies]
bridge = { path = "../bridge" }
"#),
        ("outer/src/lib.rs", r#"extern crate proc_macro;
use proc_macro::TokenStream;

#[proc_macro]
pub fn answer(_: TokenStream) -> TokenStream {
    bridge::answer().to_string().parse().unwrap()
}
"#),
        ("bridge/Cargo.toml", r#"[package]
name = "bridge"
version = "0.1.0"
edition = "2024"
[dependencies]
inside = { package = "inner", path = "../inner" }
"#),
        ("bridge/src/lib.rs", r#"pub fn answer() -> u32 { inside::answer!() }"#),
        ("inner/Cargo.toml", r#"[package]
name = "inner"
version = "0.1.0"
edition = "2024"
[lib]
proc-macro = true
"#),
        ("inner/src/lib.rs", &inner(42)),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let (ok, expected, err) = cargo(&["run", "--offline", "-q"], &manifest, &sc.0.join("cargo"));
    assert!(ok, "{err}");
    assert_eq!(expected, "42\n");
    let args = ["run", "--offline", "--time"];
    let target = sc.0.join("zust");
    let (ok, got, err) = zago_no_server(&args, &manifest, &target);
    assert!(ok, "{err}");
    assert_eq!(got, expected);
    assert!(err.contains("proc-macro worker inner built by zustc"), "{err}");
    assert!(err.contains("proc-macro worker outer built by zustc"), "{err}");

    let worker_dir = std::fs::read_dir(target.join("zust/debug/proc-macro-workers")).unwrap()
        .map(|entry| entry.unwrap())
        .find(|entry| entry.file_name().to_string_lossy().starts_with("inner-")).unwrap().path();
    std::fs::remove_file(worker_dir.join("stub.rs")).unwrap();
    let (ok, got, err) = zago_no_server(&args, &manifest, &target);
    assert!(ok, "{err}");
    assert_eq!(got, expected);

    sc.write(&[("inner/src/lib.rs", &inner(43))]);
    let (ok, got, err) = zago_no_server(&args, &manifest, &target);
    assert!(ok, "{err}");
    assert_eq!(got, "43\n");
}

#[test]
fn zustc_proc_macro_worker_runs_function_and_attribute_macros() {
    let sc = Scratch::new("proc-macro-worker-kinds");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nworker = { path = \"macro\" }\n[workspace]\n"),
        ("src/main.rs", r#"
#[worker::add(5)]
fn base() -> u32 { 7 }

#[worker::main]
fn kept() -> u32 { 1 }

#[derive(worker::Value)]
struct Example;

fn main() {
    assert_eq!(worker::text!(), "quoted \"text\"\n");
    assert_eq!(worker::source!((a  + /* untouched */ b)), "(a  + /* untouched */ b)");
    assert_eq!(worker::copies!((r#type "λ")), "λ");
    println!("{} {} {} {} {}", answer(), worker::input!(3), kept(), Example::value(), worker::constant!());
}
"#),
        ("macro/Cargo.toml", "[package]\nname = \"worker\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n"),
        ("macro/src/lib.rs", r#"
extern crate proc_macro;
use proc_macro::{token_stream, Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

#[proc_macro]
pub fn source(input: TokenStream) -> TokenStream {
    let mut token = input.into_iter().next().unwrap();
    let span = token.span();
    assert_eq!(span.start().source_text().unwrap(), "");
    assert_eq!(span.end().source_text().unwrap(), "");
    token.set_span(Span::mixed_site().located_at(span));
    let text = token.span().source_text().unwrap();
    TokenTree::from(Literal::string(&text)).into()
}

#[proc_macro]
pub fn copies(input: TokenStream) -> TokenStream {
    let mut copy = input.clone().into_iter().next().unwrap();
    let original = input.into_iter().next().unwrap();
    let span = original.span();
    copy.set_span(Span::call_site());
    assert_eq!(original.span().source_text().unwrap(), "(r#type \"λ\")");
    let TokenTree::Group(group) = copy else { panic!() };
    let mut changed = group.stream().into_iter();
    let mut ident = changed.next().unwrap();
    let mut literal = changed.next().unwrap();
    ident.set_span(span);
    literal.set_span(span);
    assert_eq!(ident.span().source_text(), span.source_text());
    assert_eq!(literal.span().source_text(), span.source_text());
    let mut intact = group.stream().into_iter();
    assert_eq!(intact.next().unwrap().span().source_text().unwrap(), "r#type");
    let value = intact.next().unwrap();
    assert_eq!(value.span().source_text().unwrap(), "\"λ\"");
    value.into()
}

#[proc_macro]
pub fn input(input: TokenStream) -> TokenStream {
    assert!(!input.is_empty());
    assert!(!format!("{:?}", input.clone().into_iter().next().unwrap().span()).is_empty());
    format!("({0}) + ({0})", input).parse().unwrap()
}

struct Remaining(token_stream::IntoIter);

impl Iterator for Remaining {
    type Item = TokenTree;
    fn next(&mut self) -> Option<TokenTree> {
        self.0.next()
    }
}

#[proc_macro]
pub fn constant(input: TokenStream) -> TokenStream {
    assert!(input.is_empty());
    assert!(TokenStream::new().is_empty());
    assert!(" \t\u{200e}\n// comment\n/* nested /* comment */ here */".parse::<TokenStream>().unwrap().is_empty());
    assert!(!"/* comment */ ()".parse::<TokenStream>().unwrap().is_empty());
    assert!(!"/// documentation\n".parse::<TokenStream>().unwrap().is_empty());
    assert!(!"/** documentation */".parse::<TokenStream>().unwrap().is_empty());
    let span = Span::call_site();
    assert_eq!(Ident::new("base", span).to_string(), "base");
    let mut plus = Punct::new('+', Spacing::Alone);
    assert!(plus == '+');
    assert!('+' == plus);
    assert!(plus != '-');
    assert_eq!(TokenTree::from(plus.clone()).to_string(), "+");
    assert_eq!(TokenTree::from(Ident::new("base", span)).to_string(), "base");
    let group = "(value)".parse::<TokenStream>().unwrap().into_iter().next().unwrap();
    assert_eq!(group.to_string(), "(value)");
    plus.set_span(span);
    let mut tokens = TokenStream::new();
    tokens.extend([
        TokenTree::from("3".parse::<Literal>().unwrap()),
        TokenTree::from(plus),
        TokenTree::from("1".parse::<Literal>().unwrap()),
    ]);
    let mut remaining = Remaining(tokens.into_iter());
    let mut stream = TokenStream::new();
    stream.extend(&mut remaining);
    let mut remaining = Remaining(stream.into_iter());
    let collected: TokenStream = (&mut remaining).collect();
    let mut output: TokenStream = "0 +".parse().unwrap();
    output.extend(&mut Remaining(collected.into_iter()));
    output
}

#[proc_macro]
pub fn text(_: TokenStream) -> TokenStream {
    let mut literal = Literal::string("quoted \"text\"\n");
    let span = literal.span();
    literal.set_span(span);
    let mut tree = TokenTree::from(literal);
    tree.set_span(span);
    let mut group = Group::new(Delimiter::Parenthesis, tree.into());
    let group_span = group.span();
    group.set_span(group_span);
    [TokenTree::from(group)].into_iter().collect()
}

#[proc_macro_attribute]
pub fn add(attr: TokenStream, item: TokenStream) -> TokenStream {
    format!("{item} fn answer() -> u32 {{ base() + {attr} }}").parse().unwrap()
}

macro_rules! passthrough_attribute {
    ($name:ident) => {
        #[proc_macro_attribute]
        pub fn $name(_: TokenStream, item: TokenStream) -> TokenStream { item }
    };
}

passthrough_attribute!(main);

#[proc_macro_derive(Value)]
pub fn derive_value(_: TokenStream) -> TokenStream {
    "impl Example { fn value() -> u32 { 3 } }".parse().unwrap()
}
"#),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let (ok, expected, err) = cargo(&["run", "-q", "--offline"], &manifest, &sc.0.join("cargo"));
    assert!(ok, "cargo run: {err}");
    assert_eq!(expected, "12 6 1 3 4\n");

    let args = ["run", "--time"];
    let (ok, actual, err) = zago_no_server(&args, &manifest, &sc.0.join("zust"));
    assert!(ok && err.contains("proc-macro worker worker built by zustc"), "{err}");
    for name in ["add", "main", "input", "constant", "text", "Value"] {
        assert!(err.contains(&format!("expanded {name}:")), "{err}");
    }
    assert_eq!(actual, expected);
}

#[test]
fn zustc_proc_macro_worker_builds_host_dependencies() {
    let sc = Scratch::new("proc-macro-host-graph");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\ndescribe = { path = \"describe\" }\n[workspace]\n"),
        ("src/main.rs", "use describe::{Describe, Double};\n#[derive(Describe, Double)] struct Example;\nfn main() { println!(\"{} {}\", Example::value(), Example::double()); }\n"),
        ("describe/Cargo.toml", "[package]\nname = \"describe\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n[dependencies]\nalias = { package = \"host-helper\", path = \"../helper\" }\n"),
        ("describe/src/lib.rs", r#"
extern crate proc_macro;
use proc_macro::TokenStream;

mod output;
#[proc_macro_derive(Describe)]
pub fn derive_describe(input: TokenStream) -> TokenStream {
    assert!(input.to_string().contains("Example"));
    output::make(alias::number()).parse().unwrap()
}

#[proc_macro_derive(Double)]
pub fn derive_double(_: TokenStream) -> TokenStream {
    let n = alias::number() * 2;
    format!("impl Example {{ fn double() -> u32 {{ {n} }} }}").parse().unwrap()
}
"#),
        ("describe/src/output.rs", "pub fn make(n: u32) -> String { format!(\"impl Example {{ fn value() -> u32 {{ {n} }} }}\") }\n"),
        ("helper/Cargo.toml", "[package]\nname = \"host-helper\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nleaf = { path = \"../leaf\", features = [\"extra\"] }\n"),
        ("helper/src/lib.rs", "pub fn number() -> u32 { leaf::NUMBER + 2 }\n"),
        ("leaf/Cargo.toml", "[package]\nname = \"leaf\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[features]\nextra = []\n"),
        ("leaf/build.rs", "fn main() { println!(\"cargo:rustc-cfg=from_build_script\"); }\n"),
        ("leaf/src/lib.rs", "#[cfg(all(feature = \"extra\", from_build_script))]\npub const NUMBER: u32 = 40;\n"),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let (ok, want, err) = cargo(&["run", "-q", "--offline"], &manifest, &sc.0.join("cargo"));
    assert!(ok, "cargo run: {err}");
    let target = sc.0.join("zust");
    let args = ["run", "--build-script-compiler", "zustc", "--time"];
    let (ok, got, err) = zago_no_server(&args, &manifest, &target);
    assert!(ok && err.contains("built by zustc") && err.contains("expanded Describe") && err.contains("expanded Double"), "{err}");
    assert_eq!(got, want);
    sc.write(&[("leaf/src/lib.rs", "#[cfg(all(feature = \"extra\", from_build_script))]\npub const NUMBER: u32 = 41;\n")]);
    let (ok, got, err) = zago_no_server(&args, &manifest, &target);
    assert!(ok && err.contains("expanded Describe"), "{err}");
    assert_eq!(got, "43 86\n");
}

#[test]
fn zustc_proc_macro_worker_runs_syn_and_quote() {
    let sc = Scratch::new("proc-macro-worker-bridge");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nbridge = { path = \"macro\" }\n[workspace]\n"),
        ("src/main.rs", "#[derive(bridge::Bridge)] struct Example;\nfn main() { println!(\"{}\", Example::value42()); }\n"),
        ("macro/Cargo.toml", "[package]\nname = \"bridge\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n[dependencies]\nproc-macro2 = \"=1.0.107\"\nquote = \"=1.0.47\"\nsyn = \"=3.0.10\"\n"),
        ("macro/src/lib.rs", r#"
extern crate proc_macro;
use proc_macro::TokenStream;

#[proc_macro_derive(Bridge)]
pub fn derive_bridge(input: TokenStream) -> TokenStream {
    let input = proc_macro2::TokenStream::from(input);
    let input: syn::DeriveInput = syn::parse2(input).unwrap();
    let name = input.ident;
    let method = quote::format_ident!("{}{}", "value", 42u32);
    let value: proc_macro2::TokenStream = "42".parse().unwrap();
    assert_eq!(value.clone().into_iter().count(), 1);
    quote::quote!(impl #name { fn #method() -> u32 { Some(#value).unwrap() } }).into()
}

#[proc_macro]
pub fn forward(input: TokenStream) -> TokenStream {
    proc_macro2::TokenStream::from(input).into()
}

#[proc_macro]
pub fn reject(input: TokenStream) -> TokenStream {
    let input = proc_macro2::TokenStream::from(input);
    let span = input.into_iter().next().unwrap().span();
    quote::quote_spanned!(span=> compile_error! { "span probe" }).into()
}
"#),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let cargo_target = sc.0.join("cargo");
    let (ok, _, err) = cargo(&["fetch"], &manifest, &cargo_target);
    assert!(ok, "cargo fetch: {err}");
    let (ok, expected, err) = cargo(&["run", "-q", "--offline"], &manifest, &cargo_target);
    assert!(ok, "cargo run: {err}");
    let args = ["run", "--build-script-compiler", "zustc", "--time"];
    let target = sc.0.join("zust");
    let (ok, actual, err) = zago_no_server(&args, &manifest, &target);
    assert!(ok && err.contains("built by zustc") && err.contains("expanded Bridge"), "{err}");
    assert_eq!(actual, expected);

    for (name, input, message) in [
        ("forward", "missing", "cannot find value `missing`"),
        ("reject", "flag", "span probe"),
    ] {
        let source = format!("fn main() {{\n    let _value = bridge::{name}! {{\n        {input}\n    }};\n}}\n");
        sc.write(&[("src/main.rs", &source)]);
        let (ok, _, err) = cargo(&["check", "--offline", "--color", "never"], &manifest, &cargo_target);
        assert!(!ok && err.contains(message) && err.contains("--> src/main.rs:3:9"), "{err}");
        let (ok, _, err) = zago_no_server(&["check", "--proc-macro-compiler", "zustc"], &manifest, &target);
        assert!(!ok && err.contains(&format!("src/main.rs:3:9: {message}")), "{err}");
    }
}

#[test]
fn zustc_proc_macro_worker_runs_yoke_derive() {
    let sc = Scratch::new("proc-macro-worker-yoke");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nyoke = { version = \"=0.8.4\", features = [\"derive\"] }\n[workspace]\n"),
        ("src/main.rs", r#"
use yoke::Yokeable;

#[derive(Yokeable)]
struct Entry<'data> {
    label: &'data str,
}

fn main() {
    let entry = Entry { label: "yoke" };
    println!("{}", entry.transform().label);
}
"#),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let cargo_target = sc.0.join("cargo");
    let (ok, _, err) = cargo(&["fetch"], &manifest, &cargo_target);
    assert!(ok, "cargo fetch: {err}");
    let (ok, expected, err) = cargo(&["run", "-q", "--offline"], &manifest, &cargo_target);
    assert!(ok, "cargo run: {err}");
    assert_eq!(expected, "yoke\n");

    let args = ["run", "--build-script-compiler", "zustc", "--time"];
    let (ok, output, err) = zago_no_server(&args, &manifest, &sc.0.join("zust"));
    assert!(ok && err.contains("proc-macro worker yoke_derive built by zustc") && err.contains("expanded Yokeable"), "{err}");
    assert_eq!(output, expected);
}

#[test]
fn zustc_proc_macro_worker_runs_serde_derive() {
    let sc = Scratch::new("proc-macro-worker-serde-derive");
    copy_dir(&repo().join("cratebench/realworld/apps/derive"), &sc.0);
    // Parsing an empty literal returns Some((empty content, empty suffix)).
    // A null data pointer in the first Box<str> used to turn that into None.
    let main = sc.0.join("src/main.rs");
    let mut source = std::fs::read_to_string(&main).unwrap();
    source.push_str(r#"
#[derive(Serialize, Deserialize)]
pub struct ExplicitBounds {
    #[serde(bound = "")]
    pub value: u8,
}
"#);
    std::fs::write(main, source).unwrap();
    let manifest = sc.0.join("Cargo.toml");
    let (ok, _, err) = cargo(&["fetch", "--locked"], &manifest, &sc.0.join("cargo"));
    assert!(ok, "cargo fetch: {err}");
    let expected = std::fs::read_to_string(sc.0.join("expected.txt")).unwrap();
    let args = ["run", "--offline", "-j1", "--build-script-compiler", "zustc", "--time"];
    let (ok, actual, err) = zago_no_server(&args, &manifest, &sc.0.join("zust"));
    assert!(ok && err.contains("proc-macro worker serde_derive built by zustc"), "{err}");
    assert!(err.contains("expanded Serialize") && err.contains("expanded Deserialize"), "{err}");
    assert_eq!(actual, expected);
}

#[test]
fn zustc_proc_macro_worker_runs_pin_project() {
    let sc = Scratch::new("proc-macro-worker-pin-project");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\npin-project = \"=1.2.0\"\n[workspace]\n"),
        ("src/main.rs", r#"
use pin_project::pin_project;
use std::pin::Pin;

#[pin_project]
struct Payload {
    #[pin]
    inner: u32,
    label: u32,
}

fn main() {
    let mut payload = Payload { inner: 40, label: 6 };
    let fields = Pin::new(&mut payload).project();
    *fields.inner.get_mut() += 2;
    *fields.label += 1;
    println!("{} {}", payload.inner, payload.label);
}
"#),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let cargo_target = sc.0.join("cargo");
    let (ok, _, err) = cargo(&["fetch"], &manifest, &cargo_target);
    assert!(ok, "cargo fetch: {err}");
    let (ok, expected, err) = cargo(&["run", "-q", "--offline"], &manifest, &cargo_target);
    assert!(ok, "cargo run: {err}");
    assert_eq!(expected, "42 7\n");

    let args = ["run", "--offline", "-j1", "--build-script-compiler", "zustc", "--time"];
    let (ok, actual, err) = zago_no_server(&args, &manifest, &sc.0.join("zust"));
    assert!(ok && err.contains("proc-macro worker pin_project_internal built by zustc"), "{err}");
    assert!(err.contains("expanded pin_project") && err.contains("expanded __PinProjectInternalDerive"), "{err}");
    assert_eq!(actual, expected);
}

#[test]
fn futures_stream_map_returns_a_buffered_async_value() {
    let project = Scratch::new("futures-stream-map");
    project.write(&[
        ("Cargo.toml", r#"[package]
name = "futures-map-probe"
version = "0.1.0"
edition = "2024"
[dependencies]
futures = "=0.3.34"
[workspace]
"#),
        ("src/main.rs", r#"
use futures::stream::{self, StreamExt, TryStreamExt};

fn main() {
    let total = futures::executor::block_on(async {
        stream::iter(1..=8u32)
            .map(|i| async move { i * i })
            .buffered(3)
            .fold(0u32, |sum, square| async move { sum + square })
            .await
    });
    println!("{total}");

    // The eager map in poll_next borrows the projection only for the call.
    let mut mapped = stream::iter([Err::<u8, _>(std::io::Error::other("mapped"))])
        .map_err(|error| -> Box<dyn std::error::Error + Send + Sync> { Box::new(error) });
    let result = futures::executor::block_on(mapped.next()).unwrap();
    println!("{}", result.unwrap_err());
}
"#),
    ]);
    let manifest = project.0.join("Cargo.toml");
    std::fs::copy(repo().join("cratebench/survey/Cargo.lock"), project.0.join("Cargo.lock")).unwrap();
    let (ok, _, err) = cargo(&["fetch"], &manifest, &project.0.join("cargo"));
    assert!(ok, "cargo fetch: {err}");
    let (ok, actual, err) = zago(&["run", "--offline", "-j1"], &manifest, &project.0.join("zust"));
    assert!(ok, "{err}");
    assert_eq!(actual, "204\nmapped\n");
}

#[test]
fn zustc_proc_macro_worker_runs_futures_join() {
    let sc = Scratch::new("proc-macro-worker-futures-join");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nfutures = \"=0.3.34\"\n[workspace]\n"),
        ("src/main.rs", r#"
fn main() {
    futures::executor::block_on(async {
        let (first, second) = futures::join!(async { 7 }, async { 11 });
        println!("{first} {second}");
    });
}
"#),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let cargo_target = sc.0.join("cargo");
    let (ok, _, err) = cargo(&["fetch"], &manifest, &cargo_target);
    assert!(ok, "cargo fetch: {err}");
    let (ok, expected, err) = cargo(&["run", "-q", "--offline"], &manifest, &cargo_target);
    assert!(ok, "cargo run: {err}");
    assert_eq!(expected, "7 11\n");
    let args = ["run", "--offline", "-j1", "--time"];
    let (ok, actual, err) = zago_no_server(&args, &manifest, &sc.0.join("zust"));
    assert!(ok && err.contains("proc-macro worker futures_macro built by zustc") && err.contains("expanded join_internal"), "{err}");
    assert_eq!(actual, expected);
}

#[test]
fn tokio_select_uses_into_future_with_stream_ext_in_scope() {
    let project = Scratch::new("tokio-select-stream-ext");
    project.write(&[
        ("Cargo.toml", r#"[package]
name = "tokio-select-stream-ext"
version = "0.1.0"
edition = "2021"

[dependencies]
futures = "=0.3.34"
tokio = { version = "=1.54.1", features = ["macros", "sync"] }

[workspace]
"#),
        ("src/main.rs", r#"
use futures::stream::StreamExt;
use tokio::sync::{oneshot, watch};

async fn choose(rx: oneshot::Receiver<u32>, mut stop: watch::Receiver<bool>) -> u32 {
    tokio::select! {
        value = rx => value.unwrap(),
        _ = stop.changed() => 0,
    }
}

fn main() {
    futures::executor::block_on(async {
        let (send, recv) = oneshot::channel();
        let (stop, watch) = watch::channel(false);
        send.send(42).unwrap();
        println!("{}", choose(recv, watch).await);
        drop(stop);
        println!("{}", futures::stream::iter([1, 2, 3]).count().await);
    });
}
"#),
    ]);
    let manifest = project.0.join("Cargo.toml");
    std::fs::copy(repo().join("cratebench/survey/Cargo.lock"), project.0.join("Cargo.lock")).unwrap();
    let (ok, _, err) = cargo(&["fetch"], &manifest, &project.0.join("cargo"));
    assert!(ok, "cargo fetch: {err}");

    let (ok, output, err) = zago(&["run", "--offline", "-j1"], &manifest, &project.0.join("zust"));
    assert!(ok, "zago run: {err}");
    assert_eq!(output, "42\n3\n");
}

#[test]
fn zustc_proc_macro_worker_runs_half_zerocopy_derives() {
    let sc = Scratch::new("proc-macro-worker-half-zerocopy");
    sc.write(&[
        ("Cargo.toml", r#"[package]
name = "app"
version = "0.1.0"
edition = "2021"

[dependencies]
half = "=2.7.1"
zerocopy = "=0.8.63"

[workspace]
"#),
        ("src/main.rs", r#"
fn main() {
    let value = half::f16::from_f32(1.5).to_f32();
    println!("{value}");
}
"#),
    ]);

    let manifest = sc.0.join("Cargo.toml");
    let cargo_target = sc.0.join("cargo");
    let (ok, _, err) = cargo(&["fetch"], &manifest, &cargo_target);
    assert!(ok, "cargo fetch: {err}");
    let (ok, expected, err) = cargo(&["run", "-q", "--offline", "--locked"], &manifest, &cargo_target);
    assert!(ok, "cargo run: {err}");
    assert_eq!(expected, "1.5\n");

    let args = ["run", "--offline", "--locked", "-j1", "--time"];
    let (ok, actual, err) = zago_no_server(&args, &manifest, &sc.0.join("zust"));
    assert!(ok && err.contains("proc-macro worker zerocopy_derive built by zustc") && err.contains("expanded KnownLayout"), "{err}");
    assert!(!err.contains("retrying with proc-macro2's text bridge"), "{err}");
    assert_eq!(actual, expected);
}

#[test]
fn zustc_proc_macro_worker_runs_zerocopy_ref_from_bytes() {
    let sc = Scratch::new("proc-macro-worker-zerocopy-ref-from-bytes");
    sc.write(&[
        ("Cargo.toml", r#"[package]
name = "app"
version = "0.1.0"
edition = "2024"

[dependencies]
zerocopy = { version = "=0.8.66", features = ["derive"] }

[workspace]
"#),
        ("src/main.rs", r#"
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout, byteorder::{BE, U16}};

#[derive(FromBytes, Immutable, IntoBytes, KnownLayout)]
#[repr(transparent)]
struct Header(u16);

#[derive(FromBytes, Immutable, IntoBytes, KnownLayout)]
#[repr(C)]
struct NamedHeader {
    kind: [u8; 2],
    payload_length_bytes: u16,
}

#[repr(align(2))]
struct Aligned([u8; 4]);

fn main() {
    let word = U16::<BE>::new(258);
    assert!(word == 258);
    assert!(word != 257);

    let bytes = Aligned([7, 42, 11, 20]);
    let header = Header::ref_from_bytes(&bytes.0[..2]).unwrap();
    assert_eq!(&header.0 as *const u16 as *const u8, &bytes.0[0] as *const u8);
    assert!(Header::ref_from_bytes(&bytes.0[1..3]).is_err());
    assert!(Header::ref_from_bytes(&bytes.0[..1]).is_err());
    assert!(Header::ref_from_bytes(&bytes.0).is_err());
    let [first, second] = header.0.to_ne_bytes();
    let named = NamedHeader::ref_from_bytes(&bytes.0).unwrap();
    assert_eq!(named.kind, [first, second]);
    assert_eq!(named.payload_length_bytes.to_ne_bytes(), [11, 20]);
    assert_eq!(&named.kind[0] as *const u8, &bytes.0[0] as *const u8);
    println!("{first} {second}");
}
"#),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let cargo_target = sc.0.join("cargo");
    let (ok, _, err) = cargo(&["fetch"], &manifest, &cargo_target);
    assert!(ok, "cargo fetch: {err}");
    let (ok, expected, err) = cargo(&["run", "-q", "--offline", "--locked"], &manifest, &cargo_target);
    assert!(ok, "cargo run: {err}");
    assert_eq!(expected, "7 42\n");

    let args = ["run", "--offline", "--locked", "-j1", "--time"];
    let (ok, actual, err) = zago_no_server(&args, &manifest, &sc.0.join("zust"));
    assert!(ok && err.contains("proc-macro worker zerocopy_derive built by zustc") && err.contains("expanded FromBytes"), "{err}");
    assert!(!err.contains("retrying with proc-macro2's text bridge"), "{err}");
    assert_eq!(actual, expected);
}

#[test]
fn zustc_proc_macro_worker_runs_embassy_tasks() {
    let sc = Scratch::new("proc-macro-worker-embassy-task");
    sc.write(&[
        ("Cargo.toml", r#"[package]
name = "app"
version = "0.1.0"
edition = "2021"

[dependencies]
embassy-executor = { version = "=0.10.0", features = ["platform-std", "executor-thread"] }

[workspace]
"#),
        ("src/main.rs", r#"
#[embassy_executor::task(pool_size = 2)]
async fn task(value: u32) {
    println!("{value}");
}

#[embassy_executor::task]
async fn borrowed(message: &'static str) {
    println!("{message}");
}

fn main() {
    let first = task(1).expect("first task slot");
    let second = task(2).expect("second task slot");
    assert!(matches!(task(3), Err(embassy_executor::SpawnError::Busy)));
    core::mem::forget(first);
    core::mem::forget(second);
    core::mem::forget(borrowed("static task").expect("static borrow task slot"));
    println!("two task slots");
}
"#),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let cargo_target = sc.0.join("cargo");
    let (ok, _, err) = cargo(&["fetch"], &manifest, &cargo_target);
    assert!(ok, "cargo fetch: {err}");
    let (ok, expected, err) = cargo(&["run", "-q", "--offline", "--locked"], &manifest, &cargo_target);
    assert!(ok, "cargo run: {err}");
    assert_eq!(expected, "two task slots\n");

    let args = ["run", "--offline", "--locked", "-j1", "--time"];
    let (ok, actual, err) = zago_no_server(&args, &manifest, &sc.0.join("zust"));
    assert!(ok, "{err}");
    assert!(err.contains("proc-macro worker embassy_executor_macros built by zustc") && err.contains("expanded task"), "{err}");
    assert_eq!(actual, expected);
}

#[test]
fn zustc_proc_macro_worker_runs_thiserror() {
    let sc = Scratch::new("proc-macro-worker-thiserror");
    sc.write(&[("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nthiserror = \"=2.0.21\"\n[workspace]\n")]);
    let manifest = sc.0.join("Cargo.toml");
    let cargo_target = sc.0.join("cargo");
    let zust_target = sc.0.join("zust");
    let cases = [
        (r#"#[derive(Debug, thiserror::Error)]
#[error("unavailable")]
struct AppError;
fn main() { println!("{}", AppError); }
"#, "unavailable\n"),
        (r#"#[derive(Debug, thiserror::Error)]
#[error("invalid value {0}")]
struct AppError(u32);
fn main() { println!("{}", AppError(42)); }
"#, "invalid value 42\n"),
        (r#"#[derive(Debug, thiserror::Error)]
#[error("invalid value {value}")]
struct AppError { value: u32 }
fn main() { println!("{}", AppError { value: 42 }); }
"#, "invalid value 42\n"),
        (r#"#[derive(Debug, thiserror::Error)]
enum AppError {
    #[error("invalid value {0}")]
    Invalid(u32),
    #[error("unavailable")]
    Unavailable,
}
fn main() { println!("{} / {}", AppError::Invalid(42), AppError::Unavailable); }
"#, "invalid value 42 / unavailable\n"),
        (r#"#[derive(Debug, thiserror::Error)]
enum AppError {
    #[error("invalid value {value}")]
    Invalid { value: u32 },
    #[error("unavailable")]
    Unavailable,
}
fn main() { println!("{} / {}", AppError::Invalid { value: 42 }, AppError::Unavailable); }
"#, "invalid value 42 / unavailable\n"),
    ];
    let args = ["run", "--build-script-compiler", "zustc", "--time"];
    for (index, (source, expected)) in cases.into_iter().enumerate() {
        sc.write(&[("src/main.rs", source)]);
        if index == 0 {
            let (ok, _, err) = cargo(&["fetch"], &manifest, &cargo_target);
            assert!(ok, "cargo fetch: {err}");
        }
        let (ok, cargo_output, err) = cargo(&["run", "-q", "--offline"], &manifest, &cargo_target);
        assert!(ok, "cargo run: {err}");
        assert_eq!(cargo_output, expected);
        let (ok, actual, err) = zago_no_server(&args, &manifest, &zust_target);
        assert!(ok && err.contains("expanded Error"), "{err}");
        if index == 0 {
            assert!(err.contains("proc-macro worker thiserror_impl built by zustc"), "{err}");
        }
        assert_eq!(actual, cargo_output);
    }
}

#[test]
fn zustc_proc_macro_worker_runs_displaydoc() {
    let sc = Scratch::new("proc-macro-worker-displaydoc");
    sc.write(&[("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\ndisplaydoc = \"=0.2.7\"\n[workspace]\n")]);
    let manifest = sc.0.join("Cargo.toml");
    let cargo_target = sc.0.join("cargo");
    let zust_target = sc.0.join("zust");
    let cases = [
        ("ready", "Example;", "Example", "ready\n"),
        ("value {0}", "Example(u32);", "Example(42)", "value 42\n"),
    ];
    let args = ["run", "--build-script-compiler", "zustc", "--time"];
    for (i, (doc, item, expr, expected)) in cases.into_iter().enumerate() {
        let source = format!("#[derive(displaydoc::Display)]\n/// {doc}\nstruct {item}\nfn main() {{ println!(\"{{}}\", {expr}); }}\n");
        sc.write(&[("src/main.rs", &source)]);
        if i == 0 {
            let (ok, _, err) = cargo(&["fetch"], &manifest, &cargo_target);
            assert!(ok, "cargo fetch: {err}");
        }
        let (ok, cargo_output, err) = cargo(&["run", "-q", "--offline"], &manifest, &cargo_target);
        assert!(ok, "cargo run: {err}");
        assert_eq!(cargo_output, expected);
        let (ok, actual, err) = zago_no_server(&args, &manifest, &zust_target);
        assert!(ok && err.contains("started proc-macro worker for Display") && err.contains("expanded Display"), "{err}");
        if i == 0 {
            assert!(err.contains("proc-macro worker displaydoc built by zustc"), "{err}");
        }
        assert_eq!(actual, cargo_output);
    }
    sc.write(&[("src/main.rs", r#"
#[derive(displaydoc::Display)]
/// ready
struct Unit;
#[derive(displaydoc::Display)]
/// value {0}
struct Example(u32);
fn main() { println!("{} {}", Unit, Example(42)); }
"#)]);
    let (ok, expected, err) = cargo(&["run", "-q", "--offline"], &manifest, &cargo_target);
    assert!(ok, "{err}");
    let (ok, actual, err) = zago_no_server(&args, &manifest, &zust_target);
    assert!(ok, "{err}");
    assert_eq!(actual, expected);
    if zust_core::pm::server_path().is_some() {
        let (ok, actual, err) = zago(&["run", "--proc-macro-compiler", "rustc"], &manifest, &zust_target);
        assert!(ok, "{err}");
        assert_eq!(actual, expected);
    }
}

#[test]
fn native_proc_macro_diagnostics_follow_input_spans() {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return;
    }
    let sc = Scratch::new("proc-macro-diagnostic-spans");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\npm = { path = \"pm\" }\n[workspace]\n"),
        ("src/main.rs", "fn main() {}\n"),
        ("pm/Cargo.toml", "[package]\nname = \"pm\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n"),
        ("pm/src/lib.rs", r#"
extern crate proc_macro;
use proc_macro::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

fn error(span: Span) -> TokenStream {
    let mut bang = Punct::new('!', Spacing::Alone);
    bang.set_span(span);
    let mut msg = Literal::string("span probe");
    msg.set_span(span);
    let mut args = Group::new(Delimiter::Brace, TokenTree::from(msg).into());
    args.set_span(span);
    [TokenTree::from(Ident::new("compile_error", span)), bang.into(), args.into()].into_iter().collect()
}

#[proc_macro]
pub fn reject(input: TokenStream) -> TokenStream {
    error(input.into_iter().next().unwrap().span())
}

#[proc_macro_attribute]
pub fn bad_arg(args: TokenStream, _: TokenStream) -> TokenStream {
    error(args.into_iter().next().unwrap().span())
}

fn reject_item(item: TokenStream) -> TokenStream {
    for token in item {
        if let TokenTree::Ident(name) = token {
            if name.to_string() == "main" || name.to_string() == "Thing" {
                return error(name.span());
            }
        }
    }
    error(Span::call_site())
}

#[proc_macro_attribute]
pub fn bad_body(_: TokenStream, item: TokenStream) -> TokenStream { reject_item(item) }

#[proc_macro_derive(Reject)]
pub fn derive_bad(item: TokenStream) -> TokenStream { reject_item(item) }

#[proc_macro]
pub fn forward(input: TokenStream) -> TokenStream { input }

#[proc_macro_attribute]
pub fn forward_attr(_: TokenStream, item: TokenStream) -> TokenStream { item }

#[proc_macro_derive(Forward, attributes(forward))]
pub fn forward_derive(item: TokenStream) -> TokenStream {
    for token in item {
        if let TokenTree::Group(group) = token {
            if group.delimiter() == Delimiter::Bracket {
                let mut attr = group.stream().into_iter();
                if let Some(TokenTree::Ident(name)) = attr.next() {
                    if name.to_string() == "forward" {
                        if let Some(TokenTree::Group(args)) = attr.next() {
                            let name = Ident::new("reject", Span::call_site());
                            let bang = Punct::new('!', Spacing::Alone);
                            let args = Group::new(Delimiter::Brace, args.stream());
                            return [TokenTree::from(name), bang.into(), args.into()].into_iter().collect();
                        }
                    }
                }
            }
        }
    }
    TokenStream::new()
}
"#),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let cargo_target = sc.0.join("cargo");
    let zust_target = sc.0.join("zust");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &manifest, &cargo_target);
    assert!(ok, "{err}");
    for (source, position) in [
        ("fn main() {\n    pm::reject!(\n        α\n    );\n}\n", "3:9"),
        ("#[pm::bad_arg(\n    α\n)]\nfn main() {}\n", "2:5"),
        ("#[allow(dead_code)]\n#[pm::bad_body]\nfn main() {}\n", "3:4"),
        ("#[derive(pm::Reject)]\nstruct Thing;\nfn main() {}\n", "2:8"),
        ("fn main() {\n    pm::forward!{ pm::reject!{\n        α\n    }}\n}\n", "3:9"),
        ("#[pm::forward_attr]\nfn main() {\n    pm::reject!{\n        α\n    }\n}\n", "4:9"),
        ("#[pm::forward_attr]\nfn main() {\n    pm::forward!{ pm::reject!{\n        α\n    }}\n}\n", "4:9"),
        ("use pm::reject;\n#[derive(pm::Forward)]\n#[forward(\n    α\n)]\nstruct Thing;\nfn main() {}\n", "4:5"),
    ] {
        sc.write(&[("src/main.rs", source)]);
        let (ok, _, err) = cargo(&["check", "--offline", "--color", "never"], &manifest, &cargo_target);
        assert!(!ok && err.contains("error: span probe") && err.contains(&format!("src/main.rs:{position}")), "{err}");
        let (ok, _, err) = zago_no_server(&["check", "--proc-macro-compiler", "zustc"], &manifest, &zust_target);
        assert!(!ok && err.contains(&format!("src/main.rs:{position}: span probe")), "{err}");
    }

    // A cached function-like call retains input-relative offsets. Move it
    // by editing an earlier invocation and check the new diagnostic line.
    for (input, position) in [("1", "4:9"), ("2\n", "5:9")] {
        let source = format!("fn main() {{\n    let _a = pm::forward!{{{input}}};\n    let _b = pm::forward!{{\n        missing\n    }};\n}}\n");
        sc.write(&[("src/main.rs", &source)]);
        let (ok, _, err) = zago_no_server(&["check", "--time", "--proc-macro-compiler", "zustc"], &manifest, &zust_target);
        assert!(!ok && err.contains(&format!("src/main.rs:{position}: cannot find value `missing`")), "{err}");
        assert_eq!(err.matches("expanded forward:").count(), if input == "1" { 2 } else { 1 }, "{err}");
    }

    let unresolved = "cannot find value `missing`";
    for (source, file, position, message) in [
        ("fn main() {\n    let _value = pm::forward!{\n        missing\n    };\n}\n", "src/main.rs", "3:9", unresolved),
        ("#[pm::forward_attr]\nfn main() {\n    let _value = pm::forward!{\n        missing\n    };\n}\n", "src/main.rs", "4:9", unresolved),
        ("macro_rules! id { ($x:ident) => { $x }; }\n#[pm::forward_attr]\nfn main() {\n    let _value = id!(\n        missing\n    );\n}\n", "src/main.rs", "5:9", unresolved),
        ("mod reported;\nfn main() {}\n", "src/reported.rs", "3:9", unresolved),
        ("#[pm::forward_attr]\nfn main() {\n    let _value: bool = 42;\n}\n", "src/main.rs", "3:24", "mismatched types"),
    ] {
        sc.write(&[
            ("src/main.rs", source),
            ("src/reported.rs", "pub fn report() {\n    let _value = pm::forward!{\n        missing\n    };\n}\n"),
        ]);
        let (ok, _, err) = cargo(&["check", "--offline", "--color", "never"], &manifest, &cargo_target);
        assert!(!ok && err.contains(message) && err.contains(&format!("--> {file}:{position}")), "{err}");
        for _ in 0..2 {
            let (ok, _, err) = zago_no_server(&["check", "--proc-macro-compiler", "zustc"], &manifest, &zust_target);
            assert!(!ok && err.contains(&format!("{file}:{position}: {message}")), "{err}");
        }
    }
}

#[test]
fn auto_proc_macro_reuses_a_failed_build_until_the_input_changes() {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) || zust_core::pm::server_path().is_none() {
        return;
    }
    let sc = Scratch::new("worker-failure-cache");
    let source = r#"extern crate proc_macro;
#[proc_macro]
pub fn answer(_: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let _: u32 = "bad";
    "42".parse().unwrap()
}
"#;
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\npm = { path = \"pm\" }\n[workspace]\n"),
        ("pm/Cargo.toml", "[package]\nname = \"pm\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[lib]\nproc-macro = true\n"),
        ("pm/src/lib.rs", source),
        ("src/main.rs", "fn main() { println!(\"{}\", pm::answer!()); }\n"),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let target = sc.0.join("zust");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &manifest, &target);
    assert!(ok, "{err}");
    let check = || run(Command::new(ZAGO).args(["check", "--time", "--manifest-path"]).arg(&manifest)
        .env("CARGO_TARGET_DIR", &target).env_remove("ZUST_STORE"));
    let (ok, _, err) = check();
    assert!(!ok && err.contains("falling back to rustc") && !err.contains("cached worker failure"), "{err}");
    let (ok, _, err) = check();
    assert!(!ok && err.contains("cached worker failure") && err.contains("mismatched types"), "{err}");
    sc.write(&[("pm/src/lib.rs", &source.replace("\"bad\"", "42"))]);
    let (ok, _, err) = check();
    assert!(ok && err.contains("worker pm built by zustc") && !err.contains("falling back"), "{err}");
}

#[test]
fn auto_proc_macro_falls_back_after_worker_exits() {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) || zust_core::pm::server_path().is_none() {
        return;
    }
    let sc = Scratch::new("proc-macro-worker-runtime-fallback");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nfallback_probe = { path = \"pm\" }\n[workspace]\n"),
        ("pm/Cargo.toml", "[package]\nname = \"fallback_probe\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n"),
        ("pm/src/lib.rs", r#"
extern crate proc_macro;
use proc_macro::TokenStream;

#[proc_macro]
pub fn answer(_: TokenStream) -> TokenStream {
    let executable = std::env::current_exe().unwrap();
    if executable.to_str().unwrap().ends_with("/worker") {
        std::process::exit(78);
    }
    "42u32".parse().unwrap()
}

#[proc_macro]
pub fn reject(_: TokenStream) -> TokenStream {
    "compile_error!(\"probe rejects this input\");".parse().unwrap()
}

#[proc_macro]
pub fn abort(_: TokenStream) -> TokenStream {
    panic!("probe deliberately panicked");
}
"#),
        ("src/main.rs", "fn main() { println!(\"{} {}\", fallback_probe::answer!(), fallback_probe::answer!()); }\n"),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let target = sc.0.join("zust");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &manifest, &sc.0.join("cargo"));
    assert!(ok, "{err}");
    let run = |args: &[&str]| run(Command::new(ZAGO).args(args).arg("--manifest-path").arg(&manifest)
        .env("CARGO_TARGET_DIR", &target).env_remove("ZUST_STORE"));
    let (ok, _, err) = run(&["run", "--proc-macro-compiler", "zustc"]);
    assert!(!ok && err.contains("proc-macro worker") && err.contains("for `answer`") && !err.contains("falling back"), "{err}");
    let (ok, out, err) = run(&["run", "--time"]);
    assert!(ok, "{err}");
    assert_eq!(out, "42 42\n");
    assert_eq!(err.matches("falling back to rustc").count(), 1, "{err}");
    let (ok, _, err) = run(&["run", "--proc-macro-compiler", "zustc"]);
    assert!(!ok && err.contains("for `answer`") && !err.contains("falling back"), "{err}");

    sc.write(&[("src/main.rs", "fn main() { fallback_probe::reject!(); }\n")]);
    let (ok, _, err) = run(&["run", "--time"]);
    assert!(!ok && err.contains("probe rejects this input") && !err.contains("falling back"), "{err}");

    sc.write(&[("src/main.rs", "fn main() { fallback_probe::abort!(); }\n")]);
    let (ok, _, err) = run(&["run", "--time"]);
    assert!(!ok && err.contains("the proc macro `abort` panicked") && !err.contains("falling back"), "{err}");
}

#[test]
fn zustc_proc_macro_worker_keeps_large_replies_separate() {
    let sc = Scratch::new("proc-macro-worker-bulk");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nlarge = { path = \"macro\" }\n\n[workspace]\n"),
        ("src/main.rs", r#"
fn main() {
    let first = large::bytes!(a);
    let second = large::bytes!(b);
    println!("{} {} {}", first.len(), second.len(), first != second);
}
"#),
        ("macro/Cargo.toml", "[package]\nname = \"large\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n"),
        ("macro/src/lib.rs", r#"
extern crate proc_macro;
use proc_macro::{Literal, TokenStream, TokenTree};
#[proc_macro]
pub fn bytes(input: TokenStream) -> TokenStream {
    println!("building a large reply");
    let text = input.to_string().repeat(131072);
    TokenStream::from(TokenTree::Literal(Literal::string(&text)))
}
"#),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let (ok, actual, err) = zago_no_server(&["run", "--time"], &manifest, &sc.0.join("zust"));
    assert!(ok && err.matches("expanded bytes:").count() == 2, "{err}");
    assert_eq!(actual, "131072 131072 true\n");
}

#[test]
fn zustc_proc_macro_worker_returns_empty_streams() {
    let sc = Scratch::new("proc-macro-worker-empty");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nnoop = { path = \"macro\" }\n[workspace]\n"),
        ("src/main.rs", "#[derive(noop::Empty, noop::EmptyGroup)]\nstruct Example {}\nfn main() { let _ = Example {}; println!(\"42\"); }\n"),
        ("macro/Cargo.toml", "[package]\nname = \"noop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n"),
        ("macro/src/lib.rs", r#"
extern crate proc_macro;
use proc_macro::{TokenStream, TokenTree};

#[proc_macro_derive(Empty)]
pub fn empty(_: TokenStream) -> TokenStream {
    TokenStream::new()
}

#[proc_macro_derive(EmptyGroup)]
pub fn empty_group(input: TokenStream) -> TokenStream {
    for tree in input {
        if let TokenTree::Group(group) = tree {
            return group.stream();
        }
    }
    panic!("expected an empty struct body")
}
"#),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let (ok, expected, err) = cargo(&["run", "-q", "--offline"], &manifest, &sc.0.join("cargo"));
    assert!(ok, "cargo run: {err}");
    let (ok, actual, err) = zago_no_server(&["run", "--time"], &manifest, &sc.0.join("zust"));
    assert!(ok && err.contains("expanded Empty:") && err.contains("expanded EmptyGroup:"), "{err}");
    assert_eq!(actual, expected);
}

/// A proc macro's call that a `macro_rules!` writes, `pm::make!($t)` beside a `macro_rules! make`, takes the type's
/// tokens, not the marker that passes a fragment on to a `macro_rules!` call as one token tree. So does an attribute's
/// or a derive's item with such a call in it
#[test]
fn proc_macro_takes_a_forwarded_type_as_its_tokens() {
    let sc = Scratch::new("proc-macro-forwarded-type");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\npm = { path = \"pm\" }\n[workspace]\n"),
        ("src/main.rs", concat!(
            "macro_rules! make { ($t:ty) => { \"rules\" }; }\nmacro_rules! outer { ($t:ty) => { pm::make!($t) }; }\n",
            // (an attribute's and a derive's item, with a call another macro passed a type to)
            "macro_rules! size { ($t:ty) => { core::mem::size_of::<$t>() }; }\n",
            "macro_rules! item { ($t:ty) => { #[pm::seen] fn shown() -> usize { size!($t) } #[derive(pm::Seen)] struct S([u8; size!($t)]); }; }\n",
            "item!(Vec<u8>);\n",
            "fn main() { println!(\"{} {} {}\", outer!(Vec<u8>), outer!(u8), make!(u8)); let _ = S([0; 24]).0; println!(\"{} {} | {}\", shown(), seen(), derived()); }\n",
        )),
        ("pm/Cargo.toml", "[package]\nname = \"pm\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[lib]\nproc-macro = true\n"),
        ("pm/src/lib.rs", r#"
extern crate proc_macro;
use proc_macro::TokenStream;

#[proc_macro]
pub fn make(input: TokenStream) -> TokenStream {
    let text: String = input.to_string().chars().filter(|c| !c.is_whitespace()).collect();
    format!("{text:?}").parse().unwrap()
}

#[proc_macro_attribute]
pub fn seen(_: TokenStream, item: TokenStream) -> TokenStream {
    let text: String = item.to_string().chars().filter(|c| !c.is_whitespace()).collect();
    format!("{item} fn seen() -> &'static str {{ {text:?} }}").parse().unwrap()
}

#[proc_macro_derive(Seen)]
pub fn derive_seen(item: TokenStream) -> TokenStream {
    let text: String = item.to_string().chars().filter(|c| !c.is_whitespace()).collect();
    format!("fn derived() -> &'static str {{ {text:?} }}").parse().unwrap()
}
"#),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let (ok, expected, err) = cargo(&["run", "-q", "--offline"], &manifest, &sc.0.join("cargo"));
    assert!(ok, "cargo run: {err}");
    assert_eq!(expected, "Vec<u8> u8 rules\n24 fnshown()->usize{size!(Vec<u8>)} | structS([u8;size!(Vec<u8>)]);\n");
    let (ok, actual, err) = zago_no_server(&["run"], &manifest, &sc.0.join("zust"));
    assert!(ok, "{err}");
    assert_eq!(actual, expected);
}

#[test]
fn proc_macro_group_of_the_marker_name_is_kept_where_no_marker_was_written() {
    let sc = Scratch::new("proc-macro-marker-name");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\npm = { path = \"pm\" }\n[workspace]\n"),
        ("src/main.rs", "macro_rules! id { ($x:tt) => { $x }; }\nfn main() { println!(\"{}\", pm::named!()); }\n"),
        ("pm/Cargo.toml", "[package]\nname = \"pm\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[lib]\nproc-macro = true\n"),
        ("pm/src/lib.rs", "extern crate proc_macro;\nuse proc_macro::TokenStream;\n\n#[proc_macro]\npub fn named(_: TokenStream) -> TokenStream {\n    \"{ let __zust_fragment = 40; id!((__zust_fragment + 2)) }\".parse().unwrap()\n}\n"),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let (ok, expected, err) = cargo(&["run", "-q", "--offline"], &manifest, &sc.0.join("cargo"));
    assert!(ok, "cargo run: {err}");
    assert_eq!(expected, "42\n");
    let (ok, actual, err) = zago_no_server(&["run"], &manifest, &sc.0.join("zust"));
    assert!(ok, "{err}");
    assert_eq!(actual, expected);
}

/// Generated exports retain the invisible token group around a forwarded type.
/// A dependent can still forward its own types in the same expansion.
#[test]
fn generated_exported_macro_passes_its_type_on_in_a_dependent() {
    let sc = Scratch::new("generated-export-forwarded-type");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\ndep = { path = \"dep\" }\n[workspace]\n"),
        ("src/main.rs", "macro_rules! one { ($t:ty) => { 1 }; }\nmacro_rules! two { ($t:ty) => { one!($t) }; }\nfn main() { println!(\"{} {}\", dep::gen!(), two!(&u8)); }\n"),
        ("dep/Cargo.toml", "[package]\nname = \"dep\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("dep/src/lib.rs", "#[macro_export]\nmacro_rules! size { ($t:tt) => { core::mem::size_of::<$t>() }; }\nmacro_rules! def { ($t:ty) => { #[macro_export] macro_rules! gen { () => { $crate::size!($t) }; } }; }\ndef!(Vec<u8>);\n"),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let (ok, expected, err) = cargo(&["run", "-q", "--offline"], &manifest, &sc.0.join("cargo"));
    assert!(ok, "cargo run: {err}");
    assert_eq!(expected, "24 1\n");
    let (ok, actual, err) = zago_no_server(&["run"], &manifest, &sc.0.join("zust"));
    assert!(ok, "{err}");
    assert_eq!(actual, expected);
}

#[test]
fn a_dependency_keeps_a_callable_unit_variant_imported_by_glob() {
    let sc = Scratch::new("callable-unit-variant");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\ndep = { path = \"dep\" }\n[workspace]\n"),
        ("src/main.rs", "fn main() { dep::run(&vec![1u32, 2]); }"),
        ("dep/Cargo.toml", "[package]\nname = \"dep\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("dep/src/lib.rs", r#"
mod warn {
    pub trait Warning { const ID: u32; }
    #[allow(non_camel_case_types)]
    pub struct hoisted {}
    impl Warning for hoisted { const ID: u32 = 7; }
    mod inner {
        use super::*;
        pub(crate) enum Callable<T: 'static> {
            #[allow(non_camel_case_types)]
            hoisted,
            Marker(std::marker::PhantomData<T>),
        }
        impl<T: 'static> Callable<T> {
            fn call(arg: &Vec<T>) {
                fn hoisted<T>(v: &Vec<T>) { println!("{}", v.len()); }
                if <hoisted as Warning>::ID == 7 { hoisted(arg); }
            }
        }
        impl<T: 'static> std::ops::Deref for Callable<T> {
            type Target = fn(&Vec<T>);
            fn deref(&self) -> &Self::Target { &(Self::call as fn(&Vec<T>)) }
        }
    }
    pub use inner::Callable::*;
}
pub fn run<T: 'static>(v: &Vec<T>) { crate::warn::hoisted(v); }
"#),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let (ok, expected, err) = cargo(&["run", "-q", "--offline"], &manifest, &sc.0.join("cargo"));
    assert!(ok, "{err}");
    assert_eq!(expected, "2\n");
    let (ok, actual, err) = zago_no_server(&["run", "--offline"], &manifest, &sc.0.join("zust"));
    assert!(ok, "{err}");
    assert_eq!(actual, expected);
}

#[cfg(unix)]
#[test]
fn rustc_build_dependency_uses_workspace_profile_and_reports_exit_status() {
    use std::os::unix::fs::PermissionsExt;

    let sc = Scratch::new("host-profile");
    let workspace = |level| format!(r#"[workspace]
members = ["app", "gen"]
resolver = "2"
[profile.dev.package.gen]
opt-level = {level}
[profile.release.package.gen]
opt-level = "s"
"#);
    sc.write(&[
        ("Cargo.toml", &workspace(3)),
        ("app/Cargo.toml", "[package]\nname='app'\nversion='0.1.0'\nedition='2021'\n[build-dependencies]\ngen={path='../gen'}\n"),
        ("app/build.rs", r#"fn main() { println!("cargo:rustc-env=VALUE={}", gen::value()); }"#),
        ("app/src/main.rs", r#"fn main() { println!("{}", env!("VALUE")); }"#),
        ("gen/Cargo.toml", "[package]\nname='gen'\nversion='0.1.0'\nedition='2021'\n"),
        ("gen/src/lib.rs", "pub fn value() -> i32 { 7 }"),
        ("wrapper.sh", r#"#!/bin/sh
if [ "$3" = gen ]; then
    if [ "$KILL_GEN" = 1 ]; then kill -9 $$; fi
    for arg in "$@"; do
        case "$arg" in opt-level=*) echo "$arg" >> "$LOG";; esac
    done
fi
exec "$@"
"#),
    ]);
    let manifest = sc.0.join("app/Cargo.toml");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &manifest, &sc.0.join("cargo-target"));
    assert!(ok, "{err}");
    let wrapper = sc.0.join("wrapper.sh");
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let log = sc.0.join("calls");
    let build = |release: bool, kill: bool| {
        let mut cmd = Command::new(ZAGO);
        cmd.args(["build", "--build-script-compiler", "rustc", "--manifest-path"]).arg(&manifest)
            .env("CARGO_TARGET_DIR", sc.0.join(if kill { "cold" } else { "target" }))
            .env("RUSTC_WRAPPER", &wrapper).env_remove("RUSTC_WORKSPACE_WRAPPER")
            .env("KILL_GEN", if kill { "1" } else { "0" }).env("LOG", &log);
        if release { cmd.arg("--release"); }
        run(&mut cmd)
    };
    for release in [false, false, true] {
        let (ok, _, err) = build(release, false);
        assert!(ok, "{err}");
    }
    sc.write(&[("Cargo.toml", &workspace(2))]);
    let (ok, _, err) = build(false, false);
    assert!(ok, "{err}");
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "opt-level=3\nopt-level=s\nopt-level=2\n");
    let (ok, _, err) = build(false, true);
    assert!(!ok && err.contains("gen v0.1.0") && err.contains("signal: 9"), "{err}");
}

/// rustc's host libraries are named by what they are built from: a proc macro whose dependency has a build script
/// that writes to OUT_DIR, built into two target directories, gets the same names (and so the same rustc commands,
/// which a cache in front of rustc can serve)
#[test]
fn host_library_names_do_not_depend_on_the_target_directory() {
    let sc = Scratch::new("host-lib-names");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"hlapp\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nhlpm = { path = \"hlpm\" }\n\n[workspace]\n"),
        ("src/main.rs", "fn main() {\n    println!(\"{}\", hlpm::answer!());\n}\n"),
        ("hlpm/Cargo.toml", "[package]\nname = \"hlpm\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\nproc-macro = true\n\n[dependencies]\nhldep = { path = \"../hldep\" }\n"),
        ("hlpm/src/lib.rs", "use proc_macro::TokenStream;\n\n#[proc_macro]\npub fn answer(_: TokenStream) -> TokenStream {\n    hldep::VALUE.to_string().parse().unwrap()\n}\n"),
        ("hldep/Cargo.toml", "[package]\nname = \"hldep\"\nversion = \"0.1.0\"\nedition = \"2021\"\nbuild = \"build.rs\"\n"),
        ("hldep/build.rs", "fn main() {\n    let out = std::env::var(\"OUT_DIR\").unwrap();\n    std::fs::write(format!(\"{out}/value.rs\"), \"pub const VALUE: u32 = 42;\").unwrap();\n}\n"),
        ("hldep/src/lib.rs", "include!(concat!(env!(\"OUT_DIR\"), \"/value.rs\"));\n"),
    ]);
    let m = sc.0.join("Cargo.toml");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &m, &sc.0.join("cargo-target"));
    assert!(ok, "cargo generate-lockfile: {err}");
    let names = |t: &Path| -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(t.join("zust/debug/build/deps"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".rlib") || n.ends_with(".so"))
            .collect();
        v.sort();
        v
    };
    // (the second through a `RUSTC_WRAPPER`, as cargo runs it: `wrapper rustc args`. The build script is zustc's)
    let log = sc.0.join("wrapper.log");
    let wrapper = sc.0.join("wrapper.sh");
    std::fs::write(&wrapper, format!("#!/bin/sh\necho \"$2 $3\" >> '{}'\nexec \"$@\"\n", log.display())).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut seen = vec![];
    for t in ["t1", "t2"] {
        let td = sc.0.join(t);
        let mut cmd = Command::new(ZAGO);
        // (no wrapper the environment has: CI's kache, which passes rustc flags of its own, for the first)
        cmd.args(["run", "--proc-macro-compiler", "rustc"]).arg("--manifest-path").arg(&m)
            .env("CARGO_TARGET_DIR", &td).env_remove("RUSTC_WRAPPER").env_remove("RUSTC_WORKSPACE_WRAPPER");
        if t == "t2" {
            cmd.env("RUSTC_WRAPPER", &wrapper);
        }
        let (ok, out, err) = run(&mut cmd);
        assert!(ok, "zago run: {err}");
        assert_eq!(out, "42\n");
        seen.push(names(&td));
    }
    assert_eq!(seen[0].len(), 2, "{:?}", seen[0]);
    assert_eq!(seen[0], seen[1]);
    // (and the same files: the path of the OUT_DIR file hldep includes is the target directory's, remapped)
    for n in &seen[0] {
        let f = |t: &str| std::fs::read(sc.0.join(t).join("zust/debug/build/deps").join(n)).unwrap();
        assert!(f("t1") == f("t2"), "{n} differs");
    }
    let mut calls: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
    calls.sort();
    assert_eq!(calls, ["--crate-name hldep", "--crate-name hlpm"]);
}

/// The store shared by projects (`ZUST_STORE`): a registry crate one project built (thiserror, whose build script
/// writes the code it includes to OUT_DIR, and whose proc macro rustc builds) comes from the store in another
/// project, which prints the same; the project's own crates are compiled
#[test]
fn registry_crates_come_from_the_store_in_another_project() {
    let sc = Scratch::new("store");
    let store = sc.0.join("store");
    let m0 = fixture("thiserror/Cargo.toml");
    let (ok, _, err) = cargo(&["fetch", "--locked"], &m0, &tdir("thiserror"));
    assert!(ok, "cargo fetch: {err}");
    let mut outs = vec![];
    for p in ["a", "b"] {
        copy_dir(&fixture("thiserror"), &sc.0.join(p));
        let m = sc.0.join(p).join("Cargo.toml");
        let (ok, out, err) = run(Command::new(ZAGO).args(["run", "--time", "--manifest-path"]).arg(&m).env("CARGO_TARGET_DIR", sc.0.join(p).join("target")).env("ZUST_STORE", &store));
        assert!(ok, "zago run ({p}): {err}");
        let from_store: Vec<&str> = err.lines().filter(|l| l.ends_with("from the store")).filter_map(|l| l.split_whitespace().next()).collect();
        assert_eq!(from_store, if p == "a" { vec![] } else { vec!["thiserror"] }, "{p}:\n{err}");
        // (and rustc's host libraries: the proc macro and its dependencies)
        let mut host: Vec<&str> = err.lines().filter(|l| l.ends_with("from the store (rustc)")).filter_map(|l| l.split_whitespace().next()).collect();
        host.sort();
        assert_eq!(host, if p == "a" { vec![] } else { vec!["proc_macro2", "quote", "syn", "thiserror_impl", "unicode_ident"] }, "{p}:\n{err}");
        outs.push(out);
    }
    assert_eq!(outs[0], outs[1]);
    let (ok, out, err) = run(Command::new(ZAGO).args(["store", "stats"]).env("ZUST_STORE", &store));
    assert!(ok, "{err}");
    // (thiserror's object, and rustc's five host libraries)
    assert!(out.contains(": 6 entries"), "{out}");
}

#[test]
fn native_proc_macro_worker_is_shared_between_targets() {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return;
    }
    let sc = Scratch::new("proc-macro-store");
    copy_dir(&fixture("thiserror"), &sc.0);
    let manifest = sc.0.join("Cargo.toml");
    let store = sc.0.join("store");
    let cargo_target = tdir("thiserror");
    let (ok, _, err) = cargo(&["fetch", "--locked"], &manifest, &cargo_target);
    assert!(ok, "cargo fetch: {err}");
    let (ok, expected, err) = cargo(&["run", "-q", "--offline", "--locked"], &manifest, &cargo_target);
    assert!(ok, "cargo run: {err}");
    let build = |target: &str, options: &[&str]| {
        let mut command = Command::new(ZAGO);
        command.args(["run", "--time", "--offline", "--locked", "--proc-macro-compiler", "zustc", "--manifest-path"])
            .arg(&manifest).args(options)
            .env("CARGO_TARGET_DIR", sc.0.join(target))
            .env("ZUSTC_PROC_MACRO_SRV", "")
            .env("ZUST_STORE", &store);
        let (ok, actual, err) = run(&mut command);
        assert!(ok, "{target}: {err}");
        assert_eq!(actual, expected);
        err
    };
    let cold = build("cold", &[]);
    assert!(cold.contains("proc-macro worker thiserror_impl built by zustc"), "{cold}");
    let restored = build("restored", &[]);
    assert!(restored.contains("proc-macro worker thiserror_impl from the store"), "{restored}");
    assert!(!restored.contains("proc-macro worker thiserror_impl built by zustc"), "{restored}");
    let unchanged = build("restored", &[]);
    assert!(unchanged.contains("proc-macro worker thiserror_impl reused"), "{unchanged}");
    let uncached = build("uncached", &["--no-cache"]);
    assert!(uncached.contains("proc-macro worker thiserror_impl built by zustc"), "{uncached}");
}

#[test]
fn native_proc_macro_store_checks_inputs_and_keeps_out_dir_local() {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return;
    }
    let sc = Scratch::new("proc-macro-store-inputs");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\npm = { path = \"pm\" }\n[workspace]\n"),
        ("src/main.rs", "fn main() { println!(\"{}\", pm::answer!()); }\n"),
        ("pm/Cargo.toml", "[package]\nname = \"pm\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n"),
        ("pm/build.rs", "fn main() {}\n"),
        ("message.txt", "old"),
        ("pm/src/lib.rs", r#"
extern crate proc_macro;
use proc_macro::TokenStream;
#[proc_macro]
pub fn answer(_: TokenStream) -> TokenStream {
    format!("{:?}", include_str!("../../message.txt")).parse().unwrap()
}
"#),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &manifest, &tdir("proc-macro-store-inputs"));
    assert!(ok, "{err}");
    let build = |target: &str, from_store: bool| {
        let (ok, out, err) = run(Command::new(ZAGO).args(["run", "--time", "--offline", "--locked", "--proc-macro-compiler", "zustc", "--manifest-path"])
            .arg(&manifest).env("CARGO_TARGET_DIR", sc.0.join(target)).env("ZUST_STORE", sc.0.join("store"))
            .env("ZUSTC_PROC_MACRO_SRV", ""));
        assert!(ok, "{target}: {err}");
        assert_eq!(err.contains("proc-macro worker pm from the store"), from_store, "{target}: {err}");
        if !from_store {
            assert!(err.contains("proc-macro worker pm built by zustc"), "{target}: {err}");
        }
        out
    };

    assert_eq!(build("a", false), "old\n");
    assert_eq!(build("b", true), "old\n");
    let message = sc.0.join("message.txt");
    let original_time = std::fs::metadata(&message).unwrap().modified().unwrap();
    std::fs::write(&message, "new").unwrap();
    std::fs::File::options().write(true).open(&message).unwrap().set_modified(original_time).unwrap();
    assert_eq!(build("c", false), "new\n");
    assert_eq!(build("d", true), "new\n");

    sc.write(&[("pm/src/lib.rs", r#"
extern crate proc_macro;
use proc_macro::TokenStream;
macro_rules! build_out { ($name:literal) => { env!($name) }; }
#[proc_macro]
pub fn answer(_: TokenStream) -> TokenStream {
    format!("{:?}", build_out!("OUT_DIR")).parse().unwrap()
}
"#)]);
    for target in ["path-a", "path-b"] {
        let out = build(target, false);
        let prefix = sc.0.join(target).join("zust/debug/build");
        assert!(out.starts_with(prefix.to_str().unwrap()) && out.ends_with("/out\n"), "{out}");
    }
}

/// proc_macro outside a procedural macro: a crate that is no proc-macro crate and writes `extern crate proc_macro;`
/// (proc-macro2 does) gets zago's `proc_macro`, whose `is_available()` is false as rustc's is there, and whose types it
/// can name
#[test]
fn proc_macro_outside_a_proc_macro_like_cargo() {
    let m = fixture("proc-macro-api/Cargo.toml");
    let (ok, out, err) = zago(&["run"], &m, &tdir("proc-macro-api"));
    assert!(ok, "zago run: {err}");
    let (cok, cout, cerr) = cargo(&["run", "-q"], &m, &tdir("proc-macro-api-cargo"));
    assert!(cok, "cargo run: {cerr}");
    assert_eq!(out, cout);
    assert_eq!(out, "false\ntrue\n");
}

/// `zago test` of crates that write `extern crate proc_macro;`, as `cargo test`: a lib's unit tests (an empty
/// TokenStream, which needs no server), and an integration test that is the only crate of its package to write it
#[test]
fn proc_macro_in_test_crates_like_cargo() {
    for (name, n) in [("proc-macro-api", 2), ("proc-macro-api-it", 1)] {
        let m = fixture(&format!("{name}/Cargo.toml"));
        let (ok, out, err) = cargo(&["test", "--offline"], &m, &tdir(&format!("{name}-test-cargo")));
        assert!(ok, "cargo test: {err}");
        let want = cargo_outcomes(&out);
        assert_eq!(want.len(), n, "{want:?}");
        let (ok, _, err) = zago(&["test"], &m, &tdir(&format!("{name}-test")));
        assert!(ok, "zago test: {err}");
        assert_eq!(zago_outcomes(&err), want, "\n{err}");
    }
}

/// The x86-64 dev backend can call and return from a SIMD function
/// through ordinary scalar code, on a fresh build and an incremental one.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_dev_scalar_calls_simd() {
    let project = Scratch::new("scalar-calls-simd");
    let src = r#"
use std::arch::wasm32::*;
fn scalar(x: i32) -> i32 { x + 1 }
fn lane(x: i32) -> i32 {
    let v = i32x4_add(i32x4(1, 2, 3, 4), i32x4_splat(scalar(x)));
    i32x4_extract_lane::<2>(v)
}
fn main() { println!("{}", lane(38)); }
"#;
    project.write(&[("Cargo.toml", "[workspace]\n[package]\nname = \"mixed\"\nversion = \"0.1.0\"\nedition = \"2021\"\n")]);
    for (source, want) in [(src.to_owned(), "42"), (src.replace("x + 1", "x + 2"), "43")] {
        project.write(&[("src/main.rs", &source)]);
        let (ok, out, err) = zago(&["run", "--offline"], &project.0.join("Cargo.toml"), &project.0.join("target"));
        assert!(ok, "{err}");
        assert_eq!(out.trim(), want);
    }
}

#[test]
fn wasm32_runs_like_native() {
    if !Command::new("node").arg("--version").output().is_ok_and(|o| o.status.success()) {
        eprintln!("note: no node: wasm32_runs_like_native skipped");
        return;
    }
    // (the runner is split on white space, as cargo splits it: a path relative to the repository's root, where zago
    // runs, so a checkout under a directory with a space works)
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let host = "node tests/wasm/run.mjs";
    let wasi = Command::new("rustc").args(["--print", "target-libdir", "--target", "wasm32-wasip1"]).output()
        .is_ok_and(|out| out.status.success() && Path::new(String::from_utf8_lossy(&out.stdout).trim()).is_dir());
    let bs = Scratch::new("build-script-wasm");
    copy_dir(&fixture("build-script"), &bs.0);
    let mut cases: Vec<(String, std::path::PathBuf)> = vec![("path-ws".into(), fixture("path-ws/Cargo.toml")), ("build-script".into(), bs.0.join("Cargo.toml"))];
    for n in ["fnv", "adler2", "hex", "itoa", "rustc-hash", "cfg-if", "thiserror", "wasm-bindgen-shared"] {
        if n == "rustc-hash" && !wasi {
            eprintln!("note: install wasm32-wasip1 to compare rustc-hash against a 32-bit build");
            continue;
        }
        let m = fixture(&format!("{n}/Cargo.toml"));
        let (ok, _, err) = cargo(&["fetch", "--locked"], &m, &tdir(n));
        assert!(ok, "cargo fetch {n}: {err}");
        cases.push((n.to_string(), m));
    }
    // (the crates on every core: each builds twice and runs under node)
    let bad: Vec<String> = par::par_map(&cases, |(n, m)| -> Option<String> {
        let (ok, want, err) = if n == "rustc-hash" {
            // FxHasher selects its mixing constants and rotations by pointer width.
            run(Command::new("cargo")
                .args(["run", "--quiet", "--locked", "--offline", "--target", "wasm32-wasip1", "--manifest-path"])
                .arg(m)
                .env("CARGO_TARGET_DIR", tdir("rustc-hash-wasi"))
                .env("CARGO_TARGET_WASM32_WASIP1_RUNNER", "node tests/wasm/wasi.mjs")
                .current_dir(&root))
        } else {
            zago(&["run"], m, &tdir(&format!("{n}-native")))
        };
        assert!(ok, "reference run {n}: {err}");
        // (what depends on the target: the build script reads `CARGO_CFG_*` for wasm32; `cfg(unix)` is off there)
        let want = match n.as_str() {
            "build-script" => want.replace("cfg x86_64 linux 64", "cfg wasm32 unknown 32"),
            "cfg-if" => want.replace("unix64", "other"),
            _ => want,
        };
        let r = run(Command::new(ZAGO)
            .args(["run", "--target", "wasm32-unknown-unknown", "--manifest-path"])
            .arg(m)
            .env("CARGO_TARGET_DIR", tdir(&format!("{n}-wasm")))
            .env("CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER", host)
            .current_dir(&root));
        (!r.0 || r.1 != want).then(|| format!("{n}: {}\n--- want\n{want}--- got\n{}", r.2, r.1))
    })
    .into_iter()
    .flatten()
    .collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn wasm_cdylib_links_the_library_and_its_dependencies() {
    let project = Scratch::new("wasm-cdylib");
    project.write(&[
        ("Cargo.toml", r#"
[package]
name = "wasm-plugin"
version = "0.0.0"
edition = "2021"
[lib]
crate-type = ["cdylib"]
[dependencies]
helper = { path = "helper" }
[workspace]
"#),
        ("src/lib.rs", r#"
#[no_mangle]
pub extern "C" fn answer(input: u32) -> u32 {
    Some(helper::next(input)).filter(|value| *value != 0).unwrap()
}
"#),
        ("helper/Cargo.toml", "[package]\nname = \"helper\"\nversion = \"0.0.0\"\nedition = \"2021\"\n"),
        ("helper/src/lib.rs", "pub fn next(input: u32) -> u32 { input.wrapping_add(1) }"),
    ]);
    let manifest = project.0.join("Cargo.toml");
    let target = project.0.join("target");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &manifest, &target);
    assert!(ok, "cargo generate-lockfile: {err}");
    let output = target.join("zust/wasm32-unknown-unknown/debug/wasm_plugin.wasm");
    let build = || {
        let (ok, _, err) = zago(&["build", "--locked", "--offline", "--target", "wasm32-unknown-unknown"], &manifest, &target);
        assert!(ok, "zago build: {err}");
        assert!(output.is_file(), "missing Wasm module at {}", output.display());
    };
    build();
    std::fs::remove_file(&output).unwrap();
    build();
    if Command::new("node").arg("--version").output().is_ok_and(|o| o.status.success()) {
        let (ok, _, err) = run(Command::new("node").arg("-e").arg(
            "const module = new WebAssembly.Module(require('node:fs').readFileSync(process.argv[1]));
             const env = Object.fromEntries(WebAssembly.Module.imports(module).map(({name}) => [name, () => { throw new Error(name) }]));
             const instance = new WebAssembly.Instance(module, { env });
             if (instance.exports.answer(41) !== 42 || 'main' in instance.exports) throw new Error('incorrect library exports');"
        ).arg(output));
        assert!(ok, "Wasm cdylib: {err}");
    }
}

#[test]
fn wasm_bindgen_library_checks_and_builds() {
    let manifest = fixture("wasm-bindgen/Cargo.toml");
    let target = Scratch::new("wasm-bindgen-library");
    let (ok, _, err) = cargo(&["fetch", "--locked", "--target", "wasm32-unknown-unknown"], &manifest, &target.0);
    assert!(ok, "cargo fetch wasm-bindgen: {err}");
    for phase in ["check", "build"] {
        let (ok, _, err) = zago(&[phase, "--offline", "--locked", "--target", "wasm32-unknown-unknown", "-j", "2"], &manifest, &target.0);
        assert!(ok, "zago {phase} wasm-bindgen: {err}");
    }
    let output = target.0.join("zust/wasm32-unknown-unknown/debug/app-wasm-bindgen.wasm");
    assert!(output.is_file(), "missing Wasm module at {}", output.display());
    if Command::new("node").arg("--version").output().is_ok_and(|o| o.status.success()) {
        let (ok, _, err) = run(Command::new("node").arg("-e").arg(
            "const module = new WebAssembly.Module(require('node:fs').readFileSync(process.argv[1]));
             const names = WebAssembly.Module.exports(module).map(e => e.name);
             const binding = names.find(name => name.startsWith('answer_'));
             if (!binding || !names.includes('__wbindgen_describe_' + binding)) {
                 throw new Error('missing the wasm-bindgen export or its descriptor');
             }"
        ).arg(output));
        assert!(ok, "wasm-bindgen module exports: {err}");
    }
}

#[test]
fn wasm_bindgen_runs_with_node_glue() {
    let Some(cli) = std::env::var_os("ZUST_WASM_BINDGEN_CLI") else {
        eprintln!("set ZUST_WASM_BINDGEN_CLI to the wasm-bindgen CLI pinned by the fixture");
        return;
    };
    let manifest = fixture("wasm-bindgen-runtime/Cargo.toml");
    let target = Scratch::new("wasm-bindgen-runtime");
    let (ok, _, err) = cargo(&["fetch", "--locked", "--target", "wasm32-unknown-unknown"], &manifest, &target.0);
    assert!(ok, "cargo fetch wasm-bindgen runtime fixture: {err}");
    let (ok, _, err) = cargo(&["build", "--offline", "--locked", "--target", "wasm32-unknown-unknown", "-j", "2"], &manifest, &target.0);
    assert!(ok, "cargo build wasm-bindgen runtime fixture: {err}");
    let (ok, _, err) = zago(
        &["build", "--offline", "--locked", "--target", "wasm32-unknown-unknown", "--proc-macro-compiler", "rustc", "-j", "2"],
        &manifest,
        &target.0,
    );
    assert!(ok, "zago build wasm-bindgen runtime fixture: {err}");

    let module = "wasm32-unknown-unknown/debug/wasm_bindgen_runtime.wasm";
    let run_bindings = |label, module: PathBuf| {
        let output = target.0.join(label);
        let (ok, _, err) = run(Command::new(&cli)
            .arg(module)
            .args(["--target", "nodejs", "--out-name", "probe", "--out-dir"])
            .arg(&output));
        assert!(ok, "{label}: generate wasm-bindgen JavaScript: {err}");
        let (ok, out, err) = run(Command::new("node").arg("-e").arg(
            "const assert = require('node:assert/strict');
             const { add, utf16_len, echo } = require(process.argv[1]);
             const text = 'hé🙂';
             const values = [add(19, 23), utf16_len(text), echo(text)];
             assert.deepEqual(values, [42, text.length, text]);
             console.log(JSON.stringify(values));"
        ).arg(output.join("probe.js")));
        assert!(ok, "{label}: run generated wasm-bindgen JavaScript: {err}");
        out
    };
    let reference = run_bindings("rustc-node", target.0.join(module));
    let actual = run_bindings("zust-node", target.0.join("zust").join(module));
    assert_eq!(actual, reference);
}

#[test]
fn futures_filter_releases_the_borrow_of_each_item() {
    let project = Scratch::new("futures-filter-item-borrow");
    project.write(&[
        ("Cargo.toml", r#"[package]
name = "futures-filter-item-borrow"
version = "0.1.0"
edition = "2024"
[dependencies]
futures = "=0.3.34"
[workspace]
"#),
        ("src/main.rs", r#"
use futures::stream::{self, StreamExt};

fn main() {
    let total = futures::executor::block_on(async {
        stream::iter(1..=6u32)
            .filter(|item| futures::future::ready(item % 2 == 0))
            .fold(0u32, |sum, item| async move { sum + item })
            .await
    });
    println!("{total}");
}
"#),
    ]);
    let manifest = project.0.join("Cargo.toml");
    std::fs::copy(repo().join("cratebench/survey/Cargo.lock"), project.0.join("Cargo.lock")).unwrap();
    let (ok, _, err) = cargo(&["fetch"], &manifest, &project.0.join("cargo"));
    assert!(ok, "cargo fetch: {err}");
    let (ok, actual, err) = zago(&["run", "--offline", "-j1"], &manifest, &project.0.join("zust"));
    assert!(ok, "{err}");
    assert_eq!(actual, "12\n");
}

#[test]
fn registry_crates_run_like_cargo() {
    // (the crates on every core: each is built by cargo and by zago)
    let crates = ["fnv", "adler2", "hex", "itoa", "rustc-hash", "cfg-if", "thiserror", "wasm-bindgen-shared"];
    let bad: Vec<String> = par::par_map(&crates, |&n| -> Option<String> {
        let m = fixture(&format!("{n}/Cargo.toml"));
        let (ok, _, err) = cargo(&["fetch", "--locked"], &m, &tdir(n));
        assert!(ok, "cargo fetch {n}: {err}");
        let (ok, want, err) = cargo(&["run", "--locked", "-q"], &m, &tdir(&format!("{n}-cargo")));
        assert!(ok, "cargo run {n}: {err}");
        let (ok, got, err) = zago(&["run"], &m, &tdir(n));
        if !ok {
            Some(format!("{n}: zago run failed: {err}"))
        } else if got != want {
            Some(format!("{n}: output differs\n--- zago\n{got}--- cargo\n{want}"))
        } else {
            None
        }
    })
    .into_iter()
    .flatten()
    .collect();
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

/// (packages and resolve nodes, keyed by `name@version`, in a form to compare)
fn graph(json: &str) -> Vec<String> {
    let m: serde_json::Value = serde_json::from_str(json).unwrap();
    let nv = |id: &str| -> String {
        let p = m["packages"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap();
        format!("{}@{}", p["name"].as_str().unwrap(), p["version"].as_str().unwrap())
    };
    let mut out = vec![];
    for p in m["packages"].as_array().unwrap() {
        let mut ts: Vec<String> = p["targets"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["kind"].as_array().unwrap().iter().all(|k| matches!(k.as_str(), Some("lib" | "rlib" | "proc-macro" | "bin" | "cdylib" | "staticlib" | "dylib" | "custom-build" | "test"))))
            .map(|t| format!("{} {} {} {}", t["kind"], t["name"], t["src_path"], t["edition"]))
            .collect();
        ts.sort();
        out.push(format!("package {} id={} targets={ts:?}", nv(p["id"].as_str().unwrap()), p["id"]));
    }
    for n in m["resolve"]["nodes"].as_array().unwrap() {
        let mut deps: Vec<String> = n["deps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| {
                let mut k: Vec<String> = d["dep_kinds"].as_array().unwrap().iter().map(|k| format!("{}/{}", k["kind"], k["target"])).collect();
                k.sort();
                format!("{} as {} {k:?}", nv(d["pkg"].as_str().unwrap()), d["name"])
            })
            .collect();
        deps.sort();
        let mut fs: Vec<String> = n["features"].as_array().unwrap().iter().map(|f| f.as_str().unwrap().to_string()).collect();
        fs.sort();
        out.push(format!("node {} features={fs:?} deps={deps:?}", nv(n["id"].as_str().unwrap())));
    }
    out.sort();
    out
}

#[test]
fn metadata_matches_cargo() {
    let ui = repo().join("cratebench/ui/apps");
    let mut manifests: Vec<PathBuf> = ["path-ws", "fnv", "hex", "cfg-if", "test-pkg", "test-flags"].iter().map(|n| fixture(n).join("Cargo.toml")).collect();
    manifests.push(ui.join("dioxus/Cargo.toml"));
    manifests.push(ui.join("leptos/Cargo.toml"));
    let mut bad = vec![];
    for m in &manifests {
        for plat in [None, Some("wasm32-unknown-unknown"), Some("x86_64-unknown-linux-gnu")] {
            let mut a = vec!["metadata", "--format-version", "1", "--locked"];
            if let Some(p) = plat {
                a.extend(["--filter-platform", p]);
            }
            // (cargo first: it fetches what zago then reads)
            let (ok, want, err) = cargo(&a, m, &tdir("metadata"));
            assert!(ok, "cargo metadata {}: {err}", m.display());
            let (ok, got, err) = zago(&a, m, &tdir("metadata"));
            assert!(ok, "zago metadata {}: {err}", m.display());
            let (w, g) = (graph(&want), graph(&got));
            if w != g {
                let only_c: Vec<&String> = w.iter().filter(|x| !g.contains(x)).take(4).collect();
                let only_z: Vec<&String> = g.iter().filter(|x| !w.contains(x)).take(4).collect();
                bad.push(format!("{} {plat:?}:\n  cargo only: {only_c:#?}\n  zago only: {only_z:#?}", m.display()));
            }
        }
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

/// The files under d whose names end with ext
fn files_with(d: &Path, ext: &str) -> Vec<PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(files_with(&p, ext));
        } else if p.to_string_lossy().ends_with(ext) {
            out.push(p);
        }
    }
    out
}

/// The features change on the dependency alone. Returning to either configuration must
/// publish its binary without compiling or linking, and still notice a subsequent edit.
#[test]
fn dependency_feature_switch_reuses_both_builds() {
    let project = Scratch::new("feature-switch");
    let target = project.0.join("target");
    let manifest = project.0.join("Cargo.toml");
    let bin = target.join("zust/debug/switch");
    project.write(&[
        ("src/main.rs", "fn main() { println!(\"{}\", fixed::id(dep::value())); }"),
        ("dep/Cargo.toml", "[package]\nname='dep'\nversion='0.1.0'\nedition='2021'\n[features]\nextra=[]\n"),
        ("dep/src/lib.rs", "pub fn value() -> u32 { if cfg!(feature=\"extra\") { 42 } else { 7 } }"),
        ("fixed/Cargo.toml", "[package]\nname='fixed'\nversion='0.1.0'\nedition='2021'\n"),
        ("fixed/src/lib.rs", "pub fn id(n: u32) -> u32 { n }"),
    ]);
    let build = |extra: bool, want: &str, fresh: bool| {
        let features = if extra { "'extra'" } else { "" };
        let toml = format!("[workspace]\n[package]\nname='switch'\nversion='0.1.0'\nedition='2021'\n[dependencies]\ndep={{ path='dep', features=[{features}] }}\nfixed={{path='fixed'}}\n");
        project.write(&[("Cargo.toml", &toml)]);
        let (ok, _, err) = zago(&["build", "--offline", "--time"], &manifest, &target);
        assert!(ok, "{err}");
        if extra && want == "42" {
            assert!(err.lines().any(|l| l.split_whitespace().eq(["fixed", "fresh"])), "{err}");
        }
        if fresh {
            assert!(!err.contains("fns compiled") && !err.contains("link switch"), "{err}");
        }
        let (ok, out, err) = run(&mut Command::new(&bin));
        assert!(ok, "{err}");
        assert_eq!(out.trim(), want);
    };
    build(false, "7", false);
    build(true, "42", false);
    build(false, "7", true);
    std::fs::remove_file(&bin).unwrap();
    build(true, "42", true);
    project.write(&[("dep/src/lib.rs", "pub fn value() -> u32 { 99 }")]);
    build(false, "99", false);
    build(true, "99", false);
}

#[test]
fn workspace_cache_keeps_build_and_check_predictions_separate() {
    let p = Scratch::new("alternating-check");
    let target = p.0.join("target");
    let manifest = p.0.join("Cargo.toml");
    p.write(&[
        ("Cargo.toml", "[workspace]\n[package]\nname='app'\nversion='0.1.0'\nedition='2021'\n[dependencies]\nlib_a={path='lib_a'}\n"),
        ("lib_a/Cargo.toml", "[package]\nname='lib_a'\nversion='0.1.0'\nedition='2021'\n"),
        ("lib_a/src/lib.rs", "pub fn value(x: u32) -> u32 { x + 1 }"),
        ("src/main.rs", "fn main() {\n    println!(\"{}\", lib_a::value(1u32));\n}\n"),
    ]);
    let invoke = |cmd: &str| {
        let (ok, _, err) = zago(&[cmd, "--offline"], &manifest, &target);
        assert!(ok, "{err}");
    };
    invoke("build");
    let build = files_with(&target, "app.pspec").pop().unwrap();
    let check = build.with_extension("check-pspec");
    let records = |prefix: &str| {
        ["front-deps", "sum-keys"].map(|ext| {
            let path = build.with_extension(format!("{prefix}{ext}"));
            std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        })
    };
    let initial = std::fs::read(&build).unwrap();
    let build_records = records("");
    p.write(&[("src/main.rs", "fn main() {\n    println!(\"{}\", lib_a::value(2u32));\n}\n")]);
    invoke("check");
    let checked = std::fs::read(&check).unwrap();
    let check_records = records("check-");
    assert_eq!(records(""), build_records);
    assert_eq!(std::fs::read(&build).unwrap(), initial);
    invoke("build");
    assert_ne!(std::fs::read(&build).unwrap(), initial);
    assert_eq!(std::fs::read(&check).unwrap(), checked);
    assert_eq!(records("check-"), check_records);
    p.write(&[("src/main.rs", "fn main() {\n    let x: u32 = false;\n}\n")]);
    let (ok, _, err) = zago(&["check", "--offline"], &manifest, &target);
    assert!(!ok && err.contains("mismatched types"), "{err}");
}

#[test]
fn workspace_cache_reuses_recent_sources_with_the_same_context() {
    check_recent_sources(false);
}

#[test]
fn release_cache_reuses_recent_sources_with_the_same_context() {
    check_recent_sources(true);
}

fn check_recent_sources(release: bool) {
    let p = Scratch::new(if release { "recent-release-sources" } else { "recent-sources" });
    let target = p.0.join("target");
    p.write(&[
        ("Cargo.toml", "[workspace]\nmembers=['dep']\n[package]\nname='app'\nversion='0.1.0'\nedition='2021'\n[dependencies]\ndep={path='dep'}\n"),
        ("dep/Cargo.toml", "[package]\nname='dep'\nversion='0.1.0'\nedition='2021'\n"),
        ("dep/src/lib.rs", "pub const OFFSET: i32 = 10;\n"),
    ]);
    let build = |n: i32, expected: i32, reused: bool, cached: bool| {
        let src = format!("fn main() {{ let n = {n}; println!(\"{{}}\", dep::OFFSET + n); }}\n");
        p.write(&[("src/main.rs", &src)]);
        let mut args = vec!["build", "--offline", "--time"];
        if release { args.push("--release"); }
        if !cached { args.push("--no-cache"); }
        let (ok, _, err) = zago(&args, &p.0.join("Cargo.toml"), &target);
        assert!(ok, "{err}");
        assert_eq!(err.contains("fresh (previous source)"), reused, "{err}");
        let executable = target.join(if release { "zust/release/app" } else { "zust/debug/app" });
        let (ok, out, err) = run(&mut Command::new(executable));
        assert!(ok, "{err}");
        assert_eq!(out.trim(), expected.to_string());
    };
    build(1, 11, false, true);
    build(2, 12, false, true);
    build(3, 13, false, true);
    build(1, 11, true, true);
    build(3, 13, true, true);

    // Corrupt the saved bytes without touching the fingerprint.
    let saved = files_with(&target, "app.prev-obj").pop().unwrap();
    let mut bytes = std::fs::read(&saved).unwrap();
    // The object ends immediately before the 16-byte checksum.
    let last = bytes.len() - 17;
    bytes[last] ^= 1;
    std::fs::write(saved, bytes).unwrap();
    build(1, 11, false, true);
    // Even a complete object for source 3 cannot supply an outdated constant.
    p.write(&[("dep/src/lib.rs", "pub const OFFSET: i32 = 40;\n")]);
    build(3, 43, false, true);
    build(4, 44, false, true);
    build(3, 43, false, false);
}

#[test]
fn workspace_cache_tracks_lines_in_generic_dependency_panics() {
    let p = Scratch::new("dependency-lines");
    let target = p.0.join("target");
    p.write(&[
        ("Cargo.toml", "[workspace]\nmembers=['dep']\n[package]\nname='app'\nversion='0.1.0'\nedition='2021'\n[dependencies]\ndep={path='dep'}\n"),
        ("src/main.rs", "fn main() { dep::fail(42u32); }\n"),
        ("dep/Cargo.toml", "[package]\nname='dep'\nversion='0.1.0'\nedition='2021'\n"),
    ]);
    for (padding, line, reused) in [
        ("", 5, false), ("\n", 6, false), ("", 5, true), ("\n", 6, true),
        ("\n\n", 7, false), ("", 5, false), ("\n\n", 7, false),
    ] {
        // The last transition would hit the saved layout, except that
        // its record has been truncated. It must compile again.
        if line == 7 {
            let prior = files_with(&target, "app.prev-obj").pop().unwrap();
            let mut bytes = std::fs::read(&prior).unwrap();
            bytes.pop();
            std::fs::write(prior, bytes).unwrap();
        }
        let src = format!("pub fn helper() {{\n{padding}}}\npub fn fail<T>(_: T) {{\n    helper();\n    panic!(\"line {{}}\", line!());\n}}\n");
        p.write(&[("dep/src/lib.rs", &src)]);
        let (ok, _, err) = zago(&["build", "--offline", "--time"], &p.0.join("Cargo.toml"), &target);
        assert!(ok, "{err}");
        assert_eq!(err.contains("fresh (previous dependency interface)"), reused, "{err}");
        let (ok, _, err) = run(&mut Command::new(target.join("zust/debug/app")));
        assert!(!ok && err.contains(&format!("lib.rs:{line}:")) && err.contains(&format!("line {line}")), "{err}");
    }
}

#[test]
fn verified_preparation_tracks_decimal_edits_and_can_force_a_miss() {
    let p = Scratch::new("decimal-edits");
    let target = p.0.join("target");
    p.write(&[
        ("Cargo.toml", "[package]\nname='app'\nversion='0.1.0'\nedition='2021'\n[workspace]\n[dependencies]\ndep={path='dep'}\n"),
        ("dep/Cargo.toml", "[package]\nname='dep'\nversion='0.1.0'\nedition='2021'\n"),
        ("dep/src/lib.rs", "pub fn bump(value: u32) -> u32 { value + 1 }\n"),
    ]);
    for value in [13, 14, 15, 16, 100] {
        let src = format!("fn main() {{\n    let value = {value}u32;\n    println!(\"{{}}\", dep::bump(value));\n}}\n");
        p.write(&[("src/main.rs", &src)]);
        let mut cmd = Command::new(ZAGO);
        cmd.current_dir(&p.0).args(["build", "--offline"]).env("CARGO_TARGET_DIR", &target)
            .env("ZUSTC_PREP_SPEC_LOG", "1");
        if value == 16 {
            cmd.env("ZUSTC_PREP_SPEC_MISS", "full");
        }
        let (ok, _, log) = run(&mut cmd);
        assert!(ok, "{log}");
        assert_eq!(log.contains("reused verified preparation"), matches!(value, 14 | 15), "{log}");
        if value == 16 {
            assert!(log.contains("the prediction missed"), "{log}");
        }
        let (ok, out, err) = run(&mut Command::new(target.join("zust/debug/app")));
        assert!(ok, "{err}");
        assert_eq!(out, format!("{}\n", value + 1));
    }
}

#[test]
fn package_switch_reuses_the_selected_workspace_and_bounds_disk_use() {
    let p = Scratch::new("package-switch");
    let target = p.0.join("target");
    p.write(&[
        ("Cargo.toml", "[workspace]\nmembers=['dep']\n[package]\nname='app'\nversion='0.1.0'\nedition='2021'\n[dependencies]\ndep={path='dep'}\n[features]\na=[]\nb=[]\nc=[]\n"),
        ("src/main.rs", "fn main() { println!(\"{}\", dep::call()); }"),
        ("dep/Cargo.toml", "[package]\nname='dep'\nversion='0.1.0'\nedition='2021'\n[dependencies]\nhelper={path='../helper'}\n"),
        ("helper/Cargo.toml", "[package]\nname='helper'\nversion='0.1.0'\nedition='2021'\n"),
        ("helper/src/lib.rs", "pub fn id<T>(x: T) -> T { x }\npub fn second<T>(_: T, x: T) -> T { x }"),
        ("dep/src/lib.rs", "pub fn call() -> u32 { helper::id(7) }\npub fn other() -> u32 { helper::second(7, 8) }"),
    ]);
    let build = |args: &[&str]| {
        let (ok, _, err) = zago(args, &p.0.join("Cargo.toml"), &target);
        assert!(ok, "{err}");
        err
    };
    for round in 0..2 {
        for name in ["app", "dep"] {
            let err = build(&["build", "--offline", "--time", "-p", name]);
            if round == 1 {
                assert!(!err.contains("fns compiled") && !err.contains("link app"), "{err}");
            }
        }
    }
    let units = target.join("zust/debug/.zago-units");
    let count = || std::fs::read_dir(&units).unwrap().flatten().filter(|e| e.path().is_dir()).count();
    assert_eq!(count(), 2);
    // A fresh dependency still needs its record on the first edit in the new unit.
    let records = files_with(&units, "dep.bodies");
    assert_eq!(records.len(), 2);
    let original = std::fs::read(&records[0]).unwrap();
    assert_eq!(std::fs::read(&records[1]).unwrap(), original);
    for feature in ["a", "b", "c"] {
        build(&["build", "--offline", "--features", feature]);
    }
    assert_eq!(count(), 4);
    p.write(&[("dep/src/lib.rs", "pub fn call() -> u32 { helper::second(7, 8) }")]);
    build(&["build", "--offline", "-p", "dep"]);
    build(&["build", "--offline", "-p", "app"]);
    assert_eq!(count(), 4);
    let (ok, out, err) = run(&mut Command::new(target.join("zust/debug/app")));
    assert!(ok, "{err}");
    assert_eq!(out.trim(), "8");
}

#[test]
fn dev_dependency_feature_switch_reuses_test_and_build() {
    let project = Scratch::new("dev-feature-switch");
    project.write(&[
        ("Cargo.toml", "[workspace]\n[package]\nname='app'\nversion='0.1.0'\nedition='2021'\n[dependencies]\ndep={path='dep'}\n[dev-dependencies]\ndep={path='dep',features=['extra']}\n"),
        ("src/main.rs", "fn main() { assert!(!dep::extra()); }\n#[test]\nfn dev() { assert!(dep::extra()); }"),
        ("dep/Cargo.toml", "[package]\nname='dep'\nversion='0.1.0'\nedition='2021'\n[features]\nextra=[]\n"),
        ("dep/src/lib.rs", "pub fn extra() -> bool { cfg!(feature=\"extra\") }"),
    ]);
    for round in 0..2 {
        for sub in ["run", "test"] {
            let (ok, out, err) = zago(&[sub, "--offline", "--time"], &project.0.join("Cargo.toml"), &project.0.join("target"));
            assert!(ok, "{out}\n{err}");
            if sub == "test" {
                assert!(err.contains("1 passed"), "{err}");
            }
            if round == 1 {
                assert!(!err.contains("fns compiled") && !err.contains("link app"), "{err}");
            }
        }
    }
}

/// Shapes of serde_core's that the check of a library crate (whose items its crate's name prefixes, `serde_shapes__`)
#[test]
fn tokio_rwlock_write_uses_shared_arc_capture() {
    let project = Scratch::new("tokio-rwlock-write-arc");
    project.write(&[
        ("Cargo.toml", r#"[package]
name = "tokio-rwlock-write-arc"
version = "0.1.0"
edition = "2024"
[dependencies]
futures = "=0.3.34"
tokio = { version = "=1.54.1", features = ["sync"] }
[workspace]
"#),
        ("src/main.rs", r#"
use std::sync::Arc;
use tokio::sync::RwLock;

async fn bump(lock: Arc<RwLock<u32>>) -> u32 {
    let mut guard = lock.write().await;
    *guard += 1;
    *guard
}

async fn bump_with_extension(lock: Arc<RwLock<u32>>) -> u32 {
    #[allow(unused_imports)]
    use futures::AsyncWriteExt;

    let mut guard = lock.write().await;
    *guard += 1;
    *guard
}

fn main() {
    let lock = Arc::new(RwLock::new(0));
    let first = futures::executor::block_on(bump(lock.clone()));
    let second = futures::executor::block_on(bump_with_extension(lock));
    println!("{first} {second}");
}
"#),
    ]);
    let manifest = project.0.join("Cargo.toml");
    std::fs::copy(repo().join("cratebench/survey/Cargo.lock"), project.0.join("Cargo.lock")).unwrap();
    let (ok, _, err) = cargo(&["fetch"], &manifest, &project.0.join("cargo"));
    assert!(ok, "cargo fetch: {err}");
    let (ok, actual, err) = zago(&["run", "--offline", "-j1"], &manifest, &project.0.join("zust"));
    assert!(ok, "{err}");
    assert_eq!(actual, "1 2\n");
}

/// once rejected: a closure in a method of an impl with a lifetime parameter (`.map(Wrapping)` asked the impl's
/// `for<'de>` bounds of the closure), and a trait path call through `dyn Expected` (the prefixed trait name read as a
/// module's)
#[test]
fn check_takes_serde_shapes() {
    let m = fixture("serde-shapes/Cargo.toml");
    let t = tdir("serde-shapes");
    let (ok, _, err) = zago(&["check"], &m, &t);
    assert!(ok && !err.contains("error"), "{err}");
}

#[test]
fn serde_visitor_ends_the_borrow_of_its_map_access() {
    let project = Scratch::new("serde-visitor-loans");
    project.write(&[
        ("Cargo.toml", r#"
[package]
name = "serde-visitor-loans"
version = "0.1.0"
edition = "2024"
[workspace]
[dependencies]
serde = "=1.0.229"
"#),
        ("src/main.rs", r#"
use serde::de::{DeserializeSeed, MapAccess, Visitor};
use serde::de::value::{BorrowedStrDeserializer, Error};
use std::fmt;

struct Input<'de> { remaining: &'de str }
struct Items<'access, 'de> { input: &'access mut Input<'de> }

impl<'access, 'de> MapAccess<'de> for Items<'access, 'de> {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Error> {
        if self.input.remaining.is_empty() {
            return Ok(None);
        }
        let (key, rest) = self.input.remaining.split_at(1);
        self.input.remaining = rest;
        seed.deserialize(BorrowedStrDeserializer::<Error>::new(key)).map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Error> {
        seed.deserialize(BorrowedStrDeserializer::<Error>::new("value"))
    }
}

impl<'de> Input<'de> {
    fn finish(&mut self) { self.remaining = ""; }

    fn read<V: Visitor<'de>>(&mut self, visitor: V) -> Result<V::Value, Error> {
        let value = visitor.visit_map(Items { input: &mut *self })?;
        self.finish();
        Ok(value)
    }

    fn read_qualified<V: Visitor<'de>>(&mut self, visitor: V) -> Result<V::Value, Error> {
        let value = Visitor::visit_map(visitor, Items { input: &mut *self })?;
        self.finish();
        Ok(value)
    }
}

struct First;
impl<'de> Visitor<'de> for First {
    type Value = &'de str;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a map with a key")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        match map.next_key::<&'de str>()? {
            Some(key) => Ok(key),
            None => Err(serde::de::Error::custom("missing key")),
        }
    }
}

fn main() {
    let mut input = Input { remaining: "xy" };
    println!("{:?}", input.read(First));
    let mut input = Input { remaining: "yz" };
    println!("{:?}", input.read_qualified(First));
}
"#),
    ]);
    std::fs::copy(repo().join("cratebench/survey/Cargo.lock"), project.0.join("Cargo.lock")).unwrap();
    let manifest = project.0.join("Cargo.toml");
    let (ok, expected, err) = cargo(&["run", "-q", "--offline"], &manifest, &project.0.join("cargo-target"));
    assert!(ok, "cargo run: {err}");
    assert_eq!(expected, "Ok(\"x\")\nOk(\"y\")\n");
    for args in [&["run", "--offline"][..], &["run", "--offline", "--release"][..]] {
        let (ok, got, err) = zago(args, &manifest, &project.0.join("target"));
        assert!(ok, "zago {args:?}: {err}");
        assert_eq!(got, expected);
    }
}

/// Shapes of bytes' BytesMut (#259): `**self` of a Deref to `[u8]`, `a.eq(&r)` / `a.partial_cmp(&r)` of `impl
/// PartialEq<R> for S` beside its own, and the forwarding `impl<'a, T: ?Sized> PartialOrd<&'a T> for S where S:
/// PartialOrd<T>`
#[test]
fn check_takes_bytes_shapes() {
    let m = fixture("bytes-shapes/Cargo.toml");
    let t = tdir("bytes-shapes");
    let (ok, _, err) = zago(&["check"], &m, &t);
    assert!(ok && !err.contains("error"), "{err}");
}

/// is_terminal_polyfill's and anstream's std io shapes: IsTerminal / io::Write of Stdout, Stderr, their locks and
/// File, and `std::fmt::write` into a fmt::Write adapter
#[test]
fn check_takes_io_shapes() {
    let m = fixture("io-shapes/Cargo.toml");
    let t = tdir("io-shapes");
    let (ok, _, err) = zago(&["check"], &m, &t);
    assert!(ok && !err.contains("error"), "{err}");
}

#[test]
fn check_reports_every_error() {
    let sc = Scratch::new("check");
    let d = sc.0.clone();
    sc.write(&[
        (
            "app/Cargo.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n[dependencies]\nutil = { path = \"../util\" }\nother = { path = \"../other\" }\n",
        ),
        ("other/Cargo.toml", "[package]\nname = \"other\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("other/src/lib.rs", "pub fn three() -> u32 {\n    3\n}\n"),
        ("app/src/main.rs", "fn main() {\n    println!(\"{}\", util::one() + util::two());\n    let s: String = 5;\n}\n"),
        ("util/Cargo.toml", "[package]\nname = \"util\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("util/src/lib.rs", "pub fn one() -> u32 {\n    1\n}\npub fn bad_a() -> u32 {\n    \"a\"\n}\npub fn two() -> u32 {\n    2\n}\npub fn bad_b(x: u8) -> bool {\n    x + 1\n}\n"),
    ]);
    let m = d.join("app/Cargo.toml");
    let t = d.join("t");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &m, &t);
    assert!(ok, "{err}");
    // (every fn's errors, of every crate: an error of the lib does not stop the bin's check, which uses its source)
    let (ok, _, err) = zago(&["check"], &m, &t);
    assert!(!ok, "{err}");
    let lib = d.join("util/src/lib.rs").display().to_string();
    for want in [
        format!("error: crate `util`: {lib}:5:5: mismatched types: expected `u32`, found `&str`"),
        format!("error: crate `util`: {lib}:11:5: mismatched types: expected `bool`, found `u8`"),
        "error: crate `app`: src/main.rs:3:21: mismatched types: expected `String`, found `i32`".to_string(),
        "error: 3 errors in 2 crates".to_string(),
    ] {
        assert!(err.contains(&want), "missing `{want}`:\n{err}");
    }
    // (a build stops at the first)
    let (ok, _, err) = zago(&["build"], &m, &t);
    assert!(!ok && err.matches("mismatched types").count() == 1, "{err}");
    // (fixed: the check passes, and writes no object; the build after it builds and runs)
    sc.write(&[
        ("util/src/lib.rs", "pub fn one() -> u32 {\n    1\n}\npub fn two() -> u32 {\n    2\n}\n"),
        ("app/src/main.rs", "fn main() {\n    println!(\"{}\", util::one() + util::two());\n}\n"),
    ]);
    let _ = std::fs::remove_dir_all(&t);
    let (ok, _, err) = zago(&["check"], &m, &t);
    assert!(ok && err.contains("Finished checking 3 crates"), "{err}");
    assert!(files_with(&t, ".o").is_empty(), "a check wrote objects: {:?}", files_with(&t, ".o"));
    let (ok, out, err) = zago(&["run"], &m, &t);
    assert!(ok && out == "3\n", "{out}{err}");
    // (a check right after the build, nothing edited: the crates are checked again, not taken as fresh from their
    // objects, which stay as they are)
    let stamps = |t: &Path| -> Vec<(PathBuf, std::time::SystemTime)> {
        let mut v: Vec<_> = files_with(t, ".o").into_iter().map(|p| (p.clone(), std::fs::metadata(&p).unwrap().modified().unwrap())).collect();
        v.sort();
        v
    };
    let before = stamps(&t);
    assert!(!before.is_empty());
    // (the check before the build found no error in them: they are fresh from it, not from the objects)
    let (ok, _, err) = zago(&["check", "--time"], &m, &t);
    assert!(ok && err.matches(" fresh (checked)").count() == 3 && err.matches(" fresh").count() == 3, "{err}");
    assert!(err.contains("check inputs from workspace stamp"), "{err}");
    // (without what the checks kept, <name>.chk and <name>.chk2: checked again)
    for p in files_with(&t, ".chk").into_iter().chain(files_with(&t, ".chk2")) {
        std::fs::remove_file(p).unwrap();
    }
    let (ok, _, err) = zago(&["check", "--time"], &m, &t);
    assert!(ok && err.contains("Finished checking 3 crates") && !err.contains(" fresh"), "{err}");
    assert_eq!(stamps(&t), before, "a check wrote objects");
    // (and an error after the build is found)
    sc.write(&[("util/src/lib.rs", "pub fn one() -> u32 {\n    1\n}\npub fn two() -> u32 {\n    2\n}\nfn unused() -> u8 {\n    'c'\n}\n")]);
    let (ok, _, err) = zago(&["check"], &m, &t);
    assert!(!ok && err.contains(&format!("{lib}:8:5: mismatched types")) && err.contains("1 error in 1 crate"), "{err}");
    // (a crate that cannot be expanded: its error, and the crates that use it are not checked; the others are)
    sc.write(&[
        ("util/src/lib.rs", "macro_rules! m {\n    () => {};\n}\nm!(x);\npub fn one() -> u32 {\n    1\n}\npub fn two() -> u32 {\n    2\n}\n"),
        ("other/src/lib.rs", "pub fn three() -> u32 {\n    true\n}\n"),
    ]);
    let (ok, _, err) = zago(&["check"], &m, &t);
    let other = d.join("other/src/lib.rs").display().to_string();
    for want in [
        format!("error: crate `util`: {lib}:4:4: no rules expected `x`"),
        format!("error: crate `other`: {other}:2:5: mismatched types: expected `u32`, found `bool`"),
        "warning: crate `app` not checked: its dependency `util` could not be read or expanded".to_string(),
        "error: 2 errors in 2 crates".to_string(),
    ] {
        assert!(!ok && err.contains(&want), "missing `{want}`:\n{err}");
    }
}

#[test]
fn check_takes_crates_an_earlier_check_found_clean_as_fresh() {
    // (zago check keeps, for each crate it found no error in, the fingerprint it checked (<name>.chk) and the marks of
    // the functions it checked (<name>.check-cache): the next check checks only the crates whose sources, or whose
    // dependencies' interfaces, changed, and in them the functions that did)
    let sc = Scratch::new("check-memo");
    let d = sc.0.clone();
    sc.write(&[
        ("app/Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n[dependencies]\nutil = { path = \"../util\" }\n"),
        ("app/src/main.rs", "fn main() {\n    let x: u32 = util::one();\n    println!(\"{x}\");\n}\n"),
        ("util/Cargo.toml", "[package]\nname = \"util\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("util/src/lib.rs", "pub fn one() -> u32 {\n    1\n}\nfn private() -> u8 {\n    2\n}\n"),
    ]);
    let m = d.join("app/Cargo.toml");
    let t = d.join("t");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &m, &t);
    assert!(ok, "{err}");
    let (ok, _, err) = zago(&["check", "--time"], &m, &t);
    assert!(ok && err.contains("Finished checking 2 crates") && !err.contains(" fresh"), "{err}");
    assert_eq!(files_with(&t, ".chk").len(), 2);
    // (nothing changed: nothing checked)
    let (ok, _, err) = zago(&["check", "--time"], &m, &t);
    assert!(ok && err.matches(" fresh (checked)").count() == 2 && err.contains("Finished checking 2 crates"), "{err}");
    // (an error in a private fn of the library: the library is checked; the app, whose view of it is the same, is not)
    let lib = d.join("util/src/lib.rs").display().to_string();
    sc.write(&[("util/src/lib.rs", "pub fn one() -> u32 {\n    1\n}\nfn private() -> u8 {\n    'c'\n}\n")]);
    let (ok, _, err) = zago(&["check", "--time"], &m, &t);
    assert!(!ok && err.contains(&format!("error: crate `util`: {lib}:5:5: mismatched types")) && err.contains("1 error in 1 crate"), "{err}");
    assert!(err.matches(" fresh (checked)").count() == 1 && err.contains("app          fresh (checked)"), "{err}");
    // A second check replays the original error. Editing the app still checks
    // it against the failing dependency's interface.
    let (ok, _, err) = zago(&["check", "--time"], &m, &t);
    assert!(!ok && err.contains("util         fresh (checked, errors)") && err.contains("1 error in 1 crate"), "{err}");
    assert!(err.contains(&format!("error: crate `util`: {lib}:5:5: mismatched types")), "{err}");
    // A truncated error record must trigger a recheck.
    let stamp = files_with(&t, ".chk").into_iter().find(|p| p.ends_with("util.chk")).unwrap();
    let mut data = std::fs::read(&stamp).unwrap();
    data.pop();
    std::fs::write(&stamp, data).unwrap();
    let (ok, _, err) = zago(&["check", "--time"], &m, &t);
    assert!(!ok && !err.contains("util         fresh") && err.contains("1 error in 1 crate"), "{err}");
    assert!(err.contains(&format!("error: crate `util`: {lib}:5:5: mismatched types")), "{err}");
    sc.write(&[("app/src/main.rs", "fn main() { let _: bool = util::one(); }\n")]);
    let (ok, _, err) = zago(&["check", "--time"], &m, &t);
    assert!(!ok && err.contains("util         fresh (checked, errors)") && err.contains("2 errors in 2 crates"), "{err}");
    assert!(err.contains("error: crate `app`") && err.contains("expected `bool`, found `u32`"), "{err}");
    sc.write(&[("app/src/main.rs", "fn main() {\n    let x: u32 = util::one();\n    println!(\"{x}\");\n}\n")]);
    // (fixed, and the library's interface changed: the app is checked again, and its error found)
    sc.write(&[("util/src/lib.rs", "pub fn one() -> u64 {\n    1\n}\nfn private() -> u8 {\n    2\n}\n")]);
    let (ok, _, err) = zago(&["check", "--time"], &m, &t);
    assert!(!ok && err.contains("error: crate `app`: src/main.rs:2:18: mismatched types") && err.contains("1 error in 1 crate"), "{err}");
    // (back as it was: both are as the first check found them, with no error)
    sc.write(&[("util/src/lib.rs", "pub fn one() -> u32 {\n    1\n}\nfn private() -> u8 {\n    2\n}\n")]);
    let (ok, _, err) = zago(&["check", "--time"], &m, &t);
    assert!(ok, "{err}");
    let (ok, out, err) = zago(&["run"], &m, &t);
    assert!(ok && out == "1\n", "{out}{err}");
}

#[test]
fn check_takes_a_crate_whose_used_interface_is_unchanged_as_fresh() {
    // (a library's interface changed where the app does not reach it: the app's view of it (<name>.chk2, as a build's
    // .fp2) is what an earlier check found no error with, so it is not checked again. A change it reaches is)
    let sc = Scratch::new("check-memo2");
    let d = sc.0.clone();
    sc.write(&[
        ("app/Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n[dependencies]\nutil = { path = \"../util\" }\n"),
        ("app/src/main.rs", "fn main() {\n    let x: u32 = util::one();\n    println!(\"{x}\");\n}\n"),
        ("util/Cargo.toml", "[package]\nname = \"util\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("util/src/lib.rs", "pub fn one() -> u32 {\n    1\n}\n"),
    ]);
    let m = d.join("app/Cargo.toml");
    let t = d.join("t");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &m, &t);
    assert!(ok, "{err}");
    let (ok, _, err) = zago(&["check", "--time"], &m, &t);
    assert!(ok && err.contains("Finished checking 2 crates") && !err.contains(" fresh"), "{err}");
    // (a new function the app does not name)
    sc.write(&[("util/src/lib.rs", "pub fn one() -> u32 {\n    1\n}\npub fn extra() -> u8 {\n    3\n}\n")]);
    let (ok, _, err) = zago(&["check", "--time"], &m, &t);
    assert!(ok && err.contains("app          fresh (checked, used interface unchanged)") && err.contains("Finished checking 2 crates"), "{err}");
    // (and then nothing changed: fresh by its .chk)
    let (ok, _, err) = zago(&["check", "--time"], &m, &t);
    assert!(ok && err.matches(" fresh (checked)").count() == 2, "{err}");
    // (a change of what the app reaches: checked again, and its error found)
    sc.write(&[("util/src/lib.rs", "pub fn one() -> u64 {\n    1\n}\npub fn extra() -> u8 {\n    3\n}\n")]);
    let (ok, _, err) = zago(&["check", "--time"], &m, &t);
    assert!(!ok && err.contains("error: crate `app`: src/main.rs:2:18: mismatched types") && !err.contains("app          fresh"), "{err}");
    // (an edit of the app itself: checked)
    sc.write(&[
        ("util/src/lib.rs", "pub fn one() -> u32 {\n    1\n}\npub fn extra() -> u8 {\n    3\n}\n"),
        ("app/src/main.rs", "fn main() {\n    let x: u8 = util::one();\n    println!(\"{x}\");\n}\n"),
    ]);
    let (ok, _, err) = zago(&["check", "--time"], &m, &t);
    assert!(!ok && err.contains("error: crate `app`: src/main.rs:2:17: mismatched types"), "{err}");
}

#[test]
fn include_call_over_lines_rebuilds_a_crate_whose_text_is_the_same() {
    // (`include!(\n"g.rs"\n)` in place of `include!("g.rs")` (#2167): the code is laid out as before, but the lines after
    // the call are later ones. A panic's location (the .fp and the .fp2) and `line!()` (the expansion) are then those
    // a build from nothing finds, not those of the object built before)
    let sc = Scratch::new("include-lines");
    let d = sc.0.clone();
    sc.write(&[
        ("app/Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n"),
        ("app/src/g.rs", "const G: u32 = 7;\n"),
        ("app/src/main.rs", "include!(\"g.rs\");\nfn main() {\n    if G == 7 {\n        panic!(\"boom\");\n    }\n}\n"),
    ]);
    let m = d.join("app/Cargo.toml");
    let t = d.join("t");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &m, &t);
    assert!(ok, "{err}");
    let (ok, _, err) = zago(&["run"], &m, &t);
    assert!(!ok && err.contains("panicked at src/main.rs:4:9"), "{err}");
    sc.write(&[("app/src/main.rs", "include!(\n    \"g.rs\"\n);\nfn main() {\n    if G == 7 {\n        panic!(\"boom\");\n    }\n}\n")]);
    let (ok, _, err) = zago(&["run"], &m, &t);
    assert!(!ok && err.contains("panicked at src/main.rs:6:9"), "{err}");
    sc.write(&[("app/src/main.rs", "include!(\n    \"g.rs\"\n);\nfn main() {\n    println!(\"{} {}\", G, line!());\n}\n")]);
    let (ok, out, err) = zago(&["run"], &m, &t);
    assert!(ok && out == "7 5\n", "{out}{err}");
    sc.write(&[("app/src/main.rs", "include!(\"g.rs\");\nfn main() {\n    println!(\"{} {}\", G, line!());\n}\n")]);
    let (ok, out, err) = zago(&["run"], &m, &t);
    assert!(ok && out == "7 3\n", "{out}{err}");
}

#[test]
fn check_goes_on_past_a_crate_the_plan_cannot_take() {
    // (without the proc-macro server: a crate that uses a stub's attribute, or whose module tree the stubs' check
    // cannot read, is that crate's error, as one that cannot be expanded is; the crates that use it are not checked,
    // the others are)
    let sc = Scratch::new("check-plan");
    let d = sc.0.clone();
    sc.write(&[
        (
            "app/Cargo.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n[dependencies]\nutil = { path = \"../util\" }\nother = { path = \"../other\" }\n",
        ),
        ("app/src/main.rs", "fn main() {\n    println!(\"{}\", util::one() + other::three());\n}\n"),
        ("util/Cargo.toml", "[package]\nname = \"util\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\npm = { path = \"../pm\" }\n"),
        ("util/src/lib.rs", "#[pm::traced]\npub fn one() -> u32 {\n    1\n}\n"),
        ("other/Cargo.toml", "[package]\nname = \"other\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("other/src/lib.rs", "pub fn three() -> u32 {\n    true\n}\n"),
        ("pm/Cargo.toml", "[package]\nname = \"pm\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[lib]\nproc-macro = true\n"),
        ("pm/src/lib.rs", "extern crate proc_macro;\nuse proc_macro::TokenStream;\n#[proc_macro_attribute]\npub fn traced(_a: TokenStream, i: TokenStream) -> TokenStream {\n    i\n}\n"),
    ]);
    let m = d.join("app/Cargo.toml");
    let t = d.join("t");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &m, &t);
    assert!(ok, "{err}");
    let other = d.join("other/src/lib.rs").display().to_string();
    let rest = [
        format!("error: crate `other`: {other}:2:5: mismatched types: expected `u32`, found `bool`"),
        "warning: crate `app` not checked: its dependency `util` could not be read or expanded".to_string(),
        "error: 2 errors in 2 crates".to_string(),
    ];
    // (a build stops at the plan, as before)
    let (ok, _, err) = zago_macro_stubs(&["build"], &m, &t);
    assert!(!ok && err.contains("`util` uses the attribute `#[traced]` of the proc-macro crate `pm v0.1.0`") && !err.contains("mismatched"), "{err}");
    let (ok, _, err) = zago_macro_stubs(&["check"], &m, &t);
    assert!(!ok && err.contains("error: crate `util`: uses the attribute `#[traced]` of the proc-macro crate `pm v0.1.0`"), "{err}");
    for want in &rest {
        assert!(err.contains(want.as_str()), "missing `{want}`:\n{err}");
    }
    // (a module file that is not there)
    sc.write(&[("util/src/lib.rs", "mod missing;\npub fn one() -> u32 {\n    1\n}\n")]);
    let (ok, _, err) = zago_macro_stubs(&["check"], &m, &t);
    assert!(!ok && err.contains("error: crate `util`: ") && err.contains("missing"), "{err}");
    for want in &rest {
        assert!(err.contains(want.as_str()), "missing `{want}`:\n{err}");
    }
    // (a build script that fails)
    sc.write(&[("util/src/lib.rs", "pub fn one() -> u32 {\n    1\n}\n"), ("util/build.rs", "fn main() {\n    panic!(\"no\");\n}\n")]);
    let (ok, _, err) = zago_macro_stubs(&["build"], &m, &t);
    assert!(!ok && !err.contains("mismatched"), "{err}");
    let (ok, _, err) = zago_macro_stubs(&["check"], &m, &t);
    assert!(!ok && err.contains("error: crate `util`: "), "{err}");
    for want in &rest {
        assert!(err.contains(want.as_str()), "missing `{want}`:\n{err}");
    }
    std::fs::remove_file(d.join("util/build.rs")).unwrap();
    // (with the proc-macro server: a proc-macro crate that does not build; the crates that reach it are not checked)
    sc.write(&[
        ("util/src/lib.rs", "#[pm::traced]\npub fn one() -> u32 {\n    1\n}\n"),
        ("pm/src/lib.rs", "extern crate proc_macro;\nuse proc_macro::TokenStream;\n#[proc_macro_attribute]\npub fn traced(_a: TokenStream, i: TokenStream) -> TokenStream {\n    let x: u8 = \"no\";\n    i\n}\n"),
    ]);
    let (ok, _, err) = zago(&["check"], &m, &t);
    let pm_rest = [
        "error: crate `pm`: ".to_string(),
        rest[0].clone(),
        "warning: crate `util` not checked: its dependency `pm` could not be read or expanded".to_string(),
        "warning: crate `app` not checked".to_string(),
        "error: 2 errors in 2 crates".to_string(),
    ];
    for want in &pm_rest {
        assert!(!ok && err.contains(want.as_str()), "missing `{want}`:\n{err}");
    }
    // (a proc-macro crate whose root cannot be read (not UTF-8), with or without the server)
    std::fs::write(d.join("pm/src/lib.rs"), [0xffu8, 0xfe, 0x0a]).unwrap();
    for zago in [self::zago, zago_macro_stubs] {
        let (ok, _, err) = zago(&["check"], &m, &t);
        for want in &pm_rest {
            assert!(!ok && err.contains(want.as_str()), "missing `{want}`:\n{err}");
        }
    }
}

#[test]
fn errors() {
    let sc = Scratch::new("errors");
    let d = sc.0.clone();
    sc.write(&[
        ("p/Cargo.toml", "[package]\nname = \"p\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n[dependencies]\npm = { path = \"../pm\" }\n"),
        ("p/src/main.rs", "fn main() {}\n"),
        ("pm/Cargo.toml", "[package]\nname = \"pm\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[lib]\nproc-macro = true\n"),
        (
            "pm/src/lib.rs",
            "extern crate proc_macro;\nuse proc_macro::TokenStream;\n#[proc_macro_attribute]\npub fn traced(_a: TokenStream, i: TokenStream) -> TokenStream {\n    i\n}\n#[proc_macro]\npub fn html(i: TokenStream) -> TokenStream {\n    i\n}\n",
        ),
    ]);
    let m = d.join("p/Cargo.toml");
    // A locked build must never create a lockfile.
    let (ok, _, err) = zago(&["build", "--locked"], &m, &d.join("t"));
    assert!(!ok && err.contains("cargo generate-lockfile"), "{err}");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &m, &d.join("t"));
    assert!(ok, "{err}");
    // (without the toolchain's proc-macro server, a proc-macro dependency is a stub: unused, the build goes on; so does
    //  a use in a file the crate does not reach, under a cfg that is off (before or after the attribute), or in a
    //  macro_rules! body nothing calls)
    let zago = zago_macro_stubs;
    let (ok, _, err) = zago(&["build"], &m, &d.join("t"));
    assert!(ok, "{err}");
    sc.write(&[
        ("p/src/unused.rs", "#[pm::traced]\nfn f() {}\n"),
        (
            "p/src/main.rs",
            "#[cfg(any())]\n#[pm::traced]\nfn hidden() {}\n#[pm::traced]\n#[cfg(any())]\nfn hidden2() {}\nmacro_rules! unused {\n    () => {\n        #[pm::traced]\n        fn t() {}\n    };\n}\nfn main() {}\n",
        ),
    ]);
    let (ok, _, err) = zago(&["build"], &m, &d.join("t"));
    assert!(ok, "{err}");
    // (under another name: `use pm::traced as trace;`)
    sc.write(&[("p/src/main.rs", "use pm::traced as trace;\n#[trace]\nfn main() {}\n")]);
    let (ok, _, err) = zago(&["build"], &m, &d.join("t"));
    assert!(!ok && err.contains("the attribute `#[trace]` of the proc-macro crate `pm v0.1.0`"), "{err}");
    // (its attribute used: an error that names mizchi/zust#29, not an attribute dropped)
    sc.write(&[("p/src/main.rs", "#[pm::traced]\nfn main() {}\n")]);
    let (ok, _, err) = zago(&["build"], &m, &d.join("t"));
    assert!(!ok && err.contains("the attribute `#[traced]` of the proc-macro crate `pm v0.1.0`") && err.contains("#29"), "{err}");
    // (a function-like macro: the stub's compile_error!)
    sc.write(&[("p/src/main.rs", "fn main() {\n    pm::html!(<p>);\n}\n")]);
    let (ok, _, err) = zago(&["build"], &m, &d.join("t"));
    assert!(!ok && err.contains("`html!` is a proc macro of `pm`, which cannot run yet (mizchi/zust#29)"), "{err}");
    // (but metadata works)
    let (ok, out, err) = zago(&["metadata"], &m, &d.join("t"));
    assert!(ok && out.contains("\"proc-macro\""), "{err}");
    // (with the server, the proc macros run: `traced` gives the item back, `html!` its input, which is not Rust)
    let zago = self::zago;
    sc.write(&[("p/src/main.rs", "#[pm::traced]\nfn main() {}\n")]);
    let (ok, _, err) = zago(&["build"], &m, &d.join("t"));
    assert!(ok, "{err}");
    sc.write(&[("p/src/main.rs", "fn main() {\n    pm::html!(<p>);\n}\n")]);
    let (ok, _, err) = zago(&["build"], &m, &d.join("t"));
    assert!(!ok && !err.contains("#29"), "{err}");
    // (a target name that is a path: it would put the executable outside the target directory)
    sc.write(&[
        ("q/Cargo.toml", "[package]\nname = \"q\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n[[bin]]\nname = \"../escape\"\npath = \"src/main.rs\"\n"),
        ("q/Cargo.lock", "version = 3\n\n[[package]]\nname = \"q\"\nversion = \"0.1.0\"\n"),
        ("q/src/main.rs", "fn main() {}\n"),
    ]);
    let (ok, _, err) = zago(&["build"], &d.join("q/Cargo.toml"), &d.join("t"));
    assert!(!ok && err.contains("binary name `../escape` is not allowed"), "{err}");
    assert!(!d.join("t/zust/escape").exists() && !d.join("t/escape").exists());
    // (a git dependency is not matched by crates.io's package of the same name and version)
    let crates_io = "registry+https://github.com/rust-lang/crates.io-index";
    sc.write(&[
        ("g/Cargo.toml", "[package]\nname = \"g\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n[dependencies]\nfnv = { git = \"https://example.com/fnv\" }\n"),
        (
            "g/Cargo.lock",
            format!("version = 3\n\n[[package]]\nname = \"fnv\"\nversion = \"1.0.7\"\nsource = \"{crates_io}\"\n\n[[package]]\nname = \"g\"\nversion = \"0.1.0\"\ndependencies = [\"fnv\"]\n").as_str(),
        ),
        ("g/src/main.rs", "fn main() {}\n"),
    ]);
    let (ok, _, err) = zago(&["metadata"], &d.join("g/Cargo.toml"), &d.join("t"));
    assert!(!ok && err.contains("Cargo.lock does not resolve `fnv`"), "{err}");
}

/// Workspace rules, against cargo: members from a glob and an explicit entry (one each), a path dependency inside the
/// workspace that becomes a member without being listed, `default-members`, fields inherited by a member read
/// through `--manifest-path`, `autolib = false`, `required-features`, `default-run`, a lib and a bin of one name, and a
/// feature another member turns on that must not reach a build of `app` alone
#[test]
fn workspace_rules_match_cargo() {
    let sc = Scratch::new("ws-rules");
    sc.write(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/*\", \"crates/util\"]\ndefault-members = [\"crates/app\"]\nresolver = \"2\"\n[workspace.package]\nversion = \"0.3.0\"\nedition = \"2021\"\n",
        ),
        (
            "crates/app/Cargo.toml",
            "[package]\nname = \"app\"\nversion.workspace = true\nedition.workspace = true\ndefault-run = \"app\"\n[dependencies]\nutil = { path = \"../util\" }\nhelper = { path = \"../../helper\" }\n[features]\nextra = []\n[[bin]]\nname = \"app\"\npath = \"src/main.rs\"\n[[bin]]\nname = \"extra\"\npath = \"src/extra.rs\"\nrequired-features = [\"extra\"]\n[[bin]]\nname = \"loudbin\"\npath = \"src/loud.rs\"\nrequired-features = [\"util/loud\"]\n",
        ),
        ("crates/app/src/lib.rs", "pub fn hi() -> String {\n    format!(\"{} {}\", util::word(), helper::n())\n}\n"),
        ("crates/app/src/main.rs", "fn main() {\n    println!(\"app: {}\", app::hi());\n}\n"),
        ("crates/app/src/extra.rs", "fn main() {\n    println!(\"extra: {}\", app::hi());\n}\n"),
        ("crates/app/src/loud.rs", "fn main() {\n    println!(\"loud: {}\", app::hi());\n}\n"),
        ("crates/util/Cargo.toml", "[package]\nname = \"util\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[features]\nloud = []\n"),
        ("crates/util/src/lib.rs", "pub fn word() -> &'static str {\n    if cfg!(feature = \"loud\") { \"LOUD\" } else { \"quiet\" }\n}\n"),
        ("crates/tools/Cargo.toml", "[package]\nname = \"tools\"\nversion = \"0.1.0\"\nedition = \"2021\"\nautolib = false\n[dependencies]\nutil = { path = \"../util\", features = [\"loud\"] }\n"),
        ("crates/tools/src/lib.rs", "compile_error!(\"autolib = false: not a library\");\n"),
        ("crates/tools/src/main.rs", "fn main() {\n    println!(\"tools: {}\", util::word());\n}\n"),
        ("helper/Cargo.toml", "[package]\nname = \"helper\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("helper/src/lib.rs", "pub fn n() -> i32 {\n    7\n}\n"),
    ]);
    let root = sc.0.join("Cargo.toml");
    let t = sc.0.join("target");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &root, &t);
    assert!(ok, "{err}");
    // (metadata from the root and from a member: the graph and the member lists are cargo's)
    // (also with features asked for: a member's feature, and a dependency's, at the virtual root)
    let runs: [(&PathBuf, &[&str]); 4] = [(&root, &[]), (&sc.0.join("crates/app/Cargo.toml"), &[]), (&root, &["--features", "extra"]), (&root, &["--features", "util/loud"])];
    for (m, more) in runs {
        let m = m.clone();
        let mut a = vec!["metadata", "--format-version", "1", "--offline"];
        a.extend(more);
        let (ok, want, err) = cargo(&a, &m, &t);
        assert!(ok, "cargo metadata: {err}");
        let (ok, got, err) = zago(&a, &m, &t);
        assert!(ok, "zago metadata: {err}");
        assert_eq!(graph(&got), graph(&want), "{} {more:?}", m.display());
        let members = |j: &str, k: &str| -> Vec<String> {
            let v: serde_json::Value = serde_json::from_str(j).unwrap();
            let mut x: Vec<String> = v[k].as_array().unwrap().iter().map(|i| i.as_str().unwrap().to_string()).collect();
            x.sort();
            x
        };
        for k in ["workspace_members", "workspace_default_members"] {
            assert_eq!(members(&got, k), members(&want, k), "{k} of {}", m.display());
        }
    }
    // (app alone: `default-run`, and util without the feature that tools turns on)
    let app = sc.0.join("crates/app/Cargo.toml");
    let (ok, out, err) = zago(&["run"], &app, &t);
    assert!(ok, "{err}");
    assert_eq!(out, "app: quiet 7\n");
    // (`required-features`: left out of a default build, an error when asked for by name, built when on)
    let (ok, _, err) = zago(&["build", "--bin", "extra"], &app, &t);
    assert!(!ok && err.contains("required-features"), "{err}");
    let (ok, out, err) = zago(&["run", "--bin", "extra", "--features", "extra"], &app, &t);
    assert!(ok, "{err}");
    assert_eq!(out, "extra: quiet 7\n");
    // (from the virtual root: the default member is selected, and a bare `--features` is its feature)
    let (ok, out, err) = zago(&["run", "--bin", "extra", "--features", "extra"], &root, &t);
    assert!(ok, "{err}");
    assert_eq!(out, "extra: quiet 7\n");
    // (`required-features` of a dependency's feature: `util/loud` is checked on util)
    let (ok, _, err) = zago(&["build", "--bin", "loudbin"], &app, &t);
    assert!(!ok && err.contains("util/loud"), "{err}");
    let (ok, out, err) = zago(&["run", "--bin", "loudbin", "--features", "util/loud"], &app, &t);
    assert!(ok, "{err}");
    assert_eq!(out, "loud: LOUD 7\n");
    // (tools: `autolib = false` builds no library from its src/lib.rs, and its util is loud)
    let (ok, out, err) = zago(&["run"], &sc.0.join("crates/tools/Cargo.toml"), &t);
    assert!(ok, "{err}");
    assert_eq!(out, "tools: LOUD\n");
}

/// The root manifest of a workspace with a package of its own and `default-members` as a glob: commands at the root
/// select the default members (not the root package), as cargo does
#[test]
fn root_package_and_default_members_glob() {
    let sc = Scratch::new("ws-root");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"rootpkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\nmembers = [\"crates/*\"]\ndefault-members = [\"crates/*\"]\n"),
        ("src/main.rs", "fn main() {\n    println!(\"root\");\n}\n"),
        ("crates/a/Cargo.toml", "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\nb = { path = \"../b\" }\n"),
        ("crates/a/src/main.rs", "fn main() {\n    println!(\"a {}\", b::n());\n}\n"),
        ("crates/b/Cargo.toml", "[package]\nname = \"b\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("crates/b/src/lib.rs", "pub fn n() -> i32 {\n    2\n}\n"),
    ]);
    let root = sc.0.join("Cargo.toml");
    let t = sc.0.join("target");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &root, &t);
    assert!(ok, "{err}");
    let a = ["metadata", "--format-version", "1", "--offline"];
    let (ok, want, err) = cargo(&a, &root, &t);
    assert!(ok, "{err}");
    let (ok, got, err) = zago(&a, &root, &t);
    assert!(ok, "{err}");
    let dm = |j: &str| -> Vec<String> {
        let v: serde_json::Value = serde_json::from_str(j).unwrap();
        let mut x: Vec<String> = v["workspace_default_members"].as_array().unwrap().iter().map(|i| i.as_str().unwrap().to_string()).collect();
        x.sort();
        x
    };
    assert_eq!(dm(&got), dm(&want));
    let (ok, out, err) = zago(&["run"], &root, &t);
    assert!(ok, "{err}");
    assert_eq!(out, "a 2\n");
    assert!(!t.join("zust/debug/rootpkg").exists(), "the root package was built");
}

/// `cargo test`'s outcome of each test: name → "ok", "FAILED" or "ignored" (the fixture's names are unique across
/// its test binaries)
fn cargo_outcomes(out: &str) -> std::collections::BTreeMap<String, String> {
    let mut m = std::collections::BTreeMap::new();
    for l in out.lines() {
        let Some(r) = l.strip_prefix("test ") else { continue };
        let Some((name, res)) = r.split_once(" ... ") else { continue };
        let name = name.trim_end_matches(" - should panic").to_string();
        m.insert(name, res.trim().to_string());
    }
    m
}

/// `zago test`'s outcome of each test that ran: name → "ok" / "FAILED" (its lines `PASS [..] (k/n) label name`)
fn zago_outcomes(err: &str) -> std::collections::BTreeMap<String, String> {
    let mut m = std::collections::BTreeMap::new();
    for l in err.lines() {
        let t = l.trim_start();
        let pass = t.starts_with("PASS [");
        if !(pass || t.starts_with("FAIL (") || t.starts_with("TIMEOUT [") || t.starts_with("SIGNAL [")) || !t.contains("] (") {
            continue;
        }
        let name = t.rsplit(' ').next().unwrap().to_string();
        m.insert(name, if pass { "ok" } else { "FAILED" }.to_string());
    }
    m
}

/// `zago test` builds a package's bins as `cargo test` does: only for its integration tests to run
/// (`CARGO_BIN_EXE_`). A bin's unit tests are a test crate of their own, so a package without integration tests gets
/// no bin
#[test]
fn test_builds_bins_only_for_integration_tests() {
    let sc = Scratch::new("test-bins");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"tb\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n"),
        ("Cargo.lock", "version = 4\n\n[[package]]\nname = \"tb\"\nversion = \"0.1.0\"\n"),
        ("src/main.rs", "fn main() {\n    println!(\"hi\");\n}\n\n#[test]\nfn greets() {}\n"),
    ]);
    let m = sc.0.join("Cargo.toml");
    let t = sc.0.join("t");
    let (ok, _, err) = zago(&["test"], &m, &t);
    assert!(ok, "{err}");
    assert_eq!(zago_outcomes(&err).into_keys().collect::<Vec<_>>(), ["greets"], "{err}");
    assert!(!t.join("zust/debug/tb").exists(), "the bin was built:\n{err}");
    // (with an integration test, the bin is built for it)
    sc.write(&[("tests/it.rs", "#[test]\nfn runs() {\n    assert!(std::path::Path::new(env!(\"CARGO_BIN_EXE_tb\")).exists());\n}\n")]);
    let (ok, _, err) = zago(&["test"], &m, &t);
    assert!(ok, "{err}");
    assert_eq!(zago_outcomes(&err).into_keys().collect::<Vec<_>>(), ["greets", "runs"], "{err}");
    assert!(t.join("zust/debug/tb").exists(), "{err}");
}

/// `zago test` runs the same tests as `cargo test`, with the same outcomes: the lib's unit tests (with a
/// dev-dependency, `#[should_panic]` right and wrong, a `Result` test, two ignored), a bin's, and an integration test
/// against the lib and the bin (`CARGO_BIN_EXE_`), from the package's directory. A failing test fails the run (101)
#[test]
fn test_runs_like_cargo_test() {
    let m = fixture("test-pkg/Cargo.toml");
    let (ok, out, _) = cargo(&["test", "--no-fail-fast", "--offline"], &m, &tdir("test-pkg-cargo"));
    assert!(!ok, "the fixture has failing tests");
    let want = cargo_outcomes(&out);
    assert_eq!(want.len(), 13, "{want:?}");
    let o = Command::new(ZAGO).args(["test", "--manifest-path"]).arg(&m).env("CARGO_TARGET_DIR", tdir("test-pkg")).output().unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(101), "{err}");
    let got = zago_outcomes(&err);
    let ran: std::collections::BTreeMap<String, String> = want.iter().filter(|(_, v)| *v != "ignored").map(|(k, v)| (k.clone(), v.clone())).collect();
    assert_eq!(got, ran, "\n{err}");
    // (the ignored ones are listed as such)
    let (ok, listed, _) = run(Command::new(ZAGO).args(["test", "--manifest-path"]).arg(&m).args(["--", "--list"]).env("CARGO_TARGET_DIR", tdir("test-pkg")));
    assert!(ok, "{listed}");
    for (n, _) in want.iter().filter(|(_, v)| *v == "ignored") {
        assert!(listed.contains(&format!("tp (lib): {n} (ignored)")), "{n}:\n{listed}");
    }
    // (the times, for the next run's order)
    let times = std::fs::read_to_string(tdir("test-pkg").join("zust/debug/test-times")).unwrap();
    assert!(times.contains("tp (lib)\ttests::adds\t"), "{times}");
    // (a filter, and one target)
    let (ok, _, err) = zago(&["test", "--lib", "adds"], &m, &tdir("test-pkg"));
    assert!(ok, "{err}");
    assert_eq!(zago_outcomes(&err).into_keys().collect::<Vec<_>>(), ["tests::adds"], "{err}");
    // (cargo's `--tests`: the unit tests too)
    let (_, _, err) = zago(&["test", "--tests", "adds"], &m, &tdir("test-pkg"));
    assert_eq!(zago_outcomes(&err).into_keys().collect::<Vec<_>>(), ["tests::adds"], "{err}");
    // (`--bin x`: that bin's unit tests alone)
    let (ok, _, err) = zago(&["test", "--bin", "tp"], &m, &tdir("test-pkg"));
    assert!(ok, "{err}");
    assert_eq!(zago_outcomes(&err).into_keys().collect::<Vec<_>>(), ["greets"], "{err}");
    let (ok, _, err) = zago(&["test", "--bin", "nope"], &m, &tdir("test-pkg"));
    assert!(!ok && err.contains("no bin target named `nope`"), "{err}");
    // (`--list --ignored`: the ignored ones alone)
    let (ok, listed, _) = run(Command::new(ZAGO).args(["test", "--lib", "--manifest-path"]).arg(&m).args(["--", "--list", "--ignored"]).env("CARGO_TARGET_DIR", tdir("test-pkg")));
    assert!(ok);
    assert!(listed.lines().all(|l| l.ends_with("(ignored)")) && listed.lines().count() == 3, "{listed}");
    // (a test target that does not exist is an error, not a run of nothing)
    let (ok, _, err) = zago(&["test", "--test", "nope"], &m, &tdir("test-pkg"));
    assert!(!ok && err.contains("no test target named `nope`"), "{err}");
}

/// A test that never ends is stopped at `ZAGO_TEST_TIMEOUT`, and fails
#[test]
fn test_timeout() {
    let m = fixture("test-pkg/Cargo.toml");
    let o = Command::new(ZAGO)
        .args(["test", "--lib", "--manifest-path"])
        .arg(&m)
        .args(["--", "--ignored", "--exact", "tests::hangs"])
        .env("CARGO_TARGET_DIR", tdir("test-pkg-timeout"))
        .env("ZAGO_TEST_TIMEOUT", "1")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(101), "{err}");
    assert!(err.contains("TIMEOUT [") && err.contains("tests::hangs"), "{err}");
    // (a test that ends but leaves a process holding its output: it passes, the process is stopped, and the run
    //  does not wait for it)
    let t0 = std::time::Instant::now();
    let o = Command::new(ZAGO)
        .args(["test", "--lib", "--manifest-path"])
        .arg(&m)
        .args(["--", "--ignored", "--exact", "tests::leaves_a_child"])
        .env("CARGO_TARGET_DIR", tdir("test-pkg-timeout"))
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{err}");
    assert!(t0.elapsed() < std::time::Duration::from_secs(20), "{err}");
}

/// The runner speaks libtest's command line: it runs the executables `cargo test` builds as well, with the outcomes
/// cargo's own run gives (libtest checks `#[should_panic]` itself)
#[test]
fn runner_drives_libtest_executables() {
    let m = fixture("test-pkg/Cargo.toml");
    let td = tdir("test-pkg-libtest");
    let (ok, out, err) = cargo(&["test", "--no-run", "--offline", "--message-format=json"], &m, &td);
    assert!(ok, "{err}");
    let mut exes: Vec<zago::test_runner::TestExe> = vec![];
    for l in out.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(l) else { continue };
        if v["reason"] == "compiler-artifact" && v["profile"]["test"] == true {
            if let Some(e) = v["executable"].as_str() {
                exes.push(zago::test_runner::TestExe::new(v["target"]["name"].as_str().unwrap(), e, fixture("test-pkg")));
            }
        }
    }
    assert_eq!(exes.len(), 3, "{out}");
    let s = zago::test_runner::run(&exes, &zago::test_runner::RunOpts::default(), &td.join("test-times")).unwrap();
    let got: std::collections::BTreeMap<String, String> = s.results.iter().map(|r| (r.1.clone(), if r.2 { "ok" } else { "FAILED" }.to_string())).collect();
    let (_, out, _) = cargo(&["test", "--no-fail-fast", "--offline"], &m, &td);
    let want: std::collections::BTreeMap<String, String> = cargo_outcomes(&out).into_iter().filter(|(_, v)| v != "ignored").collect();
    assert_eq!(got, want);
    assert_eq!(s.skipped, 3);
}

/// `test = false` leaves a target's tests out; a `harness = false` target is one test, its own `main`, that passes when
/// it exits with 0 (as `cargo test` runs them). `--test x` builds that test crate alone
#[test]
fn test_flags_like_cargo() {
    let m = fixture("test-flags/Cargo.toml");
    let (ok, out, err) = cargo(&["test", "--offline"], &m, &tdir("test-flags-cargo"));
    assert!(ok, "{out}{err}");
    assert!(out.contains("custom ran") || err.contains("custom ran"), "{out}{err}");
    assert!(!out.contains("never") && !err.contains("this test target is off"), "{out}{err}");
    let t = tdir("test-flags");
    let (ok, _, err) = zago(&["test"], &m, &t);
    assert!(ok, "{err}");
    assert_eq!(zago_outcomes(&err).into_iter().collect::<Vec<_>>(), [("custom".to_string(), "ok".to_string()), ("uses_lib".to_string(), "ok".to_string())], "{err}");
    // (`--test normal`: that test crate alone is built)
    let t2 = tdir("test-flags-one");
    let _ = std::fs::remove_dir_all(&t2);
    let (ok, _, err) = zago(&["test", "--test", "normal"], &m, &t2);
    assert!(ok, "{err}");
    assert_eq!(zago_outcomes(&err).into_keys().collect::<Vec<_>>(), ["uses_lib"], "{err}");
    assert!(!t2.join("zust/debug/custom_test_test.test").exists() && t2.join("zust/debug/normal_test_test.test").exists());
    // (`--test off` names the `test = false` target: it runs, and fails, as under cargo)
    let (ok, _, err) = zago(&["test", "--test", "off"], &m, &t);
    assert!(!ok, "{err}");
    assert_eq!(zago_outcomes(&err).into_iter().collect::<Vec<_>>(), [("never".to_string(), "FAILED".to_string())], "{err}");
    let (ok, out, _) = cargo(&["test", "--offline", "--test", "off"], &m, &tdir("test-flags-cargo"));
    assert!(!ok && out.contains("test never ... FAILED"), "{out}");
}

/// `zago test --target wasm32-unknown-unknown`: each test in a module of its own, under cargo's runner variable;
/// `#[should_panic]` is the runner's to check there (a module starts no child process). The outcomes are `cargo test`'s
/// on the host
#[test]
fn test_wasm32_like_cargo_test() {
    if !Command::new("node").arg("--version").output().is_ok_and(|o| o.status.success()) {
        eprintln!("note: no node: test_wasm32_like_cargo_test skipped");
        return;
    }
    let m = fixture("test-wasm/Cargo.toml");
    let (ok, out, _) = cargo(&["test", "--no-fail-fast", "--offline"], &m, &tdir("test-wasm-cargo"));
    assert!(!ok);
    let want: std::collections::BTreeMap<String, String> = cargo_outcomes(&out).into_iter().filter(|(_, v)| v != "ignored").collect();
    assert_eq!(want.len(), 6, "{want:?}");
    let host = format!("node {}", repo().join("tests/wasm/run.mjs").display());
    let o = Command::new(ZAGO)
        .args(["test", "--target", "wasm32-unknown-unknown", "--manifest-path"])
        .arg(&m)
        .env("CARGO_TARGET_DIR", tdir("test-wasm"))
        .env("CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER", host)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(101), "{err}");
    assert_eq!(zago_outcomes(&err), want, "\n{err}");
}

/// Renamed dependencies (mizchi/zust#249), as cargo builds them: `common = { package = "crypto-common" }` is the library
/// under that name in its dependent alone (in each module: a fn, a type, a trait, `use common::..`, `::common::..`,
/// `pub use common;`), whose features turn on through the name (`common/fancy`); an optional one, `dep:` of a feature
/// of the library's own name, beside a module of that name (spin's `lock_api_crate`); a bin's, from a module of its own;
/// a proc-macro crate's (`macros::traced`); a dev-dependency's, in the lib's unit tests
#[test]
fn renamed_dependencies_run_like_cargo() {
    let sc = Scratch::new("renamed");
    let pkg = |name: &str, more: &str| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{more}");
    sc.write(&[
        ("Cargo.toml", "[workspace]\nmembers = [\"app\", \"dig\"]\nresolver = \"2\"\n"),
        ("crypto-common/Cargo.toml", &pkg("crypto-common", "[features]\nfancy = []\n")),
        (
            "crypto-common/src/lib.rs",
            "pub struct Block(pub u32);\npub fn make(x: u32) -> Block {\n    Block(x * 2)\n}\npub mod inner {\n    pub fn hello() -> &'static str {\n        \"hello\"\n    }\n}\npub trait Tr {\n    fn get(&self) -> u32;\n}\nimpl Tr for Block {\n    fn get(&self) -> u32 {\n        self.0 + 1\n    }\n}\n#[cfg(feature = \"fancy\")]\npub fn fancy() -> &'static str {\n    \"fancy\"\n}\n",
        ),
        ("lock_api/Cargo.toml", &pkg("lock_api", "")),
        (
            "lock_api/src/lib.rs",
            "pub unsafe trait RawMutex {\n    const INIT: Self;\n    fn lock(&self) -> u32;\n}\npub struct Mutex<R: RawMutex, T> {\n    pub raw: R,\n    pub data: T,\n}\nimpl<R: RawMutex, T: Copy> Mutex<R, T> {\n    pub fn get(&self) -> (u32, T) {\n        (self.raw.lock(), self.data)\n    }\n}\n",
        ),
        (
            "spinlike/Cargo.toml",
            &pkg("spinlike", "[dependencies]\nlock_api_crate = { path = \"../lock_api\", package = \"lock_api\", optional = true }\n[features]\ndefault = [\"lock_api\"]\nlock_api = [\"dep:lock_api_crate\"]\n"),
        ),
        (
            "spinlike/src/lib.rs",
            "#[cfg(feature = \"lock_api\")]\npub mod lock_api {\n    pub type Mutex<T> = lock_api_crate::Mutex<crate::Raw, T>;\n    pub fn new<T>(data: T) -> Mutex<T> {\n        lock_api_crate::Mutex { raw: <crate::Raw as lock_api_crate::RawMutex>::INIT, data }\n    }\n}\npub struct Raw(pub u32);\n#[cfg(feature = \"lock_api\")]\nunsafe impl lock_api_crate::RawMutex for Raw {\n    const INIT: Self = Raw(100);\n    fn lock(&self) -> u32 {\n        self.0 + 1\n    }\n}\n",
        ),
        ("toolbox/Cargo.toml", &pkg("toolbox", "")),
        ("toolbox/src/lib.rs", "pub fn twice(x: u32) -> u32 {\n    x * 2\n}\n"),
        ("pm/Cargo.toml", &pkg("pm", "[lib]\nproc-macro = true\n")),
        (
            "pm/src/lib.rs",
            "extern crate proc_macro;\nuse proc_macro::TokenStream;\n#[proc_macro_attribute]\npub fn traced(_a: TokenStream, i: TokenStream) -> TokenStream {\n    i\n}\n#[proc_macro]\npub fn answer(_i: TokenStream) -> TokenStream {\n    \"42u32\".parse().unwrap()\n}\n",
        ),
        (
            "dig/Cargo.toml",
            &pkg(
                "dig",
                "[dependencies]\ncommon = { path = \"../crypto-common\", package = \"crypto-common\" }\nspin = { path = \"../spinlike\", package = \"spinlike\" }\n[dev-dependencies]\ntools = { path = \"../toolbox\", package = \"toolbox\" }\n[features]\ndefault = [\"fancy\"]\nfancy = [\"common/fancy\"]\n",
            ),
        ),
        (
            "dig/src/lib.rs",
            "pub use common;\npub use common::Block;\nmod sub;\npub fn all() -> String {\n    let m = spin::lock_api::new(7u8);\n    format!(\"{} {} {:?} {}\", sub::f(), common::make(1).0, m.get(), common::fancy())\n}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn through_a_renamed_dev_dependency() {\n        assert_eq!(tools::twice(common::make(2).0), 8);\n    }\n}\n",
        ),
        (
            "dig/src/sub.rs",
            "use common::inner::hello;\nuse common::Tr;\npub fn f() -> String {\n    let b: ::common::Block = common::make(3);\n    format!(\"{} {}\", hello(), b.get())\n}\n",
        ),
        (
            "app/Cargo.toml",
            &pkg("app", "[dependencies]\nd = { path = \"../dig\", package = \"dig\" }\ncc = { path = \"../crypto-common\", package = \"crypto-common\" }\nmacros = { path = \"../pm\", package = \"pm\" }\n"),
        ),
        (
            "app/src/main.rs",
            "mod show {\n    use cc::Tr;\n    #[macros::traced]\n    pub fn line() -> String {\n        let b: d::Block = cc::Block(9);\n        format!(\"{} {} {} {} {}\", d::all(), cc::make(5).0, d::common::inner::hello(), b.get(), macros::answer!())\n    }\n}\nfn main() {\n    println!(\"{}\", show::line());\n}\n",
        ),
    ]);
    let root = sc.0.join("Cargo.toml");
    let app = sc.0.join("app/Cargo.toml");
    let t = sc.0.join("target");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &root, &t);
    assert!(ok, "{err}");
    let (ok, want, err) = cargo(&["run", "-q", "--offline"], &app, &t);
    assert!(ok, "cargo run: {err}");
    assert_eq!(want, "hello 7 2 (101, 7) fancy 10 hello 10 42\n");
    let (ok, got, err) = zago(&["run"], &app, &t);
    assert!(ok, "zago run: {err}");
    assert_eq!(got, want);
    // (the workspace zustc is given names them so: `extern=ALIAS=NAME`, in place of the dependency)
    let (ok, _, err) = zago(&["build", "-v"], &app, &t);
    assert!(ok, "{err}");
    let words = |c: &str| -> Vec<String> {
        let l = err.lines().find(|l| l.starts_with(c)).unwrap_or_else(|| panic!("no `{c}` in\n{err}"));
        let mut w: Vec<String> = l.split(' ').skip(3).filter(|w| !w.is_empty() && (!w.contains('=') || w.starts_with("extern="))).map(str::to_string).collect();
        w.sort();
        w
    };
    assert_eq!(words("lib spinlike "), ["extern=lock_api_crate=lock_api"]);
    assert_eq!(words("lib dig "), ["extern=common=crypto_common", "extern=spin=spinlike"]);
    assert_eq!(words("bin app "), ["extern=cc=crypto_common", "extern=d=dig", "extern=macros=pm"]);
    // (the lib's unit tests, with the dev-dependency under its name)
    let dig = sc.0.join("dig/Cargo.toml");
    let (ok, out, err) = cargo(&["test", "--offline", "--lib"], &dig, &t);
    assert!(ok, "cargo test: {err}");
    let (ok, _, err) = zago(&["test", "--lib"], &dig, &t);
    assert!(ok, "zago test: {err}");
    assert_eq!(zago_outcomes(&err), cargo_outcomes(&out), "{err}");
}

#[test]
fn multiple_versions_of_a_library_run_like_cargo() {
    let sc = Scratch::new("library-versions");
    sc.write(&[
        ("Cargo.toml", r#"[package]
name = "app"
version = "0.1.0"
edition = "2021"

[workspace]
exclude = ["legacy", "current", "bridge"]

[dependencies]
old = { package = "shared", path = "legacy" }
new = { package = "shared", path = "current" }
bridge = { path = "bridge" }
"#),
        ("legacy/Cargo.toml", "[package]\nname = \"shared\"\nversion = \"1.0.0\"\nedition = \"2021\"\n"),
        ("current/Cargo.toml", "[package]\nname = \"shared\"\nversion = \"2.0.0\"\nedition = \"2021\"\n"),
        ("bridge/Cargo.toml", "[package]\nname = \"bridge\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\nshared = { path = \"../current\" }\n"),
        ("legacy/src/lib.rs", r#"pub struct Record(pub u8);
pub fn label(value: Record) -> String {
    format!("{} old {}", env!("CARGO_CRATE_NAME"), value.0)
}
"#),
        ("current/src/lib.rs", r#"pub struct Record(pub &'static str);
pub fn label(value: Record) -> String {
    format!("{} new {}", env!("CARGO_CRATE_NAME"), value.0)
}
"#),
        ("bridge/src/lib.rs", "pub fn record() -> shared::Record { shared::Record(\"bridge\") }\n"),
        ("src/main.rs", r#"fn main() {
    println!("{}", old::label(old::Record(3)));
    println!("{}", new::label(new::Record("app")));
    println!("{}", new::label(bridge::record()));
}
"#),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let target = sc.0.join("target");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &manifest, &target);
    assert!(ok, "{err}");
    let (ok, want, err) = cargo(&["run", "--offline", "-q"], &manifest, &target);
    assert!(ok, "cargo run: {err}");
    assert_eq!(want, "shared old 3\nshared new app\nshared new bridge\n");
    let (ok, got, err) = zago(&["run", "-v"], &manifest, &target);
    assert!(ok, "zago run: {err}");
    assert_eq!(got, want);
}

#[test]
fn multiple_versions_of_a_proc_macro_run_like_cargo() {
    let sc = Scratch::new("versioned-proc-macro");
    let package = |v| format!("[package]\nname = \"probe\"\nversion = \"{v}.0.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n");
    let source = |v| format!("extern crate proc_macro;\nuse proc_macro::TokenStream;\n#[proc_macro]\npub fn value(_: TokenStream) -> TokenStream {{ \"{v}\".parse().unwrap() }}\n");
    sc.write(&[
        ("Cargo.toml", r#"[package]
name = "app"
version = "0.1.0"
edition = "2024"

[workspace]
exclude = ["old", "new", "facade"]

[dependencies]
old = { package = "probe", path = "old" }
new = { package = "probe", path = "new" }
facade = { path = "facade" }
"#),
        ("src/main.rs", "fn main() { println!(\"{} {} {}\", old::value!(), new::value!(), facade::value!()); }\n"),
        ("old/Cargo.toml", &package(1)),
        ("new/Cargo.toml", &package(2)),
        ("old/src/lib.rs", &source(1)),
        ("new/src/lib.rs", &source(2)),
        ("facade/Cargo.toml", "[package]\nname = \"facade\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nprobe = { path = \"../new\" }\n"),
        ("facade/src/lib.rs", "pub use probe::value;\n"),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let cargo_target = sc.0.join("cargo");
    let zust_target = sc.0.join("zust");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &manifest, &cargo_target);
    assert!(ok, "{err}");
    let (ok, expected, err) = cargo(&["run", "-q", "--offline"], &manifest, &cargo_target);
    assert!(ok, "{err}");
    assert_eq!(expected, "1 2 2\n");
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        let (ok, actual, err) = zago_no_server(&["run", "--proc-macro-compiler", "zustc"], &manifest, &zust_target);
        assert!(ok, "{err}");
        assert_eq!(actual, expected);
    }
    if zust_core::pm::server_path().is_some() {
        let (ok, actual, err) = zago(&["run", "--proc-macro-compiler", "rustc"], &manifest, &zust_target);
        assert!(ok, "{err}");
        assert_eq!(actual, expected);
    }
}

/// Proc macros a library re-exports, through that library under another name: `pub use pm::{answer, Describe};` in
/// facade, and `f = { package = "facade" }` in the bin, which derives `f::Describe` and, imported, `Describe`, and calls
/// `f::answer!()` beside a `macro_rules! answer` of its own (which a bare `answer!()` calls)
#[test]
fn proc_macro_through_a_renamed_library_runs_like_cargo() {
    let sc = Scratch::new("renamed-facade");
    let pkg = |name: &str, more: &str| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{more}");
    sc.write(&[
        ("pm/Cargo.toml", &pkg("pm", "[lib]\nproc-macro = true\n")),
        (
            "pm/src/lib.rs",
            "extern crate proc_macro;\nuse proc_macro::{TokenStream, TokenTree};\n#[proc_macro_derive(Describe)]\npub fn describe(i: TokenStream) -> TokenStream {\n    let mut it = i.into_iter();\n    let mut name = String::new();\n    while let Some(t) = it.next() {\n        if matches!(&t, TokenTree::Ident(x) if x.to_string() == \"struct\") {\n            if let Some(TokenTree::Ident(n)) = it.next() {\n                name = n.to_string();\n            }\n            break;\n        }\n    }\n    format!(\"impl {name} {{ pub fn describe() -> &'static str {{ \\\"{name}\\\" }} }}\").parse().unwrap()\n}\n#[proc_macro]\npub fn answer(_i: TokenStream) -> TokenStream {\n    \"42u32\".parse().unwrap()\n}\n",
        ),
        ("facade/Cargo.toml", &pkg("facade", "[dependencies]\npm = { path = \"../pm\" }\n")),
        ("facade/src/lib.rs", "pub use pm::{answer, Describe};\n"),
        ("app/Cargo.toml", &pkg("app", "[workspace]\n[dependencies]\nf = { path = \"../facade\", package = \"facade\" }\n")),
        (
            "app/src/main.rs",
            "macro_rules! answer {\n    () => {\n        0u32\n    };\n}\nmod shapes {\n    use f::Describe;\n    #[derive(Describe)]\n    pub struct Line;\n}\n#[derive(f::Describe)]\nstruct Point;\nfn main() {\n    println!(\"{} {} {} {}\", Point::describe(), shapes::Line::describe(), f::answer!(), answer!());\n}\n",
        ),
    ]);
    let app = sc.0.join("app/Cargo.toml");
    let t = sc.0.join("target");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &app, &t);
    assert!(ok, "{err}");
    let (ok, want, err) = cargo(&["run", "-q", "--offline"], &app, &t);
    assert!(ok, "cargo run: {err}");
    assert_eq!(want, "Point Line 42 0\n");
    let (ok, got, err) = zago(&["run"], &app, &t);
    assert!(ok, "zago run: {err}");
    assert_eq!(got, want);
}

/// Two libraries re-exporting proc macros of one name, each under another name, one of them under the other's own
/// name: `f = { package = "facade" }` (pm_a's `answer!`) and `g = { package = "f" }` (pm_b's). `f::answer!()` is
/// facade's and `g::answer!()` the crate f's, whatever order the names are given in
#[test]
fn proc_macros_through_libraries_renamed_to_each_others_names_run_like_cargo() {
    let sc = Scratch::new("renamed-swap");
    let pkg = |name: &str, more: &str| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{more}");
    let pm = |v: u32| format!("extern crate proc_macro;\nuse proc_macro::TokenStream;\n#[proc_macro]\npub fn answer(_i: TokenStream) -> TokenStream {{\n    \"{v}u32\".parse().unwrap()\n}}\n");
    sc.write(&[
        ("pm_a/Cargo.toml", &pkg("pm_a", "[lib]\nproc-macro = true\n")),
        ("pm_a/src/lib.rs", &pm(1)),
        ("pm_b/Cargo.toml", &pkg("pm_b", "[lib]\nproc-macro = true\n")),
        ("pm_b/src/lib.rs", &pm(2)),
        ("facade/Cargo.toml", &pkg("facade", "[dependencies]\npm_a = { path = \"../pm_a\" }\n")),
        ("facade/src/lib.rs", "pub use pm_a::answer;\n"),
        ("f/Cargo.toml", &pkg("f", "[dependencies]\npm_b = { path = \"../pm_b\" }\n")),
        ("f/src/lib.rs", "pub use pm_b::answer;\n"),
        (
            "app/Cargo.toml",
            &pkg("app", "[workspace]\n[dependencies]\nf = { path = \"../facade\", package = \"facade\" }\ng = { path = \"../f\", package = \"f\" }\n"),
        ),
        ("app/src/main.rs", "fn main() {\n    println!(\"{} {}\", f::answer!(), g::answer!());\n}\n"),
    ]);
    let app = sc.0.join("app/Cargo.toml");
    let t = sc.0.join("target");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &app, &t);
    assert!(ok, "{err}");
    let (ok, want, err) = cargo(&["run", "-q", "--offline"], &app, &t);
    assert!(ok, "cargo run: {err}");
    assert_eq!(want, "1 2\n");
    let (ok, got, err) = zago(&["run"], &app, &t);
    assert!(ok, "zago run: {err}");
    assert_eq!(got, want);
    // (each under the other's name: `f` is facade, `facade` the crate f)
    sc.write(&[
        (
            "app/Cargo.toml",
            &pkg("app", "[workspace]\n[dependencies]\nf = { path = \"../facade\", package = \"facade\" }\nfacade = { path = \"../f\", package = \"f\" }\n"),
        ),
        ("app/src/main.rs", "fn main() {\n    println!(\"{} {}\", f::answer!(), facade::answer!());\n}\n"),
    ]);
    let (ok, want, err) = cargo(&["run", "-q", "--offline"], &app, &t);
    assert!(ok, "cargo run: {err}");
    assert_eq!(want, "1 2\n");
    let (ok, got, err) = zago(&["run"], &app, &t);
    assert!(ok, "zago run: {err}");
    assert_eq!(got, want);
}

/// Two proc-macro dependencies, each under the other's name: `pm_b = { package = "pm_a" }` and `pm_a = { package =
/// "pm_b" }`, both with an `answer!`. A path from `pm_a` is the crate pm_b's, and one from `pm_b` pm_a's, whatever order
/// they are in
#[test]
fn proc_macro_dependencies_renamed_to_each_others_names_run_like_cargo() {
    let sc = Scratch::new("renamed-pm-swap");
    let pkg = |name: &str, more: &str| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{more}");
    let pm = |v: u32| format!("extern crate proc_macro;\nuse proc_macro::TokenStream;\n#[proc_macro]\npub fn answer(_i: TokenStream) -> TokenStream {{\n    \"{v}u32\".parse().unwrap()\n}}\n");
    sc.write(&[
        ("pm_a/Cargo.toml", &pkg("pm_a", "[lib]\nproc-macro = true\n")),
        ("pm_a/src/lib.rs", &pm(1)),
        ("pm_b/Cargo.toml", &pkg("pm_b", "[lib]\nproc-macro = true\n")),
        ("pm_b/src/lib.rs", &pm(2)),
        (
            "app/Cargo.toml",
            &pkg("app", "[workspace]\n[dependencies]\npm_b = { path = \"../pm_a\", package = \"pm_a\" }\npm_a = { path = \"../pm_b\", package = \"pm_b\" }\n"),
        ),
        ("app/src/main.rs", "fn main() {\n    println!(\"{} {}\", pm_a::answer!(), pm_b::answer!());\n}\n"),
    ]);
    let app = sc.0.join("app/Cargo.toml");
    let t = sc.0.join("target");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &app, &t);
    assert!(ok, "{err}");
    let (ok, want, err) = cargo(&["run", "-q", "--offline"], &app, &t);
    assert!(ok, "cargo run: {err}");
    assert_eq!(want, "2 1\n");
    let (ok, got, err) = zago(&["run"], &app, &t);
    assert!(ok, "zago run: {err}");
    assert_eq!(got, want);
}

#[test]
fn an_edit_of_a_reference_impls_header_in_a_library_reaches_its_callers() {
    // (a method of `impl Raise<..> for &u32` is `u32::__ref_raise`, and its callers name `raise`: their keys hold its
    // signature (#2198). After an edit of the impl's header in the library, the build calls the new impl, from the
    // library's fn and from the app's main, and a check of an edit that makes the call an error finds it, after a
    // build as after a check)
    let sc = Scratch::new("ref-impl-header");
    let d = sc.0.clone();
    let lib = |ty: &str, body: &str, arg: &str| {
        format!(
            "pub trait Raise<R> {{\n    fn raise(self, r: R) -> u32;\n}}\n\nimpl<'a> Raise<{ty}> for &'a u32 {{\n    fn raise(self, r: {ty}) -> u32 {{\n        *self + {body}\n    }}\n}}\n\npub fn run() -> u32 {{\n    let x = 5u32;\n    (&x).raise({arg})\n}}\n"
        )
    };
    let main = |arg: &str| format!("use util::Raise;\n\nfn main() {{\n    let x = 5u32;\n    println!(\"{{}} {{}}\", (&x).raise({arg}), util::run());\n}}\n");
    sc.write(&[
        ("app/Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n[dependencies]\nutil = { path = \"../util\" }\n"),
        ("app/src/main.rs", &main("Default::default()")),
        ("util/Cargo.toml", "[package]\nname = \"util\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("util/src/lib.rs", &lib("u32", "r + 1000", "Default::default()")),
    ]);
    let m = d.join("app/Cargo.toml");
    let t = d.join("t");
    let (ok, _, err) = cargo(&["generate-lockfile", "--offline"], &m, &t);
    assert!(ok, "{err}");
    for release in [false, true] {
        let args: &[&str] = if release { &["run", "-r"] } else { &["run"] };
        sc.write(&[("util/src/lib.rs", &lib("u32", "r + 1000", "Default::default()"))]);
        let (ok, out, err) = zago(args, &m, &t);
        assert!(ok && out == "1005 1005\n", "{out}{err}");
        sc.write(&[("util/src/lib.rs", &lib("String", "r.len() as u32 + 3000", "Default::default()"))]);
        let (ok, out, err) = zago(args, &m, &t);
        assert!(ok && out == "3005 3005\n", "{out}{err}");
    }
    // (rustc: E0308, `3u16` for the impl's `u8`)
    let file = d.join("util/src/lib.rs").display().to_string();
    let want = format!("error: crate `util`: {file}:13:16: mismatched types: expected `u8`, found `u16`");
    for first in ["run", "check"] {
        sc.write(&[("app/src/main.rs", &main("3u16")), ("util/src/lib.rs", &lib("u16", "r as u32 + 1000", "3u16"))]);
        let (ok, out, err) = zago(&[first], &m, &t);
        assert!(ok, "{out}{err}");
        sc.write(&[("util/src/lib.rs", &lib("u8", "r as u32 + 1000", "3u16"))]);
        let (ok, _, err) = zago(&["check"], &m, &t);
        assert!(!ok && err.contains(&want), "{err}");
        let (ok, _, err) = zago(&["build"], &m, &t);
        assert!(!ok && err.contains(&want), "{err}");
    }
}

#[test]
fn futures_join_all_and_stream_collect_use_their_selected_item_types() {
    let project = Scratch::new("futures-join-all-collect");
    project.write(&[
        ("Cargo.toml", r#"[package]
name = "futures-join-all-collect"
version = "0.1.0"
edition = "2024"
[dependencies]
futures = "=0.3.34"
[workspace]
"#),
        ("src/main.rs", r#"
use futures::executor::block_on;
use futures::future::join_all;
use futures::stream::{self, StreamExt};
use std::task::Poll;

async fn request(id: u32) -> Result<String, String> {
    if id % 5 == 0 {
        Err(format!("request {id} failed"))
    } else {
        Ok(format!("response {id}"))
    }
}

fn tally(count: u32) -> (usize, usize) {
    let results = block_on(join_all((1..=count).map(request)));
    let ok = results.iter().filter(|result| result.is_ok()).count();
    (ok, results.len() - ok)
}

#[derive(Clone, Copy, Debug)]
struct Wrapped<T>(T);

fn main() {
    println!("{:?} {:?}", tally(10), tally(40));
    let values: Vec<String> = block_on(stream::iter(vec!["a".to_string(), "b".to_string()]).collect());
    println!("{values:?}");
    let mut items = 1u32..=3;
    let values: Vec<_> = block_on(stream::poll_fn(|_| Poll::Ready(items.next())).collect());
    println!("{values:?}");
    block_on(async {
        let mut items = 4u32..=6;
        let values: Vec<_> = stream::poll_fn(|_| Poll::Ready(items.next())).collect().await;
        println!("{values:?}");
    });
    let source = [Wrapped(7u32), Wrapped(8)];
    let mut items = source.iter();
    let copied: Vec<Wrapped<_>> = block_on(stream::poll_fn(|_| Poll::Ready(items.next())).collect());
    println!("{copied:?}");
}
"#),
    ]);
    let manifest = project.0.join("Cargo.toml");
    std::fs::copy(repo().join("cratebench/survey/Cargo.lock"), project.0.join("Cargo.lock")).unwrap();
    let (ok, _, err) = cargo(&["fetch"], &manifest, &project.0.join("cargo"));
    assert!(ok, "cargo fetch: {err}");
    let (ok, actual, err) = zago(&["run", "--offline", "-j1"], &manifest, &project.0.join("zust"));
    assert!(ok, "{err}");
    assert_eq!(actual, "(8, 2) (32, 8)\n[\"a\", \"b\"]\n[1, 2, 3]\n[4, 5, 6]\n[Wrapped(7), Wrapped(8)]\n");

    project.write(&[("src/bin/ambiguous.rs", r#"
use futures::{executor::block_on, stream::{self, StreamExt}};
use std::task::Poll;

fn main() {
    let input = [1u32, 2, 3];
    let mut items = input.iter();
    let values: Vec<_> = block_on(stream::poll_fn(|_| Poll::Ready(items.next())).collect());
    println!("{values:?}");
}
"#)]);
    let (ok, _, err) = zago(&["check", "--bin", "ambiguous", "--offline", "-j1"], &manifest, &project.0.join("zust"));
    assert!(!ok && err.contains("cannot infer type parameter `C`"), "{err}");
}

#[test]
fn futures_try_collect_infers_item_and_error_types() {
    let project = Scratch::new("futures-try-collect");
    project.write(&[
        ("Cargo.toml", r#"[package]
name = "futures-try-collect"
version = "0.1.0"
edition = "2024"
[dependencies]
futures = "=0.3.34"
[workspace]
"#),
        ("src/main.rs", r#"
use futures::executor::block_on;
use futures::stream::{self, StreamExt, TryStreamExt};

async fn request(id: u32) -> Result<String, String> {
    Ok(format!("r{id}"))
}

fn main() {
    let collected: Result<Vec<String>, String> = block_on(
        stream::iter(vec![Ok::<_, String>("x".to_string()), Ok("y".to_string())]).try_collect::<Vec<_>>()
    );
    println!("{collected:?}");

    let failed = block_on(
        stream::iter(vec![Ok("x".to_string()), Err("broken".to_string())]).try_collect::<Vec<_>>()
    );
    println!("{failed:?}");

    block_on(async {
        let partial: Result<Vec<_>, _> = stream::iter(1..=2u32).then(request).try_collect().await;
        println!("{partial:?}");
    });
}
"#),
    ]);
    let manifest = project.0.join("Cargo.toml");
    std::fs::copy(repo().join("cratebench/survey/Cargo.lock"), project.0.join("Cargo.lock")).unwrap();
    let (ok, _, err) = cargo(&["fetch"], &manifest, &project.0.join("cargo"));
    assert!(ok, "cargo fetch: {err}");
    let (ok, actual, err) = zago(&["run", "--offline", "-j1"], &manifest, &project.0.join("zust"));
    assert!(ok, "{err}");
    assert_eq!(actual, "Ok([\"x\", \"y\"])\nErr(\"broken\")\nOk([\"r1\", \"r2\"])\n");
}

#[test]
fn first_build_prepares_a_missing_or_stale_lock_offline() {
    let project = Scratch::new("first-build");
    project.write(&[
        ("Cargo.toml", "[workspace]\n[package]\nname='first'\nversion='0.1.0'\nedition='2021'\n"),
        ("src/main.rs", "fn main() { println!(\"first\"); }"),
    ]);
    let manifest = project.0.join("Cargo.toml");
    let lock = project.0.join("Cargo.lock");
    let target = project.0.join("out");
    for flag in ["--locked", "--frozen"] {
        let (ok, _, err) = zago(&["build", flag], &manifest, &target);
        assert!(!ok && !lock.exists() && err.contains("no Cargo.lock"), "{err}");
    }
    let (ok, out, err) = zago(&["run", "--offline"], &manifest, &target);
    assert!(ok && err.contains("Running `cargo generate-lockfile`") && lock.exists(), "{err}");
    assert_eq!(out, "first\n");
    project.write(&[
        ("Cargo.toml", "[workspace]\n[package]\nname='first'\nversion='0.1.0'\nedition='2021'\n[dependencies]\nlocal={path='local'}\n"),
        ("local/Cargo.toml", "[package]\nname='local'\nversion='0.1.0'\n"),
        ("local/src/lib.rs", "pub fn value() -> u32 { 42 }"),
        ("src/main.rs", "fn main() { println!(\"{}\", local::value()); }"),
    ]);
    let (ok, out, err) = zago(&["run", "--offline"], &manifest, &target);
    assert!(ok && err.contains("Running `cargo fetch`"), "{err}");
    assert_eq!(out, "42\n");
    let (ok, _, err) = zago(&["build", "--frozen"], &manifest, &target);
    assert!(ok && !err.contains("Running `cargo"), "{err}");
}

#[test]
fn doc_tests_match_cargo() {
    let project = Scratch::new("doc-tests");
    project.write(&[
        ("Cargo.toml", "[workspace]\n[package]\nname='sample'\nversion='0.1.0'\nedition='2024'\n"),
        ("src/lib.rs", r##"//! ```
//! assert_eq!(sample::answer(),42);
//! ```
/// ```rust
/// # let x = 42;
/// assert_eq!(x, sample::answer());
/// ```
/// ```ignore
/// invalid();
/// ```
/// ```no_run
/// panic!("never");
/// ```
/// ```should_panic
/// panic!("ok");
/// ```
/// ```compile_fail
/// let x: i32 = "a";
/// ```
/// ```edition2021
/// fn main() { assert!(true); }
/// ```
pub fn answer() -> i32 { 42 }
#[cfg(any())]
/// ```
/// panic!("cfg");
/// ```
pub fn hidden() {}
#[doc = "```\nassert!(true);\n```"]
pub fn bar() {}
#[doc = include_str!("../README.md")]
pub fn imported() {}
/// ```test_harness
/// #[test] fn passes(){assert!(true);}
/// ```
pub fn harness(){}
/// ```
/// assert_eq!(sample::answer(), 44);
/// ```
pub fn wrong() {}
/// ```
/// let n = "4".parse::<i32>()?;
/// assert_eq!(n, 4);
/// # Ok::<(), std::num::ParseIntError>(())
/// ```
pub fn fallible() {}
"##),
        ("README.md", "Example\n\n```\nassert!(true);\n```\n"),
    ]);
    let run = |tool: &str, args: &[&str]| {
        let output = Command::new(tool).args(["test", "--offline"]).args(args).current_dir(&project.0).output().unwrap();
        let out = String::from_utf8_lossy(&output.stdout);
        let err = String::from_utf8_lossy(&output.stderr);
        assert!(matches!(output.status.code(), Some(0 | 101)), "{out}\n{err}");
        (output.status.code(), cargo_outcomes(&out))
    };
    let expected = run("cargo", &["--doc"]);
    assert_eq!(expected.0, Some(101));
    assert_eq!(expected.1.len(), 12);
    assert_eq!(run(ZAGO, &["--doc"]), expected);
    assert_eq!(run(ZAGO, &[]), expected);
    let exact = ["--doc", "--", "src/lib.rs - answer (line 4)", "--exact"];
    let one = run(ZAGO, &exact);
    assert_eq!(one.1.len(), 1);
    assert_eq!(one.0, Some(0));
    assert_eq!(one.1.get(exact[2]), expected.1.get(exact[2]));
    assert_eq!(run(ZAGO, &["--doc", "--", "--skip", "wrong"]).0, Some(0));
    assert_eq!(run(ZAGO, &["--lib"]).0, Some(0));
    project.write(&[("Cargo.toml", "[workspace]\n[package]\nname='sample'\nversion='0.1.0'\nedition='2024'\n[lib]\ndoctest=false\n")]);
    assert_eq!(run(ZAGO, &[]).0, Some(0));
}

#[test]
fn shared_derive_helpers_survive_until_the_last_derive() {
    let sc = Scratch::new("shared-derive-helpers");
    sc.write(&[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\npm = { path = \"pm\" }\n[workspace]\n"),
        ("src/main.rs", r#"
use pm::*;
#[derive(First)]
#[derive(Second)]
#[route(test)]
struct Item;
fn main() { println!("{}", FIRST + SECOND); }
"#),
        ("pm/Cargo.toml", "[package]\nname = \"pm\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[lib]\nproc-macro = true\n"),
        ("pm/build.rs", r#"fn main() { println!("cargo:rustc-cfg=host_mode"); }"#),
        ("pm/src/lib.rs", r#"
extern crate proc_macro;
use proc_macro::TokenStream;
#[cfg(host_mode)]
#[proc_macro_derive(First, attributes(route))]
pub fn first(input: TokenStream) -> TokenStream {
    assert!(input.to_string().contains("route"));
    "const FIRST: u32 = 20;".parse().unwrap()
}
#[cfg(host_mode)]
#[proc_macro_derive(Second, attributes(route))]
pub fn second(input: TokenStream) -> TokenStream {
    assert!(input.to_string().contains("route"));
    "const SECOND: u32 = 22;".parse().unwrap()
}
#[proc_macro_attribute]
pub fn route(_: TokenStream, _: TokenStream) -> TokenStream { panic!("unexpected expansion") }
"#),
    ]);
    let manifest = sc.0.join("Cargo.toml");
    let (ok, output, err) = zago(&["run", "--proc-macro-compiler", "rustc"], &manifest, &sc.0.join("target"));
    assert!(ok, "{err}");
    assert_eq!(output, "42\n");
}

#[test]
fn a_comments_mod_in_a_hoisted_item_does_not_bring_a_dependencys_root_imports_into_the_crate() {
    // (a fn-body `const` is hoisted with its doc comment, here der's `/// 2000-03-01 (mod 400 year, ..)`: the word is
    // not a module to flatten, and flattening the joined text once more read fs's root `use core::fmt::Result` as d's,
    // its bare `Result<usize, Error>` then `fmt::Result` (rustc, cargo: `2 11017`))
    let sc = Scratch::new("hoisted-mod-comment");
    sc.write(&[
        ("app/Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n[dependencies]\nd = { path = \"../d\" }\n"),
        ("app/src/main.rs", r#"use d::EncodeValue;

fn main() {
    let a = d::AnyRef { value: &[1, 2] };
    println!("{} {}", a.value_len().unwrap(), d::days().unwrap());
}
"#),
        ("d/Cargo.toml", "[package]\nname = \"d\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\nfs = { path = \"../fs\" }\n"),
        ("d/src/lib.rs", r#"#[derive(Debug)]
pub struct Error;

pub trait EncodeValue {
    fn value_len(&self) -> Result<usize, Error>;
}

pub struct AnyRef<'a> {
    pub value: &'a [u8],
}

impl EncodeValue for AnyRef<'_> {
    fn value_len(&self) -> Result<usize, Error> {
        Ok(self.value.len())
    }
}

pub fn bits<F: fs::Flags>(s: fs::FlagSet<F>) -> F::Type {
    s.bits()
}

pub fn days() -> Result<i64, Error> {
    /// 2000-03-01 (mod 400 year, immediately after Feb 29)
    const LEAPOCH: i64 = 11017;
    Ok(LEAPOCH)
}
"#),
        ("fs/Cargo.toml", "[package]\nname = \"fs\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("fs/src/lib.rs", r#"use core::fmt::{Debug, Formatter, Result};

pub trait Flags: Copy {
    type Type: Copy + Debug;
}

#[derive(Copy, Clone)]
pub struct FlagSet<F: Flags>(F::Type);

impl<F: Flags> FlagSet<F> {
    pub fn bits(self) -> F::Type {
        self.0
    }
}

impl<F: Flags> Debug for FlagSet<F> {
    fn fmt(&self, f: &mut Formatter) -> Result {
        write!(f, "{:?}", self.0)
    }
}
"#),
    ]);
    let (ok, out, err) = zago(&["run", "-q"], &sc.0.join("app/Cargo.toml"), &sc.0.join("t"));
    assert!(ok && out == "2 11017\n", "{out}{err}");
}

// Files written in the same timestamp tick cannot be used for the
// shortcut. Whole-second timestamps get the longer, two-second guard.
#[cfg(target_os = "linux")]
fn wait_for_plan(profile: &Path, build: impl Fn()) {
    let started = std::time::Instant::now();
    loop {
        std::thread::sleep(std::time::Duration::from_millis(50));
        build();
        if profile.join(".zago-build-inputs").is_file() {
            return;
        }
        assert!(started.elapsed().as_secs() < 4, "unchanged build did not keep its inputs");
    }
}

/// Validate the CLI shortcut with the usual resolver and build cache in
/// place, including multiple target selections sharing a profile.
#[cfg(target_os = "linux")]
#[test]
fn unchanged_plan_rechecks_inputs_and_publication() {
    let project = Scratch::new("unchanged-plan");
    let toml = "[workspace]\n[package]\nname = \"unchanged\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[features]\nalt = []\n";
    project.write(&[
        ("Cargo.toml", toml),
        ("src/main.rs", "mod value; fn main() { println!(\"{}\", value::read()); }"),
        ("src/value.rs", "#[cfg(feature=\"alt\")] pub fn read() -> u32 { 3 }\n#[cfg(not(feature=\"alt\"))] pub fn read() -> u32 { 1 }"),
    ]);
    let target = project.0.join("target");
    let profile = target.join("zust/debug");
    let exe = profile.join("unchanged");
    let stamp = profile.join(".zago-build-inputs");
    let build = |args: &[&str]| {
        run(Command::new(ZAGO).arg("build").arg("--offline").args(args)
            .current_dir(&project.0)
            .env("CARGO_TARGET_DIR", &target).env_remove("ZUST_STORE").env_remove("ZUSTC_NO_STAMP"))
    };
    let expect = |args: &[&str], want: &str| {
        let (ok, _, err) = build(args);
        assert!(ok, "{err}");
        let (ok, out, err) = run(&mut Command::new(&exe));
        assert!(ok, "{err}");
        assert_eq!(out.trim(), want);
    };
    expect(&[], "1");
    wait_for_plan(&profile, || expect(&[], "1"));
    let bytes = std::fs::read(&stamp).unwrap();
    let saved = std::fs::metadata(&stamp).unwrap().modified().unwrap();
    expect(&[], "1");
    assert_eq!(std::fs::metadata(&stamp).unwrap().modified().unwrap(), saved);

    // A truncated or damaged snapshot takes the ordinary build path.
    std::fs::write(&stamp, &bytes[..bytes.len() / 2]).unwrap();
    expect(&[], "1");
    std::fs::write(&stamp, &bytes).unwrap();
    std::fs::remove_file(&exe).unwrap();
    expect(&[], "1");
    expect(&["--features", "alt"], "3");
    expect(&[], "1");
    project.write(&[("src/value.rs", "pub fn read() -> u32 { 2 }")]);
    expect(&[], "2");
    wait_for_plan(&profile, || expect(&[], "2"));
    // A previously absent module file changes resolution.
    project.write(&[("src/value/mod.rs", "pub fn read() -> u32 { 4 }")]);
    assert!(!build(&[]).0);
    std::fs::remove_file(project.0.join("src/value/mod.rs")).unwrap();
    expect(&[], "2");
    project.write(&[("Cargo.toml", "[workspace]\n[package]\nname = []")]);
    assert!(!build(&[]).0);
    project.write(&[("Cargo.toml", toml), ("src/main.rs", "fn main() { let _: u8 = false; }")]);
    assert!(!build(&[]).0);
}

#[cfg(target_os = "linux")]
#[test]
fn unchanged_plan_observes_environment_and_new_targets() {
    let project = Scratch::new("unchanged-plan-env");
    project.write(&[
        ("Cargo.toml", "[workspace]\n[package]\nname = \"showenv\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("src/main.rs", "fn main() { println!(\"{}\", env!(\"PLAN_TEST_VALUE\")); }"),
    ]);
    let target = project.0.join("target");
    let profile = target.join("zust/debug");
    let build = |value| {
        let (ok, _, err) = run(Command::new(ZAGO).args(["build", "--offline"])
            .current_dir(&project.0).env("CARGO_TARGET_DIR", &target).env("PLAN_TEST_VALUE", value)
            .env_remove("ZUST_STORE").env_remove("ZUSTC_NO_STAMP"));
        assert!(ok, "{err}");
        let (ok, out, err) = run(&mut Command::new(profile.join("showenv")));
        assert!(ok, "{err}");
        assert_eq!(out.trim(), value);
    };
    build("one");
    wait_for_plan(&profile, || build("one"));
    build("one");
    build("two");
    wait_for_plan(&profile, || build("two"));
    build("two");
    project.write(&[("src/bin/extra.rs", "fn main() {}")]);
    build("two");
    assert!(profile.join("extra").is_file());
}

/// The worker and workspace stamps alone cannot prove that a build
/// script's output is current. Exercise an explicit rerun input.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn unchanged_plan_rechecks_registry_script_inputs() {
    let project = Scratch::new("plan-script");
    let package = "home/registry/src/index.crates.io-1949cf8c6b5b557f/value-1.0.0";
    let input = format!("{package}/number");
    project.write(&[
        ("Cargo.toml", "[workspace]\n[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\nvalue = \"1\"\n"),
        ("Cargo.lock", r#"version = 4

[[package]]
name = "app"
version = "0.1.0"
dependencies = ["value"]

[[package]]
name = "value"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
"#),
        ("src/main.rs", "fn main() { println!(\"{}\", value::read()); }"),
        (&format!("{package}/Cargo.toml"), "[package]\nname = \"value\"\nversion = \"1.0.0\"\nedition = \"2021\"\n"),
        (&format!("{package}/src/lib.rs"), "pub fn read() -> &'static str { env!(\"FROM_BUILD\") }"),
        (&format!("{package}/build.rs"), r#"fn main() {
            println!("cargo:rerun-if-changed=number");
            println!("cargo:rustc-env=FROM_BUILD={}", std::fs::read_to_string("number").unwrap());
        }"#),
        (&input, "first"),
    ]);
    let target = project.0.join("target");
    let profile = target.join("zust/debug");
    let build = |want: &str| {
        let (ok, _, err) = run(Command::new(ZAGO).args(["build", "--frozen", "--build-script-compiler", "zustc"])
            .current_dir(&project.0).env("CARGO_HOME", project.0.join("home")).env("CARGO_TARGET_DIR", &target)
            .env_remove("ZUST_STORE").env_remove("ZUSTC_NO_STAMP"));
        assert!(ok, "{err}");
        let (ok, out, err) = run(&mut Command::new(profile.join("app")));
        assert!(ok, "{err}");
        assert_eq!(out.trim(), want);
    };
    build("first");
    wait_for_plan(&profile, || build("first"));
    build("first");
    assert!(profile.join(".zago-build-inputs").is_file());
    project.write(&[(&input, "second")]);
    build("second");
}
