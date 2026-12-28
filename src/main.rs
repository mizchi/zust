//! The zustc CLI.
//!   zustc <input.rs> [-o out] [...]   build (our own frontend + Cranelift; minclif with `--backend=minclif`)
//!   zustc build <workspace> [-o dir]   build a workspace (several crates)
//!   zustc check <input.rs> [-j N]     type check only (shows all diagnostics; with many fns, splits them across N child processes)
//!   zustc check --workspace <workspace> [-o dir]   type check every crate of a workspace (no objects)

// Avoid loading libgcc_s on every short-lived invocation. Scope the native
// library to this binary, including when zustc is also used as a library.
#[cfg(all(zust_gcc_eh, not(test), not(target_feature = "crt-static")))]
#[link(name = "gcc_eh", kind = "static")]
unsafe extern "C" {}

use std::path::PathBuf;

use zustc::session::{Options, Session};

mod stamp;
mod check_cache;
mod main_stack;
#[cfg(all(target_os = "linux", target_arch = "x86_64", any(test, target_env = "musl")))]
mod small_alloc;

fn usage() -> ! {
    eprintln!(
        "usage: zustc <input.rs> [-o out] [-O] [--backend=cranelift|minclif] [--target=wasm32-unknown-unknown|aarch64-unknown-linux-gnu] [--linker=NAME] [--features=a,b] [--cfg spec] [--test] [-L dir] [--time] [-j N] [--no-cache] [--keep-obj] [--edition=2015|2018|2021|2024]\n       zustc build <workspace-file> [-o out-dir] [-O] [--backend=..] [--target=..] [-j N] [--time] [--no-cache]\n       zustc check <input.rs> [-j N] [--edition=..] [--no-cache]\n       zustc check --workspace <workspace-file> [-o dir] [-j N] [--no-cache]"
    );
    std::process::exit(2)
}

/// `--edition`'s value: one of the editions
fn edition(s: &str) -> u16 {
    match s {
        "2015" => 2015,
        "2018" => 2018,
        "2021" => 2021,
        "2024" => 2024,
        _ => usage(),
    }
}

