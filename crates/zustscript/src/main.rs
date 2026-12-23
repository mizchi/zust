//! zsc: the zustscript prototype's compiler.
//!
//!   zsc <input.zsc> [-o out-dir] [--zustc PATH] [--jsx-runtime MODULE] [--wasm-O] [--all-js | --emit-rust] [--no-simd] [--entry NAME].. [--inline-runtime] [--check-externs]
//!
//!   zsc lsp [--zustc PATH]    (a language server on stdin / stdout: src/lsp.rs)
//!
//!   zsc content-mapper        (gives TypeScript 7.1 the types of `.zsc` files: src/mapper.rs)
//!
//! (`--no-simd` compiles `@simd fn`s through zustc like `@wasm` ones (no vectors).
//! `--emit-rust` writes a Rust module instead of a JS/Wasm package.
//! `--all-js` runs SIMD kernels as JS and rejects Rust-only `@wasm fn`s.
//! `--entry NAME` (any number of them) builds these exports and what they reach, and exports nothing else.
//! `--wasm-O` passes -O to zustc: faster code, but zustc's inlining makes the module larger, so the default is
//! without it)
//!
//! Writes `<name>.js` (ES module: the JS layer, then the glue of the wasm layer), `<name>.d.ts`, and, when the file
//! has `wasm fn`s, `<name>.wasm.rs` (the Rust handed to zustc) and `<name>.wasm`.
//! The helpers and the brand constructors go to `zsc-runtime.js` / `.d.ts` in the same directory, which the modules
//! import (`--inline-runtime` writes them into the module instead).
//!
//! zustc is used only as an external command: this prototype adds nothing to zust's crates.

mod analysis;
mod ast;
mod check;
mod emit;
mod js;
mod lower;
mod lsp;
mod mapper;
mod own;
mod simd;
mod complete;
mod symbols;
mod target;
mod tsimport;
mod zscimport;
mod parse;
mod rustcheck;
mod wasm;

use std::path::PathBuf;
use std::process::Command;

fn main() {
    if std::env::args().nth(1).as_deref() == Some("lsp") {
        let mut zustc = std::env::var("ZUSTC").ok().map(PathBuf::from);
        let mut it = std::env::args().skip(2);
        while let Some(a) = it.next() {
            match a.as_str() {
                "--zustc" => zustc = Some(it.next().unwrap_or_else(|| die("--zustc needs a path")).into()),
                // (what several editors add)
                "--stdio" => {}
                _ => die("usage: zsc lsp [--zustc PATH]"),
            }
        }
        std::process::exit(lsp::main(zustc.unwrap_or_else(default_zustc)));
    }
    if std::env::args().nth(1).as_deref() == Some("content-mapper") {
        if std::env::args().len() > 2 {
            die("usage: zsc content-mapper");
        }
        std::process::exit(mapper::main());
    }
    // (the passes are recursive: a deep source needs more stack than the main thread has)
    let run = std::thread::Builder::new().stack_size(analysis::STACK).spawn(compile).unwrap_or_else(|e| die(&format!("starting the compiler's thread: {e}")));
    if run.join().is_err() {
        std::process::exit(101);
    }
}

