//! Reuse a native object or a verified linked image after editing an integer operand.
//! Both the source location (from type checking) and each materialization
//! (from the emitter) are required. No inference from machine-code bytes.
use super::{BuildReport, FxMap, Options, R};
use crate::key::text_key;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::cache_codec;

mod linked;

const MAGIC: &[u8] = b"zust-literals-6\n";
const MAX_SOURCE: usize = 1 << 24;

const MAX_OBJECT: usize = 32 * 1024 * 1024;
const MAX_FILE: usize = 48 * 1024 * 1024;

// A one- or two-digit positive integer (including zero) fits every
// signed and unsigned integer type. Only accept complete runtime
// operands whose value cannot affect type selection or array lengths.
fn operand(line: &str) -> Option<(usize, u32)> {
    let line = line.trim_end();
    let end = line
        .strip_suffix(';')
        .or_else(|| line.strip_suffix(','))
        .unwrap_or(line);
    let text = end.strip_suffix(')').unwrap_or(end);
    let pos = text.as_bytes().iter().rposition(|c| !c.is_ascii_digit())? + 1;
    let digits = &text[pos..];
    if digits.is_empty() || digits.len() > 2 || !line.is_ascii() {
        return None;
    }
    let left = text[..pos].trim();
    if left.contains(['!', '"', '#', '/', '[', '{', ';']) {
        return None;
    }
    let identifier = |s: &str| {
        s.as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_lowercase() || *b == b'_')
            && s.bytes().all(|b| b == b'_' || b.is_ascii_alphanumeric())
    };
    let init = line.ends_with(';')
        && left
            .strip_prefix("let ")
            .and_then(|s| s.strip_suffix('='))
            .is_some_and(|binding| {
                let binding = binding.strip_prefix("mut ").unwrap_or(binding);
                let (name, ty) = binding.split_once(':').unwrap_or((binding, ""));
                identifier(name.trim())
                    && matches!(
                        ty.trim(),
                        "" | "u8"
                            | "i8"
                            | "i16"
                            | "u16"
                            | "i32"
                            | "u32"
                            | "i64"
                            | "u64"
                            | "usize"
                            | "isize"
                    )
            });
    let rhs = left.strip_suffix('+').is_some_and(|prefix| {
        prefix
            .split(['+', '-', '*'])
            .all(|term| identifier(term.trim()))
    });
    // Require a complete final call argument. No turbofish or macro
    // invocation can occur between the method name and the argument.
    let method = end.ends_with(')')
        && left
            .strip_suffix('(')
            .and_then(|s| s.rsplit_once('.'))
            .is_some_and(|(receiver, name)| !receiver.is_empty() && identifier(name));
    (init || rhs || method).then(|| (pos, digits.parse().unwrap()))
}

/// Only runtime operands at the end of a source line. Require an ordinary
/// (non-const) function body and reject macro arguments, attributes,
/// comments, strings and array sizes using the original lexical context.
pub(super) fn candidates(raw: &str, prepared: &str) -> FxMap<(u32, u32), u32> {
    let mut offset = 0;
    let mut pending = vec![];
    for (i, (line, made)) in raw.split('\n').zip(prepared.split('\n')).enumerate() {
        if let Some((col, value)) = operand(line) {
            // Flattening a module can qualify the leading identifier on
            // this line. Accept one added prefix only, leaving all of
            // the expression's remaining tokens and spacing identical.
            let word = line.trim_start();
            let indent = line.len() - word.len();
            let extra = made
                .strip_suffix(word)
                .and_then(|start| start.strip_prefix(&line[..indent]));
            if let Some(extra) = extra
                && (extra.is_empty()
                    || extra.ends_with("__")
                        && extra
                            .bytes()
                            .all(|c| c == b'_' || c.is_ascii_alphanumeric()))
            {
                pending.push((
                    offset + col,
                    (i as u32 + 1, (col + extra.len()) as u32 + 1),
                    value,
                ));
            }
        }
        offset += line.len() + 1;
    }
    if pending.is_empty() {
        return FxMap::default();
    }
    if raw.is_ascii() {
        filter_tokens::<true>(raw, pending)
    } else {
        filter_tokens::<false>(raw, pending)
    }
}

