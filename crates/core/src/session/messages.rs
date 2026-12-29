//! A plain print statement in a native development build or the leading text
//! of a format string in an optimized native build can keep its
//! message in an independent fixed-width data record. Only an actual
//! lowering of that statement authorizes a later data-only update.
//! Check the old object, the old source against the current dependency
//! fingerprint, and the entire edit before reusing any instructions.

use super::{FxMap, KeyHasher, acg};
use std::path::Path;

fn statement(line: &str) -> Option<(&str, &str)> {
    let (name, rest) = line.trim().split_once("!(\"")?;
    if !matches!(name, "print" | "println" | "eprint" | "eprintln") {
        return None;
    }
    let text = rest.strip_suffix("\");")?;
    if text.is_empty() || text.len() > 56 || text.contains(['{', '}', '"', '\r']) {
        return None;
    }
    Some((name, text))
}

// Keep source offsets and the exact spelling for the edit check.
// The emitted message record contains the interpreted string instead.
fn value(raw: &str) -> Option<std::borrow::Cow<'_, str>> {
    if !raw.contains('\\') {
        return Some(raw.into());
    }
    let mut chars = raw.chars();
    let mut result = String::with_capacity(raw.len());
    while let Some(c) = chars.next() {
        result.push(if c == '\\' {
            match chars.next()? {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                '\\' => '\\',
                _ => return None,
            }
        } else { c });
    }
    Some(result.into())
}

pub(super) fn candidates(src: &str) -> FxMap<u32, String> {
    src.lines()
        .enumerate()
        .filter_map(|(i, line)| {
            let (_, text) = statement(line)?;
            Some((i as u32 + 1, value(text)?.into_owned()))
        })
        .collect()
}

/// Cover the entire object, but hash immutable code and data only once
/// per edit. The second checksum changes the record and the interval
/// containing the message slots. Never trust a saved hash of the object.
struct Image {
    fixed: KeyHasher,
    range: std::ops::Range<usize>,
}

impl Image {
    fn new(slots: &[(u32, usize)], object: &[u8]) -> Option<Self> {
        Self::with_width(slots, object, acg::message_data(0, "").len())
    }

    fn with_width(slots: &[(u32, usize)], object: &[u8], width: usize) -> Option<Self> {
        let start = slots.iter().map(|&(_, at)| at).min()?;
        let last = slots.iter().map(|&(_, at)| at).max()?;
        let end = last.checked_add(width)?;
        let mut fixed = KeyHasher::new();
        fixed.add("message-record-4");
        fixed.add(&crate::key::text_key(object.get(..start)?));
        fixed.add(&crate::key::text_key(object.get(end..)?));
        Some(Self { fixed, range: start..end })
    }

    fn checksum(&self, record: &[u8], object: &[u8]) -> [u8; 16] {
        let mut h = self.fixed.clone();
        h.add(&crate::key::text_key(record));
        h.add(&crate::key::text_key(&object[self.range.clone()]));
        h.finish().to_le_bytes()
    }
}

pub(super) fn save(op: &Path, fp: &str, src: &str, input: Option<&str>, slots: &[(u32, usize)], obj: &[u8]) {
    if let Some(image) = Image::new(slots, obj) {
        // Resolve macro dispatch once, with the original expansion still
        // available. A raw source can stand in for the expansion only if
        // each emitted slot is on the very same, unexpanded statement.
        let raw = input.filter(|old| {
            *old != src && old.len() <= 256 * 1024 && src.len() <= 512 * 1024 && slots.len() <= 8
                && slots.iter().all(|&(line, _)| {
                    let Some(at) = print_offset(old, line, src, "") else { return false };
                    crate::newlines::count(&src.as_bytes()[..at]) + 1 == line as usize
                })
        });
        let direct = raw.is_some() || (src.len() <= 256 * 1024 && direct_calls(src));
        save_record(op, fp, raw.unwrap_or(src), direct.then_some(b'@'), slots, obj, &image);
    }
}

/// An optimized format prefix can only be changed at equal width.
/// A single, unique occurrence in the prepared program ties the source
/// byte offset to the actual formatter argument seen by code generation.
pub(super) fn format_candidates(own: &str, prepared: &str) -> FxMap<u32, String> {
    let mut out = FxMap::default();
    let candidates = crate::prep_spec::format_prefixes(own);
    if let [(at, text)] = candidates.as_slice()
        && memchr::memmem::find_iter(own.as_bytes(), text.as_bytes()).eq([*at as usize])
        && memchr::memmem::find_iter(prepared.as_bytes(), text.as_bytes()).take(2).count() == 1
    {
        out.insert(*at, text.to_string());
    }
    out
}

