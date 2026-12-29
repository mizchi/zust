//! A minimal LSP server (stdio). Supported: initialize / didOpen / didChange (incremental sync) / didClose /
//! shutdown / exit / textDocument/documentSymbol / workspace/symbol / textDocument/definition / textDocument/references /
//! textDocument/hover / textDocument/completion.
//! Diagnostics on every open / change (publishDiagnostics). A document of a Cargo workspace (the root has a Cargo.toml)
//! is checked with its crate, as `zago check` checks it (mod ws): its modules, its dependencies' interfaces, the open
//! documents in place of their files. That runs on a worker thread: the workspace's plan (build scripts, proc macros)
//! first, then the checks, the edits queued while one runs taken as one. Any other document, and one of a workspace
//! whose plan fails or that no crate reads, is checked alone ([`Session::check`], one Session per document).
//! Unchanged fns are skipped by their "checked" mark, so the response time is proportional to the amount of change.
//! In process ([`Server::new`]) the checks run in [`Server::handle`], so its reply holds the diagnostics; [`run`] (the
//! server over stdio) sends them when they are ready.
//! Symbols are read from the token stream by zust_ide::symbols (as far as can be read even when the syntax is broken). workspace/symbol, definitions and references are
//! looked up in the index of the open documents and of the .rs files under the workspace root (remembered by modification time and size)
//! (zust_ide::navigate::FileIndex). The text and token streams of the workspace are kept only up to `ZUST_ANALYZER_MEM_MB` (default 4) MB,
//! and the files beyond that keep only their definitions and set of names (re-read when references / hover need them, and remembered in an LRU of the same size).

use std::cell::RefCell;
// (Fx hashing: deterministic and cheaper than the std map's random-seeded SipHash)
type HashMap<K, V> = zust_core::fxhash::FxMap<K, V>;
use std::rc::Rc;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use serde_core::ser::{Serialize, SerializeStruct, Serializer};
use serde_json::{Value, json};

use zust_core::session::{Options, Session};
#[cfg(target_os = "linux")]
mod watch;
pub mod ws;
mod library_files;
use library_files::{rs_files, skip_lib};
use zust_ide::navigate::{self, FileIndex, IndexSource, Loc};
use zust_ide::symbols::{self, LineIndex, Symbol};

// A single references or rename response can contain thousands of ranges.
// Serialize the coordinates directly, borrowing the URI from the workspace.
// Keep the same JSON encoder for request IDs, strings and nested values.
struct Position(u32, u32);
struct TextRange(Position, Position);
struct Ranged<T>(TextRange, &'static str, T);
struct Response<'a, T>(&'a Option<Value>, T);

impl Serialize for Position {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut obj = s.serialize_struct("Position", 2)?;
        obj.serialize_field("character", &self.1)?;
        obj.serialize_field("line", &self.0)?;
        obj.end()
    }
}

impl Serialize for TextRange {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut obj = s.serialize_struct("Range", 2)?;
        obj.serialize_field("end", &self.1)?;
        obj.serialize_field("start", &self.0)?;
        obj.end()
    }
}

impl<T: Serialize> Serialize for Ranged<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut obj = s.serialize_struct("Ranged", 2)?;
        obj.serialize_field("range", &self.0)?;
        obj.serialize_field(self.1, &self.2)?;
        obj.end()
    }
}

impl<T: Serialize> Serialize for Response<'_, T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut obj = s.serialize_struct("Response", 3)?;
        obj.serialize_field("id", self.0)?;
        obj.serialize_field("jsonrpc", "2.0")?;
        obj.serialize_field("result", &self.1)?;
        obj.end()
    }
}

fn reply(id: &Option<Value>, result: impl Serialize) -> String {
    serde_json::to_string(&Response(id, result)).unwrap()
}

