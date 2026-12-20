//! Collect fenced examples from the selected libraries, then build and run them
//! in the same workspace and with the same dev dependencies as integration tests.
use super::{Outcome, RunOpts, Summary, matches, mod_decls, run_one};
use crate::compile::{self, BuildOpts, Built};
use crate::resolve::Graph;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use zust_core::cfg::CfgSet;
use zust_core::session::{CrateSpec, Session};

#[derive(Default)]
struct Block {
    name: String,
    code: String,
    ignore: bool,
    no_run: bool,
    panic: bool,
    fail: bool,
    harness: bool,
    standalone: bool,
    edition: Option<u16>,
}

impl Block {
    fn parse(info: &str) -> Option<Self> {
        let mut b = Self::default();
        for tag in info.split([',', ' ', '\t']) {
            match tag {
                "" | "rust" | "allow_fail" => {}
                "ignore" => b.ignore = true,
                "no_run" => b.no_run = true,
                "should_panic" => b.panic = true,
                "compile_fail" => b.fail = true,
                "test_harness" => b.harness = true,
                "standalone_crate" => b.standalone = true,
                "edition2015" | "edition2018" | "edition2021" | "edition2024" => b.edition = tag[7..].parse().ok(),
                _ if tag.starts_with('E') && tag.len() == 5 && tag[1..].parse::<u16>().is_ok() => {}
                _ => return None,
            }
        }
        Some(b)
    }

    fn merge(&self, edition: Option<u16>) -> bool {
        self.edition.or(edition) == Some(2024)
            && !self.standalone
            && !self.harness
            && !self.fail
            && !self.code.contains("Ok::<")
            && !self.code.contains("fn main(")
            && !self
                .code
                .lines()
                .any(|s| ["#![", "#[", "extern crate "].iter().any(|p| s.trim_start().starts_with(p)))
    }
}

fn item_name(line: &str) -> Option<&str> {
    let mut words = line.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| !w.is_empty());
    while let Some(w) = words.next() {
        if matches!(
            w,
            "fn" | "mod" | "struct" | "enum" | "union" | "trait" | "type" | "static" | "const" | "macro_rules"
        ) {
            return words.next();
        }
    }
    None
}

fn doc_attr(attr: &str) -> Option<(String, bool)> {
    let rhs = attr
        .strip_prefix("#[doc")
        .or_else(|| attr.strip_prefix("#![doc"))?
        .trim()
        .strip_prefix('=')?
        .trim()
        .strip_suffix(']')?
        .trim();
    let include = rhs.strip_prefix("include_str!(").and_then(|p| p.strip_suffix(')'));
    let value = include.unwrap_or(rhs).trim();
    let s = if value.starts_with('r') {
        value.get(value.find('"')? + 1..value.rfind('"')?)?
    } else {
        let table = crate::toml::parse(&format!("doc = {value}")).ok()?;
        return Some((crate::toml::get_str(&table, &["doc"])?.to_string(), include.is_some()));
    };
    Some((s.to_string(), include.is_some()))
}

