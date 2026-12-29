//! Keep a native executable's code after adding passive documentation.
//! Only compare *expanded* input. Derives and attributes have already had
//! the chance to turn documentation into executable code. Keep the code's
//! internal coordinates and translate those coordinates in its source map.
use crate::build_cache::{Rd, put_uv};
use crate::key::{KeyHasher, text_key};
use crate::srcmap::SrcMap;
use std::fs;
use std::path::Path;

pub(super) const PAD: usize = 128;
const MAX_SRC: usize = 512 * 1024;
const MAX_OBJ: usize = 32 * 1024 * 1024;
const MAGIC: &[u8] = b"zust-docs-3\n";

fn eligible(src: &str, map: &SrcMap) -> bool {
    src.len() <= MAX_SRC
        && !map.volatile
        && map.included_code.is_empty()
        && !map.segs.is_empty()
        && map.included.is_empty()
}

fn segments(map: &SrcMap) -> u128 {
    let mut key = KeyHasher::new();
    key.add(&map.segs);
    key.finish()
}

pub(super) fn save(op: &Path, src: &str, map: &SrcMap, obj: &[u8], table: (usize, usize)) {
    save_at(op, src, map, obj, table, None);
}

pub(super) fn save_at(op: &Path, src: &str, map: &SrcMap, obj: &[u8], table: (usize, usize), gap: Option<(usize, u32)>) {
    if !eligible(src, map) || obj.len() > MAX_OBJ {
        return;
    }
    let mut data = Vec::with_capacity(96);
    data.extend_from_slice(MAGIC);
    data.extend_from_slice(&text_key(obj).to_le_bytes());
    put_uv(&mut data, table.0 as u64);
    put_uv(&mut data, table.1 as u64);
    data.extend_from_slice(&segments(map).to_le_bytes());
    data.extend_from_slice(&text_key(src.as_bytes()).to_le_bytes());
    put_uv(&mut data, src.len() as u64);
    let (segment, line) = gap.unwrap_or_default();
    put_uv(&mut data, segment as u64);
    put_uv(&mut data, line as u64);
    data.extend_from_slice(&text_key(&data).to_le_bytes());
    let _ = crate::fsw::write(op.with_extension("docs"), data);
}

struct Edit {
    // First internal line whose external line increases.
    line: u64,
    // A proc macro can also insert a doc attribute *on* the preceding
    // line. That line is longer from this column onwards.
    attribute: Option<(u64, i64)>,
    // Current byte ranges to remove to recover the earlier expansion.
    cuts: Vec<(usize, usize, usize)>,
    segment: usize,
}

fn doc_text(s: &str) -> bool {
    s.len() <= 1024
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" .,:;()_/-".contains(&b))
}

// Reconstruct exactly the input recorded for this object. Ignore other
// comments and cap the search even in crates generated with many docs.
fn previous(src: &str, size: usize, hash: u128) -> Option<(String, Edit)> {
    if !(4..=1100).contains(&size) {
        return None;
    }
    for (at, marker) in src
        .match_indices("///")
        .chain(src.match_indices("# [doc = \""))
        .take(128)
    {
        let head = &src[..at];
        let mut cuts = Vec::with_capacity(2);
        let mut old = String::with_capacity(src.len() - size);
        let attribute = if marker == "///" {
            let Some(end) = src.get(at..at + size) else {
                continue;
            };
            let Some(body) = end[3..].strip_suffix('\n') else {
                continue;
            };
            if !head.ends_with('\n') || body.starts_with('/') || !doc_text(body) {
                continue;
            }
            cuts.push((at, at + size, 0));
            None
        } else {
            let Some(text) = src.get(at..at + size - 1) else {
                continue;
            };
            let Some(body) = text
                .strip_prefix(marker)
                .and_then(|s| s.strip_suffix("\" ] "))
            else {
                continue;
            };
            if !doc_text(body) {
                continue;
            }
            let start = at + size - 1;
            let Some(end) = src[start..].find("\n\n").map(|i| i + start) else {
                continue;
            };
            if src[start..end].contains('\n') {
                continue;
            }
            let prefix = head.rsplit('\n').next()?;
            if !prefix.is_ascii() {
                continue;
            }
            cuts.push((at, start, 0));
            cuts.push((end, end + 1, 0));
            Some((prefix.len() as u64 + 1, (size - 1) as i64))
        };
        let mut pos = 0;
        for &(lo, hi, _) in &cuts {
            old.push_str(&src[pos..lo]);
            pos = hi;
        }
        old.push_str(&src[pos..]);
        if text_key(old.as_bytes()) != hash {
            continue;
        }
        let line =
            crate::newlines::count(head.as_bytes()) as u64 + 1 + u64::from(attribute.is_some());
        if !passive(&old, at, attribute.is_some()) {
            return None;
        }
        return Some((
            old,
            Edit {
                line,
                attribute,
                cuts,
                segment: 0,
            },
        ));
    }
    None
}

