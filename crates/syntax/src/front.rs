//! The frontend flow (shared by the compiler and LSP / analysis): preprocessing (prep) → splitting into items (split, incremental) →
//! appending the prelude items that may be used. Given what is remembered across edits (FrontMemo), unchanged parts are not rebuilt

use crate::lexer::{self, ItemKind, SrcItem};
use crate::prof::{Timer, now_ns};

pub type R<T> = Result<T, String>;

/// Appends the prelude items that may be used after the user's source (same as driver::with_prelude).
/// Returns (the whole source, the items, the number of user items)
pub fn with_prelude(src: &str) -> R<(String, Vec<SrcItem>, usize)> {
    with_prelude_in(src, &[], &mut vec![], None, &mut Default::default()).map(|(s, i, u, _)| (s, i, u))
}

/// What preprocessing remembers across edits (so that LSP's didChange does not rebuild unchanged parts)
#[derive(Default)]
pub struct FrontMemo {
    pub flat_path: Option<(std::path::PathBuf, u128)>,
    pub sel: crate::prelude::SelectCache,
    /// The input and result of the previous split
    pub split: Option<(String, Vec<SrcItem>)>,
    /// The result per preprocessing chunk
    pub prep: crate::prep::PrepMemo,
    /// The dependencies' part of a workspace crate's source, and what is kept of it between builds
    pub deps: DepMemo,
    /// The tokens (lexer::tokenize) of the source the last with_prelude call was given, when it read them
    pub src_tokens: Option<std::sync::Arc<Vec<(u8, usize, usize)>>>,
    /// Those tokens when a thread reads them beside the analysis (std_renames verified there, prep::guess_renamed):
    /// None from it when std_renames read no tokens
    pub src_tokens_rx: Option<std::sync::mpsc::Receiver<Option<std::sync::Arc<Vec<(u8, usize, usize)>>>>>,
}

/// A workspace crate's source as zago gives it: the crate's own lines, then its dependencies' interfaces (each a `pub
/// mod`), whose lines preprocessing keeps where they are (the items it hoists out of fn bodies, and the prelude, come
/// after them). The dependencies' part is the same at each build of the crate: what a scan of the whole text finds in
/// it is kept by the part's text (DepMemo::kept, the record the session reads and writes beside the crate's outputs),
/// and the scan reads the rest (split_by_part). `ZUSTC_FRONT_PART_VERIFY=1` compares each such result with the scan
/// of the whole text
#[derive(Default)]
pub struct DepMemo {
    /// The crate's own lines and the newlines of the source before preprocessing: the dependencies' part is the
    /// lines between (0 lines: no such part, the scans read the whole text)
    pub own_lines: usize,
    pub newlines: usize,
    /// Cumulative newline counts at the end of each complete dependency.
    pub dependency_ends: Vec<usize>,
    /// Whether the session keeps the record (a workspace crate's build or check)
    pub on: bool,
    /// The results kept from the last build, by key (of the part's text and what was asked)
    pub kept: crate::fxhash::FxMap<crate::key::Key, Vec<u8>>,
    /// The keys asked for in this build (what the record keeps when written again)
    pub used: crate::fxhash::FxSet<crate::key::Key>,
    /// A result was made that was not kept: the record is to be written
    pub fresh: bool,
    /// The compiler's identity (the session's): a record another compiler wrote is not read, as its results are of
    /// that compiler's scans
    pub compiler: crate::key::Key,
}

const DEP_RECORD_MAGIC: &[u8] = b"zust-front-deps-2\n";

impl DepMemo {
    /// Whether a source of this many newlines has a dependencies' part (newlines: the count before preprocessing)
    pub fn active(&self) -> bool {
        self.on && self.own_lines > 0 && self.newlines > self.own_lines
    }

    /// Unicode in documentation and string literals doesn't require
    /// identifier normalization. Reuse that fact for the same interface
    /// text only if lexing the current prefix reaches its first token.
    pub fn ascii_identifiers(&mut self, src: &str, own_lines: usize) -> bool {
        if !self.on || own_lines == 0 { return false; }
        let Some(at) = crate::newlines::after_nth(src.as_bytes(), own_lines) else { return false };
        let rest = src[at..].trim_start();
        let at = src.len() - rest.len();
        let ascii_ident = |(kind, a, b): (u8, usize, usize)| kind != 0 || src.as_bytes()[a..b].is_ascii();
        if !rest.starts_with("pub mod ") || !lexer::starts_token_after(src.as_bytes(), at, ascii_ident) {
            return false;
        }
        let mut h = crate::key::KeyHasher::new();
        h.add("front: ASCII identifiers in dependency interfaces");
        h.add(&crate::key::text_key(rest.as_bytes()));
        let ascii = || lexer::tokenize_shared(src.as_bytes()).iter()
            .copied().all(ascii_ident);
        let result = self.get_or(h.finish(), || Some(vec![ascii() as u8]));
        let hit = result.as_deref() == Some(&[1][..]);
        if std::env::var_os("ZUSTC_FRONT_PART_VERIFY").is_some() {
            assert_eq!(hit, ascii(), "internal: Unicode identifier scan differs from the whole source");
        }
        hit
    }

    /// The byte range of the dependencies' part in a text whose lines are the source's: from the start of the line
    /// after the crate's own to the end of the source's last newline
    pub(crate) fn range(&self, t: &str) -> Option<(usize, usize)> {
        if !self.active() {
            return None;
        }
        // (32 bytes at a time (newlines): the text is megabytes, and each part's scan asks for the range)
        let b = t.as_bytes();
        let a = crate::newlines::after_nth(b, self.own_lines)?;
        let z = a + crate::newlines::after_nth(&b[a..], self.newlines.checked_sub(self.own_lines)?)?;
        Some((a, z))
    }

    /// Preprocessing keeps each dependency's source lines. Split independent
    /// interfaces separately so an edit in one doesn't force re-lexing the rest.
    /// If a caller supplied no layout, keep a single dependency part.
    pub(crate) fn interfaces(&self, src: &str, a: usize, z: usize) -> Option<Vec<(usize, usize, usize)>> {
        if self.dependency_ends.len() < 2 || self.dependency_ends.last() != Some(&self.newlines) {
            return Some(vec![(a, z, self.own_lines)]);
        }
        let mut ranges = Vec::with_capacity(self.dependency_ends.len());
        let (mut from, mut lines) = (a, self.own_lines);
        for &end in &self.dependency_ends {
            let n = end.checked_sub(lines)?;
            let to = if end == self.newlines { z } else {
                from + crate::newlines::after_nth(&src.as_bytes()[from..z], n)?
            };
            if from >= to { return None; }
            ranges.push((from, to, lines));
            (from, lines) = (to, end);
        }
        Some(ranges)
    }

    /// The key of the text after the dependencies' part in t (z, range's end, to t's end), when it is long enough to
    /// be kept by its text as the part is: the items preprocessing hoists out of fn bodies, the dependencies' (whose
    /// interfaces have many) after the crate's own. The same at the next build unless an edit changes a hoisted item
    /// or moves the dependencies' lines (each hoisted item's mark names its line), when it is read again
    pub(crate) fn tail_key(&self, t: &str, z: usize) -> Option<crate::key::Key> {
        let tail = t.as_bytes().get(z..)?;
        (tail.len() >= 1 << 14).then(|| crate::key::text_key(tail))
    }

