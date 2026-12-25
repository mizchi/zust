// A stand-in for proc_macro2 (the part zustc's sources use: macros.rs, pm.rs, lit.rs and a few more): lexes a string into a token tree.
// Positions (byte_range / line, column) are positions within the given string. Comments are skipped (doc comments too).
// Both the rustc version and the zustc version use this, so their outputs can be compared even where details differ from the real proc_macro2.
pub mod proc_macro2 {
    use std::fmt;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Delimiter {
        Parenthesis,
        Brace,
        Bracket,
        None,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Spacing {
        Alone,
        Joint,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct LineColumn {
        pub line: usize,
        pub column: usize,
    }

    #[derive(Clone, Copy, Debug)]
    pub struct Span {
        lo: usize,
        hi: usize,
        line: usize,
        column: usize,
    }

    impl Span {
        pub fn call_site() -> Span {
            Span { lo: 0, hi: 0, line: 1, column: 0 }
        }
        pub fn byte_range(&self) -> std::ops::Range<usize> {
            self.lo..self.hi
        }
        pub fn start(&self) -> LineColumn {
            LineColumn { line: self.line, column: self.column }
        }
        // (approximate: the stub keeps no end position; right for a span on one line)
        pub fn end(&self) -> LineColumn {
            LineColumn { line: self.line, column: self.column + (self.hi - self.lo) }
        }
    }

    #[derive(Clone, Debug)]
    pub struct Ident {
        name: String,
        span: Span,
    }

    impl Ident {
        pub fn new(name: &str, span: Span) -> Ident {
            Ident { name: name.to_string(), span }
        }
        pub fn span(&self) -> Span {
            self.span
        }
    }

    impl PartialEq for Ident {
        fn eq(&self, o: &Ident) -> bool {
            self.name == o.name
        }
    }

    impl PartialEq<str> for Ident {
        fn eq(&self, o: &str) -> bool {
            self.name == o
        }
    }

    // (`i == "doc"` on an `Ident`: proc_macro2 takes any `AsRef<str>`; macros.rs only compares with `&str`)
    impl<'a> PartialEq<&'a str> for Ident {
        fn eq(&self, o: &&'a str) -> bool {
            self.name == *o
        }
    }

    impl fmt::Display for Ident {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            write!(f, "{}", self.name)
        }
    }

    #[derive(Clone, Debug)]
    pub struct Punct {
        ch: char,
        spacing: Spacing,
        span: Span,
    }

    impl Punct {
        pub fn set_span(&mut self, span: Span) {
            self.span = span;
        }
        pub fn new(ch: char, spacing: Spacing) -> Punct {
            Punct { ch: ch, spacing: spacing, span: Span::call_site() }
        }
        pub fn as_char(&self) -> char {
            self.ch
        }
        pub fn spacing(&self) -> Spacing {
            self.spacing
        }
        pub fn span(&self) -> Span {
            self.span
        }
    }

    #[derive(Clone, Debug)]
    pub struct Literal {
        text: String,
        span: Span,
    }

    impl Literal {
        pub fn span(&self) -> Span {
            self.span
        }
        pub fn set_span(&mut self, span: Span) {
            self.span = span;
        }
        // (a literal's text with Rust's escapes; proc_macro2 may choose other escapes for the same value)
        pub fn string(s: &str) -> Literal {
            Literal { text: format!("{:?}", s), span: Span::call_site() }
        }
        pub fn byte_string(b: &[u8]) -> Literal {
            let mut t = String::from("b\"");
            for &c in b {
                t.push_str(&std::ascii::escape_default(c).to_string());
            }
            t.push('"');
            Literal { text: t, span: Span::call_site() }
        }
        pub fn c_string(c: &std::ffi::CStr) -> Literal {
            let mut t = String::from("c\"");
            for &b in c.to_bytes() {
                t.push_str(&std::ascii::escape_default(b).to_string());
            }
            t.push('"');
            Literal { text: t, span: Span::call_site() }
        }
    }

    impl std::str::FromStr for Literal {
        type Err = LexError;
        fn from_str(s: &str) -> Result<Literal, LexError> {
            let ts = TokenStream::from_str(s)?;
            let mut it = ts.toks.into_iter();
            match (it.next(), it.next()) {
                (Some(TokenTree::Literal(l)), None) => Ok(l),
                _ => Err(LexError { msg: format!("not a literal: {s}") }),
            }
        }
    }

    impl fmt::Display for Literal {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            write!(f, "{}", self.text)
        }
    }