fn blocks(text: &str, path: &Path, module: &str, markdown: bool, out: &mut Vec<Block>) {
    let mut open: Option<(u8, usize, Option<Block>)> = None;
    let mut block = false;
    let lines: Vec<_> = text.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let l = line.trim_start();
        let item = || {
            if markdown || l.starts_with("//!") || l.starts_with("#!") || l.starts_with("/*!") {
                return module.to_string();
            }
            let name = lines[i + 1..]
                .iter()
                .map(|s| s.trim())
                .find(|s| !s.is_empty() && !s.starts_with(['/', '#', '*']))
                .and_then(item_name);
            match name {
                Some(n) if !module.is_empty() => format!("{module}::{n}"),
                Some(n) => n.to_string(),
                None => module.to_string(),
            }
        };
        let mut attr = String::new();
        let doc = if markdown {
            *line
        } else if block {
            let (body, end) = l.split_once("*/").map_or((l, false), |(b, _)| (b, true));
            block = !end;
            body.trim_start().strip_prefix('*').unwrap_or(body)
        } else if let Some(d) = l
            .strip_prefix("///")
            .filter(|d| !d.starts_with('/'))
            .or_else(|| l.strip_prefix("//!"))
        {
            d
        } else if let Some(d) = l
            .strip_prefix("/**")
            .filter(|d| !d.starts_with(['*', '/']))
            .or_else(|| l.strip_prefix("/*!"))
        {
            match d.split_once("*/") {
                Some((b, _)) => b,
                None => {
                    block = true;
                    d
                }
            }
        } else if let Some((value, include)) = doc_attr(l) {
            if include {
                let source = path.parent().unwrap_or(Path::new("")).join(value);
                if let Ok(contents) = std::fs::read_to_string(&source) {
                    blocks(&contents, &source, &item(), true, out);
                }
                continue;
            }
            attr.push_str(&value);
            &attr
        } else {
            continue;
        };
        for (offset, raw) in doc.lines().enumerate() {
            let t = raw.trim();
            let first = t.as_bytes().first().copied().unwrap_or(0);
            let len = t.bytes().take_while(|&c| c == first).count();
            if let Some((c, n, b)) = &mut open {
                if *c == first && len >= *n && t.len() == len {
                    if let Some(b) = b.take() {
                        out.push(b);
                    }
                    open = None;
                } else if let Some(b) = b {
                    let s = raw.strip_prefix(' ').unwrap_or(raw);
                    let hidden = s.trim_start();
                    if hidden == "#" {
                        b.code.push('\n');
                        continue;
                    }
                    let content = hidden
                        .strip_prefix("# ")
                        .or_else(|| hidden.starts_with("##").then(|| &hidden[1..]))
                        .unwrap_or(s);
                    b.code.push_str(content);
                    b.code.push('\n');
                }
                continue;
            }
            if !matches!(first, b'`' | b'~') || len < 3 {
                continue;
            }
            let b = Block::parse(t[len..].trim()).map(|mut b| {
                let item = item();
                let sep = if item.is_empty() { "" } else { " " };
                let suffix = if b.fail {
                    " - compile fail"
                } else if b.no_run {
                    " - compile"
                } else if b.panic {
                    " - should panic"
                } else {
                    ""
                };
                b.name = format!("{} - {item}{sep}(line {}){suffix}", path.display(), i + offset + 1);
                b
            });
            open = Some((first, len, b));
        }
    }
}

fn collect(root: &Path, cfg: Option<&CfgSet>) -> Vec<Block> {
    let mut out = vec![];
    let mut seen = BTreeSet::new();
    let mut todo = vec![(root.to_path_buf(), true, String::new())];
    while let Some((file, beside, module)) = todo.pop() {
        let Ok(identity) = std::fs::canonicalize(&file) else { continue };
        if !seen.insert(identity) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        let text = cfg.and_then(|c| zust_core::cfg::strip(&text, c)).unwrap_or(text);
        blocks(&text, &file, &module, false, &mut out);
        let parent = file.parent().unwrap_or(Path::new("")).to_path_buf();
        let dir = if beside { parent.clone() } else { file.with_extension("") };
        for (name, path) in mod_decls(&text) {
            let next = if module.is_empty() {
                name.clone()
            } else {
                format!("{module}::{name}")
            };
            match path {
                Some(p) => todo.push((parent.join(p), true, next)),
                None if dir.join(format!("{name}.rs")).is_file() => todo.push((dir.join(format!("{name}.rs")), false, next)),
                None => todo.push((dir.join(&name).join("mod.rs"), true, next)),
            }
        }
    }
    out
}

pub fn doc_code_blocks(root: &Path) -> usize {
    collect(root, None).iter().filter(|b| !b.ignore).count()
}

#[cfg(test)]
pub(super) fn doc_code_blocks_in(text: &str) -> usize {
    let mut out = vec![];
    blocks(text, Path::new("src/lib.rs"), "", false, &mut out);
    out.iter().filter(|b| !b.ignore).count()
}

fn wrapped(b: &Block, lib: &str) -> String {
    let mut code = b.code.as_str().trim_start();
    let mut src = String::from("#![allow(unused)]\n");
    while code.starts_with("#![") {
        let Some((attr, rest)) = code.split_once('\n') else { break };
        src.push_str(attr);
        src.push('\n');
        code = rest.trim_start();
    }
    if !code.contains(&format!("extern crate {lib}")) {
        src.push_str(&format!("extern crate {lib};\n"));
    }
    if b.harness || code.contains("fn main(") {
        src.push_str(code);
    } else if let Some((_, args)) = code.trim_end().strip_suffix(">(())").and_then(|s| s.rsplit_once("Ok::<")) {
        src.push_str(&format!("fn example() -> Result<{args}> {{\n{code}\n}}\nfn main() {{ example().unwrap(); }}"));

    } else {
        src.push_str(&format!("fn main() {{\n{code}\n}}"));
    }
    src
}

