//! An edit's expansion from the last one: where a crate's text changed in one place that the expansion copies as it
//! is (a statement in a fn body, a comment, a fn of its own), the new text's expansion is the old expansion with that
//! edit made in it. The whole expansion of a large crate of macros (syn) takes most of a build after such an edit

/// The words and characters the expansion and its passes look for in a text (a macro call or definition, an
/// attribute, a `use` or a `mod`, a builtin macro's name, ...): an edit's text with any of them is expanded with the rest
const ACTIVE: [&str; 23] = [
    "macro", "use", "mod", "pin", "env", "file", "line", "column", "cfg", "stringify", "concat", "include", "test",
    "extern", "crate", "derive", "doc", "module_path", "recursion_limit", "__", "/*", "=>", "'",
];

/// Whether the text has nothing the expansion looks at (ACTIVE, and `!` `#` `$` `\`)
fn inert(t: &str) -> bool {
    !t.bytes().any(|c| matches!(c, b'!' | b'#' | b'$' | b'\\')) && !ACTIVE.iter().any(|w| t.contains(w))
}

fn common_prefix(a: &[u8], b: &[u8]) -> usize {
    let n = a.len().min(b.len());
    let mut i = 0;
    while i + 64 <= n && a[i..i + 64] == b[i..i + 64] {
        i += 64;
    }
    while i < n && a[i] == b[i] {
        i += 1;
    }
    i
}

fn common_suffix(a: &[u8], b: &[u8], max: usize) -> usize {
    let (la, lb) = (a.len(), b.len());
    let mut i = 0;
    while i + 64 <= max && a[la - i - 64..la - i] == b[lb - i - 64..lb - i] {
        i += 64;
    }
    while i < max && a[la - i - 1] == b[lb - i - 1] {
        i += 1;
    }
    i
}

/// Whether the brackets of the tokens balance (none closes one it did not open)
fn balanced(s: &[u8], toks: &[(u8, usize, usize)]) -> bool {
    let mut depth = 0i32;
    for t in toks {
        if t.0 == 1 {
            match s[t.1] {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => {
                    depth -= 1;
                    if depth < 0 {
                        return false;
                    }
                }
                _ => {}
            }
        }
    }
    depth == 0
}

/// The expansion of `new` from `expanded`, `old`'s (the crate's own text's, as the build keeps it), when the two
/// texts differ in a few places the expansion copies as they are: each a few bytes with nothing the expansion looks at
/// (inert), outside every macro call, macro definition and attribute, whose tokens start and end where the text's do
/// (the text before and after is read as the same tokens), and whose surroundings, as far as the nearest `!`, `#` or
/// `$` (where the expansion may have written something else), are once in the old text and once in its expansion, and
/// not in the dependencies' macros (`deps`). With `keep_lines` (a `line!()` the expansion wrote as a number), only
/// edits that keep their number of lines. None otherwise: the text is expanded again
pub fn splice_expansion(old: &str, new: &str, expanded: &str, deps: &str, keep_lines: bool) -> Option<Splice> {
    match splice(old, new, expanded, deps, keep_lines) {
        Ok(out) => Some(out),
        Err(why) => {
            if std::env::var_os("ZUSTC_SPLICE_LOG").is_some() {
                eprintln!("splice: not spliced ({why})");
            }
            None
        }
    }
}

type Tok = (u8, usize, usize);

/// The most places an edit is spliced in, and the most lines its diff takes out and puts in
const MAX_HUNKS: usize = 16;
const MAX_DIFF: usize = 256;