// Reference lists commonly contain thousands of locations in the same
// file. Escape each consecutive URI once. All strings and the ID still
// use serde_json, only the fixed field names and unsigned coordinates
// are appended directly.
fn locations_reply(id: &Option<Value>, locations: &[(&str, TextRange)]) -> String {
    fn pos(out: &mut String, p: &Position) {
        let mut digits = itoa::Buffer::new();
        out.push_str(r#"{"character":"#);
        out.push_str(digits.format(p.1));
        out.push_str(r#","line":"#);
        out.push_str(digits.format(p.0));
        out.push('}');
    }

    let mut out = String::with_capacity(64 + locations.len() * 160);
    out.push_str(r#"{"id":"#);
    out.push_str(&serde_json::to_string(id).unwrap());
    out.push_str(r#","jsonrpc":"2.0","result":["#);
    let mut last = None;
    let mut encoded = String::new();
    for &(uri, ref range) in locations {
        if last.is_some() { out.push(','); }
        if last != Some(uri) {
            encoded = serde_json::to_string(uri).unwrap();
            last = Some(uri);
        }
        out.push_str(r#"{"range":{"end":"#);
        pos(&mut out, &range.1);
        out.push_str(r#","start":"#);
        pos(&mut out, &range.0);
        out.push_str(r#"},"uri":"#);
        out.push_str(&encoded);
        out.push('}');
    }
    out.push_str("]}");
    out
}

/// An open document
struct Doc {
    s: Session,
    /// The text, and the diagnostics / symbols for it (the symbols are built when asked for)
    text: String,
    /// The version the client gave the text (sent back with its diagnostics)
    version: Value,
    /// A crate check of this text has not answered yet (its diagnostics are not those of the text)
    pending: bool,
    diags: Vec<Value>,
    syms: Option<Vec<Symbol>>,
    /// The index for definitions / references / workspace/symbol (built when asked for)
    idx: Option<FileIndex>,
    /// The table of types is the text's: the session's (the text checked alone), or `ws_table`
    table: bool,
    /// The types its crate's check gave it (in a workspace): the table in place of the session's
    ws_table: Option<ws::Types>,
    /// Which opening of its uri it is (Server::opened): a check of a document closed since, opened again at the same
    /// version, is not of this one's text
    opening: u64,
}

/// An unopened workspace file and its metadata when it was indexed.
struct WsFile {
    uri: String,
    stamp: FileStamp,
    idx: FileIndex,
}

enum IndexTarget<'a> {
    Open(&'a mut Option<FileIndex>),
    Disk(PathBuf, FileStamp),
}

/// Decide which text to retain in layout order, before distributing
/// the independent work. Never queue the whole text of a large tree.
struct PendingIndex<'a> {
    target: IndexTarget<'a>,
    module: Vec<String>,
    krate: u32,
    in_src: bool,
    features: Option<Vec<String>>,
    source: IndexSource,
    slim: bool,
}

impl PendingIndex<'_> {
    fn build(self, cache: Option<&navigate::WorkspaceCache>) -> Option<(PathBuf, Box<WsFile>)> {
        let mut idx = match (&self.target, cache) {
            (IndexTarget::Disk(path, _), Some(cache)) if self.slim =>
                cache.index(path, self.source, self.module, self.features),
            _ => FileIndex::workspace(self.source, self.module, self.features, self.slim),
        };
        idx.in_src = self.in_src;
        idx.krate = self.krate;
        match self.target {
            IndexTarget::Open(slot) => {
                *slot = Some(idx);
                None
            }
            IndexTarget::Disk(path, stamp) => {
                let uri = path_uri(&path);
                Some((path, Box::new(WsFile { uri, stamp, idx })))
            }
        }
    }
}

fn index_batch(batch: &mut Vec<PendingIndex<'_>>, bytes: usize, keep: &mut HashMap<PathBuf, Box<WsFile>>) {
    if batch.is_empty() {
        return;
    }
    let cache = batch.iter().any(|job| job.slim).then(workspace_cache).flatten();
    let n = if batch.len() > 1 && bytes >= 512 << 10 {
        std::thread::available_parallelism().map_or(1, |n| n.get().min(batch.len()).min(4))
    } else {
        1
    };
    if n == 1 {
        keep.extend(batch.drain(..).filter_map(|job| job.build(cache.as_ref())));
        return;
    }
    // Start the largest files first. The calling thread also takes work,
    // including when the OS has no spare thread for a helper.
    batch.sort_unstable_by_key(|job| job.source.text().len());
    let queue = std::sync::Mutex::new(batch);
    std::thread::scope(|scope| {
        let worker = || {
            let mut files = Vec::new();
            loop {
                let job = queue.lock().unwrap().pop();
                let Some(job) = job else { break };
                files.extend(job.build(cache.as_ref()));
            }
            files
        };
        let helpers: Vec<_> = (1..n)
            .filter_map(|_| std::thread::Builder::new().spawn_scoped(scope, worker).ok())
            .collect();
        keep.extend(worker());
        for helper in helpers {
            keep.extend(helper.join().unwrap());
        }
    });
}

/// One LRU entry. A text-only read can later be upgraded without
/// rereading the file or evicting a second entry for the same URI.
struct LoadedFile {
    uri: String,
    index: Rc<FileIndex>,
    indexed: bool,
}

/// A reference search can substitute rebuilt indexes for slim files.
/// Reading just the text for an existing definition leaves the view fixed.
enum IndexUse {
    Fixed,
    MayReload,
}

#[derive(Default, Debug, Clone, Copy, Eq, PartialEq)]
struct FileStamp {
    modified: Option<std::time::SystemTime>,
    size: u64,
    // A file replaced by rename can retain the old length and timestamp.
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

fn file_stamp(md: &std::fs::Metadata) -> FileStamp {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    FileStamp {
        modified: md.modified().ok(),
        size: md.len(),
        #[cfg(unix)]
        identity: (md.dev(), md.ino(), md.ctime(), md.ctime_nsec()),
    }
}

struct ModuleSource {
    stamp: FileStamp,
    text: IndexSource,
    modules: Vec<(Vec<String>, String, Option<String>)>,
    includes: Vec<(bool, String)>,
}

type ModuleSources = HashMap<PathBuf, ModuleSource>;

pub struct Server {
    #[cfg(target_os = "linux")]
    watch: watch::State,
    lookups: RefCell<navigate::Lookups>,
    /// Root positions in the full view, invalidated along with lookups.
    full_roots: std::cell::OnceCell<Vec<(String, usize)>>,
    docs: HashMap<String, Doc>,
    /// The documents opened so far (Doc::opening)
    opened: u64,
    /// The workspace root (initialize's rootUri / rootPath / workspaceFolders)
    root: Option<PathBuf>,
    /// The symbols of the workspace files (those that are not open)
    files: Vec<(PathBuf, Box<WsFile>)>,
    /// The definitions of std / core / alloc (built on a thread after initialize; used by definition / references)
    lib_job: Option<std::thread::JoinHandle<Vec<(String, FileIndex)>>>,
    module_job: Option<std::thread::JoinHandle<ModuleSources>>,
    lib: Vec<(String, FileIndex)>,
    /// The list of workspace files (path, module, crate, whether main). Rebuilt on document changes / file changes
    layout: Option<Vec<(PathBuf, Vec<String>, u32, bool)>>,
    /// Crate number → enabled features (from Cargo.toml's default). Used to drop items excluded by cfg
    feats: HashMap<u32, Vec<String>>,
    /// The size limit (bytes) of the workspace files that keep their text. Those beyond it are made slim
    budget: usize,
    /// Slim files that were re-read. Newer ones at the back. When the total text exceeds budget, the oldest are dropped first
    cache: RefCell<Vec<LoadedFile>>,
    /// Crate names (shown in workspace/symbol): the workspace packages and the std crates (uri is the root file of the main crate)
    crates: Vec<(String, String)>,
    pub exit: bool,
    shutdown: bool,
    /// Crate-level diagnostics (mod ws)
    ws: WsLink,
}

/// What a worker or the reader of the input tells the server
pub enum Ev {
    /// A message from the client
    Msg(String),
    /// The input ended
    Eof,
    /// The workspace's plan is ready, or could not be made (the documents are then checked alone)
    Planned(Result<(), String>),
    /// One worker batch. A close invalidates the whole overlay, including results for sibling files.
    Checked {
        close_generation: u64,
        versions: Vec<(PathBuf, Value, u64)>,
        not_owned: Vec<PathBuf>,
        shown: Option<ws::CheckResult>,
        accepted: std::sync::mpsc::Sender<bool>,
    },
    /// A request is done
    Done,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WsState {
    /// No workspace (no Cargo.toml at the root), or ZUST_ANALYZER_NO_CRATES
    Off,
    /// The worker is not started yet
    Idle,
    /// Started: planning or checking
    On,
    /// The plan failed
    Failed,
}

/// The worker that checks crates: its requests' channel, and where it reports (in process, the server waits for its
/// answer there; over stdio, [`run`] reads it with the client's messages)
struct WsLink {
    state: WsState,
    manifest: Option<PathBuf>,
    tx: Option<std::sync::mpsc::Sender<WsReq>>,
    ev: std::sync::mpsc::Sender<Ev>,
    rx: Option<std::sync::mpsc::Receiver<Ev>>,
    sync: bool,
    /// Changes when a close removes a possible input to an in-flight check.
    close_generation: u64,
}

/// Check the crates of these files, with these texts in place of their files
struct WsReq {
    close_generation: u64,
    changed: Vec<PathBuf>,
    overlay: Vec<(PathBuf, String)>,
    /// The versions of the overlay's documents, and their openings (Doc::opening)
    versions: Vec<(PathBuf, Value, u64)>,
}

/// The worker: plans the workspace, then answers each batch of requests (those queued while it was busy, as one)
fn ws_worker(manifest: PathBuf, rx: std::sync::mpsc::Receiver<WsReq>, ev: std::sync::mpsc::Sender<Ev>) {
    let mut w = match ws::Ws::plan(&manifest) {
        Ok(w) => {
            let _ = ev.send(Ev::Planned(Ok(())));
            w
        }
        Err(e) => {
            let _ = ev.send(Ev::Planned(Err(e)));
            return;
        }
    };
    let mut retry = Vec::new();
    while let Ok(mut r) = rx.recv() {
        let mut changed = std::mem::take(&mut retry);
        let mut n = 0;
        loop {
            n += 1;
            for p in r.changed {
                if !changed.contains(&p) {
                    changed.push(p);
                }
            }
            match rx.try_recv() {
                Ok(next) => r = next,
                Err(_) => break,
            }
        }
        let previous = w.published();
        // (a file no crate read at the last look: look again, a `mod` may have been added since)
        if changed.iter().any(|p| !w.owns(p)) {
            w.refresh(None, &r.overlay);
        }
        let (own, not_owned): (Vec<_>, Vec<_>) = changed.iter().cloned().partition(|p| w.owns(p));
        let shown = w.check_since(&own, &r.overlay, &previous);
        let (accepted, answer) = std::sync::mpsc::channel();
        let batch = Ev::Checked { close_generation: r.close_generation, versions: r.versions, not_owned, shown, accepted };
        if ev.send(batch).is_err() {
            return;
        }
        match answer.recv() {
            Ok(true) => {}
            Ok(false) => {
                // The client never saw this batch's updates or clears. Retry its files along with
                // the close request, relative to the last diagnostics and module tree it did see.
                w.restore_published(previous);
                retry = changed;
            }
            Err(_) => return,
        }
        for _ in 0..n {
            let _ = ev.send(Ev::Done);
        }
    }
}

impl Default for Server {
    fn default() -> Self {
        Self::new()
    }
}

impl Server {
    pub fn new() -> Server {
        Server {
            #[cfg(target_os = "linux")]
            watch: watch::State::default(),
            docs: HashMap::default(),
            opened: 0,
            root: None,
            files: vec![],
            lib_job: None,
            module_job: None,
            lib: vec![],
            layout: None,
            lookups: Default::default(),
            full_roots: Default::default(),
            feats: HashMap::default(),
            budget: std::env::var("ZUST_ANALYZER_MEM_MB").ok().and_then(|v| v.parse::<f64>().ok()).map(|m| (m * 1048576.0) as usize).unwrap_or(4 << 20),
            cache: RefCell::new(vec![]),
            crates: vec![],
            exit: false,
            shutdown: false,
            ws: {
                let (ev, rx) = std::sync::mpsc::channel();
                WsLink { state: WsState::Off, manifest: None, tx: None, ev, rx: Some(rx), sync: true, close_generation: 0 }
            },
        }
    }

    /// Over stdio: the crate checks answer later, as events on the returned channel (with the client's messages,
    /// which go to the returned sender), instead of in handle's reply
    pub fn run_async(&mut self) -> (std::sync::mpsc::Sender<Ev>, std::sync::mpsc::Receiver<Ev>) {
        self.ws.sync = false;
        (self.ws.ev.clone(), self.ws.rx.take().expect("run_async once"))
    }

    /// A path eligible for the workspace overlay, including modules with a custom extension.
    fn ws_path(&self, uri: &str) -> Option<PathBuf> {
        if !matches!(self.ws.state, WsState::Idle | WsState::On) {
            return None;
        }
        let p = uri_path(uri)?;
        let root = self.root.as_ref()?;
        ws::norm(&p).starts_with(ws::norm(root)).then_some(p)
    }

    /// Asks the worker to check the crates of `p` (starting it first), with the open documents of the workspace
    fn ws_request(&mut self, p: PathBuf) -> Vec<String> {
        if self.ws.tx.is_none() {
            let (tx, rx) = std::sync::mpsc::channel();
            let (m, ev) = (self.ws.manifest.clone().unwrap_or_default(), self.ws.ev.clone());
            std::thread::spawn(move || ws_worker(m, rx, ev));
            self.ws.tx = Some(tx);
            self.ws.state = WsState::On;
        }
        let root = self.root.clone().map(|r| ws::norm(&r));
        let mut overlay: Vec<(PathBuf, String)> = vec![];
        let mut versions: Vec<(PathBuf, Value, u64)> = vec![];
        for (u, d) in &self.docs {
            if let Some(q) = uri_path(u).filter(|q| root.as_ref().is_some_and(|r| ws::norm(q).starts_with(r))) {
                versions.push((ws::norm(&q), d.version.clone(), d.opening));
                overlay.push((q, d.text.clone()));
            }
        }
        let sent = self.ws.tx.as_ref().is_some_and(|t| t.send(WsReq { close_generation: self.ws.close_generation, changed: vec![p], overlay, versions }).is_ok());
        if !self.ws.sync || !sent {
            return vec![];
        }
        // (in process: wait for the answer)
        let mut out = vec![];
        while let Some(e) = self.ws.rx.as_ref().and_then(|r| r.recv().ok()) {
            let last = matches!(e, Ev::Done | Ev::Planned(Err(_)));
            out.extend(self.on_event(e));
            if last {
                break;
            }
        }
        out
    }

    /// Handles what a worker tells: the messages to send the client
    pub fn on_event(&mut self, e: Ev) -> Vec<String> {
        match e {
            Ev::Msg(m) => self.handle(&m),
            Ev::Eof | Ev::Done => vec![],
            Ev::Planned(Ok(())) => vec![],
            Ev::Planned(Err(e)) => {
                eprintln!("zust-analyzer: the workspace's crates are not checked together (each document is checked alone): {e}");
                self.ws.state = WsState::Failed;
                self.ws.tx = None;
                let root = self.root.clone().map(|r| ws::norm(&r));
                let uris: Vec<String> = self.docs.keys().filter(|u| uri_path(u).is_some_and(|q| root.as_ref().is_some_and(|r| ws::norm(&q).starts_with(r)))).cloned().collect();
                uris.into_iter().filter_map(|u| self.check_alone(&u)).collect()
            }
            Ev::Checked { close_generation, versions, not_owned, shown, accepted } => {
                let current = close_generation == self.ws.close_generation;
                let _ = accepted.send(current);
                if !current {
                    return vec![];
                }
                let mut out = Vec::new();
                for p in not_owned {
                    out.extend(self.check_alone(&path_uri(&p)));
                }
                let Some((v, types)) = shown else { return out };
                // (the types of the open documents the check read as they are now)
                for (f, t) in types {
                    let Some(doc) = self.docs.iter_mut().find(|(u, _)| uri_path(u).is_some_and(|q| ws::norm(&q) == f)).map(|x| x.1) else { continue };
                    match t {
                        // (no longer read by the crate: no table of its crate's)
                        None => {
                            if doc.ws_table.take().is_some() {
                                doc.table = false;
                            }
                        }
                        Some(t) => {
                            if versions.iter().any(|x| x.0 == f && x.1 == doc.version && x.2 == doc.opening) {
                                doc.ws_table = Some(t);
                                doc.table = true;
                            }
                        }
                    }
                }
                out.extend(self.shown(v, versions));
                out
            }
        }
    }

    /// A crate check's diagnostics: publishDiagnostics of each file
    fn shown(&mut self, v: Vec<(PathBuf, Vec<ws::Diag>)>, versions: Vec<(PathBuf, Value, u64)>) -> Vec<String> {
        v.into_iter()
                .filter_map(|(f, ds)| {
                    let uri = self.docs.keys().find(|u| uri_path(u).is_some_and(|q| ws::norm(&q) == f)).cloned().unwrap_or_else(|| path_uri(&f));
                    // (the version the check read; an open document that has a newer one since waits for its own check)
                    let read = versions.iter().find(|x| x.0 == f);
                    let checked = read.map(|x| x.1.clone()).unwrap_or(Value::Null);
                    let diags: Vec<Value> = ds.iter().map(|d| diag_json(d.line, d.col, &d.msg)).collect();
                    if let Some(doc) = self.docs.get_mut(&uri) {
                        // (also an opening of the uri before this one, at the same version: not this text's)
                        if doc.version != checked || read.is_some_and(|x| x.2 != doc.opening) {
                            return None;
                        }
                        doc.diags = diags.clone();
                        doc.pending = false;
                    }
                    Some(publish(&uri, checked, diags))
                })
                .collect()
    }

    /// The size limit of the workspace files that keep their text (bytes; the default is `ZUST_ANALYZER_MEM_MB`, else 4 MB)
    pub fn set_mem_budget(&mut self, bytes: usize) {
        self.budget = bytes;
    }

    /// Handles 1 message and returns the messages to send back (JSON strings)
    pub fn handle(&mut self, msg: &str) -> Vec<String> {
        let Ok(v) = serde_json::from_str::<Value>(msg) else {
            return vec![json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "parse error"}}).to_string()];
        };
        let method = v["method"].as_str().unwrap_or("");
        let id = v.get("id").cloned();
        let p = &v["params"];
        match method {
            "initialize" => {
                let root = p["rootUri"]
                    .as_str()
                    .and_then(uri_path)
                    .or_else(|| p["rootPath"].as_str().map(PathBuf::from))
                    .or_else(|| p["workspaceFolders"][0]["uri"].as_str().and_then(uri_path));
                // Read and tokenize modules while the client transfers the
                // initial document. Only cache per-file results. Re-read
                // manifests and resolve child paths at the first request.
                self.module_job = root.clone().filter(|r| r.join("Cargo.toml").is_file()).and_then(|root| {
                    std::thread::Builder::new().spawn(move || {
                        let mut sources = ModuleSources::default();
                        cargo_files(&root, &mut sources, true);
                        sources
                    }).ok()
                });
                self.root = root;
                if self.ws.state == WsState::Off && std::env::var_os("ZUST_ANALYZER_NO_CRATES").is_none() {
                    if let Some(m) = self.root.as_ref().map(|r| r.join("Cargo.toml")).filter(|m| m.is_file()) {
                        self.ws.manifest = Some(m);
                        self.ws.state = WsState::Idle;
                    }
                }
                if self.lib_job.is_none() && std::env::var_os("ZUST_ANALYZER_NO_STD").is_none() {
                    let r = self.root.clone();
                    self.lib_job = Some(std::thread::spawn(move || {
                        let mut v = index_std();
                        if let Some(r) = r {
                            if std::env::var_os("ZUST_ANALYZER_NO_DEPS").is_none() {
                                v.extend(index_deps(&r));
                            }
                        }
                        v
                    }));
                }
                vec![reply(&id, json!({
                    "capabilities": { "textDocumentSync": 2, "documentSymbolProvider": true, "workspaceSymbolProvider": true, "definitionProvider": true, "referencesProvider": true,
                        "hoverProvider": true, "completionProvider": { "triggerCharacters": [".", ":"] },
                        "renameProvider": { "prepareProvider": true }, "signatureHelpProvider": { "triggerCharacters": ["(", ","] }, "documentHighlightProvider": true },
                    "serverInfo": { "name": "zustc", "version": env!("CARGO_PKG_VERSION") }
                }))]
            }
            "textDocument/documentSymbol" => {
                let uri = p["textDocument"]["uri"].as_str().unwrap_or("").to_string();
                vec![reply(&id, self.document_symbols(&uri))]
            }
            "workspace/symbol" => {
                let q = p["query"].as_str().unwrap_or("").to_string();
                vec![reply(&id, self.workspace_symbols(&q))]
            }
            "textDocument/definition" | "textDocument/references" => {
                let uri = p["textDocument"]["uri"].as_str().unwrap_or("").to_string();
                let (line, ch) = (p["position"]["line"].as_u64().unwrap_or(0) as u32, p["position"]["character"].as_u64().unwrap_or(0) as u32);
                let refs = method == "textDocument/references";
                let decl = p["context"]["includeDeclaration"].as_bool().unwrap_or(true);
                vec![self.navigate(&uri, line, ch, refs, decl, &id)]
            }
            "textDocument/hover" | "textDocument/completion" => {
                let uri = p["textDocument"]["uri"].as_str().unwrap_or("").to_string();
                let (line, ch) = (p["position"]["line"].as_u64().unwrap_or(0) as u32, p["position"]["character"].as_u64().unwrap_or(0) as u32);
                let r = if method == "textDocument/hover" { self.hover(&uri, line, ch) } else { self.complete(&uri, line, ch) };
                vec![reply(&id, r)]
            }
            // (an extension for investigation: the type of the expression that ends at the token at that position)
            "zustc/typeAt" => {
                let uri = p["textDocument"]["uri"].as_str().unwrap_or("").to_string();
                let (line, ch) = (p["position"]["line"].as_u64().unwrap_or(0) as u32, p["position"]["character"].as_u64().unwrap_or(0) as u32);
                let r = self.at(&uri, line, ch, IndexUse::Fixed, |srv, ws, idx, fi, off| {
                    let typed = |o: usize| srv_typed(srv, ws[fi].0, idx[fi], o);
                    navigate::type_at_with(idx, fi, off, &typed)
                }).flatten();
                vec![reply(&id, json!(r))]
            }
            "textDocument/documentHighlight" | "textDocument/signatureHelp" | "textDocument/prepareRename" | "textDocument/rename" => {
                let uri = p["textDocument"]["uri"].as_str().unwrap_or("").to_string();
                let (line, ch) = (p["position"]["line"].as_u64().unwrap_or(0) as u32, p["position"]["character"].as_u64().unwrap_or(0) as u32);
                let r = match method {
                    "textDocument/documentHighlight" => Ok(self.highlight(&uri, line, ch, &id)),
                    "textDocument/signatureHelp" => Ok(reply(&id, self.signature_help(&uri, line, ch))),
                    "textDocument/prepareRename" => self.prepare_rename(&uri, line, ch).map(|v| reply(&id, v)),
                    _ => self.rename(&uri, line, ch, p["newName"].as_str().unwrap_or(""), &id),
                };
                vec![match r {
                    Ok(v) => v,
                    // (RequestFailed: show the reason in the editor)
                    Err(m) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32803, "message": m}}).to_string(),
                }]
            }
            "shutdown" => {
                self.shutdown = true;
                vec![reply(&id, Value::Null)]
            }
            "exit" => {
                self.exit = true;
                vec![]
            }
            "textDocument/didOpen" => {
                let uri = p["textDocument"]["uri"].as_str().unwrap_or("").to_string();
                let text = p["textDocument"]["text"].as_str().unwrap_or("");
                self.diagnose(uri, text, p["textDocument"]["version"].clone())
            }
            "textDocument/didChange" => {
                let uri = p["textDocument"]["uri"].as_str().unwrap_or("").to_string();
                let Some(changes) = p["contentChanges"].as_array().filter(|a| !a.is_empty()) else {
                    return vec![];
                };
                // Incremental sync (textDocumentSync = 2): each change replaces its range (UTF-16 columns) of the text
                // the one before it left, in order; one without a range is the full text. (An edit sends what it
                // changed, not the whole file: the message of a large file is no longer read whole per keystroke)
                let mut text: Option<String> = None;
                for c in changes {
                    let Some(t) = c["text"].as_str() else { continue };
                    let r = &c["range"];
                    if r.is_null() {
                        text = Some(t.to_string());
                        continue;
                    }
                    let cur = text.get_or_insert_with(|| self.docs.get(&uri).map(|d| d.text.clone()).unwrap_or_default());
                    let at = |q: &Value| {
                        let (line, ch) = (q["line"].as_u64().unwrap_or(0) as u32, q["character"].as_u64().unwrap_or(0) as u32);
                        offset(cur, line, ch).unwrap_or(cur.len())
                    };
                    let (a, b) = (at(&r["start"]), at(&r["end"]));
                    cur.replace_range(a..b.max(a), t);
                }
                let Some(text) = text else { return vec![] };
                self.diagnose(uri, &text, p["textDocument"]["version"].clone())
            }
            "textDocument/didClose" => {
                let uri = p["textDocument"]["uri"].as_str().unwrap_or("").to_string();
                let mut out = vec![publish(&uri, Value::Null, vec![])];
                self.layout = None;
                if self.docs.remove(&uri).is_some() && self.ws.state == WsState::On {
                    if let Some(path) = self.ws_path(&uri) {
                        self.ws.close_generation += 1;
                        out.extend(self.ws_request(path));
                    }
                }
                out
            }
            _ if id.is_some() => vec![
                json!({
                    "jsonrpc": "2.0", "id": id,
                    "error": {"code": -32601, "message": format!("method not found: {method}")}
                })
                .to_string(),
            ],
            _ => vec![], // Ignore unsupported notifications
        }
    }

    /// A document's new text: its diagnostics (with its crate, or alone)
    fn diagnose(&mut self, uri: String, text: &str, version: Value) -> Vec<String> {
        let opening = self.opened + 1;
        let doc = self
            .docs
            .entry(uri.clone())
            .or_insert_with(|| {
                let mut s = Session::new(Options { jobs: 1, ..Default::default() });
                // (its first edit preprocesses only what it changed)
                s.keep_for_edits();
                // (the types its check gives the expressions: hover's and zustc/typeAt's, before the index's guess)
                s.record_types = true;
                Doc { s, text: String::new(), version: Value::Null, pending: false, diags: vec![], syms: None, idx: None, table: false, ws_table: None, opening }
            });
        if doc.opening == opening {
            self.opened = opening;
        }
        doc.version = version.clone();
        // If the text is the same (just saved, etc.), return the previous diagnostics as they are. The comparison is a memcmp, so cheaper than a hash
        if !doc.text.is_empty() && doc.text == text && !doc.pending {
            return vec![publish(&uri, version, doc.diags.clone())];
        }
        doc.text.clear();
        doc.text.push_str(text);
        doc.syms = None;
        doc.idx = None;
        doc.table = false;
        doc.ws_table = None;
        self.layout = None;
        match self.ws_path(&uri).filter(|p| p.extension().is_some_and(|e| e == "rs")) {
            Some(p) => {
                if let Some(d) = self.docs.get_mut(&uri) {
                    d.pending = true;
                }
                self.ws_request(p)
            }
            None => self.check_alone(&uri).into_iter().collect(),
        }
    }

    /// The document checked alone ([`Session::check`] on its text): its publishDiagnostics
    fn check_alone(&mut self, uri: &str) -> Option<String> {
        let doc = self.docs.get_mut(uri)?;
        let diags: Vec<Value> = doc.s.check(&doc.text).into_iter().map(|d| diag_json(d.line as u32, d.col as u32, &d.msg)).collect();
        doc.diags = diags.clone();
        doc.pending = false;
        doc.table = true;
        doc.ws_table = None;
        Some(publish(uri, doc.version.clone(), diags))
    }

    /// textDocument/documentSymbol: the symbol tree (DocumentSymbol). Reads the file if it is not open
    fn document_symbols(&mut self, uri: &str) -> Value {
        let (text, syms) = match self.docs.get_mut(uri) {
            Some(d) => {
                if d.syms.is_none() {
                    d.syms = Some(symbols::document_symbols(&d.text));
                }
                (d.text.clone(), d.syms.clone().unwrap_or_default())
            }
            None => {
                let Some(text) = uri_path(uri).and_then(|p| std::fs::read_to_string(p).ok()) else { return json!([]) };
                let syms = symbols::document_symbols(&text);
                (text, syms)
            }
        };
        let li = LineIndex::new(&text);
        fn conv(v: &[Symbol], text: &str, li: &LineIndex) -> Vec<Value> {
            v.iter()
                .filter(|s| !s.in_macro)
                .map(|s| {
                    let mut o = json!({
                        "name": s.name,
                        "kind": s.lsp_kind(),
                        "range": range(text, li, s.start, s.end),
                        "selectionRange": range(text, li, s.name_start, s.name_end),
                    });
                    if !s.detail.is_empty() {
                        o["detail"] = json!(s.detail);
                    }
                    if !s.children.is_empty() {
                        o["children"] = json!(conv(&s.children, text, li));
                    }
                    o
                })
                .collect()
        }
        json!(conv(&syms, &text, &li))
    }

    /// Refreshes the indexes of the documents and workspace files and returns the list of (uri, index) (open ones first)
    #[cfg(test)]
    fn workspace(&mut self, with_lib: bool) -> Vec<(&str, &FileIndex)> {
        self.refresh(with_lib);
        self.view(with_lib)
    }

    /// Open documents → workspace files (in path order) → (with with_lib) the std index
    fn view(&self, with_lib: bool) -> Vec<(&str, &FileIndex)> {
        let mut out: Vec<(&str, &FileIndex)> = Vec::with_capacity(
            self.docs.len() + self.files.len() + if with_lib { self.lib.len() } else { 0 }
        );
        for (uri, d) in &self.docs {
            if let Some(ix) = d.idx.as_ref() {
                out.push((uri, ix));
            }
        }
        for (_, f) in &self.files {
            out.push((&f.uri, &f.idx));
        }
        if with_lib {
            for (u, f) in &self.lib {
                out.push((u, f));
            }
        }
        // (crate name → root file: the definition and references of the first name of a `std::..` / `fixture::..` path)
        let collect = || {
            let mut roots: Vec<(String, usize)> = vec![];
            for (i, (u, _)) in out.iter().enumerate() {
                if let Some(n) = lib_crate_root(u) {
                    roots.push((n, i));
                }
            }
            for (n, u) in &self.crates {
                if matches!(n.as_str(), "core" | "alloc" | "std" | "test" | "proc_macro") {
                    continue;
                }
                if let Some(i) = out.iter().position(|x| x.0 == u) {
                    roots.push((n.clone(), i));
                }
            }
            roots
        };
        let roots = if with_lib { self.full_roots.get_or_init(collect).clone() } else { collect() };
        navigate::set_crate_roots(roots);
        out
    }

    /// If ws[i] is slim, rebuild it from the text (remembered in the LRU)
    fn load(&self, ws: &[(&str, &FileIndex)], i: usize) -> Option<Rc<FileIndex>> {
        self.read_file(ws, i, true)
    }

    /// The slim index already has item offsets for hover, signature help
    /// and ranges. Those requests only need the text behind the offsets.
    fn load_text(&self, ws: &[(&str, &FileIndex)], i: usize) -> Option<Rc<FileIndex>> {
        self.read_file(ws, i, false)
    }

    fn read_file(&self, ws: &[(&str, &FileIndex)], i: usize, index: bool) -> Option<Rc<FileIndex>> {
        let &(uri, file) = ws.get(i)?;
        let indexed = index && !file.lib;
        let mut c = self.cache.borrow_mut();
        let text = if let Some(j) = c.iter().position(|x| x.uri == uri) {
            let e = c.remove(j);
            if !indexed || e.indexed {
                let r = e.index.clone();
                c.push(e);
                return Some(r);
            }
            match Rc::try_unwrap(e.index) {
                Ok(f) => f.text,
                Err(f) => f.text.clone(),
            }
        } else {
            std::fs::read_to_string(uri_path(uri)?).ok()?
        };
        let r = Rc::new(if indexed { file.reload(text) } else { file.text_only(text) });
        c.push(LoadedFile { uri: uri.to_owned(), index: r.clone(), indexed });
        let mut total: usize = c.iter().map(|x| x.index.text_len()).sum();
        while total > self.budget && c.len() > 1 {
            total -= c[0].index.text_len();
            c.remove(0);
        }
        Some(r)
    }

    fn disk_unchanged(&mut self) -> bool {
        #[cfg(target_os = "linux")]
        if self.watch.unchanged(&self.files) {
            return true;
        }
        self.files.iter().all(|(p, f)| std::fs::metadata(p).is_ok_and(|md| file_stamp(&md) == f.stamp))
    }

    fn refresh(&mut self, with_lib: bool) {
        if with_lib {
            if let Some(j) = self.lib_job.take() {
                self.lookups.take();
                self.full_roots.take();
                self.lib = j.join().unwrap_or_default();
            }
        }
        let root = self.root.clone();
        let module = |p: &Path| -> Vec<String> {
            match root.as_ref().and_then(|r| p.strip_prefix(r).ok()) {
                Some(rel) => navigate::module_of(&rel.to_string_lossy()),
                None => vec![],
            }
        };
        // (for a Cargo workspace, the files of its module tree; otherwise all .rs under the root)
        // No edits or changes on disk: keep the same workspace order, file
        // indexes and resolved names.
        if self.layout.is_some() && self.docs.values().all(|d| d.idx.is_some())
            && self.disk_unchanged()
        {
            return;
        }
        #[cfg(target_os = "linux")]
        { self.watch = watch::State::default(); }
        self.lookups.take();
        self.full_roots.take();
        let mut sources = self.module_job.take().and_then(|job| job.join().ok()).unwrap_or_default();
        if self.layout.is_none() {
            self.layout = Some(match root.as_ref().map(|r| (r, cargo_files(r, &mut sources, false))) {
                Some((_, Some((v, feats, names)))) => {
                    self.feats = feats;
                    // (crate names: the packages, and the std crates (located at the root of the first package: same as rust-analyzer))
                    self.crates = names.iter().map(|(n, p)| (n.clone(), path_uri(p))).collect();
                    if let Some((_, p)) = names.first() {
                        for n in ["core", "alloc", "std", "test", "proc_macro"] {
                            self.crates.push((n.to_string(), path_uri(p)));
                        }
                    }
                    v
                }
                Some((r, None)) => {
                    let mut ps = vec![];
                    rs_files(r, &mut ps, 0);
                    ps.into_iter().map(|p| (p.clone(), module(&p), 0, in_src(Some(r), &p))).collect()
                }
                None => vec![],
            });
        }
        let layout = self.layout.clone().unwrap_or_default();
        let place: HashMap<&PathBuf, (&Vec<String>, u32, bool)> = layout.iter().map(|x| (&x.0, (&x.1, x.2, x.3))).collect();
        let mut open: Vec<PathBuf> = vec![];
        let mut batch = Vec::new();
        let mut bytes = 0;
        let mut keep = HashMap::with_capacity_and_hasher(layout.len(), Default::default());
        for (uri, d) in self.docs.iter_mut() {
            let p = uri_path(uri).unwrap_or_default();
            if d.idx.is_none() {
                let (m, kr, main) = match place.get(&p) {
                    Some(&(m, kr, main)) => (m.clone(), kr, main),
                    None => (module(&p), 0, in_src(root.as_deref(), &p)),
                };
                let source = sources.remove(&p).map(|s| s.text)
                    .filter(|s| s.text() == d.text).unwrap_or_else(|| d.text.clone().into());
                bytes += source.text().len();
                batch.push(PendingIndex {
                    target: IndexTarget::Open(&mut d.idx), module: m, krate: kr, in_src: main,
                    features: self.feats.get(&kr).cloned(), source, slim: false,
                });
                if bytes >= 16 << 20 || batch.len() >= 1024 {
                    index_batch(&mut batch, bytes, &mut keep);
                    bytes = 0;
                }
            }
            open.push(p);
        }
        if root.is_some() {
            let paths = layout;
            let mut changed = false;
            // (the total size of the files that keep their text: once it exceeds budget, the files from there on are slim)
            let mut full: usize = self.files.iter().filter(|(_, f)| !f.idx.slim).map(|(_, f)| f.idx.text_len()).sum();
            let mut prior: HashMap<_, _> = std::mem::take(&mut self.files).into_iter().collect();
            for (p, pm, kr, main) in paths {
                if open.contains(&p) {
                    continue;
                }
                let Ok(md) = std::fs::metadata(&p) else {
                    // Do not cache a view missing a member of this layout.
                    changed = true;
                    continue;
                };
                let stamp = file_stamp(&md);
                match prior.remove(&p) {
                    Some(f) if f.stamp == stamp => {
                        keep.insert(p, f);
                    }
                    previous => {
                        // (a changed file: its mod declarations may have changed too, so rebuild the list next time)
                        if previous.is_some() {
                            changed = true;
                        }
                        let source = sources.remove(&p).filter(|s| s.stamp == stamp)
                            .map(|s| s.text).unwrap_or_else(|| {
                                let text = if md.len() <= 8 << 20 { std::fs::read_to_string(&p).unwrap_or_default() } else { String::new() };
                                text.into()
                            });
                        let len = source.text().len();
                        let slim = full + len > self.budget;
                        if !slim {
                            full += len;
                        }
                        if !self.cache.get_mut().is_empty() {
                            let u = path_uri(&p);
                            self.cache.get_mut().retain(|x| x.uri != u);
                        }
                        bytes += len;
                        batch.push(PendingIndex {
                            target: IndexTarget::Disk(p, stamp), module: pm, krate: kr, in_src: main,
                            features: self.feats.get(&kr).cloned(), source, slim,
                        });
                        if bytes >= 16 << 20 || batch.len() >= 1024 {
                            index_batch(&mut batch, bytes, &mut keep);
                            bytes = 0;
                        }
                    }
                }
            }
            index_batch(&mut batch, bytes, &mut keep);
            // All requests in this snapshot use the same file order and URIs.
            self.files = keep.into_iter().collect();
            self.files.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            if changed {
                self.layout = None;
            }
        } else {
            index_batch(&mut batch, bytes, &mut keep);
        }
    }

    /// workspace/symbol: by the same rules as rust-analyzer
    /// - those whose names contain the query's characters in order (gaps allowed). A query with uppercase letters is case-sensitive
    /// - types only first (struct / enum / union / trait / type, and crate names). If there are none, everything (except fields, impls, and
    ///   members inside trait impls)
    /// - also include use aliases (the C of `use a::B as C`) and re-exports (`pub use a::B`)
    /// - up to 128, in order of name (lowercased)
    fn workspace_symbols(&mut self, q: &str) -> Value {
        // (std is not included: only the workspace, same as rust-analyzer's default)
        self.refresh(false);
        let ws = self.view(false);
        let case = q.chars().any(|c| c.is_uppercase());
        let ascii = q.is_ascii();
        let matches = |name: &str| -> bool {
            if ascii && (case || name.is_ascii()) {
                let mut it = name.bytes();
                return q.bytes().all(|c| it.any(|x| if case { x == c } else { x.eq_ignore_ascii_case(&c) }));
            }
            let mut it = name.chars();
            q.chars().all(|c| it.any(|x| if case { x == c } else { x.to_lowercase().eq(c.to_lowercase()) }))
        };
        let is_type = |k: u32| matches!(k, 23 | 10 | 11 | 26 | 4);
        // (candidates: (name, kind, uri, range, container))
        let mut hits: Vec<(&str, u32, &str, [u32; 4], &str)> = vec![];
        // Only matching aliases and re-exports need a kind lookup. Keep
        // the first definition in workspace order for duplicate names.
        let mut kind_of: HashMap<&str, Option<u32>> = ws.iter().flat_map(|(_, f)| &f.use_syms)
            .filter(|(name, ..)| matches(name)).map(|(name, ..)| (name.as_str(), None)).collect();
        if !kind_of.is_empty() {
            for (_, f) in &ws {
                for d in &f.defs {
                    if d.owner.is_empty() && let Some(slot) = kind_of.get_mut(d.name.as_str()) {
                        slot.get_or_insert(d.kind.lsp());
                    }
                }
            }
        }
        for (uri, f) in &ws {
            for d in &f.defs {
                if matches!(d.kind, symbols::SymKind::Impl | symbols::SymKind::Field) || (d.container.starts_with("impl") && d.container.contains(" for ")) || !matches(&d.name) {
                    continue;
                }
                let range = if f.slim {
                    // The definition already has both UTF-16 positions.
                    d.pos
                } else {
                    let ((l0, c0), (l1, c1)) = ends(f, d.start, d.end);
                    [l0, c0, l1, c1]
                };
                let c = if d.container.starts_with("impl") { d.owner.as_str() } else { &*d.container };
                hits.push((&d.name, d.kind.lsp(), uri, range, c));
            }
            for (name, l, c, n) in &f.use_syms {
                if let Some(kind) = kind_of.get(name.as_str()) {
                    hits.push((name, kind.unwrap_or(13), uri, [*l, *c, *l, c + n], ""));
                }
            }
        }
        for (name, uri) in &self.crates {
            if matches(name) {
                hits.push((name, 4, uri, [0, 0, 0, 0], ""));
            }
        }
        if hits.iter().any(|h| is_type(h.1)) {
            hits.retain(|h| is_type(h.1));
        }
        hits.sort_by_cached_key(|h| (h.0.to_lowercase(), h.0, h.2, h.3));
        hits.truncate(128);
        json!(hits
            .into_iter()
            .map(|(name, kind, uri, r, c)| {
                let mut o = json!({
                    "name": name,
                    "kind": kind,
                    "location": { "uri": uri, "range": { "start": {"line": r[0], "character": r[1]}, "end": {"line": r[2], "character": r[3]} } },
                });
                if !c.is_empty() {
                    o["containerName"] = json!(c);
                }
                o
            })
            .collect::<Vec<_>>())
    }

    /// Calls f at (line, ch) of uri: (server, ws, list of indexes, file number, byte position)
    fn at<R>(&mut self, uri: &str, line: u32, ch: u32, indexes: IndexUse, f: impl FnOnce(&Self, &[(&str, &FileIndex)], &[&FileIndex], usize, usize) -> R) -> Option<R> {
        self.refresh(true);
        let ws = self.view(true);
        // (an open document or a workspace file; differences in how the uri is written are compared by path)
        let want = uri_path(uri);
        let fi = ws.iter().position(|(u, _)| *u == uri || (want.is_some() && uri_path(u) == want))?;
        let held = if ws[fi].1.slim { Some(self.load(&ws, fi)?) } else { None };
        let mut idx: Vec<&FileIndex> = ws.iter().map(|x| x.1).collect();
        if let Some(h) = held.as_ref() {
            idx[fi] = h;
        }
        let text = &idx[fi].text;
        let off = if idx[fi].lines().has_cr() {
            offset(text, line, ch)?
        } else {
            let start = idx[fi].lines().start(line)?;
            start + offset(&text[start..], 0, ch)?
        };
        let query = || f(self, &ws, &idx, fi, off);
        Some(if held.is_some() {
            query()
        } else if matches!(indexes, IndexUse::MayReload) && idx.iter().any(|i| i.slim && !i.lib) {
            self.lookups.borrow_mut().query_slim(query)
        } else {
            self.lookups.borrow_mut().query(query)
        })
    }

    /// textDocument/definition (refs = false) and textDocument/references (refs = true)
    fn navigate(&mut self, uri: &str, line: u32, ch: u32, refs: bool, decl: bool, id: &Option<Value>) -> String {
        let indexes = if refs { IndexUse::MayReload } else { IndexUse::Fixed };
        self.at(uri, line, ch, indexes, |srv, ws, idx, fi, off| {
            let load = |i: usize| srv.load(ws, i);
            let locs: Vec<Loc> = if refs { navigate::references(idx, fi, off, decl, &load) } else { navigate::definition(idx, fi, off) };
            let mut out = srv.ranges(ws, idx, &locs);
            if !refs && out.len() == 1 {
                let (uri, r) = out.pop().unwrap();
                reply(id, Ranged(r, "uri", uri))
            } else {
                locations_reply(id, &out)
            }
        })
        .unwrap_or_else(|| reply(id, Value::Null))
    }

    /// The URI comes from the workspace even when a slim file has to be
    /// loaded to calculate the UTF-16 positions.
    fn ranges<'a>(&self, ws: &[(&'a str, &FileIndex)], idx: &[&FileIndex], locs: &[Loc]) -> Vec<(&'a str, TextRange)> {
        let mut held: HashMap<usize, Rc<FileIndex>> = HashMap::default();
        locs.iter()
            .map(|l| {
                let mut f = idx[l.file];
                if f.slim && !f.lib && f.lib_pos(l.start).is_none() {
                    if !held.contains_key(&l.file) {
                        if let Some(r) = self.load_text(ws, l.file) {
                            held.insert(l.file, r);
                        }
                    }
                    if let Some(r) = held.get(&l.file) {
                        f = r;
                    }
                }
                let ((l0, c0), (l1, c1)) = ends(f, l.start, l.end);
                (ws[l.file].0, TextRange(Position(l0, c0), Position(l1, c1)))
            })
            .collect()
    }

    /// textDocument/documentHighlight: the references within the same file
    fn highlight(&mut self, uri: &str, line: u32, ch: u32, id: &Option<Value>) -> String {
        self.at(uri, line, ch, IndexUse::MayReload, |srv, ws, idx, fi, off| {
            let load = |i: usize| srv.load(ws, i);
            let locs: Vec<Loc> = navigate::highlights(idx, fi, off, &load);
            reply(id, srv.ranges(ws, idx, &locs).into_iter().map(|(_, r)| Ranged(r, "kind", 1)).collect::<Vec<_>>())
        })
        .unwrap_or_else(|| reply(id, Value::Null))
    }

    /// textDocument/prepareRename (Err is the reason)
    fn prepare_rename(&mut self, uri: &str, line: u32, ch: u32) -> Result<Value, String> {
        self.at(uri, line, ch, IndexUse::Fixed, |srv, ws, idx, fi, off| {
            let l = navigate::prepare_rename(idx, fi, off)?;
            let (_, r) = srv.ranges(ws, idx, &[l]).pop().unwrap();
            Ok(json!({ "range": r, "placeholder": idx[fi].text[l.start..l.end] }))
        })
        .unwrap_or(Err("ファイルが分からない".into()))
    }

    /// textDocument/rename → WorkspaceEdit (Err is the reason)
    fn rename(&mut self, uri: &str, line: u32, ch: u32, new: &str, id: &Option<Value>) -> Result<String, String> {
        self.at(uri, line, ch, IndexUse::MayReload, |srv, ws, idx, fi, off| {
            let load = |i: usize| srv.load(ws, i);
            let edits = navigate::rename(idx, fi, off, new, &load)?;
            let locs: Vec<Loc> = edits.iter().map(|e| e.0).collect();
            let mut changes = std::collections::BTreeMap::new();
            for ((u, r), (_, txt)) in srv.ranges(ws, idx, &locs).into_iter().zip(edits) {
                changes.entry(u).or_insert_with(Vec::new).push(Ranged(r, "newText", txt));
            }
            Ok(reply(id, std::collections::BTreeMap::from([("changes", changes)])))
        })
        .unwrap_or(Err("ファイルが分からない".into()))
    }

    /// textDocument/signatureHelp
    fn signature_help(&mut self, uri: &str, line: u32, ch: u32) -> Value {
        self.at(uri, line, ch, IndexUse::Fixed, |srv, ws, idx, fi, off| {
            let load = |i: usize| srv.load_text(ws, i);
            let Some((sig, params, active, doc)) = navigate::signature_help(idx, fi, off, &load) else { return Value::Null };
            // (the parameter ranges are in UTF-16 columns)
            let u16 = |b: usize| sig[..b].encode_utf16().count();
            let ps: Vec<Value> = params.iter().map(|&(a, e)| json!({ "label": [u16(a), u16(e)] })).collect();
            let mut sg = json!({ "label": sig, "parameters": ps, "activeParameter": active });
            if !doc.is_empty() {
                sg["documentation"] = json!({ "kind": "markdown", "value": doc });
            }
            json!({ "signatures": [sg], "activeSignature": 0, "activeParameter": active })
        })
        .unwrap_or(Value::Null)
    }

    /// textDocument/hover: the signature of the definition (markdown)
    fn hover(&mut self, uri: &str, line: u32, ch: u32) -> Value {
        self.at(uri, line, ch, IndexUse::Fixed, |srv, ws, idx, fi, off| {
            let load = |i: usize| srv.load_text(ws, i);
            let typed = |o: usize| srv_typed(srv, ws[fi].0, idx[fi], o);
            match navigate::hover_with(idx, fi, off, &load, &typed) {
                Some(md) => json!({ "contents": { "kind": "markdown", "value": md } }),
                None => Value::Null,
            }
        })
        .unwrap_or(Value::Null)
    }

    /// textDocument/completion
    fn complete(&mut self, uri: &str, line: u32, ch: u32) -> Value {
        self.at(uri, line, ch, IndexUse::Fixed, |_, _, idx, fi, off| {
            let (items, cut) = navigate::complete(idx, fi, off);
            let items: Vec<Value> = items
                .into_iter()
                .map(|it| {
                    let kind = match (it.local, it.kind) {
                        (true, _) => 6,
                        (_, Some(k)) => completion_kind(k),
                        (_, None) if it.detail == "keyword" => 14,
                        _ => 7,
                    };
                    let mut o = json!({ "label": it.label, "kind": kind });
                    if !it.detail.is_empty() {
                        o["detail"] = json!(it.detail);
                    }
                    o
                })
                .collect();
            let mut result = json!({ "isIncomplete": cut });
            result["items"] = Value::Array(items);
            result
        })
        .unwrap_or(Value::Null)
    }
}

