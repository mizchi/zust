//! Rewrites tuple variants / tuple structs used as values (`.map(Some)` / `.map(Ty::Struct)` / `.map(Wrapper)`)
//! into closures (`|a0| Some(a0)`). As closures, type inference and lifting treat them the same as hand-written ones.
//! Constructors whose addresses are taken share a single generated function instead.
//! The rewriting is done within the same line and does not change the line numbers after it.
//! It depends on no external crates (only the lexer's tokenizing), so zustc itself can compile it too.

/// Address shims are inserted after module flattening. Mark them so a
/// workspace library can keep them local even when its code is exported.
const SHIM_PREFIX: &str = "fn /*zust:ctor*/ ";

pub fn is_address_shim(item: &str) -> bool {
    item.strip_prefix(SHIM_PREFIX).is_some_and(|name| name.starts_with("__zust_ctor_"))
}

/// Plain named fields of a monomorphic tuple constructor. Skip field
/// attributes and visibility, keeping the type itself for the shim.
fn constructor_params(src: &[u8], tokens: &[(u8, usize, usize)]) -> Option<Vec<String>> {
    let mut args = vec![];
    let mut tokens = tokens.iter().map(|&(_, a, b)| &src[a..b]).peekable();
    while tokens.peek().is_some() {
        while tokens.peek() == Some(&b"#".as_slice()) {
            tokens.next();
            if tokens.next()? != b"[" { return None; }
            let mut depth = 1;
            while depth > 0 {
                match tokens.next()? { b"[" => depth += 1, b"]" => depth -= 1, _ => {} }
            }
        }
        if tokens.peek() == Some(&b"pub".as_slice()) { tokens.next(); }
        let name = std::str::from_utf8(tokens.next()?).ok()?;
        if !name.starts_with(char::is_alphabetic) || name == "Self" { return None; }
        args.push(name.to_owned());
        if tokens.peek().is_some() && tokens.next()? != b"," { return None; }
    }
    Some(args)
}

/// Element counts of tuple variants / tuple structs read from definitions: (enum name (empty for a struct), name, element count)
fn arities(s: &[u8], toks: &[(u8, usize, usize)], defs: &mut Vec<(usize, usize)>, fields: &mut Vec<Option<(usize, usize)>>) -> Vec<(String, String, usize)> {
    let tok = |k: usize| -> &[u8] { &s[toks[k].1..toks[k].2] };
    let is_sym = |k: usize, c: u8| k < toks.len() && toks[k].0 == 1 && toks[k].2 == toks[k].1 + 1 && s[toks[k].1] == c;
    let name = |k: usize| String::from_utf8_lossy(tok(k)).into_owned();
    // The number of top-level comma-separated elements inside the brackets (k is the opening one) and the position of the closing bracket
    let count = |k: usize| -> (usize, usize) {
        let mut d = 0i32;
        let mut n = 0usize;
        let mut any = false;
        let mut j = k;
        while j < toks.len() {
            if is_sym(j, b'(') || is_sym(j, b'[') || is_sym(j, b'{') || is_sym(j, b'<') {
                d += 1;
                if d > 1 {
                    any = true;
                }
            } else if is_sym(j, b')') || is_sym(j, b']') || is_sym(j, b'}') || (is_sym(j, b'>') && !(j >= 1 && is_sym(j - 1, b'-'))) {
                d -= 1;
                if d == 0 {
                    return (if any { n + 1 } else { n }, j);
                }
            } else if d == 1 && is_sym(j, b',') {
                if any {
                    n += 1;
                }
                any = false;
            } else if d >= 1 {
                any = true;
            }
            j += 1;
        }
        (n, j)
    };
    let mut out = vec![];
    let mut k = 0;
    while k + 1 < toks.len() {
        if toks[k].0 == 0 && toks[k + 1].0 == 0 && matches!(tok(k), b"enum" | b"struct") {
            let kw = tok(k);
            let mut j = k + 2;
            if is_sym(j, b'<') {
                j = count(j).1 + 1;
            }
            if kw == b"struct".as_slice() {
                if is_sym(j, b'(') {
                    let (n, close) = count(j);
                    fields.push((j == k + 2).then_some((j, close)));
                    out.push((String::new(), name(k + 1), n));
                    defs.push((j, close));
                }
                k = j;
                continue;
            }
            // (past the braces of const arguments, `enum E<T> where T: Tr<{ 5 }>, { A(T) }`)
            j = declaration_end(j, s, toks);
            if j >= toks.len() || !is_sym(j, b'{') {
                k = j;
                continue;
            }
            let end = count(j).1;
            defs.push((j, end));
            // `V ( .. )` directly inside the braces
            let mut m = j + 1;
            let mut d = 0i32;
            while m < end {
                if is_sym(m, b'(') || is_sym(m, b'[') || is_sym(m, b'{') {
                    if d == 0 && is_sym(m, b'(') && m >= 1 && toks[m - 1].0 == 0 {
                        let (n, close) = count(m);
                        fields.push((j == k + 2).then_some((m, close)));
                        out.push((name(k + 1), name(m - 1), n));
                        m = close + 1;
                        continue;
                    }
                    d += 1;
                } else if is_sym(m, b')') || is_sym(m, b']') || is_sym(m, b'}') {
                    d -= 1;
                }
                m += 1;
            }
            k = end;
            continue;
        }
        k += 1;
    }
    out
}

/// The rewritten source (None if there is nothing to rewrite)
/// The built-in methods of numbers and chars that take nothing but self (rewritten as closures where named as values)
/// `str`'s methods of no other parameter, as values (`.map(str::trim)`): see PRIM_UNARY
const STR_UNARY: &[&str] = &[
    "len", "is_empty", "trim", "trim_start", "trim_end", "to_uppercase", "to_lowercase", "to_ascii_uppercase",
    "to_ascii_lowercase", "as_bytes", "is_ascii", "chars", "bytes", "lines", "char_indices", "split_whitespace",
    "into_string", "into_boxed_str",
];

/// A slice's methods of `&mut self` and of no other parameter, as values (`.map(<[u8]>::as_mut_ptr)`): closures of a
/// `&mut [T]`
const SLICE_MUT_UNARY: &[&str] = &["as_mut_ptr", "iter_mut"];

/// std's OsStr's methods of str's names and of no other parameter, as values (`.map(OsStr::to_os_string)`): see
/// STR_UNARY (its others, `to_str`, are the prelude's fns)
const OS_STR_UNARY: &[&str] = &["len", "is_empty", "to_os_string", "to_owned", "is_ascii", "to_ascii_lowercase", "to_ascii_uppercase"];

const PRIM_UNARY: &[&str] = &[
    "is_ascii_digit", "is_ascii_alphabetic", "is_ascii_alphanumeric", "is_ascii_uppercase", "is_ascii_lowercase",
    "is_ascii_whitespace", "is_ascii_hexdigit", "is_ascii_punctuation", "is_ascii_graphic", "is_ascii_control", "is_ascii",
    "to_ascii_uppercase", "to_ascii_lowercase", "count_ones", "count_zeros", "leading_zeros", "trailing_zeros",
    "leading_ones", "trailing_ones", "is_power_of_two", "next_power_of_two", "checked_next_power_of_two", "swap_bytes", "reverse_bits", "to_be", "to_le",
    "signum", "is_positive", "is_negative", "abs", "unsigned_abs", "wrapping_neg", "wrapping_abs", "checked_neg",
    "checked_abs", "saturating_neg", "saturating_abs", "to_le_bytes", "to_be_bytes", "to_ne_bytes", "isqrt", "ilog2",
    "ilog10", "sqrt", "floor", "ceil", "round", "trunc", "fract", "is_nan", "is_finite", "is_infinite", "exp", "ln",
    "log10", "log2", "sin", "cos", "tan", "to_bits", "recip", "is_sign_negative", "is_sign_positive", "round_ties_even",
    "cbrt", "exp2", "asin", "acos", "atan", "sinh", "cosh", "tanh", "to_degrees", "to_radians",
];

/// A number's built-in methods of one more parameter, and of two (`f64::mul_add` as a `fn(f64, f64, f64) -> f64`,
/// pxfm), as values: see PRIM_UNARY
const PRIM_BINARY: &[&str] = &[
    "min", "max", "powf", "powi", "pow", "atan2", "hypot", "copysign", "wrapping_add", "wrapping_sub", "wrapping_mul",
    "saturating_add", "saturating_sub", "saturating_mul", "rem_euclid", "div_euclid", "rotate_left", "rotate_right",
];
const PRIM_TERNARY: &[&str] = &["mul_add", "clamp"];

