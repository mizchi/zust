//! The functions of a TS file, for `import { label } from "./unit.ts"`: `export function f(..): T`, and `export const f`
//! that is an arrow function or has a function type. What they take and give is read from the declaration, so every
//! parameter and the result need their types written.
//!
//! Besides the types of tsimport.rs: `T | null | undefined` as the result, and a parameter that may be left out, is
//! `Option<T>`; `void` is `()`; `Promise<T>`, functions, tuples, type parameters and the numeric typed arrays.

use super::{MAX_NEST, T, Tok, TsError, TsFile};
use crate::ast::{Pos, TyS};
use std::collections::{HashMap, HashSet};

pub struct FnDecl {
    pub pos: Pos,
    pub exported: bool,
    /// the token after the name
    at: usize,
    /// `const f`, not `function f`
    value: bool,
    generator: bool,
    /// another declaration of the name (TS: an overload)
    again: Option<Pos>,
}

pub struct Sig {
    pub generics: Vec<String>,
    pub args: Vec<TyS>,
    pub ret: TyS,
    pub uses: Vec<(String, Pos)>,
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
                out.insert(name.clone(), FnDecl { pos: *pos, exported, at: n + 1, value, generator, again: None });
            }
        }
    }
    // (a `const` that is no function is not one that cannot be read)
    out.retain(|_, d| !d.value || is_function(toks, d.at));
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
fn matching(toks: &[Tok], k: usize) -> usize {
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
    Inner,
}

struct Reader<'a> {
    f: &'a TsFile,
    name: &'a str,
    /// what is read, for the errors
    what: String,
    generics: Vec<String>,
    uses: Vec<(String, Pos)>,
}

const HINT: &str = "or declare it in the .zsc file with `extern \"./file.js\" fn`";

type Res<X> = Result<X, TsError>;

impl TsFile {
    /// The function `name` as an `extern fn`
    pub fn function(&self, name: &str) -> Res<Sig> {
        let d = &self.fns[name];
        if let Some(p) = d.again {
            return Err(self.err(p, format!("`{name}` is declared more than once: zsc does not read overloads (write one signature, {HINT})")));
        }
        if d.generator {
            return Err(self.err(d.pos, format!("`{name}` is a generator: zsc cannot call it")));
        }
        let mut r = Reader { f: self, name, what: String::new(), generics: vec![], uses: vec![] };
        let mut k = d.at;
        // (`const f: (x: number) => string = ..`: the type says it all)
        let typed = d.value && self.toks[k].t == T::P(':');
        if d.value {
            k += 1;
            if word(&self.toks[k], "async") {
                k += 1;
            }
        }
        k = r.type_params(k)?;
        let (args, k) = r.params(k, true, 0)?;
        let arrow = |k: usize| self.toks[k].t == T::P('=') && self.toks[k + 1].t == T::P('>');
        r.what = "result".into();
        let from = match self.toks[k].t {
            T::P(':') if !typed => k + 1,
            _ if typed && arrow(k) => k + 2,
            _ => return Err(self.err(d.pos, format!("`{name}` does not say what it returns: write its result type (`: string`), {HINT}"))),
        };
        let (ret, _) = r.ty(from, At::Ret, 0)?;
        Ok(Sig { generics: r.generics, args: args.into_iter().map(|a| a.1).collect(), ret, uses: r.uses })
    }
}

