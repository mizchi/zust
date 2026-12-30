use super::*;
use crate::parse::{Block as PBlock, Expr, GArg, Pat};
use crate::program::{FnSig, PPath};
use crate::types::{Ty, intern};
use crate::acg::clif::{MemFlagsData, types};
use crate::ir::{FloatCC, IntCC, Type, Value};

/// turbofish (None if empty)
fn tf_of(tf: &[GArg]) -> Option<&[GArg]> {
    (!tf.is_empty()).then_some(tf)
}

impl Cx<'_> {
    pub(crate) fn scalar_to_bytes(&mut self, value: Value, ty: Ty, big_endian: bool) -> V {
        let len = self.prog.size_align(ty).0;
        let bits = if ty.is_float() {
            let int = if ty == Ty::F32 { types::I32 } else { types::I64 };
            self.b.ins().bitcast(int, MemFlagsData::new(), value)
        } else {
            self.scalar_to_storage(ty, value)
        };
        // Native stores use little-endian byte order on the supported targets.
        let bits = if big_endian && len > 1 { self.b.ins().bswap(bits) } else { bits };
        let array = Ty::Array(intern(Ty::U8), len);
        let out = self.temp(array);
        let mut flags = MemFlagsData::new();
        flags.set_notrap();
        self.b.ins().store(flags, bits, out, 0);
        (Some(out), array)
    }

    /// Check Iterator membership before deciding whether to call IntoIterator.
    pub(crate) fn is_iterator_ty(&self, t: Ty) -> bool {
        matches!(t, Ty::Struct(_)) && self.prog.implements(t, "Iterator")
    }

    /// `v.extend(arg)` (Vec / BinaryHeap): instead of IntoIterator, turns an arg that is not an iterator into
    /// `arg.into_iter()` (value) / `arg.iter()` (reference / array). If the elements are `&T`, __extend_ref (T: Copy)
    pub(crate) fn extend_call(&mut self, mc: &Expr, expected: Option<Ty>) -> R<Option<V>> {
        let Expr::MethodCall(receiver, method, _, margs, _) = mc else { return Ok(None) };
        if method != "extend" || margs.len() != 1 {
            return Ok(None);
        }
        // (the `recv.extend(__exr_ext)` rebuilt below is an ordinary method call)
        if matches!(&margs[0], Expr::Path(_, p) if is_ident(p, "__exr_ext")) {
            return Ok(None);
        }
        let Some(rt) = self.peek(receiver).map(|t| self.strip_refs(t)) else {
            return Ok(None);
        };
        let Ty::Struct(sid) = rt else { return Ok(None) };
        // (the prelude's collections only: a program's own `LinkedList` or `HashMap` keeps its extend, by ordinary
        // dispatch, whatever its argument)
        let base = self.prog.base_of(sid) as usize;
        if !self.prog.struct_item.get(base).is_some_and(|&item| item >= self.prog.std_items_from) {
            return Ok(None);
        }
        let bname = self.prog.structs[base].name.clone();
        let accepts_refs = matches!(bname.as_str(), "Vec" | "BinaryHeap" | "HashSet" | "BTreeSet" | "VecDeque") && self.prog.method(sid, "__extend_ref").is_some();
        // (other collections and String: make the argument an iterator, then go to the prelude's extend)
        let other = matches!(bname.as_str(), "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet" | "String" | "VecDeque" | "LinkedList")
            && self.prog.std_method(sid, "extend").is_some();
        if !accepts_refs && !other {
            return Ok(None);
        }
        let elem = if accepts_refs {
            *self.prog.structs[sid as usize].args.first().ok_or("internal: bad Vec")?
        } else {
            Ty::Unit
        };
        let arg = &margs[0];
        let at = self.peek(arg);
        let move_array = matches!(at, Some(Ty::Array(e, _)) if self.needs_drop(*e) || !self.prog.implements(*e, "Copy"));
        let iterator = |cx: &Self, t| cx.is_iterator_ty(t)
            || matches!(t, Ty::Ref(true, inner) if cx.is_iterator_ty(*inner));
        let paren = |e: &Expr| Expr::Paren(Box::new(e.clone()));
        let iter_e: Option<Expr> = match at {
            None => None,
            Some(t) if iterator(self, t) => None,
            Some(Ty::Ref(_, Ty::Array(..))) if matches!(strip_paren(arg), Expr::Ref(..)) => {
                Some(mcall(path_expr("__exr_arr"), "iter", vec![]))
            }
            Some(Ty::Ref(_, _)) => match strip_paren(arg) {
                Expr::Ref(_, inner) => Some(mcall(paren(inner), "iter", vec![])),
                _ => Some(mcall(paren(arg), "iter", vec![])),
            },
            // (values that need drop: moved into a Vec, whose into_iter yields them, as std's array IntoIter)
            // (the array itself evaluated first, below: a copy of it would lose what the type inference gave its
            // elements, `v.extend([OsString::from("-i"), path.join("x").into()])` (cc))
            Some(Ty::Array(..)) if move_array => Some(mcall(super::vec_from(path_expr("__exr_arr")), "into_iter", vec![])),
            Some(Ty::Array(..)) if matches!(bname.as_str(), "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet" | "VecDeque" | "LinkedList") => {
                Some(mcall(path_expr("__exr_arr"), "into_iter", vec![]))
            }
            Some(Ty::Array(..)) => Some(mcall(path_expr("__exr_arr"), "iter", vec![])),
            Some(_) => Some(mcall(paren(arg), "into_iter", vec![])),
        };
        let iter_e: Option<&'static Expr> = iter_e.map(|e| self.keep_expr(e));
        if let (Some(e), Some(t)) = (iter_e, at) { self.keep_to_std(e, t); }
        self.scopes.push(vec![]);
        // An array is first put in a local and then iter() is called (since a literal `[1, 2].iter()` is not a place)
        let array = match (at, strip_paren(arg)) {
            (Some(Ty::Array(..)), _) => Some(arg),
            (Some(Ty::Ref(_, Ty::Array(e, _))), Expr::Ref(_, inner)) => {
                if self.needs_drop(**e) {
                    return err(SP, "`extend` with an array of values that need drop is not supported");
                }
                Some(inner.as_ref())
            }
            _ => None,
        };
        if let Some(array) = array {
            // The iterator borrows the temporary, but a copied element
            // still holds any references from the array expression.
            self.bk_frame();
            let value = self.expr(array, None);
            let srcs = self.bk_frame_end();
            let (v, t) = value?;
            self.bind("__exr_arr".into(), t, v);
            self.bk_def_named("__exr_arr", &srcs, array);
        }
        // (what the iterator holds (`v.iter()` of `v.extend(&v)`): the `__exr_ext` local holds it until the call)
        self.bk_frame();
        let r = match iter_e {
            Some(e) => self.expr(e, None),
            None => self.expr(arg, None),
        };
        let srcs = self.bk_frame_end();
        let (mut v, mut t) = r?;
        if t == Ty::Never {
            self.scopes.pop();
            return Ok(Some((None, Ty::Never)));
        }
        // (an argument whose type the inference did not know, syn's `self.messages.extend(another.messages)`: once
        // lowered, a collection's `into_iter()` (a reference's `iter()`), as for a known one)
        if at.is_none() && iter_e.is_none() && !iterator(self, t) && matches!(t, Ty::Struct(_) | Ty::Ref(..)) {
            self.bind("__exr_ext0".into(), t, v);
            let m = if matches!(t, Ty::Ref(..)) { "iter" } else { "into_iter" };
            let e: &Expr = self.keep_expr(mcall(path_expr("__exr_ext0"), m, vec![]));
            self.keep_to_std(e, t);
            let (v2, t2) = self.expr(e, None)?;
            v = v2;
            t = t2;
        }
        let item = self.prog.assoc_of(t, "Item");
        // Extend matches the iterator's item type. Only Extend<&T>
        // copies items, and it needs T: Copy.
        let by_ref = accepts_refs && matches!(item, Some(Ty::Ref(false, i)) if *i == elem);
        if accepts_refs && matches!(t, Ty::Ref(true, _)) && let Some(actual) = item
            && actual != elem && !(by_ref && self.prog.implements(elem, "Copy"))
            && [elem, actual].into_iter().all(|a| !self.prog.has_param(a) && !has_hole(self.prog, a) && !self.prog.names_placeholder(a, 0))
        {
            return err(SP, format!("the trait bound `{}: Extend<{}>` is not satisfied (E0277)", self.prog.tn(rt), self.prog.tn(actual)));
        }
        // (a map's key and value: its first two arguments, before a HashMap's hasher)
        let pair_refs = matches!(bname.as_str(), "HashMap" | "BTreeMap") && matches!(item, Some(Ty::Struct(pair))
            if self.prog.is_tuple(pair) && matches!(self.prog.structs[pair as usize].args.as_slice(), [Ty::Ref(false, k), Ty::Ref(false, v)]
                if self.prog.structs[sid as usize].args.get(..2) == Some(&[**k, **v][..])));
        // (`v.extend(&[a])` of a `Vec<T>` whose T is not Copy, `s.extend([1])` of a String)
        if self.user_code && let Some(item) = item && !has_hole(self.prog, item) && !has_hole(self.prog, rt)
            && let Some(message) = self.unmet_item_goal(rt, "Extend", item)
        {
            return err(expr_start(arg), message);
        }
        self.bind("__exr_ext".into(), t, v);
        self.bk_def_named("__exr_ext", &srcs, iter_e.unwrap_or(arg));
        // Keep the iterator alive through the call. As in a for loop,
        // only the items can pass borrows to the destination collection.
        if item.is_some_and(|ty| borrowck::holds_no_closure(self.prog, ty)) {
            if self.bk_on() && matches!(bname.as_str(), "HashMap" | "BTreeMap")
                && let Some(source) = self.bk_extended_views(arg)
                && let Some(it) = self.bk_local_of("__exr_ext")
            {
                self.bk.iter_items.insert(it, source);
            } else {
                self.bk_iter_items("__exr_ext", &srcs);
            }
        }
        let r = Expr::Paren(receiver.clone());
        let method = if by_ref { "__extend_ref" } else if pair_refs { "__extend_pair_refs" } else { "extend" };
        let e = mcall(r, method, vec![path_expr("__exr_ext")]);
        let e = self.keep_expr(e);
        // (the argument was evaluated before: the receiver's `&mut` is taken while it is held (as an operator's, not
        // two-phase after it), so an iterator of the receiver (`v.extend(v.iter())`) conflicts with it (E0502))
        self.bk.op_call = e as *const Expr as usize;
        let res = self.expr(e, expected)?;
        self.pop_scope();
        Ok(Some(res))
    }
}

impl Cx<'_> {
    /// The loop that break / continue goes to (without a label, the innermost loop; labeled blocks are skipped)
    pub(crate) fn loop_index(&self, label: Option<&str>, is_break: bool) -> Option<usize> {
        self.loops.iter().rposition(|l| match label {
            Some(n) => l.label.as_deref() == Some(n) && (is_break || !l.is_block),
            None => !l.is_block,
        })
    }

    /// `'a: { .. break 'a v; .. }`
    pub(crate) fn labeled_block(&mut self, label: String, blk: &PBlock, expected: Option<Ty>) -> R<V> {
        let exit = self.b.create_block();
        // (an unannotated `let`'s initializer: its `break 'a v`s get the hint (Cx::loop_hints), and its tail, unless a
        // `break 'a w` before it gave the type it is coerced to (Bk::block_hint_lbl))
        let hint = self.bk.block_hint;
        if hint.is_some() {
            self.bk.block_hint_lbl = Some(exit);
        }
        self.loops.push(Loop {
            cont: exit,
            brk: exit,
            breaks: 0,
            label: Some(label),
            val: expected.filter(|_| false),
            is_block: true,
            depth: self.scopes.len(),
            temps: self.temps.len(),
            borrow_temps: self.bk.stmt_temps.len(),
            no_value: None,
        });
        if let Some(a) = hint {
            self.loop_hints.push((exit, a));
        }
        let (v, t) = self.block(blk, expected)?;
        let lp = self.loops.pop().unwrap();
        if hint.is_some() {
            self.loop_hints.retain(|(b, _)| *b != exit);
        }
        if lp.breaks == 0 {
            return Ok((v, t));
        }
        // The tail value is also passed as exit's argument, the same as break
        if t != Ty::Never {
            if let Some(w) = lp.val {
                self.same(SP, t, w)?;
            } else if t != Ty::Unit {
                return err(SP, "a labeled block that breaks without a value must have type `()`");
            }
            let args: Vec<Value> = v.into_iter().collect();
            self.b.ins().jump(exit, &args);
        }
        self.b.switch_to_block(exit);
        self.bk_use_breaks(exit, blk as *const PBlock as usize, blk.spos.get(0).unwrap_or_default());
        match lp.val {
            Some(t) => Ok((self.b.block_params(exit).first().copied(), t)),
            None => Ok((None, Ty::Unit)),
        }
    }
}

/// Whether e calls an inherent fn without `self` that has impls for several instances of its type (std's
/// `NonZero::new` of each `NonZero<T>`): which impl it is, its literal arguments and where the result goes tell, as
/// only inference sees (zip's `const DEFAULT: Self = DateTime { datepart: NonZero::new(0b..).unwrap(), .. }` for a
/// `NonZero<u16>` field)
fn calls_instance_overload(prog: &crate::program::Program, e: &Expr, depth: u32) -> bool {
    if depth > 16 {
        return false;
    }
    let go = |x: &Expr| calls_instance_overload(prog, x, depth + 1);
    match e {
        Expr::Call(f, args) => {
            let overloaded = match &**f {
                Expr::Path(None, p) if let [.., owner, name] = p.segs.as_slice() && !args.is_empty() => {
                    prog.overloads.get(&format!("{}::{}", owner.name, name.name)).is_some_and(|group| {
                        let mut selfs = group.iter().filter_map(|&c| {
                            let s = &prog.sigs[c as usize];
                            (!s.has_self && s.impl_trait.is_none()).then_some(s.self_ty).flatten()
                        });
                        selfs.next().is_some_and(|first| selfs.any(|t| t != first))
                    })
                    // (or the one generic impl's, `impl<T: ZeroablePrimitive> NonZero<T> { const fn new(n: T) }`, of a
                    // literal argument: T is the one the expected result gives, as for a `let`'s)
                    || owner.args.is_empty() && args.iter().any(|a| matches!(a, Expr::Lit(..)))
                        && prog.index.get(&format!("{}::{}", owner.name, name.name)).is_some_and(|&id| {
                            let s = &prog.sigs[id as usize];
                            !s.has_self && s.impl_trait.is_none() && s.self_ty.is_some_and(|t| prog.has_param(t))
                        })
                }
                _ => false,
            };
            overloaded || go(f) || args.iter().any(go)
        }
        Expr::MethodCall(r, _, _, args, _) => go(r) || args.iter().any(go),
        Expr::Struct(_, fields, base) => fields.iter().any(|(_, x)| go(x)) || base.as_deref().is_some_and(go),
        Expr::Tuple(xs) | Expr::Array(xs) => xs.iter().any(go),
        Expr::Paren(x) | Expr::Ref(_, x) | Expr::Unary(_, x, _) | Expr::Cast(x, _) | Expr::Field(x, _, _) | Expr::Try(x) => go(x),
        Expr::Binary(_, a, b, _) | Expr::Index(a, b, _) | Expr::Repeat(a, b) => go(a) || go(b),
        _ => false,
    }
}