/// The closure an operator trait's method (`Add::add`), Deref's or DerefMut's is as a value
fn op_trait_method(tr: &[u8], m: Option<&[u8]>) -> Option<&'static str> {
    Some(match (tr, m?) {
        (b"Add", b"add") => "|__fv, __fw| __fv + __fw",
        (b"Sub", b"sub") => "|__fv, __fw| __fv - __fw",
        (b"Mul", b"mul") => "|__fv, __fw| __fv * __fw",
        (b"Div", b"div") => "|__fv, __fw| __fv / __fw",
        (b"Rem", b"rem") => "|__fv, __fw| __fv % __fw",
        (b"BitAnd", b"bitand") => "|__fv, __fw| __fv & __fw",
        (b"BitOr", b"bitor") => "|__fv, __fw| __fv | __fw",
        (b"BitXor", b"bitxor") => "|__fv, __fw| __fv ^ __fw",
        (b"Shl", b"shl") => "|__fv, __fw| __fv << __fw",
        (b"Shr", b"shr") => "|__fv, __fw| __fv >> __fw",
        (b"Neg", b"neg") => "|__fv| -__fv",
        (b"Not", b"not") => "|__fv| !__fv",
        (b"Deref", b"deref") => "|__fv| &**__fv",
        (b"DerefMut", b"deref_mut") => "|__fv| &mut **__fv",
        _ => return None,
    })
}

/// A tuple constructor is a const function item. Keep a direct call through
/// a single-use immutable binding or a transparent temporary as a constructor
/// call, before the general value rewrite would turn the item into a closure.
#[cold]
fn const_ctor_calls(
    src: &str, toks: &[(u8, usize, usize)], start: usize, arity: &dyn Fn(&str, &str) -> Option<usize>,
    skip: &mut [bool], edits: &mut Vec<(usize, usize, String)>,
) {
    let word = |i: usize| toks.get(i).map_or("", |&(_, a, b)| &src[a..b]);
    if !matches!(word(start + 1), "fn" | "{") && word(start + 2) != ":" { return; }
    if word(start + 1) != "fn" && word(start + 1) != "{" && (start + 3..toks.len())
        .take_while(|&j| !matches!(word(j), ";" | "{" | "}")).all(|j| word(j) != "=")
    { return; }
    let open = declaration_end(start + 1, src.as_bytes(), toks);
    if word(open) != "{" || word(open + 1) != "let" { return; }
    let mut i = open + 1;
    while word(i) == "let" && toks.get(i + 1).is_some_and(|t| t.0 == 0) && word(i + 2) == "=" {
        let from = i + 3;
        let (path, close): (_, &[&str]) = match word(from) {
            "{" => (from + 1, &["}"]),
            "(" if word(from + 1) == "*" && word(from + 2) == "&" => (from + 3, &[")"]),
            "[" => (from + 1, &["]", "[", "0", "]"]),
            _ => (from, &[]),
        };
        let mut last = path;
        while word(last + 1) == ":" && word(last + 2) == ":" { last += 3; }
        let name = word(last);
        let ctor = match last - path {
            0 => matches!(name, "Some" | "Ok" | "Err") || arity("", name).is_some(),
            3 => arity(word(path), name).is_some() || matches!((word(path), name),
                ("Option", "Some") | ("Result", "Ok" | "Err") | ("panic", "AssertUnwindSafe")),
            6 => matches!(word(path), "core" | "std") && word(path + 3) == "panic" && name == "AssertUnwindSafe",
            _ => false,
        };
        let after = last + 1 + close.len();
        if ctor && close.iter().enumerate().all(|(j, &token)| word(last + 1 + j) == token) {
            let value = &src[toks[path].1..toks[last].2];
            if !close.is_empty() && word(after) == "(" {
                skip[from..after].fill(true);
                edits.push((toks[from].1, toks[after - 1].2, value.to_owned()));
            } else if close.is_empty() && word(after) == ";" && word(i + 1) != "_" {
                // Stay in one straight-line scope. In particular, replacing
                // two uses independently could change generic inference.
                let binding = word(i + 1);
                let mut uses = (after + 1..toks.len()).take_while(|&j| word(j) != "}")
                    .filter(|&j| matches!(word(j), "{" | "!" | "|") || word(j) == binding || word(j) == word(path));
                if let Some(call) = uses.next() && word(call) == binding
                    && word(call - 1) == "=" && word(call + 1) == "(" && uses.next().is_none()
                {
                    skip[i..=after].fill(true);
                    skip[call] = true;
                    let old = &src[toks[i].1..toks[after].2];
                    edits.push((toks[i].1, toks[after].2, old.chars().filter(|&c| c == '\n').collect()));
                    edits.push((toks[call].1, toks[call].2, value.to_owned()));
                }
            }
        }
        let mut j = if word(from) == "{" && word(last + 1) == "}" { last + 2 } else { from };
        while !matches!(word(j), "" | ";" | "{" | "}") {
            j += 1;
        }
        if word(j) != ";" { return; }
        i = j + 1;
    }
}

pub fn rewrite_ctor_values(src: &str, has_paths: bool) -> Option<String> {
    rewrite_ctor_values_with_spans(src, has_paths, None)
}

