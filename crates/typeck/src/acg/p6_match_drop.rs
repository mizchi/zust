use super::*;
use crate::parse::{Block as PBlock, Expr, Pat, Path, Stmt};
use crate::types::{Ty, intern};
use crate::acg::clif::{AbiParam, Signature, TrapCode, types};
use crate::ir::{Block, IntCC, StackSlot, Value};
use lit::Lit;

/// ループのラベル (syn の `l.name.ident` と同じく `'` を除く)
fn label_name(l: &Option<String>) -> Option<String> {
    l.as_ref().map(|s| s.trim_start_matches('\'').to_string())
}

impl Cx<'_> {
    // --- match / if let / while let --------------------------------------

    /// match 対象を place にする。値なら一時変数に置く。None は発散
    /// The scrutinee's place for patterns `pats` (bk_scrutinee): a mutable place when one of them binds by `ref mut`, so
    /// that a scrutinee through a user `Deref` (`match *b { ref mut n => .. }`, `let ref mut z = *y;`) calls `deref_mut`
    pub(crate) fn scrut_place(&mut self, e: &Expr, expected: Option<Ty>, pats: &[&Pat]) -> R<Option<Place>> {
        // (only a place reached through something (`*b`, `p.x`) can be through a Deref: a local's pattern is not read)
        if !matches!(strip_paren(e), Expr::Path(..)) && is_place_expr(e) && pats.iter().any(|p| binds_ref_mut(p)) {
            self.scrut_mut = true;
        }
        let expected = expected.or_else(|| self.qualified_pattern_literal_ty(e, pats));
        let r = self.bk_scrutinee(e, expected, pats);
        self.scrut_mut = false;
        r
    }

    /// `let (a, b): (Vec<i32>, Vec<i32>) = ..`: 型注釈を期待型として渡す
    pub(crate) fn scrutinee_as(&mut self, e: &Expr, expected: Option<Ty>) -> R<Option<Place>> {
        self.last_scrut = None;
        // `v[..]` / `a[1..]` (サイズ不定の [T] の場所): fat pointer の置き場所を `[T]` 型の place として渡す
        // (スライスパターンだけが受け付け、要素は値で束縛する)
        if let Expr::Index(_, ix, _) = strip_paren(e) {
            if matches!(&**ix, Expr::Range(..)) {
                let r = self.keep_expr(Expr::Ref(false, Box::new(e.clone())));
                let (v, t) = self.expr(r, None)?;
                let (Some(v), Ty::Ref(_, Ty::Slice(el))) = (v, t) else {
                    return err(SP, "unsupported range scrutinee");
                };
                return Ok(Some(Place::Mem(v, 0, Ty::Slice(el))));
            }
        }
        let bare_none = expected.is_some() && matches!(strip_paren(e), Expr::Path(None, pa) if pa.segs.len() == 1 && pa.segs[0].name == "None");
        // In a single module an imported unit variant is a value, even
        // though its identifier would otherwise be treated as a place.
        let unit_variant = !self.prog.has_mods && !self.prog.imported_variants.is_empty()
            && matches!(strip_paren(e), Expr::Path(None, path) if ident_of(path).is_some_and(|name| {
                self.lookup(name).is_none() && !self.prog.const_index.contains_key(name)
                    && self.prog.variant_by_name(name).is_some_and(|(sid, vi)| {
                        let def = &self.prog.structs[sid as usize];
                        def.variants[vi].kind == crate::types::VariantKind::Unit
                            && self.prog.imported_variants.iter().any(|(owner, imported)| {
                                owner == &def.name && (imported == "*" || imported == name)
                            })
                    })
            }));
        if is_place_expr(e) && !bare_none && !unit_variant {
            let m = self.bk.place_mut || std::mem::take(&mut self.scrut_mut);
            let pm = std::mem::replace(&mut self.bk.place_mut, m);
            let p = self.place(e);
            self.bk.place_mut = pm;
            let p = p?;
            // Destructuring an explicitly typed reference is a coercion site.
            // Borrow the place once and match the result of Deref[Mut].
            if let (Ty::Ref(m, Ty::Struct(sid)), Some(target @ Ty::Ref(to_mut, inner))) = (p.ty(), expected)
                && (m || !to_mut) && *inner != Ty::Struct(*sid)
                && !self.prog.has_param(*inner) && self.prog.has_deref(*sid)
                && let (Some(value), _) = self.read(p)
                && let Some(v) = self.deref_coerce_user(value, *sid, *inner, to_mut, expr_start(e))?
            {
                let tmp = self.temp(target);
                self.write(Place::Mem(tmp, 0, target), Some(v));
                return Ok(Some(Place::Mem(tmp, 0, target)));
            }

            // (the annotation is the place's type (`let ref s: String = n;` with n an i32 is E0308); not a pointer's,
            // to which a coercion may apply)
            let coercible = |t: Ty| matches!(t, Ty::Ref(..) | Ty::Ptr(..) | Ty::Box(_) | Ty::Fn(_) | Ty::Dyn(_) | Ty::Never);
            if let Some(t) = expected.filter(|&t| t != p.ty() && !coercible(t) && !coercible(p.ty()) && !super::has_hole(self.prog, t)) {
                self.same(err_pos(e), p.ty(), t)?;
            }
            return Ok(Some(p));
        }
        let (v, t) = self.expr(e, expected)?;
        // 一時値の match 対象は文の終わりまで所有する (パターンがムーブしたらフラグを下ろす)
        if let Some(v) = v {
            if t != Ty::Never {
                self.last_scrut = self.own_temp(v, t);
            }
        }
        Ok(match (v, t) {
            (_, Ty::Never) => None,
            // (a fat reference's value is the address of its two words, which can be another variable's (`&*x`): a
            // pattern that binds it by reference (`let ref mut y = &*x;`) must not reach that variable)
            (Some(a), t @ Ty::Ref(..)) if t.is_fat() => {
                let tmp = self.temp(t);
                self.copy(tmp, a, t);
                Some(Place::Mem(tmp, 0, t))
            }
            (Some(a), t) if t.is_agg() => Some(Place::Mem(a, 0, t)),
            (Some(v), t) => {
                let var = self.b.declare_var(clif_ty(t).unwrap());
                self.b.def_var(var, v);
                Some(Place::Var(var, t))
            }
            (None, t) => Some(Place::Zst(t)),
        })
    }

    /// e is a capture the closure holds by value, of a type that needs drop, and a pattern binds part of it by value
    pub(crate) fn takes_capture(&self, e: &Expr, pats: &[&Pat]) -> bool {
        let Expr::Path(None, p) = strip_paren(e) else { return false };
        let Some(id) = ident_of(p) else { return false };
        self.caps.iter().any(|c| c.0 == id && !c.2)
            && self.lookup(id).is_some_and(|(l, t)| self.is_value_cap(id, l) && self.needs_drop(t))
            && pats.iter().any(|p| crate::ast_closure::binds_by_value(p))
    }

    /// Uses in an arm can resolve the return type of a method in the scrutinee.
    fn inferred_scrutinee_type(&self, expr: &Expr) -> Option<Ty> {
        let expr = strip_paren(expr);
        if !matches!(expr, Expr::Call(..) | Expr::MethodCall(..) | Expr::Tuple(..)) {
            return None;
        }
        self.lets.get(&(expr as *const Expr as usize)).copied()
            .filter(|&ty| !self.prog.has_param(ty) && !has_hole(self.prog, ty))
    }

    fn let_scrutinee(&mut self, pat: &Pat, expr: &Expr) -> R<Option<Place>> {
        // An explicitly typed variant pattern constrains the constructor
        // on the right before an integer literal there defaults to i32.
        let from_pattern = (|| {
            let (Pat::Path(path) | Pat::TupleStruct(path, _) | Pat::Struct(path, ..)) = pat else { return None };
            let args = &path.segs.iter().find(|seg| !seg.args.is_empty())?.args;
            let Expr::Call(f, _) = strip_paren(expr) else { return None };
            let Expr::Path(None, ctor) = strip_paren(f) else { return None };
            if ctor.segs.iter().any(|s| !s.args.is_empty()) { return None; }
            let (sid, _) = self.prog.variant_by_p(&PPath::of(ctor), self.self_sid)?;
            let (owner, _) = self.prog.variant_by_p(&PPath::of(path), self.self_sid)?;
            if self.prog.base_of(owner) != self.prog.base_of(sid) { return None; }
            let args = self.turbofish_targs(sid, args).ok()?.into_iter().collect::<Option<Vec<_>>>()?;
            self.prog.instantiate(self.prog.base_of(sid), args).ok().map(Ty::Struct)
        })();
        let expected = from_pattern.or(self.bare_none_ty(expr, &[pat])?).or_else(|| self.inferred_scrutinee_type(expr));
        self.scrut_place(expr, expected, &[pat])
    }

    /// `match None { Some(3u8) => .. }` / `if let Some(x) = None`: the Option type, its payload from a `Some(..)`
    /// pattern; with none, `()` (rustc's `!` fallback for `Some(v) => v` in a diverging context)
    pub(crate) fn bare_none_ty(&mut self, scrut: &Expr, pats: &[&Pat]) -> R<Option<Ty>> {
        if !matches!(strip_paren(scrut), Expr::Path(None, pa) if pa.segs.len() == 1 && pa.segs[0].name == "None" && pa.segs[0].args.is_empty()) {
            return Ok(None);
        }
        // (a local or const named `None` is not the variant)
        if self.lookup("None").is_some() {
            return Ok(None);
        }
        // (the type inference saw the uses: `if let Some(x) = None { match x { E::V => .. } }`)
        if let Some(&t) = self.lets.get(&(strip_paren(scrut) as *const Expr as usize)).or_else(|| self.lets.get(&(scrut as *const Expr as usize))) {
            if matches!(t, Ty::Struct(_)) && !self.prog.has_param(t) {
                return Ok(Some(t));
            }
        }
        let inner = pats.iter().find_map(|p| match p {
            Pat::TupleStruct(sp, a) if a.len() == 1 && sp.segs.len() == 1 && sp.segs[0].name == "Some" => self.payload_pat_ty(&a[0]),
            _ => None,
        });
        let ob = *self.prog.struct_index.get("Option").ok_or("Option is not available")?;
        Ok(Some(Ty::Struct(self.prog.instantiate(ob, vec![inner.unwrap_or(Ty::Unit)])?)))
    }

    /// the type a pattern pins down by itself (a literal, a const, a variant of a non-generic enum)
    fn payload_pat_ty(&mut self, p: &Pat) -> Option<Ty> {
        match p {
            Pat::Lit(e) => self.peek(e),
            Pat::Path(pa) | Pat::TupleStruct(pa, _) | Pat::Struct(pa, _, _) if pa.segs.len() == 2 => {
                let &sid = self.prog.struct_index.get(pa.segs[0].name.as_str())?;
                self.prog.structs[sid as usize].generics.is_empty().then_some(Ty::Struct(sid))
            }
            p => {
                let n = match p {
                    Pat::Path(pa) if pa.segs.len() == 1 => pa.segs[0].name.as_str(),
                    p => const_ident_pat(self.prog, p)?,
                };
                self.prog.const_index.get(n).map(|&ci| self.prog.consts[ci as usize].ty)
            }
        }
    }

    /// Use a qualified constant's type for an otherwise unsuffixed scrutinee.
    pub(crate) fn qualified_pattern_literal_ty(&mut self, scrutinee: &Expr, patterns: &[&Pat]) -> Option<Ty> {
        if !lit_scrutinee(scrutinee) {
            return None;
        }
        patterns.iter().find_map(|pattern| {
            let ty = match pattern {
                Pat::Lit(e) => self.qualified_pattern_const_ty(e),
                Pat::Range(start, end, _) => start.iter().chain(end).find_map(|bound| self.qualified_pattern_const_ty(bound)),
                _ => None,
            }?;
            (!self.prog.has_param(ty)).then_some(ty)
        })
    }

    fn qualified_pattern_const_ty(&mut self, e: &Expr) -> Option<Ty> {
        let Expr::Path(Some(qualifier), path) = e else { return None };
        let self_ty = self.parse_ty(qualifier).ok()?;
        let name = &path.segs.last()?.name;
        let base = self.ty_key(self_ty);
        let exact = if let [.., tr, _] = path.segs.as_slice() {
            let tr = &tr.name;
            self.prog.const_index.get(&format!("{base} as {tr}::{name}"))
                .or_else(|| self.prog.const_index.get(&format!("{tr}::{name}")))
        } else {
            self.prog.const_index.get(&format!("{base}::{name}"))
        };
        let ci = exact.copied().or_else(|| self.const_of(e))?;
        let ci = self.pick_const_qualified(ci, self_ty, path, None);
        Some(self.prog.consts[ci as usize].ty)
    }

    /// the type a pattern of number literals / constants pins down (a tuple of them: each element's)
    fn pat_ty(&mut self, p: &Pat) -> Option<Ty> {
        match p {
            Pat::Lit(e) if matches!(&**e, Expr::Path(Some(_), _)) => self.qualified_pattern_const_ty(e),
            Pat::Lit(e) if lit_suffix(e) == Some(true) => self.peek(e),
            Pat::Path(pa) if pa.segs.len() == 2 => match Ty::from_suffix(&pa.segs[0].name) {
                Some(t) if crate::program::prim_assoc_const(t, &pa.segs[1].name).is_some() => Some(t),
                _ => self.const_of(&Expr::Path(None, pa.clone())).map(|ci| self.prog.consts[ci as usize].ty),
            },
            Pat::Path(pa) if pa.segs.len() == 1 => {
                let n = pa.segs[0].name.as_str();
                self.prog.const_index.get(n).map(|&ci| self.prog.consts[ci as usize].ty)
            }
            Pat::Range(start, end, _) => start.iter().chain(end.iter()).find_map(|bound| {
                self.pat_ty(&range_end_pat(bound)?)
            }),
            Pat::Tuple(ps) if !ps.is_empty() => {
                let ts = ps.iter().map(|p| self.pat_ty(p)).collect::<Option<Vec<Ty>>>()?;
                let base = self.prog.tuple_base(ts.len());
                Some(Ty::Struct(self.prog.instantiate(base, ts).ok()?))
            }
            _ => None,
        }
    }

    pub(super) fn guard_condition(&mut self, c: &Expr) -> R<Option<Value>> {
        // (a guard is a terminating scope: its temporaries go away before the arm or the next one runs, also
        // their drops: `_ if D(&x).ok() => { x = 2; }` drops the D before the arm, seeing x = 1)
        let (t0, bk0) = (self.temps.len(), self.bk.stmt_temps.len());
        // A guard's condition borrows while it runs. The match result
        // can borrow only from the arm that produces it.
        self.bk_frame();
        let condition = self.expr(c, Some(Ty::Bool));
        self.bk_frame_end_quiet();
        let (c, ct) = condition?;
        self.same(SP, ct, Ty::Bool)?;
        if c.is_some() {
            self.drop_temps(t0);
        }
        self.bk_temps_end(bk0);
        Ok(c)
    }

    pub(crate) fn match_(&mut self, m: &Expr, expected: Option<Ty>) -> R<V> {
        self.match_with_scrutinee(m, expected, None)
    }

    pub(crate) fn match_with_scrutinee(
        &mut self,
        m: &Expr,
        expected: Option<Ty>,
        scrutinee: Option<(Place, Vec<borrowck::Src>)>,
    ) -> R<V> {
        let Expr::Match(scrut, arms) = m else {
            return err(SP, "internal: match_ on a non-match expression");
        };
        let expected = self.future_branch_expected(m, expected);
        if self.user_code && !self.prog.has_mods {
            for arm in arms {
                if let Some(kind) = self.shadowed_pattern_item(&arm.pat) {
                    return Err(self.at(arm.pos, format!("match bindings cannot shadow {kind} (E0530)")));
                }
            }
        }
        // (arms that are distinct closures with no captures and one signature, with nothing expected: rustc coerces
        // them to that fn pointer)
        // (inference may have given the match its first arm's closure type: that is no fn pointer either)
        let lub = || self.closures_lub(&arms.iter().map(|a| &a.body).collect::<Vec<_>>());
        let lubbed = match expected {
            None => lub(),
            Some(Ty::Struct(s)) if self.prog.closure_of_struct.contains_key(&self.prog.base_of(s)) => lub(),
            _ => None,
        };
        if lubbed.is_some() {
            self.lub_fnptr += 1;
            let r = self.match_with_scrutinee(m, lubbed, scrutinee);
            self.lub_fnptr -= 1;
            return r;
        }
        // (E0408: before anything of the arms' types, as rustc's resolver checks it, and before an arm with a guard
        // becomes one arm per alternative)
        if self.user_code {
            for a in arms.iter().filter(|a| has_or(&a.pat)) {
                self.or_pat_names(&a.pat, &mut vec![])?;
            }
        }
        // (an arm with a guard and an or-pattern: the guard runs for each alternative that matches, left to right.
        // The arm becomes one arm per alternative)
        // (so does one whose alternatives move out of a place, `E::A(x, ..) | E::B(x, ..)` on a local: each arm splits
        // the local by its own variant's layout (split_moved), as the alternative that matched is known only there.
        // Only a place that is no reference and has something to drop, and an arm with no `ref` binding: the check that
        // its alternatives bind each name in one mode (`(0, ref y) | (y, 0)`) looks at the or-pattern whole)
        let place = matches!(strip_paren(scrut), Expr::Path(..) | Expr::Field(..))
            && self.peek(scrut).is_some_and(|t| !matches!(t, Ty::Ref(..)) && self.needs_drop(t));
        let per_alt = |a: &crate::parse::Arm| has_or(&a.pat) && (a.guard.is_some() || (place && binds_by_value(&a.pat) && !binds_by_ref(&a.pat)));
        if arms.iter().any(per_alt) {
            let mut out = vec![];
            let mut groups: Vec<u32> = vec![];
            let mut origins = vec![];
            let mut changed = false;
            for (ai, a) in arms.iter().enumerate() {
                // (counted before they are made: a tuple of `true | false` fields in tuples of them is 2^n alternatives)
                let alts = if per_alt(a) && (2..=32).contains(&alt_count(&a.pat)) { or_alts(&a.pat) } else { vec![] };
                if alts.len() < 2 || alts.len() > 32 {
                    out.push(a.clone());
                    origins.push((ai, false));
                    groups.push(u32::MAX);
                    continue;
                }
                changed = true;
                // (the bindings in the first alternative's order, which their drops follow (in reverse) whichever
                // alternative matched: `E::A(x, y) | E::B(y, x)` drops y, then x. An arm of an alternative that binds
                // them in another order rebinds them in that order first, `let (x, y) = (x, y);`)
                let mut first = vec![];
                self.or_pat_names(&alts[0], &mut first)?;
                for (k, p) in alts.into_iter().enumerate() {
                    let mut body = a.body.clone();
                    let mut rebound = false;
                    if k > 0 && first.len() > 1 && !binds_by_ref(&p) {
                        let mut mine = vec![];
                        self.or_pat_names(&p, &mut mine)?;
                        if mine != first {
                            rebound = true;
                            let pat = Pat::Tuple(first.iter().map(|(n, _, m)| Pat::Ident(false, *m, n.clone(), None)).collect());
                            let init = Expr::Tuple(first.iter().map(|(n, _, _)| path_expr(n)).collect());
                            body = Expr::Block(
                                None,
                                false,
                                crate::parse::Block {
                                    stmts: vec![
                                        crate::parse::Stmt::Let(pat, None, Some(init), None, Default::default()),
                                        crate::parse::Stmt::Expr(body, false),
                                    ],
                                    spos: Default::default(),
                                },
                            );
                        }
                    }
                    out.push(crate::parse::Arm { pat: p, pos: a.pos, guard: a.guard.clone(), body });
                    origins.push((ai, rebound));
                    groups.push(ai as u32);
                }
            }
            if changed {
                let m2 = self.keep_expr(Expr::Match(scrut.clone(), out));
                // Inference keys are addresses. Copy them after the new
                // arms have reached their final positions, including the
                // original body inside a synthetic binding-order block.
                let Expr::Match(subject, expanded) = m2 else { unreachable!() };
                let mut original = vec![];
                let mut copied = vec![];
                let mut record = |from: &Expr, to: &Expr| {
                    super::p3_ops::expr_type_keys(from, &mut original);
                    super::p3_ops::expr_type_keys(to, &mut copied);
                };
                record(scrut, subject);
                for ((index, rebound), arm) in origins.into_iter().zip(expanded) {
                    let src = &arms[index];
                    if let (Some(from), Some(to)) = (&src.guard, &arm.guard) {
                        record(from, to);
                    }
                    let body = if rebound {
                        let Expr::Block(_, _, block) = &arm.body else { unreachable!() };
                        let Stmt::Expr(inner, _) = &block.stmts[1] else { unreachable!() };
                        inner
                    } else {
                        &arm.body
                    };
                    record(&src.body, body);
                }
                super::p3_ops::copy_types(&mut self.lets, original, copied);
                self.or_groups.insert(m2 as *const Expr as usize, groups);
                // (the region check follows the arms that were lowered)
                if self.rg_on() {
                    self.rg.alias.insert(m as *const Expr as usize, m2);
                }
                if self.bk.stmt_block == m as *const Expr as usize {
                    self.bk.stmt_block = m2 as *const Expr as usize;
                }
                return self.match_with_scrutinee(m2, expected, scrutinee);
            }
        }
        let mut pats: Vec<&Pat> = arms.iter().map(|a| &a.pat).collect();
        // (`match cap { V(s) => .. }` in a closure that holds `cap` by value: move it to a local first
        // (`let t = cap;` empties the closure's slot), then match the local; in place, both would drop `s`)
        if self.takes_capture(scrut, &pats) {
            let tk = format!("__exr_tk{}", self.temps.len());
            let blk = crate::parse::Block {
                stmts: vec![
                    crate::parse::Stmt::Let(Pat::Ident(false, false, tk.clone(), None), None, Some((**scrut).clone()), None, Default::default()),
                    crate::parse::Stmt::Expr(Expr::Match(Box::new(path_expr(&tk)), arms.clone()), false),
                ],
                spos: Default::default(),
            };
            let ne: &Expr = self.keep_expr(Expr::Block(None, false, blk));
            // (the move into the local is the rewrite's, not the program's: `match cap { None => .., Some(x) => cap =
            // Some(x) }` leaves cap whole on every path. The borrow checker does not look at this match)
            let on = std::mem::replace(&mut self.bk.on, false);
            let h = self.bk_take_hint();
            self.bk_give_hint(&h);
            let r = self.expr(ne, expected);
            self.bk.on = on;
            return r;
        }
        // (an unannotated `let`'s initializer: so is each arm's value (Bk::exp_hint), `let o = match c { 0 => Some(v),
        // _ => None };` moves v)
        let hint = self.bk_take_hint();
        let holed = borrowck::hint_holed(&hint);
        // (an arm before gave the type the arms' values are coerced to: one that is a `&mut` place is reborrowed to it,
        // and an annotation's holes are filled)
        let mut typed = false;
        // (`match [] { FOO => .. }`: an empty array scrutinee takes its type from a const pattern)
        let scrut_exp = match strip_paren(scrut) {
            Expr::Array(xs) if xs.is_empty() => pats.iter().find_map(|p| {
                let n = match p {
                    Pat::Path(pa) if pa.segs.len() == 1 => pa.segs[0].name.as_str(),
                    p => const_ident_pat(self.prog, p)?,
                };
                self.prog.const_index.get(n).map(|&ci| self.prog.consts[ci as usize].ty).filter(|t| matches!(t, Ty::Array(..)))
            }),
            // Unsuffixed numeric literals take their type from a pattern.
            e if lit_scrutinee(e) => pats.iter().find_map(|p| self.pat_ty(p).filter(|t| !self.prog.has_param(*t))),
            // (`match None { Some(3u8) => .. }`: the payload type comes from a `Some(..)` pattern; with none, `()`
            // (rustc's `!` fallback for `Some(v) => v` in a diverging context))
            // (`match get() { x if x.method() => .., &S => .. }` with `fn get<T>() -> T`: the type inference read the
            // arms' patterns and guards, which the call's own arguments do not give; a method's too, `match
            // js.try_decode() { Ok(d) => d, .. }` with `fn try_decode<T>(self) -> Result<Box<[T]>, &str>`)
            // (`let s: String = match "_".try_into() { Ok(a) => a, .. }`: the arm's binding gives the conversion's
            // target, the match's, through std's `From<&str>` (Infallible))
            Expr::MethodCall(r, m, g, a, _) if m == "try_into" && g.is_empty() && a.is_empty()
                && matches!(self.peek(r), Some(Ty::Ref(false, Ty::Str)))
                && let Some(t @ Ty::Struct(s)) = expected
                && self.prog.structs[self.prog.base_of(s) as usize].name == "String"
                && arms.iter().any(|arm| matches!((&arm.pat, strip_paren(&arm.body)), (Pat::TupleStruct(p, ps), Expr::Path(None, b))
                    if ident_of(p) == Some("Ok") && matches!(ps.as_slice(), [Pat::Ident(false, false, x, None)] if ident_of(b) == Some(x.as_str())))) =>
            {
                self.result_of(t, "Infallible")
            }
            // A unit variant has no fields to infer its type from. A
            // pattern of the same enum may spell out all its arguments.
            Expr::Path(None, path) if path.segs.iter().all(|s| s.args.is_empty())
                && pats.iter().any(|p| matches!(p, Pat::Path(pa) | Pat::TupleStruct(pa, _) | Pat::Struct(pa, ..)
                    if pa.segs.iter().any(|s| !s.args.is_empty())))
                && let Some((sid, _)) = self.prog.variant_by_p(&crate::program::PPath::of(path), self.self_sid)
                && !self.prog.structs[sid as usize].generics.is_empty() =>
            {
                pats.iter().find_map(|p| {
                    let (Pat::Path(pa) | Pat::TupleStruct(pa, _) | Pat::Struct(pa, ..)) = p else { return None };
                    let args = &pa.segs.iter().find(|s| !s.args.is_empty())?.args;
                    let (other, _) = self.prog.variant_by_p(&crate::program::PPath::of(pa), self.self_sid)?;
                    if self.prog.base_of(other) != self.prog.base_of(sid) { return None; }
                    let ts = self.turbofish_targs(sid, args).ok()?.into_iter().collect::<Option<Vec<_>>>()?;
                    self.prog.instantiate(self.prog.base_of(sid), ts).ok().map(Ty::Struct)
                }).or(self.bare_none_ty(scrut, &pats)?)
            }
            e @ (Expr::Call(..) | Expr::MethodCall(..) | Expr::Tuple(..)) => self.inferred_scrutinee_type(e),
            _ => self.bare_none_ty(scrut, &pats)?,
        };
        // (what the scrutinee holds flows into the match's value only where an arm binds from it: `match *k { A => &[1],
        // B => &[2] }` holds nothing of k (regex-syntax's ascii_class, whose `impl Iterator` result must capture no
        // lifetime of k). A bare name that is one of the enum's variants binds nothing)
        let (place, ssrcs) = if let Some(scrutinee) = scrutinee {
            scrutinee
        } else {
            self.bk_frame();
            let place = self.scrut_place(scrut, scrut_exp, &pats);
            let sources = self.bk_frame_end_quiet();
            // A guard binding is local to its arm. Missing names
            // take precedence over unresolved scrutinee parameters.
            if place.as_ref().is_err_and(|e| e.contains("type annotations needed"))
                && arms.iter().any(|arm| matches!(arm.guard, Some(Expr::Let(..))))
            {
                for arm in arms.iter().filter(|arm| arm.guard.is_none()) {
                    let Expr::Path(None, path) = strip_paren(&arm.body) else { continue };
                    let Some(n) = ident_of(path) else { continue };
                    if !super::borrowck::pat_binds(&arm.pat, n)
                        && self.lookup(n).is_none() && !self.prog.index.contains_key(n)
                        && !self.prog.const_index.contains_key(n) && !self.prog.variant_names.contains_key(n)
                        && arms.iter().any(|a| matches!(&a.guard, Some(Expr::Let(pat, _)) if super::borrowck::pat_binds(pat, n)))
                    {
                        return Err(self.at(path.pos, format!("cannot find value `{n}` in this scope (E0425)")));
                    }
                }
            }
            let Some(place) = place? else {
                return Ok((None, Ty::Never));
            };
            (place, sources)
        };
        if !ssrcs.is_empty() {
            let variants: Vec<String> = match self.strip_refs(place.ty()) {
                Ty::Struct(sid) => self.prog.structs[self.prog.base_of(sid) as usize].variants.iter().map(|v| v.name.clone()).collect(),
                _ => vec![],
            };
            fn binds(p: &Pat, vs: &[String]) -> bool {
                match p {
                    Pat::Ident(false, false, n, None) => !vs.iter().any(|v| v == n),
                    Pat::Ident(..) => true,
                    Pat::Tuple(ps) | Pat::TupleStruct(_, ps) | Pat::Slice(ps) | Pat::Or(ps, _) => ps.iter().any(|q| binds(q, vs)),
                    Pat::Struct(_, fs, _) => fs.iter().any(|(_, q)| binds(q, vs)),
                    Pat::Ref(_, q) => binds(q, vs),
                    _ => false,
                }
            }
            if pats.iter().any(|p| binds(p, &variants)) {
                for s in ssrcs {
                    self.bk.src(s);
                }
            }
        }
        let scrut_drop = self.bk.scrut_drop.take();
        // A same-named variant outside scope is a binding. The lint level controls
        // the diagnostic; permitting it leaves a catch-all even for an uppercase name.
        let adjusted = if self.user_code { self.variant_bindings(arms, place.ty())? } else { Vec::new() };
        for (i, pat) in &adjusted { pats[*i] = pat; }
        if self.user_code {
            if let Some(w) = self.non_exhaustive(arms, &pats, place.ty()) {
                // (no arms at all: rustc names the type, `match () {}`)
                if arms.is_empty() {
                    let t = self.prog.tn(place.ty()).replace('#', "");
                    return Err(self.at(expr_start(scrut), format!("non-exhaustive patterns: type `{t}` is non-empty (E0004)")));
                }
                // (reported after the body's type check, see non_exhaustive_match: the arms are still checked)
                if self.non_exhaustive_match.is_none() {
                    self.non_exhaustive_match = Some(self.at(expr_start(scrut), format!("non-exhaustive patterns: {w} not covered (E0004)")));
                }
            }
            if (!self.prog.range_gap_lints.is_empty() || !self.prog.range_overlap_lints.is_empty())
                && let Some((i, msg)) = self.range_endpoint_lint(arms, &pats, place.ty())
            {
                return Err(self.at(arms[i].pos, msg.into()));
            }
            if self.prog.deny_unreachable {
                if let Some(i) = self.unreachable_arm(arms, &pats, place.ty()) {
                    return Err(self.at(arms[i].pos, "unreachable pattern".into()));
                }
            }
        }
        let bk_ss = self.bk.scrut.clone();
        let bk_fields = self.bk.scrut_fields.clone();
        let bk_storage_loan = self.bk.scrut_storage_loan;
        let bk_error = self.bk_result_error_sources(scrut);
        let bk_sp = self.bk.scrut_place.clone();
        let rg_ss = self.rg.scrut.clone();
        let sflag = self.last_scrut;
        let merge = self.b.create_block();
        let mut result_ty: Option<Ty> = None;
        let mut param: Option<Value> = None;
        // (the `&str` / `&[T]` the type inference gave a match whose arms are of it and of a reference to its owner,
        // `Some(s) => s` with `s: &Arc<str>` beside `None => "none"`: what each arm is coerced to, the first one too)
        let arm_common = if expected.is_none() { self.branch_common(m) } else { None };
        // (the places a guard must not change, made at the first guard: see below)
        let mut guard_places: Option<Vec<(borrowck::BPlace, bool)>> = None;
        // 各 arm を上から順に試す (判定 → 束縛 → ガード → 本体)
        let mut after_guard = false;
        // (the variant every arm that goes on matched: Some(None) when they differ or one matches any. Only of an enum
        // in a local that is dropped)
        let mut on_vars: Option<Option<(u32, usize)>> = None;
        let track = matches!(strip_paren(scrut), Expr::Path(..))
            && matches!(place.ty(), Ty::Struct(sid) if self.prog.structs[sid as usize].is_enum)
            && self.moved_root(scrut).is_some();
        // (the scrutinee's flag, for a mark in known_var during each arm's body: an assignment to the scrutinee or a
        // `&mut` of it there (forget_variant) removes it, and that arm's variant is not known after it)
        let track_f = if track { self.moved_root(scrut).map(|r| r.2) } else { None };
        const MARK: (u32, usize) = (u32::MAX, usize::MAX);
        // (the arms one or-pattern's alternatives became: the names the first of each bound, and their types)
        let groups = self.or_groups.remove(&(m as *const Expr as usize)).unwrap_or_default();
        let mut group_tys: crate::fxhash::FxMap<u32, Vec<(String, Ty)>> = Default::default();
        // (what is known of the locals' variants: each arm starts from what held before the match (a match in an
        // earlier arm found its variant on that arm's path only); after it, what every arm that goes on knows)
        let kv0 = self.known_var.clone();
        let mut kv_out: Option<Vec<(StackSlot, u32, usize)>> = None;
        let concrete_pattern = pats.iter().any(|pat| pat_binds_any(pat)) && self.is_concrete_pattern_input(scrut);
        let value = if arms.iter().any(|a| pat_binds_any(&a.pat)) { self.bk_branches(m, expected) } else { None };
        for (ai, (arm, &pat)) in arms.iter().zip(&pats).enumerate() {
            self.known_var.clone_from(&kv0);
            let next = self.b.create_block();
            // (after a guard that failed, the next arm tests the scrutinee again: what the guard moved out of it is
            // used (E0382, at the match, as rustc reports it))
            if after_guard && self.bk_on() {
                if let Some((sp, at)) = &bk_sp {
                    let mut tested = vec![];
                    self.tested_places(pat, sp, place.ty(), &mut tested, 0);
                    for p in tested {
                        self.bk_acc_place(p, borrowck::Acc::Read, *at);
                    }
                    // (a binding of all of it by value (`x => x`) reads all of it, at the arm (a pattern has no
                    // position of its own))
                    if matches!(pat, Pat::Ident(false, _, _, None)) {
                        self.bk_acc_place(sp.clone(), borrowck::Acc::Read, arm.pos);
                    }
                }
            }
            after_guard = arm.guard.is_some();
            // (a pattern has no position of its own: an error in it is reported at the arm's body)
            self.pat_test(pat, place, next).map_err(|m| self.at(arm.pos, m))?;
            self.scopes.push(vec![]);
            let owned_start = self.owned.len();
            let ob = self.owned_binds;
            let pm = self.bk.pat_moves;
            let bk_l0 = self.bk.locals.len() as u32;
            self.bk.scrut = match &bk_error {
                Some(sources) if matches!(pat, Pat::TupleStruct(path, fields)
                    if path.segs.last().is_some_and(|seg| seg.name == "Err")
                        && fields.iter().all(|field| !borrowck::pat_binds_ref(field))) => sources.clone(),
                _ => bk_ss.clone(),
            };
            // A by-value arm takes the references held in the value. The storage
            // borrow needed by another arm's `ref` pattern ends with the temporary.
            if let Some(loan) = bk_storage_loan
                && !borrowck::pat_binds_ref(pat)
                && !(matches!(place.ty(), Ty::Ref(..)) && borrowck::pat_reborrows_fields(pat))
            {
                self.bk.scrut.retain(|source| *source != borrowck::Src::Loan(loan));
            }
            self.bk_peek_pattern(pat, scrut, place.ty());
            self.bk.scrut_fields.clone_from(&bk_fields);
            self.bk.scrut_place = bk_sp.clone();
            self.rg.scrut = rg_ss.clone();
            self.bk_bind_begin();
            self.bk.guard_arm = arm.guard.is_some();
            self.bk.arm_at = Some(arm.pos).filter(|p| p.line != 0);
            let pv0 = (self.pat_moved.len(), self.pat_vars.len());
            let r = self.pat_bind(pat, place, BindMode::Move);
            self.bk.arm_at = None;
            self.bk.guard_arm = false;
            self.bk_bind_end();
            r?;
            self.bk_bind_option_call_fields(pat, scrut);
            if let Ty::Struct(sid) = place.ty()
                && let Pat::TupleStruct(path, fields) = pat
                && path.segs.last().is_some_and(|segment| segment.name == "Err")
                && let [Pat::Ident(false, _, name, None)] = fields.as_slice()
                && self.std_struct_name(sid) == "Result"
                && let Some(payload) = self.generic_try_from_error(scrut)
                && let Some((_, location, _)) = self.scopes.last().and_then(|scope| scope.iter().find(|(bound, _, _)| bound == name))
            {
                self.gen_lets.push((*location, payload));
            } else if concrete_pattern {
                self.record_concrete_pattern(0);
            } else if !self.prog.ref_dispatch.is_empty() && let Pat::TupleStruct(path, fields) = pat {
                self.record_written_payloads(scrut, path, fields);
            }
            if let Some(&g) = groups.get(ai).filter(|&&g| g != u32::MAX) {
                self.or_group_types(g, pat, &mut group_tys)?;
            }
            let moved = (self.owned_binds > ob).then(|| self.pat_parts(place, pv0));
            // The scrutinee owns the bindings until the guard succeeds, including on early
            // return. Splitting the scrutinee may insert owners before these bindings.
            let binding_flags: Vec<_> = if arm.guard.is_some() && moved.is_some() {
                self.owned[owned_start..].iter().map(|owner| owner.flag).collect()
            } else {
                Vec::new()
            };
            for &flag in &binding_flags { self.clear_flag(flag); }
            if moved.is_none() && self.bk.pat_moves > pm {
                self.deref_move_check(scrut)?;
            }
            // (a guard must not change what the match tests: rustc's fake borrows (E0510). The places the patterns
            // test (`.0` of `(None, _)`; `match x { y if .. }` and `S { .. }` test nothing), and the deref prefixes of
            // the place bindings are bound from (`ptr` of `match *ptr { v if .. }`))
            if guard_places.is_none() && arm.guard.is_some() && self.bk_on() {
                if let Some((sp, _)) = &bk_sp {
                    let mut gs: Vec<(borrowck::BPlace, bool)> = vec![];
                    let mut tested = vec![];
                    for p in &pats {
                        self.tested_places(p, sp, place.ty(), &mut tested, 0);
                    }
                    gs.extend(tested.into_iter().map(|p| (p, true)));
                    let mut names = vec![];
                    for p in &pats {
                        crate::ast_closure::pat_idents(p, &mut names);
                    }
                    if names.iter().any(|n| n.starts_with(|c: char| c.is_lowercase() || c == '_')) {
                        for (i, x) in sp.proj.iter().enumerate() {
                            if matches!(x, borrowck::Proj::Deref(_) | borrowck::Proj::Shr) {
                                gs.push((borrowck::BPlace { local: sp.local, proj: sp.proj[..i].to_vec() }, false));
                            }
                        }
                    }
                    guard_places = Some(gs);
                }
            }
            let guard_place = match (&arm.guard, &guard_places) {
                (Some(_), Some(gs)) if self.bk_on() && !gs.is_empty() => Some(gs.clone()),
                _ => None,
            };
            if let Some(gp) = &guard_place {
                self.bk_ev(borrowck::Ev::Guard(Some(gp.clone())));
            }
            // (a guard sees the arm's bindings by shared reference: a closure in it that moves one out
            // (`|| { let bar = foo; }` with `ref mut foo`) is E0507, at the move)
            if let (Some(g), true) = (&arm.guard, self.bk_on()) {
                let mut names = vec![];
                crate::ast_closure::pat_idents(pat, &mut names);
                names.retain(|n| self.lookup(n).is_some_and(|(_, t)| !self.bk_ty(t).0 || matches!(t, Ty::Ref(true, _))));
                if !names.is_empty() {
                    let prog = self.prog;
                    let types: Vec<(String, Ty)> = names.iter().filter_map(|n| self.lookup(n).map(|(_, t)| (n.clone(), t))).collect();
                    // (a `ref mut` binding's `&mut` is moved by a `let` that binds it by value: not Copy here)
                    let by = |p: &Pat, n: &str| match types.iter().find(|x| x.0 == n) {
                        // (`let &mut n = foo;` matches the referent: it does not move the `&mut`)
                        Some((_, t @ Ty::Ref(true, _))) if matches!(p, Pat::Ref(..)) => borrowck::pat_moves(prog, p, *t, 0),
                        Some((_, Ty::Ref(true, _))) | None => crate::ast_closure::binds_by_value(p),
                        Some(x) => borrowck::pat_moves(prog, p, x.1, 0),
                    };
                    if let Some((n, at)) = guard_closure_move(g, &names, &by) {
                        return Err(self.at(at, format!("cannot move out of `{n}` in pattern guard (E0507)")));
                    }
                }
                // (a `ref mut` binding is a shared reference in the guard: assigning through it or borrowing it
                // mutably there, in a closure too, is E0594 / E0596)
                let mut rm = vec![];
                ref_mut_names(pat, &mut rm);
                if let Some((at, n, assign)) = guard_mut_use(g, &rm) {
                    let msg = if assign { format!("cannot assign to `*{n}`, as it is immutable for the pattern guard (E0594)") } else { format!("cannot borrow `*{n}` as mutable, as it is immutable for the pattern guard (E0596)") };
                    return Err(self.at(at, msg));
                }
            }
            // (the locals the arm's pattern bound, which the guard sees by shared reference: see bk_ev)
            // (pushed on those of the guards it is in: theirs are seen so in it too)
            let guard_saved = if arm.guard.is_some() && self.bk_on() {
                let hi = self.bk.locals.len() as u32;
                let n = self.bk.guard_binds.len();
                self.bk.guard_binds.push((bk_l0, hi));
                Some((n, hi, self.bk.loans.len()))
            } else {
                None
            };
            // A failed guard leaves before the normal pop_scope. Chain
            // cleanups so each failure drops only the values already made.
            let mut guard_exits = Vec::new();
            let mut guard_scopes = 0;
            if let Some(g) = &arm.guard {
                // (`P if let Q = e && c => ..`: each `let` of the guard tests and binds in the arm's scope, each other
                // condition must hold; a failure goes to the next arm)
                fn chain<'a>(e: &'a Expr, out: &mut Vec<&'a Expr>) {
                    match e {
                        Expr::Binary(op, l, r, _) if op == "&&" => {
                            chain(l, out);
                            chain(r, out);
                        }
                        Expr::Paren(x) if matches!(&**x, Expr::Let(..)) => out.push(x),
                        e => out.push(e),
                    }
                }
                let mut cs = vec![];
                chain(g, &mut cs);
                if !cs.iter().any(|c| matches!(c, Expr::Let(..))) {
                    cs = vec![g];
                }
                let mut failure = next;
                for (index, c) in cs.iter().enumerate() {
                    if let Expr::Let(lpat, lexpr) = c {
                        let temps = self.temps.len();
                        let Some(lplace) = self.let_scrutinee(lpat, lexpr)? else {
                            break;
                        };
                        let flag = self.last_scrut;
                        let miss = if self.temps.len() > temps {
                            let block = self.b.create_block();
                            guard_exits.push((block, failure, self.temps[temps..].to_vec()));
                            block
                        } else { failure };
                        self.pat_test(lpat, lplace, miss).map_err(|m| self.at(crate::parse::pat_pos(lpat), m))?;
                        // A later scrutinee may move an earlier binding, even
                        // when the new pattern shadows it. release_outer must
                        // only set aside the bindings of this clause.
                        self.scopes.push(vec![]);
                        guard_scopes += 1;
                        let owners = self.owned.len();
                        let bound = self.owned_binds;
                        let moved = (self.pat_moved.len(), self.pat_vars.len());
                        self.bk_bind_begin();
                        let r = self.pat_bind(lpat, lplace, BindMode::Move);
                        self.bk_bind_end();
                        r?;
                        let bindings = self.owned.len() - owners;
                        if self.owned_binds > bound {
                            self.rel_parts = self.pat_parts(lplace, moved);
                            let r = self.release_outer(lexpr, flag);
                            self.rel_parts = None;
                            r?;
                        }
                        // The binding can borrow the scrutinee. Keep it until
                        // after the binding drops, interleaved for each let.
                        let first = self.owned.len() - bindings;
                        let depth = self.scopes.len() - 1;
                        self.owned.extend(self.temps.drain(temps..).map(|mut o| { o.depth = depth; o }));
                        self.owned[first..].rotate_left(bindings);
                        if index + 1 < cs.len() && first < self.owned.len() {
                            let block = self.b.create_block();
                            guard_exits.push((block, failure, self.owned[first..].to_vec()));
                            failure = block;
                        }
                        continue;
                    }
                    if let Some(c) = self.guard_condition(c)? {
                        self.require(c, failure);
                    }
                }
            }
            if let Some((n, hi, first_loan)) = guard_saved {
                self.bk.guard_binds.truncate(n);
                for id in bk_l0..hi {
                    let binding = &self.bk.locals[id as usize];
                    if !binding.copy && !matches!(binding.ty, Ty::Ref(..))
                        && self.bk.loans[first_loan..].iter().any(|loan| loan.place.local == id)
                    {
                        self.bk_ev(borrowck::Ev::GuardMove(id, arm.pos));
                    }
                }
                if let Some((sp, m)) = self.bk.guard_err.take() {
                    return Err(self.at(sp, m));
                }
            }
            if guard_place.is_some() {
                self.bk_ev(borrowck::Ev::Guard(None));
            }
            if let Some(parts) = moved {
                self.rel_parts = parts;
                let result = self.release_outer(scrut, sflag);
                self.rel_parts = None;
                result?;
                if !binding_flags.is_empty() {
                    let one = self.b.ins().iconst(types::I8, 1);
                    for flag in binding_flags { self.b.ins().stack_store(one, flag, 0); }
                }
            }
            // A moved scrutinee or a variant with no borrowed fields holds no loans through its drop.
            if let Some(id) = scrut_drop
                && (self.takes_whole(pat) || self.variant_drop_holds_no_loans(pat, place.ty()))
            {
                self.bk_ev(borrowck::Ev::Def(id, vec![]));
            }
            let t0 = self.temps.len();
            if let Some(f) = track_f {
                self.known_var.push((f, MARK.0, MARK.1));
            }
            self.bk_frame();
            if !(holed && typed) {
                self.bk_give_hint_to(&hint, !typed);
            }
            let stmt_block = self.bk.stmt_block;
            // (a `match` in a later arm of a reference type is coerced to it, which uses the value, as in rustc)
            let coerced = typed && matches!(result_ty, Some(Ty::Ref(..))) && matches!(strip_paren(&arm.body), Expr::Match(..) | Expr::If(..));
            if stmt_block == m as *const Expr as usize && !coerced {
                self.bk_discard(&arm.body);
            }
            let arm_temps = self.bk.stmt_temps.len();
            let body = self.expr(&arm.body, result_ty.or(expected).or(arm_common));
            self.bk.stmt_block = stmt_block;
            let sources = self.bk_frame_end_quiet();
            let (v, t) = body?;
            typed = typed || !borrowck::gives_no_type(&arm.body, t);
            if t != Ty::Never {
                for source in sources {
                    self.bk.src(source);
                }
            }
            let kept = track_f.and_then(|f| self.known_var.iter().position(|k| *k == (f, MARK.0, MARK.1)));
            if let Some(i) = kept {
                self.known_var.remove(i);
            }
            if t != Ty::Never {
                kv_out = Some(match kv_out.take() {
                    None => self.known_var.clone(),
                    Some(prev) => prev.into_iter().filter(|k| self.known_var.contains(k)).collect(),
                });
            }
            if track && t != Ty::Never {
                let var = kept.and_then(|_| self.pat_variant(pat, place.ty()));
                on_vars = match on_vars {
                    Some(Some(x)) if var != Some(x) => Some(None),
                    Some(x) => Some(x),
                    None => Some(var),
                };
            }
            // (the fn's tail: what an arm returns by naming one of its bindings is returned here, while the binding is
            // in scope (`S(&mut ref mut r) => r`: E0713 through a `Drop` value); after the match, the return of the
            // match no longer finds it)
            if self.bk.tail == m as *const Expr as usize && self.bk_on() && (self.bk.ret_no_capture || self.bk_ty(self.ret).1) {
                self.bk_ret(&arm.body);
            }
            self.rg_keep(&arm.body);
            if t != Ty::Never {
                self.bk_branch_value(value, &arm.body);
            }
            self.drop_tail_temps(t0, (v, t));
            // An arm returning an owned value drops its intermediate
            // temporaries (e.g. a lock guard) before its pattern bindings.
            if self.bk_on() && t != Ty::Never && !self.bk_ty(t).1 {
                self.bk_temps_end(arm_temps);
            }
            for _ in 0..guard_scopes { self.pop_scope(); }
            self.pop_scope();
            // (an arm whose type is not that of the arms before it: at its body's tail, as rustc points; an empty
            // block's, `None => {}`, at the arm)
            let at = Some(branch_pos(&arm.body)).filter(|p| p.line != 0).unwrap_or(arm.pos);
            // A closed projection in the first arm may already contradict the
            // declared return type. Do not use it to infer the remaining arms.
            if result_ty.is_none() && self.projections_rigid && self.prog.any_placeholder()
                && let Some(want) = expected && want == self.ret && self.rigid_associated_mismatch(t, want, 0)
            {
                self.same(at, t, want)?;
            }
            // A diverging tail in a block with a unit expectation
            // coerces to unit before the arm types are joined.
            if t == Ty::Never && expected == Some(Ty::Unit)
                && result_ty.is_some_and(|ty| ty != Ty::Unit) && matches!(&arm.body, Expr::Block(_, _, block)
                    if matches!(block.stmts.last(), Some(Stmt::Expr(Expr::Call(..) | Expr::MethodCall(..), false))))
            {
                return Err(self.at(at, "`match` arms have incompatible types (E0308)".to_owned()));
            }
            let (v, t) = self.coerce_first_branch(v, t, result_ty, expected);
            self.finish_arm(v, t, merge, &mut result_ty, &mut param, at)?;
            for (block, target, values) in guard_exits {
                self.b.switch_to_block(block);
                for owner in values.into_iter().rev() { self.emit_owned_drop(owner); }
                self.b.ins().jump(target, &[]);
            }
            self.b.switch_to_block(next);
        }
        // どの arm にも合わない (rustc が網羅性を保証するので到達しない)
        self.b.ins().trap(TrapCode::unwrap_user(2));
        self.b.switch_to_block(merge);
        self.bk_use_branches(value, borrowck::pos(m));
        self.known_var = kv_out.unwrap_or(kv0);
        if let Some(Some((sid, vi))) = on_vars {
            if let Some((_, _, f)) = self.moved_root(scrut) {
                self.known_var.retain(|k| k.0 != f);
                self.known_var.push((f, sid, vi));
            }
        }
        Ok(match result_ty {
            None => (None, Ty::Never),
            Some(t) => (param, t),
        })
    }

    pub(crate) fn is_concrete_pattern_input(&self, scrutinee: &Expr) -> bool {
        // An explicit borrow is concrete only if its referent has a known type.
        let mut source = strip_paren(scrutinee);
        while let Expr::Ref(_, referent) = source {
            source = strip_paren(referent);
        }
        self.gen_ty(source, 0).is_some_and(|ty| !self.prog.has_param(ty))
            // Signature tracking skips monomorphic bodies. Their named
            // parameters still have a declared type, independent of any
            // opaque type that happens to use the same representation.
            || !self.prog.opaque.is_empty() && !self.prog.ref_dispatch.is_empty()
                && self.prog.sigs[self.root as usize].generics.is_empty()
                && self.is_fn_param(source)
    }

    /// The payloads an arm binds by value, as the generic body writes them: `decoder` of `match self.inner {
    /// Inner::Bmp(mut decoder) => .. }` with `inner: Inner<R>` and `Bmp(BmpDecoder<R>)`
    #[cold]
    fn record_written_payloads(&mut self, scrutinee: &Expr, path: &Path, patterns: &[Pat]) {
        let Some(written @ Ty::Struct(sid)) = self.gen_ty(scrutinee, 0).filter(|&ty| self.prog.has_param(ty)) else { return };
        let Some((owner, variant)) = self.variant_on(path, written) else { return };
        let base = self.prog.base_of(sid);
        if self.prog.base_of(owner) != base {
            return;
        }
        let Some(variant) = self.prog.structs[base as usize].variants.get(variant) else { return };
        if variant.fields.len() != patterns.len() || patterns.iter().any(|pattern| matches!(pattern, Pat::Rest)) {
            return;
        }
        let args = &self.prog.structs[sid as usize].args;
        let bound: Vec<(Loc, Ty)> = patterns.iter().zip(&variant.fields).filter_map(|(pattern, field)| {
            let Pat::Ident(false, _, name, None) = pattern else { return None };
            let (_, location, _) = self.scopes.last()?.iter().find(|(bound, ..)| bound == name)?;
            Some((*location, self.prog.subst(field.1, args)))
        }).collect();
        self.gen_lets.extend(bound);
    }

    pub(crate) fn record_concrete_pattern(&mut self, start: usize) {
        self.gen_lets.extend(self.scopes.last().into_iter().flatten()
            .skip(start)
            .map(|(_, loc, ty)| (*loc, *ty)));
    }

    /// An irrefutable pattern of fixed length selects an array. A leading
    /// reference in the pattern or annotation constrains the conversion too.
    pub(super) fn slice_conversion_target(&self, pat: &Pat, value: &Expr, ann: Option<&crate::parse::Ty>) -> Option<Ty> {
        use crate::parse::Ty as PTy;
        let (pat, by_ref) = match pat {
            Pat::Ref(m, inner) => (&**inner, Some(*m)),
            other => (other, None),
        };
        let Pat::Slice(parts) = pat else { return None };
        if parts.iter().any(|p| matches!(p, Pat::Rest | Pat::Ident(_, _, _, Some(_)))) { return None; }
        let Expr::MethodCall(receiver, name, types, args, _) = strip_paren(value) else { return None };
        if name != "into" || !types.is_empty() || !args.is_empty() || self.prog.user_traits.contains("Into") { return None; }
        let source @ Ty::Struct(sid) = self.peek(receiver)? else { return None };
        if self.prog.has_deref(sid) || self.prog.self_method(sid, name).is_some_and(|id| self.prog.sigs[id as usize].impl_trait.is_none()) {
            return None;
        }
        let by_ref = match ann {
            Some(PTy::Ref(_, m, _)) => Some(*m),
            Some(PTy::Array(..)) | None => by_ref,
            _ => return None,
        };
        let targets = |tr: &str| self.prog.impl_targs.get(tr).into_iter().flatten();
        let mut result = None;
        for target in targets("Into").filter_map(|(src, dst, _)| (*src == source).then(|| dst.first().copied()).flatten())
            .chain(targets("From").filter_map(|(dst, src, _)| (src.as_slice() == [source]).then_some(*dst)))
        {
            let inner = match (target, by_ref) {
                (Ty::Ref(m, inner), Some(r)) if m == r => *inner,
                (t, None) => t,
                _ => continue,
            };
            if matches!(inner, Ty::Array(_, n) if n as usize == parts.len()) && !self.prog.has_param(target) {
                if result.is_some_and(|t| t != target) { return None; }
                result = Some(target);
            }
        }
        result
    }

    /// A refutable slice pattern can match either a slice or an array.
    /// Its length does not select a conversion target for `Into::into`.
    pub(super) fn check_slice_conversion(&self, pat: &Pat, value: &Expr) -> R<()> {
        if !self.user_code { return Ok(()); }
        let Pat::Slice(parts) = (match pat { Pat::Ref(_, inner) => &**inner, other => other }) else { return Ok(()) };
        if !parts.iter().all(|p| matches!(p, Pat::Wild | Pat::Ident(false, _, _, None))) { return Ok(()); }
        let Expr::MethodCall(receiver, name, types, args, span) = strip_paren(value) else { return Ok(()) };
        if name == "into" && types.is_empty() && args.is_empty()
            && !self.prog.user_traits.contains("Into") && self.prog.user_trait_methods(name).is_empty()
            && let Some(source @ Ty::Struct(sid)) = self.peek(receiver)
            && self.prog.self_method(sid, name).is_none_or(|id| self.prog.sigs[id as usize].impl_trait.as_deref() == Some("Into")) && !self.prog.has_deref(sid)
            && self.prog.impl_targs.get("Into").into_iter().flatten().any(|(input, targets, _)|
                *input == source && matches!(targets.as_slice(), [Ty::Array(..) | Ty::Ref(_, Ty::Array(..) | Ty::Slice(_))]))
        {
            return Err(self.at(span.at, "type annotations needed for the target of `into` (E0283)".into()));
        }
        Ok(())
    }

    pub(crate) fn if_let(&mut self, i: &Expr, l: &Expr, expected: Option<Ty>) -> R<V> {
        let Expr::If(_, then_branch, else_branch) = i else {
            return err(SP, "internal: if_let on a non-if expression");
        };
        let Expr::Let(lpat, lexpr) = l else {
            return err(SP, "internal: if_let without `let`");
        };
        self.check_slice_conversion(lpat, lexpr)?;
        // (an or-pattern whose alternatives move out of a local's place, `if let (E::A(x, _), _, 0) | (_, x, 1) = p`:
        // the `match` of it, whose arms take each alternative apart (match_), so that only the alternative that matched
        // moves out and names its variant)
        let place_scrut = matches!(strip_paren(lexpr), Expr::Path(..) | Expr::Field(..));
        if place_scrut && has_or(lpat) && binds_by_value(lpat) && !binds_by_ref(lpat) && self.peek(lexpr).is_some_and(|t| !matches!(t, Ty::Ref(..)) && self.needs_drop(t)) {
            let arms = vec![
                crate::parse::Arm { pat: (**lpat).clone(), pos: Default::default(), guard: None, body: Expr::Block(None, false, then_branch.clone()) },
                crate::parse::Arm { pat: Pat::Wild, pos: Default::default(), guard: None, body: else_branch.as_deref().cloned().unwrap_or(Expr::Tuple(vec![])) },
            ];
            let m = self.keep_expr(Expr::Match(lexpr.clone(), arms));
            let h = self.bk_take_hint();
            self.bk_give_hint(&h);
            if self.bk.stmt_block == i as *const Expr as usize {
                self.bk.stmt_block = m as *const Expr as usize;
            }
            return self.expr(m, expected);
        }
        // (an unannotated `let`'s initializer: so is each branch's value (Bk::exp_hint), as for if_)
        let hint = self.bk_take_hint();
        let t0 = self.temps.len();
        let Some(place) = self.let_scrutinee(lpat, lexpr)? else {
            return Ok((None, Ty::Never));
        };
        let sflag = self.last_scrut;
        let else_blk = self.b.create_block();
        let merge = self.b.create_block();
        let mut result_ty: Option<Ty> = None;
        let mut param: Option<Value> = None;
        // (the `&str` / `&[T]` both branches are coerced to, as for a match's arms)
        let expected = expected.or_else(|| else_branch.as_ref().and_then(|_| self.branch_common(i)));
        let kv0 = self.known_var.clone();
        let value = if else_branch.is_some() && pat_binds_any(lpat) { self.bk_branches(i, expected) } else { None };
        self.pat_test(lpat, place, else_blk)?;
        let concrete_pattern = pat_binds_any(lpat) && self.is_concrete_pattern_input(lexpr);
        self.scopes.push(vec![]);
        let ob = self.owned_binds;
        let pm = self.bk.pat_moves;
        self.bk_bind_begin();
        let pv0 = (self.pat_moved.len(), self.pat_vars.len());
        let next_item = self.next_item(lpat, lexpr);
        self.bk.tuple_first_receiver = self.bk.tuple_call_receiver.take()
            .filter(|(at, ..)| *at == strip_paren(lexpr) as *const Expr as usize
                && matches!(&**lpat, Pat::TupleStruct(p, fields)
                    if p.segs.last().is_some_and(|s| s.name == "Some") && matches!(fields.as_slice(), [Pat::Tuple(_)])))
            .map(|(_, loan, fields)| (loan, fields));
        let r = self.pat_bind(lpat, place, BindMode::Move);
        self.bk.tuple_first_receiver = None;
        self.bk_bind_end();
        r?;
        self.bk_bind_option_call_fields(lpat, lexpr);
        if concrete_pattern {
            self.record_concrete_pattern(0);
        } else if let Pat::TupleStruct(path, fields) = &**lpat
            && path.segs.last().is_some_and(|segment| segment.name == "Some")
            && let [Pat::Ident(by_ref, mutable, name, None)] = fields.as_slice()
            && let Some(Ty::Struct(option)) = self.gen_ty(lexpr, 0)
            && self.std_struct_name(option) == "Option"
            && let [payload] = self.prog.structs[option as usize].args.as_slice()
            && self.prog.has_param(*payload)
            && let Some((_, location, _)) = self.scopes.last().and_then(|scope| scope.iter().find(|(bound, _, _)| bound == name))
        {
            let ty = if *by_ref { Ty::Ref(*mutable, intern(*payload)) } else { *payload };
            self.gen_lets.push((*location, ty));
        } else {
            self.bind_next_item(lpat, next_item);
        }
        if self.owned_binds > ob {
            self.rel_parts = self.pat_parts(place, pv0);
            let r = self.release_outer(lexpr, sflag);
            self.rel_parts = None;
            r?;
        } else if self.bk.pat_moves > pm {
            self.deref_move_check(lexpr)?;
        }
        let t1 = self.temps.len();
        self.bk.block_hint = hint;
        let stmt_block = self.bk.stmt_block;
        let discarded = stmt_block == i as *const Expr as usize;
        if discarded {
            self.bk.stmt_block = then_branch as *const crate::parse::Block as usize;
        }
        let (tv, tt) = self.block(then_branch, expected)?;
        self.bk.stmt_block = stmt_block;
        if tt != Ty::Never {
            self.bk_branch_block_value(value, then_branch);
        }
        // (the pattern's bindings first: one may borrow from a temporary, a guard of a cell the temporary owns)
        self.pop_scope();
        // (Rust 2024: the scrutinee's temporaries are dropped at the end of the `if let`, on this path after the then
        // block: `(if let Some(_) = c.borrow().first() { 1 } else { 0 }, c.borrow_mut().len())` does not panic. Not
        // when the result may borrow from them, which rustc rejects (E0716) and zustc does not see yet; never the
        // result itself)
        if tt != Ty::Never && !self.bk_ty(tt).1 {
            let n = self.temps.len();
            let ts: Vec<Owned> = self.temps[t0.min(n)..t1.min(n)].iter().filter(|o| tv.is_none_or(|v| o.loc != Loc::Ptr(v))).copied().collect();
            for o in ts.into_iter().rev() {
                self.emit_owned_drop(o);
            }
        }
        let (tv, tt) = self.coerce_first_branch(tv, tt, result_ty, expected);
        self.finish_arm(tv, tt, merge, &mut result_ty, &mut param, SP)?;
        let kv_then = self.branch_facts(kv0.clone(), tt);
        self.b.switch_to_block(else_blk);
        // (the scrutinee's temporaries are dropped before the else block (Rust 2024): `if let Some(x) =
        // c.borrow().first() { .. } else { c.borrow_mut().push(1) }` does not panic. Their drop flags are cleared,
        // so the end of the statement drops them only on the other path)
        if else_branch.is_some() {
            self.drop_for_exit(usize::MAX, t0);
        }
        let (ev, et) = match else_branch {
            Some(e) => {
                if !(borrowck::hint_holed(&hint) && !borrowck::block_gives_no_type(then_branch, tt)) {
                    self.bk_give_hint(&hint);
                }
                if discarded {
                    self.bk_discard(e);
                }
                let r = self.expr(e, result_ty.or(expected));
                self.bk.stmt_block = stmt_block;
                r?
            }
            None => (None, Ty::Unit),
        };
        let at = else_branch.as_deref().map_or(SP, branch_pos);
        self.finish_arm(ev, et, merge, &mut result_ty, &mut param, at)?;
        self.merge_facts(kv_then, et);
        self.b.switch_to_block(merge);
        self.bk_use_branches(value, borrowck::pos(i));
        Ok(match result_ty {
            None => (None, Ty::Never),
            Some(t) => (param, t),
        })
    }

    pub(crate) fn while_let(&mut self, w: &Expr) -> R<V> {
        let Expr::While(label, cond, body) = w else {
            unreachable!()
        };
        self.pending_label = label_name(label);
        let Expr::Let(pat, e) = &**cond else {
            unreachable!()
        };
        self.presplit_loop(Some(e), body);
        self.while_let_parts(pat, e, body, "while", None, None)
    }

    /// `while let pat = e { body }` (for ループのイテレータ版からも使う)
    /// (kind: the loop the source wrote, `while` or `for`, for E0571)
    /// Record the written type of a loop's item (gen_iter_item's) for the binding of the pattern p that takes it, `a` of
    /// `for a in i` or of `for (k, a) in i.enumerate()`, in the innermost scope
    pub(crate) fn bind_written_item(&mut self, p: &Pat, written_item: Option<(Ty, bool)>) {
        // (the innermost binding of the name: a pattern may shadow one of the same scope)
        let Some((item, enumerated)) = written_item else { return };
        let Some(Pat::Ident(false, _, name, None)) = (match (p, enumerated) {
            (Pat::Tuple(parts), true) if parts.len() == 2 => Some(&parts[1]),
            (p, false) => Some(p),
            _ => None,
        }) else { return };
        if let Some(&(_, location, _)) = self.scopes.last().and_then(|scope| scope.iter().rev().find(|(bound, _, _)| bound == name)) {
            self.gen_lets.push((location, item));
        }
    }

    /// The item that the payload of `Some(a)` matched against `i.next()` takes (`if let`, `while let`, `let .. else`),
    /// found before the pattern binds its names, which may shadow the iterator's (`while let Some(i) = i.next()`)
    pub(crate) fn next_item(&self, p: &Pat, e: &Expr) -> Option<(Ty, bool)> {
        if let Pat::TupleStruct(path, items) = p
            && path.segs.last().is_some_and(|segment| segment.name == "Some")
            && items.len() == 1
            && let Some(iterator) = self.item_call(e)
            && let Some(item @ (_, false)) = self.gen_iter_item(iterator, 0)
        {
            return Some(item);
        }
        None
    }

    /// Record next_item's item for the payload's binding, after the pattern bound it
    pub(crate) fn bind_next_item(&mut self, p: &Pat, item: Option<(Ty, bool)>) {
        if let Pat::TupleStruct(_, items) = p
            && let [inner] = items.as_slice()
        {
            self.bind_written_item(inner, item);
        }
    }

    pub(crate) fn while_let_parts(
        &mut self, pat: &Pat, e: &Expr, body: &PBlock, kind: &'static str, fields: Option<Vec<Vec<borrowck::Src>>>,
        written_item: Option<(Ty, bool)>,
    ) -> R<V> {
        let header = self.b.create_block();
        let exit = self.b.create_block();
        self.b.ins().jump(header, &[]);
        self.b.switch_to_block(header);
        if kind == "for" {
            self.bk_for_head();
        }
        // 毎回 match 対象を評価し直す (一時値は 1 回ごとに drop する)
        let t0 = self.temps.len();
        let bk_t0 = self.bk.stmt_temps.len();
        let Some(place) = self.let_scrutinee(pat, e)? else {
            return Ok((None, Ty::Never));
        };
        // An iterator loop is lowered to `while let Some(item) = next()`, but the item pattern must be irrefutable.
        if kind == "for"
            && self.user_code
            && let Pat::TupleStruct(_, items) = pat
            && let [item] = items.as_slice()
            && !super::plainly_irrefutable(item)
            && let Some((sid, variant)) = self.pat_variant(pat, place.ty())
            && let [(_, ty, _)] = self.prog.structs[sid as usize].variants[variant].fields.as_slice()
        {
            self.for_pat_check(item, *ty)?;
        }
        let sflag = self.last_scrut;
        self.pat_test(pat, place, exit)?;
        self.scopes.push(vec![]);
        let ob = self.owned_binds;
        let pm = self.bk.pat_moves;
        self.bk_bind_begin();
        if fields.is_some() {
            self.bk.bind_fields = fields;
        }
        let pv0 = (self.pat_moved.len(), self.pat_vars.len());
        // (the item as the generic body writes it, `I::Item` of `for a in i` (the loop's written_item) or of `while let
        // Some(a) = i.next()` with `i: I` and `I: Iterator`: its bounds choose `a.clone()`, gen_ty)
        let written_item = written_item.or_else(|| self.next_item(pat, e));
        let r = self.pat_bind(pat, place, BindMode::Move);
        self.bk_bind_end();
        r?;
        if written_item.is_some()
            && let Pat::TupleStruct(path, items) = pat
            && path.segs.last().is_some_and(|segment| segment.name == "Some")
            && let [inner] = items.as_slice()
        {
            self.bind_written_item(inner, written_item);
        }
        if self.owned_binds > ob {
            self.rel_parts = self.pat_parts(place, pv0);
            let r = self.release_outer(e, sflag);
            self.rel_parts = None;
            r?;
        } else if self.bk.pat_moves > pm {
            self.deref_move_check(e)?;
        }
        self.loops.push(Loop {
            cont: header,
            brk: exit,
            breaks: 0,
            label: self.pending_label.take(),
            val: None,
            is_block: false,
            depth: self.scopes.len() - 1,
            temps: t0,
            borrow_temps: bk_t0,
            no_value: Some(kind),
            exp: None,
        });
        let (_, bt) = self.block(body, Some(Ty::Unit))?;
        self.loops.pop();
        self.pop_scope();
        // (the scrutinee's temporaries and the body's go away at the end of each iteration; on the way out, those of
        // the last test stay the statement's)
        let last: Vec<u32> = self.bk.stmt_temps.get(bk_t0..).map(|t| t.to_vec()).unwrap_or_default();
        if bt != Ty::Never {
            // (a body with a value: at its tail, as rustc points)
            self.same(block_end_pos(body), bt, Ty::Unit)?;
            self.drop_for_exit(usize::MAX, t0);
            self.bk_iteration_end(bk_t0);
            self.b.ins().jump(header, &[]);
        } else {
            self.b.ins().trap(TrapCode::unwrap_user(1));
        }
        self.bk.stmt_temps.truncate(bk_t0);
        self.bk.stmt_temps.extend(last);
        self.b.switch_to_block(exit);
        // (the loop is a terminating scope: those of the last test go away with it, before the locals of a block
        // whose tail it is)
        self.bk_temps_end(bk_t0);
        self.drop_temps(t0);
        Ok((None, Ty::Unit))
    }

    /// Whether a path pattern names a constant.
    fn path_const_pat(&self, p: &Path) -> bool {
        let n = p.segs.len();
        if n < 2 {
            return false;
        }
        // (a longer path is a type's const through its modules, `m::D::C`, or a primitive's through std's, `std::u16::MAX`:
        // one through modules to a plain const has been resolved before, and is here only when a module is missing,
        // `crate::missing::nested::KEY`, rustc's E0433)
        if n > 2 && !p.segs[n - 2].name.starts_with(|c: char| c.is_ascii_uppercase()) && !(n == 3 && matches!(p.segs[0].name.as_str(), "std" | "core")) {
            return false;
        }
        let e = Expr::Path(None, p.clone());
        if let Some(ci) = self.const_of(&e) {
            return self.prog.consts[ci as usize].stat.is_none();
        }
        // (a primitive's: `u8::MAX`, `char::MAX`, `f32::MAX` (`f64::NAN` too, which nan_pattern rejects as rustc does),
        // also through std's deprecated modules, `std::u16::MAX`)
        let segs = match p.segs.as_slice() {
            [root, rest @ ..] if rest.len() == 2 && matches!(root.name.as_str(), "std" | "core") => rest,
            segs => segs,
        };
        let [ty, item] = segs else { return false };
        if !ty.args.is_empty() || !item.args.is_empty() {
            return false;
        }
        match Ty::prim(&ty.name) {
            Some(t) if t.is_float() => Self::float_inherent_const(t, &item.name).is_some(),
            Some(t) if t.is_int() || t == Ty::Char => (t != Ty::Char || item.name != "BITS") && crate::program::prim_assoc_const(t, &item.name).is_some(),
            _ => false,
        }
    }

    /// Whether a path pattern `T::C` names an associated const through a type parameter (`Self` of a trait's default
    /// body too), which depends on the parameter.
    fn generic_const_pat(&self, p: &Path) -> bool {
        self.generic_path_pat(p).is_some()
    }

    /// A path pattern whose first segment is a type parameter the fn declares (or its base fn, for an instance; `Self`
    /// is one of a trait's default methods), `A::X`: a const of the parameter's traits (the program's, or a const of
    /// that name anywhere) is a const rustc cannot evaluate to a pattern (E0158); one of the traits' methods is no
    /// pattern (E0533); a name none of the traits has as a fn or const (all of them the program's, so all their items
    /// are known; an associated type is no value either) is E0599 at the name. Its place and rustc's words
    pub(super) fn generic_path_pat(&self, p: &Path) -> Option<(crate::parse::Pos, String)> {
        let [ty, item] = p.segs.as_slice() else { return None };
        if !ty.args.is_empty() || !item.args.is_empty() || item.fn_args.is_some() || self.lookup(&ty.name).is_some() {
            return None;
        }
        let traits = self.param_bound_traits(&ty.name)?;
        let e0158 = || Some((p.pos, "constant pattern cannot depend on generic parameters (E0158)".to_string()));
        if self.prog.const_by_last.contains_key(&item.name) || traits.iter().any(|t| self.prog.trait_const_types.contains_key(&format!("{t}::{}", item.name))) {
            return e0158();
        }
        if !traits.iter().all(|t| self.prog.user_traits.contains(t)) {
            return None;
        }
        let method = |t: &String| self.prog.traits.get(t).is_some_and(|ds| ds.iter().any(|&d| self.prog.names[d as usize].rsplit("::").next() == Some(item.name.as_str())));
        if traits.iter().any(method) {
            return Some((p.pos, format!("expected unit struct, unit variant or constant, found associated function `{}::{}` (E0533)", ty.name, item.name)));
        }
        let at = crate::parse::Pos { line: p.pos.line, col: p.pos.col + ty.name.len() as u32 + 2 };
        Some((at, format!("no associated function or constant named `{}` found for type parameter `{}` in the current scope (E0599)", item.name, ty.name)))
    }

    /// The traits a type parameter the fn declares (or its base fn, for an instance; `Self` of a trait's default
    /// method) is bound by, with their supertraits: not `?Sized` nor a lifetime, each named by its path's head
    pub(crate) fn param_bound_traits(&self, name: &str) -> Option<Vec<String>> {
        let declared = |id: u32| self.prog.sigs.get(id as usize).and_then(|sig| sig.generics.iter().find(|(n, _)| n == name).map(|(_, bounds)| bounds));
        let bounds = declared(self.root).or_else(|| declared(self.rg.base))?;
        let head = |b: &str| b.split('<').next().unwrap_or(b).trim().to_string();
        let mut traits: Vec<String> = bounds.iter().filter(|b| !b.starts_with('?') && !b.starts_with('\'')).map(|b| head(b)).collect();
        let mut i = 0;
        while i < traits.len() && traits.len() < 32 {
            for s in self.prog.trait_supers.get(&traits[i]).into_iter().flatten() {
                let s = head(s);
                if !traits.contains(&s) {
                    traits.push(s);
                }
            }
            i += 1;
        }
        Some(traits)
    }

    /// A qualified path pattern of a type parameter's const, `<A as Foo>::X` with `A: Foo` (Foo itself declaring
    /// `X`, as rustc's resolution of a qualified path looks only there) or `<A>::X` (read as the path `A::X`): E0158,
    /// at the `<`
    fn generic_qpath_pat(&self, e: &Expr) -> Option<crate::parse::Pos> {
        let before = |at: crate::parse::Pos| (at.col > 1).then_some(crate::parse::Pos { line: at.line, col: at.col - 1 });
        let Expr::Path(Some(q), path) = e else {
            let Expr::Path(None, path) = e else { return None };
            let (at, msg) = self.generic_path_pat(path)?;
            return if msg.ends_with("(E0158)") { before(at) } else { None };
        };
        let crate::parse::Ty::Path(None, qp) = &**q else { return None };
        let ([ty], Some((item, tr))) = (qp.segs.as_slice(), path.segs.split_last()) else { return None };
        if !ty.args.is_empty() && self.prog.const_by_last.contains_key(&item.name)
            && ty.args.iter().any(|a| {
                let name = match a {
                    crate::parse::GArg::Ty(crate::parse::Ty::Path(None, p)) => ident_of(p),
                    crate::parse::GArg::Const(Expr::Path(None, p)) => ident_of(p),
                    _ => None,
                };
                name.is_some_and(|n| self.param_bound_traits(n).is_some())
            })
            && !self.qself_const_evaluates(q, tr, &item.name)
        {
            return before(qp.pos);
        }
        if qp.global || !ty.args.is_empty() || !item.args.is_empty() || item.fn_args.is_some() {
            return None;
        }
        let traits = self.param_bound_traits(&ty.name)?;
        let found = match tr {
            [] => self.prog.const_by_last.contains_key(&item.name) || traits.iter().any(|t| self.prog.trait_const_types.contains_key(&format!("{t}::{}", item.name))),
            [.., t] => traits.contains(&t.name) && self.prog.trait_const_types.contains_key(&format!("{}::{}", t.name, item.name)),
        };
        if found { before(qp.pos) } else { None }
    }

    /// Whether `<S<P> as Tr>::C`, P a type parameter of the fn, is a const rustc evaluates to a pattern all the same:
    /// the impl of Tr it takes is one whatever P is, an impl for every instance of S (`impl<P> Tr for S<P>`) or, with
    /// none of S's, a blanket impl (der's `impl<'a, S: Sequence<'a>> FixedTag for S`), and that impl's C names none of
    /// its parameters (x509-cert's `<CertificateInner<P> as FixedTag>::TAG` in der's derived Choice). rustc's E0158 is
    /// of a C it cannot evaluate before P is known: one whose initializer names the impl's parameters (`const TAG: u8
    /// = P::N;`), or of an impl for some instances only (`impl Tr for S<u16>`, with `where S<P>: Tr`). (An initializer
    /// that names them, or `Self`, is taken as one rustc cannot evaluate, also where it can: `const TAG: u8 = Self::K;`)
    fn qself_const_evaluates(&self, q: &crate::parse::Ty, tr: &[crate::parse::Seg], item: &str) -> bool {
        let [.., t] = tr else { return false };
        let Some(cs) = self.prog.const_by_last.get(item) else { return false };
        let Ok(Ty::Struct(sid)) = self.parse_ty(q) else { return false };
        let base = self.prog.base_of(sid);
        // (a trait written in a fn's block keeps the `__h<N>` that tells it from another block's of the same name)
        let tail = |s: &str| -> String {
            let s = s.split('<').next().unwrap_or(s).trim();
            let s = s.rsplit("::").next().unwrap_or(s);
            let plain = crate::lexer::unhoisted(s);
            format!("{}{}", plain.rsplit("__").next().unwrap_or(plain), &s[plain.len()..])
        };
        let written = tail(&t.name);
        let depends = |c: u32| self.prog.const_generics.get(&c).is_some_and(|g| g.init_uses_params || g.value_ty.is_some());
        let own: Vec<Ty> = self.prog.impl_selfs.iter().filter(|((s, tr), _)| *s == base && tail(tr) == written)
            .flat_map(|(_, impls)| impls.iter().map(|(st, ..)| *st)).collect();
        if !own.is_empty() {
            let every = |st: &Ty| match st {
                Ty::Struct(s) => {
                    let args = &self.prog.structs[*s as usize].args;
                    args.iter().enumerate().all(|(i, a)| matches!(a, Ty::Param(_)) && !args[..i].contains(a))
                }
                _ => false,
            };
            if !own.iter().any(every) {
                return false;
            }
            let name = &self.prog.structs[base as usize].name;
            let of_s = |c: &u32| {
                let n = self.prog.consts[*c as usize].name.as_str();
                let owner = n.split_once(" as ").map(|x| x.0).unwrap_or_else(|| n.rsplit_once("::").map_or(n, |x| x.0));
                owner == name
            };
            let mine: Vec<u32> = cs.iter().copied().filter(of_s).collect();
            if mine.is_empty() {
                // (the trait's default, of an impl that writes no C of its own: one whose initializer names no `Self`)
                return self.prog.const_index.get(&format!("{}::{item}", t.name))
                    .is_some_and(|&c| !depends(c) && !self.prog.consts[c as usize].expr.split(|ch: char| !ch.is_alphanumeric() && ch != '_').any(|w| w == "Self"));
            }
            return mine.into_iter().all(|c| !depends(c));
        }
        let blanket: Vec<u32> = cs.iter().copied().filter(|c| self.prog.blanket_consts.get(c).is_some_and(|(tr, ..)| tail(tr) == written)).collect();
        !blanket.is_empty() && blanket.into_iter().all(|c| !depends(c))
    }

    /// A NaN constant matches nothing: rustc rejects it as a pattern.
    fn nan_pattern(&self, t: Ty, c: Option<Value>) -> R<()> {
        if t.is_float() && self.user_code && c.is_some_and(|c| self.b.is_nan_const(c)) {
            return err(SP, "cannot use NaN in patterns".to_string());
        }
        Ok(())
    }

    fn validate_const_pattern(&self, ty: Ty, name: &str, initializer: Option<&str>) -> R<()> {
        // ManuallyDrop suppresses drop glue, but comparing a constant
        // pattern still reads the reference it wraps.
        if let Ty::Struct(sid) = ty
            && self.prog.structs[self.prog.base_of(sid) as usize].name == "ManuallyDrop"
            && matches!(self.prog.structs[sid as usize].args.as_slice(), [Ty::Ref(..)])
            && let Some(init) = initializer.filter(|text| text.contains("transmute"))
            && let Ok(Expr::Block(_, _, block)) = crate::parse::parse_expr(init)
            && let [Stmt::Expr(Expr::Call(f, args), false)] = block.stmts.as_slice()
            && matches!(&**f, Expr::Path(None, p) if p.segs.last().is_some_and(|s| s.name == "transmute"))
            && matches!(args.as_slice(), [Expr::Lit(n, _)] if n.starts_with(|c: char| c.is_ascii_digit()))
        {
            return err(SP, format!("constant {name} cannot be used as pattern: dangling reference"));
        }
        // An empty slice contains no values to match. Its element still needs PartialEq.
        if let Ty::Ref(_, Ty::Slice(element)) = ty
            && let Some(initializer) = initializer
            && let Ok(expression) = crate::parse::parse_expr(initializer)
            && let Expr::Ref(false, inner) = strip_paren(&expression)
            && matches!(strip_paren(inner), Expr::Array(values) if values.is_empty())
            && self.prog.implements(**element, "PartialEq")
        {
            return Ok(());
        }
        if let Ty::Struct(sid) = self.strip_refs(ty) {
            if self.strip_refs(ty).is_dst_struct() {
                return err(SP, format!("cannot use unsized non-slice type `{}` in constant patterns", self.prog.tn(self.strip_refs(ty))));
            }
            if self.prog.unions.contains(&self.prog.structs[self.prog.base_of(sid) as usize].name) {
                return err(SP, "cannot use unions in constant patterns".to_string());
            }
        }
        if let Some(bad) = self.non_structural(ty, 0) {
            return err(SP, format!("constant of non-structural type `{}` in a pattern", self.prog.tn(bad)));
        }
        // (an enum's constant of more than one variant: the variant its value is made of, whose fields must be
        // structural too: `Some(CustomEq)`, not `None`, of an `Option<CustomEq>` with a PartialEq of its own)
        if let Ty::Struct(sid) = self.strip_refs(ty)
            && self.prog.structs[sid as usize].is_enum
            && self.prog.structs[sid as usize].variants.len() > 1
            && let Some(init) = initializer.filter(|text| text.contains('('))
            && let Ok(e) = crate::parse::parse_expr(init)
            && let Expr::Call(f, _) = strip_paren(&e)
            && let Expr::Path(None, p) = strip_paren(f)
            && let Some(last) = p.segs.last()
            // (the enum's constructor: `Some(..)`, `Option::Some(..)`, not `Factory::Some()`, a fn of another type)
            && match p.segs.as_slice() {
                [_] => !self.prog.const_fns.contains_key(&last.name),
                [.., owner, _] => {
                    let name = &self.prog.structs[self.prog.base_of(sid) as usize].name;
                    name.split('<').next().and_then(|n| n.rsplit("::").next()) == Some(owner.name.as_str())
                }
                [] => false,
            }
            && let Some(v) = self.prog.structs[sid as usize].variants.iter().find(|v| v.name == last.name)
            && let Some(bad) = v.fields.iter().find_map(|f| self.non_structural(f.1, 1))
        {
            return err(SP, format!("constant of non-structural type `{}` in a pattern", self.prog.tn(bad)));
        }
        if let Ty::Dyn(_) = self.strip_refs(ty) {
            return err(SP, format!("`{}` cannot be used in patterns", self.prog.tn(self.strip_refs(ty))));
        }
        if self.has_fn_or_raw_ptr(ty, 0) {
            return err(SP, "function pointers and raw pointers not derived from integers in patterns behave unpredictably".to_string());
        }
        if self.recursive_const_pattern(ty, &mut Vec::new()) {
            return err(self.at_pat_pos(), format!("constant {name} cannot be used as pattern: its type references itself"));
        }
        Ok(())
    }

    /// A cycle through required fields makes the value impossible to turn into a finite pattern.
    /// An enum variant or a slice can omit the recursive field, so the type alone is insufficient there.
    fn recursive_const_pattern(&self, mut ty: Ty, structs: &mut Vec<u32>) -> bool {
        while let Ty::Ref(_, inner) | Ty::Array(inner, 1..) = ty {
            ty = *inner;
        }
        let Ty::Struct(sid) = ty else { return false };
        let sd = &self.prog.structs[sid as usize];
        if sd.is_enum || sd.symbolic || sd.fields.is_empty() || structs.len() >= 32 {
            return false;
        }
        if structs.contains(&sid) {
            return true;
        }
        structs.push(sid);
        let recursive = sd.fields.iter().any(|&(_, ty, _)| self.recursive_const_pattern(ty, structs));
        structs.pop();
        recursive
    }

    pub(crate) fn no_variant_msg(&self, p: &Path) -> String {
        let segs: Vec<String> = p.segs.iter().map(|s| s.name.clone()).collect();
        match segs.as_slice() {
            [t, v] => format!("no variant named `{v}` in `{t}`"),
            _ => "unsupported path pattern (only enum variants)".into(),
        }
    }

    /// cond が偽なら fail へ。真なら新しいブロックで続ける
    pub(crate) fn require(&mut self, cond: Value, fail: Block) {
        let next = self.b.create_block();
        self.b.ins().brif(cond, next, &[], fail, &[]);
        self.b.switch_to_block(next);
    }

    /// Where an error of a `x @ sub` pattern is reported: at the arm, at the `let`'s pattern, or at the scrutinee (the
    /// pattern has no position of its own)
    pub(crate) fn at_pat_pos(&self) -> Sp {
        self.at_pat_at.or(self.bk.arm_at).or(self.bk.scrut_place.as_ref().map(|x| x.1)).filter(|s| s.line != 0).unwrap_or(SP)
    }

    /// A `ref mut` binding where the default binding mode is by shared reference (`if let Some(ref mut v) = o` with
    /// o: `&Option<i32>`): a mutable borrow through the `&`, rustc's E0596 at the binding (edition 2024 also rejects
    /// the `ref mut` written there). At the arm, or at the scrutinee
    pub(crate) fn ref_mut_through_shared(&mut self) -> String {
        let at = self.bk.arm_at.or(self.bk.scrut_place.as_ref().map(|x| x.1)).filter(|s| s.line != 0).unwrap_or(SP);
        self.at(at, "cannot borrow data in a `&` reference as mutable (E0596)".to_string())
    }

    /// 参照に対して参照でないパターンを当てるときは自動で deref し、束縛モードを Ref にする
    pub(crate) fn pat_deref(&mut self, mut p: Place, mut mode: BindMode) -> (Place, BindMode) {
        loop {
            let (ptr, m, inner) = match p {
                // (a reference to a struct with an unsized tail: the place of its pair is the struct's)
                Place::Var(v, Ty::Ref(m, i)) if i.is_dst_struct() => (self.b.use_var(v), m, *i),
                Place::Mem(a, o, Ty::Ref(m, i)) if i.is_dst_struct() => (self.addr_plus(a, o), m, *i),
                Place::Var(v, Ty::Ref(m, i)) => (self.b.use_var(v), m, *i),
                Place::Mem(a, o, Ty::Ref(m, i)) => (self.load_pointer_word(a, o), m, *i),
                _ => return (p, mode),
            };
            mode = match mode {
                BindMode::Ref(false) => BindMode::Ref(false),
                _ => BindMode::Ref(m),
            };
            p = Place::Mem(ptr, 0, inner);
        }
    }

    /// A field (type fty, offset off) of a struct with an unsized tail, whose place is its pair at a + o: a sized
    /// field is at the data address + off; the tail is a pair of its own (its address, the same length or vtable).
    /// A tail that is (or ends in) `dyn Tr` is placed by the concrete type's alignment, which the vtable holds
    pub(crate) fn dst_field(&mut self, a: Value, o: i32, sid: u32, fty: Ty, off: u32) -> Place {
        let data = self.load_pointer_word(a, o);
        if !fty.is_unsized() {
            return Place::Mem(data, off as i32, fty);
        }
        let meta = self.load_fat_metadata(a, o);
        let p = self.dst_tail_addr(data, meta, sid, fty, off);
        Place::Mem(self.make_fat_v(p, meta), 0, fty)
    }

    /// The address of an unsized tail (type fty, static offset off) of the struct at data, with meta the pair's
    /// second word: a `dyn` tail's offset is rounded up to its type's alignment, from the vtable
    fn dst_tail_addr(&mut self, data: Value, meta: Value, sid: u32, fty: Ty, off: u32) -> Value {
        match self.tail_dyn_align(meta, fty) {
            // (off rounded up to the alignment: (off + al - 1) & -al)
            Some(al) => {
                let al = self.cap_dst_field_align(sid, al);
                let x = self.b.ins().iadd_imm(al, off as i64 - 1);
                let neg = self.b.ins().ineg(al);
                let off = self.b.ins().band(x, neg);
                self.b.ins().iadd(data, off)
            }
            None => self.b.ins().iadd_imm(data, off as i64),
        }
    }

    fn cap_dst_field_align(&mut self, sid: u32, align: Value) -> Value {
        let base = &self.prog.structs[self.prog.base_of(sid) as usize];
        if let Some(&pack) = self.prog.packed.get(&base.name) {
            let cap = self.b.ins().iconst(types::I64, pack as i64);
            self.b.ins().umin(align, cap)
        } else {
            align
        }
    }

    /// The size and alignment of a value of the unsized type t, with meta its pointer's second word (a length or a
    /// vtable): a struct's tail is placed at its offset rounded up to the tail's alignment, and the whole is rounded
    /// up to the struct's alignment
    pub(crate) fn unsized_size_align(&mut self, meta: Value, t: Ty) -> (Value, Value) {
        match t {
            Ty::Slice(e) => {
                let (es, ea) = self.prog.size_align(*e);
                let size = self.b.ins().imul_imm_s(meta, es as i64);
                (size, self.b.ins().iconst(types::I64, ea as i64))
            }
            Ty::Str => (meta, self.b.ins().iconst(types::I64, 1)),
            Ty::Dyn(tr) => {
                let idx = self.vtable_drop_index(tr.as_str());
                let size = self.b.ins().load(types::I64, mf(), meta, 8 * (idx as i32 + 1));
                let align = self.b.ins().load(types::I64, mf(), meta, 8 * (idx as i32 + 2));
                (size, align)
            }
            Ty::Struct(s) if t.is_dst_struct() => {
                let (tt, toff, sa) = {
                    let d = &self.prog.structs[s as usize];
                    let Some(&(_, tt, toff)) = d.fields.last() else { return (self.b.ins().iconst(types::I64, 0), self.b.ins().iconst(types::I64, 1)) };
                    (tt, toff, d.align)
                };
                let (ts, ta) = self.unsized_size_align(meta, tt);
                let ta = self.cap_dst_field_align(s, ta);
                let sa = self.b.ins().iconst(types::I64, sa as i64);
                let align = self.b.ins().umax(ta, sa);
                let round = |me: &mut Self, x: Value, a: Value| {
                    let y = me.b.ins().iadd(x, a);
                    let y = me.b.ins().iadd_imm(y, -1);
                    let n = me.b.ins().ineg(a);
                    me.b.ins().band(y, n)
                };
                let toff = self.b.ins().iconst(types::I64, toff as i64);
                let off = round(self, toff, ta);
                let end = self.b.ins().iadd(off, ts);
                (round(self, end, align), align)
            }
            _ => {
                let (sz, al) = self.prog.size_align(t);
                (self.b.ins().iconst(types::I64, sz as i64), self.b.ins().iconst(types::I64, al as i64))
            }
        }
    }

    /// Drops the fields of the struct t with an unsized tail, at data, with meta its pair's second word (the
    /// contents of a `Box<Foo<[T]>>` / `Box<Foo<dyn Tr>>`)
    fn drop_dst_struct(&mut self, data: Value, meta: Value, t: Ty) -> R<()> {
        let Ty::Struct(s) = t else { return Ok(()) };
        // (first its own `impl Drop`, with `&mut self` the (data, metadata) pair, then its fields)
        if self.prog.drop_impls.contains(&self.prog.base_of(s)) {
            if let Some(m) = self.prog.std_method(s, "drop") {
                let recv = [Ty::Ref(true, intern(t))];
                let mut fid = m;
                let ms = &self.prog.sigs[m as usize];
                if ms.is_generic() {
                    let mut sol = vec![None; ms.generics.len()];
                    if let Some(st) = ms.self_ty {
                        self.prog.match_ty(st, t, &mut sol);
                    }
                    fid = self.resolve_call(m, &recv, sol, None, SP)?.0;
                }
                let fs = self.insts.lock().unwrap().sig(self.prog, fid).clone();
                let f = self.fref(fid, &fs);
                let pair = self.make_fat_v(data, meta);
                self.call_abi(f, &fs, &[pair]);
            }
        }
        let fs = self.prog.structs[s as usize].fields.clone();
        let Some(((_, tt, toff), prefix)) = fs.split_last() else { return Ok(()) };
        for &(_, ft, off) in prefix {
            if self.needs_drop(ft) {
                let a = self.b.ins().iadd_imm(data, off as i64);
                self.drop_in_place(a, ft);
            }
        }
        let tail = self.dst_tail_addr(data, meta, s, *tt, *toff);
        match *tt {
            Ty::Slice(e) if self.needs_drop(*e) => self.drop_elems(tail, meta, *e),
            Ty::Dyn(tr) => self.vtable_drop_call(meta, tr.as_str(), tail),
            t if t.is_dst_struct() => self.drop_dst_struct(tail, meta, t)?,
            _ => {}
        }
        Ok(())
    }

    /// Calls the drop entry of the vtable vt (trait tr) on data, if it has one
    pub(super) fn vtable_drop_call(&mut self, vt: Value, tr: &str, data: Value) {
        let idx = self.vtable_drop_index(tr);
        let dfn = self.b.ins().load(PTR, mf(), vt, 8 * idx as i32);
        let call = self.b.create_block();
        let done = self.b.create_block();
        self.b.ins().brif(dfn, call, &[], done, &[]);
        self.b.switch_to_block(call);
        let mut s = Signature::default();
        s.params.push(AbiParam::new(PTR));
        let sr = self.b.import_signature(s);
        self.b.ins().call_indirect(sr, dfn, &[data]);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
    }

    /// Drops n elements of type e from ptr
    fn drop_elems(&mut self, ptr: Value, n: Value, e: Ty) {
        let (size, _) = self.prog.size_align(e);
        // A single slice record tracks the unvisited tail, even for large arrays.
        let guard = if self.needs_drop(e) {
            self.save_cleanup_head().map(|head| {
                let tail = self.make_fat_v(ptr, n);
                let flag = self.new_flag(true);
                self.register_cleanup(Loc::Ptr(tail), Ty::Slice(intern(e)), flag, 0);
                (head, tail)
            })
        } else { None };
        let i = self.b.declare_var(types::I64);
        let z = self.b.ins().iconst(types::I64, 0);
        self.b.def_var(i, z);
        let head = self.b.create_block();
        let body = self.b.create_block();
        let done = self.b.create_block();
        self.b.ins().jump(head, &[]);
        self.b.switch_to_block(head);
        let iv = self.b.use_var(i);
        let more = self.b.ins().icmp(IntCC::UnsignedLessThan, iv, n);
        self.b.ins().brif(more, body, &[], done, &[]);
        self.b.switch_to_block(body);
        let off = self.b.ins().imul_imm_s(iv, size as i64);
        let a = self.b.ins().iadd(ptr, off);
        let next = self.b.ins().iadd_imm_s(iv, 1);
        if let Some((_, tail)) = guard {
            let start = self.b.ins().iadd_imm_s(a, size as i64);
            let left = self.b.ins().isub(n, next);
            self.store_fat_parts(tail, start, left);
        }
        self.drop_in_place(a, e);
        self.b.def_var(i, next);
        self.b.ins().jump(head, &[]);
        self.b.switch_to_block(done);
        if let Some((head, _)) = guard { self.restore_cleanup_head(head); }
    }

    /// The alignment of an unsized tail t that is (or ends in) `dyn Tr`, from the vtable vt; None for a slice tail
    /// (its alignment is known statically)
    fn tail_dyn_align(&mut self, vt: Value, t: Ty) -> Option<Value> {
        match t {
            Ty::Dyn(tr) => {
                let idx = self.vtable_drop_index(tr.as_str()) + 2;
                Some(self.b.ins().load(types::I64, mf(), vt, 8 * idx as i32))
            }
            Ty::Struct(s) if t.is_dst_struct() => {
                let (inner, sa) = {
                    let d = &self.prog.structs[s as usize];
                    (d.fields.last()?.1, d.align)
                };
                let a = self.tail_dyn_align(vt, inner)?;
                let a = self.cap_dst_field_align(s, a);
                let sa = self.b.ins().iconst(types::I64, sa as i64);
                Some(self.b.ins().umax(a, sa))
            }
            _ => None,
        }
    }

    /// 構造体・列挙・タプルの値 p のフィールド (オフセット off、型 fty) の場所。p がメモリにない (パターンが値の型に
    /// 合わない: `let Ok(0) = 42u8;`) なら型の不一致のエラー
    pub(crate) fn field_place(&mut self, p: Place, fty: Ty, off: u32) -> R<Place> {
        match p {
            Place::Mem(a, o, t @ Ty::Struct(sid)) if t.is_dst_struct() => Ok(self.dst_field(a, o, sid, fty, off)),
            Place::Mem(a, o, _) => Ok(Place::Mem(a, o + off as i32, fty)),
            _ => err(SP, "mismatched types: this pattern does not match the type of the value"),
        }
    }

    /// パターンの判定値 (リテラル / 範囲の端) を place の型で作る
    /// A trait constant of type Self used as a pattern gets its owner
    /// from the scrutinee. Use the same qualified lookup as an explicit
    /// `<Type as Trait>::ITEM` and check that the owner round-trips.
    fn trait_pattern_constant(&self, path: &Path, ty: Ty) -> Option<Expr> {
        let [tr, item] = path.segs.as_slice() else { return None };
        if !tr.args.is_empty() || !item.args.is_empty() || !self.prog.user_traits.contains(&tr.name)
            || !self.prog.trait_const_types.contains_key(&format!("{}::{}", tr.name, item.name))
        { return None; }
        let Expr::Path(Some(owner), _) = crate::parse::parse_expr(&format!("<{} as {}>::{}", self.prog.tn(ty), tr.name, item.name)).ok()? else { return None };
        if self.parse_ty(&owner).ok()? != ty { return None; }
        Some(Expr::Path(Some(owner), path.clone()))
    }

    fn pat_const(&mut self, e: &Expr, t: Ty) -> R<Value> {
        // (`i32::MIN..=-1` や const の名前は式として評価する)
        let Expr::Lit(l, _) = e else {
            if self.user_code && let Expr::Path(None, path) = e {
                let item = if let Some(name) = ident_of(path) {
                    if self.lookup(name).is_some() {
                        return Err(self.at(path.pos, "runtime values cannot be referenced in patterns (E0080)".into()));
                    }
                    self.prog.const_index.get(name).copied()
                } else {
                    self.static_of(e)
                };
                if item.is_some_and(|ci| self.prog.consts[ci as usize].stat.is_some()) {
                    return Err(self.at(path.pos, "statics cannot be referenced in patterns (E0158)".into()));
                }
            }
            let e = if let Expr::Path(None, path) = e && let Some(qualified) = self.trait_pattern_constant(path, t) {
                self.keep_expr(qualified)
            } else { e };
            let (v, vt) = self.expr(e, Some(t))?;
            self.same(SP, vt, t)?;
            return v.ok_or_else(|| "range pattern bound has no value".to_string());
        };
        let (v, vt) = self.lit(l, Some(t))?;
        self.same(SP, vt, t)?;
        Ok(v.unwrap())
    }

    /// enum のタグが vi のバリアントか調べる
    pub(crate) fn test_variant(&mut self, p: Place, sid: u32, vi: usize, span: Sp, fail: Block) -> R<()> {
        if p.ty() != Ty::Struct(sid) {
            let got = self.prog.tn(p.ty());
            return err(span, format!("mismatched types: expected `{got}`, found `{}`", self.prog.tn(Ty::Struct(sid))));
        }
        let sd = &self.prog.structs[sid as usize];
        if sd.variants.len() == 1 {
            return Ok(()); // バリアントが 1 つなら判定不要
        }
        if vi >= sd.variants.len() {
            return err(span, format!("internal: `{}` has no variant {vi}", sd.name));
        }
        let (tag, discr) = (sd.tag, sd.variants[vi].discr);
        let Place::Mem(a, o, _) = p else {
            unreachable!()
        };
        let tv = self.load_tag(a, o, sid);
        let d = self.int_const(tag, discr);
        let c = self.b.ins().icmp(IntCC::Equal, tv, d);
        self.require(c, fail);
        Ok(())
    }

    /// The places pattern p tests, from the place of the value it matches (of type t): rustc's shallow fake borrows
    /// of a match with guards. A tuple or a struct is not tested, only what its fields' patterns test (`(None, _)`
    /// tests `.0`); where a part's place is not followed, the place of the whole
    fn tested_places(&self, p: &Pat, place: &borrowck::BPlace, t: Ty, out: &mut Vec<borrowck::BPlace>, depth: u32) {
        let push = |out: &mut Vec<borrowck::BPlace>, pl: &borrowck::BPlace| {
            if !out.contains(pl) {
                out.push(pl.clone());
            }
        };
        let field = |pl: &borrowck::BPlace, f: String| {
            let mut q = pl.clone();
            q.proj.push(borrowck::Proj::Field(f));
            q
        };
        if depth > 8 {
            return push(out, place);
        }
        // (a reference matched by a pattern that is not a reference's: what it points to is tested)
        if let (Ty::Ref(m, i), Pat::Tuple(_) | Pat::TupleStruct(..) | Pat::Struct(..) | Pat::Lit(_) | Pat::Range(..) | Pat::Path(_) | Pat::Slice(_)) = (t, p) {
            let mut q = place.clone();
            q.proj.push(if m { borrowck::Proj::Deref(false) } else { borrowck::Proj::Shr });
            return self.tested_places(p, &q, *i, out, depth + 1);
        }
        match p {
            Pat::Wild | Pat::Rest => {}
            Pat::Ident(_, _, n, sub) if n.starts_with(|c: char| c.is_lowercase() || c == '_') => {
                if let Some(s) = sub {
                    self.tested_places(s, place, t, out, depth + 1);
                }
            }
            Pat::Ref(_, i) => match t {
                Ty::Ref(m, it) => {
                    let mut q = place.clone();
                    q.proj.push(if m { borrowck::Proj::Deref(false) } else { borrowck::Proj::Shr });
                    self.tested_places(i, &q, *it, out, depth + 1);
                }
                _ => push(out, place),
            },
            Pat::Or(ps, _) => {
                for q in ps {
                    self.tested_places(q, place, t, out, depth + 1);
                }
            }
            Pat::Tuple(ps) => match t {
                Ty::Struct(sid) if self.prog.is_tuple(sid) => {
                    let fs = &self.prog.structs[sid as usize].fields;
                    match Self::tuple_fields(ps.iter(), fs.len(), SP) {
                        Ok(v) => {
                            for (i, q) in v {
                                self.tested_places(q, &field(place, i.to_string()), fs[i].1, out, depth + 1);
                            }
                        }
                        Err(_) => push(out, place),
                    }
                }
                _ => push(out, place),
            },
            // (a struct's pattern (not an enum's variant): what its fields' patterns test)
            Pat::TupleStruct(..) | Pat::Struct(..) if matches!(t, Ty::Struct(sid) if self.prog.structs[sid as usize].variants.is_empty() && !self.prog.is_tuple(sid)) => {
                let Ty::Struct(sid) = t else { return };
                let fs = &self.prog.structs[sid as usize].fields;
                match p {
                    Pat::TupleStruct(_, ps) => match Self::tuple_fields(ps.iter(), fs.len(), SP) {
                        Ok(v) => {
                            for (i, q) in v {
                                self.tested_places(q, &field(place, i.to_string()), fs[i].1, out, depth + 1);
                            }
                        }
                        Err(_) => push(out, place),
                    },
                    Pat::Struct(_, named, _) => {
                        // (a union's field is marked, as an expression's is: a guard's write to another field of the
                        // union is to the tested memory (E0510))
                        let union = self.prog.unions.contains(&self.prog.structs[self.prog.base_of(sid) as usize].name);
                        for (n, q) in named {
                            let fname = if union { format!("{}{n}", borrowck::UNION_FIELD) } else { n.clone() };
                            match fs.iter().find(|f| f.0 == *n) {
                                Some(f) => self.tested_places(q, &field(place, fname), f.1, out, depth + 1),
                                None => push(out, place),
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => push(out, place),
        }
    }

    /// bindings_with_variant_name (E0170, deny by default): an arm whose pattern is only a binding by value (behind `&`s)
    /// of a name the scrutinee's enum has a unit variant of, `Nil => ..` where `Stack::Nil` is not in scope, at the
    /// arm (rustc 1.100's message)
    #[cold]
    #[inline(never)]
    fn variant_bindings(&self, arms: &[crate::parse::Arm], t: Ty) -> R<Vec<(usize, Pat)>> {
        let Ty::Struct(sid) = self.strip_refs(t) else { return Ok(vec![]) };
        let sd = &self.prog.structs[sid as usize];
        let base = self.prog.base_of(sid);
        let name = &self.prog.structs[base as usize].name;
        // (the program's own enums, whose variants no `use` may bring into scope: zustc resolves a variant's name
        // alone as the variant, as if it were imported)
        let prelude = self.prog.struct_item.get(base as usize).is_none_or(|&ii| ii >= self.prog.prelude_from);
        // (a lowercase enum's variants the `use`s bring are known one by one (imported_variants): `use color::red as renamed;`
        // brings no `red`, so a `red` arm is still a binding)
        // (by the enum's own name, not a crate's flattened prefix: `cc__boundary__Boundary` is no lowercase enum)
        let lower = crate::lexer::unhoisted(name).rsplit("__").next().unwrap_or(name).starts_with(|c: char| c.is_ascii_lowercase());
        // (a crate's enum under its flattened name, `cc__boundary__Boundary`, which a `use Boundary::*;` in a fn body
        // names by its own: convert_case's `Boundary::matches`)
        let named = |u: &String| u == name || name.strip_suffix(u.as_str()).is_some_and(|h| h.ends_with("__"));
        if !sd.is_enum || prelude || (!lower && self.prog.variant_binding_levels.is_empty() && self.prog.use_prefixes.iter().any(named)) {
            return Ok(vec![]);
        }
        let mut adjusted = Vec::new();
        for (i, arm) in arms.iter().enumerate() {
            let mut p = &arm.pat;
            while let Pat::Ref(_, q) = p {
                p = q;
            }
            let Pat::Ident(false, false, n, None) = p else { continue };
            if !sd.variants.iter().any(|v| v.name == *n && v.kind == crate::types::VariantKind::Unit) {
                continue;
            }
            // (a constant of the name is no binding, nor a variant a `use` brings)
            if self.prog.const_index.contains_key(n.as_str()) || self.prog.imported_variants.iter().any(|(e, v)| named(e) && (v == n || v == "*")) {
                continue;
            }
            let pos = self.origin.diagnostic_pos(arm.pos);
            let mut level = 1;
            for &(lo, hi, l) in &self.prog.variant_binding_levels {
                if level != 2 && lo <= pos && pos < hi { level = l; }
            }
            if level > 0 {
                return Err(self.at(arm.pos, format!("pattern binding `{n}` is named the same as one of the variants of the type `{name}` (E0170)")));
            }
            if unit_variant_ident(self.prog, p).is_some() {
                let mut binding = arm.pat.clone();
                let mut pat = &mut binding;
                while let Pat::Ref(_, q) = pat { pat = q; }
                if let Pat::Ident(_, _, _, sub) = pat { *sub = Some(Box::new(Pat::Wild)); }
                adjusted.push((i, binding));
            }
        }
        Ok(adjusted)
    }

    /// E0533: a path pattern of a tuple or struct variant, at the path
    #[cold]
    fn unit_pat_err(&self, path: &crate::parse::Path, k: crate::types::VariantKind) -> String {
        let name = path.segs.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join("::");
        let kind = if k == crate::types::VariantKind::Tuple { "tuple variant" } else { "struct variant" };
        self.at(path.pos, format!("expected unit struct, unit variant or constant, found {kind} `{name}` (E0533)"))
    }

    /// A tuple struct pattern (`V(..)`) of a unit variant (E0532) or a struct variant (E0164; E0532 by its name alone),
    /// at its path, with rustc 1.100's message
    fn tuple_pat_of_variant(&self, path: &crate::parse::Path, sid: u32, vi: usize) -> R<()> {
        // (a type the program has no variants of, as an unresolved projection's: its own error comes later)
        let (kind, code) = match self.prog.structs[sid as usize].variants.get(vi).map(|v| v.kind) {
            Some(crate::types::VariantKind::Unit) => ("unit variant", "E0532"),
            Some(crate::types::VariantKind::Struct) => ("struct variant", "E0164"),
            _ => return Ok(()),
        };
        let name = path.segs.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join("::");
        // (a struct variant by its name alone (`use E::V;`) is none in the value namespace)
        if code == "E0164" && path.segs.len() == 1 {
            return Err(self.at(path.pos, format!("cannot find tuple struct or tuple variant `{name}` in this scope (E0532)")));
        }
        Err(self.at(path.pos, format!("expected tuple struct or tuple variant, found {kind} `{name}` ({code})")))
    }

    /// パターン列 (`V(a, .., z)`) とフィールド列の対応 (`..` は途中を飛ばす)。数が合わなければ "this pattern has N fields, but
    /// the corresponding variant has M" (e0023 makes it rustc's where the pattern's path is known)
    pub(crate) fn tuple_fields<'e>(elems: impl Iterator<Item = &'e Pat>, nfields: usize, span: Sp) -> R<Vec<(usize, &'e Pat)>> {
        let elems: Vec<&Pat> = elems.collect();
        let rest = elems.iter().position(|p| matches!(p, Pat::Rest));
        let n_named = elems.len() - rest.is_some() as usize;
        if n_named > nfields || (rest.is_none() && n_named != nfields) {
            return err(span, format!("this pattern has {n_named} fields, but the corresponding variant has {nfields}"));
        }
        let mut out = vec![];
        for (i, p) in elems.iter().enumerate() {
            match rest {
                Some(r) if i == r => {}
                Some(r) if i > r => out.push((nfields - (elems.len() - i), *p)),
                _ => out.push((i, *p)),
            }
        }
        Ok(out)
    }

    /// An identifier pattern that names a const of the scrutinee's type (a simple type: integer, bool, char, `&str`,
    /// a reference to an integer or integer slice)
    /// The part of t that is not structural (no derived PartialEq), if any: numbers, bool, char, str, references,
    /// arrays, tuples are; a struct / enum is when it derives PartialEq and its fields are (Option / Result derive it);
    /// Vec / String / Box (manual impls) are not
    pub(crate) fn non_structural(&self, t: Ty, depth: u32) -> Option<Ty> {
        if depth > 8 {
            return None;
        }
        match t {
            t if t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char | Ty::Unit | Ty::Never | Ty::Str) => None,
            // (an empty array holds no element, so it is structural whatever the element's type, as the Reference
            // says: `const C: Option<[CustomEq; 0]> = Some([]);`)
            Ty::Array(_, 0) => None,
            Ty::Ref(_, i) | Ty::Array(i, _) | Ty::Slice(i) => self.non_structural(*i, depth + 1),
            Ty::Struct(sid) => {
                let base = self.prog.base_of(sid);
                let sd = &self.prog.structs[sid as usize];
                // (std's types that derive PartialEq there, whatever the prelude's version does)
                let name = self.prog.structs[base as usize].name.as_str();
                let std_structural = matches!(
                    name, "Option" | "Result" | "ManuallyDrop" | "Wrapping" | "Saturating" | "PhantomData" | "Reverse" | "Ordering" | "Bound" | "Range" | "RangeInclusive"
                );
                let derived = self.prog.derived_peq.contains(&base);
                if !self.prog.is_tuple(base) && !std_structural && !derived {
                    return Some(t);
                }
                // A derived comparison needs PartialEq for its type parameters even when an enum holds a unit variant.
                let phantom = name == "PhantomData"
                    && self.prog.struct_item.get(base as usize).is_some_and(|&i| i >= self.prog.prelude_from);
                if (derived || std_structural) && !phantom
                    && sd.args.iter().any(|&arg| {
                        let Ty::Struct(arg) = arg else { return false };
                        let base = self.prog.base_of(arg);
                        self.prog.struct_item.get(base as usize).is_some_and(|&i| i < self.prog.prelude_from)
                            && !self.prog.has_param(Ty::Struct(arg))
                            && matches!(self.prog.evaluate(Ty::Struct(arg), "PartialEq"), crate::program::Certainty::No)
                    })
                {
                    return Some(t);
                }
                // Only the active variant matters. With exactly one
                // variant its fields are present in every value.
                let fields = match sd.variants.as_slice() {
                    [v] => &v.fields,
                    _ if sd.is_enum => return None,
                    _ => &sd.fields,
                };
                fields.iter().find_map(|f| self.non_structural(f.1, depth + 1))
            }
            _ => None,
        }
    }

    /// Whether t holds a fn pointer or a raw pointer (in a field, an element): such a constant does not match reliably
    fn has_fn_or_raw_ptr(&self, t: Ty, depth: u32) -> bool {
        if depth > 8 {
            return false;
        }
        match t {
            // (a raw pointer may come from an integer (`ptr::null()`), which matches reliably: only fn pointers)
            Ty::Fn(_) => true,
            Ty::Ref(_, i) | Ty::Array(i, _) | Ty::Slice(i) => self.has_fn_or_raw_ptr(*i, depth + 1),
            Ty::Struct(sid) => {
                let sd = &self.prog.structs[sid as usize];
                // (as for non_structural: not an enum's variants, only the one the constant holds would count)
                let fs: Vec<Ty> = if sd.is_enum { vec![] } else { sd.fields.iter().map(|f| f.1).collect() };
                fs.into_iter().any(|f| self.has_fn_or_raw_ptr(f, depth + 1))
            }
            _ => false,
        }
    }

    pub(crate) fn const_pat_ok(&self, pat: &Pat, t: Ty) -> bool {
        let Some(n) = const_ident_pat(self.prog, pat) else { return false };
        if self.lookup(n).is_some() {
            return false;
        }
        let ct = self.prog.consts[self.prog.const_index[n] as usize].ty;
        let simple = |t: Ty| t.is_int() || matches!(t, Ty::Bool | Ty::Char);
        ct == t
            && match t {
                Ty::Ref(_, Ty::Str) => true,
                Ty::Ref(_, Ty::Slice(e)) => simple(**e),
                Ty::Ref(_, i) => simple(*i),
                t => simple(t),
            }
    }

    /// A variant's pattern with type arguments (`None::<isize>`, `Option::<isize>::None`) against a value of the enum's
    /// instance sid: the arguments written are the value's, else mismatched types (E0308)
    fn variant_turbofish(&self, path: &crate::parse::Path, sid: u32) -> R<()> {
        let n = path.segs.len();
        let Some(seg) = path.segs[n.saturating_sub(2)..].iter().rev().find(|s| s.args.iter().any(|a| matches!(a, crate::parse::GArg::Ty(_)))) else {
            return Ok(());
        };
        let base = self.prog.base_of(sid);
        let have = self.prog.structs[sid as usize].args.clone();
        // (fewer arguments than parameters, `E::<u8>::V(..)` of `enum E<T, U = ()>`: the rest are defaults zustc does
        // not read here, not checked)
        // (a const argument counts as one of them; more than the parameters is E0107)
        let written = seg.args.iter().filter(|a| matches!(a, crate::parse::GArg::Ty(_) | crate::parse::GArg::Const(_))).count();
        if written > have.len() {
            let n = have.len();
            return err(path.pos, format!("enum takes {n} generic argument{} but {written} generic arguments were supplied (E0107)", if n == 1 { "" } else { "s" }));
        }
        if written != have.len() {
            return Ok(());
        }
        let ts = self.turbofish_targs(base, &seg.args)?;
        if ts.len() == have.len() && ts.iter().zip(&have).any(|(t, &h)| t.is_some_and(|t| t != h && !self.prog.has_param(h) && !self.prog.has_param(t))) {
            let want: Vec<Ty> = ts.iter().zip(&have).map(|(t, &h)| t.unwrap_or(h)).collect();
            let found = self.prog.instantiate(base, want)?;
            return err(path.pos, format!("mismatched types: expected `{}`, found `{}`", self.prog.tn(Ty::Struct(sid)), self.prog.tn(Ty::Struct(found))));
        }
        Ok(())
    }

    /// パターンの判定だけをする (合わなければ fail へ飛ぶ)。束縛は pat_bind で行う
    pub(crate) fn pat_test(&mut self, pat: &Pat, p: Place, fail: Block) -> R<()> {
        match pat {
            Pat::Wild | Pat::Rest => Ok(()),
            // `None` のように unit バリアントに解決される識別子は、束縛ではなくパスのパターン
            Pat::Ident(..) if unit_variant_ident(self.prog, pat).is_some() => {
                let path = unit_variant_ident(self.prog, pat).unwrap();
                if let Pat::Ident(_, _, name, None) = pat
                    && self.prog.variant_by_name(name).is_none()
                    && let Some(&ci) = self.prog.const_index.get(name)
                {
                    let constant = &self.prog.consts[ci as usize];
                    self.validate_const_pattern(constant.ty, name, Some(&constant.expr))?;
                }
                let (p, _) = self.pat_deref(p, BindMode::Move);
                let Some((sid, vi)) = self.variant_on(&path, p.ty()) else {
                    unreachable!()
                };
                self.test_variant(p, sid, vi, SP, fail)
            }
            Pat::Ident(..) if const_lit_pat(self.prog, pat).is_some() => {
                let lp = const_lit_pat(self.prog, pat).unwrap();
                self.pat_test(&lp, p, fail)
            }
            // (`G::<5> => ..` with `struct G<const N: usize>;`: a unit struct's pattern, checked against the value's
            // type (through references) and always matching)
            Pat::Path(path) if path.segs.last().is_some_and(|s| !s.args.is_empty()) && self.variant_on(path, p.ty()).is_none() => {
                let (pd, _) = self.pat_deref(p, BindMode::Move);
                let (pp, _) = self.turbofish_split(path);
                if self.prog.struct_by_p(&pp, self.self_sid).is_none_or(|sid| !self.prog.structs[sid as usize].fields.is_empty() || self.prog.structs[sid as usize].is_enum) {
                    return err(SP, self.no_variant_msg(path));
                }
                if let Some(pt) = self.pat_turbofish_ty(path, pd.ty())? {
                    self.same(SP, pt, pd.ty())?;
                }
                Ok(())
            }
            // (`X::C` with X a type parameter, `Self::C` in a trait's default body: a const of the parameter's trait,
            // which rustc cannot evaluate to a pattern)
            Pat::Path(path) if self.user_code && self.variant_on(path, p.ty()).is_none() && self.generic_const_pat(path) => {
                let (pos, msg) = self.generic_path_pat(path).unwrap();
                Err(self.at(pos, msg))
            }
            // A qualified unit variant such as <Alias<_>>::None is
            // parsed as an expression pattern but tests the enum tag.
            Pat::Lit(e) if let Expr::Path(None, path) = strip_paren(e)
                && (self.variant_on(path, p.ty()).is_some() || self.path_const_pat(path)) =>
            {
                self.pat_test(&Pat::Path(path.clone()), p, fail)
            }
            Pat::Lit(e) if self.user_code && self.generic_qpath_pat(e).is_some() => {
                Err(self.at(self.generic_qpath_pat(e).unwrap(), "constant pattern cannot depend on generic parameters (E0158)".to_string()))
            }
            Pat::Path(path) if self.variant_on(path, p.ty()).is_none()
                && (self.path_const_pat(path) || self.trait_pattern_constant(path, p.ty()).is_some()) => {
                let t = p.ty();
                let value = self.trait_pattern_constant(path, t).unwrap_or_else(|| Expr::Path(None, path.clone()));
                let ce = self.keep_expr(value);
                let (c, ct) = self.expr(ce, Some(t))?;
                self.same(SP, ct, t)?;
                self.nan_pattern(t, c)?;
                let initializer = self.const_of(ce).map(|ci| self.prog.consts[ci as usize].expr.as_str());
                self.validate_const_pattern(ct, &path.segs.last().unwrap().name, initializer)?;
                if let (Some(v), Some(c)) = (self.read(p).0, c) {
                    let cond = self.eq_at(v, c, t, SP)?;
                    self.require(cond, fail);
                }
                Ok(())
            }
            // (`Err(fmt::Error) => ..` / `m::Unit => ..`: a unit struct named by a path, of the value's type (through
            // references), which always matches)
            Pat::Path(path) if self.variant_on(path, p.ty()).is_none() && self.unit_struct_path(path).is_some() => {
                let (pd, _) = self.pat_deref(p, BindMode::Move);
                let sid = self.unit_struct_path(path).unwrap();
                match pd.ty() {
                    Ty::Struct(have) if self.prog.base_of(have) == self.prog.base_of(sid) => Ok(()),
                    t => err(path.pos, format!("mismatched types: expected `{}`, found `{}`", self.prog.tn(t), self.prog.tn(Ty::Struct(sid)))),
                }
            }
            // (`X => ..` with `const X: u64 = !0 as u16 as u64;` / `const FOO: &[u8] = b"foo";`: equal to its value)
            Pat::Ident(..) if self.const_pat_ok(pat, p.ty()) => {
                let n = const_ident_pat(self.prog, pat).unwrap().to_string();
                let t = p.ty();
                let (v, _) = self.read(p);
                let ce = self.keep_expr(path_expr(&n));
                let (c, ct) = self.expr(ce, Some(t))?;
                self.same(SP, ct, t)?;
                self.nan_pattern(t, c)?;
                let cond = self.eq_at(v.unwrap(), c.unwrap(), t, SP)?;
                self.require(cond, fail);
                Ok(())
            }
            // (a constant of a type without a derived PartialEq (or holding one) cannot be a pattern)
            Pat::Ident(_, _, n, None) if self.user_code && self.lookup(n).is_none() && self.prog.const_index.contains_key(n.as_str()) => {
                let c = &self.prog.consts[self.prog.const_index[n.as_str()] as usize];
                // (a static's name is not a pattern (E0530))
                // (with modules, whose scopes are flattened away, the static may be another module's: a binding then)
                if c.stat.is_some() {
                    if self.prog.has_mods {
                        return Ok(());
                    }
                    return err(SP, format!("match bindings cannot shadow statics (E0530): `{n}`"));
                }
                let ct = c.ty;
                self.validate_const_pattern(ct, n, Some(&c.expr))?;
                // (a structural constant of the scrutinee's type (`const C: [u8; 2]`, a struct deriving PartialEq):
                // equal to its value, as `==` compares)
                // A constant is a value pattern. Unlike destructuring
                // patterns, it does not auto-dereference a reference.
                let t = p.ty();
                // (`match 0 { OR => .. }` with `const OR: usize`: rustc types the literal from the constant; here the
                // scrutinee kept its own integer type, and the constant's value is compared in it)
                let int_pair = ct.is_int() && t.is_int();
                if ct != t && !int_pair {
                    return err(SP, format!("mismatched types: expected `{}`, found `{}`", self.prog.tn(t), self.prog.tn(ct)));
                }
                let (v, _) = self.read(p);
                let ce = self.keep_expr(path_expr(n));
                let (c, cty) = self.expr(ce, Some(ct))?;
                self.same(SP, cty, ct)?;
                self.nan_pattern(ct, c)?;
                let c = match (c, int_pair && ct != t) {
                    (Some(c), true) => Some(self.convert(c, ct, t)),
                    (c, _) => c,
                };
                if let (Some(v), Some(c)) = (v, c) {
                    let cond = self.eq_at(v, c, t, SP)?;
                    self.require(cond, fail);
                }
                Ok(())
            }
            Pat::Ident(_, _, _, sub) => match sub {
                Some(sub) => self.pat_test(sub, p, fail),
                None => Ok(()),
            },
            Pat::Ref(pm, inner) => {
                let Ty::Ref(_, _) = p.ty() else {
                    return err(SP, format!("mismatched types: `{}` is not a reference", self.prog.tn(p.ty())));
                };
                if let Some(m) = self.ref_pat_mutability_err(*pm, p.ty()) {
                    return err(SP, m);
                }
                let (q, _) = self.pat_deref_once(p);
                self.pat_test(inner, q, fail)
            }
            Pat::Slice(_) => {
                // (an array's length is known: a pattern of another length is an error (E0527 / E0528))
                let mut at = p.ty();
                while let Ty::Ref(_, i) = at {
                    at = *i;
                }
                let (pre, rest, post) = slice_parts(pat);
                let fixed = (pre.len() + post.len()) as i64;
                if let Ty::Array(_, n) = at {
                    if rest.is_none() && fixed != n as i64 {
                        return err(SP, format!("pattern requires {fixed} elements but array has {n} (E0527)"));
                    }
                    if rest.is_some() && fixed > n as i64 {
                        return err(SP, format!("pattern requires at least {fixed} elements but array has {n} (E0528)"));
                    }
                }
                let (base, len, elem, _) = self.slice_scrutinee(p, SP)?;
                let c = if rest.is_some() {
                    self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThanOrEqual, len, fixed)
                } else {
                    self.b.ins().icmp_imm_u(IntCC::Equal, len, fixed)
                };
                self.require(c, fail);
                for (q, sub) in self.slice_elems(base, len, elem, &pre, &post) {
                    self.pat_test(sub, q, fail)?;
                }
                Ok(())
            }
            Pat::Or(cases, _) => {
                let ok = self.b.create_block();
                let n = cases.len();
                for (i, case) in cases.iter().enumerate() {
                    let nf = if i + 1 == n { fail } else { self.b.create_block() };
                    self.pat_test(case, p, nf)?;
                    self.b.ins().jump(ok, &[]);
                    if i + 1 != n {
                        self.b.switch_to_block(nf);
                    }
                }
                self.b.switch_to_block(ok);
                Ok(())
            }
            // バイト列のパターン (`match w { b"pub" => .. }`、w: &[u8] / &[u8; N]): 長さと中身で比べる
            Pat::Lit(l) if matches!(&**l, Expr::Lit(t, _) if t.starts_with("b\"") || t.starts_with("br\"") || t.starts_with("br#")) => {
                let Expr::Lit(text, _) = &**l else { unreachable!() };
                let Some(Lit::ByteStr(bs)) = lit::lit(text) else { return err(expr_start(l), "invalid byte string literal") };
                // (the program's: a literal of a reference's type takes no reference off (rustc's match ergonomics), so a
                // `&&[u8]` or a `&mut [u8; N]` is another type (E0308))
                if self.user_code && !matches!(p.ty(), Ty::Ref(false, Ty::Slice(Ty::U8) | Ty::Array(Ty::U8, _))) {
                    return err(SP, format!("mismatched types: expected `{}`, found `&[u8; {}]`", self.prog.tn(p.ty()), bs.len()));
                }
                let mut p = p;
                // (&&[u8] などは 1 段ずつ外し、&[u8] / &[u8; N] で止める)
                while let Ty::Ref(_, i) = p.ty() {
                    if matches!(i, Ty::Slice(_) | Ty::Array(..)) {
                        break;
                    }
                    let (v, _) = self.read(p);
                    p = Place::Mem(v.unwrap(), 0, *i);
                }
                let u8s = Ty::Ref(false, intern(Ty::Slice(intern(Ty::U8))));
                let fat = match p.ty() {
                    Ty::Ref(_, Ty::Slice(Ty::U8)) => self.read(p).0.unwrap(),
                    Ty::Ref(_, Ty::Array(Ty::U8, n)) => {
                        let (v, _) = self.read(p);
                        let n = self.b.ins().iconst(types::I64, *n as i64);
                        self.make_fat_v(v.unwrap(), n)
                    }
                    t => return err(SP, format!("mismatched types: expected `{}`, found `&[u8]`", self.prog.tn(t))),
                };
                let (c, _) = self.lit(text, None)?;
                let n = self.b.ins().iconst(types::I64, bs.len() as i64);
                let cf = self.make_fat_v(c.unwrap(), n);
                let cond = self.eq_at(fat, cf, u8s, SP)?;
                self.require(cond, fail);
                Ok(())
            }
            // 文字列のパターン (`match s { "add" => .. }`): &str (と &&str) の中身で比べる
            Pat::Lit(l) if matches!(&**l, Expr::Lit(t, _) if t.starts_with('"') || t.starts_with("r\"") || t.starts_with("r#")) => {
                let Expr::Lit(text, _) = &**l else { unreachable!() };
                let sref = Ty::Ref(false, intern(Ty::Str));
                // (the program's: no reference is taken off a `&&str` (E0308), as for a byte string)
                if self.user_code && matches!(p.ty(), Ty::Ref(_, Ty::Ref(..))) {
                    return err(SP, format!("mismatched types: expected `{}`, found `&str`", self.prog.tn(p.ty())));
                }
                let mut p = p;
                while let Ty::Ref(_, i) = p.ty() {
                    if p.ty() == sref || *i == Ty::Str {
                        break;
                    }
                    let (v, _) = self.read(p);
                    p = Place::Mem(v.unwrap(), 0, *i);
                }
                if !matches!(p.ty(), Ty::Ref(_, Ty::Str)) {
                    return err(SP, format!("mismatched types: expected `{}`, found `&str`", self.prog.tn(p.ty())));
                }
                let (v, _) = self.read(p);
                let (c, _) = self.lit(text, Some(sref))?;
                let cond = self.eq_at(v.unwrap(), c.unwrap(), sref, SP)?;
                self.require(cond, fail);
                Ok(())
            }
            Pat::Lit(l) if matches!(&**l, Expr::Macro(path, ..) if path.literal_macro_name().is_some()) => {
                let Expr::Macro(path, group, span) = &**l else { unreachable!() };
                let text = lit_macro_text(path.literal_macro_name().unwrap(), group).map_err(|e| self.at(span.start, e))?;
                let literal = Pat::Lit(Box::new(Expr::Lit(format!("{text:?}"), span.start)));
                self.pat_test(&literal, p, fail)
            }
            _ => {
                // Like an unqualified constant, a qualified constant pattern
                // compares the scrutinee with the value without destructuring it.
                let p = if matches!(pat, Pat::Lit(e) if matches!(e.as_ref(), Expr::Path(Some(_), _))) {
                    p
                } else {
                    self.pat_deref(p, BindMode::Move).0
                };
                let t = p.ty();
                match pat {
                    Pat::Lit(l) => {
                        let (v, _) = self.read(p);
                        // (負のリテラル `-1` は式として評価する)
                        let (c, ct) = match &**l {
                            Expr::Lit(text, _) => self.lit(text, Some(t))?,
                            e => self.expr(e, Some(t))?,
                        };
                        self.same(SP, ct, t)?;
                        // (`NAN => ..` of `const NAN: f64 = f64::NAN;`: a NaN equals no value)
                        if t.is_float() && self.user_code && c.is_some_and(|c| self.b.is_nan_const(c)) {
                            return Err(self.at(crate::parse::expr_pos(l), "cannot use NaN in patterns".into()));
                        }
                        if !(t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char)) {
                            // (a constant through a qualified path, `<() as Foo<'static>>::C` of an `Option<..>`: of
                            // any type a constant pattern can have, as one named by a plain path)
                            if !matches!(&**l, Expr::Path(Some(_), _)) {
                                return err(SP, "literal patterns need an integer, float, char, bool or string");
                            }
                            let name = match &**l { Expr::Path(_, path) => path.segs.last().map(|s| s.name.clone()).unwrap_or_default(), _ => String::new() };
                            // (`<Defaulted as AssocConst>::SOME` of an impl that leaves it to the trait: the trait's
                            // default, when no impl of the trait gives the const)
                            let default = || match &**l {
                                Expr::Path(Some(_), path) if let [.., tr, member] = path.segs.as_slice() => {
                                    let own = format!(" as {}::{}", tr.name, member.name);
                                    self.prog.const_index.get(&format!("{}::{}", tr.name, member.name)).copied()
                                        .filter(|_| !self.prog.const_index.keys().any(|k| k.ends_with(&own)))
                                }
                                _ => None,
                            };
                            let initializer = self.const_of(l).or_else(default).map(|ci| self.prog.consts[ci as usize].expr.as_str());
                            self.validate_const_pattern(ct, &name, initializer)?;
                        }
                        let cond = self.eq_at(v.unwrap(), c.unwrap(), t, SP)?;
                        self.require(cond, fail);
                        Ok(())
                    }
                    Pat::Range(start, end, inclusive) => {
                        // (`1.0..=2.0` of an f64: the float's ordered comparisons, which a NaN fails)
                        if t.is_float() {
                            let lo = start.as_deref().map(|e| self.pat_const(e, t)).transpose()?;
                            let hi = end.as_deref().map(|e| self.pat_const(e, t)).transpose()?;
                            // (`NAN..=1.0` of `const NAN: f64 = f64::NAN;`: no value is in such a range)
                            for (e, c) in [(start, lo), (end, hi)] {
                                if let (Some(e), Some(c)) = (e.as_deref(), c) && self.user_code && self.b.is_nan_const(c) {
                                    return Err(self.at(crate::parse::expr_pos(e), "cannot use NaN in patterns".into()));
                                }
                            }
                            let (v, _) = self.read(p);
                            let v = v.unwrap();
                            if let Some(lo) = lo {
                                let c = self.b.ins().fcmp(crate::ir::FloatCC::GreaterThanOrEqual, v, lo);
                                self.require(c, fail);
                            }
                            if let Some(hi) = hi {
                                let cc = if *inclusive { crate::ir::FloatCC::LessThanOrEqual } else { crate::ir::FloatCC::LessThan };
                                let c = self.b.ins().fcmp(cc, v, hi);
                                self.require(c, fail);
                            }
                            return Ok(());
                        }
                        if !(t.is_int() || t == Ty::Char) {
                            // (`[..9, 99..100, _]` of a `[Range<i32>; 3]`: an integer or char literal's end against
                            // another type, E0308 at the end)
                            let end_lit = start.as_deref().or(end.as_deref()).and_then(|e| match e {
                                Expr::Lit(text, at) if text.starts_with('\'') => Some(("`char`", *at)),
                                Expr::Lit(text, at) if text.starts_with(|c: char| c.is_ascii_digit()) && !text.contains('.') && !text.ends_with("f32") && !text.ends_with("f64") => Some(("integer", *at)),
                                _ => None,
                            });
                            if self.user_code && !t.is_float() && let Some((found, at)) = end_lit {
                                return Err(self.at(at, format!("mismatched types: expected `{}`, found {found}", self.prog.tn(t))));
                            }
                            return err(SP, "range patterns need an integer or char");
                        }
                        let lo = start.as_deref().map(|e| self.pat_const(e, t)).transpose()?;
                        let hi = end.as_deref().map(|e| self.pat_const(e, t)).transpose()?;
                        if self.user_code && let (Some(start), Some(end)) = (start.as_deref(), end.as_deref())
                            && let Some(order) = self.range_pattern_order(start, end, t)
                        {
                            let pos = crate::parse::expr_pos(start);
                            if *inclusive && order.is_gt() {
                                return Err(self.at(pos, "lower bound for range pattern must be less than or equal to upper bound (E0030)".into()));
                            }
                            if !*inclusive && !order.is_lt() {
                                return Err(self.at(pos, "lower bound for range pattern must be less than upper bound (E0579)".into()));
                            }
                        }
                        let (v, _) = self.read(p);
                        let v = v.unwrap();
                        let s = t.signed();
                        if let Some(lo) = lo {
                            let cc = if s { IntCC::SignedGreaterThanOrEqual } else { IntCC::UnsignedGreaterThanOrEqual };
                            let c = self.b.ins().icmp(cc, v, lo);
                            self.require(c, fail);
                        }
                        if let Some(hi) = hi {
                            let cc = match (*inclusive, s) {
                                (true, true) => IntCC::SignedLessThanOrEqual,
                                (true, false) => IntCC::UnsignedLessThanOrEqual,
                                (_, true) => IntCC::SignedLessThan,
                                (_, false) => IntCC::UnsignedLessThan,
                            };
                            let c = self.b.ins().icmp(cc, v, hi);
                            self.require(c, fail);
                        }
                        Ok(())
                    }
                    Pat::Path(path) => {
                        let Some((sid, vi)) = self.variant_on(path, t) else {
                            return err(SP, self.no_variant_msg(path));
                        };
                        // (E0533: `E::V` of a tuple or struct variant, which a path pattern cannot be)
                        if self.user_code {
                            let kind = self.prog.structs[sid as usize].variants.get(vi).map(|v| v.kind);
                            if let Some(k @ (crate::types::VariantKind::Tuple | crate::types::VariantKind::Struct)) = kind {
                                return Err(self.unit_pat_err(path, k));
                            }
                        }
                        self.variant_turbofish(path, sid)?;
                        self.test_variant(p, sid, vi, SP, fail)
                    }
                    Pat::TupleStruct(path, elems) => {
                        let on = self.variant_on(path, t);
                        let fields = match on {
                            Some((sid, vi)) => {
                                self.tuple_pat_of_variant(path, sid, vi)?;
                                self.variant_turbofish(path, sid)?;
                                self.test_variant(p, sid, vi, SP, fail)?;
                                self.prog.structs[sid as usize].variants[vi].fields.clone()
                            }
                            None => self.tuple_struct_fields(path, t, SP)?,
                        };
                        for (fi, sub) in Self::tuple_fields(elems.iter(), fields.len(), SP).map_err(|m| self.at(path.pos, e0023(m, on.is_some())))? {
                            let (_, fty, off) = fields[fi];
                            let fp = self.field_place(p, fty, off)?;
                            self.pat_test(sub, fp, fail)?;
                        }
                        Ok(())
                    }
                    Pat::Tuple(elems) => {
                        let fields = self.tuple_pat_fields(p, elems, SP)?;
                        for (fi, sub) in Self::tuple_fields(elems.iter(), fields.len(), SP)? {
                            let (_, fty, off) = fields[fi];
                            let fp = self.field_place(p, fty, off)?;
                            self.pat_test(sub, fp, fail)?;
                        }
                        Ok(())
                    }
                    Pat::Struct(..) => {
                        let fields = self.struct_pat_fields(pat, p, Some(fail))?;
                        for (_, sub, fp) in fields {
                            self.pat_test(sub, fp, fail)?;
                        }
                        Ok(())
                    }
                    _ => err(SP, "unsupported pattern"),
                }
            }
        }
    }

    /// struct パターン (`P(a, b)` / `S { .. }`) のフィールド。match 対象の型 t のインスタンスで引く
    /// The struct a pattern's path names, with or without a turbofish (`Foo::<'static> { field }`: the value's type
    /// gives the instance, the region check the lifetimes)
    pub(crate) fn pat_struct_by(&self, path: &Path) -> Option<u32> {
        self.prog.struct_by_p(&PPath::of(path), self.self_sid).or_else(|| {
            let (pp, targs) = self.turbofish_split(path);
            targs.and_then(|_| self.prog.struct_by_p(&pp, self.self_sid))
        })
        .or_else(|| self.alias_struct_instance(path))
    }

    pub(crate) fn tuple_struct_fields(&self, path: &Path, t: Ty, span: Sp) -> R<Vec<(String, Ty, u32)>> {
        let Some(sid) = self.pat_struct_by(path) else {
            return err(span, self.no_variant_msg(path));
        };
        // (`S::<u16>(_)` matching an `S<u8>`: the turbofish's arguments are the value's)
        if let (Some(args), Ty::Struct(_)) = (self.turbofish_split(path).1, t) {
            if self.alias_struct_instance(path).is_none() && !args.is_empty() && args.iter().any(|a| matches!(a, crate::parse::GArg::Ty(_))) && self.prog.struct_by_p(&PPath::of(path), self.self_sid).is_none() {
                let ts = self.turbofish_targs(sid, args)?;
                let n = self.prog.structs[self.prog.base_of(sid) as usize].generics.len();
                if ts.len() != n {
                    return err(span, format!("struct takes {n} generic arguments but {} were supplied (E0107)", ts.len()));
                }
                self.turbofish_vs_expected(sid, &ts, Some(t))?;
            }
        }
        // (through an alias to an instance, `Vector3u { v }` of `type Vector3u = Vector3<u16>`: that instance)
        if let Ty::Struct(x) = t && x != sid && self.prog.structs[sid as usize].args.iter().all(|&a| !self.prog.has_param(a))
            && !self.prog.has_param(t) && self.prog.struct_by_p(&PPath::of(path), self.self_sid).is_none() && self.alias_struct_instance(path) == Some(sid)
        {
            return Err(self.at(path.pos, format!("mismatched types: expected `{}`, found `{}`", self.prog.tn(t), self.prog.tn(Ty::Struct(sid)))));
        }
        match t {
            Ty::Struct(x) if self.prog.base_of(x) == self.prog.base_of(sid) => Ok(self.prog.structs[x as usize].fields.clone()),
            // (at the pattern's path: a sub-pattern `Tau { t: x }` on its own line is where rustc points)
            _ => Err(self.at(path.pos, format!("mismatched types: expected `{}`, found `{}`", self.prog.tn(t), self.prog.structs[sid as usize].name))),
        }
    }

    /// タプルパターンのフィールド (match 対象はタプルのインスタンス)
    pub(crate) fn tuple_pat_fields(&self, p: Place, pattern: &[Pat], span: Sp) -> R<Vec<(String, Ty, u32)>> {
        match p.ty() {
            Ty::Struct(x) if self.prog.is_tuple(x) => Ok(self.prog.structs[x as usize].fields.clone()),
            Ty::Unit if matches!(pattern, [] | [Pat::Rest]) => Ok(vec![]),
            // (`let () = x;`: rustc's words, the pattern's type `()` against the value's. In a placeholder instance a
            // parameter's type is never `()` (`let () = y;` of `y: impl FnOnce(..)`, impl-trait/apit/
            // arg-position-impl-trait-too-long.rs))
            t if pattern.is_empty() => {
                // (a placeholder, an `impl Trait` argument's too, or a reference to one: never `()` whatever the
                // instance is, the solver's mark. A projection of one is left to its uses)
                let placeholder = matches!(self.strip_refs(t), Ty::Struct(s) if self.prog.structs[s as usize].placeholder.is_some());
                if placeholder {
                    return err(span, format!("mismatched types: expected `{}`, found `()` {}", crate::traits::display_ty(self.prog, t), super::RIGID_ASSOC_MISMATCH));
                }
                err(span, format!("mismatched types: expected `{}`, found `()`", self.prog.tn(t)))
            }
            t => err(span, format!("mismatched types: expected a tuple of {} elements, found `{}`", pattern.len(), self.prog.tn(t))),
        }
    }

    pub(crate) fn pat_deref_once(&mut self, p: Place) -> (Place, bool) {
        match p {
            Place::Var(v, Ty::Ref(m, i)) => (Place::Mem(self.b.use_var(v), 0, *i), m),
            // (a `&[T]` / `&str` / `&Foo<[T]>` in memory is the (pointer, length) pair itself: the place of the
            // unsized value is that pair)
            Place::Mem(a, o, Ty::Ref(m, i)) if i.is_unsized() => (Place::Mem(a, o, *i), m),
            Place::Mem(a, o, Ty::Ref(m, i)) => (Place::Mem(self.load_pointer_word(a, o), 0, *i), m),
            p => (p, false),
        }
    }

    /// Field indices, subpatterns, and places for `S { a, b: p, .. }` or `E::V { a, .. }`.
    fn struct_pat_fields<'e>(&mut self, ps: &'e Pat, p: Place, fail: Option<Block>) -> R<Vec<(usize, &'e Pat, Place)>> {
        let Pat::Struct(path, pfields, has_rest) = ps else {
            return err(SP, "internal: struct_pat_fields on a non-struct pattern");
        };
        if matches!(p.ty(), Ty::Box(_)) {
            self.check_box_pattern_fields(path, pfields)?;
            if *has_rest && pfields.is_empty() && path.segs.last().is_some_and(|s| s.name == "Box") {
                return Ok(vec![]);
            }
        }
        let mut variant = false;
        let fields: Vec<(String, Ty, u32)> = if let Some((sid, vi)) = self.variant_on_record(path, p.ty()) {
            if let Some(fail) = fail {
                self.test_variant(p, sid, vi, SP, fail)?;
            }
            variant = self.prog.structs[sid as usize].is_enum;
            self.prog.structs[sid as usize].variants[vi].fields.clone()
        } else if let Ty::Struct(owner) = p.ty()
            && (matches!(path.segs.as_slice(), [segment] if self.prog.aliases.contains_key(&segment.name))
                || !path.global && matches!(path.segs.as_slice(), [param, _]
                    if param.args.is_empty() && self.env.params.iter().any(|(name, _)| *name == param.name)))
        {
            let actual = Ty::Struct(owner);
            let (template, count) = match self.prog.generic_record_alias(path, &self.env, self.edition()).transpose()
                .map_err(|message| self.at(path.pos, message))?
            {
                Some(alias) => alias,
                None => {
                    let alias = self.parse_ty(&crate::parse::Ty::Path(None, path.clone()))?;
                    let Ty::Struct(id) = alias else { return err(path.pos, self.no_variant_msg(path)) };
                    (id, 0)
                }
            };
            if self.prog.structs[owner as usize].is_enum
                || !self.prog.match_ty_exact(Ty::Struct(template), actual, &mut vec![None; count])
            {
                return err(path.pos, format!("mismatched types: expected `{}`, found `{}`", self.prog.tn(actual), self.prog.tn(Ty::Struct(template))));
            }
            self.prog.structs[owner as usize].fields.clone()
        } else if self.pat_struct_by(path).is_some() {
            self.tuple_struct_fields(path, p.ty(), SP)?
        } else {
            return err(SP, "cannot find struct or variant");
        };
        let mut out = vec![];
        for (index, (fid, fpat)) in pfields.iter().enumerate() {
            let Some((field, &(_, fty, off))) = fields.iter().enumerate().find(|(_, f)| f.0 == *fid) else {
                // (E0026 at the field: its subpattern's line where it has one (`state: 0`), else the path's)
                let at = match fpat {
                    Pat::Lit(e) | Pat::Range(Some(e), ..) | Pat::Range(None, Some(e), _) => crate::parse::expr_pos(e),
                    q => crate::parse::pat_pos(q),
                };
                let at = if at.line == 0 { path.pos } else { at };
                let named: Vec<&str> = path.segs.iter().map(|s| s.name.as_str()).collect();
                let what = if variant { "variant" } else { "struct" };
                return Err(self.at(at, format!("{what} `{}` does not have a field named `{fid}` (E0026)", named.join("::"))));
            };
            if fid.as_bytes().first().is_some_and(u8::is_ascii_digit)
                && pfields[..index].iter().any(|(previous, _)| previous == fid)
            {
                return Err(self.at(path.pos, format!("field `{fid}` bound multiple times in the pattern (E0025)")));
            }
            out.push((field, fpat, self.field_place(p, fty, off)?));
        }
        // (a union's pattern names exactly one field, without `..`; matching the field reads it, which needs `unsafe`
        // (E0133), unless its pattern is `_` (or `_ | _`). The pattern's shape is the type check's, before E0133)
        let union = matches!(p.ty(), Ty::Struct(sid) if self.prog.unions.contains(&self.prog.structs[self.prog.base_of(sid) as usize].name));
        if union {
            if out.len() != 1 {
                return Err(self.at(path.pos, "union patterns should have exactly one field".into()));
            }
            if *has_rest {
                return Err(self.at(path.pos, "`..` cannot be used in union patterns".into()));
            }
            fn wild(p: &Pat) -> bool {
                match p {
                    Pat::Wild => true,
                    Pat::Or(ps, _) => ps.iter().all(wild),
                    _ => false,
                }
            }
            if self.unsafe_ok == 0 && self.user_code && !wild(out[0].1) {
                return Err(self.at(path.pos, "access to union field is unsafe and requires unsafe function or block (E0133)".into()));
            }
            return Ok(out);
        }
        if !*has_rest && out.len() != fields.len() {
            return err(SP, "pattern does not mention all fields (add `..`)");
        }
        Ok(out)
    }

    /// Box's tuple fields belong to the standard library and are private.
    pub(crate) fn check_box_pattern_fields(&self, path: &Path, fields: &[(String, Pat)]) -> R<()> {
        if path.segs.last().is_some_and(|s| s.name == "Box") && let Some((name, _)) = fields.first() {
            return Err(self.at(path.pos, format!("field `{name}` of struct `Box` is private (E0451)")));
        }
        Ok(())
    }

    /// n names the unit struct t is (no fields, no variants)
    /// A `&` pattern on a `&mut` value, or a `&mut` pattern on a `&` one: the types differ in mutability (E0308)
    fn ref_pat_mutability_err(&self, pat_mut: bool, t: Ty) -> Option<String> {
        let Ty::Ref(m, i) = t else { return None };
        if !self.user_code || m == pat_mut {
            return None;
        }
        let (want, found) = if m { ("&mut ", "&_") } else { ("&", "&mut _") };
        Some(format!("mismatched types: expected `{want}{}`, found `{found}` (types differ in mutability)", self.prog.tn(*i)))
    }

    /// Whether n names a unit struct of the program (`struct S;`, not generic)
    pub(crate) fn unit_struct_named(&self, n: &str) -> bool {
        !self.prog.unit_structs.is_empty() && self.prog.unit_structs.contains(n) && self.prog.struct_index.get(n).is_some_and(|&sid| self.prog.structs[sid as usize].generics.is_empty())
    }

    /// The unit struct a path pattern names (`m::Unit`, std's `fmt::Error`, which is the prelude's `__FmtError` as in
    /// expressions)
    fn unit_struct_path(&self, path: &Path) -> Option<u32> {
        let unit = |sid: u32| {
            let sd = &self.prog.structs[self.prog.base_of(sid) as usize];
            sd.fields.is_empty() && !sd.is_enum && !self.prog.is_tuple(sid)
        };
        self.pat_struct_by(path).filter(|&sid| unit(sid)).or_else(|| {
            let names: Vec<&str> = path.segs.iter().map(|s| s.name.as_str()).collect();
            let std_name = crate::types::std_unit_name(&names);
            (std_name != names[names.len() - 1]).then(|| self.prog.struct_index.get(std_name).copied()).flatten().filter(|&sid| unit(sid))
        })
    }

    pub(crate) fn unit_struct_pat(&self, n: &str, t: Ty) -> bool {
        let Ty::Struct(sid) = t else { return false };
        let sd = &self.prog.structs[self.prog.base_of(sid) as usize];
        sd.name == n && sd.fields.is_empty() && sd.variants.is_empty() && !self.prog.is_tuple(sid)
    }

    /// A bare name of a pattern that pat_bind takes for a unit variant, a constant or a unit struct, whatever the
    /// value's type: no binding
    fn pat_ident_names_item(&self, p: &Pat) -> bool {
        let Pat::Ident(false, false, n, None) = p else { return false };
        unit_variant_ident(self.prog, p).is_some()
            || const_lit_pat(self.prog, p).is_some()
            || ((self.prog.lower_consts || n.trim_start_matches('_').starts_with(|c: char| c.is_uppercase()))
                && self.prog.const_index.get(n.as_str()).is_some_and(|&ci| self.prog.consts[ci as usize].stat.is_none())
                && self.lookup(n).is_none())
            || self.prog.struct_by_p(&PPath::of(&path_of(n)), self.self_sid).is_some_and(|sid| {
                let sd = &self.prog.structs[sid as usize];
                !sd.is_enum && sd.fields.is_empty() && sd.variants.is_empty() && !self.prog.is_tuple(sid)
            })
    }

    /// Bare constants and unit constructors are patterns; binding annotations cannot
    /// introduce a variable with the same name. Tuple constructors and statics always
    /// conflict with a binding.
    pub(crate) fn shadowed_pattern_item(&self, pat: &Pat) -> Option<&'static str> {
        match pat {
            Pat::Ident(by_ref, mutable, name, sub) => {
                let explicit = *by_ref || *mutable || sub.is_some();
                if self.lookup(name).is_none() {
                    if let Some(&ci) = self.prog.const_index.get(name) {
                        let constant = &self.prog.consts[ci as usize];
                        if constant.item < self.prog.prelude_from {
                            if constant.stat.is_some() { return Some("statics"); }
                            if explicit { return Some("constants"); }
                        }
                    }
                    if let Some(&sid) = self.prog.struct_index.get(name)
                        && self.prog.struct_item.get(sid as usize).is_some_and(|&item| item < self.prog.prelude_from)
                    {
                        let definition = &self.prog.structs[sid as usize];
                        if !definition.is_enum && definition.fields.first().is_some_and(|field| field.0 == "0") {
                            return Some("tuple structs");
                        }
                        if explicit && self.unit_struct_pat(name, Ty::Struct(sid)) { return Some("unit structs"); }
                    }
                    if !self.prog.index.contains_key(name) && !self.prog.const_index.contains_key(name)
                        && let Some((sid, vi)) = self.prog.variant_by_name(name)
                    {
                        let definition = &self.prog.structs[sid as usize];
                        let in_scope = matches!((definition.name.as_str(), name.as_str()), ("Option", "Some" | "None") | ("Result", "Ok" | "Err"))
                            || self.prog.use_leaves.iter().any(|(owner, member)| owner == &definition.name && (member == "*" || member == name));
                        if in_scope {
                            match definition.variants[vi].kind {
                                crate::types::VariantKind::Unit if explicit => return Some("unit variants"),
                                crate::types::VariantKind::Tuple => return Some("tuple variants"),
                                _ => {}
                            }
                        }
                    }
                }
                sub.as_deref().and_then(|pat| self.shadowed_pattern_item(pat))
            }
            Pat::Tuple(pats) | Pat::TupleStruct(_, pats) | Pat::Slice(pats) | Pat::Or(pats, _) => {
                pats.iter().find_map(|pat| self.shadowed_pattern_item(pat))
            }
            Pat::Struct(_, fields, _) => fields.iter().find_map(|(_, pat)| self.shadowed_pattern_item(pat)),
            Pat::Ref(_, pat) => self.shadowed_pattern_item(pat),
            _ => None,
        }
    }

    /// E0408: the alternatives of each or-pattern in p bind the same names, checked as rustc's resolver does before
    /// any type (an or-pattern inside an alternative first, then the alternatives). The names p binds go to out,
    /// each once, in the order rustc's binding map has them
    pub(crate) fn or_pat_names(&self, p: &Pat, out: &mut Vec<(String, bool, bool)>) -> R<()> {
        match p {
            Pat::Ident(by_ref, mutable, n, sub) => {
                if !self.pat_ident_names_item(p) && !out.iter().any(|x| x.0 == *n) {
                    out.push((n.clone(), *by_ref, *mutable));
                }
                if let Some(s) = sub {
                    self.or_pat_names(s, out)?;
                }
            }
            Pat::Tuple(ps) | Pat::TupleStruct(_, ps) | Pat::Slice(ps) => {
                for q in ps {
                    self.or_pat_names(q, out)?;
                }
            }
            Pat::Struct(_, fs, _) => {
                for (_, q) in fs {
                    self.or_pat_names(q, out)?;
                }
            }
            Pat::Ref(_, q) => self.or_pat_names(q, out)?,
            Pat::Or(alts, at) => {
                let mut each = Vec::with_capacity(alts.len());
                for a in alts {
                    let mut v = vec![];
                    self.or_pat_names(a, &mut v)?;
                    each.push(v);
                }
                let mut missing = Vec::new();
                for (i, v) in each.iter().enumerate() {
                    let mut seen = std::collections::HashSet::new();
                    for (n, _, _) in each.iter().flatten() {
                        if !v.iter().any(|x| x.0 == *n) && seen.insert(n) {
                            let sp = at.get(i).copied().unwrap_or_default();
                            missing.push(self.at(sp, format!("variable `{n}` is not bound in all patterns (E0408)")));
                        }
                    }
                }
                if !missing.is_empty() { return Err(missing.join("\n")); }
                // E0409 compares the written modes before match
                // ergonomics makes two different bindings the same type.
                for (i, bindings) in each.iter().enumerate().skip(1) {
                    if let Some((name, _, _)) = bindings.iter().find(|b| !each[0].contains(b)) {
                        let sp = at.get(i).copied().unwrap_or_default();
                        return Err(self.at(sp, format!("variable `{name}` is bound inconsistently across alternatives (E0409)")));
                    }
                }
                for n in each.into_iter().flatten() {
                    if !out.contains(&n) {
                        out.push(n);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// 判定に通った後で、パターン中の名前を束縛する
    pub(crate) fn pat_bind(&mut self, pat: &Pat, p: Place, mode: BindMode) -> R<()> {
        // Destructuring assignments do not use the implicit dereference of a let or match pattern.
        if self.in_destructuring_assignment && matches!(p.ty(), Ty::Ref(..)) {
            let shape = match pat {
                Pat::Tuple(_) => Some("a tuple"),
                Pat::Slice(_) => Some("an array"),
                Pat::TupleStruct(..) => Some("a tuple struct or variant"),
                Pat::Struct(..) => Some("a struct or variant"),
                _ => None,
            };
            if let Some(shape) = shape {
                return err(SP, format!("mismatched types: expected `{}`, found {shape}", self.prog.tn(p.ty())));
            }
        }
        match pat {
            // (`let PhantomData::<(A, B)> = x`: a unit struct's turbofish names the type the value has)
            Pat::Path(path) if path.segs.last().is_some_and(|s| !s.args.is_empty()) && self.variant_on(path, p.ty()).is_none() => {
                // (`let G::<5> = &x;`: through the reference, as match ergonomics reads it)
                let (pd, _) = self.pat_deref(p, mode);
                if let Some(pt) = self.pat_turbofish_ty(path, pd.ty())? {
                    self.same(SP, pt, pd.ty())?;
                }
                Ok(())
            }
            Pat::Lit(e) if matches!(e.as_ref(), Expr::Path(Some(_), _)) => {
                self.rg_const_pattern(e);
                Ok(())
            }
            Pat::Wild | Pat::Rest | Pat::Lit(_) | Pat::Range(..) | Pat::Path(_) => Ok(()),
            Pat::Ident(..) if unit_variant_ident(self.prog, pat).is_some() => Ok(()),
            Pat::Ident(..) if const_lit_pat(self.prog, pat).is_some() => Ok(()),
            Pat::Ident(..) if self.const_pat_ok(pat, p.ty()) => Ok(()),
            // (a unit struct's name, of the value's type: a pattern that binds and moves nothing (`let Unit = *w;`
            // through a Deref, `let Unit = u;` before a use of u); through references too, by the default binding mode
            // (`let U = &U;`))
            Pat::Ident(false, false, n, None) if self.unit_struct_pat(n, self.strip_refs(p.ty())) => Ok(()),
            // (an aggregate constant, tested by pat_test: not a new name, so a nested match still compares with it)
            Pat::Ident(_, _, n, None)
                if self.user_code
                    && (self.prog.lower_consts || n.trim_start_matches('_').starts_with(|c: char| c.is_uppercase()))
                    && self.prog.const_index.get(n.as_str()).is_some_and(|&ci| self.prog.consts[ci as usize].stat.is_none())
                    && self.lookup(n).is_none() =>
            {
                Ok(())
            }
            // (the name of a unit struct is that struct, not a new name, for a value of another type too: `let Test = 1;`,
            // `let Thing { foo } = t;` with a `struct foo;` (E0308))
            Pat::Ident(false, false, n, None) if self.user_code && self.unit_struct_named(n) => {
                err(SP, format!("mismatched types: expected `{}`, found `{n}`", self.prog.tn(p.ty())))
            }
            Pat::Ident(by_ref, mutable, name, subpat) => {
                // (`x @ sub`: sub binds first, and what it binds is checked against x below (at_conflict))
                let inner = match subpat {
                    Some(sub) => {
                        self.at_binds.push(vec![]);
                        let r = self.pat_bind(sub, p, mode);
                        let inner = self.at_binds.pop().unwrap_or_default();
                        r?;
                        Some(inner)
                    }
                    None => None,
                };
                let name = name.clone();
                // (`mut x` where the default binding mode is by reference: by value again, before edition 2024
                // (`for (n, mut m) in &tups` moves out of the shared reference, E0507; `let (_, mut m) = &(1u8, 2u8);`
                // makes m a u8))
                if *by_ref && *mutable && matches!(mode, BindMode::Ref(false)) {
                    return Err(self.ref_mut_through_shared());
                }
                // (a binding by value of the default binding mode by reference, which `mut` resets (edition 2021))
                let reset = !*by_ref && matches!(mode, BindMode::Ref(_)) && *mutable && self.edition() < 2024;
                let mode = match mode {
                    _ if *by_ref => BindMode::Ref(*mutable),
                    BindMode::Ref(m) if *mutable && self.edition() < 2024 => {
                        // (a value that is not Copy is moved out of the reference the pattern matched through, a `&mut`
                        // too, which is_copy takes for Copy as it does every reference: `let (mut r,) = &(&mut n,);`)
                        if !borrowck::is_copy(self.prog, p.ty(), 0) || holds_mut_ref(self.prog, p.ty(), 0) {
                            let what = if m { "a mutable reference" } else { "a shared reference" };
                            let at = self.bk.scrut_place.as_ref().map(|x| x.1).filter(|s| s.line != 0).unwrap_or(SP);
                            return Err(self.at(at, format!("cannot move out of {what} (E0507)")));
                        }
                        BindMode::Move
                    }
                    m => m,
                };
                if inner.is_some() || !self.at_binds.is_empty() {
                    let kind = match mode {
                        BindMode::Move if borrowck::is_copy(self.prog, p.ty(), 0) && !holds_mut_ref(self.prog, p.ty(), 0) => AtBind::Copy,
                        BindMode::Move => AtBind::Move,
                        BindMode::Ref(m) => AtBind::Ref(m),
                    };
                    if let Some(inner) = &inner {
                        let whole = matches!(subpat.as_deref(), Some(Pat::Ident(..)));
                        // (the moves are the borrow check's (E0382), which code after a `return;` is not given to:
                        // rustc's check of the pattern holds there too)
                        if let Some(m) = at_conflict(&name, kind, inner, whole).filter(|m| !(self.dead_stmt && m.ends_with("(E0382)"))) {
                            return Err(self.at(self.at_pat_pos(), m));
                        }
                    }
                    if let Some(top) = self.at_binds.last_mut() {
                        top.extend(inner.unwrap_or_default());
                        top.push((kind, name.clone()));
                    }
                }
                // (a binding by value of an unsized place: `let &y = x;` with x: `&[u8]`, `for &mut s in v.chunks_mut(2)`
                // (E0277, iterators/explicit-deref-non-deref-type-15756), not the move out of the reference)
                if matches!(mode, BindMode::Move) && self.user_code && matches!(p.ty(), Ty::Str | Ty::Slice(_) | Ty::Dyn(_)) {
                    return Err(self.at(self.at_pat_pos(), unsized_value(self.prog, p.ty())));
                }
                match mode {
                    BindMode::Move => {
                        let (v, t) = self.read(p);
                        self.bk_pat_move(t, &name);
                        self.bk.mut_next = Some(*mutable);
                        let ob = self.owned_binds;
                        // (so reset, or under a `&` pattern, a Copy value holding references is copied out of the
                        // place the reference reaches: it holds what that place holds, not the loan of it (anyhow's
                        // `Linked { mut next }`; fancy-regex's `if let Some(&e) = self.map.get(&k)` of a map of
                        // `&'a Expr`, then `self.visit(e)`))
                        let mut restore = None;
                        if (reset || self.bk.pat_ref_depth > 0) && self.bk_on() && self.bk.level >= 2 && self.bk_ty(t) == (true, true) {
                            if let Some(bs) = self.bk.bind_srcs.clone().filter(|s| !s.is_empty()) {
                                let c = self.bk_copy_out_srcs(bs, t);
                                restore = Some(self.bk.bind_srcs.replace(vec![borrowck::Src::Local(c)]));
                            }
                        }
                        self.bind(name.clone(), t, v);
                        if let Some(old) = restore {
                            self.bk.bind_srcs = old;
                        }
                        // (a value that needs dropping, which bind owned: a part the pattern moved out of the place)
                        if self.owned_binds > ob {
                            self.pat_moved.push(match p {
                                Place::Mem(a, o, t) => (Some(a), o, t),
                                _ => (None, 0, t),
                            });
                        }
                        self.rg_pat_bind(&name, false);
                    }
                    BindMode::Ref(m) => {
                        // (a value not in memory (`let ref x = 0;`, a zero-sized one): a temporary holds it, as `&`
                        // of a value does)
                        let (addr, t) = match p {
                            Place::Mem(a, o, t) => (self.addr_plus(a, o), t),
                            Place::Zst(t) => (self.temp(t), t),
                            Place::Var(..) => {
                                let (v, t) = self.read(p);
                                let tmp = self.temp(t);
                                self.write(Place::Mem(tmp, 0, t), v);
                                (tmp, t)
                            }
                        };
                        let saved = self.bk_pat_ref(m, *by_ref);
                        // (the binding of `ref x` / `ref mut x`, or one by reference of the default binding mode, is not
                        // `mut` itself: `&mut x` of it is E0596)
                        self.bk.mut_next = Some(false);
                        self.bind(name.clone(), Ty::Ref(m, intern(t)), Some(addr));
                        self.bk.bind_srcs = saved;
                        if !*by_ref {
                            self.rg_pat_bind(&name, true);
                        } else {
                            // (`ref` / `ref mut`: a borrow of the part matched)
                            let pr = self.rg.pat_ref.take();
                            self.rg_pat_bind(&name, true);
                            self.rg.pat_ref = pr;
                        }
                    }
                }
                Ok(())
            }
            Pat::Ref(pm, inner) => {
                // (`let &x = 5u32;`, `fn f(&a: Foo)`: a reference's pattern on a value that is not one (E0308), as
                // pat_test says for a refutable one)
                let t = p.ty();
                if matches!(t, Ty::Struct(_) | Ty::Array(..) | Ty::Unit | Ty::Bool | Ty::Char | Ty::F32 | Ty::F64) || t.is_int() {
                    return err(SP, format!("mismatched types: expected `{}`, found `&_`", self.prog.tn(t)));
                }
                if let Some(m) = self.ref_pat_mutability_err(*pm, t) {
                    return err(SP, m);
                }
                let (q, _) = self.pat_deref_once(p);
                // (E0033: a reference's pattern on a reference to a trait object, `let &y = x` or `let &ref y = x` with
                // x: `&dyn Debug`; `&_` reads nothing)
                if self.user_code && matches!(q.ty(), Ty::Dyn(_)) && !matches!(**inner, Pat::Wild) {
                    return Err(self.at(self.at_pat_pos(), format!("type `{}` cannot be dereferenced (E0033)", crate::traits::display_ty(self.prog, t))));
                }
                let saved = self.bk_pat_proj(borrowck::ref_deref(*pm));
                let rs = (self.rg.pat.clone(), self.rg.pat_ref);
                self.rg_pat_align(q.ty());
                // (an explicit `&` pattern: what it binds is by value again)
                self.rg.pat_ref = None;
                self.bk.pat_ref_depth += 1;
                let r = self.pat_bind(inner, q, BindMode::Move);
                self.bk.pat_ref_depth -= 1;
                self.rg.pat = rs.0;
                self.rg.pat_ref = rs.1;
                self.bk.pat_path = saved;
                r
            }
            Pat::Or(cases, at) => {
                if !cases.iter().any(has_bindings) {
                    return Ok(());
                }
                // (E0408 of a `let`, an `if let`, a `for` ..; a match checks its arms before it lowers them)
                if self.user_code {
                    self.or_pat_names(pat, &mut vec![])?;
                }
                // (the bindings of `|` alternatives are not followed)
                self.rg.pat = None;
                // どの選択肢に合ったかを判定し直し、その選択肢で束縛した値を merge の引数で渡す
                let mut names = vec![];
                crate::ast_closure::pat_idents(&cases[0], &mut names);
                // A nested alternative may mention each binding many times.
                let mut unique = std::collections::HashSet::new();
                names.retain(|name| unique.insert(name.clone()));
                let merge = self.b.create_block();
                let mut tys: Option<Vec<(String, Ty)>> = None;
                let mut covered = false;
                for (k, case) in cases.iter().enumerate() {
                    let next = self.b.create_block();
                    self.pat_test(case, p, next)?;
                    let o0 = self.owned.len();
                    let ob = self.owned_binds;
                    self.scopes.push(vec![]);
                    // These locals only carry values to the merge block.
                    // Register drops there, once, for the actual bindings.
                    let before = (self.pat_moved.len(), self.pat_vars.len());
                    let param = self.parameter_owner.take();
                    let cleanup = self.cleanup_head.take();
                    let bound = self.pat_bind(case, p, mode);
                    self.cleanup_head = cleanup;
                    self.parameter_owner = param;
                    bound?;
                    // Still type-check unreachable alternatives, but their moves
                    // cannot affect which fields of the scrutinee survive.
                    if covered {
                        self.pat_moved.truncate(before.0);
                        self.pat_vars.truncate(before.1);
                    } else if k + 1 < cases.len() && self.pat_moved.len() > before.0 {
                        covered = self.coverage(&[case], p.ty()) == Some(None);
                    }
                    let mut vals = vec![];
                    let mut tl = vec![];
                    for n in &names {
                        if let Some((loc, t)) = self.lookup(n) {
                            if let Some(v) = self.loc_arg(loc, t) {
                                vals.push(v);
                            }
                            tl.push((n.clone(), t));
                        }
                    }
                    self.scopes.pop();
                    self.owned.truncate(o0);
                    self.owned_binds = ob;
                    match &tys {
                        None => {
                            for (_, t) in &tl {
                                if let Some(ct) = self.param_ty(*t) {
                                    self.b.append_block_param(merge, ct);
                                }
                            }
                            tys = Some(tl);
                        }
                        Some(t0) => {
                            // (E0308: a name has the first alternative's type in each; at the alternative, a binding
                            // having no position of its own)
                            if t0.len() != tl.len() {
                                // (at the alternative, as rustc: `Some(y) | None`)
                                let sp = [crate::parse::pat_pos(case), crate::parse::pat_pos(&cases[0])].into_iter().find(|s| s.line != 0).unwrap_or(SP);
                                return Err(self.at(sp, "`|` alternatives bind different types".to_string()));
                            }
                            if let Some((a, b)) = t0.iter().zip(tl.iter()).find(|(a, b)| a.1 != b.1) {
                                let (want, got) = (self.prog.tn(a.1), self.prog.tn(b.1));
                                let sp = Some(crate::parse::pat_pos(case)).filter(|s| s.line != 0).or_else(|| at.get(k).copied()).unwrap_or_default();
                                return Err(self.at(sp, format!("mismatched types: expected `{want}`, found `{got}`")));
                            }
                        }
                    }
                    let args: Vec<Value> = vals.into_iter().collect();
                    self.b.ins().jump(merge, &args);
                    self.b.switch_to_block(next);
                }
                self.b.ins().trap(TrapCode::unwrap_user(2));
                self.b.switch_to_block(merge);
                let params = self.b.block_params(merge).to_vec();
                let mut pi = params.into_iter();
                for (n, t) in tys.unwrap_or_default() {
                    let v = if self.param_ty(t).is_some() { pi.next() } else { None };
                    self.bind(n, t, v);
                }
                Ok(())
            }
            Pat::Slice(_) => {
                // (an array or a slice matched as a place: each element is a place of its own (`[_, _, x] = a` moves
                // a[2]; `[ref a, ..] = *s` borrows s's first); one through a reference is not tracked)
                let arr = matches!(p.ty(), Ty::Array(..) | Ty::Slice(_));
                let saved = if arr { self.bk.pat_path.clone() } else { self.bk.pat_path.take() };
                let rs = self.rg.pat.take();
                // (the elements' tree: the array's or the slice's, through the references matched)
                self.rg.pat_elem = rs.clone().and_then(|p| self.rg_slice_elem(p));
                let r = self.pat_bind_slice(pat, p, mode);
                self.rg.pat_elem = None;
                self.bk.pat_path = saved;
                self.rg.pat = rs;
                r
            }
            _ => self.pat_bind_rest(pat, p, mode),
        }
    }

    fn pat_bind_slice(&mut self, pat: &Pat, p: Place, mode: BindMode) -> R<()> {
        match pat {
            Pat::Slice(_) => {
                let (base, len, elem, rmode) = self.slice_scrutinee(p, SP)?;
                let mode = rmode.map(BindMode::Ref).unwrap_or(mode);
                let (pre, rest, post) = slice_parts(pat);
                let n = match p.ty() {
                    Ty::Array(_, n) if self.bk.pat_path.is_some() => Some(n as usize),
                    _ => None,
                };
                // (a slice's elements are counted from the pattern's ends, with the least length it needs (m): `[1;m]`,
                // `[-1;m]` (the last), as rustc's MIR does: `[_, ref mut b, ..]` and `[.., ref c, _, _]` may be one
                // element of a slice of 3)
                let slice = matches!(p.ty(), Ty::Slice(_)) && self.bk.pat_path.is_some();
                let m = pre.len() + post.len();
                for (k, (q, sub)) in self.slice_elems(base, len, elem, &pre, &post).into_iter().enumerate() {
                    // Preserve the original allocation and constant offsets
                    // so partial moves can drop the remaining elements.
                    let q = match p {
                        Place::Mem(addr, off, Ty::Array(_, count)) if count as usize >= m
                            && matches!(mode, BindMode::Move) => {
                            let index = if k < pre.len() { k } else { count as usize - m + k };
                            let step = self.prog.size_align(elem).0 as usize;
                            index.checked_mul(step).and_then(|n| i32::try_from(n).ok()).and_then(|n| off.checked_add(n))
                                .map_or(q, |offset| Place::Mem(addr, offset, elem))
                        }
                        _ => q,
                    };
                    self.rg.pat = self.rg.pat_elem.clone();
                    let name = match n {
                        Some(n) => Some(format!("[{}]", if k < pre.len() { k } else { n.wrapping_sub(m).wrapping_add(k) })),
                        None if slice && k < pre.len() => Some(format!("[{k};{m}]")),
                        None if slice => Some(format!("[-{};{m}]", m - k)),
                        None => None,
                    };
                    let saved = name.map(|f| self.bk_pat_proj(borrowck::Proj::Field(f)));
                    self.pat_bind(sub, q, mode)?;
                    if let Some(s) = saved {
                        self.bk.pat_path = s;
                    }
                }
                self.rg.pat = None;
                if let Some(Pat::Ident(by_ref, mutable, rname, _)) = rest {
                    let (es, _) = self.prog.size_align(elem);
                    // An array rest has a statically known size. Bind its
                    // place like a field, using a thin reference for ref
                    // bindings and transferring ownership for moves.
                    if let Ty::Array(_, count) = self.strip_refs(p.ty())
                        && let Some(k) = count.checked_sub(m as u32)
                    {
                        let at = Ty::Array(intern(elem), k);
                        let delta = pre.len() as i64 * es as i64;
                        let place = match p {
                            Place::Mem(a, off, Ty::Array(..)) if let Ok(offset) = i32::try_from(off as i64 + delta) => Place::Mem(a, offset, at),
                            _ => Place::Mem(self.b.ins().iadd_imm_s(base, delta), 0, at),
                        };
                        let old = if k == 0 { self.bk.pat_path.take() } else {
                            self.bk_pat_proj(borrowck::Proj::Field(format!("[{}..{}]", pre.len(), pre.len() + k as usize)))
                        };
                        self.rg.pat = self.rg.pat_elem.clone().map(|(_, tr)| (at, tr));
                        let before = self.pat_moved.len();
                        self.pat_bind(&Pat::Ident(*by_ref, *mutable, rname.clone(), None), place, mode)?;
                        self.bk.pat_path = old;
                        if self.pat_moved.len() > before && let Place::Mem(a, off, Ty::Array(..)) = p && k != count && es > 0 {
                            self.pat_moved.truncate(before);
                            // part_kids splits an array in halves. Record the
                            // covered subtrees so the remainder drops once.
                            let lo = pre.len() as u32;
                            let hi = lo + k;
                            let mut ranges = vec![(0, count)];
                            while let Some((i, len)) = ranges.pop() {
                                if i >= hi || i + len <= lo { continue; }
                                if i >= lo && i + len <= hi {
                                    let ty = if len == 1 { elem } else { Ty::Array(intern(elem), len) };
                                    self.pat_moved.push((Some(a), off + (i * es) as i32, ty));
                                } else {
                                    let half = len / 2;
                                    ranges.push((i + half, len - half));
                                    ranges.push((i, half));
                                }
                            }
                        }
                        return Ok(());
                    }
                    if *by_ref && *mutable && matches!(mode, BindMode::Ref(false)) {
                        return Err(self.ref_mut_through_shared());
                    }
                    if !*by_ref && matches!(mode, BindMode::Move) && rmode.is_none() && self.user_code && matches!(p.ty(), Ty::Slice(_)) {
                        return Err(self.at(self.at_pat_pos(), unsized_value(self.prog, p.ty())));
                    }
                    let start = self.b.ins().iadd_imm_s(base, pre.len() as i64 * es as i64);
                    let len_v = self.b.ins().iadd_imm_s(len, -((pre.len() + post.len()) as i64));
                    let fat = self.make_fat_v(start, len_v);
                    // (`ref mut tail @ ..` is `&mut [T]`; without `ref`, the mode the pattern is matched in)
                    let m = if *by_ref { *mutable } else { matches!(mode, BindMode::Ref(true)) };
                    // (`ref tail @ ..` of an array: a borrow of the elements between, which tail holds (`a[2] = 0` while
                    // it lives is E0506); of a slice: `[1..-2]`, the elements but the first and the last two)
                    let between = match n {
                        Some(n) if pre.len() < n.saturating_sub(post.len()) => Some(format!("[{}..{}]", pre.len(), n - post.len())),
                        None if slice => Some(format!("[{}..-{}]", pre.len(), post.len())),
                        _ => None,
                    };
                    let held = match (between, *by_ref) {
                        (Some(f), true) => {
                            let path = self.bk_pat_proj(borrowck::Proj::Field(f));
                            let srcs = self.bk_pat_ref(m, true);
                            Some((path, srcs))
                        }
                        _ => None,
                    };
                    self.bind(rname.clone(), Ty::Ref(m, intern(Ty::Slice(intern(elem)))), Some(fat));
                    // (in an `x @ sub`, how it binds, as pat_bind notes the other bindings (at_conflict): `ref mut a @
                    // [ref b @ ..]`)
                    let edition = self.edition();
                    if let Some(top) = self.at_binds.last_mut() {
                        // (`mut rest @ ..` where the default binding mode is by reference: by value again before
                        // edition 2024, as an identifier's binding is)
                        let kind = if *by_ref || (matches!(mode, BindMode::Ref(_)) && !(*mutable && edition < 2024)) {
                            AtBind::Ref(m)
                        } else if borrowck::is_copy(self.prog, elem, 0) && !holds_mut_ref(self.prog, elem, 0) {
                            AtBind::Copy
                        } else {
                            AtBind::Move
                        };
                        top.push((kind, rname.clone()));
                    }
                    if let Some((path, srcs)) = held {
                        self.bk.bind_srcs = srcs;
                        self.bk.pat_path = path;
                    }
                }
                Ok(())
            }
            _ => unreachable!(),
        }
    }

    fn pat_bind_rest(&mut self, pat: &Pat, p: Place, mode: BindMode) -> R<()> {
        match pat {
            Pat::TupleStruct(path, elems) => {
                let (p, mode) = self.pat_deref(p, mode);
                self.rg_pat_align(p.ty());
                self.rg_pat_lifetimes(path);
                let (fields, vname, rvi) = match self.variant_on(path, p.ty()) {
                    Some((sid, vi)) => {
                        if let Place::Mem(a, o, _) = p {
                            self.pat_vars.push((Some(a), o, sid, vi));
                        }
                        self.tuple_pat_of_variant(path, sid, vi)?;
                        let v = &self.prog.structs[sid as usize].variants[vi];
                        (v.fields.clone(), Some(v.name.clone()), Some(vi))
                    }
                    None => (self.tuple_struct_fields(path, p.ty(), SP)?, None, None),
                };
                let deref = matches!(mode, BindMode::Ref(_));
                for (fi, sub) in Self::tuple_fields(elems.iter(), fields.len(), SP).map_err(|m| self.at(path.pos, e0023(m, rvi.is_some())))? {
                    let (fname, fty, off) = fields[fi].clone();
                    let saved = self.bk_pat_field(deref, vname.as_deref(), &fname);
                    let rs = self.rg_pat_field(p.ty(), rvi, fi);
                    let fp = self.field_place(p, fty, off)?;
                    let r = self.pat_bind(sub, fp, mode);
                    self.rg.pat = rs.0;
                    self.rg.pat_ref = rs.1;
                    self.bk.pat_path = saved;
                    r?;
                }
                Ok(())
            }
            Pat::Tuple(elems) => {
                let (p, mode) = self.pat_deref(p, mode);
                self.rg_pat_align(p.ty());
                let fields = self.tuple_pat_fields(p, elems, SP)?;
                let deref = matches!(mode, BindMode::Ref(_));
                let first_receiver = self.bk.tuple_first_receiver.take();
                let field_sources = self.bk.bind_fields.take();
                for (fi, sub) in Self::tuple_fields(elems.iter(), fields.len(), SP)? {
                    let (fname, fty, off) = fields[fi].clone();
                    let saved = self.bk_pat_field(deref, None, &fname);
                    let rs = self.rg_pat_field(p.ty(), None, fi);
                    let fp = self.field_place(p, fty, off)?;
                    let sources_for_field = field_sources.as_ref().and_then(|sources| sources.get(fi));
                    let saved_sources = if !deref && let Some(sources) = sources_for_field {
                        Some(self.bk.bind_srcs.replace(sources.clone()))
                    } else if !deref && matches!(sub, Pat::Ident(false, _, _, None))
                        && let (Some((loan, free)), Some(sources)) = (&first_receiver, &mut self.bk.bind_srcs)
                        && free.contains(&fi)
                    {
                        let loan = *loan;
                        let saved = sources.clone();
                        sources.retain(|source| *source != borrowck::Src::Loan(loan));
                        Some(Some(saved))
                    } else {
                        None
                    };
                    let r = self.pat_bind(sub, fp, mode);
                    if let Some(sources) = saved_sources {
                        self.bk.bind_srcs = sources;
                    }
                    self.rg.pat = rs.0;
                    self.rg.pat_ref = rs.1;
                    self.bk.pat_path = saved;
                    r?;
                }
                Ok(())
            }
            Pat::Struct(spath, fps, _) => {
                self.check_record_name(spath)?;
                let (p, mode) = self.pat_deref(p, mode);
                self.rg_pat_align(p.ty());
                self.rg_pat_lifetimes(spath);
                let var = self.variant_on_record(spath, p.ty());
                if let (Some((sid, vi)), Place::Mem(a, o, _)) = (var, p) {
                    self.pat_vars.push((Some(a), o, sid, vi));
                }
                let vname = var.map(|(sid, vi)| self.prog.structs[sid as usize].variants[vi].name.clone());
                let deref = matches!(mode, BindMode::Ref(_));
                // (a union's field is marked, as an expression's is (borrowck::UNION_FIELD): a loan of `u.a` by
                // `U { a: ref x }` overlaps a write to `u.a` or `u.b`)
                let union = matches!(p.ty(), Ty::Struct(sid) if self.prog.unions.contains(&self.prog.structs[self.prog.base_of(sid) as usize].name));
                let track_fields = self.rg.pat.is_some() && !union && matches!(p.ty(), Ty::Struct(_));
                let saved_regions = if track_fields { None } else { self.rg.pat.take() };
                let r = (|| {
                    let parts = self.struct_pat_fields(pat, p, None)?;
                    for ((fname, _), (field, sub, fp)) in fps.iter().zip(parts) {
                        let uname = format!("{}{fname}", borrowck::UNION_FIELD);
                        let saved = self.bk_pat_field(deref, vname.as_deref(), if union { &uname } else { fname });
                        let regions = track_fields.then(|| self.rg_pat_field(p.ty(), var.map(|(_, vi)| vi), field));
                        let r = self.pat_bind(sub, fp, mode);
                        if let Some((tree, referent)) = regions {
                            self.rg.pat = tree;
                            self.rg.pat_ref = referent;
                        }
                        self.bk.pat_path = saved;
                        r?;
                    }
                    Ok(())
                })();
                if !track_fields {
                    self.rg.pat = saved_regions;
                }
                r
            }
            _ => err(SP, "unsupported pattern"),
        }
    }
}

/// Whether pattern p binds a name by `ref mut`
fn binds_ref_mut(p: &Pat) -> bool {
    match p {
        Pat::Ident(by_ref, m, _, sub) => (*by_ref && *m) || sub.as_deref().is_some_and(binds_ref_mut),
        Pat::Tuple(ps) | Pat::TupleStruct(_, ps) | Pat::Or(ps, _) | Pat::Slice(ps) => ps.iter().any(binds_ref_mut),
        Pat::Struct(_, fs, _) => fs.iter().any(|f| binds_ref_mut(&f.1)),
        Pat::Ref(_, q) => binds_ref_mut(q),
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// Drop
// ---------------------------------------------------------------------------
//
// - drop が要る型 ([`Program::needs_drop`]) の値を持つローカル変数・一時値は、所有者として
//   `owned` / `temps` に drop フラグ (スタック上の 1 byte) と一緒に登録する。
// - ムーブ (値としての読み出し・値で受ける self・move キャプチャ・値で束縛するパターン) でフラグを 0 にする。
//   A move out of a part of a local (a partial move) splits its flag into flags of its other parts, which are
//   dropped in its place (split_moved); what zustc does not split (such as what a Box holds) leaks.
// - スコープの終わり・return / break / continue / `?` で、フラグが 1 のものを登録と逆順に drop する。
// - drop 本体は `__exr_drop_in_place::<T>` のインスタンス (drop glue)。codegen が型ごとに
//   1 段だけ展開した本体を作り、入れ子の型は呼び出しにする (再帰的な型でも展開が止まる)。
// - panic では drop しない (unwind しない)。

impl Cx<'_> {
    pub(crate) fn needs_drop(&self, t: Ty) -> bool {
        self.prog.has_drop && self.prog.needs_drop(t)
    }

    pub(crate) fn new_flag(&mut self, initialized: bool) -> StackSlot {
        let ss = self.b.create_stack_slot(1, 1);
        // (入口のブロックは最初に作るブロック: Block(0))
        if self.b.current_block() != Some(Block(0)) {
            self.late_flags.push(ss);
        }
        let value = self.b.ins().iconst(types::I8, i64::from(initialized));
        self.b.ins().stack_store(value, ss, 0);
        ss
    }

    pub(crate) fn clear_flag(&mut self, flag: StackSlot) {
        let z = self.b.ins().iconst(types::I8, 0);
        self.b.ins().stack_store(z, flag, 0);
    }

    pub(crate) fn save_cleanup_head(&mut self) -> Option<Value> {
        if !self.prog.target.is_wasm()
            && let Some(&id) = self.prog.index.get("__exr_cleanup_head")
        {
            let f = self.fref(id, &self.prog.sigs[id as usize]);
            let call = self.b.ins().call(f, &[]);
            return self.b.inst_results(call).first().copied();
        }
        None
    }

    pub(crate) fn restore_cleanup_head(&mut self, head: Value) {
        if let Some(&id) = self.prog.index.get("__exr_cleanup_restore")
        {
            let f = self.fref(id, &self.prog.sigs[id as usize]);
            self.b.ins().call(f, &[head]);
        }
    }

    /// Link the drop glue and its flag into the current catch boundary.
    /// All records in this function are detached together at return.
    #[cold]
    pub(super) fn register_cleanup(&mut self, loc: Loc, ty: Ty, flag: StackSlot, off: i32) {
        self.register_cleanup_before(loc, ty, flag, off, None);
    }

    /// Partial moves create flags after the original local was initialized.
    /// Place their unwind records in the same order as normal scope exit.
    fn register_cleanup_before(&mut self, loc: Loc, ty: Ty, flag: StackSlot, off: i32, before: Option<StackSlot>) {
        let Some(&g) = self.prog.index.get(crate::prelude::DROP_GLUE) else { return };
        let data = match loc {
            Loc::Zst(_) => self.b.ins().iconst(PTR, self.prog.size_align(ty).1 as i64),
            Loc::Slot(_) | Loc::Ptr(_) => {
                let addr = self.loc_addr(loc).unwrap();
                self.addr_plus(addr, off)
            }
            Loc::Var(_) | Loc::ForTail(_) => return,
        };
        let (g, ty) = match ty {
            Ty::Slice(e) => {
                let Some(&helper) = self.prog.index.get("__exr_cleanup_slice") else { return };
                (helper, *e)
            }
            _ => (g, ty),
        };
        self.register_cleanup_callback(data, flag, before, g, ty);
    }

    fn register_cleanup_callback(&mut self, data: Value, flag: StackSlot, before: Option<StackSlot>, g: u32, ty: Ty) {
        let Some(&id) = self.prog.index.get("__exr_cleanup_push") else { return };
        let Ok(iid) = self.insts.lock().unwrap().request(self.prog, g, vec![ty]) else { return };
        self.requested.push(iid);
        let sig = self.insts.lock().unwrap().sig(self.prog, iid).clone();
        let dropper = self.fref(iid, &sig);
        let destroy = self.b.ins().func_addr(PTR, dropper);
        let slot = if before.is_some() {
            if let Some(&(_, slot)) = self.part_cleanups.iter().find(|&&(f, _)| f == flag) { slot }
            else {
                let slot = self.b.create_stack_slot(32, 8);
                self.part_cleanups.push((flag, slot));
                slot
            }
        } else { self.b.create_stack_slot(32, 8) };
        let node = self.b.ins().stack_addr(PTR, slot, 0);
        let active = self.b.ins().stack_addr(PTR, flag, 0);
        let push = self.fref(id, &self.prog.sigs[id as usize]);
        let next = match before {
            Some(slot) => self.b.ins().stack_addr(PTR, slot, 0),
            None => self.b.ins().iconst(PTR, 0),
        };
        // Outside a checkpointed function (e.g. generated drop glue)
        // keep the runtime lookup, as for an active but empty list.
        let head = self.cleanup_head.unwrap_or_else(|| self.b.ins().iconst(PTR, 0));
        self.b.ins().call(push, &[node, active, data, destroy, next, head]);
    }

    /// 今のスコープのローカル変数として所有する
    pub(crate) fn own_local(&mut self, loc: Loc, ty: Ty, initialized: bool) {
        if !self.needs_drop(ty) {
            return;
        }
        let flag = self.new_flag(initialized);
        if let Some(previous) = self.parameter_owner
            && let Some(index) = self.owned.iter().rposition(|o| o.flag == previous)
        {
            let depth = self.owned[index].depth;
            self.owned.insert(index + 1, Owned { loc, ty, flag, depth, off: 0, extendable: true });
            self.parameter_owner = Some(flag);
            if self.cleanup_head.is_some() { self.register_cleanup_before(loc, ty, flag, 0, Some(previous)); }
            return;
        }
        let depth = self.scopes.len() - 1;
        self.owned.push(Owned { loc, ty, flag, depth, off: 0, extendable: true });
        if self.cleanup_head.is_some() { self.register_cleanup(loc, ty, flag, 0); }
    }

    /// Own the unvisited elements until the current loop's scope exits.
    pub(crate) fn own_for_tail(&mut self, ptr: Value, len: Value, elem: Ty, heap: bool, capacity: Option<Value>) -> StackSlot {
        let tail = self.b.create_stack_slot(if capacity.is_some() { 40 } else { 32 }, 8);
        if let Some(n) = capacity {
            self.b.ins().stack_store(n, tail, FOR_TAIL_CAPACITY);
        }
        let zero = self.b.ins().iconst(PTR, 0);
        self.b.ins().stack_store(ptr, tail, 0);
        self.b.ins().stack_store(zero, tail, FOR_TAIL_START);
        self.b.ins().stack_store(len, tail, FOR_TAIL_END);
        self.b.ins().stack_store(if heap { ptr } else { zero }, tail, FOR_TAIL_ALLOCATION);
        if heap && !self.needs_drop(elem) {
            // (a buffer taken from a Vec of elements with no drop: only the buffer is freed)
            let flag = self.new_flag(true);
            let depth = self.scopes.len() - 1;
            self.owned.push(Owned { loc: Loc::ForTail(tail), ty: elem, flag, depth, off: 0, extendable: true });
        } else {
            self.own_local(Loc::ForTail(tail), elem, true);
        }
        tail
    }

    /// 一時値 v (集約型ならアドレス) を文の終わりまで所有する。drop が要らなければ None
    pub(crate) fn own_temp(&mut self, v: Value, ty: Ty) -> Option<StackSlot> {
        if !self.needs_drop(ty) {
            return None;
        }
        let loc = if ty.is_agg() {
            Loc::Ptr(v)
        } else {
            let ss = self.slot(ty);
            self.b.ins().stack_store(v, ss, 0);
            Loc::Slot(ss)
        };
        let flag = self.new_flag(true);
        self.temps.push(Owned { loc, ty, flag, depth: self.scopes.len(), off: 0, extendable: true });
        if self.cleanup_head.is_some() { self.register_cleanup(loc, ty, flag, 0); }
        Some(flag)
    }

    /// 0 で埋めた状態が「drop しても何もしない値」になる型か (Box は null、enum は判別値 0 のバリアント)。
    /// `impl Drop` を含む型は 0 にすると drop が走ってしまうので不可
    pub(crate) fn zeroable(&self, t: Ty) -> bool {
        match t {
            Ty::Box(_) => true,
            Ty::Array(e, _) => !self.needs_drop(*e) || self.zeroable(*e),
            Ty::Struct(sid) => {
                // (prelude の Vec / String / Rc / Arc は 0 (null の ptr、長さ 0) でも drop が何もしない。the threads' handles too:
                // a channel's ends (an Arc inside), a Thread and a JoinHandle check for null in their drops)
                let bname = &self.prog.structs[self.prog.base_of(sid) as usize].name;
                // (a Weak too: its drop takes a null pointer as it takes `Weak::new()`'s, there being no box)
                if matches!(bname.as_str(), "Vec" | "String" | "Rc" | "Arc" | "__RcWeak" | "__ArcWeak") {
                    return true;
                }
                if matches!(bname.as_str(), "__Sndr" | "__SyncSndr" | "__Rcvr__" | "Thread" | "JoinHandle") && self.prog.struct_item.get(self.prog.base_of(sid) as usize).is_some_and(|&i| i >= self.prog.prelude_from) {
                    return true;
                }
                if self.prog.drop_impls.contains(&self.prog.base_of(sid)) {
                    return false;
                }
                let sd = &self.prog.structs[sid as usize];
                let ok = |fs: &[(String, Ty, u32)]| fs.iter().all(|f| !self.needs_drop(f.1) || self.zeroable(f.1));
                // (zeros are None in an Option whose niche's None is 0, Some of a zeroed payload in another)
                let zeroed = match sd.niche {
                    Some((_, _, none, empty)) => i128::from(empty) ^ (none != 0) as i128,
                    None => 0,
                };
                if sd.is_enum { sd.variants.iter().find(|v| v.discr == zeroed).is_some_and(|v| ok(&v.fields)) } else { ok(&sd.fields) }
            }
            _ => !self.needs_drop(t),
        }
    }

    /// Empties the parts of the value of type t at dst that need dropping (t is zeroable): a struct's fields one by
    /// one, so that its other fields keep their values
    pub(crate) fn zero_drop_parts(&mut self, dst: Value, t: Ty) {
        if !self.needs_drop(t) {
            return;
        }
        if let Ty::Struct(sid) = t {
            let sd = &self.prog.structs[sid as usize];
            let bname = &self.prog.structs[self.prog.base_of(sid) as usize].name;
            // (an enum of one variant: its fields, so that a `Copy` one the closure uses keeps its value
            // (`let E::V(n, _) = e;`); the tag stays)
            let fields = if !sd.is_enum {
                Some(sd.fields.clone())
            } else if sd.variants.len() == 1 {
                Some(sd.variants[0].fields.clone())
            } else {
                None
            };
            // (the threads' handles whole: a Thread's or JoinHandle's pointer needs no drop of its own, but their drops
            // read it)
            let whole = matches!(bname.as_str(), "Vec" | "String" | "Rc" | "Arc" | "__RcWeak" | "__ArcWeak")
                || (matches!(bname.as_str(), "__Sndr" | "__SyncSndr" | "__Rcvr__" | "Thread" | "JoinHandle")
                    && self.prog.struct_item.get(self.prog.base_of(sid) as usize).is_some_and(|&i| i >= self.prog.prelude_from));
            if let (Some(fs), false) = (fields, whole) {
                for (_, ft, off) in fs {
                    let d = self.addr_plus(dst, off as i32);
                    self.zero_drop_parts(d, ft);
                }
                return;
            }
        }
        self.zero(dst, t);
    }

    pub(crate) fn zero(&mut self, dst: Value, t: Ty) {
        let (size, align) = self.prog.size_align(t);
        // The address of a packed field may have less alignment than its type.
        let align = if self.prog.packed.is_empty() { align } else { 1 };
        let mut offset = 0;
        for (width, ty) in [(8, types::I64), (4, types::I32), (2, types::I16), (1, types::I8)] {
            if width > align || size - offset < width {
                continue;
            }
            let zero = self.b.ins().iconst(ty, 0);
            while size - offset >= width {
                self.b.ins().store(mf(), zero, dst, offset as i32);
                offset += width;
            }
        }
    }

    /// prelude の Vec<T> のインスタンスなら (ptr のオフセット, len のオフセット, T)
    pub(crate) fn vec_fields(&self, sid: u32) -> Option<(u32, u32, Ty)> {
        let sd = &self.prog.structs[sid as usize];
        let b = sd.base?;
        if self.prog.structs[b as usize].name != "Vec" {
            return None;
        }
        let po = sd.fields.iter().find(|f| f.0 == "ptr")?.2;
        let lo = sd.fields.iter().find(|f| f.0 == "len")?.2;
        Some((po, lo, *sd.args.first()?))
    }

    /// `&Vec<T>` (アドレス a) → `&[T]`、`&String` → `&str` の fat pointer
    pub(crate) fn deref_to_slice(&mut self, a: Value, sid: u32, m: bool) -> Option<(Value, Ty)> {
        if let Some((po, lo, e)) = self.vec_fields(sid) {
            let p = self.load_pointer_word(a, po as i32);
            let n = self.load_pointer_word(a, lo as i32);
            // (a Vec or a String with no allocation has a null pointer, which an `Option<&[T]>` has for its None)
            let p = self.slice_non_null_data(p, e);
            return Some((self.make_fat_v(p, n), Ty::Ref(m, intern(Ty::Slice(intern(e))))));
        }
        let sd = &self.prog.structs[sid as usize];
        if sd.base.is_none() && sd.name == "String" {
            let (_, vt, vo) = sd.fields.iter().find(|f| f.0 == "vec")?.clone();
            let Ty::Struct(vs) = vt else { return None };
            let va = self.addr_plus_v(a, vo);
            let (fat, _) = self.deref_to_slice(va, vs, m)?;
            return Some((fat, Ty::Ref(m, intern(Ty::Str))));
        }
        // (a `Cow<str>` / `Cow<[T]>`: what its Deref gives, the text or the slice it borrows or owns; never `&mut`)
        let base = self.prog.base_of(sid);
        let bname = self.prog.structs[base as usize].name.clone();
        if !m && matches!(bname.as_str(), "__CowStr" | "Cow") && self.prog.index.contains_key(&format!("{bname}::deref")) {
            let targs = self.prog.structs[sid as usize].args.clone();
            let r = Ty::Ref(false, intern(Ty::Struct(sid)));
            let (v, t) = self.call_named(&format!("{bname}::deref"), targs, &[(a, r)], SP).ok()?;
            return Some((v?, t));
        }
        None
    }

    pub(crate) fn addr_plus_v(&mut self, a: Value, off: u32) -> Value {
        self.addr_plus(a, off as i32)
    }

    /// prelude の関数 (ジェネリックなら型引数 targs のインスタンス) を、評価済みの引数で呼ぶ
    /// 受け手の struct の型引数で impl のメソッド (`Rc::<T>::deref`) を値の引数で呼ぶ
    pub(crate) fn call_fn_vals(&mut self, id: u32, args: &[(Value, Ty)], span: Sp) -> R<V> {
        let targs = match args.first().map(|a| self.strip_refs(a.1)) {
            Some(t @ Ty::Struct(sid)) if !self.prog.sigs[id as usize].generics.is_empty() => {
                // (the impl's parameters from its self type matched against the receiver's: `impl<T, H> Deref for
                // W<H, T>` lists them in another order than W's arguments)
                let sig = &self.prog.sigs[id as usize];
                let mut sol = vec![None; sig.generics.len()];
                match sig.self_ty {
                    Some(st) if self.prog.match_ty(st, t, &mut sol) => {
                        if sol.contains(&None) {
                            self.solve_assoc_bounds(sig, &mut sol);
                        }
                        sol.into_iter().collect::<Option<Vec<Ty>>>().unwrap_or_else(|| self.prog.structs[sid as usize].args.clone())
                    }
                    _ => self.prog.structs[sid as usize].args.clone(),
                }
            }
            _ => vec![],
        };
        let name = self.prog.names[id as usize].clone();
        self.call_named(&name, targs, args, span)
    }

    pub(crate) fn call_named(&mut self, name: &str, targs: Vec<Ty>, args: &[(Value, Ty)], span: Sp) -> R<V> {
        let Some(&id) = self.prog.index.get(name) else {
            return err(span, format!("internal: `{name}` is missing from the prelude"));
        };
        self.call_id(id, targs, args, span)
    }

    // Compiler-generated calls can share a name with an earlier user trait impl.
    pub(crate) fn call_prelude_inherent(&mut self, name: &str, targs: Vec<Ty>, args: &[(Value, Ty)], span: Sp) -> R<V> {
        let is_prelude_inherent = |id: u32| {
            let id = id as usize;
            self.prog.item_of[id].is_some_and(|item| item >= self.prog.std_items_from)
                && self.prog.sigs[id].impl_trait.is_none()
        };
        let id = self.prog.index.get(name).copied().filter(|&id| is_prelude_inherent(id))
            .or_else(|| self.prog.overloads.get(name)?.iter().copied().find(|&id| is_prelude_inherent(id)));
        let Some(id) = id else {
            return err(span, format!("internal: `{name}` is missing from the prelude"));
        };
        self.call_id(id, targs, args, span)
    }

    fn call_id(&mut self, id: u32, targs: Vec<Ty>, args: &[(Value, Ty)], span: Sp) -> R<V> {
        let iid = self.request_call_instance(id, targs).or_else(|error| err(span, error))?;
        self.call_instance(iid, args, span)
    }

    pub(super) fn request_call_instance(&mut self, id: u32, targs: Vec<Ty>) -> R<u32> {
        if targs.is_empty() {
            return Ok(id);
        }
        let iid = self.insts.lock().unwrap().request(self.prog, id, targs)?;
        self.requested.push(iid);
        Ok(iid)
    }

    pub(super) fn call_instance(&mut self, iid: u32, args: &[(Value, Ty)], span: Sp) -> R<V> {
        let sig = self.insts.lock().unwrap().sig(self.prog, iid).clone();
        let mut cv = vec![];
        let sret = if is_sret(&sig) {
            let a = self.temp_fresh(sig.ret);
            cv.push(a);
            Some(a)
        } else {
            None
        };
        for (&(v, t), &pt) in args.iter().zip(&sig.params) {
            self.same(span, t, pt)?;
            self.push_arg(&mut cv, v, pt);
        }
        let f = self.fref(iid, &sig);
        let call = self.call_abi(f, &sig, &cv);
        if let Some(a) = sret {
            return Ok((Some(a), sig.ret));
        }
        let r = self.b.inst_results(call).first().copied();
        Ok((r, sig.ret))
    }

    /// 二項演算の被演算子。比較 (cmp) ならムーブせずに読み、一時値は所有する
    pub(crate) fn operand(&mut self, e: &Expr, hint: Option<Ty>, cmp: bool) -> R<V> {
        if !cmp {
            return self.expr(e, hint);
        }
        // `a[..2] == [1, 2]`: サイズ不定のスライスは参照で比べる (`[T]` の PartialEq の &self)
        if let Expr::Index(base, ix, _) = strip_paren(e)
            && (matches!(&**ix, Expr::Range(..)) || self.builtin_bound_pair_index(base, ix))
        {
            let r = self.keep_expr(Expr::Ref(false, Box::new(e.clone())));
            return self.expr(r, None);
        }
        // (`*a == *b` with a: &str / Box<str> / &[T] / Box<[T]>: the unsized places compared by reference too, as
        // `*self.sym == *other` (#315))
        if let Expr::Unary(op, x, _) = strip_paren(e) {
            if let (true, Some(xt @ (Ty::Ref(_, i @ (Ty::Str | Ty::Slice(_))) | Ty::Box(i @ (Ty::Str | Ty::Slice(_)))))) = (op == "*", self.peek(x)) {
                // (x no place, `*make_box() == *"abc"`: its value, the same pair as the reference; a Box of it is a
                // temporary of the statement, owned so that it is dropped at its end)
                if !is_place_expr(x) {
                    let (v, t) = self.expr(x, Some(xt))?;
                    let Some(v) = v else { return Ok((None, Ty::Never)) };
                    if matches!(t, Ty::Box(_)) {
                        self.own_temp(v, t);
                    }
                    return Ok((Some(v), Ty::Ref(false, i)));
                }
                let r = self.keep_expr(Expr::Ref(false, Box::new(e.clone())));
                return self.expr(r, Some(Ty::Ref(false, i)));
            }
            // Borrow an unsized Deref target through its place, including String's builtin `str` target.
            if op == "*" && (self.is_string_deref(e) || self.unsized_deref_method(x, self.bk.place_mut).is_some()) {
                let r = self.keep_expr(Expr::Ref(false, Box::new(e.clone())));
                return self.expr(r, None);
            }
        }
        // (`None` などローカル変数でない名前は値として評価する。static は場所: `X.clone()` / `X == Y` は借用で、
        // ムーブではない (jiff's `UTC.clone()` of a `static UTC: Abbreviation`))
        let non_local = matches!(strip_paren(e), Expr::Path(_, p)
            if ident_of(p).is_some_and(|id| self.lookup(id).is_none()
                && !self.prog.const_index.get(id).is_some_and(|&ci| self.prog.consts[ci as usize].stat.is_some())));
        if is_place_expr(e) && !non_local {
            let r = self.read_no_move(e)?;
            // A comparison borrows non-Copy operands, including those with no drop glue.
            // The other operand's type is only a coercion hint for a Copy value.
            if hint.is_none_or(|ty| ty == r.1) || !borrowck::is_copy(self.prog, r.1, 0) {
                return Ok(r);
            }
            return self.expr(e, hint);
        }
        let r = self.expr(e, hint)?;
        if let (Some(v), t) = r {
            if t != Ty::Never {
                self.own_temp(v, t);
            }
        }
        Ok(r)
    }

    pub(crate) fn strip_refs(&self, mut t: Ty) -> Ty {
        while let Ty::Ref(_, i) = t {
            t = *i;
        }
        t
    }

    /// 値を読むがムーブはしない (deref・呼び出しの対象など)
    pub(crate) fn read_no_move(&mut self, e: &Expr) -> R<V> {
        let se = strip_paren(e);
        if is_place_expr(e) && !(matches!(se, Expr::Path(..)) && (self.fn_item(se).is_some() || self.const_of(se).is_some())) {
            let from = self.bk_mark();
            let p = self.place(e)?;
            self.bk_deref_field(e, from);
            Ok(self.read(p))
        } else {
            self.expr(e, None)
        }
    }

    /// アドレス a にある一時値を所有する
    pub(crate) fn own_temp_at(&mut self, a: Value, ty: Ty) {
        if !self.needs_drop(ty) {
            return;
        }
        let flag = self.new_flag(true);
        self.temps.push(Owned { loc: Loc::Ptr(a), ty, flag, depth: self.scopes.len(), off: 0, extendable: true });
        if self.cleanup_head.is_some() { self.register_cleanup(Loc::Ptr(a), ty, flag, 0); }
    }

    /// Move a rendered string into the let's scope. Its address must also be available at joins.
    pub(crate) fn own_format_args_backing(&mut self, addr: Value, ty: Ty, depth: usize) -> Value {
        let slot = self.slot(ty);
        let dst = self.b.ins().stack_addr(PTR, slot, 0);
        self.copy(dst, addr, ty);
        if self.needs_drop(ty) {
            let flag = self.new_flag(true);
            let index = self.owned.partition_point(|owner| owner.depth <= depth);
            self.owned.insert(index, Owned { loc: Loc::Slot(slot), ty, flag, depth, off: 0, extendable: true });
        }
        dst
    }

    /// ローカル変数 (の場所) の drop フラグ
    pub(crate) fn flag_of_loc(&self, loc: Loc) -> Option<StackSlot> {
        // (not a part's (split_moved), which has its local's place)
        self.owned.iter().rev().find(|o| o.loc == loc && (self.parts.is_empty() || !self.parts.iter().any(|p| p.3 == o.flag))).map(|o| o.flag)
    }

    /// The local mark_moved moves out of (its place, type and drop flag), without touching its flag
    pub(crate) fn moved_root(&self, e: &Expr) -> Option<(Loc, Ty, StackSlot)> {
        let mut e = e;
        loop {
            match e {
                Expr::Paren(p) => e = p,
                Expr::Field(b, _, _) => e = b,
                Expr::Unary(op, x, _) if op == "*" => e = x,
                Expr::Path(_, p) => {
                    let (loc, t) = self.lookup(ident_of(p)?)?;
                    if matches!(t, Ty::Ref(..) | Ty::Ptr(..)) {
                        return None;
                    }
                    return self.flag_of_loc(loc).map(|f| (loc, t, f));
                }
                _ => return None,
            }
        }
    }

    /// Only a direct move out of an owned allocator-backed box leaves
    /// the allocation (and the allocator) in the original binding.
    pub(super) fn alloc_box_payload(&self, expr: &Expr) -> Option<(Loc, i32)> {
        let Expr::Unary(op, receiver, _) = strip_paren(expr) else { return None };
        if op != "*" { return None; }
        let Expr::Path(None, path) = strip_paren(receiver) else { return None };
        let (loc, Ty::Struct(sid)) = self.lookup(ident_of(path)?)? else { return None };
        let base = self.prog.base_of(sid);
        if !self.prog.is_prelude_struct(base) || self.prog.structs[base as usize].name != "__AllocBox" { return None; }
        let (_, offset) = self.prog.field(sid, "live")?;
        Some((loc, offset as i32))
    }

    /// A value was moved out of e (a local, or a field of one): the local is not dropped, or (a part of it moved out,
    /// split_moved) only its other parts are
    pub(crate) fn mark_moved(&mut self, e: &Expr) {
        let parts = self.rel_parts.take();
        if let Some((loc, offset)) = self.alloc_box_payload(e)
            && let Some(base) = self.loc_addr(loc)
        {
            let flag = self.addr_plus(base, offset);
            self.zero(flag, Ty::Bool);
            return;
        }
        // Moving the complete payload out of a boxed field clears the
        // field's ownership flag. A later write through the same box must
        // restore that flag without dropping the moved payload.
        let e = if parts.is_none() && let Expr::Unary(op, inner, _) = strip_paren(e)
            && op == "*" && matches!(strip_paren(inner), Expr::Field(..))
            && let Some((_, ty, _)) = self.moved_root(inner)
            && matches!(self.local_part(inner, ty), Some((_, Ty::Box(_), false)))
        {
            self.presplit_field(inner);
            inner.as_ref()
        } else { e };
        let e0 = e;
        let mut e = e;
        let mut via_field = false;
        loop {
            match e {
                Expr::Paren(p) => e = p,
                // 参照越しのフィールドからはムーブできない (Copy 以外は rustc が弾く)
                Expr::Field(b, _, _) => {
                    via_field = true;
                    e = b
                }
                // `*b` (b: Box<T>) から中身をムーブした: b も drop しない (Box の領域はリークする)
                Expr::Unary(op, x, _) if op == "*" => {
                    via_field = true;
                    e = x
                }
                Expr::Path(_, p) => {
                    let Some(id) = ident_of(p) else { return };
                    if let Some((loc, t)) = self.lookup(id) {
                        if matches!(t, Ty::Ref(..) | Ty::Ptr(..)) {
                            return;
                        }
                        // (Box の中身のフィールドをムーブしたときも Box ごとムーブ済みにする: 領域はリークする)
                        let _ = via_field;
                        if let Some(f) = self.flag_of_loc(loc) {
                            if !self.split_moved(e0, loc, t, f, parts) {
                                // (all of it moved: the flags of the parts an earlier move split out too)
                                self.clear_flag(f);
                                let pfs: Vec<StackSlot> = self.parts.iter().filter(|p| p.0 == f).map(|p| p.3).collect();
                                for pf in pfs {
                                    self.clear_flag(pf);
                                }
                            }
                        }
                    }
                    return;
                }
                _ => return,
            }
        }
    }

    fn variant_drop_holds_no_loans(&self, pat: &Pat, t: Ty) -> bool {
        if let Pat::Or(alternatives, _) = pat {
            return !alternatives.is_empty() && alternatives.iter().all(|pat| self.variant_drop_holds_no_loans(pat, t));
        }
        // A constant pattern compares against the value, rather than binding a variant directly.
        if const_ident_pat(self.prog, pat).is_some() {
            return false;
        }
        let Ty::Struct(sid) = t else { return false };
        let Some((owner, variant)) = self.pat_variant(pat, t) else { return false };
        if owner != sid || self.prog.impls.contains(&(self.prog.base_of(sid), "Drop".to_string())) {
            return false;
        }
        self.prog.structs[sid as usize].variants[variant].fields.iter().all(|(_, ty, _)| {
            !self.prog.has_param(*ty) && !borrowck::has_refs(self.prog, *ty, 0)
        })
    }

    /// The variant (enum, variant) a match arm's pattern names, if it names one: `None`, `E::A(..)`, `E::S { .. }`
    fn pat_variant(&self, pat: &Pat, t: Ty) -> Option<(u32, usize)> {
        match pat {
            Pat::Path(p) | Pat::TupleStruct(p, _) => self.variant_on(p, t),
            Pat::Struct(p, _, _) => self.variant_on_record(p, t),
            Pat::Ident(..) => self.variant_on(&unit_variant_ident(self.prog, pat)?, t),
            _ => None,
        }
    }

    /// At the end of an `if`'s then branch (of type tt): what the branch knows of the locals' variants (known_var),
    /// None when it diverges; known_var becomes kv0, what was known before it, for the else branch (a variant a match
    /// in the then branch found holds on that path only)
    pub(crate) fn branch_facts(&mut self, kv0: Vec<(StackSlot, u32, usize)>, tt: Ty) -> Option<Vec<(StackSlot, u32, usize)>> {
        let then = std::mem::replace(&mut self.known_var, kv0);
        (tt != Ty::Never).then_some(then)
    }

    /// After the else branch (of type et): what holds where the branches meet, what both know (one's alone when the
    /// other diverges)
    pub(crate) fn merge_facts(&mut self, then: Option<Vec<(StackSlot, u32, usize)>>, et: Ty) {
        match (then, et == Ty::Never) {
            (Some(t), true) => self.known_var = t,
            (Some(t), false) => self.known_var.retain(|k| t.contains(k)),
            (None, _) => {}
        }
    }

    /// A local e (or a part of it) is assigned or borrowed `&mut`: no variant is known of it any more (known_var)
    pub(crate) fn forget_variant(&mut self, e: &Expr) {
        let mut cur = strip_paren(e);
        while let Expr::Field(b, _, _) | Expr::Index(b, _, _) = cur {
            cur = strip_paren(b);
        }
        if let Some((_, _, f)) = self.moved_root(cur) {
            self.known_var.retain(|k| k.0 != f);
        }
    }

    /// An arm that was an alternative of an or-pattern (group g, match_): each name it binds has the type the group's
    /// first alternative gave it (E0308 at the alternative, as the or-pattern's own lowering reports it)
    #[cold]
    fn or_group_types(&mut self, g: u32, pat: &Pat, seen: &mut crate::fxhash::FxMap<u32, Vec<(String, Ty)>>) -> R<()> {
        let mut names = vec![];
        crate::ast_closure::pat_idents(pat, &mut names);
        let tl: Vec<(String, Ty)> = names.iter().filter_map(|n| self.lookup(n).map(|(_, t)| (n.clone(), t))).collect();
        let Some(t0) = seen.get(&g) else {
            seen.insert(g, tl);
            return Ok(());
        };
        if let Some((a, b)) = t0.iter().find_map(|a| tl.iter().find(|b| b.0 == a.0 && b.1 != a.1).map(|b| (a, b))) {
            let (want, got) = (self.prog.tn(a.1), self.prog.tn(b.1));
            let sp = Some(crate::parse::pat_pos(pat)).filter(|s| s.line != 0).unwrap_or_default();
            return Err(self.at(sp, format!("mismatched types: expected `{want}`, found `{got}`")));
        }
        Ok(())
    }

    /// The parts (offset in `place`, type) that the pattern bound after pat_moved's entry `from` moved out of, or None
    /// when one is not in place's memory (behind a reference or a Box)
    pub(crate) fn pat_parts(&mut self, place: Place, from: (usize, usize)) -> Option<PatParts> {
        let moved = self.pat_moved.split_off(from.0.min(self.pat_moved.len()));
        let vars = self.pat_vars.split_off(from.1.min(self.pat_vars.len()));
        let Place::Mem(a, o, _) = place else { return None };
        // (an or-pattern's alternatives each record their variant, `E::A(x, ..) | E::B(x, ..)`: which one matched is
        // known only at run time, so no part is split by one variant's layout; split_moved takes it as a whole move)
        let vars: Vec<_> = vars.into_iter().filter(|v| v.0 == Some(a)).map(|v| (v.1 - o, v.2, v.3)).collect();
        if vars.iter().any(|x| vars.iter().any(|y| x.0 == y.0 && x.1 == y.1 && x.2 != y.2)) {
            return None;
        }
        let parts = moved.into_iter().map(|(b, mo, t)| (b == Some(a)).then_some((mo - o, t))).collect::<Option<Vec<_>>>()?;
        Some((parts, vars))
    }

    /// A part of a local was moved out of (e: the local or a field of it, its parts: what a pattern moved out of e, or
    /// all of e): the local's flag (f) is split into flags of its other parts, which are dropped in its place, field
    /// by field, as rustc drops what a partial move leaves. False when it is not split (all of it moved; a local not in
    /// memory; a part through a Box): the caller clears f, and what is left is not dropped
    pub(crate) fn split_moved(&mut self, e: &Expr, loc: Loc, t: Ty, f: StackSlot, parts: Option<PatParts>) -> bool {
        if !matches!(loc, Loc::Slot(_) | Loc::Ptr(_)) || parts.is_none() && matches!(strip_paren(e), Expr::Path(..)) {
            return false;
        }
        let Some(depth) = self.owned.iter().rev().find(|o| o.flag == f).map(|o| o.depth) else { return false };
        let Some((off, pt, whole)) = self.local_part(e, t) else { return false };
        let mut vars = vec![];
        let moved: Vec<(i32, Ty)> = match parts {
            Some((v, vs)) => {
                vars = vs.into_iter().map(|(o, sid, vi)| (off + o, sid, vi)).collect();
                v.into_iter().map(|(o, k)| (off + o, k)).filter(|&(_, k)| self.needs_drop(k)).collect()
            }
            None if whole => return false,
            None => [(off, pt)].into_iter().filter(|&(_, k)| self.needs_drop(k)).collect(),
        };
        // (a part that needs no dropping: the local is dropped as before, what drops nothing of it included)
        if moved.is_empty() {
            return true;
        }
        if moved.iter().any(|&(o, k)| o == 0 && k == t) {
            return false;
        }
        if let Some(&(_, sid, vi)) = self.known_var.iter().find(|k| k.0 == f) {
            if vars.iter().any(|v| v.0 == 0 && v.1 == sid && v.2 != vi) {
                return false;
            }
        }
        self.part_vars = vars;
        // (not in a loop the local outlives, unless the flags of the parts are there from before it (presplit_loop):
        // code lowered before the split, which knows no flag the split makes, runs again after it on the next pass)
        if self.in_loop_since(depth) && !self.parts_ready(f, t, &moved, true) {
            self.part_vars.clear();
            return false;
        }
        self.split_part((f, loc, depth), f, 0, t, &moved, true);
        if matches!(t, Ty::Array(..)) && let Some(pos) = self.owned.iter().rposition(|o| o.flag == f) {
            let parts = &mut self.owned[pos + 1..];
            let len = parts.iter().take_while(|o| self.parts.iter().any(|p| p.0 == f && p.3 == o.flag)).count();
            // Scope exit pops these in reverse. Drop the remaining array
            // ranges from right to left, each range in index order.
            parts[..len].sort_by_key(|o| (moved.iter().filter(|(at, _)| *at < o.off).count(), std::cmp::Reverse(o.off)));
        }
        self.link_part_cleanups(f);
        self.part_vars.clear();
        true
    }

    /// Whether a loop entered after scope depth `depth` is being lowered (a local of that depth outlives its passes)
    fn in_loop_since(&self, depth: usize) -> bool {
        self.loops.iter().any(|l| !l.is_block && l.depth > depth)
    }

    /// Whether split_part of the local of type t whose flag is f, for moved, makes no flag that is not there yet
    fn parts_ready(&self, f: StackSlot, t: Ty, moved: &[(i32, Ty)], clear: bool) -> bool {
        let mut need = vec![];
        self.part_plan(f, 0, t, moved, clear, &mut need).is_some() && need.is_empty()
    }

    /// The flags (offset, type) split_part of the part (off, t) of the local whose flag is f would make (those not
    /// made yet, into need), or None where it splits nothing (and clears the flag of what is left)
    fn part_plan(&self, f: StackSlot, off: i32, t: Ty, moved: &[(i32, Ty)], clear: bool, need: &mut Vec<(i32, Ty)>) -> Option<()> {
        let kids = self.part_kids(t, off, moved)?;
        let exact = |o: i32, k: Ty| moved.iter().any(|&(mo, mt)| mo == o && mt == k);
        if kids.iter().all(|&(o, k)| exact(o, k) && clear) {
            return Some(());
        }
        for &(o, k) in &kids {
            if exact(o, k) && clear {
                continue;
            }
            if !self.parts.iter().any(|p| p.0 == f && p.1 == o && p.2 == k) && !need.contains(&(o, k)) {
                need.push((o, k));
            }
            if exact(o, k) {
                continue;
            }
            let size = self.prog.size_align(k).0 as i32;
            let inner: Vec<(i32, Ty)> = moved.iter().copied().filter(|&(mo, _)| o <= mo && mo < o + size).collect();
            if !inner.is_empty() {
                self.part_plan(f, o, k, &inner, clear, need)?;
            }
        }
        Some(())
    }

    /// Before a loop (its condition, its body): the flags of the parts of the locals it outlives that a field of one
    /// moved out of or assigned in it would split them into, made now (split_part does not make one in such a loop,
    /// in_loop_since). They are zero (each use of a part splits the local's flag at run time, as outside a loop)
    #[inline]
    pub(crate) fn presplit_loop(&mut self, cond: Option<&Expr>, body: &PBlock) {
        if !self.owned.is_empty() {
            self.presplit_owned(cond, body);
        }
    }

    #[inline(never)]
    fn presplit_owned(&mut self, cond: Option<&Expr>, body: &PBlock) {
        // (only with a local that can be split: a tuple or a struct of the program's, without a `Drop` of its own,
        // with a part to drop)
        let splittable = |o: &Owned| {
            let Ty::Struct(sid) = o.ty else { return false };
            let b = self.prog.base_of(sid);
            matches!(o.loc, Loc::Slot(_) | Loc::Ptr(_))
                && !self.prog.structs[sid as usize].is_enum
                && self.prog.struct_item.get(b as usize).is_none_or(|&i| i < self.prog.prelude_from)
                && !self.prog.drop_impls.contains(&b)
                && self.needs_drop(o.ty)
        };
        if !self.owned.iter().any(splittable) {
            return;
        }
        if let Some(c) = cond {
            self.presplit_scan(c);
        }
        self.presplit_block(body);
    }

    fn presplit_block(&mut self, b: &PBlock) {
        for s in &b.stmts {
            match s {
                Stmt::Let(pat, _, init, els, ..) => {
                    if let Some(e) = init {
                        self.presplit_pat(pat, e);
                        self.presplit_scan(e);
                    }
                    if let Some(b) = els {
                        self.presplit_block(b);
                    }
                }
                Stmt::Expr(e, _) => self.presplit_scan(e),
                Stmt::Item(_) => {}
            }
        }
    }

    /// The fields of locals in e that may be moved out of or assigned (not a method's receiver, what `&` borrows, an
    /// index's base, a comparison's operand, what `*` or `+=` takes)
    fn presplit_scan(&mut self, e: &Expr) {
        let field = |x: &Expr| matches!(strip_paren(x), Expr::Field(..));
        match e {
            Expr::Field(b, _, _) => {
                let mut cur = strip_paren(b);
                while let Expr::Field(x, _, _) = cur {
                    cur = strip_paren(x);
                }
                match cur {
                    Expr::Path(..) => self.presplit_field(e),
                    _ => self.presplit_scan(cur),
                }
            }
            Expr::MethodCall(r, _, _, args, _) => {
                if !field(r) {
                    self.presplit_scan(r);
                }
                for a in args {
                    self.presplit_scan(a);
                }
            }
            Expr::Unary(op, x, _) if op == "*" && field(x) => self.presplit_field(x),
            Expr::Ref(_, x) | Expr::RawRef(_, x) | Expr::Unary(_, x, _) if field(x) => {}
            Expr::Index(x, i, _) | Expr::AssignOp(_, x, i, _) if field(x) => self.presplit_scan(i),
            Expr::Binary(op, l, r, _) if matches!(op.as_str(), "==" | "!=" | "<" | "<=" | ">" | ">=") => {
                for x in [l, r] {
                    if !field(x) {
                        self.presplit_scan(x);
                    }
                }
            }
            Expr::Closure(..) => {}
            Expr::Macro(p, g, _) => self.presplit_macro(p, g),
            _ => {
                match e {
                    Expr::Match(x, arms) => {
                        for a in arms {
                            self.presplit_pat(&a.pat, x);
                        }
                    }
                    Expr::Let(pat, x) => self.presplit_pat(pat, x),
                    _ => {}
                }
                crate::ast_closure::each_child_pub(e, &mut |c| self.presplit_scan(c))
            }
        }
    }

    /// presplit_scan of a macro call's arguments, when they may name a field (`dbg!({ x.1 = v; })`, `vec![x.0]`): a
    /// format macro's argument that is a field is only borrowed
    #[inline(never)]
    fn presplit_macro(&mut self, p: &Path, g: &str) {
        if !g.contains('.') {
            return;
        }
        let name = p.segs.last().map_or("", |s| s.name.as_str());
        if matches!(name, "matches" | "stringify" | "concat" | "include_str" | "include_bytes" | "cfg" | "env") {
            return;
        }
        let Some(args) = crate::ast_closure::macro_args_at(g, Default::default()) else { return };
        let fmt = matches!(
            name,
            "println" | "print" | "eprintln" | "eprint" | "format" | "format_args" | "write" | "writeln" | "panic" | "assert"
                | "assert_eq" | "assert_ne" | "debug_assert" | "debug_assert_eq" | "debug_assert_ne" | "unreachable" | "todo"
                | "unimplemented"
        );
        for a in &args {
            if !(fmt && matches!(strip_paren(a), Expr::Field(..))) {
                self.presplit_scan(a);
            }
        }
    }

    /// presplit_loop of what a pattern moves out of a local or a field of one (`let (a, _) = x`, `match x.0 { S { a, .. } => .. }`)
    fn presplit_pat(&mut self, pat: &Pat, x: &Expr) {
        if matches!(pat, Pat::Ident(..) | Pat::Wild) || !matches!(strip_paren(x), Expr::Path(..) | Expr::Field(..)) {
            return;
        }
        let Some((loc, t, f)) = self.moved_root(x) else { return };
        if !matches!(loc, Loc::Slot(_) | Loc::Ptr(_)) {
            return;
        }
        let Some(depth) = self.owned.iter().rev().find(|o| o.flag == f).map(|o| o.depth) else { return };
        let Some((off, pt, _)) = self.local_part(x, t) else { return };
        let mut moved = vec![];
        if self.pat_move_parts(pat, pt, off, &mut moved).is_none() {
            return;
        }
        moved.retain(|&(_, k)| self.needs_drop(k));
        if moved.is_empty() || moved.iter().any(|&(o, k)| o == 0 && k == t) {
            return;
        }
        let mut need = vec![];
        if self.part_plan(f, 0, t, &moved, false, &mut need).is_none() {
            return;
        }
        for (o, k) in need {
            self.part_flag((f, loc, depth), o, k);
        }
    }

    /// The parts (offset, type) of a place of type t at off that pat binds by value: None for a pattern of an enum, a
    /// slice or alternatives, which are not looked into
    fn pat_move_parts(&self, pat: &Pat, t: Ty, off: i32, out: &mut Vec<(i32, Ty)>) -> Option<()> {
        match pat {
            Pat::Wild | Pat::Rest | Pat::Lit(_) | Pat::Range(..) | Pat::Path(_) | Pat::Ident(true, ..) => Some(()),
            Pat::Ident(false, ..) => {
                out.push((off, t));
                Some(())
            }
            Pat::Tuple(ps) | Pat::TupleStruct(_, ps) => {
                let Ty::Struct(sid) = t else { return None };
                let sd = &self.prog.structs[sid as usize];
                if sd.is_enum {
                    return None;
                }
                let rest = ps.iter().position(|p| matches!(p, Pat::Rest));
                for (i, p) in ps.iter().enumerate() {
                    if matches!(p, Pat::Rest) {
                        continue;
                    }
                    let fi = match rest {
                        Some(r) if i > r => sd.fields.len().checked_sub(ps.len() - i)?,
                        _ => i,
                    };
                    let (ft, fo) = self.prog.field(sid, &fi.to_string())?;
                    self.pat_move_parts(p, ft, off + fo as i32, out)?;
                }
                Some(())
            }
            Pat::Struct(_, fs, _) => {
                let Ty::Struct(sid) = t else { return None };
                if self.prog.structs[sid as usize].is_enum {
                    return None;
                }
                for (n, p) in fs {
                    let (ft, fo) = self.prog.field(sid, n)?;
                    self.pat_move_parts(p, ft, off + fo as i32, out)?;
                }
                Some(())
            }
            _ => None,
        }
    }

    /// presplit_loop of a field e (`x.a`, `x.a.b`) of a local
    fn presplit_field(&mut self, e: &Expr) {
        let Some((loc, t, f)) = self.moved_root(e) else { return };
        if !matches!(loc, Loc::Slot(_) | Loc::Ptr(_)) {
            return;
        }
        let Some(depth) = self.owned.iter().rev().find(|o| o.flag == f).map(|o| o.depth) else { return };
        let Some((off, pt, false)) = self.local_part(e, t) else { return };
        if (off == 0 && pt == t) || !self.needs_drop(pt) {
            return;
        }
        let mut need = vec![];
        if self.part_plan(f, 0, t, &[(off, pt)], false, &mut need).is_none() {
            return;
        }
        for (o, k) in need {
            self.part_flag((f, loc, depth), o, k);
        }
    }

    /// The offset and type of the place e (a local, or its fields `x.a.b`) in the local of type t, and whether it is
    /// the local itself. None through anything else (`*b`, an index)
    /// The part of a local that a field path reaches inline (its offset and type), before what a part points to: for
    /// `x.0.s` with x.0 a Box, x.0. None when the path reaches no field inline
    fn inline_prefix(&self, e: &Expr, t: Ty) -> Option<(i32, Ty)> {
        let mut names = vec![];
        let mut cur = strip_paren(e);
        while let Expr::Field(b, n, _) = cur {
            names.push(n.as_str());
            cur = strip_paren(b);
        }
        let (mut off, mut pt, mut any) = (0i32, t, false);
        for n in names.iter().rev() {
            let Ty::Struct(sid) = pt else { break };
            if self.prog.structs[sid as usize].is_enum {
                break;
            }
            let Some((ft, fo)) = self.prog.field(sid, n) else { break };
            off += fo as i32;
            pt = ft;
            any = true;
        }
        any.then_some((off, pt))
    }

    fn local_part(&self, e: &Expr, t: Ty) -> Option<(i32, Ty, bool)> {
        let mut names = vec![];
        let mut cur = strip_paren(e);
        while let Expr::Field(b, n, _) = cur {
            names.push(n.as_str());
            cur = strip_paren(b);
        }
        if !matches!(cur, Expr::Path(..)) {
            return None;
        }
        let (mut off, mut pt) = (0i32, t);
        for n in names.iter().rev() {
            let Ty::Struct(sid) = pt else { return None };
            if self.prog.structs[sid as usize].is_enum {
                return None;
            }
            let (ft, fo) = self.prog.field(sid, n)?;
            off += fo as i32;
            pt = ft;
        }
        Some((off, pt, names.is_empty()))
    }

    /// Splits the part (off, t) of a local (root: its flag, place, scope depth), whose flag is cont, down to each part
    /// in moved: the fields of t that need dropping get flags of their own, set where cont is, and cont is cleared.
    /// The flag of a part in moved is then cleared (clear: a move) or left (an assignment to it). A part zustc does
    /// not split (an array's element, what a Box holds, an enum with no one variant that holds the parts) is not
    /// dropped, as after a move of all of it
    fn split_part(&mut self, root: (StackSlot, Loc, usize), cont: StackSlot, off: i32, t: Ty, moved: &[(i32, Ty)], clear: bool) {
        let Some(kids) = self.part_kids(t, off, moved) else {
            self.clear_flag(cont);
            return;
        };
        // (a part moved out needs no flag: one a split before made is cleared. When every part is moved out, the
        // local's flag is all there is to clear: `match o { Some(v) => .. }`)
        let exact = |o: i32, k: Ty| moved.iter().any(|&(mo, mt)| mo == o && mt == k);
        let flags: Vec<Option<StackSlot>> = kids
            .iter()
            .map(|&(o, k)| match exact(o, k) && clear {
                true => self.parts.iter().find(|p| p.0 == root.0 && p.1 == o && p.2 == k).map(|p| p.3),
                false => Some(self.part_flag(root, o, k)),
            })
            .collect();
        if kids.iter().all(|&(o, k)| exact(o, k) && clear) {
            for f in flags.into_iter().flatten() {
                self.clear_flag(f);
            }
            for &(o, k) in &kids {
                self.clear_inner_parts(root.0, o, k);
            }
            self.clear_flag(cont);
            return;
        }
        let c = self.b.ins().stack_load(types::I8, cont, 0);
        for (&(o, k), f) in kids.iter().zip(&flags) {
            if let (Some(f), false) = (*f, exact(o, k) && clear) {
                let x = self.b.ins().stack_load(types::I8, f, 0);
                let y = self.b.ins().bor(x, c);
                self.b.ins().stack_store(y, f, 0);
            }
        }
        self.clear_flag(cont);
        for (&(o, k), &f) in kids.iter().zip(&flags) {
            let Some(f) = f else { continue };
            if exact(o, k) {
                if clear {
                    self.clear_flag(f);
                    self.clear_inner_parts(root.0, o, k);
                }
                continue;
            }
            let size = self.prog.size_align(k).0 as i32;
            let inner: Vec<(i32, Ty)> = moved.iter().copied().filter(|&(mo, _)| o <= mo && mo < o + size).collect();
            if !inner.is_empty() {
                self.split_part(root, f, o, k, &inner, clear);
            }
        }
    }

    /// A part (off, t) of the local whose flag is f0 moved out as a whole: the flags of its own parts that an earlier
    /// split made (`let a = x.0.0; x.0.0 = ..;` before `let b = x.0;`) are cleared too, so that they are not dropped
    /// where the local is as well as by the new owner
    fn clear_inner_parts(&mut self, f0: StackSlot, off: i32, t: Ty) {
        if !self.parts.iter().any(|p| p.0 == f0 && p.1 >= off && (p.1, p.2) != (off, t)) {
            return;
        }
        let size = self.prog.size_align(t).0 as i32;
        let inner: Vec<StackSlot> = self
            .parts
            .iter()
            .filter(|p| p.0 == f0 && off <= p.1 && p.1 + self.prog.size_align(p.2).0 as i32 <= off + size && (p.1, p.2) != (off, t))
            .map(|p| p.3)
            .collect();
        for f in inner {
            self.clear_flag(f);
        }
    }

    /// The fields (offset, type) of the part (off, t) that need dropping, when t is a struct or tuple without a `Drop`
    /// of its own, or an enum of which one variant holds every part in moved (that variant's)
    fn part_kids(&self, t: Ty, off: i32, moved: &[(i32, Ty)]) -> Option<Vec<(i32, Ty)>> {
        // Split by halves, so a pattern moving a few elements out of
        // a large array does not allocate a flag for every element.
        if let Ty::Array(elem, count) = t {
            let size = self.prog.size_align(*elem).0;
            if count == 0 || size == 0 || !self.needs_drop(*elem) { return None; }
            if count == 1 { return Some(vec![(off, *elem)]); }
            let half = count / 2;
            let mid = off.checked_add(i32::try_from(size.checked_mul(half)?).ok()?)?;
            let range = |len| if len == 1 { *elem } else { Ty::Array(elem, len) };
            return Some(vec![(off, range(half)), (mid, range(count - half))]);
        }
        let Ty::Struct(sid) = t else { return None };
        let base = self.prog.base_of(sid);
        if self.prog.drop_impls.contains(&base) || self.prog.unions.contains(&self.prog.structs[base as usize].name) || t.is_dst_struct() {
            return None;
        }
        let holds = |fs: &[(String, Ty, u32)]| {
            moved.iter().all(|&(mo, mt)| {
                fs.iter().any(|f| {
                    let o = off + f.2 as i32;
                    (mo == o && mt == f.1) || (o <= mo && mo < o + self.prog.size_align(f.1).0 as i32)
                })
            })
        };
        let sd = &self.prog.structs[sid as usize];
        // (an enum: the variant its pattern matched, or the one variant that holds the parts)
        let matched = self.part_vars.iter().find(|v| v.0 == off && v.1 == sid).map(|v| v.2);
        let fields = if let (true, Some(vi)) = (sd.is_enum, matched) {
            &sd.variants.get(vi)?.fields
        } else if sd.is_enum {
            let mut vs = sd.variants.iter().filter(|v| holds(&v.fields));
            let v = vs.next()?;
            if vs.next().is_some() {
                return None;
            }
            &v.fields
        } else if holds(&sd.fields) {
            &sd.fields
        } else {
            return None;
        };
        Some(fields.iter().filter(|f| self.needs_drop(f.1)).map(|f| (off + f.2 as i32, f.1)).collect())
    }

    /// The flag of the part (off, t) of a local (root), made the first time: zero on entry, owned next to the local,
    /// so that its parts are dropped where it is, in the order of their offsets
    fn part_flag(&mut self, root: (StackSlot, Loc, usize), off: i32, t: Ty) -> StackSlot {
        let (f0, loc, depth) = root;
        if let Some(p) = self.parts.iter().find(|p| p.0 == f0 && p.1 == off && p.2 == t) {
            return p.3;
        }
        let ss = self.b.create_stack_slot(1, 1);
        self.late_flags.push(ss);
        if let Some(pos) = self.owned.iter().rposition(|o| o.flag == f0) {
            let mut i = pos + 1;
            while i < self.owned.len() && self.owned[i].off > off && self.parts.iter().any(|p| p.0 == f0 && p.3 == self.owned[i].flag) {
                i += 1;
            }
            self.owned.insert(i, Owned { loc, ty: t, flag: ss, depth, off, extendable: true });
        }
        self.parts.push((f0, off, t, ss));
        ss
    }

    /// パターンが match 対象 e から値でムーブした (flag は e が一時値のときのフラグ)
    // The same flags can be shared by several match arms. Link them on the
    // path that actually splits the value, in the final order of scope exit.
    fn link_part_cleanups(&mut self, root: StackSlot) {
        if self.cleanup_head.is_none() { return; }
        let Some(pos) = self.owned.iter().rposition(|o| o.flag == root) else { return };
        let mut before = root;
        for i in pos + 1..self.owned.len() {
            let part = self.owned[i];
            if !self.parts.iter().any(|p| p.0 == root && p.3 == part.flag) { break; }
            self.register_cleanup_before(part.loc, part.ty, part.flag, part.off, Some(before));
            before = part.flag;
        }
    }

    pub(crate) fn release(&mut self, e: &Expr, flag: Option<StackSlot>) -> R<()> {
        self.deref_move_check(e)?;
        self.release_inner(e, flag)
    }

    /// A move of a field (`s.f`, `s.a.b`) out of a value whose type implements `Drop` (E0509): its `drop` would see
    /// the field moved. A move out of a static (E0507)
    pub(crate) fn drop_move_check(&mut self, e: &Expr) -> R<()> {
        if self.bk.level == 0 {
            return Ok(());
        }
        if let Some(n) = self.drop_owner(e) {
            return err(expr_start(e), format!("cannot move out of type `{n}`, which implements the `Drop` trait (E0509)"));
        }
        // (out of what an overloaded `Deref` gives (`x.field` with x: `Rc<Bar>`, `*w` with w: W: Deref): its
        // `deref` returns a reference, E0507. Not out of a `Box`, which the program owns)
        let mut cur = strip_paren(e);
        loop {
            let (b, fname) = match cur {
                Expr::Field(b, f, _) => (strip_paren(b), Some(f)),
                Expr::Unary(op, b, _) if op == "*" => (strip_paren(b), None),
                _ => break,
            };
            // (out of what a raw pointer points to (`*x`, `(*x).a`): E0507, as it is not owned)
            if fname.is_none() && matches!(self.peek(b), Some(Ty::Ptr(..))) {
                return err(expr_start(e), format!("cannot move out of `{}`, which is behind a raw pointer (E0507)", raw_place_text(e)));
            }
            // (out of what a reference that is no place points to (`*&x`, `*v.first().unwrap()`, `*id(&s)`): the
            // reference is a temporary, E0507 as rustc says it. A place's is the borrow check's)
            if fname.is_none() && !is_place_expr(b) {
                if let Some(Ty::Ref(m, _)) = self.peek(b) {
                    return err(expr_start(e), format!("cannot move out of a {} reference (E0507)", if m { "mutable" } else { "shared" }));
                }
            }
            // (through references too: `r.value` with r: `&Rc<S>`)
            if let Some(Ty::Struct(sid)) = self.peek(b).map(|t| self.strip_refs(t)) {
                let through = fname.is_none_or(|f| self.prog.field(sid, f).is_none());
                if through && self.user_deref_sid(b, sid).is_some() && self.alloc_box_payload(e).is_none() {
                    let n = self.prog.structs[self.prog.base_of(sid) as usize].name.clone();
                    let msg = if matches!(n.as_str(), "Rc" | "Arc") {
                        format!("cannot move out of an `{n}` (E0507)")
                    } else {
                        format!("cannot move out of dereference of `{}` (E0507)", self.prog.tn(Ty::Struct(sid)))
                    };
                    return err(expr_start(e), msg);
                }
            }
            if fname.is_none() {
                break;
            }
            cur = b;
        }
        let mut cur = strip_paren(e);
        while let Expr::Field(b, _, _) = cur {
            cur = strip_paren(b);
        }
        // (a static (or a field of one) moved out: E0507, also by a module's path (`m::BAR`). Not a constant, each
        // of whose uses is a new value)
        if let Expr::Path(None, p) = cur {
            let ci = match ident_of(p) {
                Some(id) if self.lookup(id).is_none() => self.prog.const_index.get(id).copied(),
                Some(_) => None,
                None => self.static_of(cur),
            };
            if let (Some(ci), Some(id)) = (ci, p.segs.last()) {
                if self.prog.consts[ci as usize].stat.is_some() {
                    return err(expr_start(e), format!("cannot move out of static item `{}` (E0507)", id.name));
                }
            }
        }
        Ok(())
    }

    /// The type implementing `Drop` that e (a field, `d.f.g`) is a part of: the innermost such owner's name
    pub(crate) fn drop_owner(&mut self, e: &Expr) -> Option<String> {
        let mut cur = strip_paren(e);
        while let Expr::Field(b, _, _) = cur {
            // (`b.f` with b: Box<D>: a field of the D the box owns)
            let mut t = self.peek(b);
            while let Some(Ty::Box(i)) = t {
                t = Some(*i);
            }
            if let Some(Ty::Struct(sid)) = t {
                if let Some(n) = self.user_drop_name(sid) {
                    return Some(n);
                }
            }
            cur = strip_paren(b);
        }
        None
    }

    /// A pattern that binds by value a part of a value whose type implements `Drop` (`let S { f: s } = ..;`, also
    /// deeper: `S { f: Some(s) }`): E0509 at the scrutinee `sp`, as rustc's "cannot move out of here". `owner`: the
    /// type implementing `Drop` the scrutinee (t) is a part of
    pub(crate) fn drop_pat_check(&mut self, pat: &Pat, t: Ty, sp: Sp, owner: Option<&str>) -> R<()> {
        if let (Some(n), Pat::Ident(false, _, _, _)) = (owner, pat) {
            if unit_variant_ident(self.prog, pat).is_none() && const_lit_pat(self.prog, pat).is_none() && !borrowck::is_copy(self.prog, t, 0) {
                return err(sp, format!("cannot move out of type `{n}`, which implements the `Drop` trait (E0509)"));
            }
        }
        // (`D { f: [s] }`: an array's elements; `rest @ ..` binds the rest by value)
        if let (Pat::Slice(ps), Ty::Array(elem, _)) = (pat, t) {
            for p in ps {
                match p {
                    Pat::Rest => {}
                    Pat::Ident(_, _, _, Some(sub)) if matches!(**sub, Pat::Rest) => self.drop_pat_check(p, t, sp, owner)?,
                    _ => self.drop_pat_check(p, *elem, sp, owner)?,
                }
            }
            return Ok(());
        }
        let Ty::Struct(sid) = t else { return Ok(()) };
        let sd = &self.prog.structs[sid as usize];
        let fields: Vec<(&Pat, Ty)> = match pat {
            Pat::Ident(_, _, _, Some(sub)) => return self.drop_pat_check(sub, t, sp, owner),
            Pat::Or(ps, _) => {
                for p in ps {
                    self.drop_pat_check(p, t, sp, owner)?;
                }
                return Ok(());
            }
            // (both sides of a `..`: `D(.., s)`)
            Pat::Tuple(ps) if !sd.is_enum => match Self::tuple_fields(ps.iter(), sd.fields.len(), sp) {
                Ok(fs) => fs.into_iter().filter_map(|(i, p)| sd.fields.get(i).map(|f| (p, f.1))).collect(),
                Err(_) => return Ok(()),
            },
            Pat::Struct(path, fs, _) => {
                let defs = if sd.is_enum {
                    let vn = path.segs.last().map(|s| s.name.as_str()).unwrap_or("");
                    match sd.variants.iter().find(|v| v.name == vn) {
                        Some(v) => &v.fields,
                        None => return Ok(()),
                    }
                } else {
                    &sd.fields
                };
                fs.iter().filter_map(|(n, p)| defs.iter().find(|f| f.0 == *n).map(|f| (p, f.1))).collect()
            }
            Pat::TupleStruct(path, ps) => {
                let defs = if sd.is_enum {
                    let vn = path.segs.last().map(|s| s.name.as_str()).unwrap_or("");
                    match sd.variants.iter().find(|v| v.name == vn) {
                        Some(v) => &v.fields,
                        None => return Ok(()),
                    }
                } else {
                    &sd.fields
                };
                // (both sides of a `..`: `D(.., s)`)
                match Self::tuple_fields(ps.iter(), defs.len(), sp) {
                    Ok(fs) => fs.into_iter().filter_map(|(i, p)| defs.get(i).map(|f| (p, f.1))).collect(),
                    Err(_) => return Ok(()),
                }
            }
            _ => return Ok(()),
        };
        let drop = self.user_drop_name(sid);
        let owner = drop.as_deref().or(owner).map(str::to_string);
        for (p, ft) in fields {
            self.drop_pat_check(p, ft, sp, owner.as_deref())?;
        }
        Ok(())
    }

    /// The name of a struct of the program's that implements `Drop` (not the prelude's, whose fields are not seen)
    pub(crate) fn user_drop_name(&self, sid: u32) -> Option<String> {
        let base = self.prog.base_of(sid);
        let prelude = self.prog.struct_item.get(base as usize).is_some_and(|&i| i >= self.prog.prelude_from);
        if prelude || self.prog.closure_of_struct.contains_key(&base) || !self.prog.impls.contains(&(base, "Drop".to_string())) {
            return None;
        }
        Some(self.prog.tn(Ty::Struct(sid)))
    }

    /// a pattern moved a value out of `*rc` (an Rc / a Deref type of the program's): E0507, as `let x = *rc;`
    pub(crate) fn deref_move_check(&mut self, e: &Expr) -> R<()> {
        if !self.bk_on() || self.bk.level == 0 {
            return Ok(());
        }
        // (`*x`, and a field reached through an overloaded deref (`if let Some(v) = wrap.field` with wrap: W: Deref),
        // also deeper (`w.a.b`): what the pattern moves is behind the reference `deref` returns, E0507)
        let mut cur = strip_paren(e);
        loop {
            let (x, fname) = match cur {
                Expr::Field(b, f, _) => (strip_paren(b), Some(f)),
                Expr::Unary(op, b, _) if op == "*" => (strip_paren(b), None),
                _ => break,
            };
            // (a pattern that moves out of what a raw pointer points to: `let (a, s) = *x;`)
            if fname.is_none() && matches!(self.peek(x), Some(Ty::Ptr(..))) {
                return err(expr_start(e), format!("cannot move out of `{}`, which is behind a raw pointer (E0507)", raw_place_text(e)));
            }
            if let Some(Ty::Struct(sid)) = self.peek(x).map(|t| self.strip_refs(t)) {
                let through = fname.is_none_or(|f| self.prog.field(sid, f).is_none());
                if through && self.user_deref_sid(x, sid).is_some() && self.alloc_box_payload(e).is_none() {
                    let n = self.prog.structs[self.prog.base_of(sid) as usize].name.clone();
                    let what = if matches!(n.as_str(), "Rc" | "Arc") { format!("an `{n}`") } else { format!("dereference of `{}`", self.prog.tn(Ty::Struct(sid))) };
                    return err(expr_start(e), format!("cannot move out of {what} (E0507)"));
                }
            }
            if fname.is_none() {
                break;
            }
            cur = x;
        }
        Ok(())
    }

    fn release_inner(&mut self, e: &Expr, flag: Option<StackSlot>) -> R<()> {
        // (a pattern moved out of a field of a local (`match a.1 { Some(v) => .. }`): the field becomes "empty" (0), as
        // `let v = a.1;` leaves it, so the owner's drop and a later `a.1 = ..` free nothing twice)
        if let Expr::Field(b, _, _) = strip_paren(e) {
            let mut root: &Expr = b;
            while let Expr::Field(r, _, _) = strip_paren(root) {
                root = r;
            }
            let local = matches!(strip_paren(root), Expr::Path(_, p) if ident_of(p).and_then(|id| self.lookup(id)).is_some_and(|(_, t)| !matches!(t, Ty::Ref(..) | Ty::Ptr(..))));
            if local {
                // (reaching the place again is no access of the program's)
                let on = std::mem::replace(&mut self.bk.on, false);
                let pl = self.place_inner(e, None);
                self.bk.on = on;
                if let Ok(Place::Mem(a, o, t)) = pl {
                    if self.needs_drop(t) && self.zeroable(t) {
                        let dst = self.addr_plus(a, o);
                        self.zero(dst, t);
                        return Ok(());
                    }
                }
            }
        }
        if is_place_expr(e) {
            self.mark_moved(e);
            // (a pattern moved out of a capture held by value: its slot becomes empty, as for moving the capture
            // out; the values bound were read already)
            if let Expr::Path(_, p) = strip_paren(e) {
                if let Some((loc, t)) = ident_of(p).and_then(|id| self.lookup(id).filter(|&(l, _)| self.is_value_cap(id, l))) {
                    if self.needs_drop(t) && self.zeroable(t) {
                        if let Some(dst) = self.loc_addr(loc) {
                            self.zero(dst, t);
                        }
                    }
                }
            }
        } else if let Some(f) = flag {
            if let Some(parts) = self.rel_parts.take()
                && self.split_temp(f, parts)
            {
                return Ok(());
            }
            self.clear_flag(f);
        }
        Ok(())
    }

    /// Keep the remaining fields live after moving a field out of a temporary.
    pub(crate) fn split_temp_field(&mut self, mut expr: &Expr, place: Place) -> bool {
        let Place::Mem(base, off, ty) = place else { return false };
        let Some(owner) = self.temps.iter().rev().find(|o| o.loc == Loc::Ptr(base) && o.off == 0 && o.extendable).copied() else {
            return false;
        };
        let mut fields = Vec::new();
        while let Expr::Field(outer, field, _) = strip_paren(expr) {
            fields.push(field.as_str());
            expr = outer;
        }
        let mut rest = Vec::new();
        if self.temp_fields_after_move(owner.ty, 0, &fields, &mut rest) != Some((off, ty)) {
            return false;
        }
        self.clear_flag(owner.flag);
        // A borrow in the moved field's type cannot extend the rest of its former owner.
        for (off, ty) in rest.into_iter().rev() {
            let flag = self.new_flag(true);
            self.temps.push(Owned { loc: owner.loc, ty, flag, depth: owner.depth, off, extendable: false });
        }
        true
    }

    /// Follow field names so that zero-sized siblings at the same offset remain distinct.
    fn temp_fields_after_move(&self, ty: Ty, offset: i32, path: &[&str], rest: &mut Vec<(i32, Ty)>) -> Option<(i32, Ty)> {
        let Some((name, inner)) = path.split_last() else { return Some((offset, ty)) };
        let Ty::Struct(sid) = ty else { return None };
        let sd = &self.prog.structs[sid as usize];
        let base = self.prog.base_of(sid);
        if sd.is_enum || ty.is_dst_struct() || self.prog.drop_impls.contains(&base)
            || self.prog.unions.contains(&self.prog.structs[base as usize].name)
        {
            return None;
        }
        let mut moved = None;
        for (field, ty, off) in &sd.fields {
            let off = offset + *off as i32;
            if field.as_str() == *name {
                moved = Some(self.temp_fields_after_move(*ty, off, inner, rest)?);
            } else if self.needs_drop(*ty) {
                rest.push((off, *ty));
            }
        }
        moved
    }

    /// A pattern moved parts out of a temporary (its flag f, `let (_, v) = pair();`, `match next() { Some((k, _)) =>
    /// .. }`): what is left of it is owned part by part from here, and dropped where the temporary would be, as rustc
    /// drops what a partial move leaves. False when it is not split (all of it moved, or its parts are not known):
    /// the caller clears f, and nothing of it is dropped
    fn split_temp(&mut self, f: StackSlot, parts: PatParts) -> bool {
        let Some(o) = self.temps.iter().rev().find(|o| o.flag == f).copied() else { return false };
        if o.off != 0 || !self.own_rest(o.loc, o.ty, Some(parts)) {
            return false;
        }
        self.clear_flag(f);
        true
    }

    /// What `parts` (the parts a pattern moved out) leave of the value of type ty at loc becomes temporaries of its
    /// own, one a part that needs dropping. They are of the scope the pattern's bindings are in (the innermost, which
    /// release_outer has set aside): an early exit drops them after those bindings (drop_for_exit). False when
    /// nothing is owned (all of it moved, or its parts are not known)
    pub(crate) fn own_rest(&mut self, loc: Loc, ty: Ty, parts: Option<PatParts>) -> bool {
        let Some((moved, vars)) = parts else { return false };
        if !matches!(loc, Loc::Ptr(_)) {
            return false;
        }
        let moved: Vec<(i32, Ty)> = moved.into_iter().filter(|&(_, k)| self.needs_drop(k)).collect();
        if moved.is_empty() || moved.iter().any(|&(mo, k)| mo == 0 && k == ty) {
            return false;
        }
        self.part_vars = vars;
        let mut rest = vec![];
        let known = self.temp_rest(0, ty, &moved, &mut rest);
        self.part_vars.clear();
        if !known {
            return false;
        }
        let depth = self.scopes.len();
        if matches!(ty, Ty::Array(..)) {
            rest.sort_by_key(|(off, _)| std::cmp::Reverse(moved.iter().filter(|(at, _)| at < off).count()));
        }
        // (the last pushed is dropped first: the fields in their order)
        for &(off, k) in rest.iter().rev() {
            let flag = self.new_flag(true);
            self.temps.push(Owned { loc, ty: k, flag, depth, off, extendable: true });
        }
        true
    }

    /// The parts (offset, type) of the part (off, t) that `moved` leaves and that need dropping, into out. False when
    /// a part that holds a moved one cannot be split (part_kids)
    fn temp_rest(&self, off: i32, t: Ty, moved: &[(i32, Ty)], out: &mut Vec<(i32, Ty)>) -> bool {
        let Some(kids) = self.part_kids(t, off, moved) else { return false };
        for (o, k) in kids {
            if moved.iter().any(|&(mo, mt)| mo == o && mt == k) {
                continue;
            }
            let size = self.prog.size_align(k).0 as i32;
            let inner: Vec<(i32, Ty)> = moved.iter().copied().filter(|&(mo, _)| o <= mo && mo < o + size).collect();
            if inner.is_empty() {
                out.push((o, k));
            } else if !self.temp_rest(o, k, &inner, out) {
                return false;
            }
        }
        true
    }

    /// パターンの束縛のスコープ (いちばん内側) を除いて release する:
    /// `let nn = ..; if let Some(nn) = nn { .. }` の match 対象 `nn` は外側の変数 (内側の束縛と同じ名前)
    pub(crate) fn release_outer(&mut self, e: &Expr, flag: Option<StackSlot>) -> R<()> {
        let top = self.scopes.pop();
        let r = self.release(e, flag);
        if let Some(t) = top {
            self.scopes.push(t);
        }
        r
    }

    /// 代入で上書きする前に古い値を drop する。ローカル変数ならフラグを見て、代入後に立て直すフラグを返す
    pub(crate) fn drop_before_assign(&mut self, left: &Expr, p: Place, value: Option<Value>) -> Option<StackSlot> {
        if let Expr::Path(_, pp) = strip_paren(left) {
            if let Some(id) = ident_of(pp) {
                if let Some((loc, ty)) = self.lookup(id) {
                    if let Some(flag) = self.flag_of_loc(loc) {
                        self.known_var.retain(|k| k.0 != flag);
                        self.emit_owned_drop(Owned { loc, ty, flag, depth: 0, off: 0, extendable: true });
                        // (what a partial move left of it)
                        let mut ps: Vec<(i32, Ty, StackSlot)> = self.parts.iter().filter(|p| p.0 == flag).map(|p| (p.1, p.2, p.3)).collect();
                        ps.sort_by_key(|p| p.0);
                        for (off, t, f) in ps {
                            self.emit_owned_drop(Owned { loc, ty: t, flag: f, depth: 0, off, extendable: true });
                        }
                        return Some(flag);
                    }
                }
            }
        }
        // (a field of a local that a partial move split: the field gets a flag of its own, and its old value is dropped
        // when the flag says it is there)
        if let Some(r) = self.assign_part(left, None) {
            return Some(r);
        }
        // (`*b = v` of a Box local: what b holds is dropped only when it is there (`*b;` moved it out, which clears b's
        // flag); b holds a value again after it, as rustc re-initializes `*b`)
        if let (Expr::Unary(op, inner, _), Place::Mem(a, o, t)) = (strip_paren(left), p) {
            if op == "*" {
                if matches!(strip_paren(inner), Expr::Field(..))
                    && let Some((_, ty, flag)) = self.moved_root(inner)
                    && let Some((off, field @ Ty::Box(payload), false)) = self.local_part(inner, ty)
                    && *payload == t
                    && self.parts.iter().any(|q| q.0 == flag && q.1 == off && q.2 == field)
                {
                    let addr = self.addr_plus(a, o);
                    return self.assign_part(inner, Some((addr, t)));
                }
                if let Expr::Path(_, pp) = strip_paren(inner) {
                    if let Some((loc, Ty::Box(_))) = ident_of(pp).and_then(|id| self.lookup(id)) {
                        if let Some(flag) = self.flag_of_loc(loc) {
                            let addr = self.addr_plus(a, o);
                            self.emit_owned_drop(Owned { loc: Loc::Ptr(addr), ty: t, flag, depth: 0, off: 0, extendable: true });
                            return Some(flag);
                        }
                    }
                }
            }
        }
        // (a field of a local: dropped only while the local's flag says it is all there. A move out of it in a loop it
        // outlives (split_moved) cleared the flag, and the moved field is not dropped again; the rest leaks)
        if let (Expr::Field(..), Place::Mem(a, o, t)) = (strip_paren(left), p) {
            if let Some((Loc::Slot(_) | Loc::Ptr(_), rt, f)) = self.moved_root(left) {
                if self.needs_drop(t) {
                    let addr = self.addr_plus(a, o);
                    let mut x = self.b.ins().stack_load(types::I8, f, 0);
                    // (or the flag of a part a move split out that holds the field, through what the part points to:
                    // `x.0.s = ..` of `x = (Box::new(W { s }), S(2))` after `drop(x.1)`, where x.0's flag owns the Box)
                    if let Some((po, pty)) = self.inline_prefix(left, rt) {
                        let size = self.prog.size_align(pty).0 as i32;
                        let owners: Vec<StackSlot> =
                            self.parts.iter().filter(|q| q.0 == f && q.1 <= po && po + size <= q.1 + self.prog.size_align(q.2).0 as i32).map(|q| q.3).collect();
                        for q in owners {
                            let y = self.b.ins().stack_load(types::I8, q, 0);
                            x = self.b.ins().bor(x, y);
                        }
                    }
                    let yes = self.b.create_block();
                    let done = self.b.create_block();
                    self.b.ins().brif(x, yes, &[], done, &[]);
                    self.b.switch_to_block(yes);
                    self.drop_for_replace(addr, t, value);
                    self.b.ins().jump(done, &[]);
                    self.b.switch_to_block(done);
                }
                return None;
            }
        }
        // フィールド・`*p`・`a[i]`: 初期化済みなので必ず drop する
        let addr = match p {
            Place::Mem(a, o, _) => self.addr_plus(a, o),
            Place::Var(v, t) => {
                let x = self.b.use_var(v);
                let ss = self.slot(t);
                self.b.ins().stack_store(x, ss, 0);
                self.b.ins().stack_addr(PTR, ss, 0)
            }
            Place::Zst(_) => return None,
        };
        self.drop_for_replace(addr, p.ty(), value);
        None
    }

    // The enclosing owner remains live while a field or pointee is dropped. On
    // unwind, write the RHS before the owner can observe the destroyed value.
    fn drop_for_replace(&mut self, addr: Value, ty: Ty, value: Option<Value>) {
        let mut guard = None;
        if self.cleanup_head.is_some() && let Some(v) = value
            && let Some(&helper) = self.prog.index.get("__exr_cleanup_replace")
            && let Some(head) = self.save_cleanup_head()
        {
            let src = if ty.is_agg() { v } else {
                let slot = self.slot(ty);
                self.b.ins().stack_store(v, slot, 0);
                self.b.ins().stack_addr(PTR, slot, 0)
            };
            let pair = self.make_fat_v(addr, src);
            let flag = self.new_flag(true);
            self.register_cleanup_callback(pair, flag, None, helper, ty);
            guard = Some(head);
        }
        self.drop_in_place(addr, ty);
        if let Some(head) = guard { self.restore_cleanup_head(head); }
    }

    /// `x.a = v` with x a local split by a partial move (split_moved): x.a's own flag, split out of x's, after its old
    /// value is dropped if it is there
    fn assign_part(&mut self, left: &Expr, payload: Option<(Value, Ty)>) -> Option<StackSlot> {
        if self.parts.is_empty() || !matches!(strip_paren(left), Expr::Field(..)) {
            return None;
        }
        let (loc, t, f) = self.moved_root(left)?;
        if !matches!(loc, Loc::Slot(_) | Loc::Ptr(_)) || !self.parts.iter().any(|p| p.0 == f) {
            return None;
        }
        let depth = self.owned.iter().rev().find(|o| o.flag == f)?.depth;
        let (off, pt, _) = self.local_part(left, t)?;
        if !self.needs_drop(pt) {
            return None;
        }
        // (a target in a part that cannot be split, one with a `Drop` of its own (`x.0.s = ..` of a `D { s }` that impls
        // Drop, after `x.1` moved out): that part is still owned whole, the new value with it. The old field is
        // dropped when the part's flag says it is there, and the flag stays as it is (a copy of it is cleared). No flag
        // is made, so in a loop too)
        let mut need = vec![];
        if self.part_plan(f, 0, t, &[(off, pt)], false, &mut need).is_none() {
            let size = self.prog.size_align(pt).0 as i32;
            let enclosing = self
                .parts
                .iter()
                .filter(|p| p.0 == f && p.1 <= off && off + size <= p.1 + self.prog.size_align(p.2).0 as i32 && !(p.1 == off && p.2 == pt))
                .min_by_key(|p| self.prog.size_align(p.2).0)
                .map(|p| p.3)?;
            // (whichever owns the part on this path: the part's flag after a split, the root's where none happened
            // (`if c { drop(x.1); } x.0.s = ..`). The flags stay as they are: the copy is what the caller sets after
            // the write)
            let copy = self.b.create_stack_slot(1, 1);
            let a = self.b.ins().stack_load(types::I8, enclosing, 0);
            let r = self.b.ins().stack_load(types::I8, f, 0);
            let v = self.b.ins().bor(a, r);
            self.b.ins().stack_store(v, copy, 0);
            self.emit_owned_drop(Owned { loc, ty: pt, flag: copy, depth: 0, off, extendable: true });
            return Some(copy);
        }
        // (in a loop the local outlives, only parts whose flags are there from before it: no flag is made there
        // (split_moved))
        if self.in_loop_since(depth) && !self.parts_ready(f, t, &[(off, pt)], false) {
            return None;
        }
        self.split_part((f, loc, depth), f, 0, t, &[(off, pt)], false);
        self.link_part_cleanups(f);
        let pf = self.parts.iter().find(|p| p.0 == f && p.1 == off && p.2 == pt)?.3;
        // (the parts of x.a an earlier move split out: those still there are dropped, in order, and their flags
        // cleared, so that the new value has x.a's flag alone)
        let size = self.prog.size_align(pt).0 as i32;
        let mut inner: Vec<(i32, Ty, StackSlot)> =
            self.parts.iter().filter(|p| p.0 == f && off <= p.1 && p.1 < off + size && p.3 != pf).map(|p| (p.1, p.2, p.3)).collect();
        inner.sort_by_key(|p| p.0);
        for (o, k, flag) in inner {
            self.emit_owned_drop(Owned { loc, ty: k, flag, depth: 0, off: o, extendable: true });
        }
        let (loc, ty, off) = payload.map_or((loc, pt, off), |(addr, ty)| (Loc::Ptr(addr), ty, 0));
        self.emit_owned_drop(Owned { loc, ty, flag: pf, depth: 0, off, extendable: true });
        Some(pf)
    }

    /// name (bound at loc) is a capture of the closure being lowered, held by value
    pub(crate) fn is_value_cap(&self, name: &str, loc: Loc) -> bool {
        // (the capture's binding is the first of that name: a later `let` shadows it)
        self.first_binding(name) == Some(loc) && self.caps.iter().any(|c| c.0 == name && !c.2)
    }

    /// The loc of the outermost binding of name (in a closure's body, a capture's)
    pub(crate) fn first_binding(&self, name: &str) -> Option<Loc> {
        self.scopes.iter().flat_map(|s| s.iter()).find(|b| b.0 == name).map(|b| b.1)
    }

    pub(crate) fn mark_moved_loc(&mut self, loc: Loc) {
        if let Some(f) = self.flag_of_loc(loc) {
            self.clear_flag(f);
        }
    }

    /// フラグが立っていれば drop する
    pub(crate) fn emit_owned_drop(&mut self, o: Owned) {
        let f = self.b.ins().stack_load(types::I8, o.flag, 0);
        let yes = self.b.create_block();
        let done = self.b.create_block();
        self.b.ins().brif(f, yes, &[], done, &[]);
        self.b.switch_to_block(yes);
        self.clear_flag(o.flag);
        let addr = match o.loc {
            Loc::Slot(ss) => self.b.ins().stack_addr(PTR, ss, 0),
            // (codegen.rs はスタックの一時値のアドレスを作り直していた: 支配しない枝で作られた値のため。
            //  minclif の値はフレーム上に置かれるので、そのまま使える)
            Loc::Ptr(a) => a,
            Loc::Var(v) => {
                let x = self.b.use_var(v);
                let ss = self.slot(o.ty);
                self.b.ins().stack_store(x, ss, 0);
                self.b.ins().stack_addr(PTR, ss, 0)
            }
            Loc::Zst(_) => self.b.ins().iconst(PTR, 0),
            Loc::ForTail(tail) => {
                let ptr = self.b.ins().stack_load(PTR, tail, 0);
                let start = self.b.ins().stack_load(types::I64, tail, FOR_TAIL_START);
                let end = self.b.ins().stack_load(types::I64, tail, FOR_TAIL_END);
                let first = self.elem_addr(ptr, start, o.ty);
                let len = self.b.ins().isub(end, start);
                self.drop_elems(first, len, o.ty);
                let allocation = self.b.ins().stack_load(PTR, tail, FOR_TAIL_ALLOCATION);
                let release = self.b.create_block();
                self.b.ins().brif(allocation, release, &[], done, &[]);
                self.b.switch_to_block(release);
                let capacity = if self.global_hook("__exr_global_box_free").is_some() {
                    self.b.ins().stack_load(types::I64, tail, FOR_TAIL_CAPACITY)
                } else { end };
                self.free(allocation, Ty::Slice(intern(o.ty)), Some(capacity));
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(done);
                return;
            }
        };
        let addr = self.addr_plus(addr, o.off);
        self.drop_in_place(addr, o.ty);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
    }

    /// addr にある t の値を drop する (drop glue の呼び出し)
    pub(crate) fn drop_in_place(&mut self, addr: Value, t: Ty) {
        if !self.needs_drop(t) {
            return;
        }
        let Some(&g) = self.prog.index.get(crate::prelude::DROP_GLUE) else {
            return;
        };
        let iid = {
            let mut ins = self.insts.lock().unwrap();
            match ins.request(self.prog, g, vec![t]) {
                Ok(i) => i,
                Err(_) => return,
            }
        };
        self.requested.push(iid);
        let sig = self.insts.lock().unwrap().sig(self.prog, iid).clone();
        let f = self.fref(iid, &sig);
        self.call_abi(f, &sig, &[addr]);
    }

    /// スコープを閉じる: そのスコープのローカル変数を逆順に drop する
    pub(crate) fn pop_scope(&mut self) {
        self.bk_dead_scope(SP);
        let depth = self.scopes.len() - 1;
        while self.owned.last().is_some_and(|o| o.depth >= depth) {
            let o = self.owned.pop().unwrap();
            self.emit_owned_drop(o);
        }
        self.scopes.pop();
    }

    /// 早期脱出 (return / break / continue): 深さ depth 以上のローカル変数と temps[t..] を drop する
    pub(crate) fn drop_for_exit(&mut self, depth: usize, t: usize) {
        // (a temporary's depth is the number of scopes open where it was made: it outlives the locals of the scopes
        // opened after it (a scrutinee's temporaries and the arm's bindings, `match f().g() { (a, _) => return }`),
        // and goes before those of the scope its statement is in)
        let mut temps = self.temps[t.min(self.temps.len())..].to_vec();
        let locals: Vec<Owned> = self.owned.iter().filter(|o| o.depth >= depth).copied().collect();
        for o in locals.into_iter().rev() {
            while let Some(i) = temps.iter().rposition(|l| l.depth > o.depth) {
                let l = temps.remove(i);
                self.emit_owned_drop(l);
            }
            self.emit_owned_drop(o);
        }
        for l in temps.into_iter().rev() {
            self.emit_owned_drop(l);
        }
    }

    /// 文の終わり: temps[t..] を drop して捨てる
    pub(crate) fn drop_temps(&mut self, t: usize) {
        while self.temps.len() > t {
            let o = self.temps.pop().unwrap();
            self.emit_owned_drop(o);
        }
    }

    /// ブロックの末尾の式・match の arm の一時値は、その場で drop する (Rust 2024 と同じ)。
    /// 分岐の中で作った値を文の終わりで触ると支配関係が崩れるため。結果そのものの一時値は残す
    pub(crate) fn drop_tail_temps(&mut self, t: usize, result: V) {
        if result.1 == Ty::Never {
            self.temps.truncate(t.min(self.temps.len()));
            return;
        }
        let keep: Vec<Owned> =
            self.temps[t.min(self.temps.len())..].iter().filter(|o| result.0.is_some_and(|v| o.loc == Loc::Ptr(v))).copied().collect();
        let rest: Vec<Owned> = self.temps.drain(t.min(self.temps.len())..).collect();
        for o in rest.into_iter().rev() {
            if !keep.iter().any(|k| k.loc == o.loc) {
                self.emit_owned_drop(o);
            }
        }
        self.temps.extend(keep);
    }

    /// Extend the initializer a `ref` binding borrows, including remainder owners added by a partial move.
    pub(crate) fn extend_value_temp(&mut self, t: usize, value: Option<StackSlot>, remainder_start: usize) {
        let start = t.min(self.temps.len());
        let ts: Vec<Owned> = self.temps.drain(start..).collect();
        let depth = self.scopes.len() - 1;
        let first_owner = self.owned.len();
        for (i, mut owner) in ts.into_iter().enumerate().rev() {
            if owner.extendable && (value == Some(owner.flag) || start + i >= remainder_start) {
                owner.depth = depth;
                self.owned.push(owner);
            } else {
                self.emit_owned_drop(owner);
            }
        }
        self.owned[first_owner..].reverse();
    }

    /// let の初期化式の一時値は、ブロックの終わりまで延ばす (rustc の一時値の寿命延長の近似)
    pub(crate) fn extend_temps(&mut self, t: usize) {
        let depth = self.scopes.len() - 1;
        let ts: Vec<Owned> = self.temps.drain(t.min(self.temps.len())..).collect();
        for &o in ts.iter().rev().filter(|o| !o.extendable) {
            self.emit_owned_drop(o);
        }
        for mut o in ts.into_iter().filter(|o| o.extendable) {
            o.depth = depth;
            self.owned.push(o);
        }
    }

    /// A let whose value may hold a reference only by a `dyn Trait` with no lifetime (`Option<Box<dyn FnOnce() +
    /// Send>>`, borrowck::has_refs_with's elided_dyn): its guards go at the end of the let, as rustc drops them (`let
    /// job = jobs.lock().unwrap().pop();` must not hold the lock while the job runs, nor `let last =
    /// c.borrow_mut().pop();` the RefCell's borrow), and the rest stay to the block's end, as extend_temps keeps them
    /// for a value that may hold a reference (a `Box::new(String::new().as_str())` made into a `Box<dyn Debug>`, which
    /// rustc rejects (E0716), would otherwise point at a String gone)
    pub(crate) fn extend_temps_but_guards(&mut self, t: usize) {
        let depth = self.scopes.len() - 1;
        let ts: Vec<Owned> = self.temps.drain(t.min(self.temps.len())..).collect();
        let kept: Vec<bool> = ts.iter().map(|o| o.extendable && !self.guard_ty(o.ty)).collect();
        for (&o, _) in ts.iter().zip(&kept).rev().filter(|(_, k)| !**k) {
            self.emit_owned_drop(o);
        }
        for (mut o, _) in ts.into_iter().zip(kept).filter(|(_, k)| *k) {
            o.depth = depth;
            self.owned.push(o);
        }
    }

    /// A guard of the prelude's, whose drop releases a lock or a borrow (`MutexGuard`, a RefCell's `Ref` / `RefMut`, a
    /// `StdoutLock`), or a Result or an Option of one (`m.lock()`'s LockResult, `m.try_lock().ok()`)
    fn guard_ty(&self, t: Ty) -> bool {
        let Ty::Struct(s) = t else { return false };
        let base = self.prog.base_of(s);
        if !self.prog.is_prelude_struct(base) {
            return false;
        }
        match self.prog.structs[base as usize].name.as_str() {
            "MutexGuard" | "RwLockReadGuard" | "RwLockWriteGuard" | "Ref" | "RefMut" | "PeekMut" | "StdoutLock" | "StderrLock" | "StdinLock" => true,
            "Result" | "Option" => self.prog.structs[s as usize].args.first().is_some_and(|&a| self.guard_ty(a)),
            _ => false,
        }
    }

    /// GlobalAlloc::dealloc needs the layout used for allocation. For a
    /// trait object or slice recover it from the live pointer metadata.
    pub(crate) fn free(&mut self, p: Value, ty: Ty, metadata: Option<Value>) {
        if let Some(id) = self.global_hook("__exr_global_box_free") {
            let (size, align) = if let Some(meta) = metadata {
                self.unsized_size_align(meta, ty)
            } else {
                let (size, align) = self.prog.size_align(ty);
                (self.b.ins().iconst(types::I64, size as i64), self.b.ins().iconst(types::I64, align as i64))
            };
            let f = self.fref(id, &self.prog.sigs[id as usize].clone());
            self.b.ins().call(f, &[p, size, align]);
            return;
        }
        if let Some(&fr) = self.prog.index.get(crate::prelude::BOX_FREE) {
            let sig = self.prog.sigs[fr as usize].clone();
            let f = self.fref(fr, &sig);
            self.b.ins().call(f, &[p]);
        }
    }

    /// vtable の中で drop glue が入っている位置 (メソッドの後ろ)
    pub(crate) fn vtable_drop_index(&self, tr: &str) -> usize {
        // (the trait's methods and its supertraits', as the vtable holds them)
        if crate::ast_summary::parse_fn_bound(tr).is_some() {
            1
        } else if self.prog.traits.contains_key(tr) {
            self.prog.dyn_vtable_methods(tr).count()
        } else {
            let base = tr.split('<').next().unwrap_or(tr).trim();
            self.prog.dyn_vtable_methods(base).count()
        }
    }

    /// vtable の drop の欄: t の drop glue (要らなければ u32::MAX = null)
    pub(crate) fn vtable_drop_entry(&mut self, t: Ty) -> u32 {
        if !self.needs_drop(t) {
            return u32::MAX;
        }
        let Some(&g) = self.prog.index.get(crate::prelude::DROP_GLUE) else {
            return u32::MAX;
        };
        let mut ins = self.insts.lock().unwrap();
        match ins.request(self.prog, g, vec![t]) {
            Ok(i) => {
                drop(ins);
                self.requested.push(i);
                i
            }
            Err(_) => u32::MAX,
        }
    }

    /// If Drop::drop panics, its fields still have to be destroyed in declaration
    /// order. Register the active variant only, then unlink it on normal return.
    #[cold]
    fn guard_drop_fields(&mut self, sid: u32, p: Value) -> Option<Value> {
        let head = self.save_cleanup_head()?;
        let sd = &self.prog.structs[sid as usize];
        let fields: Vec<_> = if sd.is_enum {
            sd.variants.iter().map(|v| (Some(v.discr), &v.fields)).collect()
        } else {
            vec![(None, &sd.fields)]
        };
        let tag = sd.is_enum.then(|| self.load_tag(p, 0, sid));
        for (discr, fs) in fields {
            if !fs.iter().any(|f| self.needs_drop(f.1)) { continue; }
            let next = tag.zip(discr).map(|(tag, d)| {
                let yes = self.b.create_block();
                let next = self.b.create_block();
                let c = self.tag_eq(tag, d);
                self.b.ins().brif(c, yes, &[], next, &[]);
                self.b.switch_to_block(yes);
                next
            });
            for field in fs.iter().rev() {
                if self.needs_drop(field.1) {
                    let flag = self.new_flag(true);
                    self.register_cleanup(Loc::Ptr(p), field.1, flag, field.2 as i32);
                }
            }
            if let Some(next) = next {
                self.b.ins().jump(next, &[]);
                self.b.switch_to_block(next);
            }
        }
        Some(head)
    }

    // As each field starts dropping, leave only its successors armed for unwinding.
    fn drop_fields(&mut self, p: Value, fields: &[(Ty, u32)]) {
        let head = if fields.len() > 1 { self.save_cleanup_head() } else { None };
        let mut flags = Vec::new();
        if head.is_some() {
            for &(ty, off) in fields.iter().skip(1).rev() {
                let flag = self.new_flag(true);
                self.register_cleanup(Loc::Ptr(p), ty, flag, off as i32);
                flags.push(flag);
            }
        }
        for (index, &(ty, off)) in fields.iter().enumerate() {
            if index > 0 && let Some(flag) = flags.pop() {
                self.clear_flag(flag);
            }
            let addr = self.addr_plus(p, off as i32);
            self.drop_in_place(addr, ty);
        }
        if let Some(head) = head { self.restore_cleanup_head(head); }
    }

    // Until the pointee returns from Drop, the allocation must be released
    // by unwinding as well. Save the dynamic layout for a custom allocator.
    pub(super) fn guard_allocation(&mut self, ptr: Value, ty: Ty, meta: Option<Value>) -> Option<Value> {
        let global = self.global_hook("__exr_global_cleanup_allocation");
        let helper = global.or_else(|| self.global_hook("__exr_cleanup_allocation"))?;
        let head = self.save_cleanup_head()?;
        let data = if global.is_some() {
            let (size, align) = if let Some(meta) = meta {
                self.unsized_size_align(meta, ty)
            } else {
                let (size, align) = self.prog.size_align(ty);
                (self.b.ins().iconst(types::I64, size as i64), self.b.ins().iconst(types::I64, align as i64))
            };
            let layout = self.b.create_stack_slot(24, 8);
            self.b.ins().stack_store(ptr, layout, 0);
            self.b.ins().stack_store(size, layout, 8);
            self.b.ins().stack_store(align, layout, 16);
            self.b.ins().stack_addr(PTR, layout, 0)
        } else { ptr };
        let flag = self.new_flag(true);
        self.register_cleanup_callback(data, flag, None, helper, Ty::U8);
        Some(head)
    }

    /// `__exr_drop_in_place::<T>(p: *mut T)` の本体
    pub(crate) fn drop_glue_body(&mut self, sig: &FnSig) -> R<()> {
        let entry = self.b.create_block();
        self.b.switch_to_block(entry);
        self.b.seal_block(entry);
        let p = self.entry_params(sig)[0];
        let Some(Ty::Ptr(_, t)) = sig.params.first() else {
            return Err("internal: bad drop glue signature".into());
        };
        let t = **t;
        match t {
            Ty::Box(Ty::Dyn(tr)) => {
                // 中身の型は vtable の drop 欄が知っている。data が 0 ならムーブ済み
                let data = self.load_pointer_word(p, 0);
                let live = self.b.create_block();
                let out = self.b.create_block();
                self.b.ins().brif(data, live, &[], out, &[]);
                self.b.switch_to_block(live);
                let vt = self.load_fat_metadata(p, 0);
                let guard = self.guard_allocation(data, Ty::Dyn(tr), Some(vt));
                let idx = self.vtable_drop_index(tr);
                let dfn = self.b.ins().load(PTR, mf(), vt, 8 * idx as i32);
                let call = self.b.create_block();
                let done = self.b.create_block();
                self.b.ins().brif(dfn, call, &[], done, &[]);
                self.b.switch_to_block(call);
                let mut s = Signature::default();
                s.params.push(AbiParam::new(PTR));
                let sr = self.b.import_signature(s);
                self.b.ins().call_indirect(sr, dfn, &[data]);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(done);
                if let Some(head) = guard { self.restore_cleanup_head(head); }
                self.free(data, Ty::Dyn(tr), Some(vt));
                self.b.ins().jump(out, &[]);
                self.b.switch_to_block(out);
            }
            Ty::Box(Ty::Slice(e)) => {
                // (pointer, length): each element, then the allocation. A null pointer is moved out
                let ptr = self.load_pointer_word(p, 0);
                let live = self.b.create_block();
                let out = self.b.create_block();
                self.b.ins().brif(ptr, live, &[], out, &[]);
                self.b.switch_to_block(live);
                if self.needs_drop(**e) {
                    let n = self.load_fat_metadata(p, 0);
                    let guard = self.guard_allocation(ptr, Ty::Slice(e), Some(n));
                    self.drop_elems(ptr, n, **e);
                    if let Some(head) = guard { self.restore_cleanup_head(head); }
                }
                // Default for Box<[T]> uses an aligned dangling pointer.
                // Other empty boxes can still own a real allocation.
                let align = self.prog.size_align(**e).1;
                let allocated = self.b.ins().icmp_imm(IntCC::NotEqual, ptr, i64::from(align));
                let release = self.b.create_block();
                self.b.ins().brif(allocated, release, &[], out, &[]);
                self.b.switch_to_block(release);
                let length = self.load_fat_metadata(p, 0);
                self.free(ptr, Ty::Slice(e), Some(length));
                self.b.ins().jump(out, &[]);
                self.b.switch_to_block(out);
            }
            // (a box of a struct with an unsized tail: (pointer, length or vtable), as `Box<[T]>` / `Box<dyn Tr>`)
            Ty::Box(inner) if inner.is_dst_struct() => {
                let ptr = self.load_pointer_word(p, 0);
                let live = self.b.create_block();
                let out = self.b.create_block();
                self.b.ins().brif(ptr, live, &[], out, &[]);
                self.b.switch_to_block(live);
                let meta = self.load_fat_metadata(p, 0);
                let guard = self.guard_allocation(ptr, *inner, Some(meta));
                self.drop_dst_struct(ptr, meta, *inner)?;
                if let Some(head) = guard { self.restore_cleanup_head(head); }
                // (an empty one at the aligned dangling pointer of `Box<[T]>`'s Default owns no allocation: bstr's
                // `Box<BStr>` of `Box::default()`)
                let (size, align) = self.unsized_size_align(meta, *inner);
                let empty = self.b.ins().icmp_imm(IntCC::Equal, size, 0);
                let dangling = self.b.ins().icmp(IntCC::Equal, ptr, align);
                let unallocated = self.b.ins().band(empty, dangling);
                let release = self.b.create_block();
                self.b.ins().brif(unallocated, out, &[], release, &[]);
                self.b.switch_to_block(release);
                self.free(ptr, *inner, Some(meta));
                self.b.ins().jump(out, &[]);
                self.b.switch_to_block(out);
            }
            Ty::Box(inner) => {
                let ptr = self.load_pointer_word(p, 0);
                let live = self.b.create_block();
                let out = self.b.create_block();
                // Box<str> uses the same dangling address as Box<[u8]>.
                // An empty string with reserved capacity still owns its buffer.
                let allocated = if *inner == Ty::Str {
                    self.b.ins().icmp_imm(IntCC::UnsignedGreaterThan, ptr, 1)
                } else {
                    ptr
                };
                self.b.ins().brif(allocated, live, &[], out, &[]);
                self.b.switch_to_block(live);
                let guard = if self.needs_drop(*inner) { self.guard_allocation(ptr, *inner, None) } else { None };
                self.drop_in_place(ptr, *inner);
                if let Some(head) = guard { self.restore_cleanup_head(head); }
                let meta = if *inner == Ty::Str { Some(self.load_fat_metadata(p, 0)) } else { None };
                self.free(ptr, *inner, meta);
                self.b.ins().jump(out, &[]);
                self.b.switch_to_block(out);
            }
            Ty::Array(e, n) => {
                let n = self.b.ins().iconst(types::I64, n as i64);
                self.drop_elems(p, n, *e);
            }
            // (`drop_in_place::<dyn Tr>(p)` / `::<[T]>(p)`, an Rc's or Arc's value: p is the address of the (data,
            // metadata) pair; the value is dropped where it is, its memory is not freed)
            Ty::Dyn(tr) => {
                let data = self.load_pointer_word(p, 0);
                let vt = self.load_fat_metadata(p, 0);
                self.vtable_drop_call(vt, tr.as_str(), data);
            }
            Ty::Slice(e) => {
                let data = self.load_pointer_word(p, 0);
                let n = self.load_fat_metadata(p, 0);
                self.drop_elems(data, n, *e);
            }
            // (`drop_in_place::<Wrap<[T]>>(p)`: p is the address of the (data, metadata) pair)
            Ty::Struct(_) if t.is_dst_struct() => {
                let data = self.load_pointer_word(p, 0);
                let meta = self.load_fat_metadata(p, 0);
                self.drop_dst_struct(data, meta, t)?;
            }
            Ty::Struct(sid) => {
                // 先に `impl Drop` の drop(&mut self)、それからフィールド
                if self.prog.drop_impls.contains(&self.prog.base_of(sid)) {
                    if let Some(m) = self.prog.std_method(sid, "drop") {
                        let recv = [Ty::Ref(true, intern(t))];
                        let mut fid = m;
                        let ms = &self.prog.sigs[m as usize];
                        if ms.is_generic() {
                            let mut sol = vec![None; ms.generics.len()];
                            if let Some(st) = ms.self_ty {
                                self.prog.match_ty(st, t, &mut sol);
                            }
                            fid = self.resolve_call(m, &recv, sol, None, SP)?.0;
                        }
                        let fs = self.insts.lock().unwrap().sig(self.prog, fid).clone();
                        let f = self.fref(fid, &fs);
                        let guard = if self.prog.struct_item.get(self.prog.base_of(sid) as usize)
                            .is_some_and(|&i| i < self.prog.prelude_from)
                        {
                            self.guard_drop_fields(sid, p)
                        } else if self.std_struct_name(sid) == "Vec" && self.prog.index.contains_key("__exr_cleanup_head")
                            && let [element] = self.prog.structs[sid as usize].args.as_slice()
                            && self.needs_drop(*element)
                        {
                            // Vec::clear drops the tail. If that unwinds, free the
                            // backing buffer using its capacity, not its length.
                            let element = intern(*element);
                            let fields = &self.prog.structs[sid as usize].fields;
                            let ptr = self.load_pointer_word(p, fields[0].2 as i32);
                            let cap = self.b.ins().load(types::I64, mf(), p, fields[1].2 as i32);
                            self.guard_allocation(ptr, Ty::Slice(element), Some(cap))
                        } else { None };
                        self.call_abi(f, &fs, &[p]);
                        if let Some(head) = guard { self.restore_cleanup_head(head); }
                    }
                }
                let sd = &self.prog.structs[sid as usize];
                if sd.is_enum {
                    let vs: Vec<(i128, Vec<(Ty, u32)>)> = sd
                        .variants
                        .iter()
                        .map(|v| (v.discr, v.fields.iter().filter(|f| self.needs_drop(f.1)).map(|f| (f.1, f.2)).collect()))
                        .collect();
                    let tag = self.load_tag(p, 0, sid);
                    for (d, fs) in vs {
                        if fs.is_empty() {
                            continue;
                        }
                        let yes = self.b.create_block();
                        let next = self.b.create_block();
                        let c = self.tag_eq(tag, d);
                        self.b.ins().brif(c, yes, &[], next, &[]);
                        self.b.switch_to_block(yes);
                        self.drop_fields(p, &fs);
                        self.b.ins().jump(next, &[]);
                        self.b.switch_to_block(next);
                    }
                } else {
                    let fs: Vec<(Ty, u32)> = sd.fields.iter().filter(|f| self.needs_drop(f.1)).map(|f| (f.1, f.2)).collect();
                    self.drop_fields(p, &fs);
                }
            }
            _ => {}
        }
        self.b.ins().return_(&[]);
        Ok(())
    }
}

/// Whether p binds a name by value (not `ref`, not behind a `&` pattern): a move out of the place it matches, when the
/// type is not Copy. (A capitalized name is taken for a unit variant or a constant)
fn binds_by_value(p: &Pat) -> bool {
    match p {
        Pat::Ident(false, _, n, sub) => n.starts_with(|c: char| c.is_lowercase() || c == '_') || sub.as_deref().is_some_and(binds_by_value),
        Pat::Ident(true, _, _, Some(q)) => binds_by_value(q),
        Pat::Tuple(v) | Pat::TupleStruct(_, v) | Pat::Slice(v) | Pat::Or(v, _) => v.iter().any(binds_by_value),
        Pat::Struct(_, fs, _) => fs.iter().any(|f| binds_by_value(&f.1)),
        _ => false,
    }
}

/// Whether p has a `ref` / `ref mut` binding
fn binds_by_ref(p: &Pat) -> bool {
    match p {
        Pat::Ident(r, _, _, sub) => *r || sub.as_deref().is_some_and(binds_by_ref),
        Pat::Ref(_, q) => binds_by_ref(q),
        Pat::Tuple(v) | Pat::TupleStruct(_, v) | Pat::Slice(v) | Pat::Or(v, _) => v.iter().any(binds_by_ref),
        Pat::Struct(_, fs, _) => fs.iter().any(|f| binds_by_ref(&f.1)),
        _ => false,
    }
}

fn has_or(p: &Pat) -> bool {
    match p {
        Pat::Or(_, _) => true,
        Pat::Ident(_, _, _, Some(q)) | Pat::Ref(_, q) => has_or(q),
        Pat::Tuple(v) | Pat::TupleStruct(_, v) | Pat::Slice(v) => v.iter().any(has_or),
        Pat::Struct(_, fs, _) => fs.iter().any(|f| has_or(&f.1)),
        _ => false,
    }
}

/// The alternatives of a pattern with or-patterns inside, left to right (`(a | b, c | d)`: `(a, c)`, `(a, d)`, ..)
/// How many alternatives or_alts makes of a pattern (saturating), without making them
fn alt_count(p: &Pat) -> usize {
    match p {
        Pat::Or(v, _) => v.iter().map(alt_count).fold(0, usize::saturating_add),
        Pat::Ident(_, _, _, Some(q)) | Pat::Ref(_, q) => alt_count(q),
        Pat::Tuple(v) | Pat::TupleStruct(_, v) | Pat::Slice(v) => v.iter().map(alt_count).fold(1, usize::saturating_mul),
        Pat::Struct(_, fs, _) => fs.iter().map(|f| alt_count(&f.1)).fold(1, usize::saturating_mul),
        _ => 1,
    }
}

fn or_alts(p: &Pat) -> Vec<Pat> {
    // (the product of the parts' alternatives, the first part varying slowest)
    fn product(parts: &[Pat]) -> Vec<Vec<Pat>> {
        let mut out: Vec<Vec<Pat>> = vec![vec![]];
        for q in parts {
            let alts = or_alts(q);
            let mut next = vec![];
            for o in &out {
                for a in &alts {
                    let mut v = o.clone();
                    v.push(a.clone());
                    next.push(v);
                }
            }
            out = next;
            if out.len() > 64 {
                break;
            }
        }
        out
    }
    match p {
        Pat::Or(v, _) => v.iter().flat_map(or_alts).collect(),
        Pat::Ident(r, m, n, Some(q)) => or_alts(q).into_iter().map(|a| Pat::Ident(*r, *m, n.clone(), Some(Box::new(a)))).collect(),
        Pat::Ref(m, q) => or_alts(q).into_iter().map(|a| Pat::Ref(*m, Box::new(a))).collect(),
        Pat::Tuple(v) => product(v).into_iter().map(Pat::Tuple).collect(),
        Pat::TupleStruct(path, v) => product(v).into_iter().map(|x| Pat::TupleStruct(path.clone(), x)).collect(),
        Pat::Slice(v) => product(v).into_iter().map(Pat::Slice).collect(),
        Pat::Struct(path, fs, rest) => {
            let ps: Vec<Pat> = fs.iter().map(|f| f.1.clone()).collect();
            product(&ps)
                .into_iter()
                .map(|x| Pat::Struct(path.clone(), fs.iter().map(|f| f.0.clone()).zip(x).collect(), *rest))
                .collect()
        }
        p => vec![p.clone()],
    }
}

/// a number literal without a suffix, or a tuple of them (`(0, 0)`): its type is not fixed by itself
fn lit_scrutinee(e: &Expr) -> bool {
    match strip_paren(e) {
        e @ (Expr::Lit(..) | Expr::Unary(..)) => lit_suffix(e) == Some(false),
        Expr::Tuple(xs) => !xs.is_empty() && xs.iter().all(lit_scrutinee),
        _ => false,
    }
}

/// a range pattern's start as a pattern of its own (`usize::MIN..=5`: `usize::MIN`)
fn range_end_pat(e: &Expr) -> Option<Pat> {
    match strip_paren(e) {
        Expr::Path(None, p) => Some(Pat::Path(p.clone())),
        e @ (Expr::Lit(..) | Expr::Path(Some(_), _)) => Some(Pat::Lit(Box::new(e.clone()))),
        _ => None,
    }
}

/// a number literal (or its negation): whether it has a type suffix. None: not a number literal
fn lit_suffix(e: &Expr) -> Option<bool> {
    match strip_paren(e) {
        Expr::Lit(t, _) => match super::lit::lit(t)? {
            super::lit::Lit::Int(i) => Some(!i.suffix().is_empty()),
            super::lit::Lit::Float(f) => Some(!f.suffix().is_empty()),
            _ => None,
        },
        Expr::Unary(op, x, _) if op == "-" => lit_suffix(x),
        _ => None,
    }
}

/// A closure in e (a match guard) whose body moves one of names out: that capture, and where it moves
/// The names a pattern binds by `ref mut`
fn ref_mut_names(p: &Pat, out: &mut Vec<String>) {
    match p {
        Pat::Ident(by_ref, m, n, sub) => {
            if *by_ref && *m {
                out.push(n.clone());
            }
            if let Some(q) = sub {
                ref_mut_names(q, out);
            }
        }
        Pat::Ref(_, q) => ref_mut_names(q, out),
        Pat::Or(v, _) | Pat::Tuple(v) | Pat::TupleStruct(_, v) | Pat::Slice(v) => v.iter().for_each(|q| ref_mut_names(q, out)),
        Pat::Struct(_, fs, _) => fs.iter().for_each(|f| ref_mut_names(&f.1, out)),
        _ => {}
    }
}

/// Where a guard assigns through one of names (`*r = ..`) or borrows it mutably (`&mut *r`, `&mut r`), in a closure
/// too: the position, the name, and whether it assigns. A block's `let` that binds a name again ends it there
fn guard_mut_use(e: &Expr, names: &[String]) -> Option<(crate::parse::Pos, String, bool)> {
    if names.is_empty() {
        return None;
    }
    // (a closure's parameters are its own: `|r: &mut i32| { *r = 2; true }` writes no arm's `r`)
    if let Expr::Closure(_, inputs, _, body, _) = e {
        let mut bound = vec![];
        for (p, _) in inputs {
            crate::ast_closure::pat_idents(p, &mut bound);
        }
        let cur: Vec<String> = names.iter().filter(|n| !bound.contains(n)).cloned().collect();
        return guard_mut_use(body, &cur);
    }
    let named = |x: &Expr| -> Option<String> {
        let mut x = strip_paren(x);
        if let Expr::Unary(op, i, _) = x {
            if op == "*" {
                x = strip_paren(i);
            }
        }
        match x {
            Expr::Path(None, p) if p.segs.len() == 1 && names.contains(&p.segs[0].name) => Some(p.segs[0].name.clone()),
            _ => None,
        }
    };
    match e {
        Expr::Assign(l, _, _) | Expr::AssignOp(_, l, _, _) if matches!(strip_paren(l), Expr::Unary(op, ..) if op == "*") => {
            if let Some(n) = named(l) {
                return Some((borrowck::pos(e), n, true));
            }
        }
        Expr::Ref(true, x) => {
            if let Some(n) = named(x) {
                return Some((borrowck::pos(e), n, false));
            }
        }
        Expr::Block(_, _, b) => {
            let mut cur = names.to_vec();
            for st in &b.stmts {
                match st {
                    crate::parse::Stmt::Let(p, _, init, ..) => {
                        if let Some(f) = init.as_ref().and_then(|x| guard_mut_use(x, &cur)) {
                            return Some(f);
                        }
                        let mut bound = vec![];
                        crate::ast_closure::pat_idents(p, &mut bound);
                        cur.retain(|n| !bound.contains(n));
                    }
                    crate::parse::Stmt::Expr(x, _) => {
                        if let Some(f) = guard_mut_use(x, &cur) {
                            return Some(f);
                        }
                    }
                    _ => {}
                }
            }
            return None;
        }
        _ => {}
    }
    let mut found = None;
    crate::ast_closure::each_child_pub(e, &mut |c| {
        if found.is_none() {
            found = guard_mut_use(c, names);
        }
    });
    found
}

fn guard_closure_move(e: &Expr, names: &[String], by: crate::ast_closure::MovesBy) -> Option<(String, crate::parse::Pos)> {
    if names.is_empty() {
        return None;
    }
    // (a `move` closure takes what it names by value when it is made: one of names it names is moved there, even if
    // its body only borrows it)
    if let Expr::Closure(true, _, _, _, at) = e {
        if let Some(n) = crate::ast_closure::free_vars(e).into_iter().find(|n| names.contains(n)) {
            return Some((n, *at));
        }
    }
    if let Expr::Closure(..) = e {
        return crate::ast_closure::move_site_by(e, names, by);
    }
    // (a `let` in a block of the guard binds a name again: past it, the name is not the arm's binding)
    if let Expr::Block(_, _, b) = e {
        let mut cur = names.to_vec();
        for st in &b.stmts {
            match st {
                crate::parse::Stmt::Let(p, _, init, els, ..) => {
                    if let Some(f) = init.as_ref().and_then(|x| guard_closure_move(x, &cur, by)) {
                        return Some(f);
                    }
                    if let Some(f) = els.as_ref().and_then(|eb| guard_closure_move(&Expr::Block(None, false, eb.clone()), &cur, by)) {
                        return Some(f);
                    }
                    let mut bound = vec![];
                    crate::ast_closure::pat_idents(p, &mut bound);
                    cur.retain(|n| !bound.contains(n));
                }
                crate::parse::Stmt::Expr(x, _) => {
                    if let Some(f) = guard_closure_move(x, &cur, by) {
                        return Some(f);
                    }
                }
                _ => {}
            }
        }
        return None;
    }
    let mut found = None;
    crate::ast_closure::each_child_pub(e, &mut |c| {
        if found.is_none() {
            found = guard_closure_move(c, names, by);
        }
    });
    found
}

/// How rustc names a place through a raw pointer: `*x`, and `x.a` for `(*x).a`
pub(crate) fn raw_place_text(e: &Expr) -> String {
    fn go(e: &Expr, top: bool) -> String {
        match strip_paren(e) {
            Expr::Path(_, p) => p.segs.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join("::"),
            Expr::Field(b, f, _) => format!("{}.{f}", go(b, false)),
            Expr::Index(b, _, _) => format!("{}[_]", go(b, false)),
            Expr::Unary(op, b, _) if op == "*" => if top { format!("*{}", go(b, false)) } else { go(b, false) },
            _ => "..".into(),
        }
    }
    go(e, true)
}

impl Cx<'_> {
    /// e is a place written through a `*const` pointer (`*p`, `(*p).x`, `(*p)[0]`): E0594's text
    pub(crate) fn const_ptr_write(&self, e: &Expr) -> Option<String> {
        let mut cur = strip_paren(e);
        loop {
            cur = match cur {
                Expr::Field(b, ..) | Expr::Index(b, ..) => strip_paren(b),
                Expr::Unary(op, b, _) if op == "*" => {
                    match self.peek(b) {
                        Some(Ty::Ptr(false, _)) => return Some(format!("cannot assign to `{}`, which is behind a `*const` pointer (E0594)", raw_place_text(e))),
                        // (through a `*mut` (`**p = 1` with `p: *const *mut i32`): what it points to is writable, whatever
                        // reached the pointer)
                        Some(Ty::Ptr(true, _)) => return None,
                        _ => strip_paren(b),
                    }
                }
                _ => return None,
            };
        }
    }
}

/// t is a `&mut`, or holds one in an array, a tuple, a struct's field or an enum's variant (`Option<&mut T>`, whose
/// derived Copy is_copy takes to hold, as it takes every reference for Copy)
/// rustc's check of `x @ sub` (its THIR's, before the borrow check), with kind how x binds and inner what sub binds:
/// x moved and sub borrowing ("borrow of moved value"); `ref x` and sub moving ("cannot move out of value because it
/// is borrowed"), or borrowing mutably where either is `ref mut`. Then the borrow check's E0382: x moved after sub moved
/// a part of it (`a @ Some(b)` of an `Option<String>`), or all of it (`a @ b`, whole)
pub(crate) fn at_conflict(name: &str, kind: AtBind, inner: &[(AtBind, String)], whole: bool) -> Option<String> {
    let first = |f: &dyn Fn(AtBind) -> bool| inner.iter().find(|(k, _)| f(*k)).map(|(_, n)| n.as_str());
    match kind {
        AtBind::Copy => None,
        AtBind::Move => {
            if let Some(b) = first(&|k| matches!(k, AtBind::Ref(_))) {
                return Some(format!("borrow of moved value: the value is moved into `{name}`, and `{b}` borrows it after the move"));
            }
            first(&|k| k == AtBind::Move).map(|b| {
                if whole {
                    format!("use of moved value: `{name}` (the value was moved into `{b}`) (E0382)")
                } else {
                    format!("use of partially moved value: `{name}` (a part of it was moved into `{b}`) (E0382)")
                }
            })
        }
        AtBind::Ref(outer_mut) => {
            if let Some(b) = first(&|k| outer_mut && k == AtBind::Ref(true)) {
                return Some(format!("cannot borrow value as mutable more than once at a time: `{name}` and `{b}`"));
            }
            if let Some(b) = first(&|k| matches!(k, AtBind::Ref(m) if m != outer_mut)) {
                return Some(if outer_mut {
                    format!("cannot borrow value as immutable because it is also borrowed as mutable: `{name}` and `{b}`")
                } else {
                    format!("cannot borrow value as mutable because it is also borrowed as immutable: `{name}` and `{b}`")
                });
            }
            first(&|k| k == AtBind::Move).map(|b| format!("cannot move out of value because it is borrowed: `{name}` borrows it, and `{b}` moves out of it"))
        }
    }
}

pub(crate) fn holds_mut_ref(prog: &crate::program::Program, t: Ty, depth: u32) -> bool {
    if depth > 16 {
        return false;
    }
    match t {
        Ty::Ref(true, _) => true,
        Ty::Array(e, _) => holds_mut_ref(prog, *e, depth + 1),
        Ty::Struct(s) => {
            let sd = &prog.structs[s as usize];
            sd.placeholder.is_none()
                && (sd.fields.iter().any(|f| holds_mut_ref(prog, f.1, depth + 1)) || sd.variants.iter().any(|v| v.fields.iter().any(|f| holds_mut_ref(prog, f.1, depth + 1))))
        }
        _ => false,
    }
}

/// rustc's E0023 of tuple_fields' "this pattern has N fields, but the corresponding variant has M": of a tuple variant
/// or a tuple struct, "field" for one (rustc 1.100)
fn e0023(m: String, variant: bool) -> String {
    let Some((n, r)) = m.strip_prefix("this pattern has ").and_then(|r| r.split_once(" fields, but the corresponding variant has ")) else { return m };
    let (Ok(a), Ok(b)) = (n.parse::<usize>(), r.parse::<usize>()) else { return m };
    let f = |k: usize| if k == 1 { "field" } else { "fields" };
    format!("this pattern has {a} {}, but the corresponding tuple {} has {b} {} (E0023)", f(a), if variant { "variant" } else { "struct" }, f(b))
}

/// rustc's E0277 of a value whose type has no size known at compilation time (a binding by value of a `str`, a slice
/// or a trait object): unsized whatever the fn's type parameters are, so a placeholder instance reports it too
pub(crate) fn unsized_value(prog: &crate::program::Program, t: Ty) -> String {
    format!("the size for values of type `{}` cannot be known at compilation time {}", crate::traits::display_ty(prog, t), crate::traits::SOLVED_NO)
}
