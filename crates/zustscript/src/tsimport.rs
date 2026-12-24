//! `import type { User, Post } from "./model.ts";`: record types read from a TS file; and `import { label } from
//! "./unit.ts";`: its functions, as `extern fn`s of the types it declares them with (tsfn.rs).
//!
//! zsc reads the subset of TS a zustscript record can be: an `interface` (or a `type X = { .. }`) without type
//! parameters or `extends`, whose fields are `string`, `number` (`f64`), `boolean`, `bigint` (`i64`), optional ones
//! (`x?: T` and `x: T | undefined`: `Option<T>`), arrays of those (`T[]`, `readonly T[]`, `Array<T>`, `ReadonlyArray<T>`), and other such types of the
//! same file, or of one it imports them from. A type the import needs is read with it (and can be named in the zsc file too). Everything else in
//! the file is skipped; a type the import needs that is not in the subset is an error at its place in the TS file.
//!
//! The JS output needs nothing (a record is a plain object); the `.d.ts` imports the TS type instead of declaring
//! its own, so TS sees one type.

use crate::analysis::{Expanded, Sources};
use crate::ast::{Item, Pos, TsEnum, TsFrom, TyS};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[path = "tsfn.rs"]
mod tsfn;
use tsfn::FnDecl;

/// An error in a TS file (or, with `file: None`, at an import of the zsc file)
pub struct TsError {
    pub file: Option<(String, String)>,
    pub pos: Pos,
    pub msg: String,
}

impl TsError {
    /// The message where only the import can be shown: with the place in the imported file, if it is there
    pub fn at_import(&self) -> String {
        let Some((file, _)) = &self.file else { return self.msg.clone() };
        let name = Path::new(file).file_name().map_or(file.clone(), |f| f.to_string_lossy().to_string());
        format!("{name}:{}:{}: {}", self.pos.line, self.pos.col + 1, self.msg)
    }
}

#[derive(Clone, Debug, PartialEq)]
enum T {
    Ident(String),
    Str(String),
    P(char),
    /// `=>`, `...`, `?.`, numbers and other text the subset never uses
    Other(String),
    Eof,
}

#[derive(Clone, Debug)]
struct Tok {
    t: T,
    pos: Pos,
    /// the token's text: `src[start..end]` (in chars)
    start: usize,
    end: usize,
    /// a line ends between this token and the one before (a field's separator, as in TS)
    nl: bool,
}