pub(super) fn save_formats(
    op: &Path, fp: &str, src: &str, candidates: &FxMap<u32, String>, slots: &[(u32, usize)], obj: &[u8],
) {
    // Never infer a patch location by searching the object. Require a
    // private data item recorded by the emitter and the object writer.
    // Reject any other copies, including in previously compiled functions.
    let &[(at, offset)] = slots else { return };
    let Some(text) = candidates.get(&at) else { return };
    if src.get(at as usize..at as usize + text.len()) != Some(text.as_str())
        || !memchr::memmem::find_iter(obj, text.as_bytes()).eq([offset])
    {
        return;
    }
    if let Some(image) = Image::with_width(slots, obj, text.len()) {
        save_record(op, fp, src, Some(b'%'), slots, obj, &image);
    }
}

/// Keep only a format record belonging to this revision. The next edit
/// still verifies the slots, object checksum and expanded inputs in update.
pub(super) fn saved_format(op: &Path, fp: &str) -> Option<Vec<u8>> {
    let bytes = std::fs::read(op.with_extension("messages")).ok()?;
    bytes.get(16..)?.strip_prefix(fp.as_bytes())?.strip_prefix(b"\n%")?;
    let mut precise = std::fs::read(op.with_extension("fp2")).ok()?;
    if precise.len() != 32 || !precise.iter().all(u8::is_ascii_hexdigit) { return None; }
    u32::try_from(precise.len().checked_add(bytes.len())?).ok()?;
    precise.extend_from_slice(&bytes);
    Some(precise)
}

fn save_record(op: &Path, fp: &str, src: &str, tag: Option<u8>, slots: &[(u32, usize)], obj: &[u8], image: &Image) {
    use std::io::Write;
    let mut b = Vec::with_capacity(18 + fp.len() + src.len() + slots.len() * 32);
    b.resize(16, 0);
    b.extend_from_slice(fp.as_bytes());
    b.push(b'\n');
    if let Some(tag) = tag { b.push(tag); }
    for (line, offset) in slots {
        write!(&mut b, "{line},{offset} ").unwrap();
    }
    b.push(b'\n');
    b.extend_from_slice(src.as_bytes());
    let sum = image.checksum(&b[16..], obj);
    b[..16].copy_from_slice(&sum);
    let _ = crate::fsw::write(op.with_extension("messages"), b);
}

/// Compare the whole file, including the line endings. Only the bytes
/// between the two quotes of one recorded literal may differ.
fn edit<'a>(old: &'a str, new: &'a str) -> Option<(u32, &'a str, &'a str)> {
    // A message can follow a long unchanged prefix. Compare complete
    // blocks first, then locate the exact byte within the first mismatch.
    let (a, b) = (old.as_bytes(), new.as_bytes());
    let blocks = a.as_chunks::<64>().0.iter().zip(b.as_chunks::<64>().0);
    let common = blocks.take_while(|(x, y)| x == y).count() * 64;
    let before = common + a[common..].iter().zip(&b[common..]).take_while(|(x, y)| x == y).count();
    let start = old.as_bytes()[..before].iter().rposition(|&c| c == b'\n')? + 1;
    let line = crate::newlines::count(&old.as_bytes()[..start]) as u32 + 1;
    let (old_name, a) = statement(old[start..].lines().next()?)?;
    let (new_name, b) = statement(new[start..].lines().next()?)?;
    let x = start + old[start..].find('"')? + 1;
    let y = start + new[start..].find('"')? + 1;
    if old_name != new_name || x != y || before < x || old[x + a.len()..] != new[y + b.len()..] {
        return None;
    }
    Some((line, a, b))
}

/// The coarse fingerprint checks the source *before* expansion. Only
/// consider a direct call of a built-in macro here. User macro dispatch
/// can depend on the exact spelling of a literal.
fn direct_calls(src: &str) -> bool {
    let toks = crate::lexer::tokenize(src.as_bytes());
    let mut prev = "";
    let mut qualified = false;
    let mut importing = false;
    for &(_, a, b) in &toks {
        let word = src[a..b].strip_prefix("r#").unwrap_or(&src[a..b]);
        match word {
            "macro_rules" | "macro" | "macro_use" | "macro_export" | "extern" | "#" => return false,
            "use" => importing = true,
            ";" => importing = false,
            "*" | "print" | "println" | "eprint" | "eprintln" | "vec" if importing => return false,
            "!" if qualified || !matches!(prev, "print" | "println" | "eprint" | "eprintln" | "vec") => return false,
            _ => {}
        }
        qualified = matches!(prev, ":" | "::");
        prev = word;
    }
    true
}