fn passive(old: &str, at: usize, inline: bool) -> bool {
    let declaration = &old[at..];
    let definition = declaration.strip_prefix("pub ").unwrap_or(declaration);
    if !definition.starts_with("struct ") && !definition.starts_with("enum ") {
        return false;
    }

    // The declaration must start at an actual item boundary, outside
    // strings, comments, attribute payloads and macro invocations. Only
    // module braces may surround it. Require the padding newline to
    // follow complete code, never part of a multiline literal.
    let mut stack = Vec::new();
    let mut prev = "";
    let mut module_name = false;
    let mut found = false;
    let mut padding = if inline {
        declaration.find('\n').map(|end| at + end)
    } else {
        None
    };
    let mut last = 0;
    for &(kind, a, b) in crate::lexer::tokenize_shared(old.as_bytes()).iter() {
        if a >= at && !found {
            if a != at
                || !stack.iter().all(|&s| s == "mod")
                || !matches!(prev, "" | "]" | "}" | ";" | "{")
            {
                return false;
            }
            found = true;
        }
        if let Some(end) = padding
            && a >= end
        {
            if last > end
                || !old[last..end].trim().is_empty()
                || !matches!(prev, ";" | "}")
                || !stack.iter().all(|&s| s == "mod")
            {
                return false;
            }
            padding = None;
        }
        let Some(word) = old.get(a..b) else {
            return false;
        };
        if word == "!"
            && matches!(
                prev.strip_prefix("r#").unwrap_or(prev),
                "line" | "column" | "dbg" | "asm" | "include" | "macro_rules"
            )
        {
            return false;
        }
        match word {
            "(" => stack.push(")"),
            "[" => stack.push("]"),
            "{" => stack.push(if module_name { "mod" } else { "}" }),
            "}" if !matches!(stack.pop(), Some("mod" | "}")) => return false,
            ")" | "]" if stack.pop() != Some(word) => return false,
            _ => {}
        }
        last = b;
        module_name = prev == "mod" && kind == 0;
        prev = word;
    }
    found
        && stack.is_empty()
        && padding.is_none()
        && !old.contains("panic_handler")
        && !old.contains("rustdoc")
}

fn relocate(table: &mut [u8], mut edit: Edit, gap: (u64, u64)) -> Option<()> {
    // The retained code may already have one unmapped source line at
    // the beginning of a function. Use its internal row coordinates.
    let mut extend = None;
    if gap.0 > 0 {
        if edit.line == gap.1 || edit.line == gap.1 + 1 { return None; }
        if edit.line > gap.1 {
            edit.line -= 1;
            edit.segment += 1;
        } else if edit.segment + 1 == gap.0 as usize {
            extend = Some(gap.0);
        }
    }
    let mut r = Rd {
        d: table.get(..table.len().checked_sub(PAD)?)?,
        pos: 16,
    };
    let n = r.uv()?;
    if n < 2 || n > 65536 {
        return None;
    }
    // Code still refers to the original lines. The added mapping ends
    // at the next existing segment, so a following module keeps its
    // original file and line. No relocations or section offsets move.
    let mut new = Vec::new();
    put_uv(&mut new, n + 1);
    for i in 0..n {
        let p = r.pos;
        let line = r.uv()?;
        let first = r.uv()?;
        let len = usize::try_from(r.uv()?).ok()?;
        let file = r.pos;
        r.take(len)?;
        if Some(i) == extend {
            put_uv(&mut new, line);
            put_uv(&mut new, first.checked_add(1)?);
            put_uv(&mut new, len as u64);
            new.extend_from_slice(&r.d[file..r.pos]);
        } else {
            new.extend_from_slice(&r.d[p..r.pos]);
        }
        if i == edit.segment as u64 {
            if line >= edit.line {
                return None;
            }
            put_uv(&mut new, edit.line);
            put_uv(&mut new, first.checked_add(edit.line - line + 1)?);
            put_uv(&mut new, len as u64);
            new.extend_from_slice(&r.d[file..r.pos]);
        } else if i > edit.segment as u64 && line <= edit.line {
            return None;
        }
    }
    if edit.segment as u64 >= n {
        return None;
    }
    if let Some((column, shift)) = edit.attribute {
        let n = r.uv()?;
        put_uv(&mut new, n.checked_add(1)?);
        put_uv(&mut new, edit.line - 1);
        put_uv(&mut new, column);
        crate::build_cache::put_sv(&mut new, -shift);
        for _ in 0..n {
            let l = r.uv()?;
            let c = r.uv()?;
            let mut d = r.sv()?;
            if l == edit.line - 1 {
                if c < column {
                    return None;
                }
                d = d.checked_sub(shift)?;
            }
            put_uv(&mut new, l);
            put_uv(&mut new, c);
            crate::build_cache::put_sv(&mut new, d);
        }
    }
    let (a, z) = (r.pos, r.d.len());
    if 16 + new.len() + (z - a) > table.len() {
        return None;
    }
    table.copy_within(a..z, 16 + new.len());
    table[16..16 + new.len()].copy_from_slice(&new);
    Some(())
}

