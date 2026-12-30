//! Rust parsing without syn (the subset zustc handles + what is around it).
//!
//! The groundwork for leaving syn: this module depends on no external crate and is written in a style that zustc itself can compile too
//! (enum + Box + Vec + String, a minimum of traits).
//! - Lexing: punctuation is one character at a time (Joint / Alone), and `>>` etc. are assembled on the parser's side (compatible with the `>` of generics)
//! - Expression precedence is the same as Rust's. The heads of `if` / `while` / `match` / `for` take no struct literals
//! - Attributes and macro calls are kept as the text of their token sequences

// ---------------------------------------------------------------- Lexing

#[derive(Clone, Debug, PartialEq)]
pub enum TokKind {
    Ident,
    Lifetime,
    Lit,
    Punct,
    Open,
    Close,
}

#[derive(Clone, Debug)]
pub struct Tok<T = String> {
    pub kind: TokKind,
    pub text: T,
    /// Whether another punctuation character immediately follows (for assembling `>>` / `::` / `->`). On an
    /// identifier: a raw one, whose text is its name without the `r#` (unraw, is_raw)
    pub joint: bool,
    pub line: u32,
    pub col: u32,
    pub lo: u32,
}

// The parser only needs tokens until it has built the owned AST.
// Public tokenize callers and stored macro input still own their text.
type ParseTok<'a> = Tok<std::borrow::Cow<'a, str>>;

impl<T> Tok<T> {
    /// A raw identifier whose text is its name without the `r#` (unraw): a macro's text spells it with it
    /// (`stringify!(r#foo)` is "r#foo")
    pub fn is_raw(&self) -> bool {
        self.kind == TokKind::Ident && self.joint
    }
}

fn is_ident_start(c: char) -> bool {
    if c.is_ascii() {
        return c == '_' || c.is_ascii_alphabetic();
    }
    unicode_ident::is_xid_start(c)
}

fn is_ident_cont(c: char) -> bool {
    if c.is_ascii() {
        return c == '_' || c.is_ascii_alphanumeric();
    }
    unicode_ident::is_xid_continue(c)
}

/// The lightweight lexer groups all non-ASCII bytes into identifiers. Check those
/// candidates with the same Unicode tables as the parser, before expansion.
pub fn invalid_identifier_char(word: &str) -> Option<char> {
    word.chars().enumerate().find_map(|(i, c)| {
        let valid = if i == 0 { is_ident_start(c) } else { is_ident_cont(c) };
        (!valid && !c.is_ascii() && !other_white_space(c)).then_some(c)
    })
}

/// The diagnostic for a malformed Unicode escape, given the bytes following `\u`.
fn unicode_escape_error(tail: &[u8], quote: u8) -> Option<&'static str> {
    let Some(body) = tail.strip_prefix(b"{") else { return Some("incorrect unicode escape sequence") };
    let mut digits = 0;
    let mut value = 0;
    for &byte in body {
        match byte {
            b'}' if digits == 0 => return Some("empty unicode escape"),
            b'}' => return char::from_u32(value).is_none().then_some("invalid unicode character escape"),
            b'_' if digits == 0 => return Some("invalid start of unicode escape"),
            b'_' => {}
            _ if byte == quote => return Some("unterminated unicode escape"),
            _ => {
                let Some(digit) = (byte as char).to_digit(16) else { return Some("invalid character in unicode escape") };
                digits += 1;
                if digits > 6 {
                    return Some("overlong unicode escape");
                }
                value = 16 * value + digit;
            }
        }
    }
    Some("unterminated unicode escape")
}

fn invalid_escape(src: &str, slash: usize, line: u32, line_start: usize, quote: u8, prefix: u8) -> Option<String> {
    let bytes = src.as_bytes();
    let escaped = *bytes.get(slash + 1)?;
    let tail = &bytes[slash + 2..];
    let message = match escaped {
        b'\\' | b'\'' | b'"' | b'n' | b'r' | b't' | b'0' => return None,
        b'\n' if quote == b'"' => return None,
        b'\r' if quote == b'"' && tail.first() == Some(&b'\n') => return None,
        b'u' if prefix == b'b' => "unicode escape in byte literal",
        b'u' => unicode_escape_error(tail, quote)?,
        b'x' => match tail.get(..2) {
            Some(hex) if hex.iter().all(u8::is_ascii_hexdigit) => {
                if matches!(prefix, b'b' | b'c') || hex[0] <= b'7' {
                    return None;
                }
                "out of range hex escape"
            }
            Some(hex) if hex.iter().all(|&b| b != quote) => "invalid character in numeric character escape",
            _ => "numeric character escape is too short",
        },
        _ => {
            let escaped = src[slash + 1..].chars().next().unwrap();
            let col = src[line_start..slash].chars().count() + 2;
            let kind = if prefix == b'b' { "byte" } else { "character" };
            return Some(format!("{line}:{col}: unknown {kind} escape: `{}`", escaped.escape_default()));
        }
    };
    let col = src[line_start..slash].chars().count() + 1;
    Some(format!("{line}:{col}: {message}"))
}

fn byte_literal_error(src: &str, start: usize, end: usize, kind: &str) -> Option<String> {
    let at = start + src.as_bytes()[start..end].iter().position(|byte| !byte.is_ascii())?;
    let pos = pos_at(src, at, Pos { line: 1, col: 0 });
    Some(format!("{}:{}: non-ASCII character in {kind}", pos.line, pos.col + 1))
}

// A non-ASCII byte needs the Unicode identifier check.
const WORD: [bool; 256] = {
    let mut table = [false; 256];
    let mut i = 0;
    while i < table.len() {
        let c = i as u8;
        table[i] = c.is_ascii_alphanumeric() || c == b'_';
        i += 1;
    }
    table
};

pub fn tokenize(src: &str) -> Result<Vec<Tok>, String> {
    tokenize_source(src, false)
}

fn tokenize_source<'a, T>(src: &'a str, fragment: bool) -> Result<Vec<Tok<T>>, String>
where
    T: From<&'a str> + From<String> + std::ops::Deref<Target = str>,
{
    let b = src.as_bytes();
    let ascii = src.is_ascii();
    let mut out: Vec<Tok<T>> = Vec::with_capacity((src.len() / 3).min(512));
    let mut raws: Vec<usize> = Vec::new();
    let mut i = 0;
    let mut line: u32 = 1;
    let mut line_start = 0;
    let (mut cline_start, mut cpos, mut ccol) = (usize::MAX, 0usize, 0u32);
    while i < b.len() {
        let c = b[i];
        if c == b'\n' {
            line += 1;
            i += 1;
            line_start = i;
            continue;
        }
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'/' && src[i..].starts_with("//") {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && src[i..].starts_with("/*") {
            let mut depth = 0;
            // (by bytes: a byte inside a multi-byte character is no `/*` or `*/`, and a str slice there would panic)
            while i < b.len() {
                if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                    depth += 1;
                    i += 2;
                } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    if b[i] == b'\n' {
                        line += 1;
                        line_start = i + 1;
                    }
                    i += 1;
                }
            }
            continue;
        }
        let start = i;
        let col = if ascii {
            (i - line_start) as u32
        } else {
            // Continue counting from the preceding token on this line.
            if cline_start != line_start {
                cline_start = line_start;
                cpos = line_start;
                ccol = 0;
            }
            while cpos < i {
                if (b[cpos] & 0xC0) != 0x80 {
                    ccol += 1;
                }
                cpos += 1;
            }
            ccol
        };
        let tline = line;
        // (ASCII stays a byte; it is made a char only when it is not ASCII)
        let ch = if c < 0x80 { c as char } else { src[i..].chars().next().unwrap() };
        let kind;
        if c == b'(' || c == b'[' || c == b'{' {
            i += 1;
            kind = TokKind::Open;
        } else if c == b')' || c == b']' || c == b'}' {
            i += 1;
            kind = TokKind::Close;
        } else if c < 0x80 && is_punct_byte(c) {
            i += 1;
            kind = TokKind::Punct;
        } else if c == b'"' || ((c == b'b' || c == b'c') && b.get(i + 1) == Some(&b'"')) {
            if c != b'"' {
                i += 1;
            }
            i += 1;
            while i < b.len() && b[i] != b'"' {
                if b[i] == b'\\' {
                    if let Some(error) = invalid_escape(src, i, line, line_start, b'"', c) {
                        return Err(error);
                    }
                    i += 1;
                }
                if i < b.len() && b[i] == b'\n' {
                    line += 1;
                    line_start = i + 1;
                }
                i += 1;
            }
            if i >= b.len() {
                return Err(format!("{tline}:{}: unterminated string", col + 1));
            }
            if c == b'b' && let Some(error) = byte_literal_error(src, start, i, "byte string literal") {
                return Err(error);
            }
            i += 1;
            i = skip_suffix(src, i);
            kind = TokKind::Lit;
        } else if (c == b'r' && (b.get(i + 1) == Some(&b'"') || (b.get(i + 1) == Some(&b'#') && raw_follows(b, i + 1))))
            || ((c == b'b' || fragment && c == b'c') && b.get(i + 1) == Some(&b'r') && matches!(b.get(i + 2), Some(&b'"') | Some(&b'#')))
        {
            i += if c == b'r' { 1 } else { 2 };
            let mut h = 0;
            while i < b.len() && b[i] == b'#' {
                h += 1;
                i += 1;
            }
            i += 1;
            loop {
                if i >= b.len() {
                    return Err(format!("{tline}:{}: unterminated raw string", col + 1));
                }
                if b[i] == b'"' && b.len() >= i + 1 + h && b[i + 1..i + 1 + h].iter().all(|&x| x == b'#') {
                    i += 1 + h;
                    break;
                }
                if b[i] == b'\n' {
                    line += 1;
                    line_start = i + 1;
                }
                i += 1;
            }
            if c == b'b' && let Some(error) = byte_literal_error(src, start, i, "raw byte string literal") {
                return Err(error);
            }
            i = skip_suffix(src, i);
            kind = TokKind::Lit;
        } else if c == b'\'' || (c == b'b' && b.get(i + 1) == Some(&b'\'')) {
            // A char 'x' / '\n' / b'x', or a lifetime 'a
            let q = if c == b'b' { i + 1 } else { i };
            let mut it = src[q + 1..].chars();
            let c1 = it.next();
            let c2 = it.next();
            if c == b'b' || c1 == Some('\\') || (c1.is_some() && c2 == Some('\'')) {
                if c2 == Some('\'') && let Some(unescaped @ ('\'' | '\n' | '\r' | '\t')) = c1 {
                    let kind = if c == b'b' { "byte" } else { "character" };
                    let col = q - start + col as usize + 2;
                    let shown = if unescaped == '\'' { "'".to_owned() } else { unescaped.escape_default().to_string() };
                    return Err(format!("{tline}:{col}: {kind} constant must be escaped: `{shown}`"));
                }
                i = q + 1;
                while i < b.len() && b[i] != b'\'' {
                    if b[i] == b'\\' {
                        if let Some(error) = invalid_escape(src, i, tline, line_start, b'\'', c) {
                            return Err(error);
                        }
                        i += 1;
                    }
                    i += 1;
                }
                // (no closing quote before the end: `b'` or `'\` as the source's last characters)
                if i >= b.len() {
                    let what = if c == b'b' { "unterminated byte constant (E0763)" } else { "unterminated character literal (E0762)" };
                    return Err(format!("{tline}:{}: {what}", col + 1));
                }
                if c == b'b' && let Some(error) = byte_literal_error(src, start, i, "byte literal") {
                    return Err(error);
                }
                i += 1;
                i = skip_suffix(src, i);
                kind = TokKind::Lit;
            } else {
                i += 1;
                // (a raw lifetime `'r#a` is `'a`)
                let raw = b.get(i) == Some(&b'r') && b.get(i + 1) == Some(&b'#') && b.get(i + 2).is_some_and(|&d| d == b'_' || d.is_ascii_alphabetic() || d >= 0x80);
                if raw {
                    i += 2;
                }
                while i < b.len() {
                    let d = src[i..].chars().next().unwrap();
                    if !is_ident_cont(d) {
                        break;
                    }
                    i += d.len_utf8();
                }
                if raw {
                    raw_lifetime(&mut out, src, start, i, tline, col);
                    continue;
                }
                kind = TokKind::Lifetime;
            }
        } else if c.is_ascii_digit() {
            let hex = c == b'0' && matches!(b.get(i + 1), Some(b'x' | b'b' | b'o'));
            while i < b.len() {
                let d = b[i];
                if WORD[d as usize] {
                    let e = (d == b'e' || d == b'E') && !hex;
                    i += 1;
                    if e && i < b.len() && (b[i] == b'-' || b[i] == b'+') {
                        i += 1;
                    }
                } else if d == b'.' && !hex && !src[start..i].contains('.') {
                    let n = b.get(i + 1).copied().unwrap_or(0);
                    if n.is_ascii_digit() {
                        i += 1;
                    // (nor a tuple index's, `self . 0. add (..)` as a macro's `self.0.$method(..)` is written out
                    // (ordered-float): the field, then the method)
                    } else {
                        if n != b'.' && !(n == b'_' || n.is_ascii_alphabetic()) {
                            // A tuple index can follow a dot, but a range ends in two joined dots.
                            let is_dot = |t: &Tok<T>| t.kind == TokKind::Punct && &*t.text == ".";
                            let after_dot = out.last().is_some_and(is_dot)
                                && !(out.len() >= 2 && is_dot(&out[out.len() - 2]) && out[out.len() - 2].joint);
                            if !after_dot {
                                i += 1;
                            }
                        }
                        break;
                    }
                } else {
                    break;
                }
            }
            if hex {
                let base = match b[start + 1] {
                    b'b' => 2,
                    b'o' => 8,
                    _ => 16,
                };
                let mut digits = 0;
                for (offset, &byte) in b[start + 2..i].iter().enumerate() {
                    if byte == b'_' {
                        continue;
                    }
                    if (byte as char).is_digit(base) {
                        digits += 1;
                    } else if byte.is_ascii_digit() {
                        return Err(format!("{tline}:{}: invalid digit for a base {base} literal", col as usize + offset + 3));
                    } else {
                        break;
                    }
                }
                if digits == 0 {
                    return Err(format!("{tline}:{}: no valid digits found for number (E0768)", col + 1));
                }
                if let Some(after_dot) = src[i..].strip_prefix('.')
                    && !after_dot.starts_with('.') && !after_dot.chars().next().is_some_and(is_ident_start)
                {
                    let base_name = match base { 2 => "binary", 8 => "octal", _ => "hexadecimal" };
                    return Err(format!("{tline}:{}: {base_name} float literal is not supported", col + 1));
                }
            }
            kind = TokKind::Lit;
        } else if is_ident_start(ch) {
            if c == b'r' && b.get(i + 1) == Some(&b'#') {
                raws.push(out.len());
                i += 2;
                // (`r#self` / `r#_`: a name no raw identifier can be)
                if let Some(w) = reserved_raw(src, i) {
                    return Err(format!("{tline}:{}: `{w}` cannot be a raw identifier", col + 1));
                }
            } else {
                i += ch.len_utf8();
            }
            while i < b.len() {
                let d0 = b[i];
                if WORD[d0 as usize] {
                    i += 1;
                    continue;
                }
                if d0 < 0x80 {
                    break;
                }
                let d = src[i..].chars().next().unwrap();
                if !is_ident_cont(d) {
                    break;
                }
                i += d.len_utf8();
            }
            kind = TokKind::Ident;
        } else if other_white_space(ch) {
            // (Rust's other white space characters: vertical tab, next line, the direction marks, line / paragraph
            // separators)
            i += ch.len_utf8();
            continue;
        } else {
            return Err(format!("{tline}:{}: unexpected character {ch:?}", col + 1));
        }
        let joint = kind == TokKind::Punct && i < b.len() && is_punct_byte(b[i]);
        out.push(Tok { kind: kind, text: T::from(&src[start..i]), joint: joint, line: tline, col: col, lo: start as u32 });
    }
    // (`r#foo` is the name `foo`: only a keyword's raw form, `r#struct`, stays marked as one. Afterwards, so that the
    // other tokens take no test for it)
    if !raws.is_empty() {
        unraw(&mut out, &raws);
    }
    Ok(out)
}

/// The raw identifiers at `raws` (token indices) without their `r#`, but a keyword's (raw_kept)
#[cold]
#[inline(never)]
fn unraw<T: From<String> + std::ops::Deref<Target = str>>(out: &mut [Tok<T>], raws: &[usize]) {
    for &k in raws {
        if let Some(t) = out.get_mut(k) {
            if let Some(n) = t.text.strip_prefix("r#").filter(|n| !raw_kept(n)) {
                t.text = n.to_string().into();
                t.joint = true;
            }
        }
    }
}

/// A raw identifier's name that keeps its `r#`: a keyword of any edition, reserved or weak (`r#struct`, `r#async`,
/// `r#union`), which would read as the keyword without it
fn raw_kept(n: &str) -> bool {
    reserved_kw(n, true) || unused_kw(n) || matches!(n, "async" | "await" | "dyn" | "try" | "gen" | "union" | "macro_rules" | "default" | "auto" | "raw" | "safe")
}

/// The parser's spelling for a binding named in a format string.
pub fn fmt_capture_ident(name: &str) -> std::borrow::Cow<'_, str> {
    if !matches!(name, "self" | "super" | "Self" | "crate" | "_")
        && (reserved_kw(name, true) || unused_kw(name))
    {
        format!("r#{name}").into()
    } else {
        name.into()
    }
}

/// The name after `r#` at src[i..] when it is one no raw identifier can be, `r#self` / `r#_`
#[cold]
#[inline(never)]
fn reserved_raw(src: &str, i: usize) -> Option<&str> {
    let n = src[i..].bytes().take_while(|c| c.is_ascii_alphanumeric() || *c == b'_').count();
    let w = &src[i..i + n];
    matches!(w, "self" | "super" | "crate" | "Self" | "_").then_some(w)
}

/// A raw lifetime `'r#a` (src[start..end]) as the token `'a`, marked `joint` (which a lifetime has no other use for):
/// `'r#break` is a name where a label goes, `'break` a keyword
#[cold]
#[inline(never)]
fn raw_lifetime<T: From<String>>(out: &mut Vec<Tok<T>>, src: &str, start: usize, end: usize, line: u32, col: u32) {
    let text = format!("'{}", &src[start + 3..end]);
    out.push(Tok { kind: TokKind::Lifetime, text: text.into(), joint: true, line, col, lo: start as u32 });
}

/// Rust's white space characters other than ASCII (and the vertical tab / form feed)
#[cold]
#[inline(never)]
fn other_white_space(ch: char) -> bool {
    matches!(ch, '\u{b}' | '\u{c}' | '\u{85}' | '\u{200e}' | '\u{200f}' | '\u{2028}' | '\u{2029}')
}

/// Whether it is a punctuation character (`+-*/%^!&|=<>@.,;:#$?~\`)
fn is_punct_byte(c: u8) -> bool {
    matches!(c, b'+' | b'-' | b'*' | b'/' | b'%' | b'^' | b'!' | b'&' | b'|' | b'=' | b'<' | b'>' | b'@' | b'.' | b',' | b';' | b':' | b'#' | b'$' | b'?' | b'~' | b'\\')
}

fn raw_follows(b: &[u8], mut i: usize) -> bool {
    while i < b.len() && b[i] == b'#' {
        i += 1;
    }
    i < b.len() && b[i] == b'"'
}

fn skip_suffix(src: &str, mut i: usize) -> usize {
    let b = src.as_bytes();
    if i < b.len() && (b[i] == b'_' || b[i].is_ascii_alphabetic()) {
        while i < b.len() && (b[i] == b'_' || b[i].is_ascii_alphanumeric()) {
            i += 1;
        }
    }
    i
}

// ---------------------------------------------------------------- Syntax tree

/// A position in the source (lines are 1-based, columns are 0-based char counts: same as proc_macro2)
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Pos {
    pub line: u32,
    pub col: u32,
}

impl std::fmt::Debug for Pos {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.line, self.col)
    }
}

/// An expression's position: start is the start of the expression (syn's `e.span()`), at is a per-expression position (the method name, `[`, the operator, the opening bracket of a macro's arguments)
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: Pos,
    pub at: Pos,
}

impl std::fmt::Debug for Span {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "@{:?}/{:?}", self.start, self.at)
    }
}

#[derive(Clone)]
pub struct Path {
    pub global: bool,
    /// The expansion context of a call that uses this path as its callee.
    pub call_origin: Option<crate::macro_spans::CallOrigin>,
    pub segs: Vec<Seg>,
    /// The source position of the start of the path (for error locations)
    pub pos: Pos,
}

impl std::fmt::Debug for Path {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.call_origin {
            Some(origin) => f.debug_struct("Path")
                .field("global", &self.global)
                .field("call_origin", &origin)
                .field("segs", &self.segs)
                .field("pos", &self.pos)
                .finish(),
            None => f.debug_struct("Path")
                .field("global", &self.global)
                .field("segs", &self.segs)
                .field("pos", &self.pos)
                .finish(),
        }
    }
}

impl Path {
    pub fn literal_macro_name(&self) -> Option<&str> {
        let name = match self.segs.as_slice() {
            [name] if !self.global => name,
            [root, name] if matches!(root.name.as_str(), "core" | "std") && root.args.is_empty() => name,
            _ => return None,
        };
        (name.args.is_empty() && matches!(name.name.as_str(), "concat" | "stringify")).then_some(name.name.as_str())
    }
}

#[derive(Clone, Debug)]
pub struct Seg {
    pub name: String,
    pub args: Vec<GArg>,
    /// Arguments of the form `Fn(A, B) -> C`
    pub fn_args: Option<(Vec<Ty>, Option<Box<Ty>>)>,
    /// The text of this segment's tokens (spaced the same as proc_macro2's display: `Iterator < Item = u32 >`)
    pub text: String,
}

#[derive(Clone, Debug)]
pub enum GArg {
    Ty(Ty),
    Lifetime(String),
    Bind(String, Ty),
    Const(Expr),
}

/// `let a: [i32; _] = [1, 2, 3];`, `let r: &[u8; _] = &[0; 4];`: an array length `_` in a let's annotation, which
/// rustc infers, given by the initializer's array expression (its elements' count, a repeat's count). Another
/// initializer leaves the `_` ("cannot find constant `_`")
fn fill_array_len_holes(t: &mut Ty, init: &Expr) {
    let hole = |n: &Expr| matches!(n, Expr::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "_");
    let mut init = init;
    while let Expr::Paren(x) = init {
        init = x;
    }
    match (t, init) {
        (Ty::Array(el, n), Expr::Array(es)) => {
            if hole(n) {
                **n = Expr::Lit(es.len().to_string(), expr_pos(init));
            }
            if let Some(first) = es.first() {
                fill_array_len_holes(el, first);
            }
        }
        (Ty::Array(el, n), Expr::Repeat(x, count)) => {
            if hole(n) {
                **n = (**count).clone();
            }
            fill_array_len_holes(el, x);
        }
        (Ty::Ref(_, _, inner), Expr::Ref(_, x)) => fill_array_len_holes(inner, x),
        _ => {}
    }
}

#[derive(Clone, Debug)]
pub enum Ty {
    Path(Option<Box<Ty>>, Path),
    Ref(Option<String>, bool, Box<Ty>),
    Ptr(bool, Box<Ty>),
    Slice(Box<Ty>),
    Array(Box<Ty>, Box<Expr>),
    Tuple(Vec<Ty>),
    Fn(Vec<Ty>, Box<Ty>, crate::types::FnQualifiers),
    Impl(Vec<Bound>),
    Dyn(Vec<Bound>),
    Never,
    Infer,
    Macro(String),
}

#[derive(Clone, Debug)]
pub enum Bound {
    Trait(bool, Path),
    Lifetime(String),
}

/// FnSig::quals' mark of a C variadic fn, `fn printf(f: *const u8, ...)`
pub const VARIADIC: &str = "...";

/// FnSig::quals' mark of a result that binds an associated type to an `impl Trait` (`-> impl Tr<Assoc = impl Sized>`)
pub const RET_BINDING_IMPL: &str = "#ret_binding_impl";

/// FnSig::quals' mark of a result written `impl Future<Output = T>` (kept as `__AsyncFut<T>`) whose bounds capture no
/// lifetime before edition 2024 (regions::captures_no_lifetime_nested): its hidden type may hold no borrow of a
/// parameter (E0700)
pub const OPAQUE_FUTURE: &str = "#opaque_future";

/// the initializer text of a `static X: T;` declared in an extern block
pub const EXTERN_STATIC: &str = "__exr_extern_static";
/// the initializer text Program keeps for such a static: this, then its line in the extern block, a space and the symbol
pub const EXTERN_STATIC_SYM: &str = "\u{1}extern ";

/// An extern static's (line in its extern block, symbol), from the initializer text Program keeps
pub fn extern_static(expr: &str) -> Option<(usize, &str)> {
    let (l, sym) = expr.strip_prefix(EXTERN_STATIC_SYM)?.split_once(' ')?;
    Some((l.parse().ok()?, sym))
}

#[derive(Clone, Debug)]
pub enum Pat {
    Wild,
    Rest,
    Ident(bool, bool, String, Option<Box<Pat>>),
    Lit(Box<Expr>),
    Range(Option<Box<Expr>>, Option<Box<Expr>>, bool),
    Tuple(Vec<Pat>),
    TupleStruct(Path, Vec<Pat>),
    Struct(Path, Vec<(String, Pat)>, bool),
    Path(Path),
    Ref(bool, Box<Pat>),
    /// (the alternatives, and where each starts)
    Or(Vec<Pat>, Vec<Pos>),
    Slice(Vec<Pat>),
    Macro(String),
}

/// The text of an opaque macro group and the origins of tokens reproduced in it.
#[derive(Clone)]
pub struct MacroArguments {
    pub text: String,
    pub spans: Option<Box<crate::macro_spans::MacroSpans>>,
}

impl MacroArguments {
    /// Embed an unchanged fragment of the group in synthesized macro arguments.
    pub fn rewrap(&self, start: usize, end: usize, before: &str, after: &str) -> Self {
        let text = format!("{before}{}{after}", &self.text[start..end]);
        let spans = self.spans.as_deref().map(|source| {
            let mut mapped = source.reconstructed(0, Vec::new());
            mapped.copy_into_tail(before.len(), source, start, end - start);
            Box::new(mapped)
        });
        Self { text, spans }
    }
}

impl From<String> for MacroArguments {
    fn from(text: String) -> Self {
        Self { text, spans: None }
    }
}

impl std::ops::Deref for MacroArguments {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}

impl std::fmt::Display for MacroArguments {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl std::fmt::Debug for MacroArguments {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&self.text, f)
    }
}

#[derive(Clone, Debug)]
pub enum Expr {
    Lit(String, Pos),
    Path(Option<Box<Ty>>, Path),
    Unary(String, Box<Expr>, Span),
    Binary(String, Box<Expr>, Box<Expr>, Span),
    Assign(Box<Expr>, Box<Expr>, Span),
    AssignOp(String, Box<Expr>, Box<Expr>, Span),
    Call(Box<Expr>, Vec<Expr>),
    MethodCall(Box<Expr>, String, Vec<GArg>, Vec<Expr>, Span),
    Field(Box<Expr>, String, Span),
    Index(Box<Expr>, Box<Expr>, Span),
    Range(Option<Box<Expr>>, Option<Box<Expr>>, bool),
    Ref(bool, Box<Expr>),
    RawRef(bool, Box<Expr>),
    Cast(Box<Expr>, Box<Ty>),
    Block(Option<String>, bool, Block),
    Const(Block),
    If(Box<Expr>, Block, Option<Box<Expr>>),
    Let(Box<Pat>, Box<Expr>),
    Match(Box<Expr>, Vec<Arm>),
    While(Option<String>, Box<Expr>, Block),
    Loop(Option<String>, Block),
    For(Option<String>, Box<Pat>, Box<Expr>, Block),
    /// (the last field: where its label is, else where the keyword is)
    Break(Option<String>, Option<Box<Expr>>, Pos),
    Continue(Option<String>, Pos),
    /// (the last field: where the keyword is)
    Return(Option<Box<Expr>>, Pos),
    /// (the last field: where the closure starts)
    Closure(bool, Vec<(Pat, Option<Ty>)>, Option<Box<Ty>>, Box<Expr>, Pos),
    Tuple(Vec<Expr>),
    Array(Vec<Expr>),
    Repeat(Box<Expr>, Box<Expr>),
    Struct(Path, Vec<(String, Expr)>, Option<Box<Expr>>),
    /// A trailing `..` with no base expression, as in a struct assignee.
    StructRest(Pos),
    Macro(Path, MacroArguments, Span),
    Try(Box<Expr>),
    Paren(Box<Expr>),
}

#[derive(Clone, Debug)]
pub struct Arm {
    pub pat: Pat,
    /// where the pattern starts
    pub pos: Pos,
    pub guard: Option<Expr>,
    pub body: Expr,
}

/// Where an expression starts, when it or its first part has a position (else none): for an error the syntax crate
/// finds in it, an array length's or a discriminant's (typeck's expr_start for what it lowers)
pub fn expr_pos(e: &Expr) -> Pos {
    let first = |s: &Span, x: &Expr| if s.start.line != 0 { s.start } else { expr_pos(x) };
    match e {
        Expr::Lit(_, p) | Expr::Break(_, _, p) | Expr::Continue(_, p) | Expr::Closure(.., p) | Expr::Return(_, p) | Expr::StructRest(p) => *p,
        Expr::Path(_, pa) | Expr::Struct(pa, ..) => pa.pos,
        Expr::Unary(_, x, s) | Expr::Binary(_, x, _, s) | Expr::AssignOp(_, x, _, s) | Expr::MethodCall(x, _, _, _, s) | Expr::Index(x, _, s) | Expr::Field(x, _, s) => first(s, x),
        Expr::Macro(_, _, s) => s.start,
        Expr::Call(x, _) | Expr::Cast(x, _) | Expr::Try(x) | Expr::Paren(x) | Expr::Assign(x, _, _) | Expr::Ref(_, x) | Expr::RawRef(_, x) | Expr::Repeat(x, _) => expr_pos(x),
        Expr::Let(_, x) | Expr::Match(x, _) | Expr::If(x, ..) | Expr::While(_, x, _) | Expr::For(_, _, x, _) | Expr::Range(Some(x), ..) => expr_pos(x),
        Expr::Tuple(xs) | Expr::Array(xs) => xs.first().map(expr_pos).unwrap_or_default(),
        // (a block's: its first statement's)
        Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b) => match b.stmts.first() {
            Some(Stmt::Let(.., p)) => *p,
            Some(Stmt::Expr(x, _)) => Some(expr_pos(x)).filter(|p| p.line != 0).or_else(|| b.spos.get(0)).unwrap_or_default(),
            _ => b.spos.get(0).unwrap_or_default(),
        },
        _ => Pos::default(),
    }
}

/// Find a path in a const default outside scopes that can introduce shadowing bindings.
fn const_default_path(expr: &Expr, matches: &impl Fn(&Path, bool) -> bool) -> Option<Pos> {
    let walk = |expr| const_default_path(expr, matches);
    let path_pos = |path: &Path, type_head| {
        (!path.global && !path.segs.is_empty() && matches(path, type_head)).then_some(path.pos)
    };
    match expr {
        Expr::Path(None, path) => path_pos(path, path.segs.len() > 1),
        Expr::Struct(path, fields, rest) => path_pos(path, true)
            .or_else(|| fields.iter().find_map(|(_, value)| walk(value)))
            .or_else(|| rest.as_deref().and_then(walk)),
        Expr::Call(f, args) | Expr::MethodCall(f, _, _, args, _) => walk(f).or_else(|| args.iter().find_map(walk)),
        Expr::Ref(_, value) | Expr::RawRef(_, value) | Expr::Unary(_, value, _) | Expr::Paren(value)
        | Expr::Cast(value, _) | Expr::Field(value, _, _) | Expr::Try(value) => walk(value),
        Expr::Binary(_, lhs, rhs, _) | Expr::Index(lhs, rhs, _) | Expr::Repeat(lhs, rhs) => {
            walk(lhs).or_else(|| walk(rhs))
        }
        Expr::Tuple(items) | Expr::Array(items) => items.iter().find_map(walk),
        Expr::Block(_, _, block) | Expr::Const(block) if block.stmts.iter().all(|s| matches!(s, Stmt::Expr(..))) => {
            block.stmts.iter().find_map(|stmt| match stmt {
                Stmt::Expr(value, _) => walk(value),
                _ => None,
            })
        }
        _ => None,
    }
}

