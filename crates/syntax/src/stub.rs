//! Turns a dependency crate's source into the form passed to the crates that use it (the interface).
//!
//! In a workspace, a user crate also analyzes the source of its dependency crates together with its own (it needs the types, signatures and bodies of generic fns).
//! The bodies of non-generic fns are compiled by the dependency crate itself into its .o, so the user does not need them: they become `{ loop {} }`
//! (the newlines are kept to preserve the line correspondence). Macro expansion, flattening of modules, lexing, summaries and Program get lighter by the dependencies' bodies.
//!
//! What keeps its body: generic fns (`fn f<T>` / `impl Trait` in parameters / `where`), generic impls (`impl<T> ..`) and the inside of traits
//! (default methods are monomorphized with the user's types), `const fn`, those returning `impl Trait` (the type is decided from the body), `async fn`

type Tok = (u8, usize, usize);
use crate::macro_spans::MacroSpans;
type HashMap<K, V> = crate::fxhash::FxMap<K, V>;

/// Bracket matching (open → close). Unmatched ones are usize::MAX
fn matching(s: &[u8], toks: &[Tok]) -> Vec<usize> {
    let mut close = vec![usize::MAX; toks.len()];
    let mut st: Vec<usize> = vec![];
    for (k, t) in toks.iter().enumerate() {
        if t.0 != 1 {
            continue;
        }
        match s[t.1] {
            b'(' | b'[' | b'{' => st.push(k),
            b')' | b']' | b'}' => {
                if let Some(o) = st.pop() {
                    close[o] = k;
                }
            }
            _ => {}
        }
    }
    close
}

/// The `{` that opens the body of the fn or impl whose header goes on at token `from`: the first one past the
/// parentheses, the brackets and the `<..>`, whose braces are const arguments (`-> Bytes<P, { P::LIMBS }> {`). A `;`
/// ends a header that has no body: that token, and false
fn header_end(s: &[u8], toks: &[Tok], close: &[usize], from: usize) -> (usize, bool) {
    let sym = |k: usize, c: u8| toks[k].0 == 1 && s[toks[k].1] == c;
    let mut angles = 0u32;
    let mut k = from;
    while k < toks.len() {
        if sym(k, b'<') {
            angles += 1;
        } else if sym(k, b'>') && !(k > 0 && sym(k - 1, b'-')) {
            angles = angles.saturating_sub(1);
        } else if sym(k, b'{') && (angles == 0 || close[k] == usize::MAX) {
            return (k, true);
        } else if sym(k, b';') {
            return (k, false);
        } else if (sym(k, b'(') || sym(k, b'[') || sym(k, b'{')) && close[k] != usize::MAX {
            k = close[k];
        }
        k += 1;
    }
    (k, false)
}

/// The source with bodies made `{ loop {} }`. Unchanged if there is nothing to change
pub fn interface_text(src: &str) -> String {
    interface_text_with_spans(src, None)
}

/// The longest run of spaces between two tokens of a line that compact keeps as it is (what cfg blanks out is
/// longer; indentation and alignment are not)
const KEEP_RUN: usize = 16;
/// The longest indentation compact keeps
const KEEP_INDENT: usize = 64;

