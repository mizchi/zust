//! The front end as one call: parse, imports, check. The compiler (main.rs), the playground and an editor share it.
//!
//! It is safe to run on a file being edited:
//! - it writes nothing and runs nothing (it reads the file's imports, through [`Sources`]);
//! - nesting is bounded in the parser, so a source cannot overflow the stack ([`STACK`]);
//! - a syntax error costs its own declaration only. The others are checked, and an error is reported only when it
//!   would be there in the repaired file as well: one in a declaration that uses, directly or through others, a name
//!   that a broken declaration or a failed import was to declare is left out.

use crate::ast::{self, Item, Pos};
use crate::check::{Checker, Info, Notes};
use crate::parse::{Parser, Segment};
use crate::symbols;
use crate::link::{self, Linked};
use crate::tsimport::TsError;
use crate::zscimport::Module;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};

/// The stack the front end and the emitters need for the deepest source the parser accepts: run them in a thread
/// of this size (the memory is only reserved)
pub const STACK: usize = 512 << 20;

/// The largest file an import reads
const MAX_FILE: u64 = 16 << 20;

/// Where the text of an imported file comes from: the unsaved text an editor holds, else the disk
#[derive(Default, Clone)]
pub struct Sources {
    given: Vec<(PathBuf, Arc<str>)>,
    /// `given` by [`Sources::key`]: made when first read, as the disk it asks may be slow
    open: OnceLock<HashMap<PathBuf, (PathBuf, Arc<str>)>>,
    /// the files read from the disk (`--deps`), those of its clones too
    pub seen: Arc<Mutex<BTreeSet<PathBuf>>>,
}

impl Sources {
    /// The text of `path` from here on, whatever the disk holds (`path` may not exist there yet)
    #[allow(dead_code)]
    pub fn open(&mut self, path: &Path, text: Arc<str>) {
        self.given.push((path.to_path_buf(), text));
        self.open = OnceLock::new();
    }

    /// One name per file: its canonical path (of the directory it would be in, for one not on the disk)
    pub fn key(&self, path: &Path) -> PathBuf {
        if let Ok(p) = std::fs::canonicalize(path) {
            return p;
        }
        let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        match (std::fs::canonicalize(dir), path.file_name()) {
            (Ok(d), Some(f)) => d.join(f),
            _ => path.to_path_buf(),
        }
    }

    /// The text the editor holds of a file, and the path it was opened by
    fn opened(&self, path: &Path) -> Option<&(PathBuf, Arc<str>)> {
        self.open.get_or_init(|| self.given.iter().map(|g| (self.key(&g.0), g.clone())).collect()).get(&self.key(path))
    }

    /// The path of the file whose text [`Sources::read`] gives: of two names of it, the one that was opened
    #[allow(dead_code)]
    pub fn name(&self, path: &Path) -> PathBuf {
        self.opened(path).map_or_else(|| self.key(path), |o| o.0.clone())
    }

    /// (a device or a pipe is refused: reading one may never end)
    pub fn read(&self, path: &Path) -> io::Result<String> {
        if let Some((_, t)) = self.opened(path) {
            return Ok(t.to_string());
        }
        // (before it is opened, as opening a pipe may not end; and the opened one, which may be another by then)
        let regular = |m: std::fs::Metadata| if m.is_file() { Ok(()) } else { Err(io::Error::other("not a regular file")) };
        regular(std::fs::metadata(path)?)?;
        let f = std::fs::File::open(path)?;
        regular(f.metadata()?)?;
        self.seen.lock().unwrap().insert(self.key(path));
        let mut b = vec![];
        f.take(MAX_FILE + 1).read_to_end(&mut b)?;
        if b.len() as u64 > MAX_FILE {
            return Err(io::Error::other(format!("larger than {} MB", MAX_FILE >> 20)));
        }
        String::from_utf8(b).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "stream did not contain valid UTF-8"))
    }
}

/// What a pass over the imports gives: the items with what the imports bring, and the errors
pub struct Expanded {
    pub items: Vec<Item>,
    /// each with the import it comes from. Such an import may bring less to `items` than it names
    pub errors: Vec<(Pos, TsError)>,
    /// the zustscript modules read
    pub modules: Vec<Rc<Module>>,
}

