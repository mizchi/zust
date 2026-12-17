//! For viewing literal tokens (kept as strings in our own syntax tree) in the same shape as syn::Lit.

#[derive(Clone, Debug)]
pub struct LitInt {
    digits: String,
    suffix: String,
}
impl LitInt {
    pub fn suffix(&self) -> &str {
        &self.suffix
    }
    pub fn base10_digits(&self) -> &str {
        &self.digits
    }
    pub fn value(&self) -> Option<u128> {
        self.digits.parse().ok()
    }
}

#[derive(Clone, Debug)]
pub struct LitFloat {
    digits: String,
    suffix: String,
}
impl LitFloat {
    pub fn suffix(&self) -> &str {
        &self.suffix
    }
    pub fn base10_digits(&self) -> &str {
        &self.digits
    }
    pub fn value(&self) -> f64 {
        self.digits.parse().unwrap_or(0.0)
    }
}

#[derive(Clone, Debug)]
pub enum Lit {
    Int(LitInt),
    Float(LitFloat),
    Bool(bool),
    Byte(u8),
    Char(char),
    /// A string (its contents)
    Str(String),
    ByteStr(Vec<u8>),
    CStr(Vec<u8>),
}

/// Classifies the text of a literal token
pub fn lit(t: &str) -> Option<Lit> {
    if t == "true" {
        return Some(Lit::Bool(true));
    }
    if t == "false" {
        return Some(Lit::Bool(false));
    }
    if let Some(r) = t.strip_prefix("b'") {
        let inner = r.strip_suffix('\'')?;
        return char_lit(inner).map(|c| Lit::Byte(c as u32 as u8));
    }
    if let Some(r) = t.strip_prefix('\'') {
        let inner = r.strip_suffix('\'')?;
        return char_lit(inner).map(Lit::Char);
    }
    if t.starts_with("c\"") || t.starts_with("cr") {
        let (_, b) = str_lit(&t[1..])?;
        return Some(Lit::CStr(b));
    }
    if t.starts_with('"') || t.starts_with("r\"") || t.starts_with("r#") || t.starts_with("b\"") || t.starts_with("br") {
        let (byte, b) = str_lit(t)?;
        return Some(if byte { Lit::ByteStr(b) } else { Lit::Str(String::from_utf8(b).ok()?) });
    }
    if !t.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    // (most literals have no `_`: no copy then)
    let s: std::borrow::Cow<str> = if t.contains('_') { t.chars().filter(|&c| c != '_').collect::<String>().into() } else { t.into() };
    let (radix, body) = if let Some(h) = s.strip_prefix("0x") {
        (16, h)
    } else if let Some(b) = s.strip_prefix("0b") {
        (2, b)
    } else if let Some(o) = s.strip_prefix("0o") {
        (8, o)
    } else {
        (10, &*s)
    };
    let digits: &str = &body[..body.bytes().take_while(|&c| (c as char).is_digit(radix)).count()];
    let rest = &body[digits.len()..];
    // Floating point (`1.5` / `1e3` / `2.` / `1f64`)
    if radix == 10 && (rest.starts_with('.') || rest.starts_with('e') || rest.starts_with('E') || rest == "f32" || rest == "f64") {
        let mut n = digits.len();
        let b = body.as_bytes();
        if n < b.len() && b[n] == b'.' {
            n += 1;
            while n < b.len() && b[n].is_ascii_digit() {
                n += 1;
            }
        }
        if n < b.len() && (b[n] == b'e' || b[n] == b'E') {
            n += 1;
            if n < b.len() && (b[n] == b'+' || b[n] == b'-') {
                n += 1;
            }
            while n < b.len() && b[n].is_ascii_digit() {
                n += 1;
            }
        }
        let suffix = body[n..].to_string();
        if (rest == "f32" || rest == "f64") && suffix == rest {
            // (`1f64` is an integer literal + suffix f64 in syn)
            return Some(Lit::Int(LitInt { digits: digits.to_string(), suffix }));
        }
        return Some(Lit::Float(LitFloat { digits: body[..n].to_string(), suffix }));
    }
    let mut v: u128 = 0;
    for c in digits.chars() {
        v = v.checked_mul(radix as u128)?.checked_add(c.to_digit(radix)? as u128)?;
    }
    Some(Lit::Int(LitInt { digits: v.to_string(), suffix: rest.to_string() }))
}