fn compile() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut input = None;
    let mut out_dir = PathBuf::from(".");
    let mut zustc = std::env::var("ZUSTC").ok().map(PathBuf::from);
    let mut jsx_runtime = "react/jsx-runtime".to_string();
    let mut wasm_opt = false;
    let mut all_js = false;
    let mut emit_rust = false;
    let mut no_simd = false;
    let mut inline_runtime = false;
    let mut check_externs = false;
    let mut entries: Vec<String> = vec![];
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" => out_dir = PathBuf::from(it.next().expect("-o needs a directory")),
            "--zustc" => zustc = Some(PathBuf::from(it.next().expect("--zustc needs a path"))),
            "--jsx-runtime" => jsx_runtime = it.next().expect("--jsx-runtime needs a module").clone(),
            "--wasm-O" => wasm_opt = true,
            "--emit-rust" => emit_rust = true,
            "--all-js" => all_js = true,
            "--no-simd" => no_simd = true,
            "--inline-runtime" => inline_runtime = true,
            "--entry" => entries.push(it.next().unwrap_or_else(|| die("--entry needs the name of an exported function")).clone()),
            "--check-externs" => check_externs = true,
            _ if input.is_none() => input = Some(PathBuf::from(a)),
            _ => usage(),
        }
    }
    let Some(input) = input else { usage() };
    if emit_rust && (all_js || check_externs) {
        die("--emit-rust cannot be combined with --all-js or --check-externs");
    }
    let src = std::fs::read_to_string(&input).unwrap_or_else(|e| die(&format!("{}: {e}", input.display())));
    let file = input.display().to_string();
    let stem = input.file_stem().unwrap().to_string_lossy().to_string();
    if !emit_rust && stem == js::RUNTIME && !inline_runtime {
        die(&format!("{}: `{stem}` is the name of the shared runtime the modules import: rename the file, or use --inline-runtime", input.display()));
    }

    // (the shared runtime and a module named like it must not overwrite each other in one directory)
    let rt_path = out_dir.join(format!("{}.js", js::RUNTIME));
    if !emit_rust && let Ok(existing) = std::fs::read_to_string(&rt_path) {
        let is_runtime = existing.starts_with(js::RUNTIME_HEADER);
        if inline_runtime && stem == js::RUNTIME && is_runtime {
            die(&format!("{}: holds the shared runtime other modules import: compile `{stem}` with --inline-runtime into another directory", rt_path.display()));
        }
        if !inline_runtime && !is_runtime {
            die(&format!("{}: is a module, not the shared runtime: compile into another directory, or use --inline-runtime", rt_path.display()));
        }
    }

    let t0 = std::time::Instant::now();
    let target = analysis::Target { rust: emit_rust, js_only: all_js, entries: &entries, index: false };
    let a = analysis::analyze(&src, &input, &analysis::Sources::default(), target);
    if !a.ok() {
        if !a.errors.is_empty() {
            report(&file, &src, &a.errors);
        }
        for (_, e) in &a.imports {
            match &e.file {
                Some((f, s)) => report(f, s, &[(e.pos, e.msg.clone())]),
                None => report(&file, &src, &[(e.pos, e.msg.clone())]),
            }
        }
        std::process::exit(1);
    }
    report_warnings(&file, &src, &a.warnings);
    let (mut items, mut info) = (a.items, a.info);
    // (a method call is a call of its `impl`'s function from here on)
    ast::desugar_methods(&mut items, &mut info);
    let exported = |n: &str| items.iter().any(|it| matches!(it, ast::Item::Fn { name, public: true, .. } | ast::Item::WasmFn { name, public: true, .. } if name == n));
    if let Some(n) = entries.iter().find(|n| !exported(n)) {
        die(&format!("--entry {n}: {file} exports no function `{n}`"));
    }
    let mut errors = if emit_rust || !entries.is_empty() { vec![] } else { target::native_errors(&items, &info) };
    errors.extend(target::select(&mut items, &info, &entries, emit_rust));
    if !errors.is_empty() {
        report(&file, &src, &analysis::sorted(errors));
        std::process::exit(1);
    }
    if emit_rust {
        let rust = lower::rust_module(&items, &info).unwrap_or_else(|mut errors| {
            errors.sort_by_key(|(pos, _)| (pos.line, pos.col));
            errors.dedup();
            report(&file, &src, &errors);
            std::process::exit(1)
        });
        std::fs::create_dir_all(&out_dir).unwrap_or_else(|e| die(&format!("{}: {e}", out_dir.display())));
        let path = out_dir.join(format!("{stem}.rs"));
        if let Ok(existing) = path.canonicalize() && Some(existing) == input.canonicalize().ok() {
            die("the Rust output would overwrite the input; choose another directory with -o");
        }
        publish_atomic(&path, rust);
        eprintln!("zsc: {file} → {}", path.display());
        return;
    }
    let opts = emit::Options { jsx_runtime: &jsx_runtime, shared_runtime: !inline_runtime, all_js, no_simd };
    let emit::Output { js: j, body, simd, lowered, raw } = emit::module(&items, &info, &opts).unwrap_or_else(|errors| {
        report(&file, &src, &errors);
        std::process::exit(1)
    });
    let header = j.header();
    std::fs::create_dir_all(&out_dir).unwrap_or_else(|e| die(&format!("{}: {e}", out_dir.display())));
    let (dts, brands) = js::dts(&items, &info, !inline_runtime, &|ts| tsimport::specifier(&out_dir, ts));
    let wasm_name = format!("{stem}.wasm");
    let w = wasm::generate(&items, lowered, &raw, &wasm_name);
    let t_front = t0.elapsed();

    std::fs::create_dir_all(&out_dir).unwrap_or_else(|e| die(&format!("{}: {e}", out_dir.display())));
    let mut out = format!("// generated by zsc from {}\n", input.file_name().unwrap().to_string_lossy());
    out.push_str(&header);
    out.push_str(&body);
    let mut t_wasm = None;
    if let Some(w) = &w {
        out.push_str(&w.glue);
        let rs_path = out_dir.join(format!("{stem}.wasm.rs"));
        std::fs::write(&rs_path, &w.rust).unwrap();
        let zustc = zustc.unwrap_or_else(default_zustc);
        let t1 = std::time::Instant::now();
        let mut cmd = Command::new(&zustc);
        cmd.arg("--target=wasm32-unknown-unknown");
        if wasm_opt {
            cmd.arg("-O");
        }
        let st = cmd
            .arg(&rs_path)
            .arg("-o")
            .arg(out_dir.join(&wasm_name))
            .status()
            .unwrap_or_else(|e| die(&format!("running {}: {e} (set --zustc or ZUSTC)", zustc.display())));
        if !st.success() {
            die(&format!("zustc failed on {} (the wasm layer)", rs_path.display()));
        }
        t_wasm = Some(t1.elapsed());
        let _ = &w.names;
    }
    if let Some(s) = &simd {
        out.push_str(&s.glue);
        std::fs::write(out_dir.join(format!("{stem}.simd.wasm")), &s.wasm).unwrap();
    }
    if inline_runtime {
        out.push_str(&js::brand_runtime(&brands));
    } else {
        out.push_str(&js::brand_reexport(&brands));
        publish_atomic(&out_dir.join(format!("{}.js", js::RUNTIME)), js::runtime_js());
        publish_atomic(&out_dir.join(format!("{}.d.ts", js::RUNTIME)), js::runtime_dts());
    }
    std::fs::write(out_dir.join(format!("{stem}.js")), out).unwrap();
    std::fs::write(out_dir.join(format!("{stem}.d.ts")), dts).unwrap();
    eprint!("zsc: {} → {}/{stem}.js, .d.ts (front {:.1} ms", file, out_dir.display(), t_front.as_secs_f64() * 1e3);
    if let Some(t) = t_wasm {
        let size = std::fs::metadata(out_dir.join(&wasm_name)).map(|m| m.len()).unwrap_or(0);
        eprint!("; wasm layer via zustc {:.1} ms, {size} bytes", t.as_secs_f64() * 1e3);
    }
    eprintln!(")");
    if check_externs {
        check_externs_with_tsrs(&items, &info, &stem, &out_dir, &file, &src);
    }
}

