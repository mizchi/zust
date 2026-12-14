use super::*;
use super::clif::{TrapCode, Type, Value, types};
use super::lit::Lit;
use crate::parse::{Block as PBlock, Expr, GArg, Pat, Stmt, Ty as PTy};
use crate::program::PPath;
use crate::types::{Ty, intern};

/// These iterator items cannot give a crate its own impl of a standard aggregation
/// trait for a primitive number or a standard vector.
fn scalar_iterator_item(item: Ty) -> bool {
    let item = match item {
        Ty::Ref(_, inner) => *inner,
        item => item,
    };
    item.is_int() || item.is_float() || matches!(item, Ty::Unit | Ty::Bool | Ty::Char | Ty::Str)
}

// --- 書き換えで式を作るための小さな helper ------------------------------------

/// `(e)`
fn paren(e: Expr) -> Expr {
    Expr::Paren(Box::new(e))
}

/// `let name = init;`
/// The operator of a comparison method (`eq` .. `ge`) of a scalar type behind t's references: PartialEq's and
/// PartialOrd's of std, where no trait of the program's declares a method of the name
fn scalar_cmp_operator(cx: &Cx, t: Ty, method: &str) -> Option<&'static str> {
    let op = match method {
        "eq" => "==",
        "ne" => "!=",
        "lt" => "<",
        "le" => "<=",
        "gt" => ">",
        "ge" => ">=",
        _ => return None,
    };
    let mut b = t;
    while let Ty::Ref(_, i) = b {
        b = *i;
    }
    let scalar = b.is_int() || b.is_float() || matches!(b, Ty::Bool | Ty::Char);
    let user = cx.prog.fns_named(method).into_iter().flatten().any(|&id| {
        cx.prog.sigs[id as usize].trait_of.as_deref().or(cx.prog.sigs[id as usize].impl_trait.as_deref()).is_some_and(|tr| {
            let tr = tr.split('<').next().unwrap_or(tr).trim();
            cx.prog.tdb.user.contains(tr.rsplit("::").next().unwrap_or(tr))
        })
    });
    (scalar && !user).then_some(op)
}

fn let_stmt(name: &str, init: Expr) -> Stmt {
    Stmt::Let(Pat::Ident(false, false, name.to_string(), None), None, Some(init), None, Default::default())
}

/// `..` (添字の全範囲)
fn full_range() -> Expr {
    Expr::Range(None, None, false)
}

/// `e as T` の T (名前だけの型)
pub(crate) fn ty_named(n: &str) -> Box<crate::parse::Ty> {
    Box::new(crate::parse::Ty::Path(None, path_of(n)))
}

/// 名前とリテラルなどだけからなる式のソースのテキスト (`vec![..]` のトークン列を作るのに使う)
/// 式の列を `, ` でつないだテキスト (どれかが書けなければ None)
fn simple_texts(xs: &[Expr]) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for x in xs {
        parts.push(simple_text(x)?);
    }
    Some(parts.join(", "))
}

fn simple_text(e: &Expr) -> Option<String> {
    Some(match e {
        Expr::Lit(t, _) => t.clone(),
        Expr::Path(None, p) => crate::parse::path_text(p),
        Expr::Unary(op, x, _) => format!("{op}{}", simple_text(x)?),
        Expr::Ref(m, x) => format!("&{}{}", if *m { "mut " } else { "" }, simple_text(x)?),
        Expr::Paren(x) => format!("({})", simple_text(x)?),
        Expr::Field(b, n, _) => format!("{}.{n}", simple_text(b)?),
        Expr::Tuple(xs) if xs.len() == 1 => format!("({},)", simple_text(&xs[0])?),
        Expr::Tuple(xs) => format!("({})", simple_texts(xs)?),
        Expr::Array(xs) => format!("[{}]", simple_texts(xs)?),
        _ => return None,
    })
}

/// `vec![es]` (syn 版の `parse_quote!(vec![#es])`)。
/// 自前の構文木には式の表示がないので、名前・リテラルなどで書けない要素は先に let で束縛してその名前を並べる
pub(crate) fn vec_of(es: &[Expr]) -> Expr {
    let mut lets = vec![];
    let mut items = vec![];
    // (with one element that is not simple, each one is evaluated into a let, in order: `[n, { n = 2; n }]` is [1, 2])
    let all_simple = es.iter().all(|e| simple_text(e).is_some());
    for (i, e) in es.iter().enumerate() {
        match simple_text(e).filter(|_| all_simple) {
            Some(t) => items.push(t),
            None => {
                let n = format!("__exr_va{i}");
                lets.push(let_stmt(&n, e.clone()));
                items.push(n);
            }
        }
    }
    let m = Expr::Macro(path_of("vec"), format!("[{}]", items.join(", ")).into(), crate::parse::Span::default());
    if lets.is_empty() {
        return m;
    }
    lets.push(Stmt::Expr(m, false));
    Expr::Block(None, false, PBlock { stmts: lets, spos: Default::default() })
}

/// gen_ty's type parameter for a value of an opaque type (`-> impl Name`): its bound's methods are called through it
const OPAQUE: u8 = u8::MAX;

impl Cx<'_> {
    /// `recv.m(args)`: レシーバを自動 deref して struct を見つけ、
    /// メソッドの self 型に合わせて自動参照 (`&self` / `&mut self`) かコピー (`self`) で渡す
    /// A prelude iterator adapter that holds a `Copied` / `Cloned` iterator (`Filter<Copied<Iter<&str>>, F>`): what it
    /// yields are copies
    fn copies_items(&self, sid: u32, depth: u32) -> bool {
        let b = self.prog.base_of(sid);
        if depth > 8 || self.prog.struct_item.get(b as usize).is_none_or(|&i| i < self.prog.prelude_from) {
            return false;
        }
        matches!(self.prog.structs[b as usize].name.as_str(), "Copied" | "Cloned")
            || self.prog.structs[sid as usize].args.iter().any(|&a| matches!(a, Ty::Struct(x) if self.copies_items(x, depth + 1)))
    }

    /// Locate the vector storage borrows from which this map only copies items.
    fn collected_map_slots(&self, recv: &Expr) -> Vec<(borrowck::BPlace, Sp)> {
        let prelude = |e| self.peek(e).and_then(|ty| match ty {
            Ty::Struct(sid) => Some(crate::prelude::unrenamed(self.std_struct_name(sid))),
            _ => None,
        });
        let Expr::MethodCall(iter, method, _, args, _) = strip_paren(recv) else { return vec![] };
        if method != "map" || prelude(recv) != Some("Map") || self.own_collect(iter, "map") {
            return vec![];
        }
        let [closure] = args.as_slice() else { return vec![] };
        let Expr::Closure(_, params, _, body, _) = strip_paren(closure) else { return vec![] };
        let [(pattern, _)] = params.as_slice() else { return vec![] };
        let mut inputs = Vec::new();
        if let (Pat::Tuple(parts), Expr::MethodCall(left, method, _, args, _)) = (pattern, strip_paren(iter))
            && method == "zip" && prelude(iter.as_ref()) == Some("Zip") && !self.own_collect(left, "zip")
            && let ([a, b], [right]) = (parts.as_slice(), args.as_slice())
        {
            inputs.extend([(left.as_ref(), a), (right, b)]);
        } else {
            inputs.push((iter.as_ref(), pattern));
        }
        inputs.into_iter().filter_map(|(input, pattern)| {
            let (iter, copied) = match strip_paren(input) {
                Expr::MethodCall(iter, method, _, args, _)
                    if args.is_empty() && matches!((method.as_str(), prelude(input)), ("copied", Some("Copied")) | ("cloned", Some("Cloned")))
                        && !self.own_collect(iter, method) => (iter.as_ref(), true),
                _ => (input, false),
            };
            let Expr::MethodCall(vector, method, _, args, _) = strip_paren(iter) else { return None };
            if method != "iter" || !args.is_empty() || prelude(iter) != Some("Iter") || prelude(vector.as_ref()) != Some("Vec") {
                return None;
            }
            let Ty::Struct(sid) = self.peek(vector)? else { return None };
            let [item] = self.prog.structs[sid as usize].args.as_slice() else { return None };
            if !copied && !(matches!(item, Ty::Ref(false, _)) && self.map_copies_shared_ref(pattern, body, *item)) {
                return None;
            }
            let (place, _) = self.bk_place(vector)?;
            let pos = err_pos(vector);
            (pos.line != 0).then_some((place, pos))
        }).collect()
    }

    /// The callback reads an `&&T` only by copying the inner `&T`.
    fn map_copies_shared_ref(&self, pattern: &Pat, body: &Expr, item: Ty) -> bool {
        if matches!(pattern, Pat::Ref(false, inner) if matches!(&**inner, Pat::Ident(false, _, _, None))) {
            return true;
        }
        let Pat::Ident(false, _, name, None) = pattern else { return false };
        let mut body = strip_paren(body);
        while let Expr::Block(None, _, block) = body {
            let [Stmt::Expr(tail, false)] = block.stmts.as_slice() else { return false };
            body = strip_paren(tail);
        }
        let binding = |e: &Expr| matches!(strip_paren(e), Expr::Path(None, p) if ident_of(p) == Some(name.as_str()));
        let deref = |e: &Expr| matches!(strip_paren(e), Expr::Unary(op, x, _) if op == "*" && binding(x));
        if deref(body) {
            return true;
        }
        let Expr::Call(f, args) = body else { return false };
        let Some((id, sig)) = self.callee(strip_paren(f)) else { return false };
        if sig.is_generic() || sig.has_self || sig.params.len() != args.len()
            || self.prog.overloads.contains_key(&self.prog.names[id as usize])
        {
            return false;
        }
        fn uses(e: &Expr, name: &str, depth: u8) -> bool {
            if depth == 0 || matches!(e, Expr::Macro(..) | Expr::Closure(..)) {
                return true;
            }
            if matches!(e, Expr::Path(None, p) if ident_of(p) == Some(name)) {
                return true;
            }
            let mut found = false;
            crate::ast_closure::each_child_pub(e, &mut |e| {
                if !found {
                    found = uses(e, name, depth - 1);
                }
            });
            found
        }
        !uses(f, name, 32) && args.iter().zip(&sig.params).all(|(arg, &param)| {
            deref(arg) || binding(arg) && param == item || !uses(arg, name, 32)
        })
    }

    /// Whether the type of `r` (past its references) is one with a Drop impl
    #[cold]
    fn has_drop_impl(&mut self, r: &Expr) -> bool {
        matches!(self.peek(r).map(|t| self.strip_refs(t)), Some(Ty::Struct(sid)) if self.prog.drop_impls.contains(&self.prog.base_of(sid)))
    }

    /// The key type K of `r`, a prelude `HashMap<K, _>` / `HashSet<K>` / `BTreeSet<K>` (through
    /// references) whose K is a program's type with an `impl Borrow<Q> for K`, and those impls' `borrow`s with their Q
    /// (#304). Only where m is a lookup or removal method of that collection.
    fn borrow_key_fns(&self, r: &Expr, m: &str) -> Option<(Ty, Vec<(u32, Ty)>)> {
        let Ty::Struct(ms) = self.strip_refs(self.peek(r)?) else { return None };
        let base = self.prog.base_of(ms);
        let lookup = match self.prog.structs[base as usize].name.as_str() {
            "HashMap" => matches!(m, "get" | "get_mut" | "contains_key" | "remove"),
            "HashSet" | "BTreeSet" => matches!(m, "contains" | "remove"),
            _ => false,
        };
        if !lookup || self.prog.struct_item.get(base as usize).is_none_or(|&i| i < self.prog.prelude_from) {
            return None;
        }
        let kt @ Ty::Struct(ks) = *self.prog.structs[ms as usize].args.first()? else { return None };
        if self.prog.struct_item.get(self.prog.base_of(ks) as usize).is_none_or(|&i| i >= self.prog.prelude_from) {
            return None;
        }
        let fs: Vec<(u32, Ty)> = (self.prog.sigs.iter().enumerate())
            .filter(|(i, s)| {
                s.impl_trait.as_deref().is_some_and(|t| t.rsplit("::").next() == Some("Borrow"))
                    && s.self_ty == Some(kt)
                    && self.prog.names[*i].rsplit("::").next() == Some("borrow")
            })
            .filter_map(|(i, s)| match s.ret {
                Ty::Ref(_, q) if *q != kt && !self.prog.has_param(*q) => Some((i as u32, *q)),
                _ => None,
            })
            .collect();
        (!fs.is_empty()).then_some((kt, fs))
    }

    pub(crate) fn method_call(&mut self, e: &Expr, expected: Option<Ty>) -> R<V> {
        if crate::acg::infer_fallback()
            && let Expr::MethodCall(r, ..) = e
        {
            self.fallback_never_use(r)?;
        }
        // (E0261: a method call's lifetime arguments are the function's)
        if let Expr::MethodCall(_, _, targs, ..) = e
            && targs.iter().any(|a| matches!(a, crate::parse::GArg::Lifetime(_)))
        {
            self.turbofish_lifetimes(targs, super::borrowck::pos(e))?;
        }
        // (peek_m: the method call the next call with a receiver is of, where nothing expects its result)
        // (a method call the lowering wrote in place of another has no type of the inference's: the one it stands for stays)
        let pm = self.peek_m;
        if expected.is_some() {
            self.peek_m = 0;
        } else if pm == 0 || self.peek(e).is_some() {
            self.peek_m = e as *const Expr as usize;
        }
        self.bk.last_call = None;
        // (not where a path named the trait whose method it is, `Ext::unwrap(r)` of `impl Ext for Result<(), X>`: that
        // trait's method, not std's)
        if let Expr::MethodCall(recv, name, _, args, sp) = e
            && matches!(name.as_str(), "unwrap" | "expect" | "unwrap_err" | "expect_err" | "unwrap_or_default")
            && !self.explicit_traits.contains_key(&(e as *const Expr as usize))
            && let Some(m) = self.unwrap_bound(recv, name, args.len())
        {
            return Err(self.at(sp.at, m));
        }
        let r = if !self.distinguish_bound_receivers && (!self.env_rigid || self.gen_params.is_empty()) {
            self.method_call_in(e, expected)
        } else {
            let saved = std::mem::replace(&mut self.bound_call, e as *const Expr as usize);
            let r = self.method_call_in(e, expected);
            self.bound_call = saved;
            r
        };
        self.peek_m = pm;
        // (a method whose result `impl Trait` captures the receiver's or an argument's borrows: the call made last is
        // the method's own when it has the method's name)
        if let (Expr::MethodCall(_, name, ..), Some((id, true))) = (e, self.bk.last_call)
            && self.bk_on()
            && self.prog.names[id as usize].rsplit("::").next() == Some(name.as_str())
        {
            self.bk.opaque_mcalls.push((e as *const Expr as usize, id));
        }
        r
    }

    /// The bound of std's `Result::unwrap` / `expect` (`E: Debug`), `unwrap_err` / `expect_err` (`T: Debug`) and
    /// `Option` / `Result::unwrap_or_default` (`T: Default`) that a type of the program's does not meet: the error
    #[cold]
    #[inline(never)]
    fn unwrap_bound(&self, recv: &Expr, name: &str, nargs: usize) -> Option<String> {
        let Some(Ty::Struct(sid)) = self.peek(recv) else { return None };
        let p = self.prog;
        let b = p.base_of(sid);
        if !p.struct_item.get(b as usize).is_some_and(|&i| i >= p.prelude_from) {
            return None;
        }
        let args = &p.structs[sid as usize].args;
        let (debug, arg) = match (crate::prelude::unrenamed(&p.structs[b as usize].name), name, nargs) {
            ("Result", "unwrap", 0) | ("Result", "expect", 1) => (true, *args.get(1)?),
            ("Result", "unwrap_err", 0) | ("Result", "expect_err", 1) => (true, *args.first()?),
            ("Result" | "Option", "unwrap_or_default", 0) => (false, *args.first()?),
            _ => return None,
        };
        if debug {
            let x = self.debug_lacking(arg, false, 0)?;
            return Some(format!("`{}` doesn't implement `Debug` (E0277)", p.tn(x)));
        }
        let x = self.default_lacking(arg, 0)?;
        Some(format!("the trait bound `{}: Default` is not satisfied (E0277)", p.tn(x)))
    }

    /// A type of the program's with no Default that t's Default requires: t itself, or an argument of a tuple or of
    /// an instance of a struct whose Default is derived (`impl<T: Default> Default for S<T>`; an enum's, of its
    /// `#[default]` variant, bounds none of its parameters). None where none is known to lack it
    pub(crate) fn default_lacking(&self, t: Ty, depth: u32) -> Option<Ty> {
        let Ty::Struct(sid) = t else { return None };
        let p = self.prog;
        let sd = &p.structs[sid as usize];
        let b = p.base_of(sid);
        if depth > 8 || sd.placeholder.is_some() || !p.struct_item.get(b as usize).is_some_and(|&i| i < p.prelude_from) {
            return None;
        }
        let tuple = p.is_tuple(b);
        if !tuple && !p.impls.contains(&(b, "Default".to_string())) {
            return Some(t);
        }
        let follows = tuple || (!p.structs[b as usize].is_enum && p.derived.get(&b).is_some_and(|d| d.iter().any(|x| x == "Default")));
        if !follows {
            return None;
        }
        sd.args.iter().find_map(|&a| self.default_lacking(a, depth + 1))
    }

    /// peek_ret for the call of `id`, when it is the method call peek_m names: the callee has the method's name, and
    /// the receiver has the type of the method call's (recv_ty); or the callee is the method of an impl for references
    /// (`str::__ref_m`), which the lowering calls with the receiver as its first argument. The hint is what the type
    /// inference gave the call, for the callee's parameters only its result names (`7u32.into_deserializer()` or
    /// `"x".into_deserializer()` as an argument: the impl's `E` is in the result alone). The paths that lower a
    /// method call are many; the struct's sets peek_ret itself
    #[cold]
    #[inline(never)]
    fn method_peek_hint(&mut self, id: u32, recv_ty: Option<Ty>, first: Option<&Expr>) -> bool {
        // (the expression method_call is lowering now: it outlives this call. A call that is not that method's, its
        // receiver's `make(1).m()`, leaves the mark for the method's own)
        let e = unsafe { &*(self.peek_m as *const Expr) };
        let Expr::MethodCall(recv, m, ..) = e else { return false };
        let n = self.prog.names[id as usize].rsplit("::").next().unwrap_or("");
        let n = n.split('#').next().unwrap_or(n);
        let by_ref = n.starts_with("__ref_");
        if n.trim_start_matches("__ref_") != m.as_str() {
            return false;
        }
        let same = match recv_ty {
            Some(rt) => self.peek(recv).map(|t| self.strip_refs(t)) == Some(self.strip_refs(rt)),
            None => first.is_some_and(|first| {
                if by_ref {
                    return true;
                }
                if !self.prog.sigs[id as usize].has_self || borrowck::pos(first) != borrowck::pos(recv) {
                    return false;
                }
                // A bound can lower the method to a qualified call with an explicit receiver.
                let hash = crate::ast_infer::expr_hash;
                let first = strip_paren(first);
                let receiver = hash(strip_paren(recv));
                hash(first) == receiver
                    || matches!(first, Expr::Ref(_, inner) if hash(strip_paren(inner)) == receiver)
            }),
        };
        if !same {
            return false;
        }
        self.peek_m = 0;
        let Some(t) = self.peek(e).filter(|&t| !self.prog.has_param(t) && !has_hole(self.prog, t)) else { return false };
        self.peek_ret = Some((id, t));
        true
    }

    fn method_call_in(&mut self, e: &Expr, expected: Option<Ty>) -> R<V> {
        // A function item bound without a type annotation is instantiated at use sites.
        if !self.fn_aliases.is_empty()
            && let Expr::MethodCall(recv, method, generics, args, span) = e
            && let Expr::Path(None, path) = strip_paren(recv)
            && let Some(name) = ident_of(path)
            && let Some(&(_, target)) = self.fn_aliases.iter().rev().find(|alias| alias.0 == name)
        {
            let call = self.keep_expr(Expr::MethodCall(
                Box::new(target.clone()), method.clone(), generics.clone(), args.clone(), *span,
            ));
            if let Some(ty) = self.lets.get(&(e as *const Expr as usize)).copied() {
                self.lets.insert(call as *const Expr as usize, ty);
            }
            return self.method_call(call, expected);
        }
        // (`s[r].copy_from_slice(..)` with a Range value: the receiver as its written range, #304)
        if let Expr::MethodCall(r, m, g, a, sp) = e {
            if matches!(&**r, Expr::Index(..) | Expr::Paren(..)) {
                if let Some(nr) = self.range_value_index(strip_paren(r)) {
                    let ne: &Expr = self.keep_expr(Expr::MethodCall(Box::new(nr), m.clone(), g.clone(), a.clone(), *sp));
                    if let Some(t) = self.lets.get(&(e as *const Expr as usize)).copied() {
                        self.lets.insert(ne as *const Expr as usize, t);
                    }
                    return self.method_call(ne, expected);
                }
                // (`tracks[item.range()].iter()`, the range a call's: `{ let __exr_rv = item.range(); tracks[..].iter() }`)
                if let Some((mut stmts, ix)) = self.call_range_index(strip_paren(r)) {
                    stmts.push(Stmt::Expr(Expr::MethodCall(Box::new(ix), m.clone(), g.clone(), a.clone(), *sp), false));
                    let ne: &Expr = self.keep_expr(Expr::Block(None, false, crate::parse::Block { stmts, spos: Default::default() }));
                    // (the call's written target, `let x: Result<&[u8; 2], _> = a[r()].try_into();`, on the tail call)
                    if let Some(t) = self.lets.get(&(e as *const Expr as usize)).copied()
                        && let Expr::Block(_, _, b) = ne
                        && let Some(Stmt::Expr(tail, _)) = b.stmts.last()
                    {
                        self.lets.insert(tail as *const Expr as usize, t);
                    }
                    return self.expr(ne, expected);
                }
            }
        }
        if let Expr::MethodCall(receiver, method, generics, args, span) = e
            && method == "as_mut_ptr_range"
            && let Expr::Index(base, range, _) = strip_paren(receiver)
            && matches!(strip_paren(range), Expr::Range(..))
            && self.slice_recv(base)
        {
            // A range projection is a place rather than a shared slice value.
            let borrow = paren(Expr::Ref(true, receiver.clone()));
            let call = self.keep_expr(Expr::MethodCall(Box::new(borrow), method.clone(), generics.clone(), args.clone(), *span));
            return self.method_call(call, expected);
        }
        // If inference left an associated constant's type unknown, lower its value first.
        // This covers `S::<4>::ZEROS.len()`, `<U as T>::Z.first()` and `F::Index::SIZE.checked_mul(n)`.
        // The local stays to the end of the scope, like a borrow of a promoted constant.
        if let Expr::MethodCall(r, m, g, a, sp) = e
            && let Expr::Path(q, p) = &**r
            && (q.is_none() && self.projected_const_parts(p).is_some()
                || (q.is_some() || p.segs.iter().any(|s| !s.args.is_empty()))
                    && (self.const_of(r).is_some() || q.is_some() && p.segs.last().is_some_and(|s| self.prog.const_by_last.contains_key(&s.name))))
            && self.peek(r).is_none_or(|t| has_hole(self.prog, t) || self.prog.has_param(t))
        {
            let (v, t) = self.expr(r, None)?;
            if t == Ty::Never {
                return Ok((None, Ty::Never));
            }
            let name = format!("__exr_crecv{:x}", e as *const Expr as usize);
            self.bind(name.clone(), t, v);
            let ne: &Expr = self.keep_expr(Expr::MethodCall(Box::new(path_expr(&name)), m.clone(), g.clone(), a.clone(), *sp));
            if let Some(t) = self.lets.get(&(e as *const Expr as usize)).copied() {
                self.lets.insert(ne as *const Expr as usize, t);
            }
            return self.method_call(ne, expected);
        }
        // (`m.get(q)` (`get_mut`, `contains_key`, `remove`, a set's `contains`) with `q: &Q` of a prelude HashMap,
        // HashSet or BTreeSet keyed by a program's K with `impl Borrow<Q> for K` (#304): the
        // map's `__get_by_borrow(q, K::borrow)`, which compares the keys through that impl. The argument is lowered
        // first, as inference typed it by the map's `get(&K)`: by its own type, a `&K` still takes `get`. Only of a map
        // that is a place without effects, so lowering the argument first keeps Rust's order, receiver then argument; a
        // place through an index is borrowed before the argument: `maps[i].get({ i = 1; k })` reads `maps[0]`)
        if let Expr::MethodCall(r, m, g, a, sp) = e {
            if g.is_empty() && a.len() == 1 && matches!(m.as_str(), "get" | "get_mut" | "contains_key" | "contains" | "remove") && !matches!(&a[0], Expr::Path(_, p) if ident_of(p).is_some_and(|n| n.starts_with("__bk_arg"))) && self.pure_place(r) {
                if let Some((kt, fs)) = self.borrow_key_fns(r, m) {
                    // (a place through an index is taken before the argument, as the receiver is: a reference the
                    // place holds is reborrowed into a local (`&*maps[0]` of `[&a, &b]`: an argument that stores another
                    // into the slot does not change the map searched); a map in the place is borrowed (`&maps[0]`: an
                    // argument may only read it). For `get_mut` through an array's or a slice's own indexing, whose
                    // receiver is a two-phase borrow that an argument may read, only the indices are evaluated first
                    // (`maps[i].get_mut({ let _ = maps[i].len(); k })`); a Vec's `index_mut` borrows it at once)
                    let r: Box<Expr> = if place_has_index(r) {
                        let mutable = matches!(m.as_str(), "get_mut" | "remove");
                        let held = self.peek(r).and_then(|t| if let Ty::Ref(rm, _) = t { Some(rm) } else { None });
                        match held {
                            None if mutable && self.builtin_indexing(r) => match self.hoist_indices(r)? {
                                // (the place's bounds checked before the argument runs, as the borrow is taken then:
                                // an index out of bounds panics before the argument's effects)
                                Some(p) => {
                                    let chk: &Expr = self.keep_expr(Expr::Ref(false, Box::new(p.clone())));
                                    if self.expr(chk, None)?.0.is_none() {
                                        return Ok((None, Ty::Never));
                                    }
                                    Box::new(p)
                                }
                                None => return Ok((None, Ty::Never)),
                            },
                            Some(rm) if !mutable || rm => {
                                let re: &Expr = self.keep_expr(Expr::Ref(mutable, Box::new(Expr::Unary("*".into(), r.clone(), *sp))));
                                let (rv, rt) = self.expr(re, None)?;
                                let Some(rv) = rv else { return Ok((None, Ty::Never)) };
                                let rn = format!("__bk_recv{}", self.keep.len());
                                self.bind(rn.clone(), rt, Some(rv));
                                Box::new(Expr::Unary("*".into(), Box::new(Expr::Path(None, path_of(&rn))), *sp))
                            }
                            None => {
                                let re: &Expr = self.keep_expr(Expr::Ref(mutable, r.clone()));
                                let (rv, rt) = self.expr(re, None)?;
                                let Some(rv) = rv else { return Ok((None, Ty::Never)) };
                                let rn = format!("__bk_recv{}", self.keep.len());
                                self.bind(rn.clone(), rt, Some(rv));
                                Box::new(Expr::Unary("*".into(), Box::new(Expr::Path(None, path_of(&rn))), *sp))
                            }
                            // (`get_mut` through a `&` the place holds: rejected by the call, as written)
                            Some(_) => r.clone(),
                        }
                    } else if let Some(Ty::Ref(rm, _)) = self.peek(r).filter(|_| {
                        // (a reference the place holds, with an argument that may assign it, `r.remove({ r = &mut
                        // b; &k })`: reborrowed first, as Rust takes the receiver before the argument)
                        let x = if let Expr::Ref(_, i) = &a[0] { &**i } else { &a[0] };
                        !(matches!(x, Expr::Lit(..)) || self.pure_place(x))
                    }) {
                        let mutable = matches!(m.as_str(), "get_mut" | "remove");
                        if mutable && !rm {
                            r.clone()
                        } else {
                            let re: &Expr = self.keep_expr(Expr::Ref(mutable, Box::new(Expr::Unary("*".into(), r.clone(), *sp))));
                            let (rv, rt) = self.expr(re, None)?;
                            let Some(rv) = rv else { return Ok((None, Ty::Never)) };
                            let rn = format!("__bk_recv{}", self.keep.len());
                            self.bind(rn.clone(), rt, Some(rv));
                            Box::new(Expr::Unary("*".into(), Box::new(Expr::Path(None, path_of(&rn))), *sp))
                        }
                    } else {
                        r.clone()
                    };
                    let (av, at) = self.expr(&a[0], None)?;
                    let name = format!("__bk_arg{}", self.keep.len());
                    self.bind(name.clone(), at, av);
                    let arg = Expr::Path(None, path_of(&name));
                    let f = match at {
                        Ty::Ref(_, q) if *q != kt => fs.iter().find(|(_, x)| *x == *q).map(|(f, _)| *f),
                        _ => None,
                    };
                    let ne = match f {
                        Some(f) => {
                            let fp = Expr::Path(None, path_of(&self.prog.names[f as usize].clone()));
                            Expr::MethodCall(r.clone(), format!("__{m}_by_borrow"), vec![], vec![arg, fp], *sp)
                        }
                        None => Expr::MethodCall(r.clone(), m.clone(), g.clone(), vec![arg], *sp),
                    };
                    let ne: &Expr = self.keep_expr(ne);
                    if let Some(t) = self.lets.get(&(e as *const Expr as usize)).copied() {
                        self.lets.insert(ne as *const Expr as usize, t);
                    }
                    return self.method_call(ne, expected);
                }
            }
        }
        // (a method may take its receiver `&mut`: what a match knew of the local's variant is forgotten)
        if let (Expr::MethodCall(r, ..), false) = (e, self.known_var.is_empty()) {
            self.forget_variant(r);
        }
        // (invalid_atomic_ordering, deny by default: an atomic's load / store / failure ordering it cannot have)
        if let Expr::MethodCall(r, m, _, args, sp) = e {
            if self.user_code
                && matches!(m.as_bytes().first(), Some(b'l' | b's' | b'c' | b'f'))
                && matches!(m.as_str(), "load" | "store" | "compare_exchange" | "compare_exchange_weak" | "fetch_update")
            {
                if let Some(er) = self.atomic_ordering(r, m, args) {
                    return Err(er);
                }
            }
            // (E0658: a closure's, a fn pointer's or an `F: Fn..` parameter's `call` / `call_mut` / `call_once`, which
            // need `fn_traits`)
            if self.user_code && !self.prog.fn_traits && m.starts_with("call") && matches!(m.as_str(), "call" | "call_mut" | "call_once") && self.fn_like(r) {
                return Err(self.at(sp.at, "use of unstable library feature `fn_traits` (E0658)".to_string()));
            }
            // (E0040: `x.drop()` of a value whose type has a Drop impl)
            if self.user_code && args.is_empty() && m == "drop" && self.has_drop_impl(r) {
                return Err(self.at(sp.at, "explicit use of destructor method (E0040)".to_string()));
            }
        }
        // (a call that named its trait: set while this call is resolved, and the outer call's back after)
        let forced = match e {
            Expr::MethodCall(_, m, ..) => self.explicit_traits.get(&(e as *const Expr as usize)).map(|t| (m.clone(), t.clone())),
            _ => None,
        };
        let prev = std::mem::replace(&mut self.explicit_trait, forced);
        let n = self.caller_locs.len();
        // (unused_mut: an array's methods are lowered on its memory, not all through a recorded `&mut`: a method that
        // mutates an array the local owns (`a.swap(0, 1)`, `a[..2].copy_from_slice(..)`) counts as needing it `mut`.
        // Not one that reads it (`a.len()`))
        if self.bk.lint_mut {
            if let Expr::MethodCall(r, mname, ..) = e {
                let mut base: &Expr = strip_paren(r);
                while let Expr::Index(b, ..) = base {
                    base = strip_paren(b);
                }
                if is_place_expr(base) && matches!(self.peek(base), Some(Ty::Array(..))) && MUT_SLICE_METHODS.contains(&mname.as_str()) {
                    self.bk_mut_use(base);
                }
            }
        }
        // (`opt.copied()` / `opt.cloned()` of an `Option<&U>`: the U copied out does not hold the borrow that reached it
        // (bk_copy_out), as `*opt.unwrap()` does not)
        // (and an item of a `Copied` / `Cloned` iterator (`w.iter().copied().next()`): what the iterator's items are
        // copied from holds it)
        let base_name = |this: &Self, t: Option<Ty>| match t.map(|t| this.strip_refs(t)) {
            Some(Ty::Struct(sid)) => Some((sid, this.prog.structs[this.prog.base_of(sid) as usize].name.as_str())),
            _ => None,
        };
        let copy_out = match e {
            // (`r.clone()` of a `&&str`: the `&str` copied out)
            Expr::MethodCall(r, m, _, a, _) if self.bk_on() && a.is_empty() && m == "clone" && matches!(self.peek(r), Some(Ty::Ref(_, u)) if self.bk_ty(*u) == (true, true)) => match self.peek(r) {
                Some(Ty::Ref(_, u)) => Some(Some(*u)),
                _ => None,
            },
            Expr::MethodCall(r, m, _, a, _) if self.bk_on() => match base_name(self, self.peek(r)) {
                Some((sid, "Option")) if a.is_empty() && matches!(m.as_str(), "copied" | "cloned") => match self.prog.structs[sid as usize].args.first() {
                    Some(Ty::Ref(_, u)) if self.bk_ty(**u).1 => Some(Some(**u)),
                    _ => None,
                },
                Some((_, "Copied" | "Cloned")) => Some(None),
                // (an adapter over one (`names.iter().copied().filter(..)`): its items are those copies too)
                Some((sid, _)) if self.copies_items(sid, 0) => Some(None),
                _ => None,
            },
            _ => None,
        };
        // Collecting or partitioning a drain releases its borrow of the source vector.
        // The resulting items can still hold their own borrows.
        let drained_from = if self.bk_on()
            && let Expr::MethodCall(recv, method, _, args, _) = e
            && matches!((method.as_str(), args.len()), ("collect", 0) | ("partition", 1))
            && !self.own_collect(recv, method)
            && let Expr::MethodCall(vector, drain, _, _, _) = strip_paren(recv)
            && drain == "drain"
            && let Some((drain_type, "__VecDrain")) = base_name(self, self.peek(recv))
            && self.prog.is_prelude_ty(Ty::Struct(self.prog.base_of(drain_type)))
        {
            self.bk_place(vector).map(|(place, _)| (place, self.bk.loans.len(), self.bk.evs.len()))
        } else {
            None
        };
        let map_slots = if self.bk_on()
            && let Expr::MethodCall(recv, method, _, args, _) = e
            && method == "collect" && args.is_empty()
        {
            let slots = self.collected_map_slots(recv);
            if !slots.is_empty() && self.own_collect(recv, method) { vec![] } else { slots }
        } else {
            vec![]
        };
        let map_first_loan = self.bk.loans.len();
        if copy_out.is_some() || drained_from.is_some() || !map_slots.is_empty() {
            self.bk_frame();
        }
        // (a method call is a value: a `&mut` place around it (`&mut *s.0.borrow_mut()`) does not make its receiver a
        // mutable place, the method's `self` does)
        let pm = std::mem::replace(&mut self.bk.place_mut, false);
        let took0 = self.rg.last_took.take();
        let kept0 = self.keep.len();
        let r = self.method_call_inner(e, expected);
        self.bk.place_mut = pm;
        // (lowered as another method call (`(&*x).m()`): its tree is this one's)
        self.rg_alias_lowered(e, took0, kept0, r.as_ref().ok().map(|v| v.1));
        if let Some((place, first_loan, first_event)) = drained_from {
            // The range lowering can bind `&mut vector` to a temporary receiver.
            let aliases: Vec<u32> = self.bk.evs[first_event..].iter().filter_map(|(_, event)| {
                let borrowck::Ev::Def(local, sources) = event else { return None };
                (self.bk.locals[*local as usize].name == "__exr_drain_recv"
                    && sources.iter().any(|source| matches!(source, borrowck::Src::Loan(loan) if *loan as usize >= first_loan
                        && self.bk.loans[*loan as usize].mutable && self.bk.loans[*loan as usize].place == place)))
                    .then_some(*local)
            }).collect();
            for source in self.bk.frames.pop().unwrap_or_default() {
                match source {
                    borrowck::Src::Loan(index) if index as usize >= first_loan => {
                        let loan = &self.bk.loans[index as usize];
                        // (the vector's place, or what it points to: `v.drain(..)` with v: `&mut Vec<T>` borrows `*v`)
                        let of_vector = loan.place.local == place.local
                            && loan.place.proj.starts_with(&place.proj)
                            && loan.place.proj[place.proj.len()..].iter().all(|p| matches!(p, borrowck::Proj::Deref(_)));
                        if loan.mutable && (of_vector || aliases.contains(&loan.place.local)) {
                            continue;
                        }
                    }
                    borrowck::Src::Local(local) if aliases.contains(&local) => {
                        self.bk.src(borrowck::Src::Local(place.local));
                        continue;
                    }
                    _ => {}
                }
                self.bk.src(source);
            }
        } else if copy_out.is_some() || !map_slots.is_empty() {
            let mut srcs = self.bk.frames.pop().unwrap_or_default();
            let collected_vec = |ty| {
                let Ty::Struct(sid) = ty else { return false };
                let sid = match crate::prelude::unrenamed(self.std_struct_name(sid)) {
                    "Vec" => return true,
                    "Result" => match self.prog.structs[sid as usize].args.first() {
                        Some(Ty::Struct(sid)) => *sid,
                        _ => return false,
                    },
                    _ => return false,
                };
                crate::prelude::unrenamed(self.std_struct_name(sid)) == "Vec"
            };
            if !map_slots.is_empty() && r.as_ref().is_ok_and(|&(_, ty)| collected_vec(ty)) {
                let loans: Vec<u32> = map_slots.iter().filter_map(|(place, pos)| {
                    let mut candidates = self.bk.loans.iter().enumerate().skip(map_first_loan).filter(|(_, loan)| {
                        !loan.mutable && !loan.capture && *place == loan.place && *pos == loan.sp
                    });
                    let (id, _) = candidates.next()?;
                    candidates.next().is_none().then_some(id as u32)
                }).collect();
                srcs.retain(|src| !matches!(src, borrowck::Src::Loan(id) if loans.contains(id)));
                if !loans.is_empty() {
                    self.bk.call_result_excluded_loans.insert(e as *const Expr as usize, loans);
                }
            }
            // (an iterator's item: the result's type, or what its `Option` holds, when it is not the iterator itself)
            let u = copy_out.and_then(|u| u.or_else(|| match r.as_ref().ok().map(|x| x.1) {
                Some(t @ Ty::Struct(sid)) => match base_name(self, Some(t)) {
                    Some((_, "Option")) => self.prog.structs[sid as usize].args.first().copied(),
                    Some((_, "Copied" | "Cloned")) => None,
                    _ => Some(t),
                },
                t => t,
            }));
            match u.filter(|&u| self.bk_ty(u).1) {
                Some(u) => self.bk_copy_out(&srcs, u),
                None => {
                    for s in srcs {
                        self.bk.src(s);
                    }
                }
            }
        }
        self.caller_locs.truncate(n);
        self.explicit_trait = prev;
        r
    }

    /// The receiver of a `call` is a closure, a fn pointer or a fn item, or a type parameter one of whose bounds is an
    /// `Fn` trait (behind references)
    #[cold]
    #[inline(never)]
    fn fn_like(&self, r: &Expr) -> bool {
        let fn_trait = |b: &String| matches!(b.split(['<', '(']).next().map(str::trim), Some("Fn" | "FnMut" | "FnOnce"));
        // A generic body's method comes from its declared bounds. Its concrete
        // receiver may implement Fn in addition to the trait used by this call.
        if let Some(bounds) = self.parameter_bounds(r) {
            return bounds.iter().any(|b| fn_trait(b) || self.prog.bound_implies(b, &["Fn", "FnMut", "FnOnce"], false, 0));
        }
        match self.peek(r).map(|t| self.strip_refs(t)) {
            Some(Ty::Struct(sid)) => {
                let sd = &self.prog.structs[sid as usize];
                self.prog.closure_of_struct.contains_key(&self.prog.base_of(sid))
                    || sd.placeholder.as_ref().is_some_and(|bs| bs.iter().any(fn_trait))
            }
            Some(Ty::Fn(..)) => true,
            _ => false,
        }
    }

    /// invalid_atomic_ordering (rustc 1.100's messages, at the ordering): a std atomic's `load` with `Release` /
    /// `AcqRel`, `store` with `Acquire` / `AcqRel`, `compare_exchange(_weak)` / `fetch_update` with a failure ordering
    /// of `Release` / `AcqRel`, written as `Ordering::X` or `X`
    #[cold]
    #[inline(never)]
    fn atomic_ordering(&self, r: &Expr, m: &str, args: &[Expr]) -> Option<String> {
        let Ty::Struct(sid) = self.strip_refs(self.peek(r)?) else { return None };
        if !self.prog.structs[self.prog.base_of(sid) as usize].name.starts_with("Atomic") {
            return None;
        }
        let (k, bad, msg) = match m {
            "load" => (0, ["Release", "AcqRel"], "atomic loads cannot have `Release` or `AcqRel` ordering".to_string()),
            "store" => (1, ["Acquire", "AcqRel"], "atomic stores cannot have `Acquire` or `AcqRel` ordering".to_string()),
            _ => (
                if m == "fetch_update" { 1 } else { 3 },
                ["Release", "AcqRel"],
                format!("`{m}`'s failure ordering may not be `Release` or `AcqRel`, since a failed `{m}` does not result in a write"),
            ),
        };
        let Expr::Path(None, p) = strip_paren(args.get(k)?) else { return None };
        let n = p.segs.last()?.name.as_str();
        // (std's `atomic::Ordering` is the prelude's `__AtOrd_`)
        let ordering = p.segs.len() == 1 || matches!(p.segs[p.segs.len() - 2].name.as_str(), "Ordering" | "__AtOrd_");
        (ordering && bad.contains(&n)).then(|| self.at(p.pos, msg))
    }

    /// An impl's method i is for t: its impl's self type (its parameters solved) is t (`impl A for W<u8>`'s is not
    /// W<u16>'s); one without a self type is
    /// Method id is inherent and every method of its name is in an impl for another instance of sid's type than sid,
    /// which has no `deref` to look further in
    #[cold]
    /// Whether method id is of a trait's impl for an instance of sid's type that sid is not (`impl Tr for
    /// Arc<dyn X>` and an `Arc<P>`), none of the impls of the name fitting sid either, and sid's type derefs: the
    /// probe goes on to the target
    fn trait_impl_of_other_instance(&self, id: u32, sid: u32, expected: Option<Ty>) -> bool {
        let sg = &self.prog.sigs[id as usize];
        let Some(Ty::Struct(ss)) = sg.self_ty else { return false };
        if sg.impl_trait.is_none() || !sg.has_self || ss == sid || self.prog.structs[sid as usize].base.is_none() {
            return false;
        }
        let t = Ty::Struct(sid);
        // (an impl that fits by its self type but whose bounds do not hold of this instance, `impl<P: PrefilterI +
        // ?Sized> PrefilterI for Arc<P>` on an `Arc<dyn Strategy>` (regex-automata's `self.imp.strat.memory_usage()`):
        // not this receiver's either; reuse the self match when testing the bounds)
        let fits = |c: u32| self.prog.impl_bounds_hold_for_result(c, t, expected);
        // (the cheap answers first: most receivers' types have no Deref)
        if !self.prog.has_deref(sid) || self.prog.has_param(t) || has_hole(self.prog, t) || fits(id) {
            return false;
        }
        self.prog.overloads.get(&self.prog.names[id as usize]).is_none_or(|g| !g.iter().any(|&c| fits(c)))
    }

    fn other_instances_only(&self, id: u32, sid: u32) -> bool {
        let t = Ty::Struct(sid);
        let sg = &self.prog.sigs[id as usize];
        // (only an instance of a generic type has impls for other instances; an impl's own self type fits)
        if self.prog.structs[sid as usize].base.is_none() || !sg.has_self || sg.impl_trait.is_some() || sg.self_ty.is_none_or(|st| st == t) {
            return false;
        }
        // (an impl for every instance, `impl<T> Vec<T>`)
        if let Some(Ty::Struct(ss)) = sg.self_ty {
            if self.prog.structs[ss as usize].args.iter().all(|a| matches!(a, Ty::Param(_))) {
                return false;
            }
        }
        let fits = |c: u32| {
            let sg = &self.prog.sigs[c as usize];
            sg.self_ty.is_none_or(|st| self.prog.match_ty(st, t, &mut vec![None; sg.generics.len().max(1)]))
        };
        !fits(id)
            && !self.prog.has_param(t)
            && !has_hole(self.prog, t)
            && self.prog.overloads.get(&self.prog.names[id as usize]).is_none_or(|g| !g.iter().any(|&c| fits(c)))
    }

    /// `a.eq(&r)` / `a.ne(&r)` / `a.partial_cmp(&r)` of a struct of the program with `impl PartialEq<R> for S` /
    /// `impl PartialOrd<R> for S` beside its own (bytes' `other.partial_cmp(self)` of `impl PartialOrd<BytesMut> for
    /// Vec<u8>`): that impl's function, `S::<PartialOrd<R>>::partial_cmp`, which `==` / `<` pick (peq / pord) and the
    /// method's name alone does not. The argument is `&R` as it is (no autoref, unlike an operand's), so of `impl
    /// PartialOrd<str>` and `impl<T: ?Sized> PartialOrd<&T>` an `&str` picks the first
    fn rhs_cmp_method(&mut self, e: &Expr) -> R<Option<V>> {
        let Expr::MethodCall(recv, method, gargs, margs, _) = e else { return Ok(None) };
        let tr = match method.as_str() {
            "eq" | "ne" => "PartialEq",
            "partial_cmp" => "PartialOrd",
            _ => return Ok(None),
        };
        let fs = if tr == "PartialEq" { &self.prog.peq } else { &self.prog.pord };
        if fs.is_empty() || margs.len() != 1 || !gargs.is_empty() {
            return Ok(None);
        }
        let Some(rt0) = self.peek(recv) else { return Ok(None) };
        let st = match rt0 {
            Ty::Ref(_, Ty::Ref(..)) => return Ok(None),
            Ty::Ref(_, i) => *i,
            t => t,
        };
        let Ty::Struct(sid) = st else { return Ok(None) };
        let comparison_trait = |name: &str| {
            name.split('<').next().and_then(|base| base.trim().rsplit("::").next()) == Some(tr)
        };
        if let Some(explicit) = self.explicit_traits.get(&(e as *const Expr as usize)) {
            if !comparison_trait(explicit) { return Ok(None); }
        } else if let Some(id) = self.prog.method(sid, method)
            && !self.prog.sigs[id as usize].impl_trait.as_deref().is_some_and(comparison_trait)
        {
            return Ok(None);
        }
        // (of `&x`, x's own type: the inference unified the argument with the plain impl's `&S`)
        // (and of a local, its binding's: `other.partial_cmp(self)` in `impl PartialOrd<BytesMut> for Vec<u8>`)
        // (and through `*`: `self.partial_cmp(*other)` / `(&**other)` of `other: &&T`)
        fn own_ty(this: &Cx<'_>, x: &Expr, depth: u32) -> Option<Ty> {
            match strip_paren(x) {
                Expr::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty() => this.lookup(&p.segs[0].name).map(|l| l.1).or_else(|| this.peek(x)),
                Expr::Ref(mutable, i) if depth < 8 => own_ty(this, i, depth + 1).map(|t| Ty::Ref(*mutable, intern(t))),
                Expr::Unary(op, i, _) if op == "*" && depth < 8 => match own_ty(this, i, depth + 1)? {
                    Ty::Ref(_, t) | Ty::Box(t) => Some(*t),
                    _ => this.peek(x),
                },
                x => this.peek(x),
            }
        }
        let at = own_ty(self, &margs[0], 0);
        let Some(Ty::Ref(_, rhs)) = at else { return Ok(None) };
        if *rhs == st || self.prog.has_param(*rhs) || self.prog.has_param(st) {
            return Ok(None);
        }
        // (a type parameter's placeholder on the right that a bound gives (`impl<'a, T: ?Sized> PartialOrd<&'a T> for
        // Bytes where Bytes: PartialOrd<T>`'s `self.partial_cmp(&**other)`): it holds whatever T is, and the instance
        // is not called, as `==`'s ph_cmp_bound)
        if self.ph_cmp_bound(Ty::Ref(false, intern(st)), Ty::Ref(false, rhs), tr) {
            if tr == "PartialEq" {
                return Ok(Some((Some(self.b.ins().iconst(types::I8, 0)), Ty::Bool)));
            }
            if let Some(own) = self.prog.method(sid, "partial_cmp") {
                let ret = self.prog.sigs[own as usize].ret;
                let none = self.keep_expr(crate::parse::parse_expr("None")?);
                return self.expr(none, Some(ret)).map(Some);
            }
        }
        let prefix = format!("{}::<{tr}<", self.prog.structs[self.prog.base_of(sid) as usize].name);
        let m = if tr == "PartialEq" { "eq" } else { "partial_cmp" };
        let concrete = |f: &&u32| !self.prog.sigs[**f as usize].is_generic();
        let pick = fs.iter().filter(concrete).chain(fs.iter().filter(|f| !concrete(f))).copied().find_map(|f| {
            let n = &self.prog.names[f as usize];
            if !n.starts_with(&prefix) || n.rsplit("::").next() != Some(m) {
                return None;
            }
            let sig = &self.prog.sigs[f as usize];
            let (Some(&Ty::Ref(_, ps)), Some(&Ty::Ref(_, pr))) = (sig.params.first(), sig.params.get(1)) else { return None };
            let mut sol = vec![None; sig.generics.len()];
            if !(self.prog.match_ty(*ps, st, &mut sol) && self.prog.match_ty(*pr, *rhs, &mut sol)
                && self.prog.refs_agree(*ps, st, 0) && self.prog.refs_agree(*pr, *rhs, 0))
            {
                return None;
            }
            sol.into_iter().collect::<Option<Vec<Ty>>>().map(|targs| (n.clone(), targs))
        });
        let Some((name, targs)) = pick else { return Ok(None) };
        let custom_ne = if method == "ne" {
            name.strip_suffix("::eq").and_then(|impl_name| {
                self.prog.index.get(&format!("{impl_name}::ne")).map(|&id| self.prog.names[id as usize].clone())
            })
        } else { None };
        // (the receiver borrowed, as the method's autoref does: a value is not moved)
        let r = if matches!(rt0, Ty::Ref(..)) { &**recv } else { self.keep_expr(Expr::Ref(false, recv.clone())) };
        let (la, _) = self.expr(r, None)?;
        let Some(la) = la else { return Ok(Some((None, Ty::Never))) };
        let (av, _) = self.expr(&margs[0], Some(Ty::Ref(false, rhs)))?;
        let Some(av) = av else { return Ok(Some((None, Ty::Never))) };
        let (v, t) = self.call_named(custom_ne.as_deref().unwrap_or(&name), targs, &[(la, Ty::Ref(false, intern(st))), (av, Ty::Ref(false, rhs))], SP)?;
        if method == "ne" && custom_ne.is_none() {
            let Some(v) = v else { return Ok(Some((None, t))) };
            return Ok(Some((Some(self.b.ins().bxor_imm_u(v, 1)), Ty::Bool)));
        }
        Ok(Some((v, t)))
    }

    /// The number of derefs at which a Box or a struct with a Deref impl (or a reference to one) reaches a scalar whose
    /// method is the program's impl for a shared reference to it, and that method (`x.get()` with `x: Box<isize>` and
    /// `impl Get for &isize { fn get(self) }`): rustc's probe autorefs at that step, `(&*x).get()`. None when a step
    /// before has a method of the name, or the scalar has one by value
    #[cold]
    #[inline(never)]
    fn deref_to_scalar_ref_impl(&self, mut t: Ty, method: &str) -> Option<(usize, u32)> {
        let mut k = 0;
        let mut through = false;
        let rn = format!("__ref_{method}");
        loop {
            if k > 8 {
                return None;
            }
            t = match t {
                Ty::Ref(_, i) => *i,
                Ty::Box(i) => {
                    if self.prog.prim_self_method(t, method).is_some() || self.prog.prim_self_method(t, &rn).is_some() {
                        return None;
                    }
                    through = true;
                    *i
                }
                Ty::Struct(s) => {
                    if self.prog.method(s, method).is_some() || self.prog.method(s, &rn).is_some()
                        || self.prog.impl_default_method(s, method).is_some()
                    {
                        return None;
                    }
                    through = true;
                    self.deref_target(s)?
                }
                p if through && (p.is_int() || p.is_float() || matches!(p, Ty::Bool | Ty::Char)) => {
                    if self.prog.prim_self_method(p, method).is_some() {
                        return None;
                    }
                    let id = self.prog.prim_self_method(p, &rn)?;
                    // (one such impl only: two traits' methods of the name are told apart by the traits in scope,
                    // which the lookup of the written call goes by)
                    if self.prog.overloads.get(&self.prog.names[id as usize]).is_some_and(|group| group.len() > 1) {
                        return None;
                    }
                    let sig = &self.prog.sigs[id as usize];
                    let user = self.prog.item_of.get(id as usize).copied().flatten().is_some_and(|x| x < self.prog.prelude_from);
                    return (user && sig.impl_trait.is_some() && matches!(sig.self_ty, Some(Ty::Ref(false, i)) if *i == p)
                        && sig.params.first() == sig.self_ty.as_ref())
                        .then_some((k, id));
                }
                _ => return None,
            };
            k += 1;
        }
    }

    /// The type a struct's Deref impl reaches, of this instance (`W<Vec<u8>>` with `impl<T> Deref for W<T> { type
    /// Target = T; }`: `Vec<u8>`), when it is known
    pub(crate) fn deref_target(&self, sid: u32) -> Option<Ty> {
        let did = self.prog.method(sid, "deref")?;
        let sig = &self.prog.sigs[did as usize];
        let Ty::Ref(_, t) = sig.ret else { return None };
        if !self.prog.has_param(*t) {
            return Some(*t);
        }
        let mut sol = vec![None; sig.generics.len()];
        if !self.prog.match_ty(sig.self_ty?, Ty::Struct(sid), &mut sol) {
            return None;
        }
        let args = sol.into_iter().collect::<Option<Vec<Ty>>>()?;
        Some(self.prog.subst(*t, &args)).filter(|&x| !self.prog.has_param(x))
    }

    /// Whether method i is of an impl of a generic trait whose trait arguments (Program::impl_fn_targs) are not the
    /// call's (args after Self): `impl Get<u64> for S`'s `get` for a call of `Get<u8>`'s
    pub(crate) fn impl_targs_differ(&self, i: u32, args: &[Ty]) -> bool {
        // (only arguments the call knows: not one left to inference, `let [] = Gen::gen(x)`'s `[_; 0]`)
        self.prog.impl_fn_targs.get(&i).is_some_and(|ia| {
            args.len() > ia.len() && ia.iter().zip(&args[1..]).any(|(&a, &b)| a != b && !self.prog.has_param(b) && !has_hole(self.prog, b))
        }) || args.len() > 1 && !self.prog.generic_impl_fn_targs.is_empty()
            && self.prog.generic_impl_fn_targs.get(&i).is_some_and(|patterns| {
                args.get(1..1 + patterns.len()).is_some_and(|actual| {
                    !self.generic_impl_targs_match(i, args[0], patterns, actual)
                })
            })
    }

    pub(crate) fn generic_impl_targs_match(&self, id: u32, receiver: Ty, patterns: &[Ty], actual: &[Ty]) -> bool {
        let sig = &self.prog.sigs[id as usize];
        let mut solution = vec![None; sig.generics.len()];
        sig.self_ty.is_some_and(|template| self.prog.match_ty_exact(template, receiver, &mut solution))
            && self.bind_impl_targs(patterns, actual, &mut solution)
    }

    fn bind_impl_targs(&self, patterns: &[Ty], actual: &[Ty], solution: &mut [Option<Ty>]) -> bool {
        patterns.len() == actual.len() && patterns.iter().zip(actual).all(|(&pattern, &ty)| {
            self.prog.has_param(ty) || has_hole(self.prog, ty) || self.prog.match_ty_exact(pattern, ty, solution)
        })
    }

    /// Whether id, the method a call on a value of sid's type found, is a trait's of the program that the module of
    /// the item being compiled surely does not have in scope, with no inherent method of the name for the type
    #[cold]
    #[inline(never)]
    fn struct_trait_out_of_scope(&self, id: u32, sid: u32, name: &str) -> bool {
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        let Some(tr) = sig.impl_trait.as_deref().or(sig.trait_of.as_deref()) else { return false };
        let tr = tr.find('<').map_or(tr, |i| tr[..i].trim_end());
        if !prog.tdb.user.contains(tr) || prog.structs[sid as usize].placeholder.is_some() || prog.holds_placeholder(Ty::Struct(sid), 0) {
            return false;
        }
        // (the trait's scope first: it is in scope at most calls, and the inherent methods are looked up only then)
        if !prog.struct_trait_hidden(tr) || self.bound_names_trait(tr, sid) {
            return false;
        }
        let key = format!("{}::{name}", prog.structs[prog.base_of(sid) as usize].name);
        !prog.index.get(&key).copied().into_iter().chain(prog.overloads.get(&key).into_iter().flatten().copied())
            .any(|c| prog.sigs[c as usize].impl_trait.is_none() && prog.sigs[c as usize].trait_of.is_none())
    }

    /// Whether the struct sid is what the instance gives a type parameter of the fn (its impl's too) that a bound names
    /// the trait tr of, or a trait whose supertraits do: the method is the bound's, in scope wherever the bound is
    /// written (`d.text()` of `d: X` with `X: de::Deserializer` in a module that does not import the trait), as for the
    /// placeholder. Not a struct the body names itself (`D.text()` there is E0599)
    #[cold]
    fn bound_names_trait(&self, tr: &str, sid: u32) -> bool {
        use crate::program::trait_short_name;
        let prog = self.prog;
        let Some(sig) = prog.sigs.get(self.root as usize) else { return false };
        let base = prog.base_of(sid);
        let short = trait_short_name(tr);
        sig.generics.iter().any(|(param, bounds)| {
            let given = self.env.params.iter().find(|(name, _)| name == param).map(|&(_, t)| self.strip_refs(t));
            if !matches!(given, Some(Ty::Struct(s)) if prog.base_of(s) == base) {
                return false;
            }
            let mut todo: Vec<&str> = bounds.iter().map(|b| trait_short_name(b)).collect();
            let mut seen: Vec<&str> = vec![];
            while let Some(bound) = todo.pop() {
                if bound == short {
                    return true;
                }
                if seen.contains(&bound) || seen.len() > 32 {
                    continue;
                }
                seen.push(bound);
                for (name, supers) in &prog.trait_supers {
                    if trait_short_name(name) == bound {
                        todo.extend(supers.iter().map(|s| trait_short_name(s)));
                    }
                }
            }
            false
        })
    }

    pub(crate) fn self_fits(&self, i: u32, t: Ty) -> bool {
        let sg = &self.prog.sigs[i as usize];
        sg.self_ty.is_none_or(|st| self.prog.match_ty(st, t, &mut vec![None; sg.generics.len().max(1)]) && self.prog.refs_agree(st, t, 0))
    }

    /// rustc's method lookup of `x.name()`, x of type t, among the methods two traits of the program's give t's type
    /// (an impl's method of each, or a default of a trait t implements): `Err(())` when two traits' are at the first
    /// receiver candidate any method takes (E0034), `Ok(Some((trait, k)))` when one trait's is there, at candidate k
    /// (t derefed k / 3 times, then taken by value, `&` or `&mut`), `Ok(None)` for an inherent method or none
    #[cold]
    #[inline(never)]
    fn method_pick(&self, t: Ty, name: &str, derived: Option<&'static str>) -> Result<Option<(&str, usize)>, ()> {
        let base = self.strip_refs(t);
        // (the candidates, in order: t and each type it derefs to, each followed by its `&` and `&mut`. The method is
        // the one at the first candidate any method takes; only those there compete: `A::foo(&self)` beats
        // `B::foo(&mut self)`)
        let mut steps: Vec<Ty> = vec![];
        let mut u = t;
        loop {
            steps.extend([u, Ty::Ref(false, intern(u)), Ty::Ref(true, intern(u))]);
            match u {
                Ty::Ref(_, i) => u = *i,
                _ => break,
            }
        }
        // (match_ty does not tell `&` from `&mut`)
        fn same_refs(p: Ty, c: Ty) -> bool {
            match (p, c) {
                (Ty::Ref(m, a), Ty::Ref(n, b)) => m == n && same_refs(*a, *b),
                (Ty::Ref(..), _) => false,
                _ => true,
            }
        }
        // (the candidate a method's self type takes, its impl's parameters (`impl<T> W<T>`) or the trait's Self solved)
        let at = |p: Ty, self_ty: Option<Ty>, ng: usize| -> Option<usize> {
            steps.iter().position(|&c| {
                let mut sol = vec![None; ng.max(1)];
                sol[0] = self_ty;
                same_refs(p, c) && self.prog.match_ty(p, c, &mut sol)
            })
        };
        // (the first candidate so far, whether an inherent method is there, the traits whose methods are)
        let mut st: (usize, bool, Vec<&str>) = (usize::MAX, false, vec![]);
        fn add<'a>(st: &mut (usize, bool, Vec<&'a str>), i: usize, tr: Option<&'a str>) {
            if i < st.0 {
                *st = (i, false, vec![]);
            }
            if i == st.0 {
                match tr {
                    None => st.1 = true,
                    Some(tr) if !st.2.contains(&tr) => st.2.push(tr),
                    Some(_) => {}
                }
            }
        }
        if let Some(tr) = derived {
            if let Some(i) = steps.iter().position(|&s| s == Ty::Ref(false, intern(base))) {
                add(&mut st, i, Some(tr));
            }
        }
        let key = format!("{}::{name}", self.ty_key(base));
        let mut explicit: Vec<&str> = vec![];
        // (the traits with an impl for a reference (`impl A for &S`): a call is not rewritten to theirs)
        let mut of_ref: Vec<&str> = vec![];
        let cands = self.prog.index.get(&key).copied().into_iter().chain(self.prog.overloads.get(&key).into_iter().flatten().copied());
        for c in cands {
            let sg = &self.prog.sigs[c as usize];
            let Some(i) = sg.params.first().filter(|_| sg.has_self).and_then(|&p| at(p, None, sg.generics.len())) else {
                continue;
            };
            let tr = sg.impl_trait.as_deref().map(|tr| tr.split('<').next().unwrap_or(tr).trim());
            explicit.extend(tr);
            if matches!(sg.self_ty, Some(Ty::Ref(..))) {
                of_ref.extend(tr);
            }
            add(&mut st, i, tr);
        }
        for (tr, ds) in &self.prog.traits {
            if explicit.contains(&tr.as_str()) {
                continue;
            }
            let Some(d) = ds.iter().copied().find(|&d| {
                let sg = &self.prog.sigs[d as usize];
                sg.has_body && sg.has_self && self.prog.names[d as usize].rsplit("::").next() == Some(name)
            }) else {
                continue;
            };
            // (a blanket impl counts only without bounds: `impl<T: Display> A for T` may not cover t. An impl for t's
            // struct counts when it is for t's instance: `impl A for W<u8>` is not W<u16>'s)
            let concrete = self.prog.implements_concrete(base, tr) && self.prog.impl_applies(base, tr);
            if !(concrete || self.prog.unbounded_blankets.contains(tr)) {
                continue;
            }
            let sg = &self.prog.sigs[d as usize];
            // (a blanket impl's Self is what each candidate makes it: `A::foo(self)` of `impl<T> A for T` takes `&S` by
            // value on `(&S).foo()`)
            if let Some(i) = sg.params.first().and_then(|&p| at(p, concrete.then_some(base), sg.generics.len())) {
                add(&mut st, i, Some(tr));
            }
        }
        match st {
            (_, true, _) => Ok(None),
            (k, false, trs) => match trs.as_slice() {
                [tr] if !of_ref.contains(tr) => Ok(Some((tr, k))),
                [] | [_] => Ok(None),
                _ => Err(()),
            },
        }
    }

    /// `x.fmt(f)` (#256): Display's or Debug's fmt, which the impls keep as `S::<Display>::fmt`, not under `S::fmt`,
    /// so the ordinary lookup does not find it. The trait is the one the call names (`fmt::Debug::fmt(x, f)`), else
    /// the one of x's type's that is in scope (imported, or the trait of the impl the call is in, which rustc takes to
    /// be in scope there); of both, the impl's, else Display. A type with its own impl of it calls that (the lookup
    /// goes on with the trait named); the others (numbers, str, a derive) are written as `{}` / `{:?}` writes them.
    /// None: the ordinary lookup (a fmt of the type's own, a trait object, a type parameter)
    #[cold]
    #[inline(never)]
    fn fmt_method(&mut self, recv: &Expr, f: &Expr, expected: Option<Ty>, pos: Sp) -> R<Option<V>> {
        let Some(t) = self.peek(recv) else { return Ok(None) };
        if let Some(r) = self.radix_fmt_method(recv, t, f, expected)? {
            return Ok(Some(r));
        }
        let base = self.strip_refs(t);
        if matches!(base, Ty::Dyn(_) | Ty::Param(_) | Ty::Box(Ty::Dyn(_))) || self.prog.has_param(base) {
            return Ok(None);
        }
        // (a value whose type in the generic body is a type parameter with a Display or Debug bound, `self.0` of
        // `W<D>` with `D: Debug`, in its instance: the bound's, whatever else the instance's type implements (#1339))
        let bound = if self.explicit_trait.is_none() { self.generic_fmt_bound(recv) } else { None };
        if let Ty::Struct(sid) = base {
            if let Some(tr) = bound.filter(|_| self.prog.structs[sid as usize].placeholder.is_none()) {
                let own = |s: u32| format!("{}::<{tr}>::fmt", self.prog.structs[s as usize].name);
                if self.prog.index.contains_key(&own(sid)) || self.prog.index.contains_key(&own(self.prog.base_of(sid))) {
                    self.explicit_trait = Some(("fmt".to_string(), tr.to_string()));
                    return Ok(None);
                }
            }
            // (a default `fmt` of a trait the type has an impl of; a blanket impl's is judged below, by its bounds)
            if self.prog.structs[sid as usize].placeholder.is_some()
                || bound.is_none() && (self.prog.self_method(sid, "fmt").is_some() || self.prog.impl_default_method(sid, "fmt").is_some())
            {
                return Ok(None);
            }
        }
        // (`x.fmt(f)` of a number with LowerHex / Binary / LowerExp .. the one fmt trait in scope (imported, or the impl's
        // own): that one's, `ff` of a u8 under `use std::fmt::LowerHex;`; with another in scope too, rustc's E0034, the
        // ordinary lookup)
        if self.explicit_trait.is_none() && (base.is_int() || base.is_float()) && !self.param_has_fmt_bound(recv) {
            let inside = self.prog.sigs.get(self.root as usize).and_then(|s| s.impl_trait.as_deref()).map(|t| t.split('<').next().unwrap_or(t).trim().rsplit("::").next().unwrap_or(t));
            const TRS: [&str; 8] = ["Display", "Debug", "LowerHex", "UpperHex", "Binary", "Octal", "LowerExp", "UpperExp"];
            let imp = self.fmt_imports_at(pos);
            let applies = |k: usize| k < 2 || k >= 6 || base.is_int();
            let scope: Vec<usize> = (0..8).filter(|&k| applies(k) && (imp & (1 << k) != 0 || inside == Some(TRS[k]))).collect();
            let pick = match inside.and_then(|t| scope.iter().copied().find(|&k| TRS[k] == t)) {
                Some(k) => Some(k),
                None if scope.len() == 1 => Some(scope[0]),
                None if scope.iter().any(|&k| k >= 2) => return Ok(None),
                None => None,
            };
            if let Some(k) = pick.filter(|&k| k >= 2) {
                // (as the trait's path writes it, the prelude's impl for the number: `LowerHex::fmt(&x, f)`, through x's
                // references; the prelude's trait under its own name where the program has one of that name)
                let shadowed = format!("__p_{}", TRS[k]);
                let tn = if self.prog.traits.contains_key(&shadowed) { shadowed } else { TRS[k].to_string() };
                let mut refs = 0;
                let mut u = t;
                while let Ty::Ref(_, i) = u {
                    refs += 1;
                    u = *i;
                }
                let (rv, rt) = self.expr(recv, None)?;
                let Some(rv) = rv else { return Ok(Some((None, Ty::Never))) };
                let (fv, ft) = self.expr(f, None)?;
                let Some(fv) = fv else { return Ok(Some((None, Ty::Never))) };
                self.scopes.push(vec![]);
                self.bind("__exr_xv".into(), rt, Some(rv));
                self.bind("__exr_xf".into(), ft, Some(fv));
                let e = crate::parse::parse_expr(&format!("{tn}::fmt(&{}__exr_xv, __exr_xf)", "*".repeat(refs)))?;
                let e = self.keep_expr(e);
                let r = self.expr(e, expected);
                self.scopes.pop();
                return r.map(Some);
            }
        }
        // (a `fmt` of a trait of the program's that the type implements, `impl Unsigned for u32 { fn fmt(self, buf) }`)
        let user_fmt = |tr: &String| {
            self.prog.traits.get(tr).is_some_and(|ds| ds.iter().any(|&d| self.prog.names[d as usize].rsplit("::").next() == Some("fmt"))) && self.prog.implements(base, tr)
        };
        // (not where Display / Debug is named, `fmt::Display::fmt(n, f)` of a number: the compiler's own, whatever `fmt` the
        // prelude's `impl LowerHex for u32` gives the number)
        let named_std = (base.is_int() || base.is_float() || matches!(base, Ty::Bool | Ty::Char | Ty::Str))
            && self.explicit_trait.as_ref().is_some_and(|(m, tr)| m == "fmt" && matches!(tr.as_str(), "Display" | "Debug"));
        // (a blanket impl's `fmt` only where its bounds hold of the type: serde's `impl<'de, T: Visitor<'de>> Expected
        // for T` is not a BTreeMap's, whose `self.map.fmt(f)` is Debug's)
        let blanket_fmt = || {
            let one = self.prog.blanket.get("fmt").copied();
            let all = self.prog.blanket_all.get("fmt").map(|v| v.as_slice()).unwrap_or(&[]);
            one.iter().chain(all).any(|&id| {
                let sg = &self.prog.sigs[id as usize];
                let bounds = sg.trait_of.as_deref().or(sg.impl_trait.as_deref()).and_then(|tr| self.prog.blanket_bounds.get(tr));
                bounds.is_none_or(|bs| blanket_impls_hold(self.prog, base, bs, &mut vec![], &mut vec![]))
            })
        };
        // (prim_method ends at the blanket impls' methods, whatever their bounds: not that answer)
        let is_blanket = |id: &u32| self.prog.blanket.get("fmt") == Some(id) || self.prog.blanket_all.get("fmt").is_some_and(|v| v.contains(id));
        let prim_fmt = self.prog.prim_method(base, "fmt").filter(|id| !is_blanket(id)).is_some();
        if !named_std && bound.is_none() && (prim_fmt || blanket_fmt() || self.prog.user_traits.iter().any(user_fmt)) {
            return Ok(None);
        }
        let tr = match self.explicit_trait.as_ref().filter(|(m, _)| m == "fmt") {
            Some((_, tr)) if matches!(tr.as_str(), "Display" | "Debug") => tr.clone(),
            Some(_) => return Ok(None),
            // (a value of a type parameter with a Display or Debug bound, `x: T` with `T: Debug`, in its instance: the
            // bound's, as rustc's lookup takes it, whatever is imported (bound_method_call's choice for other methods))
            None if bound.is_some() => bound.unwrap_or("Display").to_string(),
            None => match self.fmt_trait_for_type(base, pos, false)? {
                Some(tr) => tr.to_string(),
                None => return Ok(None),
            },
        };
        if let Ty::Box(payload) = base {
            // The Box impl forwards to the same trait on its contents. A
            // qualified call also preserves the result of a custom impl.
            let mut inner = Expr::Unary("*".into(), Box::new(paren(recv.clone())), Default::default());
            let mut ty = t;
            while let Ty::Ref(_, next) = ty {
                inner = Expr::Unary("*".into(), Box::new(paren(inner)), Default::default());
                ty = *next;
            }
            let receiver = Expr::Ref(false, Box::new(paren(inner)));
            let call = self.keep_expr(mcall(receiver, "fmt", vec![f.clone()]));
            if let Expr::MethodCall(receiver, ..) = call {
                self.lets.insert((&**receiver) as *const Expr as usize, Ty::Ref(false, payload));
            }
            self.explicit_traits.insert(call as *const Expr as usize, tr);
            return self.expr(call, expected).map(Some);
        }
        if let Ty::Struct(sid) = base {
            let own = |s: u32| format!("{}::<{tr}>::fmt", self.prog.structs[s as usize].name);
            if self.prog.index.contains_key(&own(sid)) || self.prog.index.contains_key(&own(self.prog.base_of(sid))) {
                self.explicit_trait = Some(("fmt".to_string(), tr));
                return Ok(None);
            }
        }
        let h = if tr == "Display" { "__exr_display_fmt" } else { "__exr_debug_fmt" };
        if !self.prog.index.contains_key(h) {
            return Ok(None);
        }
        let call = Expr::Call(Box::new(path_expr(h)), vec![Expr::Ref(false, Box::new(paren(recv.clone()))), f.clone()]);
        let call: &Expr = self.keep_expr(call);
        self.expr(call, expected).map(Some)
    }

    fn fmt_imports_at(&self, pos: Sp) -> u8 {
        let (line, column) = self.origin.diagnostic_pos(pos);
        self.prog.fmt_imports_at((line, column - 1))
    }

    pub(crate) fn fmt_trait_for_type(&self, ty: Ty, pos: Sp, visible_only: bool) -> R<Option<&'static str>> {
        let inside = self.prog.sigs.get(self.root as usize).and_then(|s| s.impl_trait.as_deref())
            .map(|t| t.split('<').next().unwrap_or(t).trim().rsplit("::").next().unwrap_or(t));
        let (display, debug) = (self.prog.implements(ty, "Display"), self.prog.implements(ty, "Debug"));
        let imports = self.fmt_imports_at(pos);
        let visible_display = display && (imports & 1 != 0 || inside == Some("Display"));
        let visible_debug = debug && (imports & 2 != 0 || inside == Some("Debug"));
        // Both traits may have been imported by different modules. In an
        // impl the trait itself is known to be in the current scope.
        if visible_display && visible_debug && !matches!(inside, Some("Display" | "Debug")) {
            return err(pos, "multiple applicable items in scope (E0034)");
        }
        let pick = |d, g| match (d, g) {
            (true, false) => Some("Display"),
            (false, true) => Some("Debug"),
            (true, true) if inside == Some("Debug") => Some("Debug"),
            (true, true) => Some("Display"),
            _ => None,
        };
        let visible = pick(visible_display, visible_debug);
        Ok(if visible_only { visible } else { visible.or_else(|| pick(display, debug)) })
    }

    /// `a.clone_from(&b)` of a type with no `clone_from` of its own (a number, a String, a collection, a derive):
    /// Clone's default through a prelude helper, with the normal two-phase borrow of a method receiver.
    #[cold]
    #[inline(never)]
    fn clone_from_method(&mut self, recv: &Expr, src: &Expr, expected: Option<Ty>, span: crate::parse::Span) -> R<Option<V>> {
        let Some(t) = self.peek(recv) else { return Ok(None) };
        let mut refs = 0;
        let mut base = t;
        while let Ty::Ref(true, i) = base {
            refs += 1;
            base = *i;
        }
        let Some(&helper) = self.prog.index.get("__exr_clone_from") else { return Ok(None) };
        if self.prog.has_param(base) || matches!(base, Ty::Dyn(..) | Ty::Slice(_) | Ty::Str) {
            return Ok(None);
        }
        let own = match base {
            Ty::Struct(sid) => self.prog.method(sid, "clone_from").is_some() || self.prog.self_default_method(sid, "clone_from").is_some(),
            _ => self.prog.prim_method(base, "clone_from").is_some(),
        };
        let user = |tr: &String| self.prog.traits.get(tr).is_some_and(|ds| ds.iter().any(|&d| self.prog.names[d as usize].rsplit("::").next() == Some("clone_from"))) && self.prog.implements(base, tr);
        if own || self.prog.blanket.contains_key("clone_from") || self.prog.user_traits.iter().any(user) {
            return Ok(None);
        }
        // (the place itself, in no parentheses: `&mut (n)` of a local that lives in a register is a copy's address)
        let mut place = recv.clone();
        while let Expr::Paren(i) = place {
            place = *i;
        }
        for _ in 0..refs {
            place = Expr::Unary("*".to_string(), Box::new(place), Default::default());
        }
        // Evaluate the receiver's address before the source. The borrow activates at the call.
        let raw: &Expr = self.keep_expr(Expr::RawRef(true, Box::new(place.clone())));
        let (address, ty) = self.expr(raw, None)?;
        let Some(address) = address else { return Ok(Some((None, ty))) };
        let Ty::Ptr(true, target) = ty else { return err(span.at, "invalid clone_from receiver") };
        let receiver = Ty::Ref(true, target);
        let temps = self.bk.call_temps.len();
        if self.bk_on() {
            // The receiver's dereferences are already explicit in the place.
            let deref = std::mem::replace(&mut self.bk.recv_deref, false);
            let loan = self.bk_loan_only(&place, true);
            self.bk.recv_deref = deref;
            if let Some(id) = loan {
                let loan = &mut self.bk.loans[id as usize];
                loan.quiet = false;
                let ev = borrowck::Ev::Acc(loan.place.clone(), borrowck::Acc::Borrow(id), loan.sp);
                if let Some(temp) = self.reserve_method_receiver(&ev) {
                    self.bk.activate = Some((ev, temp));
                }
            }
        }
        let result = self.call_fn(helper, Some((address, receiver)), &[src], None, expected, span.at);
        self.bk_call_temps_end(temps);
        result.map(Some)
    }

    pub(super) fn reserve_method_receiver(&mut self, ev: &borrowck::Ev) -> Option<u32> {
        let borrowck::Ev::Acc(place, borrowck::Acc::Borrow(loan), pos) = ev else { return None };
        let original = &self.bk.loans[*loan as usize];
        let reservation = borrowck::Loan { place: original.place.clone(), mutable: false, sp: original.sp, at: original.at, quiet: original.quiet, capture: original.capture };
        let id = self.bk.loans.len() as u32;
        self.bk.loans.push(reservation);
        self.bk.reserved.push(id);
        self.bk_push(Some(borrowck::Ev::Acc(place.clone(), borrowck::Acc::Borrow(id), *pos)));
        self.bk_call_temp(&[borrowck::Src::Loan(id)], true);
        self.bk.call_temps.last().copied()
    }

    /// `fmt::Pointer::fmt(p, f)` of a reference / raw pointer / Box: written as `{:p}` writes it, with the formatter's
    /// width and flags. None for another receiver (a type's own impl: the ordinary lookup)
    #[cold]
    #[inline(never)]
    fn radix_fmt_method(&mut self, recv: &Expr, t: Ty, f: &Expr, expected: Option<Ty>) -> R<Option<V>> {
        let Some(tr) = self.explicit_trait.as_ref().filter(|(m, _)| m == "fmt").map(|(_, tr)| tr.rsplit("::").next().unwrap_or(tr).to_string()) else {
            return Ok(None);
        };
        // (std's Pointer only: where the program has a Pointer of its own, std's is `__p_Pointer` and the program's
        // goes through its impls)
        if tr != if self.prog.traits.contains_key("__p_Pointer") { "__p_Pointer" } else { "Pointer" } {
            return Ok(None);
        }
        // (Pointer's receiver is `&self`: the pointer is what it points to, `&&u8`'s `&u8`)
        // (the pointer: `*recv` of a `&&u8` receiver, or the receiver itself, `r` of `fmt::Pointer::fmt(&r, f)` as the
        // method call has it)
        // (a fat one to a slice / str, `&str` / `&[T]` / `Box<[T]>`, too: `Pointer { addr, metadata }`; not a raw one, nor
        // one to a `dyn`)
        let ptr_like = |p: Ty| match p {
            Ty::Ref(_, i) | Ty::Box(i) => !i.is_unsized() || matches!(*i, Ty::Slice(_) | Ty::Str),
            Ty::Ptr(..) => !p.is_fat(),
            _ => false,
        };
        // (not `&E` of a type with its own Pointer impl, `Pointer::fmt(e_ref, f)`: E's impl, the ordinary lookup)
        let own = |p: Ty| matches!(p, Ty::Ref(_, Ty::Struct(_)));
        // (`&p` of a fat pointer the above does not take, a raw one (`*const [u8]`) or one to a `dyn`: p itself, its two
        // words read through the reference (never the address of the variable p, the outer reference's))
        let fat_behind = |p: Ty| {
            matches!(p, Ty::Ref(..) | Ty::Ptr(..) | Ty::Box(_)) && !ptr_like(p) && matches!(p, Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) if matches!(*i, Ty::Slice(_) | Ty::Str | Ty::Dyn(_)))
        };
        let unsupported = |p: Ty| matches!(p, Ty::Ref(..) | Ty::Ptr(..) | Ty::Box(_)) && !ptr_like(p) && !fat_behind(p);
        let ptr_at: Option<(Ty, bool)> = match t {
            Ty::Ref(_, p) if ptr_like(*p) || fat_behind(*p) => Some((*p, true)),
            Ty::Ref(_, p) if unsupported(*p) => None,
            p if ptr_like(p) && !own(p) => Some((p, false)),
            _ => None,
        };
        if ptr_at.is_none() {
            return Ok(None);
        }
        self.explicit_trait = None;
        let (rv, rt) = self.expr(recv, None)?;
        let Some(rv) = rv else { return Ok(Some((None, Ty::Never))) };
        let (fv, ft) = self.expr(f, None)?;
        let Some(fv) = fv else { return Ok(Some((None, Ty::Never))) };
        self.scopes.push(vec![]);
        self.bind("__exr_xv".into(), rt, Some(rv));
        self.bind("__exr_xf".into(), ft, Some(fv));
        let text = {
            // (by the evaluated receiver's type, which match ergonomics may give one more reference than peek's)
            let (pt, through) = match rt {
                Ty::Ref(_, p) if ptr_like(*p) || fat_behind(*p) => (*p, true),
                Ty::Ref(_, p) if unsupported(*p) => ptr_at.unwrap(),
                p if ptr_like(p) && !own(p) => (p, false),
                _ => ptr_at.unwrap(),
            };
            let tn = self.prog.tn(match pt {
                Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) => *i,
                _ => unreachable!(),
            });
            let p = if through { "*__exr_xv" } else { "__exr_xv" };
            let star = if matches!(pt, Ty::Box(_)) { format!("&*{p}") } else { p.to_string() };
            let dyn_pt = matches!(pt, Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) if matches!(*i, Ty::Dyn(_)));
            if through && fat_behind(pt) || through && dyn_pt {
                let w = if matches!(rt, Ty::Ref(..)) { "__exr_xv" } else { "&__exr_xv" };
                let h = if dyn_pt { "__exr_dyn_pointer_fmt" } else { "__exr_fat_pointer_fmt" };
                format!("{{ let (a, m) = __exr_fat_words({w}); {h}::<()>(a, m, __exr_xf) }}")
            } else if pt.is_fat() {
                format!("{{ let s = {star}; __exr_fat_pointer_fmt::<()>(s.as_ptr() as usize, s.len(), __exr_xf) }}")
            } else {
                format!("__exr_pointer_fmt::<()>({star} as *const {tn} as usize, __exr_xf)")
            }
        };
        let e = crate::parse::parse_expr(&text)?;
        let e = self.keep_expr(e);
        let r = self.expr(e, expected);
        self.scopes.pop();
        r.map(Some)
    }

    /// Whether recv is a parameter of a type parameter with a fmt trait among its bounds (`x: T` with `T: UpperHex`), as
    /// param_fmt_bound finds it: what its bounds say, not the traits the program imports
    fn param_has_fmt_bound(&self, recv: &Expr) -> bool {
        if self.env.params.is_empty() || self.generic_args.is_empty() {
            return false;
        }
        let Expr::Path(None, rp) = strip_paren(recv) else { return false };
        let Some(rn) = ident_of(rp) else { return false };
        let Some(declared) = self.generic_args.iter().find(|a| a.0 == rn).map(|a| a.1.clone()) else { return false };
        if self.scopes.iter().rposition(|s| s.iter().any(|b| b.0 == rn)) != Some(0) {
            return false;
        }
        let Some(g) = self.prog.sigs.get(self.root as usize).and_then(|s| s.generics.iter().find(|g| g.0 == declared)) else { return false };
        g.1.iter().any(|b| {
            matches!(
                b.split('<').next().unwrap_or(b).rsplit("::").next().map(str::trim),
                Some("Display" | "Debug" | "LowerHex" | "UpperHex" | "Binary" | "Octal" | "LowerExp" | "UpperExp" | "Pointer")
            )
        })
    }

    /// The trait bounds of a receiver which names a parameter of this function.
    fn parameter_bounds(&self, recv: &Expr) -> Option<&[String]> {
        if self.env.params.is_empty() || self.generic_args.is_empty() {
            return None;
        }
        let Expr::Path(None, rp) = strip_paren(recv) else { return None };
        let rn = ident_of(rp)?;
        let declared = self.generic_args.iter().find(|a| a.0 == rn).map(|a| a.1.clone())?;
        if self.scopes.iter().rposition(|s| s.iter().any(|b| b.0 == rn)) != Some(0) {
            return None;
        }
        Some(&self.prog.sigs.get(self.root as usize)?.generics.iter().find(|g| g.0 == declared)?.1)
    }

    /// Decide ambiguity from the parameter's written bounds in the generic body.
    #[cold]
    fn ambiguous_bound_method(&self, receiver: &Expr, method: &str) -> bool {
        // A reference or blanket impl may add a candidate at an earlier receiver step.
        if self.prog.ref_dispatch.contains_key(method) || self.prog.multi_blanket_methods.contains(method) {
            return false;
        }
        let Some(bounds) = self.parameter_bounds(receiver) else { return false };
        let Expr::Path(None, path) = strip_paren(receiver) else { return false };
        let Some(name) = ident_of(path) else { return false };
        let Some(declared) = self.generic_body.and_then(|body| body.sig.params.iter().find_map(|(pat, ty)| {
            matches!(pat, Pat::Ident(_, _, argument, None) if argument == name).then_some(ty)
        })) else { return false };
        let (depth, last_ref) = match declared {
            crate::parse::Ty::Ref(_, mutable, _) => (1, Some(*mutable)),
            _ => (0, None),
        };
        let mut first = None;
        let mut rank = usize::MAX;
        let mut ambiguous = false;
        for (id, owner) in super::bound_method_candidates(self.prog, bounds, method) {
            let sig = &self.prog.sigs[id as usize];
            let step = match sig.params.first() {
                Some(Ty::Param(0)) => 3 * depth,
                Some(Ty::Ref(mutable, Ty::Param(0))) => {
                    if last_ref == Some(*mutable) { 3 * (depth - 1) } else { 3 * depth + 1 + usize::from(*mutable) }
                }
                _ => return false,
            };
            if step < rank {
                first = Some(owner);
                rank = step;
                ambiguous = false;
            } else if step == rank && first != Some(owner) {
                ambiguous = true;
            }
        }
        ambiguous
    }

    /// The fmt trait a value of a type parameter takes from its bounds (`x: T` / `x: &T` with `T: Debug`), as
    /// bound_method_call finds the parameter: a parameter of the fn itself, not a `let` shadowing it. None without one
    /// such bound, or with both (rustc's E0034)
    fn param_fmt_bound(&self, recv: &Expr) -> Option<&'static str> {
        let bounds = self.parameter_bounds(recv)?;
        let has = |n: &str| bounds.iter().any(|b| b.split('<').next().unwrap_or(b).rsplit("::").next().map(str::trim) == Some(n));
        match (has("Display"), has("Debug")) {
            (true, false) => Some("Display"),
            (false, true) => Some("Debug"),
            _ => None,
        }
    }

    /// The fmt trait (Display or Debug) a value takes from the bounds of the type parameter it has in the generic body:
    /// a parameter `x: T` (param_fmt_bound), or what gen_ty finds, `self.0` / `self.inner` / `*r` of a `D` or `&D` with
    /// `D: Debug` (#1339). None without one such bound, or with both (rustc's E0034; `T: Error` gives both)
    fn generic_fmt_bound(&self, recv: &Expr) -> Option<&'static str> {
        if let Some(tr) = self.param_fmt_bound(recv) {
            return Some(tr);
        }
        if self.env.params.is_empty() {
            return None;
        }
        let mut g = self.gen_ty(recv, 0)?;
        while let Ty::Ref(_, i) = g {
            g = *i;
        }
        let Ty::Param(i) = g else { return None };
        let bounds = &self.prog.sigs.get(self.root as usize)?.generics.get(i as usize)?.1;
        let has = |n: &str| bounds.iter().any(|b| {
            b.split('<').next().unwrap_or(b).rsplit("::").next().map(str::trim) == Some(n) || self.prog.bound_implies(b, &[n], false, 0)
        });
        match (has("Display"), has("Debug")) {
            (true, false) => Some("Display"),
            (false, true) => Some("Debug"),
            _ => None,
        }
    }

    /// In a generic fn's instance, the U of its bound `T: Into<U>` whose T is t there (foldhash's `x.into() << n` with
    /// `T: Into<u128>`): what `x.into()` of a `x: T` converts to when nothing is expected of it (#256). None without
    /// such a bound, or with two that disagree
    /// `x.into()` of a placeholder (a type parameter of a generic fn checked with nothing calling it) into what its
    /// `T: Into<U>` bound gives: a U, by the bound, whatever impls of `From` the program or std has for U
    fn into_by_bound(&mut self, recv: &Expr, rt: Option<Ty>, target: Ty) -> Option<R<V>> {
        let r = rt.filter(|&r| self.prog.holds_placeholder(r, 0))?;
        if !self.converts_by_bound(recv, r, "Into", target) || !self.insts.lock().unwrap().lenient {
            return None;
        }
        Some(self.expr(recv, Some(r)).map(|(_, ty)| self.zero_of(if ty == Ty::Never { ty } else { target })))
    }

    /// Check a generic `TryInto` call with the result given by its parameter bound.
    #[cold]
    fn try_into_by_bound(&mut self, recv: &Expr, sid: u32) -> Option<R<V>> {
        if !self.prog.is_placeholder(sid) || !self.insts.lock().unwrap().lenient {
            return None;
        }
        let (destination, error) = self.prog.placeholder_try_into(sid)?;
        let &result = self.prog.struct_index.get("Result")?;
        let result = Ty::Struct(self.prog.instantiate(result, vec![destination, error]).ok()?);
        Some(self.expr(recv, Some(Ty::Struct(sid))).map(|(_, ty)| self.zero_of(if ty == Ty::Never { ty } else { result })))
    }

    /// Resolve a conversion of the abstract error before probing concrete From overloads.
    #[cold]
    fn into_from_try_into_error(&mut self, recv: &Expr, error: u32, target: Ty) -> Option<R<V>> {
        let (_, owner, member) = self.prog.assoc_placeholder_of(error)?;
        if member != "Error" || !self.prog.is_std_try_into(&owner) || self.prog.user_traits.contains("Into")
            || self.explicit_trait.as_ref().is_some_and(|(_, tr)| tr.rsplit("::").next() != Some("Into"))
            || self.prog.holds_placeholder(target, 0) || !self.insts.lock().unwrap().lenient
        {
            return None;
        }
        let source = Ty::Struct(error);
        if self.has_structured_bound("Into", source, &[target])
            || self.prog.tdb.select_rigid(self.prog, target, "From", &[source]).is_some()
            || self.prog.tdb.select_rigid(self.prog, source, "Into", &[target]).is_some()
        {
            return Some(self.expr(recv, Some(source)).map(|(_, ty)| self.zero_of(if ty == Ty::Never { ty } else { target })));
        }
        Some(err(SP, format!("the trait bound `{}: From<{}>` is not satisfied {}", self.prog.tn(target),
            placeholder_shown(self.prog, error), crate::traits::SOLVED_NO)))
    }

    fn conversion_bound_target(&self, recv: &Expr, t: Ty, trait_name: &str) -> Option<Ty> {
        let targets = self.conversion_bound_targets(recv, t, trait_name)?;
        let &first = targets.first()?;
        targets.iter().all(|&u| u == first).then_some(first)
    }

    /// Whether one of the bounds `T: Into<U>` on recv's type gives target as its U: with an expected type, two
    /// bounds of different targets do not make the conversion ambiguous (`t.into()` as the `String` a
    /// `T: Into<u32> + Into<String>` fn returns)
    fn converts_by_bound(&self, recv: &Expr, t: Ty, trait_name: &str, target: Ty) -> bool {
        self.conversion_bound_targets(recv, t, trait_name).is_some_and(|targets| targets.contains(&target))
    }

    /// The U of each bound `T: Into<U>` (or of trait_name) on recv's type, in the order the bounds are written. None
    /// outside a generic fn, or where a bound does not parse
    fn conversion_bound_targets(&self, recv: &Expr, t: Ty, trait_name: &str) -> Option<Vec<Ty>> {
        if self.env.params.is_empty() {
            return None;
        }
        let sig = self.prog.sigs.get(self.root as usize)?;
        // A and B can instantiate to the same concrete type with different Into targets.
        let declared = match self.gen_ty(recv, 0) {
            Some(Ty::Assoc(projection)) => return self.projected_bound_args(projection, trait_name),
            Some(param @ Ty::Param(_)) => param,
            _ => t,
        };
        let mut found = Vec::new();
        for (i, (g, bs)) in sig.generics.iter().enumerate() {
            // (x's type as the type inference left it, the parameter (by its index alone), or as the instance makes it)
            let hit = match declared {
                Ty::Param(k) => k as usize == i,
                _ => self.env.params.iter().any(|(n, it)| n == g && *it == t),
            };
            if !hit {
                continue;
            }
            for b in bs {
                let n = b.split('<').next().unwrap_or(b).trim();
                if n.rsplit("::").next() != Some(trait_name) || !b.contains('<') {
                    continue;
                }
                let f = crate::parse::parse_file(&format!("type __B = dyn {b};")).ok()?;
                let Some(crate::parse::ItemKind::Type(_, _, _, Some(crate::parse::Ty::Dyn(dbs)))) = f.items.first().map(|i| &i.kind) else { return None };
                let Some(crate::parse::Bound::Trait(_, p)) = dbs.first() else { return None };
                let Some(crate::parse::GArg::Ty(a)) = p.segs.last()?.args.first() else { return None };
                let u = self.parse_ty(a).ok()?;
                if !found.contains(&u) {
                    found.push(u);
                }
            }
        }
        Some(found)
    }

    /// A projected Into bound can give a receiver type to the next method in a chain.
    pub(crate) fn projected_into_result(&self, receiver: &Expr) -> Option<Ty> {
        if self.env.params.is_empty() || self.prog.user_traits.contains("Into") {
            return None;
        }
        let Ty::Assoc(projection) = self.gen_ty(receiver, 0)? else { return None };
        if self.inherent_into_on(self.peek(receiver)?) {
            return None;
        }
        match self.projected_bound_args(projection, "Into")?.as_slice() {
            [target] => Some(*target),
            _ => None,
        }
    }

    /// A trait method supplied by a where clause for a structured or reference receiver during generic checking.
    #[cold]
    pub(crate) fn method_from_where_bound(&self, e: &Expr, operator_trait: Option<&str>) -> Option<Expr> {
        let Expr::MethodCall(receiver, method, generics, args, span) = e else { return None };
        let predicates = self.prog.fn_preds.get(&self.root)?;
        let receiver_ty = self.peek(receiver)?;
        let pointee = self.strip_refs(receiver_ty);
        let base = match pointee {
            Ty::Struct(id) if !self.prog.is_placeholder(id) && self.prog.holds_placeholder(pointee, 0) => Some(self.prog.base_of(id)),
            _ => None,
        };
        // The reference-to-parameter method path retains higher-ranked region obligations.
        let allow_ref = operator_trait.is_none() && matches!(receiver_ty, Ty::Ref(..))
            && !self.prog.is_placeholder_ty(pointee) && !Program::std_inherent(pointee, method);
        if base.is_none() && !allow_ref {
            return None;
        }
        if operator_trait.is_none() && self.prog.fns_named(method).is_some_and(|fns| fns.iter().any(|&id| {
            let sig = &self.prog.sigs[id as usize];
            sig.has_self && sig.impl_trait.is_none() && sig.trait_of.is_none() && self.self_fits(id, pointee)
        })) {
            return None;
        }
        let sig = &self.prog.sigs[self.root as usize];
        let names: Vec<&str> = sig.generics.iter().map(|g| g.0.as_str()).collect();
        let types: Vec<Ty> = names.iter().map(|name| self.env.params.iter().find(|g| g.0 == *name).map(|g| g.1)).collect::<Option<_>>()?;
        let depth_of = |target| {
            std::iter::successors(Some(receiver_ty), |ty| match *ty {
                Ty::Ref(_, inner) => Some(*inner),
                _ => None,
            }).position(|ty| ty == target)
        };
        let mut selected = None;
        let mut ambiguous = false;
        for (subject, qualifier, bounds) in predicates {
            let subject_ty = self.prog.pred_subject(subject, qualifier, sig, &names, &types).or_else(|| {
                // A projection within this receiver's type may still be rigid in the caller's environment.
                if let crate::types::TySyn::App(name, _) = subject
                    && base.is_some_and(|id| self.prog.struct_index.get(name) == Some(&id))
                {
                    return self.resolve_body_ty(subject).ok();
                }
                None
            });
            let Some(self_ty) = subject_ty else { continue };
            let reference = matches!(self_ty, Ty::Ref(..));
            if !(base.is_some() && self_ty == pointee || allow_ref && reference) {
                continue;
            }
            let Some(depth) = depth_of(self_ty) else { continue };
            for bound in bounds {
                let Some((trait_name, trait_args)) = crate::ast_summary::bound_args(bound) else { continue };
                if self.explicit_trait.as_ref().is_some_and(|(name, tr)| name == method && tr != &trait_name) {
                    continue;
                }
                if let Some(wanted) = operator_trait {
                    if trait_name != wanted {
                        continue;
                    }
                    let rhs = match trait_args.as_slice() {
                        [] => self_ty,
                        [rhs] => {
                            let Ok(rhs) = self.prog.resolve_g(rhs, &names) else { continue };
                            self.prog.subst(rhs, &types)
                        }
                        _ => continue,
                    };
                    if args.first().and_then(|arg| self.peek(arg)) != Some(rhs) {
                        continue;
                    }
                }
                let Some(declarations) = self.prog.traits.get(&trait_name) else { continue };
                let id = declarations.iter().copied().find(|&id| {
                    let declaration = &self.prog.sigs[id as usize];
                    declaration.has_self && declaration.params.len() == args.len() + 1
                        && self.prog.names[id as usize].rsplit("::").next() == Some(method)
                });
                let Some(id) = id else { continue };
                if reference && (self.prog.ref_trait_hidden(&trait_name)
                    || !(self.prog.holds_placeholder(self_ty, 0) || trait_args.iter().any(|ty| {
                        self.prog.resolve_g(ty, &names).ok().is_some_and(|ty| self.prog.holds_placeholder(self.prog.subst(ty, &types), 0))
                    })))
                {
                    continue;
                }
                let borrow = self.prog.recv_code(id);
                let receiver = match borrow {
                    0 => self_ty,
                    1 => Ty::Ref(false, intern(self_ty)),
                    2 => Ty::Ref(true, intern(self_ty)),
                    _ => continue,
                };
                // Probe an existing reference before the autoref that would recreate it after dereferencing.
                let rank = depth_of(receiver).map_or((depth, borrow), |d| (d, 0));
                if selected.is_none_or(|(current, _, _, _)| rank < current) {
                    selected = Some((rank, (depth, borrow), self_ty, bound));
                    ambiguous = false;
                } else if selected.is_some_and(|(current, _, _, _)| rank == current) {
                    ambiguous = true;
                }
            }
        }
        if ambiguous {
            return None;
        }
        let (_, (derefs, borrow), self_ty, bound) = selected?;
        let self_source = self.prog.dyn_src(self_ty, "")?;
        let Expr::Path(qualified, mut path) = crate::parse::parse_expr(&format!("<{self_source} as {bound}>::{method}")).ok()? else { return None };
        let (method_segment, trait_segments) = path.segs.split_last_mut()?;
        method_segment.args = generics.clone();
        trait_segments.last_mut()?.args.retain(|arg| !matches!(arg, GArg::Bind(..)));
        path.pos = span.at;
        let mut receiver = (**receiver).clone();
        for _ in 0..derefs {
            receiver = Expr::Unary("*".into(), Box::new(receiver), *span);
        }
        if borrow != 0 {
            receiver = Expr::Ref(borrow == 2, Box::new(receiver));
        }
        let args = std::iter::once(receiver).chain(args.iter().cloned()).collect();
        Some(Expr::Call(Box::new(Expr::Path(qualified, path)), args))
    }

    /// The type expected from `MaybeUninit::uninit().assume_init()` also fixes the receiver's type.
    fn uninit_receiver_hint(&self, recv: &Expr, method: &str, expected: Option<Ty>) -> Option<Ty> {
        if method != "assume_init" {
            return None;
        }
        let expected = expected.filter(|&ty| !self.prog.has_param(ty) && !has_hole(self.prog, ty))?;
        let Expr::Call(function, args) = strip_paren(recv) else { return None };
        let Expr::Path(None, path) = strip_paren(function) else { return None };
        let [.., owner, method] = path.segs.as_slice() else { return None };
        if !args.is_empty() || method.name != "uninit" || !owner.args.is_empty() || !method.args.is_empty() {
            return None;
        }
        let id = *self.prog.struct_index.get(&owner.name)?;
        if !matches!(owner.name.as_str(), "MaybeUninit" | "__p_MaybeUninit") || !self.prog.is_prelude_ty(Ty::Struct(id)) {
            return None;
        }
        match path.segs.as_slice() {
            [_, _] if !path.global => {}
            [root, module, _, _] if matches!(root.name.as_str(), "std" | "core") && module.name == "mem" => {}
            _ => return None,
        }
        self.prog.instantiate(id, vec![expected]).ok().map(Ty::Struct)
    }

    /// The result of Option::as_ref fixes the output type of a preceding Option::map.
    fn option_as_ref_receiver_hint(&self, recv: &Expr, expected: Option<Ty>) -> Option<Ty> {
        let Ty::Struct(result) = expected? else { return None };
        if self.std_struct_name(result) != "Option" {
            return None;
        }
        let [Ty::Ref(false, item)] = self.prog.structs[result as usize].args.as_slice() else { return None };
        self.option_map_result_hint(recv, self.prog.base_of(result), **item)
    }

    /// The fallback to Option::unwrap_or also constrains the preceding map's callback result.
    fn option_unwrap_or_map_hint(&self, recv: &Expr, fallback: &Expr) -> Option<Ty> {
        let &option = self.prog.struct_index.get("Option")?;
        self.option_map_result_hint(recv, option, self.peek(fallback)?)
    }

    fn option_map_result_hint(&self, recv: &Expr, option: u32, item: Ty) -> Option<Ty> {
        let Expr::MethodCall(_, name, _, _, _) = strip_paren(recv) else { return None };
        if name != "map" || self.std_struct_name(option) != "Option" || self.prog.has_param(item) || has_hole(self.prog, item) {
            return None;
        }
        self.prog.instantiate(option, vec![item]).ok().map(Ty::Struct)
    }

    /// Result::map_err keeps the receiver's success type. It can determine the
    /// result of a generic receiver call before its associated error is solved.
    fn result_map_err_receiver_hint(&self, recv: &Expr, expected: Option<Ty>) -> Option<Ty> {
        let Ty::Struct(result) = expected? else { return None };
        if self.std_struct_name(result) != "Result" {
            return None;
        }
        let [success, _] = self.prog.structs[result as usize].args.as_slice() else { return None };
        if self.prog.has_param(*success) || has_hole(self.prog, *success) {
            return None;
        }
        let Expr::Call(function, _) = strip_paren(recv) else { return None };
        let Expr::Path(None, path) = strip_paren(function) else { return None };
        if path.segs.iter().any(|segment| !segment.args.is_empty()) {
            return None;
        }
        let sig = &self.prog.sigs[self.fn_item(function)? as usize];
        let Ty::Struct(source) = sig.ret else { return None };
        if !sig.is_generic() || self.prog.base_of(source) != self.prog.base_of(result) {
            return None;
        }
        let [pattern, _] = self.prog.structs[source as usize].args.as_slice() else { return None };
        let mut solved = vec![None; sig.generics.len()];
        if !self.prog.match_ty_exact(*pattern, *success, &mut solved) {
            return None;
        }
        self.solve_assoc_bounds(sig, &mut solved);
        let ty = self.prog.partial_subst(sig.ret, &solved);
        (!self.prog.has_param(ty) && !has_hole(self.prog, ty)).then_some(ty)
    }

    /// An inherent `into` whose receiver matches the method probe before conversions.
    fn inherent_into_on(&self, r: Ty) -> bool {
        match r {
            // (a placeholder bounded by a trait of the program's that declares `into`: a bound's method is a candidate
            // of the parameter's own, ahead of std's blanket Into (`t.into()` of a `T: MyInto`))
            // (or by one of its supertraits, `T: Sup` of a `trait Sup: MyInto`). A method taking self by value only: an
            // associated fn or a `&self` one is no candidate of the by-value step, which std's Into meets first
            Ty::Struct(sid) if self.prog.is_placeholder(sid) => {
                let Some(bounds) = self.prog.structs[sid as usize].placeholder.as_ref() else { return false };
                let declaring: Vec<&str> = self.prog.user_traits.iter().map(String::as_str).filter(|tr| {
                    self.prog.traits.get(*tr).is_some_and(|ms| ms.iter().any(|&m| self.prog.names[m as usize].rsplit("::").next() == Some("into")
                        && self.prog.sigs[m as usize].has_self && !matches!(self.prog.sigs[m as usize].params.first(), Some(Ty::Ref(..)))))
                }).collect();
                !declaring.is_empty() && bounds.iter().any(|b| self.prog.bound_implies(b, &declaring, false, 0))
            }
            Ty::Struct(sid) => self.prog.self_method_of(sid, "into").is_some_and(|id| {
                self.self_fits(id, Ty::Struct(sid)) && !matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(..)))
            }),
            // Only a method taking this reference at this probe step precedes the blanket Into for it.
            Ty::Ref(m, Ty::Struct(sid)) => self.prog.self_method_of(*sid, "into").is_some_and(|id| {
                self.self_fits(id, Ty::Struct(*sid)) && matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(rm, _)) if *rm == m)
            }),
            _ => false,
        }
    }

    fn method_call_inner(&mut self, e: &Expr, expected: Option<Ty>) -> R<V> {
        let Expr::MethodCall(recv, method, gargs, margs, msp) = e else { unreachable!() };
        let msp = *msp;
        if self.user_code && self.explicit_trait.is_none() && !self.env.params.is_empty()
            && self.prog.multi_trait_methods.contains(method) && self.ambiguous_bound_method(recv, method)
        {
            return err(msp.at, format!("multiple applicable items in scope {}", super::RIGID_METHOD_AMBIGUITY));
        }
        if matches!(method.as_str(), "push" | "into_vec") && self.explicit_trait.is_none()
            && !self.texts.os_string_calls.is_empty()
            && self.texts.os_string_calls.contains(&(msp.at, crate::ast_infer::expr_hash(e)))
        {
            if method == "into_vec" {
                let call = self.keep_expr(Expr::Call(Box::new(path_expr("__exr_os_string_into_vec")), vec![(**recv).clone()]));
                return self.expr(call, expected);
            }
            let call = self.keep_expr(Expr::MethodCall(recv.clone(), "__push_os".into(), gargs.clone(), margs.clone(), msp));
            return self.method_call_inner(call, expected);
        }
        if method == "to_owned" && self.explicit_trait.is_none()
            && self.texts.path_to_owned.contains(&crate::ast_infer::expr_hash(e))
        {
            let call = self.keep_expr(Expr::MethodCall(recv.clone(), "to_path_buf".into(), Vec::new(), Vec::new(), msp));
            return self.method_call_inner(call, expected);
        }
        if self.prog.path_strip_prefix.is_some() && method == "strip_prefix" && self.explicit_trait.is_none()
            && let [prefix] = margs.as_slice()
            && self.peek(recv).is_some_and(|ty| self.strip_refs(ty) == Ty::Str)
            && let Some(Ty::Struct(result)) = self.peek(e)
            && self.std_struct_name(result) == "Result"
            && let [Ty::Ref(_, Ty::Str), Ty::Struct(error)] = self.prog.structs[result as usize].args.as_slice()
            && self.std_struct_name(*error) == "StripPrefixError"
        {
            let callee = with_targs("__exr_path_strip_prefix", gargs, msp.at);
            let call = self.keep_expr(Expr::Call(Box::new(callee), vec![(**recv).clone(), prefix.clone()]));
            return self.expr(call, expected);
        }
        if method == "as_deref" && gargs.is_empty() && margs.is_empty() && self.explicit_trait.is_none()
            && let Some(receiver_ty) = self.peek(recv)
            && let Ty::Struct(option) = self.strip_refs(receiver_ty)
            && self.std_struct_name(option) == "Option"
            && let [Ty::Struct(payload)] = self.prog.structs[option as usize].args.as_slice()
            && self.prog.implements(Ty::Struct(*payload), "Deref")
            && self.prog.self_method_of(option, method).is_none_or(|id| !self.self_fits(id, Ty::Struct(option)))
            && self.prog.index.contains_key("__exr_option_as_deref")
        {
            let arg = if matches!(receiver_ty, Ty::Ref(..)) { (**recv).clone() } else { Expr::Ref(false, recv.clone()) };
            let call = self.keep_expr(Expr::Call(Box::new(path_expr("__exr_option_as_deref")), vec![arg]));
            return self.expr(call, expected);
        }
        // (a value of a type parameter's associated type: the method its bounds give, `map.end()` of `S::SerializeMap`)
        if let Some(ne) = self.assoc_bound_method_call(recv, method, gargs, margs) {
            let ne: &Expr = self.keep_expr(ne);
            return self.expr(ne, expected);
        }
        if !self.env.params.is_empty() && self.prog.any_placeholder() && let Some(call) = self.method_from_where_bound(e, None) {
            let call = self.keep_expr(call);
            return self.expr(call, expected);
        }
        // (a method of an impl for a reference to the object, `impl Tr for &dyn Tr` (`__dyn_Tr::__ref_f`), whose self is
        // the receiver as it is: `(&x).f()` of an `x: &dyn Tr` (`f(&self)` at `&&dyn Tr`), `x.h()` of a `self` one.
        // rustc's probe takes it at its first step, before the object's own (the vtable's) a deref further)
        if self.prog.any_dyn_ref_impl
            && let Some(rt @ Ty::Ref(..)) = self.peek(recv)
            && Self::dyn_ref_principal(rt).is_some()
            && let Some(call) = self.dyn_ref_impl_call(recv, rt, method, gargs, margs)
        {
            let call = self.keep_expr(call);
            return self.expr(call, expected);
        }
        // (a trait's default method of an impl for a reference that leaves it out, `impl Tr for &u8 {}`: rustc's probe
        // takes it where that reference is Self, `(&x).f()` of an `x: &u8` at `&&u8`, before the referent's own a step
        // further, or by the autoref of a receiver whose type has no method of the name)
        if self.user_code && self.explicit_trait.as_ref().is_none_or(|(m, _)| m != method)
            && !self.prog.ref_impl_defaults(method).is_empty()
            && let Some(rt) = self.peek(recv)
            && let Some(call) = self.ref_impl_default_call(recv, rt, method, gargs, margs)
        {
            let call = self.keep_expr(call);
            return self.expr(call, expected);
        }
        // A derived comparison can apply at the receiver's own type, before autoderef.
        if let [arg] = margs.as_slice()
            && gargs.is_empty()
            && matches!(method.as_str(), "eq" | "ne" | "partial_cmp" | "cmp")
            && let Some(result) = self.derived_unsized_newtype_cmp(recv, method, arg, expected, msp)?
        {
            return Ok(result);
        }
        if let Some(r) = self.rhs_cmp_method(e)? {
            return Ok(r);
        }
        // (a method of what a prelude `Pin<&mut &[u8]>` points at, which is no struct: `self.len()` of `self: Pin<&mut
        //  &[u8]>` (tokio's `impl AsyncRead for &[u8]`), called on `*self`, the `&[u8]`. Not Pin's own, nor a method
        //  that takes the pin, `self: Pin<&mut Self>`)
        let receiver_type = self.peek(recv);
        if let Some(Ty::Struct(sid)) = receiver_type {
            // The Pin itself is the receiver of an inherent method with
            // `self: Pin<&mut Self>`. The object's vtable and Deref do not
            // supply that method.
            let receiver = Ty::Struct(sid);
            if self.explicit_trait.is_none()
                && let Some((mutable, Ty::Dyn(object))) = self.prog.pinned_reference(receiver)
                && self.prog.method(sid, method).is_none_or(|id| self.prog.sigs[id as usize].impl_trait.is_some())
            {
                let (principal, _) = self.dyn_trait_args(object);
                let base = principal.rsplit("::").next().unwrap_or(&principal);
                let name = format!("__dyn_{base}::{method}");
                let first = self.prog.index.get(&name).copied();
                let mut candidates = first.into_iter().chain(self.prog.overloads.get(&name).into_iter().flatten().copied());
                if let Some(id) = candidates.find(|&id| {
                    let sig = &self.prog.sigs[id as usize];
                    sig.has_self && sig.impl_trait.is_none() && sig.params.first() == Some(&receiver)
                })
                {
                    let vtable_method = self.prog.dyn_methods(&principal).into_iter().any(|other| {
                        let sig = &self.prog.sigs[other as usize];
                        sig.has_self && self.prog.names[other as usize].rsplit("::").next() == Some(method)
                            && sig.params.first().and_then(|&ty| self.prog.pinned_reference(ty))
                                == Some((mutable, Ty::Param(0)))
                    });
                    if vtable_method && self.user_code {
                        return err(msp.at, format!("multiple applicable items in scope for `{method}` (E0034)"));
                    }
                    self.check_unsafe_call(id, msp.start)?;
                    let args: Vec<&Expr> = std::iter::once(recv.as_ref()).chain(margs.iter()).collect();
                    let tf = (!gargs.is_empty()).then_some(gargs.as_slice());
                    return self.call_fn(id, None, &args, tf, expected, msp.at);
                }
            }
            let base = self.prog.base_of(sid);
            let pin = self.prog.structs[base as usize].name == "Pin" && self.prog.struct_item.get(base as usize).is_none_or(|&i| i >= self.prog.prelude_from);
            if pin && method == "poll" && self.user_code && self.prog.deny_future_prelude_collision
                && self.edition() < 2024 && self.explicit_trait.is_none() && !self.prog.has_mods
                && let [Ty::Ref(true, future)] = self.prog.structs[sid as usize].args.as_slice()
                && (matches!(**future, Ty::Struct(f) if self.prog.is_async_fut(f)) || self.prog.implements(**future, "Future"))
                && let Ok(Some((tr, step))) = self.method_pick(Ty::Struct(sid), method, None)
                && step > 0 && self.prog.user_traits.contains(tr)
                && !self.parameter_bounds(recv).is_some_and(|bounds| bounds.iter().any(|bound| {
                    bound.split('<').next().unwrap_or(bound).trim() == tr
                }))
            {
                let start = expr_start(recv);
                let (line, column) = self.origin.diagnostic_pos(if start.line != 0 { start } else { msp.at });
                if self.prog.denies_future_collision_at((line, column.saturating_sub(1))) {
                    return err(msp.at, "trait method `poll` will become ambiguous in Rust 2024");
                }
            }
            // (a method that takes this pin, of an impl for the reference it points at, `impl AsyncRead for &[u8]`'s
            //  `poll_read(self: Pin<&mut Self>, ..)`: that impl's, called with the pin)
            if pin && matches!(self.prog.structs[sid as usize].args.first(), Some(Ty::Ref(_, Ty::Ref(..)))) {
                let suffix = format!("::__ref_{method}");
                let pt = Ty::Struct(sid);
                // (also of an impl over a parameter, std's `impl<F: Future + ?Sized> Future for &mut F`: `f.as_mut().poll(cx)`
                //  of a `Pin<&mut &mut Receiver>` in a block_on given `&mut rx`)
                let fits = |i: usize| {
                    let sg = &self.prog.sigs[i];
                    sg.params.first().is_some_and(|&p0| p0 == pt || (!sg.generics.is_empty() && self.prog.match_ty_exact(p0, pt, &mut vec![None; sg.generics.len()])))
                };
                let cand = (0..self.prog.names.len()).find(|&i| self.prog.names[i].ends_with(&suffix) && self.prog.sigs[i].params.first() == Some(&pt))
                    .or_else(|| (0..self.prog.names.len()).find(|&i| self.prog.names[i].ends_with(&suffix) && fits(i)));
                if let Some(c) = cand {
                    // (an `unsafe fn` of the impl: E0133 at the method call outside `unsafe`, as the path call below has no
                    // position of its own)
                    self.check_unsafe_call(c as u32, msp.start)?;
                    let f = self.prog.names[c].clone();
                    let mut args = vec![(**recv).clone()];
                    args.extend(margs.iter().cloned());
                    let call: &Expr = self.keep_expr(Expr::Call(Box::new(with_targs(f.split('#').next().unwrap_or(&f), gargs, msp.at)), args));
                    if self.prog.index.get(f.split('#').next().unwrap_or(&f)).copied() != Some(c as u32) {
                        self.keep_overload.set(Some(c as u32));
                    }
                    let r = self.expr(call, expected);
                    self.keep_overload.set(None);
                    return r;
                }
            }
            let pointee = match self.prog.structs[sid as usize].args.first() {
                Some(Ty::Ref(_, i @ Ty::Ref(..))) => Some(**i),
                _ => None,
            };
            if let Some(pt) = pointee.filter(|_| {
                pin && self.prog.method(sid, method).is_none()
                    && !self.prog.names.iter().zip(&self.prog.sigs).any(|(n, sg)| {
                        n.rsplit("::").next() == Some(method.as_str()) && matches!(sg.params.first(), Some(Ty::Struct(ps)) if self.prog.base_of(*ps) == base)
                    })
            }) {
                // (called on the pin's own pointer, `p.pointer.m()` of type `&mut &[u8]`: a `&mut self` method of the
                // reference's impl writes the reference the pin points at, not a copy of it)
                let _ = pt;
                let d = Expr::Field(recv.clone(), "pointer".into(), Default::default());
                let ne: &Expr = self.keep_expr(Expr::MethodCall(Box::new(d), method.clone(), gargs.clone(), margs.clone(), msp));
                return self.expr(ne, expected);
            }
        }
        // A receiver's autoref selects Index or IndexMut before the indexed place
        // is evaluated. Unsized outputs also need their reference representation.
        let mut root = strip_paren(recv);
        let indexed = loop {
            match root {
                Expr::Index(base, key, _) if !matches!(&**key, Expr::Range(..)) && self.user_index_ty(base, key) => break true,
                // Struct indexing can need a mutable borrow or a fat reference for an unsized output.
                Expr::Index(base, key, _)
                    if !matches!(&**key, Expr::Range(..))
                        && matches!(self.peek(base).map(|t| self.strip_refs(t)), Some(Ty::Struct(sid))
                            if self.vec_fields(sid).is_none()
                                && (self.prog.method(sid, "index_mut").is_some()
                                    || matches!(self.peek(recv), Some(Ty::Slice(_) | Ty::Str))
                                        && self.prog.method(sid, "index").is_some())) =>
                {
                    break true
                }
                Expr::Field(base, ..) | Expr::Index(base, ..) => root = strip_paren(base),
                Expr::Unary(op, base, _) if op == "*" => root = strip_paren(base),
                _ => break false,
            }
        };
        if indexed && let Some(rt) = self.peek(recv)
        {
            let mut_of = |this: &Self, t: Ty| this.takes_mut_self(t, method) || crate::program::Program::mut_self_inherent(t, method) || this.deref_mut_recv(t, method).is_some();
            // (through Boxes too, which the receiver's walk dereferences: `items[k].update()` of a `Box<Counter>`
            // output and `Counter::update(&mut self)`)
            let mut mutable = mut_of(self, rt);
            let mut bt = rt;
            while let (false, Ty::Box(i)) = (mutable, bt) {
                bt = *i;
                mutable = mut_of(self, bt);
            }
            if mutable || matches!(rt, Ty::Slice(_) | Ty::Str) {
                let ne: &Expr = self.keep_expr(Expr::MethodCall(Box::new(Expr::Paren(Box::new(Expr::Ref(mutable, recv.clone())))), method.clone(), gargs.clone(), margs.clone(), msp));
                return self.expr(ne, expected);
            }
        }
        // (E0624: a private fn of the receiver's inherent impl, where the program has such)
        if self.explicit_trait.is_none()
            && self.prog.field_priv.as_deref().is_some_and(|fp| !fp.methods.is_empty())
            && let Some(receiver) = self.peek(recv)
            && let Ty::Struct(sid) = self.strip_refs(receiver)
            && let Err(private) = self.method_privacy(sid, method, msp.at)
        {
            let wrap = if let Ty::Ref(mutable, _) = receiver { Some(mutable) } else { None };
            if self.prog.self_method_at(sid, method, wrap).is_none_or(|id| self.prog.sigs[id as usize].impl_trait.is_none())
                && self.prog.self_default_method(sid, method).is_none()
            {
                return Err(private);
            }
        }
        // (#360: a receiver of a number, a char, a bool, a str, a slice or an array under references, beside a method of
        // the program's traits of the name: rustc's probe, Program::prim_probe. A fn of the program's it takes runs here;
        // where it takes the type's own method or a std trait's (prim_own), no impl of the program's takes the call)
        let mut prim_own = false;
        // (not a value of a type parameter, whose method is its bound's whatever the instance makes it: the walk of
        // ref_impl_pick, and the lookup's)
        let of_param = || {
            let mut g = self.gen_ty(recv, 0);
            while let Some(Ty::Ref(_, i)) = g {
                g = Some(*i);
            }
            // (or a parameter the fn declares with a type parameter, `x: T` / `x: &T`, whose bound's method rustc
            // calls (bound_method_call), which gen_ty sees only where the program has impls for references)
            matches!(g, Some(Ty::Param(_)))
                || matches!(strip_paren(recv), Expr::Path(None, rp) if ident_of(rp).is_some_and(|rn| self.generic_args.iter().any(|a| a.0 == rn) && self.scopes.iter().rposition(|s| s.iter().any(|b| b.0 == rn)) == Some(0)))
        };
        // The ordinary lookup selects among scoped traits. A builtin can still win the receiver probe in those scopes.
        if self.user_code && self.explicit_trait.is_none() && self.prog.has_scoped_scalar_method(method) && !of_param()
            && let Some(receiver) = self.peek(recv)
        {
            let (line, column) = self.origin.diagnostic_pos(msp.at);
            let position = self.prog.trait_import_position(line, column.saturating_sub(1));
            match self.prog.scoped_scalar_method(receiver, method, position) {
                Ok(Some(crate::program::PrimPick::Fn(id, derefs, autoref))) => {
                    // (the receiver's and the result's trees for the region check, as the ordinary primitive call's)
                    let r = self.ref_impl_call_at(recv, id, (derefs, autoref), gargs, margs, expected, msp, true);
                    self.rg_took_call(e);
                    return r;
                }
                Err(()) => return err(msp.at, format!("multiple applicable items in scope for `{method}` (E0034)")),
                _ => {}
            }
        }
        let scoped_traits = !self.prog.trait_scopes.is_empty();
        if self.user_code && !self.prog.user_trait_methods(method).is_empty() && !of_param() {
            if let Some(rt) = self.peek(recv).filter(|&ty| !scoped_traits || Program::std_inherent(ty, method)) {
                let named = self.explicit_trait.as_ref().filter(|(m, _)| m == method).map(|(_, t)| t.clone());
                match self.prog.prim_probe(rt, method, named.as_deref()) {
                    Some(crate::program::PrimPick::Fn(f, derefs, autoref)) if !scoped_traits => return self.ref_impl_call(recv, f, derefs, autoref, gargs, margs, expected, msp),
                    Some(crate::program::PrimPick::Own) => prim_own = true,
                    _ => {}
                }
            }
        }
        // (`(*s).m()` / `(**self).m()` reaching a `str` or a slice: its method takes it by reference, so the receiver is
        // the reference again, `(&*s).m()` (`&mut *s` through a `&mut`), not `*s` as a value (whose size is not known).
        // A trait object's place has its own lowering (dyn_method_call_on))
        if let Expr::Unary(op, inner, _) = strip_paren(recv) {
            if op == "*" {
                if let Some(Ty::Ref(m, u)) = self.peek(inner) {
                    if matches!(*u, Ty::Str | Ty::Slice(_)) {
                        // (through a `&mut`, borrowed mutably only for a method that takes `&mut self`: `(*s).len()`
                        // reads, so a shared loan of `*s` beside it stays fine. A program's method is the one of its
                        // impl for the str / slice (`impl Halve for [i32]`), not another trait's of the name)
                        let mutates = || match self.prog.prim_method(*u, method) {
                            Some(i) => matches!(self.prog.sigs[i as usize].params.first(), Some(Ty::Ref(true, _))),
                            None => MUT_SLICE_METHODS.contains(&method.as_str()) || method.ends_with("_mut"),
                        };
                        // (an impl for references that rustc's probe takes at the `&` autoref of the place comes before
                        // the str's / slice's `&mut self` method: `(*s).as_mut_ptr()` beside `impl<T: ?Sized> Tr for &T`'s
                        // `as_mut_ptr(self)` borrows `&*s`)
                        let shared_impl = self.user_code
                            && self.prog.ref_dispatch.get(method.as_str()).is_some_and(|all| matches!(self.ref_impl_walk(all, *u, method, None, 0), Some((_, 0, Some(false)))));
                        let r = Expr::Ref(m && !shared_impl && mutates(), Box::new(strip_paren(recv).clone()));
                        let ne: &Expr = self.keep_expr(Expr::MethodCall(Box::new(r), method.clone(), gargs.clone(), margs.clone(), msp));
                        return self.expr(ne, expected);
                    }
                }
                // (and through an owner's Deref: `(**c).to_owned()` with `c: &Arc<Path>`, `(*b).len()` with `b:
                // Box<str>`, Rc / Cow of a str: `(&*b).m()`, `&mut *b` for a `&mut self` method of a Box or a
                // DerefMut owner)
                let owner = self.peek(inner);
                if matches!(owner, Some(Ty::Box(_) | Ty::Struct(_))) && matches!(self.peek(recv), Some(Ty::Str)) {
                    let mutable = match owner {
                        Some(Ty::Box(_)) => true,
                        // (the prelude's String, whose DerefMut to str is built in)
                        Some(Ty::Struct(s)) => self.prog.structs[s as usize].name == "String" || self.prog.deref_mut_of.contains(&self.prog.base_of(s)),
                        _ => false,
                    } && match self.prog.prim_method(Ty::Str, method) {
                        Some(i) => matches!(self.prog.sigs[i as usize].params.first(), Some(Ty::Ref(true, _))),
                        None => MUT_SLICE_METHODS.contains(&method.as_str()) || method.ends_with("_mut"),
                    };
                    let r = Expr::Ref(mutable, Box::new(strip_paren(recv).clone()));
                    let ne: &Expr = self.keep_expr(Expr::MethodCall(Box::new(r), method.clone(), gargs.clone(), margs.clone(), msp));
                    return self.expr(ne, expected);
                }
            }
        }
        if let Some(call) = self.generic_blanket_ref_call(recv, method, gargs, margs) {
            let call = self.keep_expr(call);
            return self.expr(call, expected);
        }
        // (#144: a method of `impl<T: B> Tr for &T` that rustc's probe takes for this receiver, which runs the impl's
        // own code (or the trait's default with Self = &X): `n.name()` of `n: N` with N = &S)
        if !self.prog.ref_dispatch.is_empty() && !prim_own {
            match self.ref_impl_pick(recv, method) {
                Ok(Some((f, derefs, autoref))) => return self.ref_impl_call(recv, f, derefs, autoref, gargs, margs, expected, msp),
                Ok(None) => {}
                Err(e) => return Err(self.at(msp.at, e)),
            }
        }
        // (a Box or a Deref struct over a scalar with `impl Get for &isize`'s `get(self)`: `(&*x).get()`, the probe's
        // autoref at the scalar's step (regions/rcvr-borrowed-to-region))
        if self.explicit_trait.is_none() && !prim_own && self.prog.scalar_ref_impls()
            && let Some(t @ (Ty::Box(_) | Ty::Struct(_) | Ty::Ref(_, Ty::Box(_) | Ty::Struct(_)))) = self.peek(recv)
            && let Some((k, id)) = self.deref_to_scalar_ref_impl(t, method)
        {
            let mut place = paren((**recv).clone());
            for _ in 0..k {
                place = Expr::Unary("*".into(), Box::new(place), Default::default());
            }
            let mut args = vec![Expr::Ref(false, Box::new(place))];
            args.extend(margs.iter().cloned());
            let f = self.prog.names[id as usize].clone();
            let call = self.keep_expr(Expr::Call(Box::new(with_targs(&f, gargs, msp.at)), args));
            return self.expr(call, expected);
        }
        if self.user_code
            && let Some(receiver @ (Ty::Dyn(_) | Ty::Ref(..) | Ty::Box(_))) = receiver_type
            && let Some(object) = dyn_pointer_target(receiver)
            && let Some(&first) = self.prog.blanket.get(method)
            && let Some((id, derefs, autoref)) = self.dyn_blanket_receiver(receiver, object, method, first, msp.at)?
        {
            return self.ref_impl_call(recv, id, derefs, autoref, gargs, margs, expected, msp);
        }
        if method == "fmt" && margs.len() == 1 && gargs.is_empty() {
            if let Some(r) = self.fmt_method(recv, &margs[0], expected, msp.at)? {
                return Ok(r);
            }
        }
        if method == "clone_from" && margs.len() == 1 && gargs.is_empty() {
            if let Some(r) = self.clone_from_method(recv, &margs[0], expected, msp)? {
                return Ok(r);
            }
        }
        // (`0.0.cmp()` with `impl MyCmp for f32` only: an unsuffixed literal takes the one numeric type whose impl has
        // the method, when its default type (f64 / i32) has none)
        if let Expr::Lit(t, sp) = strip_paren(recv) {
            let (default, cands): (Ty, &[Ty]) = if is_float_lit(recv) {
                (Ty::F64, &[Ty::F32])
            } else if is_int_lit(recv) && matches!(lit::lit(t), Some(Lit::Int(i)) if i.suffix().is_empty()) {
                (Ty::I32, &[Ty::I8, Ty::I16, Ty::I64, Ty::I128, Ty::Isize, Ty::U8, Ty::U16, Ty::U32, Ty::U64, Ty::U128, Ty::Usize])
            } else {
                (Ty::Unit, &[])
            };
            if !cands.is_empty() && self.prog.prim_method(default, method).is_none() {
                let mut found = cands.iter().filter(|&&c| self.prog.prim_method(c, method).is_some());
                if let (Some(&c), None) = (found.next(), found.next()) {
                    let lit = Expr::Lit(format!("{t}{}", self.prog.tn(c)), *sp);
                    let ne: &Expr = self.keep_expr(Expr::MethodCall(Box::new(lit), method.clone(), gargs.clone(), margs.clone(), msp));
                    return self.expr(ne, expected);
                }
            }
        }
        // (E0034: `x.foo()` that two traits of the program's give x's type, with no inherent `foo`. Not in a generic fn's
        // instance: there `s.scaled()` of `S: Shape0` is Shape0's, by the bound, whatever else S's instance implements)
        if self.user_code && self.explicit_trait.is_none() && !self.prog.has_mods && self.env.params.is_empty() && !self.prog.ambiguous_methods.is_empty() {
            let maybe = self.prog.ambiguous_methods.get(method.as_str()).and_then(|ts| {
                let t = self.peek(recv).filter(|&t| !self.prog.has_param(t))?;
                let k = match self.strip_refs(t) {
                    Ty::Struct(sid) => Ty::Struct(self.prog.base_of(sid)),
                    k => k,
                };
                ts.contains(&k).then_some(t)
            });
            if let Some(t) = maybe {
                match self.method_pick(t, method, None) {
                    Err(()) => return err(SP, "multiple applicable items in scope (E0034)"),
                    // (the one trait's at the first candidate: the call is lowered as written, with that trait named
                    // for its lookup (as `Tr::m(x)` names it), so its receiver's borrow, its position and its type
                    // arguments are the method call's: `m.bar()` is `Shared::bar(&self)`'s, not the other trait's
                    // `bar(&mut self)`)
                    // (but the reference itself by value, `(&s).foo()` of a blanket impl's default `foo(self)` with
                    // Self = &S: that default for &S, the receiver as it is (a copy, no borrow taken))
                    // (only a default taking `self` by value: one taking `&self` / `&mut self` goes the ordinary way,
                    // which records the receiver's loan)
                    Ok(Some((tr, 0)))
                        if matches!(t, Ty::Ref(..))
                            && self.trait_default(tr, method, t).is_some_and(|d| !matches!(self.prog.sigs[d as usize].params.first(), Some(Ty::Ref(..))))
                            && self.trait_candidate(&format!("{}::{method}", self.ty_key(self.strip_refs(t))), tr).is_none() =>
                    {
                        let d = self.trait_default(tr, method, t).unwrap();
                        self.check_unsafe_call(d, msp.start)?;
                        let (v, vt) = self.expr(recv, None)?;
                        let Some(v) = v else { return Ok((None, Ty::Never)) };
                        let args: Vec<&Expr> = margs.iter().collect();
                        let tf: Option<&[GArg]> = (!gargs.is_empty()).then_some(&gargs[..]);
                        return self.call_fn(d, Some((v, vt)), &args, tf, expected, SP);
                    }
                    Ok(Some((tr, _))) => self.explicit_trait = Some((method.clone(), tr.to_string())),
                    Ok(_) => {}
                }
            }
        }
        // (`x.m()` with x of a type parameter `T: Tr` in a generic fn, instantiated as a primitive: Tr's `m`, which a
        // builtin method of the same name (`to_string` ..) would otherwise answer: `<T as Tr>::m(&x, ..)`)
        // (`w.m()` with w of the program's struct with a `DerefMut`, and m a `&mut self` method of what it derefs to, not
        // w's own: `(&mut *w).m()`, as autoderef takes `deref_mut` for it, before the rewrite of a deref to a slice below
        // (`c.reverse()` of a `C: DerefMut<Target = [i32]>`); w is borrowed mutably (E0596 without `mut`,
        // E0502 against a shared loan of it) and the user's `deref_mut` runs, not `deref`)
        if let Some((t0, (refs, target))) = (!self.prog.deref_mut_of.is_empty()).then(|| self.peek(recv)).flatten().and_then(|t| Some((t, self.deref_mut_recv(t, method)?))) {
            let mut d = recv.clone();
            let at = expr_start(recv);
            for _ in 0..=refs {
                d = Box::new(Expr::Unary("*".into(), d, crate::parse::Span { start: at, at }));
            }
            let inner = Expr::Paren(Box::new(Expr::Ref(true, d)));
            let rt = Ty::Ref(true, intern(target));
            let ne: &Expr = self.keep_expr(Expr::MethodCall(Box::new(inner), method.to_string(), gargs.clone(), margs.clone(), msp));
            // (the new receiver's type, for what looks the method up by it: String's and Vec's builtin methods; and each
            // deref's, so that the user's deref is called once, on the place: `**w` of a w: &mut W)
            if let Expr::MethodCall(r, ..) = ne {
                self.lets.insert(&**r as *const Expr as usize, rt);
                if let Expr::Paren(i) = &**r {
                    self.lets.insert(&**i as *const Expr as usize, rt);
                    if let Expr::Ref(_, u) = &**i {
                        // (outermost first: the target, then the struct, then what each reference or box reaches)
                        let mut reached = vec![];
                        let mut tt = t0;
                        while let Ty::Ref(_, x) | Ty::Box(x) = tt {
                            reached.push(*x);
                            tt = *x;
                        }
                        let mut u = &**u;
                        for ty in std::iter::once(target).chain(reached.into_iter().rev()) {
                            let Expr::Unary(_, x, _) = u else { break };
                            self.lets.insert(u as *const Expr as usize, ty);
                            u = &**x;
                        }
                    }
                }
            }
            if let Some(ty) = self.lets.get(&(e as *const Expr as usize)).copied() {
                self.lets.insert(ne as *const Expr as usize, ty);
            }
            return self.expr(ne, expected);
        }
        // The blanket `Into` on the receiver can use `From<Receiver>` for these targets.
        // Probe it before looking for methods of the receiver's `Deref` target.
        if method == "into" && margs.is_empty() && gargs.is_empty()
            && self.explicit_trait.as_ref().is_none_or(|(_, tr)| tr == "Into")
            && let Some(target @ (Ty::Array(..) | Ty::Bool | Ty::Box(_))) = expected.or_else(|| self.lets.get(&(e as *const Expr as usize)).copied())
            && let Some(source) = self.peek(recv)
        {
            if !self.inherent_into_on(source) || matches!(target, Ty::Box(_)) && self.explicit_trait.is_some() {
                let selected = match target {
                    Ty::Box(_) => self.user_from_for_box(target, source),
                    _ => {
                        let name = if target == Ty::Bool { "bool::from" } else { "__array::from" };
                        self.trait_candidate_where(name, "From", |id| {
                            let sig = &self.prog.sigs[id as usize];
                            let mut solved = vec![None; sig.generics.len()];
                            sig.self_ty.is_some_and(|ty| self.prog.match_ty_exact(ty, target, &mut solved))
                                && sig.params.first().is_some_and(|&ty| self.prog.match_ty_exact(ty, source, &mut solved))
                        })
                    }
                };
                if let Some(id) = selected {
                    return self.call_fn(id, None, &[recv], None, Some(target), SP);
                }
            }
        }
        if self.explicit_trait.is_none()
            && let Some(ty) = self.peek(recv)
            && let boxed @ Ty::Box(inner @ Ty::Struct(_)) = self.strip_refs(ty)
            && self.prog.prim_method(boxed, method).is_none()
            && self.unsized_deref_of(*inner, false).is_some_and(|(_, _, ty)| matches!(ty, Ty::Ref(_, Ty::Str)))
            && self.prog.index.contains_key(&format!("__exr_str_{}", crate::prelude::str_method_name(method)))
        {
            let call = self.keep_expr(Expr::MethodCall(Box::new(Self::boxed_place(recv, ty)), method.clone(), gargs.clone(), margs.clone(), msp));
            let Expr::MethodCall(place, ..) = call else { unreachable!() };
            self.lets.insert(&**place as *const Expr as usize, *inner);
            return self.expr(call, expected);
        }
        // When a struct dereferences to a sequence, lower its methods on that sequence after a single Deref call.
        // (not a derived `clone`, which is the struct's own: `pb.clone()` of a PathBuf (`Deref<Target = str>`) is a PathBuf)
        if let Some(receiver_ty) = self.peek(recv)
            && let Ty::Struct(sid) = self.strip_refs(receiver_ty)
            && self.prog.deref_to_seq.contains(&self.prog.base_of(sid))
            && self.vec_fields(sid).is_none()
        {
            // (and `to_owned` of a Clone struct, std's `impl<T: Clone> ToOwned for T` at the receiver's own step: the
            // struct, not its target's owned form, `source.to_owned()` of num-bigint's `BigDigits: Deref<Target = [u64]>`)
            let own_clone = || self.prog.derived.get(&self.prog.base_of(sid)).is_some_and(|d| d.iter().any(|t| t == "Clone"))
                || self.prog.self_method(sid, "clone").is_some();
            let derived_clone = (method == "clone" && self.prog.derived.get(&self.prog.base_of(sid)).is_some_and(|d| d.iter().any(|t| t == "Clone")))
                || (method == "to_owned" && margs.is_empty() && own_clone());
            // (nor a blanket impl's method whose bounds do not hold of the struct: `self.data.len()` of a `Cow<[u8]>`
            // beside object's `impl<T: Read + Seek> ReadCacheOps for T`, where rustc's probe goes on to the slice)
            let prog = self.prog;
            let default_applies = |id: u32| {
                prog.blanket_method(method) != Some(id) || {
                    let sig = &prog.sigs[id as usize];
                    sig.trait_of.as_deref().or(sig.impl_trait.as_deref()).and_then(|tr| prog.blanket_bounds.get(tr))
                        .is_none_or(|bs| blanket_impls_hold(prog, Ty::Struct(sid), bs, &mut vec![], &mut vec![]))
                }
            };
            let referenced_sequence = |cx: &Self| {
                cx.deref_target(sid).filter(|&target| {
                    let sequence = cx.strip_refs(target);
                    matches!(target, Ty::Ref(..)) && matches!(sequence, Ty::Str | Ty::Slice(_))
                        && Program::std_inherent(sequence, method) && !cx.takes_mut_self(sequence, method)
                })
            };
            let has_own = || self.prog.self_method(sid, method).is_some_and(|id| {
                let signature = &prog.sigs[id as usize];
                if signature.impl_trait.is_none() || self.explicit_trait.is_some() || referenced_sequence(self).is_none() {
                    return true;
                }
                let fits = |candidate| {
                    let sig = &prog.sigs[candidate as usize];
                    sig.has_self && prog.impl_bounds_hold(candidate, Ty::Struct(sid))
                };
                fits(id) || prog.overloads.get(&prog.names[id as usize])
                    .is_some_and(|group| group.iter().copied().any(fits))
            });
            if !derived_clone && !has_own() && self.prog.self_default_method(sid, method).is_none_or(|id| !default_applies(id)) {
                // Resolve a generic receiver from its bound before falling back to the Deref target.
                if !self.env.params.is_empty() && matches!(receiver_ty, Ty::Ref(..)) && self.explicit_trait.is_none()
                    && let Some(call) = self.bound_method_call(recv, method, gargs, margs, true)
                {
                    let call = self.keep_expr(call);
                    return self.expr(call, expected);
                }
                // A trait method on a reference to the wrapper may match before Deref's target is reached.
                if matches!(receiver_ty, Ty::Ref(..)) && let Some(result) = self.prim_trait_method(e, expected)? {
                    self.rg_took_call(e);
                    return Ok(result);
                }
                // A conversion from the original receiver is available at this
                // probe step, before any method of the dereference target.
                if method == "into" && gargs.is_empty() && margs.is_empty()
                    && self.explicit_trait.as_ref().is_none_or(|(_, tr)| tr == "Into")
                    && let Some(target @ Ty::Struct(_)) = expected.or_else(|| self.lets.get(&(e as *const Expr as usize)).copied())
                {
                    // (into its own type, std's `From<T> for T`: the value itself, not the target's `From<&str>` of
                    // its Deref (a `Cow<str>` into a `Cow<str>`, quick-xml's `raw.into()` of `impl Into<Cow<'a, str>>`
                    // given a Cow, which would borrow it))
                    if receiver_ty == target {
                        return self.expr(recv, Some(target));
                    }
                    let name = format!("{}::from", self.ty_key(target));
                    if let Some(id) = self.trait_candidate_where(&name, "From", |id| {
                        let sig = &self.prog.sigs[id as usize];
                        let mut solved = vec![None; sig.generics.len()];
                        sig.self_ty.is_some_and(|ty| self.prog.match_ty_exact(ty, target, &mut solved))
                            && sig.params.first().is_some_and(|&ty| self.prog.match_ty_exact(ty, receiver_ty, &mut solved))
                            && self.prog.impl_sized_args_fit(id, &solved)
                    }) {
                        return self.call_fn(id, None, &[recv], None, Some(target), msp.start);
                    }
                }
                if let Some(did) = self.prog.method(sid, "deref") {
                    let target = match self.prog.sigs[did as usize].ret {
                        Ty::Ref(_, target @ (Ty::Array(..) | Ty::Slice(_) | Ty::Str)) => Some(*target),
                        _ if self.explicit_trait.is_none() => referenced_sequence(self),
                        _ => None,
                    };
                    if let Some(target) = target {
                        // (`deref_mut` for a method that takes `&mut self` (`c.reverse()`), as autoderef takes it)
                        let needs_mut = self.takes_mut_self(self.strip_refs(target), method);
                        let m = if self.prog.method(sid, "deref_mut").is_some() && needs_mut { "deref_mut" } else { "deref" };
                        let deref_ty = Ty::Ref(m == "deref_mut", intern(target));
                        let d = Expr::MethodCall(Box::new(Expr::Paren(recv.clone())), m.to_string(), vec![], vec![], msp);
                        let ne: &Expr = self.keep_expr(Expr::MethodCall(Box::new(d), method.to_string(), gargs.clone(), margs.clone(), msp));
                        let Expr::MethodCall(deref, ..) = ne else { unreachable!() };
                        self.lets.insert(&**deref as *const Expr as usize, deref_ty);
                        if let Some(ty) = self.lets.get(&(e as *const Expr as usize)).copied() {
                            self.lets.insert(ne as *const Expr as usize, ty);
                        }
                        return self.expr(ne, expected);
                    }
                }
            }
        }
        // (`g.m()` with g a RefCell's Ref / RefMut or a MutexGuard, and m not the guard's own: `(*g).m()`, so the value's
        // methods are found as for the value itself, the builtin ones of String / Vec / slices too)
        if let Some((sid, target, deref_mut)) = self.peek(recv).and_then(|t| self.guard_of(self.strip_refs(t))) {
            // (`(&*g).m()`, or `(&mut *g).m()` for a RefMut's when m takes `&mut self` (as autoderef picks `deref` or
            // `deref_mut`): a method that takes self by value moves out of a reference, an error (E0507) as through
            // any reference)
            if self.prog.self_method(sid, method).is_none() && self.prog.self_default_method(sid, method).is_none() {
                let mutable = deref_mut && self.takes_mut_self(target, method);
                let deref = Box::new(Expr::Unary("*".into(), recv.clone(), msp));
                let direct = self.bk.direct.len();
                if method == "drain" && self.bk.direct.contains(&(&**recv as *const Expr as usize)) && self.temp_root(&deref).is_some() {
                    self.bk.direct.push(&*deref as *const Expr as usize);
                }
                let inner = Expr::Paren(Box::new(Expr::Ref(mutable, deref)));
                let target = Ty::Ref(mutable, intern(target));
                let ne: &Expr = self.keep_expr(Expr::MethodCall(Box::new(inner), method.to_string(), gargs.clone(), margs.clone(), msp));
                // (the new receiver's type, for what looks the method up by it: String's and Vec's builtin methods)
                if let Expr::MethodCall(r, ..) = ne {
                    self.lets.insert(&**r as *const Expr as usize, target);
                    if let Expr::Paren(i) = &**r {
                        self.lets.insert(&**i as *const Expr as usize, target);
                    }
                }
                let result = self.expr(ne, expected);
                self.bk.direct.truncate(direct);
                return result;
            }
        }
        if let Some(ne) = self.bound_method_call(recv, method, gargs, margs, false) {
            let ne: &Expr = self.keep_expr(ne);
            return self.expr(ne, expected);
        }
        // An inferred callback input can still be a type parameter. Its
        // concrete instance's inherent numeric method is not a candidate.
        if self.closure_body && self.explicit_trait.is_none() && self.prog.num_trait_methods.contains(method)
            && let Some(Ty::Param(parameter)) = self.gen_ty(recv, 0).map(|ty| self.strip_refs(ty))
            && self.peek(recv).map(|ty| self.strip_refs(ty)).is_some_and(|ty| ty.is_int() || ty.is_float())
            && let Some((name, bounds)) = self.prog.sigs[self.root as usize].generics.get(parameter as usize)
            && super::bound_method_candidates(self.prog, bounds, method).next().is_none()
            && !self.prog.fns_named(method).is_some_and(|candidates| candidates.iter().any(|&id| {
                let signature = &self.prog.sigs[id as usize];
                signature.trait_of.as_ref().is_some_and(|owner| self.prog.blanket_traits.contains(owner))
                    || signature.impl_trait.is_some() && signature.self_ty.is_some_and(|ty| matches!(self.strip_refs(ty), Ty::Param(_)))
            }))
        {
            return err(msp.at, format!("no method named `{method}` found for type parameter `{name}` (E0599)"));
        }
        // (unused_allocation: `Box::new([1]).len()`, a `&self` method of the array / slice the box holds)
        if self.prog.deny_unused_alloc && self.user_code && is_box_new(recv) {
            if let Some(Ty::Box(Ty::Array(..) | Ty::Slice(_) | Ty::Str)) = self.peek(recv) {
                if matches!(method.as_str(), "len" | "is_empty" | "iter" | "first" | "last" | "get" | "contains" | "to_vec" | "starts_with" | "ends_with") {
                    return err(expr_start(recv), "unnecessary allocation, use `&` instead");
                }
            }
        }
        // (`b.m()` with b: Box<[T]>: the slice's method, through `&*b` / `&mut *b`)
        let local_ty = match &**recv {
            Expr::Path(None, p) => ident_of(p).and_then(|n| self.lookup(n)).map(|x| x.1),
            _ => None,
        };
        // (a Vec into an array, `[T; N]`: its elements. Not where the Vec has a `try_into` of its own, nor a call
        // that names another trait than TryInto)
        if method == "try_into" && margs.is_empty() && self.explicit_trait.as_ref().is_none_or(|(_, t)| t.rsplit("::").next() == Some("TryInto")) {
            if let Some(Ty::Struct(vs)) = local_ty.or_else(|| self.peek(recv)) {
                if self.vec_fields(vs).is_some() && self.prog.method(vs, "try_into").is_none() {
                    if let Some(Ty::Struct(rs)) = self.lets.get(&(e as *const Expr as usize)).copied().or(expected) {
                        if let Some(&Ty::Array(_, n)) = self.prog.structs[rs as usize].args.first() {
                            return self.vec_try_into_array(recv, rs, n);
                        }
                    }
                }
            }
        }
        let owns_box_method = |ty| self.prog.prim_method(ty, method).is_some_and(|id| {
            let sig = &self.prog.sigs[id as usize];
            let Some(boxed @ Ty::Box(_)) = sig.self_ty else { return false };
            sig.has_self && self.prog.refs_agree(boxed, ty, 0) && self.prog.impl_bounds_hold(id, ty)
        });
        let borrows_slice_mutably = |element| {
            Program::slice_mut_self(method) || self.prog.prim_method(Ty::Slice(element), method).is_some_and(|id| {
                matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(true, Ty::Slice(_))))
            })
        };
        // (`b.m()` with b: `&Box<[T]>` (a `ref` binding of a boxed slice, regex-syntax's `Literal(ref bytes)`): the
        // slice's method through `&**b`, a deref per reference and the Box's)
        if let Some(t0 @ Ty::Ref(..)) = local_ty.or_else(|| self.peek(recv)) {
            let (mut t, mut n, mut all_mut) = (t0, 0, true);
            while let Ty::Ref(m, i) = t {
                all_mut &= m;
                t = *i;
                n += 1;
            }
            if let Ty::Box(Ty::Slice(el)) = t {
                if !owns_box_method(t) && !matches!(method.as_str(), "clone" | "to_owned" | "into" | "eq" | "ne" | "fmt" | "hash" | "cmp" | "partial_cmp" | "borrow" | "as_ref" | "as_mut" | "borrow_mut") {
                    let mutating = all_mut && borrows_slice_mutably(el);
                    let mut d = (**recv).clone();
                    for _ in 0..=n {
                        d = Expr::Unary("*".into(), Box::new(paren(d)), Default::default());
                    }
                    let r = Expr::Ref(mutating, Box::new(d));
                    let ne: &Expr = self.keep_expr(Expr::MethodCall(Box::new(paren(r)), method.to_string(), gargs.clone(), margs.clone(), msp));
                    if let Expr::MethodCall(r, ..) = ne {
                        let rt = Ty::Ref(mutating, intern(Ty::Slice(el)));
                        self.lets.insert(&**r as *const Expr as usize, rt);
                        if let Expr::Paren(i) = &**r {
                            self.lets.insert(&**i as *const Expr as usize, rt);
                        }
                    }
                    return self.expr(ne, expected);
                }
            }
        }
        if method == "into_vec" && margs.is_empty() && gargs.is_empty()
            && self.explicit_trait.as_ref().is_none_or(|(name, _)| name != method)
            && matches!(local_ty.or_else(|| self.peek(recv)), Some(Ty::Box(Ty::Slice(_))))
        {
            let mut callee = crate::acg::path_of("__exr_box_slice_into_vec");
            callee.pos = msp.at;
            let call = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, callee)), vec![(**recv).clone()]));
            return self.expr(call, expected);
        }
        if let Some(boxed @ Ty::Box(Ty::Slice(el))) = local_ty.or_else(|| self.peek(recv)) {
            // (into a `Box<[T; N]>`: the box itself)
            if method == "try_into" && margs.is_empty() {
                if let Some(Ty::Struct(rs)) = self.lets.get(&(e as *const Expr as usize)).copied().or(expected) {
                    if let Some(&Ty::Box(Ty::Array(_, n))) = self.prog.structs[rs as usize].args.first() {
                        return self.box_slice_try_into(recv, rs, *n);
                    }
                }
            }
            // (nor `into`, which takes the box: `From<T> for T` and std's other impls for it)
            if !owns_box_method(boxed) && !matches!(method.as_str(), "clone" | "into_vec" | "into_iter" | "into") {
                let mutating = borrows_slice_mutably(el);
                let r = Expr::Ref(mutating, Box::new(Expr::Unary("*".into(), recv.clone(), Default::default())));
                let ne: &Expr = self.keep_expr(Expr::MethodCall(Box::new(paren(r)), method.to_string(), gargs.clone(), margs.clone(), msp));
                // (the new receiver's type, for what looks the method up by it)
                if let Expr::MethodCall(r, ..) = ne {
                    let rt = Ty::Ref(mutating, intern(Ty::Slice(el)));
                    self.lets.insert(&**r as *const Expr as usize, rt);
                    if let Expr::Paren(i) = &**r {
                        self.lets.insert(&**i as *const Expr as usize, rt);
                    }
                }
                return self.expr(ne, expected);
            }
        }
        // (`(*k).borrow()` of a Box<str> (or a reference to one): std's Borrow impls by the bound, below, before the
        //  str's methods through the deref, which would take the Box's own `Borrow<Box<str>>` for the str's)
        if method == "borrow" && margs.is_empty()
            && local_ty.or_else(|| self.peek(recv)).is_some_and(|t| self.strip_refs(t) == Ty::Box(intern(Ty::Str)))
            && let Some((ne, _)) = self.borrow_rewrite(recv, expected, false)
        {
            let ne = self.keep_expr(ne);
            return self.lower_borrow(ne, e, expected);
        }
        // (`b.m()` with b: `&Box<str>` (chrono's `Item::OwnedLiteral(ref prefix)`, `prefix.len()`): the Box's, below, of
        //  `(*b).m()`; not the methods the Box's own impls answer through the reference)
        if let Some(Ty::Ref(_, inner)) = local_ty.or_else(|| self.peek(recv)).filter(|t| matches!(t, Ty::Ref(..)) && self.strip_refs(*t) == Ty::Box(intern(Ty::Str))) {
            if !matches!(method.as_str(), "into_string" | "into" | "eq" | "ne" | "fmt" | "hash" | "cmp" | "partial_cmp") {
                let d = paren(Expr::Unary("*".into(), recv.clone(), Default::default()));
                let ne: &Expr = self.keep_expr(Expr::MethodCall(Box::new(d), method.to_string(), gargs.clone(), margs.clone(), msp));
                if let Expr::MethodCall(r, ..) = ne {
                    self.lets.insert(&**r as *const Expr as usize, *inner);
                }
                return self.expr(ne, expected);
            }
        }
        if method == "into_boxed_bytes" && margs.is_empty() && gargs.is_empty()
            && self.explicit_trait.as_ref().is_none_or(|(name, _)| name != method)
            && matches!(local_ty.or_else(|| self.peek(recv)), Some(Ty::Box(Ty::Str)))
        {
            let mut callee = crate::acg::path_of("__exr_boxstr_into_boxed_bytes");
            callee.pos = msp.at;
            let call = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, callee)), vec![(**recv).clone()]));
            return self.expr(call, expected);
        }
        // (`b.m()` with b: Box<str>: the str's method, through `&*b` (#315); `into_string` the bytes back as a String,
        //  `clone` / `to_owned` a copy boxed again)
        if let Some(bt @ Ty::Box(Ty::Str)) = local_ty.or_else(|| self.peek(recv)) {
            let sp = crate::parse::Span { start: msp.at, at: msp.at };
            let borrows = !matches!(method.as_str(), "into_string" | "into" | "eq" | "ne" | "fmt" | "hash" | "cmp" | "partial_cmp");
            // (a receiver that is no place, `c.clone().len()`: the Box bound to a name, which owns and drops it, and which
            // the method's `&*` borrows)
            let mut tmp = None;
            if borrows && !is_place_expr(recv) {
                let (v, _) = self.expr(recv, Some(bt))?;
                let Some(v) = v else { return Ok((None, Ty::Never)) };
                self.scopes.push(vec![]);
                self.bind("__exr_bsrecv".to_string(), bt, Some(v));
                tmp = Some(Box::new(path_expr("__exr_bsrecv")));
            }
            let recv = tmp.as_ref().unwrap_or(recv);
            // (the str's `&mut self` methods, and the Box's `as_mut`, through `&mut *b`)
            let by_mut = matches!(method.as_str(), "as_mut" | "as_bytes_mut" | "as_mut_ptr" | "make_ascii_uppercase" | "make_ascii_lowercase");
            let deref = || paren(Expr::Ref(by_mut, Box::new(Expr::Unary("*".into(), recv.clone(), Default::default()))));
            let ne: Option<Expr> = match method.as_str() {
                // (std's `AsRef<T>` / `AsMut<T>` of a `Box<T>`: the str in the box, zeroize's `self.as_mut().zeroize()`)
                "as_ref" | "as_mut" if margs.is_empty() && gargs.is_empty() => Some(deref()),
                "into_string" if margs.is_empty() => Some(Expr::Call(Box::new(path_expr("__exr_boxstr_into_string")), vec![(**recv).clone()])),
                "clone" | "to_owned" if margs.is_empty() => {
                    let s = Expr::MethodCall(Box::new(deref()), "to_string".into(), vec![], vec![], sp);
                    Some(Expr::MethodCall(Box::new(s), "into_boxed_str".into(), vec![], vec![], sp))
                }
                "into" | "eq" | "ne" | "fmt" | "hash" | "cmp" | "partial_cmp" => None,
                _ => Some(Expr::MethodCall(Box::new(deref()), method.to_string(), gargs.clone(), margs.clone(), msp)),
            };
            if let Some(ne) = ne {
                let ne: &Expr = self.keep_expr(ne);
                // (the `(&*b)` receiver's type, for what looks the method up by it: past the calls made on it)
                let mut r = ne;
                while let Expr::MethodCall(x, ..) = r {
                    r = x;
                }
                if let Expr::Paren(i) = r {
                    self.lets.insert(r as *const Expr as usize, Ty::Ref(by_mut, intern(Ty::Str)));
                    self.lets.insert(&**i as *const Expr as usize, Ty::Ref(by_mut, intern(Ty::Str)));
                }
                let r = self.expr(ne, expected);
                if tmp.is_some() {
                    self.scopes.pop();
                }
                return r;
            }
        }
        // (`b.len()` / `b.iter()` with b: Box<[T; N]>: the array's method, through the deref)
        if matches!(local_ty.or_else(|| self.peek(recv)), Some(Ty::Box(Ty::Array(..))))
            && !matches!(method.as_str(), "clone" | "into" | "into_iter" | "to_owned" | "eq" | "ne" | "fmt" | "hash" | "cmp" | "partial_cmp")
            && self.prog.prim_method(local_ty.or_else(|| self.peek(recv)).unwrap(), method).is_none()
        {
            let d = Expr::Unary("*".into(), recv.clone(), Default::default());
            // (a method that changes the elements: on `&mut (*b)[..]`)
            let mutating = matches!(method.as_str(), "sort" | "sort_unstable" | "sort_by" | "sort_by_key" | "reverse" | "swap" | "fill" | "iter_mut" | "copy_from_slice" | "clone_from_slice" | "rotate_left" | "rotate_right" | "as_mut_ptr" | "first_mut" | "last_mut" | "get_mut" | "split_at_mut" | "chunks_mut");
            let r = if mutating {
                Expr::Ref(true, Box::new(Expr::Index(Box::new(paren(d)), Box::new(Expr::Range(None, None, false)), Default::default())))
            } else {
                d
            };
            let ne: &Expr = self.keep_expr(Expr::MethodCall(
                Box::new(paren(r)),
                method.to_string(),
                gargs.clone(),
                margs.clone(),
                msp,
            ));
            // (the new receiver's type, for what looks the method up by it)
            if let (Some(Ty::Box(at @ Ty::Array(el, _))), Expr::MethodCall(r, ..)) = (local_ty.or_else(|| self.peek(recv)), ne) {
                let rt = if mutating { Ty::Ref(true, intern(Ty::Slice(el))) } else { *at };
                self.lets.insert(&**r as *const Expr as usize, rt);
                if let Expr::Paren(i) = &**r {
                    self.lets.insert(&**i as *const Expr as usize, rt);
                }
            }
            return self.expr(ne, expected);
        }
        // (`Cell::from_mut(s).as_slice_of_cells()` of a slice: `__exr_cell_slice_of(s)`, zustc having no `Cell<[T]>`)
        if method == "as_slice_of_cells" && margs.is_empty() && self.prog.index.contains_key("__exr_cell_slice_of") {
            if let Some(x) = crate::ast_infer::cell_from_mut_arg(recv) {
                let ne = self.keep_expr(Expr::Call(Box::new(path_expr("__exr_cell_slice_of")), vec![x.clone()]));
                return self.expr(ne, expected);
            }
        }
        // `let b: Box<_> = 22.into();` (`From<T> for Box<T>`): `Box::new(22)`
        // (the target annotated, or inferred from a later use: `let b = v.into(); consume(b)`)
        let into_box = if method == "into" && margs.is_empty() { expected.or_else(|| self.lets.get(&(e as *const Expr as usize)).copied()).filter(|t| matches!(t, Ty::Box(_))) } else { None };
        if let Some(target) = into_box {
            let rt = self.peek(recv);
            // (a Vec into a `Box<[T]>`, a String into a `Box<str>`: std's From impls, the same allocation)
            // (not a call that names another trait (`Scramble::into(v)`), nor an unnamed one of a type with an `into` of
            // its own: theirs. `Into::into(v)` is std's)
            let named = self.explicit_trait.as_ref().filter(|(m, _)| m == "into").map(|(_, tr)| tr.rsplit("::").next().unwrap_or(tr).to_string());
            let std_into = named.as_deref().is_none_or(|tr| matches!(tr, "Into" | "From"));
            let own = |sid: u32| named.is_none() && self.prog.method(sid, "into").is_some();
            // (into a `Box<dyn Error>`: std's `From<&str>` / `From<String>` / `From<E: Error>` of it)
            if std_into && matches!(target, Ty::Box(Ty::Dyn(tr)) if crate::types::dyn_autos(tr).0 == "Error") && !rt.is_some_and(|t| matches!(t, Ty::Struct(sid) if own(sid))) {
                let (v, t) = self.expr(recv, None)?;
                let Some(v) = v else { return Ok((None, Ty::Never)) };
                if let Some(d) = self.into_dyn_error(v, t, target, SP)? {
                    return Ok((Some(d), target));
                }
                return Ok((Some(v), t));
            }
            if std_into && matches!((target, rt), (Ty::Box(Ty::Str), Some(Ty::Ref(_, Ty::Str)))) {
                // A borrowed str and a boxed str have the same data/length pair. Clone
                // the bytes with the existing Box<str> glue before the borrow ends.
                let (src, _) = self.expr(recv, rt)?;
                let Some(src) = src else { return Ok((None, Ty::Never)); };
                let dst = self.temp_fresh(target);
                self.clone_into(src, dst, target)?;
                return Ok((Some(dst), target));
            }
            // (a local's own type over the inference's, which may be another instance's: `lit.into()` of `fn
            // literal<B: Into<Box<[u8]>>>(lit: B)` with B a `Box<[u8]>`)
            let rt = match strip_paren(recv) {
                Expr::Path(None, p) if p.segs.len() == 1 => self.lookup(&p.segs[0].name).map(|(_, t)| t).or(rt),
                _ => rt,
            };
            // (the same box, `From<T> for T`: the value itself (`B: Into<Box<[u8]>>` with a `Box<[u8]>`))
            if std_into && rt == Some(target) {
                return self.expr(recv, Some(target));
            }
            // (a placeholder into what its `T: Into<Box<str>>` bound gives, not std's `From<T> for Box<T>`)
            if std_into && let Some(v) = self.into_by_bound(recv, rt, target) {
                return v;
            }
            // (a borrowed slice into a `Box<[T]>`, std's `From<&[T]> for Box<[T]>` (T: Clone): its elements cloned)
            if std_into && matches!((target, rt), (Ty::Box(Ty::Slice(a)), Some(Ty::Ref(_, Ty::Slice(b)))) if a == b) {
                let c = self.keep_expr(mcall(mcall((**recv).clone(), "to_vec", vec![]), "into_boxed_slice", vec![]));
                return self.expr(c, Some(target));
            }
            let boxed = match (Some(target), rt) {
                _ if !std_into => None,
                (Some(Ty::Box(Ty::Slice(_))), Some(Ty::Struct(sid))) if own(sid) => None,
                (Some(Ty::Box(Ty::Str)), Some(Ty::Struct(sid))) if own(sid) => None,
                (Some(Ty::Box(Ty::Slice(_))), Some(Ty::Struct(sid))) if self.vec_fields(sid).is_some() => Some("into_boxed_slice"),
                (Some(Ty::Box(Ty::Str)), Some(Ty::Struct(sid))) if self.prog.structs[self.prog.base_of(sid) as usize].name == "String" => Some("into_boxed_str"),
                _ => None,
            };
            if let Some(m) = boxed {
                let c = self.keep_expr(mcall((**recv).clone(), m, vec![]));
                return self.expr(c, Some(target));
            }
            if expected.is_some() && rt.is_none_or(|t| !matches!(t, Ty::Box(_) | Ty::Ref(..) | Ty::Str | Ty::Slice(_)) && !matches!(t, Ty::Struct(sid) if self.prog.method(sid, "into").is_some())) {
                let seg = |n: &str| crate::parse::Seg { name: n.to_string(), args: vec![], fn_args: None, text: n.to_string() };
                let bn = crate::parse::Path { call_origin: None, global: false, segs: vec![seg("Box"), seg("new")], pos: Default::default() };
                let c = Expr::Call(Box::new(Expr::Path(None, bn)), vec![(**recv).clone()]);
                let c = self.keep_expr(c);
                return self.expr(c, expected);
            }
        }
        // `2.eq(&3)` / `x.lt(&y)` on a number, bool or char: the operator (`2 == *&3`)
        if margs.len() == 1 {
            let op = match &method[..] {
                "eq" => "==",
                "ne" => "!=",
                "lt" => "<",
                "le" => "<=",
                "gt" => ">",
                "ge" => ">=",
                _ => "",
            };
            if !op.is_empty() && self.peek(recv).is_some_and(|t| t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char)) {
                // (each of the argument's references taken off: `x.eq(&&&2)` deref-coerces it to `&u8`)
                let mut rhs = margs[0].clone();
                for _ in 0..self.arg_ref_depth(&margs[0]).max(1) {
                    rhs = Expr::Unary("*".into(), Box::new(paren(rhs)), crate::parse::Span::default());
                }
                let b = Expr::Binary(op.into(), Box::new(paren((**recv).clone())), Box::new(rhs), msp);
                let b = self.keep_expr(b);
                return self.expr(b, expected);
            }
        }
        // (`v[1..].iter()`: 範囲の添字の受け手は参照にする (自動参照)。文字列は str のメソッドが受ける)
        if let Expr::Index(b, ix, _) = strip_paren(recv) {
            let bt = self.peek(b).map(|t| self.strip_refs(t));
            let is_text = bt.is_some_and(|t| matches!(t, Ty::Str | Ty::Box(Ty::Str))
                || matches!(t, Ty::Struct(sid) if self.prog.structs[sid as usize].name == "String"));
            if matches!(&**ix, Expr::Range(..)) && !is_text && method != "try_into" {
                // (`&mut` for a `&mut self` method of the slice: `v[1..].first_mut()`, `v.get_mut(a..b)` as `v[..].get_mut(a..b)`)
                // (not when a trait the program implements for the slice has a `&self` method of the name, which the
                // shared autoref reaches before the `&mut` one: `s[1..].first_mut()` with `impl Shared for [u8]`)
                let shared_trait = || {
                    let st = match self.peek(recv).map(|t| self.strip_refs(t)) {
                        Some(Ty::Slice(e)) | Some(Ty::Array(e, _)) => Ty::Slice(e),
                        _ => return false,
                    };
                    let prog = self.prog;
                    let Some(id) = prog.prim_self_method(st, method) else { return false };
                    let sig = &prog.sigs[id as usize];
                    if !matches!(sig.params.first(), Some(Ty::Ref(false, _))) {
                        return false;
                    }
                    // The name lookup can return a blanket method before checking its
                    // impl. It only wins the shared autoref if the slice implements it.
                    if matches!(sig.self_ty, Some(Ty::Param(_))) || prog.blanket_method(method) == Some(id) {
                        return sig.impl_trait.as_deref().or(sig.trait_of.as_deref())
                            .and_then(|name| prog.tdb.select_by_self(prog, st, name.split('<').next()?.trim()))
                            .is_some();
                    }
                    true
                };
                let m = crate::program::Program::slice_mut_self(method) && !shared_trait();
                let ne = Expr::MethodCall(Box::new(Expr::Ref(m, Box::new(strip_paren(recv).clone()))), method.clone(), gargs.clone(), margs.clone(), crate::parse::Span::default());
                let ne = self.keep_expr(ne);
                return self.method_call(ne, expected);
            }
        }
        let recv: &Expr = recv;
        let method = method.as_str();
        if matches!(method, "unwrap" | "expect") {
            // The outer unwrap supplies the success type for a slice conversion.
            if let Expr::Call(f, args) = strip_paren(recv)
                && let (Expr::Path(None, p), [arg]) = (&**f, args.as_slice())
                && let [prefix @ .., tr, conversion] = p.segs.as_slice()
                && tr.name == "TryFrom" && conversion.name == "try_from"
                && p.segs.iter().all(|s| s.args.is_empty())
                && (prefix.is_empty() || matches!(prefix[0].name.as_str(), "core" | "std"))
                && !self.prog.tdb.user.contains("TryFrom")
                && let Some(target @ Ty::Ref(_, Ty::Array(..))) = expected.or_else(|| self.peek(e))
                && self.peek(arg).is_some_and(|source| Self::slice_to_array_ref(source, target))
                && let Some(result) = self.result_of(target, "TryFromSliceError")
            {
                self.lets.insert(strip_paren(recv) as *const Expr as usize, result);
            }
            if let (Some(t), Expr::MethodCall(r2, m2, _, a2, _)) = (expected, strip_paren(recv)) {
                if m2 == "try_into" && a2.is_empty() {
                    // (`999.try_into().expect(..)`: 型に収まる整数リテラルなら定数)
                    if let (true, Expr::Lit(l, _)) = (t.is_int(), strip_paren(r2)) {
                        if let Some(Lit::Int(i)) = lit::lit(l) {
                            if let Some(v) = i.value().filter(|&v| v <= i128::MAX as u128).map(|v| v as i128) {
                                let lo = crate::program::prim_assoc_const(t, "MIN").unwrap_or(0);
                                let hi = crate::program::prim_assoc_const(t, "MAX").unwrap_or(0);
                                if (t == Ty::U128 && v >= 0) || (lo <= v && v <= hi) {
                                    return Ok((Some(self.int_const(t, v)), t));
                                }
                            }
                        }
                    }
                    self.try_into_hint = Some(t);
                }
            }
        }
        // Lower unchecked indexing of arrays, slices, strings and Vecs through
        // ordinary indexing, while requiring an unsafe context.
        if matches!(method, "get_unchecked" | "get_unchecked_mut") && margs.len() == 1 {
            let seq = match self.peek(recv).map(|t| self.strip_refs(t)) {
                Some(Ty::Array(..) | Ty::Slice(_) | Ty::Str) => true,
                Some(Ty::Struct(sid)) => self.vec_fields(sid).is_some(),
                _ => false,
            };
            if seq {
                self.check_unsafe_op(method, msp.at)?;
                let ix = Expr::Index(Box::new(paren(recv.clone())), Box::new(margs[0].clone()), Default::default());
                let ne = Expr::Ref(method == "get_unchecked_mut", Box::new(ix));
                let ne = self.keep_expr(ne);
                return self.expr(ne, expected);
            }
        }
        // (`it.collect()` into a type of the program's that implements FromIterator, `let s: TokenStream =
        // trees.into_iter().collect()`: `<C>::from_iter(it)`, as std's collect is. The prelude's collect goes through its
        // own __FromIter, which no program implements; of several impls (`FromIterator<TokenTree>` /
        // `FromIterator<TokenStream>`), pick_overload takes the one of the iterator's Item)
        // (`it.sum::<S>()` / `product` likewise, S a type of the program's with an impl of Sum / Product: `S::sum(it)`
        // (writeable's `lens.iter().copied().sum::<LengthHint>()`); a number's sum is the prelude's own, #250)
        let via = match method {
            "collect" => Some(("from_iter", "FromIterator")),
            "sum" => Some(("sum", "Sum")),
            "product" => Some(("product", "Product")),
            _ => None,
        };
        if let (Some((via_fn, via_tr)), true) = (via, margs.is_empty()) {
            if let Some((id, target)) = self.user_from_iter(e, recv, gargs, expected, method, via_fn, via_tr) {
                // (among the target's FromIterator impls only, by the iterator's Item: not an inherent `from_iter` of the
                // type, which collect does not call; the choice is kept for the call)
                let prev = std::mem::replace(&mut self.explicit_trait, Some((via_fn.to_string(), via_tr.to_string())));
                let chosen = self.pick_overload(id, None, &[&*recv], Some(target));
                self.explicit_trait = prev;
                self.keep_overload.set(Some(chosen));
                return self.call_fn(chosen, None, &[&*recv], None, Some(target), msp.at);
            }
        }
        // `x.borrow()` (std's Borrow impls): the target by the function's bound `K: Borrow<Q>` or the expected type
        if method == "borrow" && margs.is_empty() {
            if let Some((ne, _)) = self.borrow_rewrite(recv, expected, false) {
                let ne = self.keep_expr(ne);
                return self.lower_borrow(ne, e, expected);
            }
        }
        // `x.as_ref()` (AsRef: 文字列・Vec・配列・スライス): 先を期待型か、関数の境界 `T: AsRef<X>` で決める
        if method == "as_ref" && margs.is_empty() {
            if gargs.is_empty()
                && let Some(target @ Ty::Ref(false, Ty::Struct(_))) = expected.or_else(|| self.lets.get(&(e as *const Expr as usize)).copied())
                && let Some((id, arg)) = self.sequence_as_ref_impl(recv, target)
            {
                let arg = self.keep_expr(arg);
                self.keep_overload.set(Some(id));
                let result = self.call_fn(id, None, &[arg], None, Some(target), msp.at);
                self.rg_took_call(e);
                return result;
            }
            if gargs.is_empty()
                && matches!(strip_paren(recv), Expr::Array(elements) if elements.is_empty())
                && let Some(target @ Ty::Ref(false, Ty::Slice(_))) = expected.or_else(|| self.peek(e))
            {
                let empty = self.keep_expr(Expr::Ref(false, Box::new(recv.clone())));
                return self.expr(empty, Some(target));
            }
            if let Some(ne) = self.as_ref_rewrite(recv, expected) {
                let ne = self.keep_expr(ne);
                return self.expr(ne, expected);
            }
        }
        // `s.as_mut()` (AsMut<str> of std's String / str): `s.as_mut_str()` / `&mut *s`, of a receiver that is one of
        // them or `&mut` to one (a Vec's / array's / slice's below: as_mut_of_vec)
        // (`it.flatten()` of the program's IntoIterator values: `it.map(S::into_iter).flatten()`, as inferred)
        if method == "flatten" && margs.is_empty() {
            let receiver = self.peek(recv);
            let item = receiver.and_then(|t| self.prog.assoc_of(t, "Item"));
            if let Some(name) = item.and_then(|t| crate::ast_infer::flatten_item_name(self.prog, t))
                && !receiver.is_some_and(|t| crate::ast_infer::has_inherent_flatten(self.prog, t))
            {
                let ne = self.keep_expr(crate::ast_infer::flatten_into_iter(recv, &name));
                return self.expr(ne, expected);
            }
        }
        if method == "as_mut" && margs.is_empty() {
            if let Some(ne) = self.as_mut_of_text(recv) {
                let ne = self.keep_expr(ne);
                return self.expr(ne, expected);
            }
        }
        let tf: Option<&[GArg]> = (!gargs.is_empty()).then_some(&gargs[..]);
        // `x.unwrap()` / `x.expect(..)`: panic の場所 (メソッド名の位置) を先に書いておく (#[track_caller] 相当)
        // (and `c.borrow()` / `c.replace(..)` .. of a RefCell, whose overlapping borrow panics at the call, as in std)
        let refcell = matches!(method, "borrow" | "borrow_mut" | "replace" | "replace_with" | "take" | "swap")
            && self.user_code
            && self.peek(recv).is_some_and(|t| self.is_refcell(t));
        if (refcell || matches!(method, "unwrap" | "expect" | "unwrap_err" | "expect_err")) && self.prog.panic_handler.is_none() {
            if let Some(&ci) = self.prog.const_index.get("__EXR_CALLER") {
                // (in a `#[track_caller]` fn: where it was called)
                let at = if self.caller_in.is_some() {
                    self.restore_caller();
                    super::CallAt::CallerIn
                } else {
                    let (l, c) = self.loc(msp.at);
                    let loc = ((l as i64) << 16) | c as i64;
                    let v = self.b.ins().iconst(types::I64, loc);
                    let a = self.static_sym(ci);
                    self.b.ins().store(mf(), v, a, 0);
                    super::CallAt::Loc(loc)
                };
                // (and again right before the call (call_fn_inner): a call in the receiver or the arguments,
                // `c.borrow().get(9).unwrap()`, stores its own location in between)
                self.caller_locs.push((method.to_string(), at, false));
            }
        } else if !self.prog.track_caller.is_empty()
            && (self.prog.panic_handler.is_none() || self.custom_panic_caller_helper().is_some())
        {
            // (a method that may be a user `#[track_caller]` one: where it is called, stored right before the call)
            let at = if self.caller_in.is_some() { super::CallAt::CallerIn } else { super::CallAt::Pos(msp.at) };
            self.caller_locs.push((method.to_string(), at, true));
        }
        // 受け手が `a.as_slice()` (a: 配列) なら `(&a[..])` にして呼び直す (`a.as_slice().len()`)
        // (an array's `as_mut()` too: its one AsMut is `AsMut<[T]>`, `seed.as_mut().iter_mut()` in rand_core)
        if let Expr::MethodCall(ir, iname, _, iargs, _) = strip_paren(recv) {
            // (and a String's / str's `as_mut()`, `s.as_mut().len()`: `(s.as_mut_str())`, as the call alone is lowered,
            // so the method is the str's)
            if iargs.is_empty() && iname == "as_mut" {
                if let Some(nr) = self.as_mut_of_text(ir) {
                    // (the call's span: an unsafe method's check needs it)
                    let m2 = Expr::MethodCall(Box::new(paren(nr)), method.to_string(), gargs.clone(), margs.clone(), msp);
                    return self.method_call(&m2, expected);
                }
            }
            if iargs.is_empty() && matches!(iname.as_str(), "as_slice" | "as_mut_slice" | "as_mut") {
                if let Some(Ty::Array(..)) = self.peek(ir).map(|t| self.strip_refs(t)) {
                    let r = (**ir).clone();
                    let ix = Expr::Index(Box::new(paren(r)), Box::new(full_range()), crate::parse::Span::default());
                    let nr = paren(Expr::Ref(iname != "as_slice", Box::new(ix)));
                    let m2 = Expr::MethodCall(Box::new(nr), method.to_string(), gargs.clone(), margs.clone(), crate::parse::Span::default());
                    return self.method_call(&m2, expected);
                }
            }
        }
        // `[T; N]::as_slice()` / `as_mut_slice()`: `&a[..]` / `&mut a[..]`
        // (and a slice's `as_mut()` (`T: AsMut<[u8]> + ?Sized` at `[u8]`), a Vec's where it is its AsMut<[T]>, or
        // its AsMut<Vec<T>>, the Vec itself: as_mut_of_vec)
        if margs.is_empty() && matches!(method, "as_slice" | "as_mut_slice" | "as_mut") {
            let array = match self.peek(recv).map(|t| self.strip_refs(t)) {
                Some(Ty::Array(..)) => true,
                Some(Ty::Slice(_)) => method == "as_mut",
                _ => false,
            };
            let of_vec = if method == "as_mut" && !array { self.as_mut_of_vec(recv, expected) } else { None };
            if array || matches!(of_vec, Some((true, _))) {
                let ix = Expr::Index(Box::new(paren(recv.clone())), Box::new(full_range()), crate::parse::Span::default());
                let e = Expr::Ref(method != "as_slice", Box::new(ix));
                return self.expr(&e, expected);
            }
            if of_vec.is_some() {
                // (`&mut *v` through the receiver's references: `&mut **r` of an `r: &mut Vec<T>`)
                let mut e = paren(recv.clone());
                let mut t = self.peek(recv);
                while let Some(Ty::Ref(_, i)) = t {
                    e = paren(Expr::Unary("*".into(), Box::new(e), crate::parse::Span::default()));
                    t = Some(*i);
                }
                return self.expr(&Expr::Ref(true, Box::new(e)), expected);
            }
        }
        // `x.hash(state)` (x: タプル / Option で Hash の impl がない): std と同じく要素を順に (Option は判別子 (isize) と中身)
        if method == "hash" && margs.len() == 1 {
            if let Some(Ty::Struct(sid)) = self.peek(recv).map(|t| self.strip_refs(t)) {
                // (the state reborrowed, `&mut *state`: a `&mut H` passed on is not moved, `self.a.hash(state);
                //  self.b.hash(state);` (syn's gen/hash.rs))
                let st = &Expr::Ref(true, Box::new(Expr::Unary("*".into(), Box::new(paren(margs[0].clone())), crate::parse::Span::default())));
                // (参照ならそのまま使う: ローカル変数の参照を新たに取らない)
                let rv: Expr = if matches!(self.peek(recv), Some(Ty::Ref(..))) {
                    recv.clone()
                } else {
                    Expr::Ref(false, Box::new(paren(recv.clone())))
                };
                let base = self.prog.base_of(sid);
                let derived = self.prog.derived.get(&base).is_some_and(|ds| ds.iter().any(|d| d == "Hash"));
                let named = self.explicit_trait.as_ref().filter(|(m, _)| m == "hash").map(|(_, t)| t.rsplit("::").next().unwrap_or(t));
                let use_derive = match named {
                    Some(tr) => tr == "Hash",
                    None => self.prog.method(sid, "hash").is_none()
                        || self.parameter_bounds(recv).is_some_and(|bs| bs.iter().any(|b| b.rsplit("::").next() == Some("Hash"))),
                };
                if derived && use_derive {
                    let mut value = recv.clone();
                    let mut ty = self.peek(recv);
                    while let Some(Ty::Ref(_, inner)) = ty {
                        value = Expr::Unary("*".into(), Box::new(paren(value)), Default::default());
                        ty = Some(*inner);
                    }
                    let value = Expr::Ref(false, Box::new(paren(value)));
                    let call = Expr::Call(Box::new(path_expr("__exr_derived_hash")), vec![value, st.clone()]);
                    return self.expr(&call, expected);
                }
                if self.prog.method(sid, "hash").is_none() {
                    if self.prog.is_tuple(sid) {
                        let n = self.prog.structs[sid as usize].fields.len();
                        let mut stmts = vec![let_stmt("__hs", st.clone()), let_stmt("__hv", rv)];
                        for i in 0..n {
                            let f = paren(Expr::Field(Box::new(path_expr("__hv")), i.to_string(), crate::parse::Span::default()));
                            let hs = Expr::Ref(true, Box::new(Expr::Unary("*".into(), Box::new(path_expr("__hs")), crate::parse::Span::default())));
                            stmts.push(Stmt::Expr(mcall(f, "hash", vec![hs]), true));
                        }
                        let e = Expr::Block(None, false, PBlock { stmts, spos: Default::default() });
                        return self.expr(&e, expected);
                    }
                    if self.prog.structs[self.prog.base_of(sid) as usize].name == "Option" {
                        let mut e = crate::parse::parse_expr(
                            "{
                                let __hs = 0;
                                match 0 {
                                    None => (0isize).hash(&mut *__hs),
                                    Some(__hx) => {
                                        (1isize).hash(&mut *__hs);
                                        (*__hx).hash(&mut *__hs)
                                    }
                                }
                            }",
                        )?;
                        // (テンプレートの `0` の所に、状態と受け手を入れる)
                        if let Expr::Block(_, _, b) = &mut e {
                            if let Some(Stmt::Let(_, _, init, _, ..)) = b.stmts.get_mut(0) {
                                *init = Some(st.clone());
                            }
                            if let Some(Stmt::Expr(Expr::Match(s, _), _)) = b.stmts.get_mut(1) {
                                **s = rv;
                            }
                        }
                        return self.expr(&e, expected);
                    }
                }
            }
        }
        // `it.flatten()` (要素が &Vec<T> / &[T] / &[T; N]): `it.flat_map(|x| x.iter())`
        if method == "flatten" && margs.is_empty() {
            let receiver = self.peek(recv).filter(|&t| !self.prog.has_param(t));
            if let Some((_, element)) = receiver.and_then(|t| self.prog.assoc_of(t, "Item")).and_then(|item| self.prog.flatten_ref_layout(item))
                && !receiver.is_some_and(|t| crate::ast_infer::has_inherent_flatten(self.prog, t))
            {
                let (v, t) = self.expr(recv, None)?;
                let Some(v) = v else { return Ok((None, Ty::Never)) };
                return self.call_named("__exr_flatten_ref", vec![t, element], &[(v, t)], SP);
            }
        }
        // `v.get(a..b)` (Vec): スライスにしてから (`(&v[..]).get(a..b)`)
        if (method == "get" || method == "get_mut")
            && (matches!(margs.first(), Some(Expr::Range(..))) || margs.first().is_some_and(|a| self.range_of_value(a).is_some()))
            && matches!(self.peek(recv).map(|t| self.strip_refs(t)), Some(Ty::Struct(sid)) if self.vec_fields(sid).is_some())
        {
            let r: Expr = if matches!(self.peek(recv), Some(Ty::Ref(..))) {
                paren(Expr::Unary("*".into(), Box::new(recv.clone()), crate::parse::Span::default()))
            } else {
                recv.clone()
            };
            let ix = Expr::Index(Box::new(paren(r)), Box::new(full_range()), crate::parse::Span::default());
            let ne = Expr::MethodCall(Box::new(ix), method.to_string(), vec![], margs.clone(), crate::parse::Span::default());
            let t0 = self.lets.get(&(e as *const Expr as usize)).copied();
            if let Some(t) = t0 {
                self.lets.insert(&ne as *const Expr as usize, t);
            }
            let r = self.expr(&ne, expected);
            if t0.is_some() {
                self.lets.remove(&(&ne as *const Expr as usize));
            }
            return r;
        }
        // `v[a..b].iter()` / `s[1..].len()`: 範囲の添字の受け手は自動で借用する (書き換えるメソッドは &mut)
        if let Expr::Index(base, ix, _) = strip_paren(recv) {
            let mutating_str = matches!(method, "make_ascii_lowercase" | "make_ascii_uppercase" | "as_bytes_mut")
                && self.peek(base).is_some_and(|t| match self.strip_refs(t) {
                    Ty::Str | Ty::Box(Ty::Str) => true,
                    Ty::Struct(sid) => self.std_struct_name(sid) == "String",
                    _ => false,
                });
            if (matches!(&**ix, Expr::Range(..)) || (mutating_str && self.builtin_bound_pair_index(base, ix)))
                && !matches!(
                    method,
                    "sort" | "sort_unstable" | "sort_by" | "sort_unstable_by" | "sort_by_key" | "sort_unstable_by_key" | "sort_by_cached_key"
                )
            {
                let mutating = mutating_str || matches!(
                    method,
                    "reverse" | "swap" | "fill" | "rotate_left" | "rotate_right" | "iter_mut" | "copy_from_slice" | "clone_from_slice" | "split_at_mut"
                );
                if matches!(method, "char_indices" | "encode_utf16") && self.bk_on() {
                    // Rebuilding the call below changes the AST identity. Attach the original
                    // source loan to this call before constructing its implicit reference.
                    let mut source = strip_paren(recv);
                    while let Expr::Index(base, index, _) = source {
                        if !matches!(&**index, Expr::Range(..)) { break; }
                        source = strip_paren(base);
                    }
                    if let Expr::MethodCall(owner, name, _, args, _) = source
                        && name == "as_str" && args.is_empty()
                        && self.peek(owner).is_some_and(|t| matches!(self.strip_refs(t), Ty::Struct(id) if self.prog.structs[id as usize].name == "String"))
                    { source = strip_paren(owner); }
                    self.bk_builtin_recv(e, source, false, true);
                    if let Some(ty @ Ty::Struct(id)) = self.peek(source) && self.prog.structs[id as usize].name == "String" {
                        self.bk_builtin_temp_borrow(e, source, ty);
                    }
                }
                let nr = paren(Expr::Ref(mutating, Box::new(strip_paren(recv).clone())));
                let ne = Expr::MethodCall(Box::new(nr), method.to_string(), gargs.clone(), margs.clone(), crate::parse::Span::default());
                // (型推論が元の呼び出しに記録した型を、作り直したノードにも写す: `s[..4].try_into()`)
                let t0 = self.lets.get(&(e as *const Expr as usize)).copied();
                if let Some(t) = t0 {
                    self.lets.insert(&ne as *const Expr as usize, t);
                }
                let r = self.expr(&ne, expected);
                if t0.is_some() {
                    self.lets.remove(&(&ne as *const Expr as usize));
                }
                return r;
            }
        }
        // 値としての `[a, b].into_iter()`: Vec にしてから (配列の変数で要素が Copy なら iter().copied())
        if method == "into_iter" && margs.is_empty() {
            if self.prog.index.contains_key("__exr_array_into_iter")
                && (matches!(strip_paren(recv), Expr::Array(..) | Expr::Repeat(..)) || matches!(self.peek(recv), Some(Ty::Array(..))))
            {
                let inferred = self.lets.get(&(e as *const Expr as usize)).copied().or(expected);
                let hint = match inferred {
                    Some(Ty::Struct(iter)) if self.prog.struct_index.get("__ArrayIntoIter") == Some(&self.prog.base_of(iter)) => {
                        match self.prog.structs[iter as usize].args.as_slice() {
                            [element, Ty::Array(Ty::Unit, len)] => Some(Ty::Array(intern(*element), *len)),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                let (v, ty) = self.expr(recv, hint)?;
                if ty == Ty::Never {
                    return Ok((v, ty));
                }
                if let (Some(v), Ty::Array(element, len)) = (v, ty) {
                    return self.call_named("__exr_array_into_iter", vec![*element, Ty::Array(intern(Ty::Unit), len)], &[(v, ty)], msp.at);
                }
                return err(msp.at, "expected an array for its owning iterator");
            }
            if let Expr::Array(es) = strip_paren(recv) {
                let inferred = self.lets.get(&(e as *const Expr as usize)).copied().or(expected);
                let lowered: &Expr = self.keep_expr(mcall(vec_of(es), "into_iter", vec![]));
                if let (Some(Ty::Struct(iter)), Expr::MethodCall(vector, ..)) = (inferred, lowered)
                    && self.prog.struct_index.get("IntoIter") == Some(&self.prog.base_of(iter))
                    && let [element] = self.prog.structs[iter as usize].args.as_slice()
                    && !self.prog.has_param(*element)
                    && let Some(&vec_base) = self.prog.struct_index.get("Vec")
                {
                    let element = *element;
                    let vector_ty = Ty::Struct(self.prog.instantiate(vec_base, vec![element])?);
                    let vector = strip_paren(vector);
                    self.lets.insert(vector as *const Expr as usize, vector_ty);
                    // vec_of evaluates complex elements in bindings before the vec! invocation.
                    if let Expr::Block(_, _, block) = vector {
                        for stmt in &block.stmts {
                            match stmt {
                                Stmt::Let(..) => { self.lets.insert(crate::ast_infer::stmt_key(stmt), element); }
                                Stmt::Expr(expr, false) => { self.lets.insert(expr as *const Expr as usize, vector_ty); }
                                _ => {}
                            }
                        }
                    }
                }
                return self.expr(lowered, expected);
            }
            if let Some(Ty::Array(el, _)) = self.peek(recv) {
                if !self.needs_drop(*el) && self.prog.struct_index.contains_key("Copied") {
                    let e = mcall(mcall(paren(recv.clone()), "iter", vec![]), "copied", vec![]);
                    return self.expr(&e, expected);
                }
            }
        }
        // ブランケット impl のメソッドをプリミティブ型・&str で呼ぶ (`5.describe()` / `"x".describe()`)
        // (and `()`, and a reference to one (`r.use_mut()` with `r: &mut ()`): Self is the referent, and the reference
        // itself is the receiver, as rustc's probe matches `&mut self` with it)
        // (not where Program::prim_probe found the number's own method first, #360)
        if let Some(&bid) = self.prog.blanket_method(method).as_ref().filter(|_| !prim_own) {
            let pt = self.peek(recv).or_else(|| {
                let sig = &self.prog.sigs[self.fn_item(strip_paren(recv))? as usize];
                (!sig.is_generic() && !sig.is_unsafe && !sig.is_extern).then(|| {
                    Ty::Fn(crate::types::intern_fn(crate::types::FnTy { foreign_abi: sig.foreign_abi, is_unsafe: sig.pointer_is_unsafe(), params: sig.params.clone(), ret: sig.ret }))
                })
            });
            let prim = |t: Ty| t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char);
            let scalar = |t: Ty| prim(t) || matches!(t, Ty::Fn(_));
            // (or the reference's own impl, `impl Tr for &u8` (`u8::__ref_m`): rustc's probe takes the receiver's type
            // as it is first)
            let own = match pt.map(|t| self.strip_refs(t)) {
                Some(Ty::Struct(sid)) => self.prog.self_method(sid, method).is_some(),
                Some(t @ Ty::Fn(_)) => self.prog.prim_method(t, method).is_some_and(|id| id != bid),
                _ => false,
            } || matches!(pt, Some(Ty::Ref(_, i)) if (prim(*i) || *i == Ty::Str) && self.prog.index.contains_key(&format!("{}::__ref_{method}", self.prog.tn(*i))))
                // (and a number's own impl, `impl MaybeIntoWasmAbi for u32` beside `impl<T: OptionIntoWasmAbi> .. for T`)
                || pt.is_some_and(|t| prim(t) && self.prog.index.get(&format!("{}::{method}", self.prog.tn(t))).is_some_and(|&i| i != bid));
            // (`()`, and what is behind a reference (a `Box` too: Self is the box, before the deref to what it
            // holds), when the impl's bounds hold of it: `impl<T: ?Sized> FutureExt for T where T: Future` is not
            // `()`'s)
            let bsig = &self.prog.sigs[bid as usize];
            let bounds = bsig.trait_of.as_deref().or(bsig.impl_trait.as_deref()).and_then(|tr| self.prog.blanket_bounds.get(tr));
            let prog = self.prog;
            let holds = |t: Ty| bounds.is_none_or(|bs| blanket_impls_hold(prog, t, bs, &mut vec![], &mut vec![]));
            // At the first receiver step `&str` directly matches `&self` with Self = str
            // when the blanket impl allows that parameter to be unsized.
            let str_self = matches!(bsig.params.first(), Some(Ty::Ref(m, Ty::Param(k)))
                if (!m || matches!(pt, Some(Ty::Ref(true, _))))
                    && prog.fn_maybe_unsized.get(&bid).is_some_and(|gs| gs.contains(&(*k as usize))));
            // (a `&mut self` method through a `&mut` of a reference, `z.use_mut()` with `z: &mut &str`: rustc's probe
            // matches `&mut Self` with the receiver's type as it is, Self the reference (not the str behind it))
            let ref_self = matches!(bsig.params.first(), Some(Ty::Ref(true, Ty::Param(_)))) && matches!(pt, Some(Ty::Ref(true, Ty::Ref(..))));
            let extra = |t: Ty| (scalar(t) || matches!(t, Ty::Unit | Ty::Box(_)) || (t == Ty::Str && str_self) || (ref_self && matches!(t, Ty::Ref(..)))) && holds(t);
            let to_prim = matches!(pt, Some(Ty::Ref(_, i)) if extra(*i));
            // (not a `&str` / `&mut str` the impl's bounds do not hold of when str has an impl of its own, zeroize's
            // `impl Zeroize for str` beside `impl<Z: DefaultIsZeroes> Zeroize for Z`: rustc's probe goes on to the str)
            // (nor one std's str has a method of its own of the name: `s.len()` beside object's `impl<T: Read + Seek>
            // ReadCacheOps for T { fn len(&mut self) }`)
            let str_own = |t: Ty| !holds(t) && (prog.index.get(&format!("str::{method}")).is_some_and(|&i| i != bid) || crate::program::Program::std_inherent(Ty::Str, method));
            // (a `&mut self` method of a number: of the place itself, `(&mut x).zeroize()`, not of a copy of its value)
            if !own && matches!(bsig.params.first(), Some(Ty::Ref(true, _))) && pt.is_some_and(|t| scalar(t) && holds(t)) {
                let by_mut = paren(Expr::Ref(true, Box::new(Expr::clone(recv))));
                let ne: &Expr = self.keep_expr(Expr::MethodCall(Box::new(by_mut), method.to_string(), gargs.clone(), margs.clone(), msp));
                return self.expr(ne, expected);
            }
            // (a number's only when the blanket impl's bounds hold of it)
            if !own && pt.is_some_and(|t| (scalar(t) && holds(t)) || (matches!(t, Ty::Ref(_, Ty::Str)) && !str_own(t)) || (t == Ty::Unit && holds(t))) || (!own && to_prim) {
                // A blanket method can still require a trait implemented by function pointers only.
                if let Some(ft @ Ty::Fn(_)) = pt && self.fn_item(strip_paren(recv)).is_some() {
                    self.fn_item_method_error(bid, ft, method)?;
                }
                // (an `unsafe fn` of the trait: E0133 outside `unsafe`, as for any method)
                self.check_unsafe_call(bid, msp.start)?;
                let (v, t) = self.expr(recv, None)?;
                if t == Ty::Never {
                    return Ok((None, Ty::Never));
                }
                let args: Vec<&Expr> = margs.iter().collect();
                if let (Ty::Ref(m, i), Some(v)) = (t, v) {
                    if extra(*i) {
                        // (a `&self` method through a `&mut`: the reference is shared for it; `self` by value keeps it
                        // as it is)
                        let shared_self = matches!(self.prog.sigs[bid as usize].params.first(), Some(Ty::Ref(false, _)));
                        let rt = Ty::Ref(m && !shared_self, i);
                        // (the receiver is reborrowed: `*r`, which a result that borrows from self holds
                        // (`let r2 = r.get(); *r = 5;` while r2 is used is E0506))
                        let t0 = self.bk.call_temps.len();
                        if self.bk_on() {
                            // (`self` by value of a reference whose result is Self (`fn id(self) -> Self`): the result
                            // may be the reborrow. Not another parameter (`fn pick<U>(self, v: U) -> U`))
                            let bs = &self.prog.sigs[bid as usize];
                            let by_value = !matches!(bs.params.first(), Some(Ty::Ref(..))) && mentions_param0(self.prog, bs.ret, 0);
                            let flows = by_value || self.bk_ret_from(bid, 0);
                            let ev = self.bk_recv_ev(recv, rt, flows);
                            // (a `&mut` receiver whose arguments name it (`r.touch({ *r = 5; })`): its loan lasts while
                            // they are evaluated)
                            let hold = match (&ev, borrowck::root_local(recv)) {
                                (Some(borrowck::Ev::Acc(_, borrowck::Acc::Borrow(ln), _)), Some(n)) if matches!(rt, Ty::Ref(true, _)) && margs.iter().any(|a| borrowck::mentions(a, n)) => Some(*ln),
                                _ => None,
                            };
                            self.bk_push(ev);
                            if let Some(ln) = hold {
                                self.bk_call_temp(&[borrowck::Src::Loan(ln)], true);
                            }
                        }
                        let r = self.call_fn(bid, Some((v, rt)), &args, tf, expected, SP);
                        self.bk_call_temps_end(t0);
                        return r;
                    }
                }
                // (`self` by value, `fn into_maybe_abi(self)`: the value itself, Self the number)
                if !matches!(self.prog.sigs[bid as usize].params.first(), Some(Ty::Ref(..))) && t != Ty::Unit {
                    if let Some(v) = v {
                        return self.call_fn(bid, Some((v, t)), &args, tf, expected, SP);
                    }
                }
                // (&self に渡すのは値のアドレス。&str は fat pointer の置き場所のアドレスがそのまま &&str; `()` は
                // 1 バイトの置き場所)
                let addr = match v {
                    Some(v) if t.is_fat() => v,
                    Some(v) => {
                        let ss = self.slot(t);
                        self.b.ins().stack_store(v, ss, 0);
                        self.b.ins().stack_addr(PTR, ss, 0)
                    }
                    None if t == Ty::Unit => {
                        let ss = self.slot(Ty::U8);
                        self.b.ins().stack_addr(PTR, ss, 0)
                    }
                    None => return Ok((None, Ty::Never)),
                };
                return self.call_fn(bid, Some((addr, Ty::Ref(false, intern(t)))), &args, tf, expected, SP);
            }
            // (`self` by value on a reference to a struct the blanket impl covers as it is, `(&s).into_maybe_abi()` of
            // `impl<T: OptionIntoWasmAbi> MaybeIntoWasmAbi for T` with `&S: OptionIntoWasmAbi`: Self is the reference,
            // as rustc's probe takes the receiver's type first; no move out of it)
            // (not when the struct's inherent method takes the reference as it is, `fn pick(&self)` for `(&s).pick()`:
            // an inherent method comes first at the same receiver type)
            let by_value = !matches!(self.prog.sigs[bid as usize].params.first(), Some(Ty::Ref(..)));
            if let Some(rt @ Ty::Ref(rm, Ty::Struct(sid))) = pt {
                let ref_own = self.prog.method(*sid, &format!("__ref_{method}")).is_some();
                let inherent = self.prog.self_method(*sid, method).is_some_and(|id| {
                    let s = &self.prog.sigs[id as usize];
                    s.impl_trait.is_none() && s.trait_of.is_none() && matches!(s.params.first(), Some(Ty::Ref(m, _)) if *m == rm)
                });
                if by_value && !ref_own && !inherent && bounds.is_some() && holds(rt) {
                    self.check_unsafe_call(bid, msp.start)?;
                    let (v, t) = self.expr(recv, None)?;
                    let Some(v) = v else { return Ok((None, Ty::Never)) };
                    let args: Vec<&Expr> = margs.iter().collect();
                    return self.call_fn(bid, Some((v, t)), &args, tf, expected, SP);
                }
            }
        }
        // `b.as_ref()` / `b.as_mut()` (b: Box<T> / &Box<T>): 中身への参照 (Box と参照は同じ表現)
        if matches!(method, "as_ref" | "as_mut") && margs.is_empty() {
            let mut t = self.peek(recv);
            while let Some(Ty::Ref(_, i)) = t {
                t = Some(*i);
            }
            if let Some(Ty::Box(inner)) = t {
                let (v, mut vt) = self.read_no_move(recv)?;
                let Some(mut v) = v else { return Ok((None, Ty::Never)) };
                while let Ty::Ref(_, i) = vt {
                    v = if i.is_fat() { v } else { self.b.ins().load(PTR, mf(), v, 0) };
                    vt = *i;
                }
                return Ok((Some(v), Ty::Ref(method == "as_mut", inner)));
            }
        }
        // prelude の `v.__push_auto(x)` (partition など): x が `&T` で v が `Vec<T>` なら `*x` を push
        if method == "__push_auto" && margs.len() == 1 {
            let a = &margs[0];
            let elem = match self.peek(recv).map(|t| self.strip_refs(t)) {
                Some(Ty::Struct(sid)) => self.vec_fields(sid).map(|f| f.2),
                _ => None,
            };
            let e = match (self.peek(a), elem) {
                (Some(Ty::Ref(_, i)), Some(el)) if *i == el => {
                    mcall(paren(recv.clone()), "push", vec![Expr::Unary("*".into(), Box::new(paren(a.clone())), crate::parse::Span::default())])
                }
                _ => mcall(paren(recv.clone()), "push", vec![a.clone()]),
            };
            return self.expr(&e, expected);
        }
        // `os_string.push("..")` (OsString は String): 文字列を足す
        if method == "push" && margs.len() == 1 {
            let is_string = |t: Option<Ty>| {
                matches!(t.map(|t| self.strip_refs(t)), Some(Ty::Struct(sid)) if self.prog.structs[sid as usize].base.is_none() && self.prog.structs[sid as usize].name == "String")
            };
            let a = &margs[0];
            let at = self.peek(a);
            if is_string(self.peek(recv)) && (matches!(at.map(|t| self.strip_refs(t)), Some(Ty::Str)) || (matches!(at, Some(Ty::Ref(..))) && is_string(at))) {
                let e = mcall(paren(recv.clone()), "push_str", vec![a.clone()]);
                return self.expr(&e, expected);
            }
        }
        // prelude の `s.__push_piece(c)` (String への collect): 要素の型で push / push_str
        if method == "__push_piece" && margs.len() == 1 {
            let a = &margs[0];
            let r = paren(recv.clone());
            let e = match self.peek(a).map(|t| self.strip_refs(t)) {
                Some(Ty::Char) if matches!(self.peek(a), Some(Ty::Ref(..))) => mcall(r, "push", vec![Expr::Unary("*".into(), Box::new(paren(a.clone())), crate::parse::Span::default())]),
                Some(Ty::Char) | None => mcall(r, "push", vec![a.clone()]),
                Some(Ty::Str) => mcall(r, "push_str", vec![a.clone()]),
                Some(Ty::Box(Ty::Str)) => {
                    let borrowed = Expr::Ref(false, Box::new(Expr::Unary("*".into(), Box::new(paren(a.clone())), Default::default())));
                    mcall(r, "push_str", vec![borrowed])
                }
                Some(Ty::Struct(id)) if self.std_struct_name(id) == "__CowStr" => {
                    mcall(r, "push_str", vec![mcall(paren(a.clone()), "as_ref", vec![])])
                }
                _ => mcall(r, "push_str", vec![mcall(paren(a.clone()), "as_str", vec![])]),
            };
            return self.expr(&e, expected);
        }
        // (`a.eq(&b)` / `a.lt(&b)` .. of a type whose PartialEq / PartialOrd is derived: the comparison `a == b`, which the
        // derive gives; not when the type has a method of the name)
        if margs.len() == 1 && matches!(&*method, "eq" | "ne" | "lt" | "le" | "gt" | "ge") {
            if let Some(r) = self.derived_cmp_method(recv, method, &margs[0], expected, msp.start)? {
                return Ok(r);
            }
            // (`x.ne(&y)` / `x.gt(&&0)` of a scalar behind n references: Self is x's type less one reference, the
            // argument a reference to Self, and std's impls for references compare what they point to: the comparison
            // of the two, each dereferenced n times (at least once for the argument). Not where a trait of the program's
            // declares a method of the name)
            if gargs.is_empty() && self.explicit_trait.is_none()
                && let Some(rt) = self.peek(recv)
                && let Some(op) = scalar_cmp_operator(self, rt, method)
            {
                let mut n = 0;
                let mut b = rt;
                while let Ty::Ref(_, i) = b {
                    n += 1;
                    b = *i;
                }
                let deref = |mut e: Expr, k: usize| {
                    for _ in 0..k {
                        e = Expr::Unary("*".to_string(), Box::new(paren(e)), msp);
                    }
                    paren(e)
                };
                // (the argument's references all taken off, as its deref coercion to `&Self` takes the extra ones:
                // `x.eq(&&2)` of an `x: &u8`)
                let k = self.arg_ref_depth(&margs[0]).max(n).max(1);
                let cmp = Expr::Binary(op.to_string(), Box::new(deref(recv.clone(), n)), Box::new(deref(margs[0].clone(), k)), msp);
                let cmp = self.keep_expr(cmp);
                return self.expr(cmp, expected);
            }
        }
        // `x.into()`: 期待型の `T::from(x)` (String は String::from、整数は広げるキャスト)
        if method == "into" && margs.is_empty() {
            let rt = self.peek(recv);
            let recv_own = rt.is_some_and(|ty| self.inherent_into_on(ty));
            let target = expected.or_else(|| self.lets.get(&(e as *const Expr as usize)).copied());
            // (into its own type, std's `impl<T> From<T> for T`: the value itself. `true.into()` as the `bool` a
            // `T: Into<u64>` fn returns stays a bool, which the bound below must not make a u64)
            if let (Some(t), Some(r), false) = (target, rt, recv_own) {
                if t == r && !self.prog.has_param(t) {
                    return self.expr(recv, Some(t));
                }
            }
            // (else, with no number or struct expected of it, the U of the fn's bound `T: Into<U>` on x's type: in an
            // instance the receiver is the parameter's type (u8), and foldhash's `x.into() << n` expects no useful type)
            let target = match (target, rt) {
                (Some(t), _) if t.is_int() || t.is_float() || matches!(t, Ty::Char | Ty::Struct(_) | Ty::Array(..)) => Some(t),
                (_, Some(r)) => self.conversion_bound_target(recv, r, "Into").or(target),
                _ => target,
            };
            // (a fn pointer with nothing expected of it, `foo().into()(&())` of an `impl Into<for<'a> fn(&'a ())>`:
            // std's only impl for it, into itself)
            if let (None, Some(r @ Ty::Fn(_))) = (target, rt) {
                return self.expr(recv, Some(r));
            }
            // (a placeholder into what its `T: Into<u32>` bound gives, not a user's `impl From<Cp> for u32`)
            if !recv_own && let Some(t) = target && let Some(v) = self.into_by_bound(recv, rt, t) {
                return v;
            }
            if !recv_own {
                match target {
                    // `"msg".into()` / `e.into()` → Box<dyn Error> (std's `From<&str>` / `From<E: Error>` of it)
                    Some(want @ Ty::Box(Ty::Dyn(tr))) if crate::types::dyn_autos(tr).0 == "Error" => {
                        let (v, t) = self.expr(recv, None)?;
                        let Some(v) = v else { return Ok((None, Ty::Never)) };
                        if let Some(d) = self.into_dyn_error(v, t, want, SP)? {
                            return Ok((Some(d), want));
                        }
                        return Ok((Some(v), t));
                    }
                    Some(Ty::Struct(sid)) => {
                        let converted = Ty::Struct(sid);
                        // Check the generic body against its conversion bound
                        // before selecting a concrete prelude constructor.
                        if let Some(source) = rt
                            && (self.has_structured_bound("From", converted, &[source])
                                || self.prog.holds_placeholder(source, 0)
                                    && self.converts_by_bound(recv, source, "Into", converted))
                            && self.insts.lock().unwrap().lenient
                        {
                            let (_, ty) = self.expr(recv, Some(source))?;
                            return Ok(self.zero_of(if ty == Ty::Never { ty } else { converted }));
                        }
                        // (a type parameter none of whose bounds converts it, into std's String: none of String's
                        // `From` impls is for it. rustc's E0277 for `bar.into()` of a `bar: impl ToString`)
                        if let Some(Ty::Struct(ps)) = rt
                            && self.prog.is_placeholder(ps)
                            && self.prog.struct_item.get(sid as usize).is_some_and(|&i| i >= self.prog.prelude_from)
                            && self.prog.structs[sid as usize].name == "String"
                        {
                            let shown = placeholder_shown(self.prog, ps);
                            return err(SP, format!("the trait bound `String: From<{shown}>` is not satisfied {}", crate::traits::SOLVED_NO));
                        }
                        if let Some(Ty::Struct(error)) = rt
                            && self.prog.is_placeholder(error)
                            && let Some(result) = self.into_from_try_into_error(recv, error, converted)
                        {
                            return result;
                        }
                        let is_vec = self.prog.structs[self.prog.base_of(sid) as usize].name == "Vec";
                        // (a receiver inference has no type of: `T::from(x)` is a T, `std::ffi::OsString::from(name)`)
                        let rt = rt.or_else(|| self.from_call_ty(recv));
                        if let Some(id) = self.prog.method(sid, "from").filter(|_| !is_vec || !self.std_vec_from(rt)) {
                            let id = self.from_for_source(sid, id, rt);
                            // An unsized receiver can be borrowed for From<&T> after autoderef.
                            let recv: &Expr = if self.peek(recv).is_some_and(Ty::is_unsized) {
                                self.keep_expr(Expr::Ref(false, Box::new(paren(recv.clone()))))
                            } else {
                                recv
                            };
                            let args: [&Expr; 1] = [recv];
                            return self.call_fn(id, None, &args, None, Some(Ty::Struct(sid)), SP);
                        }
                        // (into a Vec: `Vec::from(x)`, by std's impls for x's type)
                        if is_vec && self.std_vec_from(rt) {
                            let written = if self.ann_init == e as *const Expr as usize { target } else { None };
                            if let Some(ne) = self.vec_from(SP, recv, written)? {
                                return self.expr(ne, target);
                            }
                        }
                    }
                    // (into a reference, `impl<'a> From<&'a mut [MaybeUninit<u8>]> for &'a mut UninitSlice` (bytes'): the
                    // impl for the reference, whose self type is the one expected)
                    Some(t @ Ty::Ref(_, Ty::Struct(sid))) => {
                        if let Some(id) = self.prog.method(*sid, "__ref_from").filter(|&id| self.prog.sigs[id as usize].self_ty.is_some_and(|st| self.prog.match_ty(st, t, &mut vec![None; self.prog.sigs[id as usize].generics.len()]))) {
                            let args: [&Expr; 1] = [recv];
                            return self.call_fn(id, None, &args, None, Some(t), SP);
                        }
                    }
                    Some(t) if t.is_int() || t.is_float() || t == Ty::Char && rt == Some(Ty::U8) => {
                        // (a value of a type of the program's, `impl From<J> for f64`: that `from`; a number's is the
                        // widening cast)
                        let num = self.peek(recv).is_some_and(|a| a.is_int() || a.is_float() || matches!(a, Ty::Bool | Ty::Char));
                        let tn = self.prog.tn(t);
                        let e = if !num && self.trait_candidate(&format!("{tn}::from"), "From").is_some() {
                            let mut fp = path_of(&tn);
                            fp.segs.push(crate::parse::Seg { name: "from".into(), args: vec![], fn_args: None, text: "from".into() });
                            Expr::Call(Box::new(Expr::Path(None, fp)), vec![recv.clone()])
                        } else {
                            Expr::Cast(Box::new(paren(recv.clone())), ty_named(&tn))
                        };
                        return self.expr(&e, Some(t));
                    }
                    _ => {}
                }
            }
        }
        // `x.try_into()` into `Result<U, E>` where U implements TryFrom (`impl TryFrom<&str> for Alphabet`): `U::try_from(x)`,
        // as std's blanket `impl<T, U: TryFrom<T>> TryInto<U> for T` gives it. Integers and slices are handled elsewhere
        if method == "try_into" && margs.is_empty() {
            // (a receiver's own try_into, also through references (`(&source).try_into()`), is that method)
            let recv_own = match self.peek(recv).map(|t| self.strip_refs(t)) {
                Some(Ty::Struct(sid)) => self.prog.method(sid, "try_into").is_some(),
                _ => false,
            };
            let target = expected.or_else(|| self.lets.get(&(e as *const Expr as usize)).copied());
            if !recv_own && gargs.is_empty() && (self.edition() >= 2021 || self.prog.use_names.contains("TryInto"))
                && self.explicit_trait.as_ref().is_none_or(|(_, tr)| tr.rsplit("::").next() == Some("TryInto"))
                && let Some(source) = self.peek(recv)
            {
                // (else U of the expected `Result<U, E>`, also a reference: schemars' `impl<'a> TryFrom<&'a mut Value>
                // for &'a mut Schema` and `i.try_into().ok()` with i: &mut Value)
                if let Ty::Struct(sid) = source
                    && let Some(result) = self.try_into_by_bound(recv, sid)
                {
                    return result;
                }
                let destination = self.conversion_bound_target(recv, source, "TryInto").or_else(|| match target {
                    Some(Ty::Struct(rs)) if self.prog.structs[self.prog.base_of(rs) as usize].name == "Result" => {
                        self.prog.structs[rs as usize].args.first().copied().filter(|&u| u != source && !self.prog.has_param(u))
                    }
                    _ => None,
                });
                // (or the unwrap's, `let s: String = s0.try_into().unwrap()`, left in try_into_hint; an inferred
                // `Result<String, _>` there may guess another error type)
                let hinted = self.try_into_hint == Some(source) && target.is_none_or(|t| matches!(t, Ty::Struct(rs)
                    if self.prog.structs[self.prog.base_of(rs) as usize].name == "Result" && self.prog.structs[rs as usize].args.first() == Some(&source)));
                if self.prog.std_reflexive_try_error(source, "TryInto", &[source]).is_some()
                    && let Some(result) = self.result_of(source, "Infallible")
                    && (target == Some(result) || destination == Some(source) || hinted)
                {
                    if hinted {
                        self.try_into_hint = None;
                    }
                    let ok = self.keep_expr(Expr::Call(Box::new(path_expr("Ok")), vec![recv.clone()]));
                    return self.expr(ok, Some(result));
                }
                if let Some(destination) = destination
                    && let Some((id, result, _)) = self.prog.std_try_into_via_try_from(source, destination)
                {
                    return self.call_fn(id, None, &[recv], None, Some(result), msp.start);
                }
            }
            // (`let a: Alphabet = "x".try_into().unwrap()`: the target is the unwrap's, left in try_into_hint)
            if !recv_own && target.is_none() {
                if let Some(Ty::Struct(uid)) = self.try_into_hint {
                    if let Some(id) = self.prog.method(uid, "try_from") {
                        self.try_into_hint = None;
                        let args: [&Expr; 1] = [recv];
                        return self.call_fn(id, None, &args, None, None, SP);
                    }
                }
            }
            if !recv_own {
                if let Some(Ty::Struct(rs)) = target {
                    if self.prog.structs[rs as usize].name.starts_with("Result") {
                        if let Some(&Ty::Struct(uid)) = self.prog.structs[rs as usize].args.first() {
                            if let Some(id) = self.prog.method(uid, "try_from") {
                                let args: [&Expr; 1] = [recv];
                                return self.call_fn(id, None, &args, None, target, SP);
                            }
                        }
                    }
                }
            }
        }
        // (and to a number or another type whose `try_from` is the program's impl of TryFrom, `impl TryFrom<J> for u32`:
        // `u32::try_from(x)`; between numbers, the builtin one)
        // (not a receiver's own try_into, `impl Source { fn try_into(&self) }`)
        let own_try_into = || matches!(self.peek(recv).map(|t| self.strip_refs(t)), Some(Ty::Struct(sid)) if self.prog.method(sid, "try_into").is_some());
        if method == "try_into" && margs.is_empty() && !own_try_into() {
            let target = expected.or_else(|| self.lets.get(&(e as *const Expr as usize)).copied());
            let num = |a: Ty| a.is_int() || a.is_float() || matches!(a, Ty::Bool | Ty::Char);
            let num_recv = self.peek(recv).is_some_and(num);
            if let Some(Ty::Struct(rs)) = target {
                let r = &self.prog.structs[rs as usize];
                if self.prog.structs[self.prog.base_of(rs) as usize].name == "Result" && !r.args.is_empty() {
                    let t = r.args[0];
                    let key = format!("{}::try_from", self.ty_key(t));
                    if !self.prog.has_param(t) && !(num_recv && num(t)) && self.trait_candidate(&key, "TryFrom").is_some() {
                        let mut fp = path_of(&self.prog.tn(t));
                        if let Ty::Struct(sid) = t {
                            fp = path_of(&self.prog.structs[self.prog.base_of(sid) as usize].name);
                        }
                        fp.segs.push(crate::parse::Seg { name: "try_from".into(), args: vec![], fn_args: None, text: "try_from".into() });
                        let c = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, fp)), vec![recv.clone()]));
                        return self.expr(c, expected);
                    }
                }
            }
        }
        // `x.to_string()` (Display を実装した型。&str は str_method が String::from にする)
        if method == "to_string" && margs.is_empty() && self.prog.index.contains_key("__exr_display") {
            if let Some(t) = self.peek(recv) {
                let mut b = t;
                while let Ty::Ref(_, i) = b {
                    b = *i;
                }
                let own = match b {
                    Ty::Struct(sid) => self.prog.method(sid, "to_string").is_some(),
                    _ => false,
                };
                if !own && b != Ty::Str && self.fmt_ok(t, false) {
                    return self.to_string_value(recv, SP);
                }
            }
        }
        if let Some(r) = self.ord_method(e)? {
            return Ok(r);
        }
        if let Some(r) = self.extend_call(e, expected)? {
            return Ok(r);
        }
        if let Some(r) = self.clone_call(e)? {
            return Ok(r);
        }
        // `x.clamp(lo, hi)` (整数も Ord な型も): prelude の __exr_clamp
        if method == "clamp" && margs.len() == 2 && self.prog.index.contains_key("__exr_clamp") {
            // (`rhs.clamp(0.0, 1.0)` with `rhs: &f32` (nu-ansi-term, #320): the float's own clamp, through `*rhs`, as
            // rustc's probe reaches it (a float has no Ord, whose clamp a reference to an integer takes))
            if let Some(Ty::Ref(_, i)) = self.peek(recv) {
                if self.strip_refs(*i).is_float() {
                    let d = Expr::Paren(Box::new(Expr::Unary("*".into(), Box::new(recv.clone()), Default::default())));
                    let ne: &Expr = self.keep_expr(Expr::MethodCall(Box::new(d), method.to_string(), vec![], margs.clone(), Default::default()));
                    if let Some(t) = self.lets.get(&(e as *const Expr as usize)).copied() {
                        self.lets.insert(ne as *const Expr as usize, t);
                    }
                    return self.expr(ne, expected);
                }
            }
            let own = match self.peek(recv).map(|t| self.strip_refs(t)) {
                Some(Ty::Struct(sid)) => self.prog.method(sid, "clamp").is_some(),
                Some(_) => false,
                // (型が分からない: 自分の型に clamp があるときだけ普通のメソッド呼び出しにする)
                None => self.prog.names.iter().any(|n| n.ends_with("::clamp")),
            };
            if !own {
                let e = Expr::Call(Box::new(path_expr("__exr_clamp")), vec![recv.clone(), margs[0].clone(), margs[1].clone()]);
                return self.expr(&e, expected);
            }
        }
        // `a.max(b)` / `a.min(b)` (Ord を実装した struct / タプル / String): prelude の __exr_max / __exr_min
        if matches!(method, "max" | "min") && margs.len() == 1 && self.prog.index.contains_key("__exr_max") {
            if let Some(Ty::Struct(sid)) = self.peek(recv) {
                if self.prog.self_method(sid, method).is_none() && self.prog.self_default_method(sid, method).is_none() {
                    let f = if method == "max" { "__exr_max" } else { "__exr_min" };
                    let e = Expr::Call(Box::new(path_expr(f)), vec![recv.clone(), margs[0].clone()]);
                    return self.expr(&e, expected);
                }
            }
        }
        // (str / スライスへの trait 実装は、組み込みのメソッドより先に: `"x".hash(&mut h)`)
        if !prim_own && self.peek(recv).is_some_and(|t| matches!(self.strip_refs(t), Ty::Str | Ty::Slice(_) | Ty::Array(..))) {
            if let Some(r) = self.prim_trait_method(e, expected)? {
                self.rg_took_call(e);
                return Ok(r);
            }
        }
        self.cast_expected = (method == "cast" && gargs.is_empty()).then_some(expected).flatten();
        let r = self.builtin_method(e, expected);
        self.cast_expected = None;
        if let Some(r) = r? {
            self.rg_builtin(e, recv, r.1);
            return Ok(r);
        }
        // The standard Clone fallback of `ToOwned`, after string and slice methods.
        if method == "to_owned" && gargs.is_empty() && margs.is_empty()
            && self.explicit_trait.is_none()
            && self.prog.index.contains_key("__exr_to_owned_clone")
            && let Some(ty) = self.peek(recv)
            && self.prog.ref_own_method(ty, method).is_none()
            && match self.strip_refs(ty) {
                Ty::Struct(sid) => self.prog.self_method(sid, method).is_none() && self.prog.self_default_method(sid, method).is_none(),
                target => self.prog.prim_self_method(target, method).is_none(),
            }
        {
            // (a type parameter's stand-in, or a reference to one, only by the parameter's own `Clone` / `Copy`
            // bound: the receiver's guessed type of `p.as_ref()` with `p: impl AsRef<Path>` is the parameter itself,
            // whose stand-in claims every trait, and a reference to it is Clone)
            let ph_clone = |s: u32| {
                self.prog.placeholder_of(s).is_some_and(|(id, k)| {
                    self.prog.sigs[id as usize].generics.get(k as usize).is_some_and(|g| {
                        g.1.iter().any(|b| matches!(b.split('<').next().unwrap_or(b).trim().rsplit("::").next(), Some("Clone" | "Copy")))
                    })
                })
            };
            let target = match ty {
                Ty::Ref(_, inner) => *inner,
                t => t,
            };
            let arg = match target {
                Ty::Struct(s) if self.prog.is_placeholder(s) => {
                    ph_clone(s).then(|| if target == ty { Expr::Ref(false, Box::new(recv.clone())) } else { recv.clone() })
                }
                _ => match ty {
                    Ty::Ref(_, inner) if self.prog.implements(*inner, "Clone") => Some(recv.clone()),
                    _ if self.prog.implements(ty, "Clone") => Some(Expr::Ref(false, Box::new(recv.clone()))),
                    _ => None,
                },
            };
            if let Some(arg) = arg {
                let call = self.keep_expr(Expr::Call(Box::new(path_expr("__exr_to_owned_clone")), vec![arg]));
                return self.expr(call, expected);
            }
        }
        if !prim_own {
            // (the result's tree is the call's, as on the other paths: `x.m()` of an `impl X for u8` with
            // `fn m(&self) -> &u8` borrows x)
            if let Some(r) = self.prim_trait_method(e, expected)? {
                self.rg_took_call(e);
                return Ok(r);
            }
        }
        // (メソッドがなく、Deref の先が構造体でない (`PathBuf` → str): `recv.deref().m(..)` にして str などのメソッドを探す)
        if let Some(Ty::Struct(sid)) = self.peek(recv).map(|t| self.strip_refs(t)) {
            if self.prog.self_method(sid, method).is_none() && self.prog.self_default_method(sid, method).is_none() {
                if let Some(did) = self.prog.method(sid, "deref") {
                    // (or the receiver's instance gives it: `type Target = L::Target` of an `Either<String, &str>`)
                    let d = mcall(paren(recv.clone()), "deref", vec![]);
                    let unsized_target = |t: Option<Ty>| match t {
                        Some(Ty::Ref(_, Ty::Str | Ty::Slice(_))) => true,
                        // Reaching an inherent method through a referenced sequence can use the same rewrite.
                        // Extension methods still need the regular receiver walk to preserve generic bounds.
                        Some(ty @ Ty::Ref(..)) => {
                            let sequence = self.strip_refs(ty);
                            matches!(sequence, Ty::Str | Ty::Slice(_)) && Program::std_inherent(sequence, method)
                        }
                        _ => false,
                    };
                    if unsized_target(Some(self.prog.sigs[did as usize].ret))
                        || self.prog.has_param(self.prog.sigs[did as usize].ret) && unsized_target(self.peek(&d))
                    {
                        let e = Expr::MethodCall(Box::new(d), method.to_string(), gargs.clone(), margs.clone(), crate::parse::Span::default());
                        return self.expr(&e, expected);
                    }
                }
            }
        }
        // (`15_isize.add(6)` with `use std::ops::Add`: the operator trait's method on a number is the operator, when no
        // trait of the program gives the number that method)
        if margs.len() == 1 && gargs.is_empty() {
            let op = match &method[..] {
                "add" => "+",
                "sub" => "-",
                "mul" => "*",
                "div" => "/",
                "rem" => "%",
                "bitand" => "&",
                "bitor" => "|",
                "bitxor" => "^",
                "shl" => "<<",
                "shr" => ">>",
                _ => "",
            };
            if !op.is_empty() {
                if let Some(t) = self.peek(recv) {
                    if (t.is_int() || t.is_float()) && self.prog.prim_self_method(t, method).is_none() {
                        let b = Expr::Binary(op.to_string(), Box::new(paren((*recv).clone())), Box::new(paren(margs[0].clone())), msp);
                        let b: &Expr = self.keep_expr(b);
                        return self.expr(b, expected);
                    }
                }
            }
        }
        // (`n.bitand_assign(mask)` with `use core::ops::BitAndAssign`, fixedbitset's: `n &= mask`, the same way)
        if margs.len() == 1 && gargs.is_empty() && method.ends_with("_assign") {
            let (op, tr) = match &method[..] {
                "add_assign" => ("+", "AddAssign"),
                "sub_assign" => ("-", "SubAssign"),
                "mul_assign" => ("*", "MulAssign"),
                "div_assign" => ("/", "DivAssign"),
                "rem_assign" => ("%", "RemAssign"),
                "bitand_assign" => ("&", "BitAndAssign"),
                "bitor_assign" => ("|", "BitOrAssign"),
                "bitxor_assign" => ("^", "BitXorAssign"),
                "shl_assign" => ("<<", "ShlAssign"),
                "shr_assign" => (">>", "ShrAssign"),
                _ => ("", ""),
            };
            if self.prog.op_assign_imports & crate::program::op_assign_trait_bit(tr) != 0 {
                let place = match self.peek(recv) {
                    Some(t) if t.is_int() || t.is_float() => Some((t, (*recv).clone())),
                    Some(Ty::Ref(true, t)) if t.is_int() || t.is_float() => Some((*t, Expr::Unary("*".into(), Box::new(paren((*recv).clone())), crate::parse::Span::default()))),
                    _ => None,
                };
                if let Some((t, place)) = place {
                    if self.prog.prim_self_method(t, method).is_none() {
                        let a = Expr::AssignOp(op.to_string(), Box::new(place), Box::new(paren(margs[0].clone())), msp);
                        let a: &Expr = self.keep_expr(a);
                        let Expr::AssignOp(_, left, _, _) = a else { unreachable!() };
                        return self.assign_op(a, left, expected, true);
                    }
                }
            }
        }
        // (`r.into_iter()` with r: `&Vec<T>` / `&HashMap<..>` (a generic fn's `I: IntoIterator`): what `for x in r`
        // does, `r.iter()` (or the collection's `__ref_into_iter`; `r.iter_mut()` of a `&mut` one); `Vec::into_iter`
        // takes the collection by value)
        if method == "into_iter" && margs.is_empty() {
            if let Some(Ty::Ref(mt, Ty::Struct(sid))) = self.peek(recv) {
                let sid = *sid;
                let by_value = self.prog.method(sid, "into_iter").is_some_and(|id| !matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(..))));
                // (the `&mut` one only of the prelude's collections: a program's Copy type with `into_iter(self)` beside
                // `iter_mut(&mut self)` has no `impl IntoIterator for &mut S`, and `(&mut s).into_iter()` is its own
                // into_iter of a copy, by the method lookup below)
                let prelude = self.prog.struct_item.get(self.prog.base_of(sid) as usize).is_some_and(|&i| i >= self.prog.prelude_from);
                if by_value && (!mt || prelude) {
                    // (`&mut Vec<T>`: its iter_mut, as std's `impl IntoIterator for &mut Vec<T>`)
                    let m = if mt {
                        "iter_mut"
                    } else if self.prog.method(sid, "__ref_into_iter").is_some() {
                        "__ref_into_iter"
                    } else {
                        "iter"
                    };
                    if self.prog.method(sid, m).is_some() {
                        let ne: &Expr = self.keep_expr(mcall(Expr::Paren(Box::new(recv.clone())), m, vec![]));
                        return self.expr(ne, expected);
                    }
                    // (a Copy one is copied out, by the method lookup below: `array.into_iter()` with `ref array` of a
                    // `LazyArray16<'a, StringId>` (ttf-parser's cff charset.rs))
                    if !mt && !self.prog.implements(Ty::Struct(sid), "Copy") {
                        return err(SP, "cannot move out of a shared reference (E0507): `into_iter` takes the collection by value");
                    }
                }
            }
        }
        // (`it.into_iter()` with `it` an iterator with no into_iter of its own (`(0..3).into_iter()`, a Map ..): std's
        // `impl<I: Iterator> IntoIterator for I`, the iterator itself. And of `&mut I` (a generic fn's `I:
        // IntoIterator` given `&mut counter`): `&mut I` is the iterator, so the reference itself, and what the callee
        // advances is the caller's iterator, not a copy of it)
        if method == "into_iter" && margs.is_empty() {
            let it = match self.peek(recv) {
                Some(Ty::Struct(sid) | Ty::Ref(true, &Ty::Struct(sid))) => Some(sid),
                _ => None,
            };
            if let Some(sid) = it {
                if self.prog.method(sid, "into_iter").is_none() && self.prog.method(sid, "next").is_some() {
                    return self.expr(recv, expected);
                }
            }
        }
        // (`f.m()` with f a fn pointer and `impl Tr for fn(..)`: the `__fnptr` method whose self type is f's)
        // (or a raw pointer, including through references)
        // (or with f a `&[T; N]` / `&[T]` and `impl<T> Tr for &[T; N]`: the method of that impl)
        let ref_seq = |t: Ty| matches!(t, Ty::Ref(_, Ty::Array(..) | Ty::Slice(_)) | Ty::Array(..));
        if let Some(recv_ty) = local_ty.filter(|&t| ref_seq(t)).or_else(|| self.peek(recv)).filter(|&t| {
            matches!(self.strip_refs(t), Ty::Fn(_) | Ty::Ptr(..)) || ref_seq(t)
        }) {
            let ft = match self.strip_refs(recv_ty) {
                t @ (Ty::Fn(_) | Ty::Ptr(..)) => t,
                _ => recv_ty,
            };
            let id = self.prog.prim_method(ft, method).filter(|&id| match ft {
                Ty::Ref(..) if ref_seq(ft) => matches!(self.prog.sigs[id as usize].self_ty, Some(Ty::Ref(..))),
                // (a by-value impl for arrays: `impl<T> Tr for [T; 3]`, whose method takes self)
                Ty::Array(..) => {
                    let sig = &self.prog.sigs[id as usize];
                    matches!(sig.self_ty, Some(Ty::Array(..))) && sig.has_self
                        && !matches!(sig.impl_trait.as_deref(), Some("Index" | "IndexMut"))
                }
                _ => true,
            });
            if let Some(id) = id {
                // (a fn item (`main.do_stuff()`) is not a fn pointer: a method of an impl for a fn pointer type, or of its
                // trait, is not its, nor one whose where clause asks a trait only such impls give (rustc's E0599, E0277))
                if matches!(ft, Ty::Fn(_)) && self.fn_item(strip_paren(recv)).is_some() {
                    self.fn_item_method_error(id, ft, method)?;
                }
                if matches!(ft, Ty::Fn(_)) || matches!(ft, Ty::Ptr(..)) && recv_ty != ft {
                    let mut value = recv.clone();
                    let mut ty = recv_ty;
                    while let Ty::Ref(_, i) = ty {
                        value = Expr::Unary("*".into(), Box::new(value), msp);
                        ty = *i;
                    }
                    if let Some(Ty::Ref(m, _)) = self.prog.sigs[id as usize].params.first() {
                        value = Expr::Ref(*m, Box::new(value));
                        ty = Ty::Ref(*m, intern(ft));
                    }
                    let receiver = self.keep_expr(value);
                    self.check_unsafe_call(id, msp.start)?;
                    let (v, t) = self.expr(receiver, Some(ty))?;
                    let Some(v) = v else { return Ok((None, Ty::Never)); };
                    let args: Vec<&Expr> = margs.iter().collect();
                    return self.call_fn(id, Some((v, t)), &args, tf, expected, msp.at);
                }
                let (v, t) = self.expr(recv, Some(ft))?;
                let v = v.ok_or("internal: fn pointer without a value")?;
                let (rv, rt) = match self.prog.sigs[id as usize].params.first() {
                    // (`&self` of the receiver's type; `self` of an impl for `&[T; 3]` is the reference itself)
                    // (or of a trait's default method, its Self a parameter: fnptr_default)
                    Some(Ty::Ref(m, pi)) if std::mem::discriminant(*pi) == std::mem::discriminant(&ft) || (matches!(pi, Ty::Param(0)) && self.prog.sigs[id as usize].self_ty.is_none()) => {
                        let tmp = self.temp(t);
                        self.b.ins().store(mf(), v, tmp, 0);
                        (tmp, Ty::Ref(*m, intern(t)))
                    }
                    _ => (v, t),
                };
                let args: Vec<&Expr> = margs.iter().collect();
                return self.call_fn(id, Some((rv, rt)), &args, None, expected, SP);
            }
            // An array method taking `self` is also a candidate after
            // dereferencing &array. Lower the dereference so the usual move
            // check still rejects consuming a borrowed non-Copy array.
            if let Ty::Ref(_, array @ Ty::Array(..)) = ft
                && !prim_own && !Program::std_inherent(*array, method)
                && let Some(id) = self.prog.prim_method(*array, method)
                && let sig = &self.prog.sigs[id as usize]
                && sig.has_self
                && let Some(&receiver @ Ty::Array(..)) = sig.params.first()
                && self.prog.match_ty_exact(receiver, *array, &mut vec![None; sig.generics.len()])
            {
                let value = Expr::Unary("*".into(), Box::new(paren(recv.clone())), msp);
                let call = Expr::MethodCall(Box::new(paren(value)), method.to_string(), gargs.clone(), margs.clone(), msp);
                let call = self.keep_expr(call);
                return self.expr(call, expected);
            }
        }
        // (`(*p).m()` with p: `&dyn Tr` / `*const dyn Tr`: the vtable call on the fat pointer itself)
        if let Expr::Unary(op, inner, sp) = strip_paren(recv) {
            if op == "*" {
                if let Some(t @ (Ty::Ref(_, Ty::Dyn(tr)) | Ty::Ptr(_, Ty::Dyn(tr)))) = self.peek(inner) {
                    if matches!(t, Ty::Ptr(..)) && self.unsafe_ok == 0 && sp.start.line != 0 {
                        return err(sp.start, "dereference of raw pointer is unsafe and requires unsafe block (E0133)");
                    }
                    let recv_mark = (self.bk.frames.len(), self.bk.frames.last().map_or(0, |frame| frame.len()));
                    if let (Some(v), vt) = self.expr(inner, None)? {
                        // (a copy of the pair: an argument that reassigns the pointer must not change the receiver)
                        let tmp = self.temp(vt);
                        self.copy(tmp, v, vt);
                        return self.dyn_method_call_on(tmp, tr, e, Some(vt), None, expected, Some(recv_mark));
                    }
                }
            }
        }
        let mut recv_temp = None;
        // (the hidden local that holds a temporary receiver's loans for its drop (bk_drop_temp): a `self` by value
        // takes it, so its loans end at the call, `D(&x).consume()`)
        let mut recv_holder: Option<u32> = None;
        let mut recv_borrows = vec![];
        // (whether the receiver was reached through a reference: a `self` by value there moves out of it)
        let mut through_ref = false;
        // (a Box value that is not a place: `Box::new(s).m()`, for `self: Box<Self>`)
        let mut recv_box: Option<(Value, Ty)> = None;
        // (the reference the struct is reached through last, for self_method_at: None by value, a Box or a deref; a
        // reference value that is not a place (`(&mut s).f()`) is taken off here already)
        let mut wrap: Option<bool> = None;
        // (whether a `&` was among the references taken off: `r.count()` with `r: &&mut I` cannot take the inner `&mut`)
        let mut shared_layer = false;
        // A bare unit variant such as None is a temporary receiver.
        let recv_is_place = is_place_expr(recv)
            && !matches!(strip_paren(recv), Expr::Path(None, p) if self.is_variant_path(p));
        // Calling an inherent mutable method on an explicit dereference borrows
        // the target through DerefMut, before the arguments are evaluated.
        if !self.prog.deref_mut_of.is_empty()
            && recv_is_place && self.explicit_trait.is_none()
            && matches!(strip_paren(recv), Expr::Unary(op, x, _) if op == "*"
                && matches!(self.peek(x), Some(Ty::Struct(s)) if self.prog.deref_mut_of.contains(&self.prog.base_of(s))))
            && let Some(target @ Ty::Struct(s)) = self.peek(recv)
            && let Some(id) = self.prog.self_method_of(s, method)
        {
            let sig = &self.prog.sigs[id as usize];
            if sig.impl_trait.is_none() && sig.trait_of.is_none() && matches!(sig.params.first(), Some(Ty::Ref(true, _)))
                && !self.prog.overloads.contains_key(&self.prog.names[id as usize])
            {
                let deref = Box::new(strip_paren(recv).clone());
                self.lets.insert(&*deref as *const Expr as usize, target);
                if !self.bk.direct.is_empty() {
                    borrowck::copy_marks(strip_paren(recv), &deref, &mut self.bk.direct, 0);
                }
                let receiver = Box::new(paren(Expr::Ref(true, deref)));
                let ne = self.keep_expr(Expr::MethodCall(receiver, method.to_string(), gargs.clone(), margs.clone(), msp));
                return self.expr(ne, expected);
            }
        }
        // (where the receiver's sources start in the frame: recv_apart takes them out)
        let recv_mark = (self.bk.frames.len(), self.bk.frames.last().map_or(0, |f| f.len()));
        let mut p = if recv_is_place {
            self.place(recv)?
        } else {
            // (a temporary receiver whose drop may use what it borrows (`D(&*v).iter()` with `impl Drop for D`): it
            // holds its loans until the end of the statement, as a field's base does (struct_base))
            let watch = self.bk_on() && self.bk.level >= 2 && self.user_code;
            if watch {
                self.bk_frame();
            }
            let hint = self.uninit_receiver_hint(recv, method, expected).or_else(|| {
                if method == "map_err" && self.explicit_trait.is_none() && gargs.is_empty() && margs.len() == 1 {
                    return self.result_map_err_receiver_hint(recv, expected);
                }
                if !matches!(method, "unwrap" | "unwrap_unchecked" | "unwrap_or" | "unwrap_or_else") {
                    return None;
                }
                let ty @ Ty::Struct(id) = self.peek(recv)? else { return None };
                (matches!(self.std_struct_name(id), "Option" | "Result") && !self.prog.has_param(ty)
                    && !has_hole(self.prog, ty)).then_some(ty)
            });
            let map_hint = if self.explicit_trait.is_none() && gargs.is_empty() {
                match (method, margs.as_slice()) {
                    ("as_ref", []) => self.option_as_ref_receiver_hint(recv, expected),
                    ("unwrap_or", [fallback]) => self.option_unwrap_or_map_hint(recv, fallback),
                    _ => None,
                }
            } else {
                None
            };
            let r = if let Some(target) = map_hint {
                let previous = self.option_map_hint.replace((strip_paren(recv) as *const Expr as usize, target));
                let result = self.expr(recv, hint);
                self.option_map_hint = previous;
                result
            } else {
                self.expr(recv, hint)
            };
            let srcs = if watch { self.bk_frame_end() } else { vec![] };
            let r = r?;
            if !srcs.is_empty() && self.dropck(r.1, 0) {
                recv_holder = Some(self.bk_drop_temp(r.1, srcs));
            } else if matches!(r.1, Ty::Ref(false, _)) && matches!(tail_only(strip_paren(recv)), Expr::Ref(false, _)) {
                recv_borrows = srcs.into_iter().filter(|s| matches!(s, borrowck::Src::Loan(_))).collect();
            }
            // 一時値の受け手は文の終わりまで所有する (値で受けるメソッドならムーブ)
            if let (Some(v), t) = r {
                if t != Ty::Never {
                    recv_temp = self.own_temp(v, t);
                }
            }
            match r {
                (_, Ty::Never) => return Ok((None, Ty::Never)),
                (Some(a), t) if t.is_agg() && !(matches!(t, Ty::Ptr(..)) && method == "cast") => Place::Mem(a, 0, t),
                (Some(v), t @ (Ty::Ref(_, i) | Ty::Box(i))) => {
                    through_ref |= matches!(t, Ty::Ref(..));
                    if matches!(t, Ty::Box(_)) {
                        recv_box = Some((v, t));
                    }
                    if let Ty::Ref(m, _) = t {
                        wrap = Some(m);
                        shared_layer |= !m;
                    }
                    Place::Mem(v, 0, *i)
                }
                // (a vector value whose type inference left open (`eq1.and(eq2).movemask()`, `and` of two traits): bound to
                // a local of its type, and the method called on that, as on any vector local (its receiver's borrow and
                // regions checked as theirs: a `&self` result does not outlive the statement)
                // (and a raw pointer's, `L::LUT.as_ptr().cast()` of an associated const of a type parameter: its builtin
                // methods (#256))
                // (and a fn item's or pointer's, `Parser::parse_str(Num::parse, s)` of syn's `impl<F: FnOnce(ParseStream)
                // -> Result<T>> Parser for F`: the method its type has, through the local)
                (Some(v), t @ (Ty::Vec(_) | Ty::Ptr(..) | Ty::Fn(_))) => {
                    // (the temporary's loan, as prim_trait_method records it: a `&self` result does not outlive it)
                    if let Some(id) = self.prog.prim_self_method(t, method) {
                        if let (Some(Ty::Ref(m, _)), true) = (self.prog.sigs[id as usize].params.first().copied(), self.bk_on()) {
                            if self.bk_ret_from(id, 0) {
                                self.bk_temp_borrow(recv, m, t);
                            }
                        }
                    }
                    let n = "__exr_vrecv".to_string();
                    self.scopes.push(vec![]);
                    self.bind(n.clone(), t, Some(v));
                    let ne: &Expr = self.keep_expr(Expr::MethodCall(Box::new(path_expr(&n)), method.to_string(), gargs.clone(), margs.clone(), msp));
                    // (a pointer's `cast()` with no turbofish is to what the type inference gave the call, or to what is
                    // expected of it, `_mm_loadu_si128(p.cast())`)
                    if let Ty::Ptr(..) = t {
                        if let Some(rt) = self.lets.get(&(e as *const Expr as usize)).copied().filter(|x| matches!(x, Ty::Ptr(..))).or(expected.filter(|x| matches!(x, Ty::Ptr(..)))) {
                            self.lets.insert(ne as *const Expr as usize, rt);
                        }
                    }
                    let r = self.expr(ne, expected);
                    self.scopes.pop();
                    return r;
                }
                (_, t) => {
                    return err(SP, format!("no method `{}` on type `{}`", method, self.prog.tn(t)));
                }
            }
        };
        // A method of Box<T> taking its pin uses the original Pin<&mut Box<T>>.
        // Dereferencing through the box would expose T without a pin.
        let forced = self.explicit_trait.as_ref().filter(|(member, _)| member == method).map(|(_, trait_name)| trait_name);
        if let Some(tr) = forced
            && let Some(error) = self.rigid_trait_receiver_error(p.ty(), tr)
        {
            return err(msp.at, error);
        }
        if let Place::Mem(address, offset, receiver @ Ty::Struct(pin)) = p
            && let Some((mutable, boxed @ Ty::Box(_))) = self.prog.pinned_reference(receiver)
            // A by-value inherent method is at the same receiver candidate and takes precedence.
            && (forced.is_some() || self.prog.self_method_of(pin, method).is_none_or(|id| {
                let inherent = &self.prog.sigs[id as usize];
                inherent.impl_trait.is_some() || !matches!(inherent.params.first(), Some(Ty::Struct(_))) || !self.self_fits(id, receiver)
            }))
        {
            let key = format!("Box::{method}");
            let first = self.prog.index.get(&key).copied();
            let visible = self.traits_in_scope();
            let owner_trait = self.prog.sigs[self.root as usize].impl_trait.as_deref().map(|name| name.split('<').next().unwrap_or(name));
            let candidates = first.into_iter().chain(self.prog.overloads.get(&key).into_iter().flatten().copied().filter(|&id| Some(id) != first))
                .filter(|&id| {
                    let signature = &self.prog.sigs[id as usize];
                    let implemented = signature.impl_trait.as_deref().map(|name| name.split('<').next().unwrap_or(name));
                    let in_scope = forced.map_or_else(
                        || implemented.is_none_or(|tr| owner_trait == Some(tr) || visible.is_none_or(|traits| traits.iter().any(|name| name == tr))),
                        |name| implemented == Some(name.as_str()),
                    );
                    signature.has_self && self.self_fits(id, boxed) && self.prog.impl_bounds_hold(id, boxed)
                        && in_scope
                        && signature.params.first().and_then(|&ty| self.prog.pinned_reference(ty))
                            .is_some_and(|(by_mut, target)| by_mut == mutable && matches!(target, Ty::Box(_)))
                }).collect::<Vec<_>>();
            let selected = match candidates.as_slice() {
                [id] => Some(*id),
                _ => {
                    let mut proven = candidates.into_iter().filter(|&id| {
                        let signature = &self.prog.sigs[id as usize];
                        let mut solution = vec![None; signature.generics.len()];
                        if !signature.self_ty.is_some_and(|ty| self.prog.match_ty_exact(ty, boxed, &mut solution)) {
                            return false;
                        }
                        let Some(types) = solution.into_iter().collect::<Option<Vec<_>>>() else { return false };
                        let names: Vec<_> = signature.generics.iter().map(|(name, _)| name.as_str()).collect();
                        signature.generics.iter().zip(&types).all(|((_, bounds), &ty)| {
                            bounds.iter().all(|bound| self.prog.tdb.holds_in(self.prog, ty, bound, &names, &types) == crate::traits::Ans::Yes)
                        })
                    });
                    let first = proven.next();
                    first.filter(|_| proven.next().is_none())
                }
            };
            if let Some(id) = selected {
                self.check_unsafe_call(id, msp.start)?;
                // An argument may immediately reinitialize the place that supplied this pin.
                let source = self.addr_plus(address, offset);
                let value = self.temp(receiver);
                self.copy(value, source, receiver);
                if recv_is_place && mutable {
                    self.drop_move_check(recv)?;
                    self.mark_moved(recv);
                    self.bk_acc(recv, borrowck::Acc::Move);
                }
                let args = margs.iter().collect::<Vec<_>>();
                let apart = self.recv_apart_begin(id, receiver, recv_mark, false, None);
                let result = self.call_fn(id, Some((value, receiver)), &args, tf, expected, SP);
                if let Some(temporaries) = apart {
                    self.bk_call_temps_end(temporaries);
                }
                return result;
            }
        }
        if let Place::Mem(address, offset, receiver @ Ty::Struct(sid)) = p
            && let Some((mutable, Ty::Dyn(object))) = self.prog.pinned_reference(receiver)
            && self.prog.method(sid, method).is_none_or(|id| self.prog.sigs[id as usize].impl_trait.is_some())
        {
            let (principal, _) = self.dyn_trait_args(object);
            let matching = self.prog.dyn_methods(&principal).into_iter().find(|&id| {
                let declaration = &self.prog.sigs[id as usize];
                declaration.has_self && self.prog.names[id as usize].rsplit("::").next() == Some(method)
                    && declaration.params.first().and_then(|&ty| self.prog.pinned_reference(ty)) == Some((mutable, Ty::Param(0)))
            });
            if let Some(id) = matching {
                self.check_unsafe_call(id, msp.start)?;
                if recv_is_place && mutable {
                    self.drop_move_check(recv)?;
                }
                // Keep the evaluated pointer and vtable together across argument evaluation.
                let source = self.addr_plus(address, offset);
                let fat = self.temp(receiver);
                self.copy(fat, source, receiver);
                return self.dyn_method_call_on(fat, object, e, Some(receiver), recv_temp, expected, Some(recv_mark));
            }
        }
        if let Place::Mem(address, offset, receiver @ Ty::Struct(sid)) = p
            && let Some((base, Ty::Dyn(object))) = self.prog.rc_receiver(receiver)
            && self.prog.method(sid, method).is_none_or(|id| self.prog.sigs[id as usize].impl_trait.is_some())
        {
            let (principal, _) = self.dyn_trait_args(object);
            let forced = self.explicit_trait.as_ref().filter(|(name, _)| name == method).map(|(_, tr)| tr.as_str());
            let matching = self.prog.dyn_methods(&principal).into_iter().find(|&id| {
                let decl = &self.prog.sigs[id as usize];
                decl.has_self && self.prog.names[id as usize].rsplit("::").next() == Some(method)
                    && forced.is_none_or(|tr| decl.trait_of.as_deref() == Some(tr))
                    && decl.params.first().and_then(|&ty| self.prog.rc_receiver(ty)) == Some((base, Ty::Param(0)))
            });
            if let Some(id) = matching {
                self.check_unsafe_call(id, msp.start)?;
                let fat = self.addr_plus(address, offset);
                return self.dyn_method_call_on(fat, object, e, Some(receiver), recv_temp, expected, Some(recv_mark));
            }
        }
        let name = method.to_string();
        // (the receiver before any deref: a `self: Pin<&mut Self>` method takes the Pin itself)
        let p0 = p;
        // (メソッドがなく `impl Deref` があれば、deref した先で探す: `rc.borrow_mut()`)
        let mut via_deref = false;
        // (the first type reached through whose `Deref` has no `DerefMut` (`Rc`): what follows is shared)
        let mut shared_deref: Option<String> = None;
        let mut derefs = 0;
        // (the receiver's type before the derefs: `(*self).into_abi()` of a `&str` that type inference did not record
        // reaches `str`; `impl Tr for &str`'s `str::__ref_into_abi` is its method)
        let p0_ty = p.ty();
        let expected = expected.or_else(|| {
            let (site, hint) = self.option_map_hint?;
            if site != e as *const Expr as usize || self.explicit_trait.is_some() {
                return None;
            }
            let Ty::Struct(source) = self.strip_refs(p0_ty) else { return None };
            (self.std_struct_name(source) == "Option").then_some(hint)
        });
        // (the receiver's place as evaluated, before the derefs below: a fallback that calls an impl for the reference
        // takes its value from here, not from the receiver evaluated again (`refs[next()]` once))
        let p_recv = p;
        // (or `&Box<str>`'s, `Box::__ref_into_abi` among the impls for references to Boxes: the one whose self type
        // is the receiver's)
        // (and, through a reference to one, a `&self` / `&mut self` method of an impl for a reference to a slice or an
        // array: `self.read(buf)` with `self: &mut &[u8]` in Read's default read_exact, of `impl Read for &[u8]`)
        let ref_impl = |t: Ty| -> Option<String> {
            let Ty::Ref(_, it) = t else { return None };
            let (base, st_of, by_ref_self) = match *it {
                Ty::Box(_) => ("Box".to_string(), t, false),
                Ty::Ref(_, Ty::Slice(_)) => ("__slice".to_string(), *it, true),
                Ty::Ref(_, Ty::Array(..)) => ("__array".to_string(), *it, true),
                it if it.is_int() || it.is_float() || matches!(it, Ty::Bool | Ty::Char | Ty::Str) => (self.prog.tn(it), t, false),
                _ => return None,
            };
            let f = format!("{base}::__ref_{method}");
            let &first = self.prog.index.get(&f)?;
            let fits = |c: u32| {
                let sg = &self.prog.sigs[c as usize];
                (!by_ref_self || (sg.has_self && matches!(sg.params.first(), Some(Ty::Ref(..)))))
                    && sg.self_ty.is_none_or(|st| self.prog.match_ty_exact(st, st_of, &mut vec![None; sg.generics.len()]))
            };
            let c = std::iter::once(first).chain(self.prog.overloads.get(&f).into_iter().flatten().copied()).find(|&c| fits(c))?;
            Some(self.prog.names[c as usize].clone())
        };
        let ref_call = ref_impl(p0_ty).filter(|_| recv_is_place);
        let prog = self.prog;
        let pin_base = match p0_ty {
            Ty::Struct(s) => {
                let base = prog.base_of(s);
                (prog.structs[base as usize].name == "Pin" && prog.struct_item.get(base as usize).is_some_and(|&i| i >= prog.prelude_from)).then_some(base)
            }
            _ => None,
        };
        // (what the pin points at has a method of the name that takes the pin itself, `self: Pin<&mut Self>`: rustc's
        // probe takes it at the receiver's by-value step, before a `&self` / `&mut self` method of the Pin wrapper
        // (autoref), `me.inner.consume(amt)` of an `R: AsyncBufRead` beside AsyncBufReadExt's `consume(&mut self)`
        // through `impl AsyncBufRead for Pin<P>`)
        // (of this instance's impl, not another's of the same name: `S<u8>`'s pinned method is none of `S<u16>`'s. And
        // not where the call names a trait, `Ext::consume(&mut p, 2)`: that trait's method is the one called)
        let explicit = self.explicit_trait.as_ref().is_some_and(|(m, _)| *m == name);
        let pin_target = pin_base.filter(|_| !explicit).and_then(|pin| {
            let Ty::Struct(ps) = p0_ty else { return None };
            let Some(&Ty::Ref(true, inner)) = prog.structs[ps as usize].args.first() else { return None };
            match *inner {
                Ty::Struct(ts) => Some((pin, ts)),
                _ => None,
            }
        });
        let pin_target_method = if let Some((pin, ts)) = pin_target {
            let pinned = |c: u32| {
                let sg = &prog.sigs[c as usize];
                let Some(&receiver @ Ty::Struct(s)) = sg.params.first() else { return false };
                sg.has_self && prog.base_of(s) == pin
                    && prog.match_ty_exact(receiver, p0_ty, &mut vec![None; sg.generics.len()])
                    && self.self_fits(c, Ty::Struct(ts))
            };
            if let Some(id) = self.placeholder_method(ts, &name).filter(|&id| pinned(id)) {
                Some((ts, Ok(id)))
            } else if let Some(id) = prog.method(ts, &name) {
                // (not an inherent method private at the call: a trait's in scope is the call's then, as self_method_at
                // passes over it)
                let hidden_inherent = prog.inherent_method_hidden(ts, &name);
                let accessible = |c: u32| !hidden_inherent || prog.sigs[c as usize].impl_trait.is_some();
                match prog.arbitrary_receiver_method(id, |c| accessible(c) && pinned(c) && prog.impl_bounds_hold(c, Ty::Struct(ts))) {
                    Ok(candidate) => candidate.map(|id| (ts, Ok(id))),
                    Err(()) => Some((ts, Err(()))),
                }
            } else {
                None
            }
        } else {
            None
        };
        // A method with `self: Pin<&mut Self>` needs the original pin of its Self. Merely finding a method
        // on the Pin wrapper does not make `Pin<&mut Pin<P>>` a candidate for `Pin<&mut Vec<u8>>`.
        // (and a receiver that is no Pin takes no `self: Pin<&mut Self>` method: rustc's probe makes no pin of it, so
        // `r.consume(2)` of an `R: AsyncBufRead + Unpin` is AsyncBufReadExt's `consume(&mut self)`, through autoref)
        let pin_self = |t: Ty| matches!(t, Ty::Struct(s) if prog.structs[prog.base_of(s) as usize].name == "Pin"
            && prog.struct_item.get(prog.base_of(s) as usize).is_some_and(|&i| i >= prog.prelude_from));
        let no_pin_self = self.user_code && pin_base.is_none() && !matches!(p0_ty, Ty::Ref(_, i) if pin_self(*i));
        let fits_pin = |id: u32, owner: u32| {
            let sig = &prog.sigs[id as usize];
            let Some(pin) = pin_base else {
                return !(no_pin_self && sig.has_self && sig.params.first().is_some_and(|&t| matches!(t, Ty::Struct(_)) && pin_self(t)));
            };
            match sig.params.first().copied() {
                Some(t @ Ty::Struct(s)) if prog.base_of(s) == pin => {
                    // The original Pin receiver step already checked concrete methods on this pointee.
                    if sig.trait_of.is_none() && pin_target.is_some_and(|(_, target)| target == owner)
                        && pin_target_method != Some((owner, Ok(id)))
                    {
                        return false;
                    }
                    let mut types = vec![None; sig.generics.len()];
                    // A selected default on a concrete owner has that owner as Self.
                    // A declaration reached through a bound can dispatch to a reference impl.
                    if sig.has_body && sig.trait_of.is_some() && !prog.is_placeholder(owner)
                        && let Some(receiver) = types.first_mut()
                    {
                        *receiver = Some(Ty::Struct(owner));
                    }
                    t == p0_ty || prog.match_ty_exact(t, p0_ty, &mut types)
                }
                Some(Ty::Ref(..)) => pin_target_method.is_none(),
                _ => true,
            }
        };
        let rigid = self.env_rigid && self.rg.inst_args.iter().any(|&ty| prog.is_placeholder_ty(ty));
        let mut missing_bound = None;
        let (a, o, sid, id) = loop {
            let (a, o, sid) = loop {
                wrap = match p.ty() {
                    Ty::Ref(m, _) => Some(m),
                    Ty::Struct(_) => wrap,
                    _ => None,
                };
                shared_layer |= matches!(p.ty(), Ty::Ref(false, _));
                p = match p {
                    Place::Mem(a, o, Ty::Struct(sid)) => break (a, o, sid),
                    Place::Mem(a, o, rt @ (Ty::Ref(_, Ty::Dyn(tr)) | Ty::Box(Ty::Dyn(tr)))) => {
                        let mut fat = self.addr_plus(a, o);
                        // (a copy of a reference's pair, as `(*p).m()` takes: an argument that reassigns the reference,
                        // `b.f({ b = c; 1 })`, must not give the call the new object's table)
                        if matches!(rt, Ty::Ref(..)) && !margs.is_empty() {
                            let tmp = self.temp(rt);
                            self.copy(tmp, fat, rt);
                            fat = tmp;
                        }
                        return self.dyn_method_call_on(fat, tr, e, Some(rt), recv_temp, expected, Some(recv_mark));
                    }
                    // (a `dyn Tr` place (the tail of a struct, `x.inner.get()`): its place is its pair)
                    Place::Mem(a, o, t @ Ty::Dyn(tr)) => {
                        let fat = self.addr_plus(a, o);
                        return self.dyn_method_call_on(fat, tr, e, Some(Ty::Ref(true, intern(t))), None, expected, Some(recv_mark));
                    }
                    // (a reference to a struct with an unsized tail: the place of its pair, as struct_base takes it)
                    Place::Mem(a, o, Ty::Ref(_, i) | Ty::Box(i)) if i.is_dst_struct() => {
                        through_ref |= matches!(p.ty(), Ty::Ref(..));
                        Place::Mem(self.addr_plus(a, o), 0, *i)
                    }
                    Place::Var(v, Ty::Ref(_, i) | Ty::Box(i)) if i.is_dst_struct() => {
                        through_ref |= matches!(p.ty(), Ty::Ref(..));
                        Place::Mem(self.b.use_var(v), 0, *i)
                    }
                    Place::Mem(a, o, Ty::Ref(_, i) | Ty::Box(i)) => {
                        through_ref |= matches!(p.ty(), Ty::Ref(..));
                        let ptr = self.b.ins().load(PTR, mf(), a, o);
                        Place::Mem(ptr, 0, *i)
                    }
                    Place::Var(v, Ty::Ref(_, i) | Ty::Box(i)) => {
                        through_ref |= matches!(p.ty(), Ty::Ref(..));
                        let ptr = self.b.use_var(v);
                        Place::Mem(ptr, 0, *i)
                    }
                    p => {
                        // (the reference the receiver's place holds, read once: a thin one (a `&str` is a pair, which the
                        // paths below pass))
                        let recv_ref = |this: &mut Self| match p_recv {
                            Place::Var(v, t @ Ty::Ref(..)) if !t.is_fat() => Some(this.b.use_var(v)),
                            Place::Mem(a, o, t @ Ty::Ref(..)) if !t.is_fat() => Some(this.b.ins().load(PTR, mf(), a, o)),
                            _ => None,
                        };
                        if let Some(f) = &ref_call {
                            let id = self.prog.index.get(f.split('#').next().unwrap_or(f)).copied();
                            let chosen = self.prog.names.iter().position(|n| n == f).map(|i| i as u32);
                            // (an `unsafe fn` of the impl: E0133 at the method call outside `unsafe`, as for the others)
                            if let Some(c) = chosen.or(id) {
                                self.check_unsafe_call(c, msp.start)?;
                                if let Some(v) = recv_ref(self) {
                                    let args: Vec<&Expr> = margs.iter().collect();
                                    return self.call_fn(c, Some((v, p0_ty)), &args, tf, expected, SP);
                                }
                            }
                        }
                        // (a receiver whose reference is not read here: the call written again, for one evaluated again
                        // without effects, `refs[i]`, not `refs[next()]`)
                        if let Some(f) = ref_call.as_ref().filter(|_| self.pure_place(recv)) {
                            let mut args = vec![recv.clone()];
                            args.extend(margs.iter().cloned());
                            let id = self.prog.index.get(f.split('#').next().unwrap_or(f)).copied();
                            let c = self.keep_expr(Expr::Call(Box::new(with_targs(f.split('#').next().unwrap_or(f), gargs, msp.at)), args));
                            // (the overload chosen: the call of its name resolves to it)
                            let chosen = self.prog.names.iter().position(|n| n == f).map(|i| i as u32);
                            if chosen != id {
                                self.keep_overload.set(chosen);
                            }
                            let r = self.expr(c, expected);
                            self.keep_overload.set(None);
                            return r;
                        }
                        // (a blanket impl's `self`-by-value method for the reference as it is, `(*self).into_maybe_abi()`
                        // of a `&Box<str>` with `impl<T: OptionIntoWasmAbi> MaybeIntoWasmAbi for T`)
                        if let Some(&bid) = self.prog.blanket_method(method).as_ref().filter(|_| matches!(p0_ty, Ty::Ref(..)) && recv_is_place) {
                            let bsig = &self.prog.sigs[bid as usize];
                            let by_value = !matches!(bsig.params.first(), Some(Ty::Ref(..)));
                            let bounds = bsig.trait_of.as_deref().or(bsig.impl_trait.as_deref()).and_then(|tr| self.prog.blanket_bounds.get(tr));
                            if by_value && bounds.is_some_and(|bs| blanket_impls_hold(self.prog, p0_ty, bs, &mut vec![], &mut vec![])) {
                                // (an `unsafe fn` of the trait: E0133 outside `unsafe`, as the other blanket calls)
                                self.check_unsafe_call(bid, msp.start)?;
                                let args: Vec<&Expr> = margs.iter().collect();
                                if let Some(v) = recv_ref(self) {
                                    return self.call_fn(bid, Some((v, p0_ty)), &args, tf, expected, SP);
                                }
                                if self.pure_place(recv) {
                                    let (v, t) = self.expr(recv, None)?;
                                    let Some(v) = v else { return Ok((None, Ty::Never)) };
                                    return self.call_fn(bid, Some((v, t)), &args, tf, expected, SP);
                                }
                            }
                        }
                        // (a blanket impl's `&self` method of a number a deref reached, `w.next()` of a `W<u8>` that
                        // derefs to a u8, with `impl<T: ToTokens + ?Sized> Ext for T` and `u8: ToTokens`)
                        if let (Some(&bid), Place::Mem(a, o, pt), true) = (self.prog.blanket_method(method).as_ref(), &p, derefs > 0) {
                            let (a, o, pt) = (*a, *o, *pt);
                            let bsig = &self.prog.sigs[bid as usize];
                            let by_ref = bsig.has_self && matches!(bsig.params.first(), Some(Ty::Ref(false, _)));
                            let bounds = bsig.trait_of.as_deref().or(bsig.impl_trait.as_deref()).and_then(|tr| self.prog.blanket_bounds.get(tr));
                            let prim = pt.is_int() || pt.is_float() || matches!(pt, Ty::Bool | Ty::Char);
                            if by_ref && prim && bounds.is_none_or(|bs| blanket_impls_hold(self.prog, pt, bs, &mut vec![], &mut vec![])) {
                                self.check_unsafe_call(bid, msp.start)?;
                                // (the receiver's shared loan, as through any `Deref`: a result that borrows from self
                                // borrows from it, and an argument that names the receiver (`w.read({ drop(w); })`)
                                // meets it while the arguments are evaluated)
                                let t0 = self.bk.call_temps.len();
                                let mut held = false;
                                if self.bk_on() && recv_is_place {
                                    let flows = self.bk_ret_from(bid, 0);
                                    let ev = self.bk_recv_ev(recv, Ty::Ref(false, intern(p0_ty)), flows);
                                    let hold = match (&ev, borrowck::root_local(recv)) {
                                        (Some(borrowck::Ev::Acc(_, borrowck::Acc::Borrow(ln), _)), Some(n)) if margs.iter().any(|a| borrowck::mentions(a, n)) => Some(*ln),
                                        _ => None,
                                    };
                                    self.bk_push(ev);
                                    if let Some(ln) = hold {
                                        self.bk_call_temp(&[borrowck::Src::Loan(ln)], true);
                                        held = true;
                                    }
                                } else if self.bk_on() && !matches!(p0_ty, Ty::Ref(..)) && self.bk_ret_from(bid, 0) {
                                    // (a temporary receiver (`W(Box::new(1)).loan()`): freed at the end of the statement,
                                    // E0716 where the result is used after, as the ordinary call's)
                                    self.bk_temp_borrow(recv, false, p0_ty);
                                }
                                let args: Vec<&Expr> = margs.iter().collect();
                                let v = self.addr_plus(a, o);
                                let r = self.call_fn(bid, Some((v, Ty::Ref(false, intern(pt)))), &args, tf, expected, SP);
                                if held {
                                    self.bk_call_temps_end(t0);
                                }
                                return r;
                            }
                        }
                        // (a trait's default method of a reference to a slice or an array whose impl for that reference
                        // has the trait's other fns: `r.read_exact(..)` with `R = &[u8]` of `impl Read for &[u8]`,
                        // which writes only read)
                        if let Ty::Ref(_, Ty::Slice(_) | Ty::Array(..)) = p0_ty {
                            let mut candidates = self.prog.traits.iter().filter_map(|(tr, ds)| {
                                let d = ds.iter().copied().find(|&d| self.prog.sigs[d as usize].has_body
                                    && self.prog.names[d as usize].rsplit("::").next() == Some(method))?;
                                // The trait solver tracks user impls. Prelude reference impls are
                                // recorded with their self type in the reference impl table.
                                let applies = if self.prog.tdb.user.contains(tr) {
                                    self.prog.tdb.select(self.prog, p0_ty, tr, None).is_some()
                                } else { self.prog.ref_impl_pat_holds(p0_ty, tr) };
                                applies.then_some(d)
                            });
                            if let Some(d) = candidates.next() {
                                if candidates.next().is_some() {
                                    return err(msp.at, format!("multiple applicable items in scope for `{method}` (E0034)"));
                                }
                                self.check_unsafe_call(d, msp.start)?;
                                let args: Vec<&Expr> = margs.iter().collect();
                                // (Self is the reference: a `&mut self` / `&self` method takes a reference to the place
                                // that holds it, `&mut r`)
                                let by_ref = match self.prog.sigs[d as usize].params.first() {
                                    Some(Ty::Ref(m, _)) => Some(*m),
                                    _ => None,
                                };
                                if recv_is_place {
                                    let (v, t) = if let Some(m) = by_ref {
                                        if m { self.forget_variant(recv); }
                                        self.borrow_resolved_place(recv, p_recv, m, None)?
                                    } else {
                                        self.bk_acc(recv, if matches!(p0_ty, Ty::Ref(true, _)) { borrowck::Acc::Move } else { borrowck::Acc::Read });
                                        let (v, t) = self.read(p_recv);
                                        if let Some(v) = v && t.is_agg() {
                                            let copy = self.temp(t);
                                            self.copy(copy, v, t);
                                            (Some(copy), t)
                                        } else { (v, t) }
                                    };
                                    let Some(v) = v else { return Ok((None, Ty::Never)) };
                                    return self.call_fn(d, Some((v, t)), &args, tf, expected, SP);
                                }
                            }
                        }
                        // (`Index::index` of an array or a slice called as a method, `self.0.index(i)` of tokio's
                        // mpsc `Values`: `&self.0[i]`, std's impl for `[T]` the array unsizes to)
                        let mut elem = p.ty();
                        while let Ty::Ref(_, i) = elem {
                            elem = *i;
                        }
                        // (only an index by an integer or a range: not one of a type parameter,
                        // `Index::index(self.0.as_slice(), index)` with `[T]: Index<I>`)
                        let integer_or_range = |this: &Self, a: &Expr| {
                            matches!(strip_paren(a), Expr::Range(..))
                                || this.peek(a).is_some_and(|t| {
                                    t.is_int() || matches!(t, Ty::Struct(s) if this.std_struct_name(s).starts_with("Range"))
                                })
                        };
                        // (and only of a receiver that is a place without side effects: the index expression lowers the
                        // receiver again, `mk().index(1)` would run `mk` twice)
                        if matches!(method, "index" | "index_mut") && margs.len() == 1 && gargs.is_empty()
                            && matches!(elem, Ty::Array(..) | Ty::Slice(_))
                            && self.pure_place(recv)
                            && integer_or_range(self, &margs[0])
                        {
                            let ix = Expr::Index(Box::new(recv.clone()), Box::new(margs[0].clone()), msp);
                            let r: &Expr = self.keep_expr(Expr::Ref(method == "index_mut", Box::new(ix)));
                            return self.expr(r, expected);
                        }
                        let t = self.prog.tn(p.ty());
                        return err(SP, format!("no method `{}` on type `{t}`", method));
                    }
                }
            };
            // (a type parameter's placeholder: the method its bounds' traits declare, called with the trait's signature
            // (its instance is not compiled: zustc check's last round follows closures only))
            if let Some(id) = self.placeholder_method(sid, &name) {
                break (a, o, sid, id);
            }
            if let Some((target, method)) = pin_target_method && sid == target {
                match method {
                    Ok(id) => break (a, o, sid, id),
                    Err(()) => return err(SP, format!("multiple applicable items in scope for `{name}` (E0034)")),
                }
            }
            // (`C::baz(&w)` of a trait of the program's: its default when the impl of C does not override it, not an
            // inherent `baz` or another trait's)
            // (and its impl's method when it has one, chosen here: the receiver is then taken as that method takes it,
            // `(&q).qux()` of ByRef's `qux(&self)` beside ByValue's `qux(self)`)
            if let Some((_, tr)) = self.explicit_trait.as_ref().filter(|(m, _)| *m == name) {
                // (`Display::fmt(self, f)` in the type's Debug: its Display / Debug methods are `S::<Display>::fmt`)
                // (of a generic type's instance, the generic impl's: `VecDeque<i32>`'s is `VecDeque::<Debug>::fmt`)
                if matches!(tr.as_str(), "Display" | "Debug") {
                    let own = format!("{}::<{tr}>::{name}", self.prog.structs[sid as usize].name);
                    let generic = format!("{}::<{tr}>::{name}", self.prog.structs[self.prog.base_of(sid) as usize].name);
                    if let Some(&id) = self.prog.index.get(&own).or_else(|| self.prog.index.get(&generic)) {
                        break (a, o, sid, id);
                    }
                }
                let key = format!("{}::{name}", self.prog.structs[self.prog.base_of(sid) as usize].name);
                let user = |d: u32| self.prog.item_of.get(d as usize).copied().flatten().is_some_and(|x| x < self.prog.prelude_from);
                match self.trait_candidate_where(&key, tr, |i| fits_pin(i, sid) && self.self_fits(i, Ty::Struct(sid))) {
                    Some(c) if user(c) && self.prog.sigs[c as usize].has_self => break (a, o, sid, c),
                    Some(_) => {}
                    None => {
                        if let Some(d) = self.trait_default(tr, &name, Ty::Struct(sid)).filter(|&d| user(d) && fits_pin(d, sid)) {
                            break (a, o, sid, d);
                        }
                    }
                }
            }
            // (a method with `self`: an associated function of the name is none, `v.get(i)` beside `impl Wire for Vec<T>
            // { fn get(r: &[u8]) -> Self }` is the inherent `get` (self_method))
            // (not a blanket impl's whose bounds do not hold of a type that derefs: rustc's probe goes on to what it
            // derefs to, `self.inner.clone_box()` of a `Box<NoDrop<dyn IterTrait>>` beside `impl<I: Clone + ..>
            // IterTrait for I` is the object's (syn's punctuated.rs))
            // (of impls for several instances, `impl AW for C<u8>` and `impl AW for C<u16>`, the one whose `self: Pin<&mut
            //  Self>` is this pin's: the lookup gives the first of them (tokio's AsyncWrite for the io::Cursor kinds))
            let own = self.prog.self_method_at(sid, &name, wrap).and_then(|id| {
                let id = if self.user_code && !explicit && msp.at.line != 0 && prog.has_scoped_io_method(&name) {
                    let (line, column) = self.origin.diagnostic_pos(msp.at);
                    let position = prog.trait_import_position(line, column.saturating_sub(1));
                    prog.scoped_io_blanket_method(sid, &name, id, position).unwrap_or(id)
                } else {
                    id
                };
                if fits_pin(id, sid) {
                    return Some(id);
                }
                self.prog.overloads.get(&self.prog.names[id as usize]).into_iter().flatten().copied().find(|&c| fits_pin(c, sid))
            });
            // (an override in a trait impl for another instance is not this receiver's: the trait's default, when this
            // instance's impl of the trait does not override it (`impl Schedule for Arc<current_thread::Handle>` without
            // `yield_now`, beside multi_thread's `impl Schedule for Arc<Handle>` with one: tokio's `Harness::poll`, #743))
            let own = match own {
                Some(id) if self.trait_impl_of_other_instance(id, sid, expected) => {
                    // (the default of the override's trait, which this instance implements (the solver's answer, with
                    // the impl's bounds): not of an impl whose bounds fail, `Stream::size_hint` of `impl<P: DerefMut>
                    // Stream for Pin<P>` on a `Pin<&dyn Body>`, which goes on to what the pin derefs to)
                    let tr = self.prog.sigs[id as usize].impl_trait.clone();
                    self.prog.impl_default_method(sid, &name).filter(|&d| {
                        let dt = self.prog.sigs[d as usize].trait_of.as_deref();
                        fits_pin(d, sid) && dt.is_some() && dt == tr.as_deref()
                            && dt.is_some_and(|t| {
                                let t = t.split('<').next().unwrap_or(t).trim();
                                self.prog.tdb.user.contains(t) && self.prog.tdb.select(self.prog, Ty::Struct(sid), t, None).is_some()
                            })
                    }).or(Some(id))
                }
                own => own,
            };
            let receiver = Ty::Struct(sid);
            let check_bound = rigid && prog.holds_placeholder(receiver, 0);
            let mut allowed = |id: u32| {
                if !check_bound {
                    return true;
                }
                let sig = &prog.sigs[id as usize];
                let tr = sig.trait_of.as_deref().or(sig.impl_trait.as_deref());
                if let Some(tr) = tr && prog.tdb.user.contains(tr) && !prog.targ_traits.contains(tr)
                    && prog.tdb.excludes_rigid(prog, receiver, tr)
                {
                    missing_bound.get_or_insert((receiver, tr));
                    return false;
                }
                true
            };
            let found = if check_bound {
                own.filter(|&id| allowed(id)).or_else(|| {
                    prog.self_default_method_matching(sid, &name, |id| fits_pin(id, sid) && allowed(id))
                })
            } else {
                own.or_else(|| prog.self_default_method(sid, &name).filter(|&id| fits_pin(id, sid)))
            };
            // (not a method of a trait of the program's that the call's module surely does not have in scope, where no
            // inherent method of the name is: rustc's probe passes over it (E0599, coherence_inherent). Not of a
            // placeholder, whose bounds' methods are in scope wherever they are written)
            // (another trait's method of the name that the module has in scope, then: `s.foo()` where `a::A` and `b::B`
            // both give S a `foo` and only B is imported is B's, whichever impl the lookup took first. Kept for the
            // call, whose pick_overload would take the first of the impls' group again)
            let found = match found {
                Some(id) if !explicit && self.user_code && (!prog.own_src.is_empty() || prog.expanded_struct_trait_source.is_some())
                    && self.struct_trait_out_of_scope(id, sid, &name) => {
                    let visible = |c: u32| {
                        c != id && fits_pin(c, sid) && self.self_fits(c, receiver)
                            && !self.struct_trait_out_of_scope(c, sid, &name)
                    };
                    let key = format!("{}::{name}", prog.structs[prog.base_of(sid) as usize].name);
                    let other = prog.overloads.get(&key).into_iter().flatten().copied()
                        .find(|&c| prog.sigs[c as usize].has_self && prog.sigs[c as usize].impl_trait.is_some() && visible(c))
                        .or_else(|| (!check_bound).then(|| prog.self_default_method_matching(sid, &name, visible)).flatten());
                    if let Some(c) = other {
                        self.keep_overload.set(Some(c));
                    }
                    other
                }
                found => found,
            };
            let found = found.filter(|&id| {
                if self.prog.blanket_method(&name).as_ref() != Some(&id) || self.prog.method(sid, "deref").is_none() {
                    return true;
                }
                let bsig = &self.prog.sigs[id as usize];
                let bounds = bsig.trait_of.as_deref().or(bsig.impl_trait.as_deref()).and_then(|tr| self.prog.blanket_bounds.get(tr));
                bounds.is_none_or(|bs| blanket_impls_hold(self.prog, Ty::Struct(sid), bs, &mut vec![], &mut vec![]))
            });
            // (a trait's method implemented for another instance of a type that derefs, `impl Automaton for
            // Arc<dyn AcAutomaton>` on an `Arc<Patterns>`: none of this receiver's, as rustc's probe; it goes on to what
            // the type derefs to (aho-corasick's `self.patterns.match_kind()`))
            let found = found.filter(|&id| !self.trait_impl_of_other_instance(id, sid, expected))
                .map(|id| prog.inherent_overload_for(id, receiver));
            // The receiver may only be known after evaluating the place. Display and Debug take
            // &self, which can occur before the receiver of the otherwise selected method.
            if name == "fmt" && gargs.is_empty() && self.explicit_trait.is_none()
                && (found.is_some() || margs.len() == 1)
                && found.is_none_or(|id| match prog.sigs[id as usize].params.first() {
                    Some(Ty::Ref(true, _)) => wrap != Some(true),
                    Some(Ty::Struct(_)) => wrap == Some(false),
                    _ => false,
                })
                && let Some(tr) = self.fmt_trait_for_type(receiver, msp.at, found.is_some())?
                && let Some(&id) = prog.index.get(&format!("{}::<{tr}>::fmt", prog.structs[prog.base_of(sid) as usize].name))
                && prog.impl_bounds_hold(id, receiver)
            {
                break (a, o, sid, id);
            }
            if let Some(c) = found {
                // Inherent methods on other instances do not stop the dereference search.
                if !self.other_instances_only(c, sid) {
                    break (a, o, sid, c);
                }
                if self.user_code && self.prog.method(sid, "deref").is_none() {
                    let b = self.prog.base_of(sid);
                    let what = if self.prog.structs[b as usize].is_enum { "enum" } else { "struct" };
                    return err(SP, format!("no method named `{name}` found for {what} `{}` in the current scope (E0599)", self.prog.tn(Ty::Struct(sid))));
                }
            }
            // ExactSizeIterator is in the Rust prelude. For an inclusive range the
            // concrete element type is enough to select its len without loading
            // every range and iterator implementation for ordinary len calls.
            if name == "len" && margs.is_empty() && gargs.is_empty()
                && self.explicit_trait.as_ref().is_none_or(|(m, tr)| m != &name || tr == "ExactSizeIterator")
                && let Some(elem) = self.prog.exact_inclusive_range_elem(sid)
            {
                self.bk_acc(recv, borrowck::Acc::Read);
                return self.inclusive_range_len(a, o, sid, elem);
            }
            let sd = &self.prog.structs[sid as usize];
            let gens = sd.args.clone();
            let base = sd.name.split('<').next().unwrap_or("").to_string();
            if let Some(did) = self.prog.method(sid, "deref") {
                let target = match self.prog.sigs[did as usize].ret {
                    Ty::Ref(_, t) => *t,
                    _ => return err(SP, "bad `deref` signature"),
                };
                let target = self.prog.partial_subst(target, &gens.iter().map(|&g| Some(g)).collect::<Vec<_>>());
                let addr = self.addr_plus(a, o);
                let _ = base;
                let (v, vt) = self.call_fn_vals(did, &[(addr, Ty::Ref(false, intern(Ty::Struct(sid))))], SP)?;
                if matches!(method, "as_ptr" | "len" | "is_empty") && margs.is_empty() && gargs.is_empty()
                    && self.explicit_trait.as_ref().is_none_or(|(member, _)| member != method)
                    && let (Some(slice), Ty::Ref(_, Ty::Slice(element))) = (v, vt)
                {
                    // The completed Deref chain has already produced the slice pair.
                    self.bk_acc(recv, borrowck::Acc::Read);
                    let (value, ty) = match method {
                        "as_ptr" => {
                            let data = self.b.ins().load(PTR, mf(), slice, 0);
                            (self.slice_non_null_data(data, **element), Ty::Ptr(false, *element))
                        }
                        "len" => (self.b.ins().load(PTR, mf(), slice, 8), Ty::Usize),
                        _ => {
                            let len = self.b.ins().load(PTR, mf(), slice, 8);
                            (self.b.ins().icmp_imm_u(IntCC::Equal, len, 0), Ty::Bool)
                        }
                    };
                    return Ok((Some(value), ty));
                }
                let inner_t = match vt {
                    Ty::Ref(_, t) => *t,
                    _ => target,
                };
                // A shared slice reference can itself be the by-value receiver
                // of a trait method. Probe it before dereferencing to the slice.
                if let receiver @ Ty::Ref(false, referent @ (Ty::Slice(_) | Ty::Array(..))) = inner_t
                    && !Program::std_inherent(*referent, method)
                    && let Some(id) = self.prog.prim_self_method(receiver, method)
                    && let signature = &self.prog.sigs[id as usize]
                    && signature.has_self && signature.params.first() == signature.self_ty.as_ref()
                    && let Some(implemented) = signature.impl_trait.as_deref()
                    && self.explicit_trait.as_ref().filter(|(name, _)| name == method)
                        .map_or_else(|| !self.prog.ref_trait_hidden(implemented), |(_, name)| name == implemented)
                    && self.prog.impl_bounds_hold(id, receiver)
                {
                    self.check_unsafe_call(id, msp.start)?;
                    let value = self.temp(receiver);
                    self.copy(value, v.unwrap(), receiver);
                    let args: Vec<&Expr> = margs.iter().collect();
                    return self.call_fn(id, Some((value, receiver)), &args, tf, expected, msp.at);
                }
                p = Place::Mem(v.unwrap(), 0, inner_t);
                via_deref = true;
                wrap = None;
                if shared_deref.is_none() {
                    shared_deref = self.shared_deref(sid);
                }
                derefs += 1;
                if derefs > 16 {
                    let sname = self.prog.structs[sid as usize].name.clone();
                    return err(SP, format!("reached the recursion limit while auto-dereferencing `{sname}` (E0055)"));
                }
                continue;
            }
            // (`(0..3).into_iter()`: an iterator is its own IntoIterator; a copy of it, when nothing in it needs drop)
            if name == "into_iter" && margs.is_empty() && derefs == 0 && self.prog.method(sid, "next").is_some() && !self.needs_drop(Ty::Struct(sid)) {
                let t = Ty::Struct(sid);
                let tmp = self.temp_fresh(t);
                let src = self.addr_plus(a, o);
                self.copy(tmp, src, t);
                return Ok((Some(tmp), t));
            }
            // (the probe's autoref to an impl for the reference, where the type has no method of the name: `ser.req(1)`,
            // or `Tr::dflt(&mut ser, 7)` lowered as `(ser).dflt(7)`, with only `impl Tr for &mut Ser`; `&Ser`'s before
            // `&mut Ser`'s. Of a variable or a field of one: the receiver is read again as the reference's referent)
            fn pure_place(e: &Expr) -> bool {
                match e {
                    Expr::Path(None, p) => ident_of(p).is_some(),
                    Expr::Field(b, ..) => pure_place(b),
                    Expr::Paren(i) => pure_place(i),
                    _ => false,
                }
            }
            if derefs == 0 && !via_deref && pure_place(recv) {
                let named = self.explicit_trait.as_ref().filter(|(m, _)| *m == name).map(|(_, tr)| tr.clone());
                let st = Ty::Struct(sid);
                let key = format!("{}::__ref_{name}", self.prog.structs[self.prog.base_of(sid) as usize].name);
                let own: Vec<u32> = self.prog.index.get(&key).copied().into_iter().chain(self.prog.overloads.get(&key).into_iter().flatten().copied()).collect();
                let mut pick = None;
                for m in [false, true] {
                    let rt = Ty::Ref(m, intern(st));
                    let takes = |c: &u32| {
                        let sig = &self.prog.sigs[*c as usize];
                        let self_t = match sig.params.first() {
                            Some(Ty::Ref(_, i)) if matches!(**i, Ty::Ref(..)) => **i,
                            Some(&f) => f,
                            None => return false,
                        };
                        self.prog.match_ty_exact(self_t, rt, &mut vec![None; sig.generics.len()])
                    };
                    if own.iter().any(takes) || self.prog.ref_self_default(rt, &name, named.as_deref(), |_| true)
                        .map_err(|_| self.at(msp.at, format!("multiple applicable items in scope for `{name}` (E0034)")))?.is_some()
                    {
                        pick = Some(m);
                        break;
                    }
                }
                if let Some(m) = pick {
                    let ne = Expr::MethodCall(Box::new(Expr::Ref(m, Box::new(recv.clone()))), name.clone(), gargs.clone(), margs.clone(), msp);
                    let ne: &Expr = self.keep_expr(ne);
                    if let Some(tr) = named {
                        self.explicit_traits.insert(ne as *const Expr as usize, tr);
                    }
                    return self.expr(ne, expected);
                }
            }
            // A temporary can reveal its Display type only when lowering the receiver.
            // Format that same value through a reference so it is evaluated and dropped once.
            let t = Ty::Struct(sid);
            if name == "to_string" && margs.is_empty() && gargs.is_empty()
                && self.explicit_trait.is_none()
                && self.prog.index.contains_key("__exr_display")
                && self.fmt_ok(t, false)
            {
                let address = self.addr_plus(a, o);
                self.scopes.push(vec![]);
                let temporary = "__exr_to_string_receiver";
                self.bind(temporary.to_string(), Ty::Ref(false, intern(t)), Some(address));
                let result = self.to_string_value(&path_expr(temporary), SP);
                self.scopes.pop();
                return result;
            }
            if let Some((receiver, tr)) = missing_bound.filter(|&(receiver, _)| !self.bounds_may_give(receiver, &name)) {
                let receiver = crate::traits::display_ty(prog, receiver);
                return err(SP, format!("the method `{name}` exists for `{receiver}`, but its trait bounds were not satisfied: `{receiver}: {tr}` {}", super::RIGID_METHOD_BOUND));
            }
            let sname = self.prog.structs[sid as usize].name.clone();
            // (only an associated function of the name, or a trait's default one: rustc's note)
            if self.prog.method(sid, &name).or_else(|| self.prog.default_method(sid, &name)).is_some_and(|d| !self.prog.sigs[d as usize].has_self) {
                return err(SP, format!("`{sname}::{name}` is an associated function, not a method"));
            }
            return err(SP, format!("no method named `{name}` found for `{sname}`"));
        };
        let text_as_ref = if method == "as_ref" && self.prog.sigs[id as usize].impl_trait.as_deref() == Some("AsRef")
            && let Some(target) = self.texts.as_ref_text_results.get(&(e as *const Expr as usize))
        {
            let name = format!("{}::as_ref", self.prog.structs[self.prog.base_of(sid) as usize].name);
            self.trait_candidate_where(&name, "AsRef", |c| {
                self.prog.impl_fn_targs.get(&c).is_some_and(|args| args.as_slice() == [Ty::Str])
                    && self.prog.as_ref_text_targets.get(&c).copied().unwrap_or(crate::program::TextTarget::Str) == *target
                    && self.self_fits(c, Ty::Struct(sid)) && self.prog.impl_bounds_hold(c, Ty::Struct(sid))
            })
        } else {
            None
        };
        let id = text_as_ref.unwrap_or(id);
        let sname = self.prog.structs[sid as usize].name.clone();
        if !self.prog.sigs[id as usize].has_self {
            return err(SP, format!("`{sname}::{name}` is an associated function, not a method"));
        }
        // (a `&mut self` method of what a `Deref` with no `DerefMut` reaches (`rc.set(0, 0)` with `rc: Rc<Point>`):
        // it would write shared data (E0596))
        if let (Some(n), true, true) = (&shared_deref, self.user_code, matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(true, _)))) {
            let what = if matches!(n.as_str(), "Rc" | "Arc") { format!("data in an `{n}`") } else { format!("data in dereference of `{n}`") };
            return err(SP, format!("cannot borrow {what} as mutable (E0596)"));
        }
        // struct のアドレスを渡す: `&self` ならそのまま、`self` なら call_fn がコピーする
        let mut recv_v = self.addr_plus(a, o);
        let st = Ty::Struct(sid);
        // (unused_allocation: `Box::new(s).m()` with `fn m(&self)` of S itself (not `self: &Box<Self>`))
        if self.prog.deny_unused_alloc && self.user_code && recv_box.is_some() && derefs == 0 && is_box_new(recv) {
            if let Some(Ty::Ref(_, Ty::Struct(ps))) = self.prog.sigs[id as usize].params.first() {
                if self.prog.base_of(*ps) == self.prog.base_of(sid) {
                    return err(expr_start(recv), "unnecessary allocation, use `&` instead");
                }
            }
        }
        // (`r.take(2)` / `r.count()` with r: `&mut I`, I an iterator: std's `impl<I: Iterator> Iterator for &mut I`,
        // whose by-value methods (the trait's defaults) take the reference itself, Self = `&mut I`. So the adapter
        // advances what r points to, as does `iter.into_iter().sum()` of a generic fn given `&mut it`, and
        // `it.by_ref().take(2)`)
        // (not through a `&`, among the references taken off or in the receiver's place (`self.it.count()` in a `&self`
        // method with `it: &mut I`): the `&mut` cannot be reborrowed from behind it (rustc's E0596), and the by-value
        // method moves out (E0507, below))
        let behind_shared = || shared_layer || (self.bk_on() && self.bk_place(recv).is_some_and(|(bp, _)| bp.proj.contains(&borrowck::Proj::Shr)));
        if through_ref && !via_deref && derefs == 0 && wrap == Some(true) && !behind_shared() {
            let sg = &self.prog.sigs[id as usize];
            let default = sg.has_body && sg.impl_trait.is_none() && sg.trait_of.as_deref() == Some("Iterator") && matches!(sg.params.first(), Some(Ty::Param(0)));
            // (also a type parameter's placeholder, whose `next` is its bound's: `$v.count()` of `v: &mut L` written by a
            // macro (either's `wrap_either!(&mut self.inner => .all(f))`))
            if default && (self.prog.method(sid, "next").is_some() || self.prog.is_placeholder(sid)) && self.prog.implements(st, "Iterator") {
                self.check_unsafe_call(id, msp.start)?;
                // (not an adapter's type expected of it (`let t = r.take(2)`): the type inference's is of I's own
                // method, `Take<I>`, whose Self is no `&mut I`; the receiver and the arguments give the adapter's)
                let ret = sg.ret;
                let expected = expected.filter(|&x| !matches!((x, ret), (Ty::Struct(a), Ty::Struct(b)) if self.prog.base_of(a) == self.prog.base_of(b)));
                // (items of it, `it.by_ref().last()`: not the loan of it the reference is (iter_items_apart))
                let apart = if self.bk_on() && !recv_is_place && self.items_of_iterated(id) { self.iter_items_apart(recv_mark, &[st]) } else { None };
                let r = self.call_fn(id, Some((recv_v, Ty::Ref(true, intern(st)))), &margs.iter().collect::<Vec<_>>(), tf, expected, SP);
                if let Some(t0) = apart {
                    self.bk_call_temps_end(t0);
                }
                return r;
            }
        }
        // (`r.take()` with `fn take(self)` and r: &S, S not Copy: moving out of what r points to (E0507))
        if through_ref && !via_deref && self.user_code {
            let p0 = self.prog.sigs[id as usize].params.first().copied();
            // (a derived Copy of a generic type holds only when its arguments are Copy: `Option<String>` is not. A
            // written one holds by its own bounds: `impl<T: ?Sized> Copy for Unique<T> {}` of `Unique<str>`)
            // (the prelude's `NonNull` and `PhantomData` are Copy whatever T is, as std's impls are: hashlink's
            // `(*node.as_ptr())` of a `&NonNull<Node<K, V>>`, and `self.values.as_ptr()` of an `Option<NonNull<..>>`)
            fn copy_ty(prog: &crate::program::Program, t: Ty, depth: u32) -> bool {
                let Ty::Struct(s) = t else { return prog.implements(t, "Copy") };
                let base = prog.base_of(s);
                if matches!(prog.structs[base as usize].name.as_str(), "NonNull" | "PhantomData") && prog.struct_item.get(base as usize).is_some_and(|&i| i >= prog.prelude_from) {
                    return true;
                }
                let derived = prog.derived.get(&base).is_some_and(|ds| ds.iter().any(|d| d == "Copy"));
                // (a derived Copy holds when the arguments are Copy, by this rule again)
                if derived {
                    depth < 8 && prog.structs[s as usize].args.iter().all(|&a| copy_ty(prog, a, depth + 1))
                } else {
                    prog.implements(t, "Copy")
                }
            }
            let copy = copy_ty(self.prog, st, 0) || self.has_structured_bound("Copy", st, &[]);
            if matches!(p0, Some(Ty::Struct(_) | Ty::Param(_))) && self.prog.sigs[id as usize].has_self && !copy {
                // (the reference itself as Self, by an impl of the method's trait for references: `self.into_token_stream()`
                // with `self: &T` of quote's `impl<T: ?Sized + ToTokens> ToTokens for &T`, rustc's by-value step on the
                // receiver's type (quote's spanned.rs))
                let sg = &self.prog.sigs[id as usize];
                let tr = sg.trait_of.clone().or_else(|| sg.impl_trait.as_deref().map(|t| t.split('<').next().unwrap_or(t).trim().to_string()));
                let rt = Ty::Ref(false, intern(st));
                if let Some(tr) = tr {
                    let by_ref = self.ref_blanket_fn(rt, &name, Some(&tr)).or_else(|| self.prog.ref_impl_default(rt, &name).filter(|&d| self.prog.sigs[d as usize].trait_of.as_deref() == Some(tr.as_str())));
                    if let Some(rid) = by_ref {
                        self.check_unsafe_call(rid, msp.start)?;
                        let t0 = self.bk.call_temps.len();
                        if self.bk_on() && !margs.is_empty() {
                            // The receiver's reference is copied before the arguments but used by the call.
                            if let Some((place, _)) = self.bk_place(recv) {
                                if self.bk.locals[place.local as usize].refs {
                                    recv_borrows.push(borrowck::Src::Local(place.local));
                                }
                            }
                            self.bk_call_temp_all(&recv_borrows);
                        }
                        let r = self.call_fn(rid, Some((recv_v, rt)), &margs.iter().collect::<Vec<_>>(), tf, expected, SP);
                        self.bk_call_temps_end(t0);
                        return r;
                    }
                }
                let sname = self.prog.tn(st);
                return err(SP, format!("cannot move out of a shared reference: `{name}` takes `self` by value and `{sname}` is not `Copy` (E0507)"));
            }
        }
        let recv_ty = match self.prog.sigs[id as usize].params[0] {
            Ty::Ref(m, _) => Ty::Ref(m, intern(st)),
            _ => st,
        };
        // (`Pin::new(&mut s).poll(cx)` with `fn poll(self: Pin<&mut Self>, ..)`: the Pin value, not what it points to)
        let p0t = p0.ty();
        // A shared-reference field reached through Deref is copied before the arguments.
        // The reference still holds its referent, while the loan used to read the field ends here.
        if self.bk_on() && !via_deref && p0t == recv_ty && matches!(recv_ty, Ty::Ref(false, _))
            && let Some(local) = self.deref_field_root(recv)
            && let Some(at) = recv_mark.0.checked_sub(1)
            && let Some(frame) = self.bk.frames.get_mut(at).filter(|frame| frame.len() >= recv_mark.1)
        {
            frame.truncate(recv_mark.1);
            if self.bk.locals[local as usize].refs {
                frame.push(borrowck::Src::Local(local));
            }
        }
        // (`self: Box<Self>`: the Box itself)
        if let Ty::Box(bi) = self.prog.sigs[id as usize].params[0] {
            let bv = match recv_box {
                Some((v, t)) if t == Ty::Box(bi) => Some(v),
                _ if p0t == Ty::Box(bi) => self.read(p0).0,
                _ => None,
            };
            if *bi == st {
                if let Some(bv) = bv {
                    let moved_field = match recv_temp {
                        Some(f) => { self.clear_flag(f); None }
                        None if p0t == Ty::Box(bi) && matches!(strip_paren(recv), Expr::Field(..)) && self.split_temp_field(recv, p0) => {
                            self.own_temp(bv, p0t)
                        }
                        None => {
                            self.mark_moved(recv);
                            // (the Box moves into the call: a use of it after is E0382)
                            self.bk_acc(recv, borrowck::Acc::Move);
                            None
                        }
                    };
                    // (the receiver is the Box: of its type also where p0 is what a temporary Box points to,
                    // `Box::new(S).f()`; an `unsafe fn` is so here too, E0133 outside `unsafe`)
                    self.check_unsafe_call(id, msp.start)?;
                    // (the receiver's tree for the region check, as on the other path: a result that borrows
                    // through the Box's value is tied to what that borrows, `Box::new(S(&x)).get()`)
                    if !via_deref {
                        let user = self.prog.item_of.get(id as usize).copied().flatten().is_some_and(|i| i < self.prog.prelude_from);
                        self.rg_recv(recv, Ty::Box(bi), sid, user.then_some(e), false);
                    }
                    if self.rg_on() || self.rg.eligible {
                        self.rg.call_sp = borrowck::pos(e);
                    }
                    let r = self.call_fn_mode(id, Some((bv, Ty::Box(bi))), &margs.iter().collect::<Vec<_>>(), tf, expected, SP, false, false, moved_field, None, None);
                    // (the result's tree is this call's, as on the other path)
                    self.rg_took_call(e);
                    // (the call takes the receiver after its arguments: what the holder holds ends there, not
                    // before them (`D(&x).consume({ x = 2; })` is E0506))
                    if let Some(h) = recv_holder {
                        self.bk_drop_held(&[h], SP);
                        self.bk_ev(borrowck::Ev::Def(h, vec![]));
                        self.bk_consume_tail_receiver(recv);
                    }
                    return r;
                }
            }
        }
        if let (Ty::Struct(ps), true) = (self.prog.sigs[id as usize].params[0], via_deref) {
            let base = self.prog.base_of(ps);
            if self.prog.structs[base as usize].name == "Pin" && (p0t == Ty::Struct(ps) || (pin_base == Some(base) && fits_pin(id, sid))) {
                if let Place::Mem(a0, o0, _) = p0 {
                    let v0 = self.addr_plus(a0, o0);
                    // (a `Pin<&mut Self>` moves into the call, as it is no `&mut` a call reborrows: a use of it after is
                    // E0382 (moves/pin-mut-reborrow.rs))
                    if recv_temp.is_none() && (!self.bk_ty(p0t).0 || super::p6_match_drop::holds_mut_ref(self.prog, p0t, 0)) {
                        self.bk_acc(recv, borrowck::Acc::Move);
                    }
                    // (an `unsafe fn` is so here too, E0133 outside `unsafe`; in a group that mixes safe and unsafe
                    // methods the one chosen is checked in call_fn_inner)
                    if !(self.unsafe_ok == 0 && self.prog.sigs[id as usize].is_unsafe && self.mixed_safety(id)) {
                        self.check_unsafe_call(id, msp.start)?;
                    }
                    let apart = self.recv_apart_begin(id, p0t, recv_mark, false, None);
                    // (the method the Pin receiver step chose, by the traits in scope: not another trait's of the same
                    // receiver that the overload choice would take first)
                    let keep = pin_target_method == Some((sid, Ok(id)));
                    if keep {
                        self.keep_overload.set(Some(id));
                    }
                    let r = self.call_fn(id, Some((v0, p0t)), &margs.iter().collect::<Vec<_>>(), tf, expected, SP);
                    if keep {
                        self.keep_overload.set(None);
                    }
                    if let Some(t0) = apart {
                        self.bk_call_temps_end(t0);
                    }
                    return r;
                }
            }
            // (`self: Arc<Self>` / `self: Rc<Self>` of a receiver of that type: the Arc itself moves into the call, as a
            // `self: Box<Self>`'s Box does, not what it derefs to (tokio's `self.lock_owned()` of a `self: Arc<Self>`))
            let rc = matches!(self.prog.structs[base as usize].name.as_str(), "Arc" | "Rc") && self.prog.is_prelude_rc(base);
            if rc && (p0t == Ty::Struct(ps) || self.prog.match_ty_exact(Ty::Struct(ps), p0t, &mut vec![None; self.prog.sigs[id as usize].generics.len()])) {
                if let Place::Mem(a0, o0, _) = p0 {
                    let v0 = self.addr_plus(a0, o0);
                    let moved_field = match recv_temp {
                        Some(f) => { self.clear_flag(f); None }
                        None if matches!(strip_paren(recv), Expr::Field(..)) && self.split_temp_field(recv, p0) => {
                            self.own_temp(v0, p0t)
                        }
                        None => {
                            self.mark_moved(recv);
                            // (the Arc moves into the call: a use of it after is E0382)
                            self.bk_acc(recv, borrowck::Acc::Move);
                            None
                        }
                    };
                    self.check_unsafe_call(id, msp.start)?;
                    return self.call_fn_mode(id, Some((v0, p0t)), &margs.iter().collect::<Vec<_>>(), tf, expected, SP, false, false, moved_field, None, None);
                }
            }
        }
        // (E0507: a method that takes `self` by value, found on what the receiver derefs to (`Rc::new(v).into_iter()`,
        // `MyBox(v).into_iter()` with MyBox's Deref): it would move the value out from behind the deref, which only gives
        // a reference)
        if via_deref && self.user_code && self.prog.sigs[id as usize].has_self && !matches!(self.prog.sigs[id as usize].params[0], Ty::Ref(..) | Ty::Ptr(..)) && !self.strict_copy(p0t) {
            let rt = self.peek(recv).map(|t| self.strip_refs(t)).unwrap_or(recv_ty);
            return err(SP, format!("cannot move out of dereference of `{}` (E0507)", self.prog.tn(rt)));
        }
        // (`self` by value out of a capture held by value (`move || foo.unwrap()`): the value moves to a temporary
        // and the capture's slot becomes empty)
        if !matches!(recv_ty, Ty::Ref(..)) && recv_temp.is_none() && !through_ref && !via_deref && self.needs_drop(st) && self.zeroable(st) {
            let mut root = strip_paren(recv);
            while let Expr::Field(base, ..) = root { root = strip_paren(base); }
            if let Expr::Path(_, p) = root {
                if ident_of(p).and_then(|id| self.lookup(id).map(|(l, _)| (id, l))).is_some_and(|(id, l)| self.is_value_cap(id, l)) {
                    let tmp = self.temp(st);
                    self.copy(tmp, recv_v, st);
                    self.zero(recv_v, st);
                    recv_v = tmp;
                }
            }
        }
        let mut bk_late = None;
        let (mut res_tid, mut bk_act) = (None, None);
        let mut bk_op_temp = false;
        let t0 = self.bk.call_temps.len();
        if self.bk_on() && !via_deref {
            let flows = self.bk_ret_from(id, 0);
            // (a result of what self points to only (bk_ret_skips_self_region), of a receiver that is a local
            // reference: what that referent holds, not the reference's loan nor a reborrow of it)
            let referent_only = self.bk_ret_skips_self_region(id)
                && matches!(strip_paren(recv), Expr::Path(None, _))
                && self.bk_place(recv).is_some_and(|(p, t)| p.proj.is_empty() && matches!(t, Some(Ty::Ref(..))));
            let flows = flows && !referent_only;
            // (a receiver a call made, borrowed by `&self` / `&mut self` for a result that borrows it, in a `let`'s
            // initializer: a temporary freed at the end of the statement (E0716 when the result is used after))
            if let (Ty::Ref(m, _), false, true) = (recv_ty, recv_is_place, flows) {
                // (not a receiver a call returned as a reference (`id(&a).get()`): dropping the reference frees
                // nothing)
                if !through_ref && !matches!(p0.ty(), Ty::Ref(..)) {
                    self.bk_temp_borrow(recv, m, st);
                }
            }
            let bk_recv_ty = if self.bk.shared_recv == e as *const Expr as usize { Ty::Ref(false, intern(st)) } else { recv_ty };
            // The field reached through Pin's DerefMut borrows the pin itself, even if the field holds an &mut.
            let ev = if matches!(bk_recv_ty, Ty::Ref(true, _))
                && let Expr::Field(base, field, _) = strip_paren(recv)
                && let Some(pin @ Ty::Struct(sid)) = self.peek(base).map(|ty| self.strip_refs(ty))
                && self.prog.is_prelude_pin(sid) && self.prog.field(sid, field).is_none()
            {
                if matches!(self.prog.structs[sid as usize].args.first(), Some(Ty::Ref(false, _))) {
                    return err(msp.start, "cannot borrow data in dereference of a shared `Pin` as mutable (E0596)");
                }
                self.bk_recv_ev(base, Ty::Ref(true, intern(pin)), flows)
            } else {
                self.bk_recv_ev(recv, bk_recv_ty, flows)
            };
            if referent_only && let Some((p, Some(Ty::Ref(_, u)))) = self.bk_place(recv)
                && let Some(at) = recv_mark.0.checked_sub(1)
            {
                let c = self.bk_copy_out_of(p.local, *u);
                if let Some(frame) = self.bk.frames.get_mut(at).filter(|f| f.len() >= recv_mark.1) {
                    for s in &mut frame[recv_mark.1..] {
                        if *s == borrowck::Src::Local(p.local) {
                            *s = borrowck::Src::Local(c);
                        }
                    }
                }
            }
            // (a receiver reached through the shared reference its local points to (bk_recv_ev): its read holds what
            // that reference holds, not the outer reference's loan)
            if let (Some((l, c)), Some(at)) = (self.bk.recv_through_shared.take(), recv_mark.0.checked_sub(1)) {
                if let Some(frame) = self.bk.frames.get_mut(at).filter(|f| f.len() >= recv_mark.1) {
                    for s in &mut frame[recv_mark.1..] {
                        if *s == borrowck::Src::Local(l) {
                            *s = borrowck::Src::Local(c);
                        }
                    }
                }
            }
            if flows && let Some(borrowck::Ev::Acc(_, borrowck::Acc::Borrow(loan), _)) = &ev {
                let fields = self.bk_tuple_fields_free_of_receiver(id);
                if !fields.is_empty() {
                    self.bk.tuple_call_receiver = Some((e as *const Expr as usize, *loan, fields));
                }
            }
            // (a receiver written as a borrow (`(&mut x).with(|v| x = ..)`): its loan lasts while the arguments are
            // evaluated, when they name x)
            if ev.is_none() {
                if let Expr::Ref(_, inner) = strip_paren(recv) {
                    // (also `(&mut *w)` through a user's `DerefMut`: the loan its `deref_mut` takes of w)
                    // (through each `*`: `(&mut **w)` of a `w: &mut W`)
                    let root = borrowck::root_local(inner).or_else(|| {
                        let mut base = strip_paren(inner);
                        while let Expr::Unary(op, x, _) = base {
                            if op != "*" {
                                break;
                            }
                            base = strip_paren(x);
                        }
                        borrowck::root_local(base)
                    });
                    if let (Some(&ln), Some(n)) = (self.bk.loan_of.get(&(&**inner as *const Expr as usize)), root) {
                        if margs.iter().any(|a| borrowck::mentions(a, n)) {
                            self.bk_call_temp(&[borrowck::Src::Loan(ln)], true);
                            bk_op_temp = true;
                        }
                    }
                }
            }
            if let (true, Some(borrowck::Ev::Acc(_, borrowck::Acc::Borrow(ln), _))) = (flows, &ev) {
                self.bk.loan_of.insert(e as *const Expr as usize, *ln);
            }
            // (the receiver's loan, for what the region check finds it must outlive (Rg::holders))
            if let (true, Some(borrowck::Ev::Acc(_, borrowck::Acc::Borrow(ln), _))) = (self.rg.on, &ev) {
                self.bk.recv_loans.insert(e as *const Expr as usize, *ln);
            }
            // (two-phase for a call written as a method call; an operator (`x += x` → `add_assign`, synthesized
            // without a position) borrows first)
            if let (true, true, Some(borrowck::Ev::Acc(place, borrowck::Acc::Borrow(ln), sp))) =
                (matches!(bk_recv_ty, Ty::Ref(true, _)), self.bk.op_assign_call == e as *const Expr as usize, &ev)
            {
                // (the reservation: a shared loan of the place, ended once the arguments are evaluated; the
                // `&mut` loan is taken then)
                let l = &self.bk.loans[*ln as usize];
                let res = borrowck::Loan { place: l.place.clone(), mutable: false, sp: l.sp, at: l.at, quiet: l.quiet, capture: l.capture };
                let rs = self.bk.loans.len() as u32;
                self.bk.loans.push(res);
                self.bk_push(Some(borrowck::Ev::Acc(place.clone(), borrowck::Acc::Borrow(rs), *sp)));
                self.bk_call_temp(&[borrowck::Src::Loan(rs)], true);
                // (the `&mut` loan is taken at the call (call_fn), after the right side: an error on the right side
                // (`x += x` moves x while it is reserved) comes first)
                let act = match (ev, margs.last()) {
                    (Some(borrowck::Ev::Acc(p, a, _)), Some(r)) => Some(borrowck::Ev::Acc(p, a, err_pos(r))),
                    (ev, _) => ev,
                };
                if let (Some(act), Some(&tid)) = (act, self.bk.call_temps.last()) {
                    self.bk.activate = Some((act, tid));
                }
            } else if matches!(bk_recv_ty, Ty::Ref(true, _)) && self.bk.op_call != e as *const Expr as usize {
                // (an argument that names the receiver (`v.push(v.pop().unwrap())`): the two-phase borrow's
                // reservation, a shared loan of the place, lasts while the arguments are evaluated)
                if let (Some(ev @ borrowck::Ev::Acc(_, borrowck::Acc::Borrow(_), _)), Some(n)) = (&ev, borrowck::root_local(recv)) {
                    // (or a local that may hold a loan of it (`let w = &v; v.ext(w)`): what it holds is held until the
                    // `&mut` is taken)
                    let mut holds = false;
                    for a in margs.iter() {
                        // (also a block's value: `v.ext({ w })`)
                        let mut a: &Expr = strip_paren(a);
                        while let Expr::Block(None, _, b) = a {
                            match b.stmts.last() {
                                Some(crate::parse::Stmt::Expr(t, false)) => a = strip_paren(t),
                                _ => break,
                            }
                        }
                        if let Expr::Path(None, p) = a {
                            if let (1, Some((_, t))) = (p.segs.len(), self.lookup(&p.segs[0].name)) {
                                holds |= self.bk_ty(t).1;
                            }
                        }
                    }
                    if holds || margs.iter().any(|a| borrowck::mentions(a, n)) {
                        res_tid = self.reserve_method_receiver(ev);
                        bk_op_temp = true;
                    }
                }
                // (the `&mut` loan is taken at the call, while the arguments' values are live (call_fn): one that
                // holds a loan of the receiver (`v.extend(&v)`) conflicts with it (E0502))
                match (res_tid, ev) {
                    (Some(tid), Some(ev)) => bk_act = Some((ev, tid)),
                    (_, ev) => bk_late = ev,
                }
            } else {
                // (an operator's `&mut self` lasts until the call: `x += x` moves x while it is borrowed)
                if let (true, Some(borrowck::Ev::Acc(_, borrowck::Acc::Borrow(ln), _))) = (matches!(bk_recv_ty, Ty::Ref(true, _)), &ev) {
                    let ln = *ln;
                    self.bk_push(ev);
                    self.bk_call_temp(&[borrowck::Src::Loan(ln)], true);
                    bk_op_temp = true;
                } else {
                    // (a shared receiver an argument names (`v.get({ v.push(2); 0 })`): its loan lasts while the
                    // arguments are evaluated)
                    let hold = match (&ev, borrowck::root_local(recv)) {
                        (Some(borrowck::Ev::Acc(_, borrowck::Acc::Borrow(ln), _)), Some(n)) if margs.iter().any(|a| borrowck::mentions(a, n)) => Some(*ln),
                        _ => None,
                    };
                    self.bk_push(ev);
                    if let Some(ln) = hold {
                        self.bk_call_temp(&[borrowck::Src::Loan(ln)], true);
                        bk_op_temp = true;
                    }
                }
            }
        }
        // (a method of what a user's `Deref` gives (`x.get()` with get on the target): `deref(&self)` borrows the
        // receiver shared, and a result that borrows from self borrows from it)
        if self.bk_on() && via_deref && recv_is_place {
            let flows = self.bk_ret_from(id, 0);
            let ev = self.bk_recv_ev(recv, Ty::Ref(false, intern(st)), flows);
            // (an argument that names the receiver (`w.read(drop(w))`): the loan lasts while the arguments are
            // evaluated, as a receiver's that is not reached through `Deref`)
            let hold = match (&ev, borrowck::root_local(recv)) {
                (Some(borrowck::Ev::Acc(_, borrowck::Acc::Borrow(ln), _)), Some(n)) if margs.iter().any(|a| borrowck::mentions(a, n)) => Some(*ln),
                _ => None,
            };
            self.bk_push(ev);
            if let Some(ln) = hold {
                self.bk_call_temp(&[borrowck::Src::Loan(ln)], true);
                bk_op_temp = true;
            }
        }
        // `self` を値で受ける: 受け手からムーブ
        // (a temporary receiver's holder ends after the call, which takes it after the arguments)
        let mut consumed_holder = None;
        let mut moved_field = None;
        if !matches!(recv_ty, Ty::Ref(..)) && self.needs_drop(st) {
            match recv_temp {
                Some(f) => self.clear_flag(f),
                None if !through_ref && !via_deref && matches!(strip_paren(recv), Expr::Field(..)) && self.split_temp_field(recv, p0) => {
                    moved_field = self.own_temp(recv_v, st);
                }
                None => self.mark_moved(recv),
            }
            consumed_holder = recv_holder.filter(|_| !through_ref);
        }
        let args: Vec<&Expr> = margs.iter().collect();
        // (a `&mut self` method of a value that holds references stores what its arguments borrow:
        // `v.push(&mut x)`)
        // (also a `&self` one whose self type is invariant in a lifetime an argument is borrowed for, or outlives:
        // `c.push(&mut y)` of `fn push(&self, r: &'c mut i32)` in `impl<'c> C<'c>` with C holding a
        // `RefCell<Vec<&'c mut i32>>`: the argument's borrow lasts as long as c's 'c)
        let shared_holder = self.bk_on() && !via_deref && matches!(recv_ty, Ty::Ref(false, _)) && self.bk_ty(st).1;
        let mut stores = if shared_holder { self.shared_recv_stores(id) } else { vec![] };
        // (and the prelude's cells that store their argument through `&self` (`c.set(Some(&x))`, `c.replace(v)`): what
        // it borrows, the cell holds, as rustc's `Cell<T>` is invariant in T)
        // (also one reached through a deref (`c.set(Some(&x))` with c: `Rc<Cell<..>>`): the local the receiver is
        // rooted at holds it)
        let cell_deref = self.bk_on() && via_deref && matches!(recv_ty, Ty::Ref(false, _)) && self.bk_ty(st).1 && self.cell_store(id, st);
        if (shared_holder && stores.is_empty() && self.cell_store(id, st)) || cell_deref {
            stores = vec![1];
        }
        // (not into a type with no lifetime and no type parameter, which can hold no borrow an argument makes but a
        // 'static one: a raw pointer it has is not followed (`dbg.field("d", &err)` of the prelude's DebugStruct, then
        // `dbg.finish()` after err's buffer is gone; rustc reads field's signature))
        let holds_args = || match st {
            Ty::Struct(sid) => {
                let b = self.prog.base_of(sid);
                let sig = &self.prog.sigs[id as usize];
                !self.prog.structs[b as usize].generics.is_empty()
                    || self.prog.adt_regions.get(&b).is_some_and(|r| !r.lts.is_empty())
                    || sig.regions.as_deref().is_some_and(|r| r.slots.iter().skip(1).flatten().any(|&c| c == crate::types::R_STATIC))
            }
            _ => true,
        };
        // (not a `&mut self` method whose signature keeps its arguments out of self: none of their regions is one of the
        // self type's own or is declared to outlive one, and none is a type parameter's. `fn new_output_buffer<'b>(&'b
        // mut self, local: &'b mut [u8]) -> Out<'b>` of a `CallbackOut<'a>` (miniz_oxide): 'b is the reference's, so
        // local stays out of self)
        let kept_out = matches!(recv_ty, Ty::Ref(true, _)) && stores.is_empty() && self.args_kept_out_of_self(id);
        let into_recv = self.bk_on() && (!via_deref || cell_deref) && self.bk_ty(st).1 && !kept_out && (matches!(recv_ty, Ty::Ref(true, _)) && holds_args() || !stores.is_empty());
        // (the arguments stored: their loans flow out of the call, as a result's that borrows them)
        let stores0 = std::mem::replace(&mut self.bk.store_args, stores);
        if into_recv {
            self.bk_frame();
        }
        // A safe inherent method may win over an unsafe trait method indexed first.
        // In a mixed group, check the selected overload in call_fn_inner.
        let defer_unsafe = self.unsafe_ok == 0 && self.prog.sigs[id as usize].is_unsafe && self.mixed_safety(id);
        if !defer_unsafe { self.check_unsafe_call(id, msp.start)?; }
        if self.prog.tdb.hr_where {
            self.method_hr_where(id, recv, borrowck::pos(e));
        }
        // (a receiver borrowed for a lifetime the signature names (`fn insert(&'a mut self)` in `impl<'a> Foo<'a>`):
        // checked from here on, as the borrow may last as long as the value)
        // (or one whose impl or signature ties a borrow to a place, by value too: `impl<'a, 'b: 'a> Tr for (&'b str,
        // &mut &'a str)`'s `(x.as_str(), &mut d).action()`, see callee_ties_place)
        if !self.rg.on && self.rg.eligible && self.inline_depth == 0 {
            // (or an argument borrowed for a lifetime of the impl: `fn set(&mut self, x: &'a mut u8)` stores it)
            let by_ref = matches!(recv_ty, Ty::Ref(..));
            let named = self.prog.sigs[id as usize].regions.as_deref().is_some_and(|r| {
                let n = r.slots.len().saturating_sub(1);
                by_ref && (r.slots.first().and_then(|s| s.first()).is_some_and(|&c| c < crate::types::R_STATIC) || r.slots[..n].iter().skip(1).flatten().any(|&c| c < r.outer)) || Self::callee_ties_place(r)
            });
            if named {
                self.rg_late_on();
                // (a receiver built before the check began (`(x.as_str(), &mut d).action()`) has no tree: the function
                // again, checked from its start)
                if self.rg.on && !matches!(strip_paren(recv), Expr::Path(..) | Expr::Field(..) | Expr::Index(..) | Expr::Unary(..) | Expr::Lit(..)) {
                    self.rg.rerun = true;
                }
            }
        }
        if !via_deref {
            // (the receiver's borrow is followed for the program's methods: the prelude's results are tied to self
            // as an approximation, `Iterator::next`'s too. Not an iterator's, a prelude type's (`x.as_str()`) is
            // exact: what it holds of the receiver's loan, held by a local whose type it flows into (Rg::holders))
            let user = self.prog.item_of.get(id as usize).copied().flatten().is_some_and(|i| i < self.prog.prelude_from);
            // (not `NonNull::as_ref`'s, whose result is of a lifetime of its own (bk_ret_from); and for Rg::holders only:
            // what such a result must outlive is reported where it is returned, as before)
            let exact = !user
                && self.rg_on()
                && matches!(recv_ty, Ty::Ref(..))
                && self.prog.adt_regions.get(&self.prog.base_of(sid)).is_none_or(|r| r.lts.is_empty())
                && self.prog.method(sid, "next").is_none()
                && !self.prog.names.get(id as usize).is_some_and(|n| n.ends_with("NonNull::as_ref") || n.ends_with("NonNull::as_mut"));
            self.rg_recv(recv, recv_ty, sid, (user || exact).then_some(e), exact);
        }
        // (the region check reports at the method call: call_fn is given no span for it; also when it may begin there)
        if self.rg_on() || self.rg.eligible {
            self.rg.call_sp = borrowck::pos(e);
        }
        if bk_act.is_some() {
            self.bk.activate = bk_act;
        }
        // (a generic method whose result nothing here expects: what the type inference gave the call, the hint for
        // the parameters only its result names (hashbrown's `let base: *mut u8 = self.data_end().as_ptr();` with `fn
        // data_end<T>(&self) -> NonNull<T>`), as an expected type would be, and nothing else)
        let peek0 = self.peek_ret.take();
        if expected.is_none() && self.prog.sigs[id as usize].is_generic() {
            self.peek_ret = self.peek(e).filter(|&t| !self.prog.has_param(t)).map(|t| (id, t));
        }
        let expected = expected.or_else(|| {
            let sig = &self.prog.sigs[id as usize];
            let Ty::Struct(ret) = sig.ret else { return None };
            let base = self.prog.structs[ret as usize].base?;
            if sig.is_generic() || sig.impl_trait.is_none() {
                return None;
            }
            let &hint @ Ty::Struct(inferred) = self.lets.get(&(e as *const Expr as usize))? else { return None };
            if inferred == ret || self.prog.structs[inferred as usize].base != Some(base) || self.prog.has_param(hint) {
                return None;
            }
            let name = &self.prog.names[id as usize];
            self.prog.overloads.get(name.split('#').next().unwrap_or(name)).map(|_| hint)
        });
        let call_pos = if defer_unsafe { msp.start } else { SP };
        // (a receiver by value whose regions the result is kept apart from (recv_apart): what it holds lives until
        // the call, not in the result)
        // (also `(&mut x).m()` of a `&mut self` method whose result borrows nothing of the receiver, the method call a
        // path call `Tr::m(&mut x, ..)` is (ufcs_ref_recv): the new loan of x is held for the call only, and what x
        // holds still flows (serde's `MapAccess::next_value_seed(&mut __map, ..)` with `__map: &mut MapDeserializer`))
        // (and `x.by_ref().next()`, a receiver a method made that returns the reference it took of x (`fn by_ref(&mut
        // self) -> &mut Self`): the same `&mut x`)
        let ref_rvalue = !recv_is_place
            && matches!(recv_ty, Ty::Ref(..))
            && self.bk_on()
            && (matches!(strip_paren(recv), Expr::Ref(_, x) if is_place_expr(x)) || self.returns_own_receiver(recv))
            && !self.bk_ret_from(id, 0);
        // (`opt.map(|x| x.m())` of an Option / Result whose closure's call returns what x points to holds only
        // (bk_clo_referent_call): the result holds what the receiver's references point to, not their loans; object's
        // `let descs = table.as_ref().map(|table| table.descriptors()).transpose()?`)
        let referent = matches!(e, Expr::MethodCall(_, m, _, a, _) if matches!(m.as_str(), "map" | "and_then")
            && a.first().is_some_and(|c| self.bk_clo_referent_call(c)))
            && matches!(recv_ty, Ty::Struct(s) if matches!(self.std_struct_name(s), "Option" | "Result"));
        let detached_collect = if self.bk_on() && self.prog.names[id as usize] == "Iterator::collect"
            && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.std_items_from)
            && let Some(copies_referent) = self.bk_mapped_items(recv)
        {
            self.bk.mapped_collections.insert(e as *const Expr as usize, copies_referent);
            !copies_referent
        } else {
            false
        };
        let detached_enum_map = self.bk_on() && method == "map"
            && self.prog.sigs[id as usize].impl_trait.is_none()
            && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.std_items_from)
            && recv_mark.0 == self.bk.frames.len()
            && self.bk.frames.last().is_some_and(|frame| frame.len() > recv_mark.1)
            && margs.len() == 1
            && self.bk_enum_map_detached(recv_ty, &margs[0]);
        let apart = if ref_rvalue {
            self.ref_recv_apart_begin(recv_mark)
        } else {
            let split = (detached_collect || detached_enum_map).then_some(true).or_else(|| referent.then_some(false));
            self.recv_apart_begin(id, recv_ty, recv_mark, via_deref, split)
        };
        let zip_receiver = if method == "zip"
            && self.bk.zip_for_sources.as_ref().is_some_and(|(expr, _)| *expr == e as *const Expr as usize)
            && self.prog.names[id as usize] == "Iterator::zip"
            && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.std_items_from)
            && args.len() == 1
            && recv_mark.0 == self.bk.frames.len()
        {
            self.bk.frames.last().and_then(|frame| frame.get(recv_mark.1..)).map(<[_]>::to_vec)
        } else {
            None
        };
        let zip_receiver = zip_receiver.map(|receiver| {
            // Evaluate and save `self` before the other operand can change its locals.
            let left = self.bk_zip_operand(recv_ty, receiver.clone());
            self.bk_frame();
            (receiver, left)
        });
        let saved_overload = text_as_ref.map(|id| self.keep_overload.replace(Some(id)));
        let r = self.call_fn_mode(id, Some((recv_v, recv_ty)), &args, tf, expected, call_pos, false, false, moved_field, None, None);
        if let Some(saved) = saved_overload {
            self.keep_overload.set(saved);
        }
        if let Some((receiver, left)) = zip_receiver {
            let right = self.bk_frame_end_quiet();
            if let Ok((_, Ty::Struct(s))) = r
                && self.std_struct_name(s) == "Zip"
                && let [_, right_ty] = self.prog.structs[s as usize].args.as_slice()
                && let Some(frame) = self.bk.frames.last_mut()
                && frame.get(recv_mark.1..) == Some(receiver.as_slice())
            {
                frame.truncate(recv_mark.1);
                let right = self.bk_zip_operand(*right_ty, right);
                for &source in left.iter().chain(&right) {
                    self.bk.src(source);
                }
                if let Some((_, sources)) = &mut self.bk.zip_for_sources {
                    *sources = Some(vec![left, right]);
                }
            } else {
                for source in right {
                    self.bk.src(source);
                }
            }
        }
        if let Some(t0) = apart {
            self.bk_call_temps_end(t0);
        }
        self.peek_ret = peek0;
        // (the prelude's AsRef / AsMut / Borrow / BorrowMut are declared by name only, `fn as_ref(&self) -> &Self`: of a
        // placeholder whose bound writes the target, `L: AsRef<Target>`, the result is a `&Target`, as std's (either's
        // `for_both!(self, inner => inner.as_ref())`). The placeholder's instance is not run: the pointer is as good)
        let r = match r {
            Ok((v, Ty::Ref(m, _))) if self.prog.is_placeholder(sid) => match self.name_only_conv(sid, id) {
                Some(x) => Ok((v, Ty::Ref(m, intern(x)))),
                None => r,
            },
            r => r,
        };
        // (used there, by the callee's drop of it, so its loans are live while the arguments are made)
        if let Some(h) = consumed_holder {
            self.bk_drop_held(&[h], SP);
            self.bk_ev(borrowck::Ev::Def(h, vec![]));
            self.bk_consume_tail_receiver(recv);
        }
        self.bk.store_args = stores0;
        self.rg_took_call(e);
        if into_recv {
            let mut srcs = self.bk_frame_end();
            if matches!(recv_ty, Ty::Ref(true, _)) {
                self.retain_receiver_sources(id, &args, &mut srcs);
            }
            // (a `&self` receiver is used at the call, after the arguments: what it holds is live while they are
            // made, as rustc's reborrow of it is (a `&mut self` one's two-phase borrow is activated there))
            if matches!(recv_ty, Ty::Ref(false, _)) && recv_is_place {
                self.bk_acc(recv, borrowck::Acc::Read);
            }
            self.bk_flow_into(recv, &srcs);
        }
        // (the arguments' and the reservation's loans end at the call, before a `&mut self` borrow is taken)
        if bk_op_temp {
            self.bk_call_temps_end(t0);
        }
        self.bk_push(bk_late);
        if method == "map_err" && r.is_ok() && self.bk_on()
            && self.std_struct_name(sid) == "Result"
            && self.prog.sigs[id as usize].impl_trait.is_none()
            && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.std_items_from)
            && let [callback] = margs.as_slice()
            && let Some(captures) = self.bk.cap_loans.get(&(strip_paren(callback) as *const Expr as usize))
        {
            self.bk.result_error_captures.insert(e as *const Expr as usize, captures.clone());
        }
        if r.is_ok() && self.bk_on() && method == "filter_map"
            && self.prog.names[id as usize] == "Iterator::filter_map"
            && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.std_items_from)
            && let [callback] = margs.as_slice()
            && let Some(loans) = self.bk.cap_loans.get(&(strip_paren(callback) as *const Expr as usize))
        {
            let loans: Vec<u32> = loans.iter().copied()
                .filter(|loan| self.bk.confined.contains_key(loan) && !self.bk.confined_as.contains_key(loan))
                .collect();
            if !loans.is_empty() {
                self.bk.filter_map_callback_loans.insert(e as *const Expr as usize, loans);
            }
        }
        if r.is_ok() && self.bk_on() && method == "next"
            && self.std_struct_name(sid) == "FilterMap"
            && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.std_items_from)
            && self.prog.sigs[id as usize].impl_trait.as_deref() == Some("Iterator")
            && let Some(loans) = self.bk.filter_map_callback_loans.remove(&(strip_paren(recv) as *const Expr as usize))
        {
            // These loans keep the callback alive through the call, then end before its item is used.
            self.bk_exclude_call_result_loans(e, recv_mark, loans);
        } else if r.is_ok() && self.rg.on && !recv_is_place && !via_deref && margs.is_empty()
            && let Some(loan) = self.bk_unused_temporary_receiver_loan(recv, e, id)
        {
            self.bk_exclude_call_result_loans(e, recv_mark, vec![loan]);
            // An initializer that holds references can otherwise extend this temporary
            // to the end of the block. Its destructor belongs at the end of the statement.
            if let Some(flag) = recv_temp
                && let Some(owner) = self.temps.iter_mut().rev().find(|owner| owner.flag == flag)
            {
                owner.extendable = false;
            }
        }
        r
    }

    /// `thread::spawn(|| ..)`: the closure must own what it uses (E0373) and be Send (see not_send)
    /// Whether `x.m()` with x: t takes `&mut self` (a method of t's, or a builtin one of a slice / str that changes it)
    /// `w.m()` with w (through references and boxes) of the program's struct with a `DerefMut` and no method m of its
    /// own, where the method m of what it derefs to (through further derefs) takes `&mut self`: the references and boxes
    /// to go through, and the deref's target
    pub(crate) fn deref_mut_recv(&self, t: Ty, m: &str) -> Option<(usize, Ty)> {
        let (mut t, mut refs) = (t, 0);
        while let Ty::Ref(_, i) | Ty::Box(i) = t {
            t = *i;
            refs += 1;
        }
        let Ty::Struct(sid) = t else { return None };
        // (the cheap test first: most structs have no `DerefMut`)
        if !self.prog.deref_mut_of.contains(&self.prog.base_of(sid)) || self.prog.method(sid, "deref_mut").is_none() {
            return None;
        }
        let base = self.prog.base_of(sid);
        if !self.prog.struct_item.get(base as usize).is_some_and(|&i| i < self.prog.prelude_from) || self.prog.is_placeholder(sid) {
            return None;
        }
        if self.prog.self_method(sid, m).is_some() || self.prog.self_default_method(sid, m).is_some() {
            return None;
        }
        // (a method of an impl for a reference to it (`impl RefTouch for &mut W`) with a reference receiver: the
        // probe reaches it by autoref before it derefs)
        if refs > 0 && self.prog.method(sid, &format!("__ref_{m}")).is_some() {
            return None;
        }
        let deref_target = |sid: u32| -> Option<Ty> {
            let did = self.prog.method(sid, "deref")?;
            let Ty::Ref(_, i) = self.prog.sigs[did as usize].ret else { return None };
            let args: Vec<Option<Ty>> = self.prog.structs[sid as usize].args.iter().map(|&a| Some(a)).collect();
            Some(self.prog.partial_subst(*i, &args))
        };
        let target = deref_target(sid)?;
        // (not to an unsized one: a slice's or a str's, which the rewrite to `t.deref_mut().m()` above takes)
        if self.prog.has_param(target) || matches!(target, Ty::Slice(_) | Ty::Str | Ty::Dyn(_)) {
            return None;
        }
        // (the type m is found on: through the target's own derefs. Not a type the derefs came through already: a
        // struct whose `deref` gives itself (E0055 when m is on none of them))
        let mut at = target;
        let mut seen = vec![t];
        for _ in 0..8 {
            if seen.contains(&at) {
                return None;
            }
            seen.push(at);
            match at {
                // (nor past a Vec's or a String's builtin `drain`, `__drain` once lowered: not to the slice a Vec derefs
                // to, `g.drain(..)` of a guard of the program's (tokio's parking_lot wrapper's, #743))
                Ty::Struct(s) if self.prog.self_method(s, m).is_none() && self.prog.self_default_method(s, m).is_none() && self.guard_of(at).is_none()
                    && !(m == "drain" && self.prog.method(s, "__drain").is_some()) => match deref_target(s) {
                    Some(n) => at = n,
                    None => break,
                },
                _ => break,
            }
        }
        // (a program's struct without m: none of the prelude's `&mut self` methods takes_mut_self knows by name is its)
        if let Ty::Struct(s) = at {
            let user = self.prog.struct_item.get(self.prog.base_of(s) as usize).is_some_and(|&i| i < self.prog.prelude_from);
            if user && self.prog.self_method(s, m).is_none() && self.prog.self_default_method(s, m).is_none() {
                return None;
            }
        }
        self.takes_mut_self(at, m).then_some((refs, target))
    }

    pub(crate) fn takes_mut_self(&self, t: Ty, m: &str) -> bool {
        let t = self.strip_refs(t);
        if let Ty::Struct(ts) = t {
            if let Some(id) = self.prog.self_method_of(ts, m).or_else(|| self.prog.self_default_method(ts, m)) {
                return matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(true, _)));
            }
            // (`drain`, a Vec's or a String's: `__drain(&mut self, ..)` once lowered, so `g.drain(..)` of a RefMut's
            // is through `&mut *g` (mir/mir_drop_order.rs))
            if m == "drain" {
                if let Some(id) = self.prog.method(ts, "__drain") {
                    return matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(true, _)));
                }
            }
        }
        // (a trait's method of a primitive type's (`impl Inc for i32 { fn inc(&mut self) }`): through `&mut *g`,
        // or it changes a copy)
        if let Some(id) = self.prog.prim_self_method(t, m) {
            if matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(true, _))) {
                return true;
            }
        }
        matches!(
            m,
            "sort" | "sort_unstable" | "sort_by" | "sort_by_key" | "sort_unstable_by" | "sort_unstable_by_key" | "sort_by_cached_key"
                | "reverse" | "swap" | "fill" | "iter_mut" | "copy_from_slice" | "clone_from_slice" | "rotate_left" | "rotate_right"
                | "as_mut_ptr" | "as_mut_slice" | "as_mut_str" | "first_mut" | "last_mut" | "get_mut" | "split_at_mut" | "chunks_mut"
                | "chunks_exact_mut" | "rchunks_mut" | "rchunks_exact_mut" | "align_to_mut" | "as_chunks_mut" | "as_rchunks_mut" | "first_chunk_mut" | "last_chunk_mut" | "split_first_mut" | "split_last_mut" | "split_mut" | "make_ascii_uppercase" | "make_ascii_lowercase"
        )
    }

    /// The method `name` a placeholder's bounds' traits declare (Program::placeholder)
    fn inclusive_range_len(&mut self, data: Value, offset: i32, sid: u32, elem: Ty) -> R<V> {
        let read_field = |cx: &mut Self, field| {
            let (ty, field_offset) = cx.prog.field(sid, field).unwrap();
            cx.b.ins().load(clif_ty(ty).unwrap(), mf(), data, offset + field_offset as i32)
        };
        let start = read_field(self, "start");
        let end = read_field(self, "end");
        let done = read_field(self, "done");
        let extend = |cx: &mut Self, value| {
            if elem.signed() { cx.b.ins().sextend(types::I64, value) } else { cx.b.ins().uextend(types::I64, value) }
        };
        let start = extend(self, start);
        let end = extend(self, end);
        let reversed = self.b.ins().icmp(IntCC::SignedGreaterThan, start, end);
        let empty = self.b.ins().bor(done, reversed);
        let distance = self.b.ins().isub(end, start);
        let len = self.b.ins().iadd_imm_s(distance, 1);
        let zero = self.b.ins().iconst(types::I64, 0);
        let size = self.b.ins().select(empty, zero, len);
        Ok((Some(size), Ty::Usize))
    }

    pub(crate) fn placeholder_method(&self, sid: u32, name: &str) -> Option<u32> {
        if !self.prog.is_placeholder(sid) {
            return None;
        }
        let bounds = self.prog.structs[sid as usize].placeholder.as_ref()?;
        self.method_in_bounds(bounds, name).or_else(|| {
            self.prog.blanket_method(name)?;
            let mut candidates = super::bound_method_candidates(self.prog, bounds, name);
            let (id, _) = candidates.next()?;
            candidates.all(|(other, _)| other == id).then_some(id)
        })
    }

    /// Whether a bound of placeholder `receiver`, or a supertrait of one, may give a method `name`: rustc's probe takes
    /// it where a trait the receiver does not implement has one of the name too (chrono's `self.offset.fmt(f)` of
    /// `Tz::Offset: Offset` with `trait Offset: fmt::Debug`, beside serde's `impl<T: Visitor> Expected for T`). A trait
    /// zustc's table leaves out is taken by its methods' names where std's is known, as giving it otherwise
    fn bounds_may_give(&self, receiver: Ty, name: &str) -> bool {
        let Ty::Struct(sid) = receiver else { return false };
        let Some(bounds) = self.prog.structs[sid as usize].placeholder.as_ref() else { return false };
        let mut seen: Vec<String> = vec![];
        let mut stack: Vec<String> = bounds.clone();
        while let Some(b) = stack.pop() {
            let b = b.trim().trim_start_matches('?');
            if b.starts_with('\'') {
                continue;
            }
            let tr = b.split('<').next().unwrap_or(b).trim();
            let short = tr.rsplit("::").next().unwrap_or(tr).to_string();
            if seen.contains(&short) {
                continue;
            }
            seen.push(short.clone());
            let decls = self.prog.traits.get(tr).or_else(|| self.prog.traits.get(short.as_str())).or_else(|| {
                let tail = format!("::{short}");
                self.prog.traits.iter().find(|(k, _)| k.ends_with(&tail)).map(|(_, v)| v)
            });
            let gives = match decls {
                Some(ds) => ds.iter().any(|&d| self.prog.names[d as usize].rsplit("::").next() == Some(name)),
                None => match short.as_str() {
                    "Sized" | "Send" | "Sync" | "Unpin" | "Copy" | "Eq" => false,
                    "Debug" | "Display" | "LowerHex" | "UpperHex" | "Octal" | "Binary" | "LowerExp" | "UpperExp" | "Pointer" => name == "fmt",
                    "Clone" => matches!(name, "clone" | "clone_from"),
                    "PartialEq" => matches!(name, "eq" | "ne"),
                    "PartialOrd" => matches!(name, "partial_cmp" | "lt" | "le" | "gt" | "ge"),
                    "Ord" => matches!(name, "cmp" | "max" | "min" | "clamp"),
                    "Hash" => matches!(name, "hash" | "hash_slice"),
                    "Default" => name == "default",
                    _ => true,
                },
            };
            if gives {
                return true;
            }
            if let Some(supers) = self.prog.trait_supers.get(tr).or_else(|| self.prog.trait_supers.get(short.as_str())) {
                stack.extend(supers.iter().cloned());
            }
            // (std's supertraits: Ord's PartialOrd and Eq, Eq's PartialEq, PartialOrd's PartialEq, Copy's Clone)
            let std_supers: &[&str] = match short.as_str() {
                "Ord" => &["PartialOrd", "Eq"],
                "Eq" | "PartialOrd" => &["PartialEq"],
                "Copy" => &["Clone"],
                _ => &[],
            };
            stack.extend(std_supers.iter().map(|s| s.to_string()));
        }
        false
    }

    fn rigid_trait_receiver_error(&self, receiver: Ty, tr: &str) -> Option<String> {
        if !self.env_rigid || !self.prog.is_placeholder_ty(receiver)
            || !self.prog.tdb.user.contains(tr) || self.prog.targ_traits.contains(tr)
            || !self.prog.tdb.excludes_rigid(self.prog, receiver, tr)
        {
            return None;
        }
        let message = crate::traits::not_held(&crate::traits::display_ty(self.prog, receiver), tr);
        Some(format!("{message} {}", super::RIGID_UFCS_BOUND))
    }

    pub(crate) fn method_in_bounds(&self, bounds: &[String], name: &str) -> Option<u32> {
        // (a trait of a module is known by its path: `m::Tr` for a bound written `Tr`)
        let decls = |tr: &str| -> Option<&Vec<u32>> {
            self.prog.traits.get(tr).or_else(|| {
                let tail = format!("::{tr}");
                self.prog.traits.iter().find(|(k, _)| k.ends_with(&tail)).map(|(_, v)| v)
            })
        };
        // (`&Trait`: a where clause's on a reference to the parameter, the session's. Its Self is the reference: only
        // a `&self` method is taken so, whose receiver is the parameter's reference either way (a `self` one would
        // move the parameter out of it, a `&mut self` one borrow it mutably))
        bounds.iter().find_map(|b| {
            let tr = b.split('<').next().unwrap_or(b).trim();
            let by_ref = tr.starts_with('&');
            decls(tr.trim_start_matches('&'))?.iter().copied().find(|&d| self.prog.names[d as usize].rsplit("::").next() == Some(name) && (!by_ref || self.prog.recv_code(d) == 1))
        })
    }

    /// The target of a placeholder's bound of a conversion trait the prelude declares by name only (`AsRef<X>`, `AsMut<X>`,
    /// `Borrow<X>`, `BorrowMut<X>`) whose method fn id is: X
    fn name_only_conv(&self, sid: u32, id: u32) -> Option<Ty> {
        let tr = match self.prog.names[id as usize].as_str() {
            "AsRef::as_ref" => "AsRef",
            "AsMut::as_mut" => "AsMut",
            "Borrow::borrow" => "Borrow",
            "BorrowMut::borrow_mut" => "BorrowMut",
            _ => return None,
        };
        if !self.prog.item_of.get(id as usize).copied().flatten().is_some_and(|i| i >= self.prog.prelude_from) {
            return None;
        }
        match self.placeholder_bound_targs(sid, tr)?.as_slice() {
            [Some(x)] => Some(*x),
            _ => None,
        }
    }

    /// The type arguments the bound of placeholder sid on trait tr writes (`FnLike<&'a isize, u8>`: `&isize`, `u8`),
    /// each None where it is not a type this function knows
    pub(crate) fn placeholder_bound_targs(&self, sid: u32, tr: &str) -> Option<Vec<Option<Ty>>> {
        let bs = self.prog.structs[sid as usize].placeholder.as_ref()?;
        let short = tr.split('<').next().unwrap_or(tr).trim();
        let short = short.rsplit("::").next().unwrap_or(short);
        let mut of = bs.iter().filter(|b| {
            let n = b.split('<').next().unwrap_or(b).trim();
            n == short || n.rsplit("::").next() == Some(short)
        });
        let b = of.next()?;
        // (two bounds of the trait: which one a call takes is its arguments', not known here)
        if of.next().is_some() || !b.contains('<') {
            return None;
        }
        let f = crate::parse::parse_file(&format!("type __B = dyn {b};")).ok()?;
        let Some(crate::parse::ItemKind::Type(_, _, _, Some(crate::parse::Ty::Dyn(dbs)))) = f.items.first().map(|i| &i.kind) else { return None };
        let Some(crate::parse::Bound::Trait(_, p)) = dbs.first() else { return None };
        let seg = p.segs.last()?;
        Some(seg.args.iter().filter_map(|a| match a {
            crate::parse::GArg::Ty(t) => Some(self.parse_ty(t).ok()),
            _ => None,
        }).collect())
    }

    /// `thread::spawn`, or the prelude's `Builder::spawn` (not a program's own `Builder`'s): the closure it is given
    /// runs on another thread, so its captures must be Send and held by value, and its value Send
    fn spawns(&self, id: u32) -> bool {
        match self.prog.names.get(id as usize).map(|n| n.as_str()) {
            Some("__core_spawn") => true,
            Some("Builder::spawn" | "__p_Builder::spawn") => self.prog.item_of.get(id as usize).copied().flatten().is_some_and(|i| i >= self.prog.prelude_from),
            _ => false,
        }
    }

    /// fn_item_method_error: a method call on a fn item whose method is that of an impl for a fn pointer type (or of
    /// that impl's trait, a default), or asks of Self a trait that only impls for fn pointer types give
    #[cold]
    #[inline(never)]
    fn fn_item_method_error(&self, id: u32, ft: Ty, method: &str) -> R<()> {
        let sg = &self.prog.sigs[id as usize];
        let shown = format!("fn item `{}`", self.prog.tn(ft));
        let short = |b: &str| b.split('<').next().unwrap_or(b).trim().rsplit("::").next().unwrap_or("").to_string();
        let only_fnptr = |tr: &str| self.prog.fnptr_impls.iter().any(|(_, t)| t == tr) && !self.prog.blanket_traits.contains(tr);
        if matches!(sg.self_ty, Some(Ty::Fn(_))) || sg.self_ty.is_none() && sg.trait_of.as_deref().is_some_and(|t| only_fnptr(&short(t))) {
            return err(SP, format!("no method named `{method}` found for {shown} in the current scope (E0599)"));
        }
        if let Some((_, bs)) = sg.generics.first() {
            if let Some(b) = bs.iter().find(|b| only_fnptr(&short(b))) {
                return err(SP, format!("the trait bound `{}: {}` is not satisfied (E0277): a fn item is not a fn pointer", self.prog.tn(ft), b.trim()));
            }
        }
        Ok(())
    }

    /// A spawned closure given as a value, not written in the call (`spawn(f)`, `spawn({ move || .. })`,
    /// `spawn(if c { f } else { g })`): checked by its type t once the call's arguments are evaluated. Its captures (the
    /// fields of its type) run on the other thread just the same: one held by reference may be outlived (E0373), and
    /// each must be Send (E0277)
    fn check_spawn_value(&self, c: &Expr, t: Ty) -> R<()> {
        if let Ty::Struct(sid) = t {
            let cd = self.prog.closure_of_struct.get(&self.prog.base_of(sid)).and_then(|f| self.prog.closures.get(f));
            if let Some(cd) = cd {
                if let Some(k) = cd.moved.iter().position(|m| !m) {
                    let n = &cd.captures[k];
                    return Err(self.at(value_pos(c), format!("closure may outlive the current function, but it borrows `{n}`, which is owned by the current function")));
                }
            }
        }
        if not_send(self.prog, t) {
            let bad = match t {
                Ty::Struct(sid) => self.prog.structs[sid as usize].fields.iter().map(|f| f.1).find(|&f| not_send(self.prog, f)),
                _ => None,
            };
            return Err(self.at(value_pos(c), format!("`{}` cannot be sent between threads safely", self.prog.tn(bad.unwrap_or(t)))));
        }
        Ok(())
    }

    /// A closure written in a spawn call: its free variables, before the call is evaluated (one given as a value is
    /// check_spawn_value's, after)
    fn check_spawn_closure(&self, c: &Expr) -> R<()> {
        let Expr::Closure(mv, _, _, _, cpos) = strip_paren(c) else {
            return Ok(());
        };
        for n in crate::ast_closure::free_vars(strip_paren(c)) {
            let Some((_, t)) = self.lookup(&n) else { continue };
            if not_send(self.prog, t) {
                return Err(self.at(*cpos, format!("`{}` cannot be sent between threads safely", self.prog.tn(t))));
            }
            if !*mv
                && !crate::ast_closure::moves_capture_by(strip_paren(c), std::slice::from_ref(&n), &|p, _| borrowck::pat_moves(self.prog, p, t, 0))
                && !self.typed_capture_move(strip_paren(c), &n, t)
            {
                return Err(self.at(*cpos, format!("closure may outlive the current function, but it borrows `{n}`, which is owned by the current function")));
            }
        }
        Ok(())
    }

    /// An `async` block given for a type parameter the callee bounds by 'static (`spawn(async { .. })` with `F: Future
    /// + 'static`): its future holds what the block captures by reference, so a borrow of a local (not of what a
    /// reference points to, whose region the region check follows) cannot be 'static (E0373 at the block, as rustc;
    /// issue-78938-async-block.rs). Once the arguments are lowered: their capture loans (Bk::cap_loans). Not of a
    /// local that is a reference: a capture of it may be of what it points to (`s.len()` of an `s: &'static str`
    /// reborrows `*s`, which may be 'static). Of a local that is not `Copy`, only where the block's every use of it
    /// borrows it (async_block_borrows: the capture analysis may take a use that moves it, `for x in v` or `s + ".."`,
    /// for a borrow). An `async move` block's captures: rg_static_async_block, at the call (sp)
    fn check_static_async_block(&mut self, sig: &crate::program::FnSig, args: &[&Expr], skip: usize, sp: Sp) -> R<()> {
        for (a, &pt) in args.iter().zip(&sig.params[skip.min(sig.params.len())..]) {
            let Ty::Param(k) = pt else { continue };
            let Some(c @ Expr::Closure(mv, _, _, body, cpos)) = borrowck::async_block_closure(a) else { continue };
            let Some((n, bs)) = sig.generics.get(k as usize) else { continue };
            let stat = bs.iter().any(|b| b.trim() == "'static") || sig.regions.as_deref().is_some_and(|r| r.ty_outlives.iter().any(|(g, x)| g == n && *x == crate::types::R_STATIC));
            if !stat {
                continue;
            }
            if *mv {
                self.rg_static_async_block(c, sp);
                continue;
            }
            for &ln in self.bk.cap_loans.get(&(c as *const Expr as usize)).into_iter().flatten() {
                let lo = &self.bk.loans[ln as usize];
                let l = &self.bk.locals[lo.place.local as usize];
                if lo.place.owned_len_pub() == lo.place.proj.len() && !matches!(l.ty, Ty::Ref(..)) && (l.copy || async_block_borrows(body, &l.name) == Some(true)) {
                    let name = borrowck::path_str(&self.bk.locals, &borrowck::BPlace { local: lo.place.local, proj: vec![] });
                    if name != borrowck::TEMP {
                        return Err(self.at(*cpos, format!("async block may outlive the current function, but it borrows `{name}`, which is owned by the current function (E0373)")));
                    }
                }
            }
        }
        Ok(())
    }

    /// A closure body (inputs, body) that is a call of the program's `async fn` passing one of the closure's parameters
    /// whose bound type (bps) is a reference, where the future borrows from that argument (SigSyn::ret_from: an `async
    /// fn`'s future holds every parameter with a lifetime): where the call is
    fn async_result_holds_param(&self, inputs: &[(Pat, Option<crate::parse::Ty>)], body: &Expr, bps: &[Ty]) -> Option<Sp> {
        let tail = match strip_paren(body) {
            Expr::Block(_, _, b) => match b.stmts.as_slice() {
                [Stmt::Expr(e, false)] => e,
                _ => return None,
            },
            e => e,
        };
        let Expr::Call(f, args) = strip_paren(tail) else { return None };
        let fid = self.fn_item(f)?;
        let user = self.prog.item_of.get(fid as usize).copied().flatten().is_some_and(|i| i < self.prog.prelude_from);
        let fs = &self.prog.sigs[fid as usize];
        if !user || !matches!(fs.ret, Ty::Struct(s) if self.prog.is_async_fut(s)) || fs.ret_from >> 63 & 1 == 0 {
            return None;
        }
        args.iter().enumerate().take(62).any(|(i, a)| {
            let Expr::Path(None, p) = strip_paren(a) else { return false };
            let j = inputs.iter().position(|(pat, _)| matches!(pat, Pat::Ident(false, _, n, None) if p.segs.len() == 1 && *n == p.segs[0].name));
            fs.ret_from >> i & 1 == 1 && j.is_some_and(|j| matches!(bps.get(j), Some(Ty::Ref(..))))
        }).then(|| super::borrowck::pos(tail))
    }

    /// Whether the capture's use moves it once its type is known.
    pub(crate) fn typed_capture_move(&self, closure: &Expr, name: &String, ty: Ty) -> bool {
        matches!(ty, Ty::Struct(_))
            && crate::ast_closure::moves_capture_places(closure, std::slice::from_ref(name), &|expr, names, _| {
                !names.is_empty() && self.call_moves_capture(expr, name)
            })
            || self.prog.capture_moves_by_value(closure, name, ty)
    }

    /// std's `AsMut<str>` of `recv.as_mut()`: `recv.as_mut_str()` of a String, `&mut *recv` of a str (through `&mut`
    /// references only; not a program's own type named String)
    pub(crate) fn as_mut_of_text(&self, recv: &Expr) -> Option<Expr> {
        let mut t = self.peek(recv)?;
        let mut derefs = 0;
        while let Ty::Ref(m, i) = t {
            if !m {
                return None;
            }
            derefs += 1;
            t = *i;
        }
        // (a program's own `as_mut` of the type, `impl Len for str { fn as_mut(&self) -> usize }`: on the place itself,
        // `(*s).as_mut()` / `t.as_mut()`, rustc's lookup takes it (its `&self` before AsMut's `&mut self`); through
        // `&mut`, AsMut's `self: &mut str` comes first)
        if derefs == 0 {
            let own = match t {
                Ty::Struct(sid) => self.prog.method(sid, "as_mut"),
                Ty::Str => self.prog.prim_method(Ty::Str, "as_mut"),
                _ => None,
            };
            if own.is_some() {
                return None;
            }
        }
        match t {
            Ty::Struct(sid) if self.std_struct_name(sid) == "String" => Some(mcall(paren(recv.clone()), "as_mut_str", vec![])),
            Ty::Str => {
                let mut e = paren(recv.clone());
                for _ in 0..derefs {
                    e = paren(Expr::Unary("*".into(), Box::new(e), crate::parse::Span::default()));
                }
                Some(Expr::Ref(true, Box::new(e)))
            }
            _ => None,
        }
    }

    /// The name of std's (the prelude's) struct sid's base, "" for a program's own type (`struct String` of its own)
    pub(crate) fn std_struct_name(&self, sid: u32) -> &str {
        let b = self.prog.base_of(sid);
        if self.prog.struct_item.get(b as usize).is_some_and(|&i| i >= self.prog.prelude_from) {
            self.prog.structs[b as usize].name.as_str()
        } else {
            ""
        }
    }

    /// An explicit expected result can name a user-defined AsRef target for a slice, array, or str.
    fn sequence_as_ref_impl(&self, recv: &Expr, expected: Ty) -> Option<(u32, Expr)> {
        if self.explicit_trait.as_ref().is_some_and(|(method, tr)| method == "as_ref" && tr != "AsRef") {
            return None;
        }
        let receiver = self.peek(recv)?;
        let source = self.strip_refs(receiver);
        let method = match source {
            Ty::Slice(_) => "__slice::as_ref",
            Ty::Array(..) => "__array::as_ref",
            Ty::Str => "str::as_ref",
            _ => return None,
        };
        let id = self.trait_candidate_where(method, "AsRef", |id| {
            let sig = &self.prog.sigs[id as usize];
            let mut args = vec![None; sig.generics.len()];
            sig.has_self && sig.self_ty.is_some_and(|ty| self.prog.match_ty_exact(ty, source, &mut args))
                && self.prog.partial_subst(sig.ret, &args) == expected
                && self.prog.impl_bounds_hold(id, source)
        })?;
        let (arg, _) = self.borrow_as(recv, receiver, source, source)?;
        Some((id, arg))
    }

    /// 組み込みの AsRef (`s.as_ref()` → `s.as_bytes()` / `&s[..]`)。受け手が as_ref を持つ構造体 (Option など) なら None
    pub(crate) fn as_ref_rewrite(&self, recv: &Expr, expected: Option<Ty>) -> Option<Expr> {
        // (std's Cow: its one AsRef is `AsRef<T>` of `Cow<'_, T>`, what it derefs to (the prelude's `Cow<T>` for a
        // `Cow<[T]>`, `__CowStr` for a `Cow<str>`): `c.deref()`, regex's `self.as_ref().replace_append(..)`)
        if let Some(Ty::Struct(sid)) = self.peek(recv).map(|t| self.strip_refs(t)) {
            let b = self.prog.base_of(sid);
            let prelude = self.prog.struct_item.get(b as usize).is_some_and(|&i| i >= self.prog.prelude_from);
            if prelude && matches!(self.prog.structs[b as usize].name.as_str(), "Cow" | "__CowStr") {
                return Some(mcall(paren(recv.clone()), "deref", vec![]));
            }
        }
        let (target, is_string, seq) = self.as_ref_target(recv, expected)?;
        let r = paren(recv.clone());
        // (a `&&str` (an `AsRef<str>` instance at `&str`, through `iter()`): the `&str` it points to, `*x`)
        let mut refs = 0;
        let mut t = self.peek(recv)?;
        while let Ty::Ref(_, i) = t {
            refs += 1;
            t = *i;
        }
        // (a Vec's `AsRef<Vec<T>>`: `&*v` through the receiver's references, `&**r` of an `r: &&Vec<T>`)
        if target == "Vec" {
            let mut x = r;
            for _ in 0..refs {
                x = paren(Expr::Unary("*".into(), Box::new(x), Default::default()));
            }
            return Some(Expr::Ref(false, Box::new(x)));
        }
        if target == "str" && t == Ty::Str && refs >= 2 {
            let mut x = r;
            for _ in 1..refs {
                x = paren(Expr::Unary("*".into(), Box::new(x), Default::default()));
            }
            return Some(x);
        }
        Some(if target == "str" {
            if is_string {
                mcall(r, "as_str", vec![])
            } else if self.is_path_buf(t) {
                mcall(r, "as_path", vec![])
            } else { Expr::Ref(false, Box::new(Expr::Index(Box::new(r), Box::new(Expr::Range(None, None, false)), Default::default()))) }
        } else if !seq {
            mcall(r, "as_bytes", vec![])
        } else {
            Expr::Ref(false, Box::new(Expr::Index(Box::new(r), Box::new(Expr::Range(None, None, false)), Default::default())))
        })
    }

    pub(crate) fn lower_borrow(&mut self, lowered: &Expr, call: &Expr, expected: Option<Ty>) -> R<V> {
        let result = self.expr(lowered, expected)?;
        let key = call as *const Expr as usize;
        if self.rg_on() {
            if let Some(tree) = self.rt_expr(lowered) {
                self.rg.calls.insert(key, tree);
            }
        }
        if let Expr::Ref(_, place) = lowered {
            let position = &**place as *const Expr as usize;
            if let Some(&loan) = self.bk.deref_loan.get(&position).or_else(|| self.bk.loan_of.get(&position)) {
                self.bk.loan_of.insert(key, loan);
            }
        }
        Ok(result)
    }

    /// `recv.borrow()` by std's Borrow impls, and the `&Q` it is: `T: Borrow<T>` and `&T: Borrow<T>` (recv itself, as
    /// a `&Q`), `String: Borrow<str>` (`recv.as_str()`), and arrays and vectors borrowed as slices. Q is what the expected
    /// type `&Q` says, or the bound `K: Borrow<Q>` of the function on the type parameter the receiver is declared with
    /// (equivalent's `PartialEq::eq(self, key.borrow())` of `key: &K`, with `K = String` and `Q = str`). None where a
    /// `borrow` of the program's own may be the one called (a RefCell's, `impl MyBorrow for u32`), or a Q none of these
    /// give: as before. Only where std's Borrow is in scope (rustc's E0599 else, no method `borrow`): imported
    /// (Program::borrow_imported), named by the call (`named`: `Borrow::borrow(&s)`), or by a bound of the type
    /// parameter the receiver is declared with (`K: std::borrow::Borrow<str>`, which rustc's lookup takes whatever is
    /// imported)
    pub(crate) fn borrow_rewrite(&self, recv: &Expr, expected: Option<Ty>, named: bool) -> Option<(Expr, Ty)> {
        // (a local's type as it is bound, `key: &K`: a copy of the path made by a rewrite (`PartialEq::eq(self,
        // key.borrow())` as `==`) is not one peek knows in an inlined body)
        let name = match strip_paren(recv) {
            Expr::Path(None, rp) => ident_of(rp),
            _ => None,
        };
        // (the type parameter the receiver is declared with, `key: &K`: the fn's own parameter, its binding the
        // outermost one, not a `let key = ..` shadowing it (bound_method_call's check))
        let declared = name
            .filter(|&n| self.scopes.iter().rposition(|s| s.iter().any(|b| b.0 == n)) == Some(0))
            .and_then(|n| self.generic_args.iter().find(|a| a.0 == n))
            .map(|a| a.1.as_str());
        // (its bounds' Borrow, by the trait's last segment: `K: Borrow<str>`, `K: std::borrow::Borrow<str>`; the
        // argument's text)
        let borrow_bound = declared.and_then(|dn| {
            let (_, bs) = self.prog.sigs.get(self.root as usize)?.generics.iter().find(|(pn, _)| pn == dn)?;
            bs.iter().find_map(|b| {
                let b: String = b.chars().filter(|c| !c.is_whitespace()).collect();
                let (tr, rest) = b.split_once('<')?;
                (tr.rsplit("::").next() == Some("Borrow")).then(|| rest.strip_suffix('>').map(str::to_string)).flatten()
            })
        });
        // (or any of the fn's parameters bounded by Borrow, written as a path (`P: core::borrow::Borrow<Properties>`),
        // which puts the trait's method in scope for its values: `for p in props { p.borrow() }` of `I:
        // IntoIterator<Item = P>` (regex-syntax's `Properties::union`))
        let any_bound = || {
            self.prog.sigs.get(self.root as usize).is_some_and(|sg| {
                sg.generics.iter().any(|(_, bs)| bs.iter().any(|b| b.split('<').next().is_some_and(|tr| tr.trim().rsplit("::").next() == Some("Borrow"))))
            })
        };
        if self.user_code && !named && !self.prog.borrow_imported && borrow_bound.is_none() && !any_bound() {
            return None;
        }
        // (and of a local dereferenced, `(*k).borrow()` with `k: &K`: the local's type as it is bound, one reference
        // off, which peek of a body's instance may not give)
        let deref_local = match strip_paren(recv) {
            Expr::Unary(op, x, _) if op == "*" => match strip_paren(x) {
                Expr::Path(None, xp) => ident_of(xp).and_then(|n| self.lookup(n)).and_then(|l| match l.1 {
                    Ty::Ref(_, i) => Some(*i),
                    _ => None,
                }),
                _ => None,
            },
            _ => None,
        };
        let t = name.and_then(|n| self.lookup(n)).map(|x| x.1).or(deref_local).or_else(|| self.peek(recv))?;
        let base = self.strip_refs(t);
        if named && let (Ty::Ref(_, source), Some(Ty::Ref(false, target))) = (t, expected) && source == target {
            // Borrow::borrow on &T can use the reflexive impl regardless of other methods named borrow.
            return self.borrow_as(recv, t, base, *target);
        }
        if let Ty::Struct(sid) = base {
            if self.prog.method(sid, "borrow").is_some() {
                return None;
            }
        }
        // (a method `borrow` of the program's that may be the receiver's: of an impl for its type, or a blanket impl's or
        // a trait's default (with a body: a trait's declaration alone is no method). std's Borrow is not in the
        // prelude, so rustc's lookup finds the program's)
        let prog = self.prog;
        let own = prog.fns_named("borrow").is_some_and(|fs| {
            fs.iter().any(|&c| {
                let s = &prog.sigs[c as usize];
                s.has_self
                    && s.has_body
                    && prog.item_of.get(c as usize).copied().flatten().is_some_and(|i| i < prog.prelude_from)
                    && match s.self_ty {
                        Some(Ty::Param(_)) | None => true,
                        Some(st) => {
                            let st = self.strip_refs(st);
                            st == base || matches!((st, base), (Ty::Struct(a), Ty::Struct(b)) if prog.base_of(a) == prog.base_of(b))
                        }
                    }
            })
        });
        if own {
            return None;
        }
        // (the bound of the type parameter the receiver is declared with, `key: &K` with `K: Borrow<Q>`: not another
        // parameter's that has the same type in this instance)
        let inst = |pn: &str| self.env.params.iter().find(|(n, _)| n == pn).map(|p| p.1);
        let resolve_target = |text: &str| {
            inst(text).or_else(|| self.resolve_body_ty(&crate::ast_summary::ty_of_text(text, None)?).ok())
        };
        let bound = borrow_bound.as_deref().and_then(resolve_target);
        let wanted = match expected {
            Some(Ty::Ref(false, q)) => Some(*q),
            _ => None,
        };
        // (the expected type first; for a receiver of a bounded parameter, only where it is one of the two impls the
        // bound leaves, its target or the parameter itself (`K: Borrow<K>`): else it is a guess from the call around
        // it, `&&str` for `self.cmp(key.borrow())` with `self: &str`)
        let wanted = match (declared, bound) {
            (Some(dn), Some(bq)) => wanted.filter(|&w| w == bq || Some(w) == inst(dn)),
            _ => wanted,
        };
        // (a receiver not declared with the parameter, `for p in it { p.borrow() }` of `I: IntoIterator<Item = P>,
        // P: Borrow<Properties>` (regex-syntax's `Properties::union`): the Borrow bound of the fn's parameter whose
        // instance its type is)
        let bound = bound.or_else(|| {
            if declared.is_some() {
                return None;
            }
            let gens = &self.prog.sigs.get(self.root as usize)?.generics;
            gens.iter().find_map(|(pn, bs)| {
                let it = inst(pn)?;
                if it != t && self.strip_refs(it) != base {
                    return None;
                }
                bs.iter().find_map(|b| {
                    let b: String = b.chars().filter(|c| !c.is_whitespace()).collect();
                    let (tr, rest) = b.split_once('<')?;
                    if tr.rsplit("::").next() != Some("Borrow") {
                        return None;
                    }
                    let x = rest.strip_suffix('>')?;
                    resolve_target(x)
                })
            })
        });
        // (and else std's reflexive `impl<T: ?Sized> Borrow<T> for T`, which every type has: `(*k).borrow() == key` of
        // a `K: Borrow<Q>` in the instance K = Q = &str, where neither the bound nor the type expected names a target
        // (cc's VecMap::get_mut through its `insert`). Only in a fn with a Borrow bound, and of a receiver that is no
        // struct: a struct's own `borrow` through Deref (an `Rc<RefCell<T>>`'s) is the ordinary call's)
        // (with that bound, the type expected only where it is its target or the receiver's own type, as above, with
        // its references or without: `s.borrow()` as a `&String` of `s: &String` beside `K: Borrow<str>` with K = String)
        let wanted = match (declared, bound) {
            (None, Some(bq)) => wanted.filter(|&w| w == bq || w == t || w == base),
            _ => wanted,
        };
        wanted.into_iter().chain(bound).find_map(|q| self.borrow_as(recv, t, base, q))
            .or_else(|| (!matches!(base, Ty::Struct(_)) && any_bound()).then(|| self.borrow_as(recv, t, base, t)).flatten())
    }

    /// The `from_iter` of a FromIterator impl of the program's for the type a `collect()` call makes (its turbofish's,
    /// else the type expected of it or inferred for it), and that type: what the call is then (method_call_inner).
    /// One for that instance (`impl FromIterator<u16> for Bucket<u16>`, not `Bucket<u8>`'s), never an inherent
    /// `from_iter` of the type; none where the receiver has a `collect` of its own, which the call is
    /// (`m` the iterator's method, `via` / `tr` the fn and trait it goes through: collect / from_iter / FromIterator,
    /// sum / sum / Sum, product / product / Product)
    #[allow(clippy::too_many_arguments)]
    fn user_from_iter(&self, e: &Expr, recv: &Expr, gargs: &[GArg], expected: Option<Ty>, m: &str, via: &str, tr: &str) -> Option<(u32, Ty)> {
        let target = match gargs {
            // (a collection of one parameter written with a hole, `collect::<FlatSet<_>>()` (clap_builder): of the
            // iterator's Item)
            [GArg::Ty(t)] => self.parse_ty(t).ok().and_then(|t| {
                let Ty::Struct(s) = t else { return Some(t) };
                let st = &self.prog.structs[s as usize];
                if !has_hole(self.prog, t) {
                    return Some(t);
                }
                if !matches!(st.args.as_slice(), [Ty::Param(crate::program::HOLE)]) {
                    return None;
                }
                // (the type expected or inferred for the call, where it fills the hole: smallvec's
                // `collect::<SmallVec<_>>()` into a field of `IntoIter<[SpanRef; 16]>`, whose parameter is the array
                // and not the item (tracing-subscriber's Scope::from_root))
                let base = self.prog.base_of(s);
                let known = expected.into_iter().chain(self.peek(e)).find(|&t| {
                    matches!(t, Ty::Struct(k) if self.prog.base_of(k) == base) && !has_hole(self.prog, t) && !self.prog.has_param(t)
                });
                if known.is_some() {
                    return known;
                }
                let item = self.peek(recv).and_then(|r| self.prog.assoc_of(r, "Item")).filter(|&i| !has_hole(self.prog, i) && !self.prog.has_param(i))?;
                self.prog.instantiate(self.prog.base_of(s), vec![item]).ok().map(Ty::Struct)
            }),
            [] => expected.or_else(|| self.lets.get(&(e as *const Expr as usize)).copied()),
            _ => None,
        }?;
        let Ty::Struct(sid) = target else { return None };
        if self.prog.has_param(target) || self.own_collect(recv, m) {
            return None;
        }
        let prog = self.prog;
        let first = prog.method(sid, via)?;
        let name = &prog.names[first as usize];
        let group = prog.overloads.get(name).or_else(|| prog.overloads.get(name.split('#').next().unwrap_or(name)));
        let fits = |c: u32| {
            let sig = &prog.sigs[c as usize];
            let of_from_iter = sig.impl_trait.as_deref().is_some_and(|t| t.split('<').next().unwrap_or(t).trim().rsplit("::").next() == Some(tr));
            let own = prog.item_of.get(c as usize).copied().flatten().is_some_and(|i| i < prog.prelude_from);
            let of_target = sig.self_ty.is_some_and(|st| prog.match_ty_exact(st, target, &mut vec![None; sig.generics.len()]));
            !sig.has_self && of_from_iter && own && of_target
        };
        let id = match group {
            Some(g) => g.iter().copied().find(|&c| fits(c))?,
            None => Some(first).filter(|&c| fits(c))?,
        };
        Some((id, target))
    }

    /// The receiver of a `collect()` has a method `collect` of the program's: an inherent one of its type, or a trait's
    /// of the program's for it (or for any type), which the call takes before std's Iterator::collect
    fn own_collect(&self, recv: &Expr, m: &str) -> bool {
        let Some(base) = self.peek(recv).map(|t| self.strip_refs(t)) else { return false };
        let prog = self.prog;
        prog.fns_named(m).is_some_and(|fs| {
            fs.iter().any(|&c| {
                let s = &prog.sigs[c as usize];
                s.has_self
                    && prog.item_of.get(c as usize).copied().flatten().is_some_and(|i| i < prog.prelude_from)
                    && match s.self_ty {
                        Some(Ty::Param(_)) | None => true,
                        Some(st) => {
                            let st = self.strip_refs(st);
                            st == base || matches!((st, base), (Ty::Struct(a), Ty::Struct(b)) if prog.base_of(a) == prog.base_of(b))
                        }
                    }
            })
        })
    }

    /// recv (of type t, base what its references reach) as a `&q` by one of std's Borrow impls (borrow_rewrite)
    fn borrow_as(&self, recv: &Expr, t: Ty, base: Ty, q: Ty) -> Option<(Expr, Ty)> {
        let r = paren(recv.clone());
        let qr = Ty::Ref(false, intern(q));
        // (Q itself, through any number of references: `&&str` is a `&str`)
        if t == q {
            return Some((Expr::Ref(false, Box::new(r)), qr));
        }
        let mut x = r.clone();
        let mut u = t;
        while let Ty::Ref(m, i) = u {
            if *i == q {
                // (a `&mut Q` reborrowed shared, `&*x`, as `borrow(&self)` takes it: the receiver is not moved)
                let e = if m { Expr::Ref(false, Box::new(paren(Expr::Unary("*".into(), Box::new(x), Default::default())))) } else { x };
                return Some((e, qr));
            }
            x = paren(Expr::Unary("*".into(), Box::new(x), Default::default()));
            u = *i;
        }
        let slice = |recv| (Expr::Ref(false, Box::new(Expr::Index(Box::new(recv), Box::new(Expr::Range(None, None, false)), Default::default()))), qr);
        if matches!((base, q), (Ty::Array(element, _), Ty::Slice(target)) if element == target) {
            return Some(slice(r));
        }
        let owning_pointer_target = match base {
            Ty::Box(target) => Some(*target),
            Ty::Struct(sid) if matches!(self.std_struct_name(sid), "Rc" | "Arc") => {
                self.prog.structs[sid as usize].args.first().copied()
            }
            _ => None,
        };
        if owning_pointer_target == Some(q) {
            let deref = Expr::Unary("*".into(), Box::new(x), Default::default());
            return Some((Expr::Ref(false, Box::new(deref)), qr));
        }
        let Ty::Struct(sid) = base else { return None };
        let b = self.prog.base_of(sid);
        if self.prog.struct_item.get(b as usize).is_none_or(|&i| i < self.prog.prelude_from) {
            return None;
        }
        match (self.prog.structs[b as usize].name.as_str(), q) {
            ("String", Ty::Str) => Some((mcall(r, "as_str", vec![]), qr)),
            ("__CowStr" | "Cow" | "__CowSized" | "__CowOwned", _) if crate::traits::standard_borrows(self.prog, base, q) => {
                Some((mcall(r, "deref", vec![]), qr))
            }
            ("PathBuf", Ty::Str) => Some((mcall(r, "as_path", vec![]), qr)),
            ("CString", _) if crate::traits::standard_borrows(self.prog, base, q) => {
                Some((mcall(r, "as_c_str", vec![]), qr))
            }
            ("Vec", Ty::Slice(e)) if self.vec_fields(sid).is_some_and(|f| f.2 == *e) => Some(slice(r)),
            _ => None,
        }
    }

    /// Which of a Vec's two built-in AsMut impls `recv.as_mut()` is (the receiver a Vec, through references):
    /// `(true, T)` for AsMut<[T]>, `(false, Vec<T>)` for AsMut<Vec<T>>. The expected type tells (`&mut [T]` /
    /// `&mut Vec<T>`; another `&mut X` is neither), or else the bounds of the function on the receiver's type
    /// parameter (`S: AsMut<[u8]>`), when they name one of the two. None otherwise: no method, as before (rustc's
    /// ambiguity is not told apart)
    pub(crate) fn as_mut_of_vec(&self, recv: &Expr, expected: Option<Ty>) -> Option<(bool, Ty)> {
        let t = self.peek(recv)?;
        let base = self.strip_refs(t);
        let Ty::Struct(sid) = base else { return None };
        if self.prog.structs[self.prog.base_of(sid) as usize].name != "Vec" {
            return None;
        }
        let elem = self.vec_fields(sid)?.2;
        match expected {
            Some(Ty::Ref(true, Ty::Slice(e))) if **e == elem => return Some((true, elem)),
            Some(Ty::Ref(true, x)) if *x == base => return Some((false, base)),
            Some(Ty::Ref(true, _)) => return None,
            _ => {}
        }
        let declared = self.declared_param(recv);
        let sig = &self.prog.sigs[self.root as usize];
        let (mut slice, mut itself) = (false, false);
        for (pn, bs) in &sig.generics {
            let matches_receiver = match declared {
                Some(name) => name == pn,
                None => self.env.params.iter().any(|(n, p)| n == pn && (*p == t || self.strip_refs(*p) == base)),
            };
            if !matches_receiver { continue; }
            for b in bs {
                let Some(b) = self.bound_or_super(b, "AsMut") else { continue };
                if let Some(x) = b.strip_prefix("AsMut<") {
                    slice |= x.starts_with('[');
                    itself |= x.starts_with("Vec<");
                }
            }
        }
        match (slice, itself) {
            (true, false) => Some((true, elem)),
            (false, true) => Some((false, base)),
            _ => None,
        }
    }

    /// The type parameter recv is declared with: a parameter of the fn written as one (`b: B`, `b: &B`), or a value
    /// whose generic type gen_ty follows to one. None where it is not known
    fn declared_param(&self, recv: &Expr) -> Option<&str> {
        let name = match strip_paren(recv) {
            Expr::Path(None, p) => ident_of(p),
            _ => None,
        };
        let declared = name
            .filter(|&n| self.scopes.iter().rposition(|s| s.iter().any(|b| b.0 == n)) == Some(0))
            .and_then(|n| self.generic_args.iter().find(|a| a.0 == n))
            .map(|a| a.1.as_str());
        let sig = &self.prog.sigs[self.root as usize];
        declared.or_else(|| match self.gen_ty(recv, 0).map(|ty| self.strip_refs(ty)) {
            Some(Ty::Param(i)) => sig.generics.get(i as usize).map(|g| g.0.as_str()),
            _ => None,
        })
    }

    /// Bound b of a type parameter as written, without spaces, when it is std's trait tr (`AsMut<Vec<u8>>`), or tr as
    /// a supertrait of the program's trait b names writes it (`V: VecU8` of `trait VecU8: AsMut<Vec<u8>>`). Some(b)
    /// itself for any other bound with arguments
    fn bound_or_super(&self, b: &str, tr: &str) -> Option<String> {
        let b: String = b.chars().filter(|c| !c.is_whitespace()).collect();
        if b.contains('<') || self.prog.trait_super_args.is_empty() {
            return Some(b);
        }
        let s = self.prog.super_written(b.rsplit("::").next().unwrap_or(&b), &[], tr)?;
        Some(s.chars().filter(|c| !c.is_whitespace()).collect())
    }

    /// 組み込みの AsRef の結果の型
    pub(crate) fn as_ref_ty(&self, recv: &Expr, expected: Option<Ty>) -> Option<Ty> {
        let (target, _, seq) = self.as_ref_target(recv, expected)?;
        if target == "Vec" {
            return Some(Ty::Ref(false, intern(self.strip_refs(self.peek(recv)?))));
        }
        if target == "str" {
            return Some(Ty::Ref(false, intern(Ty::Str)));
        }
        if !seq {
            return Some(Ty::Ref(false, intern(Ty::Slice(intern(Ty::U8)))));
        }
        let elem = match self.strip_refs(self.peek(recv)?) {
            Ty::Array(e, _) | Ty::Slice(e) => *e,
            Ty::Struct(sid) => self.vec_fields(sid)?.2,
            _ => return None,
        };
        Some(Ty::Ref(false, intern(Ty::Slice(intern(elem)))))
    }

    /// (先 ("str" / "[u8]" / "[T]"), 受け手が String か, 受け手が Vec・配列・スライスか)
    /// Whether t is std's PathBuf (the prelude's, not a program's own type of the name)
    fn is_path_buf(&self, t: Ty) -> bool {
        matches!(t, Ty::Struct(sid) if self.prog.structs[self.prog.base_of(sid) as usize].name == "PathBuf"
            && self.prog.struct_item.get(self.prog.base_of(sid) as usize).is_some_and(|&i| i >= self.prog.prelude_from))
    }

    fn as_ref_target(&self, recv: &Expr, expected: Option<Ty>) -> Option<(String, bool, bool)> {
        let t = self.peek(recv)?;
        let base = self.strip_refs(t);
        let is_string = matches!(base, Ty::Struct(sid) if self.prog.structs[self.prog.base_of(sid) as usize].name == "String");
        let seq = matches!(base, Ty::Array(..) | Ty::Slice(_))
            || matches!(base, Ty::Struct(sid) if self.prog.structs[self.prog.base_of(sid) as usize].name == "Vec");
        // (std's PathBuf, whose AsRef<Path> / AsRef<OsStr> is its path, a str in the prelude)
        if self.is_path_buf(base) {
            return Some(("str".into(), false, false));
        }
        if !(base == Ty::Str || is_string || seq) {
            return None;
        }
        // 先: "str" か "[..]"
        let mut target: Option<String> = match expected {
            Some(Ty::Ref(_, Ty::Str)) => Some("str".into()),
            Some(Ty::Ref(_, Ty::Slice(e))) if **e == Ty::U8 => Some("[u8]".into()),
            Some(Ty::Ref(_, Ty::Slice(_))) => Some("[T]".into()),
            // (a Vec's `AsRef<Vec<T>>`, the Vec itself: `let r: &Vec<u8> = v.as_ref();`)
            Some(Ty::Ref(_, x)) if *x == base && seq && !matches!(base, Ty::Array(..) | Ty::Slice(_)) => Some("Vec".into()),
            _ => None,
        };
        if target.is_none() {
            let sig = &self.prog.sigs[self.root as usize];
            // (the receiver's own type parameter's bounds where it is known: of `fn f<A: AsRef<Vec<u8>>, B: AsRef<[u8]>>`
            // at A = B = Vec<u8>, `b.as_ref()` is B's slice)
            let declared = self.declared_param(recv);
            let mut cands: Vec<(Option<Ty>, String)> = vec![];
            for (pn, bs) in &sig.generics {
                if declared.is_some_and(|d| d != pn) {
                    continue;
                }
                for b in bs {
                    let Some(b) = self.bound_or_super(b, "AsRef") else { continue };
                    if let Some(x) = b.strip_prefix("AsRef<").and_then(|x| x.strip_suffix('>')) {
                        let pt = self.env.params.iter().find(|(n, _)| n == pn).map(|p| p.1);
                        cands.push((pt, x.to_string()));
                    }
                }
            }
            target = cands
                .iter()
                .find(|(pt, _)| pt.is_some_and(|p| p == t || self.strip_refs(p) == base))
                .or(if cands.len() == 1 { cands.first() } else { None })
                .map(|c| c.1.clone());
        }
        let target = target.unwrap_or_else(|| if seq { "[T]".into() } else { "str".into() });
        // (a bound `AsRef<Vec<T>>` (also through a supertrait, `trait VecU8: AsRef<Vec<u8>>`) at a Vec: the Vec itself;
        // at an array or a slice, which have no such impl, as before)
        let target = match target.strip_prefix("Vec<") {
            Some(_) if matches!(base, Ty::Array(..) | Ty::Slice(_)) => "[T]".into(),
            Some(_) => "Vec".into(),
            None => target,
        };
        // (`AsRef<Path>` / `AsRef<OsStr>`: std's, which the prelude has as str)
        let target = if self.prog.std_text_alias(&target) { "str".into() } else { target };
        Some((target, is_string, seq))
    }

    /// A separate generic function lets recursive fields call the same monomorphized Hash impl.
    pub(crate) fn derived_hash_body(&mut self, f: &ItemFn, sig: &FnSig) -> R<()> {
        use crate::parse::{Arm, Span};
        use crate::types::VariantKind;
        let Some(Ty::Ref(false, Ty::Struct(sid))) = sig.params.first() else { return err(SP, "internal: derived Hash receiver") };
        let sd = &self.prog.structs[*sid as usize];
        let base = &self.prog.structs[self.prog.base_of(*sid) as usize].name;
        let bind = |s: &str| Pat::Ident(false, false, s.to_string(), None);
        let mut stmts = Vec::new();
        let hash = crate::parse::parse_expr("Hash::hash")?;
        let field_hash = |value: Expr| {
            let state = Expr::Ref(true, Box::new(Expr::Unary("*".into(), Box::new(path_expr("__hs")), Span::default())));
            Stmt::Expr(Expr::Call(Box::new(hash.clone()), vec![value, state]), true)
        };
        if sd.is_enum {
            let repr = self.prog.reprs.get(base).copied().unwrap_or(Ty::Isize);
            let mut arms = vec![];
            for v in &sd.variants {
                let mut path = path_of(base);
                path.segs.extend(path_of(&v.name).segs);
                let names: Vec<_> = (0..v.fields.len()).map(|i| format!("__hf{i}")).collect();
                let pat = match v.kind {
                    VariantKind::Unit => Pat::Path(path),
                    VariantKind::Tuple => Pat::TupleStruct(path, names.iter().map(|n| bind(n)).collect()),
                    VariantKind::Struct => Pat::Struct(path, v.fields.iter().zip(&names).map(|(f, n)| (f.0.clone(), bind(n))).collect(), false),
                };
                let mut fields = vec![];
                if sd.variants.len() > 1 {
                    let tag = crate::parse::parse_expr(&format!("({}i128 as {})", v.discr, self.prog.tn(repr)))?;
                    fields.push(field_hash(Expr::Ref(false, Box::new(tag))));
                }
                fields.extend(names.iter().map(|n| field_hash(path_expr(n))));
                arms.push(Arm { pat, pos: Default::default(), guard: None, body: Expr::Block(None, false, PBlock { stmts: fields, spos: Default::default() }) });
            }
            stmts.push(Stmt::Expr(Expr::Match(Box::new(path_expr("__hv")), arms), true));
        } else {
            for (name, _, _) in &sd.fields {
                let f = Expr::Field(Box::new(path_expr("__hv")), name.clone(), Span::default());
                stmts.push(field_hash(Expr::Ref(false, Box::new(f))));
            }
        }
        let mut body = f.clone();
        body.block = PBlock { stmts, spos: Default::default() };
        self.body(&body, sig)
    }

    /// A comparison derived for a newtype over a slice or str uses the
    /// field's fat reference, including its metadata.
    #[cold]
    #[inline(never)]
    fn derived_unsized_newtype_cmp(
        &mut self,
        recv: &Expr,
        method: &str,
        arg: &Expr,
        expected: Option<Ty>,
        span: crate::parse::Span,
    ) -> R<Option<V>> {
        let Some(Ty::Ref(_, ty @ Ty::Struct(sid))) = self.peek(recv) else { return Ok(None) };
        if !ty.is_dst_struct() || !matches!(self.peek(arg), Some(Ty::Ref(_, rhs)) if rhs == ty) {
            return Ok(None);
        }
        let trait_name = match method {
            "eq" | "ne" => "PartialEq",
            "partial_cmp" => "PartialOrd",
            _ => "Ord",
        };
        let named = self.explicit_trait.as_ref().filter(|(m, _)| m == method);
        if named.is_some_and(|(_, name)| name.rsplit("::").next() != Some(trait_name)) {
            return Ok(None);
        }
        let derived = self.prog.derived.get(&self.prog.base_of(*sid)).is_some_and(|traits| {
            traits.iter().any(|name| name == trait_name)
        });
        let [(field, Ty::Slice(_) | Ty::Str, _)] = self.prog.structs[*sid as usize].fields.as_slice() else {
            return Ok(None);
        };
        if !derived {
            return Ok(None);
        }
        if named.is_none() && let Some(id) = self.prog.self_method(*sid, method) {
            let sig = &self.prog.sigs[id as usize];
            // A separately written PartialEq<str> or PartialOrd<str>
            // cannot take precedence for an argument of the newtype.
            let cross_type = sig.impl_trait.as_deref().is_some_and(|name| {
                name.split('<').next().is_some_and(|name| name.rsplit("::").next() == Some(trait_name))
            }) && matches!(sig.params.get(1), Some(Ty::Ref(_, rhs)) if matches!(**rhs, Ty::Str | Ty::Slice(_)));
            if !cross_type {
                return Ok(None);
            }
        }
        let borrow_field = |base: &Expr| Expr::Ref(
            false, Box::new(Expr::Field(Box::new(paren(base.clone())), field.clone(), Default::default()))
        );
        let a = borrow_field(recv);
        let b = borrow_field(arg);
        let comparison = match method {
            "eq" | "ne" => Expr::Binary(
                if method == "eq" { "==" } else { "!=" }.into(), Box::new(a), Box::new(b), span
            ),
            _ => mcall(paren(a), method, vec![b]),
        };
        let comparison = self.keep_expr(comparison);
        self.expr(comparison, expected).map(Some)
    }

    /// The references of a comparison method's argument: those written (`&&2`) on top of what the borrowed
    /// expression has, or the argument's own type's
    fn arg_ref_depth(&self, arg: &Expr) -> usize {
        let refs = |mut t: Ty| {
            let mut k = 0;
            while let Ty::Ref(_, i) = t {
                k += 1;
                t = *i;
            }
            k
        };
        let mut written = 0;
        let mut a = arg;
        while let Expr::Ref(_, i) | Expr::Paren(i) = a {
            written += usize::from(matches!(a, Expr::Ref(..)));
            a = i;
        }
        self.peek(arg).map(refs).unwrap_or(0).max(written + self.peek(a).map(refs).unwrap_or(0))
    }

    /// A comparison on a struct or enum with derived PartialEq or PartialOrd, through the argument's reference.
    #[cold]
    #[inline(never)]
    fn derived_cmp_method(&mut self, recv: &Expr, method: &str, arg: &Expr, expected: Option<Ty>, pos: Sp) -> R<Option<V>> {
        let Some(rt) = self.peek(recv) else { return Ok(None) };
        let referent = self.strip_refs(rt);
        if !matches!(referent, Ty::Struct(_) | Ty::Slice(_) | Ty::Array(..)) {
            return Ok(None);
        }
        let want = if matches!(method, "eq" | "ne") { "PartialEq" } else { "PartialOrd" };
        let named = self.explicit_trait.as_ref().filter(|(m, _)| m == method).map(|(_, tr)| tr.rsplit("::").next().unwrap_or(tr));
        if named.is_some_and(|tr| tr != want) { return Ok(None); }
        let seq = |t: Ty| matches!(t, Ty::Slice(_) | Ty::Array(..));
        let sid = match referent {
            Ty::Struct(sid) => sid,
            // (a slice or an array with a reference to another: `a.as_slice().eq(b.as_slice())`, fixedbitset's. The
            // comparison checks the elements' PartialEq)
            t if seq(t) && self.peek(arg).is_some_and(|a| matches!(a, Ty::Ref(..)) && seq(self.strip_refs(a))) => {
                return self.cmp_method_as_op(recv, method, arg).map(Some);
            }
            _ => return Ok(None),
        };
        let base = self.prog.base_of(sid);
        if !self.prog.derived.get(&base).is_some_and(|d| d.iter().any(|x| x == want)) { return Ok(None); }
        let other = self.prog.method(sid, method).is_some() || self.prog.self_default_method(sid, method).is_some();
        if named.is_none() && other {
            // Probe the derived shared receiver alongside explicit implementations and
            // default methods. An earlier by-value candidate still wins.
            if !self.user_code || self.prog.has_mods { return Ok(None); }
            match self.method_pick(rt, method, Some(want)) {
                Err(()) => return err(pos, "multiple applicable items in scope (E0034)"),
                Ok(Some((tr, _))) if tr == want => {}
                _ => return Ok(None),
            }
        }
        let _ = expected;
        self.cmp_method_as_op(recv, method, arg).map(Some)
    }

    /// `a.eq(&b)` as `a == b` (ne / lt / le / gt / ge by their operators): a and b through their references
    fn cmp_method_as_op(&mut self, recv: &Expr, method: &str, arg: &Expr) -> R<V> {
        let op = match method {
            "eq" => "==",
            "ne" => "!=",
            "lt" => "<",
            "le" => "<=",
            "gt" => ">",
            _ => ">=",
        };
        let deref = |x: Expr| Expr::Unary("*".into(), Box::new(paren(x)), crate::parse::Span::default());
        let mut rhs = match strip_paren(arg) {
            Expr::Ref(_, x) => (**x).clone(),
            a => deref(a.clone()),
        };
        // (`&&[T]`, a reference to the slice's reference: down to the slice)
        let mut at = self.peek(arg);
        while let Some(Ty::Ref(_, i @ Ty::Ref(..))) = at {
            rhs = deref(rhs);
            at = Some(*i);
        }
        let mut lhs = recv.clone();
        let mut lt = self.peek(recv);
        while let Some(Ty::Ref(_, i)) = lt {
            lhs = deref(lhs);
            lt = Some(*i);
        }
        // (`*x != b[..1]`: a range index is read as an operand of the comparison, not in parentheses)
        let rhs = if matches!(rhs, Expr::Index(..)) { rhs } else { paren(rhs) };
        let e = self.keep_expr(Expr::Binary(op.into(), Box::new(paren(lhs)), Box::new(rhs), crate::parse::Span::default()));
        self.expr(e, Some(Ty::Bool))
    }

    /// プリミティブ型への trait 実装のメソッド (`impl Tr for u32` の `x.m()`)
    #[cold]
    #[inline(never)]
    fn unit_trait_method(&mut self, recv: &Expr, recv_ty: Ty, method: &str, (gargs, margs): (&[GArg], &[Expr]), msp: crate::parse::Span, expected: Option<Ty>, written: bool) -> R<Option<V>> {
        // (only an impl for `()` itself, or a default of a trait implemented for it: a blanket impl's method is left to
        // the method call, which checks the impl's bounds)
        let Some(pm) = self.prog.prim_method(Ty::Unit, method).filter(|&pm| self.prog.blanket_method(method).as_ref() != Some(&pm)) else { return Ok(None) };
        // (a call that names its trait, `P2::pm(&())` beside `impl P1 for ()` with a `pm` too: that trait's impl, of
        // the same-named fns of the impls for `()`)
        let named = self.explicit_trait.as_ref().filter(|(m, _)| m == method).map(|(_, tr)| tr.rsplit("::").next().unwrap_or(tr).to_string()).and_then(|want| {
            // (the first of them is under the name the others are listed by: `#tuple0::pm`, then `#tuple0::pm#1`)
            let n = &self.prog.names[pm as usize];
            let key = n.rsplit_once('#').filter(|(_, k)| !k.is_empty() && k.bytes().all(|c| c.is_ascii_digit())).map_or(n.as_str(), |(b, _)| b);
            self.prog.overloads.get(key)?.iter().copied().find(|&i| {
                self.prog.sigs[i as usize].impl_trait.as_deref().is_some_and(|it| it.split('<').next().unwrap_or(it).trim().rsplit("::").next() == Some(want.as_str()))
            })
        });
        let enclosing_trait = self.prog.sigs.get(self.root as usize)
            .filter(|sig| sig.self_ty == Some(Ty::Unit))
            .and_then(|sig| sig.impl_trait.as_deref())
            .and_then(|tr| tr.split('<').next())
            .map(str::trim);
        let trait_name = |id: u32| match self.prog.sigs[id as usize].impl_trait.as_deref() {
            Some(it) => Some(it.split('<').next().unwrap_or(it).trim()),
            // (a trait's default method: the trait is its name's path)
            None => match self.prog.names[id as usize].rsplit_once("::") {
                Some((tr, _)) if self.prog.traits.contains_key(tr) => Some(tr),
                _ => None,
            },
        };
        // Dependency methods are compiled in their defining crate. The consumer's
        // root trait list does not contain their private traits.
        let dependency = |id: u32| {
            let item = self.prog.item_of[id as usize]?;
            self.prog.item_crate.get(item as usize).copied().filter(|&id| id < u32::MAX - 1)
        };
        let caller_dependency = dependency(self.root);
        let group = self.prog.overloads.get(&format!("#tuple0::{method}"));
        let several = group.is_some();
        // (several impls of one trait for `()`, `impl PrivateDiv<N, D, Q, U0, I> for ()` beside `impl<..>
        // PrivateDiv<N, D, Q, UInt<Ur, Br>, I> for ()` (typenum): the method's name does not choose among them; the
        // method call does, by the caller's bound (`(): PrivateDiv<N, D, Q, R, Sub1<I>>`))
        // (only where the caller has that bound, its own or its impl header's: elsewhere the call's arguments choose
        // the impl, `().m(1u8)` beside `impl Tr<u8> for ()` and `impl Tr<u16> for ()`, in a generic fn too)
        let one_impl = |tr: &str| !group.is_some_and(|g| g.iter().filter(|&&c| trait_name(c) == Some(tr)).nth(1).is_some());
        let bound_on_unit = |tr: &str| {
            let short = tr.rsplit("::").next().unwrap_or(tr);
            self.prog.fn_preds.get(&self.root).is_some_and(|ps| {
                ps.iter().any(|(t, _, bs)| matches!(t, crate::types::TySyn::Prim(Ty::Unit)) && bs.iter().any(|b| super::regionck::bound_trait(b) == short))
            })
        };
        let visible = |id| trait_name(id).is_some_and(|tr| enclosing_trait == Some(tr)
            || caller_dependency.is_some_and(|caller| dependency(id) == Some(caller))
            || (self.prog.unit_traits.iter().any(|t| t == tr) && !self.prog.struct_index.contains_key(tr)
                && !(several && (self.prog.unit_trait_hidden(tr) || (!one_impl(tr) && bound_on_unit(tr))))));
        let ordinary = self.prog.prim_self_method(Ty::Unit, method).unwrap_or(pm);
        let scoped = enclosing_trait.and_then(|_| {
            let key = format!("#tuple0::{method}");
            let rank = |id: u32| {
                let sig = &self.prog.sigs[id as usize];
                if !sig.has_self || !visible(id) { return None; }
                let &param = sig.params.first()?;
                // Probe the receiver as written, then the unit value, shared borrow, and mutable borrow.
                match param {
                    p if p == recv_ty => Some(0),
                    Ty::Unit => Some(1),
                    Ty::Ref(false, Ty::Unit) => Some(2),
                    Ty::Ref(true, Ty::Unit) if !matches!(recv_ty, Ty::Ref(false, _)) => Some(3),
                    _ => None,
                }
            };
            std::iter::once(ordinary).chain(self.prog.index.get(&key).copied())
                .chain(self.prog.overloads.get(&key).into_iter().flatten().copied())
                .filter_map(|id| rank(id).map(|rank| (rank, id)))
                .min_by_key(|&(rank, _)| rank).map(|(_, id)| id)
        });
        // (outside an impl, of the same-named methods of the impls for `()`: one whose trait is in scope at the item
        // (`use b::B;` beside `mod a`'s `A` with a `pick` too, in a crate's flattened modules), else none)
        let id = match named.or(scoped) {
            Some(id) => id,
            None if several && !visible(ordinary) => {
                let key = format!("#tuple0::{method}");
                let found = self.prog.index.get(&key).copied().into_iter().chain(self.prog.overloads.get(&key).into_iter().flatten().copied())
                    .find(|&id| self.prog.sigs[id as usize].has_self && visible(id));
                let Some(id) = found else { return Ok(None) };
                id
            }
            None => ordinary,
        };
        let Some(tr) = trait_name(id).filter(|_| visible(id)) else { return Ok(None) };
        let sig = &self.prog.sigs[id as usize];
        // (E0107: more type arguments than the method and its impl have)
        if gargs.len() > sig.generics.len() {
            let n = sig.generics.len();
            let (a, was) = if gargs.len() == 1 { ("argument", "was") } else { ("arguments", "were") };
            return err(msp.start, format!("method takes {n} generic argument{} but {} generic {a} {was} supplied (E0107)", if n == 1 { "" } else { "s" }, gargs.len()));
        }
        // (an opaque result, `-> impl Display`, where a `let` writes a type: E0308, as the opaque type is no other)
        if let Some(w) = expected.filter(|_| written && sig.ret_from & crate::types::OPAQUE_FROM != 0) {
            return err(expr_start(recv), format!("mismatched types: expected `{}`, found opaque type (E0308)", self.prog.tn(w)));
        }
        let a0 = match (sig.params.first(), matches!(recv_ty, Ty::Ref(..))) {
            (Some(Ty::Ref(..)), true) => recv.clone(),
            (Some(Ty::Ref(m, _)), false) => Expr::Ref(*m, Box::new(recv.clone())),
            (_, true) => Expr::Unary("*".into(), Box::new(recv.clone()), Default::default()),
            _ => recv.clone(),
        };
        let Ok(Expr::Path(q, mut qp)) = crate::parse::parse_expr_at(&format!("<() as {tr}>::{method}"), msp.start) else { return Ok(None) };
        // (the method's own type arguments, `().m::<u8>()`, go with the call)
        if let Some(last) = qp.segs.last_mut() {
            last.args = gargs.to_vec();
        }
        let mut args = vec![a0];
        args.extend(margs.iter().cloned());
        let c = self.keep_expr(Expr::Call(Box::new(Expr::Path(q, qp)), args));
        self.expr(c, expected).map(Some)
    }

    /// Whether X (a struct or a primitive) has a method named m of its own, or of a trait's impl for X, whose self is
    /// at, a reference to X (`&self` at `&X`): the probe takes it at that step before an impl for `&X` there
    fn own_method_at(&self, x: Ty, at: Ty, m: &str) -> bool {
        let own = match x {
            Ty::Struct(sid) => self.prog.method(sid, m),
            it if it.is_int() || it.is_float() || matches!(it, Ty::Bool | Ty::Char | Ty::Str) => self.prog.prim_self_method(it, m),
            _ => None,
        };
        if own.is_some_and(|o| self.prog.sigs[o as usize].params.first() == Some(&at)) {
            return true;
        }
        // (or another fn of the group, an inherent one: `Big::pow(&self, u32)` beside `impl Pow<u8> for Big`'s `pow`,
        // the one indexed)
        if let (Ty::Struct(sid), Some(o)) = (x, own)
            && let Some(g) = self.prog.overloads.get(&format!("{}::{m}", self.prog.structs[self.prog.base_of(sid) as usize].name))
            && g.iter().any(|&c| c != o && self.prog.sigs[c as usize].has_self && self.prog.sigs[c as usize].impl_trait.is_none() && self.prog.sigs[c as usize].params.first() == Some(&at))
        {
            return true;
        }
        matches!(at, Ty::Ref(mt, inner) if *inner == x && !matches!(x, Ty::Struct(_)) && self.prog.builtin_method(x, m) == Some(Some(mt)))
    }

    /// prim_trait_method's call on a receiver `&..&X` (X a struct) where trait impls of the method's name are for X's
    /// references at several levels, one with bounds on its parameters (`impl<E: ValueEnum> _impls_ValueEnum for
    /// &&&&&_infer_ValueParser_for<E>`, `impl<P: FromStr> _impls_FromStr for _infer_ValueParser_for<P>`): rustc's
    /// probe, each step the receiver one deref further, first by value then autoref'd, takes the first method whose
    /// self type is that type and whose impl's bounds hold. None where the probe ends at X's own methods (the lookup's)
    /// or no such impls are there
    #[cold]
    #[inline(never)]
    fn ref_level_probe_call(&mut self, recv: &Expr, t: Ty, method: &str, gargs: &[GArg], margs: &[Expr], expected: Option<Ty>, at: Sp) -> R<Option<V>> {
        if self.explicit_trait.as_ref().is_some_and(|(m, _)| m == method) {
            return Ok(None);
        }
        let Some((id, j, k, n, autoref)) = self.prog.ref_level_probe(t, method) else { return Ok(None) };
        // (X's own level: the lookup's, which finds it)
        if j == 0 {
            return Ok(None);
        }
        let mut a0 = recv.clone();
        for _ in k..n {
            a0 = Expr::Paren(Box::new(Expr::Unary("*".into(), Box::new(a0), Default::default())));
        }
        if let Some(m) = autoref {
            a0 = Expr::Ref(m, Box::new(a0));
        }
        let f = self.prog.names[id as usize].clone();
        let mut args = vec![a0];
        args.extend(margs.iter().cloned());
        let c = Expr::Call(Box::new(with_targs(&f, gargs, at)), args);
        self.keep_overload.set(Some(id));
        let r = self.expr(&c, expected).map(Some);
        self.keep_overload.set(None);
        r
    }

    /// prim_trait_method's call of a method of `impl Tr for &X` (`X::__ref_m`) on a receiver of type `&..&X` that the
    /// probe's derefs bring to the method's self type: Some(the call), or None where it does not apply (an impl for
    /// `&&X` beside it, a call that names its trait, a `self` method where X has a method of the name of its own)
    #[cold]
    #[inline(never)]
    fn deep_ref_impl_call(&mut self, recv: &Expr, t: Ty, method: &str, gargs: &[GArg], margs: &[Expr], expected: Option<Ty>, msp: crate::parse::Span) -> R<Option<V>> {
        let (mut n, mut x) = (0usize, t);
        while let Ty::Ref(_, i) = x {
            x = *i;
            n += 1;
        }
        if !(2..=6).contains(&n) || self.explicit_trait.as_ref().is_some_and(|(m, _)| m == method) {
            return Ok(None);
        }
        let lookup = |pre: &str| -> Option<u32> {
            match x {
                Ty::Struct(sid) => self.prog.method(sid, &format!("{pre}{method}")),
                it if it.is_int() || it.is_float() || matches!(it, Ty::Bool | Ty::Char | Ty::Str) => self.prog.index.get(&format!("{}::{pre}{method}", self.prog.tn(it))).copied(),
                _ => None,
            }
        };
        let Some(id) = lookup("__ref_") else { return Ok(None) };
        if lookup("__ref___ref_").is_some() {
            return Ok(None);
        }
        let f = self.prog.names[id as usize].clone();
        if let Some(group) = self.prog.overloads.get(&f).filter(|group| group.len() > 1) {
            // Self still identifies its impl when &str, &OsStr, and &Path share a lowered type.
            let Ty::Ref(_, inner @ Ty::Ref(_, Ty::Str)) = t else { return Ok(None) };
            let Some(header) = self.prog.str_ref_impl_headers.get(&self.root) else { return Ok(None) };
            let root = &self.prog.sigs[self.root as usize];
            if !matches!(strip_paren(recv), Expr::Path(None, p) if ident_of(p) == Some("self"))
                || self.prog.user_trait_methods(method).iter().any(|(name, _)| root.impl_trait.as_ref() != Some(name))
                || group.iter().any(|&candidate| {
                    let sig = &self.prog.sigs[candidate as usize];
                    sig.impl_trait != root.impl_trait || sig.self_ty != root.self_ty
                        || self.prog.impl_fn_targs.contains_key(&candidate)
                        || self.prog.generic_impl_fn_targs.contains_key(&candidate)
                })
            {
                return Ok(None);
            }
            let Some(own) = group.iter().copied().find(|id| self.prog.str_ref_impl_headers.get(id) == Some(header)) else {
                return Ok(None);
            };
            if self.prog.sigs[own as usize].params.first() != Some(inner) || self.own_method_at(x, *inner, method) {
                return Ok(None);
            }
            return self.ref_impl_call(recv, own, 1, None, gargs, margs, expected, msp).map(Some);
        }
        let Some(&p0) = self.prog.sigs[id as usize].params.first() else { return Ok(None) };
        // (and whether a step derefs a shared reference)
        let (mut cur, mut k, mut shared) = (t, 0usize, false);
        while cur != p0 {
            let Ty::Ref(m, i) = cur else { return Ok(None) };
            shared |= !m;
            cur = *i;
            k += 1;
        }
        // (at the first step the receiver as it is, which the probe above takes; at `&X`, by value, a method of X's own
        // whose self is `&X` comes first)
        if k == 0 || k >= n || (k == n - 1 && self.own_method_at(x, cur, method)) {
            return Ok(None);
        }
        let mut a0 = recv.clone();
        for _ in 0..k {
            a0 = Expr::Paren(Box::new(Expr::Unary("*".into(), Box::new(a0), Default::default())));
        }
        // (a `self` of `impl Tr for &mut X` reborrows what it reaches, `&mut **r`, as rustc's adjustment does: through a
        // shared reference that is E0596, not a move)
        if matches!(p0, Ty::Ref(true, _)) {
            if shared {
                return err(expr_start(recv), "cannot borrow data in a `&` reference as mutable (E0596)");
            }
            a0 = Expr::Ref(true, Box::new(Expr::Unary("*".into(), Box::new(a0), Default::default())));
        }
        let mut args = vec![a0];
        args.extend(margs.iter().cloned());
        let c = Expr::Call(Box::new(with_targs(&f, gargs, msp.at)), args);
        self.keep_overload.set(Some(id));
        let r = self.expr(&c, expected).map(Some);
        self.keep_overload.set(None);
        r
    }

    pub(crate) fn prim_trait_method(&mut self, e: &Expr, expected: Option<Ty>) -> R<Option<V>> {
        let Expr::MethodCall(recv, method, gargs, margs, msp) = e else { unreachable!() };
        let recv: &Expr = recv;
        let tf: Option<&[GArg]> = (!gargs.is_empty()).then_some(&gargs[..]);
        // (接尾辞のない整数リテラル `5.d()` は i32)
        let lit_int = matches!(strip_paren(recv), Expr::Lit(t, _) if matches!(lit::lit(t), Some(Lit::Int(i)) if i.suffix().is_empty()));
        let Some(mut t) = self.peek(recv).or(lit_int.then_some(Ty::I32)) else {
            return Ok(None);
        };
        // (`4.f()` with `impl U for isize`: the literal takes the one integer type that has the method)
        if lit_int && t.is_int() && self.prog.prim_self_method(t, method).is_none() {
            let ints = [Ty::I8, Ty::I16, Ty::I32, Ty::I64, Ty::I128, Ty::Isize, Ty::U8, Ty::U16, Ty::U32, Ty::U64, Ty::U128, Ty::Usize];
            let with: Vec<Ty> = ints.into_iter().filter(|&i| self.prog.prim_self_method(i, method).is_some()).collect();
            if let [only] = with[..] {
                t = only;
            }
        }
        // (`().m()` with `impl Tr for ()` (its `#tuple0::m`, or the trait's default): `<() as Tr>::m(recv)`, the receiver
        // borrowed as the method's self takes it)
        if matches!(t, Ty::Unit | Ty::Ref(_, Ty::Unit)) {
            let written = self.ann_init == e as *const Expr as usize;
            if let Some(r) = self.unit_trait_method(recv, t, method, (gargs, margs), *msp, expected, written)? {
                return Ok(Some(r));
            }
        }
        if let Ty::Struct(vs) = self.strip_refs(t)
            && self.prog.structs[self.prog.base_of(vs) as usize].name == "Vec"
        {
            // A Vec can borrow its slice to call a method on `&[T]`.
            if gargs.is_empty() && self.prog.method(vs, method).is_none() {
                let name = format!("__slice::__ref_{method}");
                if self.prog.overloads.get(&name).is_some_and(|group| group.len() > 1) {
                    // The slice call resolves overloaded methods using the concrete receiver type.
                    let c = mcall(mcall(recv.clone(), "as_slice", vec![]), method, margs.to_vec());
                    return self.expr(&c, expected).map(Some);
                }
                let slice_ty = Ty::Slice(&Ty::Unit);
                if (!Program::std_inherent(slice_ty, method) || Program::mut_self_inherent(slice_ty, method))
                    && let Some(&id) = self.prog.index.get(&name)
                    && matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(false, Ty::Slice(_))))
                    && self.vec_fields(vs).is_some()
                {
                    let mut place = recv.clone();
                    let mut source = t;
                    while let Ty::Ref(_, inner) = source {
                        place = Expr::Unary("*".into(), Box::new(place), Default::default());
                        source = *inner;
                    }
                    let slice = Expr::Ref(false, Box::new(Expr::Unary("*".into(), Box::new(place), Default::default())));
                    let mut args = vec![slice];
                    args.extend(margs.iter().cloned());
                    let c = Expr::Call(Box::new(with_targs(&name, gargs, msp.at)), args);
                    return self.expr(&c, expected).map(Some);
                }
            }
            // Methods defined on [T] can also borrow the slice mutably.
            if !self.prog.slice_impls.is_empty()
                && let Some((_, _, element)) = self.vec_fields(vs)
                && !Program::std_inherent(Ty::Slice(intern(element)), method)
                && let Some(id) = self.prog.prim_self_method(Ty::Slice(intern(element)), method)
                && let Some(Ty::Ref(mutable, _)) = self.prog.sigs[id as usize].params.first().copied()
                && self.prog.self_method(vs, method).is_none()
                && self.prog.impl_default_method(vs, method).is_none()
                && !self.prog.blanket_method(method).is_some_and(|id| {
                    let sig = &self.prog.sigs[id as usize];
                    sig.trait_of.as_deref().or(sig.impl_trait.as_deref())
                        .is_some_and(|trait_name| self.prog.blanket_bounds.get(trait_name).is_none_or(|bounds| {
                            blanket_impls_hold(self.prog, Ty::Struct(vs), bounds, &mut vec![], &mut vec![])
                        }))
                })
            {
                let slice = Ty::Slice(intern(element));
                let place = Expr::Index(Box::new(paren(recv.clone())), Box::new(full_range()), *msp);
                let receiver = Expr::Ref(mutable, Box::new(place));
                let call = self.keep_expr(Expr::MethodCall(Box::new(receiver), method.clone(), gargs.clone(), margs.clone(), *msp));
                if let Expr::MethodCall(receiver, ..) = call {
                    self.lets.insert(&**receiver as *const Expr as usize, Ty::Ref(mutable, intern(slice)));
                }
                return self.expr(call, expected).map(Some);
            }
        }
        if matches!(method.as_str(), "write" | "write_all" | "write_vectored")
            && matches!(t, Ty::Ref(true, Ty::Slice(Ty::U8))) && gargs.is_empty()
            && self.explicit_trait.as_ref().is_none_or(|(name, tr)| name != method || tr == "Write")
        {
            let borrowed = Expr::Ref(true, Box::new(recv.clone()));
            if let Some(call) = self.slice_io_ufcs("Write", method, &borrowed, margs) {
                return self.expr(&call, expected).map(Some);
            }
        }
        // At this probe step `&mut &[u8]` already is the slice implementation's `&mut Self`.
        if matches!(t, Ty::Ref(true, Ty::Ref(false, Ty::Slice(Ty::U8)))) && gargs.is_empty() {
            // In a slice trait implementation, use its own method on `self` before the prelude's I/O fallback.
            if self.user_code && self.explicit_trait.is_none()
                && matches!(strip_paren(recv), Expr::Path(None, p) if ident_of(p) == Some("self"))
                && let Some(trait_name) = self.prog.sigs.get(self.root as usize)
                    .and_then(|sig| sig.impl_trait.as_deref()).and_then(|name| name.split('<').next())
                && let Some(id) = self.trait_candidate_where(&format!("__slice::__ref_{method}"), trait_name.trim(), |id| {
                    self.prog.item_of[id as usize].is_some_and(|item| item < self.prog.prelude_from)
                        && self.prog.sigs[id as usize].params.first() == Some(&t)
                })
            {
                let args = std::iter::once(recv).chain(margs).cloned().collect();
                let call = Expr::Call(Box::new(path_expr(&self.prog.names[id as usize])), args);
                let previous = self.keep_overload.replace(Some(id));
                let result = self.expr(&call, expected);
                self.keep_overload.set(previous);
                return result.map(Some);
            }
            for tr in ["Read", "BufRead"] {
                if self.explicit_trait.as_ref().is_some_and(|(m, named)| m == method && named != tr) { continue; }
                if let Some(call) = self.slice_io_ufcs(tr, method, recv, margs) {
                    return self.expr(&call, expected).map(Some);
                }
            }
        }
        // `impl Tr for &[T]` のメソッド (`__slice::__ref_m`、self は &[T]): 受け手の型が &[T] のとき
        // (not one of a name the slice has a `&self` method of its own: `s.iter()` is the slice's, as rustc picks it
        // first. One with `&mut self`, `s.reverse()`, is reached only by the `&mut` autoref, after the trait's method,
        // whose self is the receiver as it is)
        if let Ty::Ref(false, Ty::Slice(_)) = t {
            let f = format!("__slice::__ref_{method}");
            let st = self.strip_refs(t);
            let inherent_first = crate::program::Program::std_inherent(st, method) && !crate::program::Program::mut_self_inherent(st, method);
            // (not one that takes the receiver by reference, `impl Read for &[u8]`'s `read(&mut self)`, when a trait's
            // default method for `&[T]` takes it as it is: object's `ReadRef::read(self)`, an earlier probe step)
            let own = self.prog.index.get(&f).copied().filter(|_| !inherent_first);
            let by_value_default = own
                .filter(|&id| matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(_, Ty::Ref(..)))))
                .filter(|_| self.explicit_trait.as_ref().is_none_or(|(m, _)| m != method))
                .and_then(|_| self.prog.ref_self_default(t, method, None, |_| true).ok().flatten())
                .filter(|&d| self.prog.sigs[d as usize].has_self && !matches!(self.prog.sigs[d as usize].params.first(), Some(Ty::Ref(..))))
                .filter(|&d| !self.prog.sigs[d as usize].trait_of.as_deref().is_some_and(|tr| self.prog.ref_trait_hidden(tr)));
            if let Some(d) = by_value_default {
                self.check_unsafe_call(d, msp.start)?;
                let (v, vt) = self.expr(recv, None)?;
                let Some(v) = v else { return Ok(Some((None, Ty::Never))) };
                let args: Vec<&Expr> = margs.iter().collect();
                return self.call_fn(d, Some((v, vt)), &args, tf, expected, SP).map(Some);
            }
            if let Some(id) = own {
                let a0 = match self.prog.sigs[id as usize].params.first() {
                    Some(Ty::Ref(m, Ty::Ref(..))) => Expr::Ref(*m, Box::new(recv.clone())),
                    _ => recv.clone(),
                };
                let mut args = vec![a0];
                args.extend(margs.iter().cloned());
                let c = Expr::Call(Box::new(with_targs(&f, gargs, msp.at)), args);
                return self.expr(&c, expected).map(Some);
            }
        }
        if let Ty::Ref(_, slice @ Ty::Slice(_)) = t
            && !self.prog.ref_impl_defaults(method).is_empty()
        {
            let named = self.explicit_trait.as_ref().filter(|(name, _)| name == method).map(|(_, tr)| tr.as_str());
            let overridden = self.prog.prim_self_method(t, method).is_some_and(|id| self.self_fits(id, t));
            if !overridden && (named.is_some() || !self.own_method_at(*slice, t, method)) {
                let visible = |tr: &str| {
                    let short = tr.rsplit("__").next();
                    self.traits_in_scope().is_none_or(|scope| {
                        scope.iter().any(|name| name == tr)
                            || !scope.iter().any(|name| name.rsplit("__").next() == short)
                    })
                        && !self.prog.ref_trait_hidden(tr)
                };
                let default = self.prog.ref_self_default(t, method, named, visible)
                    .map_err(|_| self.at(msp.at, format!("multiple applicable items in scope for `{method}` (E0034)")))?;
                if let Some(id) = default {
                    let sig = &self.prog.sigs[id as usize];
                    let Some(tr) = self.slice_ref_trait_path(sig, t) else { return Ok(None) };
                    // The ordinary call path keeps a receiver reborrow alive
                    // when the default method returns a reference to its Self.
                    let source = format!("<{} as {tr}>::{method}", self.prog.tn(t));
                    let Ok(Expr::Path(owner, mut path)) = crate::parse::parse_expr_at(&source, msp.at) else { return Ok(None) };
                    path.segs.last_mut().unwrap().args = gargs.clone();
                    let receiver = match sig.params.first() {
                        Some(Ty::Ref(m, Ty::Param(0))) => Expr::Ref(*m, Box::new(recv.clone())),
                        _ => recv.clone(),
                    };
                    let args = std::iter::once(receiver).chain(margs.iter().cloned()).collect();
                    let call = self.keep_expr(Expr::Call(Box::new(Expr::Path(owner, path)), args));
                    return self.expr(call, expected).map(Some);
                }
            }
        }
        // (impls of traits of one method for `X<T>`, `&X<T>`, `&&X<T>`.. with bounds, `(&&&&&&x).value_parser()` of
        // clap's autoref specialization: the probe's steps, each a level, pick the first whose bounds hold)
        if matches!(t, Ty::Ref(..)) && let Some(r) = self.ref_level_probe_call(recv, t, method, gargs, margs, expected, msp.at)? {
            return Ok(Some(r));
        }
        // (`impl Tr for &&str` / `for &&S`: `T::__ref___ref_m`, for a receiver of type &&T, as rustc probes: a method whose
        // self is the receiver as it is comes first (`impl Tr for &str`'s `&self` one), then one that takes it by
        // reference)
        if let Ty::Ref(_, Ty::Ref(_, inner2)) = t {
            let lookup = |pre: &str| -> Option<u32> {
                match **inner2 {
                    Ty::Struct(sid) => self.prog.method(sid, &format!("{pre}{method}")),
                    it if it.is_int() || it.is_float() || matches!(it, Ty::Bool | Ty::Char | Ty::Str) => {
                        self.prog.index.get(&format!("{}::{pre}{method}", self.prog.tn(it))).copied()
                    }
                    _ => None,
                }
            };
            let self_is = |id: u32, want: Ty| self.prog.sigs[id as usize].params.first() == Some(&want);
            let by_ref = |id: u32| matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(_, p)) if **p == t);
            // (`Second::m(&rr)`: the impl of the trait the call named, among those of one name. None when that impl
            // leaves the method out: the trait's default, as the call without this probe finds it)
            let named = self.explicit_trait.as_ref().filter(|(m, _)| m == method).map(|(_, tr)| tr.clone());
            let of_named = |id: u32| match &named {
                Some(tr) => self.trait_candidate(&self.prog.names[id as usize].clone(), tr),
                None => Some(id),
            };
            let outer = lookup("__ref___ref_").and_then(of_named);
            // (the method's own type arguments, `rr.size::<u16>()`, go with the call)
            let callee = |f: &str| with_targs(f, gargs, msp.at);
            // (`impl Tr for &str`'s `&self` method: its self is the receiver as it is)
            // (with a trait named, only that trait's)
            let shadow = lookup("__ref_")
                .and_then(of_named)
                .filter(|&o| self_is(o, t) && !outer.is_some_and(|id| self_is(id, t)))
                .filter(|&o| named.as_ref().is_none_or(|tr| self.prog.sigs[o as usize].impl_trait.as_deref().is_some_and(|it| it.split('<').next().unwrap_or(it).trim() == tr.as_str())));
            // (and with no impl for `&&T`: the `&self` method of the one for `&T` takes the receiver as it is, at the
            // probe's first step, `(&x).f()` of `x: &u32` with `impl Tr for &u32`)
            if let Some(o) = shadow {
                let f = self.prog.names[o as usize].clone();
                let mut args = vec![recv.clone()];
                args.extend(margs.iter().cloned());
                let c = Expr::Call(Box::new(callee(&f)), args);
                self.keep_overload.set(Some(o));
                let r = self.expr(&c, expected).map(Some);
                self.keep_overload.set(None);
                return r;
            }
            if let Some(id) = outer {
                let shadowed = shadow.is_some();
                if (self_is(id, t) || by_ref(id)) && !shadowed {
                    let f = self.prog.names[id as usize].clone();
                    let a0 = if by_ref(id) {
                        let m = matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(true, _)));
                        Expr::Ref(m, Box::new(recv.clone()))
                    } else {
                        recv.clone()
                    };
                    let mut args = vec![a0];
                    args.extend(margs.iter().cloned());
                    let c = Expr::Call(Box::new(callee(&f)), args);
                    // (the overload chosen: the call of its name resolves to it, not to the group's first)
                    self.keep_overload.set(Some(id));
                    let r = self.expr(&c, expected).map(Some);
                    self.keep_overload.set(None);
                    return r;
                }
            }
            // A shared method of a string-reference impl can reborrow `&mut &str` as `&&str`.
            // For a dot call, the dereferenced receiver by value comes before that shared autoref.
            if let Ty::Ref(true, inner @ Ty::Ref(_, Ty::Str)) = t
                && let Some(first) = lookup("__ref_")
            {
                let name = &self.prog.names[first as usize];
                let group = self.prog.overloads.get(name).map(Vec::as_slice).unwrap_or(std::slice::from_ref(&first));
                let visible = |id: u32| {
                    let sig = &self.prog.sigs[id as usize];
                    sig.has_self && sig.self_ty == Some(*inner) && sig.impl_trait.as_deref().is_some_and(|tr| {
                        let tr = tr.split('<').next().unwrap_or(tr).trim();
                        named.as_deref().map_or_else(|| !self.prog.ref_trait_hidden(tr), |named| named == tr)
                    })
                };
                for (receiver, autoref) in [(*inner, None), (Ty::Ref(false, inner), Some(false))] {
                    if autoref.is_none() && named.is_some() {
                        continue;
                    }
                    let mut candidates = group.iter().copied().filter(|&id| self_is(id, receiver) && visible(id));
                    let Some(mut id) = candidates.next() else { continue };
                    if let Some(second) = candidates.next() {
                        // Arguments can determine the parameters of one trait, such as Offset<Start>.
                        // Two distinct traits with the same receiver remain ambiguous.
                        let overloads: Vec<_> = std::iter::once(id).chain([second]).chain(candidates).collect();
                        let trait_name = |id: u32| self.prog.sigs[id as usize].impl_trait.as_deref()
                            .map(|name| name.split('<').next().unwrap_or(name).trim());
                        let ambiguous = || self.at(msp.at, format!("multiple applicable items in scope for `{method}` (E0034)"));
                        if overloads.iter().any(|&candidate| trait_name(candidate) != trait_name(id)) {
                            return Err(ambiguous());
                        }
                        let args: Vec<_> = margs.iter().map(|arg| self.peek(arg).filter(|&ty| !self.prog.has_param(ty))).collect();
                        let mut applicable = overloads.into_iter().filter(|&id| {
                            let sig = &self.prog.sigs[id as usize];
                            let mut solution = vec![None; sig.generics.len()];
                            sig.params.len() == args.len() + 1 && sig.params[1..].iter().zip(&args)
                                .all(|(&param, arg)| arg.is_none_or(|ty| self.prog.match_ty(param, ty, &mut solution)))
                        });
                        id = applicable.next().ok_or_else(ambiguous)?;
                        if applicable.next().is_some() {
                            return Err(ambiguous());
                        }
                    }
                    return self.ref_impl_call(recv, id, 1, autoref, gargs, margs, expected, *msp).map(Some);
                }
            }
        }
        // (a receiver under more references than that: the probe's steps deref it to where a method of `impl Tr for
        // &X` takes it as it is, `rr.f()` of `rr: &&&str` (its `&self` one at `&&str`), `(&x).g()` of `x: &S` (a `self`
        // one at `&S`, where a method of X's own of the name would come first, which is left to the lookup))
        if matches!(t, Ty::Ref(_, Ty::Ref(..))) {
            if let Some(r) = self.deep_ref_impl_call(recv, t, method, gargs, margs, expected, *msp)? {
                return Ok(Some(r));
            }
        }
        // (`impl Tr for &i32` / `impl Tr for &S`: `T::__ref_m` with self `&&T`, for a receiver of type &T)
        if let Ty::Ref(_, inner) = t {
            let f = match *inner {
                Ty::Struct(sid) => self.prog.method(sid, &format!("__ref_{method}")).map(|id| self.prog.names[id as usize].clone()),
                it if it.is_int() || it.is_float() || matches!(it, Ty::Bool | Ty::Char | Ty::Str) => {
                    let f = format!("{}::__ref_{method}", self.prog.tn(it));
                    self.prog.index.contains_key(&f).then_some(f)
                }
                _ => None,
            };
            if let Some(f) = f {
                if let Some(&id0) = self.prog.index.get(&f) {
                    // (a named trait's impl among the overloads: `impl Other for &X` and `impl PartialEq for &X`)
                    // (that trait's impl for this receiver: `impl PartialEq for &TX<u8>` and `.. for &TX<u16>` share the
                    // group)
                    let fits = |c: u32| {
                        let sig = &self.prog.sigs[c as usize];
                        let Some(&Ty::Ref(_, Ty::Ref(_, s))) = sig.params.first() else { return true };
                        self.prog.match_ty(**s, *inner, &mut vec![None; sig.generics.len()])
                    };
                    // (and whose other parameters take the arguments as typed: `Pow::pow(&self.data, rhs)` of an `rhs:
                    // &u8` among num-bigint's `impl Pow<&u8> for &BigUint`, `.. Pow<&BigUint> ..`, `.. Pow<u8> ..`)
                    let arg_tys: Vec<Option<Ty>> = margs.iter().map(|a| self.peek(a).filter(|&t| !self.prog.has_param(t))).collect();
                    let args_fit = |c: u32| {
                        let sig = &self.prog.sigs[c as usize];
                        sig.params.len() == arg_tys.len() + 1
                            && sig.params[1..].iter().zip(&arg_tys).all(|(&p, a)| a.is_none_or(|at| self.prog.match_ty(p, at, &mut vec![None; sig.generics.len()])))
                    };
                    let id = match &self.explicit_trait {
                        Some((m, tr)) if m == method => self.trait_candidate_where(&f, tr, |c| fits(c) && args_fit(c))
                            .or_else(|| self.trait_candidate_where(&f, tr, fits)).or_else(|| self.trait_candidate(&f, tr)).unwrap_or(id0),
                        _ if let Some(visible) = self.traits_in_scope()
                            && let Some(group) = self.prog.overloads.get(&f) => {
                            let mut applicable = group.iter().copied().filter(|&id| {
                                fits(id) && self.prog.sigs[id as usize].impl_trait.as_deref().is_some_and(|tr| visible.iter().any(|t| t == tr))
                            });
                            match (applicable.next(), applicable.next()) {
                                (Some(id), None) => id,
                                _ => id0,
                            }
                        }
                        _ => id0,
                    };
                    // (a `&self` method, which takes the receiver by the autoref: X's own method of the name whose
                    // self is the receiver as it is comes first, at the probe's first step (`x.f()` of `x: &S` with
                    // `S::f(&self)` beside `impl Tr for &S`'s), the lookup's)
                    // (an impl for `&X` whose `self` is the receiver as it is: X's inherent `&self` method is at that
                    // step too, and inherent methods come first there, `(&b).pow(3u32)` with `Big::pow(&self, u32)`
                    // beside `impl Pow<u8> for &Big`)
                    let autoref = matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(_, Ty::Ref(..))));
                    let named = self.explicit_trait.as_ref().is_some_and(|(m, _)| m == method);
                    // (a number's own method is called below, as the lookup does not: `x.f()` of an `x: &u8` with `impl Tr
                    // for u8` beside `impl Tr for &u8`)
                    // (and with the trait named, its impl for the referent when that takes the receiver as it is:
                    // `Tr::f(x)` of an `x: &S` is `<S as Tr>::f(x)`, Self the referent, whose `&self` the `&S` is)
                    let named_own = named && autoref && self.explicit_trait.as_ref().is_some_and(|(_, tr)| {
                        self.trait_candidate(&format!("{}::{method}", self.ty_key(*inner)), tr)
                            .is_some_and(|c| self.prog.sigs[c as usize].params.first() == Some(&t))
                    });
                    if named_own || !named && (autoref || self.prog.sigs[id as usize].params.first() == Some(&t)) && self.own_method_at(*inner, t, method) {
                        if matches!(*inner, Ty::Struct(_)) {
                            return Ok(None);
                        }
                    } else {
                        let f = self.prog.names[id as usize].clone();
                        let a0 = match self.prog.sigs[id as usize].params.first() {
                            Some(Ty::Ref(m, Ty::Ref(..))) => Expr::Ref(*m, Box::new(recv.clone())),
                            _ => recv.clone(),
                        };
                        let mut args = vec![a0];
                        args.extend(margs.iter().cloned());
                        let c = Expr::Call(Box::new(with_targs(&f, gargs, msp.at)), args);
                        if id != id0 {
                            self.keep_overload.set(Some(id));
                        }
                        let r = self.expr(&c, expected).map(Some);
                        self.keep_overload.set(None);
                        return r;
                    }
                }
            } else if let Ty::Struct(sid) = *inner {
                // The reference impl's default uses the reference as Self. A referent method takes precedence
                // when its receiver already matches this reference, unless the call names the trait.
                let named = self.explicit_trait.as_ref().filter(|(m, _)| m == method).map(|(_, tr)| tr.clone());
                let wrap = match t { Ty::Ref(m, _) => Some(m), _ => None };
                let same_receiver = self.prog.self_method_at(sid, method, wrap)
                    .or_else(|| self.prog.impl_default_method(sid, method))
                    .is_some_and(|id| matches!(self.prog.sigs[id as usize].params.first(),
                        Some(Ty::Ref(m, inner)) if Some(*m) == wrap && !matches!(**inner, Ty::Ref(..))));
                let default = if named.is_some() || !same_receiver {
                    self.prog.ref_self_default(t, method, named.as_deref(), |_| true)
                        .map_err(|_| self.at(msp.at, format!("multiple applicable items in scope for `{method}` (E0034)")))?
                } else {
                    None
                };
                if let Some(d) = default {
                    self.check_unsafe_call(d, msp.start)?;
                    let a0 = match self.prog.sigs[d as usize].params.first() {
                        Some(Ty::Ref(m, _)) => Expr::Ref(*m, Box::new(recv.clone())),
                        _ => recv.clone(),
                    };
                    let a0: &Expr = self.keep_expr(a0);
                    let (v, vt) = self.expr(a0, None)?;
                    let Some(v) = v else { return Ok(Some((None, Ty::Never))) };
                    let args: Vec<&Expr> = margs.iter().collect();
                    return self.call_fn(d, Some((v, vt)), &args, tf, expected, SP).map(Some);
                }
            }
        }
        while let Ty::Ref(_, i) = t {
            t = *i;
        }
        let name = method.clone();
        // str / スライス / 配列への trait 実装 (`impl Hash for str` / `for [T]`): 受け手は &str / &[T] (fat) か &[T; N]
        // (not of a name `[T]` / `str` has a method of its own: that one first)
        if matches!(t, Ty::Str | Ty::Slice(_) | Ty::Array(..)) {
            if matches!(t, Ty::Str | Ty::Slice(_)) && crate::program::Program::std_inherent(t, &name) {
                // (rustc's autoderef reaches `&mut [T]` itself, where the `&mut self` method takes it as it is)
                let mut_recv = || {
                    self.peek(recv).is_some_and(|mut rt| {
                        while let Ty::Ref(m, i) = rt {
                            if matches!(i, Ty::Slice(_) | Ty::Str) {
                                return m;
                            }
                            rt = *i;
                        }
                        false
                    })
                };
                if self.prog.std_inherent_first(t, &name, mut_recv, || self.prog.prim_self_method(t, &name)) {
                    return Ok(None);
                }
            }
            // (an array's method of a trait implemented for slices, `impl<T> Tr for [T]`, when none is the array's: the
            // array unsized to the slice, as rustc's probe reaches `[T]` after `[T; N]`. Not a name the slice has a
            // method of its own, which the probe takes first)
            let mut unsize = None;
            let indexed = match name.as_str() {
                "index" | "index_mut" => margs.first().and_then(|k| self.peek(k)).and_then(|key| self.prog.index_method(t, key, &name)),
                _ => None,
            };
            let found = if let Some((id, matched, _)) = indexed {
                if let Ty::Array(_, n) = t && matched != t {
                    unsize = Some((matched, n));
                }
                Some(id)
            } else {
                // (not a blanket impl's method whose bounds do not hold of the receiver: an array's `bytes.len()`
                // beside object's `impl<T: Read + Seek> ReadCacheOps for T`, where rustc's probe goes on to the slice)
                let prog = self.prog;
                let applies = |id: u32, t: Ty| {
                    let sig = &prog.sigs[id as usize];
                    // Index already tested the exact receiver and key above. A
                    // different array's impl cannot replace built-in indexing.
                    if matches!(name.as_str(), "index" | "index_mut")
                        && matches!(sig.impl_trait.as_deref(), Some("Index" | "IndexMut"))
                    {
                        return false;
                    }
                    prog.blanket_method(&name) != Some(id) || {
                        sig.trait_of.as_deref().or(sig.impl_trait.as_deref()).and_then(|tr| prog.blanket_bounds.get(tr))
                            .is_none_or(|bs| blanket_impls_hold(prog, t, bs, &mut vec![], &mut vec![]))
                    }
                };
                self.prog.prim_self_method(t, &name).filter(|&id| applies(id, t)).or_else(|| match t {
                    Ty::Array(e, n) if !crate::program::Program::std_inherent(Ty::Slice(e), &name) => {
                        let id = self.prog.prim_self_method(Ty::Slice(e), &name).filter(|&id| applies(id, Ty::Slice(e)))?;
                        unsize = Some((Ty::Slice(e), n));
                        Some(id)
                    }
                    _ => None,
                })
            };
            let Some(id) = found else {
                return Ok(None);
            };
            if !matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(..))) {
                return Ok(None);
            }
            let recv = if t == Ty::Str && self.is_string_deref(recv) {
                let mutable = matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(true, _)));
                self.keep_expr(Expr::Ref(mutable, Box::new(recv.clone())))
            } else {
                recv
            };
            // (an array the method borrows (`&self` / `&mut self`): its place, not a move out of it (`a.touch()` of
            // `a: [String; 1]`))
            let (v, vt) = if is_place_expr(recv) && matches!(self.peek(recv), Some(Ty::Array(..))) { self.read_no_move(recv)? } else { self.expr(recv, None)? };
            let Some(mut v) = v else { return Ok(Some((None, Ty::Never))) };
            let mut vt = vt;
            // (参照の参照は 1 段ずつ外し、&str / &[T] / &[T; N] で止める)
            while let Ty::Ref(_, i) = vt {
                if matches!(i, Ty::Str | Ty::Slice(_) | Ty::Array(..)) {
                    break;
                }
                // (`&&str` の値は `&str` (fat) の置き場所のアドレスで、`&str` の表現と同じ: 読まない)
                if !i.is_fat() {
                    v = self.b.ins().load(PTR, mf(), v, 0);
                }
                vt = *i;
            }
            if matches!(vt, Ty::Array(..)) {
                // (a `&mut self` method (`impl Touch for [i32; 2]`'s `fn touch(&mut self)`): a mutable borrow of the
                // array (E0596 when it is not `mut`; it needs the `mut`, for unused_mut))
                let mutable = matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(true, _)));
                // (a `&self` one: a shared borrow of the array, which a result that borrows from self holds
                // (`let r = a.head(); drop(a);` is E0505))
                if is_place_expr(recv) && matches!(self.peek(recv), Some(Ty::Array(..))) {
                    self.bk_borrow(recv, mutable, err_pos(recv));
                    if mutable {
                        self.bk_mut_use(recv);
                    }
                }
                vt = Ty::Ref(mutable, intern(vt));
            }
            // (the slice's method: the fat pointer (the array's address, N))
            if let (Some((st, n)), Ty::Ref(m, Ty::Array(..))) = (unsize, vt) {
                v = self.make_fat(v, n as i64);
                vt = Ty::Ref(m, intern(st));
            }
            let args: Vec<&Expr> = margs.iter().collect();
            // (an `unsafe fn` of the trait: E0133 outside `unsafe`, as for the other method calls)
            self.check_unsafe_call(id, msp.start)?;
            if indexed.is_some() {
                self.keep_overload.set(Some(id));
            }
            return self.call_fn(id, Some((v, vt)), &args, tf, expected, SP).map(Some);
        }
        // (a vector of core::arch too: `impl Vector for __m128i`'s `v.movemask()`)
        if !(t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char | Ty::Box(_) | Ty::Vec(_))) {
            return Ok(None);
        }
        // (`b.inc()` with `impl Inc for i32` and b: Box<i32>: the number's method, when the Box has none)
        // (also `Box<Box<i32>>`: the number at the bottom of the Boxes)
        let leaf = |mut t: Ty| {
            while let Ty::Box(i) = t {
                t = *i;
            }
            t
        };
        let boxed_num = |t: Ty| matches!(t, Ty::Box(_)) && { let i = leaf(t); i.is_int() || i.is_float() || matches!(i, Ty::Bool | Ty::Char) };
        // (the trait the call names for its lookup (method_pick's, or `Tr::m(x)`'s): its impl's method for the number,
        // else its default, before whatever method of the name the number has: `x.foo()` of A's default `foo(self)`
        // beside B's `foo(&self)`)
        let named = self.explicit_trait.as_ref().filter(|(m, _)| *m == name).and_then(|(_, tr)| {
            if !(t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char)) {
                return None;
            }
            let user = |d: u32| self.prog.item_of.get(d as usize).copied().flatten().is_some_and(|x| x < self.prog.prelude_from);
            let key = format!("{}::{name}", self.prog.tn(t));
            match self.trait_candidate(&key, tr) {
                Some(c) => user(c).then_some(c),
                None => self.trait_default(tr, &name, t).filter(|&d| user(d)),
            }
        });
        let Some(id) = named.or_else(|| self.prog.prim_self_method(t, &name)).or_else(|| match t {
            Ty::Box(_) if boxed_num(t) => self.prog.prim_self_method(leaf(t), &name),
            _ => None,
        }) else {
            return Ok(None);
        };
        // The prelude's borrowed Box iterator methods forward to the target's methods.
        // Use normal autoderef for these calls, including objects and wrappers that have their own `next`.
        if matches!(t, Ty::Box(_))
            && self.prog.sigs[id as usize].impl_trait.as_deref() == Some("Iterator")
            && self.prog.item_of.get(id as usize).copied().flatten().is_some_and(|i| i >= self.prog.prelude_from)
        {
            return Ok(None);
        }
        // (an `unsafe fn` of the impl: E0133 outside `unsafe`, as for any method. For a vector's overload group that mixes
        // safe and unsafe methods, only when every overload is unsafe: a safe one the overload choice may take is checked there)
        let group = self.prog.overloads.get(&self.prog.names[id as usize]).cloned().unwrap_or_else(|| vec![id]);
        if !matches!(t, Ty::Vec(_)) || group.iter().all(|&i| self.prog.sigs[i as usize].is_unsafe) {
            self.check_unsafe_call(id, msp.start)?;
        }
        // (`impl Tr for Box<S>`: only when the impl's self type is this Box; else the method is S's, through deref)
        if let Ty::Box(_) = t {
            let st = self.prog.sigs[id as usize].self_ty;
            let mut sol = vec![None; self.prog.sigs[id as usize].generics.len()];
            // (or a default method of a trait the program implements for this Box type, `impl Tr for Box<u8> {}`)
            let dflt = || self.prog.sigs[id as usize].has_body && self.prog.prim_impls.iter().any(|(pt, tr)| *pt == t && self.prog.traits.get(tr).is_some_and(|v| v.contains(&id)));
            if !st.is_some_and(|st| matches!(st, Ty::Box(_)) && self.prog.match_ty(st, t, &mut sol)) && !dflt() {
                // (a blanket impl's method on `Box<i32>`: the number's, through the deref (`(*b).m()`))
                // (the Box's value is the address of the number: it is the `&self` / `&mut self` receiver itself)
                if let Ty::Box(mut inner) = t {
                    let nested = matches!(inner, Ty::Box(_));
                    // (`x.m()` with x: `Box<Box<i32>>` and `self: Box<Self>`: the inner Box moves out of the outer ones, whose
                    // memory is freed)
                    if nested && matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Box(_))) {
                        if !boxed_num(t) {
                            return Ok(None);
                        }
                        let (v, mut vt) = self.expr(recv, Some(t))?;
                        let Some(mut v) = v else { return Ok(Some((None, Ty::Never))) };
                        while let Ty::Box(Ty::Box(i)) = vt {
                            let next = self.b.ins().load(PTR, mf(), v, 0);
                            self.free(v);
                            v = next;
                            vt = Ty::Box(i);
                        }
                        let args: Vec<&Expr> = margs.iter().collect();
                        return self.call_fn(id, Some((v, vt)), &args, tf, expected, SP).map(Some);
                    }
                    while let Ty::Box(i) = inner {
                        inner = i;
                    }
                    if inner.is_int() || inner.is_float() || matches!(*inner, Ty::Bool | Ty::Char) {
                        // (`self: Box<Self>`: the Box itself, moved)
                        if matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Box(_))) {
                            let (v, vt) = self.expr(recv, Some(t))?;
                            let Some(v) = v else { return Ok(Some((None, Ty::Never))) };
                            let args: Vec<&Expr> = margs.iter().collect();
                            return self.call_fn(id, Some((v, vt)), &args, tf, expected, SP).map(Some);
                        }
                        // (the receiver is borrowed, not moved: the Box stays the caller's)
                        let (v, vt) = self.read_no_move(recv)?;
                        let Some(mut v) = v else { return Ok(Some((None, Ty::Never))) };
                        let mut vt = vt;
                        while let Ty::Ref(_, i) = vt {
                            v = self.b.ins().load(PTR, mf(), v, 0);
                            vt = *i;
                        }
                        // (the Box's value is the address of what it holds: one load per inner Box)
                        while let Ty::Box(Ty::Box(i)) = vt {
                            v = self.b.ins().load(PTR, mf(), v, 0);
                            vt = Ty::Box(i);
                        }
                        let recv_arg = match self.prog.sigs[id as usize].params.first() {
                            Some(Ty::Ref(m, _)) => (v, Ty::Ref(*m, intern(*inner))),
                            _ => (self.b.ins().load(clif_ty(*inner).unwrap(), mf(), v, 0), *inner),
                        };
                        let args: Vec<&Expr> = margs.iter().collect();
                        return self.call_fn(id, Some(recv_arg), &args, tf, expected, SP).map(Some);
                    }
                }
                return Ok(None);
            }
        }
        // (`x.inc()` with `fn inc(&mut self)`: the address of x itself (through its references), not of a copy)
        if matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(true, _))) && (is_place_expr(recv) || matches!(self.peek(recv), Some(Ty::Ref(true, _)))) {
            let mut rt = self.peek(recv);
            // (the receiver's tree for the region check: the `&mut` itself, or `&mut x` of a place; through another
            // reference, the borrow is bounded by that one's region too, which is not followed)
            let mut recv_tree: Option<&Expr> = None;
            // (a place of a `&mut` (or `&mut &mut ..`) to the self type: the reborrow `&mut *x` (`&mut **x`), as rustc's
            // autoref takes it, so the borrow check holds the loan of `*x` for as long as the result needs it (two
            // `x.m()` of `fn m(&'static mut self)` are E0499))
            let mut through = 0;
            let mut it = rt;
            while let Some(Ty::Ref(true, i)) = it {
                through += 1;
                it = Some(*i);
            }
            let r = if through > 0 && through <= 4 && it == Some(t) && is_place_expr(recv) {
                let sp = crate::parse::Span { start: expr_start(recv), at: expr_start(recv) };
                let mut x = recv.clone();
                for _ in 0..through {
                    x = Expr::Unary("*".into(), Box::new(x), sp);
                }
                let re = self.keep_expr(Expr::Ref(true, Box::new(x)));
                let (v, vt) = self.expr(re, None)?;
                rt = Some(vt);
                recv_tree = Some(re);
                v.ok_or("internal: receiver without an address")?
            } else if matches!(rt, Some(Ty::Ref(true, _))) {
                // (a `&mut i32` (or `&mut &mut i32`): its value is the address; one load per extra reference)
                let (v, mut vt) = self.expr(recv, None)?;
                let mut v = v.ok_or("internal: receiver without a value")?;
                if !matches!(vt, Ty::Ref(_, Ty::Ref(..))) {
                    recv_tree = Some(recv);
                }
                while let Ty::Ref(_, i @ Ty::Ref(..)) = vt {
                    v = self.b.ins().load(PTR, mf(), v, 0);
                    vt = *i;
                }
                rt = Some(vt);
                v
            } else {
                let re = self.keep_expr(Expr::Ref(true, Box::new(recv.clone())));
                let (v, vt) = self.expr(re, None)?;
                rt = Some(vt);
                recv_tree = Some(re);
                v.ok_or("internal: receiver without an address")?
            };
            if rt == Some(Ty::Ref(true, intern(t))) {
                if let Some(x) = recv_tree {
                    self.rg_prim_recv(x, recv, 0);
                }
                let args: Vec<&Expr> = margs.iter().collect();
                return self.call_fn(id, Some((r, Ty::Ref(true, intern(t)))), &args, tf, expected, SP).map(Some);
            }
        }
        // (`a.loan()` / `id(&a).loan()` with `fn loan(&self) -> &Self`: the address of a itself, not of a copy, so the
        // result is `a` (`ptr::eq(r, &a)`))
        if matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(false, _))) && !lit_int && (is_place_expr(recv) || matches!(self.peek(recv), Some(Ty::Ref(..)))) {
            // (the receiver's tree for the region check: the reference passed, through shared references only)
            let mut recv_tree: Option<(&Expr, usize)> = None;
            // (a place reached through a `&mut` (`x: &mut u8`, `&mut &mut u8`, `&&mut u8`): the reborrow `&*x` (`&**x`),
            // as rustc's autoref takes it, which the borrow check holds the loan of while the result needs it (`let p =
            // x.m(); *x = 1; p` is E0506), and whose region the references it goes through bound)
            let (mut through, mut any_mut) = (0, false);
            let mut it = self.peek(recv);
            while let Some(Ty::Ref(m, i)) = it {
                through += 1;
                any_mut |= m;
                it = Some(*i);
            }
            let reborrow = any_mut && through <= 4 && it == Some(t) && is_place_expr(recv);
            let (r, rt) = if reborrow {
                let sp = crate::parse::Span { start: expr_start(recv), at: expr_start(recv) };
                let mut x = recv.clone();
                for _ in 0..through {
                    x = Expr::Unary("*".into(), Box::new(x), sp);
                }
                let re = self.keep_expr(Expr::Ref(false, Box::new(x)));
                let (v, vt) = self.expr(re, None)?;
                recv_tree = Some((re, 0));
                (v.ok_or("internal: receiver without an address")?, vt)
            } else if matches!(self.peek(recv), Some(Ty::Ref(..))) {
                let (v, mut vt) = self.expr(recv, None)?;
                let mut v = v.ok_or("internal: receiver without a value")?;
                let mut n = 0;
                let mut shared = true;
                while let Ty::Ref(m, i @ Ty::Ref(..)) = vt {
                    v = self.b.ins().load(PTR, mf(), v, 0);
                    shared &= !m;
                    vt = *i;
                    n += 1;
                }
                shared &= !matches!(vt, Ty::Ref(true, _)) || n == 0;
                if shared {
                    recv_tree = Some((recv, n));
                }
                (v, vt)
            } else {
                let re = self.keep_expr(Expr::Ref(false, Box::new(recv.clone())));
                let (v, vt) = self.expr(re, None)?;
                recv_tree = Some((re, 0));
                (v.ok_or("internal: receiver without an address")?, vt)
            };
            if matches!(rt, Ty::Ref(_, i) if *i == t) {
                if let Some((x, n)) = recv_tree {
                    self.rg_prim_recv(x, recv, n);
                }
                let args: Vec<&Expr> = margs.iter().collect();
                return self.call_fn(id, Some((r, Ty::Ref(false, intern(t)))), &args, tf, expected, SP).map(Some);
            }
            // (another shape: through a copy, below; the receiver is evaluated again only when it is a place)
            if !is_place_expr(recv) {
                let mut v = r;
                let mut vt = rt;
                while let Ty::Ref(_, i) = vt {
                    v = self.b.ins().load(clif_ty(*i).unwrap_or(PTR), mf(), v, 0);
                    vt = *i;
                }
                let a = self.temp(t);
                self.b.ins().store(mf(), v, a, 0);
                let args: Vec<&Expr> = margs.iter().collect();
                return self.call_fn(id, Some((a, Ty::Ref(false, intern(t)))), &args, tf, expected, SP).map(Some);
            }
        }
        // 受け手: 値ならそのまま、&self ならメモリに置いてそのアドレス
        let recv_mark = (self.bk.frames.len(), self.bk.frames.last().map_or(0, |f| f.len()));
        let (v, vt) = self.expr(recv, lit_int.then_some(t))?;
        let mut v = v.unwrap();
        let mut vt = vt;
        // (a receiver that is a reference (`id(&v).loan()`): dropping it frees nothing)
        let recv_is_ref = matches!(vt, Ty::Ref(..));
        while let Ty::Ref(_, i) = vt {
            v = self.b.ins().load(clif_ty(*i).unwrap_or(PTR), mf(), v, 0);
            vt = *i;
        }
        let (recv_v, recv_ty) = match self.prog.sigs[id as usize].params.first() {
            Some(Ty::Ref(m, _)) => {
                let a = self.temp(t);
                self.b.ins().store(mf(), v, a, 0);
                // (a receiver a call made, borrowed for a result that borrows it: the temporary is freed at the end
                // of the statement (E0716 when the result is used after: `let r = mk().loan(); *r`), as for a struct's)
                if self.bk_on() && !is_place_expr(recv) && !recv_is_ref && self.bk_ret_from(id, 0) {
                    self.bk_temp_borrow(recv, *m, t);
                }
                (a, Ty::Ref(*m, intern(t)))
            }
            _ => (v, t),
        };
        let apart = if recv_is_ref { None } else { self.recv_apart_begin(id, recv_ty, recv_mark, false, None) };
        let args: Vec<&Expr> = margs.iter().collect();
        let r = self.call_fn(id, Some((recv_v, recv_ty)), &args, tf, expected, SP).map(Some);
        if let Some(t0) = apart {
            self.bk_call_temps_end(t0);
        }
        r
    }

    /// The prelude's `sum` / `product` (name) of numbers or references to them (item) into a type that is no number
    /// (s): std implements Sum and Product of them for numbers only (`let s: String = v.iter().sum()`, E0277). Not of a
    /// type with a parameter, a placeholder or a hole, nor in a program that implements the trait itself
    fn sum_of_numbers_into_other(&self, name: &str, s: Ty, item: Ty) -> bool {
        let number = |t: Ty| t.is_int() || t.is_float();
        if number(s) || !matches!(item, Ty::Ref(false, i) if number(*i)) && !number(item) {
            return false;
        }
        let prog = self.prog;
        if prog.has_param(s) || has_hole(prog, s) || prog.holds_placeholder(s, 0) || matches!(s, Ty::Dyn(_) | Ty::Never) {
            return false;
        }
        let tr = if name == "Iterator::sum" { "Sum" } else { "Product" };
        !prog.sigs.iter().zip(&prog.item_of).any(|(sig, item)| {
            item.is_some_and(|i| i < prog.prelude_from)
                && sig.impl_trait.as_deref().is_some_and(|t| t.split('<').next().unwrap_or(t).trim().rsplit("::").next() == Some(tr))
        })
    }

    /// The receiver's sources (from recv_mark) of an iterator's items (items_of_iterated) when it iterates `&mut X` of
    /// bases (iterated_mut_refs): the loans the `&mut` is of a local of type X are held until the call, not in the
    /// items, as the regions of X outlive its local. Returns where the call's temporaries start (bk_call_temps_end)
    fn iter_items_apart(&mut self, recv_mark: (usize, usize), bases: &[Ty]) -> Option<usize> {
        if bases.is_empty() {
            return None;
        }
        let at = recv_mark.0.checked_sub(1).filter(|&i| self.bk.frames.get(i).is_some_and(|f| f.len() > recv_mark.1))?;
        let t0 = self.bk.call_temps.len();
        let srcs: Vec<borrowck::Src> = self.bk.frames[at].drain(recv_mark.1..).collect();
        self.bk_call_temp_all(&srcs);
        let keep: Vec<borrowck::Src> = srcs.into_iter().filter(|s| match *s {
            borrowck::Src::Loan(l) => {
                let lo = &self.bk.loans[l as usize];
                !(lo.mutable && lo.place.proj.is_empty() && bases.contains(&self.bk.locals[lo.place.local as usize].ty))
            }
            borrowck::Src::Local(_) => true,
        }).collect();
        self.bk.frames[at].extend(keep);
        Some(t0)
    }

    /// A prelude Iterator method that takes self by value and gives what is made of its items only (`collect`, `sum`,
    /// `last`, `max` ..)
    fn items_of_iterated(&self, id: u32) -> bool {
        let prog = self.prog;
        prog.item_of.get(id as usize).copied().flatten().is_some_and(|i| i >= prog.prelude_from)
            && prog.names.get(id as usize).and_then(|n| n.rsplit("::").next()).is_some_and(|m| {
                matches!(m, "collect" | "sum" | "product" | "last" | "max" | "min" | "max_by" | "min_by" | "max_by_key"
                    | "min_by_key" | "reduce" | "count" | "partition" | "unzip")
            })
    }

    /// The iterators `&mut X` that a value of type t iterates, itself or through the prelude's adapters
    /// (`Take<&mut Iter<T>>` of `it.by_ref().take(2)`): their X. Not what an adapter yields (Peekable's item, Once's)
    fn iterated_mut_refs(&self, t: Ty, out: &mut Vec<Ty>, depth: u32) {
        if depth > 8 {
            return;
        }
        match t {
            Ty::Ref(true, x @ Ty::Struct(_)) => out.push(*x),
            Ty::Struct(s) => {
                let base = self.prog.base_of(s);
                if !self.prog.struct_item.get(base as usize).is_some_and(|&i| i >= self.prog.prelude_from) {
                    return;
                }
                let n = match self.prog.structs[base as usize].name.as_str() {
                    "Zip" | "Chain" => 2,
                    "Map" | "Filter" | "FilterMap" | "Enumerate" | "Take" | "Fuse" | "Skip" | "TakeWhile" | "FlatMap" | "Flatten"
                    | "FlattenRef" | "Rev" | "StepBy" | "Peekable" | "SkipWhile" | "Scan" | "Inspect" | "MapWhile" | "Copied"
                    | "Cloned" | "Cycle" => 1,
                    _ => return,
                };
                for &a in self.prog.structs[s as usize].args.iter().take(n) {
                    self.iterated_mut_refs(a, out, depth + 1);
                }
            }
            _ => {}
        }
    }

    /// `x.by_ref()` of a place x: a call of a method that returns the reference it takes of its receiver (Iterator's
    /// and Read's `fn by_ref(&mut self) -> &mut Self`, or the program's `fn me(&mut self) -> &mut Self`), the same
    /// value as `&mut x`
    fn returns_own_receiver(&self, e: &Expr) -> bool {
        let Expr::MethodCall(x, m, gargs, args, _) = strip_paren(e) else { return false };
        if !gargs.is_empty() || !args.is_empty() || !is_place_expr(strip_paren(x)) {
            return false;
        }
        let Some(Ty::Ref(_, &t)) = self.peek(e) else { return false };
        if self.peek(x).map(|xt| self.strip_refs(xt)) != Some(t) {
            return false;
        }
        if m == "by_ref" {
            return true;
        }
        let Ty::Struct(sid) = t else { return false };
        self.prog.self_method_of(sid, m).or_else(|| self.prog.self_default_method(sid, m)).is_some_and(|id| {
            let sig = &self.prog.sigs[id as usize];
            sig.has_self && sig.params.len() == 1 && matches!(sig.params[0], Ty::Ref(..)) && sig.params[0] == sig.ret
        })
    }

    /// The loans of a `&place` receiver written as a value, for a result that borrows nothing of it: held until the
    /// call ends, not in the result; what the place itself holds (its local's sources) flows on
    fn ref_recv_apart_begin(&mut self, recv_mark: (usize, usize)) -> Option<usize> {
        // (the frame the receiver's sources went to, as in recv_apart_begin: a later one may be open by now)
        let at = recv_mark.0.checked_sub(1).filter(|&i| self.bk.frames.get(i).is_some_and(|f| f.len() > recv_mark.1))?;
        let apart_t0 = self.bk.call_temps.len();
        let srcs: Vec<borrowck::Src> = self.bk.frames[at].drain(recv_mark.1..).collect();
        self.bk_call_temp_all(&srcs);
        let mut keep: Vec<borrowck::Src> = vec![];
        for s in &srcs {
            let l = match *s {
                borrowck::Src::Loan(l) => self.bk.loans[l as usize].place.local,
                borrowck::Src::Local(l) => l,
            };
            if self.bk.locals.get(l as usize).is_some_and(|x| x.refs) && !keep.iter().any(|k| matches!(k, borrowck::Src::Local(m) if *m == l)) {
                keep.push(borrowck::Src::Local(l));
            }
        }
        self.bk.frames[at].extend(keep);
        Some(apart_t0)
    }

    /// A receiver by value whose regions the result is kept apart from (recv_apart): what it holds lives until the
    /// call (bk_call_temps_end of the result), not in the result
    pub(crate) fn recv_apart_begin(&mut self, id: u32, recv_ty: Ty, recv_mark: (usize, usize), via_deref: bool, split: Option<bool>) -> Option<usize> {
        let apart_t0 = self.bk.call_temps.len();
        // (a `&self` / `&mut self` method whose result names no lifetime, tokio oneshot's `inner.poll_recv(cx)` of
        // `fn poll_recv(&self, cx: &mut Context<'_>) -> Poll<Result<T, RecvError>>`: the receiver's loans are held
        // until the call; the result holds what the receiver points to, not the loans of the reference it is)
        // (the frame the receiver's sources went to: later ones, a `&mut self` receiver's that holds references
        // (into_recv), are the arguments')
        let at = recv_mark.0.checked_sub(1).filter(|&i| self.bk.frames.get(i).is_some_and(|f| f.len() > recv_mark.1));
        if self.bk_on()
            && matches!(recv_ty, Ty::Ref(..))
            && at.is_some()
            && self.bk_ret_names_no_region(id)
            && !self.static_result(&self.prog.sigs[id as usize])
        {
            let at = at.unwrap();
            let srcs: Vec<borrowck::Src> = self.bk.frames[at].drain(recv_mark.1..).collect();
            // (a `&self` receiver's loans are held through the arguments here; a `&mut self` one's are not: its
            // two-phase borrow, reserved now and activated at the call (bk_late), keeps them live until then)
            if matches!(recv_ty, Ty::Ref(false, _)) {
                self.bk_call_temp_all(&srcs);
            }
            let mut keep: Vec<borrowck::Src> = vec![];
            let mut seen: Vec<u32> = vec![];
            for s in &srcs {
                let l = match *s {
                    borrowck::Src::Loan(l) => self.bk.loans[l as usize].place.local,
                    borrowck::Src::Local(l) => l,
                };
                if seen.contains(&l) || !self.bk.locals.get(l as usize).is_some_and(|x| x.refs) {
                    continue;
                }
                seen.push(l);
                let held = match self.bk.locals[l as usize].ty {
                    Ty::Ref(_, u) => self.bk_copy_out_of(l, *u),
                    _ => l,
                };
                keep.push(borrowck::Src::Local(held));
            }
            self.bk.frames[at].extend(keep);
            return Some(apart_t0);
        }
        // (an iterator's items, collected or summed, of an iterator through `&mut X` (`it.by_ref().take(2).collect()`
        // of `it: Iter<'a, T>`): X's items, which never hold the loan of X's local the `&mut` is (the regions of its
        // type outlive it). That loan is held until the call; what the local holds flows on)
        if at.is_some() && self.bk_on() && self.items_of_iterated(id) {
            let mut bases = vec![];
            self.iterated_mut_refs(recv_ty, &mut bases, 0);
            // (not an X whose `&mut` is in the receiver's type elsewhere too, as an item: `(&mut a).zip(once(&mut b))`
            // of two ranges gives `&mut b` in its items, whose loan is of a local of type X as the one of `a` is)
            if !bases.is_empty() {
                let mut all = vec![];
                mut_refs_in(self.prog, recv_ty, &mut all, 0);
                let count = |v: &[Ty], x: Ty| v.iter().filter(|&&y| y == x).count();
                let given = bases.clone();
                bases.retain(|&x| count(&all, x) == count(&given, x));
            }
            if let Some(t0) = self.iter_items_apart(recv_mark, &bases) {
                return Some(t0);
            }
        }
        let kind = if self.bk_on()
            && self.bk.frames.len() == recv_mark.0
            && self.bk.frames.last().is_some_and(|f| f.len() > recv_mark.1)
        {
            if split.is_some() {
                split
            } else if self.static_result(&self.prog.sigs[id as usize]) && !self.bk_ret_from(id, 0) {
                Some(true)
            } else if !via_deref && !matches!(recv_ty, Ty::Ref(..)) {
                self.recv_apart(id, recv_ty)
            } else {
                None
            }
        } else {
            None
        };
        let kind = kind?;
        let srcs: Vec<borrowck::Src> = self.bk.frames.last_mut().map(|f| f.drain(recv_mark.1..).collect()).unwrap_or_default();
        self.bk_call_temp_all(&srcs);
        // (a pinned reference's loans are held until the call; what the borrowed place itself borrows, of the types the
        //  result shares with it, flows on: `Pin::new_unchecked(&mut fut).poll(cx)`'s `Ready(v)`, v of `F::Output`,
        //  outlives `fut`)
        if !kind {
            // (a named pin local of the receiver's own type, `let mut future = Pin::new_unchecked(&mut fut);
            // future.as_mut().poll(cx)`: its loan of the future is not what the result holds; what the future it
            // points to holds is)
            let pinned = match recv_ty {
                Ty::Struct(pin) if self.prog.is_prelude_pin(pin) => match self.prog.structs[pin as usize].args.as_slice() {
                    [Ty::Ref(true, future)] => Some(**future),
                    _ => None,
                },
                _ => None,
            };
            let mut keep: Vec<borrowck::Src> = vec![];
            let mut pins: Vec<u32> = vec![];
            for s in &srcs {
                let l = match *s {
                    borrowck::Src::Loan(l) => self.bk.loans[l as usize].place.local,
                    borrowck::Src::Local(l) => l,
                };
                // (not a temporary of the pin itself, which holds the loan: `unsafe { Pin::new_unchecked(&mut t) }`)
                let pin_temp = self.bk.locals.get(l as usize).is_some_and(|x| x.name.starts_with('<') && (matches!(x.ty, Ty::Ref(..)) || x.ty == recv_ty));
                if let Some(future) = pinned.filter(|_| !pin_temp && self.bk.locals.get(l as usize).is_some_and(|x| x.ty == recv_ty)) {
                    if !pins.contains(&l) {
                        pins.push(l);
                        let pointee = self.bk_pinned_contents(l, future);
                        keep.push(borrowck::Src::Local(pointee));
                    }
                    continue;
                }
                if !pin_temp && self.bk.locals.get(l as usize).is_some_and(|x| x.refs) && !keep.iter().any(|k| matches!(k, borrowck::Src::Local(m) if *m == l)) {
                    keep.push(borrowck::Src::Local(l));
                }
            }
            if let Some(f) = self.bk.frames.last_mut() {
                f.extend(keep);
            }
        }
        Some(apart_t0)
    }

    /// 型引数を解いて、呼ぶべき関数 (インスタンス / trait 実装) とそのシグネチャを決める
    /// turbofish (`f::<A, B>`) で決まる型パラメータ
    /// the kind of a const argument as written (`true` / `{ false }`: bool, `'c'`: char, `3`: an integer, `N`: a named
    /// const's own type), for a parameter's declared type: (kind, its name in the message)
    pub(crate) fn const_arg_kind(&self, a: &GArg) -> Option<(&'static str, &'static str)> {
        // (`{true}`: a block of one boolean is a boolean too)
        let braced_bool = |e: &Expr| match e {
            Expr::Block(None, false, b) if b.stmts.len() == 1 => {
                matches!(&b.stmts[0], crate::parse::Stmt::Expr(Expr::Lit(s, _), false) if s == "true" || s == "false")
                    || matches!(&b.stmts[0], crate::parse::Stmt::Expr(Expr::Path(None, p), false) if p.segs.len() == 1 && matches!(p.segs[0].name.as_str(), "true" | "false"))
            }
            _ => false,
        };
        // (`flag::<N>()` with `const N: u8`: a named const's own type)
        let named_const = |n: &str| self.lookup(n).is_none().then(|| self.prog.const_index.get(n).map(|&ci| self.prog.consts[ci as usize].ty)).flatten();
        let kind_of = |t: Ty| match t {
            Ty::Bool => Some(("bool", "bool")),
            Ty::Char => Some(("char", "char")),
            t if t.is_int() => Some(("int", "integer")),
            _ => None,
        };
        match a {
            GArg::Ty(crate::parse::Ty::Path(None, q)) if q.segs.len() == 1 && q.segs[0].args.is_empty() && named_const(&q.segs[0].name).is_some() => {
                kind_of(named_const(&q.segs[0].name).unwrap())
            }
            GArg::Ty(t) if crate::ast_types::bool_arg(t).is_some() => Some(("bool", "bool")),
            GArg::Const(e) if braced_bool(e) => Some(("bool", "bool")),
            GArg::Const(Expr::Lit(s, _)) if s.starts_with('\'') => Some(("char", "char")),
            GArg::Const(Expr::Lit(s, _)) if s.starts_with(|c: char| c.is_ascii_digit()) => Some(("int", "integer")),
            _ => None,
        }
    }

    /// a turbofish argument against its parameter's kind: E0747 for a boolean where a type goes, "mismatched types" for
    /// a const argument of another kind than the parameter's declared type (out of line: the common calls do not reach
    /// it)
    #[inline(never)]
    fn turbofish_arg_kind(&self, sig: &FnSig, slot: usize, a: &GArg) -> R<()> {
        // (`get_flag::<false, 0xFF>()` with `const C: char`: a const argument of another kind than its parameter's
        // type)
        let const_slot = sig.generics.get(slot).filter(|(_, bs)| bs.iter().any(|b| b == crate::types::CONST_GENERIC));
        // (`identity::<true>(..)` with `fn identity<T>`: a boolean where a type goes)
        // (or any other constant: `func::<10_u32>()`, `f::<{ N }>()`)
        if const_slot.is_none() && sig.generics.get(slot).is_some() && (matches!(a, GArg::Ty(t) if crate::ast_types::bool_arg(t).is_some()) || matches!(a, GArg::Const(_))) {
            return err(SP, "constant provided when a type was expected (E0747)");
        }
        if let Some((_, bs)) = const_slot {
            let decl = bs.iter().find_map(|b| b.strip_prefix(crate::types::CONST_GENERIC)?.strip_prefix(':')).unwrap_or("usize");
            let decl = &*self.prog.const_decl(decl);
            let found = self.const_arg_kind(a);
            let kind = match decl {
                "bool" | "char" => decl,
                _ => "int",
            };
            if let Some((_, shown)) = found.filter(|(k, _)| *k != kind) {
                return err(SP, format!("mismatched types: expected `{decl}`, found {shown} (const argument)"));
            }
        }
        Ok(())
    }

    pub(crate) fn resolve_const_turbofish_arg(&self, expression: &Expr, declared: Option<&str>) -> R<Ty> {
        let argument = crate::ast_types::const_arg_syn(expression).or_else(|error| err(SP, error))?;
        if let Some(declared) = declared {
            self.prog.check_named_const_argument(&argument, declared, &|name| {
                self.env.params.iter().any(|(parameter, _)| parameter == name)
            }).or_else(|error| err(SP, error))?;
        }
        self.resolve_body_ty(&argument).or_else(|error| err(SP, error))
    }

    /// The lifetime arguments a call's path writes for the fn's own lifetimes (`lt::<'a>()`), as rustc counts them.
    /// When the fn has a late-bound lifetime, a path that writes another number than its early-bound ones is E0794;
    /// one that writes as many, and a method call's (`S.late::<'static>(&0)`), is the late_bound_lifetime_arguments
    /// lint (a warning unless denied). Without one, they are one for each of its own lifetimes (E0107)
    pub(crate) fn lifetime_args(&self, sig: &FnSig, tf: &[GArg], method_call: bool) -> R<()> {
        let n = tf.iter().filter(|a| matches!(a, GArg::Lifetime(_))).count();
        if n == 0 || !self.user_code {
            return Ok(());
        }
        let (early, late) = crate::program::lifetime_params(sig);
        let m = "cannot specify lifetime arguments explicitly if late bound lifetime parameters are present";
        if late {
            return match (method_call || n == early, self.prog.deny_late_bound_args) {
                (false, _) => err(SP, format!("{m} (E0794)")),
                (true, true) => err(SP, m),
                (true, false) => Ok(()),
            };
        }
        if n != early {
            let what = if sig.has_self { "method" } else if sig.self_ty.is_some() || sig.trait_of.is_some() { "associated function" } else { "function" };
            let args = |k: usize| if k == 1 { "lifetime argument" } else { "lifetime arguments" };
            return err(SP, format!("{what} takes {early} {} but {n} {} {} supplied (E0107)", args(early), args(n), if n == 1 { "was" } else { "were" }));
        }
        Ok(())
    }

    /// The alias's fixed pieces seed the call. Keep its full shape for
    /// validation once the impl's arguments have been inferred.
    pub(crate) fn alias_self_arguments(&self, sig: &FnSig, pattern: Ty, sol: &mut [Option<Ty>]) {
        let Some(owner) = sig.self_ty.or_else(|| sig.trait_of.as_ref().map(|_| Ty::Param(0))) else { return };
        let mut args = vec![None; sol.len()];
        if self.prog.match_ty_exact(owner, pattern, &mut args) {
            for (slot, arg) in sol.iter_mut().zip(args) {
                *slot = slot.or(arg.filter(|&t| !self.prog.has_param(t)));
            }
        }
    }

    pub(crate) fn check_alias_self(&self, sig: &FnSig, (pattern, arity): (Ty, usize), at: Sp) -> R<()> {
        if let Some(owner) = sig.self_ty
            && !self.prog.match_ty_exact(pattern, owner, &mut vec![None; arity])
        {
            return err(at, format!("mismatched types: `{}` does not match the type alias in this call (E0308)", self.prog.tn(owner)));
        }
        Ok(())
    }

    pub(crate) fn turbofish_sol(&self, sig: &FnSig, turbofish: Option<&[GArg]>) -> R<Vec<Option<Ty>>> {
        let mut sol: Vec<Option<Ty>> = vec![None; sig.generics.len()];
        if let (Some(t), Some(st)) = (self.seg_self, sig.self_ty) {
            self.prog.match_ty(st, t, &mut sol);
        } else if let (Some(t), None, Some(_)) = (self.seg_self, sig.self_ty, &sig.trait_of) {
            // (a trait's default fn: Self is its first type parameter)
            if let Some(s0) = sol.first_mut() {
                *s0 = Some(t);
            }
        }
        // (a trait's method through a qualified path that writes the trait's arguments: its type parameters after
        // Self; a const one's argument is read as it was)
        if let (Some(wa), None, Some(_)) = (self.seg_targs.as_ref(), sig.self_ty, &sig.trait_of) {
            for (k, &a) in wa.iter().enumerate() {
                if let Some(x @ None) = sol.get_mut(1 + k) {
                    *x = Some(a);
                }
            }
        }
        if let Some(tf) = turbofish {
            // A trait declaration's method parameters follow Self and the trait's parameters.
            // The method turbofish cannot overwrite the arguments supplied by the trait bound or path.
            let first = sig.trait_of.as_ref().map_or(0, |tr| self.prog.trait_ngen.get(tr).copied().unwrap_or(1));
            // An impl's parameters also come first. A hidden parameter of an `impl Trait` argument cannot be named.
            // (the summary names an `impl Trait` argument's parameter `__impl` and its index: a user's `__implT` is not one)
            // (an impl's member only: a free fn's parameters are all its own, the prelude's `__exr_*` put the named
            // ones first; the many calls to those skip the list)
            let member = sig.self_ty.is_some() || sig.impl_of.is_some();
            let named: Vec<usize> = if member { (0..sig.generics.len()).filter(|&k| !hidden_param(&sig.generics[k].0)).collect() } else { vec![] };
            let ntf = tf.iter().filter(|a| !matches!(a, GArg::Lifetime(_))).count();
            // (E0107: a free fn's turbofish names only its explicit parameters, not an `impl Trait` argument's hidden one:
            // `foo::<str, String>` of `fn foo<T: ?Sized>(_f: impl AsRef<T>)`)
            if !member && sig.trait_of.is_none() && sig.generics.iter().any(|g| hidden_param(&g.0)) {
                let n = sig.generics.iter().filter(|g| !hidden_param(&g.0)).count();
                if ntf > n {
                    let w = |k: usize| if k == 1 { "argument" } else { "arguments" };
                    return err(SP, format!("function takes {n} generic {} but {ntf} generic {} supplied (E0107)", w(n), if ntf == 1 { "argument was" } else { "arguments were" }));
                }
            }
            let own0 = if member { named.len().saturating_sub(ntf).max(first.min(named.len())) } else { first };
            let slot_of = |i: usize| if member { named.get(own0 + i).copied().unwrap_or(usize::MAX) } else { first + i };
            // (lifetime arguments are checked by lifetime_args, and given to the region check: not type slots)
            for (i, a) in tf.iter().filter(|a| !matches!(a, GArg::Lifetime(_))).enumerate() {
                let first = slot_of(i).wrapping_sub(i);
                self.turbofish_arg_kind(sig, first + i, a)?;
                let ty = match a {
                    // (`f::<true>()`: a bool const argument, which the parser reads as a type path)
                    GArg::Ty(t) if crate::ast_types::bool_arg(t).is_some() => self.resolve_body_ty(&crate::ast_types::bool_arg(t).unwrap()).or_else(|er| err(SP, er))?,
                    GArg::Ty(t) => self.parse_ty(t)?,
                    // `f::<3>()`: const ジェネリクスの引数
                    GArg::Const(e) => {
                        let declared = sig.generics.get(first + i).map(|(_, bounds)| {
                            bounds.iter()
                                .find_map(|bound| bound.strip_prefix(crate::types::CONST_GENERIC)?.strip_prefix(':'))
                                .unwrap_or("usize")
                        });
                        self.resolve_const_turbofish_arg(e, declared)?
                    }
                    _ => return err(SP, "only type arguments are supported"),
                };
                // (the prelude's `partition`: the turbofish writes `Vec<X>`, the parameter is X)
                let ty = match ty {
                    Ty::Struct(sid) if sig.generics.get(first + i).is_some_and(|g| g.0 == "__VecElem")
                        && self.prog.structs[self.prog.base_of(sid) as usize].name == "Vec" =>
                        self.prog.structs[sid as usize].args.first().copied().unwrap_or(Ty::Param(crate::program::HOLE)),
                    _ => ty,
                };
                if let Some(slot) = sol.get_mut(first + i) {
                    // `_` は推論に任せる。`Vec<_>` のように一部だけ `_` なら穴として持つ
                    *slot = (ty != Ty::Param(crate::program::HOLE)).then_some(ty);
                }
            }
        }
        Ok(sol)
    }

    /// `transmute::<T, U>`: E0512 for types of different sizes, and `&T` to `&mut T` (deny lint)
    #[inline(never)]
    fn check_transmute(&self, from: Ty, to: Ty, span: Sp) -> R<()> {
        if self.prog.has_param(from) || self.prog.has_param(to) {
            return Ok(());
        }
        if matches!((from, to), (Ty::Ref(false, _), Ty::Ref(true, _))) {
            return err(span, "transmuting &T to &mut T is undefined behavior, even if the reference is unused");
        }
        // A generic body is checked with placeholders that have a provisional layout.
        if self.prog.any_placeholder() && from != to && (self.prog.names_placeholder(from, 0) || self.prog.names_placeholder(to, 0)) {
            let from_dependent = self.transmute_size_depends_on_parameter(from, 0);
            let to_dependent = self.transmute_size_depends_on_parameter(to, 0);
            if from_dependent != to_dependent || self.prog.is_placeholder_ty(from) && self.prog.is_placeholder_ty(to) {
                return err(span, format!(
                    "cannot transmute between types of different sizes, or dependently-sized types: `{}` to `{}` (E0512)",
                    self.prog.tn(from), self.prog.tn(to)));
            }
            // The concrete instantiation supplies the sizes of layouts left unresolved here.
            if from_dependent {
                return Ok(());
            }
        }
        let (a, b) = (self.prog.size_align(from).0, self.prog.size_align(to).0);
        if a != b {
            return err(span, format!(
                "cannot transmute between types of different sizes, or dependently-sized types (E0512): `{}` ({} bits) to `{}` ({} bits)",
                self.prog.tn(from), a * 8, self.prog.tn(to), b * 8));
        }
        // (fn pointers whose parameters or result zustc passes differently: an aggregate (a struct, an enum) by
        // address, a number in a register. A call through the result would read a register as an address)
        if let (Ty::Fn(f), Ty::Fn(g)) = (from, to) {
            let differs = |x: Ty, y: Ty| x.is_agg() != y.is_agg();
            if differs(f.ret, g.ret) || f.params.iter().zip(&g.params).any(|(&x, &y)| differs(x, y)) {
                return err(span, format!(
                    "transmuting `{}` to `{}` is not supported: zustc passes an aggregate by address, a number in a register",
                    self.prog.tn(from), self.prog.tn(to)));
            }
        }
        Ok(())
    }

    fn transmute_size_depends_on_parameter(&self, ty: Ty, depth: u32) -> bool {
        if depth > 32 {
            return false;
        }
        match ty {
            Ty::Ref(_, inner) | Ty::Ptr(_, inner) | Ty::Box(inner) => self.prog.maybe_unsized(*inner) && match *inner {
                Ty::Struct(sid) if self.prog.is_placeholder(sid) => true,
                Ty::Struct(sid) => self.prog.structs[sid as usize].fields.last()
                    .is_some_and(|&(_, tail, _)| self.transmute_size_depends_on_parameter(tail, depth + 1)),
                _ => false,
            },
            Ty::Array(element, _) => self.transmute_size_depends_on_parameter(*element, depth + 1),
            Ty::Struct(sid) => {
                let def = &self.prog.structs[sid as usize];
                def.placeholder.is_some() || def.fields.iter().chain(def.variants.iter().flat_map(|v| &v.fields))
                    .any(|&(_, field, _)| self.transmute_size_depends_on_parameter(field, depth + 1))
            }
            _ => false,
        }
    }

    /// Fill omitted trait arguments from the receiver's declared bound or matching default-method impl.
    /// When Self is known before lowering the arguments, a literal can take the inferred type
    /// (`p.translate(3)` with `impl Movable<isize> for Point`).
    pub(crate) fn trait_args_from_receiver(&self, sig: &FnSig, sol: &mut [Option<Ty>]) {
        let (Some(tr), Some(Some(st))) = (sig.trait_of.as_deref(), sol.first().copied()) else { return };
        if !sol.iter().skip(1).any(|x| x.is_none()) {
            return;
        }
        // A default body knows its trait arguments when calling another method on Self.
        let caller = &self.prog.sigs[self.root as usize];
        if caller.trait_of.as_deref() == Some(tr)
            && let Some(&count) = self.prog.trait_ngen.get(tr).filter(|&&count| count > 1)
            && let Some((_, self_ty)) = self.env.params.iter().find(|(name, _)| name == "Self")
            && *self_ty == st
            && self.bound_call != 0
            && let Expr::MethodCall(receiver, ..) = unsafe { &*(self.bound_call as *const Expr) }
            && self.gen_ty(receiver, 0).map(|ty| self.strip_refs(ty)) == Some(Ty::Param(0))
        {
            for (slot, (name, _)) in sol.iter_mut().zip(&caller.generics).take(count).skip(1) {
                if slot.is_none() {
                    *slot = self.env.params.iter().find(|(parameter, _)| parameter == name).map(|&(_, ty)| ty);
                }
            }
            return;
        }
        // A generic receiver's declared bound supplies its trait arguments.
        // A matching blanket impl can otherwise choose arguments for a different bound.
        if let Ty::Struct(placeholder) = st
            && self.prog.is_placeholder(placeholder)
            && let Some(arguments) = self.placeholder_bound_targs(placeholder, tr)
        {
            for (slot, argument) in sol.iter_mut().skip(1).zip(arguments) {
                if slot.is_none() {
                    *slot = argument;
                }
            }
            return;
        }
        if sig.self_ty.is_some() {
            return;
        }
        if let Ty::Struct(closure) = st
            && self.prog.closure_of_struct.contains_key(&self.prog.base_of(closure))
            && let Some(&count) = self.prog.trait_ngen.get(tr)
            && let Some(known) = sol.get(1..count)
            && let Some(arguments) = self.prog.tdb.callable_receiver_trait_args(self.prog, st, tr, known)
        {
            for (slot, argument) in sol.iter_mut().skip(1).zip(arguments) {
                if slot.is_none() {
                    *slot = Some(argument);
                }
            }
            return;
        }
        let Some(imps) = self.prog.impl_targs.get(tr) else { return };
        let fits: Vec<Vec<Ty>> = imps
            .iter()
            .filter_map(|(ist, args, ng)| {
                let mut isol = vec![None; *ng];
                if !self.prog.match_ty(*ist, st, &mut isol) {
                    return None;
                }
                let a: Vec<Ty> = args.iter().map(|&a| self.prog.partial_subst(a, &isol)).collect();
                a.iter().all(|&t| !self.prog.has_param(t)).then_some(a)
            })
            .collect();
        let inferred;
        let arguments = if let [arguments] = fits.as_slice() {
            arguments
        } else {
            let Some(&count) = self.prog.trait_ngen.get(tr) else { return };
            let Some(arguments) = sol.get(1..count) else { return };
            if arguments.iter().all(Option::is_some) {
                return;
            }
            let partial: Vec<_> = arguments.iter().map(|arg| arg.unwrap_or(Ty::Param(crate::program::HOLE))).collect();
            inferred = self.prog.tdb.infer_bound_args(self.prog, st, tr, &partial);
            let Some(arguments) = inferred.as_ref() else { return };
            arguments
        };
        for (slot, &ty) in sol.iter_mut().skip(1).zip(arguments) {
            if slot.is_none() {
                *slot = Some(ty);
            }
        }
    }

    /// A type parameter of a trait impl that its self type does not name (`impl<T> RangeBounds<T> for RangeFull`), in
    /// an instance of a generic fn whose parameter is that self type: the trait's arguments of the fn's bound on the
    /// parameter (`fn representatives<R: RangeBounds<u8>>(&self, range: R)` given `..`: `range.start_bound()` is
    /// `Bound<&u8>`, regex-automata's alphabet.rs), as rustc proves the call by the where clause
    #[cold]
    #[inline(never)]
    pub(crate) fn impl_args_from_caller_bound(&self, sig: &FnSig, sol: &mut [Option<Ty>]) {
        let (Some(it), Some(template)) = (sig.impl_trait.as_deref(), sig.self_ty) else { return };
        let st = self.prog.partial_subst(template, sol);
        if self.prog.has_param(st) {
            return;
        }
        let tr = it.split('<').next().unwrap_or(it).trim();
        let tr = tr.rsplit("::").next().unwrap_or(tr);
        // (the impl's trait arguments, of its own parameters (the method's first ones): of the one impl of the trait
        // for this self type)
        let Some(imps) = self.prog.impl_targs.get(tr) else { return };
        let has_declared_self = imps.iter().any(|(self_ty, _, _)| *self_ty == template);
        let mut fits = imps.iter().filter_map(|(ist, args, ng)| {
            if has_declared_self && *ist != template {
                return None;
            }
            let mut isol = vec![None; *ng];
            self.prog.match_ty(*ist, st, &mut isol).then_some((args, *ng))
        });
        let (Some((want, ng)), None) = (fits.next(), fits.next()) else { return };
        if ng > sol.len() || !want.iter().any(|&w| self.prog.has_param(self.prog.partial_subst(w, sol))) {
            return;
        }
        let cg = &self.prog.sigs[self.root as usize].generics;
        let cn: Vec<&str> = cg.iter().map(|g| g.0.as_str()).collect();
        let Some(cargs) = cg.iter().map(|g| self.env.params.iter().find(|(n, _)| *n == g.0).map(|p| p.1)).collect::<Option<Vec<Ty>>>() else { return };
        let mut cands: Vec<Vec<Ty>> = vec![];
        // When P and W have the same concrete type, `W::make(p)` uses W's bound. A method
        // such as `Static::val(wrap)` can recover its bound from the receiver's declared type.
        let call = (self.bound_call != 0).then(|| unsafe { &*(self.bound_call as *const Expr) });
        let (owner, recv) = match call {
            Some(Expr::Call(callee, args)) => {
                let owner = match &**callee {
                    Expr::Path(None, p) if !p.global && p.segs.len() == 2 => p.segs.first(),
                    Expr::Path(Some(q), _) => match &**q {
                        crate::parse::Ty::Path(None, p) if !p.global && p.segs.len() == 1 => p.segs.first(),
                        _ => None,
                    },
                    _ => None,
                }.filter(|s| s.args.is_empty() && s.fn_args.is_none());
                (owner, args.first())
            }
            Some(Expr::MethodCall(recv, ..)) => (None, Some(&**recv)),
            _ => (None, None),
        };
        let own = owner.and_then(|owner| cg.iter().position(|g| g.0 == owner.name)).or_else(|| {
            let r = recv.filter(|_| sig.has_self && sig.params.first().is_some_and(|&p| {
                self.strip_refs(self.prog.partial_subst(p, sol)) == st
            }))?;
            match self.gen_ty(r, 0).map(|t| self.strip_refs(t)) {
                Some(Ty::Param(g)) => Some(g as usize),
                _ => None,
            }
        }).filter(|&g| cargs.get(g) == Some(&st));
        for (gi, (_, bs)) in cg.iter().enumerate() {
            if cargs[gi] != st || own.is_some_and(|g| g != gi) {
                continue;
            }
            for b in bs {
                let Some((n, ys)) = crate::ast_summary::bound_args(b) else { continue };
                if n != tr || ys.len() != want.len() {
                    continue;
                }
                if let Some(a) = ys.iter().map(|y| self.prog.resolve_g(y, &cn).ok().map(|t| self.prog.subst(t, &cargs))).collect::<Option<Vec<Ty>>>() {
                    cands.push(a);
                }
            }
        }
        // (and the caller's where clauses on what is not a parameter, `<I::Item as Pair>::First: IntoDeserializer<'de, E>`
        // of the impl the caller is in: the type each names in this instance (serde's `key.into_deserializer()`))
        if cands.is_empty() {
            self.caller_pred_targs(tr, st, want.len(), &cn, &cargs, &mut cands);
        }
        cands.dedup();
        if let [a] = cands.as_slice() {
            let mut s2 = sol.to_vec();
            if want.iter().zip(a).all(|(&w, &x)| self.prog.match_ty(w, x, &mut s2)) {
                sol.copy_from_slice(&s2);
            }
        }
    }

    /// A parameter only another one's bound names, `fn layer_has_plf<L, S>(_: &L) where L: Layer<S>` called with the
    /// caller's own `L` (tracing-subscriber's `Layered::new`): the arguments of the caller's bound of that trait on the
    /// parameter whose type it is, as rustc takes the where clause in scope
    #[cold]
    #[inline(never)]
    fn args_from_caller_bounds(&self, sig: &FnSig, sol: &mut [Option<Ty>]) {
        let cg = &self.prog.sigs[self.root as usize].generics;
        if cg.iter().all(|g| g.1.is_empty()) {
            return;
        }
        let Some(cargs) = cg.iter().map(|g| self.env.params.iter().find(|(n, _)| *n == g.0).map(|p| p.1)).collect::<Option<Vec<Ty>>>() else { return };
        let names: Vec<&str> = sig.generics.iter().map(|g| g.0.as_str()).collect();
        for gi in 0..sig.generics.len() {
            let Some(st) = sol.get(gi).copied().flatten() else { continue };
            if self.prog.has_param(st) {
                continue;
            }
            for b in &sig.generics[gi].1 {
                let Some((tr, xs)) = crate::ast_summary::bound_args(b) else { continue };
                let Some(mut want) = xs.iter().map(|x| self.prog.resolve_g(x, &names).ok()).collect::<Option<Vec<Ty>>>() else { continue };
                // (a trait's default method, `Self: Layer` with the trait's own parameters after Self: `Self: Layer<S>`)
                if want.is_empty() && gi == 0 && sig.generics[0].0 == "Self" && sig.trait_of.as_deref() == Some(tr.as_str())
                    && let Some(&n) = self.prog.trait_ngen.get(&tr)
                    && n <= sig.generics.len()
                {
                    // (trait_ngen counts Self)
                    want = (1..n as u8).map(Ty::Param).collect();
                }
                if want.is_empty() || !want.iter().any(|&w| self.prog.has_param(self.prog.partial_subst(w, sol))) {
                    continue;
                }
                let mut cands: Vec<Vec<Ty>> = vec![];
                for (ci, (_, bs)) in cg.iter().enumerate() {
                    if cargs[ci] != st {
                        continue;
                    }
                    for cb in bs {
                        let Some((n, ys)) = crate::ast_summary::bound_args(cb) else { continue };
                        if n != tr || ys.len() != want.len() {
                            continue;
                        }
                        if let Some(a) = ys.iter().map(|y| self.prog.resolve_env(y, &self.env).ok()).collect::<Option<Vec<Ty>>>() {
                            cands.push(a);
                        }
                    }
                }
                cands.dedup();
                if let [a] = cands.as_slice() {
                    let mut s2 = sol.to_vec();
                    if want.iter().zip(a).all(|(&w, &x)| self.prog.match_ty(w, x, &mut s2)) {
                        sol.copy_from_slice(&s2);
                    }
                }
            }
        }
    }

    /// impl_args_from_caller_bound's candidates from the caller's where clauses on other than a parameter: the
    /// arguments of the trait `tr` in each clause whose subject is `st` in this instance
    #[cold]
    #[inline(never)]
    fn caller_pred_targs(&self, tr: &str, st: Ty, n: usize, cn: &[&str], cargs: &[Ty], cands: &mut Vec<Vec<Ty>>) {
        let Some(preds) = self.prog.fn_preds.get(&self.root) else { return };
        let csig = &self.prog.sigs[self.root as usize];
        for (syn, q, bs) in preds {
            if self.prog.pred_subject(syn, q, csig, cn, cargs) != Some(st) {
                continue;
            }
            for b in bs {
                let Some((bn, ys)) = crate::ast_summary::bound_args(b) else { continue };
                if bn != tr || ys.len() != n {
                    continue;
                }
                if let Some(a) = ys.iter().map(|y| self.prog.resolve_g(y, cn).ok().map(|t| self.prog.subst(t, cargs))).collect::<Option<Vec<Ty>>>() {
                    cands.push(a);
                }
            }
        }
    }

    pub(crate) fn is_prelude_sub_declaration(&self, id: u32) -> bool {
        self.prog.sigs[id as usize].trait_of.as_deref() == Some("Sub")
            && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.prelude_from)
    }

    pub(crate) fn has_structured_sub_bound(&self, lhs: Ty, rhs: Ty) -> bool {
        self.has_structured_bound("Sub", lhs, &[rhs])
    }

    /// Whether a generic body's where clause supplies this exact trait bound.
    #[cold]
    pub(crate) fn has_structured_bound(&self, trait_name: &str, subject: Ty, arguments: &[Ty]) -> bool {
        if !self.prog.fn_preds.contains_key(&self.root)
            || !(self.prog.holds_placeholder(subject, 0) || arguments.iter().any(|&ty| self.prog.holds_placeholder(ty, 0)))
        {
            return false;
        }
        let sig = &self.prog.sigs[self.root as usize];
        let names: Vec<&str> = sig.generics.iter().map(|g| g.0.as_str()).collect();
        let Some(types) = names.iter().map(|name| self.env.params.iter().find(|g| g.0 == *name).map(|g| g.1)).collect::<Option<Vec<Ty>>>() else {
            return false;
        };
        let mut candidates = Vec::new();
        self.caller_pred_targs(trait_name, subject, arguments.len(), &names, &types, &mut candidates);
        candidates.iter().any(|args| args == arguments)
    }

    /// A const value chosen for a monomorphization does not prove the trait in the generic body.
    #[cold]
    pub(crate) fn check_qualified_const_bound(&self, subject: &PTy, path: &crate::parse::Seg, actual: &[Ty], pos: Sp) -> R<()> {
        let caller = &self.prog.sigs[self.root as usize];
        let is_const = |bounds: &[String]| bounds.iter().any(|bound| bound == crate::types::CONST_GENERIC);
        if !self.user_code || !caller.generics.iter().any(|(_, bounds)| is_const(bounds)) || !self.prog.tdb.user.contains(&path.name) {
            return Ok(());
        }
        let names: Vec<&str> = caller.generics.iter().map(|(name, _)| name.as_str()).collect();
        let inputs = path.args.iter().filter(|arg| matches!(arg, GArg::Ty(_) | GArg::Const(_)));
        let const_param = |arg: &GArg| {
            let name = match arg {
                GArg::Ty(PTy::Path(None, path)) => ident_of(path)?.to_string(),
                GArg::Const(expr) => match crate::ast_types::const_arg_syn(expr).ok()? {
                    crate::types::TySyn::ConstExpr(name) => name,
                    _ => return None,
                },
                _ => return None,
            };
            caller.generics.iter().position(|(param, bounds)| *param == name && is_const(bounds))
        };
        let mut symbolic = false;
        let const_at = |index| Ty::Array(intern(Ty::Unit), crate::types::CONST_LEN_BASE + index as u32);
        let args: Vec<_> = inputs.zip(actual).map(|(arg, &ty)| match const_param(arg) {
            Some(index) => {
                symbolic = true;
                const_at(index)
            }
            None => ty,
        }).collect();
        if !symbolic {
            return Ok(());
        }
        let Ok(syntax) = crate::ast_types::tysyn(subject, None) else { return Ok(()) };
        let Ok(ty) = self.prog.resolve_g(&syntax, &names) else { return Ok(()) };
        let Some(types) = caller.generics.iter().enumerate().map(|(index, (name, bounds))| {
            if is_const(bounds) {
                Some(const_at(index))
            } else {
                self.env.params.iter().find(|(parameter, _)| parameter == name).map(|(_, ty)| *ty)
            }
        }).collect::<Option<Vec<_>>>() else { return Ok(()) };
        let ty = self.prog.subst(ty, &types);
        let mut assumptions = Vec::new();
        self.caller_pred_targs(&path.name, ty, args.len(), &names, &types, &mut assumptions);
        if !assumptions.contains(&args) && self.prog.tdb.holds_with(self.prog, ty, &path.name, args) == crate::traits::Ans::No {
            let trait_path = crate::parse::Path { call_origin: None, global: false, segs: vec![path.clone()], pos };
            let subject = crate::parse::ty_text(subject);
            let bound = crate::parse::path_text(&trait_path);
            return err(pos, format!("the trait bound `{subject}: {bound}` is not satisfied (E0277)"));
        }
        Ok(())
    }

    /// A type parameter that only another one's bound names (`fn check<'r, I, T: Itble<'r, usize, I>>(cont: &T)` called
    /// with a `&(usize, usize)`), when nothing else gave it: the trait's arguments of its one impl for that parameter's
    /// type, as rustc selects the goal's only candidate (lifetimes/iterator-trait-lifetime-error-13058)
    #[cold]
    #[inline(never)]
    pub(crate) fn args_from_bounds(&self, sig: &FnSig, sol: &mut [Option<Ty>]) {
        self.args_from_bounds_in(sig, sol, false)
    }

    /// args_from_bounds, where `rigid` also takes a parameter of the generic body (a placeholder) as the bound's
    /// subject: rustc's selection in a generic body, where a type parameter matches only a blanket impl's head
    pub(crate) fn args_from_bounds_in(&self, sig: &FnSig, sol: &mut [Option<Ty>], rigid: bool) {
        let names: Vec<&str> = sig.generics.iter().map(|g| g.0.as_str()).collect();
        for gi in 0..sig.generics.len() {
            let Some(st) = sol.get(gi).copied().flatten() else { continue };
            if self.prog.has_param(st) || (!rigid && self.prog.holds_placeholder(st, 0)) {
                continue;
            }
            for b in &sig.generics[gi].1 {
                let Some((tr, xs)) = crate::ast_summary::bound_args(b) else { continue };
                let Some(want) = xs.iter().map(|x| self.prog.resolve_g(x, &names).ok()).collect::<Option<Vec<Ty>>>() else { continue };
                if !want.iter().any(|&w| self.prog.has_param(self.prog.partial_subst(w, sol))) {
                    continue;
                }
                if tr == "Into"
                    && let [target] = want.as_slice()
                    && self.prog.infer_cow_conversion(st, *target, sol)
                {
                    continue;
                }
                let candidates = self.impl_args_for_bound(&tr, st);
                let array_conversion = tr == "From" && matches!(want.as_slice(), [Ty::Array(..)])
                    && !self.prog.tdb.user.contains(&tr);
                if !array_conversion && candidates.len() != 1 {
                    continue;
                }
                // The standard identity conversion can supply the array length.
                // Other conversions for the result type have to match the written source type.
                let identity = (array_conversion && matches!(st, Ty::Array(..))).then(|| vec![st]);
                let mut inferred = candidates.into_iter().chain(identity).filter_map(|args| {
                    if args.len() != want.len() {
                        return None;
                    }
                    let mut solution = sol.to_vec();
                    want.iter().zip(args).all(|(&formal, actual)| {
                        let formal = self.prog.partial_subst(formal, sol);
                        self.prog.match_ty_exact(formal, actual, &mut solution)
                    }).then_some(solution)
                });
                if let Some(candidate) = inferred.next() && inferred.all(|other| other == candidate) {
                    sol.copy_from_slice(&candidate);
                }
            }
        }
    }

    /// For the type parameters still open in `inferred`: a `&mut` type that some impl of another parameter's bound
    /// gives it, where that is the type `wanted` holds for it (the `&mut` argument passed there; args_from_bounds wants
    /// the impl to be the only one)
    #[cold]
    fn mut_ref_args_from_any_bound(&self, sig: &FnSig, sol: &[Option<Ty>], wanted: &[Option<Ty>], inferred: &mut [Option<Ty>]) {
        let names: Vec<&str> = sig.generics.iter().map(|g| g.0.as_str()).collect();
        for gi in 0..sig.generics.len() {
            let Some(st) = sol.get(gi).copied().flatten() else { continue };
            if self.prog.has_param(st) {
                continue;
            }
            for b in &sig.generics[gi].1 {
                let Some((tr, xs)) = crate::ast_summary::bound_args(b) else { continue };
                let Some(want) = xs.iter().map(|x| self.prog.resolve_g(x, &names).ok()).collect::<Option<Vec<Ty>>>() else { continue };
                for a in self.impl_args_for_bound(&tr, st) {
                    let mut s2 = sol.to_vec();
                    if a.len() != want.len() || !want.iter().zip(&a).all(|(&w, &x)| self.prog.match_ty(w, x, &mut s2)) {
                        continue;
                    }
                    for ((slot, got), want) in inferred.iter_mut().zip(s2).zip(wanted) {
                        if slot.is_none() && matches!(got, Some(Ty::Ref(true, _))) && got == *want {
                            *slot = got;
                        }
                    }
                }
            }
        }
    }

    /// Fill explicit holes and omitted arguments from the selected impl, through
    /// any forwarding predicates, using already known associated projections.
    #[cold]
    fn args_from_partial_bounds(&self, sig: &FnSig, sol: &mut [Option<Ty>], expressions: Option<(&[&Expr], usize)>) {
        let declaration = std::cell::OnceCell::new();
        let names = std::cell::OnceCell::new();
        for (subject, (_, bounds)) in sig.generics.iter().enumerate() {
            let Some(ty) = sol.get(subject).copied().flatten() else { continue };
            for bound in bounds.iter().filter(|bound| bound.contains('<')) {
                let Some((tr, arguments)) = crate::ast_summary::bound_args(bound) else { continue };
                if arguments.is_empty() {
                    continue;
                }
                let names = names.get_or_init(|| sig.generics.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>());
                let Some(formals) = arguments.iter().map(|a| self.prog.resolve_g(a, names).ok()).collect::<Option<Vec<_>>>() else { continue };
                let partial: Vec<_> = sol.iter().map(|s| s.unwrap_or(Ty::Param(crate::program::HOLE))).collect();
                let actual: Vec<_> = formals.iter().map(|&t| self.prog.subst(t, &partial)).collect();
                if !actual.iter().any(|&t| has_hole(self.prog, t)) {
                    continue;
                }
                let inferred = declaration.get_or_init(|| self.partial_bound_declaration(sig, sol)).as_ref().and_then(|declared| {
                    let arguments: Vec<_> = formals.iter().map(|&t| self.prog.subst(t, declared)).collect();
                    let inferred = self.prog.tdb.infer_bound_args(self.prog, declared[subject], &tr, &arguments)?;
                    let result: Vec<_> = inferred.into_iter().zip(&actual).map(|(t, &original)| {
                        if has_hole(self.prog, original) { t } else { original }
                    }).collect();
                    if !result.iter().zip(&actual).all(|(&value, &original)| {
                        !has_hole(self.prog, original) || !self.prog.holds_placeholder(value, 0)
                    }) {
                        return None;
                    }
                    (self.prog.tdb.holds_with(self.prog, ty, &tr, result.clone()) != crate::traits::Ans::No).then_some(result)
                }).or_else(|| {
                    if let Ty::Fn(pointer) = ty && matches!(pointer.ret, Ty::Struct(future) if self.prog.is_async_fut(future))
                        && let Some((args, skip)) = expressions
                    {
                        let mut positions = sig.params.iter().enumerate().filter_map(|(index, &param)| {
                            (param == Ty::Param(subject as u8)).then_some(index)
                        });
                        if let (Some(index), None) = (positions.next(), positions.next())
                            && let Some(arg) = index.checked_sub(skip).and_then(|index| args.get(index))
                            && let argument @ Expr::Path(None, path) = strip_paren(arg)
                            && let Some(name) = ident_of(path)
                            && !self.prog.overloads.contains_key(name)
                            && let Some(id) = self.fn_item(argument)
                            && let item = &self.prog.sigs[id as usize]
                            && item.async_no_suspend && !item.is_generic()
                            && item.params == pointer.params && item.ret == pointer.ret
                        {
                            return self.prog.tdb.infer_bound_args_for_nonsuspending_callable(self.prog, ty, &tr, &actual);
                        }
                    }
                    self.prog.tdb.infer_bound_args(self.prog, ty, &tr, &actual)
                });
                let Some(inferred) = inferred else { continue };
                let mut inferred_sol = sol.to_vec();
                if formals.iter().zip(inferred).all(|(&formal, actual)| self.prog.match_ty_exact(formal, actual, &mut inferred_sol)) {
                    sol.copy_from_slice(&inferred_sol);
                }
            }
        }
    }

    /// Recover the receiver's type in the caller's generic declaration.
    /// A concrete instantiation can implement more traits than its caller requires.
    fn partial_bound_declaration(&self, sig: &FnSig, sol: &[Option<Ty>]) -> Option<Vec<Ty>> {
        if !self.env_rigid || !sig.has_self || self.gen_params.is_empty() || self.bound_call == 0 {
            return None;
        }
        let Expr::MethodCall(recv, ..) = (unsafe { &*(self.bound_call as *const Expr) }) else { return None };
        let caller = &self.prog.sigs[self.root as usize];
        let symbolic: Vec<Ty> = caller.generics.iter().enumerate().map(|(k, (name, bounds))| {
            Ty::Struct(self.prog.placeholder(self.root, k as u32, name, bounds))
        }).collect();
        let mut env = self.env.clone();
        for ((name, _), &ty) in caller.generics.iter().zip(&symbolic) {
            env.params.iter_mut().find(|(n, _)| n == name)?.1 = ty;
        }
        let source = self.bound_receiver_ty(recv, &symbolic, &env, 0).or_else(|| {
            // Bindings introduced by patterns need the body inference pass.
            let body = self.generic_body.filter(|_| self.inline_depth == 0)?;
            let types = self.generic_body_types.get_or_init(|| {
                env.self_ty = caller.self_ty.map(|ty| self.prog.subst(ty, &symbolic))
                    .or_else(|| env.params.iter().find_map(|(name, ty)| (name == "Self").then_some(*ty)));
                env.self_sid = match env.self_ty { Some(Ty::Struct(sid)) => Some(sid), _ => None };
                let mut signature = caller.clone();
                signature.params = caller.params.iter().map(|&ty| self.prog.subst(ty, &symbolic)).collect();
                signature.ret = self.prog.subst(caller.ret, &symbolic);
                crate::ast_infer::infer_ctx(self.prog, body.sig.recv.is_some(), &body.sig.params, &body.block, &signature,
                    &env, &[], Some(signature.ret), Some((self.root, 0))).0
            });
            types.get(&(strip_paren(recv) as *const Expr as usize)).copied()
        }).filter(|&ty| self.prog.holds_placeholder(ty, 0))?;
        let mut declared = vec![None; sol.len()];
        if !self.prog.match_ty_exact(sig.self_ty?, source, &mut declared) {
            return None;
        }
        for (value, &concrete) in declared.iter_mut().zip(sol) {
            if value.is_none() {
                *value = concrete;
            }
        }
        Some(declared.into_iter().map(|s| s.unwrap_or(Ty::Param(crate::program::HOLE))).collect())
    }

    fn bound_receiver_ty(&self, expr: &Expr, symbolic: &[Ty], env: &crate::program::TyEnv, depth: usize) -> Option<Ty> {
        if depth > 8 {
            return None;
        }
        let expr = strip_paren(expr);
        let (id, receiver, args, tf) = match expr {
            Expr::MethodCall(recv, method, tf, args, _) => {
                let receiver = self.bound_receiver_ty(recv, symbolic, env, depth + 1)?;
                let Ty::Struct(sid) = receiver else { return None };
                let id = self.prog.method(sid, method)?;
                (id, Some(receiver), args, tf.as_slice())
            }
            Expr::Call(callee, args) => {
                let Expr::Path(None, path) = strip_paren(callee) else { return None };
                let (id, _) = self.callee(callee)?;
                (id, None, args, path.segs.last()?.args.as_slice())
            }
            _ => return self.gen_ty(expr, 0).map(|ty| self.prog.subst(ty, symbolic)),
        };
        let s = &self.prog.sigs[id as usize];
        if s.impl_trait.is_some() || s.trait_of.is_some() || self.prog.overloads.contains_key(&self.prog.names[id as usize])
            || s.has_self != receiver.is_some() || s.params.len() != args.len() + usize::from(s.has_self)
        {
            return None;
        }
        let mut answer = vec![None; s.generics.len()];
        if let Some(recv) = receiver {
            if !self.prog.match_ty_exact(*s.params.first()?, recv, &mut answer) {
                return None;
            }
        }
        let explicit = tf.iter().filter(|x| !matches!(x, GArg::Lifetime(_)));
        let first = s.generics.len().checked_sub(explicit.clone().count())?;
        for (slot, a) in answer[first..].iter_mut().zip(explicit) {
            let GArg::Ty(t) = a else { return None };
            let t = self.prog.resolve_env(&crate::ast_types::tysyn(t, None).ok()?, env).ok()?;
            if !has_hole(self.prog, t) {
                if slot.is_some_and(|known| known != t) {
                    return None;
                }
                *slot = Some(t);
            }
        }
        for (arg, &param) in args.iter().zip(&s.params[usize::from(s.has_self)..]) {
            if !self.prog.match_ty_exact(param, self.bound_receiver_ty(arg, symbolic, env, depth + 1)?, &mut answer) {
                return None;
            }
        }
        let ret = self.prog.partial_subst(s.ret, &answer);
        (!self.prog.has_param(ret)).then_some(ret)
    }

    /// Concrete arguments that a trait impl can supply for a known subject.
    #[cold]
    fn impl_args_for_bound(&self, tr: &str, st: Ty) -> Vec<Vec<Ty>> {
        let mut candidates = Vec::new();
        if tr == "PartialEq" && !self.prog.tdb.user.contains(tr) && self.prog.unique_scalar_eq_rhs(st) {
            candidates.push(vec![st]);
        }
        if tr == "Borrow" && !self.prog.tdb.user.contains("Borrow")
            && !self.prog.has_param(st) && !self.prog.names_placeholder(st, 0)
        {
            candidates.push(vec![st]);
            if let Some(view) = crate::traits::standard_borrow_view(self.prog, st) && view != st {
                candidates.push(vec![view]);
            }
        }
        for (receiver, args, generics) in self.prog.impl_targs.get(tr).into_iter().flatten() {
            let mut solution = vec![None; *generics];
            if !self.prog.match_ty(*receiver, st, &mut solution) {
                continue;
            }
            let args: Vec<Ty> = args.iter().map(|&arg| self.prog.partial_subst(arg, &solution)).collect();
            if args.iter().all(|&arg| !self.prog.has_param(arg)) && !candidates.contains(&args) {
                candidates.push(args);
            }
        }
        if candidates.len() > 1 && self.prog.tdb.user.contains(tr) {
            // A matching impl head can still be excluded by its own predicates.
            candidates.retain(|args| self.prog.tdb.holds_with(self.prog, st, tr, args.clone()) != crate::traits::Ans::No);
        }
        candidates
    }

    /// The concrete arguments supplied by a bound on a generic associated type.
    #[cold]
    pub(crate) fn projected_bound_args(&self, projection: &'static crate::types::AssocTy, trait_name: &str) -> Option<Vec<Ty>> {
        let generics = &self.prog.sigs[self.root as usize].generics;
        let bounds = self.declared_type_bounds(Ty::Assoc(projection))?;
        let value = |index: usize| -> Option<Ty> {
            let (name, _) = generics.get(index)?;
            self.env.params.iter().find(|(param, _)| param == name).map(|(_, ty)| *ty)
        };
        let owner = match projection.base {
            Ty::Param(index) => value(index as usize)?,
            Ty::Assoc(_) => {
                let args = (0..generics.len()).map(|index| value(index).unwrap_or(Ty::Param(index as u8))).collect::<Vec<_>>();
                self.prog.subst(projection.base, &args)
            }
            _ => return None,
        };
        let short = |bound: &str| {
            bound.split('<').next().unwrap_or(bound).trim().rsplit("::").next().unwrap_or("").to_string()
        };
        let environment = TyEnv {
            self_ty: Some(owner),
            self_sid: match owner { Ty::Struct(sid) => Some(sid), _ => None },
            params: self.env.params.clone(),
        };
        let mut candidates = bounds.iter().filter_map(|bound| {
            let name = short(bound);
            let arguments = bound.split_once('<').and_then(|(_, args)| args.trim_end().strip_suffix('>'))
                .map(crate::program::written_type_args).unwrap_or_default();
            let written: Vec<_> = arguments.iter().map(ToString::to_string).collect();
            let arguments = if name == trait_name {
                written
            } else {
                self.prog.super_args(&name, &written, trait_name, 0)?
            };
            arguments.iter().map(|argument| {
                let ty = crate::ast_summary::ty_of_text(argument, Some(&crate::types::TySyn::Named("Self".into())))?;
                self.prog.resolve_env_edition(&ty, &environment, self.edition()).ok()
            }).collect::<Option<Vec<_>>>()
        });
        match (candidates.next(), candidates.next()) {
            (Some(arguments), None) => Some(arguments),
            _ => None,
        }
    }

    /// A trait bound can select the instance of a bare unit struct passed to a generic parameter.
    #[cold]
    fn unit_argument_type_from_bounds(
        &self, argument: &Expr, sig: &FnSig, sol: &[Option<Ty>], param: u8, result_hint: Option<Ty>,
    ) -> Option<Ty> {
        let (_, bounds) = sig.generics.get(param as usize)?;
        if !bounds.iter().any(|bound| bound.contains('<')) {
            return None;
        }
        let argument = strip_paren(argument);
        let Expr::Path(None, path) = argument else { return None };
        if path.segs.iter().any(|segment| !segment.args.is_empty())
            || ident_of(path).is_some_and(|name| self.lookup(name).is_some())
        {
            return None;
        }
        let path = PPath::of(path);
        let base = self.prog.struct_by_p(&path, self.self_sid)?;
        let definition = &self.prog.structs[base as usize];
        if definition.generics.is_empty() || !self.prog.unit_structs.contains(&definition.name)
            || self.prog.fn_by_p(&path, self.self_sid).is_some() || self.const_of(argument).is_some()
        {
            return None;
        }

        let mut names: Vec<&str> = sig.generics.iter().map(|(name, _)| name.as_str()).collect();
        let mut solved = sol.to_vec();
        if let Some(result) = result_hint
            && !self.prog.match_ty_exact(sig.ret, result, &mut solved)
        {
            solved.copy_from_slice(sol);
        }
        if !names.contains(&"Self") && let Some(owner) = sig.self_ty {
            names.push("Self");
            solved.push(Some(self.prog.partial_subst(owner, &solved)));
        }
        let mut result = None;
        for bound in bounds {
            let Some((trait_name, arguments)) = crate::ast_summary::bound_args(bound) else { continue };
            if arguments.is_empty() || !self.prog.tdb.user.contains(&trait_name) {
                continue;
            }
            let arguments = arguments.iter().map(|argument| {
                let ty = self.prog.resolve_g(argument, &names).ok()?;
                Some(self.prog.partial_subst(ty, &solved))
            }).collect::<Option<Vec<_>>>()?;
            if let Some(ty) = self.prog.tdb.infer_nominal_bound_subject(self.prog, base, &trait_name, &arguments) {
                if result.is_some_and(|previous| previous != ty) {
                    return None;
                }
                result = Some(ty);
            }
        }
        result
    }

    /// A typed argument or the callee's Self can resolve an unsuffixed literal's trait bound.
    #[cold]
    fn int_literal_type_from_bounds(&self, sig: &FnSig, sol: &[Option<Ty>], param: u8) -> Option<Ty> {
        use crate::traits::Ans;

        let (_, bounds) = sig.generics.get(param as usize)?;
        if !bounds.iter().any(|bound| bound.contains('<')) {
            return None;
        }
        let mut inferred = sol.to_vec();
        self.args_from_bounds(sig, &mut inferred);
        let mut names: Vec<&str> = sig.generics.iter().map(|(name, _)| name.as_str()).collect();
        let owner = sig.self_ty.filter(|_| !names.contains(&"Self"))
            .map(|ty| self.prog.partial_subst(ty, &inferred))
            .filter(|&ty| !self.prog.has_param(ty) && !self.prog.names_placeholder(ty, 0));
        let self_param = owner.map(|ty| {
            let index = names.len() as u8;
            names.push("Self");
            inferred.push(Some(ty));
            index
        });
        if let [bound] = bounds.as_slice()
            && let Some((tr, args)) = crate::ast_summary::bound_args(bound)
            && tr == "Into"
            && let [target] = args.as_slice()
            && let Ok(target) = self.prog.resolve_g(target, &names)
        {
            let target = self.prog.partial_subst(target, &inferred);
            if !self.prog.has_param(target) && !self.prog.names_placeholder(target, 0)
                && let Some(ty) = self.prog.unique_integer_from_source(target)
            {
                return Some(ty);
            }
        }
        let inst: Vec<Ty> = inferred.iter().enumerate().map(|(i, t)| t.unwrap_or(Ty::Param(i as u8))).collect();
        let mut typed_bounds = Vec::new();
        let mut shared_parameter = false;
        let mut uses_self = false;
        for bound in bounds.iter().filter(|bound| bound.contains('<')) {
            let (tr, args) = crate::ast_summary::bound_args(bound)?;
            if !self.prog.tdb.user.contains(&tr) {
                return None;
            }
            let mut references_parameter = false;
            for arg in &args {
                let arg = self.prog.resolve_g(arg, &names).ok()?;
                references_parameter |= self.prog.has_param(arg);
                uses_self |= self_param.is_some_and(|index| names_param(self.prog, arg, index, 0));
                let arg = self.prog.partial_subst(arg, &inferred);
                if self.prog.has_param(arg) || self.prog.names_placeholder(arg, 0) {
                    return None;
                }
            }
            shared_parameter |= references_parameter && sig.generics.iter().enumerate().any(|(i, (_, other))| {
                i != param as usize && sol[i].is_some_and(|ty| !self.prog.has_param(ty)) && other.contains(bound)
            });
            typed_bounds.push(bound);
        }
        if !uses_self && !shared_parameter {
            return None;
        }
        let holds = |ty| {
            typed_bounds.iter().all(|bound| self.prog.tdb.holds_in(self.prog, ty, bound, &names, &inst) == Ans::Yes)
                && bounds.iter().filter(|b| !b.contains('<') && self.prog.traits.contains_key(b.as_str()))
                    .all(|bound| self.prog.implements(ty, bound))
        };
        if holds(Ty::I32) {
            return None;
        }
        let integer_types = [Ty::U8, Ty::U16, Ty::U32, Ty::U64, Ty::Usize, Ty::I8, Ty::I16, Ty::I64, Ty::Isize, Ty::U128, Ty::I128];
        let mut candidates = integer_types.into_iter().filter(|&ty| holds(ty));
        let candidate = candidates.next()?;
        candidates.next().is_none().then_some(candidate)
    }

    /// A type parameter that only a where clause of the fn on another type names (`fn run<S>() where for<'a>
    /// SaveUser<'a>: StorageRequest<S>`), when nothing else gave it: the trait's arguments of the caller's where clause
    /// of that trait on that type, or else of the trait's one impl for it, as rustc selects the goal's only candidate,
    /// a where clause before an impl (normalize-under-binder/issue-80706)
    #[cold]
    #[inline(never)]
    pub(crate) fn args_from_fn_preds(&self, id: u32, sig: &FnSig, sol: &mut [Option<Ty>]) {
        let Some(preds) = self.prog.fn_preds.get(&id) else { return };
        let names: Vec<&str> = sig.generics.iter().map(|g| g.0.as_str()).collect();
        // (the caller's where clauses on what is not a parameter, its parameters as this instance has them)
        let caller = |tr: &str, st: Ty| -> Vec<Vec<Ty>> {
            let Some(cps) = self.prog.fn_preds.get(&self.root) else { return vec![] };
            let cg = &self.prog.sigs[self.root as usize].generics;
            let cn: Vec<&str> = cg.iter().map(|g| g.0.as_str()).collect();
            let Some(cargs) = cg.iter().map(|g| self.env.params.iter().find(|(n, _)| *n == g.0).map(|p| p.1)).collect::<Option<Vec<Ty>>>() else { return vec![] };
            let mut out = vec![];
            for (syn, q, bs) in cps {
                if !q.is_empty() || self.prog.resolve_g(syn, &cn).is_ok_and(|t| self.prog.subst(t, &cargs) != st) || self.prog.resolve_g(syn, &cn).is_err() {
                    continue;
                }
                for b in bs {
                    let Some((n, xs)) = crate::ast_summary::bound_args(b) else { continue };
                    if n != tr {
                        continue;
                    }
                    if let Some(a) = xs.iter().map(|x| self.prog.resolve_g(x, &cn).ok().map(|t| self.prog.subst(t, &cargs))).collect::<Option<Vec<Ty>>>() {
                        out.push(a);
                    }
                }
            }
            out
        };
        for (syn, q, bounds) in preds {
            if !q.is_empty() {
                continue;
            }
            let pargs: Vec<Ty> = sol.iter().enumerate().map(|(i, s)| s.unwrap_or(Ty::Param(i as u8))).collect();
            let Some(st) = self.prog.pred_subject(syn, q, sig, &names, &pargs) else { continue };
            for b in bounds {
                let Some((tr, xs)) = crate::ast_summary::bound_args(b) else { continue };
                let Some(want) = xs.iter().map(|x| self.prog.resolve_g(x, &names).ok()).collect::<Option<Vec<Ty>>>() else { continue };
                if want.iter().any(|&w| self.prog.has_param(self.prog.partial_subst(w, sol))) {
                    let mut cands = caller(&tr, st);
                    if cands.is_empty() {
                        cands = self.impl_args_for_bound(&tr, st);
                    }
                    cands.dedup();
                    if let [a] = cands.as_slice() {
                        if a.len() == want.len() {
                            let mut s2 = sol.to_vec();
                            if want.iter().zip(a).all(|(&w, &x)| self.prog.match_ty(w, x, &mut s2)) {
                                sol.copy_from_slice(&s2);
                            }
                        }
                    }
                }
                // Solve associated bindings after positional arguments, using the bound's own trait.
                let Some((name, target)) = assoc_constraint(b) else { continue };
                let Ok(target) = self.prog.resolve_g(&target, &names) else { continue };
                if !self.prog.has_param(self.prog.partial_subst(target, sol)) {
                    continue;
                }
                let actual = if want.is_empty() {
                    self.prog.normalize(st, &tr, &name).or_else(|| {
                        if tr == "IntoIterator" && !self.prog.user_traits.contains(&tr) {
                            self.prog.std_into_iter_assoc(st, &name)
                        } else {
                            None
                        }
                    })
                } else {
                    let args: Vec<Ty> = want.iter().map(|&t| self.prog.partial_subst(t, sol)).collect();
                    if args.iter().any(|&t| self.prog.has_param(t)) {
                        continue;
                    }
                    self.prog.assoc_of_targs(st, &tr, &args, &name)
                };
                if let Some(actual) = actual.filter(|&t| !self.prog.has_param(t)) {
                    let mut s2 = sol.to_vec();
                    if self.prog.match_ty(target, actual, &mut s2) {
                        sol.copy_from_slice(&s2);
                    }
                }
            }
        }
    }

    /// A bound `X: Iterator<Item = &T>` whose X yields no reference (`it.cloned()` of an iterator of u8): rustc's
    /// E0271 (the projection's type differs), where the T it leaves unsolved would be an inference failure
    fn ref_item_mismatch(&self, sig: &FnSig, sol: &[Option<Ty>]) -> Option<String> {
        // (it runs at every generic call: the bound's text first, `Iterator<Item = &..>`, then the solution)
        let ref_item = |b: &&String| {
            // (the trait `Iterator` itself, not one whose name it begins, `IteratorLike<Item = &u8>`)
            let b = b.trim_start();
            b.strip_prefix("Iterator").is_some_and(|r| r.trim_start().starts_with('<')) && b.contains("Item") && b.contains('&')
        };
        for (g, (_, bounds)) in sig.generics.iter().enumerate() {
            for b in bounds.iter().filter(ref_item) {
                let Some(gt) = sol[g].filter(|&t| !self.prog.has_param(t) && !has_hole(self.prog, t)) else { break };
                let names: Vec<&str> = sig.generics.iter().map(|g| g.0.as_str()).collect();
                for (name, want) in assoc_constraints(b) {
                    if name != "Item" || !matches!(self.prog.resolve_g(&want, &names), Ok(Ty::Ref(..))) {
                        continue;
                    }
                    let Some(item) = self.prog.assoc_of(gt, "Item").filter(|t| !matches!(t, Ty::Ref(..))) else { continue };
                    // (the Iterator impl's Item, where another trait's impl gives the type an Item too: looked for
                    // only for an Item that is no reference, as it walks every impl's Item)
                    let item = self.prog.assoc_of_trait(gt, "Item", "Iterator").unwrap_or(item);
                    if !matches!(item, Ty::Ref(..)) && !self.prog.has_param(item) && !has_hole(self.prog, item) {
                        let (x, i) = (self.prog.tn(gt), self.prog.tn(item));
                        return Some(format!("expected `{x}` to be an iterator that yields `&_`, but it yields `{i}` (E0271)"));
                    }
                }
            }
        }
        None
    }

    pub(crate) fn resolve_call(&mut self, id: u32, arg_tys: &[Ty], sol: Vec<Option<Ty>>, ret_hint: Option<Ty>, span: Sp) -> R<(u32, FnSig)> {
        self.resolve_call_with_exprs(id, arg_tys, sol, ret_hint, span, None)
    }

    fn resolve_call_with_exprs(
        &mut self, id: u32, arg_tys: &[Ty], mut sol: Vec<Option<Ty>>, ret_hint: Option<Ty>, span: Sp,
        expressions: Option<(&[&Expr], usize, u64)>,
    ) -> R<(u32, FnSig)> {
        let sig = self.prog.sigs[id as usize].clone();
        if !sig.is_generic() {
            return Ok((id, sig));
        }
        for (&pt, &at) in sig.params.iter().zip(arg_tys) {
            if !self.prog.match_ty(pt, at, &mut sol) {
                // (a value coerced to a trait object whose trait's arguments are the callee's parameters, `a(&S(1u8))`
                // with `fn a<T>(x: &dyn Foo<T>)`: the parameters from the value's impl of the trait)
                if let (Ty::Ref(_, Ty::Dyn(object)), Ty::Ref(_, x)) | (Ty::Box(Ty::Dyn(object)), Ty::Box(x)) = (pt, at)
                    && !matches!(x, Ty::Dyn(_))
                    && self.prog.has_param(pt)
                    && self.prog.dyn_coerced_args(object, *x, &mut sol)
                {
                    continue;
                }
                // (a `*mut T` given where the parameter is already known as `*const T`: a closure's parameter that
                // its type's instance says, `f(cell.get())` with `f: impl FnOnce(*const T) -> R`)
                if let (Ty::Ptr(true, b), Ty::Ptr(false, a)) = (at, self.prog.partial_subst(pt, &sol)) && a == b {
                    continue;
                }
                // (the parameter's type with what the arguments before it decided (`i32` of `v.push(x)` with `v:
                // Vec<i32>`), `_` for what they did not, as rustc prints it; not a placeholder's (a generic body's
                // instance), whose error names the parameter as it is)
                let known: Vec<Option<Ty>> = sol.iter().map(|s| Some(s.unwrap_or(Ty::Param(crate::program::HOLE)))).collect();
                // (nor where the argument is a placeholder's (`&Q#` given to std's `contains_key(&self, key: &K)`,
                // where rustc's takes `&Q` with `K: Borrow<Q>`): the parameter as it is, a mismatch the placeholder
                // check passes over as zustc's gap, not `&String`'s, which it would report)
                let pt = Some(self.prog.partial_subst(pt, &known)).filter(|&t| !self.prog.holds_placeholder(t, 0) && !self.prog.holds_placeholder(at, 0)).unwrap_or(pt);
                return err(span, format!("mismatched types: expected `{}`, found `{}`", self.prog.tn(pt), self.prog.tn(at)));
            }
        }
        // (a fn item given for a parameter bounded by a trait of the program's: the item's own type, which no impl can
        // name, not the fn pointer type it coerces to (`impl Foo for fn() -> bool`). Only a blanket impl could give it
        // the trait (`impl<F: Fn() -> bool> Foo for F`). rustc's E0277 "the trait bound `fn() -> bool {example}: Foo`
        // is not satisfied", traits/fn-pointer/fn-trait-cast-diagnostic). Not where the parameter is decided before the
        // item: by a turbofish (`d::<fn()>(ex)`, decided's bits), the receiver (`W<fn()>`'s `w.m(ex)`) or an argument
        // before it (`d(f, ex)` with `f: fn()`), whose fn pointer type the item coerces to)
        // (a fn of std's, as the prelude has it, has no bound of the program's traits)
        if let Some((args, skip, decided)) = expressions
            && !self.prog.tdb.user.is_empty()
            && self.prog.item_of.get(id as usize).copied().flatten().is_some_and(|item| item < self.prog.prelude_from)
        {
            for (index, (&pt, &at)) in sig.params.iter().zip(arg_tys).enumerate() {
                let (Ty::Param(k), Ty::Fn(_)) = (pt, at) else { continue };
                if k < 64 && decided & 1 << k != 0 {
                    continue;
                }
                let Some((_, bounds)) = sig.generics.get(k as usize) else { continue };
                // (a closure-trait bound, `F: FnMut(u8)`, the usual one of a fn's value, is std's: read before the names
                // are looked up)
                let unmet = bounds.iter().find(|b| {
                    let tr = b.split(['<', '(']).next().unwrap_or(b).trim();
                    !matches!(tr, "Fn" | "FnMut" | "FnOnce")
                        && self.prog.tdb.user.contains(tr) && !self.prog.blanket_traits.contains(tr) && !self.prog.blanket_bounds.contains_key(tr)
                });
                let Some(b) = unmet else { continue };
                let Some(arg) = index.checked_sub(skip).and_then(|i| args.get(i)) else { continue };
                let Some(item) = self.fn_item(strip_paren(arg)) else { continue };
                if self.prog.sigs[item as usize].is_generic() {
                    continue;
                }
                let mut only = vec![None; sig.generics.len()];
                only[k as usize] = Some(Ty::Never);
                if sig.params[..index].iter().any(|&p| self.prog.partial_subst(p, &only) != p) {
                    continue;
                }
                // (nor where the type the result is expected to have decides it, as rustc's expectation does before the
                // arguments: `let _: Option<fn()> = accept(ex)`, or `same(ex)` of a fn returning `fn()`, whose item
                // coerces to the `fn()` it gives. Not the type inference found for a `let` with none written, `let _ =
                // accept(ex)`, which the item's own type decides)
                if let Some(hint) = ret_hint && !args.iter().any(|&a| a as *const Expr as usize == self.hint_args) {
                    let mut by_ret = vec![None; sig.generics.len()];
                    self.prog.match_ty(sig.ret, hint, &mut by_ret);
                    if matches!(by_ret[k as usize], Some(Ty::Fn(_))) {
                        continue;
                    }
                }
                let name = self.prog.names[item as usize].rsplit("::").next().unwrap_or("");
                return err(span, format!("the trait bound `{} {{{name}}}: {b}` is not satisfied (E0277)", self.prog.tn(at)));
            }
        }
        // 引数から決まらない型パラメータは期待される戻り値型から (`let s: S<i64> = S::new()`)
        // (or, of a method call nothing expects a type of, the type inference's: peek_ret)
        let ret_hint = ret_hint.or_else(|| match self.peek_ret {
            Some((c, t)) if c == id => {
                self.peek_ret = None;
                Some(t)
            }
            _ => None,
        });
        if let Some(rt) = ret_hint.filter(|_| sol.iter().any(|s| s.is_none())) {
            let mut s2 = sol.clone();
            if self.prog.match_ty(sig.ret, rt, &mut s2) {
                sol = s2;
            }
        }
        // (a written argument with a hole, `SmallVec::<[_; 8]>::new()` (parking_lot_core): the hole is what the
        // result's type gives it, where that fits the written part)
        if let Some(rt) = ret_hint.filter(|&rt| !has_hole(self.prog, rt) && sol.iter().any(|s| s.is_some_and(|t| has_hole(self.prog, t)))) {
            let mut s2: Vec<Option<Ty>> = sol.iter().map(|&x| x.filter(|&t| !has_hole(self.prog, t))).collect();
            if self.prog.match_ty(sig.ret, rt, &mut s2) {
                for (x, y) in sol.iter_mut().zip(s2) {
                    if let (Some(w), Some(y)) = (*x, y) {
                        if has_hole(self.prog, w) && crate::acg::hole_fits(self.prog, w, y) {
                            *x = Some(y);
                        }
                    }
                }
            }
        }
        self.solve_assoc_bounds(&sig, &mut sol);
        self.trait_args_from_receiver(&sig, &mut sol);
        if sol.iter().any(|s| s.is_none()) && sig.impl_trait.is_some() && sig.self_ty.is_some() {
            self.impl_args_from_caller_bound(&sig, &mut sol);
        }
        if sol.iter().any(|s| s.is_none()) {
            self.args_from_bounds(&sig, &mut sol);
        }
        if sol.iter().any(|s| s.is_none()) {
            self.args_from_caller_bounds(&sig, &mut sol);
        }
        if sol.iter().any(|s| s.is_none()) && self.prog.fn_preds.contains_key(&id) {
            self.args_from_fn_preds(id, &sig, &mut sol);
        }
        if sol.contains(&None) && sol.iter().any(|ty| matches!(ty, Some(Ty::Fn(_)))) {
            self.prog.infer_callable_assoc_args(&sig.generics, &mut sol);
        }
        if sol.iter().any(|s| s.is_none_or(|ty| has_hole(self.prog, ty))) {
            self.args_from_partial_bounds(&sig, &mut sol, expressions.map(|(args, skip, _)| (args, skip)));
            // A trait method's receiver can supply a callable whose Fn bound
            // names a parameter left unsolved by the method's arguments and result.
            let callable_receiver = match sig.self_ty {
                Some(Ty::Param(index)) => matches!(
                    sig.params.first(),
                    Some(Ty::Param(receiver) | Ty::Ref(_, Ty::Param(receiver))) if *receiver == index
                ),
                Some(Ty::Struct(_)) => sig.impl_trait.is_some(),
                _ => false,
            };
            if sig.has_self && callable_receiver && sig.comparable_method_regions() && sol.contains(&None) {
                self.solve_from_fn_bounds(&sig, &mut sol);
            }
            // prelude の helper のダミーの型引数 `G` (呼ばれた分だけインスタンスにするためのもの) は ()
            for (i, g) in sig.generics.iter().enumerate() {
                if g.0 == "G" && sol[i].is_none() {
                    sol[i] = Some(Ty::Unit);
                }
            }
            if let Some(i) = sol.iter().position(|s| s.is_some_and(|t| has_hole(self.prog, t))) {
                return err(span, format!("cannot infer type parameter `{}`; annotate the type", sig.generics[i].0));
            }
        }
        if let Some(e) = self.ref_item_mismatch(&sig, &sol) {
            return err(span, e);
        }
        let args = match sol.iter().copied().collect::<Option<Vec<Ty>>>() {
            Some(args) => args,
            // (the check again of a fn whose first stopped here (compile): `!` for what nothing decides, to find an
            // error of the rest of the body, which rustc reports instead of this one)
            None if crate::acg::infer_fallback() => sol.iter().map(|s| s.unwrap_or(Ty::Never)).collect(),
            None => {
                let i = sol.iter().position(|s| s.is_none()).unwrap();
                return err(span, format!("cannot infer type parameter `{}`", sig.generics[i].0));
            }
        };
        // Check the lookup's Borrow goal with the selected Q and the caller's where clauses.
        if self.user_code && self.env_rigid && sig.has_self
            && let [receiver, _] = arg_tys
            && sig.generics.last().is_some_and(|(name, _)| name == "Q")
            && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.prelude_from)
            && let Ty::Struct(map) = self.strip_refs(*receiver)
            && self.std_struct_name(map) == "BTreeMap"
            && let [key, _] = self.prog.structs[map as usize].args.as_slice()
            && let Some(&query) = args.last()
            && !self.has_structured_bound("Borrow", *key, &[query])
            && (self.prog.tdb.excludes_standard_borrow(self.prog, *key, query)
                || self.prog.is_placeholder_ty(query) && !self.prog.names_placeholder(*key, 0)
                    && !self.prog.has_param(*key) && self.prog.is_prelude_ty(*key))
        {
            return err(span, format!("the trait bound `{}: Borrow<{}>` is not satisfied {}",
                crate::traits::display_ty(self.prog, *key), crate::traits::display_ty(self.prog, query), crate::traits::SOLVED_NO));
        }
        // A generic caller can use a conditional Debug impl through its where bound.
        // During checking the bound supplies the method even when the impl's own
        // parameter bounds cannot be proved for the placeholders.
        if sig.impl_trait.as_deref() == Some("Debug")
            && let Some(receiver) = sig.self_ty.map(|ty| self.prog.subst(ty, &args))
            && self.has_structured_bound("Debug", receiver, &[])
            && let Some(declaration) = self.prog.traits.get("Debug").and_then(|items| {
                items.iter().copied().find(|&method| self.prog.names[method as usize].rsplit("::").next() == Some("fmt"))
            })
        {
            return self.resolve_call(declaration, arg_tys, vec![Some(receiver)], ret_hint, span);
        }
        // trait の関数を `Tr::m(&x)` で呼んだら、実装があればそちらへ静的ディスパッチ
        if sig.trait_of.is_some() {
            let m = self.prog.names[id as usize].rsplit("::").next().unwrap().to_string();
            let tr0 = sig.trait_of.as_deref().map(|t| t.split('<').next().unwrap_or(t).trim());
            if sig.has_self && let Some(tr) = tr0
                && let Some(error) = self.rigid_trait_receiver_error(args[0], tr)
            {
                return err(span, error);
            }
            let held_debug = tr0 == Some("Debug")
                && matches!(args.as_slice(), [receiver] if self.has_structured_bound("Debug", *receiver, &[]));
            let held_user = !self.env.params.is_empty() && self.prog.fn_preds.contains_key(&self.root)
                && tr0.filter(|tr| self.prog.tdb.user.contains(*tr)).is_some_and(|tr| {
                    let count = self.prog.trait_ngen.get(tr).copied().unwrap_or(1);
                    args.get(1..count).is_some_and(|trait_args| self.has_structured_bound(tr, args[0], trait_args))
                });
            let held_parameter = tr0.is_some_and(|tr| self.placeholder_holds_trait(args[0], tr));
            let from_where = held_debug || held_user || held_parameter || (self.is_prelude_sub_declaration(id)
                && matches!(args.as_slice(), [lhs, rhs] if self.has_structured_sub_bound(*lhs, *rhs)));
            let imp = match args[0] {
                _ if from_where => None,
                // (the impl of the trait the call named: through `T: A`, S's `foo` from `impl B for S` is not A's,
                // and A's default is the one when S's `impl A` does not override it)
                // (an impl for the receiver's instance: `impl A for W<u8>`'s `foo` is not W<u16>'s)
                // (one whose parameters' bounds hold of Self first: `impl Parse for Option<Label>` over `impl<T: Parse +
                // Token> Parse for Option<T>`)
                Ty::Struct(sid) => {
                    let f = format!("{}::{m}", self.prog.structs[self.prog.base_of(sid) as usize].name);
                    // (and of the trait's arguments the call has, among impls of the trait with others for the same type:
                    // `impl Contains<&u32> for Net` beside `impl Contains<&Net> for Net` (ipnet))
                    self.trait_candidate_where(&f, tr0.unwrap_or(""), |i| self.self_fits(i, args[0]) && self.prog.impl_bounds_hold(i, args[0]) && !self.impl_targs_differ(i, &args))
                        .or_else(|| self.trait_candidate_where(&f, tr0.unwrap_or(""), |i| self.self_fits(i, args[0]) && self.prog.impl_bounds_hold(i, args[0])))
                        .or_else(|| self.trait_candidate_where(&f, tr0.unwrap_or(""), |i| self.self_fits(i, args[0])))
                        // (an inherent method answers it only for the prelude's types, which write std's traits' methods so:
                        // never the program's own, `C::baz(&w)` beside `impl<T> W<T> { fn baz(&self) }` is C's)
                        .or_else(|| self.prog.method(sid, &m).filter(|&i| {
                            let it = self.prog.sigs[i as usize].impl_trait.as_deref().map(|t| t.split('<').next().unwrap_or(t).trim());
                            let user = self.prog.item_of.get(i as usize).copied().flatten().is_some_and(|x| x < self.prog.prelude_from);
                            (it == tr0 && self.self_fits(i, args[0])) || (it.is_none() && !user)
                        }))
                }
                t if t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char | Ty::Str | Ty::Slice(_) | Ty::Array(..)) => {
                    let owner = match t {
                        Ty::Slice(_) => "__slice".into(),
                        Ty::Array(..) => "__array".into(),
                        t => self.prog.tn(t),
                    };
                    let name = format!("{owner}::{m}");
                    // (of the trait's arguments the call has first, as a struct's above: `impl Pick<bool> for u8` beside
                    // `impl Pick<u8> for u8`)
                    self.trait_candidate_where(&name, tr0.unwrap_or(""), |i| self.self_fits(i, t) && !self.impl_targs_differ(i, &args))
                        .or_else(|| self.trait_candidate_where(&name, tr0.unwrap_or(""), |i| self.self_fits(i, t)))
                        .or_else(|| self.prog.index.get(&name).copied().filter(|&i|
                            self.prog.sigs[i as usize].impl_trait.is_none() && !self.prog.tdb.user.contains(tr0.unwrap_or(""))))
                }
                // (an impl of the trait for a Box type, `impl ParseQuote for Box<Pat>` (syn): `Box::m`, the one of the
                // trait whose self type is the call's)
                t @ Ty::Box(_) => {
                    let f = format!("Box::{m}");
                    self.prog.index.get(&f).copied().into_iter().chain(self.prog.overloads.get(&f).into_iter().flatten().copied()).find(|&i| {
                        let sg = &self.prog.sigs[i as usize];
                        let mut solved = vec![None; sg.generics.len()];
                        sg.impl_trait.as_deref().map(|t| t.split('<').next().unwrap_or(t).trim()) == tr0
                            && sg.self_ty.is_some_and(|st| self.prog.match_ty_exact(st, t, &mut solved))
                            && self.prog.impl_sized_args_fit(i, &solved)
                    })
                }
                // Unit impls are indexed with the name of the empty tuple.
                Ty::Unit => self.trait_candidate_where(&format!("#tuple0::{m}"), tr0.unwrap_or(""), |i| self.self_fits(i, Ty::Unit)),
                // (an impl for a fn pointer type, `impl Foo for fn() -> u8`: `__fnptr::m` of the one for this type, as
                // for a `dyn Foo` made of a `&fn() -> u8`; "`Foo::go` has no implementation" before. Only where the
                // program has one: std's `FnMut` of a fn's value comes here)
                t @ Ty::Fn(_) if !self.prog.fnptr_impls.is_empty() => {
                    self.trait_candidate_where(&format!("__fnptr::{m}"), tr0.unwrap_or(""), |i| self.self_fits(i, t))
                }
                // (an impl of the trait for a reference type (`impl<'a> Foo for &'a isize`): its method, as for a
                // `dyn Foo` made of a `&isize`)
                // (named `__ref_m` of the referent's type: the impl of the trait the call names among them, for this
                // reference (`impl A for &S` and `impl B for &S` share the name))
                t @ Ty::Ref(_, inner) => {
                    let owner = match *inner {
                        Ty::Struct(sid) => self.prog.structs[self.prog.base_of(sid) as usize].name.clone(),
                        Ty::Slice(_) => "__slice".into(),
                        Ty::Array(..) => "__array".into(),
                        it => self.prog.tn(it),
                    };
                    let f = format!("{owner}::__ref_{m}");
                    self.trait_candidate_where(&f, tr0.unwrap_or(""), |i| self.self_fits(i, t))
                        .filter(|&i| {
                            let it = self.prog.sigs[i as usize].impl_trait.as_deref().map(|t| t.split('<').next().unwrap_or(t).trim());
                            it == tr0
                        })
                        // (or an impl for references to a type parameter, `impl<T: Tr> Tr for &T`'s `T::__ref_m` (#144):
                        // a `dyn Tr` made of a `&S`, `Tr::m(&&s)`)
                        .or_else(|| tr0.filter(|tr| self.prog.ref_impls_of.contains_key(*tr)).and_then(|tr| self.ref_blanket_fn(t, &m, Some(tr))))
                }
                _ => None,
            };
            // (not an impl of the trait with other arguments for the same type: of `impl Get<u64> for S`, which
            // overrides `get`, and `impl Get<u8> for S {}`, `<S as Get<u8>>::get` is the trait's default)
            let imp = imp.filter(|&i| !self.impl_targs_differ(i, &args));
            // (else a blanket impl of the trait whose bounds hold of Self: `impl<A> Foo for A`'s `get` for a `&i32`
            // made a `dyn Foo`, before the trait's default, which is the one only when no such impl overrides it)
            // (blanket impls that are not told apart: neither is taken, and neither is the trait's default, which one
            // of them may override)
            let ambiguous = std::cell::Cell::new(false);
            // (the blanket impl's own parameters, solved from its header against the call's Self and trait arguments,
            // and how many trait arguments come before the method's own generics)
            let header: std::cell::RefCell<Option<(Vec<Option<Ty>>, usize)>> = std::cell::RefCell::new(None);
            let imp = imp.or_else(|| {
                if held_debug || held_user || held_parameter {
                    return None;
                }
                // (the trait's own: `Program::blanket` keeps one method of each name, of whichever trait came first, so
                // the methods of the name are looked through)
                let tr = tr0?;
                let prog = self.prog;
                let mut bl: Vec<u32> = prog.fns_named(&m)?.iter().copied().filter(|&c| {
                    let bsig = &prog.sigs[c as usize];
                    matches!(bsig.self_ty, Some(Ty::Param(_))) && bsig.impl_trait.as_deref().is_some_and(|t| t.split('<').next().unwrap_or(t).trim() == tr)
                }).collect();
                // (two blanket impls of a generic trait (`impl<T: Into<Str>> A<Str> for T`, `impl<T: Into<String>>
                // A<String> for T`) told apart by the trait's arguments the call has, when the headers name none of the
                // impls' parameters: the one whose header has them)
                let known = args.len() > 1 && args[1..].iter().all(|&a| !prog.has_param(a) && !has_hole(prog, a));
                if bl.len() > 1 && known {
                    bl.retain(|c| prog.impl_fn_targs.get(c).is_some_and(|ia| ia.len() + 1 == args.len() && ia[..] == args[1..]));
                }
                // (one only: otherwise two blanket impls are told apart by the trait's arguments, which are not kept for
                // each method)
                let bid = *bl.first()?;
                if bl.len() > 1 {
                    ambiguous.set(true);
                    return None;
                }
                // (the trait's arguments the call has (after Self) are those of the blanket impl's header)
                if let Some(es) = self.prog.impl_targs.get(tr) {
                    let mut bes = es.iter().filter(|e| matches!(e.0, Ty::Param(_)) && (!known || e.1.iter().any(|&a| prog.has_param(a)) || e.1[..] == args[1..]));
                    if let Some((st, targs, ng)) = bes.next() {
                        if bes.next().is_some() {
                            ambiguous.set(true);
                            return None;
                        }
                        let mut isol = vec![None; *ng];
                        if !self.prog.match_ty(*st, args[0], &mut isol) {
                            return None;
                        }
                        for (k, &ta) in targs.iter().enumerate() {
                            if !args.get(1 + k).is_some_and(|&want| self.prog.match_ty(ta, want, &mut isol)) {
                                return None;
                            }
                        }
                        *header.borrow_mut() = Some((isol, targs.len()));
                    }
                }
                let bounds = self.prog.blanket_bounds.get(tr);
                bounds.is_none_or(|bs| blanket_impls_hold(self.prog, args[0], bs, &mut vec![], &mut vec![])).then_some(bid)
            });
            if imp.is_none() && ambiguous.get() {
                return err(span, format!("`{}` has no implementation for `{}` that is told apart from the trait's other blanket impls", self.prog.names[id as usize], self.prog.tn(args[0])));
            }
            // (impls of the trait with other arguments for the same type (`impl Conv<u64> for u8` and `impl Conv<bool>
            // for u8`): the one whose method has the trait's signature under the trait's arguments the call has (Self,
            // then the trait's own: `T = bool`), as the solver selects the impl whose head matches the goal)
            let imp = imp.map(|imp| {
                let Some(group) = self.prog.overloads.get(self.prog.names[imp as usize].split('#').next().unwrap_or("")) else { return imp };
                let want_ret = self.prog.subst(sig.ret, &args);
                let want_params: Vec<Ty> = sig.params.iter().map(|&t| self.prog.subst(t, &args)).collect();
                if self.prog.has_param(want_ret) || want_params.iter().any(|&t| self.prog.has_param(t)) {
                    return imp;
                }
                let fit: Vec<u32> = group.iter().copied().filter(|&c| {
                    let cs = &self.prog.sigs[c as usize];
                    // A return type alone cannot distinguish two impls with different trait arguments.
                    !cs.is_generic() && cs.self_ty == args.first().copied() && cs.impl_trait.as_deref().map(|t| t.split('<').next().unwrap_or(t).trim()) == tr0 && cs.ret == want_ret && cs.params.len() == want_params.len()
                        && !self.impl_targs_differ(c, &args)
                        && cs.params.iter().zip(&want_params).skip(1).all(|(a, b)| a == b)
                }).collect();
                if fit.len() == 1 { fit[0] } else { imp }
            });
            if let Some(imp) = imp {
                let isig = &self.prog.sigs[imp as usize];
                if !isig.is_generic() {
                    return Ok((imp, isig.clone()));
                }
                // ジェネリックな impl (`impl<T: D> D for Vec<T>`): Self との照合で impl の型引数を、
                // メソッド自身の型引数は trait 側の解 (Self の後ろ) から
                let mut s2: Vec<Option<Ty>> = vec![None; isig.generics.len()];
                if let Some(st) = isig.self_ty {
                    self.prog.match_ty(st, args[0], &mut s2);
                }
                // (a blanket impl's parameters as its header solved them (`impl<T, U> A<[U; 2]> for T` with
                // `A<[u16; 2]>`: U is u16), and the method's own generics after the trait's arguments)
                let (own_from, k0) = match header.borrow_mut().take() {
                    Some((isol, ntargs)) => {
                        for (slot, x) in s2.iter_mut().zip(&isol) {
                            if slot.is_none() {
                                *slot = *x;
                            }
                        }
                        (1 + ntargs, isol.len())
                    }
                    None => {
                        let own_from = tr0.and_then(|tr| self.prog.trait_ngen.get(tr).copied()).unwrap_or(1).min(args.len());
                        let method_start = s2.len().saturating_sub(args.len() - own_from);
                        if s2[..method_start].contains(&None) {
                            if let Some(patterns) = self.prog.generic_impl_fn_targs.get(&imp) {
                                if !self.bind_impl_targs(patterns, &args[1..own_from], &mut s2) {
                                    return err(span, "selected trait implementation does not match its trait arguments (E0277)");
                                }
                            } else if !self.prog.impl_fn_targs.contains_key(&imp) {
                                // Preserve inference from trait arguments for slots belonging to the impl header.
                                let impl_start = s2.len().saturating_sub(args.len() - 1);
                                for (slot, &arg) in s2[impl_start..method_start].iter_mut().zip(&args[1..own_from]) {
                                    if slot.is_none() {
                                        *slot = Some(arg);
                                    }
                                }
                            }
                        }
                        (own_from, method_start)
                    }
                };
                for (j, &a) in args.get(own_from..).unwrap_or(&[]).iter().enumerate() {
                    if let Some(slot) = s2.get_mut(k0 + j) {
                        if slot.is_none() {
                            *slot = Some(a);
                        }
                    }
                }
                // (a parameter only another one's Fn bound says, `impl<F, T> Parser for F where F: FnOnce(Stream) ->
                // Result<T>` (syn's `Parser::parse2(T::parse, tokens)`): from what the solved one is called as)
                if s2.iter().any(Option::is_none) {
                    self.solve_from_fn_bounds(isig, &mut s2);
                }
                // (and one only a binding of another one's bound says, `impl<T, P> AnyValueParser for P where P:
                // TypedValueParser<Value = T>` (clap_builder's, behind `Box<dyn AnyValueParser>`): P's Value)
                if s2.iter().any(Option::is_none) {
                    self.solve_from_bindings(isig, &mut s2);
                }
                let Some(iargs) = s2.into_iter().collect::<Option<Vec<Ty>>>() else {
                    return err(span, format!("cannot infer the type parameters of `{}`", self.prog.names[imp as usize]));
                };
                let mut g = self.insts.lock().unwrap();
                let iid = g.request(self.prog, imp, iargs).or_else(|e| err(span, e))?;
                self.requested.push(iid);
                return Ok((iid, g.sig(self.prog, iid).clone()));
            }
            // (Self a type parameter's placeholder: the trait's method itself, with the trait's signature; its
            // instance is not compiled)
            let placeholder = from_where || matches!(args[0], Ty::Struct(s) if self.prog.is_placeholder(s));
            if !sig.has_body && !placeholder {
                return err(span, format!("`{}` has no implementation for `{}`", self.prog.names[id as usize], self.prog.tn(args[0])));
            }
            if sig.has_body && !placeholder && self.user_code
                && let Some(tr) = tr0
                && let Some(&end) = self.prog.trait_ngen.get(tr).filter(|&&n| n > 1)
                && let Some(trait_args) = args.get(1..end)
                // A generic body's concrete recheck can still see a provisional numeric default.
                && self.prog.tdb.excludes_default_call(self.prog, args[0], tr, trait_args, !self.prog.sigs[self.root as usize].is_generic())
            {
                let args_text = trait_args.iter().map(|&ty| crate::traits::display_ty(self.prog, ty)).collect::<Vec<_>>().join(", ");
                let goal = format!("{tr}<{args_text}>");
                let recv = crate::traits::display_ty(self.prog, args[0]);
                return err(span, format!("{} (E0277)", crate::traits::not_held(&recv, &goal)));
            }
        }
        let mut g = self.insts.lock().unwrap();
        // The placeholder check can prove a mutable reference lacks Copy or
        // Clone only when the caller has no where predicate that could supply it.
        if g.lenient && self.env_rigid {
            for ((name, bounds), &ty) in sig.generics.iter().zip(&args) {
                if !matches!(ty, Ty::Ref(true, _)) || self.prog.names_placeholder(ty, 0) {
                    continue;
                }
                if let Some(trait_name) = bounds.iter().find(|bound| {
                    matches!(bound.as_str(), "Copy" | "Clone")
                        && !self.prog.tdb.user.contains(bound.as_str())
                }) {
                    return err(span, format!(
                        "the trait bound `{}: {trait_name}` is not satisfied (for `{name}`) {}",
                        crate::traits::display_ty(self.prog, ty), crate::traits::SOLVED_NO,
                    ));
                }
            }
        }
        let iid = g.request(self.prog, id, args).or_else(|e| err(span, e))?;
        self.requested.push(iid);
        Ok((iid, g.sig(self.prog, iid).clone()))
    }

    /// Whether the program's `&mut self` method id cannot store what its arguments borrow in self, by its signature's
    /// regions: each argument region is 'static, elided (a fresh one), or a lifetime of the fn's own that is not in
    /// the self type and is in no declared outlives; no argument names a type parameter
    pub(crate) fn args_kept_out_of_self(&self, id: u32) -> bool {
        use crate::types::{R_ELIDED, R_ELIDED_ADT, R_STATIC};
        let s = &self.prog.sigs[id as usize];
        // (the prelude's iterator methods that take a predicate or a fold step by value and keep none of it: std's
        // `fn find<P>(&mut self, predicate: P)`, whose P the iterator's type does not name, so `it.find(|x| *x == key)`
        // leaves key free once it returns (heapless's LinearMap::insert))
        if s.has_self
            && matches!(s.params.first(), Some(Ty::Ref(true, _)))
            && self.prog.item_of.get(id as usize).copied().flatten().is_some_and(|i| i >= self.prog.prelude_from)
            && matches!(
                self.prog.names[id as usize].rsplit("::").next().map(|n| n.split('#').next().unwrap_or(n)),
                Some("find" | "find_map" | "position" | "rposition" | "any" | "all" | "try_fold" | "try_for_each")
            )
        {
            return true;
        }
        if !s.has_self || !matches!(s.params.first(), Some(Ty::Ref(true, _))) || !self.prog.item_of.get(id as usize).copied().flatten().is_some_and(|i| i < self.prog.prelude_from) {
            return false;
        }
        // (None: the signature writes no lifetime, so each argument's is elided, a fresh one that no lifetime of
        // the self type outlives: what it borrows cannot be stored in self (regex-syntax's `visitor.visit_class_set_
        // binary_op_in(op)` with a visitor of a type that holds a reference, the trait's own declaration))
        let r = s.regions.as_deref();
        let n = s.params.len();
        // (an argument of a type parameter the self type does not name, whose bounds name no lifetime: what it borrows
        // cannot be stored in self, as no field can hold a value of that type (ipnet's `self.read_atomically(|p: &mut
        // Parser| pf(p))` with `F: FnOnce(&mut Parser) -> Option<T>`))
        let own_param = |t: Ty| match t {
            Ty::Param(k) => s.self_ty.is_some_and(|st| !self.prog.has_param(st)) && s.generics.get(k as usize).is_some_and(|(name, bs)| {
                let named_lt = |b: &String| b.match_indices('\'').any(|(i, _)| !(b[i + 1..].starts_with('_') || b[i + 1..].starts_with("static")));
                !bs.iter().any(named_lt) && !r.is_some_and(|r| r.ty_outlives.iter().any(|(x, c)| x == name && *c != R_STATIC))
            }),
            _ => false,
        };
        if n < 2 || r.is_some_and(|r| r.slots.len() < n) || s.params[1..].iter().any(|&t| self.prog.has_param(t) && !own_param(t)) {
            return false;
        }
        let Some(r) = r else { return true };
        let inner: &[u8] = r.slots[0].get(1..).unwrap_or(&[]);
        let fine = |a: u8| {
            a == R_STATIC
                || a == R_ELIDED
                // (a path written without its lifetimes, `x: &Op` / `p: Parser`: elided in an argument, fresh ones too)
                || a == R_ELIDED_ADT
                || (a >= r.outer && a < R_STATIC && !inner.contains(&a) && !r.outlives.iter().any(|&(x, y)| x == a || y == a))
        };
        r.slots[1..n].iter().flatten().all(|&a| fine(a))
    }

    /// A short outer borrow of an argument cannot be stored in the receiver.
    /// Keep the loans already held inside the argument, which may share the receiver's lifetimes.
    fn retain_receiver_sources(&self, id: u32, args: &[&Expr], srcs: &mut Vec<borrowck::Src>) {
        use crate::types::{R_ELIDED, R_STATIC};
        let sig = &self.prog.sigs[id as usize];
        let Some(regions) = sig.regions.as_deref() else { return };
        let name = &self.prog.names[id as usize];
        let group = name.split('#').next().unwrap_or(name);
        if sig.self_ty.is_none_or(|ty| self.prog.has_param(ty)) || self.prog.overloads.contains_key(group) {
            return;
        }
        let receiver_regions = regions.slots.first().and_then(|slots| slots.get(1..)).unwrap_or(&[]);
        for (i, arg) in args.iter().enumerate() {
            let Expr::Ref(_, place) = strip_paren(arg) else { continue };
            if !sig.params.get(i + 1).is_some_and(|&ty| matches!(ty, Ty::Ref(..)) && !self.prog.has_param(ty)) {
                continue;
            }
            let Some(&outer) = regions.slots.get(i + 1).and_then(|slots| slots.first()) else { continue };
            let fresh = outer == R_ELIDED || (outer >= regions.outer && outer < R_STATIC
                && !receiver_regions.contains(&outer) && !regions.outlives.iter().any(|&(a, b)| a == outer || b == outer));
            if fresh && let Some(&loan) = self.bk.loan_of.get(&(&**place as *const Expr as usize)) {
                srcs.retain(|src| *src != borrowck::Src::Loan(loan));
            }
        }
    }

    /// Of the fns of id's overload group with id's self type, the one whose parameters the types fit (id when none or
    /// more than one does)
    pub(crate) fn overload_fitting(&self, id: u32, tys: &[Ty]) -> u32 {
        let gname = &self.prog.names[id as usize];
        let Some(cands) = self.prog.overloads.get(gname).or_else(|| self.prog.overloads.get(gname.split('#').next().unwrap_or(gname))) else {
            return id;
        };
        let own = &self.prog.sigs[id as usize];
        let fits = |c: u32| {
            let cs = &self.prog.sigs[c as usize];
            cs.self_ty == own.self_ty
                && cs.params.len() == tys.len()
                && cs.params.iter().zip(tys).all(|(&p, &t)| self.prog.match_ty(p, t, &mut vec![None; cs.generics.len()]))
        };
        if fits(id) {
            return id;
        }
        let mut it = cands.iter().copied().filter(|&c| fits(c));
        match (it.next(), it.next()) {
            (Some(c), None) => c,
            _ => id,
        }
    }

    /// A From implementation whose self type and argument match this conversion.
    pub(crate) fn user_from_for_box(&self, target: Ty, source: Ty) -> Option<u32> {
        let key = "Box::from";
        self.prog.index.get(key).copied().into_iter().chain(self.prog.overloads.get(key).into_iter().flatten().copied()).find(|&id| {
            let sig = &self.prog.sigs[id as usize];
            let (Some(self_ty), [input]) = (sig.self_ty, sig.params.as_slice()) else { return false };
            if !sig.impl_trait.as_deref().is_some_and(|tr| tr.split('<').next().unwrap_or(tr).trim().rsplit("::").next() == Some("From")) {
                return false;
            }
            if sig.generics.is_empty() {
                return self_ty == target && *input == source;
            }
            let mut args = vec![None; sig.generics.len()];
            self.prog.match_ty_exact(self_ty, target, &mut args)
                && self.prog.match_ty_exact(*input, source, &mut args)
                && args.iter().all(Option::is_some)
                && self.prog.impl_sized_args_fit(id, &args)
        })
    }

    /// Of impls of one trait with different arguments that a receiver fits, the one whose arguments are those of a
    /// bound of the fn checked on the receiver's type (a parameter's, or a where clause's): None when no bound, or
    /// none or more than one impl, tells
    fn overload_by_param_bound(&self, cands: &[u32], at: Ty, fits: &dyn Fn(u32, Ty) -> bool) -> Option<u32> {
        let mut bare = at;
        while let Ty::Ref(_, inner) = bare {
            bare = *inner;
        }
        let base = |c: u32| {
            let t = self.prog.sigs[c as usize].impl_trait.as_deref()?;
            let t = t.split('<').next().unwrap_or(t).trim();
            Some(t.rsplit("::").next().unwrap_or(t))
        };
        let fit: Vec<u32> = cands.iter().copied().filter(|&c| fits(c, at)).collect();
        let tr = base(*fit.first()?)?;
        if fit.len() < 2 || !fit.iter().all(|&c| base(c) == Some(tr)) {
            return None;
        }
        let sig = &self.prog.sigs[self.root as usize];
        let names: Vec<&str> = sig.generics.iter().map(|g| g.0.as_str()).collect();
        let types: Vec<Ty> = names.iter().map(|name| self.env.params.iter().find(|g| g.0 == *name).map(|g| g.1)).collect::<Option<_>>()?;
        // (the bounds on the receiver's type: of the parameters it is, and of the where clauses whose subject it is)
        let mut bounds: Vec<&str> = Vec::new();
        for ((_, bs), &t) in sig.generics.iter().zip(&types) {
            if t == bare {
                bounds.extend(bs.iter().map(String::as_str));
            }
        }
        for (subject, qualifier, bs) in self.prog.fn_preds.get(&self.root).into_iter().flatten() {
            if self.prog.pred_subject(subject, qualifier, sig, &names, &types) == Some(bare) {
                bounds.extend(bs.iter().map(String::as_str));
            }
        }
        let wanted: Vec<Vec<Ty>> = bounds
            .iter()
            .filter_map(|b| crate::ast_summary::bound_args(b))
            .filter(|(n, xs)| n == tr && !xs.is_empty())
            .filter_map(|(_, xs)| xs.iter().map(|x| self.prog.resolve_g(x, &names).ok().map(|x| self.prog.subst(x, &types))).collect())
            .collect();
        let [wanted] = &wanted[..] else { return None };
        let heads = self.prog.impl_targs.get(tr)?;
        let by_args = |c: u32| {
            let cs = &self.prog.sigs[c as usize];
            let Some(st) = cs.self_ty else { return false };
            let mut sol = vec![None; cs.generics.len()];
            if !self.prog.match_ty(st, bare, &mut sol) {
                return false;
            }
            let solved: Vec<Ty> = sol.iter().enumerate().map(|(k, s)| s.unwrap_or(Ty::Param(k as u8))).collect();
            let mut own = heads.iter().filter(|(hst, xs, _)| *hst == st && xs.len() == wanted.len());
            match (own.next(), own.next()) {
                (Some((_, xs, _)), None) => xs.iter().zip(wanted).all(|(&x, &w)| self.prog.subst(x, &solved) == w),
                _ => false,
            }
        };
        let mut picked = fit.iter().copied().filter(|&c| by_args(c));
        match (picked.next(), picked.next()) {
            (Some(c), None) => Some(c),
            _ => None,
        }
    }

    pub(crate) fn pick_overload(&self, id: u32, recv: Option<Ty>, args: &[&Expr], expected: Option<Ty>) -> u32 {
        if self.keep_overload.get() == Some(id) {
            self.keep_overload.set(None);
            return id;
        }
        // (the prelude's stand-in for one of std's inherent fns, `impl __Radix for u32`'s from_str_radix, which the path
        // lookup took before a trait impl's of the program's, num-traits' `impl Num for u32` (#1340): an inherent fn,
        // whatever the others' parameters)
        if recv.is_none() && self.prog.standin_over_program_fns(id) {
            return id;
        }
        // (by the group's name: a candidate's own may carry an overload suffix, `S::from#1`)
        let gname = &self.prog.names[id as usize];
        let Some(cands) = self.prog.overloads.get(gname).or_else(|| self.prog.overloads.get(gname.split('#').next().unwrap_or(gname))) else {
            return id;
        };
        // (`i64::from(nz)`, std's From impl the path took (std_from_of_number_path): not a `from` of another trait of the
        // program's for the number, num-traits' generic `NumCast::from<N>`, which any argument fits, and which rustc does
        // not take there)
        let std_from: Vec<u32>;
        let cands: &Vec<u32> = if self.prog.disambiguate_numeric_from && recv.is_none() && self.prog.number_from_trait(id) == Some(true) {
            std_from = cands.iter().copied().filter(|&c| self.prog.number_from_trait(c) != Some(false)).collect();
            &std_from
        } else {
            cands
        };
        // A previous receiver probe may have skipped a private inherent method.
        let accessible;
        let cands = if self.prog.field_priv.as_deref().is_some_and(|privacy| !privacy.methods.is_empty())
            && let Some(Ty::Struct(sid)) = recv.map(|ty| self.strip_refs(ty))
            && let Some((_, member)) = gname.split('#').next().unwrap_or(gname).rsplit_once("::")
            && self.prog.inherent_method_hidden(sid, member)
        {
            accessible = cands.iter().copied().filter(|&id| self.prog.sigs[id as usize].impl_trait.is_some()).collect();
            &accessible
        } else {
            cands
        };
        // (a function without `self` in impls for other self types (`impl L for [u8; 4]` / `[u8; 2]`, `fn n<T>(x: T)`):
        // not an overload of this one. The caller chose it by the self type, and its first argument says nothing of
        // that. Methods with `self` are told apart by the receiver below)
        let own = &self.prog.sigs[id as usize];
        // Preserve an inherent receiver method selected by the type-qualified path.
        if recv.is_none() && own.has_self && own.impl_trait.is_none() && own.trait_of.is_none()
            && cands.first().is_some_and(|&first| {
                let indexed = &self.prog.sigs[first as usize];
                indexed.impl_trait.is_some() && indexed.self_ty == own.self_ty
            })
        {
            return id;
        }
        let same_self: Vec<u32>;
        let has_self = |c: &u32| self.prog.sigs[*c as usize].has_self;
        let cands: &Vec<u32> = if own.has_self && recv.is_some() && !cands.iter().all(has_self) {
            // (a method call of a method with `self`: a function without it is no candidate, `s.f()` with `impl S { fn
            // f(x: &S) }` beside `impl Tr for S { fn f(&self) }` is Tr's (self_method, #207). Nor one that takes its
            // receiver another way: self_method_at chose by the receiver's step, and the receiver is passed as that one
            // takes it, `(&mut s).f()` with `Take::f(&mut self)` beside `S::f(&self)` is Take's)
            let kind = |c: u32| match self.prog.sigs[c as usize].params.first() {
                Some(Ty::Ref(m, _)) => Some(*m),
                _ => None,
            };
            same_self = cands.iter().copied().filter(|c| has_self(c) && kind(*c) == kind(id)).collect();
            &same_self
        } else if own.has_self || cands.iter().all(|&c| self.prog.sigs[c as usize].self_ty == own.self_ty) {
            cands
        } else {
            // (also an impl for an instance of the generic one's self type, or the other way round: `impl<T: Clone>
            // From<&[T]> for Vec<T>` beside `impl From<&str> for Vec<u8>` (allocator-api2's), told apart by the argument
            // below. Not two instances (`W<u8>` / `W<u16>`): the caller chose by the self type)
            let unify = |c: u32| {
                let cs = &self.prog.sigs[c as usize];
                match (own.self_ty, cs.self_ty) {
                    (Some(x @ Ty::Struct(a)), Some(y @ Ty::Struct(b))) if self.prog.base_of(a) == self.prog.base_of(b) => {
                        self.prog.match_ty(x, y, &mut vec![None; own.generics.len()])
                            || self.prog.match_ty(y, x, &mut vec![None; cs.generics.len()])
                            // (or one whose self type is the result expected, `Box<[u8]>` of `impl<T: Copy, A> From<&[T]>
                            // for Box<[T], A>` beside `impl<T> From<T> for Box<T>`, both with parameters)
                            || expected.is_some_and(|w| !self.prog.has_param(w) && self.prog.match_ty(y, w, &mut vec![None; cs.generics.len()]))
                    }
                    _ => false,
                }
            };
            same_self = cands.iter().copied().filter(|&c| self.prog.sigs[c as usize].self_ty == own.self_ty || unify(c)).collect();
            if same_self.len() <= 1 {
                // (an instance the argument picks, where the path names the type without arguments: `Formatter::from(self)`
                // with `From<&ast::Error> for Formatter<ast::ErrorKind>` beside `From<&hir::Error> for
                // Formatter<hir::ErrorKind>` (regex-syntax's error.rs), the one whose parameter the argument fits)
                if let (None, false, [a]) = (recv, own.has_self, args) {
                    if let Some(at) = self.peek(a).filter(|&t| !self.prog.has_param(t)) {
                        let fits = |c: u32| {
                            let cs = &self.prog.sigs[c as usize];
                            cs.params.len() == 1 && self.prog.match_ty(cs.params[0], at, &mut vec![None; cs.generics.len()])
                        };
                        let base = |t: Option<Ty>| match t {
                            Some(Ty::Struct(s)) => Some(self.prog.base_of(s)),
                            _ => None,
                        };
                        if base(own.self_ty).is_some() && !fits(id) {
                            let alt: Vec<u32> = cands.iter().copied().filter(|&c| c != id && base(self.prog.sigs[c as usize].self_ty) == base(own.self_ty) && fits(c)).collect();
                            if let [c] = alt[..] {
                                return c;
                            }
                        }
                    }
                }
                return id;
            }
            &same_self
        };
        // (a function without `self` or arguments in impls of one trait with other arguments for one type (typenum's
        // `impl ToInt<i8> for Z0 { fn to_int() -> i8 }` beside `ToInt<i16>`'s): the one whose result is the type
        // expected, from which rustc infers the trait's argument)
        if recv.is_none() && args.is_empty() && !own.has_self && own.impl_trait.is_some() {
            if let Some(want) = expected.filter(|&w| !self.prog.has_param(w)) {
                let by_ret: Vec<u32> = cands.iter().copied().filter(|&c| self.prog.sigs[c as usize].impl_trait.is_some() && self.prog.sigs[c as usize].ret == want).collect();
                if let [c] = by_ret[..] {
                    return c;
                }
            }
        }
        // (an integer literal, `Ipv4Addr::from(0)` beside `From<[u8; 4]>` and `From<u32>`: `{integer}` is the one
        // candidate's that takes an integer, as rustc infers it; with two, or one taking `i32`, the literal is the `i32`
        // it defaults to, below. Only among trait impls' functions that take the call's arguments: an inherent one comes
        // first, as in rustc's path resolution, `S::f(0)` with `impl S { fn f<T>(_: T) }` beside `impl Tr for S { fn
        // f(_: u32) }` is S's, whatever its parameters)
        // (an unsuffixed literal only, `1f32` / `1u8` are of their types; and the one candidate whose parameters all
        // take the arguments, as sema's pick_by_trait_args asks: `M::make(0, true)` is `impl<T> Make<T, bool>`'s, not
        // `Make<u32, u8>`'s, whose first parameter alone takes the literal)
        let inherent_fn = |c: &u32| self.prog.sigs[*c as usize].impl_trait.is_none();
        if recv.is_none() && !own.has_self && args.first().is_some_and(|a| is_unsuffixed_int_lit(a)) && !cands.iter().any(inherent_fn) {
            let takes = |c: &u32| {
                let sig = &self.prog.sigs[*c as usize];
                let mut sol = vec![None; sig.generics.len()];
                sig.params.len() == args.len()
                    && sig.params.iter().zip(args).all(|(&pt, a)| {
                        if is_unsuffixed_int_lit(a) {
                            pt.is_int() || self.prog.has_param(pt)
                        } else if is_float_lit(a) {
                            pt.is_float() || self.prog.has_param(pt)
                        } else {
                            self.peek(a).is_none_or(|t| self.prog.has_param(t) || self.prog.match_ty(pt, t, &mut sol))
                        }
                    })
            };
            let mut fit = cands.iter().copied().filter(takes);
            if let (Some(one), None) = (fit.next(), fit.next()) {
                return one;
            }
        }
        // (a literal's own type first: the type inference may have unified it with one overload's parameter, `"yo"` as
        // the `&[u8]` of `impl<T> From<&[T]> for MyVec<T>` where a `MyVec<u8>` is expected, beside `From<&str>`)
        let lit_own = |a: &Expr| if matches!(strip_paren(a), Expr::Lit(..)) { self.peek_syn(a) } else { None };
        let Some(at) = recv.or_else(|| args.first().and_then(|a| lit_own(a).or_else(|| self.peek(a)))) else {
            return id;
        };
        // (an inherent method of an impl for one instance of the type (`impl<T> W<&T>` beside `impl<T> W<&mut T>`):
        // the receiver's references inside the type arguments are its own too)
        let fits = |c: u32, at: Ty| {
            let sig = &self.prog.sigs[c as usize];
            let mut sol = vec![None; sig.generics.len()];
            sig.params.first().is_some_and(|&pt| self.prog.match_ty(pt, at, &mut sol)
                && self.prog.impl_sized_args_fit(c, &sol)
                && (sig.impl_trait.is_some() || self.prog.arg_refs_agree(pt, at)))
        };
        // (impls of two traits of one name, `a::M` and `b::M` for u32: the one whose trait is in scope here)
        let base = |c: u32| self.prog.sigs[c as usize].impl_trait.as_deref().map(|t| t.split('<').next().unwrap_or(t).trim());
        // (`&String` は `&str` の候補に: deref の強制変換)
        let deref = match at {
            Ty::Ref(m, Ty::Struct(sid)) if self.prog.structs[*sid as usize].name == "String" => Some(Ty::Ref(m, intern(Ty::Str))),
            Ty::Ref(_, Ty::Ref(m, i)) => Some(Ty::Ref(*m, i)),
            _ => None,
        };
        // (impls of one trait with different arguments for one type, the receiver of a parameter's type of the fn
        // checked: the arguments of the trait its bound names, as rustc's method lookup through the bound, whatever
        // result is expected: `B: RangeBounds<i64>` with B = `RangeInclusive<&i64>` (clap's `.range(r.start()..=
        // r.end())`) is the impl for `RangeInclusive<&T>`, not the one for `RangeInclusive<T>`, whose argument is `&i64`)
        if recv.is_some() && let Some(c) = self.overload_by_param_bound(cands, at, &fits) {
            return c;
        }
        if let Some(receiver) = recv
            && self.explicit_trait.is_none()
            && let Some(c) = self.prog.array_callable_overload(id, receiver, args.len(), |index, arity| {
                let arg = strip_paren(args[index]);
                if let Expr::Closure(_, params, _, _, _) = arg {
                    return (params.len() == arity).then(|| params.iter().map(|(_, ty)| self.parse_ty(ty.as_ref()?).ok()).collect());
                }
                if let Some(function) = self.fn_item(arg) {
                    let sig = &self.prog.sigs[function as usize];
                    if !sig.is_generic() && sig.params.len() == arity {
                        return Some(sig.params.iter().copied().map(Some).collect());
                    }
                }
                let (params, _) = self.prog.callable_sig(self.peek(arg)?)?;
                (params.len() == arity).then(|| params.into_iter().map(Some).collect())
            })
        {
            return c;
        }
        // (impls of one trait with different arguments for one type (`impl Conv<u64> for u8`, `impl Conv<bool> for
        // u8`): the receiver fits both, the trait's argument tells them apart, as the trait solver's matching of the
        // impls' heads does. Here the argument is what the call's result must be: the one whose result is that type)
        if let Some(want) = expected.filter(|&w| !self.prog.has_param(w)) {
            // (the receiver by value or by reference: the impls' self type)
            let mut bare = at;
            while let Ty::Ref(_, i) = bare {
                bare = *i;
            }
            // (an inherent method that fits comes first, whatever the result: `s.f()` with `impl S { fn f() }`)
            let inherent = self.explicit_trait.is_none()
                && cands.iter().any(|&c| self.prog.sigs[c as usize].impl_trait.is_none() && (fits(c, at) || self.prog.sigs[c as usize].self_ty == Some(bare)));
            let mut fit: Vec<u32> = cands.iter().copied().filter(|&c| self.prog.sigs[c as usize].impl_trait.is_some() && (fits(c, at) || self.prog.sigs[c as usize].self_ty == Some(bare))).collect();
            // (only impls of one trait are told apart this way: of the trait the call names (`A::f(&s)`), or the one
            // trait all candidates are of; two traits' methods of one name are not chosen by their results)
            if let Some((_, tr)) = &self.explicit_trait {
                let tr = tr.rsplit("::").next().unwrap_or(tr);
                fit.retain(|&c| base(c).map(|b| b.rsplit("::").next().unwrap_or(b)) == Some(tr));
            }
            let one_trait = fit.windows(2).all(|w| base(w[0]) == base(w[1]));
            if fit.len() > 1 && one_trait && !inherent {
                // (a generic impl's result with its parameters as the argument solves them: `impl<T> From<T> for
                // Box<T>` gives `Box<&[u8]>` of a `&[u8]`, `impl<T: Copy> From<&[T]> for Box<[T]>` the `Box<[u8]>`
                // wanted (allocator-api2's `let buf: Box<[u8]> = self.as_bytes().into()`))
                // (the impl's other parameters by the result itself: `A` of `impl<T: Copy, A> From<&[T]> for Box<[T], A>`)
                let ret_fits = |c: u32| {
                    let sig = &self.prog.sigs[c as usize];
                    if !sig.is_generic() {
                        return sig.ret == want;
                    }
                    let mut sol = vec![None; sig.generics.len()];
                    sig.params.first().is_some_and(|&pt| self.prog.match_ty(pt, at, &mut sol)) && self.prog.match_ty(sig.ret, want, &mut sol)
                };
                let by_ret: Vec<u32> = fit.iter().copied().filter(|&c| ret_fits(c)).collect();
                if by_ret.len() == 1 {
                    return by_ret[0];
                }
            }
        }
        // (the arguments past the first parameter's, which `at` is)
        let rest: &[&Expr] = if recv.is_some() { args } else { args.get(1..).unwrap_or(&[]) };
        // (of the impls that fit, one whose parameters' bounds hold for what they matched: `impl<T: Into<J>, E> Tr for
        // Result<T, E>` is not `Result<(), E>`'s when `(): Into<J>` does not hold, `impl<E> Tr for Result<(), E>` is.
        // The parameters are solved from the other arguments too, and a bound's bindings hold as well: of `impl
        // FromIterator<A> for S` and `impl FromIterator<B> for S`, `S::from_iter(v)` / `s.extend(v)` is the one whose
        // `I: IntoIterator<Item = ..>` v's Item is, which the bound's name alone does not tell)
        let bounds_hold = |c: u32, at: Ty, prove_preds: bool| {
            let sig = &self.prog.sigs[c as usize];
            let mut sol = vec![None; sig.generics.len()];
            if !sig.params.first().is_some_and(|&pt| self.prog.match_ty(pt, at, &mut sol)) {
                return false;
            }
            // A collection's type fixes parameters used in the iterator's Item bound.
            if self.explicit_trait.as_ref().is_some_and(|(_, tr)| tr == "FromIterator")
                && let Some(target) = expected.filter(|&t| !self.prog.has_param(t))
                && !self.prog.match_ty_exact(sig.ret, target, &mut sol)
            {
                return false;
            }
            for (&pt, a) in sig.params.iter().skip(1).zip(rest) {
                if let Some(t) = self.peek(a).filter(|&t| !self.prog.has_param(t)) {
                    self.prog.match_ty(pt, t, &mut sol);
                }
            }
            let names: Vec<&str> = sig.generics.iter().map(|(n, _)| n.as_str()).collect();
            // (a parameter not solved stands for itself: a binding that names it is not known, not a mismatch)
            let args: Vec<Ty> = sol.iter().enumerate().map(|(k, s)| s.unwrap_or(Ty::Param(k as u8))).collect();
            sig.generics.iter().zip(&sol).all(|((_, bs), a)| match a {
                Some(a) if !self.prog.has_param(*a) => bs.iter().all(|b| {
                    // In a generic body, the caller's bounds supply the placeholder's projections.
                    if b.contains('=') && self.prog.is_placeholder_ty(*a) {
                        if self.prog.tdb.placeholder_binding_mismatch(self.prog, *a, b, &names, &args).is_some() {
                            return false;
                        }
                        if self.prog.tdb.holds_in(self.prog, *a, b, &names, &args) == crate::traits::Ans::Yes {
                            return true;
                        }
                    }
                    self.prog.implements(*a, b) && self.prog.bindings_fit(*a, b, &names, &args)
                }),
                _ => true,
            }) && (!prove_preds || self.prog.fn_preds.get(&c).is_none_or(|preds| {
                preds.iter().all(|(ty, tr, bounds)| {
                    self.prog.pred_subject(ty, tr, sig, &names, &args).is_some_and(|subject| {
                        bounds.iter().all(|bound| {
                            self.prog.tdb.holds_in(self.prog, subject, bound, &names, &args) == crate::traits::Ans::Yes
                        })
                    })
                })
            }))
        };
        // (and whose other parameters take the other arguments' types: `impl Add<A> for S` / `impl Add<B> for S`, the
        // right-hand side's)
        let args_fit = |c: u32| {
            let sig = &self.prog.sigs[c as usize];
            let mut sol = vec![None; sig.generics.len()];
            sig.params.first().is_some_and(|&pt| self.prog.match_ty(pt, at, &mut sol))
                && sig.params.iter().skip(1).zip(rest).all(|(&pt, a)| {
                    // (an unsuffixed literal by its kind, not the type it defaulted to: `o.maybe_max(0.0)` with
                    // `MaybeMath<f32, _>` beside `MaybeMath<Option<f32>, _>` for `Option<f32>` (taffy's) is the f32 one)
                    if is_float_lit(a) && !self.prog.has_param(pt) {
                        return pt.is_float();
                    }
                    self.peek(a).is_none_or(|t| self.prog.has_param(t) || self.prog.match_ty(pt, t, &mut sol))
                })
        };
        // (`a::M::m(&x)`: the impl of the trait the call named, also through the deref coercion; never an inherent
        // method of the same name)
        if let Some((m, tr)) = &self.explicit_trait {
            let name = &self.prog.names[id as usize];
            // (an impl for a reference, `impl PartialEq for &X`: its methods are `X::__ref_eq`)
            let last = name.rsplit("::").next().map(|l| l.split('#').next().unwrap_or(l));
            // (an impl for `&&T` too: every `__ref_` off)
            let bare = last.map(|mut l| {
                while let Some(b) = l.strip_prefix("__ref_") {
                    l = b;
                }
                l
            });
            if last == Some(m.as_str()) || bare == Some(m.as_str()) {
                let of_tr = |c: u32| base(c) == Some(tr.as_str());
                // (one for the receiver's own type first: `&[T]`'s impl, not `&mut [T]`'s)
                let exact = |c: u32| {
                    let sig = &self.prog.sigs[c as usize];
                    let mut sol = vec![None; sig.generics.len()];
                    sig.params.first().is_some_and(|&pt| self.prog.match_ty_exact(pt, at, &mut sol) && self.prog.impl_sized_args_fit(c, &sol))
                };
                // (and of the trait's impls with other arguments, `impl Tag<u8> for W` / `impl Tag<char> for W`, the one
                // whose parameters take the arguments and whose bounds hold for them: `Tag::tag(&w, v)` with v's
                // `IntoIterator<Item = ..>`, as for a method call below; the receiver's own type first all the same)
                let takes = |c: u32| args_fit(c) && bounds_hold(c, at, false);
                let found = cands
                    .iter()
                    .find(|&&c| of_tr(c) && exact(c) && takes(c))
                    .or_else(|| cands.iter().find(|&&c| of_tr(c) && fits(c, at) && takes(c)))
                    .or_else(|| cands.iter().find(|&&c| of_tr(c) && exact(c)))
                    .or_else(|| cands.iter().find(|&&c| of_tr(c) && fits(c, at)));
                if let Some(&c) = found {
                    return c;
                }
                if let Some(c) = deref.and_then(|d| cands.iter().copied().find(|&c| of_tr(c) && fits(c, d))) {
                    return c;
                }
                if let Some(&c) = cands.iter().find(|&&c| of_tr(c)) {
                    return c;
                }
            }
        }
        // (inherent methods of one name in impls for disjoint instances, `W<&T>::copied` / `W<&mut T>::copied`: the one
        // whose self type is the receiver's own, no coercion)
        let inherent_only = cands.iter().all(|&c| self.prog.sigs[c as usize].impl_trait.is_none() && self.prog.sigs[c as usize].has_self);
        if inherent_only {
            let exact = |c: u32, at: Ty| {
                let sig = &self.prog.sigs[c as usize];
                let mut sol = vec![None; sig.generics.len()];
                sig.params.first().is_some_and(|&pt| self.prog.match_ty_exact(pt, at, &mut sol) && self.prog.impl_sized_args_fit(c, &sol))
            };
            if let Some(&c) = cands.iter().find(|&&c| exact(c, at)) {
                return c;
            }
        }
        let first_fit = |pick: &dyn Fn(u32) -> bool| {
            let mut fit = cands.iter().copied().filter(|&c| pick(c) && fits(c, at));
            let first = fit.next()?;
            match fit.next() {
                None => Some(first),
                Some(second) => {
                    let mut all: Vec<u32> = [first, second].into_iter().chain(fit).collect();
                    // (an inherent method that fits before the traits' methods, also when a trait's takes the arguments'
                    // types and the inherent one does not: `s.run(7u16)` is `S::run(&self, u8)`'s E0308, as in rustc's
                    // method lookup)
                    let inherent = |c: &u32| self.prog.sigs[*c as usize].impl_trait.is_none();
                    if all.iter().any(inherent) && !all.iter().all(inherent) {
                        all.retain(inherent);
                        if let [one] = all[..] {
                            return Some(one);
                        }
                    }
                    let by = |f: &dyn Fn(u32) -> bool| all.iter().copied().find(|&c| f(c));
                    // (a receiver of the parameter's own type before a coercion: `&[T]`'s impl, not `&mut [T]`'s)
                    let exact = |c: u32| {
                        let sig = &self.prog.sigs[c as usize];
                        sig.params.first().is_some_and(|&pt| self.prog.match_ty_exact(pt, at, &mut vec![None; sig.generics.len()]))
                    };
                    // An unsuffixed literal must take an integer RHS even if inference
                    // recorded the receiver's struct type for the operand.
                    if let [arg] = rest
                        && is_unsuffixed_int_lit(arg)
                        && self.peek(arg).is_none_or(|t| !t.is_int())
                        && let Some(tr) = base(first)
                        && (crate::program::op_assign_trait_bit(tr) != 0
                            || matches!(tr, "Add" | "Sub" | "Mul" | "Div" | "Rem" | "BitAnd" | "BitOr" | "BitXor" | "Shl" | "Shr"))
                        && all.iter().all(|&c| base(c) == Some(tr))
                    {
                        let rhs = |c: u32| self.prog.sigs[c as usize].params.get(1).copied();
                        let mut numeric = all.iter().copied().filter(|&c| rhs(c).is_some_and(|t| t.is_int()) && bounds_hold(c, at, false));
                        let one = numeric.next();
                        if let (Some(c), None) = (one, numeric.next()) {
                            return Some(c);
                        }
                        if let Some(c) = all.iter().copied().find(|&c| rhs(c) == Some(Ty::I32) && bounds_hold(c, at, false)) {
                            return Some(c);
                        }
                    }
                    // Prefer an impl whose projected predicates actually hold when both receivers
                    // fit. An unresolved predicate can still be used when no better impl is known.
                    by(&|c| exact(c) && args_fit(c) && bounds_hold(c, at, true))
                        .or_else(|| by(&|c| args_fit(c) && bounds_hold(c, at, true)))
                        .or_else(|| by(&|c| exact(c) && args_fit(c) && bounds_hold(c, at, false)))
                        .or_else(|| by(&|c| args_fit(c) && bounds_hold(c, at, false)))
                        .or_else(|| by(&|c| args_fit(c)))
                        .or_else(|| by(&|c| bounds_hold(c, at, false)))
                        .or(Some(first))
                }
            }
        };
        // (an inherent method that fits comes first, as in rustc's method lookup: then nothing changes here)
        let inherent = cands.iter().any(|&c| self.prog.sigs[c as usize].impl_trait.is_none() && fits(c, at));
        if let Some(vis) = self.traits_in_scope().filter(|_| !inherent) {
            if let Some(c) = first_fit(&|c| base(c).is_some_and(|t| vis.iter().any(|v| v == t))) {
                return c;
            }
        }
        if let Some(c) = first_fit(&|_| true) {
            return c;
        }
        deref.and_then(|d| cands.iter().copied().find(|&c| fits(c, d))).unwrap_or(id)
    }

    /// A placeholder's type parameter is `'static` by its function's bounds (`T: 'static`, or a trait whose `Self` must
    /// be `'static`)
    /// A placeholder in t (itself, or in its type arguments, under references, boxes, slices and arrays) that may not
    /// be 'static (placeholder_static)
    fn non_static_placeholder(&self, t: Ty, depth: u32) -> Option<u32> {
        if depth > 12 {
            return None;
        }
        match t {
            Ty::Struct(s) if self.prog.is_placeholder(s) => (!self.placeholder_static(s)).then_some(s),
            Ty::Struct(s) => {
                // Closure instantiations include parent parameters and call signature types.
                // The capture types determine whether the closure itself outlives 'static.
                let types = super::regionck::captures(self.prog, s)
                    .map(|(captures, _)| captures)
                    .unwrap_or(&self.prog.structs[s as usize].args);
                types.iter().find_map(|&ty| self.non_static_placeholder(ty, depth + 1))
            }
            Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) | Ty::Slice(i) | Ty::Array(i, _) => self.non_static_placeholder(*i, depth + 1),
            _ => None,
        }
    }

    pub(crate) fn placeholder_static(&self, s: u32) -> bool {
        let Some((id, k)) = self.prog.placeholder_of(s) else { return true };
        let sig = &self.prog.sigs[id as usize];
        let Some((name, bounds)) = sig.generics.get(k as usize) else { return true };
        // (`T: 'a` with `'a` reaching 'static through the outlives bounds (`'a: 'static`))
        let by_outlives = sig.regions.as_deref().is_some_and(|r| {
            r.ty_outlives.iter().any(|(t, c)| {
                if t != name {
                    return false;
                }
                let mut seen = vec![*c];
                let mut k = 0;
                while k < seen.len() {
                    if seen[k] == crate::types::R_STATIC {
                        return true;
                    }
                    for &(a, b) in &r.outlives {
                        if a == seen[k] && !seen.contains(&b) {
                            seen.push(b);
                        }
                    }
                    k += 1;
                }
                false
            })
        });
        // (a trait whose `Self` must be 'static, also through its supertraits (`trait Derived: Base`, `trait Base:
        // 'static`))
        let short = |t: &str| t.split('<').next().unwrap_or(t).trim().rsplit("::").next().unwrap_or("").to_string();
        let by_trait = bounds.iter().any(|b| {
            let mut todo = vec![short(b)];
            let mut seen: Vec<String> = vec![];
            while let Some(n) = todo.pop() {
                if seen.contains(&n) {
                    continue;
                }
                if self.prog.trait_self_outlives.iter().any(|(t, so)| short(t) == n && so.iter().any(|x| x == "static")) {
                    return true;
                }
                for (t, sups) in &self.prog.trait_supers {
                    if short(t) == n {
                        todo.extend(sups.iter().map(|x| short(x)));
                    }
                }
                seen.push(n);
            }
            false
        });
        // (or implied by a parameter's type: `_: &'static T` makes T 'static)
        fn mentions(prog: &crate::program::Program, t: Ty, k: u32, depth: u32) -> bool {
            depth < 12
                && match t {
                    Ty::Param(i) => i as u32 == k,
                    Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) | Ty::Slice(i) | Ty::Array(i, _) => mentions(prog, *i, k, depth + 1),
                    Ty::Struct(s) => prog.structs[s as usize].args.iter().any(|&a| mentions(prog, a, k, depth + 1)),
                    _ => false,
                }
        }
        let by_param = sig.regions.as_deref().is_some_and(|r| {
            let n = r.slots.len().saturating_sub(1);
            sig.params.iter().zip(&r.slots[..n]).any(|(&t, s)| matches!(t, Ty::Ref(_, i) if mentions(self.prog, *i, k, 0)) && s.first() == Some(&crate::types::R_STATIC))
        });
        // (or implied by a type of the signature whose struct or enum bounds its parameter by 'static: `fn foo<T>() ->
        // IfaceToken<T>` with `struct IfaceToken<T: 'static>` (T: 'static holds in the body, in its closures too,
        // borrowck/nested-closure-with-generic-ice.rs))
        fn implies(prog: &crate::program::Program, t: Ty, k: u32, depth: u32) -> bool {
            if depth > 12 {
                return false;
            }
            match t {
                Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) | Ty::Slice(i) | Ty::Array(i, _) => implies(prog, *i, k, depth + 1),
                Ty::Struct(s) => {
                    let b = prog.base_of(s);
                    let args = &prog.structs[s as usize].args;
                    // (also within the argument: `St<Option<T>>` and `St<&'a T>` need T: 'static too; not within a fn
                    // pointer's types (`mentions` does not look there))
                    let own = prog.adt_regions.get(&b).is_some_and(|ar| {
                        args.iter().enumerate().any(|(j, &a)| {
                            mentions(prog, a, k, 0) && prog.structs[b as usize].generics.get(j).is_some_and(|gn| ar.ty_outlives.iter().any(|x| x.0 == *gn && x.1 == crate::types::R_STATIC))
                        })
                    });
                    own || args.iter().any(|&a| implies(prog, a, k, depth + 1))
                }
                _ => false,
            }
        }
        let by_implied = !self.prog.adt_regions.is_empty() && sig.params.iter().chain(std::iter::once(&sig.ret)).any(|&t| implies(self.prog, t, k, 0));
        by_outlives || by_trait || by_param || by_implied || bounds.iter().any(|b| b.trim() == "'static")
    }

    /// Prefer a `From` overload whose source and destination share a consistent substitution.
    /// Source alone cannot distinguish `From<&str> for Arc<str>` from `From<T> for Arc<T>`.
    pub(crate) fn from_for_source(&self, sid: u32, id: u32, source: Option<Ty>) -> u32 {
        let Some(source) = source.filter(|&t| !self.prog.has_param(t)) else { return id };
        let key = format!("{}::from", self.prog.structs[self.prog.base_of(sid) as usize].name);
        let Some(group) = self.prog.overloads.get(&key).filter(|g| g.len() > 1) else { return id };
        let target = Ty::Struct(sid);
        if !self.prog.has_param(target) && !has_hole(self.prog, target) {
            let fits = |c: u32| {
                let sig = &self.prog.sigs[c as usize];
                let [input] = sig.params.as_slice() else { return false };
                let mut solved = vec![None; sig.generics.len()];
                self.prog.match_ty(*input, source, &mut solved) && self.prog.match_ty_exact(sig.ret, target, &mut solved)
            };
            if fits(id) {
                return id;
            }
            if let Some(candidate) = group.iter().copied().find(|&c| fits(c)) {
                return candidate;
            }
        }
        let takes = |c: u32| self.from_takes(c, source);
        if takes(id) {
            return id;
        }
        group.iter().copied().find(|&c| takes(c)).unwrap_or(id)
    }

    /// The type of `T::from(x)` written with T's path (a `From::from`, whose result is Self): T, where T names a type
    /// with no parameter left open
    fn from_call_ty(&self, e: &Expr) -> Option<Ty> {
        let Expr::Call(f, args) = strip_paren(e) else { return None };
        let Expr::Path(None, path) = strip_paren(f) else { return None };
        if args.len() != 1 || path.segs.len() < 2 || path.segs.last()?.name != "from" {
            return None;
        }
        let mut owner = path.clone();
        owner.segs.pop();
        self.parse_ty(&crate::parse::Ty::Path(None, owner)).ok().filter(|&t| !self.prog.has_param(t) && !matches!(t, Ty::Struct(sid) if self.prog.is_placeholder(sid)))
    }

    /// Whether `from` fn c's parameter takes a value of type source
    fn from_takes(&self, c: u32, source: Ty) -> bool {
        let sig = &self.prog.sigs[c as usize];
        sig.params.len() == 1 && self.prog.match_ty(sig.params[0], source, &mut vec![None; sig.generics.len()])
    }

    /// Whether the program's own `From` impls for Vec (`impl From<Str> for Vec<u8>`) leave std's to `Vec::from(x)` of
    /// an x of this type: none of theirs takes it (a String's bytes, an array's elements)
    pub(crate) fn std_vec_from(&self, source: Option<Ty>) -> bool {
        let Some(group) = self.prog.overloads.get("Vec::from").map(|g| g.as_slice())
            .or_else(|| self.prog.index.get("Vec::from").map(std::slice::from_ref)) else { return true };
        source.is_some_and(|t| !self.prog.has_param(t) && !group.iter().any(|&c| self.from_takes(c, t)))
    }

    /// Program::trait_scopes at this function: the traits of a colliding name in scope where it is (the innermost
    /// scope around the source line of its item; a closure is in its fn's). None for the prelude, or when no trait
    /// name collides
    pub(crate) fn traits_in_scope(&self) -> Option<&[String]> {
        if self.prog.trait_scopes.is_empty() || !self.user_code {
            return None;
        }
        let ii = self.prog.item_of.get(self.root as usize).copied().flatten()?;
        self.prog.traits_at_item(ii)
    }

    fn mixed_safety(&self, id: u32) -> bool {
        let name = &self.prog.names[id as usize];
        self.prog.overloads.get(name.split('#').next().unwrap_or(name)).is_some_and(|group| {
            group.iter().any(|&i| self.prog.sigs[i as usize].is_unsafe != self.prog.sigs[id as usize].is_unsafe)
        })
    }

    /// E0133: a call written in the source (pos.line != 0) to an `unsafe fn` outside `unsafe`
    pub(crate) fn check_unsafe_call(&self, id: u32, pos: Sp) -> R<()> {
        self.check_unsafe_call_in_context(id, pos, None)
    }

    pub(crate) fn check_unsafe_path_call(&self, id: u32, path: &Path) -> R<()> {
        self.check_unsafe_call_in_context(id, path.pos, path.call_origin)
    }

    fn check_unsafe_call_in_context(&self, id: u32, pos: Sp, origin: Option<crate::macro_spans::CallOrigin>) -> R<()> {
        if self.unsafe_ok != 0 || pos.line == 0 {
            return Ok(());
        }
        if self.prog.sigs[id as usize].is_unsafe {
            let n = self.prog.names[id as usize].rsplit("::").next().unwrap_or("").split('#').next().unwrap_or("");
            // (`__core_ptr_swap` is `ptr::swap`, kept apart from `mem::swap`'s `__core_swap`)
            let shown = match n.strip_prefix("__core_").unwrap_or(n) {
                "ptr_swap" => "ptr::swap",
                x => x,
            };
            return err(pos, format!("call to unsafe function `{shown}` is unsafe and requires unsafe block (E0133)"));
        }
        // (`env::set_var` / `env::remove_var`: unsafe from edition 2024, safe before it, as std's; before it, the
        // `deprecated_safe_2024` lint's where the program denies it)
        let edition = origin.map_or(self.edition(), |origin| origin.edition);
        if self.user_code && (edition >= 2024 || self.prog.deny_deprecated_safe) {
            let n = self.prog.names[id as usize].as_str();
            if let Some(shown) = match n {
                "__exr_env_set_var" => Some("set_var"),
                "__exr_env_remove_var" => Some("remove_var"),
                _ => None,
            } {
                if edition >= 2024 {
                    return err(pos, format!("call to unsafe function `{shown}` is unsafe and requires unsafe block (E0133)"));
                }
                if self.prog.deny_deprecated_safe && !origin.is_some_and(|origin| origin.external) {
                    return err(pos, format!("call to deprecated safe function `{shown}` is unsafe and requires unsafe block"));
                }
            }
        }
        Ok(())
    }

    /// E0133 for an unsafe std function codegen lowers itself instead of calling the prelude's `unsafe fn`
    /// (`p.add(n)` / `p.read()` on raw pointers, `slice::from_raw_parts`, `str::from_utf8_unchecked`,
    /// `get_unchecked`, `mem::zeroed`): such a path never reaches check_unsafe_call, so it checks here
    pub(crate) fn check_unsafe_op(&self, name: &str, pos: Sp) -> R<()> {
        if self.unsafe_ok == 0 && pos.line != 0 && self.user_code {
            return err(pos, format!("call to unsafe function `{name}` is unsafe and requires unsafe block (E0133)"));
        }
        Ok(())
    }

    pub(crate) fn call_fn(&mut self, id: u32, recv: Option<(Value, Ty)>, args: &[&Expr], turbofish: Option<&[GArg]>, expected: Option<Ty>, span: Sp) -> R<V> {
        self.call_fn_mode(id, recv, args, turbofish, expected, span, false, false, None, None, None)
    }

    pub(crate) fn call_fn_mode(&mut self, id: u32, recv: Option<(Value, Ty)>, args: &[&Expr], turbofish: Option<&[GArg]>, expected: Option<Ty>, span: Sp, once: bool, fixed_trait_args: bool, moved_field: Option<StackSlot>, inferred: Option<Box<crate::ast_infer::OpaqueCallTypes>>, alias_owner: Option<(Ty, usize)>) -> R<V> {
        // (a compound assignment's: taken here, so that a call among its arguments does not)
        let act = self.bk.activate.take();
        let t0 = self.bk.call_temps.len();
        self.rg.depth += 1;
        let ha = std::mem::replace(&mut self.bk.hold_args, act.is_some());
        let aa0 = std::mem::take(&mut self.bk.arg_acts);
        let has_recv = recv.is_some();
        // (a path call of a generic trait's impl method, `ToolA::from(&buf)`: Cx::trait_pick. The prelude declares
        // From / TryFrom without their parameter)
        let tp = recv.is_none() && !fixed_trait_args
            && self.prog.sigs[id as usize].impl_trait.as_deref().is_some_and(|t| matches!(t, "From" | "TryFrom") || self.prog.trait_ngen.get(t).is_some_and(|&n| n > 1));
        let tp0 = std::mem::replace(&mut self.trait_pick, tp);
        // (a method call nothing expects a type of, of a generic callee: the type inference's, Cx::method_peek_hint)
        let hinted = self.peek_m != 0 && expected.is_none() && self.peek_ret.is_none() && self.prog.sigs[id as usize].is_generic() && self.method_peek_hint(id, recv.map(|r| r.1), args.first().copied());
        let r = self.call_fn_inner(id, recv, args, turbofish, expected, span, once, moved_field, inferred, alias_owner);
        if hinted {
            self.peek_ret = None;
        }
        self.trait_pick = tp0;
        if r.is_ok() && self.bk_on() && self.user_code {
            self.bk_closure_stores(id, args, has_recv);
        }
        let arg_acts = std::mem::replace(&mut self.bk.arg_acts, aa0);
        self.bk.hold_args = ha;
        // (the arguments are evaluated and their loans still live: the reservation ends, the `&mut` loan is taken)
        if let Some((ev, tid)) = act {
            if let borrowck::Ev::Acc(_, borrowck::Acc::Borrow(l), _) = ev {
                self.bk.add_activation(l);
            }
            if self.bk_on() {
                self.bk_ev(borrowck::Ev::Acc(borrowck::BPlace { local: tid, proj: vec![] }, borrowck::Acc::Read, SP));
                self.bk_ev(borrowck::Ev::Dead(tid, SP));
                if let Some(t) = self.bk.call_temps.iter_mut().rev().find(|t| **t == tid) {
                    *t = u32::MAX;
                }
            }
            self.bk_push(Some(ev));
        }
        // (and the arguments' implicit `&mut` reborrows, the same way)
        for (ev, tid) in arg_acts {
            if self.bk_on() {
                self.bk_ev(borrowck::Ev::Acc(borrowck::BPlace { local: tid, proj: vec![] }, borrowck::Acc::Read, SP));
                self.bk_ev(borrowck::Ev::Dead(tid, SP));
                if let Some(t) = self.bk.call_temps.iter_mut().rev().find(|t| **t == tid) {
                    *t = u32::MAX;
                }
            }
            self.bk_push(Some(ev));
        }
        self.rg.depth -= 1;
        self.bk_call_temps_end(t0);
        if self.bk_on() {
            let opaque = self.bk_opaque_mask(id, self.prog.sigs[id as usize].ret_from).is_some_and(|m| m & !(1 << 63) != 0);
            self.bk.last_call = Some((id, opaque));
        }
        r
    }

    /// A closure passed where a bound gives its parameter one of the callee's lifetimes (`fn some_fn<'a>(_: &'a i32, _:
    /// impl FnOnce(&'a i32))`), whose body stores the parameter in what it captures (`v.push(c)`, `*r = c`, a call of a
    /// captured closure whose parameter has one region, `some_closure(c)`): that capture holds what the arguments for
    /// the lifetime borrow, as rustc's closure region requirements make the function know (closures/issue-113087.rs).
    /// The closure's body is checked on its own, with the regions from outside related to one another
    fn bk_closure_stores(&mut self, id: u32, args: &[&Expr], has_recv: bool) {
        if !args.iter().any(|a| matches!(strip_paren(a), Expr::Closure(..))) {
            return;
        }
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        let Some(rs) = sig.regions.clone() else { return };
        if prog.item_of.get(id as usize).copied().flatten().is_none_or(|i| i >= prog.prelude_from) {
            return;
        }
        let off = has_recv as usize;
        for (j, a) in args.iter().enumerate() {
            let Expr::Closure(_, ins, _, body, _) = strip_paren(a) else { continue };
            let Some(&pt) = sig.params.get(j + off) else { continue };
            let Some((_, _, text)) = self.fn_bound_with_text(sig, pt) else { continue };
            // (the bound's parameters' lifetimes: the callee's own, not a binder's)
            if text.contains("for") {
                continue;
            }
            let Ok(f) = crate::parse::parse_file(&format!("type __B = dyn {text};")) else { continue };
            let Some(crate::parse::ItemKind::Type(_, _, _, Some(crate::parse::Ty::Dyn(bs)))) = f.items.first().map(|i| &i.kind) else { continue };
            let Some(crate::parse::Bound::Trait(_, bp)) = bs.first() else { continue };
            let Some((bps, _)) = bp.segs.last().and_then(|s| s.fn_args.clone()) else { continue };
            for (pi, (pat, _)) in ins.iter().enumerate() {
                let Pat::Ident(_, _, pname, None) = pat else { continue };
                let Some(crate::parse::Ty::Ref(Some(l), _, _)) = bps.get(pi) else { continue };
                let Some(code) = rs.lts.iter().position(|x| x == l) else { continue };
                // (the arguments whose types name the lifetime: what it holds)
                let mut srcs = vec![];
                for (k, slots) in rs.slots.iter().enumerate().take(sig.params.len()) {
                    if k == j + off || k < off || !slots.contains(&(code as u8)) {
                        continue;
                    }
                    if let Some(x) = args.get(k - off) {
                        self.bk_direct_pub(x, &mut srcs);
                    }
                }
                if srcs.is_empty() {
                    continue;
                }
                let mut targets: Vec<String> = vec![];
                let params: Vec<&str> = ins.iter().filter_map(|(p, _)| if let Pat::Ident(_, _, n, None) = p { Some(n.as_str()) } else { None }).collect();
                closure_stores(body, pname, &params, &mut targets, 0);
                for t in targets {
                    // (a local of the function's, not one the closure's body declares)
                    if closure_declares(body, &t, 0) {
                        continue;
                    }
                    let callee_closure = self.lookup(&t).is_some_and(|(_, ty)| matches!(ty, Ty::Struct(s) if self.prog.closure_of_struct.contains_key(&self.prog.base_of(s))));
                    let held = match self.lookup(&t) {
                        Some((_, Ty::Struct(s))) if callee_closure => self.hr_lost.iter().any(|h| h.0 == self.prog.base_of(s)),
                        _ => true,
                    };
                    if !held {
                        continue;
                    }
                    let seg = crate::parse::Seg { name: t.clone(), args: vec![], fn_args: None, text: t.clone() };
                    let e = Expr::Path(None, crate::parse::Path { call_origin: None, global: false, segs: vec![seg], pos: Default::default() });
                    self.bk_flow_into(&e, &srcs);
                }
            }
        }
    }

    /// `__exr_atomic_{load,store,xchg,xadd,cas,fence}(p, ..)` as one instruction (None: not a type it has one for)
    fn atomic_intrinsic(&mut self, op: &str, vals: &[(Value, Ty, Sp)]) -> Option<V> {
        if op == "fence" {
            self.b.ins().fence();
            return Some((None, Ty::Unit));
        }
        let t = match vals.first()?.1 {
            Ty::Ptr(_, t) => *t,
            _ => return None,
        };
        let ct = clif_ty(t)?;
        if !matches!(ct, types::I8 | types::I16 | types::I32 | types::I64) {
            return None;
        }
        let p = vals[0].0;
        let v = match (op, vals.len()) {
            ("load", 1) => self.b.ins().atomic_load(ct, p),
            ("store", 2) => {
                self.b.ins().atomic_store(vals[1].0, p);
                return Some((None, Ty::Unit));
            }
            ("xchg", 2) => self.b.ins().atomic_rmw(crate::ir::AtomicOp::Xchg, p, vals[1].0),
            ("xadd", 2) => self.b.ins().atomic_rmw(crate::ir::AtomicOp::Add, p, vals[1].0),
            ("cas", 3) => self.b.ins().atomic_cas(p, vals[1].0, vals[2].0),
            _ => return None,
        };
        Some((Some(v), t))
    }

    fn check_collect_item(&self, result: Ty, item: Ty, span: Sp) -> R<()> {
        if self.prog.has_param(item) || has_hole(self.prog, item) {
            return Ok(());
        }
        let fits = match result {
            Ty::Box(Ty::Slice(element)) => **element == item,
            Ty::Struct(id) if self.std_struct_name(id) == "Vec" && scalar_iterator_item(item) => {
                let element = self.prog.structs[id as usize].args.first().copied();
                element.is_none_or(|ty| self.prog.has_param(ty) || has_hole(self.prog, ty) || ty == item)
            }
            Ty::Struct(id) if matches!(self.std_struct_name(id), "Rc" | "Arc") => {
                match self.prog.structs[id as usize].args.as_slice() {
                    [Ty::Slice(element)] => **element == item,
                    _ => true,
                }
            }
            Ty::Box(Ty::Str) => match item {
                Ty::Char | Ty::Ref(false, Ty::Char | Ty::Str) | Ty::Box(Ty::Str) => true,
                Ty::Struct(id) => matches!(self.std_struct_name(id), "String" | "__CowStr"),
                _ => false,
            },
            _ => true,
        };
        if !fits {
            let result = self.prog.tn(result);
            let item = self.prog.tn(item);
            return err(span, format!("a value of type `{result}` cannot be built from an iterator over elements of type `{item}` (E0277)"));
        }
        Ok(())
    }

    /// `parse(F) -> Result<F::Output, E>` can determine the type of a generic function item
    /// when the expected result fixes the output of the trait's callable blanket impl.
    fn projected_callable_hint(&self, sig: &FnSig, param: Ty, expected: Ty) -> Option<Ty> {
        let Ty::Param(index) = param else { return None };
        let (_, bounds) = sig.generics.get(index as usize)?;
        fn collect(cx: &Cx<'_>, param: Ty, pattern: Ty, expected: Ty, bounds: &[String], inferred: &mut Option<Ty>) -> bool {
            match (pattern, expected) {
                (Ty::Assoc(assoc), output) if assoc.base == param && !cx.prog.has_param(output) => {
                    if let Some(hint) = cx.prog.projected_callable(bounds, &assoc.name, output) {
                        if inferred.is_some_and(|previous| previous != hint) {
                            return false;
                        }
                        *inferred = Some(hint);
                    }
                    true
                }
                (Ty::Struct(a), Ty::Struct(b)) if cx.prog.base_of(a) == cx.prog.base_of(b) => {
                    cx.prog.structs[a as usize].args.iter().zip(&cx.prog.structs[b as usize].args)
                        .all(|(&a, &b)| collect(cx, param, a, b, bounds, inferred))
                }
                (Ty::Ref(m, a), Ty::Ref(n, b)) if m == n => collect(cx, param, *a, *b, bounds, inferred),
                (Ty::Box(a), Ty::Box(b)) => collect(cx, param, *a, *b, bounds, inferred),
                _ => true,
            }
        }
        let mut inferred = None;
        collect(self, param, sig.ret, expected, bounds, &mut inferred).then_some(inferred).flatten()
    }

    /// A unique callable blanket impl can fix a closure's inputs while its output stays inferred.
    #[cold]
    fn trait_closure_inputs(&self, sig: &FnSig, param: Ty, solution: &[Option<Ty>], arity: usize) -> Option<Vec<Ty>> {
        let Ty::Param(index) = param else { return None };
        let (_, bounds) = sig.generics.get(index as usize)?;
        let names: Vec<_> = sig.generics.iter().map(|(name, _)| name.as_str()).collect();
        let mut hints = bounds.iter().filter_map(|bound| {
            let (tr, args) = crate::ast_summary::bound_args(bound)?;
            let args = args.iter().map(|arg| {
                let ty = self.prog.partial_subst(self.prog.resolve_bound_g(arg, &names, sig.self_ty).ok()?, solution);
                (!self.prog.has_param(ty) && !self.prog.names_placeholder(ty, 0)).then_some(ty)
            }).collect::<Option<Vec<_>>>()?;
            self.prog.tdb.closure_input_hint(self.prog, &tr, &args)
        });
        let inputs = hints.next()?;
        (inputs.len() == arity && hints.all(|other| inputs == other)).then(|| inputs.to_vec())
    }

    /// Keep the identity of a trait's default function item until its arguments can coerce to a pointer.
    #[cold]
    fn check_qualified_default_items(&self, sig: &FnSig, skip: usize, args: &[&Expr], sol: &[Option<Ty>], hint: Option<Ty>) -> R<()> {
        let default_item = |arg: &Expr| {
            let path @ Expr::Path(Some(owner), path_segments) = strip_paren(arg) else { return None };
            let [trait_segment, member] = path_segments.segs.as_slice() else { return None };
            if !trait_segment.args.is_empty() || !member.args.is_empty() {
                return None;
            }
            let (id, method) = self.callee(path)?;
            if method.trait_of.is_none() || !method.has_body || method.generics.len() != 1 {
                return None;
            }
            let owner = self.parse_ty(owner).ok().filter(|&owner| !self.prog.has_param(owner))?;
            Some((id, owner))
        };
        let params = &sig.params[skip..];
        for (index, (&arg, &param)) in args.iter().zip(params).enumerate().skip(1) {
            let Ty::Param(slot) = param else { continue };
            if sol.get(slot as usize) != Some(&None) || sig.ret == param && matches!(hint, Some(Ty::Fn(_))) {
                continue;
            }
            let Some((item, owner)) = default_item(arg) else { continue };
            let Some(first) = params.iter().position(|&other| other == param).filter(|&first| first < index) else { continue };
            let Some((first_item, first_owner)) = default_item(args[first]) else { continue };
            if item == first_item && owner != first_owner {
                return Err(self.at(value_pos(arg), format!(
                    "mismatched types: expected a function item for `{}`, found one for `{}` (E0308)",
                    self.prog.tn(first_owner), self.prog.tn(owner),
                )));
            }
        }
        Ok(())
    }

    fn call_fn_inner(&mut self, id: u32, recv: Option<(Value, Ty)>, args: &[&Expr], turbofish: Option<&[GArg]>, expected: Option<Ty>, span: Sp, once: bool, moved_field: Option<StackSlot>, inferred: Option<Box<crate::ast_infer::OpaqueCallTypes>>, alias_owner: Option<(Ty, usize)>) -> R<V> {
        // (this call's: not the calls in its arguments')
        let store_args = std::mem::take(&mut self.bk.store_args);
        let open_args = std::mem::take(&mut self.bk.open_args);
        // (an unannotated `let`'s initializer, or an argument for a type parameter not known yet: Bk::exp_hint)
        let let_hint = std::mem::take(&mut self.bk.exp_hint);
        let hint_ann = if let_hint { self.bk.hint_ann_next.take() } else { None };
        // (the receiver's region tree is this call's: the calls in the arguments must not take it)
        let rg_recv = if recv.is_some() { self.rg.recv.take() } else { None };
        let rg_sp = std::mem::take(&mut self.rg.call_sp);
        // (the closure: spawn's argument, or Builder::spawn's after its receiver, which a path call
        // (`Builder::spawn(b, f)`) passes as the first argument)
        if self.spawns(id) {
            let at = usize::from(recv.is_none() && self.prog.names[id as usize] != "__core_spawn");
            if let Some(c) = args.get(at) {
                self.check_spawn_closure(c)?;
            }
        }
        // (戻り値を書く先: 引数の中の呼び出しには渡さない)
        let hint = self.dst_hint.take();
        let unsize_to = self.unsize_to.take();
        let id0 = id;
        let id = self.pick_overload(id, recv.map(|r| r.1), args, expected);
        // (E0133 was checked on the fn found before the overload was chosen: an `unsafe fn` chosen in its place, by
        // the traits in scope, needs the same check)
        // (also when the group mixes safe and unsafe methods (a vector's `m` of two traits): the check before the choice
        // is left to here, on the one chosen, even when it is the first)
        if self.unsafe_ok == 0 && self.user_code && self.prog.sigs[id as usize].is_unsafe
            && ((id != id0 && !self.prog.sigs[id0 as usize].is_unsafe) || self.mixed_safety(id0))
        {
            let n = self.prog.names[id as usize].rsplit("::").next().unwrap_or("").split('#').next().unwrap_or("");
            return err(span, format!("call to unsafe function `{n}` is unsafe and requires unsafe block (E0133)"));
        }
        // (a callee with a where clause no region proves (`where for<'b> &'b (): 'a`, SigSyn::hr_outlives))
        if !self.prog.hr_outlives.is_empty() && self.user_code {
            let hs = self.prog.item_of.get(id as usize).copied().flatten().and_then(|i| self.prog.hr_outlives.get(&i));
            if let Some(n) = hs.and_then(|hs| hs.iter().find(|h| !h.starts_with('?'))) {
                return err(span, format!("higher-ranked lifetime error (could not prove `{n}`)"));
            }
        }
        let sig0 = self.prog.sigs[id as usize].clone();
        if let Some(tf) = turbofish.filter(|tf| tf.iter().any(|a| matches!(a, GArg::Lifetime(_)))) {
            self.lifetime_args(&sig0, tf, recv.is_some())?;
        }
        // (E0107: type arguments for a method of the program's without generic parameters, of its own or its impl's:
        // `b.a::<'_, T>()` of `fn a(&self)` (lifetimes/late-bound-lifetime-parameters-60622.rs))
        if let (Some(tf), Some(_), true, true) = (turbofish, recv, self.user_code, sig0.generics.is_empty()) {
            let n = tf.iter().filter(|a| !matches!(a, GArg::Lifetime(_))).count();
            if n > 0 && self.prog.item_of.get(id as usize).copied().flatten().is_some_and(|i| i < self.prog.prelude_from) {
                let (a, was) = if n == 1 { ("argument", "was") } else { ("arguments", "were") };
                return err(span, format!("method takes 0 generic arguments but {n} generic {a} {was} supplied (E0107)"));
            }
        }
        // (and through a path: a free fn of the program's with another number of type and const arguments than its
        // own parameters, not counting an `impl Trait` argument's (`two::<String>(100)` of `fn two<A, B>(_: B)`), and an
        // associated function or method of the program's with no generic parameters (`S::f::<i64>()`))
        if let (Some(tf), None, true) = (turbofish, recv, self.user_code) {
            let ntf = tf.iter().filter(|a| !matches!(a, GArg::Lifetime(_))).count();
            let free = sig0.impl_of.is_none() && sig0.self_ty.is_none() && sig0.trait_of.is_none();
            let n = sig0.generics.iter().filter(|g| !hidden_param(&g.0)).count();
            if ntf > 0 && (free && ntf != n || !free && sig0.generics.is_empty())
                && self.prog.item_of.get(id as usize).copied().flatten().is_some_and(|i| i < self.prog.prelude_from)
            {
                let w = |k: usize| if k == 1 { "argument" } else { "arguments" };
                // (rustc's word for one with a `self` parameter, called by its path too: "method")
                let what = if free { "function" } else if sig0.has_self { "method" } else { "associated function" };
                let n = if free { n } else { 0 };
                return err(span, format!("{what} takes {n} generic {} but {ntf} generic {} supplied (E0107)", w(n), if ntf == 1 { "argument was" } else { "arguments were" }));
            }
        }
        // (a callee that requires 'static (`fn f<T: 'static>`, `&'static T`): checked from its arguments on
        // (`f(&g())`: the temporary))
        // (or whose bounds are of traits an impl of which has regions to relate: the trait obligations they make)
        let lt_bound = || !self.prog.tdb.lt_traits.is_empty() && (sig0.generics.iter().any(|(_, bs)| bs.iter().any(|b| self.prog.tdb.lt_traits.contains(super::regionck::bound_trait(b)))) || self.prog.fn_where_hr.contains_key(&id));
        // (or whose result's type has a struct or an enum that bounds a type parameter by 'static: what it requires of
        // the result's regions is the caller's to prove, rg_call)
        let ret_static = || self.prog.item_of.get(id as usize).copied().flatten().is_some_and(|i| i < self.prog.prelude_from) && super::regionck::has_static_bound_adt(self.prog, sig0.ret, 0);
        if !self.rg.on && self.rg.eligible && self.inline_depth == 0 && (sig0.regions.as_deref().is_some_and(|r| Self::callee_needs_static(r) || Self::callee_ties_place(r)) || sig0.params.iter().any(|&p| Self::static_object(p)) || lt_bound() || ret_static()) {
            self.rg_late_on();
        }
        let skip = recv.is_some() as usize;
        // (a C variadic fn's arguments past the named ones, `syscall(SYS_futex, &FD, op, ..)`: passed as they are, after
        // the named ones)
        let named = sig0.params.len().saturating_sub(skip);
        let (args, va_args) = if sig0.variadic && args.len() > named { args.split_at(named) } else { (args, &[][..]) };
        if sig0.params.len() != args.len() + skip {
            let at_least = if sig0.variadic { "at least " } else { "" };
            return err(span, format!("expected {at_least}{} arguments, found {}", named, args.len()));
        }
        // 実引数を先に評価する (ジェネリックなら型を見てから呼び先を決める)。
        // 型パラメータは turbofish → 前の引数の順に分かった分だけ、後の引数の期待型に使う
        let mut initial_types = self.turbofish_sol(&sig0, turbofish)?;
        if let Some((pattern, _)) = alias_owner {
            self.alias_self_arguments(&sig0, pattern, &mut initial_types);
        }
        if let Some(actual) = &self.seg_targs
            && let Some(patterns) = self.prog.generic_impl_fn_targs.get(&id)
            && !self.bind_impl_targs(patterns, actual, &mut initial_types)
        {
            return err(span, "selected trait implementation does not match its trait arguments (E0277)");
        }
        // (the type parameters a turbofish, an alias's or an impl's arguments decide, before the inference's)
        let decided = initial_types.iter().take(64).enumerate().fold(0u64, |m, (i, s)| if s.is_some() { m | 1 << i } else { m });
        if let Some(types) = inferred.filter(|types| types.callee == id) {
            for (slot, ty) in initial_types.iter_mut().zip(types.arguments) {
                *slot = slot.or(ty);
            }
        }
        // A qualified path applies only to its callee, including when lowering nested argument calls.
        self.seg_self = None;
        self.seg_targs = None;
        let mut sol = initial_types.clone();
        // `Box::pin(future::pending())` first pins the concrete pending future, then unsizes it to the expected object.
        if self.prog.names[id as usize] == "__exr_box_pin" && sol == [None]
            && let [arg] = args && let Expr::Call(function, arguments) = strip_paren(arg)
            && arguments.is_empty() && let Expr::Path(_, path) = &**function
            && path.segs.last().is_some_and(|segment| segment.args.is_empty())
            && let Some(pending) = self.fn_item(function)
            && self.prog.names[pending as usize] == "__exr_future_pending"
            && let Some(Ty::Struct(pin)) = expected && self.prog.is_prelude_pin(pin)
            && let [Ty::Box(Ty::Dyn(object))] = self.prog.structs[pin as usize].args.as_slice()
            && self.dyn_trait_args(object).0 == "Future"
            && let Some((_, output)) = self.dyn_bindings(object).into_iter().find(|(name, _)| name == "Output")
            && !self.prog.has_param(output) && !has_hole(self.prog, output)
            && let Ty::Struct(pending_result) = self.prog.sigs[pending as usize].ret
        {
            sol[0] = Some(Ty::Struct(self.prog.instantiate(self.prog.base_of(pending_result), vec![output])?));
        }
        // (a callee's where clause that a binder's lifetime outlives, `for<'a> &'a T: 'a` (SigSyn::hr_outlives, marked
        // `?`): it holds of a type that outlives every region, and rustc proves it from no where clause of the caller's,
        // its own included: of one of the caller's type parameters not bounded by 'static, "`T` does not live long
        // enough" (regions/forall-wf-ref-reflexive.rs). Of the type arguments a turbofish gives)
        if turbofish.is_some() && !self.prog.hr_outlives.is_empty() && self.user_code {
            let hs = self.prog.item_of.get(id as usize).copied().flatten().and_then(|i| self.prog.hr_outlives.get(&i));
            for h in hs.into_iter().flatten().filter_map(|h| h.strip_prefix('?')) {
                let ty = h.split_once("> ").map_or(h, |x| x.1).rsplit_once(':').map_or("", |x| x.0);
                let named = |g: &str| ty.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|w| w == g);
                for (k, (g, _)) in sig0.generics.iter().enumerate() {
                    let Some(t) = sol.get(k).copied().flatten().filter(|_| named(g)) else { continue };
                    // (a placeholder not bounded by 'static. Of a fn with such a clause on the parameter itself, by its
                    // written bounds only: the clause reads as one, `&'a T: 'static`, which proves nothing here)
                    let Ty::Struct(ph) = t else { continue };
                    let Some((f, j)) = self.prog.is_placeholder(ph).then(|| self.prog.placeholder_of(ph)).flatten() else { continue };
                    let Some((n, bs)) = self.prog.sigs[f as usize].generics.get(j as usize) else { continue };
                    let own = self.prog.item_of.get(f as usize).copied().flatten().and_then(|i| self.prog.hr_outlives.get(&i)).is_some_and(|hs| {
                        hs.iter().filter_map(|h| h.strip_prefix('?')).any(|h| h.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|w| w == n))
                    });
                    let stat = if own { bs.iter().any(|b| b == "'static") } else { self.placeholder_static(ph) };
                    if !stat {
                        return err(span, format!("`{n}` does not live long enough"));
                    }
                }
            }
        }
        // (the type arguments known without the expected type, where that is only what inference found (`let r =
        // Rc::new(v);`): an argument for one still unknown is no coercion site, so a `&mut` place there is moved (E0382
        // when it is used after). Of an annotation with holes (`let r: Rc<_> = ..`), its written arguments are known)
        let mut arg_sol = (let_hint && self.bk_on() && sig0.params[skip.min(sig0.params.len())..].iter().any(|t| matches!(t, Ty::Param(_)))).then(|| sol.clone());
        if let (Some(hs), Some(a)) = (&mut arg_sol, hint_ann) {
            if !matches!(a, Ty::Param(crate::program::HOLE)) {
                let mut s2 = hs.clone();
                if self.prog.match_ty(sig0.ret, a, &mut s2) {
                    for (h, x) in hs.iter_mut().zip(s2) {
                        if h.is_none() && x != Some(Ty::Param(crate::program::HOLE)) {
                            *h = x;
                        }
                    }
                } else {
                    arg_sol = None;
                }
            }
        }
        // 期待型が戻り値と同じ型の (具体的な) インスタンスなら、そこから型パラメータを解いておく
        // (`let r: RefCell<Vec<String>> = RefCell::new(vec![]);` の空の vec![] の要素型)
        let result_hint = expected.or_else(|| {
            // The type solved for a standard map's result can determine the type of a generic function item.
            self.peek_ret.and_then(|(callee, ty)| {
                (callee == id && matches!(self.prog.names[id as usize].as_str(), "Option::map" | "Result::map" | "Iterator::map")
                    && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.prelude_from)
                    && !has_hole(self.prog, ty)).then_some(ty)
            })
        });
        if let Some(hint) = result_hint {
            let same_shape = match (hint, sig0.ret) {
                (Ty::Struct(es), Ty::Struct(rs)) => self.prog.base_of(es) == self.prog.base_of(rs),
                (Ty::Fn(_), Ty::Fn(_)) => true,
                (_, Ty::Param(_)) if self.prog.names[id as usize] == "Option::map_or_else"
                    && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.std_items_from) => true,
                _ => false,
            };
            if same_shape && !self.prog.has_param(hint) && self.prog.has_param(sig0.ret) {
                // (not an unsized type for a parameter that is Sized: `W(ManuallyDrop::new(5u8))` where a `W<dyn Tr>` is
                // wanted (syn's `NoDrop<dyn IterTrait>`) is a ManuallyDrop<u8>, unsized after)
                let mut by_ret = sol.clone();
                if matches!(hint, Ty::Fn(_)) {
                    // A callback argument can depend on the generic types in the expected function pointer.
                    if !self.prog.match_ty_exact(sig0.ret, hint, &mut by_ret) {
                        by_ret.clone_from(&sol);
                    }
                } else {
                    self.prog.match_ty(sig0.ret, hint, &mut by_ret);
                }
                for (i, x) in by_ret.into_iter().enumerate() {
                    let unsized_ok = |t: Ty| !matches!(t, Ty::Dyn(_) | Ty::Str | Ty::Slice(_)) || self.prog.fn_maybe_unsized.get(&id).is_some_and(|v| v.contains(&i));
                    if let (None, Some(t)) = (sol[i], x) {
                        if unsized_ok(t) {
                            sol[i] = Some(t);
                        }
                    }
                }
            }
        }
        if self.user_code && args.len() > 1 && sol.contains(&None)
            && args[1..].iter().any(|arg| matches!(strip_paren(arg), Expr::Path(Some(_), _)))
        {
            self.check_qualified_default_items(&sig0, skip, args, &sol, result_hint)?;
        }
        // (a parameter that is a fn pointer over the type parameters, `f: fn(T)`, and an argument of a fn type (a fn
        // item that is not generic, a fn pointer): it decides them before the arguments are lowered in order, so an
        // earlier literal (`spawn(100, f)` with `fn f(i: isize)`) takes their type, not i32)
        for (a, &pt) in args.iter().zip(&sig0.params[skip.min(sig0.params.len())..]) {
            if !matches!(pt, Ty::Fn(_)) || !self.prog.has_param(pt) {
                continue;
            }
            let known_pointer = || self.peek(a).filter(|t| matches!(t, Ty::Fn(_)) && !self.prog.has_param(*t));
            let ft = match a {
                Expr::Path(..) => match self.fn_item(a) {
                    Some(fid) if self.prog.sigs[fid as usize].generics.is_empty() => {
                        let fs = &self.prog.sigs[fid as usize];
                        Some(Ty::Fn(crate::types::intern_fn(crate::types::FnTy { foreign_abi: fs.foreign_abi, is_unsafe: fs.pointer_is_unsafe(), params: fs.params.clone(), ret: fs.ret })))
                    }
                    Some(_) => None,
                    None => known_pointer(),
                },
                Expr::Closure(..) | Expr::Paren(..) | Expr::Block(None, ..) => {
                    // A block tail is a coercion site too, including an unsafe block
                    // that lets the closure call an unsafe function.
                    let tail = borrowck::value_tail(a);
                    if let Expr::Closure(_, ps, _, _, _) = tail {
                        let pts: Option<Vec<Ty>> = ps.iter().map(|(p, _)| self.lets.get(&(p as *const Pat as usize)).copied()).collect();
                        match (pts, self.peek(tail)) {
                            (Some(pts), Some(r)) if !pts.iter().chain([&r]).any(|&t| self.prog.has_param(t) || has_hole(self.prog, t)) => {
                                Some(Ty::Fn(crate::types::intern_fn(crate::types::FnTy { foreign_abi: false, is_unsafe: false, params: pts, ret: r })))
                            }
                            _ => None,
                        }
                    } else {
                        known_pointer()
                    }
                }
                _ => known_pointer(),
            };
            if let Some(ft) = ft {
                self.prog.match_ty(pt, ft, &mut sol);
                if let Some(hs) = &mut arg_sol {
                    self.prog.match_ty(pt, ft, hs);
                }
            }
        }
        let mut deref_args: Vec<(usize, Expr)> = vec![];
        // (an argument `&Box<X>` / `&mut Box<X>` for a `&T`-shaped parameter (regex-syntax's `mem::replace(&mut x.ast,
        // ..)` with `x.ast: Box<Ast>`, `slice::from_ref(sub)` with `sub: &Box<Hir>`, miniz_oxide's `read_u16_le(&dict,
        // ..)` with `dict: Box<[u8; N]>`, #302): as rustc, the parameter is solved from the expected result (a bare `&T`)
        // or from X (`&[u8; N]`), and the argument is then deref-coerced to it)
        {
            let boxed = |t: Option<Ty>| match t {
                Some(Ty::Ref(_, Ty::Box(x))) => Some(*x),
                _ => None,
            };
            let mut by_ret = false;
            for (i, (a, &pt)) in args.iter().zip(&sig0.params[skip.min(sig0.params.len())..]).enumerate() {
                // (the parameter's shape first: most are not a reference to a type parameter or an array)
                if !matches!(pt, Ty::Ref(_, Ty::Param(_) | Ty::Array(..) | Ty::Slice(_))) || !(self.prog.has_param(pt) || matches!(pt, Ty::Ref(_, Ty::Array(..)))) {
                    continue;
                }
                // (a written `&b`: by b's own type, which inference may have recorded as the parameter's)
                let bt = match strip_paren(a) {
                    Expr::Ref(_, e) => match self.peek(e) {
                        Some(Ty::Box(x)) => Some(*x),
                        _ => None,
                    },
                    _ => boxed(self.peek(a)).copied(),
                };
                let (Ty::Ref(m, inner), Some(x)) = (pt, bt) else { continue };
                // (not `&Box<T>` itself; an array's length parameter is no type parameter has_param sees)
                if matches!(inner, Ty::Box(_)) || !(self.prog.has_param(pt) || matches!(inner, Ty::Array(..))) {
                    continue;
                }
                if matches!(inner, Ty::Param(_)) {
                    by_ret = true;
                    continue;
                }
                // (the shape of the box's content: the argument written as its deref, `&*b`, which the parameter
                // then solves from as it does for any reference)
                let mut s2 = sol.clone();
                if !self.prog.match_ty(*inner, x, &mut s2) {
                    continue;
                }
                let unary = |e: Expr| Expr::Unary("*".into(), Box::new(Expr::Paren(Box::new(e))), Default::default());
                let ne = match strip_paren(a) {
                    Expr::Ref(rm, inner_e) => Expr::Ref(*rm, Box::new(unary((**inner_e).clone()))),
                    other => Expr::Ref(m, Box::new(unary(unary(other.clone())))),
                };
                deref_args.push((i, ne));
            }
            // (an argument cast to a pointer of an inferred pointee for a `*mut T` / `*const T` parameter,
            // `slice::from_raw_parts_mut(ptr as *mut _, len)` where a `&mut [MaybeUninit<u8>]` is expected (bytes'
            // UninitSlice): T is the expected result's, as rustc unifies the result first, not the source's pointee)
            for (a, &pt) in args.iter().zip(&sig0.params[skip.min(sig0.params.len())..]) {
                let hole_ptr = matches!(strip_paren(a), Expr::Cast(_, t) if matches!(&**t, crate::parse::Ty::Ptr(_, i) if matches!(**i, crate::parse::Ty::Infer)));
                if hole_ptr && matches!(pt, Ty::Ptr(_, Ty::Param(g)) if sol.get(*g as usize).is_some_and(|x| x.is_none())) {
                    by_ret = true;
                }
            }
            if by_ret {
                if let Some(et) = expected.filter(|&t| !self.prog.has_param(t) && !has_hole(self.prog, t)) {
                    let mut s2 = sol.clone();
                    if self.prog.match_ty(sig0.ret, et, &mut s2) {
                        sol = s2;
                    }
                }
            }
        }
        let mut vals: Vec<(Value, Ty, Sp)> = vec![];
        if let Some((r, rt)) = recv {
            if !self.prog.match_ty(sig0.params[0], rt, &mut sol) {
                // (the receiver's own type over what the inference's expected result guessed for it: an array's
                // `into_iter()` through `G: IntoIterator` is a `Copied<Iter<T>>`, not the `IntoIter<T>` it took
                // (`groups.into_iter().enumerate()`, regex-automata's GroupInfo::new))
                let mut s2 = vec![None; sol.len()];
                if self.prog.match_ty(sig0.params[0], rt, &mut s2) {
                    for (x, y) in sol.iter_mut().zip(s2) {
                        if y.is_some() {
                            *x = y;
                        }
                    }
                }
            }
            vals.push((r, rt, span));
            if sig0.self_ty.is_none() {
                self.trait_args_from_receiver(&sig0, &mut sol);
            }
            if let Some(hs) = &mut arg_sol {
                self.prog.match_ty(sig0.params[0], rt, hs);
                if sig0.self_ty.is_none() {
                    self.trait_args_from_receiver(&sig0, hs);
                }
            }
        }
        // `Iterator` を受ける引数に Vec / &Vec / スライス / 配列を渡したら (IntoIterator 相当) イテレータにする
        // (a prelude fn's only, whose `I: Iterator` stands for std's `I: IntoIterator` (`zip`, `extend`, `entries`): a
        // program's own `fn f<I: Iterator>` given a Vec is rustc's E0277, "`Vec<u8>` is not an iterator")
        let deref_refs: Vec<&Expr> = if deref_args.is_empty() {
            vec![]
        } else {
            let kept: Vec<(usize, &Expr)> = deref_args.into_iter().map(|(i, e)| (i, &*self.keep_expr(e))).collect();
            args.iter().enumerate().map(|(i, a)| kept.iter().find(|k| k.0 == i).map(|k| k.1).unwrap_or(*a)).collect()
        };
        let args: &[&Expr] = if deref_refs.is_empty() { args } else { &deref_refs };
        let prelude_callee = self.prog.item_of.get(id as usize).copied().flatten().is_none_or(|i| i >= self.prog.prelude_from);
        let conv: Vec<Option<Expr>> = args
            .iter()
            .zip(&sig0.params[skip..])
            .map(|(a, &pt)| {
                let Ty::Param(g) = pt else { return None };
                let iter_bound = prelude_callee && sig0.generics.get(g as usize).is_some_and(|gg| gg.1.iter().any(|b| b.starts_with("Iterator")));
                if !iter_bound {
                    return None;
                }
                // (型の記録がない配列リテラル `[(&a, &b)]` も配列として)
                if self.peek(a).is_none() && matches!(strip_paren(a), Expr::Array(_) | Expr::Repeat(..)) {
                    return Some(mcall(paren((*a).clone()), "into_iter", vec![]));
                }
                let t = self.peek(a)?;
                if self.is_iterator_ty(t) {
                    return None;
                }
                let mut base = t;
                while let Ty::Ref(_, i) = base {
                    if base.is_fat() {
                        break;
                    }
                    base = *i;
                }
                // (a value of a type with an IntoIterator impl of the program's (proc-macro2's `debug_list().entries(
                // self.clone())` of a TokenStream): its `into_iter(self)`, as std's `I: IntoIterator` takes it)
                // (or of a reference to one, `impl<'a> IntoIterator for &'a Seq` (regex-syntax's `zip(self)` of a
                // `&Utf8Sequence`): the impl whose self is the reference)
                let (by_ref, st) = match t {
                    Ty::Ref(_, Ty::Struct(sid)) => (true, Some(*sid)),
                    Ty::Struct(sid) => (false, Some(sid)),
                    _ => (false, None),
                };
                if let Some(sid) = st {
                    // (an impl for the reference is indexed as `Seq::__ref_into_iter`)
                    let m = self.prog.self_method(sid, if by_ref { "__ref_into_iter" } else { "into_iter" });
                    let own = m.is_some_and(|f| {
                        let s = &self.prog.sigs[f as usize];
                        s.has_self
                            && (by_ref || !matches!(s.params.first(), Some(Ty::Ref(..))))
                            && self.prog.item_of.get(f as usize).copied().flatten().is_some_and(|i| i < self.prog.prelude_from)
                    });
                    if own {
                        return Some(mcall(paren((*a).clone()), "into_iter", vec![]));
                    }
                }
                let is_vec = matches!(base, Ty::Struct(sid) if self.vec_fields(sid).is_some());
                let is_deque = !matches!(t, Ty::Ref(true, _)) && matches!(base, Ty::Struct(sid) if {
                    let id = self.prog.base_of(sid);
                    self.prog.struct_index.get("VecDeque") == Some(&id)
                        && self.prog.struct_item.get(id as usize).is_some_and(|&item| item >= self.prog.prelude_from)
                });
                // (Option も 0 個か 1 個のイテレータ: `it.chain(Some(x))`)
                let is_opt = matches!(base, Ty::Struct(sid) if self.prog.structs[self.prog.base_of(sid) as usize].name == "Option")
                    && self.prog.index.contains_key("Option::into_iter");
                let seq = is_vec || is_opt || is_deque || matches!(base, Ty::Array(..) | Ty::Ref(_, Ty::Slice(_)));
                if !seq {
                    return None;
                }
                // (a `&mut` one, `zip(dst)` with dst: &mut [u32]: its iter_mut, as IntoIterator for &mut [T] gives)
                let it = if matches!(t, Ty::Ref(true, _)) { "iter_mut" } else { "iter" };
                Some(match (t, strip_paren(a)) {
                    (Ty::Ref(..), Expr::Ref(_, inner)) => mcall(paren((**inner).clone()), it, vec![]),
                    (Ty::Ref(..), _) => mcall(paren((*a).clone()), it, vec![]),
                    _ => mcall(paren((*a).clone()), "into_iter", vec![]),
                })
            })
            .collect();
        let conv_refs: Vec<&Expr> = args.iter().zip(&conv).map(|(a, c)| c.as_ref().unwrap_or(*a)).collect();
        let args: &[&Expr] = &conv_refs;
        // (`f(&[], &[1, 2])` with `fn f<T>(a: &[T], b: &[T])`: an empty array (or `None`) tells nothing of T, so the other
        // arguments' recorded types solve it first)
        let empty_arr = |e: &Expr| match strip_paren(e) {
            Expr::Array(xs) => xs.is_empty(),
            Expr::Ref(_, i) => matches!(strip_paren(i), Expr::Array(xs) if xs.is_empty()),
            // (`None` likewise)
            Expr::Path(None, p) => p.segs.len() == 1 && p.segs[0].name == "None" && p.segs[0].args.is_empty(),
            _ => false,
        };
        // (an empty array argument for a type parameter not known (or a placeholder's): the type expected of the call's
        // result, which inference gave from a bound that picks one impl (`let c = io::Cursor::new([]);` read as a Read
        // is a `Cursor<[u8; 0]>`), or what inference gave the array)
        let open = |this: &Self, x: Option<Ty>| x.is_none_or(|t| matches!(t, Ty::Struct(p) if this.prog.is_placeholder(p)));
        if args.iter().zip(&sig0.params[skip..]).any(|(a, &pt)| empty_arr(a) && self.prog.has_param(pt)) && sol.iter().any(|&x| open(self, x)) {
            let mut fills: Vec<(Ty, Ty)> = expected.filter(|&t| !has_hole(self.prog, t) && !self.prog.has_param(t)).map(|et| (sig0.ret, et)).into_iter().collect();
            for (a, &pt) in args.iter().zip(&sig0.params[skip..]) {
                if empty_arr(a) {
                    if let Some(t) = self.lets.get(&(strip_paren(a) as *const Expr as usize)).copied().filter(|&t| !has_hole(self.prog, t) && !self.prog.has_param(t)) {
                        fills.push((pt, t));
                    }
                }
            }
            for (pat, t) in fills {
                let mut s2: Vec<Option<Ty>> = sol.iter().map(|&x| if open(self, x) { None } else { x }).collect();
                if self.prog.match_ty(pat, t, &mut s2) {
                    for (x, y) in sol.iter_mut().zip(s2) {
                        if open(self, *x) && y.is_some() {
                            *x = y;
                        }
                    }
                }
            }
        }
        if args.iter().zip(&sig0.params[skip..]).any(|(a, &pt)| empty_arr(a) && self.prog.has_param(self.prog.partial_subst(pt, &sol))) {
            // (only the type parameters the empty arguments' types mention, and not from closures: their types are
            // the closures' own)
            let mut wanted = vec![false; sol.len()];
            for (a, &pt) in args.iter().zip(&sig0.params[skip..]) {
                if empty_arr(a) {
                    for (g, w) in wanted.iter_mut().enumerate() {
                        // (pt mentions parameter g when substituting g alone changes it)
                        let mut only = vec![None; sol.len()];
                        only[g] = Some(Ty::Never);
                        *w |= self.prog.partial_subst(pt, &only) != pt;
                    }
                }
            }
            for (a, &pt) in args.iter().zip(&sig0.params[skip..]) {
                if !empty_arr(a) && !matches!(strip_paren(a), Expr::Closure(..)) {
                    if let Some(t) = self.peek(a).filter(|&t| !has_hole(self.prog, t)) {
                        let mut s2 = sol.clone();
                        // (`&[1, 2]` for a `&[T]` parameter: the array coerces to the slice)
                        let t2 = match t {
                            Ty::Ref(m, Ty::Array(e, _)) if matches!(pt, Ty::Ref(_, Ty::Slice(_))) => Ty::Ref(m, intern(Ty::Slice(e))),
                            t => t,
                        };
                        if self.prog.match_ty(pt, t2, &mut s2) {
                            for ((x, y), w) in sol.iter_mut().zip(s2).zip(&wanted) {
                                if x.is_none() && *w {
                                    *x = y;
                                }
                            }
                        }
                    }
                }
            }
        }
        let regular_dyn = |t| matches!(t, Ty::Ref(_, Ty::Dyn(tr)) if crate::ast_summary::parse_fn_bound(tr).is_none());
        // (a box of a trait object whose trait's own arguments are the callee's parameters, `Box<dyn Clam<A>>`, with
        // them marked: its vtable needs them as `&dyn`'s does. One with them only in its bindings (`Box<dyn
        // Iterator<Item = T>>`) is lowered by the names)
        let boxed_dyn = |t| matches!(t, Ty::Box(Ty::Dyn(tr)) if crate::ast_summary::parse_fn_bound(tr).is_none()
            && self.prog.has_param(t) && self.prog.dyn_positional_params(tr));
        // Use independent type information before lowering a trait-object
        // argument, so branches can use the concrete trait object as their
        // common expected type.
        if sol.iter().any(Option::is_none)
            && sig0.params[skip..].iter().any(|&t| regular_dyn(t) && self.prog.has_param(t) || boxed_dyn(t))
        {
            for (a, &pt) in args.iter().zip(&sig0.params[skip..]) {
                if regular_dyn(pt) || boxed_dyn(pt) || empty_arr(a) || is_unsuffixed_int_lit(a) || is_float_lit(a) || matches!(strip_paren(a), Expr::Closure(..)) {
                    continue;
                }
                if let Some(t) = self.peek(a).filter(|&t| !self.prog.has_param(t) && !has_hole(self.prog, t)) {
                    let mut known = sol.clone();
                    if self.prog.match_ty(pt, t, &mut known) {
                        sol = known;
                    }
                }
            }
            let ret_hint = expected.or_else(|| self.peek_ret.and_then(|(callee, t)| (callee == id).then_some(t)));
            if let Some(t) = ret_hint.filter(|&t| !has_hole(self.prog, t) && !self.prog.has_param(t)) {
                let mut known = sol.clone();
                if self.prog.match_ty(sig0.ret, t, &mut known) {
                    sol = known;
                }
            }
        }
        // A result type can determine the element type of an array of unsuffixed
        // literals or the target of an `into()` through a result trait argument.
        if let Ty::Param(result) = sig0.ret
            && !self.prog.impl_targs.is_empty()
            && sig0.generics.get(result as usize).is_some_and(|(_, bounds)| !bounds.is_empty())
            && let Some(solved) = sol.get(result as usize).copied()
            && let Some(want) = expected.or_else(|| self.peek_ret.and_then(|(callee, ty)| (callee == id).then_some(ty))).or(solved)
            && solved.is_none_or(|ty| ty == want)
            && !self.prog.has_param(want) && !has_hole(self.prog, want)
        {
            let mut pending = Vec::new();
            for (arg, &pt) in args.iter().zip(&sig0.params[skip..]) {
                if let Ty::Param(param) = pt
                    && sol.get(param as usize).is_some_and(Option::is_none)
                    && match strip_paren(arg) {
                        Expr::Array(items) => !items.is_empty() && items.iter().all(is_unsuffixed_int_lit),
                        Expr::Repeat(item, _) => is_unsuffixed_int_lit(item),
                        Expr::MethodCall(_, method, generics, args, _) => method == "into" && generics.is_empty() && args.is_empty(),
                        _ => false,
                    }
                {
                    pending.push((param as usize, strip_paren(arg)));
                }
            }
            if !pending.is_empty() {
                let mut inferred = sol.clone();
                inferred[result as usize] = Some(want);
                self.args_from_bounds(&sig0, &mut inferred);
                for (param, argument) in pending {
                    let candidate = if matches!(argument, Expr::MethodCall(..)) {
                        // For a forwarded associated result, its written bound can select
                        // an input even if the instance has additional implementations.
                        let declared = || {
                            let Ty::Assoc(projection) = self.prog.sigs[self.root as usize].ret else { return None };
                            if self.ret != want { return None; }
                            let names: Vec<_> = sig0.generics.iter().map(|(name, _)| name.as_str()).collect();
                            let mut candidates = sig0.generics[result as usize].1.iter().filter_map(|bound| {
                                let (name, arguments) = crate::ast_summary::bound_args(bound)?;
                                let [argument] = arguments.as_slice() else { return None };
                                if self.prog.resolve_g(argument, &names).ok()? != Ty::Param(param as u8) {
                                    return None;
                                }
                                let args = self.projected_bound_args(projection, &name)?;
                                let [target] = args.as_slice() else { return None };
                                Some(*target)
                            });
                            match (candidates.next(), candidates.next()) {
                                (Some(ty), None) => Some(ty),
                                _ => None,
                            }
                        };
                        declared().or(inferred[param])
                    } else {
                        inferred[param].filter(|ty| matches!(ty, Ty::Array(item, _) if item.is_int()))
                    };
                    if let Some(ty) = candidate
                        && !self.prog.has_param(ty) && !has_hole(self.prog, ty)
                    {
                        sol[param] = Some(ty);
                    }
                }
            }
        }
        // (a `&mut` passed where a type parameter goes that another parameter's bound fixes by its one impl
        // (`fn read_event_impl<'i, B>(&mut self, buf: B) where R: XmlSource<'i, B>`, with one impl for
        // `&'b mut Vec<u8>`): rustc selects that impl before it checks the argument, so the argument is coerced to a
        // `&mut` and reborrowed, not moved (quick-xml's read_to_end!))
        if self.bk_on()
            && sig0.generics.iter().any(|(_, bounds)| bounds.iter().any(|b| b.contains('<')))
            && args.iter().zip(&sig0.params[skip..]).any(|(a, &pt)| {
                matches!(pt, Ty::Param(g) if sol.get(g as usize).is_some_and(Option::is_none))
                    && matches!(strip_paren(a), Expr::Path(..) | Expr::Field(..))
                    && matches!(self.peek(a), Some(Ty::Ref(true, _)))
            })
        {
            let mut inferred = sol.clone();
            self.args_from_bounds_in(&sig0, &mut inferred, true);
            // (in a concrete instance of a generic fn, two impls may match the concrete type where the generic body's
            // parameter matches only one (`R = &[u8]`, which is `BufRead` too): one that gives a `&mut` is enough, and
            // the placeholder instance decides as rustc does)
            if self.concrete_generic_inst {
                // (each slot's wanted type: the `&mut` argument passed there, so a candidate is taken only when it
                // gives exactly that type)
                let mut wanted = vec![None; sol.len()];
                for (a, &pt) in args.iter().zip(&sig0.params[skip..]) {
                    if let Ty::Param(g) = pt
                        && let Some(slot) = wanted.get_mut(g as usize)
                        && let Some(t @ Ty::Ref(true, _)) = self.peek(a)
                    {
                        *slot = Some(t);
                    }
                }
                self.mut_ref_args_from_any_bound(&sig0, sol.as_slice(), &wanted, &mut inferred);
            }
            // (only where the argument is that `&mut` type: another impl's argument type is not coerced to it)
            for (a, &pt) in args.iter().zip(&sig0.params[skip..]) {
                if let Ty::Param(g) = pt
                    && sol.get(g as usize).is_some_and(Option::is_none)
                    && let Some(t @ Ty::Ref(true, _)) = inferred.get(g as usize).copied().flatten()
                    && !self.prog.has_param(t) && !has_hole(self.prog, t)
                    && matches!(strip_paren(a), Expr::Path(..) | Expr::Field(..))
                    && self.peek(a) == Some(t)
                {
                    sol[g as usize] = Some(t);
                }
            }
        }
        // (each argument's expected type with a `dyn` type's parameters by their names, where it has them)
        let mut unmarked_exp: Vec<Option<Ty>> = vec![None; args.len()];
        let mut deferred_dyn = Vec::new();
        // An impl for `&T` can take the reference itself as `self`. Method probing lowers this to a call
        // with the receiver as its first argument, which must stay live through the remaining arguments.
        let hold_ref_self = self.bk_on()
            && recv.is_none() && args.len() > 1 && sig0.has_self
            && matches!(sig0.self_ty, Some(Ty::Ref(false, _)))
            && sig0.self_ty == sig0.params.first().copied()
            && match tail_only(strip_paren(args[0])) {
                Expr::Ref(false, _) => true,
                e @ Expr::Path(..) => self.bk_place(e).is_some_and(|(p, _)| p.proj.is_empty()),
                _ => false,
            };
        for (i, (a, &pt)) in args.iter().zip(&sig0.params[skip..]).enumerate() {
            // (a `dyn` type's parameters not known yet: by their names, as written (`Box<dyn Fn(T) -> T>`))
            let given = self.prog.partial_subst(pt, &sol);
            let um = self.prog.dyn_unmarked(given);
            // A regular trait object's vtable needs the concrete trait
            // arguments. Later arguments can still determine them.
            let defer_dyn = um != given && (regular_dyn(um) || boxed_dyn(given));
            if defer_dyn {
                deferred_dyn.push(i + skip);
            } else if um != given {
                unmarked_exp[i] = Some(um);
            }
            let mut exp = Some(um).filter(|&t| !defer_dyn && !self.prog.has_param(t));
            if exp.is_none()
                && let Ty::Ref(mutable, Ty::Param(parameter)) = pt
                && sol.get(*parameter as usize).is_some_and(Option::is_none)
                && let Expr::Ref(_, literal) = strip_paren(a)
                && is_unsuffixed_int_lit(literal)
                && sig0.generics.iter().any(|(_, bounds)| bounds.iter().any(|bound| bound.contains('<')))
            {
                // A trait bound on a known parameter can constrain the borrowed literal's type before integer fallback.
                let mut inferred = sol.clone();
                self.args_from_bounds(&sig0, &mut inferred);
                if let Some(ty) = inferred[*parameter as usize].filter(|ty| ty.is_int()) {
                    sol[*parameter as usize] = Some(ty);
                    exp = Some(Ty::Ref(mutable, intern(ty)));
                }
            }
            if exp.is_none() && let Ty::Param(parameter) = pt
                && let Some(ty) = self.unit_argument_type_from_bounds(a, &sig0, &sol, parameter, result_hint)
            {
                exp = Some(ty);
                sol[parameter as usize] = Some(ty);
            }
            // (an argument for a type parameter not known yet (`fn g<T>(x: T)`): no coercion site, so a `&mut` local
            // passed is moved, not reborrowed (E0382 when it is used after))
            // (also one the trait's declaration takes at a type its path does not fix: `Tr::h(v)`, Cx::trait_open_args)
            let open = open_args != 0 && i + skip < u64::BITS as usize && open_args & (1 << (i + skip)) != 0
                || arg_sol.as_ref().is_some_and(|hs| matches!(pt, Ty::Param(_)) && matches!(self.prog.partial_subst(pt, hs), Ty::Param(_)));
            let to_param = exp.is_none() && matches!(pt, Ty::Param(_)) || open;
            // (but a type parameter the expected result gives, where that is no inference's guess (`let r: &mut u8 =
            // one(v);`): rustc takes the argument's expected type from it, a coercion site, so a `&mut` place there is
            // reborrowed)
            let exp_ref = if to_param && !open && !let_hint && self.bk_on() && matches!(strip_paren(a), Expr::Path(..) | Expr::Field(..)) {
                expected
                    .and_then(|et| {
                        let mut s2 = sol.clone();
                        self.prog.match_ty(sig0.ret, et, &mut s2).then(|| self.prog.partial_subst(pt, &s2))
                    })
                    .and_then(|t| match t {
                        Ty::Ref(m, _) => Some(m),
                        _ => None,
                    })
            } else {
                None
            };
            let to_param = to_param && exp_ref.is_none();
            if exp.is_none()
                && let Ty::Param(param) = pt
                && is_unsuffixed_int_lit(a)
            {
                // A later argument of the same type can constrain the literal without
                // changing the order in which arguments are evaluated.
                let later_type = args[i + 1..].iter().zip(&sig0.params[skip + i + 1..]).find_map(|(arg, &parameter)| {
                    if parameter != pt || is_unsuffixed_int_lit(arg) {
                        return None;
                    }
                    self.peek_syn(strip_paren(arg)).filter(|ty| ty.is_int()).or_else(|| self.peek(arg).filter(|ty| ty.is_int()))
                });
                if let Some(ty) = later_type.or_else(|| self.int_literal_type_from_bounds(&sig0, &sol, param)) {
                    exp = Some(ty);
                    sol[param as usize] = Some(ty);
                }
            }
            // (an integer literal for `T: Foo`: the one integer type that implements every bound, as rustc picks it)
            if exp.is_none() {
                if let (Ty::Param(g), true) = (pt, is_int_lit(a)) {
                    if let Some((_, bounds)) = sig0.generics.get(g as usize) {
                        let traits: Vec<&str> = bounds.iter().map(|b| b.split('<').next().unwrap_or(b).trim()).filter(|b| self.prog.traits.contains_key(*b)).collect();
                        if !traits.is_empty() && !traits.iter().all(|tr| self.prog.implements(Ty::I32, tr)) {
                            let ints = [Ty::U8, Ty::U16, Ty::U32, Ty::U64, Ty::Usize, Ty::I8, Ty::I16, Ty::I64, Ty::Isize, Ty::U128, Ty::I128];
                            let ok: Vec<Ty> = ints.into_iter().filter(|&t| traits.iter().all(|tr| self.prog.implements(t, tr))).collect();
                            if let [t] = ok.as_slice() {
                                exp = Some(*t);
                                sol[g as usize] = Some(*t);
                            }
                        }
                    }
                }
                // (a float literal likewise: f32 when it implements every bound and f64 does not)
                if let (Ty::Param(g), true) = (pt, is_float_lit(a)) {
                    if let Some((_, bounds)) = sig0.generics.get(g as usize) {
                        let traits: Vec<&str> = bounds.iter().map(|b| b.split('<').next().unwrap_or(b).trim()).filter(|b| self.prog.traits.contains_key(*b)).collect();
                        if !traits.is_empty() && !traits.iter().all(|tr| self.prog.implements(Ty::F64, tr)) && traits.iter().all(|tr| self.prog.implements(Ty::F32, tr)) {
                            exp = Some(Ty::F32);
                            sol[g as usize] = Some(Ty::F32);
                        }
                    }
                }
            }
            // (a tuple with integer literals for `T: Tr`, `TcpListener::bind(("127.0.0.1", 0))` with `impl ToSocketAddrs
            // for (&str, u16)`: the literals take the one choice of integer types with which the tuple implements
            // every bound, when it does not with `i32`)
            if exp.is_none() {
                if let (Ty::Param(g), Expr::Tuple(es)) = (pt, strip_paren(a)) {
                    let lits: Vec<usize> = es.iter().enumerate().filter(|(_, e)| is_unsuffixed_int_lit(e)).map(|(j, _)| j).collect();
                    let bounds = sig0.generics.get(g as usize).map(|x| x.1.as_slice()).unwrap_or(&[]);
                    let traits: Vec<&str> = bounds.iter().map(|b| b.split('<').next().unwrap_or(b).trim()).filter(|b| self.prog.traits.contains_key(*b)).collect();
                    if (1..=2).contains(&lits.len()) && !traits.is_empty() && sol[g as usize].is_none() {
                        let base: Option<Vec<Ty>> = es.iter().enumerate().map(|(j, e)| if lits.contains(&j) { Some(Ty::I32) } else { self.peek(e).filter(|&t| !self.prog.has_param(t)) }).collect();
                        if let Some(base) = base {
                            let holds = |tys: Vec<Ty>| {
                                let t = self.prog.instantiate(self.prog.tuple_base(tys.len()), tys).map(Ty::Struct).unwrap_or(Ty::Unit);
                                (t != Ty::Unit && traits.iter().all(|tr| self.prog.implements(t, tr))).then_some(t)
                            };
                            if holds(base.clone()).is_none() {
                                let ints = [Ty::I32, Ty::U8, Ty::U16, Ty::U32, Ty::U64, Ty::Usize, Ty::I8, Ty::I16, Ty::I64, Ty::Isize, Ty::U128, Ty::I128];
                                let mut found = vec![];
                                for &x in &ints {
                                    for &y in if lits.len() == 2 { &ints[..] } else { &ints[..1] } {
                                        let mut tys = base.clone();
                                        tys[lits[0]] = x;
                                        if let Some(&second) = lits.get(1) {
                                            tys[second] = y;
                                        }
                                        found.extend(holds(tys));
                                    }
                                }
                                if let [t] = found.as_slice() {
                                    exp = Some(*t);
                                    sol[g as usize] = Some(*t);
                                }
                            }
                        }
                    }
                }
            }
            // Infer the element type of a literal range from the argument's trait bounds.
            if exp.is_none() && let (Ty::Param(param), Expr::Range(start, end, inclusive)) = (pt, strip_paren(a)) {
                if (start.is_some() || end.is_some())
                    && start.iter().chain(end.iter()).all(|endpoint| is_unsuffixed_int_lit(endpoint))
                    && let Some((_, bounds)) = sig0.generics.get(param as usize)
                    && let [bound] = bounds.as_slice()
                    && self.prog.traits.contains_key(bound)
                    && let Some(base) = self.range_base(start.is_some(), end.is_some(), *inclusive)
                {
                    let satisfies = |element| {
                        let range = Ty::Struct(self.prog.instantiate(base, vec![element]).ok()?);
                        self.prog.implements(range, bound).then_some(range)
                    };
                    if satisfies(Ty::I32).is_none() {
                        let integers = [Ty::U8, Ty::U16, Ty::U32, Ty::U64, Ty::Usize, Ty::I8, Ty::I16, Ty::I64, Ty::Isize, Ty::U128, Ty::I128];
                        let mut candidates = integers.into_iter().filter_map(satisfies);
                        if let (Some(range), None) = (candidates.next(), candidates.next()) {
                            exp = Some(range);
                            sol[param as usize] = Some(range);
                        }
                    }
                }
            }
            // (`[i64; N]` の N がまだ分からなくても、配列のリテラルには要素の型を渡す。長さはリテラルから決まる)
            if exp.is_none() {
                if let Ty::Array(e, n) = self.prog.partial_subst(pt, &sol) {
                    if n >= crate::types::CONST_LEN_BASE && !self.prog.has_param(*e) {
                        if let Expr::Array(al) = strip_paren(a) {
                            exp = Some(Ty::Array(e, al.len() as u32));
                        }
                    }
                }
            }
            // `F: Fn(A) -> B` の引数にクロージャを渡すなら、A / B をクロージャの型の手がかりにする
            let fbt = self.fn_bound_with_text(&sig0, pt);
            // A caller's bound can fix a closure's input even when the
            // selected impl's receiver does not name the type parameter.
            if let Some((inputs, _, _)) = &fbt
                && sig0.impl_trait.is_some()
                && matches!(strip_paren(a), Expr::Closure(..))
                && inputs.iter().any(|&ty| self.prog.has_param(self.prog.partial_subst(ty, &sol)))
            {
                self.impl_args_from_caller_bound(&sig0, &mut sol);
            }
            let fb = fbt.as_ref().map(|x| (x.0.clone(), x.1));
            if exp.is_none() && fb.is_none() && matches!(pt, Ty::Param(_)) && let Some(result) = result_hint
                && let Some(item) = self.fn_item(strip_paren(a)) && self.prog.sigs[item as usize].is_generic()
            {
                exp = self.projected_callable_hint(&sig0, pt, result);
            }
            // Unsafe functions and functions using a foreign ABI do not implement Fn traits.
            if let (Some(x), true) = (&fbt, self.user_code) {
                let mut inner = strip_paren(a);
                while let Expr::Ref(_, value) = inner {
                    inner = strip_paren(value);
                }
                if let Some(f) = self.fn_item(inner)
                    && let signature = &self.prog.sigs[f as usize]
                    && (signature.pointer_is_unsafe() || signature.foreign_abi)
                {
                    let name = self.prog.names[f as usize].rsplit("::").next().unwrap_or("").to_string();
                    let b = x.2.trim().replace(" (", "(").replace("( ", "(").replace(" )", ")").replace("& ", "&");
                    let kind = if signature.is_unsafe { "unsafe fn" }
                        else if signature.target_features.is_some() { "target-feature fn" }
                        else { "extern fn" };
                    return Err(self.at(super::borrowck::pos(a), format!("expected an `{b}` closure, found `{kind}` `{name}` (E0277)")));
                }
            }
            // (a closure made where nothing was expected, passed by name where a bound takes a reference (for any
            // region: `FnOnce(&u32)`): its parameter of one region is not general enough. Not the prelude's bounds,
            // which write no lifetimes)
            if let (Some(x), Expr::Path(None, ap), false) = (&fbt, strip_paren(a), self.hr_lost.is_empty()) {
                let prelude = self.prog.item_of.get(id as usize).copied().flatten().is_none_or(|i| i >= self.prog.prelude_from);
                if !prelude && !x.2.contains('\'') && ap.segs.len() == 1 {
                    if let Some((_, Ty::Struct(csid))) = self.lookup(&ap.segs[0].name) {
                        let base = self.prog.base_of(csid);
                        if let Some((_, refs)) = self.hr_lost.iter().find(|h| h.0 == base) {
                            if refs.iter().any(|&i| matches!(x.0.get(i), Some(Ty::Ref(..)))) {
                                let k = x.2.split('(').next().unwrap_or("FnOnce").trim().to_string();
                                return Err(self.at(super::borrowck::pos(a), format!("implementation of `{k}` is not general enough (the closure's parameter has one lifetime: write its type, `|x: &T|`)")));
                            }
                        }
                    }
                }
            }
            // (a generic fn whose parameter is one of its type parameters, where the bound gives it a type with a
            // region the bound binds (`w(take)` with `fn take<T>(_: T)` and `F: Fn(&u8)`, `w(id)` for `for<'a> Fn(&'a
            // u8) -> &'a u8`): the type parameter is one type, of one region, which the bound's is not)
            if let (Some(x), Expr::Path(None, ap)) = (&fbt, strip_paren(a)) {
                if ap.segs.len() == 1 && (x.2.contains('&') || x.2.contains('\'')) {
                    if let Some(k) = self.generic_fn_hr(id, a, &sig0, x.2, &x.0) {
                        return Err(self.at(super::borrowck::pos(a), format!("implementation of `{k}` is not general enough (the fn's type parameter is one type for one lifetime; the bound's parameter is of every lifetime)")));
                    }
                }
            }
            // (a fn item whose result borrows from a parameter the bound gives for any region (`FnMut(&String) -> T`),
            // where the bound's result is a type parameter: one type for every region, which the fn's is not)
            if let (Some(x), Expr::Path(..)) = (&fbt, strip_paren(a)) {
                if let (Ty::Param(_), Some(fid), false) = (x.1, self.fn_item(a), x.2.contains('\'')) {
                    let user = |i: u32| self.prog.item_of.get(i as usize).copied().flatten().is_some_and(|i| i < self.prog.prelude_from);
                    let fs = &self.prog.sigs[fid as usize];
                    let rf = fs.ret_from;
                    let borrows = |i: usize| rf >> 63 & 1 == 1 && rf >> i & 1 == 1;
                    if user(id) && user(fid) && matches!(fs.ret, Ty::Ref(..)) && (0..x.0.len().min(62)).any(|i| matches!(x.0[i], Ty::Ref(..)) && borrows(i)) {
                        let k = x.2.split('(').next().unwrap_or("FnOnce").trim().to_string();
                        return Err(self.at(super::borrowck::pos(a), format!("implementation of `{k}` is not general enough (the fn's result borrows from its parameter, the bound's result is one type for every lifetime)")));
                    }
                }
            }
            // (a closure there whose result is the future of the program's `async fn` that holds the closure's
            // reference parameter (`foo(|x| bar(x))` with `F: Fn(&u8) -> T`, `async fn bar(_: &u8)`): the future's type
            // has the parameter's region, which T, one type for every region, cannot name (rustc's "lifetime may not
            // live long enough", async-await/issue-74497-lifetime-in-opaque.rs). The future's type, `__AsyncFut<T>`,
            // has no region for the region check to follow)
            if let (Some(x), Expr::Closure(_, inputs, None, body, _)) = (&fbt, strip_paren(a)) {
                if let (Ty::Param(_), false, true) = (x.1, x.2.contains('\''), self.user_code) {
                    if let Some(sp) = self.async_result_holds_param(inputs, body, &x.0) {
                        return Err(self.at(sp, "lifetime may not live long enough (returning this value requires that `'1` must outlive `'2`: the closure's result, an `async fn`'s future, holds its parameter's region, which the bound's result type cannot name)".to_string()));
                    }
                }
            }
            // (a closure passed by name where a bound wants `Fn` / `FnMut`: one that mutates its captures is only `FnMut`,
            // one that moves them out only `FnOnce` (E0525, at the closure). Passed by reference, `&c` is an `Fn..` only
            // where c is an `Fn`, `&mut c` only where c is an `FnMut`. Not where the parameter's type is the reference,
            // `_: &F`: F is the closure's type there)
            let by_ref = match strip_paren(a) {
                Expr::Ref(m, inner) if matches!(strip_paren(inner), Expr::Path(None, _)) => Some((*m, &**inner)),
                _ => None,
            };
            let named: Option<&Expr> = match (strip_paren(a), by_ref) {
                (e @ Expr::Path(None, _), _) => Some(e),
                (_, Some((_, inner))) => Some(inner),
                _ => None,
            };
            let by_ref = by_ref.filter(|_| !matches!(pt, Ty::Ref(..)));
            if let (Some(x), Some(a)) = (&fbt, named) {
                let want = x.2.trim_start();
                let is_fn_bound = ["Fn", "FnMut", "FnOnce"].iter().any(|k| want.strip_prefix(k).is_some_and(|r| r.trim_start().starts_with('(')));
                let kind = |k: &str| match by_ref {
                    Some((false, _)) => k == "Fn" && is_fn_bound,
                    Some((true, _)) => k == "FnMut" && is_fn_bound && !want.starts_with("Fn(") && !want.starts_with("Fn ("),
                    None => want.strip_prefix(k).is_some_and(|r| r.trim_start().starts_with('(')),
                };
                if let Some(t @ Ty::Struct(_)) = self.peek(a) {
                    let has = if self.bk.fnonce.contains(&t) && (kind("Fn") || kind("FnMut")) {
                        Some("FnOnce")
                    } else if self.bk.fnmut.contains(&t) && kind("Fn") {
                        Some("FnMut")
                    } else {
                        None
                    };
                    if let Some(has) = has {
                        let w = if kind("Fn") { "Fn" } else { "FnMut" };
                        let at = self.bk.clo_at.iter().find(|c| c.0 == t).map(|c| c.1).unwrap_or(super::borrowck::pos(a));
                        return Err(self.at(at, format!("expected a closure that implements the `{w}` trait, but this closure only implements `{has}` (E0525)")));
                    }
                }
            }
            // 関数アイテム (`or_insert_with(Vec::new)`) なら、境界を関数ポインタの期待型にして型引数を決める
            if let (Some((bps, bret)), None, Expr::Path(..)) = (&fb, exp, strip_paren(a)) {
                let ft = crate::types::FnTy {
                    foreign_abi: false,
                    is_unsafe: false,
                    params: bps.iter().map(|&t| self.prog.partial_subst(t, &sol)).collect(),
                    ret: self.prog.partial_subst(*bret, &sol),
                };
                // (the return type may be still open (`map(drop)`: B): the parameters decide the instance)
                if !ft.params.iter().any(|&t| self.prog.has_param(t)) {
                    exp = Some(Ty::Fn(crate::types::intern_fn(ft)));
                }
            }
            // (or a bound whose trait has a blanket impl for `F: FnOnce(X) -> T`, syn's `Peek` of `input.peek(Token![#])`
            // with the generic fn `Pound<S: IntoSpans<..>>` passed by name: X decides the fn's type arguments. Its result
            // is the blanket's to solve)
            // (also written as a block of the path alone, `({ syn__token__Pound })`: syn's `Token![#]`)
            // (the parameter's bounds first: most arguments have no such bound, and fn_item looks the path up)
            if fb.is_none() && exp.is_none() && matches!(pt, Ty::Param(_)) && !self.prog.blanket_bounds.is_empty() {
                let a_path = tail_only(strip_paren(a));
                if matches!(a_path, Expr::Path(..)) {
                    if let Some(ps) = self.blanket_fn_params(&sig0, pt) {
                        if self.fn_item(a_path).is_some_and(|f| self.prog.sigs[f as usize].is_generic()) {
                            exp = Some(Ty::Fn(crate::types::intern_fn(crate::types::FnTy { foreign_abi: false, is_unsafe: false, params: ps, ret: Ty::Param(0) })));
                        }
                    }
                }
            }
            if let (Some((bps, bret)), Expr::Closure(..)) = (&fb, strip_paren(a)) {
                let ps: Vec<_> = bps.iter().map(|&t| self.prog.partial_subst(t, &sol)).collect();
                // A speculative result can supply a closure instance before the
                // receiver fixes the bound's argument types. Infer it again if they differ.
                if turbofish.is_none()
                    && let (Ty::Param(parameter), Some(ty @ Ty::Struct(sid))) = (pt, exp)
                    && self.prog.closure_of_struct.contains_key(&self.prog.base_of(sid))
                    && let Some((input, _)) = self.closure_sig(ty)
                    && ps.iter().zip(input).any(|(&want, got)| {
                        !self.prog.has_param(want) && !self.prog.names_placeholder(want, 0) && want != got
                    })
                {
                    exp = None;
                    sol[parameter as usize] = None;
                }
                let r = Some(self.prog.partial_subst(*bret, &sol));
                self.closure_hint = Some((ps, r));
                // (the bound for the closure's region check: not one of the prelude's, which writes no lifetimes
                // (`is_sorted_by_key`'s is `FnMut(&'a T)` in std, not higher-ranked))
                let prelude = self.prog.item_of.get(id as usize).copied().flatten().is_none_or(|i| i >= self.prog.prelude_from);
                // (those of the prelude whose bound is higher-ranked in std as written (`FnMut(&T) -> K`), K one type
                // for every region: `v.sort_by_key(|x| &x.name)` is an error)
                let by_key = prelude && self.prog.names.get(id as usize).is_some_and(|n| ["::sort_by_key", "::sort_unstable_by_key", "::sort_by_cached_key", "::max_by_key", "::min_by_key"].iter().any(|k| n.ends_with(k)));
                let prelude = prelude && !by_key;
                self.closure_bound = None;
                self.closure_prelude = prelude;
                self.closure_fn_only = fbt.as_ref().is_some_and(|x| x.2.trim_start().strip_prefix("Fn").is_some_and(|r| r.trim_start().starts_with('(')));
                if !prelude && self.user_code && self.bk.level >= 2 && regionck::enabled() {
                    if let Some(x) = &fbt {
                        let lts = sig0.regions.as_deref().map(|r| r.lts.clone()).unwrap_or_default();
                        self.closure_bound = Some(Box::new((x.2.to_string(), lts, sig0.generics.iter().map(|g| g.0.clone()).collect())));
                    }
                }
            }
            if fb.is_none() && exp.is_none() && let Expr::Closure(_, inputs, ..) = strip_paren(a) {
                if let Some(Ty::Fn(hint)) = result_hint.and_then(|result| self.projected_callable_hint(&sig0, pt, result)) {
                    // The projection fixes the signature without coercing a capturing closure to a fn pointer.
                    self.closure_hint = Some((hint.params.clone(), Some(hint.ret)));
                } else if let Some(params) = self.trait_closure_inputs(&sig0, pt, &sol, inputs.len()) {
                    self.closure_hint = Some((params, None));
                }
            }
            let ref_self = hold_ref_self && i == 0;
            let pointee = if self.bk_on() {
                let actual = strip_paren(a);
                match if ref_self { tail_only(actual) } else { actual } {
                    Expr::Ref(_, place) => Some(&**place),
                    Expr::RawRef(_, place) if matches!(pt, Ty::Ptr(..)) => Some(&**place),
                    _ => None,
                }
            } else {
                None
            };
            let top_ref = pointee.is_some();
            // (and `&mut x` passed for a type parameter D by value whose name the result does not hold, nor a lifetime
            // D outlives: the new borrow is D's own lifetime, which the result cannot name; what x holds still flows
            // (the `Local` sources below). serde's `T::deserialize(&mut de)` of `fn deserialize<D: Deserializer<'de>>(d:
            // D) -> Result<Self, D::Error>` for a `T` that borrows from the input ('de, held by de), then `de.end()`)
            let param_apart = || !ref_self && matches!(pt, Ty::Param(k) if !self.prog.ret_names_param(id, k));
            let flows = !(top_ref && (matches!(pt, Ty::Ref(..)) || param_apart()) && !self.bk_ret_from(id, i + skip)) || store_args.contains(&(i + skip));
            // (`&mut self` activation or a reference passed as `self` by value needs the original loans at the call)
            let hold = self.bk_on() && (self.bk.hold_args || (ref_self && !top_ref));
            // (a call's result passed for a reference: the loans it holds live until the call too, as a `&x`
            // argument's: `f(x, id(&*x))` conflicts when the first argument's reborrow is taken)
            let ref_result = self.bk_on()
                && !top_ref
                && !hold
                && matches!(strip_paren(a), Expr::Call(..) | Expr::MethodCall(..))
                && matches!((pt, self.prog.partial_subst(pt, &sol)), (Ty::Ref(..), _) | (_, Ty::Ref(..)));
            // (an argument of a type parameter the result does not name, bound by an `Fn..` whose parameters are shared
            // references or values and whose result holds no reference (`eq: impl FnMut(&T) -> bool` of `fn get(&self,
            // ..) -> Option<&T>`): what it borrows cannot reach the result, so it is held until the call only, as hashbrown's
            // `self.map.table.get(hash, |(k, _)| is_match(k))` bound to a local and returned)
            let partition_predicate = i + skip == 1
                && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.prelude_from)
                && self.prog.names[id as usize].rsplit_once("::") == Some(("Iterator", "partition"));
            let apart = self.bk_on() && !ref_result && !store_args.contains(&(i + skip))
                && (partition_predicate || ((if top_ref { matches!(pt, Ty::Ref(..)) && !flows } else { !self.bk_ret_from(id, i + skip) })
                    && ((!top_ref && (self.arg_apart(&sig0, pt, &fb) || self.static_result(&sig0)
                        || self.elided_argument_apart(id, &sig0, i + skip, pt)))
                        // A fully described argument's regions can be independent of the result even with an
                        // explicit borrow, as in `read(&mut events, source)` returning a view of source.
                        || (!ref_self && self.bk_arg_apart(id, i + skip)))));
            // The fallback callable is consumed by these methods. Only loans its
            // result may hold flow into the call result, even for recursive payload types.
            let fallback = self.bk_on() && !top_ref && !ref_result && fb.is_some()
                && !store_args.contains(&(i + skip))
                && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.prelude_from)
                && self.prog.names[id as usize].rsplit_once("::").is_some_and(|(owner, method)| {
                    method == "unwrap_or_else" && matches!(owner, "Option" | "Result" | "__p_Option" | "__p_Result")
                });
            // A concrete result that cannot store the callable keeps any loans
            // from its output, but does not keep a borrow made only to capture a local.
            let callback_output = self.bk_on() && !top_ref && !ref_result
                && fb.is_some() && matches!(strip_paren(a), Expr::Closure(..))
                && !store_args.contains(&(i + skip))
                && !self.bk_ret_from(id, i + skip)
                && sig0.ret_from & crate::types::OPAQUE_FROM == 0
                && matches!(pt, Ty::Param(k) if !names_param(self.prog, sig0.ret, k, 0))
                && borrowck::holds_no_closure(self.prog, self.prog.partial_subst(sig0.ret, &sol));
            // A callback result that consists only of its output cannot carry
            // the context a standard future borrow uses while polling.
            let poll_context = if self.bk_on() && !top_ref && !ref_result && !store_args.contains(&(i + skip))
                && fb.as_ref().is_some_and(|(params, result)| params.is_empty() && matches!(result, Ty::Param(_)) && *result == sig0.ret)
                && !self.bk_ret_from(id, i + skip)
            {
                self.bk_future_poll_captures(strip_paren(a))
            } else {
                None
            };
            let referent = if self.bk_on() && !top_ref && !ref_self && !apart
                && matches!(pt, Ty::Ref(false, pointee) if sig0.regions.is_some() || matches!(pointee, Ty::Param(_)))
                && matches!(strip_paren(a), Expr::Path(None, _))
                && !store_args.contains(&(i + skip))
                && self.bk_ret_skips_argument_region(id, i + skip)
                && let Some((place, Some(Ty::Ref(false, inner)))) = self.bk_place(a)
                && place.proj.is_empty()
            {
                Some((place.local, *inner))
            } else {
                None
            };
            if top_ref || hold || ref_result || apart || fallback || callback_output || poll_context.is_some() || referent.is_some() {
                self.bk_frame();
            }
            // (an overloaded fn by its path, `.map(PathBuf::from)` with `From<&str>` beside `From<String>`: the bound's
            // parameter types, as the earlier arguments solved them, pick it)
            self.fn_value_bound = match (&fb, strip_paren(a)) {
                (Some((bps, result)), Expr::Path(None, path)) => {
                    let ps: Vec<Ty> = bps.iter().map(|&b| self.prog.partial_subst(b, &sol)).collect();
                    if ps.is_empty() && exp.is_none() && ident_of(path).is_none_or(|name| self.lookup(name).is_none()) {
                        let ret = self.prog.partial_subst(*result, &sol);
                        if !self.prog.has_param(ret) && !has_hole(self.prog, ret) {
                            exp = Some(Ty::Fn(crate::types::intern_fn(crate::types::FnTy { foreign_abi: false, is_unsafe: false, params: vec![], ret })));
                        }
                    }
                    (!ps.iter().any(|&t| self.prog.has_param(t))).then_some(ps)
                }
                _ => None,
            };
            // (a type parameter the call's result is coerced to an unsized type at: `NoDrop::new(iter::empty())` where
            // a `NoDrop<dyn IterTrait<'a, T>>` is wanted gives the argument for T that object to be coerced to)
            if let (Some(u), Ty::Param(g), Expr::Call(..)) = (unsize_to, pt, strip_paren(a)) {
                if sol.get(g as usize).is_some_and(|s| s.is_none()) {
                    let mut us = vec![None; sol.len()];
                    if self.prog.match_ty(sig0.ret, u, &mut us) {
                        self.unsize_to = us[g as usize].filter(|t| matches!(t, Ty::Dyn(_)));
                    }
                }
            }
            // (what the argument for a type parameter not known yet is checked against is only what inference found:
            // `g(Box::new(v))` / `g(Some(v))` move a `&mut` place in, as at the parameter itself)
            self.bk.hint_next = to_param;
            if to_param {
                self.bk.hint_ann_next = None;
            }
            let r = self.expr(a, exp);
            self.unsize_to = None;
            self.fn_value_bound = None;
            if apart || fallback || callback_output || poll_context.is_some() {
                let srcs = self.bk_frame_end_quiet();
                // (a consumed callable whose output holds no reference: nothing it borrows reaches the result, not
                // even what a captured Copy reference holds (Bk::confined_as): `Some(*e).ok_or_else(|| e.to_string())?`
                // with `e = &c[0]` returned (cc))
                let output_apart = (fallback || callback_output)
                    && r.as_ref().is_ok_and(|x| self.closure_sig(x.1).is_some_and(|(_, out)| !self.prog.has_param(out) && !self.bk_ty(out).1));
                if !apart && !output_apart {
                    if let Some((_, pin, future)) = poll_context {
                        let pointee = self.bk_pinned_contents(pin, future);
                        self.bk.src(borrowck::Src::Local(pointee));
                    }
                    for &source in &srcs {
                        let excluded = poll_context.is_some_and(|(context, pin, _)| match source {
                            borrowck::Src::Local(local) => local == context || local == pin,
                            borrowck::Src::Loan(loan) => {
                                let local = self.bk.loans[loan as usize].place.local;
                                local == context || local == pin
                            }
                        });
                        if excluded {
                            continue;
                        }
                        if let Some(source) = self.bk_unconfined(source) {
                            self.bk.src(source);
                        }
                    }
                }
                self.bk_call_temp_all(&srcs);
            } else if let Some((local, inner)) = referent {
                let srcs = self.bk_frame_end_quiet();
                self.bk_call_temp_all(&srcs);
                let from = borrowck::Src::Local(local);
                for source in srcs {
                    if source == from {
                        let copied = self.bk_copy_out_of(local, inner);
                        self.bk.src(borrowck::Src::Local(copied));
                    } else {
                        self.bk.src(source);
                    }
                }
            } else if hold && !top_ref {
                let srcs = self.bk_frame_end();
                if r.as_ref().is_ok_and(|x| self.bk_ty(x.1).1) {
                    self.bk_call_temp_all(&srcs);
                }
            }
            if ref_result {
                let independent = self.prog.item_of[id as usize].is_some_and(|item| item < self.prog.prelude_from)
                    && sig0.generics.is_empty()
                    && sig0.ret_from >> 63 != 0
                    && !store_args.contains(&(i + skip))
                    && !self.bk_ret_from(id, i + skip)
                    && matches!(pt, Ty::Ref(_, pointee) if !borrowck::has_refs(self.prog, *pointee, 0));
                // A reference result used only as an argument keeps its loans live through the call.
                // If the callee cannot return that borrow or one held in its referent, end them there.
                let srcs = if independent { self.bk_frame_end_quiet() } else { self.bk_frame_end() };
                self.bk_call_temp(&srcs, true);
            }
            // (also where a type parameter the call already knows is a `&mut` (`v.push(c.raw)` with v: `Vec<&mut T>`),
            // as rustc's coercion to the expected type)
            // (and where a `&` is: a shared reborrow, `pick(x, &b)` is `pick(&*x, &b)`)
            // (without the region check, a result the signature says borrows from the argument holds the reborrow:
            // `let r = pick(x, &b); *x = 1; use(r)` is E0506)
            let reborrow = match (pt, self.prog.partial_subst(pt, &sol)) {
                (Ty::Ref(m, _), _) | (_, Ty::Ref(m, _)) if !open => Some(m),
                _ => exp_ref,
            };
            if let Some(m) = reborrow {
                if let Some(ln) = self.bk_reborrow_arg(a, m, true) {
                    // (also where the parameter is a type parameter the result has: `let r: &mut u8 = one(v);` holds the
                    // reborrow of `*v`, as `one::<&mut u8>(v)` does)
                    let in_ret = matches!(pt, Ty::Param(g) if param_in(self.prog, sig0.ret, g));
                    if !apart && referent.is_none() && !self.rg.on && (in_ret || self.bk_ret_from(id, i + skip)) {
                        self.bk.src(borrowck::Src::Loan(ln));
                    }
                }
            }
            // (a closure written where a bound wants `Fn` / `FnMut`: it is that, so its body moving out what it captures
            // by value (`|| { let s = val; }`) is E0507, at the move. Passed by name, it is E0525 (above))
            // (also `Box::new(|| ..)` where a `Box<dyn Fn()>` is expected: the coercion wants it `Fn`)
            if let (Some(x), true) = (&fbt, self.bk_on()) {
                let want = x.2.to_string();
                self.fn_kind_move_check(a, &want)?;
            }
            // (`take(m::BAR)`: a static moved out by its module's path, E0507; by its name alone, the read of the
            // place checks it. A path is no place expression, so it is read as a value elsewhere too (a method's
            // receiver `m::KEY.with(..)`): only an argument passed by value is surely moved)
            if self.bk_on() && matches!(strip_paren(a), Expr::Path(None, p) if p.segs.len() >= 2) && self.static_of(strip_paren(a)).is_some() {
                if let Ok(t) = r.as_ref().map(|x| x.1) {
                    if !self.bk_ty(t).0 {
                        self.drop_move_check(a)?;
                    }
                }
            }
            if to_param && self.bk_on() && matches!(strip_paren(a), Expr::Path(..) | Expr::Field(..)) && matches!(r.as_ref().map(|x| x.1), Ok(Ty::Ref(true, _))) {
                // (`consume(d.r)` with d's type implementing `Drop`: E0509, as for any field moved out of it)
                self.drop_move_check(a)?;
                self.bk_acc(a, borrowck::Acc::Move);
            }
            if top_ref && !apart {
                // (the loan of an argument `&x` / `&mut x` lasts until the call: `f(&mut x, &x)` conflicts)
                let srcs = self.bk_frame_end_quiet();
                // The borrow used to take a raw pointer's address ends at the call.
                // Loans from references inside its pointee still flow through ptr::read.
                let address_local = pointee.filter(|_| matches!(pt, Ty::Ptr(..))).and_then(|mut place| {
                    if let Some(&loan) = self.bk.loan_of.get(&(place as *const Expr as usize)) {
                        return Some(self.bk.loans[loan as usize].place.local);
                    }
                    // Include loans from an overloaded deref used to find the address.
                    loop {
                        place = match place {
                            Expr::Paren(base) | Expr::Field(base, ..) | Expr::Index(base, ..) => base,
                            Expr::Unary(op, base, _) if op == "*" => base,
                            _ => break self.bk_place(place).map(|(p, _)| p.local),
                        };
                    }
                });
                for &s in &srcs {
                    if matches!(s, borrowck::Src::Loan(loan) if address_local == Some(self.bk.loans[loan as usize].place.local)) {
                        continue;
                    }
                    if flows || matches!(s, borrowck::Src::Local(_)) {
                        self.bk.src(s);
                    }
                }
                // (a `&x` argument also lives until the call: `add(&*a, rewrite(&mut a))` conflicts)
                if hold {
                    self.bk_call_temp_all(&srcs);
                } else {
                    self.bk_call_temp(&srcs, true);
                }
            }
            let (v, mut t) = r?;
            if i == 0 && self.user_code && matches!(t, Ty::Ptr(..)) && v.is_some_and(|v| self.iconst_of(v) == Some(0))
                && self.prog.names[id as usize] == "__core_ptr_replace"
            {
                return Err(self.at(span, "calling this function with a null pointer is undefined behavior".to_string()));
            }
            self.closure_hint = None;
            self.closure_bound = None;
            self.closure_prelude = false;
            self.closure_fn_only = false;
            // (a `Box` of a closure, or a reference to one, where the bound wants more than the closure is: the Box
            // is what its closure is (std's impls), so E0525 as for the closure passed by name.
            // A closure behind nested shared references must also be callable by shared borrow.)
            if let Some(x) = &fbt {
                let (by_ref, mut inner) = match t {
                    Ty::Ref(m, i) if !matches!(pt, Ty::Ref(..)) => (Some(m), *i),
                    _ => (None, t),
                };
                let mut nested_shared = false;
                if by_ref == Some(false) {
                    while let Ty::Ref(false, target) = inner {
                        inner = *target;
                        nested_shared = true;
                    }
                }
                let mut boxed = false;
                while let Ty::Box(i) = inner {
                    inner = *i;
                    boxed = true;
                }
                let want = x.2.trim_start();
                let kind = if boxed || nested_shared { ["FnOnce", "FnMut", "Fn"].into_iter().find(|k| want.strip_prefix(k).is_some_and(|r| r.trim_start().starts_with('('))) } else { None };
                if let (true, Ty::Struct(_), Some(kind)) = (boxed || nested_shared, inner, kind) {
                    // (what the closure must be: behind `&` an `Fn`, behind `&mut` an `FnMut`)
                    let need = match by_ref {
                        Some(false) => "Fn",
                        Some(true) => "FnMut",
                        None => kind,
                    };
                    let has = if self.bk.fnonce.contains(&inner) && need != "FnOnce" {
                        Some("FnOnce")
                    } else if self.bk.fnmut.contains(&inner) && need == "Fn" {
                        Some("FnMut")
                    } else {
                        None
                    };
                    if let Some(has) = has {
                        let at = self.bk.clo_at.iter().find(|c| c.0 == inner).map(|c| c.1).unwrap_or(super::borrowck::pos(a));
                        return Err(self.at(at, format!("expected a closure that implements the `{need}` trait, but this closure only implements `{has}` (E0525)")));
                    }
                }
            }
            if let (Some((_, _, bound)), true) = (&fbt, self.user_code) {
                if !self.rg_callable_accepts_any_borrow(a, t, bound, &sig0.generics) {
                    let kind = bound.split('(').next().unwrap_or("FnOnce").trim();
                    return Err(self.at(super::borrowck::pos(a), format!("implementation of `{kind}` is not general enough (the function must accept the reference for any lifetime)")));
                }
            }
            // (E0631: a fn item passed where the bound's signature takes another kind of reference, as the earlier
            // arguments solved it: `takes_mut` (`&mut isize`) for `F: FnOnce(T)` with T `&isize`
            // (mismatched_types/fn-variance-1.rs). Only the references' shape: an integer literal's type may be
            // settled later)
            if let (Some((bps, _)), true) = (&fb, self.user_code) {
                // (the bound's types only once the argument names a fn item: substituting them for every argument
                // costs the traits KPI)
                let item = self.fn_item(strip_paren(a)).map(|f| (f, bps.iter().map(|&b| self.prog.partial_subst(b, &sol)).collect::<Vec<Ty>>()));
                if let Some((f, bs)) = item.filter(|(_, bs)| !matches!(bs.as_slice(), [t] if self.reflexive_from_value(strip_paren(a), *t))) {
                    let f = if bs.iter().any(|&t| self.prog.has_param(t)) { f } else { self.overload_fitting(f, &bs) };
                    let fs = &self.prog.sigs[f as usize];
                    if !fs.is_generic() && fs.params.len() == bps.len() {
                        fn shape_differs(p: &crate::program::Program, a: Ty, b: Ty) -> bool {
                            match (a, b) {
                                (Ty::Ref(m1, x), Ty::Ref(m2, y)) => m1 != m2 || shape_differs(p, *x, *y),
                                (Ty::Ref(..), t) | (t, Ty::Ref(..)) => !p.has_param(t) && !matches!(t, Ty::Param(_)) && !p.names_placeholder(t, 0),
                                _ => false,
                            }
                        }
                        for (&b, &fp) in bps.iter().zip(&fs.params) {
                            let bb = self.prog.partial_subst(b, &sol);
                            if !self.prog.has_param(bb) && shape_differs(self.prog, bb, fp) {
                                return Err(self.at(super::borrowck::pos(a), format!("type mismatch in function arguments: the function takes `{}` where the bound gives `{}` (E0631)", self.prog.tn(fp), self.prog.tn(bb))));
                            }
                        }
                    }
                }
                // (E0271: a fn named by its path whose result is another type than the bound's, `v.sort_by(myeq)` of
                // a `fn myeq(&P, &P) -> bool` where the bound is `FnMut(&T, &T) -> Ordering`, or `v.sort_by(P::eq)`.
                // Only plain types on both sides: a reference's, a parameter's or `!` may still coerce or be inferred)
                if let (Some((_, bret)), Ty::Fn(ft), Expr::Path(_, fp)) = (&fb, t, strip_paren(a)) {
                    let want = self.prog.partial_subst(*bret, &sol);
                    let plain = |t: Ty| t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char | Ty::Unit)
                        || matches!(t, Ty::Struct(sid) if self.prog.structs[sid as usize].placeholder.is_none()
                            && !self.prog.closure_of_struct.contains_key(&self.prog.base_of(sid)));
                    if want != ft.ret && plain(want) && plain(ft.ret) && !self.prog.has_param(want) && !self.prog.has_param(ft.ret)
                        && let Some(name) = fp.segs.last()
                    {
                        return Err(self.at(super::borrowck::pos(a), format!("expected `{}` to return `{}`, but it returns `{}` (E0271)", name.name, self.prog.tn(want), self.prog.tn(ft.ret))));
                    }
                }
                // (two closure-trait bounds on the parameter whose signatures take other kinds of references (`F:
                // Fn(&char) -> bool + Fn(char) -> bool`): a closure has one signature, so it meets one of them at most
                // (closures/multiple-fn-bounds.rs))
                let is_closure = matches!(strip_paren(a), Expr::Closure(..)) || matches!(t, Ty::Struct(cs) if self.prog.closure_of_struct.contains_key(&self.prog.base_of(cs)));
                // (the bounds' text first: two closure-trait bounds are rare, and parsing each bound of every closure's
                // parameter costs the traits KPI)
                let fn_sugar = |b: &String| {
                    let r = b.trim_start();
                    ["FnOnce", "FnMut", "Fn"].iter().any(|k| r.strip_prefix(k).is_some_and(|x| x.trim_start().starts_with('(')))
                };
                let two = |g: u8| sig0.generics.get(g as usize).is_some_and(|(_, bs)| bs.iter().filter(|b| fn_sugar(b)).nth(1).is_some());
                if let (true, Ty::Param(g)) = (is_closure, match pt { Ty::Ref(_, i) => *i, x => x }) {
                    if !two(g) {
                        // (one closure-trait bound at most: nothing to compare)
                    } else {
                    let names: Vec<&str> = sig0.generics.iter().map(|g| g.0.as_str()).collect();
                    let sigs: Vec<Vec<Ty>> = sig0.generics.get(g as usize).map(|(_, bs)| bs.iter().filter_map(|b| crate::ast_summary::parse_fn_bound(b)).filter_map(|(_, ps, _)| ps.iter().map(|t| self.prog.resolve_bound_g(t, &names, sig0.self_ty).ok()).collect::<Option<Vec<Ty>>>()).collect()).unwrap_or_default();
                    fn shape(p: &crate::program::Program, a: Ty, b: Ty) -> bool {
                        match (a, b) {
                            (Ty::Ref(m1, x), Ty::Ref(m2, y)) => m1 != m2 || shape(p, *x, *y),
                            (Ty::Ref(..), t) | (t, Ty::Ref(..)) => !p.has_param(t),
                            _ => false,
                        }
                    }
                    if let Some(first) = sigs.first() {
                        if sigs[1..].iter().any(|ps| ps.len() != first.len() || ps.iter().zip(first).any(|(&x, &y)| shape(self.prog, x, y))) {
                            return Err(self.at(super::borrowck::pos(a), "type mismatch in closure arguments: the closure has one signature where the parameter's bounds give two (E0631)".to_string()));
                        }
                    }
                    }
                }
                // (a closure made before and passed by name, whose parameter is annotated with another type than the
                // bound gives: `|trader: Trader|` for `impl Fn(&mut Trader)` (suggestions/late-bound-in-borrow-closure-
                // sugg.rs). An annotated parameter is one the closure's generic signature does not leave to its own
                // type parameters)
                if !matches!(strip_paren(a), Expr::Closure(..)) {
                    if let Ty::Struct(cs) = t {
                        let base = self.prog.base_of(cs);
                        if let Some(&cid) = self.prog.closure_of_struct.get(&base) {
                            let (np, nc) = self.prog.closures.get(&cid).map_or((0, 0), |cd| (cd.n_parent, cd.captures.len()));
                            let s0 = &self.prog.sigs[cid as usize];
                            let args = &self.prog.structs[cs as usize].args;
                            if s0.params.len() == bps.len() + 1 {
                                // (and, as for a closure written there, two annotated parameters for one type parameter
                                // of the bound's that it leaves unsolved (`F: FnOnce(A, A)`): of one type)
                                let mut seen: Vec<(Ty, Ty)> = vec![];
                                for (j, &b) in bps.iter().enumerate() {
                                    let gp = s0.params[j + 1];
                                    if matches!(gp, Ty::Param(k) if k as usize >= np + nc) || self.prog.has_param(self.prog.subst(gp, args)) {
                                        continue;
                                    }
                                    let at = self.prog.subst(gp, args);
                                    let bb = self.prog.partial_subst(b, &sol);
                                    if let (Ty::Param(_), false) = (bb, self.prog.names_placeholder(at, 0)) {
                                        match seen.iter().find(|x| x.0 == bb) {
                                            Some(&(_, first)) if first != at => {
                                                return Err(self.at(super::borrowck::pos(a), format!("type mismatch in closure arguments: the closure takes `{}` and `{}` where the bound gives one type (E0631)", self.prog.tn(first), self.prog.tn(at))));
                                            }
                                            Some(_) => {}
                                            None => seen.push((bb, at)),
                                        }
                                        continue;
                                    }
                                    if self.prog.has_param(bb) || self.prog.names_placeholder(bb, 0) || self.prog.names_placeholder(at, 0) || at == bb {
                                        continue;
                                    }
                                    return Err(self.at(super::borrowck::pos(a), format!("type mismatch in closure arguments: the closure takes `{}` where the bound gives `{}` (E0631)", self.prog.tn(at), self.prog.tn(bb))));
                                }
                            }
                        }
                    }
                }
            }
            // クロージャの実際の引数・戻り値の型から境界の型パラメータを解く (`map<U, F: FnOnce(T) -> U>`)
            if let Some((bps, bret)) = &fb {
                let mut ct = t;
                while let Ty::Ref(_, i) = ct {
                    ct = *i;
                }
                if let Some((cps, cret)) = self.closure_sig(ct) {
                    for (&b, &c) in bps.iter().zip(&cps) {
                        self.prog.match_ty(b, c, &mut sol);
                    }
                    self.prog.match_ty(*bret, cret, &mut sol);
                }
            }
            if t == Ty::Never {
                return Ok((None, Ty::Never));
            }
            // ジェネリックな `&[T]` に `&[U; N]` / `&Vec<U>` を渡したら、型を解く前にスライスにする
            let mut v = v;
            if let Ty::Ref(pm, Ty::Slice(_) | Ty::Str) = pt {
                let (slice_value, slice_source) = self.deref_refs(v, t, pt);
                if let (Some(val), Ty::Ref(am, Ty::Struct(sid))) = (slice_value, slice_source)
                    && (am || !pm)
                    && let Some((fat, ft)) = self.deref_to_slice(val, *sid, pm)
                    && matches!(pt, Ty::Ref(_, Ty::Str)) == matches!(ft, Ty::Ref(_, Ty::Str))
                {
                    v = Some(fat);
                    t = ft;
                }
            }
            if let (Ty::Ref(pm, wi @ Ty::Struct(_)), Ty::Ref(am, gi), Some(val)) = (pt, t, v) {
                if am || !pm {
                    if let Some((m, u)) = self.unsize_tail_sol(*wi, *gi, &mut sol) {
                        v = Some(self.make_unsized(val, m, expr_start(a))?);
                        t = Ty::Ref(pm, intern(u));
                    }
                }
            }
            if let (Ty::Ref(pm, Ty::Slice(_)), Ty::Ref(am, Ty::Array(e, n)), Some(val)) = (pt, t, v) {
                if am || !pm {
                    v = Some(self.make_fat(val, *n as i64));
                    t = Ty::Ref(pm, intern(Ty::Slice(e)));
                }
            }
            // 自動 deref 強制: `&&T` を `&T` の引数に渡す
            let want = self.prog.partial_subst(pt, &sol);
            // `m.get("k")` (キーが &str / String の map: std の Borrow 相当): &str を &&str / &String にする
            if let (Ty::Ref(_, wi), Ty::Ref(_, Ty::Str), Some(val)) = (want, t, v) {
                if matches!(wi, Ty::Ref(_, Ty::Str)) {
                    let tmp = self.temp(*wi);
                    self.copy(tmp, val, *wi);
                    v = Some(tmp);
                    t = want;
                } else if let Ty::Struct(ws) = wi {
                    if self.prog.structs[*ws as usize].base.is_none()
                        && self.prog.structs[*ws as usize].name == "String"
                        && self.prog.index.contains_key("String::from")
                    {
                        let (sv, st) = self.string_from_str(val, SP)?;
                        if let Some(sv) = sv {
                            self.own_temp(sv, st);
                            v = Some(sv);
                            t = Ty::Ref(false, intern(st));
                        }
                    } else if self.std_struct_name(*ws) == "__CowStr" {
                        // (a set or map keyed by `Cow<str>` (schemars' `allowed_formats.contains(format)`): std's
                        // `Cow<str>: Borrow<str>`, the text as a `Cow::Borrowed` to look up with, which owns nothing)
                        let text = Ty::Ref(false, intern(Ty::Str));
                        let name = "__CowStr::from";
                        let from = self.prog.index.get(name).into_iter().copied().chain(self.prog.overloads.get(name).into_iter().flatten().copied())
                            .find(|&id| self.prog.sigs[id as usize].params.as_slice() == [text]);
                        if let Some(from) = from
                            && let (Some(cv), ct) = self.call_fn_vals(from, &[(val, text)], SP)?
                        {
                            self.own_temp(cv, ct);
                            v = Some(cv);
                            t = Ty::Ref(false, intern(ct));
                        }
                    }
                }
            }
            // (`m.get(k)` with `k: &[u8]` of a map keyed by `Vec<u8>` (regex-automata, #304): std's `Vec<T>: Borrow<[T]>`,
            // the slice's elements in a Vec to look up with, dropped after the call)
            if let (Ty::Ref(_, Ty::Struct(ws)), Ty::Ref(_, Ty::Slice(se)), Some(val)) = (want, t, v) {
                let base = self.prog.base_of(*ws);
                if self.prog.structs[base as usize].name == "Vec"
                    && self.prog.structs[*ws as usize].args.first() == Some(se)
                    && self.prog.index.contains_key("__exr_slice_to_vec")
                {
                    let (sv, st) = self.call_named("__exr_slice_to_vec", vec![**se], &[(val, t)], SP)?;
                    if let Some(sv) = sv {
                        self.own_temp(sv, st);
                        v = Some(sv);
                        t = Ty::Ref(false, intern(st));
                    }
                }
            }
            // (`m.get(name)` with `name: &str` of a map keyed by `Arc<str>` / `Rc<[T]>` (regex-automata's
            // `name_to_index`): std's `Arc<T>: Borrow<T>`. The `&str` pair is laid out as the Arc's pointer field, and an
            // Rc's eq and hash read only the value: the pair's address is the key's, nothing to drop)
            // (only for the prelude's collections' lookups, which hash and compare the key alone: no other callee may
            // take the pair for an Rc, whose counts it would read)
            let lookup = || {
                let n = self.prog.names[id as usize].as_str();
                let (ty, m) = n.split_once("::").unwrap_or(("", n));
                matches!(ty, "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet")
                    && matches!(m, "get" | "get_mut" | "contains_key" | "contains" | "remove" | "remove_entry" | "get_key_value" | "take")
                    && self.prog.item_of.get(id as usize).copied().flatten().is_none_or(|i| i >= self.prog.prelude_from)
            };
            if let (Ty::Ref(_, Ty::Struct(ws)), Ty::Ref(_, gi @ (Ty::Str | Ty::Slice(_))), Some(_)) = (want, t, v) {
                if self.prog.is_prelude_rc(self.prog.base_of(*ws)) && self.prog.structs[*ws as usize].args.first() == Some(gi) && lookup() {
                    t = want;
                }
            }
            // `set.get(&t)` (要素が `&T` の HashSet / HashMap: std の Borrow 相当): `&T` を `&&T` にする
            if let (Ty::Ref(_, Ty::Ref(wm, wx)), Ty::Ref(tm, tx), Some(val)) = (want, t, v) {
                if **wx == *tx && !tx.is_fat() && !self.prog.has_param(want) && (!*wm || tm) {
                    // A fat reference's value already points to its
                    // two-word representation, so it can be borrowed as is.
                    if !t.is_fat() {
                        let tmp = self.temp(Ty::Ref(*wm, wx));
                        self.b.ins().store(mf(), val, tmp, 0);
                        v = Some(tmp);
                    }
                    t = want;
                }
            }
            // (`&Box<T>` も `&T` に)
            while let (Ty::Ref(_, _), Ty::Ref(m, inner @ (Ty::Ref(..) | Ty::Box(_))), Some(val)) = (want, t, v) {
                if t == want {
                    break;
                }
                // (a parameter of type parameters not known yet, `&Vec<T>` for a `&Box<Vec<u8>>`: a step only where the
                //  argument does not fit as it is and the type it reaches does)
                if self.prog.has_param(want) {
                    let next = match inner {
                        Ty::Box(x) => Ty::Ref(m, x),
                        i => *i,
                    };
                    if !matches!(inner, Ty::Box(_)) || self.prog.match_ty(pt, t, &mut sol.clone()) || !self.prog.match_ty(pt, next, &mut sol.clone()) {
                        break;
                    }
                }
                // fat な参照 (`&str` / `&[T]`) はメモリ上の 16 byte のアドレスが値なのでそのまま
                v = Some(if inner.is_fat() { val } else { self.b.ins().load(PTR, mf(), val, 0) });
                t = match inner {
                    Ty::Box(x) => Ty::Ref(m, x),
                    i => *i,
                };
            }
            if let (Ty::Ref(false, wi), Ty::Ref(true, gi)) = (want, t) {
                if wi == gi {
                    t = want;
                }
            }
            // (`Vec::clone(&self.inner)` with `inner: Rc<Vec<T>>`, proc-macro2's RcVec: a `&Rc<U>` / `&Arc<U>` for a
            // `&P` parameter of type parameters not known yet, which U fits and the Rc does not: the deref coercion
            // reaches U, and P is solved from it. A parameter known already is expr's coercion, to the type expected.
            // A `&` one only: an Rc has no DerefMut)
            if let (Ty::Ref(false, pi), Ty::Ref(_, Ty::Struct(sid)), Some(val)) = (pt, t, v) {
                if self.prog.is_prelude_rc(self.prog.base_of(*sid)) && self.prog.has_param(want) && !self.prog.match_ty(pt, t, &mut sol.clone()) {
                    if let Some(&u) = self.prog.structs[*sid as usize].args.first() {
                        if self.prog.match_ty(*pi, u, &mut sol.clone()) {
                            if let Some(r) = self.deref_coerce_user(val, *sid, u, false, expr_start(a))? {
                                v = Some(r);
                                t = Ty::Ref(false, intern(u));
                            }
                        }
                    }
                } else if self.prog.has_param(want) && self.prog.has_deref(*sid) && !self.prog.match_ty(pt, t, &mut sol.clone()) {
                    // (the same through any type's Deref impl, a user's `W<Vec<u8>>` for `&Vec<T>`, tokio's
                    //  `ManuallyDrop<Arc<T>>` for `&Arc<Self>`: the first target in the chain that P fits)
                    let (mut s0, mut target) = (*sid, None);
                    for _ in 0..4 {
                        let Some(u) = self.deref_target(s0) else { break };
                        if self.prog.match_ty(*pi, u, &mut sol.clone()) {
                            target = Some(u);
                            break;
                        }
                        let Ty::Struct(s2) = u else { break };
                        if !self.prog.has_deref(s2) {
                            break;
                        }
                        s0 = s2;
                    }
                    if let Some(u) = target {
                        if let Some(r) = self.deref_coerce_user(val, *sid, u, false, expr_start(a))? {
                            v = Some(r);
                            t = Ty::Ref(false, intern(u));
                        }
                    }
                }
            }
            // (a value for a deferred trait object, `Box::new(mk(3u8))` for `Box<dyn Clam<A>>`: the parameters its
            // impl of the trait gives (dyn_coerced_args), before the later arguments are lowered with them)
            if !self.prog.match_ty(pt, t, &mut sol) && deferred_dyn.last() == Some(&(i + skip))
                && let (Ty::Ref(_, Ty::Dyn(object)), Ty::Ref(_, x)) | (Ty::Box(Ty::Dyn(object)), Ty::Box(x)) = (self.prog.partial_subst(pt, &sol), t)
                && !matches!(x, Ty::Dyn(_)) && self.prog.has_param(pt)
            {
                self.prog.dyn_coerced_args(object, *x, &mut sol);
            }
            if let Some(hs) = &mut arg_sol {
                self.prog.match_ty(pt, t, hs);
            }
            // (`()` の引数は値を持たない: 渡すときに飛ばす)
            let v = match v {
                Some(v) => v,
                None => self.b.ins().iconst(types::I8, 0),
            };
            // (a block argument's type is its tail's: rustc points there, `f({ String::new() })`)
            vals.push((v, t, value_pos(a)));
        }
        // The moved receiver must still drop in the caller if an argument returns early.
        if let Some(flag) = moved_field {
            self.clear_flag(flag);
        }
        // 引数の型から改めて解く。引数に現れない型パラメータ (クロージャの戻り値など) は sol から
        let mut sol0 = initial_types;
        for (a, b) in sol0.iter_mut().zip(&sol) {
            if a.is_none() {
                *a = *b;
            }
        }
        for i in deferred_dyn {
            let (v, t, sp) = &mut vals[i];
            let want = self.prog.partial_subst(sig0.params[i], &sol0);
            if let (Ty::Ref(from_mut, inner), Ty::Ref(to_mut, Ty::Dyn(tr))) = (*t, want)
                && !inner.is_unsized() && !self.prog.has_param(want) && (from_mut || !to_mut)
            {
                *v = self.to_dyn(*v, *inner, tr, *sp)?;
                *t = want;
            } else if let (Ty::Box(inner), Ty::Box(Ty::Dyn(tr))) = (*t, want)
                && !inner.is_unsized() && !matches!(inner, Ty::Dyn(_)) && !self.prog.has_param(want)
            {
                *v = self.to_dyn(*v, *inner, tr, *sp)?;
                *t = want;
            }
        }
        let arg_tys: Vec<Ty> = vals.iter().map(|v| v.1).collect();
        // (E0277: a type parameter of the program's fn that is not `?Sized` takes a sized type; a placeholder of a
        // caller's `?Sized` parameter may be unsized (`fn f1<X: ?Sized>(x: &X) { f2::<X>(x) }`))
        if let Some(ks) = self.prog.fn_sized_gens.get(&id) {
            for &k in ks {
                if let Some(t) = sol0.get(k).copied().flatten() {
                    if self.prog.maybe_unsized(t) {
                        let n = crate::traits::display_ty(self.prog, t);
                        return Err(self.at(span, format!("the size for values of type `{n}` cannot be known at compilation time {}", crate::traits::SOLVED_NO)));
                    }
                }
            }
        }
        // (the prelude's atomic intrinsics, on an integer, bool, char or pointer of 1, 2, 4 or 8 bytes: one atomic
        // instruction each, not a call. Their bodies are only what a value of another type would do)
        if let Some(op) = self.prog.names[id as usize].strip_prefix("__exr_atomic_") {
            if let Some(r) = self.atomic_intrinsic(op, &vals) {
                return Ok(r);
            }
        }
        // (drop の要らない型の `__exr_drop_in_place::<T>` / `drop(x)` は何もしない: インスタンスも作らない)
        if matches!(self.prog.names[id as usize].as_str(), "__exr_drop_in_place" | "__core_drop") && arg_tys.len() == 1 {
            let t = match arg_tys[0] {
                Ty::Ptr(_, t) if self.prog.names[id as usize] == "__exr_drop_in_place" => Some(*t),
                t if self.prog.names[id as usize] == "__core_drop" => Some(t),
                _ => None,
            };
            if t.is_some_and(|t| !self.prog.has_param(t) && !self.needs_drop(t)) {
                return Ok((None, Ty::Unit));
            }
        }
        // (a turbofish names the pointee: it must be the argument's (`size_of_val::<u8>(s)` with s: &[u8] is E0308))
        let tf_ok = |t: Ty, me: &Self| match turbofish {
            Some(tf) => match tf.first() {
                Some(GArg::Ty(pt)) => me.parse_ty(pt).is_ok_and(|w| w == t),
                _ => true,
            },
            None => true,
        };
        // (`drop_in_place(p)` of a pointer to a struct with an unsized tail: no value of it can be read out, the drop
        // glue drops it in place through the pair)
        if self.prog.names[id as usize] == "__core_drop_in_place" && vals.len() == 1 {
            // (`*mut` only: `drop_in_place(p)` of a `*const` is E0308)
            // (and a `&mut` given where the `*mut` is taken, `ptr::drop_in_place(&mut self[..])` (smallvec's Drop): the
            // same pair)
            if let Ty::Ptr(true, t) | Ty::Ref(true, t) = vals[0].1 {
                // (and of a pointer to a trait object, a slice or a str, an Rc's or an Arc's value: the pair, too)
                if (t.is_dst_struct() || matches!(*t, Ty::Dyn(_) | Ty::Slice(_) | Ty::Str)) && tf_ok(*t, self) {
                    if !self.needs_drop(*t) {
                        return Ok((None, Ty::Unit));
                    }
                    let Some(&g) = self.prog.index.get(crate::prelude::DROP_GLUE) else { return err(span, "internal: no drop glue") };
                    let iid = {
                        let mut ins = self.insts.lock().unwrap();
                        ins.request(self.prog, g, vec![*t]).or_else(|e| err(span, e))?
                    };
                    self.requested.push(iid);
                    let fs = self.insts.lock().unwrap().sig(self.prog, iid).clone();
                    let f = self.fref(iid, &fs);
                    self.call_abi(f, &fs, &[vals[0].0]);
                    return Ok((None, Ty::Unit));
                }
            }
        }
        // (`size_of_val(x)` / `align_of_val(x)` of a pointer to an unsized type: from the pair's second word)
        if matches!(self.prog.names[id as usize].as_str(), "__core_size_of_val" | "__core_align_of_val") && vals.len() == 1 {
            // (a reference only: `size_of_val(p)` of a raw pointer is E0308)
            if let Ty::Ref(_, t) = vals[0].1 {
                if t.is_unsized() && tf_ok(*t, self) {
                    let meta = self.b.ins().load(types::I64, mf(), vals[0].0, 8);
                    let (size, align) = self.unsized_size_align(meta, *t);
                    let v = if self.prog.names[id as usize] == "__core_size_of_val" { size } else { align };
                    return Ok((Some(v), Ty::Usize));
                }
                // (of a sized type known here: its constant, no instance of the fn compiled (an Rc's counts, at its
                // value's alignment, ask it on every access))
                if !t.is_unsized() && !self.prog.has_param(*t) && !has_hole(self.prog, *t) && matches!(t, Ty::Struct(_)) {
                    let (size, align) = self.prog.size_align(*t);
                    let k = if self.prog.names[id as usize] == "__core_size_of_val" { size } else { align };
                    return Ok((Some(self.b.ins().iconst(types::I64, k as i64)), Ty::Usize));
                }
            }
        }
        // (a callee that requires 'static (`fn f<T: 'static>`, `&'static T`): from here on, checked)
        if !self.rg.on && self.rg.eligible && self.inline_depth == 0 && self.prog.sigs[id as usize].regions.as_deref().is_some_and(Self::callee_needs_static) {
            self.rg_late_on();
        }
        // (in a closure's body, whose region check has no placeholders for its function's type parameters: a callee
        // that requires `T: 'static` of the function's T, which none of the function's bounds gives (E0310))
        if self.user_code && self.inline_depth == 0 && self.prog.closures.contains_key(&self.rg.base) {
            if let Some(r) = self.prog.sigs[id as usize].regions.as_deref() {
                for (tp, c) in &r.ty_outlives {
                    if *c != crate::types::R_STATIC {
                        continue;
                    }
                    let Some(g) = sig0.generics.iter().position(|x| x.0 == *tp) else { continue };
                    // (also one in the type argument: `needs_static::<Option<T>>()`)
                    if let Some(s) = sol0.get(g).copied().flatten().and_then(|t| self.non_static_placeholder(t, 0)) {
                        let n = self.prog.structs[s as usize].name.trim_end_matches('#').to_string();
                        return Err(self.at(if span.line == 0 { rg_sp } else { span }, format!("the parameter type `{n}` may not live long enough (it must outlive `'static`) (E0310)")));
                    }
                }
            }
        }
        let sol_rg = if self.rg_on() { Some(sol0.clone()) } else { None };
        // A suffix can fix a type argument just as a turbofish does. Only
        // use exact matching when the literals supply every type argument.
        let explicit = turbofish.is_some_and(|t| t.iter().any(|a| matches!(a, GArg::Ty(_))))
            || self.user_code && skip == 0 && sig0.generics.len() == args.len()
                && sig0.generics.iter().any(|(_, bounds)| !bounds.is_empty())
                && arg_tys.iter().any(|ty| matches!(ty, Ty::I32 | Ty::F64))
                && sig0.params.iter().zip(args).zip(&arg_tys).enumerate().all(|(i, ((&parameter, argument), &ty))| {
                    let literal = match strip_paren(argument) {
                        Expr::Unary(op, operand, _) if op == "-" => strip_paren(operand),
                        expression => expression,
                    };
                    parameter == Ty::Param(i as u8) && (ty.is_int() || ty.is_float())
                        && matches!(literal, Expr::Lit(..)) && self.own_ty(literal) == Some(ty)
                });
        let prev = crate::traits::EXPLICIT_ARGS.with(|e| e.replace(explicit));
        // (its type parameters the arguments left: from the trait object the result is coerced to, by an impl whose
        // associated type is what the object binds (`iter::empty()` as a `dyn Iterator<Item = &'a T>`: `impl<T>
        // Iterator for Empty<T> { type Item = T; }` gives `T = &'a T`))
        let mut sol0 = sol0;
        if let (Some(Ty::Dyn(d)), true) = (unsize_to, sol0.iter().any(|s| s.is_none())) {
            self.sol_from_dyn_bindings(d, sig0.ret, &mut sol0);
        }
        let r = self.resolve_call_with_exprs(id, &arg_tys, sol0, expected, span, Some((args, skip, decided)));
        crate::traits::EXPLICIT_ARGS.with(|e| e.set(prev));
        let (mut target, sig) = r?;
        if let Some(alias) = alias_owner {
            self.check_alias_self(&sig, alias, if span.line == 0 { rg_sp } else { span })?;
        }
        let name = self.prog.names[id as usize].as_str();
        if self.user_code && matches!(name, "Iterator::collect" | "Iterator::sum" | "Iterator::product")
            && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.prelude_from)
            && let Some(item) = arg_tys.first().and_then(|&iter| self.prog.assoc_of(iter, "Item"))
        {
            let at = if span.line == 0 { rg_sp } else { span };
            if name == "Iterator::collect" {
                self.check_collect_item(sig.ret, item, at)?;
            } else if ((sig.ret.is_int() || sig.ret.is_float()) && scalar_iterator_item(item)
                && item != sig.ret && !matches!(item, Ty::Ref(false, ty) if *ty == sig.ret))
                || self.sum_of_numbers_into_other(name, sig.ret, item)
            {
                // (rustc's words for Sum and Product)
                let (s, it) = (self.prog.tn(sig.ret), self.prog.tn(item));
                return err(at, if name == "Iterator::sum" {
                    format!("a value of type `{s}` cannot be made by summing an iterator over elements of type `{it}` (E0277)")
                } else {
                    format!("a value of type `{s}` cannot be made by multiplying all elements of type `{it}` from an iterator (E0277)")
                });
            }
        }
        if once {
            target = self.insts.lock().unwrap().request_once(self.prog, target);
            self.requested.push(target);
        }
        // (a closure given as a value: by its type, now evaluated (vals holds the receiver or the builder first))
        if self.spawns(id) && self.user_code {
            let (ai, vi) = match (self.prog.names[id as usize] == "__core_spawn", recv.is_some()) {
                (true, _) => (0, 0),
                (false, true) => (0, 1),
                (false, false) => (1, 1),
            };
            if let (Some(c), Some(v)) = (args.get(ai), vals.get(vi)) {
                if !matches!(strip_paren(c), Expr::Closure(..)) {
                    self.check_spawn_value(c, v.1)?;
                }
            }
        }
        // (an `async` block for a type parameter bounded by 'static: check_static_async_block. Gated on the bound, which
        // few callees write)
        if self.user_code && (!self.bk.cap_loans.is_empty() || self.rg.on)
            && (sig0.regions.as_deref().is_some_and(|r| r.ty_outlives.iter().any(|x| x.1 == crate::types::R_STATIC)) || sig0.generics.iter().any(|(_, bs)| bs.iter().any(|b| b.trim() == "'static")))
        {
            self.check_static_async_block(&sig0, args, skip, if span.line == 0 { rg_sp } else { span })?;
        }
        // (spawn's T goes to the thread that joins: it must be Send, as std's `T: Send`. Builder::spawn's comes in a
        // Result)
        if self.spawns(id) && self.user_code {
            let mut ret = sig.ret;
            if let Ty::Struct(s) = ret {
                if self.prog.structs[self.prog.base_of(s) as usize].name == "Result" {
                    ret = self.prog.structs[s as usize].args.first().copied().unwrap_or(ret);
                }
            }
            if let Ty::Struct(s) = ret {
                if let Some(&t) = self.prog.structs[s as usize].args.first() {
                    if not_send(self.prog, t) {
                        return Err(self.at(span, format!("`{}` cannot be sent between threads safely", self.prog.tn(t))));
                    }
                }
            }
        }
        if let Some(sol) = sol_rg {
            self.rg_call(id, &sol, turbofish, args, &sig.params, sig.ret, rg_recv, skip == 1, if span.line == 0 { rg_sp } else { span });
        }
        if self.prog.names[id as usize] == "__core_transmute" && sig.params.len() == 1 {
            let from = sig.params[0];
            self.check_transmute(from, sig.ret, span)?;
            if !self.prog.const_transmute_lints.is_empty() && self.user_code
                && (self.const_fn || self.const_initializer) && matches!(from, Ty::Ptr(..)) && sig.ret.is_int()
            {
                let at = if span.line == 0 { rg_sp } else { span };
                let (line, column) = self.origin.diagnostic_pos(at);
                if self.prog.denies_const_transmute_at((line, column.saturating_sub(1))) {
                    return err(at, "pointers cannot be transmuted to integers during const eval");
                }
            }
        }
        // (`size_of_val(s)` / `align_of_val(s)` of a slice or str: the length times the element's size, the element's
        //  alignment; the prelude's `size_of::<T>()` has no length)
        if matches!(self.prog.names[id as usize].as_str(), "__core_size_of_val" | "__core_align_of_val") && vals.len() == 1 {
            let el = match sig.params[0] {
                Ty::Ref(_, Ty::Slice(e)) => Some(**e),
                Ty::Ref(_, Ty::Str) => Some(Ty::U8),
                _ => None,
            };
            if let Some(e) = el {
                let (es, ea) = self.prog.size_align(e);
                if self.prog.names[id as usize] == "__core_align_of_val" {
                    return Ok((Some(self.b.ins().iconst(types::I64, ea as i64)), Ty::Usize));
                }
                let fat = vals[0].0;
                let n = self.b.ins().load(types::I64, mf(), fat, 8);
                let k = self.b.ins().iconst(types::I64, es as i64);
                return Ok((Some(self.b.ins().imul(n, k)), Ty::Usize));
            }
        }
        let mut cv = vec![];
        let sret = if is_sret(&sig) {
            let a = match hint {
                Some(d) if sig.ret == self.ret => d,
                _ => self.temp_fresh(sig.ret),
            };
            cv.push(a);
            Some(a)
        } else {
            None
        };
        let has_dyn_lifetimes = sig0.regions.as_deref().is_some_and(|r| !r.lts.is_empty());
        let mut dyn_bindings = Vec::new();
        for (k, ((v, t, sp), &pt)) in vals.into_iter().zip(&sig.params).enumerate() {
            // (a value coerced to a `dyn` type with the names of the parameters not known then (dyn_unmarked): the
            // instance's type, as the parameters only name the trait's arguments)
            let coerced = || k.checked_sub(skip).and_then(|i| unmarked_exp.get(i).copied().flatten()) == Some(t) || sig0.params.get(k).is_some_and(|&g| self.prog.has_param(g) && self.prog.dyn_unmarked(g) == t);
            let t = if t != pt && coerced() { pt } else { t };
            let (v, t) = if matches!(pt, Ty::Ref(false, Ty::Str)) {
                let (v2, t2) = self.deref_coerce(Some(v), t, pt);
                (v2.unwrap_or(v), t2)
            } else {
                (v, t)
            };
            // 参照の参照を参照に (deref の強制変換: `t.starts_with(k)` で k: &&str)
            let (v, t) = match (t, pt) {
                (Ty::Ref(_, a), Ty::Ref(_, pi)) if matches!(*a, Ty::Ref(_, i) if *i == *pi) => {
                    if pt.is_fat() {
                        // (&&str は fat pointer の組を指すアドレス: それがそのまま &str の値)
                        (v, pt)
                    } else {
                        (self.b.ins().load(PTR, mf(), v, 0), pt)
                    }
                }
                // A reference and raw pointer to the same pointee have the same representation.
                // This also covers a thin pointer to a stored fat reference.
                (Ty::Ref(m1, a), Ty::Ptr(m2, b)) if a == b && (m1 || !m2) => (v, pt),
                // (a `&mut [T]` for a generic `&T`, `size_of_val(iv_dst)`: the same value, thin or fat)
                (Ty::Ref(true, a), Ty::Ref(false, b)) if a == b => (v, pt),
                // (a `*mut T` for a `*const T` parameter, `ptr::copy(p.add(1), p, n)` with p: *mut u8: the same
                // pointer)
                (Ty::Ptr(true, a), Ty::Ptr(false, b)) if a == b => (v, pt),
                _ => (v, t),
            };
            // (a trait object type that names the callee's own lifetimes (`fn g<'a>(x: &dyn Bar<'a>)`): a value of
            // the same type but in them (`&dyn Bar<'b>`) is of the call's instance of it)
            let t = if has_dyn_lifetimes && self.callee_dyn_instance(id, t, pt, &mut dyn_bindings, sp, args, k, skip) { pt } else { t };
            // (a trait object's lifetime arguments the parameter leaves out or writes `'_` (`fn v0(p: &mut dyn P)`
            // with `trait P<'a>`, ttf-parser's colr.rs): fresh lifetimes of the call, any argument's)
            let t = if t != pt && super::elided_dyn_lifetimes_fit(self.prog, pt, t) { pt } else { t };
            // (a value given for a trait object whose trait's arguments are the callee's parameters, which the value's
            // impl decided (dyn_coerced_args, `a(&S(1u8))` with `fn a<T>(x: &dyn Foo<T>)`): coerced here, as the
            // argument was lowered before they were known)
            let (v, t) = match (t, pt) {
                (Ty::Ref(_, x), Ty::Ref(_, Ty::Dyn(tr))) | (Ty::Box(x), Ty::Box(Ty::Dyn(tr))) if t != pt
                    && !matches!((t, pt), (Ty::Ref(false, _), Ty::Ref(true, _)))
                    && !matches!(x, Ty::Dyn(_)) && !x.is_unsized()
                    && sig0.params.get(k).is_some_and(|&g| matches!(g, Ty::Ref(_, Ty::Dyn(_)) | Ty::Box(Ty::Dyn(_))) && self.prog.has_param(g)) =>
                {
                    (self.to_dyn(v, *x, tr.as_str(), sp)?, pt)
                }
                _ => (v, t),
            };
            self.same(sp, t, pt)?;
            self.push_arg(&mut cv, v, pt);
        }
        for a in va_args {
            let sp = value_pos(a);
            if matches!(strip_paren(a), Expr::Path(..)) && self.fn_item(strip_paren(a)).is_some() {
                return Err(self.at(sp, "can't pass a function item to a variadic function (E0617)".to_string()));
            }
            // (the loan of a `&x` / `&mut x` lasts until the call, as a named argument's: `f(0, &mut x, &mut x)`
            // conflicts. The result borrows from none of them)
            let top_ref = self.bk_on() && matches!(strip_paren(a), Expr::Ref(..));
            if top_ref {
                self.bk_frame();
            }
            let r = self.expr(a, None);
            if top_ref {
                let srcs = self.bk_frame_end_quiet();
                for &s in &srcs {
                    if matches!(s, borrowck::Src::Local(_)) {
                        self.bk.src(s);
                    }
                }
                self.bk_call_temp(&srcs, true);
            }
            let (v, t) = r?;
            let Some(v) = v else { return Ok(self.dead()) };
            // (C's default promotions are rustc's to ask for: a value C would promote is E0617)
            if matches!(t, Ty::F32 | Ty::Bool | Ty::I8 | Ty::I16 | Ty::U8 | Ty::U16) || t.is_agg() || t.is_fat() {
                let shown = crate::traits::display_ty(self.prog, t);
                return Err(self.at(sp, format!("can't pass `{shown}` to variadic function (E0617)")));
            }
            self.push_arg(&mut cv, v, t);
        }
        // A call after an unconditional divergence has no terminator to const-check.
        if self.user_code && (self.const_fn || self.const_initializer) && !self.dead_stmt
            && !sig0.is_const && sig0.impl_trait.is_none() && sig0.trait_of.is_none()
            && self.prog.item_of.get(id as usize).copied().flatten().is_some_and(|i| i < self.prog.prelude_from)
        {
            return self.non_const_call(id, &sig0, span);
        }
        let result = if dyn_bindings.is_empty() { sig.ret } else { super::dyn_call_result(self.prog, sig.ret, &dyn_bindings) };
        // (a foreign fn that takes or returns a struct by value: the C calling convention)
        if sig.is_extern && (sig.ret.is_agg() || sig.params.iter().any(|p| p.is_agg())) {
            return self.c_call(CCall::Symbol(target), &sig, cv, sret, span).map(|(v, _)| (v, result));
        }
        // (-O: 小さい prelude の関数は呼ばずに本体を展開する)
        if let Some(r) = self.try_inline(target, &sig, &cv)? {
            if let Some(a) = sret {
                return Ok((Some(a), result));
            }
            return Ok((r, result));
        }
        // (the location of the method call that reaches target, written before the receiver and the arguments
        // were evaluated, may have been overwritten by a call among them)
        // (a user `#[track_caller]` fn: where it is called from, or where the `#[track_caller]` fn making the call was;
        // and the formatted panic of a `#[track_caller]` fn (assert_eq!), which reads it)
        let custom_tc = self.custom_panic_caller_helper().is_some();
        let tc = self.prog.track_caller.contains(&id) && (self.prog.panic_handler.is_none() || custom_tc);
        let at = match self.caller_locs.last() {
            Some((m, at, tc_only)) if (tc || !tc_only)
                && self.prog.names.get(id as usize).is_some_and(|n| {
                    n.rsplit("::").next().map(|s| s.split('#').next()) == Some(Some(m.as_str()))
                        || tc && n == m
                }) => {
                Some(*at)
            }
            _ => None,
        };
        let loc_of = |cx: &mut Self, at: Sp| {
            let (l, c) = cx.loc(at);
            ((l as i64) << 16) | c as i64
        };
        let mut previous = None;
        if tc && custom_tc {
            let pos = match at {
                Some(super::CallAt::Pos(pos)) => pos,
                _ => span,
            };
            let location = self.panic_location(pos).unwrap_or_else(|| self.b.ins().iconst(PTR, 0));
            previous = self.swap_custom_panic_caller(location);
        } else if tc {
            let loc = match at {
                Some(super::CallAt::Loc(l)) => l,
                Some(super::CallAt::Pos(p)) => loc_of(self, p),
                // (CallerIn: store_tc_caller stores caller_in)
                Some(super::CallAt::CallerIn) | None => loc_of(self, span),
            };
            self.store_tc_caller(loc);
        } else if let Some(at) = at {
            let loc = match at {
                super::CallAt::CallerIn => None,
                super::CallAt::Loc(l) => Some(l),
                super::CallAt::Pos(p) => Some(loc_of(self, p)),
            };
            match (loc, self.prog.const_index.get("__EXR_CALLER")) {
                (None, _) => self.restore_caller(),
                (Some(loc), Some(&ci)) => {
                    let v = self.b.ins().iconst(types::I64, loc);
                    let a = self.static_sym(ci);
                    self.b.ins().store(mf(), v, a, 0);
                }
                _ => {}
            }
        } else if self.caller_in.is_some() && self.prog.names.get(id as usize).is_some_and(|n| n == "__exr_panic_fmt") {
            self.restore_caller();
        }
        let f = self.fref(target, &sig);
        let call = self.call_abi(f, &sig, &cv);
        if sig.ret == Ty::Never {
            self.b.ins().trap(TrapCode::unwrap_user(1));
            return Ok(self.dead());
        }
        if let Some(location) = previous {
            self.swap_custom_panic_caller(location);
        }
        if let Some(a) = sret {
            return Ok((Some(a), result));
        }
        let r = self.b.inst_results(call).first().copied();
        Ok((r, result))
    }

    #[cold]
    #[inline(never)]
    fn non_const_call(&self, id: u32, sig: &FnSig, span: Sp) -> R<V> {
        let callee = if self.prog.closures.contains_key(&id) {
            "closure".to_string()
        } else {
            let name = self.prog.names[id as usize].rsplit("::").next().unwrap_or("").split('#').next().unwrap_or("");
            match sig.self_ty {
                Some(ty) => {
                    let kind = if sig.has_self { "method" } else { "associated function" };
                    format!("{kind} `{}::{name}`", self.prog.tn(ty))
                }
                None => format!("function `{name}`"),
            }
        };
        let context = if self.const_initializer { "constants" } else { "constant functions" };
        err(span, format!("cannot call non-const {callee} in {context} (E0015)"))
    }

    /// The scalars at the leaves of a C struct: (offset, float, size). None: a type C cannot take by value (an enum ..)
    fn c_leaves(&self, t: Ty, off: u32, out: &mut Vec<(u32, bool, u32)>) -> Option<()> {
        match t {
            Ty::Struct(sid) => {
                let sd = &self.prog.structs[sid as usize];
                if sd.nullable_fn_pointer {
                    out.push((off, false, sd.size));
                    return Some(());
                }
                if sd.is_enum {
                    return None;
                }
                for &(_, ft, fo) in &sd.fields {
                    self.c_leaves(ft, off + fo, out)?;
                }
            }
            Ty::Array(e, n) => {
                let (es, _) = self.prog.size_align(*e);
                for i in 0..n {
                    self.c_leaves(*e, off + i * es, out)?;
                }
            }
            t if t.is_fat() => return None,
            t => {
                let ct = clif_ty(t)?;
                if ct == types::I128 {
                    return None;
                }
                out.push((off, t.is_float(), self.prog.size_align(t).0));
            }
        }
        Some(())
    }

    /// System V x86-64: how a struct of at most 16 bytes goes in registers (one scalar per eightbyte: SSE when every
    /// scalar in it is a float, else INTEGER). None: in memory (larger, or not C-shaped). On AArch64, AAPCS64's
    /// (c_classes_a64)
    fn c_classes(&self, t: Ty) -> Option<Vec<Type>> {
        let (size, _) = self.prog.size_align(t);
        if self.prog.target.is_aarch64() {
            return self.c_classes_a64(t, size);
        }
        if size > 16 {
            return None;
        }
        let mut leaves = vec![];
        self.c_leaves(t, 0, &mut leaves)?;
        Some(
            (0..size.div_ceil(8))
                .map(|k| {
                    let lv: Vec<_> = leaves.iter().filter(|l| l.0 / 8 == k).collect();
                    if !lv.is_empty() && lv.iter().all(|l| l.1) {
                        if lv.len() == 1 && lv[0].2 == 4 { types::F32 } else { types::F64 }
                    } else {
                        types::I64
                    }
                })
                .collect(),
        )
    }

    /// AAPCS64: a homogeneous floating-point aggregate (one to four floats of one type) goes in that many FP
    /// registers, one member each; another struct of at most 16 bytes in one or two general registers, whatever its
    /// members are. None: in memory (larger: passed by a pointer to a copy, returned through x8, which c_call does
    /// not do)
    fn c_classes_a64(&self, t: Ty, size: u32) -> Option<Vec<Type>> {
        let mut leaves = vec![];
        self.c_leaves(t, 0, &mut leaves)?;
        // (a union's members share an address: one float there is one member of an HFA)
        leaves.sort_by_key(|l| l.0);
        leaves.dedup();
        let width = leaves.first().map_or(0, |l| l.2);
        let hfa = (1..=4).contains(&leaves.len())
            && leaves.iter().enumerate().all(|(k, l)| l.1 && l.2 == width && l.0 == k as u32 * width)
            && size == width * leaves.len() as u32;
        if hfa {
            return Some(vec![if width == 4 { types::F32 } else { types::F64 }; leaves.len()]);
        }
        if size > 16 {
            return None;
        }
        Some(vec![types::I64; size.div_ceil(8) as usize])
    }

    /// Where the k-th register of a struct's c_classes is in it: its eightbyte, or an AAPCS64 HFA's k-th float
    fn c_class_off(&self, k: usize, ct: Type) -> i32 {
        if self.prog.target.is_aarch64() && ct == types::F32 { 4 * k as i32 } else { 8 * k as i32 }
    }

    /// A fieldless enum with an explicit integer representation has that integer's C ABI.
    fn c_enum_tag(&self, ty: Ty) -> Option<Type> {
        let Ty::Struct(id) = ty else { return None };
        let sd = &self.prog.structs[id as usize];
        let base = &self.prog.structs[self.prog.base_of(id) as usize];
        if !sd.is_enum || !self.prog.reprs.contains_key(&base.name) || sd.variants.is_empty()
            || sd.variants.iter().any(|variant| !variant.fields.is_empty())
            || self.prog.size_align(sd.tag) != (sd.size, sd.align)
        {
            return None;
        }
        clif_ty(sd.tag)
    }

    /// Lowers aggregate values at a foreign call. Rust fat pointers use a pair of scalar registers and zero-sized
    /// values are ignored. C aggregates use the target's aggregate classification and may return through sret.
    pub(crate) fn c_call(&mut self, target: CCall, sig: &FnSig, cv: Vec<Value>, sret: Option<Value>, span: Sp) -> R<V> {
        let mut it = cv.into_iter();
        let mut args = vec![];
        let imported_c = matches!(target, CCall::Symbol(_)) && !sig.extern_rust;
        let ret_regs = match sret {
            Some(_) => {
                let p = it.next().unwrap();
                let classes = if imported_c && let Some(tag) = self.c_enum_tag(sig.ret) {
                    Some(vec![tag])
                } else if sig.extern_rust && sig.ret.is_fat() {
                    Some(vec![PTR, PTR])
                } else if sig.extern_rust && self.prog.size_align(sig.ret).0 == 0 {
                    Some(vec![])
                } else {
                    self.c_classes(sig.ret)
                };
                match classes {
                    Some(c) => Some(c),
                    // (AAPCS64 passes the result's address in x8, not as the first argument)
                    None if self.prog.target.is_aarch64() => {
                        return err(span, "returning a struct of more than 16 bytes from an extern fn is not supported on aarch64");
                    }
                    None => {
                        args.push(p);
                        None
                    }
                }
            }
            None => None,
        };
        // (the registers' bytes: 16, or 32 for AAPCS64's HFA of four doubles)
        let pair = Ty::Array(intern(Ty::U64), if self.prog.target.is_aarch64() { 4 } else { 2 });
        // (the argument registers taken so far, general and FP: a struct goes whole in registers or whole on the
        // stack, which the struct's scalars, each a Cranelift argument, would not do)
        let (gprs, fprs) = if self.prog.target.is_aarch64() { (8, 8) } else { (6, 8) };
        let (mut ngrn, mut nsrn) = (args.len(), 0);
        for &pt in &sig.params {
            if !pt.is_agg() && clif_ty(pt).is_none() {
                continue;
            }
            let v = it.next().unwrap();
            let tag = if imported_c { self.c_enum_tag(pt) } else { None };
            if !pt.is_agg() || tag.is_some() {
                let v = if let Some(tag) = tag { self.b.ins().load(tag, mf(), v, 0) } else { v };
                match tag.or_else(|| clif_ty(pt)) {
                    Some(t) if t.is_float() => nsrn += 1,
                    // (AAPCS64 starts an i128 at an even register)
                    Some(types::I128) => ngrn = if self.prog.target.is_aarch64() { ngrn.next_multiple_of(2) } else { ngrn } + 2,
                    _ => ngrn += 1,
                }
                args.push(v);
                continue;
            }
            if sig.extern_rust && pt.is_fat() {
                args.push(self.b.ins().load(PTR, mf(), v, 0));
                args.push(self.b.ins().load(PTR, mf(), v, 8));
                ngrn += 2;
                continue;
            }
            if sig.extern_rust && self.prog.size_align(pt).0 == 0 {
                continue;
            }
            if let Ty::Struct(id) = pt && self.prog.structs[id as usize].nullable_fn_pointer {
                // This scalar can still go on the stack after the argument registers are full.
                args.push(self.b.ins().load(PTR, mf(), v, 0));
                ngrn += 1;
                continue;
            }
            let Some(cls) = self.c_classes(pt) else {
                return err(span, "passing this struct by value to an extern fn is not supported (only C structs of up to 16 bytes are)");
            };
            if cls.is_empty() {
                continue;
            }
            // (scalars past the registers go on the stack alone: a struct is refused only for the kind it needs)
            let floats = cls.iter().filter(|c| c.is_float()).count();
            let ints = cls.len() - floats;
            if (ints > 0 && ngrn + ints > gprs) || (floats > 0 && nsrn + floats > fprs) {
                return err(span, "passing a struct by value to an extern fn after the argument registers are used up is not supported (it would go on the stack)");
            }
            ngrn += ints;
            nsrn += floats;
            let tmp = self.temp(pair);
            self.copy(tmp, v, pt);
            for (k, &ct) in cls.iter().enumerate() {
                let off = self.c_class_off(k, ct);
                args.push(self.b.ins().load(ct, mf(), tmp, off));
            }
        }
        // (a variadic fn's arguments past its named ones, in their order: scalars, as E0617 leaves them)
        args.extend(it);
        let rets: Vec<Type> = match &ret_regs {
            Some(c) => c.clone(),
            None if !sig.ret.is_agg() => clif_ty(sig.ret).into_iter().collect(),
            None => vec![],
        };
        let call = match target {
            CCall::Symbol(target) => {
                // The variadic trampoline sets the register count for a named C symbol.
                let name = if sig.variadic { format!("\u{2}{}", sym_name('f', target)) } else { sym_name('f', target) };
                let f = self.b.import_function(&name, rets);
                self.b.ins().call(f, &args)
            }
            CCall::Pointer(pointer) => {
                let signature = Signature {
                    params: args.iter().map(|&arg| AbiParam::new(self.b.value_type(arg))).collect(),
                    returns: rets.into_iter().map(AbiParam::new).collect(),
                };
                let signature = self.b.import_signature(signature);
                self.b.ins().call_indirect(signature, pointer, &args)
            }
        };
        if sig.ret == Ty::Never {
            self.b.ins().trap(TrapCode::unwrap_user(1));
            return Ok(self.dead());
        }
        if let (Some(a), Some(c)) = (sret, &ret_regs) {
            let rs: Vec<Value> = self.b.inst_results(call).to_vec();
            if !c.is_empty() {
                let tmp = self.temp(pair);
                for (k, (r, &ct)) in rs.into_iter().zip(c.iter()).enumerate() {
                    let off = self.c_class_off(k, ct);
                    self.b.ins().store(mf(), r, tmp, off);
                }
                self.copy(a, tmp, sig.ret);
            }
            return Ok((Some(a), sig.ret));
        }
        if let Some(a) = sret {
            return Ok((Some(a), sig.ret));
        }
        Ok((self.b.inst_results(call).first().copied(), sig.ret))
    }

    pub(crate) fn push_arg(&mut self, vals: &mut Vec<Value>, v: Value, pt: Ty) {
        if !pt.is_agg() && clif_ty(pt).is_none() {
            return;
        }
        if pt.is_fat() {
            // (a fat pointer is passed in its two words, read from its pair when the call is made (abi_args): no
            // copy; an inlined body copies the pair it takes (inline_body))
            let _ = self.take_fresh(v);
            vals.push(v);
            return;
        }
        if pt.is_agg() {
            // (呼び出しの戻り値の一時領域はそのまま渡す)
            if self.take_fresh(v).is_some() {
                vals.push(v);
                return;
            }
            // 値渡し: 呼び出し側でコピーしてから渡す
            let tmp = self.temp(pt);
            self.copy(tmp, v, pt);
            vals.push(tmp);
        } else {
            vals.push(v);
        }
    }

    pub(crate) fn convert(&mut self, v: Value, from: Ty, to: Ty) -> Value {
        let (fb, tb) = (from.bits(), to.bits());
        let tt = clif_ty(to).unwrap();
        if fb == tb {
            v
        } else if fb > tb {
            self.b.ins().ireduce(tt, v)
        } else if from.signed() {
            self.b.ins().sextend(tt, v)
        } else {
            self.b.ins().uextend(tt, v)
        }
    }

    /// リテラル (e は `Expr::Lit` 全体)
    /// overflowing_literals: the decimal digits (`-` first when negative) past the integer type t
    #[cold]
    #[inline(never)]
    fn lit_range(&self, t: Ty, d: &str) -> R<()> {
        let (neg, d) = match d.strip_prefix('-') {
            Some(r) => (true, r),
            None => (false, d),
        };
        if lit_fits(t, d, neg) {
            return Ok(());
        }
        err(SP, format!("literal out of range for `{}`", self.prog.tn(t)))
    }

    pub(crate) fn lit(&mut self, text: &str, expected: Option<Ty>) -> R<V> {
        let Some(l) = lit::lit(text) else { return err(SP, "unsupported literal") };
        match &l {
            // 浮動小数点: `1.5` / `2e3` / `1.0f32` / `1f64` (と、浮動小数点が期待される整数リテラル)
            Lit::Float(_) | Lit::Int(_)
                if matches!(l, Lit::Float(_))
                    || matches!(&l, Lit::Int(i) if matches!(i.suffix(), "f32" | "f64"))
                    || (matches!(&l, Lit::Int(i) if i.suffix().is_empty()) && expected.is_some_and(|t| t.is_float())) =>
            {
                // (an integer literal is never a float: `let y: f64 = 2;` is rustc's E0308, in the program's own code)
                if let (Lit::Int(i), Some(t), true) = (&l, expected, self.user_code) {
                    if i.suffix().is_empty() {
                        self.int_as_float = text.as_ptr() as usize;
                        return err(SP, format!("mismatched types: expected `{}`, found integer", self.prog.tn(t)));
                    }
                }
                let (digits, suffix) = match &l {
                    Lit::Float(f) => (f.base10_digits().to_string(), f.suffix().to_string()),
                    Lit::Int(i) => (i.base10_digits().to_string(), i.suffix().to_string()),
                    _ => unreachable!(),
                };
                let ty = match suffix.as_str() {
                    "f32" => Ty::F32,
                    "f64" => Ty::F64,
                    _ => expected.filter(|t| t.is_float()).unwrap_or(Ty::F64),
                };
                let deny_overflow = self.user_code && !self.prog.allow_overflowing_literals;
                // An f32 literal is rounded once from its digits.
                let v = if ty == Ty::F32 {
                    let x: f32 = digits.parse().map_err(|e: std::num::ParseFloatError| e.to_string())?;
                    if deny_overflow && !x.is_finite() {
                        return err(SP, "literal out of range for `f32`");
                    }
                    self.b.ins().f32const(x)
                } else {
                    let x: f64 = digits.parse().map_err(|e: std::num::ParseFloatError| e.to_string())?;
                    if deny_overflow && !x.is_finite() {
                        return err(SP, "literal out of range for `f64`");
                    }
                    self.b.ins().f64const(x)
                };
                Ok((Some(v), ty))
            }
            Lit::Int(i) => {
                let fixed = Ty::from_suffix(i.suffix()).or(expected.filter(|t| t.is_int()));
                // (overflowing_literals, deny by default: a literal of a type its suffix or the expected one fixes, past
                // that type: `256u8`, `let x: u8 = 256;`)
                // (a literal of up to 2 digits fits every integer type: most literals stop here)
                if let Some(t) = fixed.filter(|_| i.base10_digits().len() > 2) {
                    if self.user_code && !self.prog.allow_overflowing_literals {
                        self.lit_range(t, i.base10_digits())?;
                    }
                }
                let ty = fixed.unwrap_or(Ty::I32);
                // 負のリテラル (パターンの `-1` など) も来るので i128 で読む
                let n = i
                    .base10_digits()
                    .parse::<i128>()
                    .or_else(|_| i.base10_digits().parse::<u128>().map(|v| v as i128))
                    .map_err(|e| e.to_string())?;
                let v = self.int_const(ty, n);
                Ok((Some(v), ty))
            }
            Lit::Bool(b) => Ok((Some(self.b.ins().iconst(types::I8, *b as i64)), Ty::Bool)),
            Lit::Byte(b) => Ok((Some(self.b.ins().iconst(types::I8, *b as i64)), Ty::U8)),
            Lit::Char(c) => Ok((Some(self.b.ins().iconst(types::I32, *c as i64)), Ty::Char)),
            // "..." は &'static str (fat pointer)、b"..." は &'static [u8; N]
            Lit::Str(st) => {
                let bytes = st.clone().into_bytes();
                let n = bytes.len() as i64;
                let a = self.data_addr(bytes);
                Ok((Some(self.make_fat(a, n)), Ty::Ref(false, intern(Ty::Str))))
            }
            Lit::ByteStr(bs) => {
                let bytes = bs.clone();
                let n = bytes.len() as u32;
                let a = self.data_addr(bytes);
                Ok((Some(a), Ty::Ref(false, intern(Ty::Array(intern(Ty::U8), n)))))
            }
            // (`c"hello"`: the prelude's `&'static CStr` of its bytes and their 0)
            Lit::CStr(bs) => {
                let mut text = String::from("b\"");
                for &c in bs.iter().chain(std::iter::once(&0u8)) {
                    text.push_str(&format!("\\x{c:02x}"));
                }
                text.push('"');
                let call = Expr::Call(Box::new(path_expr("__exr_cstr_lit")), vec![Expr::Lit(text, crate::parse::Pos::default())]);
                let e: &Expr = self.keep_expr(call);
                self.expr(e, expected)
            }
            _ => err(SP, "unsupported literal"),
        }
    }

    /// of なら None、そうでなければ Some(v)
    pub(crate) fn option_if(&mut self, v: Value, t: Ty, of: Value) -> R<V> {
        let ot = {
            let ob = *self.prog.struct_index.get("Option").ok_or("Option is not available")?;
            Ty::Struct(self.prog.instantiate(ob, vec![t])?)
        };
        let Ty::Struct(oi) = ot else { unreachable!() };
        let out = self.temp(ot);
        let some = self.prog.structs[oi as usize].variants.iter().position(|v| v.name == "Some").unwrap();
        let none = self.prog.structs[oi as usize].variants.iter().position(|v| v.name == "None").unwrap();
        let sb = self.b.create_block();
        let nb = self.b.create_block();
        let done = self.b.create_block();
        self.b.ins().brif(of, nb, &[], sb, &[]);
        self.b.switch_to_block(sb);
        self.store_tag(out, oi, some);
        let off = self.prog.structs[oi as usize].variants[some].fields[0].2;
        self.write(Place::Mem(out, off as i32, t), Some(v));
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(nb);
        self.store_tag(out, oi, none);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
        Ok((Some(out), ot))
    }

    /// `(v, flag)` のタプル
    pub(crate) fn pair_with_bool(&mut self, v: Value, t: Ty, flag: Value) -> R<V> {
        let sid = self.prog.instantiate(self.prog.tuple_base(2), vec![t, Ty::Bool])?;
        let tt = Ty::Struct(sid);
        let out = self.temp(tt);
        let (o0, o1) = {
            let f = &self.prog.structs[sid as usize].fields;
            (f[0].2, f[1].2)
        };
        self.b.ins().store(mf(), v, out, o0 as i32);
        self.b.ins().store(mf(), flag, out, o1 as i32);
        Ok((Some(out), tt))
    }

    /// clz / ctz などの結果 (受け手の幅) を u32 に
    pub(crate) fn to_u32(&mut self, v: Value, ct: Type) -> Value {
        match ct.bits() {
            32 => v,
            b if b > 32 => self.b.ins().ireduce(types::I32, v),
            _ => self.b.ins().uextend(types::I32, v),
        }
    }

    /// 128 bit の除算・剰余 (prelude の関数)
    pub(crate) fn div128(&mut self, l: Value, r: Value, t: Ty, rem: bool, span: Sp) -> R<Value> {
        let f = if t.signed() { "__exr_sdiv128" } else { "__exr_udiv128" };
        let rv = self.b.ins().iconst(types::I8, rem as i64);
        let (v, _) = self.call_named(f, vec![Ty::Unit], &[(l, t), (r, t), (rv, Ty::Bool)], span)?;
        Ok(v.unwrap())
    }

    /// iconst (I128 は 64 bit から符号拡張する。Cranelift の iconst は 64 bit まで)
    pub(crate) fn iconst_t(&mut self, ct: Type, x: i64) -> Value {
        if ct == types::I128 {
            let v = self.b.ins().iconst(types::I64, x);
            self.b.ins().sextend(types::I128, v)
        } else {
            self.b.ins().iconst(ct, x)
        }
    }

    /// 整数の定数 (128 bit は 64 bit の 2 つをつなぐ)
    pub(crate) fn int_const(&mut self, ty: Ty, n: i128) -> Value {
        if ty.bits() == 128 {
            let lo = self.b.ins().iconst(types::I64, n as u64 as i64);
            let hi = self.b.ins().iconst(types::I64, (n >> 64) as u64 as i64);
            self.b.ins().iconcat(lo, hi)
        } else {
            self.b.ins().iconst(clif_ty(ty).unwrap(), n as u64 as i64)
        }
    }

    /// The type of e as the generic fn's body has it, before the instance's type arguments (`n` of `n: N` is N, not the
    /// `&S` N stands for here; #144): a parameter (`self` too) no `let` shadows, through parentheses, `*`, `&` and
    /// fields. A borrow of what it cannot follow is the borrow's type here: for a reference to a type parameter the
    /// probe's steps are the same either way (ref_impl_walk). None for any other expression, or where the program has
    /// no impls for references to dispatch to
    /// The projection returned by a method on a bounded type parameter or associated type.
    /// With `ok`, look through the successful variant of a Result or Option.
    pub(crate) fn gen_bound_assoc_ret(&self, e: &Expr, ok: bool, depth: u32) -> Option<Ty> {
        if self.prog.assoc_bounds.is_empty() {
            return None;
        }
        let Expr::MethodCall(r, m, ..) = strip_paren(e) else { return None };
        let receiver = self.strip_refs(self.gen_ty(r, depth + 1)?);
        for b in self.declared_type_bounds(receiver)? {
            let head = b.split('<').next().unwrap_or(b).trim();
            // (only a trait whose associated types have bounds of their own: those choose the methods)
            if !self.prog.has_assoc_bounds(head) {
                continue;
            }
            let Some((_, methods)) = self.trait_for_assoc_bound(head) else { continue };
            let Some(d) = methods.iter().copied().find(|&d| self.prog.names[d as usize].rsplit("::").next() == Some(m.as_str())) else { continue };
            let ds = &self.prog.sigs[d as usize];
            if ds.generics.first().is_none_or(|g| g.0 != "Self") {
                continue;
            }
            let ret = match ds.ret {
                Ty::Struct(sid) if ok && matches!(self.prog.structs[self.prog.base_of(sid) as usize].name.as_str(), "Result" | "Option") => {
                    self.prog.structs[sid as usize].args.first().copied()?
                }
                t if !ok => t,
                _ => continue,
            };
            // Preserve the projection under references and the Option that an
            // `if let Some` can destructure after a fallible method call.
            let mut projected = ret;
            loop {
                match projected {
                    Ty::Ref(_, inner) => projected = *inner,
                    Ty::Struct(sid) if self.std_struct_name(sid) == "Option" => {
                        projected = *self.prog.structs[sid as usize].args.first()?;
                    }
                    Ty::Assoc(a) if a.base == Ty::Param(0) => return Some(self.prog.subst(ret, &[receiver])),
                    _ => break,
                }
            }
        }
        None
    }

    fn declared_type_bounds(&self, ty: Ty) -> Option<&[String]> {
        match ty {
            Ty::Param(index) => Some(&self.prog.sigs.get(self.root as usize)?.generics.get(index as usize)?.1),
            Ty::Assoc(projection) => self.declared_type_bounds(projection.base)?.iter().find_map(|bound| {
                let head = bound.split('<').next().unwrap_or(bound).trim();
                self.prog.assoc_bounds_of(head, &projection.name).or_else(|| {
                    let (_, short) = head.rsplit_once("::")?;
                    self.prog.assoc_bounds_of(short, &projection.name)
                }).map(Vec::as_slice)
            }),
            _ => None,
        }
    }

    fn trait_for_assoc_bound(&self, head: &str) -> Option<(&String, &[u32])> {
        let traits = &self.prog.traits;
        let (name, methods) = traits.get_key_value(head).or_else(|| {
            let short = head.rsplit_once("::").map_or(head, |(_, name)| name);
            traits.iter().find(|(candidate, _)| {
                candidate.as_str() == short
                    || candidate.strip_suffix(short).is_some_and(|prefix| prefix.ends_with("__"))
            })
        })?;
        Some((name, methods))
    }

    /// Whether e names a parameter of the fn (its binding in the fn's outermost scope, not one a `let` shadows it by).
    /// Not a closure's (one whose type is inferred may be of an opaque type)
    pub(crate) fn is_fn_param(&self, e: &Expr) -> bool {
        if self.closure_body {
            return false;
        }
        let Expr::Path(None, p) = strip_paren(e) else { return false };
        let Some(n) = ident_of(p) else { return false };
        let Some((si, loc)) = self.scopes.iter().enumerate().rev().find_map(|(si, s)| s.iter().rev().find(|b| b.0 == n).map(|b| (si, b.1))) else { return false };
        si == 0 && self.scopes[0].iter().find(|b| b.0 == n).map(|b| b.1) == Some(loc)
    }

    pub(crate) fn gen_ty(&self, e: &Expr, depth: u32) -> Option<Ty> {
        if depth > 8 || (self.gen_params.is_empty() && !self.prog.gen_tracked()) {
            return None;
        }
        match e {
            Expr::Paren(i) => self.gen_ty(i, depth + 1),
            // (`T::ZERO`, a constant of a type parameter's bound: a value of T, as the bound's `const ZERO: Self`)
            Expr::Path(None, p) if p.segs.len() == 2 && p.segs.iter().all(|s| s.args.is_empty()) && p.segs[1].name.starts_with(|c: char| c.is_ascii_uppercase()) => {
                let gens = &self.prog.sigs.get(self.root as usize)?.generics;
                let i = gens.iter().position(|g| g.0 == p.segs[0].name && !g.1.is_empty())?;
                // (only a constant a trait of T's bounds declares of Self's type, `const ZERO: Self`; not `const N:
                // u32`, nor another trait's)
                self.prog.bound_const_is_self(&gens[i].1, &p.segs[1].name).then_some(Ty::Param(i as u8))
            }
            Expr::Path(None, p) => {
                let n = ident_of(p)?;
                // (the innermost binding of the name: a `let` gen_lets has, or the parameter itself, the first binding of
                // the fn's outermost scope)
                let (si, loc) = self.scopes.iter().enumerate().rev().find_map(|(si, s)| s.iter().rev().find(|b| b.0 == n).map(|b| (si, b.1)))?;
                if let Some(g) = self.gen_lets.iter().rev().find(|g| g.0 == loc) {
                    return Some(g.1);
                }
                let param = si == 0 && self.scopes[0].iter().find(|b| b.0 == n).map(|b| b.1) == Some(loc);
                param.then(|| self.gen_params.iter().find(|g| g.0 == n).map(|g| g.1)).flatten()
            }
            Expr::Unary(op, i, _) if op == "*" => match self.gen_ty(i, depth + 1)? {
                Ty::Ref(_, t) => Some(*t),
                _ => None,
            },
            Expr::Ref(m, i) => match self.gen_ty(i, depth + 1) {
                Some(t) => Some(Ty::Ref(*m, intern(t))),
                None => self.peek(e).filter(|t| matches!(t, Ty::Ref(..))),
            },
            // (an element of a slice or an array of them, `xs[0]` of `xs: &[T]`; not a range's part of it)
            Expr::Index(b, k, _) if !matches!(&**k, Expr::Range(..)) => {
                let mut g = self.gen_ty(b, depth + 1)?;
                while let Ty::Ref(_, i) = g {
                    g = *i;
                }
                match g {
                    Ty::Slice(t) | Ty::Array(t, _) => Some(*t),
                    _ => None,
                }
            }
            // (the result of a fn that returns an opaque type, `make(&s)` of `fn make(s: &S) -> impl Name`: as a value of
            // a type parameter, whose bound's method rustc calls whatever type the fn returns (OPAQUE))
            // (a declared result with no type parameter in it is that type, which no opaque type stands for)
            Expr::Call(f, args) => {
                if let Expr::Path(None, path) = strip_paren(f)
                    && !path.global
                    && let [owner, method] = path.segs.as_slice()
                    && owner.args.is_empty()
                    && let Some((index, (_, bounds))) = self.prog.sigs.get(self.root as usize)?
                        .generics.iter().enumerate().find(|(_, (name, _))| name == &owner.name)
                {
                    // An associated function returning Self preserves the receiver type's written bound.
                    let mut declarations = bounds.iter().flat_map(|bound| {
                        let name = bound.split('<').next().unwrap_or(bound).trim();
                        self.prog.dyn_methods(name)
                    }).filter(|&id| {
                        let signature = &self.prog.sigs[id as usize];
                        !signature.has_self && self.prog.names[id as usize].rsplit("::").next() == Some(method.name.as_str())
                    });
                    if let Some(id) = declarations.next()
                        && self.prog.sigs[id as usize].ret == Ty::Param(0)
                        && declarations.all(|other| self.prog.sigs[other as usize].ret == Ty::Param(0))
                    {
                        return Some(Ty::Param(index as u8));
                    }
                }
                let (id, sig) = self.callee(f)?;
                if self.prog.names[id as usize] == "__core_replace"
                    && self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.std_items_from)
                    && let [destination, _] = args.as_slice()
                    && let Ty::Ref(true, original) = self.gen_ty(destination, depth + 1)?
                {
                    return Some(*original);
                }
                if let Ty::Assoc(projection) = sig.ret
                    && let Ty::Param(owner) = projection.base
                {
                    let mut bindings = sig.params.iter().zip(args)
                        .filter(|&(&parameter, _)| parameter == Ty::Param(owner))
                        .map(|(_, argument)| self.gen_ty(argument, depth + 1));
                    let base @ Ty::Param(_) = bindings.next().flatten()? else { return None };
                    if bindings.all(|other| other == Some(base)) {
                        return Some(Ty::Assoc(crate::types::intern_assoc(crate::types::AssocTy {
                            base,
                            name: projection.name.clone(),
                        })));
                    }
                }
                self.declared_ret(id)
            }
            // (`x.clone()` of a value of a type parameter a bound makes Clone (or Copy): a value of it, as rustc's
            // `<T as Clone>::clone`, so `let mut acc = base.clone(); acc.checked_mul(&base)` calls the bound's method
            // too (num-traits' checked_pow), not u8's inherent one)
            // (of a `T` or a `&T`: through `&&T` it is `&T`'s clone, a `&T`)
            Expr::MethodCall(r, m, _, margs, _) if m == "clone" && margs.is_empty() && matches!(self.gen_ty(r, depth + 1), Some(Ty::Param(_) | Ty::Ref(_, Ty::Param(_)))) => {
                let receiver = self.gen_ty(r, depth + 1)?;
                let i = match receiver {
                    Ty::Param(i) | Ty::Ref(_, &Ty::Param(i)) => i,
                    _ => return None,
                };
                let gens = &self.prog.sigs.get(self.root as usize)?.generics;
                let bounds = &gens.get(i as usize)?.1;
                if !bounds.iter().any(|b| self.prog.bound_implies(b, &["Clone", "Copy"], false, 0)) {
                    return None;
                }
                let mut remaining: Vec<&str> = bounds.iter().map(String::as_str).collect();
                let mut seen = Vec::new();
                while let Some(bound) = remaining.pop() {
                    let tr = bound.split('<').next().unwrap_or(bound).trim();
                    if seen.contains(&tr) { continue; }
                    seen.push(tr);
                    if self.prog.user_traits.contains(tr) && let Some(kind) = self.prog.trait_recv_kind(tr, m) {
                        // Compare receiver steps with Clone::clone(&self). A shared
                        // receiver reaches Clone before a by-value or mutable method.
                        let competes = match kind {
                            Some(false) => true,
                            Some(true) => matches!(receiver, Ty::Ref(true, _)),
                            None => !matches!(receiver, Ty::Ref(false, _)),
                        };
                        if competes { return None; }
                    }
                    remaining.extend(self.prog.trait_supers.get(tr).into_iter().flatten().map(String::as_str));
                }
                Some(Ty::Param(i))
            }
            // (`x?` / `match x { Ok(v) => v, Err(e) => return .. }` (a `tri!`) of such a call whose declared result is a
            // `Result<Self::A, _>`: `T::A`)
            Expr::Try(x) => self.gen_bound_assoc_ret(x, true, depth + 1),
            // (a block of its tail alone, as a macro's expansion is (`tri!(..)`))
            Expr::Block(None, false, b) if b.stmts.len() == 1 => match &b.stmts[0] {
                Stmt::Expr(t, false) => self.gen_ty(t, depth + 1),
                _ => None,
            },
            Expr::Match(x, arms) if arms.iter().any(|a| matches!(&a.pat, Pat::TupleStruct(p, ps) if p.segs.last().is_some_and(|s| s.name == "Ok")
                && matches!(ps.as_slice(), [Pat::Ident(_, _, v, None)] if matches!(strip_paren(&a.body), Expr::Path(None, bp) if ident_of(bp) == Some(v.as_str()))))) =>
            {
                self.gen_bound_assoc_ret(x, true, depth + 1)
            }
            Expr::Match(scrutinee, arms) => self.gen_match_type(scrutinee, arms, depth + 1),
            Expr::MethodCall(r, m, generic_args, arguments, _) => {
                if m == "get_mut" && generic_args.is_empty() && arguments.is_empty()
                    && let Some(Ty::Struct(pin)) = self.gen_ty(r, depth + 1)
                    && self.prog.is_prelude_pin(pin)
                    && let [reference @ Ty::Ref(true, _)] = self.prog.structs[pin as usize].args.as_slice()
                {
                    return Some(*reference);
                }
                // (a method of a type parameter's bound whose declared result is one of Self's associated types,
                // `s.serialize_map()` of `S: Serializer`: `S::SerializeMap`, whose own bounds choose its methods)
                if let Some(t) = self.gen_bound_assoc_ret(e, false, depth) {
                    return Some(t);
                }
                let _ = (r, m);
                let sid = match self.peek(r).map(|t| self.strip_refs(t)) {
                    Some(Ty::Struct(sid)) => sid,
                    _ => return None,
                };
                let id = self.prog.method(sid, m)?;
                self.declared_ret(id)
            }
            Expr::Field(b, f, _) => {
                // (a field of a struct with no type parameters, however the struct was reached: its declared type)
                let Some(mut t) = self.gen_ty(b, depth + 1) else {
                    let Some(Ty::Struct(sid)) = self.peek(b).map(|t| self.strip_refs(t)) else { return None };
                    let base = self.prog.base_of(sid);
                    if !self.prog.structs[base as usize].generics.is_empty() {
                        return None;
                    }
                    return self.prog.structs[sid as usize].fields.iter().find(|x| x.0 == *f).map(|x| x.1);
                };
                while let Ty::Ref(_, i) = t {
                    t = *i;
                }
                let Ty::Struct(sid) = t else { return None };
                let sd = &self.prog.structs[sid as usize];
                if let Some(x) = sd.fields.iter().find(|x| x.0 == *f) {
                    return Some(x.1);
                }
                // (an instance whose fields are not laid out (its arguments hold type parameters): the definition's
                // field, when it is a type parameter of the definition under references, `inner: &'a mut T`)
                let base = &self.prog.structs[sd.base? as usize];
                let ft = base.fields.iter().find(|x| x.0 == *f)?.1;
                let mut refs = vec![];
                let mut b = ft;
                while let Ty::Ref(m, i) = b {
                    refs.push(m);
                    b = *i;
                }
                let Ty::Param(k) = b else { return None };
                let mut out = *sd.args.get(k as usize)?;
                for m in refs.into_iter().rev() {
                    out = Ty::Ref(m, intern(out));
                }
                Some(out)
            }
            _ => None,
        }
    }

    /// Keep the declared type when every reachable match arm returns a variant field directly.
    fn gen_match_type(&self, scrutinee: &Expr, arms: &[crate::parse::Arm], depth: u32) -> Option<Ty> {
        let ty @ Ty::Struct(sid) = self.gen_ty(scrutinee, depth)? else { return None };
        if !self.prog.has_param(ty) {
            return None;
        }
        let base = self.prog.base_of(sid);
        let definition = &self.prog.structs[base as usize];
        let arguments = &self.prog.structs[sid as usize].args;
        let mut result = None;
        for arm in arms {
            if super::diverges(&arm.body) || super::p1_expr::diverging_tail(&arm.body)
                || self.lets.get(&(&arm.body as *const Expr as usize)) == Some(&Ty::Never)
            {
                continue;
            }
            let Pat::TupleStruct(path, fields) = &arm.pat else { return None };
            let Expr::Path(None, returned) = strip_paren(&arm.body) else { return None };
            let binding = ident_of(returned)?;
            let index = fields.iter().position(|field| matches!(field, Pat::Ident(false, _, name, None) if name == binding))?;
            let (owner, variant) = self.variant_on(path, ty)?;
            if self.prog.base_of(owner) != base {
                return None;
            }
            let variant = definition.variants.get(variant)?;
            if variant.fields.len() != fields.len() || fields.iter().any(|field| matches!(field, Pat::Rest)) {
                return None;
            }
            let ty = self.prog.subst(variant.fields.get(index)?.1, arguments);
            if result.is_some_and(|previous| previous != ty) {
                return None;
            }
            result = Some(ty);
        }
        result
    }

    /// gen_ty of a call of fn id: OPAQUE for an opaque result type, the declared type when it names no type parameter
    fn declared_ret(&self, id: u32) -> Option<Ty> {
        if self.prog.opaque.contains(&id) {
            return Some(Ty::Param(OPAQUE));
        }
        let r = self.prog.sigs.get(id as usize)?.ret;
        (!self.prog.has_param(r)).then_some(r)
    }

    /// A hidden type must fit the receiver and expose its method through the declared bounds.
    fn may_be_opaque(&self, t: Ty, method_trait: &str) -> bool {
        fn holds(prog: &crate::program::Program, r: Ty, t: Ty, depth: u32) -> bool {
            if r == t {
                return true;
            }
            if depth > 6 {
                return false;
            }
            match r {
                Ty::Ref(_, i) | Ty::Box(i) | Ty::Ptr(_, i) | Ty::Slice(i) | Ty::Array(i, _) => holds(prog, *i, t, depth + 1),
                // (not a closure's arguments: the types of its captures and its signature, no value of which is the
                // opaque type's (darling's `self.0.iter().filter(|path| ..)` for an `impl Iterator<Item = &Path>`,
                // whose `&&Path` closure parameter is no `&Path` of the opaque type))
                Ty::Struct(sid) if !prog.is_closure(prog.base_of(sid)) => prog.structs[sid as usize].args.iter().any(|&a| holds(prog, a, t, depth + 1)),
                _ => false,
            }
        }
        self.prog.opaque.iter().any(|&id| {
            let r = self.prog.sigs[id as usize].ret;
            (self.prog.has_param(r) || holds(self.prog, r, t, 0))
                && self.prog.opaque_return_bounds.get(&id).is_none_or(|bounds| {
                    // A top-level opaque result whose body ends in a closure
                    // has a closure type in every instantiation.
                    if matches!(t, Ty::Ref(..)) && self.prog.opaque_generic.get(&id).is_some_and(|body| {
                        matches!(body.1.stmts.last(), Some(Stmt::Expr(tail, false))
                            if matches!(strip_paren(tail), Expr::Closure(..)))
                    }) {
                        return false;
                    }
                    let exposed = Ty::Struct(self.prog.placeholder(id, OPAQUE as u32, "impl Trait", bounds));
                    !self.prog.tdb.excludes_rigid(self.prog, exposed, method_trait)
                })
        })
    }

    /// A `let`'s annotation as the generic body has it: a type parameter of the fn's (`B`), under references (`&mut B`),
    /// or a type that names none of them, as written
    pub(crate) fn gen_ann(&self, t: &crate::parse::Ty) -> Option<Ty> {
        let gens = &self.prog.sigs.get(self.root as usize)?.generics;
        match t {
            crate::parse::Ty::Ref(_, m, i) => Some(Ty::Ref(*m, intern(self.gen_ann(i)?))),
            crate::parse::Ty::Path(None, p) if p.segs.len() == 1 && p.segs[0].args.is_empty() && gens.iter().any(|g| g.0 == p.segs[0].name) => {
                gens.iter().position(|g| g.0 == p.segs[0].name).map(|i| Ty::Param(i as u8))
            }
            t => {
                let d = format!("{t:?}");
                if gens.iter().any(|g| d.contains(&format!("\"{}\"", g.0))) {
                    return None;
                }
                self.parse_ty(t).ok()
            }
        }
    }

    /// x's (not a reference's) own method named m, which a receiver `&x` reaches before an impl for `&T`: how it takes
    /// self (0 `self`, 1 `&self`, 2 `&mut self`, 3 otherwise)
    fn own_method(&self, x: Ty, m: &str) -> Option<u8> {
        match x {
            // (a type parameter's placeholder (zustc check): its bounds' methods)
            Ty::Struct(sid) if self.prog.is_placeholder(sid) => self.placeholder_method(sid, m).map(|id| self.prog.recv_code(id)),
            x => self.prog.ref_own_method(x, m),
        }
    }

    /// ref_impl_pick's walk (Program::ref_impl_walk) in this fn: root's generics, the trait a path call named
    fn ref_impl_walk(&self, all: &[crate::program::RefImplFn], rt: Ty, method: &str, param: Option<usize>, k: usize) -> Option<(u32, usize, Option<bool>)> {
        let gens = self.prog.sigs.get(self.root as usize).map(|s| s.generics.as_slice()).unwrap_or(&[]);
        let named = self.explicit_trait.as_ref().filter(|(m, _)| m == method).map(|(_, t)| t.as_str());
        let r = self.prog.ref_impl_walk(all, rt, method, param, k, gens, named, &|x| self.own_method(x, method));
        // An impl for references can follow from the type parameter's written bounds.
        match (r, param) {
            (None, Some(p)) if self.user_code && p < gens.len() => self.prog.ref_impl_walk_with_bounds(all, rt, method, p, k, gens, named),
            _ => r,
        }
    }

    /// Program::ref_impl_fn
    fn ref_impl_fn(&self, cs: &[&crate::program::RefImplFn], method: &str, st: Ty) -> Option<u32> {
        self.prog.ref_impl_fn(cs, method, st)
    }

    /// Probe a blanket extension on a trait object or one of the sized pointers to it.
    /// Calls with a vtable slot or a method declared for the object use the dynamic dispatch path.
    #[cold]
    fn dyn_blanket_receiver(&self, mut receiver: Ty, text: &str, method: &str, first: u32, pos: Sp) -> R<Option<(u32, usize, Option<bool>)>> {
        let prog = self.prog;
        let first_trait = crate::types::dyn_autos(text).0.split(['<', '(']).next().unwrap_or("").trim();
        let named = self.explicit_trait.as_ref().filter(|(name, _)| name == method).map(|(_, tr)| tr.as_str());
        let matching = |id: u32| {
            let sig = &prog.sigs[id as usize];
            sig.has_self && prog.names[id as usize].rsplit("::").next() == Some(method)
                && named.is_none_or(|tr| sig.trait_of.as_deref() == Some(tr))
        };
        let short = first_trait.rsplit("::").next().unwrap_or(first_trait);
        if prog.dyn_methods(first_trait).into_iter().any(matching)
            || prog.index.contains_key(&format!("__dyn_{short}::{method}"))
            || prog.boxed_dyn_iterator_method(receiver, method).is_some()
            || prog.dyn_impl_traits(text).into_iter().any(|tr| {
                prog.traits.get(tr).is_some_and(|ids| ids.iter().copied().any(matching))
            })
        {
            return Ok(None);
        }
        let candidates = prog.blanket_all.get(method).map_or(std::slice::from_ref(&first), Vec::as_slice);
        let visible = self.traits_in_scope();
        let mut derefs = 0;
        loop {
            let mut best = None;
            let mut rank = 3;
            let mut ambiguous = false;
            for &id in candidates {
                let sig = &prog.sigs[id as usize];
                let Some(Ty::Ref(mutable, Ty::Param(_))) = sig.params.first() else { continue };
                let Some(owner) = sig.trait_of.as_deref().or(sig.impl_trait.as_deref()) else { continue };
                let tr = owner.split('<').next().unwrap_or(owner).trim();
                if !named.map_or_else(
                    || prog.associated_trait_in_scope(tr)
                        && !prog.dyn_blanket_trait_hidden(tr)
                        && visible.is_none_or(|scope| scope.iter().any(|name| name == tr)
                            || !prog.trait_scopes.iter().any(|(_, _, names)| names.iter().any(|name| name == tr))),
                    |name| tr == name,
                ) {
                    continue;
                }
                // (the impl's parameter is implicitly Sized unless declared `?Sized`: `impl<T> Ext for T` is not
                //  `dyn Base`'s, only the pointer's, by autoref)
                let applies = |ty: Ty| {
                    prog.tdb.select_by_self(prog, ty, tr).is_some_and(|(clause, _)| match clause.self_ty {
                        Some(Ty::Param(k)) => !ty.is_unsized() || (k < 64 && clause.maybe_unsized & 1 << k != 0),
                        _ => false,
                    }) && prog.impl_bounds_hold(id, ty)
                };
                let (step, autoref) = match receiver {
                    Ty::Ref(by_mut, inner) if by_mut == *mutable && applies(*inner) => (0, None),
                    _ if applies(receiver) => (1 + u8::from(*mutable), Some(*mutable)),
                    _ => continue,
                };
                if step < rank {
                    best = Some((id, derefs, autoref));
                    rank = step;
                    ambiguous = false;
                } else if step == rank {
                    ambiguous = true;
                }
            }
            if ambiguous {
                return err(pos, "multiple applicable items in scope (E0034)");
            }
            if best.is_some() {
                return Ok(best);
            }
            let (Ty::Ref(_, inner) | Ty::Box(inner)) = receiver else { return Ok(None) };
            receiver = *inner;
            derefs += 1;
        }
    }

    /// #144: the method of an impl for references to a type parameter (`impl<T: B> Tr for &T`, Program::ref_dispatch)
    /// that rustc's probe takes for `recv.m(..)`: (the fn: the impl's, or the trait's default it leaves out; the derefs
    /// of the receiver; the autoref then taken, `&mut` or `&`). None where the probe takes another method, which the
    /// lookup below finds.
    ///
    /// The probe walks the receiver's type as the generic fn has it (gen_ty): a value of a type parameter P, or a
    /// reference to one, has the method of P's bound, `<P as Tr>::m`, whatever P stands for here. So `n.name()` of
    /// `n: N` with N = &S is `<&S as Name>::name`, the impl's (T = S); `(&s).name()` takes S's own `name(&self)` at the
    /// first step, and `(&&s).name()` the impl's for `&S`. At each step the method's `self` matches the type by value
    /// first (`&self` of Self = what a `&` points to), then by an autoref (Self = the type)
    ///
    /// (In a closure's body gen_ty follows its captures of the fn's parameters and its own parameters annotated with
    /// the fn's type parameters, gen_params_of.) A receiver gen_ty cannot follow (another capture, a closure parameter
    /// whose type is inferred, a pattern's binding, a method's result) whose type is what
    /// a type parameter P of this instance stands for, a reference: as a value of P it would call P's bound's method,
    /// as a value of that type of its own what the walk finds. Where the two differ the call is reported (Err), not
    /// run as one of them
    #[cold]
    #[inline(never)]
    fn ref_impl_pick(&self, recv: &Expr, method: &str) -> Result<Option<(u32, usize, Option<bool>)>, String> {
        let (Some(all), Some(rt)) = (self.prog.ref_dispatch.get(method), self.peek(recv)) else { return Ok(None) };
        // (the receiver as the generic body has it: a type parameter under k references, or a type of its own)
        let g = self.gen_ty(recv, 0);
        let mut param = None;
        let mut k = 0usize;
        if let Some(mut g) = g {
            while let Ty::Ref(_, i) = g {
                g = *i;
                k += 1;
            }
            if let Ty::Param(i) = g {
                param = Some(i as usize);
            }
        }
        // (a receiver of a type of its own takes a trait's method only where the trait is in scope: the program's
        // own code, not the prelude's (`[u64; 19].as_mut_ptr()` there is the slice's whatever the program's
        // `impl<T: ?Sized> Tr for &T` has))
        if param.is_none() && !self.user_code {
            return Ok(None);
        }
        let pick = self.ref_impl_walk(all, rt, method, param, k);
        if g.is_none() && matches!(rt, Ty::Ref(..)) && !self.env.params.is_empty() {
            let gens = self.prog.sigs.get(self.root as usize).map(|s| s.generics.as_slice()).unwrap_or(&[]);
            for (n, t) in &self.env.params {
                let Some(i) = gens.iter().position(|g| g.0 == *n).filter(|_| *t == rt) else { continue };
                let alt = self.ref_impl_walk(all, rt, method, Some(i), 0);
                if let Some((f, ..)) = alt.filter(|_| alt != pick) {
                    let s = &self.prog.sigs[f as usize];
                    let tr = s.impl_trait.as_deref().or(s.trait_of.as_deref()).unwrap_or("");
                    let tr = tr.split('<').next().unwrap_or(tr).trim();
                    return Err(format!(
                        "calls through a type parameter's bound on a receiver of this form (a closure's capture, a pattern's binding, a method's result) are not supported for `impl<T> {tr} for &T` (#144): this `{}` may be a value of `{n}`, whose `.{method}()` runs the impl's",
                        self.prog.tn(rt)
                    ));
                }
            }
        }
        // (and one that may be a value of an opaque type: as one, it would call through the opaque type's bound. Not a
        // parameter of the fn, of the type it declares (an argument-position `impl Trait` is a type parameter's):
        // `buf.put_bytes(..)` of `buf: &mut ReadBuf<'_>` (tokio's `Repeat::poll_read`, #743))
        if g.is_none() && matches!(rt, Ty::Ref(..)) && !self.prog.opaque.is_empty() && !self.is_fn_param(recv) {
            let alt = self.ref_impl_walk(all, rt, method, Some(OPAQUE as usize), 0);
            if let Some((f, ..)) = alt.filter(|_| alt != pick) {
                let s = &self.prog.sigs[f as usize];
                let tr = s.impl_trait.as_deref().or(s.trait_of.as_deref()).unwrap_or("");
                let tr = tr.split('<').next().unwrap_or(tr).trim();
                if self.may_be_opaque(rt, tr) {
                    return Err(format!(
                        "calls on a value of an opaque type (`impl Trait`) reached in this form (a closure's result, a pattern's binding, a method's result) are not supported for `impl<T> {tr} for &T` (#144): this `{}` may be one, whose `.{method}()` runs the impl's",
                        self.prog.tn(rt)
                    ));
                }
            }
        }
        Ok(pick)
    }

    /// A method of an impl whose where clauses are under binders of their own (`impl<'s, T> Outer for &'s T where
    /// for<'a> (&'a (), Self): Need`): the impl's obligation of the receiver's type, as a qualified path's
    /// (rg_qpath_obligation) makes it, the check begun for it where the gate left the function out. Called where the
    /// program has such an impl (TraitDb::hr_where)
    #[cold]
    #[inline(never)]
    fn method_hr_where(&mut self, id: u32, recv: &Expr, sp: crate::acg::Sp) {
        if !self.user_code || self.inline_depth > 0 {
            return;
        }
        let prog = self.prog;
        let Some(tr) = prog.sigs[id as usize].impl_trait.as_deref() else { return };
        let tr = tr.split('<').next().unwrap_or(tr).trim();
        let tr = tr.rsplit("::").next().unwrap_or(tr);
        if !prog.tdb.clauses.get(tr).is_some_and(|cs| cs.iter().any(|c| c.body.iter().any(|w| w.hr.as_ref().is_some_and(|h| !h.1.is_empty())))) {
            return;
        }
        if !self.rg.on && self.rg.eligible {
            self.rg_late_on();
        }
        self.rg_method_impl_obligation(recv, tr, sp);
    }

    /// The call ref_impl_pick chose: the receiver through its derefs and the autoref (a `&mut` passed on as it is is
    /// reborrowed, `&mut *b`, so that b is not moved), then f with Self = the reference
    #[cold]
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn ref_impl_call(&mut self, recv: &Expr, f: u32, derefs: usize, autoref: Option<bool>, gargs: &[GArg], margs: &[Expr], expected: Option<Ty>, msp: crate::parse::Span) -> R<V> {
        self.ref_impl_call_at(recv, f, (derefs, autoref), gargs, margs, expected, msp, false)
    }

    /// ref_impl_call, with the passed receiver's tree for the region check (rg_prim_recv) when `regions`
    #[allow(clippy::too_many_arguments)]
    fn ref_impl_call_at(&mut self, recv: &Expr, f: u32, (derefs, autoref): (usize, Option<bool>), gargs: &[GArg], margs: &[Expr], expected: Option<Ty>, msp: crate::parse::Span, regions: bool) -> R<V> {
        self.check_unsafe_call(f, msp.start)?;
        if self.prog.tdb.hr_where {
            self.method_hr_where(f, recv, msp.at);
        }
        let rt = self.peek(recv);
        let referent = if autoref.is_some() && derefs == 1 && self.bk_on()
            && matches!(strip_paren(recv), Expr::Path(None, _))
            && self.bk_ret_skips_self_region(f)
            && let Some((place, Some(Ty::Ref(_, inner)))) = self.bk_place(recv)
            && place.proj.is_empty()
        {
            self.bk.frames.last().map(|frame| (place.local, *inner, self.bk.frames.len(), frame.len()))
        } else {
            None
        };
        let mut t = rt;
        let mut d = recv.clone();
        let mut tys = vec![];
        for _ in 0..derefs {
            t = match t {
                Some(Ty::Ref(_, i) | Ty::Box(i)) => Some(*i),
                _ => None,
            };
            d = Expr::Unary("*".into(), Box::new(paren(d)), Default::default());
            tys.push(t);
        }
        let r = match (autoref, t) {
            (Some(m), _) => {
                tys.push(t.map(|t| Ty::Ref(m, intern(t))));
                // (a range index is a place only right under the `&`: `&s[1..]`, not `&(s[1..])`)
                Some(Expr::Ref(m, Box::new(if matches!(strip_paren(&d), Expr::Index(..)) { strip_paren(&d).clone() } else { paren(d) })))
            }
            (None, Some(Ty::Ref(true, i))) => {
                tys.push(Some(*i));
                tys.push(t);
                Some(Expr::Ref(true, Box::new(Expr::Unary("*".into(), Box::new(paren(d)), Default::default()))))
            }
            _ if derefs == 0 => None,
            _ => Some(d),
        };
        let mut passed = recv;
        let (v, vt) = match r {
            None => self.expr(recv, None)?,
            Some(r) => {
                let r: &Expr = self.keep_expr(r);
                passed = r;
                // (the types of the new nodes, outermost first, and of the receiver's copy, for what looks them up)
                let mut n = r;
                for ty in tys.iter().rev() {
                    if let Some(ty) = ty {
                        self.lets.insert(n as *const Expr as usize, *ty);
                    }
                    n = match n {
                        Expr::Unary(_, i, _) | Expr::Ref(_, i) => i,
                        _ => break,
                    };
                    while let Expr::Paren(i) = n {
                        n = i;
                    }
                }
                if let Some(rt) = rt {
                    self.lets.insert(n as *const Expr as usize, rt);
                }
                self.expr(r, None)?
            }
        };
        if vt == Ty::Never {
            return Ok((None, Ty::Never));
        }
        let Some(v) = v else { return Ok((None, Ty::Never)) };
        if regions {
            self.rg_prim_recv(passed, recv, 0);
        }
        let args: Vec<&Expr> = margs.iter().collect();
        let tf: Option<&[GArg]> = (!gargs.is_empty()).then_some(gargs);
        self.keep_overload.set(Some(f));
        let call_pos = if self.prog.track_caller.contains(&f) { msp.at } else { SP };
        // The result can retain the referent's references. The synthetic autoref must live only through the call.
        let temps = if let Some((local, inner, depth, mark)) = referent
            && self.bk.frames.len() == depth
            && let Some(frame) = self.bk.frames.last_mut().filter(|frame| frame.len() > mark)
        {
            let sources = frame.split_off(mark);
            let start = self.bk.call_temps.len();
            self.bk_call_temp_all(&sources);
            let copied = self.bk_copy_out_of(local, inner);
            self.bk.src(borrowck::Src::Local(copied));
            Some(start)
        } else {
            None
        };
        let result = self.call_fn(f, Some((v, vt)), &args, tf, expected, call_pos);
        if let Some(start) = temps {
            self.bk_call_temps_end(start);
        }
        result
    }

    /// #144: `Tr::m(x, ..)` (`crate::a::Tr::m` too) of a method a call on a reference dispatches to
    /// (Program::ref_dispatch): Self is x's type as the method takes it, `&Self` of `&self`, with no autoderef, so
    /// `Name::name(&&s)` is `<&S as Name>::name`, the impl's. None for another call, or a Self that is no reference
    #[cold]
    #[inline(never)]
    pub(crate) fn ref_impl_ufcs(&mut self, c: &Expr, expected: Option<Ty>) -> R<Option<V>> {
        let Expr::Call(func, cargs) = c else { return Ok(None) };
        let (Expr::Path(None, p), Some(first)) = (&**func, cargs.first()) else { return Ok(None) };
        if p.segs.len() < 2 || !p.segs.last().is_some_and(|s| self.prog.ref_dispatch.contains_key(s.name.as_str())) {
            return Ok(None);
        }
        let pp = PPath::of(p);
        let q = self.prog.strip_mods_p(&pp);
        let q = q.as_ref().unwrap_or(&pp);
        if q.segs.len() != 2 || q.segs[0].args || !self.prog.traits.contains_key(&q.segs[0].name) {
            return Ok(None);
        }
        let (tr, method) = (&q.segs[0].name, &q.segs[1].name);
        let Some(all) = self.prog.ref_dispatch.get(method.as_str()) else { return Ok(None) };
        let cs: Vec<&crate::program::RefImplFn> = all.iter().filter(|c| c.tr == *tr).collect();
        let (Some(c0), Some(at)) = (cs.first(), self.peek(first)) else { return Ok(None) };
        let st = match (c0.recv, at) {
            (0, t) => t,
            // (a `&mut X` passed for `&self` is reborrowed shared, `&X`: Self is X)
            (1, Ty::Ref(_, i)) | (2, Ty::Ref(true, i)) => *i,
            _ => return Ok(None),
        };
        let Some(f) = self.ref_impl_fn(&cs, method, st) else { return Ok(None) };
        self.check_unsafe_call(f, p.pos)?;
        let (v, vt) = self.expr(first, None)?;
        if vt == Ty::Never {
            return Ok(Some((None, Ty::Never)));
        }
        let Some(v) = v else { return Ok(Some((None, Ty::Never))) };
        let args: Vec<&Expr> = cargs[1..].iter().collect();
        let targs = &p.segs[p.segs.len() - 1].args;
        let tf: Option<&[GArg]> = (!targs.is_empty()).then_some(&targs[..]);
        self.keep_overload.set(Some(f));
        let call_pos = if self.prog.track_caller.contains(&f) { p.pos } else { SP };
        self.call_fn(f, Some((v, vt)), &args, tf, expected, call_pos).map(Some)
    }

    /// `i32::pow(2, 10)` / `Trait::m(&x, a)` / `Ord::cmp(&a, &b)` / `HashMap::from([..])` などを
    /// メソッド呼び出しなどに書き換えたもの (front.rs の Program::prim_method_call。e は `Expr::Call` 全体)
    /// Resolve a method through the receiver's declared type parameter, before its monomorphized
    /// type can select an inherent method with the same name.
    /// A method of a value whose declared type is an associated type of a type parameter (`T::SerializeMap`), on a
    /// struct of the instance that implements several traits with a method of the name: the trait the associated type's
    /// bounds give (`type SerializeMap: SerializeMap<..>`), as rustc takes it (serde_json's `map.end()` of a `Value::Object`,
    /// `SerializeMap::end`, not `SerializeSeq::end` of the same `Compound`)
    pub(crate) fn assoc_bound_method_call(&self, recv: &Expr, method: &str, gargs: &[GArg], margs: &[Expr]) -> Option<Expr> {
        if self.env.params.is_empty() || !self.prog.multi_trait_methods.contains(method) {
            return None;
        }
        let mut g = self.gen_ty(recv, 0)?;
        let mut declared_refs = 0;
        while let Ty::Ref(_, i) = g {
            g = *i;
            declared_refs += 1;
        }
        let Ty::Assoc(a) = g else { return None };
        let Ty::Param(i) = a.base else { return None };
        let gens = &self.prog.sigs.get(self.root as usize)?.generics;
        let (_, pbounds) = gens.get(i as usize)?;
        let mut t = self.peek(recv)?;
        for _ in 0..declared_refs {
            let Ty::Ref(_, inner) = t else { return None };
            t = *inner;
        }
        if !matches!(t, Ty::Struct(_)) {
            return None;
        }
        // (the traits the parameter's bounds name, then the bounds those traits put on the associated type)
        let mut found: Option<(u32, String)> = None;
        for pb in pbounds {
            let head = pb.split('<').next().unwrap_or(pb).trim();
            let Some((key, _)) = self.trait_for_assoc_bound(head) else { continue };
            let Some(abs) = self.prog.assoc_bounds.get(&(key.clone(), a.name.clone())) else { continue };
            for ab in abs {
                let ah = ab.split('<').next().unwrap_or(ab).trim();
                let Some((tr, _)) = self.trait_for_assoc_bound(ah) else { continue };
                if let Some(id) = self.trait_candidate(&format!("{}::{method}", self.ty_key(t)), tr).or_else(|| self.trait_default(tr, method, t)) {
                    if found.as_ref().is_some_and(|(_, f)| f != tr) {
                        return None;
                    }
                    found = Some((id, tr.clone()));
                }
            }
        }
        let (id, tr) = found?;
        let first = self.prog.sigs[id as usize].params.first().copied();
        let takes_ref = matches!(first, Some(Ty::Ref(..))) && first != Some(t);
        let takes_mut = takes_ref && matches!(first, Some(Ty::Ref(true, _)));
        let path = format!("<{} as {tr}>::{method}", self.prog.tn(t));
        let Ok(Expr::Path(q, mut p)) = crate::parse::parse_expr_at(&path, expr_start(recv)) else { return None };
        if let Some(last) = p.segs.last_mut() {
            last.args = gargs.to_vec();
        }
        let mut r = paren(recv.clone());
        for _ in 1..declared_refs.max(1) {
            if declared_refs > 1 {
                r = Expr::Unary("*".into(), Box::new(r), Default::default());
            }
        }
        let a0 = match (takes_ref, declared_refs > 0) {
            (true, false) => Expr::Ref(takes_mut, Box::new(r)),
            (false, true) => Expr::Unary("*".to_string(), Box::new(r), Default::default()),
            _ => r,
        };
        let mut args = vec![a0];
        args.extend(margs.iter().cloned());
        Some(Expr::Call(Box::new(Expr::Path(q, p)), args))
    }

    /// The object's trait name of a type `&..&dyn Tr` (its principal's last segment, as `__dyn_Tr` names its impls)
    fn dyn_ref_principal(t: Ty) -> Option<&'static str> {
        Program::dyn_ref_principal(t)
    }

    /// Whether two types `&..&dyn Tr` are one (Program::same_dyn_ref)
    fn same_dyn_ref(a: Ty, b: Ty) -> bool {
        Program::same_dyn_ref(a, b)
    }

    fn slice_ref_trait_path(&self, sig: &FnSig, receiver: Ty) -> Option<String> {
        let tr = sig.trait_of.as_deref()?;
        let count = self.prog.trait_ngen.get(tr).copied().unwrap_or(1);
        if count <= 1 {
            return Some(tr.to_owned());
        }
        let mut types = vec![None; count];
        types[0] = Some(receiver);
        self.trait_args_from_receiver(sig, &mut types);
        let args = types.into_iter().skip(1).map(|ty| ty.map(|ty| self.prog.tn(ty))).collect::<Option<Vec<_>>>()?;
        Some(format!("{tr}<{}>", args.join(", ")))
    }

    /// A trait's default method of the program's impl for a reference that leaves it out (`impl Tr for &u8 {}` with
    /// Tr's `fn f(&self) -> u8 { 1 }`), where rustc's probe takes it: each step the receiver one deref further, by value
    /// then autoref'd, the first whose type is the method's self (`&&u8` for an `f(&self)` of Self = `&u8`, `&u8` for a
    /// `self` one), unless the referent's own method of the name is at that step or one before (`x.f()` of an `x: &u8`
    /// is `<u8 as Tr>::f(x)` where u8 has an impl, `<&u8 as Tr>::f(&x)` where it has none). The call by its qualified
    /// path, which runs the default for that Self. None where the referent has an impl for a reference of its own with
    /// the name, or two impls' defaults would do
    #[cold]
    #[inline(never)]
    fn ref_impl_default_call(&self, recv: &Expr, rt: Ty, method: &str, gargs: &[GArg], margs: &[Expr]) -> Option<Expr> {
        let cands = self.prog.ref_impl_defaults(method);
        if cands.is_empty() || self.prog.blanket.contains_key(method) {
            return None;
        }
        // The referent under the receiver's references.
        let mut x = rt;
        while let Ty::Ref(_, i) = x {
            x = *i;
        }
        let key = match x {
            p if p.is_int() || p.is_float() || matches!(p, Ty::Bool | Ty::Char) => self.prog.tn(p),
            Ty::Struct(s) if !self.prog.is_placeholder(s) => self.ty_key(x),
            Ty::Dyn(_) => format!("__dyn_{}", Self::dyn_ref_principal(x)?),
            Ty::Slice(_) if matches!(rt, Ty::Ref(_, Ty::Ref(..))) => "__slice".into(),
            _ => return None,
        };
        let slice = matches!(x, Ty::Slice(_));
        let same = |a: Ty, b: Ty| a == b || Self::same_dyn_ref(a, b);
        // (of a trait in scope: two traits of one name in two modules are told apart by it)
        let scope = self.traits_in_scope();
        let visible = |tr: &str| {
            scope.is_none_or(|names| {
                names.iter().any(|name| name == tr) || slice && {
                    let short = tr.rsplit("__").next();
                    !names.iter().any(|name| name.rsplit("__").next() == short)
                }
            }) && (!slice || !self.prog.ref_trait_hidden(tr))
        };
        let mut fits = cands.iter().filter_map(|(pattern, tr)| {
            let Ty::Ref(mutable, _) = *pattern else { return None };
            let receiver = Ty::Ref(mutable, intern(x));
            let matched = if same(*pattern, receiver) {
                *pattern
            } else if slice && self.prog.has_param(*pattern) && self.prog.ref_impl_pat_holds(receiver, tr) {
                receiver
            } else {
                return None;
            };
            visible(tr).then_some((matched, tr))
        });
        let (r, tr) = fits.next()?;
        if fits.any(|candidate| candidate != (r, tr)) {
            return None;
        }
        // (a method of an impl for a reference to x that defines it, of this trait or of another one in scope: the
        // probe's own lookup has it)
        let rk = format!("{key}::__ref_{method}");
        let defined = self.prog.index.get(&rk).into_iter().chain(self.prog.overloads.get(&rk).into_iter().flatten()).any(|&id| {
            (!slice || self.self_fits(id, r))
                && self.prog.sigs[id as usize].impl_trait.as_deref().is_none_or(|t2| t2 == tr || visible(t2))
        });
        if defined {
            return None;
        }
        // (how the default takes self: Self = r by value, or a reference to it)
        let self_mode = |d: u32| -> Option<Option<bool>> {
            let ds = &self.prog.sigs[d as usize];
            if !ds.has_self || ds.generics.first().is_none_or(|g| g.0 != "Self") {
                return None;
            }
            match ds.params.first()? {
                Ty::Param(0) => Some(None),
                Ty::Ref(m, Ty::Param(0)) => Some(Some(*m)),
                _ => None,
            }
        };
        let at = |mode: Option<bool>, st: Ty| match mode {
            Some(m) => Ty::Ref(m, intern(st)),
            None => st,
        };
        let d = self.trait_default(tr, method, r)?;
        let sp = at(self_mode(d)?, r);
        // (the referent's own default of an impl of its, `impl Tr for u8 {}`, or the object's method, at its self)
        let own_default = match x {
            Ty::Struct(s) => self.prog.impl_default_method(s, method),
            Ty::Dyn(_) => {
                // (the principal's method or a supertrait's, which the object has too; an impl for the object itself
                // is the object's own)
                let principal = Self::dyn_ref_principal(x)?;
                if self.prog.index.contains_key(&format!("{key}::{method}")) {
                    return None;
                }
                let (first, _) = self.prog.traits.iter().find(|(t, _)| t.rsplit("::").next() == Some(principal))?;
                let mut todo = vec![first.as_str()];
                let mut seen = Vec::new();
                let mut found = None;
                while let Some(t) = todo.pop() {
                    if seen.contains(&t) {
                        continue;
                    }
                    seen.push(t);
                    found = found.or_else(|| self.prog.traits.get(t).into_iter().flatten().copied().find(|&d| self.prog.names[d as usize].rsplit("::").next() == Some(method)));
                    todo.extend(self.prog.trait_supers.get(t).into_iter().flatten().map(|s| s.as_str()));
                }
                found
            }
            p => self.prog.prim_impls.iter().filter(|(pt, _)| *pt == p).find_map(|(_, t2)| self.trait_default(t2, method, p)),
        };
        let own_self = match own_default {
            Some(o) => Some(at(self_mode(o)?, x)),
            None => None,
        };
        let own_at = |t: Ty| self.own_method_at(x, t, method) || own_self.is_some_and(|o| same(o, t));
        let (mut t, mut k) = (rt, 0usize);
        loop {
            for (step, autoref) in [(t, None), (Ty::Ref(false, intern(t)), Some(false)), (Ty::Ref(true, intern(t)), Some(true))] {
                if own_at(step) {
                    return None;
                }
                if !same(step, sp) {
                    continue;
                }
                let mut a0 = recv.clone();
                for _ in 0..k {
                    a0 = Expr::Paren(Box::new(Expr::Unary("*".into(), Box::new(a0), Default::default())));
                }
                if let Some(m) = autoref {
                    a0 = Expr::Ref(m, Box::new(a0));
                }
                let trait_path = if slice { self.slice_ref_trait_path(&self.prog.sigs[d as usize], r)? } else { tr.to_owned() };
                let Ok(Expr::Path(q, mut p)) = crate::parse::parse_expr_at(&format!("<{} as {trait_path}>::{method}", self.prog.tn(r)), expr_start(recv)) else { return None };
                if let Some(last) = p.segs.last_mut() {
                    last.args = gargs.to_vec();
                }
                let mut args = vec![a0];
                args.extend(margs.iter().cloned());
                return Some(Expr::Call(Box::new(Expr::Path(q, p)), args));
            }
            let Ty::Ref(_, i) = t else { return None };
            t = *i;
            k += 1;
        }
    }

    /// The method of an impl for a reference to an object (`impl Tr for &dyn Tr`, `__dyn_Tr::__ref_m`) whose self is
    /// rt, the receiver's type as it is: the call by its qualified path, `<&dyn Tr as Tr>::m(recv, ..)`. With the trait
    /// named, only that trait's
    #[cold]
    #[inline(never)]
    fn dyn_ref_impl_call(&self, recv: &Expr, rt: Ty, method: &str, gargs: &[GArg], margs: &[Expr]) -> Option<Expr> {
        let principal = Self::dyn_ref_principal(rt)?;
        let f = format!("__dyn_{principal}::__ref_{method}");
        let &first = self.prog.index.get(&f)?;
        let named = self.explicit_trait.as_ref().filter(|(m, _)| m == method).map(|(_, tr)| tr.as_str());
        let group: Vec<u32> = std::iter::once(first).chain(self.prog.overloads.get(&f).into_iter().flatten().copied()).filter(|&c| {
            let sg = &self.prog.sigs[c as usize];
            sg.has_self && named.is_none_or(|n| sg.impl_trait.as_deref().is_some_and(|it| it.split('<').next().unwrap_or(it).trim().rsplit("::").next() == n.rsplit("::").next()))
        }).collect();
        let at = |t: Ty| group.iter().copied().find(|&c| self.prog.sigs[c as usize].params.first().is_some_and(|&p| Self::same_dyn_ref(p, t)));
        // (the probe's steps, each the receiver one deref further, by value then autoref'd: `(&&x).f()` of an `x: &dyn
        // Tr` takes the impl's `f(&self)` at `&&dyn Tr`; the object's own method (the vtable's) where its self is the
        // step's type comes first. With the trait named, the receiver as it is only)
        let object_self = |t: Ty| {
            let Ty::Ref(_, Ty::Dyn(_)) = t else { return false };
            self.prog.traits.iter().find(|(tr, _)| tr.rsplit("::").next() == Some(principal)).is_some_and(|(_, ds)| {
                ds.iter().any(|&d| self.prog.names[d as usize].rsplit("::").next() == Some(method) && matches!(self.prog.sigs[d as usize].params.first(), Some(Ty::Ref(..))))
            })
        };
        let (mut t, mut k, mut hit) = (rt, 0usize, None);
        while hit.is_none() {
            if let Some(c) = at(t) {
                hit = Some((c, k, None));
            } else if named.is_some() || object_self(t) {
                return None;
            } else if let Some(c) = at(Ty::Ref(false, intern(t))) {
                hit = Some((c, k, Some(false)));
            } else if let Some(c) = at(Ty::Ref(true, intern(t))) {
                hit = Some((c, k, Some(true)));
            } else {
                let Ty::Ref(_, i) = t else { return None };
                t = *i;
                k += 1;
            }
        }
        let (c, k, autoref) = hit?;
        let sg = &self.prog.sigs[c as usize];
        let (st, tr) = (sg.self_ty?, sg.impl_trait.as_deref()?);
        let Ok(Expr::Path(q, mut p)) = crate::parse::parse_expr_at(&format!("<{} as {tr}>::{method}", self.prog.tn(st)), expr_start(recv)) else { return None };
        if let Some(last) = p.segs.last_mut() {
            last.args = gargs.to_vec();
        }
        let mut a0 = recv.clone();
        for _ in 0..k {
            a0 = Expr::Paren(Box::new(Expr::Unary("*".into(), Box::new(a0), Default::default())));
        }
        if let Some(m) = autoref {
            a0 = Expr::Ref(m, Box::new(a0));
        }
        let mut args = vec![a0];
        args.extend(margs.iter().cloned());
        Some(Expr::Call(Box::new(Expr::Path(q, p)), args))
    }

    /// Preserve an extension method available on the written reference to a type parameter.
    /// A method that only the concrete receiver provides cannot participate in the generic lookup.
    fn generic_blanket_ref_call(&self, recv: &Expr, method: &str, gargs: &[GArg], margs: &[Expr]) -> Option<Expr> {
        let prog = self.prog;
        if !self.user_code || self.env.params.is_empty() || self.explicit_trait.is_some() || !prog.blanket.contains_key(method) {
            return None;
        }
        let Ty::Ref(mutable, referent) = self.gen_ty(recv, 0)? else { return None };
        let Ty::Param(index) = *referent else { return None };
        let generics = &prog.sigs.get(self.root as usize)?.generics;
        let (name, bounds) = generics.get(index as usize)?;
        let actual = self.env.params.iter().find(|(param, _)| param == name)?.1;
        if prog.holds_placeholder(actual, 0) || self.peek(recv)? != Ty::Ref(mutable, intern(actual)) {
            return None;
        }
        let declarations = prog.fns_named(method)?;
        let traits = || declarations.iter().filter_map(|&id| {
            let signature = &prog.sigs[id as usize];
            signature.trait_of.as_deref().filter(|_| signature.has_self).map(|owner| (id, owner))
        });
        let (_, first) = traits().next()?;
        if !traits().any(|(_, owner)| owner != first)
            || super::bound_method_candidates(prog, bounds, method).next().is_some()
        {
            return None;
        }

        let rigid = Ty::Struct(prog.placeholder(self.root, index as u32, name, bounds));
        let reference = Ty::Ref(mutable, intern(rigid));
        if let Some(implementations) = prog.ref_dispatch.get(method)
            && matches!(self.ref_impl_walk(implementations, reference, method, Some(index as usize), 1), Some((_, 0, None)))
        {
            return None;
        }
        let mut candidates = traits().filter(|&(id, owner)| {
            let signature = &prog.sigs[id as usize];
            matches!(signature.params.first(), Some(Ty::Ref(m, Ty::Param(0))) if *m == mutable)
                && self.traits_in_scope().is_none_or(|scope| scope.iter().any(|name| name == owner))
                && prog.associated_trait_in_scope(owner)
                && prog.blanket_bounds.contains_key(owner)
                && prog.tdb.select_rigid(prog, rigid, owner, &[]).is_some_and(|(clause, _)| matches!(clause.self_ty, Some(Ty::Param(_))))
        });
        let (_, owner) = candidates.next()?;
        if candidates.any(|(_, other)| other != owner) {
            return None;
        }

        let source = prog.dyn_src(actual, "")?;
        let Expr::Path(q, mut path) = crate::parse::parse_expr_at(
            &format!("<{source} as {owner}>::{method}"), expr_start(recv),
        ).ok()? else { return None };
        path.segs.last_mut()?.args = gargs.to_vec();
        let args = std::iter::once(recv.clone()).chain(margs.iter().cloned()).collect();
        Some(Expr::Call(Box::new(Expr::Path(q, path)), args))
    }

    fn bound_method_call(&self, recv: &Expr, method: &str, gargs: &[GArg], margs: &[Expr], sequence_wrapper: bool) -> Option<Expr> {
        if self.env.params.is_empty() { return None; }
        let declared_param = || -> Option<String> {
            if !self.prog.num_trait_methods.contains(method) && !self.prog.bound_inherent_methods.contains(method) && !self.prog.multi_blanket_methods.contains(method) { return None; }
            let mut g = self.gen_ty(recv, 0)?;
            while let Ty::Ref(_, i) = g {
                g = *i;
            }
            let Ty::Param(i) = g else { return None };
            self.prog.sigs.get(self.root as usize)?.generics.get(i as usize).map(|g| g.0.clone())
        };
        let param_name = match strip_paren(recv) { Expr::Path(None, p) => ident_of(p), _ => None };
        let direct = param_name.and_then(|n| self.generic_args.iter().find(|a| a.0 == n)
            .filter(|_| self.scopes.iter().rposition(|s| s.iter().any(|v| v.0 == n)) == Some(0)));
        let declared = direct.map(|d| d.1.clone()).or_else(declared_param)?;
        let t = self.env.params.iter().find(|p| p.0 == declared)?.1;
        let mut actual = self.peek(recv)?;
        let mut references = 0;
        while actual != t {
            let Ty::Ref(_, inner) = actual else { return None };
            actual = *inner;
            references += 1;
        }
        let by_ref = references != 0;
        let adjusted = || {
            let mut r = paren(recv.clone());
            for _ in 1..references { r = Expr::Unary("*".into(), Box::new(r), Default::default()); }
            r
        };
        // The written bound chooses the method even when the concrete struct supplies
        // an inherent method with the same name or implements multiple traits with it.
        let struct_method = matches!(t, Ty::Struct(s) if self.prog.multi_trait_methods.contains(method)
            || self.prog.bound_inherent_methods.contains(method) && self.prog.self_method(s, method).is_some());
        // (or str / a slice behind the reference, `q: &Q` with `Q = str`, by a blanket impl of the bound's trait: Self is
        // Q, the str, as the bound says, not the `&str` the method's lookup would take for it (equivalent's
        // `q.equivalent(k)` of `Q: ?Sized + Equivalent<K>`))
        // (and a struct behind it that has no method of the name of its own (`Q = String`): the blanket impl's, Self
        // the String, not the `&String` the lookup would take, whose `K: Borrow<&String>` does not hold)
        let unsized_ref = by_ref && (matches!(t, Ty::Str | Ty::Slice(_)) || matches!(t, Ty::Struct(sid) if self.prog.self_method(sid, method).is_none()));
        // A bound can be implemented for a reference to a sequence or its wrapper.
        let bound_on_reference = matches!(t, Ty::Ref(..))
            && (sequence_wrapper || matches!(self.strip_refs(t), Ty::Slice(_) | Ty::Array(..) | Ty::Unit));
        // (a reference the parameter is, `x: T` with `T = &u32`, and a name two traits declare: the bound's trait, by
        // its impl for the reference, not a blanket impl of the other trait the lookup would take for the referent
        // (quote's `ToTokens for &T` beside syn's `impl<T: ToTokens> Spanned for T`))
        let ref_multi = !bound_on_reference && matches!(t, Ty::Ref(..)) && self.prog.multi_blanket_methods.contains(method);
        // A reference supplied for a type parameter can also expose a built-in method of its referent.
        let ref_inherent = matches!(t, Ty::Ref(..)) && self.explicit_trait.is_none()
            && Program::std_inherent(self.strip_refs(t), method);
        // (a bound of a trait whose blanket impls are told apart by the trait's arguments: the bound's arguments choose
        // the impl, not the first that holds for the type (`l: impl IntoResettable<Str>` with `l = &str`, beside
        // `impl<I: Into<String>> IntoResettable<String> for I` and `impl<I: Into<Str>> IntoResettable<Str> for I`))
        let targ_blanket = self.prog.sigs.get(self.root as usize).is_some_and(|s| {
            s.generics.iter().any(|(g, bs)| {
                *g == declared
                    && bs.iter().any(|b| {
                        b.contains('<')
                            && self.prog.impl_targs.get(b.split('<').next().unwrap_or(b).trim())
                                .is_some_and(|es| es.iter().filter(|e| matches!(e.0, Ty::Param(_))).nth(1).is_some())
                    })
            })
        });
        // (a fn pointer, and a name two traits declare that both have a blanket impl for it: the bound's trait's
        // (clap_builder's `impl<F: Fn(&str) -> Result<T, E>, ..> TypedValueParser for F` beside `impl<T, P:
        // TypedValueParser<Value = T>> AnyValueParser for P`, both with `parse_ref`))
        let fn_multi = matches!(t, Ty::Fn(_)) && self.prog.multi_blanket_methods.contains(method);
        // (a reference the parameter is, `t: T` with `T = &u8`, the bound's trait implemented for that reference itself
        // (`u8::__ref_f`): its method, `<&u8 as Tr>::f(&t)`, not the referent's own that the lookup takes first for a
        // `&u8` (`x.f()` is `<u8 as Tr>::f(x)`, or an inherent `S::f(&self)` of a `&S`))
        let ref_own = match t {
            Ty::Ref(_, x) if x.is_int() || x.is_float() || matches!(*x, Ty::Bool | Ty::Char) => Some(self.prog.tn(*x)),
            Ty::Ref(_, Ty::Struct(s)) if !self.prog.is_placeholder(*s) => Some(self.ty_key(Ty::Struct(*s))),
            // (and an object's, `impl Tr for &dyn Tr`'s `__dyn_Tr::__ref_f`)
            Ty::Ref(_, Ty::Dyn(_)) => Self::dyn_ref_principal(t).map(|p| format!("__dyn_{p}")),
            _ => None,
        }
        .filter(|key| self.prog.index.contains_key(&format!("{key}::__ref_{method}"))
            // (or the trait's default, where the impl for the reference leaves the method out: `impl Tr for &u8 {}`)
            || self.prog.ref_impl_defaults(method).iter().any(|&(r, _)| r == t || Self::same_dyn_ref(r, t)));
        if !(targ_blanket || bound_on_reference || ref_multi || fn_multi || ref_inherent || t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char | Ty::Unit) || struct_method || unsized_ref || ref_own.is_some()) {
            return None;
        }
        let gens = &self.prog.sigs.get(self.root as usize)?.generics;
        for (g, bounds) in gens {
            if *g != declared {
                continue;
            }
            for b in bounds {
                let tr = b.split('<').next().unwrap_or(b).trim();
                // The return target is part of AsRef's identity. A custom AsRef of
                // &[E] for a different target cannot implement this built-in bound.
                if method == "as_ref" && tr == "AsRef" && !self.prog.user_traits.contains(tr)
                    && gargs.is_empty() && margs.is_empty()
                    && self.explicit_trait.as_ref().is_none_or(|(name, trait_name)| name != method || trait_name == tr)
                    && let slice @ Ty::Slice(_) = self.strip_refs(t)
                    && let Some((_, targets)) = crate::ast_summary::bound_args(b)
                    && let [target] = targets.as_slice()
                    && self.resolve_body_ty(target).ok() == Some(slice)
                {
                    return self.as_ref_rewrite(recv, Some(Ty::Ref(false, intern(slice))));
                }
                // (the blanket impl's method, named with the bound's trait arguments as this instance has them:
                // `<str as Equivalent<String>>::equivalent`)
                if unsized_ref {
                    let prog = self.prog;
                    let blanket = prog.fns_named(method).is_some_and(|fs| {
                        fs.iter().any(|&c| {
                            let bs = &prog.sigs[c as usize];
                            matches!(bs.self_ty, Some(Ty::Param(_)))
                                && matches!(bs.params.first(), Some(Ty::Ref(false, _)))
                                && bs.impl_trait.as_deref().is_some_and(|it| it.split('<').next().unwrap_or(it).trim() == tr)
                        })
                    });
                    let gn: Vec<&str> = gens.iter().map(|g| g.0.as_str()).collect();
                    let inst: Vec<Ty> = gens.iter().map(|g| self.env.params.iter().find(|p| p.0 == g.0).map_or(Ty::Unit, |p| p.1)).collect();
                    let Some(bt) = blanket.then(|| crate::traits::instantiate_bound(prog, b, &gn, &inst)).flatten() else { continue };
                    let Ok(Expr::Path(q, mut p)) = crate::parse::parse_expr(&format!("<{} as {bt}>::{method}", prog.tn(t))) else { continue };
                    if let Some(last) = p.segs.last_mut() {
                        last.args = gargs.to_vec();
                    }
                    let mut args = vec![adjusted()];
                    args.extend(margs.iter().cloned());
                    return Some(Expr::Call(Box::new(Expr::Path(q, p)), args));
                }
                // (the impl's method, or the trait's default when the impl leaves it out: `<u16 as S0>::scaled`; of the
                // bound's supertraits too, `T: Child` with `trait Child: Base` and Base's method)
                let mut trs: Vec<String> = vec![tr.to_string()];
                let mut k = 0;
                while k < trs.len() && trs.len() < 16 {
                    for sup in self.prog.trait_supers.get(trs[k].as_str()).into_iter().flatten() {
                        let sup = sup.split('<').next().unwrap_or(sup).trim().to_string();
                        if !trs.contains(&sup) {
                            trs.push(sup);
                        }
                    }
                    k += 1;
                }
                let Some((id, tr)) = trs.iter().find_map(|tr| {
                    // (the impl for this reference: of `impl Tr for &S<u8>` and `.. for &S<u16>`, the receiver's)
                    let ref_id = ref_own.as_ref().and_then(|key| {
                        self.trait_candidate_where(&format!("{key}::__ref_{method}"), tr, |c| {
                            let sg = &self.prog.sigs[c as usize];
                            sg.self_ty.is_some_and(|st| Self::same_dyn_ref(st, t) || self.prog.match_ty_exact(st, t, &mut vec![None; sg.generics.len()]))
                        })
                    })
                    .or_else(|| {
                        ref_own.as_ref()?;
                        self.prog.ref_impl_defaults(method).iter().any(|(r, t2)| t2 == tr && (*r == t || Self::same_dyn_ref(*r, t)))
                            .then(|| self.trait_default(tr, method, t)).flatten()
                    });
                    let others = targ_blanket || bound_on_reference || ref_multi || fn_multi || ref_inherent || struct_method || unsized_ref
                        || t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char | Ty::Unit);
                    let id = if ref_id.is_some() || (ref_own.is_some() && !others) {
                        ref_id
                    } else if bound_on_reference {
                        let forwarded = matches!(t, Ty::Ref(_, Ty::Ref(..))) && self.prog.ref_impls_of.contains_key(tr);
                        forwarded.then(|| self.ref_blanket_fn(t, method, Some(tr))).flatten()
                            .or_else(|| self.prog.trait_fn_for(tr, method, t))
                    } else if ref_inherent {
                        self.ref_blanket_fn(t, method, Some(tr)).or_else(|| self.trait_default(tr, method, t))
                    } else {
                        self.trait_candidate(&format!("{}::{method}", self.ty_key(t)), tr).or_else(|| {
                            if self.prog.blanket_traits.contains(tr) {
                                self.prog.trait_fn_for(tr, method, t)
                            } else {
                                None
                            }
                        }).or_else(|| self.trait_default(tr, method, t))
                    };
                    // (the trait's declaration, for how it takes self: the impl is the one the bound's arguments name)
                    let id = id.or_else(|| {
                        targ_blanket.then(|| self.prog.traits.get(tr.as_str())?.iter().copied()
                            .find(|&d| self.prog.names[d as usize].rsplit("::").next().and_then(|n| n.split('#').next()) == Some(method))).flatten()
                    });
                    id.map(|id| (id, tr.as_str()))
                }) else {
                    continue;
                };
                let sig = &self.prog.sigs[id as usize];
                let first = sig.params.first().copied();
                // A by-value receiver of `impl<E> Trait for &mut [E]` is still the declared `Self`.
                let takes_ref = matches!(first, Some(Ty::Ref(..))) && first != sig.self_ty && first != Some(t);
                let takes_mut = takes_ref && matches!(first, Some(Ty::Ref(true, _)));
                if method == "clone" && takes_mut && matches!(self.peek(recv), Some(Ty::Ref(false, _))) {
                    continue;
                }
                // (at the receiver: an error of the call (a bound of the method's) is the method call's)
                let bound = if b.contains('<') && b.split('<').next().unwrap_or(b).trim() == tr {
                    let names: Vec<_> = gens.iter().map(|g| g.0.as_str()).collect();
                    let types: Vec<_> = gens.iter().map(|g| self.env.params.iter().find(|p| p.0 == g.0).map_or(Ty::Unit, |p| p.1)).collect();
                    crate::traits::instantiate_bound(self.prog, b, &names, &types)
                } else { None };
                // (`self` by value of a `&T`, the trait implemented for references (`impl<T: ?Sized + Tr> Tr for &T`):
                // rustc's by-value step on the receiver's type takes the reference as Self, not T, whose own method
                // would move out of it (quote's spanned.rs `self.into_token_stream()` of `self: &T`, T = TokenStream,
                // whose `into_token_stream(self)` is its own))
                let self_is_ref = by_ref && references == 1 && !takes_ref && sig.has_self
                    && matches!(self.peek(recv), Some(Ty::Ref(false, _)))
                    && self.prog.ref_impls_of.get(tr).is_some_and(|impls| {
                        impls.iter().any(|(m, bs)| !m && bs.iter().all(|b| b == "?Sized" || b.split('<').next().unwrap_or(b).trim() == tr))
                    });
                let self_name = if self_is_ref { format!("&{}", self.prog.tn(t)) } else { self.prog.tn(t) };
                let path = format!("<{self_name} as {}>::{method}", bound.as_deref().unwrap_or(tr));
                let Ok(Expr::Path(q, mut p)) = crate::parse::parse_expr_at(&path, expr_start(recv)) else { continue };
                // (the call's own type arguments: `x.m::<u8>()`)
                if let Some(last) = p.segs.last_mut() {
                    last.args = gargs.to_vec();
                }
                let r = adjusted();
                // (`&self` / `&mut self` of a value: borrowed as the method takes it; `self` of a `&T`: the value)
                let a0 = match (takes_ref, by_ref) {
                    (true, false) => Expr::Ref(takes_mut, Box::new(r)),
                    (false, true) if !self_is_ref => Expr::Unary("*".to_string(), Box::new(r), Default::default()),
                    _ => r,
                };
                let mut args = vec![a0];
                args.extend(margs.iter().cloned());
                return Some(Expr::Call(Box::new(Expr::Path(q, p)), args));
            }
        }
        None
    }

    /// `<Q as Tr>::m(a, b..)` with Q a builtin type (a slice, an array, `str`, a primitive) and Tr one of std's traits
    /// the program has no impl of for Q (the builtin ones: `<[u8] as PartialOrd<[u8]>>::partial_cmp`): the block
    /// `{ let __q: &Q = a; __q.m(b..) }`, a's form (`&Q`, `&mut Q`, `Q`) as it is passed, so a coerces to Q's
    /// reference as rustc's call does (`&Bytes` derefs to `&[u8]`) and the method is Q's (#265)
    /// The module path before the trait of `<Q as a::Tr>::m` is one the program may have: none, std's, core's, the
    /// crate's, one a `use` names, a module of the program's items, or, in a source with modules, one through which a
    /// `use` may re-export the trait (`mod m { pub use std::clone::Clone; }`: a `use` names the trait or a later
    /// segment). `<X as missing::Clone>::clone` names no module (rustc's E0433), so it is not std's trait, also beside
    /// `use std::clone::Clone;` in a source without modules
    pub(crate) fn trait_prefix_known(&self, p: &Path) -> bool {
        let n = p.segs.len().saturating_sub(2);
        let Some(head) = p.segs[..n].first() else { return true };
        let name = head.name.as_str();
        matches!(name, "std" | "core" | "alloc" | "crate" | "self" | "super")
            || self.prog.use_names.contains(name)
            || self.prog.has_mods && p.segs[1..=n].iter().any(|s| self.prog.use_names.contains(s.name.as_str()))
            || self.prog.index.keys().any(|k| k.strip_prefix(name).is_some_and(|r| r.starts_with("::")))
    }

    pub(crate) fn builtin_ufcs(&self, q: &crate::parse::Ty, p: &Path, first: &Expr, rest: &[Expr]) -> Option<Expr> {
        // (`<[u8]>::get_unchecked(s, ..mid)` / `<str>::len(s)`: an inherent method of a slice, array or `str` by its
        // path, which no impl of the program's gives: the method call on the first argument as a `&Q`, as above
        // (zerocopy's `SplitByteSlice for &[u8]`))
        // (`<*const T>::cast(next)` / `<*mut u8>::add(p, 1)`: a raw pointer's own method by the pointer type, which no
        // impl of the program's gives: `{ let __q: *const T = next; __q.cast() }`, so a reference coerces to the
        // pointer as rustc's call coerces it (ash's `push_next`))
        if let (crate::parse::Ty::Ptr(..), [m]) = (q, &p.segs[..]) {
            if self.callee(&Expr::Path(Some(Box::new(q.clone())), p.clone())).is_some() {
                return None;
            }
            let text = format!("{first:?}{rest:?}");
            let qn = (0..).map(|i| format!("__ufcs_p{i}")).find(|n| !text.contains(n.as_str())).unwrap_or_default();
            let bind = crate::parse::Stmt::Let(crate::parse::Pat::Ident(false, false, qn.clone(), None), Some(q.clone()), Some(first.clone()), None, Default::default());
            let span = crate::parse::Span { start: p.pos, at: p.pos };
            let call = Expr::MethodCall(Box::new(crate::acg::path_expr(&qn)), m.name.clone(), m.args.clone(), rest.to_vec(), span);
            return Some(Expr::Block(None, false, crate::parse::Block { stmts: vec![bind, crate::parse::Stmt::Expr(call, false)], spos: Default::default() }));
        }
        // (only a slice, array or `str` written as such: no other `<T>::m` is resolved here)
        let builtin = match q {
            crate::parse::Ty::Slice(_) | crate::parse::Ty::Array(..) => true,
            crate::parse::Ty::Path(None, qp) => matches!(&qp.segs[..], [s] if s.name == "str"),
            _ => false,
        };
        if let ([m], true) = (&p.segs[..], builtin) {
            let qt = self.parse_ty(q).ok()?;
            // (a trait's method of the name does not hide std's own one of `[T]` / `str`: rustc's path probe takes the
            // inherent method first, `<[u8]>::len(s)` beside object's `impl<T: Read + Seek> ReadCacheOps for T`)
            let std_own = matches!(qt, Ty::Slice(_) | Ty::Str) && crate::program::Program::std_inherent(qt, &m.name);
            let callee = self.callee(&Expr::Path(Some(Box::new(q.clone())), p.clone()));
            if !matches!(qt, Ty::Slice(_) | Ty::Str | Ty::Array(..)) || callee.is_some_and(|(_, s)| !(std_own && (s.trait_of.is_some() || s.impl_trait.is_some()))) {
                return None;
            }
            let none = crate::parse::Seg { name: String::new(), args: vec![], fn_args: None, text: String::new() };
            return Some(self.ufcs_block(q, &none, m, p.pos, first, rest));
        }
        let [.., tr, m] = &p.segs[..] else { return None };
        let std_trait = matches!(
            tr.name.as_str(),
            "PartialEq" | "PartialOrd" | "Ord" | "Hash" | "Debug" | "Display" | "Clone" | "ToString" | "AsRef" | "AsMut" | "Borrow" | "ToOwned"
                | "Iterator" | "IntoIterator" | "LowerHex" | "UpperHex" | "Binary" | "Octal"
        );
        if !std_trait || self.prog.user_traits.iter().any(|t| t.rsplit("::").next() == Some(tr.name.as_str())) || !self.trait_prefix_known(p) {
            return None;
        }
        let qt = self.parse_ty(q).ok()?;
        let builtin = matches!(qt, Ty::Slice(_) | Ty::Array(..) | Ty::Str | Ty::Bool | Ty::Char) || qt.is_int() || qt.is_float();
        // A derived impl has no method body in the function table: `<X as PartialEq>::eq(&a, &b)`, `<X as
        // Hash>::hash(&x, &mut h)` and `<X as Ord>::max(a, b)` of a derive's trait are the method call, as for Debug's
        // `fmt` (not of a type that names a placeholder: in a body checked with placeholders, `<PutBack<Fuse<I>> as
        // Clone>::clone(&x)` is what the where clause `PutBack<Fuse<I>>: Clone` made of `x.clone()`, and the method
        // call would be made of it again, a cycle that overflowed the stack)
        let derived = matches!(qt, Ty::Struct(_))
            && !self.prog.names_placeholder(qt, 0)
            && matches!(
                (tr.name.as_str(), m.name.as_str(), rest.len()),
                ("Debug", "fmt", 1)
                    | ("PartialEq", "eq" | "ne", 1)
                    | ("PartialOrd", "partial_cmp" | "lt" | "le" | "gt" | "ge", 1)
                    | ("Ord", "cmp" | "max" | "min", 1)
                    | ("Hash", "hash", 1)
                    | ("Clone", "clone", 0)
            )
            // (or a comparison impl with trait arguments, `impl<T> PartialEq<T> for X`, whose method by the bare
            // trait's path is X's with X: the operator)
            && (self.prog.implements(qt, &tr.name)
                || match tr.args.as_slice() {
                    [] => self.prog.compares_with_self(qt, &tr.name),
                    [crate::parse::GArg::Ty(r)] => self.parse_ty(r).is_ok_and(|r| self.prog.compares_with(qt, r, &tr.name)),
                    _ => false,
                });
        if !(builtin || derived) || self.callee(&Expr::Path(Some(Box::new(q.clone())), p.clone())).is_some() {
            return None;
        }
        Some(self.ufcs_block(q, tr, m, p.pos, first, rest))
    }

    /// A qualified method on a generic object instance uses the selected trait's vtable slot.
    #[cold]
    pub(crate) fn dyn_ufcs(&mut self, q: &crate::parse::Ty, p: &Path, first: &Expr, rest: &[Expr]) -> R<Option<&'static Expr>> {
        let Some((call, declaration)) = self.dyn_ufcs_of(q, p, first, rest) else { return Ok(None) };
        if let Some(id) = declaration {
            self.check_unsafe_call(id, p.pos)?;
        }
        let call = self.keep_expr(call);
        if let Some(id) = declaration
            && let Some(trait_name) = self.prog.sigs[id as usize].trait_of.as_ref()
            && let method @ Expr::MethodCall(..) = tail_only(strip_paren(call))
        {
            self.explicit_traits.insert(method as *const Expr as usize, trait_name.clone());
        }
        Ok(Some(call))
    }

    fn dyn_ufcs_of(&self, q: &crate::parse::Ty, p: &Path, first: &Expr, rest: &[Expr]) -> Option<(Expr, Option<u32>)> {
        let [.., tr, m] = &p.segs[..] else { return None };
        // Check what the written type parameter became in this instance.
        let crate::parse::Ty::Path(None, qp) = q else { return None };
        let [parameter] = qp.segs.as_slice() else { return None };
        if !self.generic_args.iter().any(|a| a.0 == parameter.name)
            && !self.prog.sigs.get(self.root as usize).is_some_and(|sg| sg.generics.iter().any(|g| g.0 == parameter.name))
        {
            return None;
        }
        if !matches!(self.peek(first), Some(Ty::Ref(..))) {
            return None;
        }
        let Ty::Dyn(object) = self.parse_ty(q).ok()? else { return None };
        let base = crate::types::dyn_autos(object).0.trim();
        let principal = base.split('<').next()?.trim();
        let same_trait = |name: &str| name == tr.name || name.rsplit("__").next() == Some(tr.name.as_str());
        let matches_method = |id: u32| {
            self.prog.sigs[id as usize].has_self
                && self.prog.sigs[id as usize].trait_of.as_deref().is_some_and(same_trait)
                && self.prog.names[id as usize].rsplit("::").next() == Some(m.name.as_str())
        };
        let declaration = if same_trait(principal) {
            // A direct generic trait has to name the same instantiation.
            let compact = |text: &str| text.chars().filter(|c| !c.is_whitespace()).collect::<String>();
            let args = |text: &str| text.find('<').map(|at| compact(&text[at..])).unwrap_or_default();
            if !tr.args.is_empty() && args(&tr.text) != args(base) {
                return None;
            }
            self.prog.traits.get(principal).into_iter().flatten().copied().find(|&id| matches_method(id))
        } else {
            // The vtable already includes the supertrait's methods. A supertrait with
            // type arguments also needs those arguments matched before dispatch.
            if !tr.args.is_empty() {
                return None;
            }
            let methods = self.prog.dyn_methods(principal);
            let mut candidates = methods.into_iter().filter(|&id| {
                matches_method(id) && self.prog.sigs[id as usize].generics.len() == 1
            });
            match (candidates.next(), candidates.next()) {
                (Some(id), None) => Some(id),
                _ => return None,
            }
        };
        Some((self.ufcs_block(q, tr, m, p.pos, first, rest), declaration))
    }

    /// `S::clone(&guard)` / `S::eq(&a, &b)` of a trait S derives (no fn of that name, which a derive does not make):
    /// as `<S as Clone>::clone(..)`, the method call on the argument as a `&S`, so a guard or Box derefs to S (#265)
    pub(crate) fn derived_ufcs(&self, func: &Expr, p: &Path, first: &Expr, rest: &[Expr]) -> Option<Expr> {
        let [ty, m] = &p.segs[..] else { return None };
        let tr = match m.name.as_str() {
            "clone" => "Clone",
            "hash" => "Hash",
            "eq" | "ne" => "PartialEq",
            "partial_cmp" | "lt" | "le" | "gt" | "ge" => "PartialOrd",
            "cmp" => "Ord",
            _ => return None,
        };
        if p.global || !self.prog.struct_index.contains_key(ty.name.as_str()) || self.callee(func).is_some() || self.prog.fn_by_p(&PPath::of(p), self.self_sid).is_some() {
            return None;
        }
        let q = crate::parse::Ty::Path(None, Path { call_origin: None, global: false, segs: vec![ty.clone()], pos: p.pos });
        let tr = crate::parse::Seg { name: tr.to_string(), args: vec![], fn_args: None, text: tr.to_string() };
        Some(self.ufcs_block(&q, &tr, m, p.pos, first, rest))
    }

    /// `{ let __q: &Q = a; (*__q).m(b..) }` (a's form, `&Q` / `&mut Q` / `Q`, as it is passed); a comparison's other
    /// operand as `&Rhs` too, and `==` / `<` .. for `eq` / `lt` ..
    pub(crate) fn ufcs_block(&self, q: &crate::parse::Ty, tr: &crate::parse::Seg, m: &crate::parse::Seg, pos: crate::parse::Pos, first: &Expr, rest: &[Expr]) -> Expr {
        let ann = match self.peek(first) {
            Some(Ty::Ref(mt, _)) => crate::parse::Ty::Ref(None, mt, Box::new(q.clone())),
            _ => q.clone(),
        };
        use crate::parse::{Pat, Stmt};
        let span = crate::parse::Span { start: pos, at: pos };
        let by_ref = matches!(ann, crate::parse::Ty::Ref(..));
        let bind = |n: &str, t: crate::parse::Ty, e: &Expr| Stmt::Let(Pat::Ident(false, false, n.to_string(), None), Some(t), Some(e.clone()), None, Default::default());
        // (with nothing bound, the expression alone: not a block, whose end would drop a temporary it borrows)
        let fin = |mut stmts: Vec<Stmt>| match &stmts[..] {
            [Stmt::Expr(_, false)] => match stmts.pop() {
                Some(Stmt::Expr(e, _)) => paren(e),
                _ => unreachable!(),
            },
            _ => Expr::Block(None, false, crate::parse::Block { stmts, spos: Default::default() }),
        };
        // (names no argument mentions: a later argument's own `__q` must not be the binding of the first)
        let text = format!("{first:?}{rest:?}");
        let fresh = |base: &str| (0..).map(|i| format!("{base}{i}")).find(|n| !text.contains(n.as_str())).unwrap_or_default();
        let (qn, on) = (fresh("__ufcs_q"), fresh("__ufcs_o"));
        let (qn, on) = (qn.as_str(), on.as_str());
        // (an argument `&Q`, or a reference that reaches Q by derefs (`&Box<S>`, a guard's), needs no binding to
        // coerce it: it is used in place as `*e` / `**e`, so a temporary it borrows lives to the end of the call's
        // statement, `S::clone(&make_s())`, as in rustc's call)
        let unary = |x: Expr| Expr::Unary("*".to_string(), Box::new(Expr::Paren(Box::new(x))), Default::default());
        let reach = |e: &Expr, t: &crate::parse::Ty| -> Option<Expr> {
            let (Some(Ty::Ref(_, a)), Ok(b)) = (self.peek(e), self.parse_ty(t)) else { return None };
            let (mut a, mut place) = (*a, unary(e.clone()));
            for _ in 0..4 {
                if a == b {
                    return Some(place);
                }
                a = match a {
                    // (`&&s` for a `&S`: the reference's deref, as the call's coercion takes it)
                    Ty::Box(i) | Ty::Ref(_, i) if !i.is_fat() && !matches!(i, Ty::Str | Ty::Slice(_) | Ty::Dyn(_)) => *i,
                    // (a Deref to a sized target, as a place's deref takes one; `Deref<Target = [u8]>` is bound)
                    Ty::Struct(sid) => match self.prog.method(sid, "deref").map(|d| self.prog.sigs[d as usize].ret) {
                        Some(Ty::Ref(_, i)) if !self.prog.has_param(*i) && !i.is_fat() && !matches!(i, Ty::Str | Ty::Slice(_) | Ty::Dyn(_)) => *i,
                        _ => return None,
                    },
                    _ => return None,
                };
                place = unary(place);
            }
            None
        };
        let mut q_place = if by_ref { reach(first, q) } else { None };
        // (a later argument that names the first's local, `<S as Clone>::clone_from(&mut x, { x = 2; &y })`: the first
        // is bound, so its loan is held over the others, as rustc's call holds it (E0506))
        let borrowed = match strip_paren(first) {
            Expr::Ref(_, x) => &**x,
            x => x,
        };
        if q_place.is_some() && crate::acg::borrowck::root_local(borrowed).is_some_and(|n| rest.iter().any(|a| crate::acg::borrowck::mentions(a, n))) {
            q_place = None;
        }
        let cmp = matches!((tr.name.as_str(), m.name.as_str()), ("PartialEq", "eq" | "ne") | ("PartialOrd", "partial_cmp" | "lt" | "le" | "gt" | "ge") | ("Ord", "cmp"));
        let rhs = match tr.args.first() {
            Some(crate::parse::GArg::Ty(t)) => t.clone(),
            _ => q.clone(),
        };
        let o_place = if cmp && by_ref && rest.len() == 1 { reach(&rest[0], &rhs) } else { None };
        // (the arguments in their order: when the other operand is bound, the first is bound before it)
        if cmp && by_ref && rest.len() == 1 && o_place.is_none() {
            q_place = None;
        }
        let use_q = || match &q_place {
            Some(p) => Expr::Ref(false, Box::new(p.clone())),
            None => crate::acg::path_expr(qn),
        };
        let deref_q = || match &q_place {
            Some(p) => p.clone(),
            None => Expr::Unary("*".to_string(), Box::new(crate::acg::path_expr(qn)), Default::default()),
        };
        let mut stmts = if q_place.is_some() { vec![] } else { vec![bind(qn, ann, first)] };
        let mut margs = rest.to_vec();
        // (a comparison's other operand as `&Rhs`, Rhs the trait's argument or Q: `&[u8; 2]` coerces to `&[u8]`)
        if cmp && by_ref && rest.len() == 1 {
            let deref_o = match &o_place {
                Some(p) => p.clone(),
                None => {
                    stmts.push(bind(on, crate::parse::Ty::Ref(None, false, Box::new(rhs.clone())), &rest[0]));
                    Expr::Unary("*".to_string(), Box::new(crate::acg::path_expr(on)), Default::default())
                }
            };
            let use_o = match &o_place {
                Some(p) => Expr::Ref(false, Box::new(p.clone())),
                None => crate::acg::path_expr(on),
            };
            // (`==` / `<` ..: a slice has no `eq` / `lt` method of its own)
            let op = match m.name.as_str() {
                "eq" => Some("=="),
                "ne" => Some("!="),
                "lt" => Some("<"),
                "le" => Some("<="),
                "gt" => Some(">"),
                "ge" => Some(">="),
                _ => None,
            };
            if let Some(op) = op {
                let b = Expr::Binary(op.to_string(), Box::new(deref_q()), Box::new(deref_o), span);
                stmts.push(Stmt::Expr(b, false));
                return fin(stmts);
            }
            margs = vec![use_o];
        }
        // (`<str as fmt::Debug>::fmt(s, f)`: the trait the path names, whatever fmt trait the impl around it is, as
        // `fmt::Debug::fmt(s, f)` is: `{:?}` of s, written into f)
        let h = match tr.name.as_str() {
            "Display" => "__exr_display_fmt",
            "Debug" => "__exr_debug_fmt",
            _ => "",
        };
        if m.name == "fmt" && rest.len() == 1 && !h.is_empty() && self.prog.index.contains_key(h) {
            let arg = Expr::Ref(false, Box::new(Expr::Paren(Box::new(if by_ref { use_q() } else { Expr::Ref(false, Box::new(crate::acg::path_expr(qn))) }))));
            stmts.push(Stmt::Expr(Expr::Call(Box::new(crate::acg::path_expr(h)), vec![arg, rest[0].clone()]), false));
            return fin(stmts);
        }
        // (`(*__q).m(..)`: the receiver Q, so the method is Q's impl, not one for `&Q`)
        let recv = if by_ref { Expr::Paren(Box::new(deref_q())) } else { crate::acg::path_expr(qn) };
        let call = Expr::MethodCall(Box::new(recv), m.name.clone(), m.args.clone(), margs, span);
        stmts.push(Stmt::Expr(call, false));
        fin(stmts)
    }

    /// Call a standard byte-slice I/O implementation with its original `&mut Self` argument.
    fn slice_io_ufcs(&self, tr: &str, method: &str, first: &Expr, rest: &[Expr]) -> Option<Expr> {
        if !matches!(tr, "Read" | "BufRead" | "Write") || self.prog.user_traits.contains(tr) {
            return None;
        }
        let is_receiver = |ty| matches!(ty, Ty::Ref(true, Ty::Ref(mutable, Ty::Slice(Ty::U8))) if *mutable == (tr == "Write"));
        if !self.peek(first).is_some_and(is_receiver) {
            // `&mut *pin` in an AsyncRead shim is a reference to the pinned slice, not to the Pin's pointer field.
            let Expr::Ref(true, value) = strip_paren(first) else { return None };
            let Expr::Unary(op, pin, _) = strip_paren(value) else { return None };
            let Ty::Struct(sid) = self.peek(pin)? else { return None };
            let base = self.prog.base_of(sid);
            if op != "*" || self.prog.structs[base as usize].name != "Pin" || !self.prog.is_prelude_ty(Ty::Struct(sid))
                || !self.prog.structs[sid as usize].args.first().copied().is_some_and(is_receiver)
            {
                return None;
            }
        }
        let name = format!("__slice::__ref_{method}");
        let id = self.trait_candidate_where(&name, tr, |id| {
            self.prog.item_of[id as usize].is_some_and(|i| i >= self.prog.prelude_from)
                && self.prog.sigs[id as usize].params.first().copied().is_some_and(is_receiver)
        })?;
        if self.prog.overloads.contains_key(&name) {
            self.keep_overload.set(Some(id));
        }
        Some(Expr::Call(Box::new(path_expr(&self.prog.names[id as usize])), std::iter::once(first).chain(rest).cloned().collect()))
    }

    /// Whether a trait path call receives the object whose vtable supplies this method.
    /// A further reference, as in `Tr::m(&d)` for `d: &dyn Tr`, can have its own blanket impl.
    fn ufcs_vtable_receiver(&self, tr: &str, method: &str, first: &Expr) -> bool {
        let (arg, object) = match self.peek(first) {
            Some(t @ Ty::Ref(_, Ty::Dyn(obj))) | Some(t @ Ty::Box(Ty::Dyn(obj))) => (t, obj),
            _ => return false,
        };
        let object = crate::types::dyn_autos(object).0.split('<').next().unwrap_or("").trim();
        self.prog.dyn_methods(object).into_iter().any(|id| {
            let sig = &self.prog.sigs[id as usize];
            sig.has_self && self.prog.names[id as usize].rsplit_once("::") == Some((tr, method))
                && match (sig.params.first(), arg) {
                    (Some(Ty::Ref(mutable, _)), Ty::Ref(actual, _)) => !mutable || actual,
                    (Some(Ty::Box(_)), Ty::Box(_)) => true,
                    _ => false,
                }
        })
    }

    pub(crate) fn prim_method_call(&self, e: &Expr) -> Option<Expr> {
        let Expr::Call(func, cargs) = e else { return None };
        let Expr::Path(qself, p) = &**func else { return None };
        if cargs.is_empty() || qself.is_some() {
            return None;
        }
        if !self.const_fn && let [receiver, subscript] = cargs.as_slice()
            && let Some(mutable) = self.prog.std_index_call(p)
            && matches!(self.peek(receiver), Some(Ty::Ref(m, Ty::Slice(_) | Ty::Array(..))) if m || !mutable)
            // An explicit `[T]: Index<I>` bound can supply its own Output for an abstract I.
            && self.peek(subscript).is_none_or(|key| !self.prog.is_placeholder_ty(key) || self.prog.is_slice_index_placeholder(key))
        {
            let span = crate::parse::Span { start: p.pos, at: p.pos };
            let index = Expr::Index(Box::new(receiver.clone()), Box::new(subscript.clone()), span);
            return Some(Expr::Ref(mutable, Box::new(index)));
        }
        // (`std::fmt::Write::write_str(&mut s, ..)`: as `Write::write_str(&mut s, ..)`, the trait's last two segments,
        // as the type inference reads it)
        if let Some(k) = self.prog.std_trait_path_skip(p) {
            let tail = crate::parse::Path { call_origin: None, global: false, segs: p.segs[k..].to_vec(), pos: p.pos };
            return self.prim_method_call(&Expr::Call(Box::new(Expr::Path(None, tail)), cargs.clone()));
        }
        // `Trait::m(&x, a)` / `crate::m::Trait::m(..)` (self を取るユーザ trait のメソッド): `x.m(a)` に
        {
            let pp = PPath::of(p);
            let q = self.prog.strip_mods_p(&pp);
            let q = q.as_ref().unwrap_or(&pp);
            if q.segs.len() == 2 && q.segs.iter().all(|s| !s.args) {
                let tr = q.segs[0].name.clone();
                let ms = q.segs[1].name.clone();
                if let Some((first, rest)) = cargs.split_first() && let Some(call) = self.slice_io_ufcs(&tr, &ms, first, rest) {
                    return Some(call);
                }
                let keep_path = if self.prog.has_user_blanket_impl(&tr) {
                    !self.ufcs_vtable_receiver(&tr, &ms, &cargs[0])
                } else {
                    self.prog.trait_method_shares_builtin_name(&tr, &ms) && self.peek(&cargs[0]).is_some_and(|t| {
                        let t = self.strip_refs(t);
                        t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char | Ty::Str | Ty::Slice(_) | Ty::Array(..))
                    })
                };
                // (and under a `where Self: Tr<T>` of a trait whose impls differ in its arguments: path_call_by_self_bound.
                // Not with a `&dyn Tr<T>` receiver, which the method call's vtable answers)
                if keep_path || (self.path_call_by_self_bound(&tr, &ms) && !self.ufcs_vtable_receiver(&tr, &ms, &cargs[0])) {
                    return None;
                }
                if let Some(ds) = self.prog.traits.get(&tr) {
                    let selfm = ds
                        .iter()
                        .any(|&d| self.prog.sigs[d as usize].has_self && self.prog.names[d as usize].rsplit("::").next() == Some(ms.as_str()));
                    // (not an operator's, whose method takes self by value: `BitAnd::bitand(&a, b)` is `(&a) & (b)`,
                    // the impl for `&A`, not `a.bitand(b)`)
                    let op_trait = matches!(tr.as_str(), "Add" | "Sub" | "Mul" | "Div" | "Rem" | "BitAnd" | "BitOr" | "BitXor" | "Shl" | "Shr" | "Neg" | "Not");
                    if selfm && !op_trait && !matches!(tr.as_str(), "Ord" | "PartialOrd" | "PartialEq" | "Eq") {
                        let mut args = cargs.iter();
                        let a0 = args.next()?;
                        let rest: Vec<Expr> = args.cloned().collect();
                        // (std's Pointer, which the compiler writes itself, `fmt::Pointer::fmt(&r, f)`: the method call with the
                        // trait named (radix_fmt_method); its receiver keeps its `&`, as `Pointer::fmt(&rr, f)` of a `&&u8`
                        // writes rr itself, not *rr)
                        let std_fmt = ms == "fmt" && tr == if self.prog.traits.contains_key("__p_Pointer") { "__p_Pointer" } else { "Pointer" };
                        // (and a trait with an impl for references to a type parameter keeps it, as ufcs_ref_recv
                        // writes it: `Tr::m(&x)` is `(&x).m()`, whose probe makes Self x's type, as the path call's
                        // Self is, also of a `&mut X` coerced to `&Self` (#144))
                        let ref_tr = self.prog.ref_impls_of.contains_key(tr.as_str());
                        // (but `Tr::m(&mut x)` of a `&mut self` method, x a place of a struct (no reference, Box or dyn):
                        // `x.m()`, whose autoref makes Self x's type all the same, and whose receiver is the place x,
                        // borrowed for the call (serde's `MapAccess::next_value_seed(&mut __map, ..)` beside its `impl
                        // MapAccess for &mut A`: `(&mut __map)` was a temporary whose loan the result kept))
                        let kind = self.prog.trait_recv_kind(&tr, &ms).flatten();
                        let place_recv = match strip_paren(a0) {
                            Expr::Ref(m, e) if ref_tr && kind == Some(*m) && is_place_expr(e) => {
                                matches!(self.peek(e), Some(Ty::Struct(sid)) if self.prog.structs[sid as usize].placeholder.is_none()
                                    && !matches!(self.prog.structs[self.prog.base_of(sid) as usize].name.as_str(), "Rc" | "Arc" | "Pin" | "Ref" | "RefMut"))
                                    .then(|| paren((**e).clone()))
                            }
                            _ => None,
                        };
                        let recv = match a0 {
                            _ if place_recv.is_some() => place_recv.unwrap(),
                            _ if ref_tr => crate::ast_infer::ufcs_ref_recv(a0, kind),
                            // (`Pow::pow(&b, 2u8)` beside `impl Pow<u8> for &Big`: Self is `&Big`, ufcs_keeps_ref)
                            Expr::Ref(..) if self.prog.ufcs_keeps_ref(&tr, &ms) => paren(a0.clone()),
                            // (`Display::fmt(&id[..], f)`: a range index is unsized, a place only behind its `&`)
                            Expr::Ref(_, e) if !std_fmt && !matches!(strip_paren(e), Expr::Index(_, ix, _) if matches!(**ix, Expr::Range(..))) => paren((**e).clone()),
                            _ => paren(a0.clone()),
                        };
                        // (the path call's Self, the first argument's type less the `&` of a `&self` / `&mut self` method,
                        // a reference to a number or a struct: `Tr::f(&x)` of an `x: &u8`, or `Tr::h(x)` of a `self` one.
                        // Its impl's method by the qualified path, `<&u8 as Tr>::f(&x)`, not the referent's that the method
                        // call would reach, and E0277 there where no impl is for the reference (a trait of the program's
                        // without blanket impls, whose impls decide it))
                        let path_self = || match (self.prog.trait_recv_kind(&tr, &ms), self.peek(a0)) {
                            (Some(Some(_)), Some(Ty::Ref(_, i))) => Some(*i),
                            (Some(None), a) => a,
                            _ => None,
                        };
                        // (the trait's default for the reference st, where its impl leaves the method out, `impl Tr for
                        // &S {}`: the impl's own fns are `S::__ref_m`, key the referent's)
                        let ref_default = |st: Ty, key: &str| self.prog.ref_impl_defaults(&ms).iter().any(|(r, t)| *t == tr && (*r == st || Self::same_dyn_ref(*r, st)))
                            && self.trait_candidate(&format!("{key}::__ref_{ms}"), &tr).is_none();
                        // (of an object, `Tr::f(&x)` of an `x: &dyn Tr` with `impl Tr for &dyn Tr`: that impl's)
                        if !ref_tr && !std_fmt
                            && let Some(st @ Ty::Ref(_, Ty::Dyn(_))) = path_self()
                            && let Some(principal) = Self::dyn_ref_principal(st)
                            && (self.trait_candidate_where(&format!("__dyn_{principal}::__ref_{ms}"), &tr, |c| {
                                self.prog.sigs[c as usize].self_ty.is_some_and(|x| Self::same_dyn_ref(x, st))
                            }).is_some() || ref_default(st, &format!("__dyn_{principal}")))
                            && let Ok(Expr::Path(q, qp)) = crate::parse::parse_expr_at(&format!("<{} as {tr}>::{ms}", self.prog.tn(st)), expr_start(a0))
                        {
                            return Some(Expr::Call(Box::new(Expr::Path(q, qp)), cargs.clone()));
                        }
                        if !ref_tr && !std_fmt && self.prog.user_traits.contains(&tr) && !self.prog.blanket_traits.contains(&tr) && !self.prog.has_user_blanket_impl(&tr)
                            && let Some(st @ Ty::Ref(_, i)) = path_self()
                            && (i.is_int() || i.is_float() || matches!(*i, Ty::Bool | Ty::Char) || matches!(*i, Ty::Struct(sid) if self.prog.structs[sid as usize].placeholder.is_none()))
                            && !self.prog.has_param(st)
                            && (matches!(*i, Ty::Struct(_)) || !self.prog.implements(st, &tr) || self.trait_candidate(&format!("{}::__ref_{ms}", self.prog.tn(*i)), &tr).is_some()
                                || ref_default(st, &self.ty_key(*i)))
                        {
                            // (a struct's impl for the reference: the method call with the `&` kept, `(&s).f()`, the trait named;
                            // the trait's default where the impl has none of the name, by the qualified path below)
                            if matches!(*i, Ty::Struct(_)) && self.prog.implements(st, &tr) && !ref_default(st, &self.ty_key(*i)) {
                                return Some(Expr::MethodCall(Box::new(paren(a0.clone())), ms, vec![], rest, crate::parse::Span::default()));
                            }
                            // (at the argument, where rustc's E0277 is)
                            if let Ok(Expr::Path(q, qp)) = crate::parse::parse_expr_at(&format!("<{} as {tr}>::{ms}", self.prog.tn(st)), expr_start(a0)) {
                                return Some(Expr::Call(Box::new(Expr::Path(q, qp)), cargs.clone()));
                            }
                        }
                        // (Self the referent, `Tr::f(x)` of an `x: &S` beside `impl Tr for &S {}`: S's impl by the
                        // qualified path, not the reference's default that the method call with Tr named would reach)
                        if !ref_tr && !std_fmt && self.prog.user_traits.contains(&tr)
                            && let Some(st) = path_self().filter(|&st| !matches!(st, Ty::Ref(..) | Ty::Dyn(_)) && !self.prog.has_param(st))
                            && self.prog.ref_impl_defaults(&ms).iter().any(|(r, t)| *t == tr && matches!(r, Ty::Ref(_, i) if **i == st))
                            && self.trait_candidate(&format!("{}::__ref_{ms}", self.ty_key(st)), &tr).is_none()
                            && self.prog.implements(st, &tr)
                            && let Ok(Expr::Path(q, qp)) = crate::parse::parse_expr_at(&format!("<{} as {tr}>::{ms}", self.prog.tn(st)), expr_start(a0))
                        {
                            return Some(Expr::Call(Box::new(Expr::Path(q, qp)), cargs.clone()));
                        }
                        // (a primitive receiver with an impl of this trait: `<u32 as Tr>::m(&x)`, which a builtin
                        // method of the same name (`to_string`) cannot take over as `x.m()` would let it)
                        if let Some(t) = self.peek(&recv).map(|t| self.strip_refs(t)).filter(|_| !std_fmt) {
                            // (`It::iter(s)` with s: &[u8] and `impl It for [u8]`: that impl's, not the slice's own
                            // `iter`, which `s.iter()` is)
                            // (only for an impl for `[T]` / `str` itself: `impl Tr for &[u8]` is the reference's)
                            if matches!(t, Ty::Slice(_) | Ty::Str) && crate::program::Program::std_inherent(t, &ms) {
                                // (this trait's, among the impls of the name's other traits)
                                let own = self.prog.prim_self_method(t, &ms).and_then(|id| self.trait_candidate(&self.prog.names[id as usize], &tr));
                                // (or `impl Tr for &[u8]`'s (`__slice::__ref_m`): `<&[u8] as Tr>::m`)
                                let rf = if matches!(t, Ty::Slice(_)) { self.trait_candidate(&format!("__slice::__ref_{ms}"), &tr) } else { None };
                                // (with both, Self is the first argument's type, less the `&` of a `&self` method:
                                // `Tr::iter(&s)` is the impl for `&[u8]`, `Tr::iter(s)` the one for `[u8]`)
                                let by_ref = own.or(rf).is_some_and(|id| matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(..))));
                                let self_ty = self.peek(a0).and_then(|ta| match ta {
                                    Ty::Ref(_, i) if by_ref => Some(*i),
                                    _ if by_ref => None,
                                    _ => Some(ta),
                                });
                                let amp = match (own, rf, self_ty) {
                                    (_, Some(_), Some(Ty::Ref(_, Ty::Slice(_)))) => Some("&"),
                                    (Some(_), _, _) => Some(""),
                                    (None, Some(_), _) => Some("&"),
                                    _ => None,
                                };
                                if let Some(amp) = amp {
                                    if let Ok(Expr::Path(q, qp)) = crate::parse::parse_expr(&format!("<{amp}{} as {tr}>::{ms}", self.prog.tn(t))) {
                                        return Some(Expr::Call(Box::new(Expr::Path(q, qp)), cargs.clone()));
                                    }
                                }
                            }
                            if t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char) {
                                let key = format!("{}::{ms}", self.ty_key(t));
                                if self.trait_candidate(&key, &tr).is_some() {
                                    if let Ok(Expr::Path(q, qp)) = crate::parse::parse_expr(&format!("<{} as {tr}>::{ms}", self.prog.tn(t))) {
                                        return Some(Expr::Call(Box::new(Expr::Path(q, qp)), cargs.clone()));
                                    }
                                }
                                // (`A::m(&0.0f32)` taking A's default, beside another trait's `f32::m`: not `x.m()`, which
                                // would reach that one; the path call keeps the trait. Not Display / Debug's `fmt` of a number,
                                // which the compiler writes itself, beside the prelude's `impl LowerHex for u32`: the method
                                // call with the trait named, as fmt_method takes it)
                                if !(ms == "fmt" && matches!(tr.as_str(), "Display" | "Debug"))
                                    && self.prog.index.get(&key).is_some_and(|&i| self.prog.sigs[i as usize].impl_trait.as_deref().is_some_and(|it| it.split('<').next().unwrap_or(it).trim() != tr)) {
                                    return None;
                                }
                            }
                            // (a struct with this trait's impl and another trait's method of the same name: the path call,
                            // whose dispatch takes the named trait's impl, not `x.m()`, which may reach the other one:
                            // `io::BufRead::consume(c, n)` beside tokio's `impl AsyncBufRead for Cursor<T>`'s `consume`)
                            if let Ty::Struct(sid) = t {
                                let key = format!("{}::{ms}", self.prog.structs[self.prog.base_of(sid) as usize].name);
                                let other = |i: &u32| self.prog.sigs[*i as usize].impl_trait.as_deref().is_some_and(|it| it.split('<').next().unwrap_or(it).trim() != tr);
                                if self.trait_candidate(&key, &tr).is_some()
                                    && (self.prog.index.get(&key).is_some_and(other) || self.prog.overloads.get(&key).is_some_and(|os| os.iter().any(other)))
                                {
                                    return None;
                                }
                            }
                        }
                        return Some(Expr::MethodCall(Box::new(recv), ms, vec![], rest, crate::parse::Span::default()));
                    }
                }
            }
        }
        if p.segs.len() != 2 {
            return None;
        }
        let ty = p.segs[0].name.as_str();
        // `HashMap::from([(1, 2), ..])`: 配列を vec![..] にして `from(Vec)` を呼ぶ
        if p.segs[1].name == "from"
            && matches!(ty, "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet" | "VecDeque" | "BinaryHeap")
            && cargs.len() == 1
        {
            if let Expr::Array(es) = &cargs[0] {
                return Some(Expr::Call(func.clone(), vec![vec_of(es)]));
            }
        }
        // `Ord::cmp(&a, &b)` / `PartialOrd::partial_cmp(..)` / `PartialEq::eq(..)`: メソッド呼び出しの形に
        if matches!(ty, "Ord" | "PartialOrd" | "PartialEq" | "Eq") && cargs.len() == 2 {
            let m = &p.segs[1].name;
            // (`PartialEq::eq(a, b)` / `ne` of a string, a slice, a scalar or a type whose PartialEq is derived, `a: &str`
            // (equivalent's `PartialEq::eq(self, key.borrow())` with `Q = str`, `u32` or a derived `Id`): `a == b`. Both
            // arguments are references (`&Self`, `&Rhs`), and `&A == &B` compares as `A == B`; these types have no
            // method `eq` here)
            let no_eq = |t: Ty| {
                t.is_int() || t.is_float() || matches!(t, Ty::Str | Ty::Slice(_) | Ty::Bool | Ty::Char) || matches!(t, Ty::Struct(sid) if self.prog.method(sid, "eq").is_none())
            };
            // (std's PartialEq only: not a trait of the program's of one of these names, whose `eq` is its own)
            let std_trait = ty == "PartialEq" && !self.prog.user_traits.iter().any(|t| t.rsplit("::").next() == Some(ty));
            if std_trait && matches!(m.as_str(), "eq" | "ne") && self.peek(&cargs[0]).is_some_and(|t| matches!(t, Ty::Ref(..)) && no_eq(self.strip_refs(t))) {
                let op = if m == "eq" { "==" } else { "!=" };
                return Some(Expr::Binary(op.into(), Box::new(paren(cargs[0].clone())), Box::new(paren(cargs[1].clone())), crate::parse::Span::default()));
            }
            let (generics, span) = if ty == "Ord" && matches!(m.as_str(), "min" | "max") {
                (p.segs[1].args.clone(), crate::parse::Span { start: p.pos, at: p.pos })
            } else {
                (vec![], crate::parse::Span::default())
            };
            return Some(Expr::MethodCall(Box::new(paren(cargs[0].clone())), m.clone(), generics, vec![cargs[1].clone()], span));
        }
        // (`U::from(x)` in a generic fn with `U: From<u8>`: U's instance, when it is a number and x a number std
        // converts to it losslessly; a program's own `impl From<Code> for u32` is called as written)
        if Ty::prim(ty).is_none() && p.segs[1].name == "from" && cargs.len() == 1 {
            // (not a parameter whose bounds give `from` through another trait and no From: num-traits'
            // `T::from(BITS)` with `T: PrimInt` is NumCast's, an Option)
            let bounds = self.prog.sigs.get(self.root as usize).and_then(|s| s.generics.iter().find(|g| g.0 == ty));
            let other_from = bounds.map(|g| &g.1).is_some_and(|bs| !bs.is_empty() && !bs.iter().any(|b| self.prog.bound_implies(b, &["From"], false, 0)));
            if let Some(&(_, t)) = self.env.params.iter().rev().find(|(n, _)| n == ty).filter(|_| !other_from) {
                if (t.is_int() || t.is_float()) && self.peek(&cargs[0]).is_some_and(|a| crate::program::prim_from(a, t)) {
                    return Some(paren(Expr::Cast(Box::new(paren(cargs[0].clone())), ty_named(&self.prog.tn(t)))));
                }
            }
        }
        // (`Self::is_nan(self)` in an impl for a number type: std's inherent method only, as below. Not in a trait's
        // default method, whose `Self` is any type of the trait's: `Self::count_ones(self)` there is the trait's)
        let self_prim = ty == "Self";
        // (`root`: the fn being lowered, the one a closure is in, and an inlined callee's own while it is expanded)
        if self_prim && self.prog.sigs.get(self.root as usize).is_some_and(|s| s.trait_of.is_some()) {
            return None;
        }
        let t = if self_prim { self.env.self_ty.filter(|t| t.is_int() || t.is_float())? } else { Ty::prim(ty)? };
        if t == Ty::Char || t == Ty::Bool {
            return None;
        }
        let ms = p.segs[1].name.as_str();
        // (`Self::from(x)` goes on to the number's own From below: a number x is the widening cast)
        if self_prim && ms != "from" && !crate::acg::p8_misc::prim_builtin(t, ms) {
            return None;
        }
        let pp = PPath::of(p);
        // `i64::from(7u32)` / `u32::from('a')`: 数値への変換はキャスト (広げる変換だけが書ける)
        // (also beside the program's `impl From<J> for f64`, for a number: a program cannot implement From of a
        // number for a number, E0117; and `Self::from(block_size)` in an impl for a number, by the number's own From
        // impls: cipher's `impl SeekNum for i32`, beside the prelude's `From<NonZero<i32>>`)
        let num_arg = || {
            cargs.len() == 1
                && self.peek(&cargs[0]).is_some_and(|a| a.is_int() || a.is_float() || matches!(a, Ty::Bool | Ty::Char))
                && self.trait_candidate(&format!("{}::from", if self_prim { self.prog.tn(t) } else { ty.to_string() }), "From").is_some()
        };
        if ms == "from" && cargs.len() == 1 && if self_prim { num_arg() } else { self.prog.fn_by_p(&pp, self.self_sid).is_none() || num_arg() || self.prog.prim_from_is_std(ty) } {
            let a0 = &cargs[0];
            return Some(paren(Expr::Cast(Box::new(paren(a0.clone())), ty_named(&self.prog.tn(t)))));
        }
        if self_prim && ms == "from" {
            return None;
        }
        if ms.starts_with("from") || ms.starts_with("try_from") || ms == "default" || ms == "new" {
            return None;
        }
        // (the program's own `T::m` stays as written, unless it is a trait impl's method and std has an inherent one of
        // the name, which a path reaches first: `impl Float for f32 { fn classify(self) -> FpCategory {
        // Self::classify(self) } }` (num-traits) calls f32's)
        if let Some(id) = self.prog.fn_by_p(&pp, self.self_sid) {
            if !(self.prog.sigs[id as usize].impl_trait.is_some() && crate::acg::p8_misc::prim_builtin(t, ms)) {
                return None;
            }
        } else if !self_prim && !crate::acg::p8_misc::prim_builtin(t, ms) {
            // A blanket impl can provide an associated function on a primitive.
            // Resolve its trait arguments from the call, as for an explicit qualified path.
            let scope = self.traits_in_scope();
            let mut candidates = self.prog.blanket_bounds.iter().filter_map(|(trait_name, bounds)| {
                if !self.prog.tdb.user.contains(trait_name) || scope.is_some_and(|scope| !scope.contains(trait_name)) {
                    return None;
                }
                let matches = self.prog.traits.get(trait_name)?.iter().any(|&id| {
                    let sig = &self.prog.sigs[id as usize];
                    !sig.has_self && sig.params.len() == cargs.len() && self.prog.names[id as usize].rsplit("::").next() == Some(ms)
                });
                if !matches || !blanket_impls_hold(self.prog, t, bounds, &mut vec![], &mut vec![]) {
                    return None;
                }
                Some((trait_name, *self.prog.trait_ngen.get(trait_name)?))
            });
            if let (Some((trait_name, parameters)), None) = (candidates.next(), candidates.next()) {
                let args = if parameters > 1 { format!("<{}>", vec!["_"; parameters - 1].join(", ")) } else { String::new() };
                let path = format!("<{ty} as {trait_name}{args}>::{ms}");
                if let Ok(Expr::Path(q, mut path)) = crate::parse::parse_expr(&path) {
                    path.pos = p.pos;
                    return Some(Expr::Call(Box::new(Expr::Path(q, path)), cargs.clone()));
                }
            }
            // (a default fn of a program's trait t implements, the impl not overriding it: the path call reaches it as it
            // is (`f64::int_pow_fast_path(e, 5)`, minimal-lexical), not as a method of its first argument; never one of
            // std's builtin names, which `i32::abs(x)` names first whatever trait has an `abs`)
            let default = self.prog.traits.iter().any(|(tr, ids)| {
                ids.iter().any(|&d| self.prog.sigs[d as usize].has_body && self.prog.names[d as usize].rsplit("::").next() == Some(ms)) && self.prog.implements(t, tr)
            });
            if default {
                return None;
            }
        }
        let mut args = cargs.iter();
        let a0 = args.next()?;
        let rest: Vec<Expr> = args.cloned().collect();
        // (リテラルは型を付ける: `i32::pow(2, 10)` の 2 は i32)
        let recv = if matches!(a0, Expr::Lit(_, _)) { paren(Expr::Cast(Box::new(a0.clone()), ty_named(&self.prog.tn(t)))) } else { paren(a0.clone()) };
        Some(Expr::MethodCall(Box::new(recv), ms.to_string(), vec![], rest, crate::parse::Span::default()))
    }
}

/// The literal of decimal digits (negated when neg) is in the integer type t's range
pub(crate) fn lit_fits(t: Ty, digits: &str, neg: bool) -> bool {
    // (the digits that fit any value of the width, as most literals do, need no parse: up to 2 for 8 bits ..)
    let (bits, short) = match t {
        Ty::I8 | Ty::U8 => (8, 2),
        Ty::I16 | Ty::U16 => (16, 4),
        Ty::I32 | Ty::U32 => (32, 9),
        Ty::I64 | Ty::U64 | Ty::Isize | Ty::Usize => (64, 18),
        Ty::I128 | Ty::U128 => (128, 38),
        _ => return true,
    };
    if digits.len() <= short {
        return true;
    }
    // (u128's range is what parses)
    let Ok(n) = digits.parse::<u128>() else { return false };
    if t.signed() {
        let max = (1u128 << (bits - 1)) - 1;
        if neg { n <= max + 1 } else { n <= max }
    } else {
        // (a negated unsigned literal is another error, E0600)
        neg || bits == 128 || n <= (1u128 << bits) - 1
    }
}

/// An integer literal without a suffix (`3`, `-3`)
pub(crate) fn is_int_lit(e: &Expr) -> bool {
    match strip_paren(e) {
        Expr::Lit(t, _) => t.starts_with(|c: char| c.is_ascii_digit()) && !t.contains('.') && !t.contains(['i', 'u']) && !t.contains('e'),
        Expr::Unary(op, x, _) => op == "-" && is_int_lit(x),
        _ => false,
    }
}

fn dyn_pointer_target(mut ty: Ty) -> Option<&'static str> {
    while let Ty::Ref(_, pointee) | Ty::Box(pointee) = ty {
        ty = *pointee;
    }
    match ty {
        Ty::Dyn(text) => Some(text),
        _ => None,
    }
}

/// An integer literal with no type suffix, by the literal's own parse (`3`, `-3`, `0xfe`; not `1u8`, nor `1f32`,
/// which is_int_lit takes)
pub(crate) fn is_unsuffixed_int_lit(e: &Expr) -> bool {
    match strip_paren(e) {
        Expr::Lit(t, _) => matches!(super::lit::lit(t), Some(Lit::Int(i)) if i.suffix().is_empty()),
        Expr::Unary(op, x, _) => op == "-" && is_unsuffixed_int_lit(x),
        _ => false,
    }
}

/// An unsuffixed float literal (`5.0`, `1e3`, `-2.5`)
pub(crate) fn is_float_lit(e: &Expr) -> bool {
    match strip_paren(e) {
        Expr::Lit(t, _) => {
            t.starts_with(|c: char| c.is_ascii_digit()) && !t.starts_with("0x") && !t.starts_with("0b") && !t.starts_with("0o") && (t.contains('.') || t.contains(['e', 'E'])) && !t.contains("f32") && !t.contains("f64")
        }
        Expr::Unary(op, x, _) => op == "-" && is_float_lit(x),
        _ => false,
    }
}

/// `Box::new(..)` (also `std::boxed::Box::new(..)`), in parentheses or not
pub(super) fn is_box_new(e: &Expr) -> bool {
    match e {
        Expr::Paren(x) => is_box_new(x),
        Expr::Call(f, _) => matches!(&**f, Expr::Path(None, p) if p.segs.len() >= 2 && p.segs[p.segs.len() - 2].name == "Box" && p.segs[p.segs.len() - 1].name == "new"),
        _ => false,
    }
}

/// Whether an `async` block's body e uses the local n only so that the block holds it by reference: Some(true) where
/// every use borrows a place of it (`&n`, `&mut n.f[i]`) or is a method's receiver (`n.len()`, which the capture
/// analysis tells from `self` by value), Some(false) with no use, None where a use may move it (by value: `for x in n`,
/// `n + ..`, an argument, in a `move` closure or a macro's arguments)
fn async_block_borrows(e: &Expr, n: &str) -> Option<bool> {
    fn place(e: &Expr, n: &str) -> bool {
        match e {
            Expr::Path(None, p) => p.segs.len() == 1 && p.segs[0].name == n,
            Expr::Field(x, ..) | Expr::Index(x, ..) | Expr::Paren(x) => place(x, n),
            Expr::Unary(op, x, _) => op == "*" && place(x, n),
            _ => false,
        }
    }
    fn walk(e: &Expr, n: &str, seen: &mut bool, depth: u32) -> bool {
        if depth > 256 {
            return false;
        }
        let mut ok = true;
        match e {
            Expr::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == n => return false,
            Expr::Closure(true, ..) => return !crate::ast_closure::free_vars(e).iter().any(|v| v == n),
            Expr::Macro(_, a, _) => return !a.text.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|w| w == n),
            Expr::Ref(_, x) | Expr::MethodCall(x, ..) if place(x, n) => {
                *seen = true;
                // (what indexes the place, and a method's arguments)
                let mut p = &**x;
                loop {
                    match p {
                        Expr::Index(b, i, _) => {
                            ok &= walk(i, n, seen, depth + 1);
                            p = b;
                        }
                        Expr::Field(b, ..) | Expr::Paren(b) | Expr::Unary(_, b, _) => p = b,
                        _ => break,
                    }
                }
                if let Expr::MethodCall(_, _, _, a, _) = e {
                    for y in a {
                        ok &= walk(y, n, seen, depth + 1);
                    }
                }
            }
            _ => crate::ast_closure::each_child_pub(e, &mut |c| ok &= walk(c, n, seen, depth + 1)),
        }
        ok
    }
    let mut seen = false;
    walk(e, n, &mut seen, 0).then_some(seen)
}

/// The name of the generic struct sid was made from, and whether the prelude declares it
fn base_name(prog: &Program, sid: u32) -> (&str, bool) {
    let b = prog.base_of(sid);
    let prelude = prog.struct_item.get(b as usize).is_some_and(|&i| i >= prog.prelude_from);
    (prog.structs[b as usize].name.as_str(), prelude)
}

/// A type whose values may not move to another thread (not Send): an `Rc`, a raw pointer, a `MutexGuard` or an
/// RwLock guard, a `&T` of a T that is not Sync, an `Arc<T>` of a T that is not Send and Sync, or a type holding one.
/// A type of the program's with `unsafe impl Send` is Send. The prelude's own types are judged by their arguments (a
/// Vec holds a raw pointer, and is Send when its elements are). A type parameter is taken as Send. A `dyn Trait` is
/// Send only when it is written with `+ Send` or its trait has Send as a supertrait (tests/security/send_dyn_thread.rs).
/// The part of t that makes it not Send (sync: not Sync), as rustc names it: through a closure's captures and the
/// fields of the program's own structs, down to the type that is not (`Rc<i32>`, not the closure that captures it, nor
/// the raw pointer inside the Rc), else t
pub fn auto_culprit(prog: &Program, t: Ty, sync: bool) -> Ty {
    let fails = |x: Ty| if sync { not_sync(prog, x) } else { not_send(prog, x) };
    let mut t = t;
    for _ in 0..16 {
        let Ty::Struct(sid) = t else { break };
        let base = prog.base_of(sid);
        let own = prog.struct_item.get(base as usize).is_some_and(|&i| i < prog.prelude_from);
        if !own || prog.impls.contains(&(base, if sync { "Sync" } else { "Send" }.to_string())) {
            break;
        }
        let next = prog.structs[sid as usize].fields.iter().enumerate().map(|(i, f)| match f.1 {
            Ty::Ptr(_, inner) if prog.ref_capture(sid, i).is_some() => *inner,
            x => x,
        }).find(|&f| fails(f));
        match next {
            Some(n) => t = n,
            None => break,
        }
    }
    t
}

pub fn not_send(prog: &Program, t: Ty) -> bool {
    auto_trait_fails(prog, t, false, &mut AutoSeen::default(), 0)
}

/// A type whose values may not be shared between threads (not Sync): `Cell`, `RefCell`, `UnsafeCell`, `Rc`, a
/// channel's receiver, a raw pointer, `Mutex<T>` of a T that is not Send, `RwLock<T>` / `Arc<T>` / `OnceLock<T>` of a
/// T that is not Send and Sync, or a type holding one. A type of the program's with `unsafe impl Sync` is Sync
pub fn not_sync(prog: &Program, t: Ty) -> bool {
    auto_trait_fails(prog, t, true, &mut AutoSeen::default(), 0)
}

/// not_send (sync = false) / not_sync (sync = true) where a failure is an error of the program's type as written
/// (marker_surely_lacks): a nesting past the limit is no proof, the type is taken to hold
pub fn surely_not_auto(prog: &Program, t: Ty, sync: bool) -> bool {
    let mut seen = AutoSeen::default();
    auto_trait_fails(prog, t, sync, &mut seen, 0) && !seen.overflow
}

/// auto_trait_fails's state for one query: the program's types being looked into, the answers for the structs it
/// looked into (as std's `Arc<T>` asks Send and Sync of T, a nesting of them would be looked into once for each way
/// down), and whether the nesting went past the limit
#[derive(Default)]
struct AutoSeen {
    open: Vec<(u32, bool)>,
    done: Vec<(u32, bool, bool)>,
    overflow: bool,
}

/// not_send (sync = false) / not_sync (sync = true). `seen` holds the types of the program's being looked into: one
/// met again is taken to hold (as rustc's auto traits do for recursive types), so a recursive type is looked into
/// once. A nesting past the limit counts as failing, never as Send / Sync (and sets `seen.overflow`, by which
/// surely_not_auto takes it as holding)
fn auto_trait_fails(prog: &Program, t: Ty, sync: bool, seen: &mut AutoSeen, d: u32) -> bool {
    if d > 64 {
        seen.overflow = true;
        return true;
    }
    // (a struct's answer once found. One found while a struct it contains is looked into, taken to hold, can be
    // wrong only where that struct fails, and then every struct on the way up to the query fails too)
    if let Ty::Struct(sid) = t {
        if let Some(&(_, _, fails)) = seen.done.iter().find(|x| x.0 == sid && x.1 == sync) {
            return fails;
        }
        if seen.open.contains(&(sid, sync)) {
            return false;
        }
        let fails = auto_trait_fails_of(prog, t, sync, seen, d);
        seen.done.push((sid, sync, fails));
        return fails;
    }
    auto_trait_fails_of(prog, t, sync, seen, d)
}

fn auto_trait_fails_of(prog: &Program, t: Ty, sync: bool, seen: &mut AutoSeen, d: u32) -> bool {
    let send = |t: Ty, seen: &mut AutoSeen| auto_trait_fails(prog, t, false, seen, d + 1);
    let sync_ = |t: Ty, seen: &mut AutoSeen| auto_trait_fails(prog, t, true, seen, d + 1);
    match t {
        Ty::Ptr(..) => true,
        // (a trait object: only by an auto trait it is written with (`dyn Tr + Send`) or its trait's supertraits)
        Ty::Dyn(d) => {
            let (core, send, sync_) = crate::types::dyn_autos(d);
            !(if sync { sync_ } else { send }) && prog.tdb.gives_auto(prog, core, if sync { "Sync" } else { "Send" }) != Some(true)
        }
        // (&T is Send if T is Sync; &mut T if T is Send; both are Sync if T is Sync)
        Ty::Ref(false, i) => sync_(*i, seen),
        Ty::Ref(true, i) if !sync => send(*i, seen),
        Ty::Ref(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => auto_trait_fails(prog, *i, sync, seen, d + 1),
        Ty::Struct(sid) => {
            let (name, prelude) = base_name(prog, sid);
            let sd = &prog.structs[sid as usize];
            if prelude {
                let args = &sd.args;
                return match (name, sync) {
                    // (std's atomics, AtomicPtr<T> too, are Send and Sync whatever they point to, as `iter::Empty<T>` is
                    // whatever its T)
                    (n, _) if n.starts_with("Atomic") => false,
                    ("__IterEmpty", _) => false,
                    ("Rc" | "__RcWeak", _) | ("MutexGuard" | "RwLockReadGuard" | "RwLockWriteGuard" | "StdoutLock" | "StderrLock", false) => true,
                    // (a RefCell's guards share the cell's non-atomic borrow flag: neither Send nor Sync, as in std)
                    ("Ref" | "RefMut", _) => true,
                    ("Cell" | "RefCell" | "UnsafeCell" | "LazyCell" | "OnceCell" | "__Rcvr__", true) => true,
                    ("Mutex", true) => args.iter().any(|&a| send(a, seen)),
                    ("Arc" | "__ArcWeak" | "RwLock" | "OnceLock", true) | ("Arc" | "__ArcWeak", false) => args.iter().any(|&a| send(a, seen) || sync_(a, seen)),
                    // (std's `impl<T: Sync + Send, F: Send> Sync for LazyLock<T, F>`: the closure, run by one thread
                    // only, Send, a `Cell` it moved in too)
                    ("LazyLock", true) => args.first().is_some_and(|&a| send(a, seen) || sync_(a, seen)) || args.iter().skip(1).any(|&a| send(a, seen)),
                    // (an iterator that holds only its closure, its item type an argument for the inference alone: as
                    // std's `RepeatWith<F>` / `FromFn<F>`, the closure decides)
                    ("__IterRepeatWith" | "__IterFromFn", _) => args.iter().skip(1).any(|&a| auto_trait_fails(prog, a, sync, seen, d + 1)),
                    _ => args.iter().any(|&a| auto_trait_fails(prog, a, sync, seen, d + 1)),
                };
            }
            let base = prog.base_of(sid);
            if prog.impls.contains(&(base, if sync { "Sync" } else { "Send" }.to_string())) {
                return false;
            }
            if seen.open.contains(&(sid, sync)) {
                return false;
            }
            seen.open.push((sid, sync));
            // (a closure's capture held by reference is a raw pointer: the reference it stands for. Sync needs
            // `T: Sync`; Send of a `&mut T` (one the body mutates) `T: Send`, and of one that may be either kind both.
            // A closure is judged by its captures alone: its type arguments are the parent's parameters and the
            // captures' types, raw pointers among them)
            let field = |i: usize, t: Ty, seen: &mut AutoSeen| match (t, prog.ref_capture(sid, i)) {
                (Ty::Ptr(_, inner), Some(true)) => auto_trait_fails(prog, *inner, sync, seen, d + 1),
                (Ty::Ptr(_, inner), Some(false)) => sync_(*inner, seen) || (!sync && send(*inner, seen)),
                _ => auto_trait_fails(prog, t, sync, seen, d + 1),
            };
            // (a struct of the program's with fields is judged by them (`Maker<Rc<u32>>` of a `fn() -> T` field is
            // Send); one without (a placeholder instance) by its arguments)
            let closure = prog.closure_of_struct.contains_key(&base);
            let laid_out = !sd.fields.is_empty() || !sd.variants.is_empty();
            (!closure && !laid_out && sd.args.iter().any(|&a| auto_trait_fails(prog, a, sync, seen, d + 1)))
                || sd.fields.iter().enumerate().any(|(i, f)| field(i, f.1, seen))
                || sd.variants.iter().any(|v| v.fields.iter().any(|f| auto_trait_fails(prog, f.1, sync, seen, d + 1)))
        }
        _ => false,
    }
}

/// E0277: a `static` (not `static mut`, not an extern block's) of the program's whose type is not Sync: every thread
/// can reach it at once (`static C: Cell<u32>`). Returns (the static's index, its type's name)
pub fn static_not_sync(prog: &Program) -> Option<(usize, String)> {
    prog.consts.iter().enumerate().find_map(|(ci, c)| {
        let user = c.item < prog.prelude_from;
        let ext = c.expr.starts_with(crate::parse::EXTERN_STATIC_SYM);
        (c.stat == Some(false) && user && !ext && not_sync(prog, c.ty)).then(|| (ci, prog.tn(c.ty)))
    })
}

/// `__impl0`: the parameter the summary makes of an `impl Trait` argument (its index after the name), not a user's
/// `__implT`
pub(crate) fn hidden_param(n: &str) -> bool {
    n.starts_with("__impl") && n.len() > 6 && n.as_bytes()[6..].iter().all(|c| c.is_ascii_digit())
}

/// A placeholder (`T#`) as rustc names it: its parameter's name, an `impl Trait` argument's as written
/// (`impl ToString`, not `__impl0`)
pub(crate) fn placeholder_shown(prog: &Program, sid: u32) -> String {
    let sd = &prog.structs[sid as usize];
    let name = sd.name.strip_suffix('#').unwrap_or(&sd.name);
    match &sd.placeholder {
        Some(bs) if hidden_param(name) => {
            let bs: Vec<String> = bs.iter().map(|b| b.replace(" <", "<").replace("< ", "<").replace(" >", ">").replace(" ,", ",")).collect();
            format!("impl {}", bs.join(" + "))
        }
        _ => name.to_string(),
    }
}

impl Cx<'_> {
    /// Whether id is a blanket impl's method (`impl<T: Bound> Tr for T`) whose bounds hold of t
    pub(crate) fn blanket_holds_of(&self, id: u32, t: Ty) -> bool {
        let prog = self.prog;
        let name = prog.names[id as usize].rsplit("::").next().unwrap_or("");
        let blanket = prog.blanket_method(name) == Some(id) || prog.blanket_all.get(name).is_some_and(|v| v.contains(&id));
        if !blanket {
            return false;
        }
        let sig = &prog.sigs[id as usize];
        sig.trait_of.as_deref().or(sig.impl_trait.as_deref()).and_then(|tr| prog.blanket_bounds.get(tr))
            .is_none_or(|bs| blanket_impls_hold(prog, t, bs, &mut vec![], &mut vec![]))
    }
}

/// The bounds of some one of a trait's blanket impls (`impl<T: A> Tr<u8> for T`, `impl<T: B> Tr<u16> for T`) hold of t
pub(crate) fn blanket_impls_hold(prog: &crate::program::Program, t: Ty, impls: &[Vec<String>], path: &mut Vec<String>, seen: &mut Vec<(String, bool)>) -> bool {
    impls.iter().any(|bs| blanket_bounds_hold(prog, t, bs, path, seen))
}

/// The bounds of a blanket impl's self type hold of t (`?Sized` and lifetimes aside). A bound that is a trait with a
/// blanket impl of its own holds when that impl's bounds do (`impl<T: Marker> Other for T`)
pub(crate) fn blanket_bounds_hold(prog: &crate::program::Program, t: Ty, bs: &[String], path: &mut Vec<String>, seen: &mut Vec<(String, bool)>) -> bool {
    bs.iter().all(|b| {
        if b.starts_with('?') || b.starts_with('\'') {
            return true;
        }
        // (an impl for t itself (`impl Other for ()`), or the blanket impl's bounds. A trait met again on the way
        // (a cycle of blanket impls), or a chain past rustc's recursion limit (128), does not hold: rustc reports
        // E0275 there. Each trait is decided once (seen): its answer for t is one, over all its blanket impls)
        match prog.blanket_bounds.get(b.as_str()) {
            Some(inner) if prog.blanket_traits.contains(b.as_str()) => {
                if prog.implements_concrete(t, b) {
                    return true;
                }
                if let Some(&(_, r)) = seen.iter().find(|(n, _)| n == b) {
                    return r;
                }
                if path.len() >= 128 || path.iter().any(|n| n == b) {
                    return false;
                }
                path.push(b.clone());
                let r = blanket_impls_hold(prog, t, inner, path, seen);
                path.pop();
                seen.push((b.clone(), r));
                r
            }
            _ => prog.implements(t, b),
        }
    })
}

/// The expression of a block that is its tail alone, `{ x }` (through parentheses), or e itself
fn tail_only(e: &Expr) -> &Expr {
    match e {
        Expr::Block(None, false, b) if b.stmts.len() == 1 => match &b.stmts[0] {
            Stmt::Expr(x, false) => tail_only(strip_paren(x)),
            _ => e,
        },
        e => e,
    }
}

/// t names the type parameter k (an associated type or a `dyn` with parameters may: counted as naming it)
pub(crate) fn names_param(prog: &crate::program::Program, t: Ty, k: u8, depth: u32) -> bool {
    match t {
        Ty::Param(p) => p == k,
        _ if depth >= 8 => prog.has_param(t),
        Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => names_param(prog, *i, k, depth + 1),
        Ty::Struct(s) => prog.structs[s as usize].symbolic && prog.structs[s as usize].args.iter().any(|&a| names_param(prog, a, k, depth + 1)),
        Ty::Fn(f) => f.params.iter().chain([&f.ret]).any(|&a| names_param(prog, a, k, depth + 1)),
        _ => prog.has_param(t),
    }
}

impl Cx<'_> {
    /// The argument for the parameter of type pt is apart from the call's result: pt is a type parameter the result
    /// does not name, its bound an `Fn..` (fb: the bound's parameters and result) that is given no `&mut` (nor a
    /// type parameter by value, which may be one) and returns a value that holds no reference
    fn arg_apart(&mut self, sig: &crate::program::FnSig, pt: Ty, fb: &Option<(Vec<Ty>, Ty)>) -> bool {
        let (Ty::Param(k), Some((bps, bret))) = (pt, fb) else { return false };
        let plain = |t: Ty| t.is_int() || matches!(t, Ty::Bool | Ty::Char | Ty::Unit | Ty::F32 | Ty::F64);
        let shared = |t: Ty| matches!(t, Ty::Ref(false, _)) || plain(t);
        // A hidden result can contain the callback, even if its bounds only mention the callback's output.
        sig.ret_from & crate::types::OPAQUE_FROM == 0
            && !self.prog.has_param(*bret) && !self.bk_ty(*bret).1
            && bps.iter().all(|&t| shared(t))
            && !names_param(self.prog, sig.ret, k, 0)
    }

    /// A borrow passed inside a concrete aggregate can end at the call when
    /// every region it holds is elided and the result's regions are explicit.
    pub(crate) fn elided_argument_apart(&self, id: u32, sig: &FnSig, index: usize, param: Ty) -> bool {
        // (a reference of an elided lifetime to what holds no reference, where elision gives the result's elided
        // regions to another argument (`fn get(&mut self, key: &str) -> &mut V`): its region is a fresh one that
        // nothing outlives, which the result cannot name, whatever the argument is made of (schemars' `let next =
        // match object.entry(segment) {..}` with `segment = &replaced` in the loop, `object` returned))
        if let Ty::Ref(_, pointee) = param {
            const KNOWN: u64 = 1 << 63;
            let from = sig.ret_from & !(KNOWN | crate::types::OPAQUE_FROM);
            let elided_input = match sig.regions.as_deref() {
                None => true,
                Some(r) => r.slots.len() == sig.params.len() + 1 && r.slots.get(index).is_some_and(|s| *s == [crate::types::R_ELIDED]),
            };
            if !(index == 0 && sig.has_self) && index < 62 && sig.ret_from & (KNOWN | crate::types::OPAQUE_FROM) == KNOWN
                && from != 0 && from >> index & 1 == 0 && elided_input
                && !self.prog.has_param(param) && !borrowck::has_refs(self.prog, *pointee, 0)
            {
                return true;
            }
        }
        // (and a value of the fn's own type parameter that the result does not name, bound by what names no lifetime
        // and no `Self` (`fn entry<S: Into<String>>(&mut self, key: S) -> Entry<'_>`): the result cannot hold it, as
        // it outlives no lifetime of the result's (ret_names_param: nor through another parameter the result names))
        if let Ty::Param(k) = param
            && !(index == 0 && sig.has_self)
            && sig.ret_from >> 63 == 1 && sig.ret_from & crate::types::OPAQUE_FROM == 0
            && let Some((name, bounds)) = sig.generics.get(k as usize)
            && !bounds.iter().any(|b| b.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '\'')).any(|w| w == "Self" || (w.starts_with('\'') && w != "'static")))
            && !sig.regions.as_deref().is_some_and(|r| r.ty_outlives.iter().any(|(n, _)| n == name))
            && !self.prog.ret_names_param(id, k)
        {
            return true;
        }
        let Some(regions) = &sig.regions else { return false };
        let Some((output, inputs)) = regions.slots.split_last() else { return false };
        let Some(input) = inputs.get(index) else { return false };
        // (a reference of an elided lifetime to what holds no reference, beside a result whose regions are all written
        // (`fn span(&'a self, id: &Id) -> Option<SpanRef<'a, Self>>`): the result cannot hold its loan, whatever the
        // argument is made of (tracing-subscriber's `self.registry.span(self.next.as_ref()?)?`, then `self.next = ..`)
        if let Ty::Ref(_, pointee) = param {
            if inputs.len() != sig.params.len() || (index == 0 && sig.has_self) || sig.ret_from & crate::types::OPAQUE_FROM != 0
                || self.prog.has_param(param) || borrowck::has_refs(self.prog, *pointee, 0)
            {
                return false;
            }
            let mut state = regionck::RgSt::default();
            let named: Vec<_> = regions.lts.iter().map(|_| state.var()).collect();
            let elided = state.var();
            let mut instantiate = |ty, slots: &[u8]| state.instantiate(self.prog, ty, Some(slots), &named, &[], &mut |_| elided);
            let arg = instantiate(param, input);
            let result = instantiate(sig.ret, output);
            return arg.is_some_and(|slots| slots == [elided])
                && result.is_some_and(|slots| slots.iter().all(|r| *r == regionck::STATIC || named.contains(r)));
        }
        if inputs.len() != sig.params.len() || !matches!(param, Ty::Struct(_))
            || !input.contains(&crate::types::R_ELIDED) || sig.ret_from & crate::types::OPAQUE_FROM != 0
        {
            return false;
        }
        let open_param = self.prog.has_param(param);
        let open_result = self.prog.has_param(sig.ret);
        if open_param && !regionck::has_dyn(self.prog, param, 0)
            || open_result && !regionck::has_dyn(self.prog, sig.ret, 0)
        {
            return false;
        }
        let mut state = regionck::RgSt::default();
        let named: Vec<_> = regions.lts.iter().map(|_| state.var()).collect();
        let elided = state.var();
        // Unknown type parameters in fields fail instantiation. A type
        // argument of a trait object adds no regions to that value.
        let type_args = if open_param || open_result {
            vec![None; sig.generics.len()]
        } else {
            Vec::new()
        };
        let instantiate = |state: &mut regionck::RgSt, ty, slots: &[u8]| {
            state.instantiate(self.prog, ty, Some(slots), &named, &type_args, &mut |_| elided)
        };
        instantiate(&mut state, param, input).is_some_and(|slots| !slots.is_empty() && slots.iter().all(|&r| r == elided))
            && instantiate(&mut state, sig.ret, output)
                .is_some_and(|slots| slots.iter().all(|r| *r == regionck::STATIC || named.contains(r)))
    }

    /// A result whose written references are all independent of local loans.
    pub(crate) fn static_result(&self, sig: &crate::program::FnSig) -> bool {
        let Some(regions) = &sig.regions else { return false };
        let Some(slots) = regions.slots.get(sig.params.len()) else { return false };
        let default_object = slots.contains(&crate::types::R_DYN_DEFAULT);
        if !slots.contains(&crate::types::R_STATIC) && !default_object
            || sig.ret_from & crate::types::OPAQUE_FROM != 0
            || default_object && (slots.contains(&crate::types::R_DYN_ARGS) || !self.has_plain_object_defaults(sig.ret, 0))
        {
            return false;
        }
        let mut state = regionck::RgSt::default();
        let named: Vec<_> = regions.lts.iter().map(|_| state.var()).collect();
        // Unknown type arguments can carry borrows. Arguments mentioned only
        // inside a dyn trait reference do not occupy regions of the object.
        let type_args = if self.prog.has_param(sig.ret) { vec![None; sig.generics.len()] } else { Vec::new() };
        state.instantiate(self.prog, sig.ret, Some(slots), &named, &type_args, &mut regionck::RgSt::var)
            .is_some_and(|result| !result.is_empty() && result.iter().all(|&region| region == regionck::STATIC))
    }

    fn has_plain_object_defaults(&self, ty: Ty, depth: usize) -> bool {
        if depth == 16 {
            return false;
        }
        match ty {
            Ty::Dyn(object) => {
                let (name, _, _) = crate::types::dyn_autos(object);
                // A trait's lifetime arguments or bounds can provide the
                // default. Instantiating the owner alone cannot prove these.
                let argumentless = name.split('<').next().unwrap_or(name).trim();
                let simple_type_arguments = !name.contains('<') || crate::ast_summary::bound_args(name).is_some_and(|(_, args)| {
                    args.iter().all(|arg| matches!(arg, crate::types::TySyn::Named(name)
                        if name.chars().all(|ch| ch.is_alphanumeric() || ch == '_')))
                });
                !name.contains(['\'', '(']) && simple_type_arguments
                    && !self.prog.trait_lt_supers.get(argumentless).is_some_and(|(lifetimes, _)| !lifetimes.is_empty())
                    && !self.prog.trait_self_outlives.get(argumentless).is_some_and(|bounds| bounds.iter().any(|bound| bound != "static"))
            }
            Ty::Ref(_, inner) | Ty::Ptr(_, inner) | Ty::Box(inner) | Ty::Array(inner, _) | Ty::Slice(inner) => {
                self.has_plain_object_defaults(*inner, depth + 1)
            }
            Ty::Struct(id) => self.prog.structs[id as usize].args.iter().all(|&arg| self.has_plain_object_defaults(arg, depth + 1)),
            _ => true,
        }
    }
}

impl Cx<'_> {
    /// A `self` taken by value whose regions the signature keeps apart from the result's: none of the lifetimes
    /// its type names is one of the result's (or outlives one of them), and every type parameter both name is
    /// given a type here (recv_ty) that holds no reference. What the receiver holds then cannot reach the result
    /// (anyhow's `Mut::extend<'b>(self) -> Mut<'b, T>`, whose result is of a lifetime of its own)
    /// Some(true): nothing the receiver holds reaches the result; Some(false): a `self: Pin<&mut Self>` whose loans
    /// do not, though what the pinned place holds may (of a type parameter the result shares with it)
    pub(crate) fn recv_apart(&mut self, id: u32, recv_ty: Ty) -> Option<bool> {
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        if !sig.has_self || matches!(sig.params.first(), Some(Ty::Ref(..)) | None) || sig.ret_from & crate::types::OPAQUE_FROM != 0 {
            return None;
        }
        let pinned = matches!(sig.params[0], Ty::Struct(p) if prog.structs[prog.base_of(p) as usize].name == "Pin"
            && prog.struct_item.get(prog.base_of(p) as usize).is_some_and(|&i| i >= prog.prelude_from)
            && matches!(prog.structs[p as usize].args.first(), Some(Ty::Ref(..))));
        if let Some(rs) = sig.regions.as_deref() {
            let (Some(p0), Some(ret)) = (rs.slots.first(), rs.slots.last()) else { return None };
            if rs.slots.len() != sig.params.len() + 1 {
                return None;
            }
            // (only regions written by name or 'static: an elided or unknown one follows other rules; but an elided one
            //  of `self: Pin<&mut Self>` reaches no result that names no elided region)
            let named = |s: &[u8]| s.iter().all(|&c| c <= crate::types::R_STATIC);
            if !(named(p0) || pinned) || !named(ret) {
                return None;
            }
            let mut reach: Vec<u8> = ret.iter().copied().filter(|&c| c < crate::types::R_STATIC).collect();
            let mut changed = true;
            while changed {
                changed = false;
                for &(a, b) in &rs.outlives {
                    if a < crate::types::R_STATIC && reach.contains(&b) && !reach.contains(&a) {
                        reach.push(a);
                        changed = true;
                    }
                }
            }
            if p0.iter().any(|c| reach.contains(c)) {
                return None;
            }
        } else if !(pinned && sig.ret_from >> 63 & 1 == 1 && sig.ret_from & 1 == 0) {
            // (no lifetime written: of a pinned self, the elision's own answer (ret_from) that the result borrows none of it)
            return None;
        }
        let (pt, rt) = (sig.params[0], sig.ret);
        let n = sig.generics.len().min(64);
        let shared: Vec<u8> = (0..n as u8).filter(|&k| names_param(prog, pt, k, 0) && names_param(prog, rt, k, 0)).collect();
        if shared.is_empty() {
            return Some(true);
        }
        let mut sol = vec![None; n];
        if !prog.match_ty(pt, recv_ty, &mut sol) {
            return pinned.then_some(false);
        }
        if shared.iter().all(|&k| sol.get(k as usize).copied().flatten().is_some_and(|t| !prog.has_param(t) && !self.bk_ty(t).1)) {
            return Some(true);
        }
        pinned.then_some(false)
    }
}

/// The first capture (of caps, with its type) that e gives away as a method's receiver by value (`y.into_iter()`) or
/// as a `for` loop's iterable, with where it is written (not in a nested closure)
fn receiver_move_site(e: &Expr, caps: &[(String, Ty)], takes_self: &dyn Fn(Ty, &str) -> bool, site: &mut Option<(String, crate::parse::Pos)>) {
    if site.is_some() || matches!(e, Expr::Closure(..)) {
        return;
    }
    let cap = |x: &Expr| match strip_paren(x) {
        Expr::Path(None, p) if p.segs.len() == 1 => caps.iter().find(|(n, _)| *n == p.segs[0].name).map(|(n, t)| (n.clone(), *t, p.pos)),
        _ => None,
    };
    match e {
        Expr::MethodCall(recv, m, _, _, _) => {
            if let Some((n, _, at)) = cap(recv).filter(|&(_, t, _)| takes_self(t, m)) {
                *site = Some((n, at));
                return;
            }
        }
        Expr::For(_, p, it, body) => {
            if let Some((n, _, at)) = cap(it).filter(|(_, t, _)| matches!(t, Ty::Struct(_) | Ty::Box(_))) {
                *site = Some((n, at));
                return;
            }
            receiver_move_site(it, caps, takes_self, site);
            return block_move_site(body, &unshadowed(caps, p), takes_self, site);
        }
        // (a name a pattern binds is no longer the capture: `{ let v = vec![2]; for _ in v {} }` moves the block's
        // own `v`, in the scope the pattern binds it)
        Expr::Block(_, _, b) | Expr::Loop(_, b) | Expr::Const(b) => return block_move_site(b, caps, takes_self, site),
        Expr::Match(scrut, arms) => {
            receiver_move_site(scrut, caps, takes_self, site);
            for a in arms {
                let caps = unshadowed(caps, &a.pat);
                if let Some(g) = &a.guard {
                    receiver_move_site(g, &caps, takes_self, site);
                }
                receiver_move_site(&a.body, &caps, takes_self, site);
            }
            return;
        }
        Expr::If(cond, then, _) | Expr::While(_, cond, then) if let_pats(cond).next().is_some() => {
            receiver_move_site(cond, caps, takes_self, site);
            let inner = let_pats(cond).fold(caps.to_vec(), |c, p| unshadowed(&c, p));
            block_move_site(then, &inner, takes_self, site);
            if let Expr::If(_, _, Some(els)) = e {
                receiver_move_site(els, caps, takes_self, site);
            }
            return;
        }
        _ => {}
    }
    crate::ast_closure::each_child_pub(e, &mut |x| receiver_move_site(x, caps, takes_self, site));
}

/// receiver_move_site in a block's statements, each `let` taking the names it binds out of caps for the statements
/// after it
fn block_move_site(b: &crate::parse::Block, caps: &[(String, Ty)], takes_self: &dyn Fn(Ty, &str) -> bool, site: &mut Option<(String, crate::parse::Pos)>) {
    let mut caps = caps.to_vec();
    for st in &b.stmts {
        if site.is_some() {
            return;
        }
        match st {
            crate::parse::Stmt::Let(p, _, init, els, _) => {
                if let Some(i) = init {
                    receiver_move_site(i, &caps, takes_self, site);
                }
                if let Some(els) = els {
                    block_move_site(els, &caps, takes_self, site);
                }
                caps = unshadowed(&caps, p);
            }
            crate::parse::Stmt::Expr(x, _) => receiver_move_site(x, &caps, takes_self, site),
            crate::parse::Stmt::Item(_) => {}
        }
    }
}

/// caps without the names the pattern p binds
fn unshadowed(caps: &[(String, Ty)], p: &crate::parse::Pat) -> Vec<(String, Ty)> {
    caps.iter().filter(|(n, _)| !crate::ast_closure::pat_binds_name_pub(p, n)).cloned().collect()
}

/// The patterns of the `let`s of a condition (`if let Some(v) = o && let Ok(w) = r`)
fn let_pats(cond: &Expr) -> impl Iterator<Item = &crate::parse::Pat> {
    let mut out = vec![];
    let mut stack = vec![cond];
    while let Some(c) = stack.pop() {
        match strip_paren(c) {
            Expr::Let(p, _) => out.push(&**p),
            Expr::Binary(op, l, r, _) if op == "&&" => stack.extend([&**r, &**l]),
            _ => {}
        }
    }
    out.into_iter()
}

/// t names the type parameter 0 (a trait's `Self`, or a blanket impl's `T`)
fn mentions_param0(prog: &crate::program::Program, t: Ty, depth: u32) -> bool {
    match t {
        Ty::Param(0) => true,
        Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) if depth < 8 => mentions_param0(prog, *i, depth + 1),
        Ty::Struct(s) if depth < 8 => prog.structs[s as usize].args.iter().any(|&a| mentions_param0(prog, a, depth + 1)),
        _ => false,
    }
}

/// The methods of a slice (and so of an array) that take `&mut self`: an array's call of one needs the array `mut`
/// (unused_mut)
const MUT_SLICE_METHODS: &[&str] = crate::program::MUT_SLICE_METHODS;

/// A call's path to the function f with the method call's own type arguments (`r.size::<u16>()` as `T::__ref_size::<u16>`)
fn with_targs(f: &str, gargs: &[crate::parse::GArg], at: Sp) -> Expr {
    let mut p = crate::acg::path_of(f);
    p.pos = at;
    p.segs[0].args = gargs.to_vec();
    Expr::Path(None, p)
}

impl Cx<'_> {
    /// A closure written where an `Fn` / `FnMut` is wanted (a bound's text, a `Box<dyn Fn()>`'s): it is that, so its
    /// body moving out what it captures by value (`|| { let s = val; }`) is E0507, at the move
    pub(crate) fn fn_kind_move_check(&mut self, a: &Expr, want: &str) -> R<()> {
        let c = strip_paren(a);
        if !matches!(c, Expr::Closure(..)) {
            return Ok(());
        }
        let want = want.trim_start();
        let kind = |k: &str| want.strip_prefix(k).is_some_and(|r| r.trim_start().starts_with('('));
        if (kind("Fn") || kind("FnMut")) && self.bk.fnonce_sure.contains(&(c as *const Expr as usize)) {
            let caps: Vec<String> = crate::ast_closure::free_vars(c).into_iter().filter(|n| self.lookup(n).is_some_and(|(_, t)| !self.bk_ty(t).0)).collect();
            let prog = self.prog;
            let types: Vec<(String, Ty)> = caps.iter().filter_map(|n| self.lookup(n).map(|(_, t)| (n.clone(), t))).collect();
            let by = |p: &crate::parse::Pat, n: &str| types.iter().find(|x| x.0 == n).is_none_or(|x| borrowck::pat_moves(prog, p, x.1, 0));
            // (or a method that takes the capture by value, `y.into_iter()`, or a `for` loop over it: at the capture)
            let site = crate::ast_closure::move_site_by(c, &caps, &by).or_else(|| {
                let Expr::Closure(_, _, _, body, _) = c else { return None };
                let mut site = None;
                receiver_move_site(body, &types, &|t, m| prog.method_takes_self(t, m), &mut site);
                site
            });
            if let Some((n, at)) = site {
                let w = if kind("Fn") { "Fn" } else { "FnMut" };
                return Err(self.at(at, format!("cannot move out of `{n}`, a captured variable in an `{w}` closure (E0507)")));
            }
        }
        Ok(())
    }
}

impl Cx<'_> {
    /// A `&self` method whose self type is invariant in a lifetime another parameter's type names, or one that
    /// outlives such a lifetime (`'f: 'c`): what that argument borrows is held by the receiver (rustc: its region is
    /// the receiver's, which lives as long as the receiver is used)
    /// id is `set` or `replace` of the prelude's Cell, RefCell or OnceCell, whose value of type st it stores its
    /// argument in
    fn cell_store(&self, id: u32, st: Ty) -> bool {
        let Ty::Struct(sid) = st else { return false };
        let b = self.prog.base_of(sid);
        let prelude = self.prog.struct_item.get(b as usize).is_some_and(|&i| i >= self.prog.prelude_from);
        let m = self.prog.names[id as usize].rsplit("::").next().unwrap_or("").split('#').next().unwrap_or("");
        // (the prelude's own method, not a program's trait method of the name)
        let own = self.prog.item_of.get(id as usize).copied().flatten().is_some_and(|i| i >= self.prog.prelude_from);
        prelude && own && matches!(self.prog.structs[b as usize].name.as_str(), "Cell" | "RefCell" | "OnceCell") && matches!(m, "set" | "replace")
    }

    pub(crate) fn shared_recv_stores(&mut self, id: u32) -> Vec<usize> {
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        let Some(rs) = sig.regions.as_deref() else { return vec![] };
        let (Some(&p0), Some(s0)) = (sig.params.first(), rs.slots.first()) else { return vec![] };
        if !matches!(p0, Ty::Ref(false, _)) || sig.params.len() < 2 {
            return vec![];
        }
        let n = rs.lts.len();
        let Some(vs) = self.rg.code_variances(prog, p0, s0, n, sig.generics.len()) else { return vec![] };
        let mut inv: Vec<u8> = (0..n).filter(|&k| vs[k] == super::regionck::Var::Inv).map(|k| k as u8).collect();
        if inv.is_empty() {
            return vec![];
        }
        // (to a fixpoint: `'a: 'b, 'b: 'c` in either order)
        loop {
            let n0 = inv.len();
            for &(a, b) in &rs.outlives {
                if inv.contains(&b) && !inv.contains(&a) {
                    inv.push(a);
                }
            }
            if inv.len() == n0 {
                break;
            }
        }
        (1..sig.params.len()).filter(|&j| rs.slots.get(j).is_some_and(|s| s.iter().any(|c| inv.contains(c)))).collect()
    }
}

impl Cx<'_> {
    /// A place expression evaluated again without effects: a variable, its fields, derefs of references, boxes and
    /// pointers, an index of an array, a slice or a Vec by a literal or a variable (`refs[i].x`; not `refs[next()]`,
    /// nor a type's own `Index` or `Deref`, whose code would run again)
    pub(crate) fn pure_place(&self, e: &Expr) -> bool {
        match e {
            Expr::Path(None, _) => true,
            Expr::Field(b, _, _) | Expr::Paren(b) => self.pure_place(b),
            Expr::Unary(op, b, _) => op == "*" && matches!(self.peek(b), Some(Ty::Ref(..) | Ty::Box(_) | Ty::Ptr(..))) && self.pure_place(b),
            Expr::Index(b, i, _) => {
                let builtin = match self.peek(b).map(|t| self.strip_refs(t)) {
                    Some(Ty::Array(..) | Ty::Slice(_)) => true,
                    // (the prelude's Vec, not a type of the program's of that name, whose `Index` would run again)
                    Some(Ty::Struct(sid)) => {
                        let b = self.prog.base_of(sid) as usize;
                        self.prog.structs[b].name == "Vec" && self.prog.struct_item.get(b).is_some_and(|&i| i >= self.prog.prelude_from)
                    }
                    _ => false,
                };
                builtin && self.pure_place(b) && (matches!(&**i, Expr::Lit(..)) || self.pure_place(i))
            }
            _ => false,
        }
    }
}

impl Cx<'_> {
    /// The parameters of sig that only the bindings of a solved one's bounds give (`P: Typed<Value = T>`, P solved):
    /// each binding's projection of the solved type, matched against what the binding writes
    #[cold]
    #[inline(never)]
    fn solve_from_bindings(&self, sig: &FnSig, sol: &mut [Option<Ty>]) {
        let names: Vec<&str> = sig.generics.iter().map(|g| g.0.as_str()).collect();
        for (k, (_, bs)) in sig.generics.iter().enumerate() {
            let Some(t) = sol.get(k).copied().flatten().filter(|&t| !self.prog.has_param(t)) else { continue };
            for b in bs.iter().filter(|b| b.contains('=') && crate::ast_summary::parse_fn_bound(b).is_none()) {
                let tr = b.split('<').next().unwrap_or(b).trim();
                for (name, syn) in crate::ast_summary::assoc_bindings(b) {
                    let Ok(want) = self.prog.resolve_bound_g(&syn, &names, sig.self_ty) else { continue };
                    if !self.prog.has_param(want) {
                        continue;
                    }
                    // (the type's own impl first: normalize knows none where a blanket impl's parameters are not
                    // solved by the type alone, clap_builder's `impl<F, T, E> TypedValueParser for F where F: Fn(&str)
                    // -> Result<T, E>` beside its parsers' impls; and by the name last: that blanket impl's for a fn
                    // pointer, and a placeholder's in a generic body, `<P as TypedValueParser>::Value#`)
                    let concrete = |g: &Ty| !self.prog.has_param(*g);
                    let got = self
                        .prog
                        .assoc_of_trait(t, &name, tr)
                        .filter(concrete)
                        .or_else(|| self.prog.normalize(t, tr, &name))
                        .or_else(|| self.prog.assoc_of(t, &name).filter(concrete));
                    // (on a copy: a match that fails part way leaves nothing behind)
                    let mut s2 = sol.to_vec();
                    if let Some(got) = got
                        && self.prog.match_ty(want, got, &mut s2)
                    {
                        sol.copy_from_slice(&s2);
                    }
                }
            }
        }
    }

    /// The parameters of a fn that only another parameter's Fn bound names (`F: FnOnce(A) -> Result<T>`), from what
    /// that one, solved, is called as: a closure's, a fn's or a fn pointer's parameters and result
    #[cold]
    #[inline(never)]
    fn solve_from_fn_bounds(&self, sig: &FnSig, sol: &mut [Option<Ty>]) {
        let names: Vec<&str> = sig.generics.iter().map(|g| g.0.as_str()).collect();
        for (k, (_, bs)) in sig.generics.iter().enumerate() {
            let Some((ps, r)) = sol.get(k).copied().flatten().and_then(|ct| self.prog.callable_sig(ct)) else { continue };
            for b in bs {
                let Some((_, bps, bret)) = crate::ast_summary::parse_fn_bound(b) else { continue };
                if bps.len() != ps.len() {
                    continue;
                }
                for (bp, &x) in bps.iter().zip(&ps) {
                    if let Ok(bp) = self.prog.resolve_bound_g(bp, &names, sig.self_ty) {
                        self.prog.match_ty(bp, x, sol);
                    }
                }
                if let Ok(bret) = self.prog.resolve_bound_g(&bret, &names, sig.self_ty) {
                    self.prog.match_ty(bret, r, sol);
                }
            }
        }
    }
}

/// Whether a place reads through an index (`maps[i].x`): the index is read when the place is, and may panic
impl Cx<'_> {
    /// Whether each index in the place e is an array's or a slice's own (through references), not an `Index` impl's
    fn builtin_indexing(&self, e: &Expr) -> bool {
        match e {
            Expr::Index(b, _, _) => {
                self.peek(b).is_some_and(|t| matches!(self.strip_refs(t), Ty::Array(..) | Ty::Slice(_))) && (!place_has_index(b) || self.builtin_indexing(b))
            }
            Expr::Field(b, _, _) | Expr::Paren(b) | Expr::Unary(_, b, _) => self.builtin_indexing(b),
            _ => true,
        }
    }

    /// The place e with each index in it evaluated now, in order, into a local: `maps[i].f[j]` as `maps[__bk_ix1].f[__bk_ix2]`
    /// (None when an index diverges)
    fn hoist_indices(&mut self, e: &Expr) -> R<Option<Expr>> {
        Ok(Some(match e {
            Expr::Index(b, ix, sp) => {
                let Some(nb) = self.hoist_indices(b)? else { return Ok(None) };
                let (iv, it) = self.expr(ix, None)?;
                let Some(iv) = iv else { return Ok(None) };
                // (named by the index expression: each index of `maps[0][1]` its own local, which no other shadows)
                let n = format!("__bk_ix{:x}", &**ix as *const Expr as usize);
                self.bind(n.clone(), it, Some(iv));
                Expr::Index(Box::new(nb), Box::new(Expr::Path(None, path_of(&n))), *sp)
            }
            Expr::Field(b, f, sp) => {
                let Some(nb) = self.hoist_indices(b)? else { return Ok(None) };
                Expr::Field(Box::new(nb), f.clone(), *sp)
            }
            Expr::Paren(b) => {
                let Some(nb) = self.hoist_indices(b)? else { return Ok(None) };
                Expr::Paren(Box::new(nb))
            }
            Expr::Unary(op, b, sp) => {
                let Some(nb) = self.hoist_indices(b)? else { return Ok(None) };
                Expr::Unary(op.clone(), Box::new(nb), *sp)
            }
            other => other.clone(),
        }))
    }
}

fn place_has_index(e: &Expr) -> bool {
    match e {
        Expr::Index(..) => true,
        Expr::Field(b, _, _) | Expr::Paren(b) | Expr::Unary(_, b, _) => place_has_index(b),
        _ => false,
    }
}

/// bk_closure_stores: the names of the places a closure's body stores its parameter p in: `x.push(p)`, `x.insert(k,
/// p)`, `*x = p`, `x = p`, `x.f = p`, `x(p)` (a call of x), with x not another of its parameters
fn closure_stores(e: &Expr, p: &str, params: &[&str], out: &mut Vec<String>, depth: u32) {
    if depth > 24 {
        return;
    }
    let is_p = |x: &Expr| matches!(strip_paren(x), Expr::Path(None, q) if q.segs.len() == 1 && q.segs[0].args.is_empty() && q.segs[0].name == p);
    fn root(x: &Expr) -> Option<&str> {
        match strip_paren(x) {
            Expr::Field(i, ..) => root(i),
            Expr::Unary(op, i, _) if op == "*" => root(i),
            Expr::Path(None, q) if q.segs.len() == 1 && q.segs[0].args.is_empty() => Some(q.segs[0].name.as_str()),
            _ => None,
        }
    }
    let mut add = |n: &str| {
        if !params.contains(&n) && !out.iter().any(|x| x == n) {
            out.push(n.to_string());
        }
    };
    match e {
        Expr::MethodCall(r, m, _, xs, _) => {
            if matches!(m.as_str(), "push" | "push_back" | "push_front" | "insert") && xs.last().is_some_and(is_p) {
                if let Some(n) = root(r) {
                    add(n);
                }
            }
            closure_stores(r, p, params, out, depth + 1);
            for x in xs {
                closure_stores(x, p, params, out, depth + 1);
            }
        }
        Expr::Call(f, xs) => {
            if xs.iter().any(is_p) {
                if let Expr::Path(None, q) = strip_paren(f) {
                    if q.segs.len() == 1 && q.segs[0].args.is_empty() {
                        add(&q.segs[0].name);
                    }
                }
            }
            closure_stores(f, p, params, out, depth + 1);
            for x in xs {
                closure_stores(x, p, params, out, depth + 1);
            }
        }
        Expr::Assign(l, r, _) => {
            if is_p(r) {
                if let Some(n) = root(l) {
                    add(n);
                }
            }
            closure_stores(r, p, params, out, depth + 1);
        }
        Expr::Paren(x) | Expr::Unary(_, x, _) | Expr::Field(x, ..) | Expr::Ref(_, x) | Expr::Try(x) | Expr::Cast(x, _) => closure_stores(x, p, params, out, depth + 1),
        Expr::Block(_, _, b) | Expr::Loop(_, b) | Expr::Const(b) => closure_stores_block(b, p, params, out, depth + 1),
        Expr::If(c, t, el) => {
            closure_stores(c, p, params, out, depth + 1);
            closure_stores_block(t, p, params, out, depth + 1);
            if let Some(el) = el {
                closure_stores(el, p, params, out, depth + 1);
            }
        }
        Expr::While(_, c, b) => {
            closure_stores(c, p, params, out, depth + 1);
            closure_stores_block(b, p, params, out, depth + 1);
        }
        Expr::Match(x, arms) => {
            closure_stores(x, p, params, out, depth + 1);
            for a in arms {
                closure_stores(&a.body, p, params, out, depth + 1);
            }
        }
        _ => {}
    }
}

fn closure_stores_block(b: &crate::parse::Block, p: &str, params: &[&str], out: &mut Vec<String>, depth: u32) {
    for st in &b.stmts {
        match st {
            // (a `let` that shadows the parameter: what follows is not it)
            crate::parse::Stmt::Let(q, _, init, _, _) => {
                if let Some(x) = init {
                    closure_stores(x, p, params, out, depth + 1);
                }
                if matches!(q, Pat::Ident(_, _, n, _) if n == p) {
                    return;
                }
            }
            crate::parse::Stmt::Expr(x, _) => closure_stores(x, p, params, out, depth + 1),
            crate::parse::Stmt::Item(_) => {}
        }
    }
}

/// A closure's body declares a local n (a `let`, a pattern of a `for` / `match` / closure): conservatively, any
fn closure_declares(e: &Expr, n: &str, depth: u32) -> bool {
    if depth > 24 {
        return true;
    }
    fn pat_names(q: &Pat, n: &str) -> bool {
        format!("{q:?}").contains(&format!("\"{n}\""))
    }
    match e {
        Expr::Block(_, _, b) | Expr::Loop(_, b) | Expr::Const(b) => b.stmts.iter().any(|st| match st {
            crate::parse::Stmt::Let(q, _, init, _, _) => pat_names(q, n) || init.as_ref().is_some_and(|x| closure_declares(x, n, depth + 1)),
            crate::parse::Stmt::Expr(x, _) => closure_declares(x, n, depth + 1),
            crate::parse::Stmt::Item(_) => false,
        }),
        Expr::For(_, q, x, b) => pat_names(q, n) || closure_declares(x, n, depth + 1) || b.stmts.iter().any(|st| matches!(st, crate::parse::Stmt::Expr(x, _) if closure_declares(x, n, depth + 1)) || matches!(st, crate::parse::Stmt::Let(..))),
        Expr::Match(x, arms) => closure_declares(x, n, depth + 1) || arms.iter().any(|a| pat_names(&a.pat, n) || closure_declares(&a.body, n, depth + 1)),
        Expr::Closure(_, ins, _, b, _) => ins.iter().any(|(q, _)| pat_names(q, n)) || closure_declares(b, n, depth + 1),
        Expr::If(c, t, el) => closure_declares(c, n, depth + 1) || closure_declares(&Expr::Block(None, false, t.clone()), n, depth + 1) || el.as_ref().is_some_and(|x| closure_declares(x, n, depth + 1)),
        Expr::Let(q, x) => pat_names(q, n) || closure_declares(x, n, depth + 1),
        _ => false,
    }
}

/// Whether the type parameter g occurs in t
fn param_in(prog: &crate::program::Program, t: Ty, g: u8) -> bool {
    match t {
        Ty::Param(x) => x == g,
        Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => param_in(prog, *i, g),
        Ty::Struct(sid) => prog.structs[sid as usize].symbolic && prog.structs[sid as usize].args.iter().any(|&a| param_in(prog, a, g)),
        Ty::Fn(f) => f.params.iter().chain([&f.ret]).any(|&a| param_in(prog, a, g)),
        _ => false,
    }
}

/// Every X of a `&mut X` in t, through references, boxes, arrays, slices, the fields of a struct or an enum of the program's
/// (its variants'), and the arguments of std's types and of a tuple
fn mut_refs_in(prog: &Program, t: Ty, out: &mut Vec<Ty>, depth: u32) {
    if depth > 8 {
        return;
    }
    match t {
        Ty::Ref(m, x) => {
            if m {
                out.push(*x);
            }
            mut_refs_in(prog, *x, out, depth + 1);
        }
        Ty::Box(x) | Ty::Array(x, _) | Ty::Slice(x) => mut_refs_in(prog, *x, out, depth + 1),
        // (a struct of the program's by its fields, which hold what its arguments give and the references its lifetimes
        // are of, `Wrap<'a>(&'a mut Range<i32>)`; std's and a tuple by their arguments)
        Ty::Struct(s) => {
            let sd = &prog.structs[s as usize];
            let b = prog.base_of(s);
            if !prog.is_tuple(b) && prog.struct_item.get(b as usize).is_some_and(|&i| i < prog.prelude_from) {
                for &(_, f, _) in sd.fields.iter().chain(sd.variants.iter().flat_map(|v| &v.fields)) {
                    mut_refs_in(prog, f, out, depth + 1);
                }
            } else {
                for &a in &sd.args {
                    mut_refs_in(prog, a, out, depth + 1);
                }
            }
        }
        _ => {}
    }
}