pub(crate) fn rewrite_ctor_values_with_spans(src: &str, has_paths: bool, spans: Option<&mut crate::macro_spans::MacroSpans>) -> Option<String> {
    let s = src.as_bytes();
    // (Skip fast: do nothing if no candidate shape like `(Some)` / `::X)` is present)
    // (a variant's name as a value: `(Some)`, `Some as ..`, a `let`'s value or an array's element, `let f = Some;` /
    // `[Some]`. One pass over the capitals the names start with)
    let variant_value = || memchr::memchr3_iter(b'S', b'O', b'E', s).any(|i| {
        let Some(n) = ["Some", "Ok", "Err"].into_iter().find(|n| s[i..].starts_with(n.as_bytes())) else { return false };
        let (before, after) = (src[..i].trim_end(), src[i + n.len()..].trim_start());
        before.ends_with('(') && after.starts_with(')') || after.starts_with("as")
            || before.ends_with('{') && after.starts_with('}') || before.ends_with("*&") && after.starts_with(')')
            || before.ends_with(['=', '[', ',']) && after.starts_with([';', ']', ','])
    });
    let quick = has_paths || src.contains("struct") || variant_value();
    if !quick {
        return None;
    }
    let toks = crate::lexer::tokenize_shared(s);
    let tok = |k: usize| -> &[u8] { &s[toks[k].1..toks[k].2] };
    let is_sym = |k: usize, c: u8| k < toks.len() && toks[k].0 == 1 && toks[k].2 == toks[k].1 + 1 && s[toks[k].1] == c;
    let mut defs = vec![];
    let mut fields = vec![];
    let ar = arities(s, &toks, &mut defs, &mut fields);
    // A cast exposes the address of a constructor. All its uses as
    // values must share one function, including those in constants.
    let mut pointers = crate::fxhash::FxMap::default();
    let mut helpers = String::new();
    if !ar.is_empty() && src.contains('*') {
        for k in 1..toks.len().saturating_sub(1) {
            if !is_sym(k + 1, b'*') || tok(k) != b"as" || toks[k - 1].0 != 0 { continue; }
            let owner = if k >= 4 && is_sym(k - 2, b':') && is_sym(k - 3, b':') { tok(k - 4) } else { b"" };
            let Some(index) = ar.iter().position(|(t, n, _)| t.as_bytes() == owner && n.as_bytes() == tok(k - 1)) else { continue };
            let (ty, name, count) = &ar[index];
            let Some((open, close)) = fields[index] else { continue };
            if close >= toks.len() || pointers.contains_key(&(ty.as_str(), name.as_str())) { continue; }
            let Some(params) = constructor_params(s, &toks[open+1..close]) else { continue };
            if params.len() != *count { continue; }
            let mut helper = format!("__zust_ctor_{index}");
            while src.contains(&helper) { helper.push('_'); }
            let ret = if ty.is_empty() { name } else { ty };
            let path = if ty.is_empty() { name.clone() } else { format!("{ty}::{name}") };
            let args: Vec<_> = params.iter().enumerate().map(|(i,t)| format!("a{i}: {t}")).collect();
            let values: Vec<_> = (0..*count).map(|i| format!("a{i}")).collect();
            helpers.push_str(&format!("{SHIM_PREFIX}{helper}({}) -> {ret} {{ {path}({}) }} ", args.join(", "), values.join(", ")));
            pointers.insert((ty.as_str(), name.as_str()), helper);
        }
    }
    // (the arity of each (type, name) as `ar.iter().find(..)` takes it, its first: a crate's text has thousands)
    let first_ar: std::cell::OnceCell<crate::fxhash::FxMap<(&str, &str), usize>> = std::cell::OnceCell::new();
    let first_of = |t: &str, n: &str| -> Option<usize> {
        first_ar.get_or_init(|| {
            let mut m = crate::fxhash::FxMap::default();
            for a in &ar {
                m.entry((a.0.as_str(), a.1.as_str())).or_insert(a.2);
            }
            m
        }).get(&(t, n)).copied()
    };
    // (the braces around token p open a struct literal: `Bar {`, `Self {`, `m::Bar {`, `E::V {` after what begins
    // an expression, outside an enum's body)
    let literal_brace = |p: usize, defs: &[(usize, usize)]| -> bool {
        let mut depth = 0i32;
        let mut b = p;
        while b > 0 {
            b -= 1;
            if is_sym(b, b')') || is_sym(b, b']') || is_sym(b, b'}') {
                depth += 1;
            } else if is_sym(b, b'(') || is_sym(b, b'[') {
                if depth == 0 {
                    return false;
                }
                depth -= 1;
            } else if is_sym(b, b'{') {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
        }
        if b < 2 || !is_sym(b, b'{') || toks[b - 1].0 != 0 || !tok(b - 1).first().is_some_and(|c| c.is_ascii_uppercase()) {
            return false;
        }
        let q = b - 2;
        let starts = is_sym(q, b'=') || is_sym(q, b'(') || is_sym(q, b',') || is_sym(q, b'{') || is_sym(q, b';') || is_sym(q, b'}') || is_sym(q, b'[')
            || (is_sym(q, b':') && q >= 1 && is_sym(q - 1, b':'))
            || (is_sym(q, b'>') && q >= 1 && is_sym(q - 1, b'='))
            || (toks[q].0 == 0 && matches!(tok(q), b"return" | b"break" | b"in"));
        starts && !defs.iter().any(|&(j, e)| j < b && b < e)
    };
    // (whether the `=` at p is a type alias's or an associated type's, `type A where W: Sized = W;`: a `type` from
    // the statement's start)
    let alias_value = |p: usize| {
        let mut q = p;
        while q > 0 && !(is_sym(q - 1, b';') || is_sym(q - 1, b'{') || is_sym(q - 1, b'}')) {
            q -= 1;
            if toks[q].0 == 0 && tok(q) == b"type" {
                return true;
            }
        }
        false
    };
    // Item headers and constructor definitions contain types, even when a
    // parameter or associated type is named like a variant (`Ok`, `Err`).
    let mut repl: Vec<(usize, usize, String)> = vec![];
    let mut skip = vec![false; toks.len()];
    for &(a, b) in &defs {
        skip[a..b.min(toks.len())].fill(true);
    }
    let mut k = 0;
    while k < toks.len() {
        if toks[k].0 == 0 {
            let end = match tok(k) {
                // quote! also leaves identifier tokens in stringify! after expansion.
                b"stringify" if is_sym(k + 1, b'!') && [b'(', b'[', b'{'].iter().any(|&c| is_sym(k + 2, c)) => {
                    let mut depth = 1;
                    let mut j = k + 3;
                    while j < toks.len() && depth > 0 {
                        if [b'(', b'[', b'{'].iter().any(|&c| is_sym(j, c)) {
                            depth += 1;
                        } else if [b')', b']', b'}'].iter().any(|&c| is_sym(j, c)) {
                            depth -= 1;
                        }
                        j += 1;
                    }
                    j
                }
                b"const" => {
                    const_ctor_calls(src, &toks, k, &first_of, &mut skip, &mut repl);
                    k
                }
                b"use" => (k + 1..toks.len()).find(|&j| is_sym(j, b';')).unwrap_or(toks.len()),
                b"impl" | b"trait" | b"struct" | b"enum" | b"union" => declaration_end(k + 1, s, &toks),
                b"fn" if toks.get(k + 1).is_some_and(|t| t.0 == 0) => declaration_end(k + 1, s, &toks),
                _ => k,
            };
            skip[k..end].fill(true);
            k = end;
        }
        k += 1;
    }
    let has_const_edits = !repl.is_empty();
    let mut impls: Option<Vec<(usize, usize, String)>> = None;
    let mut tuple_variants = None;
    let mut members = None;
    let mut std_owners = crate::fxhash::FxMap::default();
    let aliases = Aliases::new(s, &toks);
    let mut alias_prim: crate::fxhash::FxMap<String, bool> = Default::default();
    let mut type_param: crate::fxhash::FxMap<String, bool> = Default::default();
    let mut k = 1;
    while k < toks.len() {
        // Skip item headers before testing their punctuation and path context.
        // Only a name or a qualified path can start a constructor value.
        if skip[k] || (toks[k].0 != 0 && !is_sym(k, b'<')) {
            k += 1;
            continue;
        }
        // Before: `(` / `,` / `=` (not `==` etc.)
        let p = k - 1;
        // A borrowed constructor can be the initializer or a call argument.
        // Keep the reference outside the closure and leave field types alone.
        let borrowed = p >= 2 && is_sym(p, b'&') && first_of("", &String::from_utf8_lossy(tok(k))).is_some()
            && (is_sym(p - 1, b'=') && !alias_value(p - 1)
                || is_sym(p - 1, b'(') && toks[p - 2].0 == 0
                    && !matches!(tok(p - 2), b"fn" | b"Fn" | b"FnMut" | b"FnOnce" | b"for")
                    && !(p >= 3 && matches!(tok(p - 3), b"struct" | b"fn" | b"type" | b"trait")));
        let p = if borrowed { p - 1 } else { p };
        // (none of the symbols the forms below follow, `(` `,` `=` `:` `>`: nothing to look at, the common case)
        if !(toks[p].0 == 1 && toks[p].2 == toks[p].1 + 1 && matches!(s[toks[p].1], b'(' | b',' | b'=' | b':' | b'>' | b'[' | b'{')) {
            k += 1;
            continue;
        }
        // (after a `[`, only a name with a capital first, as a variant's or a type's is: not an index, `a[i]`, nor
        // an element's type, `[u8; 4]`)
        if matches!(s[toks[p].1], b'[' | b'{') && !tok(k).first().is_some_and(u8::is_ascii_uppercase)
            && !(has_paths && tok(k).windows(2).any(|w| w == b"__"))
        {
            k += 1;
            continue;
        }
        // A qualified slice or str method used as a value needs its receiver
        // type even in a binding without an expected fn type.
        if is_sym(k, b'<') && matches!(s[toks[p].1], b'(' | b',' | b'=')
            && k + 5 < toks.len() && (is_sym(k + 1, b'[') || tok(k + 1) == b"str")
        {
            let mut end = k + 2;
            if is_sym(k + 1, b'[') {
                while end < toks.len() && !is_sym(end, b']') && !is_sym(end, b';') {
                    end += 1;
                }
                end += 1;
            }
            if end + 4 < toks.len() && is_sym(end, b'>') && is_sym(end + 1, b':') && is_sym(end + 2, b':')
                && matches!(tok(end + 4), b")" | b"," | b";")
                && let Ok(method) = std::str::from_utf8(tok(end + 3))
                && (if is_sym(k + 1, b'[') {
                    matches!(method, "to_vec" | "to_owned" | "len" | "is_empty" | "first" | "last" | "iter" | "as_ptr")
                        || SLICE_MUT_UNARY.contains(&method)
                } else {
                    STR_UNARY.contains(&method) || method == "to_owned"
                })
            {
                let ty = &src[toks[k + 1].1..toks[end - 1].2];
                // (one of `&mut self`, zune-jpeg's `out_bot.map(<[u8]>::as_mut_ptr)`: of a `&mut [T]`)
                let r = if is_sym(k + 1, b'[') && SLICE_MUT_UNARY.contains(&method) { "&mut " } else { "&" };
                repl.push((toks[k].1, toks[end + 3].2, format!("(|__fv: {r}{ty}| __fv.{method}())")));
                k = end + 4;
                continue;
            }
        }
        if toks[k].0 != 0 {
            k += 1;
            continue;
        }
        // (a global std path, `::std::ops::Add::add`: what is before its leading `::`)
        let global = p >= 2 && is_sym(p, b':') && is_sym(p - 1, b':') && matches!(tok(k), b"std" | b"core");
        let p = if global { p - 2 } else { p };
        // (or a match arm's `=>`, for the operator traits' methods below: `"+" => ::std::ops::Add::add,`)
        let arrow = p >= 1 && is_sym(p, b'>') && is_sym(p - 1, b'=') && toks[p - 1].2 == toks[p].1;
        // In expanded declarations, a generic return type may end right
        // beside the initializer: `const F: fn(T) -> Option<T>=Some;`.
        let fn_context = |at: usize| (0..at).rev().take_while(|&i| !matches!(tok(i), b";" | b"{" | b"}"))
            .any(|i| tok(i) == b"fn" && is_sym(i + 1, b'('));
        let after_ret = is_sym(p, b'=') && p > 0 && is_sym(p - 1, b'>') && fn_context(p);
        // A stored constructor choice ends the statement, as in
        // let make = if flag { E::A } else { E::B };
        // Keep immediately invoked choices intact for conditional_variant_call,
        // which preserves the lifetimes of borrowed arguments.
        let stored_choice = || {
            let left = if tok(p - 1) == b"else" {
                let Some(left) = k.checked_sub(7) else { return false };
                left
            } else { k };
            let right = left + 7;
            let arm = |i: usize| i > 0 && is_sym(i - 1, b'{') && is_sym(i + 1, b':')
                && is_sym(i + 2, b':') && is_sym(i + 4, b'}');
            arm(left) && arm(right) && tok(left + 5) == b"else" && tok(left) == tok(right)
                && is_sym(right + 5, b';')
        };
        let block = is_sym(p, b'{') && p > 0 && (is_sym(p - 1, b'=') || fn_context(p) || stored_choice());
        let eq = after_ret || is_sym(p, b'=') && !(p >= 1 && matches!(s[toks[p].1 - 1], b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'|' | b'&' | b'^' | b'%')) && !is_sym(k, b'=');
        // (not a type alias's right side: `type Ok = Ok;` names a type (a parameter `Ok`), not the variant)
        let alias = eq && p >= 2 && toks[p - 1].0 == 0 && toks[p - 2].0 == 0 && tok(p - 2) == b"type";
        // (or a struct literal's field value, `Bar { bar: Foo }`: after a `:` (not a path's `::`) in braces a path opens,
        // not a definition's (`struct Bar { bar: Foo }`, an enum's variant, a where clause's `T: X { .. }`))
        let field = !ar.is_empty() && is_sym(p, b':')
            && !(p >= 1 && is_sym(p - 1, b':'))
            && (((is_sym(k + 1, b',') || is_sym(k + 1, b'}'))
                    && first_of("", &String::from_utf8_lossy(tok(k))).is_some())
                || (is_sym(k + 1, b':') && is_sym(k + 2, b':') && (is_sym(k + 4, b',') || is_sym(k + 4, b'}'))
                    && first_of(&String::from_utf8_lossy(tok(k)), &String::from_utf8_lossy(tok(k + 3))).is_some()))
            && literal_brace(p, &defs);
        // (or an array's first element, `[Some]`: a variant's constructor, below, which no type is)
        let bracket = is_sym(p, b'[');
        let prev_ok = (is_sym(p, b'(') || is_sym(p, b',') || eq || field || arrow || bracket || block) && !alias;
        if !prev_ok {
            k += 1;
            continue;
        }
        // (`core::convert::Into::into` as a value (rgb's `map`): from the std trait past std's modules, the whole path
        // replaced as `Into::into` is)
        let start = if global { p + 1 } else { k };
        if matches!(tok(k), b"std" | b"core" | b"alloc") && !(p >= 1 && is_sym(p, b':')) {
            let mut j = k;
            while j + 3 < toks.len() && is_sym(j + 1, b':') && is_sym(j + 2, b':') && toks[j + 3].0 == 0 && tok(j).first().is_some_and(|c| c.is_ascii_lowercase()) {
                j += 3;
            }
            // A re-exported constructor can be fully qualified after module
            // resolution, e.g. and_then(core::result::Result::Ok).
            let variant = j == k + 6 && matches!(tok(k), b"std" | b"core")
                && matches!((tok(k + 3), tok(j)), (b"result", b"Result") | (b"option", b"Option"));
            if j > k && (variant || matches!(tok(j), b"From" | b"Into" | b"ToString" | b"ToOwned" | b"Clone" | b"AsRef" | b"AsMut" | b"TryFrom" | b"TryInto" | b"Borrow")
                || op_trait_method(tok(j), toks.get(j + 3).map(|t| &s[t.1..t.2])).is_some())
            {
                k = j;
            }
        }
        // A resolved import can name the variant as crate::Enum::Variant.
        if tok(k) == b"crate" && k + 6 < toks.len() && is_sym(k + 1, b':') && is_sym(k + 2, b':')
            && is_sym(k + 4, b':') && is_sym(k + 5, b':') && toks[k + 3].0 == 0 && toks[k + 6].0 == 0
            && first_of(&String::from_utf8_lossy(tok(k + 3)), &String::from_utf8_lossy(tok(k + 6))).is_some()
        {
            k += 3;
        }
        // `A::B` or `B`
        let (ty, name, last) = if k + 3 < toks.len() && is_sym(k + 1, b':') && is_sym(k + 2, b':') && toks[k + 3].0 == 0 {
            (String::from_utf8_lossy(tok(k)), String::from_utf8_lossy(tok(k + 3)), k + 3)
        } else {
            ("".into(), String::from_utf8_lossy(tok(k)), k)
        };
        let (ty, name) = (ty.as_ref(), name.as_ref());
        // (a turbofish after it: `P::<u16>` / `Some::<u32>`, kept on the call)
        let mut last = last;
        if is_sym(last + 1, b':') && is_sym(last + 2, b':') && is_sym(last + 3, b'<') {
            let mut d = 0i32;
            let mut j = last + 3;
            while j < toks.len() {
                if is_sym(j, b'<') {
                    d += 1;
                } else if is_sym(j, b'>') && !is_sym(j - 1, b'-') {
                    d -= 1;
                    if d == 0 {
                        break;
                    }
                } else if is_sym(j, b';') || is_sym(j, b'{') || is_sym(j, b'}') {
                    break;
                }
                j += 1;
            }
            if d == 0 && j < toks.len() {
                last = j;
            }
        }
        // After: `)` / `,` / `;` (not a continuation of `::`)
        let next_ok = last + 1 < toks.len() && (is_sym(last + 1, b')') || is_sym(last + 1, b',') || is_sym(last + 1, b';') || ((field || arrow) && is_sym(last + 1, b'}'))) && !(is_sym(last + 1, b':'));
        // (a std trait's method or a number's conversion as a value, `.map(From::from)` / `.map(u64::from)` /
        // `.map(ToString::to_string)` (untrusted, #316): a closure of one argument calling the path, which the impls
        // the types choose then answer as a call does)
        // (an operator trait's method or Deref's as a value, `.fold(0, Add::add)` / `.map(Deref::deref)` / `"+" =>
        // std::ops::Add::add`: a closure of the operator, which the operand types' impls answer as the method's call
        // does; not where the program declares a trait of the name)
        if next_ok
            && last == k + 3
            && (is_sym(p, b'(') || is_sym(p, b',') || arrow || (eq && !alias_value(p)))
            && let Some(body) = op_trait_method(ty.as_bytes(), Some(name.as_bytes()))
            && !src.contains(&format!("trait {ty}"))
        {
            repl.push((toks[start].1, toks[last].2, format!("({body})")));
            k = last + 1;
            continue;
        }
        if arrow && (ty.is_empty() || first_of(ty, name).is_none()) {
            k += 1;
            continue;
        }
        // (or cast to a fn pointer, `(ToString::to_string as fn(&u8) -> String)`: the closure cast, its parameter the
        // pointer's)
        let fn_cast = || is_sym(p, b'(')
            && toks.get(last + 2).is_some_and(|t| t.0 == 0)
            && toks.get(last + 1).is_some_and(|t| t.0 == 0)
            && tok(last + 1) == b"as"
            && tok(last + 2) == b"fn";
        if last == k + 3
            && matches!(name, "from" | "into" | "to_string" | "to_owned" | "clone" | "as_ref" | "as_mut" | "try_from" | "try_into" | "borrow")
            && (next_ok || fn_cast())
            && (is_sym(p, b'(') || is_sym(p, b',') || (eq && !alias_value(p)))
        {
            let owner = matches!(ty, "From" | "Into" | "ToString" | "ToOwned" | "Clone" | "AsRef" | "AsMut" | "TryFrom" | "TryInto" | "Borrow" | "str")
                // (`Box::from` as an argument, into the Box the use asks for, `.map(Box::from).collect()` into a
                // `Box<[Box<OsStr>]>` (cc's logger.rs); not one a binding's written fn type takes, `let f: fn(u32) ->
                // Box<dyn Error> = Box::from`, which the path's own reading checks)
                || ty == "Box" && name == "from" && (is_sym(p, b'(') || is_sym(p, b','))
                // (so is std's Vec / PathBuf / Cow of several From impls: `.map(Vec::from)` of arrays, `.map(PathBuf::from)`
                // of `&&str`s (by `From<&T>` of `T: AsRef<OsStr>`), `.map(Cow::from)` of `&str`s, where the program
                // declares no type of the name)
                || name == "from" && (is_sym(p, b'(') || is_sym(p, b',')) && matches!(ty, "Vec" | "PathBuf" | "Cow")
                    && !names_own_type(s, &toks, ty)
                // (a type parameter's, `.map(U::from)` of a `U: From<T>`: the call, whose impl the instance's types
                // choose, std's conversions too (`String: From<&str>`, `f64: From<f32>`), which have no fn)
                || name == "from" && (is_sym(p, b'(') || is_sym(p, b','))
                    && *type_param.entry(ty.to_string()).or_insert_with(|| bounded_type_param(src, ty))
                || crate::types::Ty::prim(ty).is_some()
                // (or an alias of one, `type Limb = u64;` and `ORDER.map(Limb::from)` (ring))
                || !ty.is_empty() && *alias_prim.entry(ty.to_string()).or_insert_with(|| primitive_alias(&aliases, ty).is_some());
            if owner {
                repl.push((toks[start].1, toks[last].2, format!("(|__fv| {ty}::{name}(__fv))")));
                k = last + 1;
                continue;
            }
            // (a type's of std's blanket impls as an argument, `.map(Id::to_string)` of a Display impl /
            // `.map(String::to_string)` / `.map(Id::to_owned)` of a Clone one: the trait's, whose call the method
            // answers, as `.map(ToString::to_string)` is read; not of a program's own fn of the name, nor of std's
            // other types, whose own impls answer (`Path::to_owned` gives a PathBuf))
            let blanket = match name {
                "to_string" => "ToString",
                "to_owned" => "ToOwned",
                _ => "",
            };
            if !blanket.is_empty() && (is_sym(p, b'(') || is_sym(p, b','))
                && (ty == "String" && name == "to_string" || crate::lexer::unhoisted(ty).rsplit("__").next().is_some_and(|leaf| leaf.starts_with(|c: char| c.is_ascii_uppercase())) && declares_type(src, ty))
                // A dependency may define the method for an unrelated type.
                // Keep the concrete function item if this owner defines it.
                && !(src.contains(&format!("fn {name}")) && (ty == "String" ||
                    impls.get_or_insert_with(|| impl_extents(s, &toks)).iter().any(|(lo, hi, owner)| {
                        owner == ty && (*lo..hi.saturating_sub(1)).any(|i| tok(i) == b"fn" && tok(i + 1) == name.as_bytes())
                    })))
            {
                repl.push((toks[start].1, toks[last].2, format!("(|__fv| {blanket}::{name}(__fv))")));
                k = last + 1;
                continue;
            }
        }
        // (`str::parse::<u32>` as a value, `.map(str::parse::<u32>)` (cc): a closure of the method call with the
        // turbofish, whose result the turbofish's FromStr gives (the path call's is not inferred); its parameter is
        // the path's `&str`, so a `fn(String) -> _` it is not; and without one, `.map(str::parse).collect()` into a
        // `Vec<Result<Cmd, _>>`, the closure's call, whose FromStr the use infers as the method call's is)
        if next_ok
            && last >= k + 3
            && ty == "str"
            && name == "parse"
            && (is_sym(p, b'(') || is_sym(p, b',') || (eq && !alias_value(p)))
        {
            let method = String::from_utf8_lossy(&s[toks[k + 3].1..toks[last].2]).into_owned();
            repl.push((toks[k].1, toks[last].2, format!("(|__fv: &str| __fv.{method}())")));
            k = last + 1;
            continue;
        }
        // (a number's or a char's built-in method of no other parameter as a value, `read_while(u8::is_ascii_digit)` /
        // `.map(u32::count_ones)` / `.map(f64::sqrt)` (chrono): the same closure, whose call the method answers)
        if next_ok
            && last == k + 3
            && (is_sym(p, b'(') || is_sym(p, b',') || (eq && !alias_value(p)))
            && (PRIM_UNARY.contains(&name)
                && primitive_alias(&aliases, ty)
                    .is_some_and(|t| !matches!(t, crate::types::Ty::Bool | crate::types::Ty::Unit))
                // (`str`'s, `.map(str::len)` / `.map(str::trim)`)
                || ty == "str" && STR_UNARY.contains(&name)
                // (std's OsStr's, `.map(OsStr::to_os_string)` (inotify): the prelude's OsStr is str, and the path
                // call is str's method; not a program's own type of the name)
                || ty == "OsStr" && OS_STR_UNARY.contains(&name) && !declares_type(src, "OsStr")
                // (and of a program's `type A = str;`, `.map(A::len)`)
                || STR_UNARY.contains(&name) && !ty.is_empty() && str_alias(&aliases, ty))
        {
            repl.push((toks[k].1, toks[last].2, format!("(|__fv| {ty}::{name}(__fv))")));
            k = last + 1;
            continue;
        }
        if next_ok
            && last == k + 3
            && (is_sym(p, b'(') || is_sym(p, b',') || (eq && !alias_value(p)))
            && (PRIM_BINARY.contains(&name) || PRIM_TERNARY.contains(&name))
            && primitive_alias(&aliases, ty).is_some_and(|t| t.is_int() || t.is_float())
        {
            let ps = if PRIM_TERNARY.contains(&name) { "__fv, __fw, __fx" } else { "__fv, __fw" };
            repl.push((toks[k].1, toks[last].2, format!("(|{ps}| {ty}::{name}({ps}))")));
            k = last + 1;
            continue;
        }
        // (the name's own part: a crate's item, flattened, is `a__Handle` (same-file's `.map(Handle)`, #254))
        // (an uppercase name first; a flattened one only when it has a `_`: most names are neither)
        let upper = |n: &str| n.starts_with(|c: char| c.is_ascii_uppercase());
        let ctor_name = upper(&name)
            // Qualified generated variants such as Choice::_0 are checked
            // against the enum declaration below, just like named variants.
            || (!ty.is_empty() && name.starts_with('_'))
            || (name.as_bytes().contains(&b'_') && {
                let name = crate::lexer::unhoisted(&name);
                name.as_bytes().windows(2).rposition(|w| w == b"__").is_some_and(|i| upper(&name[i + 2..]))
            });
        // An inferred cast in argument position takes its function pointer
        // type from the same context as the noncapturing constructor closure.
        let inferred_cast = (is_sym(p, b'(') || is_sym(p, b','))
            && (is_sym(last + 3, b')') || is_sym(last + 3, b','))
            && tok(last + 1) == b"as" && tok(last + 2) == b"_";
        // (an array's element, `[Some]` / `[f, Some]`, the last one before its `]`)
        let element = (bracket || is_sym(p, b',')) && is_sym(last + 1, b']');
        // (after a `[`, a variant's only, which no type is (`&[Wrapper]` is a slice's type), and not the operand of
        // `[Some; 3]`)
        // (nor where the program has a type of the variant's name, `struct Some(u8);`: `&[Some]` may be its slice)
        // (last: it may read every token)
        let bracket_ok = || !bracket || (!ty.is_empty() || matches!(name, "Some" | "Ok" | "Err") && !names_own_type(s, &toks, name))
            && !is_sym(last + 1, b';');
        let address = !pointers.is_empty() && is_sym(last + 2, b'*') && tok(last + 1) == b"as" && pointers.contains_key(&(ty, name));
        if !(next_ok || inferred_cast || address || element || block && is_sym(last + 1, b'}')) || !ctor_name || !bracket_ok() {
            k += 1;
            continue;
        }
        // A reference or pointer can parenthesize its referent inside a field type.
        let call_argument = is_sym(p, b'(') && p >= 1 && toks[p - 1].0 == 0
            && !matches!(tok(p - 1), b"for" | b"fn" | b"Fn" | b"FnMut" | b"FnOnce" | b"AsyncFn" | b"AsyncFnMut" | b"AsyncFnOnce" | b"mut" | b"const")
            && toks[p - 1].1.checked_sub(1).is_none_or(|at| s[at] != b'\'');
        // Resolve `Self::Variant` and the bare tuple struct constructor `Self` against their enclosing impl.
        let self_variant = ty == "Self";
        let self_struct = ty.is_empty() && name == "Self";
        if self_variant && !tuple_variants.get_or_insert_with(|| {
            ar.iter().filter(|(owner, _, count)| !owner.is_empty() && *count != 0)
                .map(|(_, variant, _)| variant.as_str())
                .collect::<crate::fxhash::FxSet<_>>()
        }).contains(name) {
            k += 1;
            continue;
        }
        let (ty, name) = if self_variant || self_struct {
            if self_struct && !call_argument && !(eq && !alias_value(p)) {
                k += 1;
                continue;
            }
            let Some((_, _, owner)) = impls.get_or_insert_with(|| impl_extents(s, &toks)).iter().rev().find(|x| x.0 < k && k < x.1) else {
                k += 1;
                continue;
            };
            let owner = if ar.iter().any(|a| if self_variant { a.0 == *owner } else { a.0.is_empty() && a.1 == *owner }) {
                owner.as_str()
            } else {
                aliases.get(owner, false).map_or(owner.as_str(), |(alias, _)| alias)
            };
            if self_variant { (owner, name) } else { ("", owner) }
        } else {
            (ty, name)
        };
        let n = match (ty, name) {
            ("" | "Option", "Some") | ("" | "Result", "Ok") | ("" | "Result", "Err") => Some(1),
            // Tuple structs only in call argument position (to tell them from type positions like `(u32, Wrapper)`)
            ("", _) => first_of("", name)
                // (or the value of a `let` / `const` / assignment: `let f: fn(isize) -> Foo = Foo;`, not `type A = Foo;`)
                // Type positions include fn pointers, Fn bounds, and the tuple type in `impl Trait for (Foo,)`.
                .filter(|_| call_argument || address
                    || (eq && is_sym(last + 1, b';') && !alias_value(p) && (borrowed || after_ret || !(p >= 1 && is_sym(p - 1, b'>'))))
                    || (block && is_sym(last + 1, b'}'))
                    || (is_sym(p, b'(') && p > 0 && is_sym(p - 1, b'=') && fn_context(p) && is_sym(last + 1, b')'))
                    || field)
                // (std's tuple structs, `.map(Wrapping)` (num-traits): one field, where the program has none of the name
                // and the name is a call's argument)
                .or_else(|| {
                    (matches!(name, "Wrapping" | "Saturating" | "Reverse")
                        // (std's by its module in the source, `use core::num::Wrapping` / `std::cmp::Reverse`: not a
                        // program's own variant of the name, `use Mode::Reverse`)
                        && call_argument
                        && {
                            // Macro output can separate the module and the
                            // path separator. A dependent's unrelated num::
                            // path must not decide how that import is read.
                            let module = if name == "Reverse" { "cmp" } else { "num" };
                            src.contains(if name == "Reverse" { "cmp::" } else { "num::" })
                                || (0..toks.len().saturating_sub(3)).any(|i| {
                                    tok(i) == module.as_bytes() && is_sym(i + 1, b':') && is_sym(i + 2, b':')
                                        && tok(i + 3) == name.as_bytes()
                                })
                        }
                        && !ar.iter().any(|a| a.1 == *name)
                        // (nor any item of the program's of the name: a unit `struct Wrapping;`, a `fn Wrapping`)
                        && !toks.windows(2).any(|w| {
                            w[0].0 == 0 && w[1].0 == 0 && &s[w[1].1..w[1].2] == name.as_bytes()
                                && matches!(&s[w[0].1..w[0].2], b"struct" | b"enum" | b"union" | b"fn" | b"const" | b"static" | b"type")
                        })
                        // (nor a `use` of a program path naming it, `use Mode::Reverse;` / `use self::m::Wrapping`)
                        && !crate::lexer::match_indices_mm(src, &format!("::{name}")).any(|(i, _)| {
                            let head = src[..i].rsplit(|c: char| c == ';' || c == '{' || c == '}').next().unwrap_or("");
                            let path = head.trim_start().strip_prefix("use ").unwrap_or("");
                            !path.is_empty() && !path.contains("num") && !path.contains("cmp")
                        }))
                    .then_some(1)
                }),
            (t, _) => first_of(t, name).or_else(|| {
                // (std's enums' one-field variants, `.map(IpAddr::V4)` (ipnet): where the program declares no type of the
                // name, an enum of unit variants too (`enum Bound { Included, Excluded }`, whose arities are none))
                // (and io's SeekFrom and env's VarError, proptest's `static_map(any::<u64>(), SeekFrom::Start)`)
                matches!((t, name), ("IpAddr" | "SocketAddr", "V4" | "V6") | ("Cow", "Borrowed" | "Owned") | ("Bound", "Included" | "Excluded")
                    | ("SeekFrom", "Start" | "End" | "Current") | ("VarError", "NotUnicode"))
                    .then_some(1)
                    .filter(|_| *std_owners.entry(t.to_owned()).or_insert_with(|| {
                        !ar.iter().any(|a| a.0 == t)
                            // An associated type such as regex-syntax's
                            // Interval::Bound does not shadow std::ops::Bound.
                            && !toks.windows(2).enumerate().any(|(i, w)| {
                                w[0].0 == 0 && w[1].0 == 0 && tok(i + 1) == t.as_bytes()
                                    && (matches!(tok(i), b"enum" | b"struct" | b"union")
                                        || tok(i) == b"type" && !members.get_or_insert_with(|| crate::lexer::hoist_member_decls(s, &toks))[i + 1])
                            })
                    }))
            }),
        };
        let Some(n) = n else {
            k += 1;
            continue;
        };
        if let Some(helper) = pointers.get(&(ty, name)) {
            let end = if inferred_cast { last + 2 } else { last };
            repl.push((toks[start].1, toks[end].2, helper.clone()));
            k = end + 1;
            continue;
        }
        let xs: Vec<String> = (0..n).map(|i| format!("__c{i}")).collect();
        let path = String::from_utf8_lossy(&s[toks[start].1..toks[last].2]).into_owned();
        let end = if inferred_cast { last + 2 } else { last };
        let body = format!("|{}| {path}({})", xs.join(", "), xs.join(", "));
        repl.push((toks[start].1, toks[end].2, if borrowed { format!("({body})") } else { body }));
        k = end + 1;
    }
    if repl.is_empty() {
        return None;
    }
    if has_const_edits { repl.sort_by_key(|edit| edit.0); }
    if !helpers.is_empty() {
        // Keep the shims in the calling crate, before any appended
        // dependency interfaces. Leave inner attributes in front.
        let mut i = 0;
        while is_sym(i, b'#') && is_sym(i + 1, b'!') && is_sym(i + 2, b'[') {
            i += 3;
            let mut depth = 1;
            while i < toks.len() && depth > 0 {
                if is_sym(i, b'[') { depth += 1; }
                if is_sym(i, b']') { depth -= 1; }
                i += 1;
            }
        }
        let at = toks.get(i)?.1;
        repl.insert(0, (at, at, helpers));
    }
    let edits: Vec<(usize, usize, usize)> = repl.iter().map(|(start, end, text)| (*start, *end, text.len())).collect();
    if let Some(spans) = spans {
        spans.rewrite(edits.iter().copied());
    }
    let mut out = String::with_capacity(src.len() + repl.len() * 16);
    let mut at = 0;
    for (a, b, t) in &repl {
        out.push_str(&src[at..*a]);
        out.push_str(t);
        at = *b;
    }
    out.push_str(&src[at..]);
    crate::lexer::note_rewrite(s, out.as_bytes(), &edits);
    Some(out)
}

/// End of an item header, skipping groups and braces in const arguments.
fn declaration_end(start: usize, src: &[u8], toks: &[(u8, usize, usize)]) -> usize {
    let (mut angles, mut groups) = (0usize, 0usize);
    for (i, &(kind, lo, hi)) in toks.iter().enumerate().skip(start) {
        if kind != 1 || hi != lo + 1 {
            continue;
        }
        match src[lo] {
            b';' if groups == 0 => return i,
            b'{' if groups == 0 && angles == 0 => return i,
            b'<' if groups == 0 => angles += 1,
            b'>' if groups == 0 => {
                let (kind, begin, end) = toks[i - 1];
                if kind != 1 || end != begin + 1 || src[begin] != b'-' {
                    angles = angles.saturating_sub(1);
                }
            }
            b'(' | b'[' | b'{' => groups += 1,
            b')' | b']' | b'}' if groups == 0 => return i,
            b')' | b']' | b'}' => groups -= 1,
            _ => {}
        }
    }
    toks.len()
}

/// The impls' bodies (from their `{` to their `}`, by token) and the names of their types (`impl<T> Tr for W<T>`:
/// `W`), in the order they start: an inner one after the one around it
fn impl_extents(s: &[u8], toks: &[(u8, usize, usize)]) -> Vec<(usize, usize, String)> {
    let tok = |j: usize| -> &[u8] { &s[toks[j].1..toks[j].2] };
    let sym = |j: usize, c: u8| toks[j].0 == 1 && toks[j].2 == toks[j].1 + 1 && s[toks[j].1] == c;
    let mut out = vec![];
    let mut j = 0;
    while j < toks.len() {
        // Argument and return position impl Trait do not introduce a new Self.
        if toks[j].0 == 0 && tok(j) == b"impl".as_slice()
            && (j == 0 || !matches!(tok(j - 1), b":" | b"," | b"(" | b"=" | b"<" | b"&")
                && !(j >= 2 && sym(j - 2, b'-') && sym(j - 1, b'>')))
        {
            // (the type's name: after `for` when there is one, else the first name past the generics)
            let (mut name, mut depth, mut m) = (None, 0i32, j + 1);
            while m < toks.len() && !(depth == 0 && sym(m, b'{')) && !sym(m, b';') {
                if sym(m, b'<') {
                    depth += 1;
                } else if sym(m, b'>') && !sym(m - 1, b'-') {
                    depth -= 1;
                } else if depth == 0 && toks[m].0 == 0 {
                    match tok(m) {
                        b"for" => name = None,
                        b"where" => break,
                        // (a crate's item, flattened, is `a__Handle`: its own part is the name)
                        t if name.is_none()
                            && (t.first().is_some_and(u8::is_ascii_uppercase)
                                || {
                                    let t = crate::lexer::unhoisted(std::str::from_utf8(t).unwrap_or("")).as_bytes();
                                    t.windows(2).rposition(|w| w == b"__").is_some_and(|i| t.get(i + 2).is_some_and(u8::is_ascii_uppercase))
                                }) =>
                        {
                            name = Some(m)
                        }
                        _ => {}
                    }
                }
                m += 1;
            }
            while m < toks.len() && !sym(m, b'{') {
                m += 1;
            }
            // (its body's end)
            let (mut d, mut e) = (0i32, m);
            while e < toks.len() {
                if sym(e, b'{') {
                    d += 1;
                } else if sym(e, b'}') {
                    d -= 1;
                    if d == 0 {
                        break;
                    }
                }
                e += 1;
            }
            if let Some(n) = name {
                out.push((m, e, String::from_utf8_lossy(tok(n)).into_owned()));
            }
            j = m;
        }
        j += 1;
    }
    out
}

// Constructor owners look at the first alias anywhere. Primitive and
// str paths only follow aliases at the top level. Record both answers
// in one scan, and only if a path actually asks about an alias.
struct Aliases<'a> {
    src: &'a [u8],
    toks: &'a [(u8, usize, usize)],
    index: std::cell::OnceCell<crate::fxhash::FxMap<&'a [u8], (usize, Option<usize>)>>,
}

