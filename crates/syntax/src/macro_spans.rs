//! Edition provenance and diagnostic locations of expanded macro tokens.

use std::hash::Hash;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct Context {
    pub edition: u16,
    pub expansion: u32,
    pub external: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CallOrigin {
    pub edition: u16,
    pub external: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text form of the spans (kept in the expansion cache) reads back as the same spans, metavariables and
    /// external contexts included
    #[test]
    fn spans_read_back_from_their_text() {
        let mut spans = MacroSpans::new(2021);
        let template = spans.expansion(2018, true);
        let other = spans.expansion(2024, false);
        spans.replace(4, 2, 5, [(0, template.into()), (2, TokenOrigin { context: other, metavariable: Some(template) })]);
        spans.append(40, 10, 2015, None);
        let text = spans.to_text();
        assert!(!text.contains('\n'));
        let back = MacroSpans::from_text(&text).unwrap();
        assert_eq!(back.to_text(), text);
        assert_eq!((back.root, &back.changes, back.next_expansion), (spans.root, &spans.changes, spans.next_expansion));
        assert!(MacroSpans::from_text(&MacroSpans::new(2018).to_text()).is_some_and(|s| s.changes.is_empty()));
        assert!(MacroSpans::from_text("x").is_none());
        assert!(MacroSpans::from_text("1 2021.0.2").is_none());
        assert!(MacroSpans::from_text("0 2024.0.0").is_none());
        // (the byte form: the same spans, an edition with no code among them)
        let mut odd = spans.clone();
        let e = odd.expansion(2099, false);
        odd.replace(60, 1, 1, [(0, TokenOrigin { context: e, metavariable: Some(other) })]);
        for s in [&spans, &odd, &MacroSpans::new(2018)] {
            let bytes = s.to_bytes();
            let back = MacroSpans::from_bytes(&bytes).unwrap();
            assert_eq!(back.to_text(), s.to_text());
            assert_eq!(back.key(), s.key());
            assert!(MacroSpans::from_bytes(&bytes[..bytes.len() - 1]).is_none());
        }
        assert_ne!(spans.key(), odd.key());
    }

    /// The places of tokens follow a round of replacements (each with its own tokens' places), read back from the text
    /// form, and are dropped past a truncation
    #[test]
    fn locations_follow_replacements_and_read_back() {
        let mut spans = MacroSpans::new(2021).with_locations();
        spans.set_proc_locations(vec![(2, 1, 0), (30, 3, 4)]);
        let taken = spans.take_locations();
        // (10..20 replaced by 6 bytes, its tokens at 0 and 4 of them, the first one substituted for a `$x` at 5:1)
        spans.splice_located(taken, &[(10, 10, 6, vec![(0, 7, 8), (4, 2, 9)], vec![(0, 5, 1)])]);
        assert_eq!([2, 10, 14, 26, 30].map(|at| spans.proc_location(at)), [Some((1, 0)), Some((7, 8)), Some((2, 9)), Some((3, 4)), None]);
        assert_eq!((spans.occurrence(10), spans.occurrence(14)), (Some((5, 1)), None));
        let text = spans.to_text();
        let back = MacroSpans::from_text(&text).unwrap();
        assert_eq!(back.to_text(), text);
        assert_eq!((back.proc_location(14), back.occurrence(10)), (Some((2, 9)), Some((5, 1))));
        let back = MacroSpans::from_bytes(&spans.to_bytes()).unwrap();
        assert_eq!(back.to_text(), text);
        spans.truncate(12);
        assert_eq!((spans.proc_location(14), spans.occurrence(10)), (None, Some((5, 1))));
    }

    #[test]
    fn uniform_input_checks_interior_boundaries() {
        let mut spans = MacroSpans::new(2021);
        let root = spans.root;
        let nested: TokenOrigin = spans.expansion(2024, true).into();
        let captured = TokenOrigin { context: nested.context, metavariable: Some(root.context) };
        spans.push_origin(3, nested);
        spans.push_origin(6, captured);
        spans.push_origin(8, root);
        assert_eq!(spans.uniform_origin(0, 2), Some(root));
        assert_eq!(spans.uniform_origin(3, 5), Some(nested));
        assert_eq!(spans.uniform_origin(3, 6), None);
        assert_eq!(spans.uniform_origin(0, 9), None);
        assert_eq!(spans.uniform_origin(6, 7), Some(captured));
        assert_eq!(spans.uniform_origin(8, 9), Some(root));
    }

    /// A range's key does not follow its place in the source nor the expansions numbered before it, only the origins
    /// of its own text (a fn's cache key: an edit before a dependency's fn leaves its key as it was)
    #[test]
    fn range_keys_hold_only_what_the_range_comes_from() {
        let spans = |shift: usize, before: bool| {
            let mut s = MacroSpans::new(2021);
            if before {
                let e = s.expansion(2021, false);
                s.replace(2, 3, 3, [(0, e.into())]);
            }
            let t = s.expansion(2018, true);
            s.replace(shift + 10, 4, 6, [(0, t.into()), (3, TokenOrigin { context: s.root.context, metavariable: Some(t) })]);
            s
        };
        let a = spans(20, false).range_key(28, 40);
        assert_eq!(a, spans(120, false).range_key(128, 140));
        assert_eq!(a, spans(20, true).range_key(28, 40));
        assert_ne!(a, spans(20, false).range_key(29, 40));
        assert!(spans(20, false).range_key(0, 10).iter().all(|&(_, _, e, ext, m)| e == 0 && !ext && m.is_none()));
    }

    #[test]
    fn edits_keep_the_origins_of_retained_interface_tokens() {
        let src = "use std::println as print;\nfn discard() { 2; }\npub fn retain<T>() { print!(\"hi\"); env(); }\n";
        let mut spans = MacroSpans::new(2024);
        let template = spans.expansion(2021, true);
        let discarded = src.find('2').unwrap();
        spans.replace(discarded, 1, 1, [(0, template.into())]);
        let body = src.find("print!(").unwrap();
        let len = "print!(\"hi\"); env();".len();
        spans.replace(body, len, len, [(0, template.into())]);

        let lowered = crate::macros::lower_std_macro_aliases_with_spans(src, None, Some(&mut spans)).unwrap();
        assert_eq!(lowered, crate::macros::lower_std_macro_aliases(src, None).unwrap());
        let stub = crate::stub::interface_text_with_spans(&lowered, Some(&mut spans));
        assert_eq!(stub, crate::stub::interface_text(&lowered));
        let items = crate::stub::items(&stub);
        let keep: Vec<_> = items.iter().map(|item| !item.names.iter().any(|name| name == "discard")).collect();
        let pruned = crate::stub::prune_with_spans(&stub, &items, &keep, Some(&mut spans));
        assert_eq!(pruned, crate::stub::prune(&stub, &items, &keep));
        assert!(!pruned.contains("discard"));
        assert_eq!(spans.at(pruned.find("::std::println!").unwrap()).context, template);
        assert_eq!(spans.at(pruned.find("env()").unwrap()).context, template);
        assert_eq!(spans.at(pruned.find('}').unwrap()).context.edition, 2024);
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct TokenOrigin {
    pub context: Context,
    /// The template occurrence through which this token was substituted.
    pub metavariable: Option<Context>,
}

impl From<Context> for TokenOrigin {
    fn from(context: Context) -> Self {
        Self { context, metavariable: None }
    }
}

impl TokenOrigin {
    /// The origin of a span formed from two tokens. When the original contexts
    /// differ, the template occurrences can place both tokens in the same expansion.
    pub fn joined(self, end: Self) -> Context {
        let a = self.context;
        let b = end.context;
        if a == b {
            return b;
        }
        if end.metavariable == Some(a) {
            return a;
        }
        if self.metavariable == Some(b) {
            return b;
        }
        if let Some(template) = self.metavariable.filter(|&m| end.metavariable == Some(m)) {
            return template;
        }
        if a.expansion == 0 { b } else { a }
    }
}

/// A sidecar indexed by byte offsets in the expanded source. Offsets and
/// contexts are kept out of the source text passed to the lexer.
#[derive(Clone, Debug, PartialEq)]
pub struct MacroSpans {
    root: TokenOrigin,
    changes: Vec<(usize, TokenOrigin)>,
    next_expansion: u32,
    // Token-start byte offset, original line, and original zero-based character column.
    proc_locations: Vec<(usize, u32, u32)>,
    /// Where rustc puts a span that begins at a token a local macro's metavariable substituted (`$f` of `($f:path) =>
    /// { let _: usize = $f; }`, or the `$arr` of `$arr.len() * 2`): the `$x` in the macro's body, as proc_locations
    /// keep them. The token's own place (the call's argument) stays in proc_locations
    occurrences: Vec<(usize, u32, u32)>,
    /// Whether the expansion of `macro_rules!` macros records where their tokens are in the source (with_locations)
    track_locations: bool,
    pub(crate) scope_offsets: Option<ScopeOffsets>,
}

/// Reverses the length changes made by successive preprocessing passes.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ScopeOffsets(Vec<Vec<(usize, isize)>>);

impl ScopeOffsets {
    fn record(&mut self, edits: &[(usize, usize, usize)]) {
        let mut shift = 0isize;
        let offsets: Vec<_> = edits.iter().filter_map(|&(start, end, length)| {
            let delta = length as isize - (end - start) as isize;
            if delta == 0 {
                return None;
            }
            shift += delta;
            Some((end.wrapping_add_signed(shift), shift))
        }).collect();
        if !offsets.is_empty() {
            self.0.push(offsets);
        }
    }

    pub(crate) fn rounds(&self) -> &[Vec<(usize, isize)>] {
        &self.0
    }

    pub(crate) fn from_rounds(rounds: Vec<Vec<(usize, isize)>>) -> Self {
        Self(rounds)
    }

    /// The offsets after `grow` bytes are added to the text the rounds started from at `at`, a place none of their
    /// edits is in or at: each round's ends past it (in that round's text) moved by them
    pub(crate) fn moved_past(&self, mut at: usize, grow: isize) -> Self {
        Self(self.0.iter().map(|edits| {
            // (`at` in this round's text: past the edits that end before it, by their shift)
            let before = edits.partition_point(|&(end, shift)| end.wrapping_add_signed(-shift) <= at);
            let out = edits.iter().enumerate()
                .map(|(i, &(end, shift))| if i < before { (end, shift) } else { (end.wrapping_add_signed(grow), shift) })
                .collect();
            if before > 0 {
                at = at.wrapping_add_signed(edits[before - 1].1);
            }
            out
        }).collect())
    }

    pub(crate) fn original(&self, mut offset: usize) -> usize {
        for edits in self.0.iter().rev() {
            let at = edits.partition_point(|&(end, _)| end <= offset);
            if at > 0 {
                offset = offset.saturating_add_signed(-edits[at - 1].1);
            }
        }
        offset
    }
}

type Locations = Vec<(usize, u32, u32)>;

/// The spans of a piece of a source (MacroSpans::frag), by offset from its start: (offset, origin) with the origin at
/// 0 first, and the locations and occurrences as (offset, line, column)
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpanFrag {
    pub changes: Vec<(u32, TokenOrigin)>,
    pub locs: Vec<(u32, u32, u32)>,
    pub occs: Vec<(u32, u32, u32)>,
}

/// One of a round's disjoint replacements, with the locations of its tokens: (start, old length, new length, the
/// locations and the occurrences, by offset in the new text)
pub(crate) type LocatedEdit = (usize, usize, usize, Locations, Locations);

/// Drop the locations of the replaced text and move those after it.
fn replace_locations(locations: &mut Locations, start: usize, old_len: usize, new_len: usize) {
    if locations.is_empty() {
        return;
    }
    let end = start + old_len;
    let before = locations.partition_point(|&(at, _, _)| at < start);
    let after = locations.partition_point(|&(at, _, _)| at < end);
    locations.drain(before..after);
    for (at, _, _) in &mut locations[before..] {
        *at = *at - old_len + new_len;
    }
}

/// The locations of a stream of non-overlapping replacements, as MacroSpans::rewrite applies them
fn rewrite_locations(locations: &mut Locations, edits: &[(usize, usize, usize)]) {
    if locations.is_empty() {
        return;
    }
    *locations = rewritten_locations(locations, edits);
}

/// rewrite_locations, into a new list. Text put in the place of a token (a name changed) is at the token's place
fn rewritten_locations(locations: &[(usize, u32, u32)], edits: &[(usize, usize, usize)]) -> Locations {
    let mut out = Vec::with_capacity(locations.len());
    let (mut index, mut old, mut new) = (0, 0, 0);
    for &(start, end, len) in edits {
        let stop = index + locations[index..].partition_point(|&(at, _, _)| at < start);
        out.extend(locations[index..stop].iter().map(|&(at, line, col)| (new + at - old, line, col)));
        if len > 0 && start < end && let Some(&(_, line, col)) = locations.get(stop).filter(|l| l.0 == start) {
            out.push((new + start - old, line, col));
        }
        index = stop + locations[stop..].partition_point(|&(at, _, _)| at < end);
        new += start - old + len;
        old = end;
    }
    out.extend(locations[index..].iter().map(|&(at, line, col)| (new + at - old, line, col)));
    out
}

/// Locations after a round of replacements (ascending, offsets before the round), each with its tokens' locations
fn splice_locations(locations: &mut Locations, edits: &[LocatedEdit], new_locations: impl Fn(&LocatedEdit) -> &Locations) {
    if locations.is_empty() && edits.iter().all(|edit| new_locations(edit).is_empty()) {
        return;
    }
    let mut out = Vec::with_capacity(locations.len() + edits.iter().map(|edit| new_locations(edit).len()).sum::<usize>());
    let mut index = 0;
    let mut delta = 0isize;
    for edit in edits {
        let &(start, old_len, new_len, ..) = edit;
        let stop = index + locations[index..].partition_point(|&(at, _, _)| at < start);
        out.extend(locations[index..stop].iter().map(|&(at, line, col)| (at.wrapping_add_signed(delta), line, col)));
        index = stop + locations[stop..].partition_point(|&(at, _, _)| at < start + old_len);
        let base = start.wrapping_add_signed(delta);
        out.extend(new_locations(edit).iter().filter(|&&(at, _, _)| at < new_len).map(|&(at, line, col)| (base + at, line, col)));
        delta += new_len as isize - old_len as isize;
    }
    out.extend(locations[index..].iter().map(|&(at, line, col)| (at.wrapping_add_signed(delta), line, col)));
    *locations = out;
}

fn location_at(locations: &Locations, offset: usize) -> Option<(u32, u32)> {
    let i = locations.binary_search_by_key(&offset, |&(at, _, _)| at).ok()?;
    let (_, line, col) = locations[i];
    Some((line, col))
}

/// A context in a word: the edition, the expansion and whether it is external (key_words)
fn context_word(c: Context) -> u64 {
    c.edition as u64 | (c.expansion as u64) << 16 | (c.external as u64) << 48
}

/// An origin's words for a hash: its context with whether a metavariable follows, and the metavariable's (0 for none)
fn origin_words(o: TokenOrigin) -> (u64, u64) {
    (context_word(o.context) | (o.metavariable.is_some() as u64) << 49, o.metavariable.map_or(0, context_word))
}

impl Hash for MacroSpans {
    /// The root, the changes and the next expansion's id, as one 128-bit key (key): a dependency's spans have hundreds of
    /// thousands of changes, which a field-by-field hash of their bytes takes many times as long over
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        h.write_u128(self.key());
    }
}

/// The edition of a context in the byte form (MacroSpans::to_bytes): its code in the flags (bits 3..6), 7 for one
/// written after them in full
const EDITIONS: [u16; 4] = [2015, 2018, 2021, 2024];

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn zigzag(d: i64) -> u64 {
    ((d << 1) ^ (d >> 63)) as u64
}

fn unzigzag(v: u64) -> i64 {
    (v >> 1) as i64 ^ -((v & 1) as i64)
}

/// The byte form's reader (MacroSpans::from_bytes): its bytes and where it is
struct Bytes<'a> {
    b: &'a [u8],
    at: usize,
}

impl Bytes<'_> {
    #[inline]
    fn byte(&mut self) -> Option<u8> {
        let c = *self.b.get(self.at)?;
        self.at += 1;
        Some(c)
    }

    #[inline]
    fn varint(&mut self) -> Option<u64> {
        let mut v = 0u64;
        let mut shift = 0;
        loop {
            let c = self.byte()?;
            v |= ((c & 0x7f) as u64) << shift;
            if c < 0x80 {
                return Some(v);
            }
            shift += 7;
            if shift > 63 {
                return None;
            }
        }
    }

    fn edition(&mut self, code: u8) -> Option<u16> {
        match code {
            0..=3 => Some(EDITIONS[code as usize]),
            7 => Some(u16::from_le_bytes([self.byte()?, self.byte()?])),
            _ => None,
        }
    }
}