/// The (leading elements, `..` (and `x @ ..`), trailing elements) of a slice pattern
pub(crate) fn slice_parts(sp: &Pat) -> (Vec<&Pat>, Option<&Pat>, Vec<&Pat>) {
    let mut pre = vec![];
    let mut post = vec![];
    let mut rest = None;
    let Pat::Slice(elems) = sp else { return (pre, rest, post) };
    for e in elems {
        let is_rest = match e {
            Pat::Rest => true,
            Pat::Ident(_, _, _, Some(sub)) => matches!(&**sub, Pat::Rest),
            _ => false,
        };
        if is_rest && rest.is_none() {
            rest = Some(e);
        } else if rest.is_some() {
            post.push(e);
        } else {
            pre.push(e);
        }
    }
    (pre, rest, post)
}

impl Cx<'_> {
    /// The value of a local variable's location (in the form passed as a block argument: an address for aggregate types)
    pub(crate) fn loc_arg(&mut self, loc: Loc, t: Ty) -> Option<Value> {
        match loc {
            Loc::Var(v) => Some(self.b.use_var(v)),
            Loc::Slot(ss) if t.is_agg() => Some(self.b.ins().stack_addr(PTR, ss, 0)),
            Loc::Slot(ss) if self.stores_word_narrowly(t) => {
                let address = self.b.ins().stack_addr(PTR, ss, 0);
                Some(self.load_scalar(t, clif_ty(t).unwrap_or(PTR), address, 0))
            }
            Loc::Slot(ss) => Some(self.b.ins().stack_load(clif_ty(t).unwrap_or(PTR), ss, 0)),
            Loc::Ptr(v) => Some(v),
            Loc::Zst(_) | Loc::ForTail(_) => None,
        }
    }

    /// The type when made a block argument (None if size 0)
    pub(crate) fn param_ty(&self, t: Ty) -> Option<Type> {
        if t.is_agg() || t.is_fat() { Some(PTR) } else { clif_ty(t) }
    }

    /// The scrutinee of a slice pattern: (start, length, element type, the binding mode if through a reference)
    pub(crate) fn slice_scrutinee(&mut self, p: Place, span: Sp) -> R<(Value, Value, Ty, Option<bool>)> {
        let mut p = p;
        let mut rmode = None;
        loop {
            match p.ty() {
                Ty::Array(e, n) => {
                    let Place::Mem(a, o, _) = p else {
                        return err(span, "internal: array pattern on a register");
                    };
                    let base = self.addr_plus(a, o);
                    let len = self.b.ins().iconst(types::I64, n as i64);
                    return Ok((base, len, *e, rmode));
                }
                Ty::Slice(e) => {
                    let Place::Mem(a, o, _) = p else {
                        return err(span, "internal: bad slice place");
                    };
                    let fat = self.addr_plus(a, o);
                    let base = self.load_pointer_word(fat, 0);
                    let len = self.load_fat_metadata(fat, 0);
                    return Ok((base, len, *e, rmode));
                }
                Ty::Ref(m, Ty::Slice(e)) => {
                    let fat = match p {
                        Place::Mem(a, o, _) => self.addr_plus(a, o),
                        Place::Var(v, _) => self.b.use_var(v),
                        _ => return err(span, "internal: bad slice place"),
                    };
                    let base = self.load_pointer_word(fat, 0);
                    let len = self.load_fat_metadata(fat, 0);
                    return Ok((base, len, **e, Some(rmode.unwrap_or(m))));
                }
                Ty::Ref(m, _) => {
                    let (q, _) = self.pat_deref_once(p);
                    p = q;
                    rmode = Some(rmode.unwrap_or(m));
                }
                t => return err(span, format!("slice pattern on `{}`", self.prog.tn(t))),
            }
        }
    }

    /// The places of the leading and trailing elements
    pub(crate) fn slice_elems<'p>(
        &mut self,
        base: Value,
        len: Value,
        elem: Ty,
        pre: &[&'p Pat],
        post: &[&'p Pat],
    ) -> Vec<(Place, &'p Pat)> {
        let (es, _) = self.prog.size_align(elem);
        let mut out = vec![];
        for (i, sub) in pre.iter().enumerate() {
            let a = self.b.ins().iadd_imm_s(base, (i * es as usize) as i64);
            out.push((Place::Mem(a, 0, elem), *sub));
        }
        for (j, sub) in post.iter().enumerate() {
            let idx = self.b.ins().iadd_imm_s(len, -((post.len() - j) as i64));
            let off = self.b.ins().imul_imm_s(idx, es as i64);
            let a = self.b.ins().iadd(base, off);
            out.push((Place::Mem(a, 0, elem), *sub));
        }
        out
    }
}

impl Cx<'_> {
    /// Encodes a char as UTF-8 into a temporary slot and makes it a `&str` fat pointer
    pub(crate) fn char_to_str(&mut self, c: Value, span: Sp) -> R<Value> {
        let ss = self.b.create_stack_slot(4, 1);
        let buf = self.b.ins().stack_addr(PTR, ss, 0);
        let bt = Ty::Ptr(true, intern(Ty::U8));
        let (n, _) = self.call_named("__exr_char_utf8", vec![Ty::Unit], &[(c, Ty::Char), (buf, bt)], span)?;
        Ok(self.make_fat_v(buf, n.unwrap()))
    }

    /// Turns `recv.name(args)` into the prelude's `{prefix}{name}(recv, args)` (None if there is none).
    /// A `&str` parameter also accepts a char (encoded as UTF-8) and a `&String`
    pub(crate) fn helper_method(&mut self, prefix: &str, name: &str, mc: &Expr, recv: (Value, Ty)) -> R<Option<V>> {
        let Expr::MethodCall(_, _, turbofish, margs, _) = mc else { return Ok(None) };
        let mut f = format!("{prefix}{name}");
        let Some(&id) = self.prog.index.get(&f) else { return Ok(None) };
        // (a char for a `&str` pattern of a helper with a `_char` version: that one, which keeps the char by value. Its
        // iterator may outlive the call, `fn f(s: &str, c: char) -> impl Iterator<Item = &str> + '_ { s.rsplit(c) }`, and
        // a loop's turns, as char_to_str's slot does not)
        let sref = Ty::Ref(false, intern(Ty::Str));
        let by_value = format!("{f}_char");
        let id = match self.prog.index.get(&by_value) {
            Some(&cid)
                if self.prog.sigs[id as usize].params.iter().skip(1).zip(margs).any(|(&pt, a)| pt == sref && self.peek(a) == Some(Ty::Char)) =>
            {
                f = by_value;
                cid
            }
            _ => id,
        };
        let sig = self.prog.sigs[id as usize].clone();
        if sig.params.len() != margs.len() + 1 {
            return err(SP, format!("`{name}` takes {} arguments", sig.params.len() - 1));
        }
        let args: Vec<&Expr> = margs.iter().collect();
        // Those with real type arguments (`parse::<T>`) are ordinary calls
        if !sig.generics.iter().all(|g| g.0 == "G") {
            let exp = self.lets.get(&(mc as *const Expr as usize)).copied();
            return self.call_fn(id, Some(recv), &args, tf_of(turbofish), exp, SP).map(Some);
        }
        let mut vals = vec![recv];
        for (a, &pt) in args.iter().zip(&sig.params[1..]) {
            if pt == sref && self.peek(a) == Some(Ty::Char) {
                let (v, _) = self.expr(a, Some(Ty::Char))?;
                let Some(v) = v else { return Ok(Some((None, Ty::Never))) };
                let fat = self.char_to_str(v, SP)?;
                vals.push((fat, sref));
                continue;
            }
            let (v, mut t) = self.expr(a, Some(pt))?;
            if t == Ty::Never {
                return Ok(Some((None, Ty::Never)));
            }
            let mut v = v;
            // `&String` → `&str`
            if let (true, Ty::Ref(_, Ty::Struct(sid)), Some(val)) = (pt == sref, t, v) {
                if let Some((fat, ft)) = self.deref_to_slice(val, *sid, false) {
                    v = Some(fat);
                    t = ft;
                }
            }
            // `&&str` → `&str` (the address pointing at the fat pointer pair is itself the &str value)
            if let (Ty::Ref(_, Ty::Ref(_, Ty::Str)), true) = (t, pt == sref) {
                t = sref;
            }
            self.same(SP, t, pt)?;
            if let Some(v) = v {
                vals.push((v, t));
            }
        }
        self.call_named(&f, vec![Ty::Unit], &vals, SP).map(Some)
    }
}

impl Cx<'_> {
    /// A Range / RangeFrom / RangeTo / RangeInclusive / RangeToInclusive value written as a path or a field (`b.get(r)` with `r: Range<usize>`, #304): the
    /// range expression of its fields, `r.start..r.end`, which `get` / `get_mut` read as a written range
    pub(crate) fn range_of_value(&self, e0: &Expr) -> Option<Expr> {
        let e = e0;
        // (a place read again for each field: a path, a field, a deref of one (`(*r).clone()` with `r: &Range<usize>`))
        fn plain(e: &Expr) -> bool {
            match strip_paren(e) {
                Expr::Path(..) => true,
                Expr::Field(x, ..) => plain(x),
                Expr::Unary(op, x, _) => op == "*" && plain(x),
                _ => false,
            }
        }
        // (`r.clone()` of a place reads as the place: its fields are Copy indices)
        let e = match strip_paren(e) {
            Expr::MethodCall(x, m, _, a, _) if m == "clone" && a.is_empty() && plain(x) => x,
            x if plain(x) => x,
            _ => return None,
        };
        // (none where type inference met none)
        if !crate::ast_infer::RANGE_VALUES.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        // (`r.clone()` of `r: &Range<usize>`: the Range behind the reference, which the clone copies; a bare `&Range` is
        // no index)
        let cloned = !std::ptr::eq(e, strip_paren(e0));
        let Some(Ty::Struct(sid)) = self.peek(e).map(|t| if cloned { self.strip_refs(t) } else { t }) else { return None };
        let b = self.prog.base_of(sid) as usize;
        if !self.prog.struct_item.get(b).is_some_and(|&i| i >= self.prog.prelude_from) {
            return None;
        }
        Self::range_fields(&self.prog.structs[b].name, e)
    }

    /// The written range of a range value's fields: `e.start..e.end` of a Range, and so on (None for another type)
    pub(crate) fn range_fields(name: &str, e: &Expr) -> Option<Expr> {
        let f = |x: &str| Some(Box::new(Expr::Field(Box::new(Expr::Paren(Box::new(e.clone()))), x.to_string(), Default::default())));
        match name {
            "Range" => Some(Expr::Range(f("start"), f("end"), false)),
            "RangeFrom" => Some(Expr::Range(f("start"), None, false)),
            "RangeTo" => Some(Expr::Range(None, f("end"), false)),
            // (an exhausted one (`done`, which next() sets with its ends equal) starts past its end, as std's
            // into_slice_range: `[start, end + 1][done as usize]`, an empty range at end + 1)
            "RangeInclusive" => {
                let past = Expr::MethodCall(f("end")?, "wrapping_add".into(), vec![], vec![Expr::Lit("1usize".to_string(), crate::parse::Pos::default())], Default::default());
                let done = Expr::Cast(f("done")?, Box::new(crate::parse::Ty::Path(None, crate::acg::path_of("usize"))));
                let start = Expr::Index(Box::new(Expr::Array(vec![*f("start")?, past])), Box::new(done), Default::default());
                Some(Expr::Range(Some(Box::new(start)), f("end"), true))
            }
            "RangeToInclusive" => Some(Expr::Range(None, f("end"), true)),
            "RangeFull" | "__p_RangeFull" => Some(Expr::Range(None, None, false)),
            _ => None,
        }
    }

    /// The (lo, hi) of a range `a..b` / `a..=b` / `..b` / `a..`
    pub(crate) fn range_bounds(&mut self, rg: &Expr, len: Value) -> R<(Value, Value)> {
        let Expr::Range(start, end, inclusive) = rg else {
            return err(SP, "internal: expected a range");
        };
        let lo = match start {
            Some(e) => {
                let (v, t) = self.expr(e, Some(Ty::Usize))?;
                self.same(SP, t, Ty::Usize)?;
                v.unwrap()
            }
            None => self.b.ins().iconst(types::I64, 0),
        };
        let hi = match end {
            Some(e) => {
                let (v, t) = self.expr(e, Some(Ty::Usize))?;
                self.same(SP, t, Ty::Usize)?;
                let v = v.unwrap();
                if *inclusive { self.b.ins().iadd_imm_s(v, 1) } else { v }
            }
            None => len,
        };
        Ok((lo, hi))
    }

    /// Whether byte position idx (<= len) is a UTF-8 char boundary (0/1 as an i8)
    pub(crate) fn char_boundary(&mut self, ptr: Value, len: Value, idx: Value) -> Value {
        let done = self.b.create_block();
        let res = self.b.append_block_param(done, types::I8);
        let load = self.b.create_block();
        let at_end = self.b.ins().icmp(IntCC::Equal, idx, len);
        let one = self.b.ins().iconst(types::I8, 1);
        self.b.ins().brif(at_end, done, &[one], load, &[]);
        self.b.switch_to_block(load);
        let a = self.b.ins().iadd(ptr, idx);
        let byte = self.b.ins().load(types::I8, mf(), a, 0);
        let top = self.b.ins().band_imm_u(byte, 0xC0);
        let ok = self.b.ins().icmp_imm_u(IntCC::NotEqual, top, 0x80);
        self.b.ins().jump(done, &[ok]);
        self.b.switch_to_block(done);
        res
    }
}

// --- clone (derive(Clone) etc.) ---------------------------------------------------

