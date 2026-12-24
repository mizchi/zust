//! What an editor can offer at a place in a file being typed (completion).
//!
//! A name of our own ([`MARK`]) is put at the place, and the file is checked: the checker says what it met there
//! ([`Place`]), so what is offered is what it would accept. The text around the place is often not a program yet
//! (`p.`). When its declaration does not parse with the name in it, the declaration is cut after the name, and what is
//! open there is closed ([`Parser::file_cut`]).
//!
//! After a `.`, a type that is not known gives nothing: a guess would be wrong in the text.

use crate::analysis::Sources;
use crate::ast::{self, Item, Pos};
use crate::check::{BOUNDS, Checker, MARK, MemberOf, Place, TYPED, Ty, Want};
use crate::parse::Parser;
use crate::symbols::{self, Finder};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Local,
    Field,
    Method,
    Function,
    Record,
    Enum,
    Variant,
    Type,
    Param,
    Bound,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Completion {
    pub label: String,
    pub kind: Kind,
    /// its declaration, or its type
    pub detail: String,
    /// the comment above its declaration
    pub doc: String,
    /// those of a lower group come first: what is nearest to the place
    pub group: u8,
}

/// `at`: an offset in bytes. The word there is what is being typed: the names are those that can stand in its place
pub fn complete(src: &str, at: usize, path: &Path, sources: &Sources) -> Vec<Completion> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let start = at - src[..at].chars().rev().take_while(|c| word(*c)).map(char::len_utf8).sum::<usize>();
    let end = at + src[at..].chars().take_while(|c| word(*c)).map(char::len_utf8).sum::<usize>();
    let (before, after) = (&src[..start], &src[end..]);
    if src[start..].starts_with(|c: char| c.is_ascii_digit()) {
        return vec![];
    }
    // (`1.`: the start of a number, not of a method's name. `t.1.` is a field's)
    if let Some(b) = before.strip_suffix('.') {
        let head = b.trim_end_matches(word);
        if b.len() > head.len() && b[head.len()..].chars().all(|c| c.is_ascii_digit()) && !head.ends_with('.') {
            return vec![];
        }
    }
    let whole = format!("{before}{MARK}{after}");
    let mut p = Parser::new(&whole);
    let items = p.file_recovering().0;
    if let Some(found) = answer(&whole, items, &p, path, sources) {
        return found;
    }
    let head = format!("{before}{MARK}");
    let rest: String = match Parser::new(&whole).next_item(head.chars().count()) {
        Some(k) => whole.chars().skip(k).collect(),
        None => String::new(),
    };
    let mut p = Parser::new(&head);
    let items = p.file_cut(&rest);
    answer(&format!("{head}\n{rest}"), items, &p, path, sources).unwrap_or_default()
}

/// None: the checker did not come to the place
fn answer(src: &str, items: Vec<Item>, p: &Parser, path: &Path, sources: &Sources) -> Option<Vec<Completion>> {
    let base = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    for it in &items {
        if let Item::ImportType { names, from, values, .. } = it
            && names.iter().any(|n| n.0 == MARK)
        {
            return Some(importable(names, from, *values, path, &base, sources));
        }
    }
    let decls = symbols::decls(&items, &p.names, src);
    let zsc = crate::zscimport::expand(items, &base, &mut vec![sources.key(path)], sources, false).items;
    let items = ast::with_prelude(crate::tsimport::expand(zsc, &base, sources).items);
    let mut ck = Checker::new();
    ck.want = Some(Want::default());
    ck.check_file(&items, false);
    let (place, within) = ck.take_place()?;
    let f = symbols::finder(&decls, &items, &base, sources);
    let mut out = Offer { ck, f, out: vec![] };
    if let (Some(t), Place::Name(_) | Place::Type(_)) = (within, &place) {
        out.add("Self", Kind::Type, t, 1);
    }
    out.offer(place);
    let mut out = out.out;
    out.retain(|c| c.label != MARK && !c.label.contains(MARK));
    // (the name given to a parameter that is a pattern is not in the text)
    let words: std::collections::HashSet<&str> = src.split(|c: char| !(c.is_alphanumeric() || c == '_')).collect();
    out.retain(|c| c.kind != Kind::Local || words.contains(c.label.as_str()));
    let mut seen = std::collections::HashSet::new();
    out.retain(|c| seen.insert((c.label.clone(), c.kind == Kind::Field)));
    Some(out)
}

struct Offer<'a> {
    ck: Checker,
    f: Finder<'a>,
    out: Vec<Completion>,
}

