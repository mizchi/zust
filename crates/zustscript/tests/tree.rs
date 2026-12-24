//! `zsc src -o dist`: a directory at once, next to what tsc writes.

use std::path::{Path, PathBuf};
use std::process::Command;

const ZSC: &str = env!("CARGO_BIN_EXE_zsc");

fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-out").join(name);
    let _ = std::fs::remove_dir_all(&d);
    write(&d, &[("package.json", "{ \"type\": \"module\" }")]);
    write(&d, files);
    d
}

fn write(d: &Path, files: &[(&str, &str)]) {
    for (f, text) in files {
        std::fs::create_dir_all(d.join(f).parent().unwrap()).unwrap();
        std::fs::write(d.join(f), text).unwrap();
    }
}

fn run(d: &Path, cmd: &str, args: &[&str]) -> (bool, String) {
    let bin = Path::new(ZSC).parent().unwrap();
    let path = std::env::join_paths([bin.to_path_buf()].into_iter().chain(std::env::split_paths(&std::env::var_os("PATH").unwrap()))).unwrap();
    let o = Command::new(cmd).current_dir(d).env("PATH", path).args(args).output().unwrap();
    (o.status.success(), String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr))
}

const FILES: &[(&str, &str)] = &[
    ("src/model.ts", "export type User = { name: string; age: number };\nexport function hello(u: User): string {\n  return `hello ${u.name}`;\n}\n"),
    ("src/main.zsc", "import type { User } from \"./model.ts\";\nimport { greet, Mood } from \"./lib/greet.zsc\";\n\nexport fn all(us: Array<User>) -> String { us.map((u) => greet(u, Good)).join(\", \") }\nexport fn count(us: Array<User>) -> i32 { us.len() }\n"),
    ("src/lib/greet.zsc", "import { User, hello } from \"../model.ts\";\nimport { mark } from \"./deep/mark.zsc\";\n\nexport enum Mood { Good, Bad }\nexport fn greet(u: User, m: Mood) -> String { hello(u) + match m { Good => mark(1), Bad => mark(0) } }\n"),
    ("src/lib/deep/mark.zsc", "export fn mark(n: i32) -> String { \"!\".repeat(n) }\nexport fn at(xs: Array<i32>, k: i32) -> i32 { xs[k] }\n@native export fn native_only() -> i32 { 1 }\n"),
    // (not looked at)
    ("src/node_modules/x/bad.zsc", "nope"),
    ("src/.cache/bad.zsc", "nope"),
    ("src/app.ts", "import { all, count } from \"./main.zsc\";\nimport { at, i32 } from \"./lib/deep/mark.zsc\";\nconst us = [{ name: \"ana\", age: 1 }, { name: \"bob\", age: 2 }];\nconsole.log(all(us), count(us), at([i32(7)], i32(0)));\n"),
];