impl MacroSpans {
    pub fn new(edition: u16) -> Self {
        Self {
            root: Context { edition, expansion: 0, external: false }.into(),
            changes: Vec::new(),
            next_expansion: 1,
            proc_locations: Vec::new(),
            occurrences: Vec::new(),
            track_locations: false,
            scope_offsets: None,
        }
    }

    /// Spans whose expansion of the source's own `macro_rules!` macros records where the tokens it emits are in the
    /// source: a token of a macro's body at its place in the definition, one of a call's arguments at its place in the
    /// call (proc_location), and with the `$x` it was substituted for (occurrence)
    pub fn with_locations(mut self) -> Self {
        self.track_locations = true;
        self
    }

    pub(crate) fn tracks_locations(&self) -> bool {
        self.track_locations
    }

    /// The text form kept with a crate's cached expansion (`<crate>.prep`), on one line: the next expansion's id, the
    /// root's origin, then each change as its offset and origin. from_text reads it back
    pub fn to_text(&self) -> String {
        // (numbers written by hand: a dependency's expansion has hundreds of thousands of changes)
        let num = |out: &mut String, n: u64| {
            let mut digits = [0u8; 20];
            let (mut i, mut n) = (digits.len(), n);
            loop {
                i -= 1;
                digits[i] = b'0' + (n % 10) as u8;
                n /= 10;
                if n == 0 {
                    break;
                }
            }
            for &d in &digits[i..] {
                out.push(d as char);
            }
        };
        let context = |out: &mut String, c: Context| {
            num(out, c.edition as u64);
            out.push('.');
            num(out, c.expansion as u64);
            out.push('.');
            out.push(if c.external { '1' } else { '0' });
        };
        let origin = |out: &mut String, o: TokenOrigin| {
            context(out, o.context);
            if let Some(m) = o.metavariable {
                out.push('/');
                context(out, m);
            }
        };
        let mut out = String::with_capacity(16 + 16 * (self.changes.len() + self.proc_locations.len() + self.occurrences.len()));
        num(&mut out, self.next_expansion as u64);
        out.push(' ');
        origin(&mut out, self.root);
        for &(at, o) in &self.changes {
            out.push(' ');
            num(&mut out, at as u64);
            out.push(':');
            origin(&mut out, o);
        }
        for (mark, locations) in [('@', &self.proc_locations), ('$', &self.occurrences)] {
            for &(at, line, col) in locations {
                out.push(' ');
                num(&mut out, at as u64);
                out.push(':');
                out.push(mark);
                num(&mut out, line as u64);
                out.push('.');
                num(&mut out, col as u64);
            }
        }
        out
    }