    #[derive(Clone, Debug)]
    pub struct Group {
        delim: Delimiter,
        stream: TokenStream,
        span: Span,
    }

    impl Group {
        pub fn new(delim: Delimiter, stream: TokenStream) -> Group {
            Group { delim: delim, stream: stream, span: Span::call_site() }
        }
        pub fn delimiter(&self) -> Delimiter {
            self.delim
        }
        pub fn stream(&self) -> TokenStream {
            self.stream.clone()
        }
        pub fn span(&self) -> Span {
            self.span
        }
        pub fn set_span(&mut self, span: Span) {
            self.span = span;
        }
    }

    #[derive(Clone, Debug)]
    pub enum TokenTree {
        Group(Group),
        Ident(Ident),
        Punct(Punct),
        Literal(Literal),
    }

    impl TokenTree {
        pub fn span(&self) -> Span {
            match self {
                TokenTree::Group(g) => g.span,
                TokenTree::Ident(i) => i.span,
                TokenTree::Punct(p) => p.span,
                TokenTree::Literal(l) => l.span,
            }
        }
    }

    // (Printing as proc_macro2 does: tokens apart by one space, none after a joint punct, `{ .. }` with spaces inside)
    impl fmt::Display for Punct {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            write!(f, "{}", self.ch)
        }
    }

    impl fmt::Display for Group {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            let (open, close) = match self.delim {
                Delimiter::Parenthesis => ("(", ")"),
                Delimiter::Brace => ("{ ", "}"),
                Delimiter::Bracket => ("[", "]"),
                Delimiter::None => ("", ""),
            };
            let pad = if self.delim == Delimiter::Brace && !self.stream.toks.is_empty() { " " } else { "" };
            write!(f, "{}{}{}{}", open, self.stream, pad, close)
        }
    }

    impl fmt::Display for TokenTree {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            match self {
                TokenTree::Group(g) => write!(f, "{}", g),
                TokenTree::Ident(i) => write!(f, "{}", i),
                TokenTree::Punct(p) => write!(f, "{}", p),
                TokenTree::Literal(l) => write!(f, "{}", l),
            }
        }
    }

    impl fmt::Display for TokenStream {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            let mut joint = false;
            for (i, t) in self.toks.iter().enumerate() {
                if i != 0 && !joint {
                    write!(f, " ")?;
                }
                joint = matches!(t, TokenTree::Punct(p) if p.spacing == Spacing::Joint);
                write!(f, "{}", t)?;
            }
            Ok(())
        }
    }

    #[derive(Clone, Debug, Default)]
    pub struct TokenStream {
        toks: Vec<TokenTree>,
    }

    #[derive(Debug)]
    pub struct LexError {
        msg: String,
    }

    impl LexError {
        // (the stub keeps no position for an error)
        pub fn span(&self) -> Span {
            Span::call_site()
        }
    }

    // (`s.parse::<TokenStream>()`; the same as the inherent `TokenStream::from_str`, written out so that neither calls
    // the other)
    impl std::str::FromStr for TokenStream {
        type Err = LexError;
        fn from_str(s: &str) -> Result<TokenStream, LexError> {
            let mut lx = Lexer { b: s.as_bytes(), s: s, i: 0, line: 1, line_start: 0, cc: (0, 0, 0) };
            lx.stream(None)
        }
    }

    impl fmt::Display for LexError {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            write!(f, "{}", self.msg)
        }
    }

    impl FromIterator<TokenTree> for TokenStream {
        fn from_iter<I: IntoIterator<Item = TokenTree>>(iter: I) -> Self {
            Self { toks: iter.into_iter().collect() }
        }
    }

    impl IntoIterator for TokenStream {
        type Item = TokenTree;
        type IntoIter = std::vec::IntoIter<TokenTree>;
        fn into_iter(self) -> std::vec::IntoIter<TokenTree> {
            self.toks.into_iter()
        }
    }

    /// Punctuation characters (`+-*/%^!&|=<>@.,;:#$?~'\`)
    fn is_punct(c: u8) -> bool {
        matches!(c, b'+' | b'-' | b'*' | b'/' | b'%' | b'^' | b'!' | b'&' | b'|' | b'=' | b'<' | b'>' | b'@' | b'.' | b',' | b';' | b':' | b'#' | b'$' | b'?' | b'~' | b'\'' | b'\\')
    }

    struct Lexer<'a> {
        b: &'a [u8],
        s: &'a str,
        i: usize,
        line: usize,
        line_start: usize,
        /// (line start, counted position, number of chars up to there) for counting columns incrementally
        cc: (usize, usize, usize),
    }

    impl<'a> Lexer<'a> {
        fn span(&self, lo: usize, line: usize, col: usize) -> Span {
            Span { lo: lo, hi: self.i, line: line, column: col }
        }
        fn col(&mut self, at: usize) -> usize {
            // (UTF-8 continuation bytes are not counted: same as chars().count(); counts on from where it counted before)
            if self.cc.0 != self.line_start || at < self.cc.1 {
                self.cc = (self.line_start, self.line_start, 0);
            }
            let mut n = self.cc.2;
            let mut k = self.cc.1;
            while k < at {
                if (self.b[k] & 0xC0) != 0x80 {
                    n += 1;
                }
                k += 1;
            }
            self.cc = (self.line_start, at, n);
            n
        }
        fn bump(&mut self) {
            if self.b[self.i] == b'\n' {
                self.line += 1;
                self.line_start = self.i + 1;
            }
            self.i += 1;
        }
        fn skip_trivia(&mut self) -> Result<(), LexError> {
            while self.i < self.b.len() {
                let c = self.b[self.i];
                if c.is_ascii_whitespace() {
                    self.bump();
                } else if c == b'/' && self.s[self.i..].starts_with("//") {
                    while self.i < self.b.len() && self.b[self.i] != b'\n' {
                        self.bump();
                    }
                } else if c == b'/' && self.s[self.i..].starts_with("/*") {
                    let mut depth = 0;
                    loop {
                        if self.i >= self.b.len() {
                            return Err(LexError { msg: "unterminated block comment".to_string() });
                        }
                        if self.s[self.i..].starts_with("/*") {
                            depth += 1;
                            self.bump();
                            self.bump();
                        } else if self.s[self.i..].starts_with("*/") {
                            depth -= 1;
                            self.bump();
                            self.bump();
                            if depth == 0 {
                                break;
                            }
                        } else {
                            self.bump();
                        }
                    }
                } else {
                    break;
                }
            }
            Ok(())
        }
        fn is_ident_start(c: char) -> bool {
            c == '_' || c.is_alphabetic()
        }
        fn is_ident_cont(c: char) -> bool {
            c == '_' || c.is_alphanumeric()
        }
        fn cur(&self) -> char {
            self.s[self.i..].chars().next().unwrap()
        }
        fn ident_end(&self, from: usize) -> usize {
            // (ASCII is looked at as bytes)
            let mut j = from;
            while j < self.b.len() {
                let c = self.b[j];
                if c.is_ascii_alphanumeric() || c == b'_' {
                    j += 1;
                } else if c < 0x80 {
                    return j;
                } else {
                    break;
                }
            }
            let from = j;
            for c in self.s[from..].chars() {
                if !Lexer::is_ident_cont(c) {
                    break;
                }
                j += c.len_utf8();
            }
            j
        }
        fn advance_to(&mut self, j: usize) {
            while self.i < j {
                self.bump();
            }
        }
        // A string (".."). i is at the opening `"`
        fn quoted(&mut self, q: u8) -> Result<(), LexError> {
            self.bump();
            loop {
                if self.i >= self.b.len() {
                    return Err(LexError { msg: "unterminated literal".to_string() });
                }
                let c = self.b[self.i];
                if c == b'\\' {
                    self.bump();
                    if self.i < self.b.len() {
                        self.bump();
                    }
                } else if c == q {
                    self.bump();
                    return Ok(());
                } else {
                    self.bump();
                }
            }
        }
        // A raw string r#".."#. i is after the `r`
        fn raw(&mut self) -> Result<(), LexError> {
            let mut h = 0;
            while self.i < self.b.len() && self.b[self.i] == b'#' {
                h += 1;
                self.bump();
            }
            if self.i >= self.b.len() || self.b[self.i] != b'"' {
                return Err(LexError { msg: "bad raw string".to_string() });
            }
            self.bump();
            let close = format!("\"{}", "#".repeat(h));
            loop {
                if self.i >= self.b.len() {
                    return Err(LexError { msg: "unterminated raw string".to_string() });
                }
                if self.s[self.i..].starts_with(&close) {
                    let j = self.i + close.len();
                    self.advance_to(j);
                    return Ok(());
                }
                self.bump();
            }
        }
        fn suffix(&mut self) {
            if self.i < self.b.len() && Lexer::is_ident_start(self.cur()) {
                let j = self.ident_end(self.i);
                self.advance_to(j);
            }
        }
        fn stream(&mut self, close: Option<u8>) -> Result<TokenStream, LexError> {
            let mut toks = Vec::new();
            loop {
                self.skip_trivia()?;
                if self.i >= self.b.len() {
                    if close.is_some() {
                        return Err(LexError { msg: "unclosed delimiter".to_string() });
                    }
                    return Ok(TokenStream { toks: toks });
                }
                let lo = self.i;
                let (line, col) = (self.line, self.col(lo));
                let c = self.b[self.i];
                if Some(c) == close {
                    return Ok(TokenStream { toks: toks });
                }
                match c {
                    b'(' | b'[' | b'{' => {
                        let (d, cl) = match c {
                            b'(' => (Delimiter::Parenthesis, b')'),
                            b'[' => (Delimiter::Bracket, b']'),
                            _ => (Delimiter::Brace, b'}'),
                        };
                        self.bump();
                        let inner = self.stream(Some(cl))?;
                        self.bump();
                        toks.push(TokenTree::Group(Group { delim: d, stream: inner, span: self.span(lo, line, col) }));
                    }
                    b')' | b']' | b'}' => {
                        return Err(LexError { msg: "unexpected closing delimiter".to_string() });
                    }
                    b'"' => {
                        self.quoted(b'"')?;
                        self.suffix();
                        toks.push(self.lit(lo, line, col));
                    }
                    b'\'' => {
                        // A char 'x' / '\n', or a lifetime 'a
                        let rest = &self.s[self.i + 1..];
                        let mut it = rest.chars();
                        let c1 = it.next();
                        let c2 = it.next();
                        if c1 == Some('\\') || (c1.is_some() && c2 == Some('\'')) {
                            self.quoted(b'\'')?;
                            self.suffix();
                            toks.push(self.lit(lo, line, col));
                        } else {
                            self.bump();
                            toks.push(TokenTree::Punct(Punct { ch: '\'', spacing: Spacing::Joint, span: self.span(lo, line, col) }));
                        }
                    }
                    b'0'..=b'9' => {
                        while self.i < self.b.len() {
                            let d = self.b[self.i];
                            if d.is_ascii_alphanumeric() || d == b'_' {
                                // (an exponent `1e-5`)
                                let e = (d == b'e' || d == b'E') && !self.s[lo..self.i].starts_with("0x");
                                self.bump();
                                if e && self.i < self.b.len() && (self.b[self.i] == b'-' || self.b[self.i] == b'+') {
                                    self.bump();
                                }
                            } else if d == b'.'
                                && self.b.get(self.i + 1).is_some_and(|n| n.is_ascii_digit())
                                && !self.s[lo..self.i].contains('.')
                            {
                                self.bump();
                            } else if d == b'.'
                                && !self.s[lo..self.i].contains('.')
                                && !self.b.get(self.i + 1).is_some_and(|n| *n == b'.' || n.is_ascii_alphabetic() || *n == b'_')
                            {
                                // (`1.` is a float too)
                                self.bump();
                                break;
                            } else {
                                break;
                            }
                        }
                        toks.push(self.lit(lo, line, col));
                    }
                    _ if (c == b'r' || c == b'b')
                        && (self.s[self.i..].starts_with("r\"")
                            || self.s[self.i..].starts_with("r#\"")
                            || self.s[self.i..].starts_with("r##")
                            || self.s[self.i..].starts_with("br\"")
                            || self.s[self.i..].starts_with("br#")
                            || self.s[self.i..].starts_with("b\"")
                            || self.s[self.i..].starts_with("b'")) =>
                    {
                        if c == b'b' {
                            self.bump();
                        }
                        if self.b[self.i] == b'r' {
                            self.bump();
                            self.raw()?;
                        } else {
                            let q = self.b[self.i];
                            self.quoted(q)?;
                        }
                        self.suffix();
                        toks.push(self.lit(lo, line, col));
                    }
                    _ if c.is_ascii_alphabetic() || c == b'_' || (c >= 0x80 && Lexer::is_ident_start(self.cur())) => {
                        // (a raw identifier r#match)
                        let start = if self.s[self.i..].starts_with("r#") { self.i + 2 } else { self.i };
                        let j = self.ident_end(start);
                        self.advance_to(j);
                        let name = self.s[lo..j].to_string();
                        toks.push(TokenTree::Ident(Ident { name: name, span: self.span(lo, line, col) }));
                    }
                    _ => {
                        let ch = if c < 0x80 { c as char } else { self.cur() };
                        if !(c < 0x80 && is_punct(c)) {
                            return Err(LexError { msg: format!("unexpected character {ch:?}") });
                        }
                        self.bump();
                        let joint = self.i < self.b.len() && is_punct(self.b[self.i]) && self.b[self.i] != b'\'';
                        let sp = if joint { Spacing::Joint } else { Spacing::Alone };
                        toks.push(TokenTree::Punct(Punct { ch: ch, spacing: sp, span: self.span(lo, line, col) }));
                    }
                }
            }
        }
        fn lit(&self, lo: usize, line: usize, col: usize) -> TokenTree {
            TokenTree::Literal(Literal { text: self.s[lo..self.i].to_string(), span: self.span(lo, line, col) })
        }
    }

    impl TokenStream {
        pub fn extend<I: IntoIterator<Item = TokenTree>>(&mut self, tokens: I) {
            self.toks.extend(tokens);
        }
        pub fn new() -> TokenStream {
            TokenStream { toks: Vec::new() }
        }
        pub fn from_str(s: &str) -> Result<TokenStream, LexError> {
            let mut lx = Lexer { b: s.as_bytes(), s: s, i: 0, line: 1, line_start: 0, cc: (0, 0, 0) };
            lx.stream(None)
        }
        pub fn is_empty(&self) -> bool {
            self.toks.is_empty()
        }
    }
}
