//! `node --import zustscript/register`: .zsc files next to TypeScript, run without a build.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const ZSC: &str = env!("CARGO_BIN_EXE_zsc");

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().map(|e| e.unwrap().path()) {
        let to = to.join(e.file_name().unwrap());
        if e.is_dir() { copy(&e, &to) } else { std::fs::copy(&e, &to).map(|_| ()).unwrap() }
    }
}

/// tests/node with the package in it, and a directory for the temporary files
fn project(name: &str) -> (PathBuf, PathBuf) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let d = root.join("target/test-out").join(name);
    let _ = std::fs::remove_dir_all(&d);
    copy(&root.join("tests/node"), &d);
    copy(&root.join("node"), &d.join("node_modules/zustscript"));
    std::fs::write(d.join("package.json"), "{ \"type\": \"module\" }").unwrap();
    let tmp = d.join("tmp");
    std::fs::create_dir(&tmp).unwrap();
    (d, tmp)
}

fn run(d: &Path, tmp: &Path, file: &str) -> (bool, String, String) {
    let o = Command::new("node").current_dir(d).env("ZSC", ZSC).env("TMPDIR", tmp).args(["--import", "zustscript/register", file]).output().unwrap();
    // (nothing is left behind)
    assert_eq!(std::fs::read_dir(tmp).unwrap().count(), 0);
    (o.status.success(), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

#[test]
fn typescript_and_zustscript_import_each_other() {
    let (d, tmp) = project("node-register");
    let (ok, out, err) = run(&d, &tmp, "app.ts");
    assert!(ok, "{err}");
    assert_eq!(out, "6 px 42 14\n");
    // (the JS a build left there is not what runs)
    std::fs::write(d.join("lib/sum.js"), "export const sum = () => 0;").unwrap();
    assert_eq!(run(&d, &tmp, "app.ts").1, "6 px 42 14\n");
    // one of the values is not twice in the program: two files compare what a third made
    std::fs::write(d.join("made.zsc"), "export enum E { A(i32), B }\nexport fn make(n: i32) -> E { A(n) }\nexport fn same(a: E, b: E) -> bool { a == b }\n").unwrap();
    std::fs::write(d.join("two.js"), "import { make, same } from './made.zsc';\nconst m = await import('./made.js');\nconsole.log(same(make(1), m.make(1)), m.make === make);\n").unwrap();
    assert_eq!(run(&d, &tmp, "two.js").1, "true true\n");
    // `require`, a worker, a name with a space
    std::fs::rename(d.join("lib"), d.join("a lib")).unwrap();
    std::fs::write(d.join("r.cjs"), "const { total } = require('./a lib/shapes.zsc');\nconst { Worker, isMainThread } = require('node:worker_threads');\nconsole.log(isMainThread, total([1, 2]));\nif (isMainThread) new Worker(__filename);\n").unwrap();
    assert_eq!(run(&d, &tmp, "r.cjs").1, "true 3\nfalse 3\n");
}

#[test]
fn errors_say_where_they_are() {
    let (d, tmp) = project("node-register-errors");
    std::fs::write(d.join("lib/sum.zsc"), "export fn sum(xs: Array<f64>) -> f64 { nope }\n").unwrap();
    let (ok, _, err) = run(&d, &tmp, "app.ts");
    assert!(!ok && err.contains("unknown name `nope`") && err.contains("sum.zsc:1:40"), "{err}");
    std::fs::write(d.join("n.js"), "import { native_only } from './lib/shapes.zsc';").unwrap();
    std::fs::write(d.join("lib/sum.zsc"), "export fn sum(xs: Array<f64>) -> f64 { 0.0 }\n").unwrap();
    let (ok, _, err) = run(&d, &tmp, "n.js");
    assert!(!ok && err.contains("does not provide an export named 'native_only'"), "{err}");
    let o = Command::new("node").current_dir(&d).env("ZSC", d.join("no-zsc")).args(["--import", "zustscript/register", "app.ts"]).output().unwrap();
    assert!(String::from_utf8_lossy(&o.stderr).contains("put zsc on PATH, or set ZSC"));
}

/// `--watch` runs again when a .zsc file changes, and only then
#[test]
fn watch_sees_zsc_files() {
    let (d, tmp) = project("node-register-watch");
    let mut p = Command::new("node").current_dir(&d).env("ZSC", ZSC).env("TMPDIR", &tmp).args(["--watch", "--import", "zustscript/register", "app.ts"]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let out = BufReader::new(p.stdout.take().unwrap());
    std::thread::spawn(move || out.lines().map_while(Result::ok).filter(|l| l.contains(" px ")).try_for_each(|l| tx.send(l)));
    let first = rx.recv_timeout(Duration::from_secs(20));
    let again = rx.recv_timeout(Duration::from_secs(1));
    let sum = d.join("lib/sum.zsc");
    std::fs::write(&sum, std::fs::read_to_string(&sum).unwrap().replace("0.0", "10.0")).unwrap();
    let changed = rx.recv_timeout(Duration::from_secs(20));
    p.kill().unwrap();
    p.wait().unwrap();
    assert_eq!((first.as_deref(), again.is_err(), changed.as_deref()), (Ok("6 px 42 14"), true, Ok("16 px 42 14")));
}

/// `import { greet } from "./ts/api.ts"`: a TS file's functions, with the types TS declares them with
#[test]
fn typescript_functions_are_imported() {
    let (d, tmp) = project("node-register-ts");
    let (ok, out, err) = run(&d, &tmp, "api.ts");
    assert!(ok, "{err}");
    assert_eq!(out, "hi ana, yo ana\nadmin\nnobody x-\neve nobody\na0\nb1\n9\n13 1\n8 2 12\n");
    let zsc = |f: &Path| {
        let o = Command::new(ZSC).arg(f).arg("-o").arg(d.join("out")).output().unwrap();
        (o.status.success(), String::from_utf8_lossy(&o.stderr).to_string())
    };
    // (the JS of the TS file, as tsc or a bundler makes it)
    assert!(zsc(&d.join("api.zsc")).0);
    assert!(std::fs::read_to_string(d.join("out/api.js")).unwrap().contains("from \"./ts/api.js\""));
    let api = std::fs::read_to_string(d.join("ts/api.ts")).unwrap();
    // (what is read fits what TS declares, as tsc sees it)
    if let Ok(tsc) = std::env::var("TSC7") {
        let good = &api[..api.find("// what is not read").unwrap()];
        std::fs::create_dir_all(d.join("out/ts")).unwrap();
        std::fs::write(d.join("out/ts/api.ts"), good).unwrap();
        std::fs::copy(d.join("ts/types.ts"), d.join("out/ts/types.ts")).unwrap();
        let o = Command::new(ZSC).env("TSRS", tsc).arg(d.join("api.zsc")).arg("--check-externs").arg("-o").arg(d.join("out")).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
    let line = |what: &str| api.lines().position(|l| l.contains(what)).unwrap() + 1;
    for (name, want, at) in [
        ("untyped", "the parameter `n` of `untyped` has no type", Some("untyped(")),
        ("inferred", "`inferred` does not say what it returns", Some("inferred(")),
        ("mixed", "the parameter `n` of `mixed` is not a type zsc reads: a union has a name", Some("mixed(")),
        ("over", "`over` is declared more than once", Some("over(n: any)")),
        ("gen", "`gen` is a generator", Some("gen(")),
        ("bound", "a type parameter of `bound` is not a plain name", Some("bound<")),
        ("when", "the result of `when` is not a type zsc reads", Some("when(")),
        ("onlyNull", "it takes `null` but not `undefined`", Some("onlyNull(")),
        ("inner", "`null` and `undefined` are read in the whole of a parameter", Some("inner(")),
        ("renamed", "the parameter `p` of `renamed` is not a type zsc reads", Some("renamed(")),
        ("isUser", "the result of `isUser` is not a type zsc reads", Some("isUser(")),
        ("bare", "`bare` has a `this` parameter", Some("bare(")),
        ("cb", "an optional parameter of a function", Some("cb(")),
        ("indexed", "the result of `indexed` is not a type zsc reads", Some("indexed(")),
        ("listed", "the parameter 1 of `listed` is not a type zsc reads", Some("listed({")),
        ("hidden", "does not export `hidden`", None),
        ("LIMIT", "declares no type or function `LIMIT`", None),
        ("nothing", "declares no type or function `nothing`", None),
    ] {
        let f = d.join("e.zsc");
        std::fs::write(&f, format!("import {{ {name} }} from \"./ts/api.ts\";\n")).unwrap();
        let (ok, err) = zsc(&f);
        let place = at.map_or("e.zsc:1:".to_string(), |w| format!("api.ts:{}:", line(w)));
        assert!(!ok && err.contains(want) && err.contains(&place), "{name} ({place}): {err}");
    }
    // `import type` of a function; a type the wrong way round is as before
    std::fs::write(d.join("e.zsc"), "import type { greet } from \"./ts/api.ts\";\n").unwrap();
    assert!(zsc(&d.join("e.zsc")).1.contains("`greet` is a function: `import { greet } from"));
    // a call is checked against the TS types
    std::fs::write(d.join("e.zsc"), "import { big } from \"./ts/api.ts\";\nexport fn f() -> i64 { big(\"x\", true) }\n").unwrap();
    let (ok, err) = zsc(&d.join("e.zsc"));
    assert!(!ok && err.contains("e.zsc:2:"), "{err}");
}

/// A stack trace has the lines of the .zsc file, and none of the JS made of it
#[test]
fn stack_traces_are_in_the_zsc_file() {
    let (d, tmp) = project("node-register-trace");
    let (ok, out, err) = run(&d, &tmp, "trace.ts");
    assert!(ok, "{err}");
    // (`ys[k]`; `boom(x)`, `xs.map`, after a character of two units; `boom(n)`)
    assert_eq!(out, "6:5\n9:54 9:28\n13:28\n");
}
