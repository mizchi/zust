//! `zsc lsp`: a language server on stdin / stdout. It shows the errors and warnings of the open files as they are typed,
//! answers what a name is and where it is declared, and
//! offers the names that can stand at a place ([`crate::complete`]).
//!
//! The Rust of a file without other errors is checked by `zustc check` ([`crate::rustcheck`]), after zsc's own checks
//! of all open files have been shown.
//!
//! What it promises, beyond what [`crate::analysis`] does (none of the file's code run, no error that is not real):
//! - diagnostics are those of the text the editor holds: a check that a change overtook is thrown away, and any change
//!   checks the other open files again, since they may import the changed one;
//! - the server outlives the checker: checks run in a thread of their own, a panic there is caught and shown on the
//!   file, and a check that does not end is given up ([`LIMIT`]) while the server goes on answering;
//! - the answer to a question about a name (hover, definition) is about that text too: it waits for the check of the
//!   text, and a question that a change overtook is answered with `ContentModified`. Completion does not wait: the
//!   checker's thread looks at the place before the next file, and while zustc runs.
//!
//! Changes come as the whole text (`TextDocumentSyncKind.Full`): there is no edited copy that could drift from the
//! editor's. Positions are UTF-16, LSP's default.

use crate::analysis::{self, Diag, Sources, Target};
use crate::ast::{self, Item, Pos};
use crate::symbols::{Def, Index, Name};
use crate::complete::{self, Completion, Kind};
use crate::link::Files;
use crate::rustcheck::{self, Outcome, Side};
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
    Server::new(tx, Engine { check, complete }, zustc, LIMIT).run(rx, &mut io::stdout().lock())
}

/// One message's body, or None at the end of the input
pub fn read_message(r: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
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
    /// (`names`: with the first ones of a text)
    Checked { worker: u32, generation: u64, uri: String, found: Option<Vec<Value>>, names: Option<Arc<Names>> },
    /// The worker is done with a job
    Done { worker: u32 },
    /// The names for the question `serial` (null: the search for them panicked)
    Completed { worker: u32, serial: u64, items: Value },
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
    /// all open files, as in `sources`
    open: Vec<(String, PathBuf)>,
    sources: Sources,
}

enum Task {
    Check(Job),
    Complete(Question),
}

struct Question {
    serial: u64,
    doc: Doc,
    sources: Sources,
    at: (u64, u64),
}

/// What the worker runs (a test has its own)
#[derive(Clone, Copy)]
struct Engine {
    check: fn(&Doc, &Sources) -> Found,
    complete: fn(&Doc, &Sources, (u64, u64)) -> Value,
}

#[derive(Default)]
struct Found {
    /// The diagnostics zsc finds
    diagnostics: Vec<Value>,
    /// The Rust left to check: the wasm layer's, the native side's
    rust: Vec<Rust>,
    index: Index,
}

struct Rust {
    side: Side,
    text: String,
    pieces: Vec<wasm::Piece>,
    /// (the native side's: it holds the imported files' too)
    files: Option<Files>,
    /// the functions, and where they are
    fns: Vec<(String, Pos)>,
    /// the first of them, or of the `wasm { }` / `native { }` blocks, whose Rust this is
    first: Pos,
    names_files: bool,
}

/// The names of a text
#[derive(Default)]
struct Names {
    index: Index,
    /// The open files' URIs, by [`Sources::key`]
    uris: Arc<HashMap<PathBuf, String>>,
}

struct Open {
    doc: Doc,
    version: Value,
    /// The generation its text is from
    since: u64,
    /// The generation in which its check did not end: not checked again until something changes
    stuck: Option<u64>,
    /// The names of the text, and the generation they were found in
    names: Option<(u64, Arc<Names>)>,
}

#[derive(Clone, Copy, PartialEq)]
enum About {
    Hover,
    Definition,
    /// (`Some`: the worker that has the question)
    Completion(Option<u32>),
}

/// A question about a place, which waits for its file's check, or for the worker
struct Ask {
    serial: u64,
    id: Value,
    uri: String,
    /// LSP's line and character
    at: (u64, u64),
    about: About,
}

struct Worker {
    tasks: Sender<Task>,
    /// It has a job
    checking: bool,
    /// How many questions it has
    asked: u32,
    /// The running job's
    generation: u64,
    /// The files of the running job without an answer yet, in order
    waiting: Vec<String>,
    /// When what it does is given up (None: idle)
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
    engine: Engine,
    zustc: PathBuf,
    limit: Duration,
    initialized: bool,
    shutdown: bool,
    /// The editor lets the server ask for news of changed files
    watch: bool,
    /// The editor shows Markdown in a hover
    markdown: bool,
    asks: Vec<Ask>,
    /// The last question's number
    serial: u64,
}