impl<'a> Aliases<'a> {
    fn new(src: &'a [u8], toks: &'a [(u8, usize, usize)]) -> Self {
        Self { src, toks, index: Default::default() }
    }

    /// The first name of a type alias's target and whether it is the entire target.
    fn get(&self, name: &str, top_level: bool) -> Option<(&'a str, bool)> {
        let toks = self.toks;
        let tok = |j: usize| &self.src[toks[j].1..toks[j].2];
        let sym = |j: usize, c: u8| j < toks.len() && toks[j].0 == 1 && tok(j) == [c];
        let index = self.index.get_or_init(|| {
            let mut index = crate::fxhash::FxMap::default();
            let mut depth = 0usize;
            for (j, &(kind, start, end)) in toks[..toks.len().saturating_sub(3)].iter().enumerate() {
                if kind == 1 && end == start + 1 {
                    match self.src[start] {
                        b'{' => depth += 1,
                        b'}' => depth = depth.saturating_sub(1),
                        _ => {}
                    }
                } else if kind == 0 && end == start + 4 && tok(j) == b"type" && toks[j + 1].0 == 0
                    && sym(j + 2, b'=') && toks[j + 3].0 == 0
                {
                    let (_, top) = index.entry(tok(j + 1)).or_insert((j + 3, None));
                    if depth == 0 {
                        top.get_or_insert(j + 3);
                    }
                }
            }
            index
        });
        let &(first, top) = index.get(name.as_bytes())?;
        let target = if top_level { top? } else { first };
        Some((std::str::from_utf8(tok(target)).ok()?, sym(target + 1, b';')))
    }
}