/// Symbol kind → LSP CompletionItemKind
fn completion_kind(k: symbols::SymKind) -> u32 {
    use symbols::SymKind as K;
    match k {
        K::Method => 2,
        K::Function => 3,
        K::Field => 5,
        K::Module => 9,
        K::Struct | K::Union | K::TypeAlias => 22,
        K::Enum => 13,
        K::Variant => 20,
        K::Trait => 8,
        K::Const | K::Static => 21,
        K::Macro => 15,
        _ => 1,
    }
}

/// Whether p is under the crate's src (build.rs / tests / examples / benches are outside)
fn in_src(root: Option<&Path>, p: &Path) -> bool {
    let rel = match root.and_then(|r| p.strip_prefix(r).ok()) {
        Some(r) => r,
        None => return true,
    };
    rel.components().any(|c| c.as_os_str() == "src")
}

fn cache_root() -> Option<PathBuf> {
    std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".cache")))
}

fn workspace_cache() -> Option<navigate::WorkspaceCache> {
    if std::env::var_os("ZUST_ANALYZER_NO_WORKSPACE_CACHE").is_some() {
        return None;
    }
    navigate::WorkspaceCache::new(cache_root()?.join("zust/workspace-index"))
}

/// Only index libraries on disk. Workspace documents and unsaved
/// text never enter this cache.
fn library_cache() -> navigate::LibraryCache {
    navigate::LibraryCache::new(cache_root().filter(|_| std::env::var_os("ZUST_ANALYZER_NO_LIBRARY_CACHE").is_none())
        .map(|d| d.join("zust/library-index")))
}

