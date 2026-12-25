//! The prototype's tests: examples/*.zsc compile and run under node with the expected output, the output passes
//! `node --check`, and tests/errors/*.zsc fail with the message their first line expects.
//! (app.zsc needs zustc: built in the zust checkout this crate sits in, `cargo build --release` there)

use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn zsc(input: &Path, out: &Path, flags: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_zsc")).arg(input).arg("-o").arg(out).args(flags).output().unwrap()
}

fn out_dir(name: &str) -> PathBuf {
    let d = root().join("target/test-out").join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("node_modules")).unwrap();
    // (the JS side of the helpers, as a package: the glue imports `zustscript-helper`)
    let helper = d.join("node_modules/zustscript-helper");
    std::fs::create_dir_all(&helper).unwrap();
    for f in ["package.json", "index.js", "index.d.ts", "bytes.js", "bytes.d.ts"] {
        std::fs::copy(root().join("helper/ts").join(f), helper.join(f)).unwrap();
    }
    // (a stand-in for React: renders to a string)
    let stub = root().join("tests/stub/react");
    let dst = d.join("node_modules/react");
    std::fs::create_dir_all(&dst).unwrap();
    for f in std::fs::read_dir(&stub).unwrap() {
        let f = f.unwrap().path();
        std::fs::copy(&f, dst.join(f.file_name().unwrap())).unwrap();
    }
    d
}

