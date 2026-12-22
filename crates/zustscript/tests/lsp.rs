//! `zsc lsp` over its stdin and stdout, as an editor runs it.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Client {
    p: Child,
    i: ChildStdin,
    o: BufReader<ChildStdout>,
}

impl Client {
    fn start() -> Client {
        let mut c = Client::raw();
        c.send(json!({"id": 1, "method": "initialize", "params": {"capabilities": {}}}));
        let r = c.read();
        assert_eq!(r["result"]["capabilities"]["textDocumentSync"]["change"], 1, "{r}");
        c.send(json!({"method": "initialized", "params": {}}));
        c
    }

    fn raw() -> Client {
        let mut p = Command::new(env!("CARGO_BIN_EXE_zsc")).arg("lsp").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let (i, o) = (p.stdin.take().unwrap(), BufReader::new(p.stdout.take().unwrap()));
        Client { p, i, o }
    }

    fn bytes(&mut self, body: &str) {
        write!(self.i, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        self.i.flush().unwrap();
    }

    fn send(&mut self, mut m: Value) {
        m["jsonrpc"] = "2.0".into();
        self.bytes(&m.to_string());
    }

    fn read(&mut self) -> Value {
        let mut n = 0;
        loop {
            let mut l = String::new();
            assert!(self.o.read_line(&mut l).unwrap() > 0, "the server ended");
            if l.trim().is_empty() {
                break;
            }
            if let Some(x) = l.strip_prefix("Content-Length: ") {
                n = x.trim().parse().unwrap();
            }
        }
        let mut b = vec![0; n];
        self.o.read_exact(&mut b).unwrap();
        serde_json::from_slice(&b).unwrap()
    }

    fn open(&mut self, f: &Path, text: &str) {
        self.send(json!({"method": "textDocument/didOpen", "params": {"textDocument": {"uri": uri(f), "languageId": "zustscript", "version": 1, "text": text}}}));
    }

    fn change(&mut self, f: &Path, version: i32, text: &str) {
        self.send(json!({"method": "textDocument/didChange", "params": {"textDocument": {"uri": uri(f), "version": version}, "contentChanges": [{"text": text}]}}));
    }

    /// The next diagnostics of a file: (version, `line:from-to message`)
    fn diagnostics(&mut self, f: &Path) -> (Value, Vec<String>, Value) {
        loop {
            let m = self.read();
            if m["method"] == "textDocument/publishDiagnostics" && m["params"]["uri"] == uri(f) {
                let ds = &m["params"]["diagnostics"];
                let line = |d: &Value| format!("{}:{}-{} {}", d["range"]["start"]["line"], d["range"]["start"]["character"], d["range"]["end"]["character"], d["message"].as_str().unwrap());
                return (m["params"]["version"].clone(), ds.as_array().unwrap().iter().map(line).collect(), ds.clone());
            }
        }
    }

    fn end(mut self) {
        self.send(json!({"id": 99, "method": "shutdown"}));
        while self.read()["id"] != 99 {}
        self.send(json!({"method": "exit"}));
        assert_eq!(self.p.wait().unwrap().code(), Some(0));
    }
}

fn uri(f: &Path) -> String {
    format!("file://{}", f.display())
}

fn dir(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-out").join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

#[test]
fn diagnostics_follow_the_text() {
    let d = dir("lsp-text");
    let f = d.join("a.zsc");
    let mut c = Client::start();
    c.open(&f, "export fn a() -> i32 { let s = \"😀\"; nope }\nfn b() -> i32 { let }\nfn c() -> i32 { \"x\" }\n");
    let (v, got, _) = c.diagnostics(&f);
    assert_eq!((v, got), (json!(1), vec!["0:37-41 unknown name `nope`".to_string(), "1:20-21 expected a pattern, found `}`".into(), "2:16-19 type mismatch: expected i32, found String".into()]));
    c.change(&f, 2, "export fn a() -> i32 { 1 }\n");
    assert_eq!(c.diagnostics(&f).1, Vec::<String>::new());
    // (what only the output passes refuse)
    c.change(&f, 3, "extern fn js(x: i32) -> i32 = \"f\";\n@wasm export fn a(x: i32) -> i32 { js(x) }\n");
    let got = c.diagnostics(&f).1;
    assert_eq!(got.len(), 1, "{got:?}");
    // (a file with a `wasm fn` is checked without running zustc, and nothing is written)
    c.change(&f, 4, "export wasm fn a(x: i32) -> i32 { x }\n");
    assert_eq!(c.diagnostics(&f).1, Vec::<String>::new());
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
    c.send(json!({"method": "textDocument/didClose", "params": {"textDocument": {"uri": uri(&f)}}}));
    assert_eq!(c.diagnostics(&f).1, Vec::<String>::new());
    c.end();
}

#[test]
fn a_change_checks_the_files_that_import_it() {
    let d = dir("lsp-import");
    let (lib, main) = (d.join("lib.zsc"), d.join("main.zsc"));
    std::fs::write(&lib, "export fn area(r: f64) -> f64 { r }\n").unwrap();
    let mut c = Client::start();
    c.open(&main, "import { area } from \"./lib.zsc\";\nexport fn m() -> f64 { area(1.0) }\n");
    assert_eq!(c.diagnostics(&main).1, Vec::<String>::new());
    // (the unsaved text of lib.zsc, not the disk's)
    c.open(&lib, "export fn area(r: f64) -> f64 { r }\n");
    assert_eq!(c.diagnostics(&main).1, Vec::<String>::new());
    c.change(&lib, 2, "export fn area(r: String) -> f64 { 1.0 }\n");
    let got = c.diagnostics(&main).1;
    assert!(got.len() == 1 && got[0].starts_with("1:28-"), "{got:?}");
    // (an error in lib.zsc: at the import, with its place)
    c.change(&lib, 3, "export fn area(r: f64) -> f64 { \"x\" }\n");
    let (_, got, raw) = c.diagnostics(&main);
    assert_eq!(got, ["0:0-6 lib.zsc:1:33: type mismatch: expected f64, found String"]);
    let at = &raw[0]["relatedInformation"][0]["location"];
    assert_eq!((&at["uri"], &at["range"]["start"]["character"]), (&json!(uri(&lib)), &json!(32)));
    // (closed: the disk's text counts again, and a change of it)
    c.send(json!({"method": "textDocument/didClose", "params": {"textDocument": {"uri": uri(&lib)}}}));
    assert_eq!(c.diagnostics(&main).1, Vec::<String>::new());
    std::fs::write(&lib, "export fn other() -> i32 { 1 }\n").unwrap();
    c.send(json!({"method": "workspace/didChangeWatchedFiles", "params": {"changes": []}}));
    let got = c.diagnostics(&main).1;
    assert!(got.len() == 1 && got[0].contains("declares no type or function `area`"), "{got:?}");
    c.end();
}

#[test]
fn protocol_errors_are_answered() {
    let mut c = Client::raw();
    c.send(json!({"id": 1, "method": "shutdown"}));
    assert_eq!(c.read()["error"]["code"], -32002);
    c.bytes("{not json");
    assert_eq!(c.read()["error"]["code"], -32700);
    c.send(json!({"id": 2, "method": "initialize", "params": {"capabilities": {"workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}}}}));
    assert_eq!(c.read()["result"]["serverInfo"]["name"], "zsc");
    c.send(json!({"method": "initialized", "params": {}}));
    assert_eq!(c.read()["method"], "client/registerCapability");
    c.send(json!({"id": "watch", "result": null}));
    c.send(json!({"method": "$/somethingNew"}));
    c.send(json!({"id": 3, "method": "textDocument/hover", "params": {}}));
    assert_eq!(c.read()["error"]["code"], -32601);
    // (the end of the input without `exit`)
    let Client { mut p, i, .. } = c;
    drop(i);
    assert_eq!(p.wait().unwrap().code(), Some(1));
}

/// Every prefix of an example, typed at once: the last text's diagnostics come, and the server lives
#[test]
fn typing_a_file() {
    let f = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/basics.zsc");
    let src = std::fs::read_to_string(&f).unwrap();
    let mut c = Client::start();
    c.open(&f, "");
    let mut n = 1;
    for (i, _) in src.char_indices().step_by(7) {
        n += 1;
        c.change(&f, n, &src[..i]);
    }
    c.change(&f, n + 1, &src);
    loop {
        let (v, got, _) = c.diagnostics(&f);
        if v == json!(n + 1) {
            // (the example's one warning)
            assert!(got.len() == 1 && got[0].contains("runs on BigInt"), "{got:?}");
            break;
        }
    }
    c.end();
}