/// The index of the definitions of std / core / alloc (the rust-src of rustc --print sysroot; empty if there is none)
fn index_std() -> Vec<(String, FileIndex)> {
    let sysroot = std::env::var("ZUST_ANALYZER_SYSROOT").ok().or_else(|| {
        let o = std::process::Command::new("rustc").args(["--print", "sysroot"]).output().ok()?;
        Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
    });
    let Some(sysroot) = sysroot else { return vec![] };
    let lib = Path::new(&sysroot).join("lib/rustlib/src/rust/library");
    let mut out = vec![];
    let mut cache = library_cache();
    if std::env::var_os("ZUST_ANALYZER_NO_LIBRARY_CACHE").is_none() {
        cache = cache.with_bundle(include_bytes!(concat!(env!("OUT_DIR"), "/sysroot.idx")));
    }
    for (ki, krate) in ["core", "alloc", "std"].into_iter().enumerate() {
        let dir = lib.join(krate).join("src");
        let mut paths = vec![];
        rs_files(&dir, &mut paths, 0);
        for p in paths {
            let rel = p.strip_prefix(&lib).map(|r| r.to_string_lossy().into_owned()).unwrap_or_default();
            // (internal implementation (sys), tests, and things for other OSes are left out: 40% of the definitions)
            if skip_lib(&rel) {
                continue;
            }
            let Ok(text) = std::fs::read(&p) else { continue };
            // (even if one file crashes due to a bug in how the index is built, the whole std index is not lost: only that file is skipped)
            let m = navigate::module_of(&rel);
            match std::panic::catch_unwind(|| cache.index_bytes(&p, text, m)) {
                Ok(None) => continue,
                Ok(Some(mut ix)) => {
                    // (a number per library crate: to look for the file of `mod x;` within the same crate)
                    ix.krate = navigate::LIB_KRATE_BASE + ki as u32;
                    out.push((path_uri(&p), ix))
                }
                Err(_) => eprintln!("zust-analyzer: {rel} の索引を作れなかった (飛ばす)"),
            }
        }
    }
    out
}

