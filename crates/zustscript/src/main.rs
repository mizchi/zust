//! zsc: the zustscript prototype's compiler.
//!
//!   zsc <input.zsc> [-o out-dir] [--zustc PATH] [--jsx-runtime MODULE] [--wasm-O] [--all-js | --emit-rust] [--no-simd] [--entry NAME].. [--inline-runtime] [--check-externs] [--source-map]
//!
//!   zsc <src-dir> -o <out-dir> [the same options]    (every .zsc file of the directory, to the same places: src/tree.rs)
//!
//!   zsc <input.zsc> --target native [--entry main] [-o app] [-O] [--zustc PATH]    (an executable)
//!
//!   zsc lsp [--zustc PATH]    (a language server on stdin / stdout: src/lsp.rs)
//!
//!   zsc content-mapper        (gives TypeScript 7.1 the types of `.zsc` files: src/mapper.rs)
//!
//! (`--no-simd` compiles `@simd fn`s through zustc like `@wasm` ones (no vectors).
//! `--emit-rust` writes a Rust module instead of a JS/Wasm package.
//! `--all-js` runs SIMD kernels as JS and rejects Rust-only `@wasm fn`s.
//! `--entry NAME` (any number of them) builds these exports and what they reach, and exports nothing else.
//! `--deps` prints the other files that were read, one in a line (also when there are errors).
//! `--target native` compiles the entry (`main` if none is named) and what it reaches to an executable, through the
//! Rust it writes next to it (`<app>.native.rs`). `-O` has zustc optimize it.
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
mod link;
mod lower;
mod lsp;
mod mapper;
mod own;
mod simd;
mod srcmap;
mod complete;
mod stdlib;
mod symbols;
mod target;
mod tree;
mod tsimport;
mod zscimport;
mod parse;
mod variants;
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
    let mut out: Option<PathBuf> = None;
    let mut zustc = std::env::var("ZUSTC").ok().map(PathBuf::from);
    let mut jsx_runtime = "react/jsx-runtime".to_string();
    let mut wasm_opt = false;
    let mut all_js = false;
    let mut emit_rust = false;
    let mut no_simd = false;
    let mut inline_runtime = false;
    let mut source_map = false;
    let mut check_externs = false;
    let mut no_native_exports = false;
    let mut entries: Vec<String> = vec![];
    let mut root: Option<PathBuf> = None;
    let mut deps = false;
    let (mut native, mut opt) = (false, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" => out = Some(PathBuf::from(it.next().unwrap_or_else(|| die("-o needs a path")))),
            "--target" => match it.next().map(|s| s.as_str()) {
                Some("native") => native = true,
                _ => die("--target takes `native` (a JavaScript package is the default, --all-js one without wasm, --emit-rust a Rust module)"),
            },
            // (given by a directory's build to itself: tree.rs)
            tree::FLAG => root = Some(PathBuf::from(it.next().unwrap_or_else(|| usage()))),
            "-O" => opt = true,
            "--zustc" => zustc = Some(PathBuf::from(it.next().expect("--zustc needs a path"))),
            "--jsx-runtime" => jsx_runtime = it.next().expect("--jsx-runtime needs a module").clone(),
            "--wasm-O" => wasm_opt = true,
            "--emit-rust" => emit_rust = true,
            // (a loader takes what the module gives JavaScript, as an editor does)
            "--no-native-exports" => no_native_exports = true,
            // (for what compiles again when a file changes)
            "--deps" => deps = true,
            "--all-js" => all_js = true,
            "--no-simd" => no_simd = true,
            "--inline-runtime" => inline_runtime = true,
            "--source-map" => source_map = true,
            "--entry" => entries.push(it.next().unwrap_or_else(|| die("--entry needs the name of an exported function")).clone()),
            "--check-externs" => check_externs = true,
            _ if input.is_none() => input = Some(PathBuf::from(a)),
            _ => usage(),
        }
    }
    let Some(input) = input else { usage() };
    if emit_rust && (all_js || check_externs || no_native_exports || source_map) {
        die("--emit-rust cannot be combined with --all-js, --check-externs, --source-map or --no-native-exports");
    }
    if native && (emit_rust || all_js || check_externs || wasm_opt || no_simd || inline_runtime || no_native_exports || source_map) {
        die("--target native goes with --entry, -o, -O and --zustc only");
    }
    if opt && !native {
        die("-O goes with --target native (--wasm-O is for the wasm layer)");
    }
    if native && entries.is_empty() {
        entries.push("main".into());
    }
    if input.is_dir() {
        if emit_rust || native || deps || !entries.is_empty() {
            die(&format!("{}: a directory is built to JavaScript only: --emit-rust, --target native, --deps and --entry take one file", input.display()));
        }
        let Some(out) = out else { die(&format!("{}: a directory needs -o: where its JavaScript goes", input.display())) };
        std::process::exit(tree::build(&input, &out, &args, inline_runtime));
    }
    // (an executable is made of the Rust module)
    let emit_rust = emit_rust || native;
    let out_root = out.clone().unwrap_or_else(|| PathBuf::from("."));
    let tree = root.map(|r| tree::Place::of(&r, &out_root, &input));
    let out_dir = tree.as_ref().map_or(out_root.clone(), |t| t.out_dir.clone());
    let src = std::fs::read_to_string(&input).unwrap_or_else(|e| die(&format!("{}: {e}", input.display())));
    let file = input.display().to_string();
    let stem = input.file_stem().unwrap().to_string_lossy().to_string();
    if !emit_rust && stem == js::RUNTIME && !inline_runtime {
        die(&format!("{}: `{stem}` is the name of the shared runtime the modules import: rename the file, or use --inline-runtime", input.display()));
    }

    // (the shared runtime and a module named like it must not overwrite each other in one directory)
    let rt_path = out_root.join(format!("{}.js", js::RUNTIME));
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
    let sources = analysis::Sources::default();
    let a = analysis::analyze(&src, &input, &sources, target);
    if deps {
        sources.seen.lock().unwrap().iter().for_each(|f| println!("{}", f.display()));
    }
    if !a.ok() {
        // (they may say why: `Some({ x })` holds x, not a record)
        report_warnings(&file, &src, &a.warnings);
        if !a.errors.is_empty() {
            report(&file, &src, &a.errors);
        }
        report_imports(&file, &src, &a.imports);
        std::process::exit(1);
    }
    report_warnings(&file, &src, &a.warnings);
    let (mut items, mut info, linked) = (a.items, a.info, a.linked);
    // (a method call is a call of its `impl`'s function from here on)
    ast::desugar_methods(&mut items, &mut info);
    let exported = |n: &str| items.iter().any(|it| matches!(it, ast::Item::Fn { name, public: true, .. } | ast::Item::WasmFn { name, public: true, .. } | ast::Item::NativeFn { name, public: true, .. } if name == n));
    if let Some(n) = entries.iter().find(|n| !exported(n)) {
        die(&format!("--entry {n}: {file} exports no function `{n}`{}", if native && n == "main" { " (`@native export fn main() -> () { .. }`, or name another with --entry)" } else { "" }));
    }
    if emit_rust {
        // (the modules it imports are one program with it)
        let link::Linked { mut items, info, files } = linked.expect("linked for Rust");
        let stop = |errors: Vec<(ast::Pos, String)>| -> ! {
            let (own, others) = files.split(analysis::sorted(errors));
            if !own.is_empty() {
                report(&file, &src, &own);
            }
            report_imports(&file, &src, &others);
            std::process::exit(1)
        };
        let errors = target::select(&mut items, &info, &entries, true, Some(&files));
        if !errors.is_empty() {
            stop(errors);
        }
        let rust = lower::rust_module(&items, &info, &files).unwrap_or_else(|errors| stop(errors));
        if native {
            let run = native_main(&items, &info, &entries).unwrap_or_else(|e| stop(vec![e]));
            let app = if out_dir.is_dir() { out_dir.join(&stem) } else { out_dir };
            let errors = executable(&app, rust, &run, &items, &files, &input, zustc.unwrap_or_else(default_zustc), opt);
            if !errors.is_empty() {
                stop(errors);
            }
            eprintln!("zsc: {file} → {}", app.display());
            return;
        }
        std::fs::create_dir_all(&out_dir).unwrap_or_else(|e| die(&format!("{}: {e}", out_dir.display())));
        let path = out_dir.join(format!("{stem}.rs"));
        if let Ok(existing) = path.canonicalize() && Some(existing) == input.canonicalize().ok() {
            die("the Rust output would overwrite the input; choose another directory with -o");
        }
        publish_atomic(&path, rust.text);
        eprintln!("zsc: {file} → {}", path.display());
        return;
    }
    let mut errors = if entries.is_empty() { target::native_errors(linked.as_ref()) } else { vec![] };
    let left_out = target::select(&mut items, &info, &entries, false, None);
    if !no_native_exports {
        errors.extend(left_out);
    }
    if let Some(t) = &tree {
        errors.extend(t.outside(&items));
    }
    if !errors.is_empty() {
        report(&file, &src, &analysis::sorted(errors));
        std::process::exit(1);
    }
    let opts = emit::Options { jsx_runtime: &jsx_runtime, shared_runtime: !inline_runtime, all_js, no_simd, marks: source_map };
    let emit::Output { js: j, mut body, simd, lowered, raw } = emit::module(&items, &info, &opts).unwrap_or_else(|errors| {
        report(&file, &src, &errors);
        std::process::exit(1)
    });
    // (the runtime the modules share is at the root of what is written)
    let shared = |text: String| tree.as_ref().map_or(text.clone(), |t| text.replace(&format!("from \"./{}.js\"", js::RUNTIME), &format!("from \"{}{}.js\"", t.up, js::RUNTIME)));
    let header = shared(j.header());
    std::fs::create_dir_all(&out_dir).unwrap_or_else(|e| die(&format!("{}: {e}", out_dir.display())));
    let (dts, brands) = js::dts(&items, &info, !inline_runtime, &|ts| tsimport::specifier(tree.as_ref().map_or(&out_dir, |t| t.like(ts)), ts));
    let dts = shared(dts);
    let wasm_name = format!("{stem}.wasm");
    let w = wasm::generate(&items, lowered, &raw, &wasm_name);
    let t_front = t0.elapsed();

    std::fs::create_dir_all(&out_dir).unwrap_or_else(|e| die(&format!("{}: {e}", out_dir.display())));
    let mut out = format!("// generated by zsc from {}\n", input.file_name().unwrap().to_string_lossy());
    out.push_str(&header);
    let mut map = None;
    if let Some(marks) = &j.marks {
        let (text, mappings) = srcmap::split(&body, marks, &src);
        body = text;
        map = Some(";".repeat(out.matches('\n').count()) + &mappings);
    } else if source_map {
        eprintln!("zsc: {file}: no source map (the file has characters of each kind zsc marks its JS with)");
    }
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
        out.push_str(&shared(js::brand_reexport(&brands)));
        // (a directory's build wrote it)
        if tree.is_none() {
            write_runtime(&out_dir);
        }
    }
    let map_path = out_dir.join(format!("{stem}.js.map"));
    if let Some(mappings) = map {
        let real = |p: &std::path::Path| p.canonicalize().unwrap_or_else(|e| die(&format!("{}: {e}", p.display())));
        let source = zscimport::relative(&real(&out_dir), &real(&input));
        let source = srcmap::url(source.strip_prefix("./").unwrap_or(&source));
        let map = serde_json::json!({ "version": 3, "file": format!("{stem}.js"), "sources": [source], "sourcesContent": [src], "names": [], "mappings": mappings });
        std::fs::write(map_path, map.to_string()).unwrap();
        out.push_str(&format!("//# sourceMappingURL={}.js.map\n", srcmap::url(&stem)));
    }
    std::fs::write(out_dir.join(format!("{stem}.js")), out).unwrap();
    std::fs::write(out_dir.join(format!("{stem}.d.ts")), dts).unwrap();
    if tree.is_some() {
        if check_externs {
            check_externs_with_tsrs(&items, &info, &stem, &out_dir, &file, &src);
        }
        return;
    }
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

