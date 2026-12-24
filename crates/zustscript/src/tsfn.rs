//! The functions of a TS file, for `import { label } from "./unit.ts"`: `export function f(..): T`, and `export const f`
//! that is an arrow function or has a function type (or another name for one). What they take and give is read from the declaration, so every
//! parameter and the result need their types written.
//!
//! The types themselves are read here too, those of fields (tsimport.rs) and of `type X = ..` among them: `string`,
//! `number`, `boolean`, `bigint`, arrays, tuples, functions, the numeric typed arrays, and the types the file declares
//! or imports. `T | undefined`, and what may be left out, is `Option<T>`. In a function, `void` is `()`, and there are
//! `Promise<T>` and type parameters.

use super::{Files, MAX_NEST, PLAIN, T, TYPES, Tok, TsError, TsFile, Use, past_args};
use crate::ast::{Pos, TyS};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub struct FnDecl {
    pub pos: Pos,
    pub exported: bool,
    /// the token after the name
    at: usize,
    /// `const f`, not `function f`
    value: bool,
    /// `const f: Name`: a function if `Name` is one
    named: bool,
    generator: bool,
    /// another declaration of the name (TS: an overload)
    again: Option<Pos>,
}

pub struct Sig {
    pub generics: Vec<String>,
    pub args: Vec<TyS>,
    pub ret: TyS,
    pub uses: Vec<Use>,
}

fn word(t: &Tok, w: &str) -> bool {
    matches!(&t.t, T::Ident(x) if x == w)
}

/// The top-level functions. `listed`: the names in the file's `export { .. }`
pub fn functions(toks: &[Tok], listed: &HashSet<String>) -> HashMap<String, FnDecl> {
    let mut out: HashMap<String, FnDecl> = HashMap::new();
    let mut depth = 0i32;
    for (k, t) in toks.iter().enumerate() {
        let value = match &t.t {
            T::P('{' | '(' | '[') => {
                depth += 1;
                continue;
            }
            T::P('}' | ')' | ']') => {
                depth -= 1;
                continue;
            }
            T::Ident(w) if depth == 0 && w == "function" => false,
            T::Ident(w) if depth == 0 && w == "const" => true,
            _ => continue,
        };
        let generator = !value && toks[k + 1].t == T::P('*');
        let n = k + 1 + generator as usize;
        let Some(Tok { t: T::Ident(name), pos, .. }) = toks.get(n) else { continue };
        let mut e = k;
        while e > 0 && (word(&toks[e - 1], "async") || word(&toks[e - 1], "declare")) {
            e -= 1;
        }
        let exported = e > 0 && word(&toks[e - 1], "export") || listed.contains(name);
        match out.get_mut(name) {
            Some(d) => {
                d.again.get_or_insert(*pos);
            }
            None => {
                out.insert(name.clone(), FnDecl { pos: *pos, exported, at: n + 1, value, named: false, generator, again: None });
            }
        }
    }
    // (a `const` that is no function is not one that cannot be read)
    out.retain(|_, d| {
        d.named = d.value && toks[d.at].t == T::P(':') && matches!(toks[d.at + 1].t, T::Ident(_)) && toks[past_args(toks, d.at + 2)].t == T::P('=');
        !d.value || d.named || is_function(toks, d.at)
    });
    out
}

/// Does `: (..) => T = ..`, `= (..) ..` or `= async ..` follow the name of a `const`
fn is_function(toks: &[Tok], at: usize) -> bool {
    let from = match toks[at].t {
        T::P(':') => at + 1,
        T::P('=') => at + 1 + word(&toks[at + 1], "async") as usize,
        _ => return false,
    };
    match toks[from].t {
        T::P('<') => true,
        T::P('(') => {
            // (`= (a + b)` is not one)
            let end = matching(toks, from);
            matches!(toks[end + 1].t, T::P('=')) && toks[end + 2].t == T::P('>') || toks[at].t == T::P('=') && toks[end + 1].t == T::P(':')
        }
        _ => false,
    }
}

/// The bracket that closes the one at `k` (or the last token)
pub fn matching(toks: &[Tok], k: usize) -> usize {
    let mut depth = 0;
    for (j, t) in toks.iter().enumerate().skip(k) {
        match t.t {
            T::P('{' | '(' | '[') => depth += 1,
            T::P('}' | ')' | ']') => {
                depth -= 1;
                if depth == 0 {
                    return j.min(toks.len() - 3);
                }
            }
            _ => {}
        }
    }
    toks.len().saturating_sub(3)
}