pub(super) fn update(
    op: &Path,
    src: &str,
    map: &SrcMap,
    fp: &str,
    fp2: &str,
    fingerprint: impl FnOnce(&str, &SrcMap) -> String,
) -> Option<()> {
    if !eligible(src, map) || !src.contains("///") && !src.contains("# [doc = \"") {
        return None;
    }
    let path = op.with_extension("docs");
    if fs::metadata(&path).ok()?.len() > 128 || fs::metadata(op).ok()?.len() > MAX_OBJ as u64 {
        return None;
    }
    let data = fs::read(path).ok()?;
    let (bytes, checksum) = data.split_at_checked(data.len().checked_sub(16)?)?;
    if checksum != text_key(bytes).to_le_bytes() {
        return None;
    }
    let mut r = Rd {
        d: bytes.strip_prefix(MAGIC)?,
        pos: 0,
    };
    let obj_key: [u8; 16] = r.take(16)?.try_into().ok()?;
    let offset = usize::try_from(r.uv()?).ok()?;
    let size = usize::try_from(r.uv()?).ok()?;
    let old_segments = u128::from_le_bytes(r.take(16)?.try_into().ok()?);
    let source_key = u128::from_le_bytes(r.take(16)?.try_into().ok()?);
    let len = usize::try_from(r.uv()?).ok()?;
    let gap = (r.uv()?, r.uv()?);
    let (old, mut edit) = previous(src, src.len().checked_sub(len)?, source_key)?;
    // Reconstruct the old segment boundaries and provenance before
    // validating the same precise key used by ordinary incremental builds.
    let mut prior = map.clone();
    edit.segment = prior
        .segs
        .iter()
        .rposition(|s| u64::from(s.0) <= edit.line)?;
    let active = prior.segs[edit.segment].1;
    for (start, file, _) in &mut prior.segs[edit.segment + 1..] {
        if *file == active {
            return None;
        }
        *start = start.checked_sub(1)?;
    }
    if segments(&prior) != old_segments {
        return None;
    }
    if let Some(spans) = super::expansion_contexts(map) {
        prior.macro_spans = Some(spans.rewritten(edit.cuts.iter().copied()));
    }
    if fs::read_to_string(op.with_extension("fp2")).ok()? != fingerprint(&old, &prior) {
        return None;
    }
    let mut obj = fs::read(op).ok()?;
    if text_key(&obj).to_le_bytes() != obj_key {
        return None;
    }
    relocate(obj.get_mut(offset..)?.get_mut(..size)?, edit, gap)?;
    fs::remove_file(op.with_extension("fp2")).ok()?;
    fs::remove_file(op.with_extension("fp")).ok()?;
    crate::fsw::write(op, obj).ok()?;
    crate::fsw::write(op.with_extension("fp2"), fp2).ok()?;
    crate::fsw::write(op.with_extension("fp"), fp).ok()?;
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_the_entire_expansion() {
        fn accepts(old: &str, new: &str) -> bool {
            previous(new, new.len() - old.len(), text_key(old.as_bytes())).is_some()
        }
        let old = "mod nested {\n# [derive (Debug ) ] pub struct Age(u32);\n}\n";
        let new =
            "mod nested {\n# [derive (Debug ) ] # [doc = \" Age\" ] pub struct Age(u32);\n\n}\n";
        assert!(accepts(old, new));
        assert!(!accepts(old, &new.replace("Age(u32)", "Age(i32)")));
        assert!(!accepts(old, &new.replace("doc =", "repr =")));
        assert!(!accepts(old, &new.replace("Age\" ]", "A\" ] #[cfg(test)]")));
        for text in [
            "let x = r#\"\npub struct A;\n\"#;\n",
            "/*\npub struct A;\n*/\n",
            "some_macro! {\npub struct A;\n}\n",
            "r#mod! {\npub struct A;\n}\n",
            "fn x() {\npub struct A;\n}\n",
        ] {
            assert!(
                !accepts(
                    text,
                    &text.replace("pub struct", "/// documentation\npub struct")
                ),
                "{text}"
            );
        }
        let code = "\npub struct A; const S: &str = r#\"part\nend\"#;\n";
        let bad = "\n# [doc = \" text\" ] pub struct A; const S: &str = r#\"part\n\nend\"#;\n";
        assert!(!accepts(code, bad));
    }
}
