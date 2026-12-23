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
        Client::with(&[], &[])
    }

    fn with(args: &[&str], env: &[(&str, &Path)]) -> Client {
        let mut p = Command::new(env!("CARGO_BIN_EXE_zsc")).arg("lsp").args(args).envs(env.iter().copied()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let (i, o) = (p.stdin.take().unwrap(), BufReader::new(p.stdout.take().unwrap()));
        Client { p, i, o }
    }

    fn initialize(&mut self) {
        self.send(json!({"id": 1, "method": "initialize", "params": {"capabilities": {}}}));
        self.read();
        self.send(json!({"method": "initialized", "params": {}}));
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
    format!("file://{}", f.display()).replace('%', "%25").replace(' ', "%20")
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
    // (nothing is written next to the file)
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
    c.send(json!({"id": 3, "method": "textDocument/rename", "params": {}}));
    assert_eq!(c.read()["error"]["code"], -32601);
    c.send(json!({"id": 4, "method": "textDocument/hover", "params": {}}));
    assert_eq!(c.read()["error"]["code"], -32602);
    // (the end of the input without `exit`)
    let Client { mut p, i, .. } = c;
    drop(i);
    assert_eq!(p.wait().unwrap().code(), Some(1));
}

/// The Rust in a file: its errors come after zsc's own answer, at their places
#[test]
fn the_rust_is_checked() {
    let d = dir("lsp-rust");
    let tmp = d.join("tmp");
    std::fs::create_dir(&tmp).unwrap();
    let none = Vec::<String>::new();
    let f = d.join("a.zsc");
    let mut c = Client::with(&[], &[("TMPDIR", &tmp)]);
    c.initialize();
    let good = "wasm {\n    fn twice(x: i32) -> i32 { x * 2 }\n}\nexport wasm fn a(x: i32) -> i32 {\n    twice(x)\n}\n";
    c.open(&f, good);
    assert_eq!((c.diagnostics(&f).1, c.diagnostics(&f).1), (none.clone(), none.clone()));
    // (an edit outside of the Rust: one answer, with what zustc said before)
    c.change(&f, 2, &format!("{good}export fn b() -> i32 {{ nope }}\n"));
    assert_eq!(c.diagnostics(&f).1, ["6:23-27 unknown name `nope`"]);
    c.change(&f, 3, &format!("\n{good}"));
    assert_eq!(c.diagnostics(&f).1, none);
    let bad = "/* 😀 */ wasm { fn t(x: i32) -> i32 { \"x\" } }\nexport wasm fn a(n: &[i32]) -> i32 { let v = n.to_vec(); let w = v;\n    let s = \"😀\"; v.len() as i32 }\n";
    c.change(&f, 4, bad);
    assert_eq!(c.diagnostics(&f).1, none);
    assert_eq!(c.diagnostics(&f).1, ["0:38-41 mismatched types: expected `i32`, found `&str`", "2:18-19 use of moved value: `v` (moved at 2:66)"]);
    // (the same Rust: at once, and at its new place)
    c.change(&f, 5, &format!("\n{bad}"));
    assert_eq!(c.diagnostics(&f).1, ["1:38-41 mismatched types: expected `i32`, found `&str`", "3:18-19 use of moved value: `v` (moved at 3:66)"]);
    // (files next to the build's output, which the server does not know)
    c.change(&f, 6, "export wasm fn a() -> i32 { include_str!(\"x\").len() as i32 }\n");
    let (_, got, raw) = c.diagnostics(&f);
    assert!(got.len() == 1 && got[0].contains("not checked: it names other files") && raw[0]["severity"] == 3, "{got:?}");
    c.end();
    assert_eq!(std::fs::read_dir(&tmp).unwrap().count(), 0);
}

/// The Rust of `native fn`s, and what the `@native` functions become, is checked too
#[test]
fn the_native_side_is_checked() {
    let f = dir("lsp-native").join("a.zsc");
    let mut c = Client::start();
    let good = "import { print } from \"std:env\";\nnative { use std::fs; }\nnative fn read(p: &str) -> Result<String, String> {\n    fs::read_to_string(p).map_err(|e| e.to_string())\n}\n@native export fn main() -> () { print(read(\"a\").unwrap_or(\"b\")); }\nexport fn page(x: i32) -> i32 { x }\n";
    let none = Vec::<String>::new();
    c.open(&f, good);
    assert_eq!((c.diagnostics(&f).1, c.diagnostics(&f).1), (none.clone(), none.clone()));
    let bad = format!("wasm fn w() -> i32 {{ \"w\" }}\n{}export native fn n() -> i32 {{ /* 😀 */ \"x\" }}\n", good.replace("e.to_string()", "e.kind()"));
    c.change(&f, 2, &bad);
    assert_eq!(c.diagnostics(&f).1, none);
    let got = c.diagnostics(&f).1;
    assert_eq!(got.len(), 3, "{got:?}");
    assert!(got.iter().zip(["0:21-", "4:", "8:39-"]).all(|(g, at)| g.starts_with(at)), "{got:?}");
    // (the same Rust: at once, and at its new place)
    c.change(&f, 3, &format!("\n{bad}"));
    let moved = c.diagnostics(&f).1;
    assert!(moved.iter().zip(["1:21-", "5:", "9:39-"]).all(|(g, at)| g.starts_with(at)) && moved.len() == 3, "{moved:?}");
    c.change(&f, 4, "native fn a() -> i32 { include_str!(\"x\").len() as i32 }\n");
    let got = c.diagnostics(&f).1;
    assert!(got.len() == 1 && got[0].contains("not checked: it names other files"), "{got:?}");
    c.end();
}

/// A native function of another module is checked with that module's text
#[test]
fn native_imports_are_checked() {
    let d = dir("lsp-native-import");
    let (lib, f) = (d.join("lib.zsc"), d.join("a.zsc"));
    let good = "native fn read(p: &str) -> String { p.to_string() }\n@native export fn load(p: String) -> String { read(p) }\n";
    std::fs::write(&lib, good).unwrap();
    let text = "import { load } from \"./lib.zsc\";\nnative fn own(p: &str) -> String { p.len() }\n@native export fn main() -> i32 { load(own(\"a\")).len() }\n";
    let mut c = Client::start();
    c.open(&f, text);
    c.diagnostics(&f);
    assert_eq!(c.diagnostics(&f).1, ["1:37-40 mismatched types: expected `String`, found `usize`"]);
    std::fs::write(&lib, good.replace("p.to_string()", "p.len()")).unwrap();
    c.change(&f, 2, &text.replace("p.len()", "p.into()"));
    c.diagnostics(&f);
    assert_eq!(c.diagnostics(&f).1, ["0:9-13 lib.zsc:1:39: mismatched types: expected `String`, found `usize`"]);
    c.end();
}

/// The Rust of the examples, and that made from their `@wasm fn`s, has no errors
#[test]
fn the_rust_of_the_examples() {
    let mut c = Client::start();
    for dir in ["examples", "tests", "tests/native", "tests/native/link", "tests/native/link/a", "tests/native/link/b"] {
        for f in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join(dir)).unwrap().map(|f| f.unwrap().path()) {
            let Ok(src) = std::fs::read_to_string(&f) else { continue };
            if f.extension().is_none_or(|e| e != "zsc") || !["@wasm", "wasm fn", "@native", "native fn"].iter().any(|w| src.contains(w)) {
                continue;
            }
            c.open(&f, &src);
            let first = c.diagnostics(&f).2;
            assert!(first.as_array().unwrap().iter().all(|d| d["severity"] == 2), "{}: {first}", f.display());
            assert_eq!(c.diagnostics(&f).2, first, "{}", f.display());
            c.send(json!({"method": "textDocument/didClose", "params": {"textDocument": {"uri": uri(&f)}}}));
            c.diagnostics(&f);
        }
    }
    c.end();
}

