//! A successful workspace check can survive a consistent rename of a
//! named field. Inspect the actual prepared items and require exactly
//! one declaration, only named, explicit initializers for the same
//! flattened type, and no other uses of either spelling. Retain all the
//! usual preparation, macro verification and syntax diagnostics.
//!
//! The record indexes possible declarations in the previous input. Its
//! offsets are only hints. The key covers the full input, preparation,
//! and context after undoing the candidate spelling change.
use super::{ItemKind, Session, SrcItem};
use crate::key::{Key, KeyHasher, text_key};
use std::path::PathBuf;

const MAGIC: &[u8] = b"zust-check-fields-1\n";
const LIMIT: usize = 256 * 1024;

fn ordinary(s: &str) -> bool {
    // Stay inside the same family of non-reserved, snake-case names.
    (3..=64).contains(&s.len())
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes()
            .all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == b'_')
        && !s.contains("__")
        && !s.ends_with('_')
        && !super::reserved_word(s.as_bytes())
        && !matches!(
            s,
            "async"
                | "await"
                | "dyn"
                | "try"
                | "gen"
                | "union"
                | "safe"
                | "raw"
                | "macro_rules"
                | "default"
                | "auto"
        )
}

fn possible(src: &str, out: &mut Vec<u8>) -> Option<()> {
    let mut record = |pos: usize| -> Option<()> {
        let rest = &src[pos..];
        let n = rest
            .bytes()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
            .count();
        if ordinary(&rest[..n]) && rest[n..].trim_start().starts_with(':') {
            out.extend_from_slice(&u32::try_from(pos).ok()?.to_le_bytes());
            out.push(n as u8);
            out.extend_from_slice(&rest.as_bytes()[..n]);
            if out.len() > LIMIT {
                return None;
            }
        }
        Some(())
    };
    for i in memchr::memmem::find_iter(src.as_bytes(), b"pub ") {
        record(i + 4)?;
    }
    // A struct without generic parameters can have private fields.
    // These offsets are hints only. Verify the role of every occurrence
    // in the actual prepared items before using a previous result.
    for i in memchr::memmem::find_iter(src.as_bytes(), b"struct ") {
        let rest = src[i + 7..].trim_start();
        let rest = rest
            .trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_')
            .trim_start();
        let Some(body) = rest.strip_prefix('{') else {
            continue;
        };
        // Limit the work even on an unterminated struct or on text in
        // comments. A skipped candidate only costs a cache miss.
        let end = body.floor_char_boundary(body.len().min(4096));
        let mut rest = &body[..end];
        while let Some(delim) = memchr::memchr2(b',', b'}', rest.as_bytes()) {
            let field = rest.trim_start();
            record(src.len() - body.len() + (end - field.len()))?;
            if rest.as_bytes()[delim] == b'}' {
                break;
            }
            rest = &rest[delim + 1..];
        }
    }
    Some(())
}

fn rename<'a>(raw: &'a str, mut hints: &'a [u8]) -> Option<(&'a str, &'a str)> {
    while !hints.is_empty() {
        let (head, tail) = hints.split_at_checked(5)?;
        let pos = u32::from_le_bytes(head[..4].try_into().ok()?) as usize;
        let n = head[4] as usize;
        let (name, tail) = tail.split_at_checked(n)?;
        hints = tail;
        let old = std::str::from_utf8(name).ok()?;
        let new = raw.get(pos..)?.get(..n)?;
        if new != old {
            if !ordinary(old) || !ordinary(new) {
                return None;
            }
            return Some((old, new));
        }
    }
    None
}

