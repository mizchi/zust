//! Type syntax (our own tree's `parse::Ty`) to `TySyn`: a port of `parse_tysyn` in front.rs (the syn version).
//! tests/ast_types.rs checks that it gives the syn version's results for the types in every file.
//! It depends on no external crate (only src/parse.rs and src/types.rs), so zustc itself can compile it.

use crate::parse::{Bound, Expr, GArg, Path, Stmt, Ty as PTy};
use crate::types::{ArrLen, Ty, TySyn};

pub type R<T> = Result<T, String>;

pub fn ffi_alias(s: &str) -> Option<Ty> {
    Some(match s {
        "c_char" | "c_schar" => Ty::I8,
        "c_uchar" => Ty::U8,
        "c_short" => Ty::I16,
        "c_ushort" => Ty::U16,
        "c_int" => Ty::I32,
        "c_uint" => Ty::U32,
        "c_long" | "c_longlong" => Ty::I64,
        "c_ulong" | "c_ulonglong" => Ty::U64,
        "c_float" => Ty::F32,
        "c_double" => Ty::F64,
        "c_size_t" => Ty::Usize,
        "c_ssize_t" | "c_ptrdiff_t" => Ty::Isize,
        _ => return None,
    })
}

fn lit_u64(t: &str) -> Option<u64> {
    u64::try_from(lit_u128(t)?).ok()
}

pub(crate) fn lit_u128(t: &str) -> Option<u128> {
    // (drop `_`, take the radix from the prefix, read while digits follow: a suffix such as `usize` is dropped)
    let t: String = t.chars().filter(|&c| c != '_').collect();
    let (radix, body) = if let Some(h) = t.strip_prefix("0x") {
        (16, h)
    } else if let Some(b) = t.strip_prefix("0b") {
        (2, b)
    } else if let Some(o) = t.strip_prefix("0o") {
        (8, o)
    } else {
        (10, t.as_str())
    };
    let digits: String = body.chars().take_while(|c| c.is_digit(radix)).collect();
    u128::from_str_radix(&digits, radix).ok()
}

/// A const generic argument (`Buf<4>` / `Buf<N>` / `Buf<{ 4 }>`): an array type `[(); n]` carrying the length
/// (`Flag<true>`: `true` / `false` in a type's arguments, which the parser reads as a type path, is a const argument:
/// 1 / 0, as an integer const argument is)
pub fn bool_arg(t: &PTy) -> Option<TySyn> {
    let PTy::Path(None, p) = t else { return None };
    let n = match single(p)? {
        "true" => 1,
        "false" => 0,
        _ => return None,
    };
    Some(TySyn::Array(Box::new(TySyn::Prim(Ty::Unit)), ArrLen::Lit(n)))
}

pub fn const_arg_syn(e: &Expr) -> R<TySyn> {
    match e {
        Expr::Lit(t, _) if t == "true" || t == "false" => Ok(TySyn::Array(Box::new(TySyn::Prim(Ty::Unit)), ArrLen::Lit((t == "true") as u64))),
        Expr::Lit(t, _) if t.starts_with(|c: char| c.is_ascii_digit()) => match lit_u128(t) {
            Some(n) if n >= u128::from(crate::types::CONST_LEN_BASE) => Ok(TySyn::Prim(Ty::const_argument(n))),
            Some(n) => Ok(TySyn::Array(Box::new(TySyn::Prim(Ty::Unit)), ArrLen::Lit(n as u64))),
            None => Err("bad const argument".to_string()),
        },
        Expr::Block(None, false, b) if b.stmts.is_empty() => Ok(TySyn::ConstExpr("()".to_string())),
        Expr::Tuple(items) if items.is_empty() => Ok(TySyn::ConstExpr("()".to_string())),
        Expr::Block(None, false, b) if b.stmts.len() == 1 => match &b.stmts[0] {
            Stmt::Expr(e, false) => const_arg_syn(e),
            _ => Err("unsupported const argument".to_string()),
        },
        Expr::Path(None, p) if single(p).is_some() => Ok(TySyn::ConstExpr(single(p).unwrap().to_string())),
        // (integer const expression `{ u128::MAX_STR_LEN - 16 }`: its text replaces a const name; Program evaluates it)
        e => match const_expr_text(e) {
            Some(t) => Ok(TySyn::ConstExpr(t)),
            None => Err("const arguments must be a literal or a name".to_string()),
        },
    }
}

/// const_arg_syn in an impl, whose constants an argument may name through `Self`: `U<{ Self::BITS as usize }>`
fn const_arg_syn_in(e: &Expr, self_ty: Option<&TySyn>) -> R<TySyn> {
    Ok(match const_arg_syn(e)? {
        TySyn::ConstExpr(text) if text.contains("Self") => TySyn::ConstExpr(self_in_text(&text, self_ty)),
        argument => argument,
    })
}

fn local_unit(item: &crate::parse::Item, path: &[crate::parse::Seg]) -> bool {
    use crate::parse::{Fields, ItemKind};
    let Some((head, tail)) = path.split_first() else { return false };
    if !head.args.is_empty() || head.fn_args.is_some() { return false; }
    match &item.kind {
        // Module expansion may already have hoisted the unit item into
        // the block while the expression retains its source path.
        ItemKind::Struct(name, _, Fields::Unit) => path.last().is_some_and(|s| s.name == *name)
            && tail.iter().all(|s| s.args.is_empty() && s.fn_args.is_none()),
        ItemKind::Mod(name, Some(items)) if *name == head.name => items.iter().any(|item| local_unit(item, tail)),
        _ => false,
    }
}

