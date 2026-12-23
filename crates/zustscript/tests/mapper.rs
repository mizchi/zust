//! `zsc content-mapper`: over its stdin and stdout, and (with a TypeScript 7.1 in `TSC7`) as TypeScript runs it.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

const ZSC: &str = env!("CARGO_BIN_EXE_zsc");

fn root() -> PathBuf {
    env!("CARGO_MANIFEST_DIR").into()
}

struct Mapper {
    p: Child,
    i: ChildStdin,
    o: BufReader<ChildStdout>,
    utf8: bool,
}

impl Mapper {
    fn start(encodings: Value) -> Mapper {
        let mut p = Command::new(ZSC).arg("content-mapper").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (i, o) = (p.stdin.take().unwrap(), BufReader::new(p.stdout.take().unwrap()));
        let mut m = Mapper { p, i, o, utf8: false };
        let r = m.ask("initialize", json!({"positionEncodings": encodings}));
        assert_eq!(r["result"]["diagnosticSource"], "zsc");
        m.utf8 = r["result"]["positionEncoding"] == "utf-8";
        assert_eq!(m.ask("openProject", json!({"configFileName": "", "projectHandle": "1", "compilerOptions": {}}))["result"], json!({}));
        m
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        let body = json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params}).to_string();
        write!(self.i, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        let mut n = 0;
        loop {
            let mut l = String::new();
            assert!(self.o.read_line(&mut l).unwrap() > 0, "the mapper ended");
            if l.trim().is_empty() {
                break;
            }
            n = l.strip_prefix("Content-Length: ").unwrap().trim().parse().unwrap();
        }
        let mut b = vec![0; n];
        self.o.read_exact(&mut b).unwrap();
        let v: Value = serde_json::from_slice(&b).unwrap();
        assert_eq!(v["id"], 7);
        v
    }

    fn transform(&mut self, f: &Path, text: &str) -> Value {
        let r = self.ask("transform", json!({"fileName": f, "content": text, "projectHandle": "1"}));
        assert!(r["result"]["text"].is_string(), "{}: {r}", f.display());
        r["result"].clone()
    }

    /// The text at an offset and a length, as the mapper counts
    fn slice(&self, s: &str, at: &Value, len: &Value) -> String {
        let (at, len) = (at.as_u64().unwrap() as usize, len.as_u64().unwrap() as usize);
        if self.utf8 { s[at..at + len].into() } else { String::from_utf16(&s.encode_utf16().skip(at).take(len).collect::<Vec<_>>()).unwrap() }
    }

    /// (a name in the types, the name in the source), in order
    fn names(&self, r: &Value, src: &str) -> Vec<(String, String)> {
        let mut end = 0;
        let ms = r["mappings"].as_array().unwrap().iter();
        ms.map(|m| {
            assert!(m[0].as_u64().unwrap() >= end, "out of order: {m}");
            end = m[0].as_u64().unwrap() + m[1].as_u64().unwrap();
            (self.slice(r["text"].as_str().unwrap(), &m[0], &m[1]), self.slice(src, &m[2], &m[3]))
        })
        .collect()
    }

    /// (the source at an error, its message)
    fn errors(&self, r: &Value, src: &str) -> Vec<(String, String)> {
        r["diagnostics"].as_array().unwrap().iter().map(|d| (self.slice(src, &d["start"], &d["length"]), d["messageText"].as_str().unwrap().into())).collect()
    }

    fn end(mut self) {
        assert_eq!(self.ask("closeProject", json!({"projectHandle": "1"}))["result"], Value::Null);
        drop(self.i);
        assert_eq!(self.p.wait().unwrap().code(), Some(0));
    }
}

#[test]
fn names_map_to_their_declarations() {
    let f = root().join("tests/content-mapper/src/main.zsc");
    let src = std::fs::read_to_string(&f).unwrap();
    for (encodings, utf8) in [(json!(["utf-16", "utf-8"]), true), (json!(["utf-16"]), false)] {
        let mut m = Mapper::start(encodings);
        assert_eq!(m.utf8, utf8);
        let r = m.transform(&f, &src);
        assert_eq!(m.errors(&r, &src), []);
        assert_eq!(r["extension"], ".ts");
        let text = r["text"].as_str().unwrap();
        // (a TS file is found by its JS name, a zustscript one by its own)
        for want in ["import type { Pt } from \"./lib/geo.zsc\";", "import type { User } from \"./model.js\";", "export declare function shift(p: Pt, dx: f64): Pt;", "export type i32 = number"] {
            assert!(text.contains(want), "no `{want}` in:\n{text}");
        }
        assert!(!text.contains(|c: char| c.is_control() && c != '\n'), "{text}");
        let names = m.names(&r, &src);
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(names[..5], [pair("shift", "shift"), pair("p", "p"), pair("dx", "dx"), pair("start", "start"), pair("hello", "hello")]);
        assert!(names.contains(&pair("add$i32", "add")) && names.contains(&pair("delete$", "delete")) && names.contains(&pair("new$", "new")), "{names:?}");
        assert_eq!(m.ask("nope", json!({}))["error"]["code"], -32601);
        m.end();
    }
}

