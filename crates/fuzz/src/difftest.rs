//! Differential testing of zustc against rustc on generated programs (`zust-fuzz diff`).
//!
//! Where the mutation fuzzer (mutate.rs) looks for panics on mostly invalid inputs, this generates valid programs from
//! a model and compares what the two compilers' binaries print. The model is method resolution, where zustc's bugs
//! have been densest: one trait whose method is named like a builtin of str, slices, numbers (`len`, `abs`,
//! `is_ascii`, ..) or not, impls of it for a struct, for references to a type parameter (`impl<T> Tr for &T`), for
//! `&mut T`, for numbers, str, slices, arrays and every type, an inherent method of the name, a default, and calls on
//! receivers of several forms (`v`, `&v`, `&&v`, `&mut v`, `(*v)`, through a generic fn's bound, `Tr::m(..)`). Each
//! impl returns its own number, so the output says which one ran.
//!
//! A case rustc rejects (overlapping impls, an ambiguous call, a borrow of an immutable value) is repaired by dropping
//! the item an error points at, and dropped when it cannot be. A case zustc builds with another output is a `wrong`
//! finding; one it rejects, a `reject` finding; one whose build crashes or hangs, a `crash`. A finding is shrunk
//! (property-based testing's shrinking: calls, impls and the rest left out one at a time while the difference stays)
//! before it is saved.

use crate::rng::Rng;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How a method takes self
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recv {
    Value,
    Ref,
    Mut,
}

impl Recv {
    fn param(self) -> &'static str {
        match self {
            Recv::Value => "self",
            Recv::Ref => "&self",
            Recv::Mut => "&mut self",
        }
    }
}

/// The types the impls and the receivers are of
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Base {
    S,
    U32,
    I32,
    U8,
    F64,
    Char,
    Str,
    Slice,
    Array,
}

const BASES: &[Base] = &[Base::S, Base::U32, Base::I32, Base::U8, Base::F64, Base::Char, Base::Str, Base::Slice, Base::Array];

impl Base {
    /// The type as an impl names it (str and slices unsized)
    fn ty(self) -> &'static str {
        match self {
            Base::S => "S",
            Base::U32 => "u32",
            Base::I32 => "i32",
            Base::U8 => "u8",
            Base::F64 => "f64",
            Base::Char => "char",
            Base::Str => "str",
            Base::Slice => "[i32]",
            Base::Array => "[i32; 3]",
        }
    }

    /// The variable of a receiver of this type and its initializer (str and slices as references, `&str`, `&[i32]`)
    fn var(self) -> (&'static str, &'static str) {
        match self {
            Base::S => ("s", "S(7)"),
            Base::U32 => ("n", "5u32"),
            Base::I32 => ("i", "-3i32"),
            Base::U8 => ("b", "65u8"),
            Base::F64 => ("f", "4.0f64"),
            Base::Char => ("c", "'a'"),
            Base::Str => ("st", "\"abc\""),
            Base::Slice => ("sl", "&[1, 2, 3][..]"),
            Base::Array => ("ar", "[1, 2, 3]"),
        }
    }

    /// The variable holds a reference to the type (`st: &str`)
    fn by_ref(self) -> bool {
        matches!(self, Base::Str | Base::Slice)
    }
}

/// What an impl is for
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum For {
    /// the type itself
    Ty(Base),
    /// `&X` / `&mut X` of a type of its own
    Ref(Base, bool),
    /// `impl<T: [Tr +] [?Sized]> Tr for &T` (`&mut T` when mutable)
    RefT { mutable: bool, bound: bool, maybe_unsized: bool },
    /// `impl<T> Tr for T`
    Blanket,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Impl {
    pub on: For,
    /// leaves the method out, for the trait's default
    pub omit: bool,
    pub id: u32,
}

/// A receiver expression's form around a variable `v`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Plain,
    Ref,
    RefRef,
    Mut,
    RefMut,
    /// `(*v)`, of a variable holding a reference
    Deref,
    /// `g(v)` with `fn g<T: Tr>(t: T) -> u32 { t.m() }`
    Generic,
    /// `g(&v)`
    GenericRef,
    /// `h(v)` / `h(&v)` with `fn h<T: Tr + ?Sized>(t: &T) -> u32 { t.m() }` (the variable's referent, or a reference)
    GenericBorrow,
    /// `Tr::m(v)`, `Tr::m(&v)`, `Tr::m(&mut v)`
    Ufcs(u8),
}