/// The names the file imports: each with its module and its name there
pub fn imports(toks: &[Tok]) -> HashMap<String, (String, String)> {
    let mut out = HashMap::new();
    for k in 0..toks.len() {
        if !word(&toks[k], "import") {
            continue;
        }
        let open = k + 1 + word(&toks[k + 1], "type") as usize;
        if toks.get(open).is_none_or(|t| t.t != T::P('{')) {
            continue;
        }
        let close = matching(toks, open);
        let (true, T::Str(spec)) = (word(&toks[close + 1], "from"), &toks[close + 2].t) else { continue };
        for part in toks[open + 1..close].split(|t| t.t == T::P(',')) {
            let part = if part.len() > 1 && word(&part[0], "type") && !word(&part[1], "as") { &part[1..] } else { part };
            let names: Vec<&String> = part.iter().filter_map(|t| if let T::Ident(n) = &t.t { Some(n) } else { None }).collect();
            match names[..] {
                [n] => out.insert(n.clone(), (spec.clone(), n.clone())),
                [n, _, here] => out.insert(here.clone(), (spec.clone(), n.clone())),
                _ => None,
            };
        }
    }
    out
}

/// Where a type is
#[derive(Clone, Copy, PartialEq)]
enum At {
    /// a parameter of the function
    Arg,
    /// its result, or what its `Promise` gives
    Ret,
    /// the result of a function inside
    Result,
    /// a field of a record or of a union's member
    Field,
    /// `type X = ..`, where the zsc file names `X`
    Alias,
    /// an argument of an alias: it is read where the parameter is
    TypeArg,
    Inner,
}

/// What a type is, but for the `null` and `undefined` beside it
#[derive(Clone, Default)]
struct Union {
    ty: Option<TyS>,
    /// where the `null` is (or the alias that has it)
    null: Option<Pos>,
    undefined: bool,
}

/// What a type parameter of an alias, or of a union's member, stands for
#[derive(Clone)]
pub struct Arg {
    ty: Union,
    /// as TS writes it
    text: String,
    size: usize,
}

/// The type parameters where a type is read: the declaration's own, and those that stand for a type
#[derive(Default)]
pub struct Scope {
    generics: Vec<String>,
    args: HashMap<String, Arg>,
}

/// The type parameters of `file`'s `n`, which stand for `args`
fn scope(file: &TsFile, n: &str, args: &[Arg]) -> Scope {
    Scope { generics: vec![], args: file.decls[n].params.iter().map(|p| p.name.clone()).zip(args.iter().cloned()).collect() }
}

/// A type's text, which may stand beside others
fn plain(text: String) -> String {
    if text.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$') || text.starts_with('(') && text.ends_with(')') && !text[1..].contains('(') { text } else { format!("({text})") }
}

/// How many types `t` is made of
fn size(t: &TyS) -> usize {
    1 + match t {
        TyS::Name(_, ts, _) | TyS::Tuple(ts) => ts.iter().map(size).sum(),
        TyS::Rec(fs) => fs.iter().map(|f| size(&f.1)).sum(),
        TyS::Fn(a, r) => a.iter().map(|a| size(&a.1)).sum::<usize>() + size(r),
        TyS::Unit => 0,
    }
}

/// Is `n` in `t`
pub fn has_name(t: &TyS, n: &str) -> bool {
    match t {
        TyS::Name(m, args, _) => m == n || args.iter().any(|t| has_name(t, n)),
        TyS::Tuple(ts) => ts.iter().any(|t| has_name(t, n)),
        TyS::Rec(fs) => fs.iter().any(|f| has_name(&f.1, n)),
        TyS::Fn(a, r) => a.iter().any(|a| has_name(&a.1, n)) || has_name(r, n),
        TyS::Unit => false,
    }
}

/// Reads the types of one declaration
pub struct Reader<'a> {
    files: &'a Files<'a>,
    /// the file of the type being read (an alias may be another file's)
    f: Rc<TsFile>,
    /// the declaration
    name: String,
    /// what of it is read, for the errors: a field's name, or `parameter `x``
    what: String,
    at: At,
    pub generics: Vec<String>,
    /// the type parameters of the alias being read
    args: HashMap<String, Arg>,
    pub uses: Vec<Use>,
    /// the aliases whose types are being read
    inside: Vec<(usize, String)>,
    /// where an alias or a parameter of one is used (the file, the token) → the type it stands for as TS writes it,
    /// without the names of aliases, and the last token of the use
    texts: HashMap<(usize, usize), (String, usize)>,
    /// how large the type is so far
    size: usize,
}