/// If uri is the root file of a library crate (`…/library/std/src/lib.rs`, `…/registry/src/…/serde_json-1.0.0/src/lib.rs`), its name
fn lib_crate_root(uri: &str) -> Option<String> {
    let dir = uri.strip_suffix("/src/lib.rs")?;
    let last = dir.rsplit('/').next()?;
    if dir.contains("/rustlib/src/rust/library/") {
        return Some(last.to_string());
    }
    if dir.contains("/registry/src/") {
        let (n, v) = last.rsplit_once('-')?;
        return v.starts_with(|c: char| c.is_ascii_digit()).then(|| n.replace('-', "_"));
    }
    None
}

/// The sources of the dependency crates (those among the workspace packages' `[dependencies]` / `[dev-dependencies]` / `[build-dependencies]`
/// that are not path ones): under src in cargo's registry (`$CARGO_HOME/registry/src/*/name-version`). The version comes from Cargo.lock.
/// Made into a library index (definitions and pub use only), like std
fn index_deps(root: &Path) -> Vec<(String, FileIndex)> {
    let Ok(top) = std::fs::read_to_string(root.join("Cargo.toml")) else { return vec![] };
    // (the packages' Cargo.toml: the root and members)
    let mut tomls = vec![top.clone()];
    if let Some(i) = top.find("members") {
        if let (Some(a), Some(b)) = (top[i..].find('['), top[i..].find(']')) {
            for m in top[i + a + 1..i + b].split(',') {
                let m = m.trim().trim_matches('"').trim();
                if !m.is_empty() && !m.contains('*') {
                    if let Ok(s) = std::fs::read_to_string(root.join(m).join("Cargo.toml")) {
                        tomls.push(s);
                    }
                }
            }
        }
    }
    let mut names: Vec<String> = vec![];
    for toml in &tomls {
        let mut in_deps = false;
        for l in toml.lines() {
            let l = l.trim();
            if l.starts_with('[') {
                in_deps = matches!(l, "[dependencies]" | "[dev-dependencies]" | "[build-dependencies]") || l.starts_with("[target.") && l.ends_with("dependencies]");
                continue;
            }
            if !in_deps || l.starts_with('#') || l.contains("path =") || l.contains("path=") || l.contains("workspace = true") {
                continue;
            }
            if let Some((k, v)) = l.split_once('=') {
                // (`foo = { package = "bar", .. }` is bar)
                let name = v.split("package").nth(1).and_then(|r| r.split('"').nth(1)).unwrap_or(k.trim()).trim().to_string();
                if !name.is_empty() && !names.contains(&name) {
                    names.push(name);
                }
            }
        }
    }
    let lock = std::fs::read_to_string(root.join("Cargo.lock")).unwrap_or_default();
    let mut vers: HashMap<String, String> = HashMap::default();
    let mut cur: Option<String> = None;
    for l in lock.lines() {
        if let Some(n) = l.strip_prefix("name = ") {
            cur = Some(n.trim().trim_matches('"').to_string());
        } else if let (Some(v), Some(n)) = (l.strip_prefix("version = "), cur.as_ref()) {
            vers.entry(n.clone()).or_insert_with(|| v.trim().trim_matches('"').to_string());
        }
    }
    let home = std::env::var_os("CARGO_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo")));
    let Some(home) = home else { return vec![] };
    let regs: Vec<PathBuf> = std::fs::read_dir(home.join("registry/src")).into_iter().flatten().flatten().map(|e| e.path()).collect();
    let mut out = vec![];
    let cache = library_cache();
    for (ni, n) in names.into_iter().enumerate() {
        let Some(v) = vers.get(&n) else { continue };
        let Some(dir) = regs.iter().map(|r| r.join(format!("{n}-{v}"))).find(|d| d.join("src").exists()) else { continue };
        let mut paths = vec![];
        rs_files(&dir.join("src"), &mut paths, 0);
        for p in paths {
            let rel = p.strip_prefix(&dir).map(|r| r.to_string_lossy().into_owned()).unwrap_or_default();
            if rel.contains("/tests/") || rel.contains("/benches/") {
                continue;
            }
            let Ok(text) = std::fs::read(&p) else { continue };
            let m = navigate::module_of(&rel);
            if let Ok(Some(mut ix)) = std::panic::catch_unwind(|| cache.index_bytes(&p, text, m)) {
                ix.krate = navigate::LIB_KRATE_BASE + 100 + ni as u32;
                out.push((path_uri(&p), ix));
            }
        }
    }
    out
}

