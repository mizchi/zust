//! Actually starts `zust-analyzer` and checks that diagnostics come back over stdio.

use std::io::{BufReader, Write};
use std::process::{Command, Stdio};

use zust_analyzer::{read_msg, write_msg};
use serde_json::{Value, json};

#[test]
fn diagnostics_roundtrip() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_zust-analyzer"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut send = |v: Value| write_msg(&mut stdin, &v.to_string()).unwrap();
    let uri = "file:///t.rs";

    send(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}));
    let r: Value = serde_json::from_str(&read_msg(&mut stdout).unwrap().unwrap()).unwrap();
    assert_eq!(r["id"], 1);
    assert_eq!(r["result"]["capabilities"]["textDocumentSync"], 2);
    send(json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}));

    // Open a version with a type error
    let bad = "fn f() -> u8 {\n    1i64\n}\nfn main() {}\n";
    send(json!({"jsonrpc": "2.0", "method": "textDocument/didOpen",
        "params": {"textDocument": {"uri": uri, "languageId": "rust", "version": 1, "text": bad}}}));
    let d: Value = serde_json::from_str(&read_msg(&mut stdout).unwrap().unwrap()).unwrap();
    assert_eq!(d["method"], "textDocument/publishDiagnostics");
    let diags = d["params"]["diagnostics"].as_array().unwrap();
    assert_eq!(diags.len(), 1, "{d}");
    assert_eq!(diags[0]["range"]["start"]["line"], 1);
    assert!(
        diags[0]["message"]
            .as_str()
            .unwrap()
            .contains("mismatched types")
    );

    // Fixing it makes the diagnostic go away
    let good = "fn f() -> u8 {\n    1\n}\nfn main() {}\n";
    send(json!({"jsonrpc": "2.0", "method": "textDocument/didChange",
        "params": {"textDocument": {"uri": uri, "version": 2}, "contentChanges": [{"text": good}]}}));
    let d: Value = serde_json::from_str(&read_msg(&mut stdout).unwrap().unwrap()).unwrap();
    assert_eq!(d["params"]["version"], 2);
    assert_eq!(d["params"]["diagnostics"].as_array().unwrap().len(), 0);

    send(json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}));
    let r: Value = serde_json::from_str(&read_msg(&mut stdout).unwrap().unwrap()).unwrap();
    assert_eq!(r["id"], 2);
    send(json!({"jsonrpc": "2.0", "method": "exit"}));
    stdin.flush().ok();
    drop(stdin);
    assert!(child.wait().unwrap().success());
}

/// didChange with ranges (incremental sync): each change edits the text the one before it left, at UTF-16 columns;
/// one without a range is the full text
#[test]
fn incremental_changes() {
    use zust_analyzer::Server;
    let mut srv = Server::new();
    let uri = "file:///inc.rs";
    let diags = |r: Vec<String>| -> Vec<Value> {
        let d: Value = serde_json::from_str(&r[0]).unwrap();
        assert_eq!(d["method"], "textDocument/publishDiagnostics");
        d["params"]["diagnostics"].as_array().unwrap().clone()
    };
    let change = |srv: &mut Server, v: u32, changes: Value| {
        srv.handle(&json!({"jsonrpc": "2.0", "method": "textDocument/didChange",
            "params": {"textDocument": {"uri": uri, "version": v}, "contentChanges": changes}}).to_string())
    };
    let range = |l0: u32, c0: u32, l1: u32, c1: u32| json!({"start": {"line": l0, "character": c0}, "end": {"line": l1, "character": c1}});
    let names = |srv: &mut Server| -> Vec<String> {
        let r = srv.handle(&json!({"jsonrpc": "2.0", "id": 9, "method": "textDocument/documentSymbol", "params": {"textDocument": {"uri": uri}}}).to_string());
        let r: Value = serde_json::from_str(&r[0]).unwrap();
        r["result"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap().to_string()).collect()
    };
    // (`𝄞` is two UTF-16 units and four bytes, `é` one and two: `i64` starts at column 21)
    let text = "fn f() -> u8 {\n    let _s = \"𝄞é\"; 1i64\n}\nfn main() {}\n";
    let r = srv.handle(&json!({"jsonrpc": "2.0", "method": "textDocument/didOpen",
        "params": {"textDocument": {"uri": uri, "languageId": "rust", "version": 1, "text": text}}}).to_string());
    assert_eq!(diags(r).len(), 1);
    // Deleting `i64` fixes the type error
    let r = change(&mut srv, 2, json!([{"range": range(1, 21, 1, 24), "text": ""}]));
    assert_eq!(diags(r).len(), 0, "{}", names(&mut srv).join(","));
    // Two changes in one message: the second's positions are in the text after the first
    let r = change(&mut srv, 3, json!([
        {"range": range(0, 0, 0, 0), "text": "fn added_a() {}\n"},
        {"range": range(5, 0, 5, 0), "text": "fn added_b() {}\n"},
    ]));
    assert_eq!(diags(r).len(), 0);
    assert_eq!(names(&mut srv), ["added_a", "f", "main", "added_b"]);
    // A replacement across lines, and an end past the end of its line (the line's end)
    let r = change(&mut srv, 4, json!([{"range": range(1, 3, 3, 99), "text": "g() {}"}]));
    assert_eq!(diags(r).len(), 0);
    assert_eq!(names(&mut srv), ["added_a", "g", "main", "added_b"]);
    // The full text, then a range in it
    let r = change(&mut srv, 5, json!([{"text": "fn main() {}\n"}, {"range": range(0, 0, 0, 0), "text": "fn h() -> u8 { 1i64 }\n"}]));
    assert_eq!(diags(r).len(), 1);
    assert_eq!(names(&mut srv), ["h", "main"]);
}