/// Text of an integer const expression or None when the expression cannot be serialized here.
pub fn const_expr_text(e: &Expr) -> Option<String> {
    Some(match e {
        Expr::Lit(t, _) => t.clone(),
        // A type alias need not evaluate a diverging array length until use.
        Expr::Macro(path, tokens, _) if matches!(path.segs.as_slice(), [seg] if seg.name == "panic") => {
            format!("panic!{tokens}")
        }
        Expr::Macro(path, tokens, _) if let Some(name) = path.literal_macro_name() => {
            format!("::core::{name}!{tokens}")
        }
        Expr::Path(None, p) if !p.global && p.segs.iter().all(|s| s.args.is_empty() && s.fn_args.is_none()) => {
            p.segs.iter().map(|s| s.name.as_str()).collect::<Vec<&str>>().join("::")
        }
        // (a constant of a type the path writes with its arguments, `Succ::<Zero>::VALUE`, or through a qualified
        // path, `<Succ<Zero>>::VALUE` / `<Succ<Zero> as Nat>::VALUE`: the text, for Program to evaluate the instance's.
        // Text that parses back to the type: a one-element tuple's comma, an array's length and a const argument kept,
        // `W::<(u8,)>::V`, `<W<[u8; 3]> as Len>::V`, `Foo::<{ 3 }>::N`)
        Expr::Path(None, p) if !p.global && p.segs.len() >= 2 && p.segs.iter().all(|s| s.fn_args.is_none())
            && p.segs.last().is_some_and(|s| s.args.is_empty()) =>
        {
            const_path_text(p, 0, true)?
        }
        Expr::Path(Some(q), p) if p.segs.iter().all(|s| s.fn_args.is_none()) && p.segs.last().is_some_and(|s| s.args.is_empty()) => {
            let owner = const_ty_text(q, 0)?;
            match p.segs.as_slice() {
                [member] => format!("<{owner}>::{}", member.name),
                [tr, member] if tr.args.is_empty() => format!("<{owner} as {}>::{}", tr.name, member.name),
                // (a trait's with its arguments, `<S as Tr<u8>>::C`)
                [tr, member] => {
                    let of_trait = Path { call_origin: None, global: false, segs: vec![tr.clone()], pos: p.pos };
                    format!("<{owner} as {}>::{}", const_path_text(&of_trait, 0, false)?, member.name)
                }
                _ => return None,
            }
        }
        Expr::Binary(op, l, r, _) => format!("({} {op} {})", const_expr_text(l)?, const_expr_text(r)?),
        Expr::Unary(op, x, _) if op == "-" => format!("(-{})", const_expr_text(x)?),
        Expr::Paren(x) => const_expr_text(x)?,
        // (`u8::max_value()`: the type's constant, `u8::MAX` (#265))
        Expr::Call(f, args) if crate::parse::int_bound_call(f, args).is_some() => {
            let (Expr::Path(None, p), Some((_, k))) = (&**f, crate::parse::int_bound_call(f, args)) else { return None };
            format!("{}::{k}", p.segs[0].name)
        }
        // (`size_of::<c_long>()` / `mem::align_of::<T>()`: Program::eval_const knows primitives, pointers and aliases
        // of them (libc 0.2's `[u8; 128 - 2 * size_of::<c_int>()]`), and other types once they are laid out)
        Expr::Call(f, args)
            if args.is_empty()
                && matches!(&**f, Expr::Path(None, p) if p.segs.last().is_some_and(|s| matches!(s.name.as_str(), "size_of" | "align_of")
                    && matches!(s.args.as_slice(), [crate::parse::GArg::Ty(_)]))) =>
        {
            let Expr::Path(None, p) = &**f else { return None };
            let last = p.segs.last()?;
            let prefix_ok = p.segs[..p.segs.len() - 1].iter().map(|s| s.name.as_str()).collect::<Vec<_>>();
            let prefix_ok = matches!(prefix_ok.as_slice(), [] | ["mem"] | ["core" | "std", "mem"] | ["crate", "mem"]);
            if !prefix_ok || !matches!(last.name.as_str(), "size_of" | "align_of") || last.args.len() != 1 {
                return None;
            }
            let crate::parse::GArg::Ty(t) = &last.args[0] else { return None };
            let ty = match t {
                // (a pointer to a slice / str / trait object stays a fat one: two words)
                crate::parse::Ty::Ptr(_, i) | crate::parse::Ty::Ref(_, _, i)
                    if matches!(&**i, crate::parse::Ty::Slice(_) | crate::parse::Ty::Dyn(_))
                        || matches!(&**i, crate::parse::Ty::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "str") =>
                {
                    "*const [()]".to_string()
                }
                crate::parse::Ty::Ptr(..) | crate::parse::Ty::Ref(..) => "*const ()".to_string(),
                crate::parse::Ty::Path(None, tp) if tp.segs.iter().all(|s| s.args.is_empty()) => tp.segs.last()?.name.clone(),
                crate::parse::Ty::Tuple(v) if v.is_empty() => "()".to_string(),
                // (another type as written, which Program lays out: semver's `[0u8; mem::size_of::<Identifier>()]`,
                //  `size_of::<NonNull<u8>>()`, `size_of::<[u32; 3]>()`)
                t => const_ty_text(t, 0)?,
            };
            // (a path to core's keeps it, so a program's own fn of the name does not take the call: `mem::size_of`
            //  is core's even beside `fn size_of`)
            if p.segs.len() > 1 { format!("core::mem::{}::<{ty}>()", last.name) } else { format!("{}::<{ty}>()", last.name) }
        }
        Expr::MethodCall(r, m, g, a, _) if g.is_empty() => {
            let args = a.iter().map(const_expr_text).collect::<Option<Vec<_>>>()?;
            format!("{}.{m}({})", const_expr_text(r)?, args.join(", "))
        }
        Expr::Unary(op, x, _) if op == "!" => format!("(!{})", const_expr_text(x)?),
        // (a cast keeps its type's name, which Program::eval_const wraps to when it is an integer type or an alias
        // of one: `-1i8 as i32` is -1, `4294967298u64 as i32` is 2; another type does not change the value)
        Expr::Cast(x, t) => {
            let inner = const_expr_text(x)?;
            match &**t {
                crate::parse::Ty::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty() => format!("({inner} as {})", p.segs[0].name),
                // (a primitive by its path: `as core::primitive::u16`)
                crate::parse::Ty::Path(None, p)
                    if p.segs.len() == 3 && matches!(p.segs[0].name.as_str(), "core" | "std") && p.segs[1].name == "primitive" && p.segs.iter().all(|s| s.args.is_empty()) =>
                {
                    format!("({inner} as {})", p.segs[2].name)
                }
                _ => match const_ty_text(t, 0) {
                    Some(target) => format!("({inner} as {target})"),
                    None => inner,
                },
            }
        }
        // (`unsafe { 1 + 2 }` inside another expression keeps its `unsafe`: `1 + (unsafe { 1 + 2 })`)
        Expr::Block(None, _, b) | Expr::Const(b) if let Some(text) = b.spos.length_text() => text.to_owned(),
        Expr::Block(None, true, b) if b.stmts.len() == 1 => match &b.stmts[0] {
            Stmt::Expr(x, false) => format!("(unsafe {{ {} }})", const_expr_text(x)?),
            _ => return None,
        },
        Expr::Block(None, false, b) | Expr::Const(b) if b.stmts.len() == 1 => match &b.stmts[0] {
            // A block turns a dereferenced place into a value. Its caller
            // may auto-borrow a place, so keep this distinction for CTFE.
            Stmt::Expr(x, false) => {
                let mut tail = x;
                while let Expr::Paren(inner) = tail { tail = inner; }
                let value = const_expr_text(x)?;
                if matches!(tail, Expr::Unary(op, ..) if op == "*") { format!("{{ {value} }}") } else { value }
            }
            _ => return None,
        },
        // (`{ let x = 2; 5 }`: the `let`s and the value. Items and closures in it do not change the value)
        Expr::Block(None, false, b) | Expr::Const(b) if !b.stmts.is_empty() => {
            let mut out = String::from("{ ");
            let n = b.stmts.len();
            for (k, s) in b.stmts.iter().enumerate() {
                match s {
                    Stmt::Let(crate::parse::Pat::Ident(false, _, v, None), _, Some(init), None, ..) => {
                        out.push_str(&format!("let {v} = {}; ", const_expr_text(init)?));
                    }
                    // A discarded local unit constructor has no initializer to
                    // evaluate. Check the declaration before dropping the path.
                    Stmt::Let(crate::parse::Pat::Wild, None, Some(Expr::Path(None, path)), None, _)
                        if !path.global && b.stmts.iter().any(|stmt| {
                            matches!(stmt, Stmt::Item(item) if local_unit(item, &path.segs))
                        }) => {}
                    Stmt::Item(_) | Stmt::Expr(Expr::Closure(..) | Expr::Lit(..), true) => {}
                    // (`x = 3;` / `x += 1;` to a local of the block)
                    Stmt::Expr(Expr::Assign(l, r, _), _) if matches!(&**l, Expr::Path(None, p) if single(p).is_some()) => {
                        let Expr::Path(None, p) = &**l else { unreachable!() };
                        out.push_str(&format!("{} = {}; ", single(p)?, const_expr_text(r)?));
                    }
                    Stmt::Expr(Expr::AssignOp(op, l, r, _), _) if matches!(&**l, Expr::Path(None, p) if single(p).is_some()) => {
                        let Expr::Path(None, p) = &**l else { unreachable!() };
                        let v = single(p)?;
                        out.push_str(&format!("{v} = ({v} {op} {}); ", const_expr_text(r)?));
                    }
                    Stmt::Expr(x, false) if k + 1 == n => out.push_str(&const_expr_text(x)?),
                    _ => return None,
                }
            }
            out.push_str(" }");
            out
        }
        Expr::Ref(mutable, x) => format!("(&{}{})", if *mutable { "mut " } else { "" }, const_expr_text(x)?),
        Expr::Unary(op, x, _) if op == "*" => format!("(*{})", const_expr_text(x)?),
        Expr::Index(b, i, _) => format!("{}[{}]", const_expr_text(b)?, const_expr_text(i)?),
        // A free or associated const function used in an array length or const argument.
        Expr::Call(f, args) if let Expr::Path(None, path) = f.as_ref() => {
            let arguments = args.iter().map(const_expr_text).collect::<Option<Vec<_>>>()?;
            format!("{}({})", const_path_text(path, 0, true)?, arguments.join(", "))
        }
        Expr::Field(b, f, _) => format!("{}.{f}", const_expr_text(b)?),
        Expr::If(c, t, Some(e)) => {
            let t = match t.stmts.as_slice() {
                [Stmt::Expr(x, false)] => const_expr_text(x)?,
                _ => return None,
            };
            format!("(if {} {{ {t} }} else {{ {} }})", const_expr_text(c)?, const_expr_text(e)?)
        }
        _ => return None,
    })
}

