//! `v.extend(more)` of std's collections: the prelude's `extend` takes an iterator, so `more` is made one here, as std's
//! `IntoIterator` for its type makes it.

use super::*;
use crate::parse::{Block, Expr, Pat, Stmt};
use crate::types::Ty;

/// How the argument of `extend` gives its items
enum Given {
    /// It is an iterator
    Iterator,
    /// By this method of it
    By(&'static str),
    /// It is no IntoIterator
    No,
}

/// Whether evaluating e assigns, or (all) calls a fn or a macro
fn acts(e: &Expr, all: bool) -> bool {
    if matches!(e, Expr::Assign(..) | Expr::AssignOp(..)) || all && matches!(e, Expr::Call(..) | Expr::MethodCall(..) | Expr::Macro(..)) {
        return true;
    }
    let mut found = false;
    crate::ast_closure::each_child_pub(e, &mut |x| found = found || acts(x, all));
    found
}

/// What the index evaluates: a range's bounds, or the index itself
fn index_values(index: &Expr) -> impl Iterator<Item = &Expr> {
    let (first, second) = match index {
        Expr::Range(start, end, _) => (start.as_deref(), end.as_deref()),
        _ => (Some(index), None),
    };
    // (not a literal, nor extend_indexed's own)
    first.into_iter().chain(second).filter(|value| match value {
        Expr::Lit(..) => false,
        Expr::Path(None, path) => ident_of(path).is_none_or(|name| !name.starts_with("<index ")),
        _ => true,
    })
}

/// Whether the index has to be evaluated before the argument of `vs[index].extend(..)`, which assigns or doesn't
fn index_is_first(index: &Expr, assigns: bool) -> bool {
    index_values(index).any(|value| assigns || acts(value, true))
}

/// The indices in the place e, in the order of their evaluation. The answer is what is indexed first
fn indices_of<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) -> &'e Expr {
    match e {
        Expr::Paren(x) | Expr::Field(x, ..) | Expr::Unary(_, x, _) => indices_of(x, out),
        Expr::Index(x, index, _) => {
            let indexed = indices_of(x, out);
            out.push(index);
            indexed
        }
        _ => e,
    }
}

fn has_first_index(e: &Expr, more: &Expr) -> bool {
    fn has(e: &Expr, assigns: bool) -> bool {
        match e {
            Expr::Paren(x) | Expr::Field(x, ..) | Expr::Unary(_, x, _) => has(x, assigns),
            Expr::Index(x, index, _) => index_is_first(index, assigns) || has(x, assigns),
            _ => false,
        }
    }
    matches!(strip_paren(e), Expr::Index(..) | Expr::Field(..) | Expr::Unary(..)) && has(e, acts(more, false))
}

