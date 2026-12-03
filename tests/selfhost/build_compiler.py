"""Bundles the whole compiler that uses neither syn nor Cranelift (session + acg + minclif and the modules they use) into a single-file program.
usage: python3 tests/selfhost/build_compiler.py [output-directory] > out/selfhost/compiler_main.rs
main calls session::build with `compiler <in.rs> -o <out> [-O]` (same as zustc --backend=minclif).
Compiling this with zustc gives zustc compiled by zustc itself (its path that does not use syn).
proc_macro2 is replaced with tests/selfhost/mini_pm2.rs (macros.rs uses it)."""
import glob
import os
import re
import sys

# zustc does not expand macro_rules! in item position, so enc_struct! is expanded here
def expand_enc_struct(src):
    def ex(m):
        t, fs = m.group(1), [f.strip() for f in m.group(2).split(",") if f.strip()]
        e = "".join(f"        if !crate::enc::Enc::is_empty_val(&self.{f}) {{ mask |= bit; }} bit <<= 1;\n" for f in fs)
        w = "".join(f"        if mask & bit != 0 {{ crate::enc::Enc::enc(&self.{f}, out); }} bit <<= 1;\n" for f in fs)
        d = "".join(f"        if mask & bit != 0 {{ v.{f} = crate::enc::Enc::dec(r)?; }} bit <<= 1;\n" for f in fs)
        return (f"impl crate::enc::Enc for {t} {{\n    fn enc(&self, out: &mut Vec<u8>) {{\n        let mut mask: u64 = 0;\n        let mut bit = 1u64;\n{e}        let _ = bit;\n"
                f"        crate::enc::put_varint(out, mask);\n        let mut bit = 1u64;\n{w}        let _ = bit;\n    }}\n"
                f"    fn dec(r: &mut crate::enc::Rd) -> Option<Self> {{\n        let mask = r.varint()?;\n        let mut v = {t}::default();\n        let mut bit = 1u64;\n{d}        let _ = bit;\n        Some(v)\n    }}\n}}\n")
    return re.sub(r"crate::enc_struct!\((\w+) \{([^}]*)\}\);", ex, src)

def body(p):
    return open(p).read()

out_dir = sys.argv[1] if len(sys.argv) > 1 else "out/selfhost"
target_dir = os.environ.get("CARGO_TARGET_DIR", "target")
preludes = glob.glob(os.path.join(target_dir, "release/build/zust-syntax*/**/prelude_items.rs"), recursive=True)
if not preludes:
    sys.exit(f"No generated prelude in {target_dir}/release. Build zustc in release mode first.")
items = max(preludes, key=os.path.getmtime)
prelude_source = os.path.relpath(os.path.join(os.path.dirname(items), "prelude_source.rs.in"), out_dir)
prelude = (body("crates/syntax/src/prelude.rs")
    .replace('include_str!(concat!(env!("OUT_DIR"), "/prelude_source.rs.in"))', f'include_str!("{prelude_source}")')
    .replace('include!(concat!(env!("OUT_DIR"), "/prelude_items.rs"));', open(items).read()))

def inline_modules(source, directory):
    def inline(m):
        vis, name = m.group(1) or "", m.group(2)
        return f"{vis}mod {name} {{\n" + body(f"{directory}/{name}.rs") + "\n}\n"

    return re.sub(r"^(pub )?mod (\w+);\n", inline, source, flags=re.M)

acg = inline_modules(body("crates/typeck/src/acg/mod.rs"), "crates/typeck/src/acg")
ir = body("crates/ir/src/lib.rs")
# Enable the build path of the combined compiler.
session = inline_modules(body("crates/core/src/session.rs"), "crates/core/src/session")
session = re.sub(r'^[ \t]*#\[cfg\(not\(feature = "build"\)\)\]\n.*\n', "", session, flags=re.M)
session = re.sub(r'^[ \t]*#\[cfg\(feature = "build"\)\]\n', "", session, flags=re.M)
session = session.replace('#[cfg(feature = "build")] ', "")

