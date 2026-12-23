//! `zustc check` on the Rust of a module, its wasm layer or its native side, with its errors placed in the .zsc file.
//!
//! The Rust is the text the compiler hands to zustc ([`crate::wasm::generate`], [`crate::lower::rust_module`]), so an error here is one the build
//! gives. zustc runs as a process of its own, with a limit on its time and memory: `include_str!("/dev/zero")` or a
//! constant that takes forever is a file's to write, and opening the file must not take the machine down.

use crate::ast::Pos;
use crate::wasm::{From, Piece};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

/// zustc takes about 10 ms for a small module
const LIMIT: Duration = Duration::from_secs(5);
/// (in KB, the unit of `ulimit -v`)
#[cfg(unix)]
const MEMORY: u32 = 2 << 20;
/// How much of zustc's output is read
const MAX_OUTPUT: u64 = 1 << 20;

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Errors at (line, column) of the Rust, both from 1, the column in characters; none: it compiles
    Checked(Vec<(u32, u32, String)>),
    /// zustc gave no answer about the file, and why
    Failed(String),
    /// `cancel` said to stop
    Canceled,
}

/// What the Rust is compiled for
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Wasm,
    Native,
}

/// `cancel`: asked while zustc runs. `meanwhile`: what the caller does in that time. It may take long, so zustc is
/// watched, and stopped, by a thread of its own
pub fn run(zustc: &Path, side: Side, rust: &str, cancel: impl Fn() -> bool + Send + 'static, meanwhile: &dyn Fn()) -> Outcome {
    let (tx, rx) = channel();
    let (zustc, rust) = (zustc.to_path_buf(), rust.to_string());
    let watch = move || {
        let _ = tx.send(watched(&zustc, side, &rust, &cancel));
    };
    if let Err(e) = std::thread::Builder::new().name("zustc".into()).spawn(watch) {
        return Outcome::Failed(format!("starting a thread: {e}"));
    }
    loop {
        match rx.recv_timeout(Duration::from_millis(1)) {
            Ok(o) => return o,
            Err(RecvTimeoutError::Timeout) => meanwhile(),
            Err(RecvTimeoutError::Disconnected) => return Outcome::Failed("an internal error".into()),
        }
    }
}

fn watched(zustc: &Path, side: Side, rust: &str, cancel: &dyn Fn() -> bool) -> Outcome {
    let failed = |what: &str, e: io::Error| Outcome::Failed(format!("{what}: {e}"));
    let dir = match TempDir::new() {
        Ok(d) => d,
        Err(e) => return failed("a temporary directory", e),
    };
    let file = dir.0.join("zsc.rs");
    if let Err(e) = std::fs::File::create_new(&file).and_then(|mut f| f.write_all(rust.as_bytes())) {
        return failed("writing the Rust to check", e);
    }
    // (`--no-cache`: a check writes nothing. `-j 1`: no process but this one)
    let target: &[&str] = if side == Side::Wasm { &["--target=wasm32-unknown-unknown"] } else { &[] };
    let args = [&["check"], target, &["--no-cache", "-j", "1", "zsc.rs"]].concat();
    #[cfg(unix)]
    let mut cmd = {
        // (a system without `ulimit -v`, macOS, goes on without it. `-t`, its CPU time: for a zustc whose server was
        // killed)
        let mut c = Command::new("/bin/sh");
        c.arg("-c").arg(format!("ulimit -v {MEMORY} 2>/dev/null; ulimit -t {} 2>/dev/null; exec \"$0\" \"$@\"", LIMIT.as_secs() * 4)).arg(zustc);
        c
    };
    #[cfg(not(unix))]
    let mut cmd = Command::new(zustc);
    let child = cmd.args(args).current_dir(&dir.0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return failed(&format!("running {}", zustc.display()), e),
    };
    // (read as it comes: a full pipe would stop zustc)
    let mut err = child.stderr.take().unwrap();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut b = vec![];
        let _ = err.by_ref().take(MAX_OUTPUT).read_to_end(&mut b);
        let _ = tx.send(String::from_utf8_lossy(&b).to_string());
        let _ = io::copy(&mut err, &mut io::sink());
    });
    let start = Instant::now();
    let status = loop {
        let stop = if cancel() {
            Some(Outcome::Canceled)
        } else if start.elapsed() > LIMIT {
            Some(Outcome::Failed(format!("it took more than {} seconds", LIMIT.as_secs())))
        } else {
            None
        };
        if let Some(o) = stop {
            let _ = child.kill();
            let _ = child.wait();
            return o;
        }
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => std::thread::sleep(Duration::from_millis(1)),
            Err(e) => return failed("waiting for zustc", e),
        }
    };
    let text = rx.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
    match status.code() {
        Some(0) => Outcome::Checked(vec![]),
        Some(1) => {
            let errs = parse(&text);
            // (an error zustc gives without a place: it says nothing about where, and is passed on as it is)
            if errs.is_empty() { Outcome::Failed(first_line(&text)) } else { Outcome::Checked(errs) }
        }
        Some(127) => Outcome::Failed(format!("{} was not found (set --zustc or ZUSTC)", zustc.display())),
        _ => Outcome::Failed(format!("zustc failed ({status}): {}", first_line(&text))),
    }
}