/// (line, UTF-16 column) → byte position. A line ends at `\n`, `\r\n` or a lone `\r`, as LSP counts them; a column
/// past the end of its line is the line's end, before its terminator (None: no such line)
fn offset(text: &str, line: u32, ch: u32) -> Option<usize> {
    let b = text.as_bytes();
    // (most texts have no `\r`: their line ends are found with `find`)
    let cr = line != 0 && memchr::memchr(b'\r', b).is_some();
    let mut at = 0usize;
    for _ in 0..line {
        if cr {
            let i = at + b[at..].iter().position(|&c| c == b'\n' || c == b'\r')?;
            at = if b[i] == b'\r' && b.get(i + 1) == Some(&b'\n') { i + 2 } else { i + 1 };
        } else {
            at += text[at..].find('\n')? + 1;
        }
    }
    let mut col = 0u32;
    for (i, c) in text[at..].char_indices() {
        if col >= ch || c == '\n' || c == '\r' {
            return Some(at + i);
        }
        col += c.len_utf16() as u32;
    }
    Some(text.len())
}

/// The (line, UTF-16 column) of both ends of a..b in f. Library files keep no text, so these are what the index computed beforehand
fn ends(f: &FileIndex, a: usize, b: usize) -> ((u32, u32), (u32, u32)) {
    if f.slim {
        return (f.lib_pos(a).unwrap_or((0, 0)), f.lib_pos(b).unwrap_or((0, 0)));
    }
    let li = f.lines();
    let start = li.pos(&f.text, a);
    let end = match f.text.get(a..b) {
        Some(s) if s.is_ascii() && !s.contains('\n') => (start.0, start.1 + s.len() as u32),
        _ => li.pos(&f.text, b),
    };
    (start, end)
}

fn range(text: &str, li: &LineIndex, a: usize, b: usize) -> Value {
    let (l0, c0) = li.pos(text, a);
    let (l1, c1) = li.pos(text, b);
    json!({ "start": {"line": l0, "character": c0}, "end": {"line": l1, "character": c1} })
}

/// `file:///a/b%20c.rs` → `/a/b c.rs`
fn uri_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let b = rest.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).ok().map(PathBuf::from)
}

fn path_uri(p: &Path) -> String {
    let mut s = String::from("file://");
    for &c in p.to_string_lossy().as_bytes() {
        if c.is_ascii_alphanumeric() || b"/-_.~".contains(&c) {
            s.push(c as char);
        } else {
            s.push_str(&format!("%{c:02X}"));
        }
    }
    s
}

/// A diagnostic at zustc's line and column (1-based)
/// The type zustc's check gave the expression starting at a byte offset of an open document: from its session's
/// table, when that is of the text the index has (the document checked alone)
fn srv_typed(srv: &Server, uri: &str, fi: &FileIndex, off: usize) -> Option<String> {
    let doc = srv.docs.get(uri).filter(|d| d.table && d.text == fi.text)?;
    let before = doc.text.get(..off)?;
    let ls = before.rfind('\n').map_or(0, |p| p + 1);
    let line = before.bytes().filter(|&c| c == b'\n').count() as u32 + 1;
    let col = before[ls..].chars().count() as u32;
    match &doc.ws_table {
        Some(t) => zust_core::session::seg_type_at(t, line, col).map(|x| x.to_string()),
        None => doc.s.type_at(line, col).map(str::to_string),
    }
}

fn diag_json(line: u32, col: u32, msg: &str) -> Value {
    let (l, c) = (line.saturating_sub(1), col.saturating_sub(1));
    json!({
        "range": { "start": {"line": l, "character": c}, "end": {"line": l, "character": c + 1} },
        "severity": 1,
        "source": "zustc",
        "message": msg,
    })
}

fn publish(uri: &str, version: Value, diags: Vec<Value>) -> String {
    let mut params = json!({ "uri": uri, "diagnostics": diags });
    if !version.is_null() {
        params["version"] = version;
    }
    json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": params})
        .to_string()
}

/// Reads one `Content-Length: N\r\n\r\n<body>`. None at EOF
pub fn read_msg<R: BufRead>(r: &mut R) -> io::Result<Option<String>> {
    let mut len = None;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(v) = line.strip_prefix("Content-Length:") {
            len = v.trim().parse::<usize>().ok();
        }
    }
    let len =
        len.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing Content-Length"))?;
    let mut buf = vec![0; len];
    r.read_exact(&mut buf)?;
    String::from_utf8(buf)
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

pub fn write_msg<W: Write>(w: &mut W, body: &str) -> io::Result<()> {
    // (write the header and the body in one go: stdout flushes per line, so splitting them makes 3 writes)
    let mut m = Vec::with_capacity(body.len() + 32);
    write!(m, "Content-Length: {}\r\n\r\n", body.len())?;
    m.extend_from_slice(body.as_bytes());
    w.write_all(&m)?;
    w.flush()
}

pub fn run<R: BufRead + Send + 'static, W: Write>(mut r: R, mut w: W) -> io::Result<()> {
    let mut srv = Server::new();
    // (the client's messages and the crate checks' answers, in the order they come)
    let (tx, rx) = srv.run_async();
    let reader = std::thread::spawn(move || -> io::Result<()> {
        // (an error of the input ends the loop as its end does, and is returned)
        let r = (|| -> io::Result<()> {
            while let Some(msg) = read_msg(&mut r)? {
                if tx.send(Ev::Msg(msg)).is_err() {
                    break;
                }
            }
            Ok(())
        })();
        let _ = tx.send(Ev::Eof);
        r
    });
    let mut ended = false;
    while let Ok(e) = rx.recv() {
        if matches!(e, Ev::Eof) {
            ended = true;
            break;
        }
        for out in srv.on_event(e) {
            write_msg(&mut w, &out)?;
        }
        if srv.exit {
            break;
        }
    }
    drop(rx);
    // (the input ended: the reader returns right after its Eof, with the input's error if there was one, so it is
    // waited for (asking is_finished() raced with that return, and an error could be lost). After `exit` it may still
    // be blocked reading, and is left)
    if ended {
        reader.join().unwrap_or(Ok(()))?;
    }
    Ok(())
}

/// The files of a Cargo workspace: (path, module path, number of the target's crate, whether it is the main crate).
/// Follows `mod x;` from the target roots of the packages of the root Cargo.toml's members (and [package]) (src/lib.rs, src/main.rs, src/bin,
/// tests, benches, examples (unless autoexamples = false), build.rs, the path of [[bin]] etc.).
/// None if there is no Cargo.toml
/// The features enabled from the default of Cargo.toml's `[features]` (also follows what default contains; `dep:` is excluded)
fn default_features(toml: &str) -> Vec<String> {
    let mut table: HashMap<String, Vec<String>> = HashMap::default();
    let mut in_feat = false;
    for l in toml.lines() {
        let l = l.trim();
        if l.starts_with('[') {
            in_feat = l == "[features]";
            continue;
        }
        if !in_feat || l.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = l.split_once('=') {
            let vs: Vec<String> = v.trim().trim_start_matches('[').split(']').next().unwrap_or("").split(',').map(|x| x.trim().trim_matches('"').to_string()).filter(|x| !x.is_empty()).collect();
            table.insert(k.trim().to_string(), vs);
        }
    }
    let mut out: Vec<String> = vec![];
    let mut stack: Vec<String> = table.get("default").cloned().unwrap_or_default();
    while let Some(f) = stack.pop() {
        if f.starts_with("dep:") || f.contains('/') || out.contains(&f) {
            continue;
        }
        if let Some(more) = table.get(&f) {
            stack.extend(more.iter().cloned());
        }
        out.push(f);
    }
    out
}