fn splice(old: &str, new: &str, expanded: &str, deps: &str, keep_lines: bool) -> Result<Splice, &'static str> {
    if old == new {
        return Ok(Splice { text: expanded.to_string(), edits: vec![] });
    }
    let hunks = hunks(old.as_bytes(), new.as_bytes())?;
    let mut toks = crate::lexer::tokenize_text(old.as_bytes());
    if let [_] = hunks[..] {
        let (text, edit) = splice_one(old, new, expanded, deps, keep_lines, &mut toks, false)?;
        return Ok(Splice { text, edits: vec![edit] });
    }
    // (one place after another: the text with the places before it made as they are in the new text)
    let mut edits = Vec::with_capacity(hunks.len());
    let (mut cur, mut exp) = (old.to_string(), expanded.to_string());
    for (h, &(oe, ne)) in hunks.iter().enumerate() {
        let last = h + 1 == hunks.len();
        let next = if last { new.to_string() } else { format!("{}{}", &new[..ne], &old[oe..]) };
        let (text, edit) = splice_one(&cur, &next, &exp, deps, keep_lines, &mut toks, !last)?;
        edits.push(edit);
        (cur, exp) = (next, text);
    }
    Ok(Splice { text: exp, edits })
}

/// Where the texts differ, as the ends (in the old text and in the new) of each run of lines a line diff of what lies
/// between their common prefix and suffix changes; the text between two runs is the same in both
fn hunks(o: &[u8], n: &[u8]) -> Result<Vec<(usize, usize)>, &'static str> {
    let p = common_prefix(o, n);
    let s = common_suffix(o, n, o.len().min(n.len()) - p);
    // (whole lines: from the start of the first one that changed to past the last)
    let a = o[..p].iter().rposition(|&c| c == b'\n').map_or(0, |x| x + 1);
    let eo = o[o.len() - s..].iter().position(|&c| c == b'\n').map_or(o.len(), |x| o.len() - s + x + 1);
    let en = n.len() - (o.len() - eo);
    if eo - a <= 4096 && en - a <= 4096 && crate::lexer::count_newlines(&o[a..eo]) <= 1 && crate::lexer::count_newlines(&n[a..en]) <= 1 {
        return Ok(vec![(eo, en)]);
    }
    let lines = |t: &[u8], from: usize, to: usize| {
        let mut starts = vec![from];
        starts.extend(t[from..to].iter().enumerate().filter(|&(_, &c)| c == b'\n').map(|(i, _)| from + i + 1));
        if *starts.last().unwrap() == to && starts.len() > 1 {
            starts.pop();
        }
        starts.push(to);
        starts
    };
    let (lo, ln) = (lines(o, a, eo), lines(n, a, en));
    let (nl, ml) = (lo.len() - 1, ln.len() - 1);
    let eq = |x: usize, y: usize| o[lo[x]..lo[x + 1]] == n[ln[y]..ln[y + 1]];
    // (Myers' diff of the lines: the furthest reaching path on each diagonal, a round for each line out or in)
    let max = MAX_DIFF.min(nl + ml);
    let off = max as isize + 1;
    let mut v = vec![0usize; 2 * max + 3];
    let mut trace: Vec<Vec<usize>> = Vec::new();
    let mut found = None;
    'rounds: for d in 0..=max as isize {
        trace.push(v.clone());
        let mut k = -d;
        while k <= d {
            let i = (k + off) as usize;
            let mut x = if k == -d || k != d && v[i - 1] < v[i + 1] { v[i + 1] } else { v[i - 1] + 1 };
            let mut y = (x as isize - k) as usize;
            while x < nl && y < ml && eq(x, y) {
                x += 1;
                y += 1;
            }
            v[i] = x;
            if x >= nl && y >= ml {
                found = Some(d);
                break 'rounds;
            }
            k += 2;
        }
    }
    let Some(dmax) = found else { return Err("more than one place") };
    let (mut out_lines, mut in_lines) = (vec![false; nl], vec![false; ml]);
    let (mut x, mut y) = (nl, ml);
    for d in (1..=dmax).rev() {
        let v = &trace[d as usize];
        let k = x as isize - y as isize;
        let i = (k + off) as usize;
        let prev_k = if k == -d || k != d && v[i - 1] < v[i + 1] { k + 1 } else { k - 1 };
        let px = v[(prev_k + off) as usize];
        let py = (px as isize - prev_k) as usize;
        while x > px && y > py {
            x -= 1;
            y -= 1;
        }
        if x == px {
            in_lines[py] = true;
        } else {
            out_lines[px] = true;
        }
        (x, y) = (px, py);
    }
    let mut runs = vec![];
    let (mut x, mut y) = (0, 0);
    while x < nl || y < ml {
        if x < nl && y < ml && !out_lines[x] && !in_lines[y] {
            x += 1;
            y += 1;
            continue;
        }
        while x < nl && out_lines[x] || y < ml && in_lines[y] {
            while x < nl && out_lines[x] {
                x += 1;
            }
            while y < ml && in_lines[y] {
                y += 1;
            }
        }
        runs.push((lo[x], ln[y]));
        if runs.len() > MAX_HUNKS {
            return Err("more than one place");
        }
    }
    if runs.is_empty() {
        runs.push((eo, en));
    }
    Ok(runs)
}