/// A line terminator, as TS counts them (LF, CR, U+2028, U+2029)
fn line_end(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// Whether a `/` after token `prev` starts a regular expression (not a division): after an operator, an opening
/// bracket, a keyword, or the `)` that closes the condition of `if` / `while` / `for` / `with` (`ctrl`), as JS
/// decides
fn regex_after(prev: Option<&T>, ctrl: bool) -> bool {
    match prev {
        None => true,
        Some(T::P(')')) => ctrl,
        Some(T::P(c)) => !matches!(c, ')' | ']'),
        Some(T::Ident(k)) => matches!(
            k.as_str(),
            "return" | "typeof" | "instanceof" | "in" | "of" | "new" | "delete" | "void" | "throw" | "case" | "do" | "else" | "yield" | "await"
        ),
        Some(_) => false,
    }
}

fn lex(src: &str) -> Vec<Tok> {
    let s: Vec<char> = src.chars().collect();
    let (mut i, mut line, mut col) = (0usize, 1u32, 0u32);
    let mut out: Vec<Tok> = vec![];
    let mut nl = false;
    // (each open `(`: whether it starts the condition of `if` / `while` / `for` / `with`; and whether the last
    // token is the `)` that closed one)
    let mut parens: Vec<bool> = vec![];
    let mut ctrl = false;
    let adv = |i: &mut usize, line: &mut u32, col: &mut u32, s: &[char]| {
        // (CR LF is one line end)
        if line_end(s[*i]) && !(s[*i] == '\r' && s.get(*i + 1) == Some(&'\n')) {
            *line += 1;
            *col = 0;
        } else {
            *col += 1;
        }
        *i += 1;
    };
    while i < s.len() {
        let c = s[i];
        let pos = Pos { line, col };
        let start = i;
        let before = out.len();
        if c.is_whitespace() {
            nl |= line_end(c);
            adv(&mut i, &mut line, &mut col, &s);
        } else if c == '/' && s.get(i + 1) == Some(&'/') {
            while i < s.len() && !line_end(s[i]) {
                adv(&mut i, &mut line, &mut col, &s);
            }
        } else if c == '/' && s.get(i + 1) == Some(&'*') {
            while i < s.len() && !(s[i] == '*' && s.get(i + 1) == Some(&'/')) {
                nl |= line_end(s[i]);
                adv(&mut i, &mut line, &mut col, &s);
            }
            for _ in 0..2 {
                if i < s.len() {
                    adv(&mut i, &mut line, &mut col, &s);
                }
            }
        } else if c == '"' || c == '\'' || c == '`' {
            // (a template literal's `${..}` is skipped with it: the subset has none at the top level)
            adv(&mut i, &mut line, &mut col, &s);
            let mut v = String::new();
            while i < s.len() && s[i] != c {
                if s[i] == '\\' && i + 1 < s.len() {
                    // (an escape: its character, so `"\u0064one"` is the tag `done`)
                    adv(&mut i, &mut line, &mut col, &s);
                    let e = s[i];
                    adv(&mut i, &mut line, &mut col, &s);
                    let hex = |i: &mut usize, line: &mut u32, col: &mut u32, n: Option<usize>| -> Option<u32> {
                        let mut h = String::new();
                        if n.is_none() {
                            // `\u{..}`
                            adv(i, line, col, &s);
                            while *i < s.len() && s[*i] != '}' {
                                h.push(s[*i]);
                                adv(i, line, col, &s);
                            }
                            if *i < s.len() {
                                adv(i, line, col, &s);
                            }
                        } else {
                            for _ in 0..n.unwrap() {
                                if *i < s.len() {
                                    h.push(s[*i]);
                                    adv(i, line, col, &s);
                                }
                            }
                        }
                        u32::from_str_radix(&h, 16).ok()
                    };
                    let ch = match e {
                        'n' => Some('\n'),
                        't' => Some('\t'),
                        'r' => Some('\r'),
                        'b' => Some('\u{8}'),
                        'f' => Some('\u{c}'),
                        'v' => Some('\u{b}'),
                        '0' => Some('\0'),
                        'x' => hex(&mut i, &mut line, &mut col, Some(2)).and_then(char::from_u32),
                        'u' => {
                            let u = if i < s.len() && s[i] == '{' { hex(&mut i, &mut line, &mut col, None) } else { hex(&mut i, &mut line, &mut col, Some(4)) };
                            // (UTF-16: a high surrogate and the low one after it, `\uD835\uDC9C`, are one character; a
                            // lone surrogate is no character: U+FFFD, not dropped)
                            match u {
                                Some(hi @ 0xD800..=0xDBFF) if s.get(i) == Some(&'\\') && s.get(i + 1) == Some(&'u') && s.get(i + 2) != Some(&'{') => {
                                    let save = (i, line, col);
                                    adv(&mut i, &mut line, &mut col, &s);
                                    adv(&mut i, &mut line, &mut col, &s);
                                    match hex(&mut i, &mut line, &mut col, Some(4)) {
                                        Some(lo @ 0xDC00..=0xDFFF) => char::from_u32(0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)),
                                        _ => {
                                            (i, line, col) = save;
                                            Some('\u{FFFD}')
                                        }
                                    }
                                }
                                Some(c) => Some(char::from_u32(c).unwrap_or('\u{FFFD}')),
                                None => None,
                            }
                        }
                        // (a line continuation: CR LF is one line end)
                        '\r' if i < s.len() && s[i] == '\n' => {
                            adv(&mut i, &mut line, &mut col, &s);
                            None
                        }
                        c if line_end(c) => None,
                        c => Some(c),
                    };
                    v.extend(ch);
                    continue;
                }
                v.push(s[i]);
                adv(&mut i, &mut line, &mut col, &s);
            }
            if i < s.len() {
                adv(&mut i, &mut line, &mut col, &s);
            }
            out.push(Tok { t: T::Str(v), pos, start, end: i, nl });
        } else if c.is_alphabetic() || c == '_' || c == '$' {
            let mut v = String::new();
            while i < s.len() && (s[i].is_alphanumeric() || s[i] == '_' || s[i] == '$') {
                v.push(s[i]);
                adv(&mut i, &mut line, &mut col, &s);
            }
            out.push(Tok { t: T::Ident(v), pos, start, end: i, nl });
        } else if c.is_ascii_digit() {
            let mut v = String::new();
            while i < s.len() && (s[i].is_alphanumeric() || s[i] == '.' || s[i] == '_') {
                v.push(s[i]);
                adv(&mut i, &mut line, &mut col, &s);
            }
            out.push(Tok { t: T::Other(v), pos, start, end: i, nl });
        } else if c == '/' && regex_after(out.last().map(|t| &t.t), ctrl) {
            // (a regular expression: opaque, so its brackets are not structure; `/` inside `[..]` does not end it)
            adv(&mut i, &mut line, &mut col, &s);
            let mut class = false;
            while i < s.len() && !line_end(s[i]) && (class || s[i] != '/') {
                match s[i] {
                    '\\' if i + 1 < s.len() => adv(&mut i, &mut line, &mut col, &s),
                    '[' => class = true,
                    ']' => class = false,
                    _ => {}
                }
                adv(&mut i, &mut line, &mut col, &s);
            }
            if i < s.len() && s[i] == '/' {
                adv(&mut i, &mut line, &mut col, &s);
            }
            while i < s.len() && s[i].is_alphabetic() {
                adv(&mut i, &mut line, &mut col, &s);
            }
            out.push(Tok { t: T::Other(s[start..i].iter().collect()), pos, start, end: i, nl });
        } else {
            let closes_ctrl = match c {
                '(' => {
                    // (the keyword, not a property named like it: `obj.if(4) / 2` divides)
                    let n = out.len();
                    // (`for await (..)`: the keyword is the one before `await`)
                    let is = |j: usize, ks: &[&str]| matches!(&out[j].t, T::Ident(k) if ks.contains(&k.as_str())) && !(j >= 1 && out[j - 1].t == T::P('.'));
                    let kw = n >= 1 && (is(n - 1, &["if", "while", "for", "with"]) || (is(n - 1, &["await"]) && n >= 2 && is(n - 2, &["for"])));
                    parens.push(kw);
                    false
                }
                ')' => parens.pop().unwrap_or(false),
                _ => false,
            };
            adv(&mut i, &mut line, &mut col, &s);
            out.push(Tok { t: T::P(c), pos, start, end: i, nl });
            if out.len() > before {
                nl = false;
            }
            ctrl = closes_ctrl;
            continue;
        }
        if out.len() > before {
            nl = false;
            ctrl = false;
        }
    }
    out.push(Tok { t: T::Eof, pos: Pos { line, col }, start: i, end: i, nl });
    out
}

/// A declaration of the TS file: where its body starts (`{` of an interface, the token after `=` of a type alias)
struct Decl {
    pos: Pos,
    /// `interface X<..>` / `type X<..>`: the type parameters' `<`
    generic: bool,
    extends: bool,
    interface: bool,
    exported: bool,
    body: usize,
    /// another declaration of the same name (TS merges interfaces: not read yet)
    again: Option<Pos>,
}