    /// The root, the changes and the next expansion's id as one key (what Hash writes): their words through four
    /// multiply-rotate lanes (as base's text_key), then the lanes and the count through KeyHasher
    pub fn key(&self) -> u128 {
        const K: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut lanes: [u64; 4] = [0x243F_6A88_85A3_08D3, 0x1319_8A2E_0370_7344, 0xA409_3822_299F_31D0, 0x082E_FA98_EC4E_6C89];
        let mix = |x: &mut u64, w: u64| *x = (*x ^ w).wrapping_mul(K).rotate_left(31);
        for &(at, o) in &self.changes {
            let (w0, w1) = origin_words(o);
            mix(&mut lanes[0], at as u64);
            mix(&mut lanes[1], w0);
            mix(&mut lanes[2], w1);
            mix(&mut lanes[3], at as u64 ^ w0.rotate_left(17));
        }
        let mut h = crate::key::KeyHasher::new();
        h.add(&lanes);
        h.add(&origin_words(self.root));
        h.add(&self.next_expansion);
        h.add(&(self.changes.len() as u64));
        h.finish()
    }

    /// A key of the contexts the ranges of the text have (its items, in order and apart), which moving a range leaves
    /// as it is: for each range with an origin other than the root's in it, its index, its origin at its start and its
    /// changes by their offsets from its start. None when the ranges are not in order and apart
    pub fn ranges_key(&self, ranges: impl Iterator<Item = (usize, usize)>) -> Option<u128> {
        let mut h = crate::key::KeyHasher::new();
        h.add(&origin_words(self.root));
        h.add(&self.next_expansion);
        let (mut ci, mut last_end) = (0, 0);
        for (i, (start, end)) in ranges.enumerate() {
            if start < last_end || end < start {
                return None;
            }
            last_end = end;
            while self.changes.get(ci).is_some_and(|&(at, _)| at <= start) {
                ci += 1;
            }
            let first = ci.checked_sub(1).map_or(self.root, |k| self.changes[k].1);
            let from = ci;
            while self.changes.get(ci).is_some_and(|&(at, _)| at < end) {
                ci += 1;
            }
            if first != self.root || from < ci {
                h.add(&(i as u64));
                h.add(&origin_words(first));
                for &(at, o) in &self.changes[from..ci] {
                    h.add(&((at - start) as u64));
                    h.add(&origin_words(o));
                }
            }
        }
        Some(h.finish())
    }