/// Whether the Rust names other files (`include_str!("x")`, `mod x;`). They are found from where the build writes the
/// Rust, which only its command line knows: such a file is not checked, rather than told that `x` is missing
pub fn names_files(rust: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let code = code(rust);
    let mut prev = "";
    let mut rest = code.as_str();
    while let Some(i) = rest.find(word) {
        let s = &rest[i..];
        let (w, after) = s.split_at(s.find(|c| !word(c)).unwrap_or(s.len()));
        let next = after.trim_start().chars().next();
        if matches!(w, "include" | "include_str" | "include_bytes") && next == Some('!') || prev == "mod" && next == Some(';') {
            return true;
        }
        (prev, rest) = (w, after);
    }
    false
}

/// The Rust with each comment as a space and each string empty
fn code(rust: &str) -> String {
    let c: Vec<char> = rust.chars().collect();
    let at = |i: usize| c.get(i).copied().unwrap_or('\0');
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        if word(c[i]) {
            let from = i;
            while word(at(i)) {
                i += 1;
            }
            let w: String = c[from..i].iter().collect();
            let hashes = c[i..].iter().take_while(|c| **c == '#').count();
            if matches!(w.as_str(), "r" | "br" | "cr") && at(i + hashes) == '"' {
                i += hashes + 1;
                while i < c.len() && !(c[i] == '"' && (1..=hashes).all(|k| at(i + k) == '#')) {
                    i += 1;
                }
                i += hashes + 1;
                out.push_str("\"\"");
            } else {
                out.push_str(&w);
            }
        } else if c[i] == '"' {
            i += 1;
            while i < c.len() && c[i] != '"' {
                i += if c[i] == '\\' { 2 } else { 1 };
            }
            i += 1;
            out.push_str("\"\"");
        } else if c[i] == '\'' && (at(i + 1) == '\\' || at(i + 2) == '\'') {
            // (a character, not a lifetime: it may be a quote)
            i += if at(i + 1) == '\\' { 3 } else { 2 };
            while i < c.len() && c[i] != '\'' {
                i += 1;
            }
            i += 1;
        } else if c[i] == '/' && at(i + 1) == '/' {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
        } else if c[i] == '/' && at(i + 1) == '*' {
            let mut depth = 0;
            loop {
                match (at(i), at(i + 1)) {
                    ('/', '*') => (depth, i) = (depth + 1, i + 2),
                    ('*', '/') => (depth, i) = (depth - 1, i + 2),
                    _ => i += 1,
                }
                if depth == 0 || i >= c.len() {
                    break;
                }
            }
            out.push(' ');
        } else {
            out.push(c[i]);
            i += 1;
        }
    }
    out
}