const PLAIN: &str = "zsc reads plain records and unions from TS for now";
const TYPES: &str = "string, number, boolean, bigint, arrays, and the file's other records and unions";

#[derive(Clone)]
enum Fty {
    Ty(TyS),
    /// a string literal type (a tag)
    Lit(String, Pos),
}

struct Member {
    name: String,
    ty: Fty,
    /// `x?: T`
    optional: bool,
    /// its type has a `null`
    null: bool,
    /// as the file writes it: `readonly tags: string[]`
    text: String,
}

/// A declaration read: a record (its fields, its members' text), or an enum (its variants, how its values look in
/// JS, the union's text)
enum Read {
    Record(Vec<(String, TyS)>, Vec<String>, Vec<String>, Vec<(String, String)>),
    Enum(Vec<(String, Vec<TyS>)>, TsEnum, String, Vec<(String, String)>),
}

/// How deep a field's type nests (arrays of arrays, parentheses)
const MAX_NEST: usize = 50;

struct TsFile {
    path: String,
    src: String,
    chars: Vec<char>,
    toks: Vec<Tok>,
    decls: HashMap<String, Decl>,
    fns: HashMap<String, FnDecl>,
    /// `import { A } from "./a"`: a name here, the module, its name there
    imports: HashMap<String, (String, String)>,
}

impl TsFile {
    fn read(path: &Path, sources: &Sources) -> Result<TsFile, String> {
        let src = sources.read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let toks = lex(&src);
        // (the top-level declarations: `interface X` and `type X =` outside any braces, brackets or parentheses)
        let mut decls = HashMap::new();
        let mut depth = 0i32;
        let mut k = 0;
        while k < toks.len() {
            match &toks[k].t {
                T::P('{' | '(' | '[') => depth += 1,
                T::P('}' | ')' | ']') => depth -= 1,
                T::Ident(kw) if depth == 0 && (kw == "interface" || kw == "type") => {
                    if let Some(Tok { t: T::Ident(name), pos, .. }) = toks.get(k + 1) {
                        let interface = kw == "interface";
                        // (`export interface`, `export declare interface`)
                        let before = |n: usize, w: &str| k >= n && matches!(&toks[k - n].t, T::Ident(x) if x == w);
                        let exported = before(1, "export") || (before(1, "declare") && before(2, "export"));
                        let mut j = k + 2;
                        let generic = toks[j].t == T::P('<');
                        // (to the body: past `<..>` and `extends ..`)
                        let mut extends = false;
                        let mut angle = 0;
                        while j < toks.len() {
                            match &toks[j].t {
                                T::P('<') => angle += 1,
                                T::P('>') if angle > 0 => angle -= 1,
                                T::Ident(e) if angle == 0 && e == "extends" => extends = true,
                                T::P('{') if angle == 0 && interface => break,
                                T::P('=') if angle == 0 && !interface => {
                                    j += 1;
                                    break;
                                }
                                T::P(';') | T::Eof if angle == 0 => break,
                                _ => {}
                            }
                            j += 1;
                        }
                        // (a `type` that is not `type X = ..`, e.g. `import type`, is not a declaration)
                        if interface || toks.get(j.wrapping_sub(1)).is_some_and(|t| t.t == T::P('=')) {
                            match decls.get_mut(name) {
                                Some(d) => {
                                    let d: &mut Decl = d;
                                    d.again.get_or_insert(*pos);
                                }
                                None => {
                                    decls.insert(name.clone(), Decl { pos: *pos, generic, extends, interface, exported, body: j, again: None });
                                }
                            }
                        }
                        k = j;
                        continue;
                    }
                }
                _ => {}
            }
            k += 1;
        }
        let mut listed = HashSet::new();
        // (`export { A, B }` / `export type { A }` at the top level: those declarations are exported too)
        let mut depth = 0i32;
        let mut k = 0;
        while k < toks.len() {
            match &toks[k].t {
                T::P('{' | '(' | '[') => depth += 1,
                T::P('}' | ')' | ']') => depth -= 1,
                T::Ident(e) if depth == 0 && e == "export" => {
                    let mut j = k + 1;
                    if matches!(&toks[j].t, T::Ident(t) if t == "type") {
                        j += 1;
                    }
                    if toks[j].t == T::P('{') {
                        // (`export { A } from "./other"` re-exports another module's `A`: not the local one)
                        let close = (j..toks.len()).find(|&x| toks[x].t == T::P('}') || toks[x].t == T::Eof).unwrap_or(j);
                        if matches!(toks.get(close + 1).map(|t| &t.t), Some(T::Ident(f)) if f == "from") {
                            k = close + 1;
                            continue;
                        }
                        j += 1;
                        while j < toks.len() && toks[j].t != T::P('}') {
                            // (a plain name; `A as B` exports another name, not read)
                            if let T::Ident(n) = &toks[j].t {
                                let renamed = matches!(&toks[j + 1].t, T::Ident(a) if a == "as");
                                if !renamed && n != "type" {
                                    listed.insert(n.clone());
                                    if let Some(d) = decls.get_mut(n) {
                                        let d: &mut Decl = d;
                                        d.exported = true;
                                    }
                                }
                                if renamed {
                                    j += 2;
                                }
                            }
                            j += 1;
                        }
                        k = j + 1;
                        continue;
                    }
                }
                _ => {}
            }
            k += 1;
        }
        let chars = src.chars().collect();
        let fns = tsfn::functions(&toks, &listed);
        let imports = tsfn::imports(&toks);
        Ok(TsFile { path: path.display().to_string(), src, chars, toks, decls, fns, imports })
    }

    fn err(&self, pos: Pos, msg: impl Into<String>) -> TsError {
        TsError { file: Some((self.path.clone(), self.src.clone())), pos, msg: msg.into() }
    }