const FORMS: &[Form] =
    &[Form::Plain, Form::Ref, Form::RefRef, Form::Mut, Form::RefMut, Form::Deref, Form::Generic, Form::GenericRef, Form::GenericBorrow, Form::Ufcs(0), Form::Ufcs(1), Form::Ufcs(2)];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub base: Base,
    pub form: Form,
}

/// One generated program
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Case {
    pub method: &'static str,
    pub kind: Recv,
    /// the trait's default body's number
    pub default: Option<u32>,
    pub impls: Vec<Impl>,
    /// `impl S { fn m(..) -> u32 { id } }`
    pub inherent: Option<(Recv, u32)>,
    pub calls: Vec<Call>,
}

/// Names of builtins of str / slices / numbers / char that take no argument, and a few that are no builtin
const METHODS: &[&str] = &[
    "len", "is_empty", "abs", "is_ascii", "count_ones", "sqrt", "floor", "is_alphabetic", "to_uppercase", "trim", "first", "is_null", "unsigned_abs",
    "leading_zeros", "is_nan", "to_string", "clone", "name", "value", "get",
];

pub fn generate(rng: &mut Rng) -> Case {
    let kind = *rng.pick(&[Recv::Value, Recv::Ref, Recv::Ref, Recv::Mut]);
    let default = rng.one_in(3).then_some(100);
    let mut impls = vec![];
    let mut id = 1;
    for _ in 0..1 + rng.below(4) {
        let on = match rng.below(10) {
            0..=3 => For::RefT { mutable: rng.one_in(3), bound: rng.one_in(2), maybe_unsized: rng.one_in(2) },
            4..=6 => For::Ty(*rng.pick(BASES)),
            7..=8 => For::Ref(*rng.pick(BASES), rng.one_in(3)),
            _ => For::Blanket,
        };
        if impls.iter().any(|i: &Impl| i.on == on) {
            continue;
        }
        impls.push(Impl { on, omit: default.is_some() && rng.one_in(2), id });
        id += 1;
    }
    let inherent = rng.one_in(3).then(|| (*rng.pick(&[Recv::Value, Recv::Ref, Recv::Mut]), 50));
    let mut calls = vec![];
    for _ in 0..4 + rng.below(8) {
        let c = Call { base: *rng.pick(BASES), form: *rng.pick(FORMS) };
        if !calls.contains(&c) {
            calls.push(c);
        }
    }
    Case { method: *rng.pick(METHODS), kind, default, impls, inherent, calls }
}

/// A rendered case: the source, and for each of its lines the element it belongs to (for repairing what rustc
/// rejects, and for telling which call printed which line)
pub struct Rendered {
    pub src: String,
    pub owner: Vec<Owner>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    None,
    Impl(usize),
    Inherent,
    Default,
    Call(usize),
    /// the generic fn `g` (Generic forms) or `h` (GenericBorrow): its calls go with it
    Gen(bool),
}

/// The calls that go through the generic fn g (false: h)
fn uses_gen(f: Form, g: bool) -> bool {
    if g { matches!(f, Form::Generic | Form::GenericRef) } else { f == Form::GenericBorrow }
}