    /// Read large item records in place. A hit doesn't need a second copy
    /// of every identifier offset before read_items relocates the items.
    fn get_bytes(&mut self, key: crate::key::Key, make: impl FnOnce() -> Option<Vec<u8>>) -> Option<&[u8]> {
        use std::collections::hash_map::Entry;
        self.used.insert(key);
        let bytes = match self.kept.entry(key) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => {
                let bytes = make()?;
                self.fresh = true;
                e.insert(bytes)
            }
        };
        Some(bytes.as_slice())
    }

    pub(crate) fn get_or(&mut self, key: crate::key::Key, make: impl FnOnce() -> Option<Vec<u8>>) -> Option<Vec<u8>> {
        self.get_bytes(key, make).map(|v| v.to_vec())
    }

    pub(crate) fn get_bool(&mut self, key: crate::key::Key, make: impl FnOnce() -> bool) -> bool {
        self.get_bytes(key, || Some(vec![make() as u8])).is_some_and(|b| b == [1])
    }

    /// The record of what was asked for in this build
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = DEP_RECORD_MAGIC.to_vec();
        b.extend_from_slice(&self.compiler.to_le_bytes());
        let mut keys: Vec<_> = self.used.iter().filter(|k| self.kept.contains_key(*k)).collect();
        keys.sort();
        b.extend_from_slice(&(keys.len() as u64).to_le_bytes());
        for k in keys {
            let v = &self.kept[k];
            b.extend_from_slice(&k.to_le_bytes());
            b.extend_from_slice(&(v.len() as u64).to_le_bytes());
            b.extend_from_slice(v);
        }
        b
    }

    /// The kept results of a record (to_bytes); none when it does not read
    pub fn read(&mut self, b: &[u8]) {
        self.kept.clear();
        let Some(mut r) = b.strip_prefix(DEP_RECORD_MAGIC) else { return };
        let mut take = |n: usize| -> Option<&[u8]> {
            let (a, rest) = r.split_at_checked(n)?;
            r = rest;
            Some(a)
        };
        let mut kept = crate::fxhash::FxMap::default();
        let compiler = self.compiler;
        let ok = (|| -> Option<()> {
            if crate::key::Key::from_le_bytes(take(16)?.try_into().ok()?) != compiler {
                return None;
            }
            let n = u64::from_le_bytes(take(8)?.try_into().ok()?);
            for _ in 0..n {
                let k = crate::key::Key::from_le_bytes(take(16)?.try_into().ok()?);
                let len = u64::from_le_bytes(take(8)?.try_into().ok()?) as usize;
                kept.insert(k, take(len)?.to_vec());
            }
            Some(())
        })();
        if ok.is_some() {
            self.kept = kept;
        }
    }
}

fn put_u32(b: &mut Vec<u8>, v: u32) {
    b.extend_from_slice(&v.to_le_bytes());
}

/// Items as bytes (read_items); None when a position does not fit in 32 bits
fn put_items(items: &[SrcItem]) -> Option<Vec<u8>> {
    encode_items::<false>(items)
}

// Standalone tables are compressed as one block. Relative offsets
// preserve repeated patterns between items at different positions.
fn encode_items<const RELATIVE: bool>(items: &[SrcItem]) -> Option<Vec<u8>> {
    let mut b = Vec::with_capacity(items.len() * 48);
    let count = u32::try_from(items.len()).ok()?;
    // Keep incompressible hashes together. The high bit of the item
    // count distinguishes older flat tables with interleaved hashes.
    if RELATIVE && count >> 31 != 0 { return None; }
    put_u32(&mut b, count | (u32::from(RELATIVE) << 31));
    if RELATIVE {
        for it in items {
            b.extend_from_slice(&it.hash.to_le_bytes());
        }
    }
    let (mut pos, mut row) = (0u32, 0u32);
    for it in items {
        let start = u32::try_from(it.start).ok()?;
        let end = u32::try_from(it.end).ok()?;
        let line = u32::try_from(it.line).ok()?;
        if RELATIVE {
            put_u32(&mut b, start.wrapping_sub(pos));
            put_u32(&mut b, end.checked_sub(start)?);
            put_u32(&mut b, line.wrapping_sub(row));
            (pos, row) = (start, line);
        } else {
            put_u32(&mut b, start);
            put_u32(&mut b, end);
            put_u32(&mut b, line);
            b.extend_from_slice(&it.hash.to_le_bytes());
        }
        let (tag, h) = match it.kind {
            ItemKind::Normal => (0u8, 0),
            ItemKind::ImplHeader => (1, 0),
            ItemKind::ImplMember(h) => (2, h),
            ItemKind::TraitHeader => (3, 0),
            ItemKind::TraitMember(h) => (4, h),
            ItemKind::InnerAttr => (5, 0),
        };
        // (and the definition's hash after the item's, where it is another: tag's high bit)
        // (and its shape's two keys after that: the next bit)
        let own_def = it.def_hash != it.hash;
        b.push(tag | u8::from(own_def) << 7 | u8::from(it.shape.is_some()) << 6);
        if own_def {
            b.extend_from_slice(&it.def_hash.to_le_bytes());
        }
        if let Some(sh) = &it.shape {
            b.extend_from_slice(&sh.0.to_le_bytes());
            b.extend_from_slice(&sh.1.to_le_bytes());
        }
        put_u32(&mut b, h);
        b.push(it.float_literal as u8);
        put_u32(&mut b, u32::try_from(it.idents.len()).ok()?);
        let base = if RELATIVE { it.start as u32 } else { 0 };
        for &(x, y) in &it.idents {
            put_u32(&mut b, x.checked_sub(base)?);
            put_u32(&mut b, y.checked_sub(base)?);
        }
    }
    Some(b)
}

/// put_items' items, moved by `at` bytes, `lines` lines and `n` items (the index of a member's header)
fn read_items(b: &[u8], at: usize, lines: usize, n: u32) -> Option<Vec<SrcItem>> {
    decode_items::<false>(b, at, lines, n)
}