    /// Is the name a type of this file, or one it imports from another
    fn has_type(&self, n: &str) -> bool {
        self.decls.contains_key(n) || self.imports.get(n).is_some_and(|(_, there)| there == n)
    }

    /// The checks every declaration passes: one declaration, no type parameters, no `extends`
    fn plain_decl(&self, name: &str) -> Result<&Decl, TsError> {
        let d = &self.decls[name];
        if let Some(p) = d.again {
            return Err(self.err(p, format!("`{name}` is declared more than once: {PLAIN} (TS merges the declarations; write them as one)")));
        }
        if d.generic {
            return Err(self.err(d.pos, format!("`{name}` has type parameters: {PLAIN} (no type parameters, no `extends`)")));
        }
        if d.extends {
            return Err(self.err(d.pos, format!("`{name}` extends another type: {PLAIN} (write its fields out)")));
        }
        Ok(d)
    }

    /// Declaration `name` as a record or an enum, and the names of the file's types it uses
    fn decl(&self, name: &str) -> Result<(Read, Vec<(String, Pos)>), TsError> {
        let d = self.plain_decl(name)?;
        let mut uses = vec![];
        // (an interface, or `type X = { .. }` that is only the object: a record)
        let k = d.body;
        if d.interface && self.toks[k].t != T::P('{') {
            return Err(self.err(d.pos, format!("`{name}` has no `{{ .. }}`")));
        }
        let object = d.interface || (self.toks[k].t == T::P('{') && !matches!(self.toks[self.close(k)? + 1].t, T::P('|')));
        if object {
            let (members, close) = self.object(if d.interface { k } else { k }, name, &mut uses)?;
            // (`type X = { .. } & ..`: the whole alias must be the object)
            // (or a conditional type: `type X = { .. } extends Y ? .. : ..`)
            let goes_on = matches!(self.toks[close + 1].t, T::P('&' | '[' | '.' | '<')) || matches!(&self.toks[close + 1].t, T::Ident(e) if e == "extends");
            if !d.interface && goes_on {
                return Err(self.err(self.toks[close + 1].pos, format!("`{name}` is not only an object type (an intersection, an array or a conditional type of one): {PLAIN}")));
            }
            let mut fields = vec![];
            let mut texts = vec![];
            let optional = members.iter().filter(|m| m.optional).map(|m| m.name.clone()).collect();
            let nulls = members.iter().filter(|m| m.null).map(|m| (String::new(), m.name.clone())).collect();
            for m in members {
                let Fty::Ty(t) = m.ty else {
                    let Fty::Lit(_, p) = m.ty else { unreachable!() };
                    return Err(self.err(p, format!("`{name}.{}` is a string literal type: {PLAIN} (a union of them is an enum)", m.name)));
                };
                texts.push(m.text);
                fields.push((m.name, t));
            }
            return Ok((Read::Record(fields, optional, texts, nulls), uses));
        }
        self.union(name, k, &mut uses).map(|r| (r, uses))
    }