/// The file that runs as `zustc`: a name alone is looked for in PATH (in its absolute directories: the server's own
/// is a project's). None: nothing is there
pub fn find(zustc: &Path) -> Option<PathBuf> {
    if zustc.components().count() > 1 {
        return zustc.is_file().then(|| zustc.to_path_buf());
    }
    find_in(zustc, &std::env::var_os("PATH")?)
}

fn find_in(name: &Path, path: &std::ffi::OsStr) -> Option<PathBuf> {
    let runs = |p: &PathBuf| {
        let Ok(m) = std::fs::metadata(p) else { return false };
        #[cfg(unix)]
        let x = std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0;
        #[cfg(not(unix))]
        let x = true;
        m.is_file() && x
    };
    let mut file = name.to_string_lossy().to_string();
    if !file.to_ascii_lowercase().ends_with(std::env::consts::EXE_SUFFIX) {
        file.push_str(std::env::consts::EXE_SUFFIX);
    }
    std::env::split_paths(path).filter(|d| d.is_absolute()).map(|d| d.join(&file)).find(runs)
}

fn first_line(s: &str) -> String {
    let l = s.lines().find(|l| !l.trim().is_empty()).unwrap_or("no message");
    l.strip_prefix("error: ").unwrap_or(l).chars().take(300).collect()
}

/// `error: zsc.rs:3:46: message`, or a build's `error: zsc.rs: 3:46: message` (the lines after it that start otherwise belong to it)
pub fn parse(text: &str) -> Vec<(u32, u32, String)> {
    let mut out: Vec<(u32, u32, String)> = vec![];
    for l in text.lines() {
        if let Some(rest) = l.strip_prefix("error: ") {
            if let Some((line, col, m)) = place(rest) {
                out.push((line, col, m.to_string()));
            }
        } else if let Some(e) = out.last_mut().filter(|_| !l.trim().is_empty() && !l.starts_with("warning")) {
            e.2.push('\n');
            e.2.push_str(l);
        }
    }
    out
}

/// `<path>:3:46: message`
fn place(s: &str) -> Option<(u32, u32, &str)> {
    s.match_indices(':').find_map(|(i, _)| {
        let (line, rest) = s[i + 1..].split_once(':')?;
        let (col, m) = rest.split_once(": ")?;
        Some((line.trim_start().parse().ok()?, col.parse().ok()?, m))
    })
}

/// The errors in the .zsc file. One in Rust the file holds is at its own place; one in Rust made from a function is
/// at that function; any other is in the glue, a consequence of the file's Rust, and is given (at the start of the
/// file) only when there is no error but such ones. `show`: a position as a message says it
pub fn place_errors(errs: &[(u32, u32, String)], pieces: &[Piece], fn_pos: &dyn Fn(&str) -> Option<Pos>, show: &dyn Fn(Pos) -> Pos) -> Vec<(Pos, String)> {
    let piece = |line: u32| pieces.iter().find(|p| p.line <= line && line < p.line + p.lines);
    let own = |line: u32, col: u32| match piece(line) {
        Some(Piece { line: first, from: From::Text(at), .. }) => {
            let col = col.saturating_sub(1);
            Some(if line == *first { Pos { line: at.line, col: at.col + col } } else { Pos { line: at.line + line - first, col } })
        }
        _ => None,
    };
    let (mut out, mut made, mut glue) = (vec![], vec![], vec![]);
    for (line, col, m) in errs {
        let m = move_places(m, &|l, c| own(l, c).map(show));
        if let Some(p) = own(*line, *col) {
            out.push((p, m));
        } else if let Some(Piece { from: From::Fn(f), .. }) = piece(*line) {
            let p = fn_pos(f).unwrap_or_default();
            // (one per function: the text they are about is not the user's)
            if !made.iter().any(|x: &(Pos, String)| x.0 == p) {
                made.push((p, format!("the Rust made from this function does not compile: {m}")));
            }
        } else {
            glue.push((Pos::default(), format!("the Rust zsc puts around it does not compile: {m}")));
        }
    }
    out.extend(made);
    if out.is_empty() {
        glue.truncate(1);
        return glue;
    }
    out
}