pub fn render(c: &Case) -> Rendered {
    let mut src = String::new();
    let mut owner = vec![];
    let mut line = |src: &mut String, owner: &mut Vec<Owner>, o: Owner, s: &str| {
        src.push_str(s);
        src.push('\n');
        owner.push(o);
    };
    let m = c.method;
    let sig = |k: Recv| format!("fn {m}({}) -> u32", k.param());
    line(&mut src, &mut owner, Owner::None, "// generated by zust-fuzz diff");
    line(&mut src, &mut owner, Owner::None, "#![allow(unused, dead_code, unused_mut, noop_method_call, unconditional_recursion, suspicious_double_ref_op, clippy::all)]");
    line(&mut src, &mut owner, Owner::None, "#[derive(Clone, Copy, Debug, PartialEq)]");
    line(&mut src, &mut owner, Owner::None, "struct S(u32);");
    line(&mut src, &mut owner, Owner::None, "trait Tr {");
    match c.default {
        Some(d) => line(&mut src, &mut owner, Owner::Default, &format!("    {} {{ {d} }}", sig(c.kind))),
        None => line(&mut src, &mut owner, Owner::None, &format!("    {};", sig(c.kind))),
    }
    line(&mut src, &mut owner, Owner::None, "}");
    if let Some((k, id)) = c.inherent {
        line(&mut src, &mut owner, Owner::Inherent, &format!("impl S {{ {} {{ {id} }} }}", sig(k)));
    }
    for (i, im) in c.impls.iter().enumerate() {
        let head = match im.on {
            For::Ty(b) => format!("impl Tr for {}", b.ty()),
            For::Ref(b, mt) => format!("impl Tr for &{}{}", if mt { "mut " } else { "" }, b.ty()),
            For::RefT { mutable, bound, maybe_unsized } => {
                let mut bs = vec![];
                if bound {
                    bs.push("Tr");
                }
                if maybe_unsized {
                    bs.push("?Sized");
                }
                let bs = if bs.is_empty() { String::new() } else { format!(": {}", bs.join(" + ")) };
                format!("impl<T{bs}> Tr for &{}T", if mutable { "mut " } else { "" })
            }
            For::Blanket => "impl<T> Tr for T".to_string(),
        };
        let body = if im.omit { String::new() } else { format!(" {} {{ {} }} ", sig(c.kind), im.id) };
        line(&mut src, &mut owner, Owner::Impl(i), &format!("{head} {{{body}}}"));
    }
    // (the generic fns, where a call goes through one: through the bound, `<T as Tr>::m`)
    if c.calls.iter().any(|k| uses_gen(k.form, true)) {
        line(&mut src, &mut owner, Owner::Gen(true), &format!("fn g<T: Tr>(t: T) -> u32 {{ let mut t = t; t.{m}() }}"));
    }
    if c.calls.iter().any(|k| uses_gen(k.form, false)) {
        line(&mut src, &mut owner, Owner::Gen(false), &format!("fn h<T: Tr + ?Sized>(t: &T) -> u32 {{ t.{m}() }}"));
    }
    line(&mut src, &mut owner, Owner::None, "fn main() {");
    let mut declared = vec![];
    for call in &c.calls {
        if !declared.contains(&call.base) {
            declared.push(call.base);
        }
    }
    for b in &declared {
        let (v, init) = b.var();
        line(&mut src, &mut owner, Owner::None, &format!("    let mut {v} = {init};"));
    }
    for (i, call) in c.calls.iter().enumerate() {
        let (v, _) = call.base.var();
        let e = match call.form {
            Form::Plain => format!("{v}.{m}()"),
            Form::Ref => format!("(&{v}).{m}()"),
            Form::RefRef => format!("(&&{v}).{m}()"),
            Form::Mut => format!("(&mut {v}).{m}()"),
            Form::RefMut => format!("(&&mut {v}).{m}()"),
            Form::Deref => {
                if call.base.by_ref() {
                    format!("(*{v}).{m}()")
                } else {
                    format!("(*&{v}).{m}()")
                }
            }
            Form::Generic => format!("g({v})"),
            Form::GenericRef => format!("g(&{v})"),
            Form::GenericBorrow => {
                if call.base.by_ref() {
                    format!("h({v})")
                } else {
                    format!("h(&{v})")
                }
            }
            Form::Ufcs(0) => format!("Tr::{m}({v})"),
            Form::Ufcs(1) => format!("Tr::{m}(&{v})"),
            Form::Ufcs(_) => format!("Tr::{m}(&mut {v})"),
        };
        line(&mut src, &mut owner, Owner::Call(i), &format!("    println!(\"{i}: {{:?}}\", {e});"));
    }
    line(&mut src, &mut owner, Owner::None, "}");
    Rendered { src, owner }
}

/// The case without one of its elements (for the repairs and the shrinking)
fn without(c: &Case, o: Owner) -> Option<Case> {
    let mut c = c.clone();
    match o {
        Owner::None => return None,
        Owner::Impl(i) => {
            c.impls.remove(i);
        }
        Owner::Inherent => c.inherent = None,
        Owner::Default => {
            c.default = None;
            // (an impl that left the method out has it now)
            for im in &mut c.impls {
                im.omit = false;
            }
        }
        Owner::Call(i) => {
            c.calls.remove(i);
        }
        Owner::Gen(g) => c.calls.retain(|k| !uses_gen(k.form, g)),
    }
    Some(c)
}

/// The lines (1-based) of the errors in a rustc or zustc message
fn error_lines(msg: &str, file: &str) -> Vec<usize> {
    let mut out = vec![];
    for l in msg.lines() {
        // (rustc: ` --> path:L:C`; zustc: `error: path: L:C: ..`)
        let Some(at) = l.find(file) else { continue };
        let rest = &l[at + file.len()..];
        let rest = rest.trim_start_matches(':').trim_start();
        let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(n) = n.parse::<usize>() {
            if !out.contains(&n) {
                out.push(n);
            }
        }
    }
    out
}