/// The files the modules of `dir` share
fn write_runtime(dir: &std::path::Path) {
    publish_atomic(&dir.join(format!("{}.js", js::RUNTIME)), js::runtime_js());
    publish_atomic(&dir.join(format!("{}.d.ts", js::RUNTIME)), js::runtime_dts());
}

/// Rust's `main`, which runs the entry
fn native_main(items: &[ast::Item], info: &check::Info, entries: &[String]) -> Result<String, (ast::Pos, String)> {
    use check::Ty;
    let [entry] = entries else { die("--target native takes one --entry") };
    let pos = items.iter().find_map(|it| match it {
        ast::Item::Fn { name, pos, .. } | ast::Item::NativeFn { name, pos, .. } | ast::Item::WasmFn { name, pos, .. } if name == entry => Some(*pos),
        _ => None,
    });
    let pos = pos.unwrap_or_default();
    let bad = |m: &str| Err((pos, format!("`{entry}` cannot be the entry of a program: {m}")));
    let Some(sig) = info.fns.get(entry) else { return bad("its body is Rust (call it from a `@native export fn`)") };
    if !sig.args.is_empty() || !sig.generics.is_empty() {
        return bad("it takes no arguments (read them with a `native fn`: `std::env::args()`)");
    }
    let call = format!("zs_{entry}()");
    let body = match &sig.ret {
        Ty::Unit => format!("{call};"),
        Ty::I32 => format!("std::process::exit({call});"),
        Ty::Named(n, t) if n == "Result" && ast::prelude_enum(items, "Result") && t[..] == [Ty::Unit, Ty::Str] => {
            format!("if let ZsResult::Err(e) = {call} {{\n        eprintln!(\"error: {{e}}\");\n        std::process::exit(1);\n    }}")
        }
        _ => return bad("it gives `()`, `i32` (the exit code) or `Result<(), String>` (an `Err` is printed, and the exit code is 1)"),
    };
    Ok(format!("fn main() {{\n    {body}\n}}\n"))
}