/// Where the function of a JS name is: an instance's is its function's, `$` and its types
pub fn position(fns: &[(String, Pos)], js: &str) -> Option<Pos> {
    fns.iter().filter(|(n, _)| js.strip_prefix(n.as_str()).is_some_and(|t| t.is_empty() || t.starts_with('$'))).max_by_key(|f| f.0.len()).map(|f| f.1)
}

/// The places a message names, `(moved at 3:43)`: in the .zsc file too
fn move_places(m: &str, own: &dyn Fn(u32, u32) -> Option<Pos>) -> String {
    let mut out = String::new();
    let mut rest = m;
    while let Some(i) = rest.find("at ") {
        let (before, after) = rest.split_at(i + 3);
        let word = i == 0 || !rest[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_');
        let len = after.find(|c: char| !c.is_ascii_digit() && c != ':').unwrap_or(after.len());
        let p = after[..len].trim_end_matches(':');
        out.push_str(before);
        rest = after;
        if word
            && let Some((l, c)) = p.split_once(':')
            && let (Ok(l), Ok(c)) = (l.parse(), c.parse())
        {
            match own(l, c) {
                Some(q) => out.push_str(&format!("{}:{}", q.line, q.col + 1)),
                None => out.push_str(&format!("line {l} of the generated Rust")),
            }
            rest = &after[p.len()..];
        }
    }
    out + rest
}

/// A directory only this user can read, removed when dropped
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> io::Result<TempDir> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let base = std::env::temp_dir();
        for _ in 0..1000 {
            let p = base.join(format!("zsc-lsp-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            #[allow(unused_mut)]
            let mut b = std::fs::DirBuilder::new();
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
            // (one that exists, another's or a link, is not used)
            match b.create(&p) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                r => return r.map(|()| TempDir(p)),
            }
        }
        Err(io::Error::other("no free name"))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_lines() {
        let t = "warning: x\nerror: wasm.rs:3:46: use of `v`: moved (moved at 3:43)\n  note\nerror: src/main.rs:2:19: couldn't read\nerror: no place\n";
        assert_eq!(parse(t), [(3, 46, "use of `v`: moved (moved at 3:43)\n  note".to_string()), (2, 19, "couldn't read".into())]);
        assert_eq!(parse("error: app.native.rs: 7:12: no\n"), [(7, 12, "no".to_string())]);
        assert_eq!(place("C:\\t\\wasm.rs:3:4: m: 1:2: x"), Some((3, 4, "m: 1:2: x")));
    }

    #[test]
    fn other_files() {
        assert!(names_files("fn a() { include_str ! (\"x\") }") && names_files("pub mod x ;"));
        assert!(!names_files("mod x { fn include() {} } let modx; include(1)"));
        // (not in a string or a comment)
        for s in ["\"include_str!\"", "\"\\\"include_str!\"", "r#\"\"include_str!\"#", "// include_str!(", "/* /* */ mod x; */", "'\"'; \"mod x;\"", "'\\''; \"mod x;\""] {
            assert!(!names_files(s), "{s}");
            assert!(names_files(&format!("{s}\n; mod /* */ x;")), "{s}");
        }
        assert!(names_files("fn f<'a>(x: &'a str) { include!(\"y\") }"));
        for s in ["\"", "r#\"", "'\\", "/*", "/* /"] {
            assert!(!names_files(s), "{s}");
        }
    }

    #[test]
    #[cfg(unix)]
    fn a_name_alone_is_the_first_program_in_path() {
        use std::os::unix::fs::PermissionsExt;
        let (a, _) = script("other", "");
        let (b, p) = script("zustc", "");
        std::fs::write(a.0.join("zustc"), "not a program").unwrap();
        let path = std::env::join_paths([Path::new(""), Path::new("."), &a.0, &b.0]).unwrap();
        assert_eq!(find_in(Path::new("zustc"), &path), Some(p));
        std::fs::set_permissions(a.0.join("zustc"), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find_in(Path::new("zustc"), &path), Some(a.0.join("zustc")));
        assert_eq!(find_in(Path::new("gone"), &path), None);
        assert_eq!(find_in(Path::new("zustc.dev"), &path), None);
        let (c, dev) = script("zustc.dev", "");
        assert_eq!(find_in(Path::new("zustc.dev"), &std::env::join_paths([&a.0, &c.0]).unwrap()), Some(dev));
    }

    #[test]
    fn places() {
        let text = |line, lines, l, c| Piece { line, lines, from: From::Text(Pos { line: l, col: c }) };
        let pieces = [text(4, 3, 10, 7), Piece { line: 8, lines: 2, from: From::Fn("f".into()) }];
        let e = |l, c, m: &str| (l, c, m.to_string());
        let at = |f: &str| (f == "f").then_some(Pos { line: 1, col: 6 });
        let got = place_errors(&[e(4, 3, "a (moved at 5:2)"), e(6, 1, "b (at 99:1), that 1"), e(8, 1, "c"), e(9, 1, "d"), e(50, 1, "g")], &pieces, &at, &|p| p);
        let p = |line, col| Pos { line, col };
        assert_eq!(
            got,
            [
                (p(10, 9), "a (moved at 11:2)".to_string()),
                (p(12, 0), "b (at line 99 of the generated Rust), that 1".into()),
                (p(1, 6), "the Rust made from this function does not compile: c".into())
            ]
        );
        assert_eq!(place_errors(&[e(50, 1, "g"), e(51, 1, "h")], &pieces, &at, &|p| p).len(), 1);
    }

    #[cfg(unix)]
    fn script(name: &str, body: &str) -> (TempDir, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let d = TempDir::new().unwrap();
        let p = d.0.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        (d, p)
    }

    #[test]
    #[cfg(unix)]
    fn a_zustc_that_fails_is_not_the_files_error() {
        let failed = |o: Outcome, part: &str| assert!(matches!(&o, Outcome::Failed(m) if m.contains(part)), "{o:?}");
        failed(run(Path::new("/nonexistent/zustc"), Side::Wasm, "", || false, &|| ()), "was not found");
        let (_d, p) = script("z", "echo 'error: unknown target' >&2; exit 1");
        failed(run(&p, Side::Wasm, "", || false, &|| ()), "unknown target");
        let (_d, p) = script("z", "kill -9 $$");
        failed(run(&p, Side::Wasm, "", || false, &|| ()), "zustc failed");
        // (more than a pipe holds)
        let (_d, p) = script("z", "head -c 3000000 /dev/zero | tr '\\0' x >&2; exit 0");
        assert_eq!(run(&p, Side::Wasm, "", || false, &|| ()), Outcome::Checked(vec![]));
    }

    #[test]
    #[cfg(unix)]
    fn a_canceled_check_ends_at_once() {
        let (_d, p) = script("z", "exec sleep 60");
        let start = Instant::now();
        assert_eq!(run(&p, Side::Wasm, "", move || start.elapsed() > Duration::from_millis(50), &|| ()), Outcome::Canceled);
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    /// The caller is stuck in what it does meanwhile: zustc is stopped all the same
    #[test]
    #[cfg(unix)]
    fn a_stuck_caller_does_not_keep_zustc() {
        let (d, p) = script("z", "echo $$ > \"${0%/*}/pid.new\"; mv \"${0%/*}/pid.new\" \"${0%/*}/pid\"; exec sleep 60");
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let asked = stop.clone();
        let stuck = || {
            let Ok(pid) = std::fs::read_to_string(d.0.join("pid")) else { return };
            stop.store(true, Ordering::Relaxed);
            let start = Instant::now();
            while Command::new("kill").args(["-0", pid.trim()]).stderr(Stdio::null()).status().unwrap().success() {
                assert!(start.elapsed() < Duration::from_secs(10), "zustc still runs");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        assert_eq!(run(&p, Side::Wasm, "", move || asked.load(Ordering::Relaxed), &stuck), Outcome::Canceled);
    }
}
