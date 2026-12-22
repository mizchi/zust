//! `zsc lsp`: a language server on stdin / stdout. It shows the errors and warnings of the open files as they are typed.
//!
//! The Rust of a file without other errors is checked by `zustc check` ([`crate::rustcheck`]), after zsc's own checks
//! of all open files have been shown.
//!
//! What it promises, beyond what [`crate::analysis`] does (none of the file's code run, no error that is not real):
//! - diagnostics are those of the text the editor holds: a check that a change overtook is thrown away, and any change
//!   checks the other open files again, since they may import the changed one;
//! - the server outlives the checker: checks run in a thread of their own, a panic there is caught and shown on the
//!   file, and a check that does not end is given up ([`LIMIT`]) while the server goes on answering.
//!
//! Changes come as the whole text (`TextDocumentSyncKind.Full`): there is no edited copy that could drift from the
//! editor's. Positions are UTF-16, LSP's default.

use crate::analysis::{self, Diag, Sources, Target};
use crate::ast::{self, Item, Pos};
use crate::rustcheck::{self, Outcome};
use crate::{emit, wasm};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// A check of one file that takes longer is given up. (A usual one takes about a millisecond)
const LIMIT: Duration = Duration::from_secs(10);
/// A thread cannot be stopped: after this many that did not end, the server checks no more
const MAX_STUCK: u32 = 3;
/// The largest message read
const MAX_MESSAGE: usize = 64 << 20;

/// `zustc`: the command that checks the Rust
pub fn main(zustc: PathBuf) -> i32 {
    // (it runs in another directory; a name alone is looked for in PATH)
    let zustc = if zustc.components().count() > 1 { std::path::absolute(&zustc).unwrap_or(zustc) } else { zustc };
    let (tx, rx) = channel();
    let input = tx.clone();
    // (stdin blocks, so it has a thread; the server ends without waiting for it)
    std::thread::spawn(move || {
        let mut r = io::stdin().lock();
        loop {
            let ev = match read_message(&mut r) {
                Ok(Some(body)) => serde_json::from_slice(&body).map_or(Ev::NotJson, Ev::Message),
                Ok(None) => Ev::End,
                Err(e) => {
                    eprintln!("zsc lsp: {e}");
                    Ev::End
                }
            };
            let end = matches!(ev, Ev::End);
            if input.send(ev).is_err() || end {
                return;
            }
        }
    });
    Server::new(tx, check, zustc, LIMIT).run(rx, &mut io::stdout().lock())
}

/// One message's body, or None at the end of the input
fn read_message(r: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidData, m.to_string());
    let mut len = None;
    let mut first = true;
    loop {
        // (a header is short: a line without an end is not read to it)
        let mut line = String::new();
        if r.by_ref().take(4096).read_line(&mut line)? == 0 {
            return if first { Ok(None) } else { Err(bad("the input ends in a header")) };
        }
        first = false;
        if !line.ends_with('\n') {
            return Err(bad("a header line is too long, or the input ends in it"));
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.eq_ignore_ascii_case("content-length")
        {
            len = Some(v.trim().parse::<usize>().map_err(|_| bad("Content-Length is not a number"))?);
        }
    }
    let len = len.ok_or_else(|| bad("a message without Content-Length"))?;
    if len > MAX_MESSAGE {
        return Err(bad("a message is too large"));
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body)?;
    Ok(Some(body))
}

enum Ev {
    Message(Value),
    NotJson,
    End,
    /// The worker's diagnostics of one file (None: the check panicked)
    Checked { worker: u32, generation: u64, uri: String, found: Option<Vec<Value>> },
    /// The worker is done with a job
    Done { worker: u32 },
}

/// What a check reads
#[derive(Clone)]
struct Doc {
    uri: String,
    path: PathBuf,
    text: Arc<str>,
}

struct Job {
    generation: u64,
    docs: Vec<Doc>,
    /// the URIs of all open files
    open: Vec<String>,
    sources: Sources,
}

/// The diagnostics zsc finds, and the Rust left to check
type Check = fn(&Doc, &Sources) -> (Vec<Value>, Option<Rust>);

struct Rust {
    text: String,
    pieces: Vec<wasm::Piece>,
    /// the functions, and where they are
    fns: Vec<(String, Pos)>,
    /// the first of them, or of the `wasm { }` blocks, whose Rust this is
    first: Pos,
    names_files: bool,
}