const HINT: &str = "or declare it in the .zsc file with `extern \"./file.js\" fn`";
/// The largest type (its parts, with those of the aliases in it)
const MAX_SIZE: usize = 1000;

type Res<X> = Result<X, TsError>;

impl TsFile {
    /// The function `name`, when it is one and no type has the name
    pub fn fn_decl(self: &Rc<Self>, name: &str, files: &Files) -> Option<&FnDecl> {
        let d = self.fns.get(name).filter(|_| !self.decls.contains_key(name))?;
        (!d.named || self.typed(d, name, files).is_some()).then_some(d)
    }

    /// A reader at the function type of `const name: Name`, past the names of it
    fn typed<'a>(self: &Rc<Self>, d: &FnDecl, name: &str, files: &'a Files<'a>) -> Option<Res<(Reader<'a>, usize)>> {
        let mut r = Reader::new(self, name, files);
        r.start(At::Ret, "type");
        let mut k = d.at + 1;
        loop {
            match r.t(k).clone() {
                T::P('<') => return Some(Ok((r, k))),
                T::P('(') => {
                    let end = matching(&r.f.toks, k) + 1;
                    match r.t(end) {
                        T::P('=') => return Some(Ok((r, k))),
                        // (`(Name)`)
                        T::P(')') => k += 1,
                        _ if r.f.ends(end) => k += 1,
                        _ => return None,
                    }
                }
                T::Ident(n) => {
                    let file = r.f.has_type(&n).then(|| files.home(&r.f, &n).ok()).flatten().filter(|f| f.is_alias(&n))?;
                    // (`Name[]`, `Name | undefined`)
                    let end = past_args(&r.f.toks, k + 1);
                    if !(r.f.ends(end) || matches!(r.t(end), T::P(')' | '='))) {
                        return None;
                    }
                    let inner = match r.args(k, &n, Some(&file), true, 0) {
                        Ok(a) => scope(&file, &n, &a.0),
                        Err(e) => return Some(Err(e)),
                    };
                    let id = (file.id, n.clone());
                    if r.inside.contains(&id) {
                        return None;
                    }
                    r.inside.push(id);
                    k = file.decls[&n].body;
                    r.f = file;
                    r.enter(inner);
                }
                _ => return None,
            }
        }
    }

    /// The function `name` as an `extern fn`
    pub fn function(self: &Rc<Self>, name: &str, files: &Files) -> Res<Sig> {
        let d = &self.fns[name];
        if let Some(p) = d.again {
            return Err(self.err(p, format!("`{name}` is declared more than once: zsc does not read overloads (write one signature, {HINT})")));
        }
        if d.generator {
            return Err(self.err(d.pos, format!("`{name}` is a generator: zsc cannot call it")));
        }
        // (`const f: (x: number) => string = ..`: the type says it all)
        let typed = d.value && self.toks[d.at].t == T::P(':');
        let (mut r, mut k) = (Reader::new(self, name, files), d.at);
        if d.named {
            match self.typed(d, name, files) {
                // (`k`: as if at the `:`)
                Some(found) => {
                    let (reader, at) = found?;
                    (r, k) = (reader, at - 1);
                }
                None => return Err(self.err(d.pos, format!("`{name}` is not a function"))),
            }
        }
        if d.value {
            k += 1;
            if !typed && word(&self.toks[k], "async") {
                k += 1;
            }
        }
        r.at = At::Arg;
        k = r.type_params(k)?;
        let (args, k) = r.params(k, true, 0)?;
        let arrow = |k: usize| *r.t(k) == T::P('=') && *r.t(k + 1) == T::P('>');
        let from = match r.t(k) {
            T::P(':') if !typed => k + 1,
            _ if typed && arrow(k) => k + 2,
            _ => return Err(self.err(d.pos, format!("`{name}` does not say what it returns: write its result type (`: string`), {HINT}"))),
        };
        r.start(At::Ret, "result");
        let (ret, _) = r.ty(from, At::Ret, 0)?;
        Ok(Sig { generics: r.generics, args: args.into_iter().map(|a| a.1).collect(), ret, uses: r.uses })
    }
}