enum Role<'a> {
    Definition(&'a str),
    Initializer(&'a str),
    Description,
}

/// This check is intentionally narrower than the syntax of a field.
/// The expanded item itself must contain the token: tokens consumed by
/// a macro, field shorthand, patterns and accesses cannot qualify.
fn role<'a>(item: &'a str, pos: usize, name: &str) -> Option<Role<'a>> {
    let b = item.as_bytes();
    let toks = crate::lexer::tokenize(b);
    let word = |i: usize| item.get(toks.get(i)?.1..toks.get(i)?.2);
    let k = toks.partition_point(|&(_, _, e)| e <= pos);
    let &(kind, at, end) = toks.get(k)?;
    let mut stack = vec![];
    for i in 0..k {
        match word(i)? {
            "(" | "[" | "{" => {
                if i > 0 && word(i - 1) == Some("!") {
                    return None;
                }
                stack.push(i)
            }
            ")" | "]" | "}" => {
                stack.pop()?;
            }
            _ => {}
        }
    }
    let open = *stack.last()?;
    if word(open)? != "{" {
        return None;
    }
    if kind == 2 && at < pos && pos + name.len() < end {
        // Derives sometimes emit the list of names as a description.
        // Accept only a plain string returned verbatim from a non-const
        // method returning &'static str. It cannot feed a format! or a
        // type-level expression.
        let literal = word(k)?;
        if !literal.starts_with('"')
            || !literal.ends_with('"')
            || literal.contains('\\')
            || stack.len() != 1
            || k != open + 1
            || k + 2 != toks.len()
            || word(k + 1)? != "}"
            || open != 10
            || word(0)? != "pub"
            || word(1)? != "fn"
            || toks[2].0 != 0
            || word(3)? != "("
            || word(4)? != ")"
            || word(5)? != "-"
            || word(6)? != ">"
            || word(7)? != "&"
            || word(8)? != "static"
            || word(9)? != "str"
            || item[toks[7].2..toks[8].1].trim() != "'"
        {
            return None;
        }
        return Some(Role::Description);
    }
    if kind != 0
        || at != pos
        || word(k)? != name
        || word(k + 1)? != ":"
        || word(k + 2)? == ":"
        || open < 2
        || toks[open - 1].0 != 0
    {
        return None;
    }
    let ty = word(open - 1)?;
    // A comma inside generic arguments or a closure is not a
    // separator between fields. Accept later labels only after simple
    // fields, explicit or shorthand.
    let label = k == open + 1
        || (word(k - 1)? == ","
            && (open + 1..k)
                .all(|i| toks[i].0 == 0 || toks[i].0 == 2 || matches!(word(i), Some("," | ":"))));
    if word(open - 2)? == "struct" && stack.len() == 1 && (label || word(k - 1)? == "pub") {
        return Some(Role::Definition(ty));
    }
    if label && matches!(word(open - 2)?, "(" | "=") && stack.len() > 1 {
        return Some(Role::Initializer(ty));
    }
    None
}

fn fields(src: &str, items: &[SrcItem], name: &str) -> bool {
    let mut ty = None;
    let mut declared = false;
    let mut uses = 0;
    let mut budget = 4 * 1024 * 1024usize;
    for (n, at) in memchr::memmem::find_iter(src.as_bytes(), name.as_bytes()).enumerate() {
        if n >= 64 {
            return false;
        }
        let Some(it) = items.get(items.partition_point(|it| it.end <= at)) else {
            return false;
        };
        if it.start > at || !matches!(it.kind, ItemKind::Normal | ItemKind::ImplMember(_)) {
            return false;
        }
        let Some(text) = src.get(it.start..it.end) else {
            return false;
        };
        if text.len() > budget {
            return false;
        }
        budget -= text.len();
        let owner = match role(text, at - it.start, name) {
            Some(Role::Definition(t)) if !declared => {
                declared = true;
                t
            }
            Some(Role::Initializer(t)) => {
                uses += 1;
                t
            }
            Some(Role::Description) if matches!(it.kind, ItemKind::ImplMember(_)) => continue,
            _ => return false,
        };
        if ty.replace(owner).is_some_and(|old| old != owner) {
            return false;
        }
    }
    declared && uses > 0
}