struct Open {
    doc: Doc,
    version: Value,
    /// The generation in which its check did not end: not checked again until something changes
    stuck: Option<u64>,
}

struct Worker {
    jobs: Sender<Job>,
    /// The running job's
    generation: u64,
    /// The files of the running job without an answer yet, in order
    waiting: Vec<String>,
    /// When the first of them is given up (None: idle)
    until: Option<Instant>,
}

struct Server {
    docs: HashMap<String, Open>,
    /// Counts the changes: of a text, of the set of open files, of a file on the disk
    generation: Arc<AtomicU64>,
    /// Something changed since the last job was given out
    dirty: bool,
    /// The last changed document: checked first
    last: String,
    worker: Option<Worker>,
    workers: u32,
    stuck: u32,
    events: Sender<Ev>,
    check: Check,
    zustc: PathBuf,
    limit: Duration,
    initialized: bool,
    shutdown: bool,
    /// The editor lets the server ask for news of changed files
    watch: bool,
}

impl Server {
    fn new(events: Sender<Ev>, check: Check, zustc: PathBuf, limit: Duration) -> Server {
        Server {
            docs: HashMap::new(),
            generation: Arc::default(),
            dirty: false,
            last: String::new(),
            worker: None,
            workers: 0,
            stuck: 0,
            events,
            check,
            zustc,
            limit,
            initialized: false,
            shutdown: false,
            watch: false,
        }
    }