impl<'a> Reader<'a> {
    pub fn new(f: &Rc<TsFile>, name: &str, files: &'a Files<'a>) -> Reader<'a> {
        Reader { files, f: f.clone(), name: name.into(), what: String::new(), at: At::Alias, generics: vec![], args: HashMap::new(), uses: vec![], inside: vec![], texts: HashMap::new(), size: 0 }
    }

    /// Another type of the declaration
    fn start(&mut self, at: At, what: &str) {
        (self.at, self.what, self.size) = (at, what.into(), 0);
    }

    fn t(&self, k: usize) -> &T {
        &self.f.toks[k.min(self.f.toks.len() - 1)].t
    }

    fn bad<X>(&self, k: usize, why: &str) -> Res<X> {
        let k = k.min(self.f.toks.len() - 1);
        let (name, what) = (&self.name, &self.what);
        let msg = match self.at {
            At::Field => format!("the type of `{name}.{what}` is not one zsc reads{why}: {PLAIN} ({TYPES}, functions and tuples of them)"),
            At::Alias => format!("`{name}` is not a type zsc reads{why}: {PLAIN} ({TYPES}, functions and tuples of them)"),
            _ => format!("the {what} of `{name}` is not a type zsc reads{why} ({TYPES}, `T | undefined`, `Promise<T>`, functions and tuples of them; {HINT})"),
        };
        Err(self.f.err(self.f.toks[k].pos, msg))
    }

    /// The type of the field `f` of `owner` at `k`, whether TS may hold a `null` there, and the token after it. `x?: T`
    /// and `x: T | undefined` are an `Option<T>`, whose JS value is just that. `null` beside them is `None` too
    pub fn field(&mut self, k: usize, optional: bool, owner: &str, f: &str) -> Res<(TyS, bool, usize)> {
        let name = std::mem::replace(&mut self.name, owner.into());
        self.start(At::Field, f);
        let (mut u, next) = self.union(k, At::Field, 0)?;
        u.undefined |= optional;
        let null = u.null.is_some();
        let ty = self.whole(k, u, At::Field)?;
        self.name = name;
        Ok((ty, null, next))
    }

    /// The type of `type X = ..`, from the token after the `=`, and whether TS may hold a `null` in it
    pub fn alias_decl(&mut self, k: usize) -> Res<(TyS, bool)> {
        self.start(At::Alias, "");
        self.inside.push((self.f.id, self.name.clone()));
        let (u, next) = self.union(k, At::Alias, 0)?;
        self.ends(next)?;
        let null = u.null.is_some();
        Ok((self.whole(k, u, At::Alias)?, null))
    }

    /// The type of `type X = ..` ends before `k`
    fn ends(&self, k: usize) -> Res<()> {
        if self.f.ends(k) { Ok(()) } else { self.bad(k, "") }
    }

    /// Reads what follows with these type parameters. The ones before
    pub fn enter(&mut self, s: Scope) -> Scope {
        Scope { generics: std::mem::replace(&mut self.generics, s.generics), args: std::mem::replace(&mut self.args, s.args) }
    }

    /// The type arguments of the `n` at token `k`, by the parameters of `file`'s `n`, and the token after them (no file:
    /// `n` cannot be read, and its arguments are only read past). `alias`: each is read as if it were written where its
    /// parameter is
    fn args(&mut self, k: usize, n: &str, file: Option<&Rc<TsFile>>, alias: bool, depth: usize) -> Res<(Vec<Arg>, usize)> {
        let mut args: Vec<Arg> = vec![];
        let mut end = k + 1;
        if *self.t(end) == T::P('<') {
            loop {
                let (a, next) = self.arg(end + 1, alias, depth)?;
                args.push(a);
                // (`<A, B,>`)
                end = next + (*self.t(next) == T::P(',') && *self.t(next + 1) == T::P('>')) as usize;
                match self.t(end) {
                    T::P(',') => {}
                    T::P('>') => break,
                    _ => return self.bad(end, ""),
                }
            }
            end += 1;
        }
        let Some(f) = file else { return Ok((args, end)) };
        let params = &f.decls[n].params;
        if args.len() > params.len() || params[args.len()..].iter().any(|p| p.default.is_none()) {
            return self.bad(k, &format!(": `{n}` takes {} type argument(s)", params.len()));
        }
        if args.len() < params.len() {
            // (a default is the file's that declares it, and may name the parameters before)
            let here = std::mem::replace(&mut self.f, f.clone());
            for p in &params[args.len()..] {
                let outer = self.enter(scope(f, n, &args));
                let (a, next) = self.arg(p.default.unwrap(), alias, depth)?;
                if !matches!(self.t(next), T::P(',' | '>')) {
                    return self.bad(next, "");
                }
                args.push(a);
                self.enter(outer);
            }
            self.f = here;
            // (a type that TS does not export is declared again without its defaults)
            let texts: Vec<&str> = args.iter().map(|a| a.text.as_str()).collect();
            self.texts.insert((self.f.id, k), (format!("{n}<{}>", texts.join(", ")), end - 1));
        }
        Ok((args, end))
    }

    fn arg(&mut self, k: usize, alias: bool, depth: usize) -> Res<(Arg, usize)> {
        let (mut ty, next) = self.union(k, if alias { At::TypeArg } else { At::Inner }, depth + 1)?;
        if !alias {
            ty = Union { ty: Some(self.whole(k, ty, At::Inner)?), ..Union::default() };
        }
        let size = ty.ty.as_ref().map_or(1, size);
        Ok((Arg { ty, text: plain(self.text(k, next - 1)), size }, next))
    }

    /// What the alias `n` at token `use_` stands for, read as if it were written here, and the token after it and its
    /// arguments
    fn alias(&mut self, use_: usize, n: &str, file: Rc<TsFile>, at: At, depth: usize) -> Res<(Union, usize)> {
        let (args, end) = self.args(use_, n, Some(&file), true, depth)?;
        let id = (file.id, n.to_string());
        let d = &file.decls[n];
        if self.inside.contains(&id) {
            return Err(file.err(d.pos, format!("`{n}` is another name for a type that has `{n}` in it: zsc reads a type that holds itself as an object type (`type Node = {{ kids: Node[] }}`)")));
        }
        let body = d.body;
        self.inside.push(id);
        let inner = scope(&file, n, &args);
        let here = std::mem::replace(&mut self.f, file);
        // (the function's type parameters are not the alias's)
        let outer = self.enter(inner);
        let (u, next) = self.union(body, at, depth + 1)?;
        self.ends(next)?;
        let text = plain(self.text(body, next - 1));
        self.enter(outer);
        self.f = here;
        self.inside.pop();
        self.texts.insert((self.f.id, use_), (text, end - 1));
        Ok((u, end))
    }

    /// The object type that the name at `k` is, of the same file, with its type parameters, and the token after it and
    /// its arguments (a union's member: `Ok<T>` of `type Res<T> = Ok<T> | Failed`)
    pub fn member(&mut self, mut k: usize) -> Res<(String, Scope, usize)> {
        let f = self.f.clone();
        let (mut outer, mut after) = (None, 0);
        for _ in 0..MAX_NEST {
            let T::Ident(n) = &f.toks[k].t else { break };
            let (args, end) = self.args(k, n, Some(&f), true, 0)?;
            let before = self.enter(scope(&f, n, &args));
            if outer.is_none() {
                // (a parameter of the union may be in the arguments)
                (outer, after) = (Some(before), end);
            }
            if f.renames(n).is_none() {
                let scope = self.enter(outer.unwrap_or_default());
                return Ok((n.clone(), scope, after));
            }
            k = f.decls[n].body;
        }
        self.bad(k, "")
    }

    /// The tokens `a` to `b` as the file writes them, but for the aliases read in them, which are the types they stand for
    pub fn text(&self, a: usize, b: usize) -> String {
        let chars = |a: usize, b: usize| self.f.chars[a..b.max(a)].iter().collect::<String>();
        let (mut out, mut from) = (String::new(), self.f.toks[a].start);
        let mut k = a;
        while k <= b {
            if let Some((t, end)) = self.texts.get(&(self.f.id, k)) {
                out += &chars(from, self.f.toks[k].start);
                out += t;
                k = *end;
                from = self.f.toks[k].end;
            }
            k += 1;
        }
        out + &chars(from, self.f.toks[b].end)
    }

    /// `<T, U>`
    fn type_params(&mut self, mut k: usize) -> Res<usize> {
        if *self.t(k) != T::P('<') {
            return Ok(k);
        }
        loop {
            let (T::Ident(n), T::P(c @ (',' | '>'))) = (self.t(k + 1).clone(), self.t(k + 2).clone()) else {
                return Err(self.f.err(self.f.toks[k + 1].pos, format!("a type parameter of `{}` is not a plain name: zsc reads `<T>` without `extends` and defaults ({HINT})", self.name)));
            };
            self.generics.push(n);
            k += 2;
            if c == '>' {
                return Ok(k + 1);
            }
        }
    }

    /// The parameters whose `(` is at `k`, and the token after the `)`. `own`: the function's, not of one it takes
    fn params(&mut self, k: usize, own: bool, depth: usize) -> Res<(Vec<(String, TyS)>, usize)> {
        if *self.t(k) != T::P('(') {
            return self.bad(k, "");
        }
        let mut k = k + 1;
        let mut args = vec![];
        loop {
            match self.t(k) {
                T::P(')') => return Ok((args, k + 1)),
                T::P(',') => {
                    k += 1;
                    continue;
                }
                // (`...rest`: a call may give none, so it is not a parameter here)
                T::P('.') if own && *self.t(k + 1) == T::P('.') => {
                    let mut j = k + 3;
                    while !matches!(self.t(j), T::P(')') | T::Eof) {
                        j = if matches!(self.t(j), T::P('(' | '[' | '{')) { matching(&self.f.toks, j) + 1 } else { j + 1 };
                    }
                    k = j;
                    if *self.t(k) == T::Eof {
                        return self.bad(k, "");
                    }
                    continue;
                }
                _ => {}
            }
            let pos = self.f.toks[k].pos;
            let label = match self.t(k) {
                T::Ident(n) if n == "this" => return Err(self.f.err(pos, format!("`{}` has a `this` parameter: zsc calls it as a plain function", self.name))),
                T::Ident(n) => format!("`{n}`"),
                _ => format!("{}", args.len() + 1),
            };
            let written = if let T::Ident(n) = self.t(k) { n.clone() } else { String::new() };
            k = if matches!(self.t(k), T::P('{' | '[')) { matching(&self.f.toks, k) + 1 } else { k + 1 };
            if own {
                self.start(At::Arg, &format!("parameter {label}"));
            }
            let optional = *self.t(k) == T::P('?');
            k += optional as usize;
            if *self.t(k) != T::P(':') {
                return Err(self.f.err(pos, format!("the {} of `{}` has no type: write it (`: string`), {HINT}", self.what, self.name)));
            }
            let at = if own { At::Arg } else { At::Inner };
            let (mut u, mut next) = self.union(k + 1, at, depth)?;
            // (`x: number = 1`)
            let default = own && *self.t(next) == T::P('=');
            if default {
                while !matches!(self.t(next), T::P(',' | ')') | T::Eof) {
                    next = if matches!(self.t(next), T::P('(' | '[' | '{')) { matching(&self.f.toks, next) + 1 } else { next + 1 };
                }
            }
            if optional && !own {
                return self.bad(k - 1, ": an optional parameter of a function");
            }
            u.undefined |= optional || default;
            args.push((written, self.whole(k + 1, u, at)?));
            if !matches!(self.t(next), T::P(',' | ')')) {
                return self.bad(next, "");
            }
            k = next;
        }
    }

    /// The type at `k`, and the token after it
    fn ty(&mut self, k: usize, at: At, depth: usize) -> Res<(TyS, usize)> {
        let (u, next) = self.union(k, at, depth)?;
        Ok((self.whole(k, u, at)?, next))
    }

    /// `u`, read at `k`, as the whole of a type
    fn whole(&self, k: usize, u: Union, at: At) -> Res<TyS> {
        let Some(ty) = u.ty else { return self.bad(k, "") };
        if u.null.is_none() && !u.undefined {
            return Ok(ty);
        }
        if matches!(at, At::Inner | At::Result) {
            return self.bad(k, ": `null` and `undefined` are read in the whole of a parameter, a result or a field, not inside another type");
        }
        // (`None` is given as `undefined`)
        if !u.undefined && at != At::Ret {
            let (name, what, null) = (&self.name, &self.what, u.null.unwrap());
            return match at {
                At::Field => Err(self.f.err(null, format!("`{name}.{what}` takes `null` but not `undefined`, which zsc writes for `None` (write `{what}: T | null | undefined`)"))),
                At::Alias => Err(self.f.err(null, format!("`{name}` takes `null` but not `undefined`, which zsc writes for `None` (write `type {name} = T | null | undefined`)"))),
                _ => self.bad(k, ": it takes `null` but not `undefined`, which zsc passes for `None`"),
            };
        }
        if matches!(ty, TyS::Unit) || matches!(&ty, TyS::Name(n, ..) if n == "Promise") {
            return self.bad(k, "");
        }
        Ok(TyS::Name("Option".into(), vec![ty], self.f.toks[k].pos))
    }

    /// The type at `k`, with the `null` and `undefined` beside it, and the token after it
    fn union(&mut self, mut k: usize, at: At, depth: usize) -> Res<(Union, usize)> {
        if depth > MAX_NEST {
            return self.bad(k, ": it is nested too deeply");
        }
        k += (*self.t(k) == T::P('|')) as usize;
        let mut all = Union::default();
        loop {
            match self.t(k) {
                T::Ident(n) if n == "null" || n == "undefined" => {
                    if n == "null" { all.null = Some(self.f.toks[k].pos) } else { all.undefined = true }
                    k += 1;
                }
                _ if all.ty.is_some() => {
                    if self.at == At::Field {
                        let (name, what) = (&self.name, &self.what);
                        return Err(self.f.err(self.f.toks[k].pos, format!("the type of `{name}.{what}` is a union: {PLAIN} (of a field, `T | undefined`; a union of literals or objects by a name of its own)")));
                    }
                    return self.bad(k, ": a union has a name of its own (`type X = ..`)");
                }
                _ => {
                    let (u, next) = self.one(k, at, depth)?;
                    (all.ty, k) = (u.ty, next);
                    all.null = all.null.or(u.null);
                    all.undefined |= u.undefined;
                }
            }
            if *self.t(k) != T::P('|') {
                break;
            }
            k += 1;
        }
        // (`User["name"]`: on the line of `User`, as TS reads it)
        let t = &self.f.toks[k.min(self.f.toks.len() - 1)];
        if matches!(t.t, T::P('&' | '<' | '.')) || t.t == T::P('[') && !t.nl || word(t, "extends") && !t.nl || word(t, "is") && !t.nl {
            return self.bad(k, "");
        }
        Ok((all, k))
    }

    /// A type that is not a union (but in parentheses, or as an alias), and the token after it
    fn one(&mut self, mut k: usize, at: At, depth: usize) -> Res<(Union, usize)> {
        self.size += 1;
        if self.size > MAX_SIZE {
            return self.bad(k, ": it is too large");
        }
        let readonly = word(&self.f.toks[k], "readonly");
        k += readonly as usize;
        let start = k;
        let pos = self.f.toks[k].pos;
        let name = |n: &str, a: Vec<TyS>| TyS::Name(n.into(), a, pos);
        let mut u = Union::default();
        let mut ty = match self.t(k).clone() {
            T::P('(') => {
                let end = matching(&self.f.toks, k);
                if *self.t(end + 1) == T::P('=') && *self.t(end + 2) == T::P('>') {
                    let (args, _) = self.params(k, false, depth + 1)?;
                    let (ret, next) = self.ty(end + 3, At::Result, depth + 1)?;
                    // (a result goes on as far as it can: nothing follows)
                    return Ok((Union { ty: Some(TyS::Fn(args, Box::new(ret))), ..u }, next));
                }
                let next;
                (u, next) = self.union(k + 1, at, depth + 1)?;
                if *self.t(next) != T::P(')') {
                    return self.bad(next, "");
                }
                k = next + 1;
                u.ty.take()
            }
            T::P('[') => {
                let mut ts = vec![];
                k += 1;
                while *self.t(k) != T::P(']') {
                    // (`[name: string, size: number]`)
                    if matches!(self.t(k), T::Ident(_)) && *self.t(k + 1) == T::P(':') {
                        k += 2;
                    }
                    let (t, next) = self.ty(k, At::Inner, depth + 1)?;
                    ts.push(t);
                    k = match self.t(next) {
                        T::P(',') => next + 1,
                        T::P(']') => next,
                        _ => return self.bad(next, ""),
                    };
                }
                if ts.len() < 2 {
                    return self.bad(start, "");
                }
                k += 1;
                Some(TyS::Tuple(ts))
            }
            T::Ident(n) => {
                k += 1;
                let of = *self.t(k) == T::P('<');
                let ty = match n.as_str() {
                    "void" if matches!(at, At::Ret | At::Result | At::TypeArg) => TyS::Unit,
                    "Array" | "ReadonlyArray" | "Promise" if of => {
                        let promise = n == "Promise";
                        if promise && at != At::Ret {
                            return self.bad(start, ": a `Promise` is read as the result only");
                        }
                        let (t, next) = self.ty(k + 1, if promise { At::Ret } else { At::Inner }, depth + 1)?;
                        if *self.t(next) != T::P('>') || promise && matches!(&t, TyS::Name(n, ..) if n == "Promise") {
                            return self.bad(next, "");
                        }
                        k = next + 1;
                        name(if promise { "Promise" } else { "Array" }, vec![t])
                    }
                    n if self.generics.iter().any(|g| g == n) && !of => name(n, vec![]),
                    n if !of && self.args.contains_key(n) => {
                        let a = self.args[n].clone();
                        self.size += a.size;
                        self.texts.insert((self.f.id, start), (a.text, start));
                        u = a.ty;
                        u.null = u.null.map(|_| pos);
                        match u.ty.take() {
                            Some(TyS::Unit) if !matches!(at, At::Ret | At::Result | At::TypeArg) => return self.bad(start, ""),
                            Some(t) if self.size <= MAX_SIZE => t,
                            Some(_) => return self.bad(start, ": it is too large"),
                            None => return self.bad(start, ""),
                        }
                    }
                    "string" if !of => name("String", vec![]),
                    "number" if !of => name("f64", vec![]),
                    "boolean" if !of => name("bool", vec![]),
                    "bigint" if !of => name("i64", vec![]),
                    "Float64Array" if !of => name("F64Array", vec![]),
                    "Float32Array" if !of => name("F32Array", vec![]),
                    "Int32Array" if !of => name("I32Array", vec![]),
                    n if self.f.has_type(n) && *self.t(k) != T::P('.') => match self.files.home(&self.f, n) {
                        Ok(file) if file.is_alias(n) => {
                            (u, k) = self.alias(start, n, file, at, depth)?;
                            u.null = u.null.map(|_| pos);
                            // (all of it is `undefined`)
                            let Some(t) = u.ty.take() else { return self.bad(start, "") };
                            t
                        }
                        // (an error of the import is one of the type's, where it is looked up)
                        home => {
                            self.uses.push(Use { file: self.f.at.clone(), name: n.into(), pos });
                            let file = home.ok().filter(|f| f.decls[n].bad_param.is_none());
                            let (args, next) = self.args(start, n, file.as_ref(), false, depth)?;
                            k = next;
                            name(n, args.into_iter().filter_map(|a| a.ty.ty).collect())
                        }
                    },
                    _ if of => return self.bad(start, ""),
                    _ if self.at == At::Field && *self.t(k) != T::P('.') => {
                        let (name, what) = (&self.name, &self.what);
                        return Err(self.f.err(pos, format!("`{n}` (the type of `{name}.{what}`) is not declared in this file, or imported by this name from another TS file")));
                    }
                    _ => return self.bad(start, ""),
                };
                Some(ty)
            }
            _ => return self.bad(k, ""),
        };
        // (`T[]`: on the line of `T`, as TS reads it)
        let mut arrays = 0;
        while *self.t(k) == T::P('[') && *self.t(k + 1) == T::P(']') && !self.f.toks[k].nl {
            let of = self.whole(start, Union { ty, ..u }, At::Inner)?;
            if matches!(of, TyS::Unit) || matches!(&of, TyS::Name(n, ..) if n == "Promise") {
                return self.bad(start, "");
            }
            (ty, u) = (Some(TyS::Name("Array".into(), vec![of], pos)), Union::default());
            k += 2;
            arrays += 1;
            if arrays > MAX_NEST {
                return self.bad(start, ": it is nested too deeply");
            }
        }
        // (`readonly` goes on an array or a tuple)
        if readonly && arrays == 0 && !matches!(ty, Some(TyS::Tuple(_))) {
            return self.bad(start, "");
        }
        Ok((Union { ty, ..u }, k))
    }
}