#[allow(clippy::type_complexity)]
fn cargo_files(root: &Path, sources: &mut ModuleSources, prefetch: bool) -> Option<(Vec<(PathBuf, Vec<String>, u32, bool)>, HashMap<u32, Vec<String>>, Vec<(String, PathBuf)>)> {
    let top = std::fs::read_to_string(root.join("Cargo.toml")).ok()?;
    let mut pkgs: Vec<PathBuf> = vec![];
    if top.contains("[package]") {
        pkgs.push(root.to_path_buf());
    }
    if let Some(i) = top.find("members") {
        if let (Some(a), Some(b)) = (top[i..].find('['), top[i..].find(']')) {
            for m in top[i + a + 1..i + b].split(',') {
                let m = m.trim().trim_matches('"').trim();
                if m.is_empty() {
                    continue;
                }
                if let Some(base) = m.strip_suffix("/*") {
                    if let Ok(rd) = std::fs::read_dir(root.join(base)) {
                        let mut ds: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.join("Cargo.toml").exists()).collect();
                        ds.sort();
                        pkgs.extend(ds);
                    }
                } else {
                    pkgs.push(root.join(m));
                }
            }
        }
    }
    let mut out: Vec<(PathBuf, Vec<String>, u32, bool)> = vec![];
    let mut feats: HashMap<u32, Vec<String>> = HashMap::default();
    let mut seen: zust_core::fxhash::FxSet<PathBuf> = Default::default();
    let mut krate = 0u32;
    let mut names: Vec<(String, PathBuf)> = vec![];
    // Reuse one bounded batch of source text across discovery and indexing.
    // The map lives only for this refresh. A changed stamp requires a reread.
    let mut remaining = 32 << 20;
    let mut cache = None;
    for pkg in pkgs {
        let toml = std::fs::read_to_string(pkg.join("Cargo.toml")).unwrap_or_default();
        if let Some(r) = ["src/lib.rs", "src/main.rs"].iter().map(|f| pkg.join(f)).find(|p| p.exists()) {
            let n = pkg_name(&toml).replace('-', "_");
            if !n.is_empty() && !names.iter().any(|x| x.0 == n) {
                names.push((n, r));
            }
        }
        // (target roots: (file, whether main))
        let mut roots: Vec<(PathBuf, bool)> = vec![];
        for f in ["src/lib.rs", "src/main.rs"] {
            roots.push((pkg.join(f), true));
        }
        let ls = |d: &str| -> Vec<PathBuf> {
            let mut v: Vec<PathBuf> = std::fs::read_dir(pkg.join(d)).map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|e| e == "rs")).collect()).unwrap_or_default();
            v.sort();
            v
        };
        for f in ls("src/bin") {
            roots.push((f, true));
        }
        for d in ["tests", "benches"] {
            for f in ls(d) {
                roots.push((f, false));
            }
        }
        if !toml.replace(' ', "").contains("autoexamples=false") {
            for f in ls("examples") {
                roots.push((f, false));
            }
        }
        roots.push((pkg.join("build.rs"), false));
        for l in toml.lines() {
            let l = l.trim();
            if let Some(v) = l.strip_prefix("path").map(|v| v.trim_start()).and_then(|v| v.strip_prefix('=')) {
                let v = v.trim().trim_matches('"');
                if v.ends_with(".rs") {
                    roots.push((pkg.join(v), false));
                }
            }
        }
        for (r, main) in roots {
            if !r.exists() || seen.contains(&r) {
                continue;
            }
            // (crate name: the file name for bin / tests / benches / examples, build_script_build for build.rs)
            if !r.ends_with("src/lib.rs") && !r.ends_with("src/main.rs") {
                let n = if r.ends_with("build.rs") { "build_script_build".to_string() } else { r.file_stem().map(|s| s.to_string_lossy().replace('-', "_")).unwrap_or_default() };
                if !n.is_empty() && !names.iter().any(|x| x.0 == n) {
                    names.push((n, r.clone()));
                }
            }
            krate += 1;
            feats.insert(krate, default_features(&toml));
            let mut stack: Vec<(PathBuf, Vec<String>, bool)> = vec![(r, vec![], true)];
            while let Some((f, m, is_root)) = stack.pop() {
                if !seen.insert(f.clone()) {
                    continue;
                }
                let stamp = (remaining > 0).then(|| std::fs::metadata(&f).ok()).flatten()
                    .filter(|md| md.len() <= 8 << 20).map(|md| file_stamp(&md));
                if prefetch && stamp.is_none_or(|s| s.size > remaining as u64) {
                    return None;
                }
                let cached = sources.remove(&f).filter(|s| Some(s.stamp) == stamp);
                let source = cached.unwrap_or_else(|| {
                    let mut text = IndexSource::from(std::fs::read_to_string(&f).unwrap_or_default());
                    let scan = |source: &mut IndexSource| (mod_decls(source), includes(source.text()));
                    // Avoid keeping the tokens of a large file in the layout
                    // budget just to rediscover a handful of declarations.
                    let (modules, includes) = if text.text().len() >= 64 << 10
                        && let Some(cache) = cache.get_or_insert_with(workspace_cache).as_ref()
                    {
                        cache.layout(&f, &mut text, scan)
                    } else {
                        scan(&mut text)
                    };
                    ModuleSource { text, modules, includes, stamp: stamp.unwrap_or_default() }
                });
                // (where child files are: the same directory for the root and mod.rs, under a/ for a.rs)
                let dir = if is_root || f.file_name().is_some_and(|n| n == "mod.rs") {
                    f.parent().map(|p| p.to_path_buf()).unwrap_or_default()
                } else {
                    f.with_extension("")
                };
                for (inline, name, path) in &source.modules {
                    let mut cm = m.clone();
                    cm.extend(inline.iter().cloned());
                    cm.push(name.clone());
                    let mut d = dir.clone();
                    for x in inline {
                        d = d.join(x);
                    }
                    let cand = match path {
                        // (`#[path]` is relative to the directory of the file; inside an inline mod, relative to the directory under that)
                        Some(p) if inline.is_empty() => vec![f.parent().map(|x| x.join(&p)).unwrap_or_default()],
                        Some(p) => vec![d.join(p)],
                        None => vec![d.join(format!("{name}.rs")), d.join(name).join("mod.rs")],
                    };
                    if let Some(c) = cand.into_iter().find(|c| c.exists()) {
                        stack.push((c, cm, false));
                    }
                }
                // (`include!("x.rs")` / `include!(concat!(env!("OUT_DIR"), "/x.rs"))`: a continuation of the same module. OUT_DIR is
                // the build script's output under target (the newest one))
                for (out_dir, rel) in &source.includes {
                    let c = if *out_dir { out_dir_file(root, &pkg_name(&toml), rel) } else { f.parent().map(|p| p.join(rel)).filter(|c| c.exists()) };
                    if let Some(c) = c {
                        stack.push((c, m.clone(), false));
                    }
                }
                if stamp.is_some() && source.text.capacity_bytes() <= remaining {
                    remaining -= source.text.capacity_bytes();
                    sources.insert(f.clone(), source);
                } else if prefetch {
                    return None;
                }
                out.push((f, m, krate, main));
            }
        }
    }
    if prefetch { return None; }
    // (dependency crates: the packages of Cargo.lock; located at the root of the first package (same as rust-analyzer))
    if let (Ok(lock), Some(first)) = (std::fs::read_to_string(root.join("Cargo.lock")), names.first().map(|x| x.1.clone())) {
        for l in lock.lines() {
            if let Some(n) = l.strip_prefix("name = ") {
                let n = n.trim().trim_matches('"').replace('-', "_");
                if !names.iter().any(|x| x.0 == n) {
                    names.push((n, first.clone()));
                }
            }
        }
    }
    Some((out, feats, names))
}

/// The `include!("x")` and `include!(concat!(env!("OUT_DIR"), "/x"))` in a file: (whether under OUT_DIR, path)
fn includes(text: &str) -> Vec<(bool, String)> {
    let mut out = vec![];
    for i in memchr::memmem::find_iter(text.as_bytes(), b"include!(") {
        let r = text[i + 9..].trim_start();
        let lit = |s: &str| -> Option<String> { s.strip_prefix('"').and_then(|s| s.split('"').next()).map(|x| x.to_string()) };
        if let Some(r) = r.strip_prefix("concat!(") {
            let r = r.trim_start();
            if let Some(r) = r.strip_prefix("env!(\"OUT_DIR\")") {
                if let Some(p) = r.trim_start().strip_prefix(',').and_then(|r| lit(r.trim_start())) {
                    out.push((true, p.trim_start_matches('/').to_string()));
                }
            }
        } else if let Some(p) = lit(r) {
            if p.ends_with(".rs") {
                out.push((false, p));
            }
        }
    }
    out
}

/// The name of Cargo.toml's [package]
fn pkg_name(toml: &str) -> String {
    let mut in_pkg = false;
    for l in toml.lines() {
        let l = l.trim();
        if l.starts_with('[') {
            in_pkg = l == "[package]";
        } else if in_pkg {
            if let Some(v) = l.strip_prefix("name").map(|v| v.trim_start()).and_then(|v| v.strip_prefix('=')) {
                return v.trim().trim_matches('"').to_string();
            }
        }
    }
    String::new()
}

/// The file rel in the OUT_DIR of package pkg's build script (the newest one of target/<profile>/build/<pkg>/<hash>/out/ or
/// target/<profile>/build/<pkg>-<hash>/out/)
fn out_dir_file(root: &Path, pkg: &str, rel: &str) -> Option<PathBuf> {
    if pkg.is_empty() {
        return None;
    }
    let target = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from).unwrap_or_else(|| root.join("target"));
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    let mut consider = |p: PathBuf| {
        if let Ok(t) = std::fs::metadata(&p).and_then(|m| m.modified()) {
            if best.as_ref().is_none_or(|b| t > b.0) {
                best = Some((t, p));
            }
        }
    };
    for prof in std::fs::read_dir(&target).into_iter().flatten().flatten() {
        let build = prof.path().join("build");
        for e in std::fs::read_dir(&build).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n == pkg {
                for h in std::fs::read_dir(e.path()).into_iter().flatten().flatten() {
                    consider(h.path().join("out").join(rel));
                }
            } else if n.strip_prefix(pkg).is_some_and(|r| r.starts_with('-') && r[1..].chars().all(|c| c.is_ascii_hexdigit())) {
                consider(e.path().join("out").join(rel));
            }
        }
    }
    best.map(|b| b.1)
}

// Only an out-of-line module can add a file. Avoid tokenizing the
// entire source here and again while indexing it. Leave comments,
// Unicode identifiers and unusual whitespace to the full lexer.
fn may_declare_module(text: &str) -> bool {
    let bytes = text.as_bytes();
    memchr::memmem::find_iter(bytes, b"mod").any(|at| {
        // A substring of a longer identifier (model, submodule, ...) is
        // never the keyword. Keep possible comments and unusual separators
        // for the full token pass.
        if bytes.get(at + 3).is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
            || at > 0 && (bytes[at - 1].is_ascii_alphabetic() || bytes[at - 1] == b'_')
        {
            return false;
        }
        let rest = text[at + 3..].trim_ascii_start();
        let tail = rest.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '#');
        let after = tail.trim_ascii_start();
        after.starts_with([';', '/']) || after.as_bytes().first().is_some_and(|c| !c.is_ascii())
    })
}