/// Render a multiline literal on one line without changing its value.
pub(crate) fn single_line_literal(text: &str) -> Option<String> {
    let literal = match lit(text)? {
        Lit::Str(value) => proc_macro2::Literal::string(&value),
        Lit::ByteStr(value) => proc_macro2::Literal::byte_string(&value),
        Lit::CStr(value) => proc_macro2::Literal::c_string(&std::ffi::CString::new(value).ok()?),
        _ => return None,
    };
    Some(literal.to_string())
}

fn crlf_to_lf(body: &str) -> Vec<u8> {
    if !body.as_bytes().contains(&b'\r') {
        return body.as_bytes().to_vec();
    }
    body.replace("\r\n", "\n").into_bytes()
}

/// The contents of a string / byte string literal (`"a\n"` / `r#"x"#` / `b"\x01"` / `br"y"`). (whether it is bytes, contents)
pub fn str_lit(t: &str) -> Option<(bool, Vec<u8>)> {
    let (byte, rest) = match t.strip_prefix('b') {
        Some(r) => (true, r),
        None => (false, t),
    };
    if let Some(r) = rest.strip_prefix('r') {
        let hashes = r.len() - r.trim_start_matches('#').len();
        let body = &r[hashes..];
        let body = body.strip_prefix('"')?;
        let body = &body[..body.len().checked_sub(1 + hashes)?];
        return Some((byte, crlf_to_lf(body)));
    }
    let body = rest.strip_prefix('"')?.strip_suffix('"')?;
    // (a string without escapes stays as is: do not build up a large string one char at a time)
    if !body.as_bytes().contains(&b'\\') {
        return Some((byte, crlf_to_lf(body)));
    }
    let mut out = Vec::with_capacity(body.len());
    let mut cs = body.chars().peekable();
    while let Some(c) = cs.next() {
        if c != '\\' {
            // (a line end written CR LF is a LF: see crlf_to_lf)
            if c == '\r' && cs.peek() == Some(&'\n') {
                continue;
            }
            if (c as u32) < 0x80 {
                out.push(c as u8);
            } else {
                out.extend_from_slice(c.to_string().as_bytes());
            }
            continue;
        }
        match cs.next()? {
            'n' => out.push(b'\n'),
            't' => out.push(b'\t'),
            'r' => out.push(b'\r'),
            '0' => out.push(0),
            '\\' => out.push(b'\\'),
            '\'' => out.push(b'\''),
            '"' => out.push(b'"'),
            'x' => {
                let hi = cs.next()?.to_digit(16)?;
                let lo = cs.next()?.to_digit(16)?;
                out.push(((hi << 4) | lo) as u8);
            }
            'u' => {
                let mut h = String::new();
                while let Some(c) = cs.next() {
                    if c == '}' {
                        break;
                    }
                    if c.is_ascii_hexdigit() {
                        h.push(c);
                    }
                }
                let ch = char::from_u32(u32::from_str_radix(&h, 16).ok()?)?;
                out.extend_from_slice(ch.to_string().as_bytes());
            }
            // A `\` at the end of a line: skip the newline and the whitespace at the start of the next line, as rustc's
            // lexer: spaces, tabs and line ends only (a form feed `\x0c` stays, with a warning in rustc)
            '\n' | '\r' => {
                while cs.peek().is_some_and(|c| matches!(c, ' ' | '\t' | '\n' | '\r')) {
                    cs.next();
                }
            }
            _ => return None,
        }
    }
    Some((byte, out))
}

pub fn char_lit(s: &str) -> Option<char> {
    let mut cs = s.chars();
    let c = cs.next()?;
    if c != '\\' {
        return Some(c);
    }
    Some(match cs.next()? {
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        '0' => '\0',
        '\\' => '\\',
        '\'' => '\'',
        '"' => '"',
        'x' => {
            let h: String = cs.take(2).collect();
            u8::from_str_radix(&h, 16).ok()? as char
        }
        'u' => {
            let h: String = cs.filter(|c| c.is_ascii_hexdigit()).collect();
            char::from_u32(u32::from_str_radix(&h, 16).ok()?)?
        }
        _ => return None,
    })
}