    /// Serves until `exit` or the end of the input: the process's exit code
    fn run(mut self, rx: Receiver<Ev>, out: &mut impl Write) -> i32 {
        let code = self.serve(&rx, out);
        // (a running zustc is stopped, and its directory removed)
        self.changed();
        let end = Instant::now() + Duration::from_secs(1);
        while self.worker.as_ref().is_some_and(|w| w.until.is_some()) {
            match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(Ev::Done { worker }) if worker == self.workers => break,
                Ok(_) => {}
                Err(_) => break,
            }
        }
        code
    }

    fn serve(&mut self, rx: &Receiver<Ev>, out: &mut impl Write) -> i32 {
        loop {
            // (what has arrived is read before a check starts: of a burst of changes, the last one is checked)
            let ev = match rx.try_recv() {
                Ok(e) => Ok(e),
                Err(_) => {
                    self.start_checks();
                    match self.worker.as_ref().and_then(|w| w.until) {
                        Some(t) => rx.recv_timeout(t.saturating_duration_since(Instant::now())),
                        None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    }
                }
            };
            let mut replies = vec![];
            match ev {
                Ok(Ev::End) | Err(RecvTimeoutError::Disconnected) => return if self.shutdown { 0 } else { 1 },
                Ok(Ev::Message(m)) if m["method"] == "exit" => return if self.shutdown { 0 } else { 1 },
                Ok(Ev::Message(m)) => self.message(m, &mut replies),
                Ok(Ev::NotJson) => replies.push(error(Value::Null, -32700, "the message is not JSON")),
                Ok(Ev::Checked { worker, generation, uri, found }) => self.checked(worker, generation, uri, found, &mut replies),
                Ok(Ev::Done { worker }) => {
                    if let Some(w) = self.worker.as_mut().filter(|_| worker == self.workers) {
                        w.until = None;
                        w.waiting.clear();
                    }
                }
                Err(RecvTimeoutError::Timeout) => self.give_up(&mut replies),
            }
            for r in replies {
                let body = r.to_string();
                // (the editor is gone)
                if write!(out, "Content-Length: {}\r\n\r\n{body}", body.len()).and_then(|()| out.flush()).is_err() {
                    return 1;
                }
            }
        }
    }

    fn message(&mut self, m: Value, out: &mut Vec<Value>) {
        // (an answer to a request of the server's)
        let Some(method) = m["method"].as_str() else {
            if m.get("result").is_none() && m.get("error").is_none() {
                out.push(error(m["id"].clone(), -32600, "not a request"));
            }
            return;
        };
        let p = &m["params"];
        if let Some(id) = m.get("id") {
            out.push(match method {
                "initialize" if !self.initialized => {
                    self.initialized = true;
                    self.watch = p["capabilities"]["workspace"]["didChangeWatchedFiles"]["dynamicRegistration"] == true;
                    json!({"jsonrpc": "2.0", "id": id, "result": {
                        "capabilities": {"positionEncoding": "utf-16", "textDocumentSync": {"openClose": true, "change": 1, "save": true}},
                        "serverInfo": {"name": "zsc", "version": env!("CARGO_PKG_VERSION")},
                    }})
                }
                _ if !self.initialized => error(id.clone(), -32002, "the server is not initialized"),
                "initialize" => error(id.clone(), -32600, "the server is initialized already"),
                _ if self.shutdown => error(id.clone(), -32600, "the server is shutting down"),
                "shutdown" => {
                    self.shutdown = true;
                    json!({"jsonrpc": "2.0", "id": id, "result": null})
                }
                _ => error(id.clone(), -32601, &format!("`{method}` is not supported")),
            });
            return;
        }
        if !self.initialized || self.shutdown {
            return;
        }
        let d = &p["textDocument"];
        let uri = d["uri"].as_str().unwrap_or_default();
        match method {
            "initialized" if self.watch => out.push(json!({"jsonrpc": "2.0", "id": "watch", "method": "client/registerCapability", "params": {"registrations": [
                {"id": "watch", "method": "workspace/didChangeWatchedFiles", "registerOptions": {"watchers": [{"globPattern": "**/*.{zsc,ts,tsx,mts,cts}"}]}},
            ]}})),
            "textDocument/didOpen" => {
                if let Some(t) = d["text"].as_str() {
                    self.set(uri, t, d["version"].clone());
                }
            }
            "textDocument/didChange" => {
                // (each change is the whole text: the last one counts. One with a range was not asked for, and a text
                // it was not applied to would be checked in place of the editor's)
                let last = p["contentChanges"].as_array().and_then(|c| c.last());
                match last.filter(|c| c.get("range").is_none()).and_then(|c| c["text"].as_str()) {
                    Some(t) if self.docs.contains_key(uri) => self.set(uri, t, d["version"].clone()),
                    _ => eprintln!("zsc lsp: a change of {uri} that is not a whole text of an open file"),
                }
            }
            "textDocument/didClose" => {
                if let Some(o) = self.docs.remove(uri) {
                    out.push(publish(&o.doc.uri, &Value::Null, vec![]));
                    self.changed();
                }
            }
            // (other open files import what is on the disk)
            "textDocument/didSave" | "workspace/didChangeWatchedFiles" => self.changed(),
            _ => {}
        }
    }

    fn set(&mut self, uri: &str, text: &str, version: Value) {
        let doc = Doc { uri: uri.to_string(), path: uri_path(uri), text: text.into() };
        self.docs.insert(uri.to_string(), Open { doc, version, stuck: None });
        self.last = uri.to_string();
        self.changed();
    }

    fn changed(&mut self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.dirty = true;
    }

    /// Gives the worker the open files, if something changed and it is idle
    fn start_checks(&mut self) {
        if !self.dirty || self.worker.as_ref().is_some_and(|w| w.until.is_some()) || self.stuck >= MAX_STUCK {
            return;
        }
        self.dirty = false;
        let generation = self.generation.load(Ordering::Relaxed);
        let mut docs: Vec<Doc> = self.docs.values().filter(|o| o.stuck != Some(generation)).map(|o| o.doc.clone()).collect();
        if docs.is_empty() {
            return;
        }
        docs.sort_by(|a, b| (a.uri != self.last, &a.uri).cmp(&(b.uri != self.last, &b.uri)));
        let mut sources = Sources::default();
        for o in self.docs.values() {
            sources.open(&o.doc.path, o.doc.text.clone());
        }
        let waiting = docs.iter().map(|d| d.uri.clone()).collect();
        let until = Some(Instant::now() + self.limit);
        let job = Job { generation, docs, open: self.docs.keys().cloned().collect(), sources };
        if self.worker.is_none() {
            self.workers += 1;
            match spawn_worker(self.workers, self.check, self.zustc.clone(), self.generation.clone(), self.events.clone()) {
                Ok(jobs) => self.worker = Some(Worker { jobs, generation, waiting: vec![], until: None }),
                Err(e) => return eprintln!("zsc lsp: starting the checker's thread: {e}"),
            }
        }
        if let Some(w) = &mut self.worker {
            if w.jobs.send(job).is_ok() {
                (w.generation, w.waiting, w.until) = (generation, waiting, until);
            } else {
                self.worker = None;
                self.dirty = true;
            }
        }
    }

    fn checked(&mut self, worker: u32, generation: u64, uri: String, found: Option<Vec<Value>>, out: &mut Vec<Value>) {
        if worker != self.workers {
            return;
        }
        if let Some(w) = &mut self.worker {
            w.waiting.retain(|u| *u != uri);
            w.until = Some(Instant::now() + self.limit);
        }
        // (of a text, or of imports, that have changed since: another check is to come)
        if generation != self.generation.load(Ordering::Relaxed) {
            return;
        }
        if let Some(o) = self.docs.get(&uri) {
            let found = found.unwrap_or_else(|| vec![server_warning("zsc failed on this file (an internal error, not one of the file's): its errors are not shown. Please report it")]);
            out.push(publish(&uri, &o.version, found));
        }
    }

    /// The running check has not ended in time: its thread is left behind
    fn give_up(&mut self, out: &mut Vec<Value>) {
        let Some(w) = self.worker.take() else { return };
        self.stuck += 1;
        self.dirty = true;
        // (its later answers are another worker's)
        self.workers += 1;
        let generation = self.generation.load(Ordering::Relaxed);
        // (a text that has changed since gets its own check)
        if w.generation == generation
            && let Some(o) = w.waiting.first().and_then(|u| self.docs.get_mut(u))
        {
            o.stuck = Some(generation);
            let m = format!("checking this file took more than {} seconds and was given up: its errors are not shown until something changes", self.limit.as_secs());
            out.push(publish(&o.doc.uri, &o.version, vec![server_warning(&m)]));
        }
        if self.stuck >= MAX_STUCK {
            // (nothing is checked from here on: what is shown would go stale)
            out.extend(self.docs.values().map(|o| publish(&o.doc.uri, &o.version, vec![])));
            let m = "zsc: several checks did not end, so files are no longer checked. Restart the language server to check them again";
            out.push(json!({"jsonrpc": "2.0", "method": "window/showMessage", "params": {"type": 1, "message": m}}));
        }
    }
}