fn merged(group: &[&Block], lib: &str) -> String {
    let mut src = format!("#![allow(unused)]\nextern crate {lib};\n");
    let mut dispatch = String::from("fn main() { match std::env::args().nth(1).unwrap().as_str() {\n");
    for (i, b) in group.iter().enumerate() {
        src.push_str(&format!("mod example_{i} {{\npub fn run() {{\n{}\n}}\n}}\n", b.code));
        dispatch.push_str(&format!("\"{i}\" => example_{i}::run(),\n"));
    }
    src.push_str(&dispatch);
    src.push_str("_ => panic!(\"unknown doc test\"), } }\n");
    src
}

struct Suite<'a> {
    lib: &'a str,
    package: &'a Path,
    template: CrateSpec,
    deps: &'a [CrateSpec],
    profile: &'a Path,
    out: &'a Path,
    build: &'a BuildOpts,
    opts: &'a RunOpts,
}

impl Suite<'_> {
    fn compile(&self, group: &[&Block], id: usize) -> Result<PathBuf, String> {
        let first = group[0];
        let mut spec = self.template.clone();
        let mut name = format!("{}_doctest_{id}", spec.name);
        while self.deps.iter().any(|c| c.name == name) {
            name.push('_');
        }
        spec.name = name.clone();
        spec.root = self.out.join(format!("{name}.rs"));
        spec.display = spec.root.display().to_string();
        spec.exe = Some(name.clone());
        spec.test = first.harness;
        spec.lib = false;
        spec.edition = first.edition.or(spec.edition);
        spec.native_archives.clear();
        spec.env.retain(|(key, _)| key != "CARGO_CRATE_NAME");
        spec.env.push(("CARGO_CRATE_NAME".into(), name.clone()));
        let source = if group.len() == 1 {
            wrapped(first, self.lib)
        } else {
            merged(group, self.lib)
        };
        if std::fs::read_to_string(&spec.root).ok().as_ref() != Some(&source) {
            std::fs::write(&spec.root, source).map_err(|e| e.to_string())?;
        }
        let mut crates = self.deps.to_vec();
        crates.push(spec);
        let mut opts = compile::session_opts(self.build, self.profile)?;
        opts.exits_after = false;
        let wasm = opts.module_writer.is_some();
        let mut session = Session::new(opts);
        let built = session.build_workspace(&crates, self.out);
        session.finish();
        built?;
        Ok(self.out.join(if wasm { format!("{name}.wasm") } else { name }))
    }

    fn test(&self, group: &[&Block], id: usize, sum: &mut Summary) {
        if group.is_empty() || self.opts.fail_fast && !sum.ok() {
            return;
        }
        let result = self.compile(group, id);
        // Isolate a bad block so that the others still run and only its own name fails.
        if result.is_err() && group.len() > 1 {
            for (i, b) in group.iter().enumerate() {
                self.test(&[b], id + i, sum);
            }
            return;
        }
        for (i, b) in group.iter().enumerate() {
            let pass = match &result {
                Err(_) if b.fail => true,
                Err(e) => {
                    eprintln!("{e}");
                    false
                }
                Ok(_) if b.fail => {
                    eprintln!("expected compilation to fail");
                    false
                }
                Ok(_) if b.no_run => true,
                Ok(exe) => {
                    let (outcome, stdout, stderr) = run_one(
                        exe,
                        self.package,
                        &i.to_string(),
                        false,
                        group.len() > 1,
                        b.panic.then_some(""),
                        self.opts,
                        &|| eprintln!("SLOW {}", b.name),
                    );
                    if !matches!(outcome, Outcome::Pass) {
                        eprint!("{}{}", String::from_utf8_lossy(&stdout), String::from_utf8_lossy(&stderr));
                    }
                    matches!(outcome, Outcome::Pass)
                }
            };
            println!("test {} ... {}", b.name, if pass { "ok" } else { "FAILED" });
            sum.results.push((self.lib.to_string(), b.name.clone(), pass));
            if !pass && self.opts.fail_fast {
                break;
            }
        }
    }
}