/// Whether gap (the text between two tokens, with the doc attributes compact takes out made `skip`) holds only
/// whitespace and comments other than zust's own (`/*zust:...*/`, which the preprocessing reads): what compact
/// may take out of it. (whether so, whether it is whitespace only)
fn gap_kind(s: &[u8], from: usize, to: usize, skip: &[(usize, usize)], mut sk: usize) -> (bool, bool) {
    let mut i = from;
    let mut plain = true;
    while i < to {
        while sk < skip.len() && skip[sk].1 <= i {
            sk += 1;
        }
        if sk < skip.len() && skip[sk].0 <= i {
            i = skip[sk].1;
            plain = false;
            continue;
        }
        let c = s[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if c == b'/' && s.get(i + 1) == Some(&b'/') {
            plain = false;
            while i < to && s[i] != b'\n' {
                i += 1;
            }
        } else if c == b'/' && s.get(i + 1) == Some(&b'*') {
            if s[i..].starts_with(b"/*zust:") {
                return (false, false);
            }
            plain = false;
            let mut d = 0;
            while i < to {
                if s[i] == b'/' && s.get(i + 1) == Some(&b'*') {
                    d += 1;
                    i += 2;
                } else if s[i] == b'*' && s.get(i + 1) == Some(&b'/') {
                    d -= 1;
                    i += 2;
                    if d == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
        } else {
            return (false, false);
        }
    }
    (true, plain)
}

/// The interface text src without what the crates that use it never read, each of its newlines kept (a line is
/// the line it was, as the line maps and the places of bodies (session/bodies.rs) count them): comments (but
/// zust's own), the `#[doc = ".."]` and `#![doc = ".."]` attributes outside `macro_rules!` definitions, the
/// whitespace at a line's end and of a line with no token, an indentation longer than KEEP_INDENT, and a run of
/// whitespace between two tokens of a line longer than KEEP_RUN (what cfg blanks out), made one space. A token
/// keeps its column unless one of these is before it on its line. Unchanged if there is nothing to take out
pub fn compact_with_spans(src: &str, spans: Option<&mut MacroSpans>) -> String {
    let s = src.as_bytes();
    let toks = crate::lexer::tokenize_shared(s);
    let n = toks.len();
    let sym = |k: usize, c: u8| k < n && toks[k].0 == 1 && s[toks[k].1] == c;
    let word = |k: usize, w: &[u8]| k < n && toks[k].0 == 0 && &s[toks[k].1..toks[k].2] == w;
    // (the doc attributes taken out, as byte ranges, and the tokens they hold)
    let close = matching(s, &toks);
    let mut skip: Vec<(usize, usize)> = vec![];
    let mut skip_tok = vec![false; n];
    let mut k = 0;
    while k < n {
        if word(k, b"macro_rules") && sym(k + 1, b'!') {
            // (a definition's tokens are what it expands to)
            let mut b = k + 2;
            while b < n && !(sym(b, b'{') || sym(b, b'(') || sym(b, b'[')) {
                b += 1;
            }
            k = if b < n && close[b] != usize::MAX { close[b] + 1 } else { n };
            continue;
        }
        if sym(k, b'#') {
            let o = if sym(k + 1, b'!') { k + 2 } else { k + 1 };
            if sym(o, b'[') && word(o + 1, b"doc") && sym(o + 2, b'=') && o + 3 < n && toks[o + 3].0 == 2 && sym(o + 4, b']') {
                skip.push((toks[k].1, toks[o + 4].2));
                for t in &mut skip_tok[k..=o + 4] {
                    *t = true;
                }
                k = o + 5;
                continue;
            }
        }
        k += 1;
    }
    let mut out = String::with_capacity(src.len() / 2);
    let mut edits: Vec<(usize, usize, usize)> = vec![];
    let mut prev = 0;
    let mut sk = 0;
    let nl = |a: usize, b: usize| memchr::memchr_iter(b'\n', &s[a..b]).count();
    let gap = |from: usize, to: usize, last: bool, out: &mut String, edits: &mut Vec<(usize, usize, usize)>, sk: &mut usize| {
        if from == to {
            return;
        }
        while *sk < skip.len() && skip[*sk].1 <= from {
            *sk += 1;
        }
        let (free, plain) = gap_kind(s, from, to, &skip, *sk);
        let lines = if free { nl(from, to) } else { 0 };
        let keep: &str = if !free {
            &src[from..to]
        } else if lines > 0 {
            // (the newlines, then the next token's indentation if it is whitespace and not long)
            let tail = &src[from + memchr::memrchr(b'\n', &s[from..to]).unwrap() + 1..to];
            if !last && tail.len() <= KEEP_INDENT && tail.bytes().all(|c| c == b' ' || c == b'\t') { tail } else { "" }
        } else if last || from == 0 {
            ""
        } else if plain && to - from <= KEEP_RUN {
            &src[from..to]
        } else {
            " "
        };
        if free && lines + keep.len() != to - from {
            let at = out.len();
            for _ in 0..lines {
                out.push('\n');
            }
            out.push_str(keep);
            edits.push((from, to, out.len() - at));
        } else {
            out.push_str(&src[from..to]);
        }
    };
    // (what is kept as it is: the tokens but the doc attributes', and zust's own comments, which are no tokens)
    let mut pieces: Vec<(usize, usize)> = toks.iter().enumerate().filter(|&(k, _)| !skip_tok[k]).map(|(_, t)| (t.1, t.2)).collect();
    let marks: Vec<(usize, usize)> = memchr::memmem::find_iter(s, b"/*zust:")
        .filter(|&at| {
            let k = toks.partition_point(|t| t.2 <= at);
            // A doc example inside another comment must not turn into
            // a standalone source location directive during compaction.
            let from = if k == 0 { 0 } else { toks[k - 1].2 };
            (k >= n || toks[k].1 > at) && find_comment(s, from, at + 2, |start, _| start == at) == at
        })
        .map(|at| (at, memchr::memmem::find(&s[at + 2..], b"*/").map_or(s.len(), |e| at + 2 + e + 2)))
        .collect();
    if !marks.is_empty() {
        pieces.extend(marks);
        pieces.sort_unstable();
    }
    for (a, z) in pieces {
        if a < prev {
            continue;
        }
        gap(prev, a, false, &mut out, &mut edits, &mut sk);
        out.push_str(&src[a..z]);
        prev = z;
    }
    gap(prev, s.len(), true, &mut out, &mut edits, &mut sk);
    if edits.is_empty() {
        return src.to_string();
    }
    debug_assert_eq!(out.matches('\n').count(), src.matches('\n').count());
    if let Some(spans) = spans {
        spans.rewrite(edits);
    }
    out
}

pub fn interface_text_with_spans(src: &str, spans: Option<&mut MacroSpans>) -> String {
    let s = src.as_bytes();
    let toks = crate::lexer::tokenize_shared(s);
    let close = matching(s, &toks);
    let n = toks.len();
    let t = |k: usize| -> &[u8] {
        if k < n {
            &s[toks[k].1..toks[k].2]
        } else {
            b""
        }
    };
    let id = |k: usize, w: &[u8]| k < n && toks[k].0 == 0 && t(k) == w;
    let sym = |k: usize, c: u8| k < n && toks[k].0 == 1 && s[toks[k].1] == c;
    // (the ranges of bodies to remove: from after the `{` to before the `}`)
    let mut cut: Vec<(usize, usize)> = vec![];
    // The context of each open brace: 0 = module (top level), 1 = non-generic impl, 2 = other (the inside is not looked at)
    let mut ctx: Vec<(usize, u8)> = vec![];
    let mut pending: u8 = 2;
    let mut k = 0;
    while k < n {
        // (pop the closed contexts)
        while let Some(&(e, _)) = ctx.last() {
            if k > e {
                ctx.pop();
            } else {
                break;
            }
        }
        let cur = ctx.last().map(|c| c.1).unwrap_or(0);
        if sym(k, b'{') {
            let e = close[k];
            if e == usize::MAX {
                break;
            }
            let c = pending;
            pending = 2;
            if c == 2 {
                // (the inside is not looked at: struct bodies, generic impls, traits, fn bodies, etc.)
                k = e + 1;
                continue;
            }
            ctx.push((e, c));
            k += 1;
            continue;
        }
        if cur == 2 {
            k += 1;
            continue;
        }
        if id(k, b"mod") && k + 2 < n && toks[k + 1].0 == 0 && sym(k + 2, b'{') {
            pending = 0;
            k += 2;
            continue;
        }
        if id(k, b"impl") && cur == 0 {
            // (`impl<..>` is generic: the inside is not looked at)
            pending = if sym(k + 1, b'<') { 2 } else { 1 };
            k += 1;
            continue;
        }
        if id(k, b"fn") && toks.get(k + 1).is_some_and(|x| x.0 == 0) {
            // (the preceding qualifiers: const fn / async fn are kept)
            let mut j = k;
            let mut keep = false;
            while j > 0 {
                j -= 1;
                let w = t(j);
                if toks[j].0 == 0 && (w == b"const" || w == b"async") {
                    keep = true;
                    break;
                }
                if !(toks[j].0 == 0 && (w == b"pub" || w == b"unsafe" || w == b"extern" || w == b"crate" || w == b"default")) && toks[j].0 != 2 && !sym(j, b'(') && !sym(j, b')') {
                    break;
                }
            }
            let mut i = k + 2;
            if sym(i, b'<') {
                keep = true;
            }
            // (the parameter list)
            while i < n && !sym(i, b'(') && !sym(i, b'{') && !sym(i, b';') {
                i += 1;
            }
            if !sym(i, b'(') || close[i] == usize::MAX {
                k = i;
                continue;
            }
            let pe = close[i];
            if (i..pe).any(|q| id(q, b"impl")) {
                keep = true;
            }
            // (the return type and where: up to the body's `{` or the declaration's `;`)
            let (q, body) = header_end(s, &toks, &close, pe + 1);
            // (an opaque return can be nested in a tuple or array)
            keep = keep || (pe + 1..q).any(|x| id(x, b"impl") || id(x, b"where"));
            if !body || close[q] == usize::MAX {
                k = q + 1;
                continue;
            }
            let be = close[q];
            if !keep && be > q + 1 {
                cut.push((toks[q].2, toks[be].1));
            }
            k = be + 1;
            continue;
        }
        k += 1;
    }
    if cut.is_empty() {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len());
    let mut last = 0;
    let mut edits = Vec::new();
    for (a, z) in cut {
        out.push_str(&src[last..a]);
        let at = out.len();
        out.push_str(" loop {} ");
        for &c in &s[a..z] {
            if c == b'\n' {
                out.push('\n');
            }
        }
        if spans.is_some() {
            edits.push((a, z, out.len() - at));
        }
        last = z;
    }
    out.push_str(&src[last..]);
    if let Some(spans) = spans {
        spans.rewrite(edits);
    }
    out
}

/// An item in a module (so that users can follow a dependency crate's interface by name)
#[derive(Debug, PartialEq, Eq)]
pub struct StubItem {
    /// The names defined (for an impl, all the names in its header: if the type or the trait is reached, the impl is reached too)
    pub names: Vec<String>,
    /// The hash of the item's text
    pub hash: crate::key::Key,
    /// All the identifiers inside
    pub idents: Vec<String>,
    /// The range of the text (bytes)
    pub start: usize,
    pub end: usize,
    /// `use` (needed for name resolution, so not removed even when unreached)
    pub is_use: bool,
    /// A trait's methods: a call `x.m()` names none of the trait, the impl or (for a number, a `Vec`, a type
    /// parameter) the type, so the method's name is what reaches them (open_trait)
    pub methods: Vec<String>,
    /// An impl whose target is no type of a crate (`impl Tr for u8`, `impl<T> Tr for T`, `impl Tr for Vec<u8>`): the
    /// trait's name. A user reaches such an impl only through the trait, and the trait, where it is not named, through
    /// its methods' names
    pub open_trait: Option<String>,
    /// The names that reach the item in the gated reach (reach_by_name), where they are not `names`: an impl's
    /// target type's (an open impl's: its trait's and the trait's arguments'), not its type parameters', lifetimes'
    /// or path prefixes'; a use's names it brings into scope
    pub keys: Option<Vec<String>>,
    /// An impl of a trait for a type of a crate: the trait's name. The impl is reached by its keys once the trait is
    /// (std's, of no dependency, or named, or one of its members)
    pub gate: Option<String>,
    /// A trait: the names of its fns and consts
    pub trait_members: Option<Vec<String>>,
    /// An impl
    pub is_impl: bool,
    /// Another crate can name it: `pub` (not `pub(crate)`), or of a kind that has no visibility (`macro_rules!`, an
    /// `extern` block, a macro call)
    pub is_pub: bool,
    /// For each of idents, whether it is written as a path somewhere (member_position: else only as a member, a
    /// definition or a binding, which names no item but a trait's member)
    pub path_idents: Vec<bool>,
    /// For each of idents, whether it is written after a `.` somewhere (`x.len()`, a method's call or a field's): a
    /// member of an inherent impl is reached by such a word or a path (StubItem::parent), not by its definition's
    /// name, `fn len(`, nor a field's, `len: usize`
    pub dot_idents: Vec<bool>,
    /// For each of idents, whether it is written outside every fn's body somewhere (in a signature, a field, a
    /// type): what is left of the item's words where its fns' bodies are left out (session/bodies.rs)
    pub sig_idents: Vec<bool>,
    /// A use's: for each of keys, the words of its own path (the segments before it and the name it is written by: `a`,
    /// `b` and `C` of `C` in `use a::{b::C, d::D as E}`). A use reached by one of its keys reads only that key's words,
    /// not the other leaves' (empty for any other item)
    pub key_paths: Vec<Vec<String>>,
    /// A member (fn, const) of an inherent impl: the impl's index. The impl's own idents are those of its header; a
    /// member is reached by its name read as a path or after a dot (`T::m`, `x.m()`; not a definition's, `fn m(`),
    /// once the impl is reached, and a pruned impl blanks the members not reached (it comes after the impl, its range
    /// inside the impl's)
    pub parent: Option<usize>,
}

/// Whether the identifier at token q is written after a `.` (not `..`): a member's use, `x.len()` / `x.len`
pub fn after_dot(s: &[u8], toks: &[(u8, usize, usize)], q: usize) -> bool {
    let t = |k: usize| toks.get(k).map_or(&b""[..], |&(_, a, e)| &s[a..e]);
    q >= 1 && t(q - 1) == b"." && !(q >= 2 && t(q - 2) == b".")
}

/// Whether the identifier toks[q] is written where it names no item: a member (`.abs()`, `.x`), a definition (`fn
/// abs`) or a binding, field or parameter (`x: u8`, `T: Copy`); a trait's member it may name
pub fn member_position(s: &[u8], toks: &[(u8, usize, usize)], q: usize) -> bool {
    let t = |k: usize| toks.get(k).map_or(&b""[..], |&(_, a, e)| &s[a..e]);
    let dot = after_dot(s, toks, q);
    let def = q >= 1 && toks[q - 1].0 == 0 && t(q - 1) == b"fn";
    // (not a trait's name before its supertraits, `trait Tr: Sized`)
    let colon = t(q + 1) == b":" && t(q + 2) != b":" && !(q >= 1 && (t(q - 1) == b":" || t(q - 1) == b"trait"));
    dot || def || colon
}

/// The first outer doc comment between two code tokens, if present. A comment's
/// contents can themselves contain text that looks like a doc comment.
fn doc_start(src: &[u8], at: usize, end: usize) -> usize {
    find_comment(src, at, end, |_, rest| {
        rest.starts_with(b"///") && !rest.starts_with(b"////")
            || rest.starts_with(b"/**") && !rest.starts_with(b"/***") && !rest.starts_with(b"/**/")
    })
}

fn find_comment(src: &[u8], mut at: usize, end: usize, matches: impl Fn(usize, &[u8]) -> bool) -> usize {
    while at < end {
        let rest = &src[at..end];
        if matches(at, rest) { return at; }
        if rest.starts_with(b"//") {
            at += rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len());
        } else if rest.starts_with(b"/*") {
            at += 2;
            let mut depth = 1;
            while at < end && depth > 0 {
                if src[at..end].starts_with(b"/*") { depth += 1; at += 2; }
                else if src[at..end].starts_with(b"*/") { depth -= 1; at += 2; }
                else { at += 1; }
            }
        } else { at += 1; }
    }
    end
}

/// The items of src (a crate's text). Inside `mod m { .. }` too (the mod itself is not made an item)
/// items as text, a line for each (for a cache: decode_items reads it back). None if a name is not one word
pub fn encode_items(items: &[StubItem]) -> Option<String> {
    let word = |w: &str| !w.is_empty() && !w.bytes().any(|c| c.is_ascii_whitespace());
    let mut out = String::with_capacity(items.len() * 64);
    let list = |out: &mut String, v: &[String]| -> Option<()> {
        for (k, w) in v.iter().enumerate() {
            if !word(w) {
                return None;
            }
            if k > 0 {
                out.push(' ');
            }
            out.push_str(w);
        }
        Some(())
    };
    for it in items {
        use std::fmt::Write;
        let _ = write!(out, "{} {} {} {:x} {}{}", it.start, it.end, u8::from(it.is_use), it.hash, u8::from(it.is_impl), u8::from(it.is_pub));
        if let Some(parent) = it.parent {
            let _ = write!(out, " p{parent}");
        }
        out.push('\t');
        list(&mut out, &it.names)?;
        out.push('\t');
        list(&mut out, &it.idents)?;
        out.push('\t');
        list(&mut out, &it.methods)?;
        out.push('\t');
        if let Some(t) = &it.open_trait {
            if !word(t) {
                return None;
            }
            out.push_str(t);
        }
        out.push('\t');
        // (each ident's: 1 a path, 2 after a dot, 4 outside every fn's body, added)
        out.extend(it.path_idents.iter().enumerate().map(|(k, &p)| (b'0' + u8::from(p) + 2 * u8::from(it.dot_idents.get(k).copied().unwrap_or(false))
            + 4 * u8::from(it.sig_idents.get(k).copied().unwrap_or(true))) as char));
        for v in [&it.keys, &it.trait_members] {
            out.push('\t');
            if let Some(v) = v {
                out.push('=');
                list(&mut out, v)?;
            }
        }
        out.push('\t');
        if let Some(g) = &it.gate {
            if !word(g) {
                return None;
            }
            out.push_str(g);
        }
        // (the key paths: each a list of words, `,` between them, after a `=` (an empty path is one too))
        out.push('\t');
        if !it.key_paths.is_empty() {
            out.push('=');
            for (k, path) in it.key_paths.iter().enumerate() {
                if k > 0 {
                    out.push(',');
                }
                if path.iter().any(|w| w.contains(',')) {
                    return None;
                }
                list(&mut out, path)?;
            }
        }
        out.push('\n');
    }
    Some(out)
}

/// What encode_items wrote (None if it is not that)
pub fn decode_items(text: &str) -> Option<Vec<StubItem>> {
    let words = |f: &str| f.split(' ').filter(|w| !w.is_empty()).map(str::to_string).collect::<Vec<_>>();
    text.lines().map(|line| {
        let mut f = line.split('\t');
        let mut head = f.next()?.split(' ');
        let start = head.next()?.parse().ok()?;
        let end = head.next()?.parse().ok()?;
        let is_use = head.next()? == "1";
        let hash = hex_key(head.next()?.as_bytes())?;
        let (is_impl, is_pub) = match head.next()? { "00" => (false, false), "01" => (false, true), "10" => (true, false), "11" => (true, true), _ => return None };
        let parent = match head.next() { Some(x) => Some(x.strip_prefix('p')?.parse().ok()?), None => None };
        let names = words(f.next()?);
        let idents = words(f.next()?);
        let methods = words(f.next()?);
        let open_trait = Some(f.next()?).filter(|t| !t.is_empty()).map(str::to_string);
        let flags = f.next()?.as_bytes();
        if flags.iter().any(|c| !(b'0'..=b'7').contains(c)) {
            return None;
        }
        let path_idents: Vec<bool> = flags.iter().map(|c| (c - b'0') & 1 != 0).collect();
        let dot_idents: Vec<bool> = flags.iter().map(|c| (c - b'0') & 2 != 0).collect();
        let sig_idents: Vec<bool> = flags.iter().map(|c| (c - b'0') & 4 != 0).collect();
        if path_idents.len() != idents.len() {
            return None;
        }
        let mut listed = || -> Option<Option<Vec<String>>> {
            let field = f.next()?;
            Some(if field.is_empty() { None } else { Some(words(field.strip_prefix('=')?)) })
        };
        let keys = listed()?;
        let trait_members = listed()?;
        let gate = Some(f.next()?).filter(|g| !g.is_empty()).map(str::to_string);
        let key_paths = match f.next()? {
            "" => vec![],
            field => field.strip_prefix('=')?.split(',').map(words).collect(),
        };
        (f.next().is_none() && head.next().is_none()).then_some(StubItem { names, hash, idents, start, end, is_use, methods, open_trait, keys, gate, trait_members, is_impl, is_pub, path_idents, dot_idents, sig_idents, key_paths, parent })
    }).collect()
}

/// decode_items' items with only their ranges, `use` flags and hashes (no names, identifiers or methods): what pruning
/// an interface by a kept reach reads. None where decode_items gives None (a line of other than ten fields, or a
/// head it does not read)
pub fn decode_item_ranges(text: &str) -> Option<Vec<StubItem>> {
    // (the lines as str::lines gives them, each split at its first tab: the tabs and the lines' ends found in one pass,
    // the items put in a vector of the lines' number. A `\r` str::lines takes off a line's end changes neither its
    // head nor its tabs)
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(memchr::memchr_iter(b'\n', b).count() + 1);
    let mut marks = memchr::memchr2_iter(b'\t', b'\n', b);
    let mut at = 0;
    while at < b.len() {
        let line = at;
        let tab = marks.next().filter(|&k| b[k] == b'\t')?;
        let mut tabs = 0;
        at = loop {
            match marks.next() {
                Some(k) if b[k] == b'\t' => tabs += 1,
                Some(k) => break k + 1,
                None => break b.len(),
            }
        };
        if tabs != 8 {
            return None;
        }
        let mut head = b[line..tab].split(|&c| c == b' ');
        let start = decimal(head.next()?)?;
        let end = decimal(head.next()?)?;
        let is_use = head.next()? == b"1";
        let hash = hex_key(head.next()?)?;
        let (is_impl, is_pub) = match head.next()? { b"00" => (false, false), b"01" => (false, true), b"10" => (true, false), b"11" => (true, true), _ => return None };
        let parent = match head.next() { Some(x) => Some(decimal(x.strip_prefix(b"p")?)?), None => None };
        if head.next().is_some() {
            return None;
        }
        out.push(StubItem { names: vec![], hash, idents: vec![], start, end, is_use, methods: vec![], open_trait: None, keys: None, gate: None, trait_members: None, is_impl, is_pub, path_idents: vec![], dot_idents: vec![], sig_idents: vec![], key_paths: vec![], parent });
    }
    Some(out)
}

/// s.parse::<usize>(): at once for 1 to 19 decimal digits (no overflow)
fn decimal(s: &[u8]) -> Option<usize> {
    if s.is_empty() || s.len() > 19 || !s.iter().all(u8::is_ascii_digit) {
        return std::str::from_utf8(s).ok()?.parse().ok();
    }
    Some(s.iter().fold(0, |v, &c| v * 10 + usize::from(c - b'0')))
}

/// Key::from_str_radix(s, 16): at once for 1 to 32 hex digits, the most a key has (no overflow), by a table of the
/// digits' values, in two halves of 64 bits
fn hex_key(s: &[u8]) -> Option<crate::key::Key> {
    const fn table() -> [u8; 256] {
        let mut t = [16u8; 256];
        let mut c = 0;
        while c < 256 {
            t[c] = match c as u8 {
                d @ b'0'..=b'9' => d - b'0',
                d @ b'a'..=b'f' => d - b'a' + 10,
                d @ b'A'..=b'F' => d - b'A' + 10,
                _ => 16,
            };
            c += 1;
        }
        t
    }
    static HEX: [u8; 256] = table();
    let slow = || crate::key::Key::from_str_radix(std::str::from_utf8(s).ok()?, 16).ok();
    if s.is_empty() || s.len() > 32 {
        return slow();
    }
    let half = |p: &[u8]| -> Option<u64> {
        let mut v = 0u64;
        let mut bad = 0u8;
        for &c in p {
            let d = HEX[usize::from(c)];
            bad |= d & 16;
            v = v << 4 | u64::from(d & 15);
        }
        (bad == 0).then_some(v)
    };
    let (hi, lo) = s.split_at(s.len().saturating_sub(16));
    match (half(hi), half(lo)) {
        (Some(h), Some(l)) => Some(crate::key::Key::from(h) << 64 | crate::key::Key::from(l)),
        _ => slow(),
    }
}

/// std's types by name, which an impl is for without being one of the crate's (`impl Tr for Vec<Foo>`: keyed by Foo)
const STD_TYS: [&[u8]; 14] = [b"Vec", b"String", b"Option", b"Result", b"Box", b"HashMap", b"HashSet", b"BTreeMap", b"BTreeSet", b"VecDeque", b"Rc", b"Arc", b"Cell", b"RefCell"];

/// The types of STD_TYS that the text defines itself, as bits: hashbrown's `pub struct HashSet`, whose impls
/// (`impl FromIterator<T> for HashSet<T, S, A>`) are for its own type, keyed by its name as any of its types' are
fn own_std_tys(s: &[u8], toks: &[Tok]) -> u16 {
    let mut m = 0u16;
    for q in 0..toks.len().saturating_sub(1) {
        if toks[q].0 == 0 && toks[q + 1].0 == 0 && matches!(&s[toks[q].1..toks[q].2], b"struct" | b"enum" | b"union")
            && let Some(i) = STD_TYS.iter().position(|w| *w == &s[toks[q + 1].1..toks[q + 1].2])
        {
            m |= 1 << i;
        }
    }
    m
}

/// w is a type of STD_TYS, std's, not one the text defines (own_std_tys)
fn std_ty(w: &[u8], own_std: u16) -> bool {
    STD_TYS.iter().position(|x| *x == w).is_some_and(|i| own_std & 1 << i == 0)
}

/// The names a `use` gives types of STD_TYS, `use std::result::Result as StdResult`: tungstenite's `impl<T, E>
/// NonBlockingResult for StdResult<T, E>` is for std's Result, an open impl, as one written with `Result` is
/// (not a type the text defines of one of these names, own_std_tys, nor a name the text defines a struct, enum,
/// union or trait of: a `pub struct R` beside a `use std::result::Result as R` of another module is its own. Not
/// `type`: an associated type of the name, an impl's `type Output = ..`, is no type an impl can be for, and an
/// alias read for one only makes the impl open, reached by its trait's methods besides its keys)
fn std_aliases<'s>(s: &'s [u8], toks: &[Tok], own_std: u16) -> Vec<&'s [u8]> {
    let t = |k: usize| -> &[u8] { &s[toks[k].1..toks[k].2] };
    let defined: Vec<&[u8]> = (0..toks.len().saturating_sub(1))
        .filter(|&q| toks[q].0 == 0 && toks[q + 1].0 == 0 && matches!(t(q), b"struct" | b"enum" | b"union" | b"trait"))
        .map(|q| t(q + 1))
        .collect();
    let mut out: Vec<&[u8]> = vec![];
    let mut q = 0;
    while q < toks.len() {
        if toks[q].0 == 0 && t(q) == b"use" {
            let mut r = q + 1;
            while r < toks.len() && !(toks[r].0 == 1 && s[toks[r].1] == b';') {
                if r + 2 < toks.len() && toks[r].0 == 0 && toks[r + 1].0 == 0 && toks[r + 2].0 == 0 && t(r + 1) == b"as"
                    && std_ty(t(r), own_std) && t(r + 2) != b"_" && !out.contains(&t(r + 2)) && !defined.contains(&t(r + 2))
                {
                    out.push(t(r + 2));
                }
                r += 1;
            }
            q = r;
        }
        q += 1;
    }
    out
}