impl Cx<'_> {
    /// `x.clone()` (a type without its own clone method): integers etc. are read as is, others use __exr_clone::<T>
    pub(crate) fn clone_call(&mut self, mc: &Expr) -> R<Option<V>> {
        let Expr::MethodCall(receiver, method, _, margs, span) = mc else { return Ok(None) };
        if method != "clone" || !margs.is_empty() {
            return Ok(None);
        }
        let receiver_ty = self.peek(receiver);
        // (a call that names std's Clone is not of the type's own `clone`)
        let names_clone = self.explicit_trait.as_ref().is_some_and(|(m, tr)| m == "clone" && tr == "Clone") && !self.prog.user_traits.contains("Clone");
        // A derived Clone takes &S before autoderef can reach S::clone(self).
        let derived_first = receiver_ty.is_some_and(|ty| self.prog.derived_clone_first(ty));
        // (a where clause of the fn's or of its impl's header gives the referent Clone, `impl<T> P<T> where P<T>:
        // Clone`: the value's clone, a `P<T>`, below)
        let by_where = matches!(receiver_ty, Some(Ty::Ref(false, i)) if !matches!(i, Ty::Ref(..)) && self.prog.where_clone(self.root, *i));
        if let Some(pt) = receiver_ty.filter(|_| !by_where) {
            // (std's `Vec<N>`, `[N; 2]`, `Ref<N>`: with no Clone, nor any type it derefs to)
            if self.user_code && self.explicit_trait.is_none() && let Some(message) = self.std_method_missing(pt, "clone", "Clone") {
                return err(span.at, message);
            }
            if self.explicit_trait.is_none() && self.prog.struct_index.contains_key("ManuallyDrop") {
                let declared = self.gen_ty(receiver, 0).map(|ty| (self.root, ty));
                if let Some(want) = self.prog.manually_drop_ref_clone(pt, declared) {
                    let (value, ty) = self.operand(receiver, Some(pt), false)?;
                    return Ok(Some(self.deref_refs(value, ty, want)));
                }
            }
            // (`r.clone()` with `r: &&X`: the `&X`, `<&X as Clone>::clone` at the receiver as it is; and in generic
            // code what the written type's bounds choose (`t.clone()` of `t: &T` with T = &X: the &X, the T))
            if matches!(pt, Ty::Ref(..)) && self.explicit_trait.as_ref().is_none_or(|(_, t)| t.rsplit("::").next() == Some("Clone")) {
                let declared = self.gen_ty(receiver, 0).map(|ty| (self.root, ty));
                if let Some(want) = self.prog.ref_clone(pt, declared) {
                    let (value, ty) = self.operand(receiver, Some(pt), false)?;
                    return Ok(Some(self.deref_refs(value, ty, want)));
                }
            }
            // (`r.clone()` with `r: &S` and S not Clone: the reference's own clone, a copy of r (`&S`). Not Clone: a type
            // of the program with no clone and no derive, or an instance with such an argument (`Option<NoClone>`), but
            // for the shared pointers)
            // (neither when a trait of the program gives S a `clone` (a default fn of `impl Duplicate for S {}`): that is
            // the method called)
            // (a method: an associated `fn clone() -> S` is not called by `r.clone()`)
            // (nor by one that names Clone, or where the trait has no impl for S or is not in scope)
            let user_clone = |sid: u32| self.prog.trait_clone_fns && !names_clone
                && self.prog.applicable_self_default_method(sid, "clone")
                    .is_some_and(|d| self.explicit_trait.is_some() || !self.user_code || !self.struct_trait_out_of_scope(d, sid, "clone"));
            if let Ty::Box(inner @ Ty::Struct(sid)) = pt
                && self.prog.lacks_clone_trait(*inner)
                && self.prog.std_method(*sid, "clone").is_some()
                && self.prog.boxed_clone_impl(pt).is_none()
            {
                return Ok(None);
            }
            // A box can use Clone only when its payload supports it. Leave
            // user-defined methods to ordinary trait and autoderef lookup.
            if let Ty::Box(payload) = pt
                && self.user_code
                && self.explicit_trait.as_ref().is_none_or(|(_, t)| t.rsplit("::").next() == Some("Clone"))
                && !self.prog.trait_clone_fns
                && !self.prog.blanket.contains_key("clone")
                && self.prog.prim_method(pt, "clone").is_none()
                && match *payload {
                    Ty::Dyn(..) => self.prog.ref_own_method(*payload, "clone").is_none(),
                    Ty::Struct(sid) => !self.prog.has_deref(sid) && self.not_clone(*payload, 0),
                    _ => false,
                }
            {
                return err(span.at, format!(
                    "the method `clone` exists for struct `{}`, but its trait bounds were not satisfied (E0599)",
                    self.prog.tn(pt)
                ));
            }
            // (a closure's Clone is the compiler's, and asks it of each capture: E0277 for one that is not, also through
            // a reference, which rustc does not copy then)
            let closure_err = |sid: u32| -> Option<String> {
                if !self.prog.is_closure(self.prog.base_of(sid)) {
                    return None;
                }
                let f = self.prog.structs[sid as usize].fields.iter().find(|f| self.not_clone(f.1, 1))?;
                Some(format!("the trait bound `{}: Clone` is not satisfied (E0277)", self.prog.tn(f.1)))
            };
            if let Ty::Ref(false, i @ Ty::Struct(isid)) = pt {
                if self.not_clone(*i, 0) && !user_clone(*isid) {
                    if let (Some(m), true) = (closure_err(*isid), self.user_code) {
                        return err(SP, m);
                    }
                    return self.operand(receiver, None, false).map(Some);
                }
            }
            // (E0599: a value of a type surely not Clone and with no Deref to take its clone through: a derive whose
            // bounds an argument does not meet (`Bar<NotClone>`), or a type of the program's with no clone)
            if let (Ty::Struct(sid), true) = (pt, self.user_code) {
                let b = self.prog.base_of(sid);
                if self.not_clone(pt, 0) && self.prog.std_method(sid, "deref").is_none() && self.prog.std_method(b, "deref").is_none() && !user_clone(sid) {
                    if let Some(m) = closure_err(sid) {
                        return err(SP, m);
                    }
                    let derived = self.prog.derived.get(&b).is_some_and(|d| d.iter().any(|x| x == "Clone"));
                    let what = if self.prog.structs[b as usize].is_enum { "enum" } else { "struct" };
                    let tn = self.prog.tn(pt);
                    // (in a placeholder instance whose environment is its parameters' bounds (no where clause, which
                    // may give `P<T>: Clone`), the solver's when no argument decides it: a type of the program's with
                    // no Clone impl at all, or a derived one for an argument that is a parameter's placeholder whose
                    // bounds have no Clone)
                    let code = if !self.env_rigid || !self.prog.holds_placeholder(pt, 0) {
                        "(E0599)"
                    } else if !derived && !self.prog.impls.contains(&(b, "Clone".to_string())) && !self.prog.blanket_traits.contains("Clone") {
                        super::RIGID_METHOD_BOUND
                    } else if derived
                        && self.prog.structs[sid as usize].args.iter().any(|&a| matches!(a, Ty::Struct(p) if self.prog.is_placeholder(p) && self.prog.placeholder_owner(p).is_some()) && self.not_clone(a, 1))
                    {
                        super::RIGID_METHOD_BOUND
                    } else {
                        "(E0599)"
                    };
                    return err(SP, if derived {
                        format!("the method `clone` exists for {what} `{tn}`, but its trait bounds were not satisfied {code}")
                    } else {
                        format!("no method named `clone` found for {what} `{tn}` in the current scope {code}")
                    });
                }
            }
            // (`w.clone()` of a type with no Clone that derefs, `W: Deref<Target = String>` or std's LazyLock: rustc's
            // probe goes on to the target, whose clone it is (a `String`), `(*w).clone()`)
            if let (Ty::Struct(sid), true, None) = (pt, self.user_code, &self.explicit_trait) {
                let b = self.prog.base_of(sid);
                let lazy = matches!(self.prog.structs[b as usize].name.as_str(), "LazyLock" | "LazyCell") && self.prog.struct_item.get(b as usize).is_some_and(|&ii| ii >= self.prog.prelude_from);
                if let Some(target) = self.deref_target(sid).or_else(|| self.deref_target(b))
                    && !user_clone(sid)
                    && (lazy || self.prog.unwind_safe == Some(b) || self.not_clone(pt, 0))
                {
                    // (a target with no Clone either: the probe goes on through the target's own Deref, `W: Deref<Target
                    // = U>`, `U: Deref<Target = String>`, to the first step that has a clone, `(**w).clone()`; with none,
                    // E0599 at the type)
                    let (mut step, mut derefs) = (target, 1);
                    while self.not_clone(step, 0) && derefs < 8 {
                        let Ty::Struct(t) = step else { break };
                        let Some(next) = self.deref_target(t).or_else(|| self.deref_target(self.prog.base_of(t))) else { break };
                        step = next;
                        derefs += 1;
                    }
                    if self.not_clone(step, 0) {
                        let what = if self.prog.structs[b as usize].is_enum { "enum" } else { "struct" };
                        return err(SP, format!("no method named `clone` found for {what} `{}` in the current scope (E0599)", self.prog.tn(pt)));
                    }
                    let place = (0..derefs).fold(receiver.clone(), |r, _| Box::new(Expr::Paren(Box::new(Expr::Unary("*".into(), r, Default::default())))));
                    let d = self.keep_expr(mcall(*place, "clone", vec![]));
                    return self.expr(d, None).map(Some);
                }
            }
            let mut t = pt;
            while let Ty::Ref(_, i) = t {
                if t.is_fat() {
                    break;
                }
                t = *i;
            }
            if let Ty::Struct(sid) = t {
                if !derived_first && (self.called_method(sid, "clone").is_some() || user_clone(sid)) {
                    return Ok(None);
                }
            }
        }
        // (the clone of `&str` / `&[T]` is a copy of the reference)
        let track_sources = self.bk_on() && matches!(receiver_ty,
            Some(Ty::Ref(_, inner)) if self.bk_ty(*inner) == (false, true));
        if track_sources {
            self.bk_frame();
        }
        let operand = self.operand(receiver, None, true);
        let sources = if track_sources { self.bk_frame_end_quiet() } else { vec![] };
        let (v, vt) = operand?;
        // Unit is a completed value with no register, including a cloned
        // generic state argument to a subsequent call.
        if vt == Ty::Unit { return Ok(Some((None, Ty::Unit))); }
        let Some(v) = v else { return Ok(Some((None, Ty::Never))) };
        let (a, t) = self.ord_addr(v, vt);
        // (when, after evaluating without knowing the type, it turns out to be a type with its own clone)
        if let Ty::Struct(sid) = t {
            if !derived_first && let Some(id) = self.called_method(sid, "clone") {
                for source in sources {
                    self.bk.src(source);
                }
                return self.call_fn(id, Some((a, Ty::Ref(false, intern(t)))), &[], None, None, SP).map(Some);
            }
        }
        if matches!(vt, Ty::Ref(_, inner) if *inner == t) {
            // Carry the pointee's existing references into the cloned value.
            self.bk_copy_out(&sources, t);
        } else {
            for source in sources {
                self.bk.src(source);
            }
        }
        // (a type that needs no drop but has a hand-written Clone in it is cloned by it, as derive(Clone) calls it)
        if self.clone_trivial(t, 0) {
            if t.is_agg() {
                // An aggregate value is represented by its address. The clone needs its
                // own storage so a mutable borrow of it cannot write to the original.
                let cloned = self.temp_fresh(t);
                self.copy(cloned, a, t);
                return Ok(Some((Some(cloned), t)));
            }
            let p = Place::Mem(a, 0, t);
            return Ok(Some(self.read(p)));
        }
        if !self.prog.index.contains_key("__exr_clone") {
            return err(SP, "internal: `__exr_clone` is missing from the prelude");
        }
        let r = Ty::Ref(false, intern(t));
        self.call_named("__exr_clone", vec![t], &[(a, r)], SP).map(Some)
    }

    /// Whether t is surely not Clone (clone_call): Program::surely_not_clone
    fn not_clone(&self, t: Ty, depth: u32) -> bool {
        self.prog.surely_not_clone(t, depth)
    }

    /// rustc's E0599 for a call of the method of std's plain trait tr (`v.cmp(&w)`, `o.to_string()`, `v.clone()`) on a
    /// value of a generic type of std's, an array, a slice or a Box, or a reference to one, when neither the type nor any
    /// that its derefs reach has the trait, nor is an Iterator with a method of the name (`Vec<N>`, `Box<[N]>`,
    /// `MutexGuard<N>` of an N without it). None where one may have it, or a trait of the program's has a method of the
    /// name
    pub(crate) fn std_method_missing(&self, t: Ty, method: &str, tr: &str) -> Option<String> {
        let prog = self.prog;
        let of_std = |sid: u32| prog.is_tuple(sid) || prog.struct_item.get(prog.base_of(sid) as usize).is_some_and(|&item| item >= prog.prelude_from);
        match self.strip_refs(t) {
            Ty::Array(..) | Ty::Slice(_) | Ty::Box(_) => {}
            Ty::Struct(sid) if !prog.structs[sid as usize].args.is_empty() && of_std(sid) => {}
            _ => return None,
        }
        if prog.user_traits.contains(tr) {
            return None;
        }
        let lacks = |t: Ty, tr: &str| {
            if prog.names_placeholder(t, 0) { prog.tdb.caller_lacks(prog, t, tr, "", None, &[], &[]).is_some() } else { prog.std_bound_fails(t, tr, &|_| None).is_some() }
        };
        let copies = matches!(method, "clone" | "to_owned");
        let iterates = |t: Ty| matches!(method, "eq" | "ne" | "lt" | "le" | "gt" | "ge" | "partial_cmp" | "cmp" | "max" | "min") && !lacks(t, "Iterator");
        let mut step = t;
        for _ in 0..16 {
            let missing = match step {
                // (a shared reference's own clone; the other traits are the target's)
                Ty::Ref(mutable, _) if copies => mutable,
                Ty::Ref(..) => true,
                Ty::Str => method == "clone",
                Ty::Slice(item) if method == "to_owned" => lacks(*item, "Clone"),
                Ty::Slice(item) => matches!(tr, "Clone" | "ToString") || lacks(*item, tr),
                Ty::Dyn(..) => false,
                // (a float's own)
                Ty::F32 | Ty::F64 if matches!(method, "max" | "min" | "clamp") => false,
                Ty::Struct(sid) if !of_std(sid) && self.called_method(sid, method).is_some() => false,
                _ if method == "to_owned" && !prog.is_placeholder_ty(step) => lacks(step, "Clone"),
                _ => lacks(step, tr) && !iterates(step),
            };
            if !missing {
                return None;
            }
            let Some(next) = prog.probe_step(step) else {
                if super::p2_call::user_trait_method(self, method) || matches!(tr, "PartialEq" | "PartialOrd") && prog.compares_with_others() {
                    return None;
                }
                let compared = if matches!(tr, "PartialEq" | "PartialOrd" | "Ord") { self.unmet_cmp_method(t, method, tr) } else { None };
                return compared.or_else(|| Some(self.method_bounds_unmet(t, method)));
            };
            step = next;
        }
        None
    }

    /// rustc's E0599 for the method of a trait of std's that a value of type t lacks
    fn method_bounds_unmet(&self, t: Ty, method: &str) -> String {
        let prog = self.prog;
        let code = if prog.names_placeholder(t, 0) { super::RIGID_METHOD_BOUND } else { "(E0599)" };
        let shown = crate::traits::display_ty(prog, t);
        let what = match t {
            Ty::Ref(true, _) => "mutable reference",
            Ty::Ref(..) => "reference",
            Ty::Array(..) => "array",
            Ty::Slice(_) => "slice",
            Ty::Struct(sid) if prog.is_tuple(sid) => "tuple",
            Ty::Struct(sid) if prog.structs[prog.base_of(sid) as usize].is_enum => "enum",
            _ => "struct",
        };
        // (std's `impl<T: Display + ?Sized> Display for Ref<'_, T>` and the like are there, their bounds are not met)
        let nested = |sid: u32| matches!(self.std_struct_name(sid), "Pin" | "Cow" | "Ref" | "RefMut" | "MutexGuard" | "RwLockReadGuard" | "RwLockWriteGuard");
        if method == "to_string" && !matches!(t, Ty::Ref(..)) && !matches!(t, Ty::Struct(sid) if nested(sid)) {
            return format!("`{shown}` doesn't implement `std::fmt::Display` {code}");
        }
        format!("the method `{method}` exists for {what} `{shown}`, but its trait bounds were not satisfied {code}")
    }

    /// The body of `__exr_clone::<T>(x: &T) -> T`
    pub(crate) fn clone_glue_body(&mut self, sig: &FnSig) -> R<()> {
        let entry = self.b.create_block();
        self.b.switch_to_block(entry);
        self.b.seal_block(entry);
        let mut ps = self.entry_params(sig);
        let Some(Ty::Ref(_, t)) = sig.params.first() else {
            return Err("internal: bad clone glue signature".into());
        };
        let t = **t;
        if is_sret(sig) {
            let dst = ps.remove(0);
            let src = ps[0];
            self.clone_into(src, dst, t)?;
            self.return_place(dst, t);
        } else {
            let src = ps[0];
            match clif_ty(t) {
                Some(ct) => {
                    // (types that need drop even though they are scalar, such as Box, are cloned before being returned)
                    let tmp = self.temp(t);
                    self.clone_into(src, tmp, t)?;
                    let v = self.load_scalar(t, ct, tmp, 0);
                    self.b.ins().return_(&[v]);
                }
                None => {
                    self.b.ins().return_(&[]);
                }
            }
        }
        Ok(())
    }

    /// If a field panics, drop the fields that finished cloning in reverse
    /// order. The aggregate owns them all as soon as initialization succeeds.
    fn clone_fields(&mut self, src: Value, dst: Value, fields: Vec<(String, Ty, u32)>) -> R<()> {
        let mut head = None;
        let n = fields.len();
        for (i, (_, ty, offset)) in fields.into_iter().enumerate() {
            let from = self.addr_plus(src, offset as i32);
            let to = self.addr_plus(dst, offset as i32);
            self.clone_elem(from, to, ty)?;
            if i + 1 < n && self.needs_drop(ty) {
                if head.is_none() { head = self.save_cleanup_head(); }
                if head.is_some() {
                    let flag = self.new_flag(true);
                    self.register_cleanup(Loc::Ptr(to), ty, flag, 0);
                }
            }
        }
        if let Some(head) = head { self.restore_cleanup_head(head); }
        Ok(())
    }

    /// Writes the clone of the value of t at src to dst
    pub(crate) fn clone_into(&mut self, src: Value, dst: Value, t: Ty) -> R<()> {
        if self.clone_trivial(t, 0) {
            self.copy(dst, src, t);
            return Ok(());
        }
        let explicit = match t {
            // Cloning a field uses its Clone implementation. An
            // inherent method of the same name can return another type.
            Ty::Struct(sid) if self.prog.derived.get(&self.prog.base_of(sid))
                .is_some_and(|traits| traits.iter().any(|name| name == "Clone")) => None,
            Ty::Struct(sid) => self.prog.std_method(sid, "clone"),
            Ty::Box(_) => self.prog.boxed_clone_impl(t),
            _ => None,
        };
        if let Some(id) = explicit {
            let sig0 = self.prog.sigs[id as usize].clone();
            let (fid, sig) = if sig0.is_generic() {
                let mut sol = vec![None; sig0.generics.len()];
                if let Some(st) = sig0.self_ty {
                    self.prog.match_ty(st, t, &mut sol);
                }
                let r = Ty::Ref(false, intern(t));
                self.resolve_call(id, &[r], sol, None, SP)?
            } else {
                (id, sig0)
            };
            let f = self.fref(fid, &sig);
            if is_sret(&sig) {
                self.call_abi(f, &sig, &[dst, src]);
            } else {
                let call = self.call_abi(f, &sig, &[src]);
                if let Some(&v) = self.b.inst_results(call).first() {
                    self.b.ins().store(mf(), v, dst, 0);
                }
            }
            return Ok(());
        }
        match t {
            Ty::Struct(sid) => {
                let sd = &self.prog.structs[sid as usize];
                if !sd.is_enum {
                    let fields = sd.fields.clone();
                    // (std's `impl<T: Clone> Clone for vec::IntoIter<T>`: the elements not taken yet, as a Vec of them)
                    if let [(_, vec @ Ty::Struct(vs), vec_at), (_, Ty::Usize, taken_at)] = *fields.as_slice()
                        && self.std_struct_name(sid) == "IntoIter" && let Some((data_at, len_at, element)) = self.vec_fields(vs)
                    {
                        let left = self.temp(vec);
                        let (from, to) = (self.addr_plus(src, vec_at as i32), self.addr_plus(dst, vec_at as i32));
                        self.copy(left, from, vec);
                        let taken = self.load_pointer_word(src, taken_at as i32);
                        let size = self.prog.size_align(element).0;
                        let skipped = self.b.ins().imul_imm_s(taken, size as i64);
                        let (data, len) = (self.load_pointer_word(left, data_at as i32), self.load_pointer_word(left, len_at as i32));
                        let (data, len) = (self.b.ins().iadd(data, skipped), self.b.ins().isub(len, taken));
                        self.b.ins().store(mf(), data, left, data_at as i32);
                        self.b.ins().store(mf(), len, left, len_at as i32);
                        self.clone_into(left, to, vec)?;
                        let none = self.b.ins().iconst(PTR, 0);
                        self.b.ins().store(mf(), none, dst, taken_at as i32);
                        return Ok(());
                    }
                    self.clone_fields(src, dst, fields)?;
                    return Ok(());
                }
                // enum: copy the discriminant and clone that variant's fields
                let variants: Vec<(i128, Vec<(String, Ty, u32)>)> = sd.variants.iter().map(|v| (v.discr, v.fields.clone())).collect();
                let tag = self.load_tag(src, 0, sid);
                // (first copy bitwise, then overwrite the fields that need it with clones)
                self.copy(dst, src, t);
                let done = self.b.create_block();
                for (d, fs) in variants {
                    // (a variant whose fields all clone by their bytes is the copy above; one with a clone of its own
                    // in it is cloned, as derive(Clone) calls it)
                    if fs.iter().all(|f| self.clone_trivial(f.1, 0)) {
                        continue;
                    }
                    let yes = self.b.create_block();
                    let next = self.b.create_block();
                    let c = self.tag_eq(tag, d);
                    self.b.ins().brif(c, yes, &[], next, &[]);
                    self.b.switch_to_block(yes);
                    self.clone_fields(src, dst, fs)?;
                    self.b.ins().jump(done, &[]);
                    self.b.switch_to_block(next);
                }
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(done);
                Ok(())
            }
            Ty::Array(e, n) => {
                let (es, _) = self.prog.size_align(*e);
                // Array Clone drops the initialized prefix in index order.
                // Link its flags in reverse and arm each only after success.
                let head = if n > 1 && self.needs_drop(*e) { self.save_cleanup_head() } else { None };
                let mut flags = Vec::new();
                if head.is_some() {
                    for i in (0..n - 1).rev() {
                        let flag = self.new_flag(false);
                        self.register_cleanup(Loc::Ptr(dst), *e, flag, (i * es) as i32);
                        flags.push(flag);
                    }
                }
                for i in 0..n {
                    let (s2, d2) = (self.addr_plus(src, (i * es) as i32), self.addr_plus(dst, (i * es) as i32));
                    self.clone_elem(s2, d2, *e)?;
                    if let Some(flag) = flags.pop() {
                        let one = self.b.ins().iconst(types::I8, 1);
                        self.b.ins().stack_store(one, flag, 0);
                    }
                }
                if let Some(head) = head { self.restore_cleanup_head(head); }
                Ok(())
            }
            // (`Box<str>` / `Box<[T]>`: the (pointer, length) pair's elements into a new allocation of that length (#315))
            Ty::Box(inner @ (Ty::Str | Ty::Slice(_))) => {
                let e = if let Ty::Slice(e) = inner { **e } else { Ty::U8 };
                let (es, align) = self.prog.size_align(e);
                let op = self.load_pointer_word(src, 0);
                let n = self.load_fat_metadata(src, 0);
                // (no bytes for zero-sized elements: the allocation is one byte, at the least)
                let bytes = self.b.ins().imul_imm_s(n, es as i64);
                let one = self.b.ins().iconst(types::I64, 1);
                let sz = if self.global_hook("__exr_global_box_alloc").is_some() { bytes } else { self.b.ins().umax(bytes, one) };
                let np = self.alloc_box(sz, align)?;
                if !self.clone_trivial(e, 0) {
                    let head = self.b.create_block();
                    let body = self.b.create_block();
                    let done = self.b.create_block();
                    let i = self.b.declare_var(types::I64);
                    let z = self.b.ins().iconst(types::I64, 0);
                    self.b.def_var(i, z);
                    self.b.ins().jump(head, &[]);
                    self.b.switch_to_block(head);
                    let iv = self.b.use_var(i);
                    let more = self.b.ins().icmp(IntCC::UnsignedLessThan, iv, n);
                    self.b.ins().brif(more, body, &[], done, &[]);
                    self.b.switch_to_block(body);
                    let off = self.b.ins().imul_imm_s(iv, es as i64);
                    let (s2, d2) = (self.b.ins().iadd(op, off), self.b.ins().iadd(np, off));
                    self.clone_elem(s2, d2, e)?;
                    let next = self.b.ins().iadd_imm_s(iv, 1);
                    self.b.def_var(i, next);
                    self.b.ins().jump(head, &[]);
                    self.b.switch_to_block(done);
                } else {
                    self.libc_call("memcpy", &[np, op, bytes]);
                }
                self.store_fat_parts(dst, np, n);
                Ok(())
            }
            Ty::Box(inner) if !matches!(inner, Ty::Dyn(_)) => {
                let (size, align) = self.prog.size_align(*inner);
                let n = if self.global_hook("__exr_global_box_alloc").is_some() { size } else { size.max(1) };
                let sz = self.b.ins().iconst(types::I64, n as i64);
                let np = self.alloc_box(sz, align)?;
                let op = self.load_pointer_word(src, 0);
                self.clone_elem(op, np, *inner)?;
                self.b.ins().store(mf(), np, dst, 0);
                Ok(())
            }
            t => Err(format!("`{}` cannot be cloned", self.prog.tn(t))),
        }
    }

    /// The clone of one element: types that need no drop are copied, others call __exr_clone::<t>
    /// Whether cloning t is copying its bytes: it needs no drop, and it is Copy (whose clone std's slices copy too) or
    /// no clone of its own is in it (a hand-written `impl Clone`, which may do anything)
    pub(crate) fn clone_trivial(&self, t: Ty, depth: u32) -> bool {
        if self.needs_drop(t) {
            return false;
        }
        if self.prog.implements(t, "Copy") {
            return true;
        }
        // (past the depth: not known to be trivial, so cloned, which is right whatever is inside)
        if depth > 8 {
            return false;
        }
        match t {
            Ty::Struct(sid) => {
                if self.prog.std_method(sid, "clone").is_some() {
                    return false;
                }
                let sd = &self.prog.structs[sid as usize];
                sd.fields.iter().map(|f| f.1).chain(sd.variants.iter().flat_map(|v| v.fields.iter().map(|f| f.1))).all(|ft| self.clone_trivial(ft, depth + 1))
            }
            Ty::Array(e, _) => self.clone_trivial(*e, depth + 1),
            _ => true,
        }
    }

    pub(crate) fn clone_elem(&mut self, src: Value, dst: Value, t: Ty) -> R<()> {
        if self.clone_trivial(t, 0) {
            self.copy(dst, src, t);
            return Ok(());
        }
        let r = Ty::Ref(false, intern(t));
        let (v, _) = self.call_named("__exr_clone", vec![t], &[(src, r)], SP)?;
        match v {
            Some(v) if t.is_agg() => self.copy(dst, v, t),
            Some(v) => {
                self.b.ins().store(mf(), v, dst, 0);
            }
            None => {}
        }
        Ok(())
    }
}