    /// The index of the `}` closing the `{` at `k`
    fn close(&self, k: usize) -> Result<usize, TsError> {
        let mut depth = 0;
        let mut j = k;
        while j < self.toks.len() - 1 {
            match self.toks[j].t {
                T::P('{') => depth += 1,
                T::P('}') => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(j);
                    }
                }
                _ => {}
            }
            j += 1;
        }
        Err(self.err(self.toks[k].pos, "this `{` is not closed before the end of the file"))
    }

    /// The members of the object type whose `{` is at `k`, and the index of its `}`
    fn object(&self, mut k: usize, owner: &str, uses: &mut Vec<(String, Pos)>) -> Result<(Vec<Member>, usize), TsError> {
        k += 1;
        let mut members = vec![];
        loop {
            let t = &self.toks[k];
            match &t.t {
                T::P('}') => break,
                T::P(';' | ',') => {
                    k += 1;
                    continue;
                }
                _ => {}
            }
            // `readonly name: T`
            let ro = matches!(&t.t, T::Ident(r) if r == "readonly") && matches!(self.toks[k + 1].t, T::Ident(_));
            if ro {
                k += 1;
            }
            let ft = &self.toks[k];
            let T::Ident(f) = &ft.t else {
                return Err(self.err(ft.pos, format!("a member of `{owner}` that is not `field: type` (methods, index signatures and quoted names are not read): {PLAIN}")));
            };
            if members.iter().any(|m: &Member| m.name == *f) {
                return Err(self.err(ft.pos, format!("`{owner}.{f}` is declared twice")));
            }
            if f == "__proto__" {
                return Err(self.err(ft.pos, format!("`{owner}.__proto__`: a member named `__proto__` is the prototype in JS, not a field: zsc does not read it")));
            }
            k += 1;
            let optional = self.toks[k].t == T::P('?');
            if optional {
                k += 1;
            }
            match &self.toks[k].t {
                T::P(':') => {}
                _ => return Err(self.err(self.toks[k].pos, format!("`{owner}.{f}` is not `field: type` (a method is not read): {PLAIN}"))),
            }
            k += 1;
            let from = self.toks[k].start;
            // (a string literal type: the tag of a union's member)
            let next;
            let mut null = false;
            let ty = match &self.toks[k].t {
                T::Str(lit) if !optional && (matches!(self.toks[k + 1].t, T::P(';' | ',' | '}')) || self.toks[k + 1].nl) => {
                    next = k + 1;
                    Fty::Lit(lit.clone(), self.toks[k].pos)
                }
                _ => {
                    let t;
                    (t, null, next) = self.field_ty(k, optional, uses, owner, f)?;
                    Fty::Ty(t)
                }
            };
            let text: String = self.chars[from..self.toks[next - 1].end].iter().collect();
            k = next;
            // (`;`, `,`, or the end of the line, as TS separates members)
            match &self.toks[k].t {
                T::P(';' | ',' | '}') => {}
                _ if self.toks[k].nl => {}
                _ => return Err(self.err(self.toks[k].pos, format!("the type of `{owner}.{f}` is not one zsc reads: {PLAIN} ({TYPES})"))),
            }
            members.push(Member { name: f.clone(), ty, optional, null, text: format!("{}{f}{}: {text}", if ro { "readonly " } else { "" }, if optional { "?" } else { "" }) });
        }
        Ok((members, k))
    }

    /// The type of a field at `k`, and the token after it. `x?: T` and `x: T | undefined` are an `Option<T>`, whose JS
    /// value is just that. `null` beside them is `None` too
    fn field_ty(&self, start: usize, optional: bool, uses: &mut Vec<(String, Pos)>, owner: &str, f: &str) -> Result<(TyS, bool, usize), TsError> {
        let (mut null, mut undefined, mut ty) = (None, optional, None);
        let mut k = start;
        loop {
            match &self.toks[k].t {
                T::Ident(n) if n == "undefined" => undefined = true,
                T::Ident(n) if n == "null" => null = Some(self.toks[k].pos),
                _ if ty.is_none() => {
                    let (t, next) = self.ty(k, uses, owner, f)?;
                    ty = Some(t);
                    k = next - 1;
                }
                _ => return Err(self.err(self.toks[k].pos, format!("the type of `{owner}.{f}` is a union: {PLAIN} (of a field, `T | undefined`; a union of literals or objects by a name of its own)"))),
            }
            k += 1;
            if self.toks[k].t != T::P('|') {
                break;
            }
            k += 1;
        }
        let pos = self.toks[start].pos;
        match (ty, undefined, null) {
            (Some(t), false, None) => Ok((t, false, k)),
            // (`None` is written as `undefined`)
            (Some(_), false, Some(p)) => Err(self.err(p, format!("`{owner}.{f}` takes `null` but not `undefined`, which zsc writes for `None` (write `{f}: T | null | undefined`)"))),
            (Some(t), true, _) => Ok((TyS::Name("Option".into(), vec![t], pos), null.is_some(), k)),
            (None, ..) => Err(self.err(pos, format!("the type of `{owner}.{f}` is not one zsc reads: {PLAIN} ({TYPES})"))),
        }
    }

    /// `type X = "a" | "b"` (an enum without data: the strings are its values) or `type X = { kind: "a"; .. } | ..`
    /// (each member an object, or the name of one in the file, with a field of a string literal type, the same in
    /// every member: the enum's tag)
    fn union(&self, name: &str, body: usize, uses: &mut Vec<(String, Pos)>) -> Result<Read, TsError> {
        let mut k = body;
        // (`type X = ("a" | "b")`: the parentheses close before anything that would go on)
        let paren = self.toks[k].t == T::P('(');
        if paren {
            k += 1;
        }
        if self.toks[k].t == T::P('|') {
            k += 1;
        }
        let src = |a: usize, b: usize| -> String { self.chars[self.toks[a].start..self.toks[b].end].iter().collect() };
        let mut lits: Vec<(String, Pos)> = vec![];
        let mut objs: Vec<(Vec<Member>, Pos)> = vec![];
        // (each member as the file writes it; a named one as its object, so the union reads the same anywhere)
        let mut texts: Vec<String> = vec![];
        loop {
            let t = &self.toks[k];
            match &t.t {
                T::Str(v) => {
                    lits.push((v.clone(), t.pos));
                    texts.push(src(k, k));
                    k += 1;
                }
                T::P('{') => {
                    let (ms, close) = self.object(k, name, uses)?;
                    objs.push((ms, t.pos));
                    texts.push(src(k, close));
                    k = close + 1;
                }
                // (a member named: an object type of the file, read for its shape)
                T::Ident(n) if self.decls.contains_key(n) => {
                    let d = self.plain_decl(n)?;
                    let b = if d.interface || self.toks[d.body].t == T::P('{') { d.body } else {
                        return Err(self.err(t.pos, format!("`{n}`, a member of `{name}`, is not an object type: {PLAIN}")));
                    };
                    let (ms, close) = self.object(b, n, uses)?;
                    // (the whole declaration must be the object: not `type A = { .. } & ..`)
                    let goes_on = matches!(self.toks[close + 1].t, T::P('&' | '[' | '.' | '<' | '|')) || matches!(&self.toks[close + 1].t, T::Ident(e) if e == "extends");
                    if !d.interface && goes_on {
                        return Err(self.err(self.toks[close + 1].pos, format!("`{n}`, a member of `{name}`, is not only an object type: {PLAIN}")));
                    }
                    objs.push((ms, t.pos));
                    texts.push(src(b, close));
                    k += 1;
                }
                _ => return Err(self.err(t.pos, format!("`{name}` is not a record or a union zsc reads: {PLAIN} (an object type, a union of string literals, or a union of objects with a string tag field)"))),
            }
            if self.toks[k].t == T::P('|') {
                k += 1;
                continue;
            }
            break;
        }
        if paren {
            if self.toks[k].t != T::P(')') {
                return Err(self.err(self.toks[k].pos, format!("`{name}` is not a record or a union zsc reads: {PLAIN}")));
            }
            k += 1;
        }
        if matches!(self.toks[k].t, T::P('&' | '[' | '.' | '<' | '|')) || matches!(&self.toks[k].t, T::Ident(e) if e == "extends") {
            return Err(self.err(self.toks[k].pos, format!("`{name}` is not a record or a union zsc reads: {PLAIN}")));
        }
        let text = texts.join(" | ");
        let variant = |tag: &str, p: Pos| -> Result<String, TsError> {
            let mut cs = tag.chars();
            match cs.next() {
                Some(c) if (c.is_alphabetic() || c == '_') && tag.chars().all(|c| c.is_alphanumeric() || c == '_') => Ok(c.to_uppercase().chain(cs).collect()),
                _ => Err(self.err(p, format!("the tag \"{tag}\" of `{name}` is not a name: zsc names the variant after it, capitalized (\"circle\" is `Circle`)"))),
            }
        };
        let mut seen = HashSet::new();
        let mut check = |v: &str, p: Pos| -> Result<(), TsError> {
            if seen.insert(v.to_string()) { Ok(()) } else { Err(self.err(p, format!("two members of `{name}` are the variant `{v}`: their tags must differ"))) }
        };
        match (lits.is_empty(), objs.is_empty()) {
            (false, true) => {
                let mut vs = vec![];
                for (l, p) in &lits {
                    let v = variant(l, *p)?;
                    check(&v, *p)?;
                    vs.push((v, vec![]));
                }
                let repr = TsEnum { key: None, tags: lits.into_iter().map(|l| l.0).collect(), fields: vec![vec![]; vs.len()] };
                Ok(Read::Enum(vs, repr, text, vec![]))
            }
            (true, false) => {
                // (the tag: the first field of a string literal type that every member has)
                let key = objs[0].0.iter().find(|m| matches!(m.ty, Fty::Lit(..)) && objs.iter().all(|(ms, _)| ms.iter().any(|x| x.name == m.name && matches!(x.ty, Fty::Lit(..)))));
                let Some(key) = key.map(|m| m.name.clone()) else {
                    return Err(self.err(objs[0].1, format!("the members of `{name}` have no common tag: zsc reads a union of objects that all have a field of a string literal type (`kind: \"circle\"`)")));
                };
                let (mut vs, mut tags, mut fields, mut nulls) = (vec![], vec![], vec![], vec![]);
                for (ms, p) in objs {
                    let Some(Fty::Lit(tag, tp)) = ms.iter().find(|m| m.name == key).map(|m| m.ty.clone()) else { unreachable!() };
                    let v = variant(&tag, tp)?;
                    check(&v, p)?;
                    let mut tys = vec![];
                    let mut names = vec![];
                    for m in ms.into_iter().filter(|m| m.name != key) {
                        match m.ty {
                            Fty::Ty(t) => tys.push(t),
                            Fty::Lit(_, lp) => return Err(self.err(lp, format!("`{}` in a member of `{name}` is a second string literal field: zsc reads one tag", m.name))),
                        }
                        if m.null {
                            nulls.push((v.clone(), m.name.clone()));
                        }
                        names.push(m.name);
                    }
                    vs.push((v, tys));
                    tags.push(tag);
                    fields.push(names);
                }
                Ok(Read::Enum(vs, TsEnum { key: Some(key), tags, fields }, text, nulls))
            }
            _ => Err(self.err(self.toks[body].pos, format!("`{name}` mixes string literals and objects: zsc reads a union of either"))),
        }
    }

    /// A field's type from token `k`: the type and the token after it
    fn ty(&self, k: usize, uses: &mut Vec<(String, Pos)>, rec: &str, f: &str) -> Result<(TyS, usize), TsError> {
        self.ty_at(k, uses, rec, f, 0)
    }

    fn ty_at(&self, mut k: usize, uses: &mut Vec<(String, Pos)>, rec: &str, f: &str, depth: usize) -> Result<(TyS, usize), TsError> {
        if depth > MAX_NEST {
            return Err(self.err(self.toks[k].pos, format!("the type of `{rec}.{f}` is nested too deeply")));
        }
        let bad = |t: &Tok| self.err(t.pos, format!("the type of `{rec}.{f}` is not one zsc reads: {PLAIN} ({TYPES})"));
        let t = &self.toks[k];
        let readonly = matches!(&t.t, T::Ident(r) if r == "readonly");
        if readonly {
            k += 1;
        }
        let t = &self.toks[k];
        let pos = t.pos;
        let mut ty = match &t.t {
            T::Ident(n) => {
                k += 1;
                match n.as_str() {
                    "string" => TyS::Name("String".into(), vec![], pos),
                    "number" => TyS::Name("f64".into(), vec![], pos),
                    "boolean" => TyS::Name("bool".into(), vec![], pos),
                    "bigint" => TyS::Name("i64".into(), vec![], pos),
                    "Array" | "ReadonlyArray" => {
                        if self.toks[k].t != T::P('<') {
                            return Err(bad(&self.toks[k]));
                        }
                        let (e, next) = self.ty_at(k + 1, uses, rec, f, depth + 1)?;
                        if self.toks[next].t != T::P('>') {
                            return Err(bad(&self.toks[next]));
                        }
                        k = next + 1;
                        TyS::Name("Array".into(), vec![e], pos)
                    }
                    _ if self.has_type(n) && self.toks[k].t != T::P('<') => {
                        uses.push((n.clone(), pos));
                        TyS::Name(n.clone(), vec![], pos)
                    }
                    _ if self.toks[k].t == T::P('<') || matches!(self.toks[k].t, T::P('.')) => return Err(bad(t)),
                    _ => return Err(self.err(pos, format!("`{n}` (the type of `{rec}.{f}`) is not declared in this file, or imported by this name from another TS file"))),
                }
            }
            T::P('(') => {
                let (inner, next) = self.ty_at(k + 1, uses, rec, f, depth + 1)?;
                if self.toks[next].t != T::P(')') {
                    return Err(bad(&self.toks[next]));
                }
                k = next + 1;
                inner
            }
            _ => return Err(bad(t)),
        };
        let mut arrays = 0;
        while self.toks[k].t == T::P('[') && self.toks[k + 1].t == T::P(']') {
            ty = TyS::Name("Array".into(), vec![ty], pos);
            arrays += 1;
            k += 2;
            if arrays > MAX_NEST {
                return Err(self.err(pos, format!("the type of `{rec}.{f}` is nested too deeply")));
            }
        }
        // (`readonly` goes on an array type only)
        if readonly && arrays == 0 {
            return Err(bad(&self.toks[k]));
        }
        // (a `|` after the whole of a field's type: see `field_ty`)
        if matches!(self.toks[k].t, T::P('&' | '[' | '<' | '.')) || depth > 0 && self.toks[k].t == T::P('|') {
            return Err(bad(&self.toks[k]));
        }
        Ok((ty, k))
    }
}