/// documentSymbol (the tree of an open document) and workspace/symbol (search by name in the open documents and the workspace's .rs files)
#[test]
fn symbols() {
    use zust_analyzer::Server;
    let root = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("lsp_symbols");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(root.join("target")).unwrap();
    std::fs::write(root.join("src/geom.rs"), "pub struct Point { pub x: f64, pub y: f64 }\nimpl Point {\n    pub fn norm(&self) -> f64 { 0.0 }\n}\n").unwrap();
    // (nothing under target is looked at)
    std::fs::write(root.join("target/junk.rs"), "fn point_junk() {}\n").unwrap();
    let uri_root = format!("file://{}", root.display());
    let mut srv = Server::new();
    let r = srv.handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"rootUri": uri_root}}).to_string());
    let r: Value = serde_json::from_str(&r[0]).unwrap();
    assert_eq!(r["result"]["capabilities"]["workspaceSymbolProvider"], true);
    assert_eq!(r["result"]["capabilities"]["documentSymbolProvider"], true);

    let uri = format!("{uri_root}/src/main.rs");
    let text = "mod util {\n    pub fn point_dist() -> u32 { 1 }\n}\nenum Shape { Circle(f64), Rect { w: f64 } }\nfn main() {}\n";
    srv.handle(&json!({"jsonrpc": "2.0", "method": "textDocument/didOpen",
        "params": {"textDocument": {"uri": uri, "languageId": "rust", "version": 1, "text": text}}}).to_string());

    // documentSymbol: the tree and positions (lines and columns are 0-based)
    let r = srv.handle(&json!({"jsonrpc": "2.0", "id": 2, "method": "textDocument/documentSymbol", "params": {"textDocument": {"uri": uri}}}).to_string());
    let r: Value = serde_json::from_str(&r[0]).unwrap();
    let syms = r["result"].as_array().unwrap();
    let names: Vec<&str> = syms.iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["util", "Shape", "main"]);
    assert_eq!(syms[0]["kind"], 2);
    assert_eq!(syms[0]["children"][0]["name"], "point_dist");
    assert_eq!(syms[0]["children"][0]["selectionRange"]["start"], json!({"line": 1, "character": 11}));
    let vars: Vec<&str> = syms[1]["children"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(vars, ["Circle", "Rect"]);
    assert_eq!(syms[1]["children"][1]["children"][0]["name"], "w");

    // workspace/symbol (same rules as rust-analyzer): from the open document and from src/geom.rs, which is not open.
    // When a type matches, only types (`point` → struct Point; the fn point_dist and impls are not shown)
    let ask = |srv: &mut Server, id: u32, q: &str| -> Value {
        let r = srv.handle(&json!({"jsonrpc": "2.0", "id": id, "method": "workspace/symbol", "params": {"query": q}}).to_string());
        serde_json::from_str(&r[0]).unwrap()
    };
    let r = ask(&mut srv, 3, "point");
    let hits: Vec<(String, String)> = r["result"].as_array().unwrap().iter()
        .map(|s| (s["name"].as_str().unwrap().to_string(), s["location"]["uri"].as_str().unwrap().rsplit('/').next().unwrap().to_string()))
        .collect();
    assert_eq!(hits, vec![("Point".to_string(), "geom.rs".to_string())], "{hits:?}");
    // When no type matches, from everything (fields are not shown)
    let r = ask(&mut srv, 31, "point_d");
    let pd = r["result"].as_array().unwrap().iter().find(|s| s["name"] == "point_dist").unwrap();
    assert_eq!(pd["containerName"], "util");
    assert_eq!(pd["kind"], 12);
    assert!(!r["result"].as_array().unwrap().iter().any(|h| h["name"] == "point_junk"), "{r}");
    // A query containing uppercase letters is case-sensitive
    assert_eq!(ask(&mut srv, 32, "POint")["result"].as_array().unwrap().len(), 0);

    // Those containing the characters in order (`nrm` → norm; the containerName of an impl member is the owning type), and rereading after the file is rewritten
    let r = ask(&mut srv, 4, "nrm");
    assert_eq!(r["result"][0]["name"], "norm");
    assert_eq!(r["result"][0]["containerName"], "Point");
    std::fs::write(root.join("src/geom.rs"), "pub struct Point2 {}\n// changed file\n").unwrap();
    let r = srv.handle(&json!({"jsonrpc": "2.0", "id": 5, "method": "workspace/symbol", "params": {"query": "nrm"}}).to_string());
    let r: Value = serde_json::from_str(&r[0]).unwrap();
    assert_eq!(r["result"].as_array().unwrap().len(), 0, "{r}");

    // The symbols of the edited text
    let text2 = "fn renamed_fn() {}\n";
    srv.handle(&json!({"jsonrpc": "2.0", "method": "textDocument/didChange",
        "params": {"textDocument": {"uri": uri, "version": 2}, "contentChanges": [{"text": text2}]}}).to_string());
    let r = srv.handle(&json!({"jsonrpc": "2.0", "id": 6, "method": "workspace/symbol", "params": {"query": "renamed"}}).to_string());
    let r: Value = serde_json::from_str(&r[0]).unwrap();
    assert_eq!(r["result"][0]["name"], "renamed_fn");
}

/// definition / references: locals, methods (from the receiver's type), `use`d items, references across files
#[test]
fn definition_and_references() {
    nav(usize::MAX, "lsp_nav");
}

/// The same, with all the workspace's files made slim (the text thrown away and reread for references)
#[test]
fn definition_and_references_slim() {
    nav(0, "lsp_nav_slim");
}

fn nav(budget: usize, dir: &str) {
    use zust_analyzer::Server;
    let root = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(dir);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    // Exercise the shared name index as well as the reload path.
    for i in 0..18 {
        std::fs::write(root.join(format!("src/other{i}.rs")), "pub struct Unrelated;\n").unwrap();
    }
    std::fs::write(root.join("src/geom.rs"), "pub struct Point { pub x: f64 }\nimpl Point {\n    pub fn new() -> Point { Point { x: 0.0 } }\n    pub fn norm(&self) -> f64 { self.x }\n}\npub fn norm() {}\n").unwrap();
    let uri_root = format!("file://{}", root.display());
    let mut srv = Server::new();
    srv.set_mem_budget(budget);
    let r = srv.handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"rootUri": uri_root}}).to_string());
    let r: Value = serde_json::from_str(&r[0]).unwrap();
    assert_eq!(r["result"]["capabilities"]["definitionProvider"], true);
    assert_eq!(r["result"]["capabilities"]["referencesProvider"], true);
    let uri = format!("{uri_root}/src/main.rs");
    let text = "mod geom;\nuse geom::Point;\nfn main() {\n    let p = Point::new();\n    let n = p.norm();\n    helper(n);\n}\nfn helper(x: f64) -> f64 { x }\n";
    srv.handle(&json!({"jsonrpc": "2.0", "method": "textDocument/didOpen",
        "params": {"textDocument": {"uri": uri, "languageId": "rust", "version": 1, "text": text}}}).to_string());
    let mut id = 10;
    let mut ask = |method: &str, line: u32, ch: u32| -> Vec<(String, u64, u64)> {
        id += 1;
        let r = srv.handle(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": {"textDocument": {"uri": uri},
            "position": {"line": line, "character": ch}, "context": {"includeDeclaration": true}}}).to_string());
        let r: Value = serde_json::from_str(&r[0]).unwrap();
        let v = match &r["result"] {
            Value::Array(a) => a.clone(),
            Value::Null => vec![],
            o => vec![o.clone()],
        };
        let mut out: Vec<(String, u64, u64)> = v.iter()
            .map(|l| (l["uri"].as_str().unwrap().rsplit('/').next().unwrap().to_string(), l["range"]["start"]["line"].as_u64().unwrap(), l["range"]["start"]["character"].as_u64().unwrap()))
            .collect();
        out.sort();
        out
    };
    let at = |f: &str, l: u64, c: u64| (f.to_string(), l, c);
    // The Point of `Point::new()` → the struct in geom.rs, new → the impl's method
    assert_eq!(ask("textDocument/definition", 3, 12), [at("geom.rs", 0, 11)]);
    assert_eq!(ask("textDocument/definition", 3, 19), [at("geom.rs", 2, 11)]);
    // `p.norm()`: the method of p's type (Point), not the fn of the same name geom::norm
    assert_eq!(ask("textDocument/definition", 4, 14), [at("geom.rs", 3, 11)]);
    // Locals
    assert_eq!(ask("textDocument/definition", 5, 11), [at("main.rs", 4, 8)]);
    assert_eq!(ask("textDocument/definition", 7, 28), [at("main.rs", 7, 10)]);
    // References: helper is the declaration and the call; Point across files (use, path, impl, return type, struct expression)
    assert_eq!(ask("textDocument/references", 7, 4), [at("main.rs", 5, 4), at("main.rs", 7, 3)]);
    let refs = ask("textDocument/references", 0, 12);
    assert!(refs.is_empty(), "{refs:?}"); // (the geom of `mod geom` is a module: no references are returned)
    let refs = ask("textDocument/references", 1, 11);
    assert_eq!(refs, [at("geom.rs", 0, 11), at("geom.rs", 1, 5), at("geom.rs", 2, 20), at("geom.rs", 2, 28), at("main.rs", 1, 10), at("main.rs", 3, 12)]);

    // A missing definition can be cached too. The document stays open
    // while an unopened file gains, moves and loses a method on disk.
    let geom = root.join("src/geom.rs");
    for line in [None, Some(2), Some(5), None] {
        let method = line.map(|n| format!("{}pub fn norm(&self) {{}}", "\n".repeat(n))).unwrap_or_default();
        std::fs::write(&geom, format!("pub struct Point; impl Point {{ pub fn new() -> Point {{ Point }} {method} }}")).unwrap();
        let expected = line.map(|l| at("geom.rs", l as u64, 7)).into_iter().collect::<Vec<_>>();
        let mut locations = expected.clone();
        if line.is_some() {
            locations.push(at("main.rs", 4, 14));
        }
        for _ in 0..2 {
            assert_eq!(ask("textDocument/definition", 4, 14), expected);
            assert_eq!(ask("textDocument/references", 4, 14), locations);
        }
    }
}