/// Reconstruct the old expansion offsets for a one-literal edit. The
/// precise fingerprint still validates the old source, macro contexts
/// and dependencies. Never discard context changes inside a literal.
pub(super) fn previous_map<'a>(
    old: &str, src: &str, map: &'a crate::srcmap::SrcMap,
) -> std::borrow::Cow<'a, crate::srcmap::SrcMap> {
    use std::borrow::Cow;
    let Some(spans) = super::expansion_contexts(map).filter(|_| old.len() != src.len()) else {
        return Cow::Borrowed(map);
    };
    let Some((line, was, now)) = edit(old, src) else { return Cow::Borrowed(map) };
    let at = now.as_ptr() as usize - src.as_ptr() as usize;
    let mut prior = spans.clone();
    prior.splice_edit(at, now.len(), was.len(), at, line, 0);
    let mut check = prior.clone();
    check.splice_edit(at, was.len(), now.len(), at, line, 0);
    if &check != spans {
        return Cow::Borrowed(map);
    }
    let mut result = map.clone();
    result.macro_spans = Some(prior);
    Cow::Owned(result)
}

pub(super) fn update(
    op: &Path,
    src: &str,
    fp: &str,
    fp2: Option<&str>,
    fingerprint: impl FnOnce(&str) -> String,
) -> Option<()> {
    let b = std::fs::read(op.with_extension("messages")).ok()?;
    let (sum, record) = b.split_at_checked(16)?;
    let (prior, rest) = std::str::from_utf8(record).ok()?.split_once('\n')?;
    let (lines, old) = rest.split_once('\n')?;
    let direct = lines.starts_with('@');
    let format = lines.starts_with('%');
    let lines = lines.strip_prefix(['@', '%']).unwrap_or(lines);
    let (line, a, b) = if format {
        // Always check the expanded source and dependency fingerprint.
        fp2?;
        crate::prep_spec::format_edit(old, src)?
    } else {
        edit(old, src)?
    };
    let slots: Vec<(u32, usize)> = lines
        .split_whitespace()
        .map(|s| {
            let (line, offset) = s.split_once(',')?;
            Some((line.parse().ok()?, offset.parse().ok()?))
        })
        .collect::<Option<_>>()?;
    let mut matches = slots.iter().filter(|s| s.0 == line);
    let at = matches.next()?.1;
    if matches.next().is_some()
        || std::fs::read_to_string(op.with_extension("fp")).ok()? != prior
    {
        return None;
    }
    if fp2.is_some() {
        if std::fs::read_to_string(op.with_extension("fp2")).ok()? != fingerprint(old) {
            return None;
        }
    } else if fingerprint(old) != prior || (!(direct && plain(a, b)) && !direct_calls(src)) {
        return None;
    }
    let mut object = std::fs::read(op).ok()?;
    let image = if format {
        Image::with_width(&slots, &object, a.len())?
    } else {
        Image::new(&slots, &object)?
    };
    if sum != image.checksum(record, &object) {
        return None;
    }
    let (from, to) = if format {
        (a.as_bytes().to_vec(), b.as_bytes().to_vec())
    } else {
        (acg::message_data(line, &value(a)?), acg::message_data(line, &value(b)?))
    };
    let data = object.get_mut(at..)?.get_mut(..from.len())?;
    if data != from || data.len() != to.len() || at + data.len() > image.range.end {
        return None;
    }
    data.copy_from_slice(&to);
    // Never leave an old fingerprint vouching for a replaced object.
    if let Err(e) = std::fs::remove_file(op.with_extension("fp2"))
        && e.kind() != std::io::ErrorKind::NotFound
    {
        return None;
    }
    std::fs::remove_file(op.with_extension("fp")).ok()?;
    crate::fsw::replace(op.with_extension("obj-tmp"), op, &object).ok()?;
    let tag = if format { Some(b'%') } else { direct.then_some(b'@') };
    save_record(op, fp, src, tag, &slots, &object, &image);
    if let Some(precise) = fp2 {
        crate::fsw::write(op.with_extension("fp2"), precise).ok()?;
    }
    crate::fsw::write(op.with_extension("fp"), fp).ok()
}