fn decode_items<const RELATIVE: bool>(b: &[u8], at: usize, lines: usize, n: u32) -> Option<Vec<SrcItem>> {
    let mut r = b;
    let mut take = |k: usize| -> Option<&[u8]> {
        let (a, rest) = r.split_at_checked(k)?;
        r = rest;
        Some(a)
    };
    let count = u32::from_le_bytes(take(4)?.try_into().ok()?);
    let split = RELATIVE && count >> 31 != 0;
    let count = if split { count & 0x7fff_ffff } else { count } as usize;
    if count > b.len() / 38 { return None; }
    let mut hashes = if split { take(count * 16)? } else { &[] }.chunks_exact(16);
    let mut out = Vec::with_capacity(count);
    let (mut pos, mut row) = (0u32, 0u32);
    for _ in 0..count {
        let start = u32::from_le_bytes(take(4)?.try_into().ok()?);
        let end = u32::from_le_bytes(take(4)?.try_into().ok()?);
        let line = u32::from_le_bytes(take(4)?.try_into().ok()?);
        let (start, end, line, hash) = if split {
            pos = pos.wrapping_add(start);
            row = row.wrapping_add(line);
            (pos, pos.checked_add(end)?, row, hashes.next()?)
        } else {
            (start, end, line, take(16)?)
        };
        let (start, end, line) = (start as usize + at, end as usize + at, line as usize + lines);
        let hash = crate::key::Key::from_le_bytes(hash.try_into().ok()?);
        let tag = take(1)?[0];
        let def_hash = if tag & 0x80 != 0 { crate::key::Key::from_le_bytes(take(16)?.try_into().ok()?) } else { hash };
        let shape = if tag & 0x40 != 0 {
            let a = crate::key::Key::from_le_bytes(take(16)?.try_into().ok()?);
            Some(Box::new((a, crate::key::Key::from_le_bytes(take(16)?.try_into().ok()?))))
        } else {
            None
        };
        let tag = tag & 0x3f;
        let h = u32::from_le_bytes(take(4)?.try_into().ok()?) + n;
        let kind = match tag {
            0 => ItemKind::Normal,
            1 => ItemKind::ImplHeader,
            2 => ItemKind::ImplMember(h),
            3 => ItemKind::TraitHeader,
            4 => ItemKind::TraitMember(h),
            5 => ItemKind::InnerAttr,
            _ => return None,
        };
        let float_literal = take(1)?[0] == 1;
        let ni = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
        let raw = take(ni * 8)?;
        let at = if RELATIVE { start as u32 } else { at as u32 };
        let idents = raw.chunks_exact(8).map(|c| (u32::from_le_bytes(c[0..4].try_into().unwrap()) + at, u32::from_le_bytes(c[4..8].try_into().unwrap()) + at)).collect();
        out.push(SrcItem { start, end, line, hash, def_hash, shape, idents, float_literal, kind });
    }
    r.is_empty().then_some(out)
}

/// items moved by `at` bytes, `lines` lines and `n` items (the index of a member's header)
fn moved(items: Vec<SrcItem>, at: usize, lines: usize, n: u32) -> impl Iterator<Item = SrcItem> {
    items.into_iter().map(move |mut it| {
        it.start += at;
        it.end += at;
        it.line += lines;
        for x in &mut it.idents {
            x.0 += at as u32;
            x.1 += at as u32;
        }
        it.kind = match it.kind {
            ItemKind::ImplMember(h) => ItemKind::ImplMember(h + n),
            ItemKind::TraitMember(h) => ItemKind::TraitMember(h + n),
            k => k,
        };
        it
    })
}

/// Hoisting records the original line in a block comment before each
/// item. An edit above the dependency changes those comments, even
/// when not a single item has changed. Cache the split in coordinates
/// with one digit per mark, then restore all byte positions. Never
/// elide a digit in an item (e.g. the same text in a raw string).
fn split_marked_tail(tail: &str, deps: &mut DepMemo, base: usize, lines: usize, n: u32) -> Option<Vec<SrcItem>> {
    use crate::prep::{HOIST_MARK, hoist_mark_starts};
    let mut marks = hoist_mark_starts(tail).peekable();
    marks.peek()?;
    let mut normalized = String::with_capacity(tail.len());
    let mut changes = Vec::new();
    let mut cursor = 0;
    for mark in marks {
        let digits = mark + HOIST_MARK.len();
        let len = tail.as_bytes()[digits..].iter().take_while(|b| b.is_ascii_digit()).count();
        if len == 0 || !tail[digits + len..].starts_with("*/") { return None; }
        normalized.push_str(&tail[cursor..digits]);
        cursor = digits + len;
        normalized.push('0');
        changes.push((normalized.len() - 1, cursor - normalized.len()));
    }
    normalized.push_str(&tail[cursor..]);
    let mut h = crate::key::KeyHasher::new();
    h.add("front: items between hoist marks 1");
    h.add(&crate::key::text_key(normalized.as_bytes()));
    let bytes = deps.get_bytes(h.finish(), || {
        let items = lexer::split(&normalized).ok()?;
        for item in &items {
            let i = changes.partition_point(|&(at, _)| at < item.start);
            if changes.get(i).is_some_and(|&(at, _)| at < item.end) { return None; }
        }
        put_items(&items)
    })?;
    let mut items = read_items(bytes, base, lines, n)?;
    let mut next = 0;
    let mut shift = 0;
    for item in &mut items {
        while next < changes.len() && base + changes[next].0 < item.start {
            shift = changes[next].1;
            next += 1;
        }
        item.start += shift;
        item.end += shift;
        if shift != 0 {
            for (lo, hi) in &mut item.idents {
                *lo += shift as u32;
                *hi += shift as u32;
            }
        }
    }
    Some(items)
}

/// lexer::split of a text whose lines are a workspace crate's source (DepMemo), by part: the crate's own lines, the
/// dependencies' (kept by their text's key) and the rest, each split as a text of its own and put together. None
/// when the text has no such part, or a part does not split (the whole text's split gives the error)
fn split_by_part(src: &str, deps: &mut DepMemo) -> Option<Vec<SrcItem>> {
    let (a, z) = deps.range(src)?;
    let own = lexer::split(&src[..a]).ok()?;
    let mut out = own;
    for (from, to, lines) in deps.interfaces(src, a, z)? {
        let part = &src[from..to];
        let mut h = crate::key::KeyHasher::new();
        h.add("front: dependency items 4");
        h.add(&crate::key::text_key(part.as_bytes()));
        let bytes = deps.get_bytes(h.finish(), || put_items(&lexer::split(part).ok()?))?;
        out.extend(read_items(bytes, from, lines, out.len() as u32)?);
    }
    // Hoisted items follow the dependencies. Cache a long tail separately.
    let n1 = out.len() as u32;
    let lines = deps.newlines;
    let tail = &src[z..];
    if tail.len() >= 1 << 14 && let Some(items) = split_marked_tail(tail, deps, z, lines, n1) {
        out.extend(items);
    } else if let Some(t) = deps.tail_key(src, z) {
        let mut h = crate::key::KeyHasher::new();
        h.add("front: the items after the dependency items 3");
        h.add(&t);
        let bytes = deps.get_bytes(h.finish(), || put_items(&lexer::split(tail).ok()?))?;
        out.extend(read_items(bytes, z, lines, n1)?);
    } else {
        out.extend(moved(lexer::split(tail).ok()?, z, lines, n1));
    }
    if std::env::var_os("ZUSTC_FRONT_PART_VERIFY").is_some() && !lexer::split(src).is_ok_and(|w| same_items(&w, &out)) {
        panic!("internal: the split by part differs from the whole text's");
    }
    Some(out)
}

fn clone_item(it: &SrcItem) -> SrcItem {
    SrcItem { start: it.start, end: it.end, line: it.line, hash: it.hash, def_hash: it.def_hash, shape: it.shape.clone(), idents: it.idents.clone(), float_literal: it.float_literal, kind: it.kind }
}

/// (a shape is its item's text's, as the hashes are, where both have one: the prelude's items have none, the
/// program's deep hashes taking it only for the crate's own definitions)
fn same_items(a: &[SrcItem], b: &[SrcItem]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.start == b.start && a.end == b.end && a.line == b.line && a.hash == b.hash && a.def_hash == b.def_hash
        && (a.shape.is_none() || b.shape.is_none() || a.shape == b.shape) && a.idents == b.idents && a.kind == b.kind)
}

fn count_nl(b: &[u8]) -> usize {
    b.iter().filter(|&&c| c == b'\n').count()
}