impl Expanded {
    /// `starts`: each import, and how many errors there were before it
    pub fn new(items: Vec<Item>, errors: Vec<TsError>, starts: Vec<(Pos, usize)>) -> Expanded {
        let import = |k: usize| starts.iter().rev().find(|s| s.1 <= k).map_or(Pos::default(), |s| s.0);
        let errors = errors.into_iter().enumerate().map(|(k, e)| (import(k), e)).collect();
        Expanded { items, errors, modules: vec![] }
    }

    /// The items, if every import worked
    pub fn all(self) -> Result<Vec<Item>, Vec<TsError>> {
        if self.errors.is_empty() { Ok(self.items) } else { Err(self.errors.into_iter().map(|e| e.1).collect()) }
    }
}

pub type Diag = (Pos, String);

pub struct Analysis {
    /// The file's items, its imports' and the prelude's; complete when `ok()`
    pub items: Vec<Item>,
    pub info: Info,
    /// Syntax and type errors, in the order of the file
    pub errors: Vec<Diag>,
    /// The imports' errors, each with its import: in the file the error names, or (`file: None`) in this one
    pub imports: Vec<(Pos, TsError)>,
    pub warnings: Vec<Diag>,
    /// (empty unless the target asks for it)
    pub index: symbols::Index,
    /// The file with the modules it imports, if it has a native side (or the target is Rust) and no error
    pub linked: Option<Linked>,
}

impl Analysis {
    pub fn ok(&self) -> bool {
        self.errors.is_empty() && self.imports.is_empty()
    }
}

/// Which outputs the file is checked for
#[derive(Clone, Copy, Default)]
pub struct Target<'a> {
    /// `--emit-rust`: every function becomes Rust
    pub rust: bool,
    /// `--all-js`: an `@wasm fn` is an error
    pub js_only: bool,
    /// `--entry`: the exports the build takes (empty: all)
    pub entries: &'a [String],
    /// an editor will ask about the names
    pub index: bool,
}

/// Checks the module `src`. `path`: its file, which its imports are relative to and which they cannot import
pub fn analyze(src: &str, path: &Path, sources: &Sources, target: Target) -> Analysis {
    let mut parser = Parser::new(src);
    let (items, segs, mut errors) = parser.file_recovering();
    let base = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let decls = target.index.then(|| symbols::decls(&items, &parser.names, src));
    let native = target.rust || crate::target::has_native(&items);
    let zsc = crate::zscimport::expand(items, &base, &mut vec![sources.key(path)], sources, native);
    let ts = crate::tsimport::expand(zsc.items, &base, sources);
    let mut imports = zsc.errors;
    imports.extend(ts.errors);
    let failed: Vec<Pos> = imports.iter().map(|e| e.0).collect();
    let mut items = ast::with_prelude(ts.items);
    let named = crate::variants::positional(&mut items, &mut parser.names);

    let mut found = if target.js_only && target.entries.is_empty() { crate::check::js_target_errors(&items) } else { vec![] };
    let mut warnings = vec![];
    let mut info = Info::default();
    let mut index = symbols::Index::default();
    // (one target error is enough: the checker's answers are for a file the target takes)
    if found.is_empty() {
        let mut ck = Checker::new();
        ck.errors = named;
        ck.warnings = std::mem::take(&mut parser.names.warnings);
        ck.notes = target.index.then(|| Notes::new(parser.names));
        ck.check_file(&items, target.rust);
        if let Some(d) = &decls {
            index = symbols::index(src, d, &items, &ck, &base, sources);
        }
        found = ck.errors;
        warnings = ck.warnings;
        info = ck.info;
        if !errors.is_empty() || !failed.is_empty() {
            // (a declaration broken in its head may have had any name, and an import brings the types its types use
            // without naming them: a name nothing declares may be one of those)
            let known = failed.is_empty() && segs.iter().all(|s| s.named);
            let missing = if known { vec![] } else { ck.unknown };
            let trusted = trusted(&segs, &failed, missing);
            found.retain(|(p, _)| trusted(*p));
            warnings.retain(|(p, _)| trusted(*p));
        }
    }
    errors.extend(found);
    let mut linked = None;
    if errors.is_empty() && imports.is_empty() {
        linked = native.then(|| link::link(sources.key(path), src, &items, &info, &zsc.modules));
        match &linked {
            None => errors = crate::target::check(&items, &info, target, None),
            Some(l) => (errors, imports) = l.files.split(crate::target::check(&l.items, &l.info, target, Some(&l.files))),
        }
    }
    Analysis { linked, items, info, errors: sorted(errors), imports, warnings: sorted(warnings), index }
}