#[cfg(test)]
mod tests {
    use super::direct_calls;

    #[test]
    fn message_checksum_covers_the_entire_object() {
        let obj = vec![0; 1024];
        let record = b"an input";
        let slots = [(3, 40), (7, 480)];
        let image = super::Image::new(&slots, &obj).unwrap();
        let before = image.checksum(record, &obj);
        for offset in [0, 39, 40, 132, 480, 562, 1023] {
            let mut other = obj.clone();
            other[offset] = 1;
            let recomputed = super::Image::new(&slots, &other).unwrap().checksum(record, &other);
            assert_ne!(recomputed, before, "{offset}");
            if image.range.contains(&offset) {
                assert_eq!(image.checksum(record, &other), recomputed);
            }
        }
        assert_ne!(image.checksum(b"another input", &obj), before);
        assert!(super::Image::new(&[(1, 1000)], &obj).is_none());
        assert!(super::Image::new(&[(1, usize::MAX)], &obj).is_none());
    }

    #[test]
    fn message_edits_rebase_only_unaffected_expansion_contexts() {
        let source = |s: &str| format!("fn main() {{\n    println!(\"{s}\");\n    done();\n}}\n");
        let spans = |at: usize| {
            let mut contexts = crate::macro_spans::MacroSpans::new(2021);
            contexts.append(at, 4, 2018, None);
            contexts
        };
        let old = source(r"short\n");
        let new = source(r"longer text\n");
        for (before, after) in [(&old, &new), (&new, &old)] {
            let mut map = crate::srcmap::SrcMap::default();
            map.macro_spans = Some(spans(after.find("done").unwrap()));
            let prior = super::previous_map(before, after, &map);
            assert_eq!(prior.macro_spans, Some(spans(before.find("done").unwrap())));
            map.macro_spans = Some(spans(after.find('"').unwrap() + 2));
            assert!(matches!(super::previous_map(before, after, &map), std::borrow::Cow::Borrowed(_)));
        }
    }

    #[test]
    fn find_message_edits_across_block_boundaries() {
        for n in 0..=130 {
            let src = |msg: &str| format!("[{}]\nprintln!(\"{msg}\");\nend\n", " ".repeat(n));
            let old = src("ab");
            let new = src("abc");
            assert_eq!(super::edit(&old, &new), Some((2, "ab", "abc")));
            assert_eq!(super::edit(&new, &old), Some((2, "abc", "ab")));
            assert!(super::edit(&old, &new.replace('[', "(")).is_none());
            assert!(super::edit(&old, &new.replace("end", "other")).is_none());
        }
    }

    #[test]
    fn message_literals_preserve_spelling_until_encoding() {
        assert_eq!(super::value(r"a\nb\tc\rd\\e").as_deref(), Some("a\nb\tc\rd\\e"));
        for s in ["trailing\\", r"\q", r"\x7b", r"\u{41}"] {
            assert!(super::value(s).is_none(), "{s}");
        }
    }

