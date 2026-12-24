//! `zsc content-mapper`: gives TypeScript (7.1 and later) the types of `.zsc` files, so a `.ts` file imports `./lib.zsc`
//! without a build first. TypeScript runs it as the package in content-mapper/ says, and asks over stdin / stdout
//! (JSON-RPC, framed as LSP is; the protocol: `schemas/contentmapper.schema.json` in the `typescript` package).
//!
//! The answer for a file is the `.d.ts` the compiler would write, with:
//! - the numeric brands in it, as `--inline-runtime` does: no other file has to exist;
//! - the types of other `.zsc` files imported from those files, not from their JS;
//! - where each name is declared in the `.zsc` file, so go to definition and find references reach it. A rename from
//!   TS does not: it would change the declaration and not its uses in zustscript;
//! - zsc's errors. The types that can be told are given with them, or each use in TS would be an error too.
//!
//! TypeScript asks again when the file's own text changes, not when a file it imports does, and imports are read from the
//! disk: errors and inferred effects may be of an older import until TypeScript restarts. `zsc lsp` has no such limit.

use crate::analysis::{self, Diag, Sources, Target};
use crate::ast;
use crate::lsp::{Lines, read_message, send};
use crate::parse::Parser;
use crate::{emit, js, tsimport};
use serde_json::{Value, json};
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

/// How a name maps to its declaration (`SpanMapKind`): as the same thing's name (Alias), also when it is written alike.
/// A Verbatim one would be renamed from TS
const ALIAS: u32 = 2;

pub fn main() -> i32 {
    // (a deep source needs the stack)
    let t = std::thread::Builder::new().stack_size(analysis::STACK).spawn(serve);
    match t.map(|t| t.join()) {
        Ok(Ok(code)) => code,
        Ok(Err(_)) => 101,
        Err(e) => {
            eprintln!("zsc content-mapper: {e}");
            1
        }
    }
}

fn serve() -> i32 {
    let (mut r, mut w) = (io::stdin().lock(), io::stdout().lock());
    let mut utf8 = false;
    loop {
        let body = match read_message(&mut r) {
            Ok(Some(b)) => b,
            Ok(None) => return 0,
            Err(e) => {
                eprintln!("zsc content-mapper: {e}");
                return 1;
            }
        };
        let m: Value = serde_json::from_slice(&body).unwrap_or_default();
        // (a notification, or an answer to nothing)
        let Some(id) = m.get("id").filter(|_| m["method"].is_string()) else { continue };
        let p = &m["params"];
        let result = match m["method"].as_str().unwrap_or("") {
            "initialize" => {
                utf8 = p["positionEncodings"].as_array().is_some_and(|a| a.iter().any(|e| e == "utf-8"));
                Ok(json!({"positionEncoding": if utf8 { "utf-8" } else { "utf-16" }, "diagnosticSource": "zsc"}))
            }
            "openProject" => Ok(json!({})),
            "closeProject" => Ok(Value::Null),
            "transform" => match (p["fileName"].as_str(), p["content"].as_str()) {
                (Some(f), Some(text)) => Ok(transform(Path::new(f), text, utf8)),
                _ => Err((-32602, "transform needs `fileName` and `content`")),
            },
            _ => Err((-32601, "no such method")),
        };
        let answer = match result {
            Ok(v) => json!({"jsonrpc": "2.0", "id": id, "result": v}),
            Err((code, m)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": m}}),
        };
        if !send(&mut w, vec![answer]) {
            return 0;
        }
    }
}

struct Types {
    text: String,
    names: Vec<js::Mapped>,
    errors: Vec<Diag>,
}

fn transform(path: &Path, text: &str, utf8: bool) -> Value {
    // (the message of a panic is on stderr)
    let t = catch_unwind(AssertUnwindSafe(|| types(path, text))).unwrap_or_else(|_| Types {
        text: "export {};\n".into(),
        names: vec![],
        errors: vec![(ast::Pos { line: 1, col: 0 }, "zsc failed on this file (a bug in zsc)".into())],
    });
    let lines = Lines::new(text);
    let (from, to) = (|at| offset(text, at, utf8), |at| offset(&t.text, at, utf8));
    let span = |p| {
        let (at, len) = lines.token(p);
        (from(at), from(at + len) - from(at))
    };
    let mapping = |&(at, len, pos): &js::Mapped| {
        let (start, n) = span(pos);
        json!([to(at), to(at + len) - to(at), start, n, ALIAS])
    };
    let diagnostic = |(pos, m): &Diag| {
        let (start, n) = span(*pos);
        json!({"messageText": m, "start": start, "length": n, "code": 1})
    };
    let mappings: Vec<Value> = t.names.iter().map(mapping).collect();
    let diagnostics: Vec<Value> = t.errors.iter().map(diagnostic).collect();
    json!({"text": t.text, "extension": ".ts", "mappings": mappings, "diagnostics": diagnostics})
}

/// What the module exports to TS, and its errors
fn types(path: &Path, text: &str) -> Types {
    let a = analysis::analyze(text, path, &Sources::default(), Target::default());
    let ok = a.ok();
    let mut errors = a.errors;
    errors.extend(a.imports.iter().map(|(import, e)| (if e.file.is_some() { *import } else { e.pos }, e.at_import())));
    let (mut items, mut info) = (a.items, a.info);
    if ok {
        ast::desugar_methods(&mut items, &mut info);
        errors.extend(crate::target::native_errors(a.linked.as_ref()));
        crate::target::select(&mut items, &info, &[], false, None);
        let opts = emit::Options { jsx_runtime: "react/jsx-runtime", shared_runtime: false, all_js: false, no_simd: false, marks: false };
        if let Err(e) = emit::module(&items, &info, &opts) {
            errors.extend(e);
        }
    }
    let mut parser = Parser::new(text);
    parser.file_recovering();
    let dir = path.parent().unwrap_or(Path::new("."));
    let spec = |ts: &Path| {
        let s = tsimport::specifier(dir, ts);
        // (another zustscript module: it has a relative path, a TS file an absolute one)
        if ts.is_absolute() { s } else { s.strip_suffix(".js").map_or(s.clone(), |s| format!("{s}.zsc")) }
    };
    let (text, _, names) = js::dts_mapped(&items, &info, false, &spec, &parser.names.item);
    // (a file that exports nothing is a module too)
    Types { text: text + "export {};\n", names, errors: analysis::sorted(errors) }
}

/// A byte offset as the host counts
fn offset(text: &str, at: usize, utf8: bool) -> usize {
    if utf8 { at } else { text[..at].encode_utf16().count() }
}