// --- Default ---------------------------------------------------------------------

impl Cx<'_> {
    /// `Default::default()` / `T::default()` / `i32::default()` / `Vec::default()` (types without a hand-written default)
    /// Where rustc's E0061 goes for std's `Default::default` called with arguments, which takes none: at the path of
    /// `Default::default(1)`, of `X::default(1)` and of `T::A::default(1)` (`type A: Default`), at the `<` of
    /// `<X as Default>::default(1)` and of `<X>::default(1)`. X is a type whose `default` is std's Default's: a
    /// placeholder whose bounds give Default and no other `default`, whatever the parameter is (hence RIGID_NO_BOUND), or
    /// a type that implements Default with no fn of the name of its own. None where the program has a `Default` of its
    /// own, or the call is another's (a fn of the program's, whose call checks its arguments). Before bound_path
    /// makes `T::default(1)` `<T as Default>::default(1)`, whose qualified self has no position of the call's
    #[cold]
    #[inline(never)]
    pub(crate) fn default_with_arguments(&mut self, func: &Expr, qself: Option<&crate::parse::Ty>, path: &crate::parse::Path) -> Option<crate::parse::Pos> {
        if self.lookup("Default").is_some() || self.prog.user_traits.contains("Default") || self.prog.struct_index.contains_key("Default")
            || self.prog.aliases.contains_key("Default") || path.global || path.segs.iter().any(|s| !s.args.is_empty())
        {
            return None;
        }
        let before = |p: crate::parse::Pos| (p.col > 1).then_some(crate::parse::Pos { col: p.col - 1, ..p });
        let qself_at = |q: &crate::parse::Ty| match q {
            crate::parse::Ty::Path(None, qp) => before(qp.pos),
            _ => None,
        };
        let segs = path.segs.as_slice();
        if let [d, _] = segs && d.name == "Default" {
            return match qself {
                None => Some(path.pos),
                Some(q) => {
                    let t = self.parse_ty(q).ok()?;
                    self.default_is_std(t).then(|| qself_at(q)).flatten()
                }
            };
        }
        if self.callee(func).is_some_and(|(id, _)| self.prog.sigs[id as usize].has_body) {
            return None;
        }
        match qself {
            Some(q) if segs.len() == 1 => {
                let t = self.parse_ty(q).ok()?;
                self.default_is_std(t).then(|| qself_at(q)).flatten()
            }
            None if segs.len() >= 2 => {
                if self.prog.fn_by_p(&PPath::of(path), self.self_sid).is_some_and(|id| self.prog.sigs[id as usize].has_body) {
                    return None;
                }
                let mut prefix = path.clone();
                prefix.segs.pop();
                let t = self.parse_ty(&crate::parse::Ty::Path(None, prefix)).ok()?;
                self.default_is_std(t).then_some(path.pos)
            }
            _ => None,
        }
    }

    /// (default_with_arguments: t's `default` is std's Default's, as a placeholder's bounds give it (markers and std's
    /// traits without a `default` besides; none of the program's traits, whose items may have the name), or as a
    /// type that implements Default)
    fn default_is_std(&self, t: Ty) -> bool {
        if let Ty::Struct(sid) = t && self.prog.is_placeholder(sid) {
            let Some(bounds) = self.prog.structs[sid as usize].placeholder.as_ref() else { return false };
            let head = |b: &String| b.split('<').next().unwrap_or(b).trim().rsplit("::").next().unwrap_or("").to_string();
            let marker = |b: &String| b.starts_with('\'') || matches!(b.as_str(), "Sized" | "?Sized" | "Send" | "Sync" | "Unpin");
            return bounds.iter().any(|b| head(b) == "Default")
                && bounds.iter().all(|b| head(b) == "Default" || marker(b) || std_bound_items(self.prog, b).is_some_and(|items| !items.contains(&"default")));
        }
        !self.prog.has_param(t) && self.prog.implements(t, "Default")
    }

    pub(crate) fn default_call(&mut self, c: &Expr, expected: Option<Ty>) -> R<Option<V>> {
        let Expr::Call(func, cargs) = c else { return Ok(None) };
        let Expr::Path(qself, path) = &**func else { return Ok(None) };
        if !cargs.is_empty() || path.segs.last().map(|s| s.name != "default").unwrap_or(true) {
            return Ok(None);
        }
        // An unqualified `default()` can name a local callable or a free function.
        if qself.is_none() && path.segs.len() == 1 || !self.prog.index.contains_key("__exr_default") {
            return Ok(None);
        }
        // A user trait may declare a constructor named default, including
        // a private trait called Default. Let normal trait dispatch select it.
        if qself.is_none() && let [owner, _] = path.segs.as_slice()
            && self.prog.user_traits.contains(&owner.name)
        {
            return Ok(None);
        }
        // For `X::default()`, if X has its own default (a hand-written impl Default for X / its own fn), call it
        // (but not an impl for another instance of X: in bstr's `impl Default for Box<BStr>`, `Box::default()` where a
        // `Box<[u8]>` is expected is std's)
        let written = expected.or_else(|| self.lets.get(&(c as *const Expr as usize)).copied());
        // (nor std's impl for another form of its Cow: `impl Default for Cow<[T]>` where a `Cow<str>` is expected)
        let other_instance = |prog: &crate::program::Program, id: u32| {
            prog.sigs[id as usize].self_ty.is_some_and(|own| {
                if matches!(own, Ty::Struct(sid) if prog.specialized_cow_variant(sid, written).is_some()) {
                    return true;
                }
                // (nor that for `Rc<T>` where an `Rc<[u8]>` or an `Rc<str>` is, which have impls of their own)
                if let (Ty::Struct(o), Some(Ty::Struct(w))) = (own, written)
                    && prog.is_prelude_rc(prog.base_of(o)) && prog.base_of(o) == prog.base_of(w)
                    && matches!(prog.structs[w as usize].args.as_slice(), [Ty::Str | Ty::Slice(_)])
                {
                    return true;
                }
                !prog.has_param(own) && written.is_some_and(|w| w != own && !prog.has_param(w) && !has_hole(prog, w) && match (w, own) {
                    (Ty::Box(_), Ty::Box(_)) => true,
                    (Ty::Struct(a), Ty::Struct(b)) => prog.base_of(a) == prog.base_of(b),
                    _ => false,
                } && prog.implements(w, "Default"))
            })
        };
        if qself.is_none() && path.segs.len() == 2 && path.segs[0].name != "Default" {
            if let Some(id) = self.prog.fn_by_p(&PPath::of(path), self.self_sid) {
                if self.prog.sigs[id as usize].has_body && !other_instance(self.prog, id) {
                    return Ok(None);
                }
            }
            if self.callee(func).is_some_and(|(id, _)| self.prog.sigs[id as usize].has_body && !other_instance(self.prog, id)) {
                return Ok(None);
            }
        }
        if matches!(qself.as_deref(), Some(crate::parse::Ty::Path(None, p)) if p.segs.len() == 1)
            && path.segs.len() == 1
            && self.callee(func).is_some_and(|(_, sig)| sig.has_body && sig.impl_trait.is_none() && sig.trait_of.is_none())
        {
            return Ok(None);
        }
        let exp = expected.or_else(|| self.lets.get(&(c as *const Expr as usize)).copied());
        // (`m::S::default()`: skip the module part)
        let stripped = if qself.is_none() { self.prog.strip_mods_p(&PPath::of(path)) } else { None };
        let mut path = path.clone();
        if let Some(q) = stripped {
            let k = path.segs.len() - q.segs.len();
            path = crate::parse::Path { call_origin: None, global: false, segs: path.segs[k..].to_vec(), pos: Default::default() };
        }
        let path = &path;
        let t = if let Some(q) = qself {
            if matches!(&**q, crate::parse::Ty::Infer) && path.segs.len() == 1 {
                exp
            } else {
                // A borrowed array is constructed before it unsizes.
                // Carry the expected element through that coercion,
                // keeping the length written on the qualified path.
                match (self.parse_ty(q).ok(), exp) {
                    (Some(Ty::Array(item, n)), Some(Ty::Slice(want) | Ty::Array(want, _)))
                        if has_hole(self.prog, *item) && !has_hole(self.prog, *want)
                            && self.prog.fits_holes(*item, *want, 0) => Some(Ty::Array(want, n)),
                    (given, _) => given,
                }
            }
        } else if let Some((pattern, arity)) = self.prog.inferred_alias_self(path, &self.env, self.edition()) {
            exp.filter(|&ty| !self.prog.has_param(ty) && !has_hole(self.prog, ty)
                && self.prog.match_ty_exact(pattern, ty, &mut vec![None; arity]))
        } else {
            let segs: Vec<String> = path.segs.iter().map(|s| s.name.clone()).collect();
            match segs.as_slice() {
                [d, _] if d == "Default" => exp,
                [x, _] => {
                    // (with its arguments: `B::<5>::default()` of `struct B<const N: usize = 3>` is a B<5>. One with
                    // holes, `Vec::<_>::default()`, is the expected type)
                    let seg = &path.segs[0];
                    let ty = crate::parse::Ty::Path(None, crate::parse::Path { call_origin: None, global: false, segs: vec![seg.clone()], pos: Default::default() });
                    // Just the name of a generic type (`Vec::default()`): from the expected type
                    // (also generic aliases `FxMap::default()`)
                    let from_exp = || {
                        exp.filter(|&e| {
                            self.prog.aliases.contains_key(x.as_str())
                                || (x == "Cow" && self.prog.struct_index.get(x.as_str())
                                    .and_then(|&sid| self.prog.specialized_cow_variant(sid, Some(e))).is_some())
                                || matches!(e, Ty::Struct(sid) if self.prog.structs[self.prog.base_of(sid) as usize].name == *x)
                                // (`huff: Box::default()` / `let b: Box<S> = Box::default();` (miniz_oxide))
                                || (x == "Box" && matches!(e, Ty::Box(_)))
                        })
                    };
                    // (a struct generic with defaults too, before them: `let b: Buf<5> = Buf::default();`)
                    let default_base = seg.args.is_empty().then(|| self.prog.bare_default_base(x)).flatten();
                    match self.parse_ty(&ty) {
                        Ok(t) if let Some(base) = default_base => {
                            exp.filter(|&e| matches!(e, Ty::Struct(sid) if self.prog.base_of(sid) == base)).or(Some(t))
                        }
                        Ok(t) if !seg.args.is_empty() && self.prog.has_param(t) => from_exp(),
                        Ok(t) => Some(t),
                        Err(_) => from_exp(),
                    }
                }
                [_, _, ..] if segs.len() >= 3 && segs[segs.len() - 2] == "Default" => exp,
                // (`Self::Seed::default()` / `T::Output::default()`: the path before `default` is a type, an associated
                //  one of Self or a type parameter (rand_core's `SeedableRng::seed_from_u64`))
                [_, _, ..] => {
                    let mut tp = path.clone();
                    tp.segs.pop();
                    self.parse_ty(&crate::parse::Ty::Path(None, tp)).ok().or(exp)
                }
                _ => None,
            }
        };
        let Some(t) = t else {
            return err(SP, "cannot infer the type of `default()`; annotate it");
        };
        // (`<&CStr>::default()`: a reference's default the prelude's type gives as its own `default() -> &'static X`;
        // the glue's would be a null reference)
        if let Ty::Ref(false, Ty::Struct(sid)) = t {
            let name = format!("{}::default", self.prog.structs[self.prog.base_of(*sid) as usize].name);
            if let Some(&id) = self.prog.index.get(&name) {
                let s = &self.prog.sigs[id as usize];
                if s.params.is_empty() && matches!(s.ret, Ty::Ref(false, Ty::Struct(r)) if self.prog.base_of(*r) == self.prog.base_of(*sid)) {
                    return self.call_named(&name, vec![], &[], SP).map(Some);
                }
            }
        }
        // (std's Default of a reference is `&str`'s, `&[T]`'s (and of `&mut` of them) and the prelude types' above
        // only: `foo(Default::default())` with `foo(_: &mut usize)` is E0277 at the path
        // (suggestions/suggest-adding-reference-to-trait-assoc-item))
        if self.user_code && let Ty::Ref(_, inner) = t
            && !matches!(inner, Ty::Str | Ty::Slice(_) | Ty::Dyn(..))
            && !self.prog.tdb.user.contains("Default")
            && !self.prog.ref_impls.iter().any(|(_, tr)| tr == "Default")
            && !self.prog.ref_impl_pats.iter().any(|p| p.1 == "Default")
            && !self.prog.has_param(t) && !self.prog.names_placeholder(t, 0)
        {
            return Err(self.at(path.pos, format!("the trait bound `{}: Default` is not satisfied (E0277)", self.prog.tn(t))));
        }
        // (a type parameter's `T::default()` in a placeholder instance, whose bounds give no `default`
        // (param_lacks_item): read as the path zustc does not resolve, which the error filter of compile_once reports as
        // rustc's E0599 where no where clause may give it)
        if self.user_code && qself.is_none() && let [s, _] = path.segs.as_slice() && s.name != "Default"
            && let Ty::Struct(sid) = t && self.prog.is_placeholder(sid)
            && self.prog.structs[sid as usize].name.strip_suffix('#') == Some(s.name.as_str())
            && self.prog.structs[sid as usize].placeholder.as_ref().is_some_and(|bs| super::param_lacks_item(self.prog, bs, "default", false, self.edition()))
        {
            // (at the `default`, as rustc's: past the parameter's segment and its `::`)
            let at = crate::parse::Pos { col: path.pos.col + s.name.len() as u32 + 2, ..path.pos };
            return Err(self.at(at, format!("cannot find value `{}::default` (unsupported path)", s.name)));
        }
        // (a type of the program's without Default: `X::default()` names no item of X (E0599), `Default::default()`
        // as an X needs the impl (E0277))
        if self.user_code && let Some(x) = self.default_lacking(t, 0) {
            let named = qself.is_none() && matches!(path.segs.as_slice(), [s, _] if s.name != "Default") && x == t;
            let message = if named {
                let is_enum = matches!(t, Ty::Struct(s) if self.prog.structs[self.prog.base_of(s) as usize].is_enum);
                let (items, kind) = if is_enum { ("variant, associated function, or constant", "enum") } else { ("associated function or constant", "struct") };
                let message = format!("no {items} named `default` found for {kind} `{}` in the current scope (E0599)", self.prog.tn(t));
                // (at the `default` of `X::default()`, as rustc's: past the type's segment and its `::`, as written)
                let at = crate::parse::Pos { col: path.pos.col + path.segs[0].name.len() as u32 + 2, ..path.pos };
                return Err(self.at(at, message));
            } else {
                format!("the trait bound `{}: Default` is not satisfied (E0277)", self.prog.tn(x))
            };
            return Err(self.at(path.pos, message));
        }
        // (one of a type parameter or of std's whose arguments lack it: `<T>::default()` / `Box::<T>::default()` name an
        // item that is not there (E0599), `<T as Default>::default()` asks the impl (E0277))
        let named = if qself.is_some() { path.segs.len() == 1 } else { path.segs.len() == 2 && path.segs[0].name != "Default" };
        if self.user_code && let Some(message) = self.default_unmet(t, named) {
            return Err(self.at(path.pos, message));
        }
        self.call_named("__exr_default", vec![t], &[], SP).map(Some)
    }

    /// std_method_missing of an iterator's method called on a range whose ends are of a type that is no `Step`
    pub(crate) fn range_not_iterator(&self, t: Ty, method: &str) -> Option<String> {
        let Ty::Struct(sid) = self.strip_refs(t) else { return None };
        let &[end] = self.prog.structs[sid as usize].args.as_slice() else { return None };
        // (`(0..3).cloned()`, whose items inference takes for references: ref_item_mismatch's error)
        let of_refs = matches!(end, Ty::Ref(..)) && matches!(method, "cloned" | "copied");
        if end.is_int() || of_refs || !matches!(self.std_struct_name(sid), "Range" | "RangeInclusive" | "RangeFrom") {
            return None;
        }
        let tr = if method == "len" { "ExactSizeIterator" } else if super::ITERATOR_ITEMS.contains(&method) { "Iterator" } else { return None };
        // (the range's own `eq`)
        if super::p2_call::std_plain_trait(method, 1).is_some() { None } else { self.std_method_missing(t, method, tr) }
    }

    /// The error of a `default()` of t that no impl of std's Default and no where clause gives
    #[cold]
    #[inline(never)]
    fn default_unmet(&self, t: Ty, named: bool) -> Option<String> {
        let prog = self.prog;
        if prog.user_traits.contains("Default") || named && super::p2_call::user_trait_method(self, "default") {
            return None;
        }
        let rigid = prog.names_placeholder(t, 0);
        let unmet = if rigid {
            prog.tdb.caller_lacks(prog, t, "Default", "", None, &[], &[])?
        } else {
            let failed = prog.std_bound_fails(t, "Default", &|_| None)?;
            format!("the trait bound `{}: {failed}` is not satisfied {}", crate::traits::display_ty(prog, t), crate::traits::SOLVED_NO)
        };
        Some(if named {
            let code = if rigid { super::RIGID_METHOD_BOUND } else { "(E0599)" };
            format!("the associated function or constant `default` exists for `{}`, but its trait bounds were not satisfied {code}", crate::traits::display_ty(prog, t))
        } else {
            unmet
        })
    }

    /// The body of `__exr_default::<T>() -> T`
    pub(crate) fn default_glue_body(&mut self, sig: &FnSig) -> R<()> {
        let entry = self.b.create_block();
        self.b.switch_to_block(entry);
        self.b.seal_block(entry);
        let ps = self.entry_params(sig);
        let t = sig.ret;
        if is_sret(sig) {
            self.default_into(ps[0], t)?;
            self.return_place(ps[0], t);
        } else {
            match clif_ty(t) {
                Some(ct) => {
                    let tmp = self.temp(t);
                    self.default_into(tmp, t)?;
                    let v = self.load_scalar(t, ct, tmp, 0);
                    self.b.ins().return_(&[v]);
                }
                None => {
                    self.b.ins().return_(&[]);
                }
            }
        }
        Ok(())
    }

    /// Writes the default value of t to dst
    pub(crate) fn default_into(&mut self, dst: Value, t: Ty) -> R<()> {
        if let Ty::Ref(_, Ty::Slice(element)) | Ty::Box(Ty::Slice(element)) = t {
            // An empty slice still has a non-null pointer aligned for its element.
            let (_, align) = self.prog.size_align(**element);
            let data = self.b.ins().iconst(PTR, i64::from(align));
            let len = self.b.ins().iconst(PTR, 0);
            self.store_fat_parts(dst, data, len);
            return Ok(());
        }
        // A hand-written `impl Default for S`, or `impl Default for &'_ S` (`S::__ref_default`: clap's `&Styles`, the
        // reference `Option<&Styles>::unwrap_or_default` gives), not a null reference
        let (mut base, mut refs) = (t, 0);
        while let Ty::Ref(false, inner) = base {
            base = *inner;
            refs += 1;
        }
        if let Ty::Struct(sid) = base {
            let bname = self.prog.structs[self.prog.base_of(sid) as usize].name.clone();
            let key = format!("{bname}::{}default", "__ref_".repeat(refs));
            // (of std's several, `impl<T: Default> Default for Rc<T>` beside `impl Default for Rc<str>`: the one whose
            // bounds hold for t)
            // (never the type's own `default`, or another trait's)
            let std = |c: &u32| self.prog.may_be_std_method(*c, "default");
            let id = match self.prog.overloads.get(&key) {
                Some(group) if group.len() > 1 && refs == 0 => group.iter().copied().filter(std).find(|&c| self.prog.impl_bounds_hold(c, t)),
                _ => None,
            };
            if let Some(id) = id.or_else(|| self.prog.index.get(&key).copied().filter(std)) {
                let sig0 = self.prog.sigs[id as usize].clone();
                let (fid, sig) = if sig0.is_generic() {
                    let mut sol = vec![None; sig0.generics.len()];
                    self.prog.match_ty(sig0.ret, t, &mut sol);
                    self.resolve_call(id, &[], sol, Some(t), SP)?
                } else {
                    (id, sig0)
                };
                let f = self.fref(fid, &sig);
                if is_sret(&sig) {
                    self.call_abi(f, &sig, &[dst]);
                } else {
                    let call = self.call_abi(f, &sig, &[]);
                    if let Some(&v) = self.b.inst_results(call).first() {
                        self.b.ins().store(mf(), v, dst, 0);
                    }
                }
                return Ok(());
            }
        }
        // (the program's impl for a Box of its own object or type, `impl Default for Box<dyn Shape>`: its `default`, not
        // a Box of the contents' default)
        if let Ty::Box(_) = t {
            let own = self.prog.overloads.get("Box::default").cloned().unwrap_or_default().into_iter()
                .chain(self.prog.index.get("Box::default").copied())
                .find(|&id| {
                    let sig = &self.prog.sigs[id as usize];
                    // (its impl of Default, not another trait's `default`, `impl Other for Box<dyn Shape>`)
                    (sig.trait_of.as_deref() == Some("Default") || sig.impl_trait.as_deref() == Some("Default"))
                        && sig.self_ty == Some(t) && !sig.is_generic() && sig.params.is_empty() && sig.ret == t
                });
            if let Some(id) = own {
                let sig = self.prog.sigs[id as usize].clone();
                let f = self.fref(id, &sig);
                if is_sret(&sig) {
                    self.call_abi(f, &sig, &[dst]);
                } else {
                    let call = self.call_abi(f, &sig, &[]);
                    let results = self.b.inst_results(call).to_vec();
                    match results.as_slice() {
                        [v] => {
                            self.b.ins().store(mf(), *v, dst, 0);
                        }
                        [data, meta] => self.store_fat_parts(dst, *data, *meta),
                        _ => {}
                    }
                }
                return Ok(());
            }
        }
        // Otherwise fill with 0 and walk the fields (and the contents of Boxes)
        let (size, _) = self.prog.size_align(t);
        if size > 0 {
            let z = self.b.ins().iconst(types::I8, 0);
            let n = self.b.ins().iconst(types::I64, size as i64);
            let _ = (z, n);
            let zero = self.b.ins().iconst(types::I64, 0);
            let mut off = 0;
            while off + 8 <= size {
                self.b.ins().store(mf(), zero, dst, off as i32);
                off += 8;
            }
            let z8 = self.b.ins().iconst(types::I8, 0);
            while off < size {
                self.b.ins().store(mf(), z8, dst, off as i32);
                off += 1;
            }
        }
        match t {
            Ty::Struct(sid) if !self.prog.structs[sid as usize].is_enum => {
                let fields = self.prog.structs[sid as usize].fields.clone();
                for (_, ft, off) in fields {
                    if matches!(ft, Ty::Struct(_) | Ty::Box(_) | Ty::Array(..) | Ty::Ref(_, Ty::Slice(_))) {
                        let d = self.addr_plus(dst, off as i32);
                        self.default_into(d, ft)?;
                    }
                }
            }
            Ty::Struct(sid) => {
                // (zeros are the variant of discriminant 0, but not in an Option whose None is a niche's value: zeros
                // are a Some there)
                let sd = &self.prog.structs[sid as usize];
                // Cow::default() is Owned(B::Owned::default()). A zeroed
                // Borrowed variant would contain an invalid reference.
                if let Some((vi, owned, offset)) = self.cow_owned_field(sid) {
                    self.store_tag(dst, sid, vi);
                    let field = self.addr_plus(dst, offset);
                    return self.default_into(field, owned);
                }
                let vi = self.prog.structs[self.prog.base_of(sid) as usize].default_variant
                    .or_else(|| sd.niche.and_then(|_| sd.variants.iter().position(|v| v.discr == 0)));
                if let Some(vi) = vi {
                    self.store_tag(dst, sid, vi);
                }
            }
            Ty::Array(e, n) => {
                let (es, _) = self.prog.size_align(*e);
                if matches!(e, Ty::Struct(_) | Ty::Box(_) | Ty::Array(..) | Ty::Ref(_, Ty::Slice(_))) {
                    for i in 0..n {
                        let d = self.addr_plus(dst, (i * es) as i32);
                        self.default_into(d, *e)?;
                    }
                }
            }
            Ty::Box(inner) => {
                let (size, align) = self.prog.size_align(*inner);
                let n = if self.global_hook("__exr_global_box_alloc").is_some() { size } else { size.max(1) };
                let sz = self.b.ins().iconst(types::I64, n as i64);
                let np = self.alloc_box(sz, align)?;
                self.default_into(np, *inner)?;
                self.b.ins().store(mf(), np, dst, 0);
            }
            _ => {}
        }
        Ok(())
    }
}