/// Builds lexer::split incrementally from the previous input and result: the items of the unchanged parts before and after are used as they are (those after with their positions shifted),
/// and only the middle is split again. The boundaries are the starts of top-level items beginning after whitespace (impl / trait blocks as a whole).
/// When the end of the middle may be inside a comment or a string, or when split fails, the whole is split
#[doc(hidden)]
pub fn split_inc(src: &str, memo: &mut Option<(String, Vec<SrcItem>)>) -> R<Vec<SrcItem>> {
    split_inc_in(src, memo, &mut DepMemo::default())
}

/// split_inc, of a text whose dependencies' part (deps) is split by part (split_by_part) rather than as the middle of
/// a change from the last text, which spans the part when a rewrite is made through it
fn split_inc_in(src: &str, memo: &mut Option<(String, Vec<SrcItem>)>, deps: &mut DepMemo) -> R<Vec<SrcItem>> {
    let r = match memo.as_ref() {
        _ if deps.active() => split_by_part(src, deps),
        Some((old, items)) if std::env::var_os("ZUSTC_NO_SPLIT_INC").is_none() => split_diff(old, items, src),
        _ => None,
    };
    let items = match r {
        Some(v) => v,
        None => lexer::split(src)?,
    };
    if std::env::var_os("ZUSTC_SPLIT_VERIFY").is_some() {
        if !same_items(&lexer::split(src)?, &items) {
            return Err("internal: incremental split differs from the full split".into());
        }
    }
    // (not for a text split by part: the next is too, and a copy of a large program's items costs as much)
    *memo = if deps.active() { None } else { Some((src.to_string(), items.iter().map(clone_item).collect())) };
    Ok(items)
}

fn split_diff(old: &str, items: &[SrcItem], new: &str) -> Option<Vec<SrcItem>> {
    let (p, n) = (old.as_bytes(), new.as_bytes());
    if p == n {
        return Some(items.iter().map(clone_item).collect());
    }
    let lim = p.len().min(n.len());
    let mut pre = 0;
    while pre < lim && p[pre] == n[pre] {
        pre += 1;
    }
    let mut suf = 0;
    while suf < lim - pre && p[p.len() - 1 - suf] == n[n.len() - 1 - suf] {
        suf += 1;
    }
    // Boundaries: (item index, position)
    let mut groups: Vec<(usize, usize)> = vec![];
    for (k, it) in items.iter().enumerate() {
        let top = !matches!(it.kind, ItemKind::ImplMember(_) | ItemKind::TraitMember(_));
        if top && (it.start == 0 || p[it.start - 1].is_ascii_whitespace()) {
            groups.push((k, it.start));
        }
    }
    // Before: those whose boundary range (up to the next boundary) lies before the changed part
    let mut j = 0;
    while j + 1 < groups.len() && groups[j + 1].1 <= pre {
        j += 1;
    }
    // (groups[j] contains the changed part; if what precedes the first item changed, from the beginning)
    let (keep_n, a) = if groups.is_empty() || groups[j].1 > pre { (0, 0) } else { (groups[j].0, groups[j].1) };
    // After: the first boundary starting after the changed part
    let chg_end = p.len() - suf;
    let m = groups.iter().position(|g| g.1 > chg_end && g.1 > a);
    let (tail_k, b_old) = match m {
        Some(m) => (groups[m].0, groups[m].1),
        None => (items.len(), p.len()),
    };
    let b_new = (b_old + n.len()).checked_sub(p.len())?;
    if b_new < a {
        return None;
    }
    let mid = &new[a..b_new];
    // (a doc comment before `a` documents what the middle starts with: an item, unless the edit left `}` / `;` / `,`
    // there (E0585), which the full split reports)
    if a > 0 && mid.trim_start().starts_with(['}', ';', ',']) {
        return None;
    }
    let mut mids = lexer::split(mid).ok()?;
    // (after the items at the end of the middle: if there is anything that may have left a comment or string open, do not use it)
    let last_end = mids.last().map(|x| x.end).unwrap_or(0);
    let gap = &mid.as_bytes()[last_end..];
    if gap.windows(2).any(|w| w == b"/*") || gap.iter().any(|&c| c == b'"' || c == b'\'' || c == b'#') {
        return None;
    }
    let mut out: Vec<SrcItem> = Vec::with_capacity(keep_n + mids.len() + items.len() - tail_k);
    out.extend(items[..keep_n].iter().map(clone_item));
    let lines_a = count_nl(&n[..a]);
    for it in &mut mids {
        it.start += a;
        it.end += a;
        it.line += lines_a;
        for x in &mut it.idents {
            x.0 += a as u32;
            x.1 += a as u32;
        }
        it.kind = match it.kind {
            ItemKind::ImplMember(h) => ItemKind::ImplMember(h + keep_n as u32),
            ItemKind::TraitMember(h) => ItemKind::TraitMember(h + keep_n as u32),
            k => k,
        };
    }
    out.extend(mids);
    let dk = out.len() as i64 - tail_k as i64;
    let dpos = n.len() as i64 - p.len() as i64;
    let dline = count_nl(&n[..b_new]) as i64 - count_nl(&p[..b_old]) as i64;
    for it in &items[tail_k..] {
        let mut x = clone_item(it);
        x.start = (x.start as i64 + dpos) as usize;
        x.end = (x.end as i64 + dpos) as usize;
        x.line = (x.line as i64 + dline) as usize;
        for y in &mut x.idents {
            y.0 = (y.0 as i64 + dpos) as u32;
            y.1 = (y.1 as i64 + dpos) as u32;
        }
        x.kind = match x.kind {
            ItemKind::ImplMember(h) => ItemKind::ImplMember((h as i64 + dk) as u32),
            ItemKind::TraitMember(h) => ItemKind::TraitMember((h as i64 + dk) as u32),
            k => k,
        };
        out.push(x);
    }
    Some(out)
}

/// crates: the names of the crate modules in the source (lexer::rename_module_collisions_in)
/// fix: the places whose columns shifted from renaming modules (lexer::rename_module_collisions_fix)
/// cfg: the settings for evaluating `#[cfg(..)]` in the macro expansions
/// The fourth return value is the first line of the prelude (line in the prelude = line of the joined source - this)
pub fn with_prelude_in(src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, cfg: Option<&crate::cfg::CfgSet>, cache: &mut FrontMemo) -> R<(String, Vec<SrcItem>, usize, usize)> {
    with_prelude_with_spans(src, crates, fix, cfg, cache, None)
}

/// For large standalone files which preparation leaves byte-for-byte alone,
/// keep the split and the selected prelude. Accept decimal initializer
/// edits and inserted scalar statements that preserve the selection.
/// Re-split the changed function, including its hashes. The usual
/// analysis, type checking and codegen still apply.
type Prepared = (String, Vec<SrcItem>, usize, usize);

fn common_prefix(a: &[u8], b: &[u8]) -> usize {
    let common = a.chunks_exact(64).zip(b.chunks_exact(64)).take_while(|(a, b)| a == b).count() * 64;
    common + a[common..].iter().zip(&b[common..]).take_while(|(a, b)| a == b).count()
}