impl Offer<'_> {
    fn add(&mut self, label: &str, kind: Kind, detail: String, group: u8) {
        self.out.push(Completion { label: label.to_string(), kind, detail, doc: String::new(), group });
    }

    /// With its declaration's text and comment, or else `detail`
    fn declared(&mut self, label: &str, kind: Kind, (is_type, owner, member): (bool, &str, &str), detail: impl FnOnce() -> String, group: u8) {
        let (doc, code) = match self.f.find(is_type, owner, member) {
            Some((text, _)) => split_doc(&text),
            None => (String::new(), detail()),
        };
        self.out.push(Completion { label: label.to_string(), kind, detail: code, doc, group });
    }

    fn offer(&mut self, place: Place) {
        match place {
            Place::Member(t) => {
                let t = self.ck.resolve(&t);
                for (m, mt, of) in self.ck.members(&t) {
                    let (kind, group) = match of {
                        MemberOf::Field => (Kind::Field, 0),
                        MemberOf::Extern => (Kind::Method, 0),
                        MemberOf::Impl => (Kind::Method, 1),
                        MemberOf::Builtin => (Kind::Method, 2),
                    };
                    let detail = if of == MemberOf::Field { format!("{m}: {}", self.show(&mt)) } else { symbols::method(&self.ck, m.clone(), &mt) };
                    self.add(&m, kind, detail, group);
                    if let (MemberOf::Impl, Ty::Named(n, _)) = (of, &t)
                        && let Some((text, _)) = self.f.find(false, &format!("{n}${m}"), "")
                    {
                        self.out.last_mut().unwrap().doc = split_doc(&text).0;
                    }
                }
            }
            Place::Name(locals) => {
                for (n, t) in locals {
                    let detail = format!("{n}: {}", self.show(&t));
                    self.add(&n, Kind::Local, detail, 0);
                }
                for p in self.ck.numeric_params() {
                    self.add(&p, Kind::Param, "a type parameter".into(), 1);
                }
                self.functions("", |_, _| true);
                self.types(false);
                self.variants(|_, e| !e.is_effect());
                for b in ["range", "json_encode", "json_decode"] {
                    let sig = match b {
                        "range" => "fn range(i32, i32) -> Array<i32>",
                        "json_encode" => "fn json_encode(T) -> String",
                        _ => "fn json_decode(String) -> Result<T, String>",
                    };
                    self.add(b, Kind::Function, sig.into(), 2);
                }
                for (n, _) in TYPED {
                    self.add(n, Kind::Type, String::new(), 2);
                }
            }
            Place::Assigned(locals) => {
                for (n, t) in locals {
                    let detail = format!("{n}: {}", self.show(&t));
                    self.add(&n, Kind::Local, detail, 0);
                }
            }
            Place::Type(params) => {
                for p in params {
                    self.add(&p, Kind::Param, "a type parameter".into(), 0);
                }
                self.types(true);
                for n in ["i32", "u32", "i64", "f32", "f64", "bool", "String", "Array", "Promise", "Jsx"].into_iter().chain(TYPED.iter().map(|t| t.0)) {
                    self.add(n, Kind::Type, String::new(), 2);
                }
            }
            Place::Bound => BOUNDS.iter().for_each(|b| self.add(b, Kind::Bound, String::new(), 0)),
            Place::Path(tn) => {
                self.variants(|n, _| n == tn);
                self.functions(&format!("{tn}$"), |_, _| true);
                for f in self.ck.path_builtins(&tn) {
                    let args = match *f {
                        "zeros" => "i32",
                        "from" if tn == "Map" => "Array<(K, V)>",
                        "from" if tn == "Set" => "Array<K>",
                        "from" => "Array",
                        _ => "",
                    };
                    self.add(f, Kind::Function, format!("fn {tn}::{f}({args}) -> {tn}"), 2);
                }
            }
            Place::Field(record, used, attrs) => {
                let fields = record.map(|t| self.ck.resolve(&t)).map(|t| self.ck.members(&t)).unwrap_or_default();
                for (n, t, of) in fields {
                    if of == MemberOf::Field && !used.contains(&n) {
                        let detail = format!("{n}: {}", self.show(&t));
                        self.add(&n, Kind::Field, detail, 0);
                    }
                }
                if attrs && !used.iter().any(|u| u == "key") {
                    self.add("key", Kind::Field, String::new(), 2);
                }
            }
            Place::Pattern(t, always) => match self.ck.resolve(&t) {
                Ty::Named(n, _) if self.ck.info.records.contains_key(&n) => self.declared(&n, Kind::Record, (true, &n, ""), String::new, 0),
                Ty::Named(n, _) if !always => self.variants(|e, d| e == n && !d.is_effect()),
                Ty::Bool if !always => ["true", "false"].iter().for_each(|b| self.add(b, Kind::Variant, "bool".into(), 0)),
                // (`if let Some(x) = ..`: written before its value)
                Ty::Var(_) => {
                    if !always {
                        self.variants(|_, e| !e.is_effect());
                    }
                    let mut rs: Vec<String> = self.ck.info.records.keys().filter(|n| crate::check::anon_fields(n).is_none()).cloned().collect();
                    rs.sort();
                    rs.iter().for_each(|r| self.declared(r, Kind::Record, (true, r, ""), String::new, 1));
                }
                _ => {}
            },
            Place::Operation(of) => {
                self.variants(|n, e| e.is_effect() && of.as_ref().is_none_or(|o| o == n));
                if of.is_none() {
                    let mut es: Vec<String> = self.ck.info.enums.iter().filter(|e| e.1.is_effect()).map(|e| e.0.clone()).collect();
                    es.sort();
                    for e in es {
                        self.declared(&e, Kind::Enum, (true, &e, ""), String::new, 1);
                    }
                }
            }
            Place::Component => self.functions("", |n, ck| ck.is_component(n)),
        }
    }

    fn show(&self, t: &Ty) -> String {
        symbols::holes(&self.ck.show(t))
    }

    /// The functions `keep` takes: those of the file, or (`within`: `Point$`) of the type's `impl`s
    fn functions(&mut self, within: &str, keep: impl Fn(&str, &Checker) -> bool) {
        let i = &self.ck.info;
        let mut ns: Vec<String> = i.fns.keys().chain(i.externs.keys()).chain(i.wasm.keys()).chain(i.native.keys()).filter(|n| n.strip_prefix(within).is_some_and(|n| !n.contains('$')) && keep(n, &self.ck)).cloned().collect();
        ns.sort();
        for n in ns {
            self.declared(&n[within.len()..], Kind::Function, (false, &n, ""), String::new, 1);
        }
    }

    /// The variants of the enums `keep` takes, in their order
    fn variants(&mut self, keep: impl Fn(&str, &crate::check::EnumDef) -> bool) {
        let mut es: Vec<(String, Vec<String>)> = self.ck.info.enums.iter().filter(|(n, e)| keep(n, e)).map(|(n, e)| (n.clone(), e.variants.iter().map(|v| v.0.clone()).collect())).collect();
        es.sort();
        for (e, vs) in es {
            for v in vs {
                self.declared(&v, Kind::Variant, (true, &e, &v), String::new, 1);
            }
        }
    }

    /// The types: all (`written`), or those an expression starts with (`Point { .. }`, `Shape::Dot`, `Map::new()`)
    fn types(&mut self, written: bool) {
        let i = &self.ck.info;
        let mut ns: Vec<(String, Kind)> = i.records.keys().filter(|n| crate::check::anon_fields(n).is_none()).map(|n| (n.clone(), Kind::Record)).collect();
        ns.extend(i.enums.iter().filter(|e| !e.1.is_effect()).map(|e| (e.0.clone(), Kind::Enum)));
        if written {
            ns.extend(i.ext_types.keys().chain(i.aliases.keys()).map(|n| (n.clone(), Kind::Type)));
        }
        ns.sort_by(|a, b| a.0.cmp(&b.0));
        for (n, kind) in ns {
            self.declared(&n, kind, (true, &n, ""), String::new, 1);
        }
        for n in ["Map", "Set"] {
            if self.ck.path_builtins(n).len() == 2 {
                self.add(n, Kind::Type, String::new(), 2);
            }
        }
    }
}