impl Cx<'_> {
    fn is_iterator_or_mut(&self, t: Ty) -> bool {
        // (std's `Iterator` for `&mut I` and for `Box<I>`)
        let mut inner = t;
        while let Ty::Ref(true, next) | Ty::Box(next) = inner {
            inner = *next;
        }
        self.is_iterator_ty(inner) || inner != t && matches!(inner, Ty::Dyn(_)) && self.prog.implements(inner, "Iterator")
    }

    /// std's and the program's `IntoIterator` for t
    fn given_items(&self, t: Ty) -> Given {
        if self.is_iterator_or_mut(t) {
            return Given::Iterator;
        }
        let prog = self.prog;
        // (a type that is not told in full, or a type parameter's: by its method, which is looked for)
        if prog.has_param(t) || has_hole(prog, t) || prog.names_placeholder(t, 0) {
            return Given::By(match t {
                Ty::Ref(true, _) => "iter_mut",
                Ty::Ref(..) => "iter",
                _ => "into_iter",
            });
        }
        match t {
            Ty::Ref(mutable, inner) => {
                let borrowed = if mutable { "iter_mut" } else { "iter" };
                match *inner {
                    Ty::Array(..) | Ty::Slice(_) | Ty::Box(Ty::Slice(_)) => Given::By(borrowed),
                    Ty::Struct(sid) => {
                        let name = self.std_struct_name(sid);
                        if mutable && matches!(name, "HashSet" | "BTreeSet" | "BinaryHeap") {
                            Given::No
                        } else if !name.is_empty() {
                            Given::By(borrowed)
                        } else if prog.trait_fn_for("IntoIterator", "into_iter", t).is_some() {
                            Given::By("into_iter")
                        } else {
                            Given::No
                        }
                    }
                    Ty::Box(_) | Ty::Ref(..) | Ty::Str => Given::No,
                    _ => Given::By(borrowed),
                }
            }
            Ty::Box(inner) if !matches!(inner, Ty::Slice(_) | Ty::Array(..) | Ty::Dyn(_)) => Given::No,
            Ty::Struct(sid) if !self.std_struct_name(sid).is_empty() && prog.std_bound_fails(t, "IntoIterator", &|_| None).is_some() => Given::No,
            _ => Given::By("into_iter"),
        }
    }

    /// The type `extend` is looked up on, for a receiver of type t: through references, boxes, and what std's guards and
    /// smart pointers deref to (`guard.extend(xs)` of a `MutexGuard<Vec<T>>`)
    fn collection_of(&self, t: Ty) -> Ty {
        let mut t = self.strip_refs(t);
        for _ in 0..8 {
            let target = match t {
                Ty::Box(inner) => *inner,
                Ty::Struct(sid) if self.prog.is_prelude_struct(sid) && self.prog.std_method(sid, "extend").is_none() => {
                    match self.deref_target(sid) {
                        Some(target) => target,
                        None => return t,
                    }
                }
                _ => return t,
            };
            t = self.strip_refs(target);
        }
        t
    }

    /// `c.extend(arg)` of a type parameter with the one bound `Extend<A>`, whose placeholder is sid: arg gives items of the
    /// type A (E0271), and is an IntoIterator at all
    #[cold]
    #[inline(never)]
    fn placeholder_extend(&mut self, sid: u32, arg: &Expr) -> R<()> {
        let prog = self.prog;
        if prog.user_traits.contains("Extend") {
            return Ok(());
        }
        let arguments = self.placeholder_bound_targs(sid, "Extend");
        let Some([Some(asked)]) = arguments.as_deref() else { return Ok(()) };
        let Some(t) = self.peek(arg).filter(|&t| !prog.has_param(t) && !has_hole(prog, t)) else { return Ok(()) };
        let scalar = t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char | Ty::Unit | Ty::Ref(_, Ty::Str));
        if matches!(self.given_items(t), Given::No) || scalar && !prog.implements(t, "IntoIterator") {
            return err(expr_start(arg), format!("`{}` is not an iterator {}", prog.tn(t), crate::traits::SOLVED_NO));
        }
        let given = match t {
            Ty::Array(element, _) => Some(*element),
            _ => prog.std_into_iter_assoc(t, "Item").or_else(|| prog.assoc_of_trait(t, "Item", "IntoIterator")).or_else(|| prog.assoc_of(t, "Item")),
        };
        // (a range's literals are the bound's, `c.extend(1..3)`)
        let literals = matches!(strip_paren(arg), Expr::Range(..)) && asked.is_int();
        if let Some(given) = given && !literals && !has_hole(prog, given) && self.rigid_apart(given, *asked, 0) {
            let code = crate::traits::SOLVED_NO.replace("E0277", "E0271");
            return err(expr_start(arg), format!("type mismatch resolving `<{} as IntoIterator>::Item == {}`: it is `{}` {code}",
                prog.tn(t), prog.tn(*asked), prog.tn(given)));
        }
        Ok(())
    }

    /// Whether a and b are two types where a type parameter is one of its own (a projection may be any)
    fn rigid_apart(&self, a: Ty, b: Ty, depth: u32) -> bool {
        let prog = self.prog;
        if a == b || depth > 8 {
            return false;
        }
        let parameter = |t: Ty| matches!(t, Ty::Struct(sid) if prog.is_placeholder(sid));
        let projection = |t: Ty| matches!(t, Ty::Struct(sid) if prog.assoc_placeholder_of(sid).is_some());
        if projection(a) || projection(b) || matches!(a, Ty::Assoc(_)) || matches!(b, Ty::Assoc(_)) {
            return false;
        }
        match (a, b) {
            (Ty::Ref(m, x), Ty::Ref(n, y)) => m != n || self.rigid_apart(*x, *y, depth + 1),
            _ if parameter(a) || parameter(b) => true,
            (Ty::Struct(x), Ty::Struct(y)) if prog.base_of(x) == prog.base_of(y) => {
                let (x, y) = (&prog.structs[x as usize].args, &prog.structs[y as usize].args);
                x.len() == y.len() && x.iter().zip(y).any(|(&x, &y)| self.rigid_apart(x, y, depth + 1))
            }
            _ => prog.surely_apart(a, b),
        }
    }

    /// `Extend::extend(&mut v, more)`, `Vec::extend(&mut v, more)`, `<Vec<u8> as Extend<&u8>>::extend(&mut v, more)` of one
    /// of std's collections: `{ let into = &mut v; into.extend(more) }`
    #[cold]
    #[inline(never)]
    pub(crate) fn extend_path_call(&mut self, callee: &Expr, args: &[Expr]) -> R<Option<V>> {
        let ([target, more], Expr::Path(q, p)) = (args, callee) else { return Ok(None) };
        let Some((owner, item)) = self.prog.std_extend_path(q.as_deref(), p, &self.env.params) else { return Ok(None) };
        let receiver = self.peek(target);
        let grown = |t: Ty| matches!(t, Ty::Struct(sid) if self.prog.is_prelude_struct(sid));
        // (another type's, `<Bag as Extend<u8>>::extend(&mut bag, more)` of the program's impl: by the trait's declaration)
        let another = match &owner {
            // (`Vec::extend(..)` leaves the elements' type out)
            Some(owner) => !self.parse_ty(owner).map_or_else(
                |_| matches!(owner, crate::parse::Ty::Path(None, path) if path.segs.last().is_some_and(|name| {
                    self.prog.struct_index.get(name.name.as_str()).is_some_and(|&sid| self.prog.is_prelude_struct(sid))
                })),
                grown,
            ),
            None => self.prog.traits.contains_key("Extend") && !receiver.is_some_and(|t| grown(self.collection_of(t))),
        };
        if another {
            return Ok(None);
        }
        if let Some(t) = receiver {
            let place = match t {
                Ty::Ref(true, inner) => *inner,
                _ => return err(expr_start(target), format!("mismatched types: expected `&mut _`, found `{}`", self.prog.tn(t))),
            };
            let collection = self.collection_of(place);
            if let Some(owner) = &owner && let Ty::Struct(found) = collection && self.prog.is_prelude_struct(found) {
                let written = self.parse_ty(owner);
                if let Ok(written @ Ty::Struct(asked)) = written && asked != found
                    && !has_hole(self.prog, written) && !self.prog.has_param(written) && !has_hole(self.prog, place)
                {
                    self.same(expr_start(target), place, written)?;
                }
                // (`Vec::extend(&mut deque, ..)`, with no type arguments)
                if written.is_err() && let crate::parse::Ty::Path(None, path) = owner && let Some(name) = path.segs.last().map(|segment| &segment.name)
                    && self.prog.struct_index.get(name.as_str()).is_some_and(|&asked| asked != self.prog.base_of(found))
                {
                    return err(expr_start(target), format!("mismatched types: expected `&mut {name}<_>`, found `&mut {}`", self.prog.tn(place)));
                }
            }
            if let Some(item) = item {
                self.extend_path_items(p, collection, item, more)?;
            }
        }
        let borrowed = match strip_paren(target) {
            Expr::Ref(true, _) => target.clone(),
            _ => Expr::Ref(true, Box::new(Expr::Unary("*".into(), Box::new(Expr::Paren(Box::new(target.clone()))), Default::default()))),
        };
        // (a place that the argument does not name: the method call's own borrow of it, which tells what the items add)
        if let Expr::Ref(true, place) = strip_paren(target)
            && let Some(root) = borrowck::root_local(strip_paren(place)) && !borrowck::mentions(more, root)
            && (!has_first_index(place, more) || self.is_std_indexed(place))
        {
            let call = self.keep_expr(mcall(Expr::Paren(place.clone()), "extend", vec![more.clone()]));
            if let Expr::MethodCall(receiver, _, _, given, _) = call && let Expr::Paren(copy) = &**receiver {
                self.copy_lets(place, copy);
                self.copy_lets(more, &given[0]);
            }
            return Ok(Some(self.expr(call, None)?));
        }
        // (a name that no source writes: `more` is evaluated in its scope)
        const INTO: &str = "<extended>";
        let binding = Stmt::Let(Pat::Ident(false, false, INTO.into(), None), None, Some(borrowed), None, Default::default());
        let call = mcall(path_expr(INTO), "extend", vec![more.clone()]);
        let block = self.keep_expr(Expr::Block(None, false, Block { stmts: vec![binding, Stmt::Expr(call, false)], spos: Default::default() }));
        if let Expr::Block(_, _, body) = block
            && let [Stmt::Let(_, _, Some(borrowed), ..), Stmt::Expr(Expr::MethodCall(_, _, _, given, _), _)] = body.stmts.as_slice()
        {
            let copy = match borrowed {
                Expr::Ref(_, inner) if !matches!(strip_paren(target), Expr::Ref(true, _)) => match &**inner {
                    Expr::Unary(_, inner, _) => strip_paren(inner),
                    other => other,
                },
                other => other,
            };
            self.copy_lets(target, copy);
            self.copy_lets(more, &given[0]);
        }
        Ok(Some(self.expr(block, None)?))
    }

    /// `<Vec<u8> as Extend<&u8>>::extend(&mut v, more)`, with the items' type written: the collection has that impl (E0277),
    /// and `more` gives such items (E0271)
    #[cold]
    #[inline(never)]
    fn extend_path_items(&self, p: &crate::parse::Path, collection: Ty, item: &crate::parse::Ty, more: &Expr) -> R<()> {
        let prog = self.prog;
        let told = |t: Ty| !has_hole(prog, t) && !prog.has_param(t);
        let Some(item) = self.parse_ty(item).ok().filter(|&item| self.user_code && told(item) && told(collection)) else { return Ok(()) };
        if let Some(message) = self.unmet_item_goal(collection, "Extend", item) {
            return err(p.pos, message);
        }
        let Some(t) = self.peek(more).filter(|&t| told(t)) else { return Ok(()) };
        let given = match t {
            Ty::Array(element, _) => Some(*element),
            _ => prog.std_into_iter_assoc(t, "Item").or_else(|| prog.assoc_of_trait(t, "Item", "IntoIterator")).or_else(|| prog.assoc_of(t, "Item")),
        };
        if let Some(given) = given.filter(|&given| told(given) && prog.surely_apart(given, item)) {
            let code = crate::traits::SOLVED_NO.replace("E0277", "E0271");
            return err(expr_start(more), format!("type mismatch resolving `<{} as IntoIterator>::Item == {}`: it is `{}` {code}", prog.tn(t), prog.tn(item), prog.tn(given)));
        }
        Ok(())
    }

    /// Whether the indices in the place e are all of arrays, slices and std's collections, not by an IndexMut of the program's
    fn is_std_indexed(&self, e: &Expr) -> bool {
        match e {
            Expr::Paren(x) | Expr::Field(x, ..) | Expr::Unary(_, x, _) => self.is_std_indexed(x),
            Expr::Index(x, ..) => self.is_std_indexed(x) && self.peek(x).is_some_and(|t| match self.strip_refs(t) {
                Ty::Array(..) | Ty::Slice(_) => true,
                Ty::Struct(sid) => self.prog.is_prelude_struct(sid),
                _ => false,
            }),
            _ => true,
        }
    }

    /// Whether what the place e indexes is a value of std's that derefs to shared data alone, `cell.borrow()[slot()]` or
    /// an Rc's: an error (E0596), which the ordinary call tells
    fn is_shared_indexed(&self, e: &Expr) -> bool {
        let indexed = indices_of(e, &mut vec![]);
        !matches!(indexed, Expr::Path(..)) && matches!(self.peek(indexed), Some(Ty::Struct(sid)) if self.prog.is_prelude_struct(sid)
            && self.prog.std_method(sid, "deref").is_some() && self.prog.std_method(sid, "deref_mut").is_none())
    }

    /// `vs[slot()].extend(items())`: the receiver's indices that the program computes, before the argument, and before
    /// them what is evaluated before them (`table()[slot()]`, `vs[i][{ i += 1; 0 }]`)
    #[cold]
    #[inline(never)]
    fn extend_indexed(&mut self, mc: &Expr, expected: Option<Ty>) -> R<V> {
        const INDEXED: &str = "<indexed>";
        // (names that no source writes. `first` counts the indices that are still to be named)
        fn named(e: &Expr, first: &mut usize, count: &mut usize) -> Expr {
            match e {
                Expr::Paren(x) => Expr::Paren(Box::new(named(x, first, count))),
                Expr::Field(x, name, at) => Expr::Field(Box::new(named(x, first, count)), name.clone(), *at),
                Expr::Unary(op, x, at) => Expr::Unary(op.clone(), Box::new(named(x, first, count)), *at),
                Expr::Index(x, index, at) => {
                    let x = Box::new(named(x, first, count));
                    if *first == 0 {
                        return Expr::Index(x, index.clone(), *at);
                    }
                    *first -= 1;
                    let mut value = |e: &Expr| {
                        if index_values(e).next().is_none() {
                            return Box::new(e.clone());
                        }
                        *count += 1;
                        Box::new(path_expr(&format!("<index {count}>")))
                    };
                    let index = match &**index {
                        Expr::Range(start, end, closed) => Box::new(Expr::Range(start.as_deref().map(&mut value), end.as_deref().map(&mut value), *closed)),
                        index => value(index),
                    };
                    Expr::Index(x, index, *at)
                }
                Expr::Path(..) => e.clone(),
                _ => path_expr(INDEXED),
            }
        }
        let Expr::MethodCall(receiver, method, types, margs, at) = mc else { return err(SP, "internal: no extend call") };
        let assigns = acts(&margs[0], false);
        let mut indices = vec![];
        let indexed = indices_of(receiver, &mut indices);
        // (up to the last one that acts, which the ones before it may depend on)
        indices.truncate(indices.iter().rposition(|index| index_is_first(index, assigns)).map_or(0, |last| last + 1));
        let place = named(receiver, &mut indices.len(), &mut 0);
        let call = self.keep_expr(Expr::MethodCall(Box::new(place), method.clone(), types.clone(), margs.clone(), *at));
        self.copy_lets(mc, call);
        self.scopes.push(vec![]);
        let mut first: Vec<(String, &Expr)> = vec![];
        if !matches!(indexed, Expr::Path(..)) {
            first.push((INDEXED.to_string(), indexed));
        }
        for (k, value) in indices.into_iter().flat_map(index_values).enumerate() {
            first.push((format!("<index {}>", k + 1), value));
        }
        for (name, e) in first {
            let t = self.peek(e);
            self.bk_frame();
            let given = self.expr(e, t);
            let srcs = self.bk_frame_end();
            let (v, t) = given?;
            if t == Ty::Never {
                self.scopes.pop();
                return Ok((None, Ty::Never));
            }
            self.bind(name.clone(), t, v);
            self.bk_def_named(&name, &srcs, e);
        }
        let result = self.expr(call, expected)?;
        self.pop_scope();
        Ok(result)
    }

    /// `v.extend(arg)` of one of std's collections: an arg that is no iterator is made one, by its `into_iter()`, or by the
    /// `iter()` or `iter_mut()` of what it refers to. Items that are `&T` are copied by `__extend_ref` (T: Copy)
    pub(crate) fn extend_call(&mut self, mc: &Expr, expected: Option<Ty>) -> R<Option<V>> {
        let Expr::MethodCall(receiver, method, _, margs, _) = mc else { return Ok(None) };
        if method != "extend" || margs.len() != 1 {
            return Ok(None);
        }
        // (the `recv.extend(__exr_ext)` rebuilt below is an ordinary method call)
        if matches!(&margs[0], Expr::Path(_, p) if is_ident(p, "__exr_ext")) {
            return Ok(None);
        }
        let Some(rt) = self.peek(receiver).map(|t| self.collection_of(t)) else {
            return Ok(None);
        };
        let Ty::Struct(sid) = rt else { return Ok(None) };
        if self.user_code && self.prog.is_placeholder(sid) {
            self.placeholder_extend(sid, &margs[0])?;
        }
        // (the prelude's collections only: a program's own `LinkedList` or `HashMap` keeps its extend, by ordinary
        // dispatch, whatever its argument)
        let base = self.prog.base_of(sid) as usize;
        if !self.prog.struct_item.get(base).is_some_and(|&item| item >= self.prog.std_items_from) {
            return Ok(None);
        }
        if has_first_index(receiver, &margs[0]) && !self.is_shared_indexed(receiver) {
            return self.extend_indexed(mc, expected).map(Some);
        }
        let bname = self.prog.structs[base].name.clone();
        let accepts_refs = matches!(bname.as_str(), "Vec" | "BinaryHeap" | "HashSet" | "BTreeSet" | "VecDeque" | "LinkedList") && self.prog.method(sid, "__extend_ref").is_some();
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
        let definite = |cx: &Self, t: Ty| !cx.prog.has_param(t) && !has_hole(cx.prog, t) && !cx.prog.names_placeholder(t, 0);
        let given = at.map(|t| self.given_items(t));
        if let (Some(t), Some(Given::No), true) = (at, &given, self.user_code) {
            return err(expr_start(arg), format!("`{}` is not an iterator (E0277)", self.prog.tn(t)));
        }
        let paren = |e: &Expr| Expr::Paren(Box::new(e.clone()));
        // (the argument is first put in a local, whose items are taken then: a literal `[1, 2]` is no place, and the value
        // of a `&mut Vec<T>` is moved, not borrowed again)
        let mut local: Option<(&'static str, &Expr)> = None;
        let iter_e: Option<Expr> = match (at, given) {
            (Some(Ty::Array(element, _)), _) => {
                local = Some(("__exr_arr", arg));
                // (before 2021 the method `into_iter()` of an array is its `iter()`: a map takes no references to pairs)
                let moved = self.needs_drop(*element) || !self.prog.implements(*element, "Copy")
                    || self.edition() < 2021 && matches!(bname.as_str(), "HashMap" | "BTreeMap" | "LinkedList");
                Some(if moved {
                    // (values that need drop: moved into a Vec, whose into_iter yields them, as std's array IntoIter)
                    // (the array itself evaluated first, below: a copy of it would lose what the type inference gave its
                    // elements, `v.extend([OsString::from("-i"), path.join("x").into()])` (cc))
                    mcall(super::vec_from(path_expr("__exr_arr")), "into_iter", vec![])
                } else if matches!(bname.as_str(), "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet" | "VecDeque" | "LinkedList") {
                    mcall(path_expr("__exr_arr"), "into_iter", vec![])
                } else {
                    mcall(path_expr("__exr_arr"), "iter", vec![])
                })
            }
            (Some(Ty::Ref(..)), Some(Given::By(name))) => match strip_paren(arg) {
                Expr::Ref(_, inner) if name != "into_iter" && matches!(strip_paren(inner), Expr::Path(..) | Expr::Field(..)) => {
                    Some(mcall(paren(inner), name, vec![]))
                }
                _ => {
                    local = Some(("__exr_ext0", arg));
                    Some(mcall(path_expr("__exr_ext0"), name, vec![]))
                }
            },
            // (std's `IntoIterator for Box<[T]>` gives the values in every edition, unlike the method before 2024)
            (Some(Ty::Box(Ty::Slice(_))), Some(Given::By(_))) => {
                Some(mcall(mcall(paren(arg), "into_vec", vec![]), "into_iter", vec![]))
            }
            (Some(_), Some(Given::By(name))) => Some(mcall(paren(arg), name, vec![])),
            _ => None,
        };
        let iter_e: Option<&'static Expr> = iter_e.map(|e| self.keep_expr(e));
        if let (Some(e), Some(t)) = (iter_e, at) { self.keep_to_std(e, t); }
        self.scopes.push(vec![]);
        if let Some((name, value)) = local {
            // The iterator borrows the temporary, but a copied element
            // still holds any references from the array expression.
            self.bk_frame();
            let given = self.expr(value, None);
            let srcs = self.bk_frame_end();
            let (v, t) = given?;
            self.bind(name.into(), t, v);
            self.bk_def_named(name, &srcs, value);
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
        // lowered, by its type as a known one)
        if at.is_none() && iter_e.is_none() && matches!(t, Ty::Struct(_) | Ty::Ref(..))
            && let Given::By(name) = self.given_items(t)
        {
            self.bind("__exr_ext0".into(), t, v);
            let e: &Expr = self.keep_expr(mcall(path_expr("__exr_ext0"), name, vec![]));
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
            && [elem, actual].into_iter().all(|a| definite(self, a))
        {
            return err(SP, format!("the trait bound `{}: Extend<{}>` is not satisfied (E0277)", self.prog.tn(rt), self.prog.tn(actual)));
        }
        // (a map's key and value: its first two arguments, before a HashMap's hasher)
        let pair_refs = matches!(bname.as_str(), "HashMap" | "BTreeMap") && matches!(item, Some(Ty::Struct(pair))
            if self.prog.is_tuple(pair) && matches!(self.prog.structs[pair as usize].args.as_slice(), [Ty::Ref(false, k), Ty::Ref(false, v)]
                if self.prog.structs[sid as usize].args.get(..2) == Some(&[**k, **v][..])));
        // (`v.extend(&[a])` of a `Vec<T>` whose T is not Copy, `s.extend([1])` of a String; an array's items as it gives
        // them, `s.extend(["a", "b"])`: here it may be gone through by its `iter()`)
        let given = match at { Some(Ty::Array(element, _)) => Some(*element), _ => item };
        if self.user_code && let Some(item) = given && !has_hole(self.prog, item) && !has_hole(self.prog, rt)
            && let Some(message) = self.unmet_item_goal(rt, "Extend", item)
        {
            return err(expr_start(arg), message);
        }
        // (a type parameter's elements and another's items)
        if self.user_code && accepts_refs && let Some(item) = given && item != elem && !matches!(item, Ty::Ref(false, i) if *i == elem)
            && self.prog.names_placeholder(rt, 0) && self.rigid_apart(item, elem, 0)
        {
            return err(expr_start(arg), format!("the trait bound `{}: Extend<{}>` is not satisfied {}",
                self.prog.tn(rt), self.prog.tn(item), crate::traits::SOLVED_NO));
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
            } else if self.bk_on() && self.bk_iter_copies_referent(arg) && let Some(it) = self.bk_local_of("__exr_ext") {
                // (`v.extend(ps.iter().map(|p| p.name))`: what the items point to holds, not the loan of `ps`, as when they
                // are collected)
                let items = self.bk_referent_sources(t, &srcs);
                self.bk.iter_items.insert(it, items);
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
