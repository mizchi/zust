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
            || !text.is_ascii()
            || text.contains(['\0', '|', '"', '\'', '!', '#', '$'])
            || text.contains("//")
            || text.contains("/*")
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