#[test]
fn without_zustc_the_file_says_so() {
    let f = dir("lsp-nozustc").join("a.zsc");
    let mut c = Client::with(&["--stdio", "--zustc", "/nonexistent/zustc"], &[]);
    c.initialize();
    c.open(&f, "export wasm fn a() -> i32 { \"x\" }\n");
    c.diagnostics(&f);
    let (_, got, raw) = c.diagnostics(&f);
    assert!(got.len() == 1 && got[0].contains("not checked") && raw[0]["severity"] == 3, "{got:?}");
    c.end();
}

/// A `zustc` found in PATH that is replaced answers anew, for the same Rust
#[test]
#[cfg(unix)]
fn a_new_zustc_in_path_is_asked_again() {
    use std::os::unix::fs::PermissionsExt;
    let d = dir("lsp-path");
    let (bin, f) = (d.join("bin"), d.join("a.zsc"));
    std::fs::create_dir(&bin).unwrap();
    // (moved into place, as an installer does: one being written cannot run)
    let install = |m: &str, age: u64| {
        let z = d.join("new");
        std::fs::write(&z, format!("#!/bin/sh\necho 'error: wasm.rs:4:1: {m}' >&2\nexit 1\n")).unwrap();
        std::fs::set_permissions(&z, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::File::options().write(true).open(&z).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(age)).unwrap();
        std::fs::rename(&z, bin.join("zustc")).unwrap();
    };
    install("old", 60);
    let mut c = Client::with(&["--zustc", "zustc"], &[("PATH", &bin)]);
    c.initialize();
    let src = "export wasm fn a() -> i32 { 1 }\n";
    c.open(&f, src);
    c.diagnostics(&f);
    assert!(c.diagnostics(&f).1[0].ends_with("old"));
    // (kept: one answer)
    c.change(&f, 2, &format!("{src}\n"));
    assert!(c.diagnostics(&f).1[0].ends_with("old"));
    install("new", 0);
    c.change(&f, 3, src);
    assert_eq!(c.diagnostics(&f).1, Vec::<String>::new());
    assert!(c.diagnostics(&f).1[0].ends_with("new"));
    c.end();
}

