//! Reuse a failed workspace build across value-only changes to a
//! literal whose type already failed to match a binding's annotation.
//! A record can only reproduce its original diagnostic. Never publish
//! an object, a successful fingerprint, or a check result from it.
use super::{Session, discarded};
use crate::key::{Key, KeyHasher, text_key};
use std::path::Path;

const MAX: usize = 8 * 1024;
const TAG: &str = "literal type mismatch 1";
const TY: &[&str] = &[
    "bool", "char", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128",
    "isize", "f32", "f64", "&str",
];

/// The span of one literal value, only for a complete let statement.
/// Keep its suffix, delimiters and width in the key. No patterns,
/// expression operators, escape processing, const evaluation or macros.
fn value(src: &str, line: usize, expected: &str, found: &str) -> Option<std::ops::Range<usize>> {
    if !TY.contains(&expected) || !TY.contains(&found) || expected == found {
        return None;
    }
    let start = if line == 1 {
        0
    } else {
        memchr::memchr_iter(b'\n', src.as_bytes()).nth(line.checked_sub(2)?)? + 1
    };
    let text = src.get(start..)?.split('\n').next()?;
    let stmt = text.trim_start();
    let pos = start + text.len() - stmt.len();
    let (left, expr) = stmt
        .trim_end()
        .strip_prefix("let ")?
        .strip_suffix(';')?
        .split_once('=')?;
    let (binding, ty) = left.split_once(':')?;
    let binding = binding.trim();
    if ty.trim() != expected
        || binding.is_empty()
        || !binding
            .bytes()
            .all(|c| c == b'_' || c.is_ascii_alphanumeric())
        || !discarded::in_function(src.as_bytes(), pos)
    {
        return None;
    }
    let expr = expr.trim();
    let at = start + text.rfind(expr)?;
    if found == "&str" {
        let s = expr.strip_prefix('"')?.strip_suffix('"')?;
        if s.is_empty()
            || !s
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b" .,_:-".contains(&c))
        {
            return None;
        }
        return Some(at + 1..at + 1 + s.len());
    }
    let n = discarded::integer(expr)?;
    (expr.get(n..)? == found).then_some(at..at + n)
}

fn key(name: &str, s: &Session, src: &str, line: usize, error: &str) -> Option<Key> {
    let c = &s.ctx;
    if c.map.volatile || line > c.own_lines as usize || error.contains('\n') {
        return None;
    }
    let (_, types) = error.rsplit_once(": mismatched types: expected `")?;
    let (expected, found) = types.strip_suffix('`')?.split_once("`, found `")?;
    let span = value(src, line, expected, found)?;
    let mut h = KeyHasher::new();
    h.add(TAG);
    h.add(name);
    h.add(&line);
    h.add(error);
    h.add(&s.chk_file_key());
    h.add(&s.opts.target.id());
    h.add(&c.deps);
    h.add(&c.externs);
    h.add(&c.env);
    h.add(&c.written);
    h.add(&c.own_lines);
    h.add(&c.dep_ranges);
    h.add(&c.dep_editions);
    h.add(&c.test_harness);
    h.add(&c.map.files);
    h.add(&c.map.inputs);
    h.add(&c.map.included);
    h.add(&c.map.segs);
    h.add(&c.map.externs);
    h.add(&c.map.crate_aliases);
    h.add(&c.map.macro_spans);
    h.add(&c.map.cfg_err);
    h.add(&span);
    h.add(&text_key(&src.as_bytes()[..span.start]));
    h.add(&text_key(&src.as_bytes()[span.end..]));
    Some(h.finish())
}

pub(super) struct Previous {
    line: usize,
    key: Key,
    error: String,
}

impl Previous {
    pub(super) fn read(path: &Path) -> Option<Self> {
        use std::io::Read;
        let file = std::fs::File::open(path).ok()?;
        let mut data = vec![];
        file.take(MAX as u64 + 1).read_to_end(&mut data).ok()?;
        if data.len() > MAX {
            return None;
        }
        let (k, data) = data.split_at_checked(16)?;
        let (line, err) = data.split_at_checked(4)?;
        Some(Self {
            line: u32::from_le_bytes(line.try_into().ok()?) as usize,
            key: Key::from_le_bytes(k.try_into().ok()?),
            error: String::from_utf8(err.to_owned()).ok()?,
        })
    }
    pub(super) fn error(self, name: &str, s: &Session, src: &str) -> Option<String> {
        (key(name, s, src, self.line, &self.error)? == self.key).then_some(self.error)
    }
}

pub(super) fn write(path: &Path, name: &str, s: &Session, src: &str, line: usize, error: &str) {
    if error.len() + 20 > MAX {
        return;
    }
    let Some(k) = key(name, s, src, line, error) else {
        return;
    };
    let mut data = k.to_le_bytes().to_vec();
    data.extend_from_slice(&(line as u32).to_le_bytes());
    data.extend_from_slice(error.as_bytes());
    let _ = crate::fsw::write(path, data);
}

#[cfg(test)]
mod tests {
    use super::value;
    #[test]
    fn only_plain_in_range_literal_values_are_interchangeable() {
        let allowed = |expr: &str, actual: &str| {
            let src = format!("fn f() {{\n    let unused: bool = {expr};\n}}\n");
            value(&src, 2, "bool", actual).map(|r| src[r].to_string())
        };
        assert_eq!(
            allowed("\"some text\"", "&str").as_deref(),
            Some("some text")
        );
        assert_eq!(allowed("127i8", "i8").as_deref(), Some("127"));
        for (text, ty) in [
            ("128i8", "i8"),
            ("255u8", "i8"),
            ("true", "bool"),
            ("1-4u8", "u8"),
            ("1usize", "usize"),
            ("\"x\\n\"", "&str"),
            ("r#\"a\"#", "&str"),
            ("\"x\"; let a = \"y\"", "&str"),
            ("m!(\"abc\")", "&str"),
        ] {
            assert!(allowed(text, ty).is_none(), "{text}");
        }
    }
}