impl Cx<'_> {
    /// A const embeds the expression itself
    pub(crate) fn const_value(&mut self, p: &Expr, ci: u32, hint: Option<Ty>) -> R<V> {
        // (a const two of the program's traits give the type, by a path that names neither: `<i32>::ID`, `S::ID`. The
        // path as written: `T::ID` of a parameter T is its bound's, whatever type T is, also a T named as a type of the
        // program's is (`fn g<S: Foo>() -> i32 { S::ID }`))
        if !self.prog.ambiguous_consts.is_empty() && self.user_code && !self.prog.has_mods
            && let Expr::Path(_, path) = p
            && crate::program::names_ambiguous_const(p, &self.prog.ambiguous_consts, &|n| self.env.params.iter().any(|(name, _)| name == n))
        {
            return err(path.pos, "multiple applicable items in scope (E0034)");
        }
        self.check_const_path(p)?;
        let saved = std::mem::replace(&mut self.const_initializer, true);
        let r = self.const_value_in(p, ci, hint);
        self.const_initializer = saved;
        r
    }

    /// A generic associated constant's instance at a use: the self type the use names (`Holder::<u8>::C`, or the one
    /// its value's type implies), its value's type, and the impl's parameters as they are bound there
    pub(crate) fn generic_const_inst(&self, p: &Expr, ci: u32, hint: Option<Ty>) -> Option<(Ty, Option<Ty>, Vec<(String, Ty)>)> {
        let prog = self.prog;
        // (the type the use names: `T` of `T::C`, `Holder<u8>` of `Holder::<u8>::C`, `u8` of `<u8 as Tr>::C`)
        let use_ty = |this: &Self| match p {
            Expr::Path(Some(q), _) => this.parse_ty(q).ok(),
            Expr::Path(None, path) => prog.path_self(path, &this.env),
            _ => None,
        };
        let decl = prog.const_generics.get(&ci)?;
        // (a type with defaults written bare, `Style::DEFAULT` of `struct Style<S = String>` where a `Style<S>` is
        // expected (taffy's `impl<S> Default for Style<S>`): its arguments are inferred, as rustc does in an expression,
        // not the defaults)
        let bare_defaults = matches!(p, Expr::Path(None, path) if path.segs.len() >= 2
            && path.segs[path.segs.len() - 2].args.is_empty()
            && prog.bare_default_base(&path.segs[path.segs.len() - 2].name).is_some());
        let written = if bare_defaults && hint.is_some_and(|ty| !prog.has_param(ty)) { None } else { use_ty(self) };
        let mut sol = vec![None; decl.params.len()];
        let from_written = written.filter(|&ty| !prog.has_param(ty));
        let self_ty = if let Some(ty) = from_written {
            if !crate::traits::mtch(prog, decl.self_ty, ty, &mut sol, false, 0) {
                return None;
            }
            ty
        } else {
            let value_ty = decl.value_ty?;
            // (with no type expected, the one the inference gave the use: a method's receiver,
            // `Uint::MAX.shr_vartime(n)` of crypto-bigint's `impl<const LIMBS: usize> Uint<LIMBS> { const MAX: Self }`)
            let inferred = || self.lets.get(&(p as *const Expr as usize)).copied().filter(|&ty| !has_hole(prog, ty));
            let want = hint.filter(|&ty| !prog.has_param(ty)).or_else(inferred).filter(|&ty| !prog.has_param(ty))?;
            if !prog.match_ty_exact(value_ty, want, &mut sol) {
                return None;
            }
            let ty = prog.partial_subst(decl.self_ty, &sol);
            if prog.has_param(ty) || written.is_some_and(|w| w != ty && !prog.fits_holes(w, ty, 0)) {
                return None;
            }
            ty
        };
        if let (Some((trait_name, formals)), Expr::Path(Some(_), path)) = (&decl.trait_args, p)
            && let Some(qualifier) = path.segs.len().checked_sub(2).and_then(|i| path.segs.get(i))
            && &qualifier.name == trait_name
            && let Some(mut arguments) = self.const_qualifier_args(qualifier).or_else(|| qualifier.args.is_empty().then(Vec::new))
        {
            let mut formals = formals.clone();
            prog.fill_trait_type_defaults(trait_name, decl.self_ty, &mut formals).ok()?;
            prog.fill_trait_type_defaults(trait_name, self_ty, &mut arguments).ok()?;
            if formals.len() < arguments.len()
                || !formals.iter().zip(arguments).all(|(&formal, argument)| {
                    if argument == Ty::Param(crate::program::HOLE) {
                        return true;
                    }
                    let bound = prog.partial_subst(formal, &sol);
                    prog.fits_holes(argument, bound, 0)
                        || crate::traits::mtch(prog, formal, argument, &mut sol, false, 0)
                })
            {
                return None;
            }
        }
        if let (Some((params, ret)), Ty::Fn(f)) = (&decl.fn_bound, self_ty)
            && params.len() == f.params.len()
        {
            // A bound such as `F: FnOnce() -> T` identifies T from the callable's signature.
            let mut candidate = sol.clone();
            if params.iter().zip(&f.params).all(|(&pat, &arg)| prog.match_ty_exact(pat, arg, &mut candidate))
                && prog.match_ty_exact(*ret, f.ret, &mut candidate)
            {
                sol = candidate;
            }
        }
        let value_ty = decl.value_ty.map(|ty| prog.partial_subst(ty, &sol)).filter(|&ty| !prog.has_param(ty));
        let bound = decl.params.iter().zip(sol).filter_map(|(name, ty)| Some((name.clone(), ty?))).collect::<Vec<_>>();
        Some((self_ty, value_ty, bound))
    }

    fn const_value_in(&mut self, p: &Expr, ci: u32, hint: Option<Ty>) -> R<V> {
        // An associated constant must have a well-formed owner even when
        // the constant's type is independent of its type arguments.
        if self.user_code && let Expr::Path(q, path) = p
            && (q.is_some() || path.segs.iter().rev().nth(1).is_some_and(|s| !s.args.is_empty()))
            && let Some(Ty::Struct(sid)) = match q {
                Some(q) => self.parse_ty(q).ok(),
                None => self.path_owner_ty(path),
            }
            && let Some((_, want, got)) = self.adt_output_mismatch(sid)
        {
            return Err(self.at(path.pos, format!("type mismatch resolving associated type: expected `{}`, found `{}` (E0271)", self.prog.tn(want), self.prog.tn(got))));
        }
        if !self.prog.static_self_consts.is_empty() {
            self.rg_static_self_const(p, ci);
        }
        let prog = self.prog;
        let c = &prog.consts[ci as usize];
        let (mut t, mut src) = (c.ty, c.expr.clone());
        // (of a trait with parameters: the constant of the impl for these arguments, or the trait's default for them)
        let of_trait = self.trait_const_at(p).filter(|of_trait| of_trait.index == ci);
        if let Some(of_trait) = &of_trait {
            t = of_trait.value_ty.unwrap_or(t);
            src = prog.trait_const_source(of_trait);
        }
        if matches!(t, Ty::Fn(_)) && prog.has_param(t)
            && c.name.rsplit_once("::").is_some_and(|(tr, _)| prog.trait_decls.contains(tr))
        {
            if let Expr::Path(Some(q), _) = p && !matches!(**q, crate::parse::Ty::Infer) {
                t = prog.subst(t, &[self.parse_ty(q)?]);
            } else if let Some(h @ Ty::Fn(_)) = hint {
                t = h;
            }
        }
        if !prog.const_regions.is_empty() { self.rg_const_regions(p, ci, t); }
        if matches!(t, Ty::Ref(false, Ty::Struct(_) | Ty::Dyn(_)))
            && !has_hole(prog, t) && !prog.has_param(t)
            && !prog.const_generics.contains_key(&ci) && of_trait.is_none()
            && let Ok(data) = crate::ast_consteval::eval_promoted_src(prog, &src, t)
        {
            // Loading a shared constant reference must keep its pointee out of the stack frame.
            let address = self.data_addr_val(data)?;
            // Trait objects also carry the vtable emitted by the constant evaluator.
            let value = if t.is_fat() { address } else { self.load_pointer_word(address, 0) };
            return Ok((Some(value), t));
        }
        // Integer consts are folded (`u8::MAX.ilog10() as usize + 1` is not computed at every use). The evaluation is typed, so `!` is also
        // at the type's width (`!0u8` is 255). Out-of-range results (u128 bit patterns) and expressions that cannot be evaluated are computed at run time
        if t.is_int() && (of_trait.is_some() || !prog.const_generics.get(&ci).is_some_and(|decl| decl.init_uses_params)) {
            match of_trait.as_ref().map_or_else(|| prog.const_int(&c.name, 0), |of_trait| prog.trait_const_int(of_trait, 0).map(|(value, _)| value)) {
                Ok(v) => {
                    let (lo, hi) = (crate::program::prim_assoc_const(t, "MIN").unwrap_or(0), crate::program::prim_assoc_const(t, "MAX").unwrap_or(0));
                    let in_range = if t == Ty::U128 { v >= 0 } else { lo <= v && v <= hi };
                    if in_range {
                        return Ok((Some(self.int_const(t, v)), t));
                    }
                }
                // (an overflow is the constant's error at compile time, as rustc's E0080: not a wrap or a panic at run
                // time)
                // (a trait's default, or an impl's for its parameters, has a value for each type: only a build needs it)
                Err(e) if crate::program::const_eval_err(&e)
                    && !(self.inl.check_only && of_trait.as_ref().is_some_and(|of_trait| prog.trait_const_is_generic(of_trait))) =>
                {
                    return Err(format!("{}:1: in constant `{}`: {e}", SP.line, c.name));
                }
                Err(_) => {}
            }
        }
        let ce = crate::parse::parse_expr(&src).or_else(|er| err(SP, er))?;
        if matches!(t, Ty::Ptr(..) | Ty::Ref(false, Ty::Slice(_)))
            && let Some(addr) = crate::ast_consteval::empty_slice_address(prog, &ce, t, 0)
        {
            let data = self.b.ins().iconst(PTR, i64::from(addr));
            if t.is_fat() {
                let place = self.temp(t);
                let len = self.b.ins().iconst(PTR, 0);
                self.store_fat_parts(place, data, len);
                return Ok((Some(place), t));
            }
            return Ok((Some(data), t));
        }
        // A literal binding in an initializer can take its type from a later use, such as an array index.
        // A match arm can also carry the constant's declared type back into the scrutinee.
        // (and a `break` out of a loop with a literal value, `loop { break 5; }` of a `u32` constant)
        let infer_locals = crate::program::names_word(&src, "let") || matches!(ce, Expr::Match(..))
            || crate::program::names_word(&src, "break") || calls_instance_overload(prog, &ce, 0);
        let ce = match ce {
            Expr::Block(..) => ce,
            ce if infer_locals => Expr::Block(None, false, PBlock {
                stmts: vec![crate::parse::Stmt::Expr(ce, false)],
                spos: Default::default(),
            }),
            ce => ce,
        };
        let ce = self.keep_expr(ce);
        // (no line numbers for now: Sp carries no location)
        // (an impl's const: `Self` in it is the impl's type, `const ALIGN: usize = Self::BYTES - 1;` of `S::ALIGN` /
        // `v128 as Vector::ALIGN`)
        let saved = (self.self_sid, self.env.self_ty, self.env.self_sid);
        // (the type the use names: `T` of `T::C`, `Holder<u8>` of `Holder::<u8>::C`, `u8` of `<u8 as Tr>::C`)
        let use_ty = |this: &Self| match p {
            Expr::Path(Some(q), _) => this.parse_ty(q).ok(),
            Expr::Path(None, path) => prog.path_self(path, &this.env),
            _ => None,
        };
        let inst = match of_trait {
            Some(of_trait) => Some((of_trait.self_ty, Some(t), of_trait.params)),
            None => self.generic_const_inst(p, ci, hint),
        };
        // Different instances of a generic associated constant can refer to each other without forming a cycle.
        thread_local! {
            static EVALUATING: std::cell::RefCell<Vec<(u32, Option<Ty>, Vec<Ty>)>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        let uses_self = crate::program::names_word(&src, "Self");
        let default_self = c.name.rsplit_once("::")
            .filter(|(owner, _)| uses_self && prog.trait_decls.contains(*owner))
            .and_then(|_| use_ty(self));
        let key = (
            ci,
            inst.as_ref().map(|(self_ty, _, _)| *self_ty).or(default_self),
            inst.as_ref().map(|(_, _, bounds)| bounds.iter().map(|&(_, ty)| ty).collect()).unwrap_or_default(),
        );
        EVALUATING.with(|stack| {
            let mut stack = stack.borrow_mut();
            if stack.contains(&key) {
                return err(SP, format!("cycle detected when const-evaluating `{}` (E0391)", c.name));
            }
            if stack.len() >= 128 {
                return err(SP, format!("reached the recursion limit while evaluating constant `{}`", c.name));
            }
            stack.push(key);
            Ok(())
        })?;
        let mut saved_params = None;
        let st = match inst {
            Some((ut, value_ty, mut bound)) => {
                t = value_ty.unwrap_or(t);
                bound.extend(self.env.params.iter().cloned());
                saved_params = Some(std::mem::replace(&mut self.env.params, bound));
                Some(ut)
            }
            None if uses_self => {
                let base = c.name.rsplit_once("::").map(|(a, _)| a.split(" as ").next().unwrap_or(a));
                let st = base.and_then(|b| match prog.struct_index.get(b) {
                    Some(&sid) => Some(Ty::Struct(sid)),
                    None => Ty::prim(b).or_else(|| crate::simd_sig::vector_name(b)),
                });
                // (a trait's default: the type the use names, `T::IS_ZERO_SIZED` of `size_of::<Self>() == 0`
                // (hashbrown) / `<u8 as Tr>::N`, not the Self of the fn reading it)
                st.or(default_self)
            }
            None => None,
        };
        if let Some(st) = st {
            // (the env's too, which the inference of an initializer's locals reads: `Self { limbs }` after `let mut limbs
            // = [0; N];` is the impl's type, whose field makes the zeros u64s, not i32s (crypto-bigint's `Uint::ONE`))
            if let Ty::Struct(sid) = st {
                self.self_sid = Some(sid);
                self.env.self_sid = Some(sid);
            }
            self.env.self_ty = Some(st);
        }
        let want = if has_hole(prog, t) { hint.filter(|&h| !has_hole(prog, h)) } else { Some(t) };
        self.const_depth += 1;
        let saved_cast_lints = std::mem::replace(&mut self.cast_lints, prog.cast_lints_of_item(c.item));
        let r = match ce {
            Expr::Block(_, _, body) if infer_locals => {
                let ((lets, _, _), margs, texts) = crate::ast_infer::infer_const(prog, &self.env, body, want);
                let saved = (
                    std::mem::replace(&mut self.lets, lets),
                    std::mem::replace(&mut self.margs, std::sync::Arc::new(margs)),
                    std::mem::replace(&mut self.texts, texts),
                    std::mem::replace(&mut self.addr_taken, addr_taken(body, &prog.prim_mut_methods)),
                );
                let r = self.expr(ce, want);
                self.lets = saved.0;
                self.margs = saved.1;
                self.texts = saved.2;
                self.addr_taken = saved.3;
                r
            }
            _ => self.expr(ce, want),
        }.map_err(|e| format!("{}:1: in constant `{}`: {e}", SP.line, c.name));
        self.const_depth -= 1;
        self.cast_lints = saved_cast_lints;
        self.self_sid = saved.0;
        self.env.self_ty = saved.1;
        self.env.self_sid = saved.2;
        if let Some(ps) = saved_params {
            self.env.params = ps;
        }
        EVALUATING.with(|stack| {
            stack.borrow_mut().pop();
        });
        if has_hole(prog, t) {
            return r;
        }
        let (v, vt) = r?;
        self.same(SP, vt, t)?;
        Ok((v, t))
    }
}