fn spawn_worker(id: u32, check: Check, zustc: PathBuf, current: Arc<AtomicU64>, events: Sender<Ev>) -> io::Result<Sender<Job>> {
    let (tx, rx) = channel::<Job>();
    std::thread::Builder::new().name("check".into()).stack_size(analysis::STACK).spawn(move || {
        // each file's last Rust and zustc's answer: most edits are outside of it
        let mut answers: HashMap<String, Answer> = HashMap::new();
        for job in rx {
            if run_job(&job, id, check, &zustc, &current, &events, &mut answers).and_then(|()| events.send(Ev::Done { worker: id }).ok()).is_none() {
                return;
            }
        }
    })?;
    Ok(tx)
}

struct Answer {
    rust: String,
    /// when zustc was built: a new one answers anew
    zustc: Option<SystemTime>,
    outcome: Outcome,
}

/// None: the server has ended
fn run_job(job: &Job, id: u32, check: Check, zustc: &Path, current: &AtomicU64, events: &Sender<Ev>, answers: &mut HashMap<String, Answer>) -> Option<()> {
    // (a change makes the rest of this job stale)
    let stale = || current.load(Ordering::Relaxed) != job.generation;
    let send = |d: &Doc, found: Option<Vec<Value>>| events.send(Ev::Checked { worker: id, generation: job.generation, uri: d.uri.clone(), found }).ok();
    let built = std::fs::metadata(zustc).and_then(|m| m.modified()).ok();
    answers.retain(|u, _| job.open.contains(u));
    let mut left = vec![];
    for d in &job.docs {
        if stale() {
            return Some(());
        }
        let Ok((mut found, rust)) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(d, &job.sources))) else {
            send(d, None)?;
            continue;
        };
        let known = rust.as_ref().and_then(|r| answers.get(&d.uri).filter(|a| a.rust == r.text && a.zustc == built));
        match (rust, known.map(|a| a.outcome.clone())) {
            (Some(r), Some(o)) => found.extend(rust_diagnostics(d, &r, &o)),
            (Some(r), None) if r.names_files => found.extend(rust_diagnostics(d, &r, &Outcome::Failed("it names other files, which are looked for where the build writes it".into()))),
            (Some(r), None) => left.push((d, r, found.clone())),
            (None, _) => {}
        }
        send(d, Some(found))?;
    }
    for (d, r, mut found) in left {
        let outcome = rustcheck::run(zustc, &r.text, &stale);
        if outcome == Outcome::Canceled {
            return Some(());
        }
        found.extend(rust_diagnostics(d, &r, &outcome));
        send(d, Some(found))?;
        if let Outcome::Checked(_) = outcome {
            answers.insert(d.uri.clone(), Answer { rust: r.text, zustc: built, outcome });
        }
    }
    Some(())
}