/// hover and completion: signatures, doc comments, local types, `x.|` (members of the receiver's type), `Q::|`, the middle of a name
#[test]
fn hover_and_completion() {
    use zust_analyzer::Server;
    let root = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("lsp_hover");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/geom.rs"), "/// 平面の点\npub struct Point { pub x: f64, pub y: f64 }\nimpl Point {\n    /// 原点\n    pub fn origin() -> Point { Point { x: 0.0, y: 0.0 } }\n    pub fn norm(&self) -> f64 { self.x }\n    pub fn shifted(&self) -> Option<Point> { None }\n}\n").unwrap();
    let uri_root = format!("file://{}", root.display());
    let mut srv = Server::new();
    let r = srv.handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"rootUri": uri_root}}).to_string());
    let r: Value = serde_json::from_str(&r[0]).unwrap();
    assert_eq!(r["result"]["capabilities"]["hoverProvider"], true);
    assert!(r["result"]["capabilities"]["completionProvider"].is_object());
    let uri = format!("{uri_root}/src/main.rs");
    let text = "mod geom;\nuse geom::Point;\nfn main() {\n    let p = Point::origin();\n    let q = p.shifted().unwrap();\n    let n = q.norm();\n    let v: Vec<Point> = vec![];\n    v.\n    Point::\n    no\n}\n";
    srv.handle(&json!({"jsonrpc": "2.0", "method": "textDocument/didOpen",
        "params": {"textDocument": {"uri": uri, "languageId": "rust", "version": 1, "text": text}}}).to_string());
    let mut id = 10;
    let mut ask = |method: &str, line: u32, ch: u32| -> Value {
        id += 1;
        let r = srv.handle(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": {"textDocument": {"uri": uri},
            "position": {"line": line, "character": ch}}}).to_string());
        let r: Value = serde_json::from_str(&r[0]).unwrap();
        r["result"].clone()
    };
    let hover = |v: Value| v["contents"]["value"].as_str().unwrap_or("").to_string();
    let labels = |v: Value| -> Vec<String> { v["items"].as_array().unwrap().iter().map(|x| x["label"].as_str().unwrap().to_string()).collect() };
    // The definition's signature and doc comment
    let h = hover(ask("textDocument/hover", 3, 20));
    assert!(h.contains("pub fn origin() -> Point") && h.contains("原点") && h.contains("impl Point"), "{h}");
    let h = hover(ask("textDocument/hover", 1, 11));
    assert!(h.contains("pub struct Point") && h.contains("平面の点"), "{h}");
    // A local's type: Option<Point>::unwrap → Point
    assert!(hover(ask("textDocument/hover", 4, 8)).contains("q: Point"));
    assert!(hover(ask("textDocument/hover", 5, 8)).contains("n: f64"));
    // q.norm() is Point::norm
    assert!(hover(ask("textDocument/hover", 5, 15)).contains("pub fn norm(&self) -> f64"));
    // `p.|`: Point's members; `v.|`: methods of Vec (and slices)
    let c = labels(ask("textDocument/completion", 4, 14));
    assert!(c.contains(&"shifted".to_string()) && c.contains(&"x".to_string()) && !c.contains(&"push".to_string()), "{c:?}");
    let c = labels(ask("textDocument/completion", 7, 6));
    if std::env::var_os("ZUST_ANALYZER_NO_STD").is_none() && c.iter().any(|x| x == "len") {
        assert!(c.contains(&"push".to_string()) && c.contains(&"iter".to_string()), "{c:?}");
    }
    // `Point::|`: associated fns and what is not a field
    let c = labels(ask("textDocument/completion", 8, 11));
    assert!(c.contains(&"origin".to_string()), "{c:?}");
    // The middle of a name `no|`: not the local n, but those starting with / containing n (norm is a member of Point, so it does not appear)
    let c = labels(ask("textDocument/completion", 9, 6));
    assert!(!c.is_empty() && c.iter().all(|x| x.to_lowercase().contains('n')), "{c:?}");
}

/// rename (prepareRename, rewriting other files too, refusals with a reason), signatureHelp, documentHighlight
#[test]
fn rename_signature_highlight() {
    use zust_analyzer::Server;
    let root = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("lsp_rename");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/geom.rs"), "pub struct Point { pub x: f64 }\nimpl Point {\n    pub fn scale(&self, k: f64, d: f64) -> f64 { self.x * k + d }\n}\n").unwrap();
    let uri_root = format!("file://{}", root.display());
    let mut srv = Server::new();
    let r = srv.handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"rootUri": uri_root}}).to_string());
    let r: Value = serde_json::from_str(&r[0]).unwrap();
    let caps = &r["result"]["capabilities"];
    assert_eq!(caps["renameProvider"]["prepareProvider"], true);
    assert_eq!(caps["documentHighlightProvider"], true);
    assert!(caps["signatureHelpProvider"]["triggerCharacters"].as_array().unwrap().contains(&json!("(")));
    let uri = format!("{uri_root}/src/main.rs");
    let text = "mod geom;\nuse geom::Point;\nfn main() {\n    let p = Point { x: 1.0 };\n    let s = p.scale(2.0, p.x);\n}\n";
    srv.handle(&json!({"jsonrpc": "2.0", "method": "textDocument/didOpen",
        "params": {"textDocument": {"uri": uri, "languageId": "rust", "version": 1, "text": text}}}).to_string());
    let mut id = 10;
    let mut ask = |method: &str, line: u32, ch: u32, extra: Value| -> Value {
        id += 1;
        let mut p = json!({"textDocument": {"uri": uri}, "position": {"line": line, "character": ch}});
        if let Value::Object(m) = extra {
            p.as_object_mut().unwrap().extend(m);
        }
        let r = srv.handle(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": p}).to_string());
        serde_json::from_str(&r[0]).unwrap()
    };
    // prepareRename: the name's range and the current name
    let r = ask("textDocument/prepareRename", 4, 15, json!({}));
    assert_eq!(r["result"]["placeholder"], "scale", "{r}");
    assert_eq!(r["result"]["range"]["start"]["character"], 14);
    // The field x: the definition and self.x in geom.rs, and `Point { x: .. }` and `p.x` in main.rs
    let r = ask("textDocument/rename", 4, 27, json!({"newName": "px"}));
    let ch = &r["result"]["changes"];
    let geom = ch.as_object().unwrap().iter().find(|(k, _)| k.ends_with("geom.rs")).map(|(_, v)| v.as_array().unwrap().len());
    assert_eq!(geom, Some(2), "{r}");
    assert_eq!(ch[&uri].as_array().unwrap().len(), 2, "{r}");
    assert!(ch[&uri].as_array().unwrap().iter().all(|e| e["newText"] == "px"));
    // When refusing: an error with a reason
    let r = ask("textDocument/rename", 4, 27, json!({"newName": "fn"}));
    assert_eq!(r["error"]["code"], -32803, "{r}");
    let r = ask("textDocument/prepareRename", 3, 22, json!({}));
    assert!(r["error"]["message"].as_str().is_some_and(|m| !m.is_empty()), "{r}");
    // signatureHelp: `p.scale(2.0, |p.x)` is the second (self is not counted)
    let r = ask("textDocument/signatureHelp", 4, 25, json!({}));
    let sg = &r["result"]["signatures"][0];
    assert_eq!(sg["label"], "pub fn scale(&self, k: f64, d: f64) -> f64", "{r}");
    assert_eq!(sg["parameters"].as_array().unwrap().len(), 2);
    assert_eq!(r["result"]["activeParameter"], 1);
    let l = sg["label"].as_str().unwrap();
    let p0 = &sg["parameters"][0]["label"];
    assert_eq!(&l[p0[0].as_u64().unwrap() as usize..p0[1].as_u64().unwrap() as usize], "k: f64");
    assert!(ask("textDocument/signatureHelp", 3, 10, json!({}))["result"].is_null());
    // documentHighlight: p in this file (the definition and the 2 uses)
    let r = ask("textDocument/documentHighlight", 3, 8, json!({}));
    assert_eq!(r["result"].as_array().unwrap().len(), 3, "{r}");
}