/// splice_expansion of texts that differ in one place, with the old text's tokens, which become the new text's when
/// `next` (another place is spliced after it)
fn splice_one(old: &str, new: &str, expanded: &str, deps: &str, keep_lines: bool, tokens: &mut Vec<Tok>, next: bool) -> Result<(String, SpliceEdit), &'static str> {
    let (o, n) = (old.as_bytes(), new.as_bytes());
    let toks = &tokens[..];
    let mut p = common_prefix(o, n);
    let mut s = common_suffix(o, n, o.len().min(n.len()) - p);
    while p > 0 && !(old.is_char_boundary(p) && new.is_char_boundary(p)) {
        p -= 1;
    }
    while s > 0 && !(old.is_char_boundary(o.len() - s) && new.is_char_boundary(n.len() - s)) {
        s -= 1;
    }
    let (mut e0, mut e1) = (o.len() - s, n.len() - s);
    if e0 - p > 4096 || e1 - p > 4096 {
        return Err("more than one place");
    }
    // (an insertion or a removal is as well a few bytes to the left where the bytes before it are its last ones
    // (`// a\n` put before `//! b`, which the prefix takes as `//` and ` a\n//`): the places it can be, from the right)
    let mut places = vec![p];
    if e0 == p || e1 == p {
        let (t, end) = if e0 == p { (n, e1) } else { (o, e0) };
        let mut q = p;
        while q > 0 && p - q < 256 && t[end - (p - q) - 1] == o[q - 1] {
            q -= 1;
            if old.is_char_boundary(q) && new.is_char_boundary(q) {
                places.push(q);
            }
        }
    }
    // (no token goes on across either end of the change, and none of the old text's before it is in a comment that
    // the change could end: no `/` between the last token before it and its start)
    let straddles = |p: usize, e0: usize| {
        let k = toks.partition_point(|t| t.2 <= p);
        let m = toks.partition_point(|t| t.1 < e0);
        k < toks.len() && toks[k].1 < p || m > 0 && toks[m - 1].2 > e0
    };
    let fits = |p: usize, e0: usize| {
        let k = toks.partition_point(|t| t.2 <= p);
        let gap = if k > 0 { toks[k - 1].2 } else { 0 };
        !straddles(p, e0) && !o[gap..p].contains(&b'/')
    };
    // (a column a macro gives (`column!()`, a panic's place) after the change on its line would move: no `!` or `$`
    // token from its end to the end of its line)
    let macro_after = |e0: usize| {
        let eol = o[e0..].iter().position(|&c| c == b'\n').map_or(o.len(), |x| e0 + x);
        let m = toks.partition_point(|t| t.1 < e0);
        toks[m..].iter().take_while(|t| t.1 < eol).any(|t| t.0 == 1 && matches!(o[t.1], b'!' | b'$'))
    };
    if let Some(q) = places.iter().copied().find(|&q| fits(q, e0 - (p - q)) && !macro_after(e0 - (p - q)))
        .or_else(|| places.iter().copied().find(|&q| fits(q, e0 - (p - q))))
    {
        let d = p - q;
        (p, e0, e1) = (q, e0 - d, e1 - d);
    } else {
        // (a change in a token or a comment: the whole token, the line comment from its `//` to its line's end, or
        // all between the tokens around it)
        let k = toks.partition_point(|t| t.2 <= p);
        let gap = if k > 0 { toks[k - 1].2 } else { 0 };
        if k < toks.len() && toks[k].1 < p {
            p = toks[k].1;
        } else if o[gap..p].contains(&b'/') {
            let ls = o[gap..p].iter().rposition(|&c| c == b'\n').map_or(gap, |x| gap + x + 1);
            p = match o[ls..p].windows(2).position(|w| w == b"//") {
                Some(x) if !o[gap..p].windows(2).any(|w| w == b"/*") => ls + x,
                _ => gap,
            };
        }
        let m = toks.partition_point(|t| t.1 < e0);
        let next = toks.get(m).map_or(o.len(), |t| t.1);
        let ls = o[p..e0].iter().rposition(|&c| c == b'\n').map_or(p, |x| p + x + 1);
        let to = if m > 0 && toks[m - 1].2 > e0 {
            toks[m - 1].2
        } else if o[ls..e0].windows(2).any(|w| w == b"//") && !o[p..e0].windows(2).any(|w| w == b"/*") {
            o[e0..next].iter().position(|&c| c == b'\n').map_or(next, |x| e0 + x)
        } else if o[e0..next].contains(&b'/') || o[p..e0].contains(&b'/') {
            next
        } else {
            e0
        };
        (e0, e1) = (to, e1 + (to - e0));
        if straddles(p, e0) {
            return Err("not between tokens");
        }
    }
    // (brackets the change opens or closes: to the bracket that closes or opens each)
    let (mut k, mut m) = (toks.partition_point(|t| t.2 <= p), toks.partition_point(|t| t.1 < e0));
    let bracket = |t: &Tok| if t.0 == 1 { match o[t.1] { b'(' | b'[' | b'{' => 1, b')' | b']' | b'}' => -1, _ => 0 } } else { 0 };
    let mut depth = 0i32;
    let mut low = 0i32;
    for t in &toks[k..m] {
        depth += bracket(t);
        low = low.min(depth);
    }
    let mut need = -low;
    while need > 0 && k > 0 {
        k -= 1;
        need -= bracket(&toks[k]);
    }
    let mut open = depth - low;
    while open > 0 && m < toks.len() {
        open += bracket(&toks[m]);
        m += 1;
    }
    if need > 0 || open > 0 {
        return Err("brackets");
    }
    if k < toks.partition_point(|t| t.2 <= p) {
        p = toks[k].1;
    }
    if m > toks.partition_point(|t| t.1 < e0) {
        let to = toks[m - 1].2;
        (e0, e1) = (to, e1 + (to - e0));
    }
    if e0 - p > 4096 || e1 - p > 4096 {
        return Err("more than one place");
    }
    if !inert(&old[p..e0]) || !inert(&new[p..e1]) {
        return Err("not inert");
    }
    if keep_lines && crate::lexer::count_newlines(&o[p..e0]) != crate::lexer::count_newlines(&n[p..e1]) {
        return Err("lines moved");
    }
    if !balanced(o, &toks[k..m]) {
        return Err("brackets");
    }
    if macro_after(e0) {
        return Err("a macro after it on its line");
    }
    // (not inside a macro call's arguments, a macro's definition or an attribute: what encloses the change)
    let mut open: Vec<usize> = vec![];
    for (j, t) in toks[..k].iter().enumerate() {
        if t.0 == 1 {
            match o[t.1] {
                b'(' | b'[' | b'{' => open.push(j),
                b')' | b']' | b'}' => {
                    open.pop();
                }
                _ => {}
            }
        }
    }
    let tk = |i: usize| &o[toks[i].1..toks[i].2];
    if open.iter().any(|&j| (1..=3).any(|d| j >= d && matches!(tk(j - d), b"!" | b"#" | b"$" | b"macro_rules" | b"macro"))) {
        return Err("in a macro or an attribute");
    }
    // (the new text read from the token before the change to a few tokens past it: the same tokens before and after,
    // and between them only the change's own, which balance)
    let ws = if k > 0 { toks[k - 1].1 } else { p };
    let tail = toks[m..].iter().take(8).last().map_or(o.len(), |t| t.2);
    let new_end = e1 + (tail - e0);
    let nt = crate::lexer::tokenize(&n[ws..new_end]);
    let before = usize::from(k > 0);
    let after = toks[m..].iter().take(8).count();
    if nt.len() < before + after {
        return Err("tokens");
    }
    if k > 0 && (nt[0].0, nt[0].1 + ws, nt[0].2 + ws) != toks[k - 1] {
        return Err("tokens");
    }
    let shift = |t: (u8, usize, usize)| (t.0, t.1 + ws - e1 + e0, t.2 + ws - e1 + e0);
    let mid = &nt[before..nt.len() - after];
    if nt[nt.len() - after..].iter().zip(&toks[m..]).any(|(&a, &b)| a.1 + ws < e1 || shift(a) != b)
        || mid.iter().any(|t| t.1 + ws < p || t.2 + ws > e1)
        || !balanced(&n[ws..new_end], mid)
    {
        return Err("tokens");
    }
    // Where the expansion has the old text's: its surroundings, from past the last macro call, attribute or `$` before
    // it (`!` / `#` / `$` and the brackets after them) to the path of the first one after it, within 1 KiB
    let active = |i: usize| toks[i].0 == 1 && toks[i].2 == toks[i].1 + 1 && matches!(o[toks[i].1], b'!' | b'#' | b'$');
    let opens = |i: usize| toks[i].0 == 1 && matches!(o[toks[i].1], b'(' | b'[' | b'{');
    let mut lo = p.saturating_sub(1024);
    while !old.is_char_boundary(lo) {
        lo += 1;
    }
    let mut l = lo;
    if let Some(j) = (0..k).rev().take_while(|&j| toks[j].1 >= lo).find(|&j| active(j)) {
        // (`!(..)`, `![..]`, `! name {..}`, `#[..]`, `#![..]`: to the bracket that closes the first one after it)
        let end = match (j + 1..(j + 3).min(k)).find(|&g| opens(g)) {
            Some(g) => {
                let mut depth = 0i32;
                let mut c = g;
                while c < k {
                    if toks[c].0 == 1 {
                        match o[toks[c].1] {
                            b'(' | b'[' | b'{' => depth += 1,
                            b')' | b']' | b'}' => depth -= 1,
                            _ => {}
                        }
                    }
                    if depth == 0 {
                        break;
                    }
                    c += 1;
                }
                if c >= k {
                    return Err("in a macro call");
                }
                c
            }
            None => j,
        };
        // (and the `;` an item's call ends with, which its expansion takes)
        let end = if end + 1 < k && toks[end + 1].0 == 1 && o[toks[end + 1].1] == b';' { end + 1 } else { end };
        l = l.max(toks[end].2);
    }
    let mut hi = (e0 + 1024).min(o.len());
    while !old.is_char_boundary(hi) {
        hi -= 1;
    }
    let mut r = hi;
    if let Some(mut j) = (m..toks.len()).take_while(|&j| toks[j].1 < hi).find(|&j| active(j)) {
        // (a call's path before its `!`: `a::b!(..)`)
        while j > m && (toks[j - 1].0 == 0 || toks[j - 1].0 == 1 && o[toks[j - 1].1] == b':') {
            j -= 1;
        }
        r = r.min(toks[j].1);
    }
    if l > p || r < e0 || (p - l) + (r - e0) < 32 {
        return Err("no surroundings");
    }
    let ctx = &old[l..r];
    let first = ctx.chars().next().map_or(1, char::len_utf8);
    let Some(at) = expanded.find(ctx) else { return Err("not in the expansion") };
    if expanded[at + first..].contains(ctx) || old.find(ctx) != Some(l) || old[l + first..].contains(ctx) || deps.contains(ctx) {
        return Err("surroundings not once");
    }
    let mut out = String::with_capacity(expanded.len() + e1 - e0);
    let start = at + (p - l);
    out.push_str(&expanded[..start]);
    out.push_str(&new[p..e1]);
    out.push_str(&expanded[at + (e0 - l)..]);
    // (the text the edit's is written as: a byte of the surroundings beside it)
    let like = if p > l { start - 1 } else { start + (e0 - p) };
    let lines = crate::lexer::count_newlines(&n[p..e1]) as i64 - crate::lexer::count_newlines(&o[p..e0]) as i64;
    let line = 1 + crate::lexer::count_newlines(&o[..e0]) as u32;
    if next {
        // (the new text's tokens: the change's, and the old ones after it moved)
        let mid: Vec<Tok> = mid.iter().map(|t| (t.0, t.1 + ws, t.2 + ws)).collect();
        let tail: Vec<Tok> = tokens[m..].iter().map(|t| (t.0, t.1 + e1 - e0, t.2 + e1 - e0)).collect();
        tokens.truncate(k);
        tokens.extend(mid);
        tokens.extend(tail);
    }
    Ok((out, SpliceEdit { at: start, old_len: e0 - p, new_len: e1 - p, like, line, lines }))
}