// A new block of statements made of control flow, integer literals,
// comparisons and existing scalar parameters does not require any
// imports or new prelude members. Only at a line boundary immediately
// inside the body: never a continuation of a token or a comment. The
// whole function is still split, parsed, checked and compiled as usual.
fn scalar_statements(header: &str, addition: &str) -> bool {
    let Some(parameters) = header.strip_suffix('{').and_then(|s| s.split_once('('))
        .and_then(|(_, s)| s.split_once(')')).map(|(s, _)| s) else { return false };
    if !addition.is_ascii() || !addition.ends_with('\n') || addition.len() > 4096 {
        return false;
    }
    let scalar = |word: &str| parameters.split(',').any(|param| {
        let Some((name, ty)) = param.split_once(':') else { return false };
        name.trim() == word && matches!(ty.trim(), "bool" | "u8" | "u16" | "u32" | "u64" | "usize" | "i8" | "i16" | "i32" | "i64" | "isize")
    });
    let mut stack = Vec::new();
    let mut prev = "";
    // Check the entire spelling, including tokens the lexer could skip.
    if !addition.bytes().all(|b| b.is_ascii_alphanumeric() || b.is_ascii_whitespace() || b"_{}();=<>".contains(&b)) {
        return false;
    }
    for &(_, a, b) in crate::lexer::tokenize_shared(addition.as_bytes()).iter() {
        let token = &addition[a..b];
        match token {
            "{" => stack.push("}"),
            "(" if !scalar(prev) => stack.push(")"),
            "}" | ")" if stack.pop() == Some(token) => {}
            "if" | "return" | "else" | "true" | "false" | ";" | "=" | "<" | ">" => {}
            _ if token.bytes().all(|b| b.is_ascii_digit()) || scalar(token) => {}
            _ => return false,
        }
        prev = token;
    }
    stack.is_empty() && matches!(prev, "}" | ";")
}

fn decimal_edit(old: &str, new: &str, at: usize) -> Option<usize> {
    let (a, b) = (old.as_bytes(), new.as_bytes());
    let start = a[..at].iter().rposition(|c| !c.is_ascii_digit())? + 1;
    let tail = |s: &[u8]| s[start..].iter().position(|c| !c.is_ascii_digit()).map(|k| start + k);
    let (x, y) = (tail(a)?, tail(b)?);
    if x == start || y == start || a[x..] != b[y..] || a[x] != b';' || !old.get(..start)?.trim_end().ends_with('=') {
        return None;
    }
    Some(start)
}

const MAX_FLAT: usize = 64 << 20;

fn read_flat(bytes: &[u8], key: u128, src: &str) -> Option<(Prepared, bool)> {
    use crate::key::text_key;
    let (sum, bytes) = bytes.split_at_checked(16)?;
    if sum != text_key(bytes).to_le_bytes() {
        return None;
    }
    let (hdr, bytes) = bytes.split_at_checked(33)?;
    if hdr[..16] != key.to_le_bytes() {
        return None;
    }
    let word = |i| u32::from_le_bytes(hdr[i..i + 4].try_into().unwrap()) as usize;
    let (len, full, user, lines) = (word(16), word(20), word(24), word(28));
    let associated_trait = hdr[32] != 0;
    let decoded = crate::cache_codec::unpack(bytes, MAX_FLAT)?;
    let (text, encoded) = decoded.split_at_checked(full)?;
    let (old, extra) = text.split_at_checked(len)?;
    let same = crate::key::same_bytes(old, src.as_bytes());
    let mut items = decode_items::<true>(encoded, 0, 0, 0)?;
    let mut lines = lines;
    if !same {
        let at = common_prefix(old, src.as_bytes());
        let mut extra_lines = 0;
        let at = if let Some(at) = decimal_edit(std::str::from_utf8(old).ok()?, src, at) {
            at
        } else {
            let start = old[..at].iter().rposition(|b| *b == b'\n')? + 1;
            let end = start.checked_add(src.len().checked_sub(len)?)?;
            if !crate::key::same_bytes(&old[start..], &src.as_bytes()[end..]) {
                return None;
            }
            let i = items.get(..user)?.iter().find(|it| it.start < start && it.end > start)?;
            let header = src.get(i.start..start)?.trim_end();
            let addition = src.get(start..end)?;
            // "if" can also affect debug formatter selection. Require
            // the keyword to be present already, in this same body.
            if addition.contains("if") && !old.get(i.start..i.end)?.split(|&c| !c.is_ascii_alphanumeric() && c != b'_').any(|w| w == b"if") {
                return None;
            }
            if header.matches('{').count() != 1 || !scalar_statements(header, addition) {
                return None;
            }
            extra_lines = crate::newlines::count(addition.as_bytes());
            start
        };
        let i = items.get(..user)?.iter().position(|it| it.start <= at && it.end > at)?;
        let it = &items[i];
        let end = (it.end + src.len()).checked_sub(len)?;
        let body = src.get(it.start..end)?;
        if it.kind != ItemKind::Normal
            || !body.starts_with("fn ")
            || !body[..at - it.start].contains('{')
            || body.contains(['"', '\''])
            || body.contains("//")
            || body.contains("/*")
        {
            return None;
        }
        let mut one = lexer::split(body).ok()?;
        if one.len() != 1 || one[0].end != body.len() || one[0].kind != ItemKind::Normal {
            return None;
        }
        let next = one.pop()?;
        let mut changed = moved(vec![next], it.start, it.line - 1, 0);
        items[i] = changed.next()?;
        if len != src.len() {
            if lines != 0 {
                lines += extra_lines;
            }
            for it in &mut items[i + 1..] {
                it.line += extra_lines;
                it.start = it.start + src.len() - len;
                it.end = it.end + src.len() - len;
                for (a, b) in &mut it.idents {
                    *a = (*a as usize + src.len() - len) as u32;
                    *b = (*b as usize + src.len() - len) as u32;
                }
            }
        }
    }
    let mut text = String::with_capacity(src.len() + extra.len());
    text.push_str(src);
    text.push_str(std::str::from_utf8(extra).ok()?);
    Some(((text, items, user, lines), associated_trait))
}

fn write_flat(key: u128, src: &str, result: &Prepared, associated_trait: bool) -> Option<Vec<u8>> {
    let (text, items, user, lines) = result;
    if crate::key::after_source(text, src).is_none()
        || (*lines == 0 && text.len() != src.len())
        || (*lines > 0
            && (*lines != crate::newlines::count(src.as_bytes()) + 1 || text.as_bytes().get(src.len()) != Some(&b'\n')))
    {
        return None;
    }
    let mut bytes = Vec::with_capacity(49 + text.len());
    bytes.extend_from_slice(&[0; 16]);
    bytes.extend_from_slice(&key.to_le_bytes());
    for n in [src.len(), text.len(), *user, *lines] {
        put_u32(&mut bytes, u32::try_from(n).ok()?);
    }
    // The session consults this selection result before checking bindings
    // such as Iterator<Item = T>. The item list alone does not preserve it.
    bytes.push(associated_trait as u8);
    let table = encode_items::<true>(items)?;
    let n = text.len().checked_add(table.len())?;
    if n > MAX_FLAT { return None; }
    let mut payload = Vec::with_capacity(n);
    payload.extend_from_slice(text.as_bytes());
    payload.extend_from_slice(&table);
    crate::cache_codec::pack(&mut bytes, &payload);
    let sum = crate::key::text_key(&bytes[16..]);
    bytes[..16].copy_from_slice(&sum.to_le_bytes());
    Some(bytes)
}