/// The TS files read, each once
struct Files<'a> {
    files: HashMap<PathBuf, TsFile>,
    sources: &'a Sources,
}

impl Files<'_> {
    fn read(&mut self, path: &Path) -> Result<&TsFile, String> {
        if !self.files.contains_key(path) {
            self.files.insert(path.to_path_buf(), TsFile::read(path, self.sources)?);
        }
        Ok(&self.files[path])
    }

    /// The file that the TS file `from` means by `spec`
    fn module(&self, from: &Path, spec: &str) -> Option<PathBuf> {
        if !spec.starts_with("./") && !spec.starts_with("../") {
            return None;
        }
        let at = from.parent().unwrap_or(Path::new("."));
        // (as TS resolves it: `./a.js` is the JS of `./a.ts`; an extension may be left out)
        let stem = spec.strip_suffix(".js").unwrap_or(spec);
        let ends = [".ts", ".tsx", ".d.ts", "/index.ts", "/index.d.ts"];
        let named = [".ts", ".tsx", ".mts", ".cts"].iter().any(|e| spec.ends_with(e)).then(|| spec.to_string());
        named.into_iter().chain(ends.iter().map(|e| format!("{stem}{e}"))).map(|f| at.join(f)).find(|p| self.sources.read(p).is_ok())
    }
}