fn node(dir: &Path, script: &str) -> String {
    let o = Command::new("node").current_dir(dir).arg("--input-type=module").arg("-e").arg(script).output().expect("node");
    assert!(o.status.success(), "node failed:\n{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap()
}

fn build(name: &str) -> PathBuf {
    let d = out_dir(name);
    let o = zsc(&root().join(format!("examples/{name}.zsc")), &d, &[]);
    assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
    let c = Command::new("node").arg("--check").arg(d.join(format!("{name}.js"))).output().unwrap();
    assert!(c.status.success(), "the output is not valid JS:\n{}", String::from_utf8_lossy(&c.stderr));
    d
}

#[test]
fn export_visibility() {
    let d = out_dir("export_visibility");
    let src = d.join("visibility.zsc");
    std::fs::write(&src, "fn hidden() -> i32 { 1 }\nexport fn current() -> i32 { hidden() }\npub fn legacy() -> i32 { current() }").unwrap();
    let o = zsc(&src, &d, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let out = node(&d, "const m = await import('./visibility.js'); console.log(m.current(), m.legacy(), 'hidden' in m);");
    assert_eq!(out.trim(), "1 1 false");
    let dts = std::fs::read_to_string(d.join("visibility.d.ts")).unwrap();
    assert!(dts.contains("export declare function current(") && dts.contains("export declare function legacy("));
    assert!(!dts.contains("hidden"));
}

#[test]
fn basics() {
    let d = build("basics");
    let out = node(&d, "const m = await import('./basics.js'); m.main();");
    assert_eq!(
        out,
        "areas: 12.566370614359172, 12\n\
         active: type check, emit JS\n\
         toggled: false,true,true\n\
         found type check / none\n\
         i32: -2147483648 3 -1\n\
         i64: 27021597764222979\n\
         u32: 4294967295\n\
         sums: 6 3.75 2.3333333333333335\n\
         casts: 3 2147483647 2.5\n"
    );
    let dts = std::fs::read_to_string(d.join("basics.d.ts")).unwrap();
    assert!(dts.contains("export type Filter = \"All\" | \"Active\" | \"Done\";"));
    assert!(dts.contains("export declare function sum$i64(xs: readonly bigint[]): bigint;"));
    assert!(dts.contains("export declare function sum$i32(xs: readonly i32[]): i32;"));
    // (the brands are declared once, in the shared runtime, and re-exported by the module)
    assert!(dts.contains("import { i32, f64 } from \"./zsc-runtime.js\";") || dts.contains("from \"./zsc-runtime.js\";"), "{dts}");
    let rt = std::fs::read_to_string(d.join("zsc-runtime.d.ts")).unwrap();
    assert!(rt.contains("export type i32 = number & { readonly __zsc_num: \"i32\" };"));
    let js = std::fs::read_to_string(d.join("basics.js")).unwrap();
    assert!(!js.contains("class "), "the output uses no classes");
    // the brands' constructors check at the boundary
    let out = node(&d, "const m = await import('./basics.js'); console.log(m.i32(3)); try { m.i32(1.5) } catch (e) { console.log(e.message) }");
    assert_eq!(out, "3\nnot a 32-bit signed integer: 1.5\n");
}

#[test]
fn effects() {
    let d = build("effects");
    let out = node(&d, "const m = await import('./effects.js'); m.main();");
    assert_eq!(
        out,
        "[ask] name?\n[out] hello, taro\ngreeted taro\n[state] put 11\n[state] put 11\n[state] put 11\ncounter: 10\n\
         raised: divide by zero\nresults: -1 3\n"
    );
    // State and Console have only tail-resumptive handlers: plain calls. Fail's handler does not resume: a generator
    let js = std::fs::read_to_string(d.join("effects.js")).unwrap();
    assert!(js.contains("$perform(\"Get\")") && js.contains("$handleD("), "{js}");
    assert!(js.contains("function* safe_div") && !js.contains("function* counter"), "{js}");
}

#[test]
fn wasm_wrapper_bindings() {
    let d = out_dir("wasm-wrapper-bindings");
    let src = d.join("bindings.zsc");
    std::fs::write(&src, r#"
        export wasm fn delete(xs: &[i32], xs_n: i32) -> Vec<i32> { vec![xs[0], xs_n] }
        @wasm export fn result(r: i32, delete: i32) -> Array<i32> { [r, delete] }
    "#).unwrap();
    let o = zsc(&src, &d, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let got = node(&d, "const m = await import('./bindings.js'); console.log(JSON.stringify([m.delete$([2], 3), m.result(5, 7)]));");
    assert_eq!(got.trim(), "[[2,3],[5,7]]");
}

/// The Rust file is `my.app.wasm.rs`, no crate name of its own; and an empty result owns no memory to free (its
/// pointer dangles), so the allocator still works after it
#[test]
fn wasm_dotted_file_name_and_empty_results() {
    let d = out_dir("wasm-dotted-name");
    let src = d.join("my.app.zsc");
    std::fs::write(&src, r#"
        export wasm fn none(n: i32) -> Vec<f64> { Vec::new() }
        @wasm export fn doubled(xs: Array<i32>) -> Array<i32> { xs.map((x) => x * 2) }
    "#).unwrap();
    let o = zsc(&src, &d, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let got = node(&d, "const m = await import('./my.app.js'); const r = []; for (let i = 0; i < 3; i++) r.push(m.none(i), m.doubled([]), m.doubled([i, 7])); console.log(JSON.stringify(r));");
    assert_eq!(got.trim(), "[[],[],[0,14],[],[],[2,14],[],[],[4,14]]");
}

#[test]
fn wasm_specialization_symbols() {
    let d = out_dir("wasm-specialization-symbols");
    let src = d.join("symbols.zsc");
    std::fs::write(&src, r#"
        @wasm export fn f<T: Num>(x: T) -> T { x }
        @wasm export fn f__i32(x: i32) -> i32 { x + 100 }
        @wasm export fn ___f_u_ui32(x: i32) -> i32 { x + 200 }
        @wasm export fn g(x: i32) -> i32 { f(x) + f__i32(x) }
    "#).unwrap();
    let o = zsc(&src, &d, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let got = node(&d, "const m = await import('./symbols.js'); console.log(m.g(1), m.f$i32(3), m.f__i32(5), m.___f_u_ui32(7));");
    assert_eq!(got.trim(), "102 3 105 207");
}

#[test]
fn app_with_wasm() {
    let d = build("app");
    let out = node(
        &d,
        r#"
const m = await import('./app.js');
const { render, jsx } = await import('react/jsx-runtime');
console.log(m.demo());
console.log(JSON.stringify(m.stats({ label: "a", values: [1, 2, 3, 4] })));
console.log("empty", JSON.stringify(m.stats({ label: "empty", values: [] })));
console.log("negative max", m.stats({ label: "negative", values: [-4, -2, -3] }).max);
const assert = await import("node:assert/strict");
for (const buckets of [-1, 0]) assert.throws(() => m.histogram([], buckets));
assert.deepEqual(m.histogram([], 2), [0, 0]);
console.log("callbacks left:", m.$cbs.size);
console.log(render(jsx(m.App, { samples: [{ label: "b", values: [0.5, 0.25] }] })));
let picked = null;
const button = m.Row({ sample: { label: "c", values: [1] }, onPick: (l) => { picked = l; } }).props.children;
assert.equal(button.type, "button");
button.props.onClick();
console.log("picked", picked);
"#,
    );
    assert_eq!(
        out,
        "map_sum 30, call_twice 63, HéLLO WöRLD!\n\
         {\"mean\":2.5,\"stddev\":1.118033988749895,\"max\":4}\n\
         empty {\"mean\":0,\"stddev\":0,\"max\":0}\n\
         negative max -2\n\
         callbacks left: 0\n\
         <h1>SAMPLES!</h1><ul><li><button type=\"button\" data-on=\"onClick\"><b>b</b> mean 0.375, stddev 0.125<span><span class=\"bar\" style=\"width:10px\">1</span><span class=\"bar\" style=\"width:0px\">0</span><span class=\"bar\" style=\"width:0px\">0</span><span class=\"bar\" style=\"width:10px\">1</span></span></button></li></ul><p>picked: none</p>\n\
         picked c\n"
    );
}

#[test]
fn errors() {
    let dir = root().join("tests/errors");
    let mut n = 0;
    for f in std::fs::read_dir(&dir).unwrap() {
        let f = f.unwrap().path();
        let src = std::fs::read_to_string(&f).unwrap();
        let want = src.lines().next().unwrap().strip_prefix("// expect: ").expect("first line: // expect: <message>");
        let o = zsc(&f, &root().join("target/test-out/errors"), &[]);
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(!o.status.success(), "{} compiled", f.display());
        assert!(err.contains(want), "{}: expected `{want}` in:\n{err}", f.display());
        n += 1;
    }
    assert!(n >= 10);
}

/// The .d.ts files type-check from TS, and the numeric brands reject mixing (tests/consumer.ts). Needs tsc: the
/// `TSC` variable, or `tsc` on PATH; skipped otherwise.
#[test]
fn dts_typechecks() {
    let tsc = std::env::var("TSC").unwrap_or_else(|_| "tsc".into());
    if Command::new(&tsc).arg("--version").output().is_err() {
        eprintln!("skipped: no tsc (set TSC)");
        return;
    }
    let d = out_dir("ts");
    for name in ["basics", "app", "ml"] {
        let o = zsc(&root().join(format!("examples/{name}.zsc")), &d, &[]);
        assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
    }
    std::fs::copy(root().join("tests/consumer.ts"), d.join("consumer.ts")).unwrap();
    // (zsc's output is ES modules)
    std::fs::write(d.join("package.json"), "{ \"type\": \"module\" }\n").unwrap();
    let o = Command::new(&tsc)
        .current_dir(&d)
        .args(["--strict", "--noEmit", "--target", "es2022", "--module", "nodenext", "--moduleResolution", "nodenext", "consumer.ts"])
        .output()
        .unwrap();
    assert!(o.status.success(), "tsc:\n{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
}

// The JS control uses the same bodies as ordinary functions. The annotated fixture exercises the Wasm target.
fn compare_build(src: &Path, out: &Path, flags: &[&str]) -> std::process::Output {
    if !flags.contains(&"--all-js") {
        return zsc(src, out, flags);
    }
    let plain = out.join(src.file_name().unwrap());
    let source = std::fs::read_to_string(src).unwrap();
    let lines: Vec<_> = source.lines().map(|line| line.strip_prefix("@wasm ").unwrap_or(line)).collect();
    std::fs::write(&plain, lines.join("\n")).unwrap();
    zsc(&plain, out, flags)
}

/// examples/numeric.zsc's `@wasm fn`s give the same results lowered to Rust and run as wasm, and run as JS
/// (`--all-js`): numbers keep their meaning in both (i32 / u32 wrapping, i64 past 2^53, saturating `as`, errors)
#[test]
fn numeric_same_in_js_and_wasm() {
    let src = root().join("examples/numeric.zsc");
    let mut outs = vec![];
    for (name, flags) in [("numeric-wasm", &[][..]), ("numeric-js", &["--all-js"][..])] {
        let d = out_dir(name);
        let o = compare_build(&src, &d, flags);
        assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(d.join("numeric.wasm").exists(), flags.is_empty());
        let r = Command::new("node").arg(root().join("tests/numeric_driver.mjs")).arg(d.join("numeric.js")).output().unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        outs.push(String::from_utf8(r.stdout).unwrap());
    }
    assert_eq!(outs[0], outs[1], "wasm and JS differ");
    // an argument that throws while it is copied in (an array element's getter, in `.set`) gives back what the call
    // took before it: many such calls with large arrays leave the module's memory as it was
    let leak = node(
        &root().join("target/test-out/numeric-wasm"),
        "let ex; const inst = WebAssembly.instantiate; WebAssembly.instantiate = async (...a) => { const r = await inst(...a); ex = (r.instance ?? r).exports; return r; };
const m = await import('./numeric.js');
const big = new Array(200000).fill(1.5);
const bad = new Array(200000).fill(1); Object.defineProperty(bad, 7, { get() { throw new Error('getter'); } });
m.dot([1], [1]);
const before = ex.memory.buffer.byteLength;
let thrown = 0;
for (let i = 0; i < 200; i++) { try { m.dot(big, bad); } catch (e) { thrown++; } }
console.log(thrown, ex.memory.buffer.byteLength - before < 8 << 20, m.dot([2], [3]));",
    );
    assert_eq!(leak, "200 true 6\n");
    assert_eq!(
        outs[0],
        "dot 33.5\ntotal$i32 -2147483643\ntotal$u32 1\ntotal$i64 18014398509481986n\ntotal$f64 0.30000000000000004\n\
         mean 2.3333333333333335\nmean0 0\nnormalize [0.25,-1,0.5]\nnormalize0 [0,0]\nevens_squared [4,16,-2147386332,36]\n\
         escape [50,2,33]\ncollatz [111,410]\nlcg 350778849\nedge_cases [473956351,2147418112,0]\nout_of_bounds error\n"
    );
}

/// examples/shapes.zsc: records, enums (a generic one too), loops and mutable locals in `@wasm fn`s give the same
/// results as wasm and as JS (records and enums cross the boundary as their scalar slots)
#[test]
fn shapes_same_in_js_and_wasm() {
    let src = root().join("examples/shapes.zsc");
    let mut outs = vec![];
    for (name, flags) in [("shapes-wasm", &[][..]), ("shapes-js", &["--all-js"][..])] {
        let d = out_dir(name);
        let o = compare_build(&src, &d, flags);
        assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
        let c = Command::new("node").arg("--check").arg(d.join("shapes.js")).output().unwrap();
        assert!(c.status.success(), "{}", String::from_utf8_lossy(&c.stderr));
        let r = Command::new("node").arg(root().join("tests/shapes_driver.mjs")).arg(d.join("shapes.js")).output().unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        outs.push(String::from_utf8(r.stdout).unwrap());
    }
    assert_eq!(outs[0], outs[1], "wasm and JS differ");
    assert_eq!(
        outs[0],
        r#"area [28.274333882308138,8,0]
center [{"x":1,"y":2},{"x":2,"y":-1},{"x":5,"y":5}]
grow [{"TAG":"Circle","_0":{"x":1,"y":2},"_1":6},{"TAG":"Rect","_0":{"x":0,"y":0},"_1":{"x":8,"y":-4}},{"TAG":"Circle","_0":{"x":5,"y":5},"_1":2}]
nearest [{"index":3,"dist":0.7071067811865476,"inside":true},{"index":2,"dist":9,"inside":false},null]
collatz_max ["6171n",null]
"#
    );
}

/// examples/owned.zsc and tests/owned_cases.zsc: values that are not Copy (arrays inside records and enums) in
/// `@wasm`. The Rust's `&`, `'a`, moves and clones are inferred (src/lower.rs, "Ownership"); zustc's borrow checker
/// accepts it, and the results are the JS layer's
#[test]
fn owned_same_in_js_and_wasm() {
    let run = |src: &str, stem: &str, call: &str| -> (String, String) {
        let mut outs = vec![];
        let mut rust = String::new();
        for (name, flags) in [(format!("{stem}-wasm"), &[][..]), (format!("{stem}-js"), &["--all-js"][..])] {
            let d = out_dir(&name);
            let o = compare_build(&root().join(src), &d, flags);
            assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
            outs.push(node(&d, &format!("const m = await import('./{stem}.js'); console.log(JSON.stringify({call}))")));
            if flags.is_empty() {
                rust = std::fs::read_to_string(d.join(format!("{stem}.wasm.rs"))).unwrap();
            }
        }
        assert_eq!(outs[0], outs[1], "{src}: wasm and JS differ");
        (outs.remove(0), rust)
    };
    let (out, rs) = run("examples/owned.zsc", "owned", "[m.summary(6), m.ramp_sum(1000), m.appended([1, 2], 3), m.longer([1], [2, 3]), m.longer([4, 5], [6])]");
    assert_eq!(out, "[[346,90,30,1,20],499500,[1,2,3],[2,3],[4,5]]\n");
    // the inferred signatures: read only → borrowed; returned → borrowed through, with a lifetime; consumed → owned
    for sig in [
        "fn zs_total(p: &ZsPoly) -> f64",
        "fn zs_heavier<'a>(a: &'a ZsPoly, b: &'a ZsPoly) -> &'a ZsPoly",
        "fn zs_first_pts<'a>(ps: &'a [ZsPoly]) -> &'a [f64]",
        "fn zs_reweigh(p: ZsPoly, w: f64) -> ZsPoly",
        "fn zs_shape_area(s: &ZsShape) -> f64",
        "fn zs_appended(xs: Vec<f64>, x: f64) -> Vec<f64>",
        "fn zs_longer<'a>(a: &'a [f64], b: &'a [f64]) -> &'a [f64]",
    ] {
        assert!(rs.contains(sig), "missing `{sig}` in:\n{rs}");
    }
    // a record that holds an array is not Copy; one of scalars still is
    assert!(rs.contains("#[derive(Clone, PartialEq)]\nstruct ZsPoly"), "{rs}");
    // the push in the loop reuses the array (no copy of it), and the elements of a dead array are taken
    let ramp = &rs[rs.find("fn zs_ramp(").unwrap()..];
    let ramp = &ramp[..ramp.find("\n}\n").unwrap()];
    assert!(ramp.contains("let mut __zs_v = acc;") && !ramp.contains("to_vec"), "{ramp}");
    assert!(rs.contains("(zs_polys(n)).into_iter().map(|p|"), "{rs}");
    // a borrow of an owned local the rest of the block keeps: no copy
    assert!(rs.contains("let firsts = zs_first_pts(&ps[..]);"), "{rs}");
    // matched by reference through the borrowed parameter
    assert!(rs.contains("match *s {\nZsShape::Polygon(ref p, n)"), "{rs}");
    // the glue still passes slices and takes an owned result: adapters in front of the inferred signatures
    // (named in the generated `__zs` namespace: no source function's Rust name can be it)
    assert!(rs.contains("fn __zs_js_zs_appended(xs: &[f64], x: f64) -> Vec<f64> {\n    zs_appended(xs.to_vec(), x)\n}"), "{rs}");
    assert!(rs.contains("zs_longer(a, b).to_vec()"), "{rs}");

    let (out, rs) = run("tests/owned_cases.zsc", "owned_cases", "[m.cases(4), m.more(4), m.grow([5]), m.borrows(4), m.climb(5)]");
    assert_eq!(out, "[[66.5,24,21.5,41.5,36,18.5,38,36],[65,10,5,4,9,6,4,13,6,2,6],[5,1],[12.5,7,12],[1,2,4,8,16,32]]\n");
    // the argument of the push reads the array: evaluated first, then the array itself is appended to
    assert!(rs.contains("let mut __zs_v = row; __zs_v.push(__zs_a0);"), "{rs}");
    // a borrow of an owned local kept by a `let`: the local is frozen (copied, not moved, while the borrow lives);
    // assigned later in the block, or leaving it, the borrow is copied instead
    assert!(rs.contains("let f = zs_id(&ys[..]);\nlet z = zs_keep(ys.to_vec());"), "{rs}");
    assert!(rs.contains("let f = zs_id(&ys[..]).to_vec();\nys = vec![1.0f64];"), "{rs}");
    assert!(rs.contains("let t = (zs_mk(n)).pts;\nzs_id(&t[..]).to_vec()"), "{rs}");
    // a result that borrows only its first parameter: a temporary second argument needs no copy
    assert!(rs.contains("fn zs_wrap<'a>(a: &'a [f64]) -> &'a [f64]"), "{rs}");
    assert!(rs.contains("fn zs_first<'a>(a: &'a [f64], b: &[f64]) -> &'a [f64]"), "{rs}");
    // a later argument assigns what an earlier one reads: the earlier one is taken as a value first
    assert!(rs.contains("zs_pair(&({ xs })[..], &({"), "{rs}");
    // the iterable is reassigned in the body: a dead one is taken, a borrowed one through a call is copied
    assert!(rs.contains("for x in xs.into_iter() {\nxs = vec![x];"), "{rs}");
    assert!(rs.contains("for x in (zs_id(&xs[..])).to_vec().into_iter() {"), "{rs}");
    // an element matched while its array is replaced in the arm: copied first (it cannot be moved out)
    assert!(rs.contains("match xs[(0i32) as usize].to_vec() {"), "{rs}");
    // `&&`'s right operand may not run: the push on its left copies
    assert!(rs.contains("({ let mut __zs_v = xs.to_vec(); __zs_v.push(2.0f64); __zs_v })"), "{rs}");
    // a local borrowed by one argument and consumed by the other is copied for the consumer only
    assert!(rs.contains("zs_pair(&xs[..], &(zs_keep(xs.to_vec()))[..])"), "{rs}");
    // iterated and reassigned in the loop: the loop iterates a copy, and the push inside still reuses the array
    assert!(rs.contains("for x in xs.to_vec().into_iter() {\nxs = { let mut __zs_v = xs;"), "{rs}");
}

/// `a[i] = v`: the local's array changes in place, always; the array is copied when someone else has it or keeps it
#[test]
fn elements_assigned_in_js() {
    let d = out_dir("elements");
    let o = zsc(&root().join("tests/elements.zsc"), &d, &["--all-js"]);
    assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
    let out = node(
        &d,
        "const m = await import('./elements.js'); const xs = [1, 2, 3], f = new Float64Array([1, 2]); const t = (g) => { try { return g(); } catch (e) { return e.message; } }; \
         for (const r of [m.param(xs), m.kept(xs), xs, m.alias(), m.swap(3), m.shared(), m.renamed(), m.while_iterated(), m.operands(), m.calls(6), m.bound(true), m.bound(false), m.grown(), m.order(), m.rows(3), m.sieve(100), [...m.typed(f), ...f], m.counts([0, 1, 1, 2]), m.past(1), t(() => m.past(2)), t(() => m.past(-1)), m.arms(), m.left(), m.left_loop(), m.asked(xs), m.before()]) console.log(JSON.stringify(r));",
    );
    let want = "[9,2,3]
[[2,4,6],[[2,2,3],[2,4,3],[2,4,6]]]
[1,2,3]
[[5,6],[1,2],[5,2]]
[12,20,23,16,9]
[[1,2],[7,2],[7,8],[7,2]]
[[3,4],[5,2],[1,2],[1]]
[6,[0,0,0]]
[125,1,5,5,6,3,7,8,6,7]
[0,0,50,5]
[[1,2],[3,2],[3,2],[3,4]]
[[1,2],[0,0],[3,2],[3,4]]
[[1],[1,3,9,27],[2,3,9,27,5]]
[4,5,0]
[[[1,0,0],[0,2,0],[0,0,3]],[[0,0,0],[0,0,0],[0,0,0]]]
25
[1.5,2,1,2]
[1,2,1]
[1,3]
\"index out of bounds: the len is 2 but the index is 2\"
\"index out of bounds: the len is 2 but the index is -1\"
[1,2,2,223,59,5,2]
[[9],[[5]]]
[[8],[[5],[6],[7]]]
[7,2,3,5,6]
[[0],[1,2]]
";
    assert_eq!(out, want);
    // no copy where the array is the local's own: a new one, two that change places, one given to functions that only
    // read it (the two copies of `calls` are for `same` and `later`, which keep it), a fold's accumulator
    let js = std::fs::read_to_string(d.join("elements.js")).unwrap();
    for (f, copies) in [("param", 1), ("swap", 0), ("calls", 2), ("sieve", 0), ("counts", 0), ("while_iterated", 1), ("order", 0)] {
        let body = &js[js.find(&format!("export function {f}(")).unwrap()..];
        let body = &body[..body.find("\n}\n").unwrap()];
        assert_eq!(body.matches(".slice()").count(), copies, "{body}");
    }
}

/// `a[i] = v` in @wasm: the same results as in JS
#[test]
fn elements_same_in_js_and_wasm() {
    let mut outs = vec![];
    for (name, flags) in [("elements-wasm", &[][..]), ("elements-js", &["--all-js"][..])] {
        let d = out_dir(name);
        let o = compare_build(&root().join("tests/elements_wasm.zsc"), &d, flags);
        assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
        outs.push(node(
            &d,
            "const m = await import('./elements_wasm.js'); const stops = (i) => { try { m.past(i); return false; } catch (e) { if (/index out of bounds|wasm layer exited with 101/.test(e.message)) return true; throw e; } }; \
             console.log(JSON.stringify([m.sieve(1000), m.param([1, 2]), m.swap(3), m.calls(7), m.iterated(), m.order(), m.names(), m.rows(4), m.points(5), m.words(5), [...m.typed(new Float64Array([1, 2]))], m.past(1), stops(2), stops(-1)]))",
        ));
    }
    assert_eq!(outs[0], outs[1], "wasm and JS differ");
    assert_eq!(outs[0], "[168,[9,3,1,2],[12,20,23,16,9],[0,1,3,3,4,6,6],[2,4,6,3],[4,5,0],[28,20,6],162,6,\"cbba-baccb-bac\",[1.5,2],3,true,true]\n");
}

/// examples/text.zsc: strings and `==` by content in @wasm. Lengths and order are JS's (UTF-16 code units: `"😀"` is
/// 2 long, and `"｡" > "😀"` though UTF-8 orders them the other way), and `==` on arrays, records and enums compares
/// contents in JS (`$eq`) and in Rust (derive(PartialEq))
#[test]
fn text_same_in_js_and_wasm() {
    let mut outs = vec![];
    let mut rs = String::new();
    for (name, flags) in [("text-wasm", &[][..]), ("text-js", &["--all-js"][..])] {
        let d = out_dir(name);
        let o = compare_build(&root().join("examples/text.zsc"), &d, flags);
        assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
        outs.push(node(&d, "const m = await import('./text.js'); console.log(JSON.stringify([m.text(4), m.shout('  hé '), m.conflict_report(5), m.card({ name: 'Ana`', age: 30 }, 21n), m.card({ name: '', age: -5 }, -4611686018427387904n), m.later_hole(), m.paren_text()]))"));
        if flags.is_empty() {
            rs = std::fs::read_to_string(d.join("text.wasm.rs")).unwrap();
        }
    }
    assert_eq!(outs[0], outs[1], "wasm and JS differ");
    assert_eq!(outs[0], "[\"Hello, bo! ANA,BO,😀X abc 3 110 2 TFTFTT 0;1;2;3;\",\"HÉ!\",\"FTxya,b5\",\"Ana` (30): 42 {not a hole} ${nor this} true\",\" (-5): -9223372036854775808 {not a hole} ${nor this} false\",\"<1>|a\\nb2\",2]\n");
    // a template string is appended piece by piece, its holes borrowed: no `format!` (core::fmt is about 10 KB of
    // wasm), and integers (in templates and `to_string`) are written by zs_push_int
    assert!(rs.contains("__zs_t.push_str(&p.name[..]); __zs_t.push_str(\" (\"); zs_push_int(&mut __zs_t, (p.age) as i64);"), "{rs}");
    assert!(!rs.contains("format!("), "{rs}");
    // borrowed strings, a borrowed result with a lifetime, `==` through borrows, and a string grown in place
    assert!(rs.contains("fn zs_longest<'a>(a: &'a str, b: &'a str) -> &'a str"), "{rs}");
    assert!(rs.contains("fn zs_same(p: &ZsPerson, q: &ZsPerson) -> bool {\n{\n(p == q)"), "{rs}");
    assert!(rs.contains("s = { let mut __zs_s = { let mut __zs_s = s;"), "{rs}");
}

/// tests/eq_chain.zsc: `==` on a type with exponentially many paths to the same types checks each type once
#[test]
fn eq_check_is_linear() {
    // a cycle on the type itself (eq_chain), and one that closes at the outermost type (eq_outer)
    for name in ["eq_chain", "eq_outer"] {
        let d = out_dir(name);
        let t = std::time::Instant::now();
        let o = zsc(&root().join(format!("tests/{name}.zsc")), &d, &[]);
        assert!(o.status.success(), "{name}: {}", String::from_utf8_lossy(&o.stderr));
        assert!(t.elapsed().as_secs() < 5, "{name} took {:?}", t.elapsed());
    }
}

/// tests/wire.zsc: records holding strings and arrays, arrays of records and strings, nested arrays cross to @wasm
/// as bytes (zustscript-helper on the JS side, zustscript_helper in the Rust), and give the JS layer's results
#[test]
fn wire_same_in_js_and_wasm() {
    let script = r#"
const m = await import('./wire.js');
const ana = { name: "Ana", age: 30, tags: ["a", "😀"] }, bo = { name: "bo", age: 41, tags: [] };
const t = { title: "T", people: [ana, bo], scores: [[1, 2.5], [], [3]], open: true, id: 9007199254740993n };
const g = m.grow(t, { name: "cy", age: 7, tags: ["x"] });
console.log(JSON.stringify([m.describe(ana), m.oldest([ana, bo, ana]), m.rename(bo, "Bö"), m.total(t), m.names(g), m.grid(3)]));
console.log(JSON.stringify(g, (k, v) => typeof v === "bigint" ? v.toString() : v));
// the helper keeps a leading U+FEFF and a field named __proto__
const h = await import('zustscript-helper');
const rec = ["rec", [["__proto__", "str"]]];
const notes = [{ text: "a", tag: { TAG: "Named", _0: "héllo" }, mood: "Happy" }, { text: "b", tag: { TAG: "Anon" }, mood: "Sad" }, { text: "c", tag: { TAG: "Pair", _0: 7, _1: [1, 2] }, mood: "Happy" }];
console.log(JSON.stringify([notes.map((n) => m.tag_name(n.tag)), notes.map((n) => m.retag(n)), m.tags(notes)]));
console.log(m.shadow(ana, 2), h.decode("str", h.encode("str", "\uFEFFhi")).length, JSON.stringify(h.decode(rec, h.encode(rec, JSON.parse('{"__proto__":"x"}')))));
"#;
    let want = "[\"Ana (30) a/😀\",{\"name\":\"bo\",\"age\":41,\"tags\":[]},{\"name\":\"Bö\",\"age\":41,\"tags\":[]},6.5,[\"ANA\",\"BO\",\"CY\"],[[0],[0,1],[0,1,2]]]\n{\"title\":\"T\",\"people\":[{\"name\":\"Ana\",\"age\":30,\"tags\":[\"a\",\"😀\"]},{\"name\":\"bo\",\"age\":41,\"tags\":[]},{\"name\":\"cy\",\"age\":7,\"tags\":[\"x\"]}],\"scores\":[[1,2.5],[],[3],[1.5]],\"open\":false,\"id\":\"9007199254740994\"}\n[[\"héllo\",\"-\",\"7/2\"],[{\"text\":\"a\",\"tag\":{\"TAG\":\"Pair\",\"_0\":5,\"_1\":[1.5]},\"mood\":\"Sad\"},{\"text\":\"b\",\"tag\":{\"TAG\":\"Named\",\"_0\":\"x\"},\"mood\":\"Happy\"},{\"text\":\"c\",\"tag\":{\"TAG\":\"Anon\"},\"mood\":\"Sad\"}],[{\"TAG\":\"Named\",\"_0\":\"héllo\"},{\"TAG\":\"Anon\"},{\"TAG\":\"Pair\",\"_0\":7,\"_1\":[1,2]}]]\n32 3 {\"__proto__\":\"x\"}\n";
    for flags in [&[][..], &["--all-js"][..]] {
        let d = out_dir(if flags.is_empty() { "wire" } else { "wire_js" });
        let o = compare_build(&root().join("tests/wire.zsc"), &d, flags);
        assert!(o.status.success(), "zsc {flags:?} failed:\n{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(node(&d, script), want, "{flags:?}");
    }
    // (the wasm build goes through the helpers)
    let js = std::fs::read_to_string(root().join("target/test-out/wire/wire.js")).unwrap();
    assert!(js.contains("from \"zustscript-helper\""), "{js}");
}

/// tests/ts_import.zsc: records read from a TS file (tests/ts/model.ts) with `import type`. The JS takes TS's objects
/// as they are, and the .d.ts imports model.ts's types, so TS code passes its own values (tests/ts/consumer.ts,
/// checked with tsc when it is available)
#[test]
fn ts_records() {
    let d = out_dir("ts_import");
    // (the module and its TS file side by side, as in a project: the .d.ts imports `./ts/model.js`)
    std::fs::create_dir_all(d.join("ts")).unwrap();
    std::fs::copy(root().join("tests/ts/model.ts"), d.join("ts/model.ts")).unwrap();
    std::fs::copy(root().join("tests/ts/cr.ts"), d.join("ts/cr.ts")).unwrap();
    std::fs::copy(root().join("tests/ts_import.zsc"), d.join("ts_import.zsc")).unwrap();
    let o = zsc(&d.join("ts_import.zsc"), &d, &[]);
    assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
    let out = node(
        &d,
        r#"
const m = await import('./ts_import.js');
const u = { id: 7, name: "ana", admin: false, tags: ["a"] };
const p = m.reply({ author: u, title: "Hi", scores: [1, 2, 4.5], replies: [] }, u, "ok");
console.log(m.display(u), "|", m.summary(p), "|", JSON.stringify(m.promote(u)));
const doc = { title: "D", status: "draft", shapes: [{ kind: "circle", r: 1 }, { kind: "rect", w: 2, h: 3 }] };
console.log(m.label("published"), m.label(doc.status), m.total_area(doc), JSON.stringify(m.publish(doc)), m.same_shape({ kind: "rect", w: 2, h: 3 }, { kind: "rect", h: 3, w: 2 }), m.same_shape(doc.shapes[0], doc.shapes[1]), m.tile({ kind: "square", side: 4 }), m.tile({ kind: "empty" }));
console.log(m.area_w({ kind: "circle", r: 1 }), m.area_w({ kind: "rect", w: 2, h: 3 }), m.label_w("published"), JSON.stringify(m.publish_w(doc)) === JSON.stringify(m.publish(doc)));
console.log(m.same_flag({ kind: "on" }, { kind: "on" }), m.same_flag({ kind: "on" }, { kind: "off" }), JSON.stringify(m.item_of({ item: { kind: "crate", n: 3 } })), m.crates({ item: { kind: "nothing" } }), m.esc("done"), m.par("p"), m.loc("l2"), m.sur("bc"), m.sur_first() === "\uD835\uDC9Ca");
console.log(m.same_user(u, { ...u, tags: ["a"] }), m.same_user(u, m.promote(u)), m.dist({ x: 3, y: 4 }, { x: 0, y: 0 }), m.badge(m.promote(u)), m.cr({ a: 2, b: "x", c: true }));
"#,
    );
    assert_eq!(out, "ana (member, #7) | Hi by ana (member, #7): 1 replies, score 7 | {\"id\":7,\"name\":\"ana\",\"admin\":true,\"tags\":[\"a\",\"staff\"]}\nlive draft! 9 {\"title\":\"D\",\"status\":\"published\",\"shapes\":[{\"kind\":\"circle\",\"r\":2},{\"kind\":\"rect\",\"w\":3,\"h\":2}]} true false 4 0\n3 6 live true\ntrue false {\"kind\":\"crate\",\"n\":3} 0 d q 2 2 true\ntrue false 5 ANA #7 a+staff x2!\n");
    let dts = std::fs::read_to_string(d.join("ts_import.d.ts")).unwrap();
    assert!(dts.contains("import type { Doc, Esc, Flag, Loc, Par, Point, Post, Shape, Shelf, Status, Sur, Tile, User } from \"./ts/model.js\";"), "{dts}");
    assert!(!dts.contains("export interface User"), "{dts}");
    // (an unexported union with a named member: written with the member's object, which needs no name)
    assert!(dts.contains("export type Item = { kind: \"crate\"; n: number } | { kind: \"nothing\" };"), "{dts}");
    let tsc = std::env::var("TSC").unwrap_or_else(|_| "tsc".into());
    if Command::new(&tsc).arg("--version").output().is_err() {
        eprintln!("skipped tsc: no tsc (set TSC)");
        return;
    }
    std::fs::copy(root().join("tests/ts/consumer.ts"), d.join("consumer.ts")).unwrap();
    std::fs::write(d.join("package.json"), "{ \"type\": \"module\" }\n").unwrap();
    let o = Command::new(&tsc)
        .current_dir(&d)
        .args(["--strict", "--noEmit", "--target", "es2022", "--module", "nodenext", "--moduleResolution", "nodenext", "consumer.ts"])
        .output()
        .unwrap();
    assert!(o.status.success(), "tsc:\n{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
}

/// tests/ts_optional: a TS field `x?: T` or `x: T | undefined` is an `Option<T>`, in records, a union's members, JSON,
/// TS's own functions and across to wasm (consumer.ts runs, and is checked with tsc when it is available)
#[test]
fn ts_optional_fields() {
    let d = out_dir("ts_optional");
    for f in ["model.ts", "users.zsc", "nulls_types.ts", "nulls.zsc", "consumer.ts"] {
        std::fs::copy(root().join("tests/ts_optional").join(f), d.join(f)).unwrap();
    }
    let o = zsc(&d.join("users.zsc"), &d, &[]);
    assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
    let o = zsc(&d.join("nulls.zsc"), &d, &[]);
    assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
    // (a type model.ts does not export, as it writes it)
    let dts = std::fs::read_to_string(d.join("users.d.ts")).unwrap();
    assert!(dts.contains("export interface Address {\n  city: string;\n  zip?: string | null;\n}"), "{dts}");
    std::fs::write(d.join("model.js"), "export * from './model.ts';").unwrap();
    std::fs::write(d.join("package.json"), "{ \"type\": \"module\" }\n").unwrap();
    assert_eq!(node(&d, "await import('./consumer.ts');"), "ok\n");
    std::fs::remove_file(d.join("model.js")).unwrap();
    let tsc = std::env::var("TSC").unwrap_or_else(|_| "tsc".into());
    if Command::new(&tsc).arg("--version").output().is_err() {
        eprintln!("skipped tsc: no tsc (set TSC)");
        return;
    }
    let o = Command::new(&tsc)
        .current_dir(&d)
        .args(["--strict", "--noEmit", "--target", "es2022", "--module", "nodenext", "--moduleResolution", "nodenext", "consumer.ts"])
        .output()
        .unwrap();
    assert!(o.status.success(), "tsc:\n{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
}

/// `d/consumer.ts` runs with the TS files `ms` as they are, and is checked with tsc when it is available
fn run_consumer(d: &Path, ms: &[&str]) {
    for m in ms {
        std::fs::write(d.join(format!("{m}.js")), format!("export * from './{m}.ts';")).unwrap();
    }
    std::fs::write(d.join("package.json"), "{ \"type\": \"module\" }\n").unwrap();
    assert_eq!(node(d, "await import('./consumer.ts');"), "ok\n");
    for m in ms {
        std::fs::remove_file(d.join(format!("{m}.js"))).unwrap();
    }
    let tsc = std::env::var("TSC").unwrap_or_else(|_| "tsc".into());
    if Command::new(&tsc).arg("--version").output().is_err() {
        eprintln!("skipped tsc: no tsc (set TSC)");
        return;
    }
    let o = Command::new(&tsc)
        .current_dir(d)
        .args(["--strict", "--noEmit", "--target", "es2022", "--module", "nodenext", "--moduleResolution", "nodenext", "--allowImportingTsExtensions", "consumer.ts"])
        .output()
        .unwrap();
    assert!(o.status.success(), "tsc:\n{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
}

/// tests/ts_alias: TS's names for other types (`type Id = number`, `type OnPick = (id: Id) => void`), read in fields and
/// functions as what they stand for, and by name in the zsc file and in another that imports from it. The .d.ts keeps
/// TS's names, but not in a type that TS does not export (consumer.ts runs, and is checked with tsc when it is available)
#[test]
fn ts_aliases() {
    let d = out_dir("ts_alias");
    let from = root().join("tests/ts_alias");
    for f in ["ids.ts", "model.ts", "app.zsc", "lib.zsc", "consumer.ts"] {
        std::fs::copy(from.join(f), d.join(f)).unwrap();
    }
    for f in ["app.zsc", "lib.zsc"] {
        let o = zsc(&d.join(f), &d, &[]);
        assert!(o.status.success(), "{f}: {}", String::from_utf8_lossy(&o.stderr));
    }
    let dts = |f: &str| std::fs::read_to_string(d.join(f)).unwrap();
    for (f, want) in [
        ("app.d.ts", "import type { Id } from \"./ids.js\";\nimport type { Figure, Ids, Label, OnPick, Owner, Props, Span, Step, User } from \"./model.js\";"),
        ("app.d.ts", "export interface Row {\n  id: number;\n  label: (string | undefined);\n  nick?: (string | null | undefined);\n  on?: ((id: number, tags: (readonly string[])) => void);\n"),
        ("app.d.ts", "  readonly span?: Span | undefined;"),
        // (`Nick` may be `null` in TS)
        ("app.d.ts", "export declare function shown(n?: string | undefined): Label;"),
        ("app.d.ts", "export declare function all(xs: Ids, f: OnPick): boolean;"),
        ("lib.d.ts", "import type { Id } from \"./ids.js\";\nimport type { OnPick } from \"./model.js\";\n\nexport declare function entry(id: Id, on: OnPick): Entry;"),
    ] {
        assert!(dts(f).contains(want), "{f}: {want}\n{}", dts(f));
    }
    run_consumer(&d, &["model", "ids"]);
}

/// tests/ts_generic: TS's types with type parameters (`interface Page<T>`, `type Handler<E = string>`, a union), with their
/// arguments in the zsc file and in TS's own types. In the .d.ts an `f64` in the arguments of TS's type is `number`
#[test]
fn ts_generics() {
    let d = out_dir("ts_generic");
    let from = root().join("tests/ts_generic");
    for f in ["page.ts", "model.ts", "app.zsc", "lib.zsc", "consumer.ts"] {
        std::fs::copy(from.join(f), d.join(f)).unwrap();
    }
    for f in ["app.zsc", "lib.zsc"] {
        let o = zsc(&d.join(f), &d, &[]);
        assert!(o.status.success(), "{f}: {}", String::from_utf8_lossy(&o.stderr));
    }
    let dts = |f: &str| std::fs::read_to_string(d.join(f)).unwrap();
    for (f, want) in [
        ("app.d.ts", "import type { Grid, Res, Saved, User, Users, Visit } from \"./model.js\";\nimport type { Handler, Maybe, Page, Pair, Series } from \"./page.js\";"),
        ("app.d.ts", "export type State<T> = { kind: \"refused\"; why: string } | { kind: \"at\"; cell: Cell<T> };"),
        // (the defaults are written out: `range: Pair<T>`, `owner?: Cell`)
        ("app.d.ts", "export interface Cell<T> {\n  value: T;\n  on: ((event: T) => void);\n  range: ([first: T, second: T]);\n"),
        ("app.d.ts", "  more?: Cell<T>;\n  owner?: Cell<User>;\n"),
        ("app.d.ts", "export type Numbers = Page<number>;"),
        ("app.d.ts", "export declare function half(x: f64): Res<number, string>;"),
        ("app.d.ts", "export declare function ends(p: Pair<number, string>): Pair<string, number>;"),
        ("app.d.ts", "export declare function or<T>(x: Maybe<T>, d: T): T;"),
        // (`Entry` is the .zsc file's own)
        ("lib.d.ts", "export declare function entry(p: Page<number>, on: (a0: f64) => void): Entry<f64>;"),
    ] {
        assert!(dts(f).contains(want), "{f}: {want}\n{}", dts(f));
    }
    run_consumer(&d, &["model", "page"]);
}

/// tests/shape: an enum with named fields, `@tag(kind)` and `= "circle"` is the discriminated union TS code writes, in
/// the JS, the .d.ts (tests/shape/consumer.ts, checked with tsc when it is available), JSON, `==` and across to wasm.
/// The members of a union read from TS go by their names
#[test]
fn enum_shapes() {
    let d = out_dir("enum_shapes");
    for f in ["shape.zsc", "uses.zsc", "event.ts", "consumer.ts"] {
        std::fs::copy(root().join("tests/shape").join(f), d.join(f)).unwrap();
    }
    let o = zsc(&d.join("shape.zsc"), &d, &[]);
    assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
    // (another module writes and matches them by name too)
    let o = zsc(&d.join("uses.zsc"), &d, &[]);
    assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
    let out = node(&d, r#"const m = await import('./uses.js'); console.log(m.total(4), JSON.stringify(m.wider({ kind: "rect", w: 2, h: 5 })), m.width({ kind: "rect", w: 9, h: 2 }), m.width({ kind: "empty" }));"#);
    assert_eq!(out, "27 {\"kind\":\"rect\",\"w\":3,\"h\":5} 9 0\n");
    // (and in native code made of the modules together)
    let app = d.join("app");
    let o = zsc(&root().join("tests/shape/app.zsc"), &app, &["--target", "native"]);
    assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8(Command::new(&app).output().unwrap().stdout).unwrap(), "total\nwider\n");
    let dts = std::fs::read_to_string(d.join("shape.d.ts")).unwrap();
    for want in [
        r#"export type Shape = { readonly kind: "circle"; readonly r: f64 } | { readonly kind: "rect"; readonly w: f64; readonly h: f64 } | { readonly kind: "empty" };"#,
        r#"export type Color = "red" | "green";"#,
        r#"export type Msg = { readonly TAG: "Move"; readonly x: i32; readonly y: i32 } | { readonly TAG: "Say"; readonly _0: string } | { readonly TAG: "Quit" };"#,
        r#"export type Lamp = { readonly type: "On" } | { readonly type: "Off" };"#,
    ] {
        assert!(dts.contains(want), "{want}\n{dts}");
    }
    // (of numbers only: it crosses to wasm as slots, whatever its shape)
    let js = std::fs::read_to_string(d.join("shape.js")).unwrap();
    assert!(js.contains("$w.__zsc_w_area_w([\"circle\", \"rect\", \"empty\"].indexOf(__zsc_arg0.kind)"), "{js}");
    // (each value where it is written, though `x` is first in the declaration)
    let (y, x) = (js.find("= tick(a);").unwrap(), js.find("= tick((a + 1) | 0);").unwrap());
    assert!(y < x, "{js}");
    let out = node(
        &d,
        r#"
const m = await import('./shape.js');
const p = (...a) => console.log(...a.map((x) => JSON.stringify(x)));
const c = { kind: "circle", r: 3 }, r = { kind: "rect", w: 2, h: 5 }, e = { kind: "empty" };
p(m.area(c), m.area(r), m.area(e), m.grow(c), m.grow(r), m.grow(e), m.next("red"), m.toggle({ type: "On" }), m.unit());
p(m.start(1), m.show({ TAG: "Move", x: 0, y: 1 }), m.show({ TAG: "Move", x: 1, y: 4 }), m.show({ TAG: "Say", _0: "hi" }), m.show({ TAG: "Quit" }));
p(m.same(r, { h: 5, w: 2, kind: "rect" }), m.same(c, { kind: "circle", r: 4 }), m.write(r), m.read(m.write(r)), m.read('{"kind":"rect","w":1}'));
p(m.size({ type: "resize", width: 6, height: 2 }), m.swap({ type: "resize", width: 6, height: 2 }), m.swap({ type: "close", code: 1 }));
p([c, r, e].every((s) => m.area(s) === m.area_w(s)), m.grow_w(c), m.grow_w(r), m.grow_w(e), m.next_w("green"), m.toggle_w({ type: "Off" }), m.start_w(1));
"#,
    );
    assert_eq!(
        out,
        r#"9 10 0 {"kind":"circle","r":6} {"kind":"rect","w":2,"h":5} {"kind":"empty"} "green" {"type":"Off"} {"kind":"circle","r":1}
{"TAG":"Move","x":20,"y":10} "zero" "4" "hi" "quit"
true false "{\"kind\":\"rect\",\"w\":2,\"h\":5}" {"TAG":"Ok","_0":{"kind":"rect","w":2,"h":5}} {"TAG":"Err","_0":"expected a number at $.h, found nothing"}
3 {"type":"resize","height":6,"width":2} {"type":"close","code":1}
true {"kind":"circle","r":6} {"kind":"rect","w":2,"h":5} {"kind":"empty"} "red" {"type":"On"} {"TAG":"Move","x":20,"y":10}
"#
    );
    let tsc = std::env::var("TSC").unwrap_or_else(|_| "tsc".into());
    if Command::new(&tsc).arg("--version").output().is_err() {
        eprintln!("skipped tsc: no tsc (set TSC)");
        return;
    }
    std::fs::write(d.join("package.json"), "{ \"type\": \"module\" }\n").unwrap();
    let o = Command::new(&tsc)
        .current_dir(&d)
        .args(["--strict", "--noEmit", "--target", "es2022", "--module", "nodenext", "--moduleResolution", "nodenext", "consumer.ts"])
        .output()
        .unwrap();
    assert!(o.status.success(), "tsc:\n{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
}

/// tests/boundary: an exported function's `Option<T>` is `T | undefined` to TS code (consumer.ts, checked with tsc
/// when it is available), and an `Option` to the other zustscript modules
#[test]
fn options_at_the_boundary() {
    let d = out_dir("boundary");
    let from = root().join("tests/boundary");
    std::fs::copy(from.join("consumer.ts"), d.join("consumer.ts")).unwrap();
    for f in ["lib.zsc", "users.zsc"] {
        let o = zsc(&from.join(f), &d, &[]);
        assert!(o.status.success(), "{f}: {}", String::from_utf8_lossy(&o.stderr));
    }
    let js = std::fs::read_to_string(d.join("users.js")).unwrap();
    assert!(js.contains("import { half } from \"./lib.js\";"), "{js}");
    let app = d.join("app");
    let o = zsc(&from.join("app.zsc"), &app, &["--target", "native"]);
    assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8(Command::new(&app).output().unwrap().stdout).unwrap(), "3 -1 false\n");
    let dts = std::fs::read_to_string(d.join("users.d.ts")).unwrap();
    assert!(dts.contains("  readonly nick?: string | undefined;") && !dts.contains("type Option"), "{dts}");
    assert!(dts.contains("export declare function find(users: readonly User[], find?: i32 | undefined): User | undefined;"), "{dts}");
    // (the signature of `half` is read from lib.zsc: nothing to check against TS, so no checker is run)
    let o = Command::new(env!("CARGO_BIN_EXE_zsc")).env("TSRS", "/nonexistent").arg(from.join("half.zsc")).arg("-o").arg(d.join("checked")).arg("--check-externs").output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let out = node(
        &d,
        r#"
const m = await import('./users.js');
const u = [{ id: 1, nick: undefined }];
console.log(m.find(u) === u[0], m.find(u, 1) === u[0], m.find(u, 2), m.both(undefined, 3), m.both(null, 3), m.both(4, 3), await m.load(true), await m.load(false));
console.log(m.call((x) => x + 1), m.call(), m.keep$i32(3, 2), m.keep$f64(3), m.nested({ $some: true, _0: undefined }), m.quarter(8), m.quarter(6), m.quarter(3));
console.log(m.positive(2), m.positive(-1), m.or_zero(5), m.or_zero());
const ends = [3, 0].map((n) => { const g = m.asks("q"); return [g.next(), g.next(n)]; });
console.log(JSON.stringify(ends), ends[1][1].value);
"#,
    );
    assert_eq!(
        out,
        r#"true true undefined 3 3 4 x undefined
2 0 3 undefined -1 2 -1 -2
2 undefined 5 0
[[{"value":{"TAG":"Ask","_0":"q"},"done":false},{"value":3,"done":true}],[{"value":{"TAG":"Ask","_0":"q"},"done":false},{"done":true}]] undefined
"#
    );
    let tsc = std::env::var("TSC").unwrap_or_else(|_| "tsc".into());
    if Command::new(&tsc).arg("--version").output().is_err() {
        eprintln!("skipped tsc: no tsc (set TSC)");
        return;
    }
    std::fs::write(d.join("package.json"), "{ \"type\": \"module\" }\n").unwrap();
    let o = Command::new(&tsc)
        .current_dir(&d)
        .args(["--strict", "--noEmit", "--target", "es2022", "--module", "nodenext", "--moduleResolution", "nodenext", "consumer.ts"])
        .output()
        .unwrap();
    assert!(o.status.success(), "tsc:\n{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
}

/// tests/option_repr: an `Option<T>` is `T | undefined` wherever it is, and `Some` of what may be `undefined` is in a box
#[test]
fn options_are_the_value_or_undefined() {
    let d = out_dir("option-repr");
    std::fs::create_dir_all(d.join("js")).unwrap();
    let from = root().join("tests/option_repr");
    std::fs::copy(from.join("js.mjs"), d.join("js.mjs")).unwrap();
    for (f, out, flags) in [("lib.zsc", d.clone(), &[][..]), ("wasm.zsc", d.clone(), &[]), ("wasm.zsc", d.join("js"), &["--all-js"])] {
        let o = compare_build(&from.join(f), &out, flags);
        assert!(o.status.success(), "{f}: {}", String::from_utf8_lossy(&o.stderr));
    }
    let dts = std::fs::read_to_string(d.join("lib.d.ts")).unwrap();
    for want in [
        "  readonly nick?: string | undefined;",
        "  readonly oo?: { readonly $some: true; readonly _0: undefined } | i32 | undefined;",
        "  readonly u?: { readonly $some: true; readonly _0: undefined } | undefined;",
        "  readonly xs: readonly (i32 | undefined)[];",
        "export declare function cb(f: (a0: i32 | undefined) => i32 | undefined): i32 | undefined;",
    ] {
        assert!(dts.contains(want), "{want}\n{dts}");
    }
    let o = Command::new("node").arg(from.join("driver.mjs")).arg(&d).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}

/// tests/optional_fields: `note?: T` is an `Option<T>` a record literal and a JSX element may leave out, and that takes
/// a `T` as it is, in JS, in wasm and in native code of two modules
#[test]
fn optional_fields() {
    let d = out_dir("optional-fields");
    std::fs::create_dir_all(d.join("js")).unwrap();
    let from = root().join("tests/optional_fields");
    for f in ["user.ts", "consumer.ts"] {
        std::fs::copy(from.join(f), d.join(f)).unwrap();
    }
    for (f, out, flags) in [("todo.zsc", d.clone(), &[][..]), ("wasm.zsc", d.clone(), &[]), ("wasm.zsc", d.join("js"), &["--all-js"]), ("app.zsc", d.join("app"), &["--target", "native"])] {
        let o = compare_build(&from.join(f), &out, flags);
        assert!(o.status.success(), "{f}: {}", String::from_utf8_lossy(&o.stderr));
    }
    let o = Command::new("node").arg(from.join("driver.mjs")).arg(&d).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8(Command::new(d.join("app")).output().unwrap().stdout).unwrap(), "- two two 3 -1 l\n");
    let out = node(&d, "const m = await import('./todo.js'); const { render } = await import('react/jsx-runtime'); console.log(render(m.List()));");
    assert_eq!(out, "<ul><li>t1: none</li><li>t2: two</li><li>full: n</li></ul>\n");
    let tsc = std::env::var("TSC").unwrap_or_else(|_| "tsc".into());
    if Command::new(&tsc).arg("--version").output().is_err() {
        eprintln!("skipped tsc: no tsc (set TSC)");
        return;
    }
    let o = Command::new(&tsc)
        .current_dir(&d)
        .args(["--strict", "--noEmit", "--skipLibCheck", "--target", "es2022", "--module", "nodenext", "--moduleResolution", "nodenext", "consumer.ts"])
        .output()
        .unwrap();
    assert!(o.status.success(), "tsc:\n{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
}

/// tests/records: records without a name, as values and as types, in JS, in wasm and in a native program, from another
/// module, in JSX, and what TS sees of them
#[test]
fn anonymous_records() {
    let d = out_dir("records");
    std::fs::create_dir_all(d.join("js")).unwrap();
    let from = root().join("tests/records");
    std::fs::copy(from.join("consumer.ts"), d.join("consumer.ts")).unwrap();
    // (`--all-js` is given a copy of its file)
    std::fs::copy(from.join("shapes.zsc"), d.join("js/shapes.zsc")).unwrap();
    for (f, out, flags) in [
        ("main.zsc", d.clone(), &[][..]),
        ("shapes.zsc", d.clone(), &[]),
        ("params.zsc", d.clone(), &[]),
        ("wasm.zsc", d.clone(), &[]),
        ("ui.zsc", d.clone(), &[]),
        ("main.zsc", d.join("js"), &["--all-js"]),
        ("shapes.zsc", d.join("js"), &["--all-js"]),
        ("params.zsc", d.join("js"), &["--all-js"]),
        ("wasm.zsc", d.join("js"), &["--all-js"]),
        ("native/app.zsc", d.join("app"), &["--target", "native"]),
    ] {
        let o = compare_build(&from.join(f), &out, flags);
        assert!(o.status.success(), "{f}: {}", String::from_utf8_lossy(&o.stderr));
    }
    for out in [d.clone(), d.join("js")] {
        let o = Command::new("node").arg(from.join("run.mjs")).arg(&out).output().unwrap();
        assert!(o.status.success(), "{}: {}", out.display(), String::from_utf8_lossy(&o.stderr));
    }
    assert_eq!(String::from_utf8(Command::new(d.join("app")).output().unwrap().stdout).unwrap(), "k3 1k3 mz 12s 12 k\n2/3 1 ann 62\n");
    let js = std::fs::read_to_string(d.join("ui.js")).unwrap();
    assert!(js.contains("note: \"n\"") && js.contains("title: { a: p.text }.a"), "{js}");
    assert!(js.contains("style: { color, padding: 4 }"), "{js}");
    assert!(js.contains("style: { color }"), "{js}");
    // a component's parameter is `props`, another function's `arg0`; a closure's pattern is in the parameter's place
    assert!(js.contains("function Row(props) {\n  const { todo: { title }, onPick, n } = props;"), "{js}");
    let js = std::fs::read_to_string(d.join("params.js")).unwrap();
    assert!(js.contains("function title_of(arg0) {\n  const { title } = arg0;"), "{js}");
    assert!(js.contains(".map(({ id }) => id)") && js.contains(".map(([n, s]) => "), "{js}");
    let dts = std::fs::read_to_string(d.join("params.d.ts")).unwrap();
    assert!(dts.contains("add(arg0: Pt, arg1: readonly [i32, i32], n: i32): i32;"), "{dts}");
    let dts = std::fs::read_to_string(d.join("shapes.d.ts")).unwrap();
    assert!(dts.contains("count(xs: readonly boolean[]): { readonly done: i32; readonly total: i32 };"), "{dts}");
    let tsc = std::env::var("TSC").unwrap_or_else(|_| "tsc".into());
    if Command::new(&tsc).arg("--version").output().is_err() {
        eprintln!("skipped tsc: no tsc (set TSC)");
        return;
    }
    let o = Command::new(&tsc)
        .current_dir(&d)
        .args(["--strict", "--noEmit", "--skipLibCheck", "--target", "es2022", "--module", "nodenext", "--moduleResolution", "nodenext", "consumer.ts"])
        .output()
        .unwrap();
    assert!(o.status.success(), "tsc:\n{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
}

/// tests/aliases: `type OnPick = (id: Id, name: String) => ()` is another name for the type, in JS, in wasm and in a
/// native program, from another module (which may have one of the same name), in JSX, and in the `.d.ts`
#[test]
fn aliases_and_function_types() {
    let d = out_dir("aliases");
    std::fs::create_dir_all(d.join("js")).unwrap();
    let from = root().join("tests/aliases");
    std::fs::copy(from.join("consumer.ts"), d.join("consumer.ts")).unwrap();
    // (`--all-js` is given a copy of its file)
    std::fs::copy(from.join("lib.zsc"), d.join("js/lib.zsc")).unwrap();
    for (f, out, flags) in [
        ("lib.zsc", d.clone(), &[][..]),
        ("main.zsc", d.clone(), &[]),
        ("wasm.zsc", d.clone(), &[]),
        ("ui.zsc", d.clone(), &[]),
        ("lib.zsc", d.join("js"), &["--all-js"]),
        ("main.zsc", d.join("js"), &["--all-js"]),
        ("wasm.zsc", d.join("js"), &["--all-js"]),
        ("native/main.zsc", d.join("app"), &["--target", "native"]),
    ] {
        let o = compare_build(&from.join(f), &out, flags);
        assert!(o.status.success(), "{f}: {}", String::from_utf8_lossy(&o.stderr));
    }
    for out in [d.clone(), d.join("js")] {
        let o = Command::new("node").arg(from.join("run.mjs")).arg(&out).output().unwrap();
        assert!(o.status.success(), "{}: {}", out.display(), String::from_utf8_lossy(&o.stderr));
    }
    let o = Command::new(d.join("app")).output().unwrap();
    assert!(o.status.success(), "app: {}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8(o.stdout).unwrap(), "3 3 5 4 -1 6 5 0\n");
    let dts = |f: &str| std::fs::read_to_string(d.join(f)).unwrap();
    for (f, want) in [
        ("lib.d.ts", "export type OnPick = (id: Id, name: string) => void;"),
        ("lib.d.ts", "export type Handler<E> = (event: E) => string | undefined;"),
        ("lib.d.ts", "export type Entry = Pair<string, Id>;"),
        ("lib.d.ts", "  readonly onPick?: OnPick | undefined;"),
        ("lib.d.ts", "export declare function entries(ts: readonly Todo[]): readonly Entry[];"),
        ("main.d.ts", "import type { Handler, Id, OnPick, Todo } from \"./lib.js\";"),
        ("main.d.ts", "export type Kids = readonly Tree[];"),
        ("main.d.ts", "export type Step = (n: i32) => (m: i32) => i32;"),
        ("main.d.ts", "{ readonly TAG: \"Go\"; readonly _0: Handler<string>; readonly _1: Id };"),
        ("main.d.ts", "export declare function picked(on: OnPick, ids: readonly Id[]): void;"),
        ("main.d.ts", "export declare function handled<E>(h: Handler<E>, e: E): Maybe;"),
        ("main.d.ts", "inner(x?: { readonly $some: true; readonly _0: undefined } | i32 | undefined): Opt<i32>;"),
        ("main.d.ts", "export declare function later(f: () => Id): Promise<Env>;"),
        ("main.d.ts", "export declare function parens(x: i32, f: (a0: i32) => i32): i32;"),
        ("main.d.ts", "export declare function one_of(p: readonly [i32]): i32;"),
        ("ui.d.ts", "List(props: { readonly initial: Id; readonly todos: readonly Todo[] }): $ReactElement;"),
    ] {
        assert!(dts(f).contains(want), "{f}: {want}\n{}", dts(f));
    }
    let tsc = std::env::var("TSC").unwrap_or_else(|_| "tsc".into());
    if Command::new(&tsc).arg("--version").output().is_err() {
        eprintln!("skipped tsc: no tsc (set TSC)");
        return;
    }
    let o = Command::new(&tsc)
        .current_dir(&d)
        .args(["--strict", "--noEmit", "--skipLibCheck", "--target", "es2022", "--module", "nodenext", "--moduleResolution", "nodenext", "consumer.ts"])
        .output()
        .unwrap();
    assert!(o.status.success(), "tsc:\n{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
}

/// `{ x }` is a block. Where a value is written, it was likely meant as a record
#[test]
fn a_block_of_one_name_is_warned_of() {
    let d = out_dir("record-block");
    let f = d.join("w.zsc");
    let build = |src: &str| {
        std::fs::write(&f, src).unwrap();
        let o = zsc(&f, &d, &[]);
        assert!(o.status.success(), "{src}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stderr).unwrap()
    };
    let e = build("export fn g(x: i32) -> i32 { let y = { x }; y }");
    assert!(e.contains("a block with only `x` is `x`: write `x`, or `{ x, }` for a record"), "{e}");
    // (with the error it leads to)
    std::fs::write(&f, "fn k(r: { x: i32 }) -> i32 { r.x }\nexport fn g(x: i32) -> i32 { k({ x }) }").unwrap();
    let e = String::from_utf8(zsc(&f, &d, &[]).stderr).unwrap();
    assert!(e.contains("warning: a block with only `x`") && e.contains("expected { x: i32 }, found i32"), "{e}");
    for src in ["export fn g(x: i32) -> i32 { if x > 0 { x } else { x } }", "export fn g(x: i32) -> { x: i32 } { let y = { x, }; y }"] {
        let e = build(src);
        assert!(!e.contains("warning"), "{e}");
    }
}

/// tests/modules: app.zsc imports types, functions, an `@wasm fn` and a component from shapes.zsc. Each module is
/// compiled on its own into one directory; the JS imports `./shapes.js`, the .d.ts imports its types, and TS code
/// passes a type of one module to the other (tests/modules/consumer.ts, checked with tsc when it is available)
#[test]
fn modules_import_types_and_functions() {
    let d = out_dir("modules");
    let m = root().join("tests/modules");
    for f in ["shapes.zsc", "app.zsc"] {
        let o = zsc(&m.join(f), &d, &[]);
        assert!(o.status.success(), "{f}: {}", String::from_utf8_lossy(&o.stderr));
    }
    let js = std::fs::read_to_string(d.join("app.js")).unwrap();
    assert!(js.contains("import { Badge, area, first, twice } from \"./shapes.js\";"), "{js}");
    let dts = std::fs::read_to_string(d.join("app.d.ts")).unwrap();
    assert!(dts.contains("import type { Labeled, Shape } from \"./shapes.js\";"), "{dts}");
    assert!(!dts.contains("interface Labeled"), "{dts}");
    let out = node(&d, "const m = await import('./app.js'); const { render } = await import('react/jsx-runtime'); console.log(m.demo(), render(m.view({ label: 'x', shape: { TAG: 'Circle', _0: { x: 0, y: 0 }, _1: 1 } })));");
    assert_eq!(out, "9 3 none 42 c <span>x</span>\n");

    // what cannot be imported, and a cycle
    let errs = d.join("errs.zsc");
    for (src, want) in [
        ("import { helper } from \"./shapes.zsc\";", "does not export `helper` (write `export fn helper` there)"),
        ("import { nothing } from \"./shapes.zsc\";", "declares no type or function `nothing`"),
        ("import type { area } from \"./shapes.zsc\";", "`area` is a function: `import { area } from"),
        ("import { area } from \"./shapes.ts\";", "shapes.ts: "),
        ("import { a } from \"./cycle_a.zsc\";", "an import cycle"),
        (include_str!("modules/wasm_calls_import.zsc"), "calling `area` (imported from another module, so it is JS here)"),
    ] {
        std::fs::write(&errs, src).unwrap();
        for f in ["shapes.zsc", "cycle_a.zsc", "cycle_b.zsc"] {
            std::fs::copy(m.join(f), d.join(f)).unwrap();
        }
        let o = zsc(&errs, &d.join("errs-out"), &[]);
        let e = String::from_utf8_lossy(&o.stderr);
        assert!(!o.status.success() && e.contains(want), "{src}: {e}");
    }

    let tsc = std::env::var("TSC").unwrap_or_else(|_| "tsc".into());
    if Command::new(&tsc).arg("--version").output().is_err() {
        eprintln!("skipped tsc: no tsc (set TSC)");
        return;
    }
    std::fs::copy(m.join("consumer.ts"), d.join("consumer.ts")).unwrap();
    std::fs::write(d.join("package.json"), "{ \"type\": \"module\" }\n").unwrap();
    let o = Command::new(&tsc)
        .current_dir(&d)
        .args(["--strict", "--noEmit", "--skipLibCheck", "--target", "es2022", "--module", "nodenext", "--moduleResolution", "nodenext", "consumer.ts"])
        .output()
        .unwrap();
    assert!(o.status.success(), "tsc:\n{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
}

/// tests/modules: a type two modules import comes in once (by the file that defines it), a type of a module in
/// another directory is imported from that module's JS as seen from the importer, a lowercase type comes in with the
/// function that uses it, an imported component takes a generic record of props, and a component whose JS has
/// another name is written by that name
/// an imported `async fn` gives its callers a Promise; a match whose nested patterns cover every value needs no `_`;
/// `\u{..}` in strings and templates
#[test]
fn modules_async_patterns_escapes() {
    let d = out_dir("modules_async");
    for f in ["asynclib", "asyncmain"] {
        let o = zsc(&root().join(format!("tests/modules/{f}.zsc")), &d, &[]);
        assert!(o.status.success(), "{f}: {}", String::from_utf8_lossy(&o.stderr));
    }
    let out = node(&d, "const m = await import('./asyncmain.js'); console.log(JSON.stringify(await m.run()));");
    assert_eq!(out, "{\"TAG\":\"Ok\",\"_0\":\"6 not positive 4,-1,0,3,-1,-2,3 tff_ \u{1F600}\u{e9}\"}\n");
    let dts = std::fs::read_to_string(d.join("asyncmain.d.ts")).unwrap();
    assert!(dts.contains("export declare function run(): Promise<Result<string, string>>;"), "{dts}");
}

#[test]
fn modules_diamond_and_directories() {
    let d = out_dir("modules_diamond");
    let m = root().join("tests/modules");
    for (f, o) in [("common.zsc", "."), ("left.zsc", "."), ("lib/leaf.zsc", "lib"), ("lib/mid.zsc", "lib"), ("diamond.zsc", ".")] {
        let o = zsc(&m.join(f), &d.join(o), &[]);
        assert!(o.status.success(), "{f}: {}", String::from_utf8_lossy(&o.stderr));
    }
    let dts = std::fs::read_to_string(d.join("diamond.d.ts")).unwrap();
    assert!(dts.contains("import type { Leaf } from \"./lib/leaf.js\";"), "{dts}");
    let out = node(&d, "const m = await import('./diamond.js'); const { render } = await import('react/jsx-runtime'); console.log(m.both(), JSON.stringify(m.leaf(7)), render(m.view()));");
    assert_eq!(out, "6 {\"v\":7} <b>hi</b>\n");

    // (a bare file name, compiled from its own directory: the importer's directory is the current one)
    let o = Command::new(env!("CARGO_BIN_EXE_zsc")).current_dir(&m).arg("diamond.zsc").arg("-o").arg(d.join("bare")).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let dts = std::fs::read_to_string(d.join("bare/diamond.d.ts")).unwrap();
    assert!(dts.contains("import type { Leaf } from \"./lib/leaf.js\";"), "{dts}");
    // (a TS type that comes in with a function of another module, and by an `import type` of its own: one type)
    for f in ["tsuser.zsc", "tsboth.zsc"] {
        let o = zsc(&m.join(f), &d.join("ts"), &[]);
        assert!(o.status.success(), "{f}: {}", String::from_utf8_lossy(&o.stderr));
    }

    let src = d.join("named.zsc");
    std::fs::write(&src, "type P = { label: String }\nextern \"react\" fn Fancy(props: P) -> Jsx = \"UI.Badge\";\nexport fn v() -> Jsx { <Fancy label=\"x\" /> }\n").unwrap();
    let o = zsc(&src, &d.join("named"), &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let js = std::fs::read_to_string(d.join("named/named.js")).unwrap();
    assert!(js.contains("import { UI } from \"react\";") && js.contains("_jsx(UI.Badge, { label: \"x\" })"), "{js}");
}

/// tests/async.zsc: `async fn`, `await` and `async` closures are JS's, and the .d.ts gives Promises. An `await` in a
/// block that is a function in JS (a `match` in an operand) makes it an awaited async one
#[test]
fn async_await() {
    let d = out_dir("async");
    let o = zsc(&root().join("tests/async.zsc"), &d, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let js = std::fs::read_to_string(d.join("async.js")).unwrap();
    assert!(js.contains("export async function titles(ids) {") && js.contains("return async (id) => prefix + (await fetch_title(id));"), "{js}");
    assert!(js.contains("\"<\" + ((await (async () => {"), "{js}");
    let dts = std::fs::read_to_string(d.join("async.d.ts")).unwrap();
    assert!(dts.contains("export declare function titles(ids: readonly i32[]): Promise<readonly string[]>;"), "{dts}");
    assert!(dts.contains("export declare function loader(prefix: string): (a0: i32) => Promise<string>;"), "{dts}");
    let out = node(&d, "globalThis.delay = (ms, v) => new Promise((r) => setTimeout(() => r(v), ms)); globalThis.isPromise = (p) => p instanceof Promise; const m = await import('./async.js'); console.log(await m.run()); console.log(await m.kept(3));");
    // (`kept`: a Promise a match gives stays a Promise through the awaited function, which boxes it)
    assert_eq!(out, "> title 3 | title 1,title 2 | many: title 5! | one! | title 7 | <zero><title 4>\npromise title 9 2\n");
    assert!(js.contains("return [$t1];") && js.contains("})())[0])"), "{js}");
}

/// tests/js_inplace.zsc: the JS layer appends in place only onto a local array no one else can see, so every
/// result is what the copying push gives
#[test]
fn js_push_in_place() {
    let d = out_dir("js_inplace");
    let o = zsc(&root().join("tests/js_inplace.zsc"), &d, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let out = node(&d, "const m = await import('./js_inplace.js'); const xs = [1]; const r = m.from_param(xs); console.log(JSON.stringify([m.ramp(5), m.aliased(), [r, xs.length], m.iterate_and_grow(), m.stored(), m.other_local(), m.concat_and_short(), m.compare_with_push(), m.push_arg_assigns(), m.jsx_alias(), m.computed_callee(), m.jsx_key().key, m.handler_twice(), m.handler_alternatives()]))");
    assert_eq!(out, "[5,12,[2,1],4,114,13,31,false,2,1,1,1,4,1]\n");
    // == by content compares the declared fields only, so it is symmetric: a value from TS may carry more
    let out = node(&d, "const m = await import('./js_inplace.js'); const a = { x: 1, name: 'a' }, b = { x: 1, name: 'a', extra: 2 }; console.log(JSON.stringify([m.same_p(a, b), m.same_p(b, a), m.same_p(a, { x: 2, name: 'a' })]))");
    assert_eq!(out, "[true,true,false]\n");
    let js = std::fs::read_to_string(d.join("js_inplace.js")).unwrap();
    // in place exactly where no one else can see the array: the loop's accumulator, a local made by a copying
    // push, and a concat onto a fresh literal (up to `arg_reads`, the changes beyond the last use)
    let (first, js) = js.split_at(js.find("export function arg_reads").unwrap());
    assert_eq!(first.matches(".push(").count(), 2, "{first}");
    let (rest, js) = (js, first);
    assert!(js.contains("acc = (acc.push(i), acc);") && js.contains("b = (b.push(3), b);") && js.contains("a = $append(a, [2, 3]);"), "{js}");
    // the results are the copying change's: an argument that reads the array, a fold's accumulator, a field
    let out = node(
        &d,
        "const m = await import('./js_inplace.js'); const p = { items: [1, 2], other: [], n: 0 }, xs = [1, 2, -3, 4]; \
         console.log(JSON.stringify([m.arg_reads(), m.fold_acc(xs), m.chain_reads(), m.fold_from(xs), m.fold_captured(), m.fold_kept(), m.field_push()])); \
         console.log(JSON.stringify([m.field_kept(), m.field_siblings(), m.field_param(p), p.items, m.tuple_acc(xs), m.held(), m.counts(['a', 'b', 'a']), m.arm_assigns(), xs])); \
         console.log(JSON.stringify([m.left_chain(), m.left_field(), m.left_last()]))",
    );
    assert_eq!(out, "[[1,2,4,7,14],[1,10,2,20,4,40],[5,1,1],84,[0,1,2],[1,2,3],2474]\n[[1,2,3],[1,4,2],32,[1,2],2222,22,[2,1,2,1,2,3],[1,5],[1,2,-3,4]]\n[[5],{\"items\":[5],\"n\":0},[5]]\n");
    for inplace in [
        "row = (row.push(",
        "x < 0 ? acc : ($append((acc.push(x), acc), [Math.imul(x, 10)]))",
        "s = { ...s, items: (s.items.push((i + s.items.length) | 0), s.items), n: (s.n + 1) | 0 };",
        "[(p[0].push(x), p[0]), p[1]]",
        "(m, w) => m.set(w, ",
        "by: c.by.set(",
    ] {
        assert!(rest.contains(inplace), "{inplace}: {rest}");
    }
    // ... and no other: `seen.push(a)` is the one more
    assert_eq!(rest.matches(".push(").count(), 6, "{rest}");
}

/// examples/kernels.zsc: the `@simd` kernels (v128, a module zsc writes), the same functions through zustc
/// (`--no-simd`) and as JS (`--all-js`) agree: exactly for `map` and i32 sums, to 12 digits for f64 sums (the lanes
/// regroup them)
#[test]
fn kernels_simd_nosimd_js_agree() {
    let src = root().join("examples/kernels.zsc");
    let mut outs = vec![];
    for (name, flags) in [("kernels-simd", &[][..]), ("kernels-nosimd", &["--no-simd"][..]), ("kernels-js", &["--all-js"][..])] {
        let d = out_dir(name);
        let o = zsc(&src, &d, flags);
        assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(d.join("kernels.simd.wasm").exists(), flags.is_empty());
        let r = Command::new("node").arg(root().join("tests/kernels_driver.mjs")).arg(d.join("kernels.js")).output().unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        outs.push(String::from_utf8(r.stdout).unwrap());
    }
    assert_eq!(outs[0], outs[2], "@simd and JS differ");
    assert_eq!(outs[1], outs[2], "--no-simd and JS differ");
    assert!(outs[0].contains("axpy_exact true"));
    assert!(outs[0].contains("isum [-290105161,-2147483639]"));
}

/// The guideline: i64 arithmetic in the JS layer is a warning (BigInt); in a @wasm fn it is not
#[test]
fn i64_in_js_warns() {
    let o = zsc(&root().join("examples/basics.zsc"), &out_dir("warn-basics"), &[]);
    assert!(o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("warning: i64 arithmetic in the JS layer runs on BigInt"));
    let o = zsc(&root().join("examples/numeric.zsc"), &out_dir("warn-numeric"), &[]);
    assert!(!String::from_utf8_lossy(&o.stderr).contains("warning"), "{}", String::from_utf8_lossy(&o.stderr));
}

/// examples/ml.zsc: f32 kernels on F32Array (f32x4), @simd(relaxed) (fused multiply-add, relaxed max) and a
/// matrix-vector product with row offsets agree across @simd, --no-simd and --all-js (sums to 5 digits)
#[test]
fn ml_kernels_agree() {
    let src = root().join("examples/ml.zsc");
    let mut outs = vec![];
    for (name, flags) in [("ml-simd", &[][..]), ("ml-nosimd", &["--no-simd"][..]), ("ml-js", &["--all-js"][..])] {
        let d = out_dir(name);
        let o = zsc(&src, &d, flags);
        assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
        let r = Command::new("node").arg(root().join("tests/ml_driver.mjs")).arg(d.join("ml.js")).output().unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        outs.push(String::from_utf8(r.stdout).unwrap());
    }
    assert_eq!(outs[0], outs[2], "@simd and JS differ");
    assert_eq!(outs[1], outs[2], "--no-simd and JS differ");
    assert!(outs[0].contains("dense_is_f32array true"));
    assert!(outs[0].contains("relu [0,0.5,0,2,0,7,0.125]"));
    assert!(outs[0].contains("bounds_error true"));
}

/// The review of mizchi/zust#31: match bindings that shadow the subject, shadowing and nested blocks, a lone
/// match arm, a range's end read once, precedence after a call, a callback evaluated once, a generated temporary
/// named like a parameter (@wasm), ReactElement imported for a record's Jsx field
#[test]
fn regressions() {
    let d = build("regress");
    let out = node(
        &d,
        r#"
const m = await import('./regress.js');
console.log(m.unwrap_or(4, 0), m.unwrap_or(undefined, 9));
console.log(m.shadow(), m.only("One"), m.range_end_once(), m.prec(-1, 2, 3));
console.log(m.add_all([1, 2]).join(","), m.push_v([1, 2], 3).join(","));
console.log(m.shadow_fn(), m.prec_str(3), m.push_zs([1], 2).join(","), m.re({ value: 5 }));
console.log(m.zs_inj(5, 2), m.kw_inj(7, 3), JSON.stringify(m.kw_rec({ async_: 1, move: 2 })));
console.log(m.many_ops(100000), m.own_ops(), m.nested_k(), m.proto_op());
console.log(m.gen_after_k(100000), m.gen_outer_op(100000), m.gen_plus_one(100000));
try { m.resume_twice(); } catch (e) { console.log(e.message); }
const g = m.leaks_far(), y = g.next();
console.log(JSON.stringify(y.value), JSON.stringify(g.next(41)), m.handles_far(), m.paren_str());
"#,
    );
    assert_eq!(out, "4 9\n12 1 3 9\n2,3 1,2,3\n7 6 1,2 5\n3 4 {\"async_\":2,\"move\":1}\n99999 42 101 7\n99999 199999 100000\nzustscript: a continuation was resumed twice\n{\"TAG\":\"FarOp\"} {\"value\":42,\"done\":true} 42 ()!\n");
    let dts = std::fs::read_to_string(d.join("regress.d.ts")).unwrap();
    assert!(dts.contains("import type { ReactElement as $ReactElement } from \"react\";"), "{dts}");
    assert!(dts.contains("export interface ReactElement {"), "{dts}");
}

/// A `.d.ts` without a Jsx type imports no ReactElement, even when a name in it contains `$ReactElement`
/// (a type parameter named ReactElement makes the specialization `f$i32$ReactElement`)
#[test]
fn no_jsx_no_react_import() {
    let d = out_dir("no_jsx");
    let src = d.join("nojsx.zsc");
    std::fs::write(&src, "export fn f<T: Num, ReactElement>(x: T) -> T { x }\nexport fn g(x: i32) -> i32 { f(x) }\n").unwrap();
    let o = zsc(&src, &d, &[]);
    assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
    let dts = std::fs::read_to_string(d.join("nojsx.d.ts")).unwrap();
    assert!(!dts.contains("import type"), "{dts}");
}

/// `--check-externs`: each extern's TS declaration is checked against its zustscript signature with tsrs (the
/// `TSRS` variable, or `tsrs` on PATH; skipped otherwise). app.zsc's `useState` fits the react stand-in's
/// declaration; tests/externs/bad.zsc gives the setter the wrong type, and the error points at that extern.
#[test]
fn externs_match_ts() {
    let tsrs = std::env::var("TSRS").unwrap_or_else(|_| "tsrs".into());
    if Command::new(&tsrs).arg("--version").output().is_err() {
        eprintln!("skipped: no tsrs (set TSRS)");
        return;
    }
    let d = out_dir("externs");
    let o = zsc(&root().join("examples/app.zsc"), &d, &["--check-externs"]);
    assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
    assert!(String::from_utf8_lossy(&o.stderr).contains("externs match their TS declarations (1 checked with tsrs)"));
    let o = zsc(&root().join("tests/externs/bad.zsc"), &d, &["--check-externs"]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(!o.status.success(), "{err}");
    assert!(err.contains("the TS declaration of `useState` does not fit this signature"), "{err}");
    assert!(err.contains("bad.zsc:2:1"), "{err}");
    assert!(!err.contains("`log`"), "console.log fits: {err}");
    // a record type (the TS side returns plain numbers) and a dotted extern (`api.read`) both check
    std::fs::write(d.join("lib.d.ts"), "export declare function point(): { x: number; y: number };\nexport declare const api: { read(): string };\n").unwrap();
    std::fs::write(d.join("lib.js"), "export const point = () => ({ x: 1, y: 2 });\nexport const api = { read: () => \"r\" };\n").unwrap();
    let o = zsc(&root().join("tests/externs/named.zsc"), &d, &["--check-externs"]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success() && err.contains("(2 checked with tsrs)"), "{err}");
    // a record's Jsx field, reached only by expanding the record: ReactElement is still imported
    std::fs::write(d.join("lib.d.ts"), "import type { ReactElement } from \"react\";\nexport declare function view(): { title: string; body: ReactElement };\n").unwrap();
    let o = zsc(&root().join("tests/externs/jsx.zsc"), &d, &["--check-externs"]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success() && err.contains("(1 checked with tsrs)"), "{err}");
}

#[test]
fn runtime_name_collisions() {
    // the shared runtime and a module named `zsc-runtime` never overwrite each other in one directory
    let d = out_dir("runtime_names");
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let src = d.join("zsc-runtime.zsc");
    std::fs::write(&src, "export fn one() -> i32 { 1 }\n").unwrap();
    let o = zsc(&src, &d, &[]);
    assert!(!o.status.success(), "a module named like the runtime is refused in shared mode");
    assert!(zsc(&root().join("examples/basics.zsc"), &d, &[]).status.success());
    let rt = std::fs::read_to_string(d.join("zsc-runtime.js")).unwrap();
    let o = zsc(&src, &d, &["--inline-runtime"]);
    assert!(!o.status.success(), "an inline `zsc-runtime` must not overwrite the shared runtime");
    assert_eq!(std::fs::read_to_string(d.join("zsc-runtime.js")).unwrap(), rt);
    // in its own directory, the inline build works; a shared build into that directory is then refused
    let e = d.join("inline");
    assert!(zsc(&src, &e, &["--inline-runtime"]).status.success());
    let o = zsc(&root().join("examples/basics.zsc"), &e, &[]);
    assert!(!o.status.success(), "the shared runtime must not overwrite a module named like it");
    assert!(std::fs::read_to_string(e.join("zsc-runtime.js")).unwrap().contains("function one"));
}

#[test]
fn rust_source_for_plain_functions() {
    let d = out_dir("plain-rust");
    let src = d.join("math.zsc");
    std::fs::write(&src, "type Reading = { value: i32 }\nfn twice(n: i32) -> i32 { n + n }\nexport fn total(xs: Array<Reading>) -> i32 { xs.fold(0, (s, x) => s + twice(x.value)) }").unwrap();
    let out = zsc(&src, &d, &["--emit-rust", "--zustc", "unused-zustc"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(!d.join("math.js").exists() && !d.join("math.wasm").exists());
    let driver = d.join("driver.rs");
    std::fs::write(&driver, "mod math; fn main() { assert_eq!(math::zs_total(&[math::ZsReading { value: 21 }]), 42); }").unwrap();
    let binary = d.join("run");
    let build = Command::new("rustc").arg("--edition=2024").arg(driver).arg("-o").arg(&binary).output().unwrap();
    assert!(build.status.success(), "{}", String::from_utf8_lossy(&build.stderr));
    assert!(Command::new(binary).status().unwrap().success());
}

#[test]
fn wasm_can_call_a_rust_compatible_plain_helper() {
    let d = out_dir("plain-helper");
    let src = d.join("mixed.zsc");
    std::fs::write(&src, "fn helper(n: i32) -> i32 { n + 1 }\n@wasm export fn calc(n: i32) -> i32 { helper(n) }\nexport fn twice(n: i32) -> i32 { calc(n) * 2 }").unwrap();
    let out = zsc(&src, &d, &[]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(node(&d, "const m = await import('./mixed.js'); console.log(m.twice(20));"), "42\n");
}

#[test]
fn wasm_requires_rust_even_for_unused_functions() {
    let d = out_dir("rust-required");
    let src = d.join("require.zsc");
    std::fs::write(&src, "@wasm fn only_rust() -> i32 { 1 }").unwrap();
    let js = zsc(&src, &d, &["--all-js"]);
    assert!(!js.status.success());
    assert!(String::from_utf8_lossy(&js.stderr).contains("requires the Rust backend"));
    assert!(!d.join("require.js").exists());
    std::fs::write(&src, "extern fn host(x: i32) -> i32 = \"host\";\nfn h(x: i32) -> i32 { host(x) }\n@wasm fn unused(x: i32) -> i32 { h(x) }").unwrap();
    for flags in [&[][..], &["--emit-rust"][..]] {
        let bad = zsc(&src, &d, flags);
        assert!(!bad.status.success());
        assert!(String::from_utf8_lossy(&bad.stderr).contains("calling `host`"));
    }
}

/// tests/options.zsc: the prelude's `Option` / `Result` (not declared), `?` (in a call's arguments after one
/// evaluated first, in a branch, a loop, a closure), `if let`, and the methods. The `.d.ts` declares the prelude's
/// types the exports use
#[test]
fn options_and_try() {
    let d = out_dir("options");
    let o = zsc(&root().join("tests/options.zsc"), &d, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let out = node(&d, "globalThis.note = (s) => console.log('note', s); const m = await import('./options.js'); console.log(m.run()); console.log(JSON.stringify([m.lookup([{ id: 1, title: 'a' }], 1), m.lookup([], 1), m.parse_draft({ title: '', body: '' })]));");
    assert_eq!(
        out,
        "note eval left\nnote eval left\nok 3 write; title is empty; title is longer than 8; left:one+two; none; <ONE|two>; none; 3; item is empty; true,false; 2; title is empty; three,one; none; one (computed) true true MISSING [title is empty] true true; two\n\
         [{\"id\":1,\"title\":\"a\"},null,{\"TAG\":\"Err\",\"_0\":{\"TAG\":\"Empty\",\"_0\":\"title\"}}]\n"
    );
    // (the callee before the arguments; a local read before a later operand assigns it; an operand that only looks
    // like a string literal; a receiver written once; a range's bounds in order)
    let out = node(&d, "const log = []; globalThis.note = (s) => log.push(s); const m = await import('./options.js'); console.log(m.orders()); console.log(log.join(' ')); console.log(JSON.stringify([await m.async_tail({ TAG: 'Ok', _0: 2 }), await m.async_tail({ TAG: 'Ok', _0: -1 }), await m.async_tail({ TAG: 'Err', _0: 'early' })]));");
    assert_eq!(
        out,
        "2 1,3 <cat>1 1 3 3 3 true 1 4 6 | none | none\n\
         eval cat arg arg arg callee arg eval cat arg arg arg callee eval cat arg\n\
         [{\"TAG\":\"Ok\",\"_0\":4},{\"TAG\":\"Err\",\"_0\":\"not positive\"},{\"TAG\":\"Err\",\"_0\":\"early\"}]\n"
    );
    let out = node(&d, "const log = []; globalThis.note = (s) => log.push(s); const m = await import('./options.js'); console.log(JSON.stringify([m.ranged(true), m.ranged(false)]), log.join(' '));");
    assert_eq!(out, "[\"0,3,6\",null] bound 0 bound 3 mapper bound 0 bound 3 mapper\n");
    let js = std::fs::read_to_string(d.join("options.js")).unwrap();
    // (`?` is statements before the one it is in; an argument before it is kept in a temporary first)
    assert!(js.contains("  const $t1 = non_empty(\"title\", d.title);\n  if ($t1.TAG === \"Err\") return $t1;\n  const t = $t1._0;\n"), "{js}");
    assert!(js.contains("  const $t1 = logged(\"left\");\n  const $t2 = find(todos, a);\n  if ($t2 == null) return undefined;\n"), "{js}");
    let dts = std::fs::read_to_string(d.join("options.d.ts")).unwrap();
    assert!(dts.contains("export declare function lookup(todos: readonly Todo[], id: i32): Todo | undefined;"), "{dts}");
    assert!(dts.contains("export type Result<T, E> = { readonly TAG: \"Ok\"; readonly _0: T } | { readonly TAG: \"Err\"; readonly _0: E };"), "{dts}");
    assert!(dts.contains("export declare function parse_draft(d: Draft): Result<Todo, FormError>;"), "{dts}");
    // (an imported module's Option is that module's value: not converted as a JS function's result is)
    for f in ["optlib", "optmain"] {
        let o = zsc(&root().join(format!("tests/modules/{f}.zsc")), &d, &[]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
    assert_eq!(node(&d, "const m = await import('./optmain.js'); console.log(m.run());"), "2 -1 true hi,-,- 1 -1 2 3\n");
    let js = std::fs::read_to_string(d.join("optmain.js")).unwrap();
    assert!(js.contains("  } else {\n    const $t1 = half(n);\n    if ($t1 == null) return undefined;\n    if ($t1 > 2) {"), "{js}");
    // (an extern type reached through two modules is one type; its relative module is rebased to the importer)
    // (ext/deep/leaf.zsc's `./tok.js` reaches extmain.zsc through ext/a.zsc: rebased at each step)
    let e = d.join("ext");
    for f in ["deep/leaf", "a", "b"] {
        let o = zsc(&root().join(format!("tests/modules/ext/{f}.zsc")), &e.join(f).parent().unwrap().to_path_buf(), &[]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
    std::fs::copy(root().join("tests/modules/ext/deep/tok.js"), e.join("deep/tok.js")).unwrap();
    let o = zsc(&root().join("tests/modules/extmain.zsc"), &d, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(node(&d, "const m = await import('./extmain.js'); console.log(m.both('x').text);"), "b:a:x\n");
    let dts = std::fs::read_to_string(d.join("extmain.d.ts")).unwrap();
    assert!(dts.contains("import type { Token } from \"./ext/deep/tok.js\";"), "{dts}");
    let dts = std::fs::read_to_string(e.join("a.d.ts")).unwrap();
    assert!(dts.contains("import type { Token } from \"./deep/tok.js\";"), "{dts}");
}

/// tests/options_wasm.zsc: `?` and `if let` on the prelude's types in `@wasm fn`s, as wasm and as JS
#[test]
fn options_same_in_js_and_wasm() {
    let src = root().join("tests/options_wasm.zsc");
    let mut outs = vec![];
    for (name, flags) in [("options-wasm", &[][..]), ("options-js", &["--all-js"][..])] {
        let d = out_dir(name);
        let o = compare_build(&src, &d, flags);
        assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(d.join("options_wasm.wasm").exists(), flags.is_empty());
        outs.push(node(&d, "const m = await import('./options_wasm.js'); console.log(JSON.stringify([m.ratio(12, 3, 2), m.ratio(1, 0, 1), m.quarter(8), m.quarter(6), m.quarter(3), m.code(4, 0), m.code(8, 2), m.chosen(1), m.chosen(0), m.fallback_width(true), m.fallback_width(false)]));"));
    }
    assert_eq!(outs[0], outs[1], "wasm and JS differ");
    assert_eq!(outs[0], "[{\"TAG\":\"Ok\",\"_0\":2},{\"TAG\":\"Err\",\"_0\":\"ByZero\"},2,null,null,-1,4,2,-1,5,1]\n");
}

/// tests/control.zsc: `return` (from a loop, a `match` arm in a `let`, an argument, a block's value) and `loop`
/// (left by `break` or by `return`), lowered to Rust and run as wasm, and run as JS
#[test]
fn control_same_in_js_and_wasm() {
    let src = root().join("tests/control.zsc");
    let mut outs = vec![];
    for (name, flags) in [("control-wasm", &[][..]), ("control-js", &["--all-js"][..])] {
        let d = out_dir(name);
        let o = compare_build(&src, &d, flags);
        assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(d.join("control.wasm").exists(), flags.is_empty());
        outs.push(node(&d, "const m = await import('./control.js'); console.log(m.run().join(' '));"));
    }
    assert_eq!(outs[0], outs[1], "wasm and JS differ");
    assert_eq!(outs[0], "-1 0 1 4 8 2 -1 6 -100 5 7 2 99 1 -1 2\n");
    let rs = std::fs::read_to_string(root().join("target/test-out/control-wasm/control.wasm.rs")).unwrap();
    assert!(rs.contains("loop {\nif (i >= (ps.len() as i32)) {\nreturn out;\n};"), "{rs}");
}

/// tests/control_js.zsc: `return` and `loop` in the JS layer: in closures (from the closure), async functions and
/// closures, functions that perform effects (direct and generators), next to `?`, and after the operands before it
#[test]
fn control_flow_in_js() {
    let d = out_dir("control_js");
    let o = zsc(&root().join("tests/control_js.zsc"), &d, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let out = node(
        &d,
        "const l = []; globalThis.note = (s) => l.push(s); const m = await import('./control_js.js'); \
         console.log(m.run() + ' | ' + l.join(' ') + ' | ' + [await m.early_async(-1), await m.early_async(1), await m.early_async(500)].join(' '));",
    );
    assert_eq!(out, "big small 10,0,30 [hi] [-] 6 -2 3 over none 3 -1 0 2 2 -1 | pos nonpos too big past 3 t1 t1 t2 | neg fine huge\n");
    let js = std::fs::read_to_string(d.join("control_js.js")).unwrap();
    // (a `return` in an operand: the operands before it are kept first, and the `match` is statements)
    assert!(js.contains("  const $t1 = tick(1);\n  let $t2;\n  if (o != null) {"), "{js}");
    assert!(js.contains("return xs.map((x) => {\n    if (x < 0) {\n      return 0;\n    }\n    return Math.imul(x, 10);\n  });"), "{js}");
}

/// tests/stdlib.zsc: the standard library's methods give the same results lowered to Rust and run as wasm (zustc;
/// the math functions are JS's Math, handed to it by the glue) and run as JS; and as standard Rust (--emit-rust)
#[test]
fn stdlib_same_in_js_and_wasm() {
    let src = root().join("tests/stdlib.zsc");
    let mut outs = vec![];
    for (name, flags) in [("stdlib-wasm", &[][..]), ("stdlib-js", &["--all-js"][..])] {
        let d = out_dir(name);
        let o = compare_build(&src, &d, flags);
        assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(d.join("stdlib.wasm").exists(), flags.is_empty());
        let r = Command::new("node").arg(root().join("tests/stdlib_driver.mjs")).arg(d.join("stdlib.js")).output().unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        outs.push(String::from_utf8_lossy(&r.stdout).to_string());
    }
    assert_eq!(outs[0], outs[1], "wasm and JS differ");
    assert_eq!(outs[0], std::fs::read_to_string(root().join("tests/stdlib_expected.json")).unwrap());
    // (standard Rust: the same functions, called from a Rust program)
    let d = out_dir("stdlib-rust");
    let plain = d.join("stdlib.zsc");
    let source = std::fs::read_to_string(&src).unwrap();
    std::fs::write(&plain, source.lines().map(|l| l.strip_prefix("@wasm ").unwrap_or(l)).collect::<Vec<_>>().join("\n")).unwrap();
    let o = zsc(&plain, &d, &["--emit-rust", "--zustc", "unused-zustc"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let driver = d.join("driver.rs");
    std::fs::write(
        &driver,
        "mod stdlib;\nfn main() {\n    assert_eq!(stdlib::zs_ints(-7), vec![7, -7, 3, -343, i32::MIN, i32::MIN]);\n    assert_eq!(stdlib::zs_bigs(-9), vec![9, -9, 2, -2611284305020221001]);\n    \
         assert_eq!(stdlib::zs_arrays(vec![5, 3, 8, 1])[..10], [3, -1, -1, 5, 1, 0, 3, 8, 8, 1]);\n    \
         assert_eq!(stdlib::zs_strings(\"  Hello, World  \")[4..10], [\" Hell\", \"d  \", \"\", \"  HeLLo, WorLd  \", \"-a-b-\", \"ababab\"]);\n    \
         assert_eq!(stdlib::zs_parsef(&[\"-2e3\".to_string(), \" 1\".into()]), vec![-2000.0, -12345.0]);\n}\n",
    )
    .unwrap();
    let binary = d.join("run");
    let build = Command::new("rustc").arg("--edition=2024").arg(&driver).arg("-o").arg(&binary).output().unwrap();
    assert!(build.status.success(), "{}", String::from_utf8_lossy(&build.stderr));
    assert!(Command::new(binary).status().unwrap().success());
}

/// tests/collections.zsc: generic functions bounded by Eq / Ord, and Map / Set, give the same results lowered to Rust
/// and run as wasm, and run as JS
#[test]
fn collections_same_in_js_and_wasm() {
    let src = root().join("tests/collections.zsc");
    let mut outs = vec![];
    for (name, flags) in [("collections-wasm", &[][..]), ("collections-js", &["--all-js"][..])] {
        let d = out_dir(name);
        let o = compare_build(&src, &d, flags);
        assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(d.join("collections.wasm").exists(), flags.is_empty());
        outs.push(node(
            &d,
            "const m = await import('./collections.js'); console.log(JSON.stringify([m.generic(), m.words('a b a  c b a'), m.persistent(), m.order(), m.ids([1n, 2n, 1n])]));",
        ));
    }
    assert_eq!(outs[0], outs[1], "wasm and JS differ");
    assert_eq!(outs[0], "[[3,2,2,1,9,1,2],[\"a=3\",\"b=2\",\"c=1\"],[2,2,1,0,5,2,2,0,1,2,3,1,2],[\"b\",\"a\",\"3\",\"4\"],2]\n");
}

/// tests/collections_js.zsc: Map / Set are JS's own; `m = m.insert(k, f(m.get(k)))` changes a local no one else sees
/// in place, and copies one that another local holds
#[test]
fn collections_in_js() {
    let d = out_dir("collections_js");
    let o = zsc(&root().join("tests/collections_js.zsc"), &d, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let out = node(&d, "const m = await import('./collections_js.js'); console.log(m.words('a b a  c b a'), '|', m.shared(), '|', m.grouped());");
    assert_eq!(out, "a=3,b=2,c=1 | 2 3 three - | a:apple/avocado b:banana/blueberry c:cherry 3,1,2\n");
    let js = std::fs::read_to_string(d.join("collections_js.js")).unwrap();
    assert!(js.contains("counts = counts.set(w, ($o_unwrap_or(counts.get(w), 0) + 1) | 0);"), "{js}");
    assert!(js.contains("b = new Map(b).set(3, \"three\");"), "{js}");
}

/// tests/json.zsc: `json_decode` reads JSON as the type says, or gives where it is not; `json_encode` writes the same
/// JSON back (an `Option` as `null`, a `Map<String, _>` as an object, a `Set` as an array, extra fields dropped)
#[test]
fn json_checked_by_type() {
    let d = out_dir("json");
    let o = zsc(&root().join("tests/json.zsc"), &d, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let out = node(
        &d,
        r#"const m = await import('./json.js');
const doc = {todos:[{id:1,title:"a",done:false,tags:["x"],due:null},{id:2,title:"b",done:true,tags:[],extra:9}], status:"Open", shapes:[{TAG:"Circle",_0:1.5},{TAG:"Rect",_0:2,_1:3}], meta:{a:1,b:2}, ids:[3,1,3], pair:[7,"s"]};
console.log(m.roundtrip(JSON.stringify(doc)));
for (const bad of ['{"todos":[{"id":1.5}]}', '{"todos":[], "status":"Half"}', "[]", JSON.stringify({...doc, shapes:[{TAG:"Tri"}]}), JSON.stringify({...doc, pair:[1]}), JSON.stringify({...doc, meta:{a:"x"}})]) console.log(m.roundtrip(bad));
console.log(m.todo('{"id":3,"title":"t","done":true,"tags":[],"due":"mon"}'), "|", m.todo('{"id":3,"title":"t","done":true,"tags":[]}'));
console.log(m.tree('{"v":1,"kids":[{"v":2,"kids":[]}]}'), m.tree('{"v":1,"kids":[{"v":2}]}'));
console.log(m.plain());
console.log(m.proto('{"n":1}'), "|", m.proto('{"n":1,"toString":"s"}'), "|", m.proto('{"toString":2,"n":1}'));"#,
    );
    assert_eq!(
        out,
        "{\"todos\":[{\"id\":1,\"title\":\"a\",\"done\":false,\"tags\":[\"x\"],\"due\":null},{\"id\":2,\"title\":\"b\",\"done\":true,\"tags\":[],\"due\":null}],\"status\":\"Open\",\"shapes\":[{\"TAG\":\"Circle\",\"_0\":1.5},{\"TAG\":\"Rect\",\"_0\":2,\"_1\":3}],\"meta\":{\"a\":1,\"b\":2},\"ids\":[3,1],\"pair\":[7,\"s\"]}\n\
         error: expected an i32 at $.todos[0].id, found 1.5\n\
         error: expected one of \"Open\", \"Closed\" at $.status, found \"Half\"\n\
         error: expected an object at $, found an array\n\
         error: expected a variant of Shape at $.shapes[0].TAG, found \"Tri\"\n\
         error: expected an array of 2 at $.pair, found an array\n\
         error: expected an i32 at $.meta.a, found \"x\"\n\
         3 t mon | 3 t -\n\
         {\"v\":1,\"kids\":[{\"v\":2,\"kids\":[]}]} expected an array at $.kids[0].kids, found nothing\n\
         [1,2]\"a\\\"b\"{\"id\":1,\"title\":\"x\",\"done\":false,\"tags\":[],\"due\":null}\n\
         - 2 | s 2 | error: expected a string at $.toString, found 2\n"
    );
    // (not JSON at all: JSON.parse's message, which depends on the engine)
    let out = node(&d, "const m = await import('./json.js'); console.log(m.roundtrip('{'));");
    assert!(out.starts_with("error: ") && out.len() > 8, "{out}");
}

/// tests/patterns.zsc: `A | B`, guards (`n if n < 0`, also on an `|`) and record patterns give the same results lowered
/// to Rust and run as wasm, and run as JS
#[test]
fn patterns_same_in_js_and_wasm() {
    let src = root().join("tests/patterns.zsc");
    let mut outs = vec![];
    for (name, flags) in [("patterns-wasm", &[][..]), ("patterns-js", &["--all-js"][..])] {
        let d = out_dir(name);
        let o = compare_build(&src, &d, flags);
        assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
        outs.push(node(&d, "const m = await import('./patterns.js'); console.log(JSON.stringify(m.run()));"));
    }
    assert_eq!(outs[0], outs[1], "wasm and JS differ");
    assert_eq!(outs[0], "[1,2,-1,0,3,9,2,3,5,4,0,0,1,2,3,4,1,2,3,3,1,2,0,0,25]\n");
}

/// tests/patterns_js.zsc: a record destructured by `let` (JS's own destructuring) and `if let`; a name an `|` binds at
/// different places; a guard with a `?` (written before its test, in the arm's block)
#[test]
fn patterns_in_js() {
    let d = out_dir("patterns_js");
    let o = zsc(&root().join("tests/patterns_js.zsc"), &d, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(node(&d, "const m = await import('./patterns_js.js'); console.log(m.run());"), "ann:30 a@x - 1 8 -1 exit help colon ? over 2 none\n");
    let result = node(&d, r#"
        const m = await import('./patterns_js.js');
        const min = -(1n << 63n);
        console.log(m.minimum() === min, m.neg_minimum() === min, m.is_minimum(min), m.is_minimum(min + 1n));
        const big = 9007199254740993n;
        console.log(m.wide(big), m.wide(-big), m.wide(big - 1n),
          m.rounded(Math.fround(0.1)), m.rounded(Math.fround(-0.1)), m.rounded(0.2),
          m.rounded(Infinity), m.rounded(-Infinity), m.rounded(1 + 2 ** -23), m.rounded(1),
          String(m.pair(big, 42n)), String(m.pair(17n, big)));
    "#);
    assert_eq!(result, "true true true false\n1 -1 0 1 1 0 2 -2 3 0 42 17\n");
    let js = std::fs::read_to_string(d.join("patterns_js.js")).unwrap();
    assert!(js.contains("  const { name, age } = u;\n"), "{js}");
    assert!(js.contains("    const x = (e.TAG === \"Click\") ? e._0 : e._1;\n"), "{js}");
}

/// tests/methods.zsc: `impl` blocks give the same results lowered to Rust and run as wasm, and run as JS; a method is
/// the top-level function `V2$len`, called with the receiver first
#[test]
fn methods_same_in_js_and_wasm() {
    let src = root().join("tests/methods.zsc");
    let mut outs = vec![];
    for (name, flags) in [("methods-wasm", &[][..]), ("methods-js", &["--all-js"][..])] {
        let d = out_dir(name);
        let o = compare_build(&src, &d, flags);
        assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
        outs.push(node(&d, "const m = await import('./methods.js'); console.log(JSON.stringify(m.run()), m.js_run(), m.as_value([{ x: 3, y: 4 }]));"));
    }
    assert_eq!(outs[0], outs[1], "wasm and JS differ");
    assert_eq!(outs[0], "[10,6,3,2,2,1] 2 b true 3 3 5\n");
    let js = std::fs::read_to_string(root().join("target/test-out/methods-js/methods.js")).unwrap();
    assert!(js.contains("const st = Stack$push(Stack$push(Stack$empty(), \"a\"), \"b\");"), "{js}");
}

/// tests/review_edges.zsc: cases from the review of mizchi/zust#232, the same in JS and wasm; and a match over 26
/// fields of `true | false` is checked at once (the coverage of identical remaining rows is reused)
#[test]
fn review_edges_same_in_js_and_wasm() {
    let src = root().join("tests/review_edges.zsc");
    let mut outs = vec![];
    for (name, flags) in [("review-wasm", &[][..]), ("review-js", &["--all-js"][..])] {
        let d = out_dir(name);
        let o = compare_build(&src, &d, flags);
        assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
        outs.push(node(
            &d,
            "const l = []; globalThis.note = (s) => l.push(s); const m = await import('./review_edges.js'); console.log(JSON.stringify(m.wasm_run()), m.js_run(), JSON.stringify(l), m.guard_bind(1), m.recv_reassign(1), m.guard_once(0));",
        ));
        let o = compare_build(&root().join("tests/review_no_option.zsc"), &d, flags);
        assert!(o.status.success(), "zsc failed:\n{}", String::from_utf8_lossy(&o.stderr));
        outs.push(node(&d, "const m = await import('./review_no_option.js'); console.log(JSON.stringify(m.reversed([1, 2, 3])));"));
    }
    assert_eq!(outs[0..2], outs[2..4], "wasm and JS differ");
    assert_eq!(outs[0], "[1,2,1,1,2,105,905,1,8,7,6,0] 10 3 [] 1 74 21\n");
    assert_eq!(outs[1], "[3,2,1]\n");
    let d = out_dir("review-coverage");
    let src = d.join("wide.zsc");
    let fields: Vec<String> = (b'a'..=b'z').map(|c| format!("{}: bool", c as char)).collect();
    let pats: Vec<String> = (b'a'..=b'z').map(|c| format!("{}: true | false", c as char)).collect();
    std::fs::write(&src, format!("type W = {{ {} }}\nfn f(w: W) -> i32 {{ match w {{ W {{ {} }} => 1 }} }}\n", fields.join(", "), pats.join(", "))).unwrap();
    let t = std::time::Instant::now();
    let o = zsc(&src, &d, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(t.elapsed() < std::time::Duration::from_secs(30), "{:?}", t.elapsed());
}

/// JSON (review of mizchi/zust#232): a `__proto__` field is an own property; a primitive's decoder reports a
/// mismatch with the inline runtime too
#[test]
fn json_proto_and_inline_primitive() {
    let d = out_dir("json-proto");
    let src = d.join("p.zsc");
    // (and a parameter named `JSON` does not hide JS's; a type shared by many fields is checked once: D28 reaches D0
    // 2^28 ways)
    let mut deep: Vec<String> = vec!["type D0 = { value: i32 }".into()];
    deep.extend((1..=28).map(|i| format!("type D{i} = {{ left: Option<D{}>, right: Option<D{}> }}", i - 1, i - 1)));
    std::fs::write(
        &src,
        format!(
            "type R = {{ __proto__: i32 }}\nexport fn d(s: String) -> String {{ let r: Result<R, String> = json_decode(s); match r {{ Ok(v) => json_encode(v), Err(m) => m }} }}\nexport fn prim(s: String) -> String {{ let r: Result<i32, String> = json_decode(s); match r {{ Ok(v) => v.to_string(), Err(m) => m }} }}\nexport fn encode(JSON: i32) -> String {{ json_encode(JSON) }}\n{}\nfn deep(s: String) -> bool {{ let r: Result<D28, String> = json_decode(s); r.is_ok() }}\nfn pair(s: String) -> bool {{ let r: Result<(Array<D28>, Map<String, D28>, D28), String> = json_decode(s); r.is_ok() }}\n",
            deep.join("\n")
        ),
    )
    .unwrap();
    let o = zsc(&src, &d, &["--inline-runtime"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let out = node(&d, "const m = await import('./p.js'); console.log(m.d('{\"__proto__\":7}'), '|', m.prim('\"x\"'), '|', m.prim('42'), '|', m.encode(5));");
    assert_eq!(out, "{\"__proto__\":7} | expected an i32 at $, found \"x\" | 42 | 5\n");
}

/// tests/js_values.zsc: extern types (properties, methods, a setter, a constructor, a module's), `null` from JS as
/// `None` and `None` to JS as `undefined`, and what JS throws (or a Promise rejects with) as an `Err`
#[test]
fn js_values_and_exceptions() {
    let d = out_dir("js_values");
    let o = zsc(&root().join("tests/js_values.zsc"), &d, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let r = Command::new("node").arg(root().join("tests/js_values_driver.mjs")).arg(d.join("js_values.js")).output().unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(
        String::from_utf8_lossy(&r.stdout),
        "example.com /a/b true https://example.com/a/b?x=1 | bad: Invalid URL | v | none\n\
         [{\"TAG\":\"Ok\",\"_0\":\"{\\\"a\\\":[1,2]}\"},\"Err\",\"string\"]\n\
         3 - x 0 7\n\
         [{\"TAG\":\"Ok\",\"_0\":\"body of ok\"},{\"TAG\":\"Err\",\"_0\":\"status 404\"},{\"TAG\":\"Err\",\"_0\":\"fetch failed\"},{\"TAG\":\"Ok\",\"_0\":\"{\\\"url\\\":\\\"j\\\"}\"},{\"TAG\":\"Err\",\"_0\":\"Unexpected token\"}]\n\
         10 | RangeError: negative -1 | one,? | hello hi ann\n\
         c.txt .txt y.md\n\
         [{\"TAG\":\"Ok\",\"_0\":\"[1]\"},\"Err\"] h.example | (a thrown value that has no string form) | 16\n\
         [{\"TAG\":\"Ok\",\"_0\":\"v\"},{\"TAG\":\"Err\",\"_0\":\"no value\"}]\n"
    );
    let js = std::fs::read_to_string(d.join("js_values.js")).unwrap();
    assert!(js.contains("import { parse } from \"node:path\";"), "{js}");
    assert!(js.contains("const $t1 = $catch(() => new URL(s), true);") && js.contains("(u.searchParams.get(k) ?? undefined)"), "{js}");
    assert!(js.contains("(await $catchP(() => globalThis.fakeFetch(url), true))") && js.contains("(c.label = \"x\", undefined);"), "{js}");
    assert!(js.contains("c.reset(undefined);") && js.contains("c.reset(7);"), "{js}");
    let dts = std::fs::read_to_string(d.join("js_values.d.ts")).unwrap();
    assert!(dts.contains("import type { ParsedPath } from \"node:path\";") && dts.contains("export declare function path_base(p: string): ParsedPath;"), "{dts}");
    assert!(dts.contains("export declare function load(url: string): Promise<Result<string, string>>;"), "{dts}");
}

/// tests/sides/sides.zsc: one file for JavaScript and native code. `--entry` builds what an export reaches; the attributes
/// say where the rest runs
#[test]
fn entries_and_sides() {
    let src = root().join("tests/sides/sides.zsc");
    let d = out_dir("sides");
    let build = |to: &str, flags: &[&str]| {
        let to = d.join(to);
        std::fs::create_dir_all(&to).unwrap();
        let o = zsc(&src, &to, flags);
        (o.status.success(), String::from_utf8_lossy(&o.stderr).to_string(), to)
    };
    // the page: neither the native functions nor what only they call, and no `count`
    let (ok, err, page) = build("page", &["--entry", "render"]);
    assert!(ok, "{err}");
    let js = std::fs::read_to_string(page.join("sides.js")).unwrap();
    for name in ["report", "shout", "loud", "count", "twice"] {
        assert!(!js.contains(name), "`{name}` in:\n{js}");
    }
    assert!(!page.join("sides.wasm").exists() && page.join("sides.simd.wasm").exists());
    assert_eq!(node(&page, "const m = await import('./sides.js'); console.log(m.render('a b  c'), Object.keys(m).filter((k) => k.length > 3).join());"), "page: 3\n25 render\n");
    let dts = std::fs::read_to_string(page.join("sides.d.ts")).unwrap();
    assert!(dts.contains("function render(") && !dts.contains("count") && !dts.contains("report"), "{dts}");
    // JavaScript alone, with two entries: nothing of wasm is reached by one of them
    let (ok, err, plain) = build("plain", &["--all-js", "--entry", "count"]);
    assert!(ok, "{err}");
    assert_eq!(node(&plain, "const m = await import('./sides.js'); console.log(m.count('a b'), m.render);"), "2 undefined\n");
    let (ok, err, both) = build("both", &["--entry", "count", "--entry", "render"]);
    assert!(ok, "{err}");
    assert_eq!(node(&both, "const m = await import('./sides.js'); console.log(m.count('a b'), typeof m.render);"), "2 function\n");
    // native code
    let (ok, err, native) = build("native", &["--emit-rust", "--entry", "report"]);
    assert!(ok, "{err}");
    let rust = std::fs::read_to_string(native.join("sides.rs")).unwrap();
    assert!(!rust.contains("zs_energy") && !rust.contains("zs_count") && !rust.contains("zs_show"), "{rust}");
    std::fs::write(native.join("main.rs"), "mod sides; fn main() { println!(\"{}\", sides::zs_report(\"a\".to_string(), \"x y\")); }").unwrap();
    let o = Command::new("rustc").arg("--edition=2024").arg(native.join("main.rs")).arg("-o").arg(native.join("run")).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8(Command::new(native.join("run")).output().unwrap().stdout).unwrap(), "a: 4!\n");
    // an export the output cannot hold is an error, not left out
    for (flags, want) in [
        (&[][..], "`report` is @native: a JavaScript module cannot export it"),
        (&["--entry", "report"][..], "`report` is @native: a JavaScript module cannot export it"),
        (&["--emit-rust"][..], "`render` is @js: a Rust module (--emit-rust) cannot export it"),
        (&["--entry", "twice"][..], "exports no function `twice`"),
    ] {
        let (ok, err, _) = build("refused", flags);
        assert!(!ok && err.contains(want), "{flags:?}: {err}");
    }
    // (`--all-js`: only what the entry reaches must be JavaScript)
    let f = d.join("wasm.zsc");
    std::fs::write(&f, "@wasm fn w() -> i32 { 1 }\nexport fn a() -> i32 { w() }\nexport fn b() -> i32 { 2 }").unwrap();
    assert!(zsc(&f, &d, &["--all-js", "--entry", "b"]).status.success());
    let o = zsc(&f, &d, &["--all-js", "--entry", "a"]);
    assert!(!o.status.success() && String::from_utf8_lossy(&o.stderr).contains("`w` is @wasm and requires the Rust backend (a → w)"));
}

/// tests/native/words.zsc: a program with `native fn`s, as an executable (`--target native`), and the same file's
/// JavaScript
#[test]
fn native_program() {
    let src = root().join("tests/native/words.zsc");
    let d = out_dir("native-program");
    let app = d.join("words");
    for flags in [&[][..], &["-O"][..]] {
        let o = zsc(&src, &app, &[&["--target", "native"], flags].concat());
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        std::fs::write(d.join("a.txt"), "a b  c").unwrap();
        std::fs::write(d.join("b.txt"), "x y").unwrap();
        let run = |args: &[&str], limit: Option<&str>| {
            let mut c = Command::new(&app);
            c.current_dir(&d).args(args).env_remove("WORDS_LIMIT");
            if let Some(l) = limit {
                c.env("WORDS_LIMIT", l);
            }
            let o = c.output().unwrap();
            (o.status.code().unwrap(), String::from_utf8(o.stdout).unwrap(), String::from_utf8(o.stderr).unwrap())
        };
        assert_eq!(run(&["a.txt", "b.txt"], None), (0, "a.txt: 3\nb.txt: 2\na.txt + b.txt = 5\n2 3 (2 files)\n".into(), String::new()));
        assert_eq!(run(&[], None), (1, String::new(), "error: usage: words FILE..\n".into()));
        let (code, _, err) = run(&["gone.txt"], None);
        assert!(code == 1 && err.starts_with("error: gone.txt: "), "{err}");
        assert_eq!(run(&["b.txt"], Some("1")).2, "error: too many words\n");
        assert_eq!(run(&["b.txt"], Some("x")).2, "error: invalid digit found in string\n");
    }
    // the README's example
    let readme = std::fs::read_to_string(root().join("README.md")).unwrap();
    let example = readme.split("### `native fn` と").nth(1).unwrap().split("```zsc\n").nth(1).unwrap().split("```").next().unwrap();
    std::fs::write(d.join("readme.zsc"), example).unwrap();
    let o = zsc(&d.join("readme.zsc"), &d.join("readme"), &["--target", "native"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let o = Command::new(d.join("readme")).current_dir(&d).args(["a.txt", "b.txt"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), "a.txt: 3\nb.txt: 2\n");
    // the Rust is standard Rust too
    let rs = zsc(&src, &d, &["--emit-rust", "--entry", "main"]);
    assert!(rs.status.success(), "{}", String::from_utf8_lossy(&rs.stderr));
    std::fs::write(d.join("lib_main.rs"), "mod words; fn main() { let _ = words::zs_main(); }").unwrap();
    let o = Command::new("rustc").arg("--edition=2024").arg(d.join("lib_main.rs")).arg("-o").arg(d.join("by-rustc")).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    // the page has none of it
    let o = zsc(&src, &d, &["--entry", "page"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(!std::fs::read_to_string(d.join("words.js")).unwrap().contains("read_text"));
    assert_eq!(node(&d, "const m = await import('./words.js'); console.log(m.page('a b'));"), "2\n");

    // the entry: what it may be, and the exit code
    let f = d.join("e.zsc");
    let out = d.join("e");
    for (text, want) in [
        ("export fn main() -> i32 { 7 }", Ok(7)),
        ("native fn hi() { println!(\"hi\") }\nexport fn main() { hi() }", Ok(0)),
        ("native fn exit(code: i32) { std::process::exit(code) }\n@native export fn main() -> () { exit(3); }", Ok(3)),
        ("export fn main(n: i32) -> () {}", Err("it takes no arguments")),
        ("export fn main() -> String { \"a\" }", Err("it gives `()`, `i32` (the exit code) or `Result<(), String>`")),
        ("fn main() -> () {}", Err("exports no function `main`")),
        ("export native fn main() { }", Err("its body is Rust")),
        ("extern fn log(s: String) = \"console.log\";\nexport fn main() -> () { log(\"a\") }", Err("calling `log`: it is a JavaScript function")),
    ] {
        std::fs::write(&f, text).unwrap();
        let o = zsc(&f, &out, &["--target", "native"]);
        let err = String::from_utf8_lossy(&o.stderr);
        match want {
            Ok(code) => {
                assert!(o.status.success(), "{text}: {err}");
                assert_eq!(Command::new(&out).output().unwrap().status.code(), Some(code), "{text}");
            }
            Err(m) => assert!(!o.status.success() && err.contains(m), "{text}: {err}"),
        }
    }
    // zustc's errors are at their places in the .zsc file, all of them
    std::fs::write(&f, "native {\n  fn two() -> i32 { \"2\" }\n}\nexport native fn one() -> i32 {\n  let v = vec![1];\n  drop(v);\n  v.len() as i32\n}\nexport fn main() -> i32 { one() }").unwrap();
    let o = zsc(&f, &out, &["--target", "native"]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(1), "{err}");
    for part in ["e.zsc:2:21\n", "`v` (moved at 6:8)\n", "e.zsc:7:3\n   |   v.len()", "2 error(s)"] {
        assert!(err.contains(part), "{part}: {err}");
    }
    // (the executable never takes the source's place)
    std::fs::write(&f, "export fn main() -> () {}").unwrap();
    assert!(!zsc(&f, &f, &["--target", "native"]).status.success());
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "export fn main() -> () {}");
}

/// A `wasm fn` that takes a string is called from an `@wasm fn` (Rust to Rust: nothing crosses)
#[test]
fn wasm_fn_takes_a_string_in_wasm() {
    let d = out_dir("wasm-str");
    let f = d.join("s.zsc");
    std::fs::write(&f, "wasm fn bytes(s: &str) -> i32 { s.len() as i32 }\n@wasm export fn both(a: String, b: String) -> i32 { bytes(a + b) + bytes(a) }").unwrap();
    let o = zsc(&f, &d, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(node(&d, "const m = await import('./s.js'); console.log(m.both('é', 'a'));"), "5\n");
}

/// tests/native/link: a program of several modules, with the same names in each, is one Rust module; its page is JS
/// modules that import each other
#[test]
fn native_imports() {
    let d = out_dir("native-link");
    let src = root().join("tests/native/link/main.zsc");
    let want = "<40 a:false b:false>\n<103 50 0 40>\n<r 2 true>\n<true false>\n<b:y none 2>\n";
    for flags in [&[][..], &["-O"]] {
        let o = zsc(&src, &d.join("app"), &[&["--target", "native"], flags].concat());
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let o = Command::new(d.join("app")).current_dir(&d).output().unwrap();
        assert_eq!((String::from_utf8_lossy(&o.stdout).as_ref(), o.status.code()), (want, Some(0)));
    }
    let o = zsc(&src, &d, &["--emit-rust"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    std::fs::write(d.join("run.rs"), "mod main_ { include!(\"main.rs\"); } fn main() { let _ = main_::zs_main(); }").unwrap();
    let o = Command::new("rustc").arg("--edition=2024").arg(d.join("run.rs")).arg("-o").arg(d.join("by-rustc")).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8_lossy(&Command::new(d.join("by-rustc")).current_dir(&d).output().unwrap().stdout), want);
    // the page: nothing native in it
    for (f, out, entries) in [("main", "", &["page"][..]), ("shapes", "", &["walk", "swap"]), ("a/lib", "a", &["next"]), ("b/lib", "b", &["count"])] {
        let flags: Vec<&str> = entries.iter().flat_map(|e| ["--entry", e]).collect();
        let o = zsc(&root().join(format!("tests/native/link/{f}.zsc")), &d.join(out), &flags);
        assert!(o.status.success(), "{f}: {}", String::from_utf8_lossy(&o.stderr));
    }
    assert_eq!(node(&d, "const m = await import('./main.js'); console.log(m.page('abc'));"), "153\n");

    // what a side cannot use, and an error of another file's Rust
    std::fs::write(d.join("lib.zsc"), "extern fn log(s: String) = \"console.log\";\nfn go(s: String) -> i32 { log(s); 1 }\nexport fn deep(s: String) -> i32 { go(s) }\nnative fn bad(p: &str) -> String {\n  let v = p.to_string(); drop(v);\n  v }\n@native export fn nat(s: String) -> String { bad(s) }\nexport native fn raw(x: i32) -> i32 { x }\n@js export fn page() -> i32 { 1 }\n").unwrap();
    let f = d.join("e.zsc");
    for (names, text, native, want) in [
        ("deep", "@native export fn main() -> i32 { deep(\"a\") }", true, "(main → deep → go → log)\n  --> ./lib.zsc:2:27"),
        ("nat", "@native export fn main() -> i32 { nat(\"a\").len() }", true, "`v` (moved at 5:31)\n  --> ./lib.zsc:6:3"),
        ("page", "@native export fn main() -> i32 { page() }", true, "`page` is @js, and `main` is compiled to native code"),
        ("nat", "export fn page() -> String { nat(\"a\") }", false, "`nat` is @native, and `page` is compiled to JavaScript (page → nat)"),
        ("raw", "export fn page() -> i32 { raw(1) }", false, "`raw` is @native, and `page` is compiled to JavaScript"),
        ("raw", "native { }\nexport fn page() -> i32 { raw(1) }", false, "`raw` is a `native fn`, and `page` is compiled to JavaScript"),
        ("nat", "@wasm export fn page() -> i32 { nat(\"a\").len() }", false, "`nat` is @native, and `page` is compiled to Wasm"),
        ("deep", "native { }\n@wasm export fn page() -> i32 { deep(\"a\") }", false, "calling `deep` (imported from another module, so it is JS here): `page` is compiled to Wasm"),
    ] {
        std::fs::write(&f, format!("import {{ {names} }} from \"./lib.zsc\";\n{text}\n")).unwrap();
        let o = zsc(&f, &d.join("x"), if native { &["--target", "native"] } else { &[] });
        let err = String::from_utf8_lossy(&o.stderr).replace(&format!("{}/", d.display()), "");
        assert!(!o.status.success() && err.contains(want), "{text}: {err}");
    }
}

/// tests/native/std.zsc: every function of the standard modules
#[test]
fn std_modules() {
    use std::io::Write;
    let src = root().join("tests/native/std.zsc");
    let text = std::fs::read_to_string(&src).unwrap();
    for f in std::fs::read_dir(root().join("src/std")).unwrap().map(|f| f.unwrap().path()) {
        for l in std::fs::read_to_string(&f).unwrap().lines() {
            if let Some(name) = l.strip_prefix("export native fn ").map(|l| l.split('(').next().unwrap()) {
                assert!(text.contains(&format!("{name}(")), "{}: `{name}` is not in the test", f.display());
                assert!(std::fs::read_to_string(root().join("README.md")).unwrap().contains(&format!("`{name}(")), "README: `{name}` is missing");
            }
        }
    }
    let d = out_dir("std-modules");
    let run = |app: &Path| {
        let cwd = d.join("cwd");
        let _ = std::fs::remove_dir_all(&cwd);
        std::fs::create_dir(&cwd).unwrap();
        let mut c = Command::new(app);
        c.current_dir(&cwd).args(["p", "q r"]).env("ZSC_STD_TEST", "v").env_remove("ZSC_STD_NONE");
        c.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        let mut c = c.spawn().unwrap();
        c.stdin.take().unwrap().write_all(b"one\r\n\n--\nx\ny").unwrap();
        let o = c.wait_with_output().unwrap();
        (o.status.code(), String::from_utf8(o.stdout).unwrap(), String::from_utf8(o.stderr).unwrap())
    };
    let want = "p|q r\nv true true\né\ntwo\n\n7 true true false true false\nwritten just now: true\na.txt c.txt new.txt sub\n0\n\
        error d/none: No such file or directory (os error 2)\nnot empty\nd/none -> d/x: No such file or directory (os error 2)\nfalse\n\
        no end\n1: [one]\n2: []\n3: [--]\nrest [x\ny] true\nok a  b; $HOME\n\nerror sh: exit code 3: why\n\
        error no-such-program: No such file or directory (os error 2)\nthrough\n4\nslept true\n";
    for flags in [&[][..], &["-O"][..]] {
        let o = zsc(&src, &d.join("app"), &[&["--target", "native"], flags].concat());
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(run(&d.join("app")), (Some(7), want.into(), "to stderr\n".into()), "{flags:?}");
    }
    // the same with rustc
    let o = Command::new("rustc").arg("--edition=2024").arg(d.join("app.native.rs")).arg("-o").arg(d.join("by-rustc")).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(run(&d.join("by-rustc")), (Some(7), want.into(), "to stderr\n".into()));

    // each function compiles by itself: a program may import only that one
    std::thread::scope(|sc| {
        for f in std::fs::read_dir(root().join("src/std")).unwrap().map(|f| f.unwrap().path()) {
            let (d, module) = (&d, f.file_stem().unwrap().to_str().unwrap().to_string());
            sc.spawn(move || {
                let text = std::fs::read_to_string(&f).unwrap();
                for l in text.lines() {
                    let Some(name) = l.strip_prefix("export native fn ").map(|l| l.split('(').next().unwrap()) else { continue };
                    let one = d.join(format!("{module}-{name}.zsc"));
                    let src = format!("import {{ {name} }} from \"std:{module}\";\nnative fn refer() -> () {{ let _ = {name} as usize; }}\n@native export fn main() -> () {{ refer() }}\n");
                    std::fs::write(&one, src).unwrap();
                    let o = zsc(&one, &d.join(format!("{module}-{name}")), &["--target", "native"]);
                    assert!(o.status.success(), "{module}: {name}: {}", String::from_utf8_lossy(&o.stderr));
                }
            });
        }
    });

    // only what is imported is in the Rust, and none of it in the JavaScript of the same file
    let f = d.join("two.zsc");
    std::fs::write(&f, "import { print } from \"std:env\";\nexport fn twice(n: i32) -> i32 { n * 2 }\n@native export fn main() -> () { print(twice(4).to_string()) }").unwrap();
    let o = zsc(&f, &d.join("two"), &["--target", "native"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(Command::new(d.join("two")).output().unwrap().stdout, b"8\n");
    let rs = std::fs::read_to_string(d.join("two.native.rs")).unwrap();
    assert!(rs.contains("fn print(") && !rs.contains("args_os"), "{rs}");
    let o = zsc(&f, &d, &["--entry", "twice"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(node(&d, "const m = await import('./two.js'); console.log(m.twice(4), 'main' in m);"), "8 false\n");
    assert!(!std::fs::read_to_string(d.join("two.js")).unwrap().contains("print"));
}

/// `--source-map` changes no JS: every file here that compiles, with and without it
#[test]
fn source_maps_leave_the_js_alone() {
    fn list(d: &Path, out: &mut Vec<PathBuf>) {
        for p in std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path()) {
            if p.is_dir() { list(&p, out) } else if p.extension().is_some_and(|e| e == "zsc") { out.push(p) }
        }
    }
    let mut files = vec![];
    ["tests", "examples", "bench"].iter().for_each(|d| list(&root().join(d), &mut files));
    let (a, b) = (out_dir("map-without"), out_dir("map-with"));
    let mut n = 0;
    for f in &files {
        // (without zustc: the JS layer is what has the marks)
        if !zsc(f, &a, &["--no-native-exports", "--all-js"]).status.success() {
            continue;
        }
        n += 1;
        let o = zsc(f, &b, &["--no-native-exports", "--all-js", "--source-map"]);
        assert!(o.status.success(), "{}: {}", f.display(), String::from_utf8_lossy(&o.stderr));
        let stem = f.file_stem().unwrap().to_string_lossy();
        let read = |d: &Path, ext: &str| std::fs::read_to_string(d.join(format!("{stem}.{ext}"))).unwrap();
        assert_eq!(read(&b, "js"), read(&a, "js") + &format!("//# sourceMappingURL={stem}.js.map\n"), "{}", f.display());
        assert_eq!(read(&b, "d.ts"), read(&a, "d.ts"));
        assert!(read(&b, "js.map").contains("\"version\":3"));
    }
    assert!(n > 30, "{n} files");
}

/// The characters the marks are made of, in a program: others are taken, or there is no map
#[test]
fn source_maps_with_the_characters_of_the_marks() {
    let d = out_dir("map-characters");
    std::fs::create_dir_all(&d).unwrap();
    let f = d.join("a.zsc");
    for (chars, mapped) in [("\u{30ede}", true), ("\u{30ede}\u{2d001}\u{2a701}", false)] {
        std::fs::write(&f, format!("export fn f(s: String) -> String {{ s.trim() + \"{chars}\" }}\n")).unwrap();
        let _ = std::fs::remove_file(d.join("out/a.js.map"));
        let o = zsc(&f, &d.join("out"), &["--source-map"]);
        let (js, err) = (std::fs::read_to_string(d.join("out/a.js")).unwrap(), String::from_utf8_lossy(&o.stderr).to_string());
        assert!(o.status.success() && js.contains(&format!("s.trim() + \"{chars}\"")), "{js}{err}");
        assert_eq!((d.join("out/a.js.map").exists(), err.contains("no source map"), js.contains("sourceMappingURL")), (mapped, !mapped, mapped));
    }
}