// --- Floating-point methods ---------------------------------------------------------

impl Cx<'_> {
    /// The built-in methods of f32 / f64 (instructions for those that map to one, libm for the others)
    pub(crate) fn float_method(&mut self, mc: &Expr, t: Ty) -> R<Option<V>> {
        let Expr::MethodCall(receiver, method, _, margs, _) = mc else { return Ok(None) };
        let name = method.to_string();
        let _ = clif_ty(t);
        let f32 = t == Ty::F32;
        let (lib1, lib2) = (FLOAT_LIB1, FLOAT_LIB2);
        if !(FLOAT_BUILTINS.contains(&name.as_str()) || lib1.contains(&name.as_str()) || lib2.contains(&name.as_str())) {
            return Ok(None);
        }
        // (`x.to_int_unchecked::<I>()`: `x as I`; the caller promises x is in I's range, where the two agree)
        if name == "to_int_unchecked" {
            // (an `unsafe fn` in std: E0133 outside unsafe)
            if let Expr::MethodCall(_, _, _, _, msp) = mc {
                self.check_unsafe_op("to_int_unchecked", msp.at)?;
            }
            let Some(to) = self.peek(mc).filter(|t| t.is_int()) else {
                return err(SP, "`to_int_unchecked` needs an integer type to convert to");
            };
            let tn = self.prog.tn(to);
            // (of the float behind a reference too, `r.to_int_unchecked::<i32>()` with `r: &f64`, as autoderef reads it)
            let mut x = Expr::Paren(receiver.clone());
            let mut rt = self.peek(receiver);
            while let Some(Ty::Ref(_, i)) = rt {
                x = Expr::Paren(Box::new(Expr::Unary("*".into(), Box::new(x), Default::default())));
                rt = Some(*i);
            }
            let e = self.keep_expr(Expr::Cast(Box::new(x), crate::acg::p2_call::ty_named(&tn)));
            return self.expr(e, Some(to)).map(Some);
        }
        // The receiver (its pointee if a reference)
        let (a, at) = if matches!(self.peek(receiver), Some(Ty::Ref(..))) {
            self.expr(receiver, None)?
        } else {
            self.expr(receiver, Some(t))?
        };
        let Some(mut a) = a else { return Ok(Some((None, Ty::Never))) };
        let mut at = at;
        while let Ty::Ref(_, i) = at {
            a = self.b.ins().load(clif_ty(*i).unwrap_or(PTR), mf(), a, 0);
            at = *i;
        }
        let args: Vec<&Expr> = margs.iter().collect();
        let arg = |this: &mut Self, i: usize, want: Ty| -> R<Value> {
            let Some(e) = args.get(i) else {
                return err(SP, format!("`{name}` needs an argument"));
            };
            let (v, vt) = this.expr(e, Some(want))?;
            let mut v = v.unwrap();
            let mut vt = vt;
            while let Ty::Ref(_, i) = vt {
                v = this.b.ins().load(clif_ty(*i).unwrap_or(PTR), mf(), v, 0);
                vt = *i;
            }
            this.same(SP, vt, want)?;
            Ok(v)
        };
        let span = SP;
        let libm = |this: &mut Self, f: &str, vals: Vec<Value>| -> R<Value> {
            let n = format!("__exr_{f}{}", if f32 { "f" } else { "" });
            let a: Vec<(Value, Ty)> = vals.into_iter().map(|v| (v, t)).collect();
            let (r, _) = this.call_named(&n, vec![], &a, span)?;
            Ok(r.unwrap())
        };
        let fc = |this: &mut Self, x: f64| -> Value { if f32 { this.b.ins().f32const(x as f32) } else { this.b.ins().f64const(x) } };
        let r: V = match name.as_str() {
            "sqrt" => (Some(self.b.ins().sqrt(a)), t),
            "abs" => (Some(self.b.ins().fabs(a)), t),
            "floor" => (Some(self.b.ins().floor(a)), t),
            "ceil" => (Some(self.b.ins().ceil(a)), t),
            "trunc" => (Some(self.b.ins().trunc(a)), t),
            "fract" => {
                let tr = self.b.ins().trunc(a);
                (Some(self.b.ins().fsub(a, tr)), t)
            }
            // (half-way cases to the even neighbour: libm's round unless that moved the value by exactly a half, then twice
            // the rounding of its half, which is even; NaN and the infinities come back from round)
            "round_ties_even" => {
                if !margs.is_empty() {
                    let at = if let Expr::MethodCall(.., sp) = mc { sp.at } else { SP };
                    return err(at, format!("this method takes 0 arguments but {} arguments were supplied (E0061)", margs.len()));
                }
                let r = libm(self, "round", vec![a])?;
                let d = self.b.ins().fsub(r, a);
                let ad = self.b.ins().fabs(d);
                let half = fc(self, 0.5);
                let tie = self.b.ins().fcmp(FloatCC::Equal, ad, half);
                let h = self.b.ins().fmul(a, half);
                let rh = libm(self, "round", vec![h])?;
                let two = fc(self, 2.0);
                let even = self.b.ins().fmul(rh, two);
                (Some(self.b.ins().select(tie, even, r)), t)
            }
            "mul_add" => {
                let b = arg(self, 0, t)?;
                let c = arg(self, 1, t)?;
                (Some(self.b.ins().fma(a, b, c)), t)
            }
            "copysign" => {
                let b = arg(self, 0, t)?;
                (Some(self.b.ins().fcopysign(a, b)), t)
            }
            "recip" => {
                let one = fc(self, 1.0);
                (Some(self.b.ins().fdiv(one, a)), t)
            }
            "to_degrees" => {
                let k = fc(self, if f32 { (180.0f32 / std::f32::consts::PI) as f64 } else { 180.0 / std::f64::consts::PI });
                (Some(self.b.ins().fmul(a, k)), t)
            }
            "to_radians" => {
                let v = if f32 {
                    let k = fc(self, (std::f32::consts::PI / 180.0) as f64);
                    self.b.ins().fmul(a, k)
                } else {
                    let k = fc(self, std::f64::consts::PI / 180.0);
                    self.b.ins().fmul(a, k)
                };
                (Some(v), t)
            }
            // Rust's max / min: if one is NaN, the other
            "max" | "min" => {
                let b = arg(self, 0, t)?;
                let cc = if name == "max" { FloatCC::GreaterThan } else { FloatCC::LessThan };
                let pick_a = self.b.ins().fcmp(cc, a, b);
                let b_nan = self.b.ins().fcmp(FloatCC::Unordered, b, b);
                let use_a = self.b.ins().bor(pick_a, b_nan);
                (Some(self.b.ins().select(use_a, a, b)), t)
            }
            "clamp" => {
                let lo = arg(self, 0, t)?;
                let hi = arg(self, 1, t)?;
                let l = self.b.ins().fcmp(FloatCC::LessThan, a, lo);
                let x = self.b.ins().select(l, lo, a);
                let g = self.b.ins().fcmp(FloatCC::GreaterThan, x, hi);
                (Some(self.b.ins().select(g, hi, x)), t)
            }
            "is_nan" => (Some(self.b.ins().fcmp(FloatCC::Unordered, a, a)), Ty::Bool),
            "is_infinite" => {
                let ab = self.b.ins().fabs(a);
                let inf = fc(self, f64::INFINITY);
                (Some(self.b.ins().fcmp(FloatCC::Equal, ab, inf)), Ty::Bool)
            }
            "is_finite" => {
                let ab = self.b.ins().fabs(a);
                let inf = fc(self, f64::INFINITY);
                (Some(self.b.ins().fcmp(FloatCC::LessThan, ab, inf)), Ty::Bool)
            }
            "is_normal" => {
                let ab = self.b.ins().fabs(a);
                let inf = fc(self, f64::INFINITY);
                let mp = fc(self, if f32 { f32::MIN_POSITIVE as f64 } else { f64::MIN_POSITIVE });
                let c1 = self.b.ins().fcmp(FloatCC::LessThan, ab, inf);
                let c2 = self.b.ins().fcmp(FloatCC::GreaterThanOrEqual, ab, mp);
                (Some(self.b.ins().band(c1, c2)), Ty::Bool)
            }
            // (below the smallest normal and not zero: NaN compares as neither)
            "is_subnormal" => {
                let ab = self.b.ins().fabs(a);
                let mp = fc(self, if f32 { f32::MIN_POSITIVE as f64 } else { f64::MIN_POSITIVE });
                let z = fc(self, 0.0);
                let c1 = self.b.ins().fcmp(FloatCC::LessThan, ab, mp);
                let c2 = self.b.ins().fcmp(FloatCC::GreaterThan, ab, z);
                (Some(self.b.ins().band(c1, c2)), Ty::Bool)
            }
            // (the prelude's __exr_fp_classify, of the bits: an f32's widened to f64 would make its subnormals normal)
            "classify" => {
                let it = if f32 { types::I32 } else { types::I64 };
                let bits = self.b.ins().bitcast(it, MemFlagsData::new(), a);
                let bits = if f32 { self.b.ins().uextend(types::I64, bits) } else { bits };
                let fl = self.b.ins().iconst(types::I8, f32 as i64);
                self.call_named("__exr_fp_classify", vec![Ty::Unit], &[(bits, Ty::U64), (fl, Ty::Bool)], span)?
            }
            "is_sign_negative" | "is_sign_positive" => {
                let it = if f32 { types::I32 } else { types::I64 };
                let bits = self.b.ins().bitcast(it, MemFlagsData::new(), a);
                let c = if name == "is_sign_negative" { IntCC::SignedLessThan } else { IntCC::SignedGreaterThanOrEqual };
                (Some(self.b.ins().icmp_imm_s(c, bits, 0)), Ty::Bool)
            }
            "to_bits" => {
                let it = if f32 { types::I32 } else { types::I64 };
                (Some(self.b.ins().bitcast(it, MemFlagsData::new(), a)), if f32 { Ty::U32 } else { Ty::U64 })
            }
            "to_le_bytes" | "to_be_bytes" | "to_ne_bytes" => self.scalar_to_bytes(a, t, name == "to_be_bytes"),
            // (std's: r = a % b, r + |b| when r < 0; the quotient is trunc(a / b), one less (b > 0) or more when r < 0)
            "rem_euclid" | "div_euclid" => {
                let b = arg(self, 0, t)?;
                let r = libm(self, "fmod", vec![a, b])?;
                let z = fc(self, 0.0);
                let neg = self.b.ins().fcmp(FloatCC::LessThan, r, z);
                if name == "rem_euclid" {
                    let ab = self.b.ins().fabs(b);
                    let fixed = self.b.ins().fadd(r, ab);
                    (Some(self.b.ins().select(neg, fixed, r)), t)
                } else {
                    let d = self.b.ins().fdiv(a, b);
                    let q = self.b.ins().trunc(d);
                    let one = fc(self, 1.0);
                    let qm = self.b.ins().fsub(q, one);
                    let qp = self.b.ins().fadd(q, one);
                    let bpos = self.b.ins().fcmp(FloatCC::GreaterThan, b, z);
                    let adj = self.b.ins().select(bpos, qm, qp);
                    (Some(self.b.ins().select(neg, adj, q)), t)
                }
            }
            // NaN for NaN, otherwise a signed 1
            "signum" => {
                let one = fc(self, 1.0);
                let s1 = self.b.ins().fcopysign(one, a);
                let nan = self.b.ins().fcmp(FloatCC::Unordered, a, a);
                (Some(self.b.ins().select(nan, a, s1)), t)
            }
            "powi" => {
                let n = arg(self, 0, Ty::I32)?;
                let f = if f32 { "__exr_powif" } else { "__exr_powi" };
                let (r, _) = self.call_named(f, vec![Ty::Unit], &[(a, t), (n, Ty::I32)], span)?;
                (r, t)
            }
            "abs_sub" => {
                let b = arg(self, 0, t)?;
                let d = self.b.ins().fsub(a, b);
                let z = fc(self, 0.0);
                let g = self.b.ins().fcmp(FloatCC::GreaterThan, d, z);
                (Some(self.b.ins().select(g, d, z)), t)
            }
            // log(base) = ln(x) / ln(base)
            "log" => {
                let b = arg(self, 0, t)?;
                let la = libm(self, "log", vec![a])?;
                let lb = libm(self, "log", vec![b])?;
                (Some(self.b.ins().fdiv(la, lb)), t)
            }
            "total_cmp" => {
                // Turn the bit patterns into totally ordered integers and compare
                let b = arg(self, 0, t)?;
                let it = if f32 { types::I32 } else { types::I64 };
                let sh = if f32 { 31 } else { 63 };
                let key = |this: &mut Self, v: Value| -> Value {
                    let bits = this.b.ins().bitcast(it, MemFlagsData::new(), v);
                    let s = this.b.ins().sshr_imm_s(bits, sh);
                    let m = this.b.ins().ushr_imm_u(s, 1);
                    this.b.ins().bxor(bits, m)
                };
                let ka = key(self, a);
                let kb = key(self, b);
                let c = self.cmp_scalar(ka, kb, true);
                let (o, ot) = self.call_named("__exr_ordering", vec![Ty::Unit], &[(c, Ty::I32)], span)?;
                (o, ot)
            }
            n if lib2.contains(&n) => {
                let b = arg(self, 0, t)?;
                let f = if n == "powf" { "pow" } else { n };
                (Some(libm(self, f, vec![a, b])?), t)
            }
            n => {
                let f = match n {
                    "ln" => "log",
                    "exp_m1" => "expm1",
                    "ln_1p" => "log1p",
                    m => m,
                };
                (Some(libm(self, f, vec![a])?), t)
            }
        };
        Ok(Some(r))
    }
}