/// The `mod x;` in a file (the names of the enclosing `mod a { .. }`, name, `#[path = ".."]`)
fn mod_decls(source: &mut IndexSource) -> Vec<(Vec<String>, String, Option<String>)> {
    if !may_declare_module(source.text()) { return vec![]; }
    let (text, t) = source.tokens();
    let s = text.as_bytes();
    let tk = |k: usize| -> &str { &text[t[k].1 as usize..t[k].2 as usize] };
    let sym = |k: usize, c: u8| k < t.len() && t[k].0 == 1 && s[t[k].1 as usize] == c;
    let mut out = vec![];
    // (inline mods: (name, depth at which it opened))
    let mut inl: Vec<(String, i32)> = vec![];
    let mut depth = 0i32;
    let mut k = 0;
    while k < t.len() {
        if sym(k, b'{') {
            depth += 1;
        } else if sym(k, b'}') {
            depth -= 1;
            if inl.last().is_some_and(|x| x.1 > depth) {
                inl.pop();
            }
        } else if t[k].0 == 0 && tk(k) == "mod" && k + 2 < t.len() && t[k + 1].0 == 0 {
            let name = tk(k + 1).to_string();
            if sym(k + 2, b';') {
                // (`#[path = "x.rs"]`: an attribute before the mod)
                let mut path = None;
                let mut j = k;
                while j >= 1 && (t[j - 1].0 == 0 && matches!(tk(j - 1), "pub" | "crate" | "in" | "super") || sym(j - 1, b')') || sym(j - 1, b'(')) {
                    j -= 1;
                }
                if j >= 6 && sym(j - 1, b']') && t[j - 2].0 == 2 && sym(j - 3, b'=') && t[j - 4].0 == 0 && tk(j - 4) == "path" {
                    path = Some(tk(j - 2).trim_matches('"').to_string());
                }
                out.push((inl.iter().map(|x| x.0.clone()).collect(), name, path));
            } else if sym(k + 2, b'{') {
                inl.push((name, depth + 1));
            }
        }
        k += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::offset;

    #[test]
    fn prefetched_modules_revalidate_stamps_and_discover_new_children() {
        use super::{ModuleSources, Server, cargo_files};
        let root = std::env::temp_dir().join(format!("zust-modules-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir(&root).unwrap();
        let src = root.join("src");
        std::fs::create_dir(&src).unwrap();
        std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"before\"\n").unwrap();
        std::fs::write(src.join("lib.rs"), "mod one; mod two;").unwrap();
        std::fs::write(src.join("one.rs"), "struct Before;").unwrap();
        let mut sources = ModuleSources::default();
        cargo_files(&root, &mut sources, true);
        assert_eq!(sources.len(), 2);

        std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"updated\"\n").unwrap();
        std::fs::write(src.join("one.rs"), "pub struct Changed;").unwrap();
        std::fs::write(src.join("two.rs"), "pub struct NewFile;").unwrap();
        let mut srv = Server::new();
        srv.root = Some(root.clone());
        srv.module_job = Some(std::thread::spawn(move || sources));
        srv.refresh(false);
        assert!(srv.module_job.is_none());
        assert_eq!(srv.crates[0].0, "updated");
        assert_eq!(srv.files.len(), 3);
        for name in ["Changed", "NewFile"] {
            assert!(srv.files.iter().any(|(_, f)| f.idx.defs.iter().any(|d| d.name == name)));
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn layout_source_never_replaces_an_unsaved_document() {
        use super::{Server, path_uri};
        let mut srv = Server::new();
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let uri = path_uri(&root.join("src/lib.rs"));
        srv.root = Some(root);
        for (version, name) in [(1, "FirstDraft"), (2, "OtherDraft")] {
            let text = format!("pub struct {name};");
            srv.diagnose(uri.clone(), &text, version.into());
            srv.refresh(false);
            let idx = srv.docs[&uri].idx.as_ref().unwrap();
            assert_eq!(idx.text, text);
            assert!(idx.defs.iter().any(|d| d.name == name));
            assert!(srv.files.iter().all(|(_, f)| f.uri != uri));
        }
    }

    #[test]
    fn open_documents_do_not_write_a_workspace_index() {
        use super::{IndexTarget, PendingIndex};
        let dir = std::env::temp_dir().join(format!("zust-open-doc-{}", std::process::id()));
        let cache = super::navigate::WorkspaceCache::new(dir.clone()).unwrap();
        let mut slot = None;
        let job = PendingIndex {
            target: IndexTarget::Open(&mut slot),
            module: vec![], krate: 1, in_src: true, features: None,
            source: "struct Unsaved;".to_string().into(), slim: false,
        };
        assert!(job.build(Some(&cache)).is_none());
        assert_eq!(slot.unwrap().defs[0].name, "Unsaved");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn workspace_batch_keeps_each_files_features_and_retention() {
        use super::{HashMap, IndexTarget, PendingIndex, index_batch, path_uri};
        use std::path::PathBuf;
        let path = |i| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("src/batch{i}.rs"));
        let mut jobs: Vec<_> = (0..8u32).map(|i| PendingIndex {
            target: IndexTarget::Disk(path(i), super::FileStamp { size: i.into(), ..Default::default() }),
            module: vec![format!("m{i}")],
            krate: i,
            in_src: i < 5,
            features: Some(if i % 2 == 0 { vec!["on".into()] } else { vec![] }),
            source: format!("#[cfg(feature = \"on\")] struct Node{i};\n// {}", "あ".repeat(23000 + i as usize)).into(),
            slim: i >= 3,
        }).collect();
        let mut files = HashMap::default();
        let bytes = jobs.iter().map(|job| job.source.text().len()).sum();
        index_batch(&mut jobs, bytes, &mut files);
        assert!(jobs.is_empty());
        assert_eq!(files.len(), 8);
        for i in 0..8u32 {
            let file = &files[&path(i)];
            assert_eq!(file.uri, path_uri(&path(i)));
            assert_eq!(file.stamp, super::FileStamp { size: i.into(), ..Default::default() });
            let idx = &file.idx;
            assert_eq!(idx.krate, i);
            assert_eq!(idx.module, [format!("m{i}")]);
            assert_eq!(idx.in_src, i < 5);
            assert_eq!(idx.slim, i >= 3);
            assert_eq!(idx.text.is_empty(), idx.slim);
            assert_eq!(idx.defs.iter().any(|d| d.name == format!("Node{i}")), i % 2 == 0);
        }
    }

    #[test]
    fn loading_text_and_then_references_upgrades_one_slim_entry() {
        use super::{FileIndex, Rc, Server, path_uri};
        let uri = path_uri(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/main.rs"));
        let text = include_str!("main.rs");
        let mut file = FileIndex::new(text.into(), vec![]);
        file.make_slim();
        let ws = [(uri.as_str(), &file)];
        let srv = Server::new();
        let light = srv.load_text(&ws, 0).unwrap();
        assert!(light.defs.is_empty());
        assert_eq!(light.text, text);
        assert!(Rc::ptr_eq(&light, &srv.load_text(&ws, 0).unwrap()));
        let full = srv.load(&ws, 0).unwrap();
        assert_eq!(full.text, light.text);
        assert!(!full.defs.is_empty());
        assert!(Rc::ptr_eq(&full, &srv.load_text(&ws, 0).unwrap()));
        assert!(Rc::ptr_eq(&full, &srv.load(&ws, 0).unwrap()));
        assert_eq!(srv.cache.borrow().len(), 1);
    }

    #[test]
    fn reference_response_matches_serde_json() {
        use super::{Position, Ranged, TextRange, locations_reply, reply};
        let range = || TextRange(Position(0, 23), Position(u32::MAX, 456));
        let uris = ["file:///a\"\\\n\t", "file:///a\"\\\n\t", "file:///🦀/本", "", "file:///a\"\\\n\t"];
        for id in [None, Some(serde_json::json!(37)), Some(serde_json::json!("a\n\"🦀"))] {
            for end in 0..=uris.len() {
                let locations: Vec<_> = uris[..end].iter().map(|&u| (u, range())).collect();
                let expected: Vec<_> = uris[..end].iter().map(|&u| Ranged(range(), "uri", u)).collect();
                assert_eq!(locations_reply(&id, &locations), reply(&id, expected));
            }
        }
    }

    #[test]
    fn module_prefilter_preserves_declarations() {
        use super::{may_declare_module, mod_decls};
        assert!(!may_declare_module("mod tests { fn model() {} }"));
        assert!(!may_declare_module("let x = model; let y = submod;"));
        for source in ["pub mod foo;", "mod/* skip */bar;", "mod a// next\n;", "mod 語;", "mod r#type;"] {
            assert!(may_declare_module(source), "{source}");
        }
        assert_eq!(
            mod_decls(&mut super::IndexSource::from("mod outer { #[path = \"source.rs\"] pub mod /* gap */inner/* gap */; }".to_string())),
            vec![(vec!["outer".to_string()], "inner".to_string(), Some("source.rs".to_string()))]
        );
    }

    #[test]
    fn workspace_symbols_preserve_unicode_matching_and_stable_order() {
        let mut srv = super::Server::new();
        srv.layout = Some(vec![]);
        let uri = "file:///main.rs";
        srv.crates = ["Kite", "kit", "Kelvin", "漢字"].into_iter()
            .map(|name| (name.to_string(), uri.to_string())).collect();
        let names = |v: serde_json::Value| v.as_array().unwrap().iter()
            .map(|x| x["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(names(srv.workspace_symbols("k")), ["Kelvin", "kit", "Kite"]);
        assert_eq!(names(srv.workspace_symbols("K")), ["Kite"]);
        assert_eq!(names(srv.workspace_symbols("字")), ["漢字"]);
        assert_eq!(names(srv.workspace_symbols("kt")), ["kit", "Kite"]);
    }

    #[test]
    fn root_indices_follow_library_and_document_changes() {
        use super::{Server, FileIndex};
        use serde_json::{Value, json};
        let mut srv = Server::new();
        srv.layout = Some(vec![]);
        srv.workspace(true);
        assert!(srv.full_roots.get().unwrap().is_empty());
        srv.lib_job = Some(std::thread::spawn(|| vec![(
            "file:///toolchain/rustlib/src/rust/library/core/src/lib.rs".to_string(),
            FileIndex::library(String::new(), vec![]),
        )]));
        srv.workspace(true);
        assert_eq!(srv.full_roots.get().unwrap(), &[("core".to_string(), 0)]);
        let uri = "file:///main.rs";
        for src in ["fn a() {}\nfn b() {}\n", "fn a() {}\rfn b() {}\n", "fn a() {}\r\nfn b() {}\n"] {
            srv.diagnose(uri.to_string(), src, Value::Null);
            assert_eq!(srv.at(uri, 1, 3, super::IndexUse::Fixed, |_, _, _, _, off| off), src.find("b()"));
            assert_eq!(srv.full_roots.get().unwrap(), &[("core".to_string(), 1)]);
        }
        srv.handle(&json!({"method":"textDocument/didClose","params":{"textDocument":{"uri":uri}}}).to_string());
        srv.workspace(true);
        assert_eq!(srv.full_roots.get().unwrap(), &[("core".to_string(), 0)]);
    }

    /// Lines end at `\n`, `\r\n` and a lone `\r`; a column past a line's end stops before its terminator (all of
    /// `\r\n`); columns are UTF-16 units
    #[test]
    fn offsets_of_positions() {
        let lf = "fn a() {}\nfn b() {}\n";
        assert_eq!(offset(lf, 1, 3), Some(13));
        assert_eq!(offset(lf, 0, 99), Some(9));
        assert_eq!(offset(lf, 2, 0), Some(lf.len()));
        assert_eq!(offset(lf, 3, 0), None);
        let crlf = "fn a() {}\r\nfn b() {}\r\n";
        assert_eq!(offset(crlf, 1, 3), Some(14));
        assert_eq!(offset(crlf, 0, 99), Some(9));
        assert_eq!(offset(crlf, 2, 0), Some(crlf.len()));
        let cr = "fn a() {}\rfn b() {}";
        assert_eq!(offset(cr, 1, 3), Some(13));
        assert_eq!(offset(cr, 0, 99), Some(9));
        // (`𝄞` is two UTF-16 units and four bytes)
        let wide = "let s = \"𝄞x\";\r\n";
        assert_eq!(offset(wide, 0, 11), Some(13));
    }
}