/// A type written in a constant expression as text that parses back to it (const_expr_text): paths, references,
/// pointers, slices, arrays of a constant length and tuples; None for another
fn const_ty_text(t: &PTy, depth: u32) -> Option<String> {
    if depth > 16 {
        return None;
    }
    Some(match t {
        PTy::Path(None, p) => const_path_text(p, depth, false)?,
        PTy::Ref(_, m, i) => format!("&{}{}", if *m { "mut " } else { "" }, const_ty_text(i, depth + 1)?),
        PTy::Ptr(m, i) => format!("*{} {}", if *m { "mut" } else { "const" }, const_ty_text(i, depth + 1)?),
        PTy::Slice(i) => format!("[{}]", const_ty_text(i, depth + 1)?),
        PTy::Array(i, n) => format!("[{}; {}]", const_ty_text(i, depth + 1)?, const_expr_text(n)?),
        PTy::Tuple(v) => {
            let v: Option<Vec<String>> = v.iter().map(|t| const_ty_text(t, depth + 1)).collect();
            let v = v?;
            if v.len() == 1 { format!("({},)", v[0]) } else { format!("({})", v.join(", ")) }
        }
        PTy::Never => "!".to_string(),
        PTy::Infer => "_".to_string(),
        _ => return None,
    })
}

fn const_path_text(p: &Path, depth: u32, turbofish: bool) -> Option<String> {
    let separator = if turbofish { "::" } else { "" };
    let mut segs = vec![];
    for s in &p.segs {
        if s.fn_args.is_some() {
            return None;
        }
        let mut args = vec![];
        for a in &s.args {
            match a {
                GArg::Ty(t) => args.push(const_ty_text(t, depth + 1)?),
                GArg::Lifetime(_) => {}
                GArg::Const(e) => args.push(format!("{{ {} }}", const_expr_text(e)?)),
                GArg::Bind(..) => return None,
            }
        }
        segs.push(if args.is_empty() { s.name.clone() } else { format!("{}{separator}<{}>", s.name, args.join(", ")) });
    }
    Some(format!("{}{}", if p.global { "::" } else { "" }, segs.join("::")))
}

/// An inferred const expression in an array length, possibly parenthesized.
pub fn infer_array_len(mut expr: &Expr) -> bool {
    while let Expr::Paren(inner) = expr {
        expr = inner;
    }
    matches!(expr, Expr::Path(None, path) if single(path) == Some("_"))
}

/// A path that is a single identifier
fn single(p: &Path) -> Option<&str> {
    if !p.global && p.segs.len() == 1 && p.segs[0].args.is_empty() && p.segs[0].fn_args.is_none() {
        Some(&p.segs[0].name)
    } else {
        None
    }
}

/// `dyn Send` / `dyn Sync + 'a`: a trait object of an auto trait alone, its trait. Read only right behind a pointer
/// (`Box<dyn Send>`, `&dyn Sync`): other places (`Rc<dyn Send>`, `Wrapper<dyn Send>`) need unsizing this compiler
/// does not do
/// std's auto traits: no methods, so a `dyn` type has them beside its one trait (`dyn Error + Send + Sync +
/// UnwindSafe`)
pub fn is_auto_trait(name: &str) -> bool {
    matches!(name, "Send" | "Sync" | "Unpin" | "UnwindSafe" | "RefUnwindSafe")
}

// (`dyn Send + Sync` / `dyn Sync + Send` is `Send + Sync`, the text the other objects' auto traits are written in
// (types::dyn_autos): the first is the object's trait, the second a kept auto trait)
fn auto_dyn(t: &PTy) -> Option<String> {
    let PTy::Dyn(bs) = t else { return None };
    let mut autos: Vec<String> = vec![];
    for b in bs {
        match b {
            Bound::Trait(_, p) if p.segs.last().is_some_and(|s| is_auto_trait(&s.name)) => {
                let n = p.segs.last().unwrap().name.clone();
                if !autos.contains(&n) {
                    autos.push(n);
                }
            }
            Bound::Lifetime(_) => {}
            _ => return None,
        }
    }
    // Auto traits form a set. Keep all of them for coherence, preserving
    // the trailing Send / Sync order consumed by dyn_autos.
    if autos.is_empty() { return None; }
    autos.sort_unstable_by_key(|s| match s.as_str() {
        "RefUnwindSafe" => 0, "Unpin" => 1, "UnwindSafe" => 2, "Send" => 3, _ => 4,
    });
    Some(autos.join(" + "))
}