impl Cx<'_> {
    /// The name of a constant brought in by `use std::f64::consts::PI;` (when it is neither a local variable nor a const)
    pub(crate) fn float_const_name(&self, p: &Expr) -> Option<f64> {
        let Expr::Path(_, path) = p else { return None };
        let id = ident_of(path)?;
        // (the fast check first: the name is uppercase only)
        let n = id.to_string();
        if !n.bytes().all(|b| b.is_ascii_uppercase() || b == b'_' || b.is_ascii_digit()) || n.is_empty() {
            return None;
        }
        if self.lookup(&n).is_some() || self.prog.const_index.contains_key(&n) {
            return None;
        }
        // (the 6 that imports through a module of the program's need, `use stdlib::f64::consts::LOG2_10` (bigdecimal):
        // only where a `use` of the program names the const, or a `consts` for a glob (`use std::f64::consts::*`), as
        // rustc's E0425 is otherwise)
        if self.user_code
            && matches!(n.as_str(), "FRAC_PI_8" | "FRAC_1_PI" | "FRAC_2_PI" | "FRAC_2_SQRT_PI" | "LOG2_10" | "LOG10_2")
            && !self.prog.use_names.contains(&n)
            && !self.prog.use_names.contains("consts")
        {
            return None;
        }
        Some(match n.as_str() {
            "PI" => 3.141592653589793_f64,
            "E" => 2.718281828459045_f64,
            "TAU" => 6.283185307179586_f64,
            "SQRT_2" => 1.4142135623730951_f64,
            "LN_2" => 0.6931471805599453_f64,
            "LN_10" => 2.302585092994046_f64,
            "FRAC_PI_2" => 1.5707963267948966_f64,
            "FRAC_PI_3" => 1.0471975511965979_f64,
            "FRAC_PI_4" => 0.7853981633974483_f64,
            "FRAC_PI_6" => 0.5235987755982989_f64,
            "FRAC_1_SQRT_2" => 0.7071067811865476_f64,
            "LOG2_E" => 1.4426950408889634_f64,
            "LOG10_E" => 0.4342944819032518_f64,
            // (and the rest of std::f64::consts's stable ones, `use stdlib::f64::consts::LOG2_10` through a module
            // that re-exports std's f64 (bigdecimal))
            "FRAC_PI_8" => std::f64::consts::FRAC_PI_8,
            "FRAC_1_PI" => std::f64::consts::FRAC_1_PI,
            "FRAC_2_PI" => std::f64::consts::FRAC_2_PI,
            "FRAC_2_SQRT_PI" => std::f64::consts::FRAC_2_SQRT_PI,
            "LOG2_10" => std::f64::consts::LOG2_10,
            "LOG10_2" => std::f64::consts::LOG10_2,
            _ => return None,
        })
    }
}