impl Reader<'_> {
    fn t(&self, k: usize) -> &T {
        &self.f.toks[k.min(self.f.toks.len() - 1)].t
    }

    fn bad<X>(&self, k: usize, why: &str) -> Res<X> {
        let k = k.min(self.f.toks.len() - 1);
        Err(self.f.err(self.f.toks[k].pos, format!("the {} of `{}` is not a type zsc reads{why} ({}, `T | undefined`, `Promise<T>`, functions and tuples of them; {HINT})", self.what, self.name, super::TYPES)))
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
                self.what = format!("parameter {label}");
            }
            let optional = *self.t(k) == T::P('?');
            k += optional as usize;
            if *self.t(k) != T::P(':') {
                return Err(self.f.err(pos, format!("the {} of `{}` has no type: write it (`: string`), {HINT}", self.what, self.name)));
            }
            let (mut ty, mut next) = self.ty(k + 1, if own { At::Arg } else { At::Inner }, depth)?;
            // (`x: number = 1`)
            let default = own && *self.t(next) == T::P('=');
            if default {
                while !matches!(self.t(next), T::P(',' | ')') | T::Eof) {
                    next = if matches!(self.t(next), T::P('(' | '[' | '{')) { matching(&self.f.toks, next) + 1 } else { next + 1 };
                }
            }
            if optional && !own {
                return self.bad(k - 1, ": an optional parameter of a function it takes");
            }
            if (optional || default) && !matches!(&ty, TyS::Name(n, ..) if n == "Option") {
                ty = TyS::Name("Option".into(), vec![ty], pos);
            }
            args.push((written, ty));
            if !matches!(self.t(next), T::P(',' | ')')) {
                return self.bad(next, "");
            }
            k = next;
        }
    }

    /// The type at `k`, and the token after it
    fn ty(&mut self, mut k: usize, at: At, depth: usize) -> Res<(TyS, usize)> {
        if depth > MAX_NEST {
            return self.bad(k, ": it is nested too deeply");
        }
        let start = k;
        let pos = self.f.toks[k].pos;
        k += (*self.t(k) == T::P('|')) as usize;
        let (mut null, mut undefined, mut ty) = (false, false, None);
        loop {
            match self.t(k) {
                T::Ident(n) if n == "null" || n == "undefined" => {
                    if n == "null" { null = true } else { undefined = true }
                    k += 1;
                }
                _ if ty.is_some() => return self.bad(k, ": a union has a name of its own (`type X = ..`)"),
                _ => {
                    let (t, next) = self.one(k, at, depth)?;
                    (ty, k) = (Some(t), next);
                }
            }
            if *self.t(k) != T::P('|') {
                break;
            }
            k += 1;
        }
        if matches!(self.t(k), T::P('&' | '<' | '.')) || word(&self.f.toks[k], "extends") || word(&self.f.toks[k], "is") {
            return self.bad(k, "");
        }
        let Some(ty) = ty else { return self.bad(start, "") };
        if !null && !undefined {
            return Ok((ty, k));
        }
        if !matches!(at, At::Arg | At::Ret) {
            return self.bad(start, ": `null` and `undefined` are read in the whole of a parameter or a result, not inside another type");
        }
        // (`None` is given as `undefined`)
        if at == At::Arg && !undefined {
            return self.bad(start, ": it takes `null` but not `undefined`, which zsc passes for `None`");
        }
        if matches!(ty, TyS::Unit) || matches!(&ty, TyS::Name(n, ..) if n == "Promise") {
            return self.bad(start, "");
        }
        Ok((TyS::Name("Option".into(), vec![ty], pos), k))
    }

    /// A type that is not a union
    fn one(&mut self, mut k: usize, at: At, depth: usize) -> Res<(TyS, usize)> {
        let readonly = word(&self.f.toks[k], "readonly");
        k += readonly as usize;
        let start = k;
        let pos = self.f.toks[k].pos;
        let name = |n: &str, a: Vec<TyS>| TyS::Name(n.into(), a, pos);
        let mut ty = match self.t(k).clone() {
            T::P('(') => {
                let end = matching(&self.f.toks, k);
                if *self.t(end + 1) == T::P('=') && *self.t(end + 2) == T::P('>') {
                    let (args, _) = self.params(k, false, depth + 1)?;
                    let (ret, next) = self.ty(end + 3, At::Result, depth + 1)?;
                    // (a result goes on as far as it can: nothing follows)
                    return Ok((TyS::Fn(args, Box::new(ret)), next));
                }
                let (t, next) = self.ty(k + 1, At::Inner, depth + 1)?;
                if *self.t(next) != T::P(')') {
                    return self.bad(next, "");
                }
                k = next + 1;
                t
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
                TyS::Tuple(ts)
            }
            T::Ident(n) => {
                k += 1;
                let of = *self.t(k) == T::P('<');
                match n.as_str() {
                    "void" if matches!(at, At::Ret | At::Result) => TyS::Unit,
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
                    _ if of => return self.bad(start, ""),
                    "string" => name("String", vec![]),
                    "number" => name("f64", vec![]),
                    "boolean" => name("bool", vec![]),
                    "bigint" => name("i64", vec![]),
                    "Float64Array" => name("F64Array", vec![]),
                    "Float32Array" => name("F32Array", vec![]),
                    "Int32Array" => name("I32Array", vec![]),
                    n if self.generics.iter().any(|g| g == n) => name(n, vec![]),
                    n if self.f.has_type(n) => {
                        self.uses.push((n.into(), pos));
                        name(n, vec![])
                    }
                    _ => return self.bad(start, ""),
                }
            }
            _ => return self.bad(k, ""),
        };
        // (`T[]`: on the line of `T`, as TS reads it)
        while *self.t(k) == T::P('[') && *self.t(k + 1) == T::P(']') && !self.f.toks[k].nl {
            if matches!(ty, TyS::Unit) || matches!(&ty, TyS::Name(n, ..) if n == "Promise") {
                return self.bad(start, "");
            }
            ty = TyS::Name("Array".into(), vec![ty], pos);
            k += 2;
        }
        Ok((ty, k))
    }
}

#[cfg(test)]
mod tests {
    use crate::analysis::Sources;
    use std::path::Path;

    /// A TS file being typed (cut anywhere, or with a character gone) is read without a panic
    #[test]
    fn cut_files() {
        let src = include_str!("../tests/node/ts/api.ts");
        let p = Path::new("/nonexistent/api.ts");
        let read = |text: String| {
            let mut s = Sources::default();
            s.open(p, text.into());
            crate::tsimport::declared(p, &s)
        };
        // (all but the one that uses `./types.ts`, which is not there)
        assert!(read(src.into()).contains(&"pick".to_string()));
        for (k, c) in src.char_indices() {
            read(src[..k].into());
            read(format!("{}{}", &src[..k], &src[k + c.len_utf8()..]));
        }
    }
}
