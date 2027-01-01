//! Item summaries (front.rs's `summarize` / `parse_sig` / `lift_closures` / `parse_and_summarize`)
//! done on our own syntax tree (src/parse.rs). tests/ast_summary.rs checks that every file gets the same summaries as the syn version.
//! It depends on no external crates (only parse / types / ast_types / ast_closure / lexer), so zustc itself can compile it too.

use crate::ast_closure;
use crate::ast_types::tysyn;
use crate::lexer::{ItemKind as LexKind, SrcItem};
use crate::parse::{Block, Bound, Expr, Fields, FnSig as PSig, GParam, Generics, Item, ItemKind, Pat, Path, Stmt, Ty as PTy, derive_names, parse_file};
use crate::types::{
    AdtFieldBounds, AssocSyn, CONST_GENERIC, ClosureSyn, IMPL_RET, OPAQUE_NESTED, OPAQUE_RET, Owner, SigSyn, Summary, Ty, TySyn, VariantKind, VariantSyn,
};

pub type R<T> = Result<T, String>;

fn err<T>(msg: &str) -> R<T> {
    Err(msg.to_string())
}

/// Attribute text with whitespace removed (`#[derive(Debug,Clone)]`)
fn compact(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Whether `#[name]` or `#[unsafe(name)]` is present
fn has_attr(attrs: &[String], name: &str) -> bool {
    attrs.iter().any(|a| {
        let c = compact(a);
        c == format!("#[{name}]") || c.starts_with(&format!("#[{name}(")) || c.starts_with(&format!("#[{name}=")) || c == format!("#[unsafe({name})]")
    })
}

fn target_features(attrs: &[String]) -> Option<Box<Vec<String>>> {
    let mut features = Vec::new();
    for attr in attrs.iter().filter(|attr| attr.contains("target_feature")) {
        let Ok(tokens) = crate::parse::tokenize(attr) else { continue };
        if tokens.get(2).is_none_or(|token| token.text != "target_feature") {
            continue;
        }
        for pair in tokens.windows(3).filter(|pair| pair[0].text == "enable" && pair[1].text == "=") {
            if let Some(list) = crate::cfg::str_value(&pair[2].text) {
                features.extend(list.split(',').map(str::trim).filter(|feature| !feature.is_empty()).map(str::to_owned));
            }
        }
    }
    (!features.is_empty()).then(|| Box::new(features))
}

/// The std crate a derive's path names `name` right under, `#[derive(core::name)]` / `#[derive(::std::name)]`
#[cold]
fn derive_root_of(attrs: &[String], name: &str) -> Option<&'static str> {
    for a in attrs {
        let c = compact(a);
        let Some(inner) = c.find("derive(").and_then(|i| c[i + 7..].strip_suffix(")]")) else { continue };
        for part in inner.split(',') {
            let p = part.strip_prefix("::").unwrap_or(part);
            if let Some(k) = ["core", "std", "alloc"].into_iter().find(|k| p.strip_prefix(k).and_then(|r| r.strip_prefix("::")) == Some(name)) {
                return Some(k);
            }
        }
    }
    None
}

/// The integer type of `#[repr(u8)]` / `#[repr(C, i16)]`
fn int_repr(attrs: &[String]) -> Option<String> {
    for a in attrs {
        let c = compact(a);
        let Some(inner) = c.strip_prefix("#[repr(").and_then(|x| x.strip_suffix(")]")) else { continue };
        for part in inner.split(',') {
            if matches!(part, "u8" | "u16" | "u32" | "u64" | "u128" | "i8" | "i16" | "i32" | "i64" | "i128" | "usize" | "isize") {
                return Some(part.to_string());
            }
        }
    }
    None
}

/// `#[repr(packed)]` / `#[repr(packed(N))]` / `#[repr(align(N))]`: "packed:N" / "align:N" (Summary's reprs keeps them
/// beside the integer type of an enum), and "C" for `#[repr(C)]`. N is an unsuffixed integer literal (`16`, `0x10`,
/// `1_024`), a power of two up to 2^29 (E0589)
fn layout_reprs(attrs: &[String]) -> R<Vec<String>> {
    let value = |x: &str| -> R<u32> {
        let x = x.replace('_', "");
        let (digits, radix) = match x.get(..2) {
            Some("0x") => (&x[2..], 16),
            Some("0o") => (&x[2..], 8),
            Some("0b") => (&x[2..], 2),
            _ => (x.as_str(), 10),
        };
        let Ok(n) = u64::from_str_radix(digits, radix) else {
            return err("invalid alignment value: not an unsuffixed integer (E0589)");
        };
        if n > 1 << 29 {
            return err("invalid alignment value: larger than 2^29 (E0589)");
        }
        if !n.is_power_of_two() {
            return err("invalid alignment value: not a power of two (E0589)");
        }
        Ok(n as u32)
    };
    let mut v = vec![];
    for a in attrs {
        let c = compact(a);
        let Some(inner) = c.strip_prefix("#[repr(").and_then(|x| x.strip_suffix(")]")) else { continue };
        for part in inner.split(',') {
            if part == "C" {
                v.push("C".to_string());
            } else if part == "packed" {
                v.push("packed:1".to_string());
            } else if let Some(n) = part.strip_prefix("packed(").and_then(|x| x.strip_suffix(')')) {
                v.push(format!("packed:{}", value(n)?));
            } else if let Some(n) = part.strip_prefix("align(").and_then(|x| x.strip_suffix(')')) {
                v.push(format!("align:{}", value(n)?));
            }
        }
    }
    Ok(v)
}

/// The name in `#[link_name = "malloc"]`
fn link_name(attrs: &[String]) -> Option<String> {
    symbol_name(attrs, "link_name")
}

fn export_name(attrs: &[String]) -> Option<String> {
    symbol_name(attrs, "export_name")
}

fn symbol_name(attrs: &[String], key: &str) -> Option<String> {
    for attr in attrs.iter().filter(|a| a.contains(key)) {
        let attr = crate::cfg::blank_comments(attr);
        let Some(inner) = attr.strip_prefix('#').and_then(|a| a.trim_start().strip_prefix('['))
            .and_then(|a| a.strip_suffix(']')) else { continue };
        let inner = inner.trim();
        let inner = inner.strip_prefix("unsafe").and_then(|a| a.trim_start().strip_prefix('('))
            .and_then(|a| a.strip_suffix(')')).unwrap_or(inner);
        let Some((name, value)) = inner.split_once('=') else { continue };
        if name.trim() == key {
            return crate::macro_text::literal_string(value);
        }
    }
    None
}

fn self_of(name: &str, generics: &[String]) -> TySyn {
    if generics.is_empty() {
        TySyn::Named(name.to_string())
    } else {
        TySyn::App(name.to_string(), generics.iter().map(|g| TySyn::Named(g.clone())).collect())
    }
}

/// A discriminant that is an integer literal, negated or in parentheses / a block (`3`, `-1`, `{ 3 }`)
fn lit_discr(e: &Expr) -> bool {
    match e {
        Expr::Lit(t, _) => t.starts_with(|c: char| c.is_ascii_digit()),
        Expr::Unary(op, x, _) if op == "-" => lit_discr(x),
        Expr::Paren(x) => lit_discr(x),
        Expr::Block(_, _, b) if b.stmts.len() == 1 => matches!(&b.stmts[0], crate::parse::Stmt::Expr(x, false) if lit_discr(x)),
        _ => false,
    }
}

pub fn const_int(e: &Expr) -> R<i64> {
    match e {
        Expr::Lit(t, _) if t.starts_with(|c: char| c.is_ascii_digit()) => {
            let t: String = t.chars().filter(|&c| c != '_').collect();
            let (radix, body) = match t.get(..2) {
                Some("0x") => (16, &t[2..]),
                Some("0o") => (8, &t[2..]),
                Some("0b") => (2, &t[2..]),
                _ => (10, &t[..]),
            };
            // (a type suffix: `5u8`, `0xFFi64`)
            let digits: String = body.chars().take_while(|c| c.is_digit(radix)).collect();
            u64::from_str_radix(&digits, radix).map(|v| v as i64).map_err(|e| e.to_string())
        }
        Expr::Unary(op, x, _) if op == "-" => Ok(const_int(x)?.wrapping_neg()),
        Expr::Unary(op, x, _) if op == "!" => Ok(!const_int(x)?),
        Expr::Paren(x) => const_int(x),
        Expr::Cast(x, _) => const_int(x),
        // (`{ 3 }`)
        Expr::Block(_, _, b) if b.stmts.len() == 1 => match &b.stmts[0] {
            crate::parse::Stmt::Expr(x, false) => const_int(x),
            _ => err("only integer literals are supported as discriminants"),
        },
        // (an array literal's length: a macro's count of its repetitions, bindgen's `[(Self, u64); [$($minor,)*].len()]`)
        Expr::MethodCall(x, m, g, args, _) if m == "len" && g.is_empty() && args.is_empty() => match &**x {
            Expr::Array(items) => Ok(items.len() as i64),
            Expr::Repeat(_, n) => const_int(n),
            _ => err("only integer literals are supported as discriminants"),
        },
        // Macros can count repetitions with <[&str]>::len(&[stringify!(...), ...]).
        // Only fold the inherent slice method and literal elements of the declared type.
        Expr::Call(f, args) if let Expr::Path(Some(q), p) = &**f
            && let PTy::Slice(element) = &**q
            && matches!(p.segs.as_slice(), [m] if m.name == "len" && m.args.is_empty())
            && let [Expr::Ref(false, array)] = args.as_slice()
            && let Expr::Array(items) = &**array =>
        {
            let ty = tysyn(element, None)?;
            let hint = match ty { TySyn::Prim(t) if t.is_int() => Some(t), _ => None };
            for item in items {
                match item {
                    Expr::Lit(t, _) if lit_ty(t, hint).as_ref() == Some(&ty) => {
                        if let Some(int) = hint {
                            let bits = int.bits() - u32::from(int.signed());
                            if crate::ast_types::lit_u128(t).is_none_or(|n| bits < 128 && n >= (1u128 << bits)) {
                                return err("literal out of range for the slice element type");
                            }
                        }
                    }
                    Expr::Macro(path, _, _) if matches!(path.segs.as_slice(), [s] if s.name == "stringify")
                        && matches!(&ty, TySyn::Ref(false, inner) if **inner == TySyn::Str) => {}
                    _ => return err("expected a literal of the slice element type"),
                }
            }
            Ok(items.len() as i64)
        }
        // Constructing a capture-free closure does not execute its body.
        Expr::Match(value, arms) if let Expr::Closure(_, _, _, body, _) = &**value
            && matches!(**body, Expr::Lit(..))
            && let [arm] = arms.as_slice() && arm.guard.is_none()
            && matches!(arm.pat, crate::parse::Pat::Wild | crate::parse::Pat::Ident(_, _, _, None)) => const_int(&arm.body),
        Expr::Binary(op, a, b, _) => {
            let (a, b) = (const_int(a)?, const_int(b)?);
            Ok(match op.as_str() {
                "+" => a.wrapping_add(b),
                "-" => a.wrapping_sub(b),
                "*" => a.wrapping_mul(b),
                "/" if b != 0 => a.wrapping_div(b),
                "%" if b != 0 => a.wrapping_rem(b),
                // (a shift by the width or more is no value of i64's: an error, for the caller's own evaluation of the
                // expression at its type (`[u8; 1 << 70]`, E0080))
                "<<" => u32::try_from(b).ok().and_then(|b| a.checked_shl(b)).ok_or_else(|| "attempt to shift left with overflow".to_string())?,
                ">>" => u32::try_from(b).ok().and_then(|b| a.checked_shr(b)).ok_or_else(|| "attempt to shift right with overflow".to_string())?,
                "|" => a | b,
                "&" => a & b,
                "^" => a ^ b,
                _ => return err("only integer literals are supported as discriminants"),
            })
        }
        _ => err("only integer literals are supported as discriminants"),
    }
}

/// Bound names (the same rules as front.rs's bound_names)
pub fn bound_names(bs: &[Bound]) -> R<Vec<String>> {
    let mut v = Vec::new();
    for b in bs {
        match b {
            // `?Sized` only relaxes a constraint, so it is not counted
            Bound::Trait(true, _) => {}
            Bound::Trait(false, p) => {
                let last = p.segs.last().ok_or("empty bound")?;
                // (`iter::FromIterator<char>` skips the module part)
                if last.fn_args.is_some() || !last.args.is_empty() {
                    v.push(last.text.clone());
                } else {
                    v.push(last.name.clone());
                }
            }
            Bound::Lifetime(_) => {}
        }
    }
    Ok(v)
}

/// The primitive types' names
const PRIM_NAMES: &[&str] = &["i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64", "bool", "char", "str"];

/// text with each whole word `from` (not after a `::`) written `to`
fn rename_word(text: &str, from: &str, to: &str) -> String {
    let b = text.as_bytes();
    let id = |c: u8| c == b'_' || c.is_ascii_alphanumeric() || c >= 0x80;
    let mut out = String::with_capacity(text.len() + 1);
    let mut last = 0;
    for (i, _) in text.match_indices(from) {
        if (i == 0 || !(id(b[i - 1]) || b[i - 1] == b':')) && b.get(i + from.len()).is_none_or(|&c| !id(c)) {
            out.push_str(&text[last..i]);
            out.push_str(to);
            last = i + from.len();
        }
    }
    out.push_str(&text[last..]);
    out
}

/// Whether the text writes the keyword `impl` (a whole word; not the raw identifier `r#impl`)
fn impl_keyword_in(t: &str) -> bool {
    let b = t.as_bytes();
    // (a byte of a non-ASCII character continues an identifier too: `implé` is no `impl`)
    let id = |c: u8| c == b'_' || c.is_ascii_alphanumeric() || c >= 0x80;
    t.match_indices("impl").any(|(i, _)| (i == 0 || !(id(b[i - 1]) || b[i - 1] == b'#')) && b.get(i + 4).is_none_or(|&c| !id(c)))
}

fn const_param_type(t: &PTy) -> Option<&str> {
    let PTy::Path(None, path) = t else { return None };
    if path.segs.iter().any(|s| !s.args.is_empty() || s.fn_args.is_some()) {
        return None;
    }
    match path.segs.as_slice() {
        [s] => Some(&s.name),
        [root, module, s] if matches!(root.name.as_str(), "core" | "std") => match module.name.as_str() {
            "primitive" if Ty::prim(&s.name).is_some() => Some(&s.name),
            "ffi" if crate::ast_types::ffi_alias(&s.name).is_some() => Some(&s.name),
            _ => None,
        },
        _ => None,
    }
}

fn collect_generics(g: &Generics, out: &mut Vec<(String, Vec<String>)>, enforced: Option<&[String]>) -> R<()> {
    // (`T: Iterator<Item = impl Foo>`)
    collect_generics_for_owner(g, out, enforced, None)
}

fn collect_generics_for_owner(g: &Generics, out: &mut Vec<(String, Vec<String>)>, enforced: Option<&[String]>, owner: Option<&Owner>) -> R<()> {
    for p in &g.params {
        if let GParam::Ty(_, bs, _) = p {
            for b in bs {
                if let Bound::Trait(_, bp) = b {
                    // (one written `impl`: an associated type bound, `Iterator<Item: Copy>`, is parsed as `Item = impl Copy`
                    // and is allowed there)
                    if bp.segs.iter().any(seg_writes_impl) {
                        return err("`impl Trait` is not allowed in generics");
                    }
                }
            }
        }
    }
    // (E0403 and the parser's checks on the parameter list)
    let mut seen: Vec<&str> = vec![];
    let mut after_ty = false;
    for p in &g.params {
        let n = match p {
            GParam::Lifetime(l) => {
                if after_ty {
                    return err("lifetime parameters must be declared prior to type and const parameters");
                }
                if l == "'self" || l == "'static" || l == "'_" {
                    return Err(format!("lifetimes cannot use keyword names (`{l}`)"));
                }
                l.as_str()
            }
            GParam::Ty(n, _, _) | GParam::Const(n, ..) => {
                after_ty = true;
                // (a named type may be an alias; Program checks it once the aliases are collected)
                if let GParam::Const(_, t, _) = p {
                    let ok = const_param_type(t).is_some_and(|decl| {
                        !g.params.iter().any(|p| matches!(p, GParam::Ty(n, ..) if n == decl))
                            && !out.iter().any(|(n, _)| n == decl)
                    });
                    if !ok {
                        let tn = ty_compact(t);
                        let tn = if tn.is_empty() { "this type".to_string() } else { format!("`{tn}`") };
                        return Err(format!("{tn} is forbidden as the type of a const generic parameter"));
                    }
                }
                if n == "Self" {
                    return err("unexpected keyword `Self` in generic parameters");
                }
                n.as_str()
            }
        };
        if seen.contains(&n) {
            return Err(format!("the name `{n}` is already used for a generic parameter in this item's generic parameters"));
        }
        seen.push(n);
    }
    for p in &g.params {
        match p {
            GParam::Lifetime(_) => {}
            GParam::Ty(n, bs, _) => out.push((n.clone(), bound_names(bs)?)),
            // (`const B: bool`: the parameter's type when it is not usize, as `__const:bool` after the mark)
            GParam::Const(n, t, _) => out.push((n.clone(), match const_param_type(t) {
                Some(decl) if decl != "usize" => vec![CONST_GENERIC.to_string(), format!("{CONST_GENERIC}:{decl}")],
                _ => vec![CONST_GENERIC.to_string()],
            })),
        }
    }
    if let Some(e) = enforced.and_then(|outer| ambiguous_bounds(g, outer)) {
        return Err(e);
    }
    for (t, bs) in &g.preds {
        // (Bounds on anything other than type parameters are skipped)
        let PTy::Path(None, p) = t else { continue };
        if p.global || p.segs.len() != 1 || !p.segs[0].args.is_empty() || p.segs[0].fn_args.is_some() {
            continue;
        }
        // (Lifetime predicates `'a: 'b`)
        if p.segs[0].name.starts_with('\'') {
            continue;
        }
        // In a blanket impl for T, a method's `where Self: Sized`
        // strengthens T for this method only. Self is not T in an
        // impl for a wrapper such as Box<T> or for a reference.
        let id = match (p.segs[0].name.as_str(), owner) {
            ("Self", Some(o)) if !o.is_trait => match &o.self_ty {
                TySyn::Named(n) if o.generics.iter().any(|(name, _)| name == n) => n.as_str(),
                _ => "Self",
            },
            (id, _) => id,
        };
        let bs = bound_names(bs)?;
        match out.iter_mut().find(|g| g.0 == id) {
            Some(g) => g.1.extend(bs),
            // (a bound on a concrete type, `where i32: Add<T>`: Program checks that the type exists (where_types))
            None => {}
        }
    }
    Ok(())
}

/// Compare the tokens of a bound with its lifetime names erased. Literal contents,
/// array lengths and const expressions retain their original tokens.
fn lifetime_key(src: &str) -> Option<Vec<String>> {
    Some(crate::parse::tokenize(src).ok()?.into_iter().map(|t| {
        if t.kind == crate::parse::TokKind::Lifetime { "'_".into() } else { t.text }
    }).collect())
}

/// E0283: two bounds of one trait on one type that differ in lifetimes only (`T: Tr<'a> + Tr<'b>`, `where &'a ():
/// Foo, &'static (): Foo`, `for<'x> Tr<'x> + Tr<'a>`): rustc's selection does not tell where clauses apart by
/// regions, so proving either is ambiguous. Reported at the first that is not under a binder of its own, as rustc does
/// (lifetimes/issue-34979.rs). Explicit associated type bindings are left to projection checking
fn ambiguous_bounds(g: &Generics, outer_lts: &[String]) -> Option<String> {
    // (only where two trait bounds name one trait: most generics have none, and nothing is written out for them)
    let mut names: Vec<&str> = vec![];
    let bounds = g.params.iter().filter_map(|p| if let GParam::Ty(_, bs, _) = p { Some(bs.as_slice()) } else { None }).chain(g.preds.iter().map(|(_, bs)| bs.as_slice()));
    let mut twice = false;
    for b in bounds.flatten() {
        if let Bound::Trait(false, p) = b {
            if let Some(last) = p.segs.last() {
                if names.contains(&last.name.as_str()) {
                    twice = true;
                    break;
                }
                names.push(last.name.as_str());
            }
        }
    }
    if !twice {
        return None;
    }
    let declared = |l: &str| l == "'static" || l == "'_" || outer_lts.iter().any(|n| n == l)
        || g.params.iter().any(|p| matches!(p, GParam::Lifetime(n) if n == l));
    let mut seen: Vec<(_, String, crate::parse::Pos, bool)> = Vec::new();
    let subjects = g.params.iter().filter_map(|p| if let GParam::Ty(n, bs, _) = p { Some((n.clone(), n.as_str(), bs.as_slice(), Vec::new(), false)) } else { None })
        .chain(g.preds.iter().enumerate().map(|(idx, (t, bs))| {
            let mut lts = Vec::new();
            let (original, higher_ranked) = g.predicate_subjects.iter().find(|(i, ..)| *i == idx)
                .map_or(("", false), |(_, text, hr)| (text.as_str(), *hr));
            if original.is_empty() {
                named_lifetimes_deep(t, &mut lts, 0);
            } else if let Ok(tokens) = crate::parse::tokenize(original) {
                lts.extend(tokens.into_iter().filter(|t| t.kind == crate::parse::TokKind::Lifetime && declared(&t.text)).map(|t| t.text));
            }
            (crate::parse::ty_text(t), original, bs.as_slice(), lts, higher_ranked)
        }));
    for (subj, original, bs, subj_lts, subject_hr) in subjects {
        if subj.starts_with('\'') { continue; }
        let original = if original.is_empty() { subj.as_str() } else { original };
        let shown = if subj.contains("fn(") || subj.contains("; N]") || subj.contains("{const}") { original } else { subj.as_str() };
        for b in bs {
            let Bound::Trait(false, p) = b else { continue };
            let Some(last) = p.segs.last() else { continue };
            if last.args.iter().any(|a| matches!(a, crate::parse::GArg::Bind(..))) {
                continue;
            }
            let bound = crate::parse::path_text(p);
            if matches!(bound.trim_start_matches("::"), "Sized" | "core::marker::Sized" | "std::marker::Sized") { continue; }
            let written = format!("{shown}: {bound}");
            if !written.contains('\'') {
                continue;
            }
            let path = p.segs.iter().map(|seg| seg.text.as_str()).collect::<Vec<_>>().join("::");
            let key = (lifetime_key(original)?, p.global, lifetime_key(&path)?);
            let mut lts = Vec::new();
            crate::regions::path_lts(p, &mut lts);
            if lts.is_empty() && subj_lts.is_empty() && !subject_hr { continue; }
            let hr = subject_hr || lts.iter().chain(&subj_lts).any(|l| !declared(l));
            // Two higher-ranked requirements can coexist even when their bound
            // lifetimes have different equality patterns (Tr<'a, 'a> and Tr<'x, 'y>).
            if let Some((_, w0, at0, hr0)) = seen.iter().find(|(k, w, _, h)| *k == key && *w != written && !(hr && *h)) {
                let (at, shown) = if *hr0 && !hr { (p.pos, written.clone()) } else { (*at0, w0.clone()) };
                let m = format!("type annotations needed: cannot satisfy `{shown}` (E0283)");
                return Some(if at.line != 0 { format!("{}:{}: {m}", at.line, at.col + 1) } else { m });
            }
            seen.push((key, written, p.pos, hr));
        }
    }
    None
}

/// The names of the concrete types bounded in the where clauses of an item (`where u64: Sized` → u64 is not a
/// parameter): Program checks that each names a type. Primitive types are left out
fn where_types(item: &Item, owner: Option<&Owner>, out: &mut Vec<String>) {
    let g = match &item.kind {
        ItemKind::Fn(fs, _) => &fs.generics,
        ItemKind::Struct(_, g, _) | ItemKind::Enum(_, g, _) | ItemKind::Union(_, g, _) | ItemKind::Impl(g, ..) | ItemKind::Trait(_, g, ..) => g,
        _ => return,
    };
    for (t, _) in &g.preds {
        let PTy::Path(None, p) = t else { continue };
        if p.global || p.segs.len() != 1 || !p.segs[0].args.is_empty() || p.segs[0].fn_args.is_some() {
            continue;
        }
        let n = p.segs[0].name.as_str();
        if n.starts_with('\'') || n == "Self" || n == "str" || Ty::prim(n).is_some() || crate::ast_types::ffi_alias(n).is_some() {
            continue;
        }
        let param = g.params.iter().any(|q| matches!(q, GParam::Ty(x, ..) | GParam::Const(x, ..) if x == n));
        if param || owner.is_some_and(|o| o.generics.iter().any(|x| x.0 == n)) || out.iter().any(|x| x == n) {
            continue;
        }
        out.push(n.to_string());
    }
}

/// The plain trait bounds (one-segment paths without arguments, not `?Sized`) on a struct / enum's parameters
fn relaxes_sized(bounds: &[Bound]) -> bool {
    bounds.iter().any(|bound| matches!(bound, Bound::Trait(true, path)
        if path.segs.last().is_some_and(|seg| seg.name == "Sized")))
}

/// The type parameters declared `?Sized` (in the parameter list or a where clause)
fn adt_unsized(g: &Generics) -> Vec<String> {
    let mut v: Vec<String> = g.params.iter().filter_map(|p| match p {
        GParam::Ty(n, bs, _) if relaxes_sized(bs) => Some(n.clone()),
        _ => None,
    }).collect();
    for (t, bs) in &g.preds {
        if let PTy::Path(None, tp) = t {
            if tp.segs.len() == 1 && relaxes_sized(bs) && !v.contains(&tp.segs[0].name) {
                v.push(tp.segs[0].name.clone());
            }
        }
    }
    v
}

/// A one-segment bound without arguments but its associated types' (`Wf`, `Wf<Assoc = U>`): adt_bounds keeps its
/// trait, which a type without an impl of it lacks with any binding (methods/bad-wf-when-selecting-method)
fn bindings_only(bp: &Path) -> bool {
    bp.segs.len() == 1 && bp.segs[0].fn_args.is_none() && bp.segs[0].args.iter().all(|a| matches!(a, crate::parse::GArg::Bind(..)))
}

/// The bounds of the parameters, on the parameter or in its where clause, that adt_bounds does not keep as written: one
/// with arguments (`AsRef<str>`, `Iterator<Item = U>`, `Fn(u8) -> R`, which relate an input to an output type), or with
/// a path (`fmt::Display`), without its module's
fn adt_signature_bounds(g: &Generics) -> Vec<(String, String)> {
    let signature = |b: &Bound| {
        let Bound::Trait(false, bp) = b else { return None };
        let seg = bp.segs.last()?;
        (seg.fn_args.is_some() || !seg.args.is_empty()).then(|| seg.text.clone()).or_else(|| (bp.segs.len() > 1).then(|| seg.name.clone()))
    };
    let mut v = Vec::new();
    for p in &g.params {
        if let GParam::Ty(n, bs, _) = p {
            v.extend(bs.iter().filter_map(signature).map(|b| (n.clone(), b)));
        }
    }
    for (t, bs) in &g.preds {
        let PTy::Path(None, tp) = t else { continue };
        if let [s] = tp.segs.as_slice()
            && s.args.is_empty()
            && g.params.iter().any(|p| matches!(p, GParam::Ty(pn, ..) if *pn == s.name))
        {
            v.extend(bs.iter().filter_map(signature).map(|b| (s.name.clone(), b)));
        }
    }
    v
}

fn adt_bounds(g: &Generics) -> Vec<(String, Vec<String>)> {
    let mut v = Vec::new();
    for p in &g.params {
        // Preserve the declared type of each const parameter, including usize.
        if let GParam::Const(n, t, _) = p {
            if let Some(decl) = const_param_type(t) {
                v.push((n.clone(), vec![format!("{CONST_GENERIC}:{decl}")]));
            }
        }
        if let GParam::Ty(n, bs, _) = p {
            let trs: Vec<String> = bs
                .iter()
                .filter_map(|b| match b {
                    Bound::Trait(false, bp) if bindings_only(bp) => Some(bp.segs[0].name.clone()),
                    _ => None,
                })
                .collect();
            if !trs.is_empty() {
                v.push((n.clone(), trs));
            }
        }
    }
    // (`where T: Tr`: the same, for a parameter named by a one-segment path)
    for (t, bs) in &g.preds {
        let PTy::Path(None, tp) = t else { continue };
        if tp.segs.len() != 1 || !tp.segs[0].args.is_empty() {
            continue;
        }
        let n = &tp.segs[0].name;
        if n == "Self" {
            let traits: Vec<_> = bs.iter().filter_map(|b| {
                let Bound::Trait(false, path) = b else { return None };
                let [seg] = path.segs.as_slice() else { return None };
                (seg.args.is_empty() && seg.fn_args.is_none()).then(|| seg.name.clone())
            }).collect();
            if !traits.is_empty() { v.push((n.clone(), traits)); }
            continue;
        }
        if !g.params.iter().any(|p| matches!(p, GParam::Ty(pn, ..) if pn == n)) {
            continue;
        }
        let trs: Vec<String> = bs
            .iter()
            .filter_map(|b| match b {
                Bound::Trait(false, bp) if bindings_only(bp) => Some(bp.segs[0].name.clone()),
                _ => None,
            })
            .collect();
        if trs.is_empty() {
            continue;
        }
        match v.iter_mut().find(|x| &x.0 == n) {
            Some(e) => e.1.extend(trs),
            None => v.push((n.clone(), trs)),
        }
    }
    v
}

/// Keep a projection justified by a where-clause on a borrowed type symbolic
/// after region erasure. The assumption belongs only to this declaration.
fn adt_field_type(g: &Generics, t: &PTy, self_ty: &TySyn) -> R<TySyn> {
    let mut ty = tysyn(t, Some(self_ty))?;
    if let PTy::Path(Some(subject), _) = t
        && let PTy::Ref(Some(lt), _, _) = subject.as_ref()
        && g.params.iter().any(|p| matches!(p, GParam::Lifetime(l) if l == lt))
        && let TySyn::Assoc(_, member) = &mut ty
        && let (_, Some(tr)) = crate::ast_types::split_trait_assoc(member)
        && g.preds.iter().any(|(base, bounds)| {
            crate::parse::ty_text(base) == crate::parse::ty_text(subject)
                && bounds.iter().any(|b| matches!(b, Bound::Trait(false, path) if crate::parse::path_text(path) == tr))
        })
    {
        member.insert_str(0, "#where:");
    }
    Ok(ty)
}

fn adt_field_bounds<'a>(g: &Generics, mut fields: impl Iterator<Item = &'a TySyn>) -> Option<Box<AdtFieldBounds>> {
    fn has_projection(ty: &TySyn) -> bool {
        match ty {
            TySyn::Assoc(base, member) => {
                matches!(&**base, TySyn::Named(_)) && !member.contains(['#', ':'])
                    || matches!(crate::ast_types::gat_name(member), Some((_, 0)))
                    || has_projection(base)
            }
            TySyn::Ref(_, inner) | TySyn::Ptr(_, inner) | TySyn::Slice(inner) | TySyn::Array(inner, _) => {
                has_projection(inner)
            }
            TySyn::App(_, types) | TySyn::Tuple(types) | TySyn::FnPtr(types, _) => types.iter().any(has_projection),
            _ => false,
        }
    }
    if g.params.is_empty() || !fields.any(has_projection) {
        return None;
    }
    let mut params = Vec::new();
    collect_generics(g, &mut params, None).ok()?;
    params.retain(|(_, bounds)| !bounds.is_empty());
    (!params.is_empty()).then(|| Box::new(AdtFieldBounds { params }))
}

/// The default of each parameter of adt_params (`F = fn() -> T`; a const parameter's as its argument would be,
/// `const N: usize = DEFAULT` as `[(); DEFAULT]`), by place; empty when none has one
fn adt_defaults(g: &Generics, names: &[String], self_ty: Option<&TySyn>) -> R<Vec<Option<TySyn>>> {
    if !g.params.iter().any(|p| matches!(p, GParam::Ty(_, _, Some(_)) | GParam::Const(_, _, Some(_)))) {
        return Ok(vec![]);
    }
    let mut v = vec![None; names.len()];
    for p in &g.params {
        let (n, d) = match p {
            GParam::Ty(n, _, Some(d)) => (n, tysyn(d, self_ty)?),
            // (one zustc cannot read stays without a default: a use that leaves it out is an error, as before)
            GParam::Const(n, _, Some(d)) => match crate::ast_types::const_arg_syn(d) {
                Ok(t) => (n, t),
                Err(_) => continue,
            },
            _ => continue,
        };
        if let Some(k) = names.iter().position(|x| x == n) {
            v[k] = Some(d);
        }
    }
    Ok(v)
}

fn adt_params(g: &Generics) -> R<Vec<String>> {
    let mut v = Vec::new();
    collect_generics(g, &mut v, Some(&[]))?;
    Ok(v.into_iter().map(|x| x.0).collect())
}

/// Replace the projections on the parameters (`T::Assoc`) in a type by `_`
fn strip_projections(t: &mut PTy, params: &[&str]) {
    use crate::parse::GArg;
    fn path(p: &mut Path, params: &[&str]) {
        for segment in &mut p.segs {
            for arg in &mut segment.args {
                if let GArg::Ty(t) | GArg::Bind(_, t) = arg {
                    strip_projections(t, params);
                }
            }
            if let Some((args, ret)) = &mut segment.fn_args {
                args.iter_mut().for_each(|t| strip_projections(t, params));
                if let Some(ret) = ret {
                    strip_projections(ret, params);
                }
            }
        }
    }
    match t {
        PTy::Path(Some(_), _) => *t = PTy::Infer,
        PTy::Path(None, p) if p.segs.len() > 1 && params.contains(&p.segs[0].name.as_str()) => *t = PTy::Infer,
        PTy::Path(None, p) => path(p, params),
        PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => strip_projections(i, params),
        PTy::Tuple(ts) => ts.iter_mut().for_each(|t| strip_projections(t, params)),
        PTy::Fn(args, ret, _) => {
            args.iter_mut().for_each(|t| strip_projections(t, params));
            strip_projections(ret, params);
        }
        PTy::Dyn(bounds) => {
            for bound in bounds {
                if let Bound::Trait(_, p) = bound {
                    path(p, params);
                }
            }
        }
        _ => {}
    }
}

/// The traits written as bounds of associated types in a bound's path (`A<T: C>`, `A<T: Iterator<Item: D>>`), each
/// as `name@line:col` of its path (the last segment's name)
fn assoc_bound_traits(p: &crate::parse::Path, out: &mut Vec<String>, depth: u32) {
    if depth > 8 {
        return;
    }
    for a in p.segs.iter().flat_map(|s| &s.args) {
        if let crate::parse::GArg::Bind(_, PTy::Impl(bs)) = a {
            for b in bs {
                if let Bound::Trait(false, q) = b {
                    if let Some(s) = q.segs.last().filter(|_| q.pos.line != 0) {
                        out.push(format!("{}@{}:{}", s.name, q.pos.line, q.pos.col + 1));
                    }
                    assoc_bound_traits(q, out, depth + 1);
                }
            }
        }
    }
}

/// Whether t names `Self` in an invariant place: under `&mut`, `*mut`, a cell or lock of std's, or a trait object's
/// arguments (inv: t itself is in one)
fn self_invariantly(t: &PTy, inv: bool) -> bool {
    use crate::parse::GArg;
    match t {
        PTy::Path(q, p) => {
            if inv && q.is_none() && p.segs.len() == 1 && p.segs[0].name == "Self" && p.segs[0].args.is_empty() {
                return true;
            }
            let cell = p.segs.last().is_some_and(|s| matches!(s.name.as_str(), "Cell" | "RefCell" | "UnsafeCell" | "SyncUnsafeCell" | "Mutex" | "RwLock" | "OnceCell" | "OnceLock"));
            p.segs.iter().any(|s| s.args.iter().any(|a| matches!(a, GArg::Ty(t) | GArg::Bind(_, t) if self_invariantly(t, inv || cell))))
        }
        PTy::Ref(_, m, i) | PTy::Ptr(m, i) => self_invariantly(i, inv || *m),
        PTy::Slice(i) | PTy::Array(i, _) => self_invariantly(i, inv),
        PTy::Tuple(v) => v.iter().any(|x| self_invariantly(x, inv)),
        PTy::Dyn(bs) => bs.iter().any(|b| match b {
            crate::parse::Bound::Trait(_, p) => p.segs.iter().any(|s| {
                s.args.iter().any(|a| matches!(a, GArg::Ty(t) | GArg::Bind(_, t) if self_invariantly(t, true)))
                    || s.fn_args.as_ref().is_some_and(|(ps, r)| ps.iter().chain(r.as_deref()).any(|x| self_invariantly(x, true)))
            }),
            _ => false,
        }),
        _ => false,
    }
}

/// The names of the paths in a type (`Box<dyn Foo>` → Box, Foo)
/// A trait object as rustc shows it in an error: its principal, its auto traits in rustc's order whatever the
/// written one, and its lifetime, `'static` by default (`dyn Bar + Sync + Send` is `(dyn Bar + Send + Sync + 'static)`)
pub fn object_type_display(principal: &str, bounds: &[Bound]) -> String {
    let mut autos: Vec<&str> = bounds
        .iter()
        .filter_map(|b| match b {
            Bound::Trait(false, path) => path.segs.last().map(|s| s.name.as_str()).filter(|name| matches!(*name, "Send" | "Sync" | "Unpin")),
            _ => None,
        })
        .collect();
    autos.sort_unstable();
    autos.dedup();
    let lifetime = bounds.iter().find_map(|b| match b {
        Bound::Lifetime(l) => Some(l.as_str()),
        _ => None,
    });
    let autos: String = autos.iter().map(|name| format!(" + {name}")).collect();
    format!("(dyn {principal}{autos} + {})", lifetime.unwrap_or("'static"))
}

fn ty_names(t: &PTy, out: &mut Vec<String>) {
    ty_path_names(t, out, true);
}

fn ty_path_names(t: &PTy, out: &mut Vec<String>, include_members: bool) {
    match t {
        PTy::Path(q, p) => {
            if let Some(q) = q {
                ty_path_names(q, out, include_members);
            }
            for (i, s) in p.segs.iter().enumerate() {
                // Only the unqualified root can name a parameter. In `S::Error`
                // the member name does not refer to an `Error` parameter.
                if include_members || i == 0 && q.is_none() && !p.global {
                    out.push(s.name.clone());
                }
                for a in &s.args {
                    if let crate::parse::GArg::Ty(t) | crate::parse::GArg::Bind(_, t) = a {
                        ty_path_names(t, out, include_members);
                    }
                }
                if let Some((ps, r)) = &s.fn_args {
                    ps.iter().for_each(|t| ty_path_names(t, out, include_members));
                    if let Some(r) = r {
                        ty_path_names(r, out, include_members);
                    }
                }
            }
        }
        PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => ty_path_names(i, out, include_members),
        PTy::Tuple(ts) => ts.iter().for_each(|t| ty_path_names(t, out, include_members)),
        PTy::Fn(ps, r, _) => {
            ps.iter().for_each(|t| ty_path_names(t, out, include_members));
            ty_path_names(r, out, include_members);
        }
        PTy::Dyn(bs) | PTy::Impl(bs) => {
            for b in bs {
                if let Bound::Trait(_, p) = b {
                    ty_path_names(&PTy::Path(None, p.clone()), out, include_members);
                }
            }
        }
        _ => {}
    }
}

/// The text of a type without whitespace (same as syn's token sequence with whitespace removed: for comparing `PartialEq<[U;N]>`)
fn ty_compact(t: &PTy) -> String {
    match t {
        PTy::Path(None, p) => path_compact(p),
        PTy::Path(Some(q), p) => format!("<{}as{}>", ty_compact(q), path_compact(p)),
        PTy::Ref(l, m, i) => format!("&{}{}{}", l.clone().unwrap_or_default(), if *m { "mut" } else { "" }, ty_compact(i)),
        PTy::Ptr(m, i) => format!("*{}{}", if *m { "mut" } else { "const" }, ty_compact(i)),
        PTy::Slice(i) => format!("[{}]", ty_compact(i)),
        PTy::Array(i, n) => format!("[{};{}]", ty_compact(i), expr_compact(n)),
        PTy::Tuple(v) => {
            let v: Vec<String> = v.iter().map(ty_compact).collect();
            if v.len() == 1 { format!("({},)", v[0]) } else { format!("({})", v.join(",")) }
        }
        PTy::Never => "!".to_string(),
        PTy::Infer => "_".to_string(),
        _ => String::new(),
    }
}

fn path_compact(p: &Path) -> String {
    let mut s = String::new();
    if p.global {
        s.push_str("::");
    }
    for (k, seg) in p.segs.iter().enumerate() {
        if k > 0 {
            s.push_str("::");
        }
        s.push_str(&compact(&seg.text));
    }
    s
}

fn expr_compact(e: &Expr) -> String {
    match e {
        Expr::Lit(t, _) => t.clone(),
        Expr::Path(None, p) => path_compact(p),
        _ => String::new(),
    }
}

/// A fn signature (front.rs's parse_sig)
/// `-> impl Trait + use<..>`: the precise capture list names the function's own parameters
/// A receiver's type (`&Pair<&str, isize>`, `Box<Foo<'_>>`) that writes the impl's self type (by its name) with a
/// lifetime elided in it, where the self type has a region: the position of its path
fn elided_in_self_recv(rt: &PTy, o: &Owner) -> Option<crate::parse::Pos> {
    fn syn_has_ref(t: &TySyn) -> bool {
        match t {
            TySyn::Ref(..) => true,
            TySyn::App(_, ts) | TySyn::Tuple(ts) => ts.iter().any(syn_has_ref),
            TySyn::Array(i, _) | TySyn::Slice(i) | TySyn::Ptr(_, i) => syn_has_ref(i),
            _ => false,
        }
    }
    fn elided(t: &PTy, depth: u32) -> bool {
        if depth > 16 {
            return false;
        }
        match t {
            PTy::Ref(l, _, i) => matches!(l.as_deref(), None | Some("'_")) || elided(i, depth + 1),
            PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => elided(i, depth + 1),
            PTy::Tuple(ts) => ts.iter().any(|t| elided(t, depth + 1)),
            PTy::Path(None, p) => p.segs.iter().all(|s| s.fn_args.is_none()) && p.segs.iter().any(|s| s.args.iter().any(|a| match a {
                crate::parse::GArg::Lifetime(l) => l == "'_",
                crate::parse::GArg::Ty(t) => elided(t, depth + 1),
                _ => false,
            })),
            _ => false,
        }
    }
    // (the self type has a region: a reference in it, or a lifetime of the header's in its slots)
    // (not R_ELIDED_ADT, a path the header writes without lifetimes (`impl<'a> S`), which may have none)
    let self_slots = o.regions.as_deref().map_or(0, |r| r.self_slots.iter().filter(|&&c| c != crate::types::R_ELIDED_ADT).count());
    if self_slots == 0 && !syn_has_ref(&o.self_ty) {
        return None;
    }
    if matches!(o.self_ty, TySyn::Ref(..) | TySyn::Ptr(..)) {
        return None;
    }
    let mut t = rt;
    loop {
        match t {
            PTy::Ref(_, _, i) => t = i,
            // (also the prelude's, renamed `__p_Pin` beside a program's own `Pin`)
            PTy::Path(None, p) if p.segs.len() == 1 && matches!(p.segs[0].name.strip_prefix("__p_").unwrap_or(&p.segs[0].name), "Box" | "Rc" | "Arc" | "Pin") => match p.segs[0].args.first() {
                Some(crate::parse::GArg::Ty(i)) => t = i,
                _ => return None,
            },
            _ => break,
        }
    }
    let PTy::Path(None, p) = t else { return None };
    let [s] = p.segs.as_slice() else { return None };
    let base = o.base.rsplit("::").next().unwrap_or("");
    if s.name != base || s.fn_args.is_some() {
        return None;
    }
    // (`self: Foo` of `impl<'a> Foo<'a>`: its lifetime elided)
    let bare = s.args.is_empty() && self_slots > 0;
    (bare || elided(t, 0)).then_some(p.pos)
}

fn check_impl_ret(sig: &PSig, owner: Option<&Owner>) -> R<()> {
    let Some(PTy::Impl(bs)) = &sig.ret else { return Ok(()) };
    if !bs.iter().any(|b| matches!(b, Bound::Trait(_, p) if p.segs.last().is_some_and(|s| s.name != "use"))) {
        return err("at least one trait must be specified");
    }
    let mut lts: Vec<&str> = vec![];
    let mut tys: Vec<&str> = vec![];
    for p in &sig.generics.params {
        match p {
            GParam::Lifetime(l) => lts.push(l),
            GParam::Ty(n, _, _) | GParam::Const(n, ..) => tys.push(n),
        }
    }
    for b in bs {
        let Bound::Trait(_, p) = b else { continue };
        let Some(s) = p.segs.last().filter(|s| s.name == "use" && p.segs.len() == 1 && !p.global) else { continue };
        let report = |message: String| {
            if p.pos.line != 0 { format!("{}:{}: {message}", p.pos.line, p.pos.col + 1) } else { message }
        };
        let mut captured = Vec::with_capacity(s.args.len());
        let mut seen_non_lifetime = false;
        for a in &s.args {
            let name = match a {
                crate::parse::GArg::Lifetime(l) => {
                    if seen_non_lifetime {
                        return Err(report(format!("lifetime parameter `{l}` must be listed before non-lifetime parameters")));
                    }
                    l
                }
                crate::parse::GArg::Ty(PTy::Path(None, q))
                    if !q.global && matches!(q.segs.as_slice(), [s] if s.args.is_empty() && s.fn_args.is_none()) =>
                {
                    seen_non_lifetime = true;
                    &q.segs[0].name
                }
                _ => return Err(report("expected a lifetime, type or const parameter in `use<...>`".into())),
            };
            if captured.contains(&name.as_str()) {
                return Err(report(format!("cannot capture parameter `{name}` twice")));
            }
            captured.push(name.as_str());
            match a {
                crate::parse::GArg::Lifetime(l) if l == "'_" => {
                    // (fine when an argument has an elided lifetime for it to name, or the arguments name one
                    // lifetime only (`fn f<'a>(x: &'a u8) -> impl Tr + use<'_>`): the elision rules give it)
                    let mut named: Vec<String> = vec![];
                    let elided = sig.recv_ty.is_some()
                        || sig.params.iter().any(|p| {
                            let (mut v, mut e, mut o) = (vec![], false, false);
                            lifetimes(&p.1, &mut v, &mut e, &mut o);
                            named.extend(v);
                            e
                        });
                    named.sort();
                    named.dedup();
                    if !elided && named.len() != 1 {
                        return err("missing lifetime specifier");
                    }
                }
                crate::parse::GArg::Lifetime(l) if l == "'static" => {
                    return err("expected lifetime parameter in `use<...>` precise captures list, found `'static`")
                }
                crate::parse::GArg::Lifetime(l) if !lts.contains(&l.as_str()) && owner.is_none() => {
                    return Err(format!("use of undeclared lifetime name `{l}`"))
                }
                crate::parse::GArg::Ty(PTy::Path(None, q)) if q.segs.len() == 1 => {
                    let n = q.segs[0].name.as_str();
                    if n == "Self" && owner.is_some_and(|o| !o.is_trait) {
                        return err("`Self` can't be captured in `use<...>` precise captures list, since it is an alias");
                    }
                    if !tys.contains(&n) && owner.is_none_or(|o| !o.generics.iter().any(|g| g.0 == n)) {
                        return Err(format!("cannot find type or const parameter `{n}` in this scope"));
                    }
                }
                _ => {}
            }
        }
        for param in &sig.generics.params {
            let (name, kind) = match param {
                GParam::Ty(name, ..) => (name, "type"),
                GParam::Const(name, ..) => (name, "const"),
                GParam::Lifetime(_) => continue,
            };
            if !captured.contains(&name.as_str()) {
                return Err(report(format!("`impl Trait` must mention all {kind} parameters in scope")));
            }
        }
        // (an `impl Trait` argument's type is a parameter in scope no list can name (precise-capturing/apit.rs's
        // `fn f(_: impl Sized) -> impl Sized + use<>`))
        if sig.params.iter().any(|p| has_impl(&p.1, 0)) {
            return Err(report("`impl Trait` must mention all type parameters in scope in `use<...>`".into()));
        }
        // (a lifetime of the fn's or its header's that the other bounds name is captured whatever the list says, so
        // the list must name it: also one of an impl's self type through `Self` (`impl Into<<Self as Tr>::Assoc> +
        // use<>`, precise-capturing/capture-parent-arg.rs); and a trait's method captures each of the trait's own
        // lifetime parameters, which select its impl (precise-capturing/rpitit.rs))
        let hdr = owner.and_then(|o| o.regions.as_deref());
        let mut named: Vec<String> = vec![];
        let mut via_self = false;
        // (`'_` / an elided `&` in the bounds: the lifetime elision gives, captured too)
        let mut elided = false;
        for b in bs {
            match b {
                Bound::Lifetime(l) if l == "'_" => elided = true,
                Bound::Lifetime(l) => named.push(l.clone()),
                Bound::Trait(_, p) if !(p.segs.len() == 1 && p.segs[0].name == "use") => {
                    let t = PTy::Path(None, p.clone());
                    let mut o = false;
                    lifetimes(&t, &mut named, &mut elided, &mut o);
                    via_self |= names_self(&t, 0);
                }
                _ => {}
            }
        }
        // (`fn f(x: &u8) -> impl Sized + '_ + use<>`: elision gives an anonymous lifetime, which only `'_` lists; one
        // a signature names (`&'a self`) is listed by its name)
        if elided && !captured.contains(&"'_") && elided_target_anonymous(sig) {
            return Err(report("`impl Trait` captures lifetime parameter, but it is not mentioned in `use<...>` precise captures list".into()));
        }
        if let Some(r) = hdr {
            match owner {
                Some(o) if o.is_trait => named.extend(r.lts.iter().cloned()),
                Some(_) if via_self => named.extend(r.self_slots.iter().filter_map(|&c| r.lts.get(c as usize).cloned())),
                _ => {}
            }
        }
        let declared = |l: &str| lts.contains(&l) || hdr.is_some_and(|r| r.lts.iter().any(|h| h == l));
        if named.iter().any(|l| declared(l) && !captured.contains(&l.as_str())) {
            return Err(report("`impl Trait` captures lifetime parameter, but it is not mentioned in `use<...>` precise captures list".into()));
        }
        if let Some(owner) = owner {
            for (name, bounds) in &owner.generics {
                if name.starts_with('#') || captured.contains(&name.as_str()) {
                    continue;
                }
                if name == "Self" {
                    return Err(report("`impl Trait` must mention the `Self` type of the trait".into()));
                }
                let kind = if bounds.iter().any(|b| b == CONST_GENERIC) { "const" } else { "type" };
                return Err(report(format!("`impl Trait` must mention all {kind} parameters in scope")));
            }
        }
    }
    Ok(())
}

/// Whether a bound's segment writes `impl Trait` as a type argument or an associated type's value (`S<impl Debug>`,
/// `IntoIterator<Item = impl Iterator>`; not the associated type bound `Item: Copy`, parsed as `Item = impl Copy`)
fn seg_writes_impl(s: &crate::parse::Seg) -> bool {
    use crate::parse::GArg;
    s.args.iter().any(|a| matches!(a, GArg::Bind(_, PTy::Impl(_)) | GArg::Ty(PTy::Impl(_)))) && impl_keyword_in(&s.text)
}

/// A fn's generics with each `impl Trait` its parameters' bounds write as a type argument (`T: S<impl Debug>`) or
/// an associated type's value (`U: IntoIterator<Item = impl Iterator>`) lifted to a type parameter of its own
/// (`T: S<__implb0>, __implb0: Debug`, `U: IntoIterator<Item = __implb1>, __implb1: Iterator`), as rustc lowers them in
/// a fn's generics (in a struct's, trait's or impl's they are E0562 / E0207). None when no bound writes one, or one
/// has a const argument
fn lift_bound_impls(g: &Generics) -> Option<Generics> {
    use crate::parse::{GArg, Seg};
    let writes = |bs: &[Bound]| bs.iter().any(|b| matches!(b, Bound::Trait(_, p) if p.segs.iter().any(seg_writes_impl)));
    if !g.params.iter().any(|p| matches!(p, GParam::Ty(_, bs, _) if writes(bs))) {
        return None;
    }
    // (a type argument / binding as text; None for a const argument)
    fn arg_text(a: &GArg) -> Option<String> {
        Some(match a {
            // (not an array type's: ty_text leaves its length out)
            GArg::Ty(t) => Some(crate::parse::ty_text(t)).filter(|t| !t.contains("; N]"))?,
            GArg::Lifetime(l) => l.clone(),
            GArg::Bind(n, t) => format!("{n} = {}", Some(crate::parse::ty_text(t)).filter(|t| !t.contains("; N]"))?),
            GArg::Const(_) => return None,
        })
    }
    let mut g = g.clone();
    let mut k = 0;
    let mut i = 0;
    while i < g.params.len() {
        let mut lifted: Vec<GParam> = vec![];
        let names: Vec<String> = g.params.iter().filter_map(|p| if let GParam::Ty(n, ..) = p { Some(n.clone()) } else { None }).collect();
        if let GParam::Ty(_, bs, _) = &mut g.params[i] {
            for b in bs.iter_mut() {
                let Bound::Trait(_, bp) = b else { continue };
                for s in bp.segs.iter_mut().filter(|s| seg_writes_impl(s)) {
                    let mut text = format!("{}<", s.name);
                    for (j, a) in s.args.iter_mut().enumerate() {
                        if j > 0 {
                            text.push_str(", ");
                        }
                        // (`S<impl Debug>` / `Iterator<Item = impl Debug>`: a parameter of its own, `S<__implb0>` /
                        // `Iterator<Item = __implb0>` with `__implb0: Debug`, which a call infers and checks)
                        if let GArg::Ty(PTy::Impl(ibs)) | GArg::Bind(_, PTy::Impl(ibs)) = a {
                            let n = loop {
                                let n = format!("__implb{k}");
                                k += 1;
                                if !names.contains(&n) {
                                    break n;
                                }
                            };
                            lifted.push(GParam::Ty(n.clone(), std::mem::take(ibs), None));
                            let t = PTy::Path(None, Path { call_origin: None, global: false, segs: vec![Seg { name: n.clone(), args: vec![], fn_args: None, text: n }], pos: Default::default() });
                            *a = match a {
                                GArg::Bind(b, _) => GArg::Bind(b.clone(), t),
                                _ => GArg::Ty(t),
                            };
                        }
                        text.push_str(&arg_text(a)?);
                    }
                    text.push('>');
                    s.text = text;
                }
            }
        }
        g.params.extend(lifted);
        i += 1;
    }
    Some(g)
}

pub fn is_naked(attrs: &[String]) -> bool {
    attrs.iter().any(|a| a.contains("naked") && a.split_whitespace().collect::<String>() == "#[unsafe(naked)]")
}

fn parse_sig(sig: &PSig, is_extern: bool, is_main: bool, owner: Option<&Owner>) -> R<SigSyn> {
    let lifted_sig;
    let sig = match lift_bound_impls(&sig.generics) {
        Some(generics) => {
            lifted_sig = PSig { generics, ..sig.clone() };
            &lifted_sig
        }
        None => sig,
    };
    let is_const = sig.quals.iter().any(|q| q == "const");
    if is_const && let Some(owner) = owner {
        if owner.is_trait {
            return err("functions in traits cannot be declared const (E0379)");
        }
        if owner.impl_trait.is_some() {
            return err("functions in trait impls cannot be declared const (E0379)");
        }
    }
    check_impl_ret(sig, owner)?;
    // (E0106 in fn pointer types and `Fn() -> &T` bounds of the signature: also of trait and extern declarations,
    // which are not summarized as items)
    if generics_elision_err(&sig.generics) || sig.params.iter().any(|p| fn_elision_err(&p.1)) || sig.ret.as_ref().is_some_and(fn_elision_err) {
        return err("missing lifetime specifier (E0106)");
    }
    let mut generics = owner.map(|o| o.generics.clone()).unwrap_or_default();
    // (the lifetime bounds of the parameters' `impl Trait`s, by the type parameters they are lifted to: regions)
    let mut impl_lts: Vec<(String, String)> = vec![];
    collect_generics_for_owner(&sig.generics, &mut generics, Some(owner.and_then(|o| o.regions.as_deref()).map_or(&[], |r| &r.lts)), owner)?;
    if is_extern && !generics.is_empty() {
        return err("extern fns cannot be generic");
    }
    if is_main && !generics.is_empty() {
        return err("`main` cannot be generic");
    }
    if is_main && !sig.generics.preds.is_empty() {
        return err("`main` function is not allowed to have a `where` clause (E0646)");
    }
    let self_ty = owner.map(|o| &o.self_ty);
    let mut params = Vec::new();
    let mut has_self = false;
    if let Some(rt) = &sig.recv_ty {
        if owner.is_none() {
            return err("`self` is only allowed in impls");
        }
        has_self = true;
        params.push(tysyn(rt, self_ty)?);
    }
    // (E0261: a free fn's signature names only the lifetimes it declares; fn pointer, `impl` and `dyn` types may
    // bind their own (`for<'a>`) and are not looked into)
    // (a method's: its own and its impl's or trait's)
    // (E0308 too: a receiver of the self type with an elided lifetime in it (`self: &Pair<&str, isize>` in `impl
    // Pair<&str, isize>`, `self: Foo<'_>` or `self: Foo` in `impl<'a> Foo<'a>`): a lifetime of the method's
    // own, not one of the impl's self type. Not in a fn pointer's or a `dyn Fn(&u8)`'s types, which bind theirs)
    if let (Some(o), Some(rt)) = (owner.filter(|o| !o.is_trait), &sig.recv_ty) {
        if let Some(p) = elided_in_self_recv(rt, o) {
            let m = "mismatched `self` parameter type: its lifetimes are not the impl's (E0308)";
            return Err(if p.line != 0 { format!("{}:{}: {m}", p.line, p.col + 1) } else { m.to_string() });
        }
    }
    if crate::regions::sig_names_lt(sig) {
        let outer: &[String] = owner.and_then(|o| o.regions.as_ref()).map(|r| r.lts.as_slice()).unwrap_or(&[]);
        let own: Vec<&str> = sig.generics.params.iter().filter_map(|g| match g {
            GParam::Lifetime(l) => Some(l.as_str()),
            _ => None,
        }).collect();
        if let Some(l) = own.iter().find(|l| outer.iter().any(|o| o == *l)) {
            return Err(format!("lifetime name `{l}` shadows a lifetime name that is already in scope (E0496)"));
        }
        let declared: Vec<&str> = outer.iter().map(|s| s.as_str()).chain(own.iter().copied()).collect();
        let mut used = vec![];
        // (with no `for<..>` in the item, the lifetimes in its `impl` and `dyn` types are the declared ones too:
        // `Box<dyn X<Y<'a> = &'a ()>>` with no `'a`, E0261)
        let deep = !HRTB_TEXT.with(|c| c.get());
        let names = |t: &PTy, used: &mut Vec<String>| if deep { named_lifetimes_deep(t, used, 0) } else { named_lifetimes(t, used) };
        if let Some(r) = &sig.recv_ty {
            names(r, &mut used);
        }
        for (_, t) in &sig.params {
            names(t, &mut used);
        }
        if let Some(r) = &sig.ret {
            names(r, &mut used);
        }
        bound_lifetimes(&sig.generics, &mut used);
        if let Some(l) = undeclared_lifetime(&used, &declared) {
            return Err(format!("use of undeclared lifetime name `{l}` (E0261)"));
        }
        // (E0308: a receiver of the self type names its lifetimes as the impl's self type does: `self: Foo<'b, 'a>`
        // in `impl<'a, 'b> Foo<'a, 'b>` is not Self)
        // (not of an impl for a reference (`impl Tr for &'a View<'static>`): its slots begin with the reference's)
        if let (Some(o), Some(rt)) = (owner.filter(|o| !o.is_trait && !matches!(o.self_ty, TySyn::Ref(..) | TySyn::Ptr(..))), &sig.recv_ty) {
            if let Some(r) = o.regions.as_deref() {
                let mut t = rt;
                loop {
                    match t {
                        PTy::Ref(_, _, i) => t = i,
                        PTy::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "Box" => match p.segs[0].args.first() {
                            Some(crate::parse::GArg::Ty(i)) => t = i,
                            _ => break,
                        },
                        _ => break,
                    }
                }
                if let PTy::Path(None, p) = t {
                    let last = p.segs.last();
                    let base = o.base.rsplit("::").next().unwrap_or("");
                    if last.is_some_and(|s| s.name == base) {
                        let written: Vec<u8> = last
                            .unwrap()
                            .args
                            .iter()
                            .filter_map(|a| match a {
                                crate::parse::GArg::Lifetime(l) if l == "'static" => Some(crate::types::R_STATIC),
                                crate::parse::GArg::Lifetime(l) => r.lts.iter().position(|x| x == l).map(|i| i as u8),
                                _ => None,
                            })
                            .collect();
                        let own: Vec<u8> = r.self_slots.iter().copied().take(written.len()).collect();
                        if !written.is_empty() && own.len() == written.len() && own.iter().all(|&c| (c as usize) < r.lts.len() || c == crate::types::R_STATIC) && own != written {
                            let m = "mismatched `self` parameter type: its lifetimes are not the impl's (E0308)";
                            return Err(if p.pos.line != 0 { format!("{}:{}: {m}", p.pos.line, p.pos.col + 1) } else { m.to_string() });
                        }
                    }
                }
            }
        }
        // (the types the bounds and where clauses write are well formed, as the signature's types imply)
        if crate::wf::bounds_have_refs(&sig.generics) {
            let mut k = owner.map(crate::wf::Known::of_owner).unwrap_or_default();
            k.add_generics(&sig.generics);
            for t in sig.recv_ty.iter().chain(sig.params.iter().map(|p| &p.1)).chain(sig.ret.iter()) {
                k.implied(t, 0);
            }
            if let Some(e) = k.check_bounds(&sig.generics) {
                return Err(crate::wf::at(e));
            }
        }
    }
    if owner.is_none() {
        // (E0106: an elided lifetime in the return type needs exactly one lifetime among the parameters)
        // (not the prelude's own `__exr_` helpers, written against this compiler rather than rustc)
        if sig.recv_ty.is_none() && !sig.name.starts_with("__") {
            if let Some(r) = &sig.ret {
                // (or an `impl Trait + '_` result: its `'_` elides as a reference's would, `fn f(x: u8) -> impl Sized + '_`)
                if lifetime_positions(r).0 > 0 || anon_bound(r) {
                    // (the distinct input lifetimes: `x: &'a u8, y: &'a u8` has one)
                    // The synthetic VaList borrows the call frame. It cannot
                    // supply an elided lifetime in the result.
                    let mut ps: Vec<PTy> = sig.params.iter().map(|(_, t)| t.clone()).collect();
                    if !is_extern && sig.quals.iter().any(|q| q == crate::parse::VARIADIC) { ps.pop(); }
                    let inputs = input_lifetimes(&ps).0;
                    // (none written, but a parameter's type may be a struct (or an alias) with lifetimes it leaves out:
                    // `fn f(s: S) -> &T` with `struct S<'a>`; the summary does not see it)
                    let hidden = inputs == 0 && ps.iter().any(may_hide_lifetimes);
                    if inputs != 1 && !hidden {
                        // (at the elided reference of the result)
                        let m = "missing lifetime specifier (E0106)";
                        return Err(match elided_pos(r).or_else(|| crate::wf::pos_of(r)) {
                            Some(p) => format!("{}:{}: {m}", p.line, p.col + 1),
                            None => m.to_string(),
                        });
                    }
                }
            }
        }
    }
    // (E0277: a returned value needs a size too, a `str` or `[T]` (a `dyn Trait` is E0746, checked elsewhere); a
    // trait's declaration without a body does not)
    if let Some(r) = sig.ret.as_ref().filter(|_| !owner.is_some_and(|o| o.is_trait) && !is_extern) {
        if let Some(u) = unsized_value(r).filter(|u| !u.starts_with("dyn")) {
            let m = format!("the size for values of type `{u}` cannot be known at compilation time (E0277)");
            return Err(match crate::wf::pos_of(r) {
                Some(p) => format!("{}:{}: {m}", p.line, p.col + 1),
                None => m,
            });
        }
    }
    // (and a slice's unsized element inside a fn pointer type or a qualified path's arguments, also in a trait's
    // declaration or an extern fn)
    if let Some(u) = sig.params.iter().map(|(_, t)| t).chain(sig.ret.as_ref()).find_map(|t| unsized_elem_hidden(t, false, false, 0)) {
        return Err(format!("the size for values of type `{u}` cannot be known at compilation time (E0277)"));
    }
    let mut own_unsized = adt_unsized(&sig.generics);
    let declared_generics = generics.len();
    let mut lifted_params: Vec<(usize, PTy)> = vec![];
    for (k, (_, t)) in sig.params.iter().enumerate() {
        // (E0277: a parameter's value needs a size; a trait's declaration without a body does not)
        if !owner.is_some_and(|o| o.is_trait) && !is_extern {
            if let Some(u) = unsized_value(t) {
                // Use the start of the full type, including the opening bracket of a slice.
                let index = k + usize::from(sig.recv.is_some());
                return Err(format!("\u{6}p{index}\u{6}the size for values of type `{u}` cannot be known at compilation time (E0277)"));
            }
        }
        // An `impl Trait` in argument position is an unnamed type parameter
        let (inner, rf) = match t {
            PTy::Ref(_, m, i) => (&**i, Some(*m)),
            t => (t, None),
        };
        if let PTy::Impl(bs) = inner {
            let g = fresh_impl_name(&generics);
            if relaxes_sized(bs) {
                own_unsized.push(g.clone());
            }
            impl_lts.extend(bs.iter().filter_map(|b| if let Bound::Lifetime(l) = b { Some((g.clone(), l.clone())) } else { None }));
            generics.push((g.clone(), vec![]));
            // (`impl IntoIterator<Item = impl Borrow<str>>`: each `impl Trait` its bounds write as a type argument or an
            // associated type's value is a parameter without a name of its own, `__impl0: IntoIterator<Item = __impl1>,
            // __impl1: Borrow<str>`, which a call infers and checks (dont-suggest-borrow-whole-call-issue-155088))
            let lifted = lift_arg_bound_impls(bs, &mut generics, &mut impl_lts, &mut own_unsized)?;
            let names = bound_names(lifted.as_deref().unwrap_or(bs))?;
            if let Some(entry) = generics.iter_mut().find(|(n, _)| *n == g) {
                entry.1 = names;
            }
            let n = TySyn::Named(g);
            params.push(match rf {
                Some(m) => TySyn::Ref(m, Box::new(n)),
                None => n,
            });
        } else if nested_impl(t) {
            // (`Option<&[impl AsRef<str>]>`: each `impl Trait` inside is a type parameter without a name, too)
            let lifted = lift_impls(t, &mut generics, &mut impl_lts, &mut own_unsized)?;
            params.push(tysyn(&lifted, self_ty)?);
            lifted_params.push((k, lifted));
        } else {
            params.push(tysyn(t, self_ty)?);
        }
    }
    // (the regions of a parameter with an `impl Trait` inside are those of the type it is lifted to, with the hidden
    // type parameter in place of the `impl`: `Option<impl Copy + 'static>` holds what its `__impl0` does, which the
    // bound requires to be 'static at the call (`take(Some(&x))`, E0597))
    let lifted_sig = (!lifted_params.is_empty()).then(|| {
        let mut rs = sig.clone();
        for (k, t) in std::mem::take(&mut lifted_params) {
            rs.params[k].1 = t;
        }
        // (with their lifetime bounds, which the lifted type no longer writes: the signature names a lifetime)
        for (g, _) in generics.iter().filter(|g| g.0.starts_with("__impl")) {
            if !rs.generics.params.iter().any(|p| matches!(p, GParam::Ty(n, ..) if n == g)) {
                let bs = impl_lts.iter().filter(|(n, _)| n == g).map(|(_, l)| Bound::Lifetime(l.clone())).collect();
                rs.generics.params.push(GParam::Ty(g.clone(), bs, None));
            }
        }
        rs
    });
    let ret = match &sig.ret {
        None => TySyn::Prim(Ty::Unit),
        // (`-> impl ?Sized` with no other trait: a return value must have a size)
        Some(PTy::Impl(bs)) if bs.iter().any(|b| matches!(b, Bound::Trait(true, p) if p.segs.last().is_some_and(|s| s.name == "Sized")))
            && !bs.iter().any(|b| matches!(b, Bound::Trait(false, _))) =>
        {
            return err("the size for values of type `impl ?Sized` cannot be known at compilation time");
        }
        Some(PTy::Impl(_)) => TySyn::Named(IMPL_RET.into()),
        // (`-> Option<impl Debug>`: the whole type comes from the body, as for `-> impl Trait`)
        Some(PTy::Path(Some(q), _)) if nested_impl(q) => return err("`impl Trait` is not allowed in paths"),
        Some(PTy::Dyn(_)) => return err("return type cannot be a trait object without pointer indirection (E0746)"),
        Some(t) if has_infer(t) => return err("the placeholder `_` is not allowed within types on item signatures for return types (E0121)"),
        Some(t) if nested_impl(t) => {
            TySyn::App(OPAQUE_NESTED.into(), vec![tysyn(&impl_as_infer(t), self_ty)?])
        }
        Some(t) => tysyn(t, self_ty)?,
    };
    let name = sig.name.clone();
    // (an impl for a reference, `impl Tr for &S` beside `impl Tr for S`: its own symbol, `_xS.__ref_v` (one
    // `__ref_` a level), as its name is `S::__ref_v`)
    let refs = {
        let (mut pre, mut t) = (String::new(), owner.map(|o| &o.self_ty));
        while let Some(TySyn::Ref(_, i)) = t {
            pre.push_str("__ref_");
            t = Some(i);
        }
        pre
    };
    // (the trait's part of the symbol where two traits of one type have a method of one name: Display / Debug's
    // `fmt`, PartialEq<X> / PartialOrd<X>; for an impl for a reference too, `_xS.Debug.__ref_fmt`)
    // And the trait's arguments of any other impl of a trait with them (`impl From<TokenTree> for TokenStream`): two
    // crates' impls of `From<..>` for one type (zago's proc_macro has `From<TokenTree> for TokenStream`, proc-macro2
    // `From<fallback::TokenStream> for proc_macro::TokenStream`) have a symbol each, the same in every build that
    // compiles or calls them, where an overload's number (`from#1`) depends on which crates and items the build has)
    // And the trait of an impl of one crate's trait for another's type (quote's `impl IdentFragment for
    // proc_macro2::Ident`): the type's crate may have an inherent method of the name (`Ident::span`), with its plain
    // symbol in that crate's build, where an overload's number (`span#1`) would land on whichever comes later in each
    // build (a crate's own items come before its dependencies'). The crates by the flattened names' first parts (not
    // the prelude's own `__FromIter`, whose first part is empty)
    let disc = match owner.and_then(|o| o.impl_trait.as_deref().map(|t| (t, &o.trait_args, o.base.as_str()))) {
        Some((t, _, _)) if t == "Display" || t == "Debug" => format!("{t}."),
        Some((t, _, _)) if t.starts_with("PartialEq<") || t.starts_with("PartialOrd<") => {
            let t: String = t.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
            format!("{t}.")
        }
        Some((t, args, _)) if !args.is_empty() && !matches!(t, "PartialEq" | "PartialOrd") => {
            let mut m = format!("{t}_");
            for a in args {
                syn_mangle(a, &mut m);
                m.push('_');
            }
            format!("{m}.")
        }
        Some((t, _, base)) if t.split_once("__").is_some_and(|(c, _)| !c.is_empty() && base.split("__").next() != Some(c)) => {
            let t: String = t.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
            format!("{t}.")
        }
        // A trait in the consumer's root can be unqualified even when its receiver
        // comes from another crate. Its impl still needs its own symbol.
        Some((t, _, base)) if !t.contains("__") && base.split_once("__").is_some_and(|(prefix, _)| !prefix.is_empty()) => {
            format!("{t}.")
        }
        _ => String::new(),
    };
    // Trait impls for `Box<dyn A>` and `Box<dyn B>` need distinct symbols across crates.
    // The written Box name can be a dependency's reexport in both impls.
    let mut dyn_self = String::new();
    if let Some(o) = owner.filter(|o| o.impl_trait.is_some())
        && let TySyn::App(_, args) = &o.self_ty
        && let [object @ TySyn::Dyn(_)] = args.as_slice()
    {
        syn_mangle(object, &mut dyn_self);
        dyn_self.push('.');
    }
    let symbol = match owner {
        _ if is_extern || is_main => name.clone(),
        Some(o) => format!("_x{}.{dyn_self}{disc}{refs}{name}", o.base),
        None => format!("_x{name}"),
    };
    let is_trait = owner.is_some_and(|o| o.is_trait);
    let preds = {
        let names: Vec<&str> = generics.iter().map(|g| g.0.as_str()).collect();
        let mut ps = other_preds(&sig.generics, self_ty, &names);
        // The header's predicates are also available in the member's environment.
        if let Some(o) = owner {
            ps.extend(o.preds.iter().cloned());
        }
        ps
    };
    Ok(SigSyn {
        track_caller: false,
        params: params,
        ret: ret,
        symbol: symbol,
        is_extern: is_extern,
        extern_rust: false,
        foreign_abi: sig.quals.iter().any(|qualifier| qualifier.starts_with("extern ") && qualifier != "extern \"Rust\""),
        target_features: None,
        naked_win64: false,
        async_no_suspend: false,
        // Both a declaration and a definition accept additional arguments.
        variadic: sig.quals.iter().any(|q| q == crate::parse::VARIADIC),
        is_main: is_main,
        impl_of: owner.filter(|o| !o.is_trait).map(|o| o.base.clone()),
        has_self: has_self,
        argument_opaques: (generics.len() - declared_generics).min(u8::MAX as usize) as u8,
        generics: generics,
        trait_of: owner.filter(|o| o.is_trait).map(|o| o.base.clone()),
        has_body: true,
        impl_trait: owner.and_then(|o| o.impl_trait.clone()),
        self_ty: owner.filter(|_| !is_trait).map(|o| o.self_ty.clone()),
        export: false,
        panic_handler: false,
        // (self_lts only of an impl for a reference, whose `self` is the reference: a self type with lifetimes by value
        // (syn's `Cursor<'a>`, Copy) holds what it holds, which a receiver through a deref (`cursor.ident()` of a
        // `StepCursor`) would give as a borrow of the local)
        ret_from: {
            let named = |o: &Owner| o.regions.as_deref()
                .map(|r| r.self_slots.iter().filter_map(|&c| r.lts.get(c as usize).cloned()).collect::<Vec<_>>()).unwrap_or_default();
            ret_from(sig, self_ty, &owner.filter(|o| !o.is_trait && matches!(o.self_ty, TySyn::Ref(..))).map(named).unwrap_or_default(), &|| {
                owner.filter(|o| !o.is_trait).map(named).unwrap_or_default()
            })
        },
        opaque_static: match &sig.ret {
            Some(PTy::Impl(bs)) => crate::regions::opaque_static_code(bs),
            // (`-> &'a impl Trait` with no lifetime bound: Program::opaque_ref_captures, which its callers' region
            // checks read too)
            Some(PTy::Ref(Some(_), _, inner)) if matches!(&**inner, PTy::Impl(bs) if !bs.iter().any(|b| matches!(b, Bound::Lifetime(_)))) => 3,
            _ => 0,
        },
        regions: {
            let otp: Vec<&str> = owner.map(|o| o.generics.iter().map(|g| g.0.as_str()).collect()).unwrap_or_default();
            let base = lifted_sig.as_ref().unwrap_or(sig);
            // (a trait impl's `Self::Item`: its regions are those of the impl's value, which this item does not see. Not
            // read (R_UNKNOWN), rather than taken as an ADT that elides its lifetimes, which would tie them to `&mut self`)
            let masked = owner.filter(|o| !o.is_trait && o.impl_trait.is_some()).and_then(|_| mask_self_assoc(base));
            crate::regions::sig_regions(masked.as_ref().unwrap_or(base), owner.and_then(|o| o.regions.as_deref()), &otp, &impl_lts)
        },
        is_const,
        is_unsafe: sig.quals.iter().any(|q| q == "unsafe") || (is_extern && !sig.quals.iter().any(|q| q == "safe")),
        preds: preds,
        own_unsized,
        hr_outlives: if HRTB_TEXT.get() { hr_outlives_preds(&sig.generics, owner.and_then(|o| o.regions.as_deref()).map(|r| r.lts.as_slice()).unwrap_or(&[])) } else { vec![] },
    })
}

/// The where clauses on other than a parameter (SigSyn::preds): `where T::A: Bar`, `where <T as Tr>::A: Bar`,
/// `where W<T>: Bar`, `where S: Bar`. Lifetimes', `Self`'s and bare parameters' (of `params`) are not (collect_generics has those), nor one whose type is not
/// written in a way the summary takes
fn other_preds(g: &Generics, self_ty: Option<&TySyn>, params: &[&str]) -> Vec<(TySyn, String, Vec<String>)> {
    let mut out = vec![];
    for (t, bs) in &g.preds {
        // (of an impl's `Self`, `where Self: Clone`, as its type written out. Where that is a parameter,
        // collect_generics_for_owner has it among the parameter's bounds)
        let of_self = !matches!(self_ty, None | Some(TySyn::Named(_)))
            && matches!(t, PTy::Path(None, p) if !p.global && p.segs.len() == 1 && p.segs[0].name == "Self" && p.segs[0].args.is_empty());
        let tr = match t {
            _ if of_self => String::new(),
            // (a parameter's, `Self`'s and a lifetime's are not; a concrete type's are, `where S: Bar`)
            PTy::Path(None, p)
                if !p.global
                    && p.segs.len() == 1
                    && p.segs[0].args.is_empty()
                    && p.segs[0].fn_args.is_none()
                    && (params.contains(&p.segs[0].name.as_str()) || p.segs[0].name == "Self" || p.segs[0].name.starts_with('\'')) =>
            {
                continue
            }
            // (`<T as Tr>::A`: the trait is the segment before the name)
            PTy::Path(Some(_), p) => p.segs.len().checked_sub(2).map(|i| p.segs[i].name.clone()).unwrap_or_default(),
            _ => String::new(),
        };
        let (Ok(ts), Ok(mut names)) = (tysyn(t, self_ty), bound_names(bs)) else { continue };
        if of_self {
            names.retain(|b| b != "Sized");
        }
        if !names.is_empty() {
            out.push((ts, tr, names));
        }
    }
    out
}

/// SigSyn::hr_outlives of a fn's generics g (outer: the lifetimes its impl or trait declares). A lifetime of the
/// predicate's type that neither declares is its binder's: the parser keeps no `for<..>`, and the item writes one
/// (HRTB_TEXT). (A binder's lifetime as the bound, `for<'a> T: 'a`, was read as 'static)
fn hr_outlives_preds(g: &Generics, outer: &[String]) -> Vec<String> {
    let declared: Vec<&str> = g.params.iter().filter_map(|p| if let GParam::Lifetime(l) = p { Some(l.as_str()) } else { None }).chain(outer.iter().map(|s| s.as_str())).collect();
    let mut out = vec![];
    for (t, bs) in &g.preds {
        if !bs.iter().any(|b| matches!(b, Bound::Lifetime(_))) {
            continue;
        }
        let mut ls = vec![];
        named_lifetimes(t, &mut ls);
        let mut bound: Vec<String> = ls.into_iter().filter(|l| l != "'static" && l != "'_" && !declared.contains(&l.as_str())).collect();
        bound.dedup();
        if bound.is_empty() {
            continue;
        }
        // (a bound 'static only may be the binder's lifetime, as the parser reads `for<'a> &'a T: 'a`: that holds where
        // the type's other parts outlive every region (`for<'a> &'a (): 'a`, of `T = u8` at a call), not of a type
        // parameter in the fn (a closure's: "`S` does not live long enough"). `?`: only a closure reports it)
        let tparams: Vec<&str> = g.params.iter().filter_map(|p| if let GParam::Ty(n, ..) = p { Some(n.as_str()) } else { None }).collect();
        let only_static = bs.iter().all(|b| !matches!(b, Bound::Lifetime(l) if l != "'static"));
        let of_param = tparams.iter().any(|n| crate::regions::mentions_ty(t, n));
        if only_static && !of_param && !STATIC_TEXT.get() {
            continue;
        }
        let maybe = only_static && (of_param || !STATIC_TEXT.get());
        out.push(format!("{}for<{}> {}: '_", if maybe { "?" } else { "" }, bound.join(", "), crate::parse::ty_text(t)));
    }
    out
}

thread_local! {
    /// The item being summarized writes `for<..>` (a higher-ranked binder, which the parser does not keep): the
    /// lifetimes in its `impl` and `dyn` types may be the binder's, and are not checked against the declared ones
    static HRTB_TEXT: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// The item being summarized writes `'static`: a bound 'static of a where clause may be written, not a binder's
    /// lifetime the parser read so (`for<'a> &'a (): 'a`)
    static STATIC_TEXT: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// named_lifetimes, and in `impl` and `dyn` types too (their bounds, associated type bindings, `Fn(..)` sugar)
fn named_lifetimes_deep(t: &PTy, out: &mut Vec<String>, depth: u32) {
    fn path(p: &crate::parse::Path, out: &mut Vec<String>, depth: u32) {
        for sg in &p.segs {
            for a in &sg.args {
                match a {
                    crate::parse::GArg::Lifetime(l) => out.push(l.clone()),
                    crate::parse::GArg::Ty(t) | crate::parse::GArg::Bind(_, t) => named_lifetimes_deep(t, out, depth + 1),
                    _ => {}
                }
            }
            if let Some((ps, r)) = &sg.fn_args {
                ps.iter().for_each(|t| named_lifetimes_deep(t, out, depth + 1));
                if let Some(r) = r {
                    named_lifetimes_deep(r, out, depth + 1);
                }
            }
        }
    }
    if depth > 16 {
        return;
    }
    match t {
        PTy::Ref(l, _, i) => {
            if let Some(l) = l {
                out.push(l.clone());
            }
            named_lifetimes_deep(i, out, depth + 1);
        }
        PTy::Path(None, p) => path(p, out, depth),
        PTy::Impl(bs) | PTy::Dyn(bs) => {
            for b in bs {
                match b {
                    Bound::Lifetime(l) => out.push(l.clone()),
                    Bound::Trait(_, p) => path(p, out, depth),
                }
            }
        }
        PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => named_lifetimes_deep(i, out, depth + 1),
        PTy::Tuple(ts) => ts.iter().for_each(|t| named_lifetimes_deep(t, out, depth + 1)),
        _ => {}
    }
}

/// Checks on a struct / enum / union definition: unused parameters (E0392), `Self` in defaults (E0735), union fields
/// a slice or array whose element is unsized (`[[T]]`, `[str; 2]`, `[dyn Tr]`), anywhere in t: its text
/// The lifetimes a type names, outside fn pointer, `impl` and `dyn` types (which may bind their own with `for<'a>`)
pub fn named_lifetimes(t: &PTy, out: &mut Vec<String>) {
    match t {
        PTy::Ref(l, _, i) => {
            if let Some(l) = l {
                out.push(l.clone());
            }
            named_lifetimes(i, out);
        }
        PTy::Path(None, p) => {
            for sg in &p.segs {
                for a in &sg.args {
                    match a {
                        crate::parse::GArg::Lifetime(l) => out.push(l.clone()),
                        crate::parse::GArg::Ty(t) => named_lifetimes(t, out),
                        _ => {}
                    }
                }
            }
        }
        PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => named_lifetimes(i, out),
        PTy::Tuple(ts) => ts.iter().for_each(|t| named_lifetimes(t, out)),
        _ => {}
    }
}

/// The lifetimes generics bound with: `T: 'a`, `'a: 'b` (a trait bound may bind its own with `for<'a>`, which the
/// parser does not keep: those are not looked into)
fn bound_lifetimes(g: &Generics, out: &mut Vec<String>) {
    let bs_of = |bs: &[Bound], out: &mut Vec<String>| {
        for b in bs {
            if let Bound::Lifetime(l) = b {
                out.push(l.clone());
            }
        }
    };
    for p in &g.params {
        if let GParam::Ty(_, bs, _) = p {
            bs_of(bs, out);
        }
    }
    for (t, bs) in &g.preds {
        if let PTy::Path(None, p) = t {
            if let [sg] = p.segs.as_slice() {
                if sg.name.starts_with('\'') {
                    out.push(sg.name.clone());
                    bs_of(bs, out);
                    continue;
                }
            }
        }
        // (`where for<'a> &'a T: Tr` binds its own: only the bounds of a type that is a plain parameter; with no
        // `for<..>` in the item, the type's and its bounds' lifetimes too: `&'missing Self: Add<Self>`)
        if matches!(t, PTy::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty()) {
            bs_of(bs, out);
        } else if !HRTB_TEXT.with(|c| c.get()) {
            named_lifetimes_deep(t, out, 0);
            named_lifetimes_deep(&PTy::Impl(bs.clone()), out, 0);
        }
    }
}

/// t names a type with no lifetime arguments that may have lifetimes (a struct or an alias of the program's)
fn may_hide_lifetimes(t: &PTy) -> bool {
    match t {
        PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => may_hide_lifetimes(i),
        PTy::Tuple(ts) => ts.iter().any(may_hide_lifetimes),
        PTy::Path(None, p) => p.segs.last().is_some_and(|s| {
            // (a module's item flattened with its path, `parse__Cursor`: its own name decides. A name of the program's
            //  own with `__` in it, `Foo__bar`, is not one: the part after `__` of a flattened type is its name, which
            //  starts with a capital letter)
            let written = crate::lexer::unhoisted(&s.name);
            let base = match written.rsplit_once("__") {
                Some((_, n)) if n.starts_with(|c: char| c.is_ascii_uppercase()) => n,
                _ => written,
            };
            // (nor is an item of a fn's body, `String__h1`, std's type of its name)
            let std = written.len() == s.name.len() && (matches!(base, "String" | "Vec" | "Box" | "Option" | "Result" | "Rc" | "Arc" | "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet" | "VecDeque" | "str" | "Self")
                || base.chars().next().is_some_and(|c| c.is_ascii_lowercase()));
            let lts = s.args.iter().any(|a| matches!(a, crate::parse::GArg::Lifetime(_)));
            (!std && !lts) || s.args.iter().any(|a| matches!(a, crate::parse::GArg::Ty(t) if may_hide_lifetimes(t)))
        }),
        _ => false,
    }
}

/// Where t's first elided reference is (the type it refers to)
fn elided_pos(t: &PTy) -> Option<crate::parse::Pos> {
    match t {
        PTy::Ref(l, _, i) if l.as_deref().is_none_or(|l| l == "'_") => crate::wf::pos_of(i),
        PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => elided_pos(i),
        PTy::Tuple(ts) => ts.iter().find_map(elided_pos),
        PTy::Path(None, p) => p.segs.iter().flat_map(|s| s.args.iter()).find_map(|a| match a {
            crate::parse::GArg::Ty(t) => elided_pos(t),
            _ => None,
        }),
        _ => None,
    }
}

/// t is an `impl Trait + '_` (a result whose `'_` elides as a reference's would: E0106 where nothing is to elide to)
fn anon_bound(t: &PTy) -> bool {
    matches!(t, PTy::Impl(bs) if bs.iter().any(|b| matches!(b, Bound::Lifetime(l) if l == "'_")))
}

/// A trait object in t is bounded by `'_`
fn anon_dyn(t: &PTy) -> bool {
    match t {
        PTy::Dyn(bs) => bs.iter().any(|b| matches!(b, Bound::Lifetime(l) if l == "'_")),
        PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => anon_dyn(i),
        PTy::Tuple(ts) => ts.iter().any(anon_dyn),
        PTy::Path(None, p) => p.segs.iter().flat_map(|s| s.args.iter()).any(|a| matches!(a, crate::parse::GArg::Ty(t) if anon_dyn(t))),
        _ => false,
    }
}

/// The lifetime positions of a type, outside fn pointer, `impl` and `dyn` types: (elided ones (`&T`, `'_`), all)
fn lifetime_positions(t: &PTy) -> (usize, usize) {
    match t {
        PTy::Ref(l, _, i) => {
            let (e, a) = lifetime_positions(i);
            let el = l.as_ref().is_none_or(|l| l == "'_") as usize;
            (e + el, a + 1)
        }
        PTy::Path(None, p) => p.segs.iter().flat_map(|sg| sg.args.iter()).fold((0, 0), |(e, a), g| match g {
            crate::parse::GArg::Lifetime(l) => (e + (l == "'_") as usize, a + 1),
            crate::parse::GArg::Ty(t) => {
                let (e2, a2) = lifetime_positions(t);
                (e + e2, a + a2)
            }
            _ => (e, a),
        }),
        PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => lifetime_positions(i),
        PTy::Tuple(ts) => ts.iter().map(lifetime_positions).fold((0, 0), |(e, a), (e2, a2)| (e + e2, a + a2)),
        _ => (0, 0),
    }
}

/// The first of `used` that is not `'static` / `'_` nor in `declared` (E0261)
fn undeclared_lifetime(used: &[String], declared: &[&str]) -> Option<String> {
    used.iter().find(|l| !matches!(l.as_str(), "'static" | "'_") && !declared.contains(&l.as_str()) && !l.starts_with("'r#")).cloned()
}

/// A type that is unsized itself (`str`, `[T]`, `dyn Tr`, or a tuple with one of them), as its text
fn unsized_value(t: &PTy) -> Option<String> {
    match t {
        PTy::Slice(e) => Some(format!("[{}]", ty_text(e))),
        PTy::Dyn(_) => Some("dyn ..".to_string()),
        PTy::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "str" && p.segs[0].args.is_empty() => Some("str".to_string()),
        PTy::Tuple(xs) => xs.iter().find_map(unsized_value),
        _ => None,
    }
}

fn ty_text(t: &PTy) -> String {
    match t {
        PTy::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty() => p.segs[0].name.clone(),
        _ => "..".to_string(),
    }
}

/// E0277 in a signature where the check of the lowered types (session's sized_wf_error) does not look: a slice's or an
/// array's unsized element inside a fn pointer type or `Fn(..)` sugar (`for<'a> fn(&'a [str])`), or in a qualified
/// path's arguments (`<T as Tr>::Gat<&[str]>`). Under a fn pointer's binder only an element that names no lifetime is
/// checked (`[str]`, `[[u8]]`): rustc leaves the obligations that name the binder's regions (`fn(&[dyn Send])` is
/// accepted). hidden: t is inside such a type
fn unsized_elem_hidden(t: &PTy, binder: bool, hidden: bool, depth: u32) -> Option<String> {
    fn plain(t: &PTy) -> bool {
        match t {
            PTy::Path(None, p) => p.segs.len() == 1 && p.segs[0].args.is_empty() && p.segs[0].fn_args.is_none() && (crate::types::Ty::prim(&p.segs[0].name).is_some() || p.segs[0].name == "str"),
            PTy::Slice(e) | PTy::Array(e, _) => plain(e),
            PTy::Tuple(xs) => xs.iter().all(plain),
            _ => false,
        }
    }
    if depth > 12 {
        return None;
    }
    let go = |t: &PTy, b: bool, h: bool| unsized_elem_hidden(t, b, h, depth + 1);
    match t {
        PTy::Slice(e) | PTy::Array(e, _) => {
            let unsized_e = matches!(&**e, PTy::Slice(_) | PTy::Dyn(_)) || matches!(&**e, PTy::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "str" && p.segs[0].args.is_empty());
            if hidden && unsized_e && (!binder || plain(e)) {
                return Some(match &**e {
                    PTy::Slice(_) => "[..]".to_string(),
                    PTy::Dyn(_) => "dyn ..".to_string(),
                    _ => "str".to_string(),
                });
            }
            go(e, binder, hidden)
        }
        PTy::Ref(_, _, e) | PTy::Ptr(_, e) => go(e, binder, hidden),
        PTy::Tuple(xs) => xs.iter().find_map(|x| go(x, binder, hidden)),
        PTy::Fn(ps, r, _) => ps.iter().chain(std::iter::once(&**r)).find_map(|x| go(x, true, true)),
        // (a trait object's `Fn(..)` sugar, `Box<dyn Fn(&[[u8]])>`: an `impl Fn(&[str])` parameter is a type parameter's
        // bound, which rustc accepts)
        PTy::Dyn(bs) => bs.iter().find_map(|b| match b {
            crate::parse::Bound::Trait(_, p) => go(&PTy::Path(None, p.clone()), binder, hidden),
            _ => None,
        }),
        PTy::Path(q, p) => {
            let in_q = q.is_some() || hidden;
            q.as_deref().and_then(|q| go(q, binder, true)).or_else(|| {
                p.segs.iter().find_map(|s| {
                    s.args.iter().find_map(|a| match a {
                        crate::parse::GArg::Ty(t) | crate::parse::GArg::Bind(_, t) => go(t, binder, in_q),
                        _ => None,
                    }).or_else(|| s.fn_args.as_ref().and_then(|(ps, r)| ps.iter().chain(r.as_deref()).find_map(|x| go(x, true, true))))
                })
            })
        }
        _ => None,
    }
}

fn unsized_elem(t: &PTy) -> Option<String> {
    fn is_unsized(t: &PTy) -> bool {
        matches!(t, PTy::Slice(_) | PTy::Dyn(_)) || matches!(t, PTy::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "str")
    }
    match t {
        PTy::Slice(e) | PTy::Array(e, _) => {
            if is_unsized(e) {
                return Some(match &**e {
                    PTy::Slice(_) => "[..]".to_string(),
                    PTy::Dyn(_) => "dyn ..".to_string(),
                    _ => "str".to_string(),
                });
            }
            unsized_elem(e)
        }
        PTy::Ref(_, _, e) | PTy::Ptr(_, e) => unsized_elem(e),
        PTy::Tuple(xs) => xs.iter().find_map(unsized_elem),
        PTy::Path(_, p) => p.segs.iter().flat_map(|s| s.args.iter()).find_map(|a| match a {
            crate::parse::GArg::Ty(t) => unsized_elem(t),
            _ => None,
        }),
        _ => None,
    }
}

/// A struct's, an enum's or a union's field whose type passes a type parameter of the item to a struct or enum of the
/// program that bounds that parameter by 'static (`bar: Bar<U>` with `struct Bar<T: 'static>`). Unlike `T: 'a`,
/// rustc does not infer `U: 'static` from the fields: the item must declare it (E0310). statics: the short names of
/// such structs and enums, and the indexes of their type and const parameters that must be 'static. (line, col, msg)
/// The markers among a trait header's supertraits and `where Self: ..` bounds (not `?` ones, nor a generic
/// parameter's bounds or another type's where clause) that make an implementing type Sized: `trait Tr: Clone`,
/// `trait Tr where Self: Sized`
pub fn trait_sized_supers(src: &str, it: &SrcItem) -> Vec<String> {
    let Some(text) = src.get(it.start..it.end) else { return vec![] };
    let text = match it.kind {
        LexKind::TraitHeader => format!("{text}}}"),
        _ => text.to_string(),
    };
    let Ok(f) = parse_file(&text) else { return vec![] };
    let Some(ItemKind::Trait(_, g, sups, _)) = f.items.first().map(|i| &i.kind) else { return vec![] };
    let of_self = g.preds.iter().filter(|(t, _)| matches!(t, PTy::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "Self" && p.segs[0].args.is_empty())).flat_map(|(_, bs)| bs.iter());
    let mut out: Vec<String> = vec![];
    for b in sups.iter().chain(of_self) {
        if let Bound::Trait(false, p) = b {
            if let Some(n) = p.segs.last().map(|s| s.name.as_str()).filter(|n| matches!(*n, "Sized" | "Clone" | "Copy" | "Default")) {
                if !out.iter().any(|x| x == n) {
                    out.push(n.to_string());
                }
            }
        }
    }
    out
}

/// A trait bound's equations (`Iterator<Item = u8>`: ("Item", "u8")), their values as text with the names rename
/// gives (None where a name has none, or the value is not one eq_ty_text writes)
fn bound_eqs(p: &Path, rename: &dyn Fn(&str) -> Option<String>) -> Vec<(String, Option<String>)> {
    let Some(s) = p.segs.last() else { return vec![] };
    s.args.iter().filter_map(|a| if let crate::parse::GArg::Bind(n, t) = a { Some((n.clone(), eq_ty_text(t, rename, 0))) } else { None }).collect()
}

/// A written type as text, without positions, its one-segment names through rename (a type parameter's to another
/// item's): None for one not written here (fn pointers, arrays, `dyn` and `impl` types, qualified paths)
fn eq_ty_text(t: &PTy, rename: &dyn Fn(&str) -> Option<String>, depth: u32) -> Option<String> {
    use crate::parse::GArg;
    if depth > 12 {
        return None;
    }
    Some(match t {
        PTy::Path(None, p) => {
            if let [s] = p.segs.as_slice() {
                if s.args.is_empty() && s.fn_args.is_none() {
                    return rename(&s.name);
                }
            }
            let mut out = vec![];
            for s in &p.segs {
                if s.fn_args.is_some() {
                    return None;
                }
                let mut seg = s.name.clone();
                if !s.args.is_empty() {
                    let mut args = vec![];
                    for a in &s.args {
                        args.push(match a {
                            GArg::Ty(t) => eq_ty_text(t, rename, depth + 1)?,
                            GArg::Lifetime(l) => rename(l)?,
                            GArg::Bind(n, t) => format!("{n} = {}", eq_ty_text(t, rename, depth + 1)?),
                            GArg::Const(_) => return None,
                        });
                    }
                    seg = format!("{seg}<{}>", args.join(", "));
                }
                out.push(seg);
            }
            out.join("::")
        }
        PTy::Ref(l, m, i) => {
            let l = match l {
                Some(l) => format!("{} ", rename(l)?),
                None => String::new(),
            };
            format!("&{l}{}{}", if *m { "mut " } else { "" }, eq_ty_text(i, rename, depth + 1)?)
        }
        PTy::Ptr(m, i) => format!("*{} {}", if *m { "mut" } else { "const" }, eq_ty_text(i, rename, depth + 1)?),
        PTy::Slice(i) => format!("[{}]", eq_ty_text(i, rename, depth + 1)?),
        PTy::Tuple(ts) => {
            let v: Option<Vec<String>> = ts.iter().map(|t| eq_ty_text(t, rename, depth + 1)).collect();
            let v = v?;
            if v.len() == 1 { format!("({},)", v[0]) } else { format!("({})", v.join(", ")) }
        }
        PTy::Never => "!".to_string(),
        _ => return None,
    })
}

/// Whether two equations' values (eq_ty_text's, in the definition's names) are surely of different types: apart with
/// each path taken by its last segment (`std::string::String` is `String`), and naming only primitives, std's
/// nominal types, the program's structs, enums and unions and the definition's parameters (lts, tys), none of which
/// the program declares an alias of (another name may be an alias of the other side's: `type B = u8`)
fn eq_values_apart(src: &str, a: &str, b: &str, lts: &[&str], tys: &[&str]) -> bool {
    // (`struct Foo` in the program's text, a whole name: a nominal type of its own)
    let declares = |pat: &str| src.match_indices(pat).any(|(i, _)| !src[i + pat.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_'));
    let norm = |s: &str| -> Option<String> {
        let cs: Vec<char> = s.chars().collect();
        let mut out = String::new();
        let mut i = 0;
        while i < cs.len() {
            let c = cs[i];
            if c.is_alphabetic() || c == '_' || c == '\'' {
                let st = i;
                i += 1;
                while i < cs.len() && (cs[i].is_alphanumeric() || cs[i] == '_') {
                    i += 1;
                }
                let w: String = cs[st..i].iter().collect();
                // (a path's prefix: dropped)
                if cs.get(i) == Some(&':') && cs.get(i + 1) == Some(&':') {
                    i += 2;
                    continue;
                }
                if w.starts_with('\'') {
                    if w != "'static" && !lts.contains(&w.as_str()) {
                        return None;
                    }
                } else if !matches!(w.as_str(), "mut" | "const") {
                    let known = matches!(w.as_str(), "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "f32" | "f64" | "bool" | "char" | "str"
                        | "String" | "Vec" | "Option" | "Box" | "Rc" | "Arc" | "Cell" | "RefCell" | "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet" | "VecDeque")
                        || tys.contains(&w.as_str())
                        || ["struct ", "enum ", "union "].iter().any(|k| declares(&format!("{k}{w}")));
                    if !known || src.contains(&format!("type {w} ")) || src.contains(&format!("type {w}<")) || src.contains(&format!("type {w}=")) {
                        return None;
                    }
                }
                out.push_str(&w);
            } else {
                out.push(c);
                i += 1;
            }
        }
        Some(out)
    };
    matches!((norm(a), norm(b)), (Some(x), Some(y)) if x != y)
}

/// The first `Drop` bound of the items (rustc's drop_bounds lint: `T: Drop`, `where U: Drop`, `impl Drop`, `trait Tr:
/// Drop`), or `dyn Drop` (dyn_drop), as each is denied: (line in it's text, column, message). Read from the tokens
pub fn drop_bound_lint(src: &str, it: &SrcItem, bounds: bool, dyns: bool) -> Option<(usize, usize, String)> {
    use crate::parse::TokKind;
    let text = src.get(it.start..it.end)?;
    if !text.contains("Drop") {
        return None;
    }
    let toks = crate::parse::tokenize(text).ok()?;
    let is = |k: usize, s: &str| toks.get(k).is_some_and(|t| t.text == s);
    let ident = |k: usize| toks.get(k).is_some_and(|t| t.kind == TokKind::Ident);
    // (where a generic list or a where clause is, by its tokens: depth of `<`, and a where clause until its `{` or `;`)
    let mut angle = 0i32;
    let mut generics = 0i32;
    let mut in_where = false;
    // (an impl's or a trait's own members: rustc's lint reads the predicates of items, and an impl's or a trait's
    // methods are not items of their own; a fn inside a method's body is)
    let member = matches!(it.kind, crate::lexer::ItemKind::ImplMember(_) | crate::lexer::ItemKind::TraitMember(_));
    let mut brace = 0i32;
    for k in 0..toks.len() {
        let t = &toks[k];
        match t.text.as_str() {
            "{" => brace += 1,
            "}" => brace -= 1,
            _ => {}
        }
        match t.text.as_str() {
            "<" => {
                // (a generic list: after `impl`, or after the name of a fn, a type or a trait)
                let after_name = k >= 2 && ident(k - 1) && matches!(toks[k - 2].text.as_str(), "fn" | "struct" | "enum" | "union" | "trait" | "type");
                if generics == 0 && (is(k.wrapping_sub(1), "impl") || after_name) {
                    generics = angle + 1;
                }
                angle += 1;
            }
            ">" if !(k > 0 && toks[k - 1].text == "-" && toks[k - 1].joint) => {
                if generics == angle {
                    generics = 0;
                }
                angle -= 1;
            }
            "where" => in_where = true,
            "{" | ";" if angle == 0 => in_where = false,
            _ => {}
        }
        if t.kind != TokKind::Ident || t.text != "Drop" || is(k + 1, "::") || is(k + 1, ":") && is(k + 2, ":") {
            continue;
        }
        // (the path's start: `std::ops::Drop` is `Drop` too)
        let mut s = k;
        while s >= 3 && toks[s - 1].text == ":" && toks[s - 2].text == ":" && ident(s - 3) {
            s -= 3;
        }
        let at = (toks[s].line as usize, toks[s].col as usize + 1);
        let prev = s.checked_sub(1).map(|j| toks[j].text.as_str());
        if prev == Some("dyn") {
            if dyns {
                return Some((at.0, at.1, "types that do not implement `Drop` can still have drop glue, consider instead using `std::mem::needs_drop` to detect whether a type is trivially dropped".to_string()));
            }
            continue;
        }
        if !bounds || member && brace == 0 {
            continue;
        }
        let msg = |subj: &str| format!("bounds on `{subj}: Drop` are most likely incorrect, consider instead using `std::mem::needs_drop` to detect whether a type can be trivially dropped");
        // (`impl Drop` as a parameter's type, the generic parameter it stands for; not an impl's header, `impl Drop
        // for S`, nor a result's opaque type, `-> impl Drop` or `-> Box<impl Drop>`, whose bounds are no fn's)
        if prev == Some("impl") && !is(k + 1, "for") && s >= 2 && matches!(toks[s - 2].text.as_str(), ":" | ">" | "(" | "," | "<" | "&" | "=" | "mut") {
            // (inside a fn's parameter list: `fn name`, its generics, then the `(`..`)`)
            let arrow = |m: usize| m > 0 && toks[m - 1].text == "-" && toks[m - 1].joint;
            let mut i = 0;
            let mut param = false;
            while i + 1 < toks.len() && !param {
                if toks[i].text == "fn" && ident(i + 1) {
                    let mut m = i + 2;
                    if is(m, "<") {
                        let mut d = 0i32;
                        while m < toks.len() {
                            match toks[m].text.as_str() {
                                "<" => d += 1,
                                ">" if !arrow(m) => d -= 1,
                                _ => {}
                            }
                            m += 1;
                            if d == 0 {
                                break;
                            }
                        }
                    }
                    if is(m, "(") {
                        let open = m;
                        let mut d = 0i32;
                        while m < toks.len() {
                            match toks[m].text.as_str() {
                                "(" | "[" | "{" => d += 1,
                                ")" | "]" | "}" => d -= 1,
                                _ => {}
                            }
                            if d == 0 {
                                break;
                            }
                            m += 1;
                        }
                        param = open < s && s < m;
                        i = m;
                    }
                }
                i += 1;
            }
            if param {
                return Some((at.0, at.1, msg("impl Drop")));
            }
            continue;
        }
        // (a bound: after `:` or `+` back to its subject, in a generic list, a where clause or a trait's header)
        let mut j = s;
        let mut depth = 0i32;
        while j > 0 {
            j -= 1;
            match toks[j].text.as_str() {
                ">" | ")" => depth += 1,
                "<" | "(" => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                }
                "," | "where" | "{" | ";" if depth == 0 => break,
                ":" if depth == 0 && !(j > 0 && toks[j - 1].text == ":") && !is(j + 1, ":") => {
                    let subj = toks.get(j.wrapping_sub(1)).map(|t| t.text.as_str()).unwrap_or("");
                    // (a trait's supertraits: `trait Baz: Drop`)
                    let supertrait = j >= 2 && toks[j - 2].text == "trait";
                    if supertrait {
                        return Some((at.0, at.1, msg("Self")));
                    }
                    if generics > 0 || in_where {
                        return Some((at.0, at.1, msg(subj)));
                    }
                    break;
                }
                _ => {}
            }
        }
    }
    None
}

/// The traits of std's prelude, which a program names with no import
const PRELUDE_TRAITS: &[&str] = &[
    "Copy", "Clone", "Send", "Sync", "Sized", "Unpin", "Drop", "Fn", "FnMut", "FnOnce", "AsRef", "AsMut", "Into", "From", "Default",
    "Iterator", "Extend", "IntoIterator", "DoubleEndedIterator", "ExactSizeIterator", "Eq", "PartialEq", "Ord", "PartialOrd",
    "ToOwned", "ToString", "TryFrom", "TryInto", "FromIterator", "Future", "IntoFuture",
];

/// Whether an item of the program can give the name: a `use` that has it (or any glob import), an `extern crate` of
/// it, or a `mod` of the name. Not scoped: a name another module imports counts
fn item_names(src: &str, name: &str) -> bool {
    let word_char = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let b = src.as_bytes();
    let has_word = |t: &str| {
        t.match_indices(name).any(|(i, _)| {
            !(i > 0 && word_char(t.as_bytes()[i - 1])) && !t.as_bytes().get(i + name.len()).is_some_and(|&c| word_char(c))
        })
    };
    ["use", "extern", "mod"].into_iter().any(|k| {
        src.match_indices(k).any(|(i, _)| {
            if i > 0 && word_char(b[i - 1]) || !b.get(i + k.len()).is_some_and(|c| c.is_ascii_whitespace()) {
                return false;
            }
            let rest = src[i + k.len()..].trim_start();
            if k == "mod" {
                return rest.strip_prefix(name).is_some_and(|r| !r.bytes().next().is_some_and(word_char));
            }
            // (the item's text to its `;`: a path, braces, commas, `*`, `as` and spaces only)
            let Some(end) = rest.find(';') else { return false };
            let t = &rest[..end];
            let path = t.bytes().all(|c| word_char(c) || c.is_ascii_whitespace() || b":{},*".contains(&c));
            path && if k == "use" { has_word(t) || t.contains('*') } else { t.starts_with("crate") && has_word(&t[5..]) }
        })
    })
}

/// An impl of one of std's traits whose self type is a type parameter not covered by a local type (`impl<T> Display
/// for T`, `for &T`, E0210), or a `Drop` impl whose self type is not one of the crate's structs, enums or unions (E0120),
/// with the error of the orphan rule rustc reports before it: E0210, a type with no local type in it (`for Vec<S>`,
/// `for (S, S)`, `for u8`, E0117), or std's own impl (`for Box<S>`, E0119). std_trait: whether a trait's name is std's
/// (and not the program's); local: whether a path's last name is one of the crate's types (Some(true)) or std's
/// (Some(false)); one it does not know (an alias, an import's name) is not followed. user_text: the program's own text,
/// where its `use` items are; is_crate: whether a name is a dependency crate's. (line in imp's text, column, message)
pub fn foreign_impl_self_err(
    src: &str, user_text: &str, imp: &SrcItem, std_trait: &dyn Fn(&str) -> bool, local: &dyn Fn(&str) -> Option<bool>, is_crate: &dyn Fn(&str) -> bool,
) -> Option<(usize, usize, String)> {
    use crate::parse::{GArg, TokKind};
    let it = format!("{}}}", src.get(imp.start..imp.end)?);
    let f = parse_file(&it).ok()?;
    let ItemKind::Impl(ig, Some((false, tp)), st, _) = &f.items.first()?.kind else { return None };
    let tseg = tp.segs.last()?;
    // (`fmt::Display`, `std::ops::Drop`: a trait the program has none of by the name is std's)
    if !std_trait(&tseg.name) || tp.segs.first().is_some_and(|s| matches!(s.name.as_str(), "crate" | "self" | "super")) || tseg.fn_args.is_some() {
        return None;
    }
    // (a trait the impl cannot name is rustc's E0405 or E0433 first: a name std's prelude has, or one a `use`, an
    // `extern crate` or a `mod` item gives (or a glob import); a path's first name may also be a crate's. With no
    // `use` the program names the trait with, the impl is left to those errors)
    let nameable = match tp.segs.as_slice() {
        _ if tp.global => true,
        // (a dependency's item the workspace's flattening named `crate__Name`)
        [one] => PRELUDE_TRAITS.contains(&one.name.as_str()) || one.name.match_indices("__").any(|(i, _)| is_crate(&one.name[..i]))
            || item_names(user_text, &one.name),
        [first, ..] => matches!(first.name.as_str(), "std" | "core" | "alloc") || is_crate(&first.name) || item_names(user_text, &first.name),
        [] => false,
    };
    if !nameable {
        return None;
    }
    if tseg.name == "Copy" && matches!(st, PTy::Ref(_, true, _)) {
        return Some((tp.pos.line as usize, tp.pos.col as usize + 1, "the trait `Copy` cannot be implemented for this type (E0206)".into()));
    }
    let drop = tseg.name == "Drop" && tseg.args.is_empty();
    let params: Vec<&str> = ig.params.iter().filter_map(|p| if let GParam::Ty(n, ..) = p { Some(n.as_str()) } else { None }).collect();
    fn single(t: &PTy) -> Option<&crate::parse::Seg> {
        match t {
            PTy::Path(None, p) if p.segs.len() == 1 && p.segs[0].fn_args.is_none() => Some(&p.segs[0]),
            _ => None,
        }
    }
    // (std's fundamental wrappers: `&X`, `&mut X`, `Box<X>`, `Pin<X>` are local where X is)
    let wrapped = |t: &PTy| -> Option<PTy> {
        match t {
            PTy::Ref(_, _, i) => Some((**i).clone()),
            PTy::Path(None, p) => {
                let s = p.segs.last()?;
                let tys: Vec<&PTy> = s.args.iter().filter_map(|a| if let GArg::Ty(t) = a { Some(t) } else { None }).collect();
                (matches!(s.name.as_str(), "Box" | "Pin") && local(&s.name) == Some(false) && tys.len() == 1).then(|| tys[0].clone())
            }
            _ => None,
        }
    };
    // (the type under the wrappers: a parameter (uncovered), a local type, or Some(false) for a foreign one; None: not known)
    enum Under<'a> {
        Param(&'a str),
        Local,
        Foreign,
    }
    // (a type of the header: None where it is not known, a path of a name not known (an alias, an import's) or a
    // trait object; a foreign type is a path std's or a dependency's, or a type no path names)
    let classify = |t: &PTy| -> Option<Under<'_>> {
        let mut under = t.clone();
        let mut depth = 0;
        loop {
            if let Some(n) = single(&under).filter(|s| s.args.is_empty()).and_then(|s| params.iter().find(|p| **p == s.name)) {
                return Some(Under::Param(n));
            }
            if let PTy::Path(None, p) = &under
                && let Some(s) = p.segs.last()
                && local(&s.name) == Some(true)
            {
                return Some(Under::Local);
            }
            match wrapped(&under) {
                Some(i) if depth < 8 => {
                    under = i;
                    depth += 1;
                }
                _ => break,
            }
        }
        match &under {
            PTy::Path(None, p) => p.segs.last().is_some_and(|s| local(&s.name) == Some(false)),
            PTy::Tuple(_) | PTy::Array(..) | PTy::Slice(_) | PTy::Ptr(..) | PTy::Fn(..) | PTy::Never => true,
            _ => false,
        }
        .then_some(Under::Foreign)
    };
    let mut found = classify(st)?;
    // (a foreign self type: the trait's type arguments in order (`impl<..> ForeignTrait<T1, .., Tn> for T0`). The
    // first local one allows the impl, unless a type parameter not covered by a type comes before it (E0210, at that
    // parameter); with neither, E0117)
    if !drop && matches!(found, Under::Foreign) {
        for a in &tseg.args {
            match a {
                GArg::Ty(t) => match classify(t)? {
                    Under::Local => return None,
                    Under::Param(n) => {
                        found = Under::Param(n);
                        break;
                    }
                    Under::Foreign => {}
                },
                GArg::Lifetime(_) => {}
                _ => return None,
            }
        }
    }
    if !drop && matches!(found, Under::Local) {
        return None;
    }
    let toks = crate::parse::tokenize(&it).ok()?;
    let impl_at = toks.iter().position(|t| t.kind == TokKind::Ident && t.text == "impl")?;
    // (the `for` after the trait's path: the first one at the header's depth)
    let mut depth = 0i32;
    let for_at = (impl_at + 1..toks.len()).find(|&i| {
        match toks[i].text.as_str() {
            "<" | "(" | "[" => depth += 1,
            // (not the `>` of a `->`)
            ">" if toks[i - 1].text == "-" && toks[i - 1].joint => {}
            ">" | ")" | "]" => depth -= 1,
            _ => {}
        }
        depth == 0 && toks[i].kind == TokKind::Ident && toks[i].text == "for" && toks.get(i + 1).is_some_and(|t| t.text != "<")
    })?;
    let at = |t: &crate::parse::Tok| (t.line as usize, t.col as usize + 1);
    let (line, col) = match found {
        Under::Param(n) => {
            let p = toks[impl_at + 1..for_at].iter().find(|t| t.kind == TokKind::Ident && t.text == n)?;
            let (l, c) = at(p);
            // (a local type among the trait's arguments: the parameter comes before it)
            let first_local = tseg.args.iter().find_map(|a| match a {
                GArg::Ty(t @ PTy::Path(None, p)) if p.segs.last().is_some_and(|s| local(&s.name) == Some(true)) => Some(ty_compact(t)),
                _ => None,
            });
            return Some((l, c, match first_local {
                Some(lt) => format!("type parameter `{n}` must be covered by another type when it appears before the first local type (`{lt}`) (E0210)"),
                None => format!("type parameter `{n}` must be used as the type parameter for some local type (e.g., `MyStruct<{n}>`) (E0210)"),
            }));
        }
        Under::Local if matches!(st, PTy::Path(None, p) if p.segs.last().is_some_and(|s| s.name == "Box")) => {
            let (l, c) = at(&toks[impl_at]);
            let end = toks[for_at + 1..].iter().find(|t| t.text == "{" || t.text == "where").map_or(it.len(), |t| t.lo as usize);
            let ty = it.get(toks.get(for_at + 1)?.lo as usize..end)?.trim();
            return Some((l, c, format!("conflicting implementations of trait `Drop` for type `{ty}` (E0119)")));
        }
        Under::Local if matches!(st, PTy::Path(None, p) if p.segs.last().is_some_and(|s| local(&s.name) == Some(true))) => return None,
        Under::Local => at(toks.get(for_at + 1)?),
        Under::Foreign => {
            let (l, c) = at(&toks[impl_at]);
            let what = match st {
                PTy::Path(None, p) if p.segs.last().is_some_and(|s| crate::types::Ty::prim(&s.name).is_some() || s.name == "str") => "primitive types",
                PTy::Path(None, _) => "types defined outside of the crate",
                _ => "arbitrary types",
            };
            return Some((l, c, format!("only traits defined in the current crate can be implemented for {what} (E0117)")));
        }
    };
    Some((line, col, "the `Drop` trait may only be implemented for local structs, enums, and unions (E0120)".to_string()))
}

/// A `Drop` impl (its header imp) against the definition of its struct, enum or union (adt): its self type's arguments
/// are its own parameters, each once (E0366), and what its header and where clauses require of them is what the
/// definition requires, or what its fields imply (E0367, as rustc's `ensure_drop_predicates_are_implied_by_item_defn`).
/// supers: each of the program's traits' supertraits. The line in imp's text, and the message
pub fn drop_impl_unmet(src: &str, imp: &SrcItem, adt: &SrcItem, supers: &crate::fxhash::FxMap<String, Vec<String>>) -> Option<(usize, String)> {
    use crate::parse::GArg;
    let it = format!("{}}}", src.get(imp.start..imp.end)?);
    let f = parse_file(&it).ok()?;
    let ItemKind::Impl(ig, Some((false, tp)), PTy::Path(None, sp), _) = &f.items.first()?.kind else { return None };
    if tp.segs.last().is_none_or(|s| s.name != "Drop") {
        return None;
    }
    let at = src.get(adt.start..adt.end)?;
    let af = parse_file(at).ok()?;
    let ad = af.items.first()?;
    let (aname, ag, tys, what): (&String, &Generics, Vec<&PTy>, &str) = match &ad.kind {
        ItemKind::Struct(n, g, fields) | ItemKind::Union(n, g, fields) => (n, g, match fields {
            Fields::Named(v) => v.iter().map(|x| &x.1).collect(),
            Fields::Tuple(v) => v.iter().collect(),
            Fields::Unit => vec![],
        }, if matches!(ad.kind, ItemKind::Union(..)) { "union" } else { "struct" }),
        ItemKind::Enum(n, g, vs) => (n, g, vs.iter().flat_map(|v| match &v.1 {
            Fields::Named(f) => f.iter().map(|x| &x.1).collect::<Vec<_>>(),
            Fields::Tuple(f) => f.iter().collect(),
            Fields::Unit => vec![],
        }).collect(), "enum"),
        _ => return None,
    };
    let seg = sp.segs.last()?;
    if sp.segs.len() != 1 || seg.name != *aname || seg.fn_args.is_some() {
        return None;
    }
    // (the definition's parameters: lifetimes, then the others in their order, as a path writes its arguments)
    let a_lts: Vec<&str> = ag.params.iter().filter_map(|p| if let GParam::Lifetime(l) = p { Some(l.as_str()) } else { None }).collect();
    let a_rest: Vec<&str> = ag.params.iter().filter_map(|p| match p {
        GParam::Ty(n, ..) | GParam::Const(n, ..) => Some(n.as_str()),
        GParam::Lifetime(_) => None,
    }).collect();
    let w_lts: Vec<&str> = seg.args.iter().filter_map(|a| if let GArg::Lifetime(l) = a { Some(l.as_str()) } else { None }).collect();
    let w_rest: Vec<&GArg> = seg.args.iter().filter(|a| !matches!(a, GArg::Lifetime(_) | GArg::Bind(..))).collect();
    // (lifetimes left out (`impl Drop for M`) or another count: other errors' (E0726, E0107))
    if w_lts.len() != a_lts.len() || w_rest.len() != a_rest.len() {
        return None;
    }
    let i_lts: Vec<&str> = ig.params.iter().filter_map(|p| if let GParam::Lifetime(l) = p { Some(l.as_str()) } else { None }).collect();
    let i_rest: Vec<&str> = ig.params.iter().filter_map(|p| match p {
        GParam::Ty(n, ..) | GParam::Const(n, ..) => Some(n.as_str()),
        GParam::Lifetime(_) => None,
    }).collect();
    // (E0366: each argument one of the impl's parameters, each once; `'_` is one of its own)
    let mut map: Vec<(String, String)> = vec![];
    let specialized = "`Drop` impls cannot be specialized (E0366)".to_string();
    for (w, a) in w_lts.iter().zip(&a_lts) {
        if *w == "'_" {
            continue;
        }
        if !i_lts.contains(w) || map.iter().any(|(x, _)| x == w) {
            return Some((1, specialized));
        }
        map.push((w.to_string(), a.to_string()));
    }
    for (w, a) in w_rest.iter().zip(&a_rest) {
        let n = match w {
            GArg::Ty(PTy::Path(None, p)) if p.segs.len() == 1 && p.segs[0].args.is_empty() && p.segs[0].fn_args.is_none() => p.segs[0].name.as_str(),
            GArg::Const(crate::parse::Expr::Path(_, p)) if p.segs.len() == 1 => p.segs[0].name.as_str(),
            _ => return Some((1, specialized)),
        };
        if !i_rest.contains(&n) || map.iter().any(|(x, _)| x == n) {
            return Some((1, specialized));
        }
        map.push((n.to_string(), a.to_string()));
    }
    let to_adt = |n: &str| map.iter().find(|(x, _)| x == n).map(|(_, a)| a.clone());
    // (what the definition gives: its bounds and where clauses, and what its fields imply (RFC 2093's inferred
    // outlives: `&'a T` gives T: 'a))
    let mut k = crate::wf::Known::default();
    k.add_generics(ag);
    for t in &tys {
        k.implied(t, 0);
    }
    // (each parameter's trait bounds there, with their supertraits)
    let short = |p: &Path| p.segs.last().map(|s| s.name.clone()).unwrap_or_default();
    // (each parameter's traits there, with the equations the bound writes: (name, the value's text, None where it is
    // not compared))
    type Eqs = Vec<(String, Option<String>)>;
    let mut a_traits: Vec<(String, String, Eqs)> = vec![];
    let mut a_unsized: Vec<String> = vec![];
    let note = |n: &str, bs: &[Bound], a_traits: &mut Vec<(String, String, Eqs)>, a_unsized: &mut Vec<String>| {
        for b in bs {
            if let Bound::Trait(maybe, p) = b {
                if *maybe {
                    a_unsized.push(n.to_string());
                    continue;
                }
                let eqs = bound_eqs(p, &|x: &str| Some(x.to_string()));
                let mut todo = vec![short(p)];
                let first = short(p);
                while let Some(t) = todo.pop() {
                    // (the same trait again (`T: Iterator` and `where T: Iterator<Item = u8>`): its equations too)
                    if let Some(x) = a_traits.iter_mut().find(|x| x.0 == n && x.1 == t) {
                        if t == first {
                            x.2.extend(eqs.iter().cloned());
                        }
                        continue;
                    }
                    todo.extend(supers.get(&t).into_iter().flatten().cloned());
                    a_traits.push((n.to_string(), t.clone(), if t == first { eqs.clone() } else { vec![] }));
                }
            }
        }
    };
    for p in &ag.params {
        if let GParam::Ty(n, bs, _) = p {
            note(n, bs, &mut a_traits, &mut a_unsized);
        }
    }
    for (t, bs) in &ag.preds {
        if let PTy::Path(None, p) = t {
            if let [s] = p.segs.as_slice() {
                if s.args.is_empty() && !s.name.starts_with('\'') {
                    note(&s.name, bs, &mut a_traits, &mut a_unsized);
                }
            }
        }
    }
    let unmet = |pred: String| format!("`Drop` impl requires `{pred}` but the {what} it is implemented for does not (E0367)");
    // (the impl's requirements, of a parameter of its self type: one not there may be any (`impl<'r, T: 'r> Drop for
    // R<T>`))
    let mut preds: Vec<(&str, &[Bound], u32)> = vec![];
    let mut i_unsized: Vec<&str> = vec![];
    for p in &ig.params {
        if let GParam::Ty(n, bs, _) = p {
            preds.push((n.as_str(), bs.as_slice(), 0));
        }
    }
    for (t, bs) in &ig.preds {
        if let PTy::Path(None, p) = t {
            if let [s] = p.segs.as_slice() {
                if s.args.is_empty() && s.fn_args.is_none() {
                    preds.push((s.name.as_str(), bs.as_slice(), p.pos.line));
                }
            }
        }
    }
    for &(n, bs, _) in &preds {
        if bs.iter().any(|b| matches!(b, Bound::Trait(true, _))) {
            i_unsized.push(n);
        }
    }
    for &(n, bs, line) in &preds {
        let Some(an) = to_adt(n) else { continue };
        let at_line = if line == 0 { 1 } else { line as usize };
        for b in bs {
            match b {
                Bound::Lifetime(l) => {
                    if l == "'static" {
                        if !k.outlives(&an, "'static") {
                            return Some((at_line, unmet(format!("{n}: {l}"))));
                        }
                        continue;
                    }
                    let Some(al) = to_adt(l) else { continue };
                    if !k.outlives(&an, &al) {
                        // (one lifetime outliving another: at the impl, as rustc has it)
                        let ln = if n.starts_with('\'') { 1 } else { at_line };
                        return Some((ln, unmet(format!("{n}: {l}"))));
                    }
                }
                Bound::Trait(true, _) => {}
                Bound::Trait(false, p) => {
                    let t = short(p);
                    // (a marker std gives every type it may (Sized aside, below): not looked at)
                    if matches!(t.as_str(), "Sized") {
                        continue;
                    }
                    match a_traits.iter().find(|x| x.0 == an && x.1 == t) {
                        // (a parameter bounded by one of the program's traits, whose supertraits are not all known:
                        // a trait not found is not reported)
                        None if a_traits.iter().any(|x| x.0 == an && x.1 == "#?") => {}
                        None => return Some((at_line, unmet(format!("{n}: {t}")))),
                        Some(x) => {
                            // (each equation the impl writes is the definition's, its value the same, in the
                            // definition's names. One whose value names a parameter of the impl not in the self type
                            // may hold (`impl<T: Trait<Assoc = U>, U> Drop for Foo<T>`), and one not compared is not
                            // reported)
                            let rename = |x: &str| if i_rest.contains(&x) || i_lts.contains(&x) { to_adt(x) } else { Some(x.to_string()) };
                            let shown = bound_eqs(p, &|x: &str| Some(x.to_string()));
                            for ((bn, bk), (_, bv)) in bound_eqs(p, &rename).into_iter().zip(shown) {
                                let Some(bk) = bk else { continue };
                                let same = match x.2.iter().find(|e| e.0 == bn) {
                                    None => false,
                                    Some((_, None)) => true,
                                    Some((_, Some(ak))) => *ak == bk || !eq_values_apart(src, ak, &bk, &a_lts, &a_rest),
                                };
                                if !same {
                                    return Some((at_line, unmet(format!("<{n} as {t}>::{bn} == {}", bv.unwrap_or(bk)))));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    // (an impl's type parameter is Sized unless it says `?Sized`: the definition's `?Sized` one is not)
    for p in &ig.params {
        if let GParam::Ty(n, ..) = p {
            if let Some(an) = to_adt(n) {
                // (unless a bound there makes it Sized: `T: ?Sized + Clone`, or one of the program's traits whose header
                // names Sized or such a trait (`trait Tr: Sized`), through the supertraits)
                let sized_by_bound = a_traits.iter().any(|x| x.0 == an && matches!(x.1.as_str(), "Clone" | "Copy" | "Default" | "Sized"));
                if a_unsized.contains(&an) && !i_unsized.contains(&n.as_str()) && !sized_by_bound {
                    return Some((1, unmet(format!("{n}: Sized"))));
                }
            }
        }
    }
    None
}

pub fn static_field_unmet(src: &str, it: &SrcItem, statics: &crate::fxhash::FxMap<&str, Vec<usize>>) -> Option<(usize, usize, String)> {
    let text = src.get(it.start..it.end)?;
    let f = parse_file(text).ok()?;
    let item = f.items.first()?;
    let (g, tys): (&Generics, Vec<&PTy>) = match &item.kind {
        ItemKind::Struct(_, g, fields) | ItemKind::Union(_, g, fields) => (g, match fields {
            Fields::Named(v) => v.iter().map(|x| &x.1).collect(),
            Fields::Tuple(v) => v.iter().collect(),
            Fields::Unit => vec![],
        }),
        ItemKind::Enum(_, g, vs) => (g, vs.iter().flat_map(|v| match &v.1 {
            Fields::Named(f) => f.iter().map(|x| &x.1).collect::<Vec<_>>(),
            Fields::Tuple(f) => f.iter().collect(),
            Fields::Unit => vec![],
        }).collect()),
        _ => return None,
    };
    let mut k = crate::wf::Known::default();
    k.add_generics(g);
    if k.tparams.is_empty() {
        return None;
    }
    fn walk(t: &PTy, k: &crate::wf::Known, statics: &crate::fxhash::FxMap<&str, Vec<usize>>, depth: u32) -> Option<(crate::parse::Pos, String)> {
        if depth > 16 {
            return None;
        }
        match t {
            PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => walk(i, k, statics, depth + 1),
            PTy::Tuple(ts) => ts.iter().find_map(|t| walk(t, k, statics, depth + 1)),
            PTy::Fn(ps, r, _) => ps.iter().chain(std::iter::once(&**r)).find_map(|t| walk(t, k, statics, depth + 1)),
            PTy::Path(None, p) => {
                let s = p.segs.last()?;
                // (one of the program's by its name alone: not a parameter of the item's of that name)
                let req = (p.segs.len() == 1 && s.fn_args.is_none() && !k.tparams.contains(&s.name)).then(|| statics.get(s.name.as_str())).flatten();
                let args: Vec<Option<&PTy>> = s
                    .args
                    .iter()
                    .filter_map(|a| match a {
                        crate::parse::GArg::Ty(t) => Some(Some(t)),
                        crate::parse::GArg::Const(_) => Some(None),
                        _ => None,
                    })
                    .collect();
                if let Some(req) = req {
                    for &i in req {
                        let Some(Some(a)) = args.get(i) else { continue };
                        // (the item's type parameters the argument holds, each declared to outlive 'static or not)
                        let Some(sub) = k.sub_of(a) else { continue };
                        if let Some(n) = sub.iter().find(|n| k.tparams.contains(n) && !k.vague.contains(n) && !k.outlives(n, "'static")) {
                            return Some((p.pos, format!("the parameter type `{n}` may not live long enough (it must outlive `'static`, which the type `{}` requires) (E0310)", s.name)));
                        }
                    }
                }
                args.iter().flatten().find_map(|t| walk(t, k, statics, depth + 1)).or_else(|| {
                    s.args.iter().find_map(|a| match a {
                        crate::parse::GArg::Bind(_, t) => walk(t, k, statics, depth + 1),
                        _ => None,
                    })
                })
            }
            PTy::Dyn(bs) | PTy::Impl(bs) => bs.iter().find_map(|b| match b {
                Bound::Trait(_, p) => p.segs.iter().find_map(|s| {
                    s.args.iter().find_map(|a| match a {
                        crate::parse::GArg::Ty(t) | crate::parse::GArg::Bind(_, t) => walk(t, k, statics, depth + 1),
                        _ => None,
                    })
                    .or_else(|| s.fn_args.as_ref().and_then(|(ps, r)| ps.iter().chain(r.as_deref()).find_map(|t| walk(t, k, statics, depth + 1))))
                }),
                Bound::Lifetime(_) => None,
            }),
            _ => None,
        }
    }
    let (p, m) = tys.iter().find_map(|t| walk(t, &k, statics, 0))?;
    Some((it.line + p.line.max(1) as usize - 1, p.col as usize + 1, m))
}

/// What an item's types require of traits' `Self: 'x` bounds (the driver checks them against the traits, which
/// only it sees, and only when a trait has such a bound): an impl's self type outlives what its trait requires; a
/// field's trait object's lifetime (`Box<dyn Wedding<'k> + 'r>`), what its trait requires
/// A path in a field's, a type alias's, an associated type's or a const's type that names a struct or enum with
/// lifetimes (adts: their numbers) and writes none (E0106: nothing to elide them to there), or writes another number
/// of them (E0107): `line:col: msg`. Not in fn pointer, `dyn` and `impl` types, which elide
/// (outer: the type parameters of the impl an associated type is in, which its own generics do not list)
pub fn hidden_lifetimes(src: &str, it: &SrcItem, adts: &crate::fxhash::FxMap<&str, usize>, outer: &[String]) -> Option<String> {
    let text = src.get(it.start..it.end)?;
    let f = parse_file(text).ok()?;
    let item = f.items.first()?;
    let (g, tys): (Option<&Generics>, Vec<&PTy>) = match &item.kind {
        ItemKind::Struct(_, g, fields) | ItemKind::Union(_, g, fields) => (Some(g), match fields {
            Fields::Named(v) => v.iter().map(|x| &x.1).collect(),
            Fields::Tuple(v) => v.iter().collect(),
            Fields::Unit => vec![],
        }),
        ItemKind::Enum(_, g, vs) => (Some(g), vs.iter().flat_map(|v| match &v.1 {
            Fields::Named(f) => f.iter().map(|x| &x.1).collect::<Vec<_>>(),
            Fields::Tuple(f) => f.iter().collect(),
            Fields::Unit => vec![],
        }).collect()),
        ItemKind::Type(_, g, _, Some(t)) => (Some(g), vec![t]),
        ItemKind::Const(_, Some(t), _) | ItemKind::Static(_, _, t, _) => (None, vec![t]),
        _ => return None,
    };
    // (a const's or a static's elided lifetimes are 'static (RFC 1623): only a wrong number is an error)
    let statics = matches!(item.kind, ItemKind::Const(..) | ItemKind::Static(..));
    let mut tparams: Vec<&str> = g.map(|g| g.params.iter().filter_map(|p| if let GParam::Ty(n, ..) = p { Some(n.as_str()) } else { None }).collect()).unwrap_or_default();
    tparams.extend(outer.iter().map(|x| x.as_str()));
    fn walk(t: &PTy, adts: &crate::fxhash::FxMap<&str, usize>, tparams: &[&str], statics: bool, depth: u32) -> Option<(crate::parse::Pos, String)> {
        if depth > 16 {
            return None;
        }
        match t {
            PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => walk(i, adts, tparams, statics, depth + 1),
            PTy::Tuple(ts) => ts.iter().find_map(|t| walk(t, adts, tparams, statics, depth + 1)),
            PTy::Path(None, p) => {
                let s = p.segs.last()?;
                if p.segs.len() == 1 && !tparams.contains(&s.name.as_str()) && s.fn_args.is_none() {
                    if let Some(&n) = adts.get(s.name.as_str()) {
                        let m = s.args.iter().filter(|a| matches!(a, crate::parse::GArg::Lifetime(_))).count();
                        if m == 0 && n > 0 && !statics {
                            return Some((p.pos, "missing lifetime specifier (E0106)".to_string()));
                        }
                        if m > 0 && m != n {
                            let w = |k: usize| if k == 1 { "argument" } else { "arguments" };
                            return Some((p.pos, format!("struct takes {n} lifetime {} but {m} lifetime {} supplied (E0107)", w(n), if m == 1 { "argument was" } else { "arguments were" })));
                        }
                    }
                }
                s.args.iter().find_map(|a| match a {
                    crate::parse::GArg::Ty(t) => walk(t, adts, tparams, statics, depth + 1),
                    _ => None,
                })
            }
            _ => None,
        }
    }
    let (p, m) = tys.iter().find_map(|t| walk(t, adts, &tparams, statics, 0))?;
    Some(format!("{}:{}: {m}", it.line + p.line.max(1) as usize - 1, p.col + 1))
}

/// E0228: an object type in an item's signature, fields, bounds or header whose default lifetime the context leaves
/// indeterminate: a type argument of a struct or enum whose parameter has two lifetime bounds (`Ref2<'a, 'b, dyn Test>`
/// of `struct Ref2<'a, 'b, T: 'a + 'b>`; `ambiguous`, by the place among the type and const parameters), or the value
/// of an associated type's binding to a trait given a lifetime argument, written or elided (`dyn Foo<'a, Item = dyn
/// Bar>`, `dyn Foo<Item = dyn Bar>` of `trait Foo<'a>`; `lt_traits`). An object type that writes a lifetime bound
/// (`dyn Test + 'a`), or under a reference or another type's argument (`&dyn Test`, `Box<dyn Test>`), has a default of
/// its own. A body infers it instead, and is not read. (object-lifetime-default-ambiguous,
/// object-lifetime-default-assoc-ty-binding-item-bounds)
pub fn indeterminate_object_lifetimes(src: &str, it: &SrcItem, ambiguous: &crate::fxhash::FxMap<&str, Vec<bool>>, lt_traits: &[&str]) -> Option<String> {
    let text = src.get(it.start..it.end)?;
    // (an impl's or a trait's header, without its members; a member, inside an impl or a trait of its own (a trait's
    // method may have no body), on the line after)
    let (text, shift) = match it.kind {
        LexKind::ImplHeader | LexKind::TraitHeader => (format!("{text}}}"), 0),
        LexKind::ImplMember(_) => (format!("impl __E {{\n{text}\n}}"), 1),
        LexKind::TraitMember(_) => (format!("trait __E {{\n{text}\n}}"), 1),
        _ => (text.to_string(), 0),
    };
    let f = parse_file(&text).ok()?;
    struct W<'x> {
        ambiguous: &'x crate::fxhash::FxMap<&'x str, Vec<bool>>,
        lt_traits: &'x [&'x str],
        tparams: Vec<String>,
    }
    impl W<'_> {
        fn ty(&self, t: &PTy, unknown: bool, depth: u32) -> Option<crate::parse::Pos> {
            if depth > 24 {
                return None;
            }
            match t {
                PTy::Dyn(bs) => {
                    if unknown && !bs.iter().any(|b| matches!(b, Bound::Lifetime(_))) {
                        if let Some(Bound::Trait(_, p)) = bs.iter().find(|b| matches!(b, Bound::Trait(..))) {
                            return Some(p.pos);
                        }
                    }
                    self.bounds(bs, depth + 1)
                }
                PTy::Impl(bs) => self.bounds(bs, depth + 1),
                PTy::Ref(_, _, i) => self.ty(i, false, depth + 1),
                PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => self.ty(i, unknown, depth + 1),
                PTy::Tuple(ts) => ts.iter().find_map(|t| self.ty(t, unknown, depth + 1)),
                PTy::Fn(ps, r, _) => ps.iter().chain(std::iter::once(&**r)).find_map(|t| self.ty(t, unknown, depth + 1)),
                PTy::Path(q, p) => q.as_deref().and_then(|q| self.ty(q, false, depth + 1)).or_else(|| self.path(p, depth + 1)),
                _ => None,
            }
        }
        fn bounds(&self, bs: &[Bound], depth: u32) -> Option<crate::parse::Pos> {
            bs.iter().find_map(|b| match b {
                Bound::Trait(_, p) => self.path(p, depth),
                Bound::Lifetime(_) => None,
            })
        }
        fn path(&self, p: &Path, depth: u32) -> Option<crate::parse::Pos> {
            use crate::parse::GArg;
            for (k, s) in p.segs.iter().enumerate() {
                let own = k + 1 == p.segs.len() && !(p.segs.len() == 1 && self.tparams.iter().any(|t| *t == s.name));
                let params = own.then(|| self.ambiguous.get(s.name.as_str())).flatten();
                // (rustc's: the binding's value is given no default where the trait has a lifetime argument; for the
                // one GATs' own are dropped by the parser, which checks those)
                let binding = s.args.iter().any(|a| matches!(a, GArg::Lifetime(_))) || self.lt_traits.contains(&s.name.as_str());
                let mut i = 0;
                for a in &s.args {
                    let found = match a {
                        GArg::Ty(t) => {
                            i += 1;
                            self.ty(t, params.and_then(|v| v.get(i - 1)).copied().unwrap_or(false), depth + 1)
                        }
                        GArg::Const(_) => {
                            i += 1;
                            None
                        }
                        GArg::Bind(_, t) => self.ty(t, binding, depth + 1),
                        GArg::Lifetime(_) => None,
                    };
                    if found.is_some() {
                        return found;
                    }
                }
                if let Some((ps, r)) = &s.fn_args {
                    if let Some(x) = ps.iter().chain(r.as_deref()).find_map(|t| self.ty(t, false, depth + 1)) {
                        return Some(x);
                    }
                }
            }
            None
        }
        fn generics(&self, g: &Generics) -> Option<crate::parse::Pos> {
            g.params.iter().find_map(|p| match p {
                GParam::Ty(_, bs, d) => self.bounds(bs, 0).or_else(|| d.as_ref().and_then(|d| self.ty(d, false, 0))),
                _ => None,
            }).or_else(|| g.preds.iter().find_map(|(t, bs)| self.ty(t, false, 0).or_else(|| self.bounds(bs, 0))))
        }
        fn fields(&self, fs: &Fields) -> Option<crate::parse::Pos> {
            match fs {
                Fields::Named(v) => v.iter().find_map(|x| self.ty(&x.1, false, 0)),
                Fields::Tuple(v) => v.iter().find_map(|t| self.ty(t, false, 0)),
                Fields::Unit => None,
            }
        }
        fn item(&mut self, item: &Item, depth: u32) -> Option<crate::parse::Pos> {
            if depth > 8 {
                return None;
            }
            let tps = |g: &Generics| g.params.iter().filter_map(|p| if let GParam::Ty(n, ..) = p { Some(n.clone()) } else { None }).collect::<Vec<_>>();
            match &item.kind {
                ItemKind::Fn(sig, _) => {
                    self.tparams = tps(&sig.generics);
                    self.generics(&sig.generics)
                        .or_else(|| sig.recv_ty.as_ref().and_then(|t| self.ty(t, false, 0)))
                        .or_else(|| sig.params.iter().find_map(|(_, t)| self.ty(t, false, 0)))
                        .or_else(|| sig.ret.as_ref().and_then(|t| self.ty(t, false, 0)))
                }
                ItemKind::Struct(_, g, fs) | ItemKind::Union(_, g, fs) => {
                    self.tparams = tps(g);
                    self.generics(g).or_else(|| self.fields(fs))
                }
                ItemKind::Enum(_, g, vs) => {
                    self.tparams = tps(g);
                    self.generics(g).or_else(|| vs.iter().find_map(|v| self.fields(&v.1)))
                }
                ItemKind::Type(_, g, bs, t) => {
                    self.tparams = tps(g);
                    self.generics(g).or_else(|| self.bounds(bs, 0)).or_else(|| t.as_ref().and_then(|t| self.ty(t, false, 0)))
                }
                ItemKind::Const(_, Some(t), _) | ItemKind::Static(_, _, t, _) => {
                    self.tparams.clear();
                    self.ty(t, false, 0)
                }
                ItemKind::Impl(g, tr, self_ty, items) => {
                    self.tparams = tps(g);
                    let found = self.generics(g).or_else(|| tr.as_ref().and_then(|(_, p)| self.path(p, 0))).or_else(|| self.ty(self_ty, false, 0));
                    found.or_else(|| items.iter().find_map(|i| self.item(i, depth + 1)))
                }
                ItemKind::Trait(_, g, bs, items) => {
                    self.tparams = tps(g);
                    let found = self.generics(g).or_else(|| self.bounds(bs, 0));
                    found.or_else(|| items.iter().find_map(|i| self.item(i, depth + 1)))
                }
                ItemKind::Mod(_, Some(items)) | ItemKind::Extern(items, _) => items.iter().find_map(|i| self.item(i, depth + 1)),
                _ => None,
            }
        }
    }
    let mut w = W { ambiguous, lt_traits, tparams: vec![] };
    let p = f.items.iter().find_map(|i| w.item(i, 0))?;
    Some(format!("{}:{}: cannot deduce the lifetime bound for this trait object type from context (E0228)", it.line + (p.line.max(1 + shift) - shift) as usize - 1, p.col + 1))
}

pub fn trait_obls(src: &str, it: &SrcItem) -> Vec<crate::types::WfObl> {
    let text = &src[it.start..it.end];
    let text = match it.kind {
        LexKind::ImplHeader => format!("{text}}}"),
        _ => text.to_string(),
    };
    let mut out = vec![];
    let Ok(f) = parse_file(&text) else { return out };
    let Some(item) = f.items.first() else { return out };
    match &item.kind {
        ItemKind::Impl(g, Some((false, tp)), self_ty, _) => {
            let mut k = crate::wf::Known::default();
            k.add_generics(g);
            k.implied(self_ty, 0);
            if let Some(sub) = k.sub_of(self_ty).filter(|s| !s.is_empty()) {
                out.extend(k.obl(tp, sub, 1));
            }
        }
        ItemKind::Struct(_, g, fields) | ItemKind::Union(_, g, fields) => {
            let tys: Vec<&PTy> = match fields {
                Fields::Named(v) => v.iter().map(|x| &x.1).collect(),
                Fields::Tuple(v) => v.iter().collect(),
                Fields::Unit => vec![],
            };
            dyn_obls(g, &tys, &mut out);
        }
        ItemKind::Enum(_, g, vars) => {
            let mut tys: Vec<&PTy> = vec![];
            for (_, f, _) in vars {
                match f {
                    Fields::Named(v) => tys.extend(v.iter().map(|x| &x.1)),
                    Fields::Tuple(v) => tys.extend(v.iter()),
                    Fields::Unit => {}
                }
            }
            dyn_obls(g, &tys, &mut out);
        }
        _ => {}
    }
    out
}

/// The last segments' names of the paths t writes (`Erased<'a>`, `Vec<Erased<'a>>`: `Erased`, `Vec`)
fn path_names(t: &PTy, depth: u32) -> Vec<String> {
    let mut out = vec![];
    if depth > 16 {
        return out;
    }
    match t {
        PTy::Path(q, p) => {
            if let Some(q) = q {
                out.extend(path_names(q, depth + 1));
            }
            if let Some(s) = p.segs.last() {
                out.push(s.name.clone());
            }
            for a in p.segs.iter().flat_map(|s| &s.args) {
                if let crate::parse::GArg::Ty(t) | crate::parse::GArg::Bind(_, t) = a {
                    out.extend(path_names(t, depth + 1));
                }
            }
        }
        PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => out.extend(path_names(i, depth + 1)),
        PTy::Tuple(ts) => ts.iter().for_each(|t| out.extend(path_names(t, depth + 1))),
        PTy::Fn(ps, r, _) => {
            ps.iter().for_each(|t| out.extend(path_names(t, depth + 1)));
            out.extend(path_names(r, depth + 1));
        }
        _ => {}
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CallableCapture {
    None,
    Inferred,
    ByValue,
}

/// A closure owns a callable parameter when it passes the parameter by value or calls it through a consuming `FnOnce` bound.
fn callable_capture(c: &Expr, n: &str, sig: &PSig, moves: bool) -> CallableCapture {
    let Some((_, ty)) = sig.params.iter().find(|(p, _)| pat_name(p) == Some(n)) else { return CallableCapture::None };
    // (not a `Copy` one: calling it copies it, which a borrow does (`F: FnOnce() + Copy`))
    let classify = |bs: &[Bound], declared_here: bool| {
        let names: Vec<&str> = bs.iter().filter_map(|b| if let Bound::Trait(false, p) = b { p.segs.last().map(|s| s.name.as_str()) } else { None }).collect();
        let reusable = names.iter().any(|x| matches!(*x, "Fn" | "FnMut"));
        let once = names.contains(&"FnOnce");
        if names.contains(&"Copy") || !(once && !reusable || moves && reusable) {
            return CallableCapture::None;
        }
        // An additional trait can imply Copy or Fn through a supertrait. Use the written capture mode for a
        // directly declared callable bound whose other bounds are lifetimes, even if an instance's F is Copy.
        let direct = |b: &Bound| match b {
            Bound::Lifetime(_) => true,
            Bound::Trait(false, p) => {
                let Some((last, prefix)) = p.segs.split_last() else { return false };
                matches!(last.name.as_str(), "Fn" | "FnMut" | "FnOnce") && last.fn_args.is_some() && match prefix {
                    [] => !p.global,
                    [root, ops] => matches!(root.name.as_str(), "std" | "core") && ops.name == "ops",
                    _ => false,
                }
            }
            _ => false,
        };
        if declared_here && bs.iter().all(direct) { CallableCapture::ByValue } else { CallableCapture::Inferred }
    };
    let bounded = match ty {
        PTy::Impl(bs) => classify(bs, true),
        PTy::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty() => {
            let tp = p.segs[0].name.as_str();
            let mut bs: Vec<Bound> = vec![];
            let mut declared_here = false;
            for g in &sig.generics.params {
                if let GParam::Ty(x, b, _) = g {
                    if x == tp {
                        declared_here = true;
                        bs.extend(b.iter().cloned());
                    }
                }
            }
            for (subj, b) in &sig.generics.preds {
                if matches!(subj, PTy::Path(None, q) if q.segs.len() == 1 && q.segs[0].name == tp && q.segs[0].args.is_empty()) {
                    bs.extend(b.iter().cloned());
                }
            }
            classify(&bs, declared_here)
        }
        _ => CallableCapture::None,
    };
    if bounded != CallableCapture::None && (moves || ast_closure::calls_capture(c, n)) { bounded } else { CallableCapture::None }
}

/// A signature whose parameters' and result's `Self::X` paths held by value are made `_` (whose regions are not read),
/// or None when it writes none. Not one behind a reference (`-> &Self::Output` of an `Index` impl): its regions are
/// elided from `&self` as before, so that the reference itself is still checked (E0515 of `&Test { .. }`)
fn mask_self_assoc(sig: &PSig) -> Option<PSig> {
    // (not a generic associated type with arguments, `Self::Out<'a>`: its lifetimes are read, so that `Self::Out<'a>`
    // and `Self::Out<'b>` stay apart)
    fn is_self_assoc(t: &PTy) -> bool {
        matches!(t, PTy::Path(None, p) if p.segs.len() == 2 && p.segs[0].name == "Self" && p.segs[0].args.is_empty() && p.segs[1].args.is_empty())
    }
    fn has(t: &PTy, depth: u32) -> bool {
        depth < 16
            && (is_self_assoc(t)
                || match t {
                    PTy::Slice(i) | PTy::Array(i, _) => has(i, depth + 1),
                    PTy::Tuple(ts) => ts.iter().any(|t| has(t, depth + 1)),
                    PTy::Fn(ps, r, _) => ps.iter().any(|t| has(t, depth + 1)) || has(r, depth + 1),
                    PTy::Path(None, p) => p.segs.iter().any(|s| s.args.iter().any(|a| matches!(a, crate::parse::GArg::Ty(t) | crate::parse::GArg::Bind(_, t) if has(t, depth + 1)))),
                    _ => false,
                })
    }
    fn mask(t: &mut PTy, depth: u32) {
        if depth > 16 {
            return;
        }
        if is_self_assoc(t) {
            *t = PTy::Infer;
            return;
        }
        match t {
            PTy::Slice(i) | PTy::Array(i, _) => mask(i, depth + 1),
            PTy::Tuple(ts) => ts.iter_mut().for_each(|t| mask(t, depth + 1)),
            PTy::Fn(ps, r, _) => {
                ps.iter_mut().for_each(|t| mask(t, depth + 1));
                mask(r, depth + 1);
            }
            PTy::Path(None, p) => {
                for s in &mut p.segs {
                    for a in &mut s.args {
                        if let crate::parse::GArg::Ty(t) | crate::parse::GArg::Bind(_, t) = a {
                            mask(t, depth + 1);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if !sig.params.iter().any(|(_, t)| has(t, 0)) && !sig.ret.as_ref().is_some_and(|t| has(t, 0)) {
        return None;
    }
    let mut s = sig.clone();
    s.params.iter_mut().for_each(|(_, t)| mask(t, 0));
    if let Some(r) = &mut s.ret {
        mask(r, 0);
    }
    Some(s)
}

/// An impl's associated type's value against the lifetime bounds its trait's declaration gives it (`type Value:
/// 'a;`, E0477): a lifetime of the impl's the value names that the header does not make outlive the bound (`impl<'a>
/// Foo<'static> for &'a i32 { type Value = &'a i32; }`), as (the bound, the value as written). `bounds` are the
/// declaration's, `'static` or the trait's lifetime parameter by its place (`'0`), which the impl's trait path writes
/// `is_alias`: a name of one of the program's type aliases. A value that writes one is not checked: an alias may name
/// a lifetime its body does not use (`type Erased<'a> = ();`), and its body is not read here
pub fn assoc_value_unmet(src: &str, header: &SrcItem, member: &SrcItem, bounds: &[String], is_alias: &dyn Fn(&str) -> bool, lt_bounded: &dyn Fn(&str) -> bool) -> Option<(String, String)> {
    let htext = format!("{}}}", src.get(header.start..header.end)?);
    let hf = parse_file(&htext).ok()?;
    let ItemKind::Impl(g, Some((false, tp)), self_ty, _) = &hf.items.first()?.kind else { return None };
    let mtext = src.get(member.start..member.end)?;
    let mf = parse_file(mtext).ok()?;
    let ItemKind::Type(_, mg, _, Some(value)) = &mf.items.first()?.kind else { return None };
    let mut k = crate::wf::Known::default();
    k.add_generics(g);
    // (a generic associated type's own lifetimes, of which nothing but 'static and themselves is known to outlive
    // another: `type Item<'a> = &'a ();` against `type Item<'a>: 'static;`)
    k.add_generics(mg);
    // A bound on Self constrains the components of the implemented type,
    // not every lifetime mentioned in the impl's trait arguments.
    for (ty, bs) in &mg.preds {
        if matches!(ty, PTy::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "Self") {
            if path_names(self_ty, 0).iter().any(|n| is_alias(n)) { return None; }
            for b in bs {
                if let Bound::Lifetime(l) = b {
                    k.imply_outlives(self_ty, l);
                }
            }
        }
    }
    // (what the header's types imply: the self type's and the trait's type arguments' (`Foo<'a, &'a &'b ()>`, 'b: 'a))
    // (a struct or enum there whose declaration bounds its lifetimes (`struct Static<'a: 'static>`) implies those
    // bounds, which Known does not read: not checked)
    if path_names(self_ty, 0).iter().any(|n| lt_bounded(n)) {
        return None;
    }
    k.implied(self_ty, 0);
    for s in &tp.segs {
        for a in &s.args {
            if let crate::parse::GArg::Ty(t) = a {
                if path_names(t, 0).iter().any(|n| lt_bounded(n)) {
                    return None;
                }
                k.implied(t, 0);
            }
        }
    }
    let args: Vec<&String> = tp.segs.last()?.args.iter().filter_map(|a| if let crate::parse::GArg::Lifetime(l) = a { Some(l) } else { None }).collect();
    if path_names(value, 0).iter().any(|n| is_alias(n)) {
        return None;
    }
    let mut named = vec![];
    named_lifetimes_deep(value, &mut named, 0);
    let own: Vec<&String> = mg.params.iter().filter_map(|p| if let GParam::Lifetime(l) = p { Some(l) } else { None }).collect();
    for b in bounds {
        let x = if b == "'static" {
            b.clone()
        } else if let Some(i) = b.strip_prefix("'g") {
            // (a lifetime of the generic associated type's own, by its place: `'g0` for the first)
            (*own.get(i.parse::<usize>().ok()?)?).clone()
        } else {
            (*args.get(b[1..].parse::<usize>().ok()?)?).clone()
        };
        if x == "'_" {
            continue;
        }
        // (the impl's own lifetimes only: one a `for<..>` in the value binds is the value's)
        for l in named.iter().filter(|l| k.lts.contains(l)) {
            if !k.vague.contains(l) && !k.outlives(l, &x) {
                return Some((x, crate::parse::ty_text(value)));
            }
        }
    }
    None
}

/// An impl's generic associated type with no where clause, for a declaration whose where clause asks outlives of
/// lifetimes (`type Item<'a> where Self: 'a;`, `where 't: 'a`): rustc asks the impl's value to repeat them, and reports
/// at the value what does not hold whatever the lifetimes are: `Self: 'a` of `impl<'s> S for &'s u8` (E0477, "the type
/// `&'s u8` does not fulfill the required lifetime"), of `impl<T> S for Vec<T>` (E0309), `'t: 'a` of the trait's lifetime
/// (E0478). `theader`, `decl`: the trait's header and the declaration; `iheader`, `member`: the impl's. Only a self type
/// of paths, references and tuples with lifetimes and parameters the impl names is read, and only `Self` and lifetimes
/// as the predicates' subjects
pub fn gat_where_unmet(src: &str, theader: &SrcItem, decl: &SrcItem, iheader: &SrcItem, member: &SrcItem, is_alias: &dyn Fn(&str) -> bool, lt_bounded: &dyn Fn(&str) -> bool) -> Option<String> {
    let df = parse_file(src.get(decl.start..decl.end)?).ok()?;
    let ItemKind::Type(_, dg, _, None) = &df.items.first()?.kind else { return None };
    if dg.preds.is_empty() {
        return None;
    }
    let mf = parse_file(src.get(member.start..member.end)?).ok()?;
    let ItemKind::Type(_, mg, _, Some(_)) = &mf.items.first()?.kind else { return None };
    if !mg.preds.is_empty() {
        return None;
    }
    let tf = parse_file(&format!("{}}}", src.get(theader.start..theader.end)?)).ok()?;
    let ItemKind::Trait(_, tg, _, _) = &tf.items.first()?.kind else { return None };
    let hf = parse_file(&format!("{}}}", src.get(iheader.start..iheader.end)?)).ok()?;
    let ItemKind::Impl(ig, Some((false, tp)), self_ty, _) = &hf.items.first()?.kind else { return None };
    let lts = |g: &Generics| -> Vec<String> { g.params.iter().filter_map(|p| if let GParam::Lifetime(l) = p { Some(l.clone()) } else { None }).collect() };
    let (d_own, m_own, t_lts) = (lts(dg), lts(mg), lts(tg));
    if d_own.len() != m_own.len() {
        return None;
    }
    let t_args: Vec<String> = tp.segs.last()?.args.iter().filter_map(|a| if let crate::parse::GArg::Lifetime(l) = a { Some(l.clone()) } else { None }).collect();
    // (a lifetime of the declaration's as the impl names it)
    let map = |l: &str| -> Option<String> {
        if l == "'static" {
            return Some(l.to_string());
        }
        if let Some(i) = d_own.iter().position(|x| x == l) {
            return m_own.get(i).cloned();
        }
        let i = t_lts.iter().position(|x| x == l)?;
        t_args.get(i).cloned().filter(|a| a != "'_")
    };
    // (the self type: lifetimes and type parameters only where it is read whole)
    fn plain(t: &PTy, depth: u32) -> bool {
        depth < 12
            && match t {
                PTy::Ref(l, _, i) => l.is_some() && plain(i, depth + 1),
                PTy::Tuple(ts) => ts.iter().all(|t| plain(t, depth + 1)),
                PTy::Slice(i) | PTy::Array(i, _) => plain(i, depth + 1),
                PTy::Path(None, p) => p.segs.iter().all(|s| s.fn_args.is_none() && s.args.iter().all(|a| match a {
                    crate::parse::GArg::Ty(t) => plain(t, depth + 1),
                    crate::parse::GArg::Lifetime(l) => l != "'_",
                    _ => false,
                })),
                _ => false,
            }
    }
    // (a type alias may drop a lifetime it names (`type Erased<'s> = ();`), and its body is not read here)
    if !plain(self_ty, 0) || path_names(self_ty, 0).iter().any(|n| lt_bounded(n) || is_alias(n)) {
        return None;
    }
    let mut k = crate::wf::Known::default();
    k.add_generics(ig);
    k.add_generics(mg);
    k.implied(self_ty, 0);
    // (and what the trait's type arguments imply: `A<'s, &'s &'t ()>` gives `'t: 's`)
    for s in &tp.segs {
        for a in &s.args {
            if let crate::parse::GArg::Ty(t) = a {
                if path_names(t, 0).iter().any(|n| lt_bounded(n) || is_alias(n)) {
                    return None;
                }
                k.implied(t, 0);
            }
        }
    }
    let mut named = vec![];
    named_lifetimes_deep(self_ty, &mut named, 0);
    let tparams: Vec<String> = path_names(self_ty, 0).into_iter().filter(|n| k.tparams.contains(n)).collect();
    for (subj, bs) in &dg.preds {
        let PTy::Path(None, p) = subj else { continue };
        if p.segs.len() != 1 || !p.segs[0].args.is_empty() {
            continue;
        }
        let s = p.segs[0].name.as_str();
        for b in bs {
            let Bound::Lifetime(l) = b else { continue };
            let Some(y) = map(l) else { return None };
            if s == "Self" {
                for x in named.iter().filter(|x| *x != "'static") {
                    if !k.lts.contains(x) || k.vague.contains(x) {
                        return None;
                    }
                    if !k.outlives(x, &y) {
                        return Some(format!("the type `{}` does not fulfill the required lifetime (it must outlive `{y}`) (E0477)", crate::parse::ty_text(self_ty)));
                    }
                }
                for n in &tparams {
                    if k.vague.contains(n) {
                        return None;
                    }
                    if !k.outlives(n, &y) {
                        return Some(format!("the parameter type `{n}` may not live long enough (it must outlive `{y}`) (E0309)"));
                    }
                }
            } else if s.starts_with('\'') {
                let Some(x) = map(s) else { return None };
                if !k.outlives(&x, &y) {
                    return Some(format!("lifetime bound not satisfied (`{x}` must outlive `{y}`, which the trait's declaration of the type asks) (E0478)"));
                }
            }
        }
    }
    None
}

/// A trait's generic associated type that its other items use with arguments their signatures relate, without those
/// bounds on its declaration: rustc asks for them ("missing required bound on `Cursor`", `where Self: 'a` for `fn
/// cursor(&self) -> Self::Cursor<'_>`, generic-associated-types/issue-70304.rs, self-outlives-lint.rs). As rustc's
/// check_gat_where_clauses: an item that uses the type (a method's parameters and result, a result's `impl Trait` (an
/// `async fn`'s future) as an item of its own, another associated type's bounds) requires, of each lifetime argument but
/// `'static`, the type and lifetime arguments it knows to outlive it, from its where clauses and its parameters' types
/// (`&'a self`: `Self: 'a`; for another generic associated type, the bounds it requires itself); the type requires what
/// every item that uses it requires, until none grows. Read by name: what is not followed requires nothing (a use by
/// another path, a lifetime a binder binds, a type not read whole, an alias), and a name that a trait bound of the
/// declaration may bound is taken as proven. (line, col, message) of the first such type
pub fn gat_missing_bounds(src: &str, header: &SrcItem, members: &[&SrcItem], is_alias: &dyn Fn(&str) -> bool, plain_adt: &dyn Fn(&str) -> Option<bool>) -> Option<(usize, usize, String)> {
    use crate::parse::GArg;
    let hf = parse_file(&format!("{}}}", src.get(header.start..header.end)?)).ok()?;
    let ItemKind::Trait(tname, tg, sups, _) = &hf.items.first()?.kind else { return None };
    fn lts(g: &Generics) -> Vec<String> {
        g.params.iter().filter_map(|p| if let GParam::Lifetime(l) = p { Some(l.clone()) } else { None }).collect()
    }
    fn tys(g: &Generics) -> Vec<String> {
        g.params.iter().filter_map(|p| if let GParam::Ty(n, ..) = p { Some(n.clone()) } else { None }).collect()
    }
    // (the members, and the text of each one's signature, comments blanked)
    let mut ms: Vec<(Item, String)> = vec![];
    for it in members {
        let raw = src.get(it.start..it.end)?;
        let mut f = crate::parse::parse_trait_member(raw).ok()?;
        if f.items.len() != 1 {
            return None;
        }
        let item = f.items.pop()?;
        let text = crate::cfg::blank_comments(raw);
        let sig = match &item.kind {
            ItemKind::Fn(..) => text.split('{').next().unwrap_or("").to_string(),
            ItemKind::Type(..) | ItemKind::Const(..) => text.to_string(),
            _ => return None,
        };
        ms.push((item, sig));
    }
    // (the generic associated types: member index, name, own lifetimes and types; one with a const parameter is not read)
    let gats: Vec<(usize, String, Vec<String>, Vec<String>)> = ms
        .iter()
        .enumerate()
        .filter_map(|(i, (it, _))| match &it.kind {
            ItemKind::Type(n, g, ..) if !g.params.is_empty() && !g.params.iter().any(|p| matches!(p, GParam::Const(..))) => Some((i, n.clone(), lts(g), tys(g))),
            _ => None,
        })
        .collect();
    if gats.is_empty() {
        return None;
    }
    // (what is declared known: (longer, shorter) by name)
    fn facts(g: &Generics, k: &mut Vec<(String, String)>) {
        for p in &g.params {
            if let GParam::Ty(n, bs, _) = p {
                k.extend(bs.iter().filter_map(|b| if let Bound::Lifetime(l) = b { Some((n.clone(), l.clone())) } else { None }));
            }
        }
        for (t, bs) in &g.preds {
            if let PTy::Path(None, p) = t
                && let [s] = p.segs.as_slice()
                && s.args.is_empty()
            {
                k.extend(bs.iter().filter_map(|b| if let Bound::Lifetime(l) = b { Some((s.name.clone(), l.clone())) } else { None }));
            }
        }
    }
    let (t_lts, t_tys) = (lts(tg), tys(tg));
    let mut base = vec![];
    facts(tg, &mut base);
    base.extend(sups.iter().filter_map(|b| if let Bound::Lifetime(l) = b { Some(("Self".to_string(), l.clone())) } else { None }));
    /// One item's uses of a generic associated type: (the region (None: not followed), the parameter it is given
    /// for), (the type, the parameter), whether a use is not followed, whether it uses it at all
    #[derive(Default)]
    struct Use {
        lts: Vec<(Option<String>, String)>,
        tys: Vec<(PTy, String)>,
        unknown: bool,
        any: bool,
    }
    /// The type (its name, own lifetimes and types), the trait's (its name, lifetimes and types), the lifetimes the
    /// item names (the trait's and its own), and the lifetime an elided one of the result is (the receiver's)
    struct Cx {
        gat: String,
        own_lts: Vec<String>,
        own_tys: Vec<String>,
        tname: String,
        t_lts: Vec<String>,
        t_tys: Vec<String>,
        scope: Vec<String>,
        self_lt: Option<String>,
    }
    fn name_path(n: &str) -> PTy {
        PTy::Path(None, Path { call_origin: None, global: false, segs: vec![crate::parse::Seg { name: n.to_string(), args: vec![], fn_args: None, text: String::new() }], pos: Default::default() })
    }
    fn is_name(t: &PTy, n: &str) -> bool {
        matches!(t, PTy::Path(None, p) if !p.global && p.segs.len() == 1 && p.segs[0].name == n && p.segs[0].args.is_empty())
    }
    // (a use: `Self::G<..>`, or `<Self as Trait<its parameters>>::G<..>`)
    fn mention(q: Option<&PTy>, p: &Path, cx: &Cx, in_fn: bool, output: bool, u: &mut Use) {
        u.any = true;
        let n = p.segs.len();
        let direct = q.is_none() && !p.global && n == 2 && p.segs[0].name == "Self" && p.segs[0].args.is_empty();
        let qualified = q.is_some_and(|q| is_name(q, "Self")) && n >= 2 && p.segs[n - 2].name == cx.tname && p.segs[..n - 2].iter().all(|s| s.args.is_empty()) && {
            let a = &p.segs[n - 2].args;
            a.len() == cx.t_lts.len() + cx.t_tys.len()
                && a.iter().zip(cx.t_lts.iter().chain(cx.t_tys.iter())).enumerate().all(|(i, (a, x))| match a {
                    GArg::Lifetime(l) => i < cx.t_lts.len() && l == x,
                    GArg::Ty(t) => i >= cx.t_lts.len() && is_name(t, x),
                    _ => false,
                })
        };
        let args = &p.segs[n - 1].args;
        let al: Vec<&String> = args.iter().filter_map(|a| if let GArg::Lifetime(l) = a { Some(l) } else { None }).collect();
        let at: Vec<&PTy> = args.iter().filter_map(|a| if let GArg::Ty(t) = a { Some(t) } else { None }).collect();
        if !(direct || qualified) || p.segs[n - 1].fn_args.is_some() || args.iter().any(|a| matches!(a, GArg::Bind(..))) || al.len() != cx.own_lts.len() || at.len() != cx.own_tys.len() {
            u.unknown = true;
            return;
        }
        let mut rs: Vec<(Option<String>, String)> = cx.t_lts.iter().map(|l| (Some(l.clone()), l.clone())).collect();
        for (l, x) in al.into_iter().zip(cx.own_lts.iter()) {
            let r = match l.as_str() {
                "'static" => Some(l.clone()),
                "'_" => cx.self_lt.clone().filter(|_| output && !in_fn),
                _ => cx.scope.contains(l).then(|| l.clone()),
            };
            rs.push((r, x.clone()));
        }
        for r in rs {
            if !u.lts.contains(&r) {
                u.lts.push(r);
            }
        }
        let mut ts: Vec<(PTy, String)> = vec![(name_path("Self"), "Self".to_string())];
        ts.extend(cx.t_tys.iter().map(|t| (name_path(t), t.clone())));
        ts.extend(at.into_iter().zip(cx.own_tys.iter()).map(|(t, x)| (t.clone(), x.clone())));
        for (t, x) in ts {
            let text = crate::parse::ty_text(&t);
            if !u.tys.iter().any(|(a, b)| *b == x && crate::parse::ty_text(a) == text) {
                u.tys.push((t, x));
            }
        }
    }
    // (the uses in t: of the item's own (cur), or of a result's `impl Trait`, an item of its own; a parameter's `impl
    // Trait` is a type parameter, whose bounds rustc does not read)
    fn walk(t: &PTy, cx: &Cx, in_fn: bool, output: bool, cur: usize, uses: &mut Vec<Use>, depth: u32) {
        if depth > 24 {
            uses[cur].unknown = true;
            return;
        }
        match t {
            PTy::Path(q, p) => {
                if let Some(q) = q {
                    walk(q, cx, in_fn, output, cur, uses, depth + 1);
                }
                if p.segs.iter().enumerate().any(|(i, s)| s.name == cx.gat && (i > 0 || q.is_some())) {
                    if p.segs.last().is_some_and(|s| s.name == cx.gat) {
                        mention(q.as_deref(), p, cx, in_fn, output, &mut uses[cur]);
                    } else {
                        uses[cur].any = true;
                        uses[cur].unknown = true;
                    }
                }
                // (an `async fn`'s future, `-> impl Future<Output = T>`: an item of its own)
                let mut at = cur;
                if q.is_none() && output && !in_fn && p.segs.len() == 1 && p.segs[0].name == "__AsyncFut" {
                    uses.push(Use::default());
                    at = uses.len() - 1;
                }
                walk_args(p, cx, in_fn, output, at, uses, depth);
            }
            PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => walk(i, cx, in_fn, output, cur, uses, depth + 1),
            PTy::Tuple(ts) => {
                for t in ts {
                    walk(t, cx, in_fn, output, cur, uses, depth + 1);
                }
            }
            PTy::Fn(ps, r, _) => {
                for t in ps.iter().chain(std::iter::once(&**r)) {
                    walk(t, cx, true, output, cur, uses, depth + 1);
                }
            }
            PTy::Dyn(bs) | PTy::Impl(bs) => {
                if matches!(t, PTy::Impl(_)) {
                    if !output || in_fn {
                        return;
                    }
                    uses.push(Use::default());
                }
                let at = if matches!(t, PTy::Impl(_)) { uses.len() - 1 } else { cur };
                for b in bs {
                    if let Bound::Trait(_, p) = b {
                        walk_args(p, cx, in_fn, output, at, uses, depth);
                    }
                }
            }
            PTy::Macro(_) => uses[cur].unknown = true,
            _ => {}
        }
    }
    fn walk_args(p: &Path, cx: &Cx, in_fn: bool, output: bool, cur: usize, uses: &mut Vec<Use>, depth: u32) {
        for s in &p.segs {
            for a in &s.args {
                if let GArg::Ty(t) | GArg::Bind(_, t) = a {
                    walk(t, cx, in_fn, output, cur, uses, depth + 1);
                }
            }
            if let Some((ps, r)) = &s.fn_args {
                for t in ps.iter().chain(r.as_deref()) {
                    walk(t, cx, true, output, cur, uses, depth + 1);
                }
            }
        }
    }
    // (the paths named g in what the item writes, to tell that every use is read: its text names g as often)
    fn count(t: &PTy, g: &str) -> usize {
        let mut ns = vec![];
        crate::wf::names(t, &mut ns);
        ns.iter().filter(|n| *n == g).count()
    }
    fn count_bounds(bs: &[Bound], g: &str) -> usize {
        bs.iter().map(|b| if let Bound::Trait(_, p) = b { count(&PTy::Path(None, p.clone()), g) } else { 0 }).sum()
    }
    fn count_generics(gs: &Generics, g: &str) -> usize {
        let ps: usize = gs.params.iter().map(|p| if let GParam::Ty(_, b, d) = p { count_bounds(b, g) + d.as_ref().map_or(0, |d| count(d, g)) } else { 0 }).sum();
        ps + gs.preds.iter().map(|(t, b)| count(t, g) + count_bounds(b, g)).sum::<usize>()
    }
    fn text_count(text: &str, g: &str) -> usize {
        let b = text.as_bytes();
        let id = |c: u8| c == b'_' || c.is_ascii_alphanumeric();
        text.match_indices(g).filter(|&(i, _)| (i == 0 || !id(b[i - 1])) && b.get(i + g.len()).is_none_or(|&c| !id(c))).count()
    }
    // (the lifetimes and type parameters t is made of; false: a part is not read)
    fn comps(t: &PTy, scope: &[String], tps: &[String], out: &mut Vec<String>, is_alias: &dyn Fn(&str) -> bool, plain_adt: &dyn Fn(&str) -> Option<bool>, depth: u32) -> bool {
        const PRIMS: &[&str] = &["i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64", "bool", "char", "str"];
        if depth > 16 {
            return false;
        }
        match t {
            PTy::Ref(Some(l), _, i) if l == "'static" || scope.contains(l) => {
                out.push(l.clone());
                comps(i, scope, tps, out, is_alias, plain_adt, depth + 1)
            }
            PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => comps(i, scope, tps, out, is_alias, plain_adt, depth + 1),
            PTy::Tuple(ts) => ts.iter().all(|t| comps(t, scope, tps, out, is_alias, plain_adt, depth + 1)),
            PTy::Never => true,
            PTy::Path(None, p) if !p.global && !p.segs.is_empty() => {
                let last = &p.segs[p.segs.len() - 1];
                if p.segs.len() == 1 && last.args.is_empty() && last.fn_args.is_none() {
                    if tps.contains(&last.name) {
                        out.push(last.name.clone());
                        return true;
                    }
                    if PRIMS.contains(&last.name.as_str()) {
                        return true;
                    }
                }
                // (a struct or enum of the program with no lifetime parameter, or one of std's the program does not
                // define, whose arguments are its parts)
                let plain = plain_adt(&last.name).unwrap_or_else(|| crate::wf::PLAIN_ADTS.contains(&last.name.as_str()));
                if tps.contains(&p.segs[0].name) || p.segs[0].name == "Self" || p.segs[..p.segs.len() - 1].iter().any(|s| !s.args.is_empty()) || last.fn_args.is_some() || is_alias(&last.name) || !plain {
                    return false;
                }
                last.args.iter().all(|a| match a {
                    GArg::Ty(t) => comps(t, scope, tps, out, is_alias, plain_adt, depth + 1),
                    GArg::Const(_) => true,
                    _ => false,
                })
            }
            _ => false,
        }
    }
    // (what a parameter's type implies, being well formed: of `&'a T`, that T's parts outlive 'a)
    fn implied(t: &PTy, scope: &[String], tps: &[String], k: &mut Vec<(String, String)>, is_alias: &dyn Fn(&str) -> bool, plain_adt: &dyn Fn(&str) -> Option<bool>, depth: u32) {
        if depth > 16 {
            return;
        }
        match t {
            PTy::Ref(l, _, i) => {
                if let Some(l) = l.as_ref().filter(|l| *l == "'static" || scope.contains(l)) {
                    let mut cs = vec![];
                    if comps(i, scope, tps, &mut cs, is_alias, plain_adt, 0) {
                        k.extend(cs.into_iter().map(|c| (c, l.clone())));
                    }
                }
                implied(i, scope, tps, k, is_alias, plain_adt, depth + 1);
            }
            PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => implied(i, scope, tps, k, is_alias, plain_adt, depth + 1),
            PTy::Tuple(ts) => {
                for t in ts {
                    implied(t, scope, tps, k, is_alias, plain_adt, depth + 1);
                }
            }
            PTy::Path(None, p) if !p.segs.last().is_some_and(|s| is_alias(&s.name)) => {
                for s in &p.segs {
                    for a in &s.args {
                        if let GArg::Ty(t) = a {
                            implied(t, scope, tps, k, is_alias, plain_adt, depth + 1);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    fn outlives(k: &[(String, String)], a: &str, b: &str) -> bool {
        crate::wf::Known { pairs: k.to_vec(), ..Default::default() }.outlives(a, b)
    }
    // (what item j requires of the type g, in g's parameters: a set for each item among its uses, none if it uses
    // none of them)
    let required = |g: &(usize, String, Vec<String>, Vec<String>), j: usize, req: &[Vec<(String, String)>]| -> Vec<Vec<(String, String)>> {
        let (it, sig) = &ms[j];
        let (hg, recv, params, ret, bs, v): (&Generics, Option<&PTy>, Vec<&PTy>, Option<&PTy>, &[Bound], Option<&PTy>) = match &it.kind {
            ItemKind::Fn(fs, _) => (&fs.generics, fs.recv_ty.as_ref(), fs.params.iter().map(|(_, t)| t).collect(), fs.ret.as_ref(), &[], None),
            ItemKind::Type(_, hg, bs, v) => (hg, None, vec![], None, bs.as_slice(), v.as_ref()),
            _ => return vec![],
        };
        let mut scope = t_lts.clone();
        scope.extend(lts(hg));
        let mut tps = vec!["Self".to_string()];
        tps.extend(t_tys.iter().cloned().chain(tys(hg)));
        let mut k = base.clone();
        facts(hg, &mut k);
        k.extend(req[j].iter().cloned());
        // (`&self`, `&'a mut self`, `self: &'a Self`: Self outlives its lifetime, which an elided one of the result is)
        let mut self_lt = None;
        match recv {
            Some(PTy::Ref(l, _, i)) if is_name(i, "Self") => {
                let l = l.clone().filter(|l| l != "'_").unwrap_or_else(|| "'#self".to_string());
                k.push(("Self".to_string(), l.clone()));
                self_lt = Some(l);
            }
            Some(t) => implied(t, &scope, &tps, &mut k, is_alias, plain_adt, 0),
            None => {}
        }
        for t in &params {
            implied(t, &scope, &tps, &mut k, is_alias, plain_adt, 0);
        }
        let cx = Cx { gat: g.1.clone(), own_lts: g.2.clone(), own_tys: g.3.clone(), tname: tname.clone(), t_lts: t_lts.clone(), t_tys: t_tys.clone(), scope: scope.clone(), self_lt: self_lt.clone() };
        let mut uses = vec![Use::default()];
        for t in recv.into_iter().chain(params.iter().copied()) {
            walk(t, &cx, false, false, 0, &mut uses, 0);
        }
        if let Some(r) = ret {
            walk(r, &cx, false, true, 0, &mut uses, 0);
        }
        for b in bs {
            if let Bound::Trait(_, p) = b {
                walk_args(p, &cx, false, false, 0, &mut uses, 0);
            }
        }
        // (a use in what is not read here (a where clause, a bound the parser drops) may be one rustc reads: then the
        // item requires nothing)
        let n = recv.into_iter().chain(params.iter().copied()).chain(ret).chain(v).map(|t| count(t, &g.1)).sum::<usize>() + count_bounds(bs, &g.1) + count_generics(hg, &g.1);
        if text_count(sig, &g.1) != n {
            return vec![vec![]];
        }
        scope.extend(self_lt);
        let mut sets = vec![];
        for u in uses.iter().filter(|u| u.any) {
            let mut s: Vec<(String, String)> = vec![];
            for (r, rp) in u.lts.iter().filter(|_| !u.unknown) {
                let Some(r) = r.as_deref().filter(|r| *r != "'static") else { continue };
                for (t, tp) in &u.tys {
                    let mut cs = vec![];
                    if comps(t, &scope, &tps, &mut cs, is_alias, plain_adt, 0) && cs.iter().all(|c| outlives(&k, c, r)) && !s.contains(&(tp.clone(), rp.clone())) {
                        s.push((tp.clone(), rp.clone()));
                    }
                }
                for (r2, rp2) in &u.lts {
                    let Some(r2) = r2.as_deref().filter(|r2| *r2 != "'static" && *r2 != r) else { continue };
                    if outlives(&k, r, r2) && !s.contains(&(rp.clone(), rp2.clone())) {
                        s.push((rp.clone(), rp2.clone()));
                    }
                }
            }
            sets.push(s);
        }
        sets
    };
    // (each type requires what all the items that use it require, until none grows)
    let mut req: Vec<Vec<(String, String)>> = vec![vec![]; ms.len()];
    for _ in 0..16 {
        let mut grew = false;
        for g in &gats {
            let mut all: Option<Vec<(String, String)>> = None;
            for j in (0..ms.len()).filter(|&j| j != g.0) {
                for s in required(g, j, &req) {
                    match &mut all {
                        Some(a) => a.retain(|x| s.contains(x)),
                        None => all = Some(s),
                    }
                }
            }
            for x in all.unwrap_or_default() {
                if !req[g.0].contains(&x) {
                    req[g.0].push(x);
                    grew = true;
                }
            }
        }
        if !grew {
            break;
        }
    }
    // (what the declaration proves: the trait's bounds and its own; a name that a trait bound may bound is taken as
    // proven (`trait Tr: Any`))
    fn vague_of(subj: &PTy, bs: &[Bound], vague: &mut Vec<String>) {
        let simple = matches!(subj, PTy::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty());
        for b in bs {
            let plain = match b {
                Bound::Trait(maybe, p) => *maybe || (p.segs.last().is_some_and(|s| !crate::wf::may_bound_self(&s.name)) && !p.segs.iter().any(|s| s.args.iter().any(|a| matches!(a, GArg::Lifetime(_))))),
                Bound::Lifetime(_) => simple,
            };
            if !plain {
                crate::wf::names(subj, vague);
                if let Bound::Trait(_, p) = b {
                    crate::wf::names(&PTy::Path(None, p.clone()), vague);
                }
            }
        }
    }
    for g in &gats {
        let ItemKind::Type(_, gg, ..) = &ms[g.0].0.kind else { continue };
        if req[g.0].is_empty() {
            continue;
        }
        let mut k = base.clone();
        facts(gg, &mut k);
        let mut vague: Vec<String> = vec![];
        vague_of(&name_path("Self"), sups, &mut vague);
        for gs in [tg, gg] {
            for p in &gs.params {
                if let GParam::Ty(n, bs, _) = p {
                    vague_of(&name_path(n), bs, &mut vague);
                }
            }
            for (t, bs) in &gs.preds {
                vague_of(t, bs, &mut vague);
            }
        }
        let unmet = req[g.0].iter().filter(|(a, b)| !vague.contains(a) && !vague.contains(b) && !outlives(&k, a, b)).count();
        if unmet == 0 {
            continue;
        }
        let line = members[g.0].line + (ms[g.0].0.line as usize).max(1) - 1;
        let col = src.lines().nth(line - 1).and_then(|l| l.find("type")).map_or(1, |c| c + 1);
        let s = if unmet > 1 { "s" } else { "" };
        return Some((line, col, format!("missing required bound{s} on `{}`", g.1)));
    }
    None
}

/// The lifetime bounds a generic associated type's declaration gives it by its own lifetimes (`type Item<'a>: 'a;`),
/// as `'g0` for the first of them, which the program's summaries do not keep (assoc_value_unmet reads them)
pub fn gat_own_lifetime_bounds(member: &str) -> Vec<String> {
    let Ok(f) = parse_file(member) else { return vec![] };
    let Some(ItemKind::Type(_, g, bs, None)) = f.items.first().map(|i| &i.kind) else { return vec![] };
    let own: Vec<&String> = g.params.iter().filter_map(|p| if let GParam::Lifetime(l) = p { Some(l) } else { None }).collect();
    bs.iter()
        .filter_map(|b| if let Bound::Lifetime(l) = b { own.iter().position(|x| *x == l).map(|i| format!("'g{i}")) } else { None })
        .collect()
}

fn dyn_obls(g: &Generics, tys: &[&PTy], out: &mut Vec<crate::types::WfObl>) {
    let mut k = None;
    for t in tys.iter().filter(|t| has_dyn_syn(t)) {
        let k = k.get_or_insert_with(|| {
            let mut k = crate::wf::Known::default();
            k.add_generics(g);
            k
        });
        let start = out.len();
        k.dyn_obls(t, None, out, 0);
        if let Some(pos) = crate::wf::pos_of(t) {
            for obligation in &mut out[start..] {
                obligation.line = pos.line.into();
                obligation.col = pos.col;
            }
        }
    }
}

fn has_dyn_syn(t: &PTy) -> bool {
    match t {
        PTy::Dyn(_) => true,
        PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => has_dyn_syn(i),
        PTy::Tuple(ts) => ts.iter().any(has_dyn_syn),
        PTy::Path(_, p) => p.segs.iter().any(|s| s.args.iter().any(|a| matches!(a, crate::parse::GArg::Ty(t) if has_dyn_syn(t)))),
        _ => false,
    }
}

/// rustc's inference of a struct's or enum's outlives requirements from its fields does not end when a field names the
/// type itself with a projection of a parameter that a lifetime parameter bounds (`next: Box<List<'a, T::Tail>>` beside
/// `node: &'a T`, or `T: 'a` declared): each round asks it of a longer projection, `T::Tail: 'a`, `T::Tail::Tail: 'a`
/// .. ("overflow computing implied lifetime bounds for `List`", implied-bounds/overflow.rs). `\u{3}line\u{3}msg`
fn implied_overflow(item: &Item, sn: &str, g: &Generics, tys: &[&PTy]) -> Option<String> {
    use crate::parse::GArg;
    // (most types have no lifetime and type parameters both: nothing allocated for them)
    if !g.params.iter().any(|p| matches!(p, GParam::Lifetime(_))) || !g.params.iter().any(|p| matches!(p, GParam::Ty(..))) {
        return None;
    }
    let lts: Vec<&String> = g.params.iter().filter_map(|p| if let GParam::Lifetime(l) = p { Some(l) } else { None }).collect();
    let tps: Vec<&String> = g.params.iter().filter_map(|p| if let GParam::Ty(n, ..) = p { Some(n) } else { None }).collect();
    // (the uses of the type itself in the fields, with all their arguments: `List<'a, T::Tail>`)
    fn uses<'t>(t: &'t PTy, sn: &str, out: &mut Vec<&'t [GArg]>, depth: u32) {
        if depth > 16 {
            return;
        }
        match t {
            PTy::Path(q, p) => {
                if let Some(q) = q {
                    uses(q, sn, out, depth + 1);
                }
                if q.is_none() && !p.global && p.segs.len() == 1 && p.segs[0].name == sn {
                    out.push(&p.segs[0].args);
                }
                uses_path(p, sn, out, depth);
            }
            PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => uses(i, sn, out, depth + 1),
            PTy::Tuple(ts) => ts.iter().for_each(|t| uses(t, sn, out, depth + 1)),
            PTy::Fn(ps, r, _) => ps.iter().chain(std::iter::once(&**r)).for_each(|t| uses(t, sn, out, depth + 1)),
            PTy::Dyn(bs) => bs.iter().for_each(|b| if let Bound::Trait(_, p) = b { uses_path(p, sn, out, depth) }),
            _ => {}
        }
    }
    fn uses_path<'t>(p: &'t Path, sn: &str, out: &mut Vec<&'t [GArg]>, depth: u32) {
        for s in &p.segs {
            for a in &s.args {
                if let GArg::Ty(t) | GArg::Bind(_, t) = a {
                    uses(t, sn, out, depth + 1);
                }
            }
            for t in s.fn_args.iter().flat_map(|(ps, r)| ps.iter().chain(r.as_deref())) {
                uses(t, sn, out, depth + 1);
            }
        }
    }
    let mut us = vec![];
    for t in tys {
        uses(t, sn, &mut us, 0);
    }
    if us.is_empty() {
        return None;
    }
    // (the parameters a lifetime parameter bounds: declared, or as the fields' references (`&'a T`, `&'a [T]`)
    // imply. Of T's parts: T itself, or an argument of one of std's plain types (`Option<T>`; not an alias's, which
    // may drop it))
    fn std_plain(p: &Path) -> bool {
        p.segs.last().is_some_and(|s| crate::wf::PLAIN_ADTS.contains(&s.name.as_str())) && p.segs[..p.segs.len() - 1].iter().all(|s| s.args.is_empty())
    }
    fn part(t: &PTy, n: &str, tps: &[&String], depth: u32) -> bool {
        depth < 16
            && match t {
                PTy::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty() => p.segs[0].name == n,
                PTy::Path(None, p) => std_plain(p) && p.segs.iter().any(|s| s.args.iter().any(|a| matches!(a, GArg::Ty(t) if part(t, n, tps, depth + 1)))),
                PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => part(i, n, tps, depth + 1),
                PTy::Tuple(ts) => ts.iter().any(|t| part(t, n, tps, depth + 1)),
                _ => false,
            }
    }
    fn refs<'t>(t: &'t PTy, out: &mut Vec<(&'t String, &'t PTy)>, depth: u32) {
        if depth > 16 {
            return;
        }
        match t {
            PTy::Ref(l, _, i) => {
                if let Some(l) = l {
                    out.push((l, &**i));
                }
                refs(i, out, depth + 1);
            }
            PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => refs(i, out, depth + 1),
            PTy::Tuple(ts) => ts.iter().for_each(|t| refs(t, out, depth + 1)),
            PTy::Fn(ps, r, _) => ps.iter().chain(std::iter::once(&**r)).for_each(|t| refs(t, out, depth + 1)),
            PTy::Path(_, p) => refs_path(p, out, depth),
            PTy::Dyn(bs) => bs.iter().for_each(|b| if let Bound::Trait(_, p) = b { refs_path(p, out, depth) }),
            _ => {}
        }
    }
    fn refs_path<'t>(p: &'t Path, out: &mut Vec<(&'t String, &'t PTy)>, depth: u32) {
        for s in &p.segs {
            for a in &s.args {
                if let GArg::Ty(t) = a {
                    refs(t, out, depth + 1);
                }
            }
            for t in s.fn_args.iter().flat_map(|(ps, r)| ps.iter().chain(r.as_deref())) {
                refs(t, out, depth + 1);
            }
        }
    }
    let mut rs = vec![];
    for t in tys {
        refs(t, &mut rs, 0);
    }
    let mut bounded: Vec<(usize, usize)> = vec![];
    for (i, n) in tps.iter().enumerate() {
        for (j, l) in lts.iter().enumerate() {
            let declared = g.params.iter().any(|p| matches!(p, GParam::Ty(x, bs, _) if x == *n && bs.iter().any(|b| matches!(b, Bound::Lifetime(y) if y == *l))))
                || g.preds.iter().any(|(t, bs)| matches!(t, PTy::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == **n && p.segs[0].args.is_empty()) && bs.iter().any(|b| matches!(b, Bound::Lifetime(y) if y == *l)));
            if declared || rs.iter().any(|&(r, t)| r == *l && part(t, n.as_str(), &tps, 0)) {
                bounded.push((i, j));
            }
        }
    }
    // (a projection of the parameter itself, `T::Tail`, `<T as Tr>::Tail`, or in a path's arguments: `Vec<T::Tail>`)
    fn proj_of(t: &PTy, n: &str, tps: &[&String], depth: u32) -> bool {
        depth < 16
            && match t {
                PTy::Path(Some(q), _) => part(q, n, tps, 0) || proj_of(q, n, tps, depth + 1),
                PTy::Path(None, p) if p.segs.len() >= 2 && p.segs[0].name == n && p.segs[0].args.is_empty() => true,
                PTy::Path(None, p) => std_plain(p) && p.segs.iter().any(|s| s.args.iter().any(|a| matches!(a, GArg::Ty(t) if proj_of(t, n, tps, depth + 1)))),
                PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => proj_of(i, n, tps, depth + 1),
                PTy::Tuple(ts) => ts.iter().any(|t| proj_of(t, n, tps, depth + 1)),
                _ => false,
            }
    }
    for args in us {
        let al: Vec<&String> = args.iter().filter_map(|a| if let GArg::Lifetime(l) = a { Some(l) } else { None }).collect();
        let at: Vec<&PTy> = args.iter().filter_map(|a| if let GArg::Ty(t) = a { Some(t) } else { None }).collect();
        if al.len() != lts.len() || at.len() != tps.len() || args.iter().any(|a| matches!(a, GArg::Bind(..))) {
            continue;
        }
        // (the bounding lifetime given another of the type's own, not 'static (which is not inferred))
        if bounded.iter().any(|&(i, j)| lts.contains(&al[j]) && proj_of(at[i], tps[i].as_str(), &tps, 0)) {
            return Some(format!("\u{3}{}\u{3}overflow computing implied lifetime bounds for `{sn}`", item.line.max(1)));
        }
    }
    None
}

/// A field `&'static T` needs `T: 'static` declared (it is not inferred, E0310): `\u{3}line\u{3}msg`
fn static_fields(g: &Generics, tys: &[&PTy]) -> Option<String> {
    if g.params.is_empty() {
        return None;
    }
    let mut k = None;
    for t in tys.iter().filter(|t| crate::regions::mentions_static(t)) {
        let k = k.get_or_insert_with(|| {
            let mut k = crate::wf::Known::default();
            k.add_generics(g);
            k
        });
        // (a field's type has no position: the line of the first `'static`, which the driver finds)
        if let Some((p, m)) = k.check(t, true, 0) {
            return Some(match p {
                Some(p) => format!("\u{3}{}\u{3}{m}", p.line),
                None => format!("\u{1}'static\u{1}{m}"),
            });
        }
    }
    None
}

/// Locate a type parameter used in an array length, such as `size_of::<T>()` or `T::len()`.
fn type_param_in_array_len(t: &PTy, ps: &[&str]) -> Option<crate::parse::Pos> {
    fn names_param(t: &PTy, ps: &[&str]) -> Option<crate::parse::Pos> {
        match t {
            PTy::Path(None, p) if !p.global && p.segs.len() == 1 && ps.contains(&p.segs[0].name.as_str()) => Some(p.pos),
            _ => None,
        }
    }
    fn in_expr(e: &crate::parse::Expr, ps: &[&str]) -> Option<crate::parse::Pos> {
        use crate::parse::{Expr, GArg};
        match e {
            Expr::Path(None, p) if !p.global && p.segs.len() > 1 && ps.contains(&p.segs[0].name.as_str()) => Some(p.pos),
            Expr::Path(None, p) => p.segs.iter().flat_map(|s| &s.args).find_map(|a| match a {
                GArg::Ty(t) => names_param(t, ps),
                _ => None,
            }),
            Expr::Call(f, args) => in_expr(f, ps).or_else(|| args.iter().find_map(|a| in_expr(a, ps))),
            Expr::Binary(_, l, r, _) => in_expr(l, ps).or_else(|| in_expr(r, ps)),
            Expr::Unary(_, x, _) | Expr::Paren(x) | Expr::Cast(x, _) => in_expr(x, ps),
            _ => None,
        }
    }
    match t {
        PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) => type_param_in_array_len(i, ps),
        PTy::Array(i, n) => type_param_in_array_len(i, ps).or_else(|| in_expr(n, ps)),
        PTy::Tuple(ts) => ts.iter().find_map(|t| type_param_in_array_len(t, ps)),
        PTy::Path(q, p) => q.as_deref().and_then(|q| type_param_in_array_len(q, ps))
            .or_else(|| p.segs.iter().flat_map(|s| &s.args).find_map(|a| match a {
                crate::parse::GArg::Ty(t) | crate::parse::GArg::Bind(_, t) => type_param_in_array_len(t, ps),
                _ => None,
            })),
        _ => None,
    }
}

/// A const default or an array length has its own parameter environment.
/// A local annotation in its block cannot name an enclosing lifetime.
fn check_const_block(e: &Expr, g: &Generics) -> R<()> {
    let b = match e {
        Expr::Block(_, _, b) | Expr::Const(b) => b,
        Expr::Paren(e) => return check_const_block(e, g),
        _ => return Ok(()),
    };
    for (i, stmt) in b.stmts.iter().enumerate() {
        let Stmt::Let(pat, ty, init, _, at) = stmt else { continue };
        if let Some(ty) = ty {
            let mut used = vec![];
            named_lifetimes(ty, &mut used);
            if g.params.iter().any(|p| matches!(p, GParam::Lifetime(l) if used.iter().any(|n| *n == l.as_str()))) {
                return Err(format!("\u{3}{}\u{3}generic parameters may not be used in const operations", at.line));
            }
        }
        // A direct read in the following expression leaves no intervening assignment.
        if init.is_none() && let Pat::Ident(_, _, name, _) = pat
            && let Some(Stmt::Expr(x, _)) = b.stmts.get(i + 1)
        {
            let mut place = x;
            while let Expr::MethodCall(r, ..) | Expr::Field(r, ..) | Expr::Paren(r) = place {
                place = r;
            }
            if let Expr::Path(None, p) = place
                && matches!(p.segs.as_slice(), [s] if s.name == *name)
            {
                return Err(format!("\u{3}{}\u{3}used binding `{name}` isn't initialized (E0381)", p.pos.line));
            }
        }
    }
    Ok(())
}

fn adt_checks(attrs: &[String], g: &Generics, tys: &[&PTy], union: bool, nfields: usize) -> R<()> {
    for p in &g.params {
        if let GParam::Const(_, _, Some(e)) = p {
            check_const_block(e, g)?;
        }
    }
    // (a type parameter in an array length of a field or of a parameter's default: `struct Foo<T, U = [u8;
    //  size_of::<T>()]>` (tests/ui generics/param-in-ct-in-ty-param-default.rs))
    {
        let tps: Vec<&str> = g.params.iter().filter_map(|p| if let GParam::Ty(n, ..) = p { Some(n.as_str()) } else { None }).collect();
        let defaults = g.params.iter().filter_map(|p| if let GParam::Ty(_, _, Some(d)) = p { Some(d) } else { None });
        if !tps.is_empty() && let Some(at) = tys.iter().copied().chain(defaults).find_map(|t| type_param_in_array_len(t, &tps)) {
            return Err(format!("\u{3}{}\u{3}generic parameters may not be used in const operations", at.line));
        }
    }
    // (E0261: the fields name only the lifetimes the type declares)
    {
        let declared: Vec<&str> = g.params.iter().filter_map(|p| match p {
            GParam::Lifetime(l) => Some(l.as_str()),
            _ => None,
        }).collect();
        let mut used = vec![];
        for t in tys {
            named_lifetimes(t, &mut used);
        }
        // (and the parameters' own bounds: `struct S<'a: 'missing>`, `T: 'x`)
        bound_lifetimes(g, &mut used);
        if let Some(l) = undeclared_lifetime(&used, &declared) {
            return Err(format!("use of undeclared lifetime name `{l}` (E0261)"));
        }
        // (E0106: a field's reference names its lifetime, and so does its trait object: `Box<dyn Debug + '_>`)
        if tys.iter().any(|t| lifetime_positions(t).0 > 0 || anon_dyn(t)) {
            return Err("missing lifetime specifier (E0106)".to_string());
        }
    }
    // (E0277: a slice's or array's element must be Sized)
    if let Some(t) = tys.iter().find_map(|t| unsized_elem(t)) {
        return Err(format!("the size for values of type `{t}` cannot be known at compilation time (E0277)"));
    }
    let mut names = vec![];
    let mut lts = vec![];
    for t in tys {
        ty_names(t, &mut names);
        let (mut e, mut o) = (false, false);
        lifetimes(t, &mut lts, &mut e, &mut o);
    }
    // (a bound or a where clause is no use of a parameter (`struct Foo<T> where T: Copy;`, `T: 'a` of an `'a`, E0392),
    // but an associated type's value is, once the bound's subject and trait arguments are used: rustc's parameters
    // constrained by a projection, `struct P<A, F: Iterator<Item = A>>(F)`, `F: FnOnce() -> [A; 10]`)
    let mut projections: Vec<(Vec<String>, Vec<String>, Vec<&PTy>)> = vec![];
    let subjects = g.params.iter().filter_map(|p| if let GParam::Ty(n, bs, _) = p { Some((Some(n), None, bs)) } else { None })
        .chain(g.preds.iter().map(|(t, bs)| (None, Some(t), bs)));
    // (a field's `P::T` is `<P as IntoRef<'a>>::T` of the bound that declares T: that bound's trait arguments are used
    // (associated-types/issue-21726.rs's `struct B<'a, P: IntoRef<'a>>(P::T)`). Of each bound of P, as which one
    // declares T is not known here)
    // (the fields' text, read only for a parameter with a bound that has arguments)
    let texts: std::cell::OnceCell<Vec<String>> = std::cell::OnceCell::new();
    let projected = |n: &str| texts.get_or_init(|| tys.iter().map(|t| crate::parse::ty_text(t)).collect()).iter().any(|s| s.match_indices(n).any(|(k, _)| {
        s[k + n.len()..].starts_with("::") && s[..k].chars().next_back().is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == ':'))
    }));
    let with_args = |bs: &[Bound]| bs.iter().any(|b| matches!(b, Bound::Trait(_, bp) if bp.segs.iter().any(|s| s.args.iter().any(|a| matches!(a, crate::parse::GArg::Ty(_) | crate::parse::GArg::Lifetime(_))))));
    for (param, subject, bs) in subjects.clone() {
        if !with_args(bs) {
            continue;
        }
        let own = param.map(String::as_str).or(match subject {
            Some(PTy::Path(None, p)) if !p.global && p.segs.len() == 1 && p.segs[0].args.is_empty() => Some(p.segs[0].name.as_str()),
            _ => None,
        });
        if !own.is_some_and(|n| projected(n)) {
            continue;
        }
        for b in bs {
            let Bound::Trait(_, bp) = b else { continue };
            for a in bp.segs.iter().flat_map(|s| &s.args) {
                match a {
                    crate::parse::GArg::Ty(t) => {
                        ty_names(t, &mut names);
                        let (mut e, mut o) = (false, false);
                        lifetimes(t, &mut lts, &mut e, &mut o);
                    }
                    crate::parse::GArg::Lifetime(l) => lts.push(l.clone()),
                    _ => {}
                }
            }
        }
    }
    for (param, subject, bs) in subjects {
        for b in bs {
            let Bound::Trait(_, bp) = b else { continue };
            // (a bound with no associated type's value constrains nothing)
            if !bp.segs.iter().any(|s| s.args.iter().any(|a| matches!(a, crate::parse::GArg::Bind(..))) || s.fn_args.as_ref().is_some_and(|(_, o)| o.is_some())) {
                continue;
            }
            let (mut inputs, mut outputs): (Vec<&PTy>, Vec<&PTy>) = (subject.into_iter().collect(), vec![]);
            let mut input_lts = vec![];
            for seg in &bp.segs {
                for a in &seg.args {
                    match a {
                        crate::parse::GArg::Bind(_, t) => outputs.push(t),
                        crate::parse::GArg::Ty(t) => inputs.push(t),
                        crate::parse::GArg::Lifetime(l) => input_lts.push(l.clone()),
                        crate::parse::GArg::Const(_) => {}
                    }
                }
                if let Some((ins, out)) = &seg.fn_args {
                    inputs.extend(ins);
                    outputs.extend(out.as_deref());
                }
            }
            if outputs.is_empty() {
                continue;
            }
            let mut input_names: Vec<String> = param.into_iter().cloned().collect();
            // (the parameters an input names, not a member's name: `Item` of `P::Item` is no parameter `Item`)
            for t in inputs {
                ty_path_names(t, &mut input_names, false);
                let (mut e, mut o) = (false, false);
                lifetimes(t, &mut input_lts, &mut e, &mut o);
            }
            projections.push((input_names, input_lts, outputs));
        }
    }
    let param_named = |n: &str| g.params.iter().any(|p| matches!(p, GParam::Ty(x, ..) | GParam::Lifetime(x) if x == n));
    while !projections.is_empty() {
        let before = projections.len();
        projections.retain(|(input_names, input_lts, outputs)| {
            let used = input_names.iter().all(|n| !param_named(n) || names.contains(n)) && input_lts.iter().all(|l| !param_named(l) || lts.contains(l));
            if used {
                for t in outputs {
                    ty_path_names(t, &mut names, false);
                    let (mut e, mut o) = (false, false);
                    lifetimes(t, &mut lts, &mut e, &mut o);
                }
            }
            !used
        });
        if projections.len() == before {
            break;
        }
    }
    // (`Self` in an invariant place, `PhantomData<*mut Self>`, makes each parameter invariant: rustc's variance of the
    // type names them all there. Behind a covariant or contravariant wrapper (`Box<Self>`, `fn(Self)`), it does not)
    if tys.iter().any(|t| self_invariantly(t, false)) {
        for p in &g.params {
            match p {
                GParam::Lifetime(l) => lts.push(l.clone()),
                GParam::Ty(n, ..) => names.push(n.clone()),
                _ => {}
            }
        }
    }
    for p in &g.params {
        match p {
            GParam::Lifetime(l) if !lts.contains(l) => return Err(format!("parameter `{l}` is never used")),
            GParam::Ty(n, _, d) => {
                if !names.iter().any(|x| x == n) {
                    return Err(format!("parameter `{n}` is never used"));
                }
                if let Some(d) = d {
                    let mut dn = vec![];
                    ty_names(d, &mut dn);
                    if dn.iter().any(|x| x == "Self") {
                        return err("generic parameters cannot use `Self` in their defaults");
                    }
                }
            }
            _ => {}
        }
    }
    let derives = derive_names(attrs);
    for d in &derives {
        if !matches!(d.as_str(), "Clone" | "Copy" | "Debug" | "PartialEq" | "Eq" | "PartialOrd" | "Ord" | "Hash" | "Default") {
            // (`\u{5}word\u{5}msg`: at the word in the item's text, the derive's name)
            // (`#[derive(core::RustcDecodable)]`: a name std's root does not have)
            if let Some(k) = derive_root_of(attrs, d) {
                return Err(format!("\u{5}{d}\u{5}cannot find `{d}` in `{k}`"));
            }
            return Err(format!("\u{5}{d}\u{5}cannot find derive macro `{d}` in this scope"));
        }
    }
    if union {
        if nfields == 0 {
            return err("unions cannot have zero fields");
        }
        if let Some(d) = derives.iter().find(|d| !matches!(d.as_str(), "Clone" | "Copy" | "Eq")) {
            return Err(format!("\u{5}{d}\u{5}this trait cannot be derived for unions: `{d}`"));
        }
        if derives.iter().any(|d| d == "Clone") && !derives.iter().any(|d| d == "Copy") {
            return err("the trait bound `Copy` is not satisfied: a union can derive `Clone` only with `Copy`");
        }
        // (E0740: fields that would need dropping)
        for t in tys {
            let owning = match t {
                PTy::Dyn(_) | PTy::Slice(_) => true,
                PTy::Path(None, p) => p.segs.last().is_some_and(|s| matches!(s.name.as_str(), "String" | "Vec" | "Box" | "Rc" | "Arc" | "HashMap" | "str")),
                _ => false,
            };
            if owning {
                // (at the field's type, as rustc)
                let m = "field must implement `Copy` or be wrapped in `ManuallyDrop<...>` to be used in a union";
                return Err(match crate::wf::pos_of(t) {
                    Some(p) => format!("\u{3}{}\u{3}{m}", p.line),
                    None => m.to_string(),
                });
            }
        }
    }
    Ok(())
}

/// Whether the lifetime elision gives a result is an anonymous one: the receiver's when it is a reference that names
/// none (`&self`), else the arguments' only lifetime when it is elided
fn elided_target_anonymous(sig: &PSig) -> bool {
    if let Some(PTy::Ref(l, ..)) = sig.recv_ty.as_ref() {
        return l.as_deref().is_none_or(|l| l == "'_");
    }
    let (mut named, mut elided) = (vec![], false);
    let mut count = 0;
    for p in &sig.params {
        let (mut v, mut e, mut o) = (vec![], false, false);
        lifetimes(&p.1, &mut v, &mut e, &mut o);
        count += v.len() + usize::from(e);
        elided |= e;
        named.extend(v);
    }
    elided && count == 1
}

/// Whether a type holds an `impl Trait` (an argument's: a type parameter of its own)
pub fn has_impl(t: &PTy, depth: u32) -> bool {
    any_impl_bounds(t, depth, &mut |bs| bs.is_some())
}

/// Test the bounds of each opaque type in a signature. At the traversal
/// limit the caller decides how to handle unknown bounds.
fn any_impl_bounds(t: &PTy, depth: u32, test: &mut impl FnMut(Option<&[Bound]>) -> bool) -> bool {
    use crate::parse::GArg;
    if depth > 16 {
        return test(None);
    }
    match t {
        PTy::Impl(bs) => test(Some(bs)),
        PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => any_impl_bounds(i, depth + 1, test),
        PTy::Tuple(ts) => ts.iter().any(|t| any_impl_bounds(t, depth + 1, test)),
        PTy::Path(q, p) => {
            q.as_deref().is_some_and(|q| any_impl_bounds(q, depth + 1, test))
                || p.segs.iter().any(|s| {
                    s.args.iter().any(|a| matches!(a, GArg::Ty(t) | GArg::Bind(_, t) if any_impl_bounds(t, depth + 1, test)))
                        || s.fn_args.as_ref().is_some_and(|(ins, o)| ins.iter().chain(o.as_deref()).any(|t| any_impl_bounds(t, depth + 1, test)))
                })
        }
        PTy::Dyn(bs) => bs.iter().any(|b| matches!(b, Bound::Trait(_, p) if any_impl_bounds(&PTy::Path(None, p.clone()), depth + 1, test))),
        _ => false,
    }
}

/// The method resolver caches one opaque placeholder per function.
/// If the signature has several possible hidden types, keep the
/// candidate instead of assigning one set of bounds to all of them.
pub fn nested_opaque_dispatch_bounds(t: &PTy) -> Option<Vec<String>> {
    if matches!(t, PTy::Impl(_)) { return None; }
    let mut result = None;
    let ambiguous = any_impl_bounds(t, 0, &mut |bs| {
        if result.is_some() { return true; }
        result = bs.and_then(opaque_dispatch_bounds);
        result.is_none()
    });
    if ambiguous { None } else { result }
}

/// Bounds usable to exclude method candidates. Auto traits can be
/// exposed by the hidden type even when the signature omits them.
pub fn opaque_dispatch_bounds(bs: &[Bound]) -> Option<Vec<String>> {
    let mut bounds = bound_names(bs).ok()?;
    bounds.extend(["Sized", "Send", "Sync", "Unpin", "UnwindSafe", "RefUnwindSafe"].map(String::from));
    Some(bounds)
}

/// Whether a type names `Self` (`<Self as Tr>::Assoc`, `Vec<Self>`)
fn names_self(t: &PTy, depth: u32) -> bool {
    if depth > 16 {
        return false;
    }
    let in_path = |p: &crate::parse::Path| {
        p.segs.first().is_some_and(|s| s.name == "Self")
            || p.segs.iter().any(|s| {
                s.args.iter().any(|a| matches!(a, crate::parse::GArg::Ty(t) | crate::parse::GArg::Bind(_, t) if names_self(t, depth + 1)))
                    || s.fn_args.as_ref().is_some_and(|(ps, r)| ps.iter().chain(r.as_deref()).any(|t| names_self(t, depth + 1)))
            })
    };
    match t {
        PTy::Path(q, p) => q.as_deref().is_some_and(|q| names_self(q, depth + 1)) || in_path(p),
        PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => names_self(i, depth + 1),
        PTy::Tuple(ts) => ts.iter().any(|t| names_self(t, depth + 1)),
        PTy::Fn(ps, r, _) => ps.iter().chain(std::iter::once(&**r)).any(|t| names_self(t, depth + 1)),
        PTy::Impl(bs) | PTy::Dyn(bs) => bs.iter().any(|b| matches!(b, Bound::Trait(_, p) if in_path(p))),
        PTy::Macro(_) | PTy::Infer | PTy::Never => false,
    }
}

/// Whether a type has `Self` itself in it (`Self`, `Option<Self>`, `(Self, u8)`; not `Self::Item`)
fn holds_self(t: &PTy) -> bool {
    match t {
        PTy::Path(None, p) => matches!(p.segs.as_slice(), [s] if s.name == "Self")
            || p.segs.iter().any(|s| s.args.iter().any(|a| matches!(a, crate::parse::GArg::Ty(t) | crate::parse::GArg::Bind(_, t) if holds_self(t)))),
        PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => holds_self(i),
        PTy::Tuple(ts) => ts.iter().any(holds_self),
        _ => false,
    }
}

/// Whether a type has an `impl Trait`, a macro or `_` in it, whose lifetimes the written type does not show (`dyn
/// Trait` shows its own)
fn hides_type(t: &PTy) -> bool {
    match t {
        PTy::Impl(_) | PTy::Macro(_) | PTy::Infer => true,
        PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => hides_type(i),
        PTy::Tuple(ts) => ts.iter().any(hides_type),
        PTy::Fn(ps, r, _) => ps.iter().any(hides_type) || hides_type(r),
        PTy::Path(q, p) => q.as_deref().is_some_and(hides_type) || p.segs.iter().any(|s| {
            s.args.iter().any(|a| matches!(a, crate::parse::GArg::Ty(t) | crate::parse::GArg::Bind(_, t) if hides_type(t)))
                || s.fn_args.as_ref().is_some_and(|(ps, r)| ps.iter().chain(r.as_deref()).any(hides_type))
        }),
        PTy::Dyn(bs) => bs.iter().any(|b| matches!(b, Bound::Trait(_, p) if hides_type(&PTy::Path(None, p.clone())))),
        PTy::Never => false,
    }
}

/// Lifetimes in a type (`'_` and elided `&` count as "elided")
fn lifetimes(t: &PTy, out: &mut Vec<String>, elided: &mut bool, opaque: &mut bool) {
    match t {
        PTy::Ref(l, _, i) => {
            match l {
                None => *elided = true,
                Some(l) if l == "'_" => *elided = true,
                Some(l) => out.push(l.clone()),
            }
            lifetimes(i, out, elided, opaque);
        }
        PTy::Path(q, p) => {
            if let Some(q) = q {
                lifetimes(q, out, elided, opaque);
            }
            for s in &p.segs {
                for a in &s.args {
                    match a {
                        crate::parse::GArg::Lifetime(l) if l == "'_" => *elided = true,
                        crate::parse::GArg::Lifetime(l) => out.push(l.clone()),
                        crate::parse::GArg::Ty(t) | crate::parse::GArg::Bind(_, t) => lifetimes(t, out, elided, opaque),
                        _ => {}
                    }
                }
                // (`Fn(&'a u8) -> &'a u8`: as a fn pointer type, its own elided ones aside)
                if let Some((ps, r)) = &s.fn_args {
                    let (mut e, mut o) = (false, false);
                    for t in ps.iter().chain(r.as_deref()) {
                        lifetimes(t, out, &mut e, &mut o);
                    }
                }
            }
        }
        PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => lifetimes(i, out, elided, opaque),
        PTy::Tuple(ts) => {
            for t in ts {
                lifetimes(t, out, elided, opaque);
            }
        }
        PTy::Impl(bs) => {
            *opaque = true;
            for b in bs {
                match b {
                    Bound::Lifetime(l) => out.push(l.clone()),
                    Bound::Trait(_, p) => lifetimes(&PTy::Path(None, p.clone()), out, elided, opaque),
                }
            }
        }
        // (a trait object's lifetime is the bound written, else the default of where it is: `'static` in a `Box`, the
        // reference's in `&dyn Tr`, which the reference gives. `Box<dyn Fn(&Info)>` names none: a result of that type
        // borrows no argument (png's `create_transform_fn(self.info(), ..)` stored in a field of self))
        PTy::Dyn(bs) => {
            for b in bs {
                match b {
                    Bound::Lifetime(l) if l == "'_" => *elided = true,
                    Bound::Lifetime(l) => out.push(l.clone()),
                    Bound::Trait(_, p) => lifetimes(&PTy::Path(None, p.clone()), out, elided, opaque),
                }
            }
        }
        PTy::Macro(_) | PTy::Infer => *opaque = true,
        PTy::Fn(ps, r, _) => {
            // (the lifetimes of a fn pointer type are its own: only named ones count as uses)
            let (mut e, mut o) = (false, false);
            for t in ps {
                lifetimes(t, out, &mut e, &mut o);
            }
            lifetimes(r, out, &mut e, &mut o);
        }
        PTy::Never => {}
    }
}

/// Add to ls the lifetimes the signature declares (or a parameter's projection implies) to outlive one of them
#[cold]
fn outlived_by(sig: &PSig, ls: &mut Vec<String>) {
    let mut longer: Vec<(String, String)> = vec![];
    for (t, bs) in &sig.generics.preds {
        if let PTy::Path(None, p) = t {
            if let [s] = p.segs.as_slice() {
                if s.name.starts_with('\'') {
                    for b in bs {
                        if let Bound::Lifetime(l) = b {
                            longer.push((s.name.clone(), l.clone()));
                        }
                    }
                }
            }
        }
    }
    for (_, t) in &sig.params {
        crate::regions::qself_outlives(t, &mut longer, 0);
    }
    while let Some((a, _)) = longer.iter().find(|(a, b)| ls.contains(b) && !ls.contains(a)) {
        ls.push(a.clone());
    }
}

/// SigSyn::ret_from: the elision rules (`&self` methods return borrows of self, else the only argument with
/// lifetimes) and named lifetimes (`fn f<'a>(x: &'a T, y: &U) -> &'a T` borrows from x only)
/// (self_lts: the lifetimes an impl's self type names, `'a` of `impl<'a, T> IntoIterator for &'a Stack<T>`; of_self: those
/// of any impl's, which a result written `Self` names, `fn new(s: &'a str) -> Self` of `impl<'a> P<'a>`)
fn ret_from(sig: &PSig, self_ty: Option<&TySyn>, self_lts: &[String], of_self: &dyn Fn() -> Vec<String>) -> u64 {
    const KNOWN: u64 = 1 << 63;
    // (an `async fn`'s future holds its parameters, so it borrows what each of them borrows: `show(&s)` keeps `s`
    // borrowed while the future lives, as rustc's opaque future that captures every lifetime)
    if sig.quals.iter().any(|q| q == "async") {
        let mut inputs: Vec<&PTy> = vec![];
        if let Some(r) = &sig.recv_ty {
            inputs.push(r);
        }
        inputs.extend(sig.params.iter().map(|p| &p.1));
        if inputs.len() > 62 {
            return 0;
        }
        let mut mask = KNOWN;
        for (i, t) in inputs.iter().enumerate() {
            let (mut l, mut e, mut o) = (vec![], false, false);
            lifetimes(t, &mut l, &mut e, &mut o);
            l.retain(|x| x != "'static");
            // (a trait object argument too, as one that may hold what it was made of)
            if e || o || !l.is_empty() || has_dyn_syn(t) {
                mask |= 1 << i;
            }
        }
        return mask;
    }
    let Some(ret) = &sig.ret else { return KNOWN };
    let (mut rl, mut relided, mut opaque) = (vec![], false, false);
    lifetimes(ret, &mut rl, &mut relided, &mut opaque);
    // (a result `dyn Trait` is no hidden type: `-> Box<dyn Fn() -> usize + 'a>` borrows what 'a is, `+ '_` is elided,
    // and `Box<dyn Error>`, whose object lifetime is 'static, borrows nothing. Not known before, so that `let g =
    // mk(&String::from(..))` was not E0716 and `drop(s)` while `g = mk(&s)` lives not E0505)
    if opaque && !hides_type(ret) {
        opaque = false;
        if rl.iter().any(|l| l == "'_") {
            rl.retain(|l| l != "'_");
            relided = true;
        }
    }
    if opaque {
        return opaque_from(sig);
    }
    if holds_self(ret) {
        rl.extend(of_self().into_iter().filter(|l| l != "'_"));
    }
    // (a lifetime declared to outlive one of the result's may be the result's too: `fn f<'a, 'b: 'a>(x: &'b T) -> &'a T`)
    // (and so may one a parameter's projection implies to: `<&'a &'b () as Tr>::Type`)
    if !rl.is_empty() {
        outlived_by(sig, &mut rl);
    }
    let mut inputs: Vec<&PTy> = vec![];
    if let Some(r) = &sig.recv_ty {
        inputs.push(r);
    }
    inputs.extend(sig.params.iter().map(|p| &p.1));
    if inputs.len() > 62 {
        return 0;
    }
    // `self: Pin<&Self>` and `self: Pin<&mut Self>` use the reference inside the receiver.
    // The wrapper's path can use an import alias, so look for the reference to Self in its type argument.
    let receiver_ref = sig.recv_ty.as_ref().and_then(|receiver| match receiver {
        receiver @ PTy::Ref(..) => Some(receiver),
        PTy::Path(None, path) => {
            let self_ty = self_ty?;
            let [crate::parse::GArg::Ty(reference @ PTy::Ref(_, _, target))] = path.segs.last()?.args.as_slice() else { return None };
            (tysyn(target, Some(self_ty)).ok().as_ref() == Some(self_ty)).then_some(reference)
        }
        _ => None,
    });
    let mut mask = 0u64;
    for (i, t) in inputs.iter().enumerate() {
        let t = if i == 0 { receiver_ref.unwrap_or(t) } else { t };
        if let PTy::Ref(Some(l), _, _) = t {
            if rl.contains(l) && l != "'static" {
                mask |= 1 << i;
            }
        }
    }
    // (`self` by value of an impl for a reference, `impl<'a, T> IntoIterator for &'a Stack<T>`'s `fn into_iter(self)
    // -> Iter<'a, T>`: the result holds what self holds, as `(&s).into_iter()` and `for x in &s` borrow s while their
    // items live. `-> Self::IntoIter` does as the impl's `type IntoIter` says (SELF_PROJ_FROM): not
    // `vec::IntoIter<i32>` or `Box<dyn Iterator<Item = i32>>`, which hold nothing of self)
    if !self_lts.is_empty()
        && let Some(PTy::Path(None, p)) = &sig.recv_ty
        && let [seg] = p.segs.as_slice()
        && seg.name == "Self"
    {
        if self_lts.iter().any(|l| l != "'static" && rl.contains(l)) {
            mask |= 1;
        } else if matches!(ret, PTy::Path(None, rp) if rp.segs.len() == 2 && rp.segs[0].name == "Self" && rp.segs[0].args.is_empty() && rp.segs[1].args.is_empty()) {
            mask |= crate::types::SELF_PROJ_FROM;
        }
    }
    if relided {
        if receiver_ref.is_some() {
            mask |= 1;
        } else {
            let with: Vec<usize> = (0..inputs.len())
                .filter(|&i| {
                    let (mut l, mut e, mut o) = (vec![], false, false);
                    lifetimes(inputs[i], &mut l, &mut e, &mut o);
                    e || !l.is_empty()
                })
                .collect();
            match with.as_slice() {
                [i] if matches!(inputs[*i], PTy::Ref(..)) => mask |= 1 << i,
                [_] => {}
                _ => return 0,
            }
        }
    }
    KNOWN | mask
}

/// SigSyn::ret_from of a result `impl Trait` (OPAQUE_FROM): the arguments it may borrow from. Edition 2024 captures
/// every lifetime in scope (the arguments' elided ones too) unless `use<..>` lists them; 2021 only those its bounds
/// name (`impl Display + 'a`). 0 (not known) for another opaque result, or more than 31 arguments
fn opaque_from(sig: &PSig) -> u64 {
    use crate::parse::GArg;
    let Some(PTy::Impl(bs)) = &sig.ret else { return 0 };
    let mut inputs: Vec<&PTy> = vec![];
    if let Some(r) = &sig.recv_ty {
        inputs.push(r);
    }
    inputs.extend(sig.params.iter().map(|p| &p.1));
    if inputs.len() > 31 {
        return 0;
    }
    // (`use<'a, T>`: parsed as a bound named `use`)
    let used = bs.iter().find_map(|b| match b {
        Bound::Trait(_, p) if p.segs.len() == 1 && p.segs[0].name == "use" => Some(p.segs[0].args.as_slice()),
        _ => None,
    });
    let callable = |bounds: &[Bound]| bounds.iter().any(|b| {
        matches!(b, Bound::Trait(false, p) if p.segs.last().is_some_and(|s| s.fn_args.is_some()
            && matches!(s.name.as_str(), "FnOnce" | "FnMut" | "Fn")))
    });
    fn type_name(t: &PTy) -> Option<&str> {
        let PTy::Path(None, p) = t else { return None };
        let [seg] = p.segs.as_slice() else { return None };
        (!p.global && seg.args.is_empty() && seg.fn_args.is_none()).then_some(seg.name.as_str())
    }
    // A captured type parameter passed by value can itself contain references
    // even if the function's signature names no lifetime.
    let no_outlives = !bs.iter().any(|b| matches!(b, Bound::Lifetime(_)));
    let captured_value = |t: &PTy| {
        if let PTy::Impl(bounds) = t {
            return used.is_none() && callable(bounds);
        }
        let Some(name) = type_name(t) else { return false };
        if used.is_some_and(|args| !args.iter().any(|a| matches!(a, GArg::Ty(t) if type_name(t) == Some(name)))) {
            return false;
        }
        let declared = sig.generics.params.iter().find_map(|param| match param {
            GParam::Ty(n, bounds, _) if n == name => Some(bounds),
            _ => None,
        });
        declared.is_some_and(|bounds| {
            no_outlives || callable(bounds)
                || sig.generics.preds.iter().any(|(t, bounds)| type_name(t) == Some(name) && callable(bounds))
        })
    };
    let captured_mask = inputs.iter().enumerate().filter(|(_, t)| captured_value(t)).fold(0, |mask, (i, _)| mask | 1 << i);
    // (the lifetimes the trait bounds name, and whether they elide one; the outlives bounds)
    let (mut in_args, mut args_elided) = (vec![], false);
    let mut outlives: Vec<&str> = vec![];
    for b in bs {
        match b {
            Bound::Lifetime(l) => outlives.push(l),
            Bound::Trait(_, p) if !(p.segs.len() == 1 && p.segs[0].name == "use") => {
                let mut o = false;
                lifetimes(&PTy::Path(None, p.clone()), &mut in_args, &mut args_elided, &mut o);
            }
            _ => {}
        }
    }
    // (`'_` / an elided `&` in the bounds: the lifetime elision gives the result, captured before edition 2024 too:
    // the receiver's reference's, else the arguments' only one, elided or not)
    let elided = args_elided || outlives.contains(&"'_");
    let recv_elided = matches!(&sig.recv_ty, Some(PTy::Ref(l, ..)) if l.as_deref().is_none_or(|l| l == "'_"));
    let target = |named: &mut Vec<String>| match &sig.recv_ty {
        Some(PTy::Ref(Some(l), ..)) if l != "'_" => named.push(l.clone()),
        Some(PTy::Ref(..)) => {}
        _ => {
            for t in &inputs {
                let (mut e, mut o) = (false, false);
                lifetimes(t, named, &mut e, &mut o);
            }
        }
    };
    let mut named: Vec<String> = in_args.clone();
    named.extend(outlives.iter().filter(|l| **l != "'_").map(|l| l.to_string()));
    if elided {
        target(&mut named);
    }
    let mask = |pick: &dyn Fn(&[String], bool) -> bool| {
        let mut m = 0u64;
        for (i, t) in inputs.iter().enumerate() {
            let (mut l, mut e, mut o) = (vec![], false, false);
            lifetimes(t, &mut l, &mut e, &mut o);
            l.retain(|x| x != "'static");
            if pick(&l, e) {
                m |= 1 << i;
            }
        }
        m
    };
    // (the arguments whose lifetimes are among `lts`, or that elision gives where `elided`)
    let pick = |lts: &[String], elided: bool| {
        let recv = elided && recv_elided;
        mask(&|l: &[String], e: bool| (e && elided && !recv) || l.iter().any(|x| lts.contains(x))) | recv as u64
    };
    let (m24, m21) = match &used {
        Some(u) => {
            // (`use<'_>` lists the arguments' elided lifetimes: `fn f(x: &u8) -> impl Sized + use<'_>`)
            let elided = u.iter().any(|a| matches!(a, GArg::Lifetime(n) if n == "'_"));
            let m = mask(&|l: &[String], e: bool| e && elided || l.iter().any(|x| u.iter().any(|a| matches!(a, GArg::Lifetime(n) if n == x))));
            (m, m)
        }
        None => (mask(&|l: &[String], e: bool| e || !l.is_empty()), pick(&named, elided)),
    };
    // (an outlives bound of one region, the only lifetime the bounds name (`impl Iterator<Item = u8> + '_`): borrow
    // checking keeps only that region live, whatever else the result captures (rustc's FreeRegionsVisitor: an alias
    // whose outlives bounds are of one region visits it alone))
    let one = outlives.first().filter(|&&r| outlives.iter().all(|&o| o == r));
    let (m24, m21) = match one {
        Some(&r) if in_args.iter().all(|l| l == r) && (!args_elided || r == "'_") => {
            let mut lts = vec![];
            if r == "'_" {
                target(&mut lts);
            } else {
                lts.push(r.to_string());
            }
            let m = pick(&lts, r == "'_");
            (m, m)
        }
        _ => (m24, m21),
    };
    crate::types::OPAQUE_FROM | (m24 | captured_mask) | (m21 | captured_mask) << 31
}

/// A bound's reading, kept by its text for the thread: the readers below parse the bound as a file of its own each
/// time, and the same bounds are read again and again (each instance of a generic fn reads its parameters' bounds,
/// `F: Fn(u32) -> u32` once per call). Each reading is a function of the text alone
fn memo<T: Clone + 'static>(cache: &'static std::thread::LocalKey<std::cell::RefCell<crate::fxhash::FxMap<String, T>>>, s: &str, read: impl FnOnce(&str) -> T) -> T {
    if let Some(r) = cache.with(|c| c.borrow().get(s).cloned()) {
        return r;
    }
    let r = read(s);
    cache.with(|c| c.borrow_mut().insert(s.to_string(), r.clone()));
    r
}

thread_local! {
    static FN_BOUNDS: std::cell::RefCell<crate::fxhash::FxMap<String, Option<(String, Vec<TySyn>, TySyn)>>> = Default::default();
    static FN_ELIDED_INPUTS: std::cell::RefCell<crate::fxhash::FxMap<String, Option<Vec<(usize, Option<usize>)>>>> = Default::default();
    static BOUND_ARGS: std::cell::RefCell<crate::fxhash::FxMap<String, Option<(String, Vec<TySyn>)>>> = Default::default();
    static ASSOC_BINDINGS: std::cell::RefCell<crate::fxhash::FxMap<String, Vec<(String, TySyn)>>> = Default::default();
}

/// The declared signature of an opaque callable, used as a hint for its hidden type.
pub fn opaque_fn_type(ty: &PTy) -> Option<PTy> {
    let PTy::Impl(bounds) = ty else { return None };
    bounds.iter().find_map(|bound| {
        let Bound::Trait(false, path) = bound else { return None };
        let seg = path.segs.last()?;
        if !matches!(seg.name.as_str(), "Fn" | "FnMut" | "FnOnce") {
            return None;
        }
        let (params, ret) = seg.fn_args.as_ref()?;
        Some(PTy::Fn(params.clone(), ret.clone().unwrap_or_else(|| Box::new(PTy::Tuple(Vec::new()))), Default::default()))
    })
}

/// opaque_fn_type's hint, or for `impl AsyncFn(A) -> R` (`AsyncFnMut`, `AsyncFnOnce`) a fn type of its inputs whose
/// result is left to the body (`fn(A) -> _`): the async closure's future
pub fn opaque_callable_hint(ty: &PTy) -> Option<PTy> {
    opaque_fn_type(ty).or_else(|| {
        let PTy::Impl(bounds) = ty else { return None };
        bounds.iter().find_map(|bound| {
            let Bound::Trait(false, path) = bound else { return None };
            let seg = path.segs.last()?;
            if !matches!(seg.name.as_str(), "AsyncFn" | "AsyncFnMut" | "AsyncFnOnce") {
                return None;
            }
            let (params, _) = seg.fn_args.as_ref()?;
            Some(PTy::Fn(params.clone(), Box::new(PTy::Infer), Default::default()))
        })
    })
}

/// The parameter R returned by a call of F: FnMut(A) -> R. Its trait
/// bounds constrain method calls even in a closure capturing F.
pub fn callable_result_param(generics: &[(String, Vec<String>)], f: u8, arity: usize) -> Option<usize> {
    let mut outputs = generics.get(f as usize)?.1.iter().filter_map(|bound| {
        let (_, inputs, TySyn::Named(name)) = parse_fn_bound(bound)? else { return None };
        if inputs.len() != arity { return None; }
        generics.iter().position(|g| g.0 == name)
    });
    let index = outputs.next()?;
    outputs.all(|other| other == index).then_some(index)
}

/// (kind, arguments, return value) if it is a bound of the form `Fn(A, B) -> R`
pub fn parse_fn_bound(s: &str) -> Option<(String, Vec<TySyn>, TySyn)> {
    // (one that is no Fn bound is told by its first word, before the cache)
    if !["FnOnce", "FnMut", "Fn"].into_iter().any(|k| s.starts_with(k) && s[k.len()..].trim_start().starts_with('(')) {
        return None;
    }
    memo(&FN_BOUNDS, s, read_fn_bound)
}

/// `AsyncFn(A, B) -> R` (`AsyncFnMut`, `AsyncFnOnce`): the Fn bound of its call, R being the output of the future
/// the call gives (core's blanket impls: `impl<F: Fn(A) -> Fut, Fut: Future<Output = R>> AsyncFn(A) -> R for F`)
pub fn parse_async_fn_bound(s: &str) -> Option<(String, Vec<TySyn>, TySyn)> {
    parse_fn_bound(s.strip_prefix("Async")?)
}

fn read_fn_bound(s: &str) -> Option<(String, Vec<TySyn>, TySyn)> {
    let kind = ["FnOnce", "FnMut", "Fn"].into_iter().find(|k| s.starts_with(k) && s[k.len()..].trim_start().starts_with('('))?;
    let f = parse_file(&format!("type __B = dyn {s};")).ok()?;
    let ItemKind::Type(_, _, _, Some(PTy::Dyn(bs))) = &f.items.first()?.kind else { return None };
    let Some(Bound::Trait(_, p)) = bs.first() else { return None };
    let (ps, r) = p.segs.last()?.fn_args.clone()?;
    // (`Self` in it stays the name, which the impl's resolution gives its self type: hashbrown's `hasher: &dyn
    // Fn(&mut Self, usize) -> u64` parameter of a `RawTableInner` method)
    let me = TySyn::Named("Self".into());
    let mut args = Vec::new();
    for t in &ps {
        args.push(tysyn(t, Some(&me)).ok()?);
    }
    let ret = match r {
        None => TySyn::Prim(Ty::Unit),
        Some(t) => tysyn(&t, Some(&me)).ok()?,
    };
    Some((kind.to_string(), args, ret))
}

/// A bound `a::Tr<A, B>` (or `Tr<A, Item = X>`) as its trait's name and its type arguments, without its
/// associated-type bindings: None when a type argument cannot be read (a lifetime is left out)
pub fn bound_args(s: &str) -> Option<(String, Vec<TySyn>)> {
    let Some(lt) = s.find('<') else {
        let n = s.trim();
        return Some((n.rsplit("::").next().unwrap_or(n).to_string(), vec![]));
    };
    memo(&BOUND_ARGS, s, |s| read_bound_args(s, lt))
}

fn read_bound_args(s: &str, lt: usize) -> Option<(String, Vec<TySyn>)> {
    let f = parse_file(&format!("type __B = dyn {s};")).ok()?;
    let ItemKind::Type(_, _, _, Some(PTy::Dyn(bs))) = &f.items.first()?.kind else { return None };
    let Some(Bound::Trait(_, p)) = bs.first() else { return None };
    let last = p.segs.last()?;
    if last.fn_args.is_some() {
        return None;
    }
    let mut args = Vec::new();
    for a in &last.args {
        match a {
            crate::parse::GArg::Ty(t) => args.push(tysyn(t, Some(&TySyn::Named("Self".into()))).ok()?),
            // (a const argument as impl headers keep it (`Tr<2>`): not left out, or `Tr<1>`'s impl would answer)
            crate::parse::GArg::Const(e) => args.push(crate::ast_types::const_arg_syn(e).ok()?),
            _ => {}
        }
    }
    let n = s[..lt].trim();
    Some((n.rsplit("::").next().unwrap_or(n).to_string(), args))
}

/// A type written as text (`<T as Tr>::Assoc`, `W<u8>`, `()`), as a TySyn; self_ty: what `Self` is
pub fn ty_of_text(s: &str, self_ty: Option<&TySyn>) -> Option<TySyn> {
    let f = parse_file(&format!("type __W = {s};")).ok()?;
    let ItemKind::Type(_, _, _, Some(t)) = &f.items.first()?.kind else { return None };
    tysyn(t, self_ty).ok()
}

/// The arguments a call through a closure bound (`Fn(&T) -> &T`) returns a borrow of, by its lifetimes: those whose
/// types name a lifetime its result names (`for<'a> Fn(&'a T, &u8) -> &'a T`: the first), or the only one with a
/// reference when the result's is elided (`Fn(&T) -> &T`). Not a `'static` result's. Empty when it returns none
pub fn fn_bound_ret_from(s: &str) -> Vec<usize> {
    fn refs(t: &PTy, named: &mut Vec<String>, elided: &mut bool) {
        match t {
            PTy::Ref(l, _, i) => {
                match l.as_deref() {
                    Some("'_") | None => *elided = true,
                    Some(l) => named.push(l.to_string()),
                }
                refs(i, named, elided);
            }
            PTy::Path(None, p) => {
                for sg in &p.segs {
                    for a in &sg.args {
                        match a {
                            crate::parse::GArg::Lifetime(l) if l == "'_" => *elided = true,
                            crate::parse::GArg::Lifetime(l) => named.push(l.clone()),
                            crate::parse::GArg::Ty(t) => refs(t, named, elided),
                            _ => {}
                        }
                    }
                }
            }
            PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => refs(i, named, elided),
            PTy::Tuple(ts) => ts.iter().for_each(|t| refs(t, named, elided)),
            _ => {}
        }
    }
    let Some((ps, Some(r))) = callable_bound_parts(s) else { return vec![] };
    let (mut rn, mut re) = (vec![], false);
    refs(&r, &mut rn, &mut re);
    rn.retain(|l| l != "'static");
    let params: Vec<(Vec<String>, bool)> = ps
        .iter()
        .map(|t| {
            let (mut n, mut e) = (vec![], false);
            refs(t, &mut n, &mut e);
            (n, e)
        })
        .collect();
    let with_refs: Vec<usize> = (0..params.len()).filter(|&i| params[i].1 || !params[i].0.is_empty()).collect();
    (0..params.len())
        .filter(|&i| params[i].0.iter().any(|l| rn.contains(l)) || (re && with_refs == [i]))
        .collect()
}

fn callable_bound_parts(s: &str) -> Option<(Vec<PTy>, Option<Box<PTy>>)> {
    if !["FnOnce", "FnMut", "Fn"].into_iter().any(|k| s.starts_with(k) && s[k.len()..].trim_start().starts_with('(')) {
        return None;
    }
    let f = parse_file(&format!("type __B = dyn {s};")).ok()?;
    let ItemKind::Type(_, _, _, Some(PTy::Dyn(bs))) = &f.items.first()?.kind else { return None };
    let Bound::Trait(_, p) = bs.first()? else { return None };
    p.segs.last()?.fn_args.clone()
}

/// Callback input borrows with a fresh outer lifetime on each call. Also
/// report the number of anonymous lifetime arguments written on a pointee path
/// when those are its only arguments.
pub fn fn_bound_elided_inputs(s: &str) -> Option<Vec<(usize, Option<usize>)>> {
    memo(&FN_ELIDED_INPUTS, s, read_fn_bound_elided_inputs)
}

fn read_fn_bound_elided_inputs(s: &str) -> Option<Vec<(usize, Option<usize>)>> {
    use crate::parse::GArg;
    let (parameters, _) = callable_bound_parts(s)?;
    Some(parameters.iter().enumerate().filter_map(|(index, p)| {
        let PTy::Ref(region, _, pointee) = p else { return None };
        if !region.as_deref().is_none_or(|region| region == "'_") {
            return None;
        }
        let anonymous = if let PTy::Path(None, path) = &**pointee
            && let Some((last, prefix)) = path.segs.split_last()
            && prefix.iter().all(|seg| seg.args.is_empty())
            && last.args.iter().all(|arg| matches!(arg, GArg::Lifetime(name) if name == "'_"))
        {
            Some(last.args.len())
        } else {
            None
        };
        Some((index, anonymous))
    }).collect())
}

/// The associated type bindings (name, type) of a bound `Iterator<Item = T>`
pub fn assoc_bindings(s: &str) -> Vec<(String, TySyn)> {
    memo(&ASSOC_BINDINGS, s, read_assoc_bindings)
}

/// Read a future bound with an associated output constraint (`Future<Output: Bound>`).
pub fn future_output_requirements(source: &str) -> Option<Vec<String>> {
    let parsed = parse_file(&format!("type __B = impl {source};")).ok()?;
    let ItemKind::Type(_, _, _, Some(PTy::Impl(bounds))) = &parsed.items.first()?.kind else { return None };
    let [Bound::Trait(false, path)] = bounds.as_slice() else { return None };
    let segment = path.segs.last()?;
    let [crate::parse::GArg::Bind(member, PTy::Impl(bounds))] = segment.args.as_slice() else { return None };
    if segment.name != "Future" || member != "Output" || !crate::parse::bind_is_bound(segment, member) {
        return None;
    }
    bound_names(bounds).ok()
}

fn read_assoc_bindings(s: &str) -> Vec<(String, TySyn)> {
    let mut out = Vec::new();
    // (read as an `impl` type's bounds: a `dyn Future<Output = T>` is a marker type of the parser's)
    let Ok(f) = parse_file(&format!("type __B = impl {s};")) else { return out };
    let Some(it) = f.items.first() else { return out };
    let ItemKind::Type(_, _, _, Some(PTy::Impl(bs))) = &it.kind else { return out };
    let Some(Bound::Trait(_, p)) = bs.first() else { return out };
    let Some(last) = p.segs.last() else { return out };
    // The caller can resolve Self against the owner of this bound.
    let self_ty = TySyn::Named("Self".into());
    for a in &last.args {
        if let crate::parse::GArg::Bind(n, t) = a {
            if let Ok(ts) = tysyn(t, Some(&self_ty)) {
                out.push((n.clone(), ts));
            }
        }
    }
    out
}

#[cfg(test)]
#[test]
fn nested_opaque_bounds_must_be_unambiguous() {
    let bounds = |ret| {
        let file = parse_file(&format!("fn make() -> {ret} {{ loop {{}} }}")).unwrap();
        let ItemKind::Fn(sig, _) = &file.items[0].kind else { unreachable!() };
        nested_opaque_dispatch_bounds(sig.ret.as_ref().unwrap())
    };
    let found = bounds("Result<Guard<impl FnMut()>, ()>").unwrap();
    assert!(found.iter().any(|b| b.starts_with("FnMut")));
    assert!(found.iter().any(|b| b == "Send"));
    assert!(bounds("Option<u8>").is_none());
    assert!(bounds("impl Copy").is_none());
    assert!(bounds("(impl FnMut(), impl Copy)").is_none());
    assert!(bounds("(impl Copy, impl FnMut())").is_none());
}

#[cfg(test)]
#[test]
fn slice_len_of_literal_elements() {
    let count = |s| const_int(&crate::parse::parse_expr(s).unwrap());
    assert_eq!(count("<[u8]>::len(&[1, 255])"), Ok(2));
    assert_eq!(count("<[&str]>::len(&[])"), Ok(0));
    assert_eq!(count(r#"<[&str]>::len(&["x", stringify!(Y)])"#), Ok(2));
    for invalid in [
        "<[u8]>::len(&[256])", "<[i8]>::len(&[128])", "<[u8]>::len(&[1i32])",
        "<[&str]>::len(&[true])", "<[u8]>::len(&[f()])", "Count::len(&[1])",
        "<[u8] as Other>::len(&[1])", "<[u8]>::len([1])",
    ] {
        assert!(count(invalid).is_err(), "{invalid}");
    }
}

#[cfg(test)]
#[test]
fn assoc_bindings_preserve_self() {
    assert_eq!(
        assoc_bindings("Sampler<Item = Self>"),
        [("Item".into(), TySyn::Named("Self".into()))],
    );
}

// ---------------------------------------------------------------- Closure lifting

/// From `let n = ..` in the body, the type of a variable captured by the returned closure (an annotation or the literal of the initializer)
fn local_ty_syn(b: &Block, n: &str, int_hint: Option<Ty>) -> Option<TySyn> {
    let mut found = None;
    for st in &b.stmts {
        let Stmt::Let(pat, ann, init, _, ..) = st else { continue };
        let Pat::Ident(_, _, name, None) = pat else {
            if ast_closure::pat_binds_name_pub(pat, n) {
                found = None;
            }
            continue;
        };
        if name != n {
            continue;
        }
        if let Some(t) = ann {
            found = tysyn(t, None).ok();
            continue;
        }
        found = match init {
            Some(Expr::Lit(t, _)) => lit_ty(t, int_hint),
            Some(Expr::Call(f, _)) => match &**f {
                Expr::Path(None, p) if p.segs.len() == 2 && p.segs[0].name == "String" => Some(TySyn::Named("String".into())),
                _ => None,
            },
            Some(Expr::MethodCall(_, m, _, _, _)) if m == "to_string" => Some(TySyn::Named("String".into())),
            _ => None,
        };
    }
    found
}

/// A type from literal text (integers: suffix → context → i32)
pub fn lit_ty(t: &str, int_hint: Option<Ty>) -> Option<TySyn> {
    if t == "true" || t == "false" {
        return Some(TySyn::Prim(Ty::Bool));
    }
    if t.starts_with('\'') {
        return Some(TySyn::Prim(Ty::Char));
    }
    if t.starts_with('"') || t.starts_with("r\"") || t.starts_with("r#") {
        return Some(TySyn::Ref(false, Box::new(TySyn::Str)));
    }
    if !t.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let hex = t.starts_with("0x") || t.starts_with("0b") || t.starts_with("0o");
    // Suffix: the letters after the digits / `_` / (a-f if hex)
    let body = if hex { &t[2..] } else { t };
    let suf_at = body
        .char_indices()
        .find(|&(_, c)| !(c.is_ascii_digit() || c == '_' || c == '.' || (hex && c.is_ascii_hexdigit()) || (!hex && (c == 'e' || c == 'E'))))
        .map(|(i, _)| i)
        .unwrap_or(body.len());
    let suffix = &body[suf_at..];
    let is_float = !hex && (body[..suf_at].contains('.') || body[..suf_at].contains('e') || body[..suf_at].contains('E') || suffix == "f32" || suffix == "f64");
    if is_float {
        return Some(TySyn::Prim(if suffix == "f32" { Ty::F32 } else { Ty::F64 }));
    }
    Some(TySyn::Prim(Ty::from_suffix(suffix).or(int_hint).unwrap_or(Ty::I32)))
}

/// `__implN` that no type parameter has yet (`fn f<__impl1>(x: __impl1, y: Option<impl Copy>)`)
fn fresh_impl_name(generics: &[(String, Vec<String>)]) -> String {
    let mut k = generics.len();
    while generics.iter().any(|(n, _)| *n == format!("__impl{k}")) {
        k += 1;
    }
    format!("__impl{k}")
}

/// The bounds of an `impl Trait` argument with each `impl Trait` they write as a type argument or an associated type's
/// value replaced by a new type parameter `__implN` (added to generics with its bounds, as lift_impls does): None when
/// none writes one, or one has a const argument
fn lift_arg_bound_impls(bs: &[Bound], generics: &mut Vec<(String, Vec<String>)>, lts: &mut Vec<(String, String)>, unsized_names: &mut Vec<String>) -> R<Option<Vec<Bound>>> {
    use crate::parse::{GArg, Seg};
    if !bs.iter().any(|b| matches!(b, Bound::Trait(_, p) if p.segs.iter().any(seg_writes_impl))) {
        return Ok(None);
    }
    // (a type argument / binding as text; None for a const argument or an array type, whose length ty_text leaves out)
    fn arg_text(a: &GArg) -> Option<String> {
        Some(match a {
            GArg::Ty(t) => Some(crate::parse::ty_text(t)).filter(|t| !t.contains("; N]"))?,
            GArg::Lifetime(l) => l.clone(),
            GArg::Bind(n, t) => format!("{n} = {}", Some(crate::parse::ty_text(t)).filter(|t| !t.contains("; N]"))?),
            GArg::Const(_) => return None,
        })
    }
    let mark = (generics.len(), lts.len(), unsized_names.len());
    let mut bs = bs.to_vec();
    for b in bs.iter_mut() {
        let Bound::Trait(_, bp) = b else { continue };
        for s in bp.segs.iter_mut().filter(|s| seg_writes_impl(s)) {
            let mut text = format!("{}<", s.name);
            for (j, a) in s.args.iter_mut().enumerate() {
                if j > 0 {
                    text.push_str(", ");
                }
                if let GArg::Ty(PTy::Impl(ibs)) | GArg::Bind(_, PTy::Impl(ibs)) = a {
                    let ibs = std::mem::take(ibs);
                    let n = fresh_impl_name(generics);
                    if relaxes_sized(&ibs) {
                        unsized_names.push(n.clone());
                    }
                    lts.extend(ibs.iter().filter_map(|b| if let Bound::Lifetime(l) = b { Some((n.clone(), l.clone())) } else { None }));
                    generics.push((n.clone(), vec![]));
                    let inner = lift_arg_bound_impls(&ibs, generics, lts, unsized_names)?;
                    let names = bound_names(inner.as_deref().unwrap_or(&ibs))?;
                    if let Some(entry) = generics.iter_mut().find(|(g, _)| *g == n) {
                        entry.1 = names;
                    }
                    let t = PTy::Path(None, Path { call_origin: None, global: false, segs: vec![Seg { name: n.clone(), args: vec![], fn_args: None, text: n }], pos: Default::default() });
                    *a = match a {
                        GArg::Bind(b, _) => GArg::Bind(b.clone(), t),
                        _ => GArg::Ty(t),
                    };
                }
                let Some(t) = arg_text(a) else {
                    generics.truncate(mark.0);
                    lts.truncate(mark.1);
                    unsized_names.truncate(mark.2);
                    return Ok(None);
                };
                text.push_str(&t);
            }
            text.push('>');
            s.text = text;
        }
    }
    Ok(Some(bs))
}

/// t with each `impl Trait` in it replaced by a new type parameter `__implN` (added to generics with its bounds; its
/// lifetime bounds to lts, `impl Debug + 'static`: (`__implN`, `'static`))
fn lift_impls(t: &PTy, generics: &mut Vec<(String, Vec<String>)>, lts: &mut Vec<(String, String)>, unsized_names: &mut Vec<String>) -> R<PTy> {
    use crate::parse::{GArg, Seg};
    Ok(match t {
        PTy::Impl(bs) => {
            let g = fresh_impl_name(generics);
            if relaxes_sized(bs) {
                unsized_names.push(g.clone());
            }
            lts.extend(bs.iter().filter_map(|b| if let Bound::Lifetime(l) = b { Some((g.clone(), l.clone())) } else { None }));
            generics.push((g.clone(), bound_names(bs)?));
            PTy::Path(None, Path { call_origin: None, global: false, segs: vec![Seg { name: g.clone(), args: vec![], fn_args: None, text: g }], pos: Default::default() })
        }
        PTy::Path(q, p) => {
            let mut p = p.clone();
            for s in &mut p.segs {
                for a in &mut s.args {
                    if let GArg::Ty(x) | GArg::Bind(_, x) = a {
                        *x = lift_impls(x, generics, lts, unsized_names)?;
                    }
                }
            }
            PTy::Path(q.clone(), p)
        }
        PTy::Ref(l, m, i) => PTy::Ref(l.clone(), *m, Box::new(lift_impls(i, generics, lts, unsized_names)?)),
        PTy::Ptr(m, i) => PTy::Ptr(*m, Box::new(lift_impls(i, generics, lts, unsized_names)?)),
        PTy::Slice(i) => PTy::Slice(Box::new(lift_impls(i, generics, lts, unsized_names)?)),
        PTy::Array(i, n) => PTy::Array(Box::new(lift_impls(i, generics, lts, unsized_names)?), n.clone()),
        PTy::Tuple(v) => PTy::Tuple(v.iter().map(|x| lift_impls(x, generics, lts, unsized_names)).collect::<R<Vec<_>>>()?),
        t => t.clone(),
    })
}

/// whether an `impl Trait` appears inside t
fn nested_impl(t: &PTy) -> bool {
    match t {
        PTy::Impl(_) => true,
        PTy::Path(q, p) => {
            q.as_deref().is_some_and(nested_impl)
                || p.segs.iter().any(|s| {
                    s.args.iter().any(|a| matches!(a, crate::parse::GArg::Ty(t) | crate::parse::GArg::Bind(_, t) if nested_impl(t)))
                        || s.fn_args.as_ref().is_some_and(|(v, r)| v.iter().any(nested_impl) || r.as_deref().is_some_and(nested_impl))
                })
        }
        PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => nested_impl(i),
        PTy::Tuple(v) => v.iter().any(nested_impl),
        PTy::Fn(v, r, _) => v.iter().any(nested_impl) || nested_impl(r),
        // (`&'static dyn Trait<impl Sized>` / `Box<dyn Iterator<Item = impl Sized>>`: a trait object's arguments)
        PTy::Dyn(bs) => bs.iter().any(|b| matches!(b, Bound::Trait(_, p) if nested_impl(&PTy::Path(None, p.clone())))),
        _ => false,
    }
}

/// whether a `_` appears in t (not inside `impl Trait`, whose bounds are not types)
pub fn has_infer(t: &PTy) -> bool {
    match t {
        PTy::Infer => true,
        PTy::Path(q, p) => {
            q.as_deref().is_some_and(has_infer)
                || p.segs.iter().any(|s| {
                    s.args.iter().any(|a| matches!(a, crate::parse::GArg::Ty(t) | crate::parse::GArg::Bind(_, t) if has_infer(t)))
                        || s.fn_args.as_ref().is_some_and(|(v, r)| v.iter().any(has_infer) || r.as_deref().is_some_and(has_infer))
                })
        }
        PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => has_infer(i),
        PTy::Tuple(v) => v.iter().any(has_infer),
        PTy::Fn(v, r, _) => v.iter().any(has_infer) || has_infer(r),
        _ => false,
    }
}

/// t with each `impl Trait` in it as `_`
fn impl_as_infer(t: &PTy) -> PTy {
    use crate::parse::GArg;
    let b = |i: &PTy| Box::new(impl_as_infer(i));
    match t {
        PTy::Impl(_) => PTy::Infer,
        PTy::Path(q, p) => {
            let mut p = p.clone();
            for s in &mut p.segs {
                for a in &mut s.args {
                    match a {
                        GArg::Ty(t) | GArg::Bind(_, t) => *t = impl_as_infer(t),
                        _ => {}
                    }
                }
                if let Some((v, r)) = &mut s.fn_args {
                    for t in v.iter_mut() {
                        *t = impl_as_infer(t);
                    }
                    if let Some(r) = r {
                        **r = impl_as_infer(r);
                    }
                }
            }
            PTy::Path(q.as_deref().map(b), p)
        }
        PTy::Ref(l, m, i) => PTy::Ref(l.clone(), *m, b(i)),
        PTy::Ptr(m, i) => PTy::Ptr(*m, b(i)),
        PTy::Slice(i) => PTy::Slice(b(i)),
        PTy::Array(i, n) => PTy::Array(b(i), n.clone()),
        PTy::Tuple(v) => PTy::Tuple(v.iter().map(impl_as_infer).collect()),
        PTy::Fn(v, r, foreign_abi) => PTy::Fn(v.iter().map(impl_as_infer).collect(), b(r), *foreign_abi),
        PTy::Dyn(bs) => PTy::Dyn(bs.iter().map(|bd| match bd {
            Bound::Trait(m, p) => match impl_as_infer(&PTy::Path(None, p.clone())) {
                PTy::Path(_, p) => Bound::Trait(*m, p),
                _ => bd.clone(),
            },
            _ => bd.clone(),
        }).collect()),
        t => t.clone(),
    }
}

/// A parameter's name (if it is an identifier pattern)
fn pat_name(p: &Pat) -> Option<&str> {
    match p {
        Pat::Ident(_, _, n, None) => Some(n),
        _ => None,
    }
}

/// A type's part of a symbol (the trait's arguments of an impl's methods): letters, digits and `_` only
fn syn_mangle(t: &TySyn, out: &mut String) {
    let name = |n: &str, out: &mut String| out.extend(n.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }));
    match t {
        TySyn::Prim(p) => name(&format!("{p:?}"), out),
        TySyn::Named(n) => name(n, out),
        TySyn::Str => out.push_str("str"),
        TySyn::Infer => out.push('I'),
        TySyn::Ref(m, i) | TySyn::Ptr(m, i) => {
            out.push_str(match (matches!(t, TySyn::Ptr(..)), m) {
                (false, false) => "R",
                (false, true) => "M",
                (true, false) => "P",
                (true, true) => "Q",
            });
            syn_mangle(i, out);
        }
        TySyn::Slice(i) => {
            out.push('S');
            syn_mangle(i, out);
        }
        TySyn::Array(i, n) => {
            out.push('A');
            match n {
                crate::types::ArrLen::Lit(k) => out.push_str(&k.to_string()),
                crate::types::ArrLen::Const(c) => name(c, out),
            }
            out.push('_');
            syn_mangle(i, out);
        }
        TySyn::ConstExpr(text) => {
            out.push('A');
            name(text, out);
            out.push('_');
            syn_mangle(&TySyn::Prim(Ty::Unit), out);
        }
        TySyn::App(n, xs) => {
            name(n, out);
            out.push_str("_L");
            for x in xs {
                syn_mangle(x, out);
                out.push('_');
            }
            out.push('J');
        }
        TySyn::Tuple(xs) | TySyn::FnPtr(xs, _) => {
            out.push_str(if matches!(t, TySyn::Tuple(_)) { "T_" } else { "F_" });
            for x in xs {
                syn_mangle(x, out);
                out.push('_');
            }
            out.push('J');
        }
        TySyn::Assoc(b, n) => {
            syn_mangle(b, out);
            out.push_str("_X");
            name(n, out);
        }
        TySyn::Dyn(d) => {
            out.push('D');
            name(d, out);
        }
    }
}

/// A wildcard may accept an annotated borrow when its written regions are
/// elided. `Self` can inherit fixed regions from the surrounding impl.
fn closure_annotation_has_elided_regions(ty: &PTy, depth: u32) -> bool {
    if depth > 24 {
        return false;
    }
    let recurse = |ty: &PTy| closure_annotation_has_elided_regions(ty, depth + 1);
    match ty {
        PTy::Ref(lifetime, _, pointee) => lifetime.as_deref().is_none_or(|region| region == "'_") && recurse(pointee),
        PTy::Ptr(_, pointee) | PTy::Slice(pointee) | PTy::Array(pointee, _) => recurse(pointee),
        PTy::Tuple(elements) => elements.iter().all(recurse),
        PTy::Path(None, path) => path.segs.iter().all(|segment| {
            segment.name != "Self" && segment.fn_args.is_none() && segment.args.iter().all(|arg| match arg {
                crate::parse::GArg::Ty(ty) => recurse(ty),
                crate::parse::GArg::Lifetime(region) => region == "'_",
                crate::parse::GArg::Const(_) => true,
                _ => false,
            })
        }),
        PTy::Never => true,
        _ => false,
    }
}

fn lift_closures(sig_ast: &PSig, body: &Block, fname: &str, sig: &mut SigSyn, self_ty: Option<&TySyn>, sm: &mut Summary) -> R<()> {
    let cs = ast_closure::closures_of(body);
    if cs.is_empty() {
        if sig.ret == TySyn::Named(IMPL_RET.into()) {
            sig.ret = TySyn::Named(OPAQUE_RET.into());
        }
        return Ok(());
    }
    let mut params = Vec::new();
    if sig_ast.recv_ty.is_some() {
        params.push("self".into());
    }
    for (p, _) in &sig_ast.params {
        ast_closure::pat_idents(p, &mut params);
    }
    let mut local_captures = ast_closure::local_closure_captures(body, params);
    let mut out: Vec<ClosureSyn> = Vec::new();
    for (k, c) in cs.iter().enumerate() {
        let Expr::Closure(mv, cps, cret, _, pos) = c else { continue };
        let name = format!("{fname}::{{closure#{k}}}");
        let mut generics: Vec<String> = sig.generics.iter().map(|g| g.0.clone()).collect();
        let n_parent = generics.len() as u64;
        let ast_closure::ClosureCaptures { vars: caps, fn_params, fake_reads } = local_captures
            .remove(pos)
            .ok_or_else(|| format!("internal: no capture scope for closure at {pos:?}"))?;
        let owning_fields: Vec<_> = if ast_closure::wild_fake_reads() {
            ast_closure::owning_field_captures(c, &caps, &|| cs[..k].iter().any(|outer| ast_closure::holds_closure_at(outer, *pos)))
        } else {
            Vec::new()
        };
        let mut fields = Vec::new();
        for (i, n) in caps.iter().enumerate() {
            let g = format!("__C{i}");
            fields.push((n.clone(), TySyn::Named(g.clone())));
            generics.push(g);
        }
        let mut params = Vec::new();
        for (i, (_, t)) in cps.iter().enumerate() {
            match t {
                Some(t) if !has_infer(t) => params.push(tysyn(t, self_ty)?),
                _ => {
                    let g = format!("__P{i}");
                    params.push(TySyn::Named(g.clone()));
                    generics.push(g);
                }
            }
        }
        generics.extend(owning_fields.iter().map(|(i, _)| format!("__CaptureField{i}")));
        generics.push("__R".into());
        let ret_ann = match cret {
            None => None,
            Some(t) => Some(tysyn(t, self_ty)?),
        };
        let env = TySyn::App(name.clone(), generics.iter().map(|g| TySyn::Named(g.clone())).collect());
        params.insert(0, TySyn::Ptr(true, Box::new(env)));
        let mut gs: Vec<(String, Vec<String>)> = sig.generics.clone();
        for g in &generics[n_parent as usize..] {
            gs.push((g.clone(), Vec::new()));
        }
        let csig = SigSyn {
            params: params,
            ret: TySyn::Named("__R".into()),
            symbol: format!("{}.c{k}", sig.symbol),
            impl_of: sig.impl_of.clone(),
            generics: gs,
            has_body: true,
            self_ty: sig.self_ty.clone(),
            ..Default::default()
        };
        let assigns = ast_closure::assigns_capture(c, &caps);
        let mut moved: Vec<bool> = Vec::new();
        let mut consumed_params = Vec::new();
        let mut deref: Vec<bool> = Vec::new();
        let mutated: Vec<bool> = caps.iter().map(|n| ast_closure::mutates_capture(c, n)).collect();
        for (i, n) in caps.iter().enumerate() {
            // Tuple constructors can bind only Copy fields, and a slice
            // pattern may reborrow a reference via match ergonomics.
            // Defer these decisions to the typed capture.
            let takes = !*mv && !assigns && ast_closure::moves_capture_by(c, std::slice::from_ref(n), &|pat, _|
                !matches!(pat, Pat::TupleStruct(..) | Pat::Slice(..)) && ast_closure::binds_by_value(pat));
            let capture = if !*mv && fn_params[i] { callable_capture(c, n, sig_ast, takes) } else { CallableCapture::None };
            moved.push(*mv || takes || capture != CallableCapture::None);
            if capture == CallableCapture::ByValue {
                consumed_params.push(i as u64);
            }
            // (a parameter that is a shared reference (`h: &T`, `&self`), used only through a deref of it: edition 2021
            // captures `*h` by reference, the same as a copy of h, which the closure may then hold past the fn. Not
            // where the fn's body binds the name again)
            // (`&self` / `&'a self`, not `&mut self`)
            let shared_ref = (n == "self" && sig_ast.recv.as_deref().is_some_and(|r| r.starts_with('&') && !r.contains("mut ") && r.ends_with("self")))
                || sig_ast.params.iter().any(|(p, t)| pat_name(p) == Some(n.as_str()) && matches!(t, PTy::Ref(_, false, _)));
            deref.push(!*mv && shared_ref && ast_closure::deref_uses_only(c, n) && !body.stmts.iter().any(|s| match s {
                Stmt::Let(p, _, init, _, ..) => ast_closure::pat_binds_name_pub(p, n) || init.as_ref().is_some_and(|x| ast_closure::binds_name(x, n, 0)),
                Stmt::Expr(x, _) => ast_closure::binds_name(x, n, 0),
                _ => false,
            }));
        }

        let has_self = sig_ast.recv_ty.is_some() as u64;
        let param_caps: Vec<u64> = caps
            .iter()
            .zip(fn_params)
            .map(|(n, is_param)| {
                if !is_param {
                    return 0;
                }
                if n == "self" {
                    return has_self;
                }
                sig_ast.params.iter().position(|(p, _)| pat_name(p) == Some(n.as_str()))
                    .map_or(0, |i| i as u64 + has_self + 1)
            })
            .collect();
        let ignored_inputs = cps.iter().take(u64::BITS as usize).enumerate().fold(0, |bits, (index, (pat, ty))| {
            if !matches!(pat, Pat::Wild) {
                return bits;
            }
            let accepts_elision = match ty {
                None | Some(PTy::Infer) => true,
                Some(ty @ PTy::Ref(..)) => closure_annotation_has_elided_regions(ty, 0),
                _ => false,
            };
            bits | (u64::from(accepts_elision) << index)
        });
        out.push(ClosureSyn {
            name: name,
            generics: generics,
            fields: fields,
            owning_fields,
            sig: csig,
            by_move: *mv,
            moved: moved,
            consumed_params,
            ret_ann: ret_ann,
            n_parent: n_parent,
            fake_reads,
            deref,
            mutated,
            param_caps,
            ignored_inputs,
        });
    }
    // `-> impl Fn(A) -> B { move |x| .. }`: the type is the struct of the trailing closure
    if sig.ret == TySyn::Named(IMPL_RET.into()) {
        let mut tail = match body.stmts.last() {
            Some(Stmt::Expr(e, false)) => Some(e),
            _ => None,
        };
        while let Some(Expr::Paren(p)) = tail {
            tail = Some(&**p);
        }
        let Some(tc @ Expr::Closure(_, tps, _, _, _)) = tail else {
            sig.ret = TySyn::Named(OPAQUE_RET.into());
            sm.closures = out;
            return Ok(());
        };
        let key = format!("{tc:?}");
        let k = cs.iter().position(|c| format!("{c:?}") == key).ok_or("internal: tail closure")?;
        let Some(PTy::Impl(ibs)) = &sig_ast.ret else { return err("internal: impl return") };
        let bs = bound_names(ibs)?;
        // (a trait other than the Fn ones that a closure has by a blanket impl, syn's `-> impl Parser<Output = ()>`
        // with `impl<F, T> Parser for F where F: FnOnce(ParseStream) -> Result<T>`: the opaque result as any other
        // tail's, its hidden type the closure's)
        let Some((_, bargs, bret)) = bs.iter().find_map(|b| parse_fn_bound(b)) else {
            sig.ret = TySyn::Named(OPAQUE_RET.into());
            sm.closures = out;
            return Ok(());
        };
        let cl = &out[k];
        if !cl.owning_fields.is_empty() {
            // A projection can be chosen only after resolving the capture's
            // type. Infer the opaque result with the rest of the program.
            sig.ret = TySyn::Named(OPAQUE_RET.into());
            sm.closures = out;
            return Ok(());
        }
        let mut args: Vec<TySyn> = sig.generics.iter().map(|g| TySyn::Named(g.0.clone())).collect();
        let by_value = cl.by_move || cl.moved.iter().all(|&m| m);
        for (i, (n, _)) in cl.fields.iter().enumerate() {
            if by_value {
                let ty = cl.param_caps.get(i).and_then(|position| position.checked_sub(1))
                    .filter(|&position| position >= u64::from(sig.has_self))
                    .and_then(|position| sig.params.get(position as usize)).cloned();
                let int_hint = match &bret {
                    TySyn::Prim(t) if t.is_int() => Some(*t),
                    _ => None,
                };
                match ty.or_else(|| local_ty_syn(body, n, int_hint)) {
                    Some(t) => args.push(t),
                    None => {
                        // A capture initialized by a call needs the resolved signature.
                        // Infer the hidden type once the rest of the program is known.
                        sig.ret = TySyn::Named(OPAQUE_RET.into());
                        sm.closures = out;
                        return Ok(());
                    }
                }
            } else {
                // (one that borrows what it captures (`|| self.0.len()` of a `&self` method's `impl Fn() + '_`): its
                // fields are references the body's check gives, as another tail's hidden type)
                sig.ret = TySyn::Named(OPAQUE_RET.into());
                sm.closures = out;
                return Ok(());
            }
        }
        for (i, (_, t)) in tps.iter().enumerate() {
            if t.as_ref().is_none_or(has_infer) {
                match bargs.get(i) {
                    Some(t) => args.push(t.clone()),
                    None => return err("closure has more parameters than the bound"),
                }
            }
        }
        args.push(cl.ret_ann.clone().unwrap_or(bret));
        sig.ret = TySyn::App(cl.name.clone(), args);
    }
    sm.closures = out;
    Ok(())
}

#[cfg(test)]
mod closure_capture_tests {
    fn captures(src: &str) -> Vec<Vec<String>> {
        let file = super::parse_file(src).unwrap();
        let function = file.items.iter().find(|i| matches!(i.kind, super::ItemKind::Fn(..))).unwrap();
        super::summarize(function, None).unwrap().closures.into_iter()
            .map(|c| c.fields.into_iter().map(|(name, _)| name).collect())
            .collect()
    }

    #[test]
    fn sibling_arms_and_ended_blocks_do_not_provide_captures() {
        let src = r#"
            const state: usize = 1;
            fn run(value: Option<usize>) -> usize {
                { let other = 3; call(|| other); }
                match value {
                    None => call(|| state + other()),
                    Some(state) => 4,
                    Some(local) => call(|| local),
                }
            }
            fn other() -> usize { 2 }
        "#;
        assert_eq!(captures(src), [vec!["other"], vec![], vec!["local"]]);
    }

    #[test]
    fn captures_follow_macro_and_nested_closure_scopes() {
        let src = r#"
            fn run(before: usize, opt: Option<usize>) {
                assert!(matches!(opt, Some(from_match) if call(|| from_match > 1)));
                let _ = vec![call(|| before); 2];
                let _ = |incoming: usize| { let local = incoming; call(|| local + before); };
                if let Some(one) = opt && let Some(two) = call(|| Some(one)) { call(|| two); }
            }
        "#;
        assert_eq!(captures(src), [vec!["from_match"], vec!["before"], vec!["before"], vec!["local", "before"], vec!["one"], vec!["two"]]);
    }

    #[test]
    fn returned_closure_types_follow_the_capture_binding() {
        use super::{OPAQUE_RET, Ty, TySyn};
        let hidden_type = |body| {
            let source = format!("fn make<T>(value: T) -> impl Fn() {{ {body} move || drop(value) }}");
            let file = super::parse_file(&source).unwrap();
            super::summarize(&file.items[0], None).unwrap().fns.into_iter().next().unwrap().1.ret
        };
        let TySyn::App(_, parameter) = hidden_type("") else { panic!("expected a closure type") };
        assert_eq!(parameter[1], TySyn::Named("T".into()));
        let TySyn::App(_, shadow) = hidden_type("let value = 1usize;") else { panic!("expected a closure type") };
        assert_eq!(shadow[1], TySyn::Prim(Ty::Usize));
        assert_eq!(hidden_type("let value = get();"), TySyn::Named(OPAQUE_RET.into()));
        assert_eq!(hidden_type("let value = 1usize; let (value, _) = get();"), TySyn::Named(OPAQUE_RET.into()));
    }

    #[test]
    fn captures_use_the_guard_scope_of_qualified_matches() {
        let src = r#"
            fn run(opt: Option<u8>) {
                { let binding = 7; assert_eq!(binding, 7); }
                let _ = std::matches!(Some(4u8), Some(binding) if call(|| binding > 1));
                let _ = || core::matches!(opt, Some(core_binding) if call(|| core_binding > 1));
                let _ = matches_ne!(opt, Some(unrelated) if call(|| unrelated > 1));
            }
        "#;
        assert_eq!(captures(src), [vec!["binding"], vec!["opt"], vec!["core_binding"], vec![]]);
    }
}

// ---------------------------------------------------------------- Summary

/// E0106 in a fn pointer type or an `Fn(..) -> R` bound: its return type elides a lifetime, and its parameters do not
/// have exactly one lifetime to take it from
/// The input lifetimes of a fn pointer type / `Fn(..)` bound for elision: each elided one counts by itself, a named
/// one once however often it is written. With the count, whether every input was understood: a path type written
/// without lifetime arguments may have lifetime parameters of its own (`fn(View) -> &u8` with `struct View<'a>`)
fn input_lifetimes(ps: &[PTy]) -> (usize, bool) {
    const NO_LTS: &[&str] = &[
        "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64", "bool", "char", "str",
        "String", "Vec", "Option", "Result", "Box", "Rc", "Arc", "HashMap", "HashSet", "BTreeMap", "BTreeSet", "VecDeque", "Self",
    ];
    fn go(t: &PTy, named: &mut Vec<String>, elided: &mut usize) -> bool {
        match t {
            PTy::Ref(l, _, i) => {
                match l.as_deref() {
                    None | Some("'_") => *elided += 1,
                    Some(l) => {
                        if !named.iter().any(|x| x == l) {
                            named.push(l.to_string());
                        }
                    }
                }
                go(i, named, elided)
            }
            PTy::Path(None, p) => {
                let mut lts = 0;
                // (every argument is counted, though one is not known: what follows it still has lifetimes)
                let mut args_ok = true;
                for sg in &p.segs {
                    for a in &sg.args {
                        match a {
                            crate::parse::GArg::Lifetime(l) if l == "'_" => {
                                *elided += 1;
                                lts += 1;
                            }
                            crate::parse::GArg::Lifetime(l) => {
                                lts += 1;
                                if !named.iter().any(|x| x == l) {
                                    named.push(l.clone());
                                }
                            }
                            crate::parse::GArg::Ty(t) => {
                                args_ok &= go(t, named, elided);
                            }
                            _ => {}
                        }
                    }
                }
                // (a type parameter (one letter) or a type known to have no lifetime parameter)
                let last = p.segs.last().map(|s| s.name.as_str()).unwrap_or("");
                args_ok && (lts > 0 || last.len() == 1 || NO_LTS.contains(&last))
            }
            PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => go(i, named, elided),
            PTy::Tuple(ts) => ts.iter().fold(true, |ok, t| go(t, named, elided) && ok),
            PTy::Never => true,
            // (a nested fn pointer or a trait object binds or hides its own)
            _ => false,
        }
    }
    let (mut named, mut elided, mut complete) = (vec![], 0, true);
    for p in ps {
        complete &= go(p, &mut named, &mut elided);
    }
    (named.len() + elided, complete)
}

/// The elided output of a fn type with these inputs has no lifetime to take: more than one is known (an input not
/// understood can only add more), or all are understood and there is not exactly one
fn elision_fails(ps: &[PTy]) -> bool {
    let (n, complete) = input_lifetimes(ps);
    n > 1 || (complete && n != 1)
}

fn fn_elision_err(t: &PTy) -> bool {
    let sig = |ps: &[PTy], r: Option<&PTy>| r.is_some_and(|r| lifetime_positions(r).0 > 0) && elision_fails(ps);
    match t {
        PTy::Fn(ps, r, _) => sig(ps, Some(r)) || ps.iter().any(fn_elision_err) || fn_elision_err(r),
        PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => fn_elision_err(i),
        PTy::Tuple(ts) => ts.iter().any(fn_elision_err),
        PTy::Path(q, p) => q.as_deref().is_some_and(fn_elision_err) || path_elision_err(p),
        PTy::Dyn(bs) | PTy::Impl(bs) => bounds_elision_err(bs),
        _ => false,
    }
}

fn path_elision_err(p: &Path) -> bool {
    p.segs.iter().any(|sg| {
        sg.args.iter().any(|a| matches!(a, crate::parse::GArg::Ty(t) | crate::parse::GArg::Bind(_, t) if fn_elision_err(t)))
            || sg.fn_args.as_ref().is_some_and(|(ps, r)| {
                (r.as_deref().is_some_and(|r| lifetime_positions(r).0 > 0) && elision_fails(ps))
                    || ps.iter().any(fn_elision_err)
                    || r.as_deref().is_some_and(fn_elision_err)
            })
    })
}

fn bounds_elision_err(bs: &[Bound]) -> bool {
    bs.iter().any(|b| matches!(b, Bound::Trait(_, p) if path_elision_err(p)))
}

fn generics_elision_err(g: &Generics) -> bool {
    g.params.iter().any(|p| matches!(p, GParam::Ty(_, bs, d) if bounds_elision_err(bs) || d.as_ref().is_some_and(fn_elision_err)))
        || g.preds.iter().any(|(t, bs)| fn_elision_err(t) || bounds_elision_err(bs))
}

fn item_elision_err(item: &Item) -> bool {
    let fields = |f: &Fields| match f {
        Fields::Unit => false,
        Fields::Tuple(v) => v.iter().any(fn_elision_err),
        Fields::Named(v) => v.iter().any(|x| fn_elision_err(&x.1)),
    };
    match &item.kind {
        ItemKind::Fn(fs, _) => {
            generics_elision_err(&fs.generics) || fs.params.iter().any(|p| fn_elision_err(&p.1)) || fs.ret.as_ref().is_some_and(fn_elision_err)
        }
        ItemKind::Struct(_, g, f) | ItemKind::Union(_, g, f) => generics_elision_err(g) || fields(f),
        ItemKind::Enum(_, g, vs) => generics_elision_err(g) || vs.iter().any(|v| fields(&v.1)),
        ItemKind::Type(_, g, bs, t) => generics_elision_err(g) || bounds_elision_err(bs) || t.as_ref().is_some_and(fn_elision_err),
        ItemKind::Const(_, Some(t), _) | ItemKind::Static(_, _, t, _) => fn_elision_err(t),
        _ => false,
    }
}

/// E0637: `'_` as a bound (`T: '_`, `'b: '_`), or a reference with no lifetime in a bound's arguments
/// (`where T: WithType<&u32>`; `Fn(&u32)` elides): a message (`\u{3}line\u{3}msg` at the reference's line)
fn anon_bound_err(item: &Item) -> Option<String> {
    let g = match &item.kind {
        ItemKind::Fn(fs, _) => &fs.generics,
        ItemKind::Struct(_, g, _) | ItemKind::Enum(_, g, _) | ItemKind::Union(_, g, _) | ItemKind::Impl(g, ..) | ItemKind::Trait(_, g, ..) | ItemKind::Type(_, g, _, _) => g,
        _ => return None,
    };
    if g.params.is_empty() && g.preds.is_empty() {
        return None;
    }
    let bs_err = |bs: &[Bound]| -> Option<String> {
        for b in bs {
            match b {
                Bound::Lifetime(l) if l == "'_" => return Some("`'_` cannot be used here (E0637)".to_string()),
                Bound::Trait(_, p) => {
                    for a in p.segs.iter().flat_map(|s| s.args.iter()) {
                        let (crate::parse::GArg::Ty(t) | crate::parse::GArg::Bind(_, t)) = a else { continue };
                        if let PTy::Ref(None, _, i) = t {
                            let m = "`&` without an explicit lifetime name cannot be used here (E0637)";
                            return Some(match crate::wf::pos_of(i) {
                                Some(p) => format!("\u{3}{}\u{3}{m}", p.line),
                                None => m.to_string(),
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        None
    };
    for p in &g.params {
        if let GParam::Ty(_, bs, _) = p {
            if let Some(e) = bs_err(bs) {
                return Some(e);
            }
        }
    }
    g.preds.iter().find_map(|(subject, bs)| {
        if let PTy::Ref(None, _, inner) = subject && let Some(pos) = crate::wf::pos_of(inner) {
            return Some(format!("\u{3}{}\u{3}`&` without an explicit lifetime name cannot be used here (E0637)", pos.line));
        }
        bs_err(bs)
    })
}

/// E0597: the initializer of a const or a static, a block that ends in a borrow of one of its own `let` locals
/// (`const Z: &isize = { let p = 3; &p };`, also of a field or an element of it): the value lives for 'static, the
/// local only to the end of the block (`\u{3}line\u{3}msg`, at the local's line)
fn const_local_borrow_err(item: &Item) -> Option<String> {
    let (e, what, ty) = match &item.kind {
        ItemKind::Const(_, t, Some(e)) => (e, "constant", t.as_ref()),
        ItemKind::Static(_, _, t, e) => (e, "static", Some(t)),
        _ => return None,
    };
    // A repeated numeric value consumes storage. Report lengths
    // outside the concrete array representation at the initializer,
    // before trying to materialize the constant.
    if let Expr::Block(_, _, block) = e {
        for stmt in &block.stmts {
            if let Stmt::Let(_, _, Some(Expr::Repeat(value, count)), _, pos) = stmt
                && matches!(&**value, Expr::Lit(text, _) if text.starts_with(|c: char| c.is_ascii_digit()))
                && let Ok(n) = const_int(count) && n >= i64::from(crate::types::CONST_LEN_BASE)
            {
                return Some(format!("\u{3}{}\u{3}array length exceeds the compiler's allocation limit (E0080)", pos.line));
            }
        }
    }
    if matches!(ty, Some(PTy::Array(..))) && let Expr::Macro(p, _, _) = e
        && p.segs.last().is_some_and(|s| s.name == "vec")
    {
        return Some(format!("\u{3}{}\u{3}mismatched types: expected an array, found a vector (E0308)", p.pos.line));
    }
    // (the initializer's own block, or one in it whose value it uses: `mem::transmute({ .. { let s = [0; 10]; &s } })`)
    let (line, name, inited) = block_borrowing_own_local(e, 0)?;
    // (a local with no value (`let x; &x`): the borrow of what is not initialized, E0381 there)
    if !inited {
        return Some(format!("\u{3}{line}\u{3}used binding `{name}` isn't initialized (E0381)"));
    }
    // (of a raw pointer's type (`const FOO: *const u32 = { let x = 42; &x };`): no borrow check error, as a pointer
    // has no lifetime, but rustc's evaluation of the constant finds the pointer dangling, at the item)
    if matches!(ty, Some(PTy::Ptr(..))) {
        return Some(format!("\u{3}1\u{3}encountered dangling pointer in final value of {what}"));
    }
    Some(format!("\u{3}{line}\u{3}`{name}` does not live long enough (borrowed value must outlive the {what}) (E0597)"))
}

/// A block in e (not in a closure's body) whose tail borrows one of its own locals: that local's line and name, and
/// whether its `let` gives it a value
fn block_borrowing_own_local(e: &Expr, d: u32) -> Option<(u32, String, bool)> {
    if d > 32 {
        return None;
    }
    match e {
        Expr::Closure(..) => None,
        Expr::Block(_, _, b) | Expr::Const(b) => tail_borrows_own_local(b).or_else(|| {
            b.stmts.iter().find_map(|st| match st {
                Stmt::Expr(x, _) => block_borrowing_own_local(x, d + 1),
                // (a `let` of a raw pointer's type coerces its block's tail before the block ends: `let _: *const
                // u32 = { let x = 42; &x };` borrows x no longer than the block. Its statements are looked at)
                Stmt::Let(_, Some(PTy::Ptr(..)), Some(x), ..) => {
                    let mut x = x;
                    while let Expr::Paren(i) = x {
                        x = i;
                    }
                    match x {
                        Expr::Block(_, _, ib) | Expr::Const(ib) => {
                            let n = ib.stmts.len() - matches!(ib.stmts.last(), Some(Stmt::Expr(_, false))) as usize;
                            ib.stmts[..n].iter().find_map(|st| match st {
                                Stmt::Expr(y, _) => block_borrowing_own_local(y, d + 2),
                                Stmt::Let(_, _, Some(y), ..) => block_borrowing_own_local(y, d + 2),
                                _ => None,
                            })
                        }
                        x => block_borrowing_own_local(x, d + 1),
                    }
                }
                Stmt::Let(_, _, Some(x), ..) => block_borrowing_own_local(x, d + 1),
                _ => None,
            })
        }),
        _ => {
            let mut found = None;
            ast_closure::each_child_pub(e, &mut |c| {
                if found.is_none() {
                    found = block_borrowing_own_local(c, d + 1);
                }
            });
            found
        }
    }
}

/// The block's tail borrows one of its own locals (`{ let p = 3; &p }`, `&p.0` of a local tuple): its line and name,
/// and whether its `let` gives it a value
fn tail_borrows_own_local(b: &Block) -> Option<(u32, String, bool)> {
    let Some(Stmt::Expr(tail, false)) = b.stmts.last() else { return None };
    let mut x = tail;
    while let Expr::Paren(i) = x {
        x = i;
    }
    let Expr::Ref(_, inner) = x else { return None };
    let mut r = &**inner;
    let mut through = false;
    loop {
        match r {
            Expr::Field(b, _, _) | Expr::Index(b, _, _) => {
                through = true;
                r = b;
            }
            Expr::Paren(b) => r = b,
            _ => break,
        }
    }
    let Expr::Path(None, p) = r else { return None };
    let [seg] = p.segs.as_slice() else { return None };
    // (the local's `let`, the last one before the tail)
    let Some((ann, init)) = b.stmts.iter().rev().find_map(|st| match st {
        Stmt::Let(Pat::Ident(_, _, n, _), ann, init, ..) if *n == seg.name => Some((ann, init)),
        _ => None,
    }) else {
        return None;
    };
    // (a field or an element of the local is its own storage only where the local holds the aggregate, not a
    // reference the access derefs (`let p = &DATA; &p.0` borrows DATA): a written tuple or array type, or a value
    // built there (a literal, a tuple, an array, a struct). A written path may name an alias of a reference
    // (`type Alias = &'static (i32,);`), which the summary does not know: its value decides)
    if through {
        let mut i = init.as_ref();
        while let Some(Expr::Paren(x)) = i {
            i = Some(x);
        }
        let built = matches!(i, Some(Expr::Lit(..) | Expr::Tuple(_) | Expr::Array(_) | Expr::Repeat(..) | Expr::Struct(..)));
        let owned = match ann {
            Some(PTy::Tuple(_) | PTy::Array(..)) => true,
            Some(PTy::Ref(..) | PTy::Ptr(..)) => false,
            _ => built,
        };
        if !owned {
            return None;
        }
    }
    if p.pos.line == 0 {
        return None;
    }
    Some((p.pos.line, seg.name.clone(), init.is_some()))
}

/// The member of the first `Self::X` / `<Self>::X` that t writes: in an inherent impl, an associated type that only
/// a trait could give, which rustc asks to be named with its trait (E0223)
pub fn self_projection(t: &PTy) -> Option<&str> {
    fn path_args(p: &Path) -> Option<&str> {
        p.segs.iter().find_map(|sg| {
            sg.args
                .iter()
                .find_map(|a| match a {
                    crate::parse::GArg::Ty(t) | crate::parse::GArg::Bind(_, t) => self_projection(t),
                    _ => None,
                })
                .or_else(|| sg.fn_args.as_ref().and_then(|(ps, r)| ps.iter().find_map(self_projection).or_else(|| r.as_deref().and_then(self_projection))))
        })
    }
    match t {
        PTy::Path(q, p) => {
            let own = match (q.as_deref(), p.segs.as_slice()) {
                (None, [base, member]) if !p.global && base.name == "Self" && base.args.is_empty() && base.fn_args.is_none() => Some(member.name.as_str()),
                (Some(PTy::Path(None, qp)), [member]) if !qp.global && matches!(qp.segs.as_slice(), [s] if s.name == "Self" && s.args.is_empty()) => Some(member.name.as_str()),
                _ => None,
            };
            own.or_else(|| q.as_deref().and_then(self_projection)).or_else(|| path_args(p))
        }
        PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => self_projection(i),
        PTy::Tuple(ts) => ts.iter().find_map(self_projection),
        PTy::Fn(ps, r, _) => ps.iter().find_map(self_projection).or_else(|| self_projection(r)),
        PTy::Dyn(bs) | PTy::Impl(bs) => bs.iter().find_map(|b| if let Bound::Trait(_, p) = b { path_args(p) } else { None }),
        _ => None,
    }
}

/// Check shorthand associated type paths in generic bounds and function signatures.
fn projection_error(item: &Item) -> Option<String> {
    fn simple_type(t: &PTy) -> Option<&str> {
        if let PTy::Path(None, p) = t {
            if let [seg] = p.segs.as_slice() {
                if !p.global && seg.args.is_empty() && seg.fn_args.is_none() {
                    return Some(&seg.name);
                }
            }
        }
        None
    }
    fn has_trait(bounds: &[Bound]) -> bool {
        bounds.iter().any(|b| matches!(b, Bound::Trait(..)))
    }
    fn unbounded(g: &Generics, name: &str) -> bool {
        g.params.iter().any(|p| matches!(p, GParam::Ty(n, bs, _) if n == name && !has_trait(bs)))
            && !g.preds.iter().any(|(t, bs)| simple_type(t) == Some(name) && has_trait(bs))
    }
    fn walk(t: &PTy, g: &Generics, in_bound: bool) -> Option<String> {
        match t {
            PTy::Path(q, p) => {
                let shorthand = match (q.as_deref(), p.segs.as_slice()) {
                    (None, [base, member, ..]) if !p.global && base.args.is_empty() && base.fn_args.is_none() => Some((base.name.as_str(), member.name.as_str())),
                    (Some(base), [member]) => simple_type(base).map(|name| (name, member.name.as_str())),
                    _ => None,
                };
                if let Some((base, member)) = shorthand && unbounded(g, base) {
                    let message = format!("associated type `{member}` not found for `{base}` (E0220)");
                    return Some(crate::wf::at((Some(p.pos), message)));
                }
                // E0223 of a where clause such as `where <&'a S>::Item: Foo`. tysyn checks the signature itself.
                if in_bound && let (Some(q), [seg]) = (q, p.segs.as_slice()) {
                    let concrete = match &**q {
                        PTy::Ref(..) | PTy::Tuple(_) | PTy::Slice(_) | PTy::Array(..) | PTy::Ptr(..) | PTy::Fn(..) | PTy::Never => true,
                        PTy::Path(None, qp) => qp.segs.last().is_some_and(|s| !s.args.is_empty() || s.fn_args.is_some()),
                        _ => false,
                    };
                    if concrete {
                        return Some(format!("ambiguous associated type `{}`: use fully-qualified syntax, `<{} as Trait>::{}` (E0223)", seg.name, crate::parse::ty_text(q), seg.name));
                    }
                }
                if let Some(q) = q {
                    if let Some(m) = walk(q, g, in_bound) {
                        return Some(m);
                    }
                }
                path_walk(p, g, in_bound)
            }
            PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => walk(i, g, in_bound),
            PTy::Tuple(ts) => ts.iter().find_map(|t| walk(t, g, in_bound)),
            PTy::Fn(ps, r, _) => ps.iter().find_map(|t| walk(t, g, in_bound)).or_else(|| walk(r, g, in_bound)),
            PTy::Dyn(bs) | PTy::Impl(bs) => bounds_walk(bs, g, in_bound),
            _ => None,
        }
    }
    // (a path's arguments, its `Fn(..) -> R` sugar's too)
    fn path_walk(p: &Path, g: &Generics, in_bound: bool) -> Option<String> {
        p.segs.iter().find_map(|sg| {
            sg.args
                .iter()
                .find_map(|a| match a {
                    crate::parse::GArg::Ty(t) | crate::parse::GArg::Bind(_, t) => walk(t, g, in_bound),
                    _ => None,
                })
                .or_else(|| sg.fn_args.as_ref().and_then(|(ps, r)| ps.iter().find_map(|t| walk(t, g, in_bound)).or_else(|| r.as_deref().and_then(|t| walk(t, g, in_bound)))))
        })
    }
    fn bounds_walk(bs: &[Bound], g: &Generics, in_bound: bool) -> Option<String> {
        bs.iter().find_map(|b| if let Bound::Trait(_, p) = b { path_walk(p, g, in_bound) } else { None })
    }
    let g = match &item.kind {
        ItemKind::Fn(fs, _) => &fs.generics,
        ItemKind::Struct(_, g, _) | ItemKind::Enum(_, g, _) | ItemKind::Union(_, g, _) | ItemKind::Impl(g, ..) | ItemKind::Trait(_, g, ..) | ItemKind::Type(_, g, _, _) => g,
        _ => return None,
    };
    // (the where clauses' types and bounds, and the parameters' bounds: `T: Marker<<&'static S>::Item>`)
    g.preds
        .iter()
        .find_map(|(t, bs)| walk(t, g, true).or_else(|| bounds_walk(bs, g, true)))
        .or_else(|| g.params.iter().find_map(|p| if let GParam::Ty(_, bs, _) = p { bounds_walk(bs, g, true) } else { None }))
        .or_else(|| {
            let ItemKind::Fn(sig, _) = &item.kind else { return None };
            if !g.params.iter().any(|p| matches!(p, GParam::Ty(_, bs, _) if !has_trait(bs))) {
                return None;
            }
            sig.recv_ty.iter().chain(sig.params.iter().map(|(_, t)| t)).chain(sig.ret.iter()).find_map(|t| walk(t, g, false))
        })
}

/// The summary of one item (front.rs's summarize)
pub fn summarize(item: &Item, owner: Option<&Owner>) -> R<Summary> {
    summarize_with_projection(item, owner, false)
}

fn summarize_with_projection(item: &Item, owner: Option<&Owner>, projected_self: bool) -> R<Summary> {
    if item_elision_err(item) {
        return err("missing lifetime specifier (E0106)");
    }
    if let Some(m) = projection_error(item) {
        return err(&m);
    }
    // (`fn f() -> Self::Baz` of an inherent impl's method: E0223, whatever trait impl of the self type has a Baz)
    if let (Some(o), ItemKind::Fn(fs, _)) = (owner, &item.kind)
        && !o.is_trait && o.impl_trait.is_none()
        && let Some(member) = fs.recv_ty.iter().chain(fs.params.iter().map(|(_, t)| t)).chain(fs.ret.iter()).chain(fs.generics.preds.iter().map(|(t, _)| t)).find_map(self_projection)
    {
        return err(&format!("ambiguous associated type `{member}`: use fully-qualified syntax, `<Self as Trait>::{member}` (E0223)"));
    }
    let mut sm = Summary::default();
    if item.attrs.iter().any(|a| a == "#[ non_exhaustive ]") {
        sm.non_exhaustive.push(None);
    }
    sm.non_exhaustive.extend(item.open_variants.iter().copied().map(Some));
    // (`type Assoc<T = u32>;` in a trait or an impl: an associated type's parameters take no defaults)
    if let ItemKind::Type(_, g, ..) = &item.kind {
        if owner.is_some() && g.params.iter().any(|p| matches!(p, GParam::Ty(_, _, Some(_)))) {
            return err("defaults for generic parameters are not allowed here");
        }
    }
    // (the program's items: the prelude writes no lifetimes in its bounds, `Iterator<Item = &T>`; the driver
    // reports it)
    sm.adt_err = anon_bound_err(item).or_else(|| const_local_borrow_err(item));
    match &item.kind {
        ItemKind::Type(n, g, _, Some(t)) if owner.is_some() => summarize_assoc_type(owner, &mut sm, n, g, t)?,
        ItemKind::Fn(fs, Some(body)) if owner.is_some() => summarize_assoc_fn(item, owner, &mut sm, fs, body)?,
        // Type alias (`type Key = u128;`)
        ItemKind::Type(_, _, _, Some(PTy::Impl(_))) => return err("`impl Trait` in type aliases is unstable (E0658)"),
        ItemKind::Type(n, g, _, Some(t)) => summarize_type_alias(&mut sm, n, g, t)?,
        ItemKind::Trait(n, g, supers, _) => summarize_trait(&mut sm, n, g, supers)?,
        ItemKind::Impl(g, tr, self_ty, _) => summarize_impl(&mut sm, g, tr, self_ty, projected_self)?,
        ItemKind::Fn(fs, Some(body)) => summarize_fn(item, &mut sm, fs, body)?,
        ItemKind::Fn(_, None) if has_attr(&item.attrs, "rustc_intrinsic") => {
            return err("the `rustc_intrinsic` attribute is used to declare intrinsics as function items (E0658)");
        }
        ItemKind::Fn(_, None) if owner.is_none() => return err("free function without a body"),
        ItemKind::Use(_) => {}
        ItemKind::Const(n, Some(t), Some(_)) => summarize_const(item, owner, &mut sm, n, t)?,
        ItemKind::Static(m, n, t, _) => summarize_static(item, &mut sm, m, n, t)?,
        ItemKind::Extern(items, rust_abi) => summarize_extern(&mut sm, items, *rust_abi)?,
        ItemKind::Enum(sn, g, vars) => summarize_enum(item, &mut sm, sn, g, vars)?,
        ItemKind::Struct(sn, g, fields) | ItemKind::Union(sn, g, fields) => summarize_struct(item, &mut sm, sn, g, fields)?,
        _ => return err("unsupported item"),
    }
    Ok(sm)
}

/// Preserve the callable trait behind an unqualified output projection.
fn qualify_callable_output(ty: &mut TySyn, generics: &[(String, Vec<String>)]) {
    match ty {
        TySyn::Assoc(base, member) => {
            if member == "Output"
                && let TySyn::Named(param) = base.as_ref()
                && let Some((_, bounds)) = generics.iter().find(|(name, _)| name == param)
                && bounds.iter().any(|bound| parse_fn_bound(bound).is_some())
            {
                *member = crate::ast_types::FN_OUTPUT.to_string();
            } else {
                qualify_callable_output(base, generics);
            }
        }
        TySyn::Ref(_, inner) | TySyn::Ptr(_, inner) | TySyn::Slice(inner) | TySyn::Array(inner, _) => {
            qualify_callable_output(inner, generics);
        }
        TySyn::App(_, args) | TySyn::Tuple(args) | TySyn::FnPtr(args, _) => {
            for arg in args {
                qualify_callable_output(arg, generics);
            }
        }
        _ => {}
    }
}

/// [`summarize`] of an associated type with a value in a trait or an impl (`type Item = u8;`): the owner's
/// generics, then a generic associated type's own
fn summarize_assoc_type(owner: Option<&Owner>, sm: &mut Summary, n: &String, g: &Generics, t: &PTy) -> R<()> {
    let ow = owner.unwrap();
    // (`type Pointer<T> = Rc<T>;`: a generic associated type's own parameters follow the impl's, after the
    // mark `#gat`. A const one too, tokio's `type Rotator<const COUNT: u32> = Rotator<COUNT>;`: a parameter as an
    // impl's const one is)
    let gat: Vec<String> = g.params.iter().filter_map(|p| match p {
        GParam::Ty(n, ..) | GParam::Const(n, ..) => Some(n.clone()),
        _ => None,
    }).collect();
    if let Some(r) = &ow.regions {
        if !r.free.is_empty() {
            let mut used = vec![];
            if let PTy::Dyn(bounds) = t {
                // The object's lifetime is part of its type. Trait arguments may erase lifetimes through aliases.
                used.extend(bounds.iter().filter_map(|bound| match bound {
                    Bound::Lifetime(lifetime) => Some(lifetime.clone()),
                    _ => None,
                }));
            } else {
                named_lifetimes(t, &mut used);
            }
            if let Some(l) = used.iter().find(|l| r.free.contains(l)) {
                return Err(format!("\u{2}the lifetime parameter `{l}` is not constrained by the impl trait, self type, or predicates (E0207)"));
            }
        }
        // (the value is well formed, as the header implies: `type Out = &'a T;` needs `T: 'a`)
        if !ow.is_trait {
            if let Some(e) = crate::wf::Known::of_owner(ow).check(t, false, 0) {
                return Err(crate::wf::at(e));
            }
        }
    }
    // (an associated type's value elides no lifetime: `type Output = &i32;` (E0106), `&'_ i32` (E0637); the
    // program's, not the prelude's, which writes no lifetimes: the driver reports it of the program's items)
    if !ow.is_trait && lifetime_positions(t).0 > 0 {
        sm.adt_err = Some(if format!("{t:?}").contains("\"'_\"") { "`'_` cannot be used here (E0637)" } else { "missing lifetime in associated type (E0106)" }.to_string());
    }
    let mut generics: Vec<String> = ow.generics.iter().map(|g| g.0.clone()).collect();
    if !gat.is_empty() {
        generics.push("#gat".to_string());
        generics.extend(gat);
    }
    // (a value that names a lifetime, the impl's or 'static: its codes against the impl's lifetimes)
    // (an impl that names no lifetime (`impl Foo for () { type Out = &'static u32; }`): none to instantiate)
    // (or an impl whose header requires `'d: 'a` of its lifetimes: a projection that selects it requires it of
    // the lifetimes its self type and trait write (nll/normalization-bounds-error.rs), whatever its value)
    let hdr_outlives = ow.regions.as_deref().is_some_and(|r| !r.outlives.is_empty());
    let (lts, self_slots) = ow.regions.as_deref().map(|r| (r.lts.as_slice(), r.self_slots.as_slice())).unwrap_or_default();
    let has_object_default = crate::regions::dyn_default_owned(t, 0);
    if !ow.is_trait && (crate::regions::names_lt(t) || has_object_default || hdr_outlives || (!self_slots.is_empty() && names_self(t, 0))) {
        {
            let tps: Vec<&str> = ow.generics.iter().map(|g| g.0.as_str()).collect();
            let mut s = crate::regions::Slots { lts: lts.to_vec(), tparams: tps, self_slots, self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![] };
            let mut v = vec![];
            s.slots(t, false, &mut v);
            // (a value the codes do not follow (`<() as Base>::Out`) keeps the header's outlives all the same:
            // its codes have the mark R_UNKNOWN, so that no tree is made of them)
            if ((s.any || has_object_default) && !v.contains(&crate::types::R_UNKNOWN)) || hdr_outlives {
                let index = sm.assocs.len() as u64;
                sm.assoc_regions.push((index, v));
            }
        }
    }
    let mut value = if let Some(trait_name) = ow.impl_trait.as_deref()
        && names_self(t, 0)
    {
        crate::ast_types::impl_assoc_value(t, ow, trait_name)?
    } else {
        tysyn(t, Some(&ow.self_ty))?
    };
    qualify_callable_output(&mut value, &ow.generics);
    sm.assocs.push(AssocSyn {
        name: n.clone(),
        self_ty: ow.self_ty.clone(),
        generics,
        value,
    });
    Ok(())
}

/// A fixed symbol cannot represent the distinct code of each monomorphization.
fn check_exported_generics(item: &Item, sig: &SigSyn) -> R<()> {
    if !sig.generics.is_empty() && (has_attr(&item.attrs, "no_mangle") || export_name(&item.attrs).is_some()) {
        return Err(format!("\u{7}{}:1: functions generic over types or consts must be mangled", item.line));
    }
    Ok(())
}

// An explicit Sized predicate on the returned object postpones
// the implicit return-size obligation. Check concrete tail values first.
fn concrete_tail(fs: &PSig, body: &Block, owner: Option<&Owner>) -> R<()> {
    // Const-generic bodies can have no concrete instances. A bare
    // break still yields unit, never an array, for every array length.
    if matches!(fs.ret, Some(PTy::Array(..)))
        && let Some(Stmt::Expr(Expr::Loop(_, block), false)) = body.stmts.last()
    {
        for stmt in &block.stmts {
            if let Stmt::Expr(Expr::Break(None, None, at), _) = stmt {
                return Err(format!("{}:{}: mismatched types: expected array, found `()` (E0308)", at.line, at.col + 1));
            }
        }
    }
    let object_owner = owner.is_some_and(|o| matches!(o.self_ty, TySyn::Dyn(_)));
    match &fs.ret {
        Some(PTy::Dyn(_)) => {}
        Some(PTy::Path(None, path)) if object_owner && !path.global
            && matches!(path.segs.as_slice(), [seg] if seg.name == "Self" && seg.args.is_empty()) => {}
        _ => return Ok(()),
    }
    let sized = fs.generics.preds.iter().any(|(ty, bounds)| matches!(ty, PTy::Dyn(_))
        && bounds.iter().any(|b| matches!(b, Bound::Trait(false, p) if p.segs.last().is_some_and(|s| s.name == "Sized"))));
    if !sized && !object_owner { return Ok(()); }
    let Some(Stmt::Expr(tail, false)) = body.stmts.last() else { return Ok(()) };
    let concrete = |x: &Expr| matches!(x, Expr::Lit(..) | Expr::Tuple(..) | Expr::Array(..) | Expr::Struct(..))
        || matches!(x, Expr::Path(None, p) if p.segs.last().is_some_and(|s| s.name == "None"));
    let value = match tail {
        Expr::Match(_, arms) => arms.iter().map(|a| &a.body).find(|e| concrete(e)),
        _ => concrete(tail).then_some(tail),
    };
    if let Some(x) = value {
        let pos = crate::parse::expr_pos(x);
        if pos.line != 0 {
            return Err(format!("{}:{}: mismatched types: expected a trait object, found a concrete value (E0308)", pos.line, pos.col + 1));
        }
    }
    Ok(())
}

/// [`summarize`] of a fn with a body in a trait or an impl: its signature with the owner's generics, and the closures in it
fn summarize_assoc_fn(item: &Item, owner: Option<&Owner>, sm: &mut Summary, fs: &PSig, body: &Block) -> R<()> {
    let ow = owner.unwrap();
    // (a method of `impl<T> Tr for &T` / `&mut T`: noted for Program (ref_dispatch), which has a call on `&X` that
    // rustc's probe takes the impl for run it (#144). Not one that only forwards to T's, where T is bounded by the
    // trait itself: a call on `&X` that reaches X's impl through the deref runs the same code. (With another bound,
    // thiserror's `impl<T: Display> AsDisplay for &T`, X has no impl of its own to reach: each method is run)
    if let (false, Some(trn), TySyn::Ref(_, inner)) = (ow.is_trait, ow.impl_trait.as_deref(), &ow.self_ty) {
        let trn = trn.split('<').next().unwrap_or(trn);
        if let TySyn::Named(param) = &**inner {
            if ow.generics.iter().any(|g| g.0 == *param) {
                sm.ref_impl_fns.push(fs.name.clone());
                let bounded = ow.generics.iter().any(|g| g.0 == *param && g.1.iter().any(|b| b.split('<').next().unwrap_or(b).trim() == trn));
                let mut_ref = matches!(&ow.self_ty, TySyn::Ref(true, _));
                if fs.recv.is_some() && !(bounded && forwards_to_referent(fs, body, param, trn, mut_ref)) {
                    sm.ref_impl_bad.push(fs.name.clone());
                } else if fs.recv.is_some() {
                    // (a `_` parameter it gives the path of its type: a forward if that names a unit struct)
                    for (p, t) in &fs.params {
                        if let (Pat::Wild, PTy::Path(None, tp)) = (p, t) {
                            if let Some(l) = tp.segs.last() {
                                sm.ref_impl_unit_args.push((fs.name.clone(), l.name.clone()));
                            }
                        }
                    }
                }
            }
        }
    }
    concrete_tail(fs, body, Some(ow))?;
    let mut sig = parse_sig(fs, false, false, Some(ow))?;
    sig.target_features = target_features(&item.attrs);
    sig.naked_win64 = fs.quals.iter().any(|q| q == "extern \"win64\"") && is_naked(&item.attrs);
    sig.async_no_suspend = fs.quals.iter().any(|qualifier| qualifier == "async") && !crate::ast_closure::may_suspend(body);
    check_exported_generics(item, &sig)?;
    // Associated functions keep their qualified lookup key, but their
    // exported symbol is the unqualified Rust name unless explicitly renamed.
    if let Some(symbol) = export_name(&item.attrs).or_else(|| has_attr(&item.attrs, "no_mangle").then(|| fs.name.clone())) {
        sig.export = true;
        sig.symbol = symbol;
    }
    // (E0106: a method with no receiver elides as a free fn; the program's, not the prelude's, which writes no
    // lifetimes: the driver reports it of the program's items)
    if fs.recv_ty.is_none() && !fs.name.starts_with("__") {
        // (or an `impl Trait + '_` result, anon_bound)
        if let Some(r) = fs.ret.as_ref().filter(|r| lifetime_positions(r).0 > 0 || anon_bound(r)) {
            // (the distinct input lifetimes: `x: &'a u8, y: &'a u8` has one; a parameter whose type may hold
            // lifetimes not written leaves none known to be missing)
            let ps: Vec<PTy> = fs.params.iter().map(|(_, t)| t.clone()).collect();
            let (n, complete) = input_lifetimes(&ps);
            if n > 1 || n == 0 && complete {
                // (at the elided reference, as a free fn's: an `async fn`'s result is `__AsyncFut<T>` at its body)
                sm.adt_err = Some(match elided_pos(r).or_else(|| crate::wf::pos_of(r)) {
                    Some(p) => format!("\u{3}{}\u{3}missing lifetime specifier (E0106)", p.line),
                    None => "missing lifetime specifier (E0106)".to_string(),
                });
            }
        }
    }
    let name = match ow.impl_trait.as_deref() {
        Some(t) if t == "Display" || t == "Debug" => format!("{}::<{t}>::{}", ow.base, fs.name),
        Some(t) if t.starts_with("PartialEq<") || t.starts_with("PartialOrd<") => format!("{}::<{t}>::{}", ow.base, fs.name),
        _ if matches!(ow.self_ty, TySyn::Ref(..)) => {
            let (mut pre, mut t) = (String::new(), &ow.self_ty);
            while let TySyn::Ref(_, i) = t {
                pre.push_str("__ref_");
                t = i;
            }
            format!("{}::{pre}{}", ow.base, fs.name)
        }
        _ => format!("{}::{}", ow.base, fs.name),
    };
    if !ow.is_trait && ow.impl_trait.is_none() {
        let simple_owner = ow.generics.is_empty() && matches!(&ow.self_ty, TySyn::Named(_));
        let scalar_receiver = !sig.is_unsafe && matches!(sig.params.as_slice(), [TySyn::Ref(false, owner)] if **owner == ow.self_ty);
        let specialized = ow.generics.is_empty() && matches!(&ow.self_ty, TySyn::App(..))
            && (!sig.has_self || scalar_receiver) && matches!(sig.ret, TySyn::Prim(ty) if ty.is_int() || ty == Ty::Bool)
            && !item.init_text.contains("Self");
        let bool_method = matches!(sig.params.first(), Some(TySyn::Ref(false, t)) if **t == ow.self_ty)
            && sig.ret == TySyn::Prim(Ty::Bool);
        let string_view = matches!(sig.params.as_slice(), [TySyn::Ref(false, owner)] if **owner == ow.self_ty)
            && matches!(&sig.ret, TySyn::Ref(false, result) if **result == TySyn::Str)
            && matches!(&ow.self_ty, TySyn::Named(_) | TySyn::App(..));
        let value_method = sig.has_self && sig.params.first() == Some(&ow.self_ty);
        // The static's type supplies the fields of a constructor of the generic owner.
        let generic_owner = matches!(&ow.self_ty, TySyn::App(_, parameters) if parameters.len() == ow.generics.len()
            && parameters.iter().zip(&ow.generics).all(|(ty, (name, _))| matches!(ty, TySyn::Named(p) if p == name)));
        let generic_constructor = generic_owner && !sig.has_self && sig.ret == ow.self_ty;
        let const_generic_result = match &sig.ret {
            TySyn::App(ret, _) => !sig.is_unsafe && matches!(ret.as_str(), "Option" | "Result"),
            TySyn::Array(..) => true,
            _ => false,
        };
        let const_generic_tuple_constructor = simple_owner && !sig.has_self && sig.ret == ow.self_ty
            && sig.params.iter().any(|ty| matches!(ty, TySyn::Array(element, _) if matches!(**element, TySyn::Named(_)))
                || matches!(ty, TySyn::Ref(false, ty) if matches!(&**ty, TySyn::Array(..))));
        // (and a const fn of no parameters whose const parameters, of any integer type, a turbofish gives:
        // curve25519-dalek's `u32x8::splat_const::<0>()` of its avx2 constant tables)
        let turbofish_constructor = sig.is_const && simple_owner && !sig.has_self && sig.ret == ow.self_ty && sig.params.is_empty()
            && !sig.generics.is_empty() && sig.generics.iter().all(|(_, bounds)| bounds.iter().all(|bound| bound.starts_with(CONST_GENERIC)));
        let returns_array = matches!(&sig.ret, TySyn::Array(..))
            || matches!(&sig.ret, TySyn::Ref(false, result) if matches!(&**result, TySyn::Array(..)));
        let array_view = returns_array && matches!(sig.params.as_slice(), [TySyn::Ref(false, owner)] if **owner == ow.self_ty);
        if sig.is_const && !sig.is_unsafe && sig.has_self && sig.preds.is_empty()
            && !ow.generics.is_empty() && sig.generics.len() == ow.generics.len()
            && generic_owner
            && sig.generics.iter().all(|(_, bounds)| bounds.iter().all(|bound| bound.starts_with(CONST_GENERIC)))
            && (matches!(sig.params.as_slice(), [param] if param == &ow.self_ty)
                || matches!(sig.params.as_slice(), [TySyn::Ref(false, param)] if **param == ow.self_ty))
        {
            note_const_fn(item, sm, fs, &format!("{name}#const-record-method"), true);
        }
        let const_generic_method = bool_method || array_view || string_view
            || value_method && sig.params.len() == 1 && sig.ret == ow.self_ty;
        if sig.is_const && generic_constructor && sig.preds.is_empty()
            && sig.generics.iter().all(|(_, bounds)| bounds.iter().all(|bound| bound.starts_with(CONST_GENERIC)))
        {
            note_const_fn(item, sm, fs, &format!("{name}#const-record"), sig.has_self);
        }
        if sig.has_self && sig.is_const && !sig.is_unsafe && sig.preds.is_empty()
            && matches!(sig.ret, TySyn::FnPtr(..)) && sig.generics.len() == 1 && sig.params.as_slice() == std::slice::from_ref(&ow.self_ty)
        {
            note_const_fn(item, sm, fs, &format!("{name}#const-generic"), true);
        } else if (!sig.has_self && const_generic_result || const_generic_method || const_generic_tuple_constructor) && !sig.generics.is_empty()
            && sig.generics.iter().all(|(_, bounds)| bounds.as_slice() == [CONST_GENERIC])
            || turbofish_constructor
        {
            note_const_fn(item, sm, fs, &format!("{name}#const-generic"), sig.has_self);
        } else if (simple_owner && (!sig.has_self || bool_method || value_method || array_view
                || scalar_receiver && matches!(sig.ret, TySyn::Prim(ty) if ty.is_int()))) || generic_constructor || specialized || string_view {
            note_const_fn(item, sm, fs, &name, sig.has_self);
        }
    }
    note_unit_const_fn(item, sm, &sig, fs, body, &name);
    lift_closures(fs, body, &name, &mut sig, Some(&ow.self_ty), sm)?;
    sm.fns.push((name, sig));
    Ok(())
}

/// [`summarize`] of a type alias (`type Key = u128;`)
fn summarize_type_alias(sm: &mut Summary, n: &String, g: &Generics, t: &PTy) -> R<()> {
    // Only associated types carry an enclosing Self. Look through
    // generics and associated type bindings in a free alias's definition.
    let mut roots = Vec::new();
    ty_path_names(t, &mut roots, false);
    if roots.iter().any(|name| name == "Self") {
        return err("cannot find `Self` in this scope (E0433)");
    }
    let mut gs = Vec::new();
    // Ordinary type alias bounds are recorded, but Rust does not enforce them here.
    collect_generics(g, &mut gs, None)?;
    let consts: Vec<&str> = g.params.iter().filter_map(|p| match p {
        GParam::Const(n, ..) => Some(n.as_str()),
        _ => None,
    }).collect();
    if !consts.is_empty() && const_param_in_op(t, &consts) {
        return err("generic parameters may not be used in const operations");
    }
    let mut names = Vec::with_capacity(gs.len());
    for (name, bounds) in gs {
        if bounds.iter().any(|b| b.starts_with(CONST_GENERIC)) {
            sm.adt_bounds.push((name.clone(), bounds));
        }
        names.push(name);
    }
    // (the defaults of its parameters, `type Result<T, E = Error>`, in adt_defaults, which an alias's summary does not
    // use otherwise: a use may leave them out, `Result<()>`)
    sm.adt_defaults = adt_defaults(g, &names, None)?;
    sm.aliases.push((n.clone(), names, tysyn(t, None)?));
    let own: Vec<&str> = g.params.iter().filter_map(|p| if let GParam::Lifetime(l) = p { Some(l.as_str()) } else { None }).collect();
    if !own.is_empty() {
        sm.alias_lts.push((n.clone(), own.len().min(255) as u8));
    }
    let mut named = vec![];
    crate::regions::lifetimes_in(t, &mut named);
    if named.iter().any(|l| l != "'_" && !own.contains(&l.as_str())) {
        sm.alias_fixed_lts.push(n.clone());
    }
    // (the region codes of a body with a fn pointer type in it, of an alias without parameters: a use of it written
    // without lifetimes stands for them, including the default object lifetime of a closed alias)
    // (and of an alias with lifetime parameters only, whose body names no other lifetime: its codes name its own
    // lifetimes by their indices, which a use's lifetimes take the place of (`type Putter<'a> = Box<dyn FnMut() +
    // 'a>`: `Putter` and `Putter<'_>` in a signature are an object of an elided lifetime, not 'static))
    // (type parameters too: a use whose type arguments hold no region, `BoxFuture<'a, A>` of `type BoxFuture<'a, T> =
    // Pin<Box<dyn Future<Output = T> + 'a + Send>>`, takes the codes as they are, the arguments' places having none)
    let lt_only = !own.is_empty() && g.params.iter().all(|p| !matches!(p, GParam::Const(..))) && !sm.alias_fixed_lts.contains(n);
    let owned_object = g.params.is_empty() && crate::regions::dyn_default_owned(t, 0);
    // The reference in a higher-ranked subject gets its lifetime from the alias body.
    let reference_alias = matches!(t, PTy::Ref(..)) && g.params.iter().all(|p| matches!(p, GParam::Lifetime(_)));
    // (and of a struct or enum whose lifetimes it fixes to 'static, without parameters: `Simple` in a signature is
    // `Opts<'static, ()>`, not of an elided region (zip's `type SimpleFileOptions = FileOptions<'static, 'static, ()>`
    // returned by `fn options(&self)`))
    let static_adt = g.params.is_empty() && matches!(t, PTy::Path(..)) && !named.is_empty() && named.iter().all(|l| l == "'static");
    if (g.params.is_empty() && crate::regions::has_fn_ptr(t, 0)) || (lt_only && crate::regions::has_dyn_or_fn_ptr(t, 0))
        || owned_object || reference_alias || static_adt
    {
        let mut s = crate::regions::Slots::new(g, None, &[]);
        let mut codes = vec![];
        s.slots(t, false, &mut codes);
        let eligible = if owned_object && codes.contains(&crate::types::R_DYN_DEFAULT) {
            // The alias provides a default, but the concrete owner still decides it.
            codes.iter().all(|&c| matches!(c, crate::types::R_DYN_DEFAULT | crate::types::R_ELIDED_ADT))
        } else {
            !codes.iter().any(|&c| matches!(c, crate::types::R_DYN_DEFAULT | crate::types::R_UNKNOWN | crate::types::R_ELIDED))
        };
        if eligible {
            sm.alias_rcodes.push((n.clone(), codes));
        }
    }
    Ok(())
}

/// [`summarize`] of a trait: its generics, supertraits, associated types and consts, and its methods' signatures
fn summarize_trait(sm: &mut Summary, n: &String, g: &Generics, supers: &Vec<Bound>) -> R<()> {
    // (E0261: the lifetimes its bounds and where clause name are its own; `'_`, `'static` and a binder's
    // (`for<'a> T: 'a`, parsed as 'static) excepted)
    if !g.preds.is_empty() || g.params.iter().any(|p| matches!(p, GParam::Ty(_, bs, _) if !bs.is_empty())) {
        let declared: Vec<&str> = g.params.iter().filter_map(|p| if let GParam::Lifetime(l) = p { Some(l.as_str()) } else { None }).collect();
        let mut used = vec![];
        bound_lifetimes(g, &mut used);
        for b in supers {
            if let Bound::Lifetime(l) = b {
                used.push(l.clone());
            }
        }
        if let Some(l) = undeclared_lifetime(&used, &declared) {
            let m = format!("use of undeclared lifetime name `{l}` (E0261)");
            // (at the where clause's predicate that names it)
            let names = |t: &PTy| {
                let mut v = vec![];
                named_lifetimes_deep(t, &mut v, 0);
                v.contains(&l)
            };
            let at = g.preds.iter().find(|(t, bs)| bs.iter().any(|b| matches!(b, Bound::Lifetime(x) if *x == l)) || names(t)).and_then(|(t, _)| crate::wf::pos_of(t));
            return Err(match at {
                Some(p) => format!("{}:{}: {m}", p.line, p.col + 1),
                None => m,
            });
        }
    }
    sm.hdr_regions = crate::regions::hdr_regions(g, None);
    // (the supertraits' arguments are well formed under the trait's bounds: `trait Baz<'a, Y>: Foo<&'a Y>` needs
    // `Y: 'a` (E0309), `Foo<&'static Y>` `Y: 'static` (E0310). Only those that name the trait's own lifetimes or
    // 'static: a higher-ranked one's (`for<'a> Foo<&'a Y>`) are not checked so)
    {
        let own: Vec<&str> = g.params.iter().filter_map(|p| if let GParam::Lifetime(l) = p { Some(l.as_str()) } else { None }).collect();
        for b in supers {
            let Bound::Trait(false, p) = b else { continue };
            let t = PTy::Path(None, p.clone());
            let mut ls = vec![];
            named_lifetimes_deep(&t, &mut ls, 0);
            if ls.is_empty() || !ls.iter().all(|l| l == "'static" || own.contains(&l.as_str())) || !crate::wf::bounds_have_refs(&Generics { preds: vec![(t.clone(), vec![])], ..Default::default() }) {
                continue;
            }
            let mut k = crate::wf::Known::default();
            k.add_generics(g);
            if let Some(e) = k.check(&t, false, 0) {
                return Err(crate::wf::at(e));
            }
        }
    }
    let self_bounds = supers.iter().chain(g.preds.iter().filter(|(t, _)| {
        matches!(t, PTy::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "Self")
    }).flat_map(|(_, bs)| bs));
    let mut self_outlives = vec![];
    let mut sup = vec![];
    let mut auto_supers = vec![];
    let mut sized_supers = Vec::new();
    // (the traits that bound an associated type of a supertrait, `trait B: A<T: C>`: `C@line:col`, for the cycle of
    // implied clauses through them, Program's E0391)
    let mut assoc_bound = vec![];
    // (`trait Num: Copy`: the marker supertraits a bound of the trait gives, Copy and Clone; `where Self: Copy`
    // is the same)
    let mut msup = vec![];
    for b in self_bounds.clone() {
        // The trait header and its where clause can both bound Self's lifetime.
        if let Bound::Lifetime(l) = b {
            if l == "'static" {
                self_outlives.push("static".to_string());
            } else if let Some(i) = g.params.iter().filter_map(|p| if let GParam::Lifetime(l) = p { Some(l) } else { None }).position(|x| x == l) {
                self_outlives.push(i.to_string());
            }
        } else if let Bound::Trait(false, p) = b {
            assoc_bound_traits(p, &mut assoc_bound, 0);
            // (and Unpin, for a type parameter bounded by the trait: Program::not_unpin)
            if let Some(name) = p.segs.last().map(|segment| segment.name.as_str()).filter(|name| matches!(*name, "Send" | "Sync" | "Unpin"))
                && !auto_supers.iter().any(|existing| existing == name)
            {
                auto_supers.push(name.to_string());
            }
            // Keep the identity of built-in traits that require a sized Self, including where-Self bounds.
            if let Some(s) = p.segs.last()
                && matches!(s.name.as_str(), "Sized" | "From" | "Into" | "TryFrom" | "TryInto" | "FromStr" | "FromIterator")
            {
                let marker = match p.segs.as_slice() {
                    [_] if !p.global => Some(s.name.clone()),
                    [root, module, _] if matches!(root.name.as_str(), "core" | "std") => {
                        Some(format!("core::{}::{}", module.name, s.name))
                    }
                    _ => None,
                };
                if let Some(marker) = marker && !sized_supers.contains(&marker) {
                    sized_supers.push(marker);
                }
            }
            let from_where = !supers.iter().any(|x| std::ptr::eq(x, b));
            if matches!(p.segs.last().map(|s| s.name.as_str()), Some("Copy" | "Clone")) && from_where {
                msup.push(p.segs.last().unwrap().name.clone());
                continue;
            }
            // (a supertrait with an equation, `trait View<U>: Deref<Target = U>` or `where Self: Deref<Target =
            // U>`: a mark, so that a parameter bounded by the trait is not taken as free of equations (acg
            // placeholder_mismatch))
            if p.segs.iter().any(|s| s.args.iter().any(|a| matches!(a, crate::parse::GArg::Bind(..)))) && !sup.iter().any(|x| x == "#Eq") {
                sup.push("#Eq".to_string());
            }
            // A plain `where Self: Parent` implies the same supertrait as
            // `: Parent`. Keep type arguments on the parameterized path.
            // Callable bounds also govern method feature gating.
            if from_where && !p.segs.last().is_some_and(|s| s.args.is_empty() || matches!(s.name.as_str(), "Fn" | "FnMut" | "FnOnce")) {
                continue;
            }
            if let Some(s) = p.segs.last() {
                if !matches!(s.name.as_str(), "Sized" | "Send" | "Sync" | "Copy" | "Clone" | "Unpin") {
                    sup.push(s.name.clone());
                }
                if matches!(s.name.as_str(), "Copy" | "Clone") {
                    msup.push(s.name.clone());
                }
                // (`trait Dup: Clone`: a marker no trait has the name of, so that a `T: Dup` is not taken
                // for a type that is surely not Clone (Program::surely_not_clone))
                if matches!(s.name.as_str(), "Copy" | "Clone") && !sup.iter().any(|x| x == "#Clone") {
                    sup.push("#Clone".to_string());
                }
                // (`trait T: PartialEq`: its `Rhs` is Self by default, so T is not dyn compatible; a marker
                // no trait has the name of)
                if matches!(s.name.as_str(), "PartialEq" | "PartialOrd") && s.args.is_empty() {
                    sup.push("#SelfRhs".to_string());
                }
            }
        }
    }
    // (`trait Foo<X = Box<dyn Foo>>`: the default needs the trait itself)
    for p in &g.params {
        if let GParam::Ty(_, _, Some(d)) = p {
            let mut names = vec![];
            ty_names(d, &mut names);
            if names.iter().any(|x| x == n) {
                return Err(format!("cycle detected when computing the default of a type parameter of `{n}`"));
            }
        }
    }
    collect_generics(g, &mut sm.trait_generics, Some(&[]))?;
    let trait_parameters: Vec<_> = sm.trait_generics.iter().map(|(name, _)| name.clone()).collect();
    sm.adt_defaults = adt_defaults(g, &trait_parameters, Some(&TySyn::Named("Self".into())))?;
    hdr_assoc_preds(g, &mut sm.assoc_bounds, true);
    // (a where clause on one of the trait's own associated types, `<Self as X<'b>>::U: Clone` (`for<'b>` too) or
    // `Self::U: Clone`: a bound each impl's definition must meet, as `type U: Clone` (Program::assoc_bounds))
    for (t, bs) in &g.preds {
        // (the associated type, and whether the clause gives it arguments, `Self::Gat<'a>`)
        let assoc = match t {
            PTy::Path(Some(q), p) if matches!(&**q, PTy::Path(None, qp) if qp.segs.len() == 1 && qp.segs[0].name == "Self" && qp.segs[0].args.is_empty()) => {
                match p.segs.as_slice() {
                    [tr, a] if tr.name == *n => Some((a.name.clone(), !a.args.is_empty())),
                    _ => None,
                }
            }
            PTy::Path(None, p) => match p.segs.as_slice() {
                [s0, a] if s0.name == "Self" && s0.args.is_empty() => Some((a.name.clone(), !a.args.is_empty())),
                _ => None,
            },
            _ => None,
        };
        let Some((a, gat)) = assoc else { continue };
        let tbs: Vec<Bound> = bs.iter().filter(|b| matches!(b, Bound::Trait(false, _))).cloned().collect();
        if tbs.is_empty() {
            continue;
        }
        // (one on a generic associated type, `for<'a> Self::Gat<'a>: Debug`, is not read: only marked, so that what
        // its placeholder implements is not taken to be its declaration's bounds alone (Program::assoc_where_unread))
        if gat {
            sm.assoc_bounds.push((n.clone(), a, vec!["#gatwhere".to_string()]));
            continue;
        }
        let names = bound_names(&tbs)?;
        if !names.is_empty() {
            // (marked: taken where the trait declares the associated type, not of a supertrait's (`Self::Item`))
            sm.assoc_bounds.push((n.clone(), a, std::iter::once("#where".to_string()).chain(names).collect()));
        }
    }
    if !sup.is_empty() {
        sm.trait_generics.push(("#supers".to_string(), sup));
    }
    if !auto_supers.is_empty() {
        sm.trait_generics.push(("#auto_supers".to_string(), auto_supers));
    }
    if !assoc_bound.is_empty() {
        sm.trait_generics.push(("#assoc_bound_traits".to_string(), assoc_bound));
    }
    if !sized_supers.is_empty() {
        sm.trait_generics.push(("#sized_super".to_string(), sized_supers));
    }
    if !msup.is_empty() {
        sm.trait_generics.push(("#marker_supers".to_string(), msup));
    }
    // (the supertraits that write type arguments, as written: a method of one through the trait's object takes them,
    // `trait Bar: Foo<u8>` / `trait Bar: for<'a> Foo<&'a ()>` (Program::trait_super_args))
    let sargs: Vec<String> = self_bounds
        .filter_map(|b| match b {
            Bound::Trait(false, p) => p.segs.last().filter(|s| s.fn_args.is_none() && s.args.iter().any(|a| matches!(a, crate::parse::GArg::Ty(_)))).map(|s| s.text.clone()),
            _ => None,
        })
        .collect();
    if !sargs.is_empty() {
        // (the trait's type parameters first, which the supertraits' arguments may name: `trait Bar<X, Y>: Foo<Y>`)
        let tps: Vec<&str> = g.params.iter().filter_map(|p| if let GParam::Ty(n, ..) = p { Some(n.as_str()) } else { None }).collect();
        sm.trait_generics.push(("#supers_args".to_string(), std::iter::once(tps.join(",")).chain(sargs).collect()));
    }
    // (and those that only bind associated types, `trait IterTrait<'a, T>: Iterator<Item = &'a T>` (syn), as written:
    // a call of the supertrait's method through the trait's object takes the bound types (Program::trait_super_binds))
    let sbinds: Vec<String> = supers
        .iter()
        .filter_map(|b| match b {
            Bound::Trait(false, p) => p
                .segs
                .last()
                .filter(|s| s.fn_args.is_none() && s.args.iter().any(|a| matches!(a, crate::parse::GArg::Bind(..))) && !s.args.iter().any(|a| matches!(a, crate::parse::GArg::Ty(_))))
                .map(|s| s.text.clone()),
            _ => None,
        })
        .collect();
    if !sbinds.is_empty() {
        let tps: Vec<&str> = g.params.iter().filter_map(|p| if let GParam::Ty(n, ..) = p { Some(n.as_str()) } else { None }).collect();
        sm.trait_generics.push(("#supers_binds".to_string(), std::iter::once(tps.join(",")).chain(sbinds).collect()));
    }
    if !self_outlives.is_empty() {
        sm.trait_generics.push((crate::types::SELF_OUTLIVES.to_string(), self_outlives));
    }
    // (the supertraits with their lifetimes, for what a type parameter bounded by the trait has of a higher-ranked
    // bound (TraitDb::hr_env_lacks): `trait Qux: Bar<'static>` gives `Bar<'static>`, not `for<'ccx> Bar<'ccx>`)
    {
        let self_where: Vec<&Bound> = g.preds.iter().filter(|(t, _)| matches!(t, PTy::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "Self")).flat_map(|(_, bs)| bs).collect();
        let lts: Vec<&str> = g.params.iter().filter_map(|p| if let GParam::Lifetime(l) = p { Some(l.as_str()) } else { None }).collect();
        let all: Vec<Bound> = supers.iter().chain(self_where.iter().copied()).filter(|b| matches!(b, Bound::Trait(false, _))).cloned().collect();
        let texts = bound_names(&all)?;
        if !texts.is_empty() {
            if !lts.is_empty() || !self_where.is_empty() || texts.iter().any(|t| t.contains('\'')) {
                let mut v = vec![lts.join(",")];
                v.extend(texts);
                sm.trait_generics.push((crate::types::LT_SUPERS.to_string(), v));
            } else {
                sm.trait_generics.push((crate::types::ASSOC_SUPER_REFS.to_string(), texts));
            }
        }
    }
    sm.trait_decl = Some(n.clone());
    Ok(())
}

/// Impl bounds constrain additional type parameters through equalities with
/// a known projection, as in `I: Iterator<Item = T>` when I is constrained.
fn unconstrained_impl_type_param<'a>(g: &'a Generics, own: Option<&Path>, self_ty: &PTy) -> Option<&'a str> {
    use crate::parse::GArg;
    let params: Vec<_> = g.params.iter().filter_map(|p| match p {
        GParam::Ty(name, ..) => Some(name.as_str()),
        _ => None,
    }).collect();
    if params.is_empty() {
        return None;
    }

    let inputs_of = |ty: &PTy, names: &mut Vec<String>| ty_path_names(ty, names, false);
    let injective_names = |ty: &PTy, names: &mut Vec<String>| {
        let mut ty = ty.clone();
        strip_projections(&mut ty, &params);
        inputs_of(&ty, names);
    };
    let mut known = Vec::new();
    injective_names(self_ty, &mut known);
    if let Some(trait_path) = own {
        injective_names(&PTy::Path(None, trait_path.clone()), &mut known);
    }
    let missing = |known: &[String]| params.iter().copied().find(|name| !known.iter().any(|k| k == name));
    missing(&known)?;

    let mut equalities = Vec::new();
    let mut collect = |subject: &[String], bounds: &[Bound], on_self: bool| {
        for bound in bounds {
            let Bound::Trait(false, path) = bound else { continue };
            let mut inputs = subject.to_vec();
            let mut outputs = Vec::new();
            for segment in &path.segs {
                for argument in &segment.args {
                    match argument {
                        GArg::Ty(t) => inputs_of(t, &mut inputs),
                        GArg::Bind(_, t) if !matches!(t, PTy::Impl(_)) => injective_names(t, &mut outputs),
                        _ => {}
                    }
                }
                if let Some((args, ret)) = &segment.fn_args {
                    args.iter().for_each(|t| inputs_of(t, &mut inputs));
                    if let Some(ret) = ret {
                        injective_names(ret, &mut outputs);
                    }
                }
            }
            // An equality referring to the impl being selected cannot establish
            // one of its own arguments.
            let same_impl = on_self && own.is_some_and(|own| {
                own.global == path.global && own.segs.len() == path.segs.len()
                    && own.segs.iter().zip(&path.segs).all(|(a, b)| {
                        a.name == b.name && a.args.is_empty() && a.fn_args.is_none()
                            && b.args.iter().all(|arg| matches!(arg, GArg::Bind(..))) && b.fn_args.is_none()
                    })
            });
            if !same_impl && !outputs.is_empty() {
                if inputs.iter().any(|name| name == "Self") {
                    inputs_of(self_ty, &mut inputs);
                }
                inputs.retain(|name| params.contains(&name.as_str()));
                outputs.retain(|name| params.contains(&name.as_str()));
                equalities.push((inputs, outputs));
            }
        }
    };
    let self_name = ty_compact(self_ty);
    for (subject, bounds) in &g.preds {
        let mut inputs = Vec::new();
        inputs_of(subject, &mut inputs);
        let subject_name = ty_compact(subject);
        collect(&inputs, bounds, subject_name == "Self" || !self_name.is_empty() && subject_name == self_name);
    }
    for parameter in &g.params {
        if let GParam::Ty(name, bounds, _) = parameter {
            collect(std::slice::from_ref(name), bounds, name == &self_name);
        }
    }

    loop {
        let old_len = known.len();
        for (inputs, outputs) in &equalities {
            if inputs.iter().all(|name| known.contains(name)) {
                for name in outputs {
                    if !known.contains(name) {
                        known.push(name.clone());
                    }
                }
            }
        }
        if old_len == known.len() {
            return missing(&known);
        }
    }
}

pub const PROJECTED_IMPL_SELF: &str = "__ZustImplSelf";

/// Some impl headers use a fully qualified projection for Self. Before
/// collecting methods, reduce an unambiguous projection with a concrete
/// impl or an unconditional blanket impl. Depend on both the selected
/// header and its associated type, including for cached method summaries.
pub fn concrete_impl_projections(src: &str, items: &[SrcItem]) -> crate::fxhash::FxMap<usize, (Summary, usize, usize)> {
    fn header(s: &str) -> Option<Item> {
        parse_file(&format!("{s}}}")).ok()?.items.into_iter().next()
    }
    fn resolve(src: &str, items: &[SrcItem], mut item: Item) -> Option<(Summary, usize, usize)> {
        let ItemKind::Impl(g, Some(_), ty, _) = &mut item.kind else { return None };
        if projected_impl_self(g, ty).is_some() { return None; }
        let PTy::Path(Some(base), path) = ty else { return None };
        let [tr, assoc] = path.segs.as_slice() else { return None };
        if !tr.args.is_empty() || !assoc.args.is_empty() { return None; }
        let mut selected = None;
        for (index, member) in items.iter().enumerate() {
            let LexKind::ImplMember(parent) = member.kind else { continue };
            let text = &src[member.start..member.end];
            if !text.contains(&assoc.name) || !text.contains("type") { continue; }
            let decl = &items[parent as usize];
            let head = &src[decl.start..decl.end];
            if !head.contains(&tr.name) { continue; }
            let Some(Item { kind: ItemKind::Impl(params, Some((false, owner)), subject, _), .. }) = header(head) else { continue };
            if !matches!(owner.segs.as_slice(), [s] if s.name == tr.name && s.args.is_empty()) || !params.preds.is_empty() {
                continue;
            }
            let Ok(file) = parse_file(text) else { continue };
            let Some(ItemKind::Type(name, args, _, Some(rhs))) = file.items.first().map(|it| &it.kind) else { continue };
            if *name != assoc.name || !args.params.is_empty() { continue; }
            let subject_name = ty_compact(&subject);
            let output = ty_compact(rhs);
            let normalized = match params.params.as_slice() {
                [] if subject_name == ty_compact(base) => {
                    if output == "Self" { base.as_ref().clone() } else { rhs.clone() }
                }
                [GParam::Ty(param, bounds, _)] if (bounds.is_empty() || bounds.len() == 1 && relaxes_sized(bounds)) && subject_name == *param => {
                    if output == "Self" || output == *param { base.as_ref().clone() }
                    else if !type_mentions(rhs, param) { rhs.clone() }
                    else { continue }
                }
                [GParam::Ty(param, bounds, _)] if bounds.is_empty() => {
                    let (PTy::Path(None, pat), PTy::Path(None, actual)) = (&subject, base.as_ref()) else { continue };
                    let ([lhs], [input]) = (pat.segs.as_slice(), actual.segs.as_slice()) else { continue };
                    if lhs.name != input.name || !matches!(lhs.args.as_slice(), [crate::parse::GArg::Ty(t)] if ty_compact(t) == *param) {
                        continue;
                    }
                    let [crate::parse::GArg::Ty(arg)] = input.args.as_slice() else { continue };
                    if output == "Self" { base.as_ref().clone() }
                    else if output == *param { arg.clone() }
                    else if !type_mentions(rhs, param) { rhs.clone() }
                    else { continue }
                }
                _ => continue,
            };
            if selected.replace((normalized, parent as usize, index)).is_some() { return None; }
        }
        let (normalized, parent, index) = selected?;
        *ty = normalized;
        Some((summarize_with_projection(&item, None, true).ok()?, parent, index))
    }
    fn type_mentions(ty: &PTy, name: &str) -> bool {
        crate::parse::ty_text(ty).split(|c: char| !c.is_alphanumeric() && c != '_').any(|s| s == name || s == "Self")
    }
    let mut result = crate::fxhash::FxMap::default();
    for (i, it) in items.iter().enumerate() {
        if !matches!(it.kind, LexKind::ImplHeader) { continue; }
        let text = &src[it.start..it.end];
        if text.contains("::") && text.contains("as")
            && text.match_indices("for").any(|(at, _)| text[at + 3..].trim_start().starts_with('<'))
            && let Some(item) = header(text)
            && let Some(resolution) = resolve(src, items, item)
        {
            result.insert(i, resolution);
        }
    }
    result
}

/// Name a projected self type once the impl's trait arguments determine the projection's input.
/// `impl<L: Listener> Connected<Incoming<L>> for L::Addr` introduces a type parameter for
/// `Self` and binds `L: Listener<Addr = SelfType>` so normal impl matching can use the equality.
#[cold]
fn projected_impl_self(generics: &Generics, ty: &PTy) -> Option<(Generics, PTy)> {
    let PTy::Path(base, path) = ty else { return None };
    let (parameter, owner, member) = match base.as_deref() {
        None if !path.global => {
            let [parameter, member] = path.segs.as_slice() else { return None };
            (parameter, None, member)
        }
        Some(PTy::Path(None, base)) if !base.global => {
            let [parameter] = base.segs.as_slice() else { return None };
            let mut owner = path.clone();
            let member = path.segs.last()?;
            owner.segs.pop();
            (parameter, Some(owner), member)
        }
        _ => return None,
    };
    if !parameter.args.is_empty() || parameter.fn_args.is_some() || !member.args.is_empty() || member.fn_args.is_some() {
        return None;
    }
    let index = generics.params.iter().position(|param| matches!(param, GParam::Ty(name, ..) if *name == parameter.name))?;
    let identifies_parameter = |ty: &PTy| matches!(ty, PTy::Path(None, p) if !p.global
        && matches!(p.segs.as_slice(), [seg] if seg.name == parameter.name && seg.args.is_empty() && seg.fn_args.is_none()));
    let mut rewritten = generics.clone();
    let GParam::Ty(_, bounds, _) = &mut rewritten.params[index] else { return None };
    let mut owners = std::iter::once(bounds).chain(rewritten.preds.iter_mut().filter_map(|(ty, bounds)| {
        identifies_parameter(ty).then_some(bounds)
    })).flatten().filter_map(|bound| match bound {
        Bound::Trait(false, path) if path.segs.last().is_some_and(|seg| seg.fn_args.is_none())
            && owner.as_ref().is_none_or(|owner| path.global == owner.global
                && path.segs.iter().map(|seg| &seg.text).eq(owner.segs.iter().map(|seg| &seg.text))) => Some(path),
        _ => None,
    });
    let binding = owners.next()?.segs.last_mut()?;
    if owners.next().is_some() || binding.args.iter().any(|arg| matches!(arg, crate::parse::GArg::Bind(name, _) if *name == member.name)) {
        return None;
    }
    let mut fresh = PROJECTED_IMPL_SELF.to_string();
    while generics.params.iter().any(|p| matches!(p, GParam::Ty(n, ..) | GParam::Const(n, ..) if n == &fresh)) {
        fresh.push('_');
    }
    let new_self = PTy::Path(None, Path {
        global: false,
        call_origin: None,
        pos: path.pos,
        segs: vec![crate::parse::Seg { name: fresh.clone(), text: fresh.clone(), args: vec![], fn_args: None }],
    });
    let text = binding.text.trim_end();
    binding.text = match text.strip_suffix('>') {
        Some(prefix) => format!("{prefix}, {} = {fresh}>", member.name),
        None if binding.args.is_empty() => format!("{text}<{} = {fresh}>", member.name),
        None => return None,
    };
    binding.args.push(crate::parse::GArg::Bind(member.name.clone(), new_self.clone()));
    let written_self = ty_compact(ty);
    for (subject, _) in &mut rewritten.preds {
        if ty_compact(subject) == written_self {
            *subject = new_self.clone();
        }
    }
    rewritten.params.push(GParam::Ty(fresh, vec![], None));
    Some((rewritten, new_self))
}

/// [`summarize`] of an impl: inherent or of a trait, with the checks its header needs (E0207, coherence's inputs)
fn summarize_impl(sm: &mut Summary, g: &Generics, tr: &Option<(bool, Path)>, self_ty: &PTy, projected_self: bool) -> R<()> {
    if has_infer(self_ty) {
        return err("the placeholder `_` is not allowed within types on item signatures for implementations (E0121)");
    }
    if tr.is_some() && (matches!(self_ty, PTy::Path(Some(_), _)) || matches!(self_ty, PTy::Path(None, path) if path.segs.len() == 2))
        && let Some((generics, self_ty)) = projected_impl_self(g, self_ty)
    {
        return summarize_impl(sm, &generics, tr, &self_ty, true);
    }
    sm.hdr_regions = crate::regions::hdr_regions(g, Some(self_ty));
    // (the lifetimes the trait path writes as its arguments, as codes of the header's)
    if let (Some(r), Some((_, p))) = (sm.hdr_regions.as_mut(), tr.as_ref()) {
        let code = |l: &str| if l == "'static" { crate::types::R_STATIC } else { r.lts.iter().position(|x| x == l).map_or(crate::types::R_UNKNOWN, |i| i as u8) };
        let lts: Vec<u8> = p.segs.last().map(|s| s.args.iter().filter_map(|a| if let crate::parse::GArg::Lifetime(l) = a { Some(code(l)) } else { None }).collect()).unwrap_or_default();
        r.trait_lts = lts;
    }
    // (or the self type writes one: `impl Tr<S> for Option<&'static str>`)
    sm.impl_trait_lts = tr.as_ref().is_some_and(|(_, p)| crate::regions::path_names_lt(p) || crate::regions::names_lt(self_ty));
    sm.impl_head = tr.as_ref().filter(|(neg, _)| !*neg).and_then(|(_, p)| crate::regions::impl_head(g, self_ty, p));
    // (E0261: the header names only the lifetimes it declares; E0207: a lifetime parameter an associated type
    // names must be constrained by the self type or the trait)
    if crate::regions::generics_name_lt(g) || crate::regions::names_lt(self_ty) || tr.as_ref().is_some_and(|(_, p)| crate::regions::path_names_lt(p)) {
        let declared: Vec<&str> = g.params.iter().filter_map(|p| if let GParam::Lifetime(l) = p { Some(l.as_str()) } else { None }).collect();
        let mut used = vec![];
        named_lifetimes(self_ty, &mut used);
        if let Some((_, tp)) = tr {
            named_lifetimes(&PTy::Path(None, tp.clone()), &mut used);
        }
        // (constrained: written anywhere in the self type or the trait (`dyn Tr + 'a` too), or in the value an
        // associated type is bound to in a bound (`T: Tr<Ty = &'x ()>`, inline or in a where clause). Only
        // restricting it (`S: 'a`) does not constrain it)
        let constrained: Vec<String> = {
            let mut binds = vec![];
            let mut of_bounds = |bs: &[Bound]| {
                for b in bs {
                    if let Bound::Trait(_, p) = b {
                        for sg in &p.segs {
                            for a in &sg.args {
                                if let crate::parse::GArg::Bind(_, t) = a {
                                    binds.push(t.clone());
                                }
                            }
                        }
                    }
                }
            };
            for p in &g.params {
                if let GParam::Ty(_, bs, _) = p {
                    of_bounds(bs);
                }
            }
            for (_, bs) in &g.preds {
                of_bounds(bs);
            }
            let text = format!("{self_ty:?} {tr:?} {binds:?}");
            declared.iter().filter(|l| text.contains(&format!("\"{l}\""))).map(|l| l.to_string()).collect()
        };
        bound_lifetimes(g, &mut used);
        if let Some(l) = undeclared_lifetime(&used, &declared) {
            return Err(format!("use of undeclared lifetime name `{l}` (E0261)"));
        }
        if let Some(r) = &mut sm.hdr_regions {
            r.free = declared.iter().filter(|l| !constrained.iter().any(|x| x == *l)).map(|l| l.to_string()).collect();
            // (what the header's types imply, for its members' well-formedness; its declared bounds are
            // the owner's own)
            let mut k = crate::wf::Known::default();
            k.tparams = g.params.iter().filter_map(|p| if let GParam::Ty(n, _, _) = p { Some(n.clone()) } else { None }).collect();
            k.add_reference_outlives(g);
            k.implied(self_ty, 0);
            if let Some((_, tp)) = tr {
                for s in &tp.segs {
                    for a in &s.args {
                        if let crate::parse::GArg::Ty(t) = a {
                            k.implied(t, 0);
                        }
                    }
                }
            }
            r.wf_pairs = k.pairs;
            r.wf_vague = k.vague;
        }
    }
    if let Some((neg, tp)) = tr {
        if *neg {
            return err("negative impls are not supported");
        }
        let last = tp.segs.last().ok_or("unsupported trait path")?;
        sm.impl_trait = Some(last.name.clone());
        // (the trait's arguments `impl From<u8> for S`: Program tells two impls of the trait apart with them)
        // (`Self` in them is the impl's self type: `impl BitAndAssign<&Self> for S` is not `impl BitAndAssign for S`)
        let st = tysyn(self_ty, None).ok();
        let args: Option<Vec<TySyn>> = last
            .args
            .iter()
            .filter(|a| matches!(a, crate::parse::GArg::Ty(_) | crate::parse::GArg::Const(_)))
            .map(|a| match a {
                // (`impl Check<true> for S`: `true` / `false`, which the parser reads as a type path, is a const argument)
                crate::parse::GArg::Ty(t) => crate::ast_types::bool_arg(t).or_else(|| tysyn(t, st.as_ref()).ok()),
                crate::parse::GArg::Const(e) => crate::ast_types::const_arg_syn(e).ok(),
                _ => None,
            })
            .collect();
        sm.impl_trait_args = args.unwrap_or_default();
        // `impl PartialEq<[U; N]> for Vec<T>`: a comparison whose right-hand type differs from the self type keeps the type arguments in the trait name
        if (last.name == "PartialEq" || last.name == "PartialOrd") && !last.args.is_empty() {
            let rhs = compact(&last.text[last.name.len()..]);
            let selfs = ty_compact(self_ty);
            if rhs != format!("<{selfs}>") && rhs != "<Self>" {
                sm.impl_trait = Some(format!("{}{rhs}", last.name));
            }
        }
    }
    collect_generics(g, &mut sm.impl_generics, Some(&[]))?;
    hdr_assoc_preds(g, &mut sm.assoc_bounds, false);
    // (and those declared `?Sized`, which an impl for `&T` of the program's covers a `&str` / `&[T]` / `&dyn Tr` by (#144))
    sm.adt_unsized = adt_unsized(g);
    if let Some(name) = unconstrained_impl_type_param(g, tr.as_ref().map(|(_, path)| path), self_ty) {
        return Err(format!("the type parameter `{name}` is not constrained by the impl trait, self type, or predicates (E0207)"));
    }
    // `impl Add for &M`: held as M's method `__ref_add` (self is &M)
    // (`impl Tr for &&str`: every reference off, the methods `str::__ref___ref_m`, one `__ref_` a level)
    let mut self_path = self_ty;
    while let (PTy::Ref(_, _, i), true) = (self_path, tr.is_some()) {
        self_path = &**i;
    }
    if let (PTy::Tuple(v), true) = (self_path, tr.is_some()) {
        sm.impl_self = Some(format!("#tuple{}", v.len()));
        sm.impl_self_ty = Some(tysyn(self_ty, None)?);
        return Ok(());
    }
    // (`impl Tr for fn(A) -> B`: the methods of `__fnptr`)
    if matches!(self_path, PTy::Fn(..) | PTy::Ptr(..) | PTy::Never) && tr.is_some() {
        sm.impl_self = Some(match self_path {
            PTy::Fn(..) => "__fnptr",
            PTy::Ptr(..) => "__ptr",
            _ => "__never",
        }.to_string());
        sm.impl_self_ty = tysyn(self_ty, None).ok();
        return Ok(());
    }
    if matches!(self_path, PTy::Array(..) | PTy::Slice(_)) && tr.is_some() {
        sm.impl_self = Some(if matches!(self_path, PTy::Array(..)) { "__array" } else { "__slice" }.to_string());
        sm.impl_self_ty = Some(tysyn(self_ty, None)?);
        return Ok(());
    }
    // (`impl dyn Tr + 'a { .. }` / `impl X for dyn Tr`: the methods of `__dyn`)
    if let PTy::Dyn(bs) = self_path {
        let principal = bs.iter().find_map(|b| match b {
            Bound::Trait(_, p) => p.segs.last().map(|s| s.name.clone()),
            _ => None,
        });
        let mut names = vec![];
        ty_names(self_path, &mut names);
        if names.iter().any(|n| n == "Self") {
            return err("`Self` is not valid in the self type of an impl block");
        }
        if let (Some(t), Some(p)) = (sm.impl_trait.as_deref(), principal.as_deref()) {
            // (the object type itself, not a reference to it: `impl Tr for &mut (dyn Tr + 'a)` is an impl of its own)
            // E0371 checks the written object self type. A projection
            // that normalizes to it still uses ordinary vtable dispatch.
            if !projected_self && t == p && std::ptr::eq(self_path, self_ty) {
                return Err(format!("the object type `{}` automatically implements the trait `{t}` (E0371)", object_type_display(p, bs)));
            }
            if t == "Drop" {
                return err("the `Drop` trait may only be implemented for local structs, enums, and unions (E0120)");
            }
            if matches!(t, "Send" | "Sync" | "Unpin") {
                return Err(format!("cross-crate traits with a default impl, like `{t}`, can only be implemented for a struct/enum type, not `dyn {p}` (E0321)"));
            }
        }
        sm.impl_self = Some(format!("__dyn_{}", principal.unwrap_or_default()));
        sm.impl_self_ty = Some(tysyn(self_ty, None)?);
        return Ok(());
    }
    if matches!(self_path, PTy::Never) {
        if tr.is_none() && matches!(self_ty, PTy::Never) {
            sm.adt_err = Some("cannot define inherent `impl` for primitive types (E0390)".to_string());
        }
        sm.impl_self = Some("!".to_string());
        sm.impl_self_ty = Some(tysyn(self_ty, None)?);
        return Ok(());
    }
    let PTy::Path(None, tp) = self_path else {
        return err("unsupported impl self type");
    };
    // (`impl From<Domain> for c_int` / `for core::ffi::c_int`: a C type of core::ffi is its primitive, as in a
    // signature (socket2))
    let self_syn = tysyn(self_path, None)?;
    if let TySyn::Prim(t) = &self_syn
        && (tp.segs.len() != 1 || crate::ast_types::ffi_alias(&tp.segs[0].name).is_some())
    {
        sm.impl_self = Some(format!("{t:?}").to_lowercase());
        sm.impl_self_ty = Some(tysyn(self_ty, None)?);
        return Ok(());
    }
    if tp.segs.len() != 1 {
        // (`impl foo::Point` / `impl Tr for std::result::Result<O, E>`: the type the path names, as in a
        // signature)
        let (TySyn::Named(n) | TySyn::App(n, _)) = self_syn.clone() else {
            return err("unsupported impl self type");
        };
        // (`std::borrow::Cow<'a, str>`: __CowStr's, as above)
        let n = if n == "Cow" && matches!(&self_syn, TySyn::App(_, a) if matches!(a.as_slice(), [TySyn::Str])) { "__CowStr".to_string() } else { n };
        sm.impl_self = Some(n);
        sm.impl_self_ty = Some(tysyn(self_ty, None)?);
        sm.impl_self_path = true;
        return Ok(());
    }
    // (`impl From<Enc> for Cow<'a, str>`: the methods of the prelude's __CowStr, the type `Cow<str>` is, not of
    // `Cow<[T]>`'s Cow, which an `impl From<Dec> for Cow<'a, [u8]>` beside it has (#303))
    let cow_str = |n: &str| n == "Cow" && matches!(self_syn, TySyn::App(_, a) if matches!(a.as_slice(), [TySyn::Str]));
    if cow_str(&tp.segs[0].name) {
        sm.impl_self = Some("__CowStr".to_string());
        sm.impl_self_ty = Some(tysyn(self_ty, None)?);
        return Ok(());
    }
    sm.impl_self = Some(tp.segs[0].name.clone());
    sm.impl_self_ty = Some(tysyn(self_ty, None)?);
    Ok(())
}

/// Whether text holds name as a word of its own (not part of a longer identifier)
fn names_word(text: &str, name: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(name).any(|(i, _)| {
        !text[..i].chars().next_back().is_some_and(word) && !text[i + name.len()..].chars().next().is_some_and(word)
    })
}

/// Store a const fn's body and parameter types for the evaluator.
fn note_const_fn(item: &Item, sm: &mut Summary, fs: &PSig, name: &str, receiver: bool) {
    if item.init_text.is_empty() {
        return;
    }
    // (a fn generic over types whose body names none of them is one value for every argument: parking_lot's `const fn
    // const_mutex<T>(val: T) -> Mutex<T> { Mutex::const_new(<RawMutex as lock_api::RawMutex>::INIT, val) }`, of tokio's
    // `static ORPHAN_QUEUE`, #743)
    let type_params: Option<Vec<&str>> = fs.generics.params.iter().map(|g| match g {
        GParam::Lifetime(_) => Some(""),
        GParam::Ty(n, _, None) => Some(n.as_str()),
        _ => None,
    }).collect();
    // (and each is in the signature, so a call determines it: not `const fn foo<T>() -> isize`, whose `foo()` is E0282)
    let in_signature = |n: &str| fs.params.iter().any(|(_, t)| crate::regions::mentions_ty(t, n)) || fs.ret.as_ref().is_some_and(|t| crate::regions::mentions_ty(t, n));
    let body_free_of_params = type_params.as_ref().is_some_and(|ns| ns.iter().filter(|n| !n.is_empty()).all(|n| !names_word(&item.init_text, n) && in_signature(n)));
    if !fs.generics.params.is_empty() && !name.ends_with("#const-generic") && !name.ends_with("#const-record") && !body_free_of_params {
        return;
    }
    let ps: Option<Vec<String>> = fs.params.iter().map(|(p, _)| match p {
        Pat::Ident(false, _, n, None) => Some(n.clone()),
        Pat::Wild => Some("_".to_string()),
        _ => None,
    }).collect();
    let Some(mut ps) = ps else { return };
    // (`u8`, an alias, a primitive by its path, or a shared string argument)
    let tn = |t: &crate::parse::Ty| match t {
        crate::parse::Ty::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty() => p.segs[0].name.clone(),
        crate::parse::Ty::Path(None, p)
            if p.segs.len() == 3
                && matches!(p.segs[0].name.as_str(), "core" | "std")
                && p.segs[1].name == "primitive"
                && p.segs.iter().all(|s| s.args.is_empty()) =>
        {
            p.segs[2].name.clone()
        }
        crate::parse::Ty::Ref(_, false, inner)
            if matches!(inner.as_ref(), crate::parse::Ty::Path(None, p)
                if p.segs.len() == 1 && p.segs[0].name == "str" && p.segs[0].args.is_empty()) => "&str".to_string(),
        _ => String::new(),
    };
    if receiver {
        ps.insert(0, "self".to_string());
    }
    let pts = fs.params.iter().map(|(_, t)| tn(t)).map(|t| if type_params.as_ref().is_some_and(|ns| ns.contains(&t.as_str())) { String::new() } else { t }).collect();
    sm.const_fn_tys.push((name.to_string(), pts, fs.ret.as_ref().map_or(String::new(), tn)));
    sm.const_fns.push((name.to_string(), ps, item.init_text.clone()));
}

/// Keep const helpers that obtain a scalar from the trait bound of a unit value.
fn note_unit_const_fn(item: &Item, sm: &mut Summary, sig: &SigSyn, fs: &PSig, body: &Block, name: &str) {
    if !sig.is_const || sig.is_unsafe || sig.has_self || sig.impl_trait.is_some() || !sig.preds.is_empty()
        || !matches!(sig.params.as_slice(), [TySyn::Named(parameter)]
            if sig.generics.iter().any(|(name, bounds)| name == parameter && bounds.iter().any(|bound| bound.contains('<'))))
    {
        return;
    }
    let [(pattern, _)] = fs.params.as_slice() else { return };
    let parameter = match pattern {
        Pat::Ident(false, _, name, None) => name.as_str(),
        Pat::Wild => "_",
        _ => return,
    };
    let [Stmt::Expr(tail, false)] = body.stmts.as_slice() else { return };
    match tail {
        Expr::Path(None, path) if path.segs.len() == 2 => {}
        Expr::Call(callee, args) if matches!((&**callee, args.as_slice()),
            (Expr::Path(None, path), [Expr::Path(None, argument)])
                if path.segs.len() == 1 && matches!(argument.segs.as_slice(), [segment] if segment.name == parameter)) => {}
        _ => return,
    }
    sm.const_fns.push((format!("{name}#const-unit"), vec![parameter.to_string()], item.init_text.clone()));
}

/// [`summarize`] of a free fn with a body: its signature, and the closures in it
fn summarize_fn(item: &Item, sm: &mut Summary, fs: &PSig, body: &Block) -> R<()> {
    for (ty, _) in &fs.generics.preds {
        if let PTy::Array(_, len) = ty {
            if let Err(e) = check_const_block(len, &fs.generics) {
                sm.adt_err.get_or_insert(e);
            }
        }
    }
    let name = fs.name.clone();
    let no_mangle = has_attr(&item.attrs, "no_mangle");
    // The executable uses the root main directly as its native entry point.
    // A renamed module function has already received its flattened Rust name.
    let exported_symbol = if name != "main" || no_mangle { export_name(&item.attrs) } else { None };
    let export = exported_symbol.is_some() || no_mangle;
    // (`zustc --test`'s entry point, crate::test_harness: a `main` too. The program keeps it as the one, and
    //  the crate's own `main` as an ordinary function: sema::program)
    let entry = has_attr(&item.attrs, "zust_test_entry");
    // (a `main` that cannot be the program's (generic, with parameters, or another result) is summed up as an
    //  ordinary function: under `--test` the crate's `main` is one. sema::program reports it when it would be
    //  the entry. The summary does not depend on the rest of the crate, as it is cached by the item's text)
    let named_main = name == "main" && !export && !entry;
    let generic = named_main && !fs.generics.params.is_empty();
    concrete_tail(fs, body, None)?;
    let mut sig = parse_sig(fs, false, (named_main && !generic) || entry, None)?;
    sig.target_features = target_features(&item.attrs);
    sig.naked_win64 = fs.quals.iter().any(|q| q == "extern \"win64\"") && is_naked(&item.attrs);
    sig.async_no_suspend = fs.quals.iter().any(|qualifier| qualifier == "async") && !crate::ast_closure::may_suspend(body);
    let const_array = sig.is_const && matches!(sig.ret, TySyn::Array(..)) && !sig.generics.is_empty();
    if const_array && sig.generics.iter().all(|(_, bounds)| bounds.as_slice() == [CONST_GENERIC]) {
        note_const_fn(item, sm, fs, &format!("{name}#const-generic"), false);
    } else {
        note_const_fn(item, sm, fs, &name, false);
        if const_array && sig.params.iter().any(|ty| matches!(ty, TySyn::Array(..) | TySyn::Ref(false, _))) {
            note_const_fn(item, sm, fs, &format!("{name}#const-generic"), false);
        }
    }
    note_unit_const_fn(item, sm, &sig, fs, body, &name);
    // A scalar const fn can combine a type with a simple named
    // trait bound and integer const parameters, even without value
    // arguments (e.g. a limit check using an associated constant).
    // The evaluator checks the instantiated signature and bounds.
    if sig.is_const && !sig.is_unsafe && !sig.generics.is_empty() && !item.init_text.is_empty()
        && sig.preds.is_empty()
        && sig.generics.iter().all(|(_, bounds)| bounds.iter().all(|bound| {
            bound.starts_with(CONST_GENERIC) || !bound.contains(['<', '('])
        }))
        && let Some(parameters) = fs.params.iter().map(|(pattern, _)| match pattern {
            Pat::Ident(false, _, name, None) => Some(name.clone()),
            Pat::Wild => Some("_".to_string()),
            _ => None,
        }).collect::<Option<Vec<_>>>()
    {
        sm.const_fns.push((format!("{name}#const-scalar"), parameters, item.init_text.clone()));
    }
    check_exported_generics(item, &sig)?;
    let result_ret = matches!(&sig.ret, TySyn::App(n, _) if n == "Result");
    // Resolve the hidden type of an opaque termination result from
    // the body before checking its entry-point ABI.
    let termination = named_main && matches!(&fs.ret, Some(PTy::Impl(bounds))
        if bounds.iter().any(|b| matches!(b, Bound::Trait(false, path)
            if path.segs.last().is_some_and(|s| s.name == "Termination"))));
    let bad_main = named_main && (generic || !sig.params.is_empty() || (sig.ret != TySyn::Prim(Ty::Unit) && !result_ret && !termination));
    // (an `async fn main` cannot be the entry either (E0752): its symbol tells it from the others)
    let async_main = named_main && fs.quals.iter().any(|q| q == "async");
    if bad_main || async_main {
        sig.is_main = false;
        sig.symbol = if async_main { "_xmain.async".to_string() } else { format!("_x{name}") };
    }
    if entry && (!sig.params.is_empty() || sig.ret != TySyn::Prim(Ty::Unit)) {
        return err("`main` must be `fn main()`");
    }
    if export {
        sig.export = true;
        sig.symbol = exported_symbol.unwrap_or_else(|| name.clone());
    }
    if has_attr(&item.attrs, "panic_handler") {
        sig.panic_handler = true;
        if sig.ret != TySyn::Prim(Ty::Never) {
            return err("`#[panic_handler]` function must return `!`");
        }
    }
    lift_closures(fs, body, &name, &mut sig, None, sm)?;
    sm.fns.push((name, sig));
    Ok(())
}

/// Summary::const_slots of an associated constant of type t
fn const_slots(owner: Option<&Owner>, t: &PTy) -> Option<Box<Vec<u8>>> {
    let r = owner.and_then(|o| o.regions.as_deref());
    let tps: Vec<&str> = owner.map(|o| o.generics.iter().map(|g| g.0.as_str()).collect()).unwrap_or_default();
    let mut s = crate::regions::Slots {
        lts: r.map(|r| r.lts.clone()).unwrap_or_default(), tparams: tps, self_slots: r.map_or(&[], |r| r.self_slots.as_slice()),
        self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![],
    };
    let mut v = vec![];
    s.slots(t, false, &mut v);
    // (none: a type with no regions, unless it has `Self`'s)
    let follows = !v.iter().any(|&c| c == crate::types::R_UNKNOWN || crate::types::is_bound_code(c) || c == crate::types::R_FN);
    (follows && (!v.is_empty() || crate::regions::mentions_ty(t, "Self"))).then(|| Box::new(v))
}

/// [`summarize`] of a const with a type and a value
fn summarize_const(item: &Item, owner: Option<&Owner>, sm: &mut Summary, n: &String, t: &PTy) -> R<()> {
    if let Some(u) = unsized_value(t) {
        return Err(format!("the size for values of type `{u}` cannot be known at compilation time (E0277)"));
    }
    let name = match owner {
        Some(ow) => format!("{}::{}", ow.base, n),
        None => n.clone(),
    };
    // (an impl's whose type names the impl's lifetimes: its codes against them)
    // Self carries the impl's lifetime arguments even without a lifetime token in the declaration.
    if let Some(r) = owner.and_then(|o| o.regions.as_deref()).filter(|r| !r.lts.is_empty()
        && (crate::regions::names_lt(t) || crate::regions::mentions_ty(t, "Self"))) {
        let tps: Vec<&str> = owner.map(|o| o.generics.iter().map(|g| g.0.as_str()).collect()).unwrap_or_default();
        let mut s = crate::regions::Slots { lts: r.lts.clone(), tparams: tps, self_slots: &r.self_slots, self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![] };
        let mut v = vec![];
        s.slots(t, false, &mut v);
        if s.any && !v.contains(&crate::types::R_UNKNOWN) && v.iter().any(|&c| (c as usize) < r.lts.len()) {
            sm.const_regions.push((name.clone(), v));
        }
    }
    // A function pointer can require a static input even outside a generic impl.
    if matches!(t, PTy::Fn(..)) && sm.const_regions.is_empty() {
        let mut slots = crate::regions::Slots { lts: vec![], tparams: vec![], self_slots: &[], self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![] };
        let mut codes = vec![];
        slots.slots(t, false, &mut codes);
        if codes.contains(&crate::types::R_STATIC) && !codes.contains(&crate::types::R_UNKNOWN) {
            sm.const_regions.push((name.clone(), codes));
        }
    }
    if owner.is_some_and(|o| o.impl_trait.is_some()) {
        sm.const_slots = const_slots(owner, t);
    }
    let text_hash = || item.init_text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    let initializer = match owner {
        // (no closure in it, as with most constants (the prelude's `MIN`, `MAX`, ..): as it is, without making a
        // callback name)
        _ if !item.init_text.contains('|') => item.init_text.clone(),
        None => {
            // (an unnamed one's by its initializer, as the item is summarized from its own text (and kept by it): a
            // derive's `const _: fn() = || { .. };` assertions, several on one item (bytemuck's Zeroable and Pod),
            // each its own callback)
            let unnamed = format!("_{:x}", text_hash());
            initializer_callbacks(if name == "_" { &unnamed } else { &name }, &item.init_text, sm, None, &[])
        }
        // (an inherent impl's too: `const PLAIN: Self = Self { keep: |_| false, .. };` (ccusage's ReadPolicy). Named
        // by its initializer as well, since impls of one type for different arguments (`impl S<u8>`, `impl S<u16>`)
        // can each have a const of one name, with one initializer too (`|| size_of::<Self>()` of `impl S<u8>` and of
        // `impl S<u16>`: the impl's self type is in the name). The callback is a fn outside the impl: `Self` in it is
        // the impl's type, and a closure that names the impl's parameters is left as it was. Include the trait
        // in the callback's identity since two impls can declare identical constants on the same type)
        Some(o) if !o.is_trait => {
            let hidden: Vec<&str> = o.generics.iter().map(|g| g.0.as_str()).collect();
            let self_ty = if hidden.is_empty() { Some(&o.self_ty) } else { None };
            let hidden = if self_ty.is_some() { hidden } else { std::iter::once("Self").chain(hidden).collect() };
            // (and its arguments: `impl Tr<u8> for S` and `impl Tr<u16> for S`)
            let arguments = if o.trait_args.is_empty() { String::new() } else { format!("{:?}", o.trait_args) };
            let identity = format!("{:?} {:?}{arguments}", o.self_ty, o.impl_trait).bytes()
                .fold(text_hash(), |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
            initializer_callbacks(&format!("{}${n}${identity:x}", o.base), &item.init_text, sm, self_ty, &hidden)
        }
        Some(o) if matches!(t, PTy::Fn(..)) => {
            let hidden: Vec<_> = std::iter::once("Self").chain(o.generics.iter().map(|g| g.0.as_str())).collect();
            initializer_callbacks(&name, &item.init_text, sm, None, &hidden)
        }
        Some(_) => item.init_text.clone(),
    };
    let declared = tysyn(t, owner.map(|o| &o.self_ty))?;
    // Reject an invalid initializer before another declaration
    // tries to evaluate the constant as an array length.
    if let ItemKind::Const(_, _, Some(Expr::Binary(op, left, right, span))) = &item.kind {
        let message = match op.as_str() {
            "&&" | "||" if lit_discr(left) || lit_discr(right) => Some("expected `bool`, found number"),
            "<<" | ">>" | "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^"
                if matches!(declared, TySyn::Tuple(_)) && lit_discr(left) && lit_discr(right) =>
                    Some("expected tuple, found number"),
            _ => None,
        };
        if let Some(message) = message {
            return Err(format!("{}:{}: mismatched types: {message} (E0308)", span.at.line, span.at.col + 1));
        }
    }
    // A Self constructor denotes the impl's instantiation even when a
    // different instantiation of the same ADT is expected.
    if let Some(ow) = owner && let TySyn::App(base, args) = &ow.self_ty
        && let TySyn::App(other, expected) = &declared && base == other
        && args.iter().zip(expected).any(|(a, b)| matches!((a, b), (TySyn::Prim(x), TySyn::Prim(y)) if x != y))
        && let ItemKind::Const(_, _, Some(init)) = &item.kind
        && matches!(init, Expr::Call(f, _) if matches!(&**f, Expr::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "Self"))
    {
        let pos = crate::parse::expr_pos(init);
        return Err(format!("{}:{}: mismatched types: `Self` has different type arguments (E0308)", pos.line, pos.col + 1));
    }
    sm.consts.push((name, declared, initializer));
    Ok(())
}

/// [`summarize`] of a static
fn summarize_static(item: &Item, sm: &mut Summary, m: &bool, n: &String, t: &PTy) -> R<()> {
    let mut used = vec![];
    named_lifetimes(t, &mut used);
    if let Some(l) = undeclared_lifetime(&used, &[]) {
        return Err(format!("use of undeclared lifetime name `{l}` (E0261)"));
    }
    if let Some(u) = unsized_value(t) {
        return Err(format!("the size for values of type `{u}` cannot be known at compilation time (E0277)"));
    }
    let initializer = initializer_callbacks(n, &item.init_text, sm, None, &[]);
    sm.statics.push((n.clone(), tysyn(t, None)?, initializer, *m));
    Ok(())
}

pub const STATIC_CALLBACK_PREFIX: &str = "$static_callback$";
pub const STATIC_CALLBACK_MACRO: &str = "__zust_static_callback";

/// Give a captureless closure a callable body when an initializer needs a fn pointer. `self_ty`: what `Self` is in
/// it (an impl's const). A closure whose text has one of the words in `hidden` (names the callback's scope does not
/// have) keeps its place.
fn initializer_callbacks(name: &str, source: &str, sm: &mut Summary, self_ty: Option<&TySyn>, hidden: &[&str]) -> String {
    if !source.contains('|') { return source.to_string(); }
    let Ok((expression, ranges)) = crate::parse::parse_expr_with_closure_ranges(source) else { return source.to_string() };
    if ranges.is_empty() { return source.to_string(); }
    let block = Block { stmts: vec![Stmt::Expr(expression, false)], spos: Default::default() };
    let captures = ast_closure::local_closure_captures(&block, vec![]);
    let mut replacements = Vec::new();
    for (index, expression) in ast_closure::closures_of(&block).into_iter().enumerate() {
        let Expr::Closure(_, params, result, _, position) = expression else { continue };
        if captures.get(&position).is_none_or(|captures| !captures.vars.is_empty() || !captures.fake_reads.is_empty())
        {
            continue;
        }
        let Some((_, range)) = ranges.iter().find(|(at, _)| *at == position) else { continue };
        let names_word = |word: &str| {
            let text = &source[range.clone()];
            let part = |c: char| c.is_alphanumeric() || c == '_';
            text.match_indices(word).any(|(i, _)| !text[..i].ends_with(part) && !text[i + word.len()..].starts_with(part))
        };
        if hidden.iter().any(|word| names_word(word)) {
            continue;
        }
        if ranges.iter().any(|(_, other)| (other.start != range.start || other.end != range.end)
            && (other.start <= range.start && other.end >= range.end || range.start <= other.start && range.end >= other.end))
        {
            continue;
        }
        let callback = format!("{STATIC_CALLBACK_PREFIX}{index}${name}");
        let mut generics = Vec::new();
        let mut callback_type = |written: Option<&PTy>, parameter: String| -> Option<TySyn> {
            match written {
                None | Some(PTy::Infer) => {
                    generics.push((parameter.clone(), vec![]));
                    Some(TySyn::Named(parameter))
                }
                Some(written) if !crate::regions::names_lt(written) => tysyn(written, self_ty).ok(),
                Some(_) => None,
            }
        };
        let Some(parameters) = params.iter().enumerate().map(|(index, (_, written))| {
            callback_type(written.as_ref(), format!("__CallbackParam{index}"))
        }).collect::<Option<Vec<_>>>() else { continue };
        let Some(result) = callback_type(result.as_deref(), "__CallbackResult".into()) else { continue };
        let sig = SigSyn {
            params: parameters,
            ret: result,
            generics,
            symbol: format!("_x{name}.callback{index}"),
            has_body: true,
            self_ty: self_ty.cloned(),
            ..Default::default()
        };
        sm.fns.push((callback.clone(), sig));
        replacements.push((range.clone(), format!("{STATIC_CALLBACK_MACRO}!({callback:?})")));
    }
    let mut initializer = source.to_string();
    replacements.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    for (range, replacement) in replacements {
        initializer.replace_range(range, &replacement);
    }
    initializer
}

/// [`summarize`] of an `extern` block's fns and statics
fn summarize_extern(sm: &mut Summary, items: &[Item], rust_abi: bool) -> R<()> {
    // (E0428: two foreign items of one name in the value namespace, at the second's start, its `pub` included)
    let mut names: Vec<&str> = vec![];
    for fi in items {
        let n = match &fi.kind {
            ItemKind::Fn(fs, _) => fs.name.as_str(),
            ItemKind::Static(_, n, ..) => n.as_str(),
            _ => continue,
        };
        if names.contains(&n) {
            return Err(format!("{}:1: the name `{n}` is defined multiple times (E0428)", fi.line));
        }
        names.push(n);
    }
    for fi in items {
        // (`static X: T;`: the symbol X (or its link_name) of what the program links with)
        if let ItemKind::Static(m, n, t, _) = &fi.kind {
            let sym = link_name(&fi.attrs).unwrap_or_else(|| n.clone());
            let at = |m: &str| format!("{}:1: {m}", fi.line);
            if sym.starts_with("__enzyme_") {
                return Err(at("linking to Enzyme intrinsics is experimental"));
            }
            if fi.attrs.iter().any(|a| compact(a).starts_with("#[linkage")) {
                return Err(at("the `linkage` attribute is experimental and not portable"));
            }
            if matches!(t, crate::parse::Ty::Infer) {
                return Err(at("the placeholder `_` is not allowed within types on item signatures for static items (E0121)"));
            }
            if let Some(u) = unsized_value(t) {
                return Err(at(&format!("the size for values of type `{u}` cannot be known at compilation time (E0277)")));
            }
            if matches!(t, crate::parse::Ty::Never) {
                return Err(at("static of uninhabited type"));
            }
            sm.statics.push((n.clone(), tysyn(t, None)?, format!("{}{} {sym}", crate::parse::EXTERN_STATIC_SYM, fi.line), *m));
            continue;
        }
        let ItemKind::Fn(fs, None) = &fi.kind else {
            // (a fn with a body: what a foreign fn may not have)
            if matches!(fi.kind, ItemKind::Fn(_, Some(_))) {
                return Err(format!("{}:1: incorrect function inside `extern` block", fi.line));
            }
            if matches!(fi.kind, ItemKind::Const(..)) {
                return Err(format!("{}:1: extern items cannot be `const`", fi.line));
            }
            return err("only fns and statics are supported in extern blocks");
        };
        if fs.quals.iter().any(|qualifier| qualifier == "const") {
            return Err(format!("{}:1: functions in `extern` blocks cannot have `const` qualifier", fi.line));
        }
        if link_name(&fi.attrs).unwrap_or_else(|| fs.name.clone()).starts_with("__enzyme_") {
            return Err(format!("{}:1: linking to Enzyme intrinsics is experimental", fi.line));
        }
        if fi.attrs.iter().any(|a| compact(a).starts_with("#[linkage")) {
            return Err(format!("{}:1: the `linkage` attribute is experimental and not portable", fi.line));
        }
        // (an error at the fn's line in the block)
        let mut sig = parse_sig(fs, true, false, None).map_err(|e| if e.starts_with(|c: char| c.is_ascii_digit()) { e } else { format!("{}:1: {e}", fi.line) })?;
        if rust_abi && sig.variadic {
            return Err(format!("{}:1: C-variadic functions with the Rust calling convention are not supported (E0045)", fi.line));
        }
        sig.extern_rust = rust_abi;
        sig.track_caller = rust_abi && has_attr(&fi.attrs, "track_caller");
        if let Some(l) = link_name(&fi.attrs) {
            sig.symbol = l;
        }
        sm.fns.push((fs.name.clone(), sig));
    }
    Ok(())
}

fn summarize_derives(item: &Item, sm: &mut Summary, sn: &String, g: &Generics) -> R<()> {
    let d = derive_names(&item.attrs);
    if !d.is_empty() {
        // The generated impl names the item with its generic arguments.
        // A type parameter in that impl can shadow the generated path.
        if g.params.iter().any(|param| matches!(param, GParam::Ty(name, ..) if name == sn))
            && d.iter().any(|name| matches!(name.as_str(), "Debug" | "Clone" | "Copy" | "PartialEq" | "Eq" | "Default" | "Hash" | "PartialOrd" | "Ord"))
        {
            return Err(format!("{}:{}: type arguments are not allowed on type parameter `{sn}` (E0109)", item.line, item.col + 1));
        }
        sm.derives.push((sn.clone(), d));
    }
    Ok(())
}

/// [`summarize`] of an enum: its variants, layout attributes, generics and derives
fn summarize_enum(item: &Item, sm: &mut Summary, sn: &String, g: &Generics, vars: &Vec<(String, Fields, Option<Expr>)>) -> R<()> {
    let repr = int_repr(&item.attrs);
    {
        let mut tys: Vec<&PTy> = vec![];
        for (_, f, _) in vars {
            match f {
                Fields::Named(v) => tys.extend(v.iter().map(|x| &x.1)),
                Fields::Tuple(v) => tys.extend(v.iter()),
                Fields::Unit => {}
            }
        }
        // (rustc's inference of outlives requirements, which stops at an overflow, comes before the parameters' uses)
        sm.adt_err = match adt_checks(&item.attrs, g, &tys, false, vars.len()) {
            Err(e) if !e.ends_with("is never used") => Some(e),
            r => implied_overflow(item, sn, g, &tys).or(r.err()),
        }
        .or_else(|| static_fields(g, &tys));
        if let Some(e) = sm.adt_err.clone().filter(|e| e.ends_with("(E0106)")) {
            sm.adt_err = Some(format!("\u{1}&\u{1}{e}"));
        }
        // (an undeclared lifetime: at the line it is first written on)
        if let Some(e) = sm.adt_err.as_ref().filter(|e| e.ends_with("(E0261)")) {
            if let Some(l) = e.split('`').nth(1) {
                sm.adt_err = Some(format!("\u{1}{l}\u{1}{e}"));
            }
        }
        if let Some(r) = repr.clone() {
            sm.reprs.push((sn.clone(), r));
        }
        for r in layout_reprs(&item.attrs)? {
            sm.reprs.push((sn.clone(), r));
        }
    }
    sm.adt_generics = adt_params(g)?;
    sm.adt_defaults = adt_defaults(g, &sm.adt_generics, None)?;
    sm.adt_bounds = adt_bounds(g);
    sm.adt_signature_bounds = adt_signature_bounds(g);
    sm.adt_unsized = adt_unsized(g);
    {
        let tys: Vec<&PTy> = vars.iter().flat_map(|(_, f, _)| match f {
            Fields::Unit => vec![],
            Fields::Tuple(v) => v.iter().collect(),
            Fields::Named(v) => v.iter().map(|x| &x.1).collect(),
        }).collect();
        sm.adt_regions = crate::regions::adt_regions(g, &tys);
    }
    let selft = self_of(sn, &sm.adt_generics);
    let mut vs = Vec::new();
    for (vn, fields, d) in vars {
        let (kind, fs) = match fields {
            Fields::Unit => (VariantKind::Unit, Vec::new()),
            Fields::Tuple(v) => {
                let mut fs = Vec::new();
                for (i, t) in v.iter().enumerate() {
                    fs.push((i.to_string(), adt_field_type(g, t, &selft)?));
                }
                (VariantKind::Tuple, fs)
            }
            Fields::Named(v) => {
                let mut fs = Vec::new();
                for (n, t) in v {
                    fs.push((n.clone(), adt_field_type(g, t, &selft)?));
                }
                (VariantKind::Struct, fs)
            }
        };
        if let Some(Expr::Macro(path, _, _)) = d
            && path.segs.last().is_some_and(|s| matches!(s.name.as_str(), "assert" | "assert_eq" | "assert_ne" | "println" | "print" | "eprintln" | "eprint"))
        {
            return Err(format!("{}:{}: mismatched types: expected integer discriminant, found `()` (E0308)", path.pos.line, path.pos.col + 1));
        }
        // Projecting a literal from a tuple of literals and capture-free
        // closures need not call the closures. Do not skip other computations.
        let d = d.as_ref().map(|e| {
            if let Expr::Field(base, index, _) = e && let Expr::Tuple(fields) = &**base
                && let Ok(k) = index.parse::<usize>() && let Some(value) = fields.get(k)
                && fields.iter().all(|f| lit_discr(f) || matches!(f, Expr::Closure(_, _, None, body, _)
                    if matches!(&**body, Expr::Block(None, _, b) if b.stmts.is_empty())))
            {
                return value;
            }
            e
        });
        if let Some(Expr::Unary(op, operand, pos)) = d && op == "-" && lit_discr(operand)
            && let Some(ty) = repr.as_deref().filter(|r| r.starts_with('u'))
        {
            return Err(format!("{}:{}: cannot apply unary operator `-` to type `{ty}` (E0600)", pos.start.line, pos.start.col + 1));
        }
        let mut discr_src = String::new();
        let discr = match d {
            None => None,
            // (a literal here; an expression with an operator or a cast is Program's typed evaluator's:
            // `A = (300u32 as u8) as u16` is 44, which an untyped fold would read as 300)
            Some(e) => match if lit_discr(e) && !matches!(repr.as_deref(), Some("u128" | "i128")) { const_int(e) } else { err("not a literal") } {
                Ok(v) => Some(v),
                // (`Bar = QUUX` / `Y = Foo::X as isize - 3`: Program evaluates it with the constants)
                Err(er) => {
                    // (a block's tail, `unsafe` or not: `A = unsafe { 1 + 2 }`)
                    // (through parentheses too: `A = (unsafe { 1 + 2 })`)
                    let mut x = e;
                    loop {
                        x = match x {
                            Expr::Paren(i) => i,
                            Expr::Block(None, _, b) => match &b.stmts[..] {
                                [crate::parse::Stmt::Expr(t, false)] => t,
                                _ => break,
                            },
                            _ => break,
                        };
                    }
                    // (at the discriminant, as rustc: `A = || {}` on the variant's line)
                    discr_src = repeated_ref_discriminant(x).or_else(|| crate::ast_types::const_expr_text(x))
                        .ok_or_else(|| crate::parse::err_at_expr(x, &er))?;
                    Some(0)
                }
            },
        };
        let is_default = item.enum_default == Some(vs.len());
        vs.push(VariantSyn { name: vn.clone(), kind: kind, fields: fs, discr: discr, discr_src, is_default });
    }
    sm.adt_field_bounds = adt_field_bounds(g, vs.iter().flat_map(|variant| variant.fields.iter().map(|(_, ty)| ty)));
    summarize_derives(item, sm, sn, g)?;
    sm.enums.push((sn.clone(), vs));
    Ok(())
}

// Keep the borrow in a dereferenced array repeat, so the evaluator can verify
// the referent, length and index independently.
fn repeated_ref_discriminant(e: &Expr) -> Option<String> {
    fn unparen(mut e: &Expr) -> &Expr {
        while let Expr::Paren(inner) = e {
            e = inner;
        }
        e
    }
    fn atom(e: &Expr) -> Option<String> {
        let e = unparen(e);
        match e {
            Expr::Lit(..) => crate::ast_types::const_expr_text(e),
            Expr::Path(None, p) if !p.global && p.segs.len() == 1 => crate::ast_types::const_expr_text(e),
            _ => None,
        }
    }
    let Expr::Unary(op, operand, _) = e else { return None };
    if op != "*" {
        return None;
    }
    let Expr::Index(base, index, _) = unparen(operand) else { return None };
    let Expr::Repeat(value, length) = unparen(base) else { return None };
    let Expr::Ref(false, referent) = unparen(value) else { return None };
    Some(format!("(*[&{}; {}][{}])", atom(referent)?, atom(length)?, atom(index)?))
}

/// [`summarize`] of a struct or a union: its fields, layout attributes, generics and derives
fn summarize_struct(item: &Item, sm: &mut Summary, sn: &String, g: &Generics, fields: &Fields) -> R<()> {
    let union = matches!(item.kind, ItemKind::Union(..));
    {
        let tys: Vec<&PTy> = match fields {
            Fields::Named(v) => v.iter().map(|x| &x.1).collect(),
            Fields::Tuple(v) => v.iter().collect(),
            Fields::Unit => vec![],
        };
        // A direct size_of query creates a layout cycle through
        // the array length. Point at the query, before layout walks the
        // dependency as though the struct were held by value.
        for ty in &tys {
            if let PTy::Array(_, len) = ty && let Expr::Call(callee, args) = &**len && args.is_empty()
                && let Expr::Path(None, p) = &**callee
                && let [root, mem, query] = p.segs.as_slice()
                && matches!(root.name.as_str(), "core" | "std") && mem.name == "mem" && query.name == "size_of"
                && let [crate::parse::GArg::Ty(PTy::Path(None, target))] = query.args.as_slice()
                && matches!(target.segs.as_slice(), [name] if name.name == *sn || name.name == "Self")
            {
                return Err(format!("{}:{}: cycle detected when evaluating type-level constant (E0391)", p.pos.line, p.pos.col + 1));
            }
        }
        if union && matches!(fields, Fields::Tuple(_)) {
            return err("tuple unions are not allowed");
        }
        // (PhantomData itself is the one type whose parameter needs no use)
        // (rustc's inference of outlives requirements, which stops at an overflow, comes before the parameters' uses)
        sm.adt_err = match adt_checks(&item.attrs, g, &tys, union, tys.len()) {
            Err(e) if !e.ends_with("is never used") => Some(e),
            r => implied_overflow(item, sn, g, &tys).or(r.err()),
        }
        .or_else(|| static_fields(g, &tys));
        // (an unsized element: at its field's line, which the driver finds by the field's name)
        // (an undeclared lifetime: at the line it is first written on)
        if let Some(e) = sm.adt_err.as_ref().filter(|e| e.ends_with("(E0261)")) {
            if let Some(l) = e.split('`').nth(1) {
                sm.adt_err = Some(format!("\u{1}{l}\u{1}{e}"));
            }
        }
        // (a missing lifetime: at the field it is missing in (named), or at the first `&`)
        if let Some(e) = sm.adt_err.clone().filter(|e| e.ends_with("(E0106)")) {
            let at = match fields {
                Fields::Named(v) => v.iter().find(|x| lifetime_positions(&x.1).0 > 0 || anon_dyn(&x.1)).map(|x| x.0.clone()),
                _ => None,
            };
            sm.adt_err = Some(format!("\u{1}{}\u{1}{e}", at.unwrap_or_else(|| "&".to_string())));
        }
        if let (Some(e), Fields::Named(v)) = (&sm.adt_err, fields) {
            if e.ends_with("(E0277)") {
                if let Some((n, _)) = v.iter().find(|x| unsized_elem(&x.1).is_some()) {
                    sm.adt_err = Some(format!("\u{1}{n}\u{1}{e}"));
                }
            }
        }
    }
    if union {
        sm.unions.push(sn.clone());
    } else if matches!(fields, Fields::Unit) {
        sm.unit = true;
    }
    for r in layout_reprs(&item.attrs)? {
        sm.reprs.push((sn.clone(), r));
    }
    sm.adt_generics = adt_params(g)?;
    sm.adt_defaults = adt_defaults(g, &sm.adt_generics, None)?;
    sm.adt_bounds = adt_bounds(g);
    sm.adt_signature_bounds = adt_signature_bounds(g);
    sm.adt_unsized = adt_unsized(g);
    {
        let tys: Vec<&PTy> = match fields {
            Fields::Named(v) => v.iter().map(|x| &x.1).collect(),
            Fields::Tuple(v) => v.iter().collect(),
            Fields::Unit => vec![],
        };
        sm.adt_regions = crate::regions::adt_regions(g, &tys);
    }
    let selft = self_of(sn, &sm.adt_generics);
    let mut fs = Vec::new();
    match fields {
        Fields::Named(v) => {
            for (n, t) in v {
                fs.push((n.clone(), adt_field_type(g, t, &selft)?));
            }
        }
        Fields::Tuple(v) => {
            for (i, t) in v.iter().enumerate() {
                fs.push((i.to_string(), adt_field_type(g, t, &selft)?));
            }
        }
        Fields::Unit => {}
    }
    summarize_derives(item, sm, sn, g)?;
    sm.adt_field_bounds = adt_field_bounds(g, fs.iter().map(|(_, ty)| ty));
    sm.structs.push((sn.clone(), fs));
    Ok(())
}

/// The name of a trait's method (its member's text) whose result has an `impl Trait` in it, or that is an `async
/// fn`: an impl's result there is the value of a hidden associated type of the trait (unconstrained-lt)
pub fn rpitit_method(text: &str) -> Option<String> {
    let f = crate::parse::parse_trait_member(text).ok()?;
    let Some(Item { kind: ItemKind::Fn(fs, _), .. }) = f.items.first() else { return None };
    (fs.quals.iter().any(|q| q == "async") || fs.ret.as_ref().is_some_and(nested_impl)).then(|| fs.name.clone())
}

/// The lifetime of `free` (the impl's lifetime parameters nothing constrains, RImplSyn::free) that the result of an
/// impl's method (its member's text) of one of `names` (rpitit_method's) captures: one it names (`fn test() -> &'a
/// ()`), else the first when it is an `impl Trait` or an `async fn`'s, which capture every lifetime in scope
pub fn rpitit_captured<'f>(text: &str, names: &[String], free: &'f [String]) -> Option<&'f str> {
    let f = parse_file(text).ok()?;
    let Some(Item { kind: ItemKind::Fn(fs, Some(_)), .. }) = f.items.first() else { return None };
    if !names.contains(&fs.name) {
        return None;
    }
    if fs.quals.iter().any(|q| q == "async") || fs.ret.as_ref().is_some_and(nested_impl) {
        return free.first().map(String::as_str);
    }
    let mut used = vec![];
    named_lifetimes_deep(fs.ret.as_ref()?, &mut used, 0);
    free.iter().find(|l| used.contains(l)).map(String::as_str)
}

/// Parses and summarizes one lexer item (front.rs's parse_and_summarize)
/// The std marker traits that take no arguments, whose names a `<` right after makes E0107 in a bound (Summary::marker_args)
pub const MARKER_TRAITS: [&str; 5] = ["Copy", "Send", "Sync", "Sized", "Unpin"];

/// Summary::marker_args of an item's text: a fn's signature (not its body, where no bound is written), any other item
/// whole. One pass over its bytes, at each `<` after a name's last letter (they end in `y`, `d`, `c` or `n`)
pub fn marker_args(text: &str, in_fn: bool) -> u8 {
    let b = text.as_bytes();
    let at = |k: usize, j: usize| b[..k].ends_with(MARKER_TRAITS[j].as_bytes()) as u8;
    let mut m = 0;
    for k in 1..b.len() {
        match b[k] {
            b'{' if in_fn => break,
            // (`Option<` and `Vec<`, common, end in one of the letters too)
            b'<' => {
                m |= match b[k - 1] {
                    b'y' => at(k, 0),
                    b'd' => at(k, 1) << 1 | at(k, 3) << 3,
                    b'c' => at(k, 2) << 2,
                    b'n' => at(k, 4) << 4,
                    _ => 0,
                }
            }
            _ => {}
        }
    }
    m
}

/// The type and operation of a const layout helper using a standard intrinsic.
pub fn const_layout_intrinsic<'a>(body: &'a Block, source: &str) -> Option<(&'a PTy, bool, bool)> {
    let [Stmt::Expr(Expr::Call(callee, args), false)] = body.stmts.as_slice() else { return None };
    let Expr::Path(None, path) = callee.as_ref() else { return None };
    let (query, bare) = match path.segs.as_slice() {
        [query] if !path.global => (query, true),
        [module, query] if module.name == "mem" && module.args.is_empty() && !path.global => (query, true),
        // The parser normalizes core/std paths. Require the absolute path in the source.
        [root, module, query] if matches!(root.name.as_str(), "core" | "std") && module.name == "mem"
            && root.args.is_empty() && module.args.is_empty()
            && (source.starts_with("{ :: core :: mem :: ") || source.starts_with("{ :: std :: mem :: ")) => (query, false),
        _ => return None,
    };
    if !args.is_empty() || !matches!(query.name.as_str(), "size_of" | "align_of") {
        return None;
    }
    let [crate::parse::GArg::Ty(ty)] = query.args.as_slice() else { return None };
    Some((ty, query.name == "align_of", bare))
}

/// The result type parameter, optional array length, operation and shadowing check.
pub fn fn_pointer_layout<'a>(body: &'a Block, source: &str) -> Option<(&'a str, Option<&'a str>, bool, bool)> {
    let (ty, align, bare) = const_layout_intrinsic(body, source)?;
    let name = |path: &Path| !path.global && matches!(path.segs.as_slice(), [segment] if segment.args.is_empty());
    let (element, count) = match ty {
        PTy::Array(element, length) => {
            let Expr::Path(None, length) = length.as_ref() else { return None };
            if !name(length) { return None; }
            (element.as_ref(), Some(length.segs[0].name.as_str()))
        }
        ty => (ty, None),
    };
    let PTy::Path(None, element) = element else { return None };
    name(element).then(|| (&*element.segs[0].name, count, align, bare))
}

/// The inherent constructor called by a single-expression const forwarding function.
pub fn const_forwarded_constructor(body: &Block) -> Option<&Path> {
    let [Stmt::Expr(Expr::Call(callee, args), false)] = body.stmts.as_slice() else { return None };
    let Expr::Path(None, path) = callee.as_ref() else { return None };
    (!path.global && args.is_empty() && path.segs.len() == 2
        && path.segs.iter().all(|segment| segment.args.is_empty())).then_some(path)
}

pub fn parse_and_summarize(src: &str, it: &SrcItem, owner: Option<&Owner>) -> R<Summary> {
    let mut sm = summarize_item(src, it, owner)?;
    let in_fn = !sm.fns.is_empty() && sm.structs.is_empty() && sm.enums.is_empty() && sm.unions.is_empty();
    sm.marker_args = marker_args(&src[it.start..it.end], in_fn);
    Ok(sm)
}

fn summarize_item(src: &str, it: &SrcItem, owner: Option<&Owner>) -> R<Summary> {
    let text = &src[it.start..it.end];
    if let LexKind::InnerAttr = it.kind {
        return Ok(Summary::default());
    }
    let text = match it.kind {
        LexKind::ImplHeader | LexKind::TraitHeader => format!("{text}}}"),
        _ => text.to_string(),
    };
    let f = if matches!(it.kind, LexKind::TraitMember(_)) { crate::parse::parse_trait_member(&text)? } else { parse_file(&text)? };
    // (`for<`, also with spaces or a line break before the `<`)
    let hrtb = text.match_indices("for").any(|(i, _)| text[i + 3..].trim_start().starts_with('<'));
    HRTB_TEXT.with(|c| c.set(hrtb));
    // (read only where a `for<..>` is: hr_outlives_preds)
    STATIC_TEXT.with(|c| c.set(hrtb && text.contains("'static")));
    let Some(item) = f.items.first() else { return Ok(Summary::default()) };
    if let ItemKind::Macro(path, group) = &item.kind
        && match path.segs.as_slice() {
            [name] => !path.global && name.name == "compile_error",
            [root, name] => matches!(root.name.as_str(), "core" | "std") && name.name == "compile_error",
            _ => false,
        }
    {
        let args = crate::macro_text::macro_arg_texts(group);
        let message = match args.as_slice() {
            [message] => crate::macro_text::literal_string(message.trim())
                .unwrap_or_else(|| "argument must be a string literal".into()),
            _ => "compile_error! takes 1 argument".into(),
        };
        return Err(crate::wf::at((Some(path.pos), message)));
    }
    // Associated types and methods share the enclosing trait or impl's
    // parameter namespace, even when the method has no default body.
    if let (ItemKind::Type(_, g, ..) | ItemKind::Fn(PSig { generics: g, .. }, _), Some(ow)) = (&item.kind, owner) {
        let lts: &[String] = ow.regions.as_ref().map(|r| r.lts.as_slice()).unwrap_or(&[]);
        for p in &g.params {
            match p {
                GParam::Lifetime(l) if lts.iter().any(|x| x == l) => {
                    return Err(format!("lifetime name `{l}` shadows a lifetime name that is already in scope (E0496)"));
                }
                GParam::Ty(n, ..) | GParam::Const(n, ..) if n != "Self" && ow.generics.iter().any(|x| x.0 == *n) => {
                    return Err(format!("the name `{n}` is already used for a generic parameter in this item's generic parameters (E0403)"));
                }
                _ => {}
            }
        }
    }
    if let LexKind::TraitMember(_) = it.kind {
        let ow = owner.ok_or("trait member without trait")?;
        match &item.kind {
            // `type Item: Clone;` (an associated type declaration): its bounds (a binding `dyn Tr<Item = T>` must meet them)
            // (one without bounds too: a `dyn Tr` must bind every associated type the trait leaves without a
            // default (E0191))
            ItemKind::Type(n, g, bs, None) => {
                let mut names = bound_names(bs)?;
                if !relaxes_sized(bs) && !names.iter().any(|name| name == "Sized") {
                    names.push("Sized".to_owned());
                }
                // (a generic associated type's own parameter named as a primitive (`type A<u32>: Deref<Target =
                // u32>`): the parameter, renamed `u32_` in its bounds so that no reader takes it for the primitive;
                // `core::primitive::u32`, after a `::`, stays the primitive)
                for p in &g.params {
                    if let GParam::Ty(pn, ..) = p && PRIM_NAMES.contains(&pn.as_str()) {
                        for name in &mut names {
                            *name = rename_word(name, pn, &format!("{pn}_"));
                        }
                    }
                }
                // (and its lifetime bounds (`type Output: 'a;`): `'static`, or the trait's lifetime parameter by its
                // place, `'0` for the first (a placeholder's associated type outlives it, regionck))
                for b in bs {
                    if let Bound::Lifetime(l) = b {
                        let lts = ow.regions.as_deref().map(|r| r.lts.as_slice()).unwrap_or(&[]);
                        match lts.iter().position(|x| x == l) {
                            _ if l == "'static" => names.push(l.clone()),
                            Some(i) => names.push(format!("'{i}")),
                            None => {}
                        }
                    }
                }
                let mut sm = Summary::default();
                sm.assoc_bounds.push((ow.base.clone(), n.clone(), names));
                // (a generic associated type, `type A<'a>;`: marked, as its projections an error shows with their
                // arguments, `<T as Tr>::A<'a>` (Program::gat_declared))
                if !g.params.is_empty() {
                    sm.assoc_bounds.push((ow.base.clone(), n.clone(), vec!["#gatdecl".to_string()]));
                }
                return Ok(sm);
            }
            ItemKind::Type(name, ..) => {
                let mut sm = Summary::default();
                sm.trait_generics.push((crate::types::DEFAULT_ASSOC_TYPE.to_string(), vec![ow.base.clone(), name.clone()]));
                return Ok(sm);
            }
            // `const K: i32 = 3;` (with a default, a const named `Trait::K`)
            ItemKind::Const(n, t, e) => {
                let mut sm = Summary::default();
                if matches!(t, Some(crate::parse::Ty::Path(None, tp)) if tp.segs.len() == 1 && tp.segs[0].name == "Self" && tp.segs[0].args.is_empty()) {
                    sm.self_consts.push(format!("{}::{}", ow.base, n));
                }
                // (`Self` as itself: each impl's self type, Program::check_associated_constant_types)
                if let Some(t) = t.as_ref().and_then(|t| tysyn(t, Some(&ow.self_ty)).ok()) {
                    sm.assoc_const_decl = Some(Box::new((n.clone(), t)));
                }
                if let Some(t) = t {
                    sm.const_slots = const_slots(Some(ow), t);
                }
                if let (Some(t), Some(_)) = (t, e) {
                    if matches!(t, PTy::Fn(..)) {
                        summarize_const(item, Some(ow), &mut sm, n, t)?;
                    } else {
                        sm.consts.push((format!("{}::{}", ow.base, n), tysyn(t, None)?, item.init_text.clone()));
                    }
                }
                return Ok(sm);
            }
            ItemKind::Fn(fs, body) => {
                let mut sig = parse_sig(fs, false, false, Some(ow))?;
                sig.target_features = target_features(&item.attrs);
                sig.naked_win64 = fs.quals.iter().any(|q| q == "extern \"win64\"") && is_naked(&item.attrs);
                sig.async_no_suspend = fs.quals.iter().any(|qualifier| qualifier == "async")
                    && body.as_ref().is_some_and(|body| !crate::ast_closure::may_suspend(body));
                sig.has_body = body.is_some();
                // (`fn f(&self) -> impl Tr;` in a trait: each impl's method has its own type from its body; the
                // declaration's type is a placeholder (calls through a type parameter do not know it))
                let mut hidden = None;
                if sig.ret == TySyn::Named(IMPL_RET.into()) && body.is_none() {
                    sig.ret = TySyn::Prim(Ty::Unit);
                    // (a method of no lifetime or type parameters of its own, of a trait of none either, `fn create() ->
                    // impl Form;`: its result through a type parameter is a hidden associated type of the trait,
                    // `<T as Tr>::__rpitit_create`, with the bounds the `impl` writes (issue-102571). A call on a type
                    // gives its impl's method's type, as before. So too of one with type parameters of its own, one
                    // type of every instance of them (bigdecimal's `fn iter_slice<D>(digits: &[D]) -> impl
                    // LeBigDigitIterator<'_, &D>;`, called `E::iter_slice(..)` with `E: Endianness`): through a type
                    // parameter it names that parameter, so a generic fn's hidden type of it is left to the instances,
                    // where the call is on a type)
                    if let Some(PTy::Impl(bs)) = &fs.ret
                        && fs.generics.params.iter().all(|g| matches!(g, crate::parse::GParam::Ty(..)))
                        && ow.generics.iter().all(|g| g.0 == "Self")
                        && let Ok(mut names) = bound_names(bs)
                    {
                        // (`+ 'static`: the type outlives every lifetime; and Sized unless written `?Sized`, last, so
                        // that Program::rpitit_shown shows the bounds as written)
                        if bs.iter().any(|b| matches!(b, Bound::Lifetime(l) if l == "'static")) {
                            names.push("'static".to_owned());
                        }
                        if !relaxes_sized(bs) && !names.iter().any(|name| name == "Sized") {
                            names.push("Sized".to_owned());
                        }
                        let n = format!("{}{}", crate::types::RPITIT_PREFIX, fs.name);
                        sig.ret = TySyn::Assoc(Box::new(ow.self_ty.clone()), n.clone());
                        hidden = Some((n, names));
                    }
                }
                // (a default method `fn bar() -> impl Sized { .. }`: the type is its body's, as for a free fn)
                if sig.ret == TySyn::Named(IMPL_RET.into()) {
                    sig.ret = TySyn::Named(OPAQUE_RET.into());
                }
                let mut sm = Summary::default();
                let name = format!("{}::{}", ow.base, fs.name);
                // (the closures in a default method's body, as an impl's method's: each its own fn and struct, with the
                // trait's `Self` among their generics (proc-macro2's `FromStr2::from_str_checked` calls
                // `panic::catch_unwind(|| Self::from_str(src))`))
                if let Some(body) = body {
                    lift_closures(fs, body, &name, &mut sig, Some(&ow.self_ty), &mut sm)?;
                }
                if let Some((n, names)) = hidden {
                    sm.assoc_bounds.push((ow.base.clone(), n, names));
                }
                sm.fns.push((name, sig));
                mark_track_caller(item, &mut sm);
                where_types(item, Some(ow), &mut sm.where_types);
                return Ok(sm);
            }
            ItemKind::Struct(..) => return err("struct is not supported in `trait`s or `impl`s"),
            ItemKind::Enum(..) => return err("enum is not supported in `trait`s or `impl`s"),
            ItemKind::Union(..) => return err("union is not supported in `trait`s or `impl`s"),
            _ => return err("unsupported trait member"),
        }
    }
    let mut sm = summarize(item, owner)?;
    // Field lengths can require the layout before opaque return inference runs.
    if owner.is_none()
        && let ItemKind::Fn(sig, Some(body)) = &item.kind
        && matches!(sig.ret, Some(PTy::Impl(..))) && sig.generics.params.is_empty()
        && let [Stmt::Expr(Expr::Lit(literal, _), false)] = body.stmts.as_slice()
    {
        sm.const_fns.push((format!("{}#opaque-literal", sig.name), vec![], literal.clone()));
    }
    if owner.is_none()
        && let ItemKind::Fn(sig, Some(body)) = &item.kind
        && !sig.generics.params.is_empty()
        && sig.quals.iter().any(|qualifier| qualifier == "const")
        && let [(pattern, param)] = sig.params.as_slice()
    {
        if matches!(pattern, Pat::Wild | Pat::Ident(false, _, _, None))
            && matches!(param, PTy::Fn(..)) && fn_pointer_layout(body, &item.init_text).is_some()
            && fn_quals(&text).split(',').all(|qualifier| matches!(qualifier, "p" | "eRust"))
        {
            sm.const_fns.push((format!("{}#const-pointer-layout", sig.name), vec![], item.init_text.clone()));
        } else if matches!(pattern, Pat::Wild) && matches!(param, PTy::Path(None, path) if !path.global && path.segs.len() == 1)
            && (const_layout_intrinsic(body, &item.init_text).is_some() || const_forwarded_constructor(body).is_some())
        {
            sm.const_fns.push((format!("{}#const-callable-fn", sig.name), vec![], item.init_text.clone()));
        }
    }
    if matches!(it.kind, LexKind::ImplHeader) && text.contains("fn") {
        sm.impl_fn_quals = fn_quals(&text);
    }
    mark_track_caller(item, &mut sm);
    where_types(item, owner, &mut sm.where_types);
    Ok(sm)
}

/// Summary::impl_fn_quals of an impl header's text
fn fn_quals(text: &str) -> String {
    let s = text.as_bytes();
    let toks = crate::lexer::tokenize(s);
    let word = |q: usize| if toks[q].0 == 0 { &s[toks[q].1..toks[q].2] } else { &b""[..] };
    let mut out = vec![];
    for q in 0..toks.len() {
        if word(q) != b"fn" {
            continue;
        }
        let mut b = q;
        let mut abi = None;
        let mut unsafe_ = false;
        while b > 0 {
            if word(b - 1) == b"unsafe" {
                unsafe_ = true;
            } else if word(b - 1) == b"extern" {
                abi.get_or_insert("\"C\"");
            } else if toks[b - 1].0 == 2 && b > 1 && word(b - 2) == b"extern" {
                abi = std::str::from_utf8(&s[toks[b - 1].1..toks[b - 1].2]).ok();
            } else {
                break;
            }
            b -= 1;
        }
        let mut k = String::new();
        if unsafe_ {
            k.push('u');
        }
        if let Some(a) = abi {
            k.push('e');
            k.push_str(a.trim_matches('"'));
        }
        if k.is_empty() {
            k.push('p');
        }
        out.push(k);
    }
    out.join(",")
}

/// A fn's `#[track_caller]` (not its closures', which are lifted into sm.closures)
fn mark_track_caller(item: &Item, sm: &mut Summary) {
    if matches!(item.kind, ItemKind::Fn(..)) && has_attr(&item.attrs, "track_caller") {
        for (_, sig) in sm.fns.iter_mut() {
            sig.track_caller = true;
        }
    }
}

/// Header predicates on a type other than a generic parameter.
/// `owner_of` carries these predicates to the members of the impl or trait. A trait's (`self_param`) take its `Self`
/// as a parameter: `trait W: X where Self::Z: Into<String>` holds in W's members, though a bound `T: W` does not
/// imply it (it is not a supertrait)
fn hdr_assoc_preds(g: &Generics, out: &mut Vec<(String, String, Vec<String>)>, self_param: bool) {
    fn parameter_projection(t: &PTy, is_parameter: &impl Fn(&str) -> bool) -> bool {
        let PTy::Path(base, path) = t else { return false };
        match base {
            Some(base) => parameter_projection(base, is_parameter),
            None => !path.global && matches!(path.segs.as_slice(), [parameter] | [parameter, _] if is_parameter(&parameter.name))
                && path.segs.iter().all(|segment| segment.args.is_empty() && segment.fn_args.is_none()),
        }
    }
    fn subject_text(t: &PTy) -> String {
        if matches!(t, PTy::Array(..)) { return ty_compact(t); }
        if let PTy::Path(Some(base), path) = t {
            let mut owner = path.clone();
            if let Some(member) = owner.segs.pop() {
                let mut member_path = path.clone();
                member_path.segs = vec![member];
                member_path.global = false;
                let owner = crate::parse::path_text(&owner);
                let member = crate::parse::path_text(&member_path);
                if owner.is_empty() {
                    return format!("<{}>::{member}", subject_text(base));
                }
                return format!("<{} as {owner}>::{member}", subject_text(base));
            }
        }
        crate::parse::ty_text(t)
    }
    let param = |n: &str| (self_param && n == "Self") || g.params.iter().any(|x| matches!(x, GParam::Ty(p, ..) if p == n));
    for (t, bs) in &g.preds {
        // (`A::Item`, or `<A as Iterator>::Item` with its trait: the trait's Item, not another's)
        let tr = match t {
            PTy::Path(None, p) if !p.global && matches!(p.segs.as_slice(), [s] if s.name == "Self" && s.args.is_empty() && s.fn_args.is_none()) => String::new(),
            PTy::Path(None, p) if p.segs.iter().any(|seg| !seg.args.is_empty()) => String::new(),
            PTy::Path(None, p) if matches!(p.segs.as_slice(), [s] if !param(&s.name) && s.fn_args.is_none() && !s.name.starts_with('\'')) => String::new(),
            PTy::Path(None, p) => {
                let [a, _] = p.segs.as_slice() else { continue };
                if p.global || p.segs.iter().any(|s| !s.args.is_empty() || s.fn_args.is_some()) || !param(&a.name) {
                    continue;
                }
                String::new()
            }
            PTy::Path(Some(q), p) => {
                let [.., tr, x] = p.segs.as_slice() else { continue };
                if !parameter_projection(q, &param) || !x.args.is_empty() || x.fn_args.is_some() {
                    continue;
                }
                tr.name.clone()
            }
            // (`(): PrivateDiv<N, D, ..>` (typenum's `impl Rem for UInt<..>`): the bound on `()` that chooses among the
            // impls of one trait for `()` at a member's `().m(..)` (the type checker's unit_trait_method). And `(K, V):
            // Ord`, `[T]: Debug`)
            PTy::Tuple(_) | PTy::Slice(_) => String::new(),
            PTy::Array(_, len) if matches!(&**len, Expr::Path(None, p) if p.segs.len() == 1
                && g.params.iter().any(|param| matches!(param, GParam::Const(n, ..) if n == &p.segs[0].name))) => String::new(),
            PTy::Ref(..) => String::new(),
            _ => continue,
        };
        let Ok(names) = bound_names(bs) else { continue };
        if names.is_empty() {
            continue;
        }
        out.push((subject_text(t), tr, std::iter::once("#hdr".to_string()).chain(names).collect()));
    }
}

/// Owner::preds from a header's summary (hdr_assoc_preds)
pub fn hdr_preds_of(hs: &Summary) -> Vec<(TySyn, String, Vec<String>)> {
    header_predicates(hs, hs.impl_self_ty.as_ref())
}

pub fn header_predicates(hs: &Summary, self_ty: Option<&TySyn>) -> Vec<(TySyn, String, Vec<String>)> {
    let mut out = vec![];
    for (t, tr, bs) in &hs.assoc_bounds {
        if bs.first().is_none_or(|b| b != "#hdr") {
            continue;
        }
        let Ok(f) = crate::parse::parse_file(&format!("type __P = {t};")) else { continue };
        let Some(crate::parse::ItemKind::Type(_, _, _, Some(pt))) = f.items.first().map(|i| &i.kind) else { continue };
        if let Ok(ts) = tysyn(pt, self_ty) {
            out.push((ts, tr.clone(), bs[1..].to_vec()));
        }
    }
    out
}

/// Makes the members' owner from the summary of an impl / trait header (same as driver.rs)
pub fn owner_of(it: &SrcItem, sums: &[Summary]) -> Option<Owner> {
    match it.kind {
        LexKind::ImplMember(h) => {
            let hs = &sums[h as usize];
            hs.impl_self.clone().map(|n| Owner {
                self_ty: hs.impl_self_ty.clone().unwrap_or(TySyn::Named(n.clone())),
                base: n,
                impl_trait: hs.impl_trait.clone(),
                trait_args: hs.impl_trait_args.clone(),
                generics: hs.impl_generics.clone(),
                is_trait: false,
                regions: hs.hdr_regions.clone(),
                preds: hdr_preds_of(hs),
            })
        }
        LexKind::TraitMember(h) => sums[h as usize].trait_decl.clone().map(|n| Owner {
            self_ty: TySyn::Named("Self".into()),
            generics: std::iter::once(("Self".to_string(), vec![n.clone()])).chain(sums[h as usize].trait_generics.iter().filter(|g| !g.0.starts_with('#')).cloned()).collect(),
            base: n,
            impl_trait: None,
            trait_args: vec![],
            is_trait: true,
            regions: sums[h as usize].hdr_regions.clone(),
            preds: hdr_preds_of(&sums[h as usize]),
        }),
        _ => None,
    }
}

/// An array length in t is an operation on a const parameter (`[u8; N - 1]`; `[u8; N]` alone is fine)
fn const_param_in_op(t: &PTy, consts: &[&str]) -> bool {
    match t {
        PTy::Array(e, n) => {
            let bare = matches!(&**n, Expr::Path(None, p) if p.segs.len() == 1)
                || matches!(&**n, Expr::Block(None, false, b) if matches!(b.stmts.as_slice(), [Stmt::Expr(Expr::Path(None, p), false)] if p.segs.len() == 1));
            if !bare {
                let d = format!("{n:?}");
                if consts.iter().any(|c| d.contains(&format!("\"{c}\""))) {
                    return true;
                }
            }
            const_param_in_op(e, consts)
        }
        PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) => const_param_in_op(i, consts),
        PTy::Tuple(v) => v.iter().any(|x| const_param_in_op(x, consts)),
        _ => false,
    }
}

/// A method of `impl<T: Tr> Tr for &T` / `&mut T` that only forwards to T's: `(**self).m(a, b)` / `(*self).m(a, b)`, or
/// `T::m(&**self, a, b)` / `Tr::m(&mut **self, a, b)` / `Tr::m(*self, a, b)`, passing its own parameters in order (and
/// a turbofish only of its own generic parameters, in order: `(**self).m::<N>()`). A call on the reference reaches T's
/// method through the deref, which is what such a body does. Not `(*self).m()` for a `&self` method of an impl for
/// `&mut T`: `*self` is the `&mut T`, whose method lookup takes the impl's own `m` (through `&&mut T`) before T's, so
/// it calls itself (mut_ref: the impl is for `&mut T`)
fn forwards_to_referent(fs: &PSig, body: &Block, param: &str, tr: &str, mut_ref: bool) -> bool {
    // (the receiver: `&self` / `&mut self` (with a lifetime, `&'b self`, too), or a pinned one, `self: Pin<&mut Self>`
    // (futures' and tokio's poll methods), which forwards through `Pin::new(&mut **self)`)
    #[derive(PartialEq)]
    enum Recv {
        Ref(bool),
        PinMut,
    }
    let self_ty = |t: &PTy| matches!(t, PTy::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "Self" && p.segs[0].args.is_empty());
    let recv = match fs.recv_ty.as_ref() {
        Some(PTy::Ref(_, m, i)) if self_ty(i) => Recv::Ref(*m),
        Some(PTy::Path(None, p))
            if p.segs.last().is_some_and(|s| s.name == "Pin")
                && matches!(p.segs.last().unwrap().args.as_slice(), [crate::parse::GArg::Ty(PTy::Ref(_, true, i))] if self_ty(i)) =>
        {
            Recv::PinMut
        }
        _ => return false,
    };
    fn strip(mut e: &Expr) -> &Expr {
        loop {
            match e {
                Expr::Paren(i) => e = i,
                // (`unsafe { (**self).m(..) }`, allocator-api2's: a block of the one expression)
                Expr::Block(None, _, b) if b.stmts.len() == 1 => match &b.stmts[0] {
                    Stmt::Expr(i, false) => e = i,
                    _ => return e,
                },
                _ => return e,
            }
        }
    }
    let [st] = body.stmts.as_slice() else { return false };
    let e = match st {
        Stmt::Expr(e, semi) if !*semi || fs.ret.is_none() => e,
        _ => return false,
    };
    let one = |e: &Expr, n: &str| matches!(strip(e), Expr::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == n && p.segs[0].args.is_empty());
    let deref1 = |e: &Expr| matches!(strip(e), Expr::Unary(o, j, _) if o == "*" && one(j, "self"));
    let deref2 = |e: &Expr| matches!(strip(e), Expr::Unary(o, i, _) if o == "*" && deref1(i));
    // (a parameter `_` the impl cannot pass on: in its place the path of its type itself, as a value, is the unit
    // struct's one value (tokio's `_: sealed::Internal` passed as `(**self).to_socket_addrs(sealed::Internal)`); no
    // other value is taken (a const, or `Mode::Fast` of an enum, may differ from the caller's))
    let Some(names) = fs
        .params
        .iter()
        .map(|(p, t)| match (p, t) {
            (Pat::Ident(_, false, n, None), _) => Some(Ok(n.as_str())),
            (Pat::Wild, PTy::Path(None, tp)) if tp.segs.iter().all(|s| s.args.is_empty()) => Some(Err(tp)),
            _ => None,
        })
        .collect::<Option<Vec<Result<&str, &crate::parse::Path>>>>()
    else {
        return false;
    };
    let same_path = |e: &Expr, tp: &crate::parse::Path| {
        matches!(strip(e), Expr::Path(None, p) if p.segs.len() == tp.segs.len() && p.segs.iter().zip(&tp.segs).all(|(a, b)| a.name == b.name && a.args.is_empty()))
    };
    let args_ok = |args: &[Expr]| {
        args.len() == names.len()
            && args.iter().zip(&names).all(|(a, n)| match n {
                Ok(n) => one(a, n),
                Err(tp) => same_path(a, tp),
            })
    };
    // (a turbofish passes the method's own type and const parameters, in their order, or there is none)
    let own: Vec<&str> = fs.generics.params.iter().filter_map(|g| match g {
        GParam::Ty(n, ..) | GParam::Const(n, ..) => Some(n.as_str()),
        GParam::Lifetime(_) => None,
    }).collect();
    let targs_ok = |targs: &[crate::parse::GArg]| {
        targs.is_empty()
            || (targs.len() == own.len()
                && targs.iter().zip(&own).all(|(a, n)| match a {
                    crate::parse::GArg::Ty(PTy::Path(None, p)) => p.segs.len() == 1 && p.segs[0].name == *n && p.segs[0].args.is_empty(),
                    crate::parse::GArg::Const(e) => one(e, n),
                    _ => false,
                }))
    };
    // (`Pin::new(&mut **self)` (or of `self.get_mut()`): the pinned referent, T's own receiver)
    let pinned = |e: &Expr| {
        let Expr::Call(f, a) = strip(e) else { return false };
        let pin_new = matches!(strip(f), Expr::Path(None, p) if p.segs.len() == 2 && p.segs[0].name == "Pin" && p.segs[1].name == "new");
        let inner = |e: &Expr| {
            deref2(e)
                || matches!(strip(e), Expr::Unary(o, i, _) if o == "*"
                    && matches!(strip(i), Expr::Unary(o2, j, _) if o2 == "*"
                        && matches!(strip(j), Expr::MethodCall(r, m, t, a, _) if m == "get_mut" && t.is_empty() && a.is_empty() && one(r, "self"))))
        };
        pin_new && matches!(a.as_slice(), [x] if matches!(strip(x), Expr::Ref(true, i) if inner(i)))
    };
    // (the head of a path call: `T::m`, `Tr::m`, or `<T as Tr>::m` (futures-core's and quote's))
    let path_head = |f: &Expr| match strip(f) {
        Expr::Path(None, p) => p.segs.len() == 2 && (p.segs[0].name == param || p.segs[0].name == tr) && p.segs[1].name == fs.name && targs_ok(&p.segs[1].args),
        Expr::Path(Some(q), p) => {
            matches!(&**q, PTy::Path(None, qp) if qp.segs.len() == 1 && qp.segs[0].name == param && qp.segs[0].args.is_empty())
                && p.segs.last().is_some_and(|s| s.name == fs.name && targs_ok(&s.args))
                && p.segs.iter().rev().nth(1).is_none_or(|s| s.name == tr)
        }
        _ => false,
    };
    if recv == Recv::PinMut {
        return match strip(e) {
            Expr::MethodCall(r, m, targs, args, _) => *m == fs.name && pinned(r) && targs_ok(targs) && args_ok(args),
            // (`S::poll_next(Pin::new(&mut **self), cx)`, futures-core's)
            Expr::Call(f, args) => path_head(f) && args.first().is_some_and(pinned) && args_ok(&args[1..]),
            _ => false,
        };
    }
    // (`Pin::new(&**self).m(..)` of a `&self` method, http-body's: the referent behind a shared pin, whose `&self` method
    // is T's through Pin's deref)
    let pinned_shared = |e: &Expr| {
        let Expr::Call(f, a) = strip(e) else { return false };
        matches!(strip(f), Expr::Path(None, p) if p.segs.len() == 2 && p.segs[0].name == "Pin" && p.segs[1].name == "new")
            && matches!(a.as_slice(), [x] if matches!(strip(x), Expr::Ref(false, i) if deref2(i)))
    };
    // (`(*self).m(..)`: `*self` is the `&T`, whose own method is T's through the deref too; but not the `&mut T` of a
    // `&self` method, see above)
    let deref1_recv = !(mut_ref && recv == Recv::Ref(false));
    // (the first argument of a path call: `&**self` / `&mut **self`, `*self`, or, where the head names T (`T::m`, `<T
    // as Tr>::m`), `self` itself, which coerces to T's receiver through the deref (`T::read(self, buf)`, embedded-io's;
    // `Sp::spawn_obj(self, ..)`, futures-task's). Not after the trait's name: `Tr::m(self)` takes Self = `&T`, this impl
    // again)
    let names_param = |f: &Expr| match strip(f) {
        Expr::Path(None, p) => p.segs.first().is_some_and(|s| s.name == param),
        Expr::Path(Some(_), _) => true,
        _ => false,
    };
    let first_ok = |f: &Expr, a: &Expr| matches!(strip(a), Expr::Ref(_, i) if deref2(i)) || deref1(a) || (names_param(f) && one(a, "self"));
    match strip(e) {
        Expr::MethodCall(r, m, targs, args, _) => {
            *m == fs.name
                && (deref2(r) || (deref1_recv && deref1(r)) || (recv == Recv::Ref(false) && pinned_shared(r)))
                && targs_ok(targs)
                && args_ok(args)
        }
        Expr::Call(f, args) => path_head(f) && args.first().is_some_and(|a| first_ok(f, a)) && args_ok(&args[1..]),
        _ => false,
    }
}
