//! 超軽量 lexer: トップレベルのアイテム分割と、アイテムごとの正規化ハッシュだけを行う。
//!
//! syn でファイル全体を parse すると 4MB/s 程度しか出ないので、no-op / 1 関数編集の
//! ビルドでは syn を使わず、この lexer だけで「どのアイテムが変わったか」を判定する。
//! 空白とコメントはハッシュに入らないので、整形やコメント編集では何も再コンパイルされない。

use crate::key::{Key, KeyHasher};
use crate::macro_spans::MacroSpans;
use std::sync::Arc;

/// モジュールの名前の付け替えの表用の速いハッシュ (fxhash.rs と同じ方式。lexer は単独でもコンパイルされるので自前で持つ)
#[derive(Default, Clone, Copy)]
pub struct LexHasher {
    hash: u64,
}

impl std::hash::Hasher for LexHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.hash = (self.hash.rotate_left(5) ^ b as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
    }
    fn write_usize(&mut self, i: usize) {
        self.hash = (self.hash.rotate_left(5) ^ i as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    fn finish(&self) -> u64 {
        self.hash
    }
}

type LMap<K, V> = std::collections::HashMap<K, V, std::hash::BuildHasherDefault<LexHasher>>;
type LSet<K> = std::collections::HashSet<K, std::hash::BuildHasherDefault<LexHasher>>;

fn name_hash(n: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in n {
        h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
    h
}

pub struct SrcItem {
    pub start: usize,
    pub end: usize,
    /// 1 始まりの開始行 (エラー位置の補正用)
    pub line: usize,
    /// 正規化トークン列のハッシュ。impl のメンバはヘッダのハッシュも含む
    pub hash: Key,
    /// The hash of the definition: `hash` without the item's doc attributes (`#[doc = ".."]`, which a derive's
    /// input has for its doc comments), for what a type's definition decides (the layout's deep hash). `hash` where
    /// it has none
    pub def_hash: Key,
    /// For a struct, union or enum definition whose member names the split found (Members): (def_hash with those
    /// names left out, the hash of the names in order (`&str`s: a struct's fields; an enum's variants, each followed
    /// by its named fields)). A layout's hash, which a field renamed leaves as it was (Program's deep hashes)
    pub shape: Option<Box<(Key, Key)>>,
    /// アイテム内の識別子トークン (byte range)。参照関係の構文的な過大近似に使う
    pub idents: Vec<(u32, u32)>,
    /// Whether the item contains a decimal floating-point literal.
    pub float_literal: bool,
    pub kind: ItemKind,
}

/// `impl X { fn a() {} fn b() {} }` は 1 アイテムにせず、ヘッダ `impl X {` と
/// メンバ (a, b) に分ける。メソッドを 1 つ編集しても、そのメソッドだけが変わったことになる。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ItemKind {
    Normal,
    /// `impl X {` まで
    ImplHeader,
    /// impl の中のアイテム。ヘッダの index を持つ
    ImplMember(u32),
    /// `trait X {` まで
    TraitHeader,
    /// trait の中のアイテム (デフォルト実装のない宣言も含む)
    TraitMember(u32),
    /// `#![no_std]` などのクレート属性
    InnerAttr,
}

/// Inspect a decimal number's suffix or fraction. The item splitter ends an exponent
/// token before its sign, so the following source bytes may be part of the exponent.
fn decimal_float_literal(source: &[u8], start: usize, end: usize) -> bool {
    let text = &source[start..end];
    let suffix = text.iter().position(|c| !c.is_ascii_digit() && *c != b'_').map_or(end, |i| start + i);
    match source.get(suffix) {
        Some(b'.') => suffix < end || !source.get(suffix + 1).is_some_and(|&c| c == b'.' || is_ident_start(c)),
        Some(b'e' | b'E') if suffix < end => {
            let mut exponent = suffix + 1;
            if matches!(source.get(exponent), Some(b'+' | b'-')) {
                exponent += 1;
            }
            source[exponent..].iter().find(|&&c| c != b'_').is_some_and(u8::is_ascii_digit)
        }
        _ => false,
    }
}

// Classify each byte once. A digit continues an identifier but starts a
// one-byte symbol. Non-ASCII bytes are identifier bytes in either position.
const IDENT: u8 = 0;
const LITERAL: u8 = 1;
const DIGIT: u8 = 2;
const SYMBOL: u8 = 3;
const SPACE: u8 = 4;
const SPECIAL: u8 = 5;
const BYTE_CLASS: [u8; 256] = {
    let mut classes = [0; 256];
    let mut i = 0;
    while i < classes.len() {
        let c = i as u8;
        classes[i] = match c {
            b'b' | b'c' | b'r' => LITERAL,
            b'a'..=b'z' | b'A'..=b'Z' | b'_' | 128..=255 => IDENT,
            b'0'..=b'9' => DIGIT,
            _ if c.is_ascii_whitespace() => SPACE,
            b'/' | b'\'' | b'"' => SPECIAL,
            _ => SYMBOL,
        };
        i += 1;
    }
    classes
};

fn is_ident_start(c: u8) -> bool {
    matches!(BYTE_CLASS[c as usize], IDENT | LITERAL)
}
fn is_ident_cont(c: u8) -> bool {
    matches!(BYTE_CLASS[c as usize], IDENT | DIGIT | LITERAL)
}

/// The number of `\n` in b (newlines::count: 32 bytes at a time)
pub fn count_newlines(b: &[u8]) -> usize {
    crate::newlines::count(b)
}

type Cur = Option<(usize, usize, Vec<(u32, u32)>)>;

struct St<'a> {
    s: &'a [u8],
    cur: Cur,
    prev_ws: bool,
    prev_punct: bool,
    /// 正規化したトークン列。アイテム終端で 1 回だけハッシュする
    buf: Vec<u8>,
    /// 行番号はアイテム開始時だけ必要なので差分で数える
    line_cache: (usize, usize),
    /// 今のアイテムで、トップレベルの最初の識別子をもう見たか (`impl` 判定用)
    seen_ident: bool,
    /// アイテムの先頭の (pub などを除いた) 識別子 (最大 2 個、byte range)
    head: [(u32, u32); 2],
    n_head: usize,
    /// Where in buf the last `#` token starts; the start of a doc attribute whose `]` is to come; the current
    /// item's doc attributes in buf (def_hash)
    hash_at: usize,
    doc_open: Option<usize>,
    doc_cuts: Vec<(usize, usize)>,
    /// The last token's range in buf
    last_tok: (usize, usize),
}

/// The member names of a struct, union or enum definition the split is in (SrcItem::shape): a field's name (an
/// identifier where a member starts (after the body's `{`, a `,`, attributes and a `pub (..)`) with a `:` that is not
/// `::` after it) and an enum's variant names (an identifier where a member starts), at their places
#[derive(Default)]
struct Members {
    /// 0: not in a definition's body; 1: a struct's or union's, its fields at depth `at`; 2: an enum's, its variants
    /// at `at` and a variant's fields at `at + 1`
    mode: u8,
    at: i32,
    /// Inside a variant's `{ .. }`
    in_fields: bool,
    /// At the place a member starts, at `at` and at `at + 1`
    start: [bool; 2],
    /// The `#` of an attribute / `pub` just before, there (whose `[` / `(` keeps the place)
    after: [u8; 2],
    /// A field's name, its source range and buf range, if a `:` comes next
    cand: Option<(usize, usize, usize, usize)>,
    /// An enum with a discriminant (`A = ..`): none of its names are left out
    off: bool,
    /// The names' source ranges and buf ranges
    names: Vec<(usize, usize)>,
    cuts: Vec<(usize, usize)>,
}

impl Members {
    /// The token s[a..b] of `kind` (St::tok_text's) just put at `buf` in buf, at `depth` (a closing delimiter's: the
    /// depth inside it)
    #[inline(never)]
    fn step(&mut self, s: &[u8], buf: (usize, usize), kind: u8, a: usize, b: usize, depth: i32) {
        let c = s[a];
        let closer = kind == 5 && matches!(c, b')' | b']' | b'}');
        let rel = if closer { depth - 1 } else { depth } - self.at;
        if rel < 0 {
            // (the body's `}`)
            self.mode = 0;
            return;
        }
        // (deeper ones: an attribute's, a type's, a discriminant's tokens)
        let i = match (self.mode, rel) {
            (1 | 2, 0) => 0,
            (2, 1) if self.in_fields => 1,
            _ => return,
        };
        let variant = self.mode == 2 && i == 0;
        if closer {
            // (an attribute's `]` and a visibility's `)` leave the place as it was)
            if variant && c == b'}' {
                self.in_fields = false;
            }
            return;
        }
        let at_start = self.start[i];
        let after = std::mem::take(&mut self.after[i]);
        let cand = self.cand.take();
        self.start[i] = false;
        if kind == 5 {
            match c {
                b',' => self.start[i] = true,
                b'#' if at_start => {
                    self.start[i] = true;
                    self.after[i] = b'#';
                }
                b'[' if at_start && after == b'#' => self.start[i] = true,
                b'(' if at_start && after == b'p' => self.start[i] = true,
                b':' if !variant && s.get(a + 1) != Some(&b':') && (a == 0 || s[a - 1] != b':') => {
                    if let Some((na, nb, ba, bb)) = cand {
                        self.names.push((na, nb));
                        self.cuts.push((ba, bb));
                    }
                }
                b'=' if variant => self.off = true,
                b'{' if variant => {
                    self.in_fields = true;
                    self.start[1] = true;
                    self.after[1] = 0;
                }
                _ => {}
            }
        } else if kind == 2 && at_start {
            if !variant && &s[a..b] == b"pub" {
                self.start[i] = true;
                self.after[i] = b'p';
            } else if variant {
                self.names.push((a, b));
                self.cuts.push(buf);
            } else {
                self.cand = Some((a, b, buf.0, buf.1));
            }
        }
    }
}

impl St<'_> {
    #[cold]
    #[inline(never)]
    fn line_at(&mut self, pos: usize) -> usize {
        let (p, l) = self.line_cache;
        let l = l + self.s[p..pos].iter().filter(|&&c| c == b'\n').count();
        self.line_cache = (pos, l);
        l
    }
    #[inline(always)]
    fn tok(&mut self, st: usize, en: usize, kind: u8) {
        self.tok_text(st, en, kind, &[]);
    }

    /// tok, the token's text in the hash `text` (when not empty) for what the source writes
    #[inline(always)]
    fn tok_text(&mut self, st: usize, en: usize, kind: u8, text: &[u8]) {
        if self.cur.is_none() {
            let ln = self.line_at(st);
            self.cur = Some((st, ln, Vec::with_capacity(12)));
        }
        let item = self.cur.as_mut().unwrap();

        // 記号同士が空白なしで連続しているか (`&&` と `& &` の区別) だけを入れる。
        // それ以外の空白はハッシュに影響しない
        // (`b"..".contains` は memchr になり、文字列の配置で速度が変わるので matches! にする)
        let op = kind == 5
            && matches!(
                self.s[st],
                b'&' | b'|'
                    | b'='
                    | b'<'
                    | b'>'
                    | b'!'
                    | b'-'
                    | b'+'
                    | b'*'
                    | b'/'
                    | b'%'
                    | b'^'
                    | b'.'
                    | b':'
                    | b'#'
                    | b'@'
                    | b'~'
                    | b'?'
                    | b'$'
            );
        let joint = op && self.prev_punct && !self.prev_ws;
        let at = self.buf.len();
        if op && self.s[st] == b'#' {
            self.hash_at = at;
        }
        // (種類, 長さ, 本体) の列にする。長さを入れるので曖昧さがない
        let tag = kind << 1 | joint as u8;
        let text = if text.is_empty() { &self.s[st..en] } else { text };
        // A single append for punctuation and short identifiers avoids
        // growing the buffer twice. Keep the token encoding unchanged.
        match text {
            [a] => self.buf.extend_from_slice(&[tag, 1, 0, 0, 0, *a]),
            [a, b] => self.buf.extend_from_slice(&[tag, 2, 0, 0, 0, *a, *b]),
            [a, b, c] => self.buf.extend_from_slice(&[tag, 3, 0, 0, 0, *a, *b, *c]),
            [a, b, c, d] => self.buf.extend_from_slice(&[tag, 4, 0, 0, 0, *a, *b, *c, *d]),
            _ => {
                let [a, b, c, d] = (text.len() as u32).to_le_bytes();
                self.buf.extend_from_slice(&[tag, a, b, c, d]);
                self.buf.extend_from_slice(text);
            }
        }
        self.last_tok = (at, self.buf.len());
        self.prev_punct = op;
        if kind == 2 {
            item.2.push((st as u32, en as u32));
        }
        self.prev_ws = false;
        // (a doc attribute's `]`, which doc_attr_text saw next after its text)
        if let Some(from) = self.doc_open
            && self.s[st] == b']'
        {
            self.doc_cuts.push((from, self.buf.len()));
            self.doc_open = None;
        }
    }
}

pub fn split(src: &str) -> Result<Vec<SrcItem>, String> {
    // (a closing delimiter that does not close the innermost open one is rustc's lexer's error, before any of the
    // parser's: read for only when the split fails)
    // (rustc 1.100 reports a closing delimiter with none open first, but a mismatched one only after a literal or a
    // block comment the file ends in: `(1; }` then `/* x` is E0758 at the comment, `"abc` E0765 at the string)
    split_items(src).map_err(|e| {
        let b = src.as_bytes();
        match delimiter_error(b, &tokenize(b)) {
            Some(m) => m,
            None => e,
        }
    })
}

/// The line (from 1) of b's first merge diff marker, `<<<<<<<` at a line's start outside strings and comments
#[cold]
#[inline(never)]
pub fn diff_marker_line(b: &[u8]) -> Option<usize> {
    let at = tokenize(b).into_iter().find(|&(k, a, _)| k == 1 && b[a] == b'<' && (a == 0 || b[a - 1] == b'\n') && b[a..].starts_with(b"<<<<<<<"))?.1;
    Some(b[..at].iter().filter(|&&x| x == b'\n').count() + 1)
}

/// The lexer's error of b's delimiters as rustc 1.100 reports it, outside strings, chars and comments. A closing
/// delimiter that does not close the innermost open one takes that one away, and is read again for the next one
/// down when one of those it would close is open (`fn f() { bar(baz( }`), as rustc recovers; else it is skipped. A
/// closing delimiter with none open is "unexpected closing delimiter: `}`" there, which rustc reports in place of the
/// mismatches before it; without one, the first mismatch is "mismatched closing delimiter: `)`" with spans
/// for the open and close tokens. None when every one matches (an unclosed one at the end is another error)
#[inline(never)]
pub fn delimiter_error(b: &[u8], toks: &[(u8, usize, usize)]) -> Option<String> {
    let place = |a: usize| {
        let ls = b[..a].iter().rposition(|&x| x == b'\n').map_or(0, |p| p + 1);
        let line = b[..a].iter().filter(|&&x| x == b'\n').count() + 1;
        let col = std::str::from_utf8(&b[ls..a]).map_or(a - ls, |t| t.chars().count()) + 1;
        format!("{line}:{col}")
    };
    let mut open: Vec<usize> = vec![];
    let mut mismatch: Option<(usize, usize)> = None;
    let mut k = 0;
    while k < toks.len() {
        let (kind, a, _) = toks[k];
        let want = match (kind, b[a]) {
            (1, b'(' | b'[' | b'{') => {
                open.push(a);
                k += 1;
                continue;
            }
            (1, b')') => b'(',
            (1, b']') => b'[',
            (1, b'}') => b'{',
            _ => {
                k += 1;
                continue;
            }
        };
        match open.last() {
            None => return Some(format!("{}: unexpected closing delimiter: `{}`", place(a), b[a] as char)),
            Some(&o) if b[o] == want => {
                open.pop();
                k += 1;
            }
            Some(&o) => {
                mismatch.get_or_insert((o, a));
                open.pop();
                if !open.iter().any(|&i| b[i] == want) {
                    k += 1;
                }
            }
        }
    }
    // A Unicode lookalike such as a fullwidth parenthesis can itself be
    // the cause of the mismatch. Report the earlier invalid token first.
    if let Some((_, pos)) = mismatch && !b[..pos].is_ascii() {
        for &(kind, start, end) in toks.iter().take_while(|t| t.1 < pos) {
            if kind == 0 && !b[start..end].is_ascii()
                && let Ok(word) = std::str::from_utf8(&b[start..end])
                && let Some(ch) = crate::parse::invalid_identifier_char(word.trim_start_matches('\u{feff}'))
            {
                let offset = start + word.find(ch)?;
                let line = b[..offset].iter().filter(|&&c| c == b'\n').count() + 1;
                let col = std::str::from_utf8(&b[..offset]).ok()?.rsplit('\n').next()?.chars().count() + 1;
                return Some(format!("{line}:{col}: unknown start of token: {ch:?}"));
            }
        }
    }
    mismatch.map(|(o, a)| unterminated_literal(b).unwrap_or_else(|| {
        if b[o..a].contains(&b'\n') {
            format!("{}: unclosed delimiter\n{}: mismatched closing delimiter: `{}`", place(o), place(a), b[a] as char)
        } else {
            format!("{}: mismatched closing delimiter: `{}`", place(o), b[a] as char)
        }
    }))
}

#[inline(never)]
fn split_items(src: &str) -> Result<Vec<SrcItem>, String> {
    let s = src.as_bytes();
    let n = s.len();
    let mut i = 0;
    let mut items: Vec<SrcItem> = vec![];
    let mut depth: i32 = 0;
    let mut st = St {
        s,
        cur: None,
        prev_ws: true,
        prev_punct: false,
        buf: Vec::with_capacity(4096),
        line_cache: (0, 1),
        seen_ident: false,
        head: [(0, 0); 2],
        n_head: 0,
        hash_at: 0,
        doc_open: None,
        doc_cuts: vec![],
        last_tok: (0, 0),
    };
    let mut mem = Members::default();
    // `use` / `const` / `static` / `type` は `}` ではなく `;` で終わる (`use a::{b, c};` / `const P: T = T { .. };`)
    let mut semi_only = false;
    // impl ブロックの中にいるときは、メンバの区切りを depth 1 で判定する
    let mut base: i32 = 0;
    let mut impl_header: Option<u32> = None;
    let mut impl_pending = false;
    let mut angle: i32 = 0;
    // ブロックが trait か impl か
    let mut is_trait = false;
    // `#![...]` (クレート属性) の途中か
    let mut inner_attr = false;
    macro_rules! tok {
        ($a:expr, $b:expr, $k:expr) => {{
            st.tok($a, $b, $k);
            if mem.mode != 0 {
                mem.step(s, st.last_tok, $k, $a, $b, depth);
            }
        }};
    }

    // Collect doc comment spans for out-of-line validation after splitting.
    let mut docs: Vec<(usize, usize)> = Vec::new();
    let mut float_literal = false;
    while i < n {
        let c = s[i];
        // 空白
        let class = BYTE_CLASS[c as usize];
        if class == SPACE {
            i += 1;
            while i < n && BYTE_CLASS[s[i] as usize] == SPACE { i += 1; }
            st.prev_ws = true;
            continue;
        }
        // コメント
        if c == b'/' && i + 1 < n && s[i + 1] == b'/' {
            let st0 = i;
            while i < n && s[i] != b'\n' {
                i += 1;
            }
            if s[st0..].starts_with(b"//!") || s[st0..].starts_with(b"///") && !s[st0..].starts_with(b"////") {
                docs.push((st0, i));
            }
            st.prev_ws = true;
            continue;
        }
        if c == b'/' && i + 1 < n && s[i + 1] == b'*' {
            let st0 = i;
            let mut d = 0;
            while i < n {
                if s[i] == b'/' && i + 1 < n && s[i + 1] == b'*' {
                    d += 1;
                    i += 2;
                } else if s[i] == b'*' && i + 1 < n && s[i + 1] == b'/' {
                    d -= 1;
                    i += 2;
                    if d == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            // (the file ends in it: rustc's E0758 at its start, also after the last item, where no item is left
            // unsplit to report it. An unterminated literal before it is the error instead, as in rustc's lexer)
            if d != 0 {
                if let Some(e) = unterminated_literal(s) {
                    return Err(e);
                }
            }
            if s[st0..].starts_with(b"/*!") || s[st0..].starts_with(b"/**")
                && !s[st0..].starts_with(b"/***") && !s[st0..].starts_with(b"/**/")
            {
                docs.push((st0, i));
            }
            st.prev_ws = true;
            continue;
        }
        let start = i;
        // 文字列系リテラル (接頭辞 b / r / br / c / cr を含む)
        // (looked for only where one can start: most tokens start with another byte)
        if (class == LITERAL || c == b'"') && let Some(end) = string_lit(s, i) {
            i = end;
            if doc_attr_text(s, start, end) {
                st.tok_text(start, end, 1u8, b"\"\"");
                if mem.mode != 0 {
                    mem.step(s, st.last_tok, 1, start, end, depth);
                }
                st.doc_open = Some(st.hash_at);
            } else {
                tok!(start, i, 1u8);
            }
            continue;
        }
        if matches!(class, IDENT | LITERAL) {
            if c == b'r' && i + 2 < n && s[i + 1] == b'#' && is_ident_start(s[i + 2]) {
                i += 2; // raw ident
            }
            // The first byte (also after r#) already passed is_ident_start.
            i += 1;
            while i < n && is_ident_cont(s[i]) {
                i += 1;
            }
            tok!(start, i, 2u8);
            if depth == base && st.n_head < 2 {
                let w = &s[start..i];
                if !matches!(w, b"pub" | b"crate" | b"super" | b"in") {
                    st.head[st.n_head] = (start as u32, i as u32);
                    st.n_head += 1;
                    let h0 = &s[st.head[0].0 as usize..st.head[0].1 as usize];
                    semi_only = match (h0, st.n_head) {
                        (b"use" | b"static" | b"type", _) => true,
                        (b"const", 1) => true,
                        (b"const", _) => {
                            let h1 = &s[st.head[1].0 as usize..st.head[1].1 as usize];
                            !matches!(h1, b"fn" | b"unsafe" | b"extern" | b"async")
                        }
                        _ => false,
                    };
                }
            }
            if depth == 0 && !st.seen_ident {
                let w = &s[start..i];
                // `unsafe impl` / `pub trait` に備えて unsafe と pub は読み飛ばす
                if w != b"unsafe" && w != b"pub" {
                    st.seen_ident = true;
                    impl_pending = w == b"impl" || w == b"trait";
                    is_trait = w == b"trait";
                }
            }
            continue;
        }
        if c.is_ascii_digit() {
            i += 1;
            while i < n
                && (is_ident_cont(s[i]) || (s[i] == b'.' && i + 1 < n && s[i + 1].is_ascii_digit()))
            {
                i += 1;
            }
            tok!(start, i, 3u8);
            // (`3f32`: the suffix is a name the prelude selection looks for, as `f32` written as a type is)
            let hex = s[start] == b'0' && start + 1 < i && matches!(s[start + 1], b'x' | b'X' | b'b' | b'o');
            if !hex && !float_literal {
                float_literal = decimal_float_literal(s, start, i);
            }
            if i - start > 3 && !hex && matches!(&s[i - 3..i], b"f32" | b"f64") {
                if let Some(cur) = st.cur.as_mut() {
                    cur.2.push(((i - 3) as u32, i as u32));
                }
            }
            continue;
        }
        if c == b'\'' {
            // 文字リテラル or ライフタイム
            if i + 1 < n && s[i + 1] == b'\\' {
                i += 2;
                while i < n && s[i] != b'\'' {
                    i += 1;
                }
                i += 1;
                tok!(start, i.min(n), 1u8);
                continue;
            }
            let ch_len = utf8_len(s.get(i + 1).copied().unwrap_or(0));
            if i + 1 + ch_len < n && s[i + 1 + ch_len] == b'\'' {
                i += 2 + ch_len;
                tok!(start, i, 1u8);
                continue;
            }
            i += 1;
            while i < n && is_ident_cont(s[i]) {
                i += 1;
            }
            tok!(start, i, 4u8);
            continue;
        }
        // 記号 (1 byte ずつ。直前が空白かどうかもハッシュに入れて `&&` と `& &` を区別)
        i += 1;
        // impl ブロックの閉じ括弧はどのアイテムにも属さない
        if c == b'}' && impl_header.is_some() && depth == 1 {
            if let Some((sp, ..)) = st.cur {
                // (attributes with no item after them, `impl Foo { #[stable(..)] }`: rustc's error at the first)
                let sp = sp as usize;
                if attrs_only(std::str::from_utf8(&s[sp..start]).unwrap_or("")) {
                    let col = std::str::from_utf8(&s[s[..sp].iter().rposition(|&c| c == b'\n').map_or(0, |p| p + 1)..sp]).map_or(1, |l| l.chars().count() + 1);
                    return Err(format!("{}:{col}: expected item after attributes", st.line_at(sp)));
                }
                if s[sp..start].strip_prefix(b"default").is_some_and(|rest| rest.first().is_some_and(u8::is_ascii_whitespace)) {
                    let col = src[..sp].rsplit('\n').next().unwrap_or("").chars().count() + 1;
                    return Err(format!("{}:{col}: `default` is not followed by an item", st.line_at(sp)));
                }
                return Err(format!(
                    "{}:1: unterminated item in impl block",
                    st.line_at(start)
                ));
            }
            depth = 0;
            base = 0;
            impl_header = None;
            continue;
        }
        if c == b'#' && depth == base && st.cur.is_none() {
            let mut j = i;
            while j < n && s[j].is_ascii_whitespace() {
                j += 1;
            }
            inner_attr = j < n && s[j] == b'!';
        }
        tok!(start, i, 5u8);
        // (a struct's, union's or enum's body: its member names (Members))
        if c == b'{' && depth == base && angle <= 0 && mem.mode == 0 && mem.at == 0 && st.n_head >= 2 {
            let h0 = &s[st.head[0].0 as usize..st.head[0].1 as usize];
            if matches!(h0, b"struct" | b"union" | b"enum") {
                mem.mode = if h0 == b"enum" { 2 } else { 1 };
                mem.at = base + 1;
                mem.start[0] = true;
            }
        }
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            // (generic arguments in an item's head may hold a block: `fn f() -> Foo<{ N }> {` /
            // `impl X for Foo<{ N }> {` do not end at the block's `}`)
            b'<' if depth == base && !semi_only => angle += 1,
            b'>' if depth == base && !semi_only && !(start > 0 && matches!(s[start - 1], b'-' | b'=')) => angle -= 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth < 0 {
                    return Err(format!(
                        "{}:1: unbalanced `{}`",
                        st.line_at(start),
                        c as char
                    ));
                }
            }
            _ => {}
        }
        let header_end = c == b'{' && depth == 1 && impl_pending && angle <= 0;
        let attr_end = inner_attr && c == b']' && depth == base;
        let item_end = depth == base && (c == b';' || (c == b'}' && !semi_only && angle <= 0));
        if header_end || attr_end || item_end {
            let (sp, ln, idents) = st.cur.take().unwrap();
            let mut h = KeyHasher::new();
            let kind = if attr_end {
                inner_attr = false;
                ItemKind::InnerAttr
            } else if header_end {
                if is_trait {
                    ItemKind::TraitHeader
                } else {
                    ItemKind::ImplHeader
                }
            } else if let Some(hi) = impl_header {
                // メンバのハッシュにはヘッダ (= self 型 / trait 名) を含める
                h.add(&items[hi as usize].hash);
                if is_trait {
                    ItemKind::TraitMember(hi)
                } else {
                    ItemKind::ImplMember(hi)
                }
            } else {
                ItemKind::Normal
            };
            h.add(&st.buf[..]);
            let hash = h.finish();
            // (the definition's: the hash the item would have without its doc attributes, and its header without
            // its: as `hash` is made, of what is left of buf)
            let header = match kind {
                ItemKind::ImplMember(hi) | ItemKind::TraitMember(hi) => Some(&items[hi as usize]),
                _ => None,
            };
            let def_hash = if st.doc_cuts.is_empty() && header.is_none_or(|it| it.def_hash == it.hash) {
                hash
            } else {
                let mut kept = Vec::with_capacity(st.buf.len());
                let mut at = 0;
                for &(a, z) in &st.doc_cuts {
                    kept.extend_from_slice(&st.buf[at..a]);
                    at = z;
                }
                kept.extend_from_slice(&st.buf[at..]);
                let mut d = KeyHasher::new();
                if let Some(it) = header {
                    d.add(&it.def_hash);
                }
                d.add(&kept[..]);
                d.finish()
            };
            // (and with its member names left out: each one's tokens a mark in buf, and the names, as program.rs
            // hashes those of the definition it reads, to see they are the same)
            let shape = (!mem.off && !mem.cuts.is_empty() && kind == ItemKind::Normal).then(|| {
                let mut cuts: Vec<(usize, usize, bool)> = st.doc_cuts.iter().map(|&(a, z)| (a, z, false))
                    .chain(mem.cuts.iter().map(|&(a, z)| (a, z, true))).collect();
                cuts.sort_unstable();
                let mut kept = Vec::with_capacity(st.buf.len());
                let mut at = 0;
                for &(a, z, mark) in &cuts {
                    kept.extend_from_slice(&st.buf[at.min(a)..a]);
                    if mark {
                        kept.push(0xee);
                    }
                    at = at.max(z);
                }
                kept.extend_from_slice(&st.buf[at..]);
                let mut d = KeyHasher::new();
                d.add(&kept[..]);
                let mut n = KeyHasher::new();
                for &(a, z) in &mem.names {
                    n.add(std::str::from_utf8(&s[a..z]).ok()?);
                }
                Some(Box::new((d.finish(), n.finish())))
            }).flatten();
            mem = Members::default();
            st.doc_cuts.clear();
            st.doc_open = None;
            st.buf.clear();
            st.seen_ident = false;
            st.n_head = 0;
            semi_only = false;
            // (`impl X;` のような壊れたアイテムの後で、次の `{` をヘッダにしない: アイテムの境界では状態を戻す)
            impl_pending = false;
            angle = 0;
            if header_end {
                impl_pending = false;
                impl_header = Some(items.len() as u32);
                base = 1;
            }
            items.push(SrcItem {
                start: sp,
                end: i,
                line: ln,
                hash,
                def_hash,
                shape,
                idents,
                float_literal,
                kind,
            });
            float_literal = false;
        }
    }
    // (E0585: out of line, so the loop above compiles as it did)
    if !docs.is_empty() {
        validate_doc_comments(s, docs)?;
    }
    if impl_header.is_some() {
        if let Some(error) = unterminated_literal(s) {
            return Err(error);
        }
        let (index, line) = src.lines().enumerate().last().unwrap_or_default();
        let column = line.chars().count() + 1 + usize::from(src.ends_with('\n'));
        return Err(format!("{}:{column}: this file contains an unclosed delimiter", index + 1));
    }
    if let Some((sp, ln, ..)) = st.cur {
        // (attributes with no item after them at the end: those of a `macro_rules!` that expansion took out
        // (`#[macro_export] macro_rules! m { .. }` last in a file))
        let mut rest = std::str::from_utf8(&s[sp as usize..]).unwrap_or("").trim_start();
        while let Some(r) = rest.strip_prefix("#[") {
            let mut d = 1;
            let mut end = None;
            for (i, c) in r.char_indices() {
                match c {
                    '[' => d += 1,
                    ']' => {
                        d -= 1;
                        if d == 0 {
                            end = Some(i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            match end {
                Some(e) => rest = r[e + 1..].trim_start(),
                None => break,
            }
        }
        if rest.is_empty() {
            return Ok(items);
        }
        // (a literal or a comment the file ends in: rustc's lexer reports it, at its start, before the delimiters)
        if let Some(e) = unterminated_literal(s) {
            return Err(e);
        }
        // (more delimiters opened than closed to the end: rustc's error at the end of the file, its last line)
        if unclosed_delims(rest.as_bytes()) {
            let src = std::str::from_utf8(s).unwrap_or("");
            let last = src.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()).map(|(i, _)| i + 1).last().unwrap_or(1);
            return Err(format!("{last}:1: this file contains an unclosed delimiter"));
        }
        return Err(unterminated_item(src, sp as usize, ln as usize));
    }
    Ok(items)
}

// Keep grammar recovery off the item-splitting hot path. An unclosed
// angle bracket can hide an impl body from the splitter.
#[cold]
#[inline(never)]
fn unterminated_item(src: &str, sp: usize, ln: usize) -> String {
    let text = &src[sp..];
    if text.trim_start().strip_prefix("impl").is_some_and(|rest| rest.trim_start().starts_with('<'))
        && let Err(error) = crate::parse::parse_file(text)
        && let Some((row, rest)) = error.split_once(':')
        && let Ok(row) = row.parse::<usize>()
    {
        return format!("{}:{rest}", ln + row - 1);
    }
    format!("{ln}:1: unterminated item starting here (byte {sp})")
}

/// Whether b leaves `(` `[` `{` open at its end with every closer matching, outside strings, chars and comments (roughly: a lifetime's `'`
/// is told from a char's by the closing quote two or three bytes on)
fn unclosed_delims(b: &[u8]) -> bool {
    let mut stack: Vec<u8> = vec![];
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            // (block comments nest: `/* a /* b */ } */`)
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                let mut depth = 1;
                while i + 1 < b.len() && depth > 0 {
                    if b[i] == b'/' && b[i + 1] == b'*' {
                        depth += 1;
                        i += 2;
                    } else if b[i] == b'*' && b[i + 1] == b'/' {
                        depth -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                continue;
            }
            // (a raw string `r#".."#` (or `br"..")`: its end as the lexer reads it, quotes inside and all)
            b'r' | b'b' if (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')) && matches!(b.get(i + 1), Some(b'"' | b'#' | b'r')) => {
                match string_lit(b, i) {
                    Some(e) if e > i => {
                        i = e;
                        continue;
                    }
                    _ => {}
                }
            }
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'\'' if b.get(i + 2) == Some(&b'\'') || (b.get(i + 1) == Some(&b'\\') && b.get(i + 3) == Some(&b'\'')) => {
                i += if b[i + 1] == b'\\' { 3 } else { 2 };
            }
            c @ (b'(' | b'[' | b'{') => stack.push(c),
            c @ (b')' | b']' | b'}') => {
                let open = match c {
                    b')' => b'(',
                    b']' => b'[',
                    _ => b'{',
                };
                // (a closer that does not match: a mismatched delimiter, reported where the item starts)
                if stack.pop() != Some(open) {
                    return false;
                }
            }
            _ => {}
        }
        i += 1;
    }
    !stack.is_empty()
}

fn utf8_len(b: u8) -> usize {
    match b {
        0xf0.. => 4,
        0xe0.. => 3,
        0xc0.. => 2,
        _ => 1,
    }
}

/// Whether a text is outer attributes alone (`#[..]` groups, whitespace and comments between), at least one
#[cold]
fn attrs_only(text: &str) -> bool {
    let mut rest = text.trim_start();
    if !rest.starts_with("#[") {
        return false;
    }
    while let Some(r) = rest.strip_prefix("#[") {
        let mut d = 1;
        let Some(e) = r.char_indices().find_map(|(i, c)| {
            match c {
                '[' => d += 1,
                ']' => d -= 1,
                _ => {}
            }
            (d == 0).then_some(i)
        }) else {
            return false;
        };
        rest = r[e + 1..].trim_start();
        while rest.starts_with("//") {
            rest = rest[rest.find('\n').unwrap_or(rest.len())..].trim_start();
        }
    }
    rest.is_empty()
}

/// rustc's lexer error for a string, a raw string or a block comment that the file ends in, at its start: E0765
/// "unterminated double quote string" (E0766 for a byte string), E0748 "unterminated raw string", E0758
/// "unterminated block comment". Read only when the items do not split (an error is reported anyway)
#[cold]
pub fn unterminated_literal(s: &[u8]) -> Option<String> {
    let n = s.len();
    let at = |i: usize, m: &str| {
        let line = 1 + s[..i].iter().filter(|&&c| c == b'\n').count();
        let col = std::str::from_utf8(&s[s[..i].iter().rposition(|&c| c == b'\n').map_or(0, |p| p + 1)..i]).map_or(1, |l| l.chars().count() + 1);
        Some(format!("{line}:{col}: {m}"))
    };
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80;
    let mut i = 0;
    while i < n {
        let c = s[i];
        if c == b'/' && s.get(i + 1) == Some(&b'/') {
            i += s[i..].iter().position(|&c| c == b'\n').unwrap_or(n - i);
        } else if c == b'/' && s.get(i + 1) == Some(&b'*') {
            let (st, mut d) = (i, 0u32);
            loop {
                if i + 1 >= n {
                    // (`/**` and `/*!` open a doc comment, which rustc names so; `/***` and `/**/` do not)
                    let t = &s[st..];
                    let doc = t.starts_with(b"/*!") || (t.starts_with(b"/**") && !t.starts_with(b"/***") && !t.starts_with(b"/**/"));
                    return at(st, if doc { "unterminated block doc-comment (E0758)" } else { "unterminated block comment (E0758)" });
                }
                if s[i] == b'/' && s[i + 1] == b'*' {
                    d += 1;
                    i += 2;
                } else if s[i] == b'*' && s[i + 1] == b'/' {
                    d -= 1;
                    i += 2;
                    if d == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
        } else if c == b'\'' {
            // (a char literal, `'x'` / `'\''`, or a lifetime)
            let close = if s.get(i + 1) == Some(&b'\\') { s[i + 3.min(n - i)..].iter().position(|&c| c == b'\'').map(|p| i + 3 + p) } else { Some(i + 1 + s.get(i + 1).map_or(1, |&b| utf8_len(b))).filter(|&e| s.get(e) == Some(&b'\'')) };
            i = match close {
                Some(e) => e + 1,
                None => i + 1,
            };
        } else if ident(c) {
            let (st, raw) = (i, c == b'r' || ((c == b'b' || c == b'c') && s.get(i + 1) == Some(&b'r')));
            let mut j = if raw && c != b'r' { i + 2 } else { i + 1 };
            if raw && (s.get(j) == Some(&b'#') || s.get(j) == Some(&b'"')) {
                let h = s[j..].iter().take_while(|&&c| c == b'#').count();
                if s.get(j + h) == Some(&b'"') {
                    j += h + 1;
                    let end = (j..n).find(|&k| s[k] == b'"' && s.len() >= k + 1 + h && s[k + 1..k + 1 + h].iter().all(|&c| c == b'#'));
                    match end {
                        Some(k) => i = k + 1 + h,
                        None => return at(st, "unterminated raw string (E0748)"),
                    }
                    continue;
                }
            }
            if (c == b'b' || c == b'c') && s.get(i + 1) == Some(&b'"') {
                i += 1;
                continue;
            }
            if c == b'b' && s.get(i + 1) == Some(&b'\'') {
                // Unlike a bare apostrophe, the byte prefix cannot begin a lifetime.
                let body = i + 2;
                let mut end = body + match s.get(body) {
                    Some(b'\\') => 2,
                    Some(b'\'') => usize::from(s.get(body + 1) == Some(&b'\'')),
                    Some(&byte) => utf8_len(byte),
                    None => 0,
                };
                while end < n && !matches!(s[end], b'\'' | b'\n') {
                    end += 1;
                }
                if s.get(end) != Some(&b'\'') {
                    return at(st, "unterminated byte constant (E0763)");
                }
                i = end + 1;
                continue;
            }
            while j < n && ident(s[j]) {
                j += 1;
            }
            i = j;
        } else if c == b'"' {
            let byte = i > 0 && s[i - 1] == b'b';
            let st = if byte { i - 1 } else { i };
            let mut j = i + 1;
            while j < n && s[j] != b'"' {
                j += if s[j] == b'\\' { 2 } else { 1 };
            }
            if j >= n {
                return at(st, if byte { "unterminated double quote byte string (E0766)" } else { "unterminated double quote string (E0765)" });
            }
            i = j + 1;
        } else {
            i += 1;
        }
    }
    None
}

/// string_lit, looked for only at the bytes a string, byte or C string literal starts with (`"`, `b`, `r`, `c`): the
/// others are most tokens, and string_lit is not inlined
#[inline(always)]
/// Whether the string literal s[start..end] is a doc attribute's text (`#[doc = ".."]`, `#![doc = ".."]`, as a
/// derive's expansion writes a doc comment): not in an item's hash, as a doc comment's text is not (comments are not)
fn doc_attr_text(s: &[u8], start: usize, end: usize) -> bool {
    let back = |mut i: usize| {
        while i > 0 && s[i - 1].is_ascii_whitespace() {
            i -= 1;
        }
        i
    };
    let i = back(start);
    if i == 0 || s[i - 1] != b'=' || (i > 1 && matches!(s[i - 2], b'=' | b'!' | b'<' | b'>')) {
        return false;
    }
    let i = back(i - 1);
    if i < 3 || &s[i - 3..i] != b"doc" || (i > 3 && is_ident_cont(s[i - 4])) {
        return false;
    }
    let i = back(i - 3);
    if i == 0 || s[i - 1] != b'[' {
        return false;
    }
    let mut i = back(i - 1);
    if i > 0 && s[i - 1] == b'!' {
        i = back(i - 1);
    }
    if i == 0 || s[i - 1] != b'#' {
        return false;
    }
    let mut j = end;
    while j < s.len() && s[j].is_ascii_whitespace() {
        j += 1;
    }
    s.get(j) == Some(&b']')
}

pub(crate) fn string_lit_at(s: &[u8], i: usize) -> Option<usize> {
    if matches!(s.get(i), Some(b'"' | b'b' | b'r' | b'c')) { string_lit(s, i) } else { None }
}

/// 位置 i から文字列リテラルが始まっていればその終端を返す。
fn string_lit(s: &[u8], mut i: usize) -> Option<usize> {
    let n = s.len();
    // 接頭辞
    if i < n && (s[i] == b'b' || s[i] == b'c') {
        if i + 1 < n && (s[i + 1] == b'"' || s[i + 1] == b'r') {
            i += 1;
        } else if s[i] == b'b' && i + 1 < n && s[i + 1] == b'\'' {
            // b'x'
            let mut j = i + 2;
            if j < n && s[j] == b'\\' {
                j += 1;
            }
            j += 1;
            while j < n && s[j] != b'\'' {
                j += 1;
            }
            return Some((j + 1).min(n));
        } else {
            return None;
        }
    }
    if i < n && s[i] == b'r' {
        let mut j = i + 1;
        let mut hashes = 0;
        while j < n && s[j] == b'#' {
            hashes += 1;
            j += 1;
        }
        if j >= n || s[j] != b'"' {
            return None;
        }
        j += 1;
        loop {
            if j >= n {
                return Some(n);
            }
            if s[j] == b'"'
                && s.len() >= j + 1 + hashes
                && s[j + 1..j + 1 + hashes].iter().all(|&c| c == b'#')
            {
                return Some(j + 1 + hashes);
            }
            j += 1;
        }
    }
    if i < n && s[i] == b'"' {
        let mut j = i + 1;
        while j < n && s[j] != b'"' {
            if s[j] == b'\\' {
                j += 1;
            }
            j += 1;
        }
        return Some((j + 1).min(n));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macro_namespace_tokens_across_quoted_and_sparse_markers() {
        let gap = "let free = 0; ".repeat(512);
        let src = format!(r##"#![allow(test)]#[a(b!())]first!(); {gap}
            // #[ignored] !
            let s = "! #"; stringify!(nested!([inside]))last!(); plain; #[unfinished"##);
        let toks = tokenize_text(src.as_bytes());
        let protected = macro_ns_toks(&toks, src.as_bytes());
        let names: Vec<_> = toks.iter().zip(protected).filter_map(|(&(kind, a, b), marked)| {
            (marked && kind == 0).then(|| &src[a..b])
        }).collect();
        assert_eq!(names, ["allow", "test", "a", "b", "first", "stringify", "nested", "inside", "last", "unfinished"]);
    }

    #[test]
    fn block_tokens_match_scalar_at_every_alignment() {
        fn check(s: &[u8]) {
            let mut expected = Vec::new();
            let mut at = 0;
            while at < s.len() {
                let (next, tok) = lex_step(s, at);
                expected.extend(tok);
                at = next;
            }
            assert_eq!(tokenize_text(s), expected, "{s:?}");
            let compact: Vec<_> = expected.iter().map(|&(k, a, b)| (k, a as u32, b as u32)).collect();
            assert_eq!(tokenize_compact(s), compact);
            let mut appended = vec![(0, 0, 4)];
            append_tokens(s, 5, &mut appended);
            assert_eq!(appended[0], (0, 0, 4));
            assert!(appended[1..].iter().copied().eq(expected.iter().map(|&(k, a, b)| (k, a + 5, b + 5))));
        }
        for pad in 0..32 {
            let mut text = vec![b' '; pad];
            text.extend_from_slice(br####"0123u8 id_09ab1 b'c' 'a 'x' '\"' "a\"b" r##"abc"## br#"hi"# c"c" cr"hi"
                a/b /* outer /* inner */ tail */ a // line
                _A0a9________________________________________________XYZ12 "####);
            text.extend_from_slice("変数42 α9β".as_bytes());
            check(&text);
            for b in 0..=255 {
                text[pad + 37] = b;
                check(&text);
            }
        }
    }


    #[test]
    fn cyclic_module_alias_keeps_glob_formatting_traits() {
        // An alias can hide the root module it imports from. Its resolution
        // oscillates while an unrelated formatting re-export stays in scope.
        let mut src = String::from("pub mod x { pub mod y {} }\nmod traits { pub use std::fmt::Display; }\n");
        for i in 0..24 {
            src.push_str(&format!("pub trait T{i} {{}}\nuse std::fmt::Debug as D{i};\n"));
        }
        src.push_str("mod consumer {\nuse x::y as x;\nuse traits::*;\nfn f() {}\n}\n");
        let line = src.lines().position(|l| l.contains("fn f")).unwrap() as u32 + 1;
        let scopes = fmt_trait_scopes(&src, None);
        assert!(scopes.iter().any(|&(start, end, flags)| start.0 <= line && line <= end.0 && flags & 1 != 0), "{scopes:?}");
    }

    #[test]
    fn module_aliases_ignore_collisions_in_other_crates() {
        let library = "mod a { use std::thread; fn f() { thread::yield_now(); } }";
        let other = "mod b { mod thread {} }";
        let crates = ["a".to_string(), "b".to_string()];
        for text in [format!("{library} {other}"), format!("{other} {library}")] {
            assert_eq!(super::expand_module_aliases_with_spans(&text, &crates, None), None);
        }
        let same = "mod a { mod thread {} mod worker { use std::thread; fn f() { thread::yield_now(); } } }";
        let expected = same.replace("thread::yield_now", "std::thread::yield_now");
        assert_eq!(super::expand_module_aliases_with_spans(same, &crates, None), Some(expected));
    }

    #[test]
    fn crate_root_standard_aliases_do_not_leak_between_dependencies() {
        let src = "mod a { mod inside { type E = crate::sys::Error; } use std::io as sys; }\n                   mod b { use std::fs as sys; type F = crate::sys::File; }\n                   fn f() { use std::io as sys; let _ = crate::sys::Result; }";
        let out = qualify_crate_std_aliases(src, &["a".into(), "b".into()], &mut vec![]).unwrap();
        assert!(out.contains("type E = std::io::Error;"), "{out}");
        assert!(out.contains("type F = std::fs::File;"), "{out}");
        assert!(out.contains("let _ = crate::sys::Result;"), "{out}");
    }

    #[test]
    fn appended_items_compose_with_pending_token_edits() {
        let base = "fn x() {}\n".repeat(1100);
        let _ = tokenize_shared(base.as_bytes());
        let mut text = base.clone();
        text.replace_range(3..4, "long_name");
        note_rewrite(base.as_bytes(), text.as_bytes(), &[(3, 4, 9)]);
        for tail in ["\nfn added() { let a = r##", "\"body\"##; }", "\n"] {
            let old = text.len();
            text.push_str(tail);
            note_rewrite(&text.as_bytes()[..old], text.as_bytes(), &[(old, old, tail.len())]);
        }
        assert_eq!(*tokenize_shared(text.as_bytes()), tokenize_text(text.as_bytes()));
    }

    /// The tokens retokenize works out from a text's and a rewrite's edits are the rewritten text's: edits at random
    /// places of texts of every kind of token, comments and raw strings, with replacements that join, split or open them
    #[test]
    fn cfg_rewrites_keep_the_tokens_of_the_configured_text() {
        let mut src = "fn kept() { let _ = 42; }\n".repeat(512);
        src.push_str(r##"
            pub(crate) extern crate core;
            extern crate helper as other;
            #[cfg(all())] #[cfg(any())] fn disabled() { let _ = r#"raw"#; }
            #[cfg_attr(all(), inline)] fn f() { let _ = cfg!(any()); }
            #[test] fn example() {}
        "##);
        let out = crate::cfg::strip(&src, &crate::cfg::CfgSet::default()).unwrap();
        assert_eq!(out.len(), src.len());
        assert!(!out.contains("disabled"));
        assert!(out.contains("false"));
        assert_eq!(*tokenize_shared(out.as_bytes()), tokenize_text(out.as_bytes()));
    }

    #[test]
    fn retokenize_matches_tokenize() {
        let base: &[u8] = b"fn main() { let r#x = r##\"a\"# b\"##; /* c /* d */ e */ let y = 'a'; let z: &'static str = \"s\\\"t\"; // end\n\
            br#\"q\"# c\"w\" b'\\n' '\\u{1F600}' x/y /z//k\n*/ r #x r#\"u\"#y '\xc3\xa9' 'ab \t\n}\n";
        let pieces: [&[u8]; 18] = [b"", b" ", b"\n", b"x", b"_y9", b"\"", b"'", b"/*", b"*/", b"//", b"#", b"r#", b"r\"", b"b'", b"\\", b"\"a b\" c", b"r##########", b"#########\""];
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut rnd = |m: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % m as u64) as usize
        };
        let mut texts = vec![base.to_vec()];
        let mut big = Vec::new();
        while big.len() < 5000 {
            big.extend_from_slice(base);
        }
        texts.push(big);
        for old in &texts {
            let old_toks = tokenize_text(old);
            for _ in 0..3000 {
                let n_edits = 1 + rnd(6);
                let mut at: Vec<usize> = (0..n_edits * 2).map(|_| rnd(old.len() + 1)).collect();
                at.sort();
                let mut edits = vec![];
                let mut new = vec![];
                let mut last = 0;
                for e in at.chunks(2) {
                    let (a, b) = (e[0], if rnd(3) == 0 { e[0] } else { e[1] });
                    let rep: Vec<u8> = (0..rnd(3)).flat_map(|_| pieces[rnd(pieces.len())].to_vec()).collect();
                    new.extend_from_slice(&old[last..a]);
                    new.extend_from_slice(&rep);
                    edits.push((a, b, rep.len()));
                    last = b;
                }
                new.extend_from_slice(&old[last..]);
                assert!(edits_rewrite(old, &new, &edits));
                assert_eq!(retokenize(old, &old_toks, &new, &edits), tokenize_text(&new), "{edits:?} {:?}", String::from_utf8_lossy(&new));
            }
        }
        // (a raw string's prefix `r` and more `#`s than RELEX_LOOK, the quote after them written by the edit)
        let old = b"let a = r##########x b \"##########; c";
        let at = old.iter().position(|&c| c == b'x').unwrap();
        let mut new = old.to_vec();
        new[at] = b'"';
        assert_eq!(retokenize(old, &tokenize_text(old), &new, &[(at, at + 1, 1)]), tokenize_text(&new));
        assert!(!edits_rewrite(b"abc", b"abd", &[(0, 1, 1)]));
        assert!(!edits_rewrite(b"abc", b"xbc", &[(1, 1, 0), (0, 1, 1)]));
        assert!(edits_rewrite(b"abc", b"xbc", &[(0, 1, 1)]));
    }

    /// The byte tables and the word-at-a-time scans answer what the byte-by-byte definitions do
    #[test]
    fn byte_scans_match_their_definitions() {
        for c in 0..=255u8 {
            assert_eq!(is_ident_start(c), c.is_ascii_alphabetic() || c == b'_' || c >= 0x80, "{c}");
            assert_eq!(is_ident_cont(c), c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80, "{c}");
        }
        let texts: Vec<Vec<u8>> = vec![
            b"".to_vec(), b"\n".to_vec(), b"abc".to_vec(), b"a\nb\n\nc".to_vec(), vec![b'\n'; 37],
            (0..300u32).map(|i| if i % 7 == 3 { b'\n' } else { (i % 251) as u8 }).collect(),
            (0..64u32).map(|i| [0x0a, 0x8a, 0x0b, 0x09, 0xff, 0x00][(i % 6) as usize]).collect(),
            // (more than the 255 words a byte of count_newlines's sum counts, all newlines and some)
            vec![b'\n'; 8 * 300 + 5],
            (0..20_011u32).map(|i| if i % 3 == 0 || i % 11 == 5 { b'\n' } else { (i % 256) as u8 }).collect(),
        ];
        for t in &texts {
            assert_eq!(count_newlines(t), t.iter().filter(|&&b| b == b'\n').count());
            for i in 0..=t.len() {
                let want = t[i..].iter().position(|&b| b == b'\n').map_or(t.len(), |p| i + p);
                assert_eq!(newline_from(t, i), want);
            }
        }
    }

    /// angle_scopes: the forward table answers what the backward scan of in_angle_scope answers, for every token of
    /// the repository's test programs and of brackets that do not match.
    #[test]
    fn angle_scopes_match_the_backward_scan() {
        let mut texts: Vec<String> = [
            "fn f<T: Iterator<Item = u8>, U>(a: T, b: U) where T: Clone, U: Into<u8> {}",
            "x < y, z: u8 ; > a, b = c ) ] } d, e: f",
            ">>> a, b: c <<< d, e = f",
            "f(a -> b, c: d) < e, g: h -> i, j = k",
            "struct S { a: u8, b: Vec<(u8, u16)>, c: Box<dyn Fn(u8) -> u8 + Send> } impl<I: Iterator<Item: Copy>> S {}",
        ]
        .map(String::from)
        .to_vec();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests");
        let mut dirs = vec![root];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    dirs.push(p);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    texts.extend(std::fs::read_to_string(&p).ok());
                }
            }
        }
        assert!(texts.len() > 100, "the test programs were not found");
        for text in &texts {
            let s = text.as_bytes();
            let toks = tokenize(s);
            let table = angle_scopes(&toks, s);
            let cell = AngleScopes::default();
            for k in 0..toks.len() {
                assert_eq!(table[k], in_angle_scope(&toks, s, k), "token {k} of {:?}", &text[..text.len().min(200)]);
                assert_eq!(assoc_binding_key_in(&toks, s, k, &cell), assoc_binding_key(&toks, s, k), "token {k}");
            }
        }
    }

    /// has_inline_item: an item on the same line after `{` / `;` / `}`, also after attributes; an attribute with a
    /// string or brackets in it (`#[doc = "]"]`) is taken as followed by an item (the full preparation decides)
    #[test]
    fn inline_item_after_attributes() {
        assert!(has_inline_item("fn outer() { fn inner() {} }"));
        assert!(has_inline_item("fn outer() { #[inline] fn inner() {} }"));
        assert!(has_inline_item("fn outer() { #[doc = \"]\"] fn inner() {} inner() }"));
        assert!(!has_inline_item("fn outer() { #[allow(unused)] let x = 1; }"));
        assert!(!has_inline_item("fn outer() {\n    let x = 1;\n}"));
    }

    /// Edition 2021's reserved prefixes: an identifier right before `#` / `"` / `'`, and what only looks like one
    #[test]
    fn reserved_prefixes() {
        let bad = |s: &str| unknown_prefix(s).unwrap_or_default();
        assert_eq!(bad("m!(foo#bar);"), "1:4: prefix `foo` is unknown");
        assert_eq!(bad("x\nm!(foo\"s\");"), "2:4: prefix `foo` is unknown");
        assert_eq!(bad("m!(foo'b');"), "1:4: prefix `foo` is unknown");
        assert_eq!(bad("m!('prefix#lt);"), "1:5: prefix `prefix` is unknown");
        assert_eq!(bad("m!($x#y);"), "1:5: prefix `x` is unknown");
        for ok in [
            "let s = \"abc\"; let c = 'x'; let t = b\"by\"; let u = b'y';",
            "let r = r#\"a \"q\" foo#bar\"#; let rr = r##\"x\"#y\"##; let raw = br\"z\"; let cs = c\"c\";",
            "fn f<'a>(x: &'a str) -> &'a str { x } let e = '\\n'; let q = '\\'';",
            "// foo#bar \"x\"y\n/* a\"b /* foo#bar */ */ let n = 1u8;",
            "m!(r#let#foo); let r#match = 1; m!($x # y); let s = \"foo#bar\";",
            "m!(\"x\"tag#tail); m!('c'tag#t); m!('r#a); fn g<'a>(_: &'a u8) {} let n = 'a';",
        ] {
            assert_eq!(unknown_prefix(ok), None, "{ok}");
        }
    }

    #[test]
    fn prefix_scan_reports_hashes_in_code() {
        for (src, expected) in [
            (r##"let r#value = r#"#[test]"#; /* #[cfg(x)] */"##, false),
            ("// #[test]\n# /* attribute */ [test] fn f() {}", true),
            ("#[cfg_attr(all(), test)] fn f() {}", true),
        ] {
            let mut attrs = false;
            assert_eq!(unknown_prefix_noting_attrs(src, &mut attrs), None);
            assert_eq!(attrs, expected, "{src}");
        }
    }

    fn hashes(src: &str) -> Vec<Key> {
        split(src).unwrap().iter().map(|i| i.hash).collect()
    }

    /// In a workspace's source, a dependency crate's glob of its enum is written as paths by its own crate's enums
    /// only: another crate's enum with a variant of the same name changes nothing of its text (prep::rmeta takes a
    /// crate's text as it is in any dependent)
    #[test]
    fn glob_variants_shared_with_another_crate_only() {
        let a = "pub mod a {\npub enum U { Float(f64), Other }\nimpl U {\n    fn f(&self) -> u8 {\n        use self::U::*;\n        match *self { Float(_) => 1, Other => 2 }\n    }\n}\n}\n";
        let b = "pub mod b {\npub enum C { Other, Float }\n}\n";
        let crates: Vec<String> = ["a", "b"].iter().map(|x| x.to_string()).collect();
        assert!(qualify_glob_variants_with_spans(&format!("{a}{b}"), &crates, &mut vec![], None).is_none());
        // (not crate modules: shared, as before)
        let out = qualify_glob_variants_with_spans(&format!("{a}{b}"), &[], &mut vec![], None).unwrap();
        assert!(out.contains("U::Float(_) => 1"), "{out}");
    }

    #[test]
    fn module_enum_glob_uses_its_own_declaration_and_scope() {
        let src = r#"
            mod other {
                pub enum PopResult { Empty, ForeignOnly }
            }
            enum Unrelated { ForeignOnly }
            mod queue {
                pub(super) use self::PopResult::*;
                pub enum PopResult { Empty, Unshared }
                fn pop() -> PopResult { Empty }
                fn pop_spin(value: PopResult) -> bool {
                    match value { Empty => false, Unshared => true }
                }
                fn with_import() -> u8 { use crate::shadow::Empty; Empty }
                fn with_const() -> u8 { const Empty: u8 = 1; Empty }
                fn with_generic<Empty>(value: Empty) -> Empty { value }
                fn qualified<Empty: Has>() -> u8 { <Empty as Has>::N }
                fn cast<Empty>() { let _ = 0usize as *const Option<Empty>; }
                fn with_other_enum() -> crate::other::PopResult {
                    use crate::other::PopResult::ForeignOnly;
                    ForeignOnly
                }
                mod nested {
                    use crate::other::PopResult::*;
                    fn pop() -> crate::other::PopResult { Empty }
                }
            }
            mod shadow { pub const Empty: u8 = 0; }
        "#;
        let out = qualify_glob_variants(src, &mut vec![]).unwrap();
        assert!(out.contains("fn pop() -> PopResult { self::PopResult::Empty }"));
        assert!(out.contains("match value { self::PopResult::Empty => false, self::PopResult::Unshared => true }"));
        assert!(out.contains("fn with_import() -> u8 { use crate::shadow::Empty; Empty }"));
        assert!(out.contains("fn with_const() -> u8 { const Empty: u8 = 1; Empty }"));
        assert!(out.contains("fn with_generic<Empty>(value: Empty) -> Empty { value }"));
        assert!(out.contains("fn qualified<Empty: Has>() -> u8 { <Empty as Has>::N }"), "{out}");
        assert!(out.contains("fn cast<Empty>() { let _ = 0usize as *const Option<Empty>; }"), "{out}");
        assert!(out.contains("fn pop() -> crate::other::PopResult { Empty }"));
        assert!(!out.contains("self::PopResult::ForeignOnly"));

        let ambiguous = "mod m { use self::A::*; use self::B::*; enum A { X } enum B { X } fn f() -> A { X } }";
        assert!(qualify_glob_variants(ambiguous, &mut vec![]).is_none());
    }

    #[test]
    fn module_enum_glob_preserves_labels_lifetimes_and_macro_tokens() {
        let src = r#"
            enum Other { X, Tuple(u8) }
            mod m {
                use self::E::*;
                enum E { X, Tuple(u8) }
                macro_rules! m { ($X:ident) => { stringify!($X) }; }
                fn lifetime<'X>(value: &'X u8) -> &'X u8 { value }
                fn label() -> E { 'X: loop { break 'X X; } }
                fn text() -> &'static str { m!(X) }
                fn tuple() -> E { Tuple(1) }
            }
        "#;
        let out = qualify_glob_variants(src, &mut vec![]).unwrap();
        assert!(out.contains("fn lifetime<'X>(value: &'X u8) -> &'X u8 { value }"));
        assert!(out.contains("fn label() -> E { 'X: loop { break 'X self::E::X; } }"));
        assert!(out.contains("macro_rules! m { ($X:ident) => { stringify!($X) }; }"));
        assert!(out.contains("fn text() -> &'static str { m!(X) }"));
        assert!(out.contains("fn tuple() -> E { Tuple(1) }"));
    }

    #[test]
    fn module_enum_glob_recognizes_only_unshadowed_matches() {
        let src = "enum Other { Head } mod m { use self::E::*; enum E { Head } fn f(value: E) -> bool { matches!(value, r#Head) } }";
        let out = qualify_glob_variants(src, &mut vec![]).unwrap();
        assert!(out.contains("matches!(value, self::E::r#Head)"), "{out}");

        let raw_macro = "macro_rules! r#matches { (Head) => { true }; } enum Other { Head } mod m { use self::E::*; enum E { Head } fn f() -> bool { matches!(Head) } }";
        assert!(qualify_glob_variants(raw_macro, &mut vec![]).is_none());

        let qualified = "enum Other { Head } mod m { mod std { pub(crate) use crate::my_macro as matches; } use self::E::*; enum E { Head } fn f() -> bool { std::matches!(Head) } }";
        assert!(qualify_glob_variants(qualified, &mut vec![]).is_none());
    }

    #[test]
    fn module_enum_glob_preserves_other_globs_and_shorthand_bindings() {
        for wildcard in ["use crate::other::B::*;", "use crate::other::{B::*};", "use {crate::other::B::*};"] {
            let src = format!("mod other {{ pub enum B {{ X }} }} mod m {{ use self::E::*; {wildcard} enum E {{ X }} fn f() -> E {{ X }} }}");
            assert!(qualify_glob_variants(&src, &mut vec![]).is_none(), "{src}");
        }
        let src = r#"
            enum Other { X }
            mod m {
                use self::E::*;
                enum E { X }
                struct S { X: E }
                fn f() -> S { S { X } }
                fn g(S { X }: S) -> E { X }
            }
        "#;
        assert!(qualify_glob_variants(src, &mut vec![]).is_none());

        for declaration_and_pattern in [
            "struct lower { X: E } fn f(value: lower) { let lower { X } = value; }",
            "struct Holder<T> { X: T } fn f(value: Holder<E>) { let Holder::<E> { X } = value; }",
            "enum Wrap<T> { Item { X: T } } fn f(value: Wrap<E>) { let Wrap::<E>::Item { X } = value; }",
        ] {
            let src = format!("enum Other {{ X }} mod m {{ use self::E::*; enum E {{ X }} {declaration_and_pattern} }}");
            assert!(qualify_glob_variants(&src, &mut vec![]).is_none(), "{src}");
        }

        let macro_item = "enum Other { X } mod m { use self::E::*; enum E { X } macro_rules! def { () => { const X: u8 = 4; } } def!(); fn f() -> u8 { X } }";
        assert!(qualify_glob_variants(macro_item, &mut vec![]).is_none());
    }

    /// A path through glob re-exports names the item they reach: in a dependency crate, `crate::uid_t` with the
    /// root's `pub use unix::*;`, and `mylibc::passwd` from outside through two globs (`pub use self::linux::*;` in
    /// unix). libc 0.2: `crate::gid_t` in `unix/linux_like` was "cannot find type"
    #[test]
    fn public_variant_glob_keeps_the_value_beside_a_module() {
        let src = r#"
pub mod dep {
    mod inner {
        pub enum state { ready, done }
        pub use state::*;
    }
    mod state {}
    mod ready {}
    pub use inner::*;
}
fn main() { dep::ready.run(); }
"#;
        let out = rename_module_collisions_in(src, &["dep".to_string()]).unwrap();
        assert!(out.contains("mod ready {}"), "{out}");
        assert!(out.contains("dep__inner__state::ready.run()"), "{out}");
    }

    #[test]
    fn paths_through_glob_reexports() {
        let src = "mod mylibc {\n    pub mod unix {\n        pub type uid_t = u32;\n        pub mod linux {\n            pub struct passwd { pub pw_uid: crate::uid_t }\n            pub fn uid(p: &passwd) -> crate::uid_t { p.pw_uid }\n        }\n        pub use self::linux::*;\n    }\n    pub use unix::*;\n}\nfn main() {\n    let p = mylibc::passwd { pw_uid: 1 };\n    let _u: mylibc::uid_t = mylibc::uid(&p);\n}\n";
        let out = rename_module_collisions_in(src, &["mylibc".to_string()]).unwrap();
        assert!(!out.contains("crate::uid_t") && !out.contains("crate :: uid_t"), "{out}");
        assert!(out.contains("pw_uid: mylibc__unix__uid_t"), "{out}");
        assert!(out.contains("let p = mylibc__unix__linux__passwd {"), "{out}");
        assert!(out.contains("let _u: mylibc__unix__uid_t = mylibc__unix__linux__uid(&p);"), "{out}");
    }

    /// An inline assembly's const operand in a dependency crate, `k = const SHIFT_BITS` (lzma-rust2's range decoder):
    /// a use of the module's const, renamed as any other, not a block's `const` item of that name. A block's own
    /// `const LOCAL: u32` keeps its name
    #[test]
    fn asm_const_operand_names_the_module_const() {
        let src = "mod dep {\n    pub const K: u32 = 3;\n    mod m {\n        use crate::K;\n        pub fn f(x: u32) -> u32 {\n            const LOCAL: u32 = 1;\n            let mut y = x;\n            unsafe { core::arch::asm!(\"shl {y:e}, {k}\", y = inout(reg) y, k = const K, one = const LOCAL, options(pure, nomem, nostack)); }\n            y + K + LOCAL\n        }\n    }\n    pub use m::f;\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &["dep".to_string()]).unwrap();
        assert!(out.contains("k = const dep__K,"), "{out}");
        assert!(out.contains("y + dep__K + LOCAL"), "{out}");
        assert!(out.contains("one = const LOCAL,"), "{out}");
    }

    /// `crate::io::Error` of a crate whose root has `use std::{error, io};` (flate2's gz module), beside another crate
    /// that declares a `mod io` of its own (zopfli's, in zip's graph): std's io for the first crate still
    #[test]
    fn crate_std_alias_beside_another_crates_module_of_the_name() {
        let src = "mod flate2 {\n    use std::{error, io};\n    mod gz {\n        use crate::io::{ErrorKind, Error};\n        pub fn bad() -> Error { Error::new(ErrorKind::InvalidInput, \"x\") }\n    }\n}\nmod zopfli {\n    mod io {\n        pub struct Error;\n    }\n    use crate::io::Error;\n}\nfn main() {}\n";
        let out = qualify_crate_std_aliases(src, &["flate2".to_string(), "zopfli".to_string()], &mut vec![]).unwrap();
        assert!(out.contains("use std::io::{ErrorKind, Error};"), "{out}");
        assert!(out.contains("    use crate::io::Error;\n}"), "{out}");
    }

    /// `use crate::io;` of a crate whose root has `use std::{error, io};` (flate2's zio.rs, whose `io::Error::new` names
    /// it), beside another crate's `mod io` (zopfli's, in zip's graph): std's io, as the module itself
    #[test]
    fn crate_std_alias_imported_as_the_module_itself() {
        let src = "mod flate2 {\n    use std::{error, io};\n    mod zio {\n        use crate::io;\n        use crate::io as sio;\n        pub fn bad() -> io::Error { io::Error::new(sio::ErrorKind::InvalidInput, \"x\") }\n    }\n}\nmod zopfli {\n    mod io {\n        pub struct Error;\n    }\n    use crate::io;\n}\nfn main() {}\n";
        let out = qualify_crate_std_aliases(src, &["flate2".to_string(), "zopfli".to_string()], &mut vec![]).unwrap();
        assert!(out.contains("        use std::io;\n        use std::io as sio;\n"), "{out}");
        assert!(out.contains("    use crate::io;\n}"), "{out}");
    }

    /// `super::m::` in a module of the crate's root, and `self::m::` in the root, through the root's `use std::io as m;`
    /// (borsh's `pub mod io { pub use super::io_impl::{Error, ..}; }`): std's path. Not from deeper modules, whose
    /// `super` is another, nor where the root's module of the name is the crate's own
    #[test]
    fn crate_std_alias_through_super_and_self() {
        let src = "mod borsh {\n    use std::io as io_impl;\n    pub mod io {\n        pub use super::io_impl::{Error, ErrorKind};\n        mod deep {\n            use super::io_impl::Error;\n        }\n    }\n    fn f() -> self::io_impl::Error { todo!() }\n}\nfn main() {}\n";
        let out = qualify_crate_std_aliases(src, &["borsh".to_string()], &mut vec![]).unwrap();
        assert!(out.contains("        pub use std::io::{Error, ErrorKind};\n"), "{out}");
        assert!(out.contains("            use super::io_impl::Error;\n"), "{out}");
        assert!(out.contains("    fn f() -> std::io::Error { todo!() }\n"), "{out}");
        let src = "use std::io as io_impl;\npub mod io {\n    pub use super::io_impl::Error;\n}\nfn main() {}\n";
        let out = qualify_crate_std_aliases(src, &[], &mut vec![]).unwrap();
        assert!(out.contains("    pub use std::io::Error;\n"), "{out}");
        let src = "mod io_impl { pub struct Error; }\npub mod io {\n    pub use super::io_impl::Error;\n}\nfn main() {}\n";
        assert!(qualify_crate_std_aliases(src, &[], &mut vec![]).is_none());
    }

    /// A bare name a module's globs pass on from several levels down: libc's unix uses `time_t`, which
    /// `linux_like/linux/gnu/b64` defines, through `pub use self::linux_like::*;` and the globs below it
    #[test]
    fn bare_name_through_nested_globs() {
        let src = "mod mylibc {\n    pub mod unix {\n        pub mod linux {\n            pub mod b64 {\n                pub type time_t = i64;\n            }\n            pub use self::b64::*;\n        }\n        pub use self::linux::*;\n        pub struct timeval { pub tv_sec: time_t }\n    }\n    pub use unix::*;\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &["mylibc".to_string()]).unwrap();
        assert!(out.contains("tv_sec: mylibc__unix__linux__b64__time_t"), "{out}");
    }

    /// A named import of what a glob re-exports: libc's prelude has `pub(crate) use crate::{size_t, ..};` with
    /// size_t from the root's `pub use unix::*;`, and `use crate::prelude::*;` in unix/linux_like
    #[test]
    fn named_import_of_a_glob_reexport() {
        let src = "mod mylibc {\n    mod prelude {\n        pub(crate) use crate::{size_t};\n    }\n    pub mod unix {\n        pub type size_t = usize;\n        pub mod linux_like {\n            use crate::prelude::*;\n            pub struct iovec { pub iov_len: size_t }\n        }\n        pub use self::linux_like::*;\n    }\n    pub use unix::*;\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &["mylibc".to_string()]).unwrap();
        assert!(out.contains("iov_len: mylibc__unix__size_t"), "{out}");
    }

    /// A `use` path whose first module came by a glob: libc's new/mod.rs has `pub(crate) use linux_uapi::*;` and then
    /// `pub use linux::types::*;`, linux being linux_uapi's (`crate::__s64` in unix/linux_like)
    #[test]
    fn use_path_through_a_globbed_module() {
        let src = "mod mylibc {\n    mod new {\n        mod linux_uapi {\n            pub(crate) mod linux {\n                pub(crate) mod types {\n                    pub type __s64 = i64;\n                }\n            }\n        }\n        pub(crate) use linux_uapi::*;\n        pub use linux::types::*;\n    }\n    pub use new::*;\n    pub struct statx_timestamp { pub tv_sec: crate::__s64 }\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &["mylibc".to_string()]).unwrap();
        assert!(out.contains("tv_sec: mylibc__new__linux_uapi__linux__types____s64"), "{out}");
    }

    /// A glob of a path through modules that globs bring in, written before those globs: libc's can/bcm.rs has
    /// `pub use crate::linux::can::*;`, linux coming by the root's `pub use new::*;` and new's
    /// `pub(crate) use linux_uapi::*;`
    #[test]
    fn glob_path_through_later_globs() {
        let src = "mod mylibc {\n    pub mod bcm {\n        pub use crate::linux::can::*;\n        pub struct frame { pub id: canid_t }\n    }\n    mod new {\n        mod linux_uapi {\n            pub(crate) mod linux {\n                pub(crate) mod can {\n                    pub type canid_t = u32;\n                }\n            }\n        }\n        pub(crate) use linux_uapi::*;\n    }\n    pub use new::*;\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &["mylibc".to_string()]).unwrap();
        assert!(out.contains("id: mylibc__new__linux_uapi__linux__can__canid_t"), "{out}");
    }

    /// Types and fns are apart: in libc's unix, `fn stat(path: *const c_char, buf: *mut stat)` beside the `struct stat`
    /// a glob brings in from linux_like. The `stat` of `*mut stat` is the struct, not the fn's renamed name
    #[test]
    fn a_type_position_does_not_take_a_fn_of_the_name() {
        let src = "mod mylibc {\n    pub mod unix {\n        pub mod linux {\n            pub struct stat { pub st_size: i64 }\n        }\n        pub use self::linux::*;\n        extern \"C\" {\n            pub fn stat(path: *const u8, buf: *mut stat) -> i32;\n        }\n        pub fn size(s: &stat) -> i64 { s.st_size }\n    }\n    pub use unix::*;\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &["mylibc".to_string()]).unwrap();
        assert!(out.contains("buf: *mut mylibc__unix__linux__stat"), "{out}");
        assert!(out.contains("s: &mylibc__unix__linux__stat"), "{out}");
        assert!(out.contains("pub fn mylibc__unix__stat("), "{out}");
    }

    /// A parameter named as its type, `fn mktime(tm: *mut tm)` (libc's unix, the struct tm from linux_like by a glob):
    /// the type is renamed, the parameter's name is not
    #[test]
    fn parameter_named_as_its_type() {
        let src = "mod mylibc {\n    pub mod unix {\n        pub mod linux_like {\n            pub struct tm { pub tm_sec: i32 }\n        }\n        pub use self::linux_like::*;\n        extern \"C\" {\n            pub fn mktime(tm: *mut tm) -> i64;\n            pub fn gmtime(t: *const i64) -> *mut tm;\n        }\n    }\n    pub use unix::*;\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &["mylibc".to_string()]).unwrap();
        assert!(out.contains("mktime(tm: *mut mylibc__unix__linux_like__tm)"), "{out}");
        assert!(out.contains("-> *mut mylibc__unix__linux_like__tm"), "{out}");
    }

    #[test]
    fn public_standard_crate_reexports_preserve_the_standard_root() {
        for export in ["pub extern crate core;", "pub use ::core;", "pub use core;"] {
            let source = format!("mod facade {{ {export} }}\nfn f() {{ let _ = facade::core::marker::PhantomData; }}");
            let configured = crate::cfg::strip(&source, &crate::cfg::CfgSet::default());
            let source = configured.as_deref().unwrap_or(&source);
            let flattened = flatten_modules(source).unwrap_or_else(|| source.to_string());
            assert!(flattened.contains("let _ = core::marker::PhantomData;"), "{flattened}");
        }
    }

    #[test]
    fn nested_type_argument_in_function_parameter_uses_the_import() {
        let source = r#"
mod types {
    pub type Response = u32;
    pub struct Pair<A, B, C>(pub A, pub B, pub C);
}
mod caller {
    use crate::types::{Pair, Response};
    pub struct Route<E>(Pair<Pair<u8, Response, E>, u8, u8>);
    impl<E> Route<E> {
        fn new(inner: Pair<Pair<u8, Response, E>, u8, u8>) -> Self { Self(inner) }
    }
}
"#;
        let renamed = rename_module_collisions(source).unwrap();
        assert!(renamed.contains("fn new(inner: Pair<Pair<u8, types__Response, E>"), "{renamed}");
    }

    /// A path through a module imported by name: glibc's `bits` has `pub(crate) use super::sysdeps::bits::{types};`
    /// and signal.rs `pub use crate::new::glibc::bits::types::siginfo_t::*;` (libc's `crate::siginfo_t`)
    #[test]
    fn glob_path_through_a_module_imported_by_name() {
        let src = "mod mylibc {\n    pub mod glibc {\n        mod sysdeps {\n            pub(crate) mod bits {\n                pub(crate) mod types {\n                    pub(crate) mod siginfo_t {\n                        pub struct siginfo_t { pub si_signo: i32 }\n                    }\n                }\n            }\n        }\n        mod bits {\n            pub(crate) use super::sysdeps::bits::{types};\n        }\n        pub(crate) mod signal {\n            pub use crate::glibc::bits::types::siginfo_t::*;\n        }\n        pub use signal::*;\n    }\n    pub use glibc::*;\n    pub fn signo(i: *const crate::siginfo_t) -> i32 { 0 }\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &["mylibc".to_string()]).unwrap();
        assert!(out.contains("i: *const mylibc__glibc__sysdeps__bits__types__siginfo_t__siginfo_t"), "{out}");
    }

    /// A path in a type's place does not take a fn of the name either: `fn sysinfo(info: *mut crate::sysinfo)` in
    /// libc's linux_l4re_shared, the struct sysinfo coming by another glob
    #[test]
    fn a_type_path_does_not_take_a_fn_of_the_name() {
        let src = "mod mylibc {\n    pub mod unix {\n        pub mod shared {\n            extern \"C\" {\n                pub fn sysinfo(info: *mut crate::sysinfo) -> i32;\n            }\n        }\n        pub mod gnu {\n            pub struct sysinfo { pub uptime: i64 }\n        }\n        pub use self::shared::*;\n        pub use self::gnu::*;\n    }\n    pub use unix::*;\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &["mylibc".to_string()]).unwrap();
        assert!(out.contains("info: *mut mylibc__unix__gnu__sysinfo"), "{out}");
    }

    #[test]
    fn an_absolute_type_annotation_preserves_shadowing_bindings() {
        let src = "
            mod dep {
                pub struct value { pub bits: u32 }
                impl value {
                    pub fn read(value: ::std::os::raw::c_uint) -> u32 {
                        let value: ::core::primitive::u32 = { value };
                        value
                    }
                }
            }";
        let out = flatten_modules_in(src, &["dep".into()]).unwrap();
        assert!(out.contains("impl dep__value"), "{out}");
        assert!(out.contains("fn read(value: ::std::os::raw::c_uint)"), "{out}");
        assert!(out.contains("let value: ::core::primitive::u32 = { value };"), "{out}");
    }

    /// A name a pattern binds, in an `if let`, a `let .. else` or a match arm, is the local beside an import of std's
    /// of that name, as a plain `let`'s: env_logger's `if let Some(fmt) = built.custom_format { fmt }` in a module
    /// with `use std::fmt;` (which is std::fmt's in a type's place, `fmt::Result`)
    #[test]
    fn a_pattern_binding_keeps_the_name_of_a_std_import() {
        let src = "
            mod m {
                use std::fmt;
                pub type F = Box<u8>;
                pub fn a(o: Option<F>) -> F { if let Some(fmt) = o { fmt } else { Box::new(1) } }
                pub fn b(o: Option<F>) -> F { let Some(fmt) = o else { return Box::new(2) }; fmt }
                pub fn c(o: Option<(F, u8)>) -> F { match o { Some((fmt, 0)) => fmt, Some((fmt, n)) if n > 1 => { fmt } _ => Box::new(3) } }
                pub fn e() -> fmt::Result { Ok(()) }
            }";
        let out = flatten_modules_in(src, &["m".into()]).unwrap();
        assert!(out.contains("if let Some(fmt) = o { fmt }"), "{out}");
        assert!(out.contains("let Some(fmt) = o else { return Box::new(2) }; fmt }"), "{out}");
        assert!(out.contains("Some((fmt, 0)) => fmt, Some((fmt, n)) if n > 1 => { fmt }"), "{out}");
        assert!(out.contains("-> std::fmt::Result"), "{out}");
    }

    /// From outside the crate, a tuple struct's field and a struct literal's name are types' places too: nix's
    /// `struct SysInfo(libc::sysinfo);` takes the struct that globs bring from deeper down than unix's `fn sysinfo`
    /// (#254), while a call, and a name in an `if` head before its block, are values
    #[test]
    fn a_tuple_field_and_a_struct_literal_take_the_type() {
        let src = "mod mylibc {\n    mod unix {\n        mod gnu {\n            pub struct sysinfo { pub uptime: i64 }\n            pub struct up;\n        }\n        pub use self::gnu::*;\n        pub fn sysinfo(info: *mut sysinfo) -> i32 { 0 }\n        pub const up: i64 = 1;\n    }\n    pub use self::unix::*;\n}\npub struct SysInfo(pub mylibc::sysinfo);\npub enum E<T> { V(T, mylibc::sysinfo) }\nfn one() -> i64 { 1 }\nfn main() {\n    let mut s = mylibc::sysinfo { uptime: 0 };\n    let _ = mylibc::sysinfo(&mut s);\n    if 1 == mylibc::up { }\n    if { 1i64 } == mylibc::up { }\n    if unsafe { one() } == mylibc::up { }\n}\n";
        let out = rename_module_collisions_in(src, &["mylibc".to_string()]).unwrap();
        assert!(out.contains("pub struct SysInfo(pub mylibc__unix__gnu__sysinfo);"), "{out}");
        assert!(out.contains("V(T, mylibc__unix__gnu__sysinfo)"), "{out}");
        assert!(out.contains("let mut s = mylibc__unix__gnu__sysinfo { uptime: 0 };"), "{out}");
        assert!(out.contains("let _ = mylibc__unix__sysinfo(&mut s);"), "{out}");
        assert!(out.contains("if 1 == mylibc__unix__up { }"), "{out}");
        // (a block expression in the head, which a `}` ends and an operator goes on after, is no statement's end)
        assert!(out.contains("if { 1i64 } == mylibc__unix__up { }"), "{out}");
        assert!(out.contains("if unsafe { one() } == mylibc__unix__up { }"), "{out}");
    }

    /// A fn's generic parameter after `->` stays the parameter beside an import of its name (`use std::cell::Cell as C;`
    /// and `fn id<C>(x: C) -> C`), while a value parameter there does not hide a type (`fn mktime(tm: *mut tm)`)
    #[test]
    fn generic_parameter_after_arrow_stays_the_parameter() {
        let src = "use std::cell::Cell as C;\nfn id<C>(x: C) -> C {\n    x\n}\nfn main() {\n    let c = C::new(1);\n    let _ = id(c);\n}\n";
        let out = rename_module_collisions_in(src, &[]).unwrap();
        assert!(out.contains("fn id<C>(x: C) -> C {"), "{out}");
    }

    /// A fn called after `&` is a value, not a type's place: `&pcg32(&mut state)` (rand_core's `seed_from_u64`, the
    /// private fn renamed with its module) calls the fn
    #[test]
    fn a_call_after_a_borrow_is_the_fn() {
        let src = "mod mylib {\n    pub mod seedable {\n        pub fn seed(state: &mut u64) -> u8 {\n            let b = &pcg32(state);\n            b[0]\n        }\n        fn pcg32(state: &mut u64) -> [u8; 4] {\n            *state += 1;\n            [*state as u8; 4]\n        }\n    }\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &["mylib".to_string()]).unwrap();
        assert!(out.contains("let b = &mylib__seedable__pcg32(state);"), "{out}");
    }

    /// A fn named like a primitive type is a value (#254): getrandom's `pub fn u32() -> Result<u32, Error>` and
    /// fastrand's `u8` (by the root's glob) leave the type, a number's suffix and a path through the type as they are;
    /// a call and a call's argument by itself are the fn
    #[test]
    fn a_fn_named_like_a_primitive_leaves_the_type() {
        let src = "mod mylib {\n    pub mod global_rng {\n        pub fn u8(n: u8) -> u8 { n }\n    }\n    pub use global_rng::*;\n    pub struct Error;\n    pub fn u32() -> Result<u32, Error> {\n        let b: [u8; 2] = [0u8, 0x1fu8];\n        Ok(u32::MAX - u8(b[1]) as u32)\n    }\n    pub fn bytes(v: &[u8]) -> Vec<u8> { v.iter().copied().map(u8).collect() }\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &["mylib".to_string()]).unwrap();
        assert!(out.contains("pub fn mylib__global_rng__u8(n: u8) -> u8 { n }"), "{out}");
        assert!(out.contains("pub fn mylib__u32() -> Result<u32, mylib__Error> {"), "{out}");
        assert!(out.contains("let b: [u8; 2] = [0u8, 0x1fu8];"), "{out}");
        assert!(out.contains("Ok(u32::MAX - mylib__global_rng__u8(b[1]) as u32)"), "{out}");
        assert!(out.contains("pub fn mylib__bytes(v: &[u8]) -> Vec<u8> { v.iter().copied().map(mylib__global_rng__u8).collect() }"), "{out}");
    }

    /// `self` first in a `use` tree names the tree's prefix (#254): `use super::Sign::{self, Plus};` brings the enum
    /// (num-bigint), `use crate::util::{alphabet::{self}};` the module
    #[test]
    fn self_in_a_use_tree_is_its_prefix() {
        let mut items = vec![];
        let src = b"use super::Sign::{self, Minus as M, Plus}; use crate::util::{alphabet::{self as a, Unit}};";
        let toks = tokenize(src);
        let end = toks.len();
        use_walk(&toks, src, 1, end, vec![], &mut items);
        let names: Vec<(String, String)> = items
            .iter()
            .map(|(p, l)| (p.iter().map(|x| String::from_utf8_lossy(x).into_owned()).collect::<Vec<_>>().join("::"), String::from_utf8_lossy(l).into_owned()))
            .collect();
        let has = |p: &str, l: &str| names.iter().any(|n| n.0 == p && n.1 == l);
        assert!(has("super::Sign", "Sign") && has("super::Sign::Minus", "M") && has("super::Sign::Plus", "Plus"), "{names:?}");
        let src = "mod mylib {\n    pub mod util {\n        pub mod alphabet {\n            pub struct Unit(pub u8);\n        }\n    }\n    pub mod dense {\n        use crate::util::{alphabet::{self, Unit}};\n        pub fn f(u: Unit) -> alphabet::Unit { u }\n    }\n}\nfn main() {}\n";
        let out = flatten_modules_in(src, &["mylib".to_string()]).unwrap();
        assert!(out.contains("fn mylib__dense__f(u: mylib__util__alphabet__Unit) -> mylib__util__alphabet__Unit"), "{out}");
    }

    /// A path in a `use` tree's braces goes on from the tree's prefix, though a `use` of the module imports its last
    /// name (#254, regex-syntax's hir: `use crate::unicode;` and `pub use crate::{hir::x, unicode::CaseFoldError};`)
    #[test]
    fn a_module_alias_is_not_expanded_in_a_use_tree() {
        let src = "mod unicode {\n    pub struct CaseFoldError;\n}\nmod hir {\n    use crate::unicode;\n    pub use crate::{hir::v::f, unicode::CaseFoldError};\n    mod v { pub fn f() {} }\n    fn g() -> unicode::CaseFoldError { unicode::CaseFoldError }\n}\nfn main() {}\n";
        let out = expand_module_aliases(src).unwrap();
        assert!(out.contains("pub use crate::{hir::v::f, unicode::CaseFoldError};"), "{out}");
        assert!(out.contains("fn g() -> crate::unicode::CaseFoldError { crate::unicode::CaseFoldError }"), "{out}");
        // (a group right after `use` names from the scope, as the `use` does: the alias is followed in it)
        let src = "mod p {\n    pub mod q { pub fn f() {} }\n}\nmod m {\n    use crate::p as a;\n    use {a::q as b, a::{q as c}};\n    fn g() { b::f() }\n}\nfn main() {}\n";
        let out = expand_module_aliases(src).unwrap();
        assert!(out.contains("use {crate::p::q as b, crate::p::{q as c}};"), "{out}");
    }

    /// A 2015 `use Sign;` in a library's module reads from the library's root, where a glob of a module brings what
    /// the module writes `pub use` (fraction: `pub use fraction::*;` of `mod fraction { pub use self::sign::Sign; }`,
    /// and `use Sign;` in its generic.rs). Not a name the root lacks, which is left as written
    #[test]
    fn a_bare_import_reads_from_the_librarys_root_through_its_globs() {
        let src = "mod mylib {\n    pub use frac::*;\n    pub mod frac {\n        pub use self::sign::Sign;\n        pub mod sign {\n            pub enum Sign { Plus }\n        }\n    }\n    pub mod generic {\n        use Sign;\n        pub fn f(s: Sign) -> Sign { s }\n    }\n}\nfn main() {}\n";
        let out = flatten_modules_in(src, &["mylib".to_string()]).unwrap();
        assert!(out.contains("fn mylib__generic__f(s: mylib__frac__sign__Sign) -> mylib__frac__sign__Sign"), "{out}");
        let missing = src.replace("use Sign;", "use Other;");
        let out = flatten_modules_in(&missing, &["mylib".to_string()]).unwrap();
        assert!(out.contains("use Other;"), "{out}");
    }

    #[test]
    fn an_import_named_like_its_crate_needs_a_nested_module() {
        let src = "mod quote { pub trait ToTokens {} } mod unrelated { pub mod quote {} }\
                   mod synstructure { use quote::ToTokens; pub use quote::quote; }";
        assert!(expand_module_aliases(src).is_none());

        let src = "mod dep { mod inner { pub mod dep { pub struct Item; } } pub use inner::dep; }\
                   mod user { use dep::dep; fn item() -> dep::Item { dep::Item } }";
        let out = flatten_modules_in(src, &["dep".into(), "user".into()]).unwrap();
        assert!(out.contains("fn user__item() -> dep__inner__dep__Item { dep__inner__dep__Item }"), "{out}");
    }

    #[test]
    fn a_dependency_cannot_resolve_a_consumers_root_module() {
        let src = "mod fmt { pub struct Result; }\n\
                   pub mod dep { mod inner { use core::fmt; pub fn f() -> fmt::Result { loop {} } } }\n\
                   pub mod other { pub struct Item; }\n\
                   pub mod user { pub fn take(_: other::Item) {} }";
        let names = ["dep", "other", "user"].map(String::from);
        let got = super::flatten_modules_in(src, &names).unwrap();
        assert!(got.contains("dep__inner__f() -> core::fmt::Result"), "{got}");
        assert!(got.contains("user__take(_: other__Item)"), "{got}");
    }

    #[test]
    fn a_standard_macro_import_does_not_shadow_an_external_module() {
        let src = "mod thread_local { pub struct ThreadLocal; }
                   mod user { use thread_local::ThreadLocal; use std::thread_local;
                              pub fn read(_: ThreadLocal) {} }";
        let out = flatten_modules_in(src, &["thread_local".into(), "user".into()]).unwrap();
        assert!(out.contains("pub fn user__read(_: thread_local__ThreadLocal)"), "{out}");
    }

    #[test]
    fn an_exported_macro_does_not_import_a_same_named_private_module() {
        for visibility in ["", "pub(crate) "] {
            let src = format!(
                "mod dep {{
                    {visibility}mod dep {{ pub struct Hidden; }}
                    pub mod api {{ pub struct Value; }}
                    #[macro_export] macro_rules! dep {{ () => {{}} }}
                }}
                mod user {{
                    use dep::{{dep}};
                    pub fn item(value: dep::api::Value) {{ dep!(); }}
                }}"
            );
            let out = flatten_modules_in(&src, &["dep".into(), "user".into()]).unwrap();
            assert!(out.contains("fn user__item(value: dep__api__Value)"), "{out}");
        }
    }

    #[test]
    fn a_module_reexport_named_like_its_crate_can_be_imported_under_an_alias() {
        let src = "pub mod other { pub struct Item; } mod dep { pub use other as dep; }\
                   mod user { use dep::dep as d; pub fn item() -> d::Item { d::Item } }";
        let out = flatten_modules_in(src, &["other".into(), "dep".into(), "user".into()]).unwrap();
        assert!(out.contains("fn user__item() -> other__Item { other__Item }"), "{out}");

        let src = "mod dep { mod inner { pub mod dep { pub struct Item; } } pub use self::inner::*; }\
                   mod user { use dep::dep as d; pub fn item() -> d::Item { d::Item } }";
        let out = flatten_modules_in(src, &["dep".into(), "user".into()]).unwrap();
        assert!(out.contains("fn user__item() -> dep__inner__dep__Item { dep__inner__dep__Item }"), "{out}");
    }

    #[test]
    fn a_read_through_a_standard_pointer_module_reexport_keeps_its_identity() {
        let src = "
            mod dep {
                pub mod raw {
                    pub use core::{mem, ptr};
                    pub unsafe fn same_module(p: *const u8) -> u8 { unsafe { ptr::read(p) } }
                }
                pub mod custom { pub mod ptr { pub fn read() -> u8 { 2 } } }
            }
            fn read() -> u8 { 1 }
            unsafe fn imported(p: *const u8) -> u8 { unsafe { :: dep :: raw :: ptr :: read(p) } }
            fn local() -> u8 { read() + dep::custom::ptr::read() }
        ";
        let out = flatten_modules_in(src, &["dep".into()]).unwrap();
        assert_eq!(out.matches("core::ptr::read(p)").count(), 2, "{out}");
        assert!(out.contains("read() + dep__custom__ptr__read()"), "{out}");
    }

    #[test]
    fn a_globbed_module_precedes_an_external_crate() {
        let src = "
            pub mod codec { pub struct External; }
            pub mod app {
                pub mod formats { pub mod codec { pub struct Decoder; } }
                pub mod reader {
                    use crate::formats::*;
                    pub fn new() -> codec::Decoder { codec::Decoder }
                }
            }
        ";
        let out = flatten_modules_in(src, &["app".into(), "codec".into()]).unwrap();
        assert!(out.contains("new() -> app__formats__codec__Decoder { app__formats__codec__Decoder }"), "{out}");
    }

    #[test]
    fn a_glob_uses_the_deferred_module_alias_before_the_extern_crate() {
        for dep_body in [
            "pub use other as dep;",
            "mod exports { pub use other as dep; } pub use self::exports::*;",
        ] {
            let src = format!(
                "
                pub mod other {{ pub fn value() -> u8 {{ 1 }} }}
                mod dep {{ {dep_body} }}
                mod d {{ pub fn value() -> u8 {{ 2 }} }}
                mod user {{ use dep::dep as d; use d::*; pub fn run() -> u8 {{ value() }} }}
                "
            );
            let out = flatten_modules_in(&src, &["other".into(), "dep".into(), "d".into(), "user".into()]).unwrap();
            assert!(out.contains("fn user__run() -> u8 { other__value() }"), "{out}");
        }
    }

    #[test]
    fn a_child_imports_an_external_module_alias_from_its_parent() {
        let src = "
            mod dep { pub mod api { pub struct Value; } }
            mod consumer { mod provider {
                mod child {
                    use super::engine;
                    pub fn accept(_: engine::api::Value) {}
                }
                pub(crate) use dep as engine;
            }}";
        for crates in [vec!["dep".into()], vec!["dep".into(), "consumer".into()]] {
            let out = flatten_modules_in(src, &crates).unwrap();
            assert!(out.contains("(_: dep__api__Value)"), "{out}");
        }
    }

    /// An import from outside the program is not one of its modules, though its last name is one's (#254, bumpalo:
    /// `use core_alloc::alloc::{alloc, dealloc};` beside its own `mod alloc`, whose `alloc::AllocErr` stays its own)
    #[test]
    fn an_outside_import_is_not_a_module_alias() {
        let src = "mod alloc {\n    pub struct AllocErr;\n}\nuse std::alloc::{alloc, dealloc, Layout};\nuse core_alloc::alloc::alloc as a2;\npub use alloc::AllocErr;\nfn main() {}\n";
        assert_eq!(expand_module_aliases(src), None);
        // (a path from one of the program's modules is: `use p::q as b;` at the root)
        let src = "mod p {\n    pub mod q { pub struct S; }\n}\nuse p::q as b;\nfn f() -> b::S { b::S }\nfn main() {}\n";
        let out = expand_module_aliases(src).unwrap();
        assert!(out.contains("fn f() -> p::q::S { p::q::S }"), "{out}");
    }

    /// A std module imported inside the program's module of its name (#254 review of the above): `use std::error;` in
    /// `mod error` makes `error::Error` there std's trait, while the crate root's `error::Error` is the module's enum
    #[test]
    fn a_std_import_inside_the_module_of_its_name() {
        let src = "mod error {\n    use std::error;\n    pub enum Error { Bad }\n    impl error::Error for Error {}\n}\npub use error::Error;\nfn main() {}\n";
        let out = expand_module_aliases(src).unwrap();
        assert!(out.contains("impl std::error::Error for Error {}"), "{out}");
        assert!(out.contains("pub use error::Error;"), "{out}");
    }

    #[test]
    fn a_local_enum_shadows_a_module_trait_import() {
        let src = r#"
mod dep {
    pub mod traits { pub trait Cast {} }
    pub mod other { pub enum Cast { Variant } }
    pub mod values { pub fn Cast() {} }
    pub mod value_user {
        use crate::values::Cast;
        pub fn run() { enum Cast {} let call = Cast; call(); Cast(); }
    }
    pub mod user {
        use crate::traits::Cast;
        pub fn run() {
            enum Cast {}
            impl crate::traits::Cast for Cast {}
            fn take<T: crate::traits::Cast>() {}
            take::<Cast>();
            {
                use crate::other::Cast;
                let _ = Cast::Variant;
            }
        }
    }
}
"#;
        let out = flatten_modules_in(src, &["dep".to_string()]).unwrap();
        assert!(out.contains("enum Cast {}"), "{out}");
        assert!(out.contains("impl dep__traits__Cast for Cast {}"), "{out}");
        assert!(out.contains("take::<Cast>();"), "{out}");
        assert!(out.contains("let call = dep__values__Cast;"), "{out}");
        assert!(out.contains("dep__values__Cast();"), "{out}");
        assert!(out.contains("dep__other__Cast::Variant"), "{out}");
    }

    /// A `self` entry brings the type namespace only (#254 review): `use crate::a::m::{self};` is the module m, not a's
    /// fn m beside it, so `m()` is the one a glob brings
    #[test]
    fn a_self_import_brings_no_value() {
        let src = "mod d {\n    pub mod a {\n        pub mod m { pub fn inner() -> u8 { 3 } }\n        pub fn m() -> u8 { 1 }\n    }\n    pub mod b {\n        pub fn m() -> u8 { 2 }\n    }\n    pub mod user {\n        use crate::a::m::{self};\n        use crate::b::*;\n        pub fn run() -> u8 { m() * 10 + m::inner() }\n    }\n}\nfn main() {}\n";
        let out = flatten_modules_in(src, &["d".to_string()]).unwrap();
        assert!(out.contains("{ d__b__m() * 10 + d__a__m__inner() }"), "{out}");
    }

    /// A value's place of a name std's prelude gives as a value is the prelude's, not a type an import brings of that
    /// name: nom's `use crate::internal::Err` (an enum) beside `Err(Needed::Unknown)`, which is `Result::Err`. The
    /// enum's paths, `Err::Error(1)` and `Result<u8, Err<u8>>`, take the import
    #[test]
    fn a_prelude_value_is_not_an_imported_type() {
        let src = "mod d {\n    pub mod internal {\n        pub enum Needed { Unknown }\n        pub enum Err<E> { Error(E) }\n    }\n    pub mod traits {\n        use crate::internal::{Err, Needed};\n        pub fn f() -> Result<u8, Needed> { Err(Needed::Unknown) }\n        pub fn g() -> Result<u8, Err<u8>> { Err(Err::Error(1)) }\n    }\n}\nfn main() {}\n";
        let out = flatten_modules_in(src, &["d".to_string()]).unwrap();
        assert!(out.contains("{ Err(d__internal__Needed::Unknown) }"), "{out}");
        assert!(out.contains("-> Result<u8, d__internal__Err<u8>> { Err(d__internal__Err::Error(1)) }"), "{out}");
    }

    /// A fn named like a primitive is a value in an expression's place (#254 review): `let f = u32;` takes the fn, the
    /// annotation and a binding among generics the type
    #[test]
    fn a_fn_named_like_a_primitive_as_a_value() {
        let src = "mod d {\n    pub fn u32() -> usize { 1 }\n    pub fn run() -> usize {\n        let f = u32;\n        let g: fn() -> usize = u32;\n        let x: u32 = 4;\n        let i: Option<Box<dyn Iterator<Item = u32>>> = None;\n        f() + g() + x as usize + i.map_or(0, |_| 1)\n    }\n    pub fn cmp(f: fn() -> usize, n: u32) -> bool {\n        f == u32 as fn() -> usize && (u32 != f) && n == u32::MAX && n as u32 == 4\n    }\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &["d".to_string()]).unwrap();
        assert!(out.contains("let f = d__u32;"), "{out}");
        assert!(out.contains("let g: fn() -> usize = d__u32;"), "{out}");
        assert!(out.contains("let x: u32 = 4;"), "{out}");
        assert!(out.contains("Iterator<Item = u32>"), "{out}");
        // (a comparison's operands, `f == u32` / `u32 != f`; a path's head and a cast's type stay the type's)
        assert!(out.contains("f == d__u32 as fn() -> usize && (d__u32 != f) && n == u32::MAX && n as u32 == 4"), "{out}");
    }

    /// A fn named like a primitive is a value as a method's receiver: nom's `u8.map(|x| x as i8).parse(i)` of its
    /// `fn u8`; a cast's type before a range's `..` and a path through the type stay the type's
    #[test]
    fn a_fn_named_like_a_primitive_as_a_receiver() {
        let src = "mod d {\n    pub fn u8(x: u8) -> u8 { x }\n    pub fn run(n: usize) -> usize {\n        let r = 0..u8::MAX as usize;\n        let s = n as u8..u8::MAX;\n        u8.clone()(3) as usize + r.len() + s.len()\n    }\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &["d".to_string()]).unwrap();
        assert!(out.contains("d__u8.clone()(3) as usize"), "{out}");
        assert!(out.contains("let r = 0..u8::MAX as usize;"), "{out}");
        assert!(out.contains("let s = n as u8..u8::MAX;"), "{out}");
    }

    /// A block's import named like a primitive shadows it in a type's place too (#254 review):
    /// `use crate::Byte as u8;` makes the annotation `u8` the struct, as the call
    #[test]
    fn a_block_import_named_like_a_primitive_shadows_it() {
        let src = "mod d {\n    pub struct Byte(pub u8);\n    pub fn run() {\n        use crate::Byte as u8;\n        let _: u8 = u8(1);\n    }\n    pub fn other() -> u8 { 2u8 }\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &["d".to_string()]).unwrap();
        assert!(out.contains("let _: d__Byte = d__Byte(1);"), "{out}");
        assert!(out.contains("pub fn d__other() -> u8 { 2u8 }"), "{out}");
    }

    /// A tuple variant's fields are types, not a call's arguments, though its name is lowercase (#254 review):
    /// `enum E { lower(u8) }` beside `fn u8`, while `.map(u8)` passes the fn
    #[test]
    fn a_tuple_variant_of_a_primitive_is_no_call() {
        let src = "mod d {\n    pub fn u8(x: u8) -> u8 { x }\n    pub enum E { lower(u8), Upper(u8, char) }\n    pub fn f(v: Vec<u8>) -> Vec<u8> { v.into_iter().map(u8).collect() }\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &["d".to_string()]).unwrap();
        assert!(out.contains("pub enum d__E { lower(u8), Upper(u8, char) }"), "{out}");
        assert!(out.contains(".map(d__u8)"), "{out}");
    }

    /// A block's import is looked up in the place's namespaces (#254 review): `use crate::a::E::{self};` in a body
    /// brings the type E, so `E::V` is a's enum and the call `E()` the fn a glob brings
    #[test]
    fn a_block_self_import_is_no_value() {
        let src = "mod d {\n    pub mod a {\n        pub enum E { V }\n        pub fn E() -> u8 { 1 }\n    }\n    pub mod b {\n        pub fn E() -> u8 { 2 }\n    }\n    pub mod user {\n        use crate::b::*;\n        pub fn run() -> u8 {\n            use crate::a::E::{self};\n            let _v = E::V;\n            let f = E;\n            E() + f()\n        }\n    }\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &["d".to_string()]).unwrap();
        assert!(out.contains("let _v = d__a__E::V;\n            let f = d__b__E;\n            d__b__E() + f()\n"), "{out}");
    }

    /// A struct literal in a value's place names the type (rustc's tests/ui lint/use-redundant): a block's
    /// `use m1::S;` beside the globs `use m1::*; use m2::*;` makes `let s = S {};` m1's S, as `=> S {}` and
    /// `return S {}`; a comparison's operand before an `if`'s block is still a value
    #[test]
    fn a_struct_literal_takes_a_block_import_of_the_type() {
        let src = "mod d {\n    mod m1 { pub struct S {} pub const B: u8 = 1; }\n    mod m2 { pub struct S {} pub const B: u8 = 2; }\n    use m1::*;\n    use m2::*;\n    pub fn run(x: u8) -> u8 {\n        use m1::S;\n        use m1::B;\n        let _s = S {};\n        let _t = match x { 0 => S {}, _ => return 0 };\n        if x == B { 1 } else { 2 }\n    }\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &["d".to_string()]).unwrap();
        assert!(out.contains("let _s = d__m1__S {};"), "{out}");
        assert!(out.contains("0 => d__m1__S {}"), "{out}");
        assert!(out.contains("if x == d__m1__B { 1 }"), "{out}");
        // (a struct with fields, which only the type namespace has: CodeRabbit's case on #277)
        let src = "mod d {\n    pub mod a { pub struct E { pub x: u8 } }\n    pub fn run() { use crate::a::E; let e = E { x: 1 }; let _ = e.x; }\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &["d".to_string()]).unwrap();
        assert!(out.contains("let e = d__a__E { x: 1 };"), "{out}");
    }

    /// A type with type arguments at a path's head in a value's place, `let v = V::<u8>::new();`: a struct with fields
    /// is no value, and the block's import of it is found among types (rav1e's `ArrayVec::<_, N>::from_iter(..)`)
    #[test]
    fn a_path_head_with_type_arguments_takes_a_block_import_of_the_type() {
        let src = "mod d {\n    pub mod a { pub struct V<T> { pub x: Option<T> } impl<T> V<T> { pub fn new() -> Self { V { x: None } } } }\n    \
                   pub struct H<T> { v: T }\n    \
                   pub fn run() { use crate::a::V; let e = V::<u8>::new(); let h = H { v: V::<u8>::new() }; let _ = (e.x, h.v); }\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &["d".to_string()]).unwrap();
        assert!(out.contains("let e = d__a__V::<u8>::new();"), "{out}");
        assert!(out.contains("v: d__a__V::<u8>::new()"), "{out}");
    }

    /// A source that starts with `(` (`(u8)` beside a renamed `fn u8`): the walk back of a call's argument stops at the
    /// first token (#254 review)
    #[test]
    fn a_paren_at_the_start_is_no_call_of_a_variant() {
        let src = "(u8);\nmod d {\n    pub fn u8() -> u8 { 1 }\n}\nfn main() {}\n";
        let _ = rename_module_collisions_in(src, &["d".to_string()]);
    }

    #[test]
    fn precise_capture_bound_does_not_hide_later_module_items() {
        let src = r#"
mod d {
    struct Slot<T>(T);
    mod worker {
        use crate::Slot;
        fn read<T: Copy>(slot: &Slot<T>) -> impl Fn() -> T + use<'_, T> { move || slot.0 }
        fn next<T: Copy>(slot: &Slot<T>) -> impl Fn() -> T + use<'_, T> { read(slot) }
    }
}
"#;
        let out = rename_module_collisions_in(src, &["d".to_string()]).unwrap();
        assert!(out.contains("fn d__worker__next<T: Copy>(slot: &d__Slot<T>)"), "{out}");
        assert!(out.contains("{ d__worker__read(slot) }"), "{out}");
    }

    #[test]
    fn absolute_path_after_impl_parameters() {
        let src = r#"
mod dep { pub trait Convert {} }
mod app {
    mod dep { pub trait Convert {} }
    struct Wrapper<T>(T);
    impl<T: Fn() -> Option<u8>> ::dep::Convert for Wrapper<T> {}
    fn f() { let _ = <Wrapper<fn() -> Option<u8>> as ::dep::Convert>::VALUE; }
}
"#;
        let crates = ["dep".into(), "app".into(), "app:dep=dep".into()];
        let out = rename_module_collisions_in(src, &crates).unwrap();
        assert!(out.contains("impl<T: Fn() -> Option<u8>> dep__Convert for app__Wrapper<T>"), "{out}");
        assert!(out.contains("as dep__Convert>::VALUE"), "{out}");
    }

    /// A dependency under another name (`dig:common=cc`, a renamed one, mizchi/zust#249): every module of dig sees
    /// `common` as cc (a path, `::common::..`, a `use` of an item and of a module's item, a re-export a dependent's path
    /// goes through), after its own names (a module of the library's name); the root of the source too (`:c=cc`)
    #[test]
    fn renamed_dependency_is_the_crate_in_each_module() {
        let src = "pub mod cc {\n    pub fn make() -> u32 { 1 }\n    pub mod inner {\n        pub fn hi() {}\n    }\n}\npub mod dig {\n    pub use common;\n    pub mod cc {\n        pub fn make() -> u32 { 2 }\n    }\n    mod sub {\n        use common::inner::hi;\n        pub fn f() -> u32 {\n            hi();\n            common::make() + ::common::make() + crate::cc::make()\n        }\n    }\n}\nmod m {\n    pub fn g() -> u32 {\n        c::make() + dig::common::make()\n    }\n}\nfn main() {}\n";
        let crates: Vec<String> = ["cc", "dig", "dig:common=cc", ":c=cc"].iter().map(|s| s.to_string()).collect();
        let out = rename_module_collisions_in(src, &crates).unwrap();
        assert!(out.contains("            cc__inner__hi();\n            cc__make() + cc__make() + dig__cc__make()"), "{out}");
        assert!(out.contains("        cc__make() + cc__make()\n"), "{out}");
        // (without the entry, `common` is no module)
        let out = rename_module_collisions_in(src, &crates[..2]).unwrap();
        assert!(out.contains("common::make()"), "{out}");
        // (a bin's name for a crate over another crate of that name, which the bin does not depend on itself)
        let src = "pub mod cc {\n    pub fn make() -> u32 { 1 }\n}\npub mod other {\n    pub fn make() -> u32 { 2 }\n}\nfn main() {\n    let _ = other::make();\n}\n";
        let crates: Vec<String> = ["cc", "other", ":other=cc"].iter().map(|s| s.to_string()).collect();
        let out = rename_module_collisions_in(src, &crates).unwrap();
        assert!(out.contains("let _ = cc__make();"), "{out}");
    }

    #[test]
    fn lifted_impls_do_not_export_block_trait_imports() {
        let src = r#"struct Writer; struct A; struct B;
const _: () = { use std::fmt::Write as _; const N: u8 = 1; impl A { fn f() { Writer.write_fmt(format_args!("{}", N)).unwrap(); } } };
const _: () = { use std::io::Write as Io; const N: u8 = 2; impl B { fn f() { Writer.write_fmt(format_args!("{}", N)).unwrap(); } } };"#;
        let flat = flatten_modules(src).unwrap_or_else(|| src.to_string());
        let out = hoist_nested_items(&flat).unwrap_or(flat);
        assert!(out.contains("const _: () = { use std::fmt::Write as _;"), "{out}");
        assert!(out.contains("const _: () = { use std::io::Write as Io;"), "{out}");
    }

    #[test]
    fn lifted_impls_keep_locally_declared_traits_in_scope() {
        let src = r#"struct Writer; struct A; struct B;
const _: () = { trait Value { fn value(&self) -> u8; } impl Value for Writer { fn value(&self) -> u8 { 3 } } const N: u8 = 1; impl A { fn f() -> u8 { Writer.value() + N } } };
const _: () = { const N: u8 = 2; impl B { fn f() -> u8 { Writer.value() + N } } trait Value { fn value(&self) -> u8; } impl Value for Writer { fn value(&self) -> u8 { 6 } } };"#;
        let flat = flatten_modules(src).unwrap_or_else(|| src.to_string());
        let out = hoist_nested_items(&flat).unwrap_or(flat);
        assert!(out.contains("const _: () = { trait Value"), "{out}");
        assert!(out.contains("const _: () = { const N: u8 = 2; impl B"), "{out}");
    }

    #[test]
    fn lifted_impls_with_an_empty_local_trait() {
        // (pin-project-lite's `trait MustNotImplDrop {}` brings no method into scope: the block is hoisted, and
        //  the inherent `project` with it)
        let src = "struct Rd; const _: () = { struct Projection(u8); impl Rd { fn project(&self) -> Projection { Projection(1) } } trait MustNotImplDrop {} impl MustNotImplDrop for Rd {} };";
        let out = hoist_nested_items(src).unwrap_or_else(|| src.to_string());
        assert!(!out.contains("const _: () = { struct Projection"), "{out}");
        // (a trait with an item stays in its block, as before)
        let src = "struct Rd; const _: () = { struct Projection(u8); impl Rd { fn project(&self) -> Projection { Projection(1) } } trait Tr { fn f(&self) {} } impl Tr for Rd {} };";
        let out = hoist_nested_items(src).unwrap_or_else(|| src.to_string());
        assert!(out.contains("const _: () = { struct Projection"), "{out}");
    }

    #[test]
    fn lifted_impls_can_use_a_local_crate_alias() {
        let src = "struct Payload; const _: () = { use support as alias; struct Projection(alias::Value); impl Payload { fn project(&self) -> Projection { Projection(alias::Value) } } };";
        let out = hoisted_in(src, &["support"]);
        assert!(out.contains("\nimpl Payload { fn project(&self) -> Projection__h"), "{out}");
        assert!(out.contains("\nstruct Projection__h"), "{out}");
    }

    #[test]
    fn anon_const_items_with_observable_names_keep_their_scope() {
        let src = r##"struct A; struct B; struct C;
const _: () = { const N: usize = 7; impl A { fn get() -> String { let _ = N; format!(r#"{:0N$}"#, 7) } } };
const _: () = { #[unsafe(no_mangle)] static FLAG: u8 = 7; impl B { fn get() -> u8 { FLAG } } };
const _: () = { const NAME: &str = ""; impl C { fn get() -> &'static str { let _ = NAME; core::stringify!(NAME) } } };"##;
        let flat = flatten_modules(src).unwrap_or_else(|| src.to_string());
        let out = hoist_nested_items(&flat).unwrap_or(flat);
        assert!(out.contains("const _: () = { const N: usize = 7;"), "{out}");
        assert!(out.contains("const _: () = { #[unsafe(no_mangle)] static FLAG"), "{out}");
        assert!(out.contains("const _: () = { const NAME:"), "{out}");
    }

    #[test]
    fn anon_const_can_quote_an_unrelated_name() {
        let src = r#"trait PublicType { type Internal; } struct Flag(<Flag as PublicType>::Internal);
const _: () = { struct Inner(u32); impl PublicType for Flag { type Internal = Inner; } impl Flag { fn name() -> &'static str { core::stringify!(ONE) } } };"#;
        let out = hoist_nested_items(src).unwrap();
        assert!(out.contains("\nstruct Inner__h"), "{out}");
        assert!(out.contains("\nimpl PublicType for Flag { type Internal = Inner__h"), "{out}");
        assert!(out.contains("core::stringify!(ONE)"), "{out}");
    }

    /// A local const named as a member of a type keeps the member's path, also after the crate's items took the
    /// crate's name (zmij's `const EXTRA_SHIFT: usize = ExpShiftTable::EXTRA_SHIFT;` beside another fn's
    /// `EXTRA_SHIFT`): `zmij__Table` is a type's name, though its first letter is the crate's
    #[test]
    fn a_renamed_local_const_keeps_a_crate_types_member_path() {
        let src = "struct dep__Table; impl dep__Table { const SHIFT: usize = 6; }\nfn dep__a(x: u64) -> u64 { const SHIFT: usize = dep__Table::SHIFT; x >> SHIFT }\nfn dep__b(x: u64) -> u64 { const SHIFT: usize = 34; x >> (SHIFT - dep__Table::SHIFT) }\n";
        let out = hoist_nested_items(src).unwrap();
        assert!(out.contains("const SHIFT__h0: usize = dep__Table::SHIFT;"), "{out}");
        assert!(out.contains("x >> (SHIFT__h1 - dep__Table::SHIFT)"), "{out}");
        assert!(!out.contains("dep__Table::SHIFT__h"), "{out}");
    }

    #[test]
    fn hoisting_preserves_standard_paths_that_match_block_items() {
        let src = "fn a() { fn catch_unwind() { ::std :: panic /* keep */ :: catch_unwind(); } catch_unwind(); }\nfn b() { fn catch_unwind() {} catch_unwind(); }";
        let out = hoist_nested_items(src).unwrap();
        assert!(out.contains("::std :: panic /* keep */ :: catch_unwind();"), "{out}");
        assert!(out.contains("fn catch_unwind__h0()") && out.contains("catch_unwind__h0();"), "{out}");
    }

    #[test]
    fn hoisting_preserves_qualified_associated_constants() {
        let src = "fn f() { const BITS: u32 = 3; (<u32>::BITS, <T as Width>::BITS, BITS) }\nfn g() { const BITS: u32 = 4; BITS }";
        let out = hoist_nested_items(src).unwrap();
        assert!(out.contains("(<u32>::BITS, <T as Width>::BITS, BITS__h0)"), "{out}");
    }

    #[test]
    fn foreign_declarations_bind_in_the_enclosing_block() {
        let src = r#"
mod dependency {
    mod runtime {
        pub fn allocate() {}
        pub fn link() {
            unsafe extern "C" { fn allocate(); }
            #[used]
            static ALLOCATE: unsafe extern "C" fn() = allocate;
        }
    }
}
"#;
        let flat = flatten_modules_in(src, &["dependency".to_owned()]).unwrap();
        let out = hoist_nested_items(&flat).unwrap();
        assert!(out.contains("fn dependency__runtime__allocate()"), "{out}");
        assert!(out.contains("extern \"C\" { fn allocate(); }"), "{out}");
        assert!(out.contains("fn() = allocate;"), "{out}");
    }

    /// The names the hoisting gave `name` in a text, in the order of their first use
    fn hoisted_names_of(out: &str, name: &str) -> Vec<String> {
        let pre = format!("{name}__h");
        let mut names: Vec<String> = vec![];
        let mut rest = out;
        while let Some(i) = rest.find(&pre) {
            let before_ident = rest[..i].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_');
            let n: String = rest[i..].chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            rest = &rest[i + n.len()..];
            if !before_ident && !names.contains(&n) {
                names.push(n);
            }
        }
        names
    }

    fn hoisted_in(src: &str, crates: &[&str]) -> String {
        let crates: Vec<String> = crates.iter().map(|c| c.to_string()).collect();
        // (as prep does: the moved items after the text, and again for what is written in them)
        let (mut body, mut moved) = hoist_nested_items_parts_in(src, &crates, None, None).unwrap();
        loop {
            for m in std::mem::take(&mut moved) {
                body.push('\n');
                body.push_str(&m.1);
            }
            match hoist_nested_items_parts_in(&body, &crates, None, None) {
                Some((b, m)) => {
                    body = b;
                    if m.is_empty() {
                        break;
                    }
                    moved = m;
                }
                None => break,
            }
        }
        body
    }

    /// An item of a crate's item has one name in the crate's own text and in a dependent's, where other crates'
    /// items of its name stand before it (#847); two crates' items of one name and place differ by the crate
    #[test]
    fn a_crates_nested_items_are_named_from_their_place() {
        let dep = "fn dep__g<T>(x: T) -> u32 { fn imp() -> u32 { 1 } struct Local; imp() }\n";
        let own = hoisted_in(dep, &["dep"]);
        let other = "fn app__main() { fn imp() -> u32 { 2 } struct Local; imp(); }\nfn oth__g<T>(x: T) -> u32 { fn imp() -> u32 { 3 } imp() }\n";
        let all = hoisted_in(&format!("{other}{dep}"), &["app", "oth", "dep"]);
        let (own_names, all_names) = (hoisted_names_of(&own, "imp"), hoisted_names_of(&all, "imp"));
        assert_eq!(own_names.len(), 1, "{own}");
        assert_eq!(all_names.len(), 3, "{all}");
        assert!(all_names.contains(&own_names[0]), "{own}\n{all}");
        assert!(all.contains(&format!("fn {}() -> u32 {{ 1 }}", own_names[0])), "{all}");
        assert_eq!(hoisted_names_of(&own, "Local"), hoisted_names_of(&all, "Local")[1..], "{own}\n{all}");
        // (a text of no crate: numbered by position, as before)
        let plain = hoist_nested_items("fn a() -> u32 { fn imp() -> u32 { 1 } imp() }\nfn b() -> u32 { fn imp() -> u32 { 2 } imp() }\n").unwrap();
        assert_eq!(hoisted_names_of(&plain, "imp"), ["imp__h0", "imp__h1"], "{plain}");
    }

    #[test]
    fn array_static_hoists_keep_the_owner_before_parenthesized_blocks() {
        let dep = "static dep__TABLE: [bool; 2] = ({ const fn table() -> [bool; 2] { [true; 2] } table() });\n";
        let own = hoisted_in(dep, &["dep"]);
        let all = hoisted_in(&format!("fn app__f() {{ fn helper() {{}} helper() }}\n{dep}"), &["app", "dep"]);
        let names = hoisted_names_of(&own, "table");
        assert_eq!(names.len(), 1, "{own}");
        assert_eq!(names, hoisted_names_of(&all, "table"), "{all}");
    }

    /// Two blocks of one fn, a method of an impl and of a trait, and a fn in a nested fn of its name: a name each, the
    /// same whatever stands before the crate
    #[test]
    fn a_crates_nested_items_differ_by_block_and_owner() {
        let dep = "struct dep__S; trait dep__Tr { fn d<T>(&self) -> u32 { fn imp() -> u32 { 1 } imp() } }\n\
impl dep__S { fn m<T>(&self) -> u32 { let a = { fn imp() -> u32 { 2 } imp() }; let b = { fn imp() -> u32 { 3 } imp() }; a + b } }\n\
impl dep__Tr for dep__S { fn d<T>(&self) -> u32 { fn imp() -> u32 { 4 } imp() } }\n\
fn dep__two<T>() -> u32 { fn imp<U>() -> u32 { fn imp() -> u32 { 5 } imp() } imp::<T>() }\n";
        let own = hoisted_in(dep, &["dep"]);
        let all = hoisted_in(&format!("fn app__f() {{ fn imp() {{}} {{ fn imp() {{}} }} imp() }}\n{dep}"), &["app", "dep"]);
        let own_names = hoisted_names_of(&own, "imp");
        assert_eq!(own_names.len(), 6, "{own}");
        let all_names = hoisted_names_of(&all, "imp");
        assert_eq!(all_names.len(), 8, "{all}");
        for n in &own_names {
            assert!(all_names.contains(n), "{n}\n{own}\n{all}");
            // (no part of a name is a position's number)
            assert!(n.split("__h").skip(1).all(|d| d.len() == STABLE_HOIST_DIGITS), "{n}");
        }
        for v in 1..=5 {
            assert_eq!(own_names.iter().filter(|n| own.contains(&format!("fn {n}() -> u32 {{ {v} }}"))).count(), 1, "{v}\n{own}");
        }
    }

    #[test]
    fn nested_crate_items_keep_their_names_without_outer_docs() {
        let documented = "struct dep__S; #[doc = \"API\"] impl dep__S { #[doc = \"entry\"] fn run<T>(arg: T) { fn helper() {} helper(); } }";
        let interface = "struct dep__S; impl dep__S { fn run<T>(arg: T) { fn helper() {} helper(); } }";
        let own = hoisted_in(documented, &["dep"]);
        let dep = hoisted_in(interface, &["app", "dep"]);
        let names = hoisted_names_of(&own, "helper");
        assert_eq!(names.len(), 1, "{own}");
        assert_eq!(names, hoisted_names_of(&dep, "helper"), "{own}\n{dep}");
    }

    #[test]
    fn hoisted_names_leave_existing_identifiers_in_scope() {
        let src = "const N__h0: u8 = 10; const N__h0_: u8 = 5; struct A; const _: () = { const N: u8 = 7; impl A { fn get() -> u8 { N + N__h0 + N__h0_ } } };";
        let out = hoist_nested_items(src).unwrap();
        assert!(out.contains("N__h0__ + N__h0 + N__h0_"), "{out}");
    }

    #[test]
    fn scoped_extern_crates_stay_with_their_impls() {
        for body in ["me::X", "me::X + N"] {
            let src = format!("const X: u8 = 1; struct A; const _: () = {{ extern crate self as me; const N: u8 = 7; impl A {{ fn get() -> u8 {{ {body} }} }} }};");
            let flat = flatten_modules(&src).unwrap_or(src);
            let out = hoist_nested_items(&flat).unwrap_or(flat);
            assert!(out.contains("extern crate self as me; const N: u8 = 7; impl A"), "{out}");
        }
    }

    #[test]
    fn where_subject_after_shift_is_not_a_binding_key() {
        let source = b"fn shift(n: u8) -> u8 { n << 1 } fn use_it<T>() where T: Copy, Alias<T>: Tr<Item: Clone> {}";
        let tokens = tokenize(source);
        let table = angle_scopes(&tokens, source);
        for (k, &(_, start, end)) in tokens.iter().enumerate() {
            let name = &source[start..end];
            if name == b"Alias" || name == b"Item" {
                assert_eq!(assoc_binding_key(&tokens, source, k), name == b"Item");
                assert_eq!(table[k], name == b"Item");
            }
        }
    }

    #[test]
    fn lifted_type_names_preserve_associated_binding_keys() {
        let src = "struct A; const _: () = { type Item = u8; impl A { fn get() -> impl Iterator<Item = Item> { [7u8].into_iter() } } };";
        let out = hoist_nested_items(src).unwrap();
        let name = out.split("type ").nth(1).unwrap().split_whitespace().next().unwrap();
        assert_ne!(name, "Item");
        assert!(out.contains(&format!("Iterator<Item = {name}>")), "{out}");
        let bounds = "Tr<X, Item<'a> = Item, Other<Item = Y>, Item: Copy>";
        let toks = tokenize(bounds.as_bytes());
        let keys: Vec<_> = toks.iter().enumerate().filter(|(k,t)| t.0 == 0 && assoc_binding_key(&toks, bounds.as_bytes(), *k)).map(|(_,t)| &bounds[t.1..t.2]).collect();
        assert_eq!(keys, ["Item", "Item", "Item"]);
    }

    #[test]
    fn lifting_items_leaves_labels_and_lifetimes_alone() {
        let src = "struct A; const _: () = { const N: u8 = 3; fn done() {} impl A { fn get<'done>(x: &'done u8) -> &'done u8 { 'done: loop { break 'done; } let _ = N; x } } };";
        let out = hoist_nested_items(src).unwrap();
        assert!(out.contains("fn get<'done>(x: &'done u8) -> &'done u8"), "{out}");
        assert!(out.contains("'done: loop { break 'done; }"), "{out}");
        assert!(!out.contains("'done__"), "{out}");
    }

    #[test]
    fn lifted_foreign_statics_keep_their_link_symbols() {
        let src = r#"struct A; struct B;
const _: () = { const N: u8 = 1; unsafe extern "C" { static X: u8; } impl A { fn get() -> u8 { unsafe { X + N } } } };
const _: () = { const N: u8 = 2; unsafe extern "C" { #[link_name = "elsewhere"] pub(crate) static mut X: u8; } impl B { fn get() -> u8 { unsafe { X + N } } } };"#;
        let out = hoist_nested_items(src).unwrap();
        assert_eq!(out.matches("#[link_name = \"X\"]").count(), 1, "{out}");
        assert_eq!(out.matches("#[link_name = \"elsewhere\"]").count(), 1, "{out}");
        let names: Vec<_> = out.match_indices("static ").map(|(i, _)| out[i + 7..].trim_start_matches("mut ").split(':').next().unwrap()).collect();
        assert_eq!(names.len(), 2, "{out}");
        assert_ne!(names[0], names[1], "{out}");
        for name in names { assert!(out.contains(&format!("unsafe {{ {name} + ")), "{out}"); }
    }

    /// A field's shorthand named like a renamed item (convert_case's `Custom { len, .. } => len` beside its module's
    /// `fn len`, which a crate's prefix renames): the field keeps its name and the binding is renamed as its uses are.
    /// A block of that one name, after a condition or a fn's return type, stays a block; a pattern after the arm
    /// before's block is one
    #[test]
    fn a_field_shorthand_keeps_the_field() {
        let src = "mod d {\n    pub mod sep {\n        pub enum Sep { Custom { len: usize, at: usize }, Comma }\n        pub struct P { pub len: usize }\n        pub fn len(b: Sep) -> usize {\n            match b {\n                Sep::Comma => 1,\n                Sep::Custom { len, .. } => len,\n            }\n        }\n        pub fn at(b: Sep) -> usize { if let Sep::Custom { ref mut at, len } = b { *at + len } else { 0 } }\n        pub fn mk(len: usize) -> P { let p = P { len }; P { len: p.len } }\n        pub fn blk(b: usize, X: usize) -> usize { let g = if b == X { len } else { len }; g(Sep::Comma) }\n        pub fn ret() -> usize { let _ = |len: usize| -> P { P { len } }; 0 }\n        pub fn arm(b: Sep) -> usize { match b { Sep::Comma => { 1 } Sep::Custom { len, .. } => len } }\n    }\n}\nfn main() {}\n";
        let out = ren(src);
        // (after the arm before's block)
        assert!(out.contains("=> { 1 } d__sep__Sep::Custom { len: d__sep__len, .. } => d__sep__len }"), "{out}");
        assert!(out.contains("d__sep__Sep::Custom { len: d__sep__len, .. } => d__sep__len,"), "{out}");
        assert!(out.contains("d__sep__Sep::Custom { at: ref mut d__sep__at, len: d__sep__len } = b { *d__sep__at + d__sep__len }"), "{out}");
        // (a parameter of the name is a local, not renamed)
        assert!(out.contains("let p = d__sep__P { len }; d__sep__P { len: p.len }"), "{out}");
        assert!(out.contains("let g = if b == X { d__sep__len } else { d__sep__len };"), "{out}");
        assert!(out.contains("-> d__sep__P { d__sep__P { len } }"), "{out}");
    }

    #[test]
    fn lifted_const_imports_keep_each_scopes_binding() {
        let src = "struct A; struct B;
const _: () = { use std::mem::{size_of, align_of as align}; const N: usize = size_of::<u8>() + align::<u8>(); impl A { fn get() -> usize { N } } };
const _: () = { use std::mem::size_of; const N: usize = size_of::<u64>(); impl B { fn get() -> usize { N } } };";
        let out = hoist_nested_items(src).unwrap_or_else(|| src.to_string());
        assert_eq!(out, src);
    }

    fn ren(src: &str) -> String {
        rename_module_collisions_in(src, &["d".to_string()]).unwrap_or_else(|| src.to_string())
    }

    #[test]
    fn fmt_write_import_qualifies_uses_in_their_scope() {
        let src = "use std::fmt;\nuse std::fmt::{/* comment */ write as write2};\nfn write() {}\nmod local { mod fmt { pub fn write() {} } pub fn f() { fmt::write(); } }\nfn main() { fmt /* comment */ ::write(); write2(); }";
        let rewritten = rename_module_collisions(src).unwrap();
        let body = rewritten.split("fn main()").nth(1).unwrap();
        assert_eq!(body.matches("std::fmt").count(), 2, "{rewritten}");
        assert!(!rewritten.split("pub fn f()").nth(1).unwrap().split("fn main()").next().unwrap().contains("std::fmt"), "{rewritten}");

        let module_only = "use std::fmt;\nfn main() { fmt /* comment */ ::write(); }";
        assert!(rename_module_collisions(module_only).unwrap().contains("std::fmt /* comment */ ::write()"));

        let source = "use std::fmt::write as call;\nfn main() { call(); }";
        let formatting = rename_module_collisions(source).unwrap();
        let files = rename_module_collisions(&source.replace("std::fmt::write", "std::fs::write")).unwrap();
        assert!(formatting.contains("fn main() { std::fmt::write(); }"), "{formatting}");
        assert!(files.contains("fn main() { std::fs::write(); }"), "{files}");
    }

    #[test]
    fn qualified_const_assertions_respect_local_modules() {
        let source = r#"
mod external {
    pub fn check() { unsafe { core :: hint :: assert_unchecked(true) }; }
}
mod local {
    pub mod core {
        pub mod hint { pub fn assert_unchecked(_: bool) {} }
    }
    pub fn check() { core::hint::assert_unchecked(false); }
}
mod aliased {
    pub fn check() {
        use crate::local::core as std;
        std::hint::assert_unchecked(false);
    }
}
"#;
        let rewritten = rename_module_collisions(source).unwrap();
        assert!(rewritten.contains("__core_assert_unchecked(true)"), "{rewritten}");
        assert_eq!(rewritten.matches("__core_assert_unchecked").count(), 1, "{rewritten}");
    }

    /// `use core::slice::from_ref;` (in a module, in a fn body) brings slice's `from_ref`, which ptr's shares the name
    /// of: the name is its path (#259)
    #[test]
    fn slice_from_ref_import_is_its_path() {
        let src = "mod n {\n    use std::slice::from_mut;\n    pub fn one(x: &mut u32) -> &mut [u32] {\n        from_mut(x)\n    }\n}\nstruct H(u8);\nimpl H {\n    fn subs(&self) -> &[u8] {\n        use core::slice::from_ref;\n        from_ref(&self.0)\n    }\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &[]).unwrap_or_else(|| src.to_string());
        assert!(out.contains("        std::slice::from_mut(x)"), "{out}");
        assert!(out.contains("        core::slice::from_ref(&self.0)"), "{out}");
        // (a source with no module too)
        let src = "fn top(x: &u8) -> &[u8] {\n    use std::slice::from_ref;\n    from_ref(x)\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &[]).unwrap_or_else(|| src.to_string());
        assert!(out.contains("    std::slice::from_ref(x)"), "{out}");
    }

    #[test]
    fn local_atomic_module_shadows_sync_glob() {
        let src = "use std::sync::*; fn main() { mod atomic { pub fn value() -> u32 { 7 } } let _ = atomic::value(); }";
        let out = super::rename_module_collisions_in(src, &[]).unwrap_or_else(|| src.to_string());
        assert!(out.contains("mod atomic {") && out.contains("= atomic::value()"), "{out}");
    }

    #[test]
    fn atomic_globs_respect_namespaces_and_associated_items() {
        for src in [
            "use {std::sync::atomic}; fn main() { atomic::spin_loop_hint(); }",
            "use std /* module */ ::sync::atomic; fn main() { atomic::spin_loop_hint(); }",
            "use/* imports */ std::sync::atomic; fn main() { atomic::spin_loop_hint(); }",
            "use std::*; use sync::atomic; fn main() { atomic::spin_loop_hint(); }",
            "mod exports { pub use std::*; } use exports::*; use sync::atomic; fn main() { atomic::spin_loop_hint(); }",
            "use std::sync::atomic; use atomic as a; use a::spin_loop_hint; fn main() { spin_loop_hint(); }",
            "use std as standard; use standard::sync::atomic; fn main() { atomic::spin_loop_hint(); }",
            "use std as standard; use standard::*; use sync::atomic; fn main() { atomic::spin_loop_hint(); }",
        ] {
            let out = super::rename_module_collisions_in(src, &[]).unwrap();
            assert!(out.contains("fn main() { std::sync::atomic::spin_loop_hint(); }"), "{out}");
        }

        let src = "use std::sync::atomic; fn main() { struct atomic; impl atomic { fn spin_loop_hint() -> u32 { 7 } } use atomic as a; let _: u32 = a::spin_loop_hint(); }";
        let out = super::flatten_modules_fix(src, &[], &mut Vec::new()).unwrap_or_else(|| src.to_string());
        assert!(out.contains("let _: u32 = atomic__h") && out.contains("::spin_loop_hint();"), "{out}");

        let src = "mod own { pub fn atomic() {} } use own::atomic; use std::sync::*; fn main() { atomic::spin_loop_hint(); atomic(); }";
        let out = super::rename_module_collisions_in(src, &[]).unwrap();
        assert!(out.contains("std::sync::atomic::spin_loop_hint(); atomic();"), "{out}");

        let src = "mod own { pub fn atomic() {} } mod forwarded { pub use crate::own::atomic; } use forwarded::atomic; use std::sync::*; fn main() { atomic::spin_loop_hint(); atomic(); }";
        let out = super::flatten_modules_fix(src, &[], &mut Vec::new()).unwrap();
        assert!(out.contains("std::sync::atomic::spin_loop_hint(); atomic();"), "{out}");

        let src = "use std::sync::atomic::*; trait Tr<const N: u32> {} struct S; impl Tr<{ const fn spin_loop_hint() -> u32 { 7 } spin_loop_hint() }> for S {} fn main() { spin_loop_hint(); }";
        let out = super::rename_module_collisions_in(src, &[]).unwrap();
        assert!(out.contains("{ 7 } spin_loop_hint() }> for S"), "{out}");
        assert!(out.contains("fn main() { std::sync::atomic::spin_loop_hint(); }"), "{out}");

        let src = "use std::sync::atomic::*; fn main() { struct spin_loop_hint<T> where T: Fn() { f: T } spin_loop_hint(); }";
        let out = super::rename_module_collisions_in(src, &[]).unwrap();
        assert!(out.contains("{ f: T } std::sync::atomic::spin_loop_hint();"), "{out}");

        let src = "use std::sync::atomic::*; fn main() { spin_loop_hint(); { unsafe extern \"C\" { fn spin_loop_hint() -> i32; } let _: i32 = unsafe { spin_loop_hint() }; } }";
        let out = super::rename_module_collisions_in(src, &[]).unwrap();
        assert!(out.contains("unsafe { spin_loop_hint() };"), "{out}");
        assert!(out.contains("fn main() { std::sync::atomic::spin_loop_hint();"), "{out}");

        let src = "mod a { fn spin_loop_hint() {} struct S; impl S { fn spin_loop_hint() {} fn run() { spin_loop_hint(); } } } mod b { fn spin_loop_hint() {} }";
        let out = super::rename_module_collisions_in(src, &[]).unwrap();
        assert!(out.contains("fn spin_loop_hint() {} fn run() { a__spin_loop_hint(); }"), "{out}");

        let src = "mod a { fn spin_loop_hint() {} fn run() { fn g<T, #[allow(non_upper_case_globals)] const spin_loop_hint: usize>() -> usize { spin_loop_hint } spin_loop_hint(); } } mod b { fn spin_loop_hint() {} }";
        let out = super::rename_module_collisions_in(src, &[]).unwrap();
        assert!(out.contains("usize { spin_loop_hint } a__spin_loop_hint();"), "{out}");
    }

    /// Review of #147: many glob providers before the one with the name (no cut-off at 64 modules)
    #[test]
    fn glob_search_has_no_size_cutoff() {
        let mut src = String::from("mod d {\n");
        for i in 0..70 {
            src.push_str(&format!("    pub mod e{i} {{}}\n"));
        }
        src.push_str("    pub mod deep { pub mod leaf { pub struct T; } pub use self::leaf::*; }\n    pub mod facade {\n");
        for i in 0..70 {
            src.push_str(&format!("        pub use crate::e{i}::*;\n"));
        }
        src.push_str("        pub use crate::deep::*;\n    }\n    pub fn f(_t: crate::facade::T) {}\n}\nfn main() {}\n");
        assert!(ren(&src).contains("_t: d__deep__leaf__T"));
    }

    /// Review of #147: a glob chain longer than any fixed depth, and one written in reverse order (each glob through
    /// a module the next one's glob brings in)
    #[test]
    fn long_and_reverse_glob_chains() {
        let mut src = String::from("mod d {\n    pub mod m40 { pub struct T; }\n");
        for i in (0..40).rev() {
            src.push_str(&format!("    pub mod m{i} {{ pub use crate::m{}::*; }}\n", i + 1));
        }
        src.push_str("    pub fn f(_t: crate::m0::T) {}\n}\nfn main() {}\n");
        assert!(ren(&src).contains("_t: d__m40__T"), "long chain");
        // (s9 globs s8::api::*, where s8's api comes by s8's glob of s7, .. down to s0)
        let mut src = String::from("mod d {\n    pub mod seed { pub mod api { pub struct T; } }\n");
        for i in (1..10).rev() {
            src.push_str(&format!("    pub mod s{i} {{ pub use crate::s{}::*; }}\n", i - 1));
        }
        src.push_str("    pub mod s0 { pub use crate::seed::*; }\n    pub mod top { pub use crate::s9::api::*; }\n    pub fn f(_t: crate::top::T) {}\n}\nfn main() {}\n");
        assert!(ren(&src).contains("_t: d__seed__api__T"), "reverse chain");
    }

    /// Review of #147: a lattice of globs (two modules a level, each globbing both of the next) is resolved once per
    /// module, not once per route
    #[test]
    fn glob_lattice_is_not_walked_per_route() {
        let mut src = String::from("mod d {\n    pub mod a30 { pub struct T; }\n    pub mod b30 { pub use crate::a30::T as U; }\n");
        for i in (0..30).rev() {
            src.push_str(&format!("    pub mod a{i} {{ pub use crate::a{n}::*; pub use crate::b{n}::*; }}\n    pub mod b{i} {{ pub use crate::a{n}::*; pub use crate::b{n}::*; }}\n", n = i + 1));
        }
        src.push_str("    pub fn f(_t: crate::a0::T) {}\n}\nfn main() {}\n");
        let t = std::time::Instant::now();
        let out = ren(&src);
        assert!(out.contains("_t: d__a30__T"));
        assert!(t.elapsed().as_secs() < 5);
    }

    #[test]
    fn explicit_root_extern_uses_the_dependency_despite_a_local_module() {
        let src = "mod data { pub fn read() { crate::remote::fetch(); } } mod data { pub fn fetch() {} }";
        let out = rename_module_collisions_in(src, &["data".into(), ":crate::remote=data".into()]).unwrap();
        assert!(out.contains("data__fetch();"), "{out}");
    }

    #[test]
    fn allowed_ambiguous_glob_uses_the_first_reexport() {
        let modules = "mod d { mod a { pub fn f<T>() {} } mod b { pub fn f() {} } pub use a::*; pub use b::*; }";
        let src = format!("#![allow(ambiguous_glob_imports)]\nfn main() {{ d::f::<u8>(); }}\n{modules}");
        assert!(ren(&src).contains("d__a__f::<u8>();"));
        let denied = src.replace("allow", "deny");
        assert!(ren(&denied).contains("d::f::<u8>();"));
    }

    /// Review of #147: two globs that give different items are ambiguous (E0659): a module path's segment, a named
    /// import's item and a bare name stay as written
    #[test]
    fn ambiguous_globs_are_left_as_written() {
        let src = "mod d {\n    pub mod p { pub mod api { pub struct T; } pub fn f() {} }\n    pub mod q { pub mod api { pub struct T; } pub fn f() {} }\n    pub mod facade { pub use crate::p::*; pub use crate::q::*; }\n    pub mod user {\n        use crate::facade::api::T as Alias;\n        use crate::facade::*;\n        pub fn g(_a: Alias) { f() }\n    }\n}\nfn main() {}\n";
        let out = ren(src);
        assert!(out.contains("_a: Alias"), "{out}");
        assert!(out.contains("{ f() }"), "{out}");
        // (the same item by two routes is one)
        let src = "mod d {\n    pub mod leaf { pub struct T; }\n    pub mod a { pub use crate::leaf::*; }\n    pub mod b { pub use crate::leaf::*; }\n    pub mod facade { pub use crate::a::*; pub use crate::b::*; }\n    pub fn g(_t: crate::facade::T) {}\n}\nfn main() {}\n";
        assert!(ren(src).contains("_t: d__leaf__T"));
    }

    /// Review of #147: `crate::api::T` walks from the crate root through its glob; `facade::api::T` through facade's
    #[test]
    fn module_paths_through_globs_from_the_root_and_a_facade() {
        let src = "pub mod pkg { pub mod api { pub struct T; } }\npub use pkg::*;\nmod other { pub struct T; }\nuse crate::api::T as Alias;\nfn g(_a: Alias, _o: other::T) {}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &[]).unwrap();
        assert!(out.contains("_a: pkg__api__T"), "{out}");
        let src = "mod d {\n    pub mod pkg { pub mod api { pub struct T; } }\n    pub mod facade { pub use crate::pkg::*; }\n    pub fn g(_t: crate::facade::api::T) {}\n}\nfn main() {}\n";
        assert!(ren(src).contains("_t: d__pkg__api__T"));
    }

    /// Review of #147: namespaces. A value import or a constant of the name is not the type in a type's place; a
    /// call is the value
    #[test]
    fn namespaces_of_imports_and_constants() {
        let src = "mod d {\n    pub mod funcs { pub fn make() -> u8 { 1 } }\n    pub mod types { pub struct T { pub x: u8 } }\n    pub mod user {\n        use crate::funcs::make as T;\n        use crate::types::*;\n        pub fn g(p: *const T) -> u8 { T() }\n    }\n    pub mod consts {\n        const T: u32 = 0;\n        use crate::types::*;\n        pub fn h(p: *const T) -> u32 { T }\n    }\n}\nfn main() {}\n";
        let out = ren(src);
        assert!(out.contains("g(p: *const d__types__T) -> u8 { d__funcs__make() }"), "{out}");
        assert!(out.contains("h(p: *const d__types__T) -> u32 { d__consts__T }"), "{out}");
    }

    /// Review of #147: the type's places `&'a T` and a parameter's `t: &t`; a call after a qualified path, `0 < dep::f()`
    #[test]
    fn reference_types_and_calls_after_paths() {
        let src = "mod d {\n    pub mod linux { pub struct stat { pub n: i64 } pub struct t; }\n    pub mod unix {\n        pub use crate::linux::*;\n        pub fn stat() -> i32 { 0 }\n        pub fn size<'a>(s: &'a stat, m: &'a mut stat) -> i64 { s.n + m.n }\n        pub fn f(t: &t) {}\n        pub fn less() -> bool { 0 < crate::unix::stat() }\n    }\n}\nfn main() {}\n";
        let out = ren(src);
        assert!(out.contains("s: &'a d__linux__stat, m: &'a mut d__linux__stat"), "{out}");
        assert!(out.contains("f(t: &d__linux__t)"), "{out}");
        assert!(out.contains("0 < d__unix__stat()"), "{out}");
    }

    /// A glob brings what is visible from where it is written: libc's unix/linux_like declares a private `mod linux`
    /// and new a `pub(crate) mod linux`; with both globbed at the root, `crate::linux` is new's, not ambiguous
    #[test]
    fn globs_bring_only_visible_items() {
        let src = "mod d {\n    pub mod unix { pub mod linux_like { mod linux { pub type canid_t = u8; } pub fn f() {} } pub use self::linux_like::*; }\n    pub mod new { mod linux_uapi { pub(crate) mod linux { pub(crate) mod can { pub type canid_t = u32; } } } pub(crate) use linux_uapi::*; }\n    pub use unix::*;\n    pub use new::*;\n    pub mod bcm { pub use crate::linux::can::*; pub struct frame { pub id: canid_t } }\n    pub mod child { use super::*; fn g() { helper() } }\n    fn helper() {}\n}\nfn main() {}\n";
        let out = ren(src);
        assert!(out.contains("id: d__new__linux_uapi__linux__can__canid_t"), "{out}");
        // (a child's `use super::*;` sees the parent's private items)
        assert!(out.contains("{ d__helper() }"), "{out}");
    }

    #[test]
    fn qualified_trait_calls_follow_string_reexports() {
        for root in ["std", "alloc"] {
            let src = format!("mod d {{ pub mod exports {{ pub use {root}::string::ToString; }} }}
fn run(n: u8) -> String {{ ::d::exports::ToString::to_string(&n) }}
");
            let out = ren(&src);
            assert!(out.contains(&format!("{root}::string::ToString::to_string")), "{out}");
        }
    }

    #[test]
    fn pattern_paths_follow_prelude_reexports_in_a_wrapped_dependency() {
        let src = "mod d {
    pub mod exports {
        pub use core::{option::Option::{Some, None}, result::Result::{Ok, Err}, ops::Range};
    }
}
fn run(value: Option<u32>) -> Result<u32, u32> {
    let ::d::exports::Range { start, end } = 0..10;
    match value {
        ::d::exports::Some(n) => ::d::exports::Ok(n + start),
        ::d::exports::None => ::d::exports::Err(end),
    }
}
";
        let out = ren(src);
        for path in ["ops::Range", "option::Option::Some", "option::Option::None", "result::Result::Ok", "result::Result::Err"] {
            assert!(out.contains(&format!("core::{path}")), "{out}");
        }
    }

    #[test]
    fn each_glob_is_limited_by_the_importers_visibility() {
        let src = "mod d {
    pub mod p {
        fn f() -> u32 { 1 }
        pub mod inside {
            use crate::facade::*;
            pub fn call() -> u32 { f() }
        }
    }
    pub mod other { pub fn f() -> u32 { 2 } }
    pub mod facade { pub use crate::p::*; pub use crate::other::*; }
}
fn main() {}
";
        let out = ren(src);
        assert!(out.contains("call() -> u32 { d__other__f() }"), "{out}");
    }

    #[test]
    fn distinguish_match_arms_and_generic_record_expressions() {
        let record = |src: &[u8]| {
            let toks = tokenize(src);
            let open = toks.iter().rposition(|&(_, a, b)| &src[a..b] == b"{").unwrap();
            record_expression_open(&toks, src, open, true)
        };
        assert!(!record(b"match x { Some(y) => { f(y); } }"));
        assert!(record(b"let item = Item::<fn() -> u8> { callback: f };"));
    }

    #[test]
    fn qualified_function_argument_and_record_share_a_reexport() {
        let src = "mod d {
    pub mod tokens { pub struct Ident { pub n: i32 } }
    mod ident { pub use crate::tokens::Ident; pub fn Ident(n: i32) -> Ident { Ident { n } } }
    pub use crate::ident::Ident;
}
fn apply(f: fn(d::Ident)) { run(d::Ident); look.peek(d::Ident); }";
        let out = ren(src);
        assert!(out.contains("fn(d__tokens__Ident)"), "{out}");
        assert!(out.contains("run(d__ident__Ident); look.peek(d__ident__Ident)"), "{out}");
    }

    /// Review of #147 (2): a braced struct is a type only, so `T()` calls a globbed fn T; a call is in the value
    /// namespace (`facade::T()` with a type alias T and a fn T); a type alias's right-hand side is a type's place
    #[test]
    fn value_and_type_places() {
        let src = "mod d {\n    pub mod funcs { pub fn T() -> u8 { 1 } }\n    pub mod types { pub struct T { pub x: u8 } pub type U = u8; }\n    pub mod one {\n        pub struct T { pub x: u8 }\n        use crate::funcs::*;\n        pub fn g() -> u8 { T() }\n    }\n    pub mod facade { pub use crate::funcs::*; pub mod inner { pub type T = u8; } pub use self::inner::*; }\n    pub fn h() -> u8 { crate::facade::T() }\n    pub mod alias {\n        fn T() {}\n        use crate::types::*;\n        pub type A = T;\n    }\n}\nfn main() {}\n";
        let out = ren(src);
        assert!(out.contains("pub fn d__one__g() -> u8 { d__funcs__T() }"), "{out}");
        assert!(out.contains("-> u8 { d__funcs__T() }\n    pub mod alias"), "{out}");
        assert!(out.contains("pub type d__alias__A = d__types__T;"), "{out}");
    }

    /// Review of #147 (2): a lookup that meets one in progress (a cycle) is not kept as a miss: `a` globs `b` then
    /// `leaf`, `b` globs `a`; both `a::T` and `b::T` are leaf's
    #[test]
    fn a_cycle_does_not_cache_a_miss() {
        let src = "mod d {\n    pub mod leaf { pub struct T; }\n    pub mod a { pub use crate::b::*; pub use crate::leaf::*; }\n    pub mod b { pub use crate::a::*; }\n    pub fn f() { let _x = crate::a::T; let _y = crate::b::T; }\n}\nfn main() {}\n";
        let out = ren(src);
        assert!(out.contains("let _x = d__leaf__T; let _y = d__leaf__T;"), "{out}");
    }

    /// A path to a module's private item still names it (the test harness calls `b::foo()` for a private
    /// `#[test] fn foo`; whether it may is E0603's check); a glob still brings only what is visible
    /// (tests/ui test-attrs/issue-52557.rs: `use a::*; use b::*;` with b's `foo` private is a's `foo`)
    #[test]
    fn a_path_names_a_private_item() {
        let src = "mod a {\n    pub fn foo() -> bool { true }\n}\nmod b {\n    fn foo() {}\n}\nuse a::*;\nuse b::*;\npub fn conflict() { let _: bool = foo(); }\nfn run() { b::foo(); }\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &[]).unwrap();
        assert!(out.contains("let _: bool = a__foo();"), "{out}");
        assert!(out.contains("fn run() { b__foo(); }"), "{out}");
    }

    /// A const generic parameter (`fn read_words<W, const N: usize>`, `impl<const N: usize>`) is no item of the
    /// module: a module's `const N` elsewhere does not make it collide, and it keeps its name (rand_core 0.10's
    /// utils.rs became `rand_core__utils__N`, "cannot find constant")
    #[test]
    fn const_generic_parameter_is_not_a_module_constant() {
        let src = "mod utils {\n    pub fn read_words<W: Copy, const N: usize>(_s: &[u8]) -> [W; N] { loop {} }\n    pub struct A<const N: usize>;\n    impl<const N: usize> A<N> { pub fn n(&self) -> usize { N } }\n}\nmod block {\n    pub const N: usize = 2;\n    pub fn first<const N: usize>(a: [u8; N]) -> u8 { a[0] }\n}\nfn main() {}\n";
        let out = rename_module_collisions(src).unwrap_or_else(|| src.to_string());
        assert!(!out.contains("utils__N"), "{out}");
        assert!(out.contains("const N: usize>(_s: &[u8]) -> [W; N]"), "{out}");
        assert!(out.contains("pub fn first<const N: usize>(a: [u8; N])"), "{out}");
    }

    /// `const unsafe fn` (and `const async fn`, `const extern "C" fn`) is a fn, not a constant named `unsafe`: libc
    /// 0.2 has `pub const unsafe fn` in several modules, and taking `unsafe` for a colliding name renamed the
    /// `unsafe` of `unsafe impl Send for DIR {}` to `a__unsafe`
    #[test]
    fn const_unsafe_fn_is_not_a_constant() {
        let src = "mod a {\n    pub struct DIR;\n    pub const unsafe fn f() -> u8 { 1 }\n    unsafe impl Send for DIR {}\n}\nmod b {\n    pub struct DIR;\n    pub const unsafe fn f() -> u8 { 2 }\n    unsafe impl Send for DIR {}\n}\nfn main() {}\n";
        let out = rename_module_collisions(src).unwrap_or_else(|| src.to_string());
        assert!(!out.contains("__unsafe"), "{out}");
        assert!(out.contains("unsafe impl Send for a__DIR") && out.contains("unsafe impl Send for b__DIR"), "{out}");
    }

    /// An attribute's names and a macro's are no items (#251): typenum's `#[derive(Eq, ..)]` beside the `pub type Eq<A,
    /// B>` of `pub use crate::operator_aliases::*;` became `typenum__operator_aliases__Eq`. Nor do `#[repr(C)]` beside a
    /// `struct C`, `#[default]` beside a `fn default` and `write!` beside a `fn write` change; a macro's arguments and the
    /// alias in a type's place are still renamed
    #[test]
    fn attributes_and_macro_names_are_not_items() {
        let src = "mod typenum {\n    pub mod operator_aliases {\n        pub type Eq<A, B> = (A, B);\n        pub struct C;\n        pub fn write() {}\n        pub fn default() {}\n    }\n    pub use crate::operator_aliases::*;\n    #[derive(Eq, PartialEq, Clone, core::cmp::Ord, Debug, Default)]\n    #[repr(C)]\n    pub struct Greater;\n    #[derive(Default)]\n    pub enum E { #[default] A }\n    pub fn f(out: &mut String, e: Eq<u8, u16>) {\n        write!(out, \"{}\", default()).unwrap();\n        write![out, \"{:?}\", e].unwrap();\n    }\n}\nfn main() {}\n";
        let out = rename_module_collisions_in(src, &["typenum".to_string()]).unwrap();
        assert!(out.contains("#[derive(Eq, PartialEq, Clone, core::cmp::Ord, Debug, Default)]\n    #[repr(C)]\n    pub struct typenum__Greater;"), "{out}");
        assert!(out.contains("pub enum typenum__E { #[default] A }"), "{out}");
        assert!(out.contains("e: typenum__operator_aliases__Eq<u8, u16>)"), "{out}");
        assert!(out.contains("{\n        write!(out, \"{}\", typenum__operator_aliases__default()).unwrap();\n        write![out, \"{:?}\", e].unwrap();"), "{out}");
    }

    /// Review of #272: only a macro's name is in the macro namespace; the modules of its path are a path's. Two fn
    /// bodies' `mod m`, renamed for hoisting, take the `m` of their `m::say!(..)` with them
    #[test]
    fn a_macro_path_keeps_its_hoisted_module() {
        let src = "fn a() {\n    mod m {\n        pub use std::println as say;\n    }\n    m::say!(\"hello a\");\n}\nfn b() {\n    mod m {\n        pub use std::println as say;\n    }\n    m::say!(\"hello b\");\n}\nfn main() {}\n";
        let out = hoist_nested_items(src).unwrap();
        for (call, name) in [("hello a", "m__h0"), ("hello b", "m__h1")] {
            assert!(out.contains(&format!("    {name}::say!(\"{call}\");")), "{out}");
            assert!(out.contains(&format!("mod {name} {{")), "{out}");
        }
    }

    /// Review of #272: a macro's path names its module as any path does, and the macro's name is what the module
    /// imports as a macro: std's `println` that m brings as `say`, not m's `fn say` beside it (a value, renamed for
    /// n's `fn say`)
    #[test]
    fn a_macro_path_names_the_module_s_macro() {
        let src = "mod m {\n    pub use std::println as say;\n    pub fn say() -> u8 { 1 }\n}\nmod n {\n    pub fn say() -> u8 { 2 }\n}\nfn main() {\n    m::say!(\"{} {}\", m::say(), n::say());\n    crate::m::say![\"x\"];\n}\n";
        let out = rename_module_collisions_in(src, &[]).unwrap();
        assert!(out.contains("    std::println!(\"{} {}\", m__say(), n__say());\n    std::println![\"x\"];"), "{out}");
        // (in a crate module, through `crate::` and `self::` too)
        let src = "mod d {\n    pub mod m {\n        pub use std::println as say;\n        pub fn say() {}\n    }\n    pub fn f() {\n        m::say!(\"x\");\n        crate::m::say!(\"y\");\n        self::m::say! { \"z\" }\n    }\n}\nfn main() {}\n";
        let out = ren(src);
        assert!(out.contains("        std::println!(\"x\");\n        std::println!(\"y\");\n        std::println! { \"z\" }"), "{out}");
    }

    #[test]
    fn formatting_and_comments_do_not_change_hash() {
        let a = hashes("fn f(x: u32) -> u32 { x + 1 }\nfn g() {}");
        let b = hashes("// hi\nfn f(x: u32)->u32{\n  /* c */ x+1\n}\n\nfn g() { }");
        assert_eq!(a, b);
    }

    #[test]
    fn doc_attribute_text_does_not_change_hash() {
        // (a derive's expansion writes the doc comments of its input as attributes: their text is not in the hash, as
        // a doc comment's is not; whether there is one is)
        let a = hashes("# [doc = \" one\" ] pub struct S { # [doc = \"x\"] pub a: u8 }\n#![doc = r\"m\"]\nfn f() {}");
        let b = hashes("#[doc=\" two, longer\"] pub struct S { #[doc = \"y\" ] pub a: u8 }\n#![doc = r\"n\"]\nfn f() {}");
        assert_eq!(a, b);
        assert_ne!(hashes("#[doc = \"a\"] struct S;"), hashes("struct S;"));
        assert_ne!(hashes("#[deprecated = \"a\"] struct S;"), hashes("#[deprecated = \"b\"] struct S;"));
        assert_ne!(hashes("const D: &str = \"a\"; fn doc() {}"), hashes("const D: &str = \"b\"; fn doc() {}"));
        assert_ne!(hashes("fn f() { let doc = \"a\"; }"), hashes("fn f() { let doc = \"b\"; }"));
        assert_ne!(hashes("fn f() { m![doc = \"a\"]; }"), hashes("fn f() { m![doc = \"b\"]; }"));
    }

    #[test]
    fn definition_hash_leaves_out_doc_attributes() {
        // (the hash an item has without its doc attributes, also a member's whose header has one; the others' as
        // they are)
        let defs = |src: &str| split(src).unwrap().iter().map(|it| it.def_hash).collect::<Vec<_>>();
        let docs = "# [derive (Debug ) ] # [doc = \" one\" ] pub struct S { # [doc = \"x\"] pub a: u8 }\n#[doc = \"h\"] impl S { #[doc = \"m\"] fn f() {} }\nfn g() {}";
        let none = "# [derive (Debug ) ] pub struct S { pub a: u8 }\nimpl S { fn f() {} }\nfn g() {}";
        assert_eq!(defs(docs), hashes(none));
        assert_ne!(hashes(docs), hashes(none));
        assert_ne!(defs("#[doc = \"a\"] struct S { a: u8 }"), defs("#[doc = \"a\"] struct S { a: u16 }"));
        assert_eq!(defs("#[serde(rename = \"a\")] struct S;"), hashes("#[serde(rename = \"a\")] struct S;"));
        assert_ne!(defs("#[serde(rename = \"a\")] struct S;"), defs("#[serde(rename = \"b\")] struct S;"));
    }

    #[test]
    fn shape_leaves_out_member_names() {
        let sh = |src: &str| split(src).unwrap().into_iter().map(|it| it.shape.map(|b| *b)).collect::<Vec<_>>();
        let one = |src: &str| sh(src)[0];
        let names = |ns: &[&str]| {
            let mut h = KeyHasher::new();
            ns.iter().for_each(|n| h.add(*n));
            h.finish()
        };
        // (a field renamed: the same shape, other names)
        let a = one("#[derive(Debug)] pub struct Task { #[serde(skip)] pub x_1: u32, pub(crate) id: u64, title: String }").unwrap();
        let b = one("#[derive(Debug)] pub struct Task { #[serde(skip)] pub x_2: u32, pub(crate) id: u64, title: String }").unwrap();
        assert_eq!(a.0, b.0);
        assert_eq!(a.1, names(&["x_1", "id", "title"]));
        assert_eq!(b.1, names(&["x_2", "id", "title"]));
        // (a type, an attribute, a visibility, the name of the type: another shape)
        for other in [
            "#[derive(Debug)] pub struct Task { #[serde(skip)] pub x_1: u64, pub(crate) id: u64, title: String }",
            "#[derive(Debug)] pub struct Task { pub x_1: u32, pub(crate) id: u64, title: String }",
            "#[derive(Debug)] pub struct Task { #[serde(skip)] x_1: u32, pub(crate) id: u64, title: String }",
            "#[derive(Debug)] pub struct Job { #[serde(skip)] pub x_1: u32, pub(crate) id: u64, title: String }",
            "#[derive(Debug)] pub struct Task { #[serde(skip)] pub x_1: u32, title: String, pub(crate) id: u64 }",
        ] {
            assert_ne!(a.0, one(other).unwrap().0, "{other}");
        }
        // (paths in types, a fn pointer's parameters, bounds, a const block: not members)
        let c = one("struct S<T: Clone> where T: Copy { a: std::vec::Vec<T>, f: fn(x: u32) -> u32, n: [u8; { const K: usize = 2; K }] }").unwrap();
        assert_eq!(c.1, names(&["a", "f", "n"]));
        // (an enum's variants, each with its named fields)
        let e = one("enum E { #[default] A, B(u32, fn(y: u8)), C { x: u32, pub y: String }, D }").unwrap();
        assert_eq!(e.1, names(&["A", "B", "C", "x", "y", "D"]));
        assert_eq!(e.0, one("enum E { #[default] Q, B(u32, fn(y: u8)), C { z: u32, pub y: String }, D }").unwrap().0);
        assert_ne!(e.0, one("enum E { #[default] A, B(u64, fn(y: u8)), C { x: u32, pub y: String }, D }").unwrap().0);
        // (none for an enum with a discriminant, a tuple or unit struct, other items)
        assert_eq!(one("enum E { A = 1, B }"), None);
        assert_eq!(sh("struct P(pub u32, u64); struct U; fn f() { let s = S { a: 1 }; }"), vec![None, None, None]);
        // (the doc attributes left out too, as def_hash leaves them)
        assert_eq!(one("struct S { # [doc = \" x\"] a: u8 }").unwrap().0, one("struct S { b: u8 }").unwrap().0);
        assert_eq!(one("union U { a: u32, b: f32 }").unwrap().1, names(&["a", "b"]));
    }

    #[test]
    fn edits_change_only_that_item() {
        let a = hashes("fn f() { 1; }\nfn g() { 2; }");
        let b = hashes("fn f() { 1; }\nfn g() { 3; }");
        assert_eq!(a[0], b[0]);
        assert_ne!(a[1], b[1]);
    }

    #[test]
    fn impl_members_are_separate_items() {
        let src = "struct S { x: i64 }\nimpl S {\n    fn a(&self) -> i64 { self.x }\n    fn b() {}\n}\nfn main() {}";
        let it = split(src).unwrap();
        let kinds: Vec<_> = it.iter().map(|i| i.kind).collect();
        assert_eq!(
            kinds,
            vec![
                ItemKind::Normal,
                ItemKind::ImplHeader,
                ItemKind::ImplMember(1),
                ItemKind::ImplMember(1),
                ItemKind::Normal
            ]
        );
        assert_eq!(
            &src[it[2].start..it[2].end],
            "fn a(&self) -> i64 { self.x }"
        );
        assert_eq!(it[2].line, 3);
        // メソッド b だけ編集すると a のハッシュは変わらない
        let it2 = split(&src.replace("fn b() {}", "fn b() { 1; }")).unwrap();
        assert_eq!(it[2].hash, it2[2].hash);
        assert_ne!(it[3].hash, it2[3].hash);
        // self 型が変わるとメンバ全部が変わる
        let it3 = split(&src.replace("impl S", "impl T")).unwrap();
        assert_ne!(it[2].hash, it3[2].hash);
    }

    #[test]
    fn use_and_const_items_end_at_semicolon() {
        let src = "use core::cmp::{max, min};\nconst P: Pt = Pt { x: 1 };\nconst fn f() -> u8 { 1 }\nfn main() {}";
        let it = split(src).unwrap();
        let texts: Vec<&str> = it.iter().map(|i| &src[i.start..i.end]).collect();
        assert_eq!(
            texts,
            vec![
                "use core::cmp::{max, min};",
                "const P: Pt = Pt { x: 1 };",
                "const fn f() -> u8 { 1 }",
                "fn main() {}"
            ]
        );
    }

    #[test]
    fn jointness_matters() {
        assert_ne!(hashes("fn f() { a && b; }"), hashes("fn f() { a & &b; }"));
    }

    #[test]
    fn strings_chars_lifetimes() {
        let it = split(
            "fn f() { let s = \"}\"; let c = '}'; let b = b'}'; let r = r#\"}\"#; }\nfn g<'a>() {}",
        )
        .unwrap();
        assert_eq!(it.len(), 2);
    }
}

/// 1 ファイルの中のモジュール `mod name { .. }` を平らにする: `mod name {` (と前の `pub` / 属性) と
/// 対応する `}` を空白で塗りつぶし、中のアイテムをトップレベルのアイテムにする (バイト位置と行は変えない)。
/// `#[cfg(test)] mod tests { .. }` はまるごと消す。モジュールのパス (`geo::f`) は名前解決が先頭を読み飛ばす。
/// モジュールがなければ None
/// 簡単な字句解析: (種類, 開始, 終了)。0 = 識別子, 1 = 記号 1 文字, 2 = リテラル (コメントは飛ばす)
/// Edition 2021 reserves `prefix#`, `prefix"..."` and `prefix'..'` for every identifier but the literal prefixes (`b`,
/// `r`, `br`, `c`, `cr`): `foo#bar` is no longer the three tokens `foo # bar`. The first such one, as
/// `line:col: prefix `foo` is unknown`. A look at the bytes first: tokenized only when an identifier character is
/// right before one of the three
pub fn unknown_prefix(src: &str) -> Option<String> {
    unknown_prefix_noting_attrs(src, &mut false)
}

/// Records a hash outside a literal or comment while checking reserved prefixes.
pub(crate) fn unknown_prefix_noting_attrs(src: &str, attrs: &mut bool) -> Option<String> {
    // (it runs on every file a build reads: no tokens, a jump from one of `/` `"` `'` `#` to the next, as only they
    // start a comment or literal or can follow a prefix. A string's or char's closing quote is stepped over with it,
    // so a quote looked at is an opening one, and the identifier right before it its prefix)
    let b = src.as_bytes();
    let n = b.len();
    // (the identifier ending right before i: its start, when it is one (not a number's suffix `1u8`, a lifetime
    // `'a`, a macro's fragment `$x`)
    let prefix_at = |i: usize| -> Option<usize> {
        let mut a = i;
        while a > 0 && is_ident_cont(b[a - 1]) {
            a -= 1;
        }
        // (and not a raw name `r#let`, whose `#` is not a prefix's)
        let raw = a >= 2 && b[a - 1] == b'#' && b[a - 2] == b'r' && (a == 2 || !is_ident_cont(b[a - 3]));
        // (a literal's suffix `"x"tag` / `'c'tag` is no prefix either; a lifetime's name is looked at with its quote. A
        // macro's `$x#y` is one: rustc's lexer reads `$` alone)
        (a < i && is_ident_start(b[a]) && !raw && !(a > 0 && matches!(b[a - 1], b'\'' | b'"'))).then_some(a)
    };
    let skip_str = |mut i: usize| {
        while i < n && b[i] != b'"' {
            i += if b[i] == b'\\' { 2 } else { 1 };
        }
        (i + 1).min(n)
    };
    // (from a raw string's first `#` or `"` at i: past its end `"#..`)
    let skip_raw = |i: usize| {
        let mut j = i;
        while j < n && b[j] == b'#' {
            j += 1;
        }
        let h = j - i;
        let mut k = j + 1;
        while k < n && !(b[k] == b'"' && k + h < n && b[k + 1..=k + h].iter().all(|&x| x == b'#')) {
            k += 1;
        }
        (k + 1 + h).min(n)
    };
    // (a char literal at the quote i, or a lifetime's quote: past it)
    let skip_quote = |i: usize| {
        if b.get(i + 1) == Some(&b'\\') {
            let mut j = i + 3;
            while j < n && b[j] != b'\'' {
                j += 1;
            }
            return (j + 1).min(n);
        }
        let l = utf8_len(b.get(i + 1).copied().unwrap_or(0));
        if b.get(i + 1 + l) == Some(&b'\'') { i + 2 + l } else { i + 1 }
    };
    let mut i = 0;
    // Bound the three-byte search by the next hash. Keep its position
    // across literals and comments so neither search rescans a long tail.
    let mut hash = memchr::memchr(b'#', b).unwrap_or(n);
    while i < n {
        if i > hash {
            hash = memchr::memchr(b'#', &b[i..]).map_or(n, |k| i + k);
        }
        i = memchr::memchr3(b'/', b'"', b'\'', &b[i..hash]).map_or(hash, |k| i + k);
        if i >= n {
            break;
        }
        let c = b[i];
        if c == b'/' {
            if b.get(i + 1) == Some(&b'/') {
                i = b[i..].iter().position(|&c| c == b'\n').map_or(n, |k| i + k);
            } else if b.get(i + 1) == Some(&b'*') {
                let mut d = 0;
                while i < n {
                    if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                        d += 1;
                        i += 2;
                    } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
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
                i += 1;
            }
            continue;
        }
        let w = prefix_at(i).map(|a| (a, &src[a..i]));
        match (c, w) {
            (b'"', None | Some((_, "b" | "c"))) => i = skip_str(i + 1),
            (b'"', Some((_, "r" | "br" | "cr"))) => i = skip_raw(i),
            (b'\'', None) | (b'\'', Some((_, "b"))) => {
                let j = skip_quote(i);
                if j != i + 1 {
                    i = j;
                    continue;
                }
                // (a lifetime: `'a#` is a reserved prefix too, but for the raw lifetime `'r#a`)
                let mut e = j;
                while e < n && is_ident_cont(b[e]) {
                    e += 1;
                }
                if e > j && e < n && b[e] == b'#' && &src[j..e] != "r" {
                    return Some(prefix_error(b, j, &src[j..e]));
                }
                i = e;
            }
            (b'#', None) => {
                *attrs = true;
                i += 1;
            }
            (b'#', Some((_, "r" | "br" | "cr"))) => {
                let mut j = i;
                while j < n && b[j] == b'#' {
                    j += 1;
                }
                if b.get(j) == Some(&b'"') {
                    i = skip_raw(i);
                } else if w.is_some_and(|(_, w)| w == "r") && j == i + 1 {
                    // (a raw name `r#let`: past it)
                    i = j;
                    while i < n && is_ident_cont(b[i]) {
                        i += 1;
                    }
                } else {
                    let (a, w) = w.unwrap();
                    return Some(prefix_error(b, a, w));
                }
            }
            (_, Some((a, w))) => return Some(prefix_error(b, a, w)),
            _ => i += 1,
        }
    }
    None
}

fn prefix_error(b: &[u8], a: usize, w: &str) -> String {
    let line = b[..a].iter().filter(|&&c| c == b'\n').count() + 1;
    let col = a - b[..a].iter().rposition(|&c| c == b'\n').map_or(0, |p| p + 1) + 1;
    format!("{line}:{col}: prefix `{w}` is unknown")
}

/// A block's glob of an enum, `fn len(self) { use Boundary::*; match self { Custom { len, .. } => len, .. } }`, beside
/// another block's glob of an enum with a variant of the same name (convert_case's `Boundary::Custom` and
/// `Pattern::Custom`): hoisting moves both `use`s to the crate's top, where the name is ambiguous. In the block, the
/// bare name of such a variant is written as its path, `Boundary::Custom`. The same applies to a module's
/// `use self::E::*` of its own enum when flattening makes its variants share names with another enum. None if nothing changes. fix: as
/// rename_module_collisions_fix's (the columns after a change, on its line)
/// `crate::io::Error` where the crate's root imports a std module, `use std::{error, io};` (flate2's lib.rs, with
/// `use crate::io::{BufRead, Error, ..};` in its gz module): the path from the module that import names,
/// `std::io::Error`. Only for a name the program declares no module of; std's, core's and alloc's modules
pub fn qualify_crate_std_aliases(src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>) -> Option<String> {
    qualify_crate_std_aliases_with_spans(src, crates, fix, None)
}

fn qualify_crate_std_aliases_with_spans(
    src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, spans: Option<&mut MacroSpans>,
) -> Option<String> {
    // (first, in one pass over the text's `use `s, the lowercase names a `use std / core / alloc ::` imports (a module's:
    // `use std::{error, io};`, `use std::io as sio;`); most texts import none, and nothing more is read for them. Then
    // only where some `crate::m::` names one of them are the tokens read)
    let b = src.as_bytes();
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    // (`crate::m::`, and `super::m::` in a module of the crate's root / `self::m::` in the root: borsh's
    // `pub mod io { pub use super::io_impl::{Error, ..}; }` with the root's `use std::io as io_impl;`)
    let roots = ["crate::", "super::", "self::"];
    if !roots.iter().any(|r| memchr::memmem::find_iter(b, r.as_bytes()).any(|i| i == 0 || !word(b[i - 1]))) {
        return None;
    }
    let mut names: Vec<&str> = vec![];
    for i in memchr::memmem::find_iter(b, b"use ") {
        if i > 0 && word(b[i - 1]) {
            continue;
        }
        let rest = &src[i + 4..];
        if !(rest.starts_with("std::") || rest.starts_with("core::") || rest.starts_with("alloc::")) {
            continue;
        }
        // (at most 400 bytes, cut at a char's start)
        let mut end = rest.find(';').unwrap_or(rest.len()).min(400);
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        let line = &rest[..end];
        // (the names that end a path or an `as`: before `,` / `}` / the end)
        for part in line.split(|c| c == ',' || c == '{' || c == '}') {
            let last = part.trim().rsplit([':', ' ']).next().unwrap_or("");
            if last.starts_with(|c: char| c.is_ascii_lowercase()) && last.bytes().all(word) && last != "self" && !names.contains(&last) {
                names.push(last);
            }
        }
    }
    // (one pass over the `crate::`s (and `super::`s / `self::`s): the name after one, followed by `::`)
    let used = !names.is_empty()
        && roots.iter().any(|root| match_indices_mm(src, root).any(|(i, m)| {
            let r = &src[i + m.len()..];
            let n = r.bytes().take_while(|&c| word(c)).count();
            let after = r[n..].trim_start();
            (after.starts_with("::") || after.starts_with([';', ',', '}']) || after.starts_with("as ")) && names.contains(&&r[..n])
        }));
    if !used {
        return None;
    }
    let s = src.as_bytes();
    let toks = tokenize_shared(s);
    let tok = |k: usize| -> &[u8] { &s[toks[k].1..toks[k].2] };
    let is_sym = |k: usize, c: u8| k < toks.len() && toks[k].0 == 1 && s[toks[k].1] == c && toks[k].2 == toks[k].1 + 1;
    let is_id = |k: usize, w: &[u8]| k < toks.len() && toks[k].0 == 0 && tok(k) == w;
    let colons = |k: usize| is_sym(k, b':') && is_sym(k + 1, b':');
    let ident = |k: usize| k < toks.len() && toks[k].0 == 0;
    // Imports can follow their uses. Remember only candidate paths
    // and their enclosing crate, rather than a scope for every token.
    // (a path goes on with `::`, or ends a `use`: `use crate::io;` / `as x;` / `crate::io,` / `}` of a list)
    let path_end = |j: usize| colons(j) || is_sym(j, b';') || is_sym(j, b',') || is_sym(j, b'}') || is_id(j, b"as");
    let mut paths = Vec::new();
    let mut root = usize::MAX;
    // (each crate root's `use std::..` imports of a lowercase name, a module: (crate, alias, path))
    let mut alias: Vec<(usize, Vec<u8>, Vec<u8>)> = vec![];
    // (the modules each crate declares: one of another crate's, zopfli's `mod io` beside flate2 in zip's graph, is
    // none of this crate's `crate::io`)
    let mut mods: Vec<(usize, &[u8])> = vec![];
    let mut depth = 0i32;
    // (each open brace: whether it is a module's body, the crate's wrapper `mod name {` too; and how many are open)
    let mut braces: Vec<bool> = vec![];
    let mut modules = 0usize;
    let mut k = 0;
    while k < toks.len() {
        if is_sym(k, b'{') {
            depth += 1;
            let body = k >= 2 && ident(k - 1) && is_id(k - 2, b"mod");
            braces.push(body);
            modules += usize::from(body);
        } else if is_sym(k, b'}') {
            depth -= 1;
            if braces.pop() == Some(true) {
                modules -= 1;
            }
            if depth == 0 {
                root = usize::MAX;
            }
        } else if (is_id(k, b"super") || is_id(k, b"self")) && colons(k + 1) && ident(k + 3) && path_end(k + 4) && !(k >= 2 && colons(k - 2)) {
            // (the crate's root: `super` in a module of it, `self` in it; the wrapper's body is the root's)
            let own = modules - usize::from(root != usize::MAX && modules > 0);
            if own == usize::from(is_id(k, b"super")) {
                paths.push((k, root));
            }
        } else if is_id(k, b"mod") && ident(k + 1) {
            if depth == 0 && is_sym(k + 2, b'{') && crates.iter().any(|c| c.as_bytes() == tok(k + 1)) {
                root = k;
            } else {
                mods.push((root, tok(k + 1)));
            }
        } else if is_id(k, b"crate") && colons(k + 1) && ident(k + 3) && path_end(k + 4) && !(k >= 2 && colons(k - 2)) {
            paths.push((k, root));
        } else if depth == i32::from(root != usize::MAX) && is_id(k, b"use") && (is_id(k + 1, b"std") || is_id(k + 1, b"core") || is_id(k + 1, b"alloc")) && colons(k + 2) {
            // (the prefix's segments, then either `name [as a];` or `{ a, b as c, .. };`)
            let mut prefix: Vec<&[u8]> = vec![tok(k + 1)];
            let mut j = k + 4;
            while ident(j) && colons(j + 1) {
                prefix.push(tok(j));
                j += 3;
            }
            let sc = root;
            // (`{self as sio, ..}`: the prefix itself under the alias)
            let mut add = |name: &[u8], a: &[u8], prefix: &[&[u8]]| {
                if name.first().is_some_and(|c| c.is_ascii_lowercase()) && a != b"self" {
                    let mut p = prefix.join(&b"::"[..]);
                    if name != b"self" {
                        p.extend_from_slice(b"::");
                        p.extend_from_slice(name);
                    }
                    alias.push((sc, a.to_vec(), p));
                }
            };
            if ident(j) {
                let name = tok(j);
                if is_sym(j + 1, b';') {
                    add(name, name, &prefix);
                } else if is_id(j + 1, b"as") && ident(j + 2) && is_sym(j + 3, b';') {
                    add(name, tok(j + 2), &prefix);
                }
            } else if is_sym(j, b'{') {
                j += 1;
                while j < toks.len() && !is_sym(j, b'}') {
                    if ident(j) && (is_sym(j + 1, b',') || is_sym(j + 1, b'}')) {
                        add(tok(j), tok(j), &prefix);
                        j += 1;
                    } else if ident(j) && is_id(j + 1, b"as") && ident(j + 2) {
                        add(tok(j), tok(j + 2), &prefix);
                        j += 3;
                    } else {
                        // (a nested tree or a path: not a module named here)
                        let mut d = 0;
                        while j < toks.len() && !(d == 0 && (is_sym(j, b',') || is_sym(j, b'}'))) {
                            if is_sym(j, b'{') {
                                d += 1;
                            } else if is_sym(j, b'}') {
                                d -= 1;
                            }
                            j += 1;
                        }
                    }
                    if is_sym(j, b',') {
                        j += 1;
                    }
                }
            }
        }
        k += 1;
    }
    alias.retain(|(c, a, _)| !mods.contains(&(*c, a.as_slice())) && a.as_slice() != b"self");
    if alias.is_empty() {
        return None;
    }
    // (`crate :: a ::`, not after `::` (a longer path's `crate`)): the span from `crate` to a, and its replacement.
    // Also the module itself at a `use` path's end, `use crate::io;` (flate2's zio.rs, whose `io::Error::new` then
    // names it), `use crate::io as x;` and `use crate::{io, ..}`'s plain `crate::io,` / `}`)
    let mut reps: Vec<(usize, usize, &[u8])> = vec![];
    for (k, root) in paths {
        if let Some((_, _, p)) = alias.iter().find(|(c, a, _)| *c == root && a.as_slice() == tok(k + 3)) {
            reps.push((toks[k].1, toks[k + 3].2, p.as_slice()));
        }
    }
    if reps.is_empty() {
        return None;
    }
    let edits: Vec<(usize, usize, usize)> = reps.iter().map(|&(start, end, text)| (start, end, text.len())).collect();
    if let Some(spans) = spans {
        spans.rewrite(edits.iter().copied());
    }
    let mut out = Vec::with_capacity(s.len() + reps.len() * 8);
    let (mut last, mut line, mut line_start, mut cum, mut scanned) = (0usize, 1u32, 0usize, 0i32, 0usize);
    for (a, b, p) in reps {
        out.extend_from_slice(&s[last..a]);
        advance_lines(&out, &mut scanned, &mut line, &mut line_start, &mut cum);
        out.extend_from_slice(p);
        scanned = out.len();
        cum += p.len() as i32 - (b - a) as i32;
        let col = out[line_start..].iter().filter(|&&x| (x & 0xC0) != 0x80).count() as u32;
        fix.push((line, col, cum));
        last = b;
    }
    out.extend_from_slice(&s[last..]);
    note_rewrite(s, &out, &edits);
    String::from_utf8(out).ok()
}

pub fn qualify_glob_variants(src: &str, fix: &mut Vec<(u32, u32, i32)>) -> Option<String> {
    qualify_glob_variants_with_spans(src, &[], fix, None)
}

pub(crate) fn qualify_glob_variants_with_spans(src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, spans: Option<&mut MacroSpans>) -> Option<String> {
    // (a glob, or a list through a type's name, `use Item::{Literal, Space};`: a module's list, `std::io::{..}`, has
    // a lowercase segment before it)
    let type_list = || match_indices_mm(src, "::{").any(|(i, _)| {
        let head = &src.as_bytes()[..i];
        let start = head.iter().rposition(|c| !(c.is_ascii_alphanumeric() || *c == b'_')).map_or(0, |p| p + 1);
        head.get(start).is_some_and(|c| c.is_ascii_uppercase())
    });
    // (the cheap tests first: most sources have neither)
    let glob = memchr::memmem::find(src.as_bytes(), b"::*").is_some();
    if !(glob || memchr::memmem::find(src.as_bytes(), b"::{").is_some()) || src.matches("enum").nth(1).is_none() || !glob && !type_list() {
        return None;
    }
    let s = src.as_bytes();
    let toks = tokenize_shared(s);
    let tok = |k: usize| -> &[u8] { &s[toks[k].1..toks[k].2] };
    let is_sym = |k: usize, c: u8| toks[k].0 == 1 && s[toks[k].1] == c && toks[k].2 == toks[k].1 + 1;
    let is_id = |k: usize, w: &[u8]| toks[k].0 == 0 && tok(k) == w;
    let colons = |k: usize| k + 1 < toks.len() && is_sym(k, b':') && is_sym(k + 1, b':') && toks[k].2 == toks[k + 1].1;
    let ident_start = |k: usize| {
        if k >= 2 && is_id(k - 2, b"r") && is_sym(k - 1, b'#')
            && toks[k - 2].2 == toks[k - 1].1 && toks[k - 1].2 == toks[k].1
        {
            k - 2
        } else {
            k
        }
    };
    let after_raw_prefix = |k: usize| {
        if k + 2 < toks.len() && ident_start(k + 2) == k { k + 2 } else { k }
    };
    // (each bracket's match, and the innermost `{` around each token)
    let mut close = vec![usize::MAX; toks.len()];
    let mut brace_of = vec![usize::MAX; toks.len()];
    let mut st: Vec<usize> = vec![];
    let mut brace = usize::MAX;
    let mut enums = Vec::new();
    let mut uses = Vec::new();
    for k in 0..toks.len() {
        brace_of[k] = brace;
        if toks[k].0 != 1 {
            if is_id(k, b"enum") {
                enums.push(k);
            } else if is_id(k, b"use") {
                uses.push(k);
            }
            continue;
        }
        match s[toks[k].1] {
            b'(' | b'[' => st.push(k),
            b'{' => {
                brace = k;
                st.push(k);
            }
            b')' | b']' | b'}' => {
                if let Some(o) = st.pop() {
                    close[o] = k;
                    brace = brace_of[o];
                }
            }
            _ => {}
        }
    }
    // (the enums' variants: a name at the body's top after `{`, `,` or an attribute's `]`)
    let mut variants: Vec<(&[u8], &[u8], usize, bool)> = vec![];
    let mut enum_decls = vec![];
    let mut enum_bodies: Vec<(usize, usize)> = vec![];
    for k in enums {
        if k + 2 >= toks.len() || toks[k + 1].0 != 0 {
            continue;
        }
        let Some(o) = (k + 2..toks.len()).find(|&q| is_sym(q, b'{') || is_sym(q, b';')).filter(|&q| is_sym(q, b'{')) else { continue };
        let c = close[o];
        if c == usize::MAX {
            continue;
        }
        enum_decls.push(k);
        enum_bodies.push((o, c));
        let mut q = o + 1;
        while q < c {
            if toks[q].0 == 0 && (is_sym(q - 1, b'{') || is_sym(q - 1, b',') || is_sym(q - 1, b']')) && !is_id(q, b"pub") {
                let unit = !is_sym(q + 1, b'(') && !is_sym(q + 1, b'{');
                variants.push((tok(k + 1), tok(q), k, unit));
            }
            q = if toks[q].0 == 1 && matches!(s[toks[q].1], b'(' | b'[' | b'{') && close[q] != usize::MAX { close[q] + 1 } else { q + 1 };
        }
    }
    // (the dependency crate, `pub mod serde_core { .. }` at the top of a workspace source, around each token: a
    // dependency's text comes out the same whatever its dependent and that dependent's other dependencies declare)
    let crate_of = |k: usize| -> usize {
        let mut o = brace_of[k];
        while o != usize::MAX && brace_of[o] != usize::MAX {
            o = brace_of[o];
        }
        let dep = o != usize::MAX && o >= 2 && is_id(o - 2, b"mod") && toks[o - 1].0 == 0
            && crates.iter().any(|c| c.as_bytes() == tok(o - 1));
        if dep { o } else { usize::MAX }
    };
    let shared = |v: &[u8], e: &[u8], decl: Option<usize>, at_tok: usize| {
        let target = |name: &[u8], at| decl.map_or(name == e, |d| at == d);
        let region = crate_of(at_tok);
        variants.iter().any(|&(name, variant, at, _)| variant == v && target(name, at))
            && variants.iter().any(|&(name, variant, at, _)| variant == v && !target(name, at) && (region == usize::MAX || crate_of(at) == region))
    };
    // (a `use path::E::*;`: its scope's `{`, the path up to the `*`, E, and its declaration for a module's glob)
    // (an explicit import of a shared variant, `use B::X;`, is one too, of that name only: hoisting moves it as well)
    // (and, for whether a name is shared, the enum's declaration where it is known: a module glob's, or a block's
    // `use self::E::*;` of the one E its module declares, `dense::BuildErrorKind` beside `onepass::BuildErrorKind`
    // (regex-automata), whose variants share names though the enums share theirs too)
    let mut globs: Vec<(usize, &[u8], &[u8], Option<usize>, Option<&[u8]>, Option<usize>)> = vec![];
    let mut unknown_glob_scopes = Vec::new();
    // (and a block's explicit imports, `use B::X;` / `use m::{X, Y as Z};`: (its `{`, the name), which shadow a glob's
    // name in that block and the blocks inside it)
    let mut explicit: Vec<(usize, &[u8])> = vec![];
    for k in uses {
        if k >= 1 && is_sym(k - 1, b'.') {
            continue;
        }
        let o = brace_of[k];
        if o == usize::MAX || close[o] == usize::MAX {
            continue;
        }
        let in_module = o >= 2 && is_id(o - 2, b"mod");
        let mut wildcard = false;
        let mut q = k + 1;
        while q < toks.len() && !is_sym(q, b';') {
            wildcard |= is_sym(q, b'*');
            if toks[q].0 == 0 && !is_id(q, b"self") && q + 1 < toks.len() && (is_sym(q + 1, b',') || is_sym(q + 1, b'}') || is_sym(q + 1, b';')) {
                explicit.push((o, tok(q)));
            }
            q += 1;
        }
        // (`seg::seg::*;`, with a leading `::` or not)
        let mut q = k + 1;
        if colons(q) {
            q += 2;
        }
        let start = q;
        let mut last: Option<usize> = None;
        while q + 2 < toks.len() && toks[q].0 == 0 && colons(q + 1) {
            last = Some(q);
            q += 3;
        }
        let direct = last.filter(|_| q + 1 < toks.len() && is_sym(q + 1, b';'));
        // (or a list, `use Item::{Literal, Space};` (chrono's strftime): each of its names as `use Item::Space;`)
        let list = last.filter(|_| q < toks.len() && is_sym(q, b'{') && close[q] != usize::MAX && close[q] + 1 < toks.len() && is_sym(close[q] + 1, b';'));
        let decl = if in_module {
            let decl = direct.filter(|&e| start == k + 1 && is_id(start, b"self") && e == start + 3 && is_sym(q, b'*'))
                .and_then(|e| {
                    let mut local = enum_decls.iter().copied().filter(|&d| brace_of[d] == o && tok(d + 1) == tok(e));
                    let decl = local.next()?;
                    local.next().is_none().then_some(decl)
                });
            if decl.is_none() {
                if wildcard {
                    unknown_glob_scopes.push(o);
                }
                continue;
            }
            decl
        } else {
            if wildcard {
                unknown_glob_scopes.push(o);
            }
            None
        };
        let Some(e) = direct.or(list) else { continue };
        let sdecl = decl.or_else(|| {
            if !(start == k + 1 && is_id(start, b"self") && e == start + 3) {
                return None;
            }
            let mut m = o;
            while m != usize::MAX && !(m >= 2 && is_id(m - 2, b"mod")) {
                m = brace_of[m];
            }
            let mut local = enum_decls.iter().copied().filter(|&d| brace_of[d] == m && tok(d + 1) == tok(e));
            let d = local.next()?;
            local.next().is_none().then_some(d)
        });
        if is_sym(q, b'*') {
            globs.push((o, &s[toks[start].1..toks[q - 1].2], tok(e), decl, None, sdecl));
        } else if list.is_some() {
            // (the list's own names, at its top: not a nested `B::{C}`'s, nor a `self` or a renaming `X as Y`)
            let mut d = 0;
            for r in q + 1..close[q] {
                if is_sym(r, b'{') {
                    d += 1;
                } else if is_sym(r, b'}') {
                    d -= 1;
                } else if d == 0 && toks[r].0 == 0 && !is_id(r, b"self") && (is_sym(r - 1, b'{') || is_sym(r - 1, b',')) && (is_sym(r + 1, b',') || is_sym(r + 1, b'}')) && shared(tok(r), tok(e), sdecl, o) {
                    globs.push((o, &s[toks[start].1..toks[q - 1].2], tok(e), decl, Some(tok(r)), sdecl));
                }
            }
        } else if toks[q].0 == 0 && shared(tok(q), tok(e), sdecl, o) {
            globs.push((o, &s[toks[start].1..toks[q - 1].2], tok(e), decl, Some(tok(q)), sdecl));
        }
    }
    if globs.is_empty() {
        return None;
    }
    // (an item `const X: u8 = 7;` / `fn X()` / `struct X` shadows a glob's name as an import does)
    for k in 1..toks.len() {
        if toks[k].0 == 0 && [&b"const"[..], b"static", b"fn", b"struct", b"enum", b"union", b"type", b"trait"].iter().any(|w| is_id(k - 1, w)) {
            let o = brace_of[k];
            if o != usize::MAX && close[o] != usize::MAX {
                explicit.push((o, tok(k)));
            }
        }
    }
    // (a generic item's own parameters, `fn f<X>(x: X) -> X { .. }`: from its name to the end of its body; and the
    // input of `stringify!` / `concat!`, which is text: (first token, last token, the name or None for any))
    let mut kept: Vec<(usize, usize, Option<&[u8]>)> = vec![];
    let mut macro_tokens = Vec::new();
    let mut item_macro_scopes = Vec::new();
    let local_matches = explicit.iter().any(|&(_, name)| name == b"matches")
        || (0..toks.len().saturating_sub(2)).any(|k| is_id(k, b"macro_rules") && is_sym(k + 1, b'!') && is_id(after_raw_prefix(k + 2), b"matches"));
    // (a module's body: only one inside the glob's block, not the module the glob itself is in)
    let mut inner_mods: Vec<(usize, usize)> = vec![];
    for k in 0..toks.len().saturating_sub(2) {
        if toks[k].0 == 0 && is_sym(k + 1, b'!') {
            let definition = is_id(k, b"macro_rules");
            let open = if definition { after_raw_prefix(k + 2) + 1 } else { k + 2 };
            if open < toks.len() && matches!(s[toks[open].1], b'(' | b'[' | b'{') && close[open] != usize::MAX {
                let start = ident_start(k);
                let qualified = start >= 2 && colons(start - 2);
                // An unshadowed `matches!` takes a Rust expression and pattern that see the glob.
                if !is_id(k, b"matches") || qualified || local_matches {
                    macro_tokens.push((open, close[open]));
                }
                let scope = brace_of[k];
                if !definition && scope != usize::MAX && scope >= 2 && is_id(scope - 2, b"mod") {
                    item_macro_scopes.push(scope);
                }
            }
        }
        if (is_id(k, b"stringify") || is_id(k, b"concat")) && is_sym(k + 1, b'!') && matches!(s[toks[k + 2].1], b'(' | b'[' | b'{') && close[k + 2] != usize::MAX {
            kept.push((k + 2, close[k + 2], None));
        }
        // (a `use` itself, `use self::B::{X as Y};`: its names are paths, not uses of the glob's)
        if is_id(k, b"use") && !(k >= 1 && is_sym(k - 1, b'.')) {
            if let Some(e) = (k + 1..toks.len()).find(|&q| is_sym(q, b';')) {
                kept.push((k, e, None));
            }
        }
        // (a module's body inside the block, `mod inner { .. }`: it sees none of the block's imports)
        if is_id(k, b"mod") && toks[k + 1].0 == 0 && is_sym(k + 2, b'{') && close[k + 2] != usize::MAX {
            inner_mods.push((k + 2, close[k + 2]));
        }
        if [&b"fn"[..], b"struct", b"enum", b"impl", b"trait", b"type"].iter().any(|w| is_id(k, w)) {
            let lt = if is_sym(k + 1, b'<') { k + 1 } else if toks[k + 1].0 == 0 && k + 2 < toks.len() && is_sym(k + 2, b'<') { k + 2 } else { continue };
            // (the generics' `>`, and the item's end: its body's `}` or its `;`)
            let (mut q, mut d) = (lt, 0i32);
            while q < toks.len() {
                if is_sym(q, b'<') {
                    d += 1;
                } else if is_sym(q, b'>') && !(q >= 1 && is_sym(q - 1, b'-')) {
                    d -= 1;
                    if d == 0 {
                        break;
                    }
                }
                q += 1;
            }
            let Some(end) = (q..toks.len()).find(|&e| is_sym(e, b'{') || is_sym(e, b';')) else { continue };
            let end = if is_sym(end, b'{') && close[end] != usize::MAX { close[end] } else { end };
            for g in lt + 1..q {
                if toks[g].0 == 0 && (is_sym(g - 1, b'<') || is_sym(g - 1, b',')) {
                    kept.push((k, end, Some(tok(g))));
                }
            }
        }
    }
    // (outer blocks first: an inner block's glob of the name wins)
    globs.sort_by_key(|g| std::cmp::Reverse(close[g.0] - g.0));
    let mut path_of: LMap<usize, &[u8]> = LMap::default();
    for &(o, path, e, decl, only, sdecl) in &globs {
        if decl.is_some() && item_macro_scopes.contains(&o) {
            continue;
        }
        let mut shorthand_names = Vec::new();
        if let Some(decl) = decl {
            for k in o + 1..close[o] {
                if toks[k].0 == 0 && variants.iter().any(|&(_, name, at, unit)| at == decl && name == tok(k) && unit) {
                    let mut first = k;
                    while first > o + 1 && (is_id(first - 1, b"ref") || is_id(first - 1, b"mut")) {
                        first -= 1;
                    }
                    if is_shorthand_field(&toks, s, first, k, true) {
                        shorthand_names.push(tok(k));
                    }
                }
            }
        }
        for k in o + 1..close[o] {
            if toks[k].0 != 0 || !s[toks[k].1].is_ascii_uppercase() || only.is_some_and(|n| n != tok(k)) {
                continue;
            }
            let unit_arm = if let Some(d) = decl {
                if !variants.iter().any(|&(_, name, at, unit)| at == d && name == tok(k) && unit) {
                    continue;
                }
                // A restricted module glob can also supply an unshared unit variant as a match arm.
                k + 2 < toks.len() && is_sym(k + 1, b'=') && is_sym(k + 2, b'>') && toks[k + 1].2 == toks[k + 2].1
            } else {
                false
            };
            if !unit_arm && !shared(tok(k), e, sdecl, o) {
                continue;
            }
            // (a name of its own: not after `::` / `.` nor before `::` / `:` / `!`, nor a definition)
            let start = ident_start(k);
            let after_path = start >= 2 && colons(start - 2);
            let def = start >= 1 && [&b"enum"[..], b"struct", b"fn", b"const", b"static", b"type", b"trait", b"mod", b"union"].iter().any(|w| is_id(start - 1, w));
            let next_colon = k + 1 < toks.len() && (is_sym(k + 1, b':') || is_sym(k + 1, b'!'));
            if after_path || def || next_colon || (start >= 1 && is_sym(start - 1, b'.')) || enum_bodies.iter().any(|&(a, b)| a < k && k < b) {
                continue;
            }
            if decl.is_some() {
                let type_position = matches!(tok(start - 1), b"dyn" | b"impl" | b"as" | b":" | b"<" | b"&" | b"+")
                    || (start >= 2 && is_sym(start - 2, b'-') && is_sym(start - 1, b'>'))
                    || (k + 1 < toks.len() && is_sym(k + 1, b'<'));
                if type_position || (toks[start].1 > 0 && s[toks[start].1 - 1] == b'\'')
                    || macro_tokens.iter().any(|&(a, b)| a < k && k < b)
                    || unknown_glob_scopes.iter().any(|&a| o <= a && a < k && k < close[a])
                    || shorthand_names.contains(&tok(k))
                {
                    continue;
                }
            }
            if kept.iter().any(|&(a, b, n)| a < k && k <= b && n.is_none_or(|n| n == tok(k))) || inner_mods.iter().any(|&(a, b)| o < a && a < k && k <= b) {
                path_of.remove(&k);
                continue;
            }
            // (an explicit import of the name in the glob's block or one inside it around k: that one's. For a list's
            // name, `use E::{X};`, which is such an import itself, a block inside its own: `{ const X: u8 = 7; X }`)
            if explicit.iter().any(|&(o2, n)| n == tok(k) && (o < o2 || only.is_none() && o == o2) && o2 < k && k < close[o2]) {
                path_of.remove(&k);
                continue;
            }
            if decl.is_some() && globs.iter().any(|&(scope, _, _, other, _, _)| {
                scope == o && other != decl && other.is_some_and(|d| variants.iter().any(|&(_, v, at, _)| v == tok(k) && at == d))
            }) {
                continue;
            }
            path_of.insert(k, path);
        }
    }
    if path_of.is_empty() {
        return None;
    }
    let mut at: Vec<(usize, &[u8])> = path_of.into_iter().map(|(token, path)| (toks[ident_start(token)].1, path)).collect();
    at.sort_by_key(|x| x.0);
    let edits: Vec<(usize, usize, usize)> = at.iter().map(|&(start, path)| (start, start, path.len())).collect();
    if let Some(spans) = spans {
        spans.rewrite(edits.iter().copied());
    }
    let mut out = Vec::with_capacity(s.len() + at.len() * 16);
    let (mut last, mut line, mut line_start, mut cum, mut scanned) = (0usize, 1u32, 0usize, 0i32, 0usize);
    for (p, path) in at {
        out.extend_from_slice(&s[last..p]);
        advance_lines(&out, &mut scanned, &mut line, &mut line_start, &mut cum);
        out.extend_from_slice(path);
        scanned = out.len();
        cum += path.len() as i32;
        let col = out[line_start..].iter().filter(|&&x| (x & 0xC0) != 0x80).count() as u32;
        fix.push((line, col, cum));
        last = p;
    }
    out.extend_from_slice(&s[last..]);
    note_rewrite(s, &out, &edits);
    String::from_utf8(out).ok()
}

/// `mod r#ref { .. }` / `crate::r#ref::Ref`: a module's raw name (a keyword's) as the plain name `__rmod_ref`, in each
/// place the source writes it, so module paths prefix it like any other (zerocopy's `mod r#ref;`, #374). The lines
/// stay as they are. None when no module has a raw name
pub fn rename_raw_mods(src: &str) -> Option<String> {
    rename_raw_mods_with_spans(src, None, false)
}

pub(crate) fn rename_raw_mods_with_spans(src: &str, spans: Option<&mut MacroSpans>, edition_2015: bool) -> Option<String> {
    let s = src.as_bytes();
    let toks = tokenize_shared(s);
    // (a raw name at k: `r`, `#` and the name, adjacent; its end and the name)
    let raw_at = |k: usize| -> Option<(usize, &[u8])> {
        let (r, h, n) = (toks.get(k)?, toks.get(k + 1)?, toks.get(k + 2)?);
        (r.0 == 0 && &s[r.1..r.2] == b"r" && h.0 == 1 && s[h.1] == b'#' && h.1 == r.2 && n.0 == 0 && n.1 == h.2).then(|| (n.2, &s[n.1..n.2]))
    };
    let mut names: Vec<&[u8]> = vec![];
    for k in 0..toks.len() {
        if toks[k].0 == 0 && &s[toks[k].1..toks[k].2] == b"mod" {
            if let Some((_, n)) = raw_at(k + 1) {
                if !names.contains(&n) {
                    names.push(n);
                }
            }
        }
    }
    if names.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(src.len() + 64);
    let mut last = 0;
    let mut edits = Vec::new();
    let mut k = 0;
    while k < toks.len() {
        // In 2015 a path segment can spell r#dyn as dyn. Keep the
        // contextual keyword in types such as &dyn Trait unchanged.
        let plain_dyn = edition_2015 && &s[toks[k].1..toks[k].2] == b"dyn"
            && (src[..toks[k].1].trim_end().ends_with("::") || src[toks[k].2..].trim_start().starts_with("::"));
        let name = if plain_dyn { Some((toks[k].2, &s[toks[k].1..toks[k].2])) } else { raw_at(k) };
        if let Some((end, n)) = name.filter(|(_, n)| names.contains(n)) {
            out.push_str(&src[last..toks[k].1]);
            let at = out.len();
            // (a keyword's raw name, `r#ref`, gets a name of its own: its plain spelling is no identifier. Any other is
            // the plain name, `r#foo` is `foo`, which the program may write too)
            if is_keyword(n) {
                out.push_str("__rmod_");
            }
            out.push_str(std::str::from_utf8(n).unwrap_or_default());
            edits.push((toks[k].1, end, out.len() - at));
            last = end;
            k += if plain_dyn { 1 } else { 3 };
            continue;
        }
        k += 1;
    }
    out.push_str(&src[last..]);
    note_rewrite(s, out.as_bytes(), &edits);
    if let Some(spans) = spans {
        spans.rewrite(edits);
    }
    Some(out)
}

/// Whether n is a keyword of Rust (strict, reserved or of an edition): a name that needs `r#` to be an identifier
pub(crate) fn is_keyword(n: &[u8]) -> bool {
    matches!(
        n,
        b"as" | b"break" | b"const" | b"continue" | b"crate" | b"else" | b"enum" | b"extern" | b"false" | b"fn" | b"for" | b"if"
            | b"impl" | b"in" | b"let" | b"loop" | b"match" | b"mod" | b"move" | b"mut" | b"pub" | b"ref" | b"return" | b"self"
            | b"Self" | b"static" | b"struct" | b"super" | b"trait" | b"true" | b"type" | b"unsafe" | b"use" | b"where" | b"while"
            | b"async" | b"await" | b"dyn" | b"abstract" | b"become" | b"box" | b"do" | b"final" | b"macro" | b"override" | b"priv"
            | b"typeof" | b"unsized" | b"virtual" | b"yield" | b"try" | b"gen"
    )
}

// The alias resolver needs the complete span of a raw name. Plain raw names
// share their lookup key with the equivalent spelling without the prefix.
/// (the tokens copied only from the first one to join: most texts have none, and their tokens are shared)
fn join_raw_alias_tokens(s: &[u8], tokens: &mut Arc<Vec<(u8, usize, usize)>>) -> LSet<usize> {
    let raw_at = |t: &[(u8, usize, usize)]| matches!(t, [r, hash, name, ..] if r.0 == 0 && r.2 == r.1 + 1 && s[r.1] == b'r'
        && hash.0 == 1 && s[hash.1] == b'#' && hash.1 == r.2 && name.0 == 0 && name.1 == hash.2);
    let mut unraw = LSet::default();
    let Some(first) = (0..tokens.len()).find(|&i| raw_at(&tokens[i..])) else {
        return unraw;
    };
    let tokens = Arc::make_mut(tokens);
    let (mut read, mut write) = (first, first);
    while read < tokens.len() {
        let token = tokens[read];
        if let [r, _, name, ..] = &tokens[read..] && raw_at(&tokens[read..]) {
            let start = if is_keyword(&s[name.1..name.2]) {
                r.1
            } else {
                unraw.insert(name.1);
                name.1
            };
            tokens[write] = (0, start, name.2);
            read += 3;
        } else {
            tokens[write] = token;
            read += 1;
        }
        write += 1;
    }
    tokens.truncate(write);
    unraw
}

thread_local! {
    /// The last large texts tokenized and their tokens (tokenize): the preparation's passes read the same text one
    /// after another, each tokenizing it again when the one before changed nothing
    static TOKENIZED: std::cell::RefCell<Vec<(Arc<[u8]>, Kept)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A kept text's tokens (TOKENIZED): worked out, or to be worked out when read from those of the text a rewrite made it
/// of (note_rewrite: the old text, its tokens, the edits), as the last pass of a stage's are not
enum Kept {
    Tokens(Arc<Vec<(u8, usize, usize)>>),
    Rewrite(Arc<[u8]>, Arc<Vec<(u8, usize, usize)>>, Vec<(usize, usize, usize)>),
}

impl Kept {
    /// The tokens of text (this entry's), worked out now if they are a rewrite's
    fn tokens(&mut self, text: &[u8]) -> Arc<Vec<(u8, usize, usize)>> {
        if let Kept::Rewrite(old, old_toks, edits) = self {
            *self = Kept::Tokens(Arc::new(retokenize(old, old_toks, text, edits)));
        }
        match self {
            Kept::Tokens(t) => t.clone(),
            Kept::Rewrite(..) => unreachable!(),
        }
    }
}

/// The smallest text whose tokens tokenize keeps, and how many it keeps
const TOKENIZED_MIN: usize = 1 << 13;
// A combined workspace input and the module sources used by the next
// passes can alternate. Retain a short working set per thread.
const TOKENIZED_KEEP: usize = 5;

/// The tokens of s: (kind, start, end), kind 0 an identifier, 1 a one-byte symbol, 2 a literal
pub fn tokenize(s: &[u8]) -> Vec<(u8, usize, usize)> {
    if s.len() < TOKENIZED_MIN {
        return tokenize_text(s);
    }
    Vec::clone(&tokenize_shared(s))
}

/// tokenize, the kept tokens of a large text shared, not copied (the preparation's passes, which read whole texts;
/// the session, which reads the front's)
pub fn tokenize_shared(s: &[u8]) -> Arc<Vec<(u8, usize, usize)>> {
    if s.len() < TOKENIZED_MIN {
        return Arc::new(tokenize_text(s));
    }
    let hit = TOKENIZED.with(|m| {
        let mut m = m.borrow_mut();
        let i = m.iter().position(|e| crate::key::same_bytes(&e.0, s))?;
        let mut e = m.remove(i);
        let toks = e.1.tokens(&e.0);
        m.push(e);
        Some(toks)
    });
    if let Some(toks) = hit {
        return toks;
    }
    if std::env::var_os("ZUSTC_TOK_LOG").is_some() {
        eprintln!("tok: read {} bytes ({:?})", s.len(), std::thread::current().name());
    }
    let toks = Arc::new(tokenize_text(s));
    keep_tokens(s, toks.clone());
    toks
}

/// Whether a pass that rewrites a text of this length lists its edits for note_rewrite (when no spans need them)
pub(crate) fn tracks_tokens(len: usize) -> bool {
    len >= TOKENIZED_MIN
}

/// Moves a rewrite's line, line start and column shift over the newlines of out[*scanned..] (each newline: the next
/// line, which starts after it, with no shift yet), and scanned to out's end: as reading it byte by byte does
fn advance_lines(out: &[u8], scanned: &mut usize, line: &mut u32, line_start: &mut usize, cum: &mut i32) {
    let tail = &out[*scanned..];
    if let Some(last) = tail.iter().rposition(|&b| b == b'\n') {
        *line += count_newlines(&tail[..=last]) as u32;
        *line_start = *scanned + last + 1;
        *cum = 0;
    }
    *scanned = out.len();
}

/// The first `\n` in s from i on, or s.len(): eight bytes at a time (a line comment's end)
fn newline_from(s: &[u8], mut i: usize) -> usize {
    const ONES: u64 = 0x0101_0101_0101_0101;
    const HIGH: u64 = 0x8080_8080_8080_8080;
    const NL: u64 = 0x0a0a_0a0a_0a0a_0a0a;
    let n = s.len();
    while i + 8 <= n {
        let w = u64::from_le_bytes([s[i], s[i + 1], s[i + 2], s[i + 3], s[i + 4], s[i + 5], s[i + 6], s[i + 7]]) ^ NL;
        // (a byte of w is zero where s has `\n`: the lowest such byte sets the lowest high bit)
        let z = w.wrapping_sub(ONES) & !w & HIGH;
        if z != 0 {
            return i + (z.trailing_zeros() / 8) as usize;
        }
        i += 8;
    }
    while i < n && s[i] != b'\n' {
        i += 1;
    }
    i
}

pub(crate) fn tokenize_text(s: &[u8]) -> Vec<(u8, usize, usize)> {
    tokenize_as(s, |t| t)
}

/// Tokenize directly into the compact positions retained by the IDE.
/// This is a single pass over each new document. Do not retain another
/// full-width token list in the compiler's thread-local token cache.
pub fn tokenize_compact(s: &[u8]) -> Vec<(u8, u32, u32)> {
    assert!(s.len() <= u32::MAX as usize);
    tokenize_as(s, |(k, a, b)| (k, a as u32, b as u32))
}

// Find identifier runs and single-byte tokens in 32-byte blocks.
// At the start of a block we are always between tokens. Strings,
// comments, lifetimes, and ambiguous prefixes use the scalar lexer with
// access to the entire remaining input, including the next block.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,bmi1,bmi2")]
unsafe fn tokenize_avx<T>(s: &[u8], out: &mut Vec<T>, convert: impl Fn((u8, usize, usize)) -> T) {
    use std::arch::x86_64::*;
    let mut i = 0;
    while i + 32 <= s.len() {
        // SAFETY: there are at least 32 bytes left. No alignment required.
        let x = unsafe { _mm256_loadu_si256(s.as_ptr().add(i).cast()) };
        // Map the start of each range to i8::MIN, then compare signed.
        let lower = _mm256_or_si256(x, _mm256_set1_epi8(32));
        let alpha = _mm256_cmpgt_epi8(_mm256_set1_epi8(i8::MIN + 26),
            _mm256_sub_epi8(lower, _mm256_set1_epi8((b'a' ^ 128) as i8)));
        let underscore = _mm256_cmpeq_epi8(x, _mm256_set1_epi8(b'_' as i8));
        // The sign bits of x include all non-ASCII bytes.
        let ids = _mm256_movemask_epi8(_mm256_or_si256(_mm256_or_si256(alpha, x), underscore)) as u32;
        let digits = _mm256_cmpgt_epi8(_mm256_set1_epi8(i8::MIN + 10),
            _mm256_sub_epi8(x, _mm256_set1_epi8((b'0' ^ 128) as i8)));
        let d = _mm256_movemask_epi8(digits) as u32;

        // Intersect low and high nibble classes. 1 = space, 2 = " ' /,
        // 4 = tab / newline / form feed / CR, 8 = b c, 16 = r, 32 = #.
        // A shuffle looks up the same table in each 128-bit half.
        let lo = _mm256_setr_epi8(
            1,0,26,40,0,0,0,2,0,4,4,0,4,4,0,2, 1,0,26,40,0,0,0,2,0,4,4,0,4,4,0,2);
        let hi = _mm256_setr_epi8(
            4,0,35,0,0,0,8,16,0,0,0,0,0,0,0,0, 4,0,35,0,0,0,8,16,0,0,0,0,0,0,0,0);
        let high = _mm256_and_si256(_mm256_srli_epi16::<4>(x), _mm256_set1_epi8(15));
        let classes = _mm256_and_si256(_mm256_shuffle_epi8(lo, x), _mm256_shuffle_epi8(hi, high));
        let spaces = _mm256_and_si256(classes, _mm256_set1_epi8(5));
        let non_space = _mm256_movemask_epi8(_mm256_cmpeq_epi8(spaces, _mm256_setzero_si256())) as u32;
        let special = _mm256_movemask_epi8(_mm256_cmpeq_epi8(classes, _mm256_set1_epi8(2))) as u32;
        let prefixes = _mm256_movemask_epi8(_mm256_cmpgt_epi8(classes, _mm256_set1_epi8(7))) as u32;
        // A possible literal prefix before a quote, r, # or the block end.
        let slow = special | (prefixes & (((prefixes | special) >> 1) | (1 << 31)));

        // A digit after a letter continues an identifier. Carry the bit
        // through the whole run of digits. Leading digits stay individual
        // symbols, even when immediately followed by an identifier.
        let words = ids | (d & !d.wrapping_add(d & (ids << 1)));
        let mut starts = non_space & !(words & (words << 1));
        // The final bit always terminates a run within the block.
        let ends = !(words & (words >> 1));
        let mut next = i + 32;
        // A literal or comment can consume several apparent starts.
        // Find the next slow token only when that set changes.
        let mut stop = (starts & slow).trailing_zeros();
        while starts != 0 {
            let bit = starts.trailing_zeros();
            let at = i + bit as usize;
            starts &= starts - 1;
            if bit == stop {
                let (end, tok) = lex_step(s, at);
                if let Some(t) = tok { out.push(convert(t)); }
                if end >= next {
                    next = end;
                    break;
                }
                starts &= u32::MAX << (end - i);
                stop = (starts & slow).trailing_zeros();
            } else {
                let mut end = at + 1 + (ends >> bit).trailing_zeros() as usize;
                let kind = ((!words >> bit) & 1) as u8;
                if end == next && kind == 0 {
                    while end < s.len() && is_ident_cont(s[end]) { end += 1; }
                    next = end;
                }
                out.push(convert((kind, at, end)));
            }
        }
        i = next;
    }
    while i < s.len() {
        let (next, tok) = lex_step(s, i);
        if let Some(t) = tok { out.push(convert(t)); }
        i = next;
    }
}

#[inline]
fn tokenize_as<T>(s: &[u8], convert: impl Fn((u8, usize, usize)) -> T) -> Vec<T> {
    // Expanded text often exceeds one token per four bytes. A little
    // room avoids doubling and copying large token vectors.
    let mut out = Vec::with_capacity(s.len() / 16 * 5 + 8);
    extend_tokens(s, &mut out, convert);
    out
}

/// Append a replacement's tokens at their final offsets, without
/// allocating or caching a separate vector for each macro invocation.
pub(crate) fn append_tokens(s: &[u8], start: usize, out: &mut Vec<(u8, usize, usize)>) {
    extend_tokens(s, out, |(kind, a, b)| (kind, start + a, start + b));
}

#[inline]
fn extend_tokens<T>(s: &[u8], toks: &mut Vec<T>, convert: impl Fn((u8, usize, usize)) -> T) {
    let n = s.len();
    #[cfg(target_arch = "x86_64")]
    if n >= 128 && std::is_x86_feature_detected!("avx2")
        && std::is_x86_feature_detected!("bmi1") && std::is_x86_feature_detected!("bmi2")
    {
        // SAFETY: the features required by tokenize_avx were detected.
        return unsafe { tokenize_avx(s, toks, convert) };
    }
    // (種類, 開始, 終了): 0 = 識別子, 1 = 記号 1 文字, 2 = リテラル
    let mut i = 0;
    while i < n {
        let (next, tok) = lex_step(s, i);
        if let Some(t) = tok {
            toks.push(convert(t));
        }
        i = next;
    }
}

/// Is the byte at this offset the start of a token, with no
/// unterminated string or comment crossing into it? Use the actual
/// source for lookahead, including the bytes past the boundary.
pub(crate) fn starts_token(s: &[u8], at: usize) -> bool {
    starts_token_after(s, at, |_| true)
}

/// Validate the prefix during the same scan that checks its boundary.
/// A literal or block comment can swallow the start of the next module.
pub(crate) fn starts_token_after(s: &[u8], at: usize, accept: impl Fn((u8, usize, usize)) -> bool) -> bool {
    if at >= s.len() { return false; }
    let mut i = 0;
    while i < at {
        let (next, token) = lex_step(s, i);
        if let Some(t) = token && !accept(t) { return false; }
        i = next;
    }
    i == at && lex_step(s, i).1.is_some()
}

/// One step of tokenize_text at i (i < s.len(), where a token, a run of whitespace or a comment may start): where the
/// next step starts, and the token read, which starts at i. What it reads is s[i..], never a byte before i, and no
/// further than the token's end and RELEX_LOOK bytes after it (see token_reach), or the whitespace's or comment's end
#[inline(always)]
fn lex_step(s: &[u8], mut i: usize) -> (usize, Option<(u8, usize, usize)>) {
    let n = s.len();
    let c = s[i];
    let class = BYTE_CLASS[c as usize];
    // Only quotes and slash need lookahead among punctuation.
    if class == SYMBOL {
        return (i + 1, Some((1, i, i + 1)));
    }
    if class == SPACE {
        i += 1;
        while i < n && BYTE_CLASS[s[i] as usize] == SPACE { i += 1; }
        return (i, None);
    }
    if (class == LITERAL || c == b'"') && let Some(end) = string_lit(s, i) {
        return (end, Some((2, i, end)));
    }
    if matches!(class, IDENT | LITERAL) {
        let st = i;
        i += 1;
        while i < n && is_ident_cont(s[i]) {
            i += 1;
        }
        return (i, Some((0, st, i)));
    }
    if c == b'/' && i + 1 < n && s[i + 1] == b'/' {
        return (newline_from(s, i), None);
    }
    if c == b'/' && i + 1 < n && s[i + 1] == b'*' {
        let mut d = 0;
        while i < n {
            if s[i] == b'/' && i + 1 < n && s[i + 1] == b'*' {
                d += 1;
                i += 2;
            } else if s[i] == b'*' && i + 1 < n && s[i + 1] == b'/' {
                d -= 1;
                i += 2;
                if d == 0 {
                    break;
                }
            } else {
                i += 1;
            }
        }
        return (i, None);
    }
    if c == b'\'' {
        // 文字リテラル (ライフタイムは識別子の続きとして読む)
        let st = i;
        if i + 1 < n && s[i + 1] == b'\\' {
            i += 2;
            while i < n && s[i] != b'\'' {
                i += 1;
            }
            i += 1;
            return (i, Some((2, st, i.min(n))));
        }
        let l = utf8_len(s.get(i + 1).copied().unwrap_or(0));
        if i + 1 + l < n && s[i + 1 + l] == b'\'' {
            i += 2 + l;
            return (i, Some((2, st, i)));
        }
        return (i + 1, None);
    }
    (i + 1, Some((1, i, i + 1)))
}

/// How far past a token's end reading it (and what tokenize_text read since the token before) may have looked
/// (token_reach): an identifier's or a `/`'s next byte, a lifetime's quote's few, with room to spare
const RELEX_LOOK: usize = 8;

/// The end of what reading token t of s looked at, but for RELEX_LOOK: its end, or for `r` / `br` / `cr` before `#`s
/// (a raw string's prefix, string_lit tried), past the `#`s and the byte after them
fn token_reach(s: &[u8], t: (u8, usize, usize)) -> usize {
    let mut end = t.2;
    if t.0 == 0 && s.get(end) == Some(&b'#') && matches!(&s[t.1..t.2], b"r" | b"br" | b"cr") {
        while end < s.len() && s[end] == b'#' {
            end += 1;
        }
        end += 1;
    }
    end
}

/// s.partition_point(pred), searched from s's start a doubling step at a time: where it is near the start (the next
/// edit's tokens, a few after the last), reading what is there, not halves of the whole (a cache miss each)
fn gallop_partition<T>(s: &[T], pred: impl Fn(&T) -> bool) -> usize {
    // (pred holds for s[..lo]; then fails at s[lo + step - 1], or s ends before it)
    let (mut lo, mut step) = (0, 1);
    while lo + step <= s.len() && pred(&s[lo + step - 1]) {
        lo += step;
        step *= 2;
    }
    let hi = (lo + step).min(s.len());
    lo + s[lo..hi].partition_point(pred)
}

/// tokenize_text(new), from the tokens of old (old_toks: tokenize_text(old)), which edits (ascending, apart: (start,
/// end, length in new) of old's ranges) rewrite to new: old's tokens, moved, but near an edit, where new is read again
/// from an earlier token's end until a token of it starts where one of old's does, past the edits before it, with what
/// follows read alike in both texts (lex_step reads nothing before where it starts)
fn retokenize(old: &[u8], old_toks: &[(u8, usize, usize)], new: &[u8], edits: &[(usize, usize, usize)]) -> Vec<(u8, usize, usize)> {
    let n = new.len();
    let mut out: Vec<(u8, usize, usize)> = Vec::with_capacity(old_toks.len() + old_toks.len() / 16 + 8);
    // (the next edit not passed, and new - old for the positions between the one before it and it)
    let mut ei = 0;
    let mut delta: isize = 0;
    // (the next old token, and where reading new goes on)
    let mut oi = 0;
    let mut i = 0;
    // (an old token is read the same in new when what it reached ends RELEX_LOOK before the next edit)
    let kept = |t: (u8, usize, usize), ei: usize| edits.get(ei).is_none_or(|e| token_reach(old, t) + RELEX_LOOK <= e.0);
    loop {
        // (the old tokens kept, from oi: those that end RELEX_LOOK before the edit (their ends ascend), but a raw
        // string's prefix that the `#`s ending them follow, and those `#`s: it reached past them. (A prefix before
        // other tokens reached less far than they end))
        let mut end = match edits.get(ei) {
            None => old_toks.len(),
            Some(e) => oi + gallop_partition(&old_toks[oi..], |t| t.2 + RELEX_LOOK <= e.0),
        };
        let mut j = end;
        while j > oi && old_toks[j - 1].0 == 1 && old[old_toks[j - 1].1] == b'#' && (j == end || old_toks[j].1 == old_toks[j - 1].2) {
            j -= 1;
        }
        if j > oi && !kept(old_toks[j - 1], ei) {
            end = j - 1;
        }
        if end > oi {
            let d = delta as usize;
            if d == 0 {
                out.extend_from_slice(&old_toks[oi..end]);
            } else {
                out.extend(old_toks[oi..end].iter().map(|&(k, a, b)| (k, a.wrapping_add(d), b.wrapping_add(d))));
            }
            i = old_toks[end - 1].2.wrapping_add(d);
            oi = end;
        }
        if ei == edits.len() {
            // (the rest of old's tokens, all moved: no edit after them)
            debug_assert_eq!(oi, old_toks.len());
            break;
        }
        let mut synced = false;
        while i < n {
            let (next, tok) = lex_step(new, i);
            if let Some(t) = tok {
                // (the edits that end where t starts or before)
                while let Some(&(a, b, len)) = edits.get(ei) {
                    if (a as isize + delta) as usize + len > t.1 {
                        break;
                    }
                    delta += len as isize - (b - a) as isize;
                    ei += 1;
                }
                if edits.get(ei).is_none_or(|e| t.1 < (e.0 as isize + delta) as usize) {
                    let at = (t.1 as isize - delta) as usize;
                    while oi < old_toks.len() && old_toks[oi].1 < at {
                        oi += 1;
                    }
                    if oi < old_toks.len() && old_toks[oi].1 == at && kept(old_toks[oi], ei) {
                        synced = true;
                        break;
                    }
                }
                out.push(t);
            }
            i = next;
        }
        if !synced {
            break;
        }
    }
    out
}

/// Whether edits (old ranges, see retokenize) rewrite old to new: in order and apart, and what is between them the
/// same in both
fn edits_rewrite(old: &[u8], new: &[u8], edits: &[(usize, usize, usize)]) -> bool {
    let (mut last, mut at) = (0usize, 0usize);
    for &(a, b, len) in edits {
        if a < last || b < a || b > old.len() || at + (a - last) + len > new.len() || old[last..a] != new[at..at + (a - last)] {
            return false;
        }
        at += a - last + len;
        last = b;
    }
    new.len() - at == old.len() - last && old[last..] == new[at..]
}

/// A rewrite of a large text by a preparation pass (old to new by edits, see retokenize): when old's tokens are kept
/// (tokenize), new's, worked out from them, are kept too, for the next pass that reads new
#[track_caller]
pub(crate) fn note_rewrite(old: &[u8], new: &[u8], edits: &[(usize, usize, usize)]) {
    if new.len() < TOKENIZED_MIN || old.len() < TOKENIZED_MIN {
        return;
    }
    // (old's text and tokens (worked out now if they are a rewrite's): new's are worked out from them when read)
    let from = TOKENIZED.with(|m| {
        let mut m = m.borrow_mut();
        let (text, kept) = m.iter_mut().rev().find(|e| &*e.0 == old)?;
        if !edits_rewrite(old, new, edits) { return None; }
        // Hoisting can append several batches of items, then a final newline.
        // Compose appends with a pending rewrite instead of materializing the
        // intermediate token stream for the entire crate at each boundary.
        if let [(a, _, len)] = edits && *a == old.len()
            && let Kept::Rewrite(base, tokens, prior) = kept
        {
            let mut combined = prior.clone();
            let end = base.len();
            if let Some((_, last, size)) = combined.last_mut() && *last == end {
                *size += len;
            } else {
                combined.push((end, end, *len));
            }
            debug_assert!(edits_rewrite(base, new, &combined));
            return Some(Kept::Rewrite(base.clone(), tokens.clone(), combined));
        }
        let tokens = kept.tokens(text);
        Some(if edits.is_empty() { Kept::Tokens(tokens) } else { Kept::Rewrite(text.clone(), tokens, edits.to_vec()) })
    });
    let Some(mut kept) = from else {
        if std::env::var_os("ZUSTC_TOK_LOG").is_some() {
            eprintln!("tok: no rewrite of {} bytes to {} ({} edits{}, {})", old.len(), new.len(), edits.len(),
                if edits_rewrite(old, new, edits) { "" } else { ", which do not rewrite it" }, std::panic::Location::caller());
        }
        return;
    };
    if std::env::var_os("ZUSTC_TOK_LOG").is_some() {
        eprintln!("tok: {} bytes to {} by {} edits ({})", old.len(), new.len(), edits.len(), std::panic::Location::caller());
    }
    if std::env::var_os("ZUSTC_TOK_VERIFY").is_some() && *kept.tokens(new) != tokenize_text(new) {
        panic!("internal: the tokens worked out from a rewrite's edits ({}) are not the text's", edits.len());
    }
    keep(new, kept);
}

/// The kept tokens of a large text, if this thread has them (to hand to another thread: keep_tokens_of)
pub(crate) fn kept_tokens(s: &[u8]) -> Option<Arc<Vec<(u8, usize, usize)>>> {
    if s.len() < TOKENIZED_MIN {
        return None;
    }
    TOKENIZED.with(|m| m.borrow_mut().iter_mut().find(|e| crate::key::same_bytes(&e.0, s)).map(|(text, kept)| kept.tokens(text)))
}

/// Keeps another thread's tokens of s (kept_tokens) for this thread's tokenize. In debug builds, checked
pub(crate) fn keep_tokens_of(s: &[u8], toks: Arc<Vec<(u8, usize, usize)>>) {
    debug_assert!(*toks == tokenize_text(s));
    if s.len() >= TOKENIZED_MIN {
        keep_tokens(s, toks);
    }
}

/// Keeps the tokens of a large text (tokenize), the oldest kept dropped
fn keep_tokens(s: &[u8], toks: Arc<Vec<(u8, usize, usize)>>) {
    keep(s, Kept::Tokens(toks));
}

fn keep(s: &[u8], kept: Kept) {
    TOKENIZED.with(|m| {
        let mut m = m.borrow_mut();
        if let Some(i) = m.iter().position(|e| crate::key::same_bytes(&e.0, s)) {
            m.remove(i);
        }
        if m.len() >= TOKENIZED_KEEP {
            m.remove(0);
        }
        m.push((Arc::from(s), kept));
    });
}

/// The name a prelude item defines, from its identifiers (`idents`, ranges of src): a fn's, struct's, enum's, static's or
/// const's (an associated const's too), or a type alias's (`normal`: an item not in an impl or trait), without the
/// `__core_` of a core-only item. A member of an impl of a radix or exponent fmt trait (`impl LowerHex for u8`; header:
/// its impl's identifiers) is looked up by the trait's name, which a program that uses the impls names, not by `fmt`,
/// which every program that formats needs. (Here, not in prelude.rs: build.rs works the names out ahead of time)
pub fn prelude_item_name<'a>(src: &'a str, idents: &[(u32, u32)], normal: bool, header: Option<&[(u32, u32)]>) -> Option<&'a str> {
    if let Some(h) = header {
        let mut hw = h.iter().map(|&(a, b)| &src[a as usize..b as usize]);
        if let (Some("impl"), Some(t), Some("for")) = (hw.next(), hw.next(), hw.next()) {
            if matches!(t, "Binary" | "Octal" | "LowerHex" | "UpperHex" | "LowerExp" | "UpperExp") {
                return Some(t);
            }
        }
    }
    let mut ids = idents.iter().map(|&(a, b)| &src[a as usize..b as usize]);
    ids.find(|w| matches!(*w, "fn" | "struct" | "enum" | "static" | "const") || (normal && *w == "type"))?;
    let mut n = ids.next()?;
    // (`const fn f`: f; `static mut X`: X, not `mut`, which almost every program names;
    // `const unsafe fn f`: f, not `unsafe`, which the runtime names, so the item would be in every program)
    if matches!(n, "unsafe" | "async" | "extern") {
        ids.find(|w| *w == "fn")?;
        n = ids.next()?;
    } else if n == "fn" || n == "mut" {
        n = ids.next()?;
    }
    Some(n.strip_prefix("__core_").unwrap_or(n))
}

/// What a proc macro's expansion starts with (crate::pm): a comment, so the preprocessing knows that a line holds one
pub const PM_MARK: &str = "/*zust:pm*/";
/// Trait names visible at the original location of a lifted item.
pub const HOIST_TRAIT_SCOPE: &str = "/*zust:trait-scope=";

pub(crate) fn hoist_trait_scope(item: &str) -> Option<(&str, usize)> {
    let names = item.strip_prefix(HOIST_TRAIT_SCOPE)?.split_once("*/")?.0;
    Some((names, HOIST_TRAIT_SCOPE.len() + names.len() + 2))
}

/// Whether this process expanded a proc macro (crate::pm::expand): only then can a text hold PM_MARK
pub static PM_EXPANDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 関数の本体の中に書いたアイテム (`fn helper() {..}` / `struct` / `enum` / `const` / `use`) をファイルの末尾へ移す。
/// 元の場所は空白にして (改行は残す)、後ろの行番号を変えない
pub fn hoist_nested_items(src: &str) -> Option<String> {
    let (body, moves) = hoist_nested_items_parts(src)?;
    if moves.is_empty() {
        return Some(body);
    }
    let mut out = body.into_bytes();
    for (_, t) in &moves {
        out.push(b'\n');
        out.extend_from_slice(t.as_bytes());
    }
    out.push(b'\n');
    String::from_utf8(out).ok()
}

/// What an item that hoist_parts_at may move starts with, by its first letter: the qualified fns, impls and traits
/// too (`unsafe fn`, `async fn` / `async unsafe fn`, `unsafe impl`)
fn hoist_kws(c: u8) -> &'static [&'static str] {
    match c {
        b'f' => &["fn "],
        b's' => &["struct ", "static "],
        b'e' => &["enum ", "extern "],
        b'u' => &["use ", "union ", "unsafe extern ", "unsafe fn ", "unsafe impl", "unsafe trait "],
        b'c' => &["const "],
        b'm' => &["mod "],
        b't' => &["trait ", "type "],
        b'i' => &["impl"],
        b'p' => &["pub fn ", "pub struct ", "pub enum ", "pub const ", "pub static ", "pub trait ", "pub type ", "pub(crate) "],
        b'a' => &["async "],
        _ => &[],
    }
}

/// Whether an item's keyword (hoist_kws) starts a line's rest t, after attributes on the same line too:
/// `#[inline] fn f() {}`, `#[derive(Debug)] struct S;`
#[inline]
fn starts_item(t: &str) -> bool {
    match t.as_bytes().first() {
        Some(b'#') => attributed_item(t),
        Some(&c) => hoist_kws(c).iter().any(|k| t.starts_with(k)),
        None => false,
    }
}

/// starts_item of a rest that starts with an attribute
fn attributed_item(mut t: &str) -> bool {
    while let Some(rest) = t.strip_prefix('#').and_then(|rest| rest.trim_start_matches([' ', '\t']).strip_prefix('[')) {
        let Some(end) = rest.find(']') else { return false };
        // (an attribute with a string or brackets in it (`#[doc = "]"]`) is not followed: taken as an item, the
        // full preparation decides)
        if rest[..end].contains(['"', '[', '\'']) {
            return true;
        }
        t = rest[end + 1..].trim_start_matches([' ', '\t']);
    }
    t.as_bytes().first().is_some_and(|&c| hoist_kws(c).iter().any(|k| t.starts_with(k)))
}

/// An item keyword right after a brace or a `;` on a line (`f({ fn inner() {} })`), which hoist_parts_at's quick
/// check looks for besides indented ones. A text check: it also answers yes for a comment, a string or a one-line impl
/// (`impl T for u8 { fn f() {} }`), which only costs the tokenizing that check would skip
pub fn has_inline_item(src: &str) -> bool {
    // (the keywords hoist_parts_at looks for)
    let b = src.as_bytes();
    let at = |i: usize| -> bool {
        // (most of these end a line: a look at the next byte decides them)
        let mut j = i + 1;
        while j < b.len() && (b[j] == b' ' || b[j] == b'\t') {
            j += 1;
        }
        if j >= b.len() || !(b[j].is_ascii_lowercase() || b[j] == b'#') {
            return false;
        }
        starts_item(&src[j..])
    };
    // (each of the three looked for alone: str::find of an ASCII char is a memchr)
    for c in ['{', ';', '}'] {
        let mut from = 0;
        while let Some(k) = src[from..].find(c) {
            if at(from + k) {
                return true;
            }
            from += k + 1;
        }
    }
    false
}

/// hoist_nested_items を、(元の場所を空白にした本文 (長さと改行は入力と同じ。名前を変えたときは改行だけ同じ),
/// 移したアイテム (本文での開始位置, テキスト) の列) で返す。末尾に `\n` + テキストを順に並べ、最後に `\n` を付けたものが
/// hoist_nested_items の結果 (列が空なら本文だけ)
pub fn hoist_nested_items_parts(src: &str) -> Option<(String, Vec<(usize, String)>)> {
    hoist_nested_items_parts_with_spans(src, None)
}

pub(crate) fn hoist_nested_items_parts_with_spans(src: &str, spans: Option<&mut MacroSpans>) -> Option<(String, Vec<(usize, String)>)> {
    hoist_parts_at(src, 0, None, &[], spans, None, None)
}

/// hoist_nested_items_parts_with_spans for a text of crates (their names; the items are `name__item` after the
/// modules' flattening): an item moved out of a crate's item is named from where it is written (stable_hoist_names)
/// (cols: where the columns its renames shift are noted)
pub(crate) fn hoist_nested_items_parts_in(src: &str, crates: &[String], spans: Option<&mut MacroSpans>, cols: Option<&mut HoistColumns>) -> Option<(String, Vec<(usize, String)>)> {
    hoist_parts_at(src, 0, None, crates, spans, None, cols)
}

/// The columns the hoist's renames shift (hoist_parts_at), for the errors and the panics on their lines: added to the
/// shifts the passes before it made (prep_full's fix), by the lines the text was written on
pub(crate) struct HoistColumns<'a> {
    pub(crate) fix: &'a mut Vec<(u32, u32, i32)>,
    /// The line written of a line of the text (both 1-based), None where its columns are not the line's
    pub(crate) line_of: &'a dyn Fn(u32) -> Option<u32>,
}

impl HoistColumns<'_> {
    /// The edits of old into new (their start and end in old, and the new length, in order; none has a newline)
    fn note(&mut self, old: &[u8], new: &[u8], edits: &[(usize, usize, usize)]) {
        // (each line's edits: where each ends, in the old text's characters from the line's start, and how many more
        // characters it leaves)
        let mut lines: Vec<(u32, Vec<(u32, i32)>)> = vec![];
        let (mut line, mut scanned) = (1u32, 0usize);
        let (mut at, mut chars) = (0usize, 0u32);
        let count = |t: &[u8]| t.iter().filter(|&&c| c & 0xC0 != 0x80).count();
        // (how much longer the edits so far have made the text)
        let mut grown = 0isize;
        for &(a, b, n) in edits {
            let start = a.wrapping_add_signed(grown);
            grown += n as isize - (b - a) as isize;
            if let Some(last) = memchr::memrchr(b'\n', &old[scanned..a]) {
                line += count_newlines(&old[scanned..=scanned + last]) as u32;
                (at, chars) = (scanned + last + 1, 0);
            }
            scanned = a;
            chars += count(&old[at..b]) as u32;
            at = b;
            let more = count(&new[start..start + n]) as i32 - count(&old[a..b]) as i32;
            if more == 0 {
                continue;
            }
            match lines.last_mut() {
                Some((l, e)) if *l == line => e.push((chars, more)),
                _ => lines.push((line, vec![(chars, more)])),
            }
        }
        let mut changed: LMap<u32, Vec<(u32, i32)>> = LMap::default();
        for (l, e) in lines {
            if let Some(l) = (self.line_of)(l) {
                changed.entry(l).or_insert(e);
            }
        }
        if changed.is_empty() {
            return;
        }
        // (the line's shifts so far, moved by the edits before them: at each place, the sum of both)
        let mut before: LMap<u32, Vec<(u32, i32)>> = LMap::default();
        self.fix.retain(|&(l, c, sum)| {
            let keeps = !changed.contains_key(&l);
            if !keeps {
                before.entry(l).or_default().push((c, sum));
            }
            keeps
        });
        for (l, edits) in changed {
            let had = before.remove(&l).unwrap_or_default();
            let (mut had, mut edits) = (had.into_iter().peekable(), edits.into_iter().peekable());
            let (mut shifted, mut added) = (0i32, 0i32);
            loop {
                let at = match (had.peek(), edits.peek()) {
                    (Some(&(c, sum)), e) if e.is_none_or(|e| c < e.0) => {
                        shifted = sum;
                        had.next();
                        c
                    }
                    (_, Some(&(c, more))) => {
                        added += more;
                        edits.next();
                        c
                    }
                    _ => break,
                };
                self.fix.push((l, (at as i32 + added).max(0) as u32, shifted + added));
            }
        }
        self.fix.sort_by_key(|f| f.0);
    }
}

/// hoist_nested_items_parts_in of body, for a body whose text before tail (its prefix) is one the hoist moved all
/// its items out of, and which ends there with an item's `}` or `;` (prep_after_flattening's layers: the last layer's
/// text, then the items it moved): the hoist of the text from tail on, with what the prefix adds to its reads of the
/// whole (HoistPrefix). It moves and renames nothing in the prefix, which has no item to move and is outside every
/// block a rename is in. ZUSTC_HOIST_TAIL_OFF: the hoist of the whole body; ZUSTC_HOIST_TAIL_VERIFY: both, checked
pub(crate) fn hoist_tail_parts_in(
    body: &str, tail: usize, crates: &[String], mut spans: Option<&mut MacroSpans>, cols: &mut HoistColumns,
) -> Option<(String, Vec<(usize, String)>)> {
    let whole = |spans: Option<&mut MacroSpans>, cols: Option<&mut HoistColumns>| hoist_nested_items_parts_in(body, crates, spans, cols);
    if std::env::var_os("ZUSTC_HOIST_TAIL_OFF").is_some() || tail == 0 || tail >= body.len() || body.as_bytes()[tail] != b'\n' {
        return whole(spans, Some(cols));
    }
    let prefix = &body[..tail];
    let ptoks = tokenize_shared(prefix.as_bytes());
    // (the prefix ends with an item: its last token a `}` / `;`, past it only whitespace. A rewrite's prefix and tail
    // tokens are then the whole text's, and the head of the first item in the tail starts in the tail)
    let ends_item = ptoks.last().is_some_and(|t| t.0 == 1 && matches!(prefix.as_bytes()[t.1], b'}' | b';')
        && prefix.as_bytes()[t.2..].iter().all(u8::is_ascii_whitespace));
    if !ends_item {
        return whole(spans, Some(cols));
    }
    let expected = std::env::var_os("ZUSTC_HOIST_TAIL_VERIFY").is_some().then(|| {
        let mut spans = spans.as_deref().cloned();
        (whole(spans.as_mut(), None), spans)
    });
    // (the tail's first line is the prefix's last)
    let lines_before = count_newlines(prefix.as_bytes()) as u32;
    let line_of = |line: u32| (cols.line_of)(line + lines_before);
    let mut tail_cols = HoistColumns { fix: cols.fix, line_of: &line_of };
    let hp = HoistPrefix::new(prefix, ptoks.clone());
    let r = hoist_parts_at(&body[tail..], 0, None, crates, None, Some(&hp), Some(&mut tail_cols));
    let r = r.map(|(text, parts)| {
        let mut out = String::with_capacity(tail + text.len());
        out.push_str(prefix);
        out.push_str(&text);
        // (the tokens of the whole: the prefix's, then those of the tail's text, which its rewrites kept)
        if tracks_tokens(out.len()) {
            let ttoks = tokenize_shared(text.as_bytes());
            let mut toks = Vec::with_capacity(ptoks.len() + ttoks.len());
            toks.extend_from_slice(&ptoks);
            toks.extend(ttoks.iter().map(|&(k, a, b)| (k, a + tail, b + tail)));
            if std::env::var_os("ZUSTC_TOK_VERIFY").is_some() && toks != tokenize_text(out.as_bytes()) {
                panic!("internal: the tokens of a hoisted tail and its prefix are not the whole text's");
            }
            keep_tokens_of(out.as_bytes(), Arc::new(toks));
        }
        (out, parts.into_iter().map(|(at, item)| (at + tail, item)).collect::<Vec<_>>())
    });
    if let Some(spans) = spans.as_deref_mut() {
        for edits in hp.edits.take() {
            spans.rewrite(edits.into_iter().map(|(a, b, n)| (a + tail, b + tail, n)).collect::<Vec<_>>());
        }
    }
    if let Some((r0, s0)) = expected {
        assert!(r == r0 && spans.as_deref() == s0.as_ref(), "internal: the hoist of a body's tail is not the whole body's");
    }
    r
}

/// What a prefix adds to hoist_parts_at's reads of a whole text (hoist_tail_parts_in): its items' names at the top,
/// the identifiers a new name could capture, the members its impls and traits declare, and its enums' variants. The
/// edits the hoist made of the tail, for the spans
pub(crate) struct HoistPrefix<'a> {
    s: &'a [u8],
    toks: Arc<Vec<(u8, usize, usize)>>,
    top: LSet<&'a [u8]>,
    existing: std::cell::OnceCell<LSet<&'a [u8]>>,
    members: std::cell::OnceCell<LSet<&'a [u8]>>,
    variants: std::cell::OnceCell<LSet<(&'a [u8], &'a [u8])>>,
    edits: std::cell::RefCell<Vec<Vec<(usize, usize, usize)>>>,
}

impl<'a> HoistPrefix<'a> {
    fn new(prefix: &'a str, toks: Arc<Vec<(u8, usize, usize)>>) -> Self {
        let s = prefix.as_bytes();
        let top = hoist_top_names(s, &toks);
        HoistPrefix { s, toks, top, existing: Default::default(), members: Default::default(), variants: Default::default(), edits: Default::default() }
    }

    fn text(&self) -> &str {
        // (a prefix of a str's, ending at a char boundary)
        std::str::from_utf8(self.s).unwrap_or("")
    }

    fn tok(&self, k: usize) -> &'a [u8] {
        let s: &'a [u8] = self.s;
        &s[self.toks[k].1..self.toks[k].2]
    }

    /// (as hoist_parts_at's existing_names)
    fn existing(&self) -> &LSet<&'a [u8]> {
        self.existing.get_or_init(|| (0..self.toks.len()).filter(|&k| self.toks[k].0 == 0).map(|k| self.tok(k))
            .filter(|w| w.last().is_some_and(|c| c.is_ascii_digit() || *c == b'_') && w.windows(3).any(|x| x == b"__h"))
            .collect())
    }

    /// (as hoist_parts_at's members)
    fn members(&self) -> &LSet<&'a [u8]> {
        self.members.get_or_init(|| {
            let m = hoist_member_decls(self.s, &self.toks);
            (0..self.toks.len()).filter(|&k| m[k]).map(|k| self.tok(k)).collect()
        })
    }

    /// (as hoist_parts_at's variants, by their names: the enum's and the variant's)
    fn variants(&self) -> &LSet<(&'a [u8], &'a [u8])> {
        self.variants.get_or_init(|| enum_variant_decls(self.s, &self.toks).into_iter().map(|(e, v)| (self.tok(e), self.tok(v))).collect())
    }
}

/// The names hoist_parts_at's top_names has of a text: those after an item's keyword at its top, outside braces,
/// parentheses and brackets (`static mut`'s past the `mut`)
fn hoist_top_names<'a>(s: &'a [u8], toks: &[(u8, usize, usize)]) -> LSet<&'a [u8]> {
    let tok = |k: usize| -> &'a [u8] { &s[toks[k].1..toks[k].2] };
    let (mut depth, mut nest) = (0i32, 0i32);
    let mut top = LSet::default();
    for k in 0..toks.len() {
        match toks[k].0 {
            0 if depth == 0 && nest == 0 && k + 1 < toks.len()
                && matches!(tok(k), b"fn" | b"struct" | b"enum" | b"const" | b"static" | b"union" | b"trait" | b"type") =>
            {
                let nk = if tok(k) == b"static" && tok(k + 1) == b"mut" { k + 2 } else { k + 1 };
                if nk < toks.len() && toks[nk].0 == 0 {
                    top.insert(tok(nk));
                }
            }
            1 => match s[toks[k].1] {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                b'(' | b'[' => nest += 1,
                b')' | b']' => nest = (nest - 1).max(0),
                _ => {}
            },
            _ => {}
        }
    }
    top
}

/// The digits of a stable hoisted name's suffix, `NAME__h<16 digits>` (the position-numbered ones are shorter)
const STABLE_HOIST_DIGITS: usize = 16;

/// The name of an item hoisted out of a fn body as it is written, without the `__h<N>` of each block it was moved out of
/// (`S__h0`: `S`; hoist_parts_at), or name
pub fn unhoisted(name: &str) -> &str {
    let mut name = name;
    loop {
        let b = name.as_bytes();
        let digits_end = b.len() - b.iter().rev().take_while(|&&c| c == b'_').count();
        let start = digits_end - b[..digits_end].iter().rev().take_while(|c| c.is_ascii_digit()).count();
        if start == digits_end || start <= 3 || !b[..start].ends_with(b"__h") {
            return name;
        }
        name = &name[..start - 3];
    }
}

/// name ends in a stable hoisted name's suffix
fn stable_hoisted(name: &[u8]) -> bool {
    let n = name.len();
    n > STABLE_HOIST_DIGITS + 3 && name[n - STABLE_HOIST_DIGITS..].iter().all(u8::is_ascii_digit) && &name[n - STABLE_HOIST_DIGITS - 3..n - STABLE_HOIST_DIGITS] == b"__h"
}

/// The names of the items moved out of a crate's items (#847). A moved item goes to the top of the text, which is
/// the crate's own with its dependencies' in the crate's build, and a dependent's with this crate's among others in
/// the dependent's: a name numbered by the item's place in that text, or left as written where nothing else has it
/// there, is another name in each build, and two crates' `fn imp` are one symbol. So where the item is written in a
/// crate's item, its name is made from that place alone: the heads of the items and blocks around it, outermost
/// first (`impl a__Tr for a__Ty`, `fn get`, `if x`), and its number among the blocks of that same path that hold an
/// item of its name. The outermost head names the crate (`a__` before its names, as the flattening wrote them), so
/// two crates' items differ; a body is whole or absent in every build (a dependency's interface drops whole bodies),
/// so the number inside it is the same in each.
struct StableHoist<'a> {
    s: &'a [u8],
    toks: &'a [(u8, usize, usize)],
    /// `name__` for each crate
    prefixes: Vec<Vec<u8>>,
    /// For each `{` token, the `{` around it (u32::MAX at the top): filled at the first use
    parent: Vec<u32>,
    /// A block's path: its hash, or None where no crate's item is around it
    paths: LMap<usize, Option<u64>>,
}

impl<'a> StableHoist<'a> {
    fn new(s: &'a [u8], toks: &'a [(u8, usize, usize)], crates: &[String]) -> Self {
        let prefixes = crates.iter().map(|c| format!("{c}__").into_bytes()).collect();
        StableHoist { s, toks, prefixes, parent: vec![], paths: LMap::default() }
    }

    fn sym(&self, k: usize) -> u8 {
        if self.toks[k].0 == 1 { self.s[self.toks[k].1] } else { 0 }
    }

    /// The hash of the path of the block whose `{` is the token b, None where it is in no crate's item
    fn path(&mut self, b: usize) -> Option<u64> {
        if self.prefixes.is_empty() {
            return None;
        }
        if let Some(&h) = self.paths.get(&b) {
            return h;
        }
        if self.parent.is_empty() {
            self.parent = vec![u32::MAX; self.toks.len()];
            let mut open: Vec<u32> = vec![];
            // (by the text's braces: the symbol token that starts at one, if a token does)
            let mut k = 0;
            for at in memchr::memchr2_iter(b'{', b'}', self.s) {
                while k < self.toks.len() && self.toks[k].1 < at {
                    k += 1;
                }
                if k == self.toks.len() {
                    break;
                }
                if self.toks[k].1 != at || self.toks[k].0 != 1 {
                    continue;
                }
                if self.s[at] == b'{' {
                    self.parent[k] = open.last().copied().unwrap_or(u32::MAX);
                    open.push(k as u32);
                } else {
                    open.pop();
                }
            }
        }
        let mut around = vec![b];
        while let Some(&p) = self.parent.get(*around.last().unwrap()).filter(|&&p| p != u32::MAX) {
            around.push(p as usize);
        }
        let (mut h, mut of_crate) = (0xcbf2_9ce4_8422_2325u64, false);
        let mut feed = |bytes: &[u8]| {
            for &c in bytes.iter().chain(&[0u8]) {
                h = (h ^ c as u64).wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        let (mut top_head, mut anon_const) = (0, false);
        for (depth, &o) in around.iter().rev().enumerate() {
            // (the head: back to the `;` / `{` / `}` before it, outside the parentheses and brackets of its own)
            let (mut j, mut d) = (o, 0i32);
            while j > 0 {
                match self.sym(j - 1) {
                    b')' | b']' => d += 1,
                    // An opener around the block itself has no matching
                    // closer to its left. Do not let it cancel a later
                    // bracket pair, e.g. in `static T: [u8; 2] = ({ ... })`.
                    b'(' | b'[' => d = (d - 1).max(0),
                    b';' | b'{' | b'}' if d == 0 => break,
                    _ => {}
                }
                j -= 1;
            }
            let mut k = j;
            while k < o {
                // The dependency interface drops documentation attributes from retained bodies' enclosing items.
                if k + 2 < o && self.sym(k) == b'#' && self.sym(k + 1) == b'['
                    && &self.s[self.toks[k + 2].1..self.toks[k + 2].2] == b"doc"
                {
                    let mut brackets = 1;
                    k += 2;
                    while k < o && brackets > 0 {
                        match self.sym(k) {
                            b'[' => brackets += 1,
                            b']' => brackets -= 1,
                            _ => {}
                        }
                        k += 1;
                    }
                    continue;
                }
                let t = &self.s[self.toks[k].1..self.toks[k].2];
                feed(t);
                of_crate |= self.toks[k].0 == 0 && (self.prefixes.iter().any(|p| t.starts_with(p)) || stable_hoisted(t));
                if depth == 0 && k + 1 < o && t == b"const" && &self.s[self.toks[k + 1].1..self.toks[k + 1].2] == b"_" {
                    anon_const = true;
                }
                k += 1;
            }
            feed(&[0xFF]);
            if depth == 0 {
                top_head = o;
            }
        }
        // (an anonymous const's head names nothing, `const _: () = { fn check() { .. } };`: what its block holds
        // outside the blocks in it does, the heads of its items)
        if !of_crate && anon_const {
            let mut d = 0i32;
            for k in top_head..self.toks.len() {
                match self.sym(k) {
                    b'{' => d += 1,
                    b'}' => {
                        d -= 1;
                        if d == 0 {
                            break;
                        }
                    }
                    _ if d == 1 => {
                        let t = &self.s[self.toks[k].1..self.toks[k].2];
                        feed(t);
                        of_crate |= self.toks[k].0 == 0 && (self.prefixes.iter().any(|p| t.starts_with(p)) || stable_hoisted(t));
                    }
                    _ => {}
                }
            }
        }
        let r = of_crate.then_some(h);
        self.paths.insert(b, r);
        r
    }

    /// The suffix of the i-th nested name, None where it keeps the position's. dup: another item has its name. A name
    /// that has a suffix takes no second one, but where it is another's too: `fn imp` in a nested `fn imp`, which
    /// the outer one's rename gave the outer one's name
    /// (same: the nested items of its name, (their number, their block) in order; n its name, b its block)
    fn suffix(&mut self, same: &[(usize, usize)], i: usize, dup: bool, n: &[u8], b: usize) -> Option<Vec<u8>> {
        if stable_hoisted(n) && !dup {
            return None;
        }
        let h = self.path(b)?;
        // (its number among the blocks of this path with an item of this name, `{ struct Bar; } { struct Bar; }`)
        let mut seen: Vec<usize> = vec![];
        for &(_, c) in same.iter().take_while(|x| x.0 < i) {
            if c != b && !seen.contains(&c) && self.path(c) == Some(h) {
                seen.push(c);
            }
        }
        let mut v = h;
        for &c in &(seen.len() as u32).to_le_bytes() {
            v = (v ^ c as u64).wrapping_mul(0x0000_0100_0000_01b3);
        }
        // (the first digit is never 0: sixteen digits whatever the hash)
        let digits = 1_000_000_000_000_000u64 + v % 9_000_000_000_000_000;
        Some(format!("__h{digits}").into_bytes())
    }
}

/// (namespaces of a hoisted item's name, for its renames)
const HOIST_NS_VALUE: u8 = 0;
const HOIST_NS_TYPE: u8 = 1;
const HOIST_NS_BOTH: u8 = 2;

/// Where a moved item's text begins: its first doc comment (`/// ..` / `/** .. */`) between the token before it (lo)
/// and its first token (from), or that token. Between two tokens there are only whitespace and comments
#[inline(never)]
fn doc_start(s: &[u8], lo: usize, from: usize) -> usize {
    let mut i = lo;
    let mut first_doc = None;
    while i < from {
        if s[i..].starts_with(b"//") {
            if s[i..].starts_with(b"///") && !s[i..].starts_with(b"////") {
                first_doc.get_or_insert(i);
            }
            while i < from && s[i] != b'\n' {
                i += 1;
            }
        } else if s[i..].starts_with(b"/*") {
            if s[i..].starts_with(b"/**") && !s[i..].starts_with(b"/**/") {
                first_doc.get_or_insert(i);
            }
            let mut d = 0i32;
            while i + 1 < from {
                if s[i] == b'/' && s[i + 1] == b'*' {
                    d += 1;
                    i += 2;
                } else if s[i] == b'*' && s[i + 1] == b'/' {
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
            i += 1;
        }
    }
    first_doc.unwrap_or(from)
}

/// Whether the `{` at token k, after a `=`, opens an anonymous const's body: `const _: () = {` (looked for at the
/// `{`, which are few, not at each `const`). Its type is a few tokens: not past a `;` or a brace
#[inline(never)]
fn anon_const_head(s: &[u8], toks: &[(u8, usize, usize)], k: usize) -> bool {
    let is_sym = |j: usize, c: u8| toks[j].0 == 1 && s[toks[j].1] == c;
    let ident = |j: usize, w: &[u8]| toks[j].0 == 0 && &s[toks[j].1..toks[j].2] == w;
    let mut j = k - 2;
    while j >= 1 && k - j < 16 {
        if is_sym(j, b';') || is_sym(j, b'{') || is_sym(j, b'}') {
            return false;
        }
        if ident(j, b"_") && ident(j - 1, b"const") && is_sym(j + 1, b':') {
            return true;
        }
        j -= 1;
    }
    false
}

enum AnonBody<'a> {
    Keep,
    KeepTypes(Vec<&'a [u8]>),
    HoistTogether,
}

/// How to expose impls from a one-line anonymous const (typical macro output).
/// Keep compile-time items local when siblings that need to be visible outside can stand alone.
/// An impl on an outer type may depend on the block's items, including through a helper.
#[inline(never)]
fn anon_body_types<'a>(s: &'a [u8], toks: &[(u8, usize, usize)], k: usize, crates: &[String]) -> Option<AnonBody<'a>> {
    let tok = |k: usize| -> &'a [u8] { &s[toks[k].1..toks[k].2] };
    let is_sym = |k: usize, c: u8| toks[k].0 == 1 && s[toks[k].1] == c;
    let ident = |k: usize| toks[k].0 == 0;
    // (an item's first word: after the body's `{`, a `;`, a `}`, an attribute's `]` or `pub`; not a const generic
    // parameter, `fn invoke<R, const UNWIND_SAFE: bool>`, whose `<` is no bracket here)
    let item_start = |j: usize| j == k + 1 || is_sym(j - 1, b';') || is_sym(j - 1, b'}') || is_sym(j - 1, b']') || is_sym(j - 1, b')') || (ident(j - 1) && tok(j - 1) == b"pub");
    let mut names: Vec<&[u8]> = vec![];
    // (and the consts and statics, which stay too)
    let mut values: Vec<&[u8]> = vec![];
    let mut scoped_traits = false;
    let mut has_linker_data = false;
    let mut d = 0i32;
    let mut j = k + 1;
    while j < toks.len() {
        if d == 0 && is_sym(j, b'[') && is_sym(j - 1, b'#') && j + 4 < toks.len() {
            has_linker_data |= tok(j + 1) == b"link_section"
                || tok(j + 1) == b"unsafe" && is_sym(j + 2, b'(') && tok(j + 3) == b"link_section";
        }
        if is_sym(j, b'{') || is_sym(j, b'(') || is_sym(j, b'[') {
            d += 1;
        } else if is_sym(j, b'}') || is_sym(j, b')') || is_sym(j, b']') {
            if d == 0 {
                break;
            }
            d -= 1;
        } else if d == 0 && ident(j) && tok(j) == b"extern" && j + 1 < toks.len() && tok(j + 1) == b"crate" {
            // A block-local crate binding must stay visible to paths in its impls.
            return Some(AnonBody::Keep);
        } else if d == 0 && ident(j) && tok(j) == b"use" {
            let mut root = j + 1;
            if root + 1 < toks.len() && is_sym(root, b':') && is_sym(root + 1, b':') {
                root += 2;
            }
            // A crate alias only binds its module name. The hoister renames
            // that binding with the other local items when moving the impl.
            let crate_alias = root + 3 < toks.len()
                && ident(root) && crates.iter().any(|name| name.as_bytes() == tok(root))
                && tok(root + 1) == b"as" && ident(root + 2) && tok(root + 2) != b"_"
                && is_sym(root + 3, b';');
            scoped_traits |= !crate_alias;
        } else if d == 0 && ident(j) && tok(j) == b"trait" {
            // (a trait with no items, pin-project-lite's `trait MustNotImplDrop {}`, brings no method into scope)
            let mut b = j + 1;
            while b < toks.len() && !is_sym(b, b'{') && !is_sym(b, b';') {
                b += 1;
            }
            if !(b + 1 < toks.len() && is_sym(b, b'{') && is_sym(b + 1, b'}')) {
                scoped_traits = true;
            }
        } else if d == 0 && ident(j) && matches!(tok(j), b"struct" | b"enum" | b"union" | b"type") && j + 1 < toks.len() && ident(j + 1) && item_start(j) {
            names.push(tok(j + 1));
        } else if d == 0 && ident(j) && matches!(tok(j), b"const" | b"static") && j + 2 < toks.len() && item_start(j) {
            let n = if tok(j + 1) == b"mut" { j + 2 } else { j + 1 };
            if ident(n) && tok(n) != b"_" && is_sym(n + 1, b':') {
                values.push(tok(n));
            }
        }
        j += 1;
    }
    if j >= toks.len() || s[toks[k].1..toks[j].1].contains(&b'\n') {
        return None;
    }
    if has_linker_data && !scoped_traits {
        return Some(AnonBody::HoistTogether);
    }
    if names.is_empty() && values.is_empty() {
        return Some(AnonBody::KeepTypes(names));
    }
    // (its items at the top level, from their first word to their `;` or closing brace: one that goes out (a fn,
    // `use`, trait, extern block, or an impl for none of its types) must not name what stays)
    let mut outer_impl = false;
    let mut depends_on_local = false;
    let mut i = k + 1;
    while i < j {
        if is_sym(i, b'#') || is_sym(i, b';') {
            i += 1;
            continue;
        }
        let start = i;
        let mut kind: Option<&[u8]> = None;
        let mut kind_at = start;
        let mut d = 0i32;
        let mut end = i;
        while end < j {
            if is_sym(end, b'{') || is_sym(end, b'(') || is_sym(end, b'[') {
                d += 1;
            } else if is_sym(end, b'}') || is_sym(end, b')') || is_sym(end, b']') {
                d -= 1;
                if d == 0 && is_sym(end, b'}') && kind.is_some_and(|k| k != b"const" && k != b"static" && k != b"type") {
                    break;
                }
            } else if d == 0 && is_sym(end, b';') {
                break;
            } else if d == 0 && kind.is_none() && ident(end) {
                kind_at = end;
                let w = tok(end);
                kind = match w {
                    // (`const fn`, `unsafe extern "C" fn`: the fn)
                    b"const" | b"unsafe" | b"extern" | b"async" if end + 1 < j && (ident(end + 1) && tok(end + 1) != b"_" && !is_sym(end + 2, b':') || toks[end + 1].0 == 2) && w != b"const" || (w == b"const" && end + 1 < j && matches!(tok(end + 1), b"fn" | b"unsafe" | b"async" | b"extern")) => None,
                    b"fn" | b"use" | b"trait" | b"impl" | b"mod" | b"struct" | b"enum" | b"union" | b"type" | b"const" | b"static" | b"extern" => Some(w),
                    _ => None,
                };
            }
            end += 1;
        }
        let local_impl = kind == Some(b"impl") && {
            let mut h = start;
            while h < end && !is_sym(h, b'{') {
                h += 1;
            }
            (start..h).any(|q| ident(q) && names.contains(&tok(q)))
        };
        // Derives can put each generated impl in its own anonymous const. Those impls
        // are lifted on their own pass and can still use marker types from this scope.
        let nested_impl = kind == Some(b"const") && kind_at + 1 < end && tok(kind_at + 1) == b"_"
            && (kind_at + 2..end).any(|q| ident(q) && tok(q) == b"impl");
        let goes_out = nested_impl || matches!(kind, Some(b"fn" | b"use" | b"trait" | b"impl" | b"mod" | b"extern")) && !local_impl;
        outer_impl |= nested_impl || kind == Some(b"impl") && !local_impl;
        depends_on_local |= goes_out && (start..end.min(j)).any(|q| ident(q) && (names.contains(&tok(q)) || values.contains(&tok(q))));
        if outer_impl && depends_on_local {
            // A trait declaration or import can introduce methods without a reference to the trait name.
            // Likewise, a linker symbol or a name observed by a macro cannot always be renamed as a Rust token.
            let local_name = |word: &[u8]| {
                names.contains(&word) || values.contains(&word) || (k + 1..j).any(|r| ident(r) && tok(r) == word
                    && (matches!(tok(r - 1), b"fn" | b"static") || tok(r - 1) == b"mut" && r > k + 1 && tok(r - 2) == b"static"))
            };
            let observes_names = scoped_traits || (k + 1..j).any(|q| {
                if ident(q) {
                    return match tok(q) {
                        // `stringify!(ONE)` for a flag name does not observe any of the items being moved.
                        b"stringify" => !(q + 4 < j && is_sym(q + 1, b'!') && ident(q + 3)
                            && matches!((tok(q + 2), tok(q + 4)), (b"(", b")") | (b"[", b"]") | (b"{", b"}"))
                            && !local_name(tok(q + 3))),
                        b"no_mangle" | b"asm" | b"global_asm" => true,
                        _ => false,
                    };
                }
                if toks[q].0 != 2 { return false; }
                let lit = tok(q);
                // Named format fields and widths can refer to block items, including unit constructors and
                // helpers. Literal escapes can spell the delimiters or identifiers themselves.
                if lit.windows(2).any(|w| matches!(w, b"\\x" | b"\\u")) { return true; }
                lit.split(|&c| c == b'{').skip(1).any(|field| {
                    let field = field.split(|&c| c == b'}').next().unwrap_or_default();
                    field.split(|&c| !is_ident_cont(c)).any(|part| {
                        // A zero-padding flag can precede a width name directly, as in "{:0N$}".
                        let Some(start) = part.iter().position(|&c| is_ident_start(c)) else { return false };
                        local_name(&part[start..])
                    })
                })
            });
            return Some(if observes_names { AnonBody::Keep } else { AnonBody::HoistTogether });
        }
        i = end + 1;
    }
    Some(if depends_on_local { AnonBody::Keep } else { AnonBody::KeepTypes(names) })
}

/// The name on the left of an associated type binding or bound belongs to its
/// trait. Its own generic arguments and the right-hand type still use local names.
fn assoc_binding_key(toks: &[(u8, usize, usize)], s: &[u8], k: usize) -> bool {
    assoc_binding_key_shape(toks, s, k) && in_angle_scope(toks, s, k)
}

/// `assoc_binding_key` for a pass that asks it of many tokens of one text. The backward scan of `in_angle_scope` is
/// linear in the distance to the enclosing bracket: once the scans have read as many tokens as the text has, the
/// scopes of every token are made (`angle_scopes`) and answer from then on. A text whose scans stay short pays for no
/// table, and one whose scans run long pays for at most twice its length.
#[derive(Default)]
struct AngleScopes {
    table: std::cell::OnceCell<Vec<bool>>,
    read: std::cell::Cell<usize>,
}

fn assoc_binding_key_in(toks: &[(u8, usize, usize)], s: &[u8], k: usize, scopes: &AngleScopes) -> bool {
    if !assoc_binding_key_shape(toks, s, k) {
        return false;
    }
    if let Some(t) = scopes.table.get() {
        return t[k];
    }
    let left = toks.len().saturating_sub(scopes.read.get());
    match in_angle_scope_within(toks, s, k, left) {
        Some((answer, read)) => {
            scopes.read.set(scopes.read.get() + read);
            answer
        }
        None => scopes.table.get_or_init(|| angle_scopes(toks, s))[k],
    }
}

/// A one-character punctuation token's byte.
fn sym_at(toks: &[(u8, usize, usize)], s: &[u8], i: usize) -> Option<u8> {
    toks.get(i).filter(|t| t.0 == 1 && t.2 == t.1 + 1).map(|t| s[t.1])
}

/// The token after `<` or `,`, with its own generic arguments, followed by `=` (not `==` / `=>`) or `:` (not `::`).
fn assoc_binding_key_shape(toks: &[(u8, usize, usize)], s: &[u8], k: usize) -> bool {
    let sym = |i: usize| sym_at(toks, s, i);
    if k == 0 || !matches!(sym(k - 1), Some(b'<' | b',')) { return false; }
    let mut end = k + 1;
    if sym(end) == Some(b'<') {
        let mut depth = 1;
        end += 1;
        while depth > 0 && end < toks.len() {
            match sym(end) {
                Some(b'<') => depth += 1,
                Some(b'>') if sym(end - 1) != Some(b'-') => depth -= 1,
                Some(b';') => return false,
                _ => {}
            }
            end += 1;
        }
    }
    let next = sym(end + 1);
    match sym(end) {
        Some(b'=') if !(matches!(next, Some(b'=' | b'>')) && toks[end + 1].1 == toks[end].2) => true,
        Some(b':') if next != Some(b':') => true,
        _ => false,
    }
}

/// Whether the bracket that encloses token `k` is a `<`, with no `;` between it and `k` at `k`'s level: a comma in a
/// value argument list or struct literal does not start a binding. Brackets of any kind close one another, and a `>`
/// after `-` closes nothing.
fn in_angle_scope(toks: &[(u8, usize, usize)], s: &[u8], k: usize) -> bool {
    in_angle_scope_within(toks, s, k, usize::MAX).is_some_and(|(answer, _)| answer)
}

/// `in_angle_scope`, reading back at most `limit` tokens: the answer and how many it read, or None past them.
fn in_angle_scope_within(toks: &[(u8, usize, usize)], s: &[u8], k: usize, limit: usize) -> Option<(bool, usize)> {
    let sym = |i: usize| sym_at(toks, s, i);
    let mut depth = 0;
    for i in (0..k).rev() {
        if k - i > limit {
            return None;
        }
        // A where clause starts a new predicate list. An unmatched
        // comparison in a preceding body cannot introduce a binding here.
        if depth == 0 && toks[i].0 == 0 && &s[toks[i].1..toks[i].2] == b"where" {
            return Some((false, k - i));
        }
        match sym(i) {
            Some(b'<') if depth == 0 => return Some((true, k - i)),
            Some(b'(' | b'[' | b'{' | b';') if depth == 0 => return Some((false, k - i)),
            Some(b'>') if i == 0 || sym(i - 1) != Some(b'-') => depth += 1,
            Some(b')' | b']' | b'}') => depth += 1,
            Some(b'<' | b'(' | b'[' | b'{') => depth -= 1,
            _ => {}
        }
    }
    (k <= limit).then_some((false, k))
}

/// `in_angle_scope` of every token, in one pass forward: a stack of the open brackets, each with whether a `;` came
/// at its level since it opened. A closing bracket closes the innermost open one of any kind, as the backward scan
/// counts them.
fn angle_scopes(toks: &[(u8, usize, usize)], s: &[u8]) -> Vec<bool> {
    let sym = |i: usize| sym_at(toks, s, i);
    let mut open: Vec<(bool, bool)> = vec![]; // (a `<`, a `;` at its level since)
    let mut out = Vec::with_capacity(toks.len());
    for i in 0..toks.len() {
        out.push(open.last().is_some_and(|&(angle, semi)| angle && !semi));
        match sym(i) {
            Some(c @ (b'<' | b'(' | b'[' | b'{')) => open.push((c == b'<', false)),
            Some(b'>') if i == 0 || sym(i - 1) != Some(b'-') => {
                open.pop();
            }
            Some(b')' | b']' | b'}') => {
                open.pop();
            }
            _ if toks[i].0 == 0 && &s[toks[i].1..toks[i].2] == b"where" => {
                if let Some(top) = open.last_mut() {
                    top.1 = true;
                }
            }
            Some(b';') => {
                if let Some(top) = open.last_mut() {
                    top.1 = true;
                }
            }
            _ => {}
        }
    }
    out
}

fn hoist_field_label(toks: &[(u8, usize, usize)], s: &[u8], k: usize) -> bool {
    let tok = |i: usize| &s[toks[i].1..toks[i].2];
    if k == 0 || k + 1 >= toks.len() || tok(k + 1) != b":" || k + 2 < toks.len() && tok(k + 2) == b":"
        || !matches!(tok(k - 1), b"{" | b"," | b"pub" | b"]" | b")") {
        return false;
    }
    let mut depth = 0;
    for j in (0..k).rev() {
        match tok(j) {
            // A comma can also introduce the next type predicate in an item signature.
            b"where" if depth == 0 && !s[..toks[j].1].ends_with(b"r#") => return false,
            b";" if depth == 0 => return false,
            b"}" | b")" | b"]" => depth += 1,
            b"{" | b"(" | b"[" if depth == 0 => return tok(j) == b"{",
            b"{" | b"(" | b"[" => depth -= 1,
            _ => {}
        }
    }
    false
}

/// The closing `>` of generic arguments starting at `open`. Braced const arguments and
/// function types may contain comparisons or arrows of their own.
fn turbofish_end(toks: &[(u8, usize, usize)], s: &[u8], open: usize) -> Option<usize> {
    let (mut angles, mut groups) = (0, 0);
    for q in open..toks.len() {
        if toks[q].0 != 1 { continue; }
        match s[toks[q].1] {
            b'{' | b'(' | b'[' => groups += 1,
            b'}' | b')' | b']' if groups == 0 => return None,
            b'}' | b')' | b']' => groups -= 1,
            _ if groups > 0 => continue,
            b'<' => angles += 1,
            b'>' if q == 0 || &s[toks[q - 1].1..toks[q - 1].2] != b"-" => {
                angles -= 1;
                if angles == 0 { return Some(q); }
            }
            b';' => return None,
            _ => {}
        }
    }
    None
}

fn hoist_name_namespace(toks: &[(u8, usize, usize)], s: &[u8], k: usize) -> u8 {
    let tok = |i: usize| &s[toks[i].1..toks[i].2];
    let prev = if k >= 1 { tok(k - 1) } else { b"" };
    let next = if k + 1 < toks.len() { tok(k + 1) } else { b"" };
    // (a turbofish, `m::<u8>`: a call after it, `m::<u8>()`, is a fn's; a path on, `m::<u8>::mk()`, a type's)
    let turbofish = k + 3 < toks.len() && next == b":" && tok(k + 2) == b":" && tok(k + 3) == b"<";
    if matches!(prev, b"fn" | b"static" | b"const") {
        HOIST_NS_VALUE
    } else if turbofish {
        match turbofish_end(toks, s, k + 3).filter(|&i| i + 1 < toks.len()).map(|i| tok(i + 1)).unwrap_or(b"") {
            b"(" => HOIST_NS_VALUE,
            b":" => HOIST_NS_TYPE,
            _ => HOIST_NS_BOTH,
        }
    } else if matches!(prev, b"struct" | b"enum" | b"union" | b"trait" | b"type" | b"mod" | b"impl" | b"dyn")
        // (`m<T>`, generic arguments: a fn's name is not compared)
        || next == b"<"
        // (`-> m` and `m::`: a symbol is a token of one byte)
        || (k >= 2 && prev == b">" && tok(k - 2) == b"-")
        || (k + 2 < toks.len() && next == b":" && tok(k + 2) == b":")
    {
        HOIST_NS_TYPE
    } else if prev == b":"
        && !(k >= 2 && tok(k - 2) == b":")
        && next != b":"
        && (matches!(next, b"=" | b";" | b")") || (k >= 3 && matches!(tok(k - 3), b"let" | b"mut" | b"(" | b"|")))
    {
        // (an annotation, `let a: m = ..` / `let mut a: m;` / `fn h(x: m)`: not a struct literal's field,
        // `S { f: m, .. }`, which none of these tells)
        HOIST_NS_TYPE
    } else if next == b"(" {
        HOIST_NS_VALUE
    } else if next == b"{"
        && (matches!(prev, b"(" | b"," | b"{" | b";" | b"}" | b"return")
            || prev == b"=" && !(k >= 2 && toks[k - 2].0 == 1 && b"=!<>+-*/%&|^".contains(&s[toks[k - 2].1]))
            || prev == b">" && k >= 2 && tok(k - 2) == b"=")
    {
        // (a struct literal, `let a = m { .. }` / `{ m { .. } }` / `=> m { .. }`: not `x == m {` or
        // `if m {`, where `{` opens a block)
        HOIST_NS_TYPE
    } else {
        HOIST_NS_BOTH
    }
}

/// Tokens that a local or generic binding shadows when an item is renamed. Both renamers
/// use the same type contexts, so a value binding cannot hide a type in a generic argument.
fn local_binding_tokens(s: &[u8], toks: &[(u8, usize, usize)], tags: &[u32], renamed_names: &[&[u8]], generic_aliases: Option<&LSet<Vec<u8>>>, item_pattern: &dyn Fn(usize) -> bool, loop_binding: &dyn Fn(usize) -> bool) -> Vec<u8> {
    let tok = |k: usize| &s[toks[k].1..toks[k].2];
    let is_sym = |k: usize, c: u8| tags.get(k) == Some(&tok_tag(1, &[c]));
    let is_id = |k: usize, w: &[u8]| tags.get(k) == Some(&tok_tag(0, w)) && tok(k) == w;
    let path_separator = |k: usize| is_sym(k, b':') && is_sym(k + 1, b':') && toks[k].2 == toks[k + 1].1;
    // In `name: ::dep::Type`, the annotation colon is separate from the path separator.
    let annotation_colon = |k: usize| is_sym(k, b':') && !path_separator(k) && (k == 0 || !path_separator(k - 1));
    // (a name a fn binds itself, a parameter `guard: Self` or a `let guard = ..`, is that local in the fn's body, not
    // the item of that name: `fn into_inner(guard: Self) { ManuallyDrop::new(guard) }` next to `pub fn guard`)
    let mut local_tok = vec![0; toks.len()];
    {
        let mut close: Vec<usize> = vec![usize::MAX; toks.len()];
        let mut st: Vec<usize> = vec![];
        // (and where the `<`s and the `fn`s are: the loops below start only there)
        let mut lts: Vec<usize> = vec![];
        let mut fns: Vec<usize> = vec![];
        // Module renaming already classified every token. All the delimiters and
        // the two-byte keyword below fit completely in a tag.
        const FN: u32 = tok_tag(0, b"fn");
        const LT: u32 = tok_tag(1, b"<");
        const LP: u32 = tok_tag(1, b"(");
        const LB: u32 = tok_tag(1, b"[");
        const LC: u32 = tok_tag(1, b"{");
        const RP: u32 = tok_tag(1, b")");
        const RB: u32 = tok_tag(1, b"]");
        const RC: u32 = tok_tag(1, b"}");
        for (k, &tag) in tags.iter().enumerate() {
            match tag {
                LP | LB | LC => st.push(k),
                RP | RB | RC => {
                    if let Some(o) = st.pop() {
                        close[o] = k;
                    }
                }
                LT => lts.push(k),
                FN => fns.push(k),
                _ => {}
            }
        }
        // (asked of every parameter and `let` of every fn, and there may be hundreds of renamed names: by first byte and
        // length, one or two comparisons each)
        let rn_key = |w: &[u8]| (w[0] as usize).wrapping_mul(31).wrapping_add(w.len()) & 255;
        let mut rn_buckets: Vec<Vec<&[u8]>> = vec![vec![]; if renamed_names.is_empty() { 0 } else { 256 }];
        for &n in renamed_names.iter().filter(|n| !n.is_empty()) {
            rn_buckets[rn_key(n)].push(n);
        }
        let is_renamed = |w: &[u8]| !w.is_empty() && !rn_buckets.is_empty() && rn_buckets[rn_key(w)].iter().any(|n| *n == w);
        // (the names a generic parameter list `<..>` at g declares, of those, and the index of its `>`: `<C, const N:
        // usize, T: Tr<C>>` declares C, N and T)
        let has_generic_aliases = generic_aliases.is_some_and(|xs| !xs.is_empty());
        let generics = |g: usize| -> (Vec<(usize, u8)>, usize) {
            let mut names = vec![];
            let mut d = 0usize;
            let mut q = g;
            while q < toks.len() {
                if is_sym(q, b'<') {
                    d += 1;
                } else if is_sym(q, b'>') && !(q >= 1 && is_sym(q - 1, b'-')) {
                    d -= 1;
                    if d == 0 {
                        return (names, q);
                    }
                } else if (is_sym(q, b'(') || is_sym(q, b'[') || is_sym(q, b'{')) && close[q] != usize::MAX {
                    // (`const B: bool = { 2 > 1 }`: its `>` is no end)
                    q = close[q];
                // (not a lifetime's name: `fn union<'union>()` binds no type `union`, which the item's `&'union union`
                // still names)
                } else if d == 1 && toks[q].0 == 0 && (is_sym(q - 1, b'<') || is_sym(q - 1, b',') || is_id(q - 1, b"const")) && (is_renamed(tok(q)) || generic_aliases.is_some_and(|xs| xs.contains(tok(q))))
                    && !(toks[q].1 >= 1 && s[toks[q].1 - 1] == b'\'')
                {
                    names.push((q, if is_id(q - 1, b"const") { NS_VALUE } else { NS_TYPE }));
                }
                q += 1;
            }
            (names, toks.len() - 1)
        };
        // (a generic parameter in its scope, where it is no later path segment: `C`, `x: C`, `C: Tr`, and a path's root,
        // `C::default()`; not `a::C`)
        let local_at = |q: usize| toks[q].0 == 0 && !(q >= 2 && is_sym(q - 1, b':') && is_sym(q - 2, b':'));
        // A const parameter occupies the value namespace and a type parameter the type
        // namespace. The declaration itself and references in its namespace keep the name.
        let generic_mask = |q: usize, decl: usize, ns: u8, typed: bool| {
            if q == decl { return NS_ANY; }
            let prev = if q > 0 { tok(q - 1) } else { b"" };
            let next = if q + 1 < toks.len() { tok(q + 1) } else { b"" };
            let qualified_self = ns == NS_TYPE && prev == b"<"
                && turbofish_end(toks, s, q - 1).is_some_and(|end| is_sym(end + 1, b':') && is_sym(end + 2, b':'));
            let explicit_type = hoist_name_namespace(toks, s, q) == HOIST_NS_TYPE && next != b"<"
                || next == b"{" && !in_cond_head(toks, s, q)
                || matches!(prev, b"as" | b"where") || qualified_self;
            // An array length or braced const expression in a type is a value.
            let in_type = explicit_type || typed && !matches!(prev, b";" | b"{");
            if ns == if in_type { NS_TYPE } else { NS_VALUE } { NS_ANY } else { ns }
        };
        // A signature may contain array lengths and braced const arguments before its body.
        let body_start = |mut i: usize| {
            let mut angle = 0usize;
            while i < toks.len() {
                if is_sym(i, b';') || is_sym(i, b'{') && angle == 0 { break; }
                if is_sym(i, b'<') { angle += 1; }
                else if is_sym(i, b'>') && (i == 0 || !is_sym(i - 1, b'-')) { angle = angle.saturating_sub(1); }
                else if matches!(tok(i), b"(" | b"[" | b"{") && close[i] != usize::MAX { i = close[i]; }
                i += 1;
            }
            i
        };
        let mark_type = |type_ctx: &mut [bool], base: usize, from: usize, to: usize| {
            // (the brackets open around j, with their ends: an array's `;` ends its type)
            let mut open: Vec<(bool, usize)> = vec![];
            let mut j = from;
            while j < to {
                while open.last().is_some_and(|&(_, c)| j > c) {
                    open.pop();
                }
                if is_sym(j, b'{') && close[j] != usize::MAX {
                    j = close[j] + 1;
                    continue;
                }
                if (is_sym(j, b'[') || is_sym(j, b'(')) && close[j] != usize::MAX {
                    open.push((is_sym(j, b'['), close[j]));
                } else if is_sym(j, b';') && open.last().is_some_and(|&(sq, _)| sq) {
                    j = open.pop().map_or(j, |(_, c)| c) + 1;
                    continue;
                }
                type_ctx[j - base] = true;
                j += 1;
            }
        };
        // (an item's generic parameters, in the whole item: `impl<C> X<C> { .. }`, `struct S<C>(C);`)
        // (from each `<`: an item's when `impl` or `struct S` / `enum E` / .. is before it)
        for &g in lts.iter().filter(|_| !renamed_names.is_empty() || has_generic_aliases) {
            let k = g;
            if k == 0 || k + 1 >= toks.len() {
                continue;
            }
            let item = is_id(k - 1, b"impl")
                || (k >= 2 && toks[k - 1].0 == 0 && [&b"struct"[..], b"enum", b"union", b"trait", b"type"].iter().any(|w| is_id(k - 2, w)));
            if !item {
                continue;
            }
            let (names, ge) = generics(g);
            if !names.is_empty() {
                let e = body_start(ge + 1);
                let until = if e < toks.len() && is_sym(e, b'{') && close[e] != usize::MAX { close[e] } else { e.min(toks.len() - 1) };
                let mut member_types = if has_generic_aliases && is_sym(e, b'{') { vec![false; until - e] } else { Vec::new() };
                if !member_types.is_empty() {
                    let mut q = e + 1;
                    while q < until {
                        if is_id(q, b"type") && q + 1 < until && toks[q + 1].0 == 0 {
                            let mut end = q + 2;
                            while end < until && !is_sym(end, b';') {
                                if matches!(tok(end), b"(" | b"[" | b"{") && close[end] != usize::MAX { end = close[end]; }
                                end += 1;
                            }
                            mark_type(&mut member_types, e, q + 2, end);
                            q = end;
                        } else if matches!(tok(q), b"(" | b"[" | b"{") && close[q] != usize::MAX {
                            q = close[q];
                        }
                        q += 1;
                    }
                }
                for q in g + 1..until {
                    if local_at(q) && let Some(&(decl, ns)) = names.iter().find(|&&(decl, _)| tok(decl) == tok(q)) {
                        let fields = k >= 2 && matches!(tok(k - 2), b"struct" | b"enum" | b"union" | b"type");
                        let member_type = q >= e && member_types.get(q - e).copied().unwrap_or(false);
                        local_tok[q] = generic_mask(q, decl, ns, fields || q < e || member_type);
                    }
                }
            }
        }
        // (whether the `|` at q opens a closure's parameters: after a `(` / `,` / `=` / `{` / `;` / `[` / `=>` / a field's
        // `:`, or `move` / `return`; not an operator's or a pattern's `|`, which follows an operand)
        let closure_opens = |q: usize| {
            q >= 1
                && (is_sym(q - 1, b'(') || is_sym(q - 1, b',') || is_sym(q - 1, b'{') || is_sym(q - 1, b';') || is_sym(q - 1, b'[')
                    || (is_sym(q - 1, b'=') && !(q >= 2 && matches!(s[toks[q - 2].1], b'=' | b'!' | b'<' | b'>') && toks[q - 2].2 == toks[q - 1].1))
                    || (is_sym(q - 1, b'>') && q >= 2 && is_sym(q - 2, b'=') && toks[q - 2].2 == toks[q - 1].1)
                    || (is_sym(q - 1, b':') && !(q >= 2 && is_sym(q - 2, b':')))
                    || is_id(q - 1, b"move")
                    || is_id(q - 1, b"return"))
        };
        // A field label, path, or type annotation never binds a value in the body.
        let pattern_names = |start: usize, end: usize, binding: &dyn Fn(usize) -> bool| {
            let mut names = vec![];
            // (path: the `<`s open around j in the pattern itself, where a path's types are: `<S as Tr>::C`)
            let (mut depth, mut angle, mut ty, mut path) = (0i32, 0i32, false, 0i32);
            for j in start..end {
                // (a one-character symbol by its character: read for every match arm's pattern too)
                if toks[j].0 == 1 && toks[j].2 == toks[j].1 + 1 {
                    match s[toks[j].1] {
                        b'(' | b'[' | b'{' => depth += 1,
                        b')' | b']' | b'}' => depth -= 1,
                        b'<' if ty => angle += 1,
                        b'>' if ty && !is_sym(j - 1, b'-') => angle -= 1,
                        b'<' => path += 1,
                        b'>' if path > 0 && !is_sym(j - 1, b'-') => path -= 1,
                        b',' if depth == 0 && angle <= 0 => {
                            ty = false;
                            angle = 0;
                        }
                        b':' if depth == 0 && annotation_colon(j) => ty = true,
                        _ => {}
                    }
                }
                // (binding last: it looks the name up in the scope, and a match arm's `Value::Int(n)` or `Rc::new` of a
                // renamed name is no binding by its tokens already)
                else if !ty && path == 0 && toks[j].0 == 0 && is_renamed(tok(j))
                    && !matches!(tok(j), b"mut" | b"ref" | b"box" | b"_")
                    && !(j >= 2 && path_separator(j - 2))
                    && !(is_sym(j + 1, b':') && (depth > 0 || path_separator(j + 1)))
                    && !matches!(tok(j + 1), b"(" | b"{" | b"!" | b"<")
                    && binding(j)
                {
                    names.push(j);
                }
            }
            names
        };
        let parameter_binding = |q| !item_pattern(q);
        // The body starts at the first top-level brace preceded by a complete
        // iterator expression. Parsing the prefix handles control-flow
        // expressions and types in turbofish arguments using normal grammar.
        let loop_body = |from: usize, end: usize| {
            let mut q = from;
            while q < end {
                if is_sym(q, b'{') && q != from
                    && std::str::from_utf8(&s[toks[from].1..toks[q].1]).is_ok_and(crate::parse::valid_for_iterator)
                {
                    break;
                }
                if is_sym(q, b';') || is_sym(q, b'}') { break; }
                if close[q] != usize::MAX { q = close[q]; }
                q += 1;
            }
            q
        };
        // (no name to bind: nothing for a function to make local)
        let mut fi = if renamed_names.is_empty() && !has_generic_aliases { fns.len() } else { 0 };
        let mut k = 0;
        while fi < fns.len() {
            // (the next `fn` at or after k: one inside a body that was read goes too, as before)
            if fns[fi] < k {
                fi += 1;
                continue;
            }
            k = fns[fi];
            fi += 1;
            if k + 2 >= toks.len() || toks[k + 1].0 != 0 || renamed_names.is_empty() && !is_sym(k + 2, b'<') {
                continue;
            }
            // (each name and where it is the local: a generic parameter or a parameter in the whole function, a `let`
            // after its statement to the end of its block)
            let mut bound: Vec<(&[u8], usize, usize)> = vec![];
            // (the parameters: `(`, after the generics; a generic parameter is a path's root too, `C::default()`)
            let mut p = k + 2;
            let mut generic_names = vec![];
            if is_sym(p, b'<') {
                let (names, ge) = generics(p);
                for (decl, ns) in names {
                    bound.push((tok(decl), p + 1, usize::MAX));
                    generic_names.push((decl, ns));
                }
                p = ge + 1;
            }
            if p >= toks.len() || !is_sym(p, b'(') || close[p] == usize::MAX {
                k += 1;
                continue;
            }
            let pe = close[p];
            // (the body: the first `{` after the parameters, or none (`;`: then the signature's end))
            let b = body_start(pe + 1);
            let body = b < toks.len() && is_sym(b, b'{') && close[b] != usize::MAX;
            let be = if body { close[b] } else { b.min(toks.len() - 1) };
            let mut loop_bindings = vec![];
            let mut closure_parameters = vec![];
            for q in pattern_names(p + 1, pe, &parameter_binding) {
                bound.push((tok(q), q, q));
                if body { bound.push((tok(q), b + 1, be)); }
            }
            // (the body of the last `match` read with no renamed name in it: the patterns in it, of a nested match's
            // arms, a `let`, a `for` or a closure, have none either, and are not read again for one)
            let mut unnamed = (0usize, 0usize);
            let renamed_in = |unnamed: (usize, usize), from: usize, to: usize| {
                !(unnamed.0 <= from && to <= unnamed.1) && (from..to).any(|j| toks[j].0 == 0 && is_renamed(tok(j)))
            };
            for q in (b + 1..be).filter(|_| body) {
                if is_id(q, b"let") {
                    let n = if q + 1 < be && is_id(q + 1, b"mut") { q + 2 } else { q + 1 };
                    // (a plain name: `let FnvHasher(mut h) = ..` is a pattern of the struct)
                    let plain = n + 1 < be && (is_sym(n + 1, b'=') || is_sym(n + 1, b';') || annotation_colon(n + 1));
                    // (or the names a pattern binds, as a `for`'s: `if let Some(fmt) = o { fmt }`, `let (a, b) = ..`, `let
                    // Some(x) = o else { .. };`, to its `=`. Not a path's segment, a variant's or a struct's name, a field's
                    // label, nor a value item of the scope (env_logger's `if let Some(fmt) = built.custom_format` beside
                    // `use std::fmt`, whose `fmt` is no `std::fmt`))
                    let (names, from) = if plain {
                        (if n < be && toks[n].0 == 0 && is_renamed(tok(n)) && !item_pattern(n) { vec![n] } else { vec![] }, n + 1)
                    } else {
                        let mut e = q + 1;
                        while e < be && !is_sym(e, b';') && !(is_sym(e, b'=') && !is_sym(e + 1, b'=') && !is_sym(e + 1, b'>')) {
                            if close[e] != usize::MAX {
                                e = close[e];
                            }
                            e += 1;
                        }
                        let named = e < be && is_sym(e, b'=') && renamed_in(unnamed, q + 1, e);
                        (if named { pattern_names(q + 1, e, loop_binding) } else { vec![] }, e + 1)
                    };
                    if !names.is_empty() {
                        // (the end of the innermost block around the `let`)
                        let mut d = 0usize;
                        let mut o = q;
                        let mut until = be;
                        while o > b {
                            o -= 1;
                            if is_sym(o, b'}') {
                                d += 1;
                            } else if is_sym(o, b'{') {
                                if d == 0 {
                                    until = close[o];
                                    break;
                                }
                                d -= 1;
                            }
                        }
                        // (the name itself, then after its statement: `let release = release(1);` calls the item. An
                        // `if let` / `while let` binds in its body only: from its `{`, not in its scrutinee)
                        let cond = q > b + 1 && (is_id(q - 1, b"if") || is_id(q - 1, b"while") || is_sym(q - 1, b'&'));
                        // (the scrutinee's own blocks are not the body: `= { 3 } {`, after an operator, and the block of
                        // a `match` / `if` / `loop` .. in it)
                        let mut pend = 0usize;
                        let mut j = from;
                        while j < be && !is_sym(j, b';') {
                            if cond && is_sym(j, b'{') {
                                let after_op = toks[j - 1].0 == 1 && b"=+-*/%&|^!<>,([".contains(&s[toks[j - 1].1]);
                                if (pend > 0 || after_op) && close[j] != usize::MAX {
                                    pend = pend.saturating_sub(1);
                                    j = close[j] + 1;
                                    continue;
                                }
                                break;
                            }
                            if cond && toks[j].0 == 0 && matches!(tok(j), b"match" | b"if" | b"while" | b"for" | b"loop" | b"unsafe" | b"async" | b"else") {
                                pend += 1;
                            }
                            if (is_sym(j, b'(') || is_sym(j, b'[') || (!cond && is_sym(j, b'{'))) && close[j] != usize::MAX {
                                j = close[j];
                            }
                            j += 1;
                        }
                        let until = if cond && j < be && is_sym(j, b'{') && close[j] != usize::MAX { close[j] } else { until };
                        for n in names {
                            bound.push((tok(n), n, n));
                            bound.push((tok(n), j, until));
                        }
                    }
                } else if is_id(q, b"match") {
                    // (a match's arms: the names each pattern binds, as a `for`'s, in its guard and its body, `Some(fmt) =>
                    // fmt`. The match's `{`: not a block in its scrutinee, after an operator or `unsafe`)
                    let mut mb = q + 1;
                    while mb < be && !is_sym(mb, b';') {
                        if is_sym(mb, b'{') {
                            let after_op = toks[mb - 1].0 == 1 && b"=+-*/%&|^!<>,([".contains(&s[toks[mb - 1].1]);
                            if !(after_op || matches!(tok(mb - 1), b"unsafe" | b"async" | b"move" | b"const")) || close[mb] == usize::MAX {
                                break;
                            }
                        }
                        if close[mb] != usize::MAX {
                            mb = close[mb];
                        }
                        mb += 1;
                    }
                    if mb >= be || !is_sym(mb, b'{') || close[mb] == usize::MAX {
                        continue;
                    }
                    if !renamed_in(unnamed, mb + 1, close[mb]) {
                        if !(unnamed.0 <= mb + 1 && close[mb] <= unnamed.1) {
                            unnamed = (mb + 1, close[mb]);
                        }
                        continue;
                    }
                    let me = close[mb];
                    let mut a = mb + 1;
                    while a < me {
                        // (the arm's `=>`, and its guard's `if` before it)
                        let (mut r, mut guard) = (a, None);
                        while r < me && !(is_sym(r, b'=') && is_sym(r + 1, b'>') && toks[r].2 == toks[r + 1].1) {
                            if guard.is_none() && is_id(r, b"if") {
                                guard = Some(r);
                            }
                            if close[r] != usize::MAX {
                                r = close[r];
                            }
                            r += 1;
                        }
                        if r >= me {
                            break;
                        }
                        let pat_end = guard.unwrap_or(r);
                        // (the arm's end: its block's `}`, or the `,` after its expression, outside brackets)
                        let mut e = r + 2;
                        if e < me && is_sym(e, b'{') && close[e] != usize::MAX {
                            e = close[e];
                        } else {
                            while e < me && !is_sym(e, b',') {
                                if close[e] != usize::MAX {
                                    e = close[e];
                                }
                                e += 1;
                            }
                        }
                        let e = e.min(me);
                        for n in pattern_names(a, pat_end, loop_binding) {
                            bound.push((tok(n), n, n));
                            bound.push((tok(n), pat_end, e));
                        }
                        a = if e < me && is_sym(e + 1, b',') { e + 2 } else { e + 1 };
                    }
                } else if is_id(q, b"for") {
                    let mut sep = q + 1;
                    while sep < be && !is_id(sep, b"in") {
                        if matches!(tok(sep), b";" | b"=" | b")" | b"]" | b"}" | b"for") { break; }
                        if close[sep] != usize::MAX { sep = close[sep]; }
                        sep += 1;
                    }
                    if sep >= be || !is_id(sep, b"in") || unnamed.0 <= q + 1 && sep <= unnamed.1 { continue; }
                    let names = pattern_names(q + 1, sep, loop_binding);
                    if names.is_empty() { continue; }
                    let body = loop_body(sep + 1, be);
                    if body < be && is_sym(body, b'{') && close[body] != usize::MAX {
                        for j in names {
                            bound.push((tok(j), j, j));
                            loop_bindings.push((tok(j), body, close[body]));
                        }
                    }
                } else if is_sym(q, b'|') && !is_sym(q + 1, b'|') && closure_opens(q) {
                    // (a closure's parameters, `|from_ref: &u8| *from_ref`: in its body, to the end of the expression
                    // (or of its block))
                    let mut c = q + 1;
                    while c < be && !is_sym(c, b'|') {
                        if (is_sym(c, b'(') || is_sym(c, b'[')) && close[c] != usize::MAX {
                            c = close[c];
                        }
                        c += 1;
                    }
                    closure_parameters.push(q + 1..c);
                    // (most closures' parameters have no such name: nothing more to read of them)
                    if !renamed_in(unnamed, q + 1, c.min(be)) {
                        continue;
                    }
                    let names = pattern_names(q + 1, c.min(be), &parameter_binding);
                    if !names.is_empty() && c < be {
                        let mut e = c + 1;
                        if e + 1 < be && is_sym(e, b'-') && is_sym(e + 1, b'>') {
                            while e < be && !is_sym(e, b'{') {
                                e += 1;
                            }
                        }
                        // (the body, after the parameters and the result type: their types are not in the binding's
                        // scope, `|N: N| 42` names the import N in its type)
                        let body_from = e;
                        let until = if e < be && is_sym(e, b'{') && close[e] != usize::MAX {
                            close[e]
                        } else {
                            // (an expression: to the `,` / `;` or the closing bracket it ends at)
                            while e < be && !is_sym(e, b',') && !is_sym(e, b';') && !is_sym(e, b')') && !is_sym(e, b']') && !is_sym(e, b'}') {
                                if (is_sym(e, b'(') || is_sym(e, b'[') || is_sym(e, b'{')) && close[e] != usize::MAX {
                                    e = close[e];
                                }
                                e += 1;
                            }
                            e
                        };
                        for j in names {
                            bound.push((tok(j), j, j));
                            bound.push((tok(j), body_from, until));
                        }
                    }
                }
            }
            let inherited_types = has_generic_aliases && local_tok[k + 2..be].contains(&NS_TYPE);
            if !bound.is_empty() || inherited_types {
                // (only a type comes after `*mut` / `*const` and `->`: `fn mktime(tm: *mut tm)` names the struct tm there,
                //  not the parameter)
                let type_only = |q: usize| {
                    // In a function body, `field: &name` may borrow a local.
                    // A let annotation is marked separately in type_ctx.
                    let amp = if q > 0 && is_id(q - 1, b"mut") { q.checked_sub(2) } else { q.checked_sub(1) };
                    if amp.is_some_and(|i| i > b + 1 && is_sym(i, b'&') && annotation_colon(i - 1)
                        && toks[i - 2].0 == 0 && hoist_field_label(toks, s, i - 2)
                        && !closure_parameters.iter().any(|r| r.contains(&q))) {
                        return false;
                    }
                    q >= 2 && (is_id(q - 1, b"mut") || is_id(q - 1, b"const")) && is_sym(q - 2, b'*')
                        || q >= 2 && is_sym(q - 1, b'>') && is_sym(q - 2, b'-')
                        // (`fn f(t: &t)` / `&'a t` / `&mut t`: a reference type after a `:`)
                        || (type_place_before(toks, s, q) && !is_sym(q - 1, b':') && !is_sym(q - 1, b'<') && !is_id(q - 1, b"as"))
                };
                // (a `let`'s type annotation, `let v: N = ..` / `let v: Option<N>;`, and a turbofish's arguments,
                // `f::<N>()`: types only, where no local is, so a bound name there is the item: `|N: u8| { let v: N = ..
                // }`. Keyed on the `let`, not on every `:`: `S { x: N }` is the value. A const expression in them, a
                // `{ .. }` block or an array's length after its `;` (`f::<{ let n = 3; n }>()`, `[u8; { n }]`), is an
                // expression, with its locals: not marked)
                let mut type_ctx = vec![false; be - k + 1];
                if inherited_types {
                    // Parameter patterns are value contexts. Only scan from their type annotation.
                    let mut from = None;
                    let mut angle = 0i32;
                    let mut q = p + 1;
                    while q < pe {
                        if matches!(tok(q), b"(" | b"[" | b"{") && close[q] != usize::MAX {
                            q = close[q];
                        } else if from.is_some() && is_sym(q, b'<') {
                            angle += 1;
                        } else if from.is_some() && is_sym(q, b'>') && !is_sym(q - 1, b'-') {
                            angle -= 1;
                        } else if angle == 0 && is_sym(q, b',') {
                            if let Some(first) = from.take() { mark_type(&mut type_ctx, k, first, q); }
                        } else if from.is_none() && annotation_colon(q) {
                            from = Some(q + 1);
                        }
                        q += 1;
                    }
                    if let Some(first) = from { mark_type(&mut type_ctx, k, first, pe); }
                    mark_type(&mut type_ctx, k, pe + 1, b.min(be));
                }
                // (and the items in the body, `fn inner(x: N)`, `struct W(N);`, `impl`, `use`, ..: they never see the
                // fn's locals, so none of its bindings holds in them; their own fns are read on their own)
                let mut in_item = vec![false; be - b.min(be) + 1];
                let mut value_items = vec![];
                let item_at = |q: usize| -> Option<bool> {
                    // (Some(true): the item ends at its `;` only (its `{ .. }` is a value in it); Some(false): at a `;` or
                    // its `{ .. }` body)
                    let id_after = q + 1 < be && toks[q + 1].0 == 0;
                    if toks[q].0 != 0 {
                        return None;
                    }
                    match tok(q) {
                        b"fn" | b"struct" | b"enum" | b"trait" | b"mod" if id_after => Some(false),
                        b"union" if id_after && q + 2 < be && (is_sym(q + 2, b'{') || is_sym(q + 2, b'<')) => Some(false),
                        b"impl" if id_after || is_sym(q + 1, b'<') || is_sym(q + 1, b':') => Some(false),
                        b"macro_rules" if is_sym(q + 1, b'!') => Some(false),
                        b"type" | b"use" if id_after || is_sym(q + 1, b':') || is_sym(q + 1, b'{') => Some(true),
                        // (a `const` / `static` item, not a `const { .. }` block, which sees the locals; `const fn` is a fn)
                        b"const" if is_id(q + 1, b"fn") || is_id(q + 1, b"unsafe") => Some(false),
                        b"const" | b"static" if id_after && q + 2 < be && (is_sym(q + 2, b':') || is_id(q + 1, b"mut")) => Some(true),
                        _ => None,
                    }
                };
                let mut q = b + 1;
                while body && q < be {
                    if let Some(semi_only) = item_at(q) {
                        if !loop_bindings.is_empty() {
                            let mut head = q;
                            if is_id(head, b"const") && (is_id(head + 1, b"fn") || is_id(head + 1, b"unsafe")) {
                                head += 1;
                                if is_id(head, b"unsafe") { head += 1; }
                            }
                            let name = if is_id(head, b"static") && is_id(head + 1, b"mut") { head + 2 } else { head + 1 };
                            let value_item = matches!(tok(head), b"fn" | b"const" | b"static")
                                || is_id(head, b"struct") && (is_sym(name + 1, b';') || is_sym(name + 1, b'('));
                            if value_item && name < be && loop_bindings.iter().any(|&(n, _, _)| n == tok(name)) {
                                // Items are visible throughout their block, even before their declaration.
                                let (mut open, mut depth) = (head, 0usize);
                                while open > b {
                                    open -= 1;
                                    if is_sym(open, b'}') {
                                        depth += 1;
                                    } else if is_sym(open, b'{') {
                                        if depth == 0 { break; }
                                        depth -= 1;
                                    }
                                }
                                value_items.push((tok(name), open, close[open]));
                            }
                        }
                        let mut j = q + 1;
                        while j < be && !is_sym(j, b';') {
                            if is_sym(j, b'{') && close[j] != usize::MAX {
                                if !semi_only {
                                    j = close[j];
                                    break;
                                }
                                j = close[j];
                            } else if (is_sym(j, b'(') || is_sym(j, b'[')) && close[j] != usize::MAX {
                                j = close[j];
                            }
                            j += 1;
                        }
                        let j = j.min(be);
                        in_item[q - b..=j - b].fill(true);
                        q = j + 1;
                        continue;
                    }
                    if is_id(q, b"let") {
                        // (the pattern's own `:`, before its `=` / `;`: `let (a, b): (N, N)`, not `let S { x: px }`'s)
                        let mut j = q + 1;
                        let mut colon = None;
                        while j < be && !is_sym(j, b'=') && !is_sym(j, b';') {
                            if (is_sym(j, b'(') || is_sym(j, b'[') || is_sym(j, b'{')) && close[j] != usize::MAX {
                                j = close[j] + 1;
                                continue;
                            }
                            if annotation_colon(j) {
                                colon = Some(j);
                                break;
                            }
                            j += 1;
                        }
                        if let Some(c0) = colon {
                            // (to the `=` / `;` outside `<..>` (`Box<dyn Iterator<Item = N>>`) and brackets (`[u8; N]`))
                            let mut angle = 0i32;
                            let mut j = c0 + 1;
                            while j < be {
                                if is_sym(j, b'<') {
                                    angle += 1;
                                } else if is_sym(j, b'>') && !is_sym(j - 1, b'-') {
                                    angle -= 1;
                                } else if angle <= 0 && (is_sym(j, b'=') || is_sym(j, b';')) {
                                    break;
                                } else if (is_sym(j, b'(') || is_sym(j, b'[') || is_sym(j, b'{')) && close[j] != usize::MAX {
                                    j = close[j];
                                }
                                j += 1;
                            }
                            mark_type(&mut type_ctx, k, c0 + 1, j.min(be));
                        }
                    } else if (!loop_bindings.is_empty() || !generic_names.is_empty() || inherited_types) && is_id(q, b"as") {
                        // The cast consumes a type, including pointer prefixes and generic arguments.
                        // Leave the next binary operand in its value context.
                        let first = q + 1;
                        let mut end = first;
                        let mut needs_type = true;
                        while end < be {
                            let word = tok(end);
                            if word == b"<" {
                                let Some(close_angle) = turbofish_end(toks, s, end).filter(|&j| j < be) else { break; };
                                let binder = end > first && is_id(end - 1, b"for");
                                end = close_angle + 1;
                                needs_type = binder;
                                continue;
                            }
                            if word == b":" && is_sym(end + 1, b':') || word == b"-" && is_sym(end + 1, b'>') {
                                end += 2;
                                needs_type = true;
                                continue;
                            }
                            if !needs_type { break; }
                            if matches!(word, b"(" | b"[") && close[end] < be {
                                end = close[end] + 1;
                                needs_type = false;
                                continue;
                            }
                            if matches!(word, b"&" | b"*" | b"const" | b"mut" | b"dyn" | b"unsafe" | b"extern" | b"fn" | b"for")
                                || toks[end].1 > 0 && s[toks[end].1 - 1] == b'\''
                                || toks[end].0 == 2 && end > first && is_id(end - 1, b"extern")
                            {
                                end += 1;
                                continue;
                            }
                            if toks[end].0 != 0 && word != b"!" { break; }
                            end += 1;
                            needs_type = false;
                        }
                        mark_type(&mut type_ctx, k, first, end);
                    } else if is_sym(q, b'<') && q >= 2 && is_sym(q - 1, b':') && is_sym(q - 2, b':') {
                        let mut angle = 1i32;
                        let mut j = q + 1;
                        while j < be {
                            if is_sym(j, b'<') {
                                angle += 1;
                            } else if is_sym(j, b'>') && !is_sym(j - 1, b'-') {
                                angle -= 1;
                                if angle == 0 {
                                    break;
                                }
                            } else if (is_sym(j, b'(') || is_sym(j, b'[') || is_sym(j, b'{')) && close[j] != usize::MAX {
                                j = close[j];
                            }
                            j += 1;
                        }
                        mark_type(&mut type_ctx, k, q + 1, j.min(be));
                    } else if is_sym(q, b'|') && !is_sym(q + 1, b'|') && closure_opens(q) {
                        // (a closure's parameters' types, each from its pattern's `:` to the next `,` outside brackets and
                        // `<..>`, and its result type, `-> T` to its body's `{`: `|x: &N, y: (N, u8)|`, `|x| -> Option<N>`)
                        let mut c = q + 1;
                        while c < be && !is_sym(c, b'|') {
                            if (is_sym(c, b'(') || is_sym(c, b'[')) && close[c] != usize::MAX {
                                c = close[c];
                            }
                            c += 1;
                        }
                        let (mut j, mut from, mut angle) = (q + 1, None, 0i32);
                        while j < c {
                            if (is_sym(j, b'(') || is_sym(j, b'[') || is_sym(j, b'{')) && close[j] != usize::MAX {
                                j = close[j] + 1;
                                continue;
                            }
                            if from.is_some() && is_sym(j, b'<') {
                                angle += 1;
                            } else if from.is_some() && is_sym(j, b'>') && !is_sym(j - 1, b'-') {
                                angle -= 1;
                            } else if is_sym(j, b',') && angle <= 0 {
                                if let Some(f) = from.take() {
                                    mark_type(&mut type_ctx, k, f, j);
                                }
                                angle = 0;
                            } else if from.is_none() && annotation_colon(j) {
                                from = Some(j + 1);
                            }
                            j += 1;
                        }
                        if let Some(f) = from {
                            mark_type(&mut type_ctx, k, f, c.min(be));
                        }
                        if c + 2 < be && is_sym(c + 1, b'-') && is_sym(c + 2, b'>') {
                            let (mut e, mut angle) = (c + 3, 0i32);
                            while e < be {
                                if is_sym(e, b'<') {
                                    angle += 1;
                                } else if is_sym(e, b'>') {
                                    angle -= 1;
                                } else if is_sym(e, b'{') && angle <= 0 {
                                    break;
                                } else if (is_sym(e, b'(') || is_sym(e, b'[') || is_sym(e, b'{')) && close[e] != usize::MAX {
                                    e = close[e];
                                }
                                e += 1;
                            }
                            mark_type(&mut type_ctx, k, c + 3, e.min(be));
                        }
                    }
                    q += 1;
                }
                let in_type_ctx = |q: usize| type_ctx[q - k];
                let in_item = |q: usize| q > b && q - b < in_item.len() && in_item[q - b];
                let is_bound = |q: usize| {
                    let name = tok(q);
                    bound.iter().any(|&(n, from, until)| n == name && from <= q && q <= until)
                        || loop_bindings.iter().any(|&(n, from, until)| {
                            n == name && from < q && q < until
                                && !value_items.iter().any(|&(n, open, close)| n == name && from <= open && open < q && q < close)
                        })
                };
                for q in k + 2..be {
                    if in_item(q) {
                        continue;
                    }
                    if !local_at(q) { continue; }
                    let typed = type_only(q) || in_type_ctx(q);
                    if typed && inherited_types && local_tok[q] == NS_TYPE {
                        local_tok[q] = NS_ANY;
                    }
                    if !is_bound(q) { continue; }
                    if let Some(&(decl, ns)) = generic_names.iter().find(|&&(decl, _)| tok(decl) == tok(q)) {
                        local_tok[q] = generic_mask(q, decl, ns, typed || q < b);
                    } else if !typed && !path_separator(q + 1)
                        && !(is_sym(q + 1, b'{') && !in_cond_head_from(toks, s, q, 0))
                    {
                        local_tok[q] = NS_ANY;
                    }
                }
            }
            k = b;
        }
    }
    local_tok
}

/// Enum variant declarations are members of the enum. Their names stay put when a block or module item is renamed.
fn enum_variant_decls(s: &[u8], toks: &[(u8, usize, usize)]) -> Vec<(usize, usize)> {
    let is_sym = |k: usize, c: u8| toks[k].0 == 1 && s[toks[k].1] == c;
    let is_id = |k: usize, w: &[u8]| toks[k].0 == 0 && &s[toks[k].1..toks[k].2] == w;
    let mut variant_toks = vec![];
    let mut k = 0;
    while k + 1 < toks.len() {
        if is_id(k, b"enum") && toks[k + 1].0 == 0 {
            let j = body_open(s, toks, k + 2, toks.len());
            if j < toks.len() && is_sym(j, b'{') {
                let mut d = 0i32;
                let mut expect = true;
                let mut m = j;
                while m < toks.len() {
                    if is_sym(m, b'{') || is_sym(m, b'(') || is_sym(m, b'[') {
                        d += 1;
                    } else if is_sym(m, b'}') || is_sym(m, b')') || is_sym(m, b']') {
                        d -= 1;
                        if d == 0 {
                            break;
                        }
                    } else if d == 1 {
                        if is_sym(m, b',') {
                            expect = true;
                        } else if is_sym(m, b'#') {
                            // 属性はそのまま
                        } else if expect && toks[m].0 == 0 {
                            variant_toks.push((k + 1, m));
                            expect = false;
                        }
                    }
                    m += 1;
                }
            }
        }
        k += 1;
    }
    variant_toks
}

/// The `{` of the body of the item whose head goes on at token k, or its `;`, or end: past the braces of the head's
/// const arguments, `impl Tr<{ 0 }> for S {`
fn body_open(s: &[u8], toks: &[(u8, usize, usize)], mut k: usize, end: usize) -> usize {
    // (a `<` in parentheses or brackets compares, `where [(); (1 < 2) as usize]: Sized`: only one outside them opens
    // arguments that a `{` may be in)
    let (mut angles, mut groups) = (0i32, 0i32);
    while k < end {
        if toks[k].0 == 1 {
            match s[toks[k].1] {
                b'{' | b';' if angles <= 0 && groups <= 0 => break,
                b'(' | b'[' => groups += 1,
                b')' | b']' => groups -= 1,
                b'<' if groups <= 0 => angles += 1,
                b'>' if groups <= 0 && s[toks[k].1 - 1] != b'-' => angles -= 1,
                b'{' => k = brace_close(s, toks, k),
                _ => {}
            }
        }
        k += 1;
    }
    k.min(end)
}

/// The token of the `}` that closes the `{` at token k (the last token when it is not closed)
fn brace_close(s: &[u8], toks: &[(u8, usize, usize)], k: usize) -> usize {
    let mut d = 0i32;
    for j in k..toks.len() {
        if toks[j].0 == 1 && s[toks[j].1] == b'{' {
            d += 1;
        } else if toks[j].0 == 1 && s[toks[j].1] == b'}' {
            d -= 1;
            if d == 0 {
                return j;
            }
        }
    }
    toks.len().saturating_sub(1)
}

/// What is left of src's delimiters (`(` / `[` / `{`, by tokens: not those in strings, chars or comments) once those
/// that match each other are taken away: the closers that close none of its own, in order, then the openers that
/// none of its own close, in order. None when one closes another kind (`(]`). A text's delimiters match when what is
/// left of its parts', in order, matches (prep_inc: per chunk, where a chunk can start inside an `impl` block);
/// hoist_parts_at moves nothing out of a source whose do not
pub fn delims_left(src: &str) -> Option<Vec<u8>> {
    let s = src.as_bytes();
    let mut closers: Vec<u8> = vec![];
    let mut open: Vec<u8> = vec![];
    for t in tokenize(s) {
        if t.0 != 1 {
            continue;
        }
        match s[t.1] {
            c @ (b'(' | b'[' | b'{') => open.push(c),
            c @ (b')' | b']' | b'}') => match open.pop() {
                Some(o) if o == opener_of(c) => {}
                Some(_) => return None,
                None => closers.push(c),
            },
            _ => {}
        }
    }
    closers.extend(open);
    Some(closers)
}

/// The opening delimiter a closing one closes
pub fn opener_of(c: u8) -> u8 {
    match c {
        b')' => b'(',
        b']' => b'[',
        _ => b'{',
    }
}

/// The tokens that name a member an `impl` / `trait` block declares, `impl S { fn len(&self) .. }` (hoist_parts_at)
pub(crate) fn hoist_member_decls(s: &[u8], toks: &[(u8, usize, usize)]) -> Vec<bool> {
    let tok = |k: usize| -> &[u8] { &s[toks[k].1..toks[k].2] };
    let mut m = vec![false; toks.len()];
    // (0: another block, 1: an impl's or trait's body, 2: a block within a header, a const argument's
    // `impl L<{ 1 + 1 }> {`, after which the header goes on)
    let mut stack: Vec<u8> = vec![];
    let mut start = 0usize;
    for k in 0..toks.len() {
        let t = tok(k);
        if toks[k].0 == 1 && t == b"{" {
            // (a header that starts with `impl` / `trait`, past its attributes and `pub` / `unsafe`; not
            // `fn f() -> impl Tr {`)
            let mut j = start;
            while j < k {
                if toks[j].0 == 1 && matches!(tok(j), b"#" | b"(") {
                    let (open, close): (&[u8], &[u8]) = if tok(j) == b"#" { (b"[", b"]") } else { (b"(", b")") };
                    let mut d = 0i32;
                    j += usize::from(tok(j) == b"#");
                    while j < k {
                        if tok(j) == open {
                            d += 1;
                        } else if tok(j) == close {
                            d -= 1;
                            if d <= 0 {
                                break;
                            }
                        }
                        j += 1;
                    }
                    j += 1;
                } else if toks[j].0 == 1 && tok(j) == b"!" {
                    j += 1;
                } else if toks[j].0 == 0 && matches!(tok(j), b"pub" | b"unsafe" | b"default") {
                    j += 1;
                } else {
                    break;
                }
            }
            let block = j < k && toks[j].0 == 0 && matches!(tok(j), b"impl" | b"trait");
            if block && (start..k).fold(0i32, |d, j| {
                if toks[j].0 != 1 || (j >= 1 && matches!(tok(j - 1), b"-" | b"=")) {
                    d
                } else if tok(j) == b"<" {
                    d + 1
                } else if tok(j) == b">" {
                    d - 1
                } else {
                    d
                }
            }) > 0 {
                stack.push(2);
                continue;
            }
            stack.push(u8::from(block));
            start = k + 1;
        } else if toks[k].0 == 1 && t == b"}" {
            if stack.pop() != Some(2) {
                start = k + 1;
            }
        } else if toks[k].0 == 1 && t == b";" && stack.last() != Some(&2) {
            start = k + 1;
        } else if toks[k].0 == 0 && k >= 1 && stack.last() == Some(&1) && matches!(tok(k - 1), b"fn" | b"const" | b"type") {
            m[k] = true;
        }
    }
    m
}

/// Whether a text may have an item hoist_parts_at moves (each of its lines looked at alone)
fn hoist_gate(src: &str) -> bool {
    // (速く飛ばす: 字下げした行頭の `fn ` などがなければ入れ子のアイテムはない)
    // (by the first letter: most lines start with none of them, and a line is tried against that letter's only)
    // (and an item that is not indented, in a body that is not: after a line that starts no deeper and ends in `{`,
    // before the `}` that starts one)
    let mut open = false;
    let indented = src.split('\n').any(|l| {
        let t = l.trim_start();
        if t.len() < l.len() {
            return starts_item(t);
        }
        if open && starts_item(t) {
            return true;
        }
        open = !t.starts_with('}') && (open || t.ends_with('{'));
        false
    });
    // (a proc macro's output is one line, marked (PM_MARK): the items in its bodies, `{#[link(..)] extern "C" {..}`,
    // are not at a line's start. Looked for only once this process expanded one)
    // (nor an anonymous const a `macro_rules!` expansion wrote on one line, `const _: () = { impl Tr for u8 {..} };`)
    // (nor an item after a `{` / `;` / `}` on its line, `fn main() { fn g() {} g() }`: looked for here too, so that
    // whether it is moved does not depend on the rest of the source having an indented item (prep's incremental path
    // preprocesses a source of the changed chunks and the others' skeletons))
    indented
        || (PM_EXPANDED.load(std::sync::atomic::Ordering::Relaxed) && src.contains(PM_MARK))
        || src.contains("const _")
        || has_inline_item(src)
}

/// depth: 名前を変えてやり直した回数 (壊れたソースで名前の変更が止まらないときは 8 回で止める)
fn hoist_parts_at(
    src: &str, redo: u32, owner_names: Option<&LSet<&[u8]>>, crates: &[String], mut spans: Option<&mut MacroSpans>, prefix: Option<&HoistPrefix>,
    mut cols: Option<&mut HoistColumns>,
) -> Option<(String, Vec<(usize, String)>)> {
    // (a prefix's lines may have them too: the whole text's are the prefix's and src's)
    if !hoist_gate(src) && !prefix.is_some_and(|p| hoist_gate(p.text())) {
        return None;
    }
    let s = src.as_bytes();
    let toks = tokenize_shared(s);
    let tok = |k: usize| -> &[u8] { &s[toks[k].1..toks[k].2] };
    // (記号のトークンは 1 byte)
    let is_sym = |k: usize, c: &[u8]| toks[k].0 == 1 && s[toks[k].1] == c[0];
    // 各位置の波括弧の深さと、関数の本体の深さのスタック
    let mut depth = 0i32;
    // (a `}` with no `{` to close)
    let mut unbalanced = false;
    let mut fn_bodies: Vec<(i32, usize)> = vec![];
    let mut pending_fn = false;
    // (the depth of `<..>` in a pending fn's signature)
    let mut fn_angle = 0i32;
    // (the bracket nesting at the signature's start: `<` inside a grouped expression, `[u8; (1 < 2) as usize]`, is not a generic bracket)
    let mut fn_nest = 0i32;
    // (the bodies of `const _: () = { .. };`, what derives and `#[wasm_bindgen]` wrap impls in: their items but their
    // consts and statics go out, as a fn body's do. Each one's `{` (token), and the types it defines, which stay in it:
    // an impl for one stays too)
    let mut anons: Vec<(usize, Vec<&[u8]>)> = vec![];
    // Body openers whose items are moved together. Even a unique local name needs a scoped name.
    let mut lifted_anons = Vec::new();
    let mut foreign_items = LMap::default();
    // Track the depth of a const or static declaration until its terminating semicolon.
    let mut init_item = None;
    // (the nesting of `(` / `[`: a `;` in them (`[u8; 4]`, `[(); 1]`) ends no item)
    let mut nest = 0i32;
    let mut moves: Vec<(usize, usize)> = vec![];
    // (the constructors an item moved out of an impl writes `Self`, and what they are out of it (self_ctors))
    let mut owned_ctors: Vec<(usize, std::borrow::Cow<[u8]>)> = vec![];
    let mut anon_moves = LMap::default();
    let mut anon_traits: LMap<usize, Vec<&str>> = LMap::default();
    // 入れ子のアイテムの名前と、それを含む関数の本体 (開き括弧のトークン位置)。閉じた本体の (開き, 閉じ)
    // (and its namespace: HOIST_NS_VALUE (fn / static / const), HOIST_NS_TYPE (a braced struct, enum, trait, ..), or HOIST_NS_BOTH (a
    // tuple or unit struct, and the rest))
    let mut pattern_items = Vec::new();
    // (the nested names no scoped name replaces unless another item has them, and the anonymous consts' `{`)
    let mut keeps_name = LSet::default();
    let mut anon_opens = LSet::default();
    let mut hides_local = LSet::default();
    let mut format_values = vec![];
    let mut nested_names: Vec<(Vec<u8>, usize, u8)> = vec![];
    let mut bodies: Vec<(usize, usize)> = vec![];
    // (an item's scope is its innermost block, `{ struct Bar; } { struct Bar; }` two: the `{` before its statement,
    // found back from it, as items in bodies are few)
    let block_of = |k: usize| -> usize {
        let mut d = 0u32;
        let mut j = k;
        while j > 0 {
            j -= 1;
            if toks[j].0 == 1 {
                match s[toks[j].1] {
                    b'}' => d += 1,
                    b'{' if d == 0 => return j,
                    b'{' => d -= 1,
                    _ => {}
                }
            }
        }
        0
    };
    // トップレベルのアイテムの名前 (入れ子のアイテムを外に出すとぶつかるもの)
    let mut top_names: LSet<&[u8]> = LSet::default();
    let mut k = 0;
    while k < toks.len() {
        let t = tok(k);
        if toks[k].0 == 0 {
            if matches!(t, b"const" | b"static") && k + 1 < toks.len() && !matches!(tok(k + 1), b"fn" | b"unsafe" | b"extern" | b"async") {
                let associated_const = t == b"const" && fn_bodies.is_empty() && nest == 0
                    && k + 2 < toks.len() && toks[k + 1].0 == 0 && is_sym(k + 2, b":")
                    && k > 0 && matches!(tok(k - 1), b"{" | b"}" | b";" | b"]" | b")" | b"pub");
                if depth == 0 || associated_const {
                    init_item = Some(depth);
                }
            }
            // A name inside a top-level item's brackets is not another crate-root declaration.
            if depth == 0 && nest == 0 && matches!(t, b"fn" | b"struct" | b"enum" | b"const" | b"static" | b"union" | b"trait" | b"type") && k + 1 < toks.len() {
                let nk = if t == b"static" && tok(k + 1) == b"mut" { k + 2 } else { k + 1 };
                if nk < toks.len() && toks[nk].0 == 0 {
                    top_names.insert(tok(nk));
                }
            }
            let in_body = fn_bodies.last().is_some_and(|&(d, _)| depth > d);
            // (`pub fn` / `pub(crate) struct` inside a body: what flattening a `mod` in a function leaves)
            // (most identifiers are not at the start of a statement in a body: decide that first, it is cheap)
            let stmt_start = in_body && (k == 0 || is_sym(k - 1, b"{") || is_sym(k - 1, b"}") || is_sym(k - 1, b";") || is_sym(k - 1, b"]"));
            if !stmt_start {
                if t == b"fn" && k + 1 < toks.len() && toks[k + 1].0 == 0 {
                    pending_fn = true;
                    fn_angle = 0;
                    fn_nest = nest;
                }
                k += 1;
                continue;
            }
            // (`unsafe fn` / `extern "C" fn` / `unsafe extern "C" fn` / `async fn`: the `fn`)
            let qual_fn = |mut j: usize| -> Option<usize> {
                let mut any = false;
                while j < toks.len() && toks[j].0 == 0 && matches!(tok(j), b"unsafe" | b"async" | b"extern") {
                    if tok(j) == b"extern" && j + 1 < toks.len() && toks[j + 1].0 == 2 {
                        j += 1;
                    }
                    j += 1;
                    any = true;
                }
                (any && j + 1 < toks.len() && toks[j].0 == 0 && tok(j) == b"fn" && toks[j + 1].0 == 0).then_some(j)
            };
            let ik = if t == b"pub" && k + 1 < toks.len() {
                let mut j = k + 1;
                if is_sym(j, b"(") {
                    while j < toks.len() && !is_sym(j, b")") {
                        j += 1;
                    }
                    j += 1;
                }
                if j < toks.len() && toks[j].0 == 0 && matches!(tok(j), b"fn" | b"struct" | b"enum" | b"const" | b"use" | b"static" | b"mod" | b"trait" | b"type" | b"union") {
                    j
                } else if let Some(f) = qual_fn(j) {
                    f
                } else {
                    k
                }
            } else if let Some(f) = matches!(t, b"unsafe" | b"async" | b"extern").then(|| qual_fn(k)).flatten() {
                f
            } else if t == b"unsafe" && k + 1 < toks.len() && matches!(tok(k + 1), b"impl" | b"trait") {
                // (`unsafe impl Tr for S { .. }` / `unsafe trait Tr { .. }`)
                k + 1
            } else if t == b"unsafe" && k + 1 < toks.len() && matches!(tok(k + 1), b"extern" | b"fn") {
                // (`unsafe extern "C" { .. }`, `unsafe fn f() { .. }`)
                k + 1
            } else if matches!(t, b"async" | b"const" | b"unsafe" | b"safe" | b"extern") && {
                // (a fn's qualifiers, `async fn`, `const unsafe fn`, `extern "C" fn`: the item is the fn)
                let mut j = k;
                while j < toks.len() && (matches!(tok(j), b"async" | b"const" | b"unsafe" | b"safe" | b"extern") || (toks[j].0 == 2 && j > k && tok(j - 1) == b"extern")) {
                    j += 1;
                }
                j < toks.len() && j > k && tok(j) == b"fn"
            } {
                let mut j = k;
                while tok(j) != b"fn" {
                    j += 1;
                }
                j
            } else {
                k
            };
            let pt = t;
            let t = tok(ik);
            // (an extern block, `extern "C" { fn f(); }` (also with no ABI): the block goes out whole, its declarations
            // are not items of their own)
            let extern_block = t == b"extern"
                && ik + 1 < toks.len()
                && (is_sym(ik + 1, b"{") || (toks[ik + 1].0 == 2 && ik + 2 < toks.len() && is_sym(ik + 2, b"{")));
            // (`mod m { .. }` / `trait T { .. }` / `impl S { .. }` / `type A = ..;` / `union U { .. }` too; `union` is a
            // keyword only before a name)
            let item_kw = matches!(t, b"fn" | b"struct" | b"enum" | b"const" | b"use" | b"static" | b"mod" | b"trait" | b"impl" | b"type")
                || (t == b"union" && ik + 1 < toks.len() && toks[ik + 1].0 == 0 && tok(ik + 1) != b"as")
                || extern_block;
            let impl_like = t == b"impl";
            // (in an anonymous const's body, only its impls, `use`s, fns, traits and extern blocks go out: its consts,
            // statics and types stay, what the const checks at compile time (`struct _Section([u8; _CHUNK_1_LEN])` of
            // `#[wasm_bindgen]`'s custom section, beside the const it names))
            let in_anon = fn_bodies.last().is_some_and(|&(_, open)| anons.last().is_some_and(|a| a.0 == open));
            let local_impl = || {
                let names = anons.last().map(|a| a.1.as_slice()).unwrap_or(&[]);
                let mut j = ik + 1;
                while j < toks.len() && !is_sym(j, b"{") && !is_sym(j, b";") {
                    if toks[j].0 == 0 && names.contains(&tok(j)) {
                        return true;
                    }
                    j += 1;
                }
                false
            };
            let anon_keeps = in_anon && !extern_block && (!matches!(t, b"impl" | b"use" | b"fn" | b"trait") || (t == b"impl" && local_impl()));
            // (an anonymous const that stays, in another one's body: its own body is one too)
            // (its `{` is found as any anonymous const's is)
            let nested_anon = t == b"const" && ik + 1 < toks.len() && tok(ik + 1) == b"_";
            if nested_anon && (anon_keeps || fn_bodies.last().is_some_and(|&(_, open)| lifted_anons.contains(&open))) {
            } else if anon_keeps && item_kw && ik + 1 < toks.len() && (toks[ik + 1].0 == 0 || (impl_like && (is_sym(ik + 1, b"<") || is_sym(ik + 1, b":")))) {
                // (another item that stays, `impl Section { fn len(&self) .. }`, `impl<T> Local<T> { .. }`: past its end,
                // whose fns are its own)
                let semi_only = matches!(t, b"const" | b"static" | b"type" | b"use");
                let mut j = ik + 1;
                let mut d = 0i32;
                // (a head may hold a block in its generic arguments, `impl Tr<S, {1}> for S {`: its body is the `{`
                // outside `<..>`, as below)
                let angled = !semi_only;
                let mut ang = 0i32;
                while j < toks.len() {
                    if angled && d == 0 && is_sym(j, b"<") {
                        ang += 1;
                    } else if angled && d == 0 && is_sym(j, b">") && !(toks[j].1 > 0 && matches!(s[toks[j].1 - 1], b'-' | b'=')) {
                        ang -= 1;
                    } else if is_sym(j, b"(") || is_sym(j, b"[") || (semi_only && is_sym(j, b"{")) || (angled && ang > 0 && is_sym(j, b"{")) {
                        d += 1;
                    } else if is_sym(j, b")") || is_sym(j, b"]") || (semi_only && is_sym(j, b"}")) || (angled && ang > 0 && d > 0 && is_sym(j, b"}")) {
                        d -= 1;
                    } else if d == 0 && is_sym(j, b";") {
                        break;
                    } else if d == 0 && is_sym(j, b"{") {
                        let mut e = 0i32;
                        while j < toks.len() {
                            if is_sym(j, b"{") {
                                e += 1;
                            } else if is_sym(j, b"}") {
                                e -= 1;
                                if e == 0 {
                                    break;
                                }
                            }
                            j += 1;
                        }
                        break;
                    }
                    j += 1;
                }
                k = j + 1;
                continue;
            }
            // (`const` の後ろに `fn` や `|` (const クロージャ) が来るものは別扱い: `const fn` は fn で見る)
            // (`impl ::core::fmt::Display for E` (displaydoc's derive, #658): an impl of a path from the root too)
            if in_body && stmt_start && item_kw && !anon_keeps && ik + 1 < toks.len() && (toks[ik + 1].0 == 0 || (impl_like && (is_sym(ik + 1, b"<") || is_sym(ik + 1, b":"))) || extern_block) {
                // アイテムの終わり: `{ .. }` (fn / struct / enum) か `;`
                let mut j = ik + 1;
                let mut d = 0i32;
                let mut end = None;
                // (`const X: S = S { a: 0 };` / `static` / `type` / `use` end at the `;`, after any braces)
                let semi_only = matches!(t, b"static" | b"type" | b"use") || (t == b"const" && !matches!(tok(ik + 1), b"fn" | b"unsafe" | b"extern" | b"async"));
                // (an impl's / a trait's head may hold a block in its generic arguments, `impl Tr<{ N }> for S {`
                // (zerocopy's `HasField<C, f, { ID }, { ident_id!(f) }>`, #374): its body is the `{` outside `<..>`)
                // (a fn's signature too, `fn h() -> Result<ArrayVec<F, { N }>, E> { .. }` (naga), and a struct's or an
                // enum's, `struct W<const N: usize = { 1 + 2 }>(i32);`)
                let angled = !semi_only;
                let mut ang = 0i32;
                while j < toks.len() {
                    if toks[j].0 == 1 {
                        match tok(j) {
                            b"(" | b"[" => d += 1,
                            b")" | b"]" => d -= 1,
                            b"{" if semi_only => d += 1,
                            b"}" if semi_only => d -= 1,
                            b"<" if angled && d == 0 => ang += 1,
                            b">" if angled && d == 0 && !(toks[j].1 > 0 && matches!(s[toks[j].1 - 1], b'-' | b'=')) => ang -= 1,
                            b"{" if angled && ang > 0 => d += 1,
                            b"}" if angled && ang > 0 && d > 0 => d -= 1,
                            b";" if d == 0 => {
                                end = Some(j);
                                break;
                            }
                            b"{" if d == 0 => {
                                // 対応する }
                                let mut e = 0i32;
                                let mut m = j;
                                while m < toks.len() {
                                    if is_sym(m, b"{") {
                                        e += 1;
                                    } else if is_sym(m, b"}") {
                                        e -= 1;
                                        if e == 0 {
                                            break;
                                        }
                                    }
                                    m += 1;
                                }
                                end = Some(m);
                                break;
                            }
                            _ => {}
                        }
                    }
                    j += 1;
                }
                let Some(e) = end else { return None };
                if e >= toks.len() {
                    return None;
                }
                // 前の `#[..]` も一緒に
                let mut st = k;
                while st >= 1 && is_sym(st - 1, b"]") {
                    let mut m = st - 1;
                    let mut d = 0;
                    loop {
                        if is_sym(m, b"]") {
                            d += 1;
                        } else if is_sym(m, b"[") {
                            d -= 1;
                            if d == 0 {
                                break;
                            }
                        }
                        if m == 0 {
                            break;
                        }
                        m -= 1;
                    }
                    if m >= 1 && is_sym(m - 1, b"#") {
                        st = m - 1;
                    } else {
                        break;
                    }
                }
                // (and its doc comments before those, `/// ..` / `/** .. */`: left behind they would document nothing,
                // E0585. Between two tokens there are only whitespace and comments)
                let from = doc_start(s, if st > 0 { toks[st - 1].2 } else { 0 }, toks[st].1);
                moves.push((from, toks[e].2));
                if matches!(t, b"fn" | b"const" | b"static") {
                    self_ctors(s, &toks, (ik, e), fn_bodies.first().map_or(0, |b| b.1), &mut owned_ctors);
                }
                if in_anon {
                    let open = anons.last().unwrap().0;
                    anon_moves.insert(from, open);
                    if t == b"trait" && ik + 2 < e && !is_sym(e - 1, b"{") {
                        anon_traits.entry(open).or_default().push(&src[toks[ik + 1].1..toks[ik + 1].2]);
                    }
                }
                let nk = if matches!(t, b"static") && tok(ik + 1) == b"mut" { ik + 2 } else { ik + 1 };
                if nk < toks.len() && toks[nk].0 == 0 && t != b"use" && t != b"impl" && !extern_block {
                    let ns = match t {
                        b"fn" | b"static" | b"const" => HOIST_NS_VALUE,
                        b"enum" | b"union" | b"trait" | b"type" | b"mod" => HOIST_NS_TYPE,
                        // (`struct S { .. }` names a type only; `struct S(..);` / `struct S;` a constructor too. The
                        // first `{` / `(` / `;` past its generics tells)
                        b"struct" => {
                            let mut d = 0i32;
                            let mut ns = HOIST_NS_BOTH;
                            // (a `(` in a `where` clause, `where F: Fn(u8) {`, is a bound's, not a tuple struct's)
                            let mut in_where = false;
                            for q in nk + 1..e.min(toks.len()) {
                                if toks[q].0 != 1 {
                                    in_where |= d <= 0 && tok(q) == b"where";
                                    continue;
                                }
                                match tok(q) {
                                    b"<" => d += 1,
                                    // (not the `>` of `->`, `F: Fn() -> ()`)
                                    b">" if !(q >= 1 && toks[q - 1].0 == 1 && tok(q - 1) == b"-") => d -= 1,
                                    b"{" if d <= 0 => {
                                        ns = HOIST_NS_TYPE;
                                        break;
                                    }
                                    b"(" if d <= 0 && !in_where => break,
                                    b";" if d <= 0 => break,
                                    _ => {}
                                }
                            }
                            ns
                        }
                        _ => HOIST_NS_BOTH,
                    };
                    let block = block_of(k);
                    // (`const _` names nothing: lifted as it is, as any number of them may be at the top)
                    if tok(nk) != b"_" {
                        // (a static too: no binding may take its name (E0530))
                        if matches!(t, b"const" | b"static") || (t == b"struct" && ns == HOIST_NS_BOTH) {
                            pattern_items.push((tok(nk), block));
                        }
                        if matches!(t, b"const" | b"static") {
                            format_values.push((tok(nk), block));
                        }
                        // A block-local function can shadow an outer let.
                        // Rename its uses with it before lifting the item.
                        if t == b"fn" && let Some(&(_, open)) = fn_bodies.last() && open < block {
                            let mut skipped = 0;
                            for i in (open + 1..block).rev() {
                                match tok(i) {
                                    b"}" => skipped += 1,
                                    b"{" if skipped > 0 => skipped -= 1,
                                    b"let" if skipped == 0 && tok(i + 1 + usize::from(tok(i + 1) == b"mut")) == tok(nk) => {
                                        hides_local.insert(nested_names.len());
                                        break;
                                    }
                                    _ => {}
                                }
                            }
                        }
                        if (st..k).any(|q| toks[q].0 == 0 && matches!(tok(q), b"no_mangle" | b"export_name")) {
                            keeps_name.insert(nested_names.len());
                        }
                        nested_names.push((tok(nk).to_vec(), block, ns));
                    }
                }
                // Foreign items retain their link symbol if their Rust name changes.
                if extern_block {
                    for q in ik + 1..e {
                        if toks[q].0 != 0 || !matches!(tok(q), b"fn" | b"static") {
                            continue;
                        }
                        let name = q + 1 + usize::from(q + 1 < e && tok(q) == b"static" && tok(q + 1) == b"mut");
                        if name + 1 < e && toks[name].0 == 0 && matches!(tok(name + 1), b"(" | b":") {
                            keeps_name.insert(nested_names.len());
                            nested_names.push((tok(name).to_vec(), block_of(k), HOIST_NS_VALUE));
                            foreign_items.insert(name, q);
                        }
                    }
                }
                k = e + 1;
                continue;
            }
            let _ = pt;
            // (a fn item has a name: `fn() -> T` is a type)
            if t == b"fn" && ik + 1 < toks.len() && toks[ik + 1].0 == 0 {
                pending_fn = true;
                fn_angle = 0;
                fn_nest = nest;
            }
        } else if toks[k].0 == 1 {
            match t {
                b"{" => {
                    // (a braced const argument in the signature, `fn h() -> A<u8, { 4 }> { .. }` (naga), or one in a
                    // parameter's type, is not the body)
                    let const_arg = nest > fn_nest || fn_angle > 0;
                    if pending_fn && !const_arg {
                        fn_bodies.push((depth, k));
                        pending_fn = false;
                    } else {
                        // (an anonymous const a macro wrote on one line (a proc macro's output, a `macro_rules!`
                        // expansion): its own rules, anon_body_types)
                        // (`const _: () = unsafe { .. };` too, zerocopy's impls of its unsafe traits)
                        let eq_at = |k: usize| k >= 5 && (is_sym(k - 1, b"=") || toks[k - 1].0 == 0 && &s[toks[k - 1].1..toks[k - 1].2] == b"unsafe" && is_sym(k - 2, b"="));
                        let eq = eq_at(k);
                        // (a body that is one block, a macro's `{{ .. }}`, `const _: () = unsafe { { pub enum
                        // CastToWrapper {} impl .. for CastToWrapper {} } };` in zerocopy: the inner block is the body)
                        let wraps = |k: usize| is_sym(k + 1, b"{") && brace_close(s, &toks, k + 1) + 1 == brace_close(s, &toks, k);
                        let head = eq && anon_const_head(s, &toks, k);
                        let outer = head && wraps(k);
                        let inner = !head && k >= 6 && is_sym(k - 1, b"{") && eq_at(k - 1) && anon_const_head(s, &toks, k - 1) && wraps(k - 1);
                        let anon = if head && !outer || inner { anon_body_types(s, &toks, k, crates) } else { None };
                        match anon {
                            Some(AnonBody::HoistTogether) => {
                                fn_bodies.push((depth, k));
                                lifted_anons.push(k);
                            }
                            Some(AnonBody::KeepTypes(names)) => {
                                fn_bodies.push((depth, k));
                                anon_opens.insert(k);
                                anons.push((k, names));
                            }
                            // (one skipped whole: past its closing brace, so that its items are not moved out of a
                            // body around it either, `const _: () = { const _: () = { type Local = u32; fn helper(_:
                            // Local) {} }; };`)
                            Some(AnonBody::Keep) => {
                                k = brace_close(s, &toks, k) + 1;
                                continue;
                            }
                            // A macro's expression fragment can wrap the initializer block in parentheses.
                            // Hoist its static items with their own storage, as in function bodies.
                            None => {
                                if init_item == Some(depth) && !outer {
                                    let mut start = if k > 0 && tok(k - 1) == b"unsafe" { k - 1 } else { k };
                                    // Initializer blocks also occur as arguments of const calls and
                                    // as array elements. Later passes visit any nested items moved out.
                                    let element = nest > 0 && start > 0 && matches!(tok(start - 1), b"(" | b"[" | b",");
                                    while start > 0 && is_sym(start - 1, b"(") {
                                        start -= 1;
                                    }
                                    if eq || eq_at(start) || element {
                                        fn_bodies.push((depth, k));
                                    }
                                }
                            }
                        }
                    }
                    depth += 1;
                }
                b"}" => {
                    depth -= 1;
                    if depth < 0 {
                        unbalanced = true;
                    }
                    if fn_bodies.last().is_some_and(|&(d, _)| d == depth) {
                        let (_, open) = fn_bodies.pop().unwrap();
                        if anons.last().is_some_and(|a| a.0 == open) {
                            anons.pop();
                        }
                        bodies.push((open, k));
                    }
                }
                b"(" | b"[" => nest += 1,
                b")" | b"]" => nest = (nest - 1).max(0),
                // (the signature's generic brackets, not `->`'s nor `=>`'s `>`)
                b"<" if pending_fn && nest == fn_nest => fn_angle += 1,
                b">" if pending_fn && nest == fn_nest && !(is_sym(k - 1, b"-") || is_sym(k - 1, b"=")) => fn_angle = (fn_angle - 1).max(0),
                // `fn f();` (宣言だけ) は本体なし
                b";" if nest == 0 => {
                    pending_fn = false;
                    if init_item == Some(depth) {
                        init_item = None;
                    }
                }
                _ => {}
            }
        }
        k += 1;
    }
    // (nor a source whose braces do not match, `fn f() { fn g() {} pub f<`: the lexer reports where, at a line of the
    // source's own, which an item moved past its last line would move the error away from (#188); and the renames of
    // such a source's items, thousands of `fn`s in one unclosed body, could take seconds. prep_inc, which matches
    // the parens and brackets too, never reuses chunks of such a source)
    if unbalanced || depth != 0 {
        return None;
    }
    if moves.is_empty() {
        return None;
    }
    if !owned_ctors.is_empty() && owner_names.is_none() {
        let mut out = Vec::with_capacity(s.len() + 64);
        let mut last = 0;
        let mut edits = Vec::with_capacity(owned_ctors.len());
        for (k, owner) in &owned_ctors {
            let k = *k;
            out.extend_from_slice(&s[last..toks[k].1]);
            out.extend_from_slice(owner);
            last = toks[k].2;
            edits.push((toks[k].1, last, owner.len()));
        }
        out.extend_from_slice(&s[last..]);
        let named = String::from_utf8(out).ok()?;
        note_rewrite(s, named.as_bytes(), &edits);
        if let Some(cols) = cols.as_deref_mut() {
            cols.note(s, named.as_bytes(), &edits);
        }
        if let Some(p) = prefix {
            p.edits.borrow_mut().push(edits.clone());
        }
        if let Some(spans) = spans.as_deref_mut() {
            spans.rewrite(edits);
        }
        return match hoist_parts_at(&named, redo, None, crates, spans, prefix, cols) {
            Some(r) => Some(r),
            None => Some((named, vec![])),
        };
    }
    // (別々の関数の中の同じ名前のアイテム (`static TABLE`) は、外に出すとぶつかるので、
    //  その関数の本体の中でだけ `TABLE__h1` などに名前を変えてからやり直す)
    let mut renames: Vec<(usize, usize, Vec<u8>, Vec<u8>)> = vec![];
    let mut rename_ns: Vec<u8> = vec![];
    // (the renames whose name the locals, the parameters and the generic parameters are told apart from by their
    // scopes (local_binding_tokens): those of the program's own bodies)
    let mut by_scope: Vec<bool> = vec![];
    let mut existing_names: Option<LSet<&[u8]>> = None;
    let mut stable_names = StableHoist::new(s, &toks, if owner_names.is_none() { crates } else { &[] });
    // (each name's nested items, (their number, their block) in order: a crate's text has hundreds of them)
    let mut same_name: LMap<&[u8], Vec<(usize, usize)>> = LMap::default();
    for (j, (m, c, _)) in nested_names.iter().enumerate() {
        same_name.entry(m.as_slice()).or_default().push((j, *c));
    }
    let mut body_close: Option<LMap<usize, usize>> = None;
    for (i, (n, b, ns)) in nested_names.iter().enumerate() {
        if owner_names.is_some_and(|names| *ns == HOIST_NS_VALUE || !names.contains(n.as_slice())) { continue; }
        let same = &same_name[n.as_slice()];
        // (an item of a crate's item: named from its place, whether or not another has its name here)
        let dup = same.iter().any(|&(_, c)| c != *b) || top_names.contains(n.as_slice()) || prefix.is_some_and(|p| p.top.contains(n.as_slice()));
        let dup = dup || hides_local.contains(&i);
        let stable = stable_names.suffix(same, i, dup, n, *b);
        // (an item of a body is seen in its block only: moved out under its own name, it would be found in the rest of
        // the text too, and hide there what an import or the prelude names so (`struct Rc` beside `use std::rc::Rc;`),
        // or a local (a pattern's `K` beside a `const K`). Not one in an anonymous const's own body, whose items
        // a derive or a macro wrote, nor a foreign item or one exported by its name, which is the symbol's too)
        let scoped = redo == 0 && (lifted_anons.contains(b) || !keeps_name.contains(&i) && !anon_opens.contains(b));
        if owner_names.is_none() && stable.is_none() && !dup && !scoped {
            continue;
        }
        // (the block's `}`: a fn body's is known, another block's is found forward from its `{`)
        let close_of = |o: usize| -> Option<usize> {
            let mut d = 0u32;
            for j in o..toks.len() {
                if toks[j].0 == 1 {
                    match s[toks[j].1] {
                        b'{' => d += 1,
                        b'}' => {
                            d -= 1;
                            if d == 0 {
                                return Some(j);
                            }
                        }
                        _ => {}
                    }
                }
            }
            None
        };
        let body_close = body_close.get_or_insert_with(|| {
            let mut m = LMap::default();
            for &(open, close) in &bodies {
                m.entry(open).or_insert(close);
            }
            m
        });
        if let Some((open, close)) = body_close.get(b).map(|&c| (*b, c)).or_else(|| close_of(*b).map(|c| (*b, c))) {
            let mut nn = n.clone();
            // Items with the same original name in one scope can occupy separate namespaces.
            // Keep their new spelling shared so Rust resolves an identifier in its original namespace.
            let first = same.iter().find(|x| x.1 == *b).map_or(i, |x| x.0);
            match &stable {
                Some(suffix) => nn.extend_from_slice(suffix),
                None => nn.extend_from_slice(format!("__h{first}").as_bytes()),
            }
            // Avoid capturing any identifier already present in a declaration or a use.
            // (the new name has `__h` and ends in a digit or `_`: only such identifiers can be it)
            let existing = existing_names.get_or_insert_with(|| toks.iter().filter(|t| t.0 == 0)
                .map(|&(_, a, b)| &s[a..b])
                .filter(|w| w.last().is_some_and(|c| c.is_ascii_digit() || *c == b'_') && w.windows(3).any(|x| x == b"__h"))
                .collect());
            while existing.contains(nn.as_slice()) || prefix.is_some_and(|p| p.existing().contains(nn.as_slice())) { nn.push(b'_'); }
            renames.push((open, close, n.clone(), nn));
            rename_ns.push(*ns);
            by_scope.push(owner_names.is_some() || lifted_anons.contains(&open) || stable.is_none() && !hides_local.contains(&i));
        }
    }
    if !renames.is_empty() {
        // (名前を変えるトークン: その関数の本体の中だけを見る。外側の本体が先に来るので、内側のものが後で上書きする)
        // (a local binding of a renamed name, `let m = || 7;`: it and its uses, from the end of its statement to the
        // end of its block, are the local's and keep the name. Its initializer still sees the item)
        let item_pattern = |k: usize| pattern_items.iter().any(|&(name, block)| name == tok(k)
            && renames.iter().any(|r| r.0 == block && r.0 < k && k < r.1 && r.2 == name));
        let mut scoped_names: Vec<&[u8]> = renames.iter().zip(&by_scope).filter(|r| *r.1).map(|r| r.0.2.as_slice()).collect();
        scoped_names.sort_unstable();
        scoped_names.dedup();
        let scoped_bindings = if scoped_names.is_empty() { vec![] } else {
            let tags: Vec<u32> = toks.iter().map(|t| tok_tag(t.0, &s[t.1..t.2])).collect();
            local_binding_tokens(s, &toks, &tags, &scoped_names, None, &item_pattern, &|k| !item_pattern(k))
        };
        let mut local_toks = vec![false; toks.len()];
        let unscoped_names: LSet<&[u8]> = renames.iter().zip(&by_scope).filter(|r| !*r.1).map(|r| r.0.2.as_slice()).collect();
        for k in 0..toks.len() {
            if !(toks[k].0 == 0 && tok(k) == b"let") {
                continue;
            }
            let nk = if k + 1 < toks.len() && tok(k + 1) == b"mut" { k + 2 } else { k + 1 };
            if nk >= toks.len() || toks[nk].0 != 0 || !unscoped_names.contains(tok(nk)) {
                continue;
            }
            // A constructor or a path in a pattern refers to the item, including on subsequent
            // lines. Bare constants and unit constructors also take precedence over bindings.
            let constructor = nk + 1 < toks.len() && matches!(tok(nk + 1), b"{" | b"(")
                || nk + 2 < toks.len() && is_sym(nk + 1, b":") && is_sym(nk + 2, b":");
            if constructor || item_pattern(nk) {
                continue;
            }
            local_toks[nk] = true;
            // (the statement's `;`, then the block's `}`)
            let mut d = 0i32;
            let mut j = nk + 1;
            while j < toks.len() {
                if toks[j].0 == 1 {
                    match tok(j) {
                        b"(" | b"[" | b"{" => d += 1,
                        b")" | b"]" | b"}" => {
                            if d == 0 {
                                break;
                            }
                            d -= 1;
                        }
                        b";" if d == 0 => break,
                        _ => {}
                    }
                }
                j += 1;
            }
            if j >= toks.len() || tok(j) != b";" {
                continue;
            }
            let mut d = 0i32;
            let mut q = j + 1;
            while q < toks.len() {
                if toks[q].0 == 1 {
                    match tok(q) {
                        // (a block in it that declares a value of the name, `{ fn n() .. n() }`: the item there. A
                        // braced struct shadows no value)
                        b"{" if nested_names.iter().any(|(nm, b, ns)| *b == q && *ns != HOIST_NS_TYPE && nm.as_slice() == tok(nk)) => {
                            let mut e = 0i32;
                            while q < toks.len() {
                                if toks[q].0 == 1 && tok(q) == b"{" {
                                    e += 1;
                                } else if toks[q].0 == 1 && tok(q) == b"}" {
                                    e -= 1;
                                    if e == 0 {
                                        break;
                                    }
                                }
                                q += 1;
                            }
                        }
                        b"{" => d += 1,
                        b"}" => {
                            if d == 0 {
                                break;
                            }
                            d -= 1;
                        }
                        _ => {}
                    }
                } else if toks[q].0 == 0 && tok(q) == tok(nk) {
                    local_toks[q] = true;
                }
                q += 1;
            }
        }
        let mut at: Vec<(usize, usize)> = vec![]; // (トークン, renames の番号)
        // (not an attribute's tokens or a macro's name: `#[derive(Debug)]` / `write!(..)` beside a nested `struct Debug` /
        // `fn write`)
        let mut no_item = macro_ns_toks(&toks, s);
        let mut variants = None;
        if !lifted_anons.is_empty() {
            for &(_, variant) in variants.get_or_insert_with(|| enum_variant_decls(s, &toks)).iter() {
                no_item[variant] = true;
            }
        }
        // (nor a primitive type's associated item or a method / field: `$i::MIN` beside a nested `const MIN`
        // (num-traits' cast.rs) is i32's; `v.len()` beside a nested `fn len` is the method. A module's `inner::Foo`
        // is the nested item, and a range's `..MIN` too)
        let after_path = |k: usize| {
            // A qualified associated item such as <u32>::BITS or
            // <T as Trait>::LIMIT cannot refer to a block-local constant.
            if k >= 3 && is_sym(k - 3, b">") && is_sym(k - 2, b":") && is_sym(k - 1, b":")
                && toks[k - 2].2 == toks[k - 1].1
            {
                return true;
            }
            let mut root = k;
            while root >= 3 && is_sym(root - 1, b":") && is_sym(root - 2, b":")
                && toks[root - 2].2 == toks[root - 1].1 && toks[root - 3].0 == 0
            {
                root -= 3;
            }
            // The import binds the final name locally, but its path names
            // an item of the source module, even with a local homonym.
            if root < k && root > 0 && tok(root - 1) == b"use" { return true; }
            if root < k && matches!(tok(root), b"super" | b"crate" | b"self") {
                return true;
            }
            if root < k && matches!(tok(root), b"std" | b"core" | b"alloc")
                && !nested_names.iter().any(|(name, _, ns)| *ns != HOIST_NS_VALUE && name == tok(root))
            {
                return true;
            }
            // (and a primitive's module of std's by its imported name, `f64::consts::LN_2` after `use core::f64;`
            // beside a nested `const LN_2` (crypto-primes' float.rs))
            if root + 3 < k && matches!(tok(root), b"f32" | b"f64") && tok(root + 3) == b"consts" {
                return true;
            }
            // The module pass can qualify an imported atomic hint before this
            // pass lifts a same-named item out of the block.
            let atomic = if k >= 3 && tok(k) == b"spin_loop_hint" && tok(k - 3) == b"atomic"
                && is_sym(k - 1, b":") && is_sym(k - 2, b":")
            {
                k - 3
            } else {
                k
            };
            if atomic >= 6 && tok(atomic) == b"atomic" && tok(atomic - 3) == b"sync"
                && matches!(tok(atomic - 6), b"std" | b"core")
                && [1, 2, 4, 5].into_iter().all(|offset| is_sym(atomic - offset, b":"))
            {
                return true;
            }
            if k >= 3 && is_sym(k - 1, b":") && is_sym(k - 2, b":") && toks[k - 2].2 == toks[k - 1].1 {
                return matches!(
                    tok(k - 3),
                    b"i8" | b"i16" | b"i32" | b"i64" | b"i128" | b"isize" | b"u8" | b"u16" | b"u32" | b"u64" | b"u128" | b"usize" | b"f32"
                        | b"f64" | b"bool" | b"char" | b"str" | b"crate"
                );
            }
            k >= 1 && is_sym(k - 1, b".")
                && !(k >= 2 && is_sym(k - 2, b".") && toks[k - 2].2 == toks[k - 1].1)
        };
        // (nor a member an `impl` / `trait` block declares, `impl S { fn len(&self) .. }` beside a nested `fn len`: the
        // method the `.len()` calls keep their name for)
        let member_decl = hoist_member_decls(s, &toks);
        // (and a type's path to such a member, `Self::len()` / `L::len(&l)`: the member, as its declaration keeps its
        // name. A module's `inner::len` is the nested item still)
        // (a type's name, also as a crate's sources have it after their items took the crate's name, `zmij__Table`
        // (`const EXTRA_SHIFT: usize = ExpShiftTable::EXTRA_SHIFT;` in a fn of zmij's): a part of it starts in upper case)
        let type_name = |n: &[u8]| (0..n.len()).any(|i| n[i].is_ascii_uppercase() && (i == 0 || (i >= 2 && &n[i - 2..i] == b"__")));
        let members: LSet<&[u8]> = (0..toks.len()).filter(|&k| member_decl[k]).map(|k| tok(k)).collect();
        let member_ref = |k: usize| {
            k >= 3
                && tok(k - 1) == b":"
                && tok(k - 2) == b":"
                && (members.contains(tok(k)) || prefix.is_some_and(|p| p.members().contains(tok(k))))
                && (toks[k - 3].0 == 0 && (tok(k - 3) == b"Self" || type_name(tok(k - 3)))
                    // (and a qualified path's, `<RADIX_10p19_u64 as RadixType>::BaseDouble` of a crate's fn-local `type
                    //  BaseDouble = ..` (bigdecimal's radix.rs): the trait's associated type, not the alias)
                    || is_sym(k - 3, b">"))
        };
        let mut variant_ref = |k: usize| {
            if k < 3 || tok(k - 1) != b":" || tok(k - 2) != b":" {
                return false;
            }
            let mut owner = k - 3;
            if tok(owner) == b">" {
                let Some(open) = (3..owner).rev().take_while(|&i| tok(i) != b";")
                    .find(|&i| tok(i) == b"<" && tok(i - 1) == b":" && tok(i - 2) == b":"
                        && turbofish_end(&toks, s, i) == Some(owner)) else { return false };
                owner = open - 3;
            }
            let name = tok(owner);
            name == b"Self" || (toks[owner].0 == 0 && type_name(name)
                && (variants.get_or_insert_with(|| enum_variant_decls(s, &toks)).iter()
                    .any(|&(en, variant)| tok(en) == name && tok(variant) == tok(k))
                    || prefix.is_some_and(|p| p.variants().contains(&(name, tok(k))))))
        };
        // (each block once, with the names its renames change: a crate's text has hundreds of renames, many in one
        // block. A token's candidates are in the order of the renames, as `at`'s sort keeps them)
        let mut blocks: Vec<(usize, usize, LMap<&[u8], Vec<usize>>)> = vec![];
        {
            let mut block_at: LMap<usize, usize> = LMap::default();
            for (ri, r) in renames.iter().enumerate() {
                let e = *block_at.entry(r.0).or_insert_with(|| {
                    blocks.push((r.0, r.1, LMap::default()));
                    blocks.len() - 1
                });
                blocks[e].2.entry(r.2.as_slice()).or_default().push(ri);
            }
        }
        // (nor an enum's variant of the name, `enum ExprVerbatim { Become(Become), .. }` beside a nested `struct Become`
        // (prettyplease's `expr_verbatim`): a variant is no item, and its paths keep the name)
        // (by the token's own place: the `{` that holds it, back over the groups before it, is an `enum`'s, as
        // enum_variant_decls finds the enum after its name; then that enum's variants. A crate's text has many enums,
        // and most blocks' names are at no `{` / `,` / `]` at the top level of an enum's braces)
        let variant_decl_at = |k: usize| {
            if k == 0 || toks[k - 1].0 != 1 || !matches!(tok(k - 1), b"{" | b"," | b"]") {
                return false;
            }
            let (mut d, mut j) = (0i32, k);
            let open = loop {
                if j == 0 {
                    return false;
                }
                j -= 1;
                if toks[j].0 != 1 {
                    continue;
                }
                match s[toks[j].1] {
                    b')' | b']' | b'}' => d += 1,
                    b'(' | b'[' if d == 0 => return false,
                    b'{' if d == 0 => break j,
                    b'(' | b'[' | b'{' => d -= 1,
                    _ => {}
                }
            };
            // (the `enum Name` whose first `{` / `;` after the name is that brace)
            let mut e = open;
            let header = loop {
                if e == 0 {
                    break None;
                }
                e -= 1;
                if is_sym(e, b"{") || is_sym(e, b";") {
                    break None;
                }
                if toks[e].0 == 0 && tok(e) == b"enum" && e + 2 <= open && toks[e + 1].0 == 0 {
                    break Some(e);
                }
            };
            header.is_some_and(|e| {
                let close = brace_close(s, &toks, open);
                enum_variant_decls(s, &toks[e..(close + 1).min(toks.len())]).iter().any(|&(_, v)| v + e == k)
            })
        };
        for (open, close, names) in &blocks {
            let anon_local = lifted_anons.contains(open);
            for k in open + 1..*close {
                if toks[k].0 != 0 {
                    continue;
                }
                let Some(ris) = names.get(tok(k)) else { continue };
                if variant_decl_at(k) {
                    continue;
                }
                // A block-local item can start a path, but no module path leads into the block.
                let qualified = anon_local && k >= 2 && is_sym(k - 1, b":") && is_sym(k - 2, b":");
                // Labels and lifetime parameters have their own namespace, including raw labels.
                let before = &s[..toks[k].1];
                if !before.ends_with(b"'") && !before.ends_with(b"'r#") && !no_item[k] && !member_decl[k] && !member_ref(k) && !qualified
                    && !number_suffix(s, toks[k].1) && !after_path(k) && !variant_ref(k) && !hoist_field_label(&toks, s, k) && !assoc_binding_key(&toks, s, k) {
                    at.extend(ris.iter().map(|&ri| (k, ri)));
                }
            }
        }
        // (同じトークンに複数あれば、その位置を囲むいちばん内側の block のもの: Rust の名前の見え方と同じ。
        //  `fn m` in a fn's body beside another `fn m` in a block of it: the block's tokens take the block's name, or the
        //  two would be renamed alike on each redo)
        // (in the namespace the token is in, where its neighbours tell: `m(` / `fn m` a value, `m::` / `struct m` /
        // `-> m` a type. `fn m` beside `{ struct m {} m() }`: the call takes the fn's name, not the struct's)
        let tok_ns = |k| hoist_name_namespace(&toks, s, k);
        let fits = |k: usize, ri: usize| {
            let (a, b) = (tok_ns(k), rename_ns[ri]);
            a == HOIST_NS_BOTH || b == HOIST_NS_BOTH || a == b
        };
        // (a local's tokens keep the name, but for a type's use, `let _: n = n {};`: a `let` shadows no type. Not
        // `n <`, which is a comparison of the local, `if n < 3`, unless an annotation's, `x: n<u8>`)
        at.retain(|&(k, ri)| {
            // In `<X as Trait>::ITEM`, X belongs to the type namespace.
            // A nested function of that name cannot shadow the type.
            if rename_ns[ri] == HOIST_NS_VALUE && k > 0 && is_sym(k - 1, b"<")
                && k + 1 < toks.len() && tok(k + 1) == b"as"
                && turbofish_end(&toks, s, k - 1).is_some_and(|end| end + 2 < toks.len() && is_sym(end + 1, b":") && is_sym(end + 2, b":"))
            {
                return false;
            }
            if by_scope[ri] {
                return match scoped_bindings[k] {
                    NS_ANY => false,
                    NS_TYPE => rename_ns[ri] != HOIST_NS_TYPE,
                    NS_VALUE => rename_ns[ri] != HOIST_NS_VALUE,
                    _ => true,
                };
            }
            !local_toks[k] || (tok_ns(k) == HOIST_NS_TYPE && !(k + 1 < toks.len() && tok(k + 1) == b"<" && !(k >= 1 && tok(k - 1) == b":")))
        });
        // (a candidate of the other namespace stays only where none fits)
        let mut has_fit = vec![false; toks.len()];
        for &(k, ri) in &at {
            if fits(k, ri) {
                has_fit[k] = true;
            }
        }
        at.retain(|&(k, ri)| fits(k, ri) || !has_fit[k]);
        at.sort_by(|x, y| x.0.cmp(&y.0).then(renames[y.1].0.cmp(&renames[x.1].0)));
        at.dedup_by_key(|x| x.0);
        let foreign_decl = |k: usize| -> Option<usize> {
            let mut st = *foreign_items.get(&k)?;
            loop {
                if st >= 1 && toks[st - 1].0 == 0 && matches!(tok(st - 1), b"unsafe" | b"safe" | b"pub") {
                    st -= 1;
                } else if st >= 4 && is_sym(st - 1, b")") && toks[st - 2].0 == 0 && is_sym(st - 3, b"(") && tok(st - 4) == b"pub" {
                    // (`pub(crate)` / `pub(super)`: the attribute goes before it)
                    st -= 4;
                } else {
                    break;
                }
            }
            // (its attributes, back to the block's `{` or the previous item's `;`)
            let mut a = st;
            while a >= 1 && !(toks[a - 1].0 == 1 && matches!(tok(a - 1), b"{" | b";" | b"}")) {
                a -= 1;
                if toks[a].0 == 0 && tok(a) == b"link_name" {
                    return None;
                }
            }
            Some(st)
        };
        // Inline captures of hoisted constants and statics resolve to the innermost item of the name.
        // Ignore literal tokens protected from name resolution, including stringify! input.
        let mut captures: Vec<(usize, usize, usize)> = vec![]; // (the name's bytes in the source, renames の番号)
        for (ri, r) in renames.iter().enumerate() {
            if !format_values.contains(&(r.2.as_slice(), r.0)) {
                continue;
            }
            for k in r.0 + 1..r.1 {
                if toks[k].0 != 2 || no_item[k] {
                    continue;
                }
                let lit = tok(k);
                if !(lit.starts_with(b"\"") || lit.starts_with(b"r\"") || lit.starts_with(b"r#"))
                    || lit.len() < r.2.len() + 4 || !format_string_arg(&toks, s, k)
                {
                    continue;
                }
                let mut i = 0;
                while i < lit.len() {
                    if lit[i] == b'{' && lit.get(i + 1) == Some(&b'{') {
                        i += 2;
                        continue;
                    }
                    if lit[i] != b'{' {
                        i += 1;
                        continue;
                    }
                    // (one placeholder: its argument, `{NAME}` / `{NAME:>8}`, and its width and precision by name,
                    // `{x:>WIDTH$.PREC$}`)
                    let end = lit[i..].iter().position(|&c| c == b'}').map_or(lit.len(), |e| i + e);
                    let n = r.2.len();
                    if let Some(after_name) = lit[i + 1..end].strip_prefix(r.2.as_slice())
                        && (after_name.starts_with(b":") || after_name.iter().all(u8::is_ascii_whitespace))
                    {
                        captures.push((toks[k].1 + i + 1, toks[k].1 + i + 1 + n, ri));
                    }
                    if let Some(colon) = lit[i..end].iter().position(|&c| c == b':').map(|c| i + c) {
                        let mut j = colon + 1;
                        while j + n < end {
                            if lit[j..].starts_with(&r.2) && lit[j + n] == b'$' && !is_ident_cont(lit[j - 1]) {
                                captures.push((toks[k].1 + j, toks[k].1 + j + n, ri));
                                j += n;
                            }
                            j += 1;
                        }
                    }
                    i = end;
                }
            }
        }
        captures.sort_by(|x, y| x.0.cmp(&y.0).then(renames[y.2].0.cmp(&renames[x.2].0)));
        captures.dedup_by_key(|x| x.0);
        let mut next_capture = 0;
        let mut out = Vec::with_capacity(s.len() + 64);
        let mut last = 0;
        let mut edits = Vec::new();
        let track = spans.is_some() || tracks_tokens(s.len()) || prefix.is_some() || cols.is_some();
        for &(k, ri) in &at {
            let t = toks[k];
            while let Some(&(a, b, cri)) = captures.get(next_capture).filter(|c| c.0 < t.1) {
                next_capture += 1;
                if a < last {
                    continue;
                }
                out.extend_from_slice(&s[last..a]);
                out.extend_from_slice(&renames[cri].3);
                last = b;
                if track {
                    edits.push((a, b, renames[cri].3.len()));
                }
            }
            if let Some(st) = foreign_decl(k) {
                out.extend_from_slice(&s[last..toks[st].1]);
                let attr = format!("#[link_name = \"{}\"] ", String::from_utf8_lossy(&renames[ri].2));
                out.extend_from_slice(attr.as_bytes());
                last = toks[st].1;
                if track {
                    edits.push((last, last, attr.len()));
                }
            }
            let mut first = k;
            while first > 0 && matches!(tok(first - 1), b"ref" | b"mut") { first -= 1; }
            if is_shorthand_field(&toks, s, first, k, true) {
                out.extend_from_slice(&s[last..toks[first].1]);
                out.extend_from_slice(tok(k));
                out.extend_from_slice(b": ");
                last = toks[first].1;
                if track {
                    edits.push((last, last, tok(k).len() + 2));
                }
            }
            out.extend_from_slice(&s[last..t.1]);
            out.extend_from_slice(&renames[ri].3);
            last = t.2;
            if track {
                edits.push((t.1, t.2, renames[ri].3.len()));
            }
        }
        for &(a, b, cri) in captures.get(next_capture..).unwrap_or(&[]) {
            if a < last {
                continue;
            }
            out.extend_from_slice(&s[last..a]);
            out.extend_from_slice(&renames[cri].3);
            last = b;
            if track {
                edits.push((a, b, renames[cri].3.len()));
            }
        }
        out.extend_from_slice(&s[last..]);
        let renamed = String::from_utf8(out).ok()?;
        if owner_names.is_some() && renamed == src {
            return None;
        }
        // (名前を変えるトークンが無ければ (変えても同じなら) やり直さない: 同じ入力で回り続ける)
        if owner_names.is_none() && (renamed.as_str() == src || redo >= 8) {
            return hoist_plain(s, &moves, |a| anon_moves.get(&a).and_then(|open| anon_traits.get(open).map(Vec::as_slice)));
        }
        note_rewrite(s, renamed.as_bytes(), &edits);
        if let Some(cols) = cols.as_deref_mut() {
            cols.note(s, renamed.as_bytes(), &edits);
        }
        if let Some(p) = prefix {
            p.edits.borrow_mut().push(edits.clone());
        }
        if let Some(spans) = spans.as_deref_mut() {
            spans.rewrite(edits);
        }
        if owner_names.is_some() {
            return Some((renamed, vec![]));
        }
        return match hoist_parts_at(&renamed, redo + 1, None, crates, spans, prefix, cols) {
            Some(r) => Some(r),
            None => Some((renamed, vec![])),
        };
    }
    if owner_names.is_some() { return None; }
    hoist_plain(s, &moves, |a| anon_moves.get(&a).and_then(|open| anon_traits.get(open).map(Vec::as_slice)))
}

/// 移すものを空白にした本文と、移したもの
/// The `Self` tokens that name the constructor of the type around the item at toks[item.0..=item.1] of a fn body
/// (`Self(1)`, `let Self(n) = s;`, `.map(Self)`, `{ Self }`), each with the type's name: rustc lets such an item use
/// the constructor of an impl with no type parameters, and none of its types (E0401). body: the `{` of the outermost
/// fn body around the item. Not those of an impl or a trait in the item, which are its own
fn self_ctors<'a>(s: &'a [u8], toks: &[(u8, usize, usize)], item: (usize, usize), body: usize, out: &mut Vec<(usize, std::borrow::Cow<'a, [u8]>)>) {
    let tok = |k: usize| -> &'a [u8] { &s[toks[k].1..toks[k].2] };
    let sym = |k: usize, c: &[u8]| toks.get(k).is_some_and(|t| t.0 == 1 && s[t.1] == c[0]);
    let first = out.len();
    let mut k = item.0;
    while k < item.1.min(toks.len()) {
        if toks[k].0 != 0 {
            k += 1;
            continue;
        }
        match tok(k) {
            // (`impl` begins an item after another one, an attribute or `unsafe`: elsewhere it is a type, `-> impl Tr`)
            word @ (b"impl" | b"trait") if word == b"trait" || [b"{", b"}", b";", b"]"].iter().any(|c| sym(k - 1, *c)) || tok(k - 1) == b"unsafe" => {
                k = brace_close(s, toks, body_open(s, toks, k, item.1));
            }
            b"Self" => {
                // (a value where the tokens around it say so: a type is never before a `(`)
                let ends = sym(k + 1, b")") || sym(k + 1, b"}") || sym(k + 1, b";") || sym(k + 1, b",");
                // (a call's: `.map(Self)`, `apply(Self)`; not the type in `Fn(Self)` or `fn(Self)`)
                let argument = sym(k - 1, b"(") && toks[k - 2].0 == 0 && (k >= 3 && sym(k - 3, b".") || tok(k - 2) != b"fn" && tok(k - 2)[0].is_ascii_lowercase());
                if sym(k + 1, b"(") || ends && (sym(k - 1, b"{") || sym(k - 1, b";") || argument || tok(k - 1) == b"return") {
                    out.push((k, Default::default()));
                }
            }
            _ => {}
        }
        k += 1;
    }
    if out.len() == first {
        return;
    }
    let owner = || -> Option<std::borrow::Cow<'a, [u8]>> {
        // (the `{` around the fn, and the impl whose head is before it)
        let (mut depth, mut open) = (0u32, body);
        loop {
            open = open.checked_sub(1)?;
            if sym(open, b"}") {
                depth += 1;
            } else if sym(open, b"{") {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
        }
        let mut head = open.checked_sub(1)?;
        while tok(head) != b"impl" {
            // (past a const argument, `impl Tr<{ 0 }> for S {`)
            if sym(head, b"}") && (sym(head + 1, b">") || sym(head + 1, b",")) {
                let mut inner = 1;
                while inner > 0 {
                    head = head.checked_sub(1)?;
                    inner += i32::from(sym(head, b"}")) - i32::from(sym(head, b"{"));
                }
            } else if sym(head, b"{") || sym(head, b"}") || sym(head, b";") {
                return None;
            }
            head = head.checked_sub(1)?;
        }
        let words = (head + 1..open).take_while(|&j| tok(j) != b"where");
        let from = words.clone().find(|&j| tok(j) == b"for").map_or(head + 1, |j| j + 1);
        let end = words.last()? + 1;
        // (a plain path: neither the impl nor the type has arguments. Not of `Self`, which is an error of its own there)
        if from >= end || sym(head + 1, b"<") || !(from..end).all(|j| toks[j].0 == 0 && tok(j) != b"Self" || sym(j, b":")) {
            return None;
        }
        let name = &s[toks[from].1..toks[end - 1].2];
        // (on one line, whatever lines the head has it on: the lines after a `Self` keep their numbers)
        Some(if name.contains(&b'\n') { (from..end).flat_map(tok).copied().collect::<Vec<_>>().into() } else { name.into() })
    };
    match owner() {
        Some(name) => out[first..].iter_mut().for_each(|c| c.1 = name.clone()),
        None => out.truncate(first),
    }
}

fn hoist_plain<'a>(s: &[u8], moves: &[(usize, usize)], scope: impl Fn(usize) -> Option<&'a [&'a str]>) -> Option<(String, Vec<(usize, String)>)> {
    let mut out = s.to_vec();
    let mut parts: Vec<(usize, String)> = vec![];
    for &(a, b) in moves {
        let mut part = String::new();
        if let Some(traits) = scope(a) {
            part.push_str(HOIST_TRAIT_SCOPE);
            part.push_str(&traits.join(","));
            part.push_str("*/");
        }
        part.push_str(std::str::from_utf8(&s[a..b]).ok()?);
        parts.push((a, part));
        for x in &mut out[a..b] {
            if *x != b'\n' {
                *x = b' ';
            }
        }
    }
    note_blanking(s, &out, moves.to_vec());
    Some((String::from_utf8(out).ok()?, parts))
}

/// note_rewrite for a text whose ranges (any order, overlapping) were blanked in place
fn note_blanking(old: &[u8], new: &[u8], mut ranges: Vec<(usize, usize)>) {
    if !tracks_tokens(old.len()) {
        return;
    }
    ranges.sort_unstable();
    let mut edits: Vec<(usize, usize, usize)> = Vec::with_capacity(ranges.len());
    for (a, b) in ranges {
        match edits.last_mut() {
            Some(e) if a <= e.1 => {
                e.1 = e.1.max(b);
                e.2 = e.1 - e.0;
            }
            _ => edits.push((a, b, b - a)),
        }
    }
    note_rewrite(old, new, &edits);
}

/// `thread_local! { static N: T = init; }` を、スレッドごとの値を遅延初期化する関数と
/// 公開用の `const N: LocalKey<T>` に展開する。スロットを識別する内部キーだけを static にする。
/// 展開は 1 行に収め、後ろの行番号は変えない
pub fn expand_thread_local(src: &str) -> Option<String> {
    expand_thread_local_with_spans(src, None)
}

pub(crate) fn expand_thread_local_with_spans(src: &str, spans: Option<&mut MacroSpans>) -> Option<String> {
    if !src.contains("thread_local") {
        return None;
    }
    let s = src.as_bytes();
    let toks = tokenize_shared(s);
    // Keep generated bindings from shadowing names in the replayed initializer.
    let prefix = "__zust_tls_";
    let extra = src.match_indices(prefix)
        .map(|(at, _)| s[at + prefix.len()..].iter().take_while(|&&c| c == b'_').count() + 1)
        .max().unwrap_or(0);
    let local = format!("{prefix}{}", "_".repeat(extra));
    let is_sym = |k: usize, c: u8| k < toks.len() && toks[k].0 == 1 && s[toks[k].1] == c && toks[k].2 == toks[k].1 + 1;
    // (the tokens a..b; none when b <= a: `thread_local! { static X: ]` has no type before its end)
    let text = |a: usize, b: usize| -> String { if b <= a { String::new() } else { String::from_utf8_lossy(&s[toks[a].1..toks[b - 1].2]).into_owned() } };
    let mut out = String::new();
    let mut last = 0;
    let mut k = 0;
    let mut edits = Vec::new();
    let mut tok_edits = Vec::new();
    while k < toks.len() {
        let is_tl = toks[k].0 == 0 && &s[toks[k].1..toks[k].2] == b"thread_local".as_slice() && is_sym(k + 1, b'!');
        if !is_tl || !(is_sym(k + 2, b'{') || is_sym(k + 2, b'(')) {
            k += 1;
            continue;
        }
        // 閉じ括弧
        let mut d = 0i32;
        let mut e = k + 2;
        while e < toks.len() {
            if is_sym(e, b'{') || is_sym(e, b'(') || is_sym(e, b'[') {
                d += 1;
            } else if is_sym(e, b'}') || is_sym(e, b')') || is_sym(e, b']') {
                d -= 1;
                if d == 0 {
                    break;
                }
            }
            e += 1;
        }
        if e >= toks.len() {
            return None;
        }
        let mut end = toks[e].2;
        if is_sym(e + 1, b';') {
            end = toks[e + 1].2;
        }
        let mut expanded = String::new();
        let mut origins = Vec::new();
        let mut declaration_lines = Vec::new();
        let mut j = k + 3;
        while j < e {
            // [属性] [pub(..)] static NAME: TYPE = [const] INIT;
            while is_sym(j, b'#') {
                let mut d = 0i32;
                j += 1;
                while j < e {
                    if is_sym(j, b'[') {
                        d += 1;
                    } else if is_sym(j, b']') {
                        d -= 1;
                        if d == 0 {
                            j += 1;
                            break;
                        }
                    }
                    j += 1;
                }
            }
            let mut vis = String::new();
            let v0 = j;
            while j < e && !(toks[j].0 == 0 && &s[toks[j].1..toks[j].2] == b"static".as_slice()) {
                j += 1;
            }
            if j > v0 {
                vis = text(v0, j);
            }
            if j + 2 >= e || !is_sym(j + 2, b':') {
                return None;
            }
            // Keep each generated static on the declaration's line,
            // including when several are inside one invocation.
            declaration_lines.push((expanded.len(), toks[j].1));
            let name = text(j + 1, j + 2);
            let t0 = j + 3;
            let mut t1 = t0;
            while t1 < e && !is_sym(t1, b'=') {
                t1 += 1;
            }
            let ty = text(t0, t1);
            let mut i0 = t1 + 1;
            if i0 < e && toks[i0].0 == 0 && &s[toks[i0].1..toks[i0].2] == b"const".as_slice() {
                i0 += 1;
            }
            let mut i1 = i0;
            let mut d = 0i32;
            while i1 < e {
                if is_sym(i1, b'{') || is_sym(i1, b'(') || is_sym(i1, b'[') {
                    d += 1;
                } else if is_sym(i1, b'}') || is_sym(i1, b')') || is_sym(i1, b']') {
                    d -= 1;
                } else if d == 0 && is_sym(i1, b';') {
                    break;
                }
                i1 += 1;
            }
            if i1 == i0 {
                return None;
            }
            // Replay the initializer without comments so the expansion stays on one line.
            expanded.push_str(&format!(
                "static {name}__tk: __TlsKey = __TlsKey::new(); \
                 {vis} const {name}: ::std::thread::LocalKey<{ty}> = unsafe {{ ::std::thread::LocalKey::__new({name}__get) }}; \
                 #[allow(non_snake_case)] fn {name}__get({local}input: Option<&mut Option<{ty}>>) -> *const {ty} \
                 {{ let {local}slot = __exr_tls_slot::<{ty}>(&{name}__tk); if {local}slot.is_null() {{ return ::std::ptr::null(); }} \
                 unsafe {{ if (*{local}slot).is_none() {{ \
                 let {local}init = match {local}input {{ Some(input) => input.take(), None => None }}; \
                 let {local}value = match {local}init {{ Some(value) => value, None => {{ "
            ));
            for token in i0..i1 {
                if token > i0 && toks[token - 1].2 != toks[token].1 {
                    expanded.push(' ');
                }
                let (_, start, end) = toks[token];
                if let Some(spans) = spans.as_deref() {
                    origins.push((expanded.len(), spans.at(start)));
                }
                expanded.push_str(&String::from_utf8_lossy(&s[start..end]));
            }
            if let Some(spans) = spans.as_deref() {
                origins.push((expanded.len(), spans.at(toks[k].1)));
            }
            expanded.push_str(&format!(
                " }} }}; let old = core::mem::replace(&mut *{local}slot, Some({local}value)); \
                 __exr_tls_made::<{ty}>(&{name}__tk); core::mem::drop(old); }} (*{local}slot).as_ref().unwrap() as *const {ty} }} }} "
            ));
            j = i1 + 1;
        }
        // (`std::thread_local!` / `::std::thread_local!`: the path goes too)
        let mut ak = k;
        while ak >= 3 && is_sym(ak - 1, b':') && is_sym(ak - 2, b':') && toks[ak - 3].0 == 0 {
            ak -= 3;
        }
        if ak >= 2 && is_sym(ak - 1, b':') && is_sym(ak - 2, b':') {
            ak -= 2;
        }
        let a = toks[ak].1.max(last);
        out.push_str(&src[last..a]);
        let at = out.len();
        let flat = expanded.replace('\n', " ");
        let (mut generated, mut written) = (0, a);
        let mut remaining = origins.as_mut_slice();
        for (offset, start) in declaration_lines.into_iter().chain([(flat.len(), end)]) {
            out.push_str(&flat[generated..offset]);
            let split = remaining.partition_point(|(pos, _)| *pos < offset);
            let (before, after) = remaining.split_at_mut(split);
            for (pos, _) in before {
                *pos += out.len() - at - offset;
            }
            remaining = after;
            out.extend(s[written..start].iter().filter(|&&c| c == b'\n').map(|_| '\n'));
            written = start;
            generated = offset;
        }
        tok_edits.push((a, end, out.len() - at));
        if let Some(spans) = spans.as_deref() {
            origins.insert(0, (0, spans.at(a)));
            edits.push((a, end, out.len() - at, origins));
        }
        last = end;
        k = if is_sym(e + 1, b';') { e + 2 } else { e + 1 };
    }
    if last == 0 {
        return None;
    }
    out.push_str(&src[last..]);
    note_rewrite(s, out.as_bytes(), &tok_edits);
    if let Some(spans) = spans {
        for (start, end, len, origins) in edits.into_iter().rev() {
            spans.replace(start, end - start, len, origins);
        }
    }
    Some(out)
}

/// Which traits are in scope where, when two scopes (modules, or a module and the root) define traits of one name
/// (`mod a { trait M }`, `mod b { trait M }`): flattening renames them (`a__M`, `b__M`), but a method call `x.m()`
/// names no trait, and the call has to use the impl of the trait in scope at it. For each scope, its lines (1-based,
/// inclusive; the root is 1..=u32::MAX, the modules inside it narrower) and the flattened names of the traits of a
/// colliding name that are in scope there: defined in it, or brought in by `use` (also `as`, and globs). Empty when no
/// trait name collides (then nothing needs it).
pub fn trait_scopes(src: &str) -> Vec<(u32, u32, Vec<String>)> {
    trait_scopes_with(src, memchr::memmem::find(src.as_bytes(), b"mod").is_some())
}

/// The traits declared at the top level of the crate root (outside every module, fn body, block and impl), which a
/// method call anywhere at the root can use. A trait in a module or in a body is in scope only where it is declared or
/// imported, which zustc does not track for a method call on `()` (Program::unit_traits)
#[cold]
#[inline(never)]
pub fn root_traits(src: &str) -> Vec<String> {
    root_traits_in(src, &tokenize(src.as_bytes()))
}

/// root_traits, with src's tokens (`tokenize(src)`)
pub fn root_traits_in(src: &str, toks: &[(u8, usize, usize)]) -> Vec<String> {
    root_traits_depth(src, toks).0
}

/// root_traits_in, of the tokens of a part of src that starts at the root, and the depth of braces at its end
pub fn root_traits_depth(src: &str, toks: &[(u8, usize, usize)]) -> (Vec<String>, i32) {
    let s = src.as_bytes();
    let mut out = vec![];
    let mut depth = 0i32;
    for k in 0..toks.len() {
        let t = &s[toks[k].1..toks[k].2];
        if toks[k].0 == 1 && t.len() == 1 {
            match t[0] {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
        } else if depth == 0 && toks[k].0 == 0 && t == b"trait" && k + 1 < toks.len() && toks[k + 1].0 == 0 {
            out.push(String::from_utf8_lossy(&s[toks[k + 1].1..toks[k + 1].2]).into_owned());
        }
    }
    (out, depth)
}

/// trait_scopes, with whether src contains `mod` already known (one search of the text for both uses)
pub fn trait_scopes_with(src: &str, has_mod: bool) -> Vec<(u32, u32, Vec<String>)> {
    trait_scopes_in(src, has_mod, None)
}

/// trait_scopes_with, with src's tokens (`tokenize(src)`) when the caller has them already
pub fn trait_scopes_in(src: &str, has_mod: bool, src_toks: Option<&[(u8, usize, usize)]>) -> Vec<(u32, u32, Vec<String>)> {
    trait_scopes_for_crate(src, has_mod, src_toks, None)
}

pub fn trait_scopes_for_crate(src: &str, has_mod: bool, src_toks: Option<&[(u8, usize, usize)]>, root_module: Option<&str>) -> Vec<(u32, u32, Vec<String>)> {
    if !has_mod || !trait_names_may_collide(src) {
        return vec![];
    }
    resolve_trait_scopes::<false>(src, src_toks, root_module, &[], &[]).into_iter()
        .map(|(start, end, traits)| (start.0, end.0, traits)).collect()
}

/// A quick look before trait_scopes_for_crate tokenizes: the names after the word `trait` and any whitespace, newlines
/// too, by text. No name twice, nothing to do; most programs stop here. A comment after `trait` leaves it to the tokens.
/// A marker trait, `trait Sealed {}` (thiserror's three, each of its own module), is not counted: it has no item for a
/// scope to pick
fn trait_names_may_collide(src: &str) -> bool {
    if !src.contains("trait") {
        return false;
    }
    let b = src.as_bytes();
    let mut names: Vec<&str> = vec![];
    for (i, _) in match_indices_mm(src, "trait") {
        let before_ok = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
        let after = &src[i + 5..];
        if !before_ok || !after.starts_with(|c: char| c.is_whitespace() || c == '/') {
            continue;
        }
        let r = after.trim_start();
        if r.starts_with('/') {
            return true;
        }
        let n = &r[..r.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(r.len())];
        // (the body after the name, its bounds and its where clause: `{` and then `}`)
        let rest = &r[n.len()..];
        let marker = rest.find(['{', ';']).is_some_and(|k| rest.as_bytes()[k] == b'{' && rest[k + 1..].trim_start().starts_with('}'));
        if !n.is_empty() && !marker {
            names.push(n);
        }
    }
    names.sort_unstable();
    names.windows(2).any(|w| w[0] == w[1])
}

/// trait_scopes_for_crate of a program's dependency part, its crates each a `pub mod <name> { .. }`, one crate at a
/// time: a crate's `crate::` paths are its module's (wasm-bindgen's `use crate::convert::WasmAbi` in its
/// convert::slices), and only traits of one name in one crate collide (futures-core's two `Sealed`, ppmd-rust's
/// ppmd7 and ppmd8 `Records`), as in a crate's own program; a crate with none has no scopes. The lines are the part's
/// (the whole part's where it is not a sequence of such modules). `starts`: the line (from 0) where each crate's
/// module begins, as the build put them in the part: then only a crate whose trait names may collide is tokenized
/// (rw-derive's serde_core and serde_json, not memchr or itoa beside them). Without them, or where the part is not
/// those modules, the part's own tokens find the modules. `outer`: the tokens of a text the part is in, and where the
/// part starts in it (the crate's whole source, where another scan tokenized it): a crate's tokens are taken from them
pub fn trait_scopes_for_deps(src: &str, starts: &[u32], outer: Option<(&[(u8, usize, usize)], usize)>) -> Vec<(u32, u32, Vec<String>)> {
    // (no trait name twice in the whole part, none in a crate of it: the crates' texts are not cut out by their lines.
    // Most parts stop here, rw-errors' anyhow and thiserror, whose `trait Sealed {}` are markers)
    if !trait_names_may_collide(src) {
        return vec![];
    }
    // (by the crates' lines, each crate's text is looked at once)
    if let Some(scopes) = trait_scopes_by_crate_lines(src, starts, outer) {
        return scopes;
    }
    let b = src.as_bytes();
    let toks = tokenize(b);
    let word = |k: usize, w: &[u8]| k < toks.len() && toks[k].0 == 0 && &b[toks[k].1..toks[k].2] == w;
    let sym = |k: usize, c: u8| k < toks.len() && toks[k].0 == 1 && toks[k].2 == toks[k].1 + 1 && b[toks[k].1] == c;
    let mut out = vec![];
    let (mut k, mut at, mut line) = (0usize, 0usize, 0u32);
    while k < toks.len() {
        if !(word(k, b"pub") && word(k + 1, b"mod") && k + 2 < toks.len() && toks[k + 2].0 == 0 && sym(k + 3, b'{')) {
            return trait_scopes_for_crate(src, true, Some(&toks), None);
        }
        // (the module's closing `}`)
        let (mut depth, mut end) = (0i32, k + 3);
        loop {
            if sym(end, b'{') {
                depth += 1;
            } else if sym(end, b'}') {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            end += 1;
            if end >= toks.len() {
                return trait_scopes_for_crate(src, true, Some(&toks), None);
            }
        }
        let (lo, hi) = (toks[k].1, toks[end].2);
        line += count_newlines(&b[at..lo]) as u32;
        at = lo;
        let name = std::str::from_utf8(&b[toks[k + 2].1..toks[k + 2].2]).unwrap_or("");
        let text = &src[lo..hi];
        let last = 1 + count_newlines(text.as_bytes()) as u32;
        for (start, stop, traits) in trait_scopes_for_crate(text, true, None, Some(name)) {
            out.push((start + line, stop.min(last) + line, traits));
        }
        k = end + 1;
    }
    out
}

/// trait_scopes_for_deps by the crates' first lines: each crate's text is from its line to the next crate's, a
/// `pub mod <name> { .. }` and its newline. None where a text is not one such module (the tokens of the whole part
/// find them then)
fn trait_scopes_by_crate_lines(src: &str, starts: &[u32], outer: Option<(&[(u8, usize, usize)], usize)>) -> Option<Vec<(u32, u32, Vec<String>)>> {
    if starts.first() != Some(&0) {
        return None;
    }
    let b = src.as_bytes();
    let mut at = Vec::with_capacity(starts.len() + 1);
    at.push(0usize);
    for w in starts.windows(2) {
        if w[1] <= w[0] {
            return None;
        }
        let from = at[at.len() - 1];
        at.push(from + crate::newlines::after_nth(&b[from..], (w[1] - w[0]) as usize)?);
    }
    at.push(b.len());
    let mut out = vec![];
    for (k, &line) in starts.iter().enumerate() {
        let text = &src[at[k]..at[k + 1]];
        if !text.starts_with("pub mod ") || !text.trim_end().ends_with('}') {
            return None;
        }
        if !trait_names_may_collide(text) {
            continue;
        }
        let t = text.as_bytes();
        // (the outer text's tokens from the text's start to its end, at their places in it: the text ends at a line's
        // end, after its module's `}`, so none of them runs past it)
        let of_outer = outer.and_then(|(all, base)| {
            let (lo, hi) = (base + at[k], base + at[k + 1]);
            let (a, z) = (all.partition_point(|tok| tok.1 < lo), all.partition_point(|tok| tok.1 < hi));
            (a < z && all[z - 1].2 <= hi).then(|| all[a..z].iter().map(|&(kind, s, e)| (kind, s - lo, e - lo)).collect::<Vec<_>>())
        });
        let toks = of_outer.unwrap_or_else(|| tokenize(t));
        let word = |k: usize, w: &[u8]| k < toks.len() && toks[k].0 == 0 && &t[toks[k].1..toks[k].2] == w;
        let sym = |k: usize, c: u8| k < toks.len() && toks[k].0 == 1 && toks[k].2 == toks[k].1 + 1 && t[toks[k].1] == c;
        if !(word(0, b"pub") && word(1, b"mod") && toks.len() > 2 && toks[2].0 == 0 && sym(3, b'{')) {
            return None;
        }
        // (the module's closing `}`: the text's last token)
        let mut depth = 0i32;
        for e in 3..toks.len() {
            if sym(e, b'{') {
                depth += 1;
            } else if sym(e, b'}') {
                depth -= 1;
                if depth == 0 {
                    if e + 1 != toks.len() {
                        return None;
                    }
                    break;
                }
            }
        }
        if depth != 0 {
            return None;
        }
        let module = &text[..toks[toks.len() - 1].2];
        let name = std::str::from_utf8(&t[toks[2].1..toks[2].2]).unwrap_or("");
        // (the module's lines: the text's, which the next crate's line gives, less the white space's after its `}`)
        let lines = match starts.get(k + 1) {
            Some(next) => next - line,
            None => count_newlines(t) as u32,
        };
        let last = 1 + lines - count_newlines(&t[module.len()..]) as u32;
        // (trait_scopes_for_crate's, whose look at the names was the one above)
        for (start, stop, traits) in resolve_trait_scopes::<false>(module, Some(&toks), Some(name), &[], &[]) {
            out.push((start.0 + line, stop.0.min(last) + line, traits));
        }
    }
    Some(out)
}

/// A lexical source range and the selected traits in scope there.
pub type TraitScope = ((u32, u32), (u32, u32), Vec<String>);

pub fn selected_trait_scopes(
    src: &str, tokens: Option<&[(u8, usize, usize)]>, root_module: Option<&str>, crates: &[String], selected: &[&str],
) -> Vec<TraitScope> {
    if selected.is_empty() {
        return vec![];
    }
    resolve_trait_scopes::<true>(src, tokens, root_module, crates, selected)
}

/// A scope of resolve_trait_scopes at its tokens: its `{` (None for the root's) and its `}` (usize::MAX where none
/// closes it: the last token's place)
pub type TraitPlace = (Option<usize>, usize, Vec<String>);

// Raw names are three adjacent tokens. In particular, the `use` in
// `stringify!(r#use)` does not start an import extending to the next
// semicolon. Skipping those tokens could hide a closing module brace.
fn trait_scope_word(s: &[u8], toks: &[(u8, usize, usize)], k: usize) -> bool {
    let (kind, a, z) = toks[k];
    kind == 0 && matches!(&s[a..z], b"mod" | b"trait" | b"struct" | b"enum" | b"union" | b"type" | b"use")
        && !(k >= 2 && toks[k - 1].0 == 1 && toks[k - 1].2 == a && s[toks[k - 1].1] == b'#'
            && toks[k - 2].0 == 0 && toks[k - 2].2 == toks[k - 1].1 && &s[toks[k - 2].1..toks[k - 2].2] == b"r")
}

/// What resolve_trait_scopes reads of a source's tokens (its skeleton): each `{` and `}`, and each word it looks at
/// (`mod`, `trait`, `struct`, `enum`, `union`, `type`, `use`) with what it reads around one: whether a `pub` is
/// before it, the two tokens after it and, after a `use`, the tokens to its `;`. The other tokens it passes over.
/// Two sources of one skeleton have the same scopes, at the same of its entries: an edit that writes none of these (a
/// statement in a body, a field, a comment) keeps them. (the skeleton's bytes, and each entry's token)
pub fn trait_scope_skeleton(src: &str, toks: &[(u8, usize, usize)]) -> (Vec<u8>, Vec<u32>) {
    let s = src.as_bytes();
    let mut out = Vec::with_capacity(toks.len() / 4);
    let mut at = Vec::new();
    let put = |out: &mut Vec<u8>, k: usize| {
        let (kind, a, z) = toks[k];
        out.push(kind);
        out.extend_from_slice(&((z - a) as u32).to_le_bytes());
        out.extend_from_slice(&s[a..z]);
    };
    for (k, &(kind, a, z)) in toks.iter().enumerate() {
        if kind == 1 && z == a + 1 && matches!(s[a], b'{' | b'}') {
            out.push(s[a]);
            at.push(k as u32);
            continue;
        }
        if !trait_scope_word(s, toks, k) {
            continue;
        }
        out.push(b'w');
        put(&mut out, k);
        out.push(pub_before(toks, s, k) as u8);
        let next = (k + 3).min(toks.len());
        out.push((next - k - 1) as u8);
        for j in k + 1..next {
            put(&mut out, j);
        }
        if &s[a..z] == b"use" {
            let mut end = k + 1;
            while end < toks.len() && !(toks[end].0 == 1 && toks[end].2 == toks[end].1 + 1 && s[toks[end].1] == b';') {
                end += 1;
            }
            out.extend_from_slice(&((end - k - 1) as u32).to_le_bytes());
            for j in k + 1..end {
                put(&mut out, j);
            }
            out.push((end < toks.len()) as u8);
        }
        at.push(k as u32);
    }
    (out, at)
}

/// selected_trait_scopes's scopes at their tokens (TraitPlace)
pub fn selected_trait_places(
    src: &str, tokens: Option<&[(u8, usize, usize)]>, root_module: Option<&str>, crates: &[String], selected: &[&str],
) -> Vec<TraitPlace> {
    if selected.is_empty() {
        return vec![];
    }
    trait_scope_places::<true, false, false>(src, tokens, root_module, crates, selected)
}

/// Places as the entries of their skeleton (trait_scope_skeleton's `at`), as bytes: None where one is at a token that
/// is no entry's
pub fn trait_places_bytes(places: &[TraitPlace], at: &[u32]) -> Option<Vec<u8>> {
    let entry = |k: usize| at.binary_search(&u32::try_from(k).ok()?).ok().map(|e| e as u32);
    let mut out = Vec::new();
    out.extend_from_slice(&(places.len() as u32).to_le_bytes());
    for (open, close, traits) in places {
        let open = match open {
            None => u32::MAX,
            Some(k) => entry(*k)?,
        };
        let close = if *close == usize::MAX { u32::MAX } else { entry(*close)? };
        out.extend_from_slice(&open.to_le_bytes());
        out.extend_from_slice(&close.to_le_bytes());
        out.extend_from_slice(&(traits.len() as u32).to_le_bytes());
        for t in traits {
            out.extend_from_slice(&(t.len() as u32).to_le_bytes());
            out.extend_from_slice(t.as_bytes());
        }
    }
    Some(out)
}

/// trait_places_bytes read back, at the tokens of a source of the same skeleton (`at` its entries' tokens)
pub fn trait_places_of(b: &[u8], at: &[u32]) -> Option<Vec<TraitPlace>> {
    fn take<'a>(b: &'a [u8], pos: &mut usize, n: usize) -> Option<&'a [u8]> {
        let v = b.get(*pos..*pos + n)?;
        *pos += n;
        Some(v)
    }
    fn u32_at(b: &[u8], pos: &mut usize) -> Option<u32> {
        Some(u32::from_le_bytes(take(b, pos, 4)?.try_into().ok()?))
    }
    let pos = &mut 0;
    let token = |e: u32| at.get(e as usize).map(|&k| k as usize);
    let n = u32_at(b, pos)? as usize;
    let mut out = Vec::with_capacity(n.min(1 << 16));
    for _ in 0..n {
        let (open, close, count) = (u32_at(b, pos)?, u32_at(b, pos)?, u32_at(b, pos)? as usize);
        let open = if open == u32::MAX { None } else { Some(token(open)?) };
        let close = if close == u32::MAX { usize::MAX } else { token(close)? };
        let mut traits = Vec::with_capacity(count.min(1 << 16));
        for _ in 0..count {
            let len = u32_at(b, pos)? as usize;
            traits.push(std::str::from_utf8(take(b, pos, len)?).ok()?.to_owned());
        }
        out.push((open, close, traits));
    }
    (*pos == b.len()).then_some(out)
}

/// Places (TraitPlace) as the source ranges of TraitScope: (line, column in chars) of their tokens
pub fn trait_place_positions(src: &str, toks: &[(u8, usize, usize)], places: Vec<TraitPlace>) -> Vec<TraitScope> {
    // (the places' token offsets in order, each one's line counted from the one before it)
    let offset = |k: usize| toks[k.min(toks.len() - 1)].1;
    let mut offsets: Vec<usize> = places.iter().filter_map(|&(open, close, _)| Some([offset(open?), offset(close)])).flatten().collect();
    offsets.sort_unstable();
    offsets.dedup();
    let b = src.as_bytes();
    let (mut at, mut line) = (0, 1u32);
    let lines: Vec<u32> = offsets.iter().map(|&o| {
        line += count_newlines(&b[at..o]) as u32;
        at = o;
        line
    }).collect();
    let position = |k: usize| {
        let o = offset(k);
        let line = lines[offsets.binary_search(&o).unwrap_or_default()];
        let start = b[..o].iter().rposition(|&c| c == b'\n').map_or(0, |p| p + 1);
        (line, src[start..o].chars().count() as u32)
    };
    places.into_iter().map(|(open, close, traits)| match open {
        None => ((1, 0), (u32::MAX, u32::MAX), traits),
        Some(open) => (position(open), position(close), traits),
    }).collect()
}

/// The (line, column in chars) of each byte offset of src, the lines counted once in offset order
fn offset_positions(src: &str, offsets: &[usize]) -> Vec<(u32, u32)> {
    let mut order: Vec<_> = (0..offsets.len()).collect();
    order.sort_unstable_by_key(|&i| offsets[i]);
    let mut out = vec![(0, 0); offsets.len()];
    let (mut at, mut line, mut col) = (0, 1u32, 0u32);
    for i in order {
        let next = offsets[i];
        let text = &src[at..next];
        if let Some(last) = text.rfind('\n') {
            line += count_newlines(text.as_bytes()) as u32;
            col = text[last + 1..].chars().count() as u32;
        } else {
            col += text.chars().count() as u32;
        }
        out[i] = (line, col);
        at = next;
    }
    out
}

/// Places (TraitPlace) of a source of two parts, as bytes: the own part's tokens first (`own` of them, the other
/// part starting at a line's start, after `lines` lines), then another's that is the same at each read. A place at an
/// own token is kept as its entry of the own part's skeleton (`at`), as trait_places_bytes keeps it; one at the other
/// part's as its position there (`scopes`: trait_place_positions of the places), its line less the own part's. None
/// where an own token is no entry's
pub fn trait_part_places_bytes(places: &[TraitPlace], scopes: &[TraitScope], at: &[u32], own: usize, lines: u32) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    out.extend_from_slice(&(places.len() as u32).to_le_bytes());
    for ((open, close, traits), (from, to, _)) in places.iter().zip(scopes) {
        let mut end = |k: usize, (l, c): (u32, u32)| -> Option<()> {
            if k < own {
                out.push(1);
                out.extend_from_slice(&(at.binary_search(&u32::try_from(k).ok()?).ok()? as u32).to_le_bytes());
            } else {
                out.push(2);
                out.extend_from_slice(&l.checked_sub(lines)?.to_le_bytes());
                out.extend_from_slice(&c.to_le_bytes());
            }
            Some(())
        };
        match open {
            None => out.push(0),
            Some(k) => {
                end(*k, *from)?;
                end(*close, *to)?;
            }
        }
        out.extend_from_slice(&(traits.len() as u32).to_le_bytes());
        for t in traits {
            out.extend_from_slice(&(t.len() as u32).to_le_bytes());
            out.extend_from_slice(t.as_bytes());
        }
    }
    Some(out)
}

/// trait_part_places_bytes read back as scopes (TraitScope), for a source whose own part has the same skeleton (its
/// tokens `own_toks`, `at` its entries' tokens, `lines` its lines) and whose other part is the same
pub fn trait_part_scopes_of(b: &[u8], src: &str, own_toks: &[(u8, usize, usize)], at: &[u32], lines: u32) -> Option<Vec<TraitScope>> {
    fn take<'a>(b: &'a [u8], pos: &mut usize, n: usize) -> Option<&'a [u8]> {
        let v = b.get(*pos..*pos + n)?;
        *pos += n;
        Some(v)
    }
    fn u32_at(b: &[u8], pos: &mut usize) -> Option<u32> {
        Some(u32::from_le_bytes(take(b, pos, 4)?.try_into().ok()?))
    }
    // (an end: an own token's offset, or a position in the other part)
    enum End {
        Own(usize),
        At(u32, u32),
    }
    let pos = &mut 0;
    let end = |pos: &mut usize, tag: u8| -> Option<End> {
        match tag {
            1 => {
                let k = *at.get(u32_at(b, pos)? as usize)? as usize;
                Some(End::Own(own_toks.get(k)?.1))
            }
            2 => Some(End::At(u32_at(b, pos)?.checked_add(lines)?, u32_at(b, pos)?)),
            _ => None,
        }
    };
    let n = u32_at(b, pos)? as usize;
    let mut ends: Vec<Option<(End, End)>> = Vec::with_capacity(n.min(1 << 16));
    let mut traits_of = Vec::with_capacity(n.min(1 << 16));
    for _ in 0..n {
        let tag = *take(b, pos, 1)?.first()?;
        ends.push(match tag {
            0 => None,
            _ => {
                let from = end(pos, tag)?;
                let tag = *take(b, pos, 1)?.first()?;
                Some((from, end(pos, tag)?))
            }
        });
        let count = u32_at(b, pos)? as usize;
        let mut traits = Vec::with_capacity(count.min(1 << 16));
        for _ in 0..count {
            let len = u32_at(b, pos)? as usize;
            traits.push(std::str::from_utf8(take(b, pos, len)?).ok()?.to_owned());
        }
        traits_of.push(traits);
    }
    if *pos != b.len() {
        return None;
    }
    let offsets: Vec<usize> = ends.iter().flatten().flat_map(|(a, z)| [a, z]).filter_map(|e| match e {
        End::Own(o) => Some(*o),
        End::At(..) => None,
    }).collect();
    let mut own_at = offset_positions(src, &offsets).into_iter();
    let mut place = |e: &End| match *e {
        End::Own(_) => own_at.next().unwrap_or_default(),
        End::At(l, c) => (l, c),
    };
    Some(ends.iter().zip(traits_of).map(|(e, traits)| match e {
        None => ((1, 0), (u32::MAX, u32::MAX), traits),
        Some((a, z)) => (place(a), place(z), traits),
    }).collect())
}

#[test]
fn trait_imports_resolve_renames_per_crate_and_keep_the_first_binding() {
    let source = "\
pub mod first { pub trait Ext {} }
pub mod second { pub trait Ext {} }
pub mod consumer {
    pub mod inner {
        use alias::Ext;
        fn call() {}
    }
}
use alias::Ext;
fn here() {}
";
    let crates = ["first", "second", "consumer", ":alias=first", "consumer:alias=second", "consumer:alias=first"]
        .map(String::from);
    let scopes = selected_trait_scopes(source, None, None, &crates, &["first__Ext", "second__Ext"]);
    for (line, expected) in [(6, "second__Ext"), (10, "first__Ext")] {
        let position = (line, 4);
        let (_, _, visible) = scopes.iter().rev()
            .find(|(start, end, _)| *start <= position && position <= *end)
            .unwrap();
        assert_eq!(visible, &[expected]);
    }
}

#[test]
fn trait_imports_recheck_aliases_before_and_after_fixed_prefixes() {
    let source = "\
pub mod source { pub mod inner { pub trait Ext {} } }
pub mod facade { pub use crate::source as exported; }
pub mod other { pub trait Ext {} }
pub mod consumer {
    use crate::source::inner as other;
    use other::Ext;
    fn local_alias() {}
}
pub mod client {
    use crate::facade::exported::inner::Ext;
    fn through_reexport() {}
}
";
    let scopes = selected_trait_scopes(source, None, None, &[], &["source__inner__Ext", "other__Ext"]);
    for line in [7, 11] {
        let position = (line, 4);
        let (_, _, visible) = scopes.iter().rev()
            .find(|(start, end, _)| *start <= position && position <= *end)
            .unwrap();
        assert_eq!(visible, &["source__inner__Ext"], "line {line}");
    }
}

#[test]
fn named_module_alias_precedes_globs_across_reexports() {
    let source = "\
pub mod first { pub mod inner { pub trait Ext {} } }
pub mod second { pub mod inner { pub trait Ext {} } }
pub mod aliases { pub use crate::first::inner as picked; }
pub mod facade {
    pub use crate::aliases::*;
    pub use crate::second::inner as picked;
    pub use crate::first::inner as another;
}
pub mod client {
    use crate::facade::picked::Ext;
    fn selected() {}
}
pub mod neighbor {
    use crate::facade::another::Ext;
    fn selected() {}
}
";
    let scopes = selected_trait_scopes(source, None, None, &[], &["first__inner__Ext", "second__inner__Ext"]);
    for (line, expected) in [(11, "second__inner__Ext"), (15, "first__inner__Ext")] {
        let position = (line, 4);
        let (_, _, visible) = scopes.iter().rev()
            .find(|(start, end, _)| *start <= position && position <= *end)
            .unwrap();
        assert_eq!(visible, &[expected], "line {line}");
    }
}

#[test]
fn private_dependency_module_cannot_shadow_the_crate_import() {
    let source = "\
pub mod dep {
    #[macro_export]
    macro_rules! dep { () => {} }
    mod dep {}
    pub trait Extension {}
    pub trait Other {}
}
pub mod consumer {
    use dep::{dep, Extension};
    fn call() {}
}
";
    let crates = ["dep".to_string(), "consumer".to_string()];
    let scopes = selected_trait_scopes(source, None, Some("consumer"), &crates, &["dep__Extension"]);
    let position = (10, 4);
    let (_, _, visible) = scopes.iter().rev()
        .find(|(start, end, _)| *start <= position && position <= *end)
        .unwrap();
    assert_eq!(visible, &["dep__Extension"]);
}

fn resolve_trait_scopes<const LEXICAL: bool>(
    src: &str, src_toks: Option<&[(u8, usize, usize)]>, root_module: Option<&str>, crates: &[String], selected: &[&str],
) -> Vec<TraitScope> {
    let own;
    let toks: &[(u8, usize, usize)] = match src_toks {
        Some(t) => t,
        None => {
            own = tokenize_shared(src.as_bytes());
            &own
        }
    };
    let places = trait_scope_places::<LEXICAL, false, false>(src, Some(toks), root_module, crates, selected);
    trait_place_positions(src, toks, places)
}

fn trait_scope_places<const LEXICAL: bool, const NAMED_BORROW: bool, const FMT: bool>(
    src: &str, src_toks: Option<&[(u8, usize, usize)]>, root_module: Option<&str>, crates: &[String], selected: &[&str],
) -> Vec<TraitPlace> {
    let s = src.as_bytes();
    let own;
    let toks: &[(u8, usize, usize)] = match src_toks {
        Some(t) => t,
        None => {
            own = tokenize_shared(s);
            &own
        }
    };
    let tok = |k: usize| -> &[u8] { &s[toks[k].1..toks[k].2] };
    let is_sym = |k: usize, c: u8| toks[k].0 == 1 && s[toks[k].1] == c && toks[k].2 == toks[k].1 + 1;
    let is_id = |k: usize, w: &[u8]| toks[k].0 == 0 && tok(k) == w;
    // (the tokens the two walks below stop at, the braces and the words of trait_scope_skeleton: a few of a source's,
    // found once, by their first byte first. The walks pass over the others)
    let mut stops: Vec<usize> = Vec::with_capacity(toks.len() / 8);
    for (k, &(kind, a, _)) in toks.iter().enumerate() {
        let stop = match s[a] {
            b'{' | b'}' => kind == 1,
            b'm' | b't' | b's' | b'e' | b'u' => trait_scope_word(s, toks, k),
            _ => false,
        };
        if stop {
            stops.push(k);
        }
    }
    // (modules: path, opening `{`, closing `}`; as rename_module_collisions_fix finds them)
    let mut mods: Vec<(Vec<Vec<u8>>, usize, usize, bool)> = vec![];
    let mut stack: Vec<(usize, i32)> = vec![];
    // (traits: name, scope; usize::MAX is the root)
    let mut traits: Vec<(Vec<u8>, usize, bool)> = vec![];
    let mut types: Vec<(Vec<u8>, usize, bool)> = vec![];
    let mut depth = 0i32;
    // (the first token not read yet)
    let mut from = 0;
    for &k in &stops {
        if k < from {
            continue;
        }
        if is_id(k, b"mod") && k + 2 < toks.len() && toks[k + 1].0 == 0 && is_sym(k + 2, b'{') {
            let mut path = stack.last().map(|&(m, _)| mods[m].0.clone()).unwrap_or_default();
            path.push(tok(k + 1).to_vec());
            mods.push((path, k + 2, usize::MAX, LEXICAL && pub_before(toks, s, k)));
            stack.push((mods.len() - 1, depth));
            depth += 1;
            from = k + 3;
            continue;
        }
        if is_sym(k, b'{') {
            depth += 1;
        } else if is_sym(k, b'}') {
            depth -= 1;
            if stack.last().is_some_and(|&(_, d)| d == depth) {
                let (m, _) = stack.pop().unwrap();
                mods[m].2 = k;
            }
        } else if k + 1 < toks.len() && toks[k + 1].0 == 0
            && stack.last().map_or(!LEXICAL || depth == 0, |&(_, d)| d + 1 == depth)
        {
            let scope = stack.last().map_or(usize::MAX, |&(m, _)| m);
            if is_id(k, b"trait") {
                traits.push((tok(k + 1).to_vec(), scope, !LEXICAL || pub_before(toks, s, k)));
            } else if LEXICAL && toks[k].0 == 0 && matches!(tok(k), b"struct" | b"enum" | b"union" | b"type") {
                types.push((tok(k + 1).to_vec(), scope, pub_before(toks, s, k)));
            }
        }
    }
    // (the flattened name: `a__b__M`, or `M` at the root, which keeps its name)
    let flat = |m: usize, n: &[u8]| -> String {
        let mut v = String::new();
        if m != usize::MAX {
            for p in &mods[m].0 {
                v.push_str(&String::from_utf8_lossy(p));
                v.push_str("__");
            }
        }
        v.push_str(&String::from_utf8_lossy(n));
        v
    };
    let trait_key = |name: &[u8], module| {
        let collides = traits.iter().any(|(other, scope, _)| other == name && *scope != module);
        if LEXICAL {
            let qualified = flat(module, name);
            if selected.contains(&qualified.as_str()) {
                return Some(qualified);
            }
            let short = std::str::from_utf8(name).ok()?;
            return (!collides && selected.contains(&short)).then(|| short.to_owned());
        }
        collides.then(|| flat(module, name))
    };
    let keys: Vec<_> = traits.iter().filter_map(|(name, scope, public)| {
        Some((name.as_slice(), *scope, *public, trait_key(name, *scope)?))
    }).collect();
    if keys.is_empty() && !NAMED_BORROW && !FMT {
        return vec![];
    }
    // The lexical import fixed point resolves the same module paths repeatedly.
    // Keep the first declaration, as the positional lookup does.
    let mut modules_by_path: LMap<&[Vec<u8>], usize> = LMap::default();
    if LEXICAL {
        for (index, (path, ..)) in mods.iter().enumerate() {
            modules_by_path.entry(path.as_slice()).or_insert(index);
        }
    }
    let mod_of_path = |p: &[Vec<u8>]| -> Option<usize> {
        if p.is_empty() {
            return Some(usize::MAX);
        }
        if LEXICAL {
            modules_by_path.get(p).copied()
        } else {
            mods.iter().position(|m| m.0 == p)
        }
    };
    let scope_of = |k: usize| -> usize {
        // (the innermost module around token k: the last one opened before it that closes after it)
        let mut best = usize::MAX;
        for (i, m) in mods.iter().enumerate() {
            if m.1 < k && k < m.2 {
                best = i;
            }
        }
        best
    };
    let root_path: Vec<Vec<u8>> = root_module.into_iter().map(|name| name.as_bytes().to_vec()).collect();
    // The import fixed point revisits the same crate roots and external
    // names on every pass. Parse owner:alias=target once. Keep the first
    // match for each (owner, alias), including the empty root owner.
    let mut crate_roots = LMap::default();
    let mut externs = LMap::default();
    if LEXICAL {
        for entry in crates {
            crate_roots.insert(entry.as_bytes(), ());
            if let Some((scope, binding)) = entry.split_once(':')
                && let Some((alias, target)) = binding.split_once('=')
            {
                externs.entry((scope.as_bytes(), alias.as_bytes())).or_insert(target);
            }
        }
    }
    let resolve = |from: usize, segs: &[Vec<u8>]| -> Option<usize> {
        let mut base: Vec<Vec<u8>> = if from == usize::MAX { vec![] } else { mods[from].0.clone() };
        let crate_root = if LEXICAL && base.first().is_some_and(|root| crate_roots.contains_key(root.as_slice())) {
            base[..1].to_vec()
        } else {
            root_path.clone()
        };
        let mut rest = segs;
        if rest.first().is_some_and(|x| x.as_slice() == b"crate") {
            base.clone_from(&crate_root);
            rest = &rest[1..];
        } else if rest.first().is_some_and(|x| x.as_slice() == b"self") {
            rest = &rest[1..];
        } else if rest.first().is_some_and(|x| x.as_slice() == b"super") {
            while rest.first().is_some_and(|x| x.as_slice() == b"super") {
                base.pop();
                rest = &rest[1..];
            }
        } else {
            // (a relative path; failing that, from the crate root (edition 2015 style))
            let mut rel = base.clone();
            rel.extend(rest.iter().cloned());
            if let Some(m) = mod_of_path(&rel) {
                return Some(m);
            }
            base.clone_from(&crate_root);
            base.extend(rest.iter().cloned());
            return mod_of_path(&base).or_else(|| {
                if !LEXICAL {
                    return None;
                }
                let (first, tail) = rest.split_first()?;
                let owner = crate_root.first().map_or(&b""[..], Vec::as_slice);
                if let Some(target) = externs.get(&(owner, first.as_slice())) {
                    let mut path = vec![target.as_bytes().to_vec()];
                    path.extend_from_slice(tail);
                    return mod_of_path(&path);
                }
                mod_of_path(rest)
            });
        }
        base.extend(rest.iter().cloned());
        mod_of_path(&base)
    };
    let root_slot = mods.len();
    let slot_of = |sc: usize| if sc == usize::MAX { root_slot } else { sc };
    let mut visible = vec![Vec::new(); root_slot + 1];
    for (_, sc, _, key) in &keys {
        visible[slot_of(*sc)].push(key.clone());
    }
    // Import targets are lexical blocks or module bodies. Only module bindings can be re-exported.
    struct Import {
        scope: usize,
        module: usize,
        path: Vec<Vec<u8>>,
        name: Vec<u8>,
        binding: Vec<u8>,
        public: bool,
        direct: Option<usize>,
        prefixes: Vec<(usize, usize)>,
    }
    let mut uses = Vec::new();
    let mut blocks = Vec::<(usize, usize, usize)>::new(); // open, close, parent slot
    let mut scopes = vec![root_slot];
    let mut modules = mods.iter().enumerate().peekable();
    let mut module = usize::MAX;
    let mut from = 0;
    for &k in &stops {
        if k < from {
            continue;
        }
        if LEXICAL && is_sym(k, b'{') {
            if modules.peek().is_some_and(|(_, m)| m.1 == k) {
                module = modules.next().unwrap().0;
                scopes.push(module);
            } else {
                let slot = visible.len();
                blocks.push((k, usize::MAX, *scopes.last().unwrap()));
                visible.push(Vec::new());
                scopes.push(slot);
            }
        } else if LEXICAL && is_sym(k, b'}') && scopes.len() > 1 {
            let slot = scopes.pop().unwrap();
            if slot > root_slot {
                blocks[slot - root_slot - 1].1 = k;
            } else {
                module = scopes.iter().rev().copied().find(|&scope| scope < root_slot).unwrap_or(usize::MAX);
            }
        } else if LEXICAL && *scopes.last().unwrap() > root_slot && k + 1 < toks.len() && toks[k + 1].0 == 0
            && toks[k].0 == 0 && matches!(tok(k), b"struct" | b"enum" | b"union" | b"type")
        {
            // A type declared inside a block shadows a glob import in that
            // block regardless of the order of the two declarations.
            types.push((tok(k + 1).to_vec(), *scopes.last().unwrap(), false));
        } else if is_id(k, b"use") && (k + 1 == toks.len() || !is_sym(k + 1, b'<')) {
            let (scope, module) = if LEXICAL {
                (*scopes.last().unwrap(), module)
            } else {
                let module = scope_of(k);
                (slot_of(module), module)
            };
            let mut end = k + 1;
            while end < toks.len() && !is_sym(end, b';') {
                end += 1;
            }
            let mut items = vec![];
            use_walk(toks, s, k + 1, end, vec![], &mut items);
            let public = !LEXICAL || pub_before(toks, s, k);
            for (mut path, binding) in items {
                let name = if binding == b"*" {
                    b"*".to_vec()
                } else if let Some(name) = path.pop() {
                    name
                } else {
                    continue;
                };
                // Module declarations and crate roots are fixed across passes.
                // Only aliases and the walk after a resolved prefix can change.
                let direct = resolve(module, &path);
                let mut prefixes = Vec::new();
                if LEXICAL && direct.is_none() {
                    for len in (1..path.len()).rev() {
                        if let Some(target) = resolve(module, &path[..len]) {
                            prefixes.push((len, target));
                        }
                    }
                }
                uses.push(Import { scope, module, path, name, binding, public, direct, prefixes });
            }
            from = end + 1;
        }
    }
    // A private binding may be imported by a descendant of its module.
    let accessible = |from: usize, owner: usize, public: bool| {
        public || owner == usize::MAX || (from != usize::MAX && mods[from].0.starts_with(&mods[owner].0))
    };
    // Module aliases can also be introduced in a block or re-exported by another module.
    // Keep one id per spelling, in the same byte order as the sort below.
    // Every pass can then copy aliases without cloning strings or borrowing
    // names through the previous pass's lookup tables.
    let mut names: Vec<&[u8]> = Vec::new();
    if LEXICAL {
        names.extend(mods.iter().filter_map(|m| m.0.last().map(Vec::as_slice)));
        names.extend(uses.iter().map(|import| import.binding.as_slice()));
        names.sort_unstable();
        names.dedup();
    }
    let name_id: LMap<&[u8], usize> = names.iter().enumerate().map(|(k, &name)| (name, k)).collect();

    #[derive(PartialEq, Eq)]
    struct ModuleAlias {
        scope: usize,
        name: usize,
        target: usize,
        public: bool,
        glob: bool,
    }
    let mut aliases: Vec<ModuleAlias> = Vec::new();
    // Explicit imports of non-trait types can shadow traits from a glob.
    type TypeImport = (usize, Vec<u8>, bool);
    let mut type_imports: Vec<TypeImport> = Vec::new();
    // (scope, name, resolved trait, by a glob, public)
    type Imported = (usize, Vec<u8>, String, bool, bool);
    let mut imported: Vec<Imported> = vec![];
    // (the tables the fixed point reads, by scope (a slot: slot_of of a module) and name, each list in its table's
    // order: the passes look an entry up where they scanned the table)
    let mut traits_at: LMap<(usize, &[u8]), ()> = LMap::default();
    for (name, scope, _) in &traits {
        traits_at.insert((slot_of(*scope), name.as_slice()), ());
    }
    // A type with any public binding is accessible everywhere. Otherwise
    // all its bindings have the same test against the enclosing module.
    let mut types_at: LMap<(usize, &[u8]), bool> = LMap::default();
    for (name, scope, public) in &types {
        *types_at.entry((slot_of(*scope), name.as_slice())).or_default() |= *public;
    }
    let mut keys_in: LMap<usize, Vec<usize>> = LMap::default();
    for (k, (_, scope, _, _)) in keys.iter().enumerate() {
        keys_in.entry(slot_of(*scope)).or_default().push(k);
    }
    // (a module path's child modules: the modules one name longer)
    let mut children_of: LMap<&[Vec<u8>], Vec<usize>> = LMap::default();
    let mut child_by_name: LMap<(&[Vec<u8>], &[u8]), usize> = LMap::default();
    for (target, (path, ..)) in mods.iter().enumerate() {
        if let Some((name, parent)) = path.split_last() {
            children_of.entry(parent).or_default().push(target);
            if LEXICAL {
                // Like mod_of_path, prefer the first declaration of a path.
                child_by_name.entry((parent, name.as_slice())).or_insert(target);
            }
        }
    }
    // (a pass's: its aliases, type imports and imported traits by scope and name)
    #[derive(Default)]
    struct Ix<'a> {
        alias_in: LMap<usize, std::ops::Range<usize>>,
        type_import_at: LMap<(usize, &'a [u8]), bool>,
        imported_at: LMap<(usize, &'a [u8]), Vec<usize>>,
        imported_in: LMap<usize, Vec<usize>>,
    }
    fn index<'a>(aliases: &[ModuleAlias], type_imports: &'a [TypeImport], imported: &'a [Imported]) -> Ix<'a> {
        let mut ix = Ix::default();
        // The fixed point sorts aliases by (scope, name, ...). Both
        // lookup groups are contiguous, including shadowed glob aliases.
        for (k, alias) in aliases.iter().enumerate() {
            ix.alias_in.entry(alias.scope).or_insert(k..k).end = k + 1;
        }
        for (scope, name, public) in type_imports {
            *ix.type_import_at.entry((*scope, name.as_slice())).or_default() |= *public;
        }
        for (k, (scope, name, ..)) in imported.iter().enumerate() {
            ix.imported_at.entry((*scope, name.as_slice())).or_default().push(k);
            ix.imported_in.entry(*scope).or_default().push(k);
        }
        ix
    }
    // The sort orders names by spelling and explicit aliases before globs.
    // Search only this scope and stop at the first accessible match.
    let candidates = |aliases: &[ModuleAlias], ix: &Ix, scope: usize, name: &[u8]| {
        let mut range = ix.alias_in.get(&scope).cloned().unwrap_or_default();
        range.start += aliases[range.clone()].partition_point(|alias| names[alias.name] < name);
        range
    };
    let first_alias = |aliases: &[ModuleAlias], ix: &Ix, scope: usize, name: &[u8], ok: &dyn Fn(&ModuleAlias) -> bool| {
        for k in candidates(aliases, ix, scope, name) {
            let alias = &aliases[k];
            if names[alias.name] != name { break; }
            if ok(alias) { return Some(alias.target); }
        }
        None
    };
    let module_path = |module: usize| mods.get(module).map_or(&[][..], |m| m.0.as_slice());
    let child_module = |module, name: &[u8]| {
        child_by_name.get(&(module_path(module), name)).copied()
    };
    let module_binding = |aliases: &[ModuleAlias], ix: &Ix, from, module, name: &[u8]| {
        child_module(module, name)
            .filter(|&target| accessible(from, module, mods[target].3))
            .or_else(|| first_alias(aliases, ix, slot_of(module), name, &|alias| accessible(from, module, alias.public)))
    };
    let imported_module = |aliases: &[ModuleAlias], ix: &Ix, import: &Import| {
        let walk = |module, path: &[Vec<u8>]| {
            path.iter().try_fold(module, |module, name| module_binding(aliases, ix, import.module, module, name))
        };
        let mut scope = import.scope;
        if let Some((first, rest)) = import.path.split_first() {
            loop {
                if let Some(target) = first_alias(aliases, ix, scope, first, &|_| true) {
                    return walk(target, rest);
                }
                if scope <= root_slot {
                    break;
                }
                scope = blocks[scope - root_slot - 1].2;
            }
        }
        import.direct.or_else(|| {
            import.prefixes.iter().find_map(|&(len, module)| walk(module, &import.path[len..]))
        })
    };
    // (a name a scope defines or imports by name shadows the same name from a glob: `use a::*; use b::M;` is b's M)
    let named_in = |imported: &[Imported], aliases: &[ModuleAlias], ix: &Ix, sc, n: &[u8]| {
        n != b"_" && (
            traits_at.contains_key(&(sc, n))
            || ix.imported_at.get(&(sc, n)).is_some_and(|v| v.iter().any(|&k| !imported[k].3))
            || LEXICAL && (types_at.contains_key(&(sc, n))
                || ix.type_import_at.contains_key(&(sc, n))
                || candidates(aliases, ix, sc, n).next().is_some_and(|k| names[aliases[k].name] == n && !aliases[k].glob))
        )
    };
    // Recompute bindings at each step to account for named imports that shadow a glob's bindings.
    let max_passes = (uses.len() + 1) * (traits.len() + 1) + 1;
    // A glob can introduce the alias that changes its own resolution on
    // the next pass. Detect cycles by comparing the complete ordered state
    // with a checkpoint at powers of two. Skip whole periods only, so the
    // final bindings are identical to running the original pass limit.
    let mut checkpoint = None;
    let mut pass = 0;
    let ix = loop {
        let ix = index(&aliases, &type_imports, &imported);
        if pass >= max_passes { break ix; }
        let mut next: Vec<Imported> = vec![];
        let mut next_at: LMap<(usize, Vec<u8>, String), usize> = LMap::default();
        let mut next_aliases = Vec::new();
        let mut next_type_imports = Vec::new();
        let mut add = |import: &Import, name: Vec<u8>, key: String, glob: bool| {
            let at = (import.scope, name, key);
            match next_at.get(&at) {
                Some(&k) => {
                    let entry = &mut next[k];
                    entry.3 &= glob;
                    entry.4 |= import.public;
                }
                None => {
                    next_at.insert(at.clone(), next.len());
                    let (scope, name, key) = at;
                    next.push((scope, name, key, glob, import.public));
                }
            }
        };
        for import in &uses {
            let glob = import.name == b"*";
            if FMT && matches!(import.path.as_slice(), [root, module] if matches!(root.as_slice(), b"std" | b"core") && module == b"fmt") {
                for tr in ["Debug", "Display"] {
                    if glob || tr.as_bytes() == import.name {
                        let name = if glob { tr.as_bytes().to_vec() } else { import.binding.clone() };
                        add(import, name, tr.to_owned(), glob);
                    }
                }
                continue;
            }
            if NAMED_BORROW && matches!(import.path.as_slice(),
                [root, module] if matches!(root.as_slice(), b"std" | b"core") && module == b"borrow")
                && (glob || import.name == b"Borrow")
            {
                let name = if glob { b"Borrow".to_vec() } else { import.binding.clone() };
                add(import, name, "std::borrow::Borrow".to_owned(), glob);
                continue;
            }
            let Some(m) = (if LEXICAL { imported_module(&aliases, &ix, import) } else { import.direct }) else { continue };
            if LEXICAL && glob {
                let parent = module_path(m);
                next_aliases.extend(children_of.get(parent).map_or(&[][..], Vec::as_slice).iter().filter_map(|&target| {
                    let (path, _, _, public) = &mods[target];
                    let name = path.last()?;
                    accessible(import.module, m, *public).then(|| ModuleAlias {
                        scope: import.scope, name: name_id[name.as_slice()], target, public: import.public, glob,
                    })
                }));
                next_aliases.extend(aliases[ix.alias_in.get(&slot_of(m)).cloned().unwrap_or_default()].iter().filter(|alias| {
                    accessible(import.module, m, alias.public)
                }).map(|alias| ModuleAlias {
                    scope: import.scope, name: alias.name, target: alias.target, public: import.public, glob,
                }));
            } else if LEXICAL && import.binding != b"_" {
                if let Some(target) = module_binding(&aliases, &ix, import.module, m, &import.name) {
                    next_aliases.push(ModuleAlias { scope: import.scope, name: name_id[import.binding.as_slice()], target, public: import.public, glob });
                } else if traits_at.contains_key(&(slot_of(m), import.name.as_slice()))
                    || types_at.get(&(slot_of(m), import.name.as_slice())).is_some_and(|&public| accessible(import.module, m, public))
                    || ix.type_import_at.get(&(slot_of(m), import.name.as_slice())).is_some_and(|&public| accessible(import.module, m, public))
                {
                    next_type_imports.push((import.scope, import.binding.clone(), import.public));
                }
            }
            let shown = |k: &usize| {
                let (scope, name, _, from_glob, public) = &imported[*k];
                accessible(import.module, m, *public)
                    && !(*from_glob && named_in(&imported, &aliases, &ix, *scope, name))
                    && (name != b"_" || LEXICAL && glob)
            };
            let found: Vec<(Vec<u8>, String)> = if glob {
                let mut bindings = keys_in.get(&slot_of(m)).map_or(&[][..], Vec::as_slice).iter().map(|&k| &keys[k])
                    .filter(|(_, _, public, _)| accessible(import.module, m, *public))
                    .map(|(name, _, _, key)| (name.to_vec(), key.clone())).collect::<Vec<_>>();
                bindings.extend(ix.imported_in.get(&slot_of(m)).map_or(&[][..], Vec::as_slice).iter().filter(|k| shown(k))
                    .map(|&k| (imported[k].1.clone(), imported[k].2.clone())));
                bindings
            } else if traits_at.contains_key(&(slot_of(m), import.name.as_slice())) {
                keys_in.get(&slot_of(m)).map_or(&[][..], Vec::as_slice).iter().map(|&k| &keys[k])
                    .filter(|(name, _, public, _)| *name == import.name && accessible(import.module, m, *public))
                    .map(|(_, _, _, key)| (import.binding.clone(), key.clone())).collect()
            } else {
                ix.imported_at.get(&(slot_of(m), import.name.as_slice())).map_or(&[][..], Vec::as_slice).iter().filter(|k| shown(k))
                    .map(|&k| (import.binding.clone(), imported[k].2.clone())).collect()
            };
            for (name, key) in found {
                add(import, name, key, glob);
            }
        }
        // A cycle of glob imports must not keep adding the same module binding.
        next_aliases.sort_unstable_by(|a, b| {
            (a.scope, a.name, a.glob, a.target, a.public).cmp(&(b.scope, b.name, b.glob, b.target, b.public))
        });
        next_aliases.dedup();
        if next == imported && next_aliases == aliases && next_type_imports == type_imports {
            break ix;
        }
        drop(ix);
        if pass >= 4 && pass.is_power_of_two() {
            checkpoint = Some((pass, imported, aliases, type_imports));
        }
        pass += 1;
        if let Some((start, old, old_aliases, old_types)) = &checkpoint
            && *old == next && *old_aliases == next_aliases && *old_types == next_type_imports
        {
            let period = pass - start;
            pass = max_passes - (max_passes - pass) % period;
        }
        imported = next;
        aliases = next_aliases;
        type_imports = next_type_imports;
    };
    let mut glob_names = LMap::default();
    for (scope, name, key, glob, _) in &imported {
        // Rust currently permits a method of the first ambiguously
        // glob-imported trait, warning at its use.
        if LEXICAL && *glob && name != b"_" && glob_names.insert((*scope, name), ()).is_some() {
            continue;
        }
        if NAMED_BORROW && name != b"Borrow" {
            continue;
        }
        if !(*glob && named_in(&imported, &aliases, &ix, *scope, name)) && !visible[*scope].contains(key) {
            visible[*scope].push(key.clone());
        }
    }
    let ranges = std::iter::once((None, usize::MAX, root_slot))
        .chain(mods.iter().enumerate().map(|(i, m)| (Some(m.1), m.2, i)));
    let mut out: Vec<TraitPlace> = ranges.map(|(open, close, slot)| (open, close, visible[slot].clone())).collect();
    let mut inherited: Vec<_> = (0..visible.len()).collect();
    for (i, (open, close, parent)) in blocks.into_iter().enumerate() {
        let slot = root_slot + 1 + i;
        let parent = inherited[parent];
        let mut own = std::mem::take(&mut visible[slot]);
        own.retain(|tr| !visible[parent].contains(tr));
        if own.is_empty() {
            inherited[slot] = parent;
        } else {
            own.extend(visible[parent].iter().cloned());
            out.push((Some(open), close, own.clone()));
            visible[slot] = own;
        }
    }
    // (by the opening token, the root's first: the order of their places)
    out.sort_by_key(|&(start, _, _)| start);
    if LEXICAL && out.iter().all(|(_, _, traits)| traits.is_empty()) {
        out.clear();
    }
    out
}

/// Source range and visible formatting traits in a lexical scope.
pub type UseScope = ((u32, u32), (u32, u32), u8);

pub fn fmt_write_scopes(src: &str, tokens: Option<&[(u8, usize, usize)]>) -> Vec<UseScope> {
    trait_import_scopes(src, tokens, |path, binding| {
        // A glob can re-export the trait. A direct io::Write cannot
        // provide write_fmt on a String.
        let io = path.iter().any(|part| part == b"io");
        (!io && (binding == b"*" || path.last().is_some_and(|name| name == b"Write" || name == b"__FWr"))) as u8
    })
}

pub fn fmt_trait_scopes(src: &str, tokens: Option<&[(u8, usize, usize)]>) -> Vec<UseScope> {
    // (1 Display, 2 Debug, 4 Pointer, 8 LowerHex, 16 UpperHex, 32 Binary, 64 Octal, 128 LowerExp or UpperExp:
    // Program::fmt_imports_at)
    let mut scopes = trait_import_scopes(src, tokens, |path, binding| {
        if binding == b"*" && path.last().is_some_and(|last| last == b"fmt") {
            255
        } else if let [.., module, name] = path && module == b"fmt" {
            match name.as_slice() {
                b"Display" => 1,
                b"Debug" => 2,
                b"Pointer" => 4,
                b"LowerHex" => 8,
                b"UpperHex" => 16,
                b"Binary" => 32,
                b"Octal" => 64,
                b"LowerExp" | b"UpperExp" => 128,
                _ => 0,
            }
        } else {
            0
        }
    });
    // Reuse lexical module resolution for a glob that can bring in a
    // re-export. Keep the other formatting traits and direct imports.
    if src.contains('*') && src.contains("pub") {
        let owned;
        let toks = match tokens {
            Some(toks) => toks,
            None => { owned = tokenize(src.as_bytes()); &owned }
        };
        let places = trait_scope_places::<true, false, true>(src, Some(toks), None, &[], &[]);
        let direct = scopes.clone();
        for (lo, hi, traits) in trait_place_positions(src, toks, places) {
            let extra = traits.iter().fold(0, |mask, tr| mask | match tr.as_str() { "Display" => 1, "Debug" => 2, _ => 0 });
            if extra == 0 { continue; }
            let inherited = direct.iter().rev().find(|(start, end, _)| *start <= lo && lo <= *end).map_or(0, |s| s.2);
            scopes.push((lo, hi, extra | inherited));
        }
        scopes.sort_by_key(|s| s.0);
    }
    scopes
}

pub fn future_import_scopes(src: &str, tokens: Option<&[(u8, usize, usize)]>) -> Vec<UseScope> {
    trait_import_scopes(src, tokens, |path, binding| {
        let Some(root) = path.first() else { return 0 };
        if !matches!(root.as_slice(), b"std" | b"core") {
            return 0;
        }
        let future_module = |name: &[u8]| matches!(name, b"future" | b"rust_2024");
        u8::from(if binding == b"*" {
            path.last().is_some_and(|name| future_module(name))
        } else {
            matches!(path, [.., module, name] if future_module(module) && name == b"Future")
        })
    })
}

pub fn os_string_ext_scopes(src: &str, tokens: Option<&[(u8, usize, usize)]>) -> Vec<UseScope> {
    trait_import_scopes(src, tokens, |path, binding| {
        let [std, os, platform, rest @ ..] = path else { return 0 };
        if std != b"std" || os != b"os" {
            return 0;
        }
        let tail = match platform.as_slice() {
            b"unix" | b"wasi" => rest,
            b"hermit" | b"vxworks" if rest.first().is_some_and(|segment| segment == b"ext") => &rest[1..],
            _ => return 0,
        };
        // (`ffi::*`, `ffi::OsStringExt`, or the platform's prelude, which has it: tar's `use std::os::unix::prelude::*`)
        u8::from(matches!(tail, [module] if (module == b"ffi" || module == b"prelude") && binding == b"*")
            || matches!(tail, [module, name] if (module == b"ffi" || module == b"prelude") && name == b"OsStringExt"))
    })
}

/// The scopes that std's Borrow is imported in (`use std::borrow::Borrow;`, `.. as _`, a glob of `std::borrow`), as
/// borrow_mut_scopes (Program::borrow_scopes). A path is read by its last segments, as borrow_imports reads it:
/// `crate::std::borrow::Borrow` through the root's `extern crate std;` (uuid), `alloc::borrow::Borrow`
pub fn borrow_scopes(src: &str, tokens: Option<&[(u8, usize, usize)]>) -> Vec<UseScope> {
    trait_import_scopes(src, tokens, |path, binding| {
        u8::from(if binding == b"*" {
            path.last().is_some_and(|module| module == b"borrow")
        } else {
            matches!(path, [.., module, name] if module == b"borrow" && name == b"Borrow")
        })
    })
}

pub fn any_import_scopes(src: &str, tokens: Option<&[(u8, usize, usize)]>) -> Vec<UseScope> {
    trait_import_scopes(src, tokens, |path, binding| {
        u8::from(match path {
            [root, module, name] => matches!(root.as_slice(), b"std" | b"core") && module == b"any" && name == b"Any",
            [root, module] => matches!(root.as_slice(), b"std" | b"core") && module == b"any" && binding == b"*",
            _ => false,
        })
    })
}

pub fn borrow_mut_scopes(src: &str, tokens: Option<&[(u8, usize, usize)]>) -> Vec<UseScope> {
    trait_import_scopes(src, tokens, |path, binding| {
        u8::from(match path {
            [root, module, name] => matches!(root.as_slice(), b"std" | b"core") && module == b"borrow" && name == b"BorrowMut",
            [root, module] => matches!(root.as_slice(), b"std" | b"core") && module == b"borrow" && binding == b"*",
            _ => false,
        })
    })
}

pub fn borrow_name_scopes(src: &str, tokens: Option<&[(u8, usize, usize)]>) -> Vec<TraitScope> {
    let has_raw_prefix = memchr::memmem::find(src.as_bytes(), b"r#").is_some();
    let own;
    let tokens = match tokens {
        Some(tokens) if !has_raw_prefix => tokens,
        _ => {
            let mut shared = tokenize_shared(src.as_bytes());
            if has_raw_prefix {
                join_raw_alias_tokens(src.as_bytes(), &mut shared);
            }
            own = shared;
            &*own
        }
    };
    let places = trait_scope_places::<true, true, false>(src, Some(tokens), None, &[], &[]);
    trait_place_positions(src, tokens, places)
}

/// The std modules each of std's traits that its prelude does not have, and whose methods a program's type may have
/// another of the name beside, is in (std_trait_scopes). `__FWr` is std::fmt::Write, `Write` std::io's
const STD_TRAIT_MODULES: [(&[u8], &[&str]); 9] = [
    (b"ops", &["Add", "Sub", "Mul", "Div", "Rem", "BitAnd", "BitOr", "BitXor", "Shl", "Shr", "Neg", "Not", "AddAssign", "SubAssign",
        "MulAssign", "DivAssign", "RemAssign", "BitAndAssign", "BitOrAssign", "BitXorAssign", "ShlAssign", "ShrAssign",
        "Deref", "DerefMut", "Index", "IndexMut"]),
    (b"borrow", &["Borrow", "BorrowMut"]),
    (b"hash", &["Hash"]),
    (b"io", &["Read", "Write"]),
    (b"fmt", &["__FWr"]),
    (b"future", &["Future"]),
    (b"error", &["Error"]),
    (b"str", &["FromStr"]),
    (b"iter", &["Sum", "Product"]),
];

/// The bit of std_trait_scopes' masks of a scope with a glob import that may bring any trait
pub const ANY_TRAIT_IMPORT: u64 = 1 << 63;

/// A scope and the bits of the traits imported in it (std_trait_scopes)
pub type StdTraitScope = ((u32, u32), (u32, u32), u64);

/// The scopes that std's traits of the given names (63 at most, a bit each: STD_TRAIT_MODULES' names) are imported
/// in: by the trait's name wherever its path leads (`use crate::ops::Add;` of a re-export), by a glob of its module of
/// std's or of std::io's prelude, by a module's `use super::*;` of what its parent imports. ANY_TRAIT_IMPORT of
/// another glob that is not an enum's, and of what may as well bring a trait of the program's, for a name that one has
/// too (shared, by the names' bits): only the trait's path from std is surely std's
pub fn std_trait_scopes(src: &str, tokens: Option<&[(u8, usize, usize)]>, names: &[&str], shared: u64) -> Vec<StdTraitScope> {
    let bit = |keep: &dyn Fn(&str) -> bool| names.iter().take(63).enumerate().fold(0u64, |mask, (i, name)| mask | u64::from(keep(name)) << i);
    let own;
    let tokens = match tokens {
        Some(tokens) => tokens,
        None => {
            own = tokenize_shared(src.as_bytes());
            &own
        }
    };
    let text = |i: usize| tokens.get(i).map_or(&b""[..], |&(_, lo, hi)| &src.as_bytes()[lo..hi]);
    // (the names a `use .. as` gives a trait, which a `use` of the new name then imports)
    let aliases: Vec<(&[u8], u64)> = (0..tokens.len()).filter(|&i| text(i) == b"as").filter_map(|i| {
        let (name, alias) = (text(i.checked_sub(1)?), text(i + 1));
        let mask = bit(&|n| n.as_bytes() == name || n == "__FWr" && name == b"Write");
        (mask != 0 && alias != b"_").then_some((alias, mask))
    }).collect();
    let either = |mask: u64| if mask & shared == 0 { mask } else { mask & !shared | ANY_TRAIT_IMPORT };
    trait_import_scopes_in::<u64, true>(src, Some(tokens), |path, binding| {
        let Some(last) = path.last().map(Vec::as_slice) else { return 0 };
        let std = matches!(path[0].as_slice(), b"std" | b"core" | b"alloc");
        if binding == b"*" {
            // (a glob over an enum brings its variants)
            if last.first().is_some_and(u8::is_ascii_uppercase) {
                return 0;
            }
            if !std {
                return ANY_TRAIT_IMPORT;
            }
            let module = path.get(1).map_or(&b""[..], Vec::as_slice);
            let of = STD_TRAIT_MODULES.iter().find(|(name, _)| *name == module).map_or(&[][..], |(_, traits)| *traits);
            return either(bit(&|name| of.contains(&name)));
        }
        // (`fmt::Write` is not io's, nor `io::Write` fmt's; of another path either)
        let module = path.len().checked_sub(2).map_or(&b""[..], |i| path[i].as_slice());
        let direct = bit(&|name| match name {
            "__FWr" => last == b"__FWr" || last == b"Write" && module != b"io",
            "Write" => last == b"Write" && module != b"fmt",
            name => name.as_bytes() == last,
        });
        let aliased = aliases.iter().filter(|(alias, _)| *alias == last).fold(0, |mask, (_, aliased)| mask | aliased);
        (if std { direct } else { either(direct) }) | either(aliased)
    })
}

#[test]
fn std_trait_scopes_by_module() {
    let at = |src: &str, line: u32| {
        let scopes = std_trait_scopes(src, None, &["Add", "Write", "__FWr"], 0);
        scopes.iter().rev().find(|(lo, hi, _)| *lo <= (line, 0) && (line, 0) < *hi).unwrap().2
    };
    let src = "use std::ops::Add;\nmod a {\n fn f() {}\n}\nmod b { use super::*;\n fn f() {}\n}\nfn g() { use std::io::prelude::*;\n f()\n}\n";
    assert_eq!([1, 3, 6, 9].map(|line| at(src, line)), [1, 0, 1, 3]);
    assert_eq!(at("use std::fmt::Write;\n", 1), 4);
    assert_eq!(at("use fmt::Write as _;\n", 1), 4);
    assert_eq!(at("use crate::Color::*;\n", 1), 0);
    assert_eq!(at("use crate::prelude::*;\n", 1), ANY_TRAIT_IMPORT);
    assert_eq!(at("use std::fmt::{self, *};\n", 1), 4);
    assert_eq!(at("mod p { pub use std::ops::Add as Plus; }\nuse p::Plus;\n", 2), 1);
    // (a name the program gives a trait of its own)
    let shared = |src: &str| std_trait_scopes(src, None, &["Read", "Write"], 1)[0].2;
    assert_eq!(shared("use std::io::{Read, Write};\n"), 3);
    assert_eq!(shared("use dep::{Read, Write};\n"), 2 | ANY_TRAIT_IMPORT);
    assert_eq!(shared("use std::io::prelude::*;\n"), 2 | ANY_TRAIT_IMPORT);
    assert_eq!(shared("use dep::Read as _;\nuse std::io::Read;\n"), 1 | ANY_TRAIT_IMPORT);
}

fn trait_import_scopes(
    src: &str, tokens: Option<&[(u8, usize, usize)]>, mask: impl Fn(&[Vec<u8>], &[u8]) -> u8,
) -> Vec<UseScope> {
    trait_import_scopes_in::<u8, false>(src, tokens, mask)
}

/// trait_import_scopes, with SUPER a module's `use super::*;` as what the module around it imports, not by mask
fn trait_import_scopes_in<M, const SUPER: bool>(
    src: &str, tokens: Option<&[(u8, usize, usize)]>, mask: impl Fn(&[Vec<u8>], &[u8]) -> M,
) -> Vec<((u32, u32), (u32, u32), M)>
where
    M: Copy + Default + PartialEq + std::ops::BitOr<Output = M> + std::ops::BitAnd<Output = M> + std::ops::Not<Output = M>,
{
    let bytes = src.as_bytes();
    let own;
    let tokens = match tokens {
        Some(tokens) => tokens,
        None => {
            own = tokenize_shared(bytes);
            &own
        }
    };
    let text = |i: usize| tokens.get(i).map_or(&b""[..], |&(_, lo, hi)| &bytes[lo..hi]);
    // Most blocks inherit all imports. Defer line and column work
    // until we know which scopes a caller will actually look up.
    let mut scopes = vec![(0usize, src.len(), M::default())];
    let mut parents = vec![None];
    let mut stack = vec![0usize];
    // (the scopes with a `use super::*;`, each with the scope of the module around its own)
    let mut supers: Vec<(usize, usize)> = vec![];
    let mut i = 0;
    while i < tokens.len() {
        match text(i) {
            b"{" => {
                let module = i >= 2 && text(i - 2) == b"mod";
                parents.push(if module { None } else { stack.last().copied() });
                stack.push(scopes.len());
                scopes.push((tokens[i].1, src.len(), M::default()));
            }
            b"}" if stack.len() > 1 => {
                let scope = stack.pop().unwrap();
                scopes[scope].1 = tokens[i].1;
            }
            b"use" if text(i + 1) != b"<" => {
                let scope = *stack.last().unwrap();
                let end = (i + 1..tokens.len()).find(|&at| text(at) == b";").unwrap_or(tokens.len());
                let mut imports = vec![];
                use_walk(tokens, bytes, i + 1, end, vec![], &mut imports);
                for (path, binding) in imports {
                    if SUPER && binding == b"*" && matches!(path.as_slice(), [root] if root == b"super") {
                        let mut modules = stack.iter().rev().copied().filter(|&scope| parents[scope].is_none());
                        let _ = modules.next();
                        supers.extend(modules.next().map(|outer| (scope, outer)));
                        continue;
                    }
                    scopes[scope].2 = scopes[scope].2 | mask(&path, &binding);
                }
                i = end;
            }
            _ => {}
        }
        i += 1;
    }
    // (a scope is after those around it, so the module's own mask is whole here)
    supers.sort_unstable();
    for (scope, outer) in supers {
        scopes[scope].2 = scopes[scope].2 | scopes[outer].2;
    }
    let mut offsets = vec![];
    let mut masks = vec![];
    for (i, parent) in parents.into_iter().enumerate() {
        let inherited = parent.map_or(M::default(), |parent| scopes[parent].2);
        if parent.is_none() || scopes[i].2 & !inherited != M::default() {
            offsets.extend([scopes[i].0, scopes[i].1]);
            masks.push(scopes[i].2 | inherited);
        }
        scopes[i].2 = scopes[i].2 | inherited;
    }
    let positions = offset_positions(src, &offsets);
    masks.into_iter().enumerate().map(|(i, mask)| {
        let mut end = positions[2 * i + 1];
        if offsets[2 * i + 1] == src.len() {
            end.1 = u32::MAX;
        }
        (positions[2 * i], end, mask)
    }).collect()
}

#[test]
fn import_positions_use_char_columns_and_keep_open_modules() {
    let src = "mod m { fn 例() { use std::fmt::Write; { let x = \"é\"; } } }\nmod n {";
    assert_eq!(fmt_write_scopes(src, None), vec![
        ((1, 0), (2, u32::MAX), 0),
        ((1, 6), (1, 57), 0),
        ((1, 15), (1, 55), 1),
        ((2, 6), (2, u32::MAX), 0),
    ]);
    assert_eq!(fmt_write_scopes("", None), vec![((1, 0), (1, u32::MAX), 0)]);
}

/// For the traits `names` (by their own names, at most 63), the module scopes of src where each may be in scope for a
/// method call: (first line, last line, bits), the root 1..=u32::MAX first. Bit i when names[i] is written anywhere in
/// the module outside its inner modules (declared, imported by name, renamed or `as _`, implemented); bit 63 when one
/// of its `use` declarations has a glob that may bring traits (not one of a capitalized name: an enum's variants). It
/// errs towards in scope (rustc's import resolution is not followed), so a trait whose bit is clear surely is not:
/// `x.wrapping_sub(1)` of `x: &u64` in a module that never names a dependency's `WrappingSub` is u64's own method
pub fn trait_name_scopes(src: &str, tokens: Option<&[(u8, usize, usize)]>, names: &[&str]) -> Vec<(u32, u32, u64)> {
    trait_name_scopes_with::<false>(src, tokens, names, false, None)
        .into_iter().map(|(lo, hi, bits)| (lo.0, hi.0, bits)).collect()
}

/// Inclusive lexical source boundaries and the names mentioned in the module.
pub type TraitNameScope = ((u32, u32), (u32, u32), u64);

pub fn trait_name_position_scopes(src: &str, names: &[&str]) -> Vec<TraitNameScope> {
    trait_name_scopes_with::<true>(src, None, names, false, None)
}

/// trait_name_position_scopes of traits of the program (its own and its dependencies'), not std's: a glob of std's
/// brings none of them, and one of a module of src what that module has (its names, its globs', to a fixed point).
/// `use crate::strategy::*` brings no dependency's `SaturatingAdd` that no module it reaches names (proptest).
/// root: the module of src that is the crate's root, `pub mod proptest { .. }` of a library's, whose `crate::` it is
pub fn program_trait_name_position_scopes(src: &str, names: &[&str], root: Option<&str>) -> Vec<TraitNameScope> {
    trait_name_scopes_with::<true>(src, None, names, false, root.or(Some("")))
}

/// trait_name_scopes, with the names written inside an item's braces at a module's top level (a fn body's `use`)
/// kept to that item: a scope from the line after the module-level token before the item to its closing brace,
/// with the module's bits too. `fn other() { use m::Ext; }` brings Ext into no sibling fn. An item that starts on
/// the line another ends, and a macro's braces (`m! { .. }`, `macro_rules! m { .. }`), keep the module's
pub fn trait_name_block_scopes(src: &str, tokens: Option<&[(u8, usize, usize)]>, names: &[&str]) -> Vec<(u32, u32, u64)> {
    trait_name_scopes_with::<false>(src, tokens, names, true, None)
        .into_iter().map(|(lo, hi, bits)| (lo.0, hi.0, bits)).collect()
}

/// The traits declared inside braces, each with its line (of the `trait` token, from 1) and the innermost braces around
/// it but a module's (`{ mod m { trait T {} } use m::T; }`): the places (line from 1, column from 0) of the `{` and the
/// `}`. Not those of the modules outside any block
pub fn braced_traits<'a>(src: &'a str, tokens: &[(u8, usize, usize)]) -> Vec<(&'a str, u32, (u32, u32), (u32, u32))> {
    let s = src.as_bytes();
    let mut open: Vec<(usize, bool)> = vec![];
    let mut found: Vec<(usize, usize, usize)> = vec![];
    // (of each brace still open, the traits right in it)
    let mut inside: Vec<Vec<usize>> = vec![];
    for (k, &(kind, lo, hi)) in tokens.iter().enumerate() {
        if hi > s.len() {
            break;
        }
        if kind == 1 && hi == lo + 1 && s[lo] == b'{' {
            open.push((lo, k >= 2 && tokens[k - 1].0 == 0 && tokens[k - 2].0 == 0 && &s[tokens[k - 2].1..tokens[k - 2].2] == b"mod"));
            inside.push(vec![]);
        } else if kind == 1 && hi == lo + 1 && s[lo] == b'}' {
            open.pop();
            inside.pop().into_iter().flatten().for_each(|i| found[i].2 = lo);
        } else if kind == 0 && &s[lo..hi] == b"trait" && tokens.get(k + 1).is_some_and(|t| t.0 == 0 && t.2 <= s.len())
            && let Some(i) = open.iter().rposition(|&(_, module)| !module)
        {
            let brace = open[i].0;
            inside[i].push(found.len());
            found.push((k, brace, s.len()));
        }
    }
    let mut newlines = vec![];
    if !found.is_empty() {
        crate::newlines::each(s, |at| newlines.push(at));
    }
    let place = |at: usize| {
        let row = newlines.partition_point(|&end| end < at);
        let base = row.checked_sub(1).map_or(0, |last| newlines[last] + 1);
        (row as u32 + 1, src[base..at].chars().count() as u32)
    };
    let mut traits = Vec::with_capacity(found.len());
    for (k, lo, hi) in found {
        traits.push((&src[tokens[k + 1].1..tokens[k + 1].2], place(tokens[k].1).0, place(lo), place(hi)));
    }
    traits
}

#[test]
fn braced_traits_have_the_innermost_braces() {
    let src = "trait Top {}\nfn f() {\n  { trait A {} }\n  trait B { fn x(); }\n  mod m { trait C {} }\n}\nmod n { trait D {} }\n";
    assert_eq!(braced_traits(src, &tokenize(src.as_bytes())), [("A", 3, (3, 2), (3, 15)), ("B", 4, (2, 7), (6, 0)), ("C", 5, (2, 7), (6, 0))]);
}

pub const IO_TRAIT_NAMES: [&str; 4] = ["Read", "BufRead", "Write", "Seek"];

/// Imports that may make a standard I/O trait visible. A glob from another
/// module can re-export one, and a named import can use a re-export's alias.
pub fn io_trait_import_scopes(src: &str) -> Vec<UseScope> {
    let tokens = tokenize(src.as_bytes());
    let text = |(_, lo, hi): (u8, usize, usize)| &src.as_bytes()[lo..hi];
    let bit = |name: &[u8]| IO_TRAIT_NAMES.iter().position(|n| n.as_bytes() == name).map_or(0, |index| 1 << index);
    let aliases: Vec<_> = tokens.windows(3).filter_map(|steps| {
        let mask = bit(text(steps[0]));
        let alias = text(steps[2]);
        (mask != 0 && text(steps[1]) == b"as" && steps[2].0 == 0 && alias != b"_").then_some((alias, mask))
    }).collect();
    trait_import_scopes(src, Some(&tokens), |path, binding| {
        // A formatting import cannot bring any of the I/O traits into scope.
        if let [root, module, ..] = path
            && matches!(root.as_slice(), b"std" | b"core")
            && module == b"fmt"
        {
            return 0;
        }
        let Some(name) = path.last() else { return 0 };
        if binding == b"*" {
            // A glob over an enum introduces variants instead of traits.
            return if name.first().is_some_and(u8::is_ascii_uppercase) { 0 } else { 0b1111 };
        }
        aliases.iter().filter(|(alias, _)| *alias == name.as_slice())
            .fold(bit(name), |mask, (_, alias_mask)| mask | alias_mask)
    })
}

fn trait_name_scopes_with<const COLUMNS: bool>(
    src: &str, tokens: Option<&[(u8, usize, usize)]>, names: &[&str], blocks: bool, root: Option<&str>,
) -> Vec<TraitNameScope> {
    // (program's traits: a glob of a module of src brings what that module has; root, of the crate's root module
    // (`""` for src's top level))
    let program = root.is_some();
    let s = src.as_bytes();
    let own;
    let toks = match tokens {
        Some(t) => t,
        None => {
            own = tokenize_shared(s);
            &own
        }
    };
    let text = |k: usize| toks.get(k).map_or(&b""[..], |&(_, lo, hi)| &s[lo..hi]);
    let is_sym = |k: usize, c: u8| toks.get(k).is_some_and(|t| t.0 == 1 && t.2 == t.1 + 1 && s[t.1] == c);
    let newlines: Vec<usize> = memchr::memchr_iter(b'\n', src.as_bytes()).collect();
    let line_of = |k: usize| (newlines.partition_point(|&at| at < toks[k].1) + 1) as u32;
    let mut previous = (0u32, 0usize, 0u32);
    let mut position_of = |k: usize| {
        let offset = toks[k].1;
        let line = line_of(k);
        let column = if COLUMNS {
            let (base, column) = if previous.0 == line {
                (previous.1, previous.2)
            } else {
                ((line as usize).checked_sub(2).map_or(0, |last| newlines[last] + 1), 0)
            };
            let column = column + src[base..offset].chars().count() as u32;
            previous = (line, offset, column);
            column
        } else {
            0
        };
        (line, column)
    };
    let end_of_source = (u32::MAX, u32::MAX);
    let mut out: Vec<TraitNameScope> = vec![((1, 0), end_of_source, 0)];
    // (the names' first bytes and lengths: most identifiers are none of them, and are passed over by these alone)
    let mut first = [false; 256];
    let mut lens = 0u64;
    for n in names.iter().take(63) {
        if let Some(&b) = n.as_bytes().first() {
            first[b as usize] = true;
        }
        lens |= 1u64.checked_shl(n.len() as u32).unwrap_or(0);
    }
    let name_bit = |t: &[u8]| {
        if !first[t[0] as usize] || lens & 1u64.checked_shl(t.len() as u32).unwrap_or(0) == 0 {
            return 0;
        }
        names.iter().take(63).position(|n| n.as_bytes() == t).map_or(0, |index| 1 << index)
    };
    // (the open modules: scope, brace depth inside it)
    let mut stack: Vec<(usize, i32)> = vec![];
    // (blocks: the open item's braces at a module's top level, its scope and brace depth inside it; the module scope
    // of each; the line where the item before ended (`;`, `}`, a module's `{`) and the line of the next token after it)
    let mut block: Option<(usize, i32)> = None;
    let mut parents: Vec<(usize, usize)> = vec![];
    let mut boundary = 0u32;
    let mut item_line: Option<u32> = None;
    let mut nest = 0i32;
    let mut depth = 0i32;
    // (program: each scope's module name and parent module, None for the root and an item's braces; the globs, by
    // their scope, module and path)
    let mut modules: Vec<Option<(&[u8], usize)>> = vec![None];
    let mut globs: Vec<(usize, usize, Vec<Vec<u8>>)> = vec![];
    let mut k = 0;
    while k < toks.len() {
        let module = stack.last().map_or(0, |&(sc, _)| sc);
        let scope = block.map_or(module, |(sc, _)| sc);
        let module_depth = stack.last().map_or(0, |&(_, d)| d);
        let top = blocks && block.is_none() && depth == module_depth;
        if top {
            item_line.get_or_insert_with(|| line_of(k));
        }
        if toks[k].0 == 0 {
            let t = text(k);
            if block.is_none() && t == b"mod" && toks.get(k + 1).is_some_and(|x| x.0 == 0) && is_sym(k + 2, b'{') {
                out.push((position_of(k + 2), end_of_source, 0));
                if program {
                    modules.push(Some((text(k + 1), module)));
                }
                depth += 1;
                stack.push((out.len() - 1, depth));
                boundary = line_of(k + 2);
                item_line = None;
                k += 3;
                continue;
            }
            if t == b"use" && !is_sym(k + 1, b'<') {
                let end = (k + 1..toks.len()).find(|&e| is_sym(e, b';')).unwrap_or(toks.len());
                for g in k + 1..end {
                    if toks[g].0 == 0 {
                        out[scope].2 |= name_bit(text(g));
                    } else if is_sym(g, b'*') && !program {
                        // (the path segment before the glob's `::`)
                        let seg = (k + 1..g).rev().find(|&p| toks[p].0 == 0).map(text);
                        if !seg.is_some_and(|w| w.first().is_some_and(u8::is_ascii_uppercase)) {
                            out[scope].2 |= 1 << 63;
                        }
                    }
                }
                if program && (k + 1..end).any(|g| is_sym(g, b'*')) {
                    let mut imports = vec![];
                    use_walk(toks, s, k + 1, end, vec![], &mut imports);
                    // (not one of a capitalized name: an enum's variants)
                    globs.extend(imports.into_iter().filter(|(path, binding)| {
                        binding == b"*" && !path.last().is_some_and(|w| w.first().is_some_and(u8::is_ascii_uppercase))
                    }).map(|(path, _)| (scope, module, path)));
                }
                // Braces in a grouped import belong to this scope.
                if top && nest == 0 && end < toks.len() {
                    boundary = line_of(end);
                    item_line = None;
                }
                k = end + 1;
                continue;
            }
            // A qualified path in an impl header or type annotation does
            // not bring the trait into scope. Imports were handled above.
            if k < 2 || !is_sym(k - 1, b':') || !is_sym(k - 2, b':') {
                out[scope].2 |= name_bit(t);
            }
        } else if is_sym(k, b'{') {
            depth += 1;
            // (a macro's braces, what it expands to may be at the module's top level; an item that starts on the
            // line another ends, which a line cannot tell apart from it)
            let macro_body = k > 0 && (is_sym(k - 1, b'!') || (k > 1 && is_sym(k - 2, b'!')));
            if top && nest == 0 && !macro_body && item_line.is_some_and(|line| line > boundary) {
                out.push(((boundary + 1, 0), end_of_source, 0));
                if program {
                    modules.push(None);
                }
                parents.push((out.len() - 1, module));
                block = Some((out.len() - 1, depth));
            }
        } else if is_sym(k, b'}') {
            if let Some((sc, d)) = block
                && d == depth
            {
                out[sc].1 = position_of(k);
                block = None;
            } else if block.is_none()
                && let Some(&(sc, d)) = stack.last()
                && d == depth
            {
                out[sc].1 = position_of(k);
                stack.pop();
            }
            depth -= 1;
            if blocks && block.is_none() && depth == stack.last().map_or(0, |&(_, d)| d) {
                boundary = line_of(k);
                item_line = None;
                nest = 0;
            }
        } else if top {
            if is_sym(k, b'(') || is_sym(k, b'[') {
                nest += 1;
            } else if is_sym(k, b')') || is_sym(k, b']') {
                nest -= 1;
            } else if is_sym(k, b';') && nest == 0 {
                boundary = line_of(k);
                item_line = None;
            }
        }
        k += 1;
    }
    if !globs.is_empty() {
        // (the module a path names from module at, None where it leaves the modules of src)
        let step = |at: usize, segment: &[u8]| match segment {
            b"self" => Some(at),
            b"super" => modules[at].map(|(_, parent)| parent),
            name => (0..modules.len()).find(|&m| modules[m].is_some_and(|(n, parent)| n == name && parent == at)),
        };
        // (the crate's root: a library's `pub mod NAME {` wrapping the crate, at src's top level)
        let crate_root = root.filter(|name| !name.is_empty()).map_or(Some(0), |name| {
            (1..modules.len()).find(|&m| modules[m].is_some_and(|(n, parent)| n == name.as_bytes() && parent == 0))
        });
        // (each glob's scope and module, bit 63 where it is not of src's; none of std's)
        let targets: Vec<(usize, Option<usize>)> = globs.iter().filter_map(|(scope, module, path)| {
            let (first, rest) = path.split_first()?;
            let start = if first.as_slice() == b"crate" { crate_root } else { step(*module, first.as_slice()) };
            if start.is_none() && matches!(first.as_slice(), b"std" | b"core" | b"alloc") {
                return None;
            }
            Some((*scope, start.and_then(|at| rest.iter().try_fold(at, |at, segment| step(at, segment.as_slice())))))
        }).collect();
        loop {
            let mut changed = false;
            for &(scope, target) in &targets {
                let bits = target.map_or(1 << 63, |m| out[m].2);
                changed |= out[scope].2 | bits != out[scope].2;
                out[scope].2 |= bits;
            }
            if !changed {
                break;
            }
        }
    }
    // (an item's scope has its module's traits too)
    for (sc, parent) in parents {
        out[sc].2 |= out[parent].2;
    }
    out
}

/// The qualifier and partial name at the cursor in an unfinished `use` tree.
pub fn use_completion_path(source: &str, cursor: usize) -> Option<(Vec<String>, &str)> {
    let before = source.get(..cursor)?;
    if !before.contains("use") {
        return None;
    }
    let mut toks = tokenize(before.as_bytes());
    let token = |(_, start, end)| &before[start..end];
    let start = match toks.last().copied() {
        Some((0, start, end)) if end == cursor && &before[start..end] != "use" => {
            toks.pop();
            start
        }
        _ => cursor,
    };
    let last = *toks.last()?;
    if !matches!(token(last), "use" | ":" | "{" | ",")
        || !before[last.2..start].chars().all(char::is_whitespace)
    {
        return None;
    }
    if token(last) == ":" && !before[..last.1].ends_with(':') {
        return None;
    }
    let use_token = toks.iter().rposition(|&t| matches!(token(t), "use" | ";"))?;
    if token(toks[use_token]) != "use" {
        return None;
    }
    // Model the slot as an empty identifier so the import walker reads incomplete groups.
    toks.push((0, start, start));
    let mut imports = Vec::new();
    use_walk(&toks, before.as_bytes(), use_token + 1, toks.len(), vec![], &mut imports);
    let (mut path, _) = imports.pop()?;
    if !path.pop()?.is_empty() {
        return None;
    }
    let path = path.into_iter().map(String::from_utf8).collect::<Result<_, _>>().ok()?;
    Some((path, &before[start..]))
}

/// The names a `use` tree brings in: (the path, the name used). `*` for a glob. (a tree walk: the current prefix,
/// the position)
pub(crate) fn use_walk(
    toks: &[(u8, usize, usize)],
    s: &[u8],
    j: usize,
    end: usize,
    prefix: Vec<Vec<u8>>,
    out: &mut Vec<(Vec<Vec<u8>>, Vec<u8>)>,
) -> usize {
    use_walk_in(toks, s, j, end, prefix, out, &mut vec![])
}

/// use_walk, and the places in out of the `self` entries (`use a::m::{self};`), which bring the type namespace only:
/// the module or the type m, not a fn m beside it
pub(crate) fn use_walk_in(
    toks: &[(u8, usize, usize)],
    s: &[u8],
    j: usize,
    end: usize,
    prefix: Vec<Vec<u8>>,
    out: &mut Vec<(Vec<Vec<u8>>, Vec<u8>)>,
    selfs: &mut Vec<usize>,
) -> usize {
    use_walk_leaves(toks, s, j, end, prefix, false, out, &mut |index, self_item, _| {
        if self_item {
            selfs.push(index);
        }
    })
}

/// Report each leaf's `self` and absolute-path flags along with the ordinary use path.
pub(crate) fn use_walk_leaves(
    toks: &[(u8, usize, usize)],
    s: &[u8],
    mut j: usize,
    end: usize,
    prefix: Vec<Vec<u8>>,
    absolute_prefix: bool,
    out: &mut Vec<(Vec<Vec<u8>>, Vec<u8>)>,
    leaf: &mut impl FnMut(usize, bool, bool),
) -> usize {
    let tk = |k: usize| -> &[u8] { &s[toks[k].1..toks[k].2] };
    let mut path = prefix.clone();
    // (path is prefix and what follows it: put back to prefix by its length, not copied again)
    let mut absolute = absolute_prefix;
    while j < end {
        let t = tk(j);
        if toks[j].0 == 0 {
            // (`self` first in a tree is the prefix itself: `use super::Sign::{self, Minus};` brings `Sign` (num-bigint),
            // `use crate::util::{alphabet::{self, ByteClasses}};` the module `alphabet`, as `self as x` brings it as x)
            if t == b"self" && path.len() == prefix.len() && !prefix.is_empty() && !(j + 1 < end && tk(j + 1) == b":") {
                let as_x = j + 2 < end && toks[j + 1].0 == 0 && tk(j + 1) == b"as";
                // (`use super::{self};` names no item: left as it was)
                let kw_prefix = prefix.last().is_some_and(|p| matches!(p.as_slice(), b"self" | b"super" | b"crate"));
                if as_x || !kw_prefix {
                    let local = if as_x { tk(j + 2).to_vec() } else { prefix.last().cloned().unwrap_or_default() };
                    leaf(out.len(), true, absolute);
                    out.push((prefix.clone(), local));
                    path.truncate(prefix.len());
                    absolute = absolute_prefix;
                    j += if as_x { 3 } else { 1 };
                    continue;
                }
            }
            if t == b"as" {
                // 別名
                if j + 1 < end {
                    let alias = tk(j + 1).to_vec();
                    leaf(out.len(), false, absolute);
                    out.push((path.clone(), alias));
                    path.truncate(prefix.len());
                    absolute = absolute_prefix;
                    j += 2;
                    continue;
                }
            }
            path.push(t.to_vec());
            j += 1;
            let next_is_sep = j + 1 < end && tk(j) == b":" && tk(j + 1) == b":";
            let next_is_as = j < end && toks[j].0 == 0 && tk(j) == b"as";
            if !next_is_sep && !next_is_as {
                let last = path.last().cloned().unwrap_or_default();
                leaf(out.len(), false, absolute);
                out.push((path.clone(), last));
                path.truncate(prefix.len());
                absolute = absolute_prefix;
            }
        } else if t == b":" {
            absolute |= path.is_empty();
            j += 1;
        } else if t == b"{" {
            j = use_walk_leaves(toks, s, j + 1, end, path.clone(), absolute, out, leaf);
            path.truncate(prefix.len());
            absolute = absolute_prefix;
        } else if t == b"}" {
            return j + 1;
        } else {
            // `,` / `*` (`use m::*`: 名前の代わりに `*` を記録する)
            if t == b"*" {
                leaf(out.len(), false, absolute);
                out.push((path.clone(), b"*".to_vec()));
            }
            if t != b"," {
                path.truncate(prefix.len());
            }
            j += 1;
            if t == b"," {
                path.truncate(prefix.len());
                absolute = absolute_prefix;
            }
        }
    }
    j
}

/// Whether a text has the token `mod`, the keyword: not the word in a comment or a literal, nor `r#mod`. A hoisted
/// item's (prep_after_flattening), which flattens the whole text again for a module of its own: der's fn-body
/// `/// 2000-03-01 (mod 400 year, ..)` on a `const` did, and the root `use core::fmt::{.., Result}` of its dependency
/// flagset then renamed der's own `Result<T>`
pub(crate) fn has_mod_token(text: &str) -> bool {
    let s = text.as_bytes();
    let toks = tokenize(s);
    toks.iter().enumerate().any(|(i, t)| t.0 == 0 && &s[t.1..t.2] == b"mod" && !(i > 0 && toks[i - 1].0 == 1 && s[toks[i - 1].1] == b'#'))
}

/// モジュールの中の名前を平らにしてもぶつからないようにする: 2 つ以上のスコープ (モジュール・ルート) で定義される名前は、
/// モジュールの中の定義を `m__Name` (入れ子なら `a__b__Name`) に変え、参照も直す:
/// - そのモジュールの中の裸の名前、`use crate::m::{Name, X as Y}` で取り込んだ名前 (別名も)
/// - `m::Name` / `crate::m::Name` / `self::Name` / `super::Name` のパス
/// (フィールド `x.name` / `name: T` / メソッド `.name(..)` は変えない)
pub fn rename_module_collisions(src: &str) -> Option<String> {
    rename_module_collisions_in(src, &[])
}

/// crates: クレートとして読み込んだモジュール (`pub mod geom { .. }`) の名前。その中のアイテムはぶつからなくても
/// 必ず `geom__Name` にし (どのクレートと一緒にコンパイルしても同じシンボルになるように)、中の `crate::` はそのモジュールを指す
/// (an entry `owner:alias=crate` is a dependency the crate `owner` names `alias`, a renamed one; `:alias=crate` for
/// the root of the source: session::build's CrateSpec::aliases)
pub fn rename_module_collisions_in(src: &str, crates: &[String]) -> Option<String> {
    rename_module_collisions_fix(src, crates, &mut vec![])
}

/// fix: 名前を変えて桁がずれた所 (行, 新しいテキストでの桁, その行でそこから後ろのずれの合計)。
/// 元の桁 = 桁 - ずれ (その行で桁が col 以上の最後の項)
/// A cheap filter before resolving or tokenizing a possible module function.
pub(crate) fn may_have_module_function(src: &str, module: &str, function: &str) -> bool {
    match_indices_mm(src, module).any(|(at, name)| {
        let rest = src[at + name.len()..].trim_ascii_start();
        let Some(tail) = rest.strip_prefix("::") else {
            return rest.starts_with('/') || rest.strip_prefix(':')
                .is_some_and(|tail| tail.trim_ascii_start().starts_with([':', '/']));
        };
        let tail = tail.trim_ascii_start();
        tail.starts_with(['{', '/']) || tail.strip_prefix("r#").unwrap_or(tail).starts_with(function)
    })
}

/// hay.match_indices(pat) of a str pattern, by memmem: the same matches, left to right and none overlapping (an empty
/// pattern by std's, whose matches are at char boundaries)
pub fn match_indices_mm<'a>(hay: &'a str, pat: &'a str) -> impl Iterator<Item = (usize, &'a str)> + 'a {
    let empty = pat.is_empty();
    let by_std = empty.then(|| hay.match_indices(pat)).into_iter().flatten();
    let by_memmem = (!empty).then(|| memchr::memmem::find_iter(hay.as_bytes(), pat.as_bytes()).map(move |at| (at, &hay[at..at + pat.len()])))
        .into_iter().flatten();
    by_std.chain(by_memmem)
}

/// Whether a `use` renames an item of std (`use std::cell::LazyCell as Lazy;`), or brings one whose name another std fn
/// has too (`use core::slice::from_ref;`): the name it brings in is that path
fn renames_std(src: &str) -> bool {
    // Most sources have no imports. One quick scan also covers `use/* ... */`.
    if memchr::memmem::find(src.as_bytes(), b"use").is_none() {
        return false;
    }
    // Atomic names can arrive through aliases, grouped uses, or paths with
    // comments between segments. Leave their import resolution to the token pass.
    if memchr::memmem::find(src.as_bytes(), b"sync").is_some() && (memchr::memmem::find(src.as_bytes(), b"spin_loop_hint").is_some() || memchr::memmem::find(src.as_bytes(), b"atomic").is_some()) {
        return true;
    }
    if memchr::memmem::find(src.as_bytes(), b"unix").is_some() && memchr::memmem::find(src.as_bytes(), b"SocketAddr").is_some() {
        return true;
    }
    let b = src.as_bytes();
    let mut off = 0;
    for line in src.split('\n') {
        let start = off;
        off += line.len() + 1;
        if !line.contains("use") {
            continue;
        }
        for (j, _) in line.match_indices("use") {
            let i = start + j;
            if i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_') {
                continue;
            }
            if !b.get(i + 3).is_some_and(|c| c.is_ascii_whitespace() || *c == b'/') {
                continue;
            }
            let r = src[i + 3..].trim_start();
            let r = r.strip_prefix("::").unwrap_or(r);
            let r = r.trim_start();
            let root_tail = ["std", "core", "alloc"].iter().find_map(|root| r.strip_prefix(root)).map(str::trim_start);
            if root_tail.is_some_and(|tail| tail.starts_with(';') || tail.starts_with("as ")) {
                return true;
            }
            let standard_root = r.starts_with("Option::") || r.starts_with("Result::")
                || root_tail.is_some_and(|tail| tail.starts_with("::"));
            if !standard_root && !r.starts_with(['{', '/']) {
                continue;
            }
            let stmt = &r[..r.find(';').unwrap_or(r.len())];
            let words = || stmt.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'));
            if words().any(|w| !numeric_module_consts(w.as_bytes()).is_empty()) {
                return true;
            }
            if root_tail.is_some() && (stmt.contains("Option") && words().any(|w| matches!(w, "Some" | "None"))
                || stmt.contains("Result") && words().any(|w| matches!(w, "Ok" | "Err"))
                || stmt.contains("ops") && words().any(|w| w == "Range")
                || stmt.contains("string") && words().any(|w| w == "ToString"))
            {
                return true;
            }
            if stmt.contains("future") && words().any(|w| matches!(w, "Ready" | "Pending")) {
                return true;
            }
            if stmt.contains("hint") && words().any(|w| matches!(w, "assert_unchecked" | "unreachable_unchecked")) {
                return true;
            }
            if stmt.contains("Split") && words().any(|w| w == "slice") && words().any(|w| w == "Split") {
                return true;
            }
            if stmt.contains("Drain") && words().any(|w| w == "vec") && words().any(|w| w == "Drain") {
                return true;
            }
            if stmt.contains("Iter") && (stmt.contains("linked_list") || stmt.contains("result") || stmt.contains("path"))
                && words().any(|w| matches!(w, "linked_list" | "result" | "path")) && words().any(|w| w == "Iter")
            {
                return true;
            }
            if stmt.contains("IntoIter") && words().any(|w| matches!(w, "result" | "linked_list" | "btree_set" | "binary_heap"))
                && words().any(|w| w == "IntoIter")
            {
                return true;
            }
            if stmt.contains("array") && (stmt.contains("IntoIter") || src.contains("array::IntoIter"))
                && words().any(|w| w == "array")
            {
                return true;
            }
            if stmt.contains("btree_map") && words().any(|w| w == "btree_map")
                && words().any(|w| matches!(w, "Keys" | "Values"))
            {
                return true;
            }
            if stmt.contains("ParseError") && words().any(|w| w == "string") && words().any(|w| w == "ParseError") {
                return true;
            }
            // (and the module, `use std::string;` beside a `string::ParseError`)
            if stmt.contains("string") && words().any(|w| w == "string") && src.contains("string::ParseError") {
                return true;
            }
            if stmt.contains("hash_map") && words().any(|w| w == "hash_map")
                && words().any(|w| matches!(w, "Keys" | "Values" | "ValuesMut" | "Iter" | "IterMut" | "IntoIter" | "Drain"))
            {
                return true;
            }
            if (stmt.contains("IntoKeys") || stmt.contains("IntoValues"))
                && words().any(|w| matches!(w, "hash_map" | "btree_map"))
                && words().any(|w| matches!(w, "IntoKeys" | "IntoValues"))
            {
                return true;
            }
            // (the brace-first form too, `use {std::rc::Weak};`: the pass reads the tree exactly)
            if stmt.contains("Iter") && (stmt.contains("btree_set") || stmt.contains("binary_heap"))
                && words().any(|w| matches!(w, "btree_set" | "binary_heap")) && words().any(|w| w == "Iter")
            {
                return true;
            }
            if words().any(|w| w == "process" || w == "Weak") {
                return true;
            }
            if stmt.contains("path") && src.contains("Iter") && words().any(|w| w == "path") {
                return true;
            }
            if !standard_root {
                continue;
            }
            if stmt.match_indices(" as ").any(|(j, _)| stmt[j + 4..].trim_start().starts_with(|c: char| c.is_alphabetic())) {
                return true;
            }
            // (or brings in, under its own name, an item std_shadows names: by the words of its text, which the
            // pass then reads exactly)
            if words().any(|w| w == "Result" || w == "Error") && words().any(|w| matches!(w, "fmt" | "io" | "thread")) {
                return true;
            }
            if words().any(|w| matches!(w, "Take" | "Lines" | "Chain" | "Empty" | "Repeat" | "Bytes" | "copy" | "repeat" | "empty"))
                && words().any(|w| w == "io")
            {
                return true;
            }
            // (and a glob of io, beside a name of std_glob_names)
            if stmt.trim_end().ends_with('*') && words().any(|w| w == "io")
                && std_glob_names(b"io").iter().any(|n| memchr::memmem::find(b, n.as_bytes()).is_some())
            {
                return true;
            }
            if words().any(|w| w == "ptr") && src.contains("replace") {
                return true;
            }
            if words().any(|w| w == "fmt") && may_have_module_function(src, "fmt", "write") {
                return true;
            }
            if stmt.contains("copy") && may_have_module_function(stmt, "fs", "copy") {
                return true;
            }
            // (or one under its own name that another std fn has too, `use core::slice::from_ref;`)
            if stmt.contains("slice::from_ref") || stmt.contains("slice::from_mut") {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
#[test]
fn unaliased_file_copy_import_keeps_its_module() {
    for import in ["use std::fs::copy;", "use std::r#fs::copy;", "use std::fs::{r#copy};"] {
        let source = format!("{import}\nfn f() {{ copy(\"a\", \"b\"); }}");
        let renamed = rename_module_collisions(&source).unwrap();
        assert!(renamed.contains("fn f() { std::fs::copy("), "{renamed}");
    }
}

#[cfg(test)]
#[test]
fn unaliased_future_type_imports_keep_their_module() {
    for (import, name, path) in [
        ("use std::future::{Future, Ready};", "Ready", "::std::future::Ready"),
        ("use {std::future::Ready};", "Ready", "::std::future::Ready"),
        ("use ::core::r#future::{r#Pending};", "Pending", "::core::future::Pending"),
    ] {
        let source = format!("{import}\nfn f(_: {name}<u8>) {{}}");
        let renamed = rename_module_collisions(&source).unwrap();
        assert!(renamed.contains(&format!("fn f(_: {path}<u8>)")), "{renamed}");
    }
    let source = "use std::future::{Ready as R, Future}; type Output = <R<u8> as Future>::Output;";
    let renamed = rename_module_collisions(source).unwrap();
    assert!(renamed.contains("<::std::future::Ready<u8> as Future>::Output"), "{renamed}");
}

#[cfg(test)]
#[test]
fn loop_binding_uses_the_body_after_the_iterator_expression() {
    for (iter, use_binding) in [
        ("match { true } { true => [7u8], false => [8u8] }", "let _ = 1 + Name;"),
        ("match true { true => [7u8], false => [8u8] }", "let _ = 1 + Name;"),
        ("std::iter::empty::<for<'a> fn(&'a u8)>()", "Name(&0);"),
    ] {
        let source = format!("mod m {{ struct Name {{ n: u8 }} fn f() {{ \
            for Name in {iter} {{ {use_binding} }} {{}} }} }} mod n {{ struct Name {{ n: u8 }} }}");
        let renamed = rename_module_collisions(&source).unwrap();
        assert!(renamed.contains(&format!("for Name in {iter} {{ {use_binding} }}")), "{renamed}");
    }
}

#[cfg(test)]
#[test]
fn long_condition_keeps_its_local_binding() {
    let condition = "true && ".repeat(140);
    let source = format!("mod m {{ struct Name {{ n: u8 }} fn f(Name: bool) {{ \
        if {condition}Name {{}} }} }} mod n {{ struct Name {{ n: u8 }} }}");
    let renamed = rename_module_collisions(&source).unwrap();
    assert!(renamed.contains(&format!("if {condition}Name {{}}")), "{renamed}");
}

#[cfg(test)]
#[test]
fn incomplete_parenthesized_impl_self_type_keeps_type_lookup() {
    let source = "mod m { pub struct Name { n: u8 } } mod n { struct Name { n: u8 } } \
        use m::Name; trait Tr {} impl Tr for (Name)";
    let renamed = rename_module_collisions(source).unwrap();
    assert!(renamed.ends_with("impl Tr for (m__Name)"), "{renamed}");
}

#[cfg(test)]
#[test]
fn parenthesized_loop_binding_in_const_closure_keeps_its_name() {
    let source = "mod m { struct Name { n: u8 } const F: fn() -> u8 = || { \
                  for (Name) in [7u8] { return Name; } 0 }; } mod n { struct Name { n: u8 } }";
    let renamed = rename_module_collisions(source).unwrap();
    assert!(renamed.contains("struct m__Name"), "{renamed}");
    assert!(renamed.contains("for (Name) in [7u8] { return Name; }"), "{renamed}");
}

#[cfg(test)]
#[test]
fn future_type_imports_respect_block_local_structs() {
    let source = "use std::future::Ready;\nfn future() -> Ready<u8> { loop {} }\n\
                  fn main() { let r: Ready = Ready { x: 3 }; struct Ready { x: u8 } }\n\
                  fn values() { fn Ready() -> u8 { 3 } let _ = Ready(); }\n\
                  fn unit() { struct Ready; let _: Ready = Ready; }\n\
                  fn generic<Ready>(value: Ready) -> Ready { value }\n\
                  fn separate() { macro_rules! Ready { () => { 1 } } let (Ready @ _,) = (3,); let _ = Ready!() + Ready; }";
    let renamed = rename_module_collisions(source).unwrap();
    assert!(renamed.contains("future::Ready<u8>"), "{renamed}");
    assert!(renamed.contains("let r: Ready = Ready { x: 3 }; struct Ready { x: u8 }"), "{renamed}");
    assert!(renamed.contains("fn Ready() -> u8 { 3 } let _ = Ready();"), "{renamed}");
    assert!(renamed.contains("struct Ready; let _: Ready = Ready;"), "{renamed}");
    assert!(renamed.contains("fn generic<Ready>(value: Ready) -> Ready"), "{renamed}");
    assert!(renamed.contains("macro_rules! Ready { () => { 1 } } let (Ready @ _,) = (3,); let _ = Ready!() + Ready;"), "{renamed}");
}

fn is_standard_future_type(path: &[u8]) -> bool {
    matches!(path.strip_prefix(b"::").unwrap_or(path),
        b"std::future::Ready" | b"core::future::Ready" | b"std::future::Pending" | b"core::future::Pending")
}

/// The namespaces of std's item `module::name` when, brought in by a `use` under its own name, it is another item
/// than the one zustc reads that bare name as, or 0: fmt's and io's `Result` / `Error` and thread's `Result` (`use
/// core::fmt::{Formatter, Result};` makes `Result` fmt's alias, which has no parameters, not the prelude's enum). The
/// scope's bare name is then written as the item's path, as for a `use` that renames an item of std, in those
/// namespaces only: the aliases and io's `Error` are types, fmt's `Error` a unit struct, its constructor a value too
/// (a glob's `fn Result` beside `use core::fmt::Result;` is still the call `Result()`)
/// std names that zustc's prelude has under another name, because it resolves names by their last segment:
/// `Ordering` from `std::sync::atomic` (not `cmp::Ordering`) and the mpsc channel types (a program may define its
/// own `Receiver`). (module, name, prelude name); the prelude name is as long as the name, so no column moves
pub(crate) const STD_RENAMES: &[(&str, &str, &str)] = &[
    ("atomic", "Ordering", "__AtOrd_"),
    ("mpsc", "Sender", "__Sndr"),
    ("mpsc", "SyncSender", "__SyncSndr"),
    ("mpsc", "Receiver", "__Rcvr__"),
    // (`std::fmt::Write`, not `std::io::Write`)
    ("fmt", "Write", "__FWr"),
    ("env", "vars_os", "__vrsos"),
    ("env", "var_os", "__vros"),
    // (a BTreeMap's entry types, not a HashMap's: those have std's names in the prelude)
    ("btree_map", "Entry", "__BtE"),
    ("btree_map", "OccupiedEntry", "__BtOccupiedE"),
    ("btree_map", "VacantEntry", "__BtVacantE"),
    // Keep iterator Once distinct from the synchronization primitive.
    ("iter", "Once", "__I1"),
    ("btree_map", "IterMut", "__BtIMu"),
    ("btree_map", "RangeMut", "__BtRMut"),
    // (ascii's escape, not str's)
    ("ascii", "EscapeDefault", "__AsciiEscDef"),
    // (char's escapes, not str's: the prelude's CharEscape, `use core::char::*; impl Tr for EscapeUnicode` (proptest))
    ("char", "EscapeDebug", "__ChEscDbg_"),
    ("char", "EscapeDefault", "__ChEscDefalt"),
    ("char", "EscapeUnicode", "__ChEscUnicod"),
];

/// The original name of a standard type whose path was lowered to a prelude name.
fn standard_type_export(module: &[u8], lowered: &[u8]) -> Option<&'static [u8]> {
    STD_RENAMES.iter().find_map(|&(owner, name, internal)| {
        (owner != "env" && owner.as_bytes() == module && internal.as_bytes() == lowered).then_some(name.as_bytes())
    })
}

fn numeric_module_consts(module: &[u8]) -> &'static [&'static str] {
    match module {
        b"f32" | b"f64" => &["RADIX", "MANTISSA_DIGITS", "DIGITS", "EPSILON", "MIN", "MIN_POSITIVE", "MAX",
            "MIN_EXP", "MAX_EXP", "MIN_10_EXP", "MAX_10_EXP", "NAN", "INFINITY", "NEG_INFINITY", "consts"],
        b"u8" | b"u16" | b"u32" | b"u64" | b"u128" | b"usize" | b"i8" | b"i16" | b"i32" | b"i64" | b"i128" | b"isize" => &["MIN", "MAX"],
        _ => &[],
    }
}

/// The items a glob of std's module brings that zustc reads otherwise by their bare names, imported as an explicit
/// `use` of each is (std_shadows), where the scope neither defines nor imports the name: io's `Error` (not
/// std::error's trait), `Lines` (not str's) and its adapters and readers that Iterator's names, `Take` / `Chain` /
/// `Empty` / `Repeat` / `Bytes`, and its fns `empty` / `repeat` / `copy`, `use std::io::*;` beside `impl Arbitrary for
/// Lines<A>` (proptest)
/// std::env's functions, which a glob of the module brings (session's Program::std_fn_globs)
pub const STD_ENV_FNS: &[&str] = &[
    "args", "args_os", "vars", "vars_os", "var", "var_os", "set_var", "remove_var", "current_dir", "set_current_dir",
    "current_exe", "temp_dir", "home_dir", "join_paths", "split_paths",
];

fn std_glob_names(module: &[u8]) -> &'static [&'static str] {
    match module {
        b"io" => &["Error", "Lines", "Take", "Chain", "Empty", "Repeat", "Bytes", "empty", "repeat", "copy"],
        _ => &[],
    }
}

fn std_shadows(module: &[u8], name: &[u8]) -> u8 {
    if numeric_module_consts(module).iter().any(|c| c.as_bytes() == name) {
        return if name == b"consts" { NS_TYPE } else { NS_VALUE };
    }
    match (module, name) {
        (b"fmt", b"Error") => NS_ANY,
        (b"std" | b"core", b"fmt") => NS_TYPE,
        (b"fmt", b"write") => NS_VALUE,
        (b"fmt" | b"io" | b"thread", b"Result") | (b"io", b"Error") => NS_TYPE,
        // (`use std::io::Take;`: Read's `take` adapter, the prelude's __IoTake by the path (its own `Take` is
        // Iterator's); and `use std::io::Lines;`, BufRead's lines, IoLines (its own `Lines` is str's); `Chain` /
        // `Empty` / `Repeat` / `Bytes`, io's, not Iterator's)
        (b"io", b"Take" | b"Lines" | b"Chain" | b"Empty" | b"Repeat" | b"Bytes") => NS_TYPE,
        // (`use std::io::{copy, repeat};`: io's functions, not ptr's `copy` nor Iterator's `repeat`)
        (b"io", b"copy" | b"repeat" | b"empty") => NS_VALUE,
        (b"std", b"process") | (b"process", b"ExitCode" | b"ExitStatus" | b"Output" | b"Stdio" | b"Child" | b"ChildStdin" | b"ChildStdout" | b"ChildStderr") => NS_TYPE,
        // (std::os::unix::net, whose `SocketAddr` is another type than std::net's: `net::SocketAddr` through it is
        // written from the root, where prelude::unix_socket_addr finds it)
        (b"std", b"os") | (b"unix", b"net") => NS_TYPE,
        (b"linked_list" | b"result" | b"path", b"Iter") => NS_TYPE,
        (b"result" | b"linked_list" | b"btree_set" | b"binary_heap", b"IntoIter") => NS_TYPE,
        (b"process", b"abort") => NS_VALUE,
        (b"future", b"Ready" | b"Pending") => NS_TYPE,
        (b"hint", b"assert_unchecked" | b"unreachable_unchecked") => NS_VALUE,
        (b"slice", b"Split") | (b"vec", b"Drain") | (b"array", b"IntoIter") | (b"std" | b"core", b"array") => NS_TYPE,
        // (std's two `Weak`: the prelude's __RcWeak and __ArcWeak, told apart by the path)
        (b"rc" | b"sync", b"Weak") => NS_TYPE,
        (b"btree_map", b"Keys" | b"Values") => NS_TYPE,
        // (hash_map's iterators, `use std::collections::hash_map::Keys;`: the prelude's Hm* types, by the path)
        (b"hash_map", b"Keys" | b"Values" | b"ValuesMut" | b"Iter" | b"IterMut" | b"IntoIter" | b"Drain") => NS_TYPE,
        // (string's `ParseError`, std's alias of Infallible)
        (b"string", b"ParseError") => NS_TYPE,
        (b"hash_map" | b"btree_map", b"IntoKeys" | b"IntoValues") => NS_TYPE,
        (b"sync", b"atomic") => NS_TYPE,
        (b"btree_set" | b"binary_heap", b"Iter") => NS_TYPE,
        (b"atomic", b"spin_loop_hint") => NS_VALUE,
        _ => 0,
    }
}

// A field's shorthand in a struct literal or pattern, `S { x, .. }` / `E::V { ref mut x }`: the name (after its
// `ref` / `mut`, from token f) between `{` / `,` and `,` / `}`, in braces after a capitalized path where a literal or a
// pattern begins (after `=` / `=>` / `(` / `[` / `,` / `{` / `;` / `|` / `&` / `let` / `return` / `break`, or a `}`,
// the arm before's block: `E::A { .. } => { .. } E::B { next, .. } => ..` (regex-automata's determinize)). Not a
// block: `if c { x }`, `fn f() -> T { x }`, `where T: Tr { x }`. Module glob qualification needs to preserve
// even a lowercase path or a path with turbofish, whose fields are not candidates for qualification either.
fn is_shorthand_field(toks: &[(u8, usize, usize)], s: &[u8], f: usize, k: usize, module_glob: bool) -> bool {
    let is_sym = |k: usize, c: u8| toks[k].0 == 1 && s[toks[k].1] == c && toks[k].2 == toks[k].1 + 1;
    if f == 0 || k + 1 >= toks.len() || !(is_sym(f - 1, b'{') || is_sym(f - 1, b',')) || !(is_sym(k + 1, b',') || is_sym(k + 1, b'}')) {
        return false;
    }
    let (mut q, mut d) = (f, 0i32);
    let open = loop {
        if q == 0 {
            return false;
        }
        q -= 1;
        if is_sym(q, b')') || is_sym(q, b']') || is_sym(q, b'}') {
            d += 1;
        } else if is_sym(q, b'(') || is_sym(q, b'[') || (is_sym(q, b';') && d == 0) {
            if d == 0 {
                return false;
            }
            d -= 1;
        } else if is_sym(q, b'{') {
            if d == 0 {
                break q;
            }
            d -= 1;
        }
    };
    record_expression_open(toks, s, open, module_glob)
}

fn record_expression_open(toks: &[(u8, usize, usize)], s: &[u8], open: usize, module_glob: bool) -> bool {
    let is_sym = |k: usize, c: u8| toks[k].0 == 1 && s[toks[k].1] == c && toks[k].2 == toks[k].1 + 1;
    let is_id = |k: usize, w: &[u8]| toks[k].0 == 0 && &s[toks[k].1..toks[k].2] == w;
    let segment = |end: usize| -> Option<usize> {
        if !module_glob || !is_sym(end, b'>') {
            return (toks[end].0 == 0).then_some(end);
        }
        // A match arm opens a block. Looking for a matching '<'
        // for its '=>' can scan back to the beginning of the crate.
        if end > 0 && is_sym(end - 1, b'=') && toks[end - 1].2 == toks[end].1 {
            return None;
        }
        // The type's `<...>` follows `::`. Ignore the `>` of arrows inside a function type argument.
        let mut depth = 0;
        for i in (0..=end).rev() {
            if is_sym(i, b'>') && !(i > 0 && is_sym(i - 1, b'-') && toks[i - 1].2 == toks[i].1) {
                depth += 1;
            } else if is_sym(i, b'<') {
                depth -= 1;
                if depth == 0 {
                    return i.checked_sub(3).filter(|&start| {
                        toks[start].0 == 0 && is_sym(i - 2, b':') && is_sym(i - 1, b':') && toks[i - 2].2 == toks[i - 1].1
                    });
                }
            }
        }
        None
    };
    let Some(last) = open.checked_sub(1).and_then(segment) else { return false };
    if if module_glob {
        [b"async".as_slice(), b"const", b"else", b"loop", b"try", b"unsafe"].iter().any(|name| is_id(last, name))
    } else {
        !s[toks[last].1].is_ascii_uppercase()
    } {
        return false;
    }
    let mut h = last;
    while h >= 3 && is_sym(h - 1, b':') && is_sym(h - 2, b':') && toks[h - 2].2 == toks[h - 1].1 {
        let Some(previous) = segment(h - 3) else { break };
        h = previous;
    }
    if h == 0 {
        return false;
    }
    let b = h - 1;
    let joined = |c: u8| b >= 1 && toks[b - 1].0 == 1 && toks[b - 1].2 == toks[b].1 && s[toks[b - 1].1] == c;
    let op_eq = b >= 1 && toks[b - 1].0 == 1 && toks[b - 1].2 == toks[b].1 && b"=!<>+-*/%&|^".contains(&s[toks[b - 1].1]);
    (is_sym(b, b'=') && !op_eq)
        || (is_sym(b, b'>') && joined(b'='))
        || [b'(', b'[', b',', b'{', b';', b'|', b'&', b'}'].iter().any(|&c| is_sym(b, c) && !(c == b'|' && joined(b'|')) && !(c == b'&' && joined(b'&')))
        || [&b"let"[..], b"return", b"break"].iter().any(|w| is_id(b, w))
}

pub fn rename_module_collisions_fix(src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>) -> Option<String> {
    rename_module_collisions_pass(src, crates, fix, true, None)
}

/// A token's kind, length (to 255) and first two bytes in one word: tokens of one kind and text have the same, and
/// tokens with the same are of one kind and, but for the length's limit and the bytes past the second, one text
#[inline(always)]
const fn tok_tag(kind: u8, t: &[u8]) -> u32 {
    let len = if t.len() > 255 { 255 } else { t.len() as u32 };
    let b0 = if !t.is_empty() { t[0] as u32 } else { 0 };
    let b1 = if t.len() > 1 { t[1] as u32 } else { 0 };
    (kind as u32) << 24 | len << 16 | b0 << 8 | b1
}

/// Whether a `use` of src renames an item of the crate's root: its path one name or through `crate::` / `self::` and
/// then a name, renamed by `as` (`use Foo as Bar;`, `use crate::Foo as Bar;`, `use self::Foo as Bar;`), not `_`
fn renames_root_item(src: &str) -> bool {
    let b = src.as_bytes();
    memchr::memmem::find_iter(b, b"use").any(|i| {
        if (i != 0 && is_ident_cont(b[i - 1])) || b.get(i + 3).is_none_or(|&c| is_ident_cont(c)) {
            return false;
        }
        let Some((stmt, _)) = src[i + 3..].split_once(';') else { return false };
        let words: Vec<&str> = stmt.split_whitespace().collect();
        let [path, "as", alias] = words[..] else { return false };
        let path = path.strip_prefix("crate::").or_else(|| path.strip_prefix("self::")).unwrap_or(path);
        alias != "_" && !path.is_empty() && path.bytes().all(is_ident_cont) && alias.bytes().all(is_ident_cont)
    })
}

fn rename_module_collisions_pass(
    src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, rename_local_owners: bool, mut spans: Option<&mut MacroSpans>,
) -> Option<String> {
    let has_mod = memchr::memmem::find(src.as_bytes(), b"mod").is_some();
    let variant_aliases = memchr::memmem::find(src.as_bytes(), b"enum").is_some() && memchr::memmem::find_iter(src.as_bytes(), b"use").any(|i| {
        let b = src.as_bytes();
        if (i != 0 && is_ident_cont(b[i - 1]))
            || b.get(i + 3).is_none_or(|&c| is_ident_cont(c))
        {
            return false;
        }
        // (also a name of the scope under another, `use Kind as E;` in a fn's body: below, `use self::Kind as E;`)
        src[i + 3..].split_once(';').is_some_and(|(stmt, _)| stmt.contains("::") || stmt.contains(" as "))
    });
    // (only without modules: with them the pass runs anyway. One search for `use` first: most sources have none)
    let has_use = !has_mod && memchr::memmem::find(src.as_bytes(), b"use").is_some();
    let std_renames = has_use && renames_std(src);
    // (and a `use` that renames an item of the crate's root, `use Foo as Bar;` / `use crate::Foo as Bar;` / `use
    // self::Foo as Bar;`: without a module nothing else writes the name through the item)
    let root_aliases = has_use && !variant_aliases && renames_root_item(src);
    // A type declaration named after a primitive must be renamed before
    // parsing type paths, even if it is the only item with that spelling.
    let primitive_decl = || memchr::memmem::find_iter(src.as_bytes(), b"struct").any(|i| {
        let tail = src[i + 6..].trim_start();
        let n = tail.as_bytes().iter().take_while(|&&c| is_ident_cont(c)).count();
        is_primitive_name(&tail.as_bytes()[..n])
    });
    if !has_mod && !std_renames && !variant_aliases && !root_aliases && !primitive_decl() {
        return None;
    }
    let s = src.as_bytes();
    let raw_alias_tokens = if has_mod || variant_aliases || root_aliases {
        // Raw strings also contain r#, but never have an identifier after it.
        src.match_indices('#').any(|(i, _)| i > 0 && s[i - 1] == b'r' && s.get(i + 1).is_some_and(|&b| is_ident_start(b)))
    } else {
        src.match_indices('#').any(|(at, _)| {
            at > 0 && s[at - 1] == b'r'
                && [b"fs".as_slice(), b"copy", b"future", b"Ready", b"Pending"].iter().any(|name| s[at + 1..].starts_with(name))
        })
    };
    let mut toks = tokenize_shared(s);
    let unraw = if raw_alias_tokens { join_raw_alias_tokens(s, &mut toks) } else { LSet::default() };
    // (`assoc_binding_key` of the tokens below, from the scopes of all of them once the scans back run long)
    let angle_scopes_cell = AngleScopes::default();
    let tok = |k: usize| -> &[u8] { &s[toks[k].1..toks[k].2] };
    // (each token's kind, length and first bytes in a word (tok_tag): the scans below compare it, not the token and its
    // text, a word read per token where most are not the one looked for)
    let tags: Vec<u32> = toks.iter().map(|t| tok_tag(t.0, &s[t.1..t.2])).collect();
    let is_sym = |k: usize, c: u8| tags[k] == tok_tag(1, &[c]);
    let is_id = |k: usize, w: &[u8]| tags[k] == tok_tag(0, w) && tok(k) == w;
    // モジュール: (名前の列 (パス), 開き `{`, 閉じ `}`)
    let mut mods: Vec<(Vec<Vec<u8>>, usize, usize)> = vec![];
    // (whether one is written in a fn's body)
    let mut body_mods = false;
    let mut stack: Vec<(usize, i32)> = vec![]; // (mods の番号, 開いたときの深さ)
    let mut depth = 0i32;
    let mut k = 0;
    while k < toks.len() {
        if is_id(k, b"mod") && k + 2 < toks.len() && toks[k + 1].0 == 0 && is_sym(k + 2, b'{') {
            let mut path = stack.last().map(|&(m, _)| mods[m].0.clone()).unwrap_or_default();
            path.push(tok(k + 1).to_vec());
            body_mods |= depth != stack.last().map_or(0, |&(_, d)| d + 1);
            mods.push((path, k + 2, usize::MAX));
            stack.push((mods.len() - 1, depth));
            depth += 1;
            k += 3;
            continue;
        }
        if is_sym(k, b'{') {
            depth += 1;
        } else if is_sym(k, b'}') {
            depth -= 1;
            if stack.last().is_some_and(|&(_, d)| d == depth) {
                let (m, _) = stack.pop().unwrap();
                mods[m].2 = k;
            }
        }
        k += 1;
    }
    // (no module: only for a `use` that renames an item of std)
    if mods.is_empty() && !std_renames && !variant_aliases && !root_aliases && !renames_std(src) && !primitive_decl() {
        return None;
    }
    // トークン k のスコープ (いちばん内側のモジュール。なければ usize::MAX = ルート)。
    // (mods は開く順なので、後のもの (内側) で上書きすれば いちばん内側になる)
    let mut scope_tab: Vec<usize> = vec![usize::MAX; toks.len()];
    for (i, m) in mods.iter().enumerate() {
        let end = m.2.min(toks.len());
        let mut k = m.1 + 1;
        while k < end {
            scope_tab[k] = i;
            k += 1;
        }
    }
    let scope_of = |k: usize| -> usize { scope_tab[k] };
    // (`{` のトークン → それを開くモジュール、パス → モジュール)
    // (by the `{` token, in order: the loop below reads the tokens in order, and finds each by a cursor, not a
    //  lookup for every token)
    let mut opens: Vec<(usize, usize)> = mods.iter().enumerate().map(|(i, m)| (m.1, i)).collect();
    opens.sort_by_key(|o| o.0);
    let mut next_open = 0;
    let mut mod_of_path: LMap<Vec<Vec<u8>>, usize> = LMap::default();
    // A binary's module can shadow the extern prelude. The workspace
    // appends the actual dependency after the binary's own modules.
    let mut shadowed_crates = LMap::default();
    for (i, m) in mods.iter().enumerate() {
        if !mod_of_path.contains_key(&m.0) {
            mod_of_path.insert(m.0.clone(), i);
        } else if m.0.len() == 1 && crates.iter().any(|c| c.as_bytes() == m.0[0]) {
            shadowed_crates.insert(m.0[0].as_slice(), i);
        }
    }
    let trie = ModTrie::new(&mods);
    // 各スコープのトップレベルのアイテムの名前 (そのスコープの深さの `fn x` / `struct X` など)
    // Flattening must preserve which function, if any, the root imports
    // as its entry point. A private module's own main is an ordinary fn.
    let mut entry_imports = Vec::new();
    let mut defs: Vec<(Vec<u8>, usize, usize)> = vec![]; // (名前, スコープ, 名前のトークン)
    let mut extern_close: Vec<i32> = vec![];
    let mut extern_defs: Vec<(usize, Vec<u8>, usize)> = vec![]; // (スコープ, 名前, 宣言の先頭のトークン)
    let mut depth = 0i32;
    let mut scope_depth: Vec<(usize, i32)> = vec![(usize::MAX, 0)];
    let mut k = 0;
    while k < toks.len() {
        while next_open < opens.len() && opens[next_open].0 < k {
            next_open += 1;
        }
        // (the last of a `{` that opens two, as the map this was kept the one put last)
        let mut opened = None;
        while next_open < opens.len() && opens[next_open].0 == k {
            opened = Some(opens[next_open].1);
            next_open += 1;
        }
        if let Some(m) = opened {
            depth += 1;
            scope_depth.push((m, depth));
            k += 1;
            continue;
        }
        if is_sym(k, b'{') {
            depth += 1;
            // (`extern "C" { fn f(); }` at a module's level: its fns are the module's items)
            let at_scope = scope_depth.last().is_some_and(|&(_, d)| d == depth - 1);
            let ext = k >= 1 && (is_id(k - 1, b"extern") || (k >= 2 && toks[k - 1].0 == 2 && is_id(k - 2, b"extern")));
            if at_scope && ext {
                let m = scope_depth.last().unwrap().0;
                scope_depth.push((m, depth));
                extern_close.push(depth);
            }
        } else if is_sym(k, b'}') {
            if extern_close.last() == Some(&depth) {
                extern_close.pop();
                scope_depth.pop();
            } else if scope_depth.last().is_some_and(|&(m, _)| m != usize::MAX && mods[m].2 == k) {
                scope_depth.pop();
            }
            depth -= 1;
        } else if toks[k].0 == 0 && scope_depth.last().is_some_and(|&(_, d)| d == depth) {
            let kw = tok(k);
            if depth == 0 && kw == b"use" {
                let mut j = k + 1;
                let mut path = Vec::new();
                while j + 2 < toks.len() && toks[j].0 == 0 && is_sym(j+1, b':') && is_sym(j+2, b':') {
                    if j != k+1 || !matches!(tok(j), b"crate" | b"self") {
                        path.push(tok(j).to_vec());
                    }
                    j += 3;
                }
                if !path.is_empty() && j + 1 < toks.len() {
                    let simple = is_sym(j+1, b';') && (is_id(j, b"main") || is_sym(j, b'*'));
                    let alias = j + 3 < toks.len() && is_id(j+1, b"as") && is_id(j+2, b"main") && is_sym(j+3, b';');
                    if (simple || alias) && let Some(&m) = mod_of_path.get(&path) {
                        entry_imports.push((m, if alias { tok(j) } else { b"main" as &[u8] }));
                    }
                }
            }

            // (`*const T` の const / `&'static` の static は定義でない)
            let after_star = k >= 1 && is_sym(k - 1, b'*');
            let after_tick = toks[k].1 >= 1 && s[toks[k].1 - 1] == b'\'';
            // (nor a const generic parameter, `fn f<const N: usize, const M: usize>`: an item is never after `<` / `,`)
            let generic = kw == b"const" && k >= 1 && (is_sym(k - 1, b'<') || is_sym(k - 1, b','));
            if matches!(kw, b"fn" | b"struct" | b"enum" | b"trait" | b"type" | b"const" | b"static" | b"union") && k + 1 < toks.len() && !after_star && !after_tick && !generic {
                let nk = if kw == b"static" && is_id(k + 1, b"mut") { k + 2 } else { k + 1 };
                // (`const fn f` は fn で数える。`const unsafe fn` / `const async fn` / `const extern "C" fn` も)
                let const_fn = kw == b"const" && (is_id(nk, b"fn") || is_id(nk, b"unsafe") || is_id(nk, b"async") || is_id(nk, b"extern"));
                // (a const generic parameter, `<W, const N: usize>`, follows `<` or `,`: it is no item of the module)
                let const_param = kw == b"const" && k >= 1 && (is_sym(k - 1, b'<') || is_sym(k - 1, b','));
                if nk < toks.len() && toks[nk].0 == 0 && !const_fn && !const_param && tok(nk) != b"_" {
                    let sc = scope_depth.last().unwrap().0;
                    defs.push((tok(nk).to_vec(), sc, nk));
                    // (a fn of an extern block: renamed, it keeps its symbol through a `#[link_name]` before the
                    // item (its `pub` or `fn`), unless it has one)
                    if kw == b"fn" && !extern_close.is_empty() {
                        // (the declaration's start: before `unsafe` / `safe` and the visibility, `pub(crate)` too)
                        let mut start = k;
                        while start >= 1 && (is_id(start - 1, b"unsafe") || is_id(start - 1, b"safe")) {
                            start -= 1;
                        }
                        if start >= 1 && is_sym(start - 1, b')') {
                            let mut j = start - 1;
                            while j > 0 && !is_sym(j, b'(') {
                                j -= 1;
                            }
                            if j >= 1 && is_id(j - 1, b"pub") {
                                start = j - 1;
                            }
                        } else if start >= 1 && is_id(start - 1, b"pub") {
                            start -= 1;
                        }
                        let mut j = start;
                        let mut has_ln = false;
                        while j >= 1 && is_sym(j - 1, b']') {
                            let mut a = j - 1;
                            while a > 0 && !is_sym(a, b'[') {
                                a -= 1;
                            }
                            has_ln |= (a..j).any(|x| is_id(x, b"link_name"));
                            j = a.saturating_sub(1);
                        }
                        if !has_ln {
                            extern_defs.push((sc, tok(nk).to_vec(), start));
                        }
                    }
                }
            }
        }
        k += 1;
    }
    // `use std::path::{Path, PathBuf};` などで std / core / alloc から取り込む型の名前: モジュールの中で同じ名前を
    // 定義していたら (zustc 自身の `parse::Path` など) ぶつかるものとして名前を変える
    let mut std_names: Vec<Vec<u8>> = vec![];
    {
        let mut j = 0;
        while j + 1 < toks.len() {
            if is_id(j, b"use") && (is_id(j + 1, b"std") || is_id(j + 1, b"core") || is_id(j + 1, b"alloc")) {
                let mut e = j + 1;
                while e < toks.len() && !is_sym(e, b';') {
                    if toks[e].0 == 0 && tok(e).first().is_some_and(|c| c.is_ascii_uppercase()) {
                        std_names.push(tok(e).to_vec());
                    }
                    e += 1;
                }
                // (and the functions `use std::env::*;` brings, which a module's own of the name shadows there, not in
                //  the module of the glob: proptest's `args` / `vars`)
                if e == j + 8 && is_id(j + 1, b"std") && is_id(j + 4, b"env") && is_sym(j + 7, b'*') {
                    std_names.extend(STD_ENV_FNS.iter().map(|f| f.as_bytes().to_vec()));
                }
                j = e;
            }
            j += 1;
        }
    }
    // (whether each module is of one of the crates, and that crate's root module and node: read once, not by a scan of
    // the crates at each path)
    let in_crate_v: Vec<bool> = mods.iter().map(|m| m.0.first().is_some_and(|r| {
        crates.iter().any(|c| c.as_bytes() == r.as_slice())
            && (shadowed_crates.is_empty() || shadowed_crates.get(r.as_slice()).is_none_or(|&dep| mods[dep].1 <= m.1))
    })).collect();
    let in_crate = |m: usize| -> bool { m != usize::MAX && in_crate_v[m] };
    // (each name's scopes, read once (a scan of all the definitions per name is quadratic in a crate of many items):
    // the first scope defining it, whether another scope does too, whether one that is not the root does)
    let mut scopes_of: LMap<&[u8], (usize, bool, bool)> = LMap::default();
    for d in &defs {
        let e = scopes_of.entry(d.0.as_slice()).or_insert((d.1, false, false));
        e.1 |= e.0 != d.1;
        e.2 |= d.1 != usize::MAX;
    }
    // (a name two scopes define, or one a module defines that a `use` brings in from std too, or that the prelude has:
    // a module's own `type Result<T> = ..` or `struct From` is visible to its importers without shadowing the prelude in sibling modules)
    let colliding = |n: &[u8]| -> bool {
        scopes_of.get(n).is_some_and(|&(_, multi, inner)| {
            multi || inner && (std_names.iter().any(|x| x.as_slice() == n) || matches!(n, b"Result" | b"Option" | b"Vec" | b"String" | b"Box" | b"From"))
        })
    };
    let new_name = |m: usize, n: &[u8]| -> Vec<u8> {
        let mut v = Vec::new();
        for p in &mods[m].0 {
            v.extend_from_slice(p);
            v.extend_from_slice(b"__");
        }
        // A keyword needs its raw prefix only as a standalone name.
        v.extend_from_slice(n.strip_prefix(b"r#").unwrap_or(n));
        v
    };
    // 名前を変える定義: (スコープ, 元の名前) → 新しい名前
    let mut renamed: Vec<(usize, Vec<u8>, Vec<u8>)> = vec![];
    if std::env::var_os("ZUSTC_DEBUG_RENAME").is_some() {
        for d in &defs {
            if colliding(&d.0) {
                let line = s[..toks[d.2].1].iter().filter(|&&c| c == b'\n').count() + 1;
                eprintln!("collide {} scope {} line {line}", String::from_utf8_lossy(&d.0), d.1);
            }
        }
    }
    // (名前ごとの定義のスコープ: colliding を速くする)
    let mut def_set: LSet<(usize, &[u8])> = LSet::default();
    for d in &defs {
        def_set.insert((d.1, d.0.as_slice()));
    }
    // Multiple globs are resolved by the root's ambiguity check, only
    // when an executable actually needs the entry point.
    entry_imports.retain(|path| def_set.contains(path));
    entry_imports.sort_unstable();
    entry_imports.dedup();
    if entry_imports.len() > 1 || def_set.contains(&(usize::MAX, b"main" as &[u8])) {
        entry_imports.clear();
    }
    let mut renamed_map: LMap<(usize, &[u8]), Vec<u8>> = LMap::default();
    for d in &defs {
        let entry = !entry_imports.is_empty() && d.1 != usize::MAX && is_id(d.2-1, b"fn")
            && entry_imports.contains(&(d.1, d.0.as_slice()));
        let shadows_primitive = is_primitive_name(&d.0) && is_id(d.2 - 1, b"struct");
        if shadows_primitive && d.1 == usize::MAX {
            let mut nn = b"__zust_type_".to_vec();
            nn.extend_from_slice(&d.0);
            while def_set.contains(&(d.1, nn.as_slice())) { nn.push(b'_'); }
            renamed_map.insert((d.1, d.0.as_slice()), nn.clone());
            renamed.push((d.1, d.0.clone(), nn));
            continue;
        }
        if d.1 != usize::MAX && !renamed_map.contains_key(&(d.1, d.0.as_slice()))
            && (shadows_primitive || in_crate(d.1) || entry || d.0 == b"main" && is_id(d.2-1, b"fn") || colliding(&d.0)
                // A module and its eponymous struct must remain distinct
                // when stripping module prefixes from constructor paths.
                || is_id(d.2 - 1, b"struct") && mods[d.1].0.last() == Some(&d.0)
                // Flatten a qualified alias to its declaration even where another alias shadows its name.
                || is_id(d.2 - 1, b"type")
                // Preserve the distinction between a program's fs::copy and the prelude helper.
                || d.0 == b"copy" && mods[d.1].0.last().is_some_and(|n| n == b"fs"))
        {
            let nn = if entry { b"main".to_vec() } else { new_name(d.1, &d.0) };
            renamed_map.insert((d.1, d.0.as_slice()), nn.clone());
            renamed.push((d.1, d.0.clone(), nn));
        }
    }
    // (ぶつかる名前も `use .. as X` の別名もなければ何もしない) (nor a `use` of std's that std_shadows names, or of
    // slice's `from_ref` / `from_mut`, whose name is its path: renames_std, asked only then)
    let module_consts: LSet<_> = defs.iter().filter(|d| d.1 != usize::MAX && is_id(d.2 - 1, b"const"))
        .map(|d| (d.1, d.0.as_slice())).collect();
    if renamed.is_empty() && !variant_aliases && memchr::memmem::find(src.as_bytes(), b" as ").is_none()
        && !(std_renames || renames_std(src) || !module_consts.is_empty() && src.contains("::")
            // (a module in a fn's body, whose braces go: its paths by `self` and `super` are rewritten)
            || body_mods && (src.contains("super::") || src.contains("self::"))
            || memchr::memmem::find(src.as_bytes(), b"assert_unchecked").is_some() && may_have_module_function(src, "hint", "assert_unchecked"))
    {
        return None;
    }
    // (the definitions in the type namespace, a struct / enum / union / trait / type alias: (scope, name). A fn, const or
    // static is a value, which a path's first segment never names)
    let ty_defs: LSet<(usize, &[u8])> =
        defs.iter().filter(|d| d.2 >= 1 && [&b"struct"[..], b"enum", b"union", b"trait", b"type"].iter().any(|w| is_id(d.2 - 1, w))).map(|d| (d.1, d.0.as_slice())).collect();
    // (a dependency under another name, `common = { package = "crypto-common" }` (rustc's `--extern common=..`): the
    //  entry `digest:common=crypto_common` of crates, `:common=crypto_common` for the root of the source (a bin's).
    //  As in rustc's extern prelude, every module of that crate sees the name, after its own names; the crate keeps its
    //  own name everywhere. (the crate's root: its module, or usize::MAX, the name) → the crate's module)
    let croot_v: Vec<(usize, Option<u32>)> = (0..mods.len()).map(|m| if in_crate(m) {
        (trie.get(ModTrie::ROOT, &mods[m].0[..1]).unwrap_or(usize::MAX), trie.walk(ModTrie::ROOT, &mods[m].0[..1]))
    } else {
        (usize::MAX, None)
    }).collect();
    let crate_root = |m: usize| -> usize { if m == usize::MAX { usize::MAX } else { croot_v[m].0 } };
    let mut ext_alias: LMap<(usize, &[u8]), usize> = LMap::default();
    // (a library's root's names of its crates, unrenamed ones too, by the root's node: `use super::libc;` in a module
    // of dirs-sys, whose root has `extern crate libc;`, names the crate, which `super` reaches as an item of the root)
    let mut root_ext: LMap<(u32, &[u8]), usize> = LMap::default();
    let mut root_externs = LMap::default();
    for e in crates {
        let Some((owner, rest)) = e.split_once(':') else { continue };
        let Some((alias, target)) = rest.split_once('=') else { continue };
        let root = if owner.is_empty() { Some(usize::MAX) } else { mod_of_path.get(&vec![owner.as_bytes().to_vec()]).copied() };
        if let (Some(root), Some(&t)) = (root, mod_of_path.get(&vec![target.as_bytes().to_vec()])) {
            if let Some(name) = alias.strip_prefix("crate::") {
                // Workspace dependencies follow the crate's own modules. An
                // explicit extern item refers to the dependency even if the
                // crate has declared a module of the same name.
                let target = shadowed_crates.get(target.as_bytes()).copied().unwrap_or(t);
                root_externs.insert((root, name.as_bytes()), target);
                // (and by `super::name` from the root's modules, below)
                if root != usize::MAX {
                    root_ext.insert((trie.node(root), name.as_bytes()), target);
                }
                continue;
            }
            if root != usize::MAX {
                root_ext.insert((trie.node(root), alias.as_bytes()), t);
            }
            // An unrenamed dependency already resolves at the source root.
            // Keep it here when a same-named module at the crate root would
            // otherwise capture the path from a nested module.
            if alias == target {
                let Some(owner) = mods.get(root) else { continue };
                let mut sibling = owner.0.clone();
                sibling.push(alias.as_bytes().to_vec());
                if !mod_of_path.contains_key(&sibling) {
                    continue;
                }
            }
            ext_alias.insert((root, alias.as_bytes()), t);
        }
    }
    // (the innermost `{` around each token, and the `}` of each `{`)
    let mut block_of: Vec<usize> = vec![usize::MAX; toks.len()];
    let mut close_at: LMap<usize, usize> = LMap::default();
    let mut open_st: Vec<usize> = vec![];
    let text = |k: usize| &s[toks[k].1..toks[k].2];
    for (k, b) in block_of.iter_mut().enumerate() {
        *b = open_st.last().copied().unwrap_or(usize::MAX);
        if is_sym(k, b'{') {
            open_st.push(k);
        } else if is_sym(k, b'}') {
            if let Some(o) = open_st.pop() {
                close_at.insert(o, k);
            }
        }
        // cfg lowers `extern crate self as name` to `use self as name`. Each
        // library has its own extern prelude, even when the same package occurs
        // at two versions under distinct workspace names.
        if !crates.is_empty() && is_id(k, b"use") && k + 4 < toks.len()
            && text(k + 1) == b"self" && text(k + 2) == b"as"
            && toks[k + 3].0 == 0 && text(k + 3) != b"_" && text(k + 4) == b";"
        {
            let scope = scope_of(k);
            if scope != usize::MAX && scope == crate_root(scope) && *b == mods[scope].1 {
                ext_alias.insert((scope, text(k + 3)), scope);
            }
        }
    }
    // (the module path a path from the extern prelude of the crate of scope `from` names: `common::block` →
    //  `crypto_common::block`)
    // (as the module it names, if one: Some(None) where the path is the crate's but no module)
    let ext_path = |from: usize, segs: &[Vec<u8>]| -> Option<Option<usize>> {
        if ext_alias.is_empty() {
            return None;
        }
        let t = *ext_alias.get(&(crate_root(from), segs.first()?.as_slice()))?;
        Some(trie.get(trie.node(t), &segs[1..]))
    };
    // モジュールのパス (`crate::a::b` / `a::b` / `self` / `super`) → mods の番号
    // (the paths as ModTrie's nodes: from's module's, and its crate's root module's, joined with segments without being
    // built)
    let resolve_mod = |from: usize, segs: &[Vec<u8>]| -> Option<usize> {
        let mut base: u32 = trie.node(from);
        // (クレートのモジュールの中の `crate::` はそのモジュール)
        let croot: Option<u32> = if from == usize::MAX { None } else { croot_v[from].1 };
        let mut rest = segs;
        if rest.first().is_some_and(|x| x.as_slice() == b"crate") {
            base = croot.unwrap_or(ModTrie::ROOT);
            rest = &rest[1..];
            // Root extern crate items were removed during configuration.
            if !root_externs.is_empty() && let Some(name) = rest.first()
                && let Some(&target) = root_externs.get(&(crate_root(from), name.as_slice()))
            {
                return if rest.len() == 1 { Some(target) } else { trie.get(trie.node(target), &rest[1..]) };
            }
        } else if rest.first().is_some_and(|x| x.as_slice() == b"self") {
            rest = &rest[1..];
            while rest.first().is_some_and(|x| x.as_slice() == b"super") {
                base = trie.parent(base);
                rest = &rest[1..];
            }
        } else if rest.first().is_some_and(|x| x.as_slice() == b"super") {
            // Follow explicit parent scopes before looking for imported modules there.
            while rest.first().is_some_and(|x| x.as_slice() == b"super") {
                base = trie.parent(base);
                rest = &rest[1..];
            }
        } else {
            // (相対パスで見つからなければ crate からとみなす)
            let hit = trie.get(base, rest);
            // (a name of the crate's extern prelude, unless the scope binds the first name in the type namespace itself:
            // a module of that name (whose re-exports the path may go on through, `common::inner` with `pub use
            // crate::local::inner;` in it), or a type. Another crate's module of the name, which the root of the source
            // holds, is none of the crate's; a fn of the name is a value)
            if !ext_alias.is_empty() && !rest.is_empty() && rest.len() == segs.len() {
                let own = |m: usize| !(crate_root(from) == usize::MAX && in_crate(m));
                let local = trie.get(base, &segs[..1]).is_some_and(own) || ty_defs.contains(&(from, segs[0].as_slice()));
                if !local {
                    if let Some(p) = ext_path(from, segs) {
                        return p;
                    }
                }
            }
            if let Some(i) = hit {
                return Some(i);
            }
            if rest.len() > 1 && rest.last().is_some_and(|name| name == b"atomic") && trie.get(base, &rest[..1]).is_some() {
                return None;
            }
            if let Some(croot) = croot {
                // A wrapper can see sibling crates at the joined root,
                // never a module of the consuming binary. In particular
                // its own fmt import must not bind to the binary's mod fmt.
                return trie.get(croot, rest).or_else(|| trie.get(ModTrie::ROOT, rest).filter(|&m| in_crate(m)));
            }
            base = ModTrie::ROOT;
        }
        // (the empty path: the root of the source)
        if base == ModTrie::ROOT && rest.is_empty() {
            return Some(usize::MAX);
        }
        // (a crate root's extern crate: not from the source's root, which root_ext has none of, where the paths that
        // are no module's end, std's among them)
        trie.get(base, rest).or_else(|| {
            if base == ModTrie::ROOT || root_ext.is_empty() {
                return None;
            }
            let (first, tail) = rest.split_first()?;
            let &t = root_ext.get(&(base, first.as_slice()))?;
            trie.get(trie.node(t), tail)
        })
    };
    // (a path from `::` (`::common::block`, edition 2018 on): the name of the crate's extern prelude, else a crate's
    // module; never a module or alias of the scope's. Then the crate root's module, as edition 2015 reads it)
    let resolve_lead = |from: usize, segs: &[Vec<u8>]| -> Option<usize> {
        match ext_path(from, segs) {
            Some(p) => p,
            // (the crate's module by its own name: not through the names the root of the source (a bin) gives crates,
            // which are the bin's alone)
            None => mod_of_path.get(segs).copied().or_else(|| {
                let mut p = vec![b"crate".to_vec()];
                p.extend(segs.iter().cloned());
                resolve_mod(from, &p).filter(|_| in_crate(from))
            }),
        }
    };
    // (whether the `use` at token k starts from `::`, `use ::common::make;`)
    let use_lead = |k: usize| k + 2 < toks.len() && is_sym(k + 1, b':') && is_sym(k + 2, b':');
    // The extern crate's root is visible. Its private modules cannot supply a type-namespace
    // import, even when the same import succeeds because the crate exports a macro by that name.
    let importable_module = |from: usize, target: usize| {
        target != usize::MAX
            && (!in_crate(target) || crate_root(from) == crate_root(target) || mods[target].0.len() == 1
                || mods[target].1.checked_sub(3).is_some_and(|at| is_id(at, b"pub")))
    };
    // (a module imported by `use`, under its own name or another: `use util as u;` with the crate `util`, or
    // `use crate::geom::shape;`. (scope, the name used) → the module, so `u::calls()` is `util::calls()`)
    let mut mod_alias: LMap<(usize, Vec<u8>), usize> = LMap::default();
    let mut use_ranges = Vec::new();
    // (each one's tree, use_walk_in's: walked once, read again below)
    let mut walked: Vec<(Vec<(Vec<Vec<u8>>, Vec<u8>)>, Vec<usize>)> = Vec::new();
    let mut glob_uses = Vec::new();
    // (the names each scope's `use`s bring in, by name: (scope, the name used))
    let mut explicit_module_imports = LSet::default();
    let mut use_names_of: LSet<(usize, Vec<u8>)> = LSet::default();
    // (those of a library's module written `pub use`: what a glob of the module brings, as a 2015 import from the
    // library's root reads it)
    let mut pub_use_names: LSet<(usize, Vec<u8>)> = LSet::default();
    let mut named_atomic_imports = LSet::default();
    // (those written `pub use`: a glob of the module brings them)
    let mut alias_pub: Vec<(usize, Vec<u8>)> = vec![];
    // (a `use` in a block (a fn body) names the module in that block only: (its `{`, its `}`, the name, the module))
    let mut block_alias: Vec<(usize, usize, Vec<u8>, usize, usize)> = vec![];
    // cfg lowers renamed standard crates to absolute imports. Resolve
    // later uses through them without changing the spelling checked by
    // import diagnostics, including imports in child modules.
    let mut standard_roots = LMap::default();
    let mut atomic_module_aliases = LSet::default();
    let mut explicit_atomic_imports = Vec::new();
    let mut sync_uses = Vec::new();
    let mut deferred_module_imports = Vec::new();
    let module_names: LSet<&[u8]> = mods.iter().filter_map(|m| m.0.last().map(Vec::as_slice)).collect();
    let uses_spin_hint = memchr::memmem::find(s, b"spin_loop_hint").is_some();
    let uses_atomic = uses_spin_hint || memchr::memmem::find(s, b"atomic").is_some();
    let mut k = 0;
    while k < toks.len() {
        // Precise capture bounds (`impl Trait + use<T>`) do not introduce an import range.
        if !is_id(k, b"use") || (k + 1 < toks.len() && is_sym(k + 1, b'<')) {
            k += 1;
            continue;
        }
        let sc = scope_of(k);
        let mut e = k;
        while e < toks.len() && !is_sym(e, b';') {
            e += 1;
        }
        use_ranges.push((k, e));
        let mut items = vec![];
        let mut selfs = vec![];
        use_walk_in(&toks, s, k + 1, e, vec![], &mut items, &mut selfs);
        // (in the module's own braces (or at the root), or in a block inside them)
        let own = if sc == usize::MAX { usize::MAX } else { mods[sc].1 };
        let block = block_of[k];
        let lead = use_lead(k);
        for (i, (path, local)) in items.iter().enumerate() {
            if lead && block == own && sc == crate_root(sc)
                && let [name] = path.as_slice()
                && matches!(name.as_slice(), b"std" | b"core" | b"alloc")
                && local != name && local != b"_"
            {
                standard_roots.insert((sc, local.clone()), name.clone());
            }
            if local.as_slice() == b"*" {
                glob_uses.push((sc, k, path.clone(), pub_before(&toks, s, k), lead));
                continue;
            }
            if uses_spin_hint && local.as_slice() != b"_" && !path.is_empty() {
                sync_uses.push((k, path.clone(), local.clone(), selfs.contains(&i)));
            }
            if uses_atomic && matches!(local.as_slice(), b"atomic" | b"spin_loop_hint") {
                explicit_atomic_imports.push((k, path.clone(), local.clone(), selfs.contains(&i)));
            }
            if local.as_slice() != b"_" && !path.is_empty() {
                use_names_of.insert((sc, local.clone()));
                if sc != usize::MAX && crate_root(sc) != usize::MAX && pub_before(&toks, s, k) {
                    pub_use_names.insert((sc, local.clone()));
                }
                if block == own || !close_at.contains_key(&block) {
                    explicit_module_imports.insert((sc, local.clone()));
                }
                if let Some(m) = (if lead { resolve_lead(sc, path) } else { resolve_mod(sc, path) }).filter(|&m| importable_module(sc, m)) {
                    match close_at.get(&block) {
                        // (and its module: a `mod` declared in the block does not see it)
                        Some(&close) if block != own => {
                            if !lead && let [name] = path.as_slice() && name == b"atomic" {
                                atomic_module_aliases.insert(block_alias.len());
                            }
                            block_alias.push((block, close, local.clone(), m, sc));
                        }
                        _ => {
                            if pub_before(&toks, s, k) {
                                alias_pub.push((sc, local.clone()));
                            }
                            mod_alias.insert((sc, local.clone()), m);
                        }
                    }
                } else if path.len() > 1 && (path.first() == path.last()
                    // An explicitly scoped import can name another module's alias, declared later.
                    || !lead && matches!(path[0].as_slice(), b"crate" | b"self" | b"super")
                    // An intermediate module can be a re-export, as in
                    // `pub use common::typenum::consts`.
                    || path.last().is_some_and(|name| module_names.contains(name.as_slice())))
                {
                    deferred_module_imports.push((k, path.clone(), local.clone()));
                }
            }
        }
        walked.push((items, selfs));
        k = e + 1;
    }
    // (a path at token `at` in scope `from`: its first segment through the aliases, the innermost block's first)
    // (a `mod x { .. }` declared in a block (a fn body): (the block's `{`, its `}`, the name, the module, the scope it is
    // declared in). Inside the block it shadows an alias `x` of the module's)
    let mut block_mods: Vec<(usize, usize, Vec<u8>, usize, usize)> = vec![];
    for (m, md) in mods.iter().enumerate() {
        if md.1 < 2 {
            continue;
        }
        let d = md.1 - 2;
        let sc = scope_of(d);
        let own = if sc == usize::MAX { usize::MAX } else { mods[sc].1 };
        let b = block_of[d];
        if let (Some(&c), Some(n)) = (close_at.get(&b), md.0.last()) {
            if b != own {
                block_mods.push((b, c, n.clone(), m, sc));
            }
        }
    }
    // (block_mods' entries by (scope, name), by their block's start: resolve_mod_at looks for a path's first name
    // there)
    let mut block_mods_by: LMap<(usize, &[u8]), Vec<u32>> = LMap::default();
    for (i, b) in block_mods.iter().enumerate() {
        block_mods_by.entry((b.4, b.2.as_slice())).or_default().push(i as u32);
    }
    for ids in block_mods_by.values_mut() {
        ids.sort_by_key(|&i| (block_mods[i as usize].0, i));
    }
    let renamed_in =|m: usize, n: &[u8]| -> Option<Vec<u8>> { renamed_map.get(&(m, n)).cloned() };
    // use 文で取り込んだ名前: (スコープ, 使う名前) → 新しい名前。use 文のトークン範囲は書き換えない
    let mut imports: Vec<(usize, Vec<u8>, Vec<u8>)> = vec![];
    // `use crate::m::*;` で取り込んだモジュール: (スコープ, モジュール)
    let mut globs: Vec<(usize, usize)> = vec![];
    // (モジュール m の中で use した名前を取り込むもの: (スコープ, 使う名前, m, m の中の名前, ブロック))
    let mut pending: Vec<(usize, Vec<u8>, usize, Vec<u8>, Option<(usize, usize)>, u8)> = vec![];
    // (a name a `use` in a block (a fn body) imports, seen in that block only: (its `{`, its `}`, the name used, the new
    // name). The innermost block's wins over the module's items and imports)
    let mut block_imports: Vec<(usize, usize, Vec<u8>, Vec<u8>, usize, u8)> = vec![];
    #[inline]
    fn is_assoc_body(toks: &[(u8, usize, usize)], s: &[u8], open: usize) -> bool {
        let mut j = open;
        let mut assoc = false;
        let mut angle = 0i32;
        while j > 0 {
            j -= 1;
            let (kind, start, end) = toks[j];
            if kind == 0 {
                match &s[start..end] {
                    // `fn f() -> impl Trait` is a function, while `impl Trait for fn()` is an impl.
                    b"fn" if j + 1 < open && toks[j + 1].0 == 0 => return false,
                    b"impl" | b"trait" => assoc = true,
                    _ => {}
                }
                continue;
            }
            if kind != 1 || end != start + 1 { continue; }
            match s[start] {
                b'>' => {
                    let arrow = j > 0 && toks[j - 1].2 == start
                        && matches!(&s[toks[j - 1].1..start], b"-" | b"=");
                    if !arrow { angle += 1; }
                }
                b'<' if angle == 0 => return false,
                b'<' => angle -= 1,
                // Skip brace groups in a const generic argument in the impl header.
                b'}' if angle > 0 => {
                    let mut depth = 1;
                    while j > 0 && depth != 0 {
                        j -= 1;
                        let (kind, start, end) = toks[j];
                        if kind != 1 || end != start + 1 { continue; }
                        depth += i32::from(s[start] == b'}') - i32::from(s[start] == b'{');
                    }
                }
                // (an array type in the header, `impl Tr for [u8; N]`: its `;` is no item's end)
                b']' => {
                    let mut depth = 1;
                    while j > 0 && depth != 0 {
                        j -= 1;
                        let (kind, start, end) = toks[j];
                        if kind != 1 || end != start + 1 { continue; }
                        depth += i32::from(s[start] == b']') - i32::from(s[start] == b'[');
                    }
                }
                b';' | b'{' | b'}' => break,
                _ => {}
            }
        }
        assoc
    }
    let item_ns = |kw: usize, name: usize| {
        if is_id(kw, b"fn") || is_id(kw, b"const") || is_id(kw, b"static") {
            NS_VALUE
        } else if is_id(kw, b"enum") || is_id(kw, b"trait") || is_id(kw, b"type") || is_id(kw, b"union") {
            NS_TYPE
        } else if is_id(kw, b"struct") {
            // (a braced struct is a type only; a tuple or unit struct's name is its constructor too)
            let mut q = name + 1;
            if q < toks.len() && is_sym(q, b'<') {
                let mut depth = 0i32;
                while q < toks.len() {
                    if is_sym(q, b'<') {
                        depth += 1;
                    } else if is_sym(q, b'>') && !is_sym(q - 1, b'-') {
                        depth -= 1;
                        if depth == 0 {
                            q += 1;
                            break;
                        }
                    }
                    q += 1;
                }
            }
            let in_where = is_id(q, b"where");
            while q < toks.len() && !is_sym(q, b'{') && (in_where || !is_sym(q, b'(')) && !is_sym(q, b';') {
                q += 1;
            }
            if q < toks.len() && is_sym(q, b'{') { NS_TYPE } else { NS_ANY }
        } else {
            NS_ANY
        }
    };
    // A const generic starts after '<' or ',', possibly after attributes.
    let const_generic = |mut start: usize| {
        while start > 0 && is_sym(start - 1, b']') {
            let mut open = start - 1;
            let mut depth = 1usize;
            while open > 0 && depth != 0 {
                open -= 1;
                if is_sym(open, b']') { depth += 1; }
                if is_sym(open, b'[') { depth -= 1; }
            }
            if depth != 0 || open == 0 || !is_sym(open - 1, b'#') { break; }
            start = open - 1;
        }
        start > 0 && (is_sym(start - 1, b'<') || is_sym(start - 1, b','))
    };
    // A block's own item takes precedence over a standard glob in its namespace.
    let declaration_block = |at: usize| {
        let block = block_of[at];
        if block != usize::MAX && (block > 0 && is_id(block - 1, b"extern")
            || block > 1 && toks[block - 1].0 == 2 && is_id(block - 2, b"extern"))
        {
            // An extern declaration binds its name outside the extern braces.
            block_of[block]
        } else {
            block
        }
    };
    let mut local_atomic_types = Vec::new();
    if uses_atomic {
        for at in 1..toks.len() {
            let imported_ns = match tok(at) {
                b"atomic" => NS_TYPE,
                b"spin_loop_hint" => NS_VALUE,
                name if name.starts_with(b"atomic__h") => NS_TYPE,
                _ => continue,
            };
            let kw = if at >= 2 && tok(at - 1) == b"mut" { at - 2 } else { at - 1 };
            if !matches!(tok(kw), b"fn" | b"const" | b"static" | b"mod" | b"struct" | b"type" | b"enum" | b"trait" | b"union") { continue; }
            if tok(kw) == b"const" && const_generic(kw) { continue; }
            let ns = if is_id(kw, b"mod") { NS_TYPE } else { item_ns(kw, at) };
            let enclosing = block_of[at];
            if enclosing != usize::MAX && is_assoc_body(&toks, s, enclosing) { continue; }
            let block = declaration_block(at);
            if ns & imported_ns != 0 { named_atomic_imports.insert((block, tok(at).to_vec())); }
            let sc = scope_of(at);
            if let Some(&end) = close_at.get(&block) && (sc == usize::MAX || mods[sc].1 != block) {
                block_imports.push((block, end, tok(at).to_vec(), tok(at).to_vec(), sc, ns));
                if imported_ns == NS_TYPE && ns & NS_TYPE != 0 && !is_id(kw, b"mod") {
                    local_atomic_types.push((block, end, sc, tok(at)));
                }
            }
        }
    }
    let local_atomic_type = |scope, at, wanted: &[u8]| {
        local_atomic_types.iter().filter(|&&(start, end, sc, name)| {
            start < at && at < end && sc == scope && wanted == name
        }).map(|entry| entry.0).max().filter(|&start| {
            !block_mods.iter().any(|module| {
                start < module.0 && module.0 < at && at < module.1 && module.2 == wanted && module.4 == scope
            })
        })
    };
    // Give forwarded types stable names before replacing their aliases.
    // An inner declaration of atomic must not capture an outer type's alias.
    if rename_local_owners && !local_atomic_types.is_empty()
        && sync_uses.iter().any(|(at, path, _, _)| {
            matches!(path.as_slice(), [name] if name == b"atomic")
                && !use_lead(*at) && local_atomic_type(scope_of(*at), *at, b"atomic").is_some()
        })
        && let Some((renamed, _)) = hoist_parts_at(src, 0, Some(&[b"atomic".as_slice()].into_iter().collect()), &[], spans.as_deref_mut(), None, None)
    {
        return rename_module_collisions_pass(&renamed, crates, fix, false, spans).or(Some(renamed));
    }
    // A source type can be closer than the root module found during import
    // collection. Keep its forwarding use scoped to that type.
    if !atomic_module_aliases.is_empty() && !local_atomic_types.is_empty() {
        let mut index = 0;
        block_alias.retain(|&(block, _, _, _, sc)| {
            let current = index;
            index += 1;
            if !atomic_module_aliases.contains(&current) { return true; }
            local_atomic_type(sc, block + 1, b"atomic").is_none()
        });
    }
    // (lead: the path is `::a::b`, whose first name is a crate's (the crate root's in 2015), not an alias a block
    // or a module brings in)
    let resolve_mod_at = |from: usize, segs: &[Vec<u8>], at: usize, names: &Names, lead: bool| -> Option<usize> {
        if lead {
            return resolve_lead(from, segs);
        }
        let alias = segs.first().and_then(|f| {
            // (the innermost block's alias or module of that name, then the module's alias. By the scope and the name
            // first: a crate's text has many, a derive's `extern crate serde as _serde;` each. Of the innermost, the
            // last, block_mods' after block_alias's. Most texts have none of them: no lookup then. A module alias's
            // key is a copy of the name, made only for a name some alias has)
            let mod_alias = || if names.may_alias_module(f) { names.mod_alias.get(&(from, f.clone())).copied() } else { None };
            if names.block_alias.is_empty() && block_mods.is_empty() {
                return mod_alias();
            }
            let alias = names.block_alias_at(from, f, at);
            let module = (!block_mods.is_empty()).then(|| block_mods_by.get(&(from, f.as_slice()))).flatten().and_then(|ids| {
                let before = ids.partition_point(|&i| block_mods[i as usize].0 < at);
                ids[..before].iter().rev().map(|&i| &block_mods[i as usize]).find(|b| at < b.1).map(|b| (b.0, b.3))
            });
            match (alias, module) {
                (Some(a), Some(m)) => Some(if m.0 >= a.0 { m } else { a }),
                (a, m) => a.or(m),
            }
                .map(|b| b.1)
                .or_else(mod_alias)
        });
        if let Some(m) = alias {
            return if segs.len() == 1 { Some(m) } else { trie.get(trie.node(m), &segs[1..]) };
        }
        // (a module a glob of the scope brings in comes before the crate root's and the source root's (the crates'):
        //  prost's `mod string { use super::*; .. bytes::merge_one_copy(..) }` is its sibling `encoding::bytes`, with
        //  the crate `bytes` a dependency)
        // (a scope with no glob first: most have none, and the lookups below are each path's)
        if let Some(f) = segs.first().filter(|f| !matches!(f.as_slice(), b"crate" | b"self" | b"super"))
            && from != usize::MAX
            && names.adj.contains_key(&from)
            && names.may_name_module(f)
            && trie.get(trie.node(from), &segs[..1]).is_none()
            && !ty_defs.contains(&(from, f.as_slice()))
            && let ModHit::One(m) = names.module_via_globs(from, from, f)
        {
            return if segs.len() == 1 { Some(m) } else { names.walk(from, m, &segs[1..]) };
        }
        let direct = resolve_mod(from, segs);
        // A glob can import a module named like an external crate. Look
        // for the lexical binding before falling back to the extern prelude.
        if !names.globs.is_empty() && !segs.is_empty()
            && direct.is_some_and(|m| in_crate(m) && crate_root(m) != crate_root(from))
            && let ModHit::One(m) = names.module_via_globs(from, from, &segs[0])
        {
            return names.walk(from, m, &segs[1..]);
        }
        direct
    };
    // (the namespaces of each definition: a fn / const / static is a value, an enum / trait / type alias a type, a
    //  struct / union both (a tuple struct's constructor); one defined twice under a name, both)
    let mut def_ns: LMap<(usize, Vec<u8>), u8> = LMap::default();
    for d in &defs {
        let kw = if d.2 >= 2 && is_id(d.2 - 1, b"mut") { d.2 - 2 } else { d.2.saturating_sub(1) };
        let ns = item_ns(kw, d.2);
        *def_ns.entry((d.1, d.0.clone())).or_insert(0) |= ns;
    }
    // (what is written `pub`: modules, items, and the aliases, globs and imports below)
    let mod_pub: Vec<bool> = mods.iter().map(|m| m.1 >= 2 && pub_before(&toks, s, m.1 - 2)).collect();
    let mut vis = Vis::default();
    for d in &defs {
        let kw = if d.2 >= 2 && is_id(d.2 - 1, b"mut") { d.2 - 2 } else { d.2.saturating_sub(1) };
        if pub_before(&toks, s, kw) {
            vis.defs.insert((d.1, d.0.clone()));
        }
    }
    vis.aliases.extend(alias_pub.iter().cloned());
    let no_imports: LMap<(usize, Vec<u8>), (Vec<u8>, u8)> = LMap::default();
    // The compatibility lint permits choosing the first re-export. Only
    // inspect crate attributes here, before flattening the dependency graph.
    let allow_ambiguous = memchr::memmem::find(s, b"ambiguous_glob_imports").is_some()
        && (0..toks.len().saturating_sub(6)).any(|k| {
            block_of[k] == usize::MAX && text(k) == b"#" && text(k + 1) == b"!" && text(k + 2) == b"["
                && text(k + 3) == b"allow" && text(k + 4) == b"("
                && (k + 5..toks.len()).take_while(|&i| text(i) != b")").any(|i| text(i) == b"ambiguous_glob_imports")
        });
    macro_rules! names_with {
        ($g:expr, $i:expr) => {
            Names {
                allow_ambiguous,
                mods: &mods,
                mod_pub: &mod_pub,
                vis: &vis,
                trie: &trie,
                mod_alias: &mod_alias,
                block_alias: &block_alias,
                globs: $g,
                adj: {
                    let mut a: LMap<usize, Vec<(usize, usize)>> = LMap::default();
                    for &g in $g.iter() {
                        a.entry(g.0).or_default().push(g);
                    }
                    a
                },
                cycles: Default::default(),
                renamed: &renamed_map,
                def_ns: &def_ns,
                imports: $i,
                // (whether an import of one namespace's item, `name#t` / `name#v`, is there to look for)
                ns_imports: $i.keys().any(|k| k.1.ends_with(b"#t") || k.1.ends_with(b"#v")),
                items: Default::default(),
                modules: Default::default(),
                active_items: Default::default(),
                active_mods: Default::default(),
                mod_names: Default::default(),
                alias_names: Default::default(),
                block_alias_by: Default::default(),
            }
        };
    }
    // (the module of a `use` path, also through modules that globs bring in: in libc, `pub use new::*;` at the root,
    //  `pub(crate) use linux_uapi::*;` in new, and then `pub use crate::linux::can::*;` and, in new,
    //  `pub use linux::types::*;`. The longest prefix that names a module, then the rest segment by segment; from the
    //  scope itself, the crate root too, when none does. `lead`: the path starts from `::`, not from the scope)
    let resolve_path = |sc: usize, path: &[Vec<u8>], at: usize, names: &Names, lead: bool| -> Option<usize> {
        if let Some(m) = resolve_mod_at(sc, path, at, names, lead) {
            return Some(m);
        }
        for cut in (0..path.len()).rev() {
            let start = if cut == 0 { Some(sc).filter(|_| !lead) } else { resolve_mod_at(sc, &path[..cut], at, names, lead) };
            if let Some(m) = start.and_then(|st| names.walk(sc, st, &path[cut..])) {
                return Some(m);
            }
        }
        None
    };
    // A use may name a module that another glob or a deferred alias brings into scope.
    let mut done = vec![false; glob_uses.len()];
    loop {
        let mut added = vec![];
        let mut aliases = vec![];
        {
            let names = names_with!(&globs, &no_imports);
            // `use dep::dep as d` can reach a re-export through a glob. `use crate::imp`
            // can refer to a module imported under an alias at the crate root.
            deferred_module_imports.retain(|(at, path, local)| {
                let sc = scope_of(*at);
                let lead = use_lead(*at);
                let roots = if lead { 0 } else {
                    match path[0].as_slice() {
                        b"self" | b"crate" => 1,
                        b"super" => path.iter().take_while(|name| name.as_slice() == b"super").count(),
                        _ => 0,
                    }
                };
                // Once the explicit scope is known, resolve its path in one walk.
                let target = if roots != 0 {
                    resolve_mod(sc, &path[..roots]).and_then(|module| names.walk(sc, module, &path[roots..]))
                } else {
                    resolve_path(sc, path, *at, &names, lead)
                };
                let Some(target) = target.filter(|&m| importable_module(sc, m)) else {
                    return true;
                };
                aliases.push((*at, sc, local.clone(), target));
                false
            });
            if aliases.is_empty() {
                for (i, (sc, at, path, public, lead)) in glob_uses.iter().enumerate() {
                    if done[i] {
                        continue;
                    }
                    if let Some(m) = resolve_path(*sc, path, *at, &names, *lead) {
                        done[i] = true;
                        added.push(((*sc, m), *public));
                    }
                }
            }
        }
        let resolved_alias = !aliases.is_empty();
        for (at, sc, local, target) in aliases {
            let block = block_of[at];
            let own = mods.get(sc).map_or(usize::MAX, |m| m.1);
            match close_at.get(&block) {
                Some(&close) if block != own => block_alias.push((block, close, local, target, sc)),
                _ => {
                    if pub_before(&toks, s, at) {
                        vis.aliases.insert((sc, local.clone()));
                    }
                    mod_alias.insert((sc, local), target);
                }
            }
        }
        if resolved_alias {
            // An alias can shadow a dependency that a previous glob resolved through.
            globs.clear();
            vis.globs.clear();
            done.fill(false);
            continue;
        }
        let before = (globs.len(), vis.globs.len());
        for (g, is_pub) in added {
            if is_pub {
                vis.globs.insert(g);
            }
            if !globs.contains(&g) {
                globs.push(g);
            }
        }
        if (globs.len(), vis.globs.len()) == before {
            break;
        }
    }
    // enum のバリアント名の位置 (`enum E { Ty(Ty), A }` の `Ty` / `A`) は名前ではないので変えない
    let module_brace = |sc: usize| if sc == usize::MAX { usize::MAX } else { mods[sc].1 };
    // (a module written in a fn's body: its items are the body's, moved out of it later under names of their own, and
    // no path from `crate` names them)
    let in_body = |mut sc: usize| loop {
        let around = match module_brace(sc) {
            usize::MAX => break false,
            brace => block_of[brace],
        };
        if around == usize::MAX { break false; }
        sc = scope_of(around + 1);
        if module_brace(sc) != around { break true; }
    };
    let mut variant_owners = Vec::new();
    let mut variant_toks: Vec<usize> = vec![];
    let mut value_variant_aliases: LSet<Vec<u8>> = LSet::default();
    let mut record_variant_paths: LSet<Vec<u8>> = LSet::default();
    let mut k = 0;
    while k + 1 < toks.len() {
        if is_id(k, b"enum") && toks[k + 1].0 == 0 {
            let j = body_open(s, &toks, k + 2, toks.len());
            if j < toks.len() && is_sym(j, b'{') {
                let first_variant = variant_toks.len();
                let mut d = 0i32;
                let mut expect = true;
                let mut m = j;
                while m < toks.len() {
                    if is_sym(m, b'{') || is_sym(m, b'(') || is_sym(m, b'[') {
                        d += 1;
                    } else if is_sym(m, b'}') || is_sym(m, b')') || is_sym(m, b']') {
                        d -= 1;
                        if d == 0 {
                            break;
                        }
                    } else if d == 1 {
                        if is_sym(m, b',') {
                            expect = true;
                        } else if is_sym(m, b'#') {
                            // 属性はそのまま
                        } else if expect && toks[m].0 == 0 {
                            variant_toks.push(m);
                            expect = false;
                        }
                    }
                    m += 1;
                }
                if variant_aliases && first_variant < variant_toks.len() {
                    variant_owners.push((k, first_variant..variant_toks.len()));
                }
            }
        }
        k += 1;
    }
    let variant_names: LSet<&[u8]> = variant_toks.iter().filter(|_| variant_aliases).map(|&i| tok(i)).collect();
    // (the namespaces of the names `use` imports: (scope, name) -> namespaces)
    // Two named imports can bind the same identifier independently.
    // Keep the first plain binding for unclassified uses and give the
    // second the same namespace key used by split re-exports.
    fn import_key(bindings: &mut LMap<(usize, Vec<u8>), u8>, scope: usize, local: Vec<u8>, ns: u8) -> Vec<u8> {
        let key = (scope, local.clone());
        if (ns == NS_TYPE || ns == NS_VALUE) && bindings.get(&key) == Some(&(NS_ANY ^ ns)) {
            let split = ns_key(&local, ns);
            bindings.insert((scope, split.clone()), ns);
            split
        } else {
            bindings.insert(key, ns);
            local
        }
    }
    let mut import_ns: LMap<(usize, Vec<u8>), u8> = LMap::default();
    let mut import_pub: Vec<(usize, Vec<u8>)> = vec![];
    // A variant's owner can itself be a type import, including a subsequent use or a re-export.
    let mut pending_variants = vec![];
    let mut unchanged_block_imports = Vec::new();
    // (a module's `use super::Item;` of a type it names as it is, (scope, name) -> the type's module: no import is
    //  added for it, and a block's `use Item::{Literal, Space};` there goes through it to the enum)
    let mut plain_type_imports: LMap<(usize, Vec<u8>), usize> = LMap::default();
    let mut direct_std_module_imports = Vec::new();
    let mut block_globs: LMap<(usize, usize, usize), Vec<usize>> = LMap::default();
    let final_globs = globs.clone();
    let sync_names = names_with!(&final_globs, &no_imports);
    // Follow sync and atomic imports through both explicit aliases and visible globs.
    let module_block = |sc: usize| if sc == usize::MAX { usize::MAX } else { mods[sc].1 };
    type SyncAliases = LMap<(usize, Vec<u8>), (Vec<Vec<u8>>, bool)>;
    let standard_root = |name: &[u8]| matches!(name, b"std" | b"core");
    let mut sync_globs: LMap<usize, Vec<(usize, bool)>> = LMap::default();
    let mut std_root_globs: LMap<usize, Vec<(&[u8], bool, usize)>> = LMap::default();
    if uses_spin_hint {
        for (sc, at, path, public, leading) in &glob_uses {
            let source = resolve_path(*sc, path, *at, &sync_names, *leading);
            if let [root] = path.as_slice()
                && (standard_root(root) && *leading || !leading && source.is_none())
            {
                std_root_globs.entry(block_of[*at]).or_default().push((root, *public, module_block(*sc)));
            } else if let Some(target) = source {
                sync_globs.entry(block_of[*at]).or_default().push((target, *public));
            }
        }
    }
    let std_glob_sync = |block, name: &[u8], within: bool, aliases: &SyncAliases| {
        if name != b"sync" { return None; }
        let root = std_root_globs.get(&block)?.iter().find_map(|(root, public, own)| {
            if !within && !public { return None; }
            if standard_root(root) { return Some(root.to_vec()); }
            let mut current = block;
            loop {
                if let Some((path, _)) = aliases.get(&(current, root.to_vec())) {
                    return (path.len() == 1).then(|| path[0].clone());
                }
                if current == *own || current == usize::MAX { return None; }
                current = block_of[current];
            }
        })?;
        Some(vec![root, b"sync".to_vec()])
    };
    let valid_sync_tail = |path: &[Vec<u8>], tail: &[Vec<u8>]| {
        path.len() != 1 || tail.first().is_none_or(|s| s == b"sync")
    };
    let glob_alias = |viewer: usize, mut providers: Vec<usize>, name: &[u8], names: &Names<'_>, aliases: &SyncAliases| {
        let mut visited = LSet::default();
        let mut found: Option<Vec<Vec<u8>>> = None;
        while let Some(module) = providers.pop() {
            if !visited.insert(module) { continue; }
            let block = module_block(module);
            let visible = names.within(viewer, module);
            if let Some((path, public)) = aliases.get(&(block, name.to_vec())) {
                if visible || *public {
                    if found.as_ref().is_some_and(|other| other[1..] != path[1..]) { return None; }
                    if found.is_none() { found = Some(path.clone()); }
                }
                continue;
            }
            // A module's own binding wins over any names from its globs.
            if names.child(viewer, module, name).is_some()
                || names.def_ns.get(&(module, name.to_vec())).is_some_and(|ns| ns & NS_TYPE != 0)
            {
                continue;
            }
            if let Some(path) = std_glob_sync(block, name, visible, aliases) {
                if found.as_ref().is_some_and(|other| other[1..] != path[1..]) { return None; }
                if found.is_none() { found = Some(path); }
            }
            providers.extend(sync_globs.get(&block).into_iter().flatten().filter_map(|&(target, public)| {
                (visible || public).then_some(target)
            }));
        }
        found
    };
    let resolve_sync = |at: usize, path: &[Vec<u8>], leading: bool, names: &Names<'_>, aliases: &SyncAliases| -> Option<Vec<Vec<u8>>> {
        let (first, tail) = path.split_first()?;
        let sc = scope_of(at);
        if standard_root(first) {
            return (valid_sync_tail(&path[..1], tail)
                && (leading || resolve_path(sc, &path[..1], at, names, false).is_none())).then(|| path.to_vec());
        }
        if leading { return None; }
        let own = module_block(sc);
        let mut block = block_of[at];
        let mut source_module = false;
        loop {
            if block_alias.iter().chain(&block_mods).any(|b| b.0 == block && b.2 == *first && b.4 == sc) {
                source_module = true;
                break;
            }
            if first == b"atomic" && named_atomic_imports.contains(&(block, first.clone())) {
                if block != own || names.child(sc, sc, first).is_none() { return None; }
                source_module = true;
                break;
            }
            if let Some((full, _)) = aliases.get(&(block, first.clone())) {
                return valid_sync_tail(full, tail).then(|| [full.as_slice(), tail].concat());
            }
            if block == own || block == usize::MAX { break; }
            block = block_of[block];
        }
        for cut in (1..path.len()).rev() {
            if let Some(m) = resolve_path(sc, &path[..cut], at, names, false) {
                let mut full = glob_alias(sc, vec![m], &path[cut], names, aliases)?;
                let tail = &path[cut + 1..];
                if !valid_sync_tail(&full, tail) { return None; }
                full.extend_from_slice(tail);
                return Some(full);
            }
        }
        // A source binding stops the search even if it did not lead to a
        // standard reexport. In particular, an import can forward a local type.
        if source_module { return None; }
        block = block_of[at];
        loop {
            let direct = aliases.get(&(block, first.clone())).map(|(full, _)| full.clone());
            let from_glob = || {
                let modules = sync_globs.get(&block)?.iter().map(|&(target, _)| target).collect();
                glob_alias(sc, modules, first, names, aliases)
            };
            let from_std = || {
                let path = std_glob_sync(block, first, true, aliases)?;
                let local_type = block == own && (names.child(sc, sc, first).is_some()
                    || def_ns.get(&(sc, first.clone())).is_some_and(|ns| ns & NS_TYPE != 0));
                (!local_type).then_some(path)
            };
            if let Some(mut full) = direct.or_else(from_glob).or_else(from_std) {
                if !valid_sync_tail(&full, tail) { return None; }
                full.extend_from_slice(tail);
                return Some(full);
            }
            if block == own || block == usize::MAX { break; }
            block = block_of[block];
        }
        None
    };
    let mut sync_aliases = SyncAliases::default();
    loop {
        let before = sync_aliases.len();
        for (at, path, local, _) in &sync_uses {
            let key = (block_of[*at], local.clone());
            if sync_aliases.contains_key(&key) { continue; }
            let Some(full) = resolve_sync(*at, path, use_lead(*at), &sync_names, &sync_aliases) else { continue; };
            if full.len() <= 2 || full.len() == 3 && full[2] == b"atomic" {
                sync_aliases.insert(key, (full, pub_before(&toks, s, *at)));
            }
        }
        if sync_aliases.len() == before { break; }
    }
    // Track the source bindings behind explicit reexports before std glob
    // names are synthesized. An alias can forward a value without a type.
    let mut reexports: LMap<(usize, Vec<u8>), Vec<(usize, Vec<u8>, u8)>> = LMap::default();
    if !explicit_atomic_imports.is_empty() {
        for (at, path, local, self_item) in &sync_uses {
            let sc = scope_of(*at);
            if path.len() < 2 || block_of[*at] != module_block(sc) || !pub_before(&toks, s, *at) { continue; }
            let (name, parent) = path.split_last().unwrap();
            if let Some(module) = resolve_path(sc, parent, *at, &sync_names, use_lead(*at)) {
                let want = if *self_item { NS_TYPE } else { NS_ANY };
                reexports.entry((sc, local.clone())).or_default().push((module, name.clone(), want));
            }
        }
    }
    let imported_namespaces = |viewer, module, name: &[u8]| {
        let mut work = vec![(module, name.to_vec(), NS_ANY)];
        let mut seen = LSet::default();
        let mut ns = 0;
        while let Some((module, name, want)) = work.pop() {
            let key = (module, name);
            if !seen.insert((module, key.1.clone(), want)) { continue; }
            if sync_names.within(viewer, module) || vis.defs.contains(&key) {
                ns |= def_ns.get(&key).copied().unwrap_or(0) & want;
            }
            if want & NS_TYPE != 0 && sync_names.child(viewer, module, &key.1).is_some() { ns |= NS_TYPE; }
            if ns & NS_ANY == NS_ANY { break; }
            work.extend(reexports.get(&key).into_iter().flatten().filter_map(|(target, name, forwarded)| {
                let mask = want & forwarded;
                (mask != 0).then(|| (*target, name.clone(), mask))
            }));
            work.extend(sync_names.globs_of(viewer, module).map(|target| (target, key.1.clone(), want)));
        }
        ns
    };
    // Resolve the explicit imports before adding the fallback names from std globs.
    let mut atomic_import_ns = LMap::default();
    for (at, path, local, self_item) in explicit_atomic_imports {
        let sc = scope_of(at);
        let path = resolve_sync(at, &path, use_lead(at), &sync_names, &sync_aliases).unwrap_or(path);
        let Some((name, parent)) = path.split_last() else { continue; };
        let lead = use_lead(at);
        let ns = if self_item {
            NS_TYPE
        } else if let Some(m) = resolve_path(sc, parent, at, &sync_names, lead) {
            imported_namespaces(sc, m, name)
        } else if resolve_path(sc, &path, at, &sync_names, lead).is_some() {
            NS_TYPE
        } else if parent.first().is_some_and(|p| matches!(p.as_slice(), b"std" | b"core" | b"alloc")) {
            std_shadows(parent.last().unwrap(), name)
        } else {
            0
        };
        *atomic_import_ns.entry((block_of[at], local)).or_insert(0) |= if ns == 0 { NS_ANY } else { ns };
    }
    drop(sync_names);
    let use_names = names_with!(&final_globs, &no_imports);
    for (&(k, _), (mut items, selfs)) in use_ranges.iter().zip(std::mem::take(&mut walked)) {
        let sc = scope_of(k);
        if !standard_roots.is_empty() {
            let root = crate_root(sc);
            for (path, _) in &mut items {
                if let [first, _, ..] = path.as_mut_slice()
                    && let Some(name) = standard_roots.get(&(root, first.clone()))
                    && (use_lead(k) || resolve_path(sc, std::slice::from_ref(first), k, &use_names, false).is_none())
                {
                    first.clone_from(name);
                }
            }
        }
        if !sync_aliases.is_empty() {
            for (path, _) in &mut items {
                if let Some(full) = resolve_sync(k, path, use_lead(k), &use_names, &sync_aliases) {
                    *path = full;
                }
            }
        }
        // Qualify the atomic hint and its module when a std glob brings that name into this scope.
        // An item or an explicit import in the same scope takes precedence over the glob.
        let explicit_count = items.len();
        for i in 0..explicit_count {
            let (path, local) = &items[i];
            if local != b"*" || path.len() != 2 || !matches!(path[0].as_slice(), b"std" | b"core") { continue; }
            let module = path[1].clone();
            let root = path[0].clone();
            for &name in numeric_module_consts(&module).iter().chain(if root == b"std" { std_glob_names(&module) } else { &[] }) {
                let child = name.as_bytes().to_vec();
                if !use_names_of.contains(&(sc, child.clone())) && !def_set.contains(&(sc, child.as_slice())) {
                    items.push((vec![root.clone(), module.clone(), child.clone()], child));
                }
            }
        }
        if uses_atomic {
            let glob_items: Vec<_> = items.iter().filter_map(|(path, local)| {
                if local != b"*" || !path.first().is_some_and(|p| matches!(p.as_slice(), b"std" | b"core")) { return None; }
                let child: &[u8] = match &path[1..] {
                    [sync, atomic] if sync == b"sync" && atomic == b"atomic" => b"spin_loop_hint",
                    [sync] if sync == b"sync" => b"atomic",
                    _ => return None,
                };
                if !use_lead(k) && resolve_path(sc, &path[..1], k, &use_names, false).is_some() { return None; }
                let block = block_of[k];
                let ns = if child == b"atomic" { NS_TYPE } else { NS_VALUE };
                let key = (block, child.to_vec());
                let explicit = atomic_import_ns.get(&key).copied().unwrap_or(0);
                if named_atomic_imports.contains(&key) || explicit & ns != 0 {
                    return None;
                }
                let mut full = path.clone();
                full.push(child.to_vec());
                Some((full, child.to_vec()))
            }).collect();
            items.extend(glob_items);
        }
        // (a `pub use`: a glob of this module brings what it imports)
        let reexport = pub_before(&toks, s, k);
        if reexport {
            import_pub.extend(items.iter().filter(|it| !matches!(it.1.as_slice(), b"*" | b"_")).map(|it| (sc, it.1.clone())));
        }
        let own_brace = if sc == usize::MAX { usize::MAX } else { mods[sc].1 };
        let in_block = close_at.get(&block_of[k]).filter(|_| block_of[k] != own_brace).map(|&c| (block_of[k], c));
        let mut add = |local: Vec<u8>, nn: Vec<u8>, ns: u8| match in_block {
            Some((o, c)) => block_imports.push((o, c, local, nn, sc, ns)),
            None => {
                let key = import_key(&mut import_ns, sc, local, ns);
                imports.push((sc, key, nn));
            }
        };
        // Inner globs can shadow either name brought in by an enclosing standard glob.
        if in_block.is_some() && uses_atomic && items.iter().any(|(_, name)| name == b"*") {
            for (name, ns) in [(b"atomic".as_slice(), NS_TYPE), (b"spin_loop_hint", NS_VALUE)] {
                let key = (block_of[k], name.to_vec());
                if named_atomic_imports.contains(&key) || atomic_import_ns.get(&key).is_some_and(|&explicit| explicit & ns != 0) {
                    continue;
                }
                for (path, _) in items.iter().filter(|(_, local)| local == b"*") {
                    let Some(m) = resolve_path(sc, path, k, &use_names, use_lead(k)) else { continue; };
                    let resolved = if ns == NS_TYPE && (use_names.child(sc, m, name).is_some()
                        || matches!(use_names.module_via_globs(sc, m, name), ModHit::One(_)))
                    {
                        Some(name.to_vec())
                    } else {
                        match use_names.item_at(sc, m, name, ns) {
                            GlobHit::Own(_) => Some(name.to_vec()),
                            GlobHit::Item(name, _) => Some(name),
                            _ => None,
                        }
                    };
                    if let Some(resolved) = resolved {
                        add(name.to_vec(), resolved, ns);
                    }
                }
            }
        }
        for (ix, (path, local)) in items.into_iter().enumerate() {
            // (a `self` entry, `use crate::a::m::{self};`, brings m's type namespace only: the module (followed as a
            //  module alias) or a type, not a fn m of a beside it)
            let want = if selfs.contains(&ix) { NS_TYPE } else { NS_ANY };
            if local.as_slice() == b"*" {
                // Module globs were resolved above. Enum globs in a block must be
                // qualified while their lexical bounds are still available.
                if (in_block.is_some() || !variant_names.is_empty()) && !path.is_empty() {
                    // A locally declared enum wins over a same-named
                    // module at the crate root in a relative glob.
                    let local_enum = path.len() == 1 && !use_lead(k)
                        && variant_owners.iter().any(|(at, _)| block_of[*at] == block_of[k] && tok(*at + 1) == path[0]);
                    if !local_enum && let Some(m) = resolve_path(sc, &path, k, &use_names, use_lead(k)) {
                        if let Some((start, end)) = in_block {
                            block_globs.entry((start, end, sc)).or_default().push(m);
                        }
                    } else {
                        pending_variants.push((sc, k, in_block, path, local.clone(), local));
                    }
                }
                continue;
            }
            // (`use crate::fallback::{self, FromStr2 as _};` binds no name: it brings the trait's methods into scope,
            // which the traits-in-scope pass reads. As an import of `_` it would rename every wildcard `_` of the
            // scope, `LexError::Compiler(_) | LexError::CompilerPanic` binding a variable in one alternative (E0408))
            if local.as_slice() == b"_" {
                continue;
            }
            // (a path from std's prelude enum under its bare name, `use Option::{self as State, None as Ended};`
            //  (itertools'): `std::option::Option::..`, where neither the module nor its crate's root (2015's paths) has a
            //  name of its own for it. Another module's says nothing: prost-types' `struct Option`)
            let named_in = |m: usize, n: &[u8]| {
                def_set.contains(&(m, n)) || use_names_of.contains(&(m, n.to_vec()))
                    || matches!(use_names.via_globs(m, m, n, NS_ANY), GlobHit::Own(_) | GlobHit::Item(..))
            };
            let path = match path.first().map(|p| p.as_slice()) {
                Some(r @ (b"Option" | b"Result")) if !named_in(sc, r) && !named_in(crate_root(sc), r) => {
                    let m: &[u8] = if r == b"Option" { b"option" } else { b"result" };
                    [vec![b"std".to_vec(), m.to_vec()], path].concat()
                }
                _ => path,
            };
            // Resolve a bare alias against the module's definitions and imports. The pending pass can
            // follow an imported source, including a forward reference. Block-local `atomic__h` is handled below.
            let path = match path.as_slice() {
                [name] if !use_lead(k) && *name != local && !name.starts_with(b"atomic__h")
                    && !matches!(name.as_slice(), b"self" | b"super" | b"crate" | b"std" | b"core" | b"alloc") =>
                {
                    let key = (sc, name.clone());
                    // (or what a glob of the module brings, `pub use m::*; pub use S as Z;`)
                    let by_glob = || matches!(use_names.via_globs(sc, sc, name, NS_ANY), GlobHit::Own(_) | GlobHit::Item(..));
                    if def_set.contains(&(sc, name.as_slice())) || use_names_of.contains(&key) || by_glob() {
                        vec![b"self".to_vec(), name.clone()]
                    } else if sc != usize::MAX && crate_root(sc) == usize::MAX && def_set.contains(&(usize::MAX, name.as_slice())) {
                        // (2015's path from the crate root, `pub use S as Z;` in a module of the root's S: the check of
                        // the imports rejects it in 2018)
                        vec![b"crate".to_vec(), name.clone()]
                    } else {
                        path
                    }
                }
                _ => path,
            };
            // (a bare 2015 import of a name that the library's root imports, `use Sign;` of the root's
            // `pub use fraction::*;` (fraction): the root's, as `use crate::Sign;` is. No edition is known here: in a
            // later one the path names a crate (E0432), which the check of the imports reports, as for the root's own
            // items below. Never a crate's name, which an import of the crate means in any edition)
            let root = crate_root(sc);
            let path = if let [name] = path.as_slice() && !use_lead(k) && root != usize::MAX && sc != root
                && !matches!(name.as_slice(), b"self" | b"super" | b"crate" | b"std" | b"core" | b"alloc")
                && renamed_in(root, name).is_none()
                && !ext_alias.contains_key(&(root, name.as_slice()))
                && !crates.iter().any(|c| c.as_bytes() == name.as_slice())
                && (use_names_of.contains(&(root, name.clone()))
                    || matches!(use_names.via_globs(root, root, name, NS_ANY), GlobHit::Own(_) | GlobHit::Item(..))
                    // (or a module's `pub use` that a glob of the root brings: `pub use fraction::*;` of
                    // `mod fraction { pub use self::sign::Sign; }`)
                    || final_globs.iter().any(|&(at, m)| at == root && pub_use_names.contains(&(m, name.clone()))))
            {
                vec![b"crate".to_vec(), name.clone()]
            } else {
                path
            };
            if path.len() < 2 {
                if let [name] = path.as_slice() {
                    let standard_crate = matches!(name.as_slice(), b"std" | b"core" | b"alloc")
                        && (use_lead(k) || resolve_path(sc, &path, k, &use_names, false).is_none());
                    let hoisted_atomic = !use_lead(k) && name.starts_with(b"atomic__h") && local_atomic_type(sc, k, name).is_some();
                    if standard_crate || hoisted_atomic {
                        add(local, name.clone(), NS_TYPE);
                    } else if let root = crate_root(sc) && root != usize::MAX && sc != root
                        && let Some(nn) = renamed_in(root, name)
                    {
                        // A bare 2015 import, including `use ::X;`, starts inside the library's wrapper.
                        add(local, nn, def_ns.get(&(root, name.clone())).copied().unwrap_or(NS_ANY) & want);
                    }
                }
                continue;
            }
            let (mpath, name) = path.split_at(path.len() - 1);
            if in_block.is_some() && local == b"atomic" && resolve_path(sc, &path, k, &use_names, use_lead(k)).is_some() {
                add(local, name[0].clone(), NS_TYPE);
                continue;
            }
            // (an item of std under another name, `use std::cell::LazyCell as Lazy;`: the name is its path. A macro
            // too, `pub use std::println as say;`: what `m::say!(..)` names, a macro only beside the module's own
            // `fn say`. Not in a block that way: there its bare `say()` would take the import)
            let own = def_set.contains(&(sc, local.as_slice()));
            let std_item = matches!(mpath[0].as_slice(), b"std" | b"core" | b"alloc")
                && (!path.get(1).is_some_and(|p| p == b"sync" || p == b"future" || p == b"hint") || use_lead(k)
                    || resolve_path(sc, &mpath[..1], k, &use_names, false).is_none());
            // Exported macros refer back to these patterns through the
            // defining crate, even if the re-export keeps the original name.
            if std_item && reexport && in_block.is_none()
                && matches!(mpath, [root, module] if matches!(root.as_slice(), b"std" | b"alloc") && module == b"string")
                && name[0] == b"ToString"
            {
                add(local, path.join(b"::".as_slice()), NS_TYPE);
                continue;
            }
            if std_item && reexport && in_block.is_none() && matches!(mpath[0].as_slice(), b"std" | b"core") {
                let ns = match (&mpath[1..], name[0].as_slice()) {
                    ([m, ty], b"Some" | b"None") if m == b"option" && ty == b"Option" => NS_VALUE,
                    ([m, ty], b"Ok" | b"Err") if m == b"result" && ty == b"Result" => NS_VALUE,
                    ([m], b"Range") if m == b"ops" => NS_TYPE,
                    _ => 0,
                };
                if ns != 0 {
                    add(local, path.join(b"::".as_slice()), ns);
                    continue;
                }
            }
            if std_item && reexport && in_block.is_none() && name[0].starts_with(b"__")
                && let Some(original) = standard_type_export(&mpath[mpath.len() - 1], &name[0])
            {
                // Lowering keeps references in the exporter tied to the
                // prelude type. Downstream imports still use the public name.
                let public = if local == name[0] { original.to_vec() } else { local };
                import_pub.push((sc, public.clone()));
                add(public, name[0].clone(), NS_TYPE);
                continue;
            }
            // Qualify these standard modules only at the members that need disambiguation.
            // The ordinary name map would also rewrite value bindings and fields such as path.
            if std_item && local == name[0]
                && matches!(path.as_slice(), [root, name] if root == b"std" && name == b"path"
                    || matches!(root.as_slice(), b"std" | b"core") && name == b"ptr")
                && (use_lead(k) || resolve_path(sc, &mpath[..1], k, &use_names, false).is_none())
            {
                direct_std_module_imports.push((sc, in_block, path[0].clone(), local, reexport));
                continue;
            }
            // Keep imports of shared function names tied to the module they name.
            let by_path = matches!((mpath.last().map(|m| m.as_slice()), name[0].as_slice()),
                (Some(b"slice"), b"from_ref" | b"from_mut") | (Some(b"fs"), b"copy") | (Some(b"ptr"), b"replace"));
            // (a block's `use std::slice::from_ref;` beside the module's own `fn from_ref` shadows it there: renamed, in
            //  every namespace)
            let renames = (local != name[0] || by_path) && !(own && in_block.is_some() && !by_path);
            // (and one under its own name that std_shadows names, `use core::fmt::Result;`, in that item's namespaces:
            //  beside the scope's own item of another namespace (a `fn Result`), and in a block beside the module's
            //  `type Result<T>` too, which it shadows there (at a module's level the two are an E0255))
            // (and std::os::unix::net's `SocketAddr`, by its module's two names: std::net's is the one the bare name is)
            let unix_addr = matches!(mpath, [.., unix, net] if unix == b"unix" && net == b"net") && name[0] == b"SocketAddr";
            // The bare fallback for mathematical constants is f64. Preserve
            // the width of an explicit import, including a block-local use.
            let math_const = matches!(mpath, [root, module, constants]
                if matches!(root.as_slice(), b"std" | b"core") && matches!(module.as_slice(), b"f32" | b"f64")
                    && constants == b"consts");
            // (and one of a name the program's items have, in a module whose glob may bring one of them: proptest's
            //  `use core::iter::Fuse;` beside `use crate::strategy::*;`, which has its own `struct Fuse`. The import
            //  shadows the glob, in the namespaces of those items; a module of std's in the types' alone, `use
            //  std::char;` beside `use nom::character::complete::char;` (cexpr))
            let glob_shadow = || {
                if in_block.is_some() || !scopes_of.contains_key(name[0].as_slice()) || !final_globs.iter().any(|g| g.0 == sc) {
                    return 0;
                }
                let of_std = if mpath.len() == 1 { NS_TYPE } else { NS_ANY };
                of_std & def_ns.iter().filter(|((_, n), _)| *n == name[0]).fold(0, |ns, (_, &d)| ns | d)
            };
            let shadow_ns = if local != name[0] { 0 } else if unix_addr { NS_TYPE } else if math_const { NS_VALUE }
                else { match std_shadows(&mpath[mpath.len() - 1], &name[0]) { 0 => glob_shadow(), ns => ns } };
            let clash = def_ns.get(&(sc, local.clone())).is_some_and(|&d| d & shadow_ns != 0);
            let shadows = shadow_ns != 0 && (!clash || in_block.is_some());
            if std_item && (renames || shadows) && local.as_slice() != b"_" {
                let mut full = vec![];
                let future_type = matches!(mpath, [root, module] if matches!(root.as_slice(), b"std" | b"core")
                    && module == b"future" && matches!(name[0].as_slice(), b"Ready" | b"Pending"));
                if matches!(mpath, [root, module] if matches!(root.as_slice(), b"std" | b"core")
                    && module == b"hint" && name[0] == b"assert_unchecked")
                {
                    // Keep the import's identity after scope flattening, including in const bodies.
                    full.extend_from_slice(b"__core_assert_unchecked");
                } else {
                    if future_type {
                        full.extend_from_slice(b"::");
                    }
                    for (i, seg) in path.iter().enumerate() {
                        if i > 0 {
                            full.extend_from_slice(b"::");
                        }
                        full.extend_from_slice(seg);
                    }
                }
                // (a `self` entry, `use std::io::{self as sio};`, the module only: no macro)
                let std_sync_module = match path.as_slice() {
                    [_, sync] => sync == b"sync",
                    [_, sync, atomic] => sync == b"sync" && atomic == b"atomic",
                    _ => false,
                };
                let ns = if std_sync_module || future_type {
                    NS_TYPE
                } else if shadows {
                    shadow_ns
                } else if own && !by_path {
                    NS_MACRO
                } else {
                    NS_ANY | NS_MACRO
                };
                let ns = if want == NS_TYPE { ns & NS_TYPE } else { ns };
                if ns != 0 {
                    let split = ix >= explicit_count && atomic_import_ns.contains_key(&(block_of[k], local.clone()));
                    let local = if in_block.is_none() && split {
                        ns_key(&local, ns)
                    } else {
                        local
                    };
                    add(local, full, ns);
                }
                continue;
            }
            // (none when the name is only a value, beside the module a `self` entry names)
            let found = resolve_path(sc, mpath, k, &use_names, use_lead(k)).filter(|&m| {
                if !variant_aliases || m == usize::MAX || local == name[0] { return true; }
                // A block-local module with the enum's name is visible only in that block.
                let outer = block_of[mods[m].1];
                outer == module_brace(scope_of(mods[m].1.saturating_sub(1)))
                    || close_at.get(&outer).is_some_and(|&end| outer < k && k < end)
            }).map(|m| (m, def_ns.get(&(m, name[0].clone())).copied().unwrap_or(NS_ANY) & want));
            // Defer variant owners until their type imports have been resolved.
            if found.is_none() && variant_names.contains(name[0].as_slice()) {
                pending_variants.push((sc, k, in_block, mpath.to_vec(), name[0].clone(), local));
                continue;
            }
            if let Some((m, ns)) = found.filter(|f| f.1 != 0) {
                if !variant_names.is_empty() && let Some((start, end)) = in_block && local == name[0]
                    && def_set.contains(&(m, local.as_slice())) && !renamed_map.contains_key(&(m, local.as_slice()))
                {
                    unchanged_block_imports.push((start, end, local.clone(), local.clone(), sc, ns));
                }
                if let Some(nn) = renamed_in(m, &name[0]) {
                    // (and the item of the other namespace the name has there: libc's `fn sigaction` beside the
                    //  `struct sigaction` a glob brings, under `name#t` / `name#v`, which a lookup of that namespace reads)
                    //  (not for a `self` entry: the module only)
                    let second = if want == NS_ANY { other_ns_item(&use_names, m, &name[0], ns, &nn) } else { None };
                    // (or what m's own `use` of the name brings, which is read later: syn's `mod ident { pub use
                    //  proc_macro2::Ident; pub fn Ident(..) }`, whose `crate::ident::Ident` is the struct in a type's
                    //  place and the fn in a call)
                    let later = second.is_none() && want == NS_ANY && (ns == NS_TYPE || ns == NS_VALUE) && use_names_of.contains(&(m, name[0].clone()));
                    if let Some((n2, other)) = second {
                        add(ns_key(&local, other), n2, other);
                    } else if later {
                        let other = NS_ANY ^ ns;
                        let key = if in_block.is_some() { local.clone() } else { ns_key(&local, other) };
                        pending.push((sc, key, m, name[0].clone(), in_block, other));
                    }
                    add(local, nn, ns);
                } else if !def_set.contains(&(m, name[0].as_slice())) {
                    // (`pub use` で取り込み直した名前かもしれない: 後で解く)
                    pending.push((sc, local, m, name[0].clone(), in_block, want));
                } else if local != name[0] || reexport && in_block.is_none()
                    || in_block.is_some() && matches!(local.as_slice(), b"atomic" | b"spin_loop_hint")
                {
                    // A same-named re-export still defines a binding that another import can name.
                    add(local, name[0].clone(), ns);
                } else if in_block.is_none() && local == name[0] && ns & NS_TYPE != 0 && !variant_names.is_empty() {
                    plain_type_imports.insert((sc, local.clone()), m);
                }
            }
        }
    }
    drop(use_names);
    vis.imports.extend(import_pub.iter().cloned());
    // (再輸出 `pub use crate::shape::Shape;` を辿る: a name module p.2 imports by name, or one its globs pass on, globs
    //  of globs too (libc's prelude `use crate::{size_t};` with the root's `pub use unix::*;`). Until no more resolve)
    loop {
        let mut map: LMap<(usize, Vec<u8>), (Vec<u8>, u8)> = LMap::default();
        for i in &imports {
            let key = (i.0, i.1.clone());
            let ns = import_ns.get(&key).copied().unwrap_or(NS_ANY);
            map.entry(key).or_insert((i.2.clone(), ns));
        }
        let mut found_any = vec![];
        let mut rest = vec![];
        // (the other namespace's items of the names found, other_ns_item: (scope, key, item, namespace))
        let mut seconds = vec![];
        {
            let names = names_with!(&final_globs, &map);
            let mut hits = vec![];
            for p in std::mem::take(&mut pending) {
                // (as module p.2 sees it: what its globs bring is what it imports)
                match names.item_at(p.2, p.2, &p.3, p.5) {
                    GlobHit::Item(nn, ns) => {
                        // (not for a `self` entry, which is the module (the type namespace) only. A block's import too:
                        //  prettyplease's `fn expr_verbatim(..) { use syn::Ident; struct Builtin { name: Ident } .. }`,
                        //  syn's struct in a type's place)
                        let second = if p.5 == NS_ANY { other_ns_item(&names, p.2, &p.3, ns, &nn) } else { None };
                        hits.push((p, nn, ns, second));
                    }
                    // (an item a glob brings under its own name, imported under another: `pub use m::*; pub use S as
                    //  Z;`, where Z is m's S)
                    GlobHit::Own(t) if t != p.2 && p.1 != p.3 && !p.1.contains(&b'#') => {
                        let ns = names.def_ns.get(&(t, p.3.clone())).copied().unwrap_or(NS_ANY) & p.5;
                        let nn = p.3.clone();
                        hits.push((p, nn, ns, None));
                    }
                    _ => rest.push(p),
                }
            }
            // (one namespace's item of a module whose import of the other namespace's is found in this round too: the
            //  name taken again in the next, with both. syn's `use crate::{Ident}` of the root's `pub use
            //  crate::ident::Ident;`, a fn there and proc_macro2's struct, whose struct the root's `Ident#t` names)
            let found_now: Vec<(usize, Vec<u8>)> = hits.iter().map(|h| (h.0 .0, h.0 .1.clone())).collect();
            // A glob can give an answer before an explicit re-export
            // of the same name is ready. Resolve the upstream imports
            // first, including when the explicit chain takes several rounds.
            let mut waiting = LSet::default();
            if !names.adj.is_empty() {
                for p in rest.iter().chain(hits.iter().map(|h| &h.0)) {
                    if p.4.is_none() && names.adj.contains_key(&p.0) {
                        waiting.insert((p.0, p.1.clone()));
                    }
                }
            }
            let provisional = |m: usize, name: &[u8]| !waiting.is_empty() && waiting.contains(&(m, name.to_vec()));
            let progress = hits.iter().any(|(p, ..)| !provisional(p.2, &p.3));
            for (p, nn, ns, second) in hits {
                let defer = second.is_none() && p.5 == NS_ANY && (ns == NS_TYPE || ns == NS_VALUE) && found_now.contains(&(p.2, ns_key(&p.3, NS_ANY ^ ns)));
                if defer || progress && provisional(p.2, &p.3) {
                    rest.push(p);
                    continue;
                }
                if let Some((n2, other)) = second {
                    // (a block's import keeps the name as written, with the namespace beside it)
                    let key = if p.4.is_some() { p.1.clone() } else { ns_key(&p.1, other) };
                    seconds.push((p.0, key, n2, other, p.4));
                }
                found_any.push((p, nn, ns))
            }
        }
        pending = rest;
        if found_any.is_empty() {
            if pending_variants.is_empty() { break; }
            // Most source files have no variant imports. Index enum owners only when
            // an import names a declared variant, or a block glob may bring it in.
            let mut enum_variants: LMap<(usize, Vec<u8>), LMap<Vec<u8>, bool>> = LMap::default();
            for (owner, range) in &variant_owners {
                let variants = enum_variants.entry((block_of[*owner], tok(*owner + 1).to_vec())).or_default();
                variants.extend(variant_toks[range.clone()].iter().map(|&i| (tok(i).to_vec(), is_sym(i + 1, b'{'))));
            }
            let names = names_with!(&final_globs, &map);
            let mut public_variants = vec![];
            // Flattened type names identify module-owned enums, including ones reached through imports.
            let mut owners = LMap::default();
            for ((block, en), variants) in &enum_variants {
                let parent = if *block == usize::MAX { usize::MAX } else { scope_of(*block + 1) };
                if *block == module_brace(parent) {
                    owners.insert(renamed_in(parent, en).unwrap_or_else(|| en.clone()), (!in_body(parent), variants));
                }
            }
            // Give local enum owners their hoisted names *before* substituting variant paths.
            // The path then keeps the import's owner when an inner block declares the same type.
            let local_names: LSet<&[u8]> = enum_variants.keys()
                .filter(|(block, _)| *block != usize::MAX && *block != module_brace(scope_of(*block + 1)))
                .map(|(_, name)| name.as_slice()).collect();
            if rename_local_owners && !local_names.is_empty() && pending_variants.iter().any(|(_, _, _, path, _, _)| path.len() == 1 && local_names.contains(path[0].as_slice()))
                && let Some((renamed, _)) = hoist_parts_at(src, 0, Some(&local_names), &[], spans.as_deref_mut(), None, None)
            {
                return rename_module_collisions_pass(&renamed, crates, fix, false, spans).or(Some(renamed));
            }
            // Explicit imports in a block take precedence over names brought in by a glob.
            pending_variants.sort_by_key(|(_, _, _, _, variant, _)| variant.as_slice() == b"*");
            for (sc, k, in_block, mpath, variant, local) in std::mem::take(&mut pending_variants) {
                let (en, modules) = mpath.split_last().unwrap();
                let imported = |nn: Vec<u8>| owners.get(&nn).map(|&(rooted, variants)| (nn, rooted, variants));
                let module_owner = |m| match names.item_at(sc, m, en, NS_TYPE) {
                    GlobHit::Item(nn, _) => imported(nn),
                    GlobHit::Own(m) => imported(renamed_in(m, en).unwrap_or_else(|| en.clone())),
                    _ => None,
                };
                let owner = if modules.is_empty() {
                    let mut block = block_of[k];
                    loop {
                        if block == module_brace(sc) || block == usize::MAX {
                            break module_owner(sc)
                                .or_else(|| plain_type_imports.get(&(sc, en.clone())).and_then(|&m| imported(renamed_in(m, en).unwrap_or_else(|| en.clone()))))
                                .or_else(|| module_owner(crate_root(sc)));
                        }
                        if let Some(variants) = enum_variants.get(&(block, en.clone())) {
                            break Some((en.clone(), false, variants));
                        }
                        if let Some(i) = block_imports.iter().find(|i| i.0 == block && i.2 == *en && i.5 & NS_TYPE != 0) {
                            break imported(i.3.clone());
                        }
                        block = block_of[block];
                    }
                } else {
                    resolve_path(sc, modules, k, &names, use_lead(k)).and_then(module_owner)
                };
                let Some((mut prefix, rooted, variants)) = owner else { continue };
                if rooted { prefix.splice(..0, b"crate::".iter().copied()); }
                prefix.extend_from_slice(b"::");
                let mut add_variant = |variant: &[u8], local: Vec<u8>, record: bool, glob: bool| {
                    let mut qualified = prefix.clone();
                    qualified.extend_from_slice(variant);
                    let ns = if record { NS_TYPE } else { NS_VALUE };
                    if let Some((o, c)) = in_block {
                        if glob && block_imports.iter().any(|i| i.0 == o && i.2 == local && i.5 & ns != 0) { return; }
                        block_imports.push((o, c, local.clone(), qualified.clone(), sc, ns));
                    } else {
                        if glob && (explicit_module_imports.contains(&(sc, local.clone()))
                            || def_ns.get(&(sc, local.clone())).is_some_and(|&d| d & ns != 0)
                            || import_ns.get(&(sc, local.clone())).is_some_and(|&d| d & ns != 0)) {
                            return;
                        }
                        if glob && pub_before(&toks, s, k) { public_variants.push((sc, local.clone())); }
                        import_ns.insert((sc, local.clone()), ns);
                        imports.push((sc, local.clone(), qualified.clone()));
                    }
                    if record { record_variant_paths.insert(qualified); } else { value_variant_aliases.insert(local); }
                };
                if variant == b"*" {
                    for (v, &record) in variants { add_variant(v, v.clone(), record, true); }
                } else if let Some(&record) = variants.get(&variant) {
                    add_variant(&variant, local, record, false);
                }
            }
            vis.imports.extend(public_variants);
            continue;
        }
        for (sc, k2, n2, other, in_block) in seconds {
            if let Some((o, c)) = in_block {
                block_imports.push((o, c, k2, n2, sc, other));
                continue;
            }
            import_ns.insert((sc, k2.clone()), other);
            imports.push((sc, k2, n2));
        }
        for (p, nn, ns) in found_any {
            let ns = ns & p.5;
            match p.4 {
                Some((o, c)) => block_imports.push((o, c, p.1, nn, p.0, ns)),
                None => {
                    let key = import_key(&mut import_ns, p.0, p.1, ns);
                    imports.push((p.0, key, nn));
                }
            }
        }
    }
    // An unchanged explicit import in a block still shadows a variant alias.
    // The block lookup prefers this explicit import over a glob at the same depth.
    let shadows_variant = |name: &[u8]| value_variant_aliases.contains(name) || !record_variant_paths.is_empty() && (
        imports.iter().any(|(_, local, path)| local == name && record_variant_paths.contains(path.as_slice()))
            || block_imports.iter().any(|(_, _, local, path, _, _)| local == name && record_variant_paths.contains(path.as_slice()))
    );
    unchanged_block_imports.retain(|(_, _, name, _, _, _)| shadows_variant(name));
    block_imports.append(&mut unchanged_block_imports);
    // 書き換え
    // (飛ばすトークン (use 文・バリアント名)、定義の名前のトークン、取り込んだ名前の表 (先のものが勝つ))
    let mut skip: Vec<bool> = vec![false; toks.len()];
    for &(a, b) in &use_ranges {
        let mut k = a;
        while k < (b + 1).min(toks.len()) {
            skip[k] = true;
            k += 1;
        }
    }
    if !unraw.is_empty() {
        for (i, token) in toks.iter().enumerate() {
            let start = token.1;
            if start >= 3 && s[start - 3] == b'\'' && unraw.contains(&start) { skip[i] = true; }
        }
    }
    let mut variant_tok: Vec<bool> = vec![false; toks.len()];
    for &v in &variant_toks {
        skip[v] = true;
        variant_tok[v] = true;
    }
    // (nor an attribute's tokens or a macro's name: `#[derive(Eq)]` / `write!(..)` beside a module's `type Eq` /
    // `fn write`. The modules of a macro's path are a path's, `m::say!(..)`'s m)
    let macro_ns = macro_ns_toks(&toks, s);
    for (sk, &m) in skip.iter_mut().zip(&macro_ns) {
        *sk |= m;
    }
    let mut def_tok: Vec<bool> = vec![false; toks.len()];
    for d in &defs {
        def_tok[d.2] = true;
    }
    let mut imp_map: LMap<(usize, Vec<u8>), (Vec<u8>, u8)> = LMap::default();
    for i in &imports {
        let key = (i.0, i.1.clone());
        let ns = import_ns.get(&key).copied().unwrap_or(NS_ANY);
        imp_map.entry(key).or_insert((i.2.clone(), ns));
    }
    // A glob's ordinary imports may hide an alias in an enclosing scope. Resolve
    // just the names the lexer can rewrite and respect explicit imports first.
    if !block_globs.is_empty() {
        let mut aliases: LSet<(Vec<u8>, u8)> = value_variant_aliases.iter().map(|name| (name.clone(), NS_VALUE)).collect();
        aliases.extend(imports.iter().map(|(_, name, path)| (name, path))
            .chain(block_imports.iter().map(|(_, _, name, path, _, _)| (name, path)))
            .filter(|(_, path)| record_variant_paths.contains(path.as_slice()))
            .map(|(name, _)| (name.clone(), NS_TYPE)));
        let names = names_with!(&final_globs, &imp_map);
        // A named import only shadows a glob in its own namespace.
        let mut missing: LMap<usize, LSet<(Vec<u8>, u8)>> = LMap::default();
        for (open, _, name, _, _, ns) in &block_imports {
            if *ns == NS_VALUE || *ns == NS_TYPE {
                missing.entry(*open).or_default().insert((name.clone(), NS_ANY ^ ns));
            }
        }
        for ((start, end, sc), targets) in block_globs {
            for (name, ns) in aliases.iter().chain(missing.get(&start).into_iter().flatten()) {
                if block_imports.iter().any(|i| i.0 == start && i.2 == *name && i.5 & ns != 0) { continue; }
                let mut found = GlobHit::None;
                for &m in &targets {
                    if !add_hit(&mut found, names.item_at(sc, m, name, *ns)) {
                        found = GlobHit::Ambiguous;
                        break;
                    }
                }
                let replacement = match found {
                    GlobHit::None => continue,
                    GlobHit::Item(renamed, _) => renamed,
                    GlobHit::Own(_) | GlobHit::Ambiguous => name.clone(),
                };
                block_imports.push((start, end, name.clone(), replacement, sc, *ns));
            }
        }
    }
    // (変える名前・取り込んだ名前のハッシュ: 当たらない名前は表を引かない。偶然当たっても表を引くだけ)
    let mut interest: LSet<u64> = LSet::default();
    for r in &renamed {
        interest.insert(name_hash(&r.1));
    }
    fn bare_name(name: &[u8]) -> &[u8] {
        name.strip_suffix(b"#t").or_else(|| name.strip_suffix(b"#v")).unwrap_or(name)
    }
    for (_, name, _) in &imports {
        interest.insert(name_hash(bare_name(name)));
    }
    for i in &block_imports {
        interest.insert(name_hash(&i.2));
    }
    // (block_imports of each name, in their order: the scans below for a name read only the name's)
    let mut imports_by_name: LMap<&[u8], Vec<usize>> = LMap::default();
    for (i, b) in block_imports.iter().enumerate() {
        imports_by_name.entry(b.2.as_slice()).or_default().push(i);
    }
    let block_imports_of = |n: &[u8]| imports_by_name.get(n).map_or(&[][..], |v| v.as_slice()).iter().map(|&i| &block_imports[i]);
    // (the names as the rewrite sees them: through globs, by namespace, with what `use` imports)
    let names = names_with!(&final_globs, &imp_map);
    let local_tok;
    {
        // (and the names of std items under another name: `let release = 1;` beside `use std::mem::drop as release;`
        // is the local; and of a block's value of the scope under another name, `use value as imported;` beside
        // `let imported = 3;`)
        let std_path = |nn: &[u8]| {
            let nn = nn.strip_prefix(b"::").unwrap_or(nn);
            [&b"std::"[..], b"core::", b"alloc::"].iter().any(|p| nn.starts_with(p))
        };
        // (an item's own name, not a variant's path: the names here are read file-wide, and `selected` of one fn's
        // `use E::A as selected;` is a record variant's pattern in another's)
        let renamed_import = |local: &[u8], nn: &[u8]| !nn.windows(2).any(|w| w == b"::") && bare_name(local) != nn;
        let renamed_names: Vec<&[u8]> = renamed
            .iter()
            .map(|r| r.1.as_slice())
            .chain(imports.iter().filter(|i| std_path(&i.2)).map(|i| bare_name(&i.1)))
            .chain(block_imports.iter().filter(|i| std_path(&i.3) || i.5 & NS_TYPE == 0 && renamed_import(&i.2, &i.3)).map(|i| bare_name(&i.2)))
            .collect();
        let loop_binding = |k| {
            let sc = scope_of(k);
            let n = tok(k);
            matches!(names.item_at(sc, sc, n, NS_VALUE), GlobHit::None)
                && !block_imports_of(n).any(|b| b.0 < k && k < b.1 && b.2 == n && b.4 == sc && b.5 & NS_VALUE != 0)
        };
        local_tok = local_binding_tokens(s, &toks, &tags, &renamed_names, Some(&value_variant_aliases), &|_| false, &loop_binding);
    }
    // A declaration in a block can shadow a module's import in the type namespace. Keep the spelling of these
    // declarations, which have no value constructor of their own, until the item hoister runs.
    // Value items can also shadow a renamed module item throughout their block.
    let mut block_values: LMap<&[u8], Vec<(usize, usize, usize)>> = LMap::default();
    let mut block_types: LMap<&[u8], Vec<(usize, usize, usize)>> = LMap::default();
    let has_value_aliases = !value_variant_aliases.is_empty();
    let has_record_aliases = !record_variant_paths.is_empty();
    let future_type_imports: LSet<&[u8]> = imports.iter().map(|(_, name, path)| (name, path))
        .chain(block_imports.iter().map(|(_, _, name, path, _, _)| (name, path)))
        .filter(|(_, path)| is_standard_future_type(path))
        .map(|(name, _)| bare_name(name)).collect();
    let track_block_values = !interest.is_empty();
    // (whether token k is directly in an impl / trait body: its innermost `{` opens one, `impl .. {` / `trait .. {`)
    let assoc_body: Vec<bool> = {
        let mut out = vec![false; toks.len()];
        let mut stack: Vec<bool> = vec![];
        for k in 0..toks.len() {
            if is_sym(k, b'{') {
                stack.push(is_assoc_body(&toks, s, k));
            } else if is_sym(k, b'}') {
                stack.pop();
            } else {
                out[k] = stack.last().copied().unwrap_or(false);
                if out[k] || toks[k].0 != 0 { continue; }
                let kw = tok(k);
                let base_type = matches!(kw, b"enum" | b"trait" | b"type" | b"union");
                let atomic_type = uses_atomic && kw == b"struct" && k + 1 < toks.len() && tok(k + 1) == b"atomic";
                let future_type = kw == b"struct" && k + 1 < toks.len() && future_type_imports.contains(tok(k + 1));
                let struct_type = kw == b"struct" && (has_record_aliases || has_value_aliases || atomic_type || future_type);
                let value_item = track_block_values && match kw {
                    b"const" => k == 0 || !is_sym(k - 1, b'*'),
                    b"static" => toks[k].1 == 0 || s[toks[k].1 - 1] != b'\'',
                    b"fn" | b"struct" => true,
                    _ => false,
                };
                if !base_type && !struct_type && !value_item { continue; }
                let name = if kw == b"static" && is_id(k + 1, b"mut") { k + 2 } else { k + 1 };
                if name >= toks.len() || toks[name].0 != 0 || def_tok[name] { continue; }
                // (a const item is `const NAME:`: not an inline assembly's const operand, `k = const SHIFT_BITS,`
                // (lzma-rust2), which names a value of the module's)
                if kw == b"const" && !(name + 1 < toks.len() && is_sym(name + 1, b':')) { continue; }
                let ty = base_type || atomic_type || future_type || struct_type && (has_record_aliases || value_variant_aliases.contains(tok(name)));
                let value = value_item && interest.contains(&name_hash(tok(name)))
                    // A const generic is scoped to its own item.
                    && !(kw == b"const" && const_generic(k))
                    && item_ns(k, name) & NS_VALUE != 0;
                if ty || value {
                    let sc = scope_of(k);
                    let block = declaration_block(k);
                    if block != module_brace(sc) && let Some(&end) = close_at.get(&block) {
                        if ty { block_types.entry(tok(name)).or_default().push((block, end, sc)); }
                        if value { block_values.entry(tok(name)).or_default().push((block, end, sc)); }
                    }
                }
            }
        }
        out
    };
    let local_value_block = |name: &[u8], at, scope| {
        block_values.get(name)?.iter().filter(|&&(start, end, module)| start < at && at < end && module == scope)
            .map(|&(start, _, _)| start).max()
    };
    let mut repl: Vec<(usize, usize, Vec<u8>)> = vec![]; // (開始トークン, 終了トークン (含む), 新しいテキスト)
    // (what a path names of an alias: an integer's bounds, or a function of the aliased type, `libc::c_int::try_from(x)`
    // (mio's epoll selector))
    let alias_item = |w: &[u8]| matches!(w, b"MAX" | b"MIN" | b"BITS") || w.first().is_some_and(|c| c.is_ascii_lowercase());
    let libc_crate = if crates.iter().any(|name| name == "libc") {
        mod_of_path.get(&vec![b"libc".to_vec()]).copied()
    } else {
        None
    };
    let mut k = 0;
    let source_start = |k: usize| {
        let start = toks[k].1;
        if !unraw.is_empty() && toks[k].0 == 0 && unraw.contains(&start) {
            start - 2
        } else {
            start
        }
    };
    while k < toks.len() {
        // (a format string's inline capture of a renamed const or static, `format!("{TZ}/{n}")` in a crate's module:
        // the capture names the item as a path would. Only a name in upper case: a lower-case capture is far more often
        // a local, which this pass does not see inside the string)
        if toks[k].0 == 2 && !skip[k] && matches!(s[toks[k].1], b'"' | b'r') && format_string_arg(&toks, s, k) {
            // In format!("{item}", item = item()) only the call names a
            // module item. Explicit labels also shadow implicit captures.
            let mut labels = Vec::new();
            let mut depth = 0;
            for j in k + 1..toks.len() {
                match tok(j) {
                    b"(" | b"[" | b"{" => depth += 1,
                    b")" | b"]" | b"}" if depth == 0 => break,
                    b")" | b"]" | b"}" => depth -= 1,
                    b"," if depth == 0 && j + 3 < toks.len() && toks[j + 1].0 == 0
                        && is_sym(j + 2, b'=') && !is_sym(j + 3, b'=') =>
                    {
                        skip[j + 1] = true;
                        labels.push(tok(j + 1));
                    }
                    _ => {}
                }
            }
            let lit = tok(k);
            let mut out: Vec<u8> = Vec::with_capacity(lit.len());
            // (inside: between an argument's braces, where a name before a `$` is its width or precision,
            // `{frame_ip:HEX_WIDTH$?}`)
            let (mut i, mut changed, mut inside) = (0, false, false);
            while i < lit.len() {
                if !inside && lit[i..].starts_with(b"{{") {
                    out.extend_from_slice(b"{{");
                    i += 2;
                    continue;
                }
                if inside && (lit[i].is_ascii_alphabetic() || lit[i] == b'_') {
                    let mut e = i;
                    while e < lit.len() && is_ident_cont(lit[e]) {
                        e += 1;
                    }
                    let name = &lit[i..e];
                    let capture = match lit.get(e) {
                        Some(b'}' | b':') => lit[i - 1] == b'{',
                        end => end == Some(&b'$'),
                    };
                    let mut item = None;
                    if capture && name[0].is_ascii_uppercase() && interest.contains(&name_hash(name)) && !labels.contains(&name) {
                        // (a block's import of the name first, the nearest, as for a name written as a path)
                        let sc = scope_of(k);
                        let local = local_value_block(name, k, sc);
                        let blk = block_imports_of(name).filter(|b| {
                            b.0 < k && k < b.1 && b.2 == name && b.4 == sc && b.5 & NS_VALUE != 0
                                && local.is_none_or(|start| start < b.0)
                        }).max_by_key(|b| b.0).map(|b| b.3.clone());
                        item = blk.or_else(|| if local.is_none() { names.lookup(sc, name, NS_VALUE) } else { None })
                            .filter(|nn| !nn.contains(&b':'));
                    }
                    changed |= item.is_some();
                    out.extend_from_slice(item.as_deref().unwrap_or(name));
                    i = e;
                    continue;
                }
                match lit[i] {
                    b'{' => inside = true,
                    b'}' => inside = false,
                    _ => {}
                }
                out.push(lit[i]);
                i += 1;
            }
            if changed {
                repl.push((k, k, out));
            }
            k += 1;
            continue;
        }
        // (not a lifetime's name, `'union`: a lifetime is no item to rename)
        if toks[k].0 != 0 || skip[k] || (toks[k].1 >= 1 && s[toks[k].1 - 1] == b'\'') {
            k += 1;
            continue;
        }
        if local_tok[k] != 0 && !(has_value_aliases && local_tok[k] == NS_TYPE && value_variant_aliases.contains(tok(k))) {
            k += 1;
            continue;
        }
        // (a field or method after `.`; not a range's end, `a..name()`)
        let prev_dot = k >= 1 && is_sym(k - 1, b'.') && !(k >= 2 && is_sym(k - 2, b'.'));
        // (`::name` at a path's start, `::re::label` / `<T as ::re::Tr>`, is a path from the extern crate `name`: read as
        // `re::label` is. After `=>` / `->` too, whose `>` closes no generics: a match arm's `Some(x) =>
        // ::quote::__private::RepInterp(x)`, `$crate`'s from a dependency's macro)
        let arrow = |j: usize| j >= 1 && (is_sym(j - 1, b'=') || is_sym(j - 1, b'-')) && toks[j - 1].2 == toks[j].1;
        // `impl<T> ::dep::Trait` starts a new path after the generic parameters.
        let after_impl_params = |end: usize| {
            if !is_sym(end, b'>') {
                return false;
            }
            let (mut angles, mut groups) = (0, 0);
            for q in (1..=end).rev() {
                match tok(q) {
                    b"}" | b")" | b"]" => groups += 1,
                    b"{" | b"(" | b"[" if groups == 0 => return false,
                    b"{" | b"(" | b"[" => groups -= 1,
                    _ if groups > 0 => {}
                    b">" if !arrow(q) => angles += 1,
                    b"<" => {
                        angles -= 1;
                        if angles == 0 {
                            return is_id(q - 1, b"impl");
                        }
                    }
                    b";" => return false,
                    _ => {}
                }
            }
            false
        };
        let leading = k >= 2
            && is_sym(k - 1, b':')
            && is_sym(k - 2, b':')
            && (k == 2
                || !(toks[k - 3].0 == 0 || (is_sym(k - 3, b'>') && !arrow(k - 3)))
                || (toks[k - 3].0 == 0
                    && matches!(tok(k - 3), b"as" | b"dyn" | b"impl" | b"for" | b"in" | b"return" | b"let" | b"mut" | b"ref" | b"box" | b"where" | b"use" | b"pub" | b"else" | b"match" | b"if" | b"while" | b"move" | b"break" | b"yield" | b"const" | b"static" | b"unsafe"))
                || after_impl_params(k - 3));
        let prev_path = k >= 2 && is_sym(k - 1, b':') && is_sym(k - 2, b':') && !leading;
        // (impl / trait の中の関連型の定義 `type Buffer = ..;` は、同じ名前のトップレベルの型があっても変えない)
        let assoc_def = k >= 1 && is_id(k - 1, b"type") && !def_tok[k];
        // (nor a method's `fn find(&self ..)` in an impl / trait beside a module's `fn find`: only the item is renamed.
        // A fn nested in a body is renamed with its calls, as before)
        let method_def = k >= 1 && is_id(k - 1, b"fn") && !def_tok[k] && assoc_body[k];
        if prev_dot || prev_path || assoc_def || method_def || k > 0 && is_id(k - 1, b"mod") {
            k += 1;
            continue;
        }
        // パス `a::b::Name` (先頭から)
        let mut j = k;
        while j + 3 < toks.len() && is_sym(j + 1, b':') && is_sym(j + 2, b':') && toks[j + 3].0 == 0 {
            j += 3;
        }
        // (変える名前・取り込んだ名前でもなく、パスの先頭でもないなら何もしない。A number's suffix is no name: `0u8`
        //  beside fastrand's `fn u8` (#254))
        if j == k && (!interest.contains(&name_hash(tok(k))) || number_suffix(s, toks[k].1)) {
            k += 1;
            continue;
        }
        // (nor an associated type's name in a binding, `TryStream<Error = Error>`: the trait's `Error`, not io's that
        // a `use std::io::Error` brings; its value after the `=` is read as any type is (futures-util))
        if assoc_binding_key_in(&toks, s, k, &angle_scopes_cell) {
            k += 1;
            continue;
        }
        let mut segs: Vec<Vec<u8>> = vec![tok(k).to_vec()];
        let mut jj = k;
        while jj < j {
            jj += 3;
            segs.push(tok(jj).to_vec());
        }
        let sc = scope_of(k);
        let block_type = !leading && !block_types.is_empty() && block_types.get(tok(k)).is_some_and(|defs| {
            let nearest = defs.iter().filter(|&&(start, end, module)| start < k && k < end && module == sc).map(|d| d.0).max();
            nearest.is_some_and(|at| {
                !block_alias.iter().chain(&block_mods).any(|&(start, end, ref name, _, module)| at < start && start < k && k < end && module == sc && name.as_slice() == tok(k))
                    && !block_imports_of(tok(k)).any(|&(start, end, ref name, _, module, ns)| at < start && start < k && k < end && module == sc && ns & NS_TYPE != 0 && name.as_slice() == tok(k))
            })
        });
        if block_type && j > k {
            k = j + 1;
            continue;
        }
        // (a type's place looks only at types: `*mut stat` beside `fn stat` is the struct a glob brings. Not a path a `(`
        //  follows, after its last segment: a call, `0 < dep::f()`)
        let after = if j + 3 < toks.len() && !record_variant_paths.is_empty() && is_sym(j + 1, b':') && is_sym(j + 2, b':') && is_sym(j + 3, b'<') {
            turbofish_end(&toks, s, j + 3).map_or(j + 1, |end| end + 1)
        } else { j + 1 };
        let call = after < toks.len() && (is_sym(after, b'(') || is_sym(after, b'!'));
        // (a call's name is a value (a fn, a tuple struct's constructor); a type's place, a type)
        // (and so is a tuple struct's or variant's field, `struct SysInfo(libc::sysinfo);`, and a struct literal's
        //  name, `libc::stat { .. }`, not in an `if` / `while` / `match` / `for` head, whose `{` opens the block: nix's
        //  `libc::sysinfo` is the struct that globs bring from deeper down than libc's `fn sysinfo` (#254))
        //  (a field's place first by its neighbours, `(` / `,` / `pub` / `)` / `]` before it and `,` / `)` / `<` after:
        //  the scan back to its parenthesis is for those)
        let start = if leading { k - 2 } else { k };
        let field_like = || {
            start >= 1
                && (is_sym(start - 1, b'(') || is_sym(start - 1, b',') || is_id(start - 1, b"pub") || is_sym(start - 1, b')') || is_sym(start - 1, b']'))
                && j + 1 < toks.len()
                && (is_sym(j + 1, b',') || is_sym(j + 1, b')') || is_sym(j + 1, b'<'))
        };
        let path_argument = |k: usize, after: usize| {
            if !(k >= 1 && (is_sym(k - 1, b'(') || is_sym(k - 1, b',')) && after < toks.len() && (is_sym(after, b')') || is_sym(after, b','))) {
                return false;
            }
            let (mut q, mut d, mut steps) = (k, 0i32, 0);
            while q > 0 && steps < 400 {
                q -= 1;
                steps += 1;
                if is_sym(q, b')') || is_sym(q, b']') || is_sym(q, b'}') {
                    d += 1;
                } else if is_sym(q, b'[') || is_sym(q, b'{') || (is_sym(q, b';') && d == 0) {
                    if d == 0 {
                        return false;
                    }
                    d -= 1;
                } else if is_sym(q, b'(') {
                    if d == 0 {
                        // (not a fn pointer's type, `fn(u8)`, nor a tuple struct's or variant's fields,
                        //  `struct u8x2(u8, u8);` / `enum E { lower(u8) }`)
                        // A named function's parameter list can include commas inside a type argument.
                        let declaration = (q >= 2 && matches!(tok(q - 2), b"fn" | b"struct" | b"union"))
                            || (q >= 1 && variant_tok[q - 1]);
                        // (nor a reference's lifetime, `&'pin (BytesMut)`: a parenthesized type)
                        let lifetime = q >= 1 && toks[q - 1].1 >= 1 && s[toks[q - 1].1 - 1] == b'\'';
                        return q >= 1 && toks[q - 1].0 == 0 && s[toks[q - 1].1].is_ascii_lowercase()
                            && !is_id(q - 1, b"fn") && !declaration && !lifetime;
                    }
                    d -= 1;
                }
            }
            false
        };
        // In a record expression the colon introduces a value. The same
        // punctuation in a declaration introduces a type.
        // Reject declaration blocks before scanning backwards over fields.
        // The full check also rules out nested argument lists and statements.
        let field_value = start >= 3 && is_sym(start - 1, b':') && toks[start - 2].0 == 0
            && block_of[start - 2] != usize::MAX && block_of[start - 2] != 0
            && !variant_tok[block_of[start - 2] - 1]
            && record_expression_open(&toks, s, block_of[start - 2], true)
            && is_shorthand_field(&toks, s, start - 2, j, true);
        // (what type arguments and one more `::` follow, `ArrayVec::<_, N>::new()`, is a type wherever it stands)
        let typed_head = j + 3 < toks.len() && is_sym(j + 1, b':') && is_sym(j + 2, b':') && is_sym(j + 3, b'<')
            && turbofish_end(&toks, s, j + 3).is_some_and(|end| end + 2 < toks.len() && is_sym(end + 1, b':') && is_sym(end + 2, b':'));
        let want = if typed_head {
            NS_TYPE
        } else if call || field_value {
            NS_VALUE
        } else if type_place_before(&toks, s, start)
            || (start > 0 && is_sym(start - 1, b'<') && after < toks.len() && is_id(after, b"as")
                && turbofish_end(&toks, s, start - 1).is_some_and(|end| end + 2 < toks.len() && is_sym(end + 1, b':') && is_sym(end + 2, b':')))
            || (after < toks.len() && is_sym(after, b'{') && !in_cond_head(&toks, s, start))
            || (field_like() && tuple_field_place(&toks, s, start, &variant_tok))
        {
            NS_TYPE
        } else {
            NS_ANY
        };
        // The extern prelude exposes a root crate alias in child
        // modules too. Preserve the full standard path for types like
        // alloc::vec::Drain, unless a nearer binding shadows that alias.
        if !standard_roots.is_empty() && !leading && segs.len() > 1
            && let Some(root) = standard_roots.get(&(crate_root(sc), segs[0].clone()))
            && resolve_path(sc, &segs[..1], k, &names, false).is_none()
            && !block_imports_of(&segs[0]).any(|b| b.0 < k && k < b.1 && b.2 == segs[0] && b.4 == sc && b.5 & NS_TYPE != 0)
            && (sc == crate_root(sc) || !explicit_module_imports.contains(&(sc, segs[0].clone())))
        {
            repl.push((k, k, root.clone()));
            k = j + 1;
            continue;
        }
        // `string::ParseError` through an import of std's `string` (`use std::string;`, or proptest's facade
        // re-export of it, `crate::std_facade::string::ParseError` once the import of the facade's `string` is
        // expanded), where no module of the program's is `string` there: std's path, which ast_types maps. (an import
        // of a `string` that is no module of the program's, by the module whose `string` the path names, beside the
        // crate's own `mod string` (proptest's), which a bare `string` would otherwise fall back to)
        let sn = segs.len();
        if !leading && sn >= 2 && segs[sn - 2] == b"string" && segs[sn - 1] == b"ParseError"
            && !matches!(segs[0].as_slice(), b"std" | b"core" | b"alloc")
            && let Some(m) = if sn == 2 { Some(sc) } else { resolve_path(sc, &segs[..sn - 2], k, &names, false) }
            && (sn > 2 || !block_imports_of(&segs[0]).any(|b| b.0 < k && k < b.1 && b.2 == segs[0] && b.4 == sc))
            && if explicit_module_imports.contains(&(m, segs[sn - 2].clone())) {
                !names.mod_alias.contains_key(&(m, segs[sn - 2].clone()))
            } else {
                sn == 2 && resolve_path(sc, &segs[..1], k, &names, false).is_none() && names.child(sc, sc, b"string").is_none()
            }
        {
            repl.push((k, j, b"std::string::ParseError".to_vec()));
            k = j + 1;
            continue;
        }
        // An imported standard module has no source module ID. Honor its lexical
        // binding before falling back to a same-named module at the crate root.
        if !leading && segs.len() == 2 && (matches!(segs[1].as_slice(), b"spin_loop_hint" | b"write" | b"replace")
            || segs[0] == b"ptr" && segs[1] == b"read"
            || segs[0] == b"path" && segs[1] == b"Iter")
        {
            let first = segs[0].as_slice();
            let binding = block_imports_of(first).filter(|b| {
                b.0 < k && k < b.1 && b.2 == first && b.4 == sc && b.5 & NS_TYPE != 0
            }).max_by_key(|b| b.0);
            let source_block = block_alias.iter().chain(&block_mods).filter(|b| {
                b.0 < k && k < b.1 && b.2 == first && b.4 == sc
            }).map(|b| b.0).max();
            let direct = matches!((first, segs[1].as_slice()), (b"ptr", b"read" | b"write" | b"replace") | (b"path", b"Iter")).then(|| {
                direct_std_module_imports.iter().filter(|(module, range, _, name, _)| {
                    *module == sc && name == first && range.is_none_or(|(start, end)| start < k && k < end)
                }).max_by_key(|(_, range, _, _, _)| range.map(|(start, _)| start))
            }).flatten();
            let selected = if let Some((_, range, root, module, _)) = direct.filter(|(_, range, _, _, _)| {
                let start = range.map(|(start, _)| start);
                let other = binding.map(|b| b.0).max(source_block);
                other.is_none() || other < start
            }) {
                if range.is_some() || names.child(sc, sc, first).is_none() {
                    let mut path = root.clone();
                    path.extend_from_slice(b"::");
                    path.extend_from_slice(module);
                    Some(path)
                } else {
                    None
                }
            } else if let Some(binding) = binding {
                source_block.is_none_or(|block| block < binding.0).then(|| binding.3.clone())
            } else if source_block.is_none() && names.child(sc, sc, first).is_none() {
                names.lookup_type(sc, first)
            } else {
                None
            };
            if let Some(path) = selected.filter(|path| {
                match segs[1].as_slice() {
                    b"write" => matches!(path.as_slice(), b"std::fmt" | b"core::fmt" | b"std::ptr" | b"core::ptr"),
                    b"read" | b"replace" => matches!(path.as_slice(), b"std::ptr" | b"core::ptr"),
                    b"Iter" => path == b"std::path",
                    _ => matches!(path.as_slice(), b"std::sync::atomic" | b"core::sync::atomic")
                        || path.starts_with(b"atomic__h") && local_atomic_type(sc, k, path).is_some(),
                }
            }) {
                repl.push((k, k, path));
                k = j + 1;
                continue;
            }
        }
        // An absolute standard primitive path still denotes the builtin
        // type beside a local core::primitive or std::primitive module.
        if leading && segs.len() >= 3 && matches!(segs[0].as_slice(), b"core" | b"std")
            && segs[1] == b"primitive" && is_primitive_name(&segs[2])
        {
            k = j + 1;
            continue;
        }
        let external_std_macro = || {
            leading && segs.len() == 2 && matches!(segs[0].as_slice(), b"std" | b"core" | b"alloc")
                && is_std_macro(std::str::from_utf8(&segs[1]).unwrap_or(""))
        };
        if segs.len() >= 2 {
            // 接頭辞のいちばん長いモジュールから見る
            let mut done = false;
            for cut in (1..segs.len()).rev() {
                // (a module by its path, or through modules that globs bring in: `facade::api::T` with facade's
                //  `pub use crate::pkg::*;`)
                if let Some(m) = resolve_path(sc, &segs[..cut], k, &names, leading) {
                    if m == usize::MAX && !(segs[0].as_slice() == b"crate") {
                        continue;
                    }
                    // (its item, what it imports, or what its globs pass on, globs of globs too: libc's root
                    //  `pub use unix::*;` then unix's `pub use self::linux::*;` give `crate::gid_t` / `libc::passwd`)
                    // (a segment a path goes on after names a type or module: `m::E::V(..)`'s E is no call)
                    // (and a macro's name, the last of `m::say!(..)`, a macro: std's that m imports, never m's
                    // `fn say`)
                    let w = if cut + 1 < segs.len() {
                        NS_TYPE
                    } else if macro_ns[j] {
                        // A leading standard macro path names the external crate beside a source module of that name.
                        if external_std_macro() {
                            done = true;
                            break;
                        }
                        NS_MACRO
                    } else if want == NS_ANY && after + 1 < toks.len() && is_sym(after, b'.') && !is_sym(after + 1, b'.') {
                        NS_VALUE
                    } else if want == NS_ANY && names.split_ns(m, &segs[cut]) {
                        // A path passed to a call can name a function reexported
                        // alongside a record of the same name.
                        if path_argument(start, after) { NS_VALUE } else { NS_TYPE }
                    } else {
                        want
                    };
                    if let Some(nn) = names.lookup_from(sc, m, &segs[cut], w) {
                        // segs[..=cut] を新しい名前にする (`::re::label`: the leading `::` too, as the name is the item's)
                        repl.push((if leading { k - 2 } else { k }, k + 3 * cut, nn));
                        done = true;
                    } else if matches!(&segs[cut..], [module, function] if module == b"ptr" && matches!(function.as_slice(), b"read" | b"write"))
                        && let Some((_, _, root, _, _)) = direct_std_module_imports.iter().find(|(owner, range, _, name, public)| {
                            *owner == m && range.is_none() && name == b"ptr" && (*public || m == sc)
                        })
                    {
                        // The re-export has no source module ID, but its function still belongs to core or std.
                        let mut path = root.clone();
                        path.extend_from_slice(b"::ptr::");
                        path.extend_from_slice(&segs[cut + 1]);
                        repl.push((start, j, path));
                        done = true;
                    } else if libc_crate == Some(m) && cut + 2 == segs.len()
                        && segs[cut].starts_with(b"c_") && alias_item(&segs[cut + 1])
                    {
                        // libc re-exports these aliases from core::ffi through its platform modules.
                        let mut path = b"core::ffi::".to_vec();
                        path.extend_from_slice(&segs[cut]);
                        repl.push((start, k + 3 * cut, path));
                        done = true;
                    } else if cut + 1 == segs.len() && w & NS_VALUE != 0 && !module_consts.is_empty()
                        && let GlobHit::Own(owner) = names.item_at(m, m, &segs[cut], NS_VALUE)
                        && module_consts.contains(&(owner, segs[cut].as_slice()))
                    {
                        // Keep this a path in a pattern, where a bare lowercase name
                        // could introduce a binding instead of testing the constant.
                        let mut nn = if in_body(owner) { [mods[owner].0.last().unwrap().as_slice(), b"::"].concat() } else { b"crate::".to_vec() };
                        nn.extend_from_slice(&segs[cut]);
                        repl.push((start, j, nn));
                        done = true;
                    } else if matches!(segs[0].as_slice(), b"self" | b"super") && in_body(m)
                        && matches!(names.item_at(m, m, &segs[cut], w), GlobHit::Own(_))
                    {
                        // (an item of a module in a fn's body, by a path up to that module: by the module's name, as a
                        // path down to it. `super::h` in the body is the item of the module around the fn)
                        repl.push((k, k + 3 * cut, [mods[m].0.last().unwrap().as_slice(), b"::", segs[cut].as_slice()].concat()));
                        done = true;
                    }
                    break;
                }
            }
            if done {
                k = j + 1;
                continue;
            }
            // A macro expansion can leave the qualified assertion after the import was resolved.
            if let [root, module, function] = segs.as_slice()
                && function == b"assert_unchecked" && module == b"hint" && matches!(root.as_slice(), b"std" | b"core")
                && !leading && call && is_sym(after, b'(')
                && resolve_path(sc, &segs[..1], k, &names, false).is_none()
                && names.lookup_type(sc, root).is_none_or(|name| name == *root)
                && !block_imports.iter().any(|(open, close, name, path, owner, ns)| {
                    *open < k && k < *close && *owner == sc && *ns & NS_TYPE != 0 && name == root && path != root
                })
            {
                repl.push((k, j, b"__core_assert_unchecked".to_vec()));
                k = j + 1;
                continue;
            }
        }
        // 裸の名前 (フィールドの宣言・初期化 `name: ..` は除く)
        let next_colon = k + 1 < toks.len() && is_sym(k + 1, b':') && !(k + 2 < toks.len() && is_sym(k + 2, b':'));
        // (but a bound of a `where` clause, `where JsValue: From<T>`, is a type: back over the clause's other bounds to
        // its `where`, not past an unclosed bracket or the end of an item)
        let in_where = || {
            let mut j = k;
            let mut d = 0i32;
            let mut n = 0;
            while j > 0 && n < 400 {
                j -= 1;
                n += 1;
                if toks[j].0 == 0 && tok(j) == b"where" && d == 0 {
                    return true;
                }
                if toks[j].0 == 1 {
                    match s[toks[j].1] {
                        b')' | b']' | b'}' => d += 1,
                        b'(' | b'[' | b'{' => {
                            if d == 0 {
                                return false;
                            }
                            d -= 1;
                        }
                        b';' if d == 0 => return false,
                        _ => {}
                    }
                }
            }
            false
        };
        let is_def = def_tok[k];
        // (the contextual keyword of a union's declaration, `union union { .. }` in a module that renames a `union`:
        // the keyword stays, its name after it is the one renamed)
        let union_kw = tok(k) == b"union" && k + 2 < toks.len() && toks[k + 1].0 == 0 && (is_sym(k + 2, b'{') || is_sym(k + 2, b'<') || is_id(k + 2, b"where"));
        if !union_kw {
            let n = tok(k);
            // (a primitive type's name that is not called, `Result<u32, Error>` / `[u8]` / `u32::MAX`, is the primitive
            //  unless a type of that name shadows it: getrandom's `pub fn u32() -> Result<u32, Error>` is a value, and
            //  the `u32` beside it stays the type (#254). A call, `u32()`, is the fn, and so is a call's argument by
            //  itself, `.map_or(x, char)`: a lowercase name before the `(` calls a fn or method, whose arguments are values
            let call_arg = || path_argument(k, k + 1);
            // (and so is a value in an expression's place: a `let`'s or an assignment's, `let f = u32;` (not a binding or
            //  a default among generics, `Iterator<Item = u8>` / `<T = u8>`), an operand of a comparison, `f == u32` /
            //  `u32 != f` / `f <= u32` (fn pointers compare; arithmetic on them is no Rust), an arm's, `=> u32`, and after
            //  `return` / `break`. A type's place is many more (`[u8]`, `(u8, char)`, `impl X for u8`, ..): what is
            //  neither is a type. A path's head, `n == u32::MAX`, is the type's in any place)
            // (a struct literal there, `let s = S {};` / `=> S { .. }` / `return S {}`, names the type: rustc resolves it
            //  among types. After a comparison a `{` opens the `if`'s block, `if x == B { .. }`: the operand is a value)
            let literal = k + 1 < toks.len() && is_sym(k + 1, b'{');
            let value_place = || {
                if is_sym(k - 1, b'=') {
                    // (`==` / `!=` / `<=` / `>=`, or a compound assignment: an operand)
                    let op = k >= 2 && toks[k - 2].0 == 1 && toks[k - 2].2 == toks[k - 1].1 && b"=!<>+-*/%&|^".contains(&s[toks[k - 2].1]);
                    let binding = k >= 3 && toks[k - 2].0 == 0 && (is_sym(k - 3, b'<') || is_sym(k - 3, b','));
                    return op || (!binding && !literal);
                }
                // (the left operand of `==` / `!=`; not of `<=` / `>=`, whose `>` may close generics, `Vec<u8>= ..`)
                let cmp_next = k + 2 < toks.len() && (is_sym(k + 1, b'=') || is_sym(k + 1, b'!')) && is_sym(k + 2, b'=') && toks[k + 1].2 == toks[k + 2].1;
                cmp_next || (!literal && ((k >= 2 && is_sym(k - 1, b'>') && is_sym(k - 2, b'=')) || is_id(k - 1, b"return") || is_id(k - 1, b"break")))
            };
            // (or a method's receiver, nom's `u8.map(|x| x as i8)` of its `fn u8`: no type is followed by a `.` (a `..` may
            //  close a range, `0..u8`))
            let receiver = || k + 1 < toks.len() && is_sym(k + 1, b'.')
                && !(k + 2 < toks.len() && is_sym(k + 2, b'.') && toks[k + 1].2 == toks[k + 2].1);
            let prim = (j > k || !call) && is_primitive_name(n) && !(j == k && k >= 1 && want != NS_TYPE && (call_arg() || value_place() || receiver()));
            // (a block's own import first: `fn f() { use b::g; g() }` beside a module-level `g`; for a primitive's name,
            //  one in the type namespace, `use crate::Byte as u8;`, as it shadows the primitive)
            // (the first segment of a path that goes on is a type or module: `E::V(..)`)
            // (and so is a `where` clause's bounded name, `where Ident: PartialEq<I>`: a type)
            let w = if j > k || (want == NS_ANY && next_colon && !is_def && in_where()) { NS_TYPE } else { want };
            let w = if w == NS_ANY && !is_def && names.split_ns(sc, n) && !(k >= 1 && (value_place() || call_arg())) { NS_TYPE } else { w };
            let w = if block_type && w != NS_VALUE {
                if w == NS_ANY && k >= 1 && (value_place() || call_arg() || value_variant_aliases.contains(n) && !next_colon && !is_def) {
                    NS_VALUE
                } else {
                    k += 1;
                    continue;
                }
            } else {
                w
            };
            if !leading && j == k && w != NS_TYPE && !block_values.is_empty()
                && let Some(at) = local_value_block(n, k, sc)
                && !block_imports_of(n).any(|b| at < b.0 && b.0 < k && k < b.1 && b.4 == sc && b.5 & NS_VALUE != 0 && b.2 == n)
            {
                k += 1;
                continue;
            }
            // (in the place's namespaces: a block's `use crate::a::E::{self};` is the type, not the call `E()` nor the
            //  value of `let f = E;` (a value's place, as for a primitive's name above). A type's place that finds none
            //  takes any, as `lookup` does, but not for a primitive's name)
            let in_block = || {
                if is_def {
                    return None;
                }
                let of = |b: &&(usize, usize, Vec<u8>, Vec<u8>, usize, u8)| b.0 < k && k < b.1 && b.2 == n && b.4 == sc;
                if !block_imports_of(n).any(|b| of(&b)) {
                    return None;
                }
                let find = |ns: u8| block_imports_of(n).filter(|b| of(b) && b.5 & ns != 0).max_by_key(|b| b.0).map(|b| b.3.clone());
                if prim || w == NS_TYPE && matches!(n, b"atomic" | b"spin_loop_hint") {
                    find(NS_TYPE)
                } else if w == NS_TYPE {
                    find(NS_TYPE).or_else(|| find(NS_ANY))
                } else if w == NS_ANY && j == k && k >= 1 && (value_place() || call_arg()) {
                    find(NS_VALUE)
                } else {
                    find(w)
                }
            };
            // (the scope's own item, its import, or what its globs pass on, globs of globs too, all of them compared
            //  (two distinct is ambiguous): libc's unix sees `time_t` of linux_like/linux/gnu/b64; a definition is its own)
            // (`::f` / `::E::V` whose first segment names no module: an item of the crate root, as in 2015; in a crate
            //  module (a dependency's), that crate's root, where its items are renamed `dep__E`)
            // (the head of a path that goes on, which lookup's fallback from the type namespace to any takes, is no
            //  value-only item: proptest's `hash_map::IntoIter<A, B>`, its `use crate::std_facade::hash_map;` std's
            //  module beside the `fn hash_map` of a glob, `use crate::collection::*;`)
            let head_lookup = |m: usize| match names.item_at(m, m, n, NS_TYPE) {
                GlobHit::Item(nn, _) => Some(nn),
                GlobHit::None => match names.item_at(m, m, n, NS_ANY) {
                    GlobHit::Item(nn, ns) if ns != NS_VALUE => Some(nn),
                    _ => None,
                },
                _ => None,
            };
            let nn = if leading {
                names.lookup(crate_root(sc), n, w).filter(|_| !(macro_ns[j] && external_std_macro()))
            } else {
                in_block().or_else(|| if is_def { renamed_in(sc, n) } else if prim { names.lookup_type(sc, n) }
                    else if j > k && w == NS_TYPE { head_lookup(sc) } else { names.lookup(sc, n, w) })
            };
            // (a value's place, a call's argument or an operand, names no type-only item: tokio's `load(Acquire)` with
            //  `use std::sync::atomic::Ordering::*;` beside its `struct Acquire<'a> { .. }` is the glob's variant, which
            //  the scope's names do not hold, so the name stays as it is written)
            //  (not a type alias's right side, `type Target = TimerShared;`: a type)
            let alias_rhs = || {
                let mut q = k;
                while q > 0 && !(is_sym(q - 1, b';') || is_sym(q - 1, b'{') || is_sym(q - 1, b'}')) {
                    q -= 1;
                }
                if is_id(q, b"pub") {
                    q += 1;
                    if q < k && is_sym(q, b'(') {
                        while q < k && !is_sym(q, b')') {
                            q += 1;
                        }
                        q += 1;
                    }
                }
                is_id(q, b"type")
            };
            //  (nor a parenthesized type or a fn pointer's parameter, `&mut (TimerShared)` / `fn(Acquire)`: the `(` after
            //  `mut` / `fn` / `dyn` / `impl` opens no call)
            let type_paren = || {
                let (mut q, mut d) = (k, 0i32);
                while q > 0 {
                    q -= 1;
                    if is_sym(q, b')') || is_sym(q, b']') || is_sym(q, b'}') {
                        d += 1;
                    } else if is_sym(q, b'(') || is_sym(q, b'[') || is_sym(q, b'{') {
                        if d == 0 {
                            break;
                        }
                        d -= 1;
                    }
                }
                if q == 0 || !is_sym(q, b'(') { return false; }
                // (`&'pin (BytesMut)`, pin-project's projection fields: a reference's lifetime)
                if toks[q - 1].0 == 0 && toks[q - 1].1 >= 1 && s[toks[q - 1].1 - 1] == b'\'' { return true; }
                match tok(q - 1) {
                    b"mut" | b"fn" | b"dyn" | b"impl" | b"const" | b"unsafe" | b"as" => true,
                    // A loop outside a named function, such as in a const's
                    // closure, has no local binding mask from this pass.
                    b"for" => {
                        let mut depth = 1;
                        let end = (q + 1..toks.len()).find(|&i| {
                            depth += i32::from(is_sym(i, b'(')) - i32::from(is_sym(i, b')'));
                            depth == 0
                        });
                        end.is_none_or(|i| i + 1 == toks.len() || !is_id(i + 1, b"in") && !is_sym(i + 1, b'|'))
                    }
                    _ => false,
                }
            };
            //  (nor a bounded generic parameter's default, `<T: Sized = Token>`: the tokens back to the list's `<` / `,`
            //  are `T: ..`)
            let generic_default = || {
                // (a lone `=`, not a comparison's or a compound assignment's, `order == Acquire`)
                if !is_sym(k - 1, b'=') || (k >= 2 && toks[k - 2].0 == 1 && toks[k - 2].2 == toks[k - 1].1 && b"=!<>+-*/%&|^".contains(&s[toks[k - 2].1])) {
                    return false;
                }
                let (mut q, mut d) = (k - 1, 0i32);
                while q > 0 {
                    q -= 1;
                    if is_sym(q, b'>') || is_sym(q, b')') || is_sym(q, b']') {
                        d += 1;
                    } else if is_sym(q, b'(') || is_sym(q, b'[') || (is_sym(q, b'<') && d > 0) {
                        if d == 0 {
                            return false;
                        }
                        d -= 1;
                    } else if d == 0 && (is_sym(q, b'<') || is_sym(q, b',')) {
                        // (`T:` with one colon, not a path's `u8::`, and a `<` after a name, `<T: Sized = ..>` of a
                        //  struct / fn / impl, not a comparison's `0 < u8::MAX`)
                        let one_colon = !(q + 3 < k && is_sym(q + 3, b':') && toks[q + 3].1 == toks[q + 2].2);
                        let list = !is_sym(q, b'<') || (q >= 1 && toks[q - 1].0 == 0);
                        return q + 2 < k && toks[q + 1].0 == 0 && is_sym(q + 2, b':') && one_colon && list;
                    } else if is_sym(q, b';') || is_sym(q, b'{') || is_sym(q, b'}') {
                        return false;
                    }
                }
                false
            };
            // (nor a match arm's pattern, `Normal | Zero =>`: a value's place or a binding's, bigdecimal's `use
            //  num_traits::Zero;` beside a fn's `use std::num::FpCategory::*;`, whose variant the name is. The tokens to
            //  the arm's `=>` or guard are names, paths, `|` and closing parentheses)
            let arm_pattern = || {
                let mut q = k + 1;
                while q < toks.len() && q < k + 64 {
                    if is_sym(q, b'=') && q + 1 < toks.len() && is_sym(q + 1, b'>') && toks[q].2 == toks[q + 1].1 {
                        return true;
                    }
                    if is_id(q, b"if") {
                        return true;
                    }
                    let bar = is_sym(q, b'|') && !(q + 1 < toks.len() && is_sym(q + 1, b'|') && toks[q].2 == toks[q + 1].1);
                    if !(bar || is_sym(q, b':') || is_sym(q, b')') || toks[q].0 == 0 && !is_id(q, b"as")) {
                        return false;
                    }
                    q += 1;
                }
                false
            };
            let nn = nn.filter(|_| {
                leading || is_def || prim || j != k || w != NS_ANY || k == 0 || k + 1 >= toks.len()
                    || is_sym(k + 1, b':') || is_sym(k + 1, b'<')
                    // (an arm's pattern only for an import: the scope's own type, icu_locale_core's `CalendarAlgorithm::Hijri(
                    //  HijriCalendarAlgorithm) => { if let Some(v2) = HijriCalendarAlgorithm { .. } }` of its enum_keyword!, is
                    //  a binding whose uses in the arm take the renaming as the pattern does)
                    || !(value_place() || call_arg() || arm_pattern() && renamed_in(sc, n).is_none())
                    || !matches!(names.item_at(sc, sc, n, NS_VALUE), GlobHit::None) || in_block().is_some()
                    || alias_rhs() || type_paren() || generic_default()
            });
            // These future types always need a type argument and have no publicly accessible value constructor.
            let nn = nn.filter(|name| {
                !is_standard_future_type(name)
                    || is_sym(k + 1, b':') && is_sym(k + 2, b':')
                    || is_sym(k + 1, b'<') && turbofish_end(&toks, s, k + 1).is_some_and(|end| {
                        toks.get(end + 1).is_none_or(|next| next.0 == 1 || matches!(&s[next.1..next.2], b"where" | b"as"))
                    })
            });
            // A named-field variant supplies a record constructor or pattern. Its alias can
            // independently name a local value, including in a field binding or condition.
            let nn = nn.filter(|name| {
                if record_variant_paths.is_empty() || !record_variant_paths.contains(name) { return true; }
                // A block-local unit variant can have the same written path as a record
                // variant in another scope. Use the namespace of the visible alias.
                let local_ns = block_imports_of(n).filter(|b| b.0 < k && k < b.1 && b.2 == n && b.4 == sc)
                    .max_by_key(|b| b.0).map(|b| b.5);
                if local_ns.or_else(|| import_ns.get(&(sc, n.to_vec())).copied()) == Some(NS_VALUE) { return true; }
                let Some(&end) = close_at.get(&after) else { return false };
                // An or-pattern in an if-let or while-let ends at the assignment.
                !in_cond_head(&toks, s, k) || k > 0 && is_id(k - 1, b"let")
                    || is_sym(end + 1, b'=') && !is_sym(end + 2, b'=')
            });
            // (not a macro's name: `use core::panic as p;` then `p!()` stays as it is written)
            let std_path = |nn: &[u8]| [&b"std::"[..], b"core::", b"alloc::"].iter().any(|p| nn.starts_with(p));
            // (nor a std module's name by itself, not a path's head: a module is named only at one, so the name is a
            //  binding's or a value's, env_logger's `if let Some(fmt) = built.custom_format { fmt }` with `use std::{fmt,
            //  io, mem};` in its module `fmt` beside a renamed item)
            let std_module = |nn: &[u8]| {
                let nn = nn.strip_prefix(b"::").unwrap_or(nn);
                [&b"std::"[..], b"core::", b"alloc::"].iter().find_map(|p| nn.strip_prefix(*p)).is_some_and(|m| {
                    m.first().is_some_and(u8::is_ascii_lowercase) && m.iter().all(|&c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
                })
            };
            let nn = nn.filter(|nn| !(j == k && !is_def && !leading && (k + 1 >= toks.len() || !is_sym(k + 1, b':') && !is_sym(k + 1, b'!')) && std_module(nn)));
            // (a name before a `:` only when it is no field: the walk back to a `where` is for a name that is renamed)
            if let Some(nn) = nn.filter(|nn| !(std_path(nn) && k + 1 < toks.len() && is_sym(k + 1, b'!'))) {
                if !next_colon || is_def || in_where() {
                    // (a struct literal's or pattern's shorthand, `Custom { len, .. } => len` beside a renamed `fn len`:
                    //  the field keeps its name, the binding is renamed as its uses are, `Custom { len: d__len, .. }`)
                    let mut f = k;
                    while f >= 1 && (is_id(f - 1, b"mut") || is_id(f - 1, b"ref")) {
                        f -= 1;
                    }
                    if !is_def && is_shorthand_field(&toks, s, f, k, value_variant_aliases.contains(n)) {
                        let mut t = n.to_vec();
                        t.extend_from_slice(b": ");
                        for q in f..k {
                            t.extend_from_slice(tok(q));
                            t.push(b' ');
                        }
                        t.extend_from_slice(&nn);
                        repl.push((f, k, t));
                    } else {
                        repl.push((k, k, nn));
                    }
                }
            } else if !sync_aliases.is_empty()
                && segs.last().is_some_and(|n| n == b"spin_loop_hint")
                && !macro_ns[j]
                && let Some(full) = resolve_sync(k, &segs, leading, &names, &sync_aliases)
                && full.len() == 4 && full[2] == b"atomic" && full != segs
            {
                repl.push((k, j, full.join(&b"::"[..])));
                k = j + 1;
                continue;
            }
        }
        k += 1;
    }
    for (sc, n, start) in &extern_defs {
        if renamed_map.contains_key(&(*sc, n.as_slice())) {
            let mut t = format!("#[link_name = \"{}\"] ", String::from_utf8_lossy(n)).into_bytes();
            t.extend_from_slice(tok(*start));
            repl.push((*start, *start, t));
        }
    }
    if !renamed_map.is_empty() && memchr::memmem::find(src.as_bytes(), b"no_mangle").is_some() {
        for (n, scope, def) in &defs {
            let head = def - 1;
            if !is_id(head, b"fn") {
                continue;
            }
            if !renamed_map.contains_key(&(*scope, n.as_slice())) {
                continue;
            }
            let mut start = qualifiers_start(&toks, s, head);
            if start > 0 && is_id(start - 1, b"pub") {
                start -= 1;
            } else if start > 0 && is_sym(start - 1, b')')
                && let Some(open) = (0..start - 1).rev().find(|&i| is_sym(i, b'('))
                && open > 0 && is_id(open - 1, b"pub")
            {
                start = open - 1;
            }
            let mut no_mangle = None;
            let mut explicit = false;
            while start > 0 && is_sym(start - 1, b']') {
                let end = start - 1;
                let mut depth = 1;
                let Some(open) = (0..end).rev().find(|&i| {
                    depth += i32::from(is_sym(i, b']')) - i32::from(is_sym(i, b'['));
                    depth == 0
                }) else { break };
                if open == 0 || !is_sym(open - 1, b'#') {
                    break;
                }
                let name = if open + 2 < end && is_id(open + 1, b"unsafe") && is_sym(open + 2, b'(') { open + 3 } else { open + 1 };
                if name < end && is_id(name, b"no_mangle") {
                    no_mangle = Some(name);
                }
                explicit |= name < end && is_id(name, b"export_name");
                start = open - 1;
            }
            if !explicit && let Some(name) = no_mangle {
                // Rename Rust's path without changing the native symbol.
                let original = std::str::from_utf8(n).ok()?;
                repl.push((name, name, format!("export_name = {original:?}").into_bytes()));
            }
        }
    }
    if repl.is_empty() {
        return None;
    }
    repl.sort_by_key(|r| r.0);
    let mut out = Vec::with_capacity(s.len() + repl.len() * 8);
    let mut last = 0;
    let mut edits = Vec::new();
    let track = spans.is_some() || tracks_tokens(s.len());
    // (桁のずれ: 今の行と、その行の行頭の out の位置、ずれの合計)
    let (mut line, mut line_start, mut cum, mut scanned) = (1u32, 0usize, 0i32, 0usize);
    // (行頭からの文字数: 前に数えた所から数え足す)
    let (mut cl, mut cp, mut cc) = (usize::MAX, 0usize, 0u32);
    for (a, b, t) in &repl {
        let (st, en) = (source_start(*a), toks[*b].2);
        if st < last {
            continue;
        }
        out.extend_from_slice(&s[last..st]);
        out.extend_from_slice(t);
        last = en;
        if track {
            edits.push((st, en, t.len()));
        }
        advance_lines(&out, &mut scanned, &mut line, &mut line_start, &mut cum);
        let d = t.len() as i32 - (en - st) as i32;
        if d != 0 {
            cum += d;
            if cl != line_start {
                cl = line_start;
                cp = line_start;
                cc = 0;
            }
            cc += out[cp..].iter().filter(|&&x| (x & 0xC0) != 0x80).count() as u32;
            cp = out.len();
            let col = cc;
            fix.push((line, col, cum));
        }
    }
    out.extend_from_slice(&s[last..]);
    note_rewrite(s, &out, &edits);
    if let Some(spans) = spans {
        spans.rewrite(edits);
    }
    String::from_utf8(out).ok()
}

pub fn flatten_modules(src: &str) -> Option<String> {
    flatten_modules_in(src, &[])
}

pub fn flatten_modules_in(src: &str, crates: &[String]) -> Option<String> {
    flatten_modules_fix(src, crates, &mut vec![])
}

/// fix: rename_module_collisions_fix と同じ (平らにするのは位置を変えない)
pub fn flatten_modules_fix(src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>) -> Option<String> {
    flatten_modules_fix_with_spans(src, crates, fix, None)
}

pub(crate) fn flatten_modules_fix_with_spans(
    src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, mut spans: Option<&mut MacroSpans>,
) -> Option<String> {
    let pre = flatten_modules_paths_with_spans(src, crates, fix, spans.as_deref_mut());
    flatten_modules_core_with_spans(pre.as_deref().unwrap_or(src), crates, fix, spans).or(pre)
}

/// The first passes of flatten_modules_fix_with_spans: the paths through a crate's std aliases and through module
/// aliases written in full (None: none). The others (flatten_modules_core_with_spans) are on its result
pub(crate) fn flatten_modules_paths_with_spans(
    src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, mut spans: Option<&mut MacroSpans>,
) -> Option<String> {
    // Both rewrites require a use declaration. Share its presence check before reading
    // any paths, since most source chunks contain only function bodies.
    if memchr::memmem::find(src.as_bytes(), b"use").is_none() {
        return None;
    }
    let std_alias = qualify_crate_std_aliases_with_spans(src, crates, fix, spans.as_deref_mut());
    let src = std_alias.as_deref().unwrap_or(src);
    expand_module_aliases_with_spans(src, crates, spans).or(std_alias)
}

/// The later passes of flatten_modules_fix_with_spans: the modules' names renamed where they collide, and the
/// modules flattened
pub(crate) fn flatten_modules_core_with_spans(
    src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, spans: Option<&mut MacroSpans>,
) -> Option<String> {
    flatten_modules_fix_in(src, crates, fix, spans)
}

/// A module imported by a `use` (`use crate::arch::generic::memchr as generic;`, `use crate::arch::{generic::packedpair}`):
/// in its module (not the modules inside it), a path through the name (`generic::Iter`) is written through the
/// module's path instead (`crate::arch::generic::memchr::Iter`), which the flattening of modules renames. None if
/// there is none.
pub fn expand_module_aliases(src: &str) -> Option<String> {
    expand_module_aliases_with_spans(src, &[], None)
}

fn expand_module_aliases_with_spans(src: &str, crates: &[String], spans: Option<&mut MacroSpans>) -> Option<String> {
    if memchr::memmem::find(src.as_bytes(), b"mod").is_none() || memchr::memmem::find(src.as_bytes(), b"use").is_none() {
        return None;
    }
    let s = src.as_bytes();
    let toks = tokenize_shared(s);
    let tk = |k: usize| -> &[u8] { &s[toks[k].1..toks[k].2] };
    let is_sym = |k: usize, c: u8| k < toks.len() && toks[k].0 == 1 && toks[k].2 == toks[k].1 + 1 && s[toks[k].1] == c;
    let is_id = |k: usize| k < toks.len() && toks[k].0 == 0;
    // (modules: the names, and the token ranges of their bodies)
    let mut ranges: Vec<(usize, usize)> = vec![];
    // (each module's name and the `{` of the block it is declared in, None at the top)
    let mut declared_in: Vec<(&[u8], Option<usize>)> = vec![];
    // (every `{ .. }`: a `use` in a function body is that block's)
    let mut blocks: Vec<(usize, usize)> = vec![];
    let mut stack: Vec<(usize, i32)> = vec![];
    let mut open: Vec<usize> = vec![];
    // A module in another dependency cannot shadow a standard module
    // in this one. Track the outer crate wrappers as disjoint intervals.
    let mut wrapper = None;
    let mut wrappers = Vec::new();
    let mut local_modules = LSet::default();
    let mut depth = 0i32;
    for k in 0..toks.len() {
        if is_id(k) && tk(k) == b"mod" && is_id(k + 1) && is_sym(k + 2, b'{') {
            if depth == 0 && crates.iter().any(|c| c.as_bytes() == tk(k + 1)) {
                wrapper = Some(k + 2);
            } else if !crates.is_empty() {
                local_modules.insert((wrapper, tk(k + 1)));
            }
            declared_in.push((tk(k + 1), open.last().copied()));
            stack.push((k + 2, depth + 1));
        } else if is_sym(k, b'{') {
            depth += 1;
            open.push(k);
        } else if is_sym(k, b'}') {
            if let Some(o) = open.pop() {
                blocks.push((o, k));
            }
            if stack.last().is_some_and(|&(_, d)| d == depth) {
                let (o, _) = stack.pop().unwrap();
                ranges.push((o, k));
                if wrapper == Some(o) {
                    wrappers.push((o, k));
                    wrapper = None;
                }
            }
            depth -= 1;
        }
    }
    if declared_in.is_empty() {
        return None;
    }
    // (the names declared, and with the block each is declared in: asked for each name a `use` imports)
    let declared_names: LSet<&[u8]> = declared_in.iter().map(|&(n, _)| n).collect();
    let declared_at: LSet<(&[u8], Option<usize>)> = declared_in.iter().copied().collect();
    // (the innermost block around token k: a module's body, or a function's for a `use` in it. The `{`s still open
    // before k, read forward as k grows (the `use`s are asked in order): the innermost of them that a `}` closes.
    // Looking through every block for each `use` was quadratic in a program of many modules)
    let close_of: LMap<usize, usize> = blocks.iter().copied().collect();
    let mut open_at: Vec<usize> = vec![];
    let mut read = 0usize;
    let mut scope = |k: usize| -> Option<(usize, usize)> {
        while read < k {
            if is_sym(read, b'{') {
                open_at.push(read);
            } else if is_sym(read, b'}') {
                open_at.pop();
            }
            read += 1;
        }
        open_at.iter().rev().find_map(|&o| close_of.get(&o).map(|&c| (o, c)))
    };
    let mut reps: Vec<(usize, Vec<u8>, usize)> = vec![]; // (token, its new text, the size of the use's scope)
    let is_import = |k: usize| {
        is_id(k) && tk(k) == b"use" && !is_sym(k + 1, b'<')
            && !(k >= 1 && (is_sym(k - 1, b'.') || is_sym(k - 1, b':')))
    };
    let mut uses = vec![];
    let mut k = 0;
    while k < toks.len() {
        // (`use a::b::m as x;`, in a tree too: `use crate::{arch::m as x, y};`)
        if !is_import(k) {
            k += 1;
            continue;
        }
        let e = (k + 1..toks.len()).find(|&j| is_sym(j, b';')).unwrap_or(toks.len());
        let mut binds = vec![];
        if e < toks.len() {
            use_walk(&toks, s, k + 1, e, vec![], &mut binds);
        }
        uses.push((k, e, scope(k), binds));
        k = e + 1;
    }
    // (the tokens in the braces after a `use` tree's prefix, `use crate::{hir::x, m::Y};`: a path there goes on from
    //  the prefix, so its `m` is the prefix's child, not the module imported as `m` (regex-syntax's hir has
    //  `use crate::unicode;` and `pub use crate::{.., unicode::CaseFoldError};`, #254). Found once a name is imported)
    let mut in_tree: Vec<bool> = vec![];
    let use_trees = || {
        let mut v = vec![false; toks.len()];
        for &(k, e, _, _) in &uses {
            // (the open groups, each whether it goes on from a prefix: `a::{..}` does, and a group in it; a group
            //  right after `use`, `use {a::q as b};`, names from the scope as the `use` itself does)
            let mut groups: Vec<bool> = vec![];
            for j in k + 1..e {
                if is_sym(j, b'{') {
                    let prefixed = groups.last().copied().unwrap_or(false) || is_sym(j - 1, b':');
                    groups.push(prefixed);
                } else if is_sym(j, b'}') {
                    groups.pop();
                } else if groups.last().copied().unwrap_or(false) {
                    v[j] = true;
                }
            }
        }
        v
    };
    // (the tokens of the `use` items, from `use` to the `;`: asked once a std module is imported under a name)
    let mut in_use: Vec<bool> = vec![];
    let use_stmts = || {
        let mut v = vec![false; toks.len()];
        for &(k, e, _, _) in &uses {
            v[k..e].fill(true);
        }
        v
    };
    let mut bindings = None;
    let mut name_paths: Option<LMap<&[u8], Vec<usize>>> = None;
    for &(k, e, sc, ref binds) in &uses {
        let (lo, hi) = sc.map_or((0, toks.len()), |(o, c)| (o + 1, c));
        // (the modules inside it do not see the name)
        let inner: Vec<(usize, usize)> = ranges.iter().copied().filter(|&(o, c)| lo <= o && c < hi && Some((o, c)) != sc).collect();
        let root = wrappers.get(wrappers.partition_point(|&(_, close)| close < k))
            .filter(|&&(open, _)| open < k).map(|&(open, _)| open);
        let local = |name: &[u8]| if crates.is_empty() {
            declared_names.contains(name)
        } else {
            local_modules.contains(&(root, name))
        };
        for (path, alias) in binds {
            let Some(last) = path.last() else { continue };
            if path.len() < 2 || matches!(alias.as_slice(), b"*" | b"_") {
                continue;
            }
            // The standard macro can share its name with the external `thread_local` crate.
            // Its import has no effect on paths in the type namespace.
            if matches!(path.as_slice(), [root, name] if root == b"std" && name == b"thread_local")
                && !local(b"std")
            {
                continue;
            }
            // Leave repeated crate names to module resolution. The last name in `pub use quote::quote`
            // can be a macro, even when an unrelated module also has that name.
            // (and a name given to a module of std's that the program has none of, `use std::io as imp;`: only where the
            //  scope's own `use`s go on from it, a facade's `pub use self::imp::{Error, Write};` (serde_json's `io`),
            //  which the modules' resolution then follows to std's paths; elsewhere the name is resolved as before)
            let declared = match path[0].as_slice() {
                b"std" | b"core" | b"alloc" | b"super" | b"self" | b"crate" => local(last),
                _ => declared_names.contains(last.as_slice()),
            };
            let facade = !declared && alias != last && matches!(path[0].as_slice(), b"std" | b"core" | b"alloc");
            if path.first() == Some(last) || !(declared || facade) {
                continue;
            }
            // (an import of a name the scope declares a module of is not that module, as a `use` of a module there would
            //  be E0255, but the other namespace's item: from outside the program, bumpalo's fn in `use
            //  core_alloc::alloc::{alloc, dealloc};` beside its own `mod alloc`; from the program, chrono's fn in `pub
            //  use parse::{parse, ..};` beside `mod parse;`, whose `parse` in `use parse::parse_rfc3339;` stays the
            //  module. Where the scope declares none, it is the module imported: `use std::error;` in the program's `mod
            //  error` makes `error::Error` there std's)
            if declared_at.contains(&(alias.as_slice(), sc.map(|s| s.0))) {
                continue;
            }
            // (from `::` as the `use` is: `use ::common::inner as i;`, `::common::inner::hi()`)
            let mut text = path.join(&b"::"[..]);
            if is_sym(k + 1, b':') && is_sym(k + 2, b':') {
                text = [&b"::"[..], &text].concat();
            }
            if in_tree.is_empty() {
                in_tree = use_trees();
            }
            let shadows = bindings.get_or_insert_with(|| {
                let mut by_name: LMap<&[u8], Vec<(usize, usize)>> = LMap::default();
                for &(_, _, scope, ref imports) in &uses {
                    if let Some(scope) = scope {
                        for (_, name) in imports {
                            if !matches!(name.as_slice(), b"*" | b"_") {
                                by_name.entry(name.as_slice()).or_default().push(scope);
                            }
                        }
                    }
                }
                for &(name, scope) in &declared_in {
                    if let Some((open, close)) = scope.and_then(|open| close_of.get(&open).map(|&close| (open, close))) {
                        by_name.entry(name).or_default().push((open, close));
                    }
                }
                by_name
            }).get(alias.as_slice());
            // (the `use` is a module's own, not a function body's: `self::imp::..` in that module names it)
            let in_module = sc.is_none_or(|x| ranges.contains(&x));
            // (only the tokens that are the name followed by `::`, in order: looking at every token of the scope for
            // each name imported was most of the preparation of a program with many dependencies' modules)
            let at = name_paths.get_or_insert_with(|| {
                let mut by_name: LMap<&[u8], Vec<usize>> = LMap::default();
                for t in 0..toks.len() {
                    if is_id(t) && is_sym(t + 1, b':') && is_sym(t + 2, b':') {
                        by_name.entry(tk(t)).or_default().push(t);
                    }
                }
                by_name
            }).get(alias.as_slice()).map_or(&[][..], |v| v.as_slice());
            // (a primitive's name beside a module of it: `use crate::char;` and `char::MAX`, which the module does not
            //  define, is the primitive's constant (proptest's string.rs), as rustc falls back to it)
            let of_primitive = |n: &[u8]| !facade && is_primitive_name(alias) && !matches!(path[0].as_slice(), b"std" | b"core" | b"alloc")
                && !ranges.iter().filter(|r| r.0 >= 1 && tk(r.0 - 1) == last.as_slice()).any(|&(o, c)| (o + 1..c).any(|q| {
                    is_id(q) && (tk(q) == n && !is_sym(q - 1, b':') && !is_sym(q - 1, b'.')
                        || is_import(q) && uses.iter().find(|u| u.0 == q).is_some_and(|(_, _, _, binds)| binds.iter().any(|(_, name)| {
                            name == n || name == b"*" && (is_sym(q - 1, b')') || is_id(q - 1) && tk(q - 1) == b"pub")
                        })))
                }));
            let first = at.partition_point(|&t| t < lo);
            for &t in &at[first..] {
                if t >= hi {
                    break;
                }
                if (k..=e).contains(&t) || inner.iter().any(|&(o, c)| o <= t && t <= c) || in_tree[t] {
                    continue;
                }
                if !(is_id(t) && tk(t) == alias.as_slice() && is_sym(t + 1, b':') && is_sym(t + 2, b':')) || (t >= 1 && is_sym(t - 1, b'.')) {
                    continue;
                }
                // (a later segment of another path is not the name; `self::imp::..` is, written from the module)
                let after_path = t >= 2 && is_sym(t - 1, b':') && is_sym(t - 2, b':');
                let self_form = after_path && in_module && t >= 3 && is_id(t - 3) && tk(t - 3) == b"self" && !(t >= 5 && is_sym(t - 4, b':') && is_sym(t - 5, b':'));
                if after_path && !self_form {
                    continue;
                }
                if !self_form && shadows.is_some_and(|inner| inner.iter().any(|&(o, c)| lo <= o && c < hi && o < t && t < c)) {
                    continue;
                }
                if facade {
                    if in_use.is_empty() {
                        in_use = use_stmts();
                    }
                    if !in_use[t] {
                        continue;
                    }
                }
                if t + 3 < toks.len() && of_primitive(tk(t + 3)) {
                    continue;
                }
                // Atomic hint paths need type-namespace resolution. The
                // last segment of the import alone cannot identify a module.
                if t + 3 < toks.len() && tk(t + 3) == b"spin_loop_hint" { continue; }
                if self_form {
                    // (`self::imp` as a whole: the path in place of `self`, and nothing for the rest)
                    reps.push((t - 3, text.clone(), hi - lo));
                    reps.extend((t - 2..=t).map(|x| (x, vec![], hi - lo)));
                } else {
                    reps.push((t, text.clone(), hi - lo));
                }
            }
        }
    }
    if reps.is_empty() {
        return None;
    }
    // (the innermost `use` of a name wins: `use crate::b::m;` in a function over the module's `use crate::a::m;`)
    reps.sort_by_key(|r| (r.0, r.2));
    reps.dedup_by_key(|r| r.0);
    let edits: Vec<(usize, usize, usize)> = reps.iter().map(|(token, text, _)| (toks[*token].1, toks[*token].2, text.len())).collect();
    if let Some(spans) = spans {
        spans.rewrite(edits.iter().copied());
    }
    let mut out = Vec::with_capacity(s.len() + reps.len() * 16);
    let mut at = 0;
    for (t, p, _) in reps {
        out.extend_from_slice(&s[at..toks[t].1]);
        out.extend_from_slice(&p);
        at = toks[t].2;
    }
    out.extend_from_slice(&s[at..]);
    note_rewrite(s, &out, &edits);
    String::from_utf8(out).ok()
}

fn flatten_modules_fix_in(
    src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, spans: Option<&mut MacroSpans>,
) -> Option<String> {
    let renamed = rename_module_collisions_pass(src, crates, fix, true, spans);
    let src: &str = renamed.as_deref().unwrap_or(src);
    // (no module: what the renaming did, a `use std::cell::Cell as C;`)
    if memchr::memmem::find(src.as_bytes(), b"mod").is_none() {
        return renamed;
    }
    let r = flatten_modules_inner(src);
    r.or(renamed)
}

fn flatten_modules_inner(src: &str) -> Option<String> {
    if memchr::memmem::find(src.as_bytes(), b"mod").is_none() {
        return None;
    }
    let s = src.as_bytes();
    let toks = tokenize_shared(s);
    let tok = |k: usize| -> &[u8] { &s[toks[k].1..toks[k].2] };
    // 対応する閉じ括弧のトークン位置
    let matching = |k: usize| -> Option<usize> {
        let (open, close) = match tok(k) {
            b"{" => (b"{", b"}"),
            b"[" => (b"[", b"]"),
            b"(" => (b"(", b")"),
            _ => return None,
        };
        let mut d = 0;
        for j in k..toks.len() {
            if toks[j].0 == 1 {
                if tok(j) == open {
                    d += 1;
                } else if tok(j) == close {
                    d -= 1;
                    if d == 0 {
                        return Some(j);
                    }
                }
            }
        }
        None
    };
    let mut out = s.to_vec();
    let blank = |out: &mut Vec<u8>, a: usize, b: usize| {
        for x in &mut out[a..b] {
            if *x != b'\n' {
                *x = b' ';
            }
        }
    };
    let mut changed = false;
    let mut blanked = vec![];
    let mut k = 0;
    while k + 2 < toks.len() {
        if !(toks[k].0 == 0 && tok(k) == b"mod" && toks[k + 1].0 == 0 && tok(k + 2) == b"{") {
            k += 1;
            continue;
        }
        let Some(close) = matching(k + 2) else { return None };
        // 前の `pub` / `pub(crate)` と属性 `#[..]` も含める
        let mut st = k;
        let mut is_test = false;
        loop {
            if st >= 1 && toks[st - 1].0 == 0 && tok(st - 1) == b"pub" {
                st -= 1;
                continue;
            }
            if st >= 1 && tok(st - 1) == b")" {
                // `pub(crate)`
                let mut j = st - 1;
                while j > 0 && tok(j) != b"(" {
                    j -= 1;
                }
                if j >= 1 && tok(j - 1) == b"pub" {
                    st = j - 1;
                    continue;
                }
            }
            if st >= 1 && tok(st - 1) == b"]" {
                let mut j = st - 1;
                let mut d = 0;
                loop {
                    if tok(j) == b"]" {
                        d += 1;
                    } else if tok(j) == b"[" {
                        d -= 1;
                        if d == 0 {
                            break;
                        }
                    }
                    if j == 0 {
                        break;
                    }
                    j -= 1;
                }
                if j >= 1 && tok(j - 1) == b"#" {
                    let attr = &s[toks[j].1..toks[st - 1].2];
                    let a = String::from_utf8_lossy(attr);
                    if a.contains("cfg") && a.contains("test") {
                        is_test = true;
                    }
                    st = j - 1;
                    continue;
                }
            }
            break;
        }
        changed = true;
        if is_test {
            blank(&mut out, toks[st].1, toks[close].2);
            blanked.push((toks[st].1, toks[close].2));
            k = close + 1;
        } else {
            blank(&mut out, toks[st].1, toks[k + 2].2);
            blank(&mut out, toks[close].1, toks[close].2);
            blanked.push((toks[st].1, toks[k + 2].2));
            blanked.push((toks[close].1, toks[close].2));
            k += 3;
        }
    }
    if changed {
        note_blanking(s, &out, blanked);
    }
    changed.then(|| String::from_utf8(out).unwrap_or_default())
}

/// The macros of std and core (and the compiler's builtin ones) a program may call without defining them: a call of any
/// other name left after expansion is of a macro that does not exist
pub fn is_std_macro(n: &str) -> bool {
    matches!(
        n,
        "println" | "print" | "eprintln" | "eprint" | "format" | "format_args" | "write" | "writeln" | "panic" | "assert" | "assert_eq"
            | "assert_ne" | "debug_assert" | "debug_assert_eq" | "debug_assert_ne" | "unreachable" | "unimplemented" | "todo" | "vec"
            | "concat" | "stringify" | "env" | "option_env" | "include" | "include_str" | "include_bytes" | "file" | "line" | "column"
            | "module_path" | "cfg" | "matches" | "dbg" | "compile_error" | "thread_local" | "const_format_args" | "concat_idents"
            | "trace_macros" | "log_syntax" | "format_args_nl" | "assert_matches" | "debug_assert_matches" | "try" | "ready"
            | "pin" | "addr_of" | "addr_of_mut" | "offset_of" | "cfg_select" | "cfg_match" | "global_asm" | "asm" | "naked_asm"
            | "is_x86_feature_detected" | "select_unpredictable" | "join"
    )
}

/// Whether position p is inside the arguments of a macro invocation (`m! { .. }`, `macro_rules! m { .. }`): the group
/// that holds p opens right after a `!`, or after `! name`. Doc comments there are tokens the macro reads (roughly:
/// brackets in strings and comments before p are counted too)
fn in_macro_args(s: &[u8], p: usize) -> bool {
    let mut depth = 0i32;
    let mut k = p;
    while k > 0 {
        k -= 1;
        match s[k] {
            b')' | b']' | b'}' => depth += 1,
            b'(' | b'[' | b'{' => {
                if depth == 0 {
                    // (the token before the opener)
                    let mut j = k;
                    while j > 0 && s[j - 1].is_ascii_whitespace() {
                        j -= 1;
                    }
                    if j > 0 && s[j - 1] == b'!' {
                        return true;
                    }
                    // (`macro_rules! name {`)
                    let mut i = j;
                    while i > 0 && (s[i - 1].is_ascii_alphanumeric() || s[i - 1] == b'_') {
                        i -= 1;
                    }
                    let mut h = i;
                    while h > 0 && s[h - 1].is_ascii_whitespace() {
                        h -= 1;
                    }
                    return i < j && h > 0 && s[h - 1] == b'!';
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    false
}

/// The Rust lexer permits at most 255 hashes on either end of a raw string.
pub fn raw_string_delimiter_error(src: &str, edition: u16) -> Option<String> {
    const MAX_HASHES: usize = 255;
    // Every run of 256 hashes covers a complete 128-byte chunk. Tokenize only files
    // that can contain such a run.
    const HASH_CHUNK: [u8; 128] = [b'#'; 128];
    if !src.as_bytes().chunks_exact(HASH_CHUNK.len()).any(|chunk| chunk == HASH_CHUNK) {
        return None;
    }
    for (kind, start, end) in tokenize(src.as_bytes()) {
        if kind != 2 {
            continue;
        }
        let literal = &src.as_bytes()[start..end];
        let after_prefix = match literal {
            [b'r', rest @ ..] | [b'b', b'r', rest @ ..] => rest,
            [b'c', b'r', rest @ ..] if edition >= 2021 => rest,
            _ => continue,
        };
        let hashes = after_prefix.iter().take_while(|&&c| c == b'#').count();
        if hashes <= MAX_HASHES || after_prefix.get(hashes) != Some(&b'"') {
            continue;
        }
        // An unterminated raw string has its own lexer diagnostic.
        let Some(body) = after_prefix.get(hashes + 1..) else { continue };
        if body.len() <= hashes || body[body.len() - hashes - 1] != b'"' || !body[body.len() - hashes..].iter().all(|&c| c == b'#') {
            continue;
        }
        let before = &src[..start];
        let line = before.matches('\n').count() + 1;
        let column = before.rsplit('\n').next().unwrap_or_default().chars().count() + 1;
        return Some(format!("{line}:{column}: too many `#` symbols: raw strings may be delimited by up to {MAX_HASHES} `#` symbols, but found {hashes}"));
    }
    None
}

/// An outer doc comment the source ends in, with only whitespace and plain comments after it: rustc's "expected item
/// after doc comment", at the last doc comment (`///`, not `////`; or a `/** .. */`). Read from the source as written,
/// after its last token: the expansion takes `macro_rules!` definitions out of the text, which leaves their doc comments last
pub fn doc_at_end(src: &str) -> Option<String> {
    // (only a source whose last line holds a comment: the rest end in a token)
    let t = src.trim_end();
    let last = &t[t.rfind('\n').map_or(0, |k| k + 1)..];
    if !last.contains("//") && !t.ends_with("*/") {
        return None;
    }
    // (after the last token there are only whitespace and comments: read them as comments, whole, so a `/**` inside
    // a line comment or a block comment is not an opener; a plain comment after the doc is whitespace)
    let s = src.as_bytes();
    let n = s.len();
    let mut i = tokenize(s).last().map_or(0, |t| t.2);
    let mut doc = None;
    while i < n {
        if s[i].is_ascii_whitespace() {
            i += 1;
        } else if s[i..].starts_with(b"//") {
            let e = s[i..].iter().position(|&c| c == b'\n').map_or(n, |k| i + k);
            if s[i..].starts_with(b"///") && !s[i..].starts_with(b"////") {
                doc = Some(i);
            }
            i = e;
        } else if s[i..].starts_with(b"/*") {
            let (b, mut d) = (i, 0u32);
            while i < n {
                if s[i..].starts_with(b"/*") {
                    d += 1;
                    i += 2;
                } else if s[i..].starts_with(b"*/") {
                    d -= 1;
                    i += 2;
                    if d == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            let c = &s[b..i];
            if c.starts_with(b"/**") && !c.starts_with(b"/***") && c != b"/**/" {
                doc = Some(b);
            }
        } else {
            return None;
        }
    }
    doc.map(|at| {
        let l = 1 + src[..at].matches('\n').count();
        let c = at - src[..at].rfind('\n').map_or(0, |k| k + 1) + 1;
        format!("{l}:{c}: expected item after doc comment")
    })
}

/// Reject bare carriage returns and outer doc comments without an item.
#[cold]
fn validate_doc_comments(s: &[u8], docs: Vec<(usize, usize)>) -> Result<(), String> {
    let n = s.len();
    // (E0585: an outer doc comment right before `}` / `;` / `,` documents nothing. One forward pass: a doc that starts
    // before the previous lookahead's stop ends at the same token)
    let mut stop = 0usize;
    for (d0, d1) in docs {
        if let Some(at) = (d0 + 3..d1).find(|&at| s[at] == b'\r' && s.get(at + 1) != Some(&b'\n')) {
            let line = s[..at].iter().filter(|&&c| c == b'\n').count() + 1;
            let col = at - s[..at].iter().rposition(|&c| c == b'\n').map_or(0, |k| k + 1) + 1;
            let kind = if s[d0 + 1] == b'*' { "block doc-comment" } else { "doc-comment" };
            return Err(format!("{line}:{col}: bare CR not allowed in {kind}"));
        }
        if s[d0 + 2] == b'!' || d0 < stop {
            continue;
        }
        let mut j = d1;
        loop {
            if j < n && s[j].is_ascii_whitespace() {
                j += 1;
            } else if j + 1 < n && s[j] == b'/' && s[j + 1] == b'/' {
                while j < n && s[j] != b'\n' {
                    j += 1;
                }
            } else if j + 1 < n && s[j] == b'/' && s[j + 1] == b'*' {
                // (a block comment, nested ones in it)
                let mut d = 0;
                while j < n {
                    if j + 1 < n && s[j] == b'/' && s[j + 1] == b'*' {
                        d += 1;
                        j += 2;
                    } else if j + 1 < n && s[j] == b'*' && s[j + 1] == b'/' {
                        d -= 1;
                        j += 2;
                        if d == 0 {
                            break;
                        }
                    } else {
                        j += 1;
                    }
                }
            } else {
                break;
            }
        }
        stop = j;
        if j < n && matches!(s[j], b'}' | b';' | b',') && !in_macro_args(s, d0) {
            let line = s[..d0].iter().filter(|&&c| c == b'\n').count() + 1;
            let col = d0 - s[..d0].iter().rposition(|&c| c == b'\n').map_or(0, |k| k + 1) + 1;
            return Err(format!("{line}:{col}: found a documentation comment that doesn't document anything (E0585)"));
        }
    }
    Ok(())
}

/// Whether n is a primitive type's name (`u8`, `char`, `str`, ..)
pub(crate) fn is_primitive_name(n: &[u8]) -> bool {
    matches!(
        n,
        b"bool" | b"char" | b"str" | b"u8" | b"u16" | b"u32" | b"u64" | b"u128" | b"usize" | b"i8" | b"i16" | b"i32" | b"i64" | b"i128" | b"isize" | b"f16" | b"f32" | b"f64" | b"f128"
    )
}

/// Whether the name token that starts at byte `at` of s is a number's suffix, `0u8` / `1_000u32` / `0x800u32` / `1.5f32`:
/// tokenize reads the digits apart and the rest as a name, and no name starts right after a digit
fn number_suffix(s: &[u8], at: usize) -> bool {
    at >= 1 && s[at - 1].is_ascii_digit()
}

/// Namespaces a name is in (rename_module_collisions): types (struct, enum, trait, type, union) and values (fn, const,
/// static; a struct's constructor). A type's place looks only at types, so `*mut stat` beside `fn stat` is the struct
const NS_TYPE: u8 = 1;
const NS_VALUE: u8 = 2;
const NS_ANY: u8 = 3;
/// Macros, which no item of a module is: only what a `use` imports from std under another name (`pub use std::println
/// as say;`) is one, and a macro's name (`m::say!(..)`) looks only at those
const NS_MACRO: u8 = 4;

/// What a name is through a module's globs: an item renamed (its new name, its namespaces), an item that keeps its name
/// (the module that defines it), nothing, or more than one (ambiguous, E0659: left as written, rustc reports it)
#[derive(Clone, PartialEq)]
enum GlobHit {
    None,
    Item(Vec<u8>, u8),
    Own(usize),
    Ambiguous,
}

/// A module a path segment names through globs: none, one, or more than one
#[derive(Clone, Copy, PartialEq)]
enum ModHit {
    None,
    One(usize),
    Ambiguous,
}

/// One more candidate: whether the candidates stay one item (equal ones are one)
fn add_hit(found: &mut GlobHit, r: GlobHit) -> bool {
    match (&*found, r) {
        (_, GlobHit::None) => true,
        (_, GlobHit::Ambiguous) => false,
        (GlobHit::None, r) => {
            *found = r;
            true
        }
        (f, r) => *f == r,
    }
}

/// The key of an import of the name's item of namespace ns only (`sigaction#t`): no identifier has a `#`
fn ns_key(n: &[u8], ns: u8) -> Vec<u8> {
    let mut k = n.to_vec();
    k.extend_from_slice(if ns == NS_TYPE { b"#t" } else { b"#v" });
    k
}

/// The item of the other namespace than ns that module m's name n is, when it is another than nn (one namespace's
/// item found first): libc's `fn sigaction` and the `struct sigaction` a glob of the same module brings
fn other_ns_item(names: &Names, m: usize, n: &[u8], ns: u8, nn: &[u8]) -> Option<(Vec<u8>, u8)> {
    if ns != NS_TYPE && ns != NS_VALUE {
        return None;
    }
    let other = NS_ANY ^ ns;
    // (only through a glob of m's, or m's own import of the other namespace's item under `name#t` / `name#v`: a
    // re-export by name, `pub use crate::api::Entry;`, of a fn and a glob's struct. m's own items and its other
    // imports of the name are one namespace's)
    if !names.adj.contains_key(&m) && !(names.ns_imports && names.imports.contains_key(&(m, ns_key(n, other)))) {
        return None;
    }
    match names.item_at(m, m, n, other) {
        GlobHit::Item(n2, ns2) if n2 != nn && ns2 & other != 0 => Some((n2, other)),
        _ => None,
    }
}

/// The modules' paths (rename_module_collisions_pass's mods, and its mod_of_path: each path's first module) as a tree,
/// a node for each path and each prefix of one: a module's path joined with segments (`super::a`, `crate::a::b`, an
/// alias's `m::b`) is found from the module's node, without being built
struct ModTrie<'a> {
    /// (parent node, segment) → node
    children: LMap<(u32, &'a [u8]), u32>,
    parents: Vec<u32>,
    /// the module of each node's path (the first one of it, as mod_of_path's)
    module: Vec<Option<usize>>,
    /// each module's node
    of_mod: Vec<u32>,
}

impl<'a> ModTrie<'a> {
    /// The empty path's node (the root of the source, usize::MAX as a module)
    const ROOT: u32 = 0;

    fn new(mods: &'a [(Vec<Vec<u8>>, usize, usize)]) -> Self {
        let mut t = ModTrie { children: LMap::default(), parents: vec![0], module: vec![None], of_mod: Vec::with_capacity(mods.len()) };
        for (i, m) in mods.iter().enumerate() {
            let mut n = Self::ROOT;
            for seg in &m.0 {
                n = match t.children.get(&(n, seg.as_slice())) {
                    Some(&c) => c,
                    None => {
                        let c = t.parents.len() as u32;
                        t.children.insert((n, seg.as_slice()), c);
                        t.parents.push(n);
                        t.module.push(None);
                        c
                    }
                };
            }
            if t.module[n as usize].is_none() {
                t.module[n as usize] = Some(i);
            }
            t.of_mod.push(n);
        }
        t
    }

    /// Module m's node (the root's for usize::MAX)
    fn node(&self, m: usize) -> u32 {
        if m == usize::MAX { Self::ROOT } else { self.of_mod[m] }
    }

    fn parent(&self, n: u32) -> u32 {
        self.parents[n as usize]
    }

    fn child(&self, n: u32, seg: &[u8]) -> Option<u32> {
        self.children.get(&(n, seg)).copied()
    }

    /// The node of n's path with segs after it, if any path starts so
    fn walk(&self, mut n: u32, segs: &[Vec<u8>]) -> Option<u32> {
        for seg in segs {
            n = self.child(n, seg)?;
        }
        Some(n)
    }

    /// The module of n's path with segs after it (mod_of_path's for the joined path)
    fn get(&self, n: u32, segs: &[Vec<u8>]) -> Option<usize> {
        self.walk(n, segs).and_then(|n| self.module[n as usize])
    }
}

/// Name resolution through glob re-exports, globs of globs too, as the module `viewer` sees them: a glob brings the
/// names visible from where it is written (`pub` ones, and all of an ancestor's: `use super::*;`), so a private
/// `mod linux` in libc's unix/linux_like does not collide with new's `pub(crate) mod linux`. Each (viewer, module,
/// name, namespaces) and (viewer, module, segment) is worked out once (a graph whose routes meet is not walked once
/// per route); one in progress is nothing, which stops a cycle (`pub use super::dsl::*;` back and forth)
struct Names<'a> {
    allow_ambiguous: bool,
    mods: &'a [(Vec<Vec<u8>>, usize, usize)],
    /// whether each module is declared `pub` (in any form)
    mod_pub: &'a [bool],
    /// the modules' paths (as mod_of_path's)
    trie: &'a ModTrie<'a>,
    mod_alias: &'a LMap<(usize, Vec<u8>), usize>,
    block_alias: &'a [(usize, usize, Vec<u8>, usize, usize)],
    #[allow(dead_code)]
    globs: &'a [(usize, usize)],
    /// the globs by the module they are written in
    adj: LMap<usize, Vec<(usize, usize)>>,
    /// how many lookups met one in progress (a cycle): a result found then is not kept, it may lack what the
    /// unfinished lookup gives
    cycles: std::cell::Cell<usize>,
    /// the globs, aliases, items and imports written `pub`
    vis: &'a Vis,
    renamed: &'a LMap<(usize, &'a [u8]), Vec<u8>>,
    def_ns: &'a LMap<(usize, Vec<u8>), u8>,
    /// the names imported by `use` (not globs): (scope, name) -> (new name, namespaces)
    imports: &'a LMap<(usize, Vec<u8>), (Vec<u8>, u8)>,
    ns_imports: bool,
    items: std::cell::RefCell<LMap<(usize, usize, Vec<u8>, u8), GlobHit>>,
    modules: std::cell::RefCell<LMap<(usize, usize, Vec<u8>), ModHit>>,
    /// the lookups in progress
    active_items: std::cell::RefCell<LSet<(usize, usize, Vec<u8>, u8)>>,
    active_mods: std::cell::RefCell<LSet<(usize, usize, Vec<u8>)>>,
    /// the names of the modules and of the module aliases, made at the first may_name_module
    mod_names: std::cell::OnceCell<LSet<&'a [u8]>>,
    /// the names of the module aliases alone, made at the first may_alias_module
    alias_names: std::cell::OnceCell<LSet<&'a [u8]>>,
    /// block_alias's entries by (scope, name_hash(name)), by their block's start, made at the first block_alias_at;
    /// with the names' lengths and first bytes, a look at which most names stop
    block_alias_by: std::cell::OnceCell<(u64, [u64; 4], LMap<(usize, u64), Vec<u32>>)>,
}

/// What is written `pub` (rename_module_collisions), for Names
#[derive(Default)]
struct Vis {
    globs: LSet<(usize, usize)>,
    aliases: LSet<(usize, Vec<u8>)>,
    defs: LSet<(usize, Vec<u8>)>,
    imports: LSet<(usize, Vec<u8>)>,
}

impl<'a> Names<'a> {
    /// Whether module viewer is t or inside it (sees t's private items)
    fn within(&self, viewer: usize, t: usize) -> bool {
        t == usize::MAX || (viewer != usize::MAX && self.mods[viewer].0.starts_with(&self.mods[t].0))
    }

    /// A private item must be visible to the caller and to each module
    /// importing it. Their common ancestor has exactly that visibility.
    fn glob_viewer(&self, viewer: usize, importer: usize) -> usize {
        if viewer == importer || self.within(importer, viewer) { return viewer; }
        let mut node = self.trie.node(importer);
        while node != ModTrie::ROOT {
            if let Some(owner) = self.trie.module[node as usize] && self.within(viewer, owner) {
                return owner;
            }
            node = self.trie.parent(node);
        }
        usize::MAX
    }

    /// m's child module seg, or one m imports by name (glibc's `bits` has `pub(crate) use super::sysdeps::..::{types};`),
    /// that viewer sees
    fn child(&self, viewer: usize, m: usize, seg: &[u8]) -> Option<usize> {
        let inner = self.within(viewer, m);
        if let Some(c) = self.trie.child(self.trie.node(m), seg).and_then(|n| self.trie.module[n as usize]) {
            if inner || self.mod_pub[c] {
                return Some(c);
            }
        }
        if !self.may_alias_module(seg) {
            return None;
        }
        let key = (m, seg.to_vec());
        self.mod_alias.get(&key).copied().filter(|_| inner || self.vis.aliases.contains(&key))
    }

    /// Whether seg is the name of a module alias somewhere: a name that is none is not copied into a key of mod_alias
    /// to look it up
    fn may_alias_module(&self, seg: &[u8]) -> bool {
        !self.mod_alias.is_empty() && self.alias_names.get_or_init(|| self.mod_alias.keys().map(|k| k.1.as_slice()).collect()).contains(seg)
    }

    /// Whether seg is the name of a module or of a module alias somewhere: child's, which are all that globs can bring
    /// in as modules (module_via_globs)
    fn may_name_module(&self, seg: &[u8]) -> bool {
        self.mod_names.get_or_init(|| self.trie.children.keys().map(|k| k.1).chain(self.mod_alias.keys().map(|k| k.1.as_slice())).collect()).contains(seg)
    }

    /// The innermost alias named name of scope sc's blocks around token at, the last of those of one block (as
    /// max_by_key over block_alias in order): (its block's start, its module)
    fn block_alias_at(&self, sc: usize, name: &[u8], at: usize) -> Option<(usize, usize)> {
        let all = self.block_alias;
        if all.is_empty() {
            return None;
        }
        let (lens, firsts, by) = self.block_alias_by.get_or_init(|| {
            let (mut lens, mut firsts) = (0u64, [0u64; 4]);
            let mut by: LMap<(usize, u64), Vec<u32>> = LMap::default();
            for (i, b) in all.iter().enumerate() {
                lens |= 1 << (b.2.len() & 63);
                if let Some(&c) = b.2.first() {
                    firsts[usize::from(c >> 6)] |= 1 << (c & 63);
                }
                by.entry((b.4, name_hash(&b.2))).or_default().push(i as u32);
            }
            for ids in by.values_mut() {
                ids.sort_by_key(|&i| (all[i as usize].0, i));
            }
            (lens, firsts, by)
        });
        let &c = name.first()?;
        if lens >> (name.len() & 63) & 1 == 0 || firsts[usize::from(c >> 6)] >> (c & 63) & 1 == 0 {
            return None;
        }
        let ids = by.get(&(sc, name_hash(name)))?;
        let before = ids.partition_point(|&i| all[i as usize].0 < at);
        ids[..before].iter().rev().map(|&i| &all[i as usize]).find(|b| at < b.1 && b.2 == name).map(|b| (b.0, b.3))
    }

    /// m's globs that viewer sees
    fn globs_of(&self, viewer: usize, m: usize) -> impl Iterator<Item = usize> + '_ {
        let inner = self.within(viewer, m);
        self.adj.get(&m).into_iter().flatten().filter(move |g| inner || self.vis.globs.contains(g)).map(|g| g.1)
    }

    /// The module seg that m's globs bring in (libc: `pub use new::*;` at the root, `pub(crate) use linux_uapi::*;` in
    /// new, so `crate::linux`)
    fn module_via_globs(&self, viewer: usize, m: usize, seg: &[u8]) -> ModHit {
        let Some(globs) = self.adj.get(&m) else { return ModHit::None };
        let key = (viewer, m, seg.to_vec());
        if let Some(&r) = self.modules.borrow().get(&key) {
            if r == ModHit::None && self.active_mods.borrow().contains(&key) {
                self.cycles.set(self.cycles.get() + 1);
            }
            return r;
        }
        let c0 = self.cycles.get();
        self.active_mods.borrow_mut().insert(key.clone());
        self.modules.borrow_mut().insert(key.clone(), ModHit::None);
        let mut found = ModHit::None;
        let inner = self.within(viewer, m);
        let viewer = self.glob_viewer(viewer, m);
        for entry in globs.iter().filter(|entry| inner || self.vis.globs.contains(entry)) {
            let t = entry.1;
            let r = match self.child(viewer, t, seg) {
                Some(c) => ModHit::One(c),
                None => self.module_via_globs(viewer, t, seg),
            };
            found = match (found, r) {
                (f, ModHit::None) => f,
                (_, ModHit::Ambiguous) => ModHit::Ambiguous,
                (ModHit::None, r) => r,
                (f, r) if f == r => f,
                _ => ModHit::Ambiguous,
            };
            if found == ModHit::Ambiguous {
                break;
            }
        }
        self.active_mods.borrow_mut().remove(&key);
        if self.cycles.get() == c0 {
            self.modules.borrow_mut().insert(key, found);
        } else {
            self.modules.borrow_mut().remove(&key);
        }
        found
    }

    /// From module m along segs, as viewer sees them: each a child module (first) or one the globs bring in, if it is
    /// one
    fn walk(&self, _viewer: usize, m: usize, segs: &[Vec<u8>]) -> Option<usize> {
        // (each step as the module it is in sees it: a path that names a module's own child reaches it (whether it
        //  may is another check, E0603), and what its globs bring is what that module imports)
        let mut cur = m;
        for seg in segs {
            cur = match self.child(cur, cur, seg) {
                Some(c) => c,
                None => match self.module_via_globs(cur, cur, seg) {
                    ModHit::One(c) => c,
                    _ => return None,
                },
            };
        }
        Some(cur)
    }

    /// The name n in module t as viewer sees it, in the namespaces want: t's own item (renamed, or keeping its name),
    /// what t imports by name, else what t's globs bring
    fn item_at(&self, viewer: usize, t: usize, n: &[u8], want: u8) -> GlobHit {
        let key = (t, n.to_vec());
        let inner = self.within(viewer, t);
        if let Some(&ns) = self.def_ns.get(&key) {
            if ns & want != 0 && (inner || self.vis.defs.contains(&key)) {
                return match self.renamed.get(&(t, n)) {
                    Some(nn) => GlobHit::Item(nn.clone(), ns),
                    None => GlobHit::Own(t),
                };
            }
        }
        // (an import of one namespace's item, beside another's of the name: other_ns_item)
        if self.ns_imports && (want == NS_TYPE || want == NS_VALUE) {
            if let Some((nn, ns)) = self.imports.get(&(t, ns_key(n, want))) {
                if inner || self.vis.imports.contains(&key) {
                    return GlobHit::Item(nn.clone(), *ns);
                }
            }
        }
        if let Some((nn, ns)) = self.imports.get(&key) {
            if ns & want != 0 && (inner || self.vis.imports.contains(&key)) {
                return GlobHit::Item(nn.clone(), *ns);
            }
        }
        self.via_globs(viewer, t, n, want)
    }

    /// The name n through m's globs, each followed to its end: one item, or ambiguous
    fn via_globs(&self, viewer: usize, m: usize, n: &[u8], want: u8) -> GlobHit {
        let Some(globs) = self.adj.get(&m) else { return GlobHit::None };
        let key = (viewer, m, n.to_vec(), want);
        if let Some(r) = self.items.borrow().get(&key) {
            if *r == GlobHit::None && self.active_items.borrow().contains(&key) {
                self.cycles.set(self.cycles.get() + 1);
            }
            return r.clone();
        }
        let c0 = self.cycles.get();
        self.active_items.borrow_mut().insert(key.clone());
        self.items.borrow_mut().insert(key.clone(), GlobHit::None);
        let mut found = GlobHit::None;
        let inner = self.within(viewer, m);
        let viewer = self.glob_viewer(viewer, m);
        for entry in globs.iter().filter(|entry| inner || self.vis.globs.contains(entry)) {
            let r = self.item_at(viewer, entry.1, n, want);
            if !add_hit(&mut found, r) {
                if self.allow_ambiguous && found != GlobHit::None { break; }
                found = GlobHit::Ambiguous;
                break;
            }
        }
        self.active_items.borrow_mut().remove(&key);
        if self.cycles.get() == c0 {
            self.items.borrow_mut().insert(key, found.clone());
        } else {
            self.items.borrow_mut().remove(&key);
        }
        found
    }

    /// The new name of n as module m sees it (want: the namespaces of the place), or None to keep it as written. A
    /// type's place that finds no type takes any item (an item zustc does not classify)
    fn lookup(&self, m: usize, n: &[u8], want: u8) -> Option<Vec<u8>> {
        self.lookup_from(m, m, n, want)
    }

    /// Whether module m's name n is two items, a value and a type: a fn beside the struct an import brings (syn's `mod
    /// ident { pub use proc_macro2::Ident; pub fn Ident(..) }`), or imports of both (`Ident` and `Ident#t`). A place that
    /// may be either (a tuple's element, `Option<(Ident, Token![:])>`) and is no value's is then the type's
    fn split_ns(&self, m: usize, n: &[u8]) -> bool {
        let key = (m, n.to_vec());
        let def = self.def_ns.get(&key).copied().unwrap_or(0);
        let imp = self.imports.get(&key).map_or(0, |i| i.1);
        let both = |a: u8, b: u8| (a == NS_TYPE && b == NS_VALUE) || (a == NS_VALUE && b == NS_TYPE);
        both(def, imp) || (self.ns_imports && imp != 0 && (self.imports.contains_key(&(m, ns_key(n, NS_TYPE))) || self.imports.contains_key(&(m, ns_key(n, NS_VALUE)))))
    }

    /// The new name of n as module m sees it, a type only (a primitive's name: a value of that name does not shadow it)
    fn lookup_type(&self, m: usize, n: &[u8]) -> Option<Vec<u8>> {
        match self.item_at(m, m, n, NS_TYPE) {
            GlobHit::Item(nn, _) => Some(nn),
            _ => None,
        }
    }

    /// lookup, of module m's n as viewer (where the path is written) sees it
    fn lookup_from(&self, viewer: usize, m: usize, n: &[u8], want: u8) -> Option<Vec<u8>> {
        // (m's item as m sees it: a path to a module's private item still names it (the test harness calls
        //  `b::foo()` for a private `#[test] fn foo`), and m's globs bring what m imports)
        let _ = viewer;
        match self.item_at(m, m, n, want) {
            GlobHit::Item(nn, _) => Some(nn),
            // (a macro's name takes nothing else)
            // (nor does a value's place take a type of a name std's prelude gives as a value: `Err(Needed::Unknown)`
            //  beside `use crate::internal::Err`, nom's enum, is the prelude's `Result::Err`)
            GlobHit::None if want == NS_VALUE && matches!(n, b"Ok" | b"Err" | b"Some" | b"None") => match self.item_at(m, m, n, NS_ANY) {
                GlobHit::Item(nn, ns) if ns != NS_TYPE => Some(nn),
                _ => None,
            },
            GlobHit::None if want != NS_ANY && want != NS_MACRO => self.lookup_from(m, m, n, NS_ANY),
            _ => None,
        }
    }
}

/// Whether the string literal at token k is the format string of a std format macro (or log's, anyhow's), the argument
/// it reads captures from: `format!("{X}")`, `write!(f, "{X}")`, `assert_eq!(a, b, "{X}")`; not another argument,
/// `println!("{}", "{X}")`, nor a string of another macro, `concat!("{X}")`
fn format_string_arg(toks: &[(u8, usize, usize)], s: &[u8], k: usize) -> bool {
    let sym = |j: usize| (toks[j].0 == 1 && toks[j].2 == toks[j].1 + 1).then(|| s[toks[j].1]);
    // (the argument alone: after the bracket or a comma, before a comma or the closing bracket)
    if k == 0 || k + 1 >= toks.len() || !matches!(sym(k - 1), Some(b'(' | b'[' | b'{' | b',')) || !matches!(sym(k + 1), Some(b')' | b']' | b'}' | b',')) {
        return false;
    }
    let (mut j, mut d, mut commas, mut steps) = (k, 0i32, 0usize, 0);
    while j > 0 && steps < 256 {
        j -= 1;
        steps += 1;
        match sym(j) {
            Some(b')' | b']' | b'}') => d += 1,
            Some(b'(' | b'[' | b'{') => {
                if d == 0 {
                    if !(j >= 2 && sym(j - 1) == Some(b'!') && toks[j - 2].0 == 0) {
                        return false;
                    }
                    let want = match &s[toks[j - 2].1..toks[j - 2].2] {
                        b"format" | b"format_args" | b"print" | b"println" | b"eprint" | b"eprintln" | b"panic" | b"unreachable" | b"todo"
                        | b"unimplemented" | b"anyhow" | b"bail" | b"trace" | b"debug" | b"info" | b"warn" | b"error" => 0,
                        b"write" | b"writeln" | b"assert" | b"debug_assert" | b"ensure" => 1,
                        b"assert_eq" | b"assert_ne" | b"debug_assert_eq" | b"debug_assert_ne" => 2,
                        _ => return false,
                    };
                    return commas == want;
                }
                d -= 1;
            }
            Some(b',') if d == 0 => commas += 1,
            Some(b';') if d == 0 => return false,
            _ => {}
        }
    }
    false
}

/// The tokens (lexer tokens, s their text) that name no item, which renaming an item leaves as they are: an
/// attribute's, `#[derive(Eq, Debug)]` / `#[repr(C)]` / `#![allow(x)]` (its path and a derive's names are macros, the
/// rest its own arguments), and a macro call's name, `write!(..)` / the `mac` of `m::mac![..]` (the macro namespace,
/// where no item is). typenum's `#[derive(Eq, ..)]` took the `pub type Eq<A, B>` that `operator_aliases::*` brings,
/// `typenum__operator_aliases__Eq`: no derive has that name. The modules before a macro's name are a path's, renamed
/// with their module: two fn bodies' `mod m` hoisted as `m__h0` / `m__h1` have `m__h0::say!(..)` / `m__h1::say!(..)`
fn macro_ns_toks(toks: &[(u8, usize, usize)], s: &[u8]) -> Vec<bool> {
    let sym = |k: usize, c: u8| toks[k].0 == 1 && toks[k].2 == toks[k].1 + 1 && s[toks[k].1] == c;
    let mut out = vec![false; toks.len()];
    // (from the text's `#` and `!`, the tokens that begin an attribute or a macro's call, found by their places:
    // the tokens before one are passed as they are, and those of a protected one's brackets skipped)
    let mut from = 0;
    for at in memchr::memchr2_iter(b'#', b'!', s) {
        // Markers are usually close together in expanded code. Walk the
        // tokens in order, but avoid reading a long run with no markers.
        if from >= toks.len() { break; }
        if toks[from].1 + 4096 < at {
            from += gallop_partition(&toks[from..], |t| t.1 < at);
        } else {
            while from < toks.len() && toks[from].1 < at { from += 1; }
        }
        let j = from;
        if j >= toks.len() || toks[j].1 != at || toks[j].0 != 1 || toks[j].2 != at + 1 {
            continue;
        }
        let hash = s[at] == b'#';
        let Some(k) = (if hash { Some(j) } else { j.checked_sub(1) }) else { continue };
        if k + 2 >= toks.len() {
            continue;
        }
        let protected = if hash {
            (sym(k + 1, b'[') || (sym(k + 1, b'!') && sym(k + 2, b'['))).then(|| if sym(k + 1, b'[') { k + 1 } else { k + 2 })
        } else if toks[k].0 == 0 && (sym(k + 2, b'(') || sym(k + 2, b'[') || sym(k + 2, b'{')) {
            out[k] = true;
            // stringify! quotes its token tree before value-name resolution.
            (&s[toks[k].1..toks[k].2] == b"stringify").then_some(k + 2)
        } else {
            None
        };
        if let Some(open) = protected {
            let left = s[toks[open].1];
            let right = match left { b'(' => b')', b'[' => b']', _ => b'}' };
            let mut d = 0usize;
            let mut e = open;
            while e < toks.len() {
                if sym(e, left) {
                    d += 1;
                } else if sym(e, right) {
                    d -= 1;
                    if d == 0 { break; }
                }
                e += 1;
            }
            out[open..e.min(toks.len())].fill(true);
            from = e + 1;
        }
    }
    out
}

/// Whether the item, `mod` or `use` whose keyword is at token kw is written `pub` (`pub`, `pub(crate)`, ..; past
/// `unsafe` / `async` / `const` / `extern "C"` / `default` / `safe` before a fn)
fn pub_before(toks: &[(u8, usize, usize)], s: &[u8], kw: usize) -> bool {
    let sym = |k: usize, c: u8| toks[k].0 == 1 && toks[k].2 == toks[k].1 + 1 && s[toks[k].1] == c;
    let id = |k: usize, w: &[u8]| toks[k].0 == 0 && &s[toks[k].1..toks[k].2] == w;
    let q = qualifiers_start(toks, s, kw);
    if q >= 1 && id(q - 1, b"pub") {
        return true;
    }
    if q >= 1 && sym(q - 1, b')') {
        let mut j = q - 1;
        while j > 0 && !sym(j, b'(') {
            j -= 1;
        }
        // (`pub(self)` is private: srcmap writes a private `mod x;`'s file as `pub(self) mod x { .. }`)
        let only_self = j + 2 == q - 1 && id(j + 1, b"self");
        return j >= 1 && id(j - 1, b"pub") && !only_self;
    }
    false
}

fn qualifiers_start(toks: &[(u8, usize, usize)], s: &[u8], mut kw: usize) -> usize {
    while kw > 0 {
        let (kind, start, end) = toks[kw - 1];
        if kind != 2 && (kind != 0 || !matches!(&s[start..end], b"unsafe" | b"async" | b"const" | b"extern" | b"default" | b"safe")) {
            break;
        }
        kw -= 1;
    }
    kw
}

/// Whether token q is in the head of an `if` / `while` / `match` / `for .. in` (lexer tokens, s their text), back to
/// the start of its statement or arm at its bracket depth: a `{` after a name there opens the block, as no struct
/// literal is written in a head unparenthesized. A block an expression goes on after (an operator, `.`, `?`, `as`,
/// `)` / `]` follows its `}`: `if unsafe { f() } == libc::X {`) is part of the head; another `}` ends a statement
fn in_cond_head(toks: &[(u8, usize, usize)], s: &[u8], q: usize) -> bool {
    in_cond_head_from(toks, s, q, q.saturating_sub(400))
}

fn in_cond_head_from(toks: &[(u8, usize, usize)], s: &[u8], q: usize, start: usize) -> bool {
    let sym = |k: usize, c: u8| toks[k].0 == 1 && toks[k].2 == toks[k].1 + 1 && s[toks[k].1] == c;
    let goes_on = |k: usize| {
        k < toks.len()
            && ((toks[k].0 == 1 && b"=!<>+-*/%&|^.?)]".contains(&s[toks[k].1])) || (toks[k].0 == 0 && &s[toks[k].1..toks[k].2] == b"as"))
    };
    let (mut p, mut d) = (q, 0i32);
    while p > start {
        p -= 1;
        if sym(p, b')') || sym(p, b']') || sym(p, b'}') {
            if d == 0 && sym(p, b'}') && !goes_on(p + 1) {
                return false;
            }
            d += 1;
        } else if sym(p, b'(') || sym(p, b'[') || sym(p, b'{') {
            if d == 0 {
                return false;
            }
            d -= 1;
        } else if d == 0 {
            if sym(p, b';') || sym(p, b',') || (sym(p, b'>') && p >= 1 && sym(p - 1, b'=')) {
                return false;
            }
            if toks[p].0 == 0 && matches!(&s[toks[p].1..toks[p].2], b"if" | b"while" | b"match" | b"in") {
                return true;
            }
        }
    }
    false
}

/// Whether token q is in the field list of a tuple struct or tuple variant (lexer tokens, s their text; variant_tok
/// marks variants' names), `struct W<T>(pub T, m::S);` / `V(m::S)`: the `(` that encloses it follows the struct's name
/// or its generics, or a variant's name
fn tuple_field_place(toks: &[(u8, usize, usize)], s: &[u8], q: usize, variant_tok: &[bool]) -> bool {
    let sym = |k: usize, c: u8| toks[k].0 == 1 && toks[k].2 == toks[k].1 + 1 && s[toks[k].1] == c;
    let id = |k: usize, w: &[u8]| toks[k].0 == 0 && &s[toks[k].1..toks[k].2] == w;
    let (mut p, mut d, mut n) = (q, 0i32, 0);
    while p > 0 && n < 400 {
        p -= 1;
        n += 1;
        if sym(p, b')') || sym(p, b']') || sym(p, b'}') {
            d += 1;
        } else if sym(p, b'[') || sym(p, b'{') || (sym(p, b';') && d == 0) {
            if d == 0 {
                return false;
            }
            d -= 1;
        } else if sym(p, b'(') {
            if d > 0 {
                d -= 1;
                continue;
            }
            if p == 0 {
                return false;
            }
            let mut b = p - 1;
            if variant_tok[b] {
                return true;
            }
            // (back over the struct's generics, `<T: Fn() -> u8>`, to its name)
            if sym(b, b'>') {
                let (mut g, mut m) = (0i32, 0);
                loop {
                    if sym(b, b'>') && !(b >= 1 && sym(b - 1, b'-')) {
                        g += 1;
                    } else if sym(b, b'<') {
                        g -= 1;
                        if g == 0 {
                            break;
                        }
                    }
                    if b == 0 || m > 200 {
                        return false;
                    }
                    b -= 1;
                    m += 1;
                }
                if b == 0 {
                    return false;
                }
                b -= 1;
            }
            return toks[b].0 == 0 && b >= 1 && (id(b - 1, b"struct") || id(b - 1, b"union"));
        }
    }
    false
}

/// Whether the name at token q is in a type's place by what comes before it (lexer tokens, s their text): after
/// `*mut` / `*const`, `->`, a single `:`, a generic `<`, `as`, or a reference type `&`, `&mut`, `&'a`, `&'a mut`
/// after one of those (a `&` elsewhere borrows a value: `&pcg32(state)`)
fn type_place_before(toks: &[(u8, usize, usize)], s: &[u8], q: usize) -> bool {
    let sym = |k: usize, c: u8| toks[k].0 == 1 && toks[k].2 == toks[k].1 + 1 && s[toks[k].1] == c;
    let id = |k: usize, w: &[u8]| toks[k].0 == 0 && &s[toks[k].1..toks[k].2] == w;
    // (a lifetime is its name's token, the `'` before it skipped)
    let lt = |k: usize| toks[k].0 == 0 && toks[k].1 >= 1 && s[toks[k].1 - 1] == b'\'';
    let after = |p: usize| {
        (sym(p, b'>') && p >= 1 && sym(p - 1, b'-'))
            || (sym(p, b':') && !(p >= 1 && sym(p - 1, b':')) && !(p + 1 < toks.len() && sym(p + 1, b':')))
            // (`<` opening type arguments: after a type's name (capitalized), `::` or `impl` / `dyn`; not `i < MAX`)
            || (sym(p, b'<')
                && p >= 1
                && (sym(p - 1, b':')
                    || id(p - 1, b"impl")
                    || id(p - 1, b"dyn")
                    || (toks[p - 1].0 == 0 && s[toks[p - 1].1].is_ascii_uppercase())))
    };
    if q == 0 {
        return false;
    }
    let mut p = q - 1;
    if (id(p, b"mut") || id(p, b"const")) && p >= 1 && sym(p - 1, b'*') {
        return true;
    }
    if id(p, b"as") || after(p) {
        return true;
    }
    // (the right-hand side of a type alias, `type Alias<T> = T;`: back over its name and generics to `type`, within
    //  the item)
    if sym(p, b'=') {
        let mut j = p;
        let mut n = 0;
        while j > 0 && n < 64 {
            j -= 1;
            n += 1;
            if id(j, b"type") {
                return true;
            }
            if sym(j, b';') || sym(j, b'{') || sym(j, b'}') || sym(j, b'=') || sym(j, b'(') {
                return false;
            }
        }
    }
    // (`&T`, `&mut T`, `&'a T`, `&'a mut T`)
    if id(p, b"mut") && p >= 1 {
        p -= 1;
    }
    if lt(p) && p >= 1 {
        p -= 1;
    }
    sym(p, b'&') && p >= 1 && after(p - 1)
}

#[cfg(test)]
mod raw_mod_tests {
    #[test]
    fn plain_dyn_in_2015_module_paths_keeps_trait_objects_intact() {
        let src = "mod r#dyn { pub struct r#dyn; } fn f(_: &dyn Trait) { dyn::dyn; }";
        let text = super::rename_raw_mods_with_spans(src, None, true).unwrap();
        let flat = super::flatten_modules_in(&text, &[]).unwrap();
        assert!(flat.contains("&dyn Trait"), "{flat}");
        assert_eq!(flat.matches("__rmod_dyn____rmod_dyn").count(), 2, "{flat}");
        assert!(super::rename_raw_mods(src).unwrap().contains("dyn::dyn;"));
    }

    #[test]
    fn enum_record_fields_use_imported_types() {
        let src = "mod types { pub struct Ident { pub name: u8 } } mod values { pub fn Ident() {} } use types::Ident; use values::Ident; enum Kind { A, B { name: Ident, } }";
        let flat = super::flatten_modules_in(src, &[]).unwrap();
        assert!(flat.contains("name: types__Ident"), "{flat}");
    }

    #[test]
    fn named_import_keeps_the_other_namespace_of_a_glob() {
        for imports in ["use records::*; use values::Unit;", "use values::Unit; use records::*;"] {
            let src = format!("mod records {{ pub struct Unit {{ pub n: i32 }} }} mod values {{ pub const Unit: i32 = 2; }} fn f() {{ {imports} Unit {{ n: Unit }}; }}");
            let flat = super::flatten_modules_in(&src, &[]).unwrap();
            assert!(flat.contains("records__Unit { n: values__Unit }"), "{flat}");
        }
    }

    #[test]
    fn raw_use_does_not_swallow_a_following_module_import() {
        let src = "pub mod app { fn label() -> &'static str { stringify!(r#use) } }\n\
                   pub mod dep { mod ext { pub trait T {} }\n\
                   mod caller { use crate::ext::T; fn run() {} } }";
        let tokens = super::tokenize(src.as_bytes());
        let names = &["dep__ext__T"];
        let crates = &["app".to_owned(), "dep".to_owned()];
        let scopes = super::selected_trait_scopes(src, Some(&tokens), Some("app"), crates, names);
        assert!(scopes.iter().any(|(start, _, traits)| start.0 == 3 && traits == names), "{scopes:?}");
        let skeleton = |s: &str| super::trait_scope_skeleton(s, &super::tokenize(s.as_bytes())).0;
        assert_eq!(skeleton(src), skeleton(&src.replace("r#use", "tag")));
        assert_ne!(skeleton(src), skeleton(&src.replace("r#use", "use")));
    }

    /// `mod r#ref` and the paths through it name the module `__rmod_ref` (#374)
    #[test]
    fn raw_module_names_become_plain() {
        let src = "mod r#ref { pub struct R; }\nuse crate::r#ref::R;\nfn r#match() {}\n";
        assert_eq!(super::rename_raw_mods(src).as_deref(), Some("mod __rmod_ref { pub struct R; }\nuse crate::__rmod_ref::R;\nfn r#match() {}\n"));
    }
}

#[path = "lexer_penc.rs"]
mod penc_impl;

/// The columns after a hoist's renames, over what an earlier pass shifted on the line: written_col and lowered_col of
/// each word that none of them renamed
#[cfg(test)]
#[test]
fn hoist_columns_add_to_the_shifts_before_them() {
    let edit = |text: &str, from: &str, to: &str| {
        let edits: Vec<_> = text.match_indices(from).map(|(i, _)| (i, i + from.len(), to.len())).collect();
        (text.replace(from, to), edits)
    };
    let written = "é S0 a M b S0 M c\nd\nS0 e M f\n";
    let mut fix = vec![];
    let mut text = written.to_string();
    for (from, to) in [("M", "é__M"), ("S0", "S0__h12"), ("é__M", "Q")] {
        let (next, edits) = edit(&text, from, to);
        HoistColumns { fix: &mut fix, line_of: &|line| Some(line) }.note(text.as_bytes(), next.as_bytes(), &edits);
        text = next;
    }
    fix.sort_unstable();
    let at = |text: &str, line: usize, word: &str| {
        text.lines().nth(line).unwrap().split(' ').scan(0u32, |at, w| {
            let start = *at;
            *at += w.chars().count() as u32 + 1;
            Some((start, w.to_string()))
        }).find(|(_, w)| w == word).unwrap().0
    };
    for (line, word) in [(0, "é"), (0, "a"), (0, "b"), (0, "c"), (1, "d"), (2, "e"), (2, "f")] {
        let (from, to) = (at(written, line, word), at(&text, line, word));
        let n = line as u32 + 1;
        assert_eq!((crate::srcmap::written_col(&fix, n, to), crate::srcmap::lowered_col(&fix, n, from)), (from, to), "{word} {text}{fix:?}");
    }
    // (and as a saved program has them, given the lines in another order)
    let (mut saved, mut lines) = (vec![], fix.clone());
    lines.sort_by_key(|f| std::cmp::Reverse(f.0));
    crate::penc::PEnc::penc(&crate::srcmap::ColumnShifts::new(lines), &mut saved);
    let shifts = <crate::srcmap::ColumnShifts as crate::penc::PEnc>::pdec(&mut crate::penc::PRd::new(&saved)).unwrap();
    for (line, col) in (0..5).flat_map(|line| (0..40).map(move |col| (line, col))) {
        assert_eq!(shifts.written_col(line, col), crate::srcmap::written_col(&fix, line, col), "{line} {col} {fix:?}");
    }
}

#[cfg(test)]
#[test]
fn unhoisted_names_are_as_written() {
    for (name, written) in [
        ("S__h0", "S"), ("S__h12__h3", "S"), ("a__S__h1234567890123456", "a__S"), ("S", "S"), ("S__h", "S__h"), ("S__hx1", "S__hx1"), ("__h3", "__h3"),
    ] {
        assert_eq!(unhoisted(name), written);
    }
}