/// One file open under two names: the text changed last is the one an import reads and a definition leads to
#[test]
#[cfg(unix)]
fn a_file_open_under_two_names() {
    let d = dir("lsp-alias");
    let (lib, link, main) = (d.join("lib.zsc"), d.join("link.zsc"), d.join("main.zsc"));
    std::fs::write(&lib, "").unwrap();
    std::os::unix::fs::symlink(&lib, &link).unwrap();
    let mut c = Client::start();
    c.open(&lib, "");
    c.open(&link, "");
    let src = "import { area } from \"./lib.zsc\";\nexport fn m() -> f64 { area(1.0) }\n";
    c.open(&main, src);
    for v in 2..12 {
        let (last, other) = if v % 2 == 0 { (&lib, &link) } else { (&link, &lib) };
        c.change(other, v, "export fn area(r: String) -> f64 { 1.0 }\n");
        c.change(last, v, &format!("{}export fn area(r: f64) -> f64 {{ r }}\n", "\n".repeat(v as usize)));
        // (a change of another file is not one of these)
        c.change(&main, v, src);
        c.send(json!({"id": 100 + v, "method": "textDocument/definition", "params": {"textDocument": {"uri": uri(&main)}, "position": {"line": 1, "character": 24}}}));
        let r = loop {
            let m = c.read();
            if m["id"] == 100 + v {
                break m["result"].clone();
            }
        };
        assert_eq!((&r[0]["uri"], &r[0]["range"]["start"]["line"]), (&json!(uri(last)), &json!(v)), "{r}");
    }
    // (an error in it, too, is linked by that name)
    for (v, last) in [(20, &link), (21, &lib)] {
        c.change(last, v, "export fn area(r: f64) -> f64 { \"x\" }\n");
        // (the answers to the changes before come first)
        while c.diagnostics(&main).2[0]["relatedInformation"][0]["location"]["uri"] != json!(uri(last)) {}
    }
    c.end();
}