impl Server {
    fn new(events: Sender<Ev>, engine: Engine, zustc: PathBuf, limit: Duration) -> Server {
        Server {
            docs: HashMap::new(),
            generation: Arc::default(),
            dirty: false,
            last: String::new(),
            worker: None,
            workers: 0,
            stuck: 0,
            events,
            engine,
            zustc,
            limit,
            initialized: false,
            shutdown: false,
            watch: false,
            markdown: false,
            asks: vec![],
            serial: 0,
        }
    }

    /// Serves until `exit` or the end of the input: the process's exit code
    fn run(mut self, rx: Receiver<Ev>, out: &mut impl Write) -> i32 {
        let code = self.serve(&rx, out);
        // (a running zustc is stopped, and its directory removed)
        self.changed();
        let end = Instant::now() + Duration::from_secs(1);
        while self.worker.as_ref().is_some_and(|w| w.checking) {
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
            let mut replies = vec![];
            // (what has arrived is read before a check starts: of a burst of changes, the last one is checked)
            let ev = match rx.try_recv() {
                Ok(e) => Ok(e),
                Err(_) => {
                    self.ask_worker(&mut replies);
                    self.start_checks();
                    self.answer(&mut replies);
                    if !send(out, std::mem::take(&mut replies)) {
                        return 1;
                    }
                    match self.worker.as_ref().and_then(|w| w.until) {
                        Some(t) => rx.recv_timeout(t.saturating_duration_since(Instant::now())),
                        None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    }
                }
            };
            match ev {
                Ok(Ev::End) | Err(RecvTimeoutError::Disconnected) => return if self.shutdown { 0 } else { 1 },
                Ok(Ev::Message(m)) if m["method"] == "exit" => return if self.shutdown { 0 } else { 1 },
                Ok(Ev::Message(m)) => self.message(m, &mut replies),
                Ok(Ev::NotJson) => replies.push(error(Value::Null, -32700, "the message is not JSON")),
                Ok(Ev::Checked { worker, generation, uri, found, names }) => self.checked(worker, generation, uri, found, names, &mut replies),
                Ok(Ev::Done { worker }) => {
                    if let Some(w) = self.worker.as_mut().filter(|_| worker == self.workers) {
                        w.checking = false;
                        w.waiting.clear();
                        w.until = (w.asked > 0).then(|| Instant::now() + self.limit);
                    }
                }
                Ok(Ev::Completed { worker, serial, items }) => {
                    if let Some(w) = self.worker.as_mut().filter(|_| worker == self.workers) {
                        w.asked -= 1;
                        w.until = (w.asked > 0 || w.checking).then(|| Instant::now() + self.limit);
                    }
                    // (none: canceled, or overtaken by a change)
                    if let Some(k) = self.asks.iter().position(|a| a.serial == serial) {
                        replies.push(json!({"jsonrpc": "2.0", "id": self.asks.remove(k).id, "result": items}));
                    }
                }
                Err(RecvTimeoutError::Timeout) => self.give_up(&mut replies),
            }
            if !send(out, replies) {
                return 1;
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
            let reply = match method {
                "initialize" if !self.initialized => {
                    self.initialized = true;
                    self.watch = p["capabilities"]["workspace"]["didChangeWatchedFiles"]["dynamicRegistration"] == true;
                    self.markdown = p["capabilities"]["textDocument"]["hover"]["contentFormat"].as_array().is_some_and(|f| f.iter().any(|x| x == "markdown"));
                    json!({"jsonrpc": "2.0", "id": id, "result": {
                        "capabilities": {"positionEncoding": "utf-16", "textDocumentSync": {"openClose": true, "change": 1, "save": true}, "hoverProvider": true, "definitionProvider": true, "completionProvider": {"triggerCharacters": [".", ":"]}},
                        "serverInfo": {"name": "zsc", "version": env!("CARGO_PKG_VERSION")},
                    }})
                }
                _ if !self.initialized => error(id.clone(), -32002, "the server is not initialized"),
                "initialize" => error(id.clone(), -32600, "the server is initialized already"),
                _ if self.shutdown => error(id.clone(), -32600, "the server is shutting down"),
                "shutdown" => {
                    self.shutdown = true;
                    out.extend(self.asks.drain(..).map(|a| error(a.id, -32800, "the server is shutting down")));
                    json!({"jsonrpc": "2.0", "id": id, "result": null})
                }
                "textDocument/hover" | "textDocument/definition" | "textDocument/completion" => {
                    let (uri, at) = (&p["textDocument"]["uri"], &p["position"]);
                    let (Some(uri), Some(line), Some(col)) = (uri.as_str(), at["line"].as_u64(), at["character"].as_u64()) else {
                        out.push(error(id.clone(), -32602, "expected a document and a position"));
                        return;
                    };
                    // (answered once the messages that have arrived are read)
                    let about = match method {
                        "textDocument/hover" => About::Hover,
                        "textDocument/definition" => About::Definition,
                        _ => About::Completion(None),
                    };
                    self.serial += 1;
                    self.asks.push(Ask { serial: self.serial, id: id.clone(), uri: uri.to_string(), at: (line, col), about });
                    return;
                }
                _ => error(id.clone(), -32601, &format!("`{method}` is not supported")),
            };
            out.push(reply);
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
            "$/cancelRequest" => {
                if let Some(k) = self.asks.iter().position(|a| a.id == p["id"]) {
                    out.push(error(self.asks.remove(k).id, -32800, "canceled"));
                }
            }
            "textDocument/didOpen" => {
                if let Some(t) = d["text"].as_str() {
                    self.set(uri, t, d["version"].clone(), out);
                }
            }
            "textDocument/didChange" => {
                // (each change is the whole text: the last one counts. One with a range was not asked for, and a text
                // it was not applied to would be checked in place of the editor's)
                let last = p["contentChanges"].as_array().and_then(|c| c.last());
                match last.filter(|c| c.get("range").is_none()).and_then(|c| c["text"].as_str()) {
                    Some(t) if self.docs.contains_key(uri) => self.set(uri, t, d["version"].clone(), out),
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

    fn set(&mut self, uri: &str, text: &str, version: Value, out: &mut Vec<Value>) {
        // (their places are the old text's)
        let (old, asks) = std::mem::take(&mut self.asks).into_iter().partition(|a: &Ask| a.uri == uri);
        self.asks = asks;
        out.extend(old.into_iter().map(|a| error(a.id, -32801, "the text has changed")));
        let doc = Doc { uri: uri.to_string(), path: uri_path(uri), text: text.into() };
        self.last = uri.to_string();
        self.changed();
        let since = self.generation.load(Ordering::Relaxed);
        self.docs.insert(uri.to_string(), Open { doc, version, since, stuck: None, names: None });
    }

    fn changed(&mut self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.dirty = true;
    }

    /// Answers the questions whose file is checked, or will not be
    fn answer(&mut self, out: &mut Vec<Value>) {
        let now = self.generation.load(Ordering::Relaxed);
        // (no check runs or can start)
        let idle = self.worker.as_ref().is_none_or(|w| !w.checking);
        for a in std::mem::take(&mut self.asks) {
            if let About::Completion(_) = a.about {
                self.asks.push(a);
                continue;
            }
            let doc = self.docs.get(&a.uri);
            match doc.and_then(|o| o.names.as_ref().filter(|i| i.0 == now)) {
                Some((_, names)) => {
                    let result = doc.map_or(Value::Null, |o| self.about(o, names, &a));
                    out.push(json!({"jsonrpc": "2.0", "id": a.id, "result": result}));
                }
                None if doc.is_none_or(|o| o.stuck == Some(now)) || idle => out.push(json!({"jsonrpc": "2.0", "id": a.id, "result": null})),
                None => self.asks.push(a),
            }
        }
    }

    fn about(&self, o: &Open, known: &Names, a: &Ask) -> Value {
        let text = Lines::new(&o.doc.text);
        let (from, to, names) = names_at(&text, &known.index, a.at);
        if names.is_empty() {
            return Value::Null;
        }
        if a.about == About::Definition {
            let mut places: Vec<Value> = vec![];
            for n in names {
                let v = match &n.def {
                    Some(Def::Here(p)) => json!({"uri": a.uri, "range": text.range(*p)}),
                    Some(Def::There(path, src, p)) => {
                        // (an open file by the name the editor gave it)
                        let uri = known.uris.get(path).cloned().unwrap_or_else(|| path_uri(path));
                        json!({"uri": uri, "range": Lines::new(src).range(*p)})
                    }
                    None => continue,
                };
                if !places.contains(&v) {
                    places.push(v);
                }
            }
            return if places.is_empty() { Value::Null } else { places.into() };
        }
        let s = names.iter().map(|n| n.text.as_str()).collect::<Vec<_>>().join("\n");
        let contents = if self.markdown {
            // (a file's comments stay in the code block: as Markdown they could load pictures or make links)
            let ticks = s.split(|c| c != '`').map(str::len).max().unwrap_or(0);
            let fence = "`".repeat(ticks.max(2) + 1);
            json!({"kind": "markdown", "value": format!("{fence}zustscript\n{s}\n{fence}")})
        } else {
            json!({"kind": "plaintext", "value": s})
        };
        json!({"contents": contents, "range": {"start": text.position(from), "end": text.position(to)}})
    }

    /// Gives the worker the questions it answers
    fn ask_worker(&mut self, out: &mut Vec<Value>) {
        for mut a in std::mem::take(&mut self.asks) {
            if a.about == About::Completion(None) {
                let sent = match self.docs.get(&a.uri).map(|o| o.doc.clone()) {
                    Some(doc) if self.stuck < MAX_STUCK => {
                        let q = Question { serial: a.serial, doc, sources: self.sources(), at: a.at };
                        self.give(Task::Complete(q))
                    }
                    _ => false,
                };
                if !sent {
                    out.push(json!({"jsonrpc": "2.0", "id": a.id, "result": null}));
                    continue;
                }
                a.about = About::Completion(Some(self.workers));
            }
            self.asks.push(a);
        }
    }

    /// The open files, the last changed one last: of two names of one file, that one counts
    fn open_docs(&self) -> Vec<&Open> {
        let mut docs: Vec<&Open> = self.docs.values().collect();
        docs.sort_by_key(|o| o.since);
        docs
    }

    /// The texts of the open files
    fn sources(&self) -> Sources {
        let mut sources = Sources::default();
        for o in self.open_docs() {
            sources.open(&o.doc.path, o.doc.text.clone());
        }
        sources
    }

    /// Sends the worker a task, starting one if there is none. false: it did not get it
    fn give(&mut self, task: Task) -> bool {
        let job = matches!(task, Task::Check(_));
        if self.worker.is_none() {
            self.workers += 1;
            match spawn_worker(self.workers, self.engine, self.zustc.clone(), self.generation.clone(), self.events.clone()) {
                Ok(tasks) => self.worker = Some(Worker { tasks, checking: false, asked: 0, generation: 0, waiting: vec![], until: None }),
                Err(e) => {
                    eprintln!("zsc lsp: starting the checker's thread: {e}");
                    return false;
                }
            }
        }
        let Some(w) = &mut self.worker else { return false };
        if w.tasks.send(task).is_err() {
            self.worker = None;
            return false;
        }
        w.until = w.until.or(Some(Instant::now() + self.limit));
        if job { w.checking = true } else { w.asked += 1 }
        true
    }

    /// Gives the worker the open files, if something changed and it has no job
    fn start_checks(&mut self) {
        if !self.dirty || self.worker.as_ref().is_some_and(|w| w.checking) || self.stuck >= MAX_STUCK {
            return;
        }
        self.dirty = false;
        let generation = self.generation.load(Ordering::Relaxed);
        let mut docs: Vec<Doc> = self.docs.values().filter(|o| o.stuck != Some(generation)).map(|o| o.doc.clone()).collect();
        if docs.is_empty() {
            return;
        }
        docs.sort_by(|a, b| (a.uri != self.last, &a.uri).cmp(&(b.uri != self.last, &b.uri)));
        let waiting = docs.iter().map(|d| d.uri.clone()).collect();
        let job = Job { generation, docs, open: self.open_docs().iter().map(|o| (o.doc.uri.clone(), o.doc.path.clone())).collect(), sources: self.sources() };
        let had = self.worker.is_some();
        if !self.give(Task::Check(job)) {
            // (a worker that has ended: the next one gets it)
            self.dirty = had;
        } else if let Some(w) = &mut self.worker {
            (w.generation, w.waiting) = (generation, waiting);
        }
    }

    fn checked(&mut self, worker: u32, generation: u64, uri: String, found: Option<Vec<Value>>, names: Option<Arc<Names>>, out: &mut Vec<Value>) {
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
        if let Some(o) = self.docs.get_mut(&uri) {
            // (a check that panicked knows no names)
            if names.is_some() || found.is_none() {
                o.names = Some((generation, names.unwrap_or_default()));
            }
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
        let (lost, asks) = std::mem::take(&mut self.asks).into_iter().partition(|a: &Ask| a.about == About::Completion(Some(self.workers)));
        self.asks = asks;
        out.extend(lost.into_iter().map(|a| json!({"jsonrpc": "2.0", "id": a.id, "result": null})));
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

fn spawn_worker(id: u32, engine: Engine, zustc: PathBuf, current: Arc<AtomicU64>, events: Sender<Ev>) -> io::Result<Sender<Task>> {
    let (tx, rx) = channel::<Task>();
    std::thread::Builder::new().name("check".into()).stack_size(analysis::STACK).spawn(move || {
        // each file's last Rust and zustc's answer: most edits are outside of it
        let mut answers: HashMap<String, Vec<Answer>> = HashMap::new();
        let complete = |q: Question| {
            let items = std::panic::catch_unwind(|| (engine.complete)(&q.doc, &q.sources, q.at)).unwrap_or_default();
            events.send(Ev::Completed { worker: id, serial: q.serial, items }).ok()
        };
        // (during a job only questions come: the server gives the next job after `Done`)
        let questions = || {
            while let Ok(Task::Complete(q)) = rx.try_recv() {
                complete(q);
            }
        };
        while let Ok(task) = rx.recv() {
            let ok = match task {
                Task::Complete(q) => complete(q),
                Task::Check(job) => run_job(&job, id, engine.check, &zustc, &current, &events, &mut answers, &questions).and_then(|()| events.send(Ev::Done { worker: id }).ok()),
            };
            if ok.is_none() {
                return;
            }
        }
    })?;
    Ok(tx)
}

struct Answer {
    side: Side,
    rust: String,
    /// which zustc, and when it was built: a new one answers anew
    zustc: (PathBuf, SystemTime),
    outcome: Outcome,
}

/// None: the server has ended. `questions` answers those that have come
#[allow(clippy::too_many_arguments)]
fn run_job(job: &Job, id: u32, check: fn(&Doc, &Sources) -> Found, zustc: &Path, current: &Arc<AtomicU64>, events: &Sender<Ev>, answers: &mut HashMap<String, Vec<Answer>>, questions: &dyn Fn()) -> Option<()> {
    // (a change makes the rest of this job stale)
    let generation = job.generation;
    let now = current.clone();
    let changed = move || now.load(Ordering::Relaxed) != generation;
    let stale = || {
        questions();
        changed()
    };
    let send = |d: &Doc, found: Option<Vec<Value>>, names: Option<Arc<Names>>| events.send(Ev::Checked { worker: id, generation: job.generation, uri: d.uri.clone(), found, names }).ok();
    // (what is known runs; without it, or its date, no answer is kept)
    let found = rustcheck::find(zustc);
    let zustc = found.as_deref().unwrap_or(zustc);
    let built = found.as_ref().and_then(|p| Some((p.clone(), std::fs::metadata(p).and_then(|m| m.modified()).ok()?)));
    answers.retain(|u, _| job.open.iter().any(|o| o.0 == *u));
    let uris: Arc<HashMap<PathBuf, String>> = Arc::new(job.open.iter().map(|(u, p)| (job.sources.key(p), u.clone())).collect());
    let mut left = vec![];
    for d in &job.docs {
        if stale() {
            return Some(());
        }
        let Ok(Found { diagnostics: mut found, rust, index }) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(d, &job.sources))) else {
            send(d, None, None)?;
            continue;
        };
        let mut unknown = vec![];
        for r in rust {
            let known = answers.get(&d.uri).and_then(|a| a.iter().find(|a| a.side == r.side && a.rust == r.text && Some(&a.zustc) == built.as_ref()));
            match known.map(|a| &a.outcome) {
                Some(o) => add(&mut found, rust_diagnostics(d, &r, o)),
                None if r.names_files => add(&mut found, rust_diagnostics(d, &r, &Outcome::Failed("it names other files, which are looked for where the build writes it".into()))),
                None => unknown.push(r),
            }
        }
        if !unknown.is_empty() {
            left.push((d, unknown, found.clone()));
        }
        send(d, Some(found), Some(Arc::new(Names { index, uris: uris.clone() })))?;
    }
    for (d, rust, mut found) in left {
        for r in rust {
            let outcome = rustcheck::run(zustc, r.side, &r.text, changed.clone(), questions);
            if outcome == Outcome::Canceled {
                return Some(());
            }
            add(&mut found, rust_diagnostics(d, &r, &outcome));
            if let (Outcome::Checked(_), Some(zustc)) = (&outcome, built.clone()) {
                let known = answers.entry(d.uri.clone()).or_default();
                known.retain(|a| a.side != r.side);
                known.push(Answer { side: r.side, rust: r.text, zustc, outcome });
            }
        }
        send(d, Some(found), None)?;
    }
    Some(())
}

/// (both sides may hold one function, and say the same of it)
fn add(found: &mut Vec<Value>, more: Vec<Value>) {
    for v in more {
        if !found.iter().any(|f| f["message"] == v["message"] && (f["range"] == v["range"] || v["severity"] == 3)) {
            found.push(v);
        }
    }
}

fn rust_diagnostics(d: &Doc, r: &Rust, o: &Outcome) -> Vec<Value> {
    let text = Lines::new(&d.text);
    match o {
        Outcome::Checked(errs) => {
            let place = |(pos, m): &Diag| diagnostic(text.range(if *pos == Pos::default() { r.first } else { *pos }), 1, m);
            let show = |p: Pos| r.files.as_ref().map_or(p, |f| f.local(p));
            let mut found = rustcheck::place_errors(errs, &r.pieces, &|js| rustcheck::position(&r.fns, js), &show);
            if let Some(f) = &r.files {
                let (own, others) = f.split(found);
                found = own;
                found.extend(others.iter().map(|(import, e)| (*import, e.at_import())));
            }
            found.iter().map(place).collect()
        }
        // (not the file's error: a note)
        Outcome::Failed(why) => vec![diagnostic(text.range(r.first), 3, &format!("the Rust of this file is not checked: {why}"))],
        Outcome::Canceled => vec![],
    }
}

/// The names that can stand at a place, as LSP writes them
fn complete(d: &Doc, sources: &Sources, at: (u64, u64)) -> Value {
    let Some(at) = Lines::new(&d.text).offset_utf16(at) else { return Value::Null };
    let found = complete::complete(&d.text, at, &d.path, sources);
    let item = |c: &Completion| {
        let kind = match c.kind {
            Kind::Local => 6,
            Kind::Field => 5,
            Kind::Method => 2,
            Kind::Function => 3,
            Kind::Record => 22,
            Kind::Enum => 13,
            Kind::Variant => 20,
            Kind::Type => 7,
            Kind::Param => 25,
            Kind::Bound => 8,
        };
        let mut v = json!({"label": c.label, "kind": kind, "sortText": format!("{}{}", c.group, c.label)});
        if !c.detail.is_empty() {
            v["detail"] = c.detail.clone().into();
        }
        if !c.doc.is_empty() {
            // (not Markdown, as in a hover)
            v["documentation"] = json!({"kind": "plaintext", "value": c.doc});
        }
        v
    };
    found.iter().map(item).collect()
}

/// The diagnostics of a file, as LSP writes them
fn check(d: &Doc, sources: &Sources) -> Found {
    let mut a = analysis::analyze(&d.text, &d.path, sources, Target { index: true, ..Target::default() });
    let index = std::mem::take(&mut a.index);
    let text = Lines::new(&d.text);
    let here = |severity: u32, (pos, m): &Diag| diagnostic(text.range(*pos), severity, m);
    let mut out: Vec<Value> = a.errors.iter().map(|e| here(1, e)).chain(a.warnings.iter().map(|w| here(2, w))).collect();
    for (import, e) in &a.imports {
        let Some((file, src)) = &e.file else {
            out.push(here(1, &(e.pos, e.msg.clone())));
            continue;
        };
        // (an error inside the imported file, shown at the import, with a link to it)
        let mut v = here(1, &(*import, e.at_import()));
        v["relatedInformation"] = json!([{"location": {"uri": path_uri(&sources.name(Path::new(file))), "range": Lines::new(src).range(e.pos)}, "message": e.msg}]);
        out.push(v);
    }
    if !a.ok() {
        return Found { diagnostics: out, rust: vec![], index };
    }
    let (mut items, mut info) = (a.items, a.info);
    ast::desugar_methods(&mut items, &mut info);
    let native = a.linked.and_then(|l| match crate::target::native_module(&l) {
        Ok(m) => m.map(|m| {
            let m = m.after(NATIVE_HEAD);
            rust_of(&l.items, Side::Native, m.text, m.pieces, Some(l.files))
        }),
        Err(_) => {
            out.extend(crate::target::native_errors(Some(&l)).iter().map(|e| here(1, e)));
            None
        }
    });
    crate::target::select(&mut items, &info, &[], false, None);
    let opts = emit::Options { jsx_runtime: "react/jsx-runtime", shared_runtime: true, all_js: false, no_simd: false, marks: false };
    match emit::module(&items, &info, &opts) {
        Ok(m) => {
            let rust = wasm::generate(&items, m.lowered, &m.raw, "x.wasm").map(|w| rust_of(&items, Side::Wasm, w.rust, w.pieces, None));
            Found { diagnostics: out, rust: rust.into_iter().chain(native).collect(), index }
        }
        Err(errors) => {
            out.extend(errors.iter().map(|e| here(1, e)));
            Found { diagnostics: out, rust: vec![], index }
        }
    }
}

/// (a library: the program's `main` is what `--target native` adds)
const NATIVE_HEAD: &str = "#![crate_name = \"zsc_native\"]\n#![crate_type = \"lib\"]\n\n";

/// `text`: the Rust of one side of the file
fn rust_of(items: &[Item], side: Side, text: String, pieces: Vec<wasm::Piece>, files: Option<Files>) -> Rust {
    let mut fns = vec![];
    let mut first = None;
    // (the native side may hold the file's `wasm fn`s too)
    let mut names_files = side == Side::Native && rustcheck::names_files(&text);
    for it in items {
        match it {
            Item::Fn { name, pos, wasm, simd, only, .. } => {
                fns.push((name.clone(), *pos));
                if if side == Side::Wasm { *wasm || *simd } else { *only == Some(ast::Only::Native) } {
                    first = first.or(Some(*pos));
                }
            }
            Item::WasmFn { text, pos: at, .. } | Item::WasmRaw(text, at) if side == Side::Wasm => {
                first = first.or(Some(*at));
                names_files |= rustcheck::names_files(text);
            }
            Item::NativeFn { name, pos: at, .. } if side == Side::Native => {
                fns.push((name.clone(), *at));
                first = first.or(Some(*at));
            }
            Item::NativeRaw(_, at) if side == Side::Native => first = first.or(Some(*at)),
            _ => {}
        }
    }
    Rust { side, text, pieces, files, fns, first: first.unwrap_or_default(), names_files }
}

pub fn send(out: &mut impl Write, messages: Vec<Value>) -> bool {
    messages.iter().all(|m| {
        let body = m.to_string();
        // (an error: the editor is gone)
        write!(out, "Content-Length: {}\r\n\r\n{body}", body.len()).and_then(|()| out.flush()).is_ok()
    })
}

/// The names at a place, and where they start and end (a shorthand `{ x }` is a field and a local). At the border of
/// two, the one that starts there; after a name's last character, that name
fn names_at<'a>(text: &Lines, index: &'a Index, at: (u64, u64)) -> (usize, usize, Vec<&'a Name>) {
    let Some(o) = text.offset_utf16(at) else { return (0, 0, vec![]) };
    // (those on zsc's line: a name is on one)
    let line = text.zsc.partition_point(|&s| s <= o) as u32;
    let first = index.0.partition_point(|n| n.pos.line < line);
    let names = index.0[first..].iter().take_while(|n| n.pos.line == line).map(|n| (text.offset(n.pos), text.offset(Pos { col: n.pos.col + n.len, ..n.pos }), n));
    let names: Vec<_> = names.filter(|n| n.0 <= o && o <= n.1).collect();
    let Some(&(from, to, _)) = names.iter().max_by_key(|n| n.0) else { return (0, 0, vec![]) };
    (from, to, names.into_iter().filter(|n| n.0 == from).map(|n| n.2).collect())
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
pub struct Lines<'a> {
    text: &'a str,
    /// where each of zsc's lines starts
    zsc: Vec<usize>,
    /// where each of LSP's does
    lsp: Vec<usize>,
}

impl<'a> Lines<'a> {
    pub fn new(text: &'a str) -> Lines<'a> {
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

    /// The offset of an LSP place (past a line's end: its end)
    fn offset_utf16(&self, (line, col): (u64, u64)) -> Option<usize> {
        let line = usize::try_from(line).ok()?;
        let start = *self.lsp.get(line)?;
        let end = self.lsp.get(line + 1).copied().unwrap_or(self.text.len());
        let l = self.text[start..end].trim_end_matches(['\r', '\n']);
        let mut n = 0;
        for (i, c) in l.char_indices() {
            n += c.len_utf16() as u64;
            if n > col {
                return Some(start + i);
            }
        }
        Some(start + l.len())
    }

    fn position(&self, at: usize) -> Value {
        let line = self.lsp.partition_point(|&s| s <= at) - 1;
        json!({"line": line, "character": self.text[self.lsp[line]..at].encode_utf16().count()})
    }

    fn range(&self, p: Pos) -> Value {
        let (at, len) = self.token(p);
        json!({"start": self.position(at), "end": self.position(at + len)})
    }

    /// The token at a place, and its length: a word, a number, a string on one line, or one character
    pub fn token(&self, p: Pos) -> (usize, usize) {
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
        (at, len)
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
        check(&Doc { uri: String::new(), path: p.to_path_buf(), text: text.into() }, &Sources::default()).diagnostics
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
        // (an editor does not know the build: exports for both sides are no error)
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/sides/sides.zsc");
        assert_eq!(check_text(&p, &std::fs::read_to_string(&p).unwrap()), Vec::<Value>::new());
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
    fn serve(check: fn(&Doc, &Sources) -> Found, drive: impl FnOnce(&Sender<Ev>, &dyn Fn(&str))) -> (i32, String) {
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
        let server = Server::new(tx.clone(), Engine { check, complete: fake_names }, PathBuf::from("no-zustc"), Duration::from_millis(200));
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

    fn fake_names(d: &Doc, _: &Sources, at: (u64, u64)) -> Value {
        match at.0 {
            1 => panic!("a test's panic"),
            2 => loop {
                std::thread::sleep(Duration::from_secs(1));
            },
            _ => json!([format!("names of {}", d.text)]),
        }
    }

    fn fake(d: &Doc, _: &Sources) -> Found {
        let found = match &*d.text {
            "hang" => loop {
                std::thread::sleep(Duration::from_secs(1));
            },
            "panic" => panic!("a test's panic"),
            t => vec![json!({"message": format!("saw {t}")})],
        };
        Found { diagnostics: found, ..Default::default() }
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

    /// So does one for completion, which the worker answers: before the checks, or after them
    #[test]
    fn completions_are_always_answered() {
        let ask = |id: u32, uri: &str, line: u32| Ev::Message(json!({"id": id, "method": "textDocument/completion", "params": {"textDocument": {"uri": uri}, "position": {"line": line, "character": 0}}}));
        let (code, out) = serve(fake, |tx, wait| {
            tx.send(open("file:///a", "one")).unwrap();
            wait("saw one");
            tx.send(ask(11, "file:///a", 0)).unwrap();
            wait("names of one");
            tx.send(open("file:///a", "two")).unwrap();
            tx.send(ask(12, "file:///a", 0)).unwrap();
            wait("names of two");
            // (one that panics, one of no open file, one that does not end, and one that waits behind it)
            tx.send(ask(13, "file:///a", 1)).unwrap();
            wait("\"id\":13");
            tx.send(ask(14, "file:///none", 0)).unwrap();
            wait("\"id\":14");
            tx.send(ask(15, "file:///a", 2)).unwrap();
            tx.send(ask(16, "file:///a", 0)).unwrap();
            wait("\"id\":15");
            wait("\"id\":16");
            // (canceled, and overtaken by a change, while a check hangs)
            tx.send(open("file:///b", "hang")).unwrap();
            tx.send(ask(17, "file:///b", 0)).unwrap();
            tx.send(Ev::Message(json!({"method": "$/cancelRequest", "params": {"id": 17}}))).unwrap();
            wait("\"id\":17");
            tx.send(ask(18, "file:///b", 0)).unwrap();
            tx.send(open("file:///b", "three")).unwrap();
            wait("saw three");
            tx.send(ask(19, "file:///b", 0)).unwrap();
            wait("names of three");
        });
        assert_eq!(code, 0);
        for id in 11..=19 {
            assert_eq!(out.matches(&format!("\"id\":{id},")).count(), 1, "{id}: {out}");
        }
    }

    /// Every question gets one answer, whatever becomes of its file
    #[test]
    fn questions_are_always_answered() {
        let ask = |id: u32, uri: &str| Ev::Message(json!({"id": id, "method": "textDocument/hover", "params": {"textDocument": {"uri": uri}, "position": {"line": 0, "character": 0}}}));
        let (code, out) = serve(fake, |tx, wait| {
            // (canceled, then overtaken by a change, while a check hangs)
            tx.send(open("file:///a", "hang")).unwrap();
            tx.send(ask(11, "file:///a")).unwrap();
            tx.send(Ev::Message(json!({"method": "$/cancelRequest", "params": {"id": 11}}))).unwrap();
            wait("-32800");
            tx.send(ask(12, "file:///a")).unwrap();
            tx.send(open("file:///a", "hang")).unwrap();
            wait("-32801");
            // (a check that is given up, one that panics)
            tx.send(ask(13, "file:///a")).unwrap();
            wait("\"id\":13");
            tx.send(open("file:///b", "panic")).unwrap();
            tx.send(ask(14, "file:///b")).unwrap();
            wait("\"id\":14");
            tx.send(open("file:///a", "fine")).unwrap();
            tx.send(ask(15, "file:///a")).unwrap();
            wait("\"id\":15");
        });
        assert_eq!(code, 0);
        for id in 11..=15 {
            assert_eq!(out.matches(&format!("\"id\":{id},")).count(), 1, "{id}: {out}");
        }
    }

    #[test]
    fn a_check_that_a_change_overtook_is_dropped() {
        fn slow(d: &Doc, _: &Sources) -> Found {
            std::thread::sleep(Duration::from_millis(if d.text.starts_with("old") { 100 } else { 0 }));
            Found { diagnostics: vec![json!({"message": format!("saw {}", d.text)})], ..Default::default() }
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