/// Is a diagnostic at a position one of the repaired file too: is its declaration free of names whose declarations
/// are missing
fn trusted(segs: &[Segment], failed: &[Pos], missing: Vec<String>) -> impl Fn(Pos) -> bool {
    let at = |p: Pos| (p.line, p.col);
    let inside = |s: &Segment, p: Pos| at(s.start) <= at(p) && at(p) < at(s.end);
    let mut names: HashSet<String> = missing.into_iter().collect();
    let mut bad: Vec<bool> = segs.iter().map(|s| s.broken || failed.iter().any(|p| inside(s, *p))).collect();
    for (s, _) in segs.iter().zip(&bad).filter(|x| *x.1) {
        names.extend(s.names.iter().cloned());
    }
    loop {
        let more: Vec<usize> = (0..segs.len()).filter(|&k| !bad[k] && segs[k].idents.iter().any(|w| names.contains(w))).collect();
        if more.is_empty() {
            break;
        }
        for k in more {
            bad[k] = true;
            names.extend(segs[k].names.iter().cloned());
        }
    }
    let good: Vec<(Pos, Pos)> = segs.iter().zip(&bad).filter(|x| !*x.1).map(|(s, _)| (s.start, s.end)).collect();
    move |p| good.iter().any(|(a, b)| at(*a) <= at(p) && at(p) < at(*b))
}