#[cfg(test)]
mod tests {
    use crate::analysis::Sources;
    use std::path::Path;

    /// A TS file being typed (cut anywhere, or with a character gone) is read without a panic
    #[test]
    fn cut_files() {
        let p = Path::new("/nonexistent/api.ts");
        // (what of each file can be read, as a sample: not what uses `./types.ts`, which is not there)
        for (src, some) in [
            (include_str!("../tests/node/ts/api.ts"), ["Shape", "area", "pick", "sum"]),
            (include_str!("../tests/ts_alias/model.ts"), ["Figure", "OnPick", "load", "name_of"]),
            (include_str!("../tests/ts_generic/model.ts"), ["Res", "Visit", "Grid", "mapPage"]),
        ] {
            let read = |text: String| {
                let mut s = Sources::default();
                s.open(p, text.into());
                s.open(Path::new("/nonexistent/ids.ts"), include_str!("../tests/ts_alias/ids.ts").into());
                s.open(Path::new("/nonexistent/page.ts"), include_str!("../tests/ts_generic/page.ts").into());
                crate::tsimport::declared(p, &s)
            };
            let all = read(src.into());
            assert!(some.iter().all(|n| all.contains(&n.to_string())), "{all:?}");
            for (k, c) in src.char_indices() {
                read(src[..k].into());
                read(format!("{}{}", &src[..k], &src[k + c.len_utf8()..]));
            }
        }
    }
}