pub fn items(src: &str) -> Vec<StubItem> {
    let s = src.as_bytes();
    let toks = crate::lexer::tokenize_shared(s);
    let close = matching(s, &toks);
    let n = toks.len();
    let t = |k: usize| -> &[u8] {
        if k < n {
            &s[toks[k].1..toks[k].2]
        } else {
            b""
        }
    };
    let id = |k: usize, w: &[u8]| k < n && toks[k].0 == 0 && t(k) == w;
    let sym = |k: usize, c: u8| k < n && toks[k].0 == 1 && s[toks[k].1] == c;
    let own_std = own_std_tys(s, &toks);
    // (read by open_impl only: an impl for an alias keeps its keys and gate, its alias's name, as any impl for a
    //  type of no crate's does)
    let std_alias = std_aliases(s, &toks, own_std);
    let mut glob_enums = crate::fxhash::FxSet::default();
    // An enum imported by glob can be reached through a call to one
    // of its unit variants. Whitespace around :: varies after expansion.
    if src.contains("enum") && (src.contains("Deref") || src.contains("pub use")) {
        for i in 3..n {
            if sym(i, b'*') && sym(i - 1, b':') && sym(i - 2, b':') && toks[i - 3].0 == 0 {
                glob_enums.insert(t(i - 3));
            }
        }
    }
    let mut out: Vec<StubItem> = vec![];
    let mut k = 0;
    while k < n {
        // (a module's closing brace)
        if sym(k, b'}') || sym(k, b';') {
            k += 1;
            continue;
        }
        // `[pub] mod m {`: look inside
        let mut j = k;
        while sym(j, b'#') && sym(j + 1, b'[') && close[j + 1] != usize::MAX {
            j = close[j + 1] + 1;
        }
        // (`pub`, not `pub(crate)` / `pub(super)`; a kind of item with no visibility counts as named by any crate)
        let visible = id(j, b"pub") && !sym(j + 1, b'(');
        if id(j, b"pub") {
            j += 1;
            if sym(j, b'(') && close[j] != usize::MAX {
                j = close[j] + 1;
            }
        }
        // (`const _: () = { impl .. }`, pin-project-lite's and derives' impls: named by all its words, as an impl)
        let anonymous = id(j, b"const") && t(j + 1) == b"_";
        let is_pub = visible || anonymous
            || !(["fn", "struct", "enum", "union", "trait", "type", "const", "static", "use", "async", "unsafe"].iter().any(|w| id(j, w.as_bytes())) && !id(j + 1, b"impl"));
        if id(j, b"mod") {
            // The lexer splits a raw module name (mod r#impl) into three
            // tokens. Its contents must be reachable by trait and type name.
            let name = if id(j + 1, b"r") && sym(j + 2, b'#') { j + 3 } else { j + 1 };
            if toks.get(name).is_some_and(|x| x.0 == 0) && sym(name + 1, b'{') {
                k = name + 2;
                continue;
            }
        }
        // The end of an item: `;` or the body's `}` (const / static / use / type go up to the `;`)
        // (`const fn` / `const unsafe fn` / `const async fn` / `const extern "C" fn` are fns)
        let const_fn = |q: usize| id(q, b"const") && (id(q + 1, b"fn") || id(q + 1, b"unsafe") || id(q + 1, b"async") || id(q + 1, b"extern"));
        // (not a const generic parameter's `const`, `trait Check<const B: bool> { .. }` (quote's runtime.rs), which
        // would take the trait and the items after it up to the next `;` for one)
        let generic_const = |q: usize| q > 0 && (sym(q - 1, b'<') || sym(q - 1, b','));
        // (nor a member of a body that opens within those tokens, `impl Table { const SHIFT: usize = 6; }` / `trait
        // T { type Out; }`: the item is the block, which ends at its `}`; read as a const it would run on to the next
        // `;`, and the item after it, taken for a part of it, would be removed with it where the type is not reached)
        // (nor a lifetime, `impl Names<'static> { .. }` (regex-automata's captures.rs), which would take the impls
        // after it up to the next `;` for one)
        let semi_kind = (j..n.min(j + 4))
            .take_while(|&q| !sym(q, b'{'))
            .filter(|&q| !(toks[q].1 > 0 && s[toks[q].1 - 1] == b'\''))
            .any(|q| id(q, b"const") && !const_fn(q) && !generic_const(q) || id(q, b"static") || id(q, b"use") || id(q, b"type"));
        // (`#![..]` (an inner attribute) is one by itself)
        if sym(k, b'#') && sym(k + 1, b'!') && sym(k + 2, b'[') && close[k + 2] != usize::MAX {
            k = close[k + 2] + 1;
            continue;
        }
        let mut e = j;
        let mut angles = 0u32;
        let mut open = None;
        while e < n {
            if sym(e, b'<') {
                angles += 1;
            } else if sym(e, b'>') && !(e > 0 && sym(e - 1, b'-')) {
                angles = angles.saturating_sub(1);
            }
            if sym(e, b';') {
                break;
            }
            // (the closing brace of the enclosing module: end just before it)
            if sym(e, b'}') {
                e = if e > k { e - 1 } else { k };
                break;
            }
            if (sym(e, b'(') || sym(e, b'[') || sym(e, b'{')) && close[e] != usize::MAX {
                let c = close[e];
                // A brace within a const argument belongs to the header.
                if sym(e, b'{') && !semi_kind && angles == 0 {
                    open = Some(e);
                    e = c;
                    if sym(e + 1, b';') {
                        e += 1;
                    }
                    break;
                }
                e = c + 1;
                continue;
            }
            e += 1;
        }
        let e = e.min(n - 1);
        // (the identifiers of the tokens from..=to but those of the ranges skip (in order), each once, and whether it is
        //  written as a path somewhere)
        let collect_but = |from: usize, to: usize, skip: &[(usize, usize)]| {
            let mut idents: Vec<String> = vec![];
            let mut path_idents: Vec<bool> = vec![];
            let mut dot_idents: Vec<bool> = vec![];
            let mut sig_idents: Vec<bool> = vec![];
            let mut at: HashMap<&[u8], usize> = HashMap::default();
            // (the fn body the tokens are in, its `{` and its `}`: a body is the first `{` after a `fn` outside
            //  parentheses, brackets and angles, before a `;`)
            let (mut body_open, mut body_end) = (usize::MAX, 0usize);
            let mut skip = skip.iter().copied().peekable();
            let mut q = from;
            while q <= to {
                while skip.next_if(|&(_, b)| b < q).is_some() {}
                if let Some(&(a, b)) = skip.peek() && a <= q {
                    q = b + 1;
                    continue;
                }
                if (body_open == usize::MAX || q > body_end) && id(q, b"fn") {
                    let mut x = q + 1;
                    let mut angles = 0u32;
                    while x <= to {
                        if sym(x, b';') {
                            break;
                        }
                        if sym(x, b'<') {
                            angles += 1;
                        } else if sym(x, b'>') && !(x > 0 && sym(x - 1, b'-')) {
                            angles = angles.saturating_sub(1);
                        }
                        if (sym(x, b'(') || sym(x, b'[')) && close[x] != usize::MAX {
                            x = close[x] + 1;
                            continue;
                        }
                        if sym(x, b'{') {
                            if angles == 0 && close[x] != usize::MAX {
                                (body_open, body_end) = (x, close[x]);
                                break;
                            }
                            if close[x] != usize::MAX {
                                x = close[x] + 1;
                                continue;
                            }
                        }
                        x += 1;
                    }
                }
                // (not a lifetime's name: `'a` names no item)
                if toks[q].0 == 0 && !(toks[q].1 > 0 && s[toks[q].1 - 1] == b'\'') {
                    // (an attribute's name, `#[must_use]`, `#![allow(..)]`, is no path: `must_use(u)` is one)
                    let attr = q >= 2 && sym(q - 1, b'[') && (sym(q - 2, b'#') || q >= 3 && sym(q - 2, b'!') && sym(q - 3, b'#'));
                    let path = !member_position(s, &toks, q) && !attr;
                    let dot = after_dot(s, &toks, q);
                    let sig = !(body_open != usize::MAX && body_open < q && q <= body_end);
                    match at.get(t(q)) {
                        Some(&x) => {
                            path_idents[x] |= path;
                            dot_idents[x] |= dot;
                            sig_idents[x] |= sig;
                        }
                        None => {
                            at.insert(t(q), idents.len());
                            idents.push(String::from_utf8_lossy(t(q)).into_owned());
                            path_idents.push(path);
                            dot_idents.push(dot);
                            sig_idents.push(sig);
                        }
                    }
                }
                q += 1;
            }
            (idents, path_idents, dot_idents, sig_idents)
        };
        let collect = |from: usize, to: usize| collect_but(from, to, &[]);
        let (mut idents, mut path_idents, mut dot_idents, mut sig_idents) = collect(k, e);
        let mut names: Vec<String> = vec![];
        let mut methods: Vec<String> = vec![];
        let mut open_trait: Option<String> = None;
        let mut keys: Option<Vec<String>> = None;
        let mut gate: Option<String> = None;
        let mut trait_members: Option<Vec<String>> = None;
        let mut key_paths: Vec<Vec<String>> = vec![];
        let mut is_impl = false;
        // (an impl of no trait)
        let mut inherent = false;
        let word = |x: usize| String::from_utf8_lossy(t(x)).into_owned();
        // (`'a`: a lifetime's name; `a::`: a path's prefix)
        let lifetime = |x: usize| toks[x].1 > 0 && s[toks[x].1 - 1] == b'\'';
        let prefix = |x: usize| t(x + 1) == b"::" || (t(x + 1) == b":" && t(x + 2) == b":");
        // (an `extern` block declares many: each fn's and static's name names the block, `libc::getpid()` reaches it)
        if let Some(o) = open.filter(|&o| (j..o).any(|q| id(q, b"extern")) && !(j..o).any(|q| id(q, b"fn") || id(q, b"impl") || id(q, b"mod"))) {
            let mut q = o;
            while q + 1 < e {
                if (id(q, b"fn") || id(q, b"static")) && toks[q + 1].0 == 0 {
                    let nm = if id(q, b"static") && id(q + 1, b"mut") { q + 2 } else { q + 1 };
                    names.push(String::from_utf8_lossy(t(nm)).into_owned());
                }
                q += 1;
            }
        }
        // (an anonymous const is named by all its words, not by the items it holds: pin-project-lite's
        //  `const _: () = { struct Projection ..; impl Fold { fn project .. } }`)
        let mut q = if names.is_empty() && !anonymous { j } else { e };
        while q < e {
            let w = t(q);
            if toks[q].0 == 0 && w == b"trait" && toks.get(q + 1).is_some_and(|x| x.0 == 0) {
                let mut members = vec![];
                for r in q + 2..e {
                    if id(r, b"fn") && toks[r + 1].0 == 0 {
                        methods.push(String::from_utf8_lossy(t(r + 1)).into_owned());
                    }
                    // (not its types: `X::Item` of a type X is no path, `<X as Tr>::Item` names the trait)
                    if (id(r, b"fn") || id(r, b"const")) && toks[r + 1].0 == 0 && !id(r + 1, b"fn") {
                        members.push(word(r + 1));
                    }
                }
                trait_members = Some(members);
            }
            if toks[q].0 == 0 && matches!(w, b"fn" | b"struct" | b"enum" | b"union" | b"trait" | b"type" | b"const" | b"static") && toks.get(q + 1).is_some_and(|x| x.0 == 0) {
                let nm = if w == b"static" && id(q + 1, b"mut") { q + 2 } else { q + 1 };
                if !(w == b"const" && const_fn(q)) {
                    names.push(String::from_utf8_lossy(t(nm)).into_owned());
                    if w == b"enum" && glob_enums.contains(t(nm)) && let Some(o) = open {
                        let mut pos = o + 1;
                        while pos < e {
                            if sym(pos, b'#') && sym(pos + 1, b'[') && close[pos + 1] < e {
                                pos = close[pos + 1] + 1;
                                continue;
                            }
                            if toks[pos].0 == 0 && t(pos)[0].is_ascii_lowercase() && (sym(pos + 1, b',') || sym(pos + 1, b'}')) {
                                names.push(word(pos));
                            }
                            while pos < e && !sym(pos, b',') {
                                if matches!(t(pos), b"{" | b"(" | b"[") && close[pos] < e {
                                    pos = close[pos];
                                }
                                pos += 1;
                            }
                            pos += 1;
                        }
                    }
                    break;
                }
            }
            if toks[q].0 == 0 && w == b"use" {
                // (a use: all the names in it)
                let mut r = q + 1;
                while r <= e {
                    if toks[r].0 == 0 {
                        names.push(String::from_utf8_lossy(t(r)).into_owned());
                    }
                    r += 1;
                }
                // (its keys: the names it brings into scope, each leaf's, `as` its new name, `{self}` its prefix's)
                let mut leaves = vec![];
                let mut groups: Vec<Option<String>> = vec![];
                let mut last: Option<String> = None;
                // (the path's segments so far, and their count at each open `{`: a `,` goes back to it)
                let mut segs: Vec<String> = vec![];
                let mut bases: Vec<usize> = vec![];
                let mut r = q + 1;
                // (a glob, `*` and the path's first segment: `*super`, `*num_traits`)
                let mut first = q + 1;
                while first < e && toks[first].0 != 0 {
                    first += 1;
                }
                let glob = format!("*{}", String::from_utf8_lossy(t(first)));
                while r <= e {
                    if sym(r, b'*') {
                        leaves.push(glob.clone());
                        key_paths.push(segs.clone());
                    } else if sym(r, b'{') {
                        groups.push(last.take());
                        bases.push(segs.len());
                    } else if sym(r, b'}') {
                        groups.pop();
                        segs.truncate(bases.pop().unwrap_or(0));
                    } else if sym(r, b',') {
                        segs.truncate(bases.last().copied().unwrap_or(0));
                    } else if toks[r].0 == 0 && !id(r, b"as") {
                        if prefix(r) {
                            last = Some(word(r));
                            segs.push(word(r));
                        } else if id(r + 1, b"as") {
                            if toks.get(r + 2).is_some_and(|x| x.0 == 0) && t(r + 2) != b"_" {
                                leaves.push(word(r + 2));
                                key_paths.push(segs.iter().cloned().chain([word(r), word(r + 2)]).collect());
                            }
                            r += 2;
                        } else if id(r, b"self") {
                            if let Some(Some(m)) = groups.last() {
                                leaves.push(m.clone());
                                key_paths.push(segs.clone());
                            }
                        } else {
                            leaves.push(word(r));
                            key_paths.push(segs.iter().cloned().chain([word(r)]).collect());
                        }
                    }
                    r += 1;
                }
                keys = Some(leaves);
                break;
            }
            if toks[q].0 == 0 && w == b"impl" {
                is_impl = true;
                // (an impl: the names of the trait and type in its header. Inside `impl<..>`, from `where` on, primitive types and keywords are
                //  not counted: so that `impl FromHex for [u8; 4]` is not reached from every crate that writes `u8`)
                let mut r = q + 1;
                // (the impl's own type parameters: a target that is one is no type of a crate)
                let mut params: Vec<&[u8]> = vec![];
                if sym(r, b'<') {
                    let mut d = 0i32;
                    while r <= e {
                        // (`T`, and the `N` of `const N: usize`)
                        let first = |x: usize| x > 0 && (sym(x - 1, b'<') || sym(x - 1, b','));
                        if d == 1 && toks[r].0 == 0 && t(r) != b"const" && (first(r) || (id(r - 1, b"const") && first(r - 1))) {
                            params.push(t(r));
                        }
                        if sym(r, b'<') {
                            d += 1;
                        } else if sym(r, b'>') && !(r > 0 && sym(r - 1, b'-')) {
                            d -= 1;
                            if d == 0 {
                                r += 1;
                                break;
                            }
                        }
                        r += 1;
                    }
                }
                // (for a trait impl whose target is a std type (`Vec<u8>` / `[u8; 4]` etc.), only the trait's name)
                let header_end = open.unwrap_or(e);
                let header_start = r;
                let mut scan = r;
                while scan < header_end && !id(scan, b"for") {
                    scan = if sym(scan, b'{') && close[scan] != usize::MAX { close[scan] + 1 } else { scan + 1 };
                }
                let has_for = scan < header_end;
                inherent = !has_for;
                let mut after_for = false;
                let mut tr_names: Vec<String> = vec![];
                let mut ty_names: Vec<String> = vec![];
                // (the target's names less its path's prefixes and std's types' aliases, which open_impl reads:
                //  `impl<T, E> Tr for std::result::Result<T, E>` and `impl<T, E> Tr for StdResult<T, E>` are as open
                //  as `impl<T, E> Tr for Result<T, E>`, reached by the trait's methods)
                let mut ty_heads: Vec<&[u8]> = vec![];
                while r < header_end && !id(r, b"where") {
                    if sym(r, b'{') && close[r] != usize::MAX {
                        r = close[r] + 1;
                        continue;
                    }
                    if id(r, b"for") {
                        after_for = true;
                    } else if toks[r].0 == 0 {
                        let x = t(r);
                        let std_ty = std_ty(x, own_std);
                        let skip = crate::types::Ty::prim(&String::from_utf8_lossy(x)).is_some()
                            || matches!(x, b"str" | b"dyn" | b"mut" | b"const" | b"unsafe" | b"crate" | b"self" | b"super" | b"Self" | b"true" | b"false")
                            || (after_for && std_ty);
                        if !skip {
                            let w = String::from_utf8_lossy(x).into_owned();
                            if has_for && !after_for {
                                tr_names.push(w);
                            } else {
                                if !prefix(r) && !std_alias.contains(&x) {
                                    ty_heads.push(x);
                                }
                                ty_names.push(w);
                            }
                        }
                    }
                    r += 1;
                }
                let open_impl = has_for && ty_heads.iter().all(|n| params.contains(n));
                // (its keys: those of the trait's name, its arguments and the target type, not of the impl's type
                //  parameters, lifetimes, path prefixes or associated types' bindings, `Item = u8`. An impl of a trait
                //  for a type of a crate is reached by the type's names, gated by the trait; one for no crate's type by
                //  the trait's and its arguments'; an inherent impl by its type's)
                let mut tr_key: Option<String> = None;
                let mut tr_args: Vec<String> = vec![];
                let mut self_keys: Vec<String> = vec![];
                let mut depth = 0i32;
                let mut after = false;
                let mut x = header_start;
                while x < header_end && !id(x, b"where") {
                    if sym(x, b'{') && close[x] != usize::MAX {
                        x = close[x] + 1;
                        continue;
                    }
                    if id(x, b"for") && depth == 0 {
                        after = true;
                    } else if sym(x, b'<') || sym(x, b'(') || sym(x, b'[') {
                        depth += 1;
                    } else if (sym(x, b'>') && !sym(x - 1, b'-')) || sym(x, b')') || sym(x, b']') {
                        depth -= 1;
                    } else if toks[x].0 == 0 {
                        let w = t(x);
                        let std_ty = std_ty(w, own_std);
                        let skip = crate::types::Ty::prim(&String::from_utf8_lossy(w)).is_some()
                            || matches!(w, b"str" | b"dyn" | b"mut" | b"const" | b"unsafe" | b"crate" | b"self" | b"super" | b"Self" | b"true" | b"false" | b"fn" | b"impl" | b"extern")
                            || params.contains(&w) || lifetime(x) || prefix(x) || t(x + 1) == b"=" || (after && std_ty);
                        if !skip {
                            if has_for && !after {
                                if depth == 0 { tr_key = Some(word(x)) } else { tr_args.push(word(x)) }
                            } else {
                                self_keys.push(word(x));
                            }
                        }
                    }
                    x += 1;
                }
                // (the trait's name, not its arguments': `impl<T> UnwrapThrowExt<T> for Option<T>`'s is `UnwrapThrowExt`)
                if open_impl {
                    open_trait = tr_key.clone().or_else(|| tr_names.last().cloned());
                }
                // (an impl it does not read so (`for` within the trait's arguments only): reached by all its names)
                if has_for == after && depth == 0 {
                    match tr_key {
                        Some(tr) if !self_keys.is_empty() => {
                            keys = Some(self_keys);
                            gate = Some(tr);
                        }
                        Some(tr) => {
                            tr_args.insert(0, tr);
                            keys = Some(tr_args);
                        }
                        None if !has_for => keys = Some(self_keys),
                        None => {}
                    }
                }
                names.extend(tr_names);
                names.extend(ty_names);
                if names.is_empty() {
                    names.push("impl".to_string());
                }
                break;
            }
            q += 1;
        }
        if names.is_empty() {
            names = match anonymous.then(|| anonymous_targets(s, &toks, &close, j, e, own_std)).flatten() {
                Some(v) => v,
                None => idents.iter().filter(|w| !matches!(w.as_str(), "where" | "impl" | "fn" | "let" | "for" | "self" | "Self" | "mut" | "pub" | "crate" | "const" | "struct" | "trait" | "unsafe" | "allow" | "doc" | "inline")).cloned().collect(),
            };
        }
        let mut h = crate::key::KeyHasher::new();
        let start = doc_start(s, k.checked_sub(1).map_or(0, |prev| toks[prev].2), toks[k].1);
        h.add(&src[start..toks[e].2]);
        let is_use = (j..e.min(j + 3)).any(|q| id(q, b"use"));
        // (an inherent impl's members, each an item of its own after it: None where one is not a fn or a const by
        //  its name)
        let members = match open {
            Some(o) if inherent && !anonymous && close[o] != usize::MAX && close[o] <= e => impl_members(s, &toks, &close, o),
            _ => None,
        };
        if members.is_some() {
            (idents, path_idents, dot_idents, sig_idents) = collect(k, open.unwrap());
        }
        // (a trait's provided fns, each an item of its own after it too: the trait's own idents are those of the rest.
        //  A check reaches one by its name, read anywhere (reach_by_name); a build with the trait)
        let members = match open {
            Some(o) if members.is_none() && trait_members.is_some() && !anonymous && !is_impl && close[o] != usize::MAX && close[o] <= e => {
                trait_provided(s, &toks, &close, o).filter(|m| !m.is_empty()).map(|m| {
                    let ranges: Vec<(usize, usize)> = m.iter().map(|&(m0, me, _, _)| (m0, me)).collect();
                    (idents, path_idents, dot_idents, sig_idents) = collect_but(k, e, &ranges);
                    m.into_iter().map(|(m0, me, name, _)| (m0, me, name, is_pub)).collect()
                })
            }
            _ => members,
        };
        let parent = out.len();
        out.push(StubItem { names, hash: h.finish(), idents, start, end: toks[e].2, is_use, methods, open_trait, keys, gate, trait_members, is_impl, is_pub, path_idents, dot_idents, sig_idents, key_paths, parent: None });
        for (m0, me, name, vis) in members.into_iter().flatten() {
            let (idents, path_idents, dot_idents, sig_idents) = collect(m0, me);
            let mut h = crate::key::KeyHasher::new();
            let start = toks[m0].1;
            h.add(&src[start..toks[me].2]);
            out.push(StubItem {
                names: vec![name], hash: h.finish(), idents, start, end: toks[me].2, is_use: false, methods: vec![], open_trait: None, keys: None, gate: None,
                trait_members: None, is_impl: false, is_pub: vis, path_idents, dot_idents, sig_idents, key_paths: vec![], parent: Some(parent),
            });
        }
        k = e + 1;
    }
    out
}