/// Compares type inference (the types in hover) with rust-analyzer's answers: iterator elements, type arguments from closure return values, associated type projections,
/// tuples, turbofish, methods of number types (inside core's macros). Needs std, so does nothing if it is not found
#[test]
fn type_inference_like_rust_analyzer() {
    use zust_analyzer::Server;
    if std::env::var_os("ZUST_ANALYZER_NO_STD").is_some() || std::process::Command::new("rustc").args(["--print", "sysroot"]).output().map(|o| !o.status.success()).unwrap_or(true) {
        return;
    }
    let root = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("lsp_types");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"ty\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();
    let text = "pub struct D { pub name: String, pub n: u8 }\npub fn f(ws: &[&D], uses: Vec<(String, Vec<String>)>, v: Vec<D>, o: Option<D>, r: Result<D, String>) {\n    let a = uses.iter().find(|u| u.0 == \"x\");\n    let b = a.map(|u| u.1[0].as_str());\n    let c = ws.get(0);\n    let d = c.and_then(|w| w.name.chars().next());\n    let e = v.iter().enumerate().filter(|(i, x)| x.n > 0 && *i > 0).count();\n    let g = v.iter().map(|x| x.n).max();\n    let h = 3u8.wrapping_sub(1);\n    let k = v.first();\n    let l = uses[0].0.len();\n    let m = o.as_ref().map(|x| &x.name);\n    let p = v.iter().rev().next();\n    let q: Vec<u8> = v.iter().map(|x| x.n).collect();\n    let s = r.as_ref().ok();\n    let t = v.len().checked_sub(1);\n    let w = uses.iter().map(|u| &u.1).flatten().count();\n    let y = v.iter().filter_map(|x| x.name.chars().next()).last();\n    let z = k.map(|x| x.n.count_ones());\n}\npub fn g(m: std::collections::HashMap<String, Vec<u8>>, s: &str, v: Vec<D>) -> Option<u8> {\n    let a1 = m.iter().map(|(k, x)| (k.len(), x.len())).next();\n    let a2 = m.get(\"x\").map(|x| x.len());\n    let a3 = s.split(',').map(|p| p.trim()).collect::<Vec<_>>();\n    let a4 = s.chars().rev().enumerate().last();\n    let a5 = v.iter().map(|x| x.n as u32).sum::<u32>();\n    let a6 = m.values().flatten().copied().max();\n    let a7 = s.parse::<u8>().ok();\n    let a8 = v.iter().position(|x| x.n == 0);\n    let a9 = m.keys().cloned().collect::<Vec<String>>();\n    let b1 = s.lines().next().unwrap_or(\"\");\n    let b2 = v.iter().find_map(|x| x.name.find('a'));\n    let b3 = 1u32.saturating_add(2).leading_zeros();\n    let b4 = (1i64).abs().pow(2);\n    let b5 = v.iter().zip(s.bytes()).map(|(x, c)| x.n + c).max();\n    let b6 = m.into_iter().filter(|(k, _)| !k.is_empty()).map(|(_, x)| x).next();\n    let c1 = m.iter();\n    let c2 = m.iter().map(|(k, x)| k.len());\n    let c3 = m.iter().map(|(k, x)| (k.len(), 1u8));\n    let c4 = m.iter().map(|e| e.0.len());\n    let c5 = m.iter().map(|(k, x)| x.len());\n    let c6 = m.iter().map(|(aa, bb)| bb.len());\n    let c7 = m.iter().map(|(aa, bb)| bb);\n    None\n}\n";
    std::fs::write(root.join("src/lib.rs"), text).unwrap();
    let uri_root = format!("file://{}", root.display());
    let mut srv = Server::new();
    srv.handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"rootUri": uri_root}}).to_string());
    let uri = format!("{uri_root}/src/lib.rs");
    srv.handle(&json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {"textDocument": {"uri": uri, "languageId": "rust", "version": 1, "text": text}}}).to_string());
    // (rust-analyzer's hover types)
    let want: &[(&str, &str)] = &[
        ("a", "Option<&(String, Vec<String>)>"),
        ("b", "Option<&str>"),
        ("c", "Option<&&D>"),
        ("d", "Option<char>"),
        ("e", "usize"),
        ("g", "Option<u8>"),
        ("h", "u8"),
        ("k", "Option<&D>"),
        ("l", "usize"),
        ("m", "Option<&String>"),
        ("p", "Option<&D>"),
        ("q", "Vec<u8>"),
        ("s", "Option<&D>"),
        ("t", "Option<usize>"),
        ("w", "usize"),
        ("y", "Option<char>"),
        ("z", "Option<u32>"),
        ("a1", "Option<(usize, usize)>"),
        ("a2", "Option<usize>"),
        ("a3", "Vec<&str>"),
        ("a4", "Option<(usize, char)>"),
        ("a5", "u32"),
        ("a6", "Option<u8>"),
        ("a7", "Option<u8>"),
        ("a8", "Option<usize>"),
        ("a9", "Vec<String>"),
        ("b1", "&str"),
        ("b2", "Option<usize>"),
        ("b3", "u32"),
        ("b4", "i64"),
        ("b5", "Option<u8>"),
        ("b6", "Option<Vec<u8>>"),
        ("c1", "Iter<'_, String, Vec<u8>>"),
        ("c2", "Map<Iter<'_, String, Vec<u8>>, impl FnMut((&String, &Vec<u8>)) -> usize>"),
        ("c3", "Map<Iter<'_, String, Vec<u8>>, impl FnMut((&String, &Vec<u8>)) -> (usize, u8)>"),
        ("c4", "Map<Iter<'_, String, Vec<u8>>, impl FnMut((&String, &Vec<u8>)) -> usize>"),
        ("c5", "Map<Iter<'_, String, Vec<u8>>, impl FnMut((&String, &Vec<u8>)) -> usize>"),
        ("c6", "Map<Iter<'_, String, Vec<u8>>, impl FnMut((&String, &Vec<u8>)) -> usize>"),
        ("c7", "Map<Iter<'_, String, Vec<u8>>, impl FnMut((&String, &Vec<u8>)) -> &Vec<u8>>")
    ];
    let mut id = 10;
    let mut bad = vec![];
    for (name, ty) in want {
        let (li, l) = text.lines().enumerate().find(|(_, l)| l.trim_start().starts_with(&format!("let {name} ")) || l.trim_start().starts_with(&format!("let {name}:"))).unwrap();
        let ch = l.find(&format!("let {name}")).unwrap() + 4;
        id += 1;
        let r = srv.handle(&json!({"jsonrpc": "2.0", "id": id, "method": "textDocument/hover", "params": {"textDocument": {"uri": uri}, "position": {"line": li, "character": ch}}}).to_string());
        let r: Value = serde_json::from_str(&r[0]).unwrap();
        let h = r["result"]["contents"]["value"].as_str().unwrap_or("").to_string();
        if !h.contains(&format!("{name}: {ty}")) {
            bad.push(format!("{name}: want {ty}, got {h:?}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// A document of a Cargo workspace is checked with its crate (mod ws): `mod a;` and a path dependency resolve (no
/// false `unsupported item` / `no main function`), an unsaved module shows its own errors at its own lines, a
/// `#[cfg(test)]` module is checked, and a dependency's own error is not shown
#[test]
fn crate_level_diagnostics() {
    use zust_analyzer::Server;
    let dir = std::env::temp_dir().join(format!("zust_analyzer_ws_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let put = |p: &str, t: &str| {
        let f = dir.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, t).unwrap();
    };
    put("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nutil = { path = \"util\" }\n");
    put("src/main.rs", "mod a;\nfn main() {\n    println!(\"{}\", a::f() + util::g());\n}\n");
    put("src/a.rs", "pub fn f() -> u32 {\n    1\n}\n");
    put("util/Cargo.toml", "[package]\nname = \"util\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
    // (zago reads a lock file: it has no resolver yet)
    put("Cargo.lock", "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\n \"util\",\n]\n\n[[package]]\nname = \"util\"\nversion = \"0.1.0\"\n");
    put("util/src/lib.rs", "pub fn g() -> u32 {\n    let s: u32 = \"not a number\";\n    2\n}\n");
    let mut srv = Server::new();
    let root = format!("file://{}", dir.display());
    srv.handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"rootUri": root}}).to_string());
    let uri = |p: &str| format!("file://{}", dir.join(p).display());
    // (each publishDiagnostics: uri → its messages)
    let shown = |out: Vec<String>| -> Vec<(String, Vec<String>)> {
        out.iter()
            .map(|m| serde_json::from_str::<Value>(m).unwrap())
            .filter(|v| v["method"] == "textDocument/publishDiagnostics")
            .map(|v| (v["params"]["uri"].as_str().unwrap().to_string(), v["params"]["diagnostics"].as_array().unwrap().iter().map(|d| format!("{}: {}", d["range"]["start"]["line"], d["message"].as_str().unwrap())).collect()))
            .collect()
    };
    let open = |srv: &mut Server, p: &str, text: &str, v: u32| {
        srv.handle(&json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {"textDocument": {"uri": uri(p), "languageId": "rust", "version": v, "text": text}}}).to_string())
    };
    let change = |srv: &mut Server, p: &str, text: &str, v: u32| {
        srv.handle(&json!({"jsonrpc": "2.0", "method": "textDocument/didChange", "params": {"textDocument": {"uri": uri(p), "version": v}, "contentChanges": [{"text": text}]}}).to_string())
    };
    let main = std::fs::read_to_string(dir.join("src/main.rs")).unwrap();
    assert_eq!(shown(open(&mut srv, "src/main.rs", &main, 1)), [(uri("src/main.rs"), vec![])]);
    // (a.rs opened with an error, not saved: at line 1 (0-based) of a.rs)
    let r = shown(open(&mut srv, "src/a.rs", "pub fn f() -> u32 {\n    'c'\n}\n", 1));
    assert!(r.iter().any(|(u, d)| *u == uri("src/a.rs") && d.len() == 1 && d[0].starts_with("1: mismatched types")), "{r:?}");
    assert!(r.iter().all(|(u, d)| *u != uri("src/main.rs") || d.is_empty()), "{r:?}");
    // (fixed: cleared)
    let r = shown(change(&mut srv, "src/a.rs", "pub fn f() -> u32 {\n    1\n}\n", 2));
    assert!(r.contains(&(uri("src/a.rs"), vec![])), "{r:?}");
    // (a #[cfg(test)] module: checked, as rust-analyzer does)
    let r = shown(change(&mut srv, "src/a.rs", "pub fn f() -> u32 {\n    1\n}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {\n        let x: u8 = \"s\";\n    }\n}\n", 3));
    assert!(r.iter().any(|(u, d)| *u == uri("src/a.rs") && d.iter().any(|m| m.starts_with("7: mismatched types"))), "{r:?}");
    // (the dependency's own error is never shown)
    assert!(r.iter().all(|(u, _)| !u.contains("/util/")), "{r:?}");
    // (a module added after the plan: `mod b;` in the unsaved main.rs, b.rs written since; b.rs is checked with its
    // crate, not alone (`no main function`))
    put("src/b.rs", "pub fn h() -> u32 {\n    3\n}\n");
    let main2 = "mod a;\nmod b;\nfn main() {\n    println!(\"{}\", a::f() + b::h() + util::g());\n}\n";
    let r = shown(change(&mut srv, "src/main.rs", main2, 2));
    assert!(r.contains(&(uri("src/main.rs"), vec![])), "{r:?}");
    let r = shown(open(&mut srv, "src/b.rs", "pub fn h() -> u32 {\n    3\n}\n", 1));
    assert!(r.contains(&(uri("src/b.rs"), vec![])) && r.iter().all(|(_, d)| d.iter().all(|m| !m.contains("main"))), "{r:?}");
    let r = shown(change(&mut srv, "src/b.rs", "pub fn h() -> u32 {\n    \"three\"\n}\n", 2));
    assert!(r.iter().any(|(u, d)| *u == uri("src/b.rs") && d.len() == 1 && d[0].starts_with("1: mismatched types")), "{r:?}");
    // (a module not open with an error, then taken out of the crate: its error is cleared)
    put("src/c.rs", "pub fn k() -> u32 {\n    'k'\n}\n");
    let main3 = "mod a;\nmod b;\nmod c;\nfn main() {\n    println!(\"{}\", a::f() + b::h() + c::k() + util::g());\n}\n";
    let r = shown(change(&mut srv, "src/main.rs", main3, 3));
    assert!(r.iter().any(|(u, d)| *u == uri("src/c.rs") && d.len() == 1), "{r:?}");
    let r = shown(change(&mut srv, "src/main.rs", main2, 4));
    assert!(r.contains(&(uri("src/c.rs"), vec![])), "{r:?}");
    // (a check's result for a version older than the document's is dropped: the newer one's check follows)
    let b = dir.join("src/b.rs").canonicalize().unwrap();
    let stale = zust_analyzer::Ev::Checked {
        close_generation: 0, versions: vec![(b.clone(), json!(1), 0)], not_owned: vec![],
        shown: Some((vec![(b, vec![])], Default::default())), accepted: std::sync::mpsc::channel().0,
    };
    assert!(srv.on_event(stale).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file whose code `include!` puts in the crate is checked with it: its errors are at its own lines (and cleared
/// once fixed), and the lines after the include are the including file's
#[test]
fn included_code_diagnostics() {
    use zust_analyzer::Server;
    let dir = std::env::temp_dir().join(format!("zust_analyzer_include_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let put = |p: &str, t: &str| {
        let f = dir.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, t).unwrap();
    };
    put("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
    put("Cargo.lock", "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n");
    let main = "// main\ninclude!(\"gen.rs\");\nfn main() {\n    println!(\"{}\", h());\n}\n";
    put("src/main.rs", main);
    put("src/gen.rs", "// gen\npub fn h() -> u32 {\n    1\n}\n");
    let mut srv = Server::new();
    let root = format!("file://{}", dir.display());
    srv.handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"rootUri": root}}).to_string());
    let uri = |p: &str| format!("file://{}", dir.join(p).display());
    let shown = |out: Vec<String>| -> Vec<(String, Vec<String>)> {
        out.iter()
            .map(|m| serde_json::from_str::<Value>(m).unwrap())
            .filter(|v| v["method"] == "textDocument/publishDiagnostics")
            .map(|v| (v["params"]["uri"].as_str().unwrap().to_string(), v["params"]["diagnostics"].as_array().unwrap().iter().map(|d| format!("{}:{}: {}", d["range"]["start"]["line"], d["range"]["start"]["character"], d["message"].as_str().unwrap())).collect()))
            .collect()
    };
    let open = |srv: &mut Server, p: &str, text: &str, v: u32| {
        srv.handle(&json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {"textDocument": {"uri": uri(p), "languageId": "rust", "version": v, "text": text}}}).to_string())
    };
    let change = |srv: &mut Server, p: &str, text: &str, v: u32| {
        srv.handle(&json!({"jsonrpc": "2.0", "method": "textDocument/didChange", "params": {"textDocument": {"uri": uri(p), "version": v}, "contentChanges": [{"text": text}]}}).to_string())
    };
    assert_eq!(shown(open(&mut srv, "src/main.rs", main, 1)), [(uri("src/main.rs"), vec![])]);
    // (an error after the include: at the including file's line, 0-based)
    let r = shown(change(&mut srv, "src/main.rs", "// main\ninclude!(\"gen.rs\");\nfn main() {\n    let x: u32 = \"s\";\n    println!(\"{}\", h() + x);\n}\n", 2));
    assert!(r.iter().any(|(u, d)| *u == uri("src/main.rs") && d.len() == 1 && d[0].starts_with("3:17: mismatched types")), "{r:?}");
    let r = shown(change(&mut srv, "src/main.rs", main, 3));
    assert!(r.contains(&(uri("src/main.rs"), vec![])), "{r:?}");
    // (the included file opened with an error, not saved: checked with its crate (not alone: `no main function`), at
    // its own line)
    let r = shown(open(&mut srv, "src/gen.rs", "// gen\npub fn h() -> u32 {\n    \"s\"\n}\n", 1));
    assert!(r.iter().any(|(u, d)| *u == uri("src/gen.rs") && d.len() == 1 && d[0].starts_with("2:4: mismatched types")), "{r:?}");
    assert!(r.iter().all(|(u, d)| *u != uri("src/main.rs") || d.is_empty()), "{r:?}");
    // (fixed: cleared)
    let r = shown(change(&mut srv, "src/gen.rs", "// gen\npub fn h() -> u32 {\n    1\n}\n", 2));
    assert!(r.contains(&(uri("src/gen.rs"), vec![])), "{r:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Hold the worker's result until after didClose, so the race does not depend on scheduling.
#[test]
fn closing_a_document_discards_its_pending_crate_check() {
    use zust_analyzer::{Ev, Server};

    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("lsp_close_pending");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let put = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
    put("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
    put("Cargo.lock", "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n");
    put("src/main.rs", "mod a;\nfn main() {\n    let n: bool = a::f();\n}\n");
    put("src/a.rs", "pub fn f() -> bool { true }\n");
    put("src/removed.rs", "pub fn g() -> bool { 1 }\n");

    let mut srv = Server::new();
    let (_, rx) = srv.run_async();
    let root = format!("file://{}", dir.display());
    let main = format!("{root}/src/main.rs");
    let module = format!("{root}/src/a.rs");
    let removed = format!("{root}/src/removed.rs");
    let next_check = |srv: &mut Server| loop {
        let event = rx.recv_timeout(std::time::Duration::from_secs(20)).expect("worker result");
        match event {
            Ev::Done | Ev::Planned(Ok(())) => { srv.on_event(event); }
            _ => break event,
        }
    };
    let open = |srv: &mut Server, uri: &str, text: &str| {
        srv.handle(&json!({"method": "textDocument/didOpen", "params": {"textDocument": {"uri": uri, "version": 1, "text": text}}}).to_string());
    };
    let diagnostics = |messages: &[String], uri: &str| {
        messages.iter().map(|m| serde_json::from_str::<Value>(m).unwrap()["params"].clone())
            .find(|p| p["uri"] == uri).unwrap_or_else(|| panic!("no diagnostics for {uri} in {messages:?}"))
    };
    srv.handle(&json!({"id": 1, "method": "initialize", "params": {"rootUri": root}}).to_string());
    open(&mut srv, &module, "pub fn f() -> u32 { 1 }\n");
    let event = next_check(&mut srv);
    srv.on_event(event);
    open(&mut srv, &main, "mod a;\nmod removed;\nfn main() { removed::g(); }\n");
    let event = next_check(&mut srv);
    let old = diagnostics(&srv.on_event(event), &removed);
    assert!(!old["diagnostics"].as_array().unwrap().is_empty(), "{old}");

    srv.handle(&json!({"method": "textDocument/didChange", "params": {"textDocument": {"uri": main, "version": 2},
        "contentChanges": [{"text": "mod a;\nfn main() { let n: bool = 0; }\n"}]}}).to_string());
    let stale = next_check(&mut srv);
    // An unowned file in the queue makes the worker rediscover the module tree on retry.
    open(&mut srv, &format!("{root}/scratch.rs"), "fn main() {}");
    let clear = srv.handle(&json!({"method": "textDocument/didClose", "params": {"textDocument": {"uri": main}}}).to_string());
    assert_eq!(diagnostics(&clear, &main)["diagnostics"], json!([]));
    assert!(srv.on_event(stale).is_empty(), "the discarded overlay was published");

    let event = next_check(&mut srv);
    let fresh = srv.on_event(event);
    let saved = diagnostics(&fresh, &main);
    assert!(saved["version"].is_null(), "{saved}");
    assert_eq!(saved["diagnostics"].as_array().unwrap().len(), 1, "{saved}");
    assert_eq!(saved["diagnostics"][0]["range"]["start"]["line"], 2, "{saved}");
    assert_eq!(diagnostics(&fresh, &module)["version"], 1);
    // The discarded check also removed this module. Its diagnostic still needs clearing.
    assert_eq!(diagnostics(&fresh, &removed)["diagnostics"], json!([]));
}

/// Over stdio the crate checks run on the worker and their diagnostics come when ready: a two-file crate's documents
/// get no false errors, and an error in the unsaved module comes at its line
#[test]
fn crate_level_diagnostics_over_stdio() {
    let dir = std::env::temp_dir().join(format!("zust_analyzer_ws_io_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();
    std::fs::write(dir.join("Cargo.lock"), "version = 4\n\n[[package]]\nname = \"t\"\nversion = \"0.1.0\"\n").unwrap();
    std::fs::write(dir.join("src/main.rs"), "mod a;\nfn main() {\n    println!(\"{}\", a::f());\n}\n").unwrap();
    std::fs::write(dir.join("src/a.rs"), "pub fn f() -> u32 {\n    1\n}\n").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_zust-analyzer")).env("ZUST_ANALYZER_NO_STD", "1").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut send = |v: Value| write_msg(&mut stdin, &v.to_string()).unwrap();
    let uri = |p: &str| format!("file://{}", dir.join(p).display());
    send(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"rootUri": format!("file://{}", dir.display())}}));
    let mut next = |want: &str| -> Value {
        loop {
            let v: Value = serde_json::from_str(&read_msg(&mut stdout).unwrap().unwrap()).unwrap();
            if v["method"] == "textDocument/publishDiagnostics" && v["params"]["uri"] == want {
                return v;
            }
        }
    };
    let main = std::fs::read_to_string(dir.join("src/main.rs")).unwrap();
    send(json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {"textDocument": {"uri": uri("src/main.rs"), "languageId": "rust", "version": 1, "text": main}}}));
    let d = next(&uri("src/main.rs"));
    assert_eq!(d["params"]["diagnostics"].as_array().unwrap().len(), 0, "{d}");
    send(json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {"textDocument": {"uri": uri("src/a.rs"), "languageId": "rust", "version": 1, "text": "pub fn f() -> u32 {\n    true\n}\n"}}}));
    let d = next(&uri("src/a.rs"));
    let ds = d["params"]["diagnostics"].as_array().unwrap();
    assert!(ds.len() == 1 && ds[0]["range"]["start"]["line"] == 1, "{d}");
    assert_eq!(d["params"]["version"], 1);
    send(json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}));
    send(json!({"jsonrpc": "2.0", "method": "exit"}));
    drop(stdin);
    assert!(child.wait().unwrap().success());
    let _ = std::fs::remove_dir_all(&dir);
}

