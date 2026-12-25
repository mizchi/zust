//! A file and the zustscript modules it imports as one program: what the native side is made from (in JS each module is
//! a file of its own, and an import is a call into it).
//!
//! Every file is parsed and checked on its own, and this joins the results:
//! - the lines of each file are counted on from those of the ones before, so a [`Pos`] says which file it is in
//!   ([`Files`]);
//! - a function or type is named as its file names it, unless another file's has that name: then `name_2` ..;
//! - the Rust a module holds (`native fn`, `native { }`, `wasm fn`, ..) goes in a Rust `mod` of its own, so its `use`s
//!   and helpers meet no other file's.

use crate::analysis::Diag;
use crate::ast::{self, EK, Expr, Id, Item, Pat, Pos, Stmt};
use crate::check::{Callee, EnumDef, ExtType, FnSig, Info, RecordDef, Ty};
use crate::tsimport::TsError;
use crate::zscimport::Module;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

pub struct Linked {
    pub items: Vec<Item>,
    pub info: Info,
    pub files: Files,
}

/// The files of a program, the one that is compiled first
pub struct Files {
    list: Vec<File>,
    /// the names given here, and what the source calls them
    renamed: Vec<(String, String)>,
}

struct File {
    path: String,
    src: String,
    /// how many lines are before its first
    before: u32,
    /// the `mod` its Rust is in ("": none, the compiled file's)
    module: String,
    /// where the compiled file imports it (or a module that leads to it)
    via: Pos,
}

impl Files {
    pub fn of(&self, pos: Pos) -> usize {
        // (the first line is 1; line 0 is the prelude's)
        self.list.partition_point(|f| f.before < pos.line).saturating_sub(1)
    }

    /// A position in its file
    pub fn local(&self, pos: Pos) -> Pos {
        Pos { line: pos.line - self.list[self.of(pos)].before.min(pos.line), ..pos }
    }

    pub fn module(&self, pos: Pos) -> &str {
        &self.list[self.of(pos)].module
    }

    /// The errors in the compiled file, and those in the others, each with the import that leads there
    pub fn split(&self, errors: Vec<Diag>) -> (Vec<Diag>, Vec<(Pos, TsError)>) {
        let (mut own, mut others) = (vec![], vec![]);
        for (pos, m) in errors {
            let msg = self.renamed.iter().fold(m, |m, (new, old)| m.replace(new, old));
            match self.of(pos) {
                0 => own.push((pos, msg)),
                k => {
                    let f = &self.list[k];
                    others.push((f.via, TsError { file: Some((f.path.clone(), f.src.clone())), pos: self.local(pos), msg }));
                }
            }
        }
        (own, others)
    }
}

/// Which declaration a type is: the file it is in ("" for the prelude's) and its name there
type TypeId = (PathBuf, String);

/// Names, each given once
struct Taken<'a> {
    names: HashSet<String>,
    srcs: &'a [&'a str],
}

impl Taken<'_> {
    fn give(&mut self, name: &str, renamed: &mut Vec<(String, String)>) -> String {
        if self.names.insert(name.into()) {
            return name.into();
        }
        // (one no file has: a message is turned back by the text)
        let new = (2..).map(|n| format!("{name}_{n}")).find(|n| !self.names.contains(n) && !self.srcs.iter().any(|s| s.contains(n.as_str()))).unwrap();
        self.names.insert(new.clone());
        renamed.push((new.clone(), name.into()));
        new
    }
}

/// One file's names, as the program calls them
#[derive(Default)]
struct Names {
    types: HashMap<String, String>,
    fns: HashMap<String, String>,
}

impl Names {
    fn ty(&self, n: &str) -> String {
        self.types.get(n).cloned().unwrap_or_else(|| n.into())
    }

    fn of(&self, t: &Ty) -> Ty {
        match t {
            Ty::Named(n, a) => Ty::Named(self.ty(n), self.all(a)),
            Ty::Array(t) => Ty::Array(Box::new(self.of(t))),
            Ty::Typed(t) => Ty::Typed(Box::new(self.of(t))),
            Ty::Tuple(ts) => Ty::Tuple(self.all(ts)),
            Ty::Fn(a, r) => Ty::Fn(self.all(a), Box::new(self.of(r))),
            t => t.clone(),
        }
    }