parts = [("key", body("crates/base/src/key.rs")), ("fxhash", body("crates/base/src/fxhash.rs")), ("lexer", body("crates/syntax/src/lexer.rs")),
         ("macro_spans", body("crates/syntax/src/macro_spans.rs")), ("prelude", prelude), ("types", body("crates/syntax/src/types.rs")), ("parse", body("crates/syntax/src/parse.rs")),
         ("ast_types", body("crates/syntax/src/ast_types.rs")), ("ast_closure", body("crates/syntax/src/ast_closure.rs")),
         ("ast_summary", body("crates/syntax/src/ast_summary.rs")), ("regions", body("crates/syntax/src/regions.rs")), ("wf", body("crates/syntax/src/wf.rs")), ("program", body("crates/sema/src/program.rs")),
         ("ast_consteval", body("crates/sema/src/ast_consteval.rs")), ("solver", body("crates/sema/src/solver.rs")), ("traits", body("crates/sema/src/traits.rs")), ("ctors", body("crates/syntax/src/ctors.rs")),
         ("ast_infer", body("crates/sema/src/ast_infer.rs")), ("simd_sig", body("crates/sema/src/simd_sig.rs")), ("ir", ir), ("minclif", body("crates/minclif/src/lib.rs").replace("zust_ir::", "crate::ir::")), ("lower", body("crates/codegen/src/lower.rs")), ("link", body("crates/codegen/src/link.rs")),
         ("macros", body("crates/syntax/src/macros.rs") + "\nuse crate::proc_macro2;\n"), ("acg", acg), ("enc", body("crates/syntax/src/enc.rs")), ("types_enc", expand_enc_struct(body("crates/syntax/src/types_enc.rs"))), ("build_cache", body("crates/typeck/src/build_cache.rs")), ("cfg", body("crates/syntax/src/cfg.rs")), ("stub", body("crates/syntax/src/stub.rs")), ("srcmap", body("crates/syntax/src/srcmap.rs")), ("prep", body("crates/syntax/src/prep.rs")), ("prof", body("crates/base/src/prof.rs")), ("front", body("crates/syntax/src/front.rs")), ("session", session),
         ("pm", body("crates/syntax/src/pm.rs").replace("use proc_macro2::", "use crate::proc_macro2::")),
         ("test_harness", body("crates/syntax/src/test_harness.rs")),
         ("slice_index", body("crates/syntax/src/slice_index.rs"))]
out = ["// 自動生成: tests/selfhost/build_compiler.py (zustc の src/*.rs をそのまま含む)",
       "mod cache {\n    pub use crate::key::*;\n}\n", body("tests/selfhost/mini_pm2.rs")]
for name, src in parts:
    src = src.replace("zust_syntax::prelude::", "crate::prelude::")
    out.append(f"mod {name} {{\n" + src + "\n}\n")
out.append(r"""
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut input: Option<String> = None;
    let mut output: Option<String> = None;
    let mut opt = false;
    let mut jobs: usize = 0;
    let mut edition = 2021u16;
    let mut no_cache = false;
    let mut time = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "-o" => {
                i += 1;
                output = args.get(i).cloned();
            }
            "-O" => opt = true,
            "--edition=2024" => edition = 2024,
            "-j" => {
                i += 1;
                jobs = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(1);
            }
            "--no-cache" => no_cache = true,
            "--time" => time = true,
            a => input = Some(a.to_string()),
        }
        i += 1;
    }
    let Some(input) = input else {
        eprintln!("usage: compiler <in.rs> -o <out> [-O]");
        std::process::exit(2);
    };
    let src = match std::fs::read_to_string(&input) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {input}: {e}");
            std::process::exit(1);
        }
    };
    // (`include_str!` / `include!` はここで展開する: main.rs と同じ)
    let dir = std::path::Path::new(&input).parent().map(|p| p.to_path_buf()).unwrap_or_else(|| std::path::PathBuf::from("."));
    let src = match macros::expand_includes(&src, dir.as_path()) {
        Ok(Some(s)) => s,
        Ok(None) => src,
        Err(e) => {
            eprintln!("error: {input}: {e}");
            std::process::exit(1);
        }
    };
    let out = output.unwrap_or_else(|| input.trim_end_matches(".rs").to_string());
    let mut o = session::Options::default();
    o.edition = edition;
    o.opt = opt;
    o.no_cache = no_cache;
    o.time = time;
    if jobs > 0 {
        o.jobs = jobs;
    }
    let mut s = session::Session::new(o);
    let cp = format!("{out}.cache");
    s.load_cache(std::path::Path::new(&cp));
    if let Err(e) = s.build(&src, std::path::Path::new(&out)) {
        eprintln!("error: {input}: {e}");
        std::process::exit(1);
    }
    if let Err(e) = s.save_cache(std::path::Path::new(&cp)) {
        eprintln!("warning: failed to write cache: {e}");
    }
}
""")
print("\n".join(out))