/// Whether name is declared as a bounded type parameter somewhere in src: `<U: From<T>>`, `, U: Into<f64>`, or a
/// where clause's `where U: ..` / `, U: ..` (a type's name is never written so)
fn bounded_type_param(src: &str, name: &str) -> bool {
    if name.is_empty() || !name.starts_with(|c: char| c.is_ascii_uppercase()) || name == "Self" {
        return false;
    }
    let b = src.as_bytes();
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    crate::lexer::match_indices_mm(src, name).any(|(i, _)| {
        let end = i + name.len();
        if i > 0 && word(b[i - 1]) || end < b.len() && word(b[end]) {
            return false;
        }
        let after = src[end..].trim_start();
        if !after.starts_with(':') || after.starts_with("::") {
            return false;
        }
        let before = src[..i].trim_end();
        before.ends_with('<') || before.ends_with(',') || before.ends_with("where") && !before[..before.len() - 5].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// Whether src declares a struct, enum or union of the name (word-bounded: `struct Id(u32)`, `enum Id {`)
/// Whether the program gives a type the name: a struct, enum, union or trait, an alias (`type Vec = Custom;`), a type
/// parameter (`<Vec>`, `<A, Vec: X>`), or an import of it under the name (`use a::Vec;`, `use a::B as Vec;`), not one
/// of std's (`use std::borrow::Cow;`, or by way of a crate's own name for it, `use crate::alloc::vec::Vec;` beside an
/// `extern crate alloc;`, `use lib::std::{vec::Vec, ..};`). By the tokens, so comments and line breaks between them do
/// not matter
fn names_own_type(s: &[u8], toks: &[(u8, usize, usize)], name: &str) -> bool {
    let tok = |k: usize| -> &[u8] { &s[toks[k].1..toks[k].2] };
    let is_sym = |k: usize, c: u8| k < toks.len() && toks[k].0 == 1 && toks[k].2 == toks[k].1 + 1 && s[toks[k].1] == c;
    // (whether the name at k, imported by a `use` item, is of std's, by the path to it through its enclosing braces,
    // `use {alloc::{boxed::Box, vec::Vec}, core::cmp};`: None where k is in no `use` item)
    let use_of_std = |k: usize| -> Option<bool> {
        let (mut j, mut depth, mut on_path, mut of_std) = (k, 0usize, true, false);
        while j > 0 && k - j < 256 {
            j -= 1;
            if is_sym(j, b';') {
                return None;
            } else if is_sym(j, b'}') {
                depth += 1;
            } else if is_sym(j, b'{') {
                on_path |= depth == 0;
                depth = depth.saturating_sub(1);
            } else if depth == 0 && is_sym(j, b',') {
                on_path = false;
            } else if depth == 0 && toks[j].0 == 0 {
                match tok(j) {
                    b"use" => return Some(of_std),
                    b"std" | b"core" | b"alloc" => of_std |= on_path,
                    _ => {}
                }
            }
        }
        None
    };
    (1..toks.len()).any(|k| {
        toks[k].0 == 0 && tok(k) == name.as_bytes() && (
            toks[k - 1].0 == 0 && matches!(tok(k - 1), b"struct" | b"enum" | b"union" | b"trait" | b"type" | b"as")
                || is_sym(k - 1, b'<') && (is_sym(k + 1, b'>') || is_sym(k + 1, b':') || is_sym(k + 1, b','))
                || is_sym(k - 1, b',') && (is_sym(k + 1, b'>') || is_sym(k + 1, b':') && !is_sym(k + 2, b':'))
                || (is_sym(k - 1, b':') || is_sym(k - 1, b'{') || is_sym(k - 1, b','))
                    && (is_sym(k + 1, b';') || is_sym(k + 1, b',') || is_sym(k + 1, b'}'))
                    && use_of_std(k) == Some(false)
        )
    })
}

fn declares_type(src: &str, name: &str) -> bool {
    ["struct ", "enum ", "union "].iter().any(|kw| {
        crate::lexer::match_indices_mm(src, &format!("{kw}{name}")).any(|(i, m)| {
            let b = src.as_bytes();
            (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_'))
                && b.get(i + m.len()).is_none_or(|c| !(c.is_ascii_alphanumeric() || *c == b'_'))
        })
    })
}

/// Whether name is a program's alias of str, `type A = str;`, or of one, `type B = A;`
fn str_alias(aliases: &Aliases<'_>, name: &str) -> bool {
    // (the tokens are read only where a `type` of the name may be: most names of a path are none)
    if memchr::memmem::find(aliases.src, format!("type {name}").as_bytes()).is_none() {
        return false;
    }
    let mut name = name;
    for _ in 0..8 {
        match aliases.get(name, true) {
            Some(("str", true)) => return true,
            Some((target, true)) if target != name => name = target,
            _ => return false,
        }
    }
    false
}

/// Follow simple aliases after nested items are hoisted and modules flattened.
fn primitive_alias(aliases: &Aliases<'_>, name: &str) -> Option<crate::types::Ty> {
    let mut name = name;
    let mut visited = Vec::new();
    loop {
        if let Some(ty) = crate::types::Ty::prim(name) {
            return Some(ty);
        }
        if visited.contains(&name) {
            return None;
        }
        visited.push(name);
        let (target, true) = aliases.get(name, true)? else { return None };
        name = target;
    }
}

#[cfg(test)]
mod tests {
    use super::rewrite_ctor_values;

    #[test]
    fn associated_types_do_not_hide_standard_variant_constructors() {
        let call = "fn f() { items.map(Bound::Included); }";
        for prefix in ["trait Interval { type Bound; }", "impl Interval for A { type Bound = char; }"] {
            let src = format!("{prefix} {call}");
            assert_eq!(rewrite_ctor_values(&src, true), Some(src.replace("map(Bound::Included)", "map(|__c0| Bound::Included(__c0))")));
        }
        assert_eq!(rewrite_ctor_values(&format!("type Bound = Other; {call}"), true), None);
    }

    #[test]
    fn spaced_wrapper_paths_in_macro_output() {
        for (module, name) in [("num", "Wrapping"), ("num", "Saturating"), ("cmp", "Reverse")] {
            let source = format!("pub use self :: core :: {module} :: {name} ; fn f() {{ items.map({name}); }}");
            let expected = source.replace(&format!("map({name})"), &format!("map(|__c0| {name}(__c0))"));
            assert_eq!(rewrite_ctor_values(&source, true), Some(expected));
            let other = source.replace(module, "Mode");
            assert_eq!(rewrite_ctor_values(&other, true), None);
        }
    }

    #[test]
    fn const_constructor_rewrites_preserve_shared_inference_and_scope() {
        let call = "const fn build() -> Option<u8> { let x = { Some }(1); x }";
        assert_eq!(rewrite_ctor_values(call, false), Some(call.replace("{ Some }", "Some")));
        for other in ["let b = f(2);", "let b = &f;", "let f = alias;", "let b = || f(3);"] {
            let text = format!("const fn build() {{ let f = Some; let a = f(1); {other} }}");
            let lowered = rewrite_ctor_values(&text, false).unwrap_or(text);
            assert!(lowered.contains("let a = f(1)"), "{lowered}");
        }
    }

    #[test]
    fn parenthesized_field_types_stay_types() {
        let source = "struct Value(u8); struct Projection<'a> { field: ({ &'a mut (Value) }), raw: *const (Value), shared: &'a (Value) } fn f() { consume(Value); }";
        let expected = source.replace("consume(Value)", "consume(|__c0| Value(__c0))");
        assert_eq!(rewrite_ctor_values(source, false), Some(expected));
    }

    #[test]
    fn constructor_values_do_not_rewrite_declaration_headers() {
        let source = "trait Project { type Ok; type Err; }\n\
            struct Wrapper<T>(T);\n\
            impl<T, Ok, Err> Wrapper<T> where T: Project<Ok = Ok, Err = Err> {\n\
                fn convert(value: Option<Ok>) -> Option<Result<Ok, Err>> { value.map(Ok) }\n\
            }\n\
            fn take<Ok, Err>(_: Result<Ok, Err>) {}\n";
        let expected = source.replace("map(Ok)", "map(|__c0| Ok(__c0))");
        assert_eq!(rewrite_ctor_values(source, false), Some(expected));
    }

    #[test]
    fn qualified_standard_variant_callbacks_keep_their_paths() {
        for path in ["core::result::Result::Ok", "std::result::Result::Err", "::core::option::Option::Some"] {
            let src = format!("fn f() {{ x.and_then({path}); }}");
            let expected = src.replace(path, &format!("|__c0| {path}(__c0)"));
            assert_eq!(rewrite_ctor_values(&src, true), Some(expected));
        }
        assert_eq!(rewrite_ctor_values("fn f() { x.and_then(other::result::Result::Ok); }", true), None);
    }

    #[test]
    fn variant_values_of_a_let_and_an_array() {
        // (with no `struct` nor `(Some)` in the source for the quick check to find)
        let source = "fn main() { let f = Some; let x = f(5); let g: [fn(u8) -> Result<u8, ()>; 2] = [Ok, Ok]; }";
        let expected = source.replace("= Some;", "= |__c0| Some(__c0);").replace("[Ok, Ok]", "[|__c0| Ok(__c0), |__c0| Ok(__c0)]");
        assert_eq!(rewrite_ctor_values(source, false), Some(expected));
    }

    #[test]
    fn a_slice_of_a_tuple_struct_stays_a_type() {
        let source = "struct Wrapper(u8); fn f(xs: &[Wrapper]) -> [Option<u8>; 1] { let _ = xs; [Some; 1].map(|f| f(1)) }";
        assert_eq!(rewrite_ctor_values(source, false), None);
    }

    #[test]
    fn blanket_display_method_of_a_flattened_type() {
        let source = "struct tokens__Id; struct Other; impl Other { fn to_string(&self) {} } fn f() { items.map(tokens__Id::to_string); }";
        let expected = source.replace("tokens__Id::to_string", "(|__fv| ToString::to_string(__fv))");
        assert_eq!(rewrite_ctor_values(source, true), Some(expected));
        let own = source.replace("impl Other", "impl tokens__Id");
        assert_eq!(rewrite_ctor_values(&own, true), None);
    }

    #[test]
    fn std_conversions_of_several_impls_as_arguments() {
        let source = "fn f(a: Vec<[u8; 2]>) -> Vec<Vec<u8>> { a.into_iter().map(Vec::from).collect() }";
        let expected = source.replace("map(Vec::from)", "map((|__fv| Vec::from(__fv)))");
        assert_eq!(rewrite_ctor_values(source, true), Some(expected));
    }

    #[test]
    fn names_the_program_gives_its_own_types_stay_paths() {
        // (an alias of the name, whose `from` may take two arguments; a type of a variant's name, whose slice `&[Some]`
        // is a type)
        let alias = "struct Custom(u8, u8);\nimpl Custom { fn from(a: u8, b: u8) -> Custom { Custom(a, b) } }\ntype Vec = Custom;\n\
            fn apply(f: fn(u8, u8) -> Custom) -> Custom { f(1, 2) }\nfn main() { let c = apply(Vec::from); }";
        assert!(rewrite_ctor_values(alias, true).is_none_or(|out| !out.contains("__fv")));
        let slice = "struct Some(u8);\nfn main() { let x: &[Some] = &[]; }";
        assert_eq!(rewrite_ctor_values(slice, false), None);
        // (std's own, imported, is still std's)
        let imported = "use std::borrow::Cow;\nfn f(a: Vec<&str>) -> Vec<Cow<str>> { a.into_iter().map(Cow::from).collect() }";
        let expected = imported.replace("map(Cow::from)", "map((|__fv| Cow::from(__fv)))");
        assert_eq!(rewrite_ctor_values(imported, true), Some(expected));
    }

    #[test]
    fn alias_index_preserves_scope_and_first_definition() {
        let s = b"trait T { type A = Inner; type B = Local; } type A = First<u8>; type A = Last; type C = A;";
        let toks = crate::lexer::tokenize(s);
        let aliases = super::Aliases::new(s, &toks);
        assert_eq!(aliases.get("A", true), Some(("First", false)));
        assert_eq!(aliases.get("A", false), Some(("Inner", true)));
        assert_eq!(aliases.get("B", true), None);
        assert_eq!(aliases.get("B", false), Some(("Local", true)));
        assert_eq!(aliases.get("C", true), Some(("A", true)));
        assert_eq!(aliases.get("D", false), None);
    }

    #[test]
    fn primitive_alias_chains_ignore_associated_type_definitions() {
        let source = "struct Wrapper;\n\
            trait Types { type Item; }\n\
            impl Types for Wrapper { type Item = u16; }\n\
            type Item = Wrapper;\n\
            type Alias = Item;\n\
            fn callback() { take(Alias::to_be_bytes); }\n";
        assert_eq!(rewrite_ctor_values(source, true), None);
    }
}