#[test]
fn a_directory_is_built_to_the_same_places() {
    let d = project("tree", FILES);
    let (ok, text) = run(&d, ZSC, &["src", "-o", "dist", "--no-native-exports"]);
    assert!(ok, "{text}");
    assert!(text.starts_with("zsc: src → dist (3 files, ") && text.lines().count() == 1, "{text}");
    let mut got = vec![];
    fn list(d: &Path, root: &Path, out: &mut Vec<String>) {
        for p in std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path()) {
            if p.is_dir() { list(&p, root, out) } else { out.push(p.strip_prefix(root).unwrap().display().to_string()) }
        }
    }
    list(&d.join("dist"), &d.join("dist"), &mut got);
    got.sort();
    assert_eq!(got.join(" "), "lib/deep/mark.d.ts lib/deep/mark.js lib/greet.d.ts lib/greet.js main.d.ts main.js zsc-runtime.d.ts zsc-runtime.js");
    let read = |f: &str| std::fs::read_to_string(d.join("dist").join(f)).unwrap();
    // one runtime; the TS types from next to the output, not from `src`
    assert!(read("lib/deep/mark.js").contains("from \"../../zsc-runtime.js\""), "{}", read("lib/deep/mark.js"));
    assert!(read("lib/deep/mark.d.ts").contains("from \"../../zsc-runtime.js\""), "{}", read("lib/deep/mark.d.ts"));
    assert!(read("main.d.ts").contains("from \"./model.js\"") && read("main.d.ts").contains("from \"./zsc-runtime.js\""), "{}", read("main.d.ts"));
    assert!(read("lib/greet.d.ts").contains("from \"../model.js\""), "{}", read("lib/greet.d.ts"));

    // with source maps: a map's source is found from where the map is, and the JS is the same but for its last line
    let (ok, text) = run(&d, ZSC, &["src", "-o", "maps", "--no-native-exports", "--source-map"]);
    assert!(ok, "{text}");
    let map = |f: &str| std::fs::read_to_string(d.join("maps").join(f)).unwrap();
    for (f, source) in [("main", "../src/main.zsc"), ("lib/greet", "../../src/lib/greet.zsc"), ("lib/deep/mark", "../../../src/lib/deep/mark.zsc")] {
        assert!(map(&format!("{f}.js.map")).contains(&format!("\"sources\":[\"{source}\"]")), "{}", map(&format!("{f}.js.map")));
        let name = f.rsplit('/').next().unwrap();
        assert_eq!(map(&format!("{f}.js")), read(&format!("{f}.js")) + &format!("//# sourceMappingURL={name}.js.map\n"));
    }
    assert!(!d.join("maps/zsc-runtime.js.map").exists());

    // again, from inside, with the output inside the input
    let (ok, text) = run(&d.join("src"), ZSC, &["--no-native-exports", ".", "-o", "./out"]);
    assert!(ok, "{text}");
    let (ok, text) = run(&d.join("src"), ZSC, &["--no-native-exports", ".", "-o", "out"]);
    assert!(ok && text.contains("(3 files, "), "{text}");
    assert_eq!(std::fs::read_to_string(d.join("src/out/lib/greet.d.ts")).unwrap(), read("lib/greet.d.ts"));
    std::fs::remove_dir_all(d.join("src/out")).unwrap();

    // with TypeScript 7.1: tsc writes the rest, and the program runs
    let Ok(tsc) = std::env::var("TSC7") else {
        eprintln!("skipped: no TypeScript 7.1 (set TSC7)");
        return;
    };
    let pkg = Path::new(env!("CARGO_MANIFEST_DIR")).join("content-mapper/package.json");
    write(&d, &[
        ("node_modules/zustscript-content-mapper/package.json", &std::fs::read_to_string(pkg).unwrap()),
        ("tsconfig.json", r#"{ "contentMappers": [{ "package": "zustscript-content-mapper" }], "compilerOptions": { "strict": true, "target": "es2022", "module": "nodenext", "rootDir": "src", "outDir": "dist", "declaration": true, "rewriteRelativeImportExtensions": true, "types": [] }, "include": ["src/*.ts"] }"#),
    ]);
    // (either may be first)
    let zsc = |d: &Path| run(d, ZSC, &["src", "-o", "dist", "--no-native-exports"]);
    for first in [true, false] {
        std::fs::remove_dir_all(d.join("dist")).unwrap();
        if first {
            assert!(zsc(&d).0);
        }
        let (ok, text) = run(&d, &tsc, &["--runExternalCode"]);
        assert!(ok, "{text}");
        if !first {
            assert!(zsc(&d).0);
        }
        assert_eq!(run(&d, "node", &["dist/app.js"]), (true, "hello ana!, hello bob! 2 7\n".into()));
    }
}

#[test]
fn what_a_directory_cannot_be() {
    let d = project("tree-errors", FILES);
    // every file's errors, in order; the others are written
    write(&d, &[("src/a.zsc", "export fn a() -> i32 { \"x\" }\n"), ("src/z.zsc", "export fn z() -> i32 { gone }\n")]);
    let (ok, text) = run(&d, ZSC, &["src", "-o", "dist", "--no-native-exports"]);
    let at = |w: &str| text.find(w).unwrap_or_else(|| panic!("no {w}: {text}"));
    assert!(!ok && at("src/a.zsc:1:24") < at("src/z.zsc:1:24") && text.ends_with("zsc: 2 of 5 files not compiled\n"), "{text}");
    assert!(d.join("dist/main.js").exists() && !d.join("dist/a.js").exists());
    std::fs::remove_file(d.join("src/z.zsc")).unwrap();
    write(&d, &[("other/x.zsc", "export fn x() -> i32 { 1 }\n"), ("vendor/v.js", "export const v = () => 1;\n")]);
    for (src, want) in [
        // (as `src` and `dist` are next to each other, this is there from both)
        ("extern \"../vendor/v.js\" fn v() -> i32 = \"v\";\nexport fn a() -> i32 { v() }\n", None),
        ("import { x } from \"../other/x.zsc\";\nexport fn a() -> i32 { x() }\n", Some("\"../other/x.js\" is outside the directory that is built")),
        ("@native export fn f() -> i32 { 1 }\n", Some("--no-native-exports")),
    ] {
        write(&d, &[("one/a.zsc", src)]);
        let (ok, text) = run(&d, ZSC, &["one", "-o", "dist"]);
        assert!(ok == want.is_none() && want.is_none_or(|w| text.contains(w)), "{text}");
    }
    for (args, want) in [
        (&["src"][..], "a directory needs -o"),
        (&["src", "-o", "d", "--entry", "a"], "take one file"),
        (&["src", "-o", "d", "--emit-rust"], "take one file"),
        (&["vendor", "-o", "d"], "no .zsc file"),
    ] {
        let (ok, text) = run(&d, ZSC, args);
        assert!(!ok && text.contains(want), "{args:?}: {text}");
    }
    assert!(!d.join("d").exists());
    write(&d, &[("src/a.ts", "export const a = 1;\n")]);
    let (ok, text) = run(&d, ZSC, &["src", "-o", "dist"]);
    assert!(!ok && text.contains("src/a.zsc and src/a.ts would both be dist/a.js"), "{text}");
}