pub fn tysyn(t: &PTy, self_ty: Option<&TySyn>) -> R<TySyn> {
    Ok(match t {
        PTy::Never => TySyn::Prim(Ty::Never),
        PTy::Tuple(v) if v.is_empty() => TySyn::Prim(Ty::Unit),
        PTy::Tuple(v) => {
            let mut out = Vec::new();
            for e in v {
                out.push(tysyn(e, self_ty)?);
            }
            TySyn::Tuple(out)
        }
        PTy::Fn(ps, r, foreign_abi) => {
            let mut v = Vec::new();
            for a in ps {
                v.push(tysyn(a, self_ty)?);
            }
            v.push(tysyn(r, self_ty)?);
            TySyn::FnPtr(v, *foreign_abi)
        }
        PTy::Dyn(bs) => {
            let mut tr: Option<String> = None;
            // (`dyn Send`: an auto trait alone is the object's trait)
            let mut auto: Option<String> = None;
            for b in bs {
                match b {
                    // (`dyn Error + Send + Sync`: auto traits are skipped)
                    Bound::Trait(_, p) if p.segs.last().is_some_and(|s| is_auto_trait(&s.name)) => {
                        auto.get_or_insert_with(|| p.segs.last().map(|s| s.name.clone()).unwrap_or_default());
                    }
                    Bound::Trait(_, p) if tr.is_none() => tr = Some(p.segs.last().map(|s| s.text.clone()).unwrap_or_default()),
                    Bound::Lifetime(_) => {}
                    _ => return Err("only one trait is supported in `dyn`".to_string()),
                }
            }
            match (tr, auto) {
                // (`+ Send` / `+ Sync` are kept, in that order: they decide the object's own auto traits)
                (Some(s), _) => {
                    let has = |n: &str| bs.iter().any(|b| matches!(b, Bound::Trait(_, p) if p.segs.last().is_some_and(|s| s.name == n)));
                    // (`Self` in it is the impl's self type, named where the type is written: hashbrown's `hasher: &dyn
                    // Fn(&mut Self, usize) -> u64` of a `RawTableInner` method is that type also where `RawTable<T>`'s
                    // method passes a closure to it, whose own Self is another)
                    let mut s = bind_object_self(s, self_ty);
                    for a in ["Send", "Sync"] {
                        if has(a) {
                            s.push_str(" + ");
                            s.push_str(a);
                        }
                    }
                    TySyn::Dyn(s)
                }
                // (an auto trait alone is the object's trait elsewhere too: `struct Wrap(dyn Sync)`, `impl Foo for dyn
                // Send`, `type Z = dyn Unpin;`; spelled as behind a pointer (auto_dyn): `dyn Send + Sync` both)
                (None, Some(a)) => TySyn::Dyn(auto_dyn(t).unwrap_or(a)),
                (None, None) => return Err("`dyn` needs a trait".to_string()),
            }
        }
        // Lifetimes do not affect codegen, so they are erased
        PTy::Ref(_, m, i) => TySyn::Ref(*m, Box::new(auto_dyn(i).map(TySyn::Dyn).map(Ok).unwrap_or_else(|| tysyn(i, self_ty))?)),
        PTy::Ptr(m, i) => TySyn::Ptr(*m, Box::new(auto_dyn(i).map(TySyn::Dyn).map(Ok).unwrap_or_else(|| tysyn(i, self_ty))?)),
        PTy::Slice(i) => TySyn::Slice(Box::new(tysyn(i, self_ty)?)),
        PTy::Array(e, n) => {
            // A length must type-check even when its enclosing type is a
            // default that will never be instantiated. Keep the original span
            // of an invalid expression before the summary stores its tokens.
            if let Expr::Block(_, _, block) | Expr::Const(block) = &**n {
                if matches!(block.stmts.last(), Some(Stmt::Expr(Expr::Tuple(_), false))) {
                    return Err(crate::parse::err_at_expr(n, "mismatched types: expected `usize`, found tuple (E0308)"));
                }
                for stmt in &block.stmts {
                    if let Stmt::Let(_, _, Some(value @ Expr::Repeat(element, count)), ..) = stmt
                        && matches!(&**element, Expr::Lit(..))
                        && matches!(&**count, Expr::Unary(op, x, _) if op == "!" && matches!(&**x, Expr::Lit(token, _) if token.ends_with("usize")))
                        && crate::ast_summary::const_int(count).is_ok_and(|n| n < 0)
                    {
                        return Err(crate::parse::err_at_expr(value, "values of this array type are too big for the target architecture (E0080)"));
                    }
                }
            }
            let len = match &**n {
                Expr::Lit(t, _) if t.starts_with(|c: char| c.is_ascii_digit()) => match lit_u64(t) {
                    Some(v) => ArrLen::Lit(v),
                    None => return Err("bad array length".to_string()),
                },
                Expr::Path(None, p) if single(p).is_some() => ArrLen::Const(single(p).unwrap().to_string()),
                // Associated consts `[u8; Buf::CAP]` / `[u8; Self::CAP]`
                Expr::Path(None, p) if !p.global && p.segs.len() == 2 && p.segs[0].args.is_empty() => ArrLen::Const(format!("{}::{}", self_name(&p.segs[0].name, self_ty), p.segs[1].name)),
                Expr::Path(Some(q), p) if p.segs.len() == 1 && matches!(&**q, PTy::Path(None, qp) if single(qp).is_some()) => {
                    let PTy::Path(None, qp) = &**q else { unreachable!() };
                    ArrLen::Const(format!("{}::{}", self_name(single(qp).unwrap(), self_ty), p.segs[0].name))
                }
                // (`[u8; <Foo as Bar>::SIZE]`: the impl's associated const, `Foo as Bar::SIZE` when an inherent
                // `Foo::SIZE` took the plain name, else `Foo::SIZE`)
                Expr::Path(Some(q), p) if p.segs.len() == 2 && p.segs[0].args.is_empty()
                    && matches!(&**q, PTy::Path(None, qp) if qp.segs.len() == 1 && qp.segs[0].args.is_empty()) =>
                {
                    let PTy::Path(None, qp) = &**q else { unreachable!() };
                    ArrLen::Const(format!("{} as {}::{}", self_name(&qp.segs[0].name, self_ty), p.segs[0].name, p.segs[1].name))
                }
                // (a constant expression of literals: `[u8; 1 + 1]`, `[T; 4 as usize]`)
                x => match crate::ast_summary::const_int(x) {
                    Ok(v) if (0..=u32::MAX as i64).contains(&v) => ArrLen::Lit(v as u64),
                    // (an expression over other consts, `[u8; N * 2]` / `[T; ARR[0]]`: its text, for Program to evaluate)
                    // (and one of literals past u32, `(1 << 47) - 1`, or below 0: Program's evaluation as a usize,
                    // which reports an overflow, not const_int's wrapping i64)
                    // (at the length, its line in the item's text: tysyn's only error with a position)
                    _ => match const_expr_text(x) {
                        // (`Self::N` in a struct's own field type: the struct's const)
                        Some(t) if t.contains("Self::") || t.contains("Self as ") => ArrLen::Const(self_in_text(&t, self_ty)),
                        Some(t) => ArrLen::Const(t),
                        None => return Err(crate::parse::err_at_expr(x, "array length must be a literal or a const")),
                    },
                },
            };
            TySyn::Array(Box::new(tysyn(e, self_ty)?), len)
        }
        PTy::Infer => TySyn::Infer,
        // `<T as Iterator>::Item`
        PTy::Path(Some(q), p) if !p.segs.is_empty() => {
            let name = p.segs.last().unwrap().name.clone();
            // (`<i32 as Local>::Output` of a trait other than std's operators / Deref: an impl must give it, not std's
            // impls for the numbers, which Program answers `<i32 as Add>::Output` with)
            let tr = p.segs.len().checked_sub(2).map(|i| p.segs[i].name.as_str());
            // (`<dyn Trait<i32>>::Ty`: an associated type of a trait object named without its trait, E0223 as in
            // rustc; a type parameter's (`<T>::Item`) is its bound's)
            if tr.is_none() && matches!(&**q, PTy::Dyn(_)) {
                return Err(format!("ambiguous associated type `{name}`: use fully-qualified syntax, `<dyn .. as Trait>::{name}` (E0223)"));
            }
            // (and of a type that no type parameter is: a reference, a tuple, a slice, an array, a pointer, a fn
            // pointer, or a generic type with its arguments (`<&'a S>::Item`, `<Vec<S>>::Item`), whose associated types
            // only a trait gives, as in rustc. A plain name may be a type parameter's, whose bound gives it)
            let concrete = match &**q {
                PTy::Ref(..) | PTy::Tuple(_) | PTy::Slice(_) | PTy::Array(..) | PTy::Ptr(..) | PTy::Fn(..) | PTy::Never => true,
                PTy::Path(None, qp) => qp.segs.last().is_some_and(|s| !s.args.is_empty() || s.fn_args.is_some()),
                _ => false,
            };
            if tr.is_none() && concrete && p.segs.len() == 1 {
                return Err(format!("ambiguous associated type `{name}`: use fully-qualified syntax, `<{} as Trait>::{name}` (E0223)", crate::parse::ty_text(q)));
            }
            let std_tr = matches!(
                tr,
                Some("Add" | "Sub" | "Mul" | "Div" | "Rem" | "Neg" | "Not" | "BitAnd" | "BitOr" | "BitXor" | "Shl" | "Shr" | "Deref" | "DerefMut")
            );
            let name = if tr.is_some() && !std_tr && matches!(name.as_str(), "Output" | "Target") { format!("{NO_STD_ASSOC}{name}") } else { name };
            // (`<S as Trait<usize>>::Assoc`: the trait's type arguments choose the impl, as the trait solver's matching
            // of heads does. The associated type `#targs:Trait#Assoc` of the tuple (S, usize), as for a generic
            // associated type; Program::resolve takes it apart)
            // (const arguments too, as impl headers keep them: `<S as Tr<2>>::Item`)
            let targs: Vec<&crate::parse::GArg> = p.segs.len().checked_sub(2).map(|i| &p.segs[i]).map_or(vec![], |sg| {
                sg.args.iter().filter(|a| matches!(a, crate::parse::GArg::Ty(_) | crate::parse::GArg::Const(_))).collect()
            });
            // (a const argument that cannot be lowered (`{ match .. }`): a hole, the trait kept; Program::resolve takes
            // the impl only when one value fits whatever the hole is)
            let lowered: Option<Vec<TySyn>> = targs
                .iter()
                .map(|a| match a {
                    crate::parse::GArg::Ty(t) => tysyn(t, self_ty).ok(),
                    crate::parse::GArg::Const(e) => Some(const_arg_syn(e).unwrap_or(TySyn::Infer)),
                    _ => None,
                })
                .collect();
            // A qualified GAT is selected by the self type, the trait, and the trait's arguments.
            let last = p.segs.last().unwrap();
            if let Some(tr) = tr.filter(|_| last.fn_args.is_none()
                && last.args.iter().any(|a| matches!(a, GArg::Ty(_) | GArg::Const(_))))
            {
                let trait_args = lowered.ok_or("unsupported trait argument of a generic associated type")?;
                let TySyn::Assoc(base, gat) = gat_app(tysyn(q, self_ty)?, last, self_ty)? else { unreachable!() };
                let TySyn::Tuple(mut parts) = *base else { unreachable!() };
                let count = trait_args.len();
                parts.splice(1..1, trait_args);
                return Ok(TySyn::Assoc(Box::new(TySyn::Tuple(parts)), format!("{TRAIT_ASSOC}{tr}:{gat}:{count}")));
            }
            // (an operator trait's too: Program::resolve leaves its arguments out again unless an impl of the program's
            // gives the type by them, `impl<U> Add<U> for UTerm { type Output = U; }`)
            if let (Some(tr), false, Some(lowered)) = (tr, targs.is_empty(), lowered) {
                let mut parts = vec![tysyn(q, self_ty)?];
                parts.extend(lowered);
                return Ok(TySyn::Assoc(Box::new(TySyn::Tuple(parts)), format!("{TARGS_PREFIX}{tr}#{name}")));
            }
            // (the trait too, when its arguments did not take the path above: `<&J as BitAnd<&J>>::Output` beside `impl Not
            // for &J`, that trait's impl gives it)
            let name = match tr {
                Some(t) if !t.is_empty() && !t.contains(':') => format!("{TRAIT_ASSOC}{t}:{name}"),
                _ => name,
            };
            TySyn::Assoc(Box::new(tysyn(q, self_ty)?), name)
        }
        PTy::Path(None, p) => path_ty(p, self_ty)?,
        _ => return Err("unsupported type".to_string()),
    })
}