    #[test]
    fn only_unambiguous_builtin_calls_can_skip_expansion() {
        assert!(direct_calls(r#"use dep::Foo; fn main() { println!("ok"); }"#));
        for head in ["use dep::*;", "use dep::log as println;", "use dep::r#println;",
                     "use dep::{r#vec};", "#[macro_use] extern crate dep;", "macro_rules! println {}"] {
            assert!(!direct_calls(&format!(r#"{head} fn main() {{ println!("ok"); }}"#)), "{head}");
        }
        assert!(!direct_calls(r#"dep::println!("ok");"#));
        assert!(!direct_calls(r#"wrapper! { println!("ok"); }"#));
    }
}

/// Reuse an expansion across one plain builtin message edit in a
/// function that was copied verbatim. Other module items can invoke
/// unrelated macros. Only used when there are no proc macros, spans
/// or generated exports and the expansion context is unchanged.
pub(super) fn splice_print(old: &str, new: &str, expanded: &str, deps: &str) -> Option<String> {
    if old.len() > 256 * 1024 || new.len() > 256 * 1024 || expanded.len() > 512 * 1024 {
        return None;
    }
    let (line, was, now) = edit(old, new)?;
    if !plain(was, now) { return None; }
    let at = print_offset(old, line, expanded, deps)?;
    let mut out = expanded.to_owned();
    out.replace_range(at..at + was.len(), now);
    Some(out)
}

fn plain(was: &str, now: &str) -> bool {
    was.bytes().chain(now.bytes()).all(|c| c.is_ascii_alphanumeric() || b" .,:_-".contains(&c))
}

fn print_offset(old: &str, line: u32, expanded: &str, deps: &str) -> Option<usize> {
    let row = line.checked_sub(1)? as usize;
    let row_text = old.lines().nth(row)?;
    let (name, _) = statement(row_text)?;
    if deps.contains(name) || !direct_calls(expanded) {
        return None;
    }
    // The call must be a direct statement of an unannotated free
    // function. Reject imports, macro definitions and any intervening
    // token tree even if the expansion also happens to print a string.
    let function = |s: &str, pos: usize| -> Option<usize> {
        let mut open = vec![];
        let toks = crate::lexer::tokenize(s.as_bytes());
        let token = |i: usize| &s[toks[i].1..toks[i].2];
        let mut start = None;
        for (i, &(_, a, _)) in toks.iter().enumerate() {
            let word = token(i);
            let prev = if i == 0 { "" } else { token(i - 1) };
            if a == pos {
                let j = *open.first()?;
                if open.len() != 1
                    || token(j) != "{"
                    || word != name
                    || !matches!(prev, ";" | "{" | "}")
                {
                    return None;
                }
                let mut f = j;
                while f != 0 && !matches!(token(f - 1), ";" | "{" | "}") {
                    f -= 1;
                }
                if f + 3 >= j
                    || token(f) != "fn"
                    || toks[f + 1].0 != 0
                    || token(f + 2) != "("
                    || token(j - 1) != ")"
                {
                    return None;
                }
                start = Some(toks[f].1);
            }
            match word.strip_prefix("r#").unwrap_or(word) {
                "macro" | "macro_rules" | "extern" | "use" | "macro_use" | "include" => {
                    return None;
                }
                "{" | "[" | "(" => open.push(i),
                "}" | "]" | ")" => {
                    open.pop()?;
                }
                _ => {}
            }
        }
        if !open.is_empty() {
            return None;
        }
        start
    };
    let offset = old
        .as_bytes()
        .split(|c| *c == b'\n')
        .take(row)
        .map(|s| s.len() + 1)
        .sum::<usize>();
    let pos = offset + row_text.len() - row_text.trim_start().len();
    let a = function(old, pos)?;
    let shifted = expanded.len().checked_sub(old.len() - pos)?;
    let b = function(expanded, shifted)?;
    if old[a..] != expanded[b..] {
        return None;
    }
    Some(shifted + row_text.trim_start().find('"')? + 1)
}

#[cfg(test)]
mod splice_tests {
    use super::splice_print;
    #[test]
    fn a_message_in_an_unchanged_final_function_can_follow_unrelated_macros() {
        let tail = "fn run() {\n    println!(\"before\");\n}\n";
        let raw = format!("choose! {{ fn f() {{}} }}\n{tail}");
        let expanded = format!("fn f() {{}}\n{tail}");
        let edit = |s: &str| s.replace("before", "longer output");
        assert_eq!(
            splice_print(&raw, &edit(&raw), &expanded, "").unwrap(),
            edit(&expanded)
        );
        assert!(splice_print(&raw, &edit(&raw), &expanded, "macro_rules! println {}").is_none());
        for (old, exp) in [
            (
                format!("fn earlier() {{}}\n#[attr]\n{tail}"),
                expanded.clone(),
            ),
            (
                format!("fn earlier() {{}}\nwrapper! {{\n{tail}}}"),
                expanded.clone(),
            ),
            (
                format!("fn earlier() {{}}\nconst S: &str = r#\"\n{tail}\"#;"),
                expanded.clone(),
            ),
            (format!("invoke! {{\n{tail}}}"), expanded.clone()),
            (format!("use other::println;\n{tail}"), expanded.clone()),
            (
                format!("macro_rules! println {{}}\n{raw}"),
                expanded.clone(),
            ),
            (
                raw.clone(),
                format!("macro_rules! println {{}}\n{expanded}"),
            ),
            (raw.clone(), expanded.replace("run", "run2")),
        ] {
            assert!(splice_print(&old, &edit(&old), &exp, "").is_none(), "{old}");
        }
    }
}