/// The names of an anonymous const from token `from` to `to`, `const _: () = { .. }`: those of the types its impls are
/// for, as a trait impl's keys are, not of the items it defines (which nothing outside it names), so that pin-project-lite's
/// `const _: () = { struct Projection ..; impl<St> Unpin for Fold<St> where St: Stream {} }` is reached by `Fold`, not by
/// each `Stream` or `where`. None where it holds no impl, or what is used unnamed (a static, an exported fn)
fn anonymous_targets(s: &[u8], toks: &[Tok], close: &[usize], from: usize, to: usize, own_std: u16) -> Option<Vec<String>> {
    let n = toks.len();
    let to = to.min(n.checked_sub(1)?);
    let t = |k: usize| -> &[u8] { if k < n { &s[toks[k].1..toks[k].2] } else { b"" } };
    let id = |k: usize, w: &[u8]| k < n && toks[k].0 == 0 && t(k) == w;
    let sym = |k: usize, c: u8| k < n && toks[k].0 == 1 && s[toks[k].1] == c;
    let lifetime = |x: usize| toks[x].1 > 0 && s[toks[x].1 - 1] == b'\'';
    let prefix = |x: usize| t(x + 1) == b"::" || (t(x + 1) == b":" && t(x + 2) == b":");
    let mut local: Vec<&[u8]> = vec![];
    // (the names it imports from core, alloc or std, `use core::arch::x86_64::{__m128i, ..};`: as std's types, an impl
    //  for one is named by its trait, zerocopy's `impl FromBytes for __m128i`)
    let mut imported_std: Vec<&[u8]> = vec![];
    for q in from..=to {
        if id(q, b"use") && matches!(t(q + 1), b"core" | b"alloc" | b"std") {
            let mut r = q + 1;
            while r <= to && !sym(r, b';') {
                if toks[r].0 == 0 {
                    imported_std.push(t(r));
                }
                r += 1;
            }
        }
        // (not `'static`)
        if toks[q].0 != 0 || lifetime(q) {
            continue;
        }
        if matches!(t(q), b"static" | b"no_mangle" | b"export_name" | b"link_section" | b"used" | b"ctor" | b"dtor" | b"global_asm" | b"naked") {
            return None;
        }
        if matches!(t(q), b"struct" | b"enum" | b"union" | b"trait" | b"type" | b"fn" | b"mod") && q + 1 <= to && toks[q + 1].0 == 0 {
            local.push(t(q + 1));
        }
    }
    let mut names: Vec<String> = vec![];
    let mut impls = 0;
    let mut q = from;
    while q <= to {
        if !id(q, b"impl") {
            q += 1;
            continue;
        }
        impls += 1;
        let mut r = q + 1;
        let mut params: Vec<&[u8]> = vec![];
        if sym(r, b'<') {
            let mut d = 0i32;
            while r <= to {
                let first = |x: usize| x > 0 && (sym(x - 1, b'<') || sym(x - 1, b','));
                if d == 1 && toks[r].0 == 0 && t(r) != b"const" && (first(r) || (id(r - 1, b"const") && first(r - 1))) {
                    params.push(t(r));
                }
                if sym(r, b'<') {
                    d += 1;
                } else if sym(r, b'>') && !sym(r - 1, b'-') {
                    d -= 1;
                    if d == 0 {
                        r += 1;
                        break;
                    }
                }
                r += 1;
            }
        }
        let (mut tr_key, mut tr_args, mut self_keys): (Option<&[u8]>, Vec<&[u8]>, Vec<&[u8]>) = (None, vec![], vec![]);
        let (mut depth, mut after) = (0i32, false);
        while r <= to && !(depth == 0 && (sym(r, b'{') || sym(r, b';'))) && !id(r, b"where") {
            if sym(r, b'{') && close[r] != usize::MAX {
                r = close[r] + 1;
                continue;
            }
            if id(r, b"for") && depth == 0 {
                after = true;
            } else if sym(r, b'<') || sym(r, b'(') || sym(r, b'[') {
                depth += 1;
            } else if (sym(r, b'>') && !sym(r - 1, b'-')) || sym(r, b')') || sym(r, b']') {
                depth -= 1;
            } else if toks[r].0 == 0 {
                let w = t(r);
                let std_ty = std_ty(w, own_std);
                let skip = crate::types::Ty::prim(&String::from_utf8_lossy(w)).is_some()
                    || matches!(w, b"str" | b"dyn" | b"mut" | b"const" | b"unsafe" | b"crate" | b"self" | b"super" | b"Self" | b"true" | b"false" | b"fn" | b"impl" | b"extern")
                    || params.contains(&w) || lifetime(r) || prefix(r) || t(r + 1) == b"=" || (after && (std_ty || imported_std.contains(&w)));
                if !skip {
                    if !after && depth == 0 {
                        tr_key = Some(w);
                    } else if !after {
                        tr_args.push(w);
                    } else {
                        self_keys.push(w);
                    }
                }
            }
            r += 1;
        }
        // (an inherent impl's words are its type's, read before any `for`)
        let keys: Vec<&[u8]> = match (after, tr_key) {
            (false, Some(ty)) => std::iter::once(ty).chain(tr_args).collect(),
            (false, None) => tr_args,
            (true, _) if !self_keys.is_empty() => self_keys,
            (true, tr) => tr.into_iter().chain(tr_args).collect(),
        };
        for w in keys {
            if !local.contains(&w) && !names.iter().any(|x| x.as_bytes() == w) {
                names.push(String::from_utf8_lossy(w).into_owned());
            }
        }
        q = r.max(q + 1);
    }
    (impls > 0 && !names.is_empty()).then_some(names)
}