fn rust_diagnostics(d: &Doc, r: &Rust, o: &Outcome) -> Vec<Value> {
    let text = Lines::new(&d.text);
    match o {
        Outcome::Checked(errs) => {
            // (an instance's name is its function's, `$` and its types)
            let fn_pos = |js: &str| r.fns.iter().filter(|(n, _)| js.strip_prefix(n.as_str()).is_some_and(|t| t.is_empty() || t.starts_with('$'))).max_by_key(|f| f.0.len()).map(|f| f.1);
            let place = |(pos, m): &Diag| diagnostic(text.range(if *pos == Pos::default() { r.first } else { *pos }), 1, m);
            rustcheck::place_errors(errs, &r.pieces, &fn_pos).iter().map(place).collect()
        }
        // (not the file's error: a note)
        Outcome::Failed(why) => vec![diagnostic(text.range(r.first), 3, &format!("the Rust of this file is not checked: {why}"))],
        Outcome::Canceled => vec![],
    }
}

/// The diagnostics of a file, as LSP writes them
fn check(d: &Doc, sources: &Sources) -> (Vec<Value>, Option<Rust>) {
    let a = analysis::analyze(&d.text, &d.path, sources, Target::default());
    let text = Lines::new(&d.text);
    let here = |severity: u32, (pos, m): &Diag| diagnostic(text.range(*pos), severity, m);
    let mut out: Vec<Value> = a.errors.iter().map(|e| here(1, e)).chain(a.warnings.iter().map(|w| here(2, w))).collect();
    for (import, e) in &a.imports {
        let Some((file, src)) = &e.file else {
            out.push(here(1, &(e.pos, e.msg.clone())));
            continue;
        };
        // (an error inside the imported file, shown at the import, with a link to it)
        let name = Path::new(file).file_name().map_or(file.clone(), |f| f.to_string_lossy().to_string());
        let mut v = here(1, &(*import, format!("{name}:{}:{}: {}", e.pos.line, e.pos.col + 1, e.msg)));
        v["relatedInformation"] = json!([{"location": {"uri": path_uri(&sources.key(Path::new(file))), "range": Lines::new(src).range(e.pos)}, "message": e.msg}]);
        out.push(v);
    }
    if !a.ok() {
        return (out, None);
    }
    let (mut items, mut info) = (a.items, a.info);
    ast::desugar_methods(&mut items, &mut info);
    let opts = emit::Options { jsx_runtime: "react/jsx-runtime", shared_runtime: true, all_js: false, no_simd: false };
    match emit::module(&items, &info, &opts) {
        Ok(m) => {
            let rust = wasm::generate(&items, m.lowered, &m.raw, "x.wasm").map(|w| rust_of(&items, w));
            (out, rust)
        }
        Err(errors) => {
            out.extend(errors.iter().map(|e| here(1, e)));
            (out, None)
        }
    }
}

fn rust_of(items: &[Item], w: wasm::Wasm) -> Rust {
    let mut fns = vec![];
    let mut first = None;
    let mut names_files = false;
    for it in items {
        match it {
            Item::Fn { name, pos, wasm, simd, .. } => {
                fns.push((name.clone(), *pos));
                if *wasm || *simd {
                    first = first.or(Some(*pos));
                }
            }
            Item::WasmFn { text, pos: at, .. } | Item::WasmRaw(text, at) => {
                first = first.or(Some(*at));
                names_files |= rustcheck::names_files(text);
            }
            _ => {}
        }
    }
    Rust { text: w.rust, pieces: w.pieces, fns, first: first.unwrap_or_default(), names_files }
}

fn diagnostic(range: Value, severity: u32, m: &str) -> Value {
    json!({"range": range, "severity": severity, "source": "zsc", "message": m})
}