pub fn with_prelude_with_spans(
    src: &str,
    crates: &[String],
    fix: &mut Vec<(u32, u32, i32)>,
    cfg: Option<&crate::cfg::CfgSet>,
    cache: &mut FrontMemo,
    spans: Option<&mut crate::macro_spans::MacroSpans>,
) -> R<(String, Vec<SrcItem>, usize, usize)> {
    let flat = cache.flat_path.take().filter(|_| {
        cache.split.is_none()
            && cache.prep.calls() == 0
            && spans.is_none()
            && crates.is_empty()
            && memchr::memchr2(b'!', b'#', src.as_bytes()).is_none()
            && memchr::memmem::find(src.as_bytes(), b"mod ").is_none()
    });
    let Some((path, compiler)) = flat else {
        return prepare(src, crates, fix, cfg, cache, spans);
    };
    let mut h = crate::key::KeyHasher::new();
    h.add("flat-3");
    h.add(&compiler);
    h.add(&crate::prep_spec::key(0, crates, cfg, false, false, false));
    let key = h.finish();
    if let Ok(bytes) = std::fs::read(&path)
        && let Some((result, associated_trait)) = read_flat(&bytes, key, src)
    {
        if std::env::var_os("ZUSTC_SPLIT_VERIFY").is_some() {
            let full = prepare(src, crates, fix, cfg, cache, spans)?;
            assert_eq!(associated_trait, cache.sel.associated_trait);
            assert!(full.0 == result.0 && same_items(&full.1, &result.1) && full.2 == result.2 && full.3 == result.3);
        }
        cache.sel.associated_trait = associated_trait;
        cache.sel.user_items = result.2;
        return Ok(result);
    }
    let result = prepare(src, crates, fix, cfg, cache, spans)?;
    if fix.is_empty()
        && cache.prep.module_scope_source.is_none()
        && cache.prep.expanded_lint_source.is_none()
        && let Some(bytes) = write_flat(key, src, &result, cache.sel.associated_trait)
    {
        let _ = crate::fsw::write(&path, &bytes);
    }
    Ok(result)
}

/// Pair a single-symbol global assembly definition with its custom-ABI
/// declaration. Keep the assembler input on the normal naked-body path,
/// which checks instructions and refuses arbitrary assembler directives.
#[cold]
fn lower_asm_definition(src: &str, items: &[SrcItem], spans: Option<&mut crate::macro_spans::MacroSpans>) -> Option<String> {
    use crate::macro_text::{literal_string, split_top, strip_delims};
    let mut definitions = crate::fxhash::FxMap::default();
    let mut decls = Vec::new();
    for it in items.iter().filter(|it| it.kind == ItemKind::Normal) {
        let text = &src[it.start..it.end];
        if text.starts_with("global_asm") {
            let file = crate::parse::parse_file(text).ok()?;
            let [item] = file.items.as_slice() else { return None };
            let crate::parse::ItemKind::Macro(path, group) = &item.kind else { return None };
            if path.segs.last()?.name != "global_asm" { return None }
            let mut parts = split_top(strip_delims(group)?, ",")?;
            if parts.last()?.trim().is_empty() { parts.pop(); }
            let [global, label, code @ .., operand] = parts.as_slice() else { return None };
            let name = operand.trim().strip_prefix("sym ")?.trim();
            let global = literal_string(global.trim())?;
            let label = literal_string(label.trim())?;
            if !matches!(global.split_whitespace().collect::<Vec<_>>().as_slice(), [".globl" | ".global", "{0}"])
                || label.trim() != "{0}:" || code.is_empty() || definitions.contains_key(name)
            {
                return None;
            }
            let mut lines = Vec::new();
            for line in code {
                let value = literal_string(line.trim())?;
                lines.push(format!("{value:?}"));
            }
            definitions.insert(name.to_owned(), (it, lines.join(", ")));
        } else if text.contains("extern") && text.contains("\"custom\"") {
            let tokens = lexer::tokenize(text.as_bytes());
            let words: Vec<_> = tokens.iter().map(|&(_, a, b)| &text[a..b]).collect();
            if let ["unsafe", "extern", "\"custom\"", "{", "fn", name, "(", ")", ";", "}"] = words.as_slice() {
                decls.push((*name, it));
            }
        }
    }
    let mut edits = Vec::new();
    for (name, decl) in decls {
        let Some((def, body)) = definitions.remove(name) else { continue };
        let code = format!("#[unsafe(no_mangle)] #[unsafe(naked)] unsafe extern \"custom\" fn {name}() {{ naked_asm!({body}); }}");
        edits.push((def, String::new()));
        edits.push((decl, code));
    }
    if edits.is_empty() { return None }
    edits.sort_by_key(|(item, _)| item.start);
    let mut changes = Vec::new();
    let mut out = String::new();
    let mut at = 0;
    for (item, mut code) in edits {
        code.extend(src[item.start..item.end].matches('\n').map(|_| '\n'));
        out.push_str(&src[at..item.start]);
        out.push_str(&code);
        changes.push((item.start, item.end, code.len()));
        at = item.end;
    }
    out.push_str(&src[at..]);
    if let Some(spans) = spans { spans.rewrite(changes.iter().copied()); }
    lexer::note_rewrite(src.as_bytes(), out.as_bytes(), &changes);
    Some(out)
}