/// The provided fns of the trait whose body opens at token o (those with a body): each one's first and last token, its
/// name, and false. None where a member is no fn, type or const (a macro call)
fn trait_provided(s: &[u8], toks: &[Tok], close: &[usize], o: usize) -> Option<Vec<(usize, usize, String, bool)>> {
    let n = toks.len();
    let t = |k: usize| -> &[u8] { if k < n { &s[toks[k].1..toks[k].2] } else { b"" } };
    let id = |k: usize, w: &[u8]| k < n && toks[k].0 == 0 && t(k) == w;
    let sym = |k: usize, c: u8| k < n && toks[k].0 == 1 && s[toks[k].1] == c;
    let c = close[o];
    let mut out = vec![];
    let mut q = o + 1;
    while q < c {
        if sym(q, b';') {
            q += 1;
            continue;
        }
        let m0 = q;
        let mut r = q;
        while sym(r, b'#') && sym(r + 1, b'[') && close[r + 1] != usize::MAX && close[r + 1] < c {
            r = close[r + 1] + 1;
        }
        // (`const fn`, `unsafe fn`, `async fn`, `extern "C" fn`, `default fn`)
        let mut f = r;
        while f < c && (id(f, b"const") || id(f, b"async") || id(f, b"unsafe") || id(f, b"extern") || id(f, b"default") || toks[f].0 == 2) && !id(f, b"fn") {
            if id(f, b"const") && !(id(f + 1, b"fn") || id(f + 1, b"unsafe") || id(f + 1, b"async") || id(f + 1, b"extern")) {
                break;
            }
            f += 1;
        }
        let is_fn = id(f, b"fn");
        if !(is_fn || id(f, b"const") || id(f, b"type")) || f + 1 >= c || toks[f + 1].0 != 0 {
            return None;
        }
        // (up to its `;`, or a fn's body's `}`: a type's bounds and a const's value may hold braces)
        let mut x = f + 2;
        let mut angles = 0u32;
        let mut end = None;
        while x < c {
            if sym(x, b'<') {
                angles += 1;
            } else if sym(x, b'>') && !sym(x - 1, b'-') {
                angles = angles.saturating_sub(1);
            }
            if sym(x, b';') {
                end = Some((x, false));
                break;
            }
            if (sym(x, b'(') || sym(x, b'[') || sym(x, b'{')) && close[x] != usize::MAX && close[x] < c {
                if sym(x, b'{') && is_fn && angles == 0 {
                    end = Some((close[x], true));
                    break;
                }
                x = close[x] + 1;
                continue;
            }
            x += 1;
        }
        let (me, body) = end?;
        if body {
            out.push((m0, me, String::from_utf8_lossy(t(f + 1)).into_owned(), false));
        }
        q = me + 1;
    }
    Some(out)
}

/// The members of the inherent impl whose body opens at token o: each one's first and last token, its name and whether
/// it is `pub` (not `pub(crate)`). None where one is not a fn or a const (a macro call, a type), or has no name
fn impl_members(s: &[u8], toks: &[Tok], close: &[usize], o: usize) -> Option<Vec<(usize, usize, String, bool)>> {
    let n = toks.len();
    let t = |k: usize| -> &[u8] { if k < n { &s[toks[k].1..toks[k].2] } else { b"" } };
    let id = |k: usize, w: &[u8]| k < n && toks[k].0 == 0 && t(k) == w;
    let sym = |k: usize, c: u8| k < n && toks[k].0 == 1 && s[toks[k].1] == c;
    let c = close[o];
    let mut out = vec![];
    let mut q = o + 1;
    while q < c {
        if sym(q, b';') {
            q += 1;
            continue;
        }
        let m0 = q;
        let mut r = q;
        while sym(r, b'#') && sym(r + 1, b'[') && close[r + 1] != usize::MAX && close[r + 1] < c {
            r = close[r + 1] + 1;
        }
        let vis = id(r, b"pub") && !sym(r + 1, b'(');
        if id(r, b"pub") {
            r += 1;
            if sym(r, b'(') && close[r] != usize::MAX {
                r = close[r] + 1;
            }
        }
        // (`const NAME: T = ..;` up to its `;`; a fn (`const fn`, `unsafe fn`, `extern "C" fn` too) up to its body's
        //  `}`)
        let mut f = r;
        while f < c && (id(f, b"const") || id(f, b"async") || id(f, b"unsafe") || id(f, b"extern") || id(f, b"default") || toks[f].0 == 2) && !id(f, b"fn") {
            if id(f, b"const") && !(id(f + 1, b"fn") || id(f + 1, b"unsafe") || id(f + 1, b"async") || id(f + 1, b"extern")) {
                break;
            }
            f += 1;
        }
        let is_const = id(f, b"const");
        if !(is_const || id(f, b"fn")) || f + 1 >= c || toks[f + 1].0 != 0 {
            return None;
        }
        let name = String::from_utf8_lossy(t(f + 1)).into_owned();
        let mut x = f + 2;
        let mut angles = 0u32;
        let mut end = None;
        while x < c {
            if sym(x, b'<') {
                angles += 1;
            } else if sym(x, b'>') && !sym(x - 1, b'-') {
                angles = angles.saturating_sub(1);
            }
            if sym(x, b';') {
                end = Some(x);
                break;
            }
            if (sym(x, b'(') || sym(x, b'[') || sym(x, b'{')) && close[x] != usize::MAX && close[x] < c {
                if sym(x, b'{') && !is_const && angles == 0 {
                    end = Some(close[x]);
                    break;
                }
                x = close[x] + 1;
                continue;
            }
            x += 1;
        }
        let me = end?;
        out.push((m0, me, name, vis));
        q = me + 1;
    }
    Some(out)
}

/// Calling an integer literal fails whenever the compiler reaches a dropped body, independent of names in scope.
pub const DROPPED_BODY: &str = "0u8()";

/// A fn of an interface text: its place, the (0-based) line of its `fn` and its number among the fns on that line
/// (macro output puts many on one line), the byte offset of its `fn`, and its body if it has one: the byte range of
/// the body's inside and whether it may be dropped
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FnAt {
    pub line: u32,
    pub ord: u32,
    pub at: usize,
    pub body: Option<(usize, usize, bool)>,
}

/// The fns of an interface text (FnAt), in the text's order. A fn in a fn's body is not one (prep moves it out of the
/// body); nor is one in a `macro_rules!`
fn body_places(s: &[u8], toks: &[Tok], close: &[usize]) -> Vec<FnAt> {
    let n = toks.len();
    let word = |k: usize| if toks[k].0 == 0 { &s[toks[k].1..toks[k].2] } else { &b""[..] };
    let punct = |k: usize| if toks[k].0 == 1 { s[toks[k].1] } else { 0 };
    let mut out = vec![];
    let (mut line, mut at, mut ordinal) = (0u32, 0usize, 0u32);
    // (the impls the walk is in: where each one's body ends, and whether it forwards to the referent: `impl .. for &T`,
    // `for &mut T`, `for Box<T>`, whose `(**self).m(..)` zust reads to resolve calls through references)
    let mut impls: Vec<(usize, bool)> = vec![];
    let mut k = 0;
    while k < n {
        while impls.last().is_some_and(|&(end, _)| k > end) {
            impls.pop();
        }
        if word(k) == b"macro_rules" && k + 2 < n && punct(k + 1) == b'!' {
            // (`macro_rules! name { .. }`)
            let mut j = k + 2;
            while j < n && !matches!(punct(j), b'{' | b'(' | b'[') {
                j += 1;
            }
            k = if j < n && close[j] != usize::MAX { close[j] + 1 } else { j };
            continue;
        }
        if word(k) == b"impl" {
            // (an impl's header: up to its `{`; none at a `;` (`-> impl Trait;`))
            let (j, body) = header_end(s, toks, close, k + 1);
            if body && close[j] != usize::MAX {
                let head: Vec<u8> = s[toks[k].2..toks[j].1].iter().copied().filter(|c| !c.is_ascii_whitespace()).collect();
                let fwd = head.windows(4).any(|w| w == b"for&") || head.windows(7).any(|w| w == b"forBox<");
                impls.push((close[j], fwd));
                k = j + 1;
                continue;
            }
            k += 1;
            continue;
        }
        // (a fn item: `fn` and its name; `fn(u8)` is a type)
        if !(word(k) == b"fn" && k + 1 < n && toks[k + 1].0 == 0) {
            k += 1;
            continue;
        }
        let nl = s[at..toks[k].1].iter().filter(|&&c| c == b'\n').count() as u32;
        if nl > 0 {
            ordinal = 0;
        }
        line += nl;
        at = toks[k].1;
        let me = ordinal;
        ordinal += 1;
        // (a `const fn`'s body is evaluated at compile time: its qualifiers are the words before `fn`)
        let mut b = k;
        let mut is_const = false;
        while b > 0 {
            b -= 1;
            match word(b) {
                b"const" => is_const = true,
                b"unsafe" | b"async" | b"extern" | b"default" => {}
                _ if toks[b].0 == 2 => {}
                _ => break,
            }
        }
        // (the body: the first `{` past the parameters and the brackets, or none at a `;`)
        let (j, body) = header_end(s, toks, close, k + 1);
        match body.then_some(j) {
            Some(q) if close[q] != usize::MAX => {
                // (`-> impl Trait`, also in a tuple or an argument (`Option<(u8, Bomb<impl FnOnce()>)>`): the opaque
                // type is the body's)
                let opaque = (k + 1..q).any(|x| word(x) == b"impl");
                let fwd = impls.last().is_some_and(|&(_, f)| f);
                out.push(FnAt { line, ord: me, at: toks[k].1, body: Some((toks[q].2, toks[close[q]].1, !is_const && !opaque && !fwd && close[q] > q + 1)) });
                // (the lines inside the body are counted at the next fn)
                k = close[q] + 1;
            }
            _ => {
                out.push(FnAt { line, ord: me, at: toks[k].1, body: None });
                k = j.max(k + 1);
            }
        }
    }
    out
}

/// The interface text src with the bodies of the fns whose place `drop` takes replaced by DROPPED_BODY, their
/// newlines kept (the lines of what follows do not move). Kept whatever `drop` says: the bodies of `const fn`s, of fns
/// returning `impl Trait`, and of the fns of forwarding impls (body_places). (text, number of bodies dropped)
pub fn drop_bodies_with_spans(src: &str, drop: &dyn Fn(u32, u32) -> bool, spans: Option<&mut MacroSpans>) -> (String, usize) {
    drop_bodies_at(src, &fn_bodies(src), drop, spans)
}