pub(super) struct Record {
    path: PathBuf,
    data: Option<Vec<u8>>,
    verifying: bool,
}

impl Record {
    pub(super) fn new(path: PathBuf) -> Self {
        Self {
            path,
            data: None,
            verifying: false,
        }
    }
    pub(super) fn finish(self, ok: bool) {
        assert!(
            !self.verifying || ok,
            "internal: field-equivalent check found diagnostics"
        );
        if ok && let Some(bytes) = self.data {
            let _ = crate::fsw::write(self.path, bytes);
        }
    }

    pub(super) fn observe(
        &mut self,
        s: &Session,
        raw: &str,
        src: &str,
        items: &[SrcItem],
        spans: Key,
    ) -> bool {
        self.data = None;
        self.verifying = false;
        if raw.len() > 16 * 1024 * 1024 || src.len() > 32 * 1024 * 1024 {
            return false;
        }
        let mut h = KeyHasher::new();
        h.add(&s.chk_file_key());
        h.add(&s.ctx.map.cfg_err);
        h.add(&s.opts.target.id());
        let c = &s.ctx;
        h.add(&c.deps);
        h.add(&c.externs);
        h.add(&c.env);
        h.add(&c.own_lines);
        h.add(&c.dep_ranges);
        h.add(&c.dep_editions);
        h.add(&c.editable_deps);
        h.add(&c.map.files);
        h.add(&c.map.segs);
        h.add(&c.map.colfix);
        h.add(&c.map.externs);
        h.add(&c.map.crate_aliases);
        h.add(&c.map.macro_spans);
        h.add(&spans);
        let base = h.finish();
        let extras = [
            c.written.as_deref(),
            s.sel.prep.expanded_lint_source.as_deref(),
            s.sel
                .prep
                .module_scope_source
                .as_ref()
                .map(|scope| scope.source.as_str()),
        ];
        let key = |revert: Option<(&str, &str)>| -> Option<Key> {
            let mut h = KeyHasher::new();
            h.add(&base);
            for v in [Some(raw), Some(src)].into_iter().chain(extras) {
                h.add(&v.is_some());
                if let Some(v) = v {
                    let digest = if let Some((old, new)) = revert {
                        if memchr::memmem::find(v.as_bytes(), old.as_bytes()).is_some() {
                            return None;
                        }
                        text_key(v.replace(new, old).as_bytes())
                    } else {
                        text_key(v.as_bytes())
                    };
                    h.add(&digest)
                }
            }
            Some(h.finish())
        };
        let hit = (|| -> Option<()> {
            use std::io::Read;
            let file = std::fs::File::open(&self.path).ok()?;
            let mut bytes =
                Vec::with_capacity(file.metadata().ok()?.len().min(LIMIT as u64) as usize);
            file.take(LIMIT as u64 + 1).read_to_end(&mut bytes).ok()?;
            if bytes.len() > LIMIT {
                return None;
            }
            let (checksum, record) = bytes.strip_prefix(MAGIC)?.split_at_checked(16)?;
            if checksum != text_key(record).to_le_bytes() {
                return None;
            }
            let (head, hints) = record.split_at_checked(16)?;
            let (old, new) = rename(raw, hints)?;
            // A folded or repeated occurrence may have been consumed by a
            // macro, and an old use left in place must never be ignored.
            let find = memchr::memmem::Finder::new(new.as_bytes());
            let count = find.find_iter(raw.as_bytes()).take(65).count();
            if count > 64
                || count != find.find_iter(src.as_bytes()).take(65).count()
                || !fields(src, items, new)
                || head != key(Some((old, new)))?.to_le_bytes()
            {
                return None;
            }
            Some(())
        })()
        .is_some();
        if hit {
            if std::env::var_os("ZUSTC_PROF").is_some() {
                eprintln!("  checked: consistent field rename");
            }
            self.verifying = std::env::var_os("ZUSTC_FIELD_CHECK_VERIFY").is_some();
            if !self.verifying {
                return true;
            }
        }
        let mut out = MAGIC.to_vec();
        let start = MAGIC.len();
        out.extend_from_slice(&[0; 32]);
        if possible(raw, &mut out).is_some() && out.len() > start + 32 {
            out[start + 16..start + 32].copy_from_slice(&key(None).unwrap().to_le_bytes());
            let checksum = text_key(&out[start + 16..]);
            out[start..start + 16].copy_from_slice(&checksum.to_le_bytes());
            self.data = Some(out);
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recognized(text: &str, name: &str) -> bool {
        let items = crate::lexer::split(text).unwrap();
        fields(text, &items, name)
    }
    #[test]
    fn field_change_is_only_a_label_and_explicit_initializers() {
        let a = "pub struct Event { pub sequence: u32, pub tail: i8 }\nfn f() { let x = Event { sequence: 3, tail: 4 }; }";
        assert!(recognized(a, "sequence"));
        assert!(recognized(
            &format!(
                "{a}\nimpl Event {{ pub fn description() -> &'static str {{ \"Event {{ sequence, tail }}\" }} }}"
            ),
            "sequence"
        ));
        assert!(recognized(
            &a.replace("pub sequence", "sequence"),
            "sequence"
        ));
        let later = "struct Step { worker: u8, value: u64 }\nfn f() { let worker = 2; submit(Step { worker, value: 1 }); }";
        assert!(recognized(later, "value"));
        assert!(!recognized(
            &later.replace("worker, value: 1", "worker, value"),
            "value"
        ));
        assert!(!recognized(
            &later.replace("worker, value: 1", "worker: call::<A, value: B>()"),
            "value"
        ));
        assert!(!recognized(
            &later.replace("worker, value: 1", "worker: |a, value: u8| a"),
            "value"
        ));
        for changed in [
            a.replace("sequence: 3", "tail: 0, sequence: 3")
                .replace("Event { tail: 0", "Other { tail: 0"),
            a.replace("sequence: 3", "sequence"),
            a.replace("Event { sequence", "Wrong { sequence"),
            format!("{a}\npub struct Another {{pub sequence: bool}}"),
            format!("{a}\nfn run(x: Event) {{ let _ = x.sequence; }}"),
            format!("{a}\nconst KEY: &str = \"sequence\";"),
            format!(
                "{a}\nimpl Event {{ pub const fn label() -> &'static str {{ \"sequence\" }} }}"
            ),
            format!("{a}\nfn run() {{ some!(Event {{sequence: 4, tail: 5}}); }}"),
            format!("{a}\nfn run() {{ let sequence = 4; }}"),
        ] {
            assert!(!recognized(&changed, "sequence"), "{changed}");
        }
    }

    #[test]
    fn offsets_are_hints_and_names_are_checked() {
        let mut private = vec![];
        let initial = "struct Token { x: u32, column: u32 }";
        possible(initial, &mut private).unwrap();
        let next = initial.replace("column", "offset");
        assert_eq!(rename(&next, &private), Some(("column", "offset")));
        let a = "struct Record { pub balance: u64 }";
        let mut hints = vec![];
        possible(a, &mut hints).unwrap();
        assert_eq!(rename(a, &hints), None);
        assert_eq!(rename("a", &hints), None);
        assert_eq!(rename("struct Record { pub default: u64 }", &hints), None);
        let edited = a.replace("balance", "credits");
        assert_eq!(rename(&edited, &hints), Some(("balance", "credits")));
        for n in 0..hints.len() {
            assert!(rename(&edited, &hints[..n]).is_none());
        }
        for w in [
            "abc_", "unsafe", "become", "async", "try", "gen", "union", "Default", "λate",
            "__local", "_hidden", "123",
        ] {
            assert!(!ordinary(w), "{w}")
        }
    }
}