// ASCII tokens always start and end on character boundaries. Check
// once for the whole source instead of twice for each token.
fn filter_tokens<const ASCII: bool>(
    raw: &str,
    pending: Vec<(usize, (u32, u32), u32)>,
) -> FxMap<(u32, u32), u32> {
    let mut out = FxMap::default();
    let mut pending = pending.into_iter();
    let Some(mut site) = pending.next() else {
        return out;
    };
    #[derive(Clone, Copy, PartialEq)]
    enum Frame {
        Body,
        Opaque,
        Other,
    }
    let mut stack = vec![];
    // An opening delimiter one or two tokens after ! can start
    // a macro body, including the name in macro_rules! name { ... }.
    let mut macro_until = 0;
    let (mut function, mut constant) = (false, false);
    let tokens = crate::lexer::tokenize_shared(raw.as_bytes());
    for (index, &(_, a, b)) in tokens.iter().enumerate() {
        while site.0 < a {
            let Some(next) = pending.next() else {
                return out;
            };
            site = next;
        }
        let (at, pos, value) = site;
        if !ASCII && raw.get(a..b).is_none() {
            return FxMap::default();
        }
        let word = &raw.as_bytes()[a..b];
        // This lexer returns digits as one symbol each. operand checked
        // the complete decimal spelling. Verify its first byte is a
        // token in code, outside comments and string literals.
        if at == a
            && raw.as_bytes()[a].is_ascii_digit()
            && stack.contains(&Frame::Body)
            && !stack.contains(&Frame::Opaque)
        {
            out.insert(pos, value);
        }
        match word {
            b"!" => macro_until = index + 3,
            b"fn" => function = true,
            b"const" | b"static" => constant = true,
            b"[" => stack.push(Frame::Opaque),
            b"(" => stack.push(if index < macro_until {
                Frame::Opaque
            } else {
                Frame::Other
            }),
            b"{" => {
                stack.push(if index < macro_until || constant {
                    Frame::Opaque
                } else if function {
                    Frame::Body
                } else {
                    Frame::Other
                });
                (function, constant) = (false, false);
            }
            b")" | b"]" => {
                stack.pop();
            }
            b"}" => {
                stack.pop();
                (function, constant) = (false, false);
            }
            b";" => (function, constant) = (false, false),
            _ => {}
        }
    }
    out
}

pub(super) struct Cache {
    pub(super) path: PathBuf,
    pub(super) key: u128,
}

