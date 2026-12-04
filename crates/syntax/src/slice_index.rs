//! `I::Output` of a type parameter bounded by `std::slice::SliceIndex<X>` is rewritten to `<I as
//! SliceIndex<X>>::Output` (smallvec's `impl<A: Array, I: SliceIndex<[A::Item]>> Index<I> for SmallVec<A> { type
//! Output = I::Output; .. }`). The trait's impls for one index type differ only in its argument (`usize` indexes any
//! `[T]`, giving T), so the shorthand's `Output` is chosen by the bound's argument, which the qualified form keeps.
//! Each replacement keeps the span's original line count.

use crate::lexer::tokenize;

/// The rewritten source (None if there is nothing to rewrite)
pub fn qualify_outputs(src: &str) -> Option<String> {
    qualify_outputs_with_spans(src, None)
}

pub(crate) fn qualify_outputs_with_spans(src: &str, spans: Option<&mut crate::macro_spans::MacroSpans>) -> Option<String> {
    if !src.contains("SliceIndex") {
        return None;
    }
    let s = src.as_bytes();
    let toks = tokenize(s);
    let tok = |k: usize| -> &[u8] { &s[toks[k].1..toks[k].2] };
    let sym = |k: usize, c: u8| k < toks.len() && toks[k].0 == 1 && toks[k].2 == toks[k].1 + 1 && s[toks[k].1] == c;
    let word = |k: usize, w: &[u8]| k < toks.len() && toks[k].0 == 0 && tok(k) == w;
    let mut repl: Vec<(usize, usize, String)> = vec![];
    for k in 0..toks.len() {
        if !word(k, b"SliceIndex") || !sym(k + 1, b'<') {
            continue;
        }
        // (the bound's argument: up to the `>` that closes it)
        let (mut d, mut close) = (0i32, k + 1);
        while close < toks.len() {
            if sym(close, b'<') {
                d += 1;
            } else if sym(close, b'>') && !sym(close - 1, b'-') {
                d -= 1;
                if d == 0 {
                    break;
                }
            } else if sym(close, b';') && d <= 1 || sym(close, b'{') || sym(close, b'}') {
                break;
            }
            close += 1;
        }
        if close >= toks.len() || d != 0 || close <= k + 2 {
            continue;
        }
        let arg = &src[toks[k + 2].1..toks[close - 1].2];
        // (the parameter it bounds: `I: SliceIndex<..>` / `I: core::slice::SliceIndex<..>`, alone or after other
        // bounds, `I: Clone + SliceIndex<..>`)
        let mut p = k;
        while p >= 2 && sym(p - 1, b':') && sym(p - 2, b':') && p >= 3 && toks[p - 3].0 == 0 {
            p -= 3;
        }
        let mut q = p;
        // (earlier bounds of the same parameter, back to its `:`)
        while q >= 1 && !(sym(q - 1, b':') && !(q >= 2 && sym(q - 2, b':')) && !sym(q, b':')) {
            if sym(q - 1, b',') || sym(q - 1, b'{') || sym(q - 1, b'}') || sym(q - 1, b';') || sym(q - 1, b'(') || sym(q - 1, b')') || word(q - 1, b"where") {
                q = 0;
                break;
            }
            q -= 1;
        }
        if q < 2 || toks[q - 2].0 != 0 || !sym(q - 1, b':') {
            continue;
        }
        let param = tok(q - 2);
        if !param.first().is_some_and(u8::is_ascii_uppercase) {
            continue;
        }
        // (the item the bound is of: from its `impl` / `fn` to the end of its body, or its `;`)
        let mut start = q - 2;
        let supported = |i| word(i, b"impl") || word(i, b"fn");
        while start > 0 && !supported(start)
            && ![b"struct".as_slice(), b"enum", b"trait", b"type", b"union", b"mod"].iter().any(|kind| word(start, kind))
        {
            start -= 1;
        }
        if !supported(start) {
            continue;
        }
        let (mut d, mut end) = (0i32, close);
        while end < toks.len() {
            if sym(end, b'{') {
                d += 1;
            } else if sym(end, b'}') {
                d -= 1;
                if d <= 0 {
                    break;
                }
            } else if sym(end, b';') && d == 0 {
                break;
            }
            end += 1;
        }
        let arg = crate::cfg::blank_comments(arg).replace('\n', " ");
        let mut j = start;
        while j + 3 < end.min(toks.len()) {
            // (`I::Output`, not `<I as ..>::Output`, `x::I::Output`, or inside this bound)
            let here = toks[j].0 == 0
                && tok(j) == param
                && sym(j + 1, b':')
                && sym(j + 2, b':')
                && word(j + 3, b"Output")
                && !(j >= 1 && sym(j - 1, b':'))
                && !(j >= q - 2 && j <= close)
                && !sym(j + 4, b':');
            if here && !repl.iter().any(|r| r.0 == toks[j].1) {
                let name = String::from_utf8_lossy(param);
                let (a, b) = (toks[j].1, toks[j + 3].2);
                let mut text = format!("<{name} as SliceIndex<{arg}>>::Output");
                text.extend(src[a..b].chars().filter(|&c| c == '\n'));
                repl.push((a, b, text));
                j += 4;
                continue;
            }
            j += 1;
        }
    }
    if repl.is_empty() {
        return None;
    }
    repl.sort_by_key(|r| r.0);
    let mut out = String::with_capacity(src.len() + repl.len() * 32);
    let mut at = 0;
    let mut edits = Vec::new();
    for (a, b, t) in repl {
        if a < at {
            continue;
        }
        out.push_str(&src[at..a]);
        out.push_str(&t);
        at = b;
        if spans.is_some() {
            edits.push((a, b, t.len()));
        }
    }
    out.push_str(&src[at..]);
    if let Some(spans) = spans {
        spans.rewrite(edits);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::qualify_outputs;

    #[test]
    fn inline_bound_of_an_impl() {
        let src = "impl<A: Array, I: SliceIndex<[A::Item]>> ops::Index<I> for SV<A> {\n    type Output = I::Output;\n    fn index(&self, index: I) -> &I::Output { &(**self)[index] }\n}\nfn other<I: Tr>(x: I) -> I::Output { x.get() }\n";
        let out = qualify_outputs(src).unwrap();
        assert!(out.contains("type Output = <I as SliceIndex<[A::Item]>>::Output;"), "{out}");
        assert!(out.contains("-> &<I as SliceIndex<[A::Item]>>::Output {"), "{out}");
        assert!(out.contains("fn other<I: Tr>(x: I) -> I::Output {"), "{out}");
        assert_eq!(out.lines().count(), src.lines().count());
    }

    #[test]
    fn where_clause_and_path_and_other_bounds() {
        let src = "fn get<T, I>(s: &[T], i: I) -> &I::Output where I: Clone + core::slice::SliceIndex<[T]> { &s[i] }\n";
        let out = qualify_outputs(src).unwrap();
        assert!(out.contains("-> &<I as SliceIndex<[T]>>::Output where"), "{out}");
    }

    #[test]
    fn nothing_to_rewrite() {
        assert!(qualify_outputs("fn f<I: SliceIndex<[u8]>>(i: I) {}").is_none());
        assert!(qualify_outputs("fn f<I: Tr>(i: I) -> I::Output { i.go() }").is_none());
        let q = "fn f<I: SliceIndex<[u8]>>(i: I) -> &'static <I as SliceIndex<[u8]>>::Output { todo!() }";
        assert!(qualify_outputs(q).is_none());
    }

    #[test]
    fn unrelated_items_and_multiline_spans() {
        let unrelated = "fn other<I: Tr>(x: I) -> I::Output { x.get() }\nstruct Holder<I: SliceIndex<[u8]>>(I);";
        assert!(qualify_outputs(unrelated).is_none());

        let src = "fn f<I: SliceIndex<[ // element\n u8\n]>>(i: I) -> I\n::Output { todo!() }\nfn next() {}";
        let out = qualify_outputs(src).unwrap();
        assert!(out.contains(">>::Output\n { todo!() }"), "{out}");
        assert!(out.contains("as SliceIndex<["), "{out}");
        assert_eq!(out.lines().count(), src.lines().count());
    }
}
