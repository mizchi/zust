//! Lexer and parser. The lexer runs on demand (one token of lookahead), so the parser can switch to reading JSX
//! text or a raw Rust body (`wasm fn`) at any point: it rewinds to the start of the peeked token and reads characters.

use crate::ast::*;
use crate::variants::Shape;
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq)]
pub enum T {
    Ident(String),
    Int(u64),
    Float(String),
    Str(String),
    P(&'static str),
    Eof,
}

#[derive(Clone, Debug)]
pub struct Tok {
    pub t: T,
    pub pos: Pos,
    /// offset of the token's first char
    pub start: usize,
}

pub struct Parser {
    src: Vec<char>,
    i: usize,
    line: u32,
    col: u32,
    peeked: Option<Tok>,
    next_id: Id,
    pub names: Names,
    #[cfg(test)]
    idents: Vec<(Pos, String)>,
    /// the parameters of the last [`Parser::generics_bounds`]
    params: Vec<Pos>,
    /// in an `impl Point<T> { .. }`: the type `Self` names (and its name, for `Self { .. }` / `Self::f()`)
    self_ty: Option<(String, TyS)>,
    /// the parser's own recursion, at most [`MAX_NEST`]
    depth: u32,
    /// the height of each expression's tree, by id (a chain, `a + b + c`, is a tall tree without recursion here)
    heights: Vec<u32>,
    /// a limit was passed here: every token from there on is this error (so a speculative parse cannot swallow it)
    too_deep: Option<Pos>,
    /// inside text only its own end closes (a block comment, a Rust body): when that is missing, what follows cannot be
    /// told from it
    in_raw: bool,
    /// in the body of the function being read: its name and signature were read
    in_body: bool,
    /// the next `{` is the start of a JSX attribute's value, and of a record
    attr_record: bool,
    /// the text ends in the middle of a declaration, at the place an editor asks about: everything open there ends
    /// with it (its brackets close, and an expression or a name that is missing is [`HOLE`])
    ends_open: bool,
    /// in a function's type as it was written before, `fn(i32) -> ()`
    in_old_fn: bool,
}

/// The name of what is not written yet. No source can have it
pub const HOLE: &str = "";

/// How deep types, patterns, JSX and expressions nest, and how tall an expression's tree is. Every pass after the parser
/// is recursive, and a stack overflow cannot be caught: it ends the process, an editor's server included.
/// [`crate::analysis::STACK`] holds a tree of this size.
const MAX_NEST: u32 = 512;
const MAX_HEIGHT: u32 = 2000;

/// A top-level declaration's place in the file, as [`Parser::file_recovering`] read it
pub struct Segment {
    pub start: Pos,
    /// where the next one starts
    pub end: Pos,
    /// the names it declares (a broken one: those it may)
    pub names: Vec<String>,
    /// the identifiers in its text (also those in its strings and comments)
    pub idents: HashSet<String>,
    /// it has a syntax error, and gave no item (or what follows it is a piece of it)
    pub broken: bool,
    /// `names` are all it declares, although it is broken: a function whose error is in its body
    pub named: bool,
}

/// The parameters of a closure, and where their names are
type ArrowParams = (Vec<(String, Option<TyS>)>, Vec<Pos>, Vec<(usize, Pat, Pos)>);

const UNION: &str = "a type that is one of several is an `enum` (`enum Shape { Circle(f64), Dot }`; one of some texts: `enum Color { Red, Blue }`)";

pub type PResult<X> = Result<X, (Pos, String)>;

// The sign is a separate token. Convert the magnitude after the grammar supplies its sign.
fn signed_int(magnitude: u64, negative: bool, pos: Pos) -> PResult<i64> {
    let n = i128::from(magnitude);
    let signed = if negative { -n } else { n };
    i64::try_from(signed).map_err(|_| (pos, format!("integer literal out of range: {signed}")))
}

const PUNCTS: &[&str] = &[
    "|>", "...", "..", "::", "->", "=>", "+=", "-=", "*=", "/=", "%=", "==", "!=", "<=", ">=", "&&", "||", "+", "-", "*", "/", "%", "=", "<", ">", "!", "(", ")",
    "{", "}", "[", "]", ",", ";", ":", ".", "|", "&", "#", "@", "?",
];

impl Parser {
    pub fn new(src: &str) -> Parser {
        Parser { src: src.chars().collect(), i: 0, line: 1, col: 0, peeked: None, next_id: 0, names: Names::default(), #[cfg(test)] idents: vec![], params: vec![], self_ty: None, depth: 0, heights: vec![], too_deep: None, in_raw: false, in_body: false, attr_record: false, in_old_fn: false, ends_open: false }
    }

    /// The items of `src`, then those of `rest` (from the start of a line on). The last declaration of `src` may stop
    /// anywhere: what it has is read as if all that is open there ended
    pub fn file_cut(&mut self, rest: &str) -> Vec<Item> {
        self.ends_open = true;
        let mut items = self.file_recovering().0;
        self.ends_open = false;
        self.peeked = None;
        self.src.push('\n');
        self.src.extend(rest.chars());
        items.extend(self.file_recovering().0);
        items
    }

    /// Everything open ends here (see `ends_open`)
    fn ended(&mut self) -> PResult<bool> {
        Ok(self.ends_open && self.peek()?.t == T::Eof)
    }

    /// Where the first declaration that starts on a line after `from` does (an offset in characters)
    pub fn next_item(&mut self, from: usize) -> Option<usize> {
        (from + 1..self.src.len()).find(|&k| {
            self.i = k;
            self.src[k - 1] == '\n' && self.starts_item()
        })
    }

    fn here(&self) -> Pos {
        Pos { line: self.line, col: self.col }
    }

    /// After a `\\` in a string: the character it stands for (`\\n`, `\\u{1F600}`, a quote, ...)
    fn escape(&mut self) -> PResult<char> {
        let pos = self.here();
        Ok(match self.bump() {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            '0' => '\0',
            'u' => {
                if self.i >= self.src.len() || self.bump() != '{' {
                    return Err((pos, "expected `\\u{..}` with hex digits".into()));
                }
                let mut hex = String::new();
                while self.i < self.src.len() && self.src[self.i] != '}' && hex.len() <= 6 {
                    hex.push(self.bump());
                }
                if self.i >= self.src.len() || hex.is_empty() || hex.len() > 6 {
                    return Err((pos, "expected `\\u{..}` with 1 to 6 hex digits".into()));
                }
                self.bump();
                match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    Some(c) => c,
                    None => return Err((pos, format!("`\\u{{{hex}}}` is not a Unicode scalar value"))),
                }
            }
            o @ ('\\' | '"' | '\'' | '`' | '$' | '{' | '}') => o,
            o => return Err((pos, format!("unknown escape `\\{o}`"))),
        })
    }

    fn bump(&mut self) -> char {
        let c = self.src[self.i];
        self.i += 1;
        if c == '\n' {
            self.line += 1;
            self.col = 0;
        } else {
            self.col += 1;
        }
        c
    }

    fn at(&self, k: usize) -> char {
        *self.src.get(self.i + k).unwrap_or(&'\0')
    }

    fn skip_ws(&mut self) -> PResult<()> {
        loop {
            if self.i >= self.src.len() {
                return Ok(());
            }
            let c = self.at(0);
            if c.is_whitespace() {
                self.bump();
            } else if c == '/' && self.at(1) == '/' {
                while self.i < self.src.len() && self.at(0) != '\n' {
                    self.bump();
                }
            } else if c == '/' && self.at(1) == '*' {
                let start = self.here();
                let was_raw = std::mem::replace(&mut self.in_raw, true);
                self.bump();
                self.bump();
                let mut depth = 1;
                while depth > 0 {
                    if self.i >= self.src.len() {
                        return Err((start, "unterminated block comment".into()));
                    }
                    match self.bump() {
                        '/' if self.at(0) == '*' => { self.bump(); depth += 1; }
                        '*' if self.at(0) == '/' => { self.bump(); depth -= 1; }
                        _ => {}
                    }
                }
                self.in_raw = was_raw;
            } else {
                return Ok(());
            }
        }
    }

    fn lex(&mut self, allow_float: bool) -> PResult<Tok> {
        self.skip_ws()?;
        let pos = self.here();
        let start = self.i;
        if self.i >= self.src.len() {
            return Ok(Tok { t: T::Eof, pos, start });
        }
        let c = self.at(0);
        let t = if c.is_alphabetic() || c == '_' {
            let mut s = String::new();
            while self.at(0).is_alphanumeric() || self.at(0) == '_' {
                s.push(self.bump());
            }
            T::Ident(s)
        } else if c.is_ascii_digit() {
            let mut s = String::new();
            let mut float = false;
            while self.at(0).is_ascii_digit() || self.at(0) == '_' || (allow_float && self.at(0) == '.' && self.at(1).is_ascii_digit() && !float) {
                if self.at(0) == '.' {
                    float = true;
                }
                let ch = self.bump();
                if ch != '_' {
                    s.push(ch);
                }
            }
            // (an exponent: `1.0e10`, `2e-3`)
            if allow_float && (self.at(0) == 'e' || self.at(0) == 'E')
                && (self.at(1).is_ascii_digit() || ((self.at(1) == '-' || self.at(1) == '+') && self.at(2).is_ascii_digit()))
            {
                float = true;
                s.push(self.bump());
                if !self.at(0).is_ascii_digit() {
                    s.push(self.bump());
                }
                while self.at(0).is_ascii_digit() {
                    s.push(self.bump());
                }
            }
            if float {
                T::Float(s)
            } else {
                T::Int(s.parse().map_err(|_| (pos, format!("integer literal out of range: {s}")))?)
            }
        } else if c == '`' {
            // (a template: `primary` reads its text and holes from here)
            self.bump();
            T::P("`")
        } else if c == '"' {
            self.bump();
            let mut s = String::new();
            loop {
                if self.i >= self.src.len() {
                    return Err((pos, "unterminated string".into()));
                }
                match self.bump() {
                    '"' => break,
                    '\\' => {
                        if self.i >= self.src.len() {
                            return Err((pos, "unterminated string".into()));
                        }
                        let c = self.escape()?;
                        s.push(c)
                    }
                    o => s.push(o),
                }
            }
            T::Str(s)
        } else {
            let mut found = None;
            for p in PUNCTS {
                if p.chars().enumerate().all(|(k, pc)| self.at(k) == pc) {
                    found = Some(*p);
                    break;
                }
            }
            let Some(p) = found else { return Err((pos, format!("unexpected character `{c}`"))) };
            for _ in 0..p.len() {
                self.bump();
            }
            T::P(p)
        };
        Ok(Tok { t, pos, start })
    }

    fn peek(&mut self) -> PResult<&Tok> {
        if let Some(pos) = self.too_deep {
            return Err((pos, "this is nested too deeply: split it up".into()));
        }
        if self.peeked.is_none() {
            self.peeked = Some(self.lex(true)?);
        }
        Ok(self.peeked.as_ref().unwrap())
    }

    fn next(&mut self) -> PResult<Tok> {
        self.peek()?;
        let t = self.peeked.take().unwrap();
        #[cfg(test)]
        if let T::Ident(w) = &t.t {
            self.idents.push((t.pos, w.clone()));
        }
        Ok(t)
    }

    /// Drops the peeked token and rewinds to its start (to read characters from there)
    fn unpeek(&mut self) {
        if let Some(t) = self.peeked.take() {
            self.i = t.start;
            self.line = t.pos.line;
            self.col = t.pos.col;
        }
    }

    fn is(&mut self, p: &str) -> PResult<bool> {
        if matches!(p, ")" | "]" | "}" | ">") && self.ended()? {
            return Ok(true);
        }
        Ok(matches!(&self.peek()?.t, T::P(q) if *q == p))
    }