/// A spliced expansion (splice_expansion): the text, and the edits made in the old expansion to give it, one after
/// another
pub struct Splice {
    pub text: String,
    pub edits: Vec<SpliceEdit>,
}

/// An edit of a spliced expansion: `old_len` bytes of the expansion before it at `at` are `new_len` bytes, written as
/// the byte at `like` of that expansion is; the lines of the text before it past `line` (1-based) moved by `lines`
pub struct SpliceEdit {
    pub at: usize,
    pub old_len: usize,
    pub new_len: usize,
    pub like: usize,
    pub line: u32,
    pub lines: i64,
}

#[cfg(test)]
mod tests {
    use super::splice_expansion;

    const OLD: &str = "pub mod c {\n    m!(a);\n    pub fn f() -> u32 {\n        let x = 1;\n        x + 1\n    }\n    fn g() {}\n}\n";
    const EXP: &str = "pub mod c {\n    fn a() {}\n    pub fn f() -> u32 {\n        let x = 1;\n        x + 1\n    }\n    fn g() {}\n}\n";

    fn edit(at: &str, add: &str) -> String {
        let k = OLD.find(at).unwrap() + at.len();
        format!("{}{add}{}", &OLD[..k], &OLD[k..])
    }

    #[test]
    fn splices_a_statement_in_a_body() {
        let new = edit("let x = 1;\n", "        let _ = core::hint::black_box(7u32);\n");
        let got = splice_expansion(OLD, &new, EXP, "", false).unwrap().text;
        let k = EXP.find("let x = 1;\n").unwrap() + "let x = 1;\n".len();
        assert_eq!(got, format!("{}        let _ = core::hint::black_box(7u32);\n{}", &EXP[..k], &EXP[k..]));
    }