/// The fns of an interface text, as drop_bodies_with_spans reads them (FnAt)
pub type FnBodies = Vec<FnAt>;

pub fn fn_bodies(src: &str) -> FnBodies {
    let s = src.as_bytes();
    let toks = crate::lexer::tokenize(s);
    let close = matching(s, &toks);
    body_places(s, &toks, &close)
}

/// FnBodies as bytes (a dependency's text is the same from one build to the next: what it reads is kept)
pub fn fn_bodies_bytes(b: &FnBodies) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + b.len() * 21);
    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    for f in b {
        let (a, z, may) = f.body.unwrap_or((0, 0, false));
        for x in [f.line, f.ord, f.at as u32, a as u32, z as u32] {
            out.extend_from_slice(&x.to_le_bytes());
        }
        out.push(f.body.is_some() as u8 | (may as u8) << 1);
    }
    out
}

pub fn fn_bodies_of(b: &[u8]) -> Option<FnBodies> {
    let n = u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as usize;
    let rows = b.get(4..)?;
    if rows.len() != n * 21 {
        return None;
    }
    let word = |r: &[u8], k: usize| u32::from_le_bytes(r[k * 4..k * 4 + 4].try_into().unwrap());
    Some(rows.chunks_exact(21).map(|r| FnAt {
        line: word(r, 0),
        ord: word(r, 1),
        at: word(r, 2) as usize,
        body: (r[20] & 1 != 0).then(|| (word(r, 3) as usize, word(r, 4) as usize, r[20] & 2 != 0)),
    }).collect())
}

/// The fns of an interface text (fn_bodies) still in it once the items `cuts` takes are pruned out (prune_cuts), at
/// their byte offsets in the pruned text (prune_at): each keeps its place in the whole text, so that a place stands
/// for the same fn whatever pruning reads. A body a cut is in is not dropped
pub fn fns_after_prune(fns: &[FnAt], src: &str, cuts: &[(usize, usize)]) -> FnBodies {
    if cuts.is_empty() {
        return fns.to_vec();
    }
    let b = src.as_bytes();
    // (each cut's start and the bytes it and the cuts before it take out, its newlines being kept)
    let mut gone = Vec::with_capacity(cuts.len());
    let mut sum = 0usize;
    for &(s, e) in cuts {
        sum += (e - s) - crate::newlines::count(&b[s..e]);
        gone.push(sum);
    }
    // (the bytes taken out before offset x, and whether x is inside a cut)
    let before = |x: usize| -> (usize, bool) {
        let k = cuts.partition_point(|&(s, _)| s <= x);
        if k == 0 {
            return (0, false);
        }
        let (_, e) = cuts[k - 1];
        if x < e { (0, true) } else { (gone[k - 1], false) }
    };
    let mut out = Vec::with_capacity(fns.len());
    for f in fns {
        let (d, cut) = before(f.at);
        if cut {
            continue;
        }
        let body = f.body.map(|(a, z, may)| {
            let (da, _) = before(a);
            let (dz, cz) = before(z);
            (a - da, z - dz, may && !cz && da == dz)
        });
        out.push(FnAt { at: f.at - d, body, ..*f });
    }
    out
}

/// drop_bodies_with_spans, with the text's bodies read (fn_bodies)
pub fn drop_bodies_at(src: &str, bodies: &[FnAt], drop: &dyn Fn(u32, u32) -> bool, spans: Option<&mut MacroSpans>) -> (String, usize) {
    let (out, edits) = drop_bodies_edits(src, bodies, drop);
    let n = edits.len();
    if let (Some(spans), false) = (spans, edits.is_empty()) {
        spans.rewrite(edits);
    }
    (out, n)
}

/// drop_bodies_at's text, and its edits for the spans (MacroSpans::rewrite): none when it leaves out no body
pub fn drop_bodies_edits(src: &str, bodies: &[FnAt], drop: &dyn Fn(u32, u32) -> bool) -> (String, Vec<(usize, usize, usize)>) {
    let s = src.as_bytes();
    let cut: Vec<(usize, usize)> = bodies.iter().filter_map(|f| match f.body {
        Some((a, z, true)) if drop(f.line, f.ord) => Some((a, z)),
        _ => None,
    }).collect();
    if cut.is_empty() {
        return (src.to_string(), vec![]);
    }
    let mut out = String::with_capacity(src.len());
    let mut last = 0;
    let mut edits = Vec::with_capacity(cut.len());
    for &(a, z) in &cut {
        out.push_str(&src[last..a]);
        let st = out.len();
        out.push(' ');
        out.push_str(DROPPED_BODY);
        out.push(' ');
        for _ in 0..crate::newlines::count(&s[a..z]) {
            out.push('\n');
        }
        edits.push((a, z, out.len() - st));
        last = z;
    }
    out.push_str(&src[last..]);
    (out, edits)
}

/// Blanks out the items of src whose keep[k] is false (and that are not `use`) (newlines are kept)
pub fn prune(src: &str, its: &[StubItem], keep: &[bool]) -> String {
    prune_with_spans(src, its, keep, None)
}

pub fn prune_with_spans(src: &str, its: &[StubItem], keep: &[bool], spans: Option<&mut MacroSpans>) -> String {
    prune_at(src, &prune_cuts(its, keep), spans)
}

/// The byte ranges prune_with_spans takes out: the items `keep` does not keep (not `use`s, nor items in one taken out)
pub fn prune_cuts(its: &[StubItem], keep: &[bool]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut last = 0;
    for (k, it) in its.iter().enumerate() {
        if it.start < last || it.is_use {
            continue;
        }
        if keep.get(k).copied().unwrap_or(true) {
            // Only an inherent impl and a trait can have their members
            // split out below the parent. An inherent impl with every
            // member removed contributes nothing to a caller. Keep the
            // complete line range for diagnostics, as for other cuts.
            let empty = it.is_impl && its.get(k + 1).is_some_and(|m| m.parent == Some(k))
                && its[k + 1..].iter().take_while(|m| m.parent == Some(k))
                    .enumerate().all(|(i, _)| keep.get(k + 1 + i) == Some(&false));
            if !empty {
                continue;
            }
        }
        out.push((it.start, it.end));
        last = it.end;
    }
    out
}

/// src with the byte ranges `cuts` takes (prune_cuts) taken out, their newlines kept
pub fn prune_at(src: &str, cuts: &[(usize, usize)], spans: Option<&mut MacroSpans>) -> String {
    let (out, edits) = prune_edits(src, cuts);
    if let Some(spans) = spans {
        spans.rewrite(edits);
    }
    out
}