/// The name of a qualified path's associated type whose trait has type arguments: `#targs:Trait#Assoc` of the tuple of
/// the self type and the arguments (`<S as Trait<usize>>::Assoc` is `#targs:Trait#Assoc` of `(S, usize)`)
pub const TARGS_PREFIX: &str = "#targs:";

/// A projection written as `Self::Item` in the value of a trait impl's associated type.
/// Its candidate trait and arguments use the same tuple as a qualified projection.
pub const IMPL_ASSOC_PREFIX: &str = "#impl-assoc:";

/// A projection inside the textual representation of a trait object in an impl's associated value.
pub const IMPL_OBJECT_ASSOC: &str = "__exr_impl_object_assoc_";

/// Rewrite an unqualified `Self::Item` projection in a trait object's bounds.
pub fn rewrite_object_self_projections(
    bounds: &str, resolve: impl FnMut(&str) -> Option<String>,
) -> Option<String> {
    rewrite_object_projections(bounds, "Self", resolve)
}

/// Like rewrite_object_self_projections after bind_object_self has
/// substituted the impl receiver's name.
pub fn rewrite_object_projections(
    bounds: &str, receiver: &str, mut resolve: impl FnMut(&str) -> Option<String>,
) -> Option<String> {
    use crate::parse::{TokKind, tokenize};
    if !bounds.contains(receiver) || !bounds.contains("::") {
        return None;
    }
    let tokens = tokenize(bounds).ok()?;
    let mut result = String::new();
    let mut last = 0;
    let mut const_depth = 0;
    for (i, span) in tokens.windows(4).enumerate() {
        let [base, first, second, member] = span else { return None };
        match base.text.as_str() {
            "{" => const_depth += 1,
            "}" => const_depth -= 1,
            _ => {}
        }
        if const_depth != 0 || base.text != receiver || i > 0 && tokens[i - 1].text == ":" || first.text != ":" || !first.joint || second.text != ":"
            || member.kind != TokKind::Ident || member.is_raw()
            || tokens.get(i + 4).is_some_and(|next| matches!(next.text.as_str(), "<" | ":"))
        {
            continue;
        }
        let Some(replacement) = resolve(&member.text) else { continue };
        let start = base.lo as usize;
        result.push_str(&bounds[last..start]);
        result.push_str(&replacement);
        last = member.lo as usize + member.text.len();
    }
    if last == 0 {
        return None;
    }
    result.push_str(&bounds[last..]);
    Some(result)
}

pub fn impl_assoc_value(t: &PTy, owner: &crate::types::Owner, trait_name: &str) -> R<TySyn> {
    fn bind(ty: &mut TySyn, owner: &crate::types::Owner, trait_name: &str) {
        match ty {
            TySyn::Assoc(base, name) if !owner.trait_args.is_empty()
                && matches!(base.as_ref(), TySyn::Named(n) if n == "Self") && !name.starts_with('#') => {
                let parts = std::iter::once(owner.self_ty.clone()).chain(owner.trait_args.iter().cloned()).collect();
                *base = Box::new(TySyn::Tuple(parts));
                *name = format!("{IMPL_ASSOC_PREFIX}{trait_name}#{name}");
            }
            TySyn::Named(name) if name == "Self" => *ty = owner.self_ty.clone(),
            TySyn::Dyn(bounds) => {
                if let Some(marked) = rewrite_object_self_projections(bounds, |name| Some(format!("{IMPL_OBJECT_ASSOC}{name}"))) {
                    *bounds = marked;
                }
                *bounds = bind_object_self(std::mem::take(bounds), Some(&owner.self_ty));
            }
            TySyn::Assoc(inner, _) | TySyn::Ref(_, inner) | TySyn::Ptr(_, inner)
            | TySyn::Slice(inner) | TySyn::Array(inner, _) => bind(inner, owner, trait_name),
            TySyn::App(_, args) | TySyn::Tuple(args) | TySyn::FnPtr(args, _) => {
                for arg in args {
                    bind(arg, owner, trait_name);
                }
            }
            _ => {}
        }
    }
    let mut value = tysyn(t, Some(&TySyn::Named("Self".into())))?;
    bind(&mut value, owner, trait_name);
    Ok(value)
}

/// The result projection of a type bounded by a callable trait.
pub const FN_OUTPUT: &str = "__FnOutput";

/// The name a generic associated type's application has: `P::Pointer<String>` is the associated type
/// `#gat:Pointer` of the tuple `(P, String)` (Program::assoc_of takes it apart)
pub const GAT_PREFIX: &str = "#gat:";

/// The mark of an associated type a qualified path names of a trait other than std's operators (`<i32 as
/// Local>::Output`): std's impls for the numbers do not give it
pub const NO_STD_ASSOC: &str = "#impl:";

/// The mark of an associated type a qualified path names with its trait, `#tr:BitAnd:Output` of `<&J as
/// BitAnd<&J>>::Output`: the impl of that trait gives it, before another trait's of the same name for the type
pub const TRAIT_ASSOC: &str = "#tr:";

/// An associated type's name without the trait a qualified path gave it, and that trait
pub fn split_trait_assoc(n: &str) -> (&str, Option<&str>) {
    match n.strip_prefix(TRAIT_ASSOC).and_then(|r| r.split_once(':')) {
        Some((t, rest)) => (rest, Some(t)),
        None => (n, None),
    }
}

/// The GAT's member name and the number of trait arguments before its own arguments.
pub fn gat_name(name: &str) -> Option<(&str, usize)> {
    let name = name.strip_prefix(GAT_PREFIX)?;
    match name.rsplit_once(':') {
        Some((name, count)) => Some((name, count.parse().ok()?)),
        None => Some((name, 0)),
    }
}

fn gat_app(base: TySyn, seg: &crate::parse::Seg, self_ty: Option<&TySyn>) -> R<TySyn> {
    let mut parts = vec![base];
    for a in &seg.args {
        match a {
            // (`M::Box<dyn Send>`: an auto trait alone, right in a Box, as for the last segment of a path)
            GArg::Ty(t) if seg.name == "Box" && auto_dyn(t).is_some() => parts.push(TySyn::Dyn(auto_dyn(t).unwrap())),
            GArg::Ty(t) => parts.push(match bool_arg(t) {
                Some(b) => b,
                None => tysyn(t, self_ty)?,
            }),
            GArg::Lifetime(_) => {}
            // (`M::S<3>`: a module-qualified type with a const argument also comes here; `Program` resolves it as `S<3>`)
            GArg::Const(e) => parts.push(const_arg_syn_in(e, self_ty)?),
            GArg::Bind(..) => return Err("unsupported argument of a generic associated type".to_string()),
        }
    }
    Ok(TySyn::Assoc(Box::new(TySyn::Tuple(parts)), format!("{GAT_PREFIX}{}", seg.name)))
}

fn no_args(s: &crate::parse::Seg) -> bool {
    s.args.is_empty() && s.fn_args.is_none()
}

/// Whether a path's first segment reads as a type's name, not a module's: an uppercase letter first, after any
/// underscores (`T`, `Self`, `__S` / `__D` of serde's derives)
fn type_like(n: &str) -> bool {
    n.trim_start_matches('_').starts_with(|c: char| c.is_ascii_uppercase())
}