/// The server's end stops a zustc that runs, and leaves no files
#[test]
#[cfg(unix)]
fn the_end_stops_zustc() {
    use std::os::unix::fs::PermissionsExt;
    let d = dir("lsp-end");
    let (tmp, z, f) = (d.join("tmp"), d.join("zustc"), d.join("a.zsc"));
    std::fs::create_dir(&tmp).unwrap();
    std::fs::write(&z, "#!/bin/sh\necho $$ > ../../pid.tmp\nmv ../../pid.tmp ../../pid\nexec sleep 60\n").unwrap();
    std::fs::set_permissions(&z, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut c = Client::with(&["--zustc", z.to_str().unwrap()], &[("TMPDIR", &tmp)]);
    c.initialize();
    c.open(&f, "export wasm fn a() -> i32 { 1 }\n");
    let start = std::time::Instant::now();
    while !d.join("pid").exists() {
        assert!(start.elapsed().as_secs() < 20);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    c.end();
    assert_eq!(std::fs::read_dir(&tmp).unwrap().count(), 0);
    let pid = std::fs::read_to_string(d.join("pid")).unwrap();
    assert!(!Command::new("kill").args(["-0", pid.trim()]).stderr(Stdio::null()).status().unwrap().success());
}

/// Hover and definition, across files: from the texts the editor holds, in UTF-16
#[test]
fn names_are_answered() {
    let d = dir("lsp-names");
    let (lib, main) = (d.join("lib.zsc"), d.join("main file.zsc"));
    std::fs::write(&lib, "export fn area(r: f64) -> f64 { r }\n").unwrap();
    let mut c = Client::raw();
    c.send(json!({"id": 1, "method": "initialize", "params": {"capabilities": {"textDocument": {"hover": {"contentFormat": ["markdown", "plaintext"]}}}}}));
    let caps = &c.read()["result"]["capabilities"];
    assert!(caps["hoverProvider"] == true && caps["definitionProvider"] == true && caps["completionProvider"].is_object(), "{caps}");
    let ask = |c: &mut Client, id: i32, what: &str, line: u32, col: u32| {
        c.send(json!({"id": id, "method": format!("textDocument/{what}"), "params": {"textDocument": {"uri": uri(&main)}, "position": {"line": line, "character": col}}}));
    };
    let answer = |c: &mut Client, id: i32| loop {
        let m = c.read();
        if m["id"] == id {
            return m;
        }
    };
    // (asked before the text is checked)
    c.open(&main, "import { area } from \"./lib.zsc\";\r\nexport fn m() -> f64 { let s = \"😀\"; let k = 2.0; area(k) }\r\n");
    ask(&mut c, 2, "hover", 1, 55);
    let r = answer(&mut c, 2)["result"].clone();
    assert_eq!(r["contents"], json!({"kind": "markdown", "value": "```zustscript\nlet k: f64\n```"}), "{r}");
    assert_eq!(r["range"], json!({"start": {"line": 1, "character": 55}, "end": {"line": 1, "character": 56}}));
    ask(&mut c, 3, "definition", 1, 55);
    assert_eq!(answer(&mut c, 3)["result"][0]["range"], json!({"start": {"line": 1, "character": 41}, "end": {"line": 1, "character": 42}}));
    ask(&mut c, 4, "definition", 1, 50);
    let at = |col: u32| json!([{"uri": uri(&lib), "range": {"start": {"line": 0, "character": col}, "end": {"line": 0, "character": col + 4}}}]);
    assert_eq!(answer(&mut c, 4)["result"], at(10));
    // (the open text of the other file, as soon as it changes)
    c.open(&lib, "/* */ export fn area(r: f64) -> f64 { r }\n");
    ask(&mut c, 5, "definition", 1, 50);
    assert_eq!(answer(&mut c, 5)["result"], at(16));
    // (nothing there, a place past the end, a file that is not open)
    for (id, line, col) in [(6, 0, 32), (7, 99, 0), (8, 1, 9999)] {
        ask(&mut c, id, "hover", line, col);
        assert_eq!(answer(&mut c, id)["result"], Value::Null);
    }
    c.send(json!({"id": 9, "method": "textDocument/hover", "params": {"textDocument": {"uri": "file:///no"}, "position": {"line": 0, "character": 0}}}));
    assert_eq!(answer(&mut c, 9)["result"], Value::Null);
    c.end();
}

/// Completion right after the change that asks for it, in a text that does not parse, and in UTF-16
#[test]
fn names_are_offered() {
    let d = dir("lsp-complete");
    let main = d.join("main.zsc");
    std::fs::write(d.join("lib.zsc"), "// A point\nexport fn area(r: f64) -> f64 { r }\ntype P = { x: f64 }\n").unwrap();
    let mut c = Client::start();
    let head = "import { area, P } from \"./lib.zsc\";\nfn m(p: P) -> f64 {\n";
    c.open(&main, &format!("{head}  1.0\n}}\n"));
    let mut ask = |version: i32, line: &str| {
        c.change(&main, version, &format!("{head}{line}\n}}\n"));
        let col = line.encode_utf16().count();
        c.send(json!({"id": 100 + version, "method": "textDocument/completion", "params": {"textDocument": {"uri": uri(&main)}, "position": {"line": 2, "character": col}, "context": {"triggerKind": 1}}}));
        loop {
            let m = c.read();
            if m["id"] == 100 + version {
                return m["result"].clone();
            }
        }
    };
    let r = ask(2, "  let s = \"😀\"; p.");
    assert_eq!(r, json!([{"label": "x", "kind": 5, "detail": "x: f64", "sortText": "0x"}]));
    let r = ask(3, "  let s = \"😀\"; ar");
    let area = r.as_array().unwrap().iter().find(|c| c["label"] == "area").unwrap();
    assert_eq!(*area, json!({"label": "area", "kind": 3, "detail": "export fn area(r: f64) -> f64", "documentation": {"kind": "plaintext", "value": "// A point"}, "sortText": "1area"}));
    assert_eq!(ask(4, "  // p."), json!([]));
    c.end();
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
