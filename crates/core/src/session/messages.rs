//! A plain print statement in a native development build can keep its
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
    if text.is_empty() || text.len() > 56 || text.contains(['{', '}', '\\', '"', '\r']) {
        return None;
    }
    Some((name, text))
}

pub(super) fn candidates(src: &str) -> FxMap<u32, String> {
    src.lines()
        .enumerate()
        .filter_map(|(i, line)| {
            let (_, text) = statement(line)?;
            Some((i as u32 + 1, text.to_string()))
        })
        .collect()
}

fn checksum(record: &[u8], object: &[u8]) -> [u8; 16] {
    let mut h = KeyHasher::new();
    h.add("message-record-2");
    h.add(&crate::key::text_key(record));
    h.add(&crate::key::text_key(object));
    h.finish().to_le_bytes()
}

pub(super) fn save(op: &Path, fp: &str, src: &str, slots: &[(u32, usize)], obj: &[u8]) {
    if slots.is_empty() {
        return;
    }
    let mut b = vec![0; 16];
    b.extend_from_slice(fp.as_bytes());
    b.push(b'\n');
    for (line, offset) in slots {
        b.extend_from_slice(format!("{line},{offset}").as_bytes());
        b.push(b' ');
    }
    b.push(b'\n');
    b.extend_from_slice(src.as_bytes());
    let sum = checksum(&b[16..], obj);
    b[..16].copy_from_slice(&sum);
    let _ = crate::fsw::write(op.with_extension("messages"), b);
}

/// Compare the whole file, including the line endings. Only the bytes
/// between the two quotes of one recorded literal may differ.
fn edit<'a>(old: &'a str, new: &'a str) -> Option<(u32, &'a str, &'a str)> {
    let before = old
        .as_bytes()
        .iter()
        .zip(new.as_bytes())
        .take_while(|(a, b)| a == b)
        .count();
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
    let (line, a, b) = edit(old, src)?;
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
    } else if fingerprint(old) != prior || !direct_calls(src) {
        return None;
    }
    let mut object = std::fs::read(op).ok()?;
    if sum != checksum(record, &object) {
        return None;
    }
    let from = acg::message_data(line, a);
    let to = acg::message_data(line, b);
    let data = object.get_mut(at..)?.get_mut(..from.len())?;
    if data != from {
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
    save(op, fp, src, &slots, &object);
    if let Some(precise) = fp2 {
        crate::fsw::write(op.with_extension("fp2"), precise).ok()?;
    }
    crate::fsw::write(op.with_extension("fp"), fp).ok()
}

#[cfg(test)]
mod tests {
    use super::direct_calls;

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