/// `--cfg`'s value: `name`, or `name="value"`
fn cfg_arg(s: &str) -> (String, Option<String>) {
    use zustc::parse::{TokKind, tokenize};

    let invalid = |reason: &str| -> ! {
        eprintln!("error: invalid `--cfg` argument: `{s}` ({reason})");
        std::process::exit(1);
    };
    let expected = || -> ! {
        let grammar = r#"expected `key` or `key="value"`"#;
        if s.split_once('=').is_some_and(|(_, value)| !value.contains('"')) {
            invalid(&format!(r#"{grammar}, ensure escaping is appropriate for your shell, try 'key="value"' or key=\"value\""#));
        }
        invalid(grammar)
    };
    let tokens = tokenize(s).unwrap_or_else(|_| expected());
    let Some((key, rest)) = tokens.split_first() else { expected() };
    if key.kind != TokKind::Ident || key.text == "_" {
        expected();
    }
    let name = key.text.strip_prefix("r#").unwrap_or(&key.text);
    let value = match rest {
        [] => None,
        [eq, value] if eq.text == "=" => {
            match zustc::cfg::str_value(&value.text) {
                Some(value) => Some(value),
                None if value.kind == TokKind::Lit || matches!(value.text.as_str(), "true" | "false") => {
                    invalid("argument value must be a string")
                }
                None => expected(),
            }
        }
        [first, second, ..] if first.text == ":" && first.joint && second.text == ":" => {
            invalid("argument key must be an identifier")
        }
        _ => expected(),
    };
    (name.to_string(), value)
}

fn die(msg: String) -> ! {
    // (a program's type renamed against the prelude's: its own name, zust_syntax::prelude::rename_user_collisions)
    eprintln!("error: {}", msg.replace("__u_", ""));
    std::process::exit(1)
}

fn main() {
    let mut argv: Vec<String> = std::env::args().skip(1).collect();
    let mut job_flags = Vec::new();
    let mut args = argv.iter().map(String::as_str).peekable();
    let mut o = Options::default();
    let mut input = PathBuf::new();
    let mut output = PathBuf::new();
    let mut mode = "build";
    // (`check --workspace`: the input is a workspace file, as `zustc build` takes)
    let mut workspace = false;
    let mut backend_flag = None;
    let mut target = zustc::target::Target::X86_64Linux.triple();
    match args.peek().copied() {
        Some("check") => {
            mode = "check";
            args.next();
        }
        Some("build") => {
            mode = "workspace";
            args.next();
        }
        Some("lsp") => {
            eprintln!("zustc: LSP サーバは別のバイナリ zust-analyzer になった (cargo build --release -p zust-analyzer)");
            std::process::exit(2);
        }
        _ => {}
    }
    while let Some(a) = args.next() {
        match a {
            "-o" => output = args.next().unwrap_or_else(|| usage()).into(),
            "-O" => o.opt = true,
            "--time" => o.time = true,
            "--no-cache" => o.no_cache = true,
            "--keep-obj" => o.keep_obj = true,
            // `-L dir` / `-L native=dir`: where `#[link(name = "x")]` looks for libx.a
            "-L" => {
                let d = args.next().unwrap_or_else(|| usage());
                o.lib_dirs.push(d.strip_prefix("native=").or_else(|| d.strip_prefix("all=")).unwrap_or(d).into());
            }
            "-j" => {
                o.jobs = args.next().and_then(|s| s.parse().ok()).unwrap_or_else(|| usage());
                if mode == "check" {
                    job_flags.push(argv.len() - args.len() - 2);
                }
            }
            s if s.starts_with("--edition=") => o.edition = edition(&s["--edition=".len()..]),
            "--edition" => o.edition = edition(args.next().unwrap_or_else(|| usage())),
            s if s.starts_with("--backend=") => backend_flag = Some(&s["--backend=".len()..]),
            "--target" => target = args.next().unwrap_or_else(|| usage()),
            s if s.starts_with("--target=") => target = &s["--target=".len()..],
            s if s.starts_with("--linker=") => o.linker = Some(s["--linker=".len()..].into()),
            // `--cfg name` / `--cfg name="value"` (rustc's form)
            "--cfg" => o.cfgs.push(cfg_arg(args.next().unwrap_or_else(|| usage()))),
            s if s.starts_with("--cfg=") => o.cfgs.push(cfg_arg(&s["--cfg=".len()..])),
            // `--test`: the crate's `#[test]` functions, with a harness for `main` (zust_syntax::test_harness)
            "--test" => o.test = true,
            "--workspace" if mode == "check" => workspace = true,
            s if s.starts_with("--features=") => o.features.extend(s["--features=".len()..].split(',').filter(|f| !f.is_empty()).map(|f| f.to_string())),
            s if s.starts_with('-') => usage(),
            s => input = s.into(),
        }
    }
    if input.as_os_str().is_empty() {
        usage();
    }
    o.target = zustc::target::Target::by_triple(target).unwrap_or_else(|| {
        eprintln!("error: unknown target `{target}` ({})", zustc::target::Target::known());
        std::process::exit(2);
    });
    // Workspace builds track the environment in their own input log.
    // SAFETY: argument parsing has not started threads or mutated the environment.
    let vars = (mode != "workspace" && !(mode == "check" && workspace))
        .then(|| unsafe { stamp::startup_vars() });
    // Keep native lookup semantics for duplicate keys and Windows.
    let env_backend = (backend_flag.is_none() && vars.as_ref().is_none_or(|v| v.backend))
        .then(|| std::env::var("ZUSTC_BACKEND").ok()).flatten();
    let mut backend = backend_flag.or(env_backend.as_deref()).unwrap_or("cranelift");
    // (a wasm module: its own backend and writer, no linker)
    if o.target.is_wasm() {
        backend = "wasm";
        o.module_writer = Some(zustc::wasm_backend::write_module);
    }
    match backend {
        // (the wasm lowerer only with the wasm writer: `--target wasm32-unknown-unknown`, never alone)
        "wasm" if o.module_writer.is_some() => o.backend = Some(zustc::wasm_backend::compile),
        // (AArch64: Cranelift's AArch64 backend; minclif writes x86-64 alone)
        "cranelift" if o.target.is_aarch64() => o.backend = Some(zustc::clif_backend::compile_aarch64),
        "cranelift" => o.backend = Some(zustc::clif_backend::compile),
        "minclif" if o.target.is_aarch64() => {
            eprintln!("error: the minclif backend writes x86-64 only (use --backend=cranelift for {})", o.target.triple());
            std::process::exit(2);
        }
        "minclif" => o.backend = None,
        b => {
            eprintln!("error: unknown backend `{b}` (cranelift / minclif; wasm is chosen by --target wasm32-unknown-unknown)");
            std::process::exit(2);
        }
    }
    // (one call of one session, whatever the mode: what it holds at the end is left to the exit. Freed on a thread
    // beside the exit, how much of it was freed, and so the instructions a run counts, changed from run to run)
    o.exits_after = true;
    // (`zustc check --workspace ws`: each crate checked in dependency order, as `zago check` does (Session::check_workspace),
    // its errors as `error: file:line:col: message`, the file as the workspace file writes its root. A crate's errors do
    // not stop the check of the crates that use it)
    if mode == "check" && workspace {
        let crates = o.read_workspace(&input).unwrap_or_else(|e| die(e));
        let out_dir = if output.as_os_str().is_empty() { input.parent().map(|d| d.join("target")).unwrap_or("target".into()) } else { output };
        let mut s = Session::new(o);
        let checks = s.check_workspace(&crates, &out_dir, vec![]);
        s.finish();
        let checks = checks.unwrap_or_else(|e| die(e));
        let mut errors = 0;
        for c in &checks {
            for e in &c.errors {
                eprintln!("error: {}", e.replace("__u_", ""));
                errors += 1;
            }
            if let Some(dep) = &c.blocked_by {
                eprintln!("error: crate `{}` not checked: its dependency `{dep}` could not be read", c.name);
                errors += 1;
            }
        }
        std::process::exit(if errors == 0 { 0 } else { 1 });
    }
    if mode == "workspace" {
        let crates = o.read_workspace(&input).unwrap_or_else(|e| die(e));
        let out_dir = if output.as_os_str().is_empty() { input.parent().map(|d| d.join("target")).unwrap_or("target".into()) } else { output };
        // (The cache is out_dir/<name>.cache per crate)
        match Session::new(o).build_workspace(&crates, &out_dir) {
            Ok(_) => std::process::exit(0),
            Err(e) => die(e),
        }
    }
    let vars = vars.expect("standalone command");
    // rustc infers a standalone crate name from the file stem unless
    // the source supplies its own. Only read the file here on error.
    if let Some(stem) = input.file_stem().and_then(|s| s.to_str())
        && let Some(c) = stem.chars().find(|c| c.is_ascii() && !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-'))
        && let Ok(source) = std::fs::read_to_string(&input)
        && !zustc::cfg::leading_inner_attrs(&source).iter().any(|(_, a)| a.split_once('=').is_some_and(|(k, _)| k.trim() == "crate_name"))
    {
        die(format!("invalid character '{c}' in crate name: `{}`", stem.replace('-', "_")));
    }
    if mode == "check" {
        // Changing parallelism cannot invalidate a successful check.
        // Remove only parsed options, preserving e.g. a literal "-j"
        // passed as the directory following -L.
        for i in job_flags.into_iter().rev() {
            argv.drain(i..i + 2);
        }
        let slot = if o.no_cache { None } else { check_cache::slot(&argv) };
        let (cache, mut witness) = match slot {
            Some((path, stamp, key)) => {
                let witness = check_cache::Witness::start(key, &vars, &input, stamp);
                (Some(path), witness)
            }
            None => (None, None),
        };
        let source = match cache.as_deref().zip(witness.as_mut()).and_then(|(p, w)| w.probe(&input, p)) {
            Some(check_cache::Probe::Fresh) => {
                if o.time {
                    eprintln!("  fresh (unchanged check input)");
                }
                return;
            }
            Some(check_cache::Probe::Read(source)) => Some(source),
            None => None,
        };
        // (Files of `mod x;` are read too. Diagnostic lines are those of the combined source: as is for a single file)
        // Keep the CLI spelling in loader diagnostics, including module cycles.
        let root = input.to_string_lossy();
        let cfg = o.cfg_with(&o.features);
        let (src, mut map) = match source {
            Some(text) => zustc::srcmap::load_check_source(&input, &root, &cfg, text),
            None => zustc::srcmap::load_crate_keeping_externs(&input, &root, &cfg),
        }.unwrap_or_else(|e| die(e));
        // (`--test`: checked with the harness, as it is built: a crate of tests needs no `main` of its own)
        let src = if o.test {
            let cfg = o.cfg_with(&o.features);
            let expanded = if src.contains("macro_rules!") { zustc::macros::expand_cfg(&src, Some(&cfg)).ok().flatten() } else { None };
            zustc::test_harness::apply_with(&src, expanded.as_deref(), cfg.target.is_wasm()).0
        } else {
            src
        };
        let cache = cache.filter(|path| !map.volatile && path.parent().is_some_and(|dir| std::fs::create_dir_all(dir).is_ok()));
        let fingerprint = cache.as_ref().and_then(|_| check_cache::fingerprint(&argv, &vars, &src, &map));
        let mut s = Session::new(Options { no_cache: cache.is_none(), ..o });
        if let Some(path) = &cache {
            s.load_cache(path);
            if fingerprint.is_some_and(|key| s.standalone_check_hit(key)) {
                if let Some(w) = &witness {
                    w.save(&input, path);
                }
                if s.opts.time {
                    eprintln!("  fresh (unchanged check input)");
                }
                return;
            }
            if fingerprint.is_some() && s.standalone_prefix_hit(&src, |old| {
                check_cache::fingerprint(&argv, &vars, old, &map).is_some_and(|key| s.standalone_check_hit(key))
            }) {
                if let Some(w) = &witness {
                    w.save(&input, path);
                }
                if s.opts.time {
                    eprintln!("  checked independent function prefix");
                }
                return;
            }
        }
        // (a crate of one file: the `extern crate` items the configuring blanked, in their places in it (the loader
        // drops them when an expansion moved them))
        // (the root file's first malformed `cfg`, at its line in the combined source: other files' lines come before
        // it when the root's `mod x;` items are read in)
        let cfg_err = map.cfg_err.take().map(|e| match e.split_once(':').and_then(|(l, rest)| Some((l.parse::<u32>().ok()?, rest))) {
            Some((l, rest)) => format!("{}:{rest}", map.root_to_combined(l)),
            None => e,
        });
        s.cfg_err = cfg_err;
        if map.inputs.len() == 1 {
            s.externs = std::mem::take(&mut map.externs);
            // (the file as written was looked at for that: Session::cfg_checked)
            s.cfg_checked = true;
            s.root_file = Some(input.clone());
        }
        // (where the other files are: an error in a macro's body there stays at the call)
        if map.files.len() > 1 {
            s.file_segs = map.segs.clone();
        }
        let diags = match &cache {
            Some(path) if fingerprint.is_some() => s.check_standalone(&src, path),
            _ => s.check(&src),
        };
        if let Some(path) = cache.filter(|_| diags.is_empty()) {
            if let Some(key) = fingerprint {
                s.remember_standalone_check(key);
            }
            if s.finish_standalone_check(&path).is_ok() && fingerprint.is_some() && let Some(w) = &witness {
                w.save(&input, &path);
            }
        }
        let root_text = std::cell::OnceCell::new();
        for d in &diags {
            // (a line of the root file: its line there (a `#[macro_use] mod` is inlined where it is declared); one of
            // another file stays the combined source's line)
            let msg = d.msg.replace("__u_", "");
            if let (f, l) = map.locate(d.line as u32) && f == root.as_ref() {
                eprintln!("error: {}:{}:{}: {}", input.display(), l, d.col, msg);
            } else if let Some((call, file, l)) = map.include_call(d.line as u32) {
                // (in code the root's `include!` put in: at the call, where rustc's test harness puts a span of another
                // file a macro brought in, and where it is in its file)
                let col = root_text.get_or_init(|| std::fs::read_to_string(&input).unwrap_or_default())
                    .lines().nth(call as usize - 1).and_then(|text| text.find("include!")).map_or(1, |at| at + 1);
                eprintln!("error: {}:{}:{}: {} (in {}:{}:{})", input.display(), call, col, msg, file, l, d.col);
            } else {
                eprintln!("error: {}:{}:{}: {}", input.display(), d.line, d.col, msg);
            }
        }
        std::process::exit(if diags.is_empty() { 0 } else { 1 });
    }
    let output = if output.as_os_str().is_empty() { input.with_extension("") } else { output };
    let mut sp = output.as_os_str().to_owned();
    sp.push(".stamp");
    let sp = PathBuf::from(sp);
    let key = stamp::key(&argv, vars.digest);
    if !o.no_cache && !vars.disabled {
        if stamp::fresh(&sp, &key) {
            if o.time {
                eprintln!("  fresh (no stamp moved)");
            }
            return;
        }
        let _ = std::fs::remove_file(&sp);
    }
    let no_cache = o.no_cache;
    let mut s = Session::new(o);
    let mut cp = output.as_os_str().to_owned();
    cp.push(".cache");
    let cp = PathBuf::from(cp);
    let context = if vars.disabled { stamp::key(&argv, vars.build_context) } else { key.clone() };
    match s.build_path_cached(&input, "src/main.rs", &output, Some((&cp, &context))) {
        Ok((_, reused)) => {
            if !reused && let Err(e) = s.finish_standalone_build(&cp) {
                eprintln!("warning: failed to write cache: {e}");
            }
            if let Some(m) = s.last_map.as_ref().filter(|m| !m.volatile && !no_cache) {
                stamp::save(&sp, &key, &m.inputs, &m.probes, &output);
            }
            s.finish();
        }
        Err(e) => {
            // Multiple positioned errors can come from the same declaration.
            let mut lines = e.strip_prefix("src/main.rs:").unwrap_or(&e).lines();
            let mut message = format!("{}: {}", input.display(), lines.next().unwrap_or(""));
            for line in lines {
                message.push('\n');
                if let Some((pos, _)) = line.split_once(": ")
                    && let Some((l, c)) = pos.split_once(':')
                    && l.parse::<usize>().is_ok() && c.parse::<usize>().is_ok()
                {
                    message.push_str(&format!("error: {}: ", input.display()));
                }
                message.push_str(line);
            }
            die(message)
        }
    }
}