#[test]
fn errors_come_with_the_other_types() {
    let mut m = Mapper::start(json!(["utf-16"]));
    let f = Path::new("/nonexistent/x.zsc");
    let src = "/* 𝒫 */ export fn a() -> i32 { \"x\" }\nexport fn b( -> i32 { 1 }\nexport fn c(n: i32) -> i32 { n }\n";
    let r = m.transform(f, src);
    let got = m.errors(&r, src);
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(got[0].0 == "\"x\"" && got[0].1.starts_with("type mismatch"), "{got:?}");
    assert_eq!(m.names(&r, src).iter().map(|n| n.1.as_str()).collect::<Vec<_>>(), ["a", "c", "n"]);
    // (an import's error, at the import; an error only the output finds)
    let src = "import { area } from \"./gone.zsc\";\nexport fn c() -> i32 { 1 }\n";
    let r = m.transform(f, src);
    let got = m.errors(&r, src);
    assert!(got.len() == 1 && got[0].1.contains("gone.zsc"), "{got:?}");
    assert!(r["text"].as_str().unwrap().contains("function c(): i32"), "{r}");
    m.end();
}

/// Every file of the tests: the types are the compiler's, and so is whether there are errors
#[test]
fn the_types_are_the_compilers() {
    let mut m = Mapper::start(json!(["utf-8"]));
    let out = root().join("target/test-out/mapper-dts");
    std::fs::create_dir_all(&out).unwrap();
    let mut compared = 0;
    for dir in ["examples", "tests", "tests/modules", "tests/modules/lib", "tests/errors"] {
        for e in std::fs::read_dir(root().join(dir)).unwrap() {
            let f = e.unwrap().path();
            if f.extension().is_none_or(|e| e != "zsc") {
                continue;
            }
            let src = std::fs::read_to_string(&f).unwrap();
            let r = m.transform(&f, &src);
            for (a, b) in m.names(&r, &src) {
                assert!(a.starts_with(&b) && !b.is_empty(), "{}: `{a}` is not `{b}`", f.display());
            }
            // (`zustc` that does nothing: the types do not depend on it)
            let o = Command::new(ZSC).arg(&f).args(["--inline-runtime", "--zustc", "true", "-o"]).arg(&out).output().unwrap();
            let errors = r["diagnostics"].as_array().unwrap();
            assert_eq!(o.status.success(), errors.is_empty(), "{}: {errors:?}\n{}", f.display(), String::from_utf8_lossy(&o.stderr));
            if o.status.success() {
                let dts = std::fs::read_to_string(out.join(f.with_extension("d.ts").file_name().unwrap())).unwrap();
                // (the imports are relative to where each is)
                let body = |s: &str| s.lines().filter(|l| !l.starts_with("import type") && *l != "export {};").map(|l| format!("{l}\n")).collect::<String>();
                assert_eq!(body(r["text"].as_str().unwrap()), body(&dts), "{}", f.display());
                compared += 1;
            }
        }
    }
    assert!(compared > 30, "{compared}");
    // (an export of a native build: no error, as the build is not known here, and no type)
    let src = "@native export fn run() -> i32 { 1 }\n@js export fn page() -> i32 { 2 }\n";
    let r = m.transform(&root().join("tests/a.zsc"), src);
    assert!(r["diagnostics"].as_array().unwrap().is_empty(), "{r}");
    assert_eq!(m.names(&r, src).iter().map(|n| n.1.as_str()).collect::<Vec<_>>(), ["page"]);
    m.end();
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let p = e.unwrap().path();
        let t = to.join(p.file_name().unwrap());
        if p.is_dir() { copy(&p, &t) } else { std::fs::copy(&p, &t).map(|_| ()).unwrap() }
    }
}

/// TypeScript 7.1 itself, with the package in content-mapper/. Skipped without `TSC7`
#[test]
fn typescript_reads_zsc_files() {
    let Ok(tsc) = std::env::var("TSC7") else {
        eprintln!("skipped: no TypeScript 7.1 (set TSC7)");
        return;
    };
    let d = root().join("target/test-out/mapper-ts");
    let _ = std::fs::remove_dir_all(&d);
    copy(&root().join("tests/content-mapper"), &d);
    copy(&root().join("content-mapper"), &d.join("node_modules/zustscript-content-mapper"));
    let bin = Path::new(ZSC).parent().unwrap();
    let path = std::env::join_paths([bin.to_path_buf()].into_iter().chain(std::env::split_paths(&std::env::var_os("PATH").unwrap()))).unwrap();
    let run = |args: &[&str]| {
        let o = Command::new(&tsc).current_dir(&d).env("PATH", &path).arg("--runExternalCode").args(args).output().unwrap();
        (o.status.success(), String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr))
    };
    let (ok, text) = run(&[]);
    assert!(ok, "{text}");
    // (zsc's JS goes next to what tsc writes, which imports it)
    for f in ["main", "lib/geo"] {
        let o = Command::new(ZSC).arg(d.join(format!("src/{f}.zsc"))).arg("-o").arg(d.join("out").join(f).parent().unwrap()).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
    let o = Command::new("node").arg(d.join("out/ok.js")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), "a 2 3\n", "{}", String::from_utf8_lossy(&o.stderr));

    let has = |text: &str, want: &[&str]| want.iter().for_each(|w| assert!(text.contains(w), "no `{w}` in:\n{text}"));
    std::fs::write(d.join("src/bad.ts"), "import { shift, start } from \"./main.zsc\";\nshift(start(), 3);\nshift(start());\nstart().z;\n").unwrap();
    let (ok, text) = run(&["--noEmit"]);
    assert!(!ok);
    has(&text, &["src/bad.ts(2,16): error TS2345", "src/bad.ts(3,1): error TS2554", "src/bad.ts(4,9): error TS2339"]);
    let geo = std::fs::read_to_string(d.join("src/lib/geo.zsc")).unwrap();
    std::fs::write(d.join("src/lib/geo.zsc"), geo + "/* 𝒫 */ fn bad() -> i32 { \"x\" }\n").unwrap();
    let (ok, text) = run(&["--noEmit"]);
    assert!(!ok);
    has(&text, &["src/lib/geo.zsc(4,28): error zsc1: type mismatch: expected i32, found String"]);
}