/// Writes `<app>.native.rs` and has zustc make `app` of it. `run`: Rust's `main`. Gives zustc's errors, in the .zsc file
fn executable(app: &std::path::Path, rust: lower::Module, run: &str, items: &[ast::Item], files: &link::Files, input: &std::path::Path, zustc: PathBuf, opt: bool) -> Vec<(ast::Pos, String)> {
    if let Ok(existing) = app.canonicalize() && Some(existing) == input.canonicalize().ok() {
        die("the program would overwrite the input; choose another path with -o");
    }
    if let Some(dir) = app.parent() {
        std::fs::create_dir_all(dir).unwrap_or_else(|e| die(&format!("{}: {e}", dir.display())));
    }
    let mut rs = app.as_os_str().to_owned();
    rs.push(".native.rs");
    let rs = PathBuf::from(rs);
    // (zustc, as rustc, takes the crate's name from the file's otherwise: `x.native.rs` gives none)
    let rust = rust.after("// generated by zsc: a zustscript program (compiled by zustc)\n#![crate_name = \"zsc_native\"]\n\n");
    let text = rust.text + run;
    publish_atomic(&rs, &text);
    let mut cmd = Command::new(&zustc);
    if opt {
        cmd.arg("-O");
    }
    let o = cmd.arg(&rs).arg("-o").arg(app).stdout(std::process::Stdio::inherit()).output().unwrap_or_else(|e| die(&format!("running {}: {e} (set --zustc or ZUSTC)", zustc.display())));
    let said = String::from_utf8_lossy(&o.stderr);
    if o.status.success() {
        eprint!("{said}");
        return vec![];
    }
    let fns: Vec<(String, ast::Pos)> = items.iter().filter_map(|it| if let ast::Item::Fn { name, pos, .. } | ast::Item::NativeFn { name, pos, .. } = it { Some((name.clone(), *pos)) } else { None }).collect();
    // (a build stops at its first error: a check gives them all)
    let found = match rustcheck::names_files(&text) {
        false => rustcheck::run(&zustc, rustcheck::Side::Native, &text, || false, &|| ()),
        true => rustcheck::Outcome::Canceled,
    };
    let found = match found {
        rustcheck::Outcome::Checked(errors) if !errors.is_empty() => errors,
        _ => rustcheck::parse(&said),
    };
    let errors = rustcheck::place_errors(&found, &rust.pieces, &|js| rustcheck::position(&fns, js), &|p| files.local(p));
    // (one of the Rust zsc adds, or without a place, is about no line of the file)
    if errors.iter().all(|e| e.0 == ast::Pos::default()) {
        eprint!("{said}");
        die(&format!("zustc failed on {}", rs.display()));
    }
    errors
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

/// Those of the files it imports, each in its own
fn report_imports(file: &str, src: &str, errors: &[(ast::Pos, tsimport::TsError)]) {
    for (_, e) in errors {
        match &e.file {
            Some((f, s)) => report(f, s, &[(e.pos, e.msg.clone())]),
            None => report(file, src, &[(e.pos, e.msg.clone())]),
        }
    }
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
    die("usage: zsc <input.zsc> [-o out-dir] [--zustc PATH] [--jsx-runtime MODULE] [--wasm-O] [--all-js | --emit-rust] [--no-simd] [--entry NAME].. [--inline-runtime] [--check-externs] [--source-map] [--no-native-exports] [--deps]\n       zsc <src-dir> -o <out-dir> [the same options but --emit-rust, --entry and --deps]\n       zsc <input.zsc> --target native [--entry main] [-o app] [-O] [--zustc PATH]\n       zsc lsp [--zustc PATH]\n       zsc content-mapper")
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