    /// The byte form kept in the expansion cache (`<crate>.prep`) and the speculation's record (`<crate>.pspec`), all
    /// that to_text writes, in a fraction of its bytes and of the time to read it back (from_bytes): varints, each change
    /// as its offset and its expansion from the last change's, and its edition by a code in its flags
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + 5 * self.changes.len() + 6 * (self.proc_locations.len() + self.occurrences.len()));
        // (a context's flags: bit 0 external, bits 3..6 its edition's code; and an origin's, bit 1 with a metavariable
        // and bit 2 the metavariable's external)
        let code = |e: u16| EDITIONS.iter().position(|&x| x == e).map_or(7, |i| i as u8);
        let explicit = |out: &mut Vec<u8>, e: u16| {
            if code(e) == 7 {
                out.extend_from_slice(&e.to_le_bytes());
            }
        };
        let origin = |out: &mut Vec<u8>, o: TokenOrigin, last: &mut u32| {
            let c = o.context;
            let m = o.metavariable;
            out.push(c.external as u8 | (m.is_some() as u8) << 1 | (m.is_some_and(|m| m.external) as u8) << 2 | code(c.edition) << 3);
            explicit(out, c.edition);
            put_varint(out, zigzag(c.expansion as i64 - *last as i64));
            *last = c.expansion;
            if let Some(m) = m {
                out.push(code(m.edition));
                explicit(out, m.edition);
                put_varint(out, zigzag(m.expansion as i64 - c.expansion as i64));
            }
        };
        let mut last = 0u32;
        put_varint(&mut out, self.next_expansion as u64);
        origin(&mut out, self.root, &mut last);
        put_varint(&mut out, self.changes.len() as u64);
        let mut prev = 0u64;
        for &(at, o) in &self.changes {
            put_varint(&mut out, zigzag(at as i64 - prev as i64));
            prev = at as u64;
            origin(&mut out, o, &mut last);
        }
        for locations in [&self.proc_locations, &self.occurrences] {
            put_varint(&mut out, locations.len() as u64);
            let mut prev = 0u64;
            for &(at, line, col) in locations {
                put_varint(&mut out, zigzag(at as i64 - prev as i64));
                prev = at as u64;
                put_varint(&mut out, line as u64);
                put_varint(&mut out, col as u64);
            }
        }
        out
    }

    /// The spans to_bytes wrote, or None if the bytes are not such
    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        let mut r = Bytes { b, at: 0 };
        let origin = |r: &mut Bytes<'_>, last: &mut u32| -> Option<TokenOrigin> {
            let f = r.byte()?;
            let edition = r.edition(f >> 3)?;
            let expansion = u32::try_from(*last as i64 + unzigzag(r.varint()?)).ok()?;
            *last = expansion;
            let context = Context { edition, expansion, external: f & 1 != 0 };
            let metavariable = if f & 2 != 0 {
                let code = r.byte()?;
                let edition = r.edition(code)?;
                let m = u32::try_from(expansion as i64 + unzigzag(r.varint()?)).ok()?;
                Some(Context { edition, expansion: m, external: f & 4 != 0 })
            } else {
                None
            };
            Some(TokenOrigin { context, metavariable })
        };
        let mut last = 0u32;
        let next_expansion = u32::try_from(r.varint()?).ok().filter(|&n| n > 0)?;
        let root = origin(&mut r, &mut last)?;
        let n = usize::try_from(r.varint()?).ok()?;
        let mut changes = Vec::with_capacity(n.min(b.len()));
        let mut at = 0u64;
        for _ in 0..n {
            at = u64::try_from(at as i64 + unzigzag(r.varint()?)).ok()?;
            changes.push((usize::try_from(at).ok()?, origin(&mut r, &mut last)?));
        }
        let mut located = || -> Option<Locations> {
            let n = usize::try_from(r.varint()?).ok()?;
            let mut out = Vec::with_capacity(n.min(b.len()));
            let mut at = 0u64;
            for _ in 0..n {
                let next = u64::try_from(at as i64 + unzigzag(r.varint()?)).ok()?;
                if !out.is_empty() && next <= at {
                    return None;
                }
                at = next;
                let line = u32::try_from(r.varint()?).ok().filter(|&line| line > 0)?;
                let col = u32::try_from(r.varint()?).ok()?;
                out.push((usize::try_from(at).ok()?, line, col));
            }
            Some(out)
        };
        let proc_locations = located()?;
        let occurrences = located()?;
        (r.at == b.len()).then_some(Self { root, changes, next_expansion, proc_locations, occurrences, track_locations: false, scope_offsets: None })
    }

    /// The spans to_text wrote, or None if the text is not such
    pub fn from_text(s: &str) -> Option<Self> {
        // (read byte by byte: a dependency's expansion cache holds hundreds of thousands of changes, read in every
        // build of its dependents. Each number is ASCII digits; each word ends at a space or the text's end)
        let b = s.as_bytes();
        let mut i = 0usize;
        let num = |i: &mut usize| -> Option<u64> {
            let start = *i;
            let mut v: u64 = 0;
            while *i < b.len() && b[*i].is_ascii_digit() {
                v = v.checked_mul(10)?.checked_add((b[*i] - b'0') as u64)?;
                *i += 1;
            }
            (*i > start).then_some(v)
        };
        let byte = |i: &mut usize, c: u8| -> Option<()> {
            if b.get(*i) == Some(&c) {
                *i += 1;
                Some(())
            } else {
                None
            }
        };
        let context = |i: &mut usize| -> Option<Context> {
            let edition = u16::try_from(num(i)?).ok()?;
            byte(i, b'.')?;
            let expansion = u32::try_from(num(i)?).ok()?;
            byte(i, b'.')?;
            let external = match b.get(*i) {
                Some(b'0') => false,
                Some(b'1') => true,
                _ => return None,
            };
            *i += 1;
            Some(Context { edition, expansion, external })
        };
        let origin = |i: &mut usize| -> Option<TokenOrigin> {
            let c = context(i)?;
            if b.get(*i) == Some(&b'/') {
                *i += 1;
                Some(TokenOrigin { context: c, metavariable: Some(context(i)?) })
            } else {
                Some(c.into())
            }
        };
        // (the end of a word: a space, which another word follows, or the end)
        let word_end = |i: &mut usize| -> Option<bool> {
            match b.get(*i) {
                None => Some(false),
                Some(b' ') => {
                    *i += 1;
                    Some(true)
                }
                _ => None,
            }
        };
        // (ids start at 1: append counts the ones already given from it)
        let next_expansion = u32::try_from(num(&mut i)?).ok().filter(|&n| n > 0)?;
        if !word_end(&mut i)? {
            return None;
        }
        let root = origin(&mut i)?;
        let mut more = word_end(&mut i)?;
        let mut changes = Vec::with_capacity(b.iter().filter(|&&c| c == b' ').count());
        let mut proc_locations: Locations = vec![];
        let mut occurrences: Locations = vec![];
        while more {
            let at = usize::try_from(num(&mut i)?).ok()?;
            byte(&mut i, b':')?;
            let located = match b.get(i) {
                Some(b'@') => Some(&mut proc_locations),
                Some(b'$') => Some(&mut occurrences),
                _ => None,
            };
            if let Some(locations) = located {
                i += 1;
                let line = u32::try_from(num(&mut i)?).ok().filter(|&line| line > 0)?;
                byte(&mut i, b'.')?;
                let col = u32::try_from(num(&mut i)?).ok()?;
                if locations.last().is_some_and(|&(previous, _, _)| previous >= at) {
                    return None;
                }
                locations.push((at, line, col));
            } else {
                changes.push((at, origin(&mut i)?));
            }
            more = word_end(&mut i)?;
        }
        Some(Self { root, changes, next_expansion, proc_locations, occurrences, track_locations: false, scope_offsets: None })
    }

    /// What the origins of the text in start..end say, as a fn's cache key holds it: the origin at start and each
    /// change in the range, at its offset from start, their expansions numbered in the order they first appear there.
    /// An edit elsewhere in the source (one that moves the range, or adds an expansion before it, which numbers those
    /// after it again) leaves it as it is; what the range's own tokens come from changes it
    pub fn range_key(&self, start: usize, end: usize) -> Vec<(u32, u16, u32, bool, Option<(u16, u32, bool)>)> {
        let mut seen: Vec<u32> = vec![0];
        let mut number = |e: u32| -> u32 {
            match seen.iter().position(|&x| x == e) {
                Some(i) => i as u32,
                None => {
                    seen.push(e);
                    (seen.len() - 1) as u32
                }
            }
        };
        let from = self.changes.partition_point(|&(at, _)| at <= start);
        let to = self.changes.partition_point(|&(at, _)| at < end);
        std::iter::once((start, self.at(start))).chain(self.changes[from..to].iter().copied())
            .map(|(at, o)| {
                let c = o.context;
                let m = o.metavariable.map(|m| (m.edition, number(m.expansion), m.external));
                ((at - start) as u32, c.edition, number(c.expansion), c.external, m)
            })
            .collect()
    }

    /// A token written in a macro body, excluding substituted caller tokens.
    pub fn from_template(&self, offset: usize) -> bool {
        let origin = self.at(offset);
        origin.context.expansion != 0 && origin.metavariable.is_none()
    }

    /// The context of the token itself, including a token forwarded through
    /// another macro's metavariable.
    pub fn token_origin(&self, offset: usize) -> CallOrigin {
        let context = self.at(offset).context;
        CallOrigin { edition: context.edition, external: context.external }
    }

    pub(crate) fn at(&self, offset: usize) -> TokenOrigin {
        let end = self.changes.partition_point(|&(at, _)| at <= offset);
        end.checked_sub(1).map_or(self.root, |i| self.changes[i].1)
    }

    /// The origin at every offset from start through end, if the input
    /// contains no context boundary. Equal endpoint origins alone are
    /// insufficient when a nested expansion starts and finishes inside.
    pub(crate) fn uniform_origin(&self, start: usize, end: usize) -> Option<TokenOrigin> {
        let i = self.changes.partition_point(|&(at, _)| at <= start);
        if self.changes.get(i).is_some_and(|&(at, _)| at <= end) {
            return None;
        }
        Some(i.checked_sub(1).map_or(self.root, |j| self.changes[j].1))
    }

    pub fn truncate(&mut self, end: usize) {
        self.proc_locations.truncate(self.proc_locations.partition_point(|&(at, _, _)| at < end));
        self.occurrences.truncate(self.occurrences.partition_point(|&(at, _, _)| at < end));
        self.changes.truncate(self.changes.partition_point(|&(at, _)| at < end));
        if self.changes.last().is_some_and(|&(_, origin)| origin != self.root) {
            self.changes.push((end, self.root));
        }
    }

    pub fn has_macro_context(&self) -> bool {
        let changes_semantics = |context: Context| context.external || context.edition != self.root.context.edition;
        self.changes.iter().any(|&(_, origin)| {
            changes_semantics(origin.context) || origin.metavariable.is_some_and(changes_semantics)
        })
    }

    pub fn has_proc_locations(&self) -> bool {
        !self.proc_locations.is_empty() || !self.occurrences.is_empty()
    }

    pub fn contexts_only(&self) -> Self {
        Self { root: self.root, changes: self.changes.clone(), next_expansion: self.next_expansion, ..Self::new(0) }
    }

    /// A proc macro's resolved locations, beside those the local macros' expansion recorded
    pub(crate) fn set_proc_locations(&mut self, mut locations: Vec<(usize, u32, u32)>) {
        if !self.proc_locations.is_empty() {
            locations.extend_from_slice(&self.proc_locations);
            locations.sort_by_key(|&(at, _, _)| at);
            locations.dedup_by_key(|&mut (at, _, _)| at);
        }
        self.proc_locations = locations;
    }

    pub fn proc_location(&self, offset: usize) -> Option<(u32, u32)> {
        location_at(&self.proc_locations, offset)
    }

    /// The `$x` a local macro substituted the token at offset for, where a span that begins with it is (occurrences)
    pub fn occurrence(&self, offset: usize) -> Option<(u32, u32)> {
        location_at(&self.occurrences, offset)
    }

    /// The locations, taken out while a round of replacements is applied (splice_located)
    pub(crate) fn take_locations(&mut self) -> (Locations, Locations) {
        (std::mem::take(&mut self.proc_locations), std::mem::take(&mut self.occurrences))
    }

    /// Put back the locations take_locations took, past a round of disjoint replacements (ascending, at offsets of the
    /// text before them), with the locations of the replacements' own tokens
    pub(crate) fn splice_located(&mut self, (mut locations, mut occurrences): (Locations, Locations), edits: &[LocatedEdit]) {
        splice_locations(&mut locations, edits, |edit| &edit.3);
        splice_locations(&mut occurrences, edits, |edit| &edit.4);
        self.proc_locations = locations;
        self.occurrences = occurrences;
    }

    /// The locations between start and end, by offset from start (a definition an expansion produced)
    pub(crate) fn locations_in(&self, start: usize, end: usize) -> Locations {
        let from = self.proc_locations.partition_point(|&(at, _, _)| at < start);
        let to = self.proc_locations.partition_point(|&(at, _, _)| at < end);
        self.proc_locations[from..to].iter().map(|&(at, line, col)| (at - start, line, col)).collect()
    }

    /// Add a dependency's locations to the joined workspace source.
    pub fn append_proc_locations(&mut self, start: usize, len: usize, lines_before: u32, source: &Self) {
        self.proc_locations.extend(source.proc_locations.iter().take_while(|&&(at, _, _)| at < len)
            .map(|&(at, line, col)| (start + at, line + lines_before, col)));
        self.occurrences.extend(source.occurrences.iter().take_while(|&&(at, _, _)| at < len)
            .map(|&(at, line, col)| (start + at, line + lines_before, col)));
    }

    /// Append an interface and give its expansions IDs distinct from the ones already present.
    pub fn append(&mut self, start: usize, len: usize, edition: u16, source: Option<&Self>) {
        if len == 0 {
            return;
        }
        self.changes.truncate(self.changes.partition_point(|&(at, _)| at < start));
        let offset = self.next_expansion - 1;
        let remap = |mut context: Context| {
            if context.expansion != 0 {
                context.expansion += offset;
            }
            context
        };
        let remap_origin = |origin: TokenOrigin| TokenOrigin {
            context: remap(origin.context),
            metavariable: origin.metavariable.map(remap),
        };
        let root = Context { edition, expansion: 0, external: false }.into();
        self.changes.push((start, source.map_or(root, |source| remap_origin(source.at(0)))));
        if let Some(source) = source {
            self.changes.extend(source.changes.iter().filter(|&&(at, _)| 0 < at && at < len).map(|&(at, origin)| {
                (start + at, remap_origin(origin))
            }));
            self.next_expansion += source.next_expansion - 1;
        }
        self.changes.push((start + len, self.root));
    }

    /// Copy a relocated fragment of the same source, retaining its expansion IDs.
    pub(crate) fn copy_into_tail(&mut self, dest: usize, source: &Self, start: usize, len: usize) {
        if len == 0 {
            return;
        }
        self.changes.truncate(self.changes.partition_point(|&(at, _)| at < dest));
        self.changes.push((dest, source.at(start)));
        let from = source.changes.partition_point(|&(at, _)| at <= start);
        let end = source.changes.partition_point(|&(at, _)| at < start + len);
        self.changes.extend(source.changes[from..end].iter().map(|&(at, origin)| (dest + at - start, origin)));
        self.changes.push((dest + len, self.root));
        for (locations, from) in [(&mut self.proc_locations, &source.proc_locations), (&mut self.occurrences, &source.occurrences)] {
            locations.truncate(locations.partition_point(|&(at, _, _)| at < dest));
            let first = from.partition_point(|&(at, _, _)| at < start);
            let last = from.partition_point(|&(at, _, _)| at < start + len);
            locations.extend(from[first..last].iter().map(|&(at, line, col)| (dest + at - start, line, col)));
        }
    }

    /// The same root, expansion count and location tracking, with no changes or locations: spans built piece by piece
    /// (push_frag), or a source made of some of this one's pieces (copy_into_tail)
    pub(crate) fn empty_like(&self) -> Self {
        Self { root: self.root, next_expansion: self.next_expansion, track_locations: self.track_locations, ..Self::new(0) }
    }

    /// The origin of the text no change covers
    pub(crate) fn root_origin(&self) -> TokenOrigin {
        self.root
    }

    /// The spans of start..end, by offset from start: the origin at start, then each change in the range; the
    /// locations in it, their lines as they are
    pub(crate) fn frag(&self, start: usize, end: usize) -> SpanFrag {
        self.frag_with(start, end, self.locations_sorted())
    }

    /// frag, told whether the locations and the occurrences are in order (locations_sorted, asked once for many)
    pub(crate) fn frag_with(&self, start: usize, end: usize, sorted: (bool, bool)) -> SpanFrag {
        let from = self.changes.partition_point(|&(at, _)| at <= start);
        let to = self.changes.partition_point(|&(at, _)| at < end).max(from);
        let mut changes = Vec::with_capacity(to - from + 1);
        changes.push((0u32, self.at(start)));
        changes.extend(self.changes[from..to].iter().map(|&(at, o)| ((at - start) as u32, o)));
        let located = |l: &Locations, sorted: bool| -> Vec<(u32, u32, u32)> {
            if sorted {
                let a = l.partition_point(|&(at, _, _)| at < start);
                let b = l.partition_point(|&(at, _, _)| at < end).max(a);
                l[a..b].iter().map(|&(at, line, col)| ((at - start) as u32, line, col)).collect()
            } else {
                // (out of order: a hoisted item's, which the full preparation lists after the text's, in its order)
                l.iter().filter(|&&(at, _, _)| start <= at && at < end).map(|&(at, line, col)| ((at - start) as u32, line, col)).collect()
            }
        };
        let (a, b) = sorted;
        SpanFrag { changes, locs: located(&self.proc_locations, a), occs: located(&self.occurrences, b) }
    }

    /// Whether the locations and the occurrences are each in the order of their offsets
    pub(crate) fn locations_sorted(&self) -> (bool, bool) {
        let sorted = |l: &Locations| l.windows(2).all(|w| w[0].0 <= w[1].0);
        (sorted(&self.proc_locations), sorted(&self.occurrences))
    }

    /// A fragment (frag) put at dest, past everything already here
    pub(crate) fn push_frag(&mut self, dest: usize, f: &SpanFrag) {
        self.changes.extend(f.changes.iter().map(|&(at, o)| (dest + at as usize, o)));
        self.proc_locations.extend(f.locs.iter().map(|&(at, line, col)| (dest + at as usize, line, col)));
        self.occurrences.extend(f.occs.iter().map(|&(at, line, col)| (dest + at as usize, line, col)));
    }

    /// An origin from `at` on, past everything already here
    pub(crate) fn push_origin(&mut self, at: usize, origin: TokenOrigin) {
        self.changes.push((at, origin));
    }

    /// The same spans with no change that repeats the origin before it, and of several changes at one offset only the
    /// last (the one `at` reads): the form every preparation gives, whichever way it was made
    pub(crate) fn normalize(&mut self) {
        let mut out: Vec<(usize, TokenOrigin)> = Vec::with_capacity(self.changes.len());
        for &(at, o) in &self.changes {
            while out.last().is_some_and(|&(a, _)| a == at) {
                out.pop();
            }
            if out.last().map_or(self.root, |&(_, p)| p) != o {
                out.push((at, o));
            }
        }
        self.changes = out;
    }

    pub(crate) fn reconstructed(&self, len: usize, tokens: Vec<(usize, TokenOrigin)>) -> Self {
        let mut result = Self { root: self.root, next_expansion: self.next_expansion, ..Self::new(0) };
        result.replace(0, 0, len, tokens);
        result
    }

    pub(crate) fn expansion(&mut self, edition: u16, external: bool) -> Context {
        let expansion = self.next_expansion;
        self.next_expansion += 1;
        Context { edition, expansion, external }
    }

    /// Remap a stream of non-overlapping replacements in the original text.
    /// A synthesized token inherits the context at the start of its input range.
    pub(crate) fn rewrite(&mut self, edits: impl IntoIterator<Item = (usize, usize, usize)>) {
        let (changes, seen) = self.rewritten_changes(edits);
        self.changes = changes;
        rewrite_locations(&mut self.proc_locations, &seen);
        rewrite_locations(&mut self.occurrences, &seen);
        if let Some(offsets) = &mut self.scope_offsets {
            offsets.record(&seen);
        }
    }

    /// The spans rewrite makes of these, as new ones: a dependency's, read for each build, are not copied to be
    /// rewritten
    pub fn rewritten(&self, edits: impl IntoIterator<Item = (usize, usize, usize)>) -> MacroSpans {
        let (changes, seen) = self.rewritten_changes(edits);
        let mut scope_offsets = self.scope_offsets.clone();
        if let Some(offsets) = &mut scope_offsets {
            offsets.record(&seen);
        }
        MacroSpans {
            root: self.root,
            changes,
            next_expansion: self.next_expansion,
            proc_locations: rewritten_locations(&self.proc_locations, &seen),
            occurrences: rewritten_locations(&self.occurrences, &seen),
            track_locations: self.track_locations,
            scope_offsets,
        }
    }

    /// rewrite's changes, and the edits its locations and scope offsets are rewritten by (none when they are not)
    fn rewritten_changes(&self, edits: impl IntoIterator<Item = (usize, usize, usize)>) -> (Vec<(usize, TokenOrigin)>, Vec<(usize, usize, usize)>) {
        let mut changes = Vec::new();
        let mut index = 0;
        let mut old = 0;
        let mut new = 0;
        let mut previous = self.root;
        let located = self.has_proc_locations();
        let record_edits = located || self.scope_offsets.is_some();
        let mut seen = Vec::new();
        let mut push = |at, origin| {
            if previous != origin {
                changes.push((at, origin));
                previous = origin;
            }
        };
        for (start, end, len) in edits {
            debug_assert!(old <= start && start <= end);
            if record_edits {
                seen.push((start, end, len));
            }
            while let Some(&(at, origin)) = self.changes.get(index).filter(|&&(at, _)| at < start) {
                push(new + at - old, origin);
                index += 1;
            }
            new += start - old;
            if len > 0 {
                push(new, self.at(start));
                new += len;
            }
            index += self.changes[index..].partition_point(|&(at, _)| at <= end);
            push(new, self.at(end));
            old = end;
        }
        for &(at, origin) in &self.changes[index..] {
            push(new + at - old, origin);
        }
        (changes, seen)
    }

    /// Carry provenance through a replacement, retaining the context of all
    /// following text. The replacement's offsets are relative to its first byte.
    /// The spans after an edit spliced into the expansion they are of (macros::splice_expansion): `old_len` bytes at
    /// `start` are `new_len` bytes, written as the byte at `like` is, and the locations on the source's lines past
    /// `line` (1-based) moved by `lines`
    pub fn splice_edit(&mut self, start: usize, old_len: usize, new_len: usize, like: usize, line: u32, lines: i64) {
        let origin = self.at(like);
        self.replace(start, old_len, new_len, [(0, origin)]);
        if lines != 0 {
            for location in self.proc_locations.iter_mut().chain(self.occurrences.iter_mut()) {
                if location.1 > line {
                    location.1 = (location.1 as i64 + lines) as u32;
                }
            }
        }
    }

    pub(crate) fn replace(
        &mut self,
        start: usize,
        old_len: usize,
        new_len: usize,
        replacement: impl IntoIterator<Item = (usize, TokenOrigin)>,
    ) {
        let end = start + old_len;
        if let Some(offsets) = &mut self.scope_offsets {
            offsets.record(&[(start, end, new_len)]);
        }
        replace_locations(&mut self.proc_locations, start, old_len, new_len);
        replace_locations(&mut self.occurrences, start, old_len, new_len);
        let restore = self.at(end);
        let mut previous = start.checked_sub(1).map(|at| self.at(at));
        let before = self.changes.partition_point(|&(at, _)| at < start);
        let after = self.changes.partition_point(|&(at, _)| at <= end);
        for (at, _) in &mut self.changes[after..] {
            *at = *at - old_len + new_len;
        }
        let inserted = replacement.into_iter().filter(|&(at, _)| at < new_len)
            .map(|(at, origin)| (start + at, origin));
        let restore = (start + new_len, restore);
        self.changes.splice(before..after, inserted.chain([restore]).filter(|&(_, origin)| {
            previous.replace(origin) != Some(origin)
        }));
    }
}

#[path = "macro_spans_penc.rs"]
mod penc_impl;