fn path_ty(p: &Path, self_ty: Option<&TySyn>) -> R<TySyn> {
    let n = p.segs.len();
    // `Self::Item` / `I::Item` (a two-segment path starting with an uppercase letter; `__S::Ok` too, a derive's name
    // for its type parameter)
    // (`Self::F<'a>`: a generic associated type with lifetime arguments only is the same type for every lifetime)
    let lifetimes_only = |s: &crate::parse::Seg| s.fn_args.is_none() && s.args.iter().all(|a| matches!(a, GArg::Lifetime(_)));
    if !p.global && n == 2 && no_args(&p.segs[0]) && lifetimes_only(&p.segs[1]) && type_like(&p.segs[0].name) {
        let b = p.segs[0].name.clone();
        let base = if b == "Self" { self_ty.cloned().unwrap_or(TySyn::Named("Self".into())) } else { TySyn::Named(b) };
        return Ok(TySyn::Assoc(Box::new(base), p.segs[1].name.clone()));
    }
    // (`P::Pointer<String>` / `Self::Output<O>`: a generic associated type applied to type arguments)
    if !p.global && n == 2 && no_args(&p.segs[0]) && p.segs[1].fn_args.is_none() && type_like(&p.segs[0].name) {
        let b = p.segs[0].name.clone();
        let base = if b == "Self" { self_ty.cloned().unwrap_or(TySyn::Named("Self".into())) } else { TySyn::Named(b) };
        return gat_app(base, &p.segs[1], self_ty);
    }
    let last = p.segs.last().ok_or("empty path")?;
    if n == 3 && p.segs[0].name == "std" && p.segs[1].name == "process" {
        match last.name.as_str() {
            "ExitStatus" => return Ok(TySyn::Named("__ExitStatus".into())),
            "Output" => return Ok(TySyn::Named("__ProcOutput".into())),
            "Stdio" => return Ok(TySyn::Named("__Stdio".into())),
            "Child" => return Ok(TySyn::Named("__Child".into())),
            "ChildStdin" => return Ok(TySyn::Named("__ChildStdin".into())),
            "ChildStdout" => return Ok(TySyn::Named("__ChildStdout".into())),
            "ChildStderr" => return Ok(TySyn::Named("__ChildStderr".into())),
            _ => {}
        }
    }
    // `std::rc::Weak<T>` / `std::sync::Weak<T>` (and through `rc` / `sync`): the prelude's __RcWeak / __ArcWeak
    if n >= 2 && last.name == "Weak" && matches!(p.segs[n - 2].name.as_str(), "rc" | "sync") && (n == 2 || (n == 3 && matches!(p.segs[0].name.as_str(), "std" | "alloc"))) {
        let Some(a) = last.args.iter().find_map(|a| if let GArg::Ty(t) = a { Some(t) } else { None }) else {
            return Err("`Weak` needs a type argument".to_string());
        };
        let nm = if p.segs[n - 2].name == "rc" { "__RcWeak" } else { "__ArcWeak" };
        return Ok(TySyn::App(nm.into(), vec![tysyn(a, self_ty)?]));
    }
    // `io::Repeat`: what `io::repeat(byte)` gives, the prelude's IoRepeat (its `Repeat` is Iterator's)
    if n >= 2 && p.segs[n - 2].name == "io" && (n == 2 || matches!(p.segs[n - 3].name.as_str(), "std")) && last.name == "Repeat" {
        return Ok(TySyn::Named("IoRepeat".into()));
    }
    // `io::Take<R>`: what Read's `take(limit)` gives, the prelude's __IoTake (its `Take` is Iterator's)
    if n >= 2 && p.segs[n - 2].name == "io" && (n == 2 || matches!(p.segs[n - 3].name.as_str(), "std")) && last.name == "Take" {
        let Some(a) = last.args.iter().find_map(|a| if let GArg::Ty(t) = a { Some(t) } else { None }) else {
            return Err("`io::Take` needs a type argument".to_string());
        };
        return Ok(TySyn::App("__IoTake".into(), vec![tysyn(a, self_ty)?]));
    }
    // `io::Error` / `io::Result<T>` (the prelude's IoError)
    if n >= 2 && p.segs[n - 2].name == "io" && (last.name == "Result" || last.name == "Error") {
        let io_err = TySyn::Named("IoError".into());
        if last.name == "Error" {
            return Ok(io_err);
        }
        let Some(GArg::Ty(a)) = last.args.first() else {
            return Err("`io::Result` needs a type argument".to_string());
        };
        return Ok(TySyn::App("Result".into(), vec![tysyn(a, self_ty)?, io_err]));
    }
    // `std::vec::Drain<'a, T>`, and `vec::Drain` through std's `vec` (written STD_VEC_DRAIN: prelude::std_vec_drain),
    // what `Vec::drain` gives: the distinct prelude drain type. Not the program's own `Drain`, slab's,
    // whose field is one; nor a `vec::Drain` of the program's own `mod vec`, its last name as for other paths
    let std_root = |i: usize| matches!(p.segs[i].name.as_str(), "std" | "alloc" | "core");
    if (n == 1 && last.name == crate::prelude::STD_VEC_DRAIN) || (n >= 3 && std_root(n - 3) && p.segs[n - 2].name == "vec" && last.name == "Drain") {
        let Some(a) = last.args.iter().find_map(|a| if let GArg::Ty(t) = a { Some(t) } else { None }) else {
            return Err("`vec::Drain` needs a type argument".to_string());
        };
        return Ok(TySyn::App("__VecDrain".into(), vec![tysyn(a, self_ty)?]));
    }
    if (n == 1 && last.name == crate::prelude::STD_VEC_SPLICE) || (n >= 3 && std_root(n - 3) && p.segs[n - 2].name == "vec" && last.name == "Splice") {
        let Some(a) = last.args.iter().find_map(|a| if let GArg::Ty(t) = a { Some(t) } else { None }) else {
            return Err("`vec::Splice` needs an iterator argument".to_string());
        };
        let it = tysyn(a, self_ty)?;
        return Ok(TySyn::App("__VecSplice".into(), vec![TySyn::Assoc(Box::new(it.clone()), "Item".into()), it]));
    }
    // `std::string::Drain<'a>` / `alloc::string::Drain<'a>`: what `String::drain` gives, the prelude's StrDrain. Not a
    // `Drain` of the program's own `mod string`
    if n >= 3 && std_root(n - 3) && p.segs[n - 2].name == "string" && last.name == "Drain" {
        return Ok(TySyn::Named("StrDrain".into()));
    }
    // `std::string::ParseError`: std's alias of Infallible (String's FromStr error). Not a `ParseError` of the
    // program's own `mod string`
    if n >= 3 && std_root(n - 3) && p.segs[n - 2].name == "string" && last.name == "ParseError" {
        return Ok(TySyn::Named("Infallible".into()));
    }
    // `option::IntoIter<T>` / `option::Iter<'a, T>` (syn's `last: option::IntoIter<&'a T>`): what Option's `into_iter()`
    // / `iter()` give, the prelude's OptIter of T / of `&'a T`. Not a type of the program's own `mod option`
    if n >= 2 && p.segs[n - 2].name == "option" && (n == 2 || std_root(n - 3)) && matches!(last.name.as_str(), "IntoIter" | "Iter" | "IterMut") {
        let Some(a) = last.args.iter().find_map(|a| if let GArg::Ty(t) = a { Some(t) } else { None }) else {
            return Err(format!("`option::{}` needs a type argument", last.name));
        };
        let a = tysyn(a, self_ty)?;
        let item = match last.name.as_str() {
            "Iter" => TySyn::Ref(false, Box::new(a)),
            "IterMut" => TySyn::Ref(true, Box::new(a)),
            _ => a,
        };
        return Ok(TySyn::App("OptIter".into(), vec![item]));
    }
    if n == 3 && p.segs[0].name == "std" && p.segs[1].name == "path" && last.name == "Iter" {
        if last.args.iter().any(|arg| !matches!(arg, GArg::Lifetime(_))) {
            return Err("`std::path::Iter` takes no type or const arguments".into());
        }
        return Ok(TySyn::Named("__PathIter".into()));
    }
    // `hash_map::Iter<'a, K, V>` / `btree_map::Keys<'a, K, V>` / `hash_set::Iter<'a, T>` / `vec_deque::IntoIter<T>`
    // (ahash's `type IntoIter = hash_map::Iter<'a, K, V>`): what the collections' methods give, the prelude's types of
    // them. Not a type of the program's own `mod hash_map` (std's path, or the module's own two segments)
    if n >= 2 && (n == 2 || std_root(n - 3) || p.segs[n - 3].name == "collections" || (p.segs[n - 3].name == "sync" && p.segs[n - 2].name == "mpsc")) {
        let tys = || -> R<Vec<TySyn>> { last.args.iter().filter_map(|a| if let GArg::Ty(t) = a { Some(tysyn(t, self_ty)) } else { None }).collect() };
        let named = match (p.segs[n - 2].name.as_str(), last.name.as_str()) {
            ("iter", "Once") => Some("__IterOnce"),
            ("ascii", "EscapeDefault") => Some("AsciiEscape"),
            // (char's escapes, a path that the text's renames (prep's std_renames_edits) left as it is: the prelude's CharEscape)
            ("char", "EscapeDebug") => Some("__ChEscDbg_"),
            ("char", "EscapeDefault") => Some("__ChEscDefalt"),
            ("char", "EscapeUnicode") => Some("__ChEscUnicod"),
            ("result", "Iter") => Some("__ResultIter"),
            // (and its IntoIter, `r.into_iter()`'s, a type of its own beside option's (prelude's with_result_into_iter))
            ("result", "IntoIter") => Some("__ResultIntoIter"),
            ("hash_map", "Iter") => Some("HmIter"),
            ("hash_map", "IterMut") => Some("HmIterMut"),
            ("hash_map", "IntoIter") => Some("HmIntoIter"),
            ("hash_map", "IntoKeys") => Some("HmIntoKeys"),
            ("hash_map", "IntoValues") => Some("HmIntoValues"),
            ("hash_map", "Keys") => Some("HmKeys"),
            ("hash_map", "Values") => Some("HmValues"),
            ("hash_map", "ValuesMut") => Some("HmValuesMut"),
            ("btree_map", "Iter") => Some("BtIter"),
            ("btree_map", "IterMut") => Some("BtIterMut"),
            ("btree_map", "IntoIter") => Some("BtIntoIter"),
            ("btree_map", "IntoKeys") => Some("__BtIntoKeys"),
            ("btree_map", "IntoValues") => Some("__BtIntoValues"),
            ("hash_set", "Iter") => Some("HmSetIter"),
            ("hash_set", "IntoIter") => Some("SetIntoIter"),
            ("vec_deque", "Iter") => Some("DqIter"),
            ("vec_deque", "IterMut") => Some("DqIterMut"),
            ("linked_list", "Iter") => Some("__LinkedListIter"),
            // (a list's, a BTreeSet's and a BinaryHeap's IntoIter, types of their own beside VecDeque's and Vec's (the
            // prelude's with_std_into_iters))
            ("linked_list", "IntoIter") => Some("__LinkedListIntoIter"),
            ("btree_set", "IntoIter") => Some("__BtSetIntoIter"),
            ("binary_heap", "IntoIter") => Some("__HeapIntoIter"),
            ("vec_deque", "IntoIter") => Some("DqIntoIter"),
            ("future", "Ready") => Some("__FutReady"),
            ("future", "Pending") => Some("__FutPending"),
            ("slice", "Split") => Some("__SliceSplit"),
            ("slice", "RSplit") => Some("__SliceRSplit"),
            ("slice", "SplitMut") => Some("__SliceSplitMut"),
            ("slice", "SplitN") => Some("SliceSplitN"),
            ("slice", "SplitInclusive") => Some("__SliceSplitInclusive"),
            ("io", "Take") => Some("__IoTake"),
            ("io", "Chain") => Some("__IoChain"),
            ("io", "Lines") => Some("IoLines"),
            ("io", "Bytes") => Some("IoBytes"),
            ("iter", "Successors") => Some("__IterSuccessors"),
            ("fs", "TryLockError") => Some("__FsTryLockError"),
            ("mpsc", "TryIter") => Some("__RecvIter"),
            ("io", "Empty") => Some("__IoEmpty"),
            // (what the collections' drains and set operations give: IntoIter of the values or of references)
            ("vec_deque", "Drain") => Some("DqIntoIter"),
            _ => None,
        };
        if let Some(nm) = named {
            // (a type without parameters, `io::Empty`, is the type's name itself, as `&__IoEmpty` in an impl is)
            let args = tys()?;
            return Ok(if args.is_empty() { TySyn::Named(nm.into()) } else { TySyn::App(nm.into(), args) });
        }
        match (p.segs[n - 2].name.as_str(), last.name.as_str()) {
            ("btree_set" | "binary_heap", "Iter") => {
                let mut args = tys()?;
                if args.len() != 1 {
                    return Err(format!("`{}::Iter` needs one type argument", p.segs[n - 2].name));
                }
                let heap = p.segs[n - 2].name == "binary_heap";
                args.push(TySyn::Array(Box::new(TySyn::Prim(Ty::Unit)), ArrLen::Lit(heap as u64)));
                return Ok(TySyn::App("__SetHeapIter".into(), args));
            }
            ("btree_map", "Keys" | "Values") => {
                let mut args = tys()?;
                let keys = last.name == "Keys";
                let [key, value] = args.as_slice() else {
                    return Err(format!("`btree_map::{}` needs two type arguments", last.name));
                };
                args.push(if keys { key.clone() } else { value.clone() });
                args.push(TySyn::Array(Box::new(TySyn::Prim(Ty::Unit)), ArrLen::Lit(keys as u64)));
                return Ok(TySyn::App("__BtProjection".into(), args));
            }
            ("btree_map", "ValuesMut") => {
                let [_, value] = tys()?.try_into().map_err(|_| "`btree_map::ValuesMut` needs two type arguments")?;
                return Ok(TySyn::App("IterMut".into(), vec![value]));
            }
            ("hash_set" | "binary_heap", "Drain") => {
                let a = tys()?;
                if a.len() != 1 {
                    return Err(format!("`{}::Drain` needs one type argument", p.segs[n - 2].name));
                }
                return Ok(TySyn::App("IntoIter".into(), a));
            }
            ("hash_set" | "btree_set", "Union" | "Intersection" | "Difference" | "SymmetricDifference") => {
                let a = tys()?;
                let Some(t) = a.first() else {
                    return Err(format!("`{}::{}` needs a type argument", p.segs[n - 2].name, last.name));
                };
                return Ok(TySyn::App("IntoIter".into(), vec![TySyn::Ref(false, Box::new(t.clone()))]));
            }
            ("btree_map", "Range") => {
                let a = tys()?;
                if a.len() != 2 {
                    return Err("`btree_map::Range` needs two type arguments".to_string());
                }
                return Ok(TySyn::App("BtIter".into(), a));
            }
            ("env", "SplitPaths") => return Ok(TySyn::App("IntoIter".into(), vec![TySyn::Named("PathBuf".into())])),
            // (str's iterators that `split_whitespace()` / `lines()` / `matches(p)` and the like give: the prelude's,
            // which do not take the pattern's type; the ones collected first, an IntoIter of the pieces)
            ("str", "SplitWhitespace" | "SplitAsciiWhitespace" | "Lines" | "LinesAny") => return Ok(TySyn::Named("Split".into())),
            ("str", "Matches") => return Ok(TySyn::Named("Matches".into())),
            // Keep the pattern until type resolution. A set of chars
            // and a predicate use a different iterator from a substring.
            ("str", "MatchIndices") => return Ok(TySyn::App("MatchIndices".into(), tys()?)),
            // (split_terminator's by its pattern, as the call makes it: a `&str`'s, or a char's (the others' too))
            ("str", "SplitTerminator") => {
                let by_str = tys()?.last().is_some_and(|p| matches!(p, TySyn::Ref(_, t) if matches!(**t, TySyn::Str)));
                return Ok(TySyn::Named(if by_str { "__SplitTerminatorStr" } else { "SplitTerminator" }.into()));
            }
            ("str", "SplitInclusive") => return Ok(TySyn::Named("__SplitInclusiveStr".into())),
            ("str", "SplitN") => return Ok(TySyn::Named("SplitNStr".into())),
            ("str", "RSplitN") => return Ok(TySyn::Named("__RSplitNStr".into())),
            ("str", "RSplit") => return Ok(TySyn::Named("RSplitStr".into())),
            ("str", "EscapeUnicode") => return Ok(TySyn::App("IntoIter".into(), vec![TySyn::Prim(Ty::Char)])),
            ("str", "RMatches" | "RSplitTerminator") => {
                return Ok(TySyn::App("IntoIter".into(), vec![TySyn::Ref(false, Box::new(TySyn::Str))]));
            }
            ("str", "RMatchIndices") => {
                let piece = TySyn::Tuple(vec![TySyn::Prim(Ty::Usize), TySyn::Ref(false, Box::new(TySyn::Str))]);
                return Ok(TySyn::App("IntoIter".into(), vec![piece]));
            }
            // ([T]'s splits collected first, and chunk_by: an IntoIter of the pieces)
            ("slice", "RSplitN" | "ChunkBy" | "RSplitMut" | "RSplitNMut" | "SplitNMut" | "SplitInclusiveMut" | "ChunkByMut") => {
                let Some(t) = tys()?.into_iter().next() else {
                    return Err(format!("`slice::{}` needs a type argument", last.name));
                };
                let m = last.name.ends_with("Mut");
                return Ok(TySyn::App("IntoIter".into(), vec![TySyn::Ref(m, Box::new(TySyn::Slice(Box::new(t))))]));
            }
            // (`iter::RepeatWith<F>` / `OnceWith<F>` / `FromFn<F>`: the prelude's, whose first argument is the item
            // type, the closure's result: a `fn() -> T`'s written out (FromFn's the Option's T), none of a type that is
            // no callable (`RepeatWith<i32>`, which std's struct allows), else left to the inference)
            ("iter", "RepeatWith" | "OnceWith" | "FromFn") => {
                let [f]: [TySyn; 1] = tys()?.try_into().map_err(|_| format!("`iter::{}` needs one type argument", last.name))?;
                let ret = match &f {
                    TySyn::FnPtr(v, _) => v.last().cloned(),
                    TySyn::Prim(_) | TySyn::Str | TySyn::Tuple(_) | TySyn::Array(..) | TySyn::Slice(_) => Some(TySyn::Prim(Ty::Unit)),
                    _ => None,
                };
                let item = match (last.name.as_str(), ret) {
                    ("FromFn", Some(TySyn::App(o, mut a))) if o == "Option" && a.len() == 1 => a.pop().unwrap_or(TySyn::Infer),
                    ("FromFn", Some(TySyn::Prim(Ty::Unit))) => TySyn::Prim(Ty::Unit),
                    ("FromFn", _) | (_, None) => TySyn::Infer,
                    (_, Some(r)) => r,
                };
                let nm = match last.name.as_str() {
                    "RepeatWith" => "__IterRepeatWith",
                    "OnceWith" => "__IterOnceWith",
                    _ => "__IterFromFn",
                };
                return Ok(TySyn::App(nm.into(), vec![item, f]));
            }
            // (a HashMap's drain: its pairs moved out)
            ("hash_map", "Drain") => {
                let a = tys()?;
                if a.len() != 2 {
                    return Err("`hash_map::Drain` needs two type arguments".to_string());
                }
                return Ok(TySyn::App("IntoIter".into(), vec![TySyn::Tuple(a)]));
            }
            _ => {}
        }
    }
    // `thread::Result<T>` uses the same boxed panic payload as `catch_unwind`.
    if n >= 2 && p.segs[n - 2].name == "thread" && last.name == "Result" {
        let Some(GArg::Ty(a)) = last.args.first() else {
            return Err("`thread::Result` needs a type argument".to_string());
        };
        let payload = TySyn::App("Box".into(), vec![TySyn::Dyn("Any + Send".into())]);
        return Ok(TySyn::App("Result".into(), vec![tysyn(a, self_ty)?, payload]));
    }
    // (`Result<T>` with one argument stays so: the program's own `type Result<T> = ..` at the crate root, or else
    // `std::io::Result` imported by name (`use std::io::{self, Result};`), which the resolution tells apart)
    // `path::Display<'a>` (what `Path::display` returns): a Path is a str here, and its display the &str
    if n >= 2 && p.segs[n - 2].name == "path" && last.name == "Display" {
        return Ok(TySyn::Ref(false, Box::new(TySyn::Str)));
    }
    // `fmt::Result` / `fmt::Error`
    if n >= 2 && p.segs[n - 2].name == "fmt" && (last.name == "Result" || last.name == "Error") {
        let err = TySyn::Named("__FmtError".into());
        if last.name == "Error" {
            return Ok(err);
        }
        return Ok(TySyn::App("Result".into(), vec![TySyn::Prim(Ty::Unit), err]));
    }
    if last.fn_args.is_some() {
        // Resolve a bare callable object with its edition and lint settings.
        if matches!(last.name.as_str(), "Fn" | "FnMut" | "FnOnce") {
            return Ok(TySyn::Named(last.text.clone()));
        }
        return Err("unsupported type path".to_string());
    }
    if !last.args.is_empty() && (n == 1 || p.segs[n - 2].name == "primitive") && (Ty::prim(&last.name).is_some() || last.name == "str") {
        return Err(builtin_args_err(last));
    }
    let s = if n == 3 && matches!(p.segs[0].name.as_str(), "std" | "core") && p.segs[1].name == "array" && last.name == "IntoIter" {
        "__ArrayIntoIter".to_string()
    } else {
        last.name.clone()
    };
    let mut generic_args = Vec::new();
    for a in &last.args {
        match a {
            // (`Box<dyn Send>`: an auto trait alone, right in a Box)
            GArg::Ty(t) if s == "Box" && auto_dyn(t).is_some() => generic_args.push(TySyn::Dyn(auto_dyn(t).unwrap())),
            GArg::Ty(t) if bool_arg(t).is_some() => generic_args.push(bool_arg(t).unwrap()),
            GArg::Ty(t) => {
                // (`Buf<N>`: a lone name in type position is read as a type (as syn does))
                generic_args.push(tysyn(t, self_ty)?)
            }
            GArg::Lifetime(_) => {}
            GArg::Const(e) => generic_args.push(const_arg_syn_in(e, self_ty)?),
            GArg::Bind(..) => return Err("unsupported generic argument".to_string()),
        }
    }
    if !generic_args.is_empty() {
        return Ok(TySyn::App(s, generic_args));
    }
    Ok(match Ty::prim(&s) {
        Some(t) => TySyn::Prim(t),
        None if s == "Self" => match self_ty {
            Some(t) => t.clone(),
            None => return Err("`Self` is only available in impls".to_string()),
        },
        None if s == "str" => TySyn::Str,
        None => match ffi_alias(&s) {
            Some(t) => TySyn::Prim(t),
            None => TySyn::Named(s),
        },
    })
}