impl Files<'_> {
    /// Can the type `name` of the module `spec` that `from` imports be read, with all it uses
    fn readable(&mut self, from: &Path, spec: &str, name: &str) -> bool {
        let mut todo = vec![(from.to_path_buf(), spec.to_string(), name.to_string())];
        let mut seen = HashSet::new();
        while let Some((from, spec, name)) = todo.pop() {
            let Some(there) = self.module(&from, &spec) else { return false };
            let Ok(f) = self.read(&there) else { return false };
            if !f.decls.get(&name).is_some_and(|d| d.exported) {
                return false;
            }
            let mut here = vec![name];
            while let Some(n) = here.pop() {
                if !seen.insert((there.clone(), n.clone())) {
                    continue;
                }
                let Ok((_, uses)) = f.decl(&n) else { return false };
                for (u, _) in uses {
                    match f.decls.contains_key(&u) {
                        true => here.push(u),
                        false => todo.push((there.clone(), f.imports[&u].0.clone(), u)),
                    }
                }
            }
        }
        true
    }
}

/// A type to read: the file, the name, where it is asked for, and whether the zsc file names it
struct Ask {
    file: PathBuf,
    name: String,
    pos: Pos,
    named: bool,
}

/// Replaces each import from a TS file with the types it names (and those they use) and the functions, as `extern
/// fn`s. `base`: the zsc file's directory (an import's path is relative to it). An import with an error brings what it
/// can.
pub fn expand(items: Vec<Item>, base: &Path, sources: &Sources) -> Expanded {
    let mut out = vec![];
    let mut errs: Vec<TsError> = vec![];
    let mut failed = vec![];
    let mut files = Files { files: HashMap::new(), sources };
    // (a type read once even when two imports, or two records, need it)
    let mut done: HashSet<(PathBuf, String)> = HashSet::new();
    // (and a TS type already here, brought in with a function of another zustscript module: that file's type, once)
    for it in &items {
        if let Item::Record { name, from: Some(f), .. } | Item::Enum { name, from: Some(f), .. } = it {
            if f.zsc.is_none() {
                done.insert((f.path.clone(), name.clone()));
            }
        }
    }
    for it in items {
        let Item::ImportType { names, from, values, pos } = it else {
            out.push(it);
            continue;
        };
        failed.push((pos, errs.len()));
        let path = base.join(&from);
        if !from.starts_with("./") && !from.starts_with("../") {
            errs.push(TsError { file: None, pos, msg: format!("`{from}`: zsc reads TS files by a relative path for now (`./model.ts`), not packages") });
            continue;
        }
        let f = match files.read(&path) {
            Ok(f) => f,
            Err(msg) => {
                errs.push(TsError { file: None, pos, msg });
                continue;
            }
        };
        let mut todo: Vec<Ask> = vec![];
        for (n, npos) in names {
            let Some(d) = f.fns.get(&n).filter(|_| !f.decls.contains_key(&n)) else {
                todo.push(Ask { file: path.clone(), name: n, pos: npos, named: true });
                continue;
            };
            if !values {
                errs.push(TsError { file: None, pos: npos, msg: format!("`{n}` is a function: `import {{ {n} }} from \"{from}\";` (`import type` brings types only)") });
            } else if !d.exported {
                errs.push(TsError { file: None, pos: npos, msg: format!("`{from}` does not export `{n}` (TS could not import it either)") });
            } else {
                match f.function(&n) {
                    Ok(s) => {
                        todo.extend(s.uses.into_iter().map(|(name, pos)| Ask { file: path.clone(), name, pos, named: false }));
                        out.push(Item::Extern { name: n.clone(), module: Some(js_name(&from)), generics: s.generics, args: s.args, ret: s.ret, js: n, pos: npos, zsc: None });
                    }
                    Err(e) => errs.push(e),
                }
            }
        }
        let mut recs = vec![];
        while let Some(Ask { file, name: n, pos: p, named }) = todo.pop() {
            let f = &files.files[&file];
            let Some(d) = f.decls.get(&n) else {
                if named {
                    errs.push(TsError { file: None, pos: p, msg: format!("`{from}` declares no type or function `{n}` (an `interface`, a `type`, a `function` or a `const` that is one)") });
                    continue;
                }
                // (`has_type` said so: another file's)
                let (spec, _) = f.imports[&n].clone();
                let Some(there) = files.module(&file, &spec) else {
                    errs.push(f.err(p, format!("`{n}` is imported from \"{spec}\": zsc reads types from TS files with a relative path, and this is not one that it finds")));
                    continue;
                };
                let known = match files.read(&there) {
                    Ok(t) => t.decls.get(&n).is_some_and(|d| d.exported),
                    Err(_) => false,
                };
                if known {
                    todo.push(Ask { file: there, name: n, pos: p, named: false });
                } else {
                    errs.push(files.files[&file].err(p, format!("\"{spec}\" does not declare and export the type `{n}` itself (zsc does not follow a re-export)")));
                }
                continue;
            };
            if named && !d.exported {
                errs.push(TsError { file: None, pos: p, msg: format!("`{from}` does not export `{n}` (TS could not import it either)") });
                continue;
            }
            let abs = sources.key(&file);
            if !done.insert((abs.clone(), n.clone())) {
                continue;
            }
            let exported = d.exported;
            // (a type read because another uses it is placed at the import, for errors in the zsc file)
            let at = if named { p } else { pos };
            let more = |uses: Vec<(String, Pos)>| uses.into_iter().map(|(name, pos)| Ask { file: file.clone(), name, pos, named: false }).collect::<Vec<_>>();
            match f.decl(&n) {
                Ok((Read::Record(fields, optional, members, nulls), uses)) => {
                    todo.extend(more(uses));
                    recs.push(Item::Record { name: n, params: vec![], fields, optional, pos: at, from: Some(TsFrom { path: abs, exported, members, nulls, text: String::new(), repr: None, zsc: None }) });
                }
                Ok((Read::Enum(variants, repr, text, nulls), uses)) => {
                    todo.extend(more(uses));
                    let variants = variants.into_iter().map(|(v, ts)| (v, ts, None)).collect();
                    recs.push(Item::Enum { name: n, params: vec![], variants, pos: at, from: Some(TsFrom { path: abs, exported, members: vec![], nulls, text, repr: Some(repr), zsc: None }), shape: None });
                }
                Err(e) => errs.push(e),
            }
        }
        out.extend(recs);
    }
    Expanded::new(out, errs, failed)
}