    fn all(&self, ts: &[Ty]) -> Vec<Ty> {
        ts.iter().map(|t| self.of(t)).collect()
    }

    fn sig(&self, s: &FnSig) -> FnSig {
        FnSig { generics: s.generics.clone(), bounds: s.bounds.clone(), args: self.all(&s.args), ret: self.of(&s.ret) }
    }
}

struct Part {
    key: PathBuf,
    items: Vec<Item>,
    info: Info,
}

/// `modules`: all the file imports, and what they import, checked with their types kept
pub fn link(key: PathBuf, src: &str, items: &[Item], info: &Info, modules: &[Rc<Module>]) -> Linked {
    let mut parts = vec![Part { key, items: items.to_vec(), info: info.clone() }];
    parts.extend(modules.iter().map(|m| Part { key: m.key.clone(), items: m.items.clone(), info: m.info.clone() }));
    let index: HashMap<PathBuf, usize> = parts.iter().enumerate().map(|(k, p)| (p.key.clone(), k)).collect();
    let srcs: Vec<&str> = std::iter::once(src).chain(modules.iter().map(|m| m.src.as_str())).collect();
    let mut files = Files { list: vec![], renamed: vec![] };
    let mut mods = Taken { names: HashSet::new(), srcs: &srcs };
    let mut before = 0;
    for (k, p) in parts.iter_mut().enumerate() {
        ast::desugar_methods(&mut p.items, &mut p.info);
        let (path, module) = match k {
            0 => (String::new(), String::new()),
            k => {
                let stem = p.key.file_stem().unwrap_or_default().to_string_lossy();
                let name: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
                (modules[k - 1].path.clone(), mods.give(&format!("zsc_{name}"), &mut vec![]))
            }
        };
        files.list.push(File { path, src: srcs[k].into(), before, module, via: Pos::default() });
        before += srcs[k].matches('\n').count() as u32 + 2;
    }
    // where the compiled file leads to each
    let mut todo = vec![(0, None)];
    while let Some((k, via)) = todo.pop() {
        for it in &parts[k].items {
            if let Item::Extern { zsc: Some(z), pos, .. } = it
                && let Some(&to) = index.get(&z.file)
                && files.list[to].via == Pos::default()
            {
                files.list[to].via = via.unwrap_or(*pos);
                todo.push((to, Some(files.list[to].via)));
            }
        }
    }

    // the names
    let mut names: Vec<Names> = parts.iter().map(|_| Names::default()).collect();
    let (mut types, mut fns) = (Taken { names: HashSet::new(), srcs: &srcs }, Taken { names: HashSet::new(), srcs: &srcs });
    let mut given: HashMap<TypeId, String> = HashMap::new();
    // (`Option` and `Result`, which the Rust output names, are the prelude's)
    for (n, ..) in ast::PRELUDE {
        if parts.iter().any(|p| ast::prelude_enum(&p.items, n)) {
            given.insert((PathBuf::new(), n.to_string()), types.give(n, &mut files.renamed));
        }
    }
    for (k, p) in parts.iter().enumerate() {
        for it in &p.items {
            if let Some(id) = type_id(it, &p.key) {
                let n = id.1.clone();
                let new = given.entry(id).or_insert_with(|| types.give(&n, &mut files.renamed)).clone();
                names[k].types.insert(n, new);
                continue;
            }
            let (n, new) = match it {
                Item::Fn { name, .. } | Item::Extern { name, zsc: None, .. } => (name, fns.give(name, &mut files.renamed)),
                Item::NativeFn { name, .. } | Item::WasmFn { name, .. } if k > 0 => {
                    let new = format!("{}::{name}", files.list[k].module);
                    files.renamed.push((new.clone(), name.clone()));
                    (name, new)
                }
                Item::NativeFn { name, .. } | Item::WasmFn { name, .. } => (name, name.clone()),
                _ => continue,
            };
            names[k].fns.insert(n.clone(), new);
        }
    }
    // (longest first: one may start another)
    files.renamed.sort_by_key(|r| std::cmp::Reverse(r.0.len()));
    for k in 0..parts.len() {
        for it in &parts[k].items {
            if let Item::Extern { name, zsc: Some(z), .. } = it
                && let Some(new) = index.get(&z.file).and_then(|&t| names[t].fns.get(name)).cloned()
            {
                names[k].fns.insert(name.clone(), new);
            }
        }
    }

    let kinds: Vec<HashMap<String, Callee>> = parts
        .iter()
        .map(|p| {
            let kind = |z: &ast::ZscFn, n: &str| {
                parts[*index.get(&z.file)?].items.iter().find_map(|it| match it {
                    Item::Fn { name, .. } if name == n => Some(Callee::Fn),
                    Item::NativeFn { name, .. } if name == n => Some(Callee::Native),
                    _ => None,
                })
            };
            p.items.iter().filter_map(|it| if let Item::Extern { name, zsc: Some(z), .. } = it { Some((name.clone(), kind(z, name)?)) } else { None }).collect()
        })
        .collect();

    let mut out = Linked { items: vec![], info: Info::default(), files };
    let mut defined = HashSet::new();
    let mut ids: Id = 0;
    for (k, mut p) in parts.into_iter().enumerate() {
        let to = Shift { ids, before: out.files.list[k].before, names: &names[k], imported: &kinds[k], info: &p.info };
        let calls = to.calls(&p.items);
        let last = to.items(&mut p.items);
        for mut it in p.items {
            match &mut it {
                Item::Record { name, from, pos, .. } | Item::Enum { name, from, pos, .. } => {
                    if !defined.insert(name.clone()) {
                        continue;
                    }
                    // (an imported one's position is in the file that declares it)
                    if let Some(file) = from.as_ref().and_then(|f| f.zsc.as_ref()).and_then(|z| index.get(z)) {
                        pos.line = pos.line - to.before + out.files.list[*file].before;
                    }
                }
                Item::Fn { public, .. } | Item::NativeFn { public, .. } | Item::WasmFn { public, .. } => *public &= k == 0,
                // (an alias is its type, everywhere after the check)
                Item::Extern { zsc: Some(_), .. } | Item::Alias { .. } => continue,
                _ => {}
            }
            out.items.push(it);
        }
        let last = last.max(to.info(&mut out.info));
        out.info.callee.extend(calls);
        ids = last + 1;
    }
    out
}

