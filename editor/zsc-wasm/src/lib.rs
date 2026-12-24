//! zsc for the browser: the front end of crates/zustscript (its modules, included as they are), with every
//! `@simd` fn kept in the JS output (`--all-js`: zustc does not run here) and the runtime written into
//! the module (`--inline-runtime`).
//!
//! The ABI is raw: `zsc_alloc(n)` gives a buffer for the UTF-8 source, `zsc_compile(ptr, n)` compiles it and
//! returns the length of a JSON result `{ok, js, dts, diagnostics: [{severity, line, col, message}]}` that
//! `zsc_result()` points at (valid until the next call).

#![allow(dead_code)]

#[path = "../../../crates/zustscript/src/analysis.rs"]
mod analysis;
#[path = "../../../crates/zustscript/src/ast.rs"]
mod ast;
#[path = "../../../crates/zustscript/src/check.rs"]
mod check;
#[path = "../../../crates/zustscript/src/js.rs"]
mod js;
#[path = "../../../crates/zustscript/src/link.rs"]
mod link;
#[path = "../../../crates/zustscript/src/lower.rs"]
#[allow(dead_code)]
mod lower;
#[path = "../../../crates/zustscript/src/own.rs"]
mod own;
#[path = "../../../crates/zustscript/src/parse.rs"]
mod parse;
#[path = "../../../crates/zustscript/src/simd.rs"]
#[allow(dead_code)]
mod simd;
#[path = "../../../crates/zustscript/src/srcmap.rs"]
#[allow(dead_code)]
mod srcmap;
#[path = "../../../crates/zustscript/src/symbols.rs"]
mod symbols;
#[path = "../../../crates/zustscript/src/target.rs"]
mod target;
#[path = "../../../crates/zustscript/src/stdlib.rs"]
mod stdlib;
#[path = "../../../crates/zustscript/src/tsimport.rs"]
mod tsimport;
#[path = "../../../crates/zustscript/src/variants.rs"]
mod variants;
#[path = "../../../crates/zustscript/src/zscimport.rs"]
mod zscimport;
#[path = "../../../crates/zustscript/src/wasm.rs"]
#[allow(dead_code)]
mod wasm;

use std::cell::RefCell;
use std::path::Path;

thread_local! {
    static RESULT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

#[unsafe(no_mangle)]
pub extern "C" fn zsc_alloc(n: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(n.max(1));
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

#[unsafe(no_mangle)]
pub extern "C" fn zsc_free(p: *mut u8, n: usize) {
    unsafe { drop(Vec::from_raw_parts(p, 0, n.max(1))) }
}

#[unsafe(no_mangle)]
pub extern "C" fn zsc_result() -> *const u8 {
    RESULT.with(|r| r.borrow().as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn zsc_compile(p: *const u8, n: usize) -> usize {
    let bytes = unsafe { std::slice::from_raw_parts(p, n) };
    let src = String::from_utf8_lossy(bytes).to_string();
    let json = match compile(&src) {
        Ok((js, dts, warns)) => format!(r#"{{"ok":true,"js":{},"dts":{},"diagnostics":{}}}"#, q(&js), q(&dts), diags("warning", &warns)),
        Err(errs) => format!(r#"{{"ok":false,"js":"","dts":"","diagnostics":{}}}"#, diags("error", &errs)),
    };
    RESULT.with(|r| {
        *r.borrow_mut() = json.into_bytes();
        r.borrow().len()
    })
}

use analysis::{Diag, sorted};

/// The pipeline of `zsc --all-js --inline-runtime` (src/main.rs), without the files
fn compile(src: &str) -> Result<(String, String, Vec<Diag>), Vec<Diag>> {
    let target = analysis::Target { rust: false, js_only: true, entries: &[], index: false };
    let a = analysis::analyze(src, Path::new("main.zsc"), &analysis::Sources::default(), target);
    if !a.ok() {
        let imports = a.imports.into_iter().map(|(_, e)| (e.pos, if e.file.is_some() { e.msg } else { format!("{} (the playground has one file: no modules or TS files to import)", e.msg) }));
        return Err(sorted(a.errors.into_iter().chain(imports).collect()));
    }
    let mut items = a.items;
    let mut warns = a.warnings;
    let mut info = a.info;
    // (a method call is a call of its `impl`'s function from here on)
    ast::desugar_methods(&mut items, &mut info);
    // `@native fn`s are checked, and left out of the JS
    let native = target::native_errors(a.linked.as_ref());
    if !native.is_empty() {
        return Err(native);
    }
    target::select(&mut items, &info, &[], false, None);
    // `wasm fn`s / `wasm { .. }` are Rust for zustc, which does not run here: calling one throws
    let mut stubs = String::new();
    for it in &items {
        if let ast::Item::WasmFn { name, public, pos, .. } = it {
            warns.push((*pos, format!("`{name}` is Rust (a `wasm fn`): zustc does not run in the browser, so calling it throws here")));
            let msg = q(&format!("`{name}` is a Rust `wasm fn`: the playground cannot compile it (zustc does not run in the browser)"));
            stubs.push_str(&format!("\n{}function {}() {{\n  throw new Error({msg});\n}}\n", if *public { "export " } else { "" }, js::ident(name)));
        }
    }
    let warns = sorted(warns);
    let mut j = js::Js::new(&info, "react/jsx-runtime");
    j.shared_runtime = false;
    let body = j.items(&items);
    if !j.errors.is_empty() {
        return Err(sorted(j.errors.clone()));
    }
    let header = j.header();
    let (dts, brands) = js::dts(&items, &info, false, &|ts| tsimport::specifier(Path::new("."), ts));
    let mut out = String::from("// generated by zsc (playground)\n");
    out.push_str(&header);
    out.push_str(&body);
    out.push_str(&stubs);
    out.push_str(&js::brand_runtime(&brands));
    Ok((out, dts, warns))
}

fn q(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn diags(sev: &str, ds: &[Diag]) -> String {
    let v: Vec<String> = ds
        .iter()
        .map(|(p, m)| format!(r#"{{"severity":"{sev}","line":{},"col":{},"message":{}}}"#, p.line, p.col, q(m)))
        .collect();
    format!("[{}]", v.join(","))
}