/// The comment lines above a declaration, and the declaration
fn split_doc(text: &str) -> (String, String) {
    let n = text.split_inclusive('\n').take_while(|l| l.starts_with("//")).map(str::len).sum::<usize>();
    (text[..n].trim_end().to_string(), text[n..].to_string())
}

/// The names `import { .. } from ".."` can take from the file, besides those it takes: what an import of each gives
/// without an error
fn importable(names: &[(String, Pos)], from: &str, values: bool, path: &Path, base: &Path, sources: &Sources) -> Vec<Completion> {
    let file = base.join(from);
    let std = crate::stdlib::is_std(from);
    let zsc = std || from.ends_with(".zsc");
    let mut all: Vec<String> = if std {
        let items = crate::stdlib::items(from).unwrap_or_default();
        items.into_iter().filter_map(|it| if let Item::NativeFn { name, .. } = it { Some(name) } else { None }).collect()
    } else if zsc { symbols::declared_in(&file, sources) } else { crate::tsimport::declared(&file, sources) };
    all.retain(|n| !names.iter().any(|x| x.0 == *n));
    all.sort();
    all.dedup();
    // (each at a line of its own, which its error names)
    let asked = all.iter().enumerate().map(|(k, n)| (n.clone(), Pos { line: k as u32 + 2, col: 0 })).collect();
    let import = Item::ImportType { names: asked, from: from.to_string(), values, pos: Pos { line: 1, col: 0 } };
    let got = crate::zscimport::expand(vec![import], base, &mut vec![sources.key(path)], sources, false);
    let got = if zsc { got } else { crate::tsimport::expand(got.items, base, sources) };
    let bad: Vec<u32> = got.errors.iter().filter(|e| e.1.file.is_none()).map(|e| e.1.pos.line).collect();
    if bad.contains(&1) {
        return vec![];
    }
    let mut out = vec![];
    for (k, n) in all.iter().enumerate() {
        let item = got.items.iter().find(|it| matches!(it, Item::Record { name, .. } | Item::Enum { name, .. } | Item::ExternType { name, .. } | Item::Alias { name, .. } | Item::Extern { name, .. } | Item::NativeFn { name, .. } if name == n));
        let Some(item) = item.filter(|_| !bad.contains(&(k as u32 + 2))) else { continue };
        let kind = match item {
            Item::Record { .. } => Kind::Record,
            Item::Enum { .. } => Kind::Enum,
            Item::Extern { .. } | Item::NativeFn { .. } => Kind::Function,
            _ => Kind::Type,
        };
        let detail = match item {
            Item::Extern { .. } => symbols::ts_fn(item).unwrap_or_default(),
            it => symbols::code(it),
        };
        out.push(Completion { label: n.clone(), kind, detail, doc: String::new(), group: 0 });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::{STACK, Target, analyze};
    use crate::symbols::Def;

    /// The labels at the `^`, which marks the end of what is typed in the line above it
    fn at_mark(src: &str, sources: &Sources) -> Vec<Completion> {
        let k = src.find('^').unwrap();
        let line = src[..k].rfind('\n').unwrap();
        let col = src[line + 1..k].chars().count();
        let above = src[..line].rfind('\n').map_or(0, |n| n + 1);
        let after = src[k..].find('\n').map_or(src.len(), |n| k + n);
        let text = format!("{}{}", &src[..line], &src[after..]);
        let at = above + src[above..line].char_indices().nth(col).map_or(line - above, |c| c.0);
        complete(&text, at, Path::new("/nonexistent/main.zsc"), sources)
    }

    fn labels(src: &str) -> String {
        let mut v = at_mark(src, &Sources::default());
        // (the language's own are many)
        v.retain(|c| c.group < 2);
        v.iter().map(|c| c.label.as_str()).collect::<Vec<_>>().join(" ")
    }

    const TYPES: &str = "\
type P = { x: i32, name: String }
enum Shape { Dot, Circle(f64) }
enum Log { Say(String) -> (), Ask() -> i32 }
type Props = { title: String, onPick: (id: i32) => () }
impl P { fn sum(self) -> i32 { self.x } fn zero_p() -> P { P { x: 0, name: \"\" } } }
fn Card(p: Props) -> Jsx { <p>{p.title}</p> }
";

    fn in_types(s: &str) -> String {
        labels(&format!("{TYPES}{s}"))
    }

    #[test]
    fn what_can_stand_at_a_place() {
        // (nothing after it yet, on a line or in the file)
        assert_eq!(in_types("fn f(p: P) -> i32 {\n  p.\n    ^\n}\n"), "x name sum");
        assert_eq!(in_types("fn f(p: P) -> i32 { p.\n                      ^"), "x name sum");
        assert_eq!(in_types("fn f(ps: Array<P>) -> i32 {\n  let q = ps.map((p) => p.na\n                            ^\n  let r = 1;\n  r\n}\nfn g() -> i32 { 1 }\n"), "x name sum");
        // (a pattern's fields: of a parameter, of a closure's, of a `let`)
        assert_eq!(in_types("fn f({  }: P) -> i32 { 1 }\n       ^\n"), "x name");
        assert_eq!(in_types("fn f({ x, n }: P) -> i32 { 1 }\n           ^\n"), "name");
        assert_eq!(in_types("fn f(ps: Array<P>) -> Array<i32> { ps.map(({  }) => 1) }\n                                              ^\n"), "x name");
        assert_eq!(in_types("fn f(p: P) -> i32 { let {  } = p; 1 }\n                          ^\n"), "x name");
        assert_eq!(in_types("fn f() -> i32 { let p = { a: 1, b: 2 }; let {  } = p; 1 }\n                                              ^\n"), "a b");
        assert_eq!(in_types("fn f(s: Shape) -> i32 {\n  match s {\n    \n    ^\n  }\n}\n"), "Dot Circle");
        assert_eq!(in_types("fn f(s: Option<Shape>) -> i32 {\n  match s { Some(C\n                 ^\n"), "Dot Circle");
        assert_eq!(in_types("fn f(b: bool) -> i32 { match b { t => 1, _ => 2 } }\n                                  ^\n"), "true false");
        assert_eq!(in_types("fn f(s: i32) -> i32 { match s { \n                                ^\n"), "");
        assert_eq!(in_types("fn f() -> Shape { Shape:: }\n                         ^\n"), "Dot Circle");
        assert_eq!(in_types("fn f() -> P { P::z }\n                  ^\n"), "sum zero_p");
        assert_eq!(in_types("fn f() -> P { P { x: 1, n\n                         ^\n}\n"), "name");
        // (a record without a name: of the type wanted there; and its own fields)
        assert_eq!(in_types("fn f() -> P { { x: 1, n\n                       ^\n}\n"), "name");
        assert_eq!(in_types("fn f(r: { a: i32, b: i32 }) -> i32 { r.\n                                       ^\n}\n"), "a b");
        assert_eq!(in_types("fn f() -> i32 { let r = { a: 1, b: 2 }; r.\n                                          ^\n}\n"), "a b");
        assert_eq!(in_types("fn g(r: { a: i32 }) -> i32 { 1 }\nfn f() -> i32 { let  }\n                    ^\n"), "P Props");
        assert_eq!(in_types("fn f(p: P) -> i32 { let P { x, } = p; x }\n                              ^\n"), "name");
        assert_eq!(in_types("fn f() -> Jsx { <div><Card title=\"a\" o\n                                      ^\n"), "onPick");
        assert_eq!(in_types("fn f() -> Jsx { <div><C</div> }\n                       ^\n"), "Card");
        assert_eq!(in_types("fn f() -> i32 { perform Log::\n                             ^\n"), "Say Ask");
        assert_eq!(in_types("fn f() -> i32 { handle g() { S\n                              ^\n"), "Say Ask Log");
        assert_eq!(in_types("fn f<T>(x: Array<\n                 ^\n"), "T Option P Props Result Shape");
        assert_eq!(in_types("impl P { fn g(self) -> S { self } }\n                        ^\n"), "Self Option P Props Result Shape");
        assert_eq!(in_types("fn f() -> i32 { let  }\n                    ^\n"), "P Props");
        assert_eq!(in_types("fn f(x: i32) -> i32 { if let S\n                              ^\n"), "None Some Ok Err Dot Circle P Props".replace("None Some Ok Err Dot Circle", "None Some Ok Err Dot Circle"));
        assert_eq!(labels("fn f<T: >(x: T) -> T { x }\n        ^\n"), "Num Integer Float Eq Ord Hash");
        assert_eq!(labels("fn f(t: (i32, String)) -> i32 { t.\n                                  ^\n"), "0 1");
    }

    #[test]
    fn aliases() {
        let types = "type P = { x: i32 }\ntype On = (p: P) => ()\ntype Two<T> = (T, T)\n";
        let at = |s: &str| labels(&format!("{types}{s}"));
        assert_eq!(at("fn f(x: Array<\n              ^\n"), "On Option P Result Two");
        // (in an alias, its own parameters too; none is written where a value is)
        assert_eq!(at("type T<K> = Map<i32, (n: \n                         ^\n"), "K On Option P Result T Two");
        assert_eq!(at("fn f() -> i32 { let  }\n                    ^\n"), "P");
        assert_eq!(at("fn f(on: On, t: Two<P>) -> i32 { t.\n                                   ^\n"), "0 1");
        let v = at_mark(&format!("{types}fn f(x: O\n         ^\n"), &Sources::default());
        assert_eq!(v.iter().find(|c| c.label == "On").unwrap().detail, "type On = (p: P) => ()");
        let mut s = Sources::default();
        s.open(Path::new("/nonexistent/lib.zsc"), "export type On = (id: Id) => ()\ntype Id = i32\n".into());
        let v: Vec<_> = at_mark("import {  } from \"./lib.zsc\";\n         ^\n", &s).into_iter().map(|c| c.detail).collect();
        assert_eq!(v, ["type Id = i32", "type On = (id: i32) => ()"]);
        // (a TS file's; `Hid` is not exported, and `Bad` cannot be read, nor what uses it)
        s.open(Path::new("/nonexistent/ids.ts"), "export type Id = number;\n".into());
        s.open(Path::new("/nonexistent/m.ts"), "import { Id } from \"./ids\";\nexport type On = (id: Id, n: Hid) => void;\ntype Hid = string | undefined;\nexport type Bad = Date;\nexport interface R { bad: Bad[] }\nexport type Two = [Id, Id];\nexport function f(x: Two): Hid {}\n".into());
        // (with type parameters: `Wide` has one that cannot be read, and `Few` too few arguments)
        s.open(Path::new("/nonexistent/g.ts"), "export type On<E> = (e: E) => void;\nexport interface Page<T> { items: T[]; on: On<T> }\nexport type Wide<T extends Id> = T[];\nexport interface Few { on: On }\nexport type Res<T> = { kind: \"ok\"; value: T } | { kind: \"no\" };\nexport function g<T>(p: Page<T>): On<string> {}\n".into());
        let m = |n: &str| at_mark(&format!("import {{  }} from \"./{n}.ts\";\n         ^\n"), &s).into_iter().map(|c| c.detail).collect::<Vec<_>>();
        assert_eq!(m("ids"), ["type Id = f64"]);
        assert_eq!(m("m"), ["type Two = (f64, f64)", "fn f((f64, f64)) -> Option<String>"]);
        assert_eq!(m("g"), ["type On<E> = (e: E) => ()", "type Page<T> = { items: Array<T>, on: (e: T) => () }", "@tag(kind) enum Res<T> { Ok { value: T } = \"ok\", No = \"no\" }", "fn g<T>(Page<T>) -> (e: String) => ()"]);
        let v = at_mark("import type { On, Page } from \"./g.ts\";\nfn f(p: Page<f64>) -> f64 { p. }\n                              ^\n", &s);
        assert_eq!(v.iter().map(|c| c.detail.as_str()).collect::<Vec<_>>(), ["items: Array<f64>", "on: (f64) => ()"]);
    }

    #[test]
    fn locals_in_scope() {
        let locals = |s: &str| at_mark(s, &Sources::default()).into_iter().filter(|c| c.kind == Kind::Local).map(|c| c.detail).collect::<Vec<_>>().join(", ");
        let s = "fn f(a: i32, b: String) -> i32 {\n  let mut n = 0;\n  let b = [a];\n  for k in b { n += \n                    ^\n  let later = 1;\n  n\n}\n";
        assert_eq!(locals(s), "k: i32, b: Array<i32>, n: i32, a: i32");
        assert_eq!(locals("fn f(a: i32) -> i32 {\n  let mut n = a; let b = 1;\n   = 3;\n  ^\n  n\n}\n"), "n: i32");
        // (the name a parameter that is a pattern has is not in the text)
        assert_eq!(locals("fn f({ a, b: c }: { a: i32, b: i32 }) -> i32 {\n  1 + \n      ^\n}\n"), "a: i32, c: i32");
        assert_eq!(locals("fn f(ps: Array<{ a: i32 }>) -> Array<i32> { ps.map(({ a }) => a + ) }\n                                                                  ^\n"), "a: i32, ps: Array<{ a: i32 }>");
        // (a closure cannot capture a mutable one)
        assert_eq!(locals("fn f(a: i32) -> i32 {\n  let mut n = a;\n  let g = (x: i32) => x + \n                          ^\n  n\n}\n"), "x: i32, a: i32");
    }

    #[test]
    fn nothing_where_no_name_can_stand() {
        for s in [
            "fn f(p: P) -> i32 { p.x } // p.\n                                ^\n",
            "fn f(p: P) -> String { \"p.\" }\n                          ^\n",
            "fn f() -> f64 { 1. }\n                  ^\n",
            "fn f() -> f64 { 12 }\n                  ^\n",
            "fn \n   ^\n",
            "fn f(p: P) -> i32 { let mut q\n                            ^\n",
            "fn f(p: P) -> i32 { let s = unknown(p); s.\n                                          ^\n",
            "fn f() -> Jsx { <p>Ca</p> }\n                     ^\n",
        ] {
            assert_eq!(at_mark(&format!("{TYPES}{s}"), &Sources::default()), [], "{s}");
        }
    }

    #[test]
    fn details_and_imports() {
        let mut s = Sources::default();
        s.open(Path::new("/nonexistent/lib.zsc"), "type D = { k: f64 }\n// The area\nexport fn area(d: D) -> f64 { d.k }\nfn own() -> i32 { 1 }\nexport fn sum<T: Num>(a: T) -> T { a }\n".into());
        s.open(Path::new("/nonexistent/m.ts"), "export interface User { name: string }\nexport function hi(u: User, n?: number): string { return u.name; }\nexport function no(x) {}\nfunction own(): void {}\ninterface Hidden { a: string }\nexport type F = { [k: string]: Date };\n".into());
        // (a type that uses one that cannot be read cannot be imported)
        s.open(Path::new("/nonexistent/n.ts"), "export interface A { b: B }\nexport interface B { c: C[] }\nexport interface C { x: string | null }\nexport interface L { next: L[], u: U }\nexport interface U { n: number }\nexport interface G { g: Gone }\n".into());
        let show = |src: &str| at_mark(src, &s).into_iter().filter(|c| c.group < 2).map(|c| format!("{}|{}|{}", c.label, c.detail, c.doc)).collect::<Vec<_>>();
        assert_eq!(show("import { a } from \"./lib.zsc\";\n          ^\n"), ["D|type D = { k: f64 }|", "area|fn area(D) -> f64|"]);
        assert_eq!(show("import type { D, } from \"./lib.zsc\";\n                ^\n"), [""; 0]);
        assert_eq!(show("import type {  } from \"./m.ts\";\n              ^\n"), ["User|type User = { name: String }|"]);
        assert_eq!(show("import {  } from \"./m.ts\";\n         ^\n"), ["User|type User = { name: String }|", "hi|fn hi(User, Option<f64>) -> String|"]);
        let got = show("import { hi } from \"./m.ts\";\nfn f() -> String { h\n                    ^\n");
        assert!(got.contains(&"hi|fn hi(User, Option<f64>) -> String|".to_string()), "{got:?}");
        assert_eq!(show("import type {  } from \"./n.ts\";\n              ^\n").iter().map(|c| &c[..1]).collect::<String>(), "LU");
        let got = show("import { area } from \"./lib.zsc\";\nfn f(d: i32) -> f64 { ar\n                        ^\n");
        assert!(got.contains(&"area|export fn area(d: D) -> f64|// The area".to_string()), "{got:?}");
        assert_eq!(show("import { D } from \"./lib.zsc\";\nfn f(d: D) -> f64 { d.\n                      ^\n"), ["k|k: f64|"]);
        assert_eq!(show("import { now_ms, s } from \"std:time\";\n                  ^\n"), ["clock_ms|native fn clock_ms() -> i64|", "sleep_ms|native fn sleep_ms(ms: i64)|"]);
        assert_eq!(show("import {  } from \"std:none\";\n         ^\n"), [""; 0]);
        let got = show("import { now_ms } from \"std:time\";\n@native fn f() -> i64 { no\n                          ^\n");
        assert!(got.contains(&"now_ms|export native fn now_ms() -> i64|// The time since 1970".to_string()), "{got:?}");
        let m = at_mark("fn f(xs: Array<i32>) -> i32 { xs.\n                                 ^\n", &s);
        assert_eq!(m.iter().find(|c| c.label == "map").unwrap().detail, "fn map((i32) => _) -> Array<_>");
    }

    /// `METHODS` has every name the checker gives a type to
    #[test]
    fn every_method_is_known() {
        let src = include_str!("check.rs");
        let sigs = &src[src.rfind("    fn method_sig(").unwrap()..src.find("\nfn irrefutable(").unwrap()];
        let list = &src[src.find("const METHODS").unwrap()..];
        let list = &list[..list.find("];").unwrap()];
        for w in sigs.split('"').skip(1).step_by(2) {
            assert!(["Option", "Result", "Map", "Set"].contains(&w) || list.contains(&format!("{w:?}")), "{w}");
        }
    }

    fn examples(f: impl Fn(&Path, &str) + Sync) {
        let mut files = vec![];
        for dir in ["examples", "tests"] {
            files.extend(std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join(dir)).unwrap().map(|p| p.unwrap().path()));
        }
        files.retain(|p| p.extension().is_some_and(|e| e == "zsc"));
        assert!(files.len() > 10);
        let next = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|s| {
            let work = || {
                while let Some(p) = files.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    f(p, &std::fs::read_to_string(p).unwrap());
                }
            };
            let ts: Vec<_> = (0..4).map(|_| std::thread::Builder::new().stack_size(STACK).spawn_scoped(s, work).unwrap()).collect();
            ts.into_iter().for_each(|t| t.join().unwrap());
        })
    }

    /// Each name of the examples is offered where it stands, also when the rest of its line is not written yet
    #[test]
    fn the_names_of_the_examples_are_offered() {
        let (all, lost) = (std::sync::atomic::AtomicUsize::new(0), std::sync::Mutex::new(vec![]));
        examples(|f, src| {
            let a = analyze(src, f, &Sources::default(), Target { index: true, ..Target::default() });
            if !a.ok() {
                return;
            }
            let lines: Vec<usize> = std::iter::once(0).chain(src.match_indices('\n').map(|n| n.0 + 1)).collect();
            for n in a.index.0.iter().step_by(3).filter(|n| n.def != Some(Def::Here(n.pos))) {
                let start = lines[n.pos.line as usize - 1];
                let at = start + src[start..].char_indices().nth(n.pos.col as usize).unwrap().0;
                let word: String = src[at..].chars().take(n.len as usize).collect();
                let eol = at + src[at..].find('\n').unwrap_or(src.len() - at);
                let cut = format!("{}{}", &src[..at], &src[eol..]);
                // (the name an `impl` is for; an import whose file is not written yet; a pattern of a `let` that has
                // more after its name; a number; a name that an alternative of an `|` binds again)
                let head = src[start..at].trim_start();
                let no_answer = head.starts_with("impl") && !head.contains('{') || head.starts_with("let ") && src[at + word.len()..].starts_with(" {") || word.starts_with(|c: char| c.is_ascii_digit()) || head.contains(") |") && !head.contains("=>") && !word.starts_with(char::is_uppercase);
                if no_answer {
                    continue;
                }
                for (what, text) in [("whole", src), ("cut", &cut)] {
                    if what == "cut" && head.starts_with("import") {
                        continue;
                    }
                    all.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if !complete(text, at, f, &Sources::default()).iter().any(|c| c.label == word) {
                        lost.lock().unwrap().push(format!("{what} {}:{} `{word}` in {}", f.display(), n.pos, src[start..eol].trim()));
                    }
                }
            }
        });
        let lost = lost.into_inner().unwrap();
        assert!(all.into_inner() > 2000);
        assert!(lost.is_empty(), "{}:\n{}", lost.len(), lost.join("\n"));
    }

    /// At any place of a text, and of one cut or edited near it
    #[test]
    fn no_place_panics_or_hangs() {
        examples(|f, src| {
            let at: Vec<usize> = src.char_indices().map(|c| c.0).collect();
            for (k, &i) in at.iter().enumerate().step_by(37) {
                let j = at[(k + 11).min(at.len() - 1)];
                let texts = [src.to_string(), src[..i].to_string(), format!("{}{}", &src[..i], &src[j..]), format!("{}{}{}", &src[..i], ["(", "{", "<", "`", "\"", "/*", "."][k % 7], &src[i..])];
                for t in texts {
                    complete(&t, i, f, &Sources::default());
                }
            }
        });
    }

    /// What is offered is what the checker takes
    #[test]
    fn what_is_offered_exists() {
        let wrong = std::sync::Mutex::new(std::collections::BTreeMap::new());
        let all = std::sync::atomic::AtomicUsize::new(0);
        examples(|f, src| {
            let a = analyze(src, f, &Sources::default(), Target { index: true, ..Target::default() });
            if !a.ok() {
                return;
            }
            let lines: Vec<usize> = std::iter::once(0).chain(src.match_indices('\n').map(|n| n.0 + 1)).collect();
            for n in a.index.0.iter().step_by(7).filter(|n| n.def != Some(Def::Here(n.pos))) {
                let start = lines[n.pos.line as usize - 1];
                let at = start + src[start..].char_indices().nth(n.pos.col as usize).unwrap().0;
                let end = at + src[at..].chars().take(n.len as usize).map(char::len_utf8).sum::<usize>();
                // (what is written after it asks for a record, a method, a field, or a type)
                let (record, call, path) = (src[end..].starts_with(" {"), src[end..].starts_with('('), src[end..].starts_with("::"));
                for c in complete(src, at, f, &Sources::default()) {
                    if path || record && c.kind == Kind::Variant || call && c.kind == Kind::Field || !call && c.kind == Kind::Method {
                        continue;
                    }
                    all.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let text = format!("{}{}{}", &src[..at], c.label, &src[end..]);
                    for (p, m) in analyze(&text, f, &Sources::default(), Target::default()).errors {
                        // (that it is there at all: its type may not fit)
                        // (a type's name starts a longer expression)
                        let starts = matches!(c.kind, Kind::Record | Kind::Enum | Kind::Type | Kind::Param) && m.starts_with("unknown");
                        let about = !starts && p == n.pos || m.contains(&format!("`{}`", c.label)) && m.contains("is a variant of");
                        if about && ["unknown", "no method", "has no", "not a record", "not a component", "cannot capture", "needs a numeric", "is a variant of"].iter().any(|w| m.contains(w)) {
                            wrong.lock().unwrap().entry(m).or_insert(format!("{}:{} {}", f.display(), n.pos, c.label));
                        }
                    }
                }
            }
        });
        assert!(all.into_inner() > 3000);
        let wrong = wrong.into_inner().unwrap();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