/// An input that ends inside a message (or with a malformed header) ends the server, with an error: it does not wait
/// for more
#[test]
fn input_error_ends_the_server() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_zust-analyzer")).env("ZUST_ANALYZER_NO_STD", "1").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"Content-Length: 100\r\n\r\n{\"jsonrpc\"").unwrap();
    drop(stdin);
    let t = std::time::Instant::now();
    let st = loop {
        if let Some(st) = child.try_wait().unwrap() {
            break st;
        }
        if t.elapsed() > std::time::Duration::from_secs(20) {
            let _ = child.kill();
            panic!("zust-analyzer did not end after its input ended inside a message");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert!(!st.success());
}

/// hover and zustc/typeAt at a use of a local, a method's or a field's name: the type zustc's check gave it (its
/// table), where the index's guess has none or another; in a generic fn, in its parameters' names. After an edit the
/// table is the new text's
#[test]
fn types_from_the_check() {
    use zust_analyzer::Server;
    let root = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("lsp_checked_types");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let uri_root = format!("file://{}", root.display());
    let mut srv = Server::new();
    srv.handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"rootUri": uri_root}}).to_string());
    let uri = format!("{uri_root}/main.rs");
    let text = "struct P {\n    x: u32,\n}\nfn g<T: Clone>(t: &T) -> T {\n    t.clone()\n}\nfn main() {\n    let s = \"7\";\n    let v = s.parse().unwrap();\n    let n: u64 = v;\n    let p = P { x: 1 };\n    let k = g(&p.x);\n    println!(\"{} {}\", n, k);\n}\n";
    let mut id = 10;
    let open = |srv: &mut Server, text: &str, version: u32| {
        let m = if version == 1 { "textDocument/didOpen" } else { "textDocument/didChange" };
        let p = if version == 1 {
            json!({"textDocument": {"uri": uri, "languageId": "rust", "version": 1, "text": text}})
        } else {
            json!({"textDocument": {"uri": uri, "version": version}, "contentChanges": [{"text": text}]})
        };
        let r = srv.handle(&json!({"jsonrpc": "2.0", "method": m, "params": p}).to_string());
        assert!(r.iter().any(|m| m.contains("publishDiagnostics") && m.contains("\"diagnostics\":[]")), "{r:?}");
    };
    let mut ask = |srv: &mut Server, text: &str, method: &str, line_has: &str, tok: &str| -> String {
        let (li, l) = text.lines().enumerate().find(|(_, l)| l.contains(line_has)).unwrap();
        let ch = l.find(line_has).unwrap() + line_has.find(tok).unwrap();
        id += 1;
        let r = srv.handle(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": {"textDocument": {"uri": uri}, "position": {"line": li, "character": ch}}}).to_string());
        let r: Value = serde_json::from_str(&r[0]).unwrap();
        if method == "textDocument/hover" { r["result"]["contents"]["value"].as_str().unwrap_or("").to_string() } else { r["result"].as_str().unwrap_or("").to_string() }
    };
    open(&mut srv, text, 1);
    // (v's type comes from where it is used: the index's guess cannot tell it)
    assert!(ask(&mut srv, text, "textDocument/hover", "let n: u64 = v", "v").contains("v: u64"));
    assert_eq!(ask(&mut srv, text, "zustc/typeAt", "let n: u64 = v", "v"), "u64");
    assert!(ask(&mut srv, text, "textDocument/hover", "    t.clone()", "t").contains("t: &T"));
    assert_eq!(ask(&mut srv, text, "zustc/typeAt", "    t.clone()", "clone"), "T");
    assert_eq!(ask(&mut srv, text, "zustc/typeAt", "g(&p.x)", "x"), "u32");
    // (an edit above: the table moves with the text)
    let text2 = format!("// a comment\n{text}");
    open(&mut srv, &text2, 2);
    assert!(ask(&mut srv, &text2, "textDocument/hover", "let n: u64 = v", "v").contains("v: u64"));
    assert_eq!(ask(&mut srv, &text2, "zustc/typeAt", "    t.clone()", "clone"), "T");
}

