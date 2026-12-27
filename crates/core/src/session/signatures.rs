//! A group of generated functions may have the same text up to numeric
//! suffixes on the function name and calls. Cache just the signature, in
//! the process doing the parsing. The full source still drives resolution,
//! type checking, per-item keys, diagnostics and machine code.
use super::{FxMap, ItemKind, R, SrcItem, Summary};
use crate::types::{SigSyn, TySyn};

#[derive(Default)]
pub(super) struct Signatures {
    by_text: FxMap<Vec<u8>, SigSyn>,
    verify: Option<bool>,
}

fn signature(name: &str, mut sig: SigSyn) -> Summary {
    sig.symbol = format!("_x{name}");
    let mut sm = Summary::default();
    sm.fns.push((name.to_owned(), sig));
    sm
}

fn bytes(sm: &Summary) -> Vec<u8> {
    let mut buf = Vec::new();
    sm.encode(&mut buf);
    buf
}

fn numbered(name: &str) -> usize {
    name.bytes().rev().take_while(u8::is_ascii_digit).count()
}

// A byte table checks the ASCII restriction and unsupported punctuation
// in one pass. Reusing machine code has stricter rules than reusing
// only the parser's summary. In either case comments must stay opaque.
pub(super) fn shareable_text<const CODE: bool>(text: &str) -> bool {
    const fn needs_check(code: bool) -> [bool; 256] {
        let mut table = [false; 256];
        let mut i = 0;
        while i < 256 {
            table[i] = match i as u8 {
                0 | b'|' | b'"' | b'\'' | b'!' | b'#' | b'$' | b'/' | 128..=255 => true,
                1 | b'.' | b'&' | b'[' | b']' | b'?' | b'@' | b':' => code,
                _ => false,
            };
            i += 1;
        }
        table
    }
    const SUMMARY: [bool; 256] = needs_check(false);
    const MACHINE_CODE: [bool; 256] = needs_check(true);
    let check = if CODE { &MACHINE_CODE } else { &SUMMARY };
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if check[b as usize] {
            match b {
                b'/' if !matches!(bytes.get(i + 1), Some(b'/' | b'*')) => {}
                b':' if bytes.get(i + 1) != Some(&b':') => {}
                _ => return false,
            }
        }
    }
    true
}

impl Signatures {
    pub(super) fn summarize(&mut self, src: &str, it: &SrcItem) -> Option<R<Summary>> {
        if it.kind != ItemKind::Normal || it.end - it.start > 2048 {
            return None;
        }
        let text = &src[it.start..it.end];
        if !text.starts_with("fn ") {
            return None;
        }
        let &(name_start, name_end) = it.idents.get(1)?;
        let name = &src[name_start as usize..name_end as usize];
        let digits = numbered(name);
        if digits == 0
            || name.starts_with("__")
            || !shareable_text::<false>(text)
        {
            return None;
        }
        let body = it.start + text.find('{')?;
        // Keep the header and all token boundaries intact. Only the digits
        // in identifiers change, so syntax and source offsets are the same.
        let mut key = text.as_bytes().to_vec();
        let end = name_end as usize - it.start;
        key[end - digits..end].fill(0);
        for &(lo, hi) in &it.idents[2..] {
            let (lo, hi) = (lo as usize, hi as usize);
            if lo <= body
                || !src.as_bytes()[hi - 1].is_ascii_digit()
                || !src[hi..it.end].trim_start().starts_with('(')
            {
                continue;
            }
            let word = &src[lo..hi];
            let digits = numbered(word);
            if digits != word.len() && !word.starts_with("__") {
                key[hi - it.start - digits..hi - it.start].fill(0);
            }
        }
        if let Some(old) = self.by_text.get(&key) {
            let sm = signature(name, old.clone());
            let first = self.verify.is_none();
            if *self
                .verify
                .get_or_insert_with(|| std::env::var_os("ZUSTC_VERIFY_TEMPLATES").is_some())
            {
                let parsed = crate::ast_summary::parse_and_summarize(src, it, None).unwrap();
                assert_eq!(bytes(&sm), bytes(&parsed), "{name}");
                if first {
                    eprintln!("verified shared signature for {name}");
                }
            }
            return Some(Ok(sm));
        }
        if self.by_text.len() >= 256 {
            return None;
        }
        let result = crate::ast_summary::parse_and_summarize(src, it, None);
        // Only a bare primitive signature is reusable. Compare with the
        // complete summary to reject any extra facts recorded by the parser.
        if let Ok(sm) = &result
            && let [(written, sig)] = sm.fns.as_slice()
            && written == name
            && sig.generics.is_empty()
            && matches!(sig.ret, TySyn::Prim(_))
            && sig.params.iter().all(|ty| matches!(ty, TySyn::Prim(_)))
            && bytes(sm) == bytes(&signature(name, sig.clone()))
        {
            self.by_text.insert(key, sig.clone());
        }
        Some(result)
    }
}

#[test]
fn shareable_text_checks_each_byte_and_pair() {
    for a in (0..=127).map(char::from).chain(['é', '漢']) {
        for b in (0..=127).map(char::from) {
            let text = format!("{a}{b}");
            let summary = text.is_ascii()
                && !text.contains(['\0', '|', '"', '\'', '!', '#', '$'])
                && !text.contains("//")
                && !text.contains("/*");
            let code = summary
                && !text.contains(['\u{1}', '.', '&', '[', ']', '?', '@'])
                && !text.contains("::");
            assert_eq!(shareable_text::<false>(&text), summary, "{text:?}");
            assert_eq!(shareable_text::<true>(&text), code, "{text:?}");
        }
    }
}