    fn is_kw(&mut self, k: &str) -> PResult<bool> {
        Ok(matches!(&self.peek()?.t, T::Ident(q) if q == k))
    }

    fn eat(&mut self, p: &str) -> PResult<bool> {
        if self.is(p)? {
            self.next()?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn expect(&mut self, p: &str) -> PResult<Pos> {
        let ended = self.ended()?;
        let t = self.next()?;
        match &t.t {
            T::P(q) if *q == p => Ok(t.pos),
            _ if ended => Ok(t.pos),
            o => Err((t.pos, format!("expected `{p}`, found {}", show(o)))),
        }
    }

    fn ident(&mut self) -> PResult<(String, Pos)> {
        let t = self.next()?;
        match t.t {
            T::Ident(s) => Ok((s, t.pos)),
            T::Eof if self.ends_open => Ok((HOLE.into(), t.pos)),
            o => Err((t.pos, format!("expected a name, found {}", show(&o)))),
        }
    }

    /// Every identifier read (tests)
    #[cfg(test)]
    pub fn identifiers(mut self) -> Vec<(Pos, String)> {
        self.file().unwrap();
        self.idents
    }

    fn fresh_id(&mut self) -> Id {
        self.next_id += 1;
        self.next_id
    }

    fn mk(&mut self, pos: Pos, kind: EK) -> Expr {
        let e = Expr { id: self.fresh_id(), pos, kind };
        let h = 1 + crate::check::subexprs(&e).iter().map(|x| self.heights[x.id as usize]).max().unwrap_or(0);
        // (an id is given again after a speculative parse)
        self.heights.resize(e.id as usize + 1, 0);
        self.heights[e.id as usize] = h;
        if h > MAX_HEIGHT && self.too_deep.is_none() {
            self.too_deep = Some(pos);
        }
        e
    }

    /// Runs a recursive part of the grammar one level deeper
    fn nested<X>(&mut self, f: impl FnOnce(&mut Self) -> PResult<X>) -> PResult<X> {
        if self.depth >= MAX_NEST && self.too_deep.is_none() {
            self.too_deep = Some(self.peek()?.pos);
        }
        self.peek()?;
        self.depth += 1;
        let r = f(self);
        self.depth -= 1;
        r
    }

    // ------------------------------------------------------------ items

    pub fn file(&mut self) -> PResult<Vec<Item>> {
        let mut items = vec![];
        while self.peek()?.t != T::Eof {
            items.extend(self.top()?);
        }
        Ok(items)
    }

    /// One top-level declaration (an `impl` gives an item per function)
    fn top(&mut self) -> PResult<Vec<Item>> {
        if self.is_kw("impl")? { self.impl_block() } else { Ok(vec![self.item()?]) }
    }

    /// The whole file, past its syntax errors: a declaration that has one is left out (its segment is `broken`), and
    /// reading goes on at the next line that starts as a declaration does, in the first column. The items of a file
    /// without errors are those of [`Parser::file`].
    pub fn file_recovering(&mut self) -> (Vec<Item>, Vec<Segment>, Vec<(Pos, String)>) {
        let (mut items, mut segs, mut errs) = (vec![], vec![], vec![]);
        // (where the last error was found: a declaration that starts before it may be text of the one in error, whose
        // `}` is missing, so its own errors are not reported)
        let mut seen = Pos::default();
        loop {
            // (a comment before a declaration is not part of it, but one that does not end is an error)
            let (mut start, mut at) = (self.i, self.here());
            let named;
            let r = match self.peek() {
                Ok(t) if t.t == T::Eof => return (items, segs, errs),
                Ok(t) => {
                    (start, at) = (t.start, t.pos);
                    self.top()
                }
                Err(e) => Err(e),
            };
            let (names, broken) = match r {
                Ok(its) => {
                    named = true;
                    let names = its.iter().flat_map(declared).collect();
                    items.extend(its);
                    self.unpeek();
                    (names, false)
                }
                Err((pos, m)) => {
                    named = std::mem::take(&mut self.in_body);
                    // (a piece that starts nothing, after a stray `}` say, was the end of the declaration before it)
                    (self.i, self.peeked) = (start, None);
                    if let Some(s) = segs.last_mut().filter(|_| at.col != 0 || !self.starts_item()) {
                        let s: &mut Segment = s;
                        s.broken = true;
                    }
                    if (at.line, at.col) >= (seen.line, seen.col) {
                        errs.push((pos, m));
                    }
                    if (pos.line, pos.col) > (seen.line, seen.col) {
                        seen = pos;
                    }
                    self.resync(start, at);
                    (may_declare(&self.src[start..self.i]), true)
                }
            };
            segs.push(Segment { start: at, end: self.here(), names, idents: words(&self.src[start..self.i]).into_iter().collect(), broken, named });
        }
    }

    /// Moves to the first line after `start` that begins a declaration (not in a comment), or to the end of the file
    fn resync(&mut self, start: usize, at: Pos) {
        self.peeked = None;
        self.depth = 0;
        self.too_deep = None;
        self.self_ty = None;
        (self.i, self.line, self.col) = (start, at.line, at.col);
        if std::mem::take(&mut self.in_raw) {
            while self.i < self.src.len() {
                self.bump();
            }
            return;
        }
        while self.i < self.src.len() {
            if self.col == 0 && self.i > start && self.starts_item() {
                return;
            }
            if self.at(0) == '/' && self.at(1) == '*' {
                if self.skip_ws().is_err() {
                    self.in_raw = false;
                }
            } else if self.at(0) == '/' && self.at(1) == '/' {
                // (a `/*` in it opens nothing)
                while self.i < self.src.len() && self.at(0) != '\n' {
                    self.bump();
                }
            } else {
                self.bump();
            }
        }
    }

    fn starts_item(&self) -> bool {
        if self.at(0) == '@' {
            return true;
        }
        let w: String = self.src[self.i..].iter().take(8).take_while(|c| c.is_alphanumeric() || **c == '_').collect();
        matches!(w.as_str(), "export" | "pub" | "fn" | "type" | "enum" | "extern" | "import" | "impl" | "async" | "wasm")
    }

    /// `impl<T> Stack<T> { fn push(self, x: T) -> Stack<T> { .. } fn new() -> Self { .. } }`: each function is the
    /// top-level `Stack$push` (with the impl's generic parameters first); one whose first parameter is `self` is
    /// called as a method, `s.push(x)`, the others as `Stack::new()`
    fn impl_block(&mut self) -> PResult<Vec<Item>> {
        let ipos = self.next()?.pos;
        let (generics, bounds) = self.generics_bounds()?;
        let iparams = std::mem::take(&mut self.params);
        let (name, npos) = self.ident()?;
        let mut args = vec![];
        if self.eat("<")? {
            while !self.eat(">")? {
                args.push(self.ty()?);
                self.eat(",")?;
            }
        }
        if args.is_empty() && !generics.is_empty() {
            args = generics.iter().map(|g| TyS::Name(g.clone(), vec![], npos)).collect();
        }
        self.expect("{")?;
        let saved = self.self_ty.replace((name.clone(), TyS::Name(name.clone(), args, npos)));
        let mut out = vec![];
        while !self.eat("}")? {
            let it = self.item()?;
            match it {
                Item::Fn { name: m, public, pos, .. } if public => {
                    self.self_ty = saved;
                    return Err((pos, format!("`{m}` in an `impl` cannot be exported yet: export a function that calls it")));
                }
                Item::Fn { name: m, public, wasm, simd, only, relaxed, is_async, generics: g, bounds: b, args, ret, body, pos } => {
                    if let Some(n) = self.names.item.get_mut(&pos) {
                        n.params.splice(0..0, iparams.iter().copied());
                    }
                    let mut gs = generics.clone();
                    gs.extend(g);
                    let mut bs = bounds.clone();
                    bs.extend(b);
                    out.push(Item::Fn { name: format!("{name}${m}"), public, wasm, simd, only, relaxed, is_async, generics: gs, bounds: bs, args, ret, body, pos });
                }
                _ => {
                    self.self_ty = saved;
                    return Err((ipos, "an `impl` holds functions only".into()));
                }
            }
        }
        self.self_ty = saved;
        Ok(out)
    }

    fn generics(&mut self) -> PResult<Vec<String>> {
        Ok(self.generics_bounds()?.0)
    }

    /// `<T, N: Num>`
    fn generics_bounds(&mut self) -> PResult<(Vec<String>, Vec<(String, String)>)> {
        let (mut g, mut b) = (vec![], vec![]);
        self.params.clear();
        if self.eat("<")? {
            while !self.eat(">")? {
                let (n, npos) = self.ident()?;
                self.params.push(npos);
                if self.eat(":")? {
                    b.push((n.clone(), self.ident()?.0));
                }
                g.push(n);
                self.eat(",")?;
            }
        }
        Ok((g, b))
    }

    fn item(&mut self) -> PResult<Item> {
        // `@wasm fn ..`: a zustscript function that runs as wasm
        // `@simd fn ..`: an array kernel vectorized with v128
        // `@js fn ..` / `@native fn ..`: runs only there (see target.rs)
        let mut tagged = false;
        let (wasm, simd, only) = if self.eat("@")? {
            let (a, apos) = self.ident()?;
            tagged = a == "tag";
            match a.as_str() {
                "wasm" => (true, false, None),
                "simd" => (false, true, None),
                "js" => (false, false, Some(Only::Js)),
                "native" => (false, false, Some(Only::Native)),
                "tag" => (false, false, None),
                _ => return Err((apos, format!("unknown attribute `@{a}` (there are `@js`, `@native`, `@wasm`, `@simd`, and `@tag(kind)` on an `enum`)"))),
            }
        } else {
            (false, false, None)
        };
        // `@tag(kind)`: the property of the enum's JS values that holds the variant
        let tag = if tagged {
            self.expect("(")?;
            let (k, _) = self.ident()?;
            self.expect(")")?;
            Some(k)
        } else {
            None
        };
        // `@simd(relaxed)`
        let relaxed = if simd && self.eat("(")? {
            let (a, apos) = self.ident()?;
            if a != "relaxed" {
                return Err((apos, format!("unknown option `{a}` of @simd (there is `relaxed`)")));
            }
            self.expect(")")?;
            true
        } else {
            false
        };
        let attr = wasm || simd || only.is_some();
        if attr && self.is("@")? {
            let pos = self.peek()?.pos;
            return Err((pos, "a function has one of `@js`, `@native`, `@wasm` and `@simd`: what both sides use has none".into()));
        }
        let public = if self.is_kw("export")? || self.is_kw("pub")? {
            self.next()?;
            true
        } else {
            false
        };
        let is_async = if self.is_kw("async")? {
            let t = self.next()?;
            if !self.is_kw("fn")? {
                return Err((t.pos, "`async` goes on a `fn` (`async fn load() -> String { .. }`) or a closure (`async () => ..`)".into()));
            }
            true
        } else {
            false
        };
        let (kw, pos) = self.ident()?;
        match kw.as_str() {
            _ if attr && kw != "fn" => Err((pos, "`@js` / `@native` / `@wasm` / `@simd` go on a `fn`".into())),
            _ if tag.is_some() && kw != "enum" => Err((pos, "`@tag(..)` goes on an `enum`".into())),
            "type" => {
                let (name, npos) = self.ident()?;
                let params = self.generics()?;
                let mut at = ItemNames { name: npos, params: std::mem::take(&mut self.params), members: vec![] };
                self.expect("=")?;
                // (`type Id = i32`, `type OnToggle = (id: i32) => ()`: another name)
                if !self.is("{")? {
                    let t = self.peek()?;
                    let (tpos, text) = (t.pos, matches!(t.t, T::Str(_)));
                    if text || self.is("|")? {
                        return Err((tpos, UNION.into()));
                    }
                    let ty = self.ty()?;
                    let end = self.peek()?.pos;
                    if self.is("|")? {
                        return Err((end, UNION.into()));
                    }
                    self.eat(";")?;
                    self.names.item.insert(pos, at);
                    return Ok(Item::Alias { name, params, ty, pos, from: None });
                }
                self.expect("{")?;
                let mut fields = vec![];
                let mut optional = vec![];
                while !self.eat("}")? {
                    let (f, fpos) = self.ident()?;
                    at.members.push(fpos);
                    // (`note?: T`: an `Option<T>`)
                    let q = self.eat("?")?;
                    self.expect(":")?;
                    let mut t = self.ty()?;
                    if q {
                        optional.push(f.clone());
                        t = TyS::Name("Option".into(), vec![t], fpos);
                    }
                    fields.push((f, t));
                    self.eat(",")?;
                }
                if self.is("|")? {
                    return Err((self.peek()?.pos, UNION.into()));
                }
                self.eat(";")?;
                self.names.item.insert(pos, at);
                Ok(Item::Record { name, params, fields, optional, pos, from: None })
            }
            "enum" => {
                let (name, npos) = self.ident()?;
                let params = self.generics()?;
                let mut at = ItemNames { name: npos, params: std::mem::take(&mut self.params), members: vec![] };
                self.expect("{")?;
                let mut variants = vec![];
                let (mut tags, mut fields, mut named, mut own_tags) = (vec![], vec![], vec![], false);
                while !self.eat("}")? {
                    let (v, vpos) = self.ident()?;
                    at.members.push(vpos);
                    let mut tys = vec![];
                    let mut fs: Vec<String> = vec![];
                    // `Circle { r: f64 }`
                    let braces = self.eat("{")?;
                    if braces {
                        while !self.eat("}")? {
                            let (f, fpos) = self.ident()?;
                            if fs.contains(&f) {
                                return Err((fpos, format!("the field `{f}` is declared twice")));
                            }
                            if f == tag.as_deref().unwrap_or("TAG") {
                                return Err((fpos, format!("`{f}` is the property that holds the variant in JS: name the field otherwise, or choose another with `@tag(name)`")));
                            }
                            self.expect(":")?;
                            tys.push(self.ty()?);
                            fs.push(f);
                            if !self.eat(",")? {
                                self.expect("}")?;
                                break;
                            }
                        }
                        if fs.is_empty() {
                            return Err((vpos, format!("`{v} {{}}` has no fields: write `{v}`")));
                        }
                    }
                    if !braces && self.eat("(")? {
                        while !self.eat(")")? {
                            tys.push(self.ty()?);
                            self.eat(",")?;
                        }
                    }
                    let ret = if self.arrow()? { Some(self.ty()?) } else { None };
                    // `= "circle"`: the variant's tag in JS
                    let js = if self.eat("=")? {
                        own_tags = true;
                        match self.next()? {
                            Tok { t: T::Str(s), .. } => s,
                            t => return Err((t.pos, format!("expected the variant's tag in JS, a string (`{v} = \"{}\"`)", v.to_lowercase()))),
                        }
                    } else {
                        v.clone()
                    };
                    if tags.contains(&js) {
                        return Err((vpos, format!("two variants of `{name}` have the tag {js:?} in JS")));
                    }
                    if ret.is_some() && (braces || own_tags || tag.is_some()) {
                        return Err((vpos, "an effect's operations have no named fields and no tag of their own".into()));
                    }
                    if !braces {
                        fs = (0..tys.len()).map(|k| format!("_{k}")).collect();
                        if let Some(f) = fs.iter().find(|f| tag.as_ref() == Some(*f)) {
                            return Err((vpos, format!("`{f}` holds a field of `{v}` in JS: choose another tag")));
                        }
                    }
                    tags.push(js);
                    fields.push(fs);
                    named.push(braces);
                    variants.push((v, tys, ret));
                    self.eat(",")?;
                }
                self.names.item.insert(pos, at);
                // (without data and without `@tag`, the value is the tag itself)
                let strings = tag.is_none() && fields.iter().all(|f| f.is_empty());
                let shape = (tag.is_some() || own_tags || named.contains(&true)).then(|| Shape { js: TsEnum { key: if strings { None } else { Some(tag.unwrap_or_else(|| "TAG".into())) }, tags, fields }, named });
                Ok(Item::Enum { name, params, variants, pos, from: None, shape })
            }
            "fn" => {
                let (name, npos) = self.ident()?;
                let (generics, bounds) = self.generics_bounds()?;
                let mut at = ItemNames { name: npos, params: std::mem::take(&mut self.params), members: vec![] };
                self.expect("(")?;
                let start = self.peek()?.start;
                let mut args: Vec<(String, TyS)> = vec![];
                let mut pats = vec![];
                while !self.eat(")")? {
                    let ppos = self.peek()?.pos;
                    if let Some(p) = self.param_pat()? {
                        // (the parameter's own name is not in the text)
                        at.members.push(Pos::default());
                        pats.push((args.len(), p, ppos));
                        self.expect(":")?;
                        args.push((String::new(), self.ty()?));
                        self.eat(",")?;
                        continue;
                    }
                    let (a, apos) = self.ident()?;
                    at.members.push(apos);
                    // (`self`: the impl's type, first)
                    if a == "self" && args.is_empty() && !self.is(":")? {
                        let Some((_, t)) = self.self_ty.clone() else {
                            return Err((apos, "`self` is a parameter of a function in an `impl`".into()));
                        };
                        args.push((a, t));
                        self.eat(",")?;
                        continue;
                    }
                    self.expect(":")?;
                    args.push((a, self.ty()?));
                    self.eat(",")?;
                }
                let ret = if self.arrow()? { Some(self.ty()?) } else { None };
                self.names.item.insert(pos, at);
                self.in_body = true;
                let mut body = self.block()?;
                self.in_body = false;
                if !pats.is_empty() {
                    let component = args.len() == 1 && matches!(&ret, Some(TyS::Name(n, _, _)) if n == "Jsx");
                    let names = self.pattern_params(args.iter().map(|a| a.0.clone()).collect(), pats, start, component, &mut body)?;
                    args.iter_mut().zip(names).for_each(|(a, n)| a.0 = n);
                }
                Ok(Item::Fn { name, public, wasm, simd, only, relaxed, is_async, generics, bounds, args, ret, body, pos })
            }
            // `import type { User, Post } from "./model.ts";` / `import { greet, Shape } from "./lib.zsc";`
            "import" => {
                let values = self.is("{")?;
                if !values {
                    let (t, tpos) = self.ident()?;
                    if t != "type" {
                        return Err((tpos, "expected `import { .. } from \"./lib.zsc\";` or `import type { .. } from \"./model.ts\";`".into()));
                    }
                }
                self.expect("{")?;
                let mut names = vec![];
                while !self.eat("}")? {
                    names.push(self.ident()?);
                    self.eat(",")?;
                }
                let (f, fpos) = self.ident()?;
                if f != "from" {
                    return Err((fpos, "expected `from \"./file.ts\"`".into()));
                }
                let from = match self.next()? {
                    Tok { t: T::Str(s), .. } => s,
                    t => return Err((t.pos, "expected the file's path as a string".into())),
                };
                self.expect(";")?;
                self.names.item.insert(pos, ItemNames { members: names.iter().map(|n: &(String, Pos)| n.1).collect(), ..Default::default() });
                Ok(Item::ImportType { names, from, values, pos })
            }
            "extern" => {
                let module = match &self.peek()?.t {
                    T::Str(s) => {
                        let s = s.clone();
                        self.next()?;
                        Some(s)
                    }
                    _ => None,
                };
                let (f, fpos) = self.ident()?;
                if f == "type" {
                    return self.extern_type(module, pos);
                }
                if f != "fn" {
                    return Err((fpos, "expected `fn` or `type` after `extern`".into()));
                }
                let (name, npos) = self.ident()?;
                let generics = self.generics()?;
                let at = ItemNames { name: npos, params: std::mem::take(&mut self.params), members: vec![] };
                self.names.item.insert(pos, at);
                self.expect("(")?;
                let mut args = vec![];
                while !self.eat(")")? {
                    self.ident()?;
                    self.expect(":")?;
                    args.push(self.ty()?);
                    self.eat(",")?;
                }
                let ret = if self.arrow()? { self.ty()? } else { TyS::Unit };
                let js = if self.eat("=")? {
                    match self.next()? {
                        Tok { t: T::Str(s), .. } => s,
                        t => return Err((t.pos, "expected the JS name as a string".into())),
                    }
                } else {
                    name.clone()
                };
                self.expect(";")?;
                Ok(Item::Extern { name, module, generics, args, ret, js, pos, zsc: None })
            }
            "wasm" => {
                if self.is("{")? {
                    let brace = self.peek()?.pos;
                    let text = self.raw_braces()?;
                    return Ok(Item::WasmRaw(text[1..text.len() - 1].to_string(), Pos { line: brace.line, col: brace.col + 1 }));
                }
                // the Rust text starts at `fn`
                let fstart = self.peek()?.start;
                let (f, fpos) = self.ident()?;
                if f != "fn" {
                    return Err((fpos, "expected `fn` or `{` after `wasm`".into()));
                }
                let (name, npos) = self.ident()?;
                let mut at = ItemNames { name: npos, ..Default::default() };
                self.expect("(")?;
                let mut args = vec![];
                while !self.is(")")? {
                    let (a, apos) = self.ident()?;
                    at.members.push(apos);
                    self.expect(":")?;
                    let tpos = self.peek()?.pos;
                    let t = self.wty(&[",", ")"])?;
                    let result_only = match t {
                        WTy::Unit => Some("`()` is"),
                        WTy::String => Some("a `String` is (take a `&str`)"),
                        WTy::Vec(_) => Some("a `Vec<T>` is (take a `&[T]`)"),
                        _ => None,
                    };
                    if let Some(what) = result_only {
                        return Err((tpos, format!("an argument of a `wasm fn` cannot be this: {what} for results only")));
                    }
                    args.push((a, t));
                    self.eat(",")?;
                }
                self.expect(")")?;
                let ret = if self.arrow()? {
                    let rpos = self.peek()?.pos;
                    let t = self.wty(&["{"])?;
                    if matches!(t, WTy::Slice(_) | WTy::Str | WTy::Callback(..)) {
                        return Err((rpos, "a `wasm fn` cannot return this: slices, `&str` and callbacks are for arguments only (return a `Vec<T>` or a `String`)".into()));
                    }
                    t
                } else {
                    WTy::Unit
                };
                self.names.item.insert(pos, at);
                let body = self.raw_braces()?;
                let head: String = self.src[fstart..self.i - body.chars().count()].iter().collect();
                Ok(Item::WasmFn { name, public, args, ret, text: format!("{head}{body}"), pos, at: fpos })
            }
            "native" => {
                if self.is("{")? {
                    let brace = self.peek()?.pos;
                    let text = self.raw_braces()?;
                    return Ok(Item::NativeRaw(text[1..text.len() - 1].to_string(), Pos { line: brace.line, col: brace.col + 1 }));
                }
                let fstart = self.peek()?.start;
                let (f, fpos) = self.ident()?;
                if f != "fn" {
                    return Err((fpos, "expected `fn` or `{` after `native` (`@native fn` has a zustscript body)".into()));
                }
                let (name, npos) = self.ident()?;
                let mut at = ItemNames { name: npos, ..Default::default() };
                self.expect("(")?;
                let mut args = vec![];
                while !self.eat(")")? {
                    if self.is_kw("mut")? {
                        self.next()?;
                    }
                    let (a, apos) = self.ident()?;
                    at.members.push(apos);
                    self.expect(":")?;
                    let tpos = self.peek()?.pos;
                    let t = self.nty()?;
                    if matches!(t, NTy::Option(_) | NTy::Result(..) | NTy::Scalar(WTy::Unit)) {
                        return Err((tpos, format!("an argument of a `native fn` cannot be `{t}`: it is for results only")));
                    }
                    args.push((a, t));
                    if !self.eat(",")? {
                        self.expect(")")?;
                        break;
                    }
                }
                let ret = if self.arrow()? {
                    let rpos = self.peek()?.pos;
                    let t = self.nty()?;
                    if t.borrowed() {
                        return Err((rpos, format!("a `native fn` cannot return `{t}`: return a `{}`", if t == NTy::Str(true) { "String" } else { "Vec<T>" })));
                    }
                    t
                } else {
                    NTy::Scalar(WTy::Unit)
                };
                self.names.item.insert(pos, at);
                let body = self.raw_braces()?;
                let head: String = self.src[fstart..self.i - body.chars().count()].iter().collect();
                Ok(Item::NativeFn { name, public, args, ret, text: format!("{head}{body}"), pos, at: Some(fpos) })
            }
            _ => Err((pos, format!("expected an item (`type`, `enum`, `fn`, `extern`, `wasm`, `native`), found `{kw}`"))),
        }
    }

    /// After `extern "m" type`: `Name<T> = "TsName" { members }` (the name in TS, and the members, may be left out)
    fn extern_type(&mut self, module: Option<String>, pos: Pos) -> PResult<Item> {
        let (name, npos) = self.ident()?;
        let params = self.generics()?;
        let at = ItemNames { name: npos, params: std::mem::take(&mut self.params), members: vec![] };
        self.names.item.insert(pos, at);
        let ts = if self.eat("=")? {
            match self.next()? {
                Tok { t: T::Str(s), .. } => s,
                t => return Err((t.pos, "expected the TS name as a string (`extern type El = \"HTMLElement\";`)".into())),
            }
        } else {
            name.clone()
        };
        let mut members = vec![];
        if self.eat(";")? {
            return Ok(Item::ExternType { name, module, params, ts, members, pos, origin: None });
        }
        self.expect("{")?;
        let js_name = |p: &mut Parser, default: &str| -> PResult<String> {
            if p.eat("=")? {
                match p.next()? {
                    Tok { t: T::Str(s), .. } => Ok(s),
                    t => Err((t.pos, "expected the JS name as a string".into())),
                }
            } else {
                Ok(default.to_string())
            }
        };
        while !self.eat("}")? {
            let (n, npos) = self.ident()?;
            if n == "fn" {
                let (m, mpos) = self.ident()?;
                self.expect("(")?;
                let mut args = vec![];
                while !self.eat(")")? {
                    self.ident()?;
                    self.expect(":")?;
                    args.push(self.ty()?);
                    self.eat(",")?;
                }
                let ret = if self.arrow()? { self.ty()? } else { TyS::Unit };
                let js = js_name(self, &m)?;
                if js.ends_with('=') && (args.len() != 1 || !matches!(ret, TyS::Unit)) {
                    return Err((mpos, format!("`{m}` assigns `{}`: it takes one argument and gives `()`", &js[..js.len() - 1])));
                }
                self.eat(";")?;
                self.eat(",")?;
                members.push(Member::Method { name: m, args, ret, js, pos: mpos });
            } else {
                self.expect(":")?;
                let ty = self.ty()?;
                let js = js_name(self, &n)?;
                self.eat(",")?;
                self.eat(";")?;
                members.push(Member::Prop { name: n, ty, js, pos: npos });
            }
        }
        Ok(Item::ExternType { name, module, params, ts, members, pos, origin: None })
    }

    /// A boundary type, spelled as in Rust: the tokens up to one of `ends` at depth 0
    fn wty(&mut self, ends: &[&str]) -> PResult<WTy> {
        let pos = self.peek()?.pos;
        let mut s = String::new();
        let mut depth = 0i32;
        loop {
            let t = self.peek()?.clone();
            if let T::P(p) = &t.t {
                if depth == 0 && ends.contains(p) {
                    break;
                }
                match *p {
                    "<" | "[" | "(" => depth += 1,
                    ">" | "]" | ")" => depth -= 1,
                    _ => {}
                }
            }
            if t.t == T::Eof {
                return Err((t.pos, "unexpected end of file".into()));
            }
            s.push_str(&match self.next()?.t {
                T::Ident(x) => x,
                T::P(p) => p.to_string(),
                o => show(&o),
            });
        }
        if let Some(cb) = callback_ty(&s) {
            return Ok(cb);
        }
        Ok(match s.as_str() {
            "i32" => WTy::I32,
            "i64" => WTy::I64,
            "u32" => WTy::U32,
            "f32" => WTy::F32,
            "f64" => WTy::F64,
            "bool" => WTy::Bool,
            "()" => WTy::Unit,
            _ if s.starts_with("&[") && s.ends_with(']') && Elem::parse(&s[2..s.len() - 1]).is_some() => WTy::Slice(Elem::parse(&s[2..s.len() - 1]).unwrap()),
            _ if s.starts_with("Vec<") && s.ends_with('>') && Elem::parse(&s[4..s.len() - 1]).is_some() => WTy::Vec(Elem::parse(&s[4..s.len() - 1]).unwrap()),
            "&str" => WTy::Str,
            "String" => WTy::String,
            _ => {
                return Err((
                    pos,
                    format!(
                        "`{s}` cannot cross the JS / wasm boundary (allowed: i32 u32 i64 f64 bool (); &[T] (T: i32 u32 i64 f64), &str and &dyn Fn(..) / Box<dyn Fn(..)> of scalars as arguments; String, Vec<T> as results)"
                    ),
                ));
            }
        })
    }

    /// A type of a `native fn`'s signature: Rust's spelling of a type zustscript has
    fn nty(&mut self) -> PResult<NTy> {
        self.nested(|p| p.nty_inner())
    }

    fn nty_inner(&mut self) -> PResult<NTy> {
        let inside = |p: &mut Self| -> PResult<Box<NTy>> {
            let pos = p.peek()?.pos;
            let t = p.nty()?;
            if t.borrowed() {
                return Err((pos, format!("`{t}` inside another type of a `native fn`: use the owned type (`String`, `Vec<T>`)")));
            }
            Ok(Box::new(t))
        };
        let element = |p: &mut Self| -> PResult<Box<NTy>> {
            let pos = p.peek()?.pos;
            let t = inside(p)?;
            if matches!(*t, NTy::Option(_) | NTy::Result(..) | NTy::Scalar(WTy::Unit)) {
                return Err((pos, format!("an array of `{t}` in a `native fn`'s signature (the elements are numbers, bools, Strings and arrays of them)")));
            }
            Ok(t)
        };
        let pos = self.peek()?.pos;
        if self.eat("(")? {
            self.expect(")")?;
            return Ok(NTy::Scalar(WTy::Unit));
        }
        if self.eat("&")? {
            if self.eat("[")? {
                let t = element(self)?;
                self.expect("]")?;
                return Ok(NTy::Array(t, true));
            }
            let (n, npos) = self.ident()?;
            return if n == "str" { Ok(NTy::Str(true)) } else { Err((npos, format!("`&{n}` in a `native fn`'s signature (the borrowed types are `&str` and `&[T]`)"))) };
        }
        let (n, _) = self.ident()?;
        let t = match n.as_str() {
            "String" => NTy::Str(false),
            "Vec" | "Option" | "Result" => {
                self.expect("<")?;
                let t = if n == "Vec" {
                    NTy::Array(element(self)?, false)
                } else {
                    let t = inside(self)?;
                    if n == "Option" {
                        NTy::Option(t)
                    } else {
                        self.expect(",")?;
                        NTy::Result(t, inside(self)?)
                    }
                };
                self.expect(">")?;
                t
            }
            "i64" => NTy::Scalar(WTy::I64),
            _ => match scalar_wty(&n) {
                Some(w) => NTy::Scalar(w),
                None => return Err((pos, format!("`{n}` in a `native fn`'s signature: zustscript has i32 u32 i64 f32 f64 bool (), String (`&str`), arrays (`&[T]`, `Vec<T>`), and Option / Result as results (convert in the body)"))),
            },
        };
        Ok(t)
    }

    /// The text of a `{ .. }` group, read as characters (Rust strings, chars and comments do not end it)
    fn raw_braces(&mut self) -> PResult<String> {
        let pos = self.peek()?.pos;
        self.unpeek();
        self.skip_ws()?;
        let start = self.i;
        if self.at(0) != '{' {
            return Err((pos, "expected `{`".into()));
        }
        self.in_raw = true;
        let mut depth = 0;
        loop {
            if self.i >= self.src.len() {
                return Err((pos, "unclosed `{`".into()));
            }
            let c = self.at(0);
            if c == 'r' {
                let hashes = self.src[self.i + 1..].iter().take_while(|&&c| c == '#').count();
                if self.at(1 + hashes) == '"' {
                    let lit = self.here();
                    for _ in 0..hashes + 2 { self.bump(); }
                    loop {
                        if self.i >= self.src.len() {
                            return Err((lit, "unterminated raw string".into()));
                        }
                        if self.bump() == '"' && (0..hashes).all(|j| self.at(j) == '#') {
                            for _ in 0..hashes { self.bump(); }
                            break;
                        }
                    }
                    continue;
                }
            }
            if c == '"' {
                let lit = self.here();
                self.bump();
                loop {
                    if self.i >= self.src.len() {
                        return Err((lit, "unterminated string".into()));
                    }
                    match self.bump() {
                        '"' => break,
                        '\\' => {
                            if self.i >= self.src.len() {
                                return Err((lit, "unterminated string".into()));
                            }
                            self.bump();
                        }
                        _ => {}
                    }
                }
                continue;
            }
            if c == '\'' {
                // a char literal ('x', '\n'); otherwise a lifetime
                if self.at(1) == '\\' {
                    let lit = self.here();
                    self.bump(); // '
                    self.bump(); // \
                    if self.i >= self.src.len() {
                        return Err((lit, "unterminated character literal".into()));
                    }
                    self.bump(); // the escaped char, so '\'' works
                    loop {
                        if self.i >= self.src.len() {
                            return Err((lit, "unterminated character literal".into()));
                        }
                        if self.bump() == '\'' {
                            break;
                        }
                    }
                    continue;
                }
                if self.at(2) == '\'' {
                    self.bump();
                    self.bump();
                    self.bump();
                    continue;
                }
            }
            if c == '/' && (self.at(1) == '/' || self.at(1) == '*') {
                self.skip_ws()?;
                continue;
            }
            self.bump();
            if c == '{' {
                depth += 1;
            } else if c == '}' {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
        }
        self.in_raw = false;
        Ok(self.src[start..self.i].iter().collect())
    }

    // ------------------------------------------------------------ types

    fn ty(&mut self) -> PResult<TyS> {
        self.nested(|p| p.ty_inner())
    }

    /// The `->` before a declaration's result
    fn arrow(&mut self) -> PResult<bool> {
        if self.is("=>")? {
            return Err((self.peek()?.pos, "a declaration's result is written after `->` (`=>` is a function's type, or a function without a name)".into()));
        }
        self.eat("->")
    }

    /// Is one of `ps` after the next token?
    fn after(&mut self, ps: &[&str]) -> PResult<bool> {
        self.peek()?;
        let (t, at) = (self.peeked.take(), (self.i, self.line, self.col));
        let is = matches!(&self.peek()?.t, T::P(p) if ps.contains(p));
        self.peeked = t;
        (self.i, self.line, self.col) = at;
        Ok(is)
    }

    fn old_fn_ty(&mut self) -> PResult<TyS> {
        self.expect("(")?;
        let mut ts = vec![];
        while !self.eat(")")? {
            ts.push((String::new(), self.ty()?));
            self.eat(",")?;
        }
        let r = if self.eat("->")? { self.ty()? } else { TyS::Unit };
        Ok(TyS::Fn(ts, Box::new(r)))
    }

    /// `()`, `(i32)` (that is `i32`), `(i32,)`, `(i32, String)`, and with `=>` after it (`function`) a function's type:
    /// `(i32) => ()`, `(id: i32) => ()`
    fn paren_ty(&mut self, function: bool) -> PResult<TyS> {
        self.expect("(")?;
        let mut ts: Vec<(String, TyS)> = vec![];
        let (mut comma, mut named, mut bare) = (false, None, None);
        while !self.eat(")")? {
            let t = self.peek()?;
            let (pos, n) = (t.pos, if let T::Ident(n) = &t.t { n.clone() } else { String::new() });
            let name = !n.is_empty() && self.after(&[":", "?"])?;
            if name {
                self.next()?;
                if self.is("?")? {
                    return Err((pos, format!("a parameter of a function's type cannot be left out: write `{n}: Option<..>`")));
                }
                self.expect(":")?;
                if ts.iter().any(|t| t.0 == n) {
                    return Err((pos, format!("two parameters are named `{n}`")));
                }
                named.get_or_insert(pos);
            } else {
                bare.get_or_insert(pos);
            }
            ts.push((if name { n } else { String::new() }, self.ty()?));
            comma = self.eat(",")?;
            if !comma && !self.is(")")? {
                self.expect(")")?;
            }
        }
        if let (Some(_), Some(at)) = (named, bare) {
            return Err((at, "name all the parameters of a function's type, or none".into()));
        }
        if function && self.eat("=>")? {
            return Ok(TyS::Fn(ts, Box::new(self.ty()?)));
        }
        if function && self.is("->")? {
            let pos = self.next()?.pos;
            let t = TyS::Fn(ts, Box::new(self.ty()?));
            return Err((pos, format!("a function's type is written `{}`", crate::symbols::ty(&t))));
        }
        if let Some(pos) = named.filter(|_| !self.ends_open) {
            return Err((pos, "a tuple's fields have no names (a function's type goes on after the `)`: `(id: i32) => ()`)".into()));
        }
        let mut ts: Vec<TyS> = ts.into_iter().map(|t| t.1).collect();
        Ok(match ts.len() {
            0 => TyS::Unit,
            1 if !comma => ts.remove(0),
            _ => TyS::Tuple(ts),
        })
    }

    fn ty_inner(&mut self) -> PResult<TyS> {
        if self.is("(")? {
            return self.paren_ty(true);
        }
        // `{ x: f64, note?: String }`
        if self.is("{")? {
            let pos = self.next()?.pos;
            let mut fs: Vec<(String, TyS, bool, Pos)> = vec![];
            while !self.eat("}")? {
                let (f, fpos) = self.ident()?;
                if fs.iter().any(|x| x.0 == f) {
                    return Err((fpos, format!("the field `{f}` is there twice")));
                }
                let optional = self.eat("?")?;
                self.expect(":")?;
                fs.push((f, self.ty()?, optional, fpos));
                self.eat(",")?;
            }
            if fs.is_empty() {
                return Err((pos, "a record type has a field (`()` is the type of no value)".into()));
            }
            return Ok(TyS::Rec(fs));
        }
        // (how it was written before: read, to say how it is now)
        if self.is_kw("fn")? {
            let pos = self.next()?.pos;
            let outer = std::mem::replace(&mut self.in_old_fn, true);
            let t = self.old_fn_ty();
            self.in_old_fn = outer;
            let t = t?;
            return if outer { Ok(t) } else { Err((pos, format!("a function's type is written `{}`", crate::symbols::ty(&t)))) };
        }
        let (n, pos) = self.ident()?;
        if n == "Self"
            && let Some((_, t)) = &self.self_ty
        {
            return Ok(match t.clone() {
                TyS::Name(n, args, _) => TyS::Name(n, args, pos),
                t => t,
            });
        }
        let mut args = vec![];
        if self.eat("<")? {
            while !self.eat(">")? {
                args.push(self.ty()?);
                self.eat(",")?;
            }
        }
        Ok(TyS::Name(n, args, pos))
    }

    // ------------------------------------------------------------ expressions

    fn block(&mut self) -> PResult<Expr> {
        let pos = self.expect("{")?;
        let mut stmts = vec![];
        let mut muts = vec![];
        let mut tail = None;
        if self.record_ahead() {
            return Err((pos, "a record as the value of a block has braces of its own: `{ { x: 1 } }`".into()));
        }
        loop {
            if self.eat("}")? {
                break;
            }
            if self.is_kw("let")? {
                self.next()?;
                if self.is_kw("mut")? {
                    self.next()?;
                    let (n, npos) = self.ident()?;
                    muts.push(npos);
                    let t = if self.eat(":")? { Some(self.ty()?) } else { None };
                    self.expect("=")?;
                    let e = self.expr(false)?;
                    self.expect(";")?;
                    stmts.push(Stmt::LetMut(n, t, e));
                    continue;
                }
                let p = self.pat()?;
                let t = if self.eat(":")? { Some(self.ty()?) } else { None };
                self.expect("=")?;
                let e = self.expr(false)?;
                self.expect(";")?;
                stmts.push(Stmt::Let(p, t, e));
                continue;
            }
            let mut e = self.expr(false)?;
            // `x = e;` / `x += e;`
            let t = self.peek()?.clone();
            if let T::P(op @ ("=" | "+=" | "-=" | "*=" | "/=" | "%=")) = t.t {
                // (`a[i] = e`: the local `a` is given itself with the element replaced)
                let mut at = None;
                if matches!(&e.kind, EK::Index(a, _) if matches!(a.kind, EK::Var(_)))
                    && let EK::Index(a, i) = e.kind
                {
                    at = Some(i);
                    e = *a;
                }
                let EK::Var(n) = &e.kind else { return Err((t.pos, "only a local variable (`x = ..`) or an element of an array in one (`a[i] = ..`) can be assigned".into())) };
                let n = n.clone();
                self.next()?;
                let mut r = self.expr(false)?;
                // (`a[i()] += e` evaluates the index once. `$` is in no source name, so `e` cannot mean this one)
                let mut first = None;
                if op != "="
                    && let Some(i) = &mut at
                    && !matches!(i.kind, EK::Var(_) | EK::Lit(_))
                {
                    let name = "$index".to_string();
                    let v = self.mk(i.pos, EK::Var(name.clone()));
                    first = Some(Stmt::Let(Pat::Bind(name, i.pos), None, std::mem::replace(&mut **i, v)));
                }
                if op != "=" {
                    let mut lhs = self.mk(e.pos, EK::Var(n.clone()));
                    if let Some(i) = &at {
                        let i = self.mk(i.pos, i.kind.clone());
                        lhs = self.mk(e.pos, EK::Index(Box::new(lhs), Box::new(i)));
                    }
                    let bop: &'static str = &op[..1];
                    let bop = match bop {
                        "+" => "+",
                        "-" => "-",
                        "*" => "*",
                        "/" => "/",
                        _ => "%",
                    };
                    r = self.mk(t.pos, EK::Bin(bop, Box::new(lhs), Box::new(r)));
                }
                let lpos = e.pos;
                if let Some(i) = at {
                    r = self.mk(t.pos, EK::SetAt(Box::new(e), i, Box::new(r)));
                }
                e = self.mk(t.pos, EK::Assign(n, Box::new(r)));
                self.names.expr.insert(e.id, vec![lpos]);
                if let Some(s) = first {
                    e = self.mk(t.pos, EK::Block(vec![s, Stmt::Expr(e)], None));
                }
            }
            if self.eat(";")? {
                stmts.push(Stmt::Expr(e));
            } else if self.is("}")? {
                self.next()?;
                tail = Some(Box::new(e));
                break;
            } else if matches!(e.kind, EK::If(..) | EK::Match(..) | EK::Block(..) | EK::While(..) | EK::For(..) | EK::Loop(..)) {
                stmts.push(Stmt::Expr(e));
            } else {
                let t = self.peek()?.clone();
                return Err((t.pos, format!("expected `;` or `}}`, found {}", show(&t.t))));
            }
        }
        let e = self.mk(pos, EK::Block(stmts, tail));
        if !muts.is_empty() {
            self.names.expr.insert(e.id, muts);
        }
        Ok(e)
    }

    /// `Self` in an `impl`: the type's name (`Self { x }`, `Self::new()`, a `Self { .. }` pattern)
    fn self_name(&self, n: String) -> String {
        match &self.self_ty {
            Some((name, _)) if n == "Self" => name.clone(),
            _ => n,
        }
    }

    /// A pattern, or several separated by `|`
    fn pat(&mut self) -> PResult<Pat> {
        let first = self.pat_one()?;
        if !self.is("|")? {
            return Ok(first);
        }
        let mut alts = vec![first];
        while self.eat("|")? {
            alts.push(self.pat_one()?);
        }
        Ok(Pat::Or(alts))
    }

    fn pat_one(&mut self) -> PResult<Pat> {
        self.nested(|p| p.pat_one_inner())
    }

    /// After the `{` of a pattern that names fields. `n`: the type, or "" when none is written
    fn fields_pat(&mut self, n: String, pos: Pos, mut at: Vec<Pos>) -> PResult<Pat> {
        let (mut fs, mut rest) = (vec![], false);
        while !self.eat("}")? {
            if self.eat("..")? {
                rest = true;
                self.expect("}")?;
                break;
            }
            let (f, fpos) = self.ident()?;
            at.push(fpos);
            let p = if self.eat(":")? { self.pat()? } else { Pat::Bind(f.clone(), fpos) };
            fs.push((f, p));
            if !self.eat(",")? {
                self.expect("}")?;
                break;
            }
        }
        self.names.pat.insert(pos, at);
        Ok(Pat::Record(n, fs, rest, pos))
    }

    fn pat_one_inner(&mut self) -> PResult<Pat> {
        let t = self.next()?;
        Ok(match t.t {
            // `{ x, y: py, .. }`: the fields of a record, whatever its type
            T::P("{") => self.fields_pat(String::new(), t.pos, vec![])?,
            T::P("(") => {
                let mut ps = vec![];
                let mut comma = false;
                while !self.eat(")")? {
                    ps.push(self.pat()?);
                    comma = self.eat(",")?;
                }
                match ps.len() {
                    0 => Pat::Lit(Lit::Unit, self.fresh_id()),
                    // (`(p)` is `p`; a tuple of one is `(p,)`)
                    1 if !comma => ps.remove(0),
                    _ => Pat::Tuple(ps),
                }
            }
            T::P("-") => match self.next()?.t {
                T::Int(n) => Pat::Lit(Lit::Int(signed_int(n, true, t.pos)?), self.fresh_id()),
                T::Float(f) => Pat::Lit(Lit::Float(format!("-{f}")), self.fresh_id()),
                _ => return Err((t.pos, "expected a number after `-`".into())),
            },
            T::Int(n) => Pat::Lit(Lit::Int(signed_int(n, false, t.pos)?), self.fresh_id()),
            T::Float(f) => Pat::Lit(Lit::Float(f), self.fresh_id()),
            T::Str(s) => Pat::Lit(Lit::Str(s), self.fresh_id()),
            T::Ident(n) if n == "_" => Pat::Wild,
            T::Ident(n) if n == "true" || n == "false" => Pat::Lit(Lit::Bool(n == "true"), self.fresh_id()),
            T::Ident(n) => {
                let n = self.self_name(n);
                let (en, vn) = if self.eat("::")? {
                    let (v, vpos) = self.ident()?;
                    self.names.pat.insert(t.pos, vec![vpos]);
                    (Some(n), v)
                } else {
                    (None, n)
                };
                let upper = vn.chars().next().is_some_and(|c| c.is_uppercase());
                if !upper && en.is_none() {
                    return Ok(Pat::Bind(vn, t.pos));
                }
                // `Point { x, y: py, .. }`: the fields of a record, or of a variant (see variants.rs)
                if self.eat("{")? {
                    let at = self.names.pat.remove(&t.pos).filter(|_| en.is_some()).unwrap_or_default();
                    let vn = en.map_or(vn.clone(), |e| format!("{e}::{vn}"));
                    return self.fields_pat(vn, t.pos, at);
                }
                let mut subs = vec![];
                if self.eat("(")? {
                    while !self.eat(")")? {
                        subs.push(self.pat()?);
                        self.eat(",")?;
                    }
                }
                Pat::Variant(en, vn, subs, t.pos)
            }
            o => return Err((t.pos, format!("expected a pattern, found {}", show(&o)))),
        })
    }

    /// After a `{`: does it start a record without a name (`{ x: 1 }`, `{ x, y }`, `{ ...r }`), not a block. (Only the
    /// text says, so what it means does not depend on types: `{ x }` is a block)
    fn record_ahead(&mut self) -> bool {
        self.record_next(false)
    }

    /// The same for the second `{` (not read yet) of an attribute's `={{`, where `{ x }` and `{}` are records too
    fn record_in_attr(&mut self) -> bool {
        self.record_next(true)
    }

    fn record_next(&mut self, attr: bool) -> bool {
        let save = (self.i, self.line, self.col, self.peeked.clone(), self.next_id);
        #[cfg(test)]
        let idents = self.idents.len();
        if attr {
            let _ = self.next();
        }
        let r = match self.next().map(|t| t.t) {
            Ok(T::P("...")) => true,
            Ok(T::P("}")) => attr,
            Ok(T::Ident(_)) => match self.next().map(|t| t.t) {
                Ok(T::P(":" | ",")) => true,
                Ok(T::P("}")) => attr,
                _ => false,
            },
            _ => false,
        };
        #[cfg(test)]
        self.idents.truncate(idents);
        (self.i, self.line, self.col, self.peeked, self.next_id) = save;
        r
    }

    /// `{ ...base, x, y: 1 }` after a record's name, or a variant's (`Shape::Circle`), or without one (`n` is empty).
    /// `at`: where its fields' names go
    fn record(&mut self, pos: Pos, n: String, mut at: Vec<Pos>) -> PResult<Expr> {
        self.expect("{")?;
        let mut fields = vec![];
        let mut base = None;
        while !self.eat("}")? {
            let t = self.peek()?.clone();
            if t.t == T::P("..") {
                return Err((t.pos, "the record a new one starts from is written first, with three dots: `{ ...t, done: true }`".into()));
            }
            if self.eat("...")? {
                if base.is_some() {
                    return Err((t.pos, "one `...` in a record: write the other's fields out (`{ ...a, x: b.x }`)".into()));
                }
                if !fields.is_empty() {
                    return Err((t.pos, "`...` comes first: a field after it replaces its own (`{ ...t, done: true }`)".into()));
                }
                base = Some(Box::new(self.expr(false)?));
                self.eat(",")?;
                continue;
            }
            let (f, fpos) = self.ident()?;
            at.push(fpos);
            let v = if self.eat(":")? {
                self.expr(false)?
            } else {
                self.mk(fpos, EK::Var(f.clone()))
            };
            fields.push((f, v));
            self.eat(",")?;
        }
        if n.is_empty() && fields.is_empty() && base.is_none() {
            return Err((pos, "a record has a field (`()` is no value)".into()));
        }
        let e = self.mk(pos, EK::Record(n, fields, base));
        self.names.expr.insert(e.id, at);
        return Ok(e);
    }

    /// `no_rec`: a `Name {` does not start a record literal (the condition of `if`, the scrutinee of `match`)
    pub fn expr(&mut self, no_rec: bool) -> PResult<Expr> {
        self.binary(0, no_rec)
    }

    fn binary(&mut self, min: u8, no_rec: bool) -> PResult<Expr> {
        let mut l = self.unary(no_rec)?;
        loop {
            let t = self.peek()?.clone();
            if matches!(&t.t, T::Ident(k) if k == "as") {
                if min >= 7 {
                    break;
                }
                self.next()?;
                // (`n if n == x as (i32) => ..`: the arm's `=>`)
                let ty = if self.is("(")? { self.paren_ty(false)? } else { self.ty()? };
                l = self.mk(t.pos, EK::Cast(Box::new(l), ty));
                continue;
            }
            let T::P(op) = t.t else { break };
            let prec = match op {
                "|>" => 1,
                "||" => 2,
                "&&" => 3,
                "==" | "!=" | "<" | "<=" | ">" | ">=" => 4,
                "+" | "-" => 5,
                "*" | "/" | "%" => 6,
                _ => break,
            };
            if prec <= min {
                break;
            }
            self.next()?;
            if op == "|>" {
                l = self.pipe(l, no_rec)?;
                continue;
            }
            let r = self.binary(prec, no_rec)?;
            l = self.mk(t.pos, EK::Bin(op, Box::new(l), Box::new(r)));
        }
        Ok(l)
    }

    /// `x |> f(a)` is `f(x, a)`, `x |> f` is `f(x)`, `x |> .m(a)` is `x.m(a)` (the left side becomes the first argument).
    /// A postfix after it belongs to the call made: `x |> f(a)?` is `f(x, a)?`, `x |> .m()[0]` is `x.m()[0]`
    fn pipe(&mut self, l: Expr, no_rec: bool) -> PResult<Expr> {
        if self.is(".")? {
            self.next()?;
            let (name, pos) = self.ident()?;
            self.expect("(")?;
            let args = self.args(")")?;
            let m = self.mk(pos, EK::Method(Box::new(l), name, args));
            return self.postfix_tail(m, true);
        }
        let r = self.postfix_inner(no_rec, false)?;
        let call = match r.kind {
            EK::Call(f, mut args) => {
                args.insert(0, l);
                self.mk(r.pos, EK::Call(f, args))
            }
            EK::Method(recv, m, mut args) => {
                args.insert(0, l);
                self.mk(r.pos, EK::Method(recv, m, args))
            }
            _ => {
                let pos = r.pos;
                self.mk(pos, EK::Call(Box::new(r), vec![l]))
            }
        };
        self.postfix_tail(call, true)
    }

    fn unary(&mut self, no_rec: bool) -> PResult<Expr> {
        self.nested(|p| p.unary_inner(no_rec))
    }

    fn unary_inner(&mut self, no_rec: bool) -> PResult<Expr> {
        let t = self.peek()?.clone();
        // `await e` binds as the prefix operators do: `await f() + 1` is `(await f()) + 1`
        if matches!(&t.t, T::Ident(k) if k == "await") {
            self.next()?;
            let e = self.unary(no_rec)?;
            return Ok(self.mk(t.pos, EK::Await(Box::new(e))));
        }
        if let T::P(op @ ("-" | "!")) = t.t {
            self.next()?;
            if op == "-" && self.peek()?.t == T::Int(i64::MIN.unsigned_abs()) {
                self.next()?;
                return Ok(self.mk(t.pos, EK::Lit(Lit::Int(i64::MIN))));
            }
            let e = self.unary(no_rec)?;
            return Ok(self.mk(t.pos, EK::Un(op, Box::new(e))));
        }
        self.postfix(no_rec)
    }

    fn postfix(&mut self, no_rec: bool) -> PResult<Expr> {
        self.postfix_inner(no_rec, true)
    }

    /// (`try_`: read a `?` too; the right side of `|>` stops before one, which belongs to the call `|>` makes)
    fn postfix_inner(&mut self, no_rec: bool, try_: bool) -> PResult<Expr> {
        let e = self.primary(no_rec)?;
        self.postfix_tail(e, try_)
    }

    fn postfix_tail(&mut self, mut e: Expr, try_: bool) -> PResult<Expr> {
        loop {
            if self.is("(")? {
                let pos = self.next()?.pos;
                let args = self.args(")")?;
                e = self.mk(pos, EK::Call(Box::new(e), args));
            } else if self.is("[")? {
                let pos = self.next()?.pos;
                let i = self.expr(false)?;
                self.expect("]")?;
                e = self.mk(pos, EK::Index(Box::new(e), Box::new(i)));
            } else if try_ && self.is("?")? {
                let pos = self.next()?.pos;
                // (reserved, whatever the space between: `?.` reads as "then `.f`" to some and as optional chaining
                // to others; `??` as two `?` or as TS's default)
                let t = self.peek()?.clone();
                match &t.t {
                    T::P(".") => return Err((t.pos, "`?.` is reserved: write `(e?).f` to return early, or `e.map((x) => x.f)` for a value that may be absent".into())),
                    T::P("?") => return Err((t.pos, "`??` is reserved: write `e.unwrap_or(d)` (or `e.unwrap_or_else(() => d)`), or `(e?)?` for two `?`".into())),
                    T::Ident(k) if k != "as" && k != "else" => return Err((pos, "there is no `? :` operator: write `if a { b } else { c }`".into())),
                    T::Int(_) | T::Float(_) | T::Str(_) => return Err((pos, "there is no `? :` operator: write `if a { b } else { c }`".into())),
                    _ => {}
                }
                e = self.mk(pos, EK::Try(Box::new(e)));
            } else if self.eat(".")? {
                // A numeric field ends before the next dot: `t.1.0` has two projections.
                let t = self.lex(false)?;
                let name = match t.t {
                    T::Ident(n) => n,
                    T::Int(n) => signed_int(n, false, t.pos)?.to_string(),
                    o => return Err((t.pos, format!("expected a field or method name, found {}", show(&o)))),
                };
                if self.is("(")? {
                    self.next()?;
                    let args = self.args(")")?;
                    e = self.mk(t.pos, EK::Method(Box::new(e), name, args));
                } else {
                    e = self.mk(t.pos, EK::Field(Box::new(e), name));
                }
            } else {
                return Ok(e);
            }
        }
    }

    fn args(&mut self, close: &str) -> PResult<Vec<Expr>> {
        let mut v = vec![];
        while !self.eat(close)? {
            v.push(self.expr(false)?);
            if !self.eat(",")? {
                self.expect(close)?;
                break;
            }
        }
        Ok(v)
    }

    fn primary(&mut self, no_rec: bool) -> PResult<Expr> {
        self.nested(|p| p.primary_inner(no_rec))
    }

    fn primary_inner(&mut self, no_rec: bool) -> PResult<Expr> {
        let t = self.next()?;
        let pos = t.pos;
        Ok(match t.t {
            T::Int(n) => self.mk(pos, EK::Lit(Lit::Int(signed_int(n, false, pos)?))),
            T::Float(f) => self.mk(pos, EK::Lit(Lit::Float(f))),
            T::Str(s) => self.mk(pos, EK::Lit(Lit::Str(s))),
            T::P("(") => {
                if let Some((mut ps, at, pats)) = self.try_arrow_params()? {
                    let start = self.peek()?.start;
                    let mut body = self.expr(no_rec)?;
                    if !pats.is_empty() {
                        let names = self.pattern_params(ps.iter().map(|p| p.0.clone()).collect(), pats, start, false, &mut body)?;
                        ps.iter_mut().zip(names).for_each(|(p, n)| p.0 = n);
                    }
                    let e = self.mk(pos, EK::Closure(ps, Box::new(body)));
                    self.names.expr.insert(e.id, at);
                    return Ok(e);
                }
                if self.eat(")")? {
                    return Ok(self.mk(pos, EK::Lit(Lit::Unit)));
                }
                let e = self.expr(false)?;
                if self.eat(")")? {
                    return Ok(e);
                }
                let mut es = vec![e];
                while self.eat(",")? {
                    if self.is(")")? {
                        break;
                    }
                    es.push(self.expr(false)?);
                }
                self.expect(")")?;
                self.mk(pos, EK::Tuple(es))
            }
            T::P("[") => {
                let es = self.args("]")?;
                self.mk(pos, EK::Array(es))
            }
            T::P("`") => {
                let (parts, holes) = self.template(pos)?;
                self.mk(pos, EK::Interp(parts, holes))
            }
            T::P("{") => {
                let record = std::mem::take(&mut self.attr_record) || self.record_ahead();
                self.peeked = Some(Tok { t: T::P("{"), pos, start: t.start });
                if record {
                    self.record(pos, String::new(), vec![])?
                } else {
                    let b = self.block()?;
                    if let EK::Block(ss, Some(x)) = &b.kind
                        && ss.is_empty()
                        && let EK::Var(n) = &x.kind
                    {
                        self.names.warnings.push((pos, format!("a block with only `{n}` is `{n}`: write `{n}`, or `{{ {n}, }}` for a record")));
                    }
                    b
                }
            }
            T::P("|") | T::P("||") => return Err((pos, "a closure is written `(x) => e`".into())),
            T::P("<") => {
                self.peeked = Some(Tok { t: T::P("<"), pos, start: t.start });
                let j = self.jsx()?;
                self.mk(pos, EK::Jsx(Box::new(j)))
            }
            T::Ident(k) if k == "true" || k == "false" => self.mk(pos, EK::Lit(Lit::Bool(k == "true"))),
            // `async (x) => e`
            T::Ident(k) if k == "async" && self.is("(")? => {
                let c = self.primary(no_rec)?;
                if !matches!(c.kind, EK::Closure(..)) {
                    return Err((pos, "`async` goes on a closure: `async (x) => ..`".into()));
                }
                self.mk(pos, EK::Async(Box::new(c)))
            }
            // `if let P = e { a } else { b }`: `match e { P => a, _ => b }`
            T::Ident(k) if k == "if" && self.is_kw("let")? => {
                self.next()?;
                let p = self.pat()?;
                self.expect("=")?;
                let s = self.expr(true)?;
                let th = self.block()?;
                let el = if self.is_kw("else")? {
                    self.next()?;
                    if self.is_kw("if")? { self.primary(no_rec)? } else { self.block()? }
                } else {
                    let at = th.pos;
                    self.mk(at, EK::Block(vec![], None))
                };
                self.mk(pos, EK::Match(Box::new(s), vec![Arm::new(p, th), Arm::new(Pat::Wild, el)]))
            }
            T::Ident(k) if k == "if" => {
                let c = self.expr(true)?;
                let th = self.block()?;
                let el = if self.is_kw("else")? {
                    self.next()?;
                    if self.is_kw("if")? { Some(Box::new(self.primary(no_rec)?)) } else { Some(Box::new(self.block()?)) }
                } else {
                    None
                };
                self.mk(pos, EK::If(Box::new(c), Box::new(th), el))
            }
            T::Ident(k) if k == "while" => {
                let c = self.expr(true)?;
                let body = self.block()?;
                self.mk(pos, EK::While(Box::new(c), Box::new(body)))
            }
            T::Ident(k) if k == "for" => {
                let (x, xpos) = self.ident()?;
                let (kw, kpos) = self.ident()?;
                if kw != "in" {
                    return Err((kpos, "expected `in`".into()));
                }
                let it = self.expr(true)?;
                let body = self.block()?;
                let e = self.mk(pos, EK::For(x, Box::new(it), Box::new(body)));
                self.names.expr.insert(e.id, vec![xpos]);
                e
            }
            T::Ident(k) if k == "loop" && self.is("{")? => {
                let body = self.block()?;
                self.mk(pos, EK::Loop(Box::new(body)))
            }
            T::Ident(k) if k == "return" => {
                // (no value before what ends an expression: `return;`, `{ return }`, `Err(e) => return,`)
                let bare = matches!(self.peek()?.t, T::P(";" | "}" | "," | ")" | "]"));
                let x = if bare { None } else { Some(Box::new(self.expr(false)?)) };
                self.mk(pos, EK::Return(x))
            }
            T::Ident(k) if k == "break" => self.mk(pos, EK::Break),
            T::Ident(k) if k == "continue" => self.mk(pos, EK::Continue),
            T::Ident(k) if k == "perform" => {
                let (n, npos) = self.ident()?;
                let (en, (v, vpos)) = if self.eat("::")? { (Some(n), self.ident()?) } else { (None, (n, npos)) };
                let args = if self.eat("(")? { self.args(")")? } else { vec![] };
                let e = self.mk(npos, EK::Perform(en, v, args));
                self.names.expr.insert(e.id, vec![vpos]);
                e
            }
            T::Ident(k) if k == "handle" => {
                let body = self.expr(true)?;
                self.expect("{")?;
                let mut arms = vec![];
                let mut at = vec![];
                while !self.eat("}")? {
                    let (v, apos) = self.ident()?;
                    let mut pats = vec![];
                    if self.eat("(")? {
                        while !self.eat(")")? {
                            pats.push(self.pat()?);
                            self.eat(",")?;
                        }
                    }
                    self.expect(",")?;
                    let (k, kpos) = self.ident()?;
                    at.push(kpos);
                    self.expect("=>")?;
                    let b = self.expr(false)?;
                    arms.push(HArm { variant: v, pats, k, body: b, pos: apos });
                    if !self.eat(",")? {
                        self.expect("}")?;
                        break;
                    }
                }
                let e = self.mk(pos, EK::Handle(Box::new(body), arms));
                self.names.expr.insert(e.id, at);
                e
            }
            T::Ident(k) if k == "match" => {
                let s = self.expr(true)?;
                self.expect("{")?;
                let mut arms = vec![];
                while !self.eat("}")? {
                    let pat = self.pat()?;
                    let guard = if self.is_kw("if")? {
                        self.next()?;
                        Some(self.expr(true)?)
                    } else {
                        None
                    };
                    self.expect("=>")?;
                    let body = self.expr(false)?;
                    arms.push(Arm { pat, guard, body });
                    if !self.eat(",")? {
                        self.expect("}")?;
                        break;
                    }
                }
                self.mk(pos, EK::Match(Box::new(s), arms))
            }
            T::Ident(n) => {
                let n = self.self_name(n);
                if self.eat("::")? {
                    let (v, vpos) = self.ident()?;
                    if !no_rec && v.starts_with(|c: char| c.is_uppercase()) && self.is("{")? {
                        return self.record(pos, format!("{n}::{v}"), vec![vpos]);
                    }
                    let e = self.mk(pos, EK::Path(n, v));
                    self.names.expr.insert(e.id, vec![vpos]);
                    return Ok(e);
                }
                let upper = n.chars().next().is_some_and(|c| c.is_uppercase());
                if upper && !no_rec && self.is("{")? {
                    return self.record(pos, n, vec![]);
                }
                self.mk(pos, EK::Var(n))
            }
            T::Eof if self.ends_open => self.mk(pos, EK::Var(HOLE.into())),
            o => return Err((pos, format!("expected an expression, found {}", show(&o)))),
        })
    }

    /// After `` ` ``: the text of a template up to its closing `` ` ``, and the expressions of its `${..}` holes
    fn template(&mut self, pos: Pos) -> PResult<(Vec<String>, Vec<Expr>)> {
        let mut parts = vec![String::new()];
        let mut holes = vec![];
        loop {
            if self.i >= self.src.len() {
                if self.ends_open {
                    break;
                }
                return Err((pos, "unterminated template string".into()));
            }
            match self.bump() {
                '`' => break,
                '$' if self.at(0) == '{' => {
                    self.bump();
                    let hpos = self.here();
                    if self.is("}")? {
                        return Err((hpos, "an empty `${}` in a template string".into()));
                    }
                    holes.push(self.expr(false)?);
                    // (the `}` is read as a token: the text goes on right after it)
                    self.expect("}")?;
                    parts.push(String::new());
                }
                '\\' => {
                    if self.i >= self.src.len() {
                        return Err((pos, "unterminated template string".into()));
                    }
                    let c = self.escape()?;
                    parts.last_mut().unwrap().push(c)
                }
                o => parts.last_mut().unwrap().push(o),
            }
        }
        Ok((parts, holes))
    }

    /// A parameter that is taken apart: `{ x, y }`, `Point { x, .. }`, `(a, b)`
    fn param_pat(&mut self) -> PResult<Option<Pat>> {
        let pattern = match &self.peek()?.t {
            T::P("{" | "(") => true,
            // (a name may start with a capital too: `JSON: i32`)
            T::Ident(n) if n.starts_with(|c: char| c.is_uppercase()) => {
                let mut after = self.src[self.i..].iter().skip_while(|c| c.is_whitespace());
                match after.next() {
                    Some('{' | '(') => true,
                    Some(':') => after.next() == Some(&':'),
                    _ => false,
                }
            }
            _ => false,
        };
        Ok(if pattern { Some(self.pat_one()?) } else { None })
    }

    /// Gives the parameters that are patterns (`names`: "" for each) a name, and the body a `let` for each: `fn Row({ todo }:
    /// Props)` is `fn Row(props: Props) { let { todo } = props; .. }`. The name (`props` of a component, or else `arg` and
    /// the parameter's number) is no word of the function's text, which starts at `start`
    fn pattern_params(&mut self, mut names: Vec<String>, pats: Vec<(usize, Pat, Pos)>, start: usize, component: bool, body: &mut Expr) -> PResult<Vec<String>> {
        let end = self.peeked.as_ref().map_or(self.i, |t| t.start);
        let text: String = self.src[start.min(end)..end].iter().collect();
        let words: std::collections::HashSet<&str> = text.split(|c: char| !(c.is_alphanumeric() || c == '_')).collect();
        let mut lets = vec![];
        let mut bound = names.clone();
        for (k, p, pos) in pats {
            for n in crate::own::pat_names(&p) {
                if bound.contains(&n) {
                    return Err((pos, format!("two parameters are named `{n}` (`{{ field: other_name }}` gives a field another name)")));
                }
                bound.push(n);
            }
            let mut n = if component { "props".to_string() } else { format!("arg{k}") };
            while words.contains(n.as_str()) || names.contains(&n) {
                n.push('_');
            }
            lets.push(Stmt::Let(p, None, self.mk(pos, EK::Var(n.clone()))));
            names[k] = n;
        }
        if let EK::Block(stmts, _) = &mut body.kind {
            stmts.splice(0..0, lets);
        } else {
            let e = std::mem::replace(body, self.mk(body.pos, EK::Break));
            body.kind = EK::Block(lets, Some(Box::new(e)));
        }
        Ok(names)
    }

    /// After `(`: the parameters of an arrow function `(a, b: i32) => ..`, up to and including `=>`; otherwise
    /// None, with the parser back where it was
    fn try_arrow_params(&mut self) -> PResult<Option<ArrowParams>> {
        let save = (self.i, self.line, self.col, self.peeked.clone(), self.next_id);
        let r = (|| -> PResult<Option<ArrowParams>> {
            let mut ps = vec![];
            let mut at = vec![];
            let mut pats = vec![];
            while !self.eat(")")? {
                let pos = self.peek()?.pos;
                at.push(pos);
                let n = if let Some(p) = self.param_pat()? {
                    pats.push((ps.len(), p, pos));
                    String::new()
                } else {
                    let Tok { t: T::Ident(n), .. } = self.next()? else { return Ok(None) };
                    n
                };
                let t = if self.eat(":")? { Some(self.ty()?) } else { None };
                ps.push((n, t));
                if !self.eat(",")? && !self.is(")")? {
                    return Ok(None);
                }
            }
            // (cut off in a parameter's type: nothing else has one there)
            let typed = ps.last().is_some_and(|p| p.1.is_some()) && self.ended()?;
            Ok(if self.eat("=>")? || typed { Some((ps, at, pats)) } else { None })
        })();
        match r {
            Ok(Some(ps)) => Ok(Some(ps)),
            _ => {
                (self.i, self.line, self.col, self.peeked, self.next_id) = save;
                Ok(None)
            }
        }
    }

    // ------------------------------------------------------------ JSX

    fn jsx(&mut self) -> PResult<Jsx> {
        let pos = self.expect("<")?;
        if self.eat(">")? {
            let children = self.jsx_children("", &mut vec![])?;
            return Ok(Jsx { tag: String::new(), attrs: vec![], children, pos });
        }
        let (mut tag, tpos) = self.ident()?;
        let mut at = vec![tpos];
        while self.eat(".")? {
            tag = format!("{tag}.{}", self.ident()?.0);
        }
        let mut attrs = vec![];
        loop {
            if self.eat("/")? {
                self.expect(">")?;
                self.names.pat.insert(pos, at);
                return Ok(Jsx { tag, attrs, children: vec![], pos });
            }
            if self.eat(">")? {
                break;
            }
            let (mut a, apos) = self.ident()?;
            at.push(apos);
            // (data-x / aria-x)
            while self.is("-")? {
                self.next()?;
                a = format!("{a}-{}", self.ident()?.0);
            }
            let v = if self.eat("=")? {
                let t = self.peek()?.clone();
                match t.t {
                    T::Str(s) => {
                        self.next()?;
                        self.mk(t.pos, EK::Lit(Lit::Str(s)))
                    }
                    T::P("{") => {
                        self.next()?;
                        // (`style={{ color }}`: a record, as in React, though elsewhere `{ color }` is a block)
                        self.attr_record = self.is("{")? && self.record_in_attr();
                        let e = self.expr(false)?;
                        self.expect("}")?;
                        e
                    }
                    o => return Err((t.pos, format!("expected a string or `{{..}}` as the attribute's value, found {}", show(&o)))),
                }
            } else {
                self.mk(apos, EK::Lit(Lit::Bool(true)))
            };
            attrs.push((a, v));
        }
        let children = self.jsx_children(&tag, &mut at)?;
        self.names.pat.insert(pos, at);
        Ok(Jsx { tag, attrs, children, pos })
    }

    /// (`at`: the closing tag's place is added to it)
    fn jsx_children(&mut self, tag: &str, at: &mut Vec<Pos>) -> PResult<Vec<JsxChild>> {
        let mut out = vec![];
        loop {
            self.unpeek();
            let mut text = String::new();
            while self.i < self.src.len() && self.at(0) != '<' && self.at(0) != '{' {
                text.push(self.bump());
            }
            // (JSX's whitespace rule, simplified: lines are trimmed and joined by a space, blank text dropped)
            let lines: Vec<&str> = text.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
            if !lines.is_empty() {
                let mut s = lines.join(" ");
                if text.starts_with([' ', '\t']) && !text.trim_start_matches([' ', '\t']).starts_with('\n') {
                    s.insert(0, ' ');
                }
                if text.ends_with([' ', '\t']) && !text.trim_end_matches([' ', '\t']).ends_with('\n') {
                    s.push(' ');
                }
                out.push(JsxChild::Text(s));
            }
            if self.i >= self.src.len() {
                if self.ends_open {
                    return Ok(out);
                }
                return Err((self.here(), format!("unclosed <{tag}>")));
            }
            if self.at(0) == '{' {
                self.next()?;
                let e = self.expr(false)?;
                self.expect("}")?;
                out.push(JsxChild::Expr(e));
                continue;
            }
            // `<`: a closing tag or a child element
            let save = (self.i, self.line, self.col);
            self.next()?;
            if self.eat("/")? {
                let mut close = String::new();
                if !self.is(">")? {
                    let cpos;
                    (close, cpos) = self.ident()?;
                    at.push(cpos);
                    while self.eat(".")? {
                        close = format!("{close}.{}", self.ident()?.0);
                    }
                }
                let p = self.expect(">")?;
                if close != tag {
                    return Err((p, format!("expected </{tag}>, found </{close}>")));
                }
                return Ok(out);
            }
            self.peeked = None;
            (self.i, self.line, self.col) = save;
            let pos = self.here();
            let j = self.nested(|p| p.jsx())?;
            let e = self.mk(pos, EK::Jsx(Box::new(j)));
            out.push(JsxChild::Expr(e));
        }
    }
}

/// The names an item declares for the rest of the file (a method's is its name after the type's)
fn declared(it: &Item) -> Vec<String> {
    match it {
        Item::Record { name, .. } | Item::Alias { name, .. } | Item::Extern { name, .. } | Item::ExternType { name, .. } | Item::WasmFn { name, .. } | Item::NativeFn { name, .. } => vec![name.clone()],
        Item::Fn { name, .. } => vec![name.rsplit('$').next().unwrap().to_string()],
        Item::Enum { name, variants, .. } => std::iter::once(name).chain(variants.iter().map(|v| &v.0)).cloned().collect(),
        Item::ImportType { names, .. } => names.iter().map(|n| n.0.clone()).collect(),
        Item::WasmRaw(..) | Item::NativeRaw(..) => vec![],
    }
}

/// The identifiers in a text, in order
fn words(text: &[char]) -> Vec<String> {
    let is = |c: &char| c.is_alphanumeric() || *c == '_';
    text.split(|c| !is(c)).filter(|w| w.first().is_some_and(|c| !c.is_ascii_digit())).map(|w| w.iter().collect()).collect()
}

/// The names a declaration that does not parse may declare: a function's, or, when it is (or may hold) a type or an
/// import, any name in it but those every file has and those of fields and parameters (`x: T`)
fn may_declare(text: &[char]) -> Vec<String> {
    let ws = words(text);
    let fns = ws.iter().zip(ws.iter().skip(1)).filter(|(k, _)| *k == "fn").map(|(_, n)| n.clone()).collect::<Vec<_>>();
    if !fns.is_empty() && !ws.iter().any(|w| matches!(w.as_str(), "type" | "enum" | "import" | "extern")) {
        return fns;
    }
    let has_enum = ws.iter().any(|w| w == "enum");
    let t: String = text.iter().collect();
    let labels: HashSet<String> = t
        .split_inclusive(':')
        .zip(t.split(':').skip(1))
        .filter(|(_, after)| !after.is_empty())
        .filter_map(|(before, _)| words(&before.trim_end_matches(':').trim_end().chars().collect::<Vec<_>>()).pop())
        .collect();
    let paths: HashSet<&str> = t.split("::").map(|x| x.trim_end().rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or("")).collect();
    let typed = |w: &str| labels.contains(w) && !paths.contains(w) && !w.starts_with(char::is_uppercase);
    ws.into_iter()
        .filter(|w| !typed(w))
        .filter(|w| {
            let builtin = matches!(
                w.as_str(),
                "export" | "pub" | "fn" | "type" | "enum" | "extern" | "import" | "from" | "impl" | "async" | "wasm" | "native" | "js" | "simd" | "let" | "mut" | "if" | "else" | "match" | "for" | "in" | "while"
                    | "loop" | "return" | "break" | "continue" | "true" | "false" | "as" | "await" | "self" | "Self" | "perform" | "handle" | "i32" | "u32" | "i64" | "f32" | "f64" | "bool" | "String"
                    | "Array" | "F64Array" | "F32Array" | "I32Array" | "Jsx" | "Promise" | "Map" | "Set"
            );
            // (an enum may take the prelude's variants' names for its own)
            let prelude = PRELUDE.iter().any(|(n, _, vs)| n == w || vs.iter().any(|v| v.0 == w));
            !builtin && (has_enum || !prelude)
        })
        .collect()
}

pub fn show(t: &T) -> String {
    match t {
        T::Ident(s) => format!("`{s}`"),
        T::Int(n) => format!("`{n}`"),
        T::Float(f) => format!("`{f}`"),
        T::Str(s) => format!("{s:?}"),
        T::P(p) => format!("`{p}`"),
        T::Eof => "end of file".into(),
    }
}

fn scalar_wty(s: &str) -> Option<WTy> {
    Some(match s {
        "i32" => WTy::I32,
        "u32" => WTy::U32,
        "f32" => WTy::F32,
        "f64" => WTy::F64,
        "bool" => WTy::Bool,
        "()" => WTy::Unit,
        _ => return None,
    })
}

/// `&dyn Fn(f64, i32) -> f64` / `Box<dyn Fn(i32)>` (the tokens joined without spaces)
fn callback_ty(s: &str) -> Option<WTy> {
    let (owned, rest) = if let Some(r) = s.strip_prefix("&dynFn(") {
        (false, r)
    } else {
        (true, s.strip_prefix("Box<dynFn(")?.strip_suffix('>')?)
    };
    let (args, ret) = rest.split_once(')')?;
    let args = if args.is_empty() { vec![] } else { args.split(',').map(scalar_wty).collect::<Option<Vec<_>>>()? };
    let ret = match ret.strip_prefix("->") {
        Some(r) => scalar_wty(r)?,
        None if ret.is_empty() => WTy::Unit,
        None => return None,
    };
    Some(WTy::Callback(args, Box::new(ret), owned))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_comments_and_raw_strings_preserve_inline_rust() {
        let body = r####"{ /* } /* } */ still a comment } */ let a = r##"a"# } /* "##; let b = br"\";
    a.len() as i32 + b.len() as i32 }"####;
        let source = format!("/* top /* nested */ }} */ wasm fn f() -> i32 {body}\nexport fn answer() -> i32 {{ 1 }}");
        let items = Parser::new(&source).file().unwrap();
        assert_eq!(items.len(), 2);
        let Item::WasmFn { text, .. } = &items[0] else { panic!("expected embedded Rust") };
        assert!(text.ends_with(body));
    }

    #[test]
    fn types_in_parentheses() {
        for (src, want) in [
            ("(x /* : */ : i32, // the y\n y\n: (String)) => ()", "(x: i32, y: String) => ()"),
            ("(x /* : */, y) => (z) => w", "(x, y) => (z) => w"),
            ("((i32), (i32,), ()) => ((n: i32) => i32)", "(i32, (i32,), ()) => (n: i32) => i32"),
            ("(Array<(a: i32,) => ()>, i32)", "(Array<(a: i32) => ()>, i32)"),
        ] {
            let mut parser = Parser::new(src);
            assert_eq!(crate::symbols::ty(&parser.ty().unwrap()), want);
            assert_eq!(parser.peek().unwrap().t, T::Eof);
        }
    }

    #[test]
    fn consecutive_tuple_fields_are_separate_projections() {
        let mut parser = Parser::new("(0.125e1, t.12.0.1)");
        let expr = parser.expr(false).unwrap();
        assert_eq!(parser.peek().unwrap().t, T::Eof);
        let EK::Tuple(parts) = &expr.kind else { panic!("expected a tuple") };
        assert!(matches!(&parts[0].kind, EK::Lit(Lit::Float(f)) if f == "0.125e1"));
        let mut field = &parts[1];
        for index in ["1", "0", "12"] {
            let EK::Field(base, name) = &field.kind else { panic!("expected field {index}") };
            assert_eq!(name, index);
            field = base;
        }
        assert!(matches!(&field.kind, EK::Var(n) if n == "t"));
    }
}