/// In a Cargo workspace: hover and zustc/typeAt take the types the crate's check gave a document's expressions (its
/// module's, a dependency's fn's result), and those of its newer text after a change
#[test]
fn types_from_the_crate_check() {
    use zust_analyzer::Server;
    let dir = std::env::temp_dir().join(format!("zust_analyzer_ws_types_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let put = |p: &str, t: &str| {
        let f = dir.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, t).unwrap();
    };
    put("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nutil = { path = \"util\" }\n");
    put("src/main.rs", "mod a;\nmod b;\nfn main() {\n    let k = util::g(3);\n    println!(\"{} {} {}\", a::f(), a::h(&k), b::w(&k));\n}\n");
    let b = "pub fn w<T: Clone>(t: &T) -> T {\n    let u = t.clone();\n    u\n}\npub fn z() -> u64 {\n    let v = \"7\".parse().unwrap();\n    let n: u64 = v;\n    n\n}\npub fn y() -> u64 {\n    let q = z() + 0; let p = q.into(); let r: u128 = p; r as u64\n}\n";
    put("src/b.rs", b);
    let a = "pub fn f() -> u64 {\n    let s = \"7\";\n    let v = s.parse().unwrap();\n    let n: u64 = v;\n    n\n}\npub fn h<T: Clone>(t: &T) -> T {\n    t.clone()\n}\npub fn z() -> u32 {\n    1\n}\n";
    put("src/a.rs", a);
    put("util/Cargo.toml", "[package]\nname = \"util\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
    put("util/src/lib.rs", "pub fn g(x: u16) -> u16 {\n    x + 1\n}\n");
    put("Cargo.lock", "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\n \"util\",\n]\n\n[[package]]\nname = \"util\"\nversion = \"0.1.0\"\n");
    let mut srv = Server::new();
    let root = format!("file://{}", dir.display());
    srv.handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"rootUri": root}}).to_string());
    let uri = |p: &str| format!("file://{}", dir.join(p).display());
    let mut id = 10;
    let mut ask = |srv: &mut Server, p: &str, text: &str, method: &str, line_has: &str, tok: &str| -> String {
        let (li, l) = text.lines().enumerate().find(|(_, l)| l.contains(line_has)).unwrap();
        let ch = l.find(line_has).unwrap() + line_has.find(tok).unwrap();
        id += 1;
        let r = srv.handle(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": {"textDocument": {"uri": uri(p)}, "position": {"line": li, "character": ch}}}).to_string());
        let r: Value = serde_json::from_str(&r[0]).unwrap();
        if method == "textDocument/hover" { r["result"]["contents"]["value"].as_str().unwrap_or("").to_string() } else { r["result"].as_str().unwrap_or("").to_string() }
    };
    let main = std::fs::read_to_string(dir.join("src/main.rs")).unwrap();
    srv.handle(&json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {"textDocument": {"uri": uri("src/main.rs"), "languageId": "rust", "version": 1, "text": main}}}).to_string());
    srv.handle(&json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {"textDocument": {"uri": uri("src/a.rs"), "languageId": "rust", "version": 1, "text": a}}}).to_string());
    // (a module's: v's type from its use, the guess cannot tell it; a generic fn's in its parameter's name)
    assert!(ask(&mut srv, "src/a.rs", a, "textDocument/hover", "let n: u64 = v", "v").contains("v: u64"));
    assert_eq!(ask(&mut srv, "src/a.rs", a, "zustc/typeAt", "    t.clone()", "clone"), "T");
    // (the crate root's: a dependency's fn's result)
    assert_eq!(ask(&mut srv, "src/main.rs", &main, "zustc/typeAt", "a::h(&k)", "k"), "u16");
    // (a change, lines put above: the table of the new text)
    let a2 = format!("// a comment\n\n{a}");
    srv.handle(&json!({"jsonrpc": "2.0", "method": "textDocument/didChange", "params": {"textDocument": {"uri": uri("src/a.rs"), "version": 2}, "contentChanges": [{"text": a2}]}}).to_string());
    assert!(ask(&mut srv, "src/a.rs", &a2, "textDocument/hover", "let n: u64 = v", "v").contains("v: u64"));
    assert_eq!(ask(&mut srv, "src/a.rs", &a2, "zustc/typeAt", "    t.clone()", "clone"), "T");
    // (a file opened later: its generic fn's types in its parameter's name too (they are made for the open
    // documents' fns only))
    srv.handle(&json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {"textDocument": {"uri": uri("src/b.rs"), "languageId": "rust", "version": 1, "text": b}}}).to_string());
    assert_eq!(ask(&mut srv, "src/b.rs", b, "zustc/typeAt", "t.clone()", "clone"), "T");
    assert!(ask(&mut srv, "src/b.rs", b, "textDocument/hover", "    u", "u").contains("u: T"));
    assert!(ask(&mut srv, "src/b.rs", b, "textDocument/hover", "let n: u64 = v", "v").contains("v: u64"));
    // (on a line where the combined source's columns are not the file's (`z`, named in two modules, renamed): at the
    // file's column)
    assert_eq!(ask(&mut srv, "src/b.rs", b, "zustc/typeAt", "p = q.into", "q"), "u64");
    assert_eq!(ask(&mut srv, "src/b.rs", b, "zustc/typeAt", "r as u64", "r"), "u128");
    // (a check's table from an earlier opening of the uri, at the same version: not this text's)
    let bp = dir.join("src/b.rs").canonicalize().unwrap();
    let (li, l) = b.lines().enumerate().find(|(_, l)| l.contains("let n: u64 = v")).unwrap();
    let at = li as u32 + 1;
    let fake: zust_analyzer::ws::Types = vec![zust_analyzer::ws::TypeSeg { root: "z".into(), start: at, end: at, reach: at, off: 0, col0: 0, ents: std::sync::Arc::new(vec![(at, l.rfind('v').unwrap() as u32, "bool".into())]) }];
    let old = zust_analyzer::Ev::Checked {
        close_generation: 0, versions: vec![(bp.clone(), json!(1), 0)], not_owned: vec![],
        shown: Some((vec![], [(bp, Some(fake))].into_iter().collect())), accepted: std::sync::mpsc::channel().0,
    };
    srv.on_event(old);
    assert!(ask(&mut srv, "src/b.rs", b, "textDocument/hover", "let n: u64 = v", "v").contains("v: u64"));
    // (`mod b;` taken out of the crate: b.rs's table is not its crate's any more)
    let main2 = main.replace("mod b;\n", "").replace(", b::w(&k)", "").replace("{} {} {}", "{} {}");
    srv.handle(&json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {"textDocument": {"uri": uri("src/main.rs"), "languageId": "rust", "version": 1, "text": main}}}).to_string());
    srv.handle(&json!({"jsonrpc": "2.0", "method": "textDocument/didChange", "params": {"textDocument": {"uri": uri("src/main.rs"), "version": 2}, "contentChanges": [{"text": main2}]}}).to_string());
    assert!(!ask(&mut srv, "src/b.rs", b, "textDocument/hover", "let n: u64 = v", "v").contains("v: u64"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bulk_ranges_preserve_utf16_and_json_strings() {
    let mut server = zust_analyzer::Server::new();
    let id = "request \"α\"\\1";
    let uri = "file:///a%20b.rs";
    let source = "fn main() { let _ = \"𝄞\"; let name = 42; let _ = name; }\n";
    server.handle(&json!({"jsonrpc": "2.0", "method": "textDocument/didOpen",
        "params": {"textDocument": {"uri": uri, "languageId": "rust", "version": 1, "text": source}}}).to_string());
    let mut ask = |method: &str| {
        let ch = source[..source.rfind("name").unwrap()].encode_utf16().count();
        let input = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": {
            "textDocument": {"uri": uri}, "position": {"line": 0, "character": ch},
            "context": {"includeDeclaration": true}, "newName": "renamed"
        }});
        let raw = server.handle(&input.to_string());
        let mut result: Value = serde_json::from_str(&raw[0]).unwrap();
        assert_eq!(result["id"], id);
        assert_eq!(result["jsonrpc"], "2.0");
        result["result"].take()
    };
    let spans: Vec<_> = source.match_indices("name").map(|(i, _)| {
        let start = source[..i].encode_utf16().count();
        json!({"start": {"line": 0, "character": start}, "end": {"line": 0, "character": start+4}})
    }).collect();
    assert_eq!(ask("textDocument/definition"), json!({"uri": uri, "range": spans[0]}));
    let refs = ask("textDocument/references");
    let hl = ask("textDocument/documentHighlight");
    let edits = ask("textDocument/rename");
    for (result, key, value) in [(&refs, "uri", json!(uri)), (&hl, "kind", json!(1)), (&edits["changes"][uri], "newText", json!("renamed"))] {
        let items = result.as_array().unwrap();
        assert_eq!(items.len(), 2);
        for span in &spans {
            assert!(items.iter().any(|item| item[key] == value && &item["range"] == span), "{result}");
        }
    }
}