pub fn run_docs(g: &Graph, o: &BuildOpts, built: &Built, opts: &RunOpts) -> Result<Summary, String> {
    let (_, target, selected, resolved) = compile::active_packages(g, o)?;
    let units = compile::workspace_dir(&built.out_dir, &built.crates);
    let deps: Vec<_> = built.crates.iter().filter(|c| c.lib).cloned().collect();
    let names: BTreeMap<_, _> = g
        .pkgs
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let lib = p.m.lib.as_ref()?;
            deps.iter().find(|c| c.root == lib.path).map(|c| (i, c.name.clone()))
        })
        .collect();
    let mut sum = Summary::default();
    for m in selected {
        let pkg = &g.pkgs[m].m;
        let Some(lib) = pkg.lib.as_ref().filter(|lib| !lib.is_proc_macro()) else {
            continue;
        };
        let raw = crate::manifest::read(&pkg.manifest_path)?;
        if crate::toml::get(&raw, &["lib", "doctest"]).and_then(|v| v.as_bool()) == Some(false) {
            continue;
        }
        let Some(mut spec) = deps.iter().find(|c| c.root == lib.path).cloned() else {
            continue;
        };
        let mut cfgs = spec.cfgs.clone();
        cfgs.push(("doc".into(), None));
        cfgs.push(("doctest".into(), None));
        let cfg = CfgSet {
            features: spec.features.clone(),
            debug_assertions: !o.release,
            target: zust_core::target::Target::by_triple(&target.triple).unwrap_or_default(),
            cfgs,
            env: spec.env.clone(),
            ..Default::default()
        };
        let blocks = collect(&lib.path, Some(&cfg));
        if blocks.is_empty() {
            continue;
        }
        let (dev, aliases) = compile::deps_of(g, &resolved, &names, (m, false), true);
        for d in dev {
            if !spec.deps.contains(&d) {
                spec.deps.push(d);
            }
        }
        for a in aliases {
            if !spec.aliases.contains(&a) {
                spec.aliases.push(a);
            }
        }
        if spec.name != lib.name {
            spec.aliases.push((lib.name.clone(), spec.name.clone()));
        }
        spec.deps.push(spec.name.clone());
        let suite = Suite {
            lib: &lib.name,
            package: &pkg.dir,
            template: spec,
            deps: &deps,
            profile: &built.out_dir,
            out: &units,
            build: o,
            opts,
        };
        eprintln!("   Doc-tests {}", lib.name);
        let mut merge = vec![];
        let mut separate = vec![];
        let mut skipped = 0;
        let mut blocks = blocks;
        for b in &mut blocks {
            b.name = b
                .name
                .strip_prefix(&format!("{}/", pkg.dir.display()))
                .unwrap_or(&b.name)
                .to_owned();
            if !opts.filters.is_empty() && !matches(&b.name, &opts.filters, opts.exact)
                || matches(&b.name, &opts.skip, opts.exact)
                || opts.ignored && !b.ignore
            {
                continue;
            }
            if opts.list {
                println!("{}: test", b.name);
                continue;
            }
            if b.ignore && !(opts.ignored || opts.include_ignored) {
                println!("test {} ... ignored", b.name);
                skipped += 1;
            } else if b.merge(suite.template.edition) {
                merge.push(&*b);
            } else {
                separate.push(&*b);
            }
        }
        if opts.list {
            continue;
        }
        let _lock = crate::build_script::lock_file(&built.out_dir.join(".zago-lock"))?;
        let start = sum.results.len();
        suite.test(&merge, 0, &mut sum);
        for (i, b) in separate.into_iter().enumerate() {
            suite.test(&[b], merge.len() + i, &mut sum);
        }
        let failed = sum.results[start..].iter().filter(|r| !r.2).count();
        let passed = sum.results.len() - start - failed;
        sum.skipped += skipped;
        println!(
            "test result: {}. {passed} passed; {failed} failed; {skipped} ignored",
            if failed == 0 { "ok" } else { "FAILED" }
        );
        if !sum.ok() && opts.fail_fast {
            break;
        }
    }
    Ok(sum)
}