impl Cache {
    pub(super) fn new(opts: &Options, root: &Path, output: &Path, key: &str) -> Option<Self> {
        if opts.no_cache
            || opts.prefer_minclif
            || opts.backend.is_none()
            || opts.opt
            || opts.test
            || opts.target != crate::target::Target::X86_64Linux
            || opts.module_writer.is_some()
            || std::env::var_os("ZUSTC_NO_LITERAL_CACHE").is_some()
        {
            return None;
        }
        let mut name = output.as_os_str().to_owned();
        name.push(".literals");
        let path = PathBuf::from(name);
        let input = root.metadata().ok()?;
        if path == root
            || !input.is_file()
            || !(64 * 1024..=MAX_SOURCE as u64).contains(&input.len())
        {
            return None;
        }
        // Leave any unrelated file or symlink alongside the output alone.
        match path.symlink_metadata() {
            Ok(meta) if meta.is_file() && meta.len() <= MAX_FILE as u64 => {
                let mut bytes = [0; MAGIC.len()];
                std::fs::File::open(&path)
                    .and_then(|mut f| f.read_exact(&mut bytes))
                    .ok()?;
                if bytes != MAGIC && &bytes != b"zust-literals-5\n" && &bytes != b"zust-literals-4\n" && &bytes != b"zust-literals-2\n" && &bytes != b"zust-literals-1\n" {
                    return None;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return None,
        }
        Some(Self {
            path,
            key: u128::from_str_radix(key, 16).ok()?,
        })
    }

    /// Only an object compiled from the exact root file, with no other
    /// inputs or negative probes, can be checked before source loading.
    pub(super) fn direct(map: &crate::srcmap::SrcMap, root: &Path, src: &str) -> bool {
        !map.volatile
            && map.included.is_empty()
            && map.inputs.len() == 1
            && map.inputs[0] == root
            && map.probes.is_empty()
            && std::fs::read(root).is_ok_and(|b| crate::key::same_bytes(&b, src.as_bytes()))
    }

    pub(super) fn save(
        &self,
        src: &str,
        obj: &[u8],
        sites: &FxMap<(u32, u32), u32>,
        spots: &[(u32, u32, usize)],
        output: Option<&Path>,
    ) {
        if spots.is_empty()
            || src.len() > MAX_SOURCE
            || obj.len() > MAX_OBJECT
            || spots.len() > (MAX_FILE - obj.len() - 84) / 8
        {
            return;
        }
        // A missed materialization in any instance rules out that
        // position in all of them, including other forked workers.
        let invalid: super::FxSet<_> = spots
            .iter()
            .filter(|s| s.2 == usize::MAX)
            .map(|s| (s.0, s.1))
            .collect();
        let mut lines = vec![0];
        lines.extend(memchr::memchr_iter(b'\n', src.as_bytes()).map(|i| i + 1));
        let mut records = Vec::new();
        for &(line, col, code) in spots {
            if invalid.contains(&(line, col)) {
                continue;
            }
            let Some(&value) = sites.get(&(line, col)) else {
                return;
            };
            if !obj
                .get(code..)
                .is_some_and(|b| b.starts_with(&value.to_le_bytes()))
            {
                return;
            }
            let Some(base) = lines.get((line as usize).wrapping_sub(1)) else {
                return;
            };
            let end = lines.get(line as usize).map_or(src.len(), |end| end - 1);
            let Some((raw_col, n)) = operand(&src[*base..end]) else {
                return;
            };
            if n != value {
                return;
            }
            let pos = base + raw_col;
            let tail = &src[pos..];
            let n = tail.bytes().take_while(u8::is_ascii_digit).count();
            if n == 0 || n > 2 || tail[..n].parse::<u32>() != Ok(value) {
                return;
            }
            records.push((pos as u32, code as u32, n as u8, value as u8));
        }
        if records.is_empty() {
            return;
        }
        records.sort_unstable();
        let image = output.and_then(|file| linked::linked(file, obj, &mut records));
        let payload = image.as_deref().unwrap_or(obj);
        let mut b = Vec::with_capacity(payload.len() + records.len() * 8 + 84);
        b.extend_from_slice(MAGIC);
        b.extend_from_slice(&[0; 16]);
        b.extend_from_slice(&self.key.to_le_bytes());
        b.extend_from_slice(&text_key(src.as_bytes()).to_le_bytes());
        b.extend_from_slice(&(records.len() as u32).to_le_bytes());
        b.extend_from_slice(&(src.len() as u32).to_le_bytes());
        b.extend_from_slice(&((lines.len() - 1) as u32).to_le_bytes());
        // A nonzero size identifies a validated linked image. Retain
        // the original object size for the build report.
        let size = if image.is_some() { obj.len() as u32 } else { 0 };
        b.extend_from_slice(&size.to_le_bytes());
        for (at, code, n, v) in records {
            // Every site begins below 16 MiB. The high byte holds the
            // two-digit flag and the original value (at most 99).
            let site = at | ((v as u32) << 24) | (((n - 1) as u32) << 31);
            b.extend_from_slice(&site.to_le_bytes());
            b.extend_from_slice(&code.to_le_bytes());
        }
        cache_codec::pack_object(&mut b, payload);
        if b.len() > MAX_FILE { return; }
        let sum = text_key(&b[MAGIC.len() + 16..]);
        b[MAGIC.len()..MAGIC.len() + 16].copy_from_slice(&sum.to_le_bytes());
        let _ = crate::fsw::write(&self.path, b);
    }

    /// Restore the small decimal tokens in a copy of the new source,
    /// requiring the complete key of the previous input. Only a final
    /// operand on a line is eligible, so changing its digit count cannot
    /// move any following expression on that line.
    fn read(&self, src: impl AsRef<[u8]>, data: &[u8]) -> Option<(Vec<u8>, usize)> {
        let src = src.as_ref();
        let (header, bytes) = data.split_at_checked(MAGIC.len() + 16)?;
        if header.strip_prefix(MAGIC)? != text_key(bytes).to_le_bytes() {
            return None;
        }
        let (head, rest) = bytes.split_at_checked(48)?;
        let size = u32::from_le_bytes(head[44..48].try_into().ok()?) as usize;
        if head[..16] != self.key.to_le_bytes() {
            return None;
        }
        let n = u32::from_le_bytes(head[32..36].try_into().ok()?) as usize;
        let len = u32::from_le_bytes(head[36..40].try_into().ok()?) as usize;
        if src.len() != len {
            // Decimal edits cannot change line breaks. Reject added or
            // removed lines before unpacking the object or walking sites.
            let breaks = u32::from_le_bytes(head[40..44].try_into().ok()?) as usize;
            if src.len().abs_diff(len) > n || memchr::memchr_iter(b'\n', src).count() != breaks {
                return None;
            }
        }
        let (records, packed) = rest.split_at_checked(n.checked_mul(8)?)?;
        let (records, _) = records.as_chunks::<8>();
        let key = &head[16..32];
        // Most edits preserve token widths. Try the direct offsets first.
        if src.len() == len
            && let Some(obj) = Self::restore::<false>(src, key, records, packed)
        {
            return Some((obj, size));
        }
        // Edits at different sites can cancel out in the total length.
        Self::restore::<true>(src, key, records, packed).map(|obj| (obj, size))
    }

    fn restore<const RESIZE: bool>(
        src: &[u8],
        key: &[u8],
        records: &[[u8; 8]],
        packed: &[u8],
    ) -> Option<Vec<u8>> {
        let mut obj = cache_codec::unpack(packed, MAX_OBJECT)?;
        if records.is_empty() || !obj.starts_with(b"\x7fELF") {
            return None;
        }
        let mut original = if RESIZE { Vec::with_capacity(src.len()) } else { src.to_vec() };
        let mut cursor = 0usize;
        let mut previous = None;
        for r in records {
            let start = u32::from_le_bytes([r[0], r[1], r[2], 0]) as usize;
            let at = u32::from_le_bytes([r[4], r[5], r[6], r[7]]) as usize;
            let (n, old) = (1 + (r[3] >> 7) as usize, r[3] & 127);
            let value = if RESIZE {
                // One site can be materialized in several instances.
                // Consume it once and patch all the recorded immediates.
                if let Some((site, digits, v, edited)) = previous && site == start {
                    if (n, old) != (digits, v) {
                        return None;
                    }
                    edited
                } else {
                    // Offsets refer to the old source. Copy the unchanged
                    // gap starting at the corresponding new position.
                    let pos = cursor.checked_add(start.checked_sub(original.len())?)?;
                    original.extend_from_slice(src.get(cursor..pos)?);
                    match n {
                        1 if old < 10 => {}
                        2 if old < 100 => original.push(b'0' + old / 10),
                        _ => return None,
                    }
                    original.push(b'0' + old % 10);
                    let tail = src.get(pos..)?;
                    let mut v = tail.first()?.wrapping_sub(b'0');
                    if v >= 10 {
                        return None;
                    }
                    cursor = pos + 1;
                    if let Some(&d) = tail.get(1).filter(|c| c.is_ascii_digit()) {
                        if tail.get(2).is_some_and(u8::is_ascii_digit) {
                            return None;
                        }
                        v = v * 10 + (d - b'0');
                        cursor += 1;
                    }
                    previous = Some((start, n, old, v));
                    v
                }
            } else {
                let digit = |i: usize| src.get(start + i).map(|c| c.wrapping_sub(b'0')).filter(|d| *d < 10);
                match n {
                    1 if old < 10 => digit(0)?,
                    2 if old < 100 => digit(0)? * 10 + digit(1)?,
                    _ => return None,
                }
            };
            let imm = obj.get_mut(at..at.checked_add(4)?)?;
            if *imm != (old as u32).to_le_bytes() {
                return None;
            }
            if old == value {
                continue;
            }
            imm.copy_from_slice(&(value as u32).to_le_bytes());
            if !RESIZE {
                if n == 2 {
                    original[start] = b'0' + old / 10;
                }
                original[start + n - 1] = b'0' + old % 10;
            }
        }
        if RESIZE {
            original.extend_from_slice(src.get(cursor..)?);
        }
        (key == text_key(&original).to_le_bytes()).then_some(obj)
    }

    pub(super) fn update(
        &self,
        root: &Path,
        opts: &Options,
        output: &Path,
    ) -> Option<R<BuildReport>> {
        if std::env::var_os("ZUSTC_NO_STAMP").is_some() {
            return None;
        }
        let file = std::fs::File::open(&self.path).ok()?;
        let mut data =
            Vec::with_capacity(file.metadata().ok()?.len().min(MAX_FILE as u64) as usize);
        file.take(MAX_FILE as u64 + 1).read_to_end(&mut data).ok()?;
        if data.len() > MAX_FILE {
            return None;
        }
        // The full old source was valid UTF-8. Only verified ASCII digits
        // may change, so a hit needs no second UTF-8 pass over the file.
        let file = std::fs::File::open(root).ok()?;
        let mut src = Vec::with_capacity(file.metadata().ok()?.len().min(MAX_SOURCE as u64) as usize + 1);
        file.take(MAX_SOURCE as u64 + 1).read_to_end(&mut src).ok()?;
        if src.len() > MAX_SOURCE { return None; }
        let (obj, size) = self.read(&src, &data)?;
        if size != 0 {
            #[cfg(unix)]
            if !opts.keep_obj && opts.linker.is_none() && size <= MAX_OBJECT {
                linked::publish(output, &obj).ok()?;
                if opts.time {
                    eprintln!("  edit: reused object with integer literals (cached link)");
                }
                return Some(Ok(BuildReport { linked: true, object_bytes: size, ..BuildReport::default() }));
            }
            return None;
        }
        Some(self.link_object(&obj, opts, output, "reused object with integer literals"))
    }

    pub(super) fn link_object(&self, obj: &[u8], opts: &Options, output: &Path, action: &str) -> R<BuildReport> {
        let mut name = output.as_os_str().to_owned();
        name.push(".o");
        let object = PathBuf::from(name);
        crate::fsw::write(&object, obj).map_err(|e| e.to_string())?;
        let linked = opts.link(&[&object], output);
        if !opts.keep_obj {
            let _ = std::fs::remove_file(&object);
        }
        let linker = linked?;
        if opts.time {
            eprintln!("  edit: {action} ({linker})");
        }
        Ok(BuildReport {
            linked: true,
            object_bytes: obj.len(),
            ..BuildReport::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_require_runtime_source_tokens() {
        let raw = r##"
fn f(v: i32) {
    let mut x: i32 = 12;
    x * v + 3
    Expr::A => v.foo(8),
    /* let skipped = 1;
    let skipped = 2;
    */
    let s = r#"
    let skipped = 3;
    "#;
    let extent = [0;
    4];
    let y = const {
        let skipped = 5;
        3
    };
    invoke!({
        let skipped = 6;
    });
    let long = 100;
    let suffix = 7u8;
    let divide = v / 7;
    let hidden = 6;
}
const fn c() {
    let skipped = 8;
}
macro_rules! m { () => {
    fn g() {
        let skipped = 9;
    }
}}
"##;
        let prepared = raw
            .replace("Expr::", "m__Expr::")
            .replace("let hidden", "let other");
        let sites = candidates(raw, &prepared);
        assert_eq!(sites.len(), 3, "{sites:?}");
        for (line, value) in [(3, 12), (4, 3), (5, 8)] {
            let text = prepared.lines().nth(line as usize - 1).unwrap();
            let col = text.rfind(&value.to_string()).unwrap() as u32 + 1;
            assert_eq!(sites.get(&(line, col)), Some(&value));
        }
    }

    #[test]
    fn macro_delimiters_and_unicode_keep_the_same_runtime_sites() {
        for comment in ["ascii", "日本語"] {
            let text = format!(
                "// {comment}\nfn f(x: i32) {{\n    let a = 12;\n    print!(\n        x + 8\n    );\n    let b = 4;\n}}\n"
            );
            let sites = candidates(&text, &text);
            assert_eq!(sites.len(), 2, "{sites:?}");
            assert_eq!(sites.get(&(3, 13)), Some(&12));
            assert_eq!(sites.get(&(7, 13)), Some(&4));
        }
    }

    #[test]
    fn edits_require_all_instances_and_the_complete_previous_source() {
        let source = "fn f() {\n    let x = 10;\n    let y = 3;\n}\n";
        let sites = candidates(source, source);
        let path = std::env::temp_dir().join(format!("zust-literals-test-{}", std::process::id()));
        let cache = Cache {
            path: path.clone(),
            key: 17,
        };
        let bytes = b"\x7fELF\x0a\0\0\0\x0a\0\0\0\x03\0\0\0";
        cache.save(
            source,
            bytes,
            &sites,
            &[(2, 13, 4), (2, 13, 8), (3, 13, 12), (3, 13, usize::MAX)],
            None,
        );
        let data = std::fs::read(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let edited = source.replace("10", "05");
        assert_eq!(
            cache.read(&edited, &data).unwrap().0,
            b"\x7fELF\x05\0\0\0\x05\0\0\0\x03\0\0\0"
        );
        assert_eq!(
            cache.read(&source.replace("10", "1"), &data).unwrap().0,
            b"\x7fELF\x01\0\0\0\x01\0\0\0\x03\0\0\0"
        );
        for invalid in [
            source.replace("10", "100"),
            source.replace("10", "1\n0"),
            source.replace("10", "1").replace("3;", "0;"),
            source.replace("10", "1;"),
            source.replace("10", "2u"),
            source.replace("3;", "4;"),
            source.replace('x', "y"),
            source.replace("10", "3π"),
        ] {
            assert!(cache.read(&invalid, &data).is_none(), "{invalid:?}");
        }
        let mut invalid = edited.as_bytes().to_vec();
        invalid[0] = 0xff;
        assert!(cache.read(&invalid, &data).is_none());
        let other = Cache {
            path: cache.path.clone(),
            key: 18,
        };
        assert!(other.read(&edited, &data).is_none());
        for i in 0..data.len() {
            assert!(cache.read(&edited, &data[..i]).is_none());
            let mut broken = data.clone();
            broken[i] ^= 1;
            assert!(cache.read(&edited, &broken).is_none());
        }
    }
}