/// An error at e (`line:col: msg`, the line in the item's own text, which the caller places), or with no position
/// when e has none
/// A closure trait's segment under a binder of its own (`for<'b> Fn(&'b u8) -> &'b u8`) with the binder's lifetimes
/// erased (`Fn(&u8) -> &u8`), where lifetime elision gives the same signature: each of them is the lifetime of one
/// reference among the parameters, those of no two, and the result's references name one of them only when the
/// parameters have one lifetime in all. Unchanged otherwise (one of them in a path's arguments, a nested fn type ..)
fn erase_elidable_binder(seg: &mut Seg, lts: &[String]) {
    #[derive(Default)]
    struct Lts {
        named: Vec<String>,
        elided: usize,
        // (a lifetime not of a reference, or a type whose lifetimes this does not read)
        opaque: bool,
    }
    fn walk(t: &Ty, o: &mut Lts, depth: u32) {
        if depth > 16 {
            o.opaque = true;
            return;
        }
        match t {
            Ty::Ref(l, _, i) => {
                match l {
                    Some(l) => o.named.push(l.clone()),
                    None => o.elided += 1,
                }
                walk(i, o, depth + 1);
            }
            Ty::Ptr(_, i) | Ty::Slice(i) => walk(i, o, depth + 1),
            Ty::Array(i, _) => walk(i, o, depth + 1),
            Ty::Tuple(ts) => ts.iter().for_each(|t| walk(t, o, depth + 1)),
            Ty::Path(None, p) => {
                for sg in &p.segs {
                    if sg.fn_args.is_some() {
                        o.opaque = true;
                    }
                    for a in &sg.args {
                        match a {
                            GArg::Ty(a) | GArg::Bind(_, a) => walk(a, o, depth + 1),
                            GArg::Lifetime(_) => o.opaque = true,
                            GArg::Const(_) => {}
                        }
                    }
                }
            }
            Ty::Never | Ty::Infer => {}
            _ => o.opaque = true,
        }
    }
    let Some((ps, r)) = seg.fn_args.as_ref() else { return };
    if lts.is_empty() || !seg.args.is_empty() {
        return;
    }
    let mut inp = Lts::default();
    ps.iter().for_each(|t| walk(t, &mut inp, 0));
    let mut out = Lts::default();
    if let Some(r) = r {
        walk(r, &mut out, 0);
    }
    if inp.opaque || out.opaque {
        return;
    }
    let bound = |l: &String| lts.contains(l);
    // (each binder lifetime the lifetime of one parameter reference: elision gives each its own)
    for l in lts {
        if inp.named.iter().filter(|x| *x == l).count() != 1 {
            return;
        }
    }
    // (the result's: elision ties them to the parameters' one lifetime, so only where there is one)
    if out.named.iter().any(bound) {
        if inp.named.len() + inp.elided != 1 || out.named.iter().any(|l| !bound(l)) || out.elided > 0 {
            return;
        }
    } else if out.elided > 0 && inp.named.len() + inp.elided == 1 {
        // (`for<'a> Fn(&'a u8) -> &u8` is already elision's)
    }
    fn clear(t: &mut Ty, lts: &[String]) {
        match t {
            Ty::Ref(l, _, i) => {
                if l.as_ref().is_some_and(|x| lts.contains(x)) {
                    *l = None;
                }
                clear(i, lts);
            }
            Ty::Ptr(_, i) | Ty::Slice(i) | Ty::Array(i, _) => clear(i, lts),
            Ty::Tuple(ts) => ts.iter_mut().for_each(|t| clear(t, lts)),
            Ty::Path(None, p) => {
                for sg in &mut p.segs {
                    for a in &mut sg.args {
                        if let GArg::Ty(a) | GArg::Bind(_, a) = a {
                            clear(a, lts);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    // (the text, as display spaces it: `Fn(& 'b u8)` loses `'b `)
    let mut text = seg.text.clone();
    for l in lts {
        let mut outs = String::with_capacity(text.len());
        let mut rest = text.as_str();
        while let Some(i) = rest.find(l.as_str()) {
            let after = &rest[i + l.len()..];
            let boundary = !after.starts_with(|c: char| c.is_alphanumeric() || c == '_');
            let before = rest[..i].trim_end();
            if boundary && before.ends_with('&') {
                outs.push_str(&rest[..i]);
                rest = after.strip_prefix(' ').unwrap_or(after);
            } else {
                outs.push_str(&rest[..i + l.len()]);
                rest = after;
            }
        }
        outs.push_str(rest);
        text = outs;
    }
    if lts.iter().any(|l| text.contains(&format!("{l} ")) || text.contains(&format!("{l})")) || text.contains(&format!("{l},")) || text.ends_with(l.as_str())) {
        return;
    }
    if let Some((ps, r)) = seg.fn_args.as_mut() {
        ps.iter_mut().for_each(|t| clear(t, lts));
        if let Some(r) = r {
            clear(r, lts);
        }
    }
    seg.text = text;
}

/// where_clause's E0261 of a predicate whose type (tokens ty) declares lifetimes in a binder of its own (`dyn
/// for<'a> ..`, `for<'a> fn(..)`) that its bounds (tokens bs) use outside any binder that declares them: neither the
/// predicate's (`binder`), the item's (g), nor one within the bounds (`: for<'a> Tr<'a>`)
fn binder_scope_error(ty: &[ParseTok<'_>], bs: &[ParseTok<'_>], binder: &[GArg], g: &Generics) -> Option<String> {
    let is_lt = |t: &ParseTok<'_>| t.text.len() > 1 && t.text.starts_with('\'') && !t.text.ends_with('\'');
    let binders_in = |ts: &[ParseTok<'_>]| -> Vec<String> {
        let mut out = vec![];
        for (k, t) in ts.iter().enumerate() {
            if t.text == "for" && ts.get(k + 1).is_some_and(|x| x.text == "<") {
                out.extend(ts[k + 2..].iter().take_while(|x| x.text != ">").filter(|x| is_lt(x)).map(|x| x.text.to_string()));
            }
        }
        out
    };
    let nested = binders_in(ty);
    if nested.is_empty() {
        return None;
    }
    let own = binders_in(bs);
    let declared = |l: &str| {
        l == "'static"
            || l == "'_"
            || own.iter().any(|x| x == l)
            || binder.iter().any(|a| matches!(a, GArg::Lifetime(x) if x == l))
            || g.params.iter().any(|p| matches!(p, GParam::Lifetime(x) if x == l))
    };
    let t = bs.iter().find(|t| is_lt(t) && nested.iter().any(|n| n == &*t.text) && !declared(&t.text))?;
    Some(format!("{}:{}: use of undeclared lifetime name `{}` (E0261)", t.line, t.col + 1, t.text))
}

pub fn err_at_expr(e: &Expr, msg: &str) -> String {
    match expr_pos(e) {
        p if p.line != 0 => format!("{}:{}: {msg}", p.line, p.col + 1),
        _ => msg.to_string(),
    }
}

/// Where a pattern starts, when it has a path or holds one (else no position)
pub fn pat_pos(p: &Pat) -> Pos {
    match p {
        Pat::Path(pa) | Pat::TupleStruct(pa, _) | Pat::Struct(pa, _, _) => pa.pos,
        Pat::Ref(_, i) => pat_pos(i),
        Pat::Tuple(ps) | Pat::Or(ps, _) | Pat::Slice(ps) => ps.iter().map(pat_pos).find(|q| q.line != 0).unwrap_or_default(),
        _ => Pos::default(),
    }
}

/// `while c { b }`. One whose condition chains a `let` with `&&` (edition 2024's `while let [d, b':', ..] = r && d
/// .is_ascii_alphabetic() { .. }`, zip's path.rs) is `loop { if c { b } else { break } }`, whose `if` reads the chain
fn while_expr(label: Option<String>, c: Expr, b: Block) -> Expr {
    fn let_chain(e: &Expr) -> bool {
        matches!(e, Expr::Binary(op, l, r, _) if op == "&&"
            && [l, r].iter().any(|x| matches!(&***x, Expr::Let(..)) || let_chain(x)))
    }
    if !let_chain(&c) {
        return Expr::While(label, Box::new(c), b);
    }
    let at = expr_pos(&c);
    let edition = b.spos.edition();
    let stop = Block { stmts: vec![Stmt::Expr(Expr::Break(None, None, at), true)], spos: Spos::with_edition(vec![], edition) };
    let test = Expr::If(Box::new(c), b, Some(Box::new(Expr::Block(None, false, stop))));
    Expr::Loop(label, Block { stmts: vec![Stmt::Expr(test, false)], spos: Spos::while_chain(edition) })
}

#[derive(Clone, Debug)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    /// Positions of statements that have no span of their own. For an empty `else` block, index zero holds
    /// the position of the opening brace. For an empty loop it holds the keyword.
    pub spos: Spos,
}

/// Source information for a block's statements, stored behind one pointer to keep expressions small.
#[derive(Clone, Debug, Default)]
pub struct Spos(Option<Box<BlockSource>>);

#[derive(Clone, Debug)]
enum BlockSource {
    Positions { entries: Vec<(u32, Pos)>, edition: Option<u16> },
    Assignment(usize),
    /// The `loop` of a `while` whose condition chains a `let` (while_expr), and its edition
    WhileChain(Option<u16>),
    // Retain tokens of complex anonymous constants that have to cross
    // the item-summary boundary before their names can be resolved.
    ArrayLength(Box<(Vec<(u32, Pos)>, Option<u16>, String)>),
    // A reference pattern or expression has no span on the & itself.
    ForHeader { body: Spos, pattern: Pos, iterator: Pos },
}

impl Spos {
    pub fn of(v: Vec<(u32, Pos)>) -> Spos {
        Spos::with_edition(v, None)
    }
    pub fn with_edition(entries: Vec<(u32, Pos)>, edition: Option<u16>) -> Spos {
        Spos((!entries.is_empty() || edition.is_some()).then(|| Box::new(BlockSource::Positions { entries, edition })))
    }
    pub(crate) fn length_text(&self) -> Option<&str> {
        match self.0.as_deref() {
            Some(BlockSource::ArrayLength(length)) => Some(&length.2),
            _ => None,
        }
    }
    pub fn for_header(&self) -> Option<(Pos, Pos)> {
        match self.0.as_deref()? {
            BlockSource::ForHeader { pattern, iterator, .. } => Some((*pattern, *iterator)),
            _ => None,
        }
    }
    pub fn edition(&self) -> Option<u16> {
        match self.0.as_deref() {
            Some(BlockSource::ForHeader { body, .. }) => body.edition(),
            Some(BlockSource::ArrayLength(length)) => length.1,
            Some(BlockSource::Positions { edition, .. } | BlockSource::WhileChain(edition)) => *edition,
            _ => None,
        }
    }
    /// The body of while_expr's `loop` for a `while` whose condition chains a `let`
    pub fn while_chain(edition: Option<u16>) -> Spos {
        Spos(Some(Box::new(BlockSource::WhileChain(edition))))
    }
    pub fn is_while_chain(&self) -> bool {
        matches!(self.0.as_deref(), Some(BlockSource::WhileChain(_)))
    }
    pub fn assignment(index: usize) -> Spos {
        Spos(Some(Box::new(BlockSource::Assignment(index))))
    }
    pub(crate) fn assignment_index(&self) -> Option<usize> {
        match self.0.as_deref() {
            Some(BlockSource::Assignment(index)) => Some(*index),
            _ => None,
        }
    }
    pub fn is_assignment(&self, index: usize) -> bool {
        self.assignment_index() == Some(index)
    }
    pub fn entries(&self) -> &[(u32, Pos)] {
        match self.0.as_deref() {
            Some(BlockSource::ForHeader { body, .. }) => body.entries(),
            Some(BlockSource::ArrayLength(length)) => &length.0,
            Some(BlockSource::Positions { entries, .. }) => entries,
            _ => &[],
        }
    }
    /// The start of statement i, if kept
    pub fn get(&self, i: usize) -> Option<Pos> {
        self.entries().iter().find(|e| e.0 as usize == i).map(|e| e.1)
    }
    /// The same starts for the statements moved by `by` (`from` and on: the ones before are dropped)
    pub fn shifted(&self, from: usize, by: isize) -> Spos {
        match self.0.as_deref() {
            Some(BlockSource::Assignment(i)) => {
                return i.checked_add_signed(by).filter(|_| *i >= from).map_or_else(Spos::default, Spos::assignment);
            }
            Some(BlockSource::WhileChain(edition)) => return Spos::with_edition(vec![], *edition),
            _ => {}
        }
        let entries = self.entries().iter().filter(|e| e.0 as usize >= from).map(|&(i, p)| ((i as isize + by) as u32, p)).collect();
        Spos::with_edition(entries, self.edition())
    }
}

/// The suffix of a number literal that is not a numeric type (`123X1a3`: `X1a3`; `0XYZ`: `XYZ`, an uppercase base
/// prefix being no prefix), or None (not a number, or a valid suffix)
pub fn bad_num_suffix(text: &str) -> Option<&str> {
    let b = text.as_bytes();
    if !b.first().is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    // (digits, then letters only at the end: `0u32` / `1_000usize`, the common suffixed literal, decided by its tail)
    let k = b.iter().position(|c| c.is_ascii_alphabetic()).unwrap_or(b.len());
    if k == b.len() {
        return None;
    }
    if b[..k].iter().all(|c| c.is_ascii_digit() || *c == b'_') && b[k] != b'e' && b[k] != b'E' && !(k == 1 && b[0] == b'0') {
        let sfx = &text[k..];
        let ok = matches!(sfx, "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "f16" | "f32" | "f64" | "f128");
        return (!ok).then_some(sfx);
    }
    let (mut i, digit): (usize, fn(u8) -> bool) = match text.get(..2) {
        Some("0x") => (2, |c| c.is_ascii_hexdigit() || c == b'_'),
        Some("0o") => (2, |c| (b'0'..=b'7').contains(&c) || c == b'_'),
        Some("0b") => (2, |c| c == b'0' || c == b'1' || c == b'_'),
        _ => (0, |c| c.is_ascii_digit() || c == b'_'),
    };
    let dec = i == 0;
    while i < b.len() && digit(b[i]) {
        i += 1;
    }
    if dec {
        if i < b.len() && b[i] == b'.' {
            i += 1;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
                i += 1;
            }
        }
        if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
            let mut j = i + 1;
            if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
                j += 1;
            }
            // (`1e_2`: underscores before the exponent's first digit)
            while j < b.len() && b[j] == b'_' {
                j += 1;
            }
            if j < b.len() && b[j].is_ascii_digit() {
                i = j;
                while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
                    i += 1;
                }
            }
        }
    }
    let sfx = &text[i..];
    let ok = matches!(sfx, "" | "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "f16" | "f32" | "f64" | "f128");
    (!ok).then_some(sfx)
}

/// `(a, b) = e;` / `[a, _] = e;` (destructuring assignment): `{ let (t0, t1) = e; a = t0; b = t1; }` (the right side
/// first, then the places in order).
fn destructure_assign(l: &Expr, r: &Expr, at: Pos, eq: Pos, struct_rests: &mut Vec<Pos>) -> R<Expr> {
    fn error(e: &Expr, fallback: Pos, msg: &str) -> String {
        let pos = expr_pos(e);
        let pos = if pos.line == 0 { fallback } else { pos };
        format!("{}:{}: {msg}", pos.line, pos.col + 1)
    }

    fn elements(
        values: &[Expr], kind: &str, n: &mut usize, assigns: &mut Vec<(Expr, String)>, at: Pos, eq: Pos,
        struct_rests: &mut Vec<Pos>,
    ) -> R<Vec<Pat>> {
        if values.iter().filter(|value| matches!(value, Expr::Range(None, None, false))).count() > 1 {
            return Err(format!("{}:{}: `..` can only be used once per {kind} pattern", at.line, at.col + 1));
        }
        values.iter().map(|value| pat(value, n, assigns, at, eq, struct_rests)).collect()
    }

    fn pat(
        l: &Expr, n: &mut usize, assigns: &mut Vec<(Expr, String)>, at: Pos, eq: Pos, struct_rests: &mut Vec<Pos>,
    ) -> R<Pat> {
        Ok(match l {
            Expr::Tuple(values) => Pat::Tuple(elements(values, "tuple", n, assigns, at, eq, struct_rests)?),
            Expr::Array(values) => Pat::Slice(elements(values, "slice", n, assigns, at, eq, struct_rests)?),
            Expr::Call(callee, args) => {
                let Expr::Path(None, path) = &**callee else {
                    return Err(format!("{}:{}: invalid left-hand side of assignment (E0070)", eq.line, eq.col + 1));
                };
                Pat::TupleStruct(path.clone(), elements(args, "tuple struct", n, assigns, at, eq, struct_rests)?)
            }
            Expr::Struct(path, fields, base) => {
                let rest = match base.as_deref() {
                    Some(Expr::StructRest(pos)) => {
                        struct_rests.retain(|pending| pending != pos);
                        true
                    }
                    Some(_) => return Err(error(l, at, "functional record updates are not allowed in destructuring assignments")),
                    None => false,
                };
                let fields = fields.iter().map(|(name, value)| Ok((name.clone(), pat(value, n, assigns, at, eq, struct_rests)?)))
                    .collect::<R<Vec<_>>>()?;
                Pat::Struct(path.clone(), fields, rest)
            }
            Expr::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "_" => Pat::Wild,
            Expr::Range(None, None, false) => Pat::Rest,
            Expr::Range(..) => return Err(format!("{}:{}: invalid left-hand side of assignment (E0070)", eq.line, eq.col + 1)),
            Expr::Paren(x) if matches!(&**x, Expr::Range(None, None, false)) => Pat::Tuple(vec![Pat::Rest]),
            Expr::Paren(x) => return pat(x, n, assigns, at, eq, struct_rests),
            e => {
                let t = format!("__exr_da{}_{}", at.line, *n);
                *n += 1;
                assigns.push((e.clone(), t.clone()));
                Pat::Ident(false, false, t, None)
            }
        })
    }

    let mut n = 0;
    let mut assigns = vec![];
    let p = pat(l, &mut n, &mut assigns, at, eq, struct_rests)?;
    let mut stmts = vec![Stmt::Let(p, None, Some(r.clone()), None, at)];
    for (place, t) in assigns {
        let v = Expr::Path(None, Path { call_origin: None, global: false, segs: vec![Seg { name: t.clone(), args: Vec::new(), fn_args: None, text: t }], pos: at });
        stmts.push(Stmt::Expr(Expr::Assign(Box::new(place), Box::new(v), Span { start: at, at: eq }), true));
    }
    Ok(Expr::Block(None, false, Block { stmts, spos: Spos::assignment(0) }))
}

#[derive(Clone, Debug)]
pub enum Stmt {
    /// (the last field: where `let` starts)
    Let(Pat, Option<Ty>, Option<Expr>, Option<Block>, Pos),
    Expr(Expr, bool),
    // Nested items are uncommon. Keep their signatures out of every
    // statement slot, including expressions and ordinary let bindings.
    Item(Box<Item>),
}

#[derive(Clone, Debug, Default)]
pub struct Generics {
    pub params: Vec<GParam>,
    pub preds: Vec<(Ty, Vec<Bound>)>,
    /// Original subject tokens of compound predicates. Ty discards array lengths in
    /// its display and collapses distinct foreign calling conventions during parsing.
    pub predicate_subjects: Vec<(usize, String, bool)>,
}

#[derive(Clone, Debug)]
pub enum GParam {
    Lifetime(String),
    Ty(String, Vec<Bound>, Option<Ty>),
    /// (and its default, `const N: usize = 4`)
    Const(String, Ty, Option<Box<Expr>>),
}

#[derive(Clone, Debug)]
pub struct FnSig {
    pub name: String,
    pub generics: Generics,
    /// How self is taken ("self" / "&self" / "&mut self" / "mut self")
    pub recv: Option<String>,
    /// The type of self (`&self` → `&Self`, `self: Box<Self>` → `Box<Self>`)
    pub recv_ty: Option<Ty>,
    pub params: Vec<(Pat, Ty)>,
    pub ret: Option<Ty>,
    pub quals: Vec<String>,
}

#[derive(Clone, Debug)]
pub enum Fields {
    Unit,
    Tuple(Vec<Ty>),
    Named(Vec<(String, Ty)>),
}

/// The names in `#[derive(A, B)]` (only single-identifier ones)
/// (also as std's prelude writes it, `#[::core::prelude::v1::derive(::core::clone::Clone, ::core::marker::Copy)]`, as
/// libc 0.2's `s!` does: a std trait by its path is its name)
pub(crate) fn derive_names(attrs: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for a in attrs {
        let c: String = a.chars().filter(|c| !c.is_whitespace()).collect();
        let Some(rest) = c.strip_prefix("#[") else { continue };
        let rest = rest.strip_prefix("::").unwrap_or(rest);
        let rest = ["core::prelude::v1::", "std::prelude::v1::"].iter().find_map(|p| rest.strip_prefix(p)).unwrap_or(rest);
        let Some(inner) = rest.strip_prefix("derive(").and_then(|x| x.strip_suffix(")]")) else { continue };
        for part in inner.split(',') {
            let p = part.strip_prefix("::").unwrap_or(part);
            let std_path = ["core::", "std::", "alloc::"].iter().any(|r| p.starts_with(r));
            let name = if std_path { p.rsplit("::").next().unwrap_or(p) } else { p };
            if !name.is_empty() && name.chars().all(|ch| ch == '_' || ch.is_alphanumeric()) {
                out.push(name.to_string());
            }
        }
    }
    out
}

#[derive(Clone, Debug)]
pub struct Item {
    pub attrs: Vec<String>,
    pub vis: bool,
    pub kind: ItemKind,
    pub line: u32,
    pub col: u32,
    /// The token text of a const / static's initializer expression (spaced the same as proc_macro2's display)
    pub init_text: String,
    /// Index of the unit variant selected by derive(Default).
    pub enum_default: Option<usize>,
    /// Indices of variants declared with #[non_exhaustive].
    pub open_variants: Vec<u64>,
}

#[derive(Clone, Debug)]
pub enum ItemKind {
    Fn(FnSig, Option<Block>),
    Struct(String, Generics, Fields),
    Enum(String, Generics, Vec<(String, Fields, Option<Expr>)>),
    Union(String, Generics, Fields),
    Impl(Generics, Option<(bool, Path)>, Ty, Vec<Item>),
    Trait(String, Generics, Vec<Bound>, Vec<Item>),
    Use(String),
    Const(String, Option<Ty>, Option<Expr>),
    Static(bool, String, Ty, Expr),
    Type(String, Generics, Vec<Bound>, Option<Ty>),
    Mod(String, Option<Vec<Item>>),
    /// Foreign declarations and whether they explicitly use the Rust ABI.
    Extern(Vec<Item>, bool),
    MacroRules(String, String),
    Macro(Path, String),
    ExternCrate(String),
}

#[derive(Clone, Debug)]
pub struct File {
    pub attrs: Vec<String>,
    pub items: Vec<Item>,
}

// ---------------------------------------------------------------- Parsing

/// Opening delimiters retained when parsing an item for unused_parens and unused_braces. The expression
/// keys identify the inner boxes owned by the returned syntax tree.
#[derive(Default)]
pub struct ParsedParens {
    pub expressions: crate::fxhash::FxMap<usize, usize>,
    pub patterns: Vec<usize>,
    /// Single-line expression blocks, keyed by the statement allocation.
    pub blocks: crate::fxhash::FxMap<usize, usize>,
    pub array_lengths: Vec<usize>,
}

type ClosureRange = (Pos, std::ops::Range<usize>);

pub struct Parser<'a> {
    parens: Option<Box<ParsedParens>>,
    label_errors: Option<&'a mut Vec<Pos>>,
    closure_ranges: Option<&'a mut Vec<ClosureRange>>,
    macro_spans: Option<(&'a crate::macro_spans::MacroSpans, usize)>,
    /// A macro may capture syntax and discard it. Name resolution, type checks and
    /// contextual diagnostics only apply when the transcriber emits that syntax.
    fragment: bool,
    toks: Vec<ParseTok<'a>>,
    i: usize,
    init_text: String,
    /// The base of positions (when re-reading a macro's arguments, the position of the start of that text; at line 0, no shift)
    base: Pos,
    /// Check that `.await` is inside an `async` fn / block (when reading a whole file; a re-read macro argument
    /// does not know where it was)
    async_on: bool,
    /// Inside an `async` fn / block / closure (a plain closure inside one is not)
    in_async: bool,
    /// Inside an `extern "C" { .. }` block: a `static X: T;` without a value is allowed there only
    in_extern: bool,
    trait_member: bool,
    /// A validation error rustc reports after parsing (a binder's bounds or type parameter, `for<'a: 'b>`): returned by
    /// parse_file, marked `\u{7}`, when nothing fails to parse
    deferred: Option<String>,
    /// Bare `..` in struct expressions, resolved when the expression becomes an assignee.
    struct_rests: Vec<Pos>,
    /// The parameters the last generics() read with a default: (the index, the parameter's first token, its name's
    /// token, whether it is a const one)
    gdefaults: Vec<(u32, u32, u32, bool)>,
    /// Inside a value that must be a constant (a const's or static's value, a discriminant, an array's length) and
    /// not in a fn or closure body in it: `return` there is E0572
    in_const: bool,
    /// E0416 is checked where a pattern is parsed; off while a fn parameter may still turn out to be a 2015 anonymous
    /// one (`fn f((u8, u8));`, a type)
    no_dup_check: bool,
    /// The bounds being read are of an `impl` type (1) or a `dyn` type (2), not of a parameter or a where clause (0)
    outer_bounds: u8,
    /// Reading a fn's parameters (an `impl` type there is an argument's, not the result's)
    in_params: bool,
    /// The binders of the higher-ranked bounds of `impl` / `dyn` types being read, innermost last: (their lifetimes,
    /// outer_bounds, in_params). An `impl` type in their arguments that names one is E0657
    hr_frames: Vec<(Vec<String>, u8, bool)>,
    /// Reading the bounds of a where clause's predicate that has a binder of its own (`for<'a> &'a T: ..`): a bound
    /// with another is E0316
    pred_binder: bool,
    /// Whether a relaxed bound (`?Sized`) has been read: relaxed_duplicates reads a generics list only then
    relaxed_seen: bool,
    /// The blocks being read (a fn's body, a constant's): a type there is not an item's (E0228 is not checked)
    in_body: u32,
}

type R<T> = Result<T, String>;

/// The text of the tokens toks, after (the token that follows them, if any) only telling whether the last one is
/// joint: a token apart from the next by one space, a joint punctuation's next and a group's contents not (as
/// proc_macro2's Display)
pub fn join_tokens(toks: &[Tok], after: Option<&Tok>) -> String {
    join_text(toks, after)
}

fn join_text<T: std::ops::Deref<Target = str>>(toks: &[Tok<T>], after: Option<&Tok<T>>) -> String {
    let mut s = String::new();
    let mut prev_joint = true;
    let mut prev_open = false;
    for (k, t) in toks.iter().enumerate() {
        if t.kind == TokKind::Close {
            // (`{ .. }` has a space on both sides of the contents: same as proc_macro2)
            if &*t.text == "}" && !prev_open {
                s.push(' ');
            }
            s.push_str(&t.text);
            prev_joint = false;
            prev_open = false;
            continue;
        }
        if !s.is_empty() && !prev_joint && !prev_open {
            s.push(' ');
        }
        if prev_open && s.ends_with('{') {
            s.push(' ');
        }
        s.push_str(&t.text);
        prev_open = t.kind == TokKind::Open;
        // (a punctuation is Joint when the next token is punctuation too (`,` is not joined); a lifetime is one token)
        prev_joint = t.kind == TokKind::Punct
            && t.joint
            && toks.get(k + 1).or(if k + 1 == toks.len() { after } else { None }).is_some_and(|n| n.kind == TokKind::Punct && &*n.text != ",");
    }
    s
}

/// Source text with its tokens joined as join_tokens does (`A<&i32>` is `A <& i32 >`, as a `dyn` type's text)
pub fn norm_tokens(s: &str) -> Option<String> {
    Some(join_tokens(&tokenize(s).ok()?, None))
}

/// A `dyn` type's text (`A < T >`, the tokens joined as join_tokens does) with some of its identifiers replaced by
/// source text: f gives an identifier token's replacement, from the tokens around it. The replaced text is read as
/// if written without spaces (`A<&i32>` is `A <& i32 >`). None where nothing was replaced, or the text does not lex
pub fn rewrite_tokens(s: &str, f: &mut dyn FnMut(usize, &[Tok]) -> Option<String>) -> Option<String> {
    let toks = tokenize(s).ok()?;
    let mut remaining = toks.iter().enumerate();
    // Most probes leave the spelling as written. Skip reconstruction in that case.
    let (first, replacement) = remaining.find_map(|(k, token)| {
        if token.kind == TokKind::Ident { f(k, &toks).map(|text| (k, text)) } else { None }
    })?;
    let mut out = String::with_capacity(s.len());
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '\'' || c == '"';
    let mut write = |k: usize, t: &Tok, replacement: Option<&str>| {
        let piece = replacement.unwrap_or(&t.text);
        // Preserve punctuation spacing so slash-star cannot become a comment.
        // A replacement after `<` or `&` keeps its type's leading punctuation attached.
        let apart = k > 0 && toks[k - 1].kind == TokKind::Punct && !toks[k - 1].joint
            && piece.starts_with(|c: char| !word(c) && !c.is_whitespace())
            && !(replacement.is_some() && matches!(toks[k - 1].text.as_str(), "<" | "&"));
        if (out.ends_with(word) && piece.starts_with(word)) || apart {
            out.push(' ');
        }
        out.push_str(piece);
    };
    for (k, token) in toks[..first].iter().enumerate() {
        write(k, token, None);
    }
    write(first, &toks[first], Some(&replacement));
    for (k, token) in remaining {
        let replacement = if token.kind == TokKind::Ident { f(k, &toks) } else { None };
        write(k, token, replacement.as_deref());
    }
    let toks = tokenize(&out).ok()?;
    Some(join_tokens(&toks, None))
}

pub fn parse_file(src: &str) -> R<File> {
    parse_file_recording(src, None, false, None, false).map(|(f, _)| f)
}

/// Parse a trait member or a function signature without its body.
pub fn parse_trait_member(src: &str) -> R<File> {
    parse_file_recording(src, None, false, None, true).map(|(file, _)| file)
}

/// Parse a slice of a source with macro span provenance in the full source.
pub fn parse_file_with_macro_spans(src: &str, spans: &crate::macro_spans::MacroSpans, offset: usize) -> R<File> {
    parse_file_recording(src, None, false, Some((spans, offset)), false).map(|(f, _)| f)
}

pub fn parse_file_with_parens(src: &str) -> R<(File, ParsedParens)> {
    let (f, parens) = parse_file_recording(src, Some(Box::default()), false, None, false)?;
    Ok((f, *parens.unwrap()))
}

pub(crate) fn validate_disabled_item(src: &str) -> R<()> {
    parse_file_recording(src, None, true, None, false).map(|_| ())
}

fn parse_file_recording(
    src: &str, parens: Option<Box<ParsedParens>>, fragment: bool,
    macro_spans: Option<(&crate::macro_spans::MacroSpans, usize)>, trait_member: bool,
) -> R<(File, Option<Box<ParsedParens>>)> {
    let toks = tokenize_source(src, fragment)?;
    let mut labels = Vec::new();
    let mut p = Parser { label_errors: (!fragment).then_some(&mut labels), parens, closure_ranges: None, macro_spans, fragment, toks: toks, i: 0, init_text: String::new(), base: Pos::default(), async_on: !fragment, in_async: false, in_extern: false, trait_member, deferred: None, struct_rests: Vec::new(), in_const: false, no_dup_check: false, gdefaults: Vec::new(), outer_bounds: 0, in_params: false, hr_frames: Vec::new(), pred_binder: false, relaxed_seen: false, in_body: 0 };
    let mut attrs = Vec::new();
    while p.is_punct("#") && p.peek_is(1, "!") {
        attrs.push(p.attr()?);
    }
    // The compiler usually passes one item at a time. Item is large,
    // so the default first allocation for four items wastes several KiB.
    let mut items = Vec::with_capacity(usize::from(p.i < p.toks.len()));
    while p.i < p.toks.len() {
        items.push(p.item()?);
    }
    p.require_struct_bases()?;
    if let Some(labels) = p.label_errors && !labels.is_empty() {
        return Err(labels.iter().map(|pos| format!("{}:{}: labels cannot use keyword names", pos.line, pos.col + 1))
            .collect::<Vec<_>>().join("\n"));
    }
    if !fragment && let Some(d) = p.deferred {
        return Err(format!("\u{7}{d}"));
    }
    Ok((File { attrs, items }, p.parens))
}

/// End offsets of statements starting at the given source offsets. Tokenize the source
/// once, and parse each statement with a fresh fragment context.
pub fn statement_ends(src: &str, starts: impl IntoIterator<Item = usize>) -> R<Vec<Option<usize>>> {
    let mut toks = tokenize_source(src, false)?;
    Ok(starts.into_iter().map(|start| {
        let i = toks.partition_point(|tok| (tok.lo as usize) < start);
        let mut p = Parser { label_errors: None, parens: None, closure_ranges: None, macro_spans: None, fragment: true, toks: std::mem::take(&mut toks), i, init_text: String::new(), base: Pos::default(), async_on: false, in_async: false, in_extern: false, trait_member: false, deferred: None, struct_rests: Vec::new(), in_const: false, no_dup_check: false, gdefaults: Vec::new(), outer_bounds: 0, in_params: false, hr_frames: Vec::new(), pred_binder: false, relaxed_seen: false, in_body: 0 };
        let end = if p.stmt().is_ok() && p.i > i {
            Some(p.toks.get(p.i).map_or(src.len(), |tok| tok.lo as usize))
        } else {
            None
        };
        toks = p.toks;
        end
    }).collect())
}

/// Reuse the lexer output across statement captures in one macro argument list.
pub(crate) struct MacroStatements {
    toks: Vec<ParseTok<'static>>,
    len: usize,
}

impl MacroStatements {
    pub(crate) fn new(src: &str) -> Option<Self> {
        let toks = tokenize_source::<String>(src, true).ok()?.into_iter().map(|t| Tok {
            text: t.text.into(), kind: t.kind, joint: t.joint, line: t.line, col: t.col, lo: t.lo,
        }).collect();
        Some(Self { toks, len: src.len() })
    }

    pub(crate) fn statement_end(&mut self, start: usize) -> Option<usize> {
        let i = self.toks.partition_point(|tok| (tok.lo as usize) < start);
        let mut p = Parser { label_errors: None, parens: None, closure_ranges: None, macro_spans: None, fragment: true, toks: std::mem::take(&mut self.toks), i, init_text: String::new(), base: Pos::default(), async_on: false, in_async: true, in_extern: false, trait_member: false, deferred: None, struct_rests: Vec::new(), in_const: false, no_dup_check: false, gdefaults: Vec::new(), outer_bounds: 0, in_params: false, hr_frames: Vec::new(), pred_binder: false, relaxed_seen: false, in_body: 0 };
        let end = (p.stmt_mode(true).is_ok() && p.i > i)
            .then(|| p.toks.get(p.i).map_or(self.len, |tok| tok.lo as usize));
        self.toks = p.toks;
        end
    }
}

/// The source position of byte offset off in text (which starts at position base)
pub fn pos_at(text: &str, off: usize, base: Pos) -> Pos {
    let before = &text[..off.min(text.len())];
    let nl = before.bytes().filter(|&c| c == b'\n').count() as u32;
    if base.line == 0 {
        return Pos::default();
    }
    if nl == 0 {
        Pos { line: base.line, col: base.col + before.chars().count() as u32 }
    } else {
        Pos { line: base.line + nl, col: before.rsplit('\n').next().map(|x| x.chars().count() as u32).unwrap_or(0) }
    }
}

pub fn parse_expr(src: &str) -> R<Expr> {
    parse_expr_at(src, Pos::default())
}

/// Parses an expression. Positions are made relative to base (the source position of the start of src)
pub fn parse_expr_at(src: &str, base: Pos) -> R<Expr> {
    parse_expr_at_with_macro_spans(src, base, None)
}

pub(crate) fn parse_expr_at_with_macro_spans(src: &str, base: Pos, spans: Option<(&crate::macro_spans::MacroSpans, usize)>) -> R<Expr> {
    parse_expression(src, base, false, true, spans)
}

pub(crate) fn valid_expr_fragment(src: &str) -> bool {
    parse_expression(src, Pos::default(), true, true, None).is_ok()
}

/// The first comma following a closure expression in a list of struct fields.
pub(crate) fn closure_field_separator(src: &str) -> Option<usize> {
    let (expr, end) = expression_prefix(src)?;
    (matches!(expr, Expr::Closure(..)) && (end == src.len() || src[end..].starts_with(','))).then_some(end)
}

/// The first expression and the offset of the following token, if any.
/// An include in expression position can lint and discard the remainder.
pub(crate) fn expression_prefix(src: &str) -> Option<(Expr, usize)> {
    let toks = tokenize_source(src, true).ok()?;
    let mut p = Parser { label_errors: None, parens: None, closure_ranges: None, macro_spans: None, fragment: true, toks, i: 0, init_text: String::new(), base: Pos::default(), async_on: false, in_async: true, in_extern: false, trait_member: false, deferred: None, struct_rests: Vec::new(), in_const: false, no_dup_check: false, gdefaults: Vec::new(), outer_bounds: 0, in_params: false, hr_frames: Vec::new(), pred_binder: false, relaxed_seen: false, in_body: 0 };
    let e = p.expr(true).ok()?;
    Some((e, p.toks.get(p.i).map_or(src.len(), |tok| tok.lo as usize)))
}

/// The iterator expression in a `for` header forbids unparenthesized struct literals.
pub(crate) fn valid_for_iterator(src: &str) -> bool {
    parse_expression(src, Pos::default(), false, false, None).is_ok()
}

fn parse_expression(src: &str, base: Pos, fragment: bool, allow_struct: bool, macro_spans: Option<(&crate::macro_spans::MacroSpans, usize)>) -> R<Expr> {
    parse_recording_closures(src, base, fragment, allow_struct, macro_spans, None)
}

pub(crate) fn parse_expr_with_closure_ranges(src: &str) -> R<(Expr, Vec<ClosureRange>)> {
    let mut ranges = Vec::new();
    let expression = parse_recording_closures(src, Pos::default(), false, true, None, Some(&mut ranges))?;
    for (_, range) in &mut ranges {
        range.end = range.end.min(src.len());
    }
    Ok((expression, ranges))
}

fn parse_recording_closures(src: &str, base: Pos, fragment: bool, allow_struct: bool, macro_spans: Option<(&crate::macro_spans::MacroSpans, usize)>, closure_ranges: Option<&mut Vec<ClosureRange>>) -> R<Expr> {
    let toks = tokenize_source(src, false)?;
    let mut p = Parser { label_errors: None, parens: None, closure_ranges, macro_spans, fragment, toks: toks, i: 0, init_text: String::new(), base, async_on: false, in_async: false, in_extern: false, trait_member: false, deferred: None, struct_rests: Vec::new(), in_const: false, no_dup_check: false, gdefaults: Vec::new(), outer_bounds: 0, in_params: false, hr_frames: Vec::new(), pred_binder: false, relaxed_seen: false, in_body: 0 };
    let e = p.expr(allow_struct)?;
    if p.i < p.toks.len() {
        return Err(p.err("unexpected token after expression"));
    }
    p.require_struct_bases()?;
    Ok(e)
}

/// `pat` / `pat if guard` (the second argument of matches!)
pub fn parse_pat_guard(src: &str) -> Option<(Pat, Option<Expr>)> {
    parse_pat_guard_at(src, Pos::default())
}

pub fn parse_pat_guard_at(src: &str, base: Pos) -> Option<(Pat, Option<Expr>)> {
    parse_pat_guard_at_with_spans(src, base, None)
}

pub(crate) fn parse_pat_guard_at_with_spans(src: &str, base: Pos, macro_spans: Option<(&crate::macro_spans::MacroSpans, usize)>) -> Option<(Pat, Option<Expr>)> {
    let toks = tokenize_source(src, false).ok()?;
    let mut p = Parser { label_errors: None, parens: None, closure_ranges: None, macro_spans, fragment: false, toks: toks, i: 0, init_text: String::new(), base, async_on: false, in_async: false, in_extern: false, trait_member: false, deferred: None, struct_rests: Vec::new(), in_const: false, no_dup_check: false, gdefaults: Vec::new(), outer_bounds: 0, in_params: false, hr_frames: Vec::new(), pred_binder: false, relaxed_seen: false, in_body: 0 };
    // The first token must be valid at the start of a `pat` macro fragment.
    if p.is_punct("..=") {
        return None;
    }
    let pat = p.pat().ok()?;
    let guard = if p.eat_ident("if") { Some(p.expr(true).ok()?) } else { None };
    p.eat_punct(",");
    if !p.at_end() {
        return None;
    }
    p.require_struct_bases().ok()?;
    Some((pat, guard))
}

impl<'src> Parser<'src> {
    /// E0582: a lifetime a binder (`for<'a>`) declares that the bound's result (`-> T`) or an associated type's binding
    /// (`Item = T`) names, but not its inputs (`Fn(..)`'s parameters, the trait's arguments): no type can be it
    fn hr_output_check(&self, binder: &[GArg], p: &Path, at: usize, self_ty: Option<&Ty>) -> R<()> {
        if self.fragment || binder.is_empty() {
            return Ok(());
        }
        let Some(last) = p.segs.last() else { return Ok(()) };
        // (a generic associated type's binding (`Item<'a> = &'a T`, `Gat<'b>: Tr`) drops its arguments, which may be
        // the binder's inputs: not checked)
        let t: String = last.text.chars().filter(|c| !c.is_whitespace()).collect();
        if t.contains(">=") || t.match_indices(">:").any(|(k, _)| !t[k + 2..].starts_with(':')) {
            return Ok(());
        }
        for b in binder {
            let GArg::Lifetime(l) = b else { continue };
            // (the predicate's own type is an input: `for<'a> &'a T: IntoIterator<Item = &'a U>`)
            // (a qualified projection among them does not constrain its lifetimes: `for<'a> Fn(<S as T<'a>>::A) -> &'a u8`)
            let mut ins = self_ty.is_some_and(|t| crate::regions::constrains_lt(t, l)) || last.args.iter().any(|a| match a {
                GArg::Ty(t) => crate::regions::constrains_lt(t, l),
                GArg::Lifetime(x) => x == l,
                _ => false,
            });
            // (`Item = T` binds; `Item: 'a` (parsed as `impl` bounds) only bounds it, which a binder's lifetime may)
            let mut out = last.args.iter().any(|a| matches!(a, GArg::Bind(_, t) if !matches!(t, Ty::Impl(_)) && crate::regions::mentions_lt(t, l)));
            if let Some((ps, r)) = &last.fn_args {
                ins |= ps.iter().any(|t| crate::regions::constrains_lt(t, l));
                out |= r.as_deref().is_some_and(|t| crate::regions::mentions_lt(t, l));
            }
            // (an earlier segment's arguments are inputs too: `a::Tr<'a>::..` is rare, taken as one)
            ins |= p.segs[..p.segs.len() - 1].iter().any(|s| s.args.iter().any(|a| matches!(a, GArg::Lifetime(x) if x == l) || matches!(a, GArg::Ty(t) if crate::regions::constrains_lt(t, l))));
            if out && !ins {
                let line = self.toks.get(at).map(|t| (t.line, t.col + 1)).unwrap_or((0, 0));
                let bound_name = last.args.iter().find_map(|a| match a {
                    GArg::Bind(n, t) if !matches!(t, Ty::Impl(_)) && crate::regions::mentions_lt(t, l) => Some(n.clone()),
                    _ => None,
                });
                let what = format!("`{}`", bound_name.unwrap_or_else(|| "Output".to_string()));
                return Err(format!("{}:{}: binding for associated type {what} references lifetime `{l}`, which does not appear in the trait input types (E0582)", line.0, line.1));
            }
        }
        Ok(())
    }

    fn err(&self, msg: &str) -> String {
        match self.toks.get(self.i) {
            Some(t) => format!("{}:{}: {msg} (found `{}`)", t.line, t.col + 1, t.text),
            None => format!("end of input: {msg}"),
        }
    }
    /// an error at the current token, without the token's text
    fn err_plain(&self, msg: &str) -> String {
        match self.toks.get(self.i) {
            Some(t) => format!("{}:{}: {msg}", t.line, t.col + 1),
            None => format!("end of input: {msg}"),
        }
    }
    fn at_end(&self) -> bool {
        self.i >= self.toks.len()
    }
    fn tok(&self, k: usize) -> Option<&ParseTok<'src>> {
        self.toks.get(self.i + k)
    }
    fn is_ident(&self, s: &str) -> bool {
        self.tok(0).is_some_and(|t| t.kind == TokKind::Ident && t.text == s)
    }
    fn peek_ident(&self, k: usize, s: &str) -> bool {
        self.tok(k).is_some_and(|t| t.kind == TokKind::Ident && t.text == s)
    }
    fn is_punct(&self, s: &str) -> bool {
        self.punct_at(0, s)
    }
    fn peek_is(&self, k: usize, s: &str) -> bool {
        self.tok(k).is_some_and(|t| t.text == s)
    }
    /// Whether the multi-character punctuation s (`::` / `->` / `>>=` etc.) follows from position k
    fn punct_at(&self, k: usize, s: &str) -> bool {
        // (punctuation is ASCII: compare bytes; this is called many times, once per operator precedence level)
        let sb = s.as_bytes();
        let n = sb.len();
        let mut j = 0;
        while j < n {
            let Some(t) = self.tok(k + j) else { return false };
            if t.kind != TokKind::Punct || t.text.as_bytes().first() != Some(&sb[j]) {
                return false;
            }
            if j + 1 < n && !t.joint {
                return false;
            }
            j += 1;
        }
        true
    }
    fn eat_punct(&mut self, s: &str) -> bool {
        if self.is_punct(s) {
            self.i += s.len();
            true
        } else {
            false
        }
    }
    fn expect_punct(&mut self, s: &str) -> R<()> {
        if self.eat_punct(s) {
            Ok(())
        } else {
            // (a missing `;` before a token on a later line that can begin a statement, or a `}`: right after the
            // previous token, where it goes, as rustc points: `}` then `let` on the next line. Not `,` / `:` / `.`)
            if let (true, Some(p), Some(t)) = (s == ";", self.i.checked_sub(1).and_then(|k| self.toks.get(k)), self.toks.get(self.i)) {
                let begins = match t.kind {
                    TokKind::Ident | TokKind::Lit | TokKind::Lifetime | TokKind::Open => true,
                    TokKind::Close => t.text == "}",
                    TokKind::Punct => matches!(t.text.as_ref(), "-" | "!" | "*" | "&" | "|" | "||" | ".." | "<" | "::" | "&&"),
                };
                if p.line < t.line && begins && !p.text.contains('\n') {
                    let pos = self.shift(p.line, p.col + p.text.chars().count() as u32);
                    return Err(format!("{}:{}: expected `{s}` (found `{}`)", pos.line, pos.col + 1, t.text));
                }
            }
            Err(self.err(&format!("expected `{s}`")))
        }
    }
    fn eat_ident(&mut self, s: &str) -> bool {
        if self.is_ident(s) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn is_open(&self, c: &str) -> bool {
        self.tok(0).is_some_and(|t| t.kind == TokKind::Open && t.text == c)
    }
    fn expect_open(&mut self, c: &str) -> R<()> {
        if self.is_open(c) {
            self.i += 1;
            Ok(())
        } else {
            Err(self.err(&format!("expected `{c}`")))
        }
    }
    fn is_close(&self) -> bool {
        self.tok(0).is_some_and(|t| t.kind == TokKind::Close)
    }
    fn expect_close(&mut self, c: &str) -> R<()> {
        if self.tok(0).is_some_and(|t| t.kind == TokKind::Close && t.text == c) {
            self.i += 1;
            Ok(())
        } else {
            Err(self.err(&format!("expected `{c}`")))
        }
    }
    /// A declared name (an item's, a field's, a variant's, a binding's): not a reserved keyword (the 2018 ones
    /// `async` / `await` / `dyn` / `try` stay names, as an edition 2015 file may use them)
    fn decl_ident(&mut self) -> R<String> {
        if let Some(t) = self.tok(0).filter(|t| t.kind == TokKind::Ident) {
            if reserved_kw(&t.text, true) {
                let k = t.text.to_string();
                return Err(self.err_plain(&format!("expected identifier, found keyword `{k}`")));
            }
            if unused_kw(&t.text) {
                let k = t.text.to_string();
                return Err(self.err_plain(&format!("expected identifier, found reserved keyword `{k}`")));
            }
        }
        self.ident()
    }
    fn ident(&mut self) -> R<String> {
        match self.tok(0) {
            Some(t) if t.kind == TokKind::Ident => {
                let s = t.text.to_string();
                self.i += 1;
                Ok(s)
            }
            _ => Err(self.err("expected an identifier")),
        }
    }
    /// The position of the current token (line / column shifted by base: when re-reading a macro's arguments)
    fn pos(&self) -> Pos {
        match self.tok(0).or_else(|| self.toks.last()) {
            Some(t) => self.shift(t.line, t.col),
            None => self.base,
        }
    }

    fn shift(&self, line: u32, col: u32) -> Pos {
        if self.base.line == 0 {
            return Pos { line, col };
        }
        Pos { line: self.base.line + line - 1, col: if line == 1 { self.base.col + col } else { col } }
    }

    /// Turns a bracket pair (we are at the opening one) into text keeping the original line / column layout, and skips it (for expression macros).
    /// The opening bracket comes first: when re-reading, shifting positions from the opening bracket's position gives the original positions
    fn group_text_laid_out(&mut self) -> R<MacroArguments> {
        let mut depth = 0;
        let mut s = String::new();
        let mut origins = Vec::new();
        let (mut line, mut col) = match self.tok(0) {
            Some(t) => (t.line, t.col),
            None => return Err(self.err("unclosed delimiter")),
        };
        let mut first = true;
        loop {
            let Some(t) = self.tok(0) else { return Err(self.err("unclosed delimiter")) };
            match t.kind {
                TokKind::Open => depth += 1,
                TokKind::Close => depth -= 1,
                _ => {}
            }
            if !first {
                if t.line > line {
                    for _ in line..t.line {
                        s.push('\n');
                    }
                    line = t.line;
                    // (from the second line on, the original column itself; only the first line has columns from the opening bracket)
                    for _ in 0..t.col {
                        s.push(' ');
                    }
                    col = t.col;
                } else {
                    // (the same line: pad with spaces up to the original column; on the first line, the difference from the opening bracket)
                    let want = t.col;
                    let mut c = col;
                    // (if the original column is already passed (tabs etc.), leave one space so they do not stick together)
                    if c > want {
                        s.push(' ');
                        c += 1;
                    }
                    while c < want {
                        s.push(' ');
                        c += 1;
                    }
                    col = c;
                }
            }
            first = false;
            if let Some((spans, offset)) = self.macro_spans {
                origins.push((s.len(), spans.at(offset + t.lo as usize)));
            }
            if t.is_raw() {
                s.push_str("r#");
                col += 2;
            }
            s.push_str(&t.text);
            // (the line / column after a multi-line token (a string))
            let nl = t.text.bytes().filter(|&c| c == b'\n').count() as u32;
            if nl > 0 {
                line += nl;
                col = t.text.rsplit('\n').next().map(|x| x.chars().count() as u32).unwrap_or(0);
            } else {
                col += t.text.chars().count() as u32;
            }
            self.i += 1;
            if depth == 0 {
                break;
            }
        }
        let spans = self.macro_spans.map(|(spans, _)| spans.reconstructed(s.len(), origins))
            .filter(crate::macro_spans::MacroSpans::has_macro_context).map(Box::new);
        Ok(MacroArguments { text: s, spans })
    }

    fn group_text(&mut self) -> R<String> {
        let mut depth = 0;
        let mut s = String::new();
        loop {
            let Some(t) = self.tok(0) else { return Err(self.err("unclosed delimiter")) };
            match t.kind {
                TokKind::Open => depth += 1,
                TokKind::Close => depth -= 1,
                _ => {}
            }
            if !s.is_empty() && !(t.kind == TokKind::Punct && self.i > 0 && self.toks[self.i - 1].kind != TokKind::Ident && self.toks[self.i - 1].joint) {
                s.push(' ');
            }
            s.push_str(&t.text);
            self.i += 1;
            if depth == 0 {
                return Ok(s);
            }
        }
    }
    /// The text of tokens a..b (same as proc_macro2's Display: one space between tokens, none after a Joint punctuation,
    /// brackets enclose their contents tightly)
    fn tokens_text(&self, a: usize, b: usize) -> String {
        join_text(&self.toks[a..b.min(self.toks.len())], self.toks.get(b))
    }

    fn attr(&mut self) -> R<String> {
        self.expect_punct("#")?;
        let inner = self.eat_punct("!");
        if !self.is_open("[") {
            return Err(self.err("expected `[`"));
        }
        let g = self.group_text()?;
        Ok(if inner { format!("#!{g}") } else { format!("#{g}") })
    }
    fn attrs(&mut self) -> R<Vec<String>> {
        let mut v = Vec::new();
        while self.is_punct("#") && !self.peek_is(1, "!") {
            v.push(self.attr()?);
        }
        Ok(v)
    }
    /// The outer attributes on an expression of a list (a call's argument, an array's element), the ones rustc takes
    /// there: lint levels, `doc`, `must_use` / `deprecated` (warnings), and `inline` / `cold` on a closure (itertools'
    /// `self.try_fold(init, #[inline(always)] |acc, v| ..)`). Another is an error at it: `#[track_caller]` on a closure
    /// is unstable, `#[target_feature]` / `#[no_mangle]` cannot be used on closures, `#[inline]` not on other expressions
    #[cold]
    fn expr_attrs(&mut self) -> R<()> {
        let mut names = Vec::new();
        while self.is_punct("#") && !self.peek_is(1, "!") {
            let at = self.i;
            let a = self.attr()?;
            let name: String = a[1..].trim_start_matches('[').trim_start().chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == ':').collect();
            names.push((at, name));
        }
        if self.punct_at(0, "..") && let Some((at, _)) = names.first() {
            self.i = *at;
            return Err(self.err_plain("attributes are not allowed on range expressions starting with `..`"));
        }
        let closure = self.is_punct("|") || self.is_ident("move") || (self.is_ident("async") && (self.peek_is(1, "|") || self.peek_is(1, "||") || self.peek_is(1, "move")));
        for (at, name) in names {
            let ok = matches!(name.as_str(), "allow" | "warn" | "deny" | "forbid" | "expect" | "doc" | "must_use" | "deprecated")
                || (closure && matches!(name.as_str(), "inline" | "cold"));
            if !ok && !self.fragment {
                self.i = at;
                if closure && name == "track_caller" {
                    return Err(self.err_plain("`#[track_caller]` on closures is currently unstable (E0658)"));
                }
                return Err(self.err_plain(&format!("`#[{name}]` attribute cannot be used on {}", if closure { "closures" } else { "expressions" })));
            }
        }
        Ok(())
    }

    // ------------------------------------------------ Paths, types

    #[inline(always)]
    fn lifetime(&mut self) -> R<Option<String>> {
        if self.tok(0).is_some_and(|t| t.kind == TokKind::Lifetime) { self.lifetime_here().map(Some) } else { Ok(None) }
    }

    fn lifetime_here(&mut self) -> R<String> {
        let t = &self.toks[self.i];
        // (rustc's `expect_lifetime`: a keyword's name is an error, also in cfg'd-out code
        // (parser/cfg-keyword-lifetime); the raw `'r#ref` is a name, and an edition's own keyword (`'async`) is left alone)
        if !t.joint && keyword_lifetime(&t.text[1..]) {
            return Err(self.err_plain("lifetimes cannot use keyword names"));
        }
        let s = t.text.to_string();
        self.i += 1;
        Ok(s)
    }

    /// The contents of `<..>` (from after the opening `<`; eats up to the closing `>`)
    fn generic_args(&mut self) -> R<Vec<GArg>> {
        self.generic_args_with_bindings(true)
    }

    fn generic_args_with_bindings(&mut self, allow_bindings: bool) -> R<Vec<GArg>> {
        let mut v = Vec::new();
        let (list, mut constraint) = (self.i, false);
        loop {
            if self.eat_close_angle() {
                return Ok(v);
            }
            let start = self.i;
            if let Some(l) = self.lifetime()? {
                v.push(GArg::Lifetime(l));
            } else if self.tok(0).is_some_and(|t| t.kind == TokKind::Ident)
                && self.punct_at(1, "=")
                && !self.punct_at(1, "==")
            {
                let n = self.ident()?;
                if !self.fragment && v.iter().any(|arg| matches!(arg, GArg::Bind(previous, _) if *previous == n)) {
                    self.i = start;
                    return Err(self.err_plain(&format!("the value of the associated type `{n}` is already specified (E0719)")));
                }
                self.expect_punct("=")?;
                if self.tok(0).is_some_and(|t| t.kind == TokKind::Lit) || self.is_punct("-") {
                    // Point at the associated item even when the literal is on another line.
                    self.i = start;
                    return Err(self.err_plain("associated const equality is incomplete (E0658)"));
                }
                v.push(GArg::Bind(n, self.ty()?));
            } else if self.tok(0).is_some_and(|t| t.kind == TokKind::Ident) && self.punct_at(1, ":") && !self.punct_at(1, "::") {
                // (an associated type bound `Iterator<Item: Debug>`: `Item = impl Debug`)
                let n = self.ident()?;
                self.expect_punct(":")?;
                v.push(GArg::Bind(n, Ty::Impl(self.bounds()?)));
            } else if self.tok(0).is_some_and(|t| t.kind == TokKind::Ident) && self.is_gat_binding() {
                // (a generic associated type's binding / bound, `Item<'a> = &'a T` / `Gat<'b>: Tr`: the arguments are
                // dropped)
                let n = self.ident()?;
                let from = self.i;
                self.i += 1;
                let own = self.generic_args_with_bindings(false)?;
                // (E0637: an anonymous lifetime in them, `Cursor<'_> = ..`, `D<&u8> = ..`, which rustc forbids there; a
                // fn pointer type's or `Fn(..)` sugar's binds its own. generic-associated-types/issue-70304.rs)
                if !self.fragment && let Some(underscore) = own.iter().find_map(|a| gat_arg_anon(a, 0)) {
                    let at = (from..self.i).find(|&k| match underscore {
                        true => self.toks[k].kind == TokKind::Lifetime && self.toks[k].text == "'_",
                        false => self.toks[k].text.starts_with('&') && self.toks.get(k + 1).is_some_and(|t| t.kind != TokKind::Lifetime),
                    });
                    let m = if underscore { "`'_` cannot be used here (E0637)" } else { "`&` without an explicit lifetime name cannot be used here (E0637)" };
                    self.defer(at.unwrap_or(from), m);
                }
                if self.eat_punct("=") {
                    let t = self.ty()?;
                    // (E0228: an object type of the binding's own arguments or of its value, given no default where
                    // the trait or the GAT is given a lifetime (`Outer<Ty<'r, dyn Inner> = ()>`, `Outer<'r, Ty<dyn
                    // Inner> = ()>`, `Outer<A<'r> = dyn Inner>`), outside a body: rustc leaves the default
                    // indeterminate there. ast_summary::indeterminate_object_lifetimes checks the other bindings,
                    // whose arguments the AST keeps. object-lifetime-default-gat-binding(-item-bounds))
                    if !self.fragment && self.in_body == 0 && v.iter().chain(&own).any(|a| matches!(a, GArg::Lifetime(_))) {
                        let at = own.iter().find_map(|a| if let GArg::Ty(t) = a { bare_object(t, 0) } else { None }).or_else(|| bare_object(&t, 0));
                        if let Some(at) = at {
                            self.defer_pos(at, "cannot deduce the lifetime bound for this trait object type from context (E0228)");
                        }
                    }
                    v.push(GArg::Bind(n, t));
                } else {
                    self.expect_punct(":")?;
                    v.push(GArg::Bind(n, Ty::Impl(self.bounds()?)));
                }
            } else if self.tok(0).is_some_and(|t| t.kind == TokKind::Lit) || self.is_punct("-") {
                v.push(GArg::Const(self.unary_expr(true)?));
            } else if self.is_open("{") {
                let b = self.block()?;
                v.push(GArg::Const(Expr::Block(None, false, b)));
            } else {
                let arg = self.ty()?;
                if let Ty::Path(None, path) = &arg && !path.global && path.segs.len() == 1
                    && (self.fragment || path.segs[0].text.contains("::") && path.segs[0].args.is_empty())
                {
                    if !self.punct_at(0, "::") && self.eat_punct(":") {
                        v.push(GArg::Bind(path.segs[0].name.clone(), Ty::Impl(self.bounds()?)));
                    } else if !self.punct_at(0, "==") && self.eat_punct("=") {
                        v.push(GArg::Bind(path.segs[0].name.clone(), self.ty()?));
                    } else {
                        v.push(GArg::Ty(arg));
                    }
                } else {
                    v.push(GArg::Ty(arg));
                }
            }
            if !allow_bindings && !self.fragment && matches!(v.last(), Some(GArg::Bind(..))) {
                self.defer(start, "associated item constraints are not allowed here (E0229)");
            }
            // (rustc's AST validation: `One<A = (), T>`, at the first argument (suggestions/suggest-move-types))
            if matches!(v.last(), Some(GArg::Bind(..))) {
                constraint = true;
            } else if constraint && !self.fragment {
                self.defer(if matches!(v[0], GArg::Bind(..)) { start } else { list }, "generic arguments must come before the first constraint");
            }
            if !self.eat_punct(",") {
                if self.eat_close_angle() {
                    return Ok(v);
                }
                return Err(self.err("expected `,` or `>`"));
            }
        }
    }

    /// At `Name<..>` followed by `=` or `:` (a generic associated type in generic arguments)
    fn is_gat_binding(&self) -> bool {
        if !self.punct_at(1, "<") || self.punct_at(1, "<=") {
            return false;
        }
        let mut depth = 0u32;
        let mut k = 1;
        while let Some(t) = self.tok(k) {
            if t.kind == TokKind::Punct {
                match t.text.as_ref() {
                    "<" => depth += 1,
                    ">" if !(k > 0 && self.toks[self.i + k - 1].text == "-" && self.toks[self.i + k - 1].joint) => {
                        depth -= 1;
                        if depth == 0 {
                            return (self.punct_at(k + 1, "=") && !self.punct_at(k + 1, "==")) || (self.punct_at(k + 1, ":") && !self.punct_at(k + 1, "::"));
                        }
                    }
                    ";" => return false,
                    _ => {}
                }
            } else if t.kind == TokKind::Open && t.text == "{" {
                // A braced const argument can contain comparisons or statements.
                // Skip its entire group while looking for the binding's '='.
                let mut braces = 1;
                while braces > 0 {
                    k += 1;
                    let Some(token) = self.tok(k) else { return false };
                    match token.text.as_ref() {
                        "{" => braces += 1,
                        "}" => braces -= 1,
                        _ => {}
                    }
                }
            }
            k += 1;
        }
        false
    }

    /// Eats one `>` (also the leading `>` of `>>` / `>=` / `>>=`)
    fn eat_close_angle(&mut self) -> bool {
        match self.toks.get(self.i) {
            Some(t) if t.kind == TokKind::Punct && t.text == ">" => {
                self.i += 1;
                true
            }
            _ => false,
        }
    }

    /// A path in an expression (`a::b::<T>::c`). Inside a type, `<..>` without `::` is taken too
    fn path(&mut self, in_ty: bool) -> R<Path> {
        let pos = self.pos();
        // (`::name::..` names the extern crate `name` (2018 and later): the crate's items are reached as `name::..`
        // is. Kept for `::crate` / `::self` / `::super`, which are errors (E0433). One name, `::f()` (2015: the crate
        // root's), is the item `f`, which is where the flattened program has it)
        let leading_colon = self.eat_punct("::");
        let global = leading_colon && self.tok(0).is_some_and(|t| matches!(t.text.as_ref(), "crate" | "self" | "super" | "Self"));
        // Most paths are a single identifier. Keep the usual growth
        // for qualified paths without reserving four Segs for each local.
        let mut segs = Vec::with_capacity(if self.punct_at(1, "::") { 4 } else { 1 });
        loop {
            let st = self.i;
            let name = self.ident()?;
            let mut seg = Seg { name: name, args: Vec::new(), fn_args: None, text: String::new() };
            // (a `<<` in a type is a `<` and the `<` of a qualified path: `Either<<&L as IntoIterator>::IntoIter, ..>`)
            if in_ty && self.is_punct("<") && !self.punct_at(0, "<=") {
                self.i += 1;
                let bindings = !matches!(seg.name.as_str(), "Self" | "self" | "super" | "crate");
                seg.args = self.generic_args_with_bindings(bindings)?;
            } else if self.punct_at(0, "::") && self.punct_at(2, "<") {
                self.i += 3;
                let bindings = in_ty && !matches!(seg.name.as_str(), "Self" | "self" | "super" | "crate");
                seg.args = self.generic_args_with_bindings(bindings)?;
            } else if !in_ty && !self.fragment && self.punct_at(0, "::") && self.tok(2).is_some_and(|t| t.text == "(") {
                // Parse the type list before reporting the invalid parenthesized
                // arguments so errors inside the list keep their own spans.
                let at = self.i;
                self.i += 3;
                self.fragment = true;
                while !self.is_close() {
                    self.ty()?;
                    if !self.eat_punct(",") { break; }
                }
                self.expect_close(")")?;
                self.i = at;
                return Err(self.err_plain("parenthesized type arguments are not allowed here (E0214)"));
            } else if (in_ty && (self.fragment || matches!(seg.name.as_str(), "Fn" | "FnMut" | "FnOnce" | "AsyncFn" | "AsyncFnMut" | "AsyncFnOnce"))
                || self.fragment && self.punct_at(0, "::"))
                && (self.is_open("(") || self.punct_at(0, "::") && self.tok(2).is_some_and(|t| t.text == "("))
            {
                if self.punct_at(0, "::") { self.i += 2; }
                self.i += 1;
                let mut ps = Vec::new();
                while !self.is_close() {
                    ps.push(self.ty()?);
                    if !self.eat_punct(",") {
                        break;
                    }
                }
                self.expect_close(")")?;
                let ret = if self.eat_punct("->") { Some(Box::new(self.ty_no_bounds()?)) } else { None };
                seg.fn_args = Some((ps, ret));
            }
            // Bound lookup uses the segment text as its key. Both spellings denote
            // the same callable trait, including when used to construct a trait object.
            seg.text = if seg.fn_args.is_some() && self.toks[st + 1].text == ":" {
                format!("{}{}", seg.name, self.tokens_text(st + 3, self.i))
            } else {
                self.tokens_text(st, self.i)
            };
            segs.push(seg);
            if self.punct_at(0, "::") && self.tok(2).is_some_and(|t| t.kind == TokKind::Ident) {
                if !self.fragment && !segs[segs.len() - 1].args.is_empty() {
                    self.module_args(&segs, st)?;
                }
                self.i += 2;
                continue;
            }
            // (`crate::std::fmt::Display::fmt(..)`, with the root's `extern crate std;` (uuid's `use crate::std::fmt;`
            // beside its own `mod fmt`): the extern crate's path, `std::fmt::Display::fmt`. A module `std` of the
            // program's own has its items' paths resolved before the text is parsed)
            if !global && segs.len() >= 3 && segs[0].name == "crate" && segs[0].args.is_empty() && matches!(segs[1].name.as_str(), "std" | "core" | "alloc") {
                segs.remove(0);
            }
            // (a value path through std's primitive module, `core::primitive::i32::MAX`, which module flattening also
            // writes for an alias of it, unsafe-libyaml's `ptrdiff_t::from(..)` with `pub use core::primitive::i64 as
            // ptrdiff_t`: the primitive's own path, `i32::MAX`, as a type alias of it reads)
            if !in_ty && segs.len() >= 4 && matches!(segs[0].name.as_str(), "std" | "core") && segs[1].name == "primitive"
                && segs[..3].iter().all(|s| s.args.is_empty() && s.fn_args.is_none())
                && crate::lexer::is_primitive_name(segs[2].name.as_bytes())
                && !(leading_colon && matches!(segs[3].name.as_str(), "min_value" | "max_value"))
            {
                segs.drain(..2);
            }
            // An absolute primitive bound path can bypass a local module named `core` or `std`.
            let global = global || leading_colon && !in_ty
                && matches!(segs.as_slice(), [root, module, owner, method]
                    if matches!(root.name.as_str(), "std" | "core") && module.name == "primitive"
                        && crate::types::Ty::from_suffix(&owner.name).is_some()
                        && matches!(method.name.as_str(), "min_value" | "max_value")
                        && segs.iter().all(|s| s.args.is_empty() && s.fn_args.is_none()));
            return Ok(Path { call_origin: None, global: global, segs: segs, pos });
        }
    }

    /// E0109: generic arguments on a module segment, such as `self::<u8>::Item`
    /// or `std::marker<i32>::Copy`. st is the segment's first token.
    #[cold]
    fn module_args(&mut self, segs: &[Seg], st: usize) -> R<()> {
        let last = &segs[segs.len() - 1];
        let module_keyword = matches!(last.name.as_str(), "self" | "crate" | "super");
        let std_module = matches!(segs[0].name.as_str(), "std" | "core" | "alloc")
            && segs.iter().all(|s| s.name.starts_with(|c: char| c.is_ascii_lowercase()));
        if module_keyword || std_module {
            if let Some(name) = last.args.iter().find_map(|arg| match arg {
                GArg::Bind(name, _) => Some(name),
                _ => None,
            }) {
                let at = (st + 1..self.i).find(|&i| self.toks[i].kind == TokKind::Ident && self.toks[i].text == *name).unwrap_or(st);
                self.defer(at, "associated item constraints are not allowed here (E0229)");
                return Ok(());
            }
            let kind = if last.args.iter().any(|a| matches!(a, GArg::Ty(_) | GArg::Const(_))) { "type" } else { "lifetime" };
            let t = &self.toks[st];
            return Err(format!("{}:{}: {kind} arguments are not allowed on module `{}` (E0109)", t.line, t.col + 1, last.name));
        }
        Ok(())
    }

    fn bounds(&mut self) -> R<Vec<Bound>> {
        let mut v = Vec::new();
        loop {
            let b = self.bounds_one()?;
            if b.is_empty() {
                break;
            }
            v.extend(b);
            if !self.eat_punct("+") {
                break;
            }
        }
        Ok(v)
    }

    /// One bound (none when no bound starts here)
    fn bounds_one(&mut self) -> R<Vec<Bound>> {
        let mut v = Vec::new();
        if let Some(l) = self.lifetime()? {
            v.push(Bound::Lifetime(l));
        } else if self.is_open("(") {
            self.i += 1;
            let q_at = self.i;
            let q = self.eat_punct("?");
            self.relaxed_seen |= q;
            let binder = self.bound_binder(q)?;
            let at = self.i;
            if !self.fragment && self.outer_bounds == 1 && self.is_ident("use") && self.punct_at(1, "<") {
                self.defer(at, "precise capturing lists may not be parenthesized");
            }
            let p = self.hr_path(&binder)?;
            self.hr_output_check(&binder, &p, at, None)?;
            self.relaxed_trait_check(q, &p, q_at);
            v.push(Bound::Trait(q, p));
            self.expect_close(")")?;
        } else {
            let q_at = self.i;
            let q = self.eat_punct("?");
            self.relaxed_seen |= q;
            let binder = self.bound_binder(q)?;
            if self.tok(0).is_some_and(|t| t.kind == TokKind::Ident) || self.is_punct("::") {
                let at = self.i;
                if !self.fragment && self.outer_bounds == 1 && self.in_params && self.is_ident("use") && self.punct_at(1, "<") {
                    self.defer(at, "`use<...>` precise capturing syntax not allowed in argument-position `impl Trait`");
                }
                let p = self.hr_path(&binder)?;
                self.hr_output_check(&binder, &p, at, None)?;
                self.relaxed_trait_check(q, &p, q_at);
                v.push(Bound::Trait(q, p));
            }
        }
        Ok(v)
    }

    /// `?Send`: rustc's "bound modifier `?` can only be applied to `Sized`", at the `?`. Not in a macro's fragment
    fn relaxed_trait_check(&mut self, relaxed: bool, p: &Path, at: usize) {
        if relaxed && !self.fragment && p.segs.last().is_some_and(|s| s.name != "Sized") {
            self.defer(at, "bound modifier `?` can only be applied to `Sized`");
        }
    }

    /// The deferred error at a position (a path's), as [`Parser::defer`] at a token
    fn defer_pos(&mut self, pos: Pos, msg: &str) {
        if self.deferred.is_none() && pos.line != 0 {
            self.deferred = Some(format!("{}:{}: {msg}", pos.line, pos.col + 1));
        }
    }

    /// E0203: one relaxed bound written twice for a type parameter, in its list (`T: ?Sized + ?Sized`) or with the
    /// where clause's (`<T: ?Sized>() where T: ?Sized`), at the first, as rustc reports it. Not in a macro's fragment,
    /// and only once a relaxed bound has been read
    #[inline]
    fn relaxed_duplicates(&mut self, g: &Generics) {
        if self.relaxed_seen {
            self.relaxed_duplicates_of(g);
        }
    }

    #[cold]
    #[inline(never)]
    fn relaxed_duplicates_of(&mut self, g: &Generics) {
        if self.fragment || self.deferred.is_some() {
            return;
        }
        let relaxed = |bs: &[Bound]| bs.iter().any(|b| matches!(b, Bound::Trait(true, _)));
        if !g.params.iter().any(|p| matches!(p, GParam::Ty(_, bs, _) if relaxed(bs))) && !g.preds.iter().any(|(_, bs)| relaxed(bs)) {
            return;
        }
        for param in &g.params {
            let GParam::Ty(n, bs, _) = param else { continue };
            let own = g.preds.iter().filter(|(t, _)| matches!(t, Ty::Path(None, p) if !p.global && p.segs.len() == 1
                && p.segs[0].name == *n && p.segs[0].args.is_empty() && p.segs[0].fn_args.is_none()));
            let mut seen: Vec<(&str, Pos)> = vec![];
            for b in bs.iter().chain(own.flat_map(|(_, bs)| bs)) {
                let Bound::Trait(true, p) = b else { continue };
                let Some(s) = p.segs.last() else { continue };
                if let Some(&(_, first)) = seen.iter().find(|(name, _)| *name == s.name) {
                    let msg = format!("duplicate relaxed `{}` bounds (E0203)", s.name);
                    return self.defer_pos(first, &msg);
                }
                seen.push((&s.name, p.pos));
            }
        }
    }

    /// A bound's binder (`for<'a>`), after its modifier (`?`) if any: rustc's parser wants the binder first, and a where
    /// clause's predicate with a binder of its own takes none in its bounds (E0316)
    fn bound_binder(&mut self, modifier: bool) -> R<Vec<GArg>> {
        if !self.is_ident("for") {
            return Ok(vec![]);
        }
        if modifier {
            return Err(self.err_plain("`for<...>` binder should be placed before trait bound modifiers"));
        }
        if self.pred_binder && !self.fragment {
            return Err(self.err_plain("nested quantification of lifetimes (E0316)"));
        }
        self.i += 1;
        self.binder_args()
    }

    fn binder_args(&mut self) -> R<Vec<GArg>> {
        if self.fragment && self.is_punct("<") {
            let defaults = std::mem::take(&mut self.gdefaults);
            let binders = self.generics();
            self.gdefaults = defaults;
            return Ok(binders?.params.into_iter().filter_map(|param| match param {
                GParam::Lifetime(name) => Some(GArg::Lifetime(name)),
                _ => None,
            }).collect());
        }
        self.expect_punct("<")?;
        self.generic_args()
    }

    /// A bound's path, with its binder's lifetimes a frame of `hr_frames` while its arguments are read when the bound
    /// is an `impl` / `dyn` type's
    /// (the bounds in its arguments, `Item: for<'c> B<'c>`, are not the where clause's predicate's: pred_binder is off
    /// there)
    fn hr_path(&mut self, binder: &[GArg]) -> R<Path> {
        let pb = std::mem::replace(&mut self.pred_binder, false);
        let lts: Vec<String> = binder.iter().filter_map(|a| if let GArg::Lifetime(l) = a { Some(l.clone()) } else { None }).collect();
        let framed = !lts.is_empty() && self.outer_bounds != 0;
        if framed {
            self.hr_frames.push((lts.clone(), self.outer_bounds, self.in_params));
        }
        let mut r = self.path(true);
        if framed {
            self.hr_frames.pop();
        }
        // (`dyn for<'b> Fn(&'b u8)` is `dyn Fn(&u8)`: the binder's lifetimes erased where elision gives the same
        // signature, so both are one type (codegen/issue-55976))
        if framed && self.outer_bounds == 2 {
            if let Ok(p) = &mut r {
                if let Some(seg) = p.segs.last_mut() {
                    erase_elidable_binder(seg, &lts);
                }
            }
        }
        self.pred_binder = pb;
        r
    }

    pub fn ty(&mut self) -> R<Ty> {
        self.ty_inner(true)
    }

    fn ty_no_bounds(&mut self) -> R<Ty> {
        self.ty_inner(false)
    }

    /// A receiver parses as a function pointer parameter before AST validation.
    #[cold]
    fn fragment_fn_param(&mut self) -> R<Ty> {
        let start = self.i;
        if self.eat_punct("&") {
            self.lifetime()?;
        }
        self.eat_ident("mut");
        if self.eat_ident("self") {
            return if self.eat_punct(":") { self.ty() } else { Ok(Ty::Infer) };
        }
        self.i = start;
        if self.pat().is_ok() && self.is_punct(":") && !self.punct_at(0, "::") {
            self.i += 1;
            return self.ty();
        }
        self.i = start;
        self.ty()
    }

    fn ty_inner(&mut self, plus: bool) -> R<Ty> {
        if self.eat_punct("!") {
            return Ok(Ty::Never);
        }
        if self.fragment && (self.is_punct("?")
            || self.tok(0).is_some_and(|t| t.kind == TokKind::Lifetime) && self.punct_at(1, "+"))
        {
            let bounds = self.bounds()?;
            if bounds.is_empty() {
                return Err(self.err("expected a type bound"));
            }
            return Ok(Ty::Dyn(bounds));
        }
        // (a higher-ranked type `for<'a> fn(&'a u8)` / `for<'a> Fn(&'a T)`: the binder is dropped)
        if self.is_ident("for") && self.punct_at(1, "<") {
            self.i += 1;
            let mut binder: Vec<String> = vec![];
            if self.fragment {
                self.binder_args()?;
            } else {
                self.i += 1;
                // A lifetime parameter may have bounds. Other kinds of parameters are checked after parsing.
                while !self.eat_close_angle() {
                    if let Some(l) = self.lifetime()? {
                        binder.push(l);
                        if self.eat_punct(":") {
                            let at = self.i;
                            while self.lifetime()?.is_some() {
                                if !self.eat_punct("+") {
                                    break;
                                }
                            }
                            if self.i > at {
                                self.defer(at, "bounds cannot be used in this context");
                            }
                        }
                    } else if self.tok(0).is_some_and(|t| t.kind == TokKind::Ident) {
                        self.defer(self.i, "only lifetime parameters can be used in this context");
                        self.i += 1;
                    } else {
                        return Err(self.err_plain("expected one of `#`, `>`, `const`, identifier, or lifetime"));
                    }
                    if !self.eat_punct(",") && !self.punct_at(0, ">") {
                        return Err(self.err("expected one of `,`, `:`, or `>`"));
                    }
                }
            }
            if self.is_ident("dyn") || self.is_ident("impl") {
                return Err(self.err("`for<...>` expected after `dyn` / `impl`, not before"));
            }
            let at = self.i;
            let t = self.ty_inner(plus)?;
            // (E0581: a lifetime the fn pointer type's binder declares that its result names but none of its
            // parameters: no call can choose it (`for<'a> fn() -> &'a u32`). At the result's first use of it)
            if !self.fragment && let Ty::Fn(ps, r, _) = &t {
                if let Some(l) = binder.iter().find(|l| crate::regions::mentions_lt(r, l) && !ps.iter().any(|p| crate::regions::constrains_lt(p, l))) {
                    let arrow = (at..self.i).find(|&k| self.toks[k].text == "-" && self.toks.get(k + 1).is_some_and(|t| t.text == ">"));
                    let pos = arrow.and_then(|a| (a..self.i).find(|&k| self.toks[k].kind == TokKind::Lifetime && self.toks[k].text == *l)).and_then(|k| self.toks.get(k));
                    let (line, col) = pos.map_or((0, 0), |t| (t.line, t.col + 1));
                    return Err(format!("{line}:{col}: return type references lifetime `{l}`, which is not constrained by the fn input types (E0581)"));
                }
            }
            return Ok(t);
        }
        if self.is_punct("&") {
            // `&&T` is two &s
            if self.punct_at(0, "&&") {
                // (read the first &, and read from the second & on as the inner reference type)
                self.i += 1;
                self.toks[self.i].joint = false;
                let inner = self.ty_inner(plus)?;
                return Ok(Ty::Ref(None, false, Box::new(inner)));
            }
            self.i += 1;
            return self.ty_ref_rest().map(|t| t);
        }
        if self.eat_punct("*") {
            let m = if self.eat_ident("mut") {
                true
            } else if self.eat_ident("const") {
                false
            } else {
                // (`*T`, `**const T`: a raw pointer type says `const` or `mut`, rustc's error at the `*`)
                return Err(self.bare_pointer_err());
            };
            return Ok(Ty::Ptr(m, Box::new(self.ty_no_bounds()?)));
        }
        if self.is_open("[") {
            self.i += 1;
            let t = self.ty()?;
            if self.eat_punct(";") {
                let n = self.array_length(true)?;
                self.expect_close("]")?;
                return Ok(Ty::Array(Box::new(t), Box::new(n)));
            }
            self.expect_close("]")?;
            return Ok(Ty::Slice(Box::new(t)));
        }
        if self.is_open("(") {
            self.i += 1;
            // (a macro call in a type position, expanded as `({ T })`)
            if self.is_open("{") {
                self.i += 1;
                let t = self.ty()?;
                self.expect_close("}")?;
                self.expect_close(")")?;
                return Ok(t);
            }
            let mut v = Vec::new();
            let mut comma = false;
            while !self.is_close() {
                v.push(self.ty()?);
                comma = self.eat_punct(",");
                if !comma {
                    break;
                }
            }
            self.expect_close(")")?;
            if v.len() == 1 && !comma {
                let ty = v.pop().unwrap();
                if self.fragment && plus && self.eat_punct("+") {
                    let mut bounds = Vec::new();
                    if let Ty::Path(None, path) = ty {
                        bounds.push(Bound::Trait(false, path));
                    }
                    bounds.extend(self.bounds()?);
                    return Ok(Ty::Dyn(bounds));
                }
                return Ok(ty);
            }
            return Ok(Ty::Tuple(v));
        }
        if self.is_ident("_") {
            self.i += 1;
            return Ok(Ty::Infer);
        }
        if self.is_ident("impl") {
            let at = self.i;
            self.i += 1;
            let saved = (std::mem::replace(&mut self.outer_bounds, 1), std::mem::replace(&mut self.pred_binder, false));
            let bs = self.bounds();
            self.outer_bounds = saved.0;
            self.pred_binder = saved.1;
            let bs = bs?;
            if !self.fragment && self.deferred.is_none() {
                // An opaque type can appear in an associated type equality, but not
                // in the positional type arguments of an enclosing opaque's bound.
                let nested = bs.iter().filter_map(|bound| match bound {
                    Bound::Trait(_, path) => Some(path),
                    _ => None,
                }).flat_map(|path| &path.segs).find_map(|segment| {
                    segment.args.iter().find_map(|arg| match arg {
                        GArg::Ty(ty) => opaque_bound_pos(ty),
                        _ => None,
                    }).or_else(|| segment.fn_args.as_ref()?.0.iter().find_map(opaque_bound_pos))
                });
                self.defer_opaque_type(at + 1, nested, "nested `impl Trait` is not allowed");
            }
            // (E0657: an `impl` type in the arguments of an outer `impl` / `dyn` type's higher-ranked bound that names
            // its binder's lifetime (`impl for<'a> Foo<'a, Assoc = impl Sized + 'a>`): the hidden type cannot capture
            // a lifetime that is a different one for each use of the bound. In an argument's `impl` type, rustc says
            // the lifetimes it may name are the fn's or the impl's)
            if self.deferred.is_none() {
                let hit = self.hr_frames.iter().rev().find(|(lts, _, _)| lts.iter().any(|l| crate::regions::mentions_lt(&Ty::Impl(bs.clone()), l)));
                if let Some(&(_, outer, params)) = hit {
                    let msg = match (outer, params) {
                        (2, _) => "`impl Trait` cannot capture higher-ranked lifetime from `dyn` type (E0657)",
                        (_, true) => "`impl Trait` can only mention lifetimes from an fn or impl",
                        _ => "`impl Trait` cannot capture higher-ranked lifetime from outer `impl Trait` (E0657)",
                    };
                    if let Some(t) = self.toks.get(at) {
                        self.deferred = Some(format!("{}:{}: {msg}", t.line, t.col + 1));
                    }
                }
            }
            return Ok(Ty::Impl(bs));
        }
        if self.is_ident("dyn") {
            self.i += 1;
            let saved = (std::mem::replace(&mut self.outer_bounds, 2), std::mem::replace(&mut self.pred_binder, false));
            let bs = if plus || self.is_ident("for") || self.is_open("(") {
                // (`&dyn for<'a> Fn(&'a u8)` / `&dyn (Tr)`: one bound, `+` is not taken without `plus`)
                let mut bs = self.bounds_one();
                if plus && bs.is_ok() && self.eat_punct("+") {
                    bs = bs.and_then(|mut v| {
                        v.extend(self.bounds()?);
                        Ok(v)
                    });
                }
                bs
            } else {
                self.path(true).map(|p| vec![Bound::Trait(false, p)])
            };
            self.outer_bounds = saved.0;
            self.pred_binder = saved.1;
            let bs = bs?;
            if !self.fragment && !bs.iter().any(|b| matches!(b, Bound::Trait(..))) {
                return Err(self.err("at least one trait is required for an object type"));
            }
            if !self.fragment {
                // AST validation rejects an associated type bound here. An equality such as
                // `Output = impl Tr` uses the same AST node, but does not have this restriction.
                let atb = bs.iter().any(|b| matches!(b, Bound::Trait(_, p) if p.segs.iter().any(|s| s.args.iter().any(|a| matches!(a, GArg::Bind(n, Ty::Impl(_)) if bind_is_bound(s, n))))));
                if atb {
                    return Err(self.err("associated type bounds are not allowed in `dyn` types"));
                }
            }
            return Ok(Ty::Dyn(bs));
        }
        let safe_fn = self.fragment && self.is_ident("safe") && self.peek_ident(1, "fn");
        if self.is_ident("fn") || self.is_ident("unsafe") || self.is_ident("extern") || safe_fn {
            self.i += usize::from(safe_fn);
            let is_unsafe = self.eat_ident("unsafe");
            let mut foreign_abi = self.eat_ident("extern");
            if foreign_abi && let Some(abi) = self.tok(0).filter(|t| t.kind == TokKind::Lit) {
                foreign_abi = crate::cfg::str_value(&abi.text).as_deref() != Some("Rust");
                self.i += 1;
            }
            if !self.eat_ident("fn") {
                return Err(self.err("expected `fn`"));
            }
            self.expect_open("(")?;
            let mut c_variadic = false;
            let mut ps = Vec::new();
            while !self.is_close() {
                if self.is_punct("#") {
                    self.attrs()?;
                }
                let variadic = self.punct_at(0, "...");
                let named = self.tok(0).is_some_and(|t| t.kind == TokKind::Ident)
                    && self.punct_at(1, ":") && !self.punct_at(1, "::");
                if named {
                    self.i += 2;
                }
                // A variadic parameter's position is checked after configuration.
                if variadic || self.fragment && named && self.punct_at(0, "...") {
                    c_variadic = true;
                    self.i += 3;
                    if self.fragment && self.eat_punct(",") {
                        continue;
                    }
                    break;
                }
                let param = if self.fragment { self.fragment_fn_param()? } else { self.ty()? };
                ps.push(param);
                if !self.eat_punct(",") {
                    break;
                }
            }
            self.expect_close(")")?;
            let ret = if self.eat_punct("->") { self.ty_no_bounds()? } else { Ty::Tuple(Vec::new()) };
            // Preserve the difference between fn(&T) -> View and
            // fn(&T) -> View<'static> through monomorphization. By
            // TypeId::of::<T>(), the written type is no longer available.
            let static_adt_output = ps.iter().any(|t| matches!(t, Ty::Ref(lt, ..) if lt.as_deref() != Some("'static")))
                && matches!(&ret, Ty::Path(None, path) if path.segs.last().is_some_and(|seg|
                    !seg.args.is_empty() && seg.args.iter().all(|a| matches!(a, GArg::Lifetime(lt) if lt == "'static"))));
            return Ok(Ty::Fn(ps, Box::new(ret), crate::types::FnQualifiers { variadic: c_variadic, static_adt_output, foreign_abi, is_unsafe }));
        }
        if self.is_punct("<") {
            // `<T as Trait>::Name`
            let (q, mut path) = self.qualified_path_prefix()?;
            while self.eat_punct("::") {
                let n = self.ident()?;
                // (`<T as Tr>::Gat<'a>`: the arguments of a generic associated type)
                let args = if self.eat_punct("<") { self.generic_args()? } else { Vec::new() };
                path.segs.push(Seg { name: n, args, fn_args: None, text: String::new() });
            }
            return Ok(Ty::Path(Some(Box::new(q)), path));
        }
        if self.tok(0).is_some_and(|t| t.kind == TokKind::Ident) || self.is_punct("::") {
            let p = self.path(true)?;
            if self.is_punct("!") && !self.punct_at(0, "!=") && self.tok(1).is_some_and(|t| t.kind == TokKind::Open) {
                self.i += 1;
                return Ok(Ty::Macro(self.group_text()?));
            }
            if plus && self.is_punct("+") && !self.punct_at(0, "+=") {
                let mut bs = vec![Bound::Trait(false, p)];
                self.i += 1;
                bs.extend(self.bounds()?);
                return Ok(Ty::Dyn(bs));
            }
            return Ok(Ty::Path(None, p));
        }
        Err(self.err("expected a type"))
    }

    /// The portion in angle brackets in `<T as Trait>::Item` or `<T>::item`.
    fn qualified_path_prefix(&mut self) -> R<(Ty, Path)> {
        self.i += 1;
        let start = self.i;
        let qualifier = self.ty()?;
        let mut path = Path { call_origin: None, global: false, segs: Vec::new(), pos: self.pos() };
        if self.eat_ident("as") {
            let at = self.i;
            path = self.path(true)?;
            if !self.fragment {
                constraint_check(&self.toks[..self.i], &path, at)?;
            }
        }
        if !self.eat_close_angle() {
            return Err(self.err("expected `>`"));
        }
        if !self.fragment && self.deferred.is_none() {
            let opaque = opaque_bound_pos(&qualifier).or_else(|| path_opaque_bound_pos(&path));
            self.defer_opaque_type(start, opaque, "`impl Trait` is not allowed in paths");
        }
        Ok((qualifier, path))
    }

    fn defer_opaque_type(&mut self, start: usize, bound: Option<Pos>, message: &str) {
        let Some(bound) = bound else { return };
        // The AST retains the first trait bound's position. Find its `impl`
        // keyword so the diagnostic also follows types split across lines.
        let tokens = &self.toks[start..self.i];
        let end = tokens.partition_point(|token| {
            let pos = self.shift(token.line, token.col);
            (pos.line, pos.col) < (bound.line, bound.col)
        });
        if let Some(index) = tokens[..end].iter().rposition(|token| token.kind == TokKind::Ident && token.text == "impl" && !token.is_raw()) {
            self.defer(start + index, message);
        }
    }

    fn ty_ref_rest(&mut self) -> R<Ty> {
        let l = self.lifetime()?;
        let m = self.eat_ident("mut");
        Ok(Ty::Ref(l, m, Box::new(self.ty_no_bounds()?)))
    }

    // ------------------------------------------------ Patterns

    fn pat(&mut self) -> R<Pat> {
        self.pat_with_rest(false, false)
    }

    fn pat_with_rest(&mut self, allow_rest: bool, allow_bound_rest: bool) -> R<Pat> {
        let leading_bar = self.eat_punct("|");
        let first_token = self.i;
        let p0 = self.pos();
        let first = self.pat_one()?;
        if !self.is_punct("|") || self.punct_at(0, "||") {
            self.check_rest_pattern(&first, first_token, allow_rest && !leading_bar, allow_bound_rest && !leading_bar)?;
            self.no_double_binding(&first)?;
            return Ok(first);
        }
        self.check_rest_pattern(&first, first_token, false, false)?;
        let mut v = vec![first];
        let mut at = vec![p0];
        while self.is_punct("|") && !self.punct_at(0, "||") {
            let pipe = self.pos();
            self.i += 1;
            if self.at_end() || self.is_close() || self.is_ident("if") || self.is_ident("in")
                || self.is_punct(",") || self.is_punct(";") || self.is_punct("=")
                || self.is_punct(":") && !self.punct_at(0, "::")
            {
                return Err(format!("{}:{}: a trailing `|` is not allowed in an or-pattern", pipe.line, pipe.col + 1));
            }
            let first_token = self.i;
            at.push(self.pos());
            let alternative = self.pat_one()?;
            self.check_rest_pattern(&alternative, first_token, false, false)?;
            v.push(alternative);
        }
        let p = Pat::Or(v, at);
        self.no_double_binding(&p)?;
        Ok(p)
    }

    /// Function parameters and let statements require explicit grouping for top-level alternatives.
    fn check_top_alt(&self, pattern: &Pat, start: usize, message: &str) -> R<()> {
        let token = &self.toks[start];
        if !matches!(pattern, Pat::Or(..)) && token.text != "|" {
            return Ok(());
        }
        let at = self.shift(token.line, token.col);
        // A parenthesized pattern has its first alternative after the opening delimiter.
        if token.text == "|" || matches!(pattern, Pat::Or(_, alternatives) if alternatives.first() == Some(&at)) {
            return Err(format!("{}:{}: {message}", at.line, at.col + 1));
        }
        Ok(())
    }

    /// A sequence allows a direct rest. A slice also allows a binding of that rest.
    fn check_rest_pattern(&self, pat: &Pat, first: usize, allow_rest: bool, allow_bound_rest: bool) -> R<()> {
        if self.fragment {
            return Ok(());
        }
        let mut inner = pat;
        while let Pat::Ident(_, _, _, Some(sub)) | Pat::Ref(_, sub) = inner {
            inner = sub;
        }
        if !matches!(inner, Pat::Rest) || allow_rest && matches!(pat, Pat::Rest)
            || allow_bound_rest && matches!(pat, Pat::Ident(_, _, _, Some(sub)) if matches!(**sub, Pat::Rest))
        {
            return Ok(());
        }
        Err(self.rest_pattern_error(first, "`..` patterns are not allowed here"))
    }

    #[cold]
    fn rest_pattern_error(&self, first: usize, message: &str) -> String {
        let at = (first..self.i).find(|&i| {
            self.toks[i].kind == TokKind::Punct && self.toks[i].text == "." && self.toks[i].joint
                && self.toks.get(i + 1).is_some_and(|token| token.text == ".")
        }).unwrap_or(first);
        let t = &self.toks[at];
        let at = self.shift(t.line, t.col);
        format!("{}:{}: {message}", at.line, at.col + 1)
    }

    /// E0416: a name bound twice in one pattern (`(x, x)`); the alternatives of `|` bind the same names
    fn no_double_binding(&self, p: &Pat) -> R<()> {
        if self.fragment || self.no_dup_check {
            return Ok(());
        }
        // (most patterns bind one name or none: no set for them)
        if matches!(p, Pat::Ident(_, _, _, None) | Pat::Wild | Pat::Rest | Pat::Lit(_) | Pat::Path(_) | Pat::Range(..) | Pat::Macro(_)) {
            return Ok(());
        }
        let mut seen = crate::fxhash::FxSet::default();
        if let Some(n) = double_binding(p, &mut seen) {
            return Err(self.err(&format!("identifier `{n}` is bound more than once in the same pattern (E0416)")));
        }
        Ok(())
    }

    /// A closure parameter (`|` is used as the delimiter, so no or-patterns are taken)
    fn pat_no_or(&mut self) -> R<Pat> {
        let start = self.i;
        let pat = self.pat_one()?;
        self.check_rest_pattern(&pat, start, false, false)?;
        Ok(pat)
    }

    fn pat_list(&mut self, kind: &str) -> R<(Vec<Pat>, bool)> {
        let slice = kind == "slice";
        let mut v = Vec::new();
        let mut has_rest = false;
        let mut comma = false;
        while !self.is_close() {
            let start = self.i;
            let p = self.pat_with_rest(true, slice)?;
            if !self.fragment {
                let rest = match &p {
                    Pat::Ident(_, _, _, Some(b)) if slice => &**b,
                    p => p,
                };
                if matches!(rest, Pat::Rest) && std::mem::replace(&mut has_rest, true) {
                    return Err(self.rest_pattern_error(start, &format!("`..` can only be used once per {kind} pattern")));
                }
                // (`[a @ 3.., ..]`: a nightly feature)
                if slice && matches!(rest, Pat::Range(Some(_), None, _)) {
                    return Err(self.err("`X..` patterns in slices are experimental"));
                }
            }
            v.push(p);
            comma = self.eat_punct(",");
            if !comma {
                break;
            }
        }
        self.expect_close(if slice { "]" } else { ")" })?;
        Ok((v, comma))
    }

    fn pat_range_end(&mut self) -> R<Option<Box<Expr>>> {
        if self.is_close() || self.is_punct(",") || self.is_punct("|") || self.is_punct("=") || self.is_ident("if") {
            return Ok(None);
        }
        Ok(Some(Box::new(self.pat_lit_expr()?)))
    }

    fn check_literal_suffix(&self, text: &str) -> R<()> {
        // (most number literals are one digit or digits only: no suffix to look at)
        let tb = text.as_bytes();
        let suffixed = tb.len() > 1 && tb[0].is_ascii_digit() && tb.iter().any(|c| c.is_ascii_alphabetic());
        if let Some(sfx) = if suffixed { bad_num_suffix(text) } else { None } {
            let base = match text.get(..2) {
                Some("0b") => 2,
                Some("0o") => 8,
                _ => 0,
            };
            // (`0b121`: a digit the base does not have; `0XFF`: an uppercase base prefix before digits of it)
            let upper = text.get(..2).and_then(|p| match p {
                "0X" => Some(16),
                "0O" => Some(8),
                "0B" => Some(2),
                _ => None,
            });
            if base > 0 && sfx.starts_with(|c: char| c.is_ascii_digit()) {
                return Err(self.err(&format!("invalid digit for a base {base} literal")));
            }
            if !self.fragment {
                if upper.is_some_and(|r| !text[2..].is_empty() && text[2..].chars().all(|c| c == '_' || c.to_digit(r).is_some())) {
                    return Err(self.err("invalid base prefix for number literal"));
                }
                return Err(self.err(&format!("invalid suffix `{sfx}` for number literal")));
            }
        }
        Ok(())
    }

    fn pat_lit_expr(&mut self) -> R<Expr> {
        let p0 = self.pos();
        if self.is_punct("<") && (self.fragment || !self.punct_at(0, "<<")) {
            return self.primary_expr(false);
        }
        if self.eat_punct("-") {
            let lp = self.pos();
            let t = self.tok(0).ok_or_else(|| self.err("expected a literal"))?.text.to_string();
            self.check_literal_suffix(&t)?;
            self.i += 1;
            return Ok(Expr::Unary("-".to_string(), Box::new(Expr::Lit(t, lp)), Span { start: p0, at: p0 }));
        }
        if self.tok(0).is_some_and(|t| t.kind == TokKind::Lit) {
            let t = self.toks[self.i].text.to_string();
            self.check_literal_suffix(&t)?;
            self.i += 1;
            return Ok(Expr::Lit(t, p0));
        }
        let p = self.path(false)?;
        Ok(Expr::Path(None, p))
    }

    fn range_pat(&self, lo: Option<Box<Expr>>, hi: Option<Box<Expr>>, incl: bool) -> R<Pat> {
        let is_str = |e: &Option<Box<Expr>>| matches!(e.as_deref(), Some(Expr::Lit(t, _)) if t.starts_with('"') || t.starts_with("b\"") || t.starts_with('r'));
        if !self.fragment && (is_str(&lo) || is_str(&hi)) {
            return Err(self.err("only `char` and numeric types are allowed in range patterns"));
        }
        if !self.fragment && hi.is_some()
            && self.tok(0).is_some_and(|t| matches!(t.text.as_ref(), "+" | "-" | "*" | "/" | "%" | "^"))
        {
            return Err(self.err_plain("expected a pattern range bound, found an expression"));
        }
        Ok(Pat::Range(lo, hi, incl))
    }

    fn pat_one(&mut self) -> R<Pat> {
        let p = self.pat_atom()?;
        // Ranges `a..=b` / `a..`
        if self.punct_at(0, "..=") || self.punct_at(0, "...") {
            let lo = match p {
                Pat::Lit(e) => e,
                Pat::Path(pa) => Box::new(Expr::Path(None, pa)),
                Pat::Ident(false, false, n, None) => Box::new(Expr::Path(None, Path { call_origin: None, global: false, segs: vec![Seg { name: n, args: Vec::new(), fn_args: None, text: String::new() }], pos: Default::default() })),
                Pat::Ref(..) => return Err(self.err_plain("the range pattern here has ambiguous interpretation; add parentheses to clarify the precedence")),
                _ => return Err(self.err("bad range pattern")),
            };
            self.i += 3;
            let hi = self.pat_range_end()?;
            if hi.is_none() {
                return Err(no_end_err(&self.toks, self.i - 3));
            }
            return self.range_pat(Some(lo), hi, true);
        }
        if self.punct_at(0, "..") && !self.punct_at(0, "...") {
            let lo = match p {
                Pat::Lit(e) => e,
                Pat::Path(pa) => Box::new(Expr::Path(None, pa)),
                Pat::Ident(false, false, n, None) => Box::new(Expr::Path(None, Path { call_origin: None, global: false, segs: vec![Seg { name: n, args: Vec::new(), fn_args: None, text: String::new() }], pos: Default::default() })),
                _ => return Ok(p),
            };
            self.i += 2;
            let hi = self.pat_range_end()?;
            return self.range_pat(Some(lo), hi, false);
        }
        Ok(p)
    }

    fn pat_atom(&mut self) -> R<Pat> {
        if self.fragment && self.eat_ident("box") {
            // Only the syntax is checked in a fragment. Active box patterns are unsupported.
            return self.pat_atom();
        }
        if self.is_ident("_") {
            self.i += 1;
            return Ok(Pat::Wild);
        }
        if self.punct_at(0, "..=") {
            self.i += 3;
            let hi = self.pat_lit_expr()?;
            return self.range_pat(None, Some(Box::new(hi)), true);
        }
        if self.punct_at(0, "..") {
            self.i += 2;
            // (a half-open range `..5` / `..-7` / `..MAX`; `..` alone is the rest)
            if self.tok(0).is_some_and(|t| t.kind == TokKind::Lit || (t.kind == TokKind::Ident && t.text != "if"))
                || self.is_punct("-") || self.punct_at(0, "::")
                || self.is_punct("<") && (self.fragment || !self.punct_at(0, "<<"))
            {
                let hi = self.pat_lit_expr()?;
                return self.range_pat(None, Some(Box::new(hi)), false);
            }
            return Ok(Pat::Rest);
        }
        if self.is_punct("&") {
            if self.punct_at(0, "&&") {
                self.i += 1;
                self.toks[self.i].joint = false;
                // (read from the second `&`: `&&x` is Ref(Ref(x)))
                let inner = self.pat_atom()?;
                return Ok(Pat::Ref(false, Box::new(inner)));
            }
            self.i += 1;
            return self.pat_ref_rest();
        }
        if self.is_open("(") {
            let open = self.i;
            self.i += 1;
            // (a macro call in a pattern position, expanded as `({ p })`)
            if self.is_open("{") {
                self.i += 1;
                let p = self.pat()?;
                self.expect_close("}")?;
                self.expect_close(")")?;
                return Ok(p);
            }
            let (mut v, comma) = self.pat_list("tuple")?;
            if v.len() == 1 && !comma && !matches!(v[0], Pat::Rest) {
                let pattern = v.pop().unwrap();
                if self.parens.is_some() {
                    let prev = |n| open.checked_sub(n).map_or("", |i| self.toks[i].text.as_ref());
                    // A second enclosing group keeps an or-pattern grouped even if the
                    // outer parentheses are dropped. Separate groups on each side of | do not.
                    let nested = matches!(pattern, Pat::Or(..)) && self.toks[open + 1].text == "(" && self.toks[self.i - 2].text == ")"
                        && self.toks[open + 2..self.i - 2].iter().try_fold(1i32, |depth, t| {
                            let d = depth + i32::from(t.text == "(") - i32::from(t.text == ")");
                            (d > 0).then_some(d)
                        }) == Some(1);
                    let prefix = matches!(prev(1), "&" | "@") || prev(1) == "mut" && prev(2) == "&";
                    let needed = match &pattern {
                        Pat::Range(..) | Pat::Rest => true,
                        Pat::Or(..) => !nested && (prefix || !(self.punct_at(0, "=>") || self.is_ident("if") || prev(1) == "let" && matches!(prev(2), "if" | "while"))),
                        Pat::Ident(false, true, _, _) => prev(1) == "&",
                        _ => false,
                    };
                    if !needed { self.parens.as_mut().unwrap().patterns.push(self.toks[open].lo as usize); }
                }
                return Ok(pattern);
            }
            return Ok(Pat::Tuple(v));
        }
        if self.is_open("[") {
            self.i += 1;
            return Ok(Pat::Slice(self.pat_list("slice")?.0));
        }
        if self.tok(0).is_some_and(|t| t.kind == TokKind::Lit) || self.is_punct("-") {
            return Ok(Pat::Lit(Box::new(self.pat_lit_expr()?)));
        }
        // (a qualified path to a constant, `<T as Tr>::C`)
        if self.is_punct("<") && (self.fragment || !self.punct_at(0, "<<")) {
            return Ok(Pat::Lit(Box::new(self.primary_expr(false)?)));
        }
        // (`true` / `false` are literal patterns)
        if (self.is_ident("true") || self.is_ident("false")) && !self.punct_at(1, "::") {
            let lp = self.pos();
            let t = self.toks[self.i].text.to_string();
            self.i += 1;
            return Ok(Pat::Lit(Box::new(Expr::Lit(t, lp))));
        }
        if self.is_ident("ref") || self.is_ident("mut") {
            let r = self.eat_ident("ref");
            let m = self.eat_ident("mut");
            let n = self.decl_ident()?;
            let sub = if self.eat_punct("@") { Some(Box::new(self.pat_one()?)) } else { None };
            return Ok(Pat::Ident(r, m, n, sub));
        }
        let start = self.i;
        let path = self.path(false)?;
        if let [owner, _, ..] = path.segs.as_slice()
            && !owner.args.is_empty() && !path.global
            && (crate::types::Ty::prim(&owner.name).is_some() || owner.name == "str")
            && let Some(arg) = self.toks[start..self.i].get(4)
        {
            // The first argument follows the builtin name and the three
            // tokens of the turbofish opener.
            return Err(format!("{}:{}: {}", arg.line, arg.col + 1, crate::ast_types::builtin_args_err(owner)));
        }
        if self.is_punct("!") {
            self.i += 1;
            if path.literal_macro_name().is_some() {
                let span = Span { start: path.pos, at: self.pos() };
                let group = self.group_text_laid_out()?;
                return Ok(Pat::Lit(Box::new(Expr::Macro(path, group, span))));
            }
            return Ok(Pat::Macro(self.group_text()?));
        }
        if self.is_open("(") {
            self.i += 1;
            return Ok(Pat::TupleStruct(path, self.pat_list("tuple struct")?.0));
        }
        if self.is_open("{") {
            self.i += 1;
            let mut fs = Vec::new();
            let mut rest = false;
            while !self.is_close() {
                let attributed = self.is_punct("#");
                if attributed {
                    self.attrs()?;
                }
                if self.punct_at(0, "..") {
                    if attributed {
                        return Err(self.err_plain("expected identifier, found `..`"));
                    }
                    self.i += 2;
                    rest = true;
                    break;
                }
                let at = self.i;
                let r = self.eat_ident("ref");
                let m = self.eat_ident("mut");
                let n = match self.tok(0) {
                    Some(t) if t.kind == TokKind::Lit && !r && !m && self.punct_at(1, ":")
                        && t.text.as_bytes()[0].is_ascii_digit() =>
                    {
                        let name = t.text.to_string();
                        self.i += 1;
                        name
                    }
                    _ => self.decl_ident()?,
                };
                // (`Foo { ref x: pat }`: a binding mode is the shorthand's, so no `:` follows it, rustc's "expected `,`"
                // at the `:`)
                if (r || m) && self.is_punct(":") && !self.punct_at(1, ":") {
                    return Err(self.err_plain("expected `,`"));
                }
                // (`Foo { a: _, a: _ }`: a field the pattern names twice, E0025 at the second, whatever the type
                // (the type check would see the struct's fields first: "pattern does not mention all fields"))
                let fname = field_name(n.clone());
                if fs.iter().any(|(f, _): &(String, Pat)| *f == fname) {
                    let t = &self.toks[at];
                    return Err(format!("{}:{}: field `{fname}` bound multiple times in the pattern (E0025)", t.line, t.col + 1));
                }
                if self.eat_punct(":") {
                    fs.push((field_name(n), self.pat()?));
                } else {
                    fs.push((field_name(n.clone()), Pat::Ident(r, m, n, None)));
                }
                if !self.eat_punct(",") {
                    break;
                }
            }
            self.expect_close("}")?;
            return Ok(Pat::Struct(path, fs, rest));
        }
        if path.segs.len() == 1 && !path.global && path.segs[0].args.is_empty() {
            let n = path.segs[0].name.clone();
            // (a keyword is no binding: `let extern = 0;`; `Self` / `self` are a unit struct and a receiver here)
            if reserved_kw(&n, false) {
                let t = &self.toks[self.i - 1];
                return Err(format!("{}:{}: expected identifier, found keyword `{n}`", t.line, t.col + 1));
            }
            // (`let box = 0;`: `box` starts a box pattern, whose pattern is missing)
            if n == "box" {
                return Err(self.err("expected pattern"));
            }
            if unused_kw(&n) {
                return Err(self.err(&format!("expected identifier, found reserved keyword `{n}`")));
            }
            if self.eat_punct("@") {
                return Ok(Pat::Ident(false, false, n, Some(Box::new(self.pat_one()?))));
            }
            return Ok(Pat::Ident(false, false, n, None));
        }
        Ok(Pat::Path(path))
    }

    fn pat_ref_rest(&mut self) -> R<Pat> {
        let m = self.eat_ident("mut");
        if let Some(token) = self.tok(0).filter(|token| token.kind == TokKind::Lifetime) {
            return Err(self.err_plain(&format!("unexpected lifetime `{}` in pattern", token.text)));
        }
        let inner = if self.punct_at(1, "...") { self.pat_one()? } else { self.pat_atom()? };
        Ok(Pat::Ref(m, Box::new(inner)))
    }

    // ------------------------------------------------ Expressions

    /// ss: whether struct literals may be taken (not in the x of `if x {`)
    pub fn expr(&mut self, ss: bool) -> R<Expr> {
        self.assign_expr(ss)
    }

    fn require_struct_bases(&self) -> R<()> {
        if let Some(pos) = self.struct_rests.first() {
            return Err(format!("{}:{}: base expression required after `..` (E0797)", pos.line, pos.col + 1));
        }
        Ok(())
    }

    fn assign_expr(&mut self, ss: bool) -> R<Expr> {
        let start = self.pos();
        let l = self.range_expr(ss)?;
        let Some(t) = self.tok(0) else { return Ok(l) };
        if t.kind != TokKind::Punct {
            return Ok(l);
        }
        let joint = t.joint;
        if t.text == "=" && !(joint && (self.punct_at(1, "=") || self.punct_at(1, ">"))) {
            let eq = self.pos();
            self.i += 1;
            let r = self.assign_expr(ss)?;
            // (`_ = e;` too: `{ let _ = e; }`)
            let mut assignee = &l;
            while let Expr::Paren(inner) = assignee {
                assignee = inner;
            }
            let destructuring = match assignee {
                Expr::Tuple(_) | Expr::Array(_) | Expr::Struct(..) => true,
                Expr::Call(callee, _) => matches!(&**callee, Expr::Path(None, _)),
                Expr::Range(None, None, false) => matches!(l, Expr::Paren(_)),
                Expr::Path(None, p) => p.segs.len() == 1 && p.segs[0].name == "_",
                _ => false,
            };
            if destructuring && (self.parens.is_none() || !self.struct_rests.is_empty()) {
                let e = destructure_assign(&l, &r, start, eq, &mut self.struct_rests)?;
                // The parentheses lint needs the written assignment and its original operands.
                if self.parens.is_none() {
                    // (in parentheses: an assignment, not a block, so a statement of it still needs its `;`)
                    return Ok(Expr::Paren(Box::new(e)));
                }
            }
            return Ok(Expr::Assign(Box::new(l), Box::new(r), Span { start, at: eq }));
        }
        if !joint {
            return Ok(l);
        }
        for op in ["<<=", ">>=", "+=", "-=", "*=", "/=", "%=", "^=", "&=", "|="] {
            if self.punct_at(0, op) {
                let at = self.pos();
                self.i += op.len();
                let r = self.assign_expr(ss)?;
                return Ok(Expr::AssignOp(op[..op.len() - 1].to_string(), Box::new(l), Box::new(r), Span { start, at }));
            }
        }
        Ok(l)
    }

    fn range_end_follows(&self) -> bool {
        match self.tok(0) {
            None => false,
            Some(t) => match t.kind {
                TokKind::Close => false,
                TokKind::Punct => matches!(t.text.as_ref(), "-" | "*" | "!" | "&" | "|" | "<" | ":")
                    || self.fragment && t.text == "#",
                // (`{` too: `(1..{ 2 })`; the callers do not take it where a block follows (`for i in 0.. {`))
                TokKind::Open => true,
                _ => !(t.kind == TokKind::Ident && t.text == "as"),
            },
        }
    }

    #[inline(always)]
    fn range_expr(&mut self, ss: bool) -> R<Expr> {
        if self.punct_at(0, "..") {
            let incl = self.punct_at(0, "..=");
            self.i += if incl { 3 } else { 2 };
            let hi = if self.range_end_follows() && !(self.is_open("{") && !ss) { Some(Box::new(self.bin_expr(0, ss)?)) } else { None };
            if incl && hi.is_none() {
                return Err(no_end_err(&self.toks, self.i - 3));
            }
            return Ok(Expr::Range(None, hi, incl));
        }
        let l = self.bin_expr(0, ss)?;
        if self.punct_at(0, "..") && !self.punct_at(0, "...") {
            let incl = self.punct_at(0, "..=");
            self.i += if incl { 3 } else { 2 };
            let ok = self.range_end_follows() && !(self.is_open("{") && !ss);
            if incl && !ok {
                return Err(no_end_err(&self.toks, self.i - 3));
            }
            let hi = if ok { Some(Box::new(self.bin_expr(0, ss)?)) } else { None };
            return Ok(Expr::Range(Some(Box::new(l)), hi, incl));
        }
        Ok(l)
    }

    /// The binary operator at the current position and its precedence.
    fn bin_op(&self) -> Option<(&'static str, u32)> {
        let t = self.tok(0)?;
        if t.kind != TokKind::Punct {
            return None;
        }
        let op = match t.text.as_ref() {
            "|" if t.joint && self.punct_at(1, "|") => return Some(("||", 3)),
            "&" if t.joint && self.punct_at(1, "&") => return Some(("&&", 4)),
            "=" if t.joint && self.punct_at(1, "=") => return Some(("==", 5)),
            "!" if t.joint && self.punct_at(1, "=") => return Some(("!=", 5)),
            "<" if t.joint && self.punct_at(1, "=") => return Some(("<=", 5)),
            ">" if t.joint && self.punct_at(1, "=") => return Some((">=", 5)),
            // `<<=` and `>>=` are assignments.
            "<" if t.joint && self.punct_at(1, "<") => {
                return if self.punct_at(1, "<=") { None } else { Some(("<<", 9)) };
            }
            ">" if t.joint && self.punct_at(1, ">") => {
                return if self.punct_at(1, ">=") { None } else { Some((">>", 9)) };
            }
            "<" => ("<", 5),
            ">" => (">", 5),
            "|" => ("|", 6),
            "^" => ("^", 7),
            "&" => ("&", 8),
            "+" => ("+", 10),
            "-" => ("-", 10),
            "*" => ("*", 11),
            "/" => ("/", 11),
            "%" => ("%", 11),
            _ => return None,
        };
        // A joint `=` after a single-character arithmetic or bitwise operator makes an assignment.
        if t.joint && self.punct_at(1, "=") {
            return None;
        }
        Some(op)
    }

    fn bin_expr(&mut self, min: u32, ss: bool) -> R<Expr> {
        let start = self.pos();
        let mut l = self.cast_expr(ss)?;
        loop {
            let Some((op, p)) = self.bin_op() else { break };
            if p <= min {
                break;
            }
            let at = self.pos();
            if op == "<" && self.toks[self.i].joint && self.punct_at(1, "-") {
                return Err(self.err_plain("unexpected token: `<-`"));
            }
            self.i += op.len();
            let r = self.bin_expr(p, ss)?;
            l = Expr::Binary(op.to_string(), Box::new(l), Box::new(r), Span { start, at });
        }
        Ok(l)
    }

    /// The rest of a binary expression whose first operand is l (casts of l first)
    #[cold]
    #[inline(never)]
    fn bin_continue(&mut self, mut l: Expr, start: Pos) -> R<Expr> {
        while self.is_ident("as") {
            self.i += 1;
            let t = self.cast_type()?;
            l = Expr::Cast(Box::new(l), Box::new(t));
        }
        loop {
            let Some((op, p)) = self.bin_op() else { break };
            let at = self.pos();
            if op == "<" && self.toks[self.i].joint && self.punct_at(1, "-") {
                return Err(self.err_plain("unexpected token: `<-`"));
            }
            self.i += op.len();
            let r = self.bin_expr(p, true)?;
            l = Expr::Binary(op.to_string(), Box::new(l), Box::new(r), Span { start, at });
        }
        Ok(l)
    }

    fn cast_expr(&mut self, ss: bool) -> R<Expr> {
        let mut e = self.unary_expr(ss)?;
        while self.is_ident("as") {
            // For a cast of a path, use the origin of the cast operator.
            // A macro may have received the operand from its caller.
            if let (Some((spans, offset)), Expr::Path(_, path)) = (self.macro_spans, &mut e) {
                let context = spans.at(offset + self.toks[self.i].lo as usize).context;
                if context.external {
                    path.call_origin = Some(crate::macro_spans::CallOrigin { edition: context.edition, external: true });
                }
            }
            self.i += 1;
            let t = self.cast_type()?;
            e = Expr::Cast(Box::new(e), Box::new(t));
        }
        Ok(e)
    }

    fn cast_type(&mut self) -> R<Ty> {
        let start = self.i;
        self.ty_no_bounds().map_err(|err| {
            if err.contains("expected `,` or `>`") && self.i > start + 1
                && self.toks[start].kind == TokKind::Ident && self.toks[start + 1].text == "<"
            {
                self.i = start + 1;
                return self.err_plain("`<` is interpreted as a start of generic arguments, not a comparison");
            }
            err
        })
    }

    fn unary_expr(&mut self, ss: bool) -> R<Expr> {
        if self.fragment && self.is_punct("#") {
            self.attrs()?;
        }
        if self.is_punct("-") || self.is_punct("!") || (self.is_punct("*") && !self.punct_at(0, "*=")) {
            let p0 = self.pos();
            let op = self.toks[self.i].text.to_string();
            self.i += 1;
            let e = self.unary_expr(ss)?;
            return Ok(Expr::Unary(op, Box::new(e), Span { start: p0, at: p0 }));
        }
        if self.is_punct("&") {
            if self.punct_at(0, "&&") {
                // `&&x` is two &s
                self.i += 1;
                self.toks[self.i].joint = false;
                let inner = self.unary_expr(ss)?;
                return Ok(Expr::Ref(false, Box::new(inner)));
            }
            self.i += 1;
            if self.is_ident("raw") && (self.peek_ident(1, "const") || self.peek_ident(1, "mut")) {
                self.i += 1;
                let m = self.eat_ident("mut");
                if !m {
                    self.eat_ident("const");
                }
                return Ok(Expr::RawRef(m, Box::new(self.unary_expr(ss)?)));
            }
            let m = self.eat_ident("mut");
            let e = self.unary_expr(ss)?;
            return Ok(Expr::Ref(m, Box::new(e)));
        }
        // A prefix range can begin any operand, including the right operand of `+`
        // and the operand of a unary operator.
        if self.is_punct(".") && self.punct_at(0, "..") {
            return self.range_expr(ss);
        }
        self.postfix_expr(ss)
    }

    fn call_args(&mut self) -> R<Vec<Expr>> {
        self.expect_open("(")?;
        let mut v = Vec::new();
        let mut last_arg = self.i;
        while !self.is_close() {
            // (an argument's outer attributes, `f(x, #[inline] |a| a)`: rustc takes them in a list of expressions)
            if self.is_punct("#") {
                self.expr_attrs()?;
            }
            last_arg = self.i;
            v.push(self.expr(true)?);
            if !self.eat_punct(",") {
                break;
            }
        }
        if let Err(error) = self.expect_close(")") {
            if self.is_punct(";")
                && let Some(Expr::Closure(_, params, _, body, _)) = v.last()
                && !matches!(**body, Expr::Block(..))
            {
                let mut depth = 0;
                let mut bars = self.toks[last_arg..self.i].iter().filter(|token| {
                    match token.kind {
                        TokKind::Open => depth += 1,
                        TokKind::Close => depth -= 1,
                        _ => {}
                    }
                    depth == 0 && token.text == "|"
                });
                let bar = bars.nth(usize::from(!params.is_empty())).unwrap_or(&self.toks[last_arg]);
                return Err(format!("{}:{}: closure bodies that contain statements must be surrounded by braces", bar.line, bar.col + 1));
            }
            return Err(error);
        }
        Ok(v)
    }

    fn postfix_expr(&mut self, ss: bool) -> R<Expr> {
        let first = self.i;
        let e = self.primary_expr(ss)?;
        self.postfix_rest(e, first)
    }

    fn postfix_rest(&mut self, e: Expr, first: usize) -> R<Expr> {
        let tok = &self.toks[first];
        let start = self.shift(tok.line, tok.col);
        let mut e = e;
        loop {
            if self.is_punct("?") {
                self.i += 1;
                e = Expr::Try(Box::new(e));
            } else if self.is_punct(".") && !self.punct_at(0, "..") {
                self.i += 1;
                let fpos = self.pos();
                if self.eat_ident("await") {
                    if self.async_on && !self.in_async {
                        // (at the `await`, as rustc: not the token after it)
                        let t = &self.toks[self.i - 1];
                        return Err(format!("{}:{}: `await` is only allowed inside `async` functions and blocks (E0728)", t.line, t.col + 1));
                    }
                    e = Expr::Unary("await".into(), Box::new(e), Span { start, at: fpos });
                    continue;
                }
                let t = self.tok(0).ok_or_else(|| self.err("expected a field"))?.clone();
                if t.kind == TokKind::Lit {
                    // `x.0` / `x.0.1` (the lexer makes 0.1 a single number)
                    self.i += 1;
                    for part in t.text.split('.') {
                        // (`t.0. 0`: the literal `0.` ends with the next field's dot)
                        if part.is_empty() {
                            if self.tok(0).is_some_and(|n| n.kind == TokKind::Lit && n.text.bytes().all(|c| c.is_ascii_digit())) {
                                let n = self.toks[self.i].text.to_string();
                                self.i += 1;
                                e = Expr::Field(Box::new(e), n, Span { start, at: fpos });
                            }
                            continue;
                        }
                        e = Expr::Field(Box::new(e), part.to_string(), Span { start, at: fpos });
                    }
                    continue;
                }
                let at = self.pos();
                let name = self.ident()?;
                let mut targs = Vec::new();
                if self.punct_at(0, "::") && self.punct_at(2, "<") {
                    self.i += 3;
                    targs = self.generic_args_with_bindings(false)?;
                }
                if self.is_open("(") {
                    let args = self.call_args()?;
                    e = Expr::MethodCall(Box::new(e), name, targs, args, Span { start, at });
                } else {
                    e = Expr::Field(Box::new(e), name, Span { start, at });
                }
            } else if self.is_open("(") {
                let args = self.call_args()?;
                // (`({ E::V })(x)`, a constructor a macro wrote as a block (tokio's `select_variant!`): the call of
                // `E::V`. Only a path of several segments, which no local is: a local's block moves it, a call by
                // name borrows it)
                if let Expr::Paren(inner) = &mut e
                    && let Expr::Block(None, false, b) = &mut **inner
                    && let [Stmt::Expr(Expr::Path(None, p), false)] = b.stmts.as_slice()
                    && p.segs.len() > 1
                {
                    let Some(Stmt::Expr(path, _)) = b.stmts.pop() else { unreachable!() };
                    **inner = path;
                }
                if let Some((spans, offset)) = self.macro_spans {
                    let mut callee = &mut e;
                    while let Expr::Paren(inner) = callee {
                        callee = inner;
                    }
                    if let Expr::Path(_, path) = callee {
                        let start = spans.at(offset + self.toks[first].lo as usize);
                        let close = spans.at(offset + self.toks[self.i - 1].lo as usize);
                        let context = start.joined(close);
                        path.call_origin = Some(crate::macro_spans::CallOrigin { edition: context.edition, external: context.external });
                    }
                }
                e = Expr::Call(Box::new(e), args);
            } else if self.is_open("[") {
                let at = self.pos();
                self.i += 1;
                let ix = self.expr(true)?;
                self.expect_close("]")?;
                e = Expr::Index(Box::new(e), Box::new(ix), Span { start, at });
            } else {
                break;
            }
        }
        Ok(e)
    }

    /// rustc's `eat_label`: a lifetime where a label goes (`'static: loop`, `break '_`) whose name is a keyword, at it
    fn keyword_label(&mut self) -> R<bool> {
        let Some(t) = self.toks.get(self.i).filter(|t| t.kind == TokKind::Lifetime && !t.joint) else { return Ok(false) };
        let n = &t.text[1..];
        if !(n == "_" || reserved_kw(n, true) || unused_kw(n)) { return Ok(false); }
        let Some(errors) = &mut self.label_errors else {
            return Err(self.err_plain("labels cannot use keyword names"));
        };
        errors.push(Pos { line: t.line, col: t.col });
        Ok(true)
    }

    fn jump_label(&mut self) -> R<Option<String>> {
        if self.keyword_label()? {
            // Already diagnosed as a label, so skip the lifetime keyword check.
            self.i += 1;
            return Ok(Some(self.toks[self.i - 1].text.to_string()));
        }
        self.lifetime()
    }

    fn label(&mut self) -> Option<String> {
        if self.tok(0).is_some_and(|t| t.kind == TokKind::Lifetime) && self.punct_at(1, ":") && !self.punct_at(1, "::") {
            let l = self.toks[self.i].text.to_string();
            self.i += 2;
            return Some(l);
        }
        None
    }

    /// The condition of `if` / `while` (including `let p = e` and chains with `&&`)
    fn cond(&mut self) -> R<Expr> {
        // (for `let p = e`, primary_expr takes up to what binds tighter than &&)
        self.expr(false)
    }

    /// rustc's error for a condition (or an iterator) that took the block meant to follow it, at the keyword `kw`
    /// (the token index): `if {}` / `for x in {}` (bare: no condition), `if 5 == { .. }` (unfinished). None when a
    /// block follows, or the expression does not end with one
    fn swallowed_block(&self, kw: usize, e: &Expr, bare: &str, unfinished: Option<&str>) -> Option<String> {
        fn ends_with_block(e: &Expr) -> bool {
            match e {
                Expr::Block(None, false, _) => true,
                Expr::Binary(_, _, r, _) => ends_with_block(r),
                Expr::Unary(_, x, _) | Expr::Let(_, x) => ends_with_block(x),
                _ => false,
            }
        }
        if self.is_open("{") {
            return None;
        }
        let msg = match e {
            Expr::Block(None, false, _) => bare,
            e if ends_with_block(e) => unfinished?,
            _ => return None,
        };
        let t = self.toks.get(kw)?;
        Some(format!("{}:{}: {msg}", t.line, t.col + 1))
    }

    fn if_expr(&mut self) -> R<Expr> {
        let kw = self.i.saturating_sub(1);
        let c = self.cond()?;
        if let Some(m) = self.swallowed_block(kw, &c, "missing condition for `if` expression", Some("this `if` expression is missing a block after the condition")) {
            return Err(m);
        }
        let after_cond = self.i;
        let then = self.block().map_err(|error| self.if_block_error(&c, kw, after_cond, error))?;
        let els = if self.eat_ident("else") {
            if self.eat_ident("if") {
                Some(Box::new(self.if_expr()?))
            } else {
                let open = self.i;
                let mut b = self.block()?;
                if b.stmts.is_empty() {
                    let token = &self.toks[open];
                    b.spos = Spos::of(vec![(0, self.shift(token.line, token.col))]);
                }
                Some(Box::new(Expr::Block(None, false, b)))
            }
        } else {
            None
        };
        Ok(Expr::If(Box::new(c), then, els))
    }

    /// A nested `if` in a let chain is only ambiguous when the outer body is missing.
    #[cold]
    fn if_block_error(&self, condition: &Expr, start: usize, after_cond: usize, error: String) -> String {
        let Expr::Binary(op, _, right, span) = condition else { return error };
        if self.i != after_cond || op != "&&" || !matches!(&**right, Expr::If(..)) {
            return error;
        }
        let operator = (start + 1..after_cond).rev()
            .find(|&i| self.shift(self.toks[i].line, self.toks[i].col) == span.at);
        if let Some(i) = operator && self.toks.get(i + 2).is_some_and(|t| t.kind == TokKind::Ident && t.text == "if") {
            let end = &self.toks[i + 1];
            return format!("{}:{}: unexpected `if` in the condition expression", end.line, end.col + 2);
        }
        error
    }

    fn closure(&mut self) -> R<Expr> {
        // (an async closure's body may `.await`; a plain closure's may not, even inside an async block)
        let start = self.i;
        let async_at = self.pos();
        let is_async = self.eat_ident("async");
        let saved = std::mem::replace(&mut self.in_async, is_async);
        let saved_c = std::mem::replace(&mut self.in_const, false);
        let r = self.closure_inner();
        self.in_async = saved;
        self.in_const = saved_c;
        if !is_async && let Ok(Expr::Closure(.., at)) = &r && let Some(ranges) = &mut self.closure_ranges {
            let end = self.toks.get(self.i).map_or(usize::MAX, |token| token.lo as usize);
            ranges.push((*at, self.toks[start].lo as usize..end));
        }
        // (`async |x| body`: a closure whose call is a future of its body, `|x| __exr_async(move || body)`)
        match r {
            Ok(Expr::Closure(mv, ps, ret, body, start)) if is_async => {
                let b = match *body {
                    Expr::Block(None, false, b) => b,
                    e => Block { stmts: vec![Stmt::Expr(e, false)], spos: Spos::default() },
                };
                // The outer closure owns any move captures. An ordinary
                // call lends them to its future. The call arguments always
                // belong to the future, including on an AsyncFnMut call.
                let (ps, inner) = if ps.is_empty() {
                    (ps, async_expr(false, b, async_at))
                } else {
                    let arg = |i: usize| format!("__exr_a{i}");
                    let tuple_ty = ps.iter().map(|(_, t)| t.clone()).collect::<Option<Vec<Ty>>>().map(Ty::Tuple);
                    let args = Expr::Tuple((0..ps.len()).map(|i| Expr::Path(None, Path { call_origin: None, global: false, segs: vec![Seg { name: arg(i), args: vec![], fn_args: None, text: String::new() }], pos: async_at })).collect());
                    let outer = ps.iter().enumerate().map(|(i, (_, t))| (Pat::Ident(false, false, arg(i), None), t.clone())).collect();
                    let pats = Pat::Tuple(ps.into_iter().map(|(p, _)| p).collect());
                    let f = Expr::Path(None, Path { call_origin: None, global: false, segs: vec![Seg { name: "__exr_async_args".into(), args: vec![], fn_args: None, text: String::new() }], pos: async_at });
                    let c = Expr::Closure(false, vec![(pats, tuple_ty)], None, Box::new(Expr::Block(None, false, b)), async_at);
                    (outer, Expr::Call(Box::new(f), vec![args, c]))
                };
                let ret = ret.map(|t| Box::new(async_fut_ty(*t, start)));
                Ok(Expr::Closure(mv, ps, ret, Box::new(inner), start))
            }
            r => r,
        }
    }

    /// Keep the first validation error, at token `at` (see `deferred`)
    #[cold]
    /// E0275 of a struct's where clause with no bounds whose type names the struct itself (`struct Bar where for<'a>
    /// &'a mut Self:;`, `where Vec<Bar>:`): such a predicate asks that its type be well formed, which asks the struct's
    /// where clauses again (rustc's "overflow evaluating whether `&'a mut Bar` is well-formed",
    /// higher-ranked/trait-bounds/issue-95230.rs). The where clause read from token `from` to here
    fn self_wf_overflow(&mut self, from: usize, n: &str) {
        let end = self.i.min(self.toks.len());
        if from >= end || self.toks[from].text != "where" {
            return;
        }
        let mut depth = 0i32;
        let mut start = from + 1;
        for k in from + 1..end {
            match self.toks[k].text.as_ref() {
                "<" => depth += 1,
                ">" => depth -= 1,
                ">>" => depth -= 2,
                "," if depth == 0 => start = k + 1,
                ":" if depth == 0 => {
                    let empty = self.toks.get(k + 1).is_none_or(|t| matches!(t.text.as_ref(), "," | ";" | "{" | "(")) || k + 1 >= end;
                    let names = self.toks[start..k].iter().any(|t| t.kind == TokKind::Ident && (t.text == "Self" || t.text == n));
                    if empty && names {
                        // (the type as rustc shows it: without the binder, `Self` by the struct's name)
                        let mut a = start;
                        if self.toks.get(a).is_some_and(|t| t.text == "for") && self.toks.get(a + 1).is_some_and(|t| t.text == "<") {
                            while a < k && self.toks[a].text != ">" {
                                a += 1;
                            }
                            a += 1;
                        }
                        let shown: Vec<String> = self.toks[a.min(k)..k].iter().map(|t| if t.text == "Self" { n.to_string() } else { t.text.to_string() }).collect();
                        let shown = norm_tokens(&shown.join(" ")).unwrap_or_else(|| shown.join(" "));
                        self.defer(k, &format!("overflow evaluating whether `{shown}` is well-formed (E0275)"));
                        return;
                    }
                }
                _ => {}
            }
        }
    }

    fn defer(&mut self, at: usize, msg: &str) {
        if self.deferred.is_none() {
            if let Some(t) = self.toks.get(at) {
                self.deferred = Some(format!("{}:{}: {msg}", t.line, t.col + 1));
            }
        }
    }

    /// An expression that must be a constant (E0572 for a `return` in it)
    fn array_length(&mut self, in_type: bool) -> R<Expr> {
        let start = self.i;
        let mut expr = self.const_expr()?;
        if let Some(delims) = &mut self.parens
            && let Expr::Block(None, false, block) = &expr
            // Repeat expressions only lint braces around literal counts.
            && (in_type || matches!(block.stmts.as_slice(), [Stmt::Expr(Expr::Lit(..), false)]))
            && let Some(&open) = delims.blocks.get(&(block.stmts.as_ptr() as usize))
        {
            delims.array_lengths.push(open);
        }
        if matches!(&expr, Expr::Block(None, _, _) | Expr::Const(_))
            && crate::ast_types::const_expr_text(&expr).is_none()
            && let Expr::Block(_, _, block) | Expr::Const(block) = &mut expr
        {
            let text = self.tokens_text(start, self.i);
            let length = (block.spos.entries().to_vec(), block.spos.edition(), text);
            block.spos = Spos(Some(Box::new(BlockSource::ArrayLength(Box::new(length)))));
        }
        Ok(expr)
    }

    fn const_expr(&mut self) -> R<Expr> {
        let o = std::mem::replace(&mut self.in_const, true);
        let e = self.expr(true);
        self.in_const = o;
        e
    }

    fn closure_inner(&mut self) -> R<Expr> {
        let start = self.pos();
        let mv = self.eat_ident("move");
        let mut ps = Vec::new();
        if self.punct_at(0, "||") {
            self.i += 2;
        } else {
            self.expect_punct("|")?;
            while !self.is_punct("|") {
                if self.is_punct("#") {
                    self.attrs()?;
                }
                let p = self.pat_no_or()?;
                let t = if self.eat_punct(":") { Some(self.ty_no_bounds()?) } else { None };
                ps.push((p, t));
                if !self.eat_punct(",") {
                    break;
                }
            }
            self.expect_punct("|")?;
        }
        let ret = if self.eat_punct("->") { Some(Box::new(self.ty_no_bounds()?)) } else { None };
        let body = if ret.is_some() {
            let b = self.block()?;
            Expr::Block(None, false, b)
        } else {
            if self.is_ident("let") {
                return Err(self.err_plain("expected expression, found `let` statement"));
            }
            self.expr(true)?
        };
        Ok(Expr::Closure(mv, ps, ret, Box::new(body), start))
    }

    fn primary_expr(&mut self, ss: bool) -> R<Expr> {
        if self.fragment && self.punct_at(0, "..") && !self.punct_at(0, "...") {
            return self.range_expr(ss);
        }
        let Some(t) = self.tok(0) else { return Err(self.err("expected an expression")) };
        let t = t.clone();
        if self.fragment && t.kind == TokKind::Ident && t.text == "try" && self.peek_is(1, "{") {
            self.i += 1;
            return Ok(Expr::Block(None, false, self.block()?));
        }
        // `async { .. }` / `async move { .. }`: a future of the block (`__exr_async(|| { .. })`, its body kept until
        // the first poll, a closure so that `return` / `?` leave the block)
        if t.kind == TokKind::Ident && t.text == "async" && (self.peek_is(1, "{") || (self.peek_ident(1, "move") && self.peek_is(2, "{"))) {
            let start = self.pos();
            self.i += 1;
            let mv = self.eat_ident("move");
            let saved = std::mem::replace(&mut self.in_async, true);
            let b = self.block();
            self.in_async = saved;
            let b = b?;
            return Ok(async_expr(mv, b, start));
        }
        match t.kind {
            TokKind::Lit => {
                let lp = self.pos();
                self.check_literal_suffix(&t.text)?;
                self.i += 1;
                return Ok(Expr::Lit(t.text.into_owned(), lp));
            }
            TokKind::Lifetime => {
                self.keyword_label()?;
                let l = self.label();
                if self.eat_ident("loop") {
                    let b = self.block()?;
                    self.loop_else("loop")?;
                    return Ok(Expr::Loop(l, b));
                }
                if self.eat_ident("while") {
                    let c = self.cond()?;
                    let b = self.block()?;
                    self.check_while_breaks(&b)?;
                    self.loop_else("while")?;
                    return Ok(while_expr(l, c, b));
                }
                if self.eat_ident("for") {
                    return self.for_rest(l);
                }
                if self.is_open("{") {
                    return Ok(Expr::Block(l, false, self.block()?));
                }
                return Err(self.err("expected a loop after the label"));
            }
            TokKind::Open => {
                if t.text == "(" {
                    self.i += 1;
                    let mut v = Vec::new();
                    let mut comma = false;
                    while !self.is_close() {
                        // (`(#[allow(x)] e)`: an expression fragment of a macro with its attribute)
                        if self.is_punct("#") {
                            self.attrs()?;
                        }
                        v.push(self.expr(true)?);
                        comma = self.eat_punct(",");
                        if !comma {
                            break;
                        }
                    }
                    self.expect_close(")")?;
                    if v.len() == 1 && !comma {
                        let inner = Box::new(v.pop().unwrap());
                        if let Some(parens) = &mut self.parens {
                            parens.expressions.insert(&*inner as *const Expr as usize, t.lo as usize);
                        }
                        return Ok(Expr::Paren(inner));
                    }
                    return Ok(Expr::Tuple(v));
                }
                if t.text == "[" {
                    self.i += 1;
                    if self.is_close() {
                        self.expect_close("]")?;
                        return Ok(Expr::Array(Vec::new()));
                    }
                    // (an element's outer attributes, `[#[allow(x)] a, b]`, as in a call's arguments)
                    if self.is_punct("#") {
                        self.expr_attrs()?;
                    }
                    let first = self.expr(true)?;
                    if self.eat_punct(";") {
                        let n = self.array_length(false)?;
                        self.expect_close("]")?;
                        return Ok(Expr::Repeat(Box::new(first), Box::new(n)));
                    }
                    let mut v = vec![first];
                    while self.eat_punct(",") {
                        if self.is_close() {
                            break;
                        }
                        if self.is_punct("#") {
                            self.expr_attrs()?;
                        }
                        v.push(self.expr(true)?);
                    }
                    self.expect_close("]")?;
                    return Ok(Expr::Array(v));
                }
                let block = self.block()?;
                if let Some(delims) = &mut self.parens
                    && self.toks[self.i - 1].line == t.line
                    && matches!(block.stmts.as_slice(), [Stmt::Expr(_, false)])
                {
                    delims.blocks.insert(block.stmts.as_ptr() as usize, t.lo as usize);
                }
                return Ok(Expr::Block(None, false, block));
            }
            TokKind::Punct => {
                if t.text == "|" {
                    return self.closure();
                }
                if t.text == "<" {
                    // `<T>::f` / `<T as Tr>::f`
                    let (q, mut path) = self.qualified_path_prefix()?;
                    let of_trait = path.segs.len();
                    let mut had_as = (of_trait != 0).then_some(());
                    while self.eat_punct("::") {
                        let n = self.ident()?;
                        let mut seg = Seg { name: n, args: Vec::new(), fn_args: None, text: String::new() };
                        if self.punct_at(0, "::") && self.punct_at(2, "<") {
                            self.i += 3;
                            seg.args = self.generic_args()?;
                        }
                        path.segs.push(seg);
                    }
                    // (`<A as Sel>::Plain::default()` / tokio's `<S as RotatorSelect>::Rotator::<{ N }>::default()`: an
                    // item of the trait's associated type, the path `<<A as Sel>::Plain>::default`. The names after
                    // the trait's path are kept apart here, where the `>` tells them from the trait's own)
                    let mut q = q;
                    if had_as.is_some() && path.segs.len() == of_trait + 2 {
                        let last = path.segs.pop().unwrap();
                        let pos = path.pos;
                        q = Ty::Path(Some(Box::new(q)), path);
                        path = Path { call_origin: None, global: false, segs: vec![last], pos };
                        had_as = None;
                    }
                    // (`<_ as Tr>::f`: the trait's path, `Tr::f`, its Self found from the arguments as for any
                    // call by a trait's path: quote's `<_ as CheckHasIterator<true>>::check(has_iter)`)
                    if matches!(q, Ty::Infer) && had_as.is_some() && path.segs.len() >= 2 {
                        return Ok(Expr::Path(None, path));
                    }
                    // Raw pointer mutability casts are fn items too (`result.map_err(<*mut T>::cast_const)`).
                    // The prelude functions take the written pointee type and the method's exact receiver type.
                    if let (Ty::Ptr(mutable, element), [seg], None) = (&q, path.segs.as_mut_slice(), had_as) {
                        let helper = match (*mutable, seg.name.as_str()) {
                            (false, "cast_mut") => Some("__exr_ptr_cast_mut"),
                            (true, "cast_const") => Some("__exr_ptr_cast_const"),
                            _ => None,
                        };
                        if let Some(helper) = helper.filter(|_| seg.args.is_empty()) {
                            seg.name = helper.into();
                            seg.args.push(GArg::Ty((**element).clone()));
                            return Ok(Expr::Path(None, path));
                        }
                    }
                    // (`<u16>::from_be_bytes` / `<S>::f`, no trait: the path `u16::from_be_bytes`)
                    if let (Ty::Path(None, qp), true) = (&q, had_as.is_none()) {
                        // A bare nominal type on a call uses type-position defaults.
                        // Keep the older constant-path lowering for a standalone value.
                        // (a C type's name is a number's, as a primitive's is: `<c_int>::max_value()` (wait-timeout)
                        // is `c_int::max_value()`)
                        let number = |n: &str| crate::types::Ty::prim(n).is_some() || crate::ast_types::ffi_alias(n).is_some();
                        if !qp.global && qp.segs.len() == 1 && !path.segs.is_empty()
                            && !(qp.segs[0].args.is_empty()
                                && (matches!(path.segs.as_slice(), [seg] if seg.name == "default")
                                    || self.is_open("(") && !number(&qp.segs[0].name)))
                        {
                            let mut segs = qp.segs.clone();
                            segs.extend(path.segs);
                            return Ok(Expr::Path(None, Path { call_origin: None, global: false, segs, pos: qp.pos }));
                        }
                    }
                    return Ok(Expr::Path(Some(Box::new(q)), path));
                }
                if t.text == ":" && self.punct_at(0, "::") {
                    return self.path_expr(ss);
                }
                return Err(self.err("expected an expression"));
            }
            TokKind::Close => return Err(self.err("expected an expression")),
            TokKind::Ident => {}
        }
        match t.text.as_ref() {
            "true" | "false" => {
                let lp = self.pos();
                self.i += 1;
                return Ok(Expr::Lit(t.text.into_owned(), lp));
            }
            "if" => {
                self.i += 1;
                return self.if_expr();
            }
            "match" => {
                self.i += 1;
                let e = self.expr(false)?;
                self.expect_open("{")?;
                while self.is_punct("#") && self.peek_is(1, "!") { self.attr()?; }
                let mut arms = Vec::new();
                while !self.is_close() {
                    self.attrs()?;
                    let start = self.i;
                    let mut apos = self.pos();
                    let pat = self.pat()?;
                    // A variant-name binding is diagnosed at its identifier,
                    // which can start on another line than the reference.
                    if let Pat::Ref(..) = &pat {
                        let mut inner = &pat;
                        while let Pat::Ref(_, sub) = inner { inner = sub; }
                        if let Pat::Ident(false, false, name, None) = inner
                            && let Some(token) = self.toks[start..self.i].last()
                            && token.text == *name
                        {
                            apos = self.shift(token.line, token.col);
                        }
                    }
                    let guard = if self.eat_ident("if") { Some(self.expr(true)?) } else { None };
                    if let Err(error) = self.expect_punct("=>") {
                        if guard.is_none() && self.tok(0).is_some_and(|t| matches!(t.text.as_ref(), "+" | "-" | "*" | "/" | "%" | ".")) {
                            let t = &self.toks[start];
                            return Err(format!("{}:{}: expected a pattern, found an expression", t.line, t.col + 1));
                        }
                        // In a guard a path followed by a brace can start a
                        // struct literal. Report an invalid first field there.
                        if guard.is_some() && self.is_open("{")
                            && self.tok(1).is_some_and(|t| t.kind == TokKind::Ident && reserved_kw(&t.text, true))
                            && matches!(guard.as_ref(), Some(Expr::Path(..) | Expr::Binary(..)))
                        {
                            self.i += 1;
                            self.decl_ident()?;
                        }
                        if self.peek_is(0, "}") || guard.is_some() && self.is_punct(",") {
                            let t = &self.toks[start];
                            return Err(format!("{}:{}: `match` arm with no body", t.line, t.col + 1));
                        }
                        if guard.is_none() && let Some(t) = self.tok(0).filter(|t| t.kind == TokKind::Lit) {
                            return Err(self.err_plain(&format!("expected one of `...`, `..=`, `..`, `=>`, `if`, or `|`, found `{}`", t.text)));
                        }
                        return Err(error);
                    }
                    let body = if self.blocky_start() {
                        let first = self.i;
                        let e = self.primary_expr(true)?;
                        if self.is_punct(".") || self.is_punct("?") { self.postfix_rest(e, first)? } else { e }
                    } else {
                        self.expr(true)?
                    };
                    let blocky = matches!(body, Expr::Block(..) | Expr::If(..) | Expr::Match(..) | Expr::Loop(..) | Expr::While(..) | Expr::For(..) | Expr::Const(..));
                    arms.push(Arm { pat: pat, pos: apos, guard: guard, body: body });
                    if !self.eat_punct(",") && !blocky && !self.is_close() {
                        return Err(self.err("expected `,` after a match arm"));
                    }
                }
                self.expect_close("}")?;
                return Ok(Expr::Match(Box::new(e), arms));
            }
            "while" => {
                self.i += 1;
                let c = self.cond()?;
                let b = self.block()?;
                self.check_while_breaks(&b)?;
                self.loop_else("while")?;
                return Ok(while_expr(None, c, b));
            }
            "loop" => {
                let at = self.pos();
                self.i += 1;
                let mut b = self.block()?;
                if b.stmts.is_empty() {
                    b.spos = Spos::with_edition(vec![(0, at)], b.spos.edition());
                }
                self.loop_else("loop")?;
                return Ok(Expr::Loop(None, b));
            }
            "for" => {
                self.i += 1;
                return self.for_rest(None);
            }
            "unsafe" => {
                self.i += 1;
                return Ok(Expr::Block(None, true, self.block()?));
            }
            "const" if self.tok(1).is_some_and(|t| t.kind == TokKind::Open && t.text == "{") => {
                self.i += 1;
                return Ok(Expr::Const(self.block()?));
            }
            "move" => return self.closure(),
            // (`async |x| ..` / `async move || ..`)
            "async" if self.peek_is(1, "|") || self.peek_is(1, "||") || (self.peek_ident(1, "move") && (self.peek_is(2, "|") || self.peek_is(2, "||"))) => {
                return self.closure();
            }
            "return" => {
                if self.in_const && !self.fragment {
                    return Err(self.err_plain("return statement outside of function body (E0572)"));
                }
                let kw = self.pos();
                self.i += 1;
                if let Some(tok) = self.tok(0)
                    && tok.kind == TokKind::Ident
                    && matches!(tok.text.as_ref(), "enum" | "fn" | "impl" | "mod" | "pub" | "static" | "struct" | "trait" | "type" | "use" | "where")
                {
                    return Err(self.err_plain(&format!("expected one of `;`, `}}`, or an operator, found keyword `{}`", tok.text)));
                }
                let v = if self.expr_follows() { Some(Box::new(self.expr(ss)?)) } else { None };
                return Ok(Expr::Return(v, kw));
            }
            "break" => {
                let kw = self.pos();
                self.i += 1;
                let lp = self.pos();
                let l = self.jump_label()?;
                let pos = if l.is_some() { lp } else { kw };
                let v = if self.expr_follows() && !(self.is_open("{") && !ss) { Some(Box::new(self.expr(ss)?)) } else { None };
                return Ok(Expr::Break(l, v, pos));
            }
            "continue" => {
                let kw = self.pos();
                self.i += 1;
                let lp = self.pos();
                let l = self.jump_label()?;
                return Ok(Expr::Continue(l.clone(), if l.is_some() { lp } else { kw }));
            }
            "let" => {
                self.i += 1;
                let p = self.pat()?;
                self.expect_punct("=")?;
                // (a struct literal only where the caller takes one: a match guard `if let P = S { .. } =>`)
                let e = self.bin_expr(4, ss)?;
                return Ok(Expr::Let(Box::new(p), Box::new(e)));
            }
            _ => {}
        }
        self.path_expr(ss)
    }

    fn expr_follows(&self) -> bool {
        if self.fragment && self.is_punct(".") && !self.punct_at(0, "..") {
            return false;
        }
        match self.tok(0) {
            None => false,
            Some(t) => match t.kind {
                TokKind::Close => false,
                // A bare return or break may itself be the operand of a cast.
                TokKind::Ident if t.text == "as" => false,
                TokKind::Punct => !matches!(t.text.as_ref(), ";" | "," | "=" ) || t.text == "-" || t.text == "!" || t.text == "*" || t.text == "&" || t.text == "|",
                _ => true,
            },
        }
    }

    fn for_rest(&mut self, l: Option<String>) -> R<Expr> {
        let kw = self.i.saturating_sub(1);
        let pattern = self.pos();
        let p = self.pat()?;
        if !self.eat_ident("in") {
            return Err(self.err("expected `in`"));
        }
        let iterator = self.pos();
        let e = self.expr(false)?;
        if let Some(m) = self.swallowed_block(kw, &e, "missing expression to iterate on in `for` loop", None) {
            return Err(m);
        }
        let mut b = self.block()?;
        if matches!(p, Pat::Ref(..)) || matches!(e, Expr::Ref(..)) {
            b.spos = Spos(Some(Box::new(BlockSource::ForHeader { body: b.spos, pattern, iterator })));
        }
        self.loop_else("for")?;
        Ok(Expr::For(l, Box::new(p), Box::new(e), b))
    }

    // Constant blocks (for example array lengths) may be evaluated
    // without lowering the body. A nested loop has its own break target.
    fn check_while_breaks(&self, body: &Block) -> R<()> {
        if !self.fragment {
            for stmt in &body.stmts {
                if let Stmt::Expr(Expr::Break(None, Some(_), pos), _) = stmt {
                    return Err(format!("{}:{}: `break` with value from a `while` loop (E0571)", pos.line, pos.col + 1));
                }
            }
        }
        Ok(())
    }

    /// `for x in y {} else {}`: rustc's parser error at the `else`
    fn loop_else(&self, kw: &str) -> R<()> {
        if self.is_ident("else") {
            return Err(self.err_plain(&format!("`{kw}...else` loops are not supported")));
        }
        Ok(())
    }

    fn path_expr(&mut self, ss: bool) -> R<Expr> {
        let start = self.pos();
        let p = self.path(false)?;
        if self.is_punct("!") && !self.punct_at(0, "!=") {
            self.i += 1;
            if !self.tok(0).is_some_and(|t| t.kind == TokKind::Open) {
                return Err(self.err("expected one of `(`, `[`, or `{`"));
            }
            let at = self.pos();
            let g = self.group_text_laid_out()?;
            if matches!(p.segs.as_slice(), [module, name] if matches!(module.name.as_str(), "core" | "std") && name.name == "gca") {
                return Err(format!("{}:{}: expected expression, found `gca!()` constant", start.line, start.col + 1));
            }
            return Ok(Expr::Macro(p, g, Span { start, at }));
        }
        if ss && self.is_open("{") && self.struct_lit_follows() {
            self.i += 1;
            let mut fs = Vec::new();
            let mut base = None;
            while !self.is_close() {
                let attributed = self.is_punct("#");
                if attributed {
                    self.attrs()?;
                }
                if self.punct_at(0, "..") {
                    if attributed {
                        return Err(self.err_plain("expected identifier, found `..`"));
                    }
                    let rest = self.pos();
                    self.i += 2;
                    if self.is_close() {
                        if !self.fragment {
                            self.struct_rests.push(rest);
                            base = Some(Box::new(Expr::StructRest(rest)));
                        }
                    } else {
                        base = Some(Box::new(self.expr(true)?));
                    }
                    break;
                }
                let at = self.pos();
                let n = match self.tok(0) {
                    Some(t) if t.kind == TokKind::Lit => {
                        let s = t.text.to_string();
                        self.i += 1;
                        s
                    }
                    _ => self.decl_ident()?,
                };
                if self.eat_punct(":") {
                    fs.push((field_name(n), self.expr(true)?));
                } else {
                    // (shorthand `S { t }`: the local `t`, at the field's name)
                    let e = Expr::Path(None, Path { call_origin: None, global: false, segs: vec![Seg { name: n.clone(), args: Vec::new(), fn_args: None, text: String::new() }], pos: at });
                    fs.push((field_name(n), e));
                }
                if !self.eat_punct(",") {
                    break;
                }
            }
            self.expect_close("}")?;
            return Ok(Expr::Struct(p, fs, base));
        }
        Ok(Expr::Path(None, p))
    }

    /// Whether what follows `Path {` looks like a struct literal (`{}` / `{ x` + `:` `,` `}` / `{ ..`)
    fn struct_lit_follows(&self) -> bool {
        match self.tok(1) {
            Some(t) if t.kind == TokKind::Close => true,
            Some(t) if t.kind == TokKind::Ident || t.kind == TokKind::Lit => {
                self.punct_at(2, ":") && !self.punct_at(2, "::") || self.peek_is(2, ",") || self.tok(2).is_some_and(|x| x.kind == TokKind::Close)
            }
            Some(_) => self.punct_at(1, "..") || (self.punct_at(1, "#") && self.tok(2).is_some_and(|t| t.kind == TokKind::Open && t.text == "[")),
            None => false,
        }
    }

    // ------------------------------------------------ Statements, blocks

    pub fn block(&mut self) -> R<Block> {
        self.in_body += 1;
        let b = self.block_inner();
        self.in_body -= 1;
        b
    }

    fn block_inner(&mut self) -> R<Block> {
        let open = self.i;
        self.expect_open("{")?;
        self.fragment_inner_attrs()?;
        let mut stmts = Vec::new();
        // (the statements' starts, kept only for a block with a statement whose expression has no position of its own:
        // `loop` / `unsafe` / `const` / `async` blocks, a block, `return;`, `[]`, `()`, `match () {}`. Most blocks have
        // none, and allocate nothing)
        let mut spos: Vec<(u32, Pos)> = Vec::new();
        while !self.is_close() {
            if self.at_end() {
                return Err(self.err("unclosed block"));
            }
            if self.eat_punct(";") {
                continue;
            }
            // (an inner attribute at the start of the body, `#![allow(x)]`)
            if stmts.is_empty() && self.is_punct("#") && self.peek_is(1, "!") && self.tok(2).is_some_and(|t| t.kind == TokKind::Open && t.text == "[") {
                self.attr()?;
                continue;
            }
            // (`let (a, mut b);` / `let (a, b): (T, U);`: a `let` for each name, without a value yet. Only a `let (`
            // is looked at: moving every statement once more costs a copy of it)
            let need = match self.tok(0) {
                Some(t) if t.kind == TokKind::Ident => match t.text.as_ref() {
                    "loop" | "unsafe" | "const" | "async" => true,
                    "return" => self.peek_is(1, ";") || self.tok(1).is_some_and(|t| t.kind == TokKind::Close),
                    "match" => self.peek_is(1, "(") && self.tok(2).is_some_and(|t| t.kind == TokKind::Close),
                    // (`for _ in ..10`, `for x in mac!(..)`: an iterable that may have none either; `while {} {}`)
                    "for" => true,
                    "while" | "if" => self.peek_is(1, "{"),
                    _ => false,
                },
                // (`&mut if c { a } else { b }`: a reference has no position of its own, nor has what it borrows here)
                Some(t) if t.kind == TokKind::Punct && (t.text == "&" || t.text == "&&") => {
                    let k = if self.tok(1).is_some_and(|t| t.kind == TokKind::Ident && t.text == "mut") { 2 } else { 1 };
                    self.tok(k).is_some_and(|t| t.kind == TokKind::Ident && matches!(t.text.as_ref(), "if" | "match" | "loop" | "unsafe" | "while" | "for"))
                }
                // (`{ .. }`, `[]`, `()`, `(return)(..)`)
                Some(t) if t.kind == TokKind::Open => {
                    t.text == "{"
                        || self.tok(1).is_some_and(|t| t.kind == TokKind::Close || (t.kind == TokKind::Ident && matches!(t.text.as_ref(), "return" | "loop" | "break" | "match" | "unsafe")))
                }
                _ => false,
            };
            if need {
                spos.push((stmts.len() as u32, self.pos()));
            }
            if !(self.is_ident("let") && self.peek_is(1, "(")) {
                stmts.push(self.stmt()?);
                continue;
            }
            let st = self.stmt()?;
            if let Stmt::Let(Pat::Tuple(ps), ann, None, None, lp) = &st {
                if ps.iter().all(|p| matches!(p, Pat::Ident(false, _, _, None) | Pat::Wild))
                    && ann.as_ref().is_none_or(|t| matches!(t, Ty::Tuple(ts) if ts.len() == ps.len()))
                {
                    for (k, p) in ps.iter().enumerate() {
                        if matches!(p, Pat::Wild) {
                            continue;
                        }
                        let t = match ann {
                            Some(Ty::Tuple(ts)) => Some(ts[k].clone()),
                            _ => None,
                        };
                        stmts.push(Stmt::Let(p.clone(), t, None, None, *lp));
                    }
                    continue;
                }
            }
            stmts.push(st);
        }
        self.expect_close("}")?;
        let edition = self.macro_spans.and_then(|(spans, offset)| {
            let open = spans.at(offset + self.toks[open].lo as usize);
            let close = spans.at(offset + self.toks[self.i - 1].lo as usize);
            let context = open.joined(close);
            (context.expansion != 0 || open.metavariable.is_some() || close.metavariable.is_some()).then_some(context.edition)
        });
        Ok(Block { stmts, spos: Spos::with_edition(spos, edition) })
    }

    fn specialization_modifier(&self, at: usize) -> bool {
        self.fragment && self.peek_ident(at, "default")
            && ["fn", "type", "const", "impl", "async", "unsafe", "extern"].iter().any(|q| self.peek_ident(at + 1, q))
    }

    fn fragment_inner_attrs(&mut self) -> R<()> {
        while self.fragment && self.is_punct("#") && self.peek_is(1, "!") {
            self.attr()?;
        }
        Ok(())
    }

    fn item_follows(&self) -> bool {
        let mut k = 0;
        if self.peek_ident(0, "pub") {
            k = 1;
            if self.tok(1).is_some_and(|t| t.kind == TokKind::Open && t.text == "(") {
                return true;
            }
        }
        let Some(t) = self.tok(k) else { return false };
        if t.kind != TokKind::Ident {
            return false;
        }
        match t.text.as_ref() {
            "fn" | "struct" | "enum" | "trait" | "impl" | "mod" | "use" | "static" | "type" | "extern" => true,
            "union" => self.tok(k + 1).is_some_and(|name| {
                name.kind == TokKind::Ident && name.text != "as" && (!self.fragment || !reserved_kw(&name.text, true) && !unused_kw(&name.text))
            }),
            "const" => self.tok(k + 1).is_some_and(|x| x.kind == TokKind::Ident && x.text != "move") || self.peek_is(k + 1, "_"),
            "unsafe" => self.peek_ident(k + 1, "fn") || self.peek_ident(k + 1, "impl") || self.peek_ident(k + 1, "trait") || self.peek_ident(k + 1, "extern"),
            "async" => self.peek_ident(k + 1, "fn"),
            "macro_rules" => self.punct_at(k + 1, "!"),
            "macro" => self.fragment,
            "auto" => self.fragment && self.peek_ident(k + 1, "trait"),
            "default" => self.specialization_modifier(k),
            _ => false,
        }
    }

    /// Whether it starts with a block-like expression (a statement / match arm ends there)
    fn blocky_start(&self) -> bool {
        self.is_open("{")
            || self.tok(0).is_some_and(|t| t.kind == TokKind::Lifetime)
            || ["if", "match", "loop", "while", "for"].iter().any(|k| self.is_ident(k))
            || (self.tok(1).is_some_and(|t| t.kind == TokKind::Open && t.text == "{") && (self.is_ident("unsafe") || self.is_ident("const") || self.fragment && self.is_ident("try")))
    }

    // In statement position a brace-delimited macro call can end the
    // statement without a semicolon. A following dot or question mark
    // still continues the expression, just as it does for a block.
    fn brace_macro_start(&self) -> bool {
        let mut k = if self.is_punct("::") { 2 } else { 0 };
        while self.tok(k).is_some_and(|t| t.kind == TokKind::Ident) {
            if self.punct_at(k + 1, "!") {
                return self.tok(k + 2).is_some_and(|t| t.text == "{");
            }
            if !self.punct_at(k + 1, "::") { break; }
            k += 3;
        }
        false
    }

    fn stmt(&mut self) -> R<Stmt> {
        self.stmt_mode(false)
    }

    fn stmt_mode(&mut self, macro_capture: bool) -> R<Stmt> {
        let attr_start = self.i;
        let attrs = self.attrs()?;
        if !attrs.is_empty() && self.eat_punct(";") {
            return Ok(Stmt::Expr(Expr::Tuple(Vec::new()), true));
        }
        if !attrs.is_empty() && (self.is_close() || self.at_end()) {
            let token = &self.toks[attr_start];
            let at = self.shift(token.line, token.col);
            return Err(format!("{}:{}: expected statement after outer attribute", at.line, at.col + 1));
        }
        if self.item_follows() {
            let spos = self.pos();
            let mut it = self.item()?;
            let mut a = attrs;
            a.extend(it.attrs);
            it.attrs = a;
            // A brace-delimited macro definition ends at its closing brace.
            // In a stmt matcher, a following semicolon is a separate statement.
            if macro_capture && matches!(&it.kind, ItemKind::MacroRules(_, body) if body.starts_with('{'))
                && self.toks.get(self.i.wrapping_sub(1)).is_some_and(|token| token.text == ";")
            {
                self.i -= 1;
            }
            // (a `const` / `static` in a body (often from a macro): an immutable binding of its value)
            match it.kind {
                ItemKind::Fn(_, None) if !macro_capture && !self.fragment => {
                    return Err(format!("{}:{}: free function without a body", it.line, it.col + 1));
                }
                ItemKind::Const(n, t, Some(e)) => {
                    let p = if n == "_" { Pat::Wild } else { Pat::Ident(false, false, n, None) };
                    return Ok(Stmt::Let(p, t, Some(e), None, spos));
                }
                ItemKind::Static(false, n, t, e) => return Ok(Stmt::Let(Pat::Ident(false, false, n, None), Some(t), Some(e), None, spos)),
                k => it.kind = k,
            }
            return Ok(Stmt::Item(Box::new(it)));
        }
        if self.is_ident("let") {
            let spos = self.pos();
            self.i += 1;
            let pattern_start = self.i;
            let p = self.pat()?;
            self.check_top_alt(&p, pattern_start, "`let` bindings require top-level or-patterns in parentheses")?;
            let t = if self.eat_punct(":") {
                let start = self.i;
                let ty = self.ty()?;
                if !self.fragment && self.deferred.is_none() {
                    self.defer_opaque_type(start, opaque_bound_pos(&ty), "`impl Trait` is not allowed in the type of variable bindings");
                }
                Some(ty)
            } else { None };
            let init = if !(macro_capture && self.punct_at(0, "=>")) && self.eat_punct("=") {
                Some(self.expr(true)?)
            } else {
                None
            };
            if self.is_ident("else") && let Some(Expr::Binary(op, _, _, span)) = &init
                && matches!(op.as_str(), "&&" | "||")
            {
                return Err(format!("{}:{}: a `{op}` expression cannot be directly assigned in `let...else`", span.at.line, span.at.col + 1));
            }
            if self.is_ident("else") && init.is_some() && !matches!(init, Some(Expr::Macro(..)))
                && let Some(last) = self.toks.get(self.i.wrapping_sub(1)).filter(|t| t.text == "}")
            {
                return Err(format!("{}:{}: right curly brace `}}` before `else` in a `let...else` statement not allowed", last.line, last.col + 1));
            }
            let els = if self.eat_ident("else") { Some(self.block()?) } else { None };
            if !macro_capture {
                self.expect_punct(";")?;
            }
            let mut t = t;
            if let (Some(t), Some(init)) = (t.as_mut(), init.as_ref()) {
                fill_array_len_holes(t, init);
            }
            return Ok(Stmt::Let(p, t, init, els, spos));
        }
        // (a statement starting with `if .. {}` / `match .. {}` / `{ .. }` etc. ends there: the next `*p = 1;` is not made a multiplication)
        if self.blocky_start() || self.brace_macro_start() {
            let first = self.i;
            let start = self.pos();
            let e = self.primary_expr(true)?;
            if !(self.is_punct(".") || self.is_punct("?")) {
                let semi = !macro_capture && self.eat_punct(";");
                return Ok(Stmt::Expr(e, semi));
            }
            let e = self.postfix_rest(e, first)?;
            // (after the postfix part it is no longer block-like: `unsafe { a.get_unchecked(i) }.shr(n) & 1 != 0`
            //  goes on through casts and binary operators, as in rustc)
            let e = self.bin_continue(e, start)?;
            // (`{ x }.a = 1;` / `{ t }.0 += 1;`: an assignment to the place)
            let e = if self.tok(0).is_some_and(|t| t.kind == TokKind::Punct && t.text != ";") { self.place_assign(e, start)? } else { e };
            let semi = !macro_capture && self.eat_punct(";");
            return Ok(Stmt::Expr(e, semi));
        }
        let e = self.expr(true)?;
        if macro_capture {
            return Ok(Stmt::Expr(e, false));
        }
        if self.eat_punct(";") {
            return Ok(Stmt::Expr(e, true));
        }
        let blocky = matches!(e, Expr::Block(..) | Expr::If(..) | Expr::Match(..) | Expr::Loop(..) | Expr::While(..) | Expr::For(..) | Expr::Const(..));
        let mac_brace = matches!(&e, Expr::Macro(_, g, _) if g.starts_with('{'));
        if blocky || mac_brace || self.is_close() {
            return Ok(Stmt::Expr(e, false));
        }
        // A comma after the first expression directly inside a
        // block suggests an array. Keep errors inside let statements
        // and other nested syntax at the unexpected token.
        if self.is_punct(",") && !self.fragment && attr_start > 0 && self.toks[attr_start - 1].text == "{" {
            let start = &self.toks[attr_start - 1];
            return Err(format!("{}:{}: this is a block expression, not an array", start.line, start.col + 1));
        }
        // At a missing semicolon, a leading `{ name: value, ... }` is a
        // literal missing its path. Keep malformed statements like `x: T = v;`
        // or `std:io::stdin();` at the colon instead.
        if self.is_punct(":") && !self.is_punct("::") && self.i >= 2 && self.toks[self.i - 2].text == "{"
            && self.toks[self.i - 1].kind == TokKind::Ident && !self.fragment
            && self.toks[self.i + 1..].iter().find(|t| matches!(t.text.as_ref(), "=" | ";" | "," | "}"))
                .is_some_and(|t| matches!(t.text.as_ref(), "," | "}"))
        {
            let start = &self.toks[self.i - 2];
            return Err(format!("{}:{}: struct literal body without path", start.line, start.col + 1));
        }
        // (where expect_punct puts a missing `;`: right after the expression when the next token is on a later line)
        self.expect_punct(";")?;
        Ok(Stmt::Expr(e, true))
    }

    /// An assignment to a place that starts with a block, `{ x }.a = 1` / `{ t }.0 += 1` (e when none follows)
    #[cold]
    #[inline(never)]
    fn place_assign(&mut self, e: Expr, start: Pos) -> R<Expr> {
        if self.is_punct("=") && !self.punct_at(0, "==") && !self.punct_at(0, "=>") {
            let eq = self.pos();
            self.i += 1;
            return Ok(Expr::Assign(Box::new(e), Box::new(self.expr(true)?), Span { start, at: eq }));
        }
        if let Some(op) = ["<<=", ">>=", "+=", "-=", "*=", "/=", "%=", "^=", "&=", "|="].iter().find(|op| self.punct_at(0, op)) {
            let at = self.pos();
            self.i += op.len();
            return Ok(Expr::AssignOp(op[..op.len() - 1].to_string(), Box::new(e), Box::new(self.expr(true)?), Span { start, at }));
        }
        Ok(e)
    }

    // ------------------------------------------------ Items

    fn generics(&mut self) -> R<Generics> {
        let mut g = Generics::default();
        self.gdefaults.clear();
        if !self.is_punct("<") {
            return Ok(g);
        }
        self.i += 1;
        let mut defaults = Vec::new();
        loop {
            if self.eat_close_angle() {
                break;
            }
            if self.fragment && self.is_punct("#") {
                self.attrs()?;
            }
            if let Some(l) = self.lifetime()? {
                if self.eat_punct(":") {
                    // (`'a: 'b` as the where clause has it)
                    let bs = self.bounds()?;
                    g.preds.push((Ty::Path(None, Path { call_origin: None, global: false, segs: vec![Seg { name: l.clone(), args: Vec::new(), fn_args: None, text: String::new() }], pos: Default::default() }), bs));
                }
                g.params.push(GParam::Lifetime(l));
            } else if self.eat_ident("const") {
                let (kw, nt) = (self.i - 1, self.i);
                let n = self.ident()?;
                self.expect_punct(":")?;
                let t = self.ty()?;
                let mut d = None;
                if self.eat_punct("=") {
                    d = Some(Box::new(self.unary_expr(true)?));
                    self.gdefaults.push((g.params.len() as u32, kw as u32, nt as u32, true));
                }
                g.params.push(GParam::Const(n, t, d));
            } else {
                let nt = self.i;
                let n = self.ident()?;
                let bs = if self.eat_punct(":") { self.bounds()? } else { Vec::new() };
                let d = if self.eat_punct("=") {
                    let s = self.i;
                    let t = self.ty()?;
                    defaults.push((g.params.len(), s, self.i));
                    self.gdefaults.push((g.params.len() as u32, nt as u32, nt as u32, false));
                    Some(t)
                } else {
                    None
                };
                g.params.push(GParam::Ty(n, bs, d));
            }
            if !self.eat_punct(",") {
                if !self.eat_close_angle() {
                    if let Some(GParam::Ty(_, bounds, None)) = g.params.last()
                        && !bounds.is_empty() && let Some(next) = self.tok(0)
                        && next.kind == TokKind::Ident
                    {
                        return Err(self.err_plain(&format!(
                            "expected one of `+`, `,`, `::`, `=`, or `>`, found `{}`", next.text
                        )));
                    }
                    return Err(self.err("expected `>`"));
                }
                break;
            }
        }
        if !defaults.is_empty() {
            self.forward_default(&g, &defaults)?;
        }
        if !self.fragment && self.gdefaults.iter().any(|entry| entry.3) {
            self.forward_const_default(&g)?;
        }
        Ok(g)
    }

    /// A generic parameter's default where rustc rejects it (after parsing, as rustc's checks of the items' generics):
    /// `defs` a type's or a trait's parameters, where one without a default may not follow one with ("generic parameters
    /// with a default must be trailing", at its name); else a fn's or an impl's, where a const parameter's default is
    /// "defaults for generic parameters are not allowed here", at the parameter (a type parameter's is the lint
    /// invalid_type_param_default, which a crate may allow)
    #[cold]
    fn misplaced_default(&mut self, g: &Generics, defs: bool) {
        let ds = std::mem::take(&mut self.gdefaults);
        if defs {
            let d = ds[0];
            let has = |j: usize| ds.iter().any(|e| e.0 as usize == j);
            if g.params.iter().enumerate().skip(d.0 as usize + 1).any(|(j, p)| !matches!(p, GParam::Lifetime(_)) && !has(j)) {
                self.defer(d.2 as usize, "generic parameters with a default must be trailing");
            }
        } else if let Some(d) = ds.iter().find(|d| d.3) {
            self.defer(d.1 as usize, "defaults for generic parameters are not allowed here");
        }
    }

    /// A raw pointer type without its keyword, at its `*` (out of the type parser's hot path)
    #[cold]
    #[inline(never)]
    fn bare_pointer_err(&self) -> String {
        let t = &self.toks[self.i - 1];
        format!("{}:{}: expected `mut` or `const` keyword in raw pointer type", t.line, t.col + 1)
    }

    /// "missing type for `const` item" (or `static`), right after the name or its colon (the token before the current
    /// one, or the current `:`); the parse goes on as if the type were `_`
    #[cold]
    fn missing_item_type(&mut self, kw: &str) {
        let (k, len) = if self.is_punct(":") { (self.i, 1) } else { (self.i - 1, self.toks[self.i - 1].text.chars().count()) };
        if self.deferred.is_none() {
            let t = &self.toks[k];
            self.deferred = Some(format!("{}:{}: missing type for `{kw}` item", t.line, t.col as usize + len + 1));
        }
        if self.is_punct(":") {
            self.i += 1;
        }
    }

    /// E0128: the default of a type parameter names that parameter or one declared after it (`<T = U, U>`). The
    /// defaults: (the parameter's index, the tokens of its default)
    #[cold]
    fn forward_default(&self, g: &Generics, defaults: &[(usize, usize, usize)]) -> R<()> {
        if self.fragment { return Ok(()); }
        for &(pi, s, e) in defaults {
            for k in s..e {
                let t = &self.toks[k];
                if t.kind == TokKind::Ident
                    && !(k > 0 && self.toks[k - 1].text == ":")
                    && g.params[pi..].iter().any(|p| matches!(p, GParam::Ty(n, ..) | GParam::Const(n, ..) if *n == t.text))
                {
                    return Err(format!("{}:{}: generic parameter defaults cannot reference parameters before they are declared (E0128)", t.line, t.col + 1));
                }
            }
        }
        Ok(())
    }

    /// E0128 also applies to a const parameter's default that names itself or a later parameter.
    #[cold]
    fn forward_const_default(&self, g: &Generics) -> R<()> {
        for (index, param) in g.params.iter().enumerate() {
            let GParam::Const(_, _, Some(default)) = param else { continue };
            let refers_forward = |path: &Path, type_head: bool| {
                let name = &path.segs[0].name;
                g.params.iter().position(|param| match param {
                    GParam::Const(param, ..) => !type_head && param == name,
                    GParam::Ty(param, ..) => type_head && param == name,
                    _ => false,
                }).is_some_and(|target| target >= index)
            };
            if let Some(p) = const_default_path(default, &refers_forward) {
                return Err(format!("{}:{}: generic parameter defaults cannot reference parameters before they are declared (E0128)", p.line, p.col + 1));
            }
        }
        Ok(())
    }

    /// The `Self` of a struct, enum or union is unavailable in its const parameter defaults.
    #[cold]
    fn data_const_default(&self, g: &Generics) -> R<()> {
        if !self.fragment {
            for param in &g.params {
                let GParam::Const(_, _, Some(default)) = param else { continue };
                if let Some(p) = const_default_path(default, &|path, _| path.segs[0].name == "Self") {
                    return Err(format!("{}:{}: generic parameters cannot use `Self` in their defaults (E0735)", p.line, p.col + 1));
                }
            }
        }
        Ok(())
    }

    fn where_clause(&mut self, g: &mut Generics) -> R<()> {
        let r = self.where_clause_inner(g);
        if r.is_ok() {
            self.relaxed_duplicates(g);
        }
        desugar_assoc_type_bounds(g, false, false);
        r
    }

    fn where_clause_inner(&mut self, g: &mut Generics) -> R<()> {
        if !self.eat_ident("where") {
            return Ok(());
        }
        // A parameter list immediately after `where` takes precedence over a
        // bare `<T>::Item`. A qualified type such as `<T as Trait>::Item` does not.
        if self.is_punct("<") && (self.punct_at(1, "#") || self.punct_at(1, ">") || self.peek_ident(1, "const")
            || self.tok(1).is_some_and(|t| matches!(t.kind, TokKind::Ident | TokKind::Lifetime))
                && (self.punct_at(2, ">") || self.punct_at(2, ",") || self.punct_at(2, "=")
                    || self.punct_at(2, ":") && !self.punct_at(2, "::")))
        {
            let at = self.pos();
            self.generics()?;
            return Err(format!("{}:{}: generic parameters on `where` clauses are reserved for future use", at.line, at.col + 1));
        }
        loop {
            if self.is_open("{") || self.is_punct(";") || self.is_punct("=") || self.at_end() {
                break;
            }
            if let Some(l) = self.lifetime()? {
                self.expect_punct(":")?;
                let bs = self.bounds()?;
                g.preds.push((Ty::Path(None, Path { call_origin: None, global: false, segs: vec![Seg { name: l, args: Vec::new(), fn_args: None, text: String::new() }], pos: Default::default() }), bs));
            } else {
                let mut binder = vec![];
                if self.eat_ident("for") {
                    // (E0658: a predicate's binder declares only lifetimes, `for<T> T:` (rustc's error at the type or
                    // const parameter's name; associated-type-where-non-lifetime-type))
                    if !self.fragment && self.deferred.is_none() && self.is_punct("<") {
                        let (mut k, mut depth, mut start) = (self.i + 1, 1u32, true);
                        while let Some(t) = self.toks.get(k) {
                            if t.kind == TokKind::Punct && t.text == "<" {
                                depth += 1;
                            } else if t.kind == TokKind::Punct && t.text == ">" && !(k > 0 && self.toks[k - 1].text == "-") {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            } else if start && t.kind == TokKind::Ident {
                                let at = if t.text == "const" { k + 1 } else { k };
                                self.defer(at, "only lifetime parameters can be used in this context");
                                break;
                            }
                            start = depth == 1 && t.kind == TokKind::Punct && t.text == ",";
                            k += 1;
                        }
                    }
                    binder = self.binder_args()?;
                }
                // (`dyn A + 'static: B`: a trait object type takes its bounds)
                let st = self.i;
                let t = if self.is_ident("dyn") || self.is_ident("for") { self.ty()? } else { self.ty_no_bounds()? };
                if !self.fragment && let Ty::Path(None, p) = &t {
                    constraint_check(&self.toks[..self.i], p, st)?;
                }
                if self.i > st + 1 {
                    let higher_ranked = binder.iter().any(|arg| matches!(arg, GArg::Lifetime(l)
                        if self.toks[st..self.i].iter().any(|t| t.kind == TokKind::Lifetime && t.text == *l)));
                    g.predicate_subjects.push((g.preds.len(), self.tokens_text(st, self.i), higher_ranked));
                }
                self.expect_punct(":")?;
                let at = self.i;
                let pb = std::mem::replace(&mut self.pred_binder, !binder.is_empty());
                let bs = self.bounds();
                self.pred_binder = pb;
                let mut bs = bs?;
                // (a relaxed bound is of one of the item's own type parameters, not under a binder: `where Self:
                // ?Sized`, `where Vec<T>: ?Sized` and an impl's `T` in its method's where clause are rustc's "this
                // relaxed bound is not permitted here")
                if !self.fragment && let Some(p) = bs.iter().find_map(|b| if let Bound::Trait(true, p) = b { Some(p) } else { None })
                    && (!binder.is_empty() || !matches!(&t, Ty::Path(None, sp) if !sp.global && sp.segs.len() == 1
                        && sp.segs[0].args.is_empty() && sp.segs[0].fn_args.is_none()
                        && g.params.iter().any(|gp| matches!(gp, GParam::Ty(n, ..) if *n == sp.segs[0].name))))
                {
                    let pos = p.pos;
                    self.defer_pos(pos, "this relaxed bound is not permitted here");
                }
                // (E0261: a lifetime of the bounds that only a binder within the type declares (`(dyn for<'a>
                // Trait1<'a>): Trait1<'a>`): that binder's scope is its type, not the predicate)
                if !self.fragment && let Some(e) = binder_scope_error(&self.toks[st..at], &self.toks[at..self.i], &binder, g) {
                    return Err(e);
                }
                for b in &bs {
                    if let Bound::Trait(_, p) = b {
                        self.hr_output_check(&binder, p, at, Some(&t))?;
                    }
                }
                // (`for<'a> T: 'a`: the bound is of a lifetime the predicate binds, not one of the item: T outlives
                // every region, `T: 'static`)
                for b in bs.iter_mut() {
                    if matches!(b, Bound::Lifetime(l) if binder.iter().any(|a| matches!(a, GArg::Lifetime(x) if x == l))) {
                        *b = Bound::Lifetime("'static".to_string());
                    }
                }
                g.preds.push((t, bs));
            }
            if !self.eat_punct(",") {
                break;
            }
        }
        Ok(())
    }

    fn fields(&mut self) -> R<Fields> {
        if self.is_open("(") {
            self.i += 1;
            let mut v = Vec::new();
            while !self.is_close() {
                self.attrs()?;
                self.vis()?;
                let ft = self.ty()?;
                if !self.fragment && ty_has_infer(&ft) {
                    return Err(self.err_plain("the placeholder `_` is not allowed within types on item signatures for structs (E0121)"));
                }
                v.push(ft);
                if !self.eat_punct(",") {
                    break;
                }
            }
            self.expect_close(")")?;
            return Ok(Fields::Tuple(v));
        }
        if self.is_open("{") {
            self.i += 1;
            let mut v = Vec::new();
            while !self.is_close() {
                self.attrs()?;
                self.vis()?;
                let n = field_name(self.decl_ident()?);
                if !self.fragment && v.iter().any(|(m, _): &(String, Ty)| *m == n) {
                    return Err(self.err(&format!("field `{n}` is already declared (E0124)")));
                }
                self.expect_punct(":")?;
                let ft = self.ty()?;
                if !self.fragment && ty_has_infer(&ft) {
                    return Err(self.err_plain("the placeholder `_` is not allowed within types on item signatures for structs (E0121)"));
                }
                v.push((n, ft));
                if !self.eat_punct(",") {
                    // (no `,` before another field: rustc's error is right after the field, where the comma goes)
                    if !self.is_close() && self.i > 0 {
                        if let Some(nt) = self.tok(0) {
                            let found = if nt.kind == TokKind::Ident && reserved_kw(&nt.text, true) { format!("keyword `{}`", nt.text) } else { format!("`{}`", nt.text) };
                            let pt = &self.toks[self.i - 1];
                            return Err(format!("{}:{}: expected `,`, or `}}`, found {found}", pt.line, pt.col as usize + pt.text.chars().count() + 1));
                        }
                    }
                    break;
                }
            }
            self.expect_close("}")?;
            return Ok(Fields::Named(v));
        }
        Ok(Fields::Unit)
    }

    fn vis(&mut self) -> R<bool> {
        if !self.eat_ident("pub") {
            return Ok(false);
        }
        // (`pub(crate)` / `pub(in m)`; in `struct S(pub (u8, u8))` the group is the field's type)
        if self.is_open("(") && ["crate", "self", "super", "in"].iter().any(|k| self.peek_ident(1, k)) {
            let _ = self.group_text()?;
        }
        Ok(true)
    }

    fn fn_sig(&mut self, quals: Vec<String>, trait_member: bool) -> R<(FnSig, Option<(Pos, bool)>)> {
        let name_at = self.i;
        let name = self.decl_ident()?;
        let mut g = self.generics()?;
        if !self.gdefaults.is_empty() {
            self.misplaced_default(&g, false);
        }
        self.expect_open("(")?;
        let mut recv = None;
        let mut recv_ty: Option<Ty> = None;
        let mut params = Vec::new();
        let mut bodyless_pattern = None;
        let mut first = true;
        let mut variadic = false;
        let in_params = std::mem::replace(&mut self.in_params, true);
        while !self.is_close() {
            self.attrs()?;
            if self.tok(0).is_some_and(|t| matches!(t.text.as_ref(), "&" | "mut" | "self")) {
                let save = self.i;
                let by_ref = if self.eat_punct("&") { Some(self.lifetime()?) } else { None };
                let mutable = self.eat_ident("mut");
                if self.is_ident("self") && !self.punct_at(1, "::") {
                    self.i += 1;
                    let typed = self.eat_punct(":");
                    if typed && by_ref.is_some() {
                        return Err(self.err_plain("type not allowed for shorthand `self` parameter"));
                    }
                    if !first {
                        let token = &self.toks[save];
                        let position = self.shift(token.line, token.col);
                        return Err(format!("{}:{}: unexpected `self` parameter in function", position.line, position.col + 1));
                    }
                    let mut text = String::new();
                    if let Some(lifetime) = &by_ref {
                        text.push('&');
                        if let Some(lifetime) = lifetime {
                            text.push_str(lifetime);
                            text.push(' ');
                        }
                    }
                    if mutable {
                        text.push_str("mut ");
                    }
                    text.push_str("self");
                    let implicit = || Ty::Path(None, Path { call_origin: None, global: false, segs: vec![Seg { name: "Self".to_string(), args: Vec::new(), fn_args: None, text: "Self".to_string() }], pos: Default::default() });
                    let ty = if typed {
                        let ty = self.ty()?;
                        text.push_str(&format!(": {}", ty_text(&ty)));
                        ty
                    } else if let Some(lifetime) = by_ref {
                        Ty::Ref(lifetime, mutable, Box::new(implicit()))
                    } else {
                        implicit()
                    };
                    recv = Some(text);
                    recv_ty = Some(ty);
                    first = false;
                    if !self.eat_punct(",") {
                        break;
                    }
                    continue;
                }
                self.i = save;
            }
            first = false;
            // (C variadics `extern "C" { fn printf(f: *const u8, ...); }`: the arguments past the named ones are passed
            // as they are, FnSig::quals' VARIADIC)
            if self.punct_at(0, "...") {
                // A macro may discard an item fragment, so enforce the
                // pattern requirement only on its actual expansion.
                if !self.in_extern && !self.fragment {
                    return Err(self.err_plain("missing pattern for `...` argument"));
                }
                self.i += 3;
                variadic = true;
                if self.fragment && self.eat_punct(",") {
                    continue;
                }
                break;
            }
            let save = self.i;
            let nd = std::mem::replace(&mut self.no_dup_check, true);
            let p = self.pat();
            self.no_dup_check = nd;
            let p = match p {
                Ok(p) if self.is_punct(":") && !self.punct_at(0, "::") => {
                    self.check_top_alt(&p, save, "function parameters require top-level or-patterns in parentheses")?;
                    self.no_double_binding(&p)?;
                    p
                }
                // A fragment can contain legacy anonymous parameters that do not parse as patterns.
                Err(e) if !self.fragment => return Err(e),
                r => {
                    let at = self.i;
                    self.i = save;
                    match self.ty() {
                        Ok(t) if self.is_punct(",") || self.is_close() => {
                            params.push((Pat::Wild, t));
                            if !self.eat_punct(",") {
                                break;
                            }
                            continue;
                        }
                        _ => {
                            self.i = at;
                            r?;
                            return Err(self.err("expected `:`"));
                        }
                    }
                }
            };
            // (E0130: a foreign fn's parameters are names, `_` or plain)
            if self.in_extern && !self.fragment && !matches!(&p, Pat::Wild | Pat::Ident(false, false, _, None)) && !matches!(&p, Pat::Path(q) if q.segs.len() == 1) {
                let t = &self.toks[save];
                return Err(format!("{}:{}: patterns aren't allowed in foreign function declarations (E0130)", t.line, t.col + 1));
            }
            if trait_member && bodyless_pattern.is_none() {
                let token = &self.toks[save];
                let simple = matches!(&p, Pat::Wild | Pat::Ident(false, _, _, None))
                    || matches!(&p, Pat::Path(q) if !q.global && q.segs.len() == 1 && q.segs[0].args.is_empty());
                if !simple || token.text == "(" {
                    let simple_reference = matches!(&p, Pat::Ref(false, inner) if matches!(&**inner, Pat::Ident(false, false, _, None)));
                    bodyless_pattern = Some((self.shift(token.line, token.col), simple_reference || simple));
                }
            }
            self.expect_punct(":")?;
            let t = if self.punct_at(0, "...") {
                variadic = true;
                if !self.fragment && !self.in_extern && !quals.iter().any(|q| q.starts_with("extern ") && q != "extern \"Rust\"") {
                    return Err(self.err_plain("C-variadic functions with the Rust calling convention are not supported (E0045)"));
                }
                self.i += 3;
                if self.in_extern {
                    self.eat_punct(",");
                    break;
                }
                Ty::Path(None, Path { global: false, call_origin: None, pos: self.pos(), segs: vec![Seg { name: "VaList".into(), args: vec![], fn_args: None, text: String::new() }] })
            } else {
                let ty_at = self.i;
                let t = self.ty()?;
                if !self.fragment && ty_has_infer(&t) {
                    // (at the type's `_`, as rustc, `Vec<\n_>` on the `_`'s line; a macro's `$t`, with no `_` of the
                    // source's, at the type: where the macro is called)
                    let end = self.i;
                    self.i = (ty_at..end).find(|&k| self.toks.get(k).is_some_and(|t| t.kind == TokKind::Ident && t.text == "_")).unwrap_or(ty_at);
                    return Err(self.err_plain(PLACEHOLDER_FN));
                }
                t
            };
            params.push((p, t));
            if !self.eat_punct(",") {
                break;
            }
        }
        if params.len() + usize::from(recv.is_some()) > u16::MAX as usize {
            let token = &self.toks[name_at];
            let at = self.shift(token.line, token.col);
            return Err(format!("{}:{}: function can not have more than 65535 arguments", at.line, at.col + 1));
        }
        self.in_params = in_params;
        self.expect_close(")")?;
        let ret_at = self.i;
        let ret = if self.eat_punct("->") { Some(self.ty()?) } else { None };
        // (`-> impl Future<Output = T>` (+ Send ..): the future an `async fn` gives, `__AsyncFut<T>`, so that a trait's
        // `async fn` and an impl's desugared one agree; acg coerces another future to it, see async_fut_ty)
        let mut no_capture = false;
        let ret = match ret {
            Some(Ty::Impl(bs)) => match future_output_bound(&bs) {
                Some(t) => {
                    no_capture = crate::regions::captures_no_lifetime_nested(&bs);
                    Some(async_fut_ty(t, self.pos()))
                }
                None => Some(Ty::Impl(bs)),
            },
            r => r,
        };
        if !self.fragment && (ret.as_ref().is_some_and(ty_has_infer) || recv_ty.as_ref().is_some_and(ty_has_infer)) {
            return Err(self.err_plain(PLACEHOLDER_FN));
        }
        // (an associated type binding to an `impl Trait` in the result, `-> impl Tr<Assoc = impl Sized>` (or `= (impl
        // Sized)`), which the type itself does not tell from a bound, `Assoc: Sized`: a nested opaque type of its own
        // (regionck's nested_opaque_binder_capture). Marked with the trait's and the binding's names, `#ret_binding_impl:Tr:Assoc`)
        let mut quals = quals;
        if variadic {
            if !self.fragment && quals.iter().any(|q| q == "async") {
                return Err(self.err_plain("functions cannot be both `async` and C-variadic"));
            }
            quals.push(VARIADIC.to_string());
        }
        if no_capture && !quals.iter().any(|q| q == "async") {
            quals.push(OPAQUE_FUTURE.to_string());
        }
        if ret.is_some() {
            for k in ret_at + 1..self.i.saturating_sub(1) {
                let is = |k: usize, kind: TokKind, s: &str| self.toks.get(k).is_some_and(|t| t.kind == kind && t.text == s);
                if !is(k, TokKind::Punct, "=") {
                    continue;
                }
                let mut j = k + 1;
                while is(j, TokKind::Open, "(") {
                    j += 1;
                }
                if let (true, Some(n)) = (is(j, TokKind::Ident, "impl"), self.toks.get(k - 1).filter(|t| t.kind == TokKind::Ident)) {
                    // (and the trait whose arguments it is in: the name before the `<` that opens them, as two bounds
                    // may bind associated types of one name, `A<'a, X: Sized> + B<'b, X = impl Sized>`)
                    let mut depth = 0i32;
                    let mut tr = None;
                    for b in (ret_at..k.saturating_sub(1)).rev() {
                        let t = &self.toks[b];
                        if t.kind != TokKind::Punct {
                            continue;
                        }
                        depth += t.text.matches('>').count() as i32 - t.text.matches("->").count() as i32;
                        depth -= t.text.matches('<').count() as i32;
                        if depth < 0 {
                            tr = b.checked_sub(1).and_then(|b| self.toks.get(b)).filter(|t| t.kind == TokKind::Ident).map(|t| t.text.clone());
                            break;
                        }
                    }
                    let q = format!("{RET_BINDING_IMPL}:{}:{}", tr.unwrap_or_default(), n.text);
                    if !quals.contains(&q) {
                        quals.push(q);
                    }
                }
            }
        }
        self.where_clause_inner(&mut g)?;
        self.relaxed_duplicates(&g);
        desugar_assoc_type_bounds(&mut g, true, false);
        // (an `async fn`'s result is a future of what it returns (`__AsyncFut<T>`, its body kept until polled: see
        //  async_body))
        let ret = if quals.iter().any(|q| q == "async") { Some(async_fut_ty(ret.unwrap_or(Ty::Tuple(vec![])), self.pos())) } else { ret };
        Ok((FnSig { name, generics: g, recv, recv_ty, params, ret, quals }, bodyless_pattern))
    }

    fn items_in_braces(&mut self) -> R<Vec<Item>> {
        self.expect_open("{")?;
        let mut v = Vec::new();
        while !self.is_close() {
            if self.at_end() {
                return Err(self.err("unclosed `{`"));
            }
            if self.is_punct("#") && self.peek_is(1, "!") {
                let _ = self.attr()?;
                continue;
            }
            v.push(self.item()?);
        }
        self.expect_close("}")?;
        Ok(v)
    }

    pub fn item(&mut self) -> R<Item> {
        let attr_start = self.i;
        let attrs = self.attrs()?;
        if !attrs.is_empty() && (self.is_close() || self.at_end()) {
            let attr = &self.toks[attr_start];
            return Err(format!("{}:{}: expected item after attributes", attr.line, attr.col + 1));
        }
        let (line, col) = self.tok(0).map(|t| (t.line, t.col)).unwrap_or_default();
        let vis = self.vis()?;
        self.init_text = String::new();
        let derive_default = if self.is_ident("enum") && !self.fragment {
            // Find Default in the derive that requests it. Other attributes can also name it.
            let mut i = attr_start;
            attrs.iter().find_map(|attr| {
                let start = i;
                i += 2; // # [
                let mut depth = 1;
                while depth > 0 {
                    match self.toks[i].kind {
                        TokKind::Open => depth += 1,
                        TokKind::Close => depth -= 1,
                        _ => {}
                    }
                    i += 1;
                }
                if derive_names(std::slice::from_ref(attr)).iter().any(|n| n == "Default") {
                    self.toks[start..i].iter().find(|t| t.text == "Default").map(|t| (t.line, t.col + 1))
                } else {
                    None
                }
            })
        } else {
            None
        };
        let mut enum_default = None;
        let mut open_variants = vec![];
        let trait_member = std::mem::take(&mut self.trait_member);
        let kind = self.item_kind(derive_default, &mut enum_default, &mut open_variants, trait_member)?;
        let init_text = std::mem::take(&mut self.init_text);
        Ok(Item { attrs: attrs, vis: vis, kind: kind, line: line, col: col, init_text: init_text, enum_default, open_variants })
    }

    fn item_kind(&mut self, derive_default: Option<(u32, u32)>, enum_default: &mut Option<usize>, open_variants: &mut Vec<u64>, trait_member: bool) -> R<ItemKind> {
        if self.fragment && (self.punct_at(0, "::")
            || self.is_ident("union") && self.punct_at(1, "!")
            || self.is_ident("macro_rules") && self.punct_at(1, "!") && self.tok(2).is_some_and(|t| t.kind == TokKind::Open))
        {
            return self.item_macro();
        }
        let mut quals = Vec::new();
        loop {
            if self.is_ident("const") && (self.peek_ident(1, "fn") || self.peek_ident(1, "unsafe") || self.peek_ident(1, "extern") || self.fragment && self.peek_ident(1, "async")) {
                quals.push("const".to_string());
                self.i += 1;
            } else if self.specialization_modifier(0) {
                self.i += 1;
            } else if self.is_ident("safe") && (self.peek_ident(1, "fn") || self.peek_ident(1, "static")) {
                // (`unsafe extern { safe fn f(); }`)
                if self.in_extern {
                    quals.push("safe".to_string());
                }
                self.i += 1;
            } else if self.is_ident("async") && !self.peek_is(1, "{") {
                quals.push("async".to_string());
                self.i += 1;
            } else if self.is_ident("unsafe") && !self.peek_is(1, "{") {
                quals.push("unsafe".to_string());
                self.i += 1;
            } else if self.is_ident("extern") && !self.peek_ident(1, "crate") && !(self.tok(1).is_some_and(|t| t.kind == TokKind::Lit) && self.tok(2).is_some_and(|t| t.kind == TokKind::Open)) && !self.peek_is(1, "{") {
                self.i += 1;
                let abi = if self.tok(0).is_some_and(|t| t.kind == TokKind::Lit) {
                    let abi = &self.toks[self.i].text;
                    self.i += 1;
                    if (abi.starts_with('r') || abi.contains('\\'))
                        && crate::cfg::str_value(abi).as_deref() == Some("Rust")
                    {
                        "\"Rust\"".to_owned()
                    } else {
                        abi.to_string()
                    }
                } else {
                    String::new()
                };
                quals.push(format!("extern {abi}"));
            } else {
                break;
            }
        }
        let Some(t) = self.tok(0) else { return Err(self.err("expected an item")) };
        if t.kind != TokKind::Ident {
            return Err(self.err("expected an item"));
        }
        let kw = t.text.as_ref();
        let is_union = kw == "union";
        let is_auto = kw == "auto";
        match kw {
            "fn" => {
                self.i += 1;
                let (mut sig, bodyless_pattern) = self.fn_sig(quals, trait_member)?;
                if self.eat_punct(";") {
                    if let Some((at, simple_pattern)) = bodyless_pattern {
                        let kind = if simple_pattern { "functions" } else { "methods" };
                        return Err(format!("{}:{}: patterns aren't allowed in {kind} without bodies (E0642)", at.line, at.col + 1));
                    }
                    return Ok(ItemKind::Fn(sig, None));
                }
                if self.in_extern && self.peek_is(0, "}") {
                    let prev = &self.toks[self.i - 1];
                    let end = self.shift(prev.line, prev.col + prev.text.chars().count() as u32);
                    return Err(format!("{}:{}: expected `;` after foreign function declaration", end.line, end.col + 1));
                }
                // (E0415: a name bound by two parameters of a fn with a body; a declaration (a trait's, an extern
                // one) may repeat one)
                if !self.fragment && sig.params.len() > 1 && !sig.params.iter().all(|(p, _)| matches!(p, Pat::Wild)) {
                    let mut seen = crate::fxhash::FxSet::default();
                    if let Some(n) = sig.params.iter().find_map(|(p, _)| double_binding(p, &mut seen)) {
                        return Err(self.err(&format!("identifier `{n}` is bound more than once in this parameter list (E0415)")));
                    }
                }
                let st = self.i;
                let body_pos = self.pos();
                let is_async = sig.quals.iter().any(|q| q == "async");
                let saved = std::mem::replace(&mut self.in_async, is_async);
                let saved_c = std::mem::replace(&mut self.in_const, false);
                let b = self.block();
                self.in_async = saved;
                self.in_const = saved_c;
                let b = b?;
                let b = if is_async {
                    // (the parameters move into the future, even those the body does not use, and drop with it in
                    //  rustc's order, the last first and `self` last: the closure captures them in the order of
                    //  `let _ = (&b, &a, &self);` and drops them so. A `_` / pattern one is kept whole under a name of
                    //  its own and bound by the body, `let (x, _) = __exr_p1;`, so `async fn f(_: Guard)` keeps the
                    //  guard. At no position, see async_fn_inner)
                    let path = |n: &str| Expr::Path(None, Path { call_origin: None, global: false, segs: vec![Seg { name: n.into(), args: vec![], fn_args: None, text: String::new() }], pos: Pos::default() });
                    let mut keep = Vec::new();
                    let mut lets = Vec::new();
                    for (i, (p, _)) in sig.params.iter_mut().enumerate() {
                        match p {
                            Pat::Ident(false, _, n, None) => keep.push(n.clone()),
                            _ => {
                                let n = format!("__exr_p{i}");
                                let pat = std::mem::replace(p, Pat::Ident(false, binds_ref_mut(p), n.clone(), None));
                                if !matches!(pat, Pat::Wild) {
                                    lets.push(Stmt::Let(pat, None, Some(path(&n)), None, Pos::default()));
                                }
                                keep.push(n);
                            }
                        }
                    }
                    keep.reverse();
                    if sig.recv.is_some() {
                        keep.push("self".into());
                    }
                    let mut pre = Vec::new();
                    if !keep.is_empty() {
                        pre.push(Stmt::Let(Pat::Wild, None, Some(Expr::Tuple(keep.iter().map(|n| Expr::Ref(false, Box::new(path(n)))).collect())), None, Pos::default()));
                    }
                    pre.extend(lets);
                    async_body(b, body_pos, pre)
                } else {
                    b
                };
                // The argument list borrows the current call frame and
                // cannot be returned with a caller-provided lifetime.
                if !self.fragment && sig.quals.iter().any(|q| q == VARIADIC)
                    && let Some((Pat::Ident(_, _, param, _), _)) = sig.params.last()
                    && let Some(Ty::Path(None, ret)) = &sig.ret
                    && ret.segs.last().is_some_and(|s| s.name == "VaList")
                    && let Some(Stmt::Expr(Expr::Path(None, p), false)) = b.stmts.last()
                    && matches!(p.segs.as_slice(), [s] if s.name == *param)
                {
                    return Err(format!("{}:{}: lifetime may not live long enough to return the variadic arguments", p.pos.line, p.pos.col + 1));
                }
                // (a `const fn`'s body text: constants may call it)
                if sig.quals.iter().any(|q| q == "const") {
                    self.init_text = self.tokens_text(st, self.i);
                }
                Ok(ItemKind::Fn(sig, Some(b)))
            }
            "struct" | "union" => {
                self.i += 1;
                let n = self.decl_ident()?;
                let mut g = self.generics()?;
                if !self.gdefaults.is_empty() {
                    self.data_const_default(&g)?;
                    self.misplaced_default(&g, true);
                }
                let w0 = self.i;
                if let Err(e) = self.where_clause(&mut g) {
                    // A tuple followed by a semicolon is the struct body,
                    // not a predicate whose colon was omitted.
                    if self.is_punct(";") && self.i > w0 && self.toks[self.i - 1].text == ")" {
                        self.i = w0;
                        return Err(self.err_plain("where clauses are not allowed before tuple struct bodies"));
                    }
                    return Err(e);
                }
                self.self_wf_overflow(w0, &n);
                let f = self.fields()?;
                let w1 = self.i;
                self.where_clause(&mut g)?;
                self.self_wf_overflow(w1, &n);
                self.eat_punct(";");
                if is_union {
                    return Ok(ItemKind::Union(n, g, f));
                }
                Ok(ItemKind::Struct(n, g, f))
            }
            "enum" => {
                self.i += 1;
                let n = self.decl_ident()?;
                let mut g = self.generics()?;
                if !self.gdefaults.is_empty() {
                    self.data_const_default(&g)?;
                    self.misplaced_default(&g, true);
                }
                self.where_clause(&mut g)?;
                self.expect_open("{")?;
                let mut vs = Vec::new();
                while !self.is_close() {
                    let mut defaults = 0;
                    let mut non_exhaustive = false;
                    while self.is_punct("#") && !self.peek_is(1, "!") {
                        let at = self.i;
                        let attr = self.attr()?;
                        if derive_default.is_some() {
                            if self.toks[at + 2].text == "default" {
                                if attr != "#[ default ]" {
                                    let t = &self.toks[at];
                                    return Err(format!("{}:{}: `#[default]` attribute does not accept a value", t.line, t.col + 1));
                                }
                                defaults += 1;
                            }
                        }
                        non_exhaustive |= attr == "#[ non_exhaustive ]";
                    }
                    if non_exhaustive {
                        open_variants.push(vs.len() as u64);
                    }
                    if self.fragment {
                        self.vis()?;
                    }
                    let vat = self.i;
                    let vn = self.decl_ident()?;
                    // (E0428: two variants of one name)
                    if !self.fragment && vs.iter().any(|v: &(String, Fields, Option<Expr>)| v.0 == vn) {
                        let t = &self.toks[vat];
                        return Err(format!("{}:{}: the name `{vn}` is defined multiple times (E0428)", t.line, t.col + 1));
                    }
                    let f = self.fields()?;
                    if !self.fragment && let Some((line, col)) = derive_default {
                        if defaults > 0 {
                            let at = &self.toks[vat];
                            let error = if defaults > 1 {
                                Some("multiple `#[default]` attributes")
                            } else if !matches!(f, Fields::Unit) {
                                Some("the `#[default]` attribute may only be used on unit enum variants")
                            } else if non_exhaustive {
                                Some("default variant must be exhaustive")
                            } else {
                                None
                            };
                            if let Some(msg) = error {
                                return Err(format!("{}:{}: {msg}", at.line, at.col + 1));
                            }
                            if enum_default.replace(vs.len()).is_some() {
                                return Err(format!("{line}:{col}: multiple declared defaults"));
                            }
                        }
                    }
                    let d = if self.eat_punct("=") { Some(self.const_expr()?) } else { None };
                    vs.push((vn, f, d));
                    if !self.eat_punct(",") {
                        break;
                    }
                }
                self.expect_close("}")?;
                if !self.fragment && let Some((line, col)) = derive_default {
                    if enum_default.is_none() {
                        return Err(format!("{line}:{col}: `#[derive(Default)]` on enum with no `#[default]` (E0665)"));
                    }
                }
                Ok(ItemKind::Enum(n, g, vs))
            }
            "impl" => {
                self.i += 1;
                let mut g = if self.is_punct("<") && !self.punct_at(1, ">") {
                    let start = self.i;
                    match self.generics() {
                        Err(_) if self.fragment => {
                            // An opening angle can belong to a qualified self type.
                            self.i = start;
                            self.gdefaults.clear();
                            Generics::default()
                        }
                        parsed => parsed?,
                    }
                } else {
                    Generics::default()
                };
                if !self.gdefaults.is_empty() {
                    self.misplaced_default(&g, false);
                }
                // (`impl<> T<> for S<>`: empty generics; also `impl< >`, as a macro's `impl< $($t,)* >` gives them for no `$t`)
                if self.is_punct("<") && self.punct_at(1, ">") {
                    self.i += 2;
                }
                // `impl ! {}` implements methods on the never type.
                let neg = !self.peek_is(1, "{") && !self.peek_ident(1, "where") && self.eat_punct("!");
                // (`impl dyn Tr + 'a { .. }` / `impl X for dyn Tr + Send`: the self type takes bounds)
                let first = if self.is_ident("dyn") { self.ty()? } else { self.ty_no_bounds()? };
                let (tr, self_ty) = if self.eat_ident("for") {
                    let p = match first {
                        Ty::Path(None, p) => p,
                        _ => return Err(self.err("expected a trait path")),
                    };
                    let ty = if self.punct_at(0, "..") && !self.punct_at(0, "...") {
                        if !self.fragment {
                            return Err(self.err_plain("`impl Trait for .. {}` is an obsolete syntax"));
                        }
                        self.i += 2;
                        Ty::Infer
                    } else {
                        // Older editions allow a bare object with bounds,
                        // e.g. impl<'a> A for fmt::Write + 'a.
                        self.ty()?
                    };
                    (Some((neg, p)), ty)
                } else {
                    if !self.is_ident("where") && self.tok(0).is_some_and(|t| t.kind == TokKind::Ident) {
                        return Err(self.err_plain("missing `for` in a trait impl"));
                    }
                    (None, first)
                };
                self.where_clause_inner(&mut g)?;
                self.relaxed_duplicates(&g);
                desugar_assoc_type_bounds(&mut g, true, true);
                let items = self.items_in_braces()?;
                Ok(ItemKind::Impl(g, tr, self_ty, items))
            }
            "trait" | "auto" if !is_auto || self.fragment && self.peek_ident(1, "trait") => {
                self.i += if is_auto { 2 } else { 1 };
                let n = self.decl_ident()?;
                let mut g = self.generics()?;
                if !self.gdefaults.is_empty() {
                    self.misplaced_default(&g, true);
                }
                if self.fragment && self.eat_punct("=") {
                    self.bounds()?;
                    self.where_clause(&mut g)?;
                    self.expect_punct(";")?;
                    return Ok(ItemKind::Trait(n, g, Vec::new(), Vec::new()));
                }
                let sup = if self.eat_punct(":") { self.bounds()? } else { Vec::new() };
                if !self.fragment && let Some(p) = sup.iter().find_map(|b| if let Bound::Trait(true, p) = b { Some(p) } else { None }) {
                    let pos = p.pos;
                    self.defer_pos(pos, "relaxed bounds are not permitted in supertrait bounds");
                }
                self.where_clause(&mut g)?;
                let items = self.items_in_braces()?;
                Ok(ItemKind::Trait(n, g, sup, items))
            }
            "use" => {
                self.i += 1;
                let mut s = String::new();
                let mut prev_word = false;
                // (the path before each open `{`, and since it: an import of `self` of the crate root, `self` or `super`
                // has no name (E0431, rustc 1.100's message, at the `self`))
                let (mut prefixes, mut path): (Vec<String>, String) = (vec![], String::new());
                while !self.is_punct(";") {
                    if self.is_punct("#") && (self.peek_is(1, "[") || self.peek_is(1, "!") && self.peek_is(2, "[")) {
                        return Err(self.err_plain("attributes are not allowed inside imports"));
                    }
                    let t = self.tok(0).ok_or_else(|| self.err("unterminated use"))?;
                    let leaf = t.kind == TokKind::Ident && t.text == "self" && path.is_empty() && (self.peek_is(1, "}") || self.peek_is(1, ",") || self.peek_is(1, ";"));
                    if leaf && !self.fragment {
                        // (`use self;`, `use {self};`, `use crate::{self};`, `use super::{self};`; not `use ::{self};`, which is
                        // another error, nor a module's `self`)
                        let outer = prefixes.last().map_or("", String::as_str);
                        if !outer.starts_with("::") && outer.trim_end_matches("::").split("::").all(|w| matches!(w, "" | "crate" | "self" | "super")) {
                            return Err(self.err_plain("imports need to be explicitly named"));
                        }
                    }
                    match t.text.as_ref() {
                        "{" => {
                            prefixes.push(format!("{}{}", prefixes.last().map_or("", String::as_str), path));
                            path.clear();
                        }
                        "}" => {
                            prefixes.pop();
                            path.clear();
                        }
                        "," => path.clear(),
                        _ => path.push_str(&t.text),
                    }
                    let t = self.tok(0).ok_or_else(|| self.err("unterminated use"))?;
                    // (a name does not come right after a name / `}`: `use a::{b} struct X` is missing a `;`)
                    let word = t.kind == TokKind::Ident || (t.kind == TokKind::Close);
                    // (`use foo::{bar} as baz;` / `use foo::* as baz;`: a group or a glob has no name to rename)
                    if t.text == "as" && prefixes.is_empty() && (s.ends_with('}') || s.ends_with('*')) {
                        return Err(self.err_plain("expected `;`, found keyword `as`"));
                    }
                    if prev_word && t.kind == TokKind::Ident && t.text != "as" && !s.ends_with("as") {
                        return Err(self.err("expected `;`"));
                    }
                    // (a lone `:` for `::`, `use std:fs::File;`; and in a braced list a token that cannot follow a
                    // name, `use x::{A. B};`: rustc's messages, at the token)
                    if t.kind == TokKind::Punct && prev_word {
                        let pair = t.text == ":" && t.joint && self.punct_at(1, ":");
                        if t.text == ":" && !pair {
                            return Err(self.err_plain("expected `::`, found `:`"));
                        }
                        if !prefixes.is_empty() && !pair && !matches!(t.text.as_ref(), "," | "}" | "{" | "*" | ":") {
                            return Err(self.err_plain(&format!("expected one of `,`, `::`, `as`, or `}}`, found `{}`", t.text)));
                        }
                    }
                    prev_word = word;
                    s.push_str(&t.text);
                    self.i += 1;
                }
                self.i += 1;
                Ok(ItemKind::Use(s))
            }
            "const" => {
                self.i += 1;
                if self.in_extern {
                    return Err(self.err_plain("extern items cannot be `const`"));
                }
                let n = if self.eat_ident("_") { "_".to_string() } else { self.ident()? };
                // (no type before the value, `const FOO = 1;` / `const FOO: = 1;`: rustc's error after the name or the
                // colon, reported after the parse as its type check reports it)
                if self.is_punct("=") || (self.is_punct(":") && self.punct_at(1, "=")) {
                    self.missing_item_type("const");
                }
                let t = if self.eat_punct(":") { Some(self.ty()?) } else { None };
                if !self.fragment && t.as_ref().is_some_and(ty_has_infer) {
                    return Err(self.err_plain("the placeholder `_` is not allowed within types on item signatures for constants (E0121)"));
                }
                let e = if self.eat_punct("=") {
                    let st = self.i;
                    let e = self.const_expr()?;
                    self.init_text = self.tokens_text(st, self.i);
                    Some(e)
                } else {
                    None
                };
                self.expect_punct(";")?;
                Ok(ItemKind::Const(n, t, e))
            }
            "static" => {
                let start = self.i;
                self.i += 1;
                let m = self.eat_ident("mut");
                let n = self.decl_ident()?;
                let missing = self.is_punct("=") || (self.is_punct(":") && self.punct_at(1, "="));
                let t = if missing {
                    self.missing_item_type("static");
                    Ty::Infer
                } else {
                    self.expect_punct(":")?;
                    self.ty()?
                };
                if !self.fragment && !missing && ty_has_infer(&t) {
                    return Err(self.err_plain("the placeholder `_` is not allowed within types on item signatures for static variables (E0121)"));
                }
                // (`static X: T;` in an extern block: a symbol of the program it links with, no initializer)
                if self.is_punct(";") && !self.in_extern && !self.fragment {
                    return Err(self.err("free static item without body"));
                }
                if self.eat_punct(";") {
                    self.init_text = EXTERN_STATIC.to_string();
                    let seg = Seg { name: EXTERN_STATIC.to_string(), args: vec![], fn_args: None, text: EXTERN_STATIC.to_string() };
                    return Ok(ItemKind::Static(m, n, t, Expr::Path(None, Path { call_origin: None, global: false, segs: vec![seg], pos: Default::default() })));
                }
                if self.in_extern && !self.fragment && self.is_punct("=") {
                    let keyword = &self.toks[start];
                    return Err(format!("{}:{}: incorrect `static` inside `extern` block", keyword.line, keyword.col + 1));
                }
                self.expect_punct("=")?;
                let st = self.i;
                let e = self.const_expr()?;
                self.init_text = self.tokens_text(st, self.i);
                self.expect_punct(";")?;
                Ok(ItemKind::Static(m, n, t, e))
            }
            "type" => {
                self.i += 1;
                let n = self.decl_ident()?;
                let mut g = self.generics()?;
                let bs = if self.eat_punct(":") { self.bounds()? } else { Vec::new() };
                // (E0203 of an associated type's bounds, `type Type: ?Sized + ?Sized;`)
                if !self.fragment && bs.iter().filter(|b| matches!(b, Bound::Trait(true, _))).count() > 1 {
                    self.relaxed_duplicates(&Generics { params: vec![GParam::Ty(String::new(), bs.clone(), None)], preds: vec![], predicate_subjects: vec![] });
                }
                self.where_clause(&mut g)?;
                let t = if self.eat_punct("=") { Some(self.ty()?) } else { None };
                // (not the parser's own `type __B = dyn ..;`, which reads a bound's text)
                if !self.fragment && n != "__B" && t.as_ref().is_some_and(ty_has_infer) {
                    return Err(self.err_plain("the placeholder `_` is not allowed within types on item signatures for type aliases (E0121)"));
                }
                // (a generic associated type's where clause after the value: `type Item<'a> = &'a T where T: 'a;`)
                self.where_clause(&mut g)?;
                self.expect_punct(";")?;
                Ok(ItemKind::Type(n, g, bs, t))
            }
            "mod" => {
                self.i += 1;
                let n = self.decl_ident()?;
                if self.eat_punct(";") {
                    return Ok(ItemKind::Mod(n, None));
                }
                Ok(ItemKind::Mod(n, Some(self.items_in_braces()?)))
            }
            "extern" => {
                self.i += 1;
                if self.eat_ident("crate") {
                    let n = self.ident()?;
                    if self.eat_ident("as") {
                        let _ = self.ident()?;
                    }
                    self.expect_punct(";")?;
                    return Ok(ItemKind::ExternCrate(n));
                }
                let rust_abi = if let Some(token) = self.tok(0).filter(|token| token.kind == TokKind::Lit) {
                    let rust_abi = crate::cfg::str_value(&token.text).as_deref() == Some("Rust");
                    self.i += 1;
                    rust_abi
                } else {
                    false
                };
                let outer = std::mem::replace(&mut self.in_extern, true);
                let items = self.items_in_braces();
                self.in_extern = outer;
                Ok(ItemKind::Extern(items?, rust_abi))
            }
            "macro" if self.fragment => {
                self.i += 1;
                let name = self.ident()?;
                if self.is_open("(") {
                    self.group_text()?;
                }
                if !self.is_open("{") {
                    return Err(self.err("expected `{`"));
                }
                Ok(ItemKind::MacroRules(name, self.group_text()?))
            }
            "macro_rules" => {
                self.i += 1;
                self.expect_punct("!")?;
                let n = self.ident()?;
                let g = self.group_text()?;
                self.eat_punct(";");
                Ok(ItemKind::MacroRules(n, g))
            }
            _ => {
                if quals.iter().any(|q| q == "unsafe") && self.is_open("{") {
                    return Err(self.err("expected an item"));
                }
                self.item_macro()
            }
        }
    }

    /// A macro invocation in item position.
    fn item_macro(&mut self) -> R<ItemKind> {
        let path = self.path(false)?;
        if !self.eat_punct("!") {
            return Err(self.err("expected an item"));
        }
        let group = self.group_text()?;
        self.eat_punct(";");
        Ok(ItemKind::Macro(path, group))
    }
}

// ---------------------------------------------------------------- Display (for checking)

/// E0586: `1..=` / `0..= =` / `X...`, an inclusive range with no end. at: the `..=`'s first token
#[cold]
fn no_end_err(toks: &[ParseTok<'_>], at: usize) -> String {
    match toks.get(at) {
        Some(t) => format!("{}:{}: inclusive range with no end (E0586)", t.line, t.col + 1),
        None => "inclusive range with no end (E0586)".to_string(),
    }
}

/// E0229: `<I as Foo<A = Bar>>::A`, `where T<Bogus = Foo>: A`, an associated item's constraint where a path names a
/// type, or a trait it is not a bound of. st: the path's first token
fn constraint_check(toks: &[ParseTok<'_>], p: &Path, st: usize) -> R<()> {
    if let Some(name) = p.segs.iter().flat_map(|s| &s.args).find_map(|a| match a {
        GArg::Bind(name, _) => Some(name),
        _ => None,
    }) {
        let at = (st + 1..toks.len()).find(|&i| toks[i].kind == TokKind::Ident && toks[i].text == *name
            && toks.get(i + 1).is_some_and(|next| matches!(next.text.as_ref(), "=" | ":" | "<"))).unwrap_or(st);
        return Err(constraint_err(toks, at));
    }
    Ok(())
}

#[cold]
fn constraint_err(toks: &[ParseTok<'_>], st: usize) -> String {
    match toks.get(st) {
        Some(t) => format!("{}:{}: associated item constraints are not allowed here (E0229)", t.line, t.col + 1),
        None => "associated item constraints are not allowed here (E0229)".to_string(),
    }
}

/// `u32::max_value()` / `i8::min_value()`, a call of an integer type's deprecated associated fn
/// (`#[deprecated(since = "TBD")]`, which warns of nothing): its type and the constant it is, `MAX` / `MIN` (#265:
/// getrandom's `const UNINIT: usize = usize::max_value();`, ipnet's netmasks). Type inference, the constant evaluator
/// and acg each read the call as that constant (`u32::MAX`); the syntax tree keeps the call, as syn's has it. The
/// type by a primitive's name only: rustc takes the inherent fn before any trait's (num-traits' `Bounded`), and an
/// alias (`type W = u64;`) is not one
pub fn int_bound_call(f: &Expr, args: &[Expr]) -> Option<(crate::types::Ty, &'static str)> {
    let Expr::Path(None, p) = f else { return None };
    let [t, f] = p.segs.as_slice() else { return None };
    let c = match f.name.as_str() {
        "max_value" => "MAX",
        "min_value" => "MIN",
        _ => return None,
    };
    if !args.is_empty() || p.global || !t.args.is_empty() || !f.args.is_empty() {
        return None;
    }
    let t = crate::types::Ty::from_suffix(&t.name).filter(|t| t.is_int())?;
    Some((t, c))
}

/// Associated type bounds of a generic parameter's or a where clause's trait bound (`A: Iterator<Item: Copy>`): the
/// bound without them (`A: Iterator`) and a predicate of each on its projection (`<A as Iterator>::Item: Copy`), as
/// rustc desugars them, so that the projection is known to meet them in the item (also nested, `E: Three<A:
/// Iterator<Item: Copy>>`). Not in a trait object's or an `impl Trait`'s bounds
fn desugar_assoc_type_bounds(g: &mut Generics, inline_opaque: bool, qualify: bool) {
    // `Item = impl Copy` has the same constraint as `Item: Copy` in an
    // inline generic bound on a function or an impl.
    fn has_atb(s: &Seg, inline_opaque: bool) -> bool {
        s.args.iter().any(|a| matches!(a, GArg::Bind(n, Ty::Impl(_)) if inline_opaque || bind_is_bound(s, n)))
    }
    let atb = |bs: &[Bound], opaque| bs.iter().any(|b| matches!(b, Bound::Trait(_, p) if p.segs.last().is_some_and(|s| has_atb(s, opaque))));
    if !g.params.iter().any(|p| matches!(p, GParam::Ty(_, bs, _) if atb(bs, inline_opaque)))
        && !g.preds.iter().any(|(_, bs)| atb(bs, false))
    {
        return;
    }
    // (the predicates a bound's associated type bounds make, the bound left without them)
    fn split(subject: &Ty, bs: &mut [Bound], out: &mut Vec<(Ty, Vec<Bound>)>, depth: u32, inline_opaque: bool, qualify: bool) {
        // (the names that more than one of the bounds bounds)
        let mut seen: Vec<&str> = vec![];
        let mut shared: Vec<String> = vec![];
        for b in bs.iter() {
            let Bound::Trait(_, p) = b else { continue };
            let Some(last) = p.segs.last() else { continue };
            let mut mine: Vec<&str> = last.args.iter().filter_map(|a| match a {
                GArg::Bind(n, Ty::Impl(_)) if inline_opaque || bind_is_bound(last, n) => Some(n.as_str()),
                _ => None,
            }).collect();
            mine.dedup();
            for n in mine {
                if seen.contains(&n) {
                    shared.push(n.to_string());
                } else {
                    seen.push(n);
                }
            }
        }
        for b in bs.iter_mut() {
            let Bound::Trait(_, p) = b else { continue };
            let Some(last) = p.segs.last_mut() else { continue };
            if !has_atb(last, inline_opaque) {
                continue;
            }
            let mut moved = vec![];
            let bounds: Vec<bool> = last.args.iter().map(|a| matches!(a, GArg::Bind(n, Ty::Impl(_)) if inline_opaque || bind_is_bound(last, n))).collect();
            let mut k = 0;
            last.args.retain(|a| {
                k += 1;
                match a {
                    GArg::Bind(n, Ty::Impl(ibs)) if bounds[k - 1] => {
                        moved.push((n.clone(), ibs.clone()));
                        false
                    }
                    _ => true,
                }
            });
            // (the segment's text, what the summaries read, without them: the other arguments as written, `(u8,)` and
            // `3` too)
            let names: Vec<String> = moved.iter().map(|m| m.0.clone()).collect();
            last.text = text_without_bounds(&last.text, &names, inline_opaque);
            for (n, mut ibs) in moved {
                let qualified = qualify || shared.contains(&n);
                let assoc = Seg { name: n.clone(), args: Vec::new(), fn_args: None, text: n };
                // (`A::Item` of a type parameter, as a where clause would write it; else, or when another of its bounds
                // bounds an associated type of that name too (`T: A<Item: Copy> + B<Item: Clone>`), `<T as Tr>::Item`)
                let q = match subject {
                    Ty::Path(None, sp) if !sp.global && sp.segs.len() == 1 && sp.segs[0].args.is_empty() && !qualified => {
                        Ty::Path(None, Path { call_origin: None, global: false, segs: vec![sp.segs[0].clone(), assoc], pos: Default::default() })
                    }
                    _ => {
                        let mut qp = p.clone();
                        qp.segs.push(assoc);
                        Ty::Path(Some(Box::new(subject.clone())), qp)
                    }
                };
                if depth < 4 {
                    split(&q, &mut ibs, out, depth + 1, inline_opaque, qualify);
                }
                out.push((q, ibs));
            }
        }
    }
    let mut extra = vec![];
    for gp in g.params.iter_mut() {
        if let GParam::Ty(n, bs, _) = gp {
            let subject = Ty::Path(None, Path { call_origin: None, global: false, segs: vec![Seg { name: n.clone(), args: Vec::new(), fn_args: None, text: n.clone() }], pos: Default::default() });
            split(&subject, bs, &mut extra, 0, inline_opaque, qualify);
        }
    }
    for (t, bs) in g.preds.iter_mut() {
        split(t, bs, &mut extra, 0, false, qualify);
    }
    g.preds.extend(extra);
}

/// A segment's text without its arguments that bound the associated types names (`Tr<(u8,), Item: Copy>` as
/// `Tr<(u8,)>`): the others as written
fn text_without_bounds(t: &str, names: &[String], inline_opaque: bool) -> String {
    let Some(open) = t.find('<') else { return t.to_string() };
    let Some(inner) = t[open + 1..].trim_end().strip_suffix('>') else { return t.to_string() };
    let b = inner.as_bytes();
    let (mut args, mut depth, mut start) = (vec![], 0i32, 0);
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'<' | b'(' | b'[' | b'{' => depth += 1,
            b'>' if i > 0 && b[i - 1] == b'-' => {}
            b'>' | b')' | b']' | b'}' => depth -= 1,
            b',' if depth == 0 => {
                args.push(&inner[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    args.push(&inner[start..]);
    let is_bound = |a: &str| {
        let a = a.trim();
        let n = a.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(a.len());
        if !names.iter().any(|x| x == &a[..n]) {
            return false;
        }
        let rest = a[n..].trim_start();
        let rest = if rest.starts_with('<') { rest.find('>').map_or("", |e| rest[e + 1..].trim_start()) } else { rest };
        rest.starts_with(':') && !rest.starts_with("::")
            || inline_opaque && rest.strip_prefix('=').is_some_and(impl_value)
    };
    let kept: Vec<&str> = args.into_iter().filter(|a| !is_bound(a)).map(str::trim).filter(|a| !a.is_empty()).collect();
    let name = t[..open].trim_end();
    if kept.is_empty() { name.to_string() } else { format!("{name}<{}>", kept.join(", ")) }
}

fn impl_value(text: &str) -> bool {
    text.trim_start_matches(|c: char| c == '(' || c.is_whitespace()).strip_prefix("impl")
        .is_some_and(|tail| tail.chars().next().is_some_and(|c| !c.is_alphanumeric() && c != '_'))
}

/// Whether segment s writes its argument for associated type n as a bound (`Item: Copy`), not as a binding
/// (`Item = impl Copy`), which the parser gives alike: by its text, at the top of its arguments
pub fn bind_is_bound(s: &Seg, n: &str) -> bool {
    let t = s.text.as_str();
    let Some(open) = t.find('<') else { return false };
    let b = t.as_bytes();
    let id = |c: u8| c == b'_' || c.is_ascii_alphanumeric();
    let mut depth = 0i32;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            b'<' | b'(' | b'[' => depth += 1,
            b'>' if i > 0 && b[i - 1] == b'-' => {}
            b'>' | b')' | b']' => depth -= 1,
            _ if depth == 1 && t.get(i..).is_some_and(|r| r.starts_with(n)) && !id(b[i - 1]) && b.get(i + n.len()).is_none_or(|&c| !id(c)) => {
                let rest = t[i + n.len()..].trim_start();
                // (a generic associated type's arguments first, `Item<'a>: Tr`)
                let rest = if rest.starts_with('<') { rest.find('>').map_or("", |e| rest[e + 1..].trim_start()) } else { rest };
                if rest.starts_with(':') && !rest.starts_with("::") {
                    return true;
                }
                if rest.starts_with('=') {
                    return false;
                }
            }
            _ => {}
        }
        i += 1;
    }
    false
}

fn opaque_bound_pos(ty: &Ty) -> Option<Pos> {
    match ty {
        Ty::Impl(bounds) => bounds.iter().find_map(|bound| match bound {
            Bound::Trait(_, path) => Some(path.pos),
            _ => None,
        }),
        Ty::Path(q, path) => q.as_deref().and_then(opaque_bound_pos).or_else(|| path_opaque_bound_pos(path)),
        Ty::Ref(_, _, inner) | Ty::Ptr(_, inner) | Ty::Slice(inner) | Ty::Array(inner, _) => opaque_bound_pos(inner),
        Ty::Tuple(types) => types.iter().find_map(opaque_bound_pos),
        Ty::Fn(params, ret, _) => params.iter().find_map(opaque_bound_pos).or_else(|| opaque_bound_pos(ret)),
        Ty::Dyn(bounds) => bounds.iter().find_map(|bound| match bound {
            Bound::Trait(_, path) => path_opaque_bound_pos(path),
            _ => None,
        }),
        _ => None,
    }
}

fn path_opaque_bound_pos(path: &Path) -> Option<Pos> {
    path.segs.iter().find_map(|segment| {
        segment.args.iter().find_map(|arg| match arg {
            // `Item: Copy` is represented as a synthetic opaque but contains no `impl` keyword.
            GArg::Bind(name, Ty::Impl(bounds)) if bind_is_bound(segment, name) => bounds.iter().find_map(|bound| match bound {
                Bound::Trait(_, path) => path_opaque_bound_pos(path),
                _ => None,
            }),
            GArg::Ty(ty) | GArg::Bind(_, ty) => opaque_bound_pos(ty),
            _ => None,
        }).or_else(|| {
            let (params, ret) = segment.fn_args.as_ref()?;
            params.iter().find_map(opaque_bound_pos).or_else(|| ret.as_deref().and_then(opaque_bound_pos))
        })
    })
}

pub fn path_text(p: &Path) -> String {
    let mut s = String::new();
    if p.global {
        s.push_str("::");
    }
    for (k, seg) in p.segs.iter().enumerate() {
        if k > 0 {
            s.push_str("::");
        }
        s.push_str(&seg.name);
        if !seg.args.is_empty() {
            s.push('<');
            for (j, a) in seg.args.iter().enumerate() {
                if j > 0 {
                    s.push_str(", ");
                }
                match a {
                    GArg::Ty(t) => s.push_str(&ty_text(t)),
                    GArg::Lifetime(l) => s.push_str(l),
                    GArg::Bind(n, t) => s.push_str(&format!("{n} = {}", ty_text(t))),
                    GArg::Const(_) => s.push_str("{const}"),
                }
            }
            s.push('>');
        }
        if let Some((ps, r)) = &seg.fn_args {
            let v: Vec<String> = ps.iter().map(ty_text).collect();
            s.push_str(&format!("({})", v.join(", ")));
            if let Some(r) = r {
                s.push_str(&format!(" -> {}", ty_text(r)));
            }
        }
    }
    s
}

fn bounds_text(bs: &[Bound]) -> String {
    let v: Vec<String> = bs
        .iter()
        .map(|b| match b {
            Bound::Trait(q, p) => format!("{}{}", if *q { "?" } else { "" }, path_text(p)),
            Bound::Lifetime(l) => l.clone(),
        })
        .collect();
    v.join(" + ")
}

pub fn ty_text(t: &Ty) -> String {
    match t {
        Ty::Path(None, p) => path_text(p),
        // (`<T>::Item`, `<T as Tr<u8>>::Item`: the path's last segment is the associated type's, those before it the
        // trait's)
        Ty::Path(Some(q), p) => match p.segs.split_last() {
            Some((last, tr @ [_, ..])) => {
                let part = |segs: &[Seg]| path_text(&Path { segs: segs.to_vec(), ..p.clone() });
                format!("<{} as {}>::{}", ty_text(q), part(tr), part(std::slice::from_ref(last)).trim_start_matches("::"))
            }
            _ => format!("<{}>::{}", ty_text(q), path_text(p)),
        },
        Ty::Ref(l, m, i) => format!("&{}{}{}", l.as_ref().map(|l| format!("{l} ")).unwrap_or_default(), if *m { "mut " } else { "" }, ty_text(i)),
        Ty::Ptr(m, i) => format!("*{} {}", if *m { "mut" } else { "const" }, ty_text(i)),
        Ty::Slice(i) => format!("[{}]", ty_text(i)),
        Ty::Array(i, _) => format!("[{}; N]", ty_text(i)),
        Ty::Tuple(v) => {
            // (`(T,)`: without its comma it is T in parentheses, which the text is read as again)
            if let [one] = v.as_slice() {
                return format!("({},)", ty_text(one));
            }
            let v: Vec<String> = v.iter().map(ty_text).collect();
            format!("({})", v.join(", "))
        }
        Ty::Fn(ps, r, qualifiers) => {
            let v: Vec<String> = ps.iter().map(ty_text).collect();
            let prefix = qualifiers.prefix();
            format!("{prefix}fn({}) -> {}", v.join(", "), ty_text(r))
        }
        Ty::Impl(bs) => format!("impl {}", bounds_text(bs)),
        Ty::Dyn(bs) => format!("dyn {}", bounds_text(bs)),
        Ty::Never => "!".to_string(),
        Ty::Infer => "_".to_string(),
        Ty::Macro(g) => format!("macro!{g}"),
    }
}

#[cfg(test)]
#[test]
fn a_types_text_names_the_trait_of_a_qualified_path() {
    for text in ["<T as Tr<u8>>::Item", "<T as a::Tr>::Item", "&[<Vec<T> as IntoIterator>::Item]", "Option<T::Item>"] {
        let file = parse_file(&format!("fn f(x: {text}) {{}}")).unwrap();
        let ItemKind::Fn(sig, _) = &file.items[0].kind else { unreachable!() };
        assert_eq!(ty_text(&sig.params[0].1), text);
    }
}

/// The number of syntax tree nodes (per kind). Checked against the counts made with syn
#[derive(Default, Debug, Clone, PartialEq)]
pub struct Counts {
    pub fns: u32,
    pub structs: u32,
    pub enums: u32,
    pub impls: u32,
    pub traits: u32,
    pub calls: u32,
    pub method_calls: u32,
    pub closures: u32,
    pub matches: u32,
    pub ifs: u32,
    pub loops: u32,
    pub lets: u32,
    pub macros: u32,
    pub struct_lits: u32,
    pub binaries: u32,
    pub paths: u32,
    pub lits: u32,
    pub fields: u32,
    pub indexes: u32,
    pub refs: u32,
    pub casts: u32,
    pub returns: u32,
}

impl Counts {
    pub fn file(&mut self, f: &File) {
        for it in &f.items {
            self.item(it);
        }
    }
    fn item(&mut self, it: &Item) {
        match &it.kind {
            ItemKind::Fn(_, b) => {
                self.fns += 1;
                if let Some(b) = b {
                    self.block(b);
                }
            }
            ItemKind::Struct(..) => self.structs += 1,
            ItemKind::Enum(_, g, vs) => {
                self.enums += 1;
                self.const_defaults(g);
                for v in vs {
                    if let Some(e) = &v.2 {
                        self.expr(e);
                    }
                }
            }
            ItemKind::Impl(_, _, _, items) => {
                self.impls += 1;
                for i in items {
                    self.item(i);
                }
            }
            ItemKind::Trait(_, g, _, items) => {
                self.traits += 1;
                self.const_defaults(g);
                for i in items {
                    self.item(i);
                }
            }
            ItemKind::Type(_, g, ..) => self.const_defaults(g),
            ItemKind::Const(_, _, Some(e)) | ItemKind::Static(_, _, _, e) => self.expr(e),
            ItemKind::Mod(_, Some(items)) | ItemKind::Extern(items, _) => {
                for i in items {
                    self.item(i);
                }
            }
            ItemKind::Macro(..) | ItemKind::MacroRules(..) => self.macros += 1,
            _ => {}
        }
    }
    /// The default of each const parameter (`const N: usize = 2`), an expression (as syn's visitor reads it: a
    /// struct's are not visited there)
    fn const_defaults(&mut self, g: &Generics) {
        for p in &g.params {
            if let GParam::Const(_, _, Some(d)) = p {
                self.expr(d);
            }
        }
    }
    fn block(&mut self, b: &Block) {
        self.stmts(&b.stmts);
    }
    fn stmts(&mut self, ss: &[Stmt]) {
        for s in ss {
            match s {
                Stmt::Let(_, _, init, els, ..) => {
                    self.lets += 1;
                    if let Some(e) = init {
                        self.expr(e);
                    }
                    if let Some(b) = els {
                        self.block(b);
                    }
                }
                Stmt::Expr(e, _) => self.expr(e),
                Stmt::Item(it) => self.item(it),
            }
        }
    }
    fn exprs(&mut self, v: &[Expr]) {
        for e in v {
            self.expr(e);
        }
    }
    fn destructuring_assignment(&mut self, b: &Block) {
        let [Stmt::Let(p, _, Some(r), _, _), assigns @ ..] = b.stmts.as_slice() else { return self.block(b) };
        let places: Vec<(&str, &Expr)> = assigns.iter().filter_map(|s| match s {
            Stmt::Expr(Expr::Assign(place, v, _), _) => match &**v {
                Expr::Path(None, path) if path.segs.len() == 1 => Some((path.segs[0].name.as_str(), &**place)),
                _ => None,
            },
            _ => None,
        }).collect();
        if places.len() != assigns.len() {
            return self.block(b);
        }
        self.assigned_pattern(p, &places);
        self.expr(r);
    }
    /// The left side of a destructuring assignment, as the expression it was written as
    fn assigned_pattern(&mut self, p: &Pat, places: &[(&str, &Expr)]) {
        match p {
            Pat::Tuple(ps) | Pat::Slice(ps) => ps.iter().for_each(|p| self.assigned_pattern(p, places)),
            Pat::TupleStruct(_, ps) => {
                self.calls += 1;
                self.paths += 1;
                ps.iter().for_each(|p| self.assigned_pattern(p, places));
            }
            Pat::Struct(_, fs, _) => {
                self.struct_lits += 1;
                fs.iter().for_each(|(_, p)| self.assigned_pattern(p, places));
            }
            Pat::Ident(_, _, t, None) => {
                if let Some((_, place)) = places.iter().find(|(name, _)| name == t) {
                    self.expr(place);
                }
            }
            _ => {}
        }
    }
    pub fn expr(&mut self, e: &Expr) {
        match e {
            Expr::Lit(_, _) => self.lits += 1,
            // This AST represents an inferred const as a single-segment path.
            Expr::Path(..) if crate::ast_types::infer_array_len(e) => {}
            Expr::Path(..) => self.paths += 1,
            Expr::Unary(_, x, _) | Expr::Try(x) | Expr::Paren(x) => self.expr(x),
            Expr::Ref(_, x) | Expr::RawRef(_, x) => {
                self.refs += 1;
                self.expr(x);
            }
            Expr::Binary(_, l, r, _) => {
                self.binaries += 1;
                self.expr(l);
                self.expr(r);
            }
            Expr::Assign(l, r, _) => {
                self.expr(l);
                self.expr(r);
            }
            // (syn 2 makes `a += b` a Binary too)
            Expr::AssignOp(_, l, r, _) => {
                self.binaries += 1;
                self.expr(l);
                self.expr(r);
            }
            // (an `async fn` / block's own `__exr_async(|| body)` (async_expr): the body as written)
            Expr::Call(f, a) if matches!(&**f, Expr::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "__exr_async") && matches!(a.as_slice(), [Expr::Closure(..)]) => {
                if let [Expr::Closure(_, _, _, b, _)] = a.as_slice() {
                    match &**b {
                        Expr::Block(None, false, blk) => self.stmts(async_fn_inner(blk)),
                        b => self.expr(b),
                    }
                }
            }
            Expr::Call(f, a) => {
                self.calls += 1;
                self.expr(f);
                self.exprs(a);
            }
            Expr::MethodCall(r, _, _, a, _) => {
                self.method_calls += 1;
                self.expr(r);
                self.exprs(a);
            }
            Expr::Field(x, _, _) => {
                self.fields += 1;
                self.expr(x);
            }
            Expr::Index(x, i, _) => {
                self.indexes += 1;
                self.expr(x);
                self.expr(i);
            }
            Expr::Range(a, b, _) => {
                if let Some(a) = a {
                    self.expr(a);
                }
                if let Some(b) = b {
                    self.expr(b);
                }
            }
            Expr::Cast(x, _) => {
                self.casts += 1;
                self.expr(x);
            }
            // (a destructuring assignment's desugar `{ let (t0, ..) = r; a = t0; .. }`: the assignment as written,
            // `(a, ..) = r`, which syn reads as an assignment of the left side's expression)
            Expr::Block(_, _, b) if b.spos.assignment_index() == Some(0) => self.destructuring_assignment(b),
            Expr::Block(_, _, b) | Expr::Const(b) => self.block(b),
            Expr::If(c, t, e) => {
                self.ifs += 1;
                self.expr(c);
                self.block(t);
                if let Some(e) = e {
                    self.expr(e);
                }
            }
            Expr::Let(_, x) => self.expr(x),
            Expr::Match(x, arms) => {
                self.matches += 1;
                self.expr(x);
                for a in arms {
                    if let Some(g) = &a.guard {
                        self.expr(g);
                    }
                    self.expr(&a.body);
                }
            }
            Expr::While(_, c, b) => {
                self.loops += 1;
                self.expr(c);
                self.block(b);
            }
            // (a `while` whose condition chains a `let`, as while_expr wrote it: the `while` syn reads, not its `if`)
            Expr::Loop(_, b) if b.spos.is_while_chain() && let [Stmt::Expr(Expr::If(c, t, _), _)] = b.stmts.as_slice() => {
                self.loops += 1;
                self.expr(c);
                self.block(t);
            }
            Expr::Loop(_, b) => {
                self.loops += 1;
                self.block(b);
            }
            Expr::For(_, _, x, b) => {
                self.loops += 1;
                self.expr(x);
                self.block(b);
            }
            Expr::Break(_, v, _) | Expr::Return(v, _) => {
                if matches!(e, Expr::Return(..)) {
                    self.returns += 1;
                }
                if let Some(v) = v {
                    self.expr(v);
                }
            }
            Expr::Continue(..) => {}
            Expr::Closure(_, _, _, b, _) => {
                self.closures += 1;
                self.expr(b);
            }
            Expr::Tuple(v) | Expr::Array(v) => self.exprs(v),
            Expr::Repeat(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            Expr::Struct(_, fs, base) => {
                self.struct_lits += 1;
                for f in fs {
                    self.expr(&f.1);
                }
                if let Some(b) = base {
                    self.expr(b);
                }
            }
            Expr::Macro(..) => self.macros += 1,
            Expr::StructRest(_) => {}
        }
    }
}

/// A reserved keyword (not the 2018 ones, which an edition 2015 file may use as names). `with_paths` also counts
/// those a path may start with (`self` / `Self` / `crate` / `super`) and `true` / `false` / `mut` / `ref`. By length
/// first: a few comparisons per name, as the parser asks for every declared name
pub fn reserved_kw(s: &str, with_paths: bool) -> bool {
    let b = s.as_bytes();
    if b.len() < 2 || b.len() > 8 || !(b[0].is_ascii_lowercase() || b[0] == b'S') {
        return false;
    }
    let core = match b.len() {
        2 => matches!(s, "as" | "fn" | "if" | "in"),
        3 => matches!(s, "for" | "let" | "mod" | "pub" | "use"),
        4 => matches!(s, "else" | "enum" | "impl" | "loop" | "move" | "type"),
        5 => matches!(s, "break" | "const" | "match" | "trait" | "where" | "while"),
        6 => matches!(s, "extern" | "return" | "static" | "struct" | "unsafe"),
        8 => s == "continue",
        _ => false,
    };
    core || (with_paths && matches!(s, "self" | "Self" | "crate" | "super" | "true" | "false" | "mut" | "ref"))
}

/// A lifetime's name (after the `'`) that is a keyword of every edition (`'ref`, `'self`; not `'static`)
#[inline]
pub(crate) fn keyword_lifetime(n: &str) -> bool {
    (reserved_kw(n, true) && n != "static") || unused_kw(n)
}

/// A keyword reserved for the future in every edition (`let final = ();` is an error; `r#final` is a name)
pub fn unused_kw(s: &str) -> bool {
    match s.len() {
        2 => s == "do",
        3 => s == "box",
        4 => s == "priv",
        5 => matches!(s, "final" | "macro" | "yield"),
        6 => matches!(s, "become" | "typeof"),
        7 => matches!(s, "unsized" | "virtual"),
        8 => matches!(s, "abstract" | "override"),
        _ => false,
    }
}

/// The first name a pattern binds twice. A name binds when it starts in lowercase (an uppercase one may be a unit
/// variant or a constant); of an or-pattern, the first alternative's names
pub(crate) fn double_binding<'a>(p: &'a Pat, seen: &mut crate::fxhash::FxSet<&'a str>) -> Option<&'a str> {
    match p {
        Pat::Ident(_, _, n, sub) => {
            // (a name the module renaming made (`serde_core__de__ignored_any__IgnoredAny`): its last part says what it is)
            let base = crate::lexer::unhoisted(n).rsplit("__").next().filter(|b| !b.is_empty()).unwrap_or(n);
            if base.starts_with(|c: char| c.is_lowercase() || c == '_') && n != "_" && !seen.insert(n.as_str()) {
                return Some(n);
            }
            sub.as_deref().and_then(|s| double_binding(s, seen))
        }
        Pat::Tuple(ps) | Pat::Slice(ps) | Pat::TupleStruct(_, ps) => ps.iter().find_map(|q| double_binding(q, seen)),
        Pat::Struct(_, fs, _) => fs.iter().find_map(|(_, q)| double_binding(q, seen)),
        Pat::Ref(_, q) => double_binding(q, seen),
        // (each alternative on its own: `(x, y) | (y, x)` is fine, `(x, y) | (y, y)` is not; the first one's names
        // stay bound for the rest of the pattern)
        Pat::Or(ps, _) => {
            let before = seen.clone();
            for q in ps.iter().skip(1) {
                let mut s2 = before.clone();
                if let Some(n) = double_binding(q, &mut s2) {
                    return Some(n);
                }
            }
            ps.first().and_then(|q| double_binding(q, seen))
        }
        _ => None,
    }
}

/// An object type without a lifetime bound in t that no reference or other type's argument around it gives a default
/// (`dyn Inner`, `*const dyn Inner`, not `&dyn Inner` or `Box<dyn Inner>`): the position of its first trait (E0228)
fn bare_object(t: &Ty, depth: u32) -> Option<Pos> {
    if depth > 16 {
        return None;
    }
    match t {
        Ty::Dyn(bs) if !bs.iter().any(|b| matches!(b, Bound::Lifetime(_))) => bs.iter().find_map(|b| if let Bound::Trait(_, p) = b { Some(p.pos) } else { None }),
        Ty::Ptr(_, i) | Ty::Slice(i) | Ty::Array(i, _) => bare_object(i, depth + 1),
        Ty::Tuple(ts) => ts.iter().find_map(|t| bare_object(t, depth + 1)),
        _ => None,
    }
}

/// An anonymous lifetime in a generic associated type binding's own argument: Some(true) for `'_`, Some(false) for a
/// `&` without one (not in a fn pointer type or `Fn(..)` sugar, which bind their own)
fn gat_arg_anon(a: &GArg, depth: u32) -> Option<bool> {
    fn ty(t: &Ty, depth: u32) -> Option<bool> {
        if depth > 16 {
            return None;
        }
        let path = |p: &Path| p.segs.iter().flat_map(|s| s.args.iter()).find_map(|a| gat_arg_anon(a, depth + 1));
        match t {
            Ty::Ref(None, ..) => Some(false),
            Ty::Ref(Some(l), ..) if l == "'_" => Some(true),
            Ty::Ref(_, _, i) | Ty::Ptr(_, i) | Ty::Slice(i) | Ty::Array(i, _) => ty(i, depth + 1),
            Ty::Tuple(ts) => ts.iter().find_map(|t| ty(t, depth + 1)),
            Ty::Path(q, p) => q.as_deref().and_then(|q| ty(q, depth + 1)).or_else(|| path(p)),
            Ty::Dyn(bs) | Ty::Impl(bs) => bs.iter().find_map(|b| match b {
                Bound::Lifetime(l) if l == "'_" => Some(true),
                Bound::Trait(_, p) => path(p),
                _ => None,
            }),
            _ => None,
        }
    }
    match a {
        GArg::Lifetime(l) if l == "'_" => Some(true),
        GArg::Ty(t) | GArg::Bind(_, t) => ty(t, depth),
        _ => None,
    }
}

/// Whether a type written in an item's signature has a `_` placeholder (E0121)
fn ty_has_infer(t: &Ty) -> bool {
    let arg = |a: &GArg| match a {
        GArg::Ty(t) | GArg::Bind(_, t) => ty_has_infer(t),
        _ => false,
    };
    match t {
        Ty::Infer => true,
        // (`Fn(_)` as a path in 2015: its parenthesized arguments too)
        Ty::Path(q, p) => {
            q.as_deref().is_some_and(ty_has_infer)
                || p.segs.iter().any(|s| s.args.iter().any(arg) || s.fn_args.as_ref().is_some_and(|(ps, r)| ps.iter().any(ty_has_infer) || r.as_deref().is_some_and(ty_has_infer)))
        }
        Ty::Ref(_, _, i) | Ty::Ptr(_, i) | Ty::Slice(i) => ty_has_infer(i),
        // (`[i32; _]`: its length too)
        Ty::Array(i, n) => ty_has_infer(i) || matches!(&**n, Expr::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "_"),
        Ty::Tuple(ts) => ts.iter().any(ty_has_infer),
        Ty::Fn(ps, r, _) => ps.iter().any(ty_has_infer) || ty_has_infer(r),
        // (`&dyn Fn(_)`: the arguments of a bound's trait)
        Ty::Dyn(bs) | Ty::Impl(bs) => bs.iter().any(|b| match b {
            Bound::Trait(_, p) => p.segs.iter().any(|s| {
                s.args.iter().any(arg) || s.fn_args.as_ref().is_some_and(|(ps, r)| ps.iter().any(ty_has_infer) || r.as_deref().is_some_and(ty_has_infer))
            }),
            _ => false,
        }),
        _ => false,
    }
}

const PLACEHOLDER_FN: &str = "the placeholder `_` is not allowed within types on item signatures for functions (E0121)";

/// A field's name: a macro body's name renamed for hygiene (`core__mh`, the body has a `let core`) names the field
/// `core`, as rustc's hygiene does not apply to fields (chacha20 0.10: `Outer { core }` in `impl_chacha_rng!`)
fn field_name(n: String) -> String {
    let mut s = n.as_str();
    while let Some(t) = s.strip_suffix("__mh") {
        s = t;
    }
    if s.len() == n.len() { n } else { s.to_string() }
}

/// `__AsyncFut<t>`: the future an `async fn` / block / closure gives (prelude), of output t
pub(crate) fn async_fut_ty(t: Ty, pos: Pos) -> Ty {
    Ty::Path(None, Path { call_origin: None, global: false, segs: vec![Seg { name: "__AsyncFut".into(), args: vec![GArg::Ty(t)], fn_args: None, text: String::new() }], pos })
}

/// `__exr_async(move? || { b })`: an async block's future, its body kept until the first poll
pub(crate) fn async_expr(mv: bool, b: Block, start: Pos) -> Expr {
    let f = Expr::Path(None, Path { call_origin: None, global: false, segs: vec![Seg { name: "__exr_async".into(), args: vec![], fn_args: None, text: String::new() }], pos: start });
    let c = Expr::Closure(mv, Vec::new(), None, Box::new(Expr::Block(None, false, b)), start);
    Expr::Call(Box::new(f), vec![c])
}

/// An `async fn`'s body as its result: `{ __exr_async(move || { pre; body }) }` (the parameters move into the future;
/// the closure at the body's `{`, a position no other closure has). `pre` keeps the parameters (`let _ = (&b, &a);`),
/// so they drop with the future in rustc's order even where the body does not use them; the body's own statements
/// follow, not a block of them (a mismatch of its tail is the tail's). See async_fn_inner
pub(crate) fn async_body(mut b: Block, at: Pos, pre: Vec<Stmt>) -> Block {
    if !pre.is_empty() {
        let mut stmts = pre;
        stmts.append(&mut b.stmts);
        b.stmts = stmts;
    }
    Block { stmts: vec![Stmt::Expr(async_expr(true, b, at), false)], spos: Spos::default() }
}

/// Whether a pattern binds by `ref mut` (its value must be in a `mut` place)
fn binds_ref_mut(p: &Pat) -> bool {
    match p {
        Pat::Ident(true, true, _, _) => true,
        Pat::Ident(_, _, _, Some(i)) | Pat::Ref(_, i) => binds_ref_mut(i),
        Pat::Tuple(ps) | Pat::TupleStruct(_, ps) | Pat::Or(ps, _) | Pat::Slice(ps) => ps.iter().any(binds_ref_mut),
        Pat::Struct(_, fs, _) => fs.iter().any(|(_, p)| binds_ref_mut(p)),
        _ => false,
    }
}

/// The statements as written of an `async fn`'s `__exr_async(|| ..)` closure body (async_body): without the leading
/// `let _ = (&b, &a, &self);` / `let (x, _) = __exr_p1;` that keep and bind its parameters
pub fn async_fn_inner(b: &Block) -> &[Stmt] {
    let hidden = |e: &Expr, name: &dyn Fn(&str) -> bool| matches!(e, Expr::Path(None, p) if p.segs.len() == 1 && p.pos.line == 0 && name(&p.segs[0].name));
    let pre = b
        .stmts
        .iter()
        .take_while(|s| match s {
            Stmt::Let(Pat::Wild, None, Some(Expr::Tuple(refs)), None, at) => {
                at.line == 0 && !refs.is_empty() && refs.iter().all(|r| matches!(r, Expr::Ref(false, e) if hidden(e, &|_| true)))
            }
            Stmt::Let(_, None, Some(e), None, at) => at.line == 0 && hidden(e, &|n| n.starts_with("__exr_p")),
            _ => false,
        })
        .count();
    &b.stmts[pre..]
}

/// The `Output = T` of a `Future` / `IntoFuture` bound among an `impl` type's bounds
fn future_output_bound(bs: &[Bound]) -> Option<Ty> {
    bs.iter().find_map(|b| match b {
        Bound::Trait(_, p) if p.segs.last().is_some_and(|s| s.name == "Future") => p.segs.last().unwrap().args.iter().find_map(|a| match a {
            GArg::Bind(n, t) if n == "Output" => Some(t.clone()),
            _ => None,
        }),
        _ => None,
    })
}

#[path = "parse_penc.rs"]
mod penc_impl;

/// A direct call on entry that forwards every argument unchanged. No branch,
/// local binding or argument evaluation can avoid this recursive call.
pub fn forwards_to_self(body: &Block, name: &str, params: &[String]) -> bool {
    let Some(Stmt::Expr(Expr::Call(f, args), _)) = body.stmts.first() else { return false };
    matches!(&**f, Expr::Path(None, p) if !p.global && matches!(p.segs.as_slice(), [seg] if seg.name == name && seg.args.is_empty()))
        && args.len() == params.len()
        && args.iter().zip(params).all(|(arg, param)| {
            matches!(arg, Expr::Path(None, path) if !path.global && matches!(path.segs.as_slice(), [seg] if seg.name == *param))
        })
}