/// The tools a run uses
pub struct Tools {
    pub rustc: PathBuf,
    pub zustc: PathBuf,
    pub work: PathBuf,
    pub timeout: Duration,
}

/// What a program did: built (and then its stdout and exit status), or the build's error
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Run {
    Ran { out: String, code: Option<i32> },
    Rejected(String),
    /// the build crashed (a signal, a panic of the compiler) or hung
    Crashed(String),
    /// the compiler could not be started
    ToolMissing,
}

/// Why a command gave no output
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoOutput {
    /// it could not be started (no such file, not executable)
    Spawn,
    /// it ran past the timeout, and was killed
    Timeout,
}

/// Runs a command to its end or the timeout: its status and both outputs. The outputs are read on threads while it
/// runs, so one that writes more than a pipe's buffer does not block on it (and pass for a hang)
pub fn run_timed(cmd: &mut Command, timeout: Duration) -> Result<std::process::Output, NoOutput> {
    use std::io::Read;
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|_| NoOutput::Spawn)?;
    let reader = |p: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = vec![];
            if let Some(mut p) = p {
                let _ = p.read_to_end(&mut buf);
            }
            buf
        })
    };
    let out = reader(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = reader(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if start.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = (out.join(), err.join());
                return Err(NoOutput::Timeout);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = (out.join(), err.join());
                return Err(NoOutput::Timeout);
            }
        }
    };
    Ok(std::process::Output { status, stdout: out.join().unwrap_or_default(), stderr: err.join().unwrap_or_default() })
}

impl Tools {
    /// build_run, for the command line's notes
    pub fn build_run_pub(&self, rustc: bool, src: &str, name: &str) -> Run {
        self.build_run(rustc, src, name)
    }

    /// Builds src with one compiler and runs the binary
    fn build_run(&self, rustc: bool, src: &str, name: &str) -> Run {
        let dir = &self.work;
        let _ = std::fs::create_dir_all(dir);
        let file = dir.join(format!("{name}.rs"));
        let exe = dir.join(format!("{name}.{}", if rustc { "r" } else { "z" }));
        if std::fs::write(&file, src).is_err() {
            return Run::Crashed("could not write the source".into());
        }
        let mut cmd = if rustc {
            let mut c = Command::new(&self.rustc);
            c.args(["--edition", "2024", "-o"]).arg(&exe).arg(&file);
            c
        } else {
            // (no build cache: every case is written to the same path, which the cache would take as the same input)
            let mut c = Command::new(&self.zustc);
            c.arg(&file).arg("-o").arg(&exe).arg("--no-cache");
            c
        };
        let out = match run_timed(&mut cmd, self.timeout) {
            Ok(o) => o,
            Err(NoOutput::Timeout) => return Run::Crashed("the build hung".into()),
            Err(NoOutput::Spawn) => return Run::ToolMissing,
        };
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).into_owned();
            // (a compiler's own failure: killed by a signal, or a panic's message)
            if out.status.code().is_none() || err.contains("panicked at") || err.contains("RUST_BACKTRACE") {
                return Run::Crashed(err);
            }
            return Run::Rejected(err);
        }
        let r = match run_timed(&mut Command::new(&exe), self.timeout) {
            Ok(r) => r,
            Err(NoOutput::Timeout) => return Run::Crashed("the binary hung".into()),
            Err(NoOutput::Spawn) => return Run::Crashed("the binary could not be run".into()),
        };
        let _ = std::fs::remove_file(&exe);
        Run::Ran { out: String::from_utf8_lossy(&r.stdout).into_owned(), code: r.status.code() }
    }
}

/// How a case came out
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// rustc rejects it, even repaired
    Invalid,
    Same,
    /// zustc's binary printed another thing: the calls whose lines differ
    Wrong(Vec<usize>),
    Reject(String),
    Crash(String),
}