/// prune_at's text, and its edits for the spans (MacroSpans::rewrite)
pub fn prune_edits(src: &str, cuts: &[(usize, usize)]) -> (String, Vec<(usize, usize, usize)>) {
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut last = 0;
    let mut edits = Vec::with_capacity(cuts.len());
    for &(start, end) in cuts {
        out.push_str(&src[last..start]);
        let at = out.len();
        for _ in 0..crate::newlines::count(&b[start..end]) {
            out.push('\n');
        }
        edits.push((start, end, out.len() - at));
        last = end;
    }
    out.push_str(&src[last..]);
    (out, edits)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn norm(s: &str) -> String {
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// A dropped body keeps its newlines; fns are placed by line and number on the line
    #[test]
    fn drop_bodies_by_place() {
        let src = "pub fn a<T>(x: T) -> T {\n    x\n}\nfn b() { 1 } fn c() { fn inner() {} 2 }\nfn d() {}\n";
        let (out, n) = drop_bodies_with_spans(src, &|l, o| (l, o) == (0, 0) || (l, o) == (3, 1), None);
        assert_eq!(n, 2, "{out}");
        assert_eq!(out.matches('\n').count(), src.matches('\n').count(), "{out}");
        assert!(out.starts_with("pub fn a<T>(x: T) -> T { 0u8() \n\n}"), "{out}");
        assert!(out.contains("fn b() { 1 } fn c() { 0u8() }"), "{out}");
        // (an empty body is left as it is)
        let (_, n) = drop_bodies_with_spans(src, &|l, _| l == 4, None);
        assert_eq!(n, 0);
    }

    /// A fn keeps its place in the whole text when items before it on its line are pruned out (fns_after_prune); a
    /// fn without a body counts on its line
    #[test]
    fn places_outlive_pruning() {
        let src = "fn a() { 1 } trait T { fn b(&self); } fn c() { 3 } fn d() { 4 }\nfn e() { 5 }\n";
        let fns = fn_bodies(src);
        assert_eq!(fns.iter().map(|f| (f.line, f.ord, f.body.is_some())).collect::<Vec<_>>(), [(0, 0, true), (0, 1, false), (0, 2, true), (0, 3, true), (1, 0, true)]);
        let its = items(src);
        let keep: Vec<bool> = its.iter().map(|it| !it.names.iter().any(|n| n == "a")).collect();
        let cuts = prune_cuts(&its, &keep);
        let pruned = prune_at(src, &cuts, None);
        assert!(!pruned.contains("fn a") && pruned.matches('\n').count() == 2, "{pruned}");
        let after = fns_after_prune(&fns, src, &cuts);
        let (out, n) = drop_bodies_at(&pruned, &after, &|l, o| (l, o) == (0, 3) || (l, o) == (1, 0), None);
        assert_eq!(n, 2, "{out}");
        assert!(out.contains("fn c() { 3 }") && out.contains("fn d() { 0u8() }") && out.contains("fn e() { 0u8() }"), "{out}");
        // (with nothing pruned out, the whole text's)
        assert_eq!(fns_after_prune(&fns, src, &[]), fns);
        assert_eq!(fn_bodies_of(&fn_bodies_bytes(&fns)), Some(fns));
    }

    /// An item's words outside its fns' bodies (sig_idents): a signature's and a field's, not a body's, nor a nested
    /// fn's; an impl's fns' bodies are bodies too, and a member's signature is its own
    #[test]
    fn sig_idents_leave_out_bodies() {
        let src = "pub fn f<T: Tr>(x: Arg<{ N }>) -> Ret where T: Wh { let y: InBody = g(); fn nested(n: Deep) {} y }\n\
            impl Debug for S { fn fmt(&self, f: &mut Formatter) -> Result { write!(f, \"{}\", Shown) } }\n\
            impl S { pub fn m(&self) -> Out { Inner::new() } const C: Cty = 1; }\n\
            pub struct P { field: Fty }\n";
        let its = items(src);
        let sig = |k: usize, w: &str| its[k].idents.iter().position(|x| x == w).map(|q| its[k].sig_idents[q]);
        assert_eq!((sig(0, "Arg"), sig(0, "N"), sig(0, "Ret"), sig(0, "Wh"), sig(0, "Tr")), (Some(true), Some(true), Some(true), Some(true), Some(true)));
        assert_eq!((sig(0, "InBody"), sig(0, "g"), sig(0, "nested"), sig(0, "Deep")), (Some(false), Some(false), Some(false), Some(false)));
        // (`y` is a body's word only; `x` is the parameter's)
        assert_eq!((sig(0, "y"), sig(0, "x")), (Some(false), Some(true)));
        assert_eq!((sig(1, "Formatter"), sig(1, "Result"), sig(1, "Shown"), sig(1, "write")), (Some(true), Some(true), Some(false), Some(false)));
        let m = its.iter().position(|it| it.names == ["m"]).unwrap();
        assert_eq!((sig(m, "Out"), sig(m, "Inner")), (Some(true), Some(false)));
        let p = its.iter().position(|it| it.names.first().is_some_and(|n| n == "P")).unwrap();
        assert_eq!(sig(p, "Fty"), Some(true));
        // (kept by encode_items)
        let back = decode_items(&encode_items(&its).unwrap()).unwrap();
        assert_eq!(back, its);
    }

    /// An attribute's name is no path (path_idents): `#[must_use]`, `#![allow(..)]`; a call of a fn of that name is
    #[test]
    fn attribute_names_are_no_paths() {
        let its = items("#[must_use] #[inline(always)] pub fn f() -> u8 { #![allow(unused)] g() }\n\
            pub fn h(u: u8) -> u8 { must_use(u) }\n");
        let path = |k: usize, w: &str| its[k].idents.iter().position(|x| x == w).map(|q| its[k].path_idents[q]);
        assert_eq!((path(0, "must_use"), path(0, "inline"), path(0, "allow"), path(0, "always"), path(0, "g")),
            (Some(false), Some(false), Some(false), Some(true), Some(true)));
        assert_eq!(path(1, "must_use"), Some(true));
    }

    /// The bodies zust reads without compiling them are kept whatever is asked: const fns, `-> impl Trait`, the fns of
    /// forwarding impls; a `macro_rules!` holds no fn
    #[test]
    fn drop_bodies_keeps_what_is_read() {
        let src = "pub const fn k() -> u8 { 1 }\nfn it() -> impl Iterator<Item = u8> { 0..1 }\nfn sp(&self) -> Option<(u8, Bomb<'_, impl FnOnce(&Self) -> u8>)> { None }\nimpl<'a, T: Tr> Tr for &'a T {\n    fn m(&self) { (**self).m() }\n}\nmacro_rules! mk { () => { fn made() { 3 } } }\nimpl Tr for S {\n    fn m(&self) { 4 }\n}\n";
        let (out, n) = drop_bodies_with_spans(src, &|_, _| true, None);
        assert_eq!(n, 1, "{out}");
        assert!(out.contains("fn m(&self) { 0u8() }") && out.contains("(**self).m()") && out.contains("fn made() { 3 }"), "{out}");
    }

    /// compact keeps every line and every token but the doc attributes outside macro_rules!, and the text of
    /// strings, zust's own comments and short runs of spaces as they are
    #[test]
    fn compact_keeps_lines_and_tokens() {
        let src = concat!(
            "//! crate docs\n",
            "/// doc of S\n",
            "#[doc = \"more\"] # ! [doc = r\" inner\" ]\n",
            "pub struct S { a: u8,   b: u8 }   \n",
            "                                        \n",
            "fn f() { let s = \"a  // not a comment\n   two   \"; }  // trailing\n",
            "/*zust:pm*/ fn g() {}\n",
            "x                                y /* c */ z\n",
            "macro_rules! m { () => { #[doc = \"kept\"] fn h() {} } }\n",
            "    /* multi\n line */ fn k() {}\n",
        );
        let out = compact_with_spans(src, None);
        assert_eq!(out.matches('\n').count(), src.matches('\n').count(), "{out}");
        let lines: Vec<&str> = out.split('\n').collect();
        assert_eq!(lines[0], "");
        assert_eq!(lines[1], "");
        assert_eq!(lines[2], "");
        assert_eq!(lines[3], "pub struct S { a: u8,   b: u8 }");
        assert_eq!(lines[4], "");
        assert_eq!(lines[5], "fn f() { let s = \"a  // not a comment");
        assert_eq!(lines[6], "   two   \"; }");
        assert_eq!(lines[7], "/*zust:pm*/ fn g() {}");
        assert_eq!(lines[8], "x y z");
        assert_eq!(lines[9], "macro_rules! m { () => { #[doc = \"kept\"] fn h() {} } }");
        assert_eq!(lines[10], "");
        assert_eq!(lines[11], "fn k() {}");
        // (nothing to take out: the same text)
        let plain = "fn a() {}\n    fn b() {}\n";
        assert_eq!(compact_with_spans(plain, None), plain);
    }

    #[test]
    fn compact_does_not_promote_examples_to_source_directives() {
        let src = concat!(
            "/// A marker looks like `/*zust:line=12*/`.\n",
            "/* example /*zust:line=34*/ still a comment */\n",
            "fn f() {} // /*zust:pm*/\n",
            "/*zust:line=56*/fn g() {}\n",
            "const S: &str = \"/*zust:line=78*/\";\n",
        );
        let out = compact_with_spans(src, None);
        assert_eq!(out, "\n\nfn f() {}\n/*zust:line=56*/fn g() {}\nconst S: &str = \"/*zust:line=78*/\";\n");
        assert_eq!(crate::prep::hoist_marks(&out), vec![(4, 56)]);
    }

    /// A pruned item takes its outer doc comments with it: one left before the end of a module documents nothing
    /// (E0585, regex-syntax's `symbolic_name_normalize_bytes` as a dependency of regex-automata); the lines stay
    #[test]
    fn prune_takes_the_items_doc_comments() {
        let src = "mod m {\n    pub fn a() {}\n\n    /// Docs of b,\n    /// over two lines.\n    fn b() {}\n}\n";
        let its = items(src);
        let keep: Vec<bool> = its.iter().map(|it| !src[it.start..it.end].contains("fn b")).collect();
        let out = prune(src, &its, &keep);
        assert!(!out.contains("///"), "{out}");
        assert!(out.contains("pub fn a() {}"), "{out}");
        assert_eq!(out.lines().count(), src.lines().count());
    }

    /// An `impl` / `trait` block whose body starts with a const or a type is one item, up to its `}`: read as a const
    /// it ran on to the next `;`, the item after it became a part of it, and was removed with it where the type was
    /// not reached (`dep::go` not found after `impl Table { const SHIFT: usize = 6; }`)
    #[test]
    fn a_block_that_starts_with_a_const_ends_at_its_brace() {
        let src = "struct Table;\nimpl Table {\n    const SHIFT: usize = 6;\n}\npub fn go() { loop {} }\ntrait T { type Out; }\npub fn after_trait() { loop {} }\ntrait U { const X: u8; }\npub struct S { x: u8 }\nconst K: [u8; 2] = { [1, 2] };\npub fn last() { loop {} }\n";
        let its = items(src);
        let names: Vec<&str> = its.iter().map(|it| it.names[0].as_str()).collect();
        // (the impl's const an item of its own after it, StubItem::parent)
        assert_eq!(names, ["Table", "Table", "SHIFT", "go", "T", "after_trait", "U", "S", "K", "last"]);
        let keep: Vec<bool> = its.iter().map(|it| !it.names.contains(&"Table".to_string())).collect();
        let out = prune(src, &its, &keep);
        assert!(out.contains("pub fn go()") && !out.contains("SHIFT"), "{out}");
    }

    /// #687: a trait's methods name it, and an impl for a type of no crate says which trait it is of. An impl for a
    /// type of a crate does not: the type's name reaches it
    #[test]
    fn a_trait_lists_its_methods_and_an_open_impl_its_trait() {
        let src = "pub trait Nb { fn nn(&self) -> u8 { 4 } fn mm(&self); }\nimpl Nb for u8 { fn mm(&self) {} }\nimpl<T: Copy, const N: usize> ext::Tb for [T; N] {}\nimpl<T> Nb for Vec<T> {}\nstruct S;\nimpl Nb for S {}\nimpl<T> Nb for W<T> {}\nimpl S { fn own(&self) {} }\n";
        let its = items(src);
        assert_eq!(its[0].methods, ["nn", "mm"]);
        let open: Vec<Option<&str>> = its.iter().map(|it| it.open_trait.as_deref()).collect();
        assert_eq!(open, [None, None, Some("Nb"), Some("Tb"), Some("Nb"), None, None, None, None, None]);
        assert!(its[1..].iter().all(|it| it.methods.is_empty()));
        // (its provided fn, an item of its own after it: not `mm`, which has no body)
        assert_eq!((its[1].names.as_slice(), its[1].parent), (&["nn".to_string()][..], Some(0)));
    }

    /// An anonymous const is named by the types its impls are for, not by the items it defines nor by each word in it
    #[test]
    fn an_anonymous_const_is_named_by_its_impls_types() {
        let src = "pub struct Fold<St> where St: Stream { s: St }
#[allow(dead_code)] const _: () = { pub(crate) struct Projection<'__pin, St> where Fold<St>: '__pin { s: Pin<&'__pin mut St> } impl<St> Fold<St> where St: Stream { fn project(self) -> Projection<'static, St> { loop {} } } impl<'__pin, St> ::pin_project_lite::__private::Unpin for Fold<St> where St: Stream {} trait MustNotImplDrop {} impl<T: ?Sized + Drop> MustNotImplDrop for T {} impl<St> MustNotImplDrop for Fold<St> where St: Stream {} };
const _: () = { extern crate serde as _serde; impl _serde::Serialize for Vec<Row> {} };
const _: () = { #[used] static HOOK: fn() = f; impl Tr for X {} };
const _: () = assert!(N > 1);
";
        let its = items(src);
        let names: Vec<Vec<String>> = its.iter().map(|i| i.names.clone()).collect();
        assert_eq!(names[1], ["Fold"]);
        assert_eq!(names[2], ["Row"]);
        // (a static is used unnamed: all its words; none of no impl but its words, no keyword)
        assert!(names[3].iter().any(|w| w == "HOOK") && names[3].iter().any(|w| w == "used"), "{:?}", names[3]);
        assert!(names[4].iter().any(|w| w == "N") && !names[4].iter().any(|w| w == "const"), "{:?}", names[4]);
    }

    #[test]
    fn prune_keeps_doc_like_text_in_retained_tokens_and_comments() {
        let src = "pub const TEXT: &str = r\"hello\n/// not docs\";\n/* ordinary\n/// not docs */\n/** Docs */\nfn removed() {}\n";
        let its = items(src);
        let out = prune(src, &its, &[true, false]);
        assert!(out.contains("/// not docs\";") && out.contains("/// not docs */"));
        assert!(!out.contains("Docs") && !out.contains("removed"));
        assert_eq!(out.lines().count(), src.lines().count());
    }

    /// `const unsafe fn` (also `const async fn`, `const extern "C" fn`) is a fn: it ends at its body and is named
    /// by its fn name, not taken for a constant named `unsafe` that runs to the next `;` (libc 0.2)
    /// An `extern` block is one item named by every fn and static it declares: a use of the second, `libc::getpid()`,
    /// reaches it (libc 0.2's unix declares many in one block)
    #[test]
    fn extern_block_is_named_by_all_its_fns() {
        let src = "extern \"C\" {\n    pub fn abs(i: i32) -> i32;\n    pub fn getpid() -> i32;\n    pub static mut environ: *const u8;\n}\n";
        let its = super::items(src);
        assert_eq!(its.len(), 1);
        for n in ["abs", "getpid", "environ"] {
            assert!(its[0].names.iter().any(|x| x == n), "{:?}", its[0].names);
        }
    }

    /// A trait or struct with a const generic parameter ends at its body, not at the next `;` after it
    #[test]
    fn const_generic_item_ends_at_its_body() {
        let src = "pub trait Check<const B: bool>: Sized {\n    fn check(self) {}\n}\nimpl Check<true> for S {}\npub struct W<T, const N: usize>([T; N]);\npub struct R<T>(pub T);\n";
        let names: Vec<String> = items(src).iter().map(|i| i.names.join("+")).collect();
        assert_eq!(names, ["Check", "check", "Check+S", "W", "R"]);
    }

    #[test]
    fn an_impl_for_a_std_type_under_an_imported_name_is_open() {
        // (tungstenite's util: an impl for `Result` under the name a `use` gives it is reached by its members' names,
        // as one written for `Result<T, E>` is; not for a type the text defines under that name)
        let src = r#"
use std::{io::{Error as IoError}, result::Result as StdResult};
pub trait NonBlockingResult { type Result; fn no_block(self) -> Self::Result; }
impl<T, E> NonBlockingResult for StdResult<T, E> { type Result = StdResult<Option<T>, E>; fn no_block(self) -> Self::Result { todo!() } }
impl<T> NonBlockingResult for Wrapped<T> { type Result = (); fn no_block(self) {} }
pub struct Wrapped<T>(T);
"#;
        let items = items(src);
        let impls: Vec<&StubItem> = items.iter().filter(|it| it.is_impl).collect();
        assert_eq!(impls.len(), 2);
        assert_eq!(impls[0].open_trait.as_deref(), Some("NonBlockingResult"));
        assert_eq!(impls[1].open_trait, None);
    }

    #[test]
    fn const_argument_blocks_stay_with_their_impl() {
        let src = r#"
struct Bytes<const N: usize>([u8; N]);
trait Convert<const N: usize> {}
impl Convert<{ 1 + 1 }> for Bytes<{ size_of::<u16>() }> {
    fn convert() {}
}
impl Bytes<{ size_of::<u32>() }> {
    const SIZE: usize = 4;
}
pub fn next() {}
"#;
        let items = items(src);
        // (the inherent impl's const an item of its own after it)
        assert_eq!(items.len(), 6);
        assert_eq!(items[2].names, ["Convert", "Bytes"]);
        assert_eq!(items[2].open_trait, None);
        assert_eq!(items[3].names, ["Bytes"]);
        assert_eq!((items[4].names.as_slice(), items[4].parent), (&["SIZE".to_string()][..], Some(3)));
        let selected = prune(src, &items, &[true, true, true, false, true, true]);
        assert!(selected.contains("fn convert()") && selected.contains("pub fn next()"));
        assert!(!selected.contains("const SIZE"));
        assert!(crate::parse::parse_file(&selected).is_ok());
    }

    #[test]
    fn const_unsafe_fn_is_one_fn_item() {
        let src = "pub const unsafe fn f() -> u8 { 1 }\npub const extern \"C\" fn e() {}\npub fn g() {}\npub const N: u8 = 1;\n";
        let names: Vec<String> = items(src).iter().map(|i| i.names.join("+")).collect();
        assert_eq!(names, ["f", "e", "g", "N"]);
    }

    #[test]
    fn stubs_concrete_bodies() {
        let src = "pub mod m {\n pub fn a(x: u32) -> u32 {\n x + 1\n }\n pub fn g<T: Copy>(x: T) -> T { x }\n pub fn h(x: impl Fn()) { x() }\n pub const fn c() -> u8 { 3 }\n pub fn o() -> impl Iterator<Item = u8> { 0..3 }\n struct S;\n impl S { fn m(&self) -> u8 { 1 } }\n impl<T> W<T> { fn n(&self) { body() } }\n trait Tr { fn d(&self) -> u8 { 2 } }\n fn w<T>(t: T) where T: Copy { t; }\n mod inner { fn z() { q() } }\n}\n";
        let o = interface_text(src);
        assert_eq!(o.lines().count(), src.lines().count());
        let its = items(&o);
        let names: Vec<String> = its.iter().map(|i| i.names.join("+")).collect();
        assert_eq!(names, ["a", "g", "h", "c", "o", "S", "S", "m", "W+T", "n", "Tr", "d", "w", "z"]);
        assert_eq!(
            norm(&o),
            norm("pub mod m { pub fn a(x: u32) -> u32 { loop {} } pub fn g<T: Copy>(x: T) -> T { x } pub fn h(x: impl Fn()) { x() } pub const fn c() -> u8 { 3 } pub fn o() -> impl Iterator<Item = u8> { 0..3 } struct S; impl S { fn m(&self) -> u8 { loop {} } } impl<T> W<T> { fn n(&self) { body() } } trait Tr { fn d(&self) -> u8 { 2 } } fn w<T>(t: T) where T: Copy { t; } mod inner { fn z() { loop {} } } }")
        );
    }

    #[test]
    fn keeps_bodies_for_nested_opaque_returns() {
        let source = "struct Guard; impl Guard { fn next(&self) -> Option<(u8, impl FnOnce() -> u8)> { Some((31, || 32)) } }";
        assert_eq!(interface_text(source), source);
    }

    /// A const argument in braces, in a return type or an impl's header, is not the body
    #[test]
    fn a_const_argument_is_no_body() {
        let source = "pub fn f(s: S) -> Bytes<P, { P::LIMBS }> { s.0.bytes() }\n\
            impl<'a> Tr<{ 1 + 1 }> for &'a S { fn m(&self) { (**self).m() } }\n";
        let out = interface_text(source);
        assert!(out.starts_with("pub fn f(s: S) -> Bytes<P, { P::LIMBS }> { loop {} }\n"), "{out}");
        let (out, n) = drop_bodies_with_spans(source, &|_, _| true, None);
        assert_eq!(n, 1, "{out}");
        assert!(out.starts_with("pub fn f(s: S) -> Bytes<P, { P::LIMBS }> { 0u8() }\n") && out.contains("(**self).m()"), "{out}");
    }

    /// The gated reach's keys (reach_by_name): an impl of a trait for a type of a crate is keyed by the type and gated
    /// by the trait, not by its type parameters, lifetimes or path prefixes; one for no crate's type by the trait and
    /// its arguments; a use by the names it brings into scope; a trait lists its fns and consts
    #[test]
    fn impls_are_keyed_by_their_types_and_gated_by_their_traits() {
        let src = concat!(
            "pub trait Nb: Sized { fn nn(&self); const C: u8; type Out; }\n",
            "impl<'a, T: Copy> fmt::Debug for W<'a, T> where T: Nb {}\n",
            "impl<T> Nb for T {}\n",
            "impl From<Foo> for u32 {}\n",
            "impl<T> W<'_, T> { pub fn own(&self) {} }\n",
            "pub use crate::a::{b::C as D, e::{self, F}, g::*};\n",
            "struct Private(u8);\n",
            "pub(crate) fn inner() {}\n",
            "const _: () = { impl Tr for S {} };\n",
        );
        let its = items(src);
        assert_eq!(its.len(), 10, "{:?}", its.iter().map(|i| &i.names).collect::<Vec<_>>());
        assert_eq!(its[0].trait_members.as_deref(), Some(&["nn".to_string(), "C".to_string()][..]));
        assert_eq!((its[1].keys.as_deref(), its[1].gate.as_deref()), (Some(&["W".to_string()][..]), Some("Debug")));
        assert_eq!((its[2].keys.as_deref(), its[2].gate.as_deref()), (Some(&["Nb".to_string()][..]), None));
        assert_eq!((its[3].keys.as_deref(), its[3].gate.as_deref()), (Some(&["From".to_string(), "Foo".to_string()][..]), None));
        assert_eq!((its[4].keys.as_deref(), its[4].gate.as_deref()), (Some(&["W".to_string()][..]), None));
        assert!(its[1..5].iter().all(|i| i.is_impl) && !its[0].is_impl);
        // (the inherent impl's fn, an item of its own)
        assert_eq!((its[5].names.as_slice(), its[5].parent), (&["own".to_string()][..], Some(4)));
        assert_eq!(its[6].keys.as_deref(), Some(&["D".to_string(), "e".to_string(), "F".to_string(), "*crate".to_string()][..]));
        let pubs: Vec<bool> = its.iter().map(|i| i.is_pub).collect();
        assert_eq!(pubs, [true, true, true, true, true, true, true, false, false, true]);
        // (a trait's name before its supertraits is a path, its member `nn` a definition, `T` of `T: Copy` a binding)
        let path = |it: &StubItem, w: &str| it.idents.iter().position(|x| x == w).map(|k| it.path_idents[k]);
        assert_eq!(path(&its[0], "Nb"), Some(true));
        assert_eq!(path(&its[0], "nn"), Some(false));
        assert_eq!(path(&its[1], "Copy"), Some(true));
        assert_eq!(path(&its[1], "a"), None);
        // (and they are kept as they are)
        let back = decode_items(&encode_items(&its).unwrap()).unwrap();
        assert!(back.iter().zip(&its).all(|(a, b)| a.keys == b.keys && a.gate == b.gate && a.trait_members == b.trait_members
            && a.is_impl == b.is_impl && a.is_pub == b.is_pub && a.path_idents == b.path_idents && a.dot_idents == b.dot_idents && a.names == b.names));
        assert_eq!(decode_item_ranges(&encode_items(&its).unwrap()).map(|v| v.len()), Some(its.len()));
    }

    /// An impl for a std type by name, `impl Tr for Vec<Foo>`, is keyed by the crate's types in it, not by `Vec`; but
    /// one for a type of the name the crate defines, hashbrown's `pub struct HashSet`, by that type, as any of its own
    /// (else `(0..10).collect::<HashSet<i32>>()` would not reach hashbrown's `impl FromIterator<T> for HashSet<T, S, A>`)
    #[test]
    fn impls_for_a_crates_own_type_of_a_std_name_are_keyed_by_it() {
        let std_vec = items("impl<T> Tr for Vec<Foo<T>> {}\nimpl<K> FromIterator<K> for HashSet<K> {}\n");
        assert_eq!((std_vec[0].keys.as_deref(), std_vec[0].gate.as_deref()), (Some(&["Foo".to_string()][..]), Some("Tr")));
        assert_eq!((std_vec[1].keys.as_deref(), std_vec[1].gate.as_deref()), (Some(&["FromIterator".to_string()][..]), None));
        let own = items("pub struct HashSet<T, S, A> { map: (T, S, A) }\nimpl<T, S, A> FromIterator<T> for HashSet<T, S, A> {}\n");
        assert_eq!((own[1].keys.as_deref(), own[1].gate.as_deref()), (Some(&["HashSet".to_string()][..]), Some("FromIterator")));
        assert_eq!(own[1].open_trait, None);
    }

    /// An impl for std's Result under a name a `use` gives it, or by its path, is open as one written `Result<T, E>`
    /// is: reached by its trait's methods (tungstenite's `impl<T, E> NonBlockingResult for StdResult<T, E>`, whose
    /// `no_block` a generic fn calls on an `io::Result`)
    #[test]
    fn an_impl_for_a_std_type_by_an_alias_or_a_path_is_open() {
        let src = "use std::{io::Error as IoError, result::Result as StdResult};
pub trait Nb { fn nb(self); }
            impl<T, E> Nb for StdResult<T, E> {}
impl<T> Nb for std::option::Option<T> {}
impl<T> Nb for Local<T> {}
";
        let its = items(src);
        let open: Vec<Option<&str>> = its.iter().map(|it| it.open_trait.as_deref()).collect();
        assert_eq!(open, [None, None, Some("Nb"), Some("Nb"), None]);
        // (the alias's impl keeps its keys and gate, as one for a type of no crate's: reached by its gate's word,
        //  the trait by its methods)
        assert_eq!(its[2].keys.as_deref(), Some(&["StdResult".to_string()][..]));
        assert_eq!(its[2].gate.as_deref(), Some("Nb"));
        // (not a name of the crate's own type that one of std's is imported beside)
        let own = items("use std::result::Result as R;
pub struct R2;
impl Nb for R2 {}
");
        assert_eq!(own[2].open_trait, None);
        // (nor a name the text defines a type of, beside an alias of it in another module: the impl is its type's,
        //  keyed by it and gated by the trait)
        let own = items("mod unused { use std::result::Result as R; }
pub struct R(pub u8);
impl Clone for R { fn clone(&self) -> R { R(self.0) } }
");
        let imp = own.iter().find(|it| it.is_impl).unwrap();
        assert_eq!(imp.open_trait, None);
        assert_eq!(imp.keys.as_deref(), Some(&["R".to_string()][..]));
        assert_eq!(imp.gate.as_deref(), Some("Clone"));
        // (an associated type of the alias's name leaves it an alias)
        let assoc = items("use std::result::Result as Output;
pub trait Nb { fn nb(self); }
impl<T, E> Nb for Output<T, E> {}
impl std::ops::Neg for X { type Output = X; }
");
        let open: Vec<Option<&str>> = assoc.iter().map(|it| it.open_trait.as_deref()).collect();
        assert_eq!(open, [None, None, Some("Nb"), None]);
    }

    #[test]
    fn prune_unused_inherent_impls_but_keep_trait_definitions() {
        let src = concat!(
            "impl A {\n    pub fn a() {}\n    const K: usize = 1;\n}\n",
            "impl B { pub fn b() {} }\n",
            "trait C { fn c() {} }\n",
            "impl C for A {}\n",
        );
        let full = items(src);
        let encoded = encode_items(&full).unwrap();
        for its in [full, decode_item_ranges(&encoded).unwrap()] {
            let keep: Vec<_> = its.iter().map(|it| it.parent.is_none()).collect();
            let out = prune(src, &its, &keep);
            assert!(!out.contains("impl A") && !out.contains("impl B"), "{out}");
            assert!(out.contains("trait C") && out.contains("impl C for A"), "{out}");
            assert_eq!(out.lines().count(), src.lines().count());
            let mut partial = keep.clone();
            partial[2] = true;
            let out = prune(src, &its, &partial);
            assert!(out.contains("impl A") && out.contains("const K") && !out.contains("fn a"), "{out}");
            assert_eq!(prune(src, &its, &[]), src);
        }
    }

    /// An inherent impl's fns and consts are items of their own after it (StubItem::parent), the impl's identifiers
    /// those of its header; a trait's impl, or an inherent one with a member of no name (a macro call), is one item. A
    /// pruned impl blanks the members not kept. A lifetime, `'static`, is no `static` item (which would run on to the
    /// next `;` and take the items up to it for one)
    #[test]
    fn inherent_impls_have_their_members_apart() {
        let src = concat!(
            "impl Names<'static> {\n    fn empty() -> Names<'static> { Names { it: [].iter() } }\n}\n",
            "impl<'a> Iterator for Names<'a> {\n    type Item = u8;\n    fn next(&mut self) -> Option<u8> { None }\n}\n",
            "impl Re {\n    pub const MAX: usize = 3;\n    #[inline]\n    pub fn new(p: &str) -> Re { Re }\n    pub(crate) unsafe fn raw(&self) -> Pool { Pool }\n}\n",
            "impl Mac { m!(); }\n",
        );
        let its = items(src);
        let names: Vec<&str> = its.iter().map(|i| i.names[0].as_str()).collect();
        assert_eq!(names, ["Names", "empty", "Iterator", "Re", "MAX", "new", "raw", "Mac"]);
        let parents: Vec<Option<usize>> = its.iter().map(|i| i.parent).collect();
        assert_eq!(parents, [None, Some(0), None, None, Some(3), Some(3), Some(3), None]);
        assert_eq!(its.iter().map(|i| i.is_pub).collect::<Vec<_>>()[4..7], [true, true, false]);
        let has = |k: usize, w: &str| its[k].idents.iter().any(|x| x == w);
        assert!(!has(3, "Pool") && !has(3, "new") && has(6, "Pool") && has(5, "inline"));
        assert!(has(2, "next") && its[7].idents.iter().any(|x| x == "m"));
        // (pruned: the impl with `new`, without `MAX` and `raw`, its lines kept)
        let keep: Vec<bool> = (0..its.len()).map(|k| ![4, 6].contains(&k)).collect();
        let out = prune(src, &its, &keep);
        assert_eq!(out.matches('\n').count(), src.matches('\n').count(), "{out}");
        assert!(out.contains("pub fn new") && !out.contains("MAX") && !out.contains("raw") && out.contains("impl Re {"), "{out}");
        // (an impl not kept takes its members with it)
        let keep: Vec<bool> = (0..its.len()).map(|k| k != 3).collect();
        assert!(!prune(src, &its, &keep).contains("fn new"));
        let back = decode_items(&encode_items(&its).unwrap()).unwrap();
        assert_eq!(back.iter().map(|i| i.parent).collect::<Vec<_>>(), parents);
        assert_eq!(decode_item_ranges(&encode_items(&its).unwrap()).unwrap().iter().map(|i| i.parent).collect::<Vec<_>>(), parents);
    }

    #[test]
    fn item_ranges_read_as_the_whole_items_do() {
        // (the numbers as the standard parsers read them, also where they take the slow way)
        for s in ["0", "7", "ff", "FF", "0123456789abcdef", "123456789abcdef0123456789abcdef0", "ffffffffffffffffffffffffffffffff", "", "+a", "-a", "g", "1ffffffffffffffffffffffffffffffff", "0000000000000000000000000000000001"] {
            assert_eq!(hex_key(s.as_bytes()), crate::key::Key::from_str_radix(s, 16).ok(), "{s:?}");
        }
        for s in ["0", "42", "0042", "+42", "-1", "", "18446744073709551615", "18446744073709551616", "1x"] {
            assert_eq!(decimal(s.as_bytes()), s.parse::<usize>().ok(), "{s:?}");
        }
        // (lines decode_items gives no items for, and ones it does)
        let tabs = |n: usize| "\t".repeat(n);
        for text in [format!("1 2 0 ab 00{}\n", tabs(9)), format!("1 2 0 ab 00{}\n\n", tabs(9)), format!("1 2 0 ab 00{}", tabs(8)), format!("1 2 0 ab 00{}", tabs(10)),
            format!("1 2 0 +AB 11 p3{}\r\n4 5 1 c 10{}", tabs(9), tabs(9)), format!("1 2 0 zz 00{}", tabs(9)), format!("1 2 0 ab 00 p{}", tabs(9)),
            format!("1 2 0 ab 00 p3 x{}", tabs(9)), format!("1 2 0 ab 02{}", tabs(9)), format!("1  2 0 ab 00{}", tabs(9)), String::new(), "\n".into()] {
            let (a, b) = (decode_item_ranges(&text), decode_items(&text));
            assert_eq!(a.as_ref().map(|v| v.iter().map(|i| (i.start, i.end, i.is_use, i.hash, i.is_impl, i.is_pub, i.parent)).collect::<Vec<_>>()),
                b.as_ref().map(|v| v.iter().map(|i| (i.start, i.end, i.is_use, i.hash, i.is_impl, i.is_pub, i.parent)).collect::<Vec<_>>()), "{text:?}");
        }
    }

    #[test]
    fn members_are_after_a_dot_a_fn_or_before_one_colon() {
        let src = b"fn abs(x: u8) -> u8 { x.abs() + a::abs(y) + 0..abs }";
        let toks = crate::lexer::tokenize(src);
        let at = |w: &[u8], n: usize| toks.iter().enumerate().filter(|(_, t)| &src[t.1..t.2] == w).nth(n).unwrap().0;
        assert!(member_position(src, &toks, at(b"abs", 0)));
        assert!(member_position(src, &toks, at(b"x", 0)));
        assert!(member_position(src, &toks, at(b"abs", 1)));
        assert!(!member_position(src, &toks, at(b"abs", 2)));
        assert!(!member_position(src, &toks, at(b"abs", 3)));
        assert!(!member_position(src, &toks, at(b"a", 0)));
    }
}