/// The float methods float_method builds in: libm's of one argument and of two, and its own (std's inherent ones:
/// before a trait's method of the name, by path too)
pub(crate) const FLOAT_LIB1: &[&str] = &[
    "exp", "exp2", "ln", "log10", "log2", "sin", "cos", "tan", "asin", "acos", "atan", "sinh", "cosh", "tanh", "asinh", "acosh", "atanh",
    "cbrt", "round", "exp_m1", "ln_1p",
];
pub(crate) const FLOAT_LIB2: &[&str] = &["powf", "atan2", "hypot"];
pub(crate) const FLOAT_BUILTINS: &[&str] = &[
    "sqrt", "abs", "floor", "ceil", "trunc", "fract", "mul_add", "copysign", "min", "max", "is_nan", "is_finite", "is_infinite",
    "is_sign_negative", "is_sign_positive", "signum", "to_bits", "recip", "to_degrees", "to_radians", "clamp", "powi", "log",
    "total_cmp", "abs_sub", "is_normal", "is_subnormal", "classify", "to_le_bytes", "to_be_bytes", "to_ne_bytes", "rem_euclid",
    "div_euclid", "to_int_unchecked", "round_ties_even",
];

/// Whether `t.m(..)` of a number type t is a method codegen builds in (std's inherent method)
pub(crate) fn prim_builtin(t: Ty, m: &str) -> bool {
    if t.is_float() {
        FLOAT_BUILTINS.contains(&m) || FLOAT_LIB1.contains(&m) || FLOAT_LIB2.contains(&m)
    } else {
        t.is_int() && (!matches!(m, "cast_unsigned" | "checked_add_unsigned" | "checked_sub_unsigned") || t.signed())
            && (!matches!(m, "checked_next_power_of_two" | "cast_signed") || !t.signed()) && crate::acg::p4_methods::INT_BUILTINS.contains(&m)
    }
}