/// rustc's build of the case, repaired (the elements rustc's errors point at left out) until it builds: the case and
/// its output, or None
pub fn repair(t: &Tools, c: &Case, name: &str) -> Option<(Case, String)> {
    let mut c = c.clone();
    for _ in 0..8 {
        if c.calls.is_empty() {
            return None;
        }
        let r = render(&c);
        match t.build_run(true, &r.src, name) {
            Run::Ran { out, code: Some(0) } => return Some((c, out)),
            Run::Ran { .. } | Run::Crashed(_) | Run::ToolMissing => return None,
            Run::Rejected(err) => {
                let lines = error_lines(&err, &format!("{name}.rs"));
                let mut owners: Vec<Owner> = lines.iter().filter_map(|&l| r.owner.get(l.wrapping_sub(1)).copied()).filter(|o| *o != Owner::None).collect();
                owners.dedup();
                if owners.is_empty() {
                    return None;
                }
                // (the last element first, so the earlier ones' indices hold)
                owners.sort_by_key(|o| std::cmp::Reverse(match o {
                    Owner::Call(i) => 1000 + i,
                    Owner::Impl(i) => 100 + i,
                    _ => 0,
                }));
                for o in owners {
                    c = without(&c, o)?;
                }
            }
        }
    }
    None
}

/// The lines of an output, by the call that printed them (`i: ..`)
fn by_call(out: &str) -> Vec<(usize, String)> {
    out.lines().filter_map(|l| l.split_once(": ").and_then(|(i, v)| Some((i.parse().ok()?, v.to_string())))).collect()
}

/// Compares zustc's build of a case (one rustc builds) with rustc's output
pub fn judge(t: &Tools, c: &Case, expected: &str, name: &str) -> Verdict {
    let r = render(c);
    match t.build_run(false, &r.src, name) {
        Run::Ran { out, code } => {
            if code == Some(0) && out == expected {
                return Verdict::Same;
            }
            let (want, got) = (by_call(expected), by_call(&out));
            let mut bad: Vec<usize> = want.iter().filter(|w| !got.contains(w)).map(|w| w.0).collect();
            if bad.is_empty() {
                // (the exit status, or a line the reference has not)
                bad = (0..c.calls.len()).collect();
            }
            Verdict::Wrong(bad)
        }
        Run::Rejected(e) => Verdict::Reject(e),
        Run::Crashed(e) => Verdict::Crash(e),
        Run::ToolMissing => Verdict::Crash("zustc could not be started".into()),
    }
}

impl Tools {
    /// Both compilers build and run a one-line program, checked before a run: a rustc that does not run would make
    /// every case one it cannot build, and a run that compared nothing would pass. The compiler that fails, and how
    pub fn check(&self) -> Result<(), String> {
        let src = "fn main() { println!(\"0: 1\"); }\n";
        for (rustc, what) in [(true, "rustc"), (false, "zustc")] {
            match self.build_run(rustc, src, "check") {
                Run::Ran { out, code: Some(0) } if out == "0: 1\n" => {}
                Run::ToolMissing => return Err(format!("{what} could not be started")),
                r => return Err(format!("{what} does not build and run `fn main() {{ println!(..) }}`: {r:?}")),
            }
        }
        Ok(())
    }
}

/// The kind of a verdict, for telling a shrunk case still fails the same way
fn same_kind(a: &Verdict, b: &Verdict) -> bool {
    match (a, b) {
        (Verdict::Wrong(_), Verdict::Wrong(_)) => true,
        (Verdict::Reject(x), Verdict::Reject(y)) => first_error(x) == first_error(y),
        (Verdict::Crash(_), Verdict::Crash(_)) => true,
        _ => false,
    }
}

/// The first error's message, without its place (for telling one rejection from another)
pub fn first_error(e: &str) -> String {
    let l = e.lines().find(|l| l.starts_with("error")).unwrap_or("");
    // (`error: path: L:C: msg` / `error[E..]: msg`: the message after the place, when there is one)
    let parts: Vec<&str> = l.split(": ").collect();
    let at = parts.iter().position(|p| {
        let mut it = p.split(':');
        matches!((it.next(), it.next(), it.next()), (Some(a), Some(b), None) if !a.is_empty() && !b.is_empty() && a.bytes().all(|c| c.is_ascii_digit()) && b.bytes().all(|c| c.is_ascii_digit()))
    });
    let msg = match at {
        Some(i) => parts[i + 1..].join(": "),
        None => parts.get(1..).map_or(String::new(), |p| p.join(": ")),
    };
    msg.chars().filter(|c| !c.is_ascii_digit()).collect::<String>().trim().to_string()
}