/// The types and functions a TS file declares that can be read, with all the types they use
pub fn declared(path: &Path, sources: &Sources) -> Vec<String> {
    let Ok(f) = TsFile::read(path, sources) else { return vec![] };
    let mut good: HashMap<&String, Vec<String>> = f.decls.keys().filter_map(|n| Some((n, f.decl(n).ok()?.1.into_iter().map(|u| u.0).collect()))).collect();
    let fns = f.fns.keys().filter(|n| !f.decls.contains_key(*n));
    good.extend(fns.filter_map(|n| Some((n, f.function(n).ok()?.uses.into_iter().map(|u| u.0).collect::<Vec<_>>()))));
    // (a type of another file: read with it)
    let mut files = Files { files: HashMap::new(), sources };
    let used: HashSet<&String> = good.values().flatten().filter(|u| !f.decls.contains_key(*u)).collect();
    let foreign: HashSet<String> = used.into_iter().filter(|u| files.readable(path, &f.imports[*u].0, u)).cloned().collect();
    loop {
        let bad: Vec<&String> = good.iter().filter(|(_, uses)| uses.iter().any(|u| !good.contains_key(u) && !foreign.contains(u))).map(|(n, _)| *n).collect();
        if bad.is_empty() {
            return good.into_keys().cloned().collect();
        }
        bad.iter().for_each(|n| drop(good.remove(n)));
    }
}

/// A TS file's text, and where it declares the type or function `name`
pub fn declared_at(path: &Path, name: &str, sources: &Sources) -> Option<(String, Pos)> {
    let f = TsFile::read(path, sources).ok()?;
    let pos = f.decls.get(name).map(|d| d.pos).or(f.fns.get(name).map(|d| d.pos))?;
    Some((f.src, pos))
}

/// The module specifier of TS file `ts` from directory `dir` (where the `.d.ts` is written), as TS resolves it from
/// a `.d.ts` next to ES modules: `./model.ts` → `./model.js`
pub fn specifier(dir: &Path, ts: &Path) -> String {
    // (a type from another zustscript module: its specifier as the import wrote it, `./lib.js`)
    if let Some(s) = ts.to_str().filter(|s| s.starts_with("./") || s.starts_with("../")) {
        return s.to_string();
    }
    let dir = std::fs::canonicalize(dir).unwrap_or(dir.to_path_buf());
    let a: Vec<_> = dir.components().collect();
    let b: Vec<_> = ts.components().collect();
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut parts: Vec<String> = vec!["..".into(); a.len() - common];
    parts.extend(b[common..].iter().map(|c| c.as_os_str().to_string_lossy().to_string()));
    let s = js_name(&parts.join("/"));
    if s.starts_with("..") { s } else { format!("./{s}") }
}

/// The JS that is made of a TS file: `./model.ts` → `./model.js`
fn js_name(ts: &str) -> String {
    let ends = [(".d.ts", ".js"), (".d.mts", ".mjs"), (".d.cts", ".cjs"), (".tsx", ".js"), (".mts", ".mjs"), (".cts", ".cjs"), (".ts", ".js")];
    ends.iter().find_map(|(from, to)| ts.strip_suffix(from).map(|stem| format!("{stem}{to}"))).unwrap_or(ts.to_string())
}