fn type_id(it: &Item, file: &std::path::Path) -> Option<TypeId> {
    let of = |name: &String, from: &Option<ast::TsFrom>| (from.as_ref().map_or(file.to_path_buf(), |f| f.zsc.clone().unwrap_or(f.path.clone())), name.clone());
    Some(match it {
        Item::Enum { name, params, variants, .. } if ast::prelude_shaped(name, params, variants) => (PathBuf::new(), name.clone()),
        Item::Enum { name, from, .. } | Item::Record { name, from, .. } => of(name, from),
        Item::ExternType { name, origin, .. } => (origin.clone().unwrap_or(file.to_path_buf()), name.clone()),
        _ => return None,
    })
}

/// Turns one file's tree and tables into the program's
struct Shift<'a> {
    /// added to each id
    ids: Id,
    /// added to each line
    before: u32,
    names: &'a Names,
    /// what each imported function is called as
    imported: &'a HashMap<String, Callee>,
    info: &'a Info,
}

impl Shift<'_> {
    fn pos(&self, p: &mut Pos) {
        // (the prelude's stay at line 0)
        if p.line > 0 {
            p.line += self.before;
        }
    }

    fn rename(&self, n: &mut String) {
        if let Some(new) = self.names.fns.get(n) {
            new.clone_into(n);
        }
    }

    /// The uses of what the file imports, which are of a function of the program
    fn calls(&self, items: &[Item]) -> Vec<(Id, Callee)> {
        fn go(s: &Shift, e: &Expr, out: &mut Vec<(Id, Callee)>) {
            if let EK::Var(n) = &e.kind
                && let Some(Callee::Extern(_)) = s.info.callee.get(&e.id)
                && let Some(c) = s.imported.get(n)
            {
                out.push((e.id + s.ids, c.clone()));
            }
            crate::check::subexprs(e).into_iter().for_each(|x| go(s, x, out));
        }
        let mut out = vec![];
        items.iter().for_each(|it| if let Item::Fn { body, .. } = it { go(self, body, &mut out) });
        out
    }

    /// Gives the last id
    fn items(&self, items: &mut [Item]) -> Id {
        let mut last = self.ids;
        for it in items {
            match it {
                Item::Record { name, pos, .. } | Item::Enum { name, pos, .. } | Item::ExternType { name, pos, .. } => {
                    *name = self.names.ty(name);
                    self.pos(pos);
                }
                Item::ImportType { pos, .. } | Item::Alias { pos, .. } => self.pos(pos),
                Item::Fn { name, pos, body, .. } => {
                    self.rename(name);
                    self.pos(pos);
                    ast::each_expr_mut(body, &mut |e| last = last.max(self.expr(e)));
                }
                Item::Extern { name, pos, .. } => {
                    self.rename(name);
                    self.pos(pos);
                }
                Item::WasmFn { name, pos, at, .. } => {
                    self.rename(name);
                    self.pos(pos);
                    self.pos(at);
                }
                Item::NativeFn { name, pos, at, .. } => {
                    self.rename(name);
                    self.pos(pos);
                    at.iter_mut().for_each(|p| self.pos(p));
                }
                Item::WasmRaw(_, at) | Item::NativeRaw(_, at) => self.pos(at),
            }
        }
        last
    }

    /// One expression, not those in it. Gives the last id in it
    fn expr(&self, e: &mut Expr) -> Id {
        let callee = self.info.callee.get(&e.id);
        e.id += self.ids;
        self.pos(&mut e.pos);
        let mut last = e.id;
        match &mut e.kind {
            EK::Var(n) if matches!(callee, Some(Callee::Fn | Callee::Extern(_) | Callee::Wasm | Callee::Native)) => self.rename(n),
            EK::Record(n, ..) => *n = self.names.ty(n),
            EK::Match(_, arms) => arms.iter_mut().for_each(|a| self.pat(&mut a.pat, &mut last)),
            EK::Block(stmts, _) => {
                for s in stmts {
                    if let Stmt::Let(p, ..) = s {
                        self.pat(p, &mut last);
                    }
                }
            }
            EK::Handle(_, arms) => {
                for a in arms {
                    self.pos(&mut a.pos);
                    a.pats.iter_mut().for_each(|p| self.pat(p, &mut last));
                }
            }
            EK::Jsx(j) => {
                self.rename(&mut j.tag);
                self.pos(&mut j.pos);
            }
            _ => {}
        }
        last
    }

    fn pat(&self, p: &mut Pat, last: &mut Id) {
        match p {
            Pat::Wild => {}
            Pat::Bind(_, pos) => self.pos(pos),
            Pat::Lit(_, id) => {
                *id += self.ids;
                *last = (*last).max(*id);
            }
            Pat::Tuple(ps) | Pat::Or(ps) => ps.iter_mut().for_each(|p| self.pat(p, last)),
            // (two files' enums may have a variant of one name: each names its enum)
            Pat::Variant(en, v, ps, pos) => {
                *en = en.as_ref().or(self.info.variant_of.get(v)).map(|n| self.names.ty(n));
                self.pos(pos);
                ps.iter_mut().for_each(|p| self.pat(p, last));
            }
            Pat::Record(n, fs, _, pos) => {
                *n = self.names.ty(n);
                self.pos(pos);
                fs.iter_mut().for_each(|f| self.pat(&mut f.1, last));
            }
        }
    }

    /// Adds the file's tables. Gives the last id in them
    fn info(&self, out: &mut Info) -> Id {
        let (i, names) = (self.info, self.names);
        let mut last = self.ids;
        fn ids<A, B>(from: &HashMap<Id, A>, to: &mut HashMap<Id, B>, by: Id, last: &mut Id, f: impl Fn(&A) -> B) {
            for (id, a) in from {
                *last = (*last).max(id + by);
                to.insert(id + by, f(a));
            }
        }
        let by = self.ids;
        let ty = |t: &Ty| names.of(t);
        let callee = |c: &Callee| match c {
            Callee::Variant(en) => Callee::Variant(names.ty(en)),
            Callee::TypedCtor(t, c) => Callee::TypedCtor(names.of(t), c.clone()),
            c => c.clone(),
        };
        ids(&i.callee, &mut out.callee, by, &mut last, callee);
        ids(&i.builtin, &mut out.builtin, by, &mut last, |b| *b);
        ids(&i.num, &mut out.num, by, &mut last, ty);
        ids(&i.json, &mut out.json, by, &mut last, ty);
        ids(&i.method_fn, &mut out.method_fn, by, &mut last, |(n, t)| (n.clone(), names.of(t)));
        ids(&i.cast, &mut out.cast, by, &mut last, |(a, b)| (names.of(a), names.of(b)));
        ids(&i.inst, &mut out.inst, by, &mut last, |ts| names.all(ts));
        ids(&i.rust_inst, &mut out.rust_inst, by, &mut last, |ts| names.all(ts));
        ids(&i.typed_lit, &mut out.typed_lit, by, &mut last, ty);
        ids(&i.member, &mut out.member, by, &mut last, |(t, m)| (names.ty(t), m.clone()));
        ids(&i.ty, &mut out.ty, by, &mut last, ty);
        ids(&i.tries, &mut out.tries, by, &mut last, |n| names.ty(n));
        ids(&i.deep_eq, &mut out.deep_eq, by, &mut last, ty);

        let name = |n: &String| names.fns.get(n).unwrap_or(n).clone();
        let types = |ts: &[Ty]| names.all(ts);
        out.self_methods.extend(i.self_methods.iter().map(name));
        out.effects.extend(i.effects.iter().map(|(n, es)| (name(n), es.iter().map(|e| names.ty(e)).collect())));
        out.direct.extend(i.direct.iter().map(|e| names.ty(e)));
        out.fns.extend(i.fns.iter().map(|(n, s)| (name(n), names.sig(s))));
        out.wasm.extend(i.wasm.iter().map(|(n, s)| (name(n), s.clone())));
        out.native.extend(i.native.iter().map(|(n, s)| (name(n), s.clone())));
        let own = i.externs.iter().filter(|x| !i.zsc_externs.contains_key(x.0));
        out.externs.extend(own.map(|(n, (s, m, js))| (name(n), (names.sig(s), m.clone(), js.clone()))));
        out.nulls.extend(i.nulls.iter().map(|(n, v, f)| (names.ty(n), v.clone(), f.clone())));
        for (n, r) in &i.records {
            let fields = r.fields.iter().map(|(f, t)| (f.clone(), names.of(t))).collect();
            out.records.entry(names.ty(n)).or_insert_with(|| RecordDef { params: r.params.clone(), fields, optional: r.optional.clone() });
        }
        for (n, e) in &i.enums {
            let variants = e.variants.iter().map(|(v, ts)| (v.clone(), types(ts))).collect();
            let ops = e.ops.iter().map(|(o, t)| (o.clone(), names.of(t))).collect();
            out.enums.entry(names.ty(n)).or_insert_with(|| EnumDef { params: e.params.clone(), variants, ops, ts: e.ts.clone() });
        }
        for (n, x) in &i.ext_types {
            let props = x.props.iter().map(|(p, t, js)| (p.clone(), names.of(t), js.clone())).collect();
            let methods = x.methods.iter().map(|(m, a, r, js)| (m.clone(), types(a), names.of(r), js.clone())).collect();
            out.ext_types.entry(names.ty(n)).or_insert_with(|| ExtType { params: x.params.clone(), props, methods });
        }
        // (a pattern and a value name their enum: this is for a file on its own)
        for (v, en) in &i.variant_of {
            out.variant_of.entry(v.clone()).or_insert_with(|| names.ty(en));
        }
        last
    }
}