/// The smallest case, by leaving elements out one at a time, that rustc still builds and zustc still gets wrong in the
/// same way (with the same calls wrong, for a wrong output)
pub fn shrink(t: &Tools, c: &Case, v: &Verdict, name: &str, deadline: Instant) -> (Case, Verdict) {
    let mut best = c.clone();
    let mut best_v = v.clone();
    // (a wrong output: only its first wrong call)
    if let Verdict::Wrong(bad) = v {
        if let Some(&first) = bad.first() {
            let mut one = best.clone();
            one.calls = vec![best.calls[first].clone()];
            if let Some((one, out)) = repair(t, &one, name) {
                let v1 = judge(t, &one, &out, name);
                if same_kind(&v1, v) {
                    best = one;
                    best_v = v1;
                }
            }
        }
    }
    loop {
        let mut progress = false;
        let mut owners: Vec<Owner> = vec![];
        for i in (0..best.calls.len()).rev() {
            owners.push(Owner::Call(i));
        }
        for i in (0..best.impls.len()).rev() {
            owners.push(Owner::Impl(i));
        }
        if best.inherent.is_some() {
            owners.push(Owner::Inherent);
        }
        if best.default.is_some() {
            owners.push(Owner::Default);
        }
        for o in owners {
            if Instant::now() > deadline {
                return (best, best_v);
            }
            let Some(cand) = without(&best, o) else { continue };
            if cand.calls.is_empty() {
                continue;
            }
            let r = render(&cand);
            let Run::Ran { out, code: Some(0) } = t.build_run(true, &r.src, name) else { continue };
            let v1 = judge(t, &cand, &out, name);
            if same_kind(&v1, &best_v) {
                best = cand;
                best_v = v1;
                progress = true;
                break;
            }
        }
        if !progress {
            return (best, best_v);
        }
    }
}

/// Saves a finding under `<out>/<kind>/`: the shrunk source with rustc's and zustc's answers in a comment. The
/// path, or None when the same source was saved before
pub fn save(out: &Path, kind: &str, c: &Case, detail: &str) -> Option<PathBuf> {
    let src = render(c).src;
    let dir = out.join(kind);
    std::fs::create_dir_all(&dir).ok()?;
    let p = dir.join(format!("{:016x}.rs", crate::hash(&src)));
    if p.exists() {
        return None;
    }
    let mut text = src;
    text.push_str("\n/* ");
    text.push_str(&detail.replace("*/", "* /"));
    text.push_str("\n*/\n");
    std::fs::write(&p, text).ok()?;
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_every_form() {
        let mut rng = Rng::new(7);
        for _ in 0..200 {
            let c = generate(&mut rng);
            let r = render(&c);
            assert_eq!(r.src.lines().count(), r.owner.len());
            assert!(r.src.contains("fn main()"));
        }
    }

    #[test]
    fn error_lines_of_both_compilers() {
        let rustc = "error[E0119]: conflicting implementations\n --> /tmp/x/c0.rs:9:1\n  |\n";
        assert_eq!(error_lines(rustc, "c0.rs"), vec![9]);
        let zustc = "error: /tmp/x/c0.rs: 12:5: mismatched types\n";
        assert_eq!(error_lines(zustc, "c0.rs"), vec![12]);
    }

    #[test]
    fn long_outputs_do_not_pass_for_hangs() {
        // (well past a pipe's buffer on stderr, then a quick exit)
        let mut c = Command::new("sh");
        c.args(["-c", "head -c 1048576 /dev/zero >&2; exit 3"]);
        let o = run_timed(&mut c, Duration::from_secs(20)).expect("ran");
        assert_eq!(o.stderr.len(), 1 << 20);
        assert_eq!(o.status.code(), Some(3));
        assert_eq!(run_timed(&mut Command::new("/nonexistent/zust-fuzz-tool"), Duration::from_secs(5)).err(), Some(NoOutput::Spawn));
        let work = std::env::temp_dir().join(format!("zust-fuzz-check-{}", std::process::id()));
        let t = Tools { rustc: "/nonexistent/rustc".into(), zustc: "/nonexistent/zustc".into(), work: work.clone(), timeout: Duration::from_secs(5) };
        assert_eq!(t.check(), Err("rustc could not be started".to_string()));
        let _ = std::fs::remove_dir_all(work);
    }

    #[test]
    fn first_error_drops_places() {
        assert_eq!(first_error("error: /tmp/a.rs: 12:5: mismatched types: expected `u32`"), "mismatched types: expected `u`");
        assert_eq!(first_error("error: /tmp/a.rs: 3:1: cannot find value"), "cannot find value");
    }
}