/// `--check-externs`: writes `<stem>.externs.ts` (each extern's TS declaration assigned to its zustscript type) and
/// type-checks it with tsrs (the `TSRS` variable, or `tsrs` on PATH; TypeScript's checker, in Rust). An error is
/// reported at the extern it belongs to.
fn check_externs_with_tsrs(items: &[ast::Item], info: &check::Info, stem: &str, out_dir: &std::path::Path, file: &str, src: &str) {
    let Some((ts, lines)) = js::extern_check(items, info) else { return };
    let name = format!("{stem}.externs.ts");
    std::fs::write(out_dir.join(&name), ts).unwrap();
    let tsrs = std::env::var("TSRS").unwrap_or_else(|_| "tsrs".into());
    let o = Command::new(&tsrs)
        .current_dir(out_dir)
        .args(["--noEmit", "--strict", "--skipLibCheck", "--target", "es2022", "--module", "esnext", "--moduleResolution", "bundler", &name])
        .output()
        .unwrap_or_else(|e| die(&format!("--check-externs needs tsrs (`npm i tsrs`, or set TSRS): {tsrs}: {e}")));
    if o.status.success() {
        eprintln!("zsc: externs match their TS declarations ({} checked with tsrs)", lines.len());
        return;
    }
    // `<file>(line,col): error TSxxxx: message` (continuation lines are indented)
    let text = String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr);
    let mut errs: Vec<(ast::Pos, String)> = vec![];
    let mut other = vec![];
    for l in text.lines() {
        let line = l.strip_prefix(&name).and_then(|r| r.strip_prefix('(')).and_then(|r| r.split(',').next()).and_then(|n| n.parse::<usize>().ok());
        match line.and_then(|n| lines.iter().find(|x| x.0 == n)) {
            Some((_, ext, pos)) => {
                let msg = l.split_once("): ").map(|x| x.1).unwrap_or(l);
                errs.push((*pos, format!("the TS declaration of `{ext}` does not fit this signature: {msg}")));
            }
            None if l.starts_with(' ') && !errs.is_empty() => {
                let e = errs.last_mut().unwrap();
                e.1.push('\n');
                e.1.push_str(l.trim_end());
            }
            None if !l.trim().is_empty() => other.push(l.to_string()),
            None => {}
        }
    }
    if errs.is_empty() {
        die(&format!("tsrs failed on {}:\n{}", out_dir.join(&name).display(), other.join("\n")));
    }
    report(file, src, &errs);
    std::process::exit(1);
}