fn prepare(
    src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, cfg: Option<&crate::cfg::CfgSet>, cache: &mut FrontMemo,
    mut spans: Option<&mut crate::macro_spans::MacroSpans>,
) -> R<Prepared> {
    let mut tm = Timer { on: std::env::var_os("ZUSTC_PROF").is_some(), last: now_ns(), start: now_ns() };
    let src_tokens = std::cell::OnceCell::new();
    // (std_renames' result predicted from the last build's record, verified beside the analysis, or found here)
    let renamed = match crate::prep::guess_renamed(src, crates, cfg, &mut cache.prep, spans.as_deref()) {
        Some(r) => Some(r),
        None => crate::prep::std_renames_noting(src, &src_tokens, &mut cache.prep),
    };
    cache.src_tokens = src_tokens.into_inner();
    cache.src_tokens_rx = None;
    cache.prep.raw_tokens = None;
    let src: &str = renamed.as_deref().unwrap_or(src);
    // (the source before prep flattens its modules: their names)
    let orig = src;
    let pre = crate::prep::prep_with_spans(src, crates, fix, cfg, &mut cache.prep, spans.as_deref_mut())?;
    cache.src_tokens_rx = cache.prep.raw_tokens.take();
    let mut local_spans = (spans.is_none() && cache.prep.module_scope_source.is_some())
        .then(|| crate::macro_spans::MacroSpans::new(0));
    let mut spans = spans.or(local_spans.as_mut());
    if let (Some(spans), Some(scope)) = (spans.as_deref_mut(), &mut cache.prep.module_scope_source) {
        spans.scope_offsets = Some(std::mem::take(&mut scope.offsets));
    }
    tm.lap("prep", String::new());
    // (`std::os::unix::net::SocketAddr` by the prelude's name for it: a text of the same length)
    let pre = match crate::prelude::unix_socket_addr(&pre) {
        Some(r) => r,
        None => pre,
    };
    let mut items = split_inc_in(&pre, &mut cache.split, &mut cache.deps)?;
    // Both lowerings require an item with a specific prefix. Check the
    // item starts together instead of scanning every function body twice.
    // Replacing an assembly declaration never introduces an async fn.
    let (mut has_asm, mut has_async) = (false, false);
    for it in &items {
        match pre.as_bytes().get(it.start) {
            Some(b'g') if !has_asm => has_asm = pre[it.start..it.end].starts_with("global_asm"),
            Some(b'a') if !has_async => has_async = pre[it.start..it.end].starts_with("async fn "),
            _ => {}
        }
        if has_asm && has_async { break }
    }
    let pre = if has_asm
        && let Some(s) = lower_asm_definition(&pre, &items, spans.as_deref_mut())
    {
        items = split_inc_in(&s, &mut cache.split, &mut cache.deps)?;
        s
    } else { pre };
    let pre = if has_async
        && let Some(s) = crate::inline_future::lower(&pre, &items, spans.as_deref_mut())
    {
        items = split_inc_in(&s, &mut cache.split, &mut cache.deps)?;
        s
    } else { pre };
    // (the program's types named as the prelude's: renamed, and split again)
    let pre = match crate::prelude::rename_user_collisions_with_spans(&pre, &items, orig, crates, spans.as_deref_mut()) {
        Some(r) => {
            items = split_inc_in(&r, &mut cache.split, &mut cache.deps)?;
            r
        }
        None => pre,
    };
    // (the prelude's types the program defines for itself, renamed in the prelude below; the program's std paths to
    // one name the prelude's: rewritten, and split again (rare: a type of the program's named as one, and a std path))
    let defined = crate::prelude::shadowed_defs_by_part(&pre, &items, &mut cache.deps);
    let to_shadowed = crate::prelude::std_paths_to_shadowed_in(&pre, &defined, orig, crates, spans.as_deref_mut(), &mut cache.deps);
    if let (Some(spans), Some(scope)) = (spans, &mut cache.prep.module_scope_source) {
        scope.offsets = spans.scope_offsets.take().unwrap_or_default();
    }
    if let Some(r) = &to_shadowed {
        items = split_inc_in(r, &mut cache.split, &mut cache.deps)?;
    }
    let src: &str = to_shadowed.as_deref().unwrap_or(&pre);
    let user = items.len();
    tm.lap("split", String::new());
    cache.sel.shadow_paths = to_shadowed.is_some();
    let extra = crate::prelude::select_with_in(src, &items, &mut cache.sel, Some(&mut cache.deps));
    // The wasm host's fflush does not take a native FILE pointer.
    let stdout_flush = "__exr_fflush(__EXR_C_STDOUT)";
    let wasm_stdout = cfg.is_some_and(|cfg| cfg.target.is_wasm()) && extra.contains(stdout_flush);
    let extra = if wasm_stdout {
        extra.replace(stdout_flush, "__exr_fflush(core::ptr::null_mut())")
    } else {
        extra
    };
    // (`vec::Drain` through std's `vec`, which the selection looks for: std_vec_drain, a text of the same length, so
    // the positions above hold; split again)
    let drained = if cache.sel.vec_drain { crate::prelude::std_vec_drain_in(src, orig, crates, &mut cache.deps) } else { None };
    if let Some(r) = &drained {
        items = split_inc_in(r, &mut cache.split, &mut cache.deps)?;
    }
    let src: &str = drained.as_deref().unwrap_or(src);
    // (the selection's items, unless the text is renamed below: what splitting it would give)
    let mut picked = cache.sel.items.take().filter(|_| defined.is_empty() && !wasm_stdout);
    let mut extra = crate::prelude::rename_shadowed(&defined, extra);
    // Ordinary crates can import proc_macro too. Only provide its stream
    // for an explicit path, and never replace a local module or stream.
    if memchr::memmem::find(orig.as_bytes(), b"proc_macro").is_some() && orig.contains("TokenStream") {
        let tokens = crate::lexer::tokenize_shared(orig.as_bytes());
        let word = |k: usize| tokens.get(k).map_or("", |&(_, a, b)| &orig[a..b]);
        let imported = (0..tokens.len()).any(|k| word(k) == "proc_macro" && word(k + 1) == ":" && word(k + 2) == ":"
            && (word(k + 3) == "TokenStream" || word(k + 3) == "*" && k > 0 && word(k - 1) == "use"));
        if imported && !(0..tokens.len()).any(|k|
            word(k) == "mod" && word(k + 1) == "proc_macro"
            || matches!(word(k), "struct" | "type" | "enum" | "union") && word(k + 1) == "TokenStream")
        {
            picked = None;
            extra.push_str(r#"
struct TokenStream { text: &'static str }
impl TokenStream {
    fn new() -> Self { Self { text: "" } }
    fn is_empty(&self) -> bool { self.text.is_empty() }
}
"#);
        }
    }
    tm.lap("prelude", String::new());
    if extra.is_empty() {
        return Ok((src.to_string(), items, user, 0));
    }
    let base = src.len() + 1;
    let lines = crate::newlines::count(src.as_bytes()) + 1;
    let n0 = items.len() as u32;
    let extra_items = match picked {
        Some(v) => {
            if std::env::var_os("ZUSTC_SPLIT_VERIFY").is_some() && !same_items(&v, &lexer::split(&extra)?) {
                return Err("internal: the prelude selection's items differ from splitting its text".into());
            }
            v
        }
        // (the selection renamed (the prelude's types the program defines, rename_shadowed): its items kept by its text,
        // the same at each build of a workspace crate)
        None if cache.deps.on => {
            let mut h = crate::key::KeyHasher::new();
            h.add("front: the prelude selection's items");
            h.add(&crate::key::text_key(extra.as_bytes()));
            match cache.deps.get_bytes(h.finish(), || put_items(&lexer::split(&extra).ok()?)).and_then(|b| read_items(b, 0, 0, 0)) {
                Some(v) => {
                    if std::env::var_os("ZUSTC_FRONT_PART_VERIFY").is_some() && !same_items(&v, &lexer::split(&extra)?) {
                        panic!("internal: the prelude selection's kept items differ from splitting its text");
                    }
                    v
                }
                None => lexer::split(&extra)?,
            }
        }
        None => lexer::split(&extra)?,
    };
    for mut it in extra_items {
        it.start += base;
        it.end += base;
        it.line += lines;
        for r in &mut it.idents {
            r.0 += base as u32;
            r.1 += base as u32;
        }
        it.kind = match it.kind {
            ItemKind::ImplMember(h) => ItemKind::ImplMember(h + n0),
            ItemKind::TraitMember(h) => ItemKind::TraitMember(h + n0),
            k => k,
        };
        items.push(it);
    }
    let mut full = String::with_capacity(base + extra.len());
    full.push_str(src);
    full.push('\n');
    full.push_str(&extra);
    Ok((full, items, user, lines))
}

#[cfg(test)]
mod tests {
    /// The items the selection gives with its text are what splitting the text gives (with_prelude_in appends them
    /// without splitting it), for the programs of tests/acg
    #[test]
    fn selection_items_are_its_split() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/acg");
        let mut checked = 0;
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_none_or(|x| x != "rs") {
                continue;
            }
            let src = std::fs::read_to_string(&p).unwrap();
            let items = match crate::lexer::split(&src) {
                Ok(v) => v,
                Err(_) => continue,
            };
            let mut sc = crate::prelude::SelectCache::default();
            let extra = crate::prelude::select_with(&src, &items, &mut sc);
            if let Some(v) = sc.items {
                assert!(super::same_items(&v, &crate::lexer::split(&extra).unwrap()), "{}", p.display());
                checked += 1;
            }
        }
        assert!(checked > 20, "only {checked} programs selected prelude items");
    }

    #[test]
    fn unicode_in_dependencies_is_classified_in_context() {
        let mut deps = super::DepMemo { on: true, ..Default::default() };
        let tail = "pub mod x { /* 猫 */ const S: &str = \"猫\"; }\n";
        for own in [
            "fn f() {}", "fn g() { let n = 1; }", "// a × b",
            r#"fn f() { let _ = "猫"; let _ = '猫'; }"#, "/* 猫 */",
        ] {
            assert!(deps.ascii_identifiers(&format!("{own}\n{tail}"), 1));
        }
        assert_eq!(deps.kept.len(), 1);
        // A comment beginning in the edited prefix changes tokenization.
        assert!(!deps.ascii_identifiers(&format!("/*\n{tail}"), 1));
        assert!(!deps.ascii_identifiers(&format!("fn 猫() {{}}\n{tail}"), 1));
        assert!(!deps.ascii_identifiers(&format!("fn r#猫() {{}}\n{tail}"), 1));
        assert!(!deps.ascii_identifiers(&format!("/* 猫\n{tail}"), 1));
        assert!(!deps.ascii_identifiers(&format!("let s = r#\"猫\n{tail}"), 1));
        assert!(!deps.ascii_identifiers("fn f() {}\npub mod x { pub fn 猫() {} }", 1));
    }

    #[test]
    fn flat_items_read_split_and_interleaved_hashes() {
        use super::{decode_items, encode_items, same_items};
        let src = "struct S;\ntrait Tr { fn f(); }\nimpl Tr for S { fn f() {} }\nfn g() { S::f() }\n";
        let items = crate::lexer::split(src).unwrap();
        let current = encode_items::<true>(&items).unwrap();
        assert!(same_items(&decode_items::<true>(&current, 0, 0, 0).unwrap(), &items));
        assert!(decode_items::<true>(&current[..current.len() - 1], 0, 0, 0).is_none());
        // Old standalone tables used the dependency layout with relative identifiers.
        let mut old = crate::lexer::split(src).unwrap();
        for item in &mut old {
            for (a, b) in &mut item.idents {
                *a -= item.start as u32;
                *b -= item.start as u32;
            }
        }
        let previous = encode_items::<false>(&old).unwrap();
        assert!(same_items(&decode_items::<true>(&previous, 0, 0, 0).unwrap(), &items));
    }

    #[test]
    fn dependency_items_move_with_their_interface() {
        let mut deps = super::DepMemo { on: true, own_lines: 1, ..Default::default() };
        for first in ["struct X;\n", "struct X(u32);\nfn f() {}\n"] {
            let src = format!("fn main() {{}}\n{first}trait T {{ fn a(); }}\nimpl T for X {{ fn a() {{}} }}\n");
            deps.newlines = src.lines().count();
            deps.dependency_ends = vec![deps.newlines - 2, deps.newlines];
            deps.used.clear();
            let items = super::split_by_part(&src, &mut deps).unwrap();
            assert!(super::same_items(&crate::lexer::split(&src).unwrap(), &items));
            assert_eq!(deps.used.len(), 2);
        }
        // Of two interfaces only the first needed another entry.
        assert_eq!(deps.kept.len(), 3);
    }

    #[test]
    fn drain_imports_and_path_offsets_survive_other_interface_edits() {
        let mut deps = super::DepMemo { on: true, own_lines: 1, newlines: 3, dependency_ends: vec![2, 3], ..Default::default() };
        let crates = vec!["a".to_owned(), "b".to_owned()];
        let mut check = |own, import, field| {
            let src = format!("{own}\npub mod a {{ {import} struct A {{ {field}: usize }} }}\npub mod b {{ type D = vec::Drain<'static, u8>; }}\n");
            let actual = crate::prelude::std_vec_drain_in(&src, &src, &crates, &mut deps);
            assert_eq!(actual, crate::prelude::std_vec_drain(&src, &src, &crates));
            actual.is_some()
        };
        assert!(check("", "use std::vec;", "x"));
        assert!(check("", "use std::vec;", "longer_field"));
        assert!(!check("", "", "x"));
        assert!(check("use std::vec;", "", "x"));
        assert!(!check("mod vec {}", "use std::vec;", "x"));
        assert!(!check("use other::vec;", "use std::vec;", "x"));
    }

    #[test]
    fn additional_statements_move_following_items_and_prelude() {
        use super::{read_flat, same_items, with_prelude_in, write_flat};
        let full = |src: &str| with_prelude_in(src, &[], &mut Vec::new(), None, &mut Default::default()).unwrap();
        let old = "fn choose(n: i32, flag: bool) -> i32 {\n    if flag { n } else { 0 }\n}\nfn more() -> Option<i32> { Some(choose(3, true)) }\nfn main() {}\n";
        let bytes = write_flat(77, old, &full(old), false).unwrap();
        let inserted = |s: &str| old.replacen("{\n", &format!("{{\n{s}"), 1);
        for body in [
            "    if n > 20 { return 30; }\n",
            "    if flag {\n        return n;\n    }\n",
            "    if n == true { return 0; }\n",
        ] {
            let new = inserted(body);
            let ((s, items, user, lines), _) = read_flat(&bytes, 77, &new).unwrap();
            let expected = full(&new);
            assert!(s == expected.0 && same_items(&items, &expected.1));
            assert_eq!((user, lines), (expected.2, expected.3));
        }
        for body in [
            "    if n.abs() > 0 { return n; }\n",
            "    if ready { return n; }\n",
            "    return Vec::new();\n",
            "    return 1.0;\n",
            "    return n; // later\n",
            "    } fn other() {\n",
            "    if flag {\n",
        ] {
            assert!(read_flat(&bytes, 77, &inserted(body)).is_none(), "{body}");
        }
        assert!(read_flat(&bytes, 78, old).is_none());
    }

    #[test]
    fn moved_hoist_marks_restore_positions_across_digit_boundaries() {
        use super::{DepMemo, lexer, same_items, split_marked_tail};
        let mut deps = DepMemo::default();
        for line in [9, 10, 99, 100, 1] {
            let tail = format!("/*zust:line={line}*/struct A;\n/*zust:line={}*/impl A {{ fn f() {{}} }}\n", line + 2);
            let got = split_marked_tail(&tail, &mut deps, 0, 0, 0).unwrap();
            assert!(same_items(&got, &lexer::split(&tail).unwrap()));
        }
        assert_eq!(deps.kept.len(), 1);
        let raw = "fn f() { let _ = r\"\n/*zust:line=1*/hello\"; }\n";
        assert!(split_marked_tail(raw, &mut deps, 0, 0, 0).is_none());
    }

    /// An edit that leaves a doc comment before `;` (the item it documented replaced by `;`) is E0585 there too
    #[test]
    fn split_inc_doc_before_semicolon() {
        let old = "fn a() {}\n\n/// doc\nconst C: u8 = 1;\nfn b() {}\n";
        let new = "fn a() {}\n\n/// doc\n;\nfn b() {}\n";
        let mut memo = None;
        assert!(super::split_inc(old, &mut memo).is_ok());
        assert!(crate::lexer::split(new).is_err());
        assert!(super::split_inc(new, &mut memo).is_err());
    }
}