/// Diagnostics in the order of the file, each once
pub fn sorted(mut v: Vec<Diag>) -> Vec<Diag> {
    v.sort_by_key(|e| (e.0.line, e.0.col));
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn messages(src: &str) -> Vec<String> {
        with_sources(src, &Sources::default())
    }

    fn with_sources(src: &str, sources: &Sources) -> Vec<String> {
        let a = analyze(src, Path::new("/nonexistent/main.zsc"), sources, Target::default());
        let imports = a.imports.iter().map(|(_, e)| format!("{}: {}", e.file.as_ref().map_or("import", |f| &f.0), e.msg));
        a.errors.iter().map(|(p, m)| format!("{}: {m}", p.line)).chain(imports).collect()
    }

    /// Runs with the stack the compiler has (a test thread's is 2 MB)
    fn deep<R: Send>(f: impl FnOnce() -> R + Send) -> R {
        std::thread::scope(|s| std::thread::Builder::new().stack_size(STACK).spawn_scoped(s, f).unwrap().join().unwrap())
    }

    #[test]
    fn a_syntax_error_does_not_hide_the_other_declarations() {
        let got = messages("fn a() -> i32 { let }\n\nfn b() -> i32 { \"x\" }\nfn c() -> i32 { 1 + }\nfn d() -> i32 { nope }\n");
        assert_eq!(got, ["1: expected a pattern, found `}`", "3: type mismatch: expected i32, found String", "4: expected an expression, found `}`", "5: unknown name `nope`"]);
    }

    #[test]
    fn users_of_a_broken_declaration_are_not_reported() {
        // (`c` is wrong too, but whether through `a` cannot be known)
        let got = messages("fn a() -> i32 { let }\nfn b() -> i32 { a() }\nfn c() -> i32 { b(1) }\nfn d() -> i32 { \"x\" }\n");
        assert_eq!(got, ["1: expected a pattern, found `}`", "4: type mismatch: expected i32, found String"]);
        let got = messages("enum Shape { Circle(f64), Square(f64 }\nfn area(s: Shape) -> f64 { match s { Circle(r) => r, Square(w) => w } }\nfn unit() -> f64 { area(Circle(1.0)) }\nfn e() -> i32 { \"x\" }\n");
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got[1].starts_with("4: type mismatch"), "{got:?}");
        // (`cou` was `count`)
        let got = messages("fn cou(-> i32 { 1 }\nfn b() -> i32 { count() }\nfn d() -> i32 { \"x\" }\n");
        assert_eq!(got.len(), 2, "{got:?}");
        let got = messages("type P = { x: i32 }\nimpl P {\n  fn twice(self) -> i32 { self.x * }\n}\nfn f(p: P) -> i32 { p.twice() }\n");
        assert_eq!(got.len(), 1, "{got:?}");
    }

    #[test]
    fn an_unclosed_brace_is_one_error() {
        let got = messages("fn a() -> i32 {\n  if true { 1\n\nfn b() -> i32 { 2 }\n\nexport fn c() -> i32 { \"x\" }\n");
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got[1].starts_with("6: type mismatch"), "{got:?}");
    }

    #[test]
    fn text_without_an_end_is_not_read_as_declarations() {
        for src in ["wasm {\nfn helper(v: Vec<i32>) -> usize { v.len()\nfn other() {}\n", "/* old:\nfn a() -> i32 { \"x\" }\n", "fn f() -> i32 { 1 /* \n}\nfn a() -> i32 { \"x\" }\n"] {
            let got = messages(src);
            assert_eq!(got.len(), 1, "{src}: {got:?}");
        }
        // (nor is a comment that ends)
        let got = messages("fn a() -> i32 { let }\n/*\nfn b() -> i32 { \"x\" }\n*/\nfn c() -> i32 { 1 }\n");
        assert_eq!(got.len(), 1, "{got:?}");
        // (a Rust signature that does not cross the boundary leaves the rest of the file)
        let got = messages("wasm fn f(x: Rc<i32>) -> i32 { 1 }\nfn c() -> i32 { \"x\" }\n");
        assert_eq!(got.len(), 2, "{got:?}");
    }

    #[test]
    fn a_failed_import_does_not_make_errors_elsewhere() {
        let src = "import { area } from \"./gone.zsc\";\nfn a() -> f64 { area(1.0) }\nfn p(u: Implied) -> i32 { u.x }\nfn b() -> i32 { \"x\" }\n";
        let got = messages(src);
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got[0].starts_with("4: type mismatch") && got[1].contains("gone.zsc"), "{got:?}");
    }

    #[test]
    fn imports_read_the_open_text() {
        let mut s = Sources::default();
        let src = "import { area } from \"./lib.zsc\";\nexport fn a() -> f64 { area(1.0) }\n";
        s.open(Path::new("/nonexistent/lib.zsc"), "export fn area(r: f64) -> f64 { r }".into());
        assert_eq!(with_sources(src, &s), Vec::<String>::new());
        s.open(Path::new("/nonexistent/lib.zsc"), "export fn area(r: String) -> f64 { 1.0 }".into());
        assert_eq!(with_sources(src, &s), ["2: type mismatch: expected String, found {float}"]);
        s.open(Path::new("/nonexistent/lib.zsc"), "export fn area(r: f64) -> f64 { \"x\" }".into());
        let got = with_sources(src, &s);
        assert!(got.len() == 1 && got[0].contains("lib.zsc: type mismatch"), "{got:?}");
    }

    #[test]
    fn a_failed_import_may_have_brought_a_patterns_record() {
        let lib = "type Hidden = { x: i32 }\nexport fn make() -> Option<Hidden> { None }\n";
        let src = "import { make } from \"./lib.zsc\";\nfn f() -> i32 { match None { Some(Hidden { .. }) => 1, None => 0 } }\n";
        let mut s = Sources::default();
        s.open(Path::new("/nonexistent/lib.zsc"), lib.into());
        assert_eq!(with_sources(src, &s), Vec::<String>::new());
        let got = messages(src);
        assert!(got.len() == 1 && got[0].contains("lib.zsc"), "{got:?}");
        assert!(messages(src.split_once('\n').unwrap().1).contains(&"1: `Hidden` is not a record type".to_string()));
    }

    #[test]
    fn a_line_comment_opens_no_block_comment() {
        let got = messages("fn bad() -> i32 { let }\n// /*\nfn good() -> i32 { \"x\" }\n");
        assert!(got.len() == 2 && got[1].starts_with("3: type mismatch"), "{got:?}");
    }

    /// A .ts file being typed: every prefix of the ones the tests have
    #[test]
    fn an_unfinished_ts_file_does_not_panic() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ts");
        let mut files: Vec<String> = std::fs::read_dir(dir).unwrap().map(|p| std::fs::read_to_string(p.unwrap().path()).unwrap()).collect();
        files.push("export interface A { x: number }\nexport interface A<T> extends B<T> { readonly x: T[] }".into());
        for text in files {
            let w: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
            let mut names: Vec<&str> = w.windows(2).filter(|w| w[0] == "interface" || w[0] == "type").map(|w| w[1]).collect();
            names.sort();
            names.dedup();
            for (i, _) in text.char_indices() {
                for n in names.iter().filter(|n| text[..i].contains(**n)) {
                    let mut s = Sources::default();
                    s.open(Path::new("/nonexistent/m.ts"), text[..i].into());
                    with_sources(&format!("import type {{ {n} }} from \"./m.ts\";\n"), &s);
                }
            }
        }
        let mut s = Sources::default();
        s.open(Path::new("/nonexistent/m.ts"), "export interface A".into());
        let got = with_sources("import type { A } from \"./m.ts\";\n", &s);
        assert!(got.len() == 1 && got[0].contains("`A` has no `{ .. }`"), "{got:?}");
    }

    #[test]
    #[cfg(unix)]
    fn an_import_of_a_device_is_refused() {
        let got = messages("import type { A } from \"./../dev/zero\";\n");
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(Sources::default().read(Path::new("/dev/zero")).is_err());
    }

    /// Every way to make a deep tree is an error, and the deepest tree accepted goes through the checker
    #[test]
    fn nesting_is_bounded() {
        deep(|| {
            let n = 100_000;
            let body = |s: String| format!("fn f() -> i32 {{ {s} }}\nfn g() -> i32 {{ \"x\" }}\n");
            let nest = |a: &str, x: &str, b: &str, n: usize| format!("{}{x}{}", a.repeat(n), b.repeat(n));
            let cases = [
                body(nest("(", "1", ")", n)),
                body(nest("[", "1", "]", n)),
                body(nest("{ ", "1", " }", n)),
                body(nest("-", "1", "", n)),
                body(nest("1 + ", "1", "", n)),
                body(nest("", "x", ".y", n)),
                body(nest("", "x", "()", n)),
                body(nest("", "x", "()?", n)),
                body(nest("", "x", " |> f", n)),
                body(nest("", "1", " as i32", n)),
                body(nest("(x) => ", "1", "", n)),
                body(nest("if a { 1 } else ", "{ 2 }", "", n)),
                body(nest("<a>", "", "</a>", n)),
                body(nest("<a b={", "1", "}/>", n)),
                body(nest("`${", "1", "}`", n)),
                body(format!("let {} = 1; 2", nest("(", "a", ",)", n))),
                format!("type T = {{ x: {} }}\nfn g() -> i32 {{ \"x\" }}\n", nest("Array<", "i32", ">", n)),
            ];
            for src in &cases {
                let got = messages(src);
                assert!(got.len() == 2 && got[0].contains("nested too deeply") && got[1].starts_with("2: type mismatch"), "{}..: {got:?}", &src[..60]);
            }
            for src in [body(nest("1 + ", "1", "", 1900)), body(nest("(", "1", ")", 200)), body(nest("if true { 1 } else ", "{ 2 }", "", 400))] {
                assert_eq!(messages(&src).len(), 1, "{}", &src[..60]);
            }
        })
    }

    /// The examples have no errors, so after one edit that breaks the syntax, any error but the syntax's is a false
    /// one. (And no edit makes the checker panic)
    #[test]
    fn one_broken_place_gives_no_false_errors() {
        deep(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR"));
            // (another set of edits: ZSC_EDITS=1, 2, ..)
            let offset: usize = std::env::var("ZSC_EDITS").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
            let (mut broken, mut wrong) = (0, vec![]);
            for dir in ["examples", "tests", "tests/modules"] {
                for f in std::fs::read_dir(root.join(dir)).unwrap() {
                    let f = f.unwrap().path();
                    if f.extension().is_none_or(|e| e != "zsc") {
                        continue;
                    }
                    let src = std::fs::read_to_string(&f).unwrap();
                    if !analyze(&src, &f, &Sources::default(), Target::default()).ok() {
                        continue;
                    }
                    let src: Vec<char> = src.chars().collect();
                    for (n, k) in (offset..src.len()).step_by(41).enumerate() {
                        let cut: String = src[..k].iter().collect();
                        let del = [1, 2, 5, 9][n % 4];
                        let ins = ["", "{", "}", "(", ")", ".", "\"", "`", "<", "let ", "/*", "é😀", "= "][n % 13];
                        let rest: String = src[(k + if ins.is_empty() { del } else { 0 }).min(src.len())..].iter().collect();
                        let text = format!("{cut}{ins}{rest}");
                        let syntax = Parser::new(&text).file_recovering().2.len();
                        let a = analyze(&text, &f, &Sources::default(), Target { index: true, ..Target::default() });
                        if syntax > 0 {
                            broken += 1;
                            if a.errors.len() != syntax || syntax > 1 {
                                wrong.push(format!("{} at {k} ({ins:?}, {del}): {:?}", f.display(), a.errors));
                            }
                        }
                    }
                }
            }
            assert!(broken > 500, "{broken}");
            assert!(wrong.is_empty(), "{} of {broken}:\n{}", wrong.len(), wrong.join("\n"));
        })
    }
}