/// zustc next to this binary's checkout: crates/zustscript/target/<profile>/zsc → <zust>/target/release/zustc
fn default_zustc() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        for anc in exe.ancestors() {
            let c = anc.join("target/release/zustc");
            if c.is_file() && anc.join("crates/wasm").is_dir() {
                return c;
            }
        }
    }
    PathBuf::from("zustc")
}

fn report(file: &str, src: &str, errs: &[(ast::Pos, String)]) {
    let lines: Vec<&str> = src.lines().collect();
    for (pos, m) in errs {
        eprintln!("error: {m}\n  --> {file}:{}:{}", pos.line, pos.col + 1);
        if let Some(l) = lines.get(pos.line.saturating_sub(1) as usize) {
            eprintln!("   | {l}\n   | {}^", " ".repeat(pos.col as usize));
        }
    }
    eprintln!("{} error(s)", errs.len());
}

fn report_warnings(file: &str, src: &str, ws: &[(ast::Pos, String)]) {
    let lines: Vec<&str> = src.lines().collect();
    for (pos, m) in ws {
        eprintln!("warning: {m}\n  --> {file}:{}:{}", pos.line, pos.col + 1);
        if let Some(l) = lines.get(pos.line.saturating_sub(1) as usize) {
            eprintln!("   | {l}\n   | {}^", " ".repeat(pos.col as usize));
        }
    }
}

fn usage() -> ! {
    die("usage: zsc <input.zsc> [-o out-dir] [--zustc PATH] [--jsx-runtime MODULE] [--wasm-O] [--all-js | --emit-rust] [--no-simd] [--entry NAME].. [--inline-runtime] [--check-externs]\n       zsc lsp [--zustc PATH]\n       zsc content-mapper")
}

fn die(m: &str) -> ! {
    eprintln!("zsc: {m}");
    std::process::exit(2)
}

/// Writes a file shared by the builds of one directory: a temporary file renamed over the target, so a concurrent or
/// interrupted build never sees it empty.
fn publish_atomic(path: &std::path::Path, contents: impl AsRef<[u8]>) {
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, contents).unwrap_or_else(|e| die(&format!("{}: {e}", tmp.display())));
    std::fs::rename(&tmp, path).unwrap_or_else(|e| die(&format!("{}: {e}", path.display())));
}