/// About the checker, not the file: at its start
fn server_warning(m: &str) -> Value {
    diagnostic(json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}), 2, m)
}

fn publish(uri: &str, version: &Value, diagnostics: Vec<Value>) -> Value {
    let mut p = json!({"uri": uri, "diagnostics": diagnostics});
    if version.is_i64() {
        p["version"] = version.clone();
    }
    json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": p})
}

fn error(id: Value, code: i32, m: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": m}})
}

/// Places in a text. zsc counts lines by `\n` and columns in characters; LSP counts `\r` alone as a line's end too, and
/// columns in UTF-16 units
struct Lines<'a> {
    text: &'a str,
    /// where each of zsc's lines starts
    zsc: Vec<usize>,
    /// where each of LSP's does
    lsp: Vec<usize>,
}

impl<'a> Lines<'a> {
    fn new(text: &'a str) -> Lines<'a> {
        let b = text.as_bytes();
        let zsc = std::iter::once(0).chain((0..b.len()).filter(|&i| b[i] == b'\n').map(|i| i + 1)).collect();
        let lsp = std::iter::once(0).chain((0..b.len()).filter(|&i| b[i] == b'\n' || b[i] == b'\r' && b.get(i + 1) != Some(&b'\n')).map(|i| i + 1)).collect();
        Lines { text, zsc, lsp }
    }

    fn offset(&self, p: Pos) -> usize {
        // (line 0 is the prelude's: the file's start)
        let Some(l) = (p.line as usize).checked_sub(1) else { return 0 };
        let Some(&start) = self.zsc.get(l) else { return self.text.len() };
        self.text[start..].char_indices().nth(p.col as usize).map_or(self.text.len(), |(i, _)| start + i)
    }

    fn position(&self, at: usize) -> Value {
        let line = self.lsp.partition_point(|&s| s <= at) - 1;
        json!({"line": line, "character": self.text[self.lsp[line]..at].encode_utf16().count()})
    }

    /// The token at a place: a word, a number, a string on one line, or one character
    fn range(&self, p: Pos) -> Value {
        let at = self.offset(p);
        let rest = &self.text[at..];
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let len = match rest.chars().next() {
            None | Some('\n' | '\r') => 0,
            Some('@') => 1 + rest[1..].find(|c| !word(c)).unwrap_or(rest.len() - 1),
            Some(c) if word(c) => rest.find(|c| !word(c)).unwrap_or(rest.len()),
            Some('"') => {
                let line = &rest[..rest.find(['\n', '\r']).unwrap_or(rest.len())];
                let mut escaped = false;
                let end = line.char_indices().skip(1).find(|&(_, c)| {
                    let end = c == '"' && !escaped;
                    escaped = c == '\\' && !escaped;
                    end
                });
                end.map_or(line.len(), |(i, _)| i + 1)
            }
            Some(c) => c.len_utf8(),
        };
        json!({"start": self.position(at), "end": self.position(at + len)})
    }
}

/// The path of a `file:` URI. Another URI's document (one never saved) has a path nothing is at, so its relative
/// imports fail instead of reading files near the server
fn uri_path(uri: &str) -> PathBuf {
    let Some(rest) = uri.strip_prefix("file://") else {
        return Path::new("/zsc-unsaved").join(uri.replace(['/', '\\'], "_"));
    };
    // (`file://host/path`: the host is dropped)
    let b = rest[rest.find('/').unwrap_or(0)..].as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let hex = |k: usize| b.get(k).and_then(|&c| (c as char).to_digit(16));
        if b[i] == b'%'
            && let (Some(h), Some(l)) = (hex(i + 1), hex(i + 2))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    let s = String::from_utf8_lossy(&out).to_string();
    // (`/c:/x` on Windows)
    if cfg!(windows) && s.as_bytes().get(2) == Some(&b':') { s[1..].into() } else { s.into() }
}

fn path_uri(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    // (a canonical path on Windows)
    let s = s.strip_prefix("//?/").unwrap_or(&s);
    let mut out = String::from(if s.starts_with('/') { "file://" } else { "file:///" });
    for &c in s.as_bytes() {
        if c.is_ascii_alphanumeric() || b"/-_.~".contains(&c) {
            out.push(c as char);
        } else {
            out.push_str(&format!("%{c:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_are_utf16() {
        let l = Lines::new("a\r\nlet s = \"😀é\"; bad\rx\n\"ab\\\"c\" z");
        let r = |line, col| l.range(Pos { line, col }).to_string();
        let want = |a: (u32, u32), b: (u32, u32)| json!({"start": {"line": a.0, "character": a.1}, "end": {"line": b.0, "character": b.1}}).to_string();
        assert_eq!(r(2, 8), want((1, 8), (1, 13)));
        assert_eq!(r(2, 14), want((1, 15), (1, 18)));
        // (the `\r` alone: a line for LSP, not for zsc)
        assert_eq!(r(2, 18), want((2, 0), (2, 1)));
        assert_eq!(r(3, 0), want((3, 0), (3, 7)));
        // (the prelude's line, and places past the end)
        assert_eq!(r(0, 0), want((0, 0), (0, 1)));
        assert_eq!(r(9, 9), want((3, 9), (3, 9)));
    }

    /// Runs with the worker's stack, on each .zsc file of a directory
    fn each_file(dir: &str, f: impl Fn(&Path, String) + Send + Sync) {
        std::thread::scope(|s| {
            let run = || {
                for p in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join(dir)).unwrap() {
                    let p = p.unwrap().path();
                    if p.extension().is_some_and(|e| e == "zsc") {
                        f(&p, std::fs::read_to_string(&p).unwrap());
                    }
                }
            };
            std::thread::Builder::new().stack_size(analysis::STACK).spawn_scoped(s, run).unwrap().join().unwrap()
        })
    }

    fn check_text(p: &Path, text: &str) -> Vec<Value> {
        check(&Doc { uri: String::new(), path: p.to_path_buf(), text: text.into() }, &Sources::default()).0
    }

    /// The editor shows what the compiler prints
    #[test]
    fn the_errors_are_the_compilers() {
        each_file("tests/errors", |p, src| {
            let want = src.lines().next().unwrap().strip_prefix("// expect: ").unwrap();
            let got = check_text(p, &src);
            assert!(got.iter().any(|d| d["severity"] == 1 && d["message"].as_str().unwrap().contains(want)), "{}: no `{want}` in {got:?}", p.display());
        });
        each_file("examples", |p, src| {
            let got = check_text(p, &src);
            assert!(got.iter().all(|d| d["severity"] == 2), "{}: {got:?}", p.display());
        });
    }

    /// Edits that still parse and check go through the output passes
    #[test]
    fn edited_files_do_not_panic() {
        for dir in ["examples", "tests"] {
            each_file(dir, |p, src| {
                let words: Vec<(usize, &str)> = src.match_indices(|c: char| !c.is_alphanumeric()).collect();
                for (n, w) in words.windows(2).enumerate().filter(|(n, _)| n % 9 == 0) {
                    let ((a, _), (b, _)) = (w[0], w[1]);
                    let new = ["", "1", "i64", "x", "()", "None", "\"s\"", "f32", "@simd"][n / 9 % 9];
                    check_text(p, &format!("{}{new}{}", &src[..a + src[a..].chars().next().unwrap().len_utf8()], &src[b..]));
                }
            });
        }
    }

    #[test]
    fn uris_and_paths() {
        assert_eq!(uri_path("file:///a%20b/%E3%81%82.zsc"), Path::new("/a b/あ.zsc"));
        assert_eq!(path_uri(Path::new("/a b/あ.zsc")), "file:///a%20b/%E3%81%82.zsc");
        assert_eq!(uri_path("file:///a%zz%"), Path::new("/a%zz%"));
        assert!(uri_path("untitled:../../x").starts_with("/zsc-unsaved"));
    }

    #[test]
    fn messages_are_bounded() {
        let read = |s: &str| read_message(&mut s.as_bytes()).map_err(|e| e.to_string());
        assert_eq!(read("content-length: 2\r\nX: y\r\n\r\n{}"), Ok(Some(b"{}".to_vec())));
        assert_eq!(read(""), Ok(None));
        for bad in ["Content-Length: 99999999999\r\n\r\n", "Content-Length: -1\r\n\r\n", "X: y\r\n\r\n", "Content-Length: 5\r\n\r\n{}", &"x".repeat(9999)] {
            assert!(read(bad).is_err());
        }
    }

    fn open(uri: &str, text: &str) -> Ev {
        Ev::Message(json!({"method": "textDocument/didOpen", "params": {"textDocument": {"uri": uri, "text": text, "version": 1}}}))
    }

    /// Runs a server with a checker of the test's; `drive` sends events and sees the output so far
    fn serve(check: Check, drive: impl FnOnce(&Sender<Ev>, &dyn Fn(&str))) -> (i32, String) {
        #[derive(Clone, Default)]
        struct Out(Arc<std::sync::Mutex<Vec<u8>>>);
        impl Write for Out {
            fn write(&mut self, b: &[u8]) -> io::Result<usize> {
                self.0.lock().unwrap().extend(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let (tx, rx) = channel();
        let (out, mut w) = (Out::default(), Out::default());
        w.0 = out.0.clone();
        let text = move || String::from_utf8(out.0.lock().unwrap().clone()).unwrap();
        let server = Server::new(tx.clone(), check, PathBuf::from("no-zustc"), Duration::from_millis(200));
        let t = std::thread::spawn(move || server.run(rx, &mut w));
        tx.send(Ev::Message(json!({"id": 1, "method": "initialize", "params": {}}))).unwrap();
        let wait = |s: &str| {
            let start = Instant::now();
            while !text().contains(s) {
                assert!(start.elapsed() < Duration::from_secs(20), "no {s} in:\n{}", text());
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        drive(&tx, &wait);
        tx.send(Ev::Message(json!({"id": 2, "method": "shutdown"}))).unwrap();
        tx.send(Ev::Message(json!({"method": "exit"}))).unwrap();
        let code = t.join().unwrap();
        (code, text())
    }

    fn fake(d: &Doc, _: &Sources) -> (Vec<Value>, Option<Rust>) {
        let found = match &*d.text {
            "hang" => loop {
                std::thread::sleep(Duration::from_secs(1));
            },
            "panic" => panic!("a test's panic"),
            t => vec![json!({"message": format!("saw {t}")})],
        };
        (found, None)
    }

    #[test]
    fn a_panic_or_an_endless_check_does_not_end_the_server() {
        let (code, _) = serve(fake, |tx, wait| {
            tx.send(open("file:///a", "panic")).unwrap();
            wait("internal error");
            tx.send(open("file:///b", "fine")).unwrap();
            wait("saw fine");
            tx.send(open("file:///c", "hang")).unwrap();
            wait("was given up");
            // (the files after the one that hangs are checked, and so is that one once it changes)
            tx.send(open("file:///d", "next")).unwrap();
            wait("saw next");
            tx.send(open("file:///c", "mended")).unwrap();
            wait("saw mended");
        });
        assert_eq!(code, 0);
    }

    #[test]
    fn a_text_mended_while_its_check_hangs_is_checked() {
        let (_, out) = serve(fake, |tx, wait| {
            tx.send(open("file:///a", "hang")).unwrap();
            std::thread::sleep(Duration::from_millis(50));
            tx.send(open("file:///a", "mended")).unwrap();
            wait("saw mended");
        });
        assert!(!out.contains("was given up"), "{out}");
    }

    #[test]
    fn checks_stop_after_several_that_do_not_end() {
        let (code, out) = serve(fake, |tx, wait| {
            for n in 1..=MAX_STUCK {
                let uri = format!("file:///{n}");
                tx.send(open(&uri, "hang")).unwrap();
                if n < MAX_STUCK {
                    wait(&format!("{uri}\",\"version"));
                }
            }
            wait("no longer checked");
        });
        assert_eq!(code, 0);
        assert!(!out.contains("saw"));
    }

    #[test]
    fn a_check_that_a_change_overtook_is_dropped() {
        fn slow(d: &Doc, _: &Sources) -> (Vec<Value>, Option<Rust>) {
            std::thread::sleep(Duration::from_millis(if d.text.starts_with("old") { 100 } else { 0 }));
            (vec![json!({"message": format!("saw {}", d.text)})], None)
        }
        let (_, out) = serve(slow, |tx, wait| {
            tx.send(open("file:///a", "old")).unwrap();
            std::thread::sleep(Duration::from_millis(30));
            tx.send(open("file:///a", "new")).unwrap();
            wait("saw new");
        });
        assert!(!out.contains("saw old"), "{out}");
    }
}