    #[test]
    fn keeps_out_what_the_expansion_reads() {
        for add in ["        n!();\n", "        #[cfg(x)] let y = 2;\n", "        use m;\n", "        /* ", "        \"", "        {\n",
            "        let s = \"macro_rules\";\n", "        let a__mh = 1;\n"]
        {
            let new = edit("let x = 1;\n", add);
            assert!(splice_expansion(OLD, &new, EXP, "", false).is_none(), "{add:?}");
        }
        // (inside a macro call's arguments)
        let new = edit("m!(a", "b");
        assert!(splice_expansion(OLD, &new, EXP, "", false).is_none());
        // (a token that grows into the one after it)
        let new = edit("let x", "y");
        assert!(splice_expansion(OLD, &new, EXP, "", false).is_none());
    }

    #[test]
    fn comments_and_fns_of_their_own() {
        let new = edit("fn g() {}\n", "    // a comment\n    pub fn added() -> u32 {\n        7\n    }\n");
        let got = splice_expansion(OLD, &new, EXP, "", false).unwrap().text;
        let k = EXP.find("fn g() {}\n").unwrap() + "fn g() {}\n".len();
        assert_eq!(got, format!("{}    // a comment\n    pub fn added() -> u32 {{\n        7\n    }}\n{}", &EXP[..k], &EXP[k..]));
    }