fn bind_object_self(bounds: String, owner: Option<&TySyn>) -> String {
    if !bounds.contains("Self") { return bounds; }
    let name = self_name("Self", owner);
    if name == "Self" { bounds } else { replace_self_word(&bounds, &name) }
}

/// Replace each whole word `Self` with n.
fn replace_self_word(s: &str, n: &str) -> String {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(k) = rest.find("Self") {
        let before = rest[..k].chars().next_back();
        let after = rest[k + 4..].chars().next();
        out.push_str(&rest[..k]);
        if before.is_some_and(word) || after.is_some_and(word) {
            out.push_str("Self");
        } else {
            out.push_str(n);
        }
        rest = &rest[k + 4..];
    }
    out.push_str(rest);
    out
}

/// The type name an associated const's path starts with: `Self` in an impl is its self type (`impl Sealed for u8`:
/// `Self::MAX_STR_LEN` is `u8::MAX_STR_LEN`)
/// `Self::N` in a const expression's text as the self type's name, where it has one (the text as it is otherwise)
fn self_in_text(t: &str, self_ty: Option<&TySyn>) -> String {
    let n = self_name("Self", self_ty);
    if n == "Self" {
        return t.to_string();
    }
    let b = t.as_bytes();
    let mut out = String::with_capacity(t.len());
    let mut i = 0;
    while i < t.len() {
        let word = |j: usize| j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_');
        // (a string's text is no path: `"Self as ".len()`)
        if let Some(n) = quoted_len(&t[i..], &out) {
            out.push_str(&t[i..i + n]);
            i += n;
        } else if t[i..].starts_with("Self") && (i == 0 || !word(i - 1)) && !word(i + 4) {
            out.push_str(&n);
            i += 4;
        } else {
            let c = t[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

/// The length of the string literal that t begins with (its quotes with it), after the text `before` (`r#`)
fn quoted_len(t: &str, before: &str) -> Option<usize> {
    if t.starts_with("'\"'") {
        return Some(3);
    }
    let body = t.strip_prefix('"')?;
    let hashes = before.len() - before.trim_end_matches('#').len();
    if before[..before.len() - hashes].ends_with('r') {
        let end = format!("\"{}", "#".repeat(hashes));
        return Some(body.find(&end)? + 1 + end.len());
    }
    let mut escaped = false;
    body.bytes().position(|c| {
        let end = c == b'"' && !escaped;
        escaped = c == b'\\' && !escaped;
        end
    }).map(|k| k + 2)
}

fn self_name(a: &str, self_ty: Option<&TySyn>) -> String {
    match (a, self_ty) {
        ("Self", Some(TySyn::Named(n))) => n.clone(),
        ("Self", Some(TySyn::Prim(t))) => {
            let names = ["u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize", "bool", "char", "f32", "f64"];
            match names.iter().find(|n| Ty::prim(n) == Some(*t)) {
                Some(n) => n.to_string(),
                None => a.to_string(),
            }
        }
        _ => a.to_string(),
    }
}

/// E0109: `u32<i32>` / `str<'static>`, generic arguments on a builtin type
#[cold]
pub(crate) fn builtin_args_err(last: &crate::parse::Seg) -> String {
    let kind = if last.args.iter().any(|a| matches!(a, GArg::Ty(_) | GArg::Const(_))) { "type" } else { "lifetime" };
    format!("{kind} arguments are not allowed on builtin type `{}` (E0109)", last.name)
}
