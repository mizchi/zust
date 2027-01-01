//! The built-in prelude: in place of core, common types written in the subset this compiler handles.
//! It is appended to the user's source and compiled with it (only what is used is code-generated).

/// The allocator `Box::new` calls (libc's malloc)
pub const BOX_ALLOC: &str = "__exr_malloc";
/// The deallocation function Box's drop calls (libc's free)
pub const BOX_FREE: &str = "__exr_free";
/// drop glue: codegen builds the body of `__exr_drop_in_place::<T>` for each type
pub const DROP_GLUE: &str = "__exr_drop_in_place";

/// The prelude's text (in place of core / alloc, written in Rust). build.rs splits it into items ahead of time
pub const PRELUDE: &str = include_str!(concat!(env!("OUT_DIR"), "/prelude_source.rs.in"));

include!(concat!(env!("OUT_DIR"), "/prelude_items.rs"));

type HashMap<K, V> = crate::fxhash::FxMap<K, V>;
use std::sync::OnceLock;

use crate::lexer::{ItemKind, SrcItem};
pub use crate::prelude_names::STANDARD_ASSOC_TRAITS;
use crate::prelude_names::{ITER_NAMES, OP_TRAITS, method_call_at};

/// A prelude item: SrcItem's fields, the identifiers borrowed from build.rs's table (copying them for every item was
/// most of a small program's prelude setup)
pub(crate) struct PItem {
    pub start: usize,
    pub end: usize,
    pub line: usize,
    pub hash: crate::key::Key,
    pub idents: &'static [(u32, u32)],
    dependencies: &'static [&'static str],
    pub kind: ItemKind,
    owner: Option<&'static str>,
    trait_gate: Option<&'static str>,
    impl_gate: Option<&'static str>,
    drop_impl: bool,
    sequence_equality: bool,
    more_than_name: bool,
    /// iterator_names(), is_cmp_trait() and op_trait_name(): the selection asks for each member of an impl or a trait
    iterator_names: u8,
    cmp_trait: bool,
    op_trait: Option<&'static str>,
}

/// The prelude's items (build.rs split them): (item, the name it defines, whether it is usable only through core::)
fn items() -> &'static [(PItem, Option<&'static str>, bool)] {
    PRELUDE_ITEMS
}

/// Whether a `for` loop iterates a place by value, `for (k, v) in dict {` / `for x in self.items {`: an expression
/// of identifiers and fields only (not a call, a reference, a range or a block), or its clone, `for x in d.clone() {`.
/// By each `{` (a memchr) and the text before it, read backwards: a search for `for ` would read the whole source
fn for_over_place(src: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    for (brace, _) in src.match_indices('{') {
        let before = src[..brace].trim_end();
        let before = before.strip_suffix("()").map(str::trim_end).and_then(|b| b.strip_suffix("clone")).map(str::trim_end)
            .and_then(|b| b.strip_suffix('.')).map_or(before, str::trim_end);
        // (by bytes, a non-ASCII one as part of a word (`café`): the place then starts after an ASCII byte, on a
        // char boundary, also after a comment's `// café`)
        let at = before.bytes().rposition(|c| !(c.is_ascii_alphanumeric() || c == b'_' || c == b'.' || c >= 0x80)).map_or(0, |p| p + 1);
        // (the `in` first: most `{`s open an item or a block, with no `in` before them; and the place's `..` by its
        // bytes, not a substring search for each `{`)
        let pre = before[..at].trim_end();
        let Some(stem) = pre.strip_suffix("in").filter(|_| pre.len() < at) else { continue };
        let place = before[at..].as_bytes();
        if place.first().is_none_or(|&b| b == b'.' || b.is_ascii_digit()) || place.windows(2).any(|w| w == b"..") || stem.ends_with(word) {
            continue;
        }
        let head = &stem[stem.rfind([';', '{', '}']).map_or(0, |p| p + 1)..];
        if head.split(|c: char| !word(c)).any(|w| w == "for") {
            return true;
        }
    }
    false
}

/// What a source writes that makes a `&mut` of a collection it holds
const MUT_REFERENCES: [&str; 9] = ["&mut ", "get_mut", "or_insert", "or_default", "values_mut", "last_mut", "first_mut", "as_mut", "ref mut "];

#[test]
fn iterator_values_and_direct_slice_loops() {
    for code in ["xs.iter();", "consume(xs.iter_mut())", "let it = xs.iter().enumerate();", "xs . iter ( ) . map(f)",
        "let r = (0..n).rev();", "let r = 0..n; for i in r {}", "let mut r = 0..n; for i in &mut r {}", "let r = 0..n; for i in &r {}",
        "let r = 0..n; let c = r.clone().count();", "let r = 'a'..='e'; for c in r {}", "let r = 0..n; let s = r.clone(); for i in s {}",
        "let r = b'a'..=n; for b in r {}", "let r = 'a'..=c; for c in r {}", "let r = c..='z'; for c in r {}",
        "let r = b'0'..=b'9'; for b in r {}", "let r = b'0'..self.end; for b in r {}",
        "let mut r = 0..n; let i = &mut r; i.take(2)", "let mut r = 0..n; f(& mut r);"] {
        assert!(iter_chain(code), "{code}");
    }
    for code in ["let rs = vec![0..2, 3..5];", "let rs = [(0..2), (5..7)];", "let r = if a { 0..3 } else { 5..7 };",
        "let r = match k { 0 => 0..3, _ => 3..n };", "let cs = ['a'..='f', 'x'..='z'];", "let (a, b) = (0..2, 3..5);"] {
        assert!(iter_chain(code), "{code}");
    }
    for code in ["for x in xs.iter() {}", "for (i, x) in xs.iter_mut().enumerate() {}", "let r = (0..n);", "writer();",
        "for i in (0..n).rev() {}", "let r = 0..n; let k = r.clone().len(); let s = r.start;", "let r = 0..n; for i in 0..r.end {}",
        "let t = &v[0..2];", "let t = &s.as_bytes()[1..n];", "let p = P { x: 1, ..base };", "match s { [a, ..] => 1, _ => 0 }",
        "match c { 'a'..='z' | 'A'..='Z' => 1, 0..=9 => 2, _ => 0 }", "let ok = matches!(c, b'0'..=b'9');",
        "let t = f(0..2);", "let t = f(0..2, 3);", "let s = Some(1..3);", "let x = S { r: 0..3 };", "println!(\"{}..{}\", a, b);",
        "let r = 'a'..=c; let k = r.contains(&x);", "let s = \"a..b\"; for c in s.chars() {}"] {
        assert!(!iter_chain(code), "{code}");
    }
}

/// Whether a call that makes an iterator (`.iter()` / `.into_iter()` / `(a..b)`) is followed by a method
/// other than `rev` / `enumerate` / `copied` / `cloned` (which `for` handles directly), as in `v.iter().map(..)`, or
/// one of those is outside a `for` head (`let r = (0..n).rev();`); or a variable bound to a range is used as an
/// iterator (let_range_calls)
fn iter_chain(src: &str) -> bool {
    let b = src.as_bytes();
    let mut found = vec![];
    // (the end of `name ( )` at i: blanks allowed between the tokens, as a macro's expansion writes them,
    // `v  .  iter  ()  .  sum  ()`)
    let empty_call = |i: usize| {
        let skip = |mut j: usize| {
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            j
        };
        let j = skip(i);
        (j < b.len() && b[j] == b'(').then(|| skip(j + 1)).filter(|&j| j < b.len() && b[j] == b')').map(|j| j + 1)
    };
    // All three names contain "iter". Search once per item, including
    // macro expansions with spaces between the method and its arguments.
    for at in memchr::memmem::find_iter(b, b"iter") {
        let end = at + if b[at + 4..].starts_with(b"_mut") { 8 } else { 4 };
        let Some(end) = empty_call(end) else {
            // (a path's call of a collection, `Vec::into_iter(v).fold(..)` (cexpr): its IntoIter by value, which
            // the code generator makes only with the iterators)
            if !b[at + 4..].starts_with(b"_mut") && src[..at].ends_with("into_") && src[..at - 5].trim_end().ends_with("::")
                && src[at + 4..].trim_start().starts_with('(')
            {
                return true;
            }
            continue;
        };
        let mut j = end;
        // Direct loops over slices (including simple adapters) lower to
        // indexing. Other uses need the actual iterator constructor, even
        // a discarded call. Match the method, not the suffix of e.g. writer.
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        let slice_method = src[..at].trim_end().ends_with(['.', ':']);
        if slice_method && !matches!(b.get(j), Some(b'{' | b'.')) {
            return true;
        }
        if b.get(j) == Some(&b'}') || b.get(j) == Some(&b';') && src[..at].ends_with("into_") {
            return true;
        }
        found.push((end, slice_method));
    }
    // (`for x in &mut v.iter()`: the loop's iterator is the reference, std's `impl Iterator for &mut I`, which the
    // code generator has only with the iterators)
    // (an item's, run for each: only one with an iterator made, and by its `&`s (a memchr) with an `in` before them,
    // not by a search for `in ` over it)
    if !found.is_empty() {
        for (amp, _) in src.match_indices('&') {
            let before = src[..amp].trim_end();
            let Some(stem) = before.strip_suffix("in").filter(|_| before.len() < amp) else { continue };
            if stem.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
                continue;
            }
            let head = &src[amp..amp + src[amp..].find(['{', ';']).unwrap_or(src.len() - amp)];
            if found.iter().any(|&(end, _)| end > amp && end <= amp + head.len()) {
                return true;
            }
        }
    }
    // After the `)` of `(a..b).`
    // (each `..` by its first `.` (a memchr) and the byte after it: a substring search, set up for each item, costs
    // more than the item's few `.`s)
    let dots = |from: usize| {
        let mut p = from;
        while let Some(k) = memchr::memchr(b'.', &b[p..]) {
            if b.get(p + k + 1) == Some(&b'.') {
                return Some(p + k - from);
            }
            p += k + 1;
        }
        None
    };
    let mut i = 0;
    let mut ranges = false;
    while let Some(k) = dots(i) {
        ranges = true;
        // (a range that is a value of a list or a branch, `vec![0..2, 3..5]`, `if a { 0..3 } else { 5..7 }`, which a
        // later loop goes over by its next)
        if range_value(b, i + k) {
            return true;
        }
        let mut j = i + k + 2;
        // (`(0..v.len())`: calls inside the range's end are skipped over)
        let mut depth = 0u32;
        while j < b.len() && !matches!(b[j], b';' | b'{' | b'}' | b'\n') {
            match b[j] {
                b'(' => depth += 1,
                b')' if depth == 0 => break,
                b')' => depth -= 1,
                _ => {}
            }
            j += 1;
        }
        if j < b.len() && b[j] == b')' {
            found.push((j + 1, false));
        }
        i += k + 2;
    }
    // (or a method of an iterator called on a variable a `let` binds to a range, `let mut r = 0..n; r.next()`, which no
    // `for` lowers: `for x in r.rev()` too)
    if ranges && let_range_calls(src) {
        return true;
    }
    for (mut j, slice_method) in found {
        // Walk the chain of `.name(..)`
        // (a range's adapter outside a `for` head is a value, `let r = (0..n).rev();`, which no loop lowers)
        let mut adapted = false;
        // (nor does a loop over a range count its turns before another adapter, `(0..n).enumerate().rev()`)
        let mut counted = false;
        loop {
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            if j >= b.len() || b[j] != b'.' {
                if (slice_method || adapted) && b.get(j) != Some(&b'{') {
                    return true;
                }
                break;
            }
            let mut st = j + 1;
            while st < b.len() && b[st].is_ascii_whitespace() {
                st += 1;
            }
            let mut e = st;
            while e < b.len() && (b[e].is_ascii_alphanumeric() || b[e] == b'_') {
                e += 1;
            }
            let name = &src[st..e];
            if !matches!(name, "rev" | "enumerate" | "copied" | "cloned") {
                return !name.is_empty();
            }
            if counted && !slice_method {
                return true;
            }
            counted |= name == "enumerate";
            adapted = true;
            // Skip the argument parentheses
            j = e;
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < b.len() && b[j] == b'(' {
                let mut d = 0;
                while j < b.len() {
                    match b[j] {
                        b'(' => d += 1,
                        b')' => {
                            d -= 1;
                            if d == 0 {
                                j += 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
            }
        }
    }
    false
}

/// Whether the range whose `..` is at dot is a value of a list or a branch: an element of an array or a tuple
/// (`vec![0..2, 3..5]`, `[(0..2), (5..7)]`, `(0..2, 3..5)`), or the value of a block or a match arm (`if a { 0..3 } else { 5..7 }`, `=> 0..3,`). Not a range
/// with no start (`..n`, a struct's `..base`, a slice pattern's `..`), an index (`v[0..2]`), an argument (`f(0..2)`), nor
/// a pattern (`0..=9 =>`)
fn range_value(b: &[u8], dot: usize) -> bool {
    let operand = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'\'' | b'.' | b':');
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    // (the start: back over an operand's bytes, and a call's or an index's brackets)
    let mut s = dot;
    loop {
        while s > 0 && operand(b[s - 1]) {
            s -= 1;
        }
        if s == 0 || !matches!(b[s - 1], b')' | b']') {
            break;
        }
        let mut d = 0u32;
        loop {
            s -= 1;
            match b[s] {
                b')' | b']' => d += 1,
                b'(' | b'[' => d -= 1,
                _ => {}
            }
            if d == 0 {
                break;
            }
            if s == 0 || dot - s > 256 {
                return false;
            }
        }
    }
    if s == dot {
        return false;
    }
    // (the end: on over an operand's bytes and brackets)
    let mut e = dot + 2;
    if b.get(e) == Some(&b'=') {
        e += 1;
    }
    loop {
        while e < b.len() && operand(b[e]) {
            e += 1;
        }
        if e >= b.len() || !matches!(b[e], b'(' | b'[') {
            break;
        }
        let mut d = 0u32;
        loop {
            match b[e] {
                b'(' | b'[' => d += 1,
                b')' | b']' => d -= 1,
                _ => {}
            }
            e += 1;
            if d == 0 {
                break;
            }
            if e >= b.len() || e - dot > 256 {
                return false;
            }
        }
    }
    loop {
        let (pre, post) = (b[..s].trim_ascii_end(), b[e..].trim_ascii_start());
        let (Some(&p), Some(&q)) = (pre.last(), post.first()) else { return false };
        let before = pre[..pre.len() - 1].trim_ascii_end().last().copied();
        return match (p, q) {
            // (out of parentheses that are no call's, `[(0..2), ..]`)
            (b'(', b')') if !before.is_some_and(|c| word(c) || c == b'!') => {
                (s, e) = (pre.len() - 1, b.len() - post.len() + 1);
                continue;
            }
            (b'[', b',' | b']') => !before.is_some_and(|c| word(c) || matches!(c, b')' | b']' | b'>' | b'?')),
            // (a tuple's first, `(0..2, 3..5)`)
            (b'(', b',') => !before.is_some_and(|c| word(c) || c == b'!'),
            (b',', b',' | b']') | (b'{', b'}') => true,
            (b'>', b',' | b'}') => pre.ends_with(b"=>"),
            _ => false,
        };
    }
}

fn entry_key_use(src: &str) -> bool {
    crate::lexer::match_indices_mm(src, "key").any(|(at, name)| {
        let before = src[..at].trim_end();
        let after = &src[at + name.len()..];
        if before.ends_with("::") {
            return after.as_bytes().first().is_none_or(|c| !c.is_ascii_alphanumeric() && *c != b'_');
        }
        let after = after.trim_start();
        after.starts_with('(') || after.starts_with("::<")
            || before.ends_with('.') && (after.starts_with("/*") || after.starts_with("//"))
    })
}

/// Whether the `sum` / `product` (len bytes) at i of src is a method call wanted as an Option or a Result, which
/// std's `impl Sum<Option<U>> for Option<T>` (and Product's, and the Result ones) sum: by its turbofish
/// (`it.sum::<Option<i32>>()`), by its statement (`let x: Option<i32> = it.sum();`), or, as a block's tail, by the
/// text before the block (`fn f() -> Option<i32> { it.sum() }`). Most sums are of numbers, in programs with Options
/// elsewhere: those take none of the helpers
fn sum_into_option_at(src: &str, i: usize, len: usize) -> bool {
    let b = src.as_bytes();
    if i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_') || !src[..i].trim_end().ends_with('.') {
        return false;
    }
    // (a statement's few bytes: their O and R looked at, not a searcher built for each)
    let typed = |s: &[u8]| memchr::memchr2_iter(b'O', b'R', s).any(|k| s[k..].starts_with(b"Option") || s[k..].starts_with(b"Result"));
    let rest = src[i + len..].trim_start();
    if let Some(t) = rest.strip_prefix("::") {
        return t.trim_start().strip_prefix('<').is_some_and(|t| {
            let t = t.trim_start();
            t.starts_with("Option") || t.starts_with("Result")
        });
    }
    if !rest.starts_with('(') {
        return false;
    }
    // (back to the statement's start, over the brackets the call's receiver closes: a `;`, or a brace outside them)
    let lim = i.saturating_sub(1024);
    let (mut depth, mut j, mut open) = (0usize, i, None);
    while j > lim {
        j -= 1;
        match b[j] {
            b')' | b']' | b'}' if depth > 0 || b[j] != b'}' => depth += 1,
            b'(' | b'[' | b'{' if depth > 0 => depth -= 1,
            b'{' => {
                open = Some(j);
                break;
            }
            b';' | b'}' if depth == 0 => break,
            _ => {}
        }
    }
    if typed(&b[j..i]) {
        return true;
    }
    // (a `return it.sum();`, or `r = it.sum();` into a `let r;` declared before it: by the signature of the fn it is
    // in, the text from its `fn` to its body's `{`)
    let stmt = src[j..i].trim_start_matches([';', '{', '}']).trim_start();
    let assigned = stmt.split_once('=').is_some_and(|(name, rest)| {
        !rest.starts_with('=') && !name.trim().is_empty() && name.trim().bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
    });
    if (stmt.starts_with("return") || assigned)
        && let Some(f) = src[..j].rfind("fn ")
        && let Some(e) = src[f..j].find('{')
        && typed(&b[f..f + e])
    {
        return true;
    }
    // (a block's tail: the call's `)` then the block's `}`)
    let p = src.len() - rest.len();
    let (mut depth, mut q, mut closed) = (0usize, p, false);
    while q < b.len() && q < p + 1024 {
        match b[q] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    closed = true;
                    break;
                }
            }
            _ => {}
        }
        q += 1;
    }
    if !closed || !src[q + 1..].trim_start().starts_with('}') {
        return false;
    }
    // (the block's `{`: back over the statements before the tail)
    let open = open.or_else(|| {
        let mut depth = usize::from(b[j] == b'}');
        while j > lim {
            j -= 1;
            match b[j] {
                b')' | b']' | b'}' => depth += 1,
                b'(' | b'[' | b'{' if depth > 0 => depth -= 1,
                b'{' => return Some(j),
                _ => {}
            }
        }
        None
    });
    open.is_some_and(|o| typed(&b[o.saturating_sub(120)..o]))
}

/// Whether the `Box` at i of src starts a `Box<[`, with any spacing (`Box< [u8]>`, a macro expansion's `Box < [u8] >`)
fn boxed_slice_at(src: &str, i: usize) -> bool {
    let b = src.as_bytes();
    if i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_') {
        return false;
    }
    src[i + 3..].trim_start().strip_prefix('<').is_some_and(|rest| rest.trim_start().starts_with('['))
}

/// Whether the `::from(` at i is that of one of std's collections, of a name or a field: `BTreeSet::from(xs)`
fn collection_from_name_at(src: &str, i: usize) -> bool {
    // (`HashMap::<_, _>::from(a)` too)
    let owner = if src[..i].ends_with('>') { src[..i].rfind("::<").map_or("", |k| &src[..k]) } else { &src[..i] };
    ["HashMap", "HashSet", "BTreeMap", "BTreeSet", "VecDeque", "BinaryHeap", "LinkedList"].iter().any(|name| owner.ends_with(name))
        && src[i + "::from(".len()..].trim_start().starts_with(|c: char| c.is_alphabetic() || c == '_')
}

/// Whether the `extend` at i is a call whose argument may be a `&mut` of a collection: `v.extend(&mut w)`,
/// `v.extend(m.get_mut(&k).unwrap())`, or a name or a field, `v.extend(more)`
fn extended_by_mut_at(src: &str, i: usize) -> bool {
    let Some(argument) = src[i + "extend".len()..].trim_start().strip_prefix('(') else { return false };
    let mut depth = 0usize;
    let end = argument.bytes().position(|c| match c {
        b'(' | b'[' | b'{' => {
            depth += 1;
            false
        }
        b')' | b']' | b'}' if depth > 0 => {
            depth -= 1;
            false
        }
        b')' => true,
        _ => false,
    });
    let argument = argument[..end.unwrap_or(argument.len())].trim_end();
    argument.contains("mut") || argument.ends_with(|c: char| c.is_alphanumeric() || c == '_')
}

/// Whether the `split` at i is a `.split(..)` that may take a separator that is not a char: `s.split("ab")`, and so
/// in a macro's expansion, whose tokens are spaced (`part0 . split ("[{" )`, tracing-subscriber's directives in a
/// `feature! { .. }`)
fn split_by_str_at(src: &str, i: usize) -> bool {
    let b = src.as_bytes();
    if i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_') || !src[..i].trim_end().ends_with('.') {
        return false;
    }
    let after = &src[i + "split".len()..];
    if after.as_bytes().first().is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') {
        return false;
    }
    after.trim_start().strip_prefix('(').is_some_and(|arg| !arg.trim_start().starts_with('\''))
}

/// Whether the `name` at i is a method call `.name(..)` whose argument is not a char or a closure: `s.matches("ab")`,
/// `s.split_terminator(", ")` (with `chars` false, any argument: `s.matches('a')` too)
fn str_method_call_at(src: &str, i: usize, name: &str, chars: bool) -> bool {
    let b = src.as_bytes();
    if i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_') || !src[..i].trim_end().ends_with('.') {
        return false;
    }
    let after = &src[i + name.len()..];
    if after.as_bytes().first().is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') {
        return false;
    }
    skip_trivia(after).strip_prefix('(').is_some_and(|arg| !chars || !skip_trivia(arg).starts_with(['\'', '|']))
}

/// s past its leading whitespace and comments (`/* .. */`, nested, and `// ..`)
fn skip_trivia(mut s: &str) -> &str {
    loop {
        s = s.trim_start();
        if let Some(rest) = s.strip_prefix("//") {
            s = rest.find('\n').map_or("", |n| &rest[n..]);
        } else if let Some(mut rest) = s.strip_prefix("/*") {
            let mut depth = 1;
            while depth > 0 {
                let Some(close) = rest.find("*/") else { return "" };
                match rest.find("/*") {
                    Some(open) if open < close => {
                        depth += 1;
                        rest = &rest[open + 2..];
                    }
                    _ => {
                        depth -= 1;
                        rest = &rest[close + 2..];
                    }
                }
            }
            s = rest;
        } else {
            return s;
        }
    }
}

#[cfg(test)]
fn may_split_by_str(src: &str) -> bool {
    crate::lexer::match_indices_mm(src, "split").any(|(i, _)| split_by_str_at(src, i))
}

/// Whether an argument to a text method could be a collection of characters.
fn may_use_char_set(src: &str, method: &str) -> bool {
    may_use_char_set_by(src, method, true)
}

/// As may_use_char_set; without `by_ref`, not where the argument is a reference other than of an array or a number
/// (`xs.contains(&3)` / `v.iter().find(&x)` of a slice or an iterator, which `find` and `contains` share with `str`)
fn may_use_char_set_by(src: &str, method: &str, by_ref: bool) -> bool {
    let (mut char_names, mut own_consts) = (None, None);
    let place = pattern_place(method);
    crate::lexer::match_indices_mm(src, method).any(|(i, name)| {
        (i == 0 || !matches!(src.as_bytes()[i - 1], b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' | b'_'))
            && char_set_call_at(src, &src[i + name.len()..], by_ref, place, &mut char_names, &mut own_consts)
    })
}

/// Where a str method's pattern is among its arguments: whether it is the second (`s.splitn(2, [':', ' '])`), and
/// whether more follow it (`s.replace([':', ' '], "_")`: not `cell.replace(v)`, `Option::replace`'s)
fn pattern_place(method: &str) -> (bool, bool) {
    (matches!(method, "splitn" | "rsplitn"), matches!(method, "replace" | "replacen"))
}

/// A call's arguments past its first one (`2, [':', ' '])` → ` [':', ' '])`): None where the call ends first; past
/// the first one's nested brackets and its string and char literals (`splitn(f(1, 2), ..)`, `splitn(",".len(), ..)`)
fn past_first_arg(args: &str) -> Option<&str> {
    let b = args.as_bytes();
    let (mut depth, mut q) = (0usize, 0);
    while q < b.len() {
        match b[q] {
            b'"' => {
                q += 1;
                while q < b.len() && b[q] != b'"' {
                    q += if b[q] == b'\\' { 2 } else { 1 };
                }
            }
            // (a char literal, `','` / `'\''`, to its closing quote, past the escaped char; a lifetime's `'` has no
            // closing quote after its char)
            b'\'' if b.get(q + 1) == Some(&b'\\') => {
                q += 3;
                while q < b.len() && b[q] != b'\'' {
                    q += 1;
                }
            }
            b'\'' if b.get(q + 2) == Some(&b'\'') => q += 2,
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
            }
            b',' if depth == 0 => return Some(&args[q + 1..]),
            _ => {}
        }
        q += 1;
    }
    None
}

/// The names the source declares `name: ty` (`stop: char`), ty a word
fn names_declared_as<'a>(src: &'a str, ty: &str) -> Vec<&'a str> {
    let is_ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    crate::lexer::match_indices_mm(src, ty)
        .filter_map(|(j, _)| {
            if src.as_bytes().get(j + ty.len()).is_some_and(|&c| is_ident(c)) {
                return None;
            }
            let before = src[..j].trim_end().strip_suffix(':')?;
            if before.ends_with(':') {
                return None;
            }
            let before = before.trim_end();
            let start = before.len() - before.bytes().rev().take_while(|&c| is_ident(c)).count();
            (start < before.len()).then(|| &before[start..])
        })
        .collect()
}

/// Whether the call whose method's name ends where `after` starts may take a set of chars (as may_use_char_set_by);
/// char_names / own_consts: the source's `name: char` (with whether it is only ever a `char`, once asked) and
/// `const Name: Type` (made the first time an argument needs them)
fn char_set_call<'a>(src: &'a str, after: &'a str, by_ref: bool, char_names: &mut Option<Vec<(&'a str, Option<bool>)>>, own_consts: &mut Option<Vec<(&'a str, &'a str)>>) -> bool {
    char_set_call_at(src, after, by_ref, (false, false), char_names, own_consts)
}

/// As char_set_call, of the pattern at the place pattern_place gives (splitn's second argument)
fn char_set_call_at<'a>(src: &'a str, after: &'a str, by_ref: bool, (second, more): (bool, bool), char_names: &mut Option<Vec<(&'a str, Option<bool>)>>, own_consts: &mut Option<Vec<(&'a str, &'a str)>>) -> bool {
    let is_ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let after = after.trim_start();
    let Some(arg) = after.strip_prefix('(').map(str::trim_start) else {
        return after.starts_with("::") || after.starts_with("/*") || after.starts_with("//");
    };
    let arg = if second {
        match past_first_arg(arg) {
            Some(rest) => rest.trim_start(),
            None => return false,
        }
    } else {
        arg
    };
    if more && past_first_arg(arg).is_none() {
        return false;
    }
    // (an argument ends at the call's `)` or, the pattern of a method with more, at a `,`: `s.replace(x, "y")`)
    let ends = |rest: &str| rest.trim_start().starts_with([')', ',']);
    if arg.starts_with('|') {
        return false;
    }
    // (a whole-slice borrow of a name is a set too, `s.trim_matches(&ends[..])`)
    let sliced = |rest: &str| {
        let rest = rest.trim_start();
        let n = rest.bytes().take_while(|&c| is_ident(c)).count();
        n > 0 && rest[n..].trim_start().strip_prefix("[..]").is_some_and(ends)
    };
    if !by_ref && (arg.strip_prefix('&').is_some_and(|rest| !rest.trim_start().starts_with('[') && !sliced(rest)) || arg.starts_with(|c: char| c.is_ascii_digit())) {
        return false;
    }
    // (nor a macro's fragment (`self.contains($name::$flag)` of a bitflags-like macro), nor a name the source
    // declares a `char` (`rest.find(stop)` with `stop: char`))
    if !by_ref && arg.starts_with('$') {
        return false;
    }
    let ident_len = arg.bytes().take_while(|&c| is_ident(c)).count();
    // (nor an associated const of its own type, `self.contains(Perm::Read)` with `const Read: Perm` (a flag set))
    if !by_ref && ident_len > 0 && let Some(rest) = arg[ident_len..].trim_start().strip_prefix("::").map(str::trim_start) {
        let member_len = rest.bytes().take_while(|&c| is_ident(c)).count();
        let (owner, member) = (&arg[..ident_len], &rest[..member_len]);
        if member_len > 0 && ends(&rest[member_len..]) {
            let consts = own_consts.get_or_insert_with(|| {
                crate::lexer::match_indices_mm(src, "const")
                    .filter(|&(j, _)| j == 0 || !is_ident(src.as_bytes()[j - 1]))
                    .filter_map(|(j, _)| {
                        let decl = src[j + 5..].trim_start();
                        let name_len = decl.bytes().take_while(|&c| is_ident(c)).count();
                        let ty = decl[name_len..].trim_start().strip_prefix(':')?.trim_start();
                        let ty_len = ty.bytes().take_while(|&c| is_ident(c)).count();
                        (name_len > 0 && ty_len > 0).then(|| (&decl[..name_len], &ty[..ty_len]))
                    })
                    .collect()
            });
            if consts.iter().any(|&(n, t)| n == member && t == owner) {
                return false;
            }
        }
    }
    if !by_ref && ident_len > 0 && ends(&arg[ident_len..]) {
        let ident = &arg[..ident_len];
        // (declared a `char` and never with another type: the other declarations are looked for only then, once a name)
        let names = char_names.get_or_insert_with(|| names_declared_as(src, "char").into_iter().map(|n| (n, None)).collect());
        if let Some(k) = names.iter().position(|&(n, _)| n == ident) {
            let only_char = *names[k].1.get_or_insert_with(|| {
                !crate::lexer::match_indices_mm(src, ident).any(|(j, _)| {
                    (j == 0 || !is_ident(src.as_bytes()[j - 1]))
                        && src[j + ident_len..].trim_start().strip_prefix(':').is_some_and(|t| {
                            let t = t.trim_start();
                            !t.starts_with(':') && !t.strip_prefix("char").is_some_and(|r| !r.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
                        })
                })
            });
            if only_char {
                return false;
            }
        }
    }
    if let Some(&quote @ (b'\'' | b'"')) = arg.as_bytes().first() {
        let mut end = 1;
        while let Some(&byte) = arg.as_bytes().get(end) {
            if byte == quote {
                return !ends(&arg[end + 1..]);
            }
            end += if byte == b'\\' { 2 } else { 1 };
        }
    }
    true
}

#[cfg(test)]
#[test]
fn whole_slice_borrows_of_a_name_are_char_sets() {
    let src = "fn f(s: &str, ends: [char; 2], x: u8) { s.trim_matches(&ends[..]); xs.contains(&x); }";
    assert!(char_set_call(src, "(&ends[..])", false, &mut None, &mut None));
    assert!(char_set_call(src, "( & ends [..] )", false, &mut None, &mut None));
    assert!(!char_set_call(src, "(&x)", false, &mut None, &mut None));
    assert!(!char_set_call(src, "(&ends[1..])", false, &mut None, &mut None));
}

#[cfg(test)]
#[test]
fn str_separators_are_seen_in_spaced_expansions() {
    assert!(may_split_by_str(r#"fn f(s: &str) { s.split("ab"); }"#));
    assert!(may_split_by_str(r#"part0 . split ("[{" )"#));
    assert!(!may_split_by_str("fn f(s: &str) { s.split(','); s  .  split  (  '='  ) ; s.split_at(1); split(x); }"));
}

/// A `#![no_std]` crate that uses alloc compares a Vec with a slice as std does (serde without its `std` feature)
#[cfg(test)]
#[test]
fn no_std_crates_with_alloc_compare_vecs_and_slices() {
    let src = "#![no_std]\npub use alloc :: vec :: Vec ;\npub fn f(v: Vec<u8>, s: &str) -> bool { v == s.as_bytes() || v[0] == 1 }\n";
    let items = crate::lexer::split(src).unwrap();
    assert!(select(src, &items).contains("PartialEq<&[U]> for Vec<T>"));
}

/// A path spaced by one space, `env :: var` (tracing-subscriber's `feature! { .. }` bodies), selects as `env::var` does
#[cfg(test)]
#[test]
fn paths_spaced_by_one_space_select_their_items() {
    let src = r#"fn f() -> bool { env :: var ("NO_COLOR" ) . is_ok () }"#;
    let items = crate::lexer::split(src).unwrap();
    assert!(select(src, &items).contains("__exr_env_var"));
}

#[cfg(test)]
#[test]
fn escaped_pattern_literals_skip_character_collection_helpers() {
    let literals = r#"fn f(s: &str) { s.starts_with('\n'); s.ends_with("a\"b"); }"#;
    let items = crate::lexer::split(literals).unwrap();
    let selected = select(literals, &items);
    assert!(!selected.contains("fn __exr_str_starts_with_chars"));
    assert!(!selected.contains("fn __exr_str_ends_with_chars"));

    let collection = r#"fn f(s: &str) { s.starts_with(['\'']); s.ends_with(&['\n']); }"#;
    let items = crate::lexer::split(collection).unwrap();
    let selected = select(collection, &items);
    assert!(selected.contains("fn __exr_str_starts_with_chars"));
    assert!(selected.contains("fn __exr_str_ends_with_chars"));
}

/// The char set helpers of the methods whose pattern is their second argument, or has more after it: for a set only
/// (`s.splitn(2, [':', ' '])`, `s.replace(['\n', '\r'], " ")`), not for a char or a str, nor a Cell's `replace(v)`
#[cfg(test)]
#[test]
fn char_set_patterns_among_more_arguments() {
    let helpers = ["splitn_chars", "rsplitn_chars", "replace_chars", "replacen_chars", "split_once_chars", "rsplit_once_chars", "rsplit_chars", "split_terminator_chars"];
    let sets = r#"fn f(s: &str) { s.splitn(2, [':', ' ']); s.rsplitn(2, &[','][..]); s.replace(['\n', '\r'], " "); s.replacen(&['a'], "", 1);
        s.split_once(['>', ',']); s.rsplit_once([':']); s.rsplit([':', ' ']); s.split_terminator([';']); }"#;
    let selected = select(sets, &crate::lexer::split(sets).unwrap());
    for helper in helpers {
        assert!(selected.contains(&format!("fn __exr_str_{helper}")), "{helper}");
    }
    let others = r#"fn f(s: &str, c: &std::cell::Cell<u8>, v: u8) { s.splitn(2, ':'); s.rsplitn(g(1, [2]), "ab"); s.replace(':', "_");
        s.replacen("a", "b", 1); c.replace(v); s.split_once(','); s.rsplit_once("::"); s.rsplit('/'); s.split_terminator('\n'); }"#;
    let selected = select(others, &crate::lexer::split(others).unwrap());
    for helper in helpers {
        assert!(!selected.contains(&format!("fn __exr_str_{helper}")), "{helper}");
    }
    assert!(past_first_arg(r#"2, [':', ' '])"#) == Some(r#" [':', ' '])"#));
    assert!(past_first_arg(r#"f(1, 2), x)"#) == Some(" x)"));
    assert!(past_first_arg(r#"",".len(), x)"#) == Some(" x)"));
    assert!(past_first_arg(r#"'\'', x)"#) == Some(" x)"));
    assert!(past_first_arg("v)").is_none());
}

/// The iterator traits a header names: bit 0, the Iterator trait or an Iterator impl (or IntoIter's Drop); bit 1, an
/// impl that names DoubleEndedIterator; bit 2, one that names ExactSizeIterator (bit 0's "Iterator" is neither)
fn iterator_names(h: usize) -> u8 {
    items()[h].0.iterator_names
}

/// Whether h is the header of the Iterator trait or an Iterator impl (or IntoIter's Drop)
fn is_iterator_trait(h: usize) -> bool {
    iterator_names(h) & 1 != 0
}

/// The prelude iterator methods with vtable entries. Keep these declarations
/// when either side of a crate boundary can build or use an iterator object.
pub const ITERATOR_VTABLE_METHODS: &[(&str, &[&str])] = &[
    ("Iterator", &["next", "size_hint", "nth", "__flat_prep", "__flat_next"]),
    ("DoubleEndedIterator", &["next_back"]),
    ("ExactSizeIterator", &["len"]),
    ("FusedIterator", &["__fused_mark"]),
];

fn mentions_iterator_object(scan: &PreludeScan<'_>, items: &[SrcItem]) -> bool {
    // Items are in source order. Search the text once and inspect only items
    // that contain an iterator trait name or a name containing "Iterator".
    let source = scan.src;
    let mut previous = None;
    scan.any_text_match("Iterator", |at| {
        let Some(index) = items.partition_point(|item| item.start <= at).checked_sub(1) else { return false };
        if previous == Some(index) || at >= items[index].end {
            return false;
        }
        previous = Some(index);
        let item = &items[index];
        let mut iterator = false;
        let mut object = matches!(item.kind, ItemKind::TraitHeader);
        for &(start, end) in &item.idents {
            let name = &source[start as usize..end as usize];
            if !iterator && name.ends_with("Iterator") {
                let name = name.strip_prefix("__p_").unwrap_or(name);
                iterator = ITERATOR_VTABLE_METHODS.iter().any(|&(trait_name, _)| trait_name == name);
            }
            // A supertrait, alias, or import can name the trait separately from `dyn`.
            object |= matches!(name, "dyn" | "type" | "use");
            if iterator && object {
                return true;
            }
        }
        false
    })
}

/// Deprecated str trims are aliases of the directional string methods.
pub fn str_method_name(name: &str) -> &str {
    match name {
        "trim_left" => "trim_start",
        "trim_right" => "trim_end",
        "trim_left_matches" => "trim_start_matches",
        "trim_right_matches" => "trim_end_matches",
        _ => name,
    }
}

/// The exact helper for a str method. A probe must not pick the alternate
/// closure or character overload by its shorter suffix.
pub fn str_helper(method: &str) -> Option<&'static str> {
    let suffix = str_method_name(method);
    let key = suffix.strip_suffix("_fn").or_else(|| suffix.strip_suffix("_char")).unwrap_or(suffix);
    helpers_of_method(key)?.iter().copied().find(|s| s.strip_prefix("__exr_str_") == Some(suffix))
}

/// The `__exr_str_<m>` / `__exr_char_<m>` helpers of the method name m (build.rs has them by m's first letter)
fn helpers_of_method(m: &str) -> Option<&'static [&'static str]> {
    let of_letter = PRELUDE_HELPERS.get(usize::from(m.as_bytes().first()?.checked_sub(b'a')?))?;
    of_letter.iter().find(|(name, _)| *name == m).map(|&(_, helpers)| helpers)
}

/// Whether the item's inclusion can depend on more than its name.
fn by_more_than_name(i: usize) -> bool {
    items()[i].0.more_than_name
}

/// Whether h heads an `impl Drop for ..`.
fn is_drop_impl(h: usize) -> bool {
    items()[h].0.drop_impl
}

fn is_cmp_trait(h: usize) -> bool {
    items()[h].0.cmp_trait
}

/// std's iterator types (by a path's last two segments) that ast_types reads as one of the prelude's, and the
/// prelude's names that brings
const STD_ITER_TYPE_PATHS: &[(&str, &[&str])] = &[
    ("str::SplitWhitespace", &["Split"]),
    ("str::SplitAsciiWhitespace", &["Split"]),
    ("str::Lines", &["Split"]),
    ("str::Matches", &["Matches", "MatchIndices"]),
    ("str::MatchIndices", &["MatchIndices", "__MatchIndicesFn"]),
    ("str::SplitTerminator", &["SplitTerminator", "__SplitTerminatorStr"]),
    ("str::SplitInclusive", &["__SplitInclusiveStr"]),
    ("str::SplitN", &["SplitNStr"]),
    ("str::RSplitN", &["__RSplitNStr"]),
    ("str::RSplit", &["RSplitStr"]),
    ("str::EscapeUnicode", &["IntoIter"]),
    ("str::RMatches", &["IntoIter"]),
    ("str::RMatchIndices", &["IntoIter"]),
    ("str::RSplitTerminator", &["IntoIter"]),
    ("slice::RSplit", &["__SliceRSplit", "IntoIter"]),
    ("slice::SplitMut", &["__SliceSplitMut"]),
    ("slice::SplitN", &["SliceSplitN", "IntoIter"]),
    ("slice::SplitInclusive", &["__SliceSplitInclusive", "IntoIter"]),
    ("slice::ChunkBy", &["IntoIter"]),
    ("binary_heap::Drain", &["IntoIter"]),
    ("_set::Union", &["IntoIter"]),
    ("_set::SymmetricDifference", &["IntoIter"]),
    ("_set::Intersection", &["IntoIter"]),
    ("_set::Difference", &["IntoIter"]),
    ("env::SplitPaths", &["IntoIter", "PathBuf"]),
];

/// The trait's name, when h declares an operator trait
fn op_trait_name(h: usize) -> Option<&'static str> {
    items()[h].0.op_trait
}

/// A use of the trait in a bound, such as `T: Add`, `Clone + core::ops::Not` or `impl Neg`.
fn names_operator_bound(src: &str, items: &[SrcItem], name: &str) -> bool {
    let ident_char = |c: char| c.is_alphanumeric() || c == '_' || c == '#';
    items.iter().any(|item| {
        item.idents.iter().any(|&(start, end)| {
            let start = start as usize;
            if src.get(start..end as usize) != Some(name) {
                return false;
            }
            let Some(mut before) = src.get(item.start..start).map(str::trim_end) else { return false };
            while let Some(path) = before.strip_suffix("::") {
                before = path.trim_end().trim_end_matches(ident_char).trim_end();
            }
            before.ends_with([':', '+']) || before.strip_suffix("impl").is_some_and(|prefix| !prefix.ends_with(ident_char))
        })
    })
}

/// The name required before selecting a prelude trait declaration.
fn gated_trait(h: usize) -> Option<&'static str> {
    items()[h].0.trait_gate
}

/// The name required before selecting a prelude trait impl.
fn gated_impl(h: usize) -> Option<&'static str> {
    items()[h].0.impl_gate
}

/// Names (last segment) of the traits the user impls by hand (`impl Ord for S` / `impl<T> Add for W<T>`)
fn user_impl_traits(src: &str) -> Vec<&str> {
    let mut out = vec![];
    let b = src.as_bytes();
    for k in memchr::memmem::find_iter(b, b"impl") {
        let mut j = k + 4;
        let skip_ws = |j: &mut usize| {
            while *j < b.len() && b[*j].is_ascii_whitespace() {
                *j += 1;
            }
        };
        skip_ws(&mut j);
        if j < b.len() && b[j] == b'<' {
            let mut depth = 0;
            while j < b.len() {
                match b[j] {
                    b'<' => depth += 1,
                    // (a Fn bound's `->` closes nothing: `impl<T, F: Fn() -> T> Deref for G<T, F>`)
                    b'>' if j > 0 && b[j - 1] == b'-' => {}
                    b'>' => {
                        depth -= 1;
                        if depth == 0 {
                            j += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            skip_ws(&mut j);
        }
        // Macro expansion can put spaces around a path's `::` separators.
        if b[j..].starts_with(b"::") {
            j += 2;
        }
        let name = loop {
            skip_ws(&mut j);
            let start = j;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
                j += 1;
            }
            let segment = &src[start..j];
            skip_ws(&mut j);
            if !b[j..].starts_with(b"::") || segment.is_empty() {
                break segment;
            }
            j += 2;
        };
        // (skip the type arguments of `impl Mul<i32> for V`; a macro's expansion spaces them out, `Mul  < i32 > for V`)
        if j < b.len() && b[j] == b'<' {
            let mut depth = 0;
            while j < b.len() {
                match b[j] {
                    b'<' => depth += 1,
                    b'>' if j > 0 && b[j - 1] == b'-' => {}
                    b'>' => {
                        depth -= 1;
                        if depth == 0 {
                            j += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
        }
        skip_ws(&mut j);
        if !name.is_empty() && src[j..].starts_with("for") {
            out.push(name);
        }
    }
    out
}

/// Whether the user implements a comparison trait by hand (`impl Ord for S` / `impl<T> PartialEq for W<T>`)
#[allow(dead_code)]
fn impls_cmp_trait(src: &str) -> bool {
    let b = src.as_bytes();
    let mut i = 0;
    while let Some(k) = src[i..].find("impl") {
        let mut j = i + k + 4;
        i = j;
        let skip_ws = |j: &mut usize| {
            while *j < b.len() && b[*j].is_ascii_whitespace() {
                *j += 1;
            }
        };
        skip_ws(&mut j);
        if j < b.len() && b[j] == b'<' {
            let mut depth = 0;
            while j < b.len() {
                match b[j] {
                    b'<' => depth += 1,
                    b'>' if j > 0 && b[j - 1] == b'-' => {}
                    b'>' => {
                        depth -= 1;
                        if depth == 0 {
                            j += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            skip_ws(&mut j);
        }
        let start = j;
        while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b':') {
            j += 1;
        }
        let name = src[start..j].rsplit("::").next().unwrap_or("");
        if matches!(name, "PartialEq" | "Eq" | "PartialOrd" | "Ord") {
            skip_ws(&mut j);
            if src[j..].starts_with("for") {
                return true;
            }
        }
    }
    false
}

/// Select the types of open range expressions, including `..` itself.
#[cold]
fn add_range_value_types(src: &str, names: &mut Vec<&'static str>) {
    // Ranges produced by a block in a for loop use the ordinary
    // Iterator impl, unlike a direct range expression.
    if memchr::memmem::find_iter(src.as_bytes(), b"in").any(|i|
        src[..i].ends_with(char::is_whitespace) && src[i + 2..].trim_start().starts_with('{'))
        && !names.contains(&"Iterator")
    {
        names.push("Iterator");
    }
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    for (i, _) in crate::lexer::match_indices_mm(src, "..") {
        let left = &src[..i];
        let mut before = left.trim_end();
        if before.ends_with("*/") || left[before.len()..].contains('\n')
            && before.rsplit('\n').next().is_some_and(|line| line.contains("//"))
        {
            let tokens = crate::lexer::tokenize(before.as_bytes());
            before = &before[..tokens.last().map_or(0, |&(_, _, end)| end)];
        }
        // An open range can be an argument, a local or an array element.
        // An indexing expression like buf[i..] already lowers directly.
        let lower = before.rsplit(|c| !ident(c)).next().unwrap_or("");
        let rest = src[i + 2..].trim_start();
        if rest.starts_with([')', ']', ',', ';', '}']) && !names.contains(&"RangeFrom")
            && (!lower.is_empty() || before.ends_with([')', ']', '\'', '"']))
            && !matches!(lower, "return" | "break" | "yield" | "in" | "mut")
        {
            let prefix = before[..before.len() - lower.len()].trim_end();
            if prefix.strip_suffix('[').is_none_or(|open| {
                let open = open.trim_end();
                let word = open.rsplit(|c| !ident(c)).next().unwrap_or("");
                !open.ends_with([')', ']', '}', '?']) && (word.is_empty() || matches!(word, "return" | "break" | "yield" | "in"))
            }) {
                names.push("RangeFrom");
            }
        }
        if !lower.is_empty() && !matches!(lower, "return" | "break" | "yield" | "in" | "mut")
            && !before[..before.len() - lower.len()].ends_with('\'')
        {
            continue;
        }
        let after = src[i + 2..].trim_start();
        let after = if after.starts_with('/') { crate::cfg::trim_trivia(after) } else { after };
        let is_keyword = |name| after.strip_prefix(name).is_some_and(|rest| !rest.starts_with(ident));
        let ends_range = match after.as_bytes().first() {
            Some(b'.') => continue,
            None | Some(b')' | b']' | b'}' | b',' | b';' | b'>') => true,
            Some(b'a') => is_keyword("as"),
            Some(b'e') => is_keyword("else"),
            _ => false,
        };
        if ends_range {
            if !names.contains(&"RangeFull") {
                names.push("RangeFull");
            }
            continue;
        }
        let (name, end) = if let Some(end) = after.strip_prefix('=') {
            ("RangeToInclusive", end.trim_start())
        } else {
            ("RangeTo", after)
        };
        if end.is_empty() || end.starts_with(['.', ')', ']', '}', ',', ';', '>']) || names.contains(&name) {
            continue;
        }
        // Index expressions already lower their ranges directly. An array of ranges needs the type.
        let prefix = if let Some(open) = before.strip_suffix('[') {
            let preceding = open.trim_end();
            let word = preceding.rsplit(|c| !ident(c)).next().unwrap_or("");
            if preceding.ends_with([')', ']', '}', '?'])
                || !word.is_empty() && !matches!(word, "return" | "break" | "yield" | "in")
            {
                continue;
            }
            preceding
        } else {
            before
        };
        if prefix.is_empty() || prefix.ends_with(['(', '[', ',', '=', '{', ';', ':', '|', '!', '&'])
            || matches!(prefix.rsplit(|c| !ident(c)).next().unwrap_or(""), "return" | "break" | "yield" | "in" | "mut")
        {
            names.push(name);
        }
    }
}

/// Whether a format string has an exponent spec such as `{:e}` / `{:.2E}`
fn fmt_uses_exp(src: &str) -> bool {
    let b = src.as_bytes();
    let mut i = 0;
    while let Some(k) = src[i..].find('{') {
        let st = i + k + 1;
        let mut j = st;
        while j < b.len() && b[j] != b'}' && b[j] != b'{' && b[j] != b'\n' && j - st < 24 {
            j += 1;
        }
        if j < b.len() && b[j] == b'}' && j > st && matches!(b[j - 1], b'e' | b'E') {
            if let Some(c) = src[st..j].find(':') {
                let sp = &src[st + c + 1..j - 1];
                if sp.bytes().all(|x| x.is_ascii_digit() || matches!(x, b'.' | b'+' | b'#' | b'<' | b'>' | b'^' | b'$')) {
                    return true;
                }
            }
        }
        i = st;
    }
    false
}

/// Whether some `vec![x; n]` has an x that is not a literal
fn vec_repeat_nonliteral(src: &str) -> bool {
    let b = src.as_bytes();
    let mut i = 0;
    while let Some(k) = src[i..].find("vec![") {
        let start = i + k + 5;
        let mut depth = 0i32;
        let mut j = start;
        while j < b.len() {
            match b[j] {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' if depth == 0 => break,
                b')' | b']' | b'}' => depth -= 1,
                b';' if depth == 0 => {
                    let x = src[start..j].trim_start();
                    let lit = x.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '\'')
                        || x.starts_with("true")
                        || x.starts_with("false")
                        || x.starts_with("b'");
                    if !lit {
                        return true;
                    }
                    break;
                }
                _ => {}
            }
            j += 1;
        }
        i = start;
    }
    false
}

/// The prelude names that formatting uses
const FMT_NAMES: &[&str] = &[
    "String", "new", "Formatter", "Display", "Debug", "__exr_formatter", "__exr_fmt_spec",
    "__exr_fmt_lit", "__exr_fmt_int", "__exr_fmt_str", "__exr_fmt_bool", "__exr_fmt_char",
    "__exr_fmt_str_debug", "__exr_fmt_char_debug", "__exr_dbg_begin", "__exr_dbg_item",
    "__exr_dbg_item_end", "__exr_dbg_end", "__exr_print", "__exr_eprint", "__exr_display",
    "__exr_debug", "__exr_fmt_ok", "fmt", "__FmtError", "__exr_string_cap",
];

/// Whether a panic-like macro has format arguments (`panic!("bad {}", x)` and so on)
const PANIC_MACROS: [&str; 7] = ["panic!(", "unreachable!(", "todo!(", "unimplemented!(", "assert!(", "assert_eq!(", "assert_ne!("];

fn panic_with_args(src: &str) -> bool {
    PANIC_MACROS.iter().any(|m| {
        crate::lexer::match_indices_mm(src, m).any(|(i, _)| {
            let rest = &src[i + m.len()..];
            let line = rest.split('\n').next().unwrap_or("");
            line.contains('{') && line.contains("\",")
        })
    })
}

/// Whether `.to_string()` is called on something other than a string literal (`5.to_string()` uses formatting)
fn nonliteral_to_string(src: &str) -> bool {
    let b = src.as_bytes();
    let mut i = 0;
    while let Some(k) = src[i..].find(".to_string()") {
        let at = i + k;
        if at == 0 || b[at - 1] != b'"' {
            return true;
        }
        i = at + 1;
    }
    false
}

/// Whether w is one of the names the selection reads from the program's text (PRELUDE_LOOKUP_NAMES)
fn is_lookup_name(w: &str) -> bool {
    !w.is_empty() && PRELUDE_LOOKUP_NAMES[bucket(w.as_bytes()[0], w.len())].iter().any(|n| *n == w)
}

fn bucket(first: u8, len: usize) -> usize {
    first as usize * NAME_BUCKETS_PER_FIRST_BYTE + len.min(NAME_BUCKETS_PER_FIRST_BYTE - 1)
}

/// Whether h heads an `impl<T, U ..> PartialEq<..> for [T..]` (arrays / slices compared across types)
fn is_seq_eq_impl(h: usize) -> bool {
    items()[h].0.sequence_equality
}

/// The prelude type whose impl has header h.
fn owner(h: usize) -> Option<&'static str> {
    items()[h].0.owner
}

/// The fmt builder whose inherent impl has header h (`DebugStruct` of `impl DebugStruct`)
fn fmt_builder_of(h: usize) -> Option<&'static str> {
    match items()[h].0.idents {
        [(a0, b0), (a, b)] if &PRELUDE[*a0 as usize..*b0 as usize] == "impl" => {
            let w = &PRELUDE[*a as usize..*b as usize];
            matches!(w, "DebugStruct" | "DebugTuple" | "DebugList" | "DebugSet" | "DebugMap").then_some(w)
        }
        _ => None,
    }
}

/// The word after `for` in header h: the self type's name of a trait impl (`Map` of `impl<I, F, B> Debug for Map<I, F, B>`)
fn impl_self_word(h: usize) -> Option<&'static str> {
    let idents = items()[h].0.idents;
    let at = idents.iter().position(|&(a, b)| &PRELUDE[a as usize..b as usize] == "for")?;
    idents.get(at + 1).map(|&(a, b)| &PRELUDE[a as usize..b as usize])
}

/// Whether one of the words of header h is this one (`Debug` of `impl<I: Debug> Debug for Map<I, F, B>`)
fn header_words_have(h: usize, word: &str) -> bool {
    items()[h].0.idents.iter().any(|&(a, b)| &PRELUDE[a as usize..b as usize] == word)
}

/// Whether src has w as a whole word (`Map`, not HashMap's)
fn names_word(src: &str, w: &str) -> bool {
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let b = src.as_bytes();
    memchr::memmem::find_iter(b, w.as_bytes()).any(|i| (i == 0 || !word(b[i - 1])) && b.get(i + w.len()).is_none_or(|&c| !word(c)))
}

/// The std names of the prelude's types whose Debug impls print as std's do (debugs of the iterators and handles), with
/// the modules that tell apart the collections' ones (`hash_map::Iter` from a slice's `Iter`): their Debug only for a
/// program that writes such a name
fn std_debug_names(owner: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    const NO: &[&str] = &[];
    // (an adapter's name is written with its module, `std::iter::Map<I, F>` / `use std::iter::Chain`: not serde_json's
    // own `Map` or anyhow's `Chain`)
    const ITER: &[&str] = &["iter::"];
    Some(match owner {
        "Context" => (&["task::"], &["Context"]),
        "DefaultHasher" => (NO, &["DefaultHasher"]),
        "OccupiedEntry" | "VacantEntry" => (NO, &["OccupiedEntry", "VacantEntry", "Entry"]),
        "DqIterMut" => (&["vec_deque"], &["IterMut"]),
        "StrDrain" => (&["string::"], &["Drain"]),
        "__IoTake" => (&["io::"], &["Take"]),
        "Waker" => (&["task::"], &["Waker", "Context"]),
        "__ProcOutput" => (&["process::"], &["Output"]),
        "Map" => (ITER, &["Map"]),
        "Filter" => (ITER, &["Filter"]),
        "FilterMap" => (ITER, &["FilterMap"]),
        "MapWhile" => (ITER, &["MapWhile"]),
        "Inspect" => (ITER, &["Inspect"]),
        "Rev" => (ITER, &["Rev"]),
        "Enumerate" => (ITER, &["Enumerate"]),
        "Take" => (ITER, &["Take"]),
        "Skip" => (ITER, &["Skip"]),
        "TakeWhile" => (ITER, &["TakeWhile"]),
        "SkipWhile" => (ITER, &["SkipWhile"]),
        "Scan" => (ITER, &["Scan"]),
        "Chain" => (ITER, &["Chain"]),
        "Fuse" => (ITER, &["Fuse"]),
        "Cycle" => (ITER, &["Cycle"]),
        "StepBy" => (ITER, &["StepBy"]),
        "Copied" => (ITER, &["Copied"]),
        "Cloned" => (ITER, &["Cloned"]),
        "Iter" | "__ResultIter" => (NO, &["Iter"]),
        "IterMut" => (NO, &["IterMut"]),
        "Chars" => (NO, &["Chars"]),
        "CharIndices" => (NO, &["CharIndices"]),
        "Bytes" => (NO, &["Bytes"]),
        "Chunks" => (NO, &["Chunks"]),
        "Windows" => (NO, &["Windows"]),
        "ChunksExact" => (NO, &["ChunksExact"]),
        "RChunks" => (NO, &["RChunks"]),
        "RChunksExact" => (NO, &["RChunksExact"]),
        "__SliceSplit" => (NO, &["Split"]),
        "__SliceRSplit" => (NO, &["RSplit"]),
        "__SliceSplitInclusive" => (NO, &["SplitInclusive"]),
        "__VecDrain" => (NO, &["Drain"]),
        "__VecSplice" => (NO, &["Splice"]),
        // (`std::iter::Once` and `btree_map::IterMut` are written `__I1` / `__BtIMu` by then (STD_RENAMES))
        "__IterOnce" => (NO, &["Once", "__I1"]),
        "__IterRepeat" => (NO, &["Repeat"]),
        "RepeatN" => (NO, &["RepeatN"]),
        "__IterSuccessors" => (NO, &["Successors"]),
        "__IterOnceWith" => (ITER, &["OnceWith", "once_with"]),
        "__IterRepeatWith" => (ITER, &["RepeatWith", "repeat_with"]),
        "__IterFromFn" => (ITER, &["FromFn", "from_fn"]),
        "__IterEmpty" => (NO, &["Empty"]),
        "__FutReady" => (NO, &["Ready"]),
        "__FutPending" => (NO, &["Pending"]),
        "Stdin" => (NO, &["Stdin"]),
        "Stdout" => (NO, &["Stdout"]),
        "Stderr" => (NO, &["Stderr"]),
        "StdinLock" => (NO, &["StdinLock"]),
        "StdoutLock" => (NO, &["StdoutLock"]),
        "StderrLock" => (NO, &["StderrLock"]),
        "Cursor" => (NO, &["Cursor"]),
        "IoSlice" => (NO, &["IoSlice"]),
        "IoSliceMut" => (NO, &["IoSliceMut"]),
        "BufReader" => (NO, &["BufReader"]),
        "Builder" => (NO, &["Builder"]),
        "LazyCell" => (NO, &["LazyCell"]),
        "LazyLock" => (NO, &["LazyLock"]),
        "Args" => (NO, &["Args", "ArgsOs"]),
        "HmIter" => (&["hash_map"], &["Iter"]),
        "HmIterMut" => (&["hash_map"], &["IterMut"]),
        "HmKeys" => (&["hash_map"], &["Keys"]),
        "HmValues" => (&["hash_map"], &["Values"]),
        "HmValuesMut" => (&["hash_map"], &["ValuesMut"]),
        "HmIntoIter" => (&["hash_map"], &["IntoIter"]),
        "HmIntoKeys" => (&["hash_map"], &["IntoKeys"]),
        "HmIntoValues" => (&["hash_map"], &["IntoValues"]),
        "HmSetIter" => (&["hash_set"], &["Iter"]),
        "SetIntoIter" => (&["hash_set"], &["IntoIter"]),
        "BtIter" => (&["btree_map"], &["Iter", "Range"]),
        "BtIterMut" => (&["btree_map"], &["IterMut", "__BtIMu"]),
        "__BtRMut" => (&["btree_map"], &["RangeMut", "__BtRMut"]),
        "BtIntoIter" => (&["btree_map"], &["IntoIter"]),
        "__BtProjection" => (&["btree_map"], &["Keys", "Values"]),
        "__SetHeapIter" => (&["btree_set", "binary_heap"], &["Iter"]),
        "DqIntoIter" => (&["vec_deque"], &["IntoIter"]),
        "__LinkedListIter" => (&["linked_list"], &["Iter"]),
        "Entry" => (NO, &["Entry", "entry"]),
        "MaybeUninit" => (NO, &["MaybeUninit"]),
        "PanicHookInfo" => (NO, &["PanicHookInfo", "set_hook", "update_hook"]),
        "ChunksMut" => (NO, &["ChunksMut"]),
        "ChunksExactMut" => (NO, &["ChunksExactMut"]),
        "RChunksMut" => (NO, &["RChunksMut"]),
        "RChunksExactMut" => (NO, &["RChunksExactMut"]),
        _ => return None,
    })
}

/// Whether the words of header h are these (`impl<T> Option<T> {`: impl, T, Option, T)
fn header_words_are(h: usize, words: &[&str]) -> bool {
    let idents = items()[h].0.idents;
    idents.len() == words.len() && idents.iter().zip(words).all(|(&(a, b), w)| &PRELUDE[a as usize..b as usize] == *w)
}

/// The name of `fn x` / `struct X` / `enum X` (`__core_x` is looked up as x)
/// Returns, as source, only the prelude items the user's code may use (found by following identifiers).
/// A program that does not use Option gets nothing added, so the cache does not grow either
/// Prelude types a program may define for itself (no part of the compiler names them): when the program does, the
/// prelude's own is renamed `__p_<name>` in the prelude text, so the two do not collide
const SHADOWABLE: &[&str] = &[
    "Chain", "Entry", "OccupiedEntry", "VacantEntry", "Enumerate", "Filter", "FilterMap", "Map", "OptIter", "Scan", "Skip", "Take", "TakeWhile", "Zip",
    "Command", "Mutex", "VarError", "Rev", "StepBy", "Peekable", "Cloned", "Flatten", "FlatMap", "Inspect", "SkipWhile", "MapWhile",
    "PathBuf", "Args", "BufWriter", "BufReader", "Sink", "Pin", "Windows", "Bytes", "MatchIndices", "MutexGuard", "Ref", "RefMut", "BorrowError", "BorrowMutError", "Chunks", "ChunksExactMut", "RChunks", "RChunksExact", "RChunksMut", "RChunksExactMut", "Duration", "ExitCode", "Fuse", "Empty", "RangeTo", "RangeToInclusive", "RangeFull",
    "AtomicPtr", "TryReserveError", "c_void", "Infallible", "Cycle", "Scope", "ScopedJoinHandle", "JoinHandle", "Builder", "AccessError", "SendError", "RecvError", "TryRecvError", "RecvTimeoutError", "Barrier", "BarrierWaitResult", "Chars", "EncodeUtf16", "Poll", "Waker", "RawWaker", "RawWakerVTable", "Context", "Future",
    "Wrapping", "Saturating", "NonZero", "NonZeroU8", "NonZeroU16", "NonZeroU32", "NonZeroU64", "NonZeroU128", "NonZeroUsize",
    "NonZeroI8", "NonZeroI16", "NonZeroI32", "NonZeroI64", "NonZeroI128", "NonZeroIsize",
    "FromStr", "CString", "CStr", "NulError", "LinkedList", "Ipv4Addr", "Ipv6Addr", "IpAddr", "SocketAddrV4", "SocketAddrV6",
    "SocketAddr", "AddrParseError", "RwLock", "SystemTime", "SystemTimeError", "Bound", "Arguments", "Thread", "ThreadId",
    "Once", "OnceState", "Layout", "LayoutError", "System", "GlobalAlloc", "Global", "Allocator", "AllocError", "Condvar", "WaitTimeoutResult", "RandomState", "ControlFlow", "Repeat",
    "File", "OpenOptions", "Metadata", "FileType", "FileTimes", "Permissions", "RawFd", "AsRawFd", "FromRawFd", "IntoRawFd", "OwnedFd", "BorrowedFd", "AsFd", "TcpStream", "TcpListener", "UdpSocket", "Shutdown", "ToSocketAddrs", "Incoming", "UnixStream", "UnixListener", "UnixDatagram", "SocketAddrExt", "CommandExt", "ReadDir", "DirEntry", "DecodeUtf16", "DecodeUtf16Error",
    "DirBuilder", "DirBuilderExt", "MetadataExt", "OpenOptionsExt", "PermissionsExt", "FileExt", "FpCategory", "JoinPathsError", "EscapeAscii",
    "Instant", "Any",
    "Binary", "Octal", "LowerHex", "UpperHex", "LowerExp", "UpperExp", "Pointer",
    "LockResult", "TryLockResult", "TryLockError", "ErrorKind", "Alignment", "Backtrace", "BacktraceStatus", "Location", "ParseBoolError", "ParseCharError",
    "Wake", "Utf8Chunks", "Utf8Chunk", "Scope", "ScopedJoinHandle",
    // (constants: a program's `const UNIX_EPOCH` / `static OS` beside the prelude's)
    "UNIX_EPOCH", "ATOMIC_USIZE_INIT", "MAIN_SEPARATOR", "MAIN_SEPARATOR_STR", "ARCH", "OS", "FAMILY", "DLL_PREFIX", "DLL_SUFFIX",
    "DLL_EXTENSION", "EXE_SUFFIX", "EXE_EXTENSION",
];

/// Whether the prelude's item of the name is renamed when the program defines one (SHADOWABLE, hashed: asked for each
/// type a program defines, 1200 times in a large one)
fn is_shadowable(w: &str) -> bool {
    static S: OnceLock<crate::fxhash::FxSet<&'static str>> = OnceLock::new();
    S.get_or_init(|| SHADOWABLE.iter().copied().collect()).contains(w)
}

/// A name as it was before the compiler renamed it: `__u_Iter`, a program's type named as a prelude type
/// (rename_user_collisions), is `Iter`; `__p_ThreadId`, the prelude's renamed against a program's (rename_shadowed),
/// is `ThreadId`. Each renaming goes word by word, so a variant of such a name is renamed too. Any other name is
/// itself: a variant the program names `__p_Ready`
pub fn unrenamed(name: &str) -> &str {
    if let Some(n) = name.strip_prefix("__u_").filter(|n| prelude_type_names().contains(*n)) {
        return n;
    }
    if let Some(n) = name.strip_prefix("__p_").filter(|n| is_shadowable(n)) {
        return n;
    }
    name
}

/// The name a struct / enum / trait / union item defines (from its first identifiers: `pub struct Name`), or a type
/// alias (`type Range = std::ops::Range<usize>;`, whose name the program's other items would otherwise take as the
/// prelude's struct). Not an alias named as an associated type of std's traits (`type Output = ..;` beside an impl
/// of Add would rename the impl's), nor `Result`, which the program builder keeps beside the prelude's enum
fn type_def_name<'a>(src: &'a str, it: &SrcItem) -> Option<&'a str> {
    if !matches!(it.kind, ItemKind::Normal | ItemKind::TraitHeader) {
        return None;
    }
    // (past the attributes and the visibility, however many words they have: `#[derive(Clone, Debug)] pub(crate)
    // struct Iter` is 6 words before its name; another item's keyword first means it defines no type)
    let mut ids = it.idents.iter().map(|&(a, b)| &src[a as usize..b as usize]);
    let is_ty = |w: &str| matches!(w, "struct" | "enum" | "trait" | "union" | "type");
    let other = |w: &str| matches!(w, "fn" | "impl" | "mod" | "const" | "static" | "use" | "macro_rules" | "extern");
    let kw = ids.find(|w| is_ty(w) || other(w)).filter(|w| is_ty(w))?;
    let name = ids.next()?;
    (kw != "type" || !is_assoc_name_or_result(name)).then_some(name)
}

/// An associated type's name of std's traits, or `Result`: a type alias of the name is not renamed (type_def_name)
fn is_assoc_name_or_result(w: &str) -> bool {
    matches!(w, "Output" | "Item" | "Target" | "Error" | "Err" | "IntoIter" | "Owned" | "Result")
}

/// The names the prelude gives a struct / enum / trait / union (build.rs lists them)
fn prelude_type_names() -> &'static crate::fxhash::FxSet<&'static str> {
    static S: OnceLock<crate::fxhash::FxSet<&'static str>> = OnceLock::new();
    S.get_or_init(|| PRELUDE_TYPE_NAMES.iter().copied().collect())
}

/// The program defines a struct / enum / trait / union under a name the prelude also uses for one, which the compiler
/// refers to by name (`Iterator`, `Iter`, `Add`, `Hasher` ..; the SHADOWABLE ones are renamed in the prelude
/// instead): the program's own is renamed `__u_<name>` in its source, wherever the name is not reached through a
/// `std::` / `core::` / `alloc::` path, nor in an attribute. Debug output, `type_name` and diagnostics drop the prefix
/// again. None if there is no such name. user_items: src split into items
pub fn rename_user_collisions(src: &str, user_items: &[SrcItem], orig: &str, crates: &[String]) -> Option<String> {
    rename_user_collisions_with_spans(src, user_items, orig, crates, None)
}

pub(crate) fn rename_user_collisions_with_spans(
    src: &str, user_items: &[SrcItem], orig: &str, crates: &[String], spans: Option<&mut crate::macro_spans::MacroSpans>,
) -> Option<String> {
    let mut hit: Vec<&str> = vec![];
    for it in user_items {
        if let Some(w) = type_def_name(src, it) {
            if prelude_type_names().contains(w) && !is_shadowable(w) && !hit.contains(&w) {
                hit.push(w);
            }
        }
    }
    if hit.is_empty() {
        return None;
    }
    // (then exactly, on the tokens: not in strings or comments, nor where the definition sits in a std path)
    let b = src.as_bytes();
    let toks = crate::lexer::tokenize_shared(b);
    let defined: Vec<&str> = toks
        .windows(2)
        .filter(|w| w[0].0 == 0 && w[1].0 == 0 && matches!(&src[w[0].1..w[0].2], "struct" | "enum" | "trait" | "union" | "type"))
        .map(|w| &src[w[1].1..w[1].2])
        .filter(|w| hit.contains(w))
        .collect();
    if defined.is_empty() {
        return None;
    }
    // (attributes keep their names: `#[derive(Copy)]` next to a `struct Copy;`)
    let mut in_attr = vec![false; toks.len()];
    let mut k = 0;
    while k < toks.len() {
        let p = |i: usize, c: &str| toks.get(i).is_some_and(|t| t.0 == 1 && &src[t.1..t.2] == c);
        if p(k, "#") && (p(k + 1, "[") || (p(k + 1, "!") && p(k + 2, "["))) {
            let mut j = if p(k + 1, "[") { k + 1 } else { k + 2 };
            let mut depth = 0;
            while j < toks.len() {
                if p(j, "[") {
                    depth += 1;
                } else if p(j, "]") {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                in_attr[j] = true;
                j += 1;
            }
            k = j + 1;
            continue;
        }
        k += 1;
    }
    let aliases = std_module_aliases(src, &toks, orig, crates);
    let mut out = String::with_capacity(src.len() + 64);
    let mut at = 0;
    let mut edits = Vec::new();
    for (k, t) in toks.iter().enumerate() {
        if t.0 != 0 || in_attr[k] || !defined.contains(&&src[t.1..t.2]) {
            continue;
        }
        // (`std::iter::Iterator`: the path's first segment)
        let mut j = k;
        while j >= 3 && toks[j - 1].0 == 1 && toks[j - 2].0 == 1 && &src[toks[j - 2].1..toks[j - 1].2] == "::" && toks[j - 3].0 == 0 {
            j -= 3;
        }
        // (or a module a `use` named from std: `fmt::Error` after `use std::fmt;`, vcpkg's `error::Error` beside its own
        // `enum Error`)
        let first = &src[toks[j].1..toks[j].2];
        // (a path from an alias, not one after a `::` (`x::io::Error`); a single `:` before it is a type ascription,
        // `let e: io::Error`, `fn f(e: io::Error)`)
        let after_path = j >= 2 && toks[j - 1].0 == 1 && toks[j - 2].0 == 1 && &src[toks[j - 2].1..toks[j - 1].2] == "::";
        if j < k && (matches!(first, "std" | "core" | "alloc") || (!after_path && aliases.contains(&first))) {
            continue;
        }
        out.push_str(&src[at..t.1]);
        out.push_str("__u_");
        at = t.1;
        if spans.is_some() {
            edits.push((at, at, "__u_".len()));
        }
    }
    out.push_str(&src[at..]);
    if let Some(spans) = spans {
        spans.rewrite(edits);
    }
    Some(out)
}

/// The names a `use` of a std path gives a std module (`use std::fmt;`, `use core::fmt::{self, Write};`,
/// `use std::{error, io::{self, Read}};`, `use std::fmt as f;`): a path from one, `fmt::Error`, is std's as
/// `std::fmt::Error` is. Not a name the program gives a module of its own (`mod error`), which may be the one meant
/// (own_modules of orig and crates: prep has blanked the `mod`s of src).
/// Every lowercase name a std `use` ends in is taken (`use std::mem::swap;` gives `swap`): no path starts from a function
pub fn std_module_aliases<'a>(src: &'a str, toks: &[(u8, usize, usize)], orig: &str, crates: &[String]) -> Vec<&'a str> {
    let mut out = std_module_uses(src, toks);
    if !out.is_empty() {
        // (not a module of the program's: `mod error;` beside a `use std::error;`)
        let own = own_modules(orig, crates);
        out.retain(|w| !own.iter().any(|m| m == w));
    }
    out
}

/// The names of std's modules src's `use`s give (std_module_aliases, before the program's own modules are taken out)
fn std_module_uses<'a>(src: &'a str, toks: &[(u8, usize, usize)]) -> Vec<&'a str> {
    let tx = |i: usize| toks.get(i).map_or("", |t| &src[t.1..t.2]);
    let punct = |i: usize, c: &str| toks.get(i).is_some_and(|t| t.0 == 1) && tx(i) == c;
    let ident = |i: usize| toks.get(i).is_some_and(|t| t.0 == 0);
    let module = |w: &str| w.starts_with(|c: char| c.is_ascii_lowercase()) && !matches!(w, "self" | "super" | "crate" | "std" | "core" | "alloc");
    // (the use tree from i, after the segment `last`: the names it gives modules, pushed; returns where it ends)
    fn tree<'a>(i: usize, last: &'a str, tx: &dyn Fn(usize) -> &'a str, punct: &dyn Fn(usize, &str) -> bool, ident: &dyn Fn(usize) -> bool, module: &dyn Fn(&str) -> bool, out: &mut Vec<&'a str>, depth: u32) -> usize {
        let mut i = i;
        let mut last = last;
        loop {
            if punct(i, ":") && punct(i + 1, ":") {
                i += 2;
                if punct(i, "{") && depth < 8 {
                    i += 1;
                    while !punct(i, "}") && !punct(i, ";") && tx(i) != "" {
                        // (an item of the group: `self` is the module the group is in)
                        if tx(i) == "self" && ident(i) {
                            if punct(i + 1, ",") || punct(i + 1, "}") {
                                if module(last) && !out.contains(&last) {
                                    out.push(last);
                                }
                                i += 1;
                            } else if tx(i + 1) == "as" && ident(i + 2) {
                                if module(last) && module(tx(i + 2)) && !out.contains(&tx(i + 2)) {
                                    out.push(tx(i + 2));
                                }
                                i += 3;
                            } else {
                                i += 1;
                            }
                        } else if ident(i) {
                            i = tree(i + 1, tx(i), tx, punct, ident, module, out, depth + 1);
                        } else {
                            i += 1;
                        }
                        if punct(i, ",") {
                            i += 1;
                        }
                    }
                    return if punct(i, "}") { i + 1 } else { i };
                }
                if ident(i) {
                    last = tx(i);
                    i += 1;
                    continue;
                }
                return i;
            }
            if tx(i) == "as" && ident(i) && ident(i + 1) {
                if module(last) && module(tx(i + 1)) && !out.contains(&tx(i + 1)) {
                    out.push(tx(i + 1));
                }
                return i + 2;
            }
            if module(last) && !out.contains(&last) && (punct(i, ";") || punct(i, ",") || punct(i, "}")) {
                out.push(last);
            }
            return i;
        }
    }
    let mut out: Vec<&str> = vec![];
    for k in 0..toks.len() {
        if !(ident(k) && tx(k) == "use") {
            continue;
        }
        let mut i = k + 1;
        if punct(i, ":") && punct(i + 1, ":") {
            i += 2;
        }
        if ident(i) && matches!(tx(i), "std" | "core" | "alloc") {
            tree(i + 1, tx(i), &tx, &punct, &ident, &module, &mut out, 0);
        }
    }
    out
}

/// The names of the modules orig (the source before prep flattened its modules, and blanked their `mod`s) declares
/// outside its crate modules (`crates`: `pub mod name { .. }` at its top, a dependency's, whose paths through its own
/// modules prep has renamed `name__m__X`, so that no path left names one by its name)
pub fn own_modules(orig: &str, crates: &[String]) -> Vec<String> {
    let b = orig.as_bytes();
    let t = crate::lexer::tokenize_shared(b);
    let w = |i: usize| &b[t[i].1..t[i].2];
    let sym = |i: usize, c: &[u8]| t[i].0 == 1 && w(i) == c;
    let mut out: Vec<String> = vec![];
    // (the bracket depth; inside a crate module's body when Some)
    let (mut depth, mut in_crate): (i32, Option<i32>) = (0, None);
    for i in 0..t.len().saturating_sub(1) {
        if sym(i, b"{") {
            depth += 1;
        } else if sym(i, b"}") {
            depth -= 1;
            if in_crate.is_some_and(|d| depth < d) {
                in_crate = None;
            }
        } else if t[i].0 == 0 && w(i) == b"mod" && t[i + 1].0 == 0 && in_crate.is_none() {
            let n = &orig[t[i + 1].1..t[i + 1].2];
            if depth == 0 && i + 2 < t.len() && sym(i + 2, b"{") && crates.iter().any(|c| c == n) {
                in_crate = Some(1);
            } else if !out.iter().any(|m| m == n) {
                out.push(n.to_string());
            }
        }
    }
    out
}

/// The marker `vec::Drain` of std's `vec` becomes (std_vec_drain): as long as the path, so no column moves
pub const STD_VEC_DRAIN: &str = "__vecDrain";
pub const STD_VEC_SPLICE: &str = "__vecSplice";

fn has_vec_iterator(src: &str) -> bool {
    src.contains("vec::Drain") || src.contains("vec::Splice")
}

/// The prelude's name of `std::os::unix::net::SocketAddr`, as long as `SocketAddr`: std::net's has that name here, and
/// a path is read by its last name
pub const UNIX_ADDR: &str = "__UnixAddr";

/// Use the prelude's name for `std::os::unix::net::SocketAddr`, keeping the original token length.
/// Import resolution writes a name brought in by `use` as a path.
pub fn unix_socket_addr(src: &str) -> Option<String> {
    // Separate mentions of Unix APIs and TCP addresses are common in
    // dependency interfaces. Only tokenize if the Unix path is possible.
    // Check the actual tokens below to exclude comments and literals.
    let candidate = |i: usize| {
        let mut rest = &src[i + "unix".len()..];
        for part in [":", ":", "net", ":", ":", "SocketAddr"] {
            let Some(more) = crate::cfg::trim_trivia(rest).strip_prefix(part) else { return false };
            rest = more;
        }
        true
    };
    if memchr::memmem::find(src.as_bytes(), b"SocketAddr").is_none() || !memchr::memmem::find_iter(src.as_bytes(), b"unix").any(candidate) {
        return None;
    }
    let b = src.as_bytes();
    let toks = crate::lexer::tokenize_shared(b);
    let word = |k: usize, w: &[u8]| toks[k].0 == 0 && &b[toks[k].1..toks[k].2] == w;
    let colons = |k: usize| toks[k].0 == 1 && toks[k + 1].0 == 1 && &b[toks[k].1..toks[k].2] == b":" && &b[toks[k + 1].1..toks[k + 1].2] == b":";
    let mut out: Option<Vec<u8>> = None;
    for k in 12..toks.len() {
        if word(k, b"SocketAddr") && colons(k - 2) && word(k - 3, b"net") && colons(k - 5) && word(k - 6, b"unix")
            && colons(k - 8) && word(k - 9, b"os") && colons(k - 11) && word(k - 12, b"std")
        {
            out.get_or_insert_with(|| b.to_vec())[toks[k].1..toks[k].2].copy_from_slice(UNIX_ADDR.as_bytes());
        }
    }
    out.map(|v| String::from_utf8(v).expect("an ASCII name over an ASCII name"))
}

/// `vec::Drain<'a, T>` through std's `vec` (slab's `use alloc::vec::{self, Vec};` beside its own `Drain`): written
/// STD_VEC_DRAIN, which tysyn reads as the iterator `Vec::drain` returns, so the path is not the program's `Drain`
/// (its last name). Only when a `use` brings std's `vec`, and nothing else is named `vec` outside the crate modules
/// (`crates`, `pub mod name { .. }` at the top of orig, whose paths through their own modules prep has renamed
/// `name__vec__Drain`): no `mod vec` there in orig (the source before prep flattened its modules, which leaves a path
/// through one of the program's as written), nor a `use` of another `vec`. None if there is nothing to write
pub fn std_vec_drain(src: &str, orig: &str, crates: &[String]) -> Option<String> {
    if !has_vec_iterator(src) {
        return None;
    }
    if own_modules(orig, crates).iter().any(|m| m == "vec") {
        return None;
    }
    if !vec_imports(orig, crates).is_some_and(|std_vec| std_vec) {
        return None;
    }
    drained_at(src, &drain_paths(src))
}

/// std_vec_drain of a text whose dependencies' part (front::DepMemo) is read by part: the crate's own lines and the
/// rest each time, the dependencies' module names, `vec` imports and `vec::Drain` paths kept by their text
pub(crate) fn std_vec_drain_in(src: &str, orig: &str, crates: &[String], deps: &mut crate::front::DepMemo) -> Option<String> {
    if !has_vec_iterator(src) {
        return None;
    }
    let (Some((a, z)), Some((oa, oz))) = (deps.range(src), deps.range(orig)) else { return std_vec_drain(src, orig, crates) };
    let r = std_vec_drain_by_part(src, orig, crates, deps, (a, z), (oa, oz));
    if std::env::var_os("ZUSTC_FRONT_PART_VERIFY").is_some() && r != std_vec_drain(src, orig, crates) {
        panic!("internal: std_vec_drain by part differs from the whole text's");
    }
    r
}

fn std_vec_drain_by_part(
    src: &str, orig: &str, crates: &[String], deps: &mut crate::front::DepMemo, (a, z): (usize, usize), (oa, oz): (usize, usize),
) -> Option<String> {
    // A use can make std's vec visible in a different interface.
    // Combine the visibility facts from all interfaces before rewriting
    // any paths, and retain each interface's offsets relative to its start.
    let crates_key = crates.join("\n");
    let mut std_vec = false;
    for outside in [&orig[..oa], &orig[oz..]] {
        if !outside.contains("vec") { continue; }
        if own_modules(outside, crates).iter().any(|m| m == "vec") { return None; }
        std_vec |= vec_imports(outside, crates)?;
    }
    let Some(interfaces) = deps.interfaces(orig, oa, oz) else { return std_vec_drain(src, orig, crates) };
    for (from, to, _) in interfaces {
        let part = &orig[from..to];
        if !part.contains("vec") { continue; }
        let own = deps.get_or(part_key("front: own modules", &[part, &crates_key]), || Some(names_bytes(&own_modules(part, crates))))?;
        if names_of(&own)?.iter().any(|m| m == "vec") { return None; }
        let imports = deps.get_or(part_key("front: vec imports", &[part, &crates_key]), || Some(vec![match vec_imports(part, crates) {
            None => 2,
            Some(std_vec) => std_vec as u8,
        }]))?;
        match imports.first()? {
            0 => {}
            1 => std_vec = true,
            _ => return None,
        }
    }
    if !std_vec { return None; }
    let mut at = drain_paths(&src[..a]);
    let Some(interfaces) = deps.interfaces(src, a, z) else { return std_vec_drain(src, orig, crates) };
    for (from, to, _) in interfaces {
        let part = &src[from..to];
        if !has_vec_iterator(part) { continue; }
        let kept = deps.get_or(part_key("front: vec::Drain paths", &[part]), || {
            let mut b = vec![];
            for at in drain_paths(part) {
                b.extend_from_slice(&u32::try_from(at).ok()?.to_le_bytes());
            }
            Some(b)
        })?;
        at.extend(kept.chunks_exact(4).map(|c| from + u32::from_le_bytes(c.try_into().unwrap()) as usize));
    }
    // (the text after the part: kept by its text too, when it is long (DepMemo::tail_key))
    let tail = &src[z..];
    match deps.tail_key(src, z) {
        Some(t) => {
            let kept = deps.get_or(kept_key("front: vec::Drain paths after the dependencies' part", &t, &[]), || {
                let mut b = vec![];
                for at in drain_paths(tail) {
                    b.extend_from_slice(&u32::try_from(at).ok()?.to_le_bytes());
                }
                Some(b)
            })?;
            at.extend(kept.chunks_exact(4).map(|c| z + u32::from_le_bytes(c.try_into().unwrap()) as usize));
        }
        None => at.extend(drain_paths(tail).into_iter().map(|x| z + x)),
    }
    drained_at(src, &at)
}

/// Whether orig imports std's `vec` (Some(true)), none (Some(false)), or another `vec` outside the crates' modules
/// (None: std_vec_drain leaves the text as it is)
fn vec_imports(orig: &str, crates: &[String]) -> Option<bool> {
    let ob = orig.as_bytes();
    let ot = crate::lexer::tokenize_shared(ob);
    let ow = |i: usize| &ob[ot[i].1..ot[i].2];
    let sym = |i: usize, c: &[u8]| ot[i].0 == 1 && ow(i) == c;
    let is_crate = |n: &[u8]| crates.iter().any(|c| c.as_bytes() == n);
    let mut std_vec = false;
    // (the bracket depth, and the depth inside which a crate module's body is, if in one)
    let (mut depth, mut in_crate): (i32, Option<i32>) = (0, None);
    let mut i = 0;
    while i + 1 < ot.len() {
        if sym(i, b"{") {
            depth += 1;
        } else if sym(i, b"}") {
            depth -= 1;
            if in_crate.is_some_and(|d| depth < d) {
                in_crate = None;
            }
        } else if ot[i].0 == 0 && ow(i) == b"mod" && ot[i + 1].0 == 0 {
            if depth == 0 && in_crate.is_none() && i + 2 < ot.len() && sym(i + 2, b"{") && is_crate(ow(i + 1)) {
                in_crate = Some(1);
            }
        } else if ot[i].0 == 0 && ow(i) == b"use" {
            let e = (i + 1..ot.len()).find(|&k| sym(k, b";")).unwrap_or(ot.len());
            let mut names = vec![];
            crate::lexer::use_walk(&ot, ob, i + 1, e, vec![], &mut names);
            for (path, local) in &names {
                if local.as_slice() == b"vec" {
                    if path.len() == 2 && matches!(path[0].as_slice(), b"std" | b"core" | b"alloc") && path[1].as_slice() == b"vec" {
                        std_vec = true;
                    } else if in_crate.is_none() {
                        return None;
                    }
                }
            }
            i = e;
        }
        i += 1;
    }
    Some(std_vec)
}

/// Where src writes `vec::Drain` as a path's start (as one: not `std::vec::Drain`, nor a field or method `.vec`, nor
/// a `use`'s)
fn drain_paths(src: &str) -> Vec<usize> {
    if !has_vec_iterator(src) { return vec![]; }
    let b = src.as_bytes();
    let toks = crate::lexer::tokenize_shared(b);
    let w = |i: usize| &b[toks[i].1..toks[i].2];
    let mut out = vec![];
    for k in 0..toks.len().saturating_sub(3) {
        if !(toks[k].0 == 0 && w(k) == b"vec" && toks[k + 3].0 == 0)
            || !matches!(&b[toks[k].1..toks[k + 3].2], b"vec::Drain" | b"vec::Splice")
        {
            continue;
        }
        let after_path = k >= 2 && toks[k - 1].0 == 1 && w(k - 1) == b":" && toks[k - 2].0 == 1 && w(k - 2) == b":" && toks[k - 2].2 == toks[k - 1].1;
        if after_path || (k >= 1 && ((toks[k - 1].0 == 1 && w(k - 1) == b".") || (toks[k - 1].0 == 0 && w(k - 1) == b"use"))) {
            continue;
        }
        out.push(toks[k].1);
    }
    out
}

/// src with STD_VEC_DRAIN at each of `at` (the `vec::Drain`s drain_paths finds), None at none
fn drained_at(src: &str, at: &[usize]) -> Option<String> {
    if at.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(src.len());
    let mut last = 0;
    for &x in at {
        out.push_str(&src[last..x]);
        let marker = if src[x..].starts_with("vec::Splice") { STD_VEC_SPLICE } else { STD_VEC_DRAIN };
        out.push_str(marker);
        last = x + marker.len();
    }
    out.push_str(&src[last..]);
    Some(out)
}

/// Where a forward scan of the program is: in code, a `//` comment, a `/* */` comment (its depth), a string, or a raw
/// string (its `#`s). rename_shadowed moves it only to a name that would count, so a program without one is not read
/// byte by byte
#[derive(Clone, Copy, PartialEq)]
enum LexAt {
    Code,
    Line,
    Block(u32),
    Str,
    Raw(usize),
}

/// The scan from (k, st) moved to i: what i is in (out of rename_shadowed's loop over every byte, which it would slow)
#[cold]
#[inline(never)]
fn lex_to(b: &[u8], k: &mut usize, st: &mut LexAt, i: usize) -> LexAt {
    let is_id = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    while *k < i {
        let c = b[*k];
        match *st {
            LexAt::Line => {
                if c == b'\n' {
                    *st = LexAt::Code;
                }
            }
            LexAt::Block(d) => {
                if c == b'*' && b.get(*k + 1) == Some(&b'/') {
                    *st = if d == 1 { LexAt::Code } else { LexAt::Block(d - 1) };
                    *k += 1;
                } else if c == b'/' && b.get(*k + 1) == Some(&b'*') {
                    *st = LexAt::Block(d + 1);
                    *k += 1;
                }
            }
            LexAt::Str => {
                if c == b'\\' {
                    *k += 1;
                } else if c == b'"' {
                    *st = LexAt::Code;
                }
            }
            LexAt::Raw(h) => {
                if c == b'"' && *k + h < b.len() && b[*k + 1..=*k + h].iter().all(|&x| x == b'#') {
                    *st = LexAt::Code;
                    *k += h;
                }
            }
            LexAt::Code => {
                if c == b'/' && b.get(*k + 1) == Some(&b'/') {
                    *st = LexAt::Line;
                } else if c == b'/' && b.get(*k + 1) == Some(&b'*') {
                    *st = LexAt::Block(1);
                    *k += 1;
                } else if c == b'"' {
                    *st = LexAt::Str;
                } else if c == b'r'
                    && (*k == 0
                        || !is_id(b[*k - 1])
                        // (`br".."`, `cr#".."#`)
                        || (matches!(b[*k - 1], b'b' | b'c') && (*k == 1 || !is_id(b[*k - 2]))))
                    && matches!(b.get(*k + 1), Some(b'"' | b'#'))
                {
                    let mut j = *k + 1;
                    while j < b.len() && b[j] == b'#' {
                        j += 1;
                    }
                    if b.get(j) == Some(&b'"') {
                        *st = LexAt::Raw(j - *k - 1);
                        *k = j;
                    }
                } else if c == b'\'' {
                    // (a char literal, `'"'` or escaped `'\"'`, `'\''`: past it; a lifetime's quote stays)
                    if b.get(*k + 1) == Some(&b'\\') {
                        let mut j = *k + 3;
                        while j < b.len() && b[j] != b'\'' {
                            j += 1;
                        }
                        *k = j;
                    } else if b.get(*k + 2) == Some(&b'\'') {
                        *k += 2;
                    }
                }
            }
        }
        *k += 1;
    }
    *st
}

/// The prelude's type names (SHADOWABLE) the program defines for itself: one pass over the bytes, the name after
/// `struct ` / `enum ` / `trait ` / `type ` / `union ` (it replaces a search for each name: those were most of the cost
/// of a no-op build of a large program), and the constants of its `const` / `static` items. `items`: user_src split
/// into items; an impl's or a trait's associated type, `type Duration = Duration;` (parking_lot's `RawMutexTimed`
/// impls), defines no type of the program
pub fn shadowed_defs<'a>(user_src: &'a str, items: &[SrcItem]) -> Vec<&'a str> {
    let (mut defined, constants) = shadowed_defs_in(user_src, items, 0, user_src.len());
    for w in constants {
        if !defined.contains(&w) {
            defined.push(w);
        }
    }
    defined
}

/// shadowed_defs of a text whose lines are a workspace crate's source (front::DepMemo), by part: the names its scan
/// finds in each part, the dependencies' kept by their text, put together as the scan of the whole finds them
pub(crate) fn shadowed_defs_by_part<'a>(user_src: &'a str, items: &[SrcItem], deps: &mut crate::front::DepMemo) -> Vec<&'a str> {
    let Some((a, z)) = deps.range(user_src) else { return shadowed_defs(user_src, items) };
    let mut names_b = vec![];
    let mut constants_b = vec![];
    let Some(ranges) = deps.interfaces(user_src, a, z) else { return shadowed_defs(user_src, items) };
    for (from, to, _) in ranges {
        let mut h = crate::key::KeyHasher::new();
        h.add("front: shadowed definitions 2");
        h.add(&crate::key::text_key(user_src[from..to].as_bytes()));
        let kept = deps.get_or(h.finish(), || {
            let lo = items.partition_point(|i| i.start < from);
            let hi = items.partition_point(|i| i.start < to);
            let (names, constants) = shadowed_defs_in(user_src, &items[lo..hi], from, to);
            Some(format!("{}\t{}", names.join("\n"), constants.join("\n")).into_bytes())
        });
        let part = kept.as_deref().and_then(|b| {
            let (names, constants) = std::str::from_utf8(b).ok()?.split_once('\t')?;
            let read = |t: &str| t.split('\n').filter(|w| !w.is_empty()).map(shadowable_static).collect::<Option<Vec<&'static str>>>();
            Some((read(names)?, read(constants)?))
        });
        let Some((names, constants)) = part else { return shadowed_defs(user_src, items) };
        names_b.extend(names);
        constants_b.extend(constants);
    }
    let (names_a, constants_a) = shadowed_defs_in(user_src, items, 0, a);
    // (the text after the part: its names kept by its text too, when it is long (DepMemo::tail_key))
    let tail = deps.tail_key(user_src, z).and_then(|t| {
        let mut h = crate::key::KeyHasher::new();
        h.add("front: shadowed definitions after the dependency items");
        h.add(&t);
        let b = deps.get_or(h.finish(), || {
            let (names, constants) = shadowed_defs_in(user_src, items, z, user_src.len());
            Some(format!("{}\t{}", names.join("\n"), constants.join("\n")).into_bytes())
        })?;
        let (names, constants) = std::str::from_utf8(&b).ok()?.split_once('\t')?;
        let read = |t: &str| t.split('\n').filter(|w| !w.is_empty()).map(shadowable_static).collect::<Option<Vec<&'static str>>>();
        Some((read(names)?, read(constants)?))
    });
    let (names_c, constants_c) = match tail {
        Some((n, c)) => (n.into_iter().collect(), c.into_iter().collect()),
        None => shadowed_defs_in(user_src, items, z, user_src.len()),
    };
    let mut defined: Vec<&str> = vec![];
    for w in names_a.into_iter().chain(names_b).chain(names_c).chain(constants_a).chain(constants_b).chain(constants_c) {
        if !defined.contains(&w) {
            defined.push(w);
        }
    }
    if std::env::var_os("ZUSTC_FRONT_PART_VERIFY").is_some() && defined != shadowed_defs(user_src, items) {
        panic!("internal: the shadowed definitions by part differ from the whole text's");
    }
    defined
}

/// A shadowable name as the prelude's own string
fn shadowable_static(w: &str) -> Option<&'static str> {
    static S: OnceLock<crate::fxhash::FxSet<&'static str>> = OnceLock::new();
    S.get_or_init(|| SHADOWABLE.iter().copied().collect()).get(w).copied()
}

/// shadowed_defs of the bytes lo..hi and the items that start there: the names the keywords' scan finds, and the
/// constants', each in order without repeats
fn shadowed_defs_in<'a>(user_src: &'a str, items: &[SrcItem], lo: usize, hi: usize) -> (Vec<&'a str>, Vec<&'a str>) {
    let mut defined: Vec<&str> = vec![];
    // (whether byte i is in an impl's or a trait's member: the items are in order)
    let in_member = |i: usize| {
        let k = items.partition_point(|it| it.start <= i);
        k > 0 && items[k - 1].end > i && matches!(items[k - 1].kind, ItemKind::ImplMember(_) | ItemKind::TraitMember(_))
    };
    let b = user_src.as_bytes();
    let is_id = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    // (the scan that tells comments and strings, moved forward only to a candidate: lex_to)
    let (mut lk, mut ls) = (lo, LexAt::Code);
    let mut i = lo;
    while i < hi {
        let c = b[i];
        if matches!(c, b's' | b'e' | b't' | b'u') && (i == 0 || !is_id(b[i - 1])) {
            let rest = &b[i..];
            // (alias: a member's is not the program's; true for an associated type)
            let (prefix_len, alias) = match c {
                b's' if rest.starts_with(b"struct ") => (7, false),
                b'e' if rest.starts_with(b"enum ") => (5, false),
                b't' if rest.starts_with(b"trait ") => (6, false),
                b't' if rest.starts_with(b"type ") => (5, true),
                b'u' if rest.starts_with(b"union ") => (6, false),
                _ => (0, false),
            };
            if prefix_len != 0 {
                let mut a = i + prefix_len;
                while a < b.len() && b[a] == b' ' {
                    a += 1;
                }
                let mut e = a;
                while e < b.len() && is_id(b[e]) {
                    e += 1;
                }
                let w = &user_src[a..e];
                // (not in a comment or a string: a doc comment's `# struct IpAddr;`, `#[doc = " # struct IpAddr;"]`
                // defines nothing. Looked at only for a name that would count)
                if is_shadowable(w) && !defined.contains(&w) && lex_to(b, &mut lk, &mut ls, i) == LexAt::Code && !(alias && in_member(i)) {
                    defined.push(w);
                }
                i = e.max(i + 1);
                continue;
            }
        }
        i += 1;
    }
    // (the program's constants, `const UNIX_EPOCH` / `static OS` (`static mut`): read off its items' heads, not the
    // bytes, where `*const c_void` and `<const N: usize>` would be found too)
    let mut constants: Vec<&str> = vec![];
    for it in items.iter().filter(|it| lo <= it.start && it.start < hi) {
        if it.kind != ItemKind::Normal {
            continue;
        }
        // (most items are fns: only one whose first word is `const` / `static`, or `pub` and then one of those or a
        // restricted visibility's, is read, and one that starts with an attribute when its words come to `const` /
        // `static` before another item's keyword. A comment has no words)
        let word = |k: usize| it.idents.get(k).map_or("", |&(a, z)| &user_src[a as usize..z as usize]);
        let constant = match word(0) {
            "const" | "static" => true,
            "pub" => matches!(word(1), "const" | "static" | "crate" | "super" | "self" | "in"),
            _ => b.get(it.start) == Some(&b'#') && it.idents.iter().take(16).find_map(|&(a, z)| match &user_src[a as usize..z as usize] {
                "const" | "static" => Some(true),
                "fn" | "struct" | "enum" | "impl" | "trait" | "type" | "mod" | "use" | "union" | "macro_rules" | "extern" => Some(false),
                _ => None,
            }) == Some(true),
        };
        if !constant {
            continue;
        }
        if let Some(w) = item_constant(&user_src[it.start..it.end]) {
            if is_shadowable(w) && !constants.contains(&w) {
                constants.push(w);
            }
        }
    }
    (defined, constants)
}

/// The name a `const` / `static` item defines, from its text: past attributes, comments and a visibility.
/// None for any other item (`const fn` too)
fn item_constant(t: &str) -> Option<&str> {
    let mut t = t;
    loop {
        t = t.trim_start();
        if let Some(r) = t.strip_prefix("//") {
            t = r.find('\n').map_or("", |n| &r[n..]);
        } else if let Some(r) = t.strip_prefix("/*") {
            t = r.find("*/").map_or("", |n| &r[n + 2..]);
        } else if t.starts_with("#[") {
            let mut depth = 0;
            let end = t.char_indices().find_map(|(k, c)| {
                match c {
                    '[' => depth += 1,
                    ']' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(k + 1);
                        }
                    }
                    _ => {}
                }
                None
            })?;
            t = &t[end..];
        } else if let Some(r) = t.strip_prefix("pub").filter(|r| r.starts_with([' ', '\t', '\n', '('])) {
            t = r.trim_start();
            if let Some(r) = t.strip_prefix('(') {
                t = &r[r.find(')')? + 1..];
            }
        } else {
            break;
        }
    }
    let r = t.strip_prefix("const ").or_else(|| t.strip_prefix("static "))?.trim_start();
    let r = r.strip_prefix("mut ").map_or(r, str::trim_start);
    let n = r.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(r.len());
    let w = &r[..n];
    (!w.is_empty() && !matches!(w, "fn" | "unsafe" | "extern" | "async" | "_")).then_some(w)
}

/// `defined`: shadowed_defs of the program's source
pub fn rename_shadowed(defined: &[&str], prelude: String) -> String {
    let is_id = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    if defined.is_empty() {
        return prelude;
    }
    let mut out = prelude;
    for &n in defined {
        if !out.contains(n) {
            continue;
        }
        let ob = out.as_bytes();
        let mut r = String::with_capacity(out.len() + 64);
        let mut i = 0;
        while let Some(k) = out[i..].find(n) {
            let at = i + k;
            let end = at + n.len();
            let word = (at == 0 || !is_id(ob[at - 1])) && (end == ob.len() || !is_id(ob[end]));
            r.push_str(&out[i..at]);
            if word {
                r.push_str("__p_");
            }
            r.push_str(n);
            i = end;
        }
        r.push_str(&out[i..]);
        out = r;
    }
    out
}

/// The mark in need of a path `Vec::from` (no prelude item has the name)
const VEC_FROM: &str = "#Vec::from";
/// `fmt::format(args)` written, a path's last segment (the fn, not the macro `format!`): a mark, as VEC_FROM
const FMT_FORMAT: &str = "#fmt::format";
/// A method call `.write(..)` in an item: NonNull's or MaybeUninit's `write` where the program names one of the types
const WRITE_CALL: &str = "#.write";

/// The mark in need of `align` written as a Formatter's (`.align()`, `fmt::Formatter::align(f)`): its member is wanted
const FMT_ALIGN: &str = "#Formatter::align";

/// The mark in need of a call of `bytes` (`r.bytes()`, `Read::bytes(r)`), not a field or a local of the name: Read's
/// `bytes()` and the IoBytes it makes only with one
const BYTES_CALL: &str = "#bytes()";

/// Whether the identifier at `a` (a `from`) ends a path `Vec::from` or `Vec::<T>::from` (white space around `::` too)
fn vec_path_before(b: &[u8], a: usize) -> bool {
    let ws = |mut i: usize| {
        while i > 0 && b[i - 1].is_ascii_whitespace() {
            i -= 1;
        }
        i
    };
    let colons = |i: usize| (i >= 2 && &b[i - 2..i] == b"::").then(|| i - 2);
    let Some(mut i) = colons(ws(a)) else { return false };
    i = ws(i);
    // (a turbofish: back to its `<`)
    if i > 0 && b[i - 1] == b'>' {
        let mut d = 0;
        while i > 0 {
            i -= 1;
            match b[i] {
                // (a char or byte literal, read back to its opening quote: `b'>'`, `'\''` close nothing. A lifetime has
                // no closing quote)
                b'\'' if i >= 3 && b[i - 2] == b'\\' && b[i - 3] == b'\'' => i -= 3,
                b'\'' if i >= 2 && b[i - 2] == b'\'' => i -= 2,
                // (`->` in a `fn` type is not a closing `>`)
                b'>' if !(i > 0 && b[i - 1] == b'-') => d += 1,
                b'<' => {
                    d -= 1;
                    if d == 0 {
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(j) = colons(ws(i)).filter(|_| d == 0) else { return false };
        i = ws(j);
    }
    i >= 3 && &b[i - 3..i] == b"Vec" && !(i > 3 && (b[i - 4].is_ascii_alphanumeric() || b[i - 4] == b'_'))
}

/// The program's std paths to a prelude type it shadows (a type of its own of the name, rename_shadowed):
/// `std::time::Duration` / `::core::time::Duration` / `use std::time::Duration as StdDuration;` name the prelude's,
/// renamed `__p_Duration`. Such a path becomes the renamed name, padded with spaces in front to the path's length, so
/// no column moves (`std::` alone is longer than `__p_`); in a `use`, and an item of a `use std::m::{..}` group, the
/// name is renamed in place, which moves that line's later columns by 4. Comments and strings are left alone
/// `defined`: shadowed_defs of the source (the caller's, which rename_shadowed takes as well: one scan)
pub fn std_paths_to_shadowed(user_src: &str, defined: &[&str], orig: &str, crates: &[String]) -> Option<String> {
    std_paths_to_shadowed_with_spans(user_src, defined, orig, crates, None)
}

pub(crate) fn std_paths_to_shadowed_with_spans(
    user_src: &str, defined: &[&str], orig: &str, crates: &[String], spans: Option<&mut crate::macro_spans::MacroSpans>,
) -> Option<String> {
    std_paths_to_shadowed_in(user_src, defined, orig, crates, spans, &mut crate::front::DepMemo::default())
}

/// std_paths_to_shadowed_with_spans, of a text whose lines are a workspace crate's source (front::DepMemo) by part:
/// the module names the `use`s give, and the replacements, of each part (the dependencies' kept by their text)
pub(crate) fn std_paths_to_shadowed_in(
    user_src: &str, defined: &[&str], orig: &str, crates: &[String], spans: Option<&mut crate::macro_spans::MacroSpans>,
    deps: &mut crate::front::DepMemo,
) -> Option<String> {
    if defined.is_empty() || !(user_src.contains("std::") || user_src.contains("core::") || user_src.contains("alloc::")) {
        return None;
    }
    let whole = || {
        let aliases = if user_src.contains("use") { std_module_aliases(user_src, &crate::lexer::tokenize_shared(user_src.as_bytes()), orig, crates) } else { vec![] };
        shadow_reps(user_src, defined, &aliases)
    };
    let reps = match deps.range(user_src).and_then(|r| shadow_reps_by_part(user_src, defined, orig, crates, deps, r)) {
        Some(reps) => {
            if std::env::var_os("ZUSTC_FRONT_PART_VERIFY").is_some() && reps != whole() {
                panic!("internal: the std paths to shadowed names by part differ from the whole text's");
            }
            reps
        }
        None => whole(),
    };
    if reps.is_empty() {
        return None;
    }
    if let Some(spans) = spans {
        spans.rewrite(reps.iter().map(|(start, end, text)| (*start, *end, text.len())));
    }
    let mut out = String::with_capacity(user_src.len() + 16);
    let mut last = 0;
    for (a, e, t) in reps {
        out.push_str(&user_src[last..a]);
        out.push_str(&t);
        last = e;
    }
    out.push_str(&user_src[last..]);
    Some(out)
}

/// std_paths_to_shadowed's replacements in user_src: (start, end, text), in order
fn shadow_reps(user_src: &str, defined: &[&str], aliases: &[&str]) -> Vec<(usize, usize, String)> {
    let b = user_src.as_bytes();
    let is_id = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    // (an identifier at i: its end)
    let ident_end = |i: usize| {
        let mut e = i;
        while e < b.len() && is_id(b[e]) {
            e += 1;
        }
        e
    };
    let (mut lk, mut ls) = (0usize, LexAt::Code);
    // (the std modules a `use` names, `use std::time;`: `time::Duration` is a std path too. Not after `::`, where the
    // name is a module of another path's, `crate::time::Duration`)
    // Only identifiers followed by a path separator can start a match.
    // Skip separators already consumed by an earlier path or import group.
    let mut reps: Vec<(usize, usize, String)> = vec![];
    let mut resume = 0;
    for sep in memchr::memmem::find_iter(b, b"::") {
        if sep <= resume || !is_id(b[sep - 1]) { continue; }
        let mut i = sep - 1;
        while i > 0 && is_id(b[i - 1]) { i -= 1; }
        if i < resume || !b[i].is_ascii_lowercase() {
            continue;
        }
        if !matches!(&b[i..sep], b"std" | b"core" | b"alloc")
            && (aliases.is_empty() || (i >= 2 && &b[i - 2..i] == b"::") || !aliases.contains(&&user_src[i..sep]))
        {
            continue;
        }
        if lex_to(b, &mut lk, &mut ls, i) != LexAt::Code {
            resume = sep + 2;
            continue;
        }
        // (a leading `::`, `::std::..`, is part of the path)
        let start = if i >= 2 && &b[i - 2..i] == b"::" && (i == 2 || !is_id(b[i - 3])) { i - 2 } else { i };
        // (the modules: lowercase segments, each followed by `::`)
        let mut k = sep + 2;
        loop {
            let e = ident_end(k);
            if e > k && b[k].is_ascii_lowercase() && b[e..].starts_with(b"::") {
                k = e + 2;
            } else {
                break;
            }
        }
        if k < b.len() && b[k] == b'{' {
            // (a `use` group: its items that are such a name, `{Duration as StdDuration, Instant}`, one level deep)
            let mut j = k + 1;
            while j < b.len() && b[j] != b'}' && b[j] != b'{' && b[j] != b';' {
                if is_id(b[j]) && !is_id(b[j - 1]) {
                    let e = ident_end(j);
                    let item_start = b[k + 1..j].iter().rev().find(|c| !c.is_ascii_whitespace()).is_none_or(|&c| c == b',' || c == b'{');
                    if item_start && defined.contains(&&user_src[j..e]) && !b[e..].starts_with(b"::") {
                        reps.push((j, e, format!("__p_{}", &user_src[j..e])));
                    }
                    j = e;
                } else {
                    j += 1;
                }
            }
            resume = j;
            continue;
        }
        let e = ident_end(k);
        if e > k && defined.contains(&&user_src[k..e]) {
            let to = format!("__p_{}", &user_src[k..e]);
            // (an import keeps its path, `use std::time::__p_Duration as StdDuration;`: an alias of a bare name would
            // not be read as one of the prelude's. It moves the line's later columns by 4)
            let mut w = start;
            while w > 0 && b[w - 1].is_ascii_whitespace() {
                w -= 1;
            }
            let in_use = w >= 3 && &b[w - 3..w] == b"use" && (w == 3 || !is_id(b[w - 4]));
            if in_use {
                reps.push((k, e, to));
            } else {
                let pad = (e - start).saturating_sub(to.len());
                reps.push((start, e, format!("{}{to}", " ".repeat(pad))));
            }
        }
        resume = e;
    }
    reps
}

/// A list of names as bytes (names_of)
fn names_bytes<S: AsRef<str>>(names: &[S]) -> Vec<u8> {
    names.iter().map(|n| n.as_ref()).collect::<Vec<_>>().join("\n").into_bytes()
}

fn names_of(b: &[u8]) -> Option<Vec<String>> {
    Some(std::str::from_utf8(b).ok()?.split('\n').filter(|w| !w.is_empty()).map(str::to_string).collect())
}

fn part_key(what: &str, parts: &[&str]) -> crate::key::Key {
    let mut h = crate::key::KeyHasher::new();
    h.add(what);
    // (a part of megabytes, the dependencies', by its text_key: a few times fewer instructions than hashing it here)
    for p in parts {
        if p.len() >= 1 << 16 {
            h.add(&1u8);
            h.add(&crate::key::text_key(p.as_bytes()));
        } else {
            h.add(&0u8);
            h.add(p);
        }
    }
    h.finish()
}

/// shadow_reps of user_src by part (r: the dependencies' part, front::DepMemo::range): the module names the `use`s
/// of each part give (std_module_aliases), and each part's replacements, the dependencies' kept by their text, and
/// those of the text after them too when it is long (DepMemo::tail_key: the items preprocessing hoisted)
fn shadow_reps_by_part(user_src: &str, defined: &[&str], orig: &str, crates: &[String], deps: &mut crate::front::DepMemo, (a, z): (usize, usize)) -> Option<Vec<(usize, usize, String)>> {
    let (oa, oz) = deps.range(orig)?;
    let ranges = deps.interfaces(user_src, a, z)?;
    let tail = deps.tail_key(user_src, z);
    let mut aliases: Vec<String> = vec![];
    if user_src.contains("use") {
        let uses = |t: &str| std_module_uses(t, &crate::lexer::tokenize_shared(t.as_bytes())).into_iter().map(str::to_string).collect::<Vec<_>>();
        let mut uses_b = vec![];
        for &(from, to, _) in &ranges {
            let part = &user_src[from..to];
            let key = part_key("front: std module uses", &[part]);
            uses_b.extend(names_of(&deps.get_or(key, || Some(names_bytes(&uses(part))))?)?);
        }
        let uses_c = match &tail {
            Some(k) => names_of(&deps.get_or(kept_key("front: std module uses after the part", k, b""), || Some(names_bytes(&uses(&user_src[z..]))))?)?,
            None => uses(&user_src[z..]),
        };
        for w in uses(&user_src[..a]).into_iter().chain(uses_b).chain(uses_c) {
            if !aliases.contains(&w) {
                aliases.push(w);
            }
        }
        if !aliases.is_empty() {
            let crates_key = crates.join("\n");
            let mut own_b = vec![];
            for (from, to, _) in deps.interfaces(orig, oa, oz)? {
                let opart = &orig[from..to];
                let key = part_key("front: own modules", &[opart, &crates_key]);
                own_b.extend(names_of(&deps.get_or(key, || Some(names_bytes(&own_modules(opart, crates))))?)?);
            }
            let own_c = match deps.tail_key(orig, oz) {
                Some(k) => names_of(&deps.get_or(kept_key("front: own modules after the part", &k, crates_key.as_bytes()), || {
                    Some(names_bytes(&own_modules(&orig[oz..], crates)))
                })?)?,
                None => own_modules(&orig[oz..], crates),
            };
            let own: Vec<String> = own_modules(&orig[..oa], crates).into_iter().chain(own_b).chain(own_c).collect();
            aliases.retain(|w| !own.contains(w));
        }
    }
    let alias_refs: Vec<&str> = aliases.iter().map(String::as_str).collect();
    // A replacement depends on aliases and shadowing in every module.
    // Compute those globally before reading any per-interface replacements.
    let (defined_key, aliases_key) = (defined.join("\n"), aliases.join("\n"));
    let mut reps = shadow_reps(&user_src[..a], defined, &alias_refs);
    for (from, to, _) in ranges {
        let part = &user_src[from..to];
        let key = part_key("front: std paths to shadowed names", &[part, &defined_key, &aliases_key]);
        let kept = deps.get_or(key, || reps_bytes(&shadow_reps(part, defined, &alias_refs)))?;
        reps.extend(reps_of(&kept, from)?);
    }
    match &tail {
        Some(k) => {
            let extra = [defined_key.as_bytes(), b"\0", aliases_key.as_bytes()].concat();
            let kept = deps.get_or(kept_key("front: std paths to shadowed names after the part", k, &extra), || {
                reps_bytes(&shadow_reps(&user_src[z..], defined, &alias_refs))
            })?;
            reps.extend(reps_of(&kept, z)?);
        }
        None => reps.extend(shadow_reps(&user_src[z..], defined, &alias_refs).into_iter().map(|(x, y, t)| (x + z, y + z, t))),
    }
    Some(reps)
}

/// shadow_reps' replacements as bytes (each start, end and text's length, then the text)
fn reps_bytes(reps: &[(usize, usize, String)]) -> Option<Vec<u8>> {
    let mut b = vec![];
    for (x, y, t) in reps {
        b.extend_from_slice(&u32::try_from(*x).ok()?.to_le_bytes());
        b.extend_from_slice(&u32::try_from(*y).ok()?.to_le_bytes());
        b.extend_from_slice(&u32::try_from(t.len()).ok()?.to_le_bytes());
        b.extend_from_slice(t.as_bytes());
    }
    Some(b)
}

/// The replacements of reps_bytes, moved by at
fn reps_of(mut r: &[u8], at: usize) -> Option<Vec<(usize, usize, String)>> {
    let mut reps = vec![];
    while !r.is_empty() {
        let n = |r: &mut &[u8]| -> Option<usize> {
            let (x, rest) = r.split_at_checked(4)?;
            *r = rest;
            Some(u32::from_le_bytes(x.try_into().ok()?) as usize)
        };
        let (x, y, len) = (n(&mut r)?, n(&mut r)?, n(&mut r)?);
        let (t, rest) = r.split_at_checked(len)?;
        r = rest;
        reps.push((x + at, y + at, String::from_utf8(t.to_vec()).ok()?));
    }
    Some(reps)
}

/// The source calls `.get(..)` with a range, `s.get(2..)`: a `..` before the call's `)`
fn get_of_range(src: &str) -> bool {
    crate::lexer::match_indices_mm(src, ".get(").any(|(i, _)| {
        let rest = &src[i + 5..];
        let end = rest.find(')').unwrap_or(rest.len()).min(80);
        rest.get(..end).is_some_and(|a| a.contains(".."))
    })
}

/// The source names `Box::new` / `Box::as_ref` / `Box::as_mut` as a value: no `(` (nor a turbofish) after it
fn box_fn_value(src: &str) -> bool {
    let b = src.as_bytes();
    ["Box::new", "Box::as_ref", "Box::as_mut", "Box::into_raw"].iter().any(|pat| {
        crate::lexer::match_indices_mm(src, pat).any(|(i, _)| {
            let mut j = i + pat.len();
            // (a longer name, `Box::new_uninit`, is another)
            if j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
                return false;
            }
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            j < b.len() && b[j] != b'(' && b[j] != b':'
        })
    })
}

/// Whether the source has a type's associated function path, allowing turbofish and trivia.
/// `String::from('c')` / `String::from(&mut s[..])`: an argument that the inherent `String::from(&str)` does not take,
/// a char literal or a mutable reference, so one of String's From impls (`__string_from`)
fn string_from_other_argument(scan: &mut PreludeScan<'_>) -> bool {
    scan.any_at_by_part("String::from of a char or a mutable reference", "String::from(", &|text, k| {
        let b = text.as_bytes();
        if k > 0 && (b[k - 1].is_ascii_alphanumeric() || b[k - 1] == b'_' || b[k - 1] == b':') {
            return false;
        }
        let rest = text[k + "String::from(".len()..].trim_start();
        rest.starts_with('\'') || rest.strip_prefix('&').is_some_and(|r| r.trim_start().starts_with("mut "))
    })
}

/// `String::from(c)` of a char `c`, or `.map(String::from)` of chars: an argument that is no string literal nor
/// reference, or the fn as a value, in a program that has chars (`.chars()`, `: char`), so `From<char>` of String's
/// From impls (`__string_from`) may be the one
fn string_from_of_chars(scan: &mut PreludeScan<'_>) -> bool {
    ["chars()", ": char", "-> char", "as char", "char_indices", "<char>", "&char", "MAIN_SEPARATOR"].into_iter().any(|h| scan.has(h))
        && scan.any_at_by_part("String::from of a value that may be a char", "String::from", &|text, k| {
            let b = text.as_bytes();
            if k > 0 && (b[k - 1].is_ascii_alphanumeric() || b[k - 1] == b'_' || b[k - 1] == b':') {
                return false;
            }
            let rest = text[k + "String::from".len()..].trim_start();
            match rest.strip_prefix('(') {
                Some(argument) => {
                    let argument = argument.trim_start();
                    !argument.starts_with(['"', '&', ')']) && !argument.starts_with("r\"") && !argument.starts_with("r#")
                }
                None => rest.starts_with([')', ',']),
            }
        })
}

fn type_function_path(scan: &mut PreludeScan<'_>, owner: &str, function: &str) -> bool {
    scan.any_at_by_part(&format!("a path to a type's function {owner}::{function}"), owner, &|text, k| type_function_path_at(text, k, owner, function))
}

/// Whether the match of owner at k in text is the path type_function_path looks for
fn type_function_path_at(text: &str, k: usize, owner: &str, function: &str) -> bool {
    let b = text.as_bytes();
    // (white space and comments between the path's tokens, as the parser skips them: `Box /* c */ ::from`)
    let ws = |mut i: usize| {
        loop {
            if i >= b.len() {
                return b.len();
            }
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if b[i..].starts_with(b"//") {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            } else if b[i..].starts_with(b"/*") {
                let mut d = 0;
                while i < b.len() {
                    if b[i..].starts_with(b"/*") {
                        d += 1;
                        i += 2;
                    } else if b[i..].starts_with(b"*/") {
                        d -= 1;
                        i += 2;
                        if d == 0 {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            } else {
                return i;
            }
        }
    };
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let colons = |i: usize| (b.get(i) == Some(&b':') && b.get(i + 1) == Some(&b':')).then_some(i + 2);
    let is_path = |k| {
        let end = k + owner.len();
        if k > 0 && word(b[k - 1]) || b.get(end).is_some_and(|&c| word(c)) {
            return false;
        }
        let Some(mut i) = colons(ws(end)) else { return false };
        i = ws(i);
        if b.get(i) == Some(&b'<') {
            // (to its closing `>`, past comments (`<[u8 /* > */]>`); none: no turbofish, no path)
            let mut d = 0;
            let mut closed = false;
            while i < b.len() {
                i = ws(i);
                match b.get(i) {
                    Some(b'<') => d += 1,
                    Some(b'>') => {
                        d -= 1;
                        if d == 0 {
                            closed = true;
                            break;
                        }
                    }
                    Some(_) => {}
                    None => break,
                }
                i += 1;
            }
            if !closed {
                return false;
            }
            let Some(j) = colons(ws(i + 1)) else { return false };
            i = ws(j);
        }
        b[i..].starts_with(function.as_bytes()) && !b.get(i + function.len()).is_some_and(|&c| word(c))
    };
    is_path(k)
}

/// The prelude function used for a standard PartialOrd method item.
pub fn partial_order_fn(name: &str) -> Option<&'static str> {
    Some(match name {
        "lt" => "__exr_lt_m",
        "le" => "__exr_le_m",
        "gt" => "__exr_gt_m",
        "ge" => "__exr_ge_m",
        _ => return None,
    })
}

fn has_fmt_write(source: &str) -> bool {
    crate::lexer::may_have_module_function(source, "fmt", "write") && has_module_function(source, b"fmt", b"write")
}

fn has_fs_copy(source: &str) -> bool {
    crate::lexer::may_have_module_function(source, "fs", "copy") && has_module_function(source, b"fs", b"copy")
}

fn has_env_mutation(source: &str) -> bool {
    ["set_var", "remove_var"].iter().any(|name| {
        crate::lexer::may_have_module_function(source, "env", name) && has_module_function(source, b"env", name.as_bytes())
    })
}

#[inline]
fn has_module_function(source: &str, module: &[u8], function: &[u8]) -> bool {
    let bytes = source.as_bytes();
    let tokens = crate::lexer::tokenize_shared(bytes);
    let text = |i: usize| tokens.get(i).map_or(&b""[..], |&(_, at, end)| &bytes[at..end]);
    let function_at = |i: usize| {
        text(i) == function || (text(i) == b"r" && text(i + 1) == b"#" && text(i + 2) == function
            && tokens[i].2 == tokens[i + 1].1 && tokens[i + 1].2 == tokens[i + 2].1)
    };
    (0..tokens.len()).any(|i| {
        if text(i) != module || text(i + 1) != b":" || text(i + 2) != b":" {
            return false;
        }
        if text(i + 3) == b"{" {
            return (i + 4..tokens.len()).take_while(|&j| text(j) != b"}")
                .any(|j| matches!(text(j - 1), b"{" | b",") && function_at(j));
        }
        function_at(i + 3)
    })
}

pub fn select(user_src: &str, user_items: &[SrcItem]) -> String {
    select_with(user_src, user_items, &mut SelectCache::default())
}

/// What each item gave: the names it matched and whether it has an iterator chain (item hash → result).
/// An LSP / incremental build does not rescan the items that did not change
#[derive(Default)]
pub struct SelectCache {
    map: crate::fxhash::FxMap<crate::key::Key, (Vec<&'static str>, bool)>,
    /// (item hash, hash of the check) → whether the check holds on the item's text (PreludeScan)
    scan: crate::fxhash::FxMap<(crate::key::Key, u64), bool>,
    /// The number of user items in the last selection (the items after them are the prelude's)
    pub user_items: usize,
    /// The source has std paths std_paths_to_shadowed rewrote to `__p_Name`: such identifiers are looked at (asked
    /// of every identifier only then)
    pub shadow_paths: bool,
    /// The items of the last selection's text, as lexer::split would give them (positions in that text): the
    /// prelude's, moved to where the text has them (None when the selection is empty). What front::with_prelude_in
    /// appends, without splitting the text again
    pub items: Option<Vec<SrcItem>>,
    /// The last selection's source writes `vec::Drain` (std_vec_drain)
    pub vec_drain: bool,
    /// User items name a standard trait with a known associated type declaration.
    pub associated_trait: bool,
}

/// Names and a flag as bytes: the flag, then each name and a newline
fn names_bytes_with(names: &[&str], flag: bool) -> Vec<u8> {
    let mut b = vec![flag as u8];
    for n in names {
        b.extend_from_slice(n.as_bytes());
        b.push(b'\n');
    }
    b
}

/// names_bytes_with read back
fn names_with_of(b: &[u8]) -> Option<(Vec<&str>, bool)> {
    let (&flag, rest) = b.split_first()?;
    let text = std::str::from_utf8(rest).ok()?;
    let names = text.strip_suffix('\n').map_or(vec![], |t| t.split('\n').collect());
    (flag <= 1).then_some((names, flag == 1))
}

/// Checks each item instead of the whole user source (`contains` and so on), keeping results by item hash.
/// Text outside the items (such as a leading `#![no_std]`) is checked directly. LSP skips unchanged items
/// The most items PreludeScan::any asks one by one (keeping each one's answer); a source of more is read whole
const ANY_BY_ITEM: usize = 64;

struct PreludeScan<'a> {
    src: &'a str,
    spans: Vec<(usize, usize, crate::key::Key)>,
    /// The text outside the items (joined with newlines)
    gaps: String,
    memo: &'a mut crate::fxhash::FxMap<(crate::key::Key, u64), bool>,
    /// where each byte that is not white space is (built at the first `has` of a large source)
    /// (lowercase letters too: an all-lowercase pattern (`stdout`, `dyn`) would otherwise read the whole source)
    idx: Option<ByteIdx>,
    /// Whether the source has a macro's expansion, whose paths are spaced (`std  ::  io  ::  Error`): asked once, at
    /// the first `has` of a path that finds nothing
    spaced: Option<bool>,
    /// Whether the source has paths spaced by one space, `env :: var` (tracing-subscriber's `feature! { .. }` bodies)
    spaced_one: Option<bool>,
    /// The dependencies' part of a workspace crate's source (front::DepMemo): has_text looks in the rest, and keeps
    /// what it finds in the part by the part's text
    part: Option<ScanPart<'a>>,
    /// What has_text found for each pattern it was asked
    found: crate::fxhash::FxMap<String, bool>,
}

/// The dependencies' part of PreludeScan's source: its range, its text's key and the memo that keeps what it has
struct ScanPart<'a> {
    a: usize,
    z: usize,
    key: crate::key::Key,
    deps: &'a mut crate::front::DepMemo,
    /// The key of the text after the part (z to the end, DepMemo::tail_key): what is found in it kept by its text
    /// too, when it is long
    tail: Option<crate::key::Key>,
    /// Chunks end at complete interface boundaries. Keep whole-part keys
    /// for predicates that relate names from different interfaces.
    chunks: Vec<ScanChunk>,
    /// The byte indexes of the text before the part and after it (each built at the first pattern that reads it)
    before: Option<ByteIdx>,
    after: Option<ByteIdx>,
    /// The ranges of the text after the part hoisted out of a dependency's lines (deps_hoisted): built at the first
    /// pattern has_crate looks for
    deps_tail: Option<Vec<(usize, usize)>>,
}

impl ScanPart<'_> {
    /// Hoisted items after a dependency block are often unchanged across
    /// app edits. The index and the hoist ranges are only needed on a miss.
    fn has_tail(&mut self, src: &str, pat: &[u8], own_only: bool) -> bool {
        let tail = &src[self.z..];
        let own_lines = self.deps.own_lines;
        let mut find = || {
            let bytes = tail.as_bytes();
            let index = self.after.get_or_insert_with(|| ByteIdx::new(bytes));
            if !own_only {
                return index.contains(bytes, pat).unwrap_or_else(|| memchr::memmem::find(bytes, pat).is_some());
            }
            let skip = self.deps_tail.get_or_insert_with(|| deps_hoisted(tail, own_lines));
            let own = |at: usize| {
                let i = skip.partition_point(|&(lo, _)| lo <= at);
                i == 0 || at >= skip[i - 1].1
            };
            index.any_match(bytes, pat, own).unwrap_or_else(|| memchr::memmem::find_iter(bytes, pat).any(own))
        };
        let Some(text) = self.tail else { return find() };
        let key = if own_only {
            // Identical marks may belong to a different crate when the
            // boundary moves. Include it only for ownership-sensitive scans.
            let mut h = crate::key::KeyHasher::new();
            h.add("prelude scan: own hoisted items");
            h.add(&text);
            h.add(&own_lines);
            h.add(pat);
            h.finish()
        } else {
            kept_key("prelude scan: the text after the dependencies' part has", &text, pat)
        };
        self.deps.get_bool(key, find)
    }
}

#[test]
fn cached_hoist_matches_respect_ownership_and_text() {
    let mut deps = crate::front::DepMemo::default();
    deps.on = true;
    deps.newlines = 3;
    let source = format!("root\nsecond\n{}\n/*zust:line=2*/struct Marker;\n{}", " ".repeat(1 << 18), " ".repeat(1 << 14));
    let mut memo = Default::default();
    for (lines, expected, warm) in [(1, false, false), (1, false, true), (2, true, false), (2, true, true)] {
        deps.own_lines = lines;
        let mut scan = PreludeScan::new(&source, &[], &mut memo).by_part(Some(&mut deps));
        assert!(scan.has_own("Marker"));
        assert_eq!(scan.has_crate("Marker"), expected);
        if warm {
            let part = scan.part.unwrap();
            assert!(part.after.is_none() && part.deps_tail.is_none());
        }
    }
    let edited = source.replace("Marker", "Change");
    let mut scan = PreludeScan::new(&edited, &[], &mut memo).by_part(Some(&mut deps));
    assert!(!scan.has_own("Marker") && !scan.has_crate("Marker"));
    assert!(scan.has_own("Change") && scan.has_crate("Change"));
}

struct ScanChunk {
    a: usize,
    z: usize,
    key: crate::key::Key,
    idx: Option<ByteIdx>,
}

/// The ranges of t, the text after a workspace crate's dependencies' part, of the items preprocessing hoisted out of a
/// dependency's lines: those whose mark (prep::HOIST_MARK, `/*zust:line=12*/`) names a line past own_lines, each to
/// the next mark. In order
fn deps_hoisted(t: &str, own_lines: usize) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut open: Option<usize> = None;
    for i in crate::prep::hoist_mark_starts(t) {
        if let Some(lo) = open.take() {
            out.push((lo, i));
        }
        let line = t.as_bytes()[i + crate::prep::HOIST_MARK.len()..].iter().take_while(|b| b.is_ascii_digit())
            .fold(0usize, |n, &b| n.saturating_mul(10).saturating_add((b - b'0') as usize));
        if line > own_lines {
            open = Some(i);
        }
    }
    if let Some(lo) = open {
        out.push((lo, t.len()));
    }
    out
}

/// The key of what `what` gives for a text by its key, and extra
fn kept_key(what: &str, text: &crate::key::Key, extra: &[u8]) -> crate::key::Key {
    let mut h = crate::key::KeyHasher::new();
    h.add(what);
    h.add(text);
    h.add(extra);
    h.finish()
}

/// the positions of each indexed byte, in order (`start[b]..start[b + 1]` of `pos`)
struct ByteIdx {
    start: Vec<u32>,
    pos: Vec<u32>,
}

fn indexed_byte(b: u8) -> bool {
    !(b == b' ' || b == b'\n' || b == b'\t' || b >= 0x80)
}

impl ByteIdx {
    fn new(src: &[u8]) -> ByteIdx {
        let mut start = vec![0u32; 257];
        for &b in src {
            start[b as usize + 1] += 1;
        }
        for b in 0..256 {
            if !indexed_byte(b as u8) {
                start[b + 1] = 0;
            }
            start[b + 1] += start[b];
        }
        let mut pos = vec![0u32; start[256] as usize];
        let mut at = start.clone();
        for (i, &b) in src.iter().enumerate() {
            if indexed_byte(b) {
                pos[at[b as usize] as usize] = i as u32;
                at[b as usize] += 1;
            }
        }
        ByteIdx { start, pos }
    }

    /// src.contains(pat), looking only where pat's rarest indexed byte is (None: pat has no indexed byte)
    fn contains(&self, src: &[u8], pat: &[u8]) -> Option<bool> {
        self.any_match(src, pat, |_| true)
    }

    fn any_match(&self, src: &[u8], pat: &[u8], mut accept: impl FnMut(usize) -> bool) -> Option<bool> {
        let (j, b) = pat
            .iter()
            .enumerate()
            .filter(|(_, b)| indexed_byte(**b))
            .min_by_key(|(_, b)| self.start[**b as usize + 1] - self.start[**b as usize])?;
        let ps = &self.pos[self.start[*b as usize] as usize..self.start[*b as usize + 1] as usize];
        let check_offset = if j == 0 { pat.len() - 1 } else { 0 };
        Some(ps.iter().any(|&p| {
            let p = p as usize;
            if p < j {
                return false;
            }
            let start = p - j;
            src.len() - start >= pat.len()
                && src[start + check_offset] == pat[check_offset]
                && &src[start..start + pat.len()] == pat
                && accept(start)
        }))
    }
}

impl<'a> PreludeScan<'a> {
    fn new(src: &'a str, user_items: &[SrcItem], memo: &'a mut crate::fxhash::FxMap<(crate::key::Key, u64), bool>) -> PreludeScan<'a> {
        let mut spans: Vec<(usize, usize, crate::key::Key)> = user_items.iter().map(|it| (it.start, it.end, it.hash)).collect();
        spans.sort_by_key(|x| x.0);
        // (only `any` of a source of a few items reads them, item by item: a larger one is read whole, or by part)
        let mut gaps = String::new();
        if spans.len() <= ANY_BY_ITEM {
            let mut at = 0;
            for &(a, b, _) in &spans {
                if a > at && !src[at..a].trim().is_empty() {
                    gaps.push_str(&src[at..a]);
                    gaps.push('\n');
                }
                at = at.max(b);
            }
            if at < src.len() {
                gaps.push_str(&src[at..]);
            }
        }
        // (drop the old records when too many pile up)
        if memo.len() > 1 << 20 {
            memo.clear();
        }
        PreludeScan { src, spans, gaps, memo, idx: None, spaced: None, spaced_one: None, part: None, found: Default::default() }
    }

    /// Looks for a text by part: the dependencies' part (deps.range) by what was kept for it
    fn by_part(mut self, deps: Option<&'a mut crate::front::DepMemo>) -> Self {
        if let Some(deps) = deps
            && self.src.len() >= 1 << 18
            && let Some((a, z)) = deps.range(self.src)
            && a < z
        {
            let key = crate::key::text_key(&self.src.as_bytes()[a..z]);
            let tail = deps.tail_key(self.src, z);
            // Amortize each pattern lookup over a group of small crates.
            let mut chunks = vec![];
            let mut start = a;
            if let Some(ranges) = deps.interfaces(self.src, a, z) {
                for (_, end, _) in ranges {
                    if end < z && end - start >= 128 * 1024 {
                        // An item spanning the split would not be accounted
                        // for by either chunk's item-name set.
                        let i = self.spans.partition_point(|span| span.0 < end);
                        if i > 0 && self.spans[i - 1].1 > end { continue; }
                        let key = crate::key::text_key(&self.src.as_bytes()[start..end]);
                        chunks.push(ScanChunk { a: start, z: end, key, idx: None });
                        start = end;
                    }
                }
            }
            let last = if start == a { key } else { crate::key::text_key(&self.src.as_bytes()[start..z]) };
            chunks.push(ScanChunk { a: start, z, key: last, idx: None });
            self.part = Some(ScanPart { a, z, key, tail, deps, chunks, before: None, after: None, deps_tail: None });
        }
        self
    }

    /// Combine the item-name sets and the iterator-chain flags of all
    /// chunks. The caller inserts the names into a set, in source order.
    fn kept_names(&mut self, extra: &[u8], make: impl Fn((usize, usize)) -> Option<Vec<u8>>) -> Option<(usize, usize, Vec<u8>)> {
        let part = self.part.as_mut()?;
        let mut names = vec![0];
        for chunk in &part.chunks {
            let key = kept_key("prelude selection: the dependencies' items' names", &chunk.key, extra);
            let b = part.deps.get_or(key, || make((chunk.a, chunk.z)))?;
            let (&chain, text) = b.split_first()?;
            names[0] |= chain;
            names.extend_from_slice(text);
        }
        Some((part.a, part.z, names))
    }

    /// What make gives for the text after the dependencies' part, kept by its text when it is long (ScanPart::tail):
    /// (z, the source's end, the bytes). None without a part or such a text
    fn kept_for_tail(&mut self, what: &str, extra: &[u8], make: impl FnOnce((usize, usize)) -> Option<Vec<u8>>) -> Option<(usize, usize, Vec<u8>)> {
        let part = self.part.as_mut()?;
        let key = kept_key(what, part.tail.as_ref()?, extra);
        let (z, e) = (part.z, self.src.len());
        Some((z, e, part.deps.get_or(key, || make((z, e)))?))
    }

    /// has_text by part (None without one): the text before and after the dependencies' part, and across its ends,
    /// read; the part's answer kept by its text
    fn has_text_by_part(&mut self, pat: &str) -> Option<bool> {
        let part = self.part.as_mut()?;
        let (src, p) = (self.src.as_bytes(), pat.as_bytes());
        if p.is_empty() {
            return None;
        }
        let (a, z, n) = (part.a, part.z, p.len() - 1);
        let found = |h: &[u8]| memchr::memmem::find(h, p).is_some();
        let found_in = |idx: &ByteIdx, h: &[u8]| idx.contains(h, p).unwrap_or_else(|| found(h));
        let before = part.before.get_or_insert_with(|| ByteIdx::new(&src[..a]));
        // (a match across an end starts within n bytes before it and ends within n after it)
        if found_in(before, &src[..a])
            || found(&src[a.saturating_sub(n)..(a + n).min(src.len())])
            || found(&src[z.saturating_sub(n)..(z + n).min(src.len())])
        {
            return Some(true);
        }
        if part.has_tail(self.src, p, false) {
            return Some(true);
        }
        let deps = &mut part.deps;
        for chunk in &mut part.chunks {
            let (start, end) = (chunk.a, chunk.z);
            // An internal boundary follows a newline. A pattern without
            // one is wholly within a chunk, even when the pattern is long.
            if start != a && p.contains(&b'\n') && found(&src[start.saturating_sub(n)..(start + n).min(z)]) {
                return Some(true);
            }
            let key = kept_key("prelude scan: the dependencies' part has", &chunk.key, p);
            if deps.get_bool(key, || {
                let text = &src[start..end];
                let idx = chunk.idx.get_or_insert_with(|| ByteIdx::new(text));
                found_in(idx, text)
            }) { return Some(true); }
        }
        Some(false)
    }

    /// any by part (None without one): f on the text before the dependencies' part and after it, and f's answer on
    /// the part kept by its text and key. (The part's ends are item boundaries: as any asks a small source item by
    /// item, a match across them does not count)
    fn any_by_part(&mut self, key: &str, f: &dyn Fn(&str) -> bool) -> Option<bool> {
        let src = self.src;
        let part = self.part.as_mut()?;
        let (a, z) = (part.a, part.z);
        if f(&src[..a]) {
            return Some(true);
        }
        // (the text after the part: f's answer kept by its text, when it is kept so)
        let after = match &part.tail {
            Some(t) => {
                let kept = part.deps.get_or(kept_key("prelude scan: the text after the dependencies' part any", t, key.as_bytes()), || Some(vec![f(&src[z..]) as u8]))?;
                let found = kept.first() == Some(&1);
                if std::env::var_os("ZUSTC_FRONT_PART_VERIFY").is_some() && found != f(&src[z..]) {
                    panic!("internal: the prelude scan's kept answer for the text after the dependencies' part differs for {key:?}");
                }
                found
            }
            None => f(&src[z..]),
        };
        if after {
            return Some(true);
        }
        let k = {
            let mut h = crate::key::KeyHasher::new();
            h.add("prelude scan: the dependencies' part any");
            h.add(&part.key);
            h.add(key);
            h.finish()
        };
        let kept = part.deps.get_or(k, || Some(vec![f(&src[a..z]) as u8]))?;
        let found = kept.first() == Some(&1);
        if std::env::var_os("ZUSTC_FRONT_PART_VERIFY").is_some() && found != f(&src[a..z]) {
            panic!("internal: the prelude scan's kept answer for the dependencies' part differs for {key:?}");
        }
        Some(found)
    }

    /// The names f finds in the source, in order: by part where it has one (f on the text before the dependencies'
    /// part and after it, and f's names in the part kept by its text and key, as any_by_part keeps its answers).
    /// The part's ends are item boundaries, which no name f finds spans. ZUSTC_FRONT_PART_VERIFY compares them with
    /// f's on the whole text
    fn names_by_part(&mut self, key: &str, f: &dyn Fn(&str) -> Vec<&str>) -> Vec<String> {
        let src = self.src;
        let owned = |v: Vec<&str>| v.into_iter().map(str::to_owned).collect::<Vec<String>>();
        let Some(part) = self.part.as_mut() else { return owned(f(src)) };
        let (a, z) = (part.a, part.z);
        let to_bytes = |v: Vec<&str>| Some(v.join("\n").into_bytes());
        let of_bytes = |b: Vec<u8>| -> Vec<String> {
            if b.is_empty() { vec![] } else { String::from_utf8_lossy(&b).split('\n').map(str::to_owned).collect() }
        };
        let mut out = owned(f(&src[..a]));
        let k = kept_key("prelude scan: the dependencies' part names", &part.key, key.as_bytes());
        match part.deps.get_or(k, || to_bytes(f(&src[a..z]))) {
            Some(b) => out.extend(of_bytes(b)),
            None => out.extend(owned(f(&src[a..z]))),
        }
        let after = match &part.tail {
            Some(t) => part.deps.get_or(kept_key("prelude scan: the text after the dependencies' part names", t, key.as_bytes()), || to_bytes(f(&src[z..]))).map(of_bytes),
            None => None,
        };
        out.extend(after.unwrap_or_else(|| owned(f(&src[z..]))));
        if std::env::var_os("ZUSTC_FRONT_PART_VERIFY").is_some() && out != owned(f(src)) {
            panic!("internal: the prelude scan's kept names by part differ for {key:?}");
        }
        out
    }

    /// Whether f is true of the items (the source's, in order): by part where the source has one (f of the items
    /// before the dependencies' part and after it, and f's answer of the part's kept by its text and key: the part's
    /// items are the same at the same text). ZUSTC_FRONT_PART_VERIFY compares it with f of all of them
    fn items_any_by_part(&mut self, key: &str, items: &[SrcItem], f: &dyn Fn(&[SrcItem]) -> bool) -> bool {
        let Some(part) = self.part.as_mut() else { return f(items) };
        let (a, z) = (part.a, part.z);
        let (i, j) = (items.partition_point(|it| it.start < a), items.partition_point(|it| it.start < z));
        if items[i..j].last().is_some_and(|it| it.end > z) {
            return f(items);
        }
        let mut lo = i;
        let found = f(&items[..i]) || f(&items[j..]) || part.chunks.iter().any(|chunk| {
            let hi = lo + items[lo..j].partition_point(|it| it.start < chunk.z);
            let slice = &items[lo..hi];
            lo = hi;
            let k = kept_key("prelude scan: the dependencies' part's items any", &chunk.key, key.as_bytes());
            part.deps.get_bool(k, || f(slice))
        });
        if std::env::var_os("ZUSTC_FRONT_PART_VERIFY").is_some() && found != f(items) {
            panic!("internal: the prelude scan's kept answer of the dependencies' part's items differs for {key:?}");
        }
        found
    }

    /// f of the whole source, by part where it has one (any_by_part: f's answer for the dependencies' part kept)
    fn whole_by_part(&mut self, key: &str, f: &dyn Fn(&str) -> bool) -> bool {
        self.any_by_part(key, f).unwrap_or_else(|| f(self.src))
    }

    /// any, when f can be true only where one of `pre` is in the source (looked up in the byte index first: most of
    /// these are in no source, and f reads all of it)
    fn any_pre(&mut self, key: &str, pre: &[&str], f: &dyn Fn(&str) -> bool) -> bool {
        if self.src.len() >= 1 << 18 && !pre.iter().any(|p| self.has(p)) {
            return false;
        }
        self.any(key, f)
    }

    /// Whether f is true on some item (or outside the items). key is f's name (the key the results are kept by)
    fn any(&mut self, key: &str, f: &dyn Fn(&str) -> bool) -> bool {
        // (one look at the whole source, as `has` does: running f on every item was 12% of a no-op build of a
        // large program, and the memo only helps an LSP edit)
        if self.spans.len() > ANY_BY_ITEM {
            return self.any_by_part(key, f).unwrap_or_else(|| f(self.src));
        }
        let mut kh: u64 = 0xcbf2_9ce4_8422_2325;
        for &c in key.as_bytes() {
            kh = (kh ^ c as u64).wrapping_mul(0x0100_0000_01b3);
        }
        if !self.gaps.is_empty() && f(&self.gaps) {
            return true;
        }
        for &(a, b, h) in &self.spans {
            let hit = match self.memo.get(&(h, kh)) {
                Some(&x) => x,
                None => {
                    let x = f(&self.src[a..b]);
                    self.memo.insert((h, kh), x);
                    x
                }
            };
            if hit {
                return true;
            }
        }
        false
    }

    /// (the same as asking every item and the text between them, except for a match across an item boundary: one
    /// search of the whole source is cheaper than a memo per item, even when only one item changed)
    /// (a large source is searched through its byte index: most patterns are not there, and each such search would
    /// read the whole source)
    fn has(&mut self, pat: &str) -> bool {
        if self.has_text(pat) {
            return true;
        }
        // (a path in a macro's expansion is spaced, `std  ::  io  ::  Error` for `std::io::Error` (getrandom's
        // `cfg_if! { .. std::io::Error::from_raw_os_error(e) .. }`): looked for so too, where the source has one)
        if !pat.contains("::") {
            return false;
        }
        if *self.spaced.get_or_insert_with(|| memchr::memmem::find(self.src.as_bytes(), b"  ::  ").is_some()) && self.has_text(&pat.replace("::", "  ::  ")) {
            return true;
        }
        // (or by one space: `env :: var ("NO_COLOR")` of tracing-subscriber's fmt_layer.rs, in a `feature! { .. }`)
        *self.spaced_one.get_or_insert_with(|| memchr::memmem::find(self.src.as_bytes(), b" :: ").is_some()) && self.has_text(&pat.replace("::", " :: "))
    }

    /// Whether the program's own text has `pat`: the text outside the dependencies' part, where the source has one (a
    /// workspace crate's, whose dependencies' signatures and generic bodies name std's types), else the whole text
    fn has_own(&mut self, pat: &str) -> bool {
        let Some(part) = self.part.as_mut() else { return self.has(pat) };
        let (src, p) = (self.src.as_bytes(), pat.as_bytes());
        if p.is_empty() {
            return true;
        }
        let a = part.a;
        let found = |h: &[u8]| memchr::memmem::find(h, p).is_some();
        let before = part.before.get_or_insert_with(|| ByteIdx::new(&src[..a]));
        if before.contains(&src[..a], p).unwrap_or_else(|| found(&src[..a])) {
            return true;
        }
        part.has_tail(self.src, p, false)
    }

    /// Whether the crate's own text has `pat`: its own lines, before the dependencies' part, and of the items
    /// preprocessing hoists after the part, those hoisted out of its own lines (not deps_hoisted), not a dependency's (serde's
    /// `struct NonZeroVisitor` out of a fn body of its interface, which names NonZero and `|`). The whole text where the
    /// source has no such part, as has_own
    fn has_crate(&mut self, pat: &str) -> bool {
        let whole = self.src;
        let Some(part) = self.part.as_mut() else { return self.has(pat) };
        let (src, p) = (whole.as_bytes(), pat.as_bytes());
        if p.is_empty() {
            return true;
        }
        let a = part.a;
        let before = part.before.get_or_insert_with(|| ByteIdx::new(&src[..a]));
        if before.contains(&src[..a], p).unwrap_or_else(|| memchr::memmem::find(&src[..a], p).is_some()) {
            return true;
        }
        part.has_tail(whole, p, true)
    }

    /// Whether the crate's own text may have `pat`: has_crate where the source has a dependencies' part, else true (the
    /// caller's search of the whole text decides). For what only the crate's own text asks for, as a type's std name
    /// that a dependency writes of its own (serde_json's `Map`)
    fn crate_may_have(&mut self, pat: &str) -> bool {
        self.part.is_none() || self.has_crate(pat)
    }

    /// Whether the program's own text (as has_own reads it) has one of `ops` between two operands written without
    /// spaces, `a|b`, `x-1`: a word character, `)` or `]` before it, and a word character, `(` or `&` after it (not a
    /// doubled one, `&&`, `||`). Not in a line comment or a string that starts on the same line: `// pseudo-random`,
    /// `"utf-8"`. Not inlined: select_with_in calls it for few programs, and its loops inlined there cost every program
    /// some instructions
    #[inline(never)]
    fn has_own_unspaced_op(&mut self, ops: &[u8]) -> bool {
        let src = self.src.as_bytes();
        let ranges = match &self.part {
            Some(part) => [(0, part.a), (part.z, src.len())],
            None => [(0, src.len()), (0, 0)],
        };
        let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        // (the text of the line before `i`: a `//` in it, or an odd count of the quotes not escaped)
        let in_comment_or_string = |i: usize| {
            let line = &src[memchr::memrchr(b'\n', &src[..i]).map_or(0, |n| n + 1)..i];
            memchr::memmem::find(line, b"//").is_some()
                || line.iter().enumerate().filter(|&(k, &b)| b == b'"' && (k == 0 || line[k - 1] != b'\\')).count() % 2 == 1
        };
        ranges.iter().any(|&(lo, hi)| {
            ops.iter().any(|&op| {
                memchr::memchr_iter(op, &src[lo..hi]).any(|k| {
                    let i = lo + k;
                    i > 0 && i + 1 < src.len() && {
                        let (before, after) = (src[i - 1], src[i + 1]);
                        before != op && after != op && (word(before) || before == b')' || before == b']') && (word(after) || after == b'(' || after == b'&')
                    } && !in_comment_or_string(i)
                })
            })
        })
    }

    /// Whether the source is one has_text indexes (any_text_match then finds its matches as fast as `any` reads it)
    fn large(&self) -> bool {
        self.src.len() >= 1 << 14
    }

    /// (the source does not change while the prelude is selected: a pattern asked again, as a rule that runs for each
    /// item of a kind or each round of the selection asks it, is answered by what was found)
    fn has_text(&mut self, pat: &str) -> bool {
        if let Some(&found) = self.found.get(pat) {
            return found;
        }
        let found = self.search_text(pat);
        self.found.insert(pat.to_owned(), found);
        found
    }

    fn search_text(&mut self, pat: &str) -> bool {
        if let Some(found) = self.has_text_by_part(pat) {
            if std::env::var_os("ZUSTC_FRONT_PART_VERIFY").is_some() && found != self.src.contains(pat) {
                panic!("internal: the prelude scan by part differs from the whole text's for {pat:?}");
            }
            return found;
        }
        // (the index costs two passes over the source; a selection asks ~100 patterns, each a whole pass without it:
        // past a few pages, the index is the cheaper)
        if self.src.len() < 1 << 14 {
            return self.src.contains(pat);
        }
        let src = self.src.as_bytes();
        let idx = self.idx.get_or_insert_with(|| ByteIdx::new(src));
        match idx.contains(src, pat.as_bytes()) {
            Some(x) => x,
            None => self.src.contains(pat),
        }
    }

    /// Whether accept is true at a match of pat (overlapping ones too, as any_text_match), by part where the source
    /// has one: the matches before the dependencies' part and across its ends looked at in the whole text, and
    /// accept's answer at the part's matches, in the part's text alone, kept by the part's text and key (accept's
    /// name); the text after the part's by its text, when it is kept so (ScanPart::tail). accept reads the text it is
    /// given around the match: the part's ends are item boundaries, which the paths and calls it reads do not cross.
    /// ZUSTC_FRONT_PART_VERIFY compares the answer with the whole text's
    fn any_at_by_part(&mut self, key: &str, pat: &str, accept: &dyn Fn(&str, usize) -> bool) -> bool {
        let src = self.src;
        // (the matches that start at lo..hi of t)
        let scan = |t: &str, lo: usize, hi: usize| -> bool {
            let p = pat.as_bytes();
            let end = (hi + p.len().saturating_sub(1)).min(t.len());
            if p.is_empty() || lo >= end {
                return false;
            }
            let finder = memchr::memmem::Finder::new(p);
            let mut from = lo;
            while let Some(i) = finder.find(&t.as_bytes()[from..end]) {
                if accept(t, from + i) {
                    return true;
                }
                from += i + 1;
            }
            false
        };
        let Some(part) = self.part.as_mut() else {
            return self.any_text_match(pat, |at| accept(src, at));
        };
        let (a, z) = (part.a, part.z);
        let extra = [key.as_bytes(), b"\0", pat.as_bytes()].concat();
        let kept = |b: Option<Vec<u8>>| b.map(|b| b.first() == Some(&1));
        let found = scan(src, 0, a) || scan(src, z.saturating_sub(pat.len().saturating_sub(1)), z)
            || match &part.tail {
                Some(t) => kept(part.deps.get_or(kept_key("prelude scan: the text after the dependencies' part matches", t, &extra), || Some(vec![scan(&src[z..], 0, src.len() - z) as u8]))),
                None => None,
            }.unwrap_or_else(|| scan(src, z, src.len()))
            || kept(part.deps.get_or(kept_key("prelude scan: the dependencies' part matches", &part.key, &extra), || Some(vec![scan(&src[a..z], 0, z - a) as u8])))
                .unwrap_or_else(|| scan(src, a, z));
        if std::env::var_os("ZUSTC_FRONT_PART_VERIFY").is_some() && found != scan(src, 0, src.len()) {
            panic!("internal: the prelude scan's matches by part differ from the whole text's for {key:?}");
        }
        found
    }

    fn any_text_match(&self, pat: &str, mut accept: impl FnMut(usize) -> bool) -> bool {
        if let Some(found) = self.idx.as_ref()
            .and_then(|idx| idx.any_match(self.src.as_bytes(), pat.as_bytes(), &mut accept))
        {
            return found;
        }
        // (each match, overlapping ones too, in order: memmem's search from the place after the last)
        if pat.is_empty() {
            return false;
        }
        let finder = memchr::memmem::Finder::new(pat.as_bytes());
        let src = self.src.as_bytes();
        let mut from = 0;
        while let Some(i) = finder.find(&src[from..]) {
            if accept(from + i) {
                return true;
            }
            from += i + 1;
        }
        false
    }
}

/// Whether the program writes a map or a set of String keys: `HashMap<String, ..>`, `BTreeSet::<String>`, spaced
/// (`HashMap< String, i32 >`, a macro's `HashMap < String`), by String's path (`HashMap<std::string::String, _>`) or
/// by an alias of String (`type K = String;` and `HashMap<K, i32>`)
fn string_keyed(sc: &mut PreludeScan) -> bool {
    if ["Map<String", "Set<String", "Map::<String", "Set::<String"].iter().any(|n| sc.has(n)) {
        return true;
    }
    let src = sc.src;
    let word = |c: char| c.is_alphanumeric() || c == '_';
    // (`std::string::String`, `::alloc::string::String`: the length of the path before `String`)
    let path = |r: &str| -> Option<usize> {
        let mut q = r.strip_prefix("::").map_or(r, str::trim_start);
        q = q.strip_prefix("std").or_else(|| q.strip_prefix("alloc"))?.trim_start();
        q = q.strip_prefix("::")?.trim_start().strip_prefix("string")?.trim_start();
        q = q.strip_prefix("::")?.trim_start();
        Some(r.len() - q.len())
    };
    fn string<'a>(r: &'a str, path: impl Fn(&str) -> Option<usize>) -> Option<&'a str> {
        let r = path(r).map_or(r, |n| &r[n..]);
        r.strip_prefix("String").filter(|x| !x.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
    }
    // (the names of the aliases of String: `type K = String;`, `pub type Name = std::string::String;`. Where the text
    // has both, through the byte index: a source of traits has a `type` in every impl)
    let mut aliases: Vec<&str> = Vec::new();
    if sc.has("String;") && sc.has("type ") {
        sc.any_text_match("type ", |at| {
            if !src[..at].ends_with(word) {
                let r = src[at + 5..].trim_start();
                let n = r.find(|c: char| !word(c)).unwrap_or(r.len());
                if let Some(rhs) = r[n..].trim_start().strip_prefix('=')
                    && n > 0
                    && string(rhs.trim_start(), path).is_some_and(|x| x.trim_start().starts_with(';'))
                {
                    aliases.push(&r[..n]);
                }
            }
            false
        });
    }
    let keyed = |at: usize| {
        let mut r = src[at + 3..].trim_start();
        if let Some(x) = r.strip_prefix("::") {
            r = x.trim_start();
        }
        let Some(x) = r.strip_prefix('<') else { return false };
        r = x.trim_start();
        string(r, path).is_some() || aliases.iter().any(|a| r.strip_prefix(a).is_some_and(|x| !x.starts_with(word)))
    };
    sc.any_text_match("Map", keyed) || sc.any_text_match("Set", keyed)
}

/// Whether the program may implement `Borrow<Q>`: `Borrow` before a `<`, past any spaces, line breaks and comments
/// between them (`impl Borrow\n<u8> for K`), where the source has an `impl` at all
fn borrow_impl(sc: &mut PreludeScan, src: &str) -> bool {
    if sc.has("Borrow<") || sc.has("Borrow <") {
        return sc.has("impl");
    }
    if !sc.has("Borrow") || !sc.has("impl") {
        return false;
    }
    crate::lexer::match_indices_mm(src, "Borrow").any(|(i, m)| {
        let mut r = src[i + m.len()..].trim_start();
        loop {
            if let Some(t) = r.strip_prefix("//") {
                r = t.split_once('\n').map_or("", |x| x.1).trim_start();
            } else if r.starts_with("/*") {
                // (block comments nest: `/* a /* b */ c */`)
                let (b, mut depth, mut k) = (r.as_bytes(), 0usize, 0);
                while k + 1 < b.len() {
                    if b[k] == b'/' && b[k + 1] == b'*' {
                        depth += 1;
                        k += 2;
                    } else if b[k] == b'*' && b[k + 1] == b'/' {
                        depth -= 1;
                        k += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        k += 1;
                    }
                }
                r = if depth == 0 { r[k..].trim_start() } else { "" };
            } else {
                return r.starts_with('<');
            }
        }
    })
}

/// Whether the text reads a field `start` or `end`, as a range's are read: `r.start`, not a method `r.start()` or a
/// longer name, `s.starts_with(..)`
fn range_field(src: &str) -> bool {
    [".start", ".end"].iter().any(|f| {
        crate::lexer::match_indices_mm(src, f).any(|(i, m)| !src[i + m.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '('))
    })
}

/// Whether s has a `..` at its top level, outside the brackets in it, as a range has: `0..n`, `a..=b` (not `v[1..]`,
/// `f(a..b)` or `S { ..d }`; nor one after a quote, which may be in a string)
fn top_level_range(s: &str) -> bool {
    let b = s.as_bytes();
    let mut depth = 0i32;
    for k in 0..b.len().saturating_sub(1) {
        match b[k] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'"' | b'\'' => return false,
            b'.' if depth == 0 && b[k + 1] == b'.' => return true,
            _ => {}
        }
    }
    false
}

/// Whether the text calls `len` of a range written in parentheses, `(0..n).len()`, or of a variable a `let` binds to
/// one, `let r = 0..n; r.len()` (adapters: of an adapter of one instead, `(0..n).map(f).len()`, or of a variable a `let`
/// binds to one, `let it = (0..5isize).step_by(2); it.len()`), as std's ExactSizeIterator of the integer ranges gives it
fn range_len_call(src: &str, adapters: bool) -> bool {
    // (the variables a `let` binds to a range, and with adapters those it binds to an adapter of one, `let it = r.rev();`:
    // one whose value ends with a call of an adapter that keeps an exact length, not with a `collect()`)
    let (mut bound, mut chains): (Vec<&str>, Vec<&str>) = (vec![], vec![]);
    for (_, name, init) in let_bindings(src) {
        if range_init(init, &bound) {
            bound.push(name);
        } else if adapters
            && last_call(init).is_some_and(|m| ADAPTER_LEN.contains(&m) || matches!(m, "zip" | "peekable"))
            && range_receiver(init, init.len(), &bound, &chains) == Some(true)
        {
            chains.push(name);
        }
    }
    crate::lexer::match_indices_mm(src, ".len()").any(|(i, _)| range_receiver(src, i, &bound, &chains) == Some(adapters))
}

/// Whether what src ends at end with is a range, `(0..n)` or a variable of bound, or a method's call on one (Some(true)),
/// `(0..n).map(f)`, or a variable of chains, which a `let` binds to such a call
fn range_receiver(src: &str, mut end: usize, bound: &[&str], chains: &[&str]) -> Option<bool> {
    let b = src.as_bytes();
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut chained = false;
    // (back along the receiver's method calls, to what the first is called on)
    for _ in 0..8 {
        while end > 0 && b[end - 1].is_ascii_whitespace() {
            end -= 1;
        }
        if end == 0 {
            return None;
        }
        if ident(b[end - 1]) {
            // (a variable: one a `let` binds to a range, not a field, `self.r`)
            let n = src[..end].bytes().rev().take_while(|&c| ident(c)).count();
            let name = &src[end - n..end];
            if end != n && b[end - n - 1] == b'.' {
                return None;
            }
            return if bound.contains(&name) { Some(chained) } else { chains.contains(&name).then_some(true) };
        }
        if b[end - 1] != b')' {
            return None;
        }
        let open = open_paren_of(b, end - 1)?;
        let n = src[..open].bytes().rev().take_while(|&c| ident(c)).count();
        if n == 0 {
            return top_level_range(&src[open + 1..end - 1]).then_some(chained);
        }
        // (a method's call: on to its receiver; not a function's, `f(a..b)`)
        let mut dot = open - n;
        while dot > 0 && b[dot - 1].is_ascii_whitespace() {
            dot -= 1;
        }
        if dot == 0 || b[dot - 1] != b'.' {
            return None;
        }
        end = dot - 1;
        chained = true;
    }
    None
}

/// The names a `let` binds to a range in src: `let r = 0..n;`, `let mut r = a..=b;`, `let r: Range<u8> = (1..4);`
fn let_range_names(src: &str) -> Vec<&str> {
    let mut bound: Vec<&str> = vec![];
    for (_, name, init) in let_bindings(src) {
        if range_init(init, &bound) {
            bound.push(name);
        }
    }
    bound
}

/// Whether a `let`'s value is a range, `0..n` or one in parentheses, `(0..n)`, one of chars, `'a'..='z'`, or a variable of
/// bound or its clone, `let s = r;`, `let t = r.clone();`
fn range_init(mut init: &str, bound: &[&str]) -> bool {
    while init.starts_with('(') && init.ends_with(')') && open_paren_of(init.as_bytes(), init.len() - 1) == Some(0) {
        init = init[1..init.len() - 1].trim();
    }
    let clone_of = init.strip_suffix("()").map(str::trim_end).and_then(|x| x.strip_suffix("clone")).map(str::trim_end)
        .and_then(|x| x.strip_suffix('.')).map_or(init, str::trim_end);
    top_level_range(init) || char_range(init) || bound.contains(&clone_of)
}

/// Whether s is a range of char or byte literals, `'a'..'z'` / `'a'..='z'` / `b'a'..=b'z'`, or of one and a variable or
/// a field, `b'a'..=n`, `c..='z'`
fn char_range(s: &str) -> bool {
    // (a char or byte literal's length: `'a'`, `'\n'`, `'\u{41}'`, `'é'`, `b'a'`)
    let lit = |s: &str| {
        let (p, s) = match s.strip_prefix('b') {
            Some(r) if r.starts_with('\'') => (1, r),
            _ => (0, s),
        };
        let r = s.strip_prefix('\'')?;
        let n = if r.starts_with('\\') { r.find('\'')? } else { r.chars().next()?.len_utf8() };
        r[n..].starts_with('\'').then_some(p + n + 2)
    };
    let operand = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'.');
    let (start_lit, rest) = match lit(s) {
        Some(a) => (true, s[a..].trim_start()),
        None => {
            let Some(at) = s.find("..") else { return false };
            if !operand(s[..at].trim_end()) {
                return false;
            }
            (false, &s[at..])
        }
    };
    let Some(r) = rest.strip_prefix("..") else { return false };
    let r = r.strip_prefix('=').unwrap_or(r).trim_start();
    if lit(r) == Some(r.len()) {
        return true;
    }
    start_lit && operand(r)
}

/// Whether src calls a method other than a range's own on a variable a `let` binds to a range (`let mut r = 0..n;
/// r.next()`, `r.clone().count()`), one of Iterator's, or loops over one (`for i in r`, `for i in &mut r`)
fn let_range_calls(src: &str) -> bool {
    let b = src.as_bytes();
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let_range_names(src).into_iter().any(|name| {
        crate::lexer::match_indices_mm(src, name).any(|(at, _)| {
            let end = at + name.len();
            if at > 0 && (ident(b[at - 1]) || b[at - 1] == b'.') || b.get(end).is_some_and(|&c| ident(c)) {
                return false;
            }
            // (a for loop's: `in r`, `in &mut r`, by the range's next; or `in &r`, which is none, rustc's E0277)
            let before = src[..at].trim_end();
            let mutable = before.strip_suffix("mut").filter(|p| p.ends_with(|c: char| !c.is_ascii_alphanumeric() && c != '_'));
            let before = mutable.map_or(before, str::trim_end);
            // (or a `&mut` of it, which something goes through: `let i = &mut r; i.take(2)`, `(&mut r).map(..)`)
            if mutable.is_some() && before.ends_with('&') {
                return true;
            }
            let before = before.strip_suffix('&').map_or(before, str::trim_end);
            if before.strip_suffix("in").is_some_and(|p| !p.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')) {
                return true;
            }
            let mut rest = &src[end..];
            loop {
                let Some(m) = rest.trim_start().strip_prefix('.').map(str::trim_start) else { return false };
                let n = m.bytes().take_while(|&c| ident(c)).count();
                let (m, after) = m.split_at(n);
                // (past a clone, `r.clone().count()`)
                if m == "clone" && let Some(after) = after.trim_start().strip_prefix("()") {
                    rest = after;
                    continue;
                }
                return !m.is_empty() && !m.starts_with(|c: char| c.is_ascii_digit())
                    && !matches!(m, "start" | "end" | "contains" | "is_empty" | "len" | "clone" | "start_bound" | "end_bound");
            }
        })
    })
}

/// The adapters and slice iterators with std's ExactSizeIterator whose `len()` adapter_len_call looks for
const ADAPTER_LEN: [&str; 16] = [
    "map", "cloned", "copied", "rev", "take", "enumerate", "fuse", "inspect", "skip", "step_by", "chunks", "chunks_exact",
    "chunks_mut", "windows", "rchunks", "bytes",
];

/// Whether src takes the `len()` of what one of ADAPTER_LEN makes, `v.iter().skip(1).len()`, `v.chunks(2).len()`, or of
/// a variable a `let` binds to one, `let it = v.iter().skip(1); it.len()` (with more: of Skip, StepBy, Inspect, Fuse or a
/// str's Bytes, `__more_esi`'s, or of an adapter of one, `a.iter().zip(a.iter().skip(1)).len()`)
fn adapter_len_call(src: &str, more: bool) -> bool {
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    // (more: an adapter whose ExactSizeIterator is one of __more_esi's, or one called on one in its statement, `a.zip(b.skip(1))`)
    let fits = |recv: &str| match last_call(recv) {
        Some(name) if more => matches!(name, "skip" | "step_by" | "inspect" | "fuse" | "bytes")
            || (ADAPTER_LEN.contains(&name) || matches!(name, "zip" | "peekable"))
                && [".skip(", ".step_by(", ".inspect(", ".fuse(", ".bytes("].iter().any(|m| recv[recv.rfind([';', '{', '}']).map_or(0, |p| p + 1)..].contains(m)),
        Some(name) => ADAPTER_LEN.contains(&name),
        None => false,
    };
    // (the variables a `let` binds to such an adapter, `let it = v.iter().skip(1);`, by where they are bound: read once,
    // for the first `len()` of a variable)
    let mut adapters: Option<Vec<(usize, &str)>> = None;
    crate::lexer::match_indices_mm(src, ".len()").any(|(i, _)| {
        let recv = &src[..i];
        if fits(recv) {
            return true;
        }
        let t = recv.trim_end();
        let n = t.bytes().rev().take_while(|&c| ident(c)).count();
        if n == 0 || t[..t.len() - n].trim_end().ends_with(['.', ':']) {
            return false;
        }
        let name = &t[t.len() - n..];
        adapters.get_or_insert_with(|| let_bindings(src).filter(|&(_, _, init)| fits(init)).map(|(at, name, _)| (at, name)).collect())
            .iter().any(|&(at, bound)| at < i && bound == name)
    })
}

/// The name of the method a receiver's text ends with a call of, `v.iter().skip(1)`: `skip`
fn last_call(recv: &str) -> Option<&str> {
    let recv = recv.trim_end();
    let b = recv.as_bytes();
    if b.last() != Some(&b')') {
        return None;
    }
    let open = open_paren_of(b, b.len() - 1)?;
    let head = recv[..open].trim_end();
    let n = head.bytes().rev().take_while(|&c| c.is_ascii_alphanumeric() || c == b'_').count();
    head[..head.len() - n].trim_end().ends_with('.').then(|| &head[head.len() - n..])
}

/// What each `let` of src binds a name to, by where it is: `let it = v.iter().skip(1);` (its value's text, to its `;`), past
/// a `mut` and a type written with it. As they are read, with nothing kept: a large source has thousands
fn let_bindings(src: &str) -> impl Iterator<Item = (usize, &str, &str)> {
    let b = src.as_bytes();
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    crate::lexer::match_indices_mm(src, "let ").filter_map(move |(i, _)| {
        if i > 0 && ident(b[i - 1]) {
            return None;
        }
        let r = src[i + 4..].trim_start();
        let r = r.strip_prefix("mut ").map_or(r, str::trim_start);
        let n = r.bytes().take_while(|&c| ident(c)).count();
        let (name, rest) = r.split_at(n);
        let statement = rest.split(';').next().unwrap_or(rest);
        // (past a type written with it, one with no `=` of its own)
        let rest = match statement.trim_start().strip_prefix(':') {
            Some(ty) => ty.find('=').map_or("", |e| &ty[e..]),
            None => statement.trim_start(),
        };
        rest.strip_prefix('=').filter(|init| n > 0 && !init.starts_with(['=', '>'])).map(|init| (i, name, init.trim()))
    })
}

/// The `(` that the `)` at close closes, within 4096 bytes back
fn open_paren_of(b: &[u8], close: usize) -> Option<usize> {
    let mut depth = 0usize;
    let low = close.saturating_sub(4096);
    let mut k = close + 1;
    while k > low {
        k -= 1;
        match b[k] {
            b')' => depth += 1,
            b'(' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

/// Whether the program names an Rc / Arc of text or a slice, including the Path and OsStr aliases of str.
fn rc_of_unsized(sc: &mut PreludeScan, src: &str) -> bool {
    if ["Rc<str", "Rc<[", "Arc<str", "Arc<[", "Rc::<str", "Rc::<[", "Arc::<str", "Arc::<["].iter().any(|p| sc.has(p)) {
        return true;
    }
    // (an alias of a str or a slice, `type Text = str;` named in `Rc<Text>`: taken conservatively; a `type` item's
    // right side only, not an array literal's `= [`)
    if sc.has("type ")
        && crate::lexer::match_indices_mm(src, "type ").any(|(i, _)| {
            let r = &src[i + 5..];
            let r = r.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_' || c == '<' || c == '>' || c == ',' || c == ' ' || c == '\'');
            r.strip_prefix('=').map(str::trim_start).is_some_and(|r| r.starts_with('[') || r.strip_prefix("str").is_some_and(|r| r.trim_start().starts_with(';')))
        })
    {
        return true;
    }
    let spaced = ["Rc::<", "Rc <", "Rc ::", "Arc::<", "Arc <", "Arc ::"].iter().any(|p| sc.has(p));
    let path = !spaced && (sc.has("Path") || sc.has("OsStr")) && (sc.has("Rc<") || sc.has("Arc<"));
    if !spaced && !path {
        return false;
    }
    ["Rc", "Arc"].iter().any(|name| crate::lexer::match_indices_mm(src, name).any(|(i, _)| {
        let r = src[i + name.len()..].trim_start();
        let r = r.strip_prefix("::").map_or(r, str::trim_start);
        r.strip_prefix('<').is_some_and(|r| {
            let r = r.trim_start();
            r.starts_with('[')
                || r.strip_prefix("str").is_some_and(|r| !r.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
                || r.split_once(['>', ',']).is_some_and(|(ty, _)| {
                    matches!(ty.trim_end(), "Path" | "OsStr" | "std::path::Path" | "std::ffi::OsStr")
                })
        })
    }))
}

/// Whether src writes a `Box<[T]>` / `Box<str>`, with any spaces between the tokens (`Box < [u8] >`)
fn box_of_slice_or_str(src: &str) -> bool {
    crate::lexer::match_indices_mm(src, "Box").any(|(i, _)| {
        src[i + 3..].trim_start().strip_prefix('<').is_some_and(|r| {
            let r = r.trim_start();
            r.starts_with('[') || r.strip_prefix("str").is_some_and(|r| !r.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
        })
    })
}

/// Whether the source refers to the standard environment module, including in a use tree.
fn mentions_std_env(src: &str) -> bool {
    let bytes = src.as_bytes();
    let tokens = crate::lexer::tokenize(bytes);
    let is = |i, kind, text: &[u8]| tokens.get(i).is_some_and(|&(k, a, b)| k == kind && &bytes[a..b] == text);
    for i in 0..tokens.len() {
        if is(i, 0, b"std") && is(i + 1, 1, b":") && is(i + 2, 1, b":") && is(i + 3, 0, b"env") {
            return true;
        }
        if is(i, 0, b"use") {
            let end = (i + 1..tokens.len()).find(|&k| is(k, 1, b";")).unwrap_or(tokens.len());
            let mut imports = vec![];
            crate::lexer::use_walk(&tokens, bytes, i + 1, end, vec![], &mut imports);
            if imports.iter().any(|(path, _)| path.len() >= 2 && path[0] == b"std" && path[1] == b"env") {
                return true;
            }
        }
    }
    false
}

/// Whether a use tree imports all the traits re-exported by the Unix prelude.
fn imports_unix_prelude(src: &str) -> bool {
    if !src.contains("prelude") || !src.contains('*') {
        return false;
    }
    let bytes = src.as_bytes();
    let tokens = crate::lexer::tokenize(bytes);
    let is = |i, kind, text: &[u8]| tokens.get(i).is_some_and(|&(k, a, b)| k == kind && &bytes[a..b] == text);
    for i in 0..tokens.len() {
        if !is(i, 0, b"use") {
            continue;
        }
        let end = (i + 1..tokens.len()).find(|&k| is(k, 1, b";")).unwrap_or(tokens.len());
        let mut imports = vec![];
        crate::lexer::use_walk(&tokens, bytes, i + 1, end, vec![], &mut imports);
        if imports.iter().any(|(path, local)| {
            local == b"*" && matches!(path.as_slice(), [root, os, unix, prelude]
                if root == b"std" && os == b"os" && unix == b"unix" && prelude == b"prelude")
        }) {
            return true;
        }
    }
    false
}

/// Whether an import alias or macro expansion might call the I/O error constructor.
fn has_io_error_other(src: &str) -> bool {
    // Most occurrences of "other" are bindings. Only tokenize if one could
    // follow a path separator, allowing whitespace, comments and raw names.
    if !crate::lexer::match_indices_mm(src, "other").any(|(at, name)| {
        if src[at + name.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_') {
            return false;
        }
        let before = &src[..at];
        let before = before.strip_suffix("r#").unwrap_or(before);
        let prefix = before.trim_end();
        prefix.ends_with(':') || prefix.ends_with("*/")
            || before[prefix.len()..].contains('\n')
                && prefix.rsplit('\n').next().is_some_and(|line| line.contains("//"))
    }) {
        return false;
    }
    let bytes = src.as_bytes();
    let tokens = crate::lexer::tokenize(bytes);
    let word = |i| tokens.get(i).map_or(&b""[..], |&(_, a, b)| &bytes[a..b]);
    (2..tokens.len()).any(|i| word(i - 2) == b":" && word(i - 1) == b":"
        && (word(i) == b"other" || word(i) == b"r" && word(i + 1) == b"#" && word(i + 2) == b"other"))
}

#[test]
fn io_error_other_prefilter_keeps_spaced_and_raw_paths() {
    assert!(has_io_error_other("ErrAlias::other(payload)"));
    assert!(has_io_error_other("ErrAlias  ::  r#other(payload)"));
    assert!(has_io_error_other("ErrAlias:: /* payload */ other(payload)"));
    assert!(has_io_error_other("ErrAlias:: // payload\n other(payload)"));
    assert!(!has_io_error_other("let other = ErrAlias::from(payload); other"));
}

/// The types exposed through a grouped std I/O import, including `use std::io; pub use io::{Error, Result};`.
fn grouped_io_type_import(src: &str) -> bool {
    if !crate::lexer::match_indices_mm(src, "io").any(|(at, _)| {
        if at != 0 && (src.as_bytes()[at - 1].is_ascii_alphanumeric() || src.as_bytes()[at - 1] == b'_') {
            return false;
        }
        let rest = src[at + 2..].trim_start();
        rest.starts_with('/') || rest.strip_prefix("::").is_some_and(|r| r.trim_start().starts_with(['{', '/']))
    }) {
        return false;
    }
    let bytes = src.as_bytes();
    let toks = crate::lexer::tokenize_shared(bytes);
    let is = |i: usize, kind, text: &[u8]| toks.get(i).is_some_and(|&(k, a, b)| k == kind && &bytes[a..b] == text);
    let (mut std_io, mut from_io) = (false, false);
    let mut i = 0;
    while i < toks.len() {
        if !is(i, 0, b"use") {
            i += 1;
            continue;
        }
        let end = (i + 1..toks.len()).find(|&k| is(k, 1, b";")).unwrap_or(toks.len());
        let mut imports = vec![];
        crate::lexer::use_walk(&toks, bytes, i + 1, end, vec![], &mut imports);
        for (path, alias) in imports {
            let mut p = path.iter().map(Vec::as_slice);
            match (p.next(), p.next(), p.next(), p.next()) {
                (Some(b"std"), Some(b"io"), Some(b"Error" | b"Result"), None) => return true,
                (Some(b"std"), Some(b"io"), None, None) if alias == b"io" => std_io = true,
                (Some(b"io"), Some(b"Error" | b"Result"), None, None) => from_io = true,
                _ => {}
            }
        }
        if std_io && from_io {
            return true;
        }
        i = end + 1;
    }
    false
}

/// Whether src writes a C string literal, `c"..."` / `cr"..."`: a `c` that starts a token (not the end of `"abc"` or of a
/// name)
/// Whether the source has a format spec ending in `p`: `:` with fill / flags / width (`#`, `018`, `*>20`, `>w$`) between
/// it and the `p`, then `}` (`{:p}`, `{pointer:#p}`), as a format string writes one. Only at the source's `p}`s, looked
/// up first (the byte index of a large source): most sources have none
fn has_ptr_spec(sc: &mut PreludeScan) -> bool {
    if !sc.has("p}") {
        return false;
    }
    let b = sc.src.as_bytes();
    crate::lexer::match_indices_mm(sc.src, "p}").any(|(at, _)| {
        // (back to the spec's `:`, over what a spec may hold; a `{` / `}` / quote / line break first means it is not
        // one. A `:` with another before it is the fill of `{::>8p}` when an alignment follows it, else a path's `::`)
        let lo = at.saturating_sub(128);
        let mut j = at;
        while j > lo {
            j -= 1;
            match b[j] {
                b'{' | b'}' | b'"' | b'\n' => return false,
                b':' if j > 0 && b[j - 1] == b':' && !matches!(b.get(j + 1), Some(b'<' | b'^' | b'>')) => return false,
                b':' => return j > 0 && (matches!(b[j - 1], b'{' | b':' | b'_') || b[j - 1].is_ascii_alphanumeric()),
                _ => {}
            }
        }
        false
    })
}

fn has_cstr_literal(src: &str) -> bool {
    let b = src.as_bytes();
    for quote in memchr::memchr2_iter(b'"', b'#', b) {
        let at = if quote >= 2 && &b[quote-2..quote] == b"cr" {
            quote - 2
        } else if b[quote] == b'"' && quote > 0 && b[quote-1] == b'c' {
            quote - 1
        } else {
            continue;
        };
        let starts = at == 0 || !(b[at - 1].is_ascii_alphanumeric() || matches!(b[at - 1], b'_' | b'"' | b'\''));
        if starts {
            return true;
        }
    }
    false
}

/// An array's or a slice's first / last / get, which codegen makes without the prelude's fns of the names, return
/// Option (out of select_with, whose code it would change)
#[inline(never)]
fn seq_accessor_option(need: &mut crate::fxhash::FxSet<&str>) {
    if ["first", "last", "get", "get_mut", "first_mut", "last_mut"].iter().any(|n| need.contains(n)) {
        need.insert("Option");
    }
}

/// Whether `type X = ty;` is at at (t's `type ` there): an alias whose whole value is ty
fn alias_of(t: &str, at: usize, ty: &str) -> bool {
    if at > 0 && (t.as_bytes()[at - 1].is_ascii_alphanumeric() || t.as_bytes()[at - 1] == b'_') {
        return false;
    }
    let rest = t[at + 5..].trim_start();
    let name = rest.bytes().take_while(|c| c.is_ascii_alphanumeric() || *c == b'_').count();
    let Some(value) = rest[name..].trim_start().strip_prefix('=') else { return false };
    name > 0 && value.trim_start().strip_prefix(ty).is_some_and(|after| after.trim_start().starts_with(';'))
}

/// Whether an item's text has a parse whose type is inferred, `.parse()` (`.parse ()` too), or a call of `from_str`
fn parses_inferred(t: &str) -> bool {
    // (`contains` first: its search of a short pattern is the fast one, and most items have none)
    let call_after = |pat: &str| t.contains(pat) && t.match_indices(pat).any(|(i, _)| t[i + pat.len()..].trim_start().starts_with('('));
    call_after(".parse") || call_after("from_str")
}

pub fn select_with(user_src: &str, user_items: &[SrcItem], cache: &mut SelectCache) -> String {
    select_with_in(user_src, user_items, cache, None)
}

/// Pick the configured static after cfg expansion. The session diagnoses
/// duplicates, malformed attributes and invalid allocator types separately.
#[cold]
fn allocator_static<'a>(src: &'a str, items: &[SrcItem]) -> Option<&'a str> {
    for item in items {
        let text = &src[item.start..item.end];
        if !text.contains("global_allocator") { continue; }
        let tokens = crate::lexer::tokenize_shared(text.as_bytes());
        let word = |i: usize| tokens.get(i).map_or("", |&(_, a, b)| &text[a..b]);
        for i in 0..tokens.len() {
            if word(i) == "#" && word(i + 1) == "[" && word(i + 2) == "global_allocator" && word(i + 3) == "]" {
                let at = (i + 4..tokens.len()).find(|&k| word(k) == "static")?;
                return Some(word(at + 1));
            }
        }
    }
    None
}

#[cold]
fn with_global_allocator(mut out: String, name: &str) -> String {
    if !out.contains("pub struct Vec<T>") { return out; }
    out = out.replace("__exr_realloc_ok(self.ptr as *mut u8, bytes)", "__exr_global_resize::<T>(self.ptr as *mut u8, self.cap, c, true)")
        .replace("__exr_realloc_ok(self.ptr as *mut u8, cap * sz)", "__exr_global_resize::<T>(self.ptr as *mut u8, self.cap, cap, true)")
        .replace("__exr_realloc(self.ptr as *mut u8, capacity * size)", "__exr_global_resize::<T>(self.ptr as *mut u8, self.cap, capacity, false)")
        // A boxed slice has no capacity word. Its deallocator must be
        // given the same byte count as the original allocation.
        .replace("let p = self.ptr;\n        let n = self.len;\n        __core_forget(self);",
            "let n = self.len; let p = unsafe { __exr_global_resize::<T>(self.ptr as *mut u8, self.cap, n, true) as *mut T }; __core_forget(self);")
        .replace("let p = self.vec.ptr;\n        let n = self.vec.len;\n        __core_forget(self);",
            "let n = self.vec.len; let p = unsafe { __exr_global_resize::<u8>(self.vec.ptr, self.vec.cap, n, true) }; __core_forget(self);")
        .replacen("__exr_free(self.ptr as *mut u8);", "__exr_global_release::<T>(self.ptr as *mut u8, self.cap);", 1);
    // The allocator's System fallback must not dispatch back to itself.
    for function in ["alloc", "alloc_zeroed", "dealloc", "realloc"] {
        out = out.replace(&format!("__core_{function}("), &format!("__exr_system_raw_{function}("));
    }
    out.push_str(&include_str!("global_alloc.rs.in").replace("__EXR_ALLOCATOR", name));
    if out.contains("struct __ThreadCtx {") {
        for field in ["tls", "tls_drop", "tls_order"] {
            out = out.replace(&format!("(*c).{field}.push("), &format!("__exr_tls_push(&mut (*c).{field}, "));
        }
        out = out.replace("__exr_drop_in_place(c);", "__exr_tls_free(&mut (*c).tls); __exr_tls_free(&mut (*c).tls_drop); __exr_tls_free(&mut (*c).tls_order); __exr_drop_in_place(c);");
        out.push_str(include_str!("tls_alloc.rs.in"));
    }
    out
}

/// select_with, its texts looked for by part where deps has a dependencies' part (PreludeScan::by_part)
/// Whether the call from the back (`.rev()`, `.next_back()`, `.rfold(`, `.nth_back(`) at `at` of a text goes through an
/// adapter whose next_back is gated_impl's `__adapter_back`: in the chain before it (back to its statement's `;` or the
/// bracket it is in, closures' bodies in the chain included), or in a `let` before it of the local it is called on
/// (`let it = v.iter().skip(1); it.rev()`)
fn back_through_adapter_at(t: &str, at: usize) -> bool {
    const ADAPTERS: [&str; 5] = [".skip(", ".step_by(", ".fuse(", ".inspect(", ".peekable("];
    let has = |w: &[u8]| ADAPTERS.iter().any(|a| memchr::memmem::find(w, a.as_bytes()).is_some());
    let b = t.as_bytes();
    let (mut i, mut depth, low) = (at, 0u32, at.saturating_sub(4000));
    while i > low {
        match b[i - 1] {
            b')' | b']' | b'}' => depth += 1,
            b'(' | b'[' | b'{' if depth == 0 => break,
            b'(' | b'[' | b'{' => depth -= 1,
            b';' if depth == 0 => break,
            _ => {}
        }
        i -= 1;
    }
    if has(&b[i..at]) {
        return true;
    }
    let name_at = b[..at].iter().rposition(|c| !(c.is_ascii_alphanumeric() || *c == b'_')).map_or(0, |p| p + 1);
    let name = &b[name_at..at];
    if name.is_empty() || name[0].is_ascii_digit() {
        return false;
    }
    let lo = name_at.saturating_sub(20000);
    memchr::memmem::find_iter(&b[lo..name_at], b"let ").any(|d| {
        let mut rest = &b[lo + d + 4..];
        if rest.starts_with(b"mut ") {
            rest = &rest[4..];
        }
        rest.starts_with(name)
            && rest.get(name.len()).is_some_and(|c| matches!(c, b' ' | b'=' | b':'))
            && has(&rest[..memchr::memchr(b';', rest).unwrap_or(rest.len())])
    })
}

pub fn select_with_in(user_src: &str, user_items: &[SrcItem], cache: &mut SelectCache, deps: Option<&mut crate::front::DepMemo>) -> String {
    let all = items();
    cache.items = None;
    cache.vec_drain = false;
    // Collect only the user's identifiers that match a name the prelude defines (or a related name).
    // Building a set of every identifier costs ms per build on a large program, so look up in a small set
    // Compare directly with the few candidates per first character: no hashing, so large programs stay fast
    let by_first = PRELUDE_LOOKUP_NAMES;
    // (the names the dependencies' part's items add, as kept: `need` borrows them)
    let mut part_names_kept: Vec<u8> = vec![];
    // (Fx hashing: the set is asked thousands of times per build)
    let mut need: crate::fxhash::FxSet<&str> = Default::default();
    let bytes = user_src.as_bytes();
    let mut chain = false;
    let shadow_paths = cache.shadow_paths;
    // In large workspace compilations a new prelude item also changes
    // the cached Program and the numbering of later items. Keep the tiny
    // dependency-free identity and empty functions stable across edits.
    let stable_core = user_items.len() >= 256 && deps.as_ref().is_some_and(|d| d.own_lines != 0);
    let mut sc = PreludeScan::new(user_src, user_items, &mut cache.scan).by_part(deps);
    let old = std::mem::take(&mut cache.map);
    // With an empty cache every item will be read. Rule out ranges once for the
    // whole source. On an edit only cache misses need to inspect their text.
    let may_have_range = !old.is_empty() || sc.has_text("..");
    // Reuse the searcher across all the items of this crate.
    let range_search = may_have_range.then(|| memchr::memmem::Finder::new(b".."));
    // (an item's names, and whether it chains an iterator: what it adds to the selection, read from its text)
    let item_names = |it: &SrcItem| -> (Vec<&'static str>, bool) {
        let mut names: Vec<&'static str> = vec![];
    // (whether the item writes `.parse()`, a parse whose type is inferred (one with a turbofish names it): asked
    // once, at its first `bool`. The item's own text, as the names it brings are kept by its hash)
    let mut parse_text: Option<bool> = None;
    // (`__p_Duration`, a std path to a prelude type the program shadows (std_paths_to_shadowed): the prelude's
    // `Duration`, which the program's own name alone does not bring. A loop of its own, only for such a source)
    if shadow_paths {
        for &(a, b) in &it.idents {
            if let Some(w) = user_src[a as usize..b as usize].strip_prefix("__p_").filter(|w| !w.is_empty()) {
                if let Some(n) = by_first[bucket(w.as_bytes()[0], w.len())].iter().find(|n| **n == w) {
                    names.push(n);
                }
            }
        }
    }
    for &(a, b) in &it.idents {
        let cands = &by_first[bucket(bytes[a as usize], (b - a) as usize)];
        if cands.is_empty() {
            continue;
        }
        let w = &user_src[a as usize..b as usize];
        if let Some(n) = cands.iter().find(|n| **n == w) {
            // An Iterator method name counts only in a method call's position (`.count()`)
            // (a local variable `count` or `sum` does not add Iterator)
            // (the last segment of a path such as `mem::take(..)` counts)
            let after_path = a >= 2 && &bytes[a as usize - 2..a as usize] == b"::";
            // (Formatter's `width()` and so on, too, only as a method call: a field or variable `width` adds nothing;
            // or as Formatter's path, `fmt::Formatter::align(f)`)
            let fmt_member = || method_call_at(bytes, a as usize, b as usize) || (after_path && user_src[..a as usize - 2].ends_with("Formatter"));
            if matches!(*n, "width" | "precision" | "fill" | "sign_plus" | "sign_minus" | "sign_aware_zero_pad") && !fmt_member() {
                continue;
            }
            // (`align` as Formatter's, a mark (FMT_ALIGN) that opens its member; another path's, `Layout::align(&l)`,
            // the name alone, for that type's)
            if *n == "align" {
                let fmt_member = fmt_member();
                if fmt_member && !names.contains(&FMT_ALIGN) {
                    names.push(FMT_ALIGN);
                }
                if !fmt_member && !after_path {
                    continue;
                }
            }
            let iterator_call = || after_path
                || method_call_at(bytes, a as usize, b as usize)
                || bytes[..a as usize].trim_ascii_end().ends_with(b"::");
            if *n != "Iterator" && ITER_NAMES.contains(n) && !iterator_call() {
                continue;
            }
            // A formatting macro needs a bang, possibly separated by whitespace and comments.
            if matches!(*n, "format" | "print" | "println" | "eprint" | "eprintln" | "write" | "writeln")
                && !skip_trivia(&user_src[b as usize..]).starts_with('!')
            {
                // (but `fmt::format(args)`, a path's last segment, is the fn: a mark, FMT_FORMAT)
                if *n == "format" && after_path && !names.contains(&FMT_FORMAT) {
                    names.extend([FMT_FORMAT, *n]);
                }
                // (and `p.write(v)` is the method of the prelude types that have one, NonNull's and MaybeUninit's:
                // only for a program that names one. A raw pointer's is built in, and io::Write's comes with its
                // trait's name; the name alone would take every `write` (io::Write's impls, String, fmt) into a
                // no_std program's `q.add(2).write(30)`. A mark, WRITE_CALL: the item's names are kept by its own
                // text, and whether the program names one of the types is asked of the whole selection)
                if *n == "write" && method_call_at(bytes, a as usize, b as usize) && !names.contains(&WRITE_CALL) {
                    names.push(WRITE_CALL);
                }
                continue;
            }
            if *n == "cmp" && bytes.get(b as usize) == Some(&b':') {
                continue;
            }
            // (the program's own function `clamp(v, lo, hi)` does not add it; Ord's `Ord::clamp(x, lo, hi)` does)
            if *n == "clamp" && !method_call_at(bytes, a as usize, b as usize) && !(a >= 5 && &bytes[a as usize - 5..a as usize] == b"Ord::") {
                continue;
            }
            // (`parse::<bool>()` / `bool::from_str(..)` / ParseBoolError: a mark, BOOL_PARSE)
            // (a `bool` with an inferred parse in its item: `let b: bool = s.parse().unwrap()`)
            if (*n == "bool"
                && ((a >= 3 && &bytes[a as usize - 3..a as usize] == b"::<")
                    || bytes[b as usize..].starts_with(b"::from_str")
                    || *parse_text.get_or_insert_with(|| user_src.get(it.start..it.end).is_some_and(parses_inferred)))
                || *n == "ParseBoolError")
                && !names.contains(&BOOL_PARSE)
            {
                names.push(BOOL_PARSE);
            }
            // (and so for char: `parse::<char>()` / `char::from_str(..)` / ParseCharError / `let c: char = s.parse()?`,
            // CHAR_PARSE; and for String (an OsString is one here), STRING_PARSE. The program's other uses of them,
            // `Vec<char>` in a lexer, a String field, do not bring them)
            let parsed = |parse_text: &mut Option<bool>| (a >= 3 && &bytes[a as usize - 3..a as usize] == b"::<")
                || bytes[b as usize..].starts_with(b"::from_str")
                || *parse_text.get_or_insert_with(|| user_src.get(it.start..it.end).is_some_and(parses_inferred));
            if (*n == "char" && parsed(&mut parse_text) || *n == "ParseCharError") && !names.contains(&CHAR_PARSE) {
                names.push(CHAR_PARSE);
            }
            if matches!(*n, "String" | "OsString") && !names.contains(&STRING_PARSE) && parsed(&mut parse_text) {
                names.push(STRING_PARSE);
            }
            if *n == "CString" && !names.contains(&CSTRING_PARSE) && parsed(&mut parse_text) {
                names.push(CSTRING_PARSE);
            }
            if *n == "bool" {
                continue;
            }
            // (`Vec::from(..)`: a mark, VEC_FROM)
            if *n == "from" && vec_path_before(bytes, a as usize) && !names.contains(&VEC_FROM) {
                names.push(VEC_FROM);
            }
            if *n == "bytes" && iterator_call() && !names.contains(&BYTES_CALL) {
                names.push(BYTES_CALL);
            }
            if !names.contains(n) {
                names.push(n);
            }
        }
    }
    // An iterator chain appears only inside an item. In one that names nothing of the prelude, only a `for` loop over
    // a range value can be one (`let r = 0..n; for i in r {..}`, `let r = match k { 0 => 0..3, .. }; for _ in r {..}`),
    // so that its text is looked through only where it has both
    let c = {
        let src = &user_src[it.start..it.end];
        (!names.is_empty() || src.contains("for") && src.contains("..")) && iter_chain(src)
    };
    // A prefix range needs its type even when the source only spells the literal.
    if let Some(finder) = &range_search {
        let source = &user_src[it.start..it.end];
        if finder.find(source.as_bytes()).is_some() {
            add_range_value_types(source, &mut names);
        }
    }
        (names, c)
    };
    let names_in = |(a, z): (usize, usize)| {
        let (mut names, mut chain): (Vec<&'static str>, bool) = (vec![], false);
        let lo = user_items.partition_point(|it| it.start < a);
        for it in user_items[lo..].iter().take_while(|it| it.start < z).filter(|it| it.end <= z) {
            let (n, c) = item_names(it);
            for n in n {
                if !names.contains(&n) {
                    names.push(n);
                }
            }
            chain |= c;
        }
        Some(names_bytes_with(&names, chain))
    };
    let part_names = sc.kept_names(&[shadow_paths as u8, may_have_range as u8], names_in);
    let part_range = part_names.map(|(a, z, b)| {
        part_names_kept = b;
        (a, z)
    });
    if part_range.is_some() {
        let (names, c) = names_with_of(&part_names_kept).unwrap_or_default();
        need.extend(names);
        chain |= c;
    }
    // (the items after the part (the hoisted ones): theirs kept by their text too, when it is long)
    let tail_names = part_range.and_then(|_| sc.kept_for_tail("prelude selection: the names of the items after the dependencies' part", &[shadow_paths as u8, may_have_range as u8], names_in));
    let tail_names_kept = tail_names.as_ref().map(|(_, _, b)| b.clone());
    let tail_range = tail_names.as_ref().map(|&(z, e, _)| (z, e));
    if let Some(b) = &tail_names_kept {
        let (names, c) = names_with_of(b).unwrap_or_default();
        need.extend(names);
        chain |= c;
    }
    for it in user_items {
        if part_range.is_some_and(|(a, z)| a <= it.start && it.end <= z) || tail_range.is_some_and(|(z, e)| z <= it.start && it.end <= e) {
            continue;
        }
        if let Some(r) = old.get(&it.hash) {
            need.extend(r.0.iter().copied());
            chain |= r.1;
            cache.map.insert(it.hash, r.clone());
            continue;
        }
        let (names, c) = item_names(it);
        need.extend(names.iter().copied());
        chain |= c;
        cache.map.insert(it.hash, (names, c));
    }
    // (the prelude's names the program's text writes, before any rule below adds the ones they bring: whether the
    // program names a type of the prelude's, without a search of the text (std_debug_names))
    let written = need.clone();
    if std::env::var_os("ZUSTC_FRONT_PART_VERIFY").is_some() && let Some((a, z)) = part_range {
        let mut whole: crate::fxhash::FxSet<&str> = Default::default();
        let mut whole_chain = false;
        for it in user_items.iter().filter(|it| a <= it.start && it.end <= z) {
            let (n, c) = item_names(it);
            whole.extend(n);
            whole_chain |= c;
        }
        let (kept, kept_chain) = names_with_of(&part_names_kept).unwrap_or_default();
        if kept.into_iter().collect::<crate::fxhash::FxSet<&str>>() != whole || kept_chain != whole_chain {
            panic!("internal: the prelude selection's names by part differ from the items'");
        }
        if let (Some(r), Some(b)) = (tail_range, &tail_names_kept)
            && names_in(r).as_deref() != Some(b.as_slice())
        {
            panic!("internal: the prelude selection's names after the dependencies' part differ from the items'");
        }
    }
    cache.associated_trait = STANDARD_ASSOC_TRAITS.iter().any(|(name, ..)| need.contains(name));
    // A method may parse into Self with bool named only on its impl header.
    // Match the current header after reading the cached names of the method.
    if need.contains("parse") && !need.contains(&BOOL_PARSE)
        && user_items.iter().any(|it| {
            let ItemKind::ImplMember(header) = it.kind else { return false };
            let word = |(a, b): (u32, u32)| &user_src[a as usize..b as usize];
            user_items[header as usize].idents.windows(2).any(|pair| word(pair[0]) == "for" && word(pair[1]) == "bool")
                && it.idents.iter().any(|&(a, b)| word((a, b)) == "parse" && method_call_at(bytes, a as usize, b as usize))
        })
    {
        need.insert(BOOL_PARSE);
    }
    // (char's FromStr, CHAR_PARSE, by an item's own text above; and for the program's own generic parse,
    // `fn read<T: FromStr>(s: &str) -> T { s.parse().unwrap() }` called for a `char` in another item: where the
    // program's own text names FromStr, it parses, and its text has the word `char` (not anyhow's `write_char`))
    // (and so for String, STRING_PARSE, which every such program names; and for bool, BOOL_PARSE, where its text has
    // the word `bool`: `let c: Result<Vec<bool>, _> = parse_all(s)` of a `fn parse_all<T: FromStr>`)
    if !(need.contains(&CHAR_PARSE) && need.contains(&STRING_PARSE) && need.contains(&BOOL_PARSE))
        && (need.contains("parse") || need.contains("from_str"))
        && sc.has_own("FromStr")
    {
        need.insert(STRING_PARSE);
        let whole_word = |w: &'static str| move |t: &str, at: usize| {
            let b = t.as_bytes();
            let word = |c: &u8| c.is_ascii_alphanumeric() || *c == b'_';
            !(at > 0 && word(&b[at - 1])) && !b.get(at + w.len()).is_some_and(word)
        };
        if !need.contains(&CHAR_PARSE) && sc.any_at_by_part("the word char", "char", &whole_word("char")) {
            need.insert(CHAR_PARSE);
        }
        if !need.contains(&BOOL_PARSE) && sc.any_at_by_part("the word bool", "bool", &whole_word("bool")) {
            need.insert(BOOL_PARSE);
        }
    }
    // (CString's FromStr, CSTRING_PARSE, by an item's own text above; and for a FromStr bound the crate's own text
    // writes beside a CString of its own, `__N::<CString>()` of a `fn __N<X: FromStr>()`)
    if need.contains("CString") && !need.contains(&CSTRING_PARSE) && sc.has_own("FromStr") && sc.crate_may_have("CString") {
        need.insert(CSTRING_PARSE);
    }
    // (a parse into an alias of char or String, `type Letter = char;`: the alias's item names the type, and the item
    // that parses names the alias)
    if (need.contains("parse") || need.contains("from_str")) && !(need.contains(&CHAR_PARSE) && need.contains(&STRING_PARSE)) {
        for (key, ty, mark) in [("an alias of char", "char", CHAR_PARSE), ("an alias of String", "String", STRING_PARSE)] {
            if !need.contains(&mark) && sc.any_at_by_part(key, "type ", &|t, at| alias_of(t, at, ty)) {
                need.insert(mark);
            }
        }
    }
    // (names the program itself writes, asked of the members whose names other prelude items share (the rules on
    // IoError's and Formatter's members below): the names so far are the program's alone)
    let mut calls_bounds = |name: &str| sc.any_at_by_part(&format!("a method call {name}"), name, &|t, at| method_call_at(t.as_bytes(), at, at + name.len()));
    let range_bounds = need.contains("start") && calls_bounds("start") || need.contains("end") && calls_bounds("end");
    let range_default = ["Default", "default", "unwrap_or_default", "take"].iter().any(|name| need.contains(name));
    let enumerate_back = (need.contains("enumerate") || need.contains("Enumerate"))
        && (need.contains("next_back") || need.contains("rev"));
    // Reuse the sum/product scan for a named output. An Option alias or
    // a separate annotation can also select the collection at a distance.
    if need.contains("collect") && (sc.any_at_by_part("optional collection", "collect", &|src, at| sum_into_option_at(src, at, 7))
        || sc.any_at_by_part("possible optional collection type", "Option", &|src, at| {
            src[at + 6..].trim_start().strip_prefix('<').is_some_and(|s| !s.trim_start().starts_with('&'))
        }))
    {
        need.insert("__option_from_iter");
    }
    // Other prelude helpers can introduce Result even when user collects are infallible.
    if need.contains("collect") && (need.contains("Result") || need.contains("Ok") || need.contains("Err")
        || sc.has_text("?") && sc.any("result_collect_try_token", &|src| {
            let bytes = src.as_bytes();
            // Debug format specifiers such as "{:?}" cannot be a postfix ?.
            src.match_indices('?').any(|(at, _)| at == 0 || bytes[at - 1] != b':')
                && crate::lexer::tokenize(bytes).iter().any(|&(_, start, end)| &bytes[start..end] == b"?")
        }))
    {
        need.insert("__result_from_iter");
    }
    let user_kind = need.contains("kind");
    // (std::path::absolute: only with its path written, not for every program that names something `absolute` (a
    // macro's, a field's), which would take the Path methods with it. It brings the two callees of its body that the
    // gates below keep to the program's own text: io::Error's `new`, for an empty path, and env's `current_dir`, for
    // a relative one. Its path is written as `path::absolute`, in a list `std::path::{..}`, or in a glob `path::*`)
    let user_absolute = need.contains("absolute")
        && (sc.has("path::absolute") || sc.has("std::path::{") || sc.has("path::*"));
    // ErrorKind and kind can supply the argument of Error::new. Also recognize
    // Error::other through an import alias or a macro expansion.
    let user_io_new = user_absolute || need.contains("ErrorKind") || user_kind
        || (need.contains("other") || need.contains("r#other"))
            && sc.any_pre("io_error_other", &["::"], &has_io_error_other);
    let user_align = need.contains(FMT_ALIGN) || need.contains("Alignment");
    // (a program's write! into a Formatter, which its impl of a fmt trait names: the Formatter of its own that codegen
    // gives it. Asked of the program's names alone, before any rule adds the formatting names, Formatter among them)
    if need.contains("Formatter") {
        need.insert("__exr_sub_formatter");
    }
    // (`c"..."`: codegen makes it a call of __exr_cstr_lit, a `&'static CStr`; before the `no_std` return, which a
    //  program needing nothing else takes)
    if sc.any("prelude: a c string literal", &has_cstr_literal) {
        need.insert("__exr_cstr_lit");
        need.insert("CStr");
    }
    if need.contains("min_value") || need.contains("r#min_value") {
        need.extend(INTEGER_MIN_FUNCTIONS);
    }
    if need.contains("max_value") || need.contains("r#max_value") {
        need.extend(INTEGER_MAX_FUNCTIONS);
    }
    if crate::prelude_names::PARTIAL_ORDER_METHOD_NAMES.iter().any(|&method| need.contains(method))
        && sc.has_text("Ord")
    {
        // (a path to one of them, `PartialOrd::lt`, `<T as PartialOrd>::ge`: each asked by part)
        for name in ["lt", "le", "gt", "ge"] {
            let at_path = |t: &str, at: usize| {
                let segment = skip_trivia(&t[at + 2..]);
                let segment = segment.strip_prefix("r#").unwrap_or(segment);
                segment.get(..2) == Some(name) && !segment[2..].starts_with(|c: char| c.is_alphanumeric() || c == '_')
            };
            if sc.any_at_by_part(&format!("a path to the PartialOrd method {name}"), "::", &at_path)
                && let Some(helper) = partial_order_fn(name)
            {
                need.insert(helper);
            }
        }
    }
    // (`X::eq`, `<X as PartialEq>::ne` and `PartialOrd::partial_cmp` as values, of std's impls or a derive's, which
    // have no fn: the glue acg's qualified_ord_value makes the value of)
    for (name, path, helper) in [("eq", "::eq", "__exr_eq_dyn"), ("ne", "::ne", "__exr_ne_dyn"), ("partial_cmp", "::partial_cmp", "__exr_pcmp_dyn")] {
        if need.contains(name) && sc.has(path) {
            need.insert(helper);
        }
    }
    // (an `async fn` / block's `__AsyncFut<T>`, which the parser names: before the `no_std` return too (the rest of
    //  its items below))
    if sc.has("async") {
        need.insert("__AsyncFut");
    }
    // A dependency's inner attributes can appear after the root crate's items in the flattened source.
    // Only the root crate selects whether the executable needs the std panic runtime.
    let no_std = user_items.iter()
        .take_while(|item| item.kind == crate::lexer::ItemKind::InnerAttr)
        .any(|item| matches!(item.idents.as_slice(), &[(start, end)] if &user_src[start as usize..end as usize] == "no_std"));
    if need.is_empty() && no_std {
        return String::new();
    }
    // (whether the program has std: not `#![no_std]`, or a no_std crate that uses std all the same, as proc-macro2
    // does (`extern crate std;`, gone from the text by now, and its `std::` paths))
    let uses_std = !no_std || sc.has("std::");
    // (Duration is not in std's prelude: without `time` written (`use std::time::Duration` / `time::Duration`),
    // `Duration` is the program's own or an error)
    // (a std path to it the program's own `Duration` shadows is `__p_Duration` by now (std_paths_to_shadowed): the
    // prelude's, though `time` is gone from the text)
    if need.contains("Duration") && !sc.has("time") && !sc.has("__p_Duration") {
        need.remove("Duration");
    }
    // (`iter::Empty` likewise: `Empty` alone is usually a variant of the program's own enum)
    if need.contains("Empty") && !sc.has("iter::") && !sc.has("__p_Empty") {
        need.remove("Empty");
    }
    if need.contains("Repeat") && !sc.has("iter::") && !sc.has("__p_Repeat") {
        need.remove("Repeat");
    }
    // (`btree_map::Iter<'a, K, V>` / `vec_deque::Iter<'a, T>` / `hash_set::Iter<'a, T>`, named by their std paths: the
    // prelude's types ast_types gives them, `BtIter` / `DqIter` / `HmKeys`, which the program does not name (itertools'
    // `impl PeekingNext for alloc::collections::btree_map::Iter<'a, K, V>`). The module's name alone: a macro's expansion
    // spaces the path its fragment gives)
    let btree_map = sc.has("btree_map");
    if btree_map {
        need.extend(["BTreeMap", "BtIter", "BtIterMut", "BtIntoIter"]);
        // (the type's name as written, `btree_map::Keys<K, V>`, which is not one of the prelude's own names)
        if need.contains("Keys") || need.contains("Values") || sc.has("Keys") || sc.has("Values") {
            need.extend(["__BtProjection", "Iterator", "next"]);
        }
        // (`btree_map::ValuesMut<K, V>`, which ast_types reads as the slice's `IterMut<V>` that `values_mut()` returns)
        if sc.has("ValuesMut") {
            need.extend(["IterMut", "Iterator", "next"]);
        }
    }
    let hash_map = sc.has("hash_map");
    for (m, tys) in [
        ("vec_deque", &["VecDeque", "DqIter", "DqIterMut", "DqIntoIter"][..]),
        ("hash_set", &["HashSet", "HmSetIter", "SetIntoIter", "HashMap"][..]),
    ] {
        if sc.has(m) {
            need.extend(tys.iter().copied());
        }
    }
    // Expanded paths can put whitespace around the path separator.
    if need.contains("Iter") && sc.has("linked_list") {
        need.extend(["LinkedList", "__LinkedListIter"]);
    }
    if need.contains("LinkedList") || need.contains("__LinkedListIter") {
        if need.contains("rev") || need.contains("next_back") {
            need.insert("DoubleEndedIterator");
        }
        if need.contains("len") {
            need.insert("ExactSizeIterator");
        }
    }
    if need.contains("Iter") && (sc.has("btree_set::Iter") || sc.has("binary_heap::Iter")) {
        need.extend(["__SetHeapIter", "Iterator", "next"]);
    }
    // (`btree_map::IntoKeys<K, V>` / `IntoValues`, named as types: the map's `into_keys()` / `into_values()` iterators)
    if btree_map {
        for (std, own) in [("IntoKeys", "__BtIntoKeys"), ("IntoValues", "__BtIntoValues")] {
            if sc.has(std) {
                need.insert(own);
            }
        }
    }
    if hash_map {
        need.insert("HashMap");
        for (std, own) in [("IntoKeys", "HmIntoKeys"), ("IntoValues", "HmIntoValues")] {
            if need.contains(std) {
                need.insert(own);
            }
        }
    }
    if need.contains("len") && ["HmIntoKeys", "HmIntoValues", "into_keys", "into_values"].iter().any(|n| need.contains(n))
        && need.contains("HashMap")
    {
        need.insert("ExactSizeIterator");
    }
    if need.contains("partition_point") {
        need.insert("__exr_slice_partition_point");
    }
    let btree_into_len = need.contains("len")
        && (btree_map || need.contains("BTreeMap"))
        && ["into_iter", "into_keys", "into_values", "__BtIntoKeys", "__BtIntoValues"].iter().any(|name| need.contains(name));
    // Select the owning array iterator for written array iteration or an explicit standard type.
    if (need.contains("into_iter") && sc.any_pre("array_iteration_syntax", &["["], &has_array_iteration_syntax))
        || need.contains("__ArrayIntoIter")
        || need.contains("splice")
        // (`f([a, b])` of `fn f<I: IntoIterator>(items: I) { items.into_iter() .. }`)
        || (need.contains("into_iter") && sc.has("IntoIterator") && (sc.has("from_fn") || sc.any("array_value", &has_array_value)))
        // (`a.into_iter()` with `a: A` of a `type A = [Token; 2];`)
        || (need.contains("into_iter") && sc.any_pre("array_alias", &["= ["], &has_array_alias))
        || ((need.contains("chain") || need.contains("zip")) && sc.any_pre("array_chain_argument", &["(["], &has_array_chain_argument))
        || (need.contains("IntoIter") && sc.has("array") && sc.any("array_into_iter_fn", &|s| {
            crate::lexer::may_have_module_function(s, "array", "IntoIter") && has_module_function(s, b"array", b"IntoIter")
        }))
    {
        need.extend(["__ArrayIntoIter", "__exr_array_into_iter"]);
        if need.contains("next_back") || need.contains("rev") {
            need.insert("DoubleEndedIterator");
        }
        if need.contains("len") {
            need.insert("ExactSizeIterator");
        }
    }
    // (`a.zip(&v)` / `a.chain([x])`: codegen makes Vec / array arguments `.iter()` / `.into_iter()`; `a.zip(dst)` with
    //  dst: &mut [T] is its `.iter_mut()`)
    if need.contains("zip") || need.contains("chain") {
        need.insert("into_iter");
        need.insert("iter");
        need.insert("iter_mut");
    }
    // A macro-expanded impl can use zip before its name enters the item index.
    if sc.has_text("zip") && sc.any("iter_zip_fn", &|s| {
        crate::lexer::may_have_module_function(s, "iter", "zip") && has_module_function(s, b"iter", b"zip")
    }) {
        // Core helpers are indexed by the name without `__core_`.
        need.extend(["zip", "core", "IntoIterator", "Iterator", "next"]);
    }
    // (`arr.into_iter()` on an array variable is `arr.iter().copied()`, which codegen writes without the name)
    if need.contains("into_iter") {
        need.insert("copied");
    }
    // (`io::Error` / `io::Result<T>` and grouped imports of those names need IoError. Resolve them before selecting
    // formatting helpers, which IoError's constructors below may need even when the source never formats anything.)
    if (sc.has("io::") && (sc.has("io::Error") || sc.has("io::Result")))
        || ((need.contains("Result") || sc.has("Error")) && grouped_io_type_import(sc.src))
    {
        need.extend(["IoError", "Result"]);
    }
    if ["RangeFull", "RangeTo", "RangeToInclusive", "RangeFrom"].iter().any(|range| need.contains(range))
        && sc.has("Debug")
    {
        need.extend(["__open_range_debug", "fmt"]);
    }
    // Formatting macros: Formatter and the output functions (codegen calls them; the source never names them)
    if ["format", "print", "println", "eprint", "eprintln", "write", "writeln", "fmt", "Formatter"]
        .iter()
        .any(|n| need.contains(n))
        // (a `dyn ToString`, which the type check reads as a `dyn Display`)
        || sc.has("format_args") || sc.has("dyn ToString") || sc.has("dyn std::string::ToString")
        || sc.any_pre("nonliteral_to_string", &[".to_string()"], &nonliteral_to_string)
        // (and by a path, `ToString::to_string(&x)` / `.map(u8::to_string)`: a method call `x.to_string()` there too)
        || sc.has("::to_string")
        || sc.any_pre("panic_with_args", &PANIC_MACROS, &panic_with_args)
        // (a failing assert_eq! / assert_ne! prints left / right with {:?}; no_std only calls the panic_handler)
        || ((sc.has("assert_eq!(") || sc.has("assert_ne!(")) && uses_std)
        // (a formatted panic of a no_std crate that uses std: it formats its message as a std program's does)
        || (no_std && uses_std && sc.any_pre("panic_with_args", &PANIC_MACROS, &panic_with_args))
    {
        need.extend(FMT_NAMES.iter().copied());
        if sc.has("?}") || sc.has("assert_eq!") || sc.has("assert_ne!") || sc.has("dbg!") {
            need.extend(["__range_debug", "__open_range_debug"]);
        }
        // (a raw pointer's `{:?}`, its address, and a fn pointer's, also of one no type the program writes names:
        // the pointer `[foo, bar]` / `if c { foo } else { bar }` coerces both fn items to, a slice's `as_ptr()`. The
        // helper is generic, so nothing more is built where nothing calls it)
        if sc.has("?}") || sc.has("*const") || sc.has("*mut") || sc.has("fn(") || sc.has("fn (") || sc.has("AtomicPtr") {
            need.insert("__exr_fmt_ptr");
        }
        // (`{:p}`, `{pointer:p}`: a thin pointer's address, a slice's / dyn's `Pointer { addr, metadata }`)
        if has_ptr_spec(&mut sc) || sc.has("?}") && (sc.has("*const") || sc.has("*mut") || sc.has("NonNull")) {
            need.extend(["__exr_fmt_ptr", "__exr_fmt_fat_ptr", "__exr_fmt_dyn_ptr"]);
        }
    }
    // `vec![..]` becomes Vec::with_capacity + push, and `"..".to_string()` becomes String::from
    if need.contains("vec") {
        need.extend(["Vec", "with_capacity", "push", "__exr_memset"]);
    }
    // (`"a".try_into()` into a String is `String::from("a")`, which no word of the source names)
    if need.contains("String") && sc.has("try_into") {
        need.insert("from");
    }
    if need.contains("to_string") || need.contains("to_owned") {
        need.extend(["String", "from"]);
    }
    // (`m.get("k")` of a map or set keyed by String: std's `String: Borrow<str>`, the text as a String to look up with,
    // which String::from makes (acg's argument coercion), whether or not the program names a conversion. Where the
    // program writes a map or set of String keys: one that names String and a map of other keys apart (cratebench's
    // fnv app, a map of u64 and a `{:?}`) does not pay for the prelude's conversions)
    if need.contains("String")
        && ["HashMap", "HashSet", "BTreeMap", "BTreeSet"].iter().any(|n| need.contains(n))
        && string_keyed(&mut sc)
        && ["get", "get_mut", "contains_key", "contains", "remove", "remove_entry", "get_key_value", "take", "index", "["].iter().any(|n| sc.has(n))
    {
        need.insert("from");
    }
    // A raw pointer's as_ref/as_mut returns Option even if the caller never names it.
    if need.contains("as_ref") || need.contains("as_mut") {
        need.insert("Option");
    }
    // Add the iterator parts only when Iterator (an adapter or a consuming method) is used.
    // A bare `for x in v.iter()` needs none: codegen loops over it directly
    // (iterator chains always start with a producer (iter / into_iter / chars / a range / a user impl Iterator).
    //  Option::map or a fold on the program's own type alone does not add them)
    let producer = ["iter", "iter_mut", "into_iter"].iter().any(|n| need.contains(n));
    let ptr_path = sc.has("ptr::");
    if ptr_path && sc.has("ptr::addr_eq") {
        need.insert("__exr_ptr_addr_eq");
    }
    if ptr_path && sc.has("ptr::eq") {
        need.insert("__exr_ptr_eq");
    }
    if need.contains("eq") || need.contains("ne") {
        need.extend(["__exr_const_ptr_ref_eq", "__exr_mut_ptr_ref_eq"]);
    }
    // `<*const T>::cast_mut` and `<*mut T>::cast_const` resolve to prelude fn items.
    for (name, helper) in [
        ("cast_mut", "__exr_ptr_cast_mut"),
        ("cast_const", "__exr_ptr_cast_const"),
        ("map_addr", "__exr_ptr_map_addr"),
    ] {
        if need.contains(name) {
            need.insert(helper);
        }
    }
    if need.contains("add") && sc.has("::add") {
        need.insert("__exr_primitive_add");
    }
    if need.contains("saturating_add") {
        need.insert("__exr_int_saturating_add");
    }
    // (`__core_ptr_swap`, whose definition is looked up as `ptr_swap`)
    if ptr_path && sc.has("ptr::swap") {
        need.insert("ptr_swap");
    }
    if need.contains("replace") && sc.has("ptr") {
        need.insert("ptr_replace");
    }
    // (`__core_assert_unchecked`, which the lexer writes for `core::hint::assert_unchecked(c)` in a module (rapidhash's
    // `util::hints::assume`), looked up as `assert_unchecked`: a name the rewritten source no longer has)
    if sc.has_text("__core_assert_unchecked") {
        need.insert("assert_unchecked");
    }
    // (`__core_slice_from_ref` / `_mut`, looked up as `slice_from_ref` / `slice_from_mut`. Only for a program that
    // names `from_ref` / `from_mut` (ptr's, `__core_from_ref`, is in need then): a look in need, not a search of the
    // whole source on every build)
    for (name, path, f) in [("from_ref", "slice::from_ref", "slice_from_ref"), ("from_mut", "slice::from_mut", "slice_from_mut")] {
        if need.contains(name) && sc.has(path) {
            need.insert(f);
        }
    }
    // Skip the member scans when neither Ref nor RefMut appears in the source.
    if sc.has_text("Ref") {
        for (path, f) in [
            ("Ref::map", "__exr_ref_map"),
            ("RefMut::map", "__exr_refmut_map"),
            ("Ref::clone", "__exr_ref_clone"),
            ("Ref::filter_map", "__exr_ref_filter_map"),
            ("Ref::map_split", "__exr_ref_map_split"),
            ("RefMut::filter_map", "__exr_refmut_filter_map"),
            ("RefMut::map_split", "__exr_refmut_map_split"),
        ] {
            if sc.has(path) {
                need.extend([f, "__core_forget", "forget"]);
            }
        }
    }
    if need.contains("spin_loop_hint") {
        need.insert("spin_loop");
    }
    // (also with one space on each side, as a `macro_rules!` expansion of items writes it: asked of this path alone,
    // since most programs with a macro have such paths, and asking it of every path costs each of them)
    if sc.has("array::from_fn") || sc.has_text("array :: from_fn") {
        need.insert("__exr_array_from_fn");
    }
    if sc.has_text("each_mut") {
        need.extend(["__exr_array_each_mut", "MaybeUninit"]);
    }
    if sc.has_text("each_ref") {
        need.extend(["__exr_array_each_ref", "MaybeUninit"]);
    }
    // (an array's `map`: the receiver's type is not known here, so any `.map(` of a text that writes an array type or
    // a repeat, `[T; N]` / `[0; 4]`, or a `.map(` on a `[..]` or on a name bound to an array literal, `let a = [1, 2]`)
    // (writes_array_len by part, kept for the dependencies' part: the scan of their megabytes. A `[` that is no array's
    //  does not run on past an item's end, which a `}` or a call's `(` ends it at)
    if sc.has(".map(") && (sc.whole_by_part("prelude: writes an array type or a repeat", &writes_array_len) || map_on_array(sc.src) || sc.has_text("each_mut") || sc.has_text("each_ref")) {
        need.extend(["__exr_array_map", "MaybeUninit"]);
    }
    // (`R: RangeBounds<usize>`: what a caller passes for it, `1..2` / `..7` / `..`, are the range types, which a
    // program may never name)
    // (Wrapping / Saturating arithmetic: their impls' trait and the integers' methods they call)
    if need.contains("Wrapping") || need.contains("Saturating") {
        need.extend(["__WrapSat", "__w_add", "__w_sub", "__w_mul", "__s_add", "__s_sub", "__s_mul", "wrapping_add", "wrapping_sub", "wrapping_mul", "saturating_add", "saturating_sub", "saturating_mul"]);
        // (and a signed Saturating's `-`, saturating_neg, for a program whose own text names Saturating: not every one
        // whose dependency (serde's) brings the wrappers; / and %'s helpers come with their impls)
        if need.contains("Saturating") && sc.has_crate("Saturating") {
            need.extend(["__SatNeg", "__s_neg", "saturating_neg"]);
        }
    }
    if sc.has("RangeBounds") {
        need.extend(["Range", "RangeInclusive", "RangeFrom", "RangeTo", "RangeToInclusive", "RangeFull", "Bound", "start_bound", "end_bound"]);
    }
    if sc.has("Bound") {
        need.insert("__bound_pair_range");
    }
    if sc.has("Bound") || sc.has("RangeBounds") || sc.has("SliceIndex") {
        need.extend(["Bound", "__exr_slice_bound_pair"]);
    }
    // (`I: SliceIndex<[T]>`: the index types its impls are for, which a program may never name)
    if sc.has("SliceIndex") {
        need.extend(["SliceIndex", "__slice_ix", "Range", "RangeInclusive", "RangeFrom", "RangeTo", "RangeToInclusive", "RangeFull"]);
    }
    if sc.has("size_of") { need.insert("__exr_size_of_item"); }
    if sc.has("align_of") { need.insert("__exr_align_of_item"); }
    if sc.has("catch_unwind") {
        need.extend(["__exr_panic_catch_unwind", "__exr_wasm_catch_unwind", "__exr_cleanup_head", "__exr_cleanup_restore", "__exr_cleanup_push", "__exr_cleanup_prefix", "__exr_cleanup_slice", "__exr_cleanup_replace", "__exr_cleanup_allocation"]);
        need.extend(FMT_NAMES.iter().copied());
    }
    // (a Peekable named in a type, `&mut Peekable<vec::IntoIter<i32>>`: its iterator's Item, through the Iterator
    // impls, which a program that calls nothing on it does not bring)
    if sc.has("Peekable") {
        need.insert("Iterator");
    }
    // (std paths the prelude has under another name: io's Take, fs's TryLockError, fmt's from_fn)
    if sc.has("io::Take") {
        need.insert("__IoTake");
    }
    if sc.has("TryLockError") && sc.has("fs") {
        need.insert("__FsTryLockError");
    }
    // (`__core_fmt_from_fn` is looked up as `fmt_from_fn`)
    if sc.has("from_fn") && sc.has("fmt") {
        need.extend(["fmt_from_fn", "FromFn"]);
    }
    if sc.has("io::empty") || sc.has("io::Empty") {
        need.extend(["__IoEmpty", "__exr_io_empty"]);
    }
    if sc.has("io::read_to_string") {
        need.extend(["__exr_io_read_to_string", "Read", "read_to_string"]);
    }
    if sc.has("Successors") {
        need.extend(["__IterSuccessors", "Iterator"]);
    }
    // (`env::join_paths(v)` iterates what it is given: a Vec's IntoIterator)
    if need.contains("join_paths") {
        need.extend(["IntoIterator", "Iterator", "IntoIter", "into_iter", "next", "__ArrayIntoIter", "__exr_array_into_iter"]);
    }
    // (`env::home_dir()` without $HOME reads the user's entry in /etc/passwd)
    if need.contains("home_dir") {
        need.extend(["lines", "split", "parse", "collect", "is_empty"]);
    }
    // (an iterator's own methods that are no iterator method, `it.as_slice()` of a vec::IntoIter: the impl is an
    // iterator's)
    if need.contains("IntoIter") && (need.contains("as_slice") || need.contains("as_mut_slice")) {
        need.insert("Iterator");
    }
    // (one that a fn takes, `v: vec::IntoIter<T>`, with nothing that makes it)
    if sc.has("IntoIter<") {
        need.extend(["Iterator", "next"]);
    }
    // (`v.extend([x])` and `v.splice(.., w)` take the items out of what they are given)
    if need.contains("splice") || need.contains("extend") && sc.has(".extend([") {
        need.extend(["Vec", "with_capacity", "push", "IntoIterator", "Iterator", "IntoIter", "into_iter", "next"]);
    }
    // (a slice's `repeat`, `[1, 2].repeat(3)`: the text's own makes no Vec)
    if need.contains("repeat") && (need.contains("Vec") || need.contains("vec") || sc.has("&[") || sc.has("].repeat(")) {
        need.extend(["Vec", "with_capacity", "push"]);
    }
    // (BufReader's seek_relative seeks its reader past the buffer)
    if need.contains("seek_relative") {
        need.insert("Seek");
    }
    // (std::str's / std::slice's / the collections' iterator types named by their paths, which ast_types reads as the
    // prelude's own: `std::str::Lines<'a>` is the Split that `lines()` gives, `binary_heap::Drain<'a, T>` an IntoIter)
    if sc.has("str::") || sc.has("slice::") || sc.has("_heap::") || sc.has("_set::") || sc.has("env::") {
        // (and their Iterator impls, as for a Peekable: a value of the named type whose `next()` is called is reached
        // through the type, not through the method that makes it)
        for &(path, names) in STD_ITER_TYPE_PATHS {
            if sc.has(path) {
                need.extend(names.iter().copied());
                need.insert("Iterator");
            }
        }
    }
    if sc.has("format_args") {
        need.extend(["__exr_fmt_arguments", "__exr_fmt_literal_arguments"]);
    }
    // (`use std::io::prelude::*`: Read, Write, BufRead and Seek, which no word of the source names. The word first:
    // a path that is not there reads the whole source for a spaced one, `io  ::  prelude`. Before what asks for Write:
    // a `write!` into a writer takes its write_fmt and write_all. `use std::io::{self, prelude::*}` too)
    if sc.has_text("prelude") && (sc.has("io::prelude") || (sc.has_text("prelude::*") && sc.has("io::{"))) {
        need.extend(["Read", "Write", "BufRead", "Seek"]);
    }
    if sc.has_text("new_in") && sc.has_text("Box") {
        need.extend(["__exr_box_new_in", "__AllocBox", "Allocator", "Layout", "NonNull", "AllocError",
            "allocate", "deallocate", "deref", "deref_mut", "__core_handle_alloc_error"]);
    }
    // An implementation can name GlobalAlloc without using System.
    let global_trait = sc.has_text("GlobalAlloc");
    let custom_allocator = global_trait && sc.has_text("global_allocator");
    let va_list = may_have_range && sc.has_text("...") && sc.has_text("extern");
    if global_trait {
        need.extend(["GlobalAlloc", "System", "Layout", "alloc", "dealloc"]);
    }
    // A coercion to dyn Allocator also needs both vtable entries.
    if sc.has_text("Allocator") && (need.contains("System") || need.contains("Global")) {
        need.extend(["Allocator", "allocate", "deallocate", "Layout", "NonNull", "AllocError"]);
    }
    if need.contains("write") || need.contains("writeln") || need.contains("write_fmt") {
        if need.contains("Write") {
            need.extend(["write_fmt", "write_all", "__exr_fmt_arguments", "__exr_fmt_status", "__exr_io_piece", "__exr_io_start"]);
        } else if need.contains("__FWr") || need.contains("write_fmt") {
            need.extend(["write_fmt", "__exr_fmt_arguments"]);
        }
    }
    // (`Vec::from(b)` / `From::from(b)` / `b.into()` of a `Box<[T]>`: its into_vec. Only where a boxed slice is written
    // (`Box<[u8]>`, `Box < [u8] >`) or made (`v.into_boxed_slice()`): a program with boxes, vectors and `into`
    // (bench/gen_traits.py) has no use for it)
    // (the `Box`es found by the index: a pass over the whole source for them was 0.15% of an app's build)
    let src = sc.src;
    let boxed_slice = need.contains("into_boxed_slice")
        || need.contains("Box") && sc.has("Box") && sc.any_text_match("Box", |i| boxed_slice_at(src, i));
    if boxed_slice && (need.contains(VEC_FROM) || need.contains("Vec") && (need.contains("into") || sc.has("From"))) {
        need.insert("into_vec");
    }
    if need.contains("BoxedArrayIntoIter") || need.contains("into_iter") && need.contains("Box") && sc.has("Box") && sc.has("[") {
        need.extend(["BoxedArrayIntoIter", "__exr_box_array_into_iter", "__exr_box_slice_into_vec", "IntoIter", "Vec", "Iterator"]);
    }
    if need.contains("into_vec") || boxed_slice && need.contains("into_iter") {
        need.extend(["__exr_box_slice_into_vec", "Vec"]);
    }
    if need.contains("into_boxed_bytes") {
        need.insert("__exr_boxstr_into_boxed_bytes");
    }
    // A function item can refer to the standard reflexive `From<T> for T`.
    if sc.has("From") && sc.has("from") {
        need.insert("identity");
    }
    // (and `T::from` as a fn value, not called (`.map(String::from)` of Strings): the reflexive one is `identity`)
    if !need.contains("identity") && sc.has("::from") && crate::lexer::match_indices_mm(src, "::from").any(|(i, _)| {
        let rest = src[i + "::from".len()..].trim_start();
        !rest.starts_with(|c: char| c == '(' || c == '_' || c.is_alphanumeric())
    }) {
        need.insert("identity");
    }
    // (`Box::from(s)` of a slice is `s.to_vec().into_boxed_slice()`)
    // (`U::from(x)` with U such a Box too, in a fn of the crate's with `U: From<T>`)
    if sc.has("Box") && (type_function_path(&mut sc, "Box", "from")
        || need.contains("from") && bound_by_from(&mut sc) && (sc.has("Box<[") || sc.has("Box<str>")))
    {
        need.extend(["__exr_box_new", "__core_identity"]);
        if sc.has("Error") {
            need.insert("__exr_box_from_error");
        }
        need.extend(["to_vec", "__exr_slice_to_vec", "Vec", "into_boxed_slice"]);
        // (and of a `&str` / a String, `s.to_string().into_boxed_str()`)
        need.extend(["to_string", "String", "into_boxed_str"]);
    }
    // (`string::ParseError` as a type: std's alias of Infallible, what `String::from_str` fails with)
    if sc.has("string::") && sc.has("ParseError") {
        need.insert("Infallible");
    }
    // (`string::Drain<'a>` as a type: the prelude's StrDrain, what `String::drain` gives)
    if sc.has("string::") && sc.has("Drain") {
        need.extend(["StrDrain", "String", "drain", "Iterator", "next"]);
    }
    // (`s.get(a..b)` of a str: the prelude's `__exr_str_get_sub`, kept only for a `.get(` of a range)
    if sc.has(".get(") && get_of_range(sc.src) {
        need.extend(["__exr_str_get_sub", "__exr_str_is_char_boundary", "__exr_sub"]);
    }
    // (`option::IntoIter<T>` / `option::Iter<'a, T>` as types: the prelude's OptIter, what Option's iterators are)
    if sc.has("option::") && (sc.has("IntoIter") || sc.has("Iter<")) {
        need.extend(["OptIter", "Option", "Iterator", "next", "__optiter_ext"]);
    }
    if need.contains("Iter") && sc.has("result::Iter") {
        need.extend(["__ResultIter", "Iterator", "next"]);
    }
    if sc.has("Box") && sc.has("new_uninit") {
        need.extend(["__exr_box_new_uninit", "MaybeUninit", "uninit"]);
    }
    if sc.has("Box") && sc.has("assume_init") {
        need.extend(["__exr_box_assume_init", "MaybeUninit"]);
    }
    if sc.has("Box") && sc.has("write") && type_function_path(&mut sc, "Box", "write") {
        need.extend(["__exr_box_write", "MaybeUninit"]);
    }
    // (`Box::new` / `Box::as_ref` / `Box::as_mut` as values: the prelude's fns that call them)
    if sc.has("Box::") && sc.any("prelude: a Box of a fn value", &box_fn_value) {
        need.extend(["__exr_box_new", "__exr_box_as_ref", "__exr_box_as_mut", "__exr_box_into_raw"]);
    }
    if need.contains("BinaryHeap") && need.contains("from_iter") && type_function_path(&mut sc, "BinaryHeap", "from_iter") {
        need.extend(["Vec", "IntoIterator", "Iterator", "IntoIter", "into_iter", "next", "extend", "__ArrayIntoIter", "__exr_array_into_iter"]);
    }
    // (`BTreeMap::from_iter(xs)` as written: the Vec of them, as the collection's `from` takes it)
    if need.contains("from_iter") {
        for c in ["HashMap", "HashSet", "BTreeMap", "BTreeSet", "VecDeque"] {
            if need.contains(c) && type_function_path(&mut sc, c, "from_iter") {
                need.extend(["Vec", "from", "reverse", "pop", "insert", "push_back", "with_capacity", "len"]);
                need.extend(["IntoIterator", "Iterator", "IntoIter", "into_iter", "next", "extend", "__ArrayIntoIter", "__exr_array_into_iter"]);
            }
        }
    }
    if need.contains("Vec") && need.contains("from_iter") && type_function_path(&mut sc, "Vec", "from_iter") {
        need.extend(["IntoIterator", "Iterator", "IntoIter", "into_iter", "next", "extend", "__ArrayIntoIter", "__exr_array_into_iter"]);
    }
    // (`Path::to_owned` as a path: a Path's `to_path_buf`, Program::fn_by_p; also spaced as `array :: from_fn` above,
    // tokio's `[from, to].map(Path::to_owned)` being in a `cfg_fs! { .. }` expansion)
    if sc.has("Path::to_owned") || sc.has_text("Path :: to_owned") {
        need.extend(["to_path_buf", "PathBuf"]);
    }
    // (a `Box<str>`'s `into_string` / `clone`: the bytes back as a String, a String's copy boxed again)
    if sc.has("Box<str>") || need.contains("into_boxed_str") {
        need.extend(["__exr_boxstr_into_string", "String", "to_string", "into_boxed_str"]);
    }
    // (and into a `Box<[u8]>`, std's `From<Box<str>>` of it)
    if need.contains("__exr_boxstr_into_string") && (need.contains("into") || need.contains("from")) && sc.has("Box<[u8]>") {
        need.extend(["into_bytes", "into_boxed_slice"]);
    }
    // (`Vec::from(x)` / `x.into()` into a Vec: an array's elements pushed, a copy of a slice, a str's bytes)
    // (and a Vec given as a `From` bound's type, `R::from(x)` / `.map(From::from)` with R = Vec<u8>)
    let expects_vec = need.contains("Vec") || (need.contains("String") && need.contains("from_utf8"));
    if need.contains(VEC_FROM) || expects_vec && (need.contains("into") || sc.has("From")) {
        need.extend(["Vec", "with_capacity", "push", "to_vec", "__exr_slice_to_vec", "as_bytes", "into_bytes"]);
    }
    if sc.has("Cow") {
        need.extend(["Cow", "__CowStr", "__CowSized", "__CowOwned", "Deref", "deref", "into_owned", "to_vec", "__exr_slice_to_vec", "Vec", "String"]);
    }
    if need.contains("CStr") && (need.contains("Cow") || need.contains("ToOwned")) {
        need.extend(["CString", "ToOwned", "Owned", "to_owned", "Borrow", "borrow", "as_c_str"]);
    }
    // (`String::from_utf8_lossy(b)` is a `Cow<str>`, the prelude's __CowStr, with its deref to the text and its
    // conversions, #303)
    if sc.has("from_utf8_lossy")
        || need.contains("to_string_lossy") && (need.contains("CStr") || need.contains("CString"))
    {
        need.extend(["__CowStr", "Deref", "deref", "into_owned", "String", "from_utf8_lossy", "__from_utf8_lossy_owned"]);
    }
    // (`std::rc::Weak` / `std::sync::Weak`: the word is no prelude item's name, and the path tells which of the two)
    // (the module's name as a path segment: `Arc` has "rc" in it, and `async` "sync")
    if sc.has("Weak") {
        // (the word next to a `::`, after whatever is no part of a name: `Option<rc::Weak<T>>`, `use std::{sync};`)
        let mut segment = |m: &str| {
            let is_id = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
            sc.any_at_by_part(&format!("a path segment {m}"), m, &|t, i| {
                let b = t.as_bytes();
                let end = i + m.len();
                (i == 0 || !is_id(b[i - 1])) && !b.get(end).is_some_and(|&c| is_id(c))
                    && (t[end..].trim_start().starts_with("::") || t[..i].trim_end().ends_with("::"))
            })
        };
        if segment("rc") {
            need.insert("__RcWeak");
        }
        if segment("sync") {
            need.insert("__ArcWeak");
        }
    }
    // (`std::process::ExitStatus` / `Output` named without a Command: neither word is a prelude item's name, so the
    // source's text tells)
    let process_name = sc.has("process");
    if need.contains("Command") && !need.contains("CommandExt") && sc.has("unix")
        && sc.any("unix_prelude_import", &imports_unix_prelude)
    {
        need.insert("CommandExt");
    }
    // (`{:?}` of a Command, cmake's `format!("{:?}", cmd)`: only where the program's text names Command. Its paths
    // bring a Command to every program that names a path, and the impl's formatting of the environment to it)
    if need.contains("Command") && sc.has("Command") {
        need.insert("__command_debug");
    }

    if need.contains("ExitCode") && !process_name && !sc.has("__p_ExitCode") {
        need.remove("ExitCode");
    }
    // (std::process::Termination, named by the program: the trait, its `report`, and its impls of `()`, ExitCode and
    // Result)
    if process_name && sc.has("Termination") {
        need.extend(["Termination", "report", "ExitCode"]);
    }
    if process_name {
        if sc.has("ExitStatus") {
            need.insert("__ExitStatus");
        }
        if sc.has("Output") {
            need.extend(["__ProcOutput", "__ExitStatus"]);
        }
        // (a child and its pipes, and what a Command gives it for a stream: `Child` is ChildStdin's start too)
        if sc.has("Child") {
            need.extend(["__Child", "__ChildStdin", "__ChildStdout", "__ChildStderr"]);
        }
        if sc.has("Stdio") {
            need.insert("__Stdio");
        }
    }
    // (`fs::read_dir`'s iterator of DirEntry, which a `for` loop takes, and an entry's path / type / metadata;
    // `fs::remove_dir_all` reads the directory with it)
    if sc.has("read_dir") || sc.has("remove_dir_all") || sc.has("DirEntry") || sc.has("ReadDir") {
        need.extend(["read_dir", "ReadDir", "DirEntry", "Iterator", "next", "PathBuf", "FileType", "Metadata", "symlink_metadata", "__exr_fs_remove_file"]);
    }
    // (std::net's sockets: the addresses a `ToSocketAddrs` gives are a Vec's iterator, which the sockets' own code
    // goes through; a program that only connects names none of these. Or one that bounds by the trait, `A:
    // ToSocketAddrs`, a name `need` does not keep)
    let names_to_socket_addrs = sc.has("ToSocketAddrs") && sc.any("ToSocketAddrs", &|src| names_word(src, "ToSocketAddrs"));
    if ["TcpStream", "TcpListener", "UdpSocket", "ToSocketAddrs", "to_socket_addrs"].iter().any(|n| need.contains(*n))
        || names_to_socket_addrs
    {
        need.extend([
            "ToSocketAddrs", "to_socket_addrs", "SocketAddr", "SocketAddrV4", "SocketAddrV6", "IpAddr", "Ipv4Addr", "Ipv6Addr", "Iterator", "next",
            "into_iter", "IntoIter", "IntoIterator", "Vec", "vec", "IoError", "Result", "Option", "Shutdown", "Duration",
        ]);
    }
    // (std::os::unix::net's: their addresses (`__UnixAddr`, which a signature names and a program seldom does) and
    // what the sockets' own code goes through)
    if ["UnixStream", "UnixListener", "UnixDatagram", UNIX_ADDR, "SocketAddrExt"].iter().any(|n| need.contains(*n)) {
        need.extend([UNIX_ADDR, "__AsBytes", "IoError", "Result", "Option", "Vec", "String", "Shutdown", "Duration", "Debug", "Formatter"]);
    }
    if sc.has("decode_utf16") {
        need.extend(["decode_utf16", "DecodeUtf16", "DecodeUtf16Error", "Iterator", "next", "into_iter", "IntoIter", "IntoIterator", "iter", "copied", "Copied", "Display", "Debug", "Error", "Result", "Option"]);
    }
    if process_name && sc.has("process::id") {
        need.insert("__exr_process_id");
    }
    if need.contains("from_encoded_bytes_unchecked") || need.contains("r#from_encoded_bytes_unchecked") {
        need.insert("__exr_os_from_bytes");
    }
    // (`OsStr::from_bytes(b)` / `OsStrExt::from_bytes(b)`, std::os::unix::ffi's: the same, as a safe fn)
    // (by the text: `from_bytes` is no prelude item's name; "OsStr" is OsStrExt's start too)
    if sc.has("from_bytes") && sc.has("OsStr") {
        need.insert("__exr_os_str_of_bytes");
    }
    if sc.has("OsStrExt") && type_function_path(&mut sc, "OsStrExt", "as_bytes") {
        need.insert("__exr_os_str_as_bytes");
    }
    if sc.has("from_vec") && sc.has("OsString") {
        need.extend(["__exr_os_string_from_vec", "__exr_os_string_into_vec", "into_bytes"]);
    }
    if need.contains(WRITE_CALL) && (need.contains("NonNull") || need.contains("MaybeUninit")) {
        need.insert("write");
    }
    // (a vec::IntoIter's Debug: for a program that writes the type, `vec::IntoIter<T>`, or that formats with `{:?}` /
    // dbg! and makes one; not for every IntoIterator bound)
    if sc.has("IntoIter<") || ((sc.has("?}") || sc.has("dbg!")) && sc.has("into_iter")) {
        need.insert("__intoiter_debug");
    }
    // (and for a call by the trait's path, `OsStringExt::from_vec(bytes)` (dirs-sys's), which takes String's impl)
    if sc.has("OsStringExt") && ["OsStringExt>", ": OsStringExt", "+ OsStringExt", "OsStringExt::"].iter().any(|p| sc.has(p)) {
        need.insert("__os_string_ext_impl");
    }
    if need.contains("into_vec") && need.contains("OsString") {
        need.extend(["__exr_os_string_into_vec", "into_bytes"]);
    }
    if sc.has("create_dir_all") || need.contains("DirBuilder") {
        need.extend(["metadata", "create_dir", "Metadata"]);
    }
    if need.contains("Cow") && need.contains("OsStr") {
        need.insert("__CowOsStr");
    }
    if sc.has("is_separator") {
        need.insert("__exr_path_is_separator");
    }
    if need.contains("push") && ["OsString", "as_os_str", "to_os_string", "into_os_string"]
        .iter().any(|name| need.contains(name))
    {
        need.extend(["__push_os", "__AsPathStr", "push_str"]);
    }
    if need.contains("OsString") && need.contains("from") {
        need.extend(["__exr_os_string_from_ref", "__AsPathStr", "into_os_string"]);
    }
    // std::path / std::process::Command / env::var_os / split_paths / fs::remove_file
    let into_boxed_path = need.contains("into_boxed_path");
    if into_boxed_path || need.contains("current_exe") || need.contains("canonicalize") || need.contains(UNIX_ADDR) && sc.has("as_pathname")
        // (the methods of an OsString the program does not name: `env::var_os(k)?.to_string_lossy()`, whose `var_os` is
        // `__vros` here already, and `env::args_os()`'s items)
        || (need.contains("__vros") || need.contains("__vrsos") || sc.has("args_os"))
            && ["to_str", "to_string_lossy", "as_encoded_bytes", "to_os_string", "as_os_str"].iter().any(|m| need.contains(m))
        || ["std::path", "PathBuf", "Path::", "&Path", "process::Command", "Command::new", "var_os", "split_paths", "remove_file", "OsStr", "read_link", "read_dir", "create_dir", "remove_dir", "temp_dir", "current_dir", "DirEntry", "ReadDir", "fs::rename", "DirBuilder"]
        .iter()
        .any(|n| sc.has(n))
    {
        let names_boxed_path = need.contains("Box") && need.contains("Path");
        need.extend([
            "Path", "OsStr", "OsString", "PathBuf", "__PathExt", "__AsPathStr", "__AsBytes", "__exr_path_new", "__exr_path_mode",
            "__exr_fs_remove_file", "__exr_fs_rename", "__exr_fs_read_link", "__exr_has_nul", "from_utf8", "as_mut_ptr", "vec", "__exr_env_var_os", "__exr_env_split_paths", "IntoIter", "into_iter", "Deref", "deref",
            "Command", "__ExitStatus", "__ProcOutput", "IoError", "Result", "Option", "String", "Vec", "Display", "Debug", "push", "split",
            "SplitStr", "Iterator", "next", "trim_end_matches", "rfind", "truncate", "starts_with", "ends_with", "push_str",
            "IntoIterator", "__extend_copy", "file_stem", "set_extension", "__exr_c_path", "__exr_cstr",
        ]);
        if sc.has("to_owned") {
            need.insert("to_path_buf");
        }
        if into_boxed_path || names_boxed_path {
            need.extend(["__BoxPath", "AsRef"]);
            for (name, helper) in [
                ("into_raw", "__exr_boxed_path_into_raw"),
                ("from_raw", "__exr_boxed_path_from_raw"),
                ("leak", "__exr_boxed_path_leak"),
            ] {
                if need.contains(name) {
                    need.insert(helper);
                }
            }
        }
        if need.contains("Cow") && sc.has("Path") {
            need.insert("__CowPath");
        }
        if need.contains("collect") && sc.has("PathBuf") {
            need.insert("__pathbuf_from_iter");
        }
        if need.contains("ancestors") || need.contains("Ancestors") {
            need.extend(["ancestors", "Ancestors", "parent", "FusedIterator"]);
        }
        if need.contains("get_args") || need.contains("CommandArgs") {
            need.extend(["CommandArgs", "ExactSizeIterator", "len"]);
        }
        if sc.has("to_owned") {
            need.insert("to_path_buf");
        }
        if sc.has("strip_prefix") {
            need.extend(["__PathStripPrefix", "__exr_path_strip_prefix", "StripPrefixError", "Error", "Formatter", "__FmtError", "__exr_path_trim_end"]);
        }
        if sc.has("Path") && sc.any("Path", &|src| names_word(src, "Path"))
            || sc.has("PathBuf") && (sc.has("starts_with") || sc.has("ends_with") || sc.has("sort") || sc.has("sort_unstable"))
        {
            need.extend(["__exr_path_cmp", "as_path"]);
            if sc.has("sort") || sc.has("sort_unstable") {
                need.extend(["sort_by", "__exr_path_order", "__exr_path_buf_order"]);
            }
            if sc.has("starts_with") { need.insert("__exr_path_starts_with"); }
            if sc.has("ends_with") { need.insert("__exr_path_ends_with"); }
        }
        // (a PathBuf's IntoIterator by reference, `for part in &path_buf`: an item that names a PathBuf and iterates
        // by reference, or `&PathBuf` written where the program bounds by IntoIterator. Not for a program with a
        // PathBuf (thiserror's AsDisplay of one, serde's impls) and some loop elsewhere; the crate's own PathBuf)
        let pathbuf_iter = sc.has("PathBuf") && sc.crate_may_have("PathBuf") && {
            let bound = sc.has("IntoIterator");
            let key = if bound { "a PathBuf iterated or referred to" } else { "a PathBuf iterated" };
            let finders = [memchr::memmem::Finder::new(b"in &"), memchr::memmem::Finder::new(b"into_iter")];
            sc.any_at_by_part(key, "PathBuf", &|t, at| path_buf_iterated_at(t, at, bound, &finders))
        };
        if pathbuf_iter {
            need.insert("__pathbuf_into_iter");
        }
        if need.contains("__exr_path_cmp") || sc.has("components") || sc.has("Component") || sc.has("Components") || sc.has("path::Iter") || need.contains("__exr_path_strip_prefix")
            || sc.has("iter") && (sc.has("Path::") || sc.has("std::path") || sc.has("&Path"))
            || pathbuf_iter
        {
            need.extend(["components", "Component", "Components", "PrefixComponent", "__PathIter", "__PathComponents", "as_os_str",
                         "iter", "DoubleEndedIterator", "next_back", "FusedIterator"]);
            // (the Debug of Components and of a path's Iter: for a program that names them or iterates a path, not for
            // every one that has the iterators for a Path's own methods. A path iterated: `Path::new(p).iter()`, or an
            // `.iter()` close after a Path / PathBuf, `let p = PathBuf::from(..); println!("{:?}", p.iter())`)
            if sc.has("components") || sc.has("Components") || sc.has("path::Iter")
                || sc.has("iter()") && ((sc.has("Path::") || sc.has("&Path"))
                    || sc.crate_may_have("Path") && {
                        // (the crate's own: a dependency's Path, serde's impls, is not formatted so)
                        let iter = memchr::memmem::Finder::new(b".iter()");
                        sc.any_at_by_part("a path iterated", "Path", &|t, at| {
                            let b = t.as_bytes();
                            iter.find(&b[at..(at + 160).min(b.len())]).is_some()
                        })
                    })
            {
                need.insert("__path_iter_debug");
            }
        }
    }
    if sc.has("NonZero") {
        need.extend(["NonZeroU8", "NonZeroU16", "NonZeroU32", "NonZeroU64", "NonZeroU128", "NonZeroUsize",
            "NonZeroI8", "NonZeroI16", "NonZeroI32", "NonZeroI64", "NonZeroI128", "NonZeroIsize"]);
        if sc.has("try_into") {
            need.insert("try_from");
        }
    }
    // (the prelude's own str methods over a pattern (__StrTrimPattern), whose impls call these: rmatches' rfind,
    // trim_prefix's strip_prefix)
    if ["rmatches", "rmatch_indices", "rsplit_terminator", "trim_prefix", "trim_suffix", "strip_circumfix"].iter().any(|n| need.contains(n)) {
        need.extend(["rfind", "strip_prefix", "strip_suffix"]);
    }
    // (and the path and env fns that read their text, `env::join_paths`'s `contains(':')` and the like)
    if ["join_paths", "absolute", "add_extension", "has_root", "file_prefix", "with_added_extension"].iter().any(|n| need.contains(n)) {
        need.extend(["contains", "find", "starts_with", "ends_with", "split", "Iterator", "next"]);
    }
    // (the slice methods of the prelude's extension traits, through [T]'s own: select_nth_unstable sorts and splits)
    if ["select_nth_unstable", "select_nth_unstable_by", "select_nth_unstable_by_key", "split_first_chunk_mut", "split_last_chunk_mut"]
        .iter().any(|n| need.contains(n))
    {
        need.extend(["sort_by", "split_at_mut", "split_first_mut", "cmp"]);
    }
    if need.contains("from_raw") && need.contains("CString") {
        need.insert("to_vec");
    }
    // The &str split / lines and so on are prelude functions (ones returning an iterator need its parts too)
    for (m, f) in [
        ("split", "__exr_str_split"),
        ("split_whitespace", "__exr_str_split_ws"),
        ("split_ascii_whitespace", "__exr_str_split_ascii_whitespace"),
        ("lines", "__exr_str_lines"),
        ("trim", "__exr_str_trim"),
        ("starts_with", "__exr_str_starts_with"),
        ("ends_with", "__exr_str_ends_with"),
        ("contains", "__exr_str_find"),
        ("find", "__exr_str_find"),
    ] {
        if need.contains(m) {
            need.insert(f);
            if !matches!(m, "split" | "split_whitespace" | "split_ascii_whitespace" | "lines" | "trim") {
                need.insert("__exr_char_utf8");
            }
        }
    }
    for (method, helper) in [
        ("starts_with", "__exr_str_starts_with_chars"),
        ("ends_with", "__exr_str_ends_with_chars"),
        ("find", "__exr_str_find_chars"),
        ("rfind", "__exr_str_rfind_chars"),
        ("contains", "__exr_str_contains_chars"),
        ("matches", "__exr_str_matches_chars"),
        ("match_indices", "__exr_str_match_indices_chars"),
        ("split_inclusive", "__exr_str_split_inclusive_chars"),
        ("trim_start_matches", "__exr_str_trim_start_matches_chars"),
        ("trim_end_matches", "__exr_str_trim_end_matches_chars"),
        ("trim_matches", "__exr_str_trim_matches_chars"),
        ("strip_prefix", "__exr_str_strip_prefix_chars"),
        ("strip_suffix", "__exr_str_strip_suffix_chars"),
        ("rsplit", "__exr_str_rsplit_chars"),
        ("splitn", "__exr_str_splitn_chars"),
        ("rsplitn", "__exr_str_rsplitn_chars"),
        ("split_terminator", "__exr_str_split_terminator_chars"),
        ("split_once", "__exr_str_split_once_chars"),
        ("rsplit_once", "__exr_str_rsplit_once_chars"),
        ("replace", "__exr_str_replace_chars"),
        ("replacen", "__exr_str_replacen_chars"),
    ] {
        // (and the deprecated alias, which lowers to the method's helper: `trim_left_matches(['x', 'y'])`)
        let alias = match method {
            "trim_start_matches" => Some("trim_left_matches"),
            "trim_end_matches" => Some("trim_right_matches"),
            _ => None,
        };
        for method in std::iter::once(method).chain(alias) {
            // (the methods `str` shares with slices and iterators: not their `xs.contains(&x)`)
            let by_ref = matches!(method, "starts_with" | "ends_with" | "strip_prefix" | "strip_suffix");
            // (`has` first: an indexed look, for a method another prelude item needs that the source does not call; where
            // `has` built the index (a large source, which `any` would read whole for each method), its calls are found by
            // the index too)
            if need.contains(method) && sc.has(method) && if sc.large() {
                let (src, (mut char_names, mut own_consts)) = (sc.src, (None, None));
                sc.any_text_match(method, |at| {
                    (at == 0 || !matches!(src.as_bytes()[at - 1], b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' | b'_'))
                        && char_set_call_at(src, &src[at + method.len()..], by_ref, pattern_place(method), &mut char_names, &mut own_consts)
                })
            } else {
                sc.any_pre(helper, &[method], &|src| may_use_char_set_by(src, method, by_ref))
            } {
                need.insert(helper);
                if matches!(method, "strip_prefix" | "strip_suffix") {
                    need.insert("__SplitCharsPattern");
                } else if matches!(method, "rsplit" | "splitn" | "rsplitn" | "split_terminator") {
                    // (an iterator over split_chars's pieces: from the back, at most n of them, or with no empty last one)
                    need.extend(["__SplitCharsPattern", "__exr_str_split_chars", "SplitChars", "CharIndices", "Iterator", "next", "DoubleEndedIterator", "next_back"]);
                } else if let Some(by_fn) = match method {
                    "split_once" => Some("__exr_str_split_once_fn"),
                    "rsplit_once" => Some("__exr_str_rsplit_once_fn"),
                    "replace" => Some("__exr_str_replace_fn"),
                    "replacen" => Some("__exr_str_replacen_fn"),
                    _ => None,
                } {
                    // (a closure helper's, of the set's chars)
                    need.extend(["__SplitCharsPattern", by_fn, "__exr_str_find_fn", "__exr_str_rfind_fn"]);
                } else if method != "starts_with" && method != "ends_with" {
                    need.extend(["__SplitCharsPattern", "__exr_str_find_fn", "__exr_str_rfind_fn", "__exr_no_char", "__exr_char_set", "Vec", "push"]);
                }
            }
        }
    }
    if sc.has("Hash") {
        need.insert("__exr_derived_hash");
    }
    // (`TypeId::of::<T>()`'s requirement of T, which acg calls)
    if sc.has("TypeId") {
        need.insert("__type_id_static");
        if sc.has("of") { need.insert("__exr_type_id_item"); }
    }
    if sc.has("type_name") { need.insert("__exr_type_name_item"); }
    // (a raw or fn pointer's `hash`, its own or a derived Hash's of its field, where the program writes one's type or a
    // NonNull: the helpers that write its address to the hasher)
    if (need.contains("hash") || sc.has("Hash")) && (sc.has("*const") || sc.has("*mut") || sc.has("fn(") || need.contains("NonNull")) {
        need.extend(["__exr_addr_hash", "__exr_addr_meta_hash"]);
    }
    if need.contains("BuildHasher") {
        need.insert("build_hasher");
    }
    if need.contains("HashSet") {
        need.extend(["HashMap", "keys", "into_iter", "contains_key", "next"]);
    }
    if need.contains("HashMap") {
        // (and its hasher, S, of the default `RandomState`)
        need.extend(["__exr_hash", "__exr_hash_bytes", "RandomState"]);
        if need.contains("hash") && user_items.iter().any(|item| {
            matches!(item.kind, ItemKind::ImplMember(_))
                && crate::lexer::prelude_item_name(user_src, &item.idents, true, None) == Some("hash")
        }) {
            need.extend(["__exr_hash_with_trait", "DefaultHasher", "Hash", "Hasher", "hash", "finish"]);
        }
        // (a `Cow<str>` key hashes by its text)
        if need.contains("__CowStr") {
            need.insert("__cow_str_hash");
        }
        // (a key looked up through a program's `impl Borrow<Q> for K` (#304): acg's `__get_by_borrow` and the rest)
        if borrow_impl(&mut sc, user_src) {
            need.extend(["__find_by_borrow", "__get_by_borrow", "__get_mut_by_borrow", "__contains_key_by_borrow", "__contains_by_borrow", "__remove_by_borrow", "is_some"]);
        }
    }
    if need.contains("BTreeMap") || need.contains("BTreeSet") {
        need.extend(["__exr_cmp", "Vec", "insert", "remove", "next"]);
        // (a BTreeSet's borrowed-key helpers, as HashMap's above)
        if need.contains("BTreeSet") && borrow_impl(&mut sc, user_src) {
            need.extend(["__find_by_borrow", "__get_by_borrow", "__get_mut_by_borrow", "__contains_key_by_borrow", "__contains_by_borrow", "__remove_by_borrow", "is_some"]);
        }
        // (a `Cow<str>` key orders by its text)
        if need.contains("__CowStr") {
            need.insert("__cow_str_cmp");
        }
    }
    if need.contains("VecDeque") {
        need.extend(["next", "Drop", "index", "index_mut"]);
        if need.contains(VEC_FROM) || need.contains("Vec") && (need.contains("into") || sc.has("From")) {
            need.insert("__exr_deque_into_vec");
        }
    }
    // (std's `From<BinaryHeap<T>> for Vec<T>`: the heap's `into_vec`)
    if need.contains("BinaryHeap") && (need.contains(VEC_FROM) || need.contains("Vec") && (need.contains("into") || sc.has("From"))) {
        need.insert("into_vec");
    }
    // (`for x in d` of a collection by value: the loop calls its `into_iter`, which no word of the source names. Of
    // a map, a VecDeque or a BinaryHeap only where a loop iterates a place: `for r in m.iter().filter(..)` does not,
    // and the into_iter methods are a cost to every program with a map and a loop, bench/gen_traits.py's)
    if need.contains("BTreeSet") && sc.has("for") && sc.has("in")
        || ["HashMap", "BTreeMap", "VecDeque", "BinaryHeap"].iter().any(|n| need.contains(n)) && for_over_place(user_src)
    {
        need.insert("into_iter");
    }
    // (`for (k, v) in m` with m: `&mut HashMap<K, V>`, or `for (k, v) in &mut m`: the loop calls the map's
    // `iter_mut`, which no word of the source names; so does `for x in &mut d` of a VecDeque, and `in &mut(d)`)
    // (nor `v.into_iter()` with v: `&mut Vec<T>` or `&mut [T]`, which is its `iter_mut`)
    if (need.contains("HashMap") || need.contains("BTreeMap") || need.contains("VecDeque"))
        && sc.has("for")
        && (sc.has("in &mut ") || sc.has("in &mut(") || sc.has("mut HashMap") || sc.has("mut BTreeMap") || sc.has("mut VecDeque"))
        || sc.has("into_iter") && (sc.has("mut Vec") || sc.has("mut ["))
    {
        need.insert("iter_mut");
    }
    // (and any other `&mut` of one, `let m = &mut map;`, `if let Some(m) = maps.get_mut(&k) { for (k, v) in m`,
    // `for x in lists.entry(k).or_default()`, a `m: &mut Map` of a type alias)
    if !need.contains("iter_mut") && sc.has("for")
        && ["HashMap", "BTreeMap", "VecDeque", "LinkedList"].iter().any(|n| need.contains(n))
        && MUT_REFERENCES.iter().any(|word| sc.has(word))
    {
        need.insert("iter_mut");
    }
    if need.contains("BTreeMap") {
        need.insert("index");
    }
    // (a `&CString` coerced to a `&CStr`: CString's Deref, its `as_c_str`)
    if need.contains("CString") && need.contains("CStr") {
        need.insert("as_c_str");
    }
    // A type-only projection such as `<str as ToOwned>::Owned` also needs String.
    if need.contains("Owned") && need.contains("ToOwned") {
        need.insert("String");
    }
    if need.contains("to_owned") {
        need.extend(["ToOwned", "Clone", "clone", "__exr_to_owned_clone"]);
    }
    // `s + "x"` / `s += "x"`: String's add / add_assign (operators do not appear as identifiers)
    if need.contains("String") || need.contains("to_string") || need.contains("format") {
        need.extend(["add", "add_assign"]);
    }
    // The &str / String / char helpers (`s.replace(..)` → __exr_str_replace)
    // (`matches` is the `matches!` macro's name too: `str::matches` only for a method call of it, `s.matches("ab")`,
    // `s.matches('a')`)
    let str_matches = sc.has("matches") && crate::lexer::match_indices_mm(sc.src, "matches").any(|(i, n)| str_method_call_at(sc.src, i, n, false));
    // (for a method name that integers, Option or iterators share, only when the program seems to use strings:
    //  String appears, or a string literal is the receiver (`"ab".repeat(3)`))
    // (or a `&str` / `&'static str` written: `NAME.to_ascii_lowercase()` with `static NAME: &'static str`)
    // (a written `&str` counts for the ASCII ones only: `replace` / `repeat` are `mem::replace`'s, `Option::replace`'s
    // too; and not in a no_std program, which has no String for them to give and uses them of bytes)
    // (`s.get(1..3)` / `s.get(r)` with a range type the program names: a get of a range)
    let mut str_evidence = |n: &str| -> bool {
        // (`s.get(1..3)` / `s.get(r)` with a range type the program names: a get of a range, looked for only once
        // the program has strings)
        if n == "get" {
            // (a string literal anywhere counts, `let s = "abc"; s.get(r)`; and a range anywhere, `let r = 0..2;`)
            return (need.contains("String") || sc.has("\"") || sc.has("&str") || sc.has(" str"))
                && (["Range", "RangeFrom", "RangeTo", "RangeInclusive", "RangeToInclusive", "RangeFull"].iter().any(|r| need.contains(*r)) || sc.has(".."));
        }
        need.contains("String")
            || sc.has(&format!("\".{n}("))
            // A string returned by replace may never be named. Option and
            // Cell only take one argument, and mem::replace is a free function.
            || n == "replace" && !no_std && crate::lexer::match_indices_mm(sc.src, n).any(|(i, name)| {
                str_method_call_at(sc.src, i, name, false)
                    && skip_trivia(&sc.src[i + name.len()..]).strip_prefix('(').and_then(past_first_arg)
                        .is_some_and(|rest| !skip_trivia(rest).starts_with(')'))
            })
            || matches!(n, "to_ascii_uppercase" | "to_ascii_lowercase" | "eq_ignore_ascii_case") && (sc.has("&str") || sc.has("&'static str")) && !no_std
    };
    let found: Vec<&'static str> = need
        .iter()
        .filter(|n| **n != "matches" || str_matches)
        .filter(|n| {
            !matches!(**n, "to_ascii_uppercase" | "to_ascii_lowercase" | "eq_ignore_ascii_case" | "replace" | "repeat" | "get")
                || str_evidence(n)
        })
        .filter_map(|n| helpers_of_method(str_method_name(n)))
        .flatten()
        .copied()
        .collect();
    // (`s.splitn(2, |c| ..)`: the closure form only with a closure or a fn written in a splitn's arguments)
    // (and so `s.rsplitn(2, |c| ..)`, whose calls the `splitn(` looked for are too)
    let found: Vec<&'static str> = if (found.contains(&"__exr_str_splitn_fn") || found.contains(&"__exr_str_rsplitn_fn"))
        && !sc.any_pre("splitn_fn", &["splitn("], &|s| {
            s.match_indices("splitn(").any(|(i, _)| {
                let rest = &s[i + 7..];
                // (to the call's own `)`, past the nested ones, `splitn(count(), |c| ..)`, and past a string's or a char's
                // literal, `splitn(")".len(), ..)` / `splitn(2, ')')`, escapes too)
                let rb = rest.as_bytes();
                // (and the first comma outside them: the separator before the pattern, not one in the count's own
                // literal or call, `splitn(r#","#.len() + 1, sep)`)
                let (mut d, mut q, mut end, mut comma) = (0i32, 0usize, rest.len(), None);
                while q < rb.len() {
                    // (a raw string, `r"..."` / `r#".."#`: to the quote with as many `#` after it, with no escapes)
                    if rb[q] == b'r' && !(q > 0 && (rb[q - 1].is_ascii_alphanumeric() && rb[q - 1] != b'b' || rb[q - 1] == b'_')) {
                        let h = rb[q + 1..].iter().take_while(|&&c| c == b'#').count();
                        if rb.get(q + 1 + h) == Some(&b'"') {
                            q += h + 2;
                            while q < rb.len() && !(rb[q] == b'"' && rb.len() > q + h && rb[q + 1..=q + h].iter().all(|&c| c == b'#')) {
                                q += 1;
                            }
                            q += h + 1;
                            continue;
                        }
                    }
                    match rb[q] {
                        b'"' => {
                            q += 1;
                            while q < rb.len() && rb[q] != b'"' {
                                q += if rb[q] == b'\\' { 2 } else { 1 };
                            }
                        }
                        // (a char literal: `'x'` or `'\x..'`; a lifetime's `'` has no closing quote right after)
                        b'\'' if rb.get(q + 1) == Some(&b'\\') => {
                            q += 2;
                            while q < rb.len() && rb[q] != b'\'' {
                                q += 1;
                            }
                        }
                        b'\'' if rb.get(q + 2) == Some(&b'\'') => q += 2,
                        b'(' | b'[' | b'{' => d += 1,
                        b')' | b']' | b'}' => {
                            d -= 1;
                            if d < 0 {
                                end = q;
                                break;
                            }
                        }
                        b',' if d == 0 && comma.is_none() => comma = Some(q),
                        _ => {}
                    }
                    q += 1;
                }
                let arg = &rest[..end];
                // (or a predicate by name: a second argument that is not a string or char literal)
                let pat = comma.filter(|&c| c < end).map_or("", |c| rest[c + 1..end].trim_start());
                arg.contains('|') || arg.contains("char::") || arg.contains("::is_") || pat.starts_with(|c: char| c.is_alphabetic() || c == '_')
            })
        }) {
        found.into_iter().filter(|f| !matches!(*f, "__exr_str_splitn_fn" | "__exr_str_rsplitn_fn")).collect()
    } else {
        found
    };
    // (helpers that loop over chars and helpers that return an iterator also need the iterator parts)
    let iter_helper = found.iter().any(|f| {
        matches!(
            *f,
            "__exr_str_char_indices" | "__exr_str_encode_utf16" | "__exr_str_bytes" | "__exr_str_escape_debug" | "__exr_str_escape_default"
                | "__exr_char_to_uppercase" | "__exr_char_to_lowercase" | "__exr_char_escape_unicode" | "__exr_char_escape_default" | "__exr_char_escape_debug"
        )
    });
    // (codegen turns a char passed for a helper's &str argument into UTF-8)
    if found.iter().any(|f| f.starts_with("__exr_str_")) {
        need.insert("__exr_char_utf8");
    }
    // (a helper giving a String: the String it is, and its `&*s` / `as_str` (`&*NAME.to_ascii_lowercase()`))
    if found.iter().any(|f| matches!(*f, "__exr_str_to_ascii_lowercase" | "__exr_str_to_ascii_uppercase" | "__exr_str_to_lowercase" | "__exr_str_to_uppercase")) {
        need.extend(["String", "as_str"]);
    }
    // (a str method of a String that String has not (`s.trim()`, `s.split(',')`): acg calls it on `s.as_str()`, which
    // nothing else may need in a program that formats nothing. In the loop below, as String can enter `need` late:
    // `std::env::args().nth(0).unwrap().trim()` names no String)
    let str_methods = found.iter().any(|f| f.starts_with("__exr_str_"))
        || ["split", "split_whitespace", "lines", "trim", "starts_with", "ends_with", "contains", "find", "chars"].iter().any(|n| need.contains(*n));
    need.extend(found);
    if iter_helper {
        need.extend(["chars", "Iterator", "next"]);
    }
    // `s.split("ab")` (a separator that is not a char)
    // (the `split`s found by the index, as the `Box`es above)
    if need.contains("split") && sc.has("split") && sc.any_text_match("split", |i| split_by_str_at(src, i)) {
        need.extend(["__exr_str_split_str", "Iterator"]);
    }
    if need.contains("split") && (need.contains("next_back") || need.contains("rev") || need.contains("DoubleEndedIterator")) {
        need.extend(["CharIndices", "DoubleEndedIterator", "next_back"]);
    }
    if need.contains("Split") || need.contains("split") && sc.any_pre("split_char_set", &["split"], &|src| may_use_char_set(src, "split")) {
        need.extend(["__exr_str_split_chars", "Iterator", "next"]);
    }
    // (`s.split_ascii_whitespace().collect()`: Split's next)
    if need.contains("split_ascii_whitespace") {
        need.extend(["Iterator", "next"]);
    }
    if need.contains("split_terminator") {
        need.extend(["SplitTerminator", "__exr_str_split_terminator_fn", "Iterator", "next"]);
        // (a str separator: `s.split_terminator(", ")`)
        if crate::lexer::match_indices_mm(sc.src, "split_terminator").any(|(i, n)| str_method_call_at(sc.src, i, n, true)) {
            need.extend(["__exr_str_split_terminator_str", "__SplitTerminatorStr", "__exr_str_split_str", "SplitStr"]);
        }
    }
    // `s.rsplit("::")` (an iterator that splits from the end)
    if need.contains("rsplit") {
        need.extend(["__exr_str_rsplit", "__exr_str_rsplit_fn", "__RSplitFn", "Iterator", "next"]);
    }
    if need.contains("rsplit_once") {
        need.extend(["__exr_str_rsplit_once_fn", "__exr_str_rfind_fn"]);
    }
    // `s.rsplitn(2, ':')` (at most n of rsplit's pieces)
    if need.contains("rsplitn") {
        need.extend(["__exr_str_rsplitn", "__RSplitNStr", "__exr_str_rsplit", "RSplitStr", "Iterator", "next"]);
    }
    // (a slice's other splits collect their pieces: a Vec's IntoIter)
    if ["chunk_by", "chunk_by_mut", "rsplit_mut", "splitn_mut", "rsplitn_mut", "split_inclusive_mut"].iter().any(|n| need.contains(n)) {
        need.extend(["IntoIter", "into_iter", "Iterator", "next"]);
    }
    if str_matches {
        need.extend(["Matches", "__exr_str_match_indices", "MatchIndices", "__exr_str_matches_fn", "__MatchesFn", "__MatchIndicesFn", "__exr_str_match_indices_fn", "Iterator", "next"]);
    }
    if need.contains("match_indices") {
        need.extend(["__exr_str_match_indices", "__exr_str_match_indices_fn", "__MatchIndicesFn", "Iterator", "next"]);
    }
    if need.contains("__MatchIndicesFn") && (need.contains("next_back") || need.contains("rev") || need.contains("DoubleEndedIterator")) {
        need.extend(["CharIndices", "DoubleEndedIterator", "next_back"]);
    }
    if need.contains("split_inclusive") {
        need.extend(["__exr_str_split_inclusive", "__exr_str_split_inclusive_char", "__exr_str_split_inclusive_fn", "__SplitInclusiveStr", "__SplitInclusiveFn", "Iterator", "next"]);
    }
    if need.contains("from") && need.contains("char") {
        need.insert("__exr_char_from_u8");
    }
    // (`Cell::from_mut(s).as_slice_of_cells()`: the slice's helper)
    if sc.has("as_slice_of_cells") {
        need.extend(["__exr_cell_slice_of", "Cell"]);
    }
    if need.contains("from_u32") {
        need.insert("__exr_char_from_u32_checked");
    }
    // (`.into()` a `Box<[T]>` / `Box<str>`: a Vec's / String's own into_boxed_*)
    // (whatever the spaces in the type, `Box < [u8] >`)
    if need.contains("into") && sc.has("Box") && box_of_slice_or_str(sc.src) {
        // (and of a borrowed slice, `s.to_vec().into_boxed_slice()`)
        need.extend(["into_boxed_slice", "into_boxed_str", "to_vec", "__exr_slice_to_vec", "Vec"]);
    }
    if need.contains("collect") && sc.has("Box")
        && (box_of_slice_or_str(sc.src)
            || sc.has("Box::into_raw")
            || user_items.iter().any(|item| {
                if item.kind != ItemKind::Normal {
                    return false;
                }
                let mut words = item.idents.iter().map(|&(start, end)| &user_src[start as usize..end as usize]);
                let first = words.find(|&word| matches!(word, "type" | "use" | "fn" | "struct" | "enum" | "const" | "static"));
                first == Some("type") || first == Some("use") && words.skip_while(|&word| word != "Box").nth(1) == Some("as")
            }))
    {
        need.insert("__boxed_from_iter");
    }
    // (`char::try_from(b)`, `b.try_into()`: by a u8's or a u32's code point)
    if sc.has("char::try_from") || sc.has("char :: try_from")
        || need.contains("char") && (need.contains("try_into") || sc.has("Self::try_from") || sc.has("Self :: try_from"))
    {
        need.extend(["__exr_char_try_from", "__exr_char_from_u32_checked", "__CharCode", "CharTryFromError", "Infallible", "Result"]);
    }
    if need.contains("from_u32_unchecked") {
        need.insert("__exr_char_from_u32_unchecked");
    }
    // (the program's own `Vec::from_raw_parts`: the prelude's code names the slice's)
    if sc.has("from_raw_parts") && sc.has("Vec") {
        need.insert("__exr_vec_from_raw_parts");
    }
    if sc.has("from_utf8_unchecked") && sc.has("String") {
        need.insert("__exr_string_from_utf8_unchecked");
    }
    // (a bound of the program's on a conversion trait, `X: TryFrom<u64>` / `T: FromStr`: the trait's fn, which the
    // prelude's impls are taken by (`impl TryFrom<u64> for NonZero<u64>`), as a generic body calls it without its name
    // (`s.parse()`, `x.try_into()`) or a caller only needs the bound to hold)
    // (and on an iterator trait, `I: ExactSizeIterator`: the methods by which the prelude's iterators are ones, `next`,
    // `len` and `next_back`, for the program's generic body to call or a caller only to need the bound to hold)
    // (and on Future / IntoFuture, `F: Future`: `poll` and `into_future`, by which the prelude's futures are ones)
    for (tr, methods) in [
        ("TryFrom", &["try_from"][..]), ("FromStr", &["from_str"]), ("From", &["from"]), ("FusedIterator", &["next"]),
        ("ExactSizeIterator", &["next", "len"]), ("DoubleEndedIterator", &["next", "next_back"]),
        ("Future", &["poll"]), ("IntoFuture", &["poll", "into_future"]),
    ] {
        if methods.iter().any(|m| !need.contains(m)) && sc.has(tr)
            && sc.items_any_by_part(&format!("prelude: a bound names {tr}"), user_items, &|items| names_operator_bound(user_src, items, tr))
        {
            need.insert(tr);
            need.extend(methods.iter().copied());
        }
    }
    if need.contains("parse") {
        need.extend(["from_str", "FromStr"]);
    }
    // (std's `String: FromStr` for a bound that names the trait, `fn f<X: FromStr>()` given a String, without a parse)
    // A struct field can supply the type of a parse() in a different
    // item. Only include these inferred calls from the current crate.
    if !need.contains(&STRING_PARSE) && need.contains("FromStr")
        && (sc.has("FromStr") && (sc.has("String") || sc.has("OsString"))
            || need.contains("parse") && sc.has_crate("String") && sc.has_crate(".parse("))
    {
        need.insert(STRING_PARSE);
    }
    if (need.contains("FromStr") || need.contains("from_str")) && need.iter().any(|name| name.starts_with("NonZero")) {
        need.extend(["__nonzero_from_str", "__exr_default"]);
    }
    if need.contains("flat_map") || need.contains("flatten") {
        need.extend(["__flat_prep", "__flat_next", "__Flat", "reverse", "pop", "take"]);
        // (references to collections, Options and Results are gone through by their iter / iter_mut, as std's
        // `IntoIterator for &C`: `m.values().flatten()` of `Option` values names neither)
        need.insert("iter");
        if sc.has("values_mut") {
            need.insert("iter_mut");
        }
    }
    // A flattened array is traversed by its owning iterator.
    if (need.contains("flat_map") || need.contains("flatten")) && !need.contains("__ArrayIntoIter") {
        need.extend(["__ArrayIntoIter", "__exr_array_into_iter", "__exr_string_from_utf8_unchecked"]);
    }
    // (flatten over a sequence of references becomes `flat_map(|x| x.iter())`)
    if need.contains("flatten") {
        need.extend(["__exr_flatten_ref", "FlattenRef", "__exr_slice_iter", "Iter"]);
        // (and over the program's IntoIterator values, `it.map(S::into_iter).flatten()`)
        if sc.has("IntoIterator for") {
            need.extend(["map", "Map"]);
        }
    }
    // `T::default()` / `Default::default()` / `..Default::default()` / unwrap_or_default / mem::take
    if need.contains("SipHasher") {
        need.extend(["Default", "Hasher"]);
    }
    if ["default", "Default", "unwrap_or_default", "take"].iter().any(|n| need.contains(n)) {
        need.insert("__exr_default");
    }
    // (`ptr::null` / `ptr::null_mut` named and not called, `map_or_else(ptr::null, ..)`: the prelude's fns of them)
    // (looked up first: most sources have no `ptr::`, and the scan reads all of the source)
    if ptr_path && sc.has("ptr::null") && sc.any_pre("ptr_null_value", &["ptr::null"], &|src| {
        src.match_indices("ptr::null").any(|(i, m)| {
            let rest = &src[i + m.len()..];
            let rest = rest.strip_prefix("_mut").unwrap_or(rest);
            let rest = match rest.strip_prefix("::<") {
                Some(r) => r.find('>').map_or("", |j| &r[j + 1..]),
                None => rest,
            };
            !rest.starts_with(|c: char| c == '(' || c == '_' || c.is_alphanumeric())
        })
    }) {
        need.extend(["__exr_ptr_null", "__exr_ptr_null_mut"]);
    }
    // (`a.clone_from(&b)` of a type with no `clone_from` of its own: Clone's default, `*a = b.clone()`, a prelude
    // function, so the program calls `clone` though it may not name it)
    if need.contains("clone_from") {
        need.extend(["__exr_clone_from", "clone"]);
    }
    // Codegen turns `x.clone()` into __exr_clone::<T> (also inside the prelude's Vec::clone / cloned / to_vec, and a
    // slice's to_owned, which is its to_vec)
    // (not needed for types without drop, or for types with their own clone (String / Vec))
    if ["clone", "cloned", "to_vec", "to_owned", "resize", "extend_from_slice"].iter().any(|n| need.contains(n)) {
        need.insert("__exr_clone");
    }
    if need.contains("join") || need.contains("concat") {
        need.extend(["__exr_join_str", "__exr_join_string"]);
        if need.contains("join") && need.contains("Cow") {
            need.extend(["__exr_join_cow", "__exr_clone", "__exr_join_cowstr"]);
        }
        // (a `Cow<str>` the prelude made without the word `Cow` written, `[c"a".to_string_lossy()].join(",")`)
        if need.contains("join") && need.contains("__CowStr") {
            need.insert("__exr_join_cowstr");
        }
        if need.contains("concat") {
            need.extend(["__exr_concat_vec", "__exr_concat_slices", "__exr_clone", "extend_from_slice"]);
            // (a concat of `Cow<str>`s, the join with no separator)
            if need.contains("Cow") || need.contains("__CowStr") {
                need.insert("__exr_join_cowstr");
            }
        }
        // (a join of Vecs or slices: `[vec![1], vec![2, 3]].join(&0)`)
        // (or of slices in a program that names no Vec: `let a: &[&[u8]] = ..; a.join(&0u8)`)
        if need.contains("join") && (need.contains("Vec") || need.contains("vec") || sc.has("&[") || sc.has("[..]") || sc.has("as_slice")) {
            need.extend(["__exr_join_vec", "__exr_join_slices", "__exr_clone", "extend_from_slice"]);
        }
    }
    // (a map or set keyed by a Vec, looked up by a slice: `Vec<T>: Borrow<[T]>`, the slice copied into a Vec, #304)
    if need.contains("Vec") && ["HashMap", "HashSet", "BTreeMap", "BTreeSet"].iter().any(|m| need.contains(*m)) {
        // (which clones each element: `__exr_clone` for a key that needs dropping)
        need.extend(["__exr_slice_to_vec", "to_vec", "__exr_clone"]);
    }
    if need.contains("drain") {
        need.extend(["__drain", "__drain_range", "__drain_incl", "__drain_to_end", "IntoIter", "Iterator"]);
    }
    // (VecDeque::drain takes any range of usize, as a value: a Vec's or a String's is lowered by its bounds)
    if need.contains("drain") && need.contains("VecDeque") {
        need.extend(["RangeBounds", "Range", "RangeInclusive", "RangeFrom", "RangeTo", "RangeToInclusive", "RangeFull", "Bound", "start_bound", "end_bound", "DqIntoIter"]);
    }
    if need.contains("extract_if") {
        need.extend(["__VecExtractIf", "__std_slice_range", "__std_slice_index_fail", "Iterator", "next", "Drop"]);
    }
    // These methods accept any range of usize.
    if need.contains("replace_range") || need.contains("splice") || need.contains("extract_if") {
        need.extend(["RangeBounds", "Range", "RangeInclusive", "RangeFrom", "RangeTo", "RangeToInclusive", "RangeFull", "Bound", "start_bound", "end_bound"]);
    }
    cache.vec_drain = sc.has("vec::Drain") || sc.has("vec::Splice");
    if cache.vec_drain {
        need.extend(["IntoIter", "Iterator"]);
        if sc.has("vec::Drain") { need.insert("__VecDrain"); }
        if sc.has("vec::Splice") { need.insert("__VecSplice"); }
    }
    if cache.vec_drain || need.contains("__VecDrain") || need.contains("drain") && need.contains("Vec") {
        if need.contains("next_back") || need.contains("rev") {
            need.insert("DoubleEndedIterator");
        }
    }
    // contains on arrays / slices (a prelude function that compares by PartialEq unless the elements are integers)
    if need.contains("contains") {
        need.insert("__exr_slice_contains");
    }
    for (m, f) in [
        ("windows", "__exr_slice_windows"),
        ("is_sorted", "__exr_slice_is_sorted"),
        ("is_sorted_by", "__exr_slice_is_sorted_by"),
        ("is_sorted_by_key", "__exr_slice_is_sorted_by_key"),
        ("chunks", "__exr_slice_chunks"),
        ("chunks_exact", "__exr_slice_chunks_exact"),
        ("chunks_mut", "__exr_slice_chunks_mut"),
        ("chunks_exact_mut", "__exr_slice_chunks_exact_mut"),
        ("split_first_chunk", "__exr_slice_split_first_chunk"),
        ("first_chunk", "__exr_slice_first_chunk"),
        ("last_chunk", "__exr_slice_last_chunk"),
        ("first_chunk_mut", "__exr_slice_first_chunk_mut"),
        ("last_chunk_mut", "__exr_slice_last_chunk_mut"),
        ("split_last_chunk", "__exr_slice_split_last_chunk"),
        ("to_vec", "__exr_slice_to_vec"),
        ("repeat", "__exr_slice_repeat"),
        ("copy_from_slice", "__exr_slice_copy_from"),
        ("clone_from_slice", "__exr_slice_clone_from"),
        ("split_at", "__exr_slice_split_at"),
        ("split_at_mut", "__exr_slice_split_at_mut"),
        ("split", "__exr_slice_split"),
        ("rsplit", "__exr_slice_rsplit"),
        ("split_inclusive", "__exr_slice_split_inclusive"),
        ("split_mut", "__exr_slice_split_mut"),
        ("splitn", "__exr_slice_splitn"),
        ("rsplitn", "__exr_slice_rsplitn"),
        ("starts_with", "__exr_slice_starts_with"),
        ("ends_with", "__exr_slice_ends_with"),
        ("strip_prefix", "__exr_slice_strip_prefix"),
        ("strip_suffix", "__exr_slice_strip_suffix"),
        // (`bytes.utf8_chunks()`, and `b.escape_ascii()` of a u8, an iterator of bytes: names build.rs adds to the
        // lookup, as no prelude item has them; raw too, `b.r#escape_ascii()`)
        ("utf8_chunks", "__exr_slice_utf8_chunks"),
        ("escape_ascii", "__exr_u8_escape_ascii"),
        ("r#utf8_chunks", "__exr_slice_utf8_chunks"),
        ("r#escape_ascii", "__exr_u8_escape_ascii"),
    ] {
        if need.contains(m) {
            need.extend([f, "Iterator", "next"]);
        }
    }
    // (a slice's iterator named by its type alone, `x: std::slice::ChunksMut<'_, u8>` with no `chunks_mut` call: its
    // Iterator impl too (iterators/explicit-deref-non-deref-type-15756))
    for name in ["Chunks", "ChunksMut", "ChunksExact", "Windows"] {
        if need.contains(name) {
            need.extend(["Iterator", "next"]);
        }
    }
    for (name, iterator, constructor) in [
        ("rchunks", "RChunks", "__exr_slice_rchunks"),
        ("rchunks_exact", "RChunksExact", "__exr_slice_rchunks_exact"),
        ("rchunks_mut", "RChunksMut", "__exr_slice_rchunks_mut"),
        ("rchunks_exact_mut", "RChunksExactMut", "__exr_slice_rchunks_exact_mut"),
    ] {
        if need.contains(name) || need.contains(iterator) {
            need.extend([iterator, constructor, "Iterator", "next", "DoubleEndedIterator", "next_back",
                         "ExactSizeIterator", "len", "split_at", "__exr_slice_split_at", "split_at_mut",
                         "__exr_slice_split_at_mut", "replace", "div_ceil"]);
        }
    }
    if need.contains("Split") && sc.has("slice::Split") {
        need.extend(["__SliceSplit", "Iterator", "next"]);
    }
    let exact_mut_chunks = need.contains("chunks_exact_mut") || need.contains("ChunksExactMut");
    if exact_mut_chunks {
        need.extend(["ChunksExactMut", "Iterator", "next", "DoubleEndedIterator", "next_back",
                     "ExactSizeIterator", "len", "split_at_mut", "__exr_slice_split_at_mut", "replace"]);
    }
    if (need.contains("split") || need.contains("__SliceSplit"))
        && (need.contains("next_back") || need.contains("rev") || need.contains("DoubleEndedIterator"))
    {
        need.extend(["DoubleEndedIterator", "next_back"]);
    }
    // (`s.split_first()` / `s.split_last()`, and a slice's `to_owned()`, its to_vec: no iterator (#256))
    for (m, f) in [
        ("as_ptr_range", "__exr_slice_as_ptr_range"),
        ("as_mut_ptr_range", "__exr_slice_as_mut_ptr_range"),
        ("split_first", "__exr_slice_split_first"),
        ("split_first_mut", "__exr_slice_split_first_mut"),
        ("split_last", "__exr_slice_split_last"),
        ("split_last_mut", "__exr_slice_split_last_mut"),
        ("align_to", "__exr_slice_align_to"),
        ("align_to_mut", "__exr_slice_align_to_mut"),
        ("as_chunks", "__exr_slice_as_chunks"),
        ("as_chunks_mut", "__exr_slice_as_chunks_mut"),
        ("as_rchunks", "__exr_slice_as_rchunks"),
        ("as_rchunks_mut", "__exr_slice_as_rchunks_mut"),
        ("split_at_checked", "__exr_slice_split_at_checked"),
        ("split_at_mut_checked", "__exr_slice_split_at_mut_checked"),
        ("split_at_unchecked", "__exr_slice_split_at_unchecked"),
        ("split_at_mut_unchecked", "__exr_slice_split_at_mut_unchecked"),
        ("to_owned", "__exr_slice_to_vec"),
        ("eq_ignore_ascii_case", "__exr_slice_eq_ignore_ascii_case"),
        ("is_ascii", "__exr_slice_is_ascii"),
        ("trim_ascii", "__exr_slice_trim_ascii"),
        ("trim_ascii_start", "__exr_slice_trim_ascii_start"),
        ("trim_ascii_end", "__exr_slice_trim_ascii_end"),
        ("trim_ascii", "__exr_str_trim_ascii"),
        ("trim_ascii_start", "__exr_str_trim_ascii_start"),
        ("trim_ascii_end", "__exr_str_trim_ascii_end"),
        ("floor_char_boundary", "__exr_str_floor_char_boundary"),
        ("ceil_char_boundary", "__exr_str_ceil_char_boundary"),
    ] {
        if need.contains(m) {
            need.insert(f);
        }
    }
    // checked_* return Option
    if sc.has("checked_") || sc.has("overflowing_") {
        need.insert("Option");
    }
    seq_accessor_option(&mut need);
    // In `vec![x; n]` with an x that seems not to be Copy (not a literal), fill with resize
    if need.contains("vec") && sc.any_pre("vec_repeat_nonliteral", &["vec!["], &vec_repeat_nonliteral) {
        need.extend(["resize", "new", "__exr_clone"]);
    }
    // (`&*s` / `&**s` / `&s[..]` with s a String / &String: acg rewrites it to `s.as_str()`)
    if (need.contains("String") || need.contains("__vrsos") || need.contains("__vros"))
        && (sc.has("&*") || sc.has("[..]"))
    {
        need.insert("as_str");
        // (and `&mut *s` / `&mut s[..]`: `s.as_mut_str()`)
        if sc.has("&mut") {
            need.insert("as_mut_str");
        }
    }
    if need.contains("String") && (need.contains("escape_debug") || need.contains("escape_default") || need.iter().any(|name| str_method_name(name) != *name)) {
        need.insert("as_str");
    }
    // Explicit dereference of an owned String can yield a str place without an `&*` expression.
    if need.contains("String") && sc.has("*") {
        need.extend(["as_str", "as_mut_str"]);
    }
    // (a str trait's method called on a String, `s.custom_len()` with `impl Ext for str`, or an OsString's
    // to_string_lossy: acg calls it on `s.as_str()` (#256). And an impl for a reference to str, `impl Foo for &str`
    // under a blanket `impl<T: Foo> Bar for T`: `s.bar()` is `(&*s).bar()`)
    if need.contains("String") && (need.contains("to_string_lossy") || sc.has("for str") || sc.has(" str {")) {
        need.insert("as_str");
    }
    // (`let t: &str = s.borrow();` of a String: acg writes std's `String: Borrow<str>` as `s.as_str()`)
    if need.contains("String") && sc.has("Borrow") && sc.has(".borrow()") {
        need.insert("as_str");
    }
    // A collect into String uses push_str when the elements are &str / String
    if need.contains("collect") && need.contains("String") {
        need.extend(["push_str", "as_str"]);
    }
    // Scoped joins use an Arc and mutex guards even when only scope and spawn
    // appear in user code.
    if need.contains("scope") || need.contains("spawn_scoped") || need.contains("Scope") || need.contains("ScopedJoinHandle") {
        need.extend(["Scope", "ScopedJoinHandle", "Arc", "Mutex", "lock", "clone", "take", "join", "pop", "push"]);
    }
    // Rc and Arc call the methods (and reach the fields: `arc.field`) of their deref target
    if need.contains("Rc") || need.contains("Arc") {
        need.insert("deref");
    }
    // `char::is_ascii_digit` as a function value
    if sc.has("char::is_ascii") || sc.has("char::to_ascii") {
        for (_, name, _) in items() {
            if let Some(n) = name.as_deref() {
                if let Some(m) = n.strip_prefix("__exr_charfn_") {
                    if sc.has(&format!("char::{m}")) {
                        need.insert(n);
                    }
                }
            }
        }
    }
    // `u32::from_le_bytes` as a function value: the prelude's `__exr_u32_from_le_bytes` (a call is built in); by
    // the owners the source writes before the name (`u32 :: from_le_bytes` too), all of the method's where one is
    // not a primitive's name (`Word::from_le_bytes` with `type Word = u32;`)
    if sc.has("from_le_bytes") || sc.has("from_be_bytes") || sc.has("from_ne_bytes") {
        let owners = from_bytes_owners(sc.src);
        if !owners.is_empty() {
            for (_, name, _) in items() {
                if let Some(n) = name.as_deref() {
                    if let Some((t, m)) = n.strip_prefix("__exr_").and_then(|r| r.split_once('_')).filter(|(_, m)| m.starts_with("from_") && m.ends_with("_bytes")) {
                        if owners.iter().any(|(o, om)| *om == m && (*o == t || !is_prim_num(o))) {
                            need.insert(n);
                        }
                    }
                }
            }
        }
    }
    // `==` on a type recursive through Box (or an Rc / Arc, which compare by their values) goes through a glue
    // function (expanding it in place never stops)
    if (need.contains("Box") || need.contains("Rc") || need.contains("Arc") || sc.has("&'")) && sc.has("PartialEq") {
        need.insert("__exr_eq");
    }
    if need.contains("range_mut") && need.contains("BTreeMap") {
        need.extend(["range", "RangeBounds", "Bound", "start_bound", "end_bound", "__BtRMut", "BtIterMut", "Iterator", "next"]);
    }
    if (need.contains("BTreeMap") || need.contains("BTreeSet")) && (sc.has(".range(") || sc.has(".range::<")) {
        need.extend(["range", "RangeBounds", "Bound", "start_bound", "end_bound"]);
        if need.contains("BTreeSet") {
            need.extend(["__bs_find_borrowed", "Borrow", "borrow", "__SetHeapIter"]);
        }
    }
    if need.contains("rotate_left") || need.contains("rotate_right") {
        need.extend(["rotate_left", "__rev_range", "swap", "__rotate_front_to_back", "__rotate_back_to_front"]);
    }
    if sc.has(".or_default()") {
        need.extend(["or_default", "__exr_default"]);
    }
    // (the entries of Formatter's builders take an iterator)
    if sc.has(".entries(") {
        need.extend(["Iterator", "iter", "next", "into_iter"]);
    }
    // `HashMap::from([..])` becomes vec![..] (`Vec::with_capacity` + push, as the `vec!` rule above: `BinaryHeap::from`
    // names neither)
    // (and `HashMap::from(pairs)`, whose `pairs` may be an array)
    if sc.has("::from([")
        || ["HashMap", "HashSet", "BTreeMap", "BTreeSet", "VecDeque", "BinaryHeap", "LinkedList"].iter().any(|n| need.contains(n))
            && sc.any_text_match("::from(", |i| collection_from_name_at(sc.src, i))
    {
        need.extend(["from", "vec", "reverse", "pop", "insert", "Vec", "with_capacity", "push", "__exr_memset"]);
    }
    if need.contains("extend") && need.contains("String") {
        need.extend(["push_str", "as_str", "push"]);
    }
    if sc.has("].into_iter()") {
        need.extend(["vec", "into_iter", "IntoIter", "Iterator", "next"]);
    }
    if need.contains("cycle") {
        need.extend(["Cycle", "__exr_clone"]);
    }
    if need.contains("set_hook") || need.contains("take_hook") {
        need.extend(FMT_NAMES.iter().copied());
        need.extend(["PanicHookInfo", "RwLock", "read", "write", "Deref", "deref", "deref_mut", "take", "Any", "String", "Display", "fmt", "as_str"]);
    }
    if need.contains("PanicInfo") && sc.has("track_caller") && need.contains("location") {
        need.extend(["__exr_swap_panic_caller", "__exr_swap_wasm_panic_caller"]);
    }
    // The panic of the arithmetic checks (a no_std program with a panic_handler does not use it). Not of every text
    // with `no_std` in it: a `#![no_std]` crate that uses std (proc-macro2: `extern crate std;`, gone from the text by
    // now, and its `std::` paths) is a std program's part, and its traps without the runtime ended the program by a
    // SIGILL, silent
    if uses_std {
        need.extend(["__exr_err_str", "__exr_fflush", "__exr_write", "__exr_exit"]);
        need.extend(["__exr_rt_init", "__exr_on_trap", "__exr_sigaction", "__EXR_TRAP_TABLE", "__EXR_KIND_MSG", "__EXR_KIND_OFF", "__EXR_SA", "__exr_err_num", "__exr_panic_index", "__exr_tab_uv", "__EXR_CALLER", "__EXR_CALLER_TAB", "__exr_tab_file", "__exr_panic_head_at", "__exr_trap_search"]);

    }
    // (`it.sum()` into a Duration, an Option or a Result: acg's helpers for std's Sum / Product impls of them. Only for
    // a method call of the name: a `sum` is often a variable's)
    if (need.contains("sum") || need.contains("product")) && (sc.has_text(".sum") || sc.has_text(".product")) {
        if need.contains("Duration") && need.contains("sum") {
            need.extend(["__exr_sum_duration", "__exr_sum_duration_ref"]);
        }
        // (into a Wrapping or a Saturating, std's Sum and Product impls of them)
        for (w, sum, product) in [
            ("Wrapping", ["__exr_sum_wrapping", "__exr_sum_wrapping_ref"], ["__exr_product_wrapping", "__exr_product_wrapping_ref"]),
            ("Saturating", ["__exr_sum_saturating", "__exr_sum_saturating_ref"], ["__exr_product_saturating", "__exr_product_saturating_ref"]),
        ] {
            if need.contains(w) {
                if need.contains("sum") {
                    need.extend(sum);
                }
                if need.contains("product") {
                    need.extend(product);
                }
            }
        }
        // (into an Option or a Result: by the call's turbofish, statement or block, see sum_into_option_at)
        let src = sc.src;
        let wanted = need.contains("sum") && sc.any_text_match("sum", |at| sum_into_option_at(src, at, 3))
            || need.contains("product") && sc.any_text_match("product", |at| sum_into_option_at(src, at, 7));
        if wanted && sc.has("Option") {
            need.extend(["__exr_sum_option", "__exr_product_option"]);
        }
        if wanted && sc.has("Result") {
            need.extend(["__exr_sum_result", "__exr_product_result"]);
        }
    }
    // (Duration's as_millis / as_micros / as_nanos return u128)
    if need.contains("Duration") && (need.contains("as_millis") || need.contains("as_micros") || need.contains("as_nanos")) {
        need.insert("u128");
    }
    // (the suffix of `42u128` does not appear as an identifier)
    for t in ["u128", "i128"] {
        if sc.has(t) {
            need.insert(t);
        }
    }
    if sc.has("fs::") {
        need.extend(["__exr_fs_read", "__exr_fs_read_to_string", "__exr_fs_write", "IoError", "Result", "String", "__AsBytes", "Debug", "Display"]);
    }
    if (need.contains("fs") || need.contains("r#fs")) && (need.contains("copy") || need.contains("r#copy"))
        && sc.any("fs_copy", &has_fs_copy)
    {
        need.insert("__exr_fs_copy");
    }
    if sc.has("copy") && sc.has("io") && sc.any("io_copy", &|src| crate::lexer::may_have_module_function(src, "io", "copy") && has_module_function(src, b"io", b"copy")) {
        need.extend(["__exr_io_copy", "Read", "Write", "read", "write_all", "IoError", "Result"]);
    }
    // (`io::repeat(byte)`: its reader, IoRepeat, not Iterator's `repeat`. Asked of the items' names first: a search of
    // the text for a word it does not have looks at every place of the word's rarest letter)
    // (and `io::Repeat` written as a type, ast_types' IoRepeat: looked for only where an item names `Repeat`, as
    // written: the selection takes `Repeat` out of `need` without an `iter::`)
    if (need.contains("repeat") && sc.has("io") && sc.any("io_repeat", &|src| crate::lexer::may_have_module_function(src, "io", "repeat") && has_module_function(src, b"io", b"repeat")))
        || written.contains("Repeat") && sc.has("io::Repeat")
    {
        need.extend(["__exr_io_repeat", "IoRepeat", "Read", "read", "IoError", "Result"]);
    }
    let env_path = sc.has("env::");
    if env_path {
        need.extend(["__exr_env_args", "Args", "__exr_env_var", "VarError", "Iterator", "next", "String", "__AsBytes", "Result", "Option"]);
    }
    if need.contains("__vrsos") || env_path && sc.has("vars_os") {
        need.insert("__vrsos");
    }
    // A declarative macro can write the path as `std :: env :: set_var`.
    let env_mutation = (env_path || sc.has("env"))
        && (sc.has("set_var") || sc.has("remove_var"))
        && (env_path || sc.any("env_mutation", &has_env_mutation));
    if env_mutation {
        need.extend(["__exr_env_set_var", "__exr_env_remove_var", "__exr_c_path", "__exr_has_nul", "format"]);
        need.extend(FMT_NAMES.iter().copied());
    }
    if process_name && sc.has("process::exit") {
        need.insert("process_exit");
    }
    if need.contains("abort") && process_name {
        need.insert("process_abort");
    }
    if sc.has("dbg!") {
        need.extend(FMT_NAMES.iter().copied());
        need.extend(["eprintln", "Debug", "__exr_eprint"]);
    }
    // (`ptr::write(p, v)` / `ptr::read(p)`: `write` / `read` alone are not looked up as functions; one scan for
    // `ptr::` first: most programs have none)
    if ptr_path {
        for (pat, n) in [("ptr::write(", "write"), ("ptr::read(", "read"), ("ptr::drop_in_place(", "drop_in_place"), ("read_unaligned(", "read_unaligned"), ("write_unaligned(", "write_unaligned")] {
            if sc.has(pat) {
                need.insert(n);
            }
        }
    }
    // (`iter::repeat(x).take(n)`: the iterator these return needs the trait, even with no `next` written; only
    // with `iter::` written: `is_empty` / `call_once` are not these)
    if sc.has("iter::") && (sc.has("Once") || sc.has("__I1")) {
        if sc.has("__I1") { need.insert("__I1"); }
        need.extend(["__IterOnce", "Iterator", "next"]);
    }
    // (`ascii::EscapeDefault` written as a type: the prelude's AsciiEscape (ast_types). The text looked for only
    // where an item names one: each pattern a source lacks is a search of all of it, and this runs for every program)
    if written.contains("__AsciiEscDef") || written.contains("EscapeDefault") && sc.has("ascii::EscapeDefault") {
        need.extend(["AsciiEscape", "Iterator", "next"]);
    }
    // (the len of a Take of iter::repeat, std's ExactSizeIterator: for a program that takes from one and asks a len)
    if written.contains("repeat") && written.contains("take") && written.contains("len") {
        need.insert("__take_repeat_len");
    }
    // (`iter::RepeatWith<F>` / `OnceWith<F>` / `FromFn<F>` written as types: the prelude's (ast_types), with no
    // constructor call written. Only where an item names one)
    if ["RepeatWith", "OnceWith", "FromFn"].iter().any(|w| written.contains(w)) && sc.has("iter::") {
        for (w, owner) in [("RepeatWith", "__IterRepeatWith"), ("OnceWith", "__IterOnceWith"), ("FromFn", "__IterFromFn")] {
            if written.contains(w) && sc.any(w, &|src| names_word(src, w)) {
                need.extend([owner, "Iterator", "next"]);
            }
        }
    }
    if sc.has("iter::") && (sc.has("repeat") || sc.has("once") || sc.has("empty") || sc.has("successors") || sc.has("from_fn")) {
        need.extend(["Iterator", "next"]);
        if sc.has("iter::from_fn") {
            need.insert("__exr_iter_from_fn");
        }
    }
    if need.contains("repeat_n") || need.contains("RepeatN") {
        need.extend(["Iterator", "next"]);
        if need.contains("len") {
            need.insert("ExactSizeIterator");
        }
        if need.contains("next_back") || need.contains("rev") {
            need.insert("DoubleEndedIterator");
        }
    }
    // (`future::ready(v)` / `future::Ready<T>`, and `pending`)
    if need.contains("future") || need.contains("r#future") {
        if ["ready", "Ready", "r#ready", "r#Ready"].iter().any(|name| need.contains(name)) {
            need.extend(["__FutReady", "__exr_future_ready", "Future"]);
            if sc.has("await") {
                need.insert("into_inner");
            }
        }
        // (`poll_fn` names no prelude item of its own (`__exr_future_poll_fn`): by the text)
        if sc.has("poll_fn") {
            need.extend(["__PollFn", "__exr_future_poll_fn", "Future"]);
        }
        if ["pending", "Pending", "r#pending", "r#Pending"].iter().any(|name| need.contains(name)) {
            need.extend(["__FutPending", "__exr_future_pending", "Future"]);
        }
    }
    // (an `async fn` / `async { .. }`'s value, and `Pin<Box<dyn Future<Output = T>>>`: `__AsyncFut<T>`, which the parser
    // names)
    if sc.has("async") || (sc.has("Future") && (sc.has("dyn") || sc.has("impl"))) {
        need.extend(["__AsyncFut", "__exr_async", "__exr_async_args", "__exr_async_from", "Future", "poll", "__exr_await", "__exr_await_mut", "__core_yield_now", "Waker", "Context", "Poll", "Pin", "__into_async", "as_mut", "get_unchecked_mut", "Deref", "deref", "deref_mut"]);
    }
    // (`Box::pin(x)`: `__exr_box_pin(x)`, a `Pin<Box<T>>`; also `Box::<T>::pin` and a spaced `Box :: pin`)
    if sc.has("Box::pin")
        || (sc.has("Box::<") && sc.has("pin"))
        || (sc.has("pin") && sc.any("box_pin_fn", &|s| {
            crate::lexer::may_have_module_function(s, "Box", "pin") && has_module_function(s, b"Box", b"pin")
        }))
    {
        need.extend(["__exr_box_pin", "Pin", "Deref", "deref", "deref_mut"]);
    }
    // (`IntoFuture::into_future(f)` / `<F as IntoFuture>::into_future(f)` of a prelude future, which no bound names:
    // the traits and the future's `poll`)
    if need.contains("into_future") && sc.has("IntoFuture") {
        need.extend(["IntoFuture", "Future", "poll"]);
    }
    // (`fut.await` of a future the program implements or gets: `__exr_await` polls it (Program::future_output))
    if need.contains("Future") && sc.has("await") {
        need.extend(["__exr_await", "__exr_await_mut", "__core_yield_now", "Waker", "Context", "Poll", "Pin"]);
        if need.contains("IntoFuture") || sc.has("IntoFuture") {
            need.extend(["IntoFuture", "__exr_await_into"]);
        }
    }
    // (`r.len()` of a `Range<usize>`: ExactSizeIterator's, which std's prelude has in scope; and of a char's escape,
    // serde_yaml's `let esc = ch.escape_debug(); esc.len()`)
    let mut range_len = false;
    if need.contains("len") && sc.has(".len()") {
        if sc.has("Range<") || ["escape_debug", "escape_default", "escape_unicode"].iter().any(|n| need.contains(n)) {
            need.insert("ExactSizeIterator");
        } else if sc.any_pre("range_adapter_len", &[".len()"], &|s: &str| range_len_call(s, true)) {
            // (of an adapter of a range written in parentheses, `(0..n).map(f).len()`: the adapter's too)
            need.insert("ExactSizeIterator");
        } else if sc.any_pre("range_field", &[".start", ".end"], &range_field)
            || sc.any_pre("range_len_call", &[".len()"], &|s: &str| range_len_call(s, false))
        {
            // (of a range the program never writes the type of, `let (bounds, ..) = (1..n, ..);` then `bounds.len()`
            // (uuid): its fields read, `bounds.start`, are the sign of one held in a variable; or one written in
            // parentheses, `(0..n).len()`, or that a `let` binds, `let r = 0..n; r.len()`. The ranges' impls alone)
            need.insert("__range_len");
            range_len = true;
        }
    }
    // Select the trait for implicit `len` calls on iterator adapters without also selecting range impls.
    // (and of another adapter's or a slice's chunks', `v.iter().map(f).len()`, `v.chunks(2).len()`; a str's bytes' only
    // where the text calls `.bytes()`: many a program names a `bytes` of its own, and the look is at every item)
    let adapter_len = need.contains("len") && (["zip", "Zip", "peekable", "Peekable"].iter().any(|n| need.contains(n))
        || ADAPTER_LEN.iter().any(|&n| need.contains(n) && (n != "bytes" || sc.has(".bytes()")))
            && sc.any_pre("adapter_len_call", &[".len()"], &|s: &str| adapter_len_call(s, false)));
    let adapter_len_only = (btree_into_len || adapter_len) && !need.contains("ExactSizeIterator");
    if adapter_len_only {
        need.insert("ExactSizeIterator");
    }
    // Socket address resolution also constructs a custom error.
    let socket_error_payload = need.contains("ToSocketAddrs");
    if sc.has("dyn") && (sc.has("Display") || sc.has("Debug") || sc.has("Error") || sc.has("ToString"))
        || (sc.has("field") || sc.has("entry")) && (sc.has("debug_struct") || sc.has("debug_tuple") || sc.has("debug_map") || sc.has("debug_list") || sc.has("debug_set")) && (sc.has("if") || sc.has("match"))
        || user_io_new && need.contains("IoError") || socket_error_payload
    {
        need.extend(["__exr_dyn_display", "__exr_dyn_debug"]);
    }
    // (`x.fmt(f)` / `fmt::Debug::fmt(s, f)` of a value with no fmt of its own (a number, a str, a derive): `{}` / `{:?}`
    // as a fmt::Result (#256)) (`.fmt` / `::fmt`, not `.fmt(`: `x.fmt (f)` too)
    if need.contains("fmt") && (sc.has(".fmt") || sc.has("::fmt")) {
        need.extend(["__exr_display_fmt", "__exr_debug_fmt"]);
    }
    // (ManuallyDrop is used through Deref: `m.0`, `*m`)
    // (`io::Bytes<R>` is the prelude's IoBytes (its `Bytes` is str's; std_adapter_args), whose name does not appear: a
    // `Bytes` beside `Read`, which names R's bound; and Read's `bytes()` makes one, which a field or a local named
    // `bytes` is no reason for: BYTES_CALL. No search of the source: this is on the way of every build)
    // A bound on BufReader selects its BufRead impl even without a direct call.
    if need.contains("Cursor") && (need.contains("Read") || need.contains("BufRead")) {
        need.extend(["Read", "read"]);
    }
    if (need.contains("BufReader") || need.contains("Cursor")) && need.contains("BufRead") {
        need.extend(["fill_buf", "consume"]);
    }
    // (std's FromIterator / Extend of a tuple of collections and of `()`, `let (a, b): (Vec<_>, Vec<_>) = it.collect()`:
    // only for a program that writes a tuple of two or more collections (tuple_of_collections_at) as a let's or a fn's
    // type or a turbofish's, `: (Vec<_>, Vec<_>)`, `-> (String, String)`, `::<(Vec<i32>, Vec<i32>)>`, or a tuple of new
    // ones to extend, `= (Vec::new(), Vec::new())`: not a pair of a String and another type (serde_json's `-> (String,
    // Value)`), nor every `Vec<(String, String)>`; or the unit's, a let of the crate's own text, `let _: () =
    // it.collect()` (unit_let_at: not serde's derived `const _ : () = { .. }`), `collect::<()>()` or a bound that
    // names it, `X: FromIterator<()>` (not anyhow's `.cast::<()>()`)
    if (need.contains("collect") || need.contains("extend") || need.contains("FromIterator") || need.contains("Extend"))
        && (sc.has_crate(": () =") && sc.any_at_by_part("prelude: a let of the unit type", ": () =", &unit_let_at)
            || sc.has("collect::<()>") || sc.has("FromIterator<()>") || sc.has("Extend<()>")
            || ["(Vec", "(String", "(HashMap", "(HashSet", "(BTreeMap", "(BTreeSet", "(VecDeque", "(LinkedList", "(BinaryHeap", "(Cow"]
                .iter()
                .any(|t| sc.any_at_by_part("prelude: a tuple of collections", t, &tuple_of_collections_at)))
    {
        need.extend(["__tuple_collect", "Extend"]);
    }
    // (std's `bool: TryFrom<integer>`, `bool::try_from(1u8)`: a program that converts to a bool by name, or bounds by
    // a TryFrom of an integer (`X: TryFrom<u8>`), or whose own text names bool and converts by try_into)
    if (need.contains("try_from") || need.contains("try_into") || need.contains("TryFrom"))
        && (sc.has("bool::try_from") || sc.has_crate("TryFrom<") || sc.has_crate("bool") && sc.has_crate("try_into"))
    {
        need.extend(["__bool_try_from", "TryFromIntError"]);
    }
    // (and Read's `take` of a reader itself, `file.take(5)`: a program that takes and names Read (the trait, which
    // the call needs in scope) or io's prelude in its own text, not every one whose Cursor or stdin brings Read, nor
    // one whose dependency names a Read of its own (serde_json's `de::Read`); or takes by `by_ref()`)
    if need.contains("Read") && need.contains("take")
        && (need.contains("by_ref")
            || sc.has("io::prelude") && sc.crate_may_have("io::prelude")
            || ["Read", "BufRead"].iter().any(|w| sc.has(w) && sc.any(w, &|src| names_word(src, w)) && sc.crate_may_have(w))
                // (the trait is io's, which the program's text names: a `Perm::Read` of its own is not it)
                && sc.has("io::") && sc.crate_may_have("io::"))
    {
        need.extend(["__IoTake", "__exr_read_take", "read"]);
    }
    // (a VecDeque's Read / BufRead / Write, gated_impl's `__dq_read` / `__dq_bufread` / `__dq_write`, each with its
    // trait: for a program whose own text names VecDeque, not every one with a reader and a dependency's VecDeque)
    if need.contains("VecDeque") && ["Read", "BufRead", "Write"].iter().any(|t| need.contains(*t)) && sc.has_crate("VecDeque") {
        for (t, gate) in [("Read", "__dq_read"), ("BufRead", "__dq_bufread"), ("Write", "__dq_write")] {
            if need.contains(t) {
                need.insert(gate);
            }
        }
    }
    if need.contains("Read") && (need.contains(BYTES_CALL) || need.contains("Bytes")) {
        need.insert("IoBytes");
    }
    // (io's Lines / Bytes / Chain named by their paths, `io::Lines<&[u8]>`: the prelude's types and their traits.
    // Looked for only where an item names the type)
    for (name, path, owner, tr) in [("Lines", "io::Lines", "IoLines", "BufRead"), ("Bytes", "io::Bytes", "IoBytes", "Read"), ("Chain", "io::Chain", "__IoChain", "Read")] {
        if written.contains(name) && sc.has(path) {
            need.extend([owner, tr, "Iterator", "next"]);
        }
    }
    // (io::Bytes' Debug, std's derived one: where the crate's own text reads bytes or names Bytes, not a dependency's
    // io::Bytes alone, serde_json's IoRead in a crate's dependencies' part)
    if need.contains("IoBytes") && (sc.crate_may_have("Bytes") || sc.crate_may_have("bytes")) {
        need.insert("__io_bytes_debug");
    }
    // (Read's `take(limit)` and the __IoTake it makes: only beside a `take`, which Iterator's and Option's are too,
    // and an io path, which std's Read is named through: not for a `Perm::Read` variant beside an iterator's take)
    if need.contains("Read") && need.contains("take") && sc.has("io::") {
        need.insert("__IoTake");
    }
    // `thread::Result<T>`'s boxed payload is implicit in the source.
    if need.contains("Result") && sc.has("thread") {
        need.extend(["Box", "Any"]);
    }
    // (a FusedIterator impl comes with an Iterator impl: the source is scanned only then)
    if (need.contains("Iterator") || need.contains("next")) && sc.has("FusedIterator") {
        need.insert("__fused_mark");
    }
    if sc.has("ManuallyDrop") || sc.has("AssertUnwindSafe") || sc.has("LazyCell") || sc.has("LazyLock") {
        need.extend(["Deref", "deref", "deref_mut"]);
    }
    if sc.has("Pin") || need.contains("Pin") {
        need.extend(["Deref", "deref", "deref_mut"]);
        if sc.has("from") || sc.has("into") || sc.has("From") || sc.has("Into") || sc.has("?") {
            need.extend(["__pin_from_box", "from"]);
        }
    }
    // (the Hash impls of std's collections and wrappers (their gates, prelude_impl_gate): only for a program that names
    // the type, as a derive of a struct that holds one does. A map or set hashes its keys by its own glue (hash_at),
    // which needs no impl, and implements says no Hash without the impl. A LinkedList's hashes its VecDeque. Here, not
    // in the loop, which asks every prelude item)
    for (ty, gate) in [
        ("VecDeque", "__vecdeque_hash_impl"),
        ("LinkedList", "__linkedlist_hash_impl"),
        ("BTreeMap", "__btreemap_hash_impl"),
        ("BTreeSet", "__btreeset_hash_impl"),
        ("Pin", "__pin_hash_impl"),
        // (`Box::pin`'s: a Pin the program does not name)
        ("pin", "__pin_hash_impl"),
        ("ManuallyDrop", "__manuallydrop_hash_impl"),
    ] {
        if sc.has(ty) {
            need.insert(gate);
            if ty == "LinkedList" {
                need.insert("__vecdeque_hash_impl");
            }
        }
    }
    // (the one-thread mpsc channel is a shared queue; one scan: a program using the channel imports or names
    // `mpsc`)
    if sc.has("mpsc") {
        need.extend(["__core_channel", "__core_sync_channel", "__Sndr", "__SyncSndr", "__Rcvr__", "__RecvIter", "Rc", "RefCell", "VecDeque", "borrow_mut", "push_back", "pop_front", "clone", "Option", "Result", "Iterator", "next", "Deref", "deref", "new"]);
    }
    // Standard input and output
    if sc.has("stdin") {
        need.extend(["Stdin", "StdinLock", "StdinLines", "__core_stdin", "IoError", "Result", "Option", "next"]);
    }
    if sc.has("stdout") || need.contains("BufWriter") {
        need.extend(["Stdout", "StdoutLock", "__core_stdout", "IoError", "Result", "write_str", "flush", "as_str"]);
    }
    // (a BufWriter writes into its writer by io::Write: its own write_str and impl, whatever writer it wraps)
    if need.contains("BufWriter") || need.contains("LineWriter") {
        need.extend(["Write", "write", "write_all", "as_bytes"]);
    }
    // (`io::stderr()` / the type: not "stderr" alone, which an `eprintln!`'s text often has)
    if sc.has("stderr(") || sc.has("Stderr") {
        need.extend(["Stderr", "StderrLock", "__core_stderr", "IoError", "Result", "write_str", "flush", "as_str"]);
    }
    if need.contains("sink") || need.contains("Sink") {
        need.extend(["Sink", "Write", "IoError", "write", "flush"]);
    }
    // (the writes through a shared standard stream or sink, `impl Write for &Stdout`, `__stdio_ref`: for a program whose
    // own text borrows one, `&std::io::stdout()`, `let out = &stdout;`)
    if need.contains("Write") && ["Stdout", "Stderr", "Sink"].iter().any(|t| need.contains(*t))
        && ["&Stdout", "&Stderr", "&Sink", "&std::io::", "&io::", "&stdout", "&stderr", "&sink", "&mut &", "&'static std::io::"].iter().any(|t| sc.has_crate(t))
    {
        need.insert("__stdio_ref");
    }
    if sc.has("IsTerminal") {
        need.extend(["IsTerminal", "is_terminal"]);
    }
    if sc.has("fmt") && sc.has("write") && sc.any("fmt_write", &has_fmt_write) {
        need.insert("__fwr");
    }
    // A fallible conversion projection can name the error without calling the conversion.
    // (and a bound `T: TryFrom<i64>` holds of `i64` by std's reflexive impl, whose error is Infallible)
    if need.contains("TryFrom") || need.contains("TryInto") || sc.has("TryFrom") || sc.has("TryInto") {
        need.extend(["TryFromIntError", "TryFromSliceError", "Infallible"]);
    }
    // (`i32::try_from(x)` is `x.try_into()`)
    if sc.has("try_into") || sc.has("try_from") {
        need.extend(["TryFromIntError", "TryFromSliceError", "Infallible", "Result", "try_into"]);
        // (std's blanket TryFrom of the program's From or Into impl, whose error is Infallible)
        if sc.has("From") || sc.has("Into") {
            need.insert("Infallible");
        }
        if sc.any("qualified_ref_try_from", &|source| source.contains("try_from")
            && source.split('<').skip(1).any(|tail| tail.trim_start().starts_with('&')))
        {
            need.insert("Infallible");
        }
        // (`char`'s widening conversions use Infallible, its narrowing ones use TryFromCharError)
        if sc.has("char") || sc.has("'") {
            need.extend(["TryFromCharError", "Infallible"]);
        }
    }
    // `{:e}` / `{:.3E}`: exponent notation
    if sc.any_pre("fmt_uses_exp", &["e}", "E}"], &fmt_uses_exp) {
        need.extend(["__exr_fmt_exp", "__exr_fmt_exp_int", "__exr_udiv128", "__exr_fmt_float"]);
    }
    // `x.into()` calls the expected type's from
    if sc.has(".into()") {
        need.insert("from");
    }
    // (it divides a u128, so the 128-bit division with it, also for a u32 receiver)
    if sc.has("ilog10") {
        need.extend(["__exr_ilog10", "__exr_udiv128"]);
    }
    // (`n.ilog(b)` / `n.checked_ilog(b)`: the same in any base)
    if sc.has("ilog(") || sc.has("ilog (") {
        need.extend(["__exr_ilog", "__exr_udiv128"]);
    }
    let isqrt = sc.has("isqrt");
    if isqrt {
        need.insert("__exr_isqrt");
    }
    // 128-bit integers: division and formatting (and `x.isqrt()` on one). Also in the loop below, for a 128-bit type
    // that another prelude item brings in (`NonZeroU128::get`, `impl FromStr for u128`) rather than the program's text
    let wide = |need: &mut crate::fxhash::FxSet<_>| {
        need.extend(["__exr_udiv128", "__exr_sdiv128", "__exr_fmt_int128", "__exr_u128_to_f", "__exr_f_to_u128"]);
        if isqrt {
            need.insert("__exr_isqrt128");
        }
    };
    // (and x86's `div` by inline assembly, divided as a 128-bit value: ast_closure::asm_div)
    let mut wide_ops = need.contains("i128") || need.contains("u128") || sc.has_text("asm!") && sc.has_text("div");
    if wide_ops {
        wide(&mut need);
    }
    // Floats: formatting, powi and the libm declarations (with f64 / f32 named, or a decimal literal such as `1.5` or `1e8`)
    // (not a function name such as `fn f64(..)`: only a type position, such as `: f64` / `as f64` / `f64::`)
    let float_named = (need.contains("f64") || need.contains("f32")) && sc.any_pre("float_named", &["f64", "f32"], &|user_src: &str| {
        let b = user_src.as_bytes();
        ["f64", "f32"].iter().any(|w| {
            crate::lexer::match_indices_mm(user_src, w).any(|(i, _)| {
                let after = b.get(i + 3).copied().unwrap_or(b' ');
                // (`3f32`: the suffix of a number literal counts; `x1f32` / `0x1f32` do not)
                // (`1e3f32` / `1e-3f32`: the exponent is part of the number; `x1e-3f32` is `x1e - 3f32`, where the
                // digits alone are the literal)
                let starts_lit = |k: usize| k < i && b[k].is_ascii_digit() && !(k > 0 && (b[k - 1].is_ascii_alphanumeric() || b[k - 1] == b'_'));
                let mut k0 = i;
                while k0 > 0 && (b[k0 - 1].is_ascii_digit() || b[k0 - 1] == b'_') {
                    k0 -= 1;
                }
                let mut k = i;
                loop {
                    while k > 0 && (b[k - 1].is_ascii_digit() || b[k - 1] == b'_') {
                        k -= 1;
                    }
                    if k >= 2 && matches!(b[k - 1], b'e' | b'E') && b[k - 2].is_ascii_digit() {
                        k -= 1;
                    } else if k >= 3 && matches!(b[k - 1], b'+' | b'-') && matches!(b[k - 2], b'e' | b'E') && b[k - 3].is_ascii_digit() {
                        k -= 2;
                    } else {
                        break;
                    }
                }
                let lit_suffix = starts_lit(k) || starts_lit(k0);
                let before_ident = !lit_suffix && i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
                let after_ident = after.is_ascii_alphanumeric() || after == b'_';
                let mut j = i;
                while j > 0 && b[j - 1] == b' ' {
                    j -= 1;
                }
                let after_fn = j >= 2 && &b[j - 2..j] == b"fn";
                !before_ident && !after_ident && after != b'(' && !after_fn
            })
        })
    });
    let float_lit = !float_named && user_items.iter().any(|item| item.float_literal);
    // (`d.as_secs_f64()`: the float comes from the prelude's Duration)
    let float_dur = (need.contains("Duration") || need.contains("Instant")) && (sc.has("_f64") || sc.has("_f32"));
    if float_named || float_lit || float_dur {
        need.extend(["__exr_fmt_float", "__exr_powi", "__exr_powif", "__exr_ordering"]);
        // (`x.classify()`: the prelude's classifier, which codegen calls, and its FpCategory)
        if sc.has("classify") {
            need.extend(["__exr_fp_classify", "FpCategory"]);
        }
        // (`x.sin_cos()`: the prelude's, of sin and cos)
        if sc.has("sin_cos") {
            need.extend(["__exr_f64_sin_cos", "__exr_f32_sin_cos"]);
        }
        // (paths such as `f64::max`: the wrapper whose name ends with the same name)
        for (a, bb) in [("f64", "__exr_f64_"), ("f32", "__exr_f32_")] {
            if sc.has(&format!("{a}::")) {
                for (_, name, _) in items() {
                    if let Some(n) = name.as_deref() {
                        if let Some(m) = n.strip_prefix(bb) {
                            if sc.has(&format!("{a}::{m}")) {
                                need.insert(n);
                            }
                        }
                    }
                }
            }
        }
        for (_, name, _) in items() {
            if let Some(n) = name.as_deref() {
                if n.starts_with("__exr_") && matches!(n.trim_start_matches("__exr_").trim_end_matches('f'),
                    "fmod" | "pow" | "exp" | "exp2" | "log" | "log10" | "log2" | "sin" | "cos" | "tan" | "asin" | "acos"
                    | "atan" | "atan2" | "sinh" | "cosh" | "tanh" | "asinh" | "acosh" | "atanh" | "cbrt" | "hypot"
                    | "round" | "expm1" | "log1p")
                {
                    need.insert(n);
                }
            }
        }
    }
    // `x.extend(arg)`: codegen makes arg into_iter / iter, and calls __extend_ref when the elements are references
    if need.contains("extend") {
        need.extend(["__extend_ref", "into_iter", "iter", "Iterator"]);
        // (`v.extend(&mut w)`, whose items are `&mut T`: of an argument that says so, or of a name, which may hold one)
        if sc.any_text_match("extend", |i| extended_by_mut_at(src, i)) {
            need.extend(["iter_mut", "__exr_slice_iter_mut"]);
        }
        if boxed_slice {
            need.extend(["into_vec", "__exr_box_slice_into_vec", "Vec"]);
        }
        if ["HashMap", "BTreeMap", "HashSet", "BTreeSet", "VecDeque", "LinkedList", "PathBuf"].iter().any(|n| need.contains(n)) {
            need.insert("copied");
        }
        if need.contains("HashMap") || need.contains("BTreeMap") { need.insert("__extend_pair_refs"); }
    }
    // (`for i in r` of a parameter, a field or a function's result whose type `Range<..>` the program writes, `fn f(r:
    // Range<usize>)`, or of its clone: the loop goes by the range's next, std's Iterator, as a literal's `for i in 0..n`
    // does not)
    let chain = chain || (written.contains("Range") || written.contains("RangeInclusive")) && sc.has("for");
    // (with an adapter chain, the next of its source (Range and so on) is needed too)
    if chain {
        need.insert("next");
    }
    // `Box<dyn Error>` and `impl Error for E {}`, `fn main() -> Result<..>`
    let io_error_payload = user_io_new && need.contains("IoError") || socket_error_payload;
    if io_error_payload {
        need.insert("Error");
    }
    let explicit_error = sc.has("dyn Error") || sc.has("error::Error") || sc.has("Error for");
    if explicit_error || io_error_payload {
        need.extend(["__StrError", "__exr_box", "__exr_str_error", "__exr_string_error", "__err_mark", "String", "Display", "Debug"]);
    }
    if explicit_error {
        need.insert("format");
    }
    // An owned error can dispatch its payload's formatter from the prelude.
    if explicit_error || io_error_payload {
        need.extend(FMT_NAMES.iter().copied());
    }
    if (need.contains("Result") || need.contains("__p_Result"))
        && user_items.iter().filter(|it| it.kind == ItemKind::Normal).any(|it| {
            crate::lexer::prelude_item_name(user_src, &it.idents, true, None) == Some("main") && {
                let item = &user_src.as_bytes()[it.start..it.end];
                let tokens = crate::lexer::tokenize(item);
                let token_text = |&(_, a, b): &(u8, usize, usize)| &item[a..b];
                tokens.windows(6).enumerate().any(|(start, signature)| {
                    if !signature.iter().map(token_text).eq([b"fn".as_slice(), b"main", b"(", b")", b"-", b">"]) {
                        return false;
                    }
                    // An extern entry point uses its declared ABI, rather than Rust's Result-based exit.
                    let prefix = &tokens[..start];
                    match prefix {
                        [.., qualifier, (2, _, _)] | [.., qualifier] => token_text(qualifier) != b"extern",
                        [] => true,
                    }
                })
            }
        })
    {
        need.extend(["__exr_main_err", "process_exit", "eprintln", "__exr_eprint", "Debug"]);
        need.extend(FMT_NAMES.iter().copied());
    }
    // (`map[&k]` / `map["k"]` is `map.get(..).unwrap()`)
    if (need.contains("HashMap") || need.contains("BTreeMap")) && (sc.has("[") || need.contains("index")) {
        need.extend(["get", "unwrap", "Option"]);
    }
    // (Iterator's lt, le, gt and ge are by its partial_cmp)
    if [".lt(", ".le(", ".gt(", ".ge("].iter().any(|call| sc.has(call)) {
        need.insert("partial_cmp");
    }
    // (the into_iter of `impl IntoIterator for &Coll` returns an iterator)
    if sc.has("IntoIterator for") {
        need.extend(["__into_iter_mark", "Iterator", "next", "iter"]);
    }
    // (a generic fn's `I: IntoIterator` with `iter.into_iter()`: fastrand's `choice`, #313. The trait's name is no
    // name the prelude defines, so it is looked for in the text)
    // (a fn of an `I: IntoIterator` that only a `for` loop iterates still has the collections' `into_iter` called:
    // the Item a Vec gives solves `Item = P`, and a slice's `iter()` passed to it is the slice's Iter (regex-syntax's
    // `Properties::union(v.iter())`))
    if sc.has("IntoIterator") {
        need.insert("into_iter");
    }
    // FnOnce is a built-in bound, so it need not occur among prelude names.
    let boxed_once = need.contains("Box") && sc.has("FnOnce");
    // An iterator trait used only by a concrete adapter does not need object slots.
    if need.contains("dyn") && mentions_iterator_object(&sc, user_items) {
        for &(tr, _) in ITERATOR_VTABLE_METHODS {
            if sc.has(tr) {
                need.extend([tr, "Iterator"]);
            }
        }
        for &(tr, methods) in ITERATOR_VTABLE_METHODS {
            if need.contains(tr) {
                need.extend(methods.iter().copied());
            }
        }
    }
    // (a subtrait of Iterator named alone, `-> impl DoubleEndedIterator<Item = u8> { 0..3 }`: its values are
    // iterators, which the impls of Iterator give `next` and the rest)
    if need.contains("DoubleEndedIterator") {
        need.insert("Iterator");
    }
    // (`it.nth_back(n)` of the prelude's iterators, which give next_back as their own method: acg calls
    // `__exr_nth_back(&mut it, n)`)
    if sc.has(".nth_back") {
        need.extend(["__exr_nth_back", "next_back", "Iterator"]);
    }
    let into_iter_bound = need.contains("into_iter") && sc.has("IntoIterator");
    let iter_lib = need.contains("Iterator")
        || need.contains("HashMap")
        || need.contains("BTreeMap")
        || need.contains("BTreeSet")
        || need.contains("VecDeque")
        || ["split", "split_whitespace", "lines", "rmatches", "rmatch_indices", "rsplit_terminator"].iter().any(|n| need.contains(n))
        || need.contains("chars")
        || chain
        || (producer && need.contains("next"))
        // (a slice iterator's type named: `xs: &mut std::slice::Iter<'a, T>`, iterated with no `iter()` of its own)
        || ["Iter", "IterMut"].iter().any(|n| need.contains(n))
        // (or another iterator's, with an adapter called on it: `fn f(it: &mut IntoIter<u8>) { it.take_while(..) }`)
        || (["IntoIter", "Chars", "CharIndices", "Peekable"].iter().any(|n| need.contains(n)) || sc.has_text("Range<") || sc.has_text("RangeInclusive<"))
            && ITER_NAMES.iter().any(|n| *n != "Iterator" && need.contains(n))
        // (and that one, whose `iter.into_iter()` of a `&[T]` is the slice's Iter; or `I::IntoIter: ExactSizeIterator`)
        || into_iter_bound
        || need.contains("ExactSizeIterator")
        // Through user Deref, even the direct loop needs the slice iterator.
        || (need.contains("iter") || need.contains("iter_mut")) && sc.has("Deref") && sc.has("Target");
    // Ordering: `<` is no identifier, so names that suggest comparison (Ord / sort / cmp and so on) add the glue
    // (an iterator's max / min use `>=` inside too)
    const ORD_NAMES: &[&str] = &[
        "Ord", "PartialOrd", "Ordering", "cmp", "partial_cmp", "sort", "sort_by", "sort_by_key",
        "sort_unstable", "sort_unstable_by", "sort_unstable_by_key", "max_by_key", "min_by_key",
        "max_by", "min_by", "Reverse", "clamp", "binary_search", "binary_search_by",
        "binary_search_by_key", "BinaryHeap", "sort_by_cached_key",
    ];
    // (the prelude's Reverse impls PartialOrd / Ord and SipHasher impls Default)
    let user_impls = sc.names_by_part("prelude: the traits the program impls", &user_impl_traits);
    let weak_default = (need.contains("__RcWeak") || need.contains("__ArcWeak"))
        && (need.contains("default") || need.contains("Default"));
    if weak_default {
        need.extend(["default", "Default", "__weak_default"]);
    }
    let repeat_n_default = (need.contains("RepeatN") || need.contains("repeat_n"))
        && (need.contains("default") || need.contains("Default"));
    if repeat_n_default {
        need.extend(["Default", "default", "__repeat_n_default"]);
    }
    // (Chain's and Fuse's own default, std's Default of them: only for a program that names one with Default)
    if (need.contains("Chain") || need.contains("Fuse")) && sc.has("Default")
        && ["Chain", "Fuse"].iter().any(|w| sc.has(w) && sc.any(w, &|src| names_word(src, w)))
    {
        need.extend(["__iter_default", "default"]);
    }
    // (std's Default of the lazy cells, `T::default` their function: with trait Default's declaration)
    let lazy_default = (need.contains("LazyCell") || need.contains("LazyLock"))
        && (need.contains("Default") || need.contains("default"));
    if lazy_default {
        need.extend(["Default", "default", "__lazy_default"]);
    }
    let lock_default = (need.contains("Mutex") || need.contains("RwLock"))
        && (need.contains("Default") || need.contains("default"));
    if lock_default {
        need.extend(["__lock_default", "default"]);
    }
    let refcell_default = need.contains("RefCell") && ["Default", "default", "get_or_default"].iter().any(|name| need.contains(name)) && sc.has("RefCell");
    if refcell_default {
        need.extend(["__refcell_default", "Default", "default"]);
    }
    // (Rc / Arc's `impl<T: Default> Default`: a default Rc is a new box, not a zero-filled pointer (#1338). A map
    // entry's `or_default` makes one too)
    let rc_default = (need.contains("Rc") || need.contains("Arc"))
        && ["Default", "default", "get_or_default", "unwrap_or_default", "or_default", "take"].iter().any(|name| need.contains(name));
    if rc_default {
        need.extend(["Default", "default"]);
    }
    let random_state_default = need.contains("RandomState")
        && (need.contains("Default") || need.contains("default") || sc.has("RandomState") && sc.has("Default"));
    if random_state_default {
        need.extend(["Default", "default"]);
    }
    if need.contains("DefaultHasher") && sc.has("DefaultHasher") && sc.any("the word Default", &|src| names_word(src, "Default")) {
        need.insert("default");
    }
    // (std's comparison traits written with a right-hand side among a trait's supertraits, `trait Foo: PartialEq<i32>`,
    // and an object of it: the declarations its table is built from, and the glue that compares two values of a type
    // of std's, `i32: PartialEq<i32>`, for the table's entry)
    let dyn_cmp_super = sc.has("dyn") && (sc.has("PartialEq<") || sc.has("PartialOrd<"));
    if dyn_cmp_super {
        need.extend(["__exr_eq_dyn", "__exr_pcmp_dyn", "__exr_pcmp_m", "__exr_pcmp_fl", "__exr_cmp", "__exr_ordering", "__exr_pord_code", "__exr_ord_i32"]);
    }
    let mut cmp_impl = user_impls.iter().any(|t| matches!(t.as_str(), "PartialEq" | "Eq" | "PartialOrd" | "Ord" | "Clone" | "Copy" | "Default"))
        || need.contains("Reverse") || need.contains("SipHasher") || weak_default || lock_default || dyn_cmp_super;
    // (the gates that keep `trait Default`'s declaration without a comparison impl of the program's, and so whether
    // the prelude holds it: an impl of Default of the prelude's own needs it)
    let default_exc = refcell_default || random_state_default || rc_default || repeat_n_default || lazy_default;
    let default_decl = cmp_impl || default_exc;
    let mut op_impls: Vec<&str> = user_impls.iter().map(String::as_str).filter(|t| OP_TRAITS.contains(t)).collect();
    // Generic operators need their trait declarations to type-check an operation without a concrete implementation.
    for &(tr, method) in crate::prelude_names::VALUE_OPERATOR_METHODS {
        if need.contains(tr) && !op_impls.contains(&tr)
            && sc.items_any_by_part(&format!("prelude: a bound names {tr}"), user_items, &|items| names_operator_bound(user_src, items, tr))
        {
            op_impls.push(tr);
            need.insert(method);
        }
    }
    // (a program's `impl Sum for T` / `impl Product for T`: the trait's fn, whose name counts only in a method call's
    // position (ITER_NAMES), so its own `fn sum` does not bring it)
    for (tr, m) in [("Sum", "sum"), ("Product", "product")] {
        if op_impls.contains(&tr) {
            need.insert(m);
        }
    }
    if need.contains("reduce") {
        need.insert("fold");
    }
    // (a listener's `for stream in &listener`, std's `IntoIterator for &UnixListener`, with the trait's declaration)
    if need.contains("UnixListener") && (sc.has("IntoIterator") || sc.has("in &")) {
        need.extend(["__unix_listener_iter", "into_iter", "incoming", "__UnixIncoming"]);
        if !op_impls.contains(&"IntoIterator") {
            op_impls.push("IntoIterator");
        }
    }
    // (the tuples' Extend impls (`__tuple_collect`) with the trait's declaration)
    if need.contains("__tuple_collect") && !op_impls.contains(&"Extend") {
        op_impls.push("Extend");
    }
    if need.contains("__CowOsStr") || need.contains("__BoxPath") {
        op_impls.push("AsRef");
        need.extend(["AsRef", "as_ref"]);
    }
    if need.contains("__BoxPath") {
        op_impls.push("DerefMut");
        need.extend(["DerefMut", "deref_mut"]);
    }
    // (the prelude's PathBuf impls Deref and From)
    if need.contains("PathBuf") {
        op_impls.extend(["Deref", "From", "IntoIterator"]);
        // (a BTreeMap / BTreeSet of PathBuf keys looked up by a Path: acg writes the key's `Borrow<Path>` as
        // `k.as_path()`)
        if need.contains("BTreeMap") || need.contains("BTreeSet") {
            need.insert("as_path");
        }
    }
    // (std::net's addresses impl From: `Ipv4Addr::from([a, b, c, d])`, `IpAddr::from(v4)`)
    if ["Ipv4Addr", "Ipv6Addr", "IpAddr"].iter().any(|n| need.contains(*n)) {
        op_impls.push("From");
    }
    // (std::os::fd's descriptors and std::net's sockets convert into each other, and the sockets iterate a Vec of
    // addresses)
    if need.contains("OwnedFd") || need.contains(UNIX_ADDR) {
        op_impls.push("From");
    }
    if need.contains("ToSocketAddrs") {
        op_impls.extend(["From", "IntoIterator"]);
    }
    if need.contains("Cow") || need.contains("__CowStr") || need.contains("Mutex") || need.contains("RwLock") {
        op_impls.push("Deref");
    }
    // The vectored method signatures also bring in these wrappers when their names are not written.
    if ["IoSlice", "IoSliceMut", "read_vectored", "write_vectored"].iter().any(|n| need.contains(n)) {
        op_impls.push("Deref");
        need.extend(["Deref", "deref", "deref_mut"]);
    }
    // (the prelude's Cow impls From: `"x".into()` as a `Cow<str>`; NonNull's: `NonNull::from(&x)`)
    if need.contains("Cow") || need.contains("__CowStr") || need.contains("NonNull") {
        op_impls.push("From");
    }
    // (asked of the From and AsRef gates below, once)
    let mut rc_unsized: Option<bool> = None;
    let mut rc_unsized_of = |sc: &mut PreludeScan| *rc_unsized.get_or_insert_with(|| rc_of_unsized(sc, user_src));
    if need.contains("collect") && (need.contains("Rc") || need.contains("Arc"))
        && (rc_unsized_of(&mut sc) || user_items.iter().any(|item| {
            if item.kind != ItemKind::Normal {
                return false;
            }
            let mut words = item.idents.iter().map(|&(start, end)| &user_src[start as usize..end as usize]);
            let first = words.find(|&word| matches!(word, "type" | "use" | "fn" | "struct" | "enum" | "const" | "static"));
            first == Some("type") || first == Some("use") && words.skip_while(|&word| word != "Rc" && word != "Arc").nth(1) == Some("as")
        }))
    {
        if need.contains("Rc") {
            need.insert("__rc_from_iter");
        }
        if need.contains("Arc") {
            need.insert("__arc_from_iter");
        }
    }
    if need.contains("Arc") && ["From", "Into", "from", "into"].iter().any(|name| need.contains(name)) {
        op_impls.push("From");
        need.insert("__arc_from_value");
    }
    // (std's conversions into a cell, a lock or an atomic, `Mutex::from(5)` or by a bound `X: From<i32>`, gated_impl's
    // `__cell_from`: for a program whose own text names one and converts into it, not every one whose dependency brings
    // the type, nor one that converts its own errors (`impl From<ParseIntError> for AppError`) beside a RefCell)
    if ["From", "Into", "from", "into"].iter().any(|name| need.contains(name))
        && ["Atomic", "Cell", "Mutex", "RwLock", "OnceLock"].iter().any(|t| sc.has_crate(t))
        && ([": From<", "+ From<", "convert::From<", ": Into<", "+ Into<", "convert::Into<"].iter().any(|t| sc.has_crate(t))
            // A field or binding can name the destination separately from
            // the value, as in a RefCell<State> initialized by state.into().
            || need.contains("into") && [".into(", "Into::into", "into ("].iter().any(|t| sc.has_crate(t))
            || sc.has("::from(") && sc.any_at_by_part("prelude: a cell's or an atomic's from", "::from(", &cell_from_at))
    {
        op_impls.push("From");
        need.insert("__cell_from");
    }
    // (std's ExactSizeIterator of the maps' and sets' iterators, a str's Bytes and Fuse / Skip / StepBy / Inspect,
    // gated_impl's `__more_esi` (with the trait itself, which the selection decides): for a program that names the
    // trait or takes the `len()` of such an iterator, not for every one whose `v.len()` brings the trait)
    const ESI_LEN: [&str; 10] = [
        ".keys().len()", ".values().len()", ".values_mut().len()", ".iter().len()", ".iter_mut().len()", ".into_keys().len()",
        ".into_values().len()", ".bytes().len()", ".drain().len()", ".fuse().len()",
    ];
    // (and for one that goes from the back through Skip / StepBy / Fuse / Inspect / Peekable: their own next_back,
    // gated_impl's `__adapter_back`, and the `len` Zip's, StepBy's and Skip's next_back take
    // (`v.iter().zip(v.iter().skip(1)).rev()`). Where the program writes one of their types or DoubleEndedIterator
    // (`-> impl DoubleEndedIterator` of a `skip(1)`, one passed to a fn bounded by it), or goes from the back in a
    // chain that takes one (back_through_adapter_at); not for a program's own `self.skip(1)` and another iterator's
    // `rev()` (+0.28% of the patterns check KPI))
    let adapter_back = (need.contains("next_back") || need.contains("rev"))
        && ["skip", "step_by", "fuse", "inspect", "peekable", "Skip", "StepBy", "Fuse", "Inspect", "Peekable"].iter().any(|n| need.contains(n))
        && (["Skip", "StepBy", "Fuse", "Inspect", "Peekable", "DoubleEndedIterator"].iter().any(|t| sc.has(t))
            || [("rev", ".rev()"), ("next_back", ".next_back()"), ("rfold", ".rfold("), ("nth_back", ".nth_back(")].iter().any(|&(n, pat)| {
                need.contains(n) && sc.any_at_by_part("prelude: from the back through an adapter", pat, &back_through_adapter_at)
            }));
    if adapter_back {
        need.insert("__adapter_back");
    }
    if sc.has("ExactSizeIterator") && sc.crate_may_have("ExactSizeIterator") || ESI_LEN.iter().any(|t| sc.has_crate(t)) || adapter_back
        || need.contains("len")
            && (["skip", "step_by", "inspect", "fuse"].iter().any(|n| need.contains(n)) || need.contains("bytes") && sc.has(".bytes()"))
            && sc.any_pre("adapter_more_len_call", &[".len()"], &|s: &str| adapter_len_call(s, true))
    {
        need.insert("__more_esi");
    }
    // (an io::ErrorKind's Display, `__errorkind_display`: for a program whose own text names ErrorKind or an error's kind)
    if need.contains("ErrorKind") && (sc.has_crate("ErrorKind") || sc.has_crate("kind()")) {
        need.insert("__errorkind_display");
    }
    // (the array and tuple conversions, `<[u8; 2]>::from((1, 2))` / a bound `X: From<(T, T)>`: only for a program
    // that names one in a bound of the crate's own text (not a dependency's `impl From<[T; N]> for Value`, serde_json's)
    // or in a qualified call)
    if ["From", "Into", "from", "into"].iter().any(|name| need.contains(name))
        && ((sc.has("From<") || sc.has("Into<")) && ["From<(", "From<[", "Into<(", "Into<["].iter().any(|text| sc.has_crate(text))
            || sc.has(">::from(") && ["]>::from(", ")>::from("].iter().any(|text| sc.has(text)))
    {
        op_impls.push("From");
        need.insert("__tuple_array_from");
    }
    // (and Rc's: `Rc::from(String::from("q"))` as an `Rc<String>`)
    if need.contains("Rc") && ["From", "Into", "from", "into"].iter().any(|name| need.contains(name)) {
        op_impls.push("From");
        need.insert("__rc_from_value");
    }
    // (std's `From<Box<T>>` of an Rc / Arc, a trait object's too: for a program that names Box beside them with a
    // conversion, tonic's `Some(err.into())` of a `Box<dyn Error + Send + Sync>` for an `Arc<dyn Error + Send + Sync>`;
    // a `from` by the Rc's own path, not a `String::from` or an `impl From` beside an `Rc<RefCell<T>>`. Each path only
    // where the items name its type: a search of the text for a path it does not have looks at every place of its
    // rarest letter)
    if (need.contains("Rc") || need.contains("Arc"))
        && (need.contains("Box") || need.contains("into_boxed_slice") || need.contains("into_boxed_str"))
        && (need.contains("into") || need.contains("Into")
            || need.contains("Rc") && (sc.has("Rc::from") || sc.has("Rc::<"))
            || need.contains("Arc") && (sc.has("Arc::from") || sc.has("Arc::<"))
            || need.contains("From") && sc.has("From::from")
            || need.contains("from") && bound_by_from(&mut sc))
    {
        op_impls.push("From");
        need.insert("__rc_from_boxed");
    }
    // (only where the program writes an Rc / Arc of a str or a slice, the targets of these impls: `Rc<RefCell<T>>`
    // beside a `String::from` takes none of them)
    if (need.contains("Rc") || need.contains("Arc"))
        && (need.contains("from") || need.contains("into") || need.contains("From"))
        && rc_unsized_of(&mut sc)
    {
        op_impls.push("From");
        need.insert("__rc_from");
    }
    // (and their Default, `let e: Rc<str> = Default::default()`, a derive(Default) of a struct with an `Arc<[T]>`)
    if (need.contains("Rc") || need.contains("Arc")) && rc_unsized_of(&mut sc) {
        need.insert("__rc_default_unsized");
    }
    // (std's AsRef of its iterators over a slice, a String's Drain, the C strings and a path's components (the impls'
    // gate), for a program that names the trait in its own text: a bound (`T: AsRef<[u8]>`) names no method)
    let names_as_ref = sc.has("AsRef") && sc.any("AsRef", &|src| names_word(src, "AsRef")) && sc.crate_may_have("AsRef");
    if names_as_ref {
        op_impls.push("AsRef");
        need.extend(["AsRef", "__std_asref", "as_ref"]);
    }
    if (need.contains("Rc") || need.contains("Arc")) && (need.contains("AsRef") || need.contains("as_ref") && rc_unsized_of(&mut sc)) {
        op_impls.push("AsRef");
        // (and its method, which a bound alone (`T: AsRef<u32>` given an `Arc<u32>`) does not name)
        need.extend(["__rc_asref", "as_ref"]);
    }
    if need.contains("__CowSized") && need.contains("AsRef") {
        op_impls.push("AsRef");
        need.insert("__cow_sized_asref");
    }
    if need.contains("String") && need.contains("as_ref") && type_function_path(&mut sc, "String", "as_ref") {
        op_impls.push("AsRef");
        need.extend(["__string_asref", "as_str"]);
    }
    if need.contains("__CowSized") && need.contains("as_ref") && !need.contains("__cow_sized_asref") {
        op_impls.push("AsRef");
        need.insert("__cow_sized_asref");
    }
    // (and of a Cow whose owned type is another, `Cow<'_, JNIStr>` given for an `impl AsRef<JNIStr>` (jni))
    if need.contains("__CowOwned") && (need.contains("AsRef") || need.contains("as_ref")) {
        op_impls.push("AsRef");
        need.insert("__cow_owned_asref");
    }
    // (a Cow's comparisons, by an operator, a comparing macro or a bound naming the trait (`X: PartialOrd<&Path>`))
    let cow_cmp = |sc: &mut PreludeScan| {
        sc.has("==") || sc.has("!=") || sc.has("assert_eq!") || sc.has("assert_ne!") || sc.has("PartialEq") || sc.has("PartialOrd")
            || sc.has("partial_cmp")
    };
    if need.contains("__CowOsStr") && !need.contains("__cow_os_str_eq") && cow_cmp(&mut sc) {
        op_impls.push("PartialEq");
        need.insert("__cow_os_str_eq");
    }
    if need.contains("__CowPath") && cow_cmp(&mut sc) {
        need.insert("__cow_path_cmp");
    }
    // (their orders, with the trait's declaration: only for a program that names PartialOrd or partial_cmp)
    if (need.contains("__CowOsStr") || need.contains("__CowPath")) && (sc.has("PartialOrd") || sc.has("partial_cmp")) {
        // (and the glue `a < b` takes to an impl with a right-hand side)
        need.extend(["partial_cmp", "__exr_ord_i32", "__exr_pord_code"]);
        for (owner, gate) in [("__CowOsStr", "__cow_os_str_ord"), ("__CowPath", "__cow_path_ord")] {
            if need.contains(owner) {
                need.insert(gate);
            }
        }
        cmp_impl = true;
    }
    // (String's TryFrom of bytes / of a CString, for a program that converts to a String so: one that names
    // `String::try_from`, a try_into to a String or a TryFrom bound of the source type. Not for every program with a
    // TryFrom and a String: zerocopy-derive's repr parsing (its generic `T::try_from(u)` of its own impls) then freed a
    // bad pointer in its proc-macro worker)
    if ["try_from", "try_into", "TryFrom", "TryInto"].iter().any(|n| need.contains(n)) && sc.has("String") {
        let named = sc.has("String::try_from")
            || sc.has("String as TryFrom")
            || sc.has("String as std::convert::TryFrom")
            || sc.any_pre("try_into_string", &["try_into"], &has_try_into_string);
        // (a TryFrom bound of the source type, by any of its paths: none without a `TryFrom<` at all)
        let bound = |sc: &mut PreludeScan, paths: &[&str]| sc.has("TryFrom<") && paths.iter().any(|p| sc.has(p));
        const BYTES: &[&str] = &["TryFrom<Vec<u8>>", "TryFrom<vec::Vec<u8>>", "TryFrom<std::vec::Vec<u8>>", "TryFrom<alloc::vec::Vec<u8>>"];
        const CSTRING: &[&str] = &["TryFrom<CString>", "TryFrom<ffi::CString>", "TryFrom<std::ffi::CString>", "TryFrom<alloc::ffi::CString>"];
        if named || bound(&mut sc, BYTES) {
            need.extend(["__string_try_from_bytes", "FromUtf8Error", "from_utf8"]);
        }
        if need.contains("CString") && (named || bound(&mut sc, CSTRING)) {
            need.extend(["__string_try_from_cstring", "IntoStringError", "into_string"]);
        }
    }
    // (a path's Components compared, sorted or kept in a BTreeMap: their comparisons, with the traits' declarations)
    if need.contains("Components")
        && (sc.has("components") || sc.has("Components"))
        && (cow_cmp(&mut sc) || ["<", ">", "cmp", "sort", "Ord", "BTree", "max", "min", "Eq"].iter().any(|t| sc.has(t)))
    {
        need.extend(["__components_cmp", "partial_cmp", "cmp", "eq", "__exr_ord_i32", "__exr_pord_code", "Ordering"]);
        cmp_impl = true;
    }
    let cow_from = ["From", "from", "Into", "into"].iter().any(|n| need.contains(n));
    // (std's `From<u8>` of an ExitCode, for a program that converts to one or bounds by From / Into)
    if need.contains("ExitCode") && ["From", "Into", "into"].iter().any(|n| need.contains(n)) {
        if !op_impls.contains(&"From") {
            op_impls.push("From");
        }
        need.insert("__exit_code_from");
    }
    if need.contains("__CowPath") && cow_from {
        if !op_impls.contains(&"From") {
            op_impls.push("From");
        }
        need.insert("__cow_path_from");
    }
    if need.contains("__CowOwned") && need.contains("CStr") && (cow_from || cow_cmp(&mut sc)) {
        if !op_impls.contains(&"From") {
            op_impls.push("From");
        }
        need.extend(["__cow_cstr", "to_bytes", "as_c_str"]);
    }
    // (the Debug of a `Cow<Path>` and a `Cow<CStr>`: for a program that has the Cow, writes one and formats with Debug)
    if (need.contains("__CowPath") || need.contains("__CowOwned")) && sc.has("Cow") && (sc.has(":?") || sc.has("Debug") || sc.has("dbg!")) {
        for (owner, gate) in [("__CowPath", "__cow_path_debug"), ("__CowOwned", "__cow_owned_debug")] {
            if need.contains(owner) {
                need.insert(gate);
            }
        }
    }
    // (a `Cow<[T]>`'s order and hash, with the traits' declarations: for a program with a Cow that orders, hashes or
    // names one of the traits, and its default)
    if need.contains("Cow") && sc.has("Cow") {
        if ["Eq", "Ord", "Hash", "cmp", "sort", "BTree", "max", "min"].iter().any(|w| sc.has(w)) {
            need.extend(["__cow_slice_ord", "__cow_slice_eq", "__cow_slice_eq_items", "__cow_slice_of", "partial_cmp", "cmp", "hash"]);
            cmp_impl = true;
        }
        if sc.has("Default") || sc.has("default") {
            need.extend(["__cow_slice_default", "Default", "default"]);
            cmp_impl = true;
        }
    }
    // (a `Cow<[T]>`'s comparisons: for a program that writes one beside a comparison)
    if need.contains("Cow") && ["Cow<[", "Cow<'static, [", "Cow<'_, [", "Cow<'a, ["].iter().any(|t| sc.has(t)) && cow_cmp(&mut sc) {
        need.extend(["__cow_slice_eq", "__cow_slice_eq_items", "__cow_slice_of"]);
    }
    if need.contains("Cow") && (need.contains("collect") || sc.has("FromIterator")) {
        need.insert("__cow_slice_from_iter");
    }
    // (a Cow of a sized value's comparisons, order and hash, with the traits' declarations: for a program that
    // compares or names one of the traits)
    if need.contains("__CowSized") && (cow_cmp(&mut sc) || ["Eq", "Ord", "Hash"].iter().any(|w| sc.has(w) && sc.any(w, &|src| names_word(src, w)))) {
        need.extend(["__cow_sized_cmp", "eq", "partial_cmp", "cmp", "hash"]);
        cmp_impl = true;
    }
    if (need.contains("Rc") || need.contains("Arc")) && need.contains("as_deref") {
        need.insert("__rc_as_deref");
    }
    if need.contains("as_deref") {
        need.extend(["Deref", "deref", "__exr_option_as_deref", "__exr_result_as_deref"]);
    }
    if need.contains("as_deref_mut") {
        need.extend(["Deref", "deref", "DerefMut", "deref_mut", "__exr_option_as_deref_mut", "__exr_result_as_deref_mut"]);
    }
    if need.contains("__pin_from_box") {
        op_impls.push("From");
    }
    if need.contains("CString") && (need.contains("from") || need.contains("into") || need.contains("From")) {
        op_impls.push("From");
        need.extend(["__cstring_from", "from"]);
    }
    // (the program's own text naming ErrorKind: the prelude's IoError names it too, for every program that prints)
    // (a `?` converts through From too, `Err(ErrorKind::Other)?` in a fn of io::Result)
    if sc.has("ErrorKind") && (need.contains("from") || need.contains("into") || need.contains("From") || sc.has("?")) {
        op_impls.push("From");
        need.extend(["__io_from_kind", "from"]);
    }
    // (or a guard alone, a parameter's type: `fn f(mut g: MutexGuard<Vec<u8>>)` of a library)
    if need.contains("Mutex") || need.contains("MutexGuard") {
        need.extend(["MutexGuard", "Deref", "deref", "deref_mut", "Result"]);
    }
    if need.contains("RwLock") || need.contains("RwLockReadGuard") || need.contains("RwLockWriteGuard") {
        need.extend(["RwLockReadGuard", "RwLockWriteGuard", "Deref", "deref", "deref_mut", "Drop", "drop", "Result"]);
    }
    // (BinaryHeap's peek_mut returns a guard too)
    if need.contains("BinaryHeap") && need.contains("peek_mut") {
        need.extend(["PeekMut", "deref", "deref_mut", "Drop", "drop"]);
    }
    // (RefCell's borrow / borrow_mut return guards: their types and deref / drop)
    if need.contains("RefCell") || (need.contains("RefMut") || need.contains("Ref")) && sc.has("cell::") {
        need.extend(["Ref", "RefMut", "deref", "deref_mut", "Drop", "drop"]);
    }
    if op_impls.contains(&"IntoIterator") {
        need.extend(["__into_iter_mark", "Iterator", "next", "iter"]);
    }
    // (recursive types go through Box / Vec, so those add the glue; codegen expands other comparisons inline)
    if ["Box", "Vec", "vec", "String", "Rc", "Arc"].iter().any(|n| need.contains(n)) {
        need.insert("__exr_cmp");
    }
    // (and Ord's max / min / clamp of std's Box / Rc / Arc, `b.max(c)` of two Boxes, whose Ord is by the targets')
    if ["Box", "Rc", "Arc"].iter().any(|n| need.contains(n)) {
        if need.contains("max") || need.contains("min") {
            need.extend(["__exr_max", "__exr_min"]);
        }
        if need.contains("clamp") {
            need.insert("__exr_clamp");
        }
    }
    if cmp_impl {
        need.extend(["eq", "cmp", "partial_cmp", "__exr_eq_marker", "Ordering", "__exr_copy_marker"]);
    }
    // (trait names are not among the prelude name candidates, so derive(Ord) is found in the source text)
    if ORD_NAMES.iter().any(|n| need.contains(n))
        // A shared reference to a scalar also selects Ord, even without a
        // named Ord bound or collection in the source.
        || need.contains("max") || need.contains("min")
        || (sc.has("Ord)") || sc.has("Ord,") || sc.has("Ord for")) && need.contains("clamp")
    {
        need.insert("__exr_cmp");
        // (turns Ordering into i32 when the glue calls a hand-written impl)
        if cmp_impl || need.contains("Ordering") {
            need.extend(["__exr_ord_i32", "__exr_pord_i32"]);
        }
        if sc.has("PartialOrd<") || sc.has("PartialOrd for") {
            need.extend(["__exr_ord_i32", "__exr_pord_code"]);
        }
        if need.contains("Reverse") {
            need.extend(["cmp", "partial_cmp"]);
        }
        if need.contains("cmp") || need.contains("partial_cmp") {
            need.extend(["__exr_cmp_m", "__exr_pcmp_m", "__exr_pcmp_fl"]);
        }
        if need.contains("max") || need.contains("min") {
            need.extend(["__exr_max", "__exr_min"]);
        }
        if need.contains("clamp") {
            need.insert("__exr_clamp");
        }
        // For calls as array / slice methods (Vec's methods come with their names)
        for (m, f) in [
            ("sort", "__exr_slice_sort"),
            ("sort_unstable", "__exr_slice_sort"),
            ("sort_by", "__exr_slice_sort_by"),
            ("sort_unstable_by", "__exr_slice_sort_by"),
            ("sort_by_key", "__exr_slice_sort_by_key"),
            ("sort_unstable_by_key", "__exr_slice_sort_by_key"),
            ("sort_by_cached_key", "__exr_slice_sort_by_cached_key"),

            ("binary_search", "__exr_slice_bsearch"),
            ("binary_search_by", "__exr_slice_bsearch_by"),
            ("binary_search_by_key", "__exr_slice_bsearch_by_key"),
        ] {
            if need.contains(m) {
                need.insert(f);
            }
        }
    }
    // (mutating methods of arrays and slices; Vec has its own)
    for (m, f) in [
        ("reverse", "__exr_slice_reverse"),
        ("fill", "__exr_slice_fill"),
        ("fill_with", "__exr_slice_fill_with"),
        ("rotate_left", "__exr_slice_rotate_left"),
        ("rotate_right", "__exr_slice_rotate_right"),
    ] {
        if need.contains(m) {
            need.insert(f);
        }
    }
    // (its source is any range, `src.copy_within(a..=b, d)`)
    if sc.has("copy_within") {
        need.extend(["__exr_slice_copy_within", "RangeBounds", "Range", "RangeInclusive", "RangeFrom", "RangeTo", "RangeToInclusive", "RangeFull", "Bound", "start_bound", "end_bound"]);
    }
    if iter_lib {
        need.insert("Iterator");
        // (that fn may be given a `&mut Vec<T>` / `&mut [T]`, whose into_iter is iter_mut)
        if into_iter_bound {
            need.insert("iter_mut");
        }
        if need.contains("iter") || need.contains("into_iter") {
            need.insert("__exr_slice_iter");
        }
        if need.contains("iter_mut") {
            need.insert("__exr_slice_iter_mut");
        }
        if need.contains("chars") {
            need.insert("__exr_str_chars");
        }
    }
    let mut chosen = vec![false; all.len()];
    // (cross-type comparisons of arrays / slices and Vec: `v == [1, 2]`; in a no_std crate too where it uses std
    // (`extern crate std;`, gone from the text by now, and `std::` paths: either's tests, `assert_eq!(buf, mockdata[..n])`)
    // or alloc, whose Vec has them: serde without its `std` feature, `value == self.name.as_bytes()` of a `Vec<u8>`;
    // and a VecDeque's with a Vec, `d == v`, which writes no bracket)
    // Byte string literals also have array type, even with no written brackets.
    if (uses_std || sc.has("alloc::"))
        && (sc.has("==") || sc.has("!=") || sc.has("assert_eq!") || sc.has("assert_ne!"))
        && (sc.has("[") || need.contains("VecDeque")
            || need.contains("Vec") && (sc.has("b\"") || sc.has("br\"") || sc.has("br#")))
    {
        need.insert("__exr_seq_eq");
    }
    // (a formatted panic only for programs that use formatting, as it pulls in String and Vec; a no_std crate's that
    // uses std too: proc-macro2's `panic!("{:?} is not a valid Ident", string)`)
    if uses_std && need.contains("__exr_formatter") {
        need.insert("__exr_panic_fmt");
    }
    // (io's traits, whose impls go by their methods' names too: a program that bounds by `std::io::Write` and writes
    // through it by `write!` alone, or not at all; std::os's extension traits', whose impls a bound alone (`F:
    // FileExt`) names no method of; and the descriptor traits' and ToSocketAddrs', chosen by their methods' names, which
    // a program that only bounds by the trait (`T: AsRawFd`, `A: ToSocketAddrs`) never writes: with the trait, its
    // method. The source's text, searched once, not on each round of the loop below)
    // (each group asked of the text by what its names share first: most programs have none of them)
    if sc.has("io::") {
        for (path, methods) in [("io::Write", &["write", "flush"][..]), ("io::Read", &["read"][..]), ("io::BufRead", &["fill_buf", "consume"][..]), ("io::Seek", &["seek"][..])] {
            if sc.has(path) {
                need.extend(methods.iter().copied());
            }
        }
    }
    if sc.has("Ext") {
        for (tr, methods) in [("FileExt", &["read_at", "write_at"][..]), ("FileTypeExt", &["is_block_device", "is_char_device", "is_fifo", "is_socket"][..]),
            ("ExitStatusExt", &["from_raw", "signal", "core_dumped", "stopped_signal", "continued", "into_raw"][..]), ("JoinHandleExt", &["as_pthread_t", "into_pthread_t"][..]),
            ("OsStringExt", &["from_vec", "into_vec"][..]), ("SocketAddrExt", &["from_abstract_name", "as_abstract_name"][..])]
        {
            if !need.contains(methods[0]) && sc.has(tr) && sc.any(tr, &|src| names_word(src, tr)) {
                need.extend(methods.iter().copied());
            }
        }
    }
    const FD_TRAITS: [(&str, &str); 5] = [("AsRawFd", "as_raw_fd"), ("FromRawFd", "from_raw_fd"), ("IntoRawFd", "into_raw_fd"), ("AsFd", "as_fd"), ("ToSocketAddrs", "to_socket_addrs")];
    let fd_text = sc.has("Fd");
    for (tr, method) in FD_TRAITS {
        if !need.contains(method) && if tr == "ToSocketAddrs" { names_to_socket_addrs } else { fd_text && sc.has(tr) && sc.any(tr, &|src| names_word(src, tr)) } {
            need.insert(method);
        }
    }
    let mut dur_ops = false;
    let mut nonnull_from = false;
    let mut vec_deref = false;
    let mut wrap_ops = false;
    let mut cow_add = false;
    let mut set_ops = false;
    let mut wrap_xor = false;
    let mut nonzero_ops = false;
    let mut nz_conv = false;
    let mut ref_ops = false;
    let mut wrap_bits = false;
    let mut wrap_bit_assign = false;
    let mut ip_ops = false;
    let mut push_auto = false;
    let mut fmt_write = false;
    let mut any_trait = false;
    let mut include_from = op_impls.contains(&"From");
    // An alias to Option can call `Alias::from` even when `Option::from` does not appear verbatim.
    let written_option_from = sc.has("Option") && sc.has("from") && (type_function_path(&mut sc, "Option", "from")
        || user_items.iter().any(|item| {
            let mut idents = item.idents.iter().map(|&(a, b)| &user_src[a as usize..b as usize]);
            matches!(idents.find(|word| matches!(*word, "type" | "use" | "fn" | "struct" | "enum")), Some("type" | "use"))
                && idents.any(|word| word == "Option")
        }));
    // (the fmt traits of `{:b}` / `{:x}` / `{:e}` .. that the program names: the helper codegen calls for each)
    let mut fmt_radix = 0u8;
    let mut as_mut_gate = false;
    // (whether the program writes `thread` / `Layout`: asked once one of the functions below is wanted)
    let mut thread_text: Option<bool> = None;
    let mut read_in_scope: Option<bool> = None;
    // (the text the gates of the prelude's methods of common names look for, below: `Option<`, `IntoIter`, a `&mut
    // str`, `CString`, `Weak`, NonNull's `addr`. Each looked for once)
    let mut member_text: [Option<bool>; 6] = [None; 6];
    let mut env_text: Option<bool> = None;
    let mut layout_text: Option<bool> = None;
    // Whether the program names the Rc accessors or the Rc and Arc copy-on-write method.
    let mut rc_fn_text: [Option<bool>; 3] = [None; 3];
    // Whether a program names an entry kind or refers to its `key` method. These checks run once for a program
    // that uses a map entry. The source index handles common spellings before scanning for unusual whitespace.
    let mut entry_text: [Option<bool>; 2] = [None; 2];
    let mut fmt_text: [Option<bool>; 7] = [None; 7];
    let mut std_debug_text: Vec<(&'static str, bool)> = vec![];
    let mut std_module_text: Vec<(&'static str, bool)> = vec![];
    let mut clone_text: Option<bool> = None;
    let mut dyn_write: Option<bool> = None;
    let mut dyn_read: Option<bool> = None;
    let mut string_from_text: Option<bool> = None;
    let mut string_from_chars: Option<bool> = None;
    let mut cow_text: Option<bool> = None;
    loop {
        let mut changed = false;
        if need.contains("__exr_panic_catch_unwind") && !need.contains("__exr_cleanup_head") {
            need.extend(["__exr_cleanup_head", "__exr_cleanup_restore", "__exr_cleanup_push", "__exr_cleanup_prefix", "__exr_cleanup_slice", "__exr_cleanup_replace", "__exr_cleanup_allocation"]);
            need.extend(FMT_NAMES.iter().copied());
            changed = true;
        }
        // (a VecDeque orders and hashes by its elements, a BTreeMap orders by its entries: the helpers cmp_at and
        // hash_at call for them. A VecDeque, or a LinkedList, which holds one, always takes the comparison glue:
        // without it, a `<` expands cmp_at in place, and that compares a VecDeque's fields, its buffer's address
        // first)
        if need.contains("VecDeque") {
            changed |= need.insert("__exr_cmp");
            changed |= need.insert("__vecdeque_cmp");
            if need.contains("__exr_hash") {
                changed |= need.insert("__vecdeque_hash");
            }
        }
        if need.contains("BTreeMap") && need.contains("__exr_cmp") {
            changed |= need.insert("__btreemap_cmp");
        }
        if !vec_deref && need.contains("Vec")
            && (need.contains("Deref") || need.contains("DerefMut") || sc.has("Deref") || sc.has("DerefMut"))
        {
            vec_deref = true;
            changed = true;
            op_impls.push("Deref");
            need.extend(["Deref", "deref"]);
        }
        if need.contains("Box") && need.contains("Iterator") {
            changed |= need.insert("__boxed_iterator");
        }
        // (a `Box<dyn Write>` written into, or given for a `W: Write`, as a BufWriter's writer: where the source writes
        // the object type, not a `Write` alone, which an enum's variant or fmt's trait may be)
        if need.contains("Box") && need.contains("Write") && !need.contains("__boxed_write")
            && *dyn_write.get_or_insert_with(|| sc.has_text("dyn Write") || sc.has_text("dyn io::Write") || sc.has_text("dyn std::io::Write"))
        {
            changed |= need.insert("__boxed_write");
        }
        // (a `Box<dyn Read>` read from by value, as `take`'s reader or a `R: Read`: where the source writes the object type.
        // Its paths only in a text with an `io::`, which the scan has looked for already)
        if need.contains("Box") && need.contains("Read") && !need.contains("__boxed_read")
            && *dyn_read.get_or_insert_with(|| sc.has_text("dyn Read")
                || sc.has("io::") && (sc.has_text("dyn io::Read") || sc.has_text("dyn std::io::Read")))
        {
            changed |= need.insert("__boxed_read");
        }
        let option_from = need.contains("Option") && (need.contains("into") || need.contains("From") || written_option_from);
        if option_from {
            changed |= need.insert("__option_from");
            changed |= need.insert("from");
        }
        // TryLockError implements From<PoisonError<T>> and can enter need through a try_lock, try_read, or try_write signature.
        // (Waker's `impl<W: Wake> From<Arc<W>>`, whose `from` any other `from` wanted brings)
        if !include_from && (option_from || need.contains("TryLockError") || need.contains("Poll") || need.contains("Waker") && need.contains("from")) {
            include_from = true;
            op_impls.push("From");
            changed = true;
        }
        // (String's From impls beside its inherent `from(&str)` (gated_impl's `__string_from`): for a program that
        // converts into a String by From / into, or from a Cow; in the loop, as String can enter `need` late)
        if !need.contains("__string_from")
            && need.contains("String")
            && (need.contains("into") || need.contains("Cow") || need.contains("__CowStr") || sc.has("From")
                // (or by `?`, `o.ok_or("none")?` in a fn of `Result<_, String>`; not the `?` of a `{:?}`)
                || ["?;", "?)", ")?", "?."].into_iter().any(|q| sc.has(q)) && sc.has("String>")
                || *string_from_text.get_or_insert_with(|| string_from_other_argument(&mut sc))
                || *string_from_chars.get_or_insert_with(|| string_from_of_chars(&mut sc)))
        {
            if !include_from {
                include_from = true;
                op_impls.push("From");
            }
            // (`impl From<__CowStr> for String` brings __CowStr, whose `impl Deref` wants the trait: decided before
            // the loop for a program that names Cow, not for this one)
            if !op_impls.contains(&"Deref") {
                op_impls.push("Deref");
            }
            need.extend(["__string_from", "from"]);
            // (and std's From<&mut str> among them, for a program that may have a `&mut str`)
            if sc.has("mut str") || sc.has("as_mut_str") || *string_from_text.get_or_insert_with(|| string_from_other_argument(&mut sc)) {
                need.insert("__string_from_mut_str");
            }
            changed = true;
        }
        if str_methods && need.contains("String") {
            changed |= need.insert("as_str");
        }
        // (`s.as_ref()` of a String, as `&str`: acg rewrites it to `s.as_str()` (as_ref_rewrite))
        if need.contains("String") && need.contains("as_ref") {
            changed |= need.insert("as_str");
        }
        // (`s.as_mut()` of a String: acg rewrites it to `s.as_mut_str()`. In the loop: String can enter `need` after
        // the rules above, from `fs::` / `env::` / a dyn Error)
        if need.contains("String") && need.contains("get_unchecked") {
            changed |= need.insert("as_str");
        }
        if need.contains("String") && (need.contains("make_ascii_uppercase") || need.contains("make_ascii_lowercase")
            || need.contains("__exr_slice_bound_pair") || need.contains("borrow_mut") || need.contains("get_unchecked_mut"))
        {
            changed |= need.insert("as_mut_str");
        }
        if need.contains("Vec") && need.contains("borrow_mut") {
            changed |= need.insert("as_mut_slice");
        }
        if !as_mut_gate && need.contains("String") && need.contains("as_mut") {
            as_mut_gate = true;
            changed = true;
            need.extend(["as_mut_str", "as_mut_slice"]);
        }
        if !wide_ops && (need.contains("i128") || need.contains("u128")) {
            wide_ops = true;
            changed = true;
            wide(&mut need);
        }
        // (std::fmt::Write, `__FWr`: its impls (`impl __FWr for String`) are chosen by their member's name, and a
        // program that names the trait only in a bound, or calls `write!(w, ..)` on a generic `W`, never names
        // `write_str`. Every impl has it and the trait's defaults call it, so it comes with the trait (#148). In the
        // loop, as the trait can come in through another prelude item too)
        // (`dyn Any` (a panic's payload): the trait, whose one member is type_id, which the name alone would not bring)
        // A generic function making a dyn Error may be instantiated in a different
        // crate from the caller. Keep all slots before Display and Debug stable.
        if need.contains("Error") {
            let before = need.len();
            need.extend(["__err_mark", "description", "source", "__err_type_id"]);
            changed |= need.len() != before;
        }
        // (std::os::unix::fs::FileExt: its defaults, read_exact_at and write_all_at, call the impl's read_at and
        // write_at, which a program calling `FileExt::read_exact_at(file, ..)` never names (jiff's tz database))
        if need.contains("read_exact_at") && need.insert("read_at") {
            changed = true;
        }
        if need.contains("write_all_at") && need.insert("write_at") {
            changed = true;
        }
        // (the descriptor traits' and ToSocketAddrs' impls are chosen by their methods' names, which a program that
        // only bounds by the trait (`T: AsRawFd`, `A: ToSocketAddrs`) never writes: with the trait, its method)
        // (what std's AsRef impls of the prelude's types call (`__std_asref`), as their owners come into `need`)
        if names_as_ref {
            for (ty, method) in [("Iter", "as_slice"), ("IntoIter", "as_slice"), ("__VecDrain", "as_slice"), ("StrDrain", "as_str"),
                ("CString", "as_c_str"), ("Components", "as_path"), ("__PathIter", "as_path"), ("Component", "as_os_str")]
            {
                if need.contains(ty) && need.insert(method) {
                    changed = true;
                }
            }
        }
        // (and with a descriptor trait that comes into `need`, its method)
        for (tr, method) in FD_TRAITS {
            if !need.contains(method) && need.contains(tr) {
                need.insert(method);
                changed = true;
            }
        }
        if !need.contains("__enumerate_back") && need.contains("Enumerate") && enumerate_back {
            changed = true;
            need.insert("__enumerate_back");
        }
        // (a RangeInclusive's `start()` / `end()`, gated_impl's `__rangeincl_bounds`)
        if !need.contains("__rangeincl_bounds") && need.contains("RangeInclusive") && range_bounds {
            changed = true;
            need.insert("__rangeincl_bounds");
        }
        if range_default && need.contains("Range") && need.insert("__range_default") {
            changed = true;
            need.extend(["Default", "default"]);
        }
        // (an option's iterator reversed or asked its length: OptIter's own methods, gated_impl's `__optiter_ext`)
        if !need.contains("__optiter_ext") && need.contains("OptIter") && ["next_back", "rev", "len", "ExactSizeIterator", "DoubleEndedIterator"].iter().any(|n| need.contains(n)) {
            changed = true;
            need.insert("__optiter_ext");
        }
        if !any_trait && need.contains("Any") {
            any_trait = true;
            changed = true;
            need.extend(["type_id", "TypeId"]);
        }
        // (fmt's builders take `&dyn Debug`: with one made, the shim through which a number, a bool or a str given to
        // it is formatted (`debug.entry(&k, &true)`), and the trait. In the loop, as a builder can come in through
        // another prelude item: `unreachable!()`'s panic, in a program that names no Debug)
        if !need.contains("__exr_dyn_debug") && ["DebugStruct", "DebugTuple", "DebugList", "DebugSet", "DebugMap"].iter().any(|n| need.contains(n)) {
            changed = true;
            need.extend(["__exr_dyn_debug", "Debug"]);
        }
        // (std's Pointer: `{:p}` of a type of the program's, and `fmt::Pointer::fmt(&r, f)` of a reference)
        if fmt_radix & 0x40 == 0 && need.contains("Pointer") {
            fmt_radix |= 0x40;
            changed = true;
            need.extend(["__exr_fmt_pointer", "__exr_pointer_fmt", "__exr_fat_pointer_fmt", "__exr_dyn_pointer_fmt", "__exr_fat_words", "__exr_fmt_ptr", "__exr_fmt_fat_ptr", "__exr_fmt_dyn_ptr"]);
        }
        if fmt_radix & 0x3f != 0x3f {
            const RADIX: [(&str, &str); 6] = [
                ("Binary", "__exr_fmt_binary"),
                ("Octal", "__exr_fmt_octal"),
                ("LowerHex", "__exr_fmt_lowerhex"),
                ("UpperHex", "__exr_fmt_upperhex"),
                ("LowerExp", "__exr_fmt_lowerexp"),
                ("UpperExp", "__exr_fmt_upperexp"),
            ];
            for (k, (t, h)) in RADIX.into_iter().enumerate() {
                if fmt_radix & (1 << k) == 0 && need.contains(t) {
                    fmt_radix |= 1 << k;
                    changed = true;
                    need.insert(h);
                }
            }
        }
        if !fmt_write && need.contains("__FWr") {
            fmt_write = true;
            changed = true;
            need.insert("write_str");
        }
        // (the prelude's Duration impls + - * / and += -=; Duration is also chosen as the argument of `thread::sleep`,
        // so this is checked inside the loop)
        // (Wrapping / Saturating's + - * / % and their assignments, with a wrapper, an integer or a reference to one on
        // the right, and Wrapping's shifts and their assignments)
        if !wrap_ops && (need.contains("Wrapping") || need.contains("Saturating")) {
            wrap_ops = true;
            changed = true;
            op_impls.extend(["Add", "Sub", "Mul", "Neg", "Shl", "Shr", "AddAssign", "SubAssign", "MulAssign"]);
            need.extend(["add", "sub", "mul", "neg", "shl", "shr", "add_assign", "sub_assign", "mul_assign"]);
            // (and / % and the shifts' assignments, for a program whose own text names a wrapper and has one of them or
            // names the trait: not for every one whose dependency (serde's Serialize of a Wrapping) brings the wrappers,
            // and that divides its own integers)
            if (sc.has_crate("Wrapping") || sc.has_crate("Saturating"))
                && [" / ", "/=", " % ", "%=", "<<=", ">>=", "Div", "Rem", "ShlAssign", "ShrAssign"].iter().any(|t| sc.has_crate(t))
            {
                op_impls.extend(["Div", "Rem", "DivAssign", "RemAssign", "ShlAssign", "ShrAssign"]);
                need.extend(["__wrap_div", "div", "rem", "div_assign", "rem_assign", "shl_assign", "shr_assign", "__w_div", "__w_rem", "__s_div", "__s_rem", "wrapping_div", "wrapping_rem", "saturating_div"]);
            }
        }
        // (std's `+` / `+=` of a `Cow<str>`, `cow + "x"`, `cow + suffix`, `left + right` of two Cows: Add and AddAssign,
        // for a program whose own text names Cow (or makes one by a `_lossy` conversion) and has a `+`, as the operands'
        // types are not known from the text (`cow + suffix` of a `suffix: &str`). A crate's dependencies' text (serde's
        // names Cow and has `+`s) opens it only by a `+` of a string literal or a reference, as a generic body there
        // may add to a Cow)
        if !cow_add && need.contains("__CowStr")
            && (((sc.has_own("Cow") || sc.has_own("_lossy")) && sc.has_own("+"))
                || ((sc.has("Cow") || sc.has("_lossy")) && ["+ \"", "+= \"", "+ &", "+= &"].iter().any(|op| sc.has(op)))
                // (or a bound that names the trait, `X: AddAssign<&str>` of a `Cow<str>`)
                || (sc.has("Cow") && ["Add", "AddAssign"].iter().any(|w| sc.has(w) && sc.any(w, &|src| names_word(src, w)))))
        {
            cow_add = true;
            changed = true;
            op_impls.extend(["Add", "AddAssign"]);
            need.extend(["__cow_str_add", "add", "add_assign"]);
        }
        // (std's `collect()` of chars into a `Cow<str>` (gated_impl's `__cow_str_from_iter`), for a program that names
        // Cow, not for every one whose String conversions bring the prelude's __CowStr)
        if need.contains("__CowStr") && !need.contains("__cow_str_from_iter") && *cow_text.get_or_insert_with(|| sc.has("Cow")) {
            need.insert("__cow_str_from_iter");
            changed = true;
        }
        // (std's set operators of two borrowed sets, `&a & &b`, `&a | &b`, `&a - &b`, `&a ^ &b`, and of two references,
        // `a | b` with `a: &HashSet<T>`: for a program whose own text names a set (an alias's name too, `FxHashSet`) and
        // has one of the four between two operands, spaced or not (`a|b`), as the operands' types are not known from
        // the text. A crate's dependencies' text (serde's names the sets and has these operators) opens it only by one
        // with a borrow on the right, as a generic body there may take a set's)
        if !set_ops && (need.contains("HashSet") || need.contains("BTreeSet"))
            && (((sc.has_own("HashSet") || sc.has_own("BTreeSet"))
                && ([" & ", " | ", " - ", " ^ ", "& &", "| &", "- &", "^ &"].iter().any(|op| sc.has_own(op))
                    || sc.has_own_unspaced_op(b"&|-^")))
                || ["& &", "| &", "- &", "^ &"].iter().any(|op| sc.has(op)))
        {
            set_ops = true;
            changed = true;
            op_impls.extend(["BitAnd", "BitOr", "Sub", "BitXor"]);
            // (with std's bounds on the keys: Eq and Hash of a HashSet's, Ord of a BTreeSet's)
            need.extend(["__set_ops", "bitand", "bitor", "sub", "bitxor", "Eq", "Hash", "Ord"]);
        }
        // (NonZero's `-` of a signed one and `|` / `|=` with another or an integer, for a program whose own text names
        // NonZero and has one of them or the traits' names)
        if !nonzero_ops && need.contains("NonZero") {
            nonzero_ops = true;
            if sc.has_crate("NonZero") && ["Neg", "BitOr", "-", " | ", "|="].iter().any(|t| sc.has_crate(t)) {
                changed = true;
                op_impls.extend(["Neg", "BitOr", "BitOrAssign"]);
                need.extend(["__nz_ops", "neg", "bitor", "bitor_assign"]);
            }
            // (and an unsigned integer's `/` and `%` by a NonZero and their assignments, `x % n`, `__nz_div`)
            if sc.has_crate("NonZero") && [" / ", " % ", "/=", "%=", "Div", "Rem"].iter().any(|t| sc.has_crate(t)) {
                changed = true;
                op_impls.extend(["Div", "Rem", "DivAssign", "RemAssign"]);
                need.extend(["__nz_div", "div", "rem", "div_assign", "rem_assign"]);
            }
        }
        // (NonZero's conversions from another width and from its integer, gated_impl's `__nz_conv`: for a program that
        // names one, by a bound (`X: From<NonZero<u8>>`, `X: TryFrom<u8>`) or a call (`NonZeroU64::from(n)`,
        // `NonZero::<u8>::try_from(5)`), or whose own text names NonZero and converts by try_into)
        if !nz_conv && need.contains("NonZero") {
            nz_conv = true;
            let named = ["From<NonZero", "From<std::num::NonZero", "From<core::num::NonZero"].iter().any(|t| sc.has(t))
                || sc.has_crate("NonZero") && (sc.has_crate("TryFrom<") || sc.has_crate("try_into"))
                || (sc.has("::from(") || sc.has("::try_from(")) && sc.any("prelude: a NonZero's from call", &nonzero_from_call);
            if named {
                changed = true;
                need.extend(["__nz_conv", "TryFromIntError", "from", "try_from"]);
            }
            // (into a wider one, `n.into()` or a `U::from(n)`: its number, made one again)
            if named || (need.contains("into") || bound_by_from(&mut sc)) && sc.has_crate("NonZero") {
                changed = true;
                need.extend(["get", "new_unchecked"]);
            }
        }
        // (the operators of a borrowed Wrapping, Saturating, NonZero or IP address, gated_impl's `__ref_ops`: for a
        // program whose own text has an operator with a borrowed operand, `w + &x`, `-&n`, `w += &3`)
        if !ref_ops && (need.contains("Wrapping") || need.contains("Saturating") || need.contains("NonZero") || need.contains("Ipv4Addr") || need.contains("Ipv6Addr")) {
            ref_ops = true;
            const REF_OPS: [&str; 22] = ["+ &", "- &", "* &", "/ &", "% &", "& &", "| &", "^ &", "<< &", ">> &", "+= &", "-= &", "*= &", "/= &", "%= &", "&= &", "|= &", "^= &", "<<= &", ">>= &", "-&", "!&"];
            // (or names a borrowed one, whose operators a bound may ask for, `X: Sub<Wrapping<i32>>` of a
            // `&'static std::num::Wrapping<i32>`, or an operator of two parameters `a: &Wrapping<u32>`)
            const REF_TYPES: [&str; 9] = [
                "&'static std::num::", "&'static std::net::Ip", "&Wrapping<", "&Saturating<", "&NonZero<", "&Ipv4Addr", "&Ipv6Addr",
                "&std::num::", "&num::",
            ];
            if REF_OPS.iter().any(|t| sc.has_crate(t)) || REF_TYPES.iter().any(|t| sc.has_crate(t)) {
                changed = true;
                need.insert("__ref_ops");
                // (with the declarations of the traits they are impls of, which the rules for the values' own
                // operators may not have given: `w ^ &x` of a program with no `^` of two values)
                op_impls.extend([
                    "Add", "Sub", "Mul", "Div", "Rem", "BitAnd", "BitOr", "BitXor", "Shl", "Shr", "Neg", "Not", "AddAssign",
                    "SubAssign", "MulAssign", "DivAssign", "RemAssign", "BitAndAssign", "BitOrAssign", "BitXorAssign",
                    "ShlAssign", "ShrAssign",
                ]);
            }
        }
        let wrapper = need.contains("Wrapping") || need.contains("Saturating");
        if !wrap_bits && wrapper {
            wrap_bits = true;
            changed = true;
            op_impls.extend(["BitAnd", "BitOr", "Not", "Div", "Rem", "DivAssign", "RemAssign", "BitAndAssign", "BitOrAssign", "ShlAssign", "ShrAssign"]);
            need.extend(["bitand", "bitor", "not", "div", "rem", "div_assign", "rem_assign", "bitand_assign", "bitor_assign", "shl_assign", "shr_assign"]);
        }
        if !wrap_xor && wrapper && (sc.has("^") || need.contains("BitXor") || need.contains("BitXorAssign") || sc.has("BitXorAssign")) {
            wrap_xor = true;
            changed = true;
            op_impls.extend(["BitXor", "BitXorAssign"]);
            need.extend(["bitxor", "bitxor_assign"]);
        }
        // (an IP address's `&`, `|`, `!` and `&=`, `|=` (a mask), for a program whose own text names an IP address and
        // has one of them or the traits' names (the operands' types are not known from the text): not every one whose
        // dependency (serde's Serialize of an Ipv4Addr) brings them)
        if !ip_ops && (need.contains("Ipv4Addr") || need.contains("Ipv6Addr")) {
            ip_ops = true;
            if (sc.has_crate("Ipv4Addr") || sc.has_crate("Ipv6Addr") || sc.has_crate("IpAddr"))
                && [" & ", " | ", "&=", "|=", "!", "BitAnd", "BitOr", "Not"].iter().any(|t| sc.has_crate(t))
            {
                changed = true;
                op_impls.extend(["BitAnd", "BitOr", "Not", "BitAndAssign", "BitOrAssign"]);
                need.extend(["__ip_ops", "bitand", "bitor", "not", "bitand_assign", "bitor_assign"]);
            }
        }
        // (`w &= m` / `w |= m` of a wrapper, or the traits named)
        if !wrap_bit_assign && wrapper
            && (sc.has("&=") || sc.has("|=") || need.contains("BitAndAssign") || need.contains("BitOrAssign") || sc.has("BitAndAssign") || sc.has("BitOrAssign"))
        {
            wrap_bit_assign = true;
            changed = true;
            op_impls.extend(["BitAndAssign", "BitOrAssign"]);
            need.extend(["bitand_assign", "bitor_assign"]);
        }
        // (Iterator::partition's `__push_auto`, which the code generator makes a Vec's push: `r.partition::<Vec<i32>, _>(..)`
        // in a program that pushes nothing itself)
        if !push_auto && need.contains("__push_auto") {
            push_auto = true;
            changed = true;
            need.insert("push");
        }
        // (NonNull's `impl From<&T>`: the trait's declaration, where NonNull comes only now, by another prelude
        // item's body (VecDeque's `as_slices`), and a `from` is wanted by a third's (a pointer's `{:?}`). It was
        // "cannot find trait `From`")
        if !nonnull_from && need.contains("NonNull") {
            nonnull_from = true;
            if !op_impls.contains(&"From") {
                changed = true;
                op_impls.push("From");
            }
        }
        if !dur_ops && need.contains("Duration") {
            dur_ops = true;
            op_impls.extend(["Add", "Sub", "Mul", "Div", "AddAssign", "SubAssign"]);
            need.extend(["add", "sub", "mul", "div", "add_assign", "sub_assign"]);
            if sc.has("*=") || need.contains("MulAssign") || need.contains("mul_assign") || sc.has("MulAssign") {
                op_impls.push("MulAssign");
                need.insert("mul_assign");
            }
            if sc.has("/=") || need.contains("DivAssign") || need.contains("div_assign") || sc.has("DivAssign") {
                op_impls.push("DivAssign");
                need.insert("div_assign");
            }
        }
        if stable_core && (need.contains("std") || need.contains("core")) {
            need.extend(["spin_loop", "identity", "black_box"]);
        }
        // Most prelude items will never be requested. Test their precomputed
        // bucket first and keep the exact name check for all potential matches.
        // Dependencies selected below can make more names live in this pass.
        let mut buckets = [false; 4096];
        buckets[0] = true;
        for n in &need {
            buckets[crate::prelude_names::name_bucket(n)] = true;
        }
        // (and an impl's member whose owner's bucket is not live (0 for a member of no owner): its owner is not needed
        // (the buckets hold every name `need` does, as the names added below are put in them too), which the owner
        // check below would skip it for. Asked first, without a lookup: most of the members of common names (`fmt`,
        // `from`) belong to types the program does not use)
        for &(index, bucket, owner_bucket) in PRELUDE_NON_HEADER_INDICES {
            let i = index as usize;
            if !buckets[bucket as usize] || !buckets[owner_bucket as usize] || chosen[i] {
                continue;
            }
            let (it, name, core_only) = &all[i];
            // The implicitly selected ExactSizeIterator impls all define `len`. Its default uses
            // Iterator's declaration of `size_hint`, even if the program needs no iterator's override.
            let hint_declaration = adapter_len_only && matches!(it.kind, ItemKind::TraitMember(_))
                && name.as_deref() == Some("size_hint");
            // (most items are wanted only by their name: one lookup decides them before the gates below)
            if !by_more_than_name(i) && !hint_declaration && !name.as_deref().is_some_and(|n| need.contains(n)) {
                continue;
            }
            // (nor is an impl's member whose owner the program does not use, whatever the gates below say: asked next,
            // as many members of common names (`fmt`, `eq`, `default`) belong to types few programs use)
            if let ItemKind::ImplMember(h) = it.kind && owner(h as usize).is_some_and(|o| !need.contains(o)) {
                continue;
            }
            // (nor fmt's builders' methods without a builder made, `f.debug_struct(..)` and the rest: their names are
            // common words (`field`, `entry`, `key`, `value`), and as they take `&dyn Debug`, one taken for a program
            // that formats nothing would want a Debug it does not have (`struct Foo { field: .. }` of tests/ui
            // consts/packed_pattern.rs). DebugTuple's also for DebugList's and DebugSet's, which are made of one)
            if let ItemKind::ImplMember(h) = it.kind
                && let Some(b) = fmt_builder_of(h as usize)
                && !match b {
                    "DebugStruct" => need.contains("debug_struct"),
                    "DebugTuple" => ["debug_tuple", "debug_list", "debug_set"].iter().any(|n| need.contains(n)),
                    "DebugList" => need.contains("debug_list"),
                    "DebugSet" => need.contains("debug_set"),
                    _ => need.contains("debug_map"),
                }
            {
                continue;
            }
            // (std's functions of common names: `thread::current()` / `thread::park()` only with `thread` written,
            // `alloc::alloc(layout)` and the rest, which take a Layout, only with `Layout` written. Here, as the name can
            // come from another prelude item too: HashMap's own `alloc`)
            if matches!(it.kind, ItemKind::Normal) {
                let ok = match name.as_deref() {
                    Some("ChunksExactMut" | "__exr_slice_chunks_exact_mut") => exact_mut_chunks,
                    Some("current" | "park" | "park_timeout") => *thread_text.get_or_insert_with(|| sc.has("thread")),
                    Some("absolute") => user_absolute,
                    // (and the current directory std::path::absolute makes a relative path absolute against)
                    Some("current_dir") if user_absolute => true,
                    // (std::env's, only where `env` can be in scope: its whole path, or a `use` list that brings the
                    // module. `env::current_dir` with neither stays a path to nothing, as rustc's "cannot find module
                    // or crate `env`" (tests/ui macros/builtin-prelude-no-accidents.rs); a Command's `current_dir`
                    // brings neither function)
                    Some("current_dir" | "set_current_dir" | "current_exe" | "home_dir" | "join_paths") => *env_text.get_or_insert_with(|| {
                        sc.has("std::env") || sc.has("std") && sc.has("env") && sc.any("std_env_import", &mentions_std_env)
                    }),
                    Some("alloc" | "alloc_zeroed" | "dealloc" | "realloc" | "handle_alloc_error") => {
                        need.contains("System") || *layout_text.get_or_insert_with(|| sc.has("Layout"))
                    }
                    _ => true,
                };
                if !ok {
                    continue;
                }
            }
            // Iterator's (default) methods only when Iterator is used (the max of `a.max(b)` does not look them up)
            if let ItemKind::TraitMember(h) = it.kind {
                // (RangeBounds' `contains` only for a program that names the trait: a range's own `contains` is
                // inherent, and the trait's is reached through a bound or an import that names it)
                if name.as_deref() == Some("contains") && !sc.has("RangeBounds") && {
                    let hd = &items()[h as usize].0;
                    hd.kind == ItemKind::TraitHeader && hd.idents.iter().any(|&(a, b)| &PRELUDE[a as usize..b as usize] == "RangeBounds")
                } {
                    continue;
                }
                // (io::Read's `chain` only for a program that has Read in scope or names it. Beside another trait's
                // `chain`, a program's own or a dependency's, a `.chain(..)` is told apart by the traits in scope, as by
                // rustc's probe: h2's `(&mut buf).chain(..)` of a Cursor under bytes' Buf alone is Buf::chain, not Read's
                // nor tokio's AsyncReadExt::chain (the buf_chain tests))
                if name.as_deref() == Some("chain") && {
                    let hd = &items()[h as usize].0;
                    hd.kind == ItemKind::TraitHeader
                        && hd.idents.iter().map(|&(a, b)| &PRELUDE[a as usize..b as usize]).skip_while(|&w| w != "trait").nth(1) == Some("Read")
                } && !*read_in_scope.get_or_insert_with(|| {
                    sc.any_pre("io_read_in_scope", &["Read", "io::prelude", "io::*", "prelude::*"], &has_io_read_in_scope)
                }) {
                    continue;
                }
                // (but ExactSizeIterator's own declaration for the ranges' `len`, whose impls are taken alone)
                if !iter_lib && is_iterator_trait(h as usize) && !(range_len && gated_trait(h as usize) == Some("ExactSizeIterator")) {
                    continue;
                }
                // A prelude impl can request its specific trait declaration.
                if !cmp_impl && is_cmp_trait(h as usize)
                    && !(name.as_deref() == Some("eq") && need.contains("PathBuf"))
                    // (NonNull's own PartialOrd / Ord, for its `cmp` / `partial_cmp` called by name)
                    && !(matches!(name.as_deref(), Some("cmp" | "partial_cmp")) && need.contains("NonNull"))
                    && !(name.as_deref() == Some("clone") && need.contains("ManuallyDrop"))
                    // (BuildHasherDefault's Default / Clone / PartialEq impls, std's: a bound of them holds of it)
                    && !(matches!(name.as_deref(), Some("clone" | "default" | "eq")) && need.contains("BuildHasherDefault"))
                    && !(name.as_deref() == Some("default") && (default_exc || need.contains("__range_default")))
                {
                    continue;
                }
                if op_trait_name(h as usize).is_some_and(|n| !op_impls.contains(&n))
                    // A selected prelude impl can add Deref after op_impls is computed.
                    && !(name.as_deref() == Some("deref") && need.contains("Deref"))
                    // CString's Borrow impl can be selected while following dependencies.
                    && !(name.as_deref() == Some("borrow") && need.contains("CString") && need.contains("Borrow"))
                    // (the Error trait for the prelude's own `impl Error for IoError ..`)
                    && !(name.as_deref() == Some("__err_mark") && need.contains("Error"))
                    // (Error methods where the program calls or defines them)
                    && !name.as_deref().is_some_and(|n| matches!(n, "source" | "description" | "__err_type_id") && need.contains("Error") && need.contains(n))
                {
                    continue;
                }
                // (declarations of Hash / Hasher and so on only when the trait's name is needed: not by names like `fn write`)
                if let Some(tn) = gated_trait(h as usize) {
                    // (ExactSizeIterator also for a range's `len` alone)
                    let wanted = need.contains(tn) || (range_len && tn == "ExactSizeIterator");
                    if !wanted
                        || (tn == "Read" && name.as_deref() == Some("bytes") && !need.contains("IoBytes"))
                        || (tn == "Read" && name.as_deref() == Some("take") && !need.contains("__IoTake"))
                    {
                        continue;
                    }
                }
            }
            // (impls such as `impl Read for &[u8]` also only when the trait's name is needed)
            if let ItemKind::ImplMember(h) = it.kind {
                if let Some(tn) = gated_impl(h as usize) {
                    let wanted = need.contains(tn) && (tn != "__more_esi" || need.contains("ExactSizeIterator"))
                        || (tn == "__range_len" && !adapter_len_only && need.contains("ExactSizeIterator"));
                    if !wanted {
                        continue;
                    }
                }
            }
            // Select these associated functions when their names occur in the user's source.
            if let ItemKind::ImplMember(h) = it.kind {
                if let Some(n @ ("get_mut" | "as_ptr" | "make_mut")) = name.as_deref() {
                    if matches!((owner(h as usize), n), (Some("Rc"), _) | (Some("Arc"), "make_mut")) {
                        let k = match n {
                            "get_mut" => 0,
                            "as_ptr" => 1,
                            _ => 2,
                        };
                        if !*rc_fn_text[k].get_or_insert_with(|| sc.has(n)) {
                            continue;
                        }
                        // (make_mut clones the value: codegen calls __exr_clone for it, which the rule before this loop
                        // took only from a `clone` of the program's own)
                        if k == 2 {
                            buckets[crate::prelude_names::name_bucket("__exr_clone")] = true;
                            need.insert("__exr_clone");
                        }
                    }
                }
            }
            // (methods of common names that std's types have and the prelude's own items name for another type (a
            // Vec's `reserve`): only when the program writes the name, #256)
            // (slice::Iter's and iter::Empty's clone: only for a program that writes `Clone`, a bound of an iterator it is
            // given (every program clones something; few clone an Iter))
            // (the header's own words, `impl<T> Iter<T> {`: owner's table is not built for this alone)
            if let (ItemKind::ImplMember(h), Some("clone")) = (it.kind, name.as_deref()) {
                let hdr = &items()[h as usize].0;
                let word = |&(a, b): &(u32, u32)| &PRELUDE[a as usize..b as usize];
                // (`Clone` as a bound, `I: Iterator + Clone` / `T: Clone`: not a derive's)
                if hdr.idents.iter().any(|w| matches!(word(w), "Iter" | "__IterEmpty")) && !hdr.idents.iter().any(|w| word(w) == "for") && !["+ Clone", ": Clone", "Clone +", "clone::Clone"].iter().any(|p| sc.has(p)) {
                    continue;
                }
            }
            // (Option's as_slice / as_mut_slice, a vec::IntoIter's as_mut_slice and a slice IterMut's as_slice, of the
            // names a Vec's have, which no prelude code calls on these: only for a program that writes the name, not
            // for the `as_slice` a Vec's own code takes. Likewise a `&mut str`'s get_mut / split_at_mut (for a program
            // that writes `mut str`, or a String's `leak()` / a `from_utf8_mut` that gives one), iter::Chain's / io's
            // chain's get_ref / get_mut / into_inner: methods of common names (a HashMap's `get_mut`, a slice's
            // `split_at_mut`) that are no reason for these)
            // (and CString's and the Weaks' `into_raw` / `from_raw`: only for a program that names the type. A prelude
            // type's method `into_raw` changes what `f.into_raw()` of a generic `F: UnsafeFutureObj` resolves to
            // (futures-task's LocalFutureObj::new), and every program with a `fmt` takes CString)
            // (and NonNull's `addr`: only for a program that calls a method of that name. Its NonZero takes NonZero's
            // formatting impls, and with them every integer's Binary / Octal / hex / exp impls, and `addr` is a common
            // name for a variable (anyhow's `let addr = ..`))
            if let (ItemKind::ImplMember(h), Some(n @ ("as_slice" | "as_mut_slice" | "get_mut" | "get_ref" | "into_inner" | "split_at_mut" | "split_at_mut_checked" | "into_raw" | "from_raw" | "addr"))) = (it.kind, name.as_deref()) {
                let h = h as usize;
                let skip = match n {
                    "as_slice" | "as_mut_slice"
                        if header_words_are(h, &["impl", "T", "Option", "T"])
                            || (n == "as_mut_slice" && header_words_are(h, &["impl", "T", "IntoIter", "T"]))
                            || (n == "as_slice" && header_words_are(h, &["impl", "T", "IterMut", "T"])) =>
                    {
                        let i = if n == "as_slice" { 0 } else { 1 };
                        !*member_text[i].get_or_insert_with(|| sc.has(n))
                    }
                    "get_mut" | "split_at_mut" | "split_at_mut_checked" if header_words_are(h, &["impl", "str"]) => {
                        !*member_text[2].get_or_insert_with(|| {
                            ["mut str", "as_mut_str", "leak()", "from_utf8_mut", "from_utf8_unchecked_mut"].iter().any(|p| sc.has(p))
                        })
                    }
                    "get_mut" | "get_ref" | "into_inner" if header_words_are(h, &["impl", "A", "B", "Chain", "A", "B"]) => !need.contains("Chain"),
                    "into_raw" | "from_raw" => match owner(h) {
                        // (`CStr` takes in CString, and `c.to_owned().into_raw()` of a CStr; `Rc::downgrade(&rc)` gives
                        // a Weak that the program need not name)
                        Some("CString") => !*member_text[3].get_or_insert_with(|| sc.has("CStr")),
                        Some("__RcWeak" | "__ArcWeak") => !*member_text[4].get_or_insert_with(|| sc.has("Weak") || sc.has("downgrade")),
                        _ => false,
                    },
                    "addr" if owner(h) == Some("NonNull") => !*member_text[5].get_or_insert_with(|| sc.has(".addr(") || sc.has("::addr(")),
                    _ => false,
                };
                if skip {
                    continue;
                }
            }
            if let (ItemKind::ImplMember(h), Some(n @ ("from_raw_parts" | "reserve" | "reserve_exact" | "shrink_to_fit" | "shrink_to" | "set_len"))) = (it.kind, name.as_deref()) {
                let user_only = match n {
                    // (PathBuf's reserve calls its String's)
                    "from_raw_parts" | "reserve" | "reserve_exact" => matches!(owner(h as usize), Some("String" | "PathBuf")),
                    "shrink_to_fit" => matches!(owner(h as usize), Some("String" | "Vec")),
                    _ => owner(h as usize) == Some("Vec"),
                };
                if user_only && !sc.has(n) {
                    continue;
                }
            }
            // (io::Error's `kind`, and with it ErrorKind: only when the program writes `kind`, not when another prelude
            // item does (ParseIntError's), so that a program with io errors does not take the enum for nothing; its
            // `new` / `other` likewise, with `ErrorKind` or `other` written)
            if let (ItemKind::ImplMember(h), Some(n @ ("kind" | "new" | "other"))) = (it.kind, name.as_deref()) {
                if owner(h as usize) == Some("IoError") {
                    if !(if n == "kind" { user_kind } else { user_io_new }) {
                        continue;
                    }
                }
            }
            // (`fmt::format(args)`, `__core_format` (looked up as format): only with it written (FMT_FORMAT), not with
            // every `format!`)
            if name.as_deref() == Some("format") && !need.contains(FMT_FORMAT) {
                continue;
            }
            // (Formatter's `align`, and with it fmt::Alignment: only with `.align()` or `Alignment` written, not with a
            // Layout's `align` another prelude item names)
            if let (ItemKind::ImplMember(h), Some("align")) = (it.kind, name.as_deref()) {
                let fmt_impl = all[h as usize].0.idents.get(1).is_some_and(|&(a, b)| &PRELUDE[a as usize..b as usize] == "Formatter");
                if fmt_impl && !user_align {
                    continue;
                }
            }
            // (and of an impl that names DoubleEndedIterator or ExactSizeIterator, `impl<I: DoubleEndedIterator +
            // ExactSizeIterator> DoubleEndedIterator for Take<I>`, `impl<T> ExactSizeIterator for __IterEmpty<T>`: only
            // where the trait's declaration is taken, above (ExactSizeIterator's for a range's `len` too). Not for a
            // program whose own `next_back` brings the prelude's methods of the name and iterates nothing ("cannot find
            // trait `DoubleEndedIterator`"))
            if !iter_lib && let ItemKind::ImplMember(h) = it.kind
                && let m = iterator_names(h as usize)
                && (m & 2 != 0 || m & 4 != 0 && !range_len)
            {
                continue;
            }
            // The same for the methods of `impl Iterator for X` and the methods that make iterators
            if let ItemKind::ImplMember(h) = it.kind {
                // (not a vec::IntoIter's Debug that its gate wants, `X: Debug` of a `vec::IntoIter<T>`, nor its AsRef
                // (`__std_asref`) or clone, asked of a vec::IntoIter as a bound's `X: AsRef<[T]>` / `X: Clone` is
                // without iterating it)
                if !iter_lib
                    && (is_iterator_trait(h as usize)
                        && !gated_impl(h as usize).is_some_and(|g| matches!(g, "__intoiter_debug" | "__std_asref") && need.contains(g))
                        && !(name.as_deref() == Some("clone") && owner(h as usize).is_none() && *clone_text.get_or_insert_with(|| sc.has("Clone")))
                        || matches!(name.as_deref(), Some("iter" | "iter_mut" | "into_iter" | "chars" | "bytes")))
                {
                    continue;
                }
            }
            // Cross-type array / slice comparisons (like `impl PartialEq<[U]> for [T; N]`) only with comparisons and arrays
            if let ItemKind::ImplMember(h) = it.kind {
                if is_seq_eq_impl(h as usize) {
                    if need.contains("__exr_seq_eq") && owner(h as usize).is_none_or(|o| need.contains(o)) {
                        chosen[i] = true;
                        changed = true;
                        need.extend(it.dependencies.iter().copied().inspect(|n| buckets[crate::prelude_names::name_bucket(n)] = true));
                        if !chosen[h as usize] {
                            chosen[h as usize] = true;
                            need.extend(all[h as usize].0.dependencies.iter().copied().inspect(|n| buckets[crate::prelude_names::name_bucket(n)] = true));
                        }
                    }
                    continue;
                }
            }
            // (the Debug impls of std's iterators, std::io's handles and the like, by std's formats: only for a program
            // that writes the type's std name (std_debug_names), as a bound's `X: Debug` of a `std::iter::Map<I, F>`
            // does, not for every program that maps and formats)
            // (and those Debug impls' helpers, `__DbgTuple`'s and the like (all of them fmt's), only with an impl that uses
            // one. The source is searched for a type's names once, and only for a type the program has: an impl whose
            // owner is not needed is not taken whatever it is named)
            if let ItemKind::ImplMember(h) = it.kind
                && name.as_deref() == Some("fmt")
                && let Some(o) = impl_self_word(h as usize)
            {
                if o.starts_with("__Dbg") && o != "__DbgText" && !need.contains(o) {
                    continue;
                }
                if let Some((modules, words)) = std_debug_names(o)
                    && owner(h as usize).is_none_or(|ow| need.contains(ow))
                    && header_words_have(h as usize, "Debug")
                {
                    let named = match std_debug_text.iter().find(|(owner, _)| *owner == o) {
                        Some(&(_, named)) => named,
                        None => {
                            // (a module's name searched once, `hash_map` of HashMap's iterators; a word that is one of
                            // the prelude's names looked up among those the program writes, another searched)
                            let mut module = |m: &'static str| match std_module_text.iter().find(|(n, _)| *n == m) {
                                Some(&(_, found)) => found,
                                None => {
                                    let found = sc.has(m) && sc.crate_may_have(m);
                                    std_module_text.push((m, found));
                                    found
                                }
                            };
                            // A generic dependency body can format a map projection
                            // directly. Its producing method may be the only name
                            // present, including when monomorphized downstream.
                            let projected = match o {
                                "HmKeys" => written.contains("keys"),
                                "HmValues" => written.contains("values"),
                                "HmValuesMut" => written.contains("values_mut"),
                                "HmIntoKeys" => written.contains("into_keys"),
                                "HmIntoValues" => written.contains("into_values"),
                                "__BtProjection" => written.contains("keys") || written.contains("values"),
                                _ => false,
                            };
                            let named = projected || (modules.is_empty() || modules.iter().any(|m| module(m)))
                                && words.iter().any(|w| {
                                    (if is_lookup_name(w) { written.contains(w) } else { sc.has(w) && sc.any(w, &|src| names_word(src, w)) })
                                        && sc.crate_may_have(w)
                                });
                            std_debug_text.push((o, named));
                            named
                        }
                    };
                    if !named {
                        continue;
                    }
                }
            }
            // Vec / String methods only when the type's name is needed (`push` alone does not look them up).
            // The drop of `impl Drop for Vec<T>` is needed whenever Vec is, even though its name does not appear
            let mut drop_member = false;
            if let ItemKind::ImplMember(h) = it.kind {
                if !exact_mut_chunks && name.as_deref() == Some("chunks_exact_mut") {
                    continue;
                }
                if let Some(o) = owner(h as usize) {
                    if !need.contains(o) || o == "ChunksExactMut" && !exact_mut_chunks {
                        continue;
                    }
                    if o == "RandomState" && name.as_deref() == Some("default") && !random_state_default {
                        continue;
                    }
                    // (the Debug impls of std's cells, locks, handles and channels, and UnsafeCell's Default: only for a
                    // program that names the type (or makes the handle or channel), not for every program whose prelude
                    // holds one, as a transmute's ManuallyDrop or a thread's JoinHandle)
                    if matches!(name.as_deref(), Some("fmt" | "default")) {
                        let (k, words): (usize, &[&str]) = match o {
                            "ManuallyDrop" => (0, &["ManuallyDrop"]),
                            "Mutex" => (1, &["Mutex"]),
                            "OnceLock" => (2, &["OnceLock"]),
                            "OnceCell" => (3, &["OnceCell"]),
                            "UnsafeCell" => (4, &["UnsafeCell"]),
                            "JoinHandle" => (5, &["JoinHandle", "spawn"]),
                            "__Sndr" | "__Rcvr__" => (6, &["channel", "Sender", "Receiver"]),
                            _ => (usize::MAX, &[]),
                        };
                        let fmt_impl = name.as_deref() == Some("fmt") || o == "UnsafeCell";
                        if k != usize::MAX && fmt_impl && !*fmt_text[k].get_or_insert_with(|| words.iter().any(|w| sc.has(w))) {
                            continue;
                        }
                        // (and UnsafeCell's Default only with the trait's declaration, as RefCell's: a crate that names
                        // UnsafeCell and never Default (heapless, regex), or names Default but impls none of the
                        // comparison traits (crossbeam-utils, tokio), has no `trait Default` in its prelude)
                        if o == "UnsafeCell" && name.as_deref() == Some("default")
                            && !(need.contains("Default") && (default_decl || need.contains("__range_default")))
                        {
                            continue;
                        }
                    }
                    // (Rc / Arc's Default impl only with the trait's declaration (rc_default): a `default` other prelude
                    // items name, HashMap's `with_hasher(__exr_default())`, does not bring the trait)
                    if matches!(o, "Rc" | "Arc") && name.as_deref() == Some("default") && !rc_default {
                        continue;
                    }
                    // (the methods of a map entry's two kinds, of names every program has (`get`, `insert`, `remove`,
                    // `key`): only for a program that names a kind, as the match that gives it one does, or asks an
                    // entry its key. `entry(k).or_insert(v)` calls none of them)
                    let kind = matches!(o, "OccupiedEntry" | "VacantEntry" | "__BtOccupiedE" | "__BtVacantE");
                    if kind || (matches!(o, "Entry" | "__BtE") && name.as_deref() == Some("key")) {
                        let named = kind && *entry_text[0].get_or_insert_with(|| sc.has("Occupied") || sc.has("Vacant")
                            // (`map.first_entry()` gives an occupied one without its name)
                            || need.contains("first_entry") || need.contains("last_entry"));
                        if !named && !(name.as_deref() == Some("key") && *entry_text[1].get_or_insert_with(|| {
                            sc.has("key(") || sc.has("key (") || sc.has("::key") || sc.has(":: key")
                                || sc.any_pre("entry_key_use", &["key"], &entry_key_use)
                        })) {
                            continue;
                        }
                    }
                    // (eq too, as `==` does not appear as an identifier)
                    drop_member = name.as_deref() == Some("eq") || is_drop_impl(h as usize);
                }
            }
            // core::cmp::max and the like are usable only with a `core` / `std` identifier (in a path or a use)
            // `drop` is in the Rust prelude, and reflexive `From` function items use identity.
            if *core_only
                && !(need.contains("core") || need.contains("std"))
                && !matches!(name.as_deref(), Some("drop" | "identity"))
            {
                continue;
            }
            // An Error impl's marker keeps the impl available whenever the
            // source needs the trait and the implementing type.
            let err_impl = name.as_deref() == Some("__err_mark")
                && need.contains("Error")
                && match it.kind {
                    ItemKind::ImplMember(h) => owner(h as usize).is_some_and(|ty| need.contains(ty)),
                    ItemKind::TraitMember(_) => true,
                    _ => false,
                };
            // A variant name (Some and so on) needs its enum
            let wanted = err_impl || drop_member || hint_declaration || match name {
                Some(n) => need.contains(*n),
                None => false,
            } || (name.as_deref() == Some("Option")
                && (need.contains("Some") || need.contains("None")))
                || (name.as_deref() == Some("Result")
                    && (need.contains("Ok") || need.contains("Err")))
                || (name.as_deref() == Some(BOX_ALLOC) && need.contains("Box"))
                // String < (sort / max and so on)
                || (name.as_deref() == Some("__exr_str_cmp")
                    && (need.contains("sort") || need.contains("String") || need.contains("max") || need.contains("min")))
                // A range may be used as a value (`(0..n).map(..)`; `let r = 0..1; r.start`, which needs no
                // Iterator: a `..` anywhere counts)
                || (matches!(name.as_deref(), Some("Range") | Some("RangeInclusive"))
                    && (need.contains("Iterator") || sc.has("..")))
                || (matches!(name.as_deref(), Some(BOX_FREE) | Some(DROP_GLUE))
                    && (need.contains("Box") || need.contains("Drop")))
                // Forwarding a consuming object needs a second Box.
                // Keep these shims out of ordinary &dyn Fn programs.
                || (name.as_deref().is_some_and(|n| n.starts_with("__exr_fnptr") || n.starts_with("__exr_fnref"))
                    && need.contains("dyn")
                    && (boxed_once || !name.as_deref().is_some_and(|n| n.starts_with("__exr_fnref_once"))));
            if wanted {
                chosen[i] = true;
                changed = true;
                let declaration_only = adapter_len_only && !need.contains("size_hint")
                    && (hint_declaration || matches!(it.kind, ItemKind::TraitMember(h)
                        if name.as_deref() == Some("len") && gated_trait(h as usize) == Some("ExactSizeIterator")));
                need.extend(it.dependencies.iter().copied().inspect(|n| buckets[crate::prelude_names::name_bucket(n)] = true));
                if declaration_only {
                    need.remove("size_hint");
                }
                if let ItemKind::ImplMember(h) | ItemKind::TraitMember(h) = it.kind {
                    if !chosen[h as usize] {
                        chosen[h as usize] = true;
                        let hit = &all[h as usize].0;
                        need.extend(hit.dependencies.iter().copied().inspect(|n| buckets[crate::prelude_names::name_bucket(n)] = true));
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    let mut out = String::new();
    let mut open_impl = false;
    // (items keep their prelude lines, newline-padded: panic lines never vary, so crates can share machine code)
    let mut cur_line = 1usize;
    // (the items of `out`, as lexer::split would give them: each prelude item's, moved to where `out` has its text,
    // its impl's or trait's header by its index here. `at[i]`: the index here of the prelude's item i)
    let mut picked: Vec<SrcItem> = Vec::new();
    let mut at: Vec<u32> = vec![u32::MAX; all.len()];
    let mut whole = true;
    for (i, (it, _, _)) in all.iter().enumerate() {
        let in_impl = matches!(it.kind, ItemKind::ImplMember(_) | ItemKind::TraitMember(_));
        if open_impl && !in_impl {
            out.push_str("}\n");
            cur_line += 1;
            open_impl = false;
        }
        // An impl's associated type (`type Item = &T;`) always comes with its impl
        // (and a trait's `type Item;`, whenever the trait is: E0191 needs it for `dyn Iterator`)
        let assoc_member = matches!(it.kind, ItemKind::ImplMember(h) | ItemKind::TraitMember(h) if chosen[h as usize])
            && it
                .idents
                .first()
                .is_some_and(|&(a, b)| &PRELUDE[a as usize..b as usize] == "type");
        if !chosen[i] && !assoc_member {
            continue;
        }
        while cur_line < it.line {
            out.push('\n');
            cur_line += 1;
        }
        let text = &PRELUDE[it.start..it.end];
        let start = out.len();
        let kind = match it.kind {
            ItemKind::ImplMember(h) => ItemKind::ImplMember(at[h as usize]),
            ItemKind::TraitMember(h) => ItemKind::TraitMember(at[h as usize]),
            k => k,
        };
        // (a member whose header is not chosen: the text is split, as it was)
        whole &= !matches!(kind, ItemKind::ImplMember(u32::MAX) | ItemKind::TraitMember(u32::MAX));
        let shift = |p: u32| p - it.start as u32 + start as u32;
        at[i] = picked.len() as u32;
        picked.push(SrcItem {
            start,
            end: start + text.len(),
            line: cur_line,
            hash: it.hash,
            def_hash: it.hash,
            shape: None,
            idents: it.idents.iter().map(|&(a, b)| (shift(a), shift(b))).collect(),
            float_literal: false,
            kind,
        });
        out.push_str(text);
        out.push('\n');
        cur_line += crate::newlines::count(text.as_bytes()) + 1;
        if matches!(it.kind, ItemKind::ImplHeader | ItemKind::TraitHeader) {
            open_impl = true;
        }
    }
    if open_impl {
        out.push_str("}\n");
    }
    if va_list {
        out.push_str(include_str!("va_list.rs.in"));
    }
    if custom_allocator && let Some(name) = allocator_static(user_src, user_items) {
        return with_global_allocator(out, name);
    }
    if whole && !va_list && !out.is_empty() {
        cache.items = Some(picked);
    }
    out
}

#[cfg(test)]
#[test]
fn shadowed_defs_take_item_constants_not_pointer_types() {
    let defs = |src: &str| {
        let items = crate::lexer::split(src).unwrap();
        shadowed_defs(src, &items).into_iter().map(str::to_owned).collect::<Vec<_>>()
    };
    assert_eq!(defs("// own\nconst UNIX_EPOCH: u8 = 3;\npub static OS: &str = \"x\";\nfn main() {}\n"), ["UNIX_EPOCH", "OS"]);
    assert_eq!(defs("static mut ARCH: u8 = 0;\n"), ["ARCH"]);
    assert!(defs("use std::ffi::c_void;\nfn f(p: *const c_void, q: &'static Location<'static>) {}\n").is_empty());
    assert!(defs("struct A<const OS: usize, const ARCH: u8>;\n").is_empty());
    assert!(defs("struct S;\nimpl S { const OS: u8 = 1; }\n").is_empty());
    assert_eq!(defs("#[allow(dead_code)]\n/// the arch\npub(crate) const ARCH: u8 = 1;\n"), ["ARCH"]);
    assert!(defs("const fn OS() -> u8 { 1 }\nfn f() { let p: *const u8 = std::ptr::null(); }\n").is_empty());
}

#[cfg(test)]
#[test]
fn only_the_root_crate_can_disable_std() {
    let selects_runtime = |source: &str| {
        let items = crate::lexer::split(source).unwrap();
        select(source, &items).contains("fn __exr_rt_init")
    };
    assert!(selects_runtime("fn main() {}\n#![no_std]\npub fn dependency() {}\n"));
    assert!(!selects_runtime("#![no_std]\nfn main() {}\n"));
    assert!(selects_runtime("fn main() { let no_std = true; }\n"));
}

#[cfg(test)]
#[test]
fn full_ranges_select_the_unit_struct_without_a_type_name() {
    for src in ["fn f() { let r = ..; }", "fn f() { take(/* lower */ .. /* upper */); }", "fn f() { let r = &mut ..; }", "fn f() { let r = &mut (..); }", "#![no_std]\npub fn bare() { let _ = ..; }"] {
        let items = crate::lexer::split(src).unwrap();
        assert!(select(src, &items).contains("struct RangeFull"), "{src}");
    }
    for bounded in ["0..10", "from..", "..end", "..=10"] {
        let src = format!("fn f() {{ let r = {bounded}; }}");
        let items = crate::lexer::split(&src).unwrap();
        assert!(!select(&src, &items).contains("struct RangeFull"), "{bounded}");
    }
    for (expr, name) in [
        ("..end", "RangeTo"), ("..=10", "RangeToInclusive"), ("[..end]", "RangeTo"),
        ("&..end", "RangeTo"), ("&mut ..=end", "RangeToInclusive"),
        ("/* comment */ ..end", "RangeTo"), ("// comment\n ..=end", "RangeToInclusive"),
    ] {
        let src = format!("fn f() {{ let r = {expr}; }}");
        let items = crate::lexer::split(&src).unwrap();
        assert!(select(&src, &items).contains(&format!("struct {name}<")), "{expr}");
    }
    let src = "fn accept(_: impl std::fmt::Debug) {} fn f() { accept(..); }";
    let items = crate::lexer::split(src).unwrap();
    assert!(select(src, &items).contains("impl Debug for RangeFull"));
}

#[cfg(test)]
#[test]
fn optional_collection_helper_follows_the_collection_target() {
    let picked = |src: &str| select(src, &crate::lexer::split(src).unwrap()).contains("struct __ExrOptionValues");
    assert!(!picked("fn f() { let _: Option<&str> = Some(\"s\"); let _: Vec<_> = (0..3).collect(); }"));
    assert!(picked("fn f() { let s = [Some('c')].into_iter().collect::<Option<String>>(); }"));
    assert!(picked("type Maybe<T> = Option<T>; fn f() -> Maybe<String> { [Some('c')].into_iter().collect() }"));
}

#[cfg(test)]
#[test]
fn range_default_selects_its_trait_with_the_impl() {
    let impl_header = "impl<T: Default> Default for Range<T>";
    let ordinary = "fn f() { let values: Vec<_> = (1..3).collect(); }";
    let items = crate::lexer::split(ordinary).unwrap();
    assert!(!select(ordinary, &items).contains(impl_header));

    let using_default = "use std::ops::Range; fn f() -> Range<u32> { Default::default() }";
    let items = crate::lexer::split(using_default).unwrap();
    let prelude = select(using_default, &items);
    assert!(prelude.contains(impl_header));
    assert!(prelude.contains("pub trait Default"));
}

/// std's Default of an `Rc<str>` / `Arc<[T]>` comes only for a program that names an Rc or Arc of a str or a slice, not
/// for every one with an Rc and a derive(Default)
#[cfg(test)]
#[test]
fn rc_default_of_unsized_comes_with_its_types() {
    let picked = |src: &str| select(src, &crate::lexer::split(src).unwrap());
    let ordinary = "use std::rc::Rc; use std::cell::RefCell;\n#[derive(Default)] struct S { n: u8 }\n\
                    fn main() { let s = Rc::new(RefCell::new(S::default())); let d: Rc<u8> = Default::default(); s.borrow_mut().n = *d; }";
    let prelude = picked(ordinary);
    assert!(prelude.contains("impl<T: Default> Default for Rc<T>"));
    assert!(!prelude.contains("impl Default for Rc<str>"));
    for (src, header) in [
        ("use std::rc::Rc; fn main() { let e: Rc<str> = Default::default(); let _ = e.len(); }", "impl Default for Rc<str>"),
        ("use std::sync::Arc; #[derive(Default)] struct N { list: Arc<[u8]> } fn main() { let _ = N::default().list.len(); }",
         "impl<T> Default for Arc<[T]>"),
        ("use std::rc::Rc; fn main() { let e = Rc::<str>::default(); let _ = e.len(); }", "impl Default for Rc<str>"),
    ] {
        assert!(picked(src).contains(header), "{src}");
    }
}

/// Of String's From impls, std's From<&mut str> comes only for a program that may have a `&mut str`; std's
/// FromIterator<char> for a Cow<str> only for one that names Cow, not for every one whose String conversions bring the
/// prelude's Cow
#[cfg(test)]
#[test]
fn string_from_mut_str_and_cow_collect_come_with_their_text() {
    let picked = |src: &str| select(src, &crate::lexer::split(src).unwrap());
    let ordinary = "fn name(n: u8) -> Result<String, String> { if n > 0 { Ok(String::from(\"a\")) } else { Err(\"none\".into()) } }\n\
                    fn main() { let s: String = 'x'.into(); let _ = (name(1), s); }";
    let prelude = picked(ordinary);
    assert!(prelude.contains("impl From<char> for String"));
    assert!(!prelude.contains("impl From<&mut str> for String"));
    assert!(!prelude.contains("impl __FromIter for __CowStr"));
    let mut_str = "fn main() { let mut s = String::from(\"ab\"); let t = String::from(&mut s[..]); let _ = t; }";
    assert!(picked(mut_str).contains("impl From<&mut str> for String"));
    let cow = "use std::borrow::Cow;\nfn main() { let w: Cow<str> = \"abc\".chars().rev().collect(); let _ = w.len(); }";
    assert!(picked(cow).contains("impl __FromIter for __CowStr"));
}

/// String's From impls come for `String::from(c)` of a char variable and `.map(String::from)` of chars, in a program
/// that has chars (`From<char>`, not the inherent `from(&str)`); not for one whose `String::from` takes string literals
#[cfg(test)]
#[test]
fn string_from_of_chars_comes_with_chars() {
    let picked = |src: &str| select(src, &crate::lexer::split(src).unwrap());
    for src in [
        "fn main() { let c: char = 'x'; let s = String::from(c); println!(\"{s}\"); }",
        "fn main() { let v: Vec<String> = \"ab\".chars().map(String::from).collect(); println!(\"{:?}\", v); }",
    ] {
        assert!(picked(src).contains("impl From<char> for String"), "{src}");
    }
    let literal = "fn main() { let s = String::from(\"ab\"); for c in s.chars() { println!(\"{c}\"); } }";
    assert!(!picked(literal).contains("impl From<char> for String"));
}

/// std::os::fd's descriptors and std::net's sockets come with their names, not with a program's own `impl Drop` /
/// `impl Debug` (their impls of the two are members of an owner, build.rs's prelude_impl_owner), nor with a File
#[cfg(test)]
#[test]
fn descriptors_and_sockets_come_only_by_name() {
    let picked = |src: &str| select(src, &crate::lexer::split(src).unwrap());
    let own = "struct G; impl Drop for G { fn drop(&mut self) {} }\n\
               impl std::fmt::Debug for G { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(\"G\") } }\n\
               fn main() { println!(\"{:?}\", G); }";
    let file = "use std::fs::File; use std::os::fd::AsRawFd; fn main() { let f = File::open(\"/dev/null\").unwrap(); println!(\"{}\", f.as_raw_fd()); }";
    for src in [own, file] {
        let out = picked(src);
        for name in ["OwnedFd", "BorrowedFd", "TcpStream", "TcpListener", "UdpSocket"] {
            assert!(!out.contains(&format!("pub struct {name}")), "{name}: {src}");
        }
        assert!(!out.contains("pub trait AsFd") && !out.contains("pub trait ToSocketAddrs"), "{src}");
    }
    let out = picked("use std::net::TcpStream; fn main() { let _ = TcpStream::connect(\"127.0.0.1:1\"); }");
    assert!(out.contains("pub struct TcpStream") && out.contains("pub trait ToSocketAddrs") && out.contains("impl ToSocketAddrs for str"));
    assert!(!out.contains("pub struct UdpSocket") && !out.contains("pub struct OwnedFd"));
    let out = picked("use std::os::fd::OwnedFd; fn f(f: std::fs::File) -> OwnedFd { f.into() }");
    assert!(out.contains("pub struct OwnedFd") && out.contains("impl From<File> for OwnedFd") && !out.contains("pub struct TcpStream"));
}

#[cfg(test)]
mod cstr_literal_tests {
    /// A C string literal starts a token: `"c"` and `abc"` are ordinary strings (examples/shared.rs took the C string
    /// helpers for `Node::new("c", 4)`)
    #[test]
    fn c_string_literal_starts_a_token() {
        assert!(super::has_cstr_literal("let s = c\"hi\";"));
        assert!(super::has_cstr_literal("f(cr\"raw\")"));
        assert!(super::has_cstr_literal("c\"at the start\""));
        assert!(!super::has_cstr_literal("Node::new(\"c\", 4)"));
        assert!(!super::has_cstr_literal("let abc\" = 1;"));
        assert!(!super::has_cstr_literal("let spec\"x\" = 1;"));
    }
}

#[cfg(test)]
mod io_import_tests {
    #[test]
    fn grouped_io_types_select_io_error() {
        for src in [
            "use std::io; pub use io::{Error, Result}; fn f() -> Result<usize> { Ok(1) }",
            "use std::{io ::\n{Result}}; fn f() -> Result<usize> { Ok(1) }",
            "use std::io::{Error}; fn f(e: Error) { drop(e); }",
        ] {
            let items = crate::lexer::split(src).unwrap();
            assert!(super::select(src, &items).contains("pub struct IoError"), "{src}");
        }
    }

    #[test]
    fn formatter_selection_skips_comments_before_the_bang() {
        for (src, expected) in [
            ("fn f() { write /* a /* b */ c */ !(s, \"hi\"); }", true),
            ("fn f() { writeln // line\n !(s); }", true),
            ("fn f() { s.write /* method */ (b\"hi\"); }", false),
        ] {
            let items = crate::lexer::split(src).unwrap();
            assert_eq!(super::select(src, &items).contains("fn __exr_formatter"), expected, "{src}");
        }
    }

    #[test]
    fn grouped_io_error_kind_import_selects_formatter() {
        let src = "use std::io; pub use io::{Error, ErrorKind, Result}; fn f() -> Result<usize> { Ok(1) }";
        let items = crate::lexer::split(src).unwrap();
        assert!(super::select(src, &items).contains("fn __exr_formatter"));
    }
}

#[cfg(test)]
#[test]
fn impl_trait_paths_with_spaced_separators() {
    let src = "impl<T> :: core :: ops :: Index < U0 > for (T,) {}\n\
               impl<T> core::ops::IndexMut<U0> for (T,) {}\n\
               impl<T> Wrapper<T> {}";
    assert_eq!(user_impl_traits(src), ["Index", "IndexMut"]);
}

#[cfg(test)]
#[test]
fn try_lock_selects_from_with_an_inferred_error_type() {
    let src = r#"
        use std::sync::Mutex;
        fn main() {
            let _ = String::from("hello");
            let lock = Mutex::new(1u8);
            assert!(lock.try_lock().is_ok());
        }
    "#;
    let selected = select(src, &crate::lexer::split(src).unwrap());
    assert!(selected.contains("impl<T> From<PoisonError<T>> for TryLockError<T>"));
    assert!(selected.contains("pub trait From {"));
}

#[cfg(test)]
#[test]
fn manually_drop_clone_selects_its_trait() {
    let src = "use std::mem::ManuallyDrop; fn main() { let value = ManuallyDrop::new(1u8); let _ = value.clone(); }";
    let selected = select(src, &crate::lexer::split(src).unwrap());
    assert!(selected.contains("impl<T: Clone> Clone for ManuallyDrop<T>"));
    assert!(selected.contains("pub trait Clone {"));

    let src = "use std::mem::ManuallyDrop; fn main() { let _ = ManuallyDrop::new(1u8); }";
    let selected = select(src, &crate::lexer::split(src).unwrap());
    assert!(!selected.contains("impl<T: Clone> Clone for ManuallyDrop<T>"));
    assert!(!selected.contains("pub trait Clone {"));
}

#[test]
fn create_method_selects_dir_builder_only_with_its_type() {
    let src = "trait Factory { fn create(&self); } fn make(f: impl Factory) { f.create(); }";
    let selected = select(src, &crate::lexer::split(src).unwrap());
    assert!(!selected.contains("impl DirBuilder"));

    let src = "use std::fs::DirBuilder; fn main() { let _ = DirBuilder::new().create(\"dir\"); }";
    let selected = select(src, &crate::lexer::split(src).unwrap());
    assert!(selected.contains("impl DirBuilder"));
    assert!(selected.contains("__exr_create_dir_all_mode"));
}

#[cfg(test)]
mod fmt_write_tests {
    #[test]
    fn select_keeps_fmt_write_for_grouped_imports() {
        for source in [
            "use std::fmt::{write};",
            "use core::fmt::{Arguments, /* comment */ write as render};",
            "fn f() { std::fmt /* comment */ ::write(); }",
        ] {
            let items = crate::lexer::split(source).unwrap();
            assert!(super::select(source, &items).contains("fn __fwr"), "{source}");
        }
    }
}

#[cfg(test)]
#[test]
fn select_keeps_fs_copy_without_a_literal_call() {
    for source in [
        r#"fn f() { std::fs::copy ("a", "b"); }"#,
        "fn f() { let _ = std::fs /* comment */ ::copy::<&str, &str>; }",
        "use std::fs::{File, /* comment */ copy as copy_file};",
        "fn f() { std::fs::r#copy(\"a\", \"b\"); }",
        "fn f() { std::r#fs::copy(\"a\", \"b\"); }",
        "use std::r#fs::{File, /* comment */ r#copy as copy_file};",
    ] {
        let items = crate::lexer::split(source).unwrap();
        assert!(select(source, &items).contains("fn __exr_fs_copy"), "{source}");
    }
}

#[cfg(test)]
#[test]
fn select_keeps_entry_key_across_line_breaks() {
    for source in [
        "use std::collections::BTreeMap; fn f() { let mut m = BTreeMap::new(); let _ = m.entry(1).key\n(); }",
        "use std::collections::{HashMap, hash_map::Entry}; fn f() { let _ = HashMap::<u8, u8>::new(); let _ = Entry::\nkey; }",
    ] {
        let items = crate::lexer::split(source).unwrap();
        assert!(select(source, &items).contains("pub fn key(&self) -> &K"), "{source}");
    }
}

#[cfg(test)]
#[test]
fn select_keeps_standard_helpers_for_raw_identifiers() {
    for (source, helper) in [
        ("fn f() { std::r#future::r#ready(1); }", "__exr_future_ready"),
        ("fn f() { std::future::r#pending::<i32>(); }", "__exr_future_pending"),
        ("type ReadyValue = std::future::r#Ready<i32>;", "__FutReady"),
        ("type PendingValue = std::future::r#Pending<i32>;", "__FutPending"),
        ("fn f() { std::ffi::OsStr::r#from_encoded_bytes_unchecked(b\"x\"); }", "__exr_os_from_bytes"),
    ] {
        let items = crate::lexer::split(source).unwrap();
        assert!(select(source, &items).contains(helper), "{source}");
    }
}

/// std::os::unix::net's sockets come with their names, and its `SocketAddr` is the prelude's own type, apart from
/// std::net's of the name
#[cfg(test)]
#[test]
fn unix_sockets_come_only_by_name() {
    let picked = |src: &str| select(src, &crate::lexer::split(src).unwrap());
    let tcp = "use std::net::{SocketAddr, TcpStream}; fn main() { let a: SocketAddr = \"127.0.0.1:1\".parse().unwrap(); let _ = TcpStream::connect(a); }";
    let out = picked(tcp);
    for name in ["UnixStream", "UnixListener", "UnixDatagram", UNIX_ADDR] {
        assert!(!out.contains(&format!("pub struct {name}")), "{name}");
    }
    assert!(!out.contains("pub trait SocketAddrExt"));
    let out = picked("use std::os::unix::net::UnixStream; fn main() { let _ = UnixStream::pair(); }");
    assert!(out.contains("pub struct UnixStream") && out.contains(&format!("pub struct {UNIX_ADDR}")));
    assert!(!out.contains("pub struct UnixDatagram") && !out.contains("pub struct TcpStream") && !out.contains("pub trait SocketAddrExt"));
    assert_eq!(
        unix_socket_addr("fn f(a: std::os::unix::net::SocketAddr, b: std::net::SocketAddr, c: sys::unix::net::SocketAddr) {}").as_deref(),
        Some(format!("fn f(a: std::os::unix::net::{UNIX_ADDR}, b: std::net::SocketAddr, c: sys::unix::net::SocketAddr) {{}}").as_str())
    );
    assert_eq!(unix_socket_addr("fn f(b: std::net::SocketAddr) {}"), None);
    let path = "std::os::unix /* a /* nested */ comment */ : : net:: // line
SocketAddr";
    assert_eq!(unix_socket_addr(path), Some(path.replace("SocketAddr", UNIX_ADDR)));
    assert_eq!(unix_socket_addr(r#"const S: &str = "std::os::unix::net::SocketAddr";"#), None);
    assert_eq!(unix_socket_addr("use std::os::unix::ffi::OsStrExt; use std::net::SocketAddr;"), None);
    assert_eq!(unix_socket_addr("mod unix {} fn f(b: std::net::SocketAddr) {}"), None);
}

/// `Weak` is rc's or sync's by the path that names it; a program's own `Weak` brings neither
#[cfg(test)]
#[test]
fn weak_pointers_come_by_their_module() {
    let picked = |src: &str| select(src, &crate::lexer::split(src).unwrap());
    let out = picked("use std::rc::{Rc, Weak}; fn main() { let r = Rc::new(1); let w: Weak<i32> = Rc::downgrade(&r); let _ = w.upgrade(); }");
    assert!(out.contains("pub struct __RcWeak<") && !out.contains("pub struct __ArcWeak<"));
    let out = picked("use std::sync::{Arc, Weak}; fn main() { let r = Arc::new(1); let w: Weak<i32> = Arc::downgrade(&r); let _ = w.upgrade(); }");
    assert!(out.contains("pub struct __ArcWeak<") && !out.contains("pub struct __RcWeak<"));
    let out = picked("struct Weak(u8); fn main() { let w = Weak(1); let _ = w.0; }");
    assert!(!out.contains("pub struct __ArcWeak<") && !out.contains("pub struct __RcWeak<"));
    let out = picked("use std::rc::Rc; fn main() { let r = Rc::new(1); let _ = Rc::strong_count(&r); }");
    assert!(!out.contains("pub struct __RcWeak<"));
    for src in ["use std::{cell::Cell, rc::Weak}; fn f(w: Weak<Cell<u8>>) {} fn main() {}", "use std::rc; fn f(w: rc::Weak<u8>) {} fn main() {}"] {
        let out = picked(src);
        assert!(out.contains("pub struct __RcWeak<") && !out.contains("pub struct __ArcWeak<"), "{src}");
    }
}

#[test]
fn selects_boxed_paths_for_standard_paths() {
    let picked = |src: &str| select(src, &crate::lexer::split(src).unwrap());
    let unrelated = picked("struct Path; fn parent(p: Box<Path>) -> Box<Path> { p }");
    assert!(!unrelated.contains("pub struct __BoxPath"));
    assert!(!unrelated.contains("pub trait __PathExt"));

    let aliased = picked("use std::path::Path; type Local = Path; fn f(p: Box<Local>) -> Box<Local> { p }");
    assert!(aliased.contains("pub struct __BoxPath"));

    let inferred = picked("fn f() { let _ = std::env::temp_dir().into_boxed_path(); }");
    assert!(inferred.contains("pub struct __BoxPath"));
}

/// std::process's child types come with what names them, not with every Command
#[cfg(test)]
#[test]
fn process_child_types_come_only_by_use() {
    let picked = |src: &str| select(src, &crate::lexer::split(src).unwrap());
    let out = picked("use std::process::Command; fn main() { let _ = Command::new(\"true\").status(); }");
    assert!(out.contains("pub struct Command"));
    // (`__Stdio` comes with Command's `stdout` / `stderr`, which an Output's fields of those names select)
    for name in ["__Child", "__ChildStdin", "__ChildStdout", "__ChildStderr"] {
        assert!(!out.contains(&format!("pub struct {name} ")), "{name}");
    }
    assert!(!out.contains("fn __core_set_current_dir") && !out.contains("fn __core_current_dir"));
    let out = picked("use std::process::{Command, Stdio}; fn main() { let _ = Command::new(\"true\").stdin(Stdio::null()).status(); }");
    assert!(out.contains("pub struct __Stdio ") && !out.contains("pub struct __Child "));
    let out = picked("use std::process::Command; fn main() { let mut c = Command::new(\"true\").spawn().unwrap(); let _ = c.wait(); }");
    assert!(out.contains("pub struct __Child ") && out.contains("pub struct __ChildStdin "));
    // (a program's own `Child` is no reason for std's)
    let out = picked("struct Child; enum Stdio { A } fn main() { let _ = (Child, Stdio::A); }");
    assert!(!out.contains("pub struct __Child ") && !out.contains("pub struct __Stdio ") && !out.contains("pub struct Command"));
    // (CommandExt's methods come with the trait's name: `cmd.exec()` without it is no method)
    let out = picked("use std::process::Command; fn main() { let _ = Command::new(\"true\").arg(\"a\").exec(); }");
    assert!(!out.contains("pub trait CommandExt") && !out.contains("impl CommandExt for Command") && !out.contains("fn exec("));
    let out = picked("use std::process::Command; use std::os::unix::process::CommandExt; fn main() { let _ = Command::new(\"true\").arg0(\"x\").exec(); }");
    assert!(out.contains("pub trait CommandExt"), "trait");
    assert!(out.contains("impl CommandExt for Command"), "impl");
    assert!(out.contains("fn arg0<") && out.contains("fn exec("), "methods");
    // (std::env's two only where `env` can be in scope)
    let out = picked("fn main() { env::current_dir; }");
    assert!(!out.contains("fn __core_current_dir"));
    let out = picked("use std::process::Command; fn main() { let _ = Command::new(\"true\").current_dir(\"/\").status(); }");
    assert!(!out.contains("fn __core_current_dir") && out.contains("pub fn current_dir<"));
    for src in ["use std::env; fn main() { let _ = env::current_dir(); }", "use std::{fs, env}; fn main() { let _ = env::current_dir(); }", "use std::{ env }; fn main() { let _ = env::current_dir(); }", "use std::{\n    env,\n    fs,\n};\nfn main() { let _ = env::current_dir(); }"] {
        assert!(picked(src).contains("fn __core_current_dir"), "{src}");
    }
    let out = picked("fn main() { let d = std::env::current_dir().unwrap(); std::env::set_current_dir(&d).unwrap(); }");
    assert!(out.contains("fn __core_set_current_dir") && out.contains("fn __core_current_dir") && !out.contains("pub struct __Child "));
    // (std::path::absolute alone brings what its body calls: the current directory and io::Error's `new`)
    for src in [
        "fn main() { let _ = std::path::absolute(\"a\"); }",
        "use std::path::{absolute, Path}; fn main() { let _ = absolute(Path::new(\"a\")); }",
        "use std::path::*; fn main() { let _ = absolute(\"a\"); }",
        "use std::{path::*}; fn main() { let _ = absolute(\"a\"); }",
    ] {
        let out = picked(src);
        assert!(out.contains("fn __core_absolute") && out.contains("fn __core_current_dir"), "{src}");
        // (io::Error's `new` itself: a Command, which Path's methods can bring, has a generic `new` too)
        assert!(out.contains("pub fn new<E: Into<Box<dyn Error + Send + Sync + 'static>>>(kind: ErrorKind, error: E) -> IoError"), "{src}");
    }
    // (but not a program's own `absolute`, a glob of another module's included)
    for src in [
        "fn absolute(x: i32) -> i32 { x } fn main() { let _ = absolute(1); }",
        "use std::fs::*; fn absolute(x: i32) -> i32 { x } fn main() { let _ = absolute(1); }",
    ] {
        let out = picked(src);
        assert!(!out.contains("fn __core_absolute") && !out.contains("fn __core_current_dir"), "{src}");
    }
}

#[cfg(test)]
#[test]
fn selects_debug_of_cells_and_handles_only_for_programs_that_name_them() {
    let picked = |source: &str| select(source, &crate::lexer::split(source).unwrap());
    // (a transmute holds its value in a ManuallyDrop and a program that formats takes `fmt`: neither is a reason for
    // ManuallyDrop's Debug or the cells' helper)
    let out = picked("struct S; impl std::fmt::Display for S { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, \"s\") } }\nfn main() { let x: u32 = unsafe { std::mem::transmute(1i32) }; println!(\"{} {}\", S, x); }");
    assert!(!out.contains("struct __DbgText") && !out.contains("Debug for ManuallyDrop"));
    let out = picked("use std::cell::OnceCell; fn main() { let c: OnceCell<u8> = OnceCell::new(); println!(\"{:?}\", c); }");
    assert!(out.contains("impl<T: Debug> Debug for OnceCell<T>") && out.contains("struct __DbgText"));
    let out = picked("use std::mem::ManuallyDrop; fn main() { println!(\"{:?}\", ManuallyDrop::new(7)); }");
    assert!(out.contains("Debug for ManuallyDrop"));
    let out = picked("fn main() { let (tx, rx) = std::sync::mpsc::channel::<u8>(); println!(\"{:?} {:?}\", tx, rx); }");
    assert!(out.contains("Debug for __Sndr") && out.contains("Debug for __Rcvr__"));
}

#[cfg(test)]
#[test]
fn selects_os_str_from_bytes_only_for_its_callers() {
    for (source, expected) in [
        ("use std::ffi::OsStr; use std::os::unix::ffi::OsStrExt; fn f(b: &[u8]) { OsStr::from_bytes(b); }", true),
        ("use std::os::unix::ffi::OsStrExt; fn f(b: &[u8]) -> &std::path::Path { std::path::Path::new(OsStrExt::from_bytes(b)) }", true),
        ("struct S; impl S { fn from_bytes(b: &[u8]) -> S { S } } fn f(b: &[u8]) { S::from_bytes(b); }", false),
    ] {
        let items = crate::lexer::split(source).unwrap();
        assert_eq!(select(source, &items).contains("fn __exr_os_str_of_bytes"), expected, "{source}");
    }
}

#[cfg(test)]
#[test]
fn selects_utf8_chunks_only_for_its_callers() {
    // (their impls belong to them (build.rs's prelude_impl_owner): not every program that iterates gets them)
    for (source, expected) in [
        ("fn f() { [1u8].iter().next(); }", false),
        ("use std::collections::HashMap; fn f() { let mut m = HashMap::new(); m.insert(1, 2); for x in m.iter() {} }", false),
        (r#"fn f() { for c in b"a\xff".utf8_chunks() { c.valid(); } }"#, true),
    ] {
        let items = crate::lexer::split(source).unwrap();
        let prelude = select(source, &items);
        assert_eq!(prelude.contains("Iterator for Utf8Chunks"), expected, "{source}");
    }
}

#[cfg(test)]
#[test]
fn selects_core_byte_helpers_for_no_std_crates() {
    // (core has `u8::escape_ascii` and `<[u8]>::utf8_chunks`: a `#![no_std]` crate that needs nothing else gets them;
    // their names in a comment or a string are no call)
    for (source, helper, expected) in [
        ("#![no_std]\npub fn f(c: u8) { c.escape_ascii(); }", "fn __exr_u8_escape_ascii", true),
        ("#![no_std]\npub fn f(b: &[u8]) { b.utf8_chunks(); }", "fn __exr_slice_utf8_chunks", true),
        ("#![no_std]\npub fn f(c: u8) { c.r#escape_ascii(); }", "fn __exr_u8_escape_ascii", true),
        ("#![no_std]\npub fn f(b: &[u8]) { b.r#utf8_chunks(); }", "fn __exr_slice_utf8_chunks", true),
        ("#![no_std]\n// c.escape_ascii()\npub fn f() -> &'static str { \"b.utf8_chunks()\" }", "fn __exr_u8_escape_ascii", false),
        ("#![no_std]\n// c.escape_ascii()\npub fn f() -> &'static str { \"b.utf8_chunks()\" }", "fn __exr_slice_utf8_chunks", false),
    ] {
        let items = crate::lexer::split(source).unwrap();
        assert_eq!(select(source, &items).contains(helper), expected, "{source}");
    }
}

#[cfg(test)]
#[test]
fn selects_consuming_forwarders_only_for_boxed_callables() {
    for (source, expected) in [
        ("fn f<F: FnOnce()>(_: F, _: &dyn Fn()) {}", false),
        ("fn f(_: Box<dyn Fn()>) {}", false),
        ("fn f(_: Box<dyn FnOnce()>) {}", true),
    ] {
        let items = crate::lexer::split(source).unwrap();
        let prelude = select(source, &items);
        assert_eq!(prelude.contains("fn __exr_fnref_once0"), expected, "{source}");
    }
}

#[test]
fn selects_split_terminator_only_for_its_callers() {
    for (source, expected) in [
        ("fn f() { [1u8].iter().next(); }", false),
        (r#"fn f() { "aéb".split_terminator('é').next(); }"#, true),
    ] {
        let items = crate::lexer::split(source).unwrap();
        let prelude = select(source, &items);
        assert_eq!(prelude.contains("impl Iterator for SplitTerminator"), expected, "{source}");
    }
}

#[test]
fn selects_str_matches_and_split_terminator_str_only_for_their_callers() {
    // (`matches!` is not `str::matches`; a char or closure separator is not a str's. Nor do their iterators' impls
    // come with every program that iterates: build.rs gives them their type as owner)
    for (source, matches, terminator_str) in [
        ("fn f() -> bool { matches!(1, 1) }", false, false),
        ("fn f() -> usize { [1u8].iter().filter(|x| matches!(x, 1)).count() }", false, false),
        (r#"fn f() -> usize { "a.b".matches('.').count() }"#, true, false),
        (r#"fn f() -> usize { "a::b".matches("::").count() }"#, true, false),
        (r#"fn f() -> usize { "a.b.".split_terminator('.').count() }"#, false, false),
        (r#"fn f() -> usize { "a.b.".split_terminator(|c| c == '.').count() }"#, false, false),
        (r#"fn f() -> usize { "a::b::".split_terminator("::").count() }"#, false, true),
        (r#"fn f(t: &str) -> usize { "a::b::".split_terminator(t).count() }"#, false, true),
        // (a comment before the call's parenthesis)
        (r#"fn f() -> usize { "aba".matches /* a */ ("a").count() }"#, true, false),
        (r#"fn f() -> usize { "aba".matches // a
            ("a").count() }"#, true, false),
    ] {
        let items = crate::lexer::split(source).unwrap();
        let prelude = select(source, &items);
        assert_eq!(prelude.contains("fn __exr_str_matches"), matches, "{source}");
        assert_eq!(prelude.contains("impl Iterator for Matches"), matches, "{source}");
        // (with the version for a char pattern, which keeps it by value)
        assert_eq!(prelude.contains("fn __exr_str_matches_char"), matches, "{source}");
        assert_eq!(prelude.contains("fn __exr_str_split_terminator_str"), terminator_str, "{source}");
        assert_eq!(prelude.contains("impl Iterator for __SplitTerminatorStr"), terminator_str, "{source}");
    }
}

#[test]
fn selects_str_replace_for_two_argument_methods() {
    for (source, expected) in [
        (r#"fn f(t: &str) -> bool { t.replace(",", "").is_empty() }"#, true),
        ("fn f(t: &str, a: &str, b: &str) { t.replace /* gap */ (a, b); }", true),
        ("fn f(t: &mut Option<(i32, i32)>) { t.replace((1, 2), /* trailing */); }", false),
        ("fn f(t: &mut i32) { std::mem::replace(t, 1); }", false),
    ] {
        let items = crate::lexer::split(source).unwrap();
        assert_eq!(select(source, &items).contains("fn __exr_str_replace<"), expected, "{source}");
    }
}

#[test]
fn selects_as_str_for_str_methods_of_strings_the_source_never_names() {
    // (an env::args item is a String the source never names: its str methods are `as_str`'s)
    let source = "fn main() { let a = std::env::args().nth(0).unwrap(); std::process::exit(a.trim().len() as i32); }";
    let items = crate::lexer::split(source).unwrap();
    assert!(select(source, &items).contains("fn as_str"), "{source}");
}

/// Whether the `PathBuf` at `at` of t is iterated by reference close after it, `let p = PathBuf::from(..); for part in
/// &p` (or `(&p).into_iter()`), or (with `bound`, an IntoIterator in the program) is a reference's type: `&PathBuf`,
/// `&'a PathBuf`, `&'static std::path::PathBuf`
fn path_buf_iterated_at(t: &str, at: usize, bound: bool, finders: &[memchr::memmem::Finder; 2]) -> bool {
    let b = t.as_bytes();
    let near = &b[at..(at + 160).min(b.len())];
    if finders.iter().any(|f| f.find(near).is_some()) {
        return true;
    }
    if !bound {
        return false;
    }
    // (the path before the name, `std::path::`, and then a lifetime, `'static `)
    let word = |c: &u8| c.is_ascii_alphanumeric() || *c == b'_';
    let mut i = at;
    while i > 0 && (word(&b[i - 1]) || b[i - 1] == b':') {
        i -= 1;
    }
    let before = b[..i].trim_ascii_end();
    let mut j = before.len();
    while j > 0 && word(&before[j - 1]) {
        j -= 1;
    }
    let before = match before[..j].strip_suffix(b"'") {
        Some(rest) => rest.trim_ascii_end(),
        None => before,
    };
    before.ends_with(b"&")
}

/// Whether std's io::Read is in scope or named: `io::Read` (`use std::io::Read`, `R: std::io::Read`), a `use`
/// of it with others (`use std::io::{self, Read}`) or of io's prelude or all of io. (Not tokio's `io::ReadBuf`)
fn has_io_read_in_scope(src: &str) -> bool {
    let word = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
    let ends_word = |at: usize| !src.as_bytes().get(at).is_some_and(word);
    src.contains("io::prelude")
        || src.contains("io::*")
        || crate::lexer::match_indices_mm(src, "io::Read").any(|(at, n)| ends_word(at + n.len()))
        || crate::lexer::match_indices_mm(src, "io::{").any(|(at, _)| {
            // (`use std::io::{self, Read}`, and `use std::io::{self, prelude::*}`)
            let list = &src[at..at + src[at..].find('}').unwrap_or(src.len() - at)];
            list.contains("prelude::*") || crate::lexer::match_indices_mm(list, "Read").any(|(i, n)| {
                !list.as_bytes()[..i].last().is_some_and(word) && !list.as_bytes().get(i + n.len()).is_some_and(word)
            })
        })
}

/// Whether a `try_into` converts to a String, its statement naming the String (`let s: String = v.try_into()?`,
/// `let r: Result<String, _> = c.try_into()`). (Not zerocopy-derive's `try_into_safe`)
fn has_try_into_string(src: &str) -> bool {
    let word = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
    crate::lexer::match_indices_mm(src, "try_into").any(|(at, n)| {
        if src.as_bytes()[..at].last().is_some_and(word) || src.as_bytes().get(at + n.len()).is_some_and(word) {
            return false;
        }
        // (the statement before it, spaces aside, only when it names a String at all)
        let stmt = &src[src[..at].rfind([';', '{', '}']).map_or(0, |i| i + 1)..at];
        stmt.contains("String") && {
            let stmt: String = stmt.split_whitespace().collect();
            stmt.contains(":String") || stmt.contains("Result<String")
        }
    })
}

/// Whether src writes an array of listed elements as a value (`f([a, b])`, `= [a]`), or a fn that gives an array: not an
/// attribute, a slice's borrow, a macro's brackets or an index
fn has_array_value(src: &str) -> bool {
    let bytes = src.as_bytes();
    src.match_indices('[').any(|(at, _)| {
        let before = src[..at].trim_end();
        if before.ends_with("->") {
            return true;
        }
        if !before.ends_with(['(', ',', '=', '{', ':', ';']) || before.ends_with("==") || before.ends_with("!=") {
            return false;
        }
        // (`let xs = [..];`: only where `xs` is given to something, `f(xs)`)
        if before.ends_with('=') && !binding_is_given_on(src, before) {
            return false;
        }
        // (up to its end: a `;` of its own is a length, of a type or of one element repeated)
        let (mut depth, mut empty) = (0u32, true);
        for &byte in &bytes[at + 1..] {
            match byte {
                b']' if depth == 0 => return !empty,
                b';' if depth == 0 => return false,
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => match depth.checked_sub(1) {
                    Some(outer) => depth = outer,
                    None => return false,
                },
                _ => {}
            }
            empty &= byte.is_ascii_whitespace();
        }
        false
    })
}

/// Whether src names an array type, `type A = [Token; 2];`
fn has_array_alias(src: &str) -> bool {
    src.match_indices("= [").any(|(at, _)| {
        let line = src[..at].rfind(['\n', ';', '{', '}']).map_or(0, |start| start + 1);
        src[line..at].trim_start().trim_start_matches("pub ").starts_with("type ")
    })
}

/// Whether the binding that before ends in (`let xs =`, `const XS: [u8; 2] =`) is given on somewhere in src, `f(xs)`,
/// `f(a, xs.clone())`, `S { xs }`, `let ys = xs;`; true for what is no such binding
fn binding_is_given_on(src: &str, before: &str) -> bool {
    let Some(start) = ["let ", "const ", "static "].iter().filter_map(|word| before.rfind(word).map(|at| at + word.len())).max() else {
        return true;
    };
    let declared = before[start..].trim_start();
    let declared = declared.strip_prefix("mut ").unwrap_or(declared).trim_start();
    let name = &declared[..declared.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(declared.len())];
    // (another statement's `=` between them: `let a = 1; b = [2]`)
    if name.is_empty() || declared[..declared.len() - 1].contains('=') {
        return true;
    }
    src.match_indices(name).any(|(at, _)| {
        let after = src[at + name.len()..].trim_start();
        src[..at].trim_end().ends_with(['(', ',', '=', '{', ':'])
            && (after.starts_with([')', ',', ';', '}']) || after.starts_with(".clone()") || after.starts_with(".map("))
    })
}

/// Whether an array is written as the argument of a `.chain(..)` / `.zip(..)` (x509-cert's `find(s, b).chain([s.len()])`):
/// codegen iterates it by value, as `[..].into_iter()` written, with the owning array iterator
fn has_array_chain_argument(src: &str) -> bool {
    ["chain", "zip"].iter().any(|name| crate::lexer::match_indices_mm(src, name).any(|(at, n)| {
        src[..at].trim_end().ends_with('.')
            && src[at + n.len()..].trim_start().strip_prefix('(').is_some_and(|args| args.trim_start().starts_with('['))
    }))
}

/// Find array literals and declared arrays used as receivers of `into_iter`.
fn has_array_iteration_syntax(src: &str) -> bool {
    // Avoid tokenizing a whole crate just for calls on unrelated collections.
    let mut receivers = Vec::new();
    let could_iterate_array = crate::lexer::match_indices_mm(src, "into_iter").any(|(at, name)| {
        let prefix = src[..at].trim_end();
        let Some(before_dot) = prefix.strip_suffix('.') else {
            return prefix.ends_with("::") && src[at + name.len()..].trim_start()
                .strip_prefix('(').is_some_and(|args| args.trim_start().starts_with('['));
        };
        let receiver = before_dot.trim_end();
        if receiver.ends_with([']', ')']) {
            return true;
        }
        let prefix = receiver.trim_end_matches(|c: char| c == '_' || c.is_alphanumeric());
        let name = &receiver[prefix.len()..];
        if !name.is_empty() && !receivers.contains(&name) {
            receivers.push(name);
        }
        false
    });
    // Scan only opening brackets, so short receiver names do not match the
    // many unrelated identifiers in the source.
    if !could_iterate_array && (receivers.is_empty() || !src.match_indices('[').any(|(at, _)| {
        let Some(declaration) = src[..at].trim_end().strip_suffix(['=', ':']) else {
            return false;
        };
        let prefix = declaration.trim_end();
        let before = prefix.trim_end_matches(|c: char| c == '_' || c.is_alphanumeric());
        receivers.contains(&&prefix[before.len()..])
    })) {
        return false;
    }
    let tokens = crate::lexer::tokenize_shared(src.as_bytes());
    let text: Vec<_> = tokens.iter().map(|&(_, start, end)| &src[start..end]).collect();
    let mut arrays = crate::fxhash::FxSet::default();
    let mut array_return = false;
    for window in text.windows(3) {
        match window {
            [name, "=" | ":", "["] => { arrays.insert(*name); }
            ["-", ">", "["] => array_return = true,
            _ => {}
        }
    }
    for (i, name) in text.iter().enumerate() {
        if *name != "into_iter" || i < 2 {
            continue;
        }
        if text[i - 1] == "." {
            let mut receiver = i - 2;
            while text[receiver] == ")" && receiver > 0 {
                receiver -= 1;
            }
            if arrays.contains(text[receiver]) || text[receiver] == "(" && array_return {
                return true;
            }
            if text[receiver] == "]" {
                let mut depth = 1;
                for at in (0..receiver).rev() {
                    match text[at] {
                        "]" => depth += 1,
                        "[" => depth -= 1,
                        _ => {}
                    }
                    if depth == 0 {
                        if at == 0 || text[at - 1] != "!" {
                            return true;
                        }
                        break;
                    }
                }
            }
        } else if text[i - 2..i] == [":", ":"] && text.get(i + 2) == Some(&"[") {
            return true;
        }
    }
    false
}

/// Whether the crate's own text calls a `from` and has a bound `U: From<T>`: the call may be the parameter's, `U::from(x)`
fn bound_by_from(sc: &mut PreludeScan) -> bool {
    (sc.has_crate(": From<") || sc.has_crate("+ From<")) && sc.has_crate("::from(")
}

/// Whether the text calls a NonZero type's from or try_from by its name, `NonZeroU64::from(n)`, `NonZero::<u8>::try_from(5)`,
/// `NonZero<u32>::from` (in a `<..>::` path)
fn nonzero_from_call(src: &str) -> bool {
    let b = src.as_bytes();
    memchr::memmem::find_iter(b, b"NonZero").any(|at| {
        let mut k = at + "NonZero".len();
        while b.get(k).is_some_and(|c| c.is_ascii_alphanumeric()) {
            k += 1;
        }
        if b[k..].starts_with(b"::<") {
            k += 2;
        }
        if b.get(k) == Some(&b'<') {
            let Some(end) = b[k..].iter().take(16).position(|&c| c == b'>') else { return false };
            k += end + 1;
            if b.get(k) == Some(&b'>') {
                k += 1;
            }
        }
        b[k..].starts_with(b"::from(") || b[k..].starts_with(b"::try_from(")
    })
}

/// Whether the `(` at `at` of the text opens a tuple of two or more of std's collections written as a type or a value,
/// after `: ` / `-> ` / `::<` / `= `: `: (Vec<_>, Vec<_>)`, `-> (String, String)`, `::<(Vec<i32>, HashSet<i32>)>`, `=
/// (Vec::new(), Vec::new())`, the second one a collection or `_` (not serde_json's `-> (String, Value)`, nor a
/// `Vec<(String, String)>`, whose tuple is no collect's)
/// Whether the `: () =` at `at` of text types a let's binding, `let _: () =` / `let mut r : () =`: not a constant's
/// (`const _ : () = { .. }` of serde's derive) or a static's
/// Whether the `::from(` at `at` is a cell's, a lock's or an atomic's, `RefCell::from(` / `AtomicU8::from(`
fn cell_from_at(text: &str, at: usize) -> bool {
    let before = &text[..at];
    let owner = &before[before.trim_end_matches(|c: char| c.is_alphanumeric() || c == '_').len()..];
    owner.starts_with("Atomic") || ["Cell", "Mutex", "RwLock", "OnceLock"].iter().any(|t| owner.ends_with(t))
}

fn unit_let_at(text: &str, at: usize) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let before = text[..at].trim_end();
    let name = before.trim_end_matches(word);
    if name.len() == before.len() {
        return false;
    }
    let before = name.trim_end();
    let before = before.strip_suffix("mut").filter(|b| !b.ends_with(word)).map_or(before, str::trim_end);
    before.strip_suffix("let").is_some_and(|b| !b.ends_with(word))
}

fn tuple_of_collections_at(text: &str, at: usize) -> bool {
    const OF: [&str; 11] = ["Vec", "String", "HashMap", "HashSet", "BTreeMap", "BTreeSet", "VecDeque", "LinkedList", "BinaryHeap", "Cow", "_"];
    let b = text.as_bytes();
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    // (the collection (or `_`) whose name starts at i, as a whole word)
    let collection_at = |i: usize| OF.iter().any(|c| b[i..].starts_with(c.as_bytes()) && b.get(i + c.len()).is_none_or(|&n| !word(n)));
    if !collection_at(at + 1) {
        return false;
    }
    let mut k = at;
    while k > 0 && matches!(b[k - 1], b' ' | b'\t' | b'\n' | b'\r') {
        k -= 1;
    }
    let before = &b[..k];
    let after_type = before.ends_with(b":") && !before.ends_with(b"::") || before.ends_with(b"->") || before.ends_with(b"::<")
        || before.ends_with(b"=") && !before.ends_with(b"==");
    if !after_type {
        return false;
    }
    // (the first one's end: the `,` outside its `<..>` / `(..)`, then the second one's name)
    let mut depth = 0u32;
    for (k, &c) in b.iter().enumerate().skip(at + 1) {
        match c {
            b'<' | b'(' | b'[' => depth += 1,
            b'>' if b[k - 1] == b'-' => {}
            b'>' | b']' => depth = depth.saturating_sub(1),
            b')' if depth == 0 => return false,
            b')' => depth -= 1,
            b',' if depth == 0 => {
                let next = k + 1 + b[k + 1..].iter().take_while(|c| c.is_ascii_whitespace()).count();
                return next < b.len() && collection_at(next);
            }
            b';' | b'{' | b'}' => return false,
            _ => {}
        }
    }
    false
}

/// Whether the text writes `[A; B]` with no call, block or string inside (an array type or a short repeat); a
/// parenthesized part of A, `[(i32, u8); 2]`, is part of it
fn writes_array_len(src: &str) -> bool {
    let mut open = false;
    let mut semi = false;
    let mut depth = 0u32;
    for &c in src.as_bytes() {
        match c {
            b'[' => {
                open = true;
                semi = false;
                depth = 0;
            }
            b'(' if open && !semi => depth += 1,
            b')' if open && depth > 0 => depth -= 1,
            b';' if open && depth == 0 => semi = true,
            b']' => {
                if open && semi {
                    return true;
                }
                open = false;
            }
            // (not a newline: `let a: [\n    (i32, u8); 2\n]`)
            b'(' | b')' | b'.' | b'{' | b'}' | b'"' => open = false,
            _ => {}
        }
    }
    false
}

/// Whether some `.map(` of the text is on a `[..]` (`[1, 2].map(f)`) or on a name the text binds to an array
/// literal (`let a = [1, 2]; a.map(f)`): not an Option's `w.map(f)` or an iterator's `v.iter().map(f)`
fn map_on_array(src: &str) -> bool {
    let b = src.as_bytes();
    let mut seen: Vec<&str> = vec![];
    crate::lexer::match_indices_mm(src, ".map(").any(|(i, _)| {
        if i == 0 {
            return false;
        }
        // Parenthesized arrays and byte strings can also be copied
        // out of a reference to call the inherent array map.
        let mut end = i;
        while end > 0 && b[end - 1] == b')' {
            end -= 1;
        }
        if end > 0 && matches!(b[end - 1], b']' | b'"') {
            return true;
        }
        let st = b[..i].iter().rposition(|c| !(c.is_ascii_alphanumeric() || *c == b'_')).map_or(0, |p| p + 1);
        st < i && !b[st].is_ascii_digit() && bound_to_array(src, &src[st..i], &mut seen)
    })
}

/// Whether some `name = ..` of the text is of an array literal, also in a pointer (`let a = Box::new([1, 2]);`), or of a
/// reference to a name that is (`let r = &a;`). Each name is looked for once: those of seen are bound to none
fn bound_to_array<'a>(src: &'a str, name: &'a str, seen: &mut Vec<&'a str>) -> bool {
    let word = |s: &str| s.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ':')).unwrap_or(s.len());
    let mut names = vec![name];
    while let Some(name) = names.pop() {
        if seen.contains(&name) {
            continue;
        }
        seen.push(name);
        let bound = format!("{name} = ");
        for (at, _) in crate::lexer::match_indices_mm(src, &bound) {
            let value = &src[at + bound.len()..];
            if value.starts_with('[') {
                return true;
            }
            if let Some(target) = value.strip_prefix('&') {
                let target = target.strip_prefix("mut ").unwrap_or(target);
                if word(target) > 0 {
                    names.push(&target[..word(target)]);
                }
            } else if value[..word(value)].ends_with("::new") && value[word(value)..].starts_with("([") {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
#[test]
fn arrays_bound_to_names() {
    for code in ["let a = [1, 2]; a.map(f)", "let a = Box::new([1, 2]); a.map(f)", "let a = std::rc::Rc::new([1]); a.map(f)",
        "let a = [1, 2]; let r = &mut a; r.map(f)", "[1, 2].map(f)"] {
        assert!(map_on_array(code), "{code}");
    }
    for code in ["let a = Some(1); a.map(f)", "let a = Cell::new(1); a.map(f)", "let a = &a; a.map(f)", "let r = &o; let o = Some([1]); r.map(f)"] {
        assert!(!map_on_array(code), "{code}");
    }
    // (each name is looked for once, however many bindings refer to it)
    let shadowed = "fn f() { let a = Some(1); let a = &a; a.map(g); }\n".repeat(400);
    let start = std::time::Instant::now();
    assert!(!map_on_array(&shadowed));
    assert!(start.elapsed().as_secs() < 5);
    // (nor does a long chain of names need a stack)
    let chain: String = (1..3_000).map(|i| format!("let a{i} = &a{};\n", i - 1)).collect();
    assert!(map_on_array(&format!("let a0 = [1];\n{chain}a2999.map(f)")));
    assert!(!map_on_array(&format!("let a0 = Some(1);\n{chain}a2999.map(f)")));
}

#[cfg(test)]
#[test]
fn slice_index_bound_selects_the_trait_and_its_impls() {
    let src = "use std::slice::SliceIndex; struct S<T>(Vec<T>); impl<T, I: SliceIndex<[T]>> std::ops::Index<I> for S<T> { type Output = I::Output; fn index(&self, i: I) -> &I::Output { &self.0[i] } }";
    let selected = select(src, &crate::lexer::split(src).unwrap());
    assert!(selected.contains("pub trait SliceIndex<T: ?Sized> {"));
    assert!(selected.contains("impl<T> SliceIndex<[T]> for usize {"));
    assert!(selected.contains("impl<T> SliceIndex<[T]> for RangeFull {"));
}


#[test]
fn the_stdin_buffer_is_selected_only_for_stdin() {
    let source = "use std::io::Read; fn read<R: Read>(r: &mut R, b: &mut [u8]) { let _ = r.read(b); } fn main() {}";
    let items = crate::lexer::split(source).unwrap();
    assert!(!select(source, &items).contains("struct __ExrStdinBuffer"));
    let source = "use std::io::{self, Read}; fn main() { let _ = io::stdin().read(&mut [0u8; 8]); }";
    let items = crate::lexer::split(source).unwrap();
    assert!(select(source, &items).contains("struct __ExrStdinBuffer"));
}

#[cfg(test)]
mod borrow_gate_tests {
    use super::*;

    #[test]
    fn borrow_impl_skips_nested_block_comments() {
        // (the gate reads past a whole nested comment, not to its first `*/`)
        for (src, want) in [
            ("struct K; impl Borrow /* a /* b */ c */ <u8> for K {}", true),
            ("struct K; impl Borrow /* a /* b */ <c */ for K {}", false),
        ] {
            let mut memo = Default::default();
            let mut sc = PreludeScan::new(src, &[], &mut memo);
            assert_eq!(borrow_impl(&mut sc, src), want, "{src}");
        }
    }
}

/// The owners written before `from_le_bytes` / `from_be_bytes` / `from_ne_bytes` in a path (`u32::from_le_bytes`,
/// `Word :: from_be_bytes`), with the method's name
fn from_bytes_owners(src: &str) -> Vec<(&str, &'static str)> {
    let b = src.as_bytes();
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut out = vec![];
    for m in ["from_le_bytes", "from_be_bytes", "from_ne_bytes"] {
        for (i, _) in crate::lexer::match_indices_mm(src, m) {
            if b.get(i + m.len()).is_some_and(|&c| ident(c)) {
                continue;
            }
            let mut j = i;
            while j > 0 && b[j - 1].is_ascii_whitespace() {
                j -= 1;
            }
            if j < 2 || &b[j - 2..j] != b"::" {
                continue;
            }
            j -= 2;
            while j > 0 && b[j - 1].is_ascii_whitespace() {
                j -= 1;
            }
            let end = j;
            while j > 0 && ident(b[j - 1]) {
                j -= 1;
            }
            if j < end {
                out.push((&src[j..end], m));
            }
        }
    }
    out
}

fn is_prim_num(n: &str) -> bool {
    matches!(n, "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "f32" | "f64")
}


#[cfg(test)]
#[test]
fn char_variables_and_own_flag_consts_skip_character_collection_helpers() {
    assert!(!may_use_char_set_by("fn f(rest: &str, stop: char) { rest.find(stop); }", "find", false));
    assert!(!may_use_char_set_by("fn f(rest: &str, stop : char) { rest . find ( stop ) ; }", "find", false));
    assert!(may_use_char_set_by("fn f(rest: &str, stop: char, g: &[char]) { let stop: &[char] = g; rest.find(stop); }", "find", false));
    assert!(may_use_char_set_by("fn f(rest: &str, stop: &[char]) { rest.find(stop); }", "find", false));
    assert!(!may_use_char_set_by("impl Perm { const Read: Perm = Perm(1); fn r(&self) -> bool { self.contains(Perm::Read) } }", "contains", false));
    assert!(!may_use_char_set_by("impl Perm { const Read : Perm = Perm(1); } fn r(p: Perm) { p.contains(Perm  ::  Read ) }", "contains", false));
    assert!(may_use_char_set_by("const Read: [char; 2] = ['a', 'b']; fn r(s: &str) { s.contains(Perm::Read) }", "contains", false));
    assert!(!may_use_char_set_by("macro_rules! m { ($n:ident, $f:ident) => { self.contains($n::$f) } }", "contains", false));
}

#[cfg(test)]
#[test]
fn shadowed_paths_ignore_comments_literals_and_non_root_aliases() {
    let src = r#"use std::time::{Duration, Instant};
        // std::time::Duration
        let s = "time::Duration";
        let a: time::Duration;
        let b: crate::time::Duration;
        let c: ::std::time::Duration;
        let d: mystd::time::Duration;
    "#;
    let found = shadow_reps(src, &["Duration", "Instant"], &["time"]);
    let fields: Vec<_> = found.iter().map(|(start, end, _)| &src[*start..*end]).collect();
    assert_eq!(fields, ["Duration", "Instant", "time::Duration", "::std::time::Duration"]);
}

#[cfg(test)]
#[test]
fn shadowed_paths_keep_global_aliases_across_dependency_edits() {
    let mut deps = crate::front::DepMemo { on: true, own_lines: 1, ..Default::default() };
    let mut seen = vec![];
    for first in ["use std::time;\n", "use std::time;\nstruct Other;\n", "use std::io;\n", "use std::time;\nmod time {}\n"] {
        let src = format!("fn main() {{}}\n{first}struct Duration;\nfn f(t: time::Duration, u: std::time::Duration) {{}}\n");
        deps.newlines = src.lines().count();
        deps.dependency_ends = vec![deps.newlines - 2, deps.newlines];
        let items = crate::lexer::split(&src).unwrap();
        let names = shadowed_defs_by_part(&src, &items, &mut deps);
        assert_eq!(names, shadowed_defs(&src, &items));
        assert!(names.contains(&"Duration"));
        let expected = std_paths_to_shadowed(&src, &names, &src, &[]);
        let got = std_paths_to_shadowed_in(&src, &names, &src, &[], None, &mut deps);
        assert_eq!(got, expected);
        seen.push(got.unwrap().contains("t: time::Duration"));
    }
    assert_eq!(seen, [false, false, true, true]);
}

#[cfg(test)]
#[test]
fn tiny_core_calls_keep_the_workspace_prelude_layout() {
    let select = |body: &str| {
        let mut src = format!("fn f() {{ let _ = std::mem::size_of::<u32>(); {body} }}\n");
        for i in 0..260 {
            src.push_str(&format!("fn g{i}(x: u32) -> u32 {{ x }}\n"));
        }
        let items = crate::lexer::split(&src).unwrap();
        let mut deps = crate::front::DepMemo { own_lines: 1, newlines: 261, on: true, ..Default::default() };
        select_with_in(&src, &items, &mut SelectCache::default(), Some(&mut deps))
    };
    let before = select("");
    for (name, call) in [
        ("identity", "let _ = std::convert::identity(7u32);"),
        ("spin_loop", "std::hint::spin_loop();"),
        ("black_box", "let _ = core::hint::black_box(2u32);"),
    ] {
        assert!(before.contains(&format!("fn __core_{name}")), "{name}");
        assert_eq!(before, select(call), "{name}");
    }
}

#[test]
fn prelude_scans_reuse_complete_interfaces_and_check_boundaries() {
    let padding = " ".repeat(132 * 1024);
    let mut deps = crate::front::DepMemo {
        on: true, own_lines: 1, newlines: 3, dependency_ends: vec![2, 3], ..Default::default()
    };
    for ty in ["String", "Duration", "String"] {
        let src = format!("fn main() {{}}\n{padding}pub mod a {{ pub fn x() -> Vec<u8> {{ todo!() }} }}\npub mod b {{ pub struct S({ty}); }}{padding}\n");
        let items = crate::lexer::split(&src).unwrap();
        let mut memo = Default::default();
        let mut sc = PreludeScan::new(&src, &items, &mut memo).by_part(Some(&mut deps));
        assert_eq!(sc.part.as_ref().unwrap().chunks.len(), 2);
        assert_eq!(sc.has_text_by_part("} }\npub mod b"), Some(true));
        assert_eq!(sc.has_text_by_part("Vec<u8>"), Some(true));
        assert_eq!(sc.has_text_by_part("Duration"), Some(ty == "Duration"));
        let got = select_with_in(&src, &items, &mut SelectCache::default(), Some(&mut deps));
        assert_eq!(got, select_with_in(&src, &items, &mut SelectCache::default(), None));
    }
    let src = format!("fn main() {{}}\npub mod a {{ {padding}\npub struct S(String); }}{padding}\n");
    let items = crate::lexer::split(&src).unwrap();
    let mut memo = Default::default();
    let sc = PreludeScan::new(&src, &items, &mut memo).by_part(Some(&mut deps));
    assert_eq!(sc.part.as_ref().unwrap().chunks.len(), 1);
}