    /// The old expansion with `from` (once in it) made `to`, for each pair in turn
    fn made(text: &str, edits: &[(&str, &str)]) -> String {
        let mut out = text.to_string();
        for (from, to) in edits {
            assert_eq!(out.matches(from).count(), 1, "{from:?}");
            out = out.replacen(from, to, 1);
        }
        out
    }

    #[test]
    fn in_a_few_places_and_in_tokens() {
        let edits = [("let x = 1;", "let x = 12;"), ("fn g() {}", "fn g(_a: u32) {}")];
        let new = made(OLD, &edits);
        assert_eq!(splice_expansion(OLD, &new, EXP, "", false).unwrap().text, made(EXP, &edits));
        // (a fn of its own, and then its name and its value: a change from in its name to in its body)
        let old = format!("{OLD}\n/// Added.\npub fn added_7() -> u32 {{\n    7\n}}\n");
        let exp = format!("{EXP}\n/// Added.\npub fn added_7() -> u32 {{\n    7\n}}\n");
        let new = old.replace("added_7() -> u32 {\n    7", "added_8() -> u32 {\n    8");
        let got = splice_expansion(&old, &new, &exp, "", false).unwrap();
        assert_eq!(got.text, exp.replace("added_7() -> u32 {\n    7", "added_8() -> u32 {\n    8"));
        // (and a comment's text)
        let old = format!("{OLD}// edit 7\nfn h() {{}}\n");
        let exp = format!("{EXP}// edit 7\nfn h() {{}}\n");
        assert_eq!(splice_expansion(&old, &old.replace("edit 7", "edit 8"), &exp, "", false).unwrap().text, exp.replace("edit 7", "edit 8"));
        // (after doc comments, which are attributes)
        let old = format!("{OLD}//! Docs.\n// edit 7\nfn h() {{}}\n");
        let exp = format!("{EXP}//! Docs.\n// edit 7\nfn h() {{}}\n");
        assert_eq!(splice_expansion(&old, &old.replace("edit 7", "edit 8"), &exp, "", false).unwrap().text, exp.replace("edit 7", "edit 8"));
        // (not where one of the places is in a macro call)
        let new = made(OLD, &[("let x = 1;", "let x = 12;"), ("m!(a)", "m!(ab)")]);
        assert!(splice_expansion(OLD, &new, EXP, "", false).is_none());
    }

    #[test]
    fn not_where_the_surroundings_repeat() {
        // (a macro that gives a copy of the fn after it: the fn's text is twice in the expansion)
        let old = "m!();\nfn f() {\n    let x = 1;\n    x\n}\n";
        let expanded = "\nfn f() {\n    let x = 1;\n    x\n}\n\nfn f() {\n    let x = 1;\n    x\n}\n";
        let new = "m!();\nfn f() {\n    let x = 1;\n    let y = 2;\n    x\n}\n";
        assert!(splice_expansion(old, new, expanded, "", false).is_none());
        // (once: spliced)
        let expanded = "fn h() {}\nfn f() {\n    let x = 1;\n    x\n}\n";
        assert_eq!(splice_expansion(old, new, expanded, "", false).unwrap().text, "fn h() {}\nfn f() {\n    let x = 1;\n    let y = 2;\n    x\n}\n");
    }
}
