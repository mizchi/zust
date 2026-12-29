use super::*;
use crate::parse::{Block, Expr, GArg, Pat, Path, Stmt};
use crate::program::{FnSig, PPath, PathTail, TyEnv};
use crate::types::{Ty, intern};
use crate::acg::clif::{TrapCode, types};
use crate::ir::{IntCC, Value};

/// A label's name (without the leading `'`, as syn's `l.ident`)
pub(crate) fn label_name(l: &str) -> String {
    l.trim_start_matches('\'').to_string()
}

/// The fallback type of an unsuffixed numeric literal.
fn numeric_literal_fallback(e: &Expr) -> Option<Ty> {
    match strip_paren(e) {
        Expr::Unary(op, operand, _) if op == "-" => numeric_literal_fallback(operand),
        Expr::Lit(token, _) => match lit::lit(token)? {
            Lit::Int(i) if i.suffix().is_empty() => Some(Ty::I32),
            Lit::Float(f) if f.suffix().is_empty() => Some(Ty::F64),
            _ => None,
        },
        _ => None,
    }
}

/// Makes a closure body an ordinary fn: `fn call(__env: (), a: _, __p1: _) { let (x, y) = __p1; body }`.
/// (as closure::synth. Given to the body's type inference (infer_ctx) to find the open argument and return types)
pub(crate) fn closure_synth(c: &Expr) -> ItemFn {
    let Expr::Closure(_, inputs, _, body, _) = c else { unreachable!() };
    let mut params: Vec<(Pat, crate::parse::Ty)> = vec![(Pat::Ident(false, false, "__env".into(), None), crate::parse::Ty::Tuple(vec![]))];
    let mut stmts: Vec<Stmt> = vec![];
    for (i, (pat, ty)) in inputs.iter().enumerate() {
        let simple = matches!(pat, Pat::Ident(false, _, _, None));
        let pat_in = if simple {
            pat.clone()
        } else {
            let id = format!("__p{i}");
            stmts.push(Stmt::Let(pat.clone(), None, Some(path_expr(&id)), None, Default::default()));
            Pat::Ident(false, false, id, None)
        };
        params.push((pat_in, ty.clone().unwrap_or(crate::parse::Ty::Infer)));
    }
    match &**body {
        Expr::Block(None, false, b) => stmts.extend(b.stmts.iter().cloned()),
        e => stmts.push(Stmt::Expr(e.clone(), false)),
    }
    ItemFn {
        attrs: vec![],
        sig: crate::parse::FnSig {
            name: "call".into(),
            generics: crate::parse::Generics::default(),
            recv: None,
            recv_ty: None,
            params,
            ret: None,
            quals: vec![],
        },
        block: Block { stmts, spos: Default::default() },
        declaration: SP,
    }
}

/// The locals that hold the operands of `<A as Shl<B>>::shl(a, b)` while its call is lowered (call_inner)
const SHIFT_OPERANDS: [&str; 2] = ["__shift_lhs", "__shift_rhs"];

impl Cx<'_> {
    /// Resolve an alias to a concrete record for a struct literal or pattern.
    /// This includes an explicit argument to `type Type<T> = T`.
    pub(crate) fn alias_struct_instance(&self, path: &Path) -> Option<u32> {
        let [seg] = path.segs.as_slice() else { return None };
        let (params, rhs) = self.prog.aliases.get(&seg.name)?;
        let explicit_parameter = !seg.args.is_empty()
            && matches!(rhs, crate::types::TySyn::Named(name) if params.contains(name));
        if !explicit_parameter && !(seg.args.is_empty() && params.is_empty() && matches!(rhs, crate::types::TySyn::App(..))) {
            return None;
        }
        match self.parse_ty(&crate::parse::Ty::Path(None, path.clone())) {
            Ok(Ty::Struct(s)) if !self.prog.structs[s as usize].is_enum && !self.prog.has_param(Ty::Struct(s)) => Some(s),
            _ => None,
        }
    }

    /// A struct or enum of the program's in t (through its arguments, references, pointers, arrays and slices) whose
    /// parameter's bound, a trait of the program's alone (`struct NeedsBound<T: Bound>`), does not hold of what t gives
    /// the parameter: (that type, the trait). Only for types without type parameters or placeholders, by the trait
    /// solver
    pub(crate) fn unmet_adt_bound(&self, t: Ty, depth: u32) -> Option<(Ty, String)> {
        let prog = self.prog;
        if depth > 8 || prog.adt_trait_bounds.is_empty() && prog.adt_signature_bounds.is_empty() {
            return None;
        }
        match t {
            Ty::Struct(sid) => {
                let sd = &prog.structs[sid as usize];
                let base = sd.base?;
                for (k, tr) in prog.adt_trait_bounds.get(&base).into_iter().flatten() {
                    let Some(&a) = sd.args.get(*k) else { continue };
                    if self.unmet_param_bound(a, tr) {
                        return Some((a, tr.trim().to_string()));
                    }
                }
                // An associated output can supply a previously unknown parameter.
                // Check a primitive against the standard string conversion bound too.
                for (k, b) in prog.adt_signature_bounds.get(&base).into_iter().flatten() {
                    let Some(&a) = sd.args.get(*k) else { continue };
                    if b == "AsRef<str>" && !prog.tdb.user.contains("AsRef")
                        && (a.is_int() || a.is_float() || matches!(a, Ty::Bool | Ty::Char | Ty::Unit))
                    {
                        return Some((a, b.clone()));
                    }
                }
                sd.args.iter().find_map(|&a| self.unmet_adt_bound(a, depth + 1))
            }
            Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => self.unmet_adt_bound(*i, depth + 1),
            _ => None,
        }
    }

    /// A declared equation such as T: Source<Item=U> constrains U even
    /// when the constructor and its expected type have already fixed it.
    pub(super) fn adt_output_mismatch(&self, sid: u32) -> Option<(u32, Ty, Ty)> {
        let prog = self.prog;
        let sd = &prog.structs[sid as usize];
        let base = sd.base?;
        let bounds = prog.adt_signature_bounds.get(&base)?;
        let names = &prog.structs[base as usize].generics;
        let concrete = |t| !prog.has_param(t) && !has_hole(prog, t) && !prog.names_placeholder(t, 0);
        bounds.iter().find_map(|(i, b)| {
            let (tr, _) = b.split_once('<')?;
            let tr = tr.trim();
            let input = *sd.args.get(*i)?;
            if !concrete(input) { return None; }
            assoc_constraints(b).into_iter().find_map(|(member, rhs)| {
                let crate::types::TySyn::Named(param) = rhs else { return None };
                let j = names.iter().position(|name| name == &param)?;
                let got = *sd.args.get(j)?;
                let want = self.adt_projection(input, tr, &member)?;
                (concrete(got) && concrete(want) && want != got).then_some((j as u32, want, got))
            })
        })
    }

    /// (E0593 / E0631 / E0271: a fn item given a field whose type is a parameter with a closure-trait bound, `S { f: hi
    /// }` or `S(hi)` for `struct S<F: Fn() -> u8>`, or a variant's: its signature is the bound's, as an argument's at a
    /// call (call_inner). A bound that names a parameter of the type's takes it from the fn. At the field's value)
    #[cold]
    pub(crate) fn fn_items_for_adt_bounds(&self, t: Ty, vi: Option<usize>, args: &[(usize, &Expr)]) -> R<()> {
        let prog = self.prog;
        let Ty::Struct(sid) = t else { return Ok(()) };
        let Some(base) = prog.structs[sid as usize].base else { return Ok(()) };
        let Some(bounds) = prog.adt_signature_bounds.get(&base) else { return Ok(()) };
        let fields = |s: u32| match vi {
            Some(v) => prog.structs[s as usize].variants.get(v).map(|v| &v.fields),
            None => Some(&prog.structs[s as usize].fields),
        };
        let (Some(bf), Some(inf)) = (fields(base), fields(sid)) else { return Ok(()) };
        let names: Vec<&str> = prog.structs[base as usize].generics.iter().map(String::as_str).collect();
        for &(fi, fe) in args {
            let Some(&(_, Ty::Param(k), _)) = bf.get(fi) else { continue };
            let Some(&(_, Ty::Fn(ft), _)) = inf.get(fi) else { continue };
            let Expr::Path(None, fp) = strip_paren(fe) else { continue };
            let Some(fid) = self.fn_item(strip_paren(fe)) else { continue };
            let name = fp.segs.last().map_or("", |s| s.name.as_str());
            for (_, b) in bounds.iter().filter(|(bk, _)| *bk == k as usize) {
                let Some((_, ps, ret)) = crate::ast_summary::parse_fn_bound(b) else { continue };
                if ps.len() != ft.params.len() {
                    let s = |n: usize| if n == 1 { "" } else { "s" };
                    let m = format!("function is expected to take {} argument{}, but it takes {} argument{} (E0593)", ps.len(), s(ps.len()), ft.params.len(), s(ft.params.len()));
                    return Err(self.at(err_pos(fe), m));
                }
                for (w, &g) in ps.iter().zip(&ft.params) {
                    let Ok(w) = prog.resolve_bound_g(w, &names, None) else { continue };
                    if w != g && self.plain_result(w, true, 0) && self.plain_result(g, true, 0) && !prog.has_param(w) && !prog.has_param(g) {
                        let m = format!("type mismatch in function arguments: expected `{}`, found `{}` (E0631)", prog.tn(w), prog.tn(g));
                        return Err(self.at(err_pos(fe), m));
                    }
                }
                let Ok(want) = prog.resolve_bound_g(&ret, &names, None) else { continue };
                if let Some(got) = self.fn_item_result_differs(Some(fid), ft.ret, want, true, false) {
                    return Err(self.at(err_pos(fe), format!("expected `{name}` to return `{}`, but it returns `{got}` (E0271)", prog.tn(want))));
                }
            }
        }
        Ok(())
    }

    fn adt_projection(&self, input: Ty, tr: &str, member: &str) -> Option<Ty> {
        let prog = self.prog;
        if prog.tdb.user.contains(tr) {
            return prog.unique_assoc_of_targs(input, tr, &[], member);
        }
        if tr == "IntoIterator" && member == "Item" && !prog.user_traits.contains(tr) {
            return prog.std_into_iter_assoc(input, member)
                .or_else(|| prog.implements(input, "Iterator").then(|| prog.assoc_of(input, member)).flatten());
        }
        None
    }

    /// (a parameter of a struct or enum that only a closure-trait bound's signature names, `R` of `struct S<F: Fn() ->
    /// R, R>`: what the value given for the bounded parameter takes and returns, as rustc infers it from the bound)
    #[cold]
    pub(crate) fn sol_from_adt_bounds(&self, base: u32, sol: &mut [Option<Ty>]) {
        let prog = self.prog;
        let Some(bounds) = prog.adt_signature_bounds.get(&base) else { return };
        let names = &prog.structs[base as usize].generics;
        for (k, b) in bounds {
            let Some(Some(t)) = sol.get(*k).copied() else { continue };
            if let Some((tr, _)) = b.split_once('<')
                && !prog.has_param(t) && !has_hole(prog, t) && !prog.names_placeholder(t, 0)
            {
                for (member, rhs) in assoc_constraints(b) {
                    if let crate::types::TySyn::Named(param) = rhs
                        && let Some(j) = names.iter().position(|g| g == &param)
                        && sol.get(j).is_some_and(Option::is_none)
                        && let Some(got) = self.adt_projection(t, tr.trim(), &member)
                        && !prog.has_param(got) && !has_hole(prog, got) && !prog.names_placeholder(got, 0)
                    {
                        sol[j] = Some(got);
                    }
                }
            }
            let Some((ps, ret)) = prog.callable_sig(t) else { continue };
            let Some((_, bps, bret)) = crate::ast_summary::parse_fn_bound(b) else { continue };
            if bps.len() != ps.len() {
                continue;
            }
            for (syn, &got) in bps.iter().zip(&ps).chain([(&bret, &ret)]) {
                if let crate::types::TySyn::Named(n) = syn
                    && let Some(j) = names.iter().position(|g| g == n)
                    && sol.get(j).is_some_and(Option::is_none)
                    && !prog.has_param(got)
                    && !prog.names_placeholder(got, 0)
                {
                    sol[j] = Some(got);
                }
            }
        }
    }

    /// A unique impl for the constructor's Self bound may determine
    /// another argument by projection, e.g. `Wrapper<I, I::Item>`.
    #[cold]
    pub(crate) fn infer_from_self_bound(&self, base: u32, tr: &str, sol: &[Option<Ty>]) -> Option<Vec<Ty>> {
        let prog = self.prog;
        let mut candidates = prog.tdb.clauses.get(tr)?.iter().filter(|c| match c.self_ty {
            Some(Ty::Struct(id)) => prog.base_of(id) == base,
            None | Some(Ty::Param(_)) => true,
            _ => false,
        });
        let clause = candidates.next()?;
        let Ty::Struct(id) = clause.self_ty? else { return None };
        if candidates.next().is_some() { return None; }
        let pattern = &prog.structs[id as usize].args;
        if pattern.len() != sol.len() { return None; }
        let mut bindings = vec![None; clause.n];
        for (&ty, &value) in pattern.iter().zip(sol) {
            if let Some(value) = value && !prog.match_ty_exact(ty, value, &mut bindings) { return None; }
        }
        let bindings = bindings.into_iter().collect::<Option<Vec<_>>>()?;
        let args: Vec<_> = pattern.iter().map(|&t| prog.subst(t, &bindings)).collect();
        if args.iter().zip(sol).any(|(&t, known)| prog.has_param(t) || known.is_some_and(|k| k != t)) { return None; }
        let resolved = Ty::Struct(prog.instantiate(base, args.clone()).ok()?);
        (prog.tdb.holds(prog, resolved, tr) == crate::traits::Ans::Yes).then_some(args)
    }

    /// Whether a, the argument of a struct's or enum's parameter bounded by tr (adt_trait_bounds'), surely does not meet
    /// it: of a type parameter's placeholder by its bounds, of a type without parameters or placeholders by the trait
    /// solver, or for std's marker traits by what the type is made of
    pub(crate) fn unmet_param_bound(&self, a: Ty, tr: &str) -> bool {
        let prog = self.prog;
        let tr = tr.trim();
        // (a type parameter's placeholder, `W(t)` of an unbounded `t: T` for `struct W<T: Wf>`: by its bounds, which
        // are its whole environment (Insts::request's placeholder_lacks))
        if prog.is_placeholder_ty(a) {
            return if prog.tdb.user.contains(tr) {
                prog.tdb.placeholder_lacks_own(prog, a, tr) && prog.tdb.excludes_rigid(prog, a, tr)
            } else {
                prog.tdb.placeholder_lacks(prog, a, tr)
            };
        }
        if prog.has_param(a) || prog.names_placeholder(a, 0) {
            return false;
        }
        // (std's marker traits, `struct AssertSync<T: Sync>` given a struct with a raw pointer field, or
        // `MustBeCopy<String>`: by what the type is made of)
        if !prog.tdb.user.contains(tr) {
            return marker_surely_lacks(prog, a, tr);
        }
        prog.tdb.holds(prog, a, tr) == crate::traits::Ans::No
    }

    /// The error of unmet_adt_bound's (x, tr): one of a type parameter's placeholder holds whatever the caller's
    /// parameters are, so it is reported from a placeholder instance (marked as the solver's)
    pub(crate) fn unmet_adt_message(&self, x: Ty, tr: &str) -> String {
        let shown = crate::traits::display_ty(self.prog, x);
        // (a trait of the program's named as one of std's, `trait Sub`, under its own name)
        let tr = tr.replace("__u_", "");
        if self.prog.is_placeholder_ty(x) {
            format!("the trait bound `{shown}: {tr}` is not satisfied {}", crate::traits::SOLVED_NO)
        } else {
            format!("the trait bound `{shown}: {tr}` is not satisfied (E0277)")
        }
    }

    /// `S::<'static>(..)` with `struct S<'a, 'b>`: E0107 for another number of lifetime arguments than the type has
    /// (none given is fine: they are inferred)
    pub(crate) fn lifetime_arity(&self, sid: u32, p: &crate::parse::Path, what: &str) -> R<()> {
        // (on any segment: `E::<'static>::V::<u8>(..)`)
        let k: usize = p.segs.iter().map(|s| s.args.iter().filter(|a| matches!(a, GArg::Lifetime(_))).count()).sum();
        if k == 0 {
            return Ok(());
        }
        let base = self.prog.base_of(sid);
        let n = self.prog.adt_regions.get(&base).map_or(0, |r| r.lts.len());
        // (a std type with one lifetime that the prelude writes without it: `Cow::<'static, str>::Owned(s)`
        // (axum-core), std's `Cow<'a, B>`; `Vec::<'static, u8>` stays E0107)
        const ONE_LIFETIME: &[&str] = &["Cow", "Formatter", "Arguments", "Chars", "CharIndices", "Iter", "IterMut", "Drain", "Location"];
        if n == 0
            && k == 1
            && self.prog.struct_item.get(base as usize).is_some_and(|&i| i >= self.prog.std_items_from)
            && ONE_LIFETIME.contains(&self.prog.structs[base as usize].name.as_str())
        {
            return Ok(());
        }
        if k != n {
            let (ns, ks) = (if n == 1 { "" } else { "s" }, if k == 1 { " was" } else { "s were" });
            return err(SP, format!("{what} takes {n} lifetime argument{ns} but {k} lifetime argument{ks} supplied (E0107)"));
        }
        Ok(())
    }

    /// lifetime_arity of the program's own structs and enums a signature's type t names (not in fn pointer, `dyn` and
    /// `impl` types, nor a type parameter tps names). Not the prelude's, some of which leave out lifetimes std's have
    /// (`Cow<'a, B>`)
    /// E0616: a field of a struct or union of another module, not `pub`, where the access is written outside the
    /// module it is visible within (`s.x` with `mod a { pub struct S { x: u8 } }`). Known for the program's own
    /// structs by Program::field_priv; a position of no line (a rewrite's) is not read
    pub(crate) fn field_privacy(&self, sid: u32, fname: &str, at: Sp) -> R<()> {
        // Use the same scope as field selection and borrow checking, including
        // a generated impl's original module. Dependency spans are encoded.
        if self.origin.line_base >= 1 << 20 && !fname.as_bytes().first().is_some_and(u8::is_ascii_digit) {
            return Ok(());
        }
        if let Some((kind, name)) = self.inaccessible_field_at(sid, fname, at) {
            return Err(self.at(at, format!("field `{fname}` of {kind} `{name}` is private (E0616)")));
        }
        Ok(())
    }

    #[inline]
    pub(crate) fn inaccessible_field_at(&self, sid: u32, field: &str, at: Sp) -> Option<(&'static str, &str)> {
        if !self.user_code || at.line == 0 || self.prog.field_priv.is_none() && self.prog.tuple_field_priv.is_none() {
            return None;
        }
        // A dependency's diagnostic line is encoded separately. Use the current item's
        // physical line in the combined source when resolving its module.
        let line = (self.origin.line_base < 1 << 20).then_some(self.origin.line_base + at.line);
        self.prog.inaccessible_field(sid, field, line)
    }

    /// E0624: a method call `x.f()` of a fn of an inherent impl of another module, not `pub`, written outside the
    /// module it is visible within (Program::field_priv)
    pub(crate) fn method_privacy(&self, sid: u32, mname: &str, at: Sp) -> R<()> {
        let Some(fp) = self.prog.field_priv.as_deref() else { return Ok(()) };
        if !self.user_code || at.line == 0 || self.origin.line_base >= 1 << 20 {
            return Ok(());
        }
        let base = self.prog.structs[sid as usize].base.unwrap_or(sid);
        let Some(ms) = fp.methods.get(self.prog.structs[base as usize].name.as_str()) else { return Ok(()) };
        let Some(&(_, scope)) = ms.iter().find(|f| f.0 == mname) else { return Ok(()) };
        let line = self.prog.method_scope_line(Some(self.origin.line_base + at.line));
        match line.and_then(|line| fp.module_of(line)) {
            Some(site) if !fp.within(site, scope) => Err(self.at(at, format!("method `{mname}` is private (E0624)"))),
            _ => Ok(()),
        }
    }

    /// The type of a place `let _ = place;` names (a variable and its fields), when known: E0609 for a field its type
    /// does not have (through references and boxes; not through a `Deref` of the program's, which is not followed)
    pub(crate) fn wild_place_ty(&self, e: &Expr) -> R<Option<Ty>> {
        match e {
            Expr::Paren(x) => self.wild_place_ty(x),
            Expr::Path(None, p) if p.segs.len() == 1 => Ok(self.lookup(&p.segs[0].name).map(|x| x.1)),
            Expr::Field(x, f, sp) => {
                let Some(t) = self.wild_place_ty(x)? else { return Ok(None) };
                let mut t = t;
                while let Ty::Ref(_, i) | Ty::Box(i) = t {
                    t = *i;
                }
                let Ty::Struct(sid) = t else { return Ok(None) };
                match self.prog.field(sid, f) {
                    Some(_) if self.inaccessible_field_at(sid, f, sp.at).is_some() && self.prog.std_method(sid, "deref").is_some() => Ok(None),
                    Some((ft, _)) => {
                        self.field_privacy(sid, f, sp.at)?;
                        Ok(Some(ft))
                    }
                    None if self.prog.std_method(sid, "deref").is_some() || self.prog.is_placeholder(sid) => Ok(None),
                    None => Err(self.at(sp.at, format!("no field `{f}` on type `{}` (E0609)", self.prog.tn(t)))),
                }
            }
            _ => Ok(None),
        }
    }

    pub(crate) fn sig_lt_arity(&self, t: &crate::parse::Ty, tps: &[&str], depth: u32) -> R<()> {
        use crate::parse::Ty as PTy;
        if depth > 16 {
            return Ok(());
        }
        match t {
            PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => self.sig_lt_arity(i, tps, depth + 1),
            PTy::Tuple(ts) => ts.iter().try_for_each(|t| self.sig_lt_arity(t, tps, depth + 1)),
            PTy::Path(None, p) => {
                // (only a path that writes lifetimes may write too many or too few: most write none, and are not
                // looked up)
                if let [s] = p.segs.as_slice() {
                    if s.fn_args.is_none() && s.args.iter().any(|a| matches!(a, GArg::Lifetime(_))) && !tps.contains(&s.name.as_str()) {
                        if let Some(&sid) = self.prog.struct_index.get(&s.name) {
                            let b = self.prog.base_of(sid);
                            if self.prog.struct_item.get(b as usize).is_some_and(|&i| i < self.prog.prelude_from) {
                                let what = if self.prog.structs[sid as usize].is_enum { "enum" } else { "struct" };
                                self.lifetime_arity(sid, p, what).map_err(|e| self.at(p.pos, e))?;
                            }
                        } else if let Some(&n) = self.prog.alias_lts.get(&s.name) {
                            // (an alias of the program's: `Alias<'a, 'a, T>` of `type Alias<'a, T>`)
                            let (n, k) = (n as usize, s.args.iter().filter(|a| matches!(a, GArg::Lifetime(_))).count());
                            if k != n {
                                let (ns, ks) = (if n == 1 { "" } else { "s" }, if k == 1 { " was" } else { "s were" });
                                return err(SP, format!("type alias takes {n} lifetime argument{ns} but {k} lifetime argument{ks} supplied (E0107)"));
                            }
                        }
                    }
                }
                p.segs.iter().flat_map(|s| s.args.iter()).try_for_each(|a| match a {
                    GArg::Ty(t) => self.sig_lt_arity(t, tps, depth + 1),
                    _ => Ok(()),
                })
            }
            _ => Ok(()),
        }
    }

    /// E0747 of a body's type that gives a struct or enum of the program's a lifetime argument after a type argument
    /// (`Vec<S<_, 'a>>` with `struct S<'a, T>`, parser/issues/issue-14303-fncall): rustc infers the lifetimes at the
    /// first type argument, and the lifetime then meets a type parameter, or no parameter is left for it
    pub(crate) fn lifetime_args_order(&self, t: &crate::parse::Ty, depth: u32) -> R<()> {
        use crate::parse::Ty as PTy;
        if depth > 16 {
            return Ok(());
        }
        match t {
            PTy::Ref(_, _, i) | PTy::Ptr(_, i) | PTy::Slice(i) | PTy::Array(i, _) => self.lifetime_args_order(i, depth + 1),
            PTy::Tuple(ts) => ts.iter().try_for_each(|t| self.lifetime_args_order(t, depth + 1)),
            PTy::Path(None, p) => {
                if let [s] = p.segs.as_slice() && s.args.len() > 1 {
                    let first = s.args.iter().position(|a| !matches!(a, GArg::Lifetime(_) | GArg::Bind(..)));
                    if first.is_some_and(|f| s.args[f..].iter().any(|a| matches!(a, GArg::Lifetime(_)))) {
                        self.misordered_lifetime_arg(&s.name, &s.args)?;
                    }
                }
                for s in &p.segs {
                    for a in &s.args {
                        if let GArg::Ty(t) = a {
                            self.lifetime_args_order(t, depth + 1)?;
                        }
                    }
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// lifetime_args_order's error for `name<args>`, when name is a struct or enum of the program's (not the prelude's,
    /// which may leave out parameters std's have) and the arguments are as many as its parameters of each kind (E0107
    /// otherwise)
    #[cold]
    #[inline(never)]
    fn misordered_lifetime_arg(&self, name: &str, args: &[GArg]) -> R<()> {
        let Some(&sid) = self.prog.struct_index.get(name) else { return Ok(()) };
        let b = self.prog.base_of(sid);
        if self.prog.struct_item.get(b as usize).is_none_or(|&i| i >= self.prog.prelude_from) {
            return Ok(());
        }
        let lts = self.prog.adt_regions.get(&b).map_or(0, |r| r.lts.len());
        let tys = self.prog.structs[b as usize].generics.len();
        let args: Vec<&GArg> = args.iter().filter(|a| !matches!(a, GArg::Bind(..))).collect();
        let given = args.iter().filter(|a| matches!(a, GArg::Lifetime(_))).count();
        // (a constant argument: its parameter may be a const one)
        if lts == 0 || given != lts || args.len() - given != tys || args.iter().any(|a| matches!(a, GArg::Const(_))) {
            return Ok(());
        }
        // (the lifetimes before the first type argument are its first ones; the type arguments after it take the
        // type parameters until a lifetime comes)
        let first = args.iter().position(|a| !matches!(a, GArg::Lifetime(_))).unwrap_or(0);
        let next = args[first..].iter().position(|a| matches!(a, GArg::Lifetime(_))).map_or(args.len(), |k| first + k);
        if next - first < tys {
            return err(SP, "lifetime provided when a type was expected (E0747)");
        }
        let what = if matches!(args[first], GArg::Ty(crate::parse::Ty::Infer)) { "placeholder" } else { "type" };
        err(SP, format!("{what} provided when a lifetime was expected (E0747)"))
    }

    /// `Enum::<()>::V::<()>(..)` / `Alias::V::<()>(..)` / `Self::V::<()>(..)`: E0109 for type arguments on a variant
    /// when its type has them already, or is an alias or `Self` (`Enum::V::<()>` alone is fine)
    pub(crate) fn variant_targs_allowed(&self, p: &crate::parse::Path, kind: &str) -> R<()> {
        let n = p.segs.len();
        let has_ty = |s: &crate::parse::Seg| s.args.iter().any(|a| matches!(a, GArg::Ty(_) | GArg::Const(_)));
        if n < 2 || !has_ty(&p.segs[n - 1]) {
            return Ok(());
        }
        let ty_seg = &p.segs[n - 2];
        if ty_seg.name == "Self" || self.prog.aliases.contains_key(&ty_seg.name) {
            return err(SP, "type arguments are not allowed on this type (E0109)");
        }
        // (`E::<'static>::V::<u8>(..)`: the enum's arguments are written, lifetimes too)
        if !ty_seg.args.is_empty() {
            return err(SP, format!("type arguments are not allowed on {kind} `{}` (E0109)", p.segs[n - 1].name));
        }
        Ok(())
    }

    /// t implements `Copy` (borrowck's is_copy counts a `&mut` as Copy, for the reborrows of passing it)
    pub(crate) fn strict_copy(&self, t: Ty) -> bool {
        match t {
            Ty::Ref(true, _) => false,
            Ty::Array(e, _) => self.strict_copy(*e),
            Ty::Struct(s) if self.prog.is_tuple(s) => self.prog.structs[s as usize].args.iter().all(|&a| self.strict_copy(a)),
            t => borrowck::is_copy(self.prog, t, 0),
        }
    }

    /// A struct's turbofish (ts: its arguments, None for `_`) against the expected instance of it: each argument
    /// written is the expected one (`let _: S<u8, u8> = S::<u16, _> { .. }` is a mismatch; `S::<u8, _>` is not)
    pub(crate) fn turbofish_vs_expected(&self, sid: u32, ts: &[Option<Ty>], expected: Option<Ty>) -> R<()> {
        let Some(Ty::Struct(es)) = expected else { return Ok(()) };
        let base = self.prog.base_of(sid);
        if self.prog.base_of(es) != base || self.prog.has_param(Ty::Struct(es)) {
            return Ok(());
        }
        let eargs = &self.prog.structs[es as usize].args;
        if ts.iter().zip(eargs).any(|(w, e)| w.is_some_and(|w| w != *e)) {
            let shown: Vec<String> = ts.iter().map(|w| w.map_or("_".to_string(), |w| self.prog.tn(w))).collect();
            let name = &self.prog.structs[base as usize].name;
            return err(SP, format!("mismatched types: expected `{}`, found `{name}<{}>`", self.prog.tn(Ty::Struct(es)), shown.join(", ")));
        }
        Ok(())
    }

    /// `U::<u8>` / `Foo::<3>` / `Flag::<true>`: the path without the last segment's turbofish, and the type arguments
    /// it gives (None for `_`); the path itself when it has none
    /// The func `<X>::m` of a path call whose path names the type X before m: `T::A::m` (A an associated type of the type
    /// parameter T), `<T as Tr>::A::m`, or `<X as From<_>>::from` (std's conversions, whose impls for the primitives
    /// are builtins); X known (no parameter left). None otherwise
    #[cold]
    #[inline(never)]
    pub(crate) fn assoc_path_owner(&self, q: Option<&crate::parse::Ty>, p: &crate::parse::Path) -> Option<Ty> {
        let (m, pre) = p.segs.split_last()?;
        let ty = match q {
            None if pre.len() == 2 && pre.iter().all(|s| s.args.is_empty()) && self.env.params.iter().any(|(n, _)| *n == pre[0].name) => {
                crate::parse::Ty::Path(None, crate::parse::Path { call_origin: None, global: false, segs: pre.to_vec(), pos: p.pos })
            }
            Some(q) if pre.len() >= 2 => crate::parse::Ty::Path(Some(Box::new(q.clone())), crate::parse::Path { call_origin: None, global: p.global, segs: pre.to_vec(), pos: p.pos }),
            Some(q) if pre.len() == 1 && matches!((pre[0].name.as_str(), m.name.as_str()), ("From", "from") | ("TryFrom", "try_from")) => q.clone(),
            _ => return None,
        };
        self.bound_projection(q.is_some(), pre)
            .or_else(|| self.parse_ty(&ty).ok().filter(|&t| !self.prog.has_param(t) && !has_hole(self.prog, t)))
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn assoc_path_func(&self, q: Option<&crate::parse::Ty>, p: &crate::parse::Path) -> Option<Expr> {
        let m = p.segs.last()?;
        let t = self.assoc_path_owner(q, p)?;
        // (`<u16>::from` parses as `u16::from`)
        let Ok(Expr::Path(qt, mut qp)) = crate::parse::parse_expr(&format!("<{}>::{}", self.prog.tn(t), m.name)) else { return None };
        // (the method's own arguments: `<T as Foo>::U::gm::<f64>()`)
        if let Some(l) = qp.segs.last_mut() {
            l.args = m.args.clone();
        }
        qp.pos = p.pos;
        Some(Expr::Path(qt, qp))
    }

    /// The arguments of `<T as From<S>>::from(x)` as the call on T gets them: x of the source S written (E0308 for
    /// another type; an unsuffixed literal of S's kind is S's, `<u16 as From<u8>>::from(6)`). Other calls' as they are
    fn from_source_args(&self, p: &crate::parse::Path, cargs: &[Expr]) -> R<Vec<Expr>> {
        if let ([tr, m], [x]) = (p.segs.as_slice(), cargs) {
            if matches!((tr.name.as_str(), m.name.as_str()), ("From", "from") | ("TryFrom", "try_from")) {
                if let [GArg::Ty(sty)] = tr.args.as_slice() {
                    if let Some(s) = self.parse_ty(sty).ok().filter(|&s| !self.prog.has_param(s) && !has_hole(self.prog, s)) {
                        // (a literal of the source's kind takes it as its suffix (`6` as `6u8`, out of range an error as for
                        // `300u8`); one of the other kind is a mismatch (`from(3.5)` for a u8), as rustc says)
                        let fallback = numeric_literal_fallback(x);
                        let (int, float) = (fallback == Some(Ty::I32), fallback == Some(Ty::F64));
                        if int || float {
                            if (int && !s.is_int()) || (float && !s.is_float()) {
                                let found = if int { "integer" } else { "floating-point number" };
                                return err(expr_start(x), format!("mismatched types: expected `{}`, found {found}", self.prog.tn(s)));
                            }
                            fn suffixed(e: &Expr, sfx: &str) -> Expr {
                                match e {
                                    Expr::Paren(i) => suffixed(i, sfx),
                                    Expr::Lit(t, sp) => Expr::Lit(format!("{t}{sfx}"), *sp),
                                    Expr::Unary(op, i, sp) => Expr::Unary(op.clone(), Box::new(suffixed(i, sfx)), *sp),
                                    e => e.clone(),
                                }
                            }
                            return Ok(vec![suffixed(x, &self.prog.tn(s))]);
                        }
                        if let Some(a) = self.peek(x).filter(|&a| a != s && !self.prog.has_param(a)) {
                            return err(expr_start(x), format!("mismatched types: expected `{}`, found `{}`", self.prog.tn(s), self.prog.tn(a)));
                        }
                    }
                }
            }
        }
        Ok(cargs.to_vec())
    }

    pub(crate) fn turbofish_split<'a>(&self, p: &'a crate::parse::Path) -> (PPath, Option<&'a [GArg]>) {
        let mut pp = PPath::of(p);
        let Some(last) = p.segs.last().filter(|s| !s.args.is_empty() && s.fn_args.is_none()) else { return (pp, None) };
        if let Some(l) = pp.segs.last_mut() {
            l.args = false;
        }
        (pp, Some(&last.args))
    }

    /// a unit struct pattern's instance (`G::<5, _>` against a `G<5, 7>`: its `_` from the value's type), after its
    /// lifetime and argument counts are checked; None when it is not one
    pub(crate) fn pat_turbofish_ty(&self, path: &crate::parse::Path, value: Ty) -> R<Option<Ty>> {
        let (pp, targs) = self.turbofish_split(path);
        let (Some(sid), Some(args)) = (self.prog.struct_by_p(&pp, self.self_sid), targs) else { return Ok(None) };
        let sd = &self.prog.structs[sid as usize];
        if !sd.fields.is_empty() || sd.is_enum {
            return Ok(None);
        }
        self.lifetime_arity(sid, path, "struct")?;
        let base = self.prog.base_of(sid);
        let mut ts = self.turbofish_targs(sid, args)?;
        // (`matches!(0u8, G::<_>)`: a value of another type than the struct is a mismatch, `_` or not)
        if !matches!(value, Ty::Struct(v) if self.prog.base_of(v) == base) && !self.prog.has_param(value) {
            return err(SP, format!("mismatched types: expected `{}`, found `{}`", self.prog.tn(value), self.prog.structs[base as usize].name));
        }
        if let Ty::Struct(v) = value {
            if self.prog.base_of(v) == base {
                for (k, t) in ts.iter_mut().enumerate() {
                    if t.is_none() {
                        *t = self.prog.structs[v as usize].args.get(k).copied();
                    }
                }
            }
        }
        match ts.into_iter().collect::<Option<Vec<Ty>>>() {
            Some(ts) => Ok(Some(Ty::Struct(self.prog.instantiate(base, ts)?))),
            None => Ok(None),
        }
    }

    /// the type arguments a struct's turbofish gives (None for `_`; lifetimes left out), checked against the struct's
    /// number of generic parameters (E0107); a type that does not resolve is that error
    pub(crate) fn turbofish_targs(&self, sid: u32, args: &[GArg]) -> R<Vec<Option<Ty>>> {
        let mut ts = vec![];
        // (`Flag::<1>` with `struct Flag<const B: bool>`: a const argument of another kind than the parameter's type)
        let decls = self.prog.const_param_tys.get(&self.prog.base_of(sid));
        for a in args {
            let declared = decls.and_then(|ds| ds.iter().find(|(index, _)| *index == ts.len())).map(|(_, decl)| decl.as_str());
            if let Some(declared) = declared {
                let decl = &*self.prog.const_decl(declared);
                let kind = match decl {
                    "bool" | "char" => decl,
                    _ => "int",
                };
                if let Some((_, shown)) = self.const_arg_kind(a).filter(|(f, _)| *f != kind) {
                    return err(SP, format!("mismatched types: expected `{decl}`, found {shown} (const argument)"));
                }
            }
            ts.push(match a {
                GArg::Ty(crate::parse::Ty::Infer) => None,
                GArg::Ty(t) if crate::ast_types::bool_arg(t).is_some() => Some(self.resolve_body_ty(&crate::ast_types::bool_arg(t).unwrap()).or_else(|e| err(SP, e))?),
                GArg::Ty(t) => Some(self.parse_ty(t)?).filter(|&t| !has_hole(self.prog, t)),
                GArg::Const(e) => Some(self.resolve_const_turbofish_arg(e, declared)?),
                _ => continue,
            });
        }
        let base = self.prog.base_of(sid);
        let n = self.prog.structs[base as usize].generics.len();
        // `Wrapper::<'a> { item }` specifies a lifetime and leaves the types and consts to inference.
        if ts.is_empty() && args.iter().all(|a| matches!(a, GArg::Lifetime(_))) {
            return Ok(vec![None; n]);
        }
        // (`S::<u8>(1, 2)` of a `struct S<T, U = u8>`: the parameters left out take their defaults, as in rustc; after a
        // `_`, inferred)
        if ts.len() < n && self.prog.struct_defaults.get(&base).is_some_and(|ds| ds.len() == n && ds[ts.len()..].iter().all(Option::is_some)) {
            let mut vals: Vec<Ty> = ts.iter().map_while(|t| *t).collect();
            if vals.len() == ts.len() && self.prog.fill_struct_defaults(base, &mut vals) {
                return Ok(vals.into_iter().map(Some).collect());
            }
            ts.resize(n, None);
            return Ok(ts);
        }
        if ts.len() != n {
            let (ns, ks) = (if n == 1 { "" } else { "s" }, if ts.len() == 1 { " was" } else { "s were" });
            return err(SP, format!("struct takes {n} generic argument{ns} but {} generic argument{ks} supplied (E0107)", ts.len()));
        }
        Ok(ts)
    }

    // --- place (lvalue) ---------------------------------------------------

    pub(crate) fn place(&mut self, e: &Expr) -> R<Place> {
        self.place_as(e, None)
    }

    fn place_as(&mut self, e: &Expr, expected: Option<Ty>) -> R<Place> {
        if !crate::ast_infer::RANGE_VALUES.load(std::sync::atomic::Ordering::Relaxed) {
        } else if let Some(ne) = self.range_value_index(e) {
            let ne: &Expr = self.keep_expr(ne);
            return self.place(ne);
        }
        let outer = self.bk.place_depth == 0;
        self.bk.place_depth += 1;
        let held = self.held.len();
        self.hold_base(e);
        let r = self.place_inner(e, expected).map_err(|m| self.at(err_pos(e), m));
        self.held.truncate(held);
        self.bk.place_depth -= 1;
        if outer && r.is_ok() {
            self.bk_acc(e, borrowck::Acc::Read);
        }
        // (a path or a field read as a place, `v` of `v.len()` / `&v`, `x` of `&s.x` / `s.x = 1`: its type, for the
        // editor's table)
        if self.types_rec && self.inline_depth == 0 {
            match (e, &r) {
                (Expr::Path(_, p), Ok(pl)) => super::rec_type(p.pos, pl.ty()),
                (Expr::Field(.., sp), Ok(pl)) => super::rec_type(sp.at, pl.ty()),
                _ => {}
            }
        }
        r
    }

    /// Build the field's implicit Deref chain before lowering the
    /// resulting receiver. Keeping a place frame for every rewrite
    /// on top of the method calls can exhaust a worker's stack.
    fn autoderef_field_place(&mut self, mut base: &Expr, fname: &str, fsp: &crate::parse::Span) -> R<Place> {
        loop {
            if crate::acg::infer_fallback() {
                self.fallback_never_use(base)?;
            }
            // An inaccessible field can be shadowed by a visible field reached through Deref.
            if let Some(Ty::Struct(sid)) = self.peek(base).map(|t| self.strip_refs(t)) {
                let field = self.prog.field(sid, fname);
                let hidden = field.is_some() && fsp.start != fsp.at && self.inaccessible_field_at(sid, fname, fsp.at).is_some();
                if hidden || field.is_none() {
                    // (a Deref chain that does not reach a field of that name within rustc's default recursion
                    // limit (128): a cycle (`impl Deref for Foo { type Target = Foo }`), or a chain that long,
                    // through generic targets too (`W<W<..>>` with `Target = T`). The borrow check follows a
                    // place's derefs as far, the same way (bk_place, bk_overloaded_shr))
                    let mut t = sid;
                    let mut over = true;
                    let mut found = false;
                    for _ in 0..128 {
                        let Some(d) = self.prog.std_method(t, "deref") else {
                            over = false;
                            break;
                        };
                        let Ty::Ref(_, i) = self.prog.sigs[d as usize].ret else {
                            over = false;
                            break;
                        };
                        let args: Vec<Option<Ty>> = self.prog.structs[t as usize].args.iter().map(|&a| Some(a)).collect();
                        // (a target that is a reference (`Target = &'static S`) is followed through it)
                        let mut target = self.prog.partial_subst(*i, &args);
                        while let Ty::Ref(_, x) = target {
                            target = *x;
                        }
                        let Ty::Struct(n) = target else {
                            over = false;
                            break;
                        };
                        t = n;
                        if self.prog.field(t, fname).is_some()
                            && (fsp.start == fsp.at || self.inaccessible_field_at(t, fname, fsp.at).is_none())
                        {
                            found = true;
                            over = false;
                            break;
                        }
                    }
                    // (the rewrites below lower the access again from the target: counted across them)
                    if over || self.deref_depth >= 128 {
                        let sname = self.prog.structs[sid as usize].name.clone();
                        return err(SP, format!("reached the recursion limit while auto-dereferencing `{sname}` (E0055)"));
                    }
                    if self.bk.place_mut && self.is_union_manually_drop(base, sid) {
                        return err(fsp.start, "not automatically applying `DerefMut` on `ManuallyDrop` union field");
                    }
                    if (!hidden || found) && let Some(d) = self.user_deref_sid(base, sid) {
                        base = self.keep_expr(Expr::Paren(Box::new(d)));
                        if let Expr::Paren(u) = base {
                            self.deref_shared(u);
                        }
                        self.deref_depth += 1;
                        continue;
                    }
                }
            }
            let (a, o, sid) = self.struct_base(base)?;
            return match self.prog.field(sid, fname) {
                Some((ft, foff)) => {
                    // (not a read `..base` makes of the fields a literal leaves out, whose span starts at its
                    // field: rustc's privacy pass reports that one, E0451)
                    if fsp.start != fsp.at {
                        self.field_privacy(sid, fname, fsp.at)?;
                    }
                    // (a struct with an unsized tail is a place of its (data, length) pair: a field is at the data
                    // address, the tail is a pair of its own (its address, the same length))
                    if Ty::Struct(sid).is_dst_struct() {
                        Ok(self.dst_field(a, o, sid, ft, foff))
                    } else {
                        Ok(Place::Mem(a, o + foff as i32, ft))
                    }
                }
                // (a type the inference did not give the base, so the Deref above was not tried: an instance's
                // `impl Trait` (hashbrown's `let mut new_table = self.prepare_resize(..)?;`, a ScopeGuard, then
                // `new_table.growth_left`): its Deref's target's field, the base read again (a place without effects)
                None if self.deref_depth < 128 && self.pure_place(base) && self.user_deref_sid(base, sid).is_some() => {
                    let d = self.user_deref_sid(base, sid).unwrap();
                    base = self.keep_expr(Expr::Paren(Box::new(d)));
                    if let Expr::Paren(u) = base {
                        self.deref_shared(u);
                    }
                    self.deref_depth += 1;
                    continue;
                }
                None if self.user_code && self.env_rigid && self.prog.is_placeholder(sid)
                    && self.prog.tdb.placeholder_lacks_op(self.prog, Ty::Struct(sid), "Deref") =>
                {
                    return Err(self.at(fsp.at, format!("no field `{fname}` on type `{}` (E0609){}", self.prog.structs[sid as usize].name, super::RIGID_NO_BOUND)));
                }
                None => err(SP, format!("no field `{fname}` on type `{}`", self.prog.structs[sid as usize].name)),
            };
        }
    }

    pub(crate) fn place_inner(&mut self, e: &Expr, expected: Option<Ty>) -> R<Place> {
        match e {
            Expr::Paren(p) => self.place_as(p, expected),
            Expr::Path(..) if self.const_generic(e).is_some() => {
                let n = self.const_generic(e).unwrap();
                let t = self.const_generic_ty(e).unwrap_or(Ty::Usize);
                let v = self.int_const(t, n as i128);
                let var = self.b.declare_var(clif_ty(t).unwrap_or(types::I64));
                self.b.def_var(var, v);
                Ok(Place::Var(var, t))
            }
            // A const (`LIMIT` / `S::N`) used as a place (`println!("{}", LIMIT)` / `&LIMIT`): put in a temporary
            Expr::Path(_, p) if self.const_of(e).is_some() && ident_of(p).is_none_or(|id| self.lookup(id).is_none()) => {
                let ci = self.const_of(e).unwrap();
                let ci = self.pick_const_expr(e, ci, None);
                let (v, t) = self.const_value(e, ci, None)?;
                match v {
                    Some(a) if t.is_agg() => Ok(Place::Mem(a, 0, t)),
                    Some(v) => {
                        let var = self.b.declare_var(clif_ty(t).unwrap_or(PTR));
                        self.b.def_var(var, v);
                        Ok(Place::Var(var, t))
                    }
                    None => Ok(Place::Zst(t)),
                }
            }
            Expr::Path(_, p) => {
                // (`m::S`: the static by its index; a local of the same name, `S`, is not it)
                if let Some(ci) = self.static_of(e) {
                    if let Some(m) = self.unsafe_static_read(ci).filter(|_| self.unsafe_ok == 0 && p.pos.line != 0 && self.raw_ref == 0) {
                        return err(p.pos, m);
                    }
                    let t = self.prog.consts[ci as usize].ty;
                    let a = self.static_sym(ci);
                    return Ok(Place::Mem(a, 0, t));
                }
                // (`Generic::<5>` / `PhantomData::<u8>`: a generic unit struct with the turbofish's type arguments)
                if p.segs.last().is_some_and(|s| !s.args.is_empty()) {
                    let (pp, targs) = self.turbofish_split(p);
                    if let (Some(sid), Some(args)) = (self.prog.struct_by_p(&pp, self.self_sid), targs) {
                        let sd = &self.prog.structs[sid as usize];
                        if sd.fields.is_empty() && !sd.is_enum {
                            if let Some(ts) = self.turbofish_targs(sid, args)?.into_iter().collect::<Option<Vec<Ty>>>() {
                                let t = Ty::Struct(self.prog.instantiate(self.prog.base_of(sid), ts)?);
                                return Ok(Place::Mem(self.temp(t), 0, t));
                            }
                        }
                    }
                }
                let Some(id) = ident_of(p) else {
                    return err(SP, "unsupported path");
                };
                match self.lookup(id) {
                    Some((Loc::Var(v), t)) => Ok(Place::Var(v, t)),
                    Some((Loc::Zst(_), t)) => Ok(Place::Zst(t)),
                    Some((l, t)) => {
                        let a = self.loc_addr(l).unwrap();
                        Ok(Place::Mem(a, 0, t))
                    }
                    None => match self.prog.const_index.get(id) {
                        // A static is its data's address
                        Some(&ci) if self.prog.consts[ci as usize].stat.is_some() => {
                            if let Some(m) = self.unsafe_static_read(ci).filter(|_| self.unsafe_ok == 0 && p.pos.line != 0 && self.raw_ref == 0) {
                                return err(p.pos, m);
                            }
                            let t = self.prog.consts[ci as usize].ty;
                            let a = self.static_sym(ci);
                            Ok(Place::Mem(a, 0, t))
                        }
                        // A unit struct's value (`U` of `struct U;`)
                        _ => match self.prog.struct_by_p(&PPath::of(p), self.self_sid) {
                            Some(sid)
                                if self.prog.structs[sid as usize].fields.is_empty()
                                    && !self.prog.structs[sid as usize].is_enum
                                    && self.prog.structs[sid as usize].generics.is_empty() =>
                            {
                                if self.user_code && p.pos.line != 0 && !self.prog.unit_structs.contains(id)
                                    && id != "Self" && self.prog.struct_index.get(id) == Some(&sid)
                                    && self.prog.struct_item.get(sid as usize).is_some_and(|&i| i < self.prog.prelude_from)
                                {
                                    return err(p.pos, format!("cannot find value `{id}` in this scope (E0425)"));
                                }
                                let t = Ty::Struct(sid);
                                Ok(Place::Mem(self.temp(t), 0, t))
                            }
                            // (a generic unit struct (`PhantomData`): the instance type inference chose, or `()`s)
                            Some(sid) if self.prog.structs[sid as usize].fields.is_empty() && !self.prog.structs[sid as usize].is_enum => {
                                let base = self.prog.base_of(sid);
                                let t = match self.lets.get(&(e as *const Expr as usize)).copied() {
                                    Some(Ty::Struct(x)) if self.prog.base_of(x) == base && !self.prog.has_param(Ty::Struct(x)) => Ty::Struct(x),
                                    _ => {
                                        let n = self.prog.structs[base as usize].generics.len();
                                        Ty::Struct(self.prog.instantiate(base, vec![Ty::Unit; n])?)
                                    }
                                };
                                Ok(Place::Mem(self.temp(t), 0, t))
                            }
                            // `PI` after `use std::f64::consts::PI;`
                            _ => match self.float_const_name(e) {
                                Some(x) => {
                                    let v = self.b.ins().f64const(x);
                                    let var = self.b.declare_var(types::F64);
                                    self.b.def_var(var, v);
                                    Ok(Place::Var(var, Ty::F64))
                                }
                                None => {
                                    self.check_const_path(e)?;
                                    err(SP, format!("cannot find value `{id}`"))
                                }
                            },
                        },
                    },
                }
            }
            Expr::Field(base, fname, fsp) => {
                let depth = self.deref_depth;
                let result = self.autoderef_field_place(base, fname, fsp);
                self.deref_depth = depth;
                result
            }
            Expr::Unary(op, x, sp) if op == "*" => {
                // `*g` (g: a type that implements Deref, such as MutexGuard): `*g.deref_mut()` / `*g.deref()`
                let rewritten = if let Some((method, tr, _)) = self.unsized_deref_method(x, self.bk.place_mut) {
                    if self.bk.place_mut && method == "deref" {
                        return err(sp.start, "cannot borrow data as mutable through a type without `DerefMut` (E0596)");
                    }
                    let call = Box::new(mcall(Expr::Paren(x.clone()), method, vec![]));
                    self.explicit_traits.insert((&*call as *const Expr) as usize, tr.to_string());
                    Some(Expr::Unary("*".into(), call, Default::default()))
                } else if let Expr::Unary(op, inner, _) = strip_paren(x)
                    && op == "*"
                    && let Some(Ty::Ref(_, Ty::Dyn(tr)) | Ty::Box(Ty::Dyn(tr))) = self.peek(inner)
                    && self.prog.dyn_methods(dyn_base(crate::types::dyn_autos(tr).0)).iter()
                        .any(|&id| self.prog.names[id as usize] == "Deref::deref")
                {
                    // Borrow the unsized place before dispatching through its vtable.
                    // Reading the place by value would lose its metadata.
                    if self.bk.place_mut {
                        return err(sp.start, "cannot borrow data as mutable through a type without `DerefMut` (E0596)");
                    }
                    let call = Box::new(mcall(Expr::Ref(false, x.clone()), "deref", vec![]));
                    self.explicit_traits.insert((&*call as *const Expr) as usize, "Deref".to_string());
                    Some(Expr::Unary("*".into(), call, Default::default()))
                } else if self.peek(x).is_some_and(|t| self.builtin_string(t)) {
                    let call = Box::new(self.string_text(Expr::Paren(x.clone()), self.bk.place_mut));
                    Some(Expr::Unary("*".into(), call, Default::default()))
                } else if let Some(Ty::Struct(sid)) = self.peek(x)
                    && self.vec_fields(sid).is_some()
                {
                    // (`match **xs { [] => .., [x] => .. }` with xs: `&mut Vec<u64>` (num-bigint's BigDigits): the
                    // Vec's slice, as its Deref gives it)
                    let method = if self.bk.place_mut { "as_mut_slice" } else { "as_slice" };
                    let call = Box::new(mcall(Expr::Paren(x.clone()), method, vec![]));
                    Some(Expr::Unary("*".into(), call, Default::default()))
                } else {
                    self.user_deref(x)
                };
                if let Some(d) = rewritten {
                    let d = self.keep_expr(d);
                    // (the temporaries the borrow check follows in x (`*RefCell::new(1).borrow_mut()`'s receiver) are
                    // followed in its copy too)
                    if let Expr::Unary(_, c, _) = d {
                        if let Expr::MethodCall(r, ..) = &**c {
                            if let Expr::Paren(xc) = &**r {
                                if !self.bk.direct.is_empty() {
                                    borrowck::copy_marks(x, xc, &mut self.bk.direct, 0);
                                }
                            }
                        }
                    }
                    self.deref_shared(d);
                    let r = self.place(d);
                    // (the loan the deref's call takes of x is the loan of `*x`: `(&mut *w).push(w.len())` holds it
                    // while the arguments are evaluated)
                    if let (true, Expr::Unary(_, c, _)) = (self.bk_on(), d) {
                        if let Some(&ln) = self.bk.loan_of.get(&(&**c as *const Expr as usize)) {
                            self.bk.loan_of.insert(e as *const Expr as usize, ln);
                        }
                    }
                    return r;
                }
                // `*b` does not move b
                let (v, t) = if let Some(pointee) = expected
                    && let Expr::Cast(_, target) = strip_paren(x)
                    && let crate::parse::Ty::Ptr(mutable, inner) = &**target
                    && matches!(**inner, crate::parse::Ty::Infer)
                {
                    self.expr(x, Some(Ty::Ptr(*mutable, intern(pointee))))?
                } else {
                    self.read_no_move(x)?
                };
                match (v, t) {
                    // (`match *x { [a, b] => .. }` with x: &[T]: the slice itself, as a place that holds its fat pointer;
                    // patterns on it bind by value)
                    // (a fat pointer's value is the address of its two words, which is what a slice place holds)
                    (Some(fat), Ty::Ref(_, Ty::Slice(e)) | Ty::Box(Ty::Slice(e))) => Ok(Place::Mem(fat, 0, Ty::Slice(e))),
                    (Some(fat), Ty::Ref(_, i) | Ty::Box(i)) if i.is_dst_struct() => Ok(Place::Mem(fat, 0, *i)),
                    // (`*b` with b: `Box<dyn Tr>` / `&str`: a place of the pair too; reading it as a value is E0277)
                    (Some(fat), Ty::Ref(_, i @ (Ty::Str | Ty::Dyn(_))) | Ty::Box(i @ (Ty::Str | Ty::Dyn(_)))) => Ok(Place::Mem(fat, 0, *i)),
                    (Some(_), Ty::Ptr(..)) if self.unsafe_ok == 0 && sp.start.line != 0 => {
                        err(sp.start, "dereference of raw pointer is unsafe and requires unsafe block (E0133)")
                    }
                    // (a fat raw pointer is the address of its two words, as a fat reference is)
                    (Some(fat), Ty::Ptr(_, Ty::Slice(e))) => Ok(Place::Mem(fat, 0, Ty::Slice(e))),
                    (Some(fat), Ty::Ptr(_, i)) if i.is_dst_struct() => Ok(Place::Mem(fat, 0, *i)),
                    (Some(fat), Ty::Ptr(_, i @ (Ty::Str | Ty::Dyn(_)))) => Ok(Place::Mem(fat, 0, *i)),
                    (Some(_), t) if t.is_fat() => err(SP, "dereferencing a slice is not supported (index it instead)"),
                    (Some(_), Ty::Ptr(..)) if self.unsafe_ok == 0 && sp.start.line != 0 => {
                        err(sp.start, "dereference of raw pointer is unsafe and requires unsafe block (E0133)")
                    }
                    (Some(p), Ty::Ref(_, inner) | Ty::Ptr(_, inner) | Ty::Box(inner)) => Ok(Place::Mem(p, 0, *inner)),
                    // (a Deref type the type records did not name (`*guard.value` in a generic instance): through
                    // its deref, as above; x is a place, so reaching it again reads nothing new)
                    (_, Ty::Struct(sid)) if is_place_expr(x) && self.user_deref_sid(x, sid).is_some() => {
                        let d = self.user_deref_sid(x, sid).unwrap();
                        let d = self.keep_expr(d);
                        self.deref_shared(d);
                        self.place(d)
                    }
                    // (a Deref value that is not a place (`*(*rc).borrow()`, a guard returned by a call the type records
                    // did not name): its deref on the value already computed, which lives to the end of the statement)
                    (Some(a), Ty::Struct(sid)) if self.user_deref_sid(x, sid).is_some() => {
                        let m = if self.prog.std_method(sid, "deref_mut").is_some() { "deref_mut" } else { "deref" };
                        let did = self.prog.std_method(sid, m).unwrap();
                        self.own_temp(a, t);
                        let (pv, pt) = self.call_fn_vals(did, &[(a, Ty::Ref(m == "deref_mut", intern(t)))], SP)?;
                        match (pv, pt) {
                            (Some(p), Ty::Ref(_, inner)) => Ok(Place::Mem(p, 0, *inner)),
                            _ => err(SP, format!("type `{}` cannot be dereferenced", self.prog.tn(t))),
                        }
                    }
                    _ => err(SP, format!("type `{}` cannot be dereferenced", self.prog.tn(t))),
                }
            }
            // `map[&k]`: what get(&k).unwrap() points to
            Expr::Index(b, k, _)
                if self.indexes_hash_map(b, k) =>
            {
                let e = self.keep_expr(mcall(mcall(Expr::Paren(b.clone()), "get", vec![(**k).clone()]), "unwrap", vec![]));
                // (the map and key are values, not the place `&raw` takes: reading a static in them still needs unsafe)
                let raw = std::mem::take(&mut self.raw_ref);
                let r = self.expr(e, None);
                self.raw_ref = raw;
                let (v, t) = r?;
                match (v, t) {
                    (Some(p), Ty::Ref(_, inner)) => Ok(Place::Mem(p, 0, *inner)),
                    _ => err(SP, "internal: bad map index"),
                }
            }
            // (`v[sid]` of a Vec / slice / array by an index type of the program's, its own `impl<T> Index<StateID> for
            // Vec<T>` (aho-corasick, #259): `*v.index_mut(sid)` / `*v.index(sid)` through a shared reference, not the
            // builtin indexing by usize)
            Expr::Index(b, k, span) if !matches!(&**k, Expr::Range(..)) && self.user_index_ty(b, k) => {
                // Reading and mutably borrowing the same indexed place can call different impls.
                let base_t = self.peek(b).map(|t| self.strip_refs(t));
                let reading = std::mem::take(&mut self.index_read) == e as *const Expr as usize;
                let shared = !self.bk.place_mut || reading;
                if !shared && !base_t.zip(self.peek(k)).is_some_and(|(base, key)| self.prog.index_method(base, key, "index_mut").is_some()) {
                    return err(err_pos(e), "cannot mutably index this value: the index type has no applicable IndexMut implementation");
                }
                let recv = match base_t {
                    Some(Ty::Box(_)) if !shared => Expr::Paren(Box::new(Expr::Ref(true, Box::new(Expr::Unary("*".to_string(), b.clone(), Default::default()))))),
                    _ => Expr::Paren(b.clone()),
                };
                let method = if shared { "index" } else { "index_mut" };
                let e = self.keep_expr(Expr::MethodCall(Box::new(recv), method.to_string(), vec![], vec![(**k).clone()], *span));
                // The synthetic call clones the key, which may have a type only in the original inference result.
                if let (Some(key), Expr::MethodCall(_, _, _, args, _)) = (self.peek(k), e) {
                    self.lets.insert(&args[0] as *const Expr as usize, key);
                }
                // (the `&mut *b` written here has no record in the type inference: its type, a reference to the slice)
                if let (Some(Ty::Box(inner)), false, Expr::MethodCall(r, ..)) = (base_t, shared, e) {
                    let rt = Ty::Ref(true, inner);
                    self.lets.insert(&**r as *const Expr as usize, rt);
                    if let Expr::Paren(x) = &**r {
                        self.lets.insert(&**x as *const Expr as usize, rt);
                    }
                }
                self.bk.shared_recv = e as *const Expr as usize;
                let raw = std::mem::take(&mut self.raw_ref);
                let r = self.expr(e, None);
                self.raw_ref = raw;
                let (v, t) = r?;
                match (v, t) {
                    (Some(p), Ty::Ref(_, inner)) => Ok(Place::Mem(p, 0, *inner)),
                    _ => err(SP, "`index` must return a reference"),
                }
            }
            // (`t[&k]` / `d[i]` of an Rc, an Arc or a Box of a value that is not a Vec (`Rc<HashMap<K, V>>`,
            // `&Arc<VecDeque<T>>`): `(**t)[&k]`, the index of what it points to, as rustc's autoderef does)
            Expr::Index(b, k, span) if !matches!(&**k, Expr::Range(..)) && self.peek(b).is_some_and(|t| self.pointee_of(t).is_some()) => {
                let ty = self.peek(b).unwrap();
                let (inner, _) = self.pointee_of(ty).unwrap();
                let ix = self.keep_expr(Expr::Index(Box::new(Self::boxed_place(b, ty)), k.clone(), *span));
                let Expr::Index(nb, nk, _) = ix else { unreachable!() };
                self.lets.insert(&**nb as *const Expr as usize, inner);
                // (the copies have the types only the original inference result records)
                for (from, to) in [(e, ix), (&**k, &**nk)] {
                    if let Some(t) = self.peek(from) {
                        self.lets.insert(to as *const Expr as usize, t);
                    }
                }
                if self.index_read == e as *const Expr as usize {
                    self.index_read = ix as *const Expr as usize;
                }
                self.place_inner(ix, expected)
            }
            // (`v[i]` of a struct with no indexing of its own whose Deref target has an Index (a program's `impl Deref
            // for View` to a `Grid` with `impl Index<usize>`, `c.borrow_mut()[1] = 9` of a `RefCell<Grid>`): `(*v)[i]`,
            // as rustc's autoderef does)
            Expr::Index(b, k, span) if !matches!(&**k, Expr::Range(..))
                && let Some((d, target)) = self.deref_for_index(b, self.bk.place_mut && self.index_read != e as *const Expr as usize)
                && self.index_through_deref(target, 0) =>
            {
                // (a place written or borrowed `&mut` through a type with no DerefMut: E0596)
                if self.bk.place_mut && self.index_read != e as *const Expr as usize
                    && !matches!(&d, Expr::Unary(_, c, _) if Self::is_deref_mut_call(c))
                {
                    let shown = self.peek(b).map(|t| self.prog.tn(self.strip_refs(t))).unwrap_or_default();
                    return err(err_pos(e), format!("cannot borrow data in dereference of `{shown}` as mutable (E0596)"));
                }
                let ix = self.keep_expr(Expr::Index(Box::new(d), k.clone(), *span));
                let Expr::Index(nb, nk, _) = ix else { unreachable!() };
                self.lets.insert(&**nb as *const Expr as usize, target);
                // (the copies have the types only the original inference result records)
                for (from, to) in [(e, ix), (&**k, &**nk)] {
                    if let Some(t) = self.peek(from) {
                        self.lets.insert(to as *const Expr as usize, t);
                    }
                }
                if self.index_read == e as *const Expr as usize {
                    self.index_read = ix as *const Expr as usize;
                }
                self.place_inner(ix, expected)
            }
            // `d[i]` / `m[&k]` (impl Index / IndexMut、VecDeque / BTreeMap): `*x.index_mut(i)` / `*x.index(i)`
            Expr::Index(b, k, span)
                if matches!(self.peek_or_static(b).map(|t| self.strip_refs(t)),
                    Some(Ty::Struct(sid)) if self.vec_fields(sid).is_none()
                        && (self.prog.std_method(sid, "index").is_some() || self.prog.std_method(sid, "index_mut").is_some())) =>
            {
                let Some(Ty::Struct(sid)) = self.peek_or_static(b).map(|t| self.strip_refs(t)) else { unreachable!() };
                // (a read by value is index's, as rustc: the two impls may give different elements (index_read))
                // (and a place only read or borrowed shared, `items[k].get()` with `get(&self)`: Index's too)
                let read = (std::mem::take(&mut self.index_read) == e as *const Expr as usize || !self.bk.place_mut) && self.prog.std_method(sid, "index").is_some();
                let m = if self.prog.std_method(sid, "index_mut").is_some() && !read { "index_mut" } else { "index" };
                let e = self.keep_expr(Expr::MethodCall(Box::new(Expr::Paren(b.clone())), m.to_string(), vec![], vec![(**k).clone()], *span));
                // Brackets select the operator trait even in a module
                // without a use of Index or IndexMut. A namesake on an
                // unrelated type can enable the method-syntax probe.
                if self.prog.own_call_name(m) {
                    let tr = if m == "index" { "Index" } else { "IndexMut" };
                    self.explicit_traits.insert(e as *const Expr as usize, tr.to_string());
                }
                // (index_mut is used for reads too: the borrow checker sees a shared borrow; a write is checked on the
                // place itself)
                self.bk.shared_recv = e as *const Expr as usize;
                // (the call takes `&x` and its index by value: neither is the place `&raw` takes, so reading a static
                // in them still needs unsafe)
                let raw = std::mem::take(&mut self.raw_ref);
                let r = self.expr(e, None);
                self.raw_ref = raw;
                let (v, t) = r?;
                match (v, t) {
                    (Some(p), Ty::Ref(_, inner)) => Ok(Place::Mem(p, 0, *inner)),
                    _ => err(SP, "`index` must return a reference"),
                }
            }
            Expr::Index(b, index, isp) if !matches!(&**index, Expr::Range(..)) => {
                let isp = *isp;
                self.index_owns = true;
                let (base, len, elem) = self.indexable_as(b, expected)?;
                // (a place written through `IndexMut` (`v[v.len() - 1] = 1` of a Vec): the `&mut v` is taken before
                // the index is evaluated, with no two-phase borrow)
                let t0 = self.bk.call_temps.len();
                let mut held = self.bk_on()
                    && self.bk.place_mut
                    && borrowck::root_local(b).is_some_and(|n| borrowck::mentions(index, n))
                    && matches!(self.peek(b).map(|t| self.strip_refs(t)), Some(Ty::Struct(_)))
                    && self.bk_index_loan(b, true);
                // In x[i][j], changing a slice x while evaluating j can invalidate
                // the bounds check for i. An array's length cannot change.
                let mut base_expr = strip_paren(b);
                while self.bk_on() && let Expr::Index(inner, _, _) = base_expr {
                    if borrowck::root_local(inner).is_some_and(|n| borrowck::mentions(index, n))
                        && matches!(self.peek(inner).map(|t| self.strip_refs(t)), Some(Ty::Slice(_)))
                    {
                        held |= self.bk_index_loan(inner, false);
                    }
                    base_expr = strip_paren(inner);
                }
                // (the index is a value, not the place `&raw` takes: reading a static in it still needs unsafe)
                let raw = std::mem::take(&mut self.raw_ref);
                let r = self.expr(index, Some(Ty::Usize));
                self.raw_ref = raw;
                if held {
                    self.bk_call_temps_end(t0);
                }
                let (i, it) = r?;
                let Some(i) = i else {
                    return err(SP, "index diverges");
                };
                // (an index of a parameter bound by std's SliceIndex, in a generic body checked as written (smallvec's `fn
                // index(&self, index: I) -> &I::Output { &(**self)[index] }`): the place is the projection's, no code
                // of it runs)
                if self.prog.is_slice_index_placeholder(it) {
                    return Ok(Place::Mem(base, 0, self.prog.slice_index_output(it, Ty::Slice(intern(elem)))));
                }
                self.same(SP, it, Ty::Usize)?;
                // (indexing an array of length 3 or more with the k of `for k in 0..3` is known to be in range)
                let in_range = match (&**index, self.iconst_of(len)) {
                    (Expr::Path(_, p), Some(n)) => ident_of(p)
                        .and_then(|id| self.lookup(id))
                        .is_some_and(|(l, _)| self.loop_bounds.iter().any(|&(bl, h)| bl == l && h <= n as u64)),
                    _ => false,
                };
                if in_range {
                    let addr = self.elem_addr(base, i, elem);
                    return Ok(Place::Mem(addr, 0, elem));
                }
                // Out of range panics (bounds checked, as in rustc)
                let ok = self.b.ins().icmp(IntCC::UnsignedLessThan, i, len);
                // (rustc's place: the `[` for an Index impl such as Vec's, the expression's start for arrays and slices)
                let via_impl = matches!(self.peek(b).map(|t| self.strip_refs(t)), Some(Ty::Struct(_)));
                let sp = if via_impl { isp.at } else { isp.start };
                self.index_check(ok, len, i, sp);
                let addr = self.elem_addr(base, i, elem);
                Ok(Place::Mem(addr, 0, elem))
            }
            _ => err(SP, "expression is not assignable"),
        }
    }

    /// `b[k]` with b a Vec, a slice or an array (under references) and k of a struct of the program's that b's type has
    /// an `index` for: the program's Index impl, not the builtin indexing
    fn indexes_hash_map(&self, base: &Expr, key: &Expr) -> bool {
        let Some(mut ty) = self.peek(base) else { return false };
        for _ in 0..16 {
            ty = match ty {
                Ty::Box(inner) | Ty::Ref(_, inner) => *inner,
                Ty::Struct(sid) if self.std_struct_name(sid) == "HashMap" => return true,
                Ty::Struct(sid) => {
                    let Some(next) = self.deref_target(sid) else { return false };
                    if self.peek(key).is_some_and(|k| self.prog.index_method(ty, k, "index").is_some()) {
                        return false;
                    }
                    next
                }
                _ => return false,
            };
        }
        false
    }

    pub(crate) fn user_index_ty(&self, b: &Expr, k: &Expr) -> bool {
        // (by a reference to one too, `impl Index<&Key> for Vec<u32>`)
        let Some(kt) = self.peek(k) else { return false };
        let ks = match kt {
            Ty::Struct(ks) => ks,
            Ty::Ref(_, Ty::Struct(ks)) => *ks,
            _ => return false,
        };
        let ks0 = self.prog.base_of(ks);
        if !self.prog.struct_item.get(ks0 as usize).is_some_and(|&i| i < self.prog.prelude_from) {
            return false;
        }
        let base = self.peek(b).map(|t| self.strip_refs(t));
        let seq = match base {
            // (a str's too, `impl Index<Span> for str` (aho-corasick))
            Some(Ty::Slice(_) | Ty::Array(..) | Ty::Str) => true,
            // (and a boxed slice's, `self.which[pid]` with `which: Box<[bool]>` (regex-automata))
            Some(Ty::Box(Ty::Slice(_))) => true,
            Some(Ty::Struct(sid)) => self.vec_fields(sid).is_some(),
            _ => false,
        };
        seq && base.is_some_and(|t| self.prog.index_method(t, kt, "index").is_some())
    }

    /// The reference local a field read reaches its struct through, by one auto-deref (`sp.0`, `sp.a.b` with
    /// `sp: &mut S`), and the struct type it points to
    fn ref_field_root(&self, e: &Expr) -> Option<(u32, Ty)> {
        let Expr::Field(b, _, _) = strip_paren(e) else { return None };
        let mut b: &Expr = b;
        loop {
            match strip_paren(b) {
                Expr::Field(x, _, _) if matches!(self.peek(b), Some(Ty::Struct(_))) => b = x,
                Expr::Path(None, p) => {
                    let l = ident_of(p).and_then(|n| self.bk_local_of(n))?;
                    return match self.bk.locals[l as usize].ty {
                        Ty::Ref(_, u @ Ty::Struct(_)) => Some((l, *u)),
                        _ => None,
                    };
                }
                _ => return None,
            }
        }
    }

    /// Whether e is a field reached through a reference a call returned, `p.header().buf` with `header(&self) ->
    /// &Header<R>`: a copy or a clone of it holds what the field holds, not the borrow the call took of p
    pub(crate) fn call_ref_field(&self, e: &Expr) -> bool {
        let Expr::Field(b, ..) = strip_paren(e) else { return false };
        let mut b = strip_paren(b);
        while let Expr::Field(x, ..) = b {
            b = strip_paren(x);
        }
        matches!(b, Expr::Call(..) | Expr::MethodCall(..)) && matches!(self.peek(b), Some(Ty::Ref(..)))
    }

    /// A field reached through an overloaded dereference. For a borrowed
    /// receiver, only a shared reference field, or a Copy one holding
    /// them (`name: Option<&'a str>`), can be copied out this way.
    pub(crate) fn deref_field_root(&self, e: &Expr) -> Option<u32> {
        let Expr::Field(base, field, _) = strip_paren(e) else { return None };
        // (the deref written out: `(*f).m` with `f: Pin<&mut F>`)
        if let Expr::Unary(op, x, _) = strip_paren(base)
            && op == "*"
            && let Some(Ty::Struct(sid)) = self.peek(x)
            && self.prog.std_method(sid, "deref").is_some()
        {
            let (place, _) = self.bk_place(x)?;
            return (place.owned_len_pub() == place.proj.len()).then_some(place.local);
        }
        let mut ty = self.peek(base)?;
        if matches!(ty, Ty::Ref(..)) {
            let copied = self.peek(e).is_some_and(|t| match t {
                Ty::Ref(m, _) => !m,
                t => borrowck::is_copy(self.prog, t, 0) && !super::p6_match_drop::holds_mut_ref(self.prog, t, 0),
            });
            if !copied {
                return None;
            }
            ty = self.strip_refs(ty);
        }
        while let Ty::Box(inner) = ty {
            ty = *inner;
        }
        let Ty::Struct(sid) = ty else { return None };
        if self.prog.field(sid, field).is_some() || self.prog.std_method(sid, "deref").is_none() {
            return None;
        }
        let (place, _) = self.bk_place(base)?;
        (place.owned_len_pub() == place.proj.len()).then_some(place.local)
    }

    /// The base of a field access: finds the struct's address with auto-deref
    pub(crate) fn struct_base(&mut self, base: &Expr) -> R<(Value, i32, u32)> {
        // (`BAR.0` with a `const BAR` that needs dropping: the value is a temporary, dropped after the statement)
        let const_tmp = matches!(base, Expr::Path(..))
            && self.const_of(base).is_some_and(|c| {
                let c = &self.prog.consts[c as usize];
                c.stat.is_none() && self.needs_drop(c.ty)
            });
        // In `guard.lock.raw`, evaluating the shared reference field copies it out.
        // The borrow used to reach that field ends before borrowing `raw`.
        let copy_ref = !self.bk.place_mut
            && self.bk_on()
            && matches!(strip_paren(base), Expr::Field(..))
            && matches!(self.peek(base), Some(Ty::Ref(false, _)))
            && self.deref_field_root(base).is_some();
        let mut p = if is_place_expr(base) && !const_tmp && !copy_ref {
            self.place(base)?
        } else {
            // (a temporary whose drop may use what it borrows (`D(&*v).0` with `impl Drop for D`): it holds its loans
            // until it is dropped, at the end of the statement (a loop's: after the loop, a `while let`'s scrutinee's:
            // with the iteration), E0502 for `for x in D(&*v).0.iter() { v.push(*x); }`)
            let watch = !copy_ref && self.bk_on() && self.bk.level >= 2 && self.user_code;
            if watch {
                self.bk_frame();
            }
            let r = self.expr(base, None);
            let srcs = if watch { self.bk_frame_end() } else { vec![] };
            let r = r?;
            if !srcs.is_empty() && self.dropck(r.1, 0) {
                let _ = self.bk_drop_temp(r.1, srcs);
            }
            if let (Some(v), t) = r {
                self.own_temp(v, t);
            }
            match r {
                (Some(a), t) if t.is_agg() => Place::Mem(a, 0, t),
                (Some(p), Ty::Ref(_, i) | Ty::Box(i)) => Place::Mem(p, 0, *i),
                (_, t) => {
                    return err(SP, format!("type `{}` has no fields", self.prog.tn(t)));
                }
            }
        };
        loop {
            p = match p {
                Place::Mem(a, o, Ty::Struct(sid)) => return Ok((a, o, sid)),
                // (a reference to a struct with an unsized tail: its two words are the place's (data, length) pair)
                Place::Mem(a, o, Ty::Ref(_, i) | Ty::Box(i) | Ty::Ptr(_, i)) if i.is_dst_struct() => Place::Mem(self.addr_plus(a, o), 0, *i),
                Place::Var(v, Ty::Ref(_, i) | Ty::Box(i) | Ty::Ptr(_, i)) if i.is_dst_struct() => Place::Mem(self.b.use_var(v), 0, *i),
                Place::Mem(a, o, Ty::Ref(_, i) | Ty::Box(i)) => {
                    let ptr = self.load_pointer_word(a, o);
                    Place::Mem(ptr, 0, *i)
                }
                Place::Var(v, Ty::Ref(_, i) | Ty::Box(i)) => {
                    let ptr = self.b.use_var(v);
                    Place::Mem(ptr, 0, *i)
                }
                p => {
                    return err(SP, format!("type `{}` has no fields", self.prog.tn(p.ty())));
                }
            }
        }
    }

    // --- expressions -------------------------------------------------------------

    /// Evaluates an expression and applies the implicit conversion to the expected type (`&[T; N]` → `&[T]`)
    /// The deny-by-default lint dangerous_implicit_autorefs, where rustc 1.100 fires it: `(*p).len()` /
    /// `(*p).is_empty()` and `(*p)[a..b]` with p a raw pointer to a slice or str (an implicit `&*p`)
    fn implicit_autoref(&self, e: &Expr) -> R<()> {
        let raw_deref = |r: &Expr| match strip_paren(r) {
            Expr::Unary(op, x, _) if op == "*" => matches!(self.peek(x), Some(Ty::Ptr(_, Ty::Slice(_) | Ty::Str))),
            _ => false,
        };
        let hit = match e {
            Expr::MethodCall(recv, m, _, args, _) => args.is_empty() && matches!(m.as_str(), "len" | "is_empty") && raw_deref(recv),
            Expr::Index(b, k, _) => matches!(&**k, Expr::Range(..)) && raw_deref(b),
            _ => false,
        };
        if hit && !self.prog.allow_implicit_autorefs {
            return err(expr_start(e), "implicit autoref creates a reference to the dereference of a raw pointer (dangerous_implicit_autorefs)");
        }
        Ok(())
    }

    pub(crate) fn builtin_bound_pair_index(&self, base: &Expr, index: &Expr) -> bool {
        self.prog.index.contains_key("__exr_slice_bound_pair")
            && self.peek(index).is_some_and(|ty| self.prog.is_slice_bound_pair(ty))
            && match self.peek(base).map(|ty| self.strip_refs(ty)) {
                Some(Ty::Slice(_) | Ty::Array(..) | Ty::Str | Ty::Box(Ty::Slice(_) | Ty::Str)) => true,
                Some(Ty::Struct(sid)) => self.vec_fields(sid).is_some() || self.prog.structs[sid as usize].name == "String",
                _ => false,
            }
    }

    /// `s[r]` / `&s[r.clone()]` with `r` a Range value (quick-xml's `slice[(*r).clone()]`, #304) of a sequence or a
    /// string: the index of the written range of its fields, as the type inference reads it
    pub(crate) fn range_value_index(&self, e: &Expr) -> Option<Expr> {
        if !crate::ast_infer::RANGE_VALUES.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        match e {
            // (the key's shape, then its type, then the base's: most indexes are none of them)
            Expr::Index(b, k, sp) if matches!(&**k, Expr::Path(..) | Expr::Field(..) | Expr::Unary(..) | Expr::MethodCall(..) | Expr::Paren(..)) => {
                let r = self.range_of_value(k)?;
                let seq = match self.peek(b).map(|t| self.strip_refs(t)) {
                    Some(Ty::Array(..) | Ty::Slice(_) | Ty::Str) => true,
                    Some(Ty::Struct(sid)) => self.vec_fields(sid).is_some()
                        || self.prog.structs[self.prog.base_of(sid) as usize].name == "String"
                        || (self.prog.deref_to_seq.contains(&self.prog.base_of(sid))
                            && self.prog.std_method(sid, "index").is_none()
                            && self.prog.std_method(sid, "deref")
                                .is_some_and(|m| matches!(self.strip_refs(self.prog.sigs[m as usize].ret), Ty::Slice(_) | Ty::Str))),
                    _ => false,
                };
                seq.then(|| Expr::Index(b.clone(), Box::new(r), *sp))
            }
            Expr::Ref(m, x) if matches!(&**x, Expr::Index(..)) => {
                if let Some(ni) = self.range_value_index(x) {
                    return Some(Expr::Ref(*m, Box::new(ni)));
                }
                let (mut stmts, ix) = self.call_range_index(x)?;
                stmts.push(Stmt::Expr(Expr::Ref(*m, Box::new(ix)), false));
                Some(Expr::Block(None, false, crate::parse::Block { stmts, spos: Default::default() }))
            }
            _ => None,
        }
    }

    /// `s[span.range()]` with a range a call gives (aho-corasick's `&s[span.range()]`, taffy's
    /// `tracks[item.range()].iter()`): the statement binding the range once, and the index of its written range
    pub(crate) fn call_range_index(&self, x: &Expr) -> Option<(Vec<Stmt>, Expr)> {
        // (a range a call gives, `&s[span.range()]` (aho-corasick's `impl Index<Span> for str`): evaluated once,
        // `{ let __exr_rv = span.range(); &s[__exr_rv.start..__exr_rv.end] }`)
        let Expr::Index(b, k, sp) = x else { return None };
        let (stmts, base, range) = self.call_range_parts(b, k)?;
        Some((stmts, Expr::Index(base, Box::new(range), *sp)))
    }

    /// Indexing and get/get_mut need the same evaluation order when the
    /// range is returned by a call. Bind it once before reading its fields.
    pub(crate) fn call_range_parts(&self, b: &Expr, k: &Expr) -> Option<(Vec<Stmt>, Box<Expr>, Expr)> {
        if !matches!(strip_paren(k), Expr::MethodCall(..) | Expr::Call(..) | Expr::Block(..)) {
            return None;
        }
        let Some(Ty::Struct(sid)) = self.peek(k) else { return None };
        let base = self.prog.base_of(sid) as usize;
        if !self.prog.struct_item.get(base).is_some_and(|&i| i >= self.prog.prelude_from) {
            return None;
        }
        let seq = match self.peek(b).map(|t| self.strip_refs(t)) {
            Some(Ty::Array(..) | Ty::Slice(_) | Ty::Str) => true,
            Some(Ty::Struct(s)) => self.vec_fields(s).is_some() || self.prog.structs[self.prog.base_of(s) as usize].name == "String",
            _ => false,
        };
        if !seq {
            return None;
        }
        // (the base is evaluated before the range, as rustc does: a base with effects is bound first where it is a
        // reference; an owned one with effects, whose temporary the result would borrow, is left as written)
        // (a place whose own index the range call takes mutably, `a[i][rg(&mut i)]`, is not taken over: the call may
        // change what it selects, which the rewrite, evaluating the call first, would not see)
        fn index_names(e: &Expr, out: &mut Vec<String>) {
            match e {
                Expr::Index(b, k, _) => {
                    index_names(b, out);
                    out.extend(crate::ast_closure::free_vars(k));
                }
                Expr::Field(b, _, _) | Expr::Paren(b) | Expr::Unary(_, b, _) => index_names(b, out),
                _ => {}
            }
        }
        let mut names = vec![];
        index_names(b, &mut names);
        fn mut_ref_of(e: &Expr, names: &[String]) -> bool {
            if let Expr::Ref(true, x) | Expr::RawRef(true, x) = e
                && let Expr::Path(None, p) = strip_paren(x)
                && p.segs.len() == 1
                && names.contains(&p.segs[0].name)
            {
                return true;
            }
            let mut found = false;
            crate::ast_closure::each_child_pub(e, &mut |c| found = found || mut_ref_of(c, names));
            found
        }
        if !names.is_empty() && mut_ref_of(k, &names) {
            return None;
        }
        let mut stmts = vec![];
        let b = if self.pure_place(b) {
            Box::new(b.clone())
        } else if matches!(self.peek(b), Some(Ty::Ref(..))) {
            stmts.push(Stmt::Let(Pat::Ident(false, false, "__exr_rb".into(), None), None, Some(b.clone()), None, Default::default()));
            Box::new(path_expr("__exr_rb"))
        } else {
            return None;
        };
        let r = Self::range_fields(&self.prog.structs[base].name, &path_expr("__exr_rv"))?;
        stmts.push(Stmt::Let(Pat::Ident(false, false, "__exr_rv".into(), None), None, Some(k.clone()), None, Default::default()));
        Some((stmts, b, r))
    }

    /// e is `recv.clone()` of a derived `Clone` (its result t a struct whose type derives it), recv a place reached
    /// from a local through derefs, references taken and fields (`(**(&lock)).clone()`, `(*self.x).clone()`): that
    /// local
    pub(crate) fn derived_clone_of_place(&self, e: &Expr, t: Ty) -> Option<u32> {
        // (`S::clone(&lock)` as written, which derived_ufcs makes a block of: its argument)
        let recv: &Expr = match strip_paren(e) {
            Expr::MethodCall(recv, m, _, args, _) if m == "clone" && args.is_empty() => recv,
            Expr::Call(f, args) if args.len() == 1 && matches!(strip_paren(f), Expr::Path(None, p) if p.segs.len() == 2 && p.segs[1].name == "clone") => &args[0],
            _ => return None,
        };
        let Ty::Struct(sid) = t else { return None };
        let base = self.prog.base_of(sid);
        if !self.prog.derived.get(&base).is_some_and(|ds| ds.iter().any(|d| d == "Clone")) {
            return None;
        }
        let mut x: &Expr = recv;
        for _ in 0..16 {
            match x {
                Expr::Paren(i) | Expr::Ref(_, i) | Expr::Field(i, _, _) => x = i,
                Expr::Unary(op, i, _) if op == "*" => x = i,
                Expr::Path(None, p) => return ident_of(p).and_then(|n| self.bk_local_of(n)),
                _ => return None,
            }
        }
        None
    }

    pub(crate) fn expr(&mut self, e: &Expr, expected: Option<Ty>) -> R<V> {
        // (no value has an unsized type: `&S { .. }` where `&S<[T]>` is expected makes an `S<[T; N]>`, then coerced)
        let expected = expected.filter(|t| !t.is_dst_struct());
        if self.user_code && matches!(e, Expr::MethodCall(..) | Expr::Index(..)) {
            self.implicit_autoref(e)?;
        }
        // (a returned position: what is borrowed and read in it is returned (Bk::ret_leaves))
        let returned = !self.bk.ret_leaves.is_empty() && self.bk.ret_leaves.contains(&(e as *const Expr as usize));
        if returned {
            self.bk.in_ret += 1;
        }
        let held = self.held.len();
        self.hold_operands(e);
        let r = self.expr_at(e, expected);
        self.held.truncate(held);
        if returned {
            self.bk.in_ret -= 1;
        }
        let mut r = r?;
        if held != 0 {
            r = self.settle_held(e, r);
        }
        // (Inline::record: the type at the expression's own token, a path's start, a method's or a field's name)
        if self.types_rec && self.inline_depth == 0 {
            match e {
                Expr::Path(_, p) => super::rec_type(p.pos, r.1),
                Expr::MethodCall(.., sp) | Expr::Field(.., sp) => super::rec_type(sp.at, r.1),
                _ => {}
            }
        }
        // (a tuple struct's or an enum's value built by its constructor or named by its variant's path (`St(Some(x))`,
        // `En::A(x)`, `En::<T>::B`), of a type that bounds a type parameter by 'static: the type is well formed)
        if self.rg.on && self.inline_depth == 0 && matches!(e, Expr::Path(..) | Expr::Call(..)) {
            self.rg_ctor_wf(e, r.1);
        }
        Ok(r)
    }

    /// An independently typed expression can coerce even inside a trait method's argument.
    fn expr_with_fixed_type(&mut self, e: &Expr, ty: Ty) -> R<V> {
        let trait_pick = std::mem::take(&mut self.trait_pick);
        let result = self.expr(e, Some(ty));
        self.trait_pick = trait_pick;
        result
    }

    /// `Rc<T>` / `Arc<T>` / `Weak<T>` / `NonNull<T>` → the pointer to an unsized T (std's CoerceUnsized of its pointers),
    /// of a value v of type t where want is expected: None where it is no such coercion
    pub(crate) fn pointer_unsize(&mut self, e: &Expr, want: Ty, v: Value, t: Ty) -> R<Option<V>> {
        // `Rc<T>` / `Arc<T>` → `Rc<dyn Trait>` / `Arc<dyn Trait>` and `Rc<[T; N]>` → `Rc<[T]>` (std's CoerceUnsized of
        // its pointers): the pointer to the value made a pair with T's vtable or N, as a Box's; the counts stay
        // before the value. And `Rc<dyn Tr + Send>` → `Rc<dyn Tr>`, the same pair
        if let (want @ Ty::Struct(ws), Ty::Struct(gs)) = (want, t)
            && ws != gs
            // (only to an unsized argument: most structs expected are not these)
            && (matches!(self.prog.structs[ws as usize].args.first(), Some(Ty::Dyn(_) | Ty::Slice(_)))
                || matches!(self.prog.structs[ws as usize].args.first(), Some(&w) if w.is_dst_struct()))
        {
            let (wb, gb) = (self.prog.base_of(ws), self.prog.base_of(gs));
            // (and `NonNull<T>` → `NonNull<dyn Trait>`, one pointer the pair replaces: anyhow's `Ref::from_raw(NonNull::
            // new_unchecked(addr_of!((*p)._object).cast_mut()))` for a `Ref<dyn StdError>`)
            let nonnull = self.prog.structs[wb as usize].name == "NonNull" && self.prog.struct_item.get(wb as usize).is_some_and(|&i| i >= self.prog.prelude_from);
            let weak = matches!(self.std_struct_name(ws), "__RcWeak" | "__ArcWeak");
            if wb == gb && (self.prog.is_prelude_rc(wb) || weak || nonnull) {
                let (wa, ga) = (self.prog.structs[ws as usize].args.first().copied(), self.prog.structs[gs as usize].args.first().copied());
                match (wa, ga) {
                    (Some(Ty::Dyn(w)), Some(Ty::Dyn(g))) if w != g => {
                        if let Some(fat) = self.dyn_upcast(v, g, w) {
                            return Ok(Some((Some(fat), want)));
                        }
                    }
                    (Some(Ty::Dyn(tr)), Some(inner)) if !inner.is_unsized() => {
                        self.fn_item_into_dyn(e, inner, tr)?;
                        let p = self.load_pointer_word(v, 0);
                        let fat = self.to_dyn(p, inner, tr.as_str(), SP)?;
                        return Ok(Some((Some(fat), want)));
                    }
                    (Some(Ty::Slice(we)), Some(Ty::Array(ge, n))) if we == ge => {
                        let p = self.load_pointer_word(v, 0);
                        let fat = self.make_fat(p, n as i64);
                        return Ok(Some((Some(fat), want)));
                    }
                    // (`Rc<W<A>>` → `Rc<W<dyn Tr>>` of a struct whose last field is unsized: the pair with the
                    // tail's vtable or length, as a Box's (`Rc<RefCell<dyn Obs>>`))
                    (Some(w), Some(g)) if w.is_dst_struct() && let Some(m) = self.unsize_tail(w, g) => {
                        let p = self.load_pointer_word(v, 0);
                        let fat = self.make_unsized(p, m, expr_start(e))?;
                        return Ok(Some((Some(fat), want)));
                    }
                    _ => {}
                }
            }
        }
        Ok(None)
    }

    fn expr_at(&mut self, e: &Expr, expected: Option<Ty>) -> R<V> {
        // (the type arguments a path writes are well formed: `None::<Static<T>>` with `struct Static<T: 'static>(T)`)
        if self.rg.on && self.inline_depth == 0 {
            let p = match e {
                Expr::Path(_, p) => Some(p),
                Expr::Call(f, ..) => match &**f {
                    Expr::Path(_, p) => Some(p),
                    _ => None,
                },
                _ => None,
            };
            if let Some(p) = p.filter(|p| p.segs.iter().any(|s| s.args.iter().any(|a| matches!(a, crate::parse::GArg::Ty(_))))) {
                for seg in &p.segs {
                    self.rg_targs_wf(&seg.args, super::borrowck::pos(e));
                }
            }
            // (and a method call's: `r.use_ty::<Static<T>>()`)
            if let Expr::MethodCall(_, _, targs, ..) = e {
                if targs.iter().any(|a| matches!(a, crate::parse::GArg::Ty(_))) {
                    self.rg_targs_wf(targs, super::borrowck::pos(e));
                }
            }
        }
        // (the places inside a sub-expression are accesses of their own)
        let pd = std::mem::take(&mut self.bk.place_depth);
        let hint_only = std::mem::take(&mut self.bk.move_mut_hint);
        self.bk.exp_none = std::mem::take(&mut self.bk.move_mut_next) && (expected.is_none() || hint_only);
        self.bk.exp_hint = std::mem::take(&mut self.bk.hint_next);
        // (a block's tail's receiver that is a temporary: what its value holds (bk_watch_tail))
        let watched = !self.bk.watch.is_empty() && self.bk.watch.contains(&(e as *const Expr as usize));
        // (or a copy of one: a method call at a watched position)
        let at = if !self.bk.watch_at.is_empty() && matches!(e, Expr::MethodCall(..)) {
            let p = super::err_pos(e);
            self.bk.watch_at.iter().position(|w| w.0 == p)
        } else {
            None
        };
        if watched || at.is_some() {
            self.bk_frame();
        }
        // (a place read or a call's result of a type that holds no reference (`*d` of `d: &mut bool`, `p.0` of a
        // number, `mem::replace(d, false)`) carries none of the loans it is reached through or made from: `(*d, log)`
        // holds only what log holds)
        let read = self.bk.on && (matches!(e, Expr::Unary(op, ..) if op == "*") || matches!(e, Expr::Field(..) | Expr::Index(..) | Expr::Call(..) | Expr::MethodCall(..)));
        let mark = if read { self.bk.frames.last().map(|f| (self.bk.frames.len(), f.len())) } else { None };
        // (a local `s: &&U` where a `&U` is expected: the deref coercion copies `*s` out, so the value holds what that
        // holds, not the loan s is (bk_copy_out_of))
        let coerced = match (expected, strip_paren(e)) {
            (Some(Ty::Ref(_, w)), Expr::Path(None, p)) if self.bk.on && self.bk.level >= 2 && !matches!(w, Ty::Ref(..) | Ty::Param(_)) => {
                match ident_of(p).and_then(|n| self.bk_local_of(n)).map(|l| (l, self.bk.locals[l as usize].ty)) {
                    // The copy also precedes a further coercion of the inner
                    // reference, e.g. an item of &Vec<&String> returned as &str.
                    Some((l, Ty::Ref(_, Ty::Ref(false, i)))) if *i == w
                        || matches!(w, Ty::Str) && self.builtin_string(**i)
                        || matches!((**i, *w), (Ty::Struct(s), Ty::Slice(item))
                            if self.std_struct_name(s) == "Vec" && self.prog.structs[s as usize].args.as_slice() == [*item]) =>
                    {
                        self.bk.frames.last().map(|f| (self.bk.frames.len(), f.len(), l))
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        let r = self.expr_inner(e, expected);
        if let (Some((n, k, l)), true) = (coerced, self.bk_on()) {
            if self.bk.frames.len() == n && self.bk.frames.last().is_some_and(|f| f[k..].contains(&borrowck::Src::Local(l))) {
                // Return checking also reads the expression directly, so
                // remember the copied local as well as updating this frame.
                self.bk_autoderef(e, k);
            }
        }
        if let (Some((n, k)), Ok((_, t))) = (mark, &r) {
            // (not a call whose result `impl Trait` captures its arguments' borrows: it holds them, whatever its hidden type)
            if self.bk.frames.len() == n && *t != Ty::Never && self.bk_on() && !self.bk_ty(*t).1 && !self.bk_opaque_call(e) && !self.bk_borrowing_fn_ptr(e, *t) {
                if let Some(f) = self.bk.frames.last_mut() {
                    f.truncate(k);
                }
            } else if self.bk.frames.len() == n && let Some(source) = self.bk_project_call_field(e) {
                if let Some(frame) = self.bk.frames.last_mut() {
                    frame.truncate(k);
                    frame.push(source);
                }
            } else if self.bk.frames.len() == n && self.bk_on() && self.derived_clone_of_place(e, *t).is_some() {
                // (a derived `Clone`'s `clone()` of a place (`SignalData::clone(&lock)` of a guard, as `(**(&lock)).clone()`
                // (derived_ufcs), signal-hook-registry): a copy of what the place holds, not its borrow. What the
                // place's local holds stands for it)
                let mut l = self.derived_clone_of_place(e, *t).unwrap();
                // (through a reference local (derived_ufcs' `let __q: &S = &lock;`): what it points to holds, not its
                // loan (bk_copy_out_of))
                if matches!(self.bk.locals[l as usize].ty, Ty::Ref(..)) && !self.bk.locals[l as usize].via_ref {
                    l = self.bk_copy_out_of(l, *t);
                }
                let refs = self.bk.locals[l as usize].refs;
                if let Some(f) = self.bk.frames.last_mut() {
                    f.truncate(k);
                    if refs {
                        f.push(borrowck::Src::Local(l));
                    }
                }
            } else if self.bk.frames.len() == n && self.bk_on() && self.bk.level >= 2 && self.bk_ty(*t) == (true, true)
                && let Some((l, u)) = self.ref_field_root(e)
                && self.bk.frames.last().is_some_and(|f| f[k..].contains(&borrowck::Src::Local(l)))
            {
                // (a Copy field holding references read through a reference local (`sp.0` with `sp: &mut Pts<'a>` and
                // `0: &'a [u8]`, ttf-parser's gvar.rs): it holds what the referent holds, not the loan the local is
                // (bk_copy_out_of))
                let c = self.bk_copy_out_of(l, u);
                // An overloaded deref also recorded the temporary receiver loan.
                // Only the copied reference survives the field read.
                let copied = matches!(t, Ty::Ref(false, _)) && self.deref_field_root(e) == Some(l);
                if let Some(f) = self.bk.frames.last_mut() {
                    if copied {
                        f.truncate(k);
                        f.push(borrowck::Src::Local(c));
                    }
                    for s in f[k..].iter_mut() {
                        if *s == borrowck::Src::Local(l) {
                            *s = borrowck::Src::Local(c);
                        }
                    }
                }
            } else if self.bk.frames.len() == n && self.bk_on() && self.bk.level >= 2 && self.bk_ty(*t) == (true, true)
                && self.call_ref_field(e)
            {
                if let Some(srcs) = self.bk.frames.last_mut().filter(|f| f.len() > k).map(|f| f.split_off(k)) {
                    let c = self.bk_copy_out_srcs(srcs, *t);
                    self.bk.autoderef.insert(e as *const Expr as usize, c);
                    self.bk.src(borrowck::Src::Local(c));
                }
            } else if self.bk.frames.len() == n && self.bk_on() {
                // (a copy out of an overloaded deref of a local (`let c = *sc;` with `sc: StepCursor<'c>`, `Target =
                // Cursor<'c>`): what the target holds is what the local holds, not the borrow `deref(&sc)` takes of it
                // (syn's `input.step(|cursor| { let mut cursor = *cursor; .. })`))
                // (and a field copied out through an overloaded deref the field access makes (`unerased._object.error.inner`
                // with `error: ManuallyDrop<Error>`, anyhow's context_chain_drop_rest): what the place's local holds)
                if let Some(local) = self.deref_field_root(e) && self.bk_ty(*t).0 {
                    let held = self.bk_deref_copied(local, *t);
                    if let Some(f) = self.bk.frames.last_mut() {
                        f.truncate(k);
                        f.extend(held);
                    }
                }
                if let Expr::Unary(op, x, _) = strip_paren(e) {
                    if op == "*" && matches!(self.peek(x), Some(Ty::Struct(_))) {
                        if let Some((bp, _)) = self.bk_place(x).filter(|(bp, _)| bp.proj.iter().all(|p| matches!(p, borrowck::Proj::Field(_)))) {
                            let refs = self.bk.locals[bp.local as usize].refs;
                            if let Some(f) = self.bk.frames.last_mut() {
                                f.truncate(k);
                                if refs {
                                    f.push(borrowck::Src::Local(bp.local));
                                }
                            }
                        }
                    }
                }
            }
        }
        if watched || at.is_some() {
            let s = self.bk_frame_end();
            if let Some(i) = at {
                for x in &s {
                    if !self.bk.watch_at[i].1.contains(x) {
                        self.bk.watch_at[i].1.push(*x);
                    }
                }
            }
            if watched {
                self.bk.watched.insert(e as *const Expr as usize, s);
            }
        }
        self.bk.place_depth = pd;
        let (v, t) = r.map_err(|m| {
            // (the error gets the start line:col of the innermost positioned expression; ACG_DEBUG_AT=1 adds the expression)
            let m = if super::debug_at() && !m.contains(" (at `") {
                let d = format!("{e:?}");
                format!("{m} (at `{}`)", d.chars().take(400).collect::<String>())
            } else {
                m
            };
            self.at(err_pos(e), m)
        })?;
        if self.prog.tdb.has_trait_arg_regions && let Some(want) = expected {
            let dyn_mismatch = match (t, want) {
                (Ty::Struct(got), Ty::Struct(dest)) if got != dest => {
                    if !self.rg.dyn_tuples.is_empty()
                        && self.inferred_dyn_tuple_matches(e, got, dest, value_pos(e))
                    {
                        return Ok((v, want));
                    }
                    super::dyn_owner_object(self.prog, t).is_some()
                        && super::dyn_owner_object(self.prog, want).is_some()
                }
                (Ty::Ref(_, Ty::Dyn(_)), Ty::Ref(_, Ty::Dyn(_)))
                | (Ty::Ptr(_, Ty::Dyn(_)), Ty::Ptr(_, Ty::Dyn(_))) => t != want,
                (Ty::Box(got), Ty::Box(dest)) => {
                    super::boxes_to_dyn(*got) && super::boxes_to_dyn(*dest) && got != dest
                }
                _ => false,
            };
            if dyn_mismatch && self.inferred_dyn_coercion_matches(e, t, want) {
                return Ok((v, want));
            }
        }
        // `&Box<T>` → `&T` (deref coercion: `e = x;` with x: &Box<Expr>)
        if let (Some(want @ Ty::Ref(m2, we)), Some(val), Ty::Ref(m1, Ty::Box(bi))) = (expected, v, t) {
            if *we == **bi && !bi.is_unsized() && (m1 || !m2) {
                let p = self.load_pointer_word(val, 0);
                return Ok((Some(p), want));
            }
            // (`&Box<String>` → `&str`, `&Box<Vec<T>>` → `&[T]`: the Box's contents, then their deref, two steps of the
            // coercion (target-lexicon's `CustomVendor::Owned(s) => s` with `s: &Box<String>` for a `&str` result))
            if let (Ty::Str | Ty::Slice(_), Ty::Struct(sid)) = (*we, **bi)
                && (m1 || !m2)
                && (self.vec_fields(sid).is_some() || self.builtin_string(Ty::Struct(sid)))
            {
                let p = self.load_pointer_word(val, 0);
                if let Some((fat, ft)) = self.deref_to_slice(p, sid, m2) && ft == want {
                    return Ok((Some(fat), want));
                }
            }
        }
        // Pin's shared dereference borrows the pointee of its standard pointer.
        if let (Some(want @ Ty::Ref(false, target)), Some(value), Ty::Ref(_, Ty::Struct(pin))) = (expected, v, t)
            && self.prog.is_prelude_pin(*pin)
            && let [Ty::Box(inner) | Ty::Ref(_, inner)] = self.prog.structs[*pin as usize].args.as_slice()
            && inner == &target
        {
            let ptr = if target.is_unsized() { value } else { self.load_pointer_word(value, 0) };
            return Ok((Some(ptr), want));
        }
        // (a value of a closure type with no captures where a fn pointer is expected: its fn-pointer instance)
        if let (Some(want @ Ty::Fn(_)), Ty::Struct(sid), true) = (expected, t, self.lub_fnptr > 0 && matches!(e, Expr::Path(None, p) if p.segs.len() == 1)) {
            let b = self.prog.base_of(sid);
            if let Some(&cid) = self.prog.closure_of_struct.get(&b) {
                if self.prog.structs[sid as usize].fields.is_empty() && self.closure_sig(t).is_some_and(|s| matches!(want, Ty::Fn(f) if f.params == s.0 && f.ret == s.1)) {
                    let args = self.prog.structs[sid as usize].args.clone();
                    let (iid, sig) = {
                        let mut g = self.insts.lock().unwrap();
                        let iid = g.request_fnptr(self.prog, cid, args).or_else(|e| err(SP, e))?;
                        (iid, g.sig(self.prog, iid).clone())
                    };
                    self.requested.push(iid);
                    let fr = self.fref(iid, &sig);
                    let v = self.b.ins().func_addr(PTR, fr);
                    return Ok((Some(v), want));
                }
            }
        }
        // `&T` / `&mut T` → `*const T` / `*mut T`
        if let (Some(want @ Ty::Ptr(m2, pe)), Ty::Ref(m1, re)) = (expected, t) {
            if pe == re && (m1 || !m2) {
                return Ok((v, want));
            }
            // (`&[T; N]` → `*const [T]`: the fat pointer (address, N), as the cast makes it; `&[T]` is one already)
            match (pe, re, v) {
                (Ty::Slice(we), Ty::Array(ge, n), Some(v)) if we == ge && (m1 || !m2) => {
                    let fat = self.make_fat(v, *n as i64);
                    return Ok((Some(fat), want));
                }
                (Ty::Slice(we), Ty::Slice(ge), _) if we == ge && (m1 || !m2) => return Ok((v, want)),
                _ => {}
            }
        }
        if let (Some(want @ Ty::Ref(m2, Ty::Slice(we))), Some(v), Ty::Ref(m1, Ty::Array(ge, n))) = (expected, v, t) {
            if we == ge && (m1 || !m2) {
                let fat = self.make_fat(v, *n as i64);
                return Ok((Some(fat), want));
            }
        }
        // `&S<[T; N]>` → `&S<[T]>` (and to `*const S<[T]>`, `Box<S<[T; N]>>` → `Box<S<[T]>>`): the address and N
        if let (Some(want @ (Ty::Ref(m2, wi) | Ty::Ptr(m2, wi))), Some(v), Ty::Ref(m1, gi) | Ty::Ptr(m1, gi)) = (expected, v, t) {
            if (m1 || !m2) && !(matches!(want, Ty::Ref(..)) && matches!(t, Ty::Ptr(..))) {
                if let Some(m) = self.unsize_tail(*wi, *gi) {
                    let fat = self.make_unsized(v, m, expr_start(e))?;
                    return Ok((Some(fat), want));
                }
            }
        }
        if let (Some(want @ Ty::Box(wi)), Some(v), Ty::Box(gi)) = (expected, v, t) {
            if let Some(m) = self.unsize_tail(*wi, *gi) {
                let fat = self.make_unsized(v, m, expr_start(e))?;
                return Ok((Some(fat), want));
            }
        }
        // `&mut T` → `&T` (`Box<T>` is a `&mut T` too, so it becomes `&T` here)
        if let (Some(want @ Ty::Ref(false, wi)), Ty::Ref(true, gi)) = (expected, t) {
            if wi == gi {
                return Ok((v, want));
            }
        }
        // (`strategy: PhantomData` for a `PhantomData<fn(S) -> S>`: a generic unit struct, with no fields, is the
        // instance it is expected to be)
        if let (Some(want @ Ty::Struct(x)), Ty::Struct(y)) = (expected, t) {
            if x != y && self.prog.base_of(x) == self.prog.base_of(y) && !self.prog.structs[y as usize].is_enum && self.prog.structs[y as usize].fields.is_empty() && self.prog.structs[x as usize].fields.is_empty() && !matches!(e, Expr::Call(..) | Expr::MethodCall(..)) {
                return Ok((v, want));
            }
        }
        // `&Box<[T]>` → `&[T]` (what the reference points to is the (pointer, length) pair, a `&[T]`'s value)
        if let (Some(want @ Ty::Ref(m2, Ty::Slice(we))), Some(v), Ty::Ref(m1, Ty::Box(Ty::Slice(ge)))) = (expected, v, t) {
            if we == ge && (m1 || !m2) {
                return Ok((Some(v), want));
            }
        }
        // (`&Box<str>` → `&str`: the same pair, `f.write_str(&self.sym)` (#315))
        if let (Some(want @ Ty::Ref(m2, Ty::Str)), Some(v), Ty::Ref(m1, Ty::Box(Ty::Str))) = (expected, v, t) {
            if m1 || !m2 {
                return Ok((Some(v), want));
            }
        }
        // (`&Box<Foo<[T]>>` → `&Foo<[T]>`: the same)
        if let (Some(want @ Ty::Ref(m2, wi)), Some(v), Ty::Ref(m1, Ty::Box(gi))) = (expected, v, t) {
            if *wi == **gi && wi.is_dst_struct() && (m1 || !m2) {
                return Ok((Some(v), want));
            }
        }
        // `Box<[T; N]>` → `Box<[T]>` (the pointer and N)
        if let (Some(want @ Ty::Box(Ty::Slice(we))), Some(v), Ty::Box(Ty::Array(ge, n))) = (expected, v, t) {
            if we == ge {
                let fat = self.make_fat(v, *n as i64);
                return Ok((Some(fat), want));
            }
        }
        // (`Box<dyn Tr + Send>` → `Box<dyn Tr>`, also behind `&` / `*const`: an object that drops auto traits is the
        // same value)
        if let (Some(want), Some(v)) = (expected, v) {
            if let (Ty::Box(Ty::Dyn(src)), Ty::Box(Ty::Dyn(_))) = (t, want)
                && src.contains("'_") && self.elided_dyn_call_result(e, t, want)
            {
                return Ok((Some(v), want));
            }
            // A nullary factory has no input whose lifetime the result
            // could carry. Its impl's generic lifetime can instantiate the
            // elided argument of the expected boxed object.
            if let (Ty::Box(Ty::Dyn(_)), Ty::Box(Ty::Dyn(g))) = (want, t)
                && matches!(e, Expr::Call(_, args) if args.is_empty()) && !g.contains("'static")
                && super::elided_dyn_lifetimes_fit(self.prog, want, t)
            {
                return Ok((Some(v), want));
            }
            let upcast = match (want, t) {
                (Ty::Box(Ty::Dyn(w)), Ty::Box(Ty::Dyn(g))) if w != g => self.dyn_upcast(v, g, w),
                (Ty::Ref(m2, Ty::Dyn(w)), Ty::Ref(m1, Ty::Dyn(g)))
                | (Ty::Ptr(m2, Ty::Dyn(w)), Ty::Ref(m1, Ty::Dyn(g)) | Ty::Ptr(m1, Ty::Dyn(g)))
                    if w != g && (m1 || !m2) => self.dyn_upcast(v, g, w),
                _ => None,
            };
            if let Some(fat) = upcast {
                return Ok((Some(fat), want));
            }
        }
        // `Box<T>` → `Box<dyn Trait>`
        if let (Some(want @ Ty::Box(Ty::Dyn(tr))), Some(v), Ty::Box(inner)) = (expected, v, t) {
            if !matches!(inner, Ty::Dyn(_)) {
                let bound = crate::types::dyn_autos(tr).0;
                if let Some((projection, wanted, found)) = self.prog.binding_mismatch(*inner, bound, &[], &[]) {
                    return err(expr_start(e), format!(
                        "type mismatch resolving `{projection} == {}`: it is `{}` (E0271)",
                        self.prog.tn(wanted), self.prog.tn(found),
                    ));
                }
                self.fn_item_into_dyn(e, *inner, tr)?;
                let fat = self.to_dyn(v, *inner, tr.as_str(), SP)?;
                return Ok((Some(fat), want));
            }
        }
        // Pin has the same layout as its pointer, including the metadata of an unsized pointee.
        if let (Some(want @ Ty::Struct(ws)), Some(v), Ty::Struct(gs)) = (expected, v, t)
            && ws != gs
            && self.prog.is_prelude_pin(ws)
            && self.prog.is_prelude_pin(gs)
            && let [from] = self.prog.structs[gs as usize].args.as_slice()
            && let [to] = self.prog.structs[ws as usize].args.as_slice()
            && let Some(fat) = self.unsize_pinned_pointer(v, *from, *to, expr_start(e))?
        {
            return Ok((Some(fat), want));
        }
        // Convert a pinned boxed future into the representation of an opaque future result.
        if let (Some(want @ Ty::Struct(ws)), Some(v), Ty::Struct(gs)) = (expected, v, t)
            && ws != gs
            && self.prog.is_async_fut(ws)
            && self.prog.is_prelude_pin(gs)
            && matches!(self.prog.structs[gs as usize].args.first(), Some(Ty::Box(_)))
            && let Some(m) = self.prog.method(gs, "__into_async")
        {
            let (r, rt) = self.call_fn_vals(m, &[(v, t)], SP)?;
            if rt == want {
                return Ok((r, want));
            }
        }
        // A future F → `impl Future<Output = T>` in a result (`__AsyncFut<T>`, see the parser): F polled where it
        // stands at the first poll (`__exr_async_from`)
        if let (Some(want @ Ty::Struct(ws)), Some(v)) = (expected, v)
            && t != want
            && self.prog.is_async_fut(ws)
            && self.prog.index.contains_key("__exr_async_from")
            && !self.prog.has_param(t)
            && self.prog.future_output(t).is_some_and(|o| self.prog.structs[ws as usize].args.first() == Some(&o))
        {
            let (r, rt) = self.call_named("__exr_async_from", vec![t], &[(v, t)], SP)?;
            if rt == want {
                return Ok((r, want));
            }
        }
        if let (Some(want @ Ty::Struct(_)), Some(v), Ty::Struct(_)) = (expected, v, t)
            && let Some(r) = self.pointer_unsize(e, want, v, t)?
        {
            return Ok(r);
        }
        // (`*mut T` / `*const T` → `*const dyn Trait`, and `*mut [T; N]` → `*mut [T]`: the same pair as a reference's)
        if let (Some(want @ Ty::Ptr(m2, wi)), Some(v), Ty::Ptr(m1, gi)) = (expected, v, t) {
            if m1 || !m2 {
                match (*wi, *gi) {
                    (Ty::Dyn(tr), inner) if !inner.is_unsized() => {
                        let fat = self.to_dyn(v, inner, tr.as_str(), SP)?;
                        return Ok((Some(fat), want));
                    }
                    (Ty::Slice(we), Ty::Array(ge, n)) if we == ge => {
                        let fat = self.make_fat(v, n as i64);
                        return Ok((Some(fat), want));
                    }
                    _ => {}
                }
            }
        }
        // (`&ManuallyDrop<dyn Tr>` → `&dyn Tr`, unsized already: its deref, not an unsizing (syn's `NoDrop<dyn
        // IterTrait>`'s `&self.0`))
        if let (Some(want @ Ty::Ref(m2, wi @ Ty::Dyn(_))), Some(v0), Ty::Ref(m1, Ty::Struct(sid0))) = (expected, v, t) {
            let base = self.prog.base_of(*sid0);
            let md = self.prog.structs[base as usize].name == "ManuallyDrop" && self.prog.struct_item.get(base as usize).is_some_and(|&i| i >= self.prog.prelude_from);
            if md && Ty::Struct(*sid0).is_dst_struct() && (m1 || !m2) && self.prog.std_method(*sid0, "deref").is_some() {
                if let Some(r) = self.deref_coerce_user(v0, *sid0, *wi, m2, expr_start(e))? {
                    return Ok((Some(r), want));
                }
            }
        }
        // `&T` → `&dyn Trait` (data pointer + vtable)
        if let (Some(want @ Ty::Ref(m2, Ty::Dyn(tr))), Some(v), Ty::Ref(m1, inner)) = (expected, v, t) {
            if !matches!(inner, Ty::Dyn(_)) && (m1 || !m2) {
                self.fn_item_into_dyn(e, *inner, tr)?;
                let fat = self.to_dyn(v, *inner, tr.as_str(), SP)?;
                return Ok((Some(fat), want));
            }
        }
        // `&W` → `&Target` through W's Deref (`deref_mut` for a `&mut`), as many as reach the type wanted (deref
        // coercion: `is_str(&value)` of an `Either<String, &str>`, whose Deref gives the str through String's). Last,
        // after the coercions above, and never to a `dyn`, which `&W` itself coerces to
        let (dv, dt) = match (expected, t) {
            (Some(w @ Ty::Ref(_, wi)), Ty::Ref(_, Ty::Ref(..))) if !matches!(wi, Ty::Dyn(_)) && !self.prog.has_param(*wi) => {
                self.deref_refs(v, t, w)
            }
            _ => (v, t),
        };
        if dt != t {
            if expected == Some(dt) {
                return Ok((dv, dt));
            }
            if let (Some(want @ Ty::Ref(false, target)), Ty::Ref(true, pointee)) = (expected, dt)
                && target == pointee
            {
                return Ok((dv, want));
            }
        }
        // Vec and String can still coerce to a slice or str after peeling references.
        if let (Some(want @ Ty::Ref(m2, Ty::Slice(_) | Ty::Str)), Some(v), Ty::Ref(m1, Ty::Struct(sid))) = (expected, dv, dt)
            && (m1 || !m2)
            && let Some((fat, ft)) = self.deref_to_slice(v, *sid, m2)
            && ft == want
        {
            return Ok((Some(fat), want));
        }
        if let (Some(want @ Ty::Ref(m, target @ (Ty::Str | Ty::Slice(_)))), Some(v0), Ty::Ref(m1, Ty::Box(inner @ Ty::Struct(sid)))) = (expected, dv, dt)
            && (m1 || !m)
            && self.unsized_deref_of(**inner, m).is_some_and(|(_, _, ty)| ty == want)
        {
            let data = self.load_pointer_word(v0, 0);
            if let Some(r) = self.deref_coerce_user(data, *sid, *target, m, expr_start(e))? {
                return Ok((Some(r), want));
            }
        }
        if let (Some(want @ Ty::Ref(m2, wi)), Some(v0), Ty::Ref(m1, Ty::Struct(sid0))) = (expected, dv, dt) {
            // (a program's type's Deref, and the prelude's Rc / Arc (`f(&rc)` with `fn f(v: &Vec<i32>)`,
            // `Vec::clone(&self.inner)` of proc-macro2's RcVec): not the prelude's others (`PathBuf` → `Path`), as
            // `ToolA::from(&path_buf)` with impls of `From<&Path>` and `From<&str>` is rustc's E0277, no coercion)
            // (an Rc's to a `&` only: it has no DerefMut, so a `&mut Rc<T>` is no `&mut T`)
            let base = self.prog.base_of(*sid0);
            // (and a CString's to a `&CStr`, quote's `Literal::c_string(self)` with `self: &CString`)
            let user = self.prog.struct_item.get(base as usize).is_some_and(|&i| i < self.prog.prelude_from)
                || (!m2 && self.prog.is_prelude_rc(base))
                || (!m2 && matches!(self.std_struct_name(base), "__CowSized" | "__CowOwned"))
                // At a coercion site, force a lazy value through its
                // deref method before e.g. converting Vec<T> to [T].
                || (!self.trait_pick && matches!(self.std_struct_name(base), "LazyLock" | "LazyCell"))
                || (!self.trait_pick && *wi == Ty::Str && self.prog.boxed_path_base == Some(base))
                || (!m2 && self.prog.structs[base as usize].name == "CString" && matches!(wi, Ty::Struct(c) if self.prog.structs[*c as usize].name == "CStr"))
                // std::io's vectored buffer wrappers dereference to their byte slices.
                || (matches!(wi, Ty::Slice(Ty::U8))
                    && (self.prog.structs[base as usize].name == "IoSliceMut" || (!m2 && self.prog.structs[base as usize].name == "IoSlice"))
                    && self.prog.struct_item.get(base as usize).is_some_and(|&i| i >= self.prog.prelude_from))
                // (and a ManuallyDrop's to its value, `&` or `&mut` (it has both): allocator-api2's `fn allocator(&self)
                // -> &A { &self.alloc }` with `alloc: ManuallyDrop<A>`)
                || (self.prog.structs[base as usize].name == "ManuallyDrop" && self.prog.struct_item.get(base as usize).is_some_and(|&i| i >= self.prog.prelude_from))
                // PathBuf and Cow<Path> can dereference to a shared Path when that type is already expected (and a
                // PathBuf to a mutable one).
                || (!self.trait_pick && *wi == Ty::Str
                    && matches!((self.prog.structs[base as usize].name.as_str(), m2), ("PathBuf", _) | ("__CowPath", false))
                    && self.prog.struct_item.get(base as usize).is_some_and(|&i| i >= self.prog.prelude_from));
            if user && (m1 || !m2) && !matches!(wi, Ty::Dyn(_)) && *wi != Ty::Struct(*sid0) && !self.prog.has_param(*wi) && (self.prog.std_method(*sid0, "deref").is_some() || self.prog.method(*sid0, "as_c_str").is_some()) {
                if let Some(r) = self.deref_coerce_user(v0, *sid0, *wi, m2, expr_start(e))? {
                    return Ok((Some(r), want));
                }
            }
        }
        // `&T` → `*const dyn Trait` (the same fat value as `&dyn Trait`)
        if let (Some(want @ Ty::Ptr(m2, Ty::Dyn(tr))), Some(v), Ty::Ref(m1, inner)) = (expected, v, t) {
            if m1 || !m2 {
                if matches!(inner, Ty::Dyn(t2) if t2 == tr || self.dyn_coerces(t2, tr)) {
                    return Ok((Some(v), want));
                }
                if !matches!(inner, Ty::Dyn(_) | Ty::Slice(_) | Ty::Str) {
                    let fat = self.to_dyn(v, *inner, tr.as_str(), SP)?;
                    return Ok((Some(fat), want));
                }
            }
        }
        Ok((v, t))
    }

    fn unsize_pinned_pointer(&mut self, place: Value, from: Ty, to: Ty, span: Sp) -> R<Option<Value>> {
        let (source, target) = match (from, to) {
            (Ty::Box(source), Ty::Box(target)) => (*source, *target),
            (Ty::Ref(source_mut, source), Ty::Ref(target_mut, target)) if source_mut || !target_mut => (*source, *target),
            (Ty::Struct(_), Ty::Struct(_)) => {
                let Some((source_base, source)) = self.prog.rc_receiver(from) else { return Ok(None) };
                let Some((target_base, target)) = self.prog.rc_receiver(to) else { return Ok(None) };
                if source_base != target_base {
                    return Ok(None);
                }
                (source, target)
            }
            _ => return Ok(None),
        };
        match (source, target) {
            (Ty::Dyn(source), Ty::Dyn(target)) => Ok(self.dyn_upcast(place, source.as_str(), target.as_str())),
            (source, Ty::Dyn(tr)) if !source.is_unsized() => {
                let data = self.load_pointer_word(place, 0);
                self.to_dyn(data, source, tr.as_str(), span).map(Some)
            }
            (Ty::Array(source, len), Ty::Slice(target)) if source == target => {
                let data = self.load_pointer_word(place, 0);
                Ok(Some(self.make_fat(data, len as i64)))
            }
            _ => Ok(None),
        }
    }

    /// The address of what `&W`'s derefs reach where a `&want` is wanted: W's `deref` (`deref_mut` for a `&mut`), then the
    /// target's, up to 8, and a String's / Vec's str / slice last. None where they do not reach it
    pub(crate) fn deref_coerce_user(&mut self, v: Value, sid: u32, want: Ty, m: bool, span: Sp) -> R<Option<Value>> {
        let (mut cur, mut s) = (v, sid);
        let check_const = self.user_code && (self.const_fn || self.const_initializer);
        let mut non_const = None;
        for _ in 0..8 {
            // (the prelude's CString, whose Deref to CStr is its `as_c_str`)
            let cstring = !m && self.prog.structs[self.prog.base_of(s) as usize].name == "CString" && self.prog.method(s, "as_c_str").is_some();
            let name = if cstring {
                "as_c_str"
            } else if m && self.prog.std_method(s, "deref_mut").is_some() {
                "deref_mut"
            } else {
                "deref"
            };
            if m && name == "deref" {
                return Ok(None);
            }
            let base = self.prog.base_of(s);
            let did = if self.prog.struct_item.get(base as usize).is_some_and(|&i| i < self.prog.prelude_from) {
                // Coercions call the trait implementation even beside an inherent method of the same name.
                let method = if m { "deref_mut" } else { "deref" };
                let key = format!("{}::{method}", self.prog.structs[base as usize].name);
                self.trait_candidate_where(&key, if m { "DerefMut" } else { "Deref" }, |id| self.self_fits(id, Ty::Struct(s)) && self.prog.impl_bounds_hold(id, Ty::Struct(s)))
            } else {
                self.prog.method(s, name)
            };
            let Some(did) = did else { return Ok(None) };
            if check_const && non_const.is_none() && !self.prog.sigs[did as usize].is_const
                && self.prog.item_of.get(did as usize).copied().flatten().is_some_and(|item| item < self.prog.prelude_from)
            {
                non_const = Some((s, did));
            }
            let (r, rt) = self.call_fn_vals(did, &[(cur, Ty::Ref(m, intern(Ty::Struct(s))))], SP)?;
            // A wrapper may dereference to a reference itself (e.g. ScopeGuard<&mut [u8]>).
            let (r, rt) = self.deref_refs(r, rt, Ty::Ref(m, intern(want)));
            let (Some(r), Ty::Ref(rm, inner)) = (r, rt) else { return Ok(None) };
            if m && !rm {
                return Ok(None);
            }
            // (a target that is a Box, `Zeroizing<Box<[u8]>>`'s: the Box's own deref, to its contents. A `&Box` of an
            // unsized one is the (pointer, length) pair, a `&[T]`'s value, as `&Box<[T]>` → `&[T]`; of a sized one, the
            // pointer is loaded)
            // (nor is a Box that is the type wanted passed through, an `&Rc<Box<S>>` where a `&Box<S>` is)
            let (mut r, mut inner) = (r, inner);
            while let Ty::Box(b) = *inner
                && *inner != want && (*b == want || matches!(*b, Ty::Struct(_) | Ty::Box(_)) && !b.is_unsized())
            {
                if !b.is_unsized() {
                    r = self.load_pointer_word(r, 0);
                }
                inner = b;
            }
            let matched = if *inner == want {
                Some(r)
            } else if let Ty::Struct(s2) = *inner && matches!(want, Ty::Str | Ty::Slice(_)) {
                self.deref_to_slice(r, s2, m).and_then(|(fat, ty)| {
                    matches!(ty, Ty::Ref(_, i) if *i == want).then_some(fat)
                })
            } else {
                None
            };
            if let Some(value) = matched {
                if let Some((owner, did)) = non_const {
                    if self.prog.const_trait_impl {
                        let sig = &self.prog.sigs[did as usize];
                        let trait_name = sig.impl_trait.as_deref().unwrap_or(if m { "DerefMut" } else { "Deref" });
                        let ty = self.prog.tn(Ty::Struct(owner));
                        return err(span, format!("the trait bound `{ty}: const {trait_name}` is not satisfied (E0277)"));
                    }
                    let context = if self.const_initializer { "constants" } else { "constant functions" };
                    return err(span, format!("cannot perform non-const deref coercion in {context} (E0015)"));
                }
                return Ok(Some(value));
            }
            let Ty::Struct(s2) = *inner else { return Ok(None) };
            if self.prog.std_method(s2, "deref").is_none() {
                return Ok(None);
            }
            cur = r;
            s = s2;
        }
        Ok(None)
    }

    /// Lower a compound assignment, or its explicit trait method with method-call evaluation order.
    pub(crate) fn assign_op(&mut self, e: &Expr, left: &Expr, expected: Option<Ty>, receiver_first: bool) -> R<V> {
        if let Some(m) = self.prog.any_immutable_static.then(|| self.immutable_static(left)).flatten() {
            return err(expr_start(left), m);
        }
        if let Some(m) = self.const_ptr_write(left).filter(|_| self.bk.level >= 1) {
            return err(expr_start(left), m);
        }
        // (`a[0] += 1` of an Rc's / Arc's slice: its value is shared, rustc's E0594)
        // (and `m[&k] += 1` of std's HashMap or BTreeMap, which have no IndexMut, as `m[&k] = v` (E0594))
        if let Expr::Index(b, _, _) = strip_paren(left) {
            if let Some(Ty::Struct(sid)) = self.peek(b).map(|t| self.strip_refs(t)) {
                let map = self.std_struct_name(sid);
                if matches!(map, "HashMap" | "BTreeMap") {
                    return err(expr_start(left), format!("cannot assign to data in an index of `{map}` (E0594)"));
                }
                if self.prog.is_prelude_rc(self.prog.base_of(sid)) {
                    let n = &self.prog.structs[self.prog.base_of(sid) as usize].name;
                    return err(expr_start(left), format!("cannot assign to data in an `{n}` (E0594)"));
                }
            }
        }
        // (an overloaded `+=` is a call of `add_assign(&mut self, ..)`: no access of its own)
        let builtin = !matches!(self.peek(left), Some(Ty::Struct(_) | Ty::Ref(_, Ty::Struct(_))));
        let r = self.binary(e, expected, receiver_first)?;
        if builtin {
            self.bk_acc(left, borrowck::Acc::Modify);
        }
        Ok(r)
    }

    /// Whether e is a call of `Box::from_raw` (whose type the inference may leave unknown inside `unsafe`)
    fn is_box_from_raw(&self, e: &Expr) -> bool {
        matches!(strip_paren(e), Expr::Call(f, _) if matches!(&**f, Expr::Path(_, p) if p.segs.len() >= 2
            && p.segs[p.segs.len() - 2].name == "Box" && p.segs[p.segs.len() - 1].name == "from_raw"))
    }

    pub(crate) fn expr_inner(&mut self, e: &Expr, expected: Option<Ty>) -> R<V> {
        // Without an expected type, use the type that type inference chose from later uses
        // (the syn version re-looked up pos_key under in_fmt_args; our own syntax tree has no pos_key, so it is skipped)
        let expected = match expected {
            Some(t) => Some(t),
            None if matches!(e, Expr::Lit(_, _) | Expr::Struct(..) | Expr::Call(..)) => self.peek(e),
            None if matches!(e, Expr::Path(..)) => self.lets.get(&(e as *const Expr as usize)).copied(),
            None => None,
        };
        match e {
            Expr::Call(..) | Expr::MethodCall(..) | Expr::Struct(..) if self.ret_call == Some(e as *const Expr as usize) => {
                self.ret_call = None;
                self.dst_hint = self.sret;
                let r = match e {
                    Expr::Call(..) => self.call(e, expected),
                    Expr::MethodCall(..) => self.method_call(e, expected),
                    _ => self.struct_lit(e, expected),
                };
                self.dst_hint = None;
                r
            }
            // Calls can recurse through long chains of nested constructors. Leave
            // the larger expression lowering frame off those recursive calls.
            Expr::Call(..) => self.call(e, expected),
            _ => self.expr_noncall(e, expected),
        }
    }

    #[inline(never)]
    fn expr_noncall(&mut self, e: &Expr, expected: Option<Ty>) -> R<V> {
        match e {
            // (`&s[r.clone()]` / `s[r]` with a range value: the index of its written range, #304)
            Expr::Index(..) | Expr::Ref(..) if crate::ast_infer::RANGE_VALUES.load(std::sync::atomic::Ordering::Relaxed) && self.range_value_index(e).is_some() => {
                let Some(ne) = self.range_value_index(e) else { unreachable!() };
                let ne: &Expr = self.keep_expr(ne);
                if let Some(t) = self.lets.get(&(e as *const Expr as usize)).copied() {
                    self.lets.insert(ne as *const Expr as usize, t);
                }
                self.expr(ne, expected)
            }
            // (`&5` where a `&dyn Bar` is expected: the literal's type that type inference chose by the object's bound,
            // `u8` of the one `impl Bar for u8`, not the object)
            Expr::Lit(l, _) if matches!(expected, Some(Ty::Dyn(_))) => {
                let expected = self.peek(e);
                self.lit(l, expected)
            }
            Expr::Lit(l, at) if self.user_code && at.line != 0 && let Some(sites) = self.inl.editable.get() => {
                let pos = self.origin.scope_pos(*at);
                let op = self.b.m.ops.len();
                let result = self.lit(l, expected)?;
                if let Some(&value) = sites.get(&pos) {
                    let at = if let Some(v) = result.0
                        && result.1.is_int() && result.1.bits() <= 64
                        && l.parse::<u32>().ok() == Some(value)
                        && let [crate::ir::Op::Iconst(_, x)] = &self.b.m.ops[op..]
                        && *x == value as i64
                    {
                        self.b.editable_operand(v);
                        op
                    } else {
                        usize::MAX
                    };
                    self.b.m.literals.push((at, pos.0, pos.1));
                }
                Ok(result)
            }
            Expr::Lit(l, _) => self.lit(l, expected),
            Expr::Paren(p) => {
                // (what the parenthesized expression is lowered as: `let o = (Some(v));`, `let b = (a);`)
                self.bk.hint_next = std::mem::take(&mut self.bk.exp_hint);
                self.bk.move_mut_next = self.bk.exp_none;
                self.bk.move_mut_hint = self.bk.exp_none;
                self.expr(p, expected)
            }
            // (a block of a `format_args!(..)` tail alone: before the 2024 edition the tail's temporaries live to the
            // end of the enclosing statement, so the macro is read in place and its buffer lives as long (mime_guess's
            // `({ format_args!("{}({:?})", .., $s) })` as a `write!` argument; the text freed at the block's end
            // before). The 2024 edition drops them at the block's end (E0716)
            Expr::Block(None, false, b) if self.edition() < 2024 && matches!(&b.stmts[..], [Stmt::Expr(x, false)]
                if matches!(strip_paren(x), Expr::Macro(p, ..) if p.segs.last().is_some_and(|s| s.name == "format_args"))) =>
            {
                let [Stmt::Expr(x, false)] = &b.stmts[..] else { unreachable!() };
                self.expr(x, expected)
            }
            Expr::Block(label, uns, b) => {
                self.unsafe_ok += *uns as u32;
                // (an unannotated `let`'s initializer: so is the block's tail, `let o = { Some(v) };` moves v)
                self.bk.block_hint = self.bk_take_hint();
                let r = match label {
                    Some(l) => self.labeled_block(label_name(l), b, expected),
                    None => self.block(b, expected),
                };
                self.bk.block_hint = None;
                self.bk.block_hint_lbl = None;
                self.unsafe_ok -= *uns as u32;
                self.bk_use_block_value(b, e);
                r
            }
            // (`[a, a]` after `let a = foo;` (foo generic): the fn foo)
            Expr::Path(None, p) if !self.fn_aliases.is_empty() && ident_of(p).is_some_and(|n| self.fn_aliases.iter().any(|a| a.0 == n)) => {
                let n = ident_of(p).unwrap();
                let target = self.fn_aliases.iter().rev().find(|a| a.0 == n).unwrap().1;
                self.expr(target, expected)
            }
            // Merge the written arguments of a unit constructor with the
            // expected instance. Either side can have holes.
            Expr::Path(None, p) if let Some(Ty::Struct(want)) = expected
                && p.segs.last().is_some_and(|s| s.args.iter().any(|a| matches!(a, GArg::Ty(crate::parse::Ty::Infer))))
                && let (path, Some(args)) = self.turbofish_split(p)
                && let Some(sid) = self.prog.struct_by_p(&path, self.self_sid)
                && self.prog.base_of(want) == self.prog.base_of(sid)
                && self.prog.structs[sid as usize].fields.is_empty() && !self.prog.structs[sid as usize].is_enum =>
            {
                let supplied = self.turbofish_targs(sid, args)?;
                let target = &self.prog.structs[want as usize].args;
                let args = supplied.into_iter().enumerate().map(|(i, t)| t.or_else(|| target.get(i).copied())
                    .filter(|&t| !has_hole(self.prog, t))).collect::<Option<Vec<_>>>()
                    .ok_or_else(|| self.at(p.pos, "type annotations needed for the constructor (E0282)".into()))?;
                let ty = Ty::Struct(self.prog.instantiate(self.prog.base_of(sid), args)?);
                Ok((Some(self.temp(ty)), ty))
            }
            // An unqualified const parameter is a local value, before a variant of the same name.
            Expr::Path(..) if self.const_generic(e).is_some() => {
                let n = self.const_generic(e).unwrap();
                // (`const B: bool` / `const N: u8`: the parameter's declared type; a usize one takes an expected integer
                // type)
                let t = match (self.const_generic_ty(e), expected) {
                    (Some(t), _) => t,
                    (None, Some(t)) if t.is_int() => t,
                    _ => Ty::Usize,
                };
                Ok((Some(self.int_const(t, n as i128)), t))
            }
            Expr::Path(_, p) if self.is_variant_path(p) || p.segs.len() >= 2 => {
                let Some((sid, vi)) = self.prog.variant_by_p(&PPath::of(p), self.self_sid) else {
                    return self.path_value(e, expected);
                };
                if self.prog.structs[sid as usize].variants[vi].kind != crate::types::VariantKind::Unit {
                    return err(SP, "this variant has fields: use `E::V(..)` or `E::V { .. }`");
                }
                self.variant_targs_allowed(p, "unit variant")?;
                // `None::<u32>`: a variant with written type arguments (before an expected type of another shape,
                // `&None::<()>` given as `&dyn Debug`, regex-automata's `map.entry(&key, &None::<()>)`)
                let same_enum = matches!(expected, Some(Ty::Struct(e)) if self.prog.base_of(e) == self.prog.base_of(sid));
                // (and against the expected instance: `let x: Option<u16> = None::<u8>;` is E0308. Not Cow's, whose
                // instances of an unsized type are its own, variant_value)
                if same_enum && self.prog.struct_index.get("Cow") != Some(&self.prog.base_of(sid))
                    && let Some(args) = p.segs.iter().rev().find_map(|s| if s.args.is_empty() { None } else { Some(&s.args) }) {
                    let ts: Vec<Option<Ty>> = args
                        .iter()
                        .filter_map(|a| match a {
                            GArg::Ty(crate::parse::Ty::Infer) => Some(None),
                            GArg::Ty(t) => Some(self.parse_ty(t).ok().filter(|&t| !has_hole(self.prog, t))),
                            _ => None,
                        })
                        .collect();
                    self.turbofish_vs_expected(sid, &ts, expected)?;
                }
                let expected = expected.filter(|_| same_enum).or_else(|| {
                    let args = p.segs.iter().rev().find_map(|s| if s.args.is_empty() { None } else { Some(&s.args) })?;
                    let mut ts = vec![];
                    for a in args {
                        if let GArg::Ty(t) = a {
                            ts.push(self.parse_ty(t).ok()?);
                        }
                    }
                    self.prog.instantiate(self.prog.base_of(sid), ts).ok().map(Ty::Struct)
                }).or(expected).or_else(|| {
                    // A let chain clones its branches. Recover the inferred type of a generic
                    // unit variant such as `None` from the expression's stable hash.
                    if self.prog.structs[sid as usize].generics.is_empty() || self.texts.types.is_empty() {
                        return None;
                    }
                    let ty = self.texts.types.get(&crate::ast_infer::expr_hash(e)).copied().flatten()?;
                    matches!(ty, Ty::Struct(inferred) if self.prog.base_of(inferred) == self.prog.base_of(sid)).then_some(ty)
                });
                self.rg_written_on(p);
                let r = self.variant_value(sid, vi, &[], expected);
                self.rg_took_call(e);
                self.rg_written_ctor(e, p);
                r
            }
            Expr::Match(..) => self.match_(e, expected),
            Expr::Path(None, p) if self.local_with_arguments(p).is_err() => self.path_value(e, expected),
            // A const embeds the expression itself
            Expr::Path(..) if self.const_of(e).is_some() => {
                let ci = self.const_of(e).unwrap();
                // (`<&S>::C`: of consts of one name in more impls, the one of the impl it names)
                let ci = self.pick_const_expr(e, ci, expected);
                self.const_value(e, ci, expected)
            }
            Expr::Path(..) if self.fn_item(e).is_some() => {
                let id = self.fn_item(e).unwrap();
                self.fn_value(e, id, expected)
            }
            Expr::Path(Some(owner), p)
                if matches!(&**owner, crate::parse::Ty::Path(Some(_), _))
                    || p.segs.len() == 1 && (matches!(expected, Some(Ty::Fn(_))) || self.callee(e).is_some_and(|(_, sig)| sig.has_body || sig.is_extern)) =>
            {
                self.path_value(e, expected)
            }
            Expr::Path(..) | Expr::Field(..) => {
                // (a field that needs drop moved out of a box the expression makes, `Box::from_raw(p)._object` (anyhow's
                // object_reallocate_boxed): read from a local holding the box, whose drop then leaves the moved field
                // out; the temporary's drop would drop it too)
                if let Expr::Field(b, f, sp) = e
                    && matches!(strip_paren(b), Expr::Call(..) | Expr::MethodCall(..) | Expr::Block(..))
                    && matches!(self.peek(b), Some(Ty::Box(_)) | None)
                    && self.peek(e).is_some_and(|t| self.needs_drop(t))
                    && (self.peek(b).is_some() || self.is_box_from_raw(b))
                {
                    let tmp = "__zust_field_box";
                    let stmts = vec![
                        Stmt::Let(Pat::Ident(false, false, tmp.to_string(), None), None, Some((**b).clone()), None, Default::default()),
                        Stmt::Expr(Expr::Field(Box::new(path_expr(tmp)), f.clone(), *sp), false),
                    ];
                    let ne: &Expr = self.keep_expr(Expr::Block(None, false, Block { stmts, spos: Default::default() }));
                    return self.expr(ne, expected);
                }
                // (reading a union field needs `unsafe`, E0133; writing one does not)
                if let Expr::Field(b, _, sp) = e {
                    if self.unsafe_ok == 0 && sp.start.line != 0 {
                        if let Some(Ty::Struct(sid)) = self.peek(b).map(|t| self.strip_refs(t)) {
                            if self.prog.unions.contains(&self.prog.structs[self.prog.base_of(sid) as usize].name) && self.pending_unsafe.is_none() {
                                self.pending_unsafe = Some(self.at(sp.start, "access to union field is unsafe and requires unsafe block (E0133)".into()));
                            }
                        }
                    }
                }
                // (`&mut T` read where no reference type is expected is moved, not reborrowed: `{src}` / `let b = a;`)
                let exp_none = self.bk.exp_none;
                let temps = self.temps.len();
                let p = self.place(e)?;
                // Reading a field by value cannot carry a borrow of the
                // temporary owner when the field holds no references.
                if self.temps.len() > temps && matches!(e, Expr::Field(..))
                    && !self.needs_drop(p.ty()) && !borrowck::has_refs(self.prog, p.ty(), 0)
                    && let Place::Mem(base, _, _) = p
                    && let Some(owner) = self.temps[temps..].iter_mut().find(|o| o.loc == Loc::Ptr(base))
                {
                    owner.extendable = false;
                }
                // (a field of an unsized type read as a value (`let t = r.tail;` with r: `&S<[u8]>`): its size is not
                // known, as for `*slice`; a borrow of it (`&r.tail`) is a place, not here)
                if p.ty().is_unsized() {
                    return err(expr_start(e), format!("the size for values of type `{}` cannot be known at compilation time (E0277)", self.prog.tn(p.ty())));
                }
                let r = self.read(p);
                if self.bk_on() && (!self.bk_ty(r.1).0 || exp_none && matches!(r.1, Ty::Ref(true, _))) {
                    if !self.bk_ty(r.1).0 {
                        self.drop_move_check(e)?;
                    }
                    self.bk_acc(e, borrowck::Acc::Move);
                } else if self.bk_on() && !self.prog.static_copy.is_empty() {
                    self.bk_copy(e, r.1);
                }
                // Reading a value that needs drop as a value moves it
                if self.needs_drop(r.1) {
                    let mut root = e;
                    while let Expr::Field(b, _, _) = strip_paren(root) {
                        root = b;
                    }
                    if let Expr::Path(_, rp) = strip_paren(root) {
                        if let Some(id) = ident_of(rp) {
                            // (the capture's binding, the first of its name: not a later `let` that shadows it, `let f =
                            // f.take().unwrap(); c.with(f)` of tokio's with_scheduler)
                            let shadowed = || self.lookup(id).map(|b| b.0) != self.first_binding(id);
                            if let Some(c) = self.caps.iter().find(|c| c.0 == id).filter(|_| !shadowed()) {
                                // Taking out of a capture held by value (FnOnce): save it and make the environment's side "empty" (0)
                                // (the environment is still dropped, but a 0 Vec / String / Box frees nothing). Also a field of it
                                // (`let t = s.1;`, the 2021 edition's capture of `s.1` by value): that field is emptied, and dropping the
                                // rest of the capture frees nothing of it
                                if let (false, Expr::Path(..) | Expr::Field(..), Place::Mem(a, o, t), Some(v)) = (c.2, strip_paren(e), p, r.0) {
                                    if self.zeroable(t) {
                                        let v = if t.is_agg() {
                                            let tmp = self.temp(t);
                                            self.copy(tmp, v, t);
                                            tmp
                                        } else {
                                            v
                                        };
                                        let dst = self.addr_plus(a, o);
                                        self.zero(dst, t);
                                        return Ok((Some(v), t));
                                    }
                                }
                                // (one that zeros cannot empty, a type with a Drop impl of its own (`.map(|a| (stream, a))`
                                // of a socket, mio's accept): in the body that owns its environment it is a local with
                                // its drop flag, moved as any local is. The entry that borrows the environment is not
                                // the one a call that takes such a closure runs (the by-value call's and a `dyn
                                // FnOnce`'s are the owning one): it stops there, as its caller would drop the value
                                // a second time)
                                if c.2 {
                                    return err(SP, "moving a captured value out of a closure is not supported");
                                }
                                if !self.once_env {
                                    self.b.ins().trap(TrapCode::unwrap_user(1));
                                    let _ = self.dead();
                                }
                            }
                        }
                    }
                    // A field moved out of a temporary leaves the other fields owned until their normal drop scope.
                    if let (Expr::Field(..), Place::Mem(a, o, t), Some(v)) = (strip_paren(e), p, r.0) {
                        if self.split_temp_field(e, p) {
                            let v = if t.is_agg() {
                                let tmp = self.temp(t);
                                self.copy(tmp, v, t);
                                tmp
                            } else {
                                v
                            };
                            return Ok((Some(v), t));
                        }
                        if self.zeroable(t) {
                            // Moving only a field: save the value and make the original "empty" (0).
                            // The owner is still dropped (a 0 Box frees nothing, a 0 Option is None)
                            let v = if t.is_agg() {
                                let tmp = self.temp(t);
                                self.copy(tmp, v, t);
                                tmp
                            } else {
                                v
                            };
                            let dst = self.addr_plus(a, o);
                            self.zero(dst, t);
                            return Ok((Some(v), t));
                        }
                    }
                    self.mark_moved(e);
                }
                Ok(r)
            }
            Expr::Unary(op, x, _) if op == "*" => {
                // (a reference copied out of what a call's result points into (`*names.first().unwrap()` with
                // `names: Vec<&str>`): it does not hold the borrow of names that reached it (bk_copy_out))
                let copy_out = self.bk_on() && !is_place_expr(x) && matches!(self.peek(x), Some(Ty::Ref(_, i)) if self.bk_ty(*i) == (true, true));
                // (`*r` of a local `r: &U`: the U copied out holds what r's referent holds, not the loan r is
                // (bk_copy_out_of): `let r = &a; t = *r;` holds what a holds)
                let local_copy = match (copy_out || !self.bk_on() || self.bk.level < 2, strip_paren(x)) {
                    (false, Expr::Path(None, p)) => match ident_of(p).and_then(|n| self.bk_local_of(n)).map(|l| (l, self.bk.locals[l as usize].ty)) {
                        Some((l, Ty::Ref(_, u))) if self.bk_ty(*u) == (true, true) => Some((l, *u)),
                        _ => None,
                    },
                    _ => None,
                };
                if copy_out || local_copy.is_some() {
                    self.bk_frame();
                }
                let p = self.place(e);
                if copy_out {
                    let srcs = self.bk.frames.pop().unwrap_or_default();
                    if let Some(Ty::Ref(_, u)) = self.peek(x) {
                        self.bk_copy_out(&srcs, *u);
                    }
                }
                if let Some((l, u)) = local_copy {
                    let srcs = self.bk.frames.pop().unwrap_or_default();
                    let c = srcs.contains(&borrowck::Src::Local(l)).then(|| self.bk_copy_out_of(l, u));
                    for s in srcs {
                        match (s, c) {
                            (borrowck::Src::Local(x), Some(c)) if x == l => self.bk.src(borrowck::Src::Local(c)),
                            _ => self.bk.src(s),
                        }
                    }
                }
                let p = p?;
                // (`*slice` as a value: its size is not known; only a place (a pattern, `&*s`) can be one)
                if p.ty().is_unsized() {
                    return err(expr_start(e), format!("the size for values of type `{}` cannot be known at compilation time (E0277)", self.prog.tn(p.ty())));
                }
                if self.prog.const_array_pointer_element(x).is_some() && !self.prog.implements(p.ty(), "Copy") {
                    return err(expr_start(e), "cannot move out of a raw pointer (E0507)");
                }
                // (a `&mut` a `let` with no type written is initialized from (`let y = unsafe { *p };`): moved, not
                // reborrowed)
                let allocator_box = self.alloc_box_payload(e).is_some();
                let mut_moved = self.bk.plain_init == e as *const Expr as usize && self.bk.level >= 2 && matches!(p.ty(), Ty::Ref(true, _));
                if self.bk_on() && (!self.bk_ty(p.ty()).0 || mut_moved) {
                    // (`*x` with x a raw pointer: what it points to is not owned, E0507; also with x a reference that
                    // is no place (`*&x`, `*v.first().unwrap()`))
                    if self.bk.level >= 1 && (matches!(self.peek(x), Some(Ty::Ptr(..))) || !is_place_expr(x)) {
                        self.drop_move_check(e)?;
                    }
                    // (`*rc` with rc an Rc / a Deref type of the program's: its deref gives a reference, which cannot
                    // be moved out of (Box is the one type whose `*` moves))
                    if let Some(Ty::Struct(sid)) = self.peek(x).map(|t| self.strip_refs(t)) {
                        if self.user_deref_sid(x, sid).is_some() && self.bk.level >= 1 && !allocator_box {
                            let n = self.prog.structs[self.prog.base_of(sid) as usize].name.clone();
                            let what = if matches!(n.as_str(), "Rc" | "Arc") { format!("an `{n}`") } else { format!("dereference of `{}`", self.prog.tn(Ty::Struct(sid))) };
                            return err(expr_start(e), format!("cannot move out of {what} (E0507)"));
                        }
                    }
                    self.bk_acc(if allocator_box { x } else { e }, borrowck::Acc::Move);
                }
                // `*b` (b: Box<T>, T needs drop): moves the contents. b is not dropped
                let boxed = matches!(self.peek(x), Some(Ty::Box(_))) || allocator_box;
                if boxed && self.needs_drop(p.ty()) {
                    self.mark_moved(e);
                }
                Ok(self.read(p))
            }
            // (of a future the program implements or gets: polled where it stands, `__exr_await(fut)`)
            Expr::Unary(op, future, _) if op == "await" && self.peek(future).is_some_and(|t| self.prog.future_output(t).is_some()) => {
                let by_mut_ref = matches!(self.peek(future), Some(Ty::Ref(true, _)));
                let f = if by_mut_ref { "__exr_await_mut" } else { "__exr_await" };
                let call = self.keep_expr(Expr::Call(Box::new(path_expr(f)), vec![(**future).clone()]));
                if self.bk_on() {
                    self.bk.awaited.insert(e as *const Expr as usize, call);
                }
                let from = self.bk_mark();
                let value = self.expr(call, expected)?;
                self.bk_await_pinned_tuple(future, value.1, from);
                if by_mut_ref && let Some((place, _)) = self.bk_place(future) {
                    // Polling the referent uses a borrow internally; the await operand still moves its reference.
                    self.bk_acc_place(place, borrowck::Acc::Move, err_pos(future));
                }
                Ok(value)
            }
            Expr::Unary(op, future, span) if op == "await" => {
                let want = match (self.peek(future), expected) {
                    (Some(Ty::Struct(sid)), Some(output)) if self.prog.is_std_ready(sid) => {
                        self.prog.instantiate(self.prog.base_of(sid), vec![output]).ok().map(Ty::Struct)
                    }
                    (None, _) => self.texts.future_operand_hints.as_deref()
                        .and_then(|hints| hints.get(&(future.as_ref() as *const Expr as usize)).copied())
                        .or(expected),
                    _ => expected,
                };
                let from = self.bk_mark();
                let (value, ty) = self.expr(future, want)?;
                if let (Some(value), Ty::Struct(sid)) = (value, ty) {
                    if self.prog.is_std_ready(sid) {
                        let method = self.prog.method(sid, "into_inner").ok_or_else(|| "Ready::into_inner was not selected".to_string())?;
                        return self.call_fn_vals(method, &[(value, ty)], span.at);
                    }
                }
                // (a future whose type inference left open (`timeout(self.reserve()).await` in a generic body, its
                // `Timeout<F::IntoFuture>` solved only here): polled where it stands, as the arm above does)
                if let Some(value) = value
                    && self.prog.future_output(ty).is_some()
                {
                    return match ty {
                        Ty::Ref(true, inner) => {
                            let result = self.call_named("__exr_await_mut", vec![*inner], &[(value, ty)], span.at)?;
                            if let Some((place, _)) = self.bk_place(future) {
                                self.bk_acc_place(place, borrowck::Acc::Move, err_pos(future));
                            }
                            Ok(result)
                        }
                        _ => {
                            let result = self.call_named("__exr_await", vec![ty], &[(value, ty)], span.at)?;
                            self.bk_await_pinned_tuple(future, result.1, from);
                            Ok(result)
                        }
                    };
                }
                if let Some(value) = value
                    && self.prog.index.contains_key("__exr_await_into")
                    && self.prog.assoc_of_trait(ty, "IntoFuture", "IntoFuture").is_some_and(|future| future != ty)
                {
                    return self.call_named("__exr_await_into", vec![ty], &[(value, ty)], span.at);
                }
                if self.user_code && ty != Ty::Never && !self.prog.has_param(ty)
                    && !self.prog.names_placeholder(ty, 0)
                    && !self.prog.implements(ty, "Future") && !self.prog.implements(ty, "IntoFuture")
                {
                    return Err(self.at(span.at, format!("`{}` is not a future (E0277)", self.prog.tn(ty))));
                }
                Ok((value, ty))
            }
            Expr::Unary(..) => self.unary(e, expected),
            // (`&*s` / `&**r` with s: String or Vec<T> (through Deref): `s.as_str()` / `&s[..]`)
            // (also `&**s` with s: `Rc<String>`, whose `*s` has no type of its own recorded: the Rc's content)
            Expr::Ref(m, x)
                if matches!(strip_paren(x), Expr::Unary(op, _, _) if op == "*")
                    && matches!(strip_paren(x), Expr::Unary(_, y, _) if matches!(self.peek_through_deref(y), Some(Ty::Struct(sid))
                        if matches!(self.prog.structs[self.prog.base_of(sid) as usize].name.as_str(), "String" | "Vec"))) =>
            {
                let Expr::Unary(_, y, _) = strip_paren(x) else { unreachable!() };
                let Some(Ty::Struct(sid)) = self.peek_through_deref(y) else { unreachable!() };
                let yb = Expr::Paren(Box::new((**y).clone()));
                let ne = if self.prog.structs[self.prog.base_of(sid) as usize].name == "String" {
                    self.string_text(yb, *m)
                } else {
                    Expr::Ref(*m, Box::new(Expr::Index(Box::new(yb), Box::new(Expr::Range(None, None, false)), crate::parse::Span::default())))
                };
                let ne: &Expr = self.keep_expr(ne);
                let result = self.expr(ne, expected)?;
                // The return check walks the original &*place. Preserve the
                // loan created by the lowered as_str() or range borrow there.
                if self.bk_on() {
                    let mut sources = Vec::new();
                    self.bk_direct_pub(ne, &mut sources);
                    if let Some(loan) = sources.into_iter().find_map(|src| match src {
                        borrowck::Src::Loan(loan) => Some(loan),
                        _ => None,
                    }) {
                        self.bk.loan_of.insert(&**x as *const Expr as usize, loan);
                    }
                }
                Ok(result)
            }
            // (deref coercion of a guard: `&g` where a `&T` (or `&[U]` / `&str` of a Vec / String T) is expected, with
            // g a RefCell's Ref / RefMut or a MutexGuard: `&*g`)
            Expr::Ref(m, x) if self.guard_coercion(x, *m, expected).is_some() => {
                // A shared Borrow implementation on Rc or Arc wins before
                // autoderef can reach the RefCell method returning a guard.
                if self.user_code && self.prog.borrow_imported && !self.prog.user_traits.contains("Borrow")
                    && let Expr::MethodCall(recv, method, _, args, span) = strip_paren(x)
                    && method == "borrow" && args.is_empty() && self.borrow_here(Some(span.at))
                    && let Some(ty @ Ty::Struct(sid)) = self.peek(recv)
                    && matches!(self.std_struct_name(sid), "Rc" | "Arc") && self.is_refcell(ty)
                    && let Some(Ty::Ref(_, want)) = expected
                {
                    return err(span.at, format!("the trait bound `{}: Borrow<{}>` is not satisfied (E0277)", self.prog.tn(ty), self.prog.tn(*want)));
                }
                let ne = self.guard_coercion(x, *m, expected).unwrap();
                let ne: &Expr = self.keep_expr(ne);
                self.expr(ne, expected)
            }
            Expr::Ref(..) => self.reference(e, expected),
            // `&raw const p` / `&raw mut p`: the address of the place, as a raw pointer (also of a `static mut`)
            Expr::RawRef(m, x) => {
                // A raw borrow directly cancelling a dereference forms a
                // pointer without accessing its pointee. Evaluate the operand
                // normally: an inner dereference in `&raw const **pp` still reads.
                if let Expr::Unary(op, ptr, _) = strip_paren(x)
                    && op == "*" && matches!(self.peek(ptr), Some(Ty::Ptr(..)))
                {
                    let (v, ty) = self.read_no_move(ptr)?;
                    if let Ty::Ptr(mutable, pointee) = ty {
                        if *m && !mutable {
                            return err(expr_start(x), "cannot borrow as mutable behind a `*const` pointer (E0596)");
                        }
                        return Ok((v, Ty::Ptr(*m, pointee)));
                    }
                    return err(expr_start(ptr), "expected raw pointer");
                }
                let r = self.keep_expr(Expr::Ref(*m, x.clone()));
                // (the place's records on the copy: `(*p.wrapping_offset(i)).references`'s method call)
                if let Expr::Ref(_, copy) = r {
                    self.copy_lets(x, copy);
                }
                self.raw_ref += 1;
                let v = self.reference(r, None);
                self.raw_ref -= 1;
                match v? {
                    (v, Ty::Ref(m, i)) => Ok((v, Ty::Ptr(m, i))),
                    r => Ok(r),
                }
            }
            Expr::Struct(..) => self.struct_lit(e, expected),
            Expr::Binary(op, l, r, _) if self.rg.on => {
                let v = self.binary(e, expected, false);
                if v.is_ok() && matches!(op.as_str(), "==" | "!=" | "<" | "<=" | ">" | ">=") {
                    self.rg_cmp(l, r, e);
                }
                v
            }
            Expr::Binary(..) => self.binary(e, expected, false),
            Expr::AssignOp(_, left, _, _) => self.assign_op(e, left, expected, false),
            Expr::Assign(left, right, asp) => {
                // Unit variants in a destructuring assignment are patterns,
                // not storage locations. A sole variant always matches.
                if let Expr::Path(None, path) = strip_paren(left)
                    && path.segs.len() >= 2
                    && let Some((sid, vi)) = self.prog.variant_by_p(&crate::program::PPath::of(path), self.self_sid)
                    && self.prog.structs[sid as usize].variants.len() == 1
                    && self.prog.structs[sid as usize].variants[vi].kind == crate::types::VariantKind::Unit
                {
                    let (v, ty) = self.expr(right, Some(Ty::Struct(sid)))?;
                    if ty == Ty::Never { return Ok((None, ty)); }
                    self.same(expr_start(right), ty, Ty::Struct(sid))?;
                    if let Some(v) = v { self.own_temp(v, ty); }
                    return Ok((None, Ty::Unit));
                }
                if let Some(m) = self.prog.any_immutable_static.then(|| self.immutable_static(left)).flatten() {
                    return err(expr_start(left), m);
                }
                if let Some(m) = self.const_ptr_write(left).filter(|_| self.bk.level >= 1) {
                    return err(expr_start(left), m);
                }
                // (`map[&k] = v`: a map's index is not a place to assign to (E0594); `insert` or `get_mut`)
                if let Expr::Index(b, _, _) = strip_paren(left) {
                    if let Some(Ty::Struct(sid)) = self.peek(b).map(|t| self.strip_refs(t)) {
                        let n = self.prog.structs[self.prog.base_of(sid) as usize].name.as_str();
                        if matches!(n, "HashMap" | "BTreeMap") {
                            return err(expr_start(left), format!("cannot assign to data in an index of `{n}` (E0594)"));
                        }
                        // (an Rc's / Arc's value is shared: `a[0] = 2` of an `Arc<[u8]>`, rustc's E0594)
                        if self.prog.is_prelude_rc(self.prog.base_of(sid)) {
                            return err(expr_start(left), format!("cannot assign to data in an `{n}` (E0594)"));
                        }
                    }
                }
                // (`*{ x = z; &mut *y } = x`: a place with a block in it runs after the right side, which reads the
                // old x. The value goes to a temporary first, an aggregate copied out of where it is)
                if place_has_block(left) {
                    if let Some(t) = self.peek(left) {
                        let (v, rt) = self.expr_with_fixed_type(right, t)?;
                        if rt == Ty::Never {
                            return Ok((None, Ty::Never));
                        }
                        self.same(SP, rt, t)?;
                        let v = match v {
                            Some(a) if t.is_agg() => {
                                let tmp = self.temp(t);
                                self.copy(tmp, a, t);
                                Some(tmp)
                            }
                            v => v,
                        };
                        let p = self.place(left)?;
                        let refill = if self.needs_drop(t) { self.drop_before_assign(left, p, v) } else { None };
                        self.write(p, v);
                        if let Some(f) = refill {
                            let one = self.b.ins().iconst(types::I8, 1);
                            self.b.ins().stack_store(one, f, 0);
                        }
                        return Ok((None, Ty::Unit));
                    }
                }
                let (blk0, ev0) = (self.b.live_block(), self.bk.evs.len());
                self.bk.place_depth += 1;
                let pm = std::mem::replace(&mut self.bk.place_mut, true);
                let p = self.place(left);
                self.bk.place_mut = pm;
                self.bk.place_depth -= 1;
                let p = match p {
                    // (not a place, `foo() * x = 0` of a missing `;`: rustc types the left side first (E0369 at the
                    // `*` of `true * x`), then E0070 at the `=`)
                    Err(m) if m.ends_with(": expression is not assignable") && asp.at.line > 0 => {
                        // (but not a `*` that starts a line of a statement, `foo()\n*x = 0;`: rustc takes it for a
                        // missing `;` and gives only the E0070)
                        let missing_semi = self.bk.semi_assign == e as *const Expr as usize
                            && matches!(strip_paren(left), Expr::Binary(op, l, r, sp) if op == "*" && is_place_expr(r)
                                && (expr_start(l).line < sp.at.line || sp.at.line < expr_start(r).line));
                        if !missing_semi {
                            self.expr(left, None)?;
                        }
                        return Err(self.at(asp.at, "invalid left-hand side of assignment (E0070)".into()));
                    }
                    p => p?,
                };
                // (the right side is evaluated first: `*{ drop(x); &mut *y } = S { ..*x }`)
                let lhs_evs = if self.b.live_block() == blk0 && blk0.is_some() { self.bk.evs.split_off(ev0) } else { vec![] };
                let t = p.ty();
                self.bk_frame();
                let literal = match (strip_paren(left), strip_paren(right)) {
                    (Expr::Path(None, _), lit @ Expr::Struct(_, _, None)) if self.bk_on() => lit as *const Expr as usize,
                    _ => 0,
                };
                let previous = std::mem::replace(&mut self.bk.lit_fields_for, literal);
                let r = self.expr_with_fixed_type(right, t);
                self.bk.lit_fields_for = previous;
                // (a place of a `&mut` assigned where a reference is: reborrowed, as at a `let` (`x = y;` is `x = &mut
                // *y`; `*y = 1` while x lives is E0506))
                if let (true, Ty::Ref(..)) = (r.is_ok(), t) {
                    self.bk_reborrow_let(right, t);
                }
                let srcs = self.bk_frame_end();
                let cur = self.b.live_block();
                for (b, e) in lhs_evs {
                    self.bk.evs.push((cur.unwrap_or(b), e));
                }
                let (v, rt) = r?;
                if rt == Ty::Never {
                    return Ok((None, Ty::Never));
                }
                // (a value of a type that holds no references carries no loans: `self.i = I::new(buf);`)
                let srcs = if self.bk_on() && !self.bk_ty(t).1 { vec![] } else { srcs };
                self.bk_assign(left, &srcs);
                if literal != 0 && !srcs.is_empty() {
                    self.bk_delayed_lit(left, right);
                }
                if self.const_fn && self.bk_on()
                    && let Expr::Path(None, path) = strip_paren(left)
                    && let Some(name) = ident_of(path)
                {
                    self.bk_const_variant(name, right, self.bk_const_move_source(right));
                }
                self.rg_assign(left, right);
                // (`p = ptr::null_mut()` into a `*const T`: `*mut T` coerces to `*const T`)
                let rt = match (rt, t) {
                    (Ty::Ptr(true, a), Ty::Ptr(false, b)) if a == b => t,
                    _ => rt,
                };
                self.same(SP, rt, t)?;
                // A moved RHS still belongs to the assignment if the old local's destructor panics.
                let incoming = if self.cleanup_head.is_some() && matches!(strip_paren(left), Expr::Path(..)) {
                    v.and_then(|x| self.own_temp(x, t))
                } else { None };
                let refill = if self.needs_drop(t) { self.drop_before_assign(left, p, v) } else { None };
                self.write(p, v);
                if let Some(flag) = incoming {
                    self.clear_flag(flag);
                    self.temps.pop();
                }
                if let Some(f) = refill {
                    let one = self.b.ins().iconst(types::I8, 1);
                    self.b.ins().stack_store(one, f, 0);
                }
                Ok((None, Ty::Unit))
            }
            Expr::If(..) => self.if_(e, expected),
            Expr::While(_, cond, _) if matches!(&**cond, Expr::Let(..)) => self.while_let(e),
            Expr::While(label, cond, wbody) => {
                // A chain has one binding scope through every successful
                // operand and the loop body. Reuse the if-let lowering so
                // the first failed condition exits without evaluating the rest.
                fn chain(e: &Expr) -> bool {
                    match e {
                        Expr::Let(..) => true,
                        Expr::Binary(op, l, r, _) if op == "&&" => chain(l) || chain(r),
                        _ => false,
                    }
                }
                if chain(cond) {
                    use super::p3_ops::{expr_type_keys, copy_types};
                    let at = crate::parse::expr_pos(cond);
                    let branch = Expr::If(cond.clone(), wbody.clone(), Some(Box::new(Expr::Break(None, None, at))));
                    let body = crate::parse::Block { stmts: vec![crate::parse::Stmt::Expr(branch, true)], spos: Default::default() };
                    let lowered = self.keep_expr(Expr::While(label.clone(), Box::new(Expr::Lit("true".into(), at)), body));
                    let Expr::While(_, _, body) = lowered else { unreachable!() };
                    let crate::parse::Stmt::Expr(Expr::If(test, yes, _), _) = &body.stmts[0] else { unreachable!() };
                    let (mut before, mut after) = (Vec::new(), Vec::new());
                    expr_type_keys(cond, &mut before);
                    expr_type_keys(test, &mut after);
                    super::p3_ops::block_type_keys(wbody, &mut before);
                    super::p3_ops::block_type_keys(yes, &mut after);
                    copy_types(&mut self.lets, before, after);
                    return self.expr(lowered, expected);
                }
                self.pending_label = label.as_deref().map(label_name);
                let header = self.b.create_block();
                let body = self.b.create_block();
                let exit = self.b.create_block();
                // -O: index receivers that the condition and body do not change are read before the loop
                let nh = self.hoisted.len();
                if self.prog.opt {
                    self.hoist_index_bases(wbody, None, Some(cond))?;
                }
                self.presplit_loop(Some(cond), wbody);
                self.b.ins().jump(header, &[]);
                self.b.switch_to_block(header);
                let (t0, bk0) = (self.temps.len(), self.bk.stmt_temps.len());
                // (`'a: while break 'a {}`: the label is a target of `break` already in the condition (an unlabeled
                // `break` or a `continue` there is not))
                let label = self.pending_label.take();
                if label.is_some() {
                    self.loops.push(Loop { cont: header, brk: exit, breaks: 0, label: label.clone(), val: None, is_block: true, depth: self.scopes.len(), temps: t0, borrow_temps: bk0, no_value: Some("while"), exp: None });
                }
                let (c, ct) = self.expr(cond, Some(Ty::Bool))?;
                if label.is_some() {
                    self.loops.pop();
                }
                self.same(SP, ct, Ty::Bool)?;
                // (the condition's temporaries are dropped before the body: `while borrow().ok() { .. }`)
                if c.is_some() {
                    self.drop_temps(t0);
                    self.bk_temps_end(bk0);
                }
                match c {
                    Some(c) => {
                        self.b.ins().brif(c, body, &[], exit, &[]);
                    }
                    None => {
                        self.b.ins().trap(TrapCode::unwrap_user(1));
                    }
                }
                self.b.switch_to_block(body);
                self.loops.push(Loop {
                    cont: header,
                    brk: exit,
                    breaks: 0,
                    label,
                    val: None,
                    is_block: false,
                    depth: self.scopes.len(),
                    temps: t0,
                    borrow_temps: bk0,
                    no_value: Some("while"),
                    exp: None,
                });
                let bk_t0 = self.bk.stmt_temps.len();
                let (_, bt) = self.block(wbody, Some(Ty::Unit))?;
                self.loops.pop();
                if bt != Ty::Never {
                    // (a body with a value: at its tail, as rustc points)
                    self.same(block_end_pos(wbody), bt, Ty::Unit)?;
                    self.drop_for_exit(usize::MAX, t0);
                    self.bk_iteration_end(bk_t0);
                    self.b.ins().jump(header, &[]);
                } else {
                    self.b.ins().trap(TrapCode::unwrap_user(1));
                }
                self.b.switch_to_block(exit);
                self.drop_temps(t0);
                self.hoisted.truncate(nh);
                Ok((None, Ty::Unit))
            }
            Expr::Loop(label, lbody) => {
                let taken = self.bk_take_hint();
                let hint = match expected {
                    Some(t @ Ty::Ref(_, Ty::Slice(_))) if !self.prog.has_param(t) => Some(Some(t)),
                    _ => taken,
                };
                self.pending_label = label.as_deref().map(label_name);
                let body = self.b.create_block();
                let exit = self.b.create_block();
                self.presplit_loop(None, lbody);
                self.b.ins().jump(body, &[]);
                self.b.switch_to_block(body);
                self.loops.push(Loop {
                    cont: body,
                    brk: exit,
                    breaks: 0,
                    label: self.pending_label.take(),
                    val: None,
                    is_block: false,
                    depth: self.scopes.len(),
                    temps: self.temps.len(),
                    borrow_temps: self.bk.stmt_temps.len(),
                    no_value: None,
                    // (not an unannotated `let`'s initializer, whose expected type is only what inference found (the
                    // hint taken): its breaks decide it, `let t = loop { .. break [String::from("Hello")]; .. }` that
                    // `assert_eq!(t, [""])` compares (for-loop-while/loop-break-value.rs))
                    exp: expected.filter(|&t| taken.is_none() && !matches!(t, Ty::Unit | Ty::Never) && !self.prog.has_param(t)),
                });
                if let Some(a) = hint {
                    self.loop_hints.push((exit, a));
                }
                let bk_t0 = self.bk.stmt_temps.len();
                let (_, bt) = self.block(lbody, Some(Ty::Unit))?;
                let lp = self.loops.pop().unwrap();
                if hint.is_some() {
                    self.loop_hints.retain(|(b, _)| *b != exit);
                }
                if bt != Ty::Never {
                    // (a body with a value: at its tail, as rustc points)
                    self.same(block_end_pos(lbody), bt, Ty::Unit)?;
                    self.drop_for_exit(usize::MAX, lp.temps);
                    self.bk_iteration_end(bk_t0);
                    self.b.ins().jump(body, &[]);
                } else {
                    self.b.ins().trap(TrapCode::unwrap_user(1));
                }
                self.b.switch_to_block(exit);
                self.bk_use_breaks(exit, lbody as *const crate::parse::Block as usize, borrowck::pos(e));
                if lp.breaks == 0 {
                    // A loop without break returns no value (its type is !)
                    return Ok((None, Ty::Never));
                }
                // The value of `break v` is exit's argument
                if let Some(t) = lp.val {
                    let v = self.b.block_params(exit).first().copied();
                    return Ok((v, t));
                }
                Ok((None, Ty::Unit))
            }
            Expr::Break(label, value, pos) => {
                let label = label.as_deref().map(label_name);
                // (the error at the keyword or label itself, also when a value follows on another line)
                let Some(li) = self.loop_index(label.as_deref(), true) else {
                    return Err(self.at(*pos, "`break` outside of a loop (or unknown label)".to_string()));
                };
                // (E0571: `break 'a 1` out of a `while` / `for` loop, or a while's condition)
                if let (Some(_), Some(kind)) = (value, self.loops[li].no_value) {
                    return Err(self.at(*pos, format!("`break` with value from a `{kind}` loop (E0571)")));
                }
                // (`break;` out of a `loop` or a labeled block: its value is `()`, which a `break 3` after it must be too, as
                // one before it must have been (E0308))
                if value.is_none() && self.loops[li].no_value.is_none() {
                    match self.loops[li].val {
                        Some(w) if w != Ty::Unit && w != Ty::Never => {
                            return Err(self.at(*pos, format!("mismatched types: expected `{}`, found `()`", self.prog.tn(w))));
                        }
                        Some(_) => {}
                        None => self.loops[li].val = Some(Ty::Unit),
                    }
                }
                // `break v`: evaluate the value, then leave (its type is the first break's)
                let mut args = vec![];
                if let Some(e) = value {
                    let want = self.loops[li].val;
                    // (Cx::loop_hints: until a value gives the type; one that diverges gives none, `break 'a panic!()`)
                    let brk = self.loops[li].brk;
                    let h = self.loop_hints.iter().rfind(|(b, _)| *b == brk).map(|x| x.1);
                    // (a `break`'s value is no extending expression: a temporary its `&` borrows is dropped at the
                    // `break`, `let o = loop { break &String::new(); };` used after is E0716)
                    let (st0, dr0) = (self.bk.stmt_temps.len(), self.bk.direct.len());
                    if self.bk_on() {
                        match strip_paren(e) {
                            x @ (Expr::Call(..) | Expr::MethodCall(..) | Expr::Tuple(..) | Expr::Array(..) | Expr::Struct(..)) => {
                                borrowck::direct_temps(self.prog, x, &mut self.bk.direct)
                            }
                            _ => borrowck::direct_ref(self.prog, e, &mut self.bk.direct),
                        }
                    }
                    self.bk_give_hint(&h);
                    // Coerce the first array reference before recording the
                    // type and ABI of the loop exit's block parameter.
                    let slice = h.flatten().filter(|t| matches!(t, Ty::Ref(_, Ty::Slice(_))));
                    let saved = self.break_if;
                    if let conditional @ Expr::If(..) = strip_paren(e) {
                        self.break_if = (conditional as *const Expr as usize, li);
                    }
                    let r = self.expr(e, want.or(slice).or(self.loops[li].exp));
                    self.break_if = saved;
                    self.bk.direct.truncate(dr0);
                    let (v, t) = r?;
                    if t == Ty::Never {
                        return Ok((None, Ty::Never));
                    }
                    // (what it borrows is held until the value is stored, after the locals of the scopes left are
                    // gone: `let o = loop { let s = ..; break &s; };` is E0597)
                    let depth = self.loops[li].depth;
                    self.bk_break_value(brk, depth, e, t);
                    if self.bk_on() && self.bk.stmt_temps.len() > st0 {
                        let sp = err_pos(e);
                        for id in self.bk.stmt_temps[st0..].to_vec() {
                            self.bk_ev(borrowck::Ev::Dead(id, sp));
                        }
                    }
                    if h.is_some() && !borrowck::gives_no_type(e, t) {
                        if let Some(i) = self.loop_hints.iter().rposition(|(b, _)| *b == brk) {
                            self.loop_hints.remove(i);
                        }
                    }
                    // Lowering the value can itself have added the
                    // parameter for a nested break to this same block.
                    match self.loops[li].val {
                        Some(w) => self.same(SP, t, w)?,
                        None => {
                            let brk = self.loops[li].brk;
                            let ct = if t.is_agg() || t.is_fat() { PTR } else { clif_ty(t).unwrap_or(types::I8) };
                            if t != Ty::Unit {
                                self.b.append_block_param(brk, ct);
                            }
                            self.loops[li].val = Some(t);
                        }
                    }
                    if let Some(v) = v {
                        args.push(v);
                    }
                }
                let lp = &mut self.loops[li];
                lp.breaks += 1;
                let (t, d, tt, bt) = (lp.brk, lp.depth, lp.temps, lp.borrow_temps);
                self.drop_for_exit(d, tt);
                self.bk_dead_exit(d, bt, *pos);
                let args: Vec<Value> = args;
                self.b.ins().jump(t, &args);
                Ok(self.dead())
            }
            Expr::Continue(label, pos) => {
                let label = label.as_deref().map(label_name);
                let Some(li) = self.loop_index(label.as_deref(), false) else {
                    return Err(self.at(*pos, "`continue` outside of a loop (or unknown label)".to_string()));
                };
                let lp = &self.loops[li];
                let (t, d, tt, bt) = (lp.cont, lp.depth, lp.temps, lp.borrow_temps);
                self.drop_for_exit(d, tt);
                self.bk_dead_exit(d, bt, *pos);
                self.b.ins().jump(t, &[]);
                Ok(self.dead())
            }
            Expr::Return(value, pos) => {
                let ret = self.ret;
                let v = match value {
                    Some(e) => {
                        self.mark_ret_call(e);
                        self.bk_ret_leaves(e);
                        self.bk_frame();
                        let r = self.expr(e, Some(ret));
                        let srcs = self.bk_frame_end();
                        let (v, t) = r?;
                        if t == Ty::Never {
                            return Ok((None, Ty::Never));
                        }
                        if self.bk.ret_no_capture || self.bk_ty(ret).1 {
                            { let _ = &srcs; self.bk_ret(e); }
                        }
                        self.rg_ret(e);
                        let (v, t) = if t != ret { self.deref_coerce(v, t, ret) } else { (v, t) };
                        self.same(expr_start(e), t, ret)?;
                        v
                    }
                    None => {
                        // (E0069: `return;` in a fn of another return type, `!` too; at the keyword, also where it
                        // has no statement of its own: `0 => return,`)
                        if self.same(SP, Ty::Unit, ret).is_err() {
                            return Err(self.at(*pos, "`return;` in a function whose return type is not `()` (E0069)".to_string()));
                        }
                        None
                    }
                };
                // (a `Copy` aggregate read out of a place that what the function drops may own (`return v[0];`):
                // copied out before the drops)
                let v = match v {
                    Some(x) if ret.is_agg() && !self.fresh.contains_key(&x.0) && !self.b.is_stack_addr(x) && (!self.temps.is_empty() || !self.owned.is_empty()) => {
                        let a = self.temp(ret);
                        self.copy(a, x, ret);
                        Some(a)
                    }
                    v => v,
                };
                // (a closure's exit: what its captures held by value hold escapes it)
                self.bk_cap_escape();
                self.drop_for_exit(0, 0);
                self.emit_return(v);
                Ok(self.dead())
            }
            Expr::Call(..) => unreachable!(),
            Expr::Closure(..) => self.closure_value(e, expected),
            Expr::Range(..) => self.range_value(e, expected),
            Expr::StructRest(pos) => Err(self.at(*pos, "base expression required after `..` (E0797)".into())),
            Expr::Tuple(t) if t.is_empty() => Ok((None, Ty::Unit)),
            Expr::Tuple(_) => {
                let r = self.tuple_lit(e, expected);
                if let Ok((_, t)) = &r {
                    self.rg_tuple(e, *t);
                }
                r
            }
            Expr::Array(_) => {
                let r = self.array_lit(e, expected);
                if let Ok((_, t)) = &r {
                    self.rg_array(e, *t);
                }
                r
            }
            Expr::Repeat(..) => self.repeat_lit(e, expected, false),
            Expr::Index(_, ix, _) if matches!(&**ix, Expr::Range(..)) => err(SP, "range indexing needs a reference: `&a[lo..hi]`"),
            Expr::Index(b, _, _) => {
                // (a reference copied out of what an `index` call gives (`m[&1]` with `m: HashMap<u8, &str>`): it does
                // not hold the borrow of m that reached it (bk_copy_out). A Vec's or an array's element is a place of
                // the local, which holds only what the local holds)
                let copy_out = self.bk_on() && matches!(self.peek(b).map(|t| self.strip_refs(t)), Some(Ty::Struct(sid)) if self.vec_fields(sid).is_none());
                if copy_out {
                    self.bk_frame();
                }
                // (read by value: a program's Index, not its IndexMut)
                let ir = std::mem::replace(&mut self.index_read, e as *const Expr as usize);
                let from = self.bk_mark();
                let p = self.place_as(e, expected);
                self.index_read = ir;
                if !copy_out && let Ok(p) = &p {
                    self.bk_element_read(e, p.ty(), from);
                }
                if copy_out {
                    let srcs = self.bk.frames.pop().unwrap_or_default();
                    match &p {
                        Ok(p) if self.bk_ty(p.ty()) == (true, true) => self.bk_copy_out(&srcs, p.ty()),
                        _ => {
                            for s in srcs {
                                self.bk.src(s);
                            }
                        }
                    }
                }
                let p = p?;
                // (a `&mut` element a `let` with no type written is initialized from (`let b = a[0];`): moved, not
                // reborrowed (E0508))
                let mut_moved = self.bk.plain_init == e as *const Expr as usize && self.bk.level >= 2 && matches!(p.ty(), Ty::Ref(true, _));
                if self.bk_on() && (!self.bk_ty(p.ty()).0 || mut_moved) {
                    // (out of an array that is no local's place (a constant's, a temporary: `C[0]`, `[S][0]`): E0508,
                    // as out of a local's, which the borrow check's events report)
                    if let Some(at @ Ty::Array(..)) = self.peek(b) {
                        if self.bk.level >= 1 && self.bk_place(e).is_none() {
                            return err(expr_start(e), format!("cannot move out of type `{}`, a non-copy array (E0508)", self.prog.tn(at)));
                        }
                    }
                    self.bk_acc(e, borrowck::Acc::Move);
                }
                Ok(self.read(p))
            }
            Expr::For(_, _, iterable, _) => {
                if self.user_code && (self.const_fn || self.const_initializer) && !self.prog.const_for {
                    return err(expr_start(iterable), "cannot use `for` loop in a constant");
                }
                self.for_(e)
            }
            Expr::MethodCall(..) => self.method_call(e, expected),
            Expr::Cast(x, ty) => {
                let (tc, tn) = match x.as_ref() {
                    Expr::Path(_, p) if p.call_origin.is_some_and(|origin| origin.external) => (false, false),
                    _ => self.cast_lints,
                };
                let to = self.parse_ty(ty)?;
                // An array can supply a slice's metadata but cannot become the tail of an unrelated struct.
                if let Ty::Ptr(_, pointee) = to && pointee.is_dst_struct()
                    && let Expr::Ref(mutable, value) = strip_paren(x)
                    && matches!(strip_paren(value), Expr::Array(elements) if elements.is_empty())
                {
                    let reference = if *mutable { "&mut" } else { "&" };
                    return err(expr_start(x), format!("casting `{reference}[_; 0]` as `{}` is invalid (E0606)", self.prog.tn(to)));
                }
                // (`&my_fn as &fn(&Event<'_>)`, or `as _` where one is expected: a reference to a fn item is no reference
                // to a fn pointer, and no coercion makes it one (E0605, cast/func-pointer-issue-140491.rs))
                if let Expr::Ref(_, inner) = strip_paren(x) {
                    let target = match (to, expected) {
                        (Ty::Param(h), Some(e)) if h == crate::program::HOLE => e,
                        _ => to,
                    };
                    if let (Ty::Ref(_, Ty::Fn(_)), Some(f)) = (target, self.fn_item(strip_paren(inner))) {
                        let name = self.prog.names[f as usize].path_tail().unwrap_or("").to_string();
                        return Err(self.at(borrowck::pos(x), format!("non-primitive cast: `&fn {{{name}}}` as `{}` (E0605): a reference to a fn item is not one to a fn pointer", self.prog.tn(target))));
                    }
                }
                // `&x as &dyn Trait` is the same as evaluating with an expected type (a coercion)
                // (`&mut a as &mut [u8]` (a: an array) is a coercion too, and `&[1] as _` where a `&[i32]` is expected
                // (nll/closure-requirements/propagate-multiple-requirements.rs))
                let to = match (to, expected) {
                    (Ty::Param(h), Some(e @ Ty::Ref(_, Ty::Dyn(_) | Ty::Slice(_)))) if h == crate::program::HOLE => e,
                    // With `as &_` only the pointee is inferred. Preserve
                    // the written mutability, then check the usual unsizing
                    // coercion, including the bounds on the trait object.
                    (Ty::Ref(m, Ty::Param(crate::program::HOLE)), Some(e @ Ty::Ref(n, Ty::Dyn(_) | Ty::Slice(_)))) if m == n => e,
                    // In `&f as &dyn Fn(A) -> _` the enclosing expression
                    // may supply the output. Preserve all explicit bounds.
                    (Ty::Ref(m, Ty::Dyn(written)), Some(target @ Ty::Ref(n, Ty::Dyn(want))))
                        if m == n && written.contains('_') => {
                        let (a, send, sync) = crate::types::dyn_autos(written);
                        let (b, send2, sync2) = crate::types::dyn_autos(want);
                        if send == send2 && sync == sync2
                            && let Some((kind, args, crate::types::TySyn::Infer)) = crate::ast_summary::parse_fn_bound(a)
                            && let Some((other, inputs, _)) = crate::ast_summary::parse_fn_bound(b)
                            && kind == other && args == inputs
                            && let Some(source) = self.peek(x)
                            && let Some(actual) = self.closure_sig(self.strip_refs(source))
                            && self.dyn_fn_sig(want).is_ok_and(|required| required == actual)
                        {
                            target
                        } else {
                            to
                        }
                    }
                    (Ty::Ref(mutable, Ty::Slice(Ty::Param(crate::program::HOLE))), _) => {
                        // Later match arms or uses can determine an earlier `&[] as &[_]`.
                        let inferred = self.lets.get(&(e as *const Expr as usize)).copied();
                        if let Some(Ty::Ref(_, elem @ Ty::Slice(_))) = inferred.or(expected).filter(|&t| !has_hole(self.prog, t)) {
                            Ty::Ref(mutable, elem)
                        } else if let Some(Ty::Ref(_, Ty::Array(item, _) | Ty::Slice(item))) = self.peek(x) {
                            Ty::Ref(mutable, intern(Ty::Slice(item)))
                        } else {
                            to
                        }
                    }
                    _ => to,
                };
                // (`self as &P` with self: &mut P, or `z as &_`: the coercion of a mutable reference to a shared one, a
                // reborrow (curve25519-dalek's `add_assign`, subtle's `self as &T`, match/match-ref-mut-stability.rs))
                if let Ty::Ref(false, inner) = to
                    && let Some(Ty::Ref(true, a)) = self.peek(x)
                    && (inner == a || matches!(*inner, Ty::Param(crate::program::HOLE)))
                {
                    let to = Ty::Ref(false, a);
                    if tc {
                        return err(SP, format!("trivial cast: `{}` as `{}`", self.prog.tn(Ty::Ref(true, a)), self.prog.tn(to)));
                    }
                    // (as `&*x`, which the borrow check takes as a reborrow of x's place: `*r = 2` while the cast's
                    // result is live is E0506)
                    let reborrow = Expr::Ref(false, Box::new(Expr::Unary("*".into(), Box::new(Expr::Paren(x.clone())), Default::default())));
                    let reborrow: &Expr = self.keep_expr(reborrow);
                    let (v, t) = self.expr(reborrow, Some(to))?;
                    self.same(SP, t, to)?;
                    return Ok((v, to));
                }
                if matches!(to, Ty::Ref(_, Ty::Dyn(_) | Ty::Slice(_))) || matches!(to, Ty::Ref(_, inner) if inner.is_dst_struct()) {
                    // (`#![deny(trivial_casts)]`: `&a as &[u8]` with a: [u8; N], or a cast to the type it has, is a
                    // coercion)
                    if tc {
                        if let Some(ft) = self.peek(x) {
                            // (`&mut [u8] as &[u8]` too: the same pointee, a mutable reference to a shared one)
                            let trivial = ft == to
                                || matches!((ft, to), (Ty::Ref(m, Ty::Array(e, _)), Ty::Ref(tm, Ty::Slice(e2))) if e == e2 && (m || !tm))
                                || matches!((ft, to), (Ty::Ref(true, a), Ty::Ref(false, b)) if a == b)
                                || matches!((ft, to), (Ty::Ref(m, a), Ty::Ref(tm, b)) if (m || !tm) && b.is_dst_struct() && self.unsize_tail(*b, *a).is_some());
                            if trivial {
                                return err(SP, format!("trivial cast: `{}` as `{}`", self.prog.tn(ft), self.prog.tn(to)));
                            }
                        }
                    }
                    // A cast of a borrowed slice checks the element type
                    // inferred from &T. It cannot cause a deref coercion at
                    // the argument of this call. Retain the hint for array
                    // unsizing and for calls with no such input.
                    let infer_slice = matches!(to, Ty::Ref(_, Ty::Slice(_))) && match strip_paren(x) {
                        Expr::Call(f, _) => self.callee(f).is_some_and(|(_, sig)| {
                            matches!(sig.ret, Ty::Ref(_, Ty::Slice(Ty::Param(k)))
                                if sig.params.iter().any(|t| matches!(t, Ty::Ref(_, Ty::Param(i)) if i == k)))
                        }),
                        _ => false,
                    };
                    let (v, t) = self.expr(x, (!infer_slice).then_some(to))?;
                    // (a trait object under a binder of its own, as one of its instances: `&dyn for<'a> Tr<&'a ()>` as
                    // `&dyn Tr<&'static ()>`, its text naming the binder's lifetime, none of the fn's
                    // (traits/trait-upcasting/multiple-supertraits-modulo-binder.rs))
                    if t != to && self.hr_dyn_instance(t, to, value_pos(x)) {
                        return Ok((v, to));
                    }
                    self.same(SP, t, to)?;
                    return Ok((v, t));
                }
                // (`m as &T` of an `m: &mut T`: a coercion cast, a shared reborrow `&*m` as the coercion makes, which
                // leaves m usable after it (curve25519-dalek's `(self as &EdwardsPoint) + rhs` in `add_assign`,
                // subtle's `self as &T`))
                if let Ty::Ref(false, b) = to
                    && let Some(Ty::Ref(true, a)) = self.peek(x)
                    && a == b
                {
                    if tc {
                        return err(SP, format!("trivial cast: `{}` as `{}`", self.prog.tn(Ty::Ref(true, a)), self.prog.tn(to)));
                    }
                    let sp = crate::parse::Span::default();
                    let reborrow = self.keep_expr(Expr::Ref(false, Box::new(Expr::Unary("*".into(), Box::new(Expr::Paren(Box::new(Expr::clone(x)))), sp))));
                    let (v, t) = self.expr(reborrow, Some(to))?;
                    self.same(SP, t, to)?;
                    return Ok((v, to));
                }
                // (`&s as *const dyn Tr`: the unsizing coercion to `&dyn Tr`, whose fat value the raw pointer shares)
                if let Ty::Ptr(pm, d @ Ty::Dyn(_)) = to {
                    if let Some(Ty::Ref(m, inner)) = self.peek(x) {
                        if !matches!(inner, Ty::Dyn(_) | Ty::Slice(_) | Ty::Str) && (m || !pm) {
                            let want = Ty::Ref(m, d);
                            let (v, t) = self.expr(x, Some(want))?;
                            self.same(SP, t, want)?;
                            return Ok((v, to));
                        }
                    }
                }
                // A cast to an owning trait object uses the normal unsizing coercion.
                let pinned_object = |ty| matches!(ty, Ty::Struct(sid)
                    if self.prog.is_prelude_pin(sid)
                        && matches!(self.prog.structs[sid as usize].args.as_slice(), [Ty::Box(Ty::Dyn(_))]));
                let to = match (to, expected) {
                    (Ty::Param(crate::program::HOLE), Some(e))
                        if matches!(e, Ty::Box(Ty::Dyn(_))) || pinned_object(e) => e,
                    _ => to,
                };
                let unsizing = match to {
                    Ty::Box(Ty::Dyn(_) | Ty::Slice(_)) => true,
                    Ty::Struct(sid) => pinned_object(to)
                        || self.prog.rc_receiver(to).is_some_and(|(_, inner)| inner.is_dst_struct() || matches!(inner, Ty::Slice(_)))
                        || self.prog.structs[sid as usize].args.iter().any(|a| matches!(a, Ty::Dyn(_))),
                    _ => false,
                };
                // In an unsizing cast to Box<[_]>, the operand supplies the element type.
                if matches!(to, Ty::Box(Ty::Slice(Ty::Param(crate::program::HOLE)))) {
                    let (v, t) = self.expr(x, expected.filter(|t| matches!(t, Ty::Box(Ty::Slice(_))) && !has_hole(self.prog, *t)))?;
                    return match (v, t) {
                        (Some(v), Ty::Box(Ty::Array(element, n))) => Ok((Some(self.make_fat(v, *n as i64)), Ty::Box(intern(Ty::Slice(*element))))),
                        (_, Ty::Box(Ty::Slice(_)) | Ty::Never) => Ok((v, t)),
                        _ => err(SP, "expected a boxed array or slice for this cast"),
                    };
                }
                if unsizing {
                    // A cast unsizes an already constructed Box. Its
                    // target cannot supply an expected return type to
                    // a diverging closure inside Box::new.
                    if let Ty::Box(Ty::Dyn(tr)) = to
                        && super::p2_call::is_box_new(x)
                        && let Expr::Call(_, args) = strip_paren(x)
                        && let [Expr::Closure(_, params, None, body, _)] = args.as_slice()
                        && panic_tail(body) && !has_explicit_return(body)
                        && let Ok((inputs, Ty::Unit)) = self.dyn_fn_sig(tr)
                        && params.len() == inputs.len()
                    {
                        let mut tail = strip_paren(body);
                        while let Expr::Block(_, _, b) = tail
                            && let Some(Stmt::Expr(e, _)) = b.stmts.last()
                        {
                            tail = strip_paren(e);
                        }
                        return Err(self.at(expr_start(tail), "expected closure to return `()`, but it returns `!` (E0271)".into()));
                    }
                    // (`Arc::downgrade(&self.stream) as Weak<dyn ShutdownHandle>`: the cast's target is no expected
                    // type of a call's result, as rustc's ExpectCastableToType is none: the call is checked by its own
                    // arguments, and its `Weak<TcpStream>` then coerces as at a `let` (ureq's `shutdown_handle`))
                    if let Ty::Struct(ws) = to
                        && matches!(strip_paren(x), Expr::Call(..) | Expr::MethodCall(..))
                        && let Some(g @ Ty::Struct(gs)) = self.peek(x)
                        && gs != ws && self.prog.base_of(gs) == self.prog.base_of(ws)
                        && !has_hole(self.prog, g) && !self.prog.has_param(g)
                        // (only an Rc / Arc / Weak to an unsized argument, which pointer_unsize makes: a `Box::pin(job)
                        // as _` of a `Pin<Box<dyn Future>>` still takes the target as its expected type)
                        && (self.prog.is_prelude_rc(self.prog.base_of(ws)) || matches!(self.std_struct_name(ws), "__RcWeak" | "__ArcWeak"))
                        && (matches!(self.prog.structs[ws as usize].args.first(), Some(Ty::Dyn(_) | Ty::Slice(_)))
                            || matches!(self.prog.structs[ws as usize].args.first(), Some(&w) if w.is_dst_struct()))
                    {
                        let (v, t) = self.expr(x, Some(g))?;
                        if let Some(v) = v && t == g && let Some(r) = self.pointer_unsize(x, to, v, t)? {
                            return Ok(r);
                        }
                        self.same(SP, t, to)?;
                        return Ok((v, t));
                    }
                    let (v, t) = self.expr(x, Some(to))?;
                    self.same(SP, t, to)?;
                    return Ok((v, t));
                }
                // (`|x| x + 1 as fn(i32) -> i32` / `f as fn()` with a closure: the closure's fn pointer)
                if matches!(to, Ty::Fn(_)) && matches!(strip_paren(x), Expr::Closure(..)) {
                    let (v, t) = self.expr(x, Some(to))?;
                    self.same(SP, t, to)?;
                    // (its annotated parameters against the regions the type binds, as in a `let`: `(|_: &'static u32|
                    // {}) as fn(&u32)` is "lifetime may not live long enough")
                    if self.rg_on() {
                        self.rg_closure_fnptr(ty, x);
                    }
                    return Ok((v, t));
                }
                // (`c as fn(&str)` with c a closure value that captures nothing: its fn-pointer instance)
                if let (Ty::Fn(_), Some(Ty::Struct(sid))) = (to, self.peek(x)) {
                    let base = self.prog.base_of(sid);
                    if let Some(&cid) = self.prog.closure_of_struct.get(&base) {
                        // (its annotated parameters against the regions the type binds, as for a closure written there:
                        // `let c = |_: &'static u32| {}; c as fn(&u32)`)
                        if let Some(mut ce) = self.clo_ann.iter().find(|x| x.0 == base).map(|x| x.1.clone()) {
                            // (reported at the cast's value, as rustc does)
                            if let Expr::Closure(_, _, _, _, p) = &mut ce {
                                *p = borrowck::pos(x);
                            }
                            if !self.rg.on && self.rg.eligible && self.inline_depth == 0 && regionck::enabled() {
                                self.rg_late_on();
                            }
                            if self.rg_on() {
                                self.rg_closure_fnptr(ty, &ce);
                            }
                        }
                        if self.prog.structs[sid as usize].fields.is_empty() {
                            // (the value carries nothing; evaluated for its effects)
                            self.expr(x, None)?;
                            let args = self.prog.structs[sid as usize].args.clone();
                            let prog = self.prog;
                            let (iid, sig) = {
                                let mut g = self.insts.lock().unwrap();
                                let iid = g.request_fnptr(prog, cid, args).or_else(|e| err(SP, e))?;
                                (iid, g.sig(prog, iid).clone())
                            };
                            self.requested.push(iid);
                            let fr = self.fref(iid, &sig);
                            let v = self.b.ins().func_addr(PTR, fr);
                            let t = Ty::Fn(crate::types::intern_fn(crate::types::FnTy { variadic: sig.variadic, static_adt_output: sig.static_adt_output(), foreign_abi: sig.foreign_abi, is_unsafe: sig.pointer_is_unsafe(), params: sig.pointer_params().to_vec(), ret: sig.ret }));
                            self.same(SP, t, to)?;
                            return Ok((Some(v), t));
                        }
                    }
                }
                let int_lit = matches!(strip_paren(x), Expr::Lit(l, _) if matches!(lit::lit(l), Some(Lit::Int(i)) if i.suffix().is_empty()));
                let cast_target = if to == Ty::Param(crate::program::HOLE) { expected } else { Some(to) };
                // An empty array under a pointer cast has no first element to infer from.
                let hint = if let (Ty::Ptr(m, Ty::Param(crate::program::HOLE)), Some(Ty::Ptr(em, elem))) = (to, expected)
                    && (m || !em) && !elem.is_unsized() && !has_hole(self.prog, *elem)
                    && let Expr::Ref(mutable, value) = strip_paren(x)
                    && matches!(strip_paren(value), Expr::Array(elements) if elements.is_empty())
                {
                    Some(Ty::Ref(*mutable, intern(Ty::Array(elem, 0))))
                } else if let Ty::Ptr(_, target) = to
                    && !target.is_unsized() && !has_hole(self.prog, *target)
                    && let Expr::MethodCall(receiver, name, generics, args, _) = strip_paren(x)
                    && name == "cast" && generics.is_empty() && args.is_empty()
                    && let Some(Ty::Ptr(mutable, _)) = self.peek(receiver)
                {
                    Some(Ty::Ptr(mutable, target))
                } else if int_lit && matches!(to, Ty::Ptr(..)) {
                    // (`0 as *mut u8`: an address)
                    Some(Ty::Usize)
                } else if int_lit && to.is_int() {
                    // A literal without a suffix takes the integer cast's
                    // target type. A suffixed value can still truncate.
                    Some(to)
                } else if int_lit && to == Ty::Char {
                    // (`0x51 as char`: the literal is a `u8`; a larger one is the deny-by-default `overflowing_literals`)
                    if let Expr::Lit(l, _) = strip_paren(x) {
                        if let Some(Lit::Int(i)) = lit::lit(l) {
                            let n: u64 = i.base10_digits().parse().unwrap_or(u64::MAX);
                            if n > 0xFF {
                                let m = if (0xD800..=0xDFFF).contains(&n) {
                                    "surrogate values are not valid for `char`"
                                } else if n > 0x10FFFF {
                                    "value exceeds maximum `char` value"
                                } else {
                                    "only `u8` can be cast into `char`"
                                };
                                return err(SP, m.to_string());
                            }
                        }
                    }
                    Some(Ty::U8)
                } else if cast_target.is_some_and(|ty| matches!(ty, Ty::Ptr(_, pointee) if !pointee.is_unsized())
                    || matches!(ty, Ty::Usize | Ty::Isize))
                    && self.fn_item(strip_paren(x)).is_some()
                {
                    cast_target
                } else if let (Ty::Fn(_), Expr::Path(q, path)) = (to, strip_paren(x))
                    && (q.is_some() || path.segs.len() > 1 || self.lookup(&path.segs[0].name).is_none())
                    && self.fn_item(strip_paren(x)).is_none_or(|f| self.prog.sigs[f as usize].is_generic())
                {
                    // (a generic fn or a trait's method as a fn pointer, `Trait::foo as fn(&u8) -> u8` /
                    // `ToString::to_string as fn(&u8) -> String`: its parameters, Self among them, from the pointer type,
                    // as a `let` of the type gives them)
                    Some(to)
                } else if matches!(to, Ty::Ptr(..)) && matches!(strip_paren(x), Expr::Ref(_, inner) if self.fn_item(strip_paren(inner)).is_some()) {
                    // A pointer cast supplies no expected fn pointer for a borrowed item.
                    None
                } else if matches!(to, Ty::Struct(_)) && has_hole(self.prog, to) {
                    // An identity cast such as Err(()) as Result<(), _>
                    // supplies the missing variant argument to its operand.
                    Some(self.peek(x).map_or(to, |inferred| super::fill_let_holes(self.prog, to, inferred)))
                } else {
                    self.peek(x).or(match &**x {
                        Expr::Lit(l, _) if matches!(lit::lit(l), Some(Lit::Float(_))) => Some(Ty::F64),
                        _ => Some(Ty::I32),
                    })
                };
                let f0 = self.bk.frames.last().map(|f| f.len());
                let (v, from) = self.expr(x, hint)?;
                // (a cast to a number holds nothing of what x borrows: `r as *mut _ as usize` does not keep r's loans;
                // nor one to a raw pointer, which the borrow check does not follow: `&(f(&mut r) as *mut _)` and then
                // `&mut r.0`, mir/mir_autoderef.rs)
                if to.is_int() || to.is_float() || matches!(to, Ty::Bool | Ty::Char | Ty::Ptr(..)) {
                    if let (Some(n), Some(f)) = (f0, self.bk.frames.last_mut()) {
                        f.truncate(n);
                    }
                }
                // `x as _` (the expected type, else the same type) / `&x as *const _` (the pointee of the expected
                // pointer, else the source's)
                let to = match to {
                    Ty::Struct(_) if has_hole(self.prog, to) => super::fill_let_holes(self.prog, to, from),
                    // (or what its uses say, `let (n, s) = match .. { Ok(..) => ((n + 1) as _, s), .. }; T(n)`
                    // (cpp_demangle))
                    Ty::Param(h) if h == crate::program::HOLE => expected
                        .or_else(|| self.lets.get(&(e as *const Expr as usize)).copied())
                        .filter(|&e| !has_hole(self.prog, e))
                        .unwrap_or(from),
                    Ty::Ptr(m, i) if has_hole(self.prog, *i) => match (expected, from) {
                        // (`buf.as_mut_ptr() as *mut _` for a `*mut c_char` parameter: rustc unifies the cast's type
                        // with the expected one, so `_` is `c_char`, not the source's `u8`; a `*mut _` where a
                        // `*const T` is expected is the `*mut T` that coerces to it)
                        (Some(Ty::Ptr(em, e)), _) if matches!(*i, Ty::Param(_)) && (m || !em) && !has_hole(self.prog, *e) => Ty::Ptr(m, e),
                        (_, Ty::Ref(_, a) | Ty::Ptr(_, a)) if matches!(*i, Ty::Param(_)) => Ty::Ptr(m, a),
                        // (`buf as *const [_]` with buf: &[MaybeUninit<u8>] (socket2), `&arr as *const [_]`: the
                        // slice of the source's elements)
                        (_, Ty::Ref(_, Ty::Slice(e) | Ty::Array(e, _)) | Ty::Ptr(_, Ty::Slice(e) | Ty::Array(e, _))) if matches!(*i, Ty::Slice(Ty::Param(_))) => {
                            Ty::Ptr(m, intern(Ty::Slice(e)))
                        }
                        // (`src as *const _ as *const [_; SIZE]` with src: &[u8] (bytes' `get_u16`), where no pointer type
                        // is expected: the array the inference gave the cast, whose `_` the value's uses say
                        // (`u16::from_be_bytes(*p)`); else of the source's elements)
                        (ex, _) if matches!(*i, Ty::Array(Ty::Param(_), _)) && !ex.is_some_and(|x| matches!(x, Ty::Ptr(..)) && !has_hole(self.prog, x)) => {
                            let Ty::Array(_, n) = *i else { unreachable!() };
                            match (self.peek(e), from) {
                                (Some(Ty::Ptr(_, a @ Ty::Array(_, pn))), _) if *pn == n && !has_hole(self.prog, *a) => Ty::Ptr(m, a),
                                (_, Ty::Ref(_, Ty::Slice(el) | Ty::Array(el, _)) | Ty::Ptr(_, Ty::Slice(el) | Ty::Array(el, _))) => Ty::Ptr(m, intern(Ty::Array(el, n))),
                                _ => to,
                            }
                        }
                        // (a hole under the pointee, `&self.pointer as *const *mut _` of libloading's `Symbol::deref`:
                        // the expected pointer's pointee where it fits, else the source's)
                        (ex, Ty::Ref(_, a) | Ty::Ptr(_, a)) if crate::acg::hole_fits(self.prog, *i, *a) => match ex {
                            Some(Ty::Ptr(_, e)) if !has_hole(self.prog, *e) && crate::acg::hole_fits(self.prog, *i, *e) => Ty::Ptr(m, e),
                            _ => Ty::Ptr(m, a),
                        },
                        _ => match expected {
                            Some(e @ Ty::Ptr(..)) if !has_hole(self.prog, e) => e,
                            _ => to,
                        },
                    },
                    // (`strip_pos as fn(_) -> _`: the fn's own pointer type, when it fits the holes)
                    Ty::Fn(_) if has_hole(self.prog, to) && crate::acg::hole_fits(self.prog, to, from) => from,
                    t => t,
                };
                if matches!(to, Ty::Ptr(..)) && has_hole(self.prog, to) {
                    return err(SP, "cannot cast to a pointer of an unknown kind (E0641)");
                }
                // An explicit reference cast may use the same deref
                // coercion as an annotated binding. Evaluate the operand once.
                if let (Ty::Ref(_, Ty::Struct(sid)), Ty::Ref(false, Ty::Str)) = (from, to)
                    && self.std_struct_name(*sid) == "String"
                {
                    let (value, coerced) = self.deref_coerce(v, from, to);
                    if coerced == to { return Ok((value, to)); }
                }
                // (a cast to the same type: `f as fn()` with f: fn(); under `#![deny(trivial_casts)]` a reference's is
                // one, as `r as &u8` with r: &u8)
                if from == to && !from.is_int() && !from.is_float() {
                    if tc && matches!(from, Ty::Ref(..)) {
                        let n = self.prog.tn(from);
                        return err(SP, format!("trivial cast: `{n}` as `{n}`"));
                    }
                    return Ok((v, to));
                }
                if from == Ty::Never {
                    return Ok((None, Ty::Never));
                }
                // (`#![deny(trivial_casts)]`: `&T as *const T`, `&mut T as *mut T`, `&[T; N] as *const [T]` are
                // coercions; `#![deny(trivial_numeric_casts)]`: a number cast to its own type)
                if tn && from == to && (from.is_int() || from.is_float()) {
                    let n = self.prog.tn(from);
                    return err(SP, format!("trivial numeric cast: `{n}` as `{n}`"));
                }
                if tc && let (Ty::Ref(m, a), Ty::Ptr(pm, b)) = (from, to)
                    && (m || !pm) && (a == b || matches!((*a, *b), (Ty::Array(e, _), Ty::Slice(e2)) if e == e2))
                {
                    return err(SP, format!("trivial cast: `{}` as `{}`", self.prog.tn(from), self.prog.tn(to)));
                }
                if self.user_code && (self.const_fn || self.const_initializer) && to.is_int()
                    && matches!(from, Ty::Ptr(_, _) | Ty::Fn(_)) && !from.is_fat()
                {
                    return err(expr_start(x), "pointers cannot be cast to integers during const eval");
                }
                // Reference → raw pointer, raw pointer ⇔ raw pointer / usize
                if let (Some(value), Ty::Ref(m, Ty::Dyn(g)) | Ty::Ptr(m, Ty::Dyn(g)), Ty::Ptr(pm, Ty::Dyn(w))) = (v, from, to)
                    && (m || !pm) && let Some(fat) = self.dyn_upcast(value, g, w)
                {
                    return Ok((Some(fat), to));
                }
                if let (Ty::Ptr(_, source), Ty::Ptr(_, target)) = (from, to)
                    && (source.is_dst_struct() || target.is_dst_struct())
                    && self.incompatible_wrapped_metadata(*source, *target)
                {
                    return err(expr_start(x), format!("casting `{}` as `{}` is invalid (E0606)", self.prog.tn(from), self.prog.tn(to)));
                }
                match (from, to) {
                    (Ty::Ref(false, _), Ty::Ptr(true, _)) => {
                        return self.invalid_reference_cast(x, from, to);
                    }
                    // An array can unsize to a slice, supplying the length of the fat pointer.
                    (Ty::Ref(_, Ty::Array(e, n)) | Ty::Ptr(_, Ty::Array(e, n)), Ty::Ptr(_, Ty::Slice(e2))) if e == e2 => {
                        let Some(a) = v else { return Ok((None, to)) };
                        let len = self.b.ins().iconst(types::I64, *n as i64);
                        return Ok((Some(self.make_fat_v(a, len)), to));
                    }
                    (Ty::Ref(_, Ty::Dyn(a)), Ty::Ptr(_, Ty::Dyn(b))) if self.dyn_coerces(a, b) => return Ok((v, to)),
                    // An array reference can also cast directly to a pointer to its first element.
                    (Ty::Ref(_, a), Ty::Ptr(_, b)) if a == b || matches!(*a, Ty::Array(e, _) if e == b) => {
                        return Ok((v, to));
                    }
                    // (a raw slice pointer is the address of its (data, length) pair here: as a thin pointer, the data
                    // word)
                    // (a raw dyn pointer, the address of its (data, vtable) pair: likewise the data word)
                    (Ty::Ptr(_, a), Ty::Ptr(_, b)) if a.is_unsized() && !b.is_unsized() => {
                        return Ok((v.map(|a| self.load_pointer_word(a, 0)), to));
                    }
                    // (a slice's or str's raw pointer as a `dyn` one, or back: their metadata differ, a length and a
                    // vtable. `f_raw as *mut _` where a `*mut dyn Debug` is expected takes that pointee, E0606 as rustc)
                    (Ty::Ptr(_, a), Ty::Ptr(_, b)) if matches!((*a, *b), (Ty::Slice(_) | Ty::Str, Ty::Dyn(_)) | (Ty::Dyn(_), Ty::Slice(_) | Ty::Str)) => {
                        return err(SP, format!("casting `{}` as `{}` is invalid (E0606)", self.prog.tn(from), self.prog.tn(to)));
                    }
                    // (`p as usize` of a fat raw pointer: its address, the data word)
                    (Ty::Ptr(_, a), t) if a.is_unsized() && matches!(t, Ty::Usize | Ty::U64 | Ty::Isize | Ty::I64) => {
                        return Ok((v.map(|a| self.load_pointer_word(a, 0)), to));
                    }
                    // A reference or raw pointer to a sized struct can supply the metadata for its unsized tail.
                    (Ty::Ref(m, gi) | Ty::Ptr(m, gi), Ty::Ptr(pm, wi)) if wi.is_dst_struct() && let Some(meta) = self.unsize_tail(*wi, *gi) => {
                        if !m && pm {
                            return err(expr_start(x), format!("cannot cast thin pointer `{}` to wide pointer `{}` (E0607)", self.prog.tn(from), self.prog.tn(to)));
                        }
                        let Some(a) = v else { return Ok((None, to)) };
                        return Ok((Some(self.make_unsized(a, meta, SP)?), to));
                    }
                    // A reference to a sized value can unsize directly to a raw trait object.
                    (Ty::Ref(_, inner), Ty::Ptr(_, Ty::Dyn(tr))) if !inner.is_unsized() => {
                        let Some(addr) = v else { return Ok((None, to)) };
                        return Ok((Some(self.to_dyn(addr, *inner, tr.as_str(), SP)?), to));
                    }
                    (Ty::Ref(_, _), Ty::Ptr(_, _)) => {
                        return self.invalid_reference_cast(x, from, to);
                    }
                    // (`p as *const dyn Tr` with p: `*const S`: the unsizing to a (data, vtable) pair)
                    (Ty::Ptr(m, inner), Ty::Ptr(pm, Ty::Dyn(tr))) if !matches!(inner, Ty::Dyn(_) | Ty::Slice(_) | Ty::Str) && (m || !pm) => {
                        let Some(a) = v else { return Ok((None, to)) };
                        // (a trait the program does not define (`dyn PartialEq<u8>`): no vtable to call through, a null
                        // one; the data word still casts back)
                        let fat = match self.to_dyn(a, *inner, tr.as_str(), SP) {
                            Ok(f) => f,
                            Err(e) if e.to_string().contains("cannot find trait") => {
                                let z = self.b.ins().iconst(PTR, 0);
                                self.make_fat_v(a, z)
                            }
                            Err(e) => return Err(e),
                        };
                        return Ok((Some(fat), to));
                    }
                    // (a cast may drop an object's auto traits, not add them (E0804): the value behind the pointer may not
                    // have them. As rustc's, only an object with a principal trait: one of auto traits alone (`dyn Sync`
                    // as `dyn Send + Sync`) has no methods to call)
                    (Ty::Ptr(_, Ty::Dyn(g)), Ty::Ptr(_, Ty::Dyn(w))) if g != w && dyn_norm(g).0.is_some() && dyn_norm(g).0 == dyn_norm(w).0 && !self.dyn_coerces(g, w) => {
                        let ((_, gs, _), (_, ws, _)) = (dyn_norm(g), dyn_norm(w));
                        let added = if ws && !gs { "Send" } else { "Sync" };
                        return err(SP, format!("cannot add auto trait `{added}` to dyn bound via pointer cast (E0804)"));
                    }
                    // A cast between distinct principal traits must have found the new vtable above.
                    (Ty::Ptr(_, Ty::Dyn(g)), Ty::Ptr(_, Ty::Dyn(w)))
                        if matches!((dyn_norm(g).0, dyn_norm(w).0),
                            (Some(g), Some(w)) if g != w && !g.contains(['<', '(']) && !w.contains(['<', '('])) =>
                    {
                        return err(SP, format!("casting `{}` as `{}` is invalid (E0606)", self.prog.tn(from), self.prog.tn(to)));
                    }
                    // (a thin raw pointer as a slice's or str's: no length to make it of, E0607 as rustc. `p as *const _`
                    // where a `*const [u8]` is expected takes that pointee; an array's pointer is the arm above)
                    (Ty::Ptr(_, a), Ty::Ptr(_, b)) if !a.is_unsized() && !has_hole(self.prog, *a) && matches!(*b, Ty::Slice(_) | Ty::Str) => {
                        return err(SP, format!("cannot cast thin pointer `{}` to wide pointer `{}` (E0607)", self.prog.tn(from), self.prog.tn(to)));
                    }
                    (Ty::Ptr(..), Ty::Ptr(..)) => return Ok((v, to)),
                    (Ty::Fn(actual), Ty::Fn(expected)) if actual.coerces_to(expected) => return Ok((v, to)),
                    // (a fn pointer as a raw pointer: the same address)
                    (Ty::Fn(_), Ty::Ptr(..)) => return Ok((v, to)),
                    (Ty::Ptr(..), t) if matches!(t, Ty::Usize | Ty::U64 | Ty::Isize | Ty::I64) => {
                        return Ok((v, to));
                    }
                    // A cast of a function address to an integer converts the address as an unsigned word.
                    (Ty::Fn(_), t) if t.is_int() => {
                        return Ok((v.map(|x| self.convert(x, Ty::Usize, t)), to));
                    }
                    (t, Ty::Ptr(..)) if matches!(t, Ty::Usize | Ty::U64 | Ty::Isize | Ty::I64) => {
                        return Ok((v, to));
                    }
                    // (a narrower or wider integer and a raw pointer: through usize, as `as` does)
                    (t, Ty::Ptr(_, i)) if t.is_int() && t.bits() <= 64 && !i.is_unsized() => {
                        return Ok((v.map(|x| self.convert(x, t, Ty::Usize)), to));
                    }
                    (Ty::Ptr(_, i), t) if t.is_int() && t.bits() <= 64 && !i.is_unsized() => {
                        return Ok((v.map(|x| self.convert(x, Ty::Usize, t)), to));
                    }
                    _ => {}
                }
                // Fieldless enum → integer: read the tag (= the discriminant)
                if let Ty::Struct(sid) = from {
                    let sd = &self.prog.structs[sid as usize];
                    if to.is_int() && sd.is_enum && sd.variants.iter().all(|v| v.fields.is_empty()) {
                        if self.foreign_non_exhaustive(sid).iter().any(Option::is_some) {
                            return err(expr_start(x), format!("casting `{}` as `{}` is invalid (E0606)", self.prog.tn(from), self.prog.tn(to)));
                        }
                        if self.prog.explicit_payload_discr.contains(&self.prog.base_of(sid)) {
                            return err(expr_start(x), format!("non-primitive cast: `{}` as `{}` (E0605)", self.prog.tn(from), self.prog.tn(to)));
                        }
                        // (not one with a `Drop` impl: the cast would move the value out without dropping it)
                        if self.user_code && self.prog.has_drop && self.prog.drop_impls.contains(&sid) {
                            return err(expr_start(x), format!("cannot cast enum `{}` into integer `{}` because it implements `Drop`", self.prog.tn(from), self.prog.tn(to)));
                        }
                        // (one variant: no tag is stored, the value is its discriminant)
                        if sd.variants.len() == 1 {
                            let d = sd.variants[0].discr;
                            return Ok((Some(self.int_const(to, d)), to));
                        }
                        let tag = sd.tag;
                        let t = self.b.ins().load(clif_ty(tag).unwrap(), mf(), v.unwrap(), 0);
                        return Ok((Some(self.convert(t, tag, to)), to));
                    }
                }
                // Casts involving floats (as with Rust's `as`, float → integer saturates and NaN is 0)
                if from.is_float() || to.is_float() {
                    let v = v.unwrap();
                    let span = SP;
                    // 128-bit integer ⇔ float go through prelude functions (Cranelift lacks them)
                    if from.bits() == 128 && to.is_float() {
                        let sg = self.b.ins().iconst(types::I8, from.signed() as i64);
                        let single = self.b.ins().iconst(types::I8, (to == Ty::F32) as i64);
                        let (r, _) =
                            self.call_named("__exr_u128_to_f", vec![Ty::Unit], &[(v, Ty::U128), (sg, Ty::Bool), (single, Ty::Bool)], span)?;
                        let r = r.unwrap();
                        let r = if to == Ty::F32 { self.b.ins().fdemote(types::F32, r) } else { r };
                        return Ok((Some(r), to));
                    }
                    if from.is_float() && to.bits() == 128 {
                        let w = if from == Ty::F32 { self.b.ins().fpromote(types::F64, v) } else { v };
                        let sg = self.b.ins().iconst(types::I8, to.signed() as i64);
                        let (r, _) = self.call_named("__exr_f_to_u128", vec![Ty::Unit], &[(w, Ty::F64), (sg, Ty::Bool)], span)?;
                        return Ok((r, to));
                    }
                    let r = match (from.is_float(), to.is_float()) {
                        (true, true) if from == to => v,
                        (true, true) if to == Ty::F64 => self.b.ins().fpromote(types::F64, v),
                        (true, true) => self.b.ins().fdemote(types::F32, v),
                        (false, true) if from.is_int() => {
                            let w = if from.bits() < 32 { self.convert(v, from, if from.signed() { Ty::I32 } else { Ty::U32 }) } else { v };
                            let ft = clif_ty(to).unwrap();
                            if from.signed() { self.b.ins().fcvt_from_sint(ft, w) } else { self.b.ins().fcvt_from_uint(ft, w) }
                        }
                        (true, false) if to.is_int() => {
                            // Saturate to 64 bit, then clamp a narrower type to its range
                            let wide =
                                if to.signed() { self.b.ins().fcvt_to_sint_sat(types::I64, v) } else { self.b.ins().fcvt_to_uint_sat(types::I64, v) };
                            if to.bits() == 64 {
                                wide
                            } else {
                                let (lo, hi): (i64, i64) = match to {
                                    Ty::I8 => (i8::MIN as i64, i8::MAX as i64),
                                    Ty::I16 => (i16::MIN as i64, i16::MAX as i64),
                                    Ty::I32 => (i32::MIN as i64, i32::MAX as i64),
                                    Ty::U8 => (0, u8::MAX as i64),
                                    Ty::U16 => (0, u16::MAX as i64),
                                    _ => (0, u32::MAX as i64),
                                };
                                let c = if to.signed() {
                                    let a = self.b.ins().iconst(types::I64, lo);
                                    let m = self.b.ins().smax(wide, a);
                                    let b2 = self.b.ins().iconst(types::I64, hi);
                                    self.b.ins().smin(m, b2)
                                } else {
                                    let b2 = self.b.ins().iconst(types::I64, hi);
                                    self.b.ins().umin(wide, b2)
                                };
                                self.b.ins().ireduce(clif_ty(to).unwrap(), c)
                            }
                        }
                        _ => {
                            return err(SP, format!("unsupported cast `{}` as `{}`", self.prog.tn(from), self.prog.tn(to)));
                        }
                    };
                    return Ok((Some(r), to));
                }
                // Integer ⇔ char / bool → integer (to char only from u8)
                let ok = (to.is_int() && (from.is_int() || matches!(from, Ty::Bool | Ty::Char))) || (to == Ty::Char && matches!(from, Ty::U8 | Ty::Char));
                if !ok && to == Ty::Char && from.is_int() {
                    return err(SP, format!("only `u8` can be cast as `char`, not `{}` (E0604)", self.prog.tn(from)));
                }
                if !ok {
                    return err(SP, format!("unsupported cast `{}` as `{}`", self.prog.tn(from), self.prog.tn(to)));
                }
                let value = self.convert(v.unwrap(), from, to);
                Ok((Some(self.normalize_target_integer(to, value)), to))
            }
            Expr::Macro(p, g, sp) => {
                let saved = std::mem::replace(&mut self.mbase, sp.at);
                let saved_s = std::mem::replace(&mut self.mstart, sp.start);
                // (`vec![7; 6].into_boxed_slice()`: a receiver expects nothing, inference's type of the macro gives its
                // elements, which the macro's text read again has no record of)
                let expected = match expected {
                    None if p.segs.last().is_some_and(|s| s.name == "vec") => self.lets.get(&(e as *const Expr as usize)).copied().filter(|t| !self.prog.has_param(*t)),
                    x => x,
                };
                let r = self.macro_(p, g, expected, Some(e));
                self.mbase = saved;
                self.mstart = saved_s;
                r
            }
            Expr::Try(x) => {
                if self.user_code && (self.const_fn || self.const_initializer) && !self.prog.const_try {
                    return err(expr_start(x), "`?` is not allowed in a constant");
                }
                // (`o.try_into()?` / `o.try_into().ok()?` for an integer the use asks for: that integer, as for
                // `.try_into().unwrap()`. An argument of a path call made a method call (`u8::checked_mul(x,
                // o.try_into().ok()?)`, #306) is lowered from a copy, which has no inference record of its own)
                // The same context supplies N for a slice converted into
                // an array, e.g. u64::from_le_bytes(bytes.try_into().ok()?).
                // (and a type of the program's through a map_err, `let n: ServerName<'_> = host.try_into().map_err(|e|
                // ..)?` of rustls-pki-types' `impl<'a> TryFrom<&'a str> for ServerName<'a>` (ureq's tls/rustls.rs))
                let mapped = |x: &Expr| matches!(strip_paren(x), Expr::MethodCall(_, m, _, a, _) if m == "map_err" && a.len() == 1);
                if let Some(t) = expected.filter(|&t| t.is_int() || matches!(t, Ty::Array(..))
                    || mapped(x) && matches!(t, Ty::Struct(_)) && !self.prog.has_param(t))
                {
                    let inner = match strip_paren(x) {
                        Expr::MethodCall(r, m, _, a, _) if m == "ok" && a.is_empty() => strip_paren(r),
                        Expr::MethodCall(r, m, _, a, _) if m == "map_err" && a.len() == 1 => strip_paren(r),
                        y => y,
                    };
                    if matches!(inner, Expr::MethodCall(_, m, _, a, _) if m == "try_into" && a.is_empty()) {
                        self.try_into_hint = Some(t);
                        // (taken by a builtin integer's try_into; one that is not (a type's own `try_into`) leaves it,
                        // so it is cleared after the `?`, not left for a later try_into)
                        let r = self.try_(e, expected);
                        self.try_into_hint = None;
                        return r;
                    }
                }
                self.try_(e, expected)
            }
            // `const { .. }` (an inline const): its value, computed where it is (the same value as at compile time)
            Expr::Const(b) => {
                // (E0435: an inline const reads no local of the code around it: `if let Some(v) = .. { const { v } }`)
                if let Some(at) = self.const_reads_local(e) {
                    return Err(self.at(at, "attempt to use a non-constant value in a constant (E0435)".into()));
                }
                let saved = std::mem::replace(&mut self.const_initializer, true);
                // An inline const is checked independently of the enclosing expression.
                let outer_dead = std::mem::take(&mut self.dead_stmt);
                let result = self.block(b, expected);
                self.dead_stmt = outer_dead;
                self.const_initializer = saved;
                result
            }
            e => {
                let k = format!("{e:?}");
                let k = k.split(|c: char| !c.is_alphanumeric()).next().unwrap_or("").to_string();
                err(SP, format!("unsupported expression ({k})"))
            }
        }
    }

    /// whether a value of t can change behind a shared reference (a Cell, an atomic ..): such a constant is not
    /// promoted (its static data is read-only, and each `&C` is a value of its own)
    fn interior_mut(&self, t: Ty, depth: u32) -> bool {
        match t {
            Ty::Struct(sid) if depth < 16 => {
                let sd = &self.prog.structs[sid as usize];
                own_interior_mut(&self.prog.structs[self.prog.base_of(sid) as usize].name)
                    || sd.fields.iter().any(|f| self.interior_mut(f.1, depth + 1))
                    || sd.variants.iter().any(|v| v.fields.iter().any(|f| self.interior_mut(f.1, depth + 1)))
            }
            // (and what a reference in it points to, which is promoted with it: `&&CELL`)
            Ty::Array(e, _) | Ty::Slice(e) | Ty::Ref(_, e) if depth < 16 => self.interior_mut(*e, depth + 1),
            _ => false,
        }
    }

    /// a value of t is not promoted to static data: it, or what a reference in it points to (promoted with it:
    /// `&&D(7)`, `&(1u8, &D(9))`), needs dropping or has a type parameter, or it can change behind a shared reference
    fn promote_blocked(&self, t: Ty) -> bool {
        self.interior_mut(t, 0) || self.drop_or_param_within(t, &mut vec![])
    }

    /// rexpr's value, of type t, is not promoted to static data. As rustc qualifies a value: by what it builds, not by
    /// its type (`&None` of an `Option<&D>` is promoted, `&&D(7)` and `&(1u8, &D(9))` are not). A part blocks it when
    /// its own struct or enum has a Drop impl or changes behind a shared reference (a Cell ..), or its type has a type
    /// parameter; and a `[x; N]` the lowering rejects (a length that does not evaluate (E0435, E0080) or is not the
    /// type's, an x copied that is not Copy (E0277)). A part it does not read is judged by its type (promote_blocked)
    fn promote_blocked_val(&self, e: &Expr, t: Ty, depth: u32) -> bool {
        self.promote_blocked_at(e, t, depth, false)
    }

    /// promote_blocked_val, in_const inside a named constant's value: there a `&SOME_STATIC` is a part of the value
    /// (rustc reads it in a constant's initializer, and does not promote an rvalue that names a static)
    fn promote_blocked_at(&self, e: &Expr, t: Ty, depth: u32, in_const: bool) -> bool {
        if depth > 32 || self.prog.has_param(t) {
            return true;
        }
        let e = strip_paren(e);
        // (the struct or enum itself, not what its fields may hold)
        let own = |sid: u32| {
            let base = self.prog.base_of(sid);
            (self.prog.has_drop && self.prog.drop_impls.contains(&base)) || own_interior_mut(&self.prog.structs[base as usize].name)
        };
        // (the fields a constructor fills, and its kind: of the variant its path names, for an enum; a struct's by the
        // names of its fields. A union is not read)
        let ctor_of = |sid: u32, p: &Path| -> Option<(&[(String, Ty, u32)], crate::types::VariantKind)> {
            use crate::types::VariantKind as K;
            let sd = &self.prog.structs[sid as usize];
            if !sd.is_enum {
                if self.prog.unions.contains(&self.prog.structs[self.prog.base_of(sid) as usize].name) {
                    return None;
                }
                let kind = match sd.fields.first() {
                    None => K::Unit,
                    Some(f) if f.0 == "0" => K::Tuple,
                    Some(_) => K::Struct,
                };
                return Some((&sd.fields, kind));
            }
            let n = &p.segs.last()?.name;
            sd.variants.iter().find(|v| &v.name == n).map(|v| (v.fields.as_slice(), v.kind))
        };
        let fields_of = |sid: u32, p: &Path| ctor_of(sid, p).map(|c| c.0);
        // (the path of a constructor or a unit value names t's struct or enum, or one of its variants)
        let names_t = |sid: u32, p: &Path| {
            let (pp, b) = (PPath::of(p), self.prog.base_of(sid));
            match self.prog.variant_by_p(&pp, self.self_sid) {
                Some((v, _)) => self.prog.base_of(v) == b,
                None => self.prog.struct_by_p(&pp, self.self_sid).is_some_and(|s| self.prog.base_of(s) == b),
            }
        };
        // (each part is checked against the type expected where it is, as the lowering checks it: a part of a type of
        // its own other than that one (`&&1000u16` for a `&&u8`, `&(1u8, &300u16)` for a `&(u8, &u8)`) is the lowering's
        // mismatch, not a value cut to the expected type)
        match (e, t) {
            (Expr::Lit(l, _), _) => self.lit_mismatch(l, false, t) || self.promote_blocked(t),
            (Expr::Unary(op, x, _), _) if op == "-" => match strip_paren(x) {
                Expr::Lit(l, _) => self.lit_mismatch(l, true, t) || self.promote_blocked(t),
                x => self.promote_blocked_at(x, t, depth + 1, in_const),
            },
            (Expr::Unary(op, x, _), t) if op == "!" && (t.is_int() || t == Ty::Bool) => {
                self.promote_scalar_operand_blocked(x, t, depth, in_const)
            }
            (Expr::Binary(op, a, b, _), t) if t.is_int() && promotable_int_op(op) => {
                let right = self.own_ty(b).filter(|ty| ty.is_int()).unwrap_or(t);
                let right = if matches!(op.as_str(), "<<" | ">>") { right } else { t };
                self.promote_scalar_operand_blocked(a, t, depth, in_const)
                    || self.promote_scalar_operand_blocked(b, right, depth, in_const)
            }
            (Expr::Cast(x, to), t) if t.is_int() && promotable_int_cast(to) => {
                let from = self.own_ty(x).unwrap_or(Ty::I32);
                self.promote_scalar_operand_blocked(x, from, depth, in_const)
            }
            (Expr::Array(xs), Ty::Array(et, n)) => xs.len() != n as usize || xs.iter().any(|x| self.promote_blocked_at(x, *et, depth + 1, in_const)),
            (Expr::Array(xs), Ty::Slice(et)) => xs.iter().any(|x| self.promote_blocked_at(x, *et, depth + 1, in_const)),
            (Expr::Array(_), _) => true,
            (Expr::Repeat(x, n), Ty::Array(et, len)) => {
                // (a named constant is evaluated for each element, `[C; 4]`: no Copy needed, nor for fewer than two)
                let constant = matches!(strip_paren(x), c @ Expr::Path(..) if self.const_of(c).is_some());
                let copy = super::borrowck::is_copy(self.prog, *et, 0) && !super::p3_ops::copy_mut_ref(self.prog, *et, 0);
                // (an element whose own type is another than the expected element's, as inference saw it)
                let other = self.own_ty(x).is_some_and(|o| o != *et && !has_hole(self.prog, o));
                other || self.array_len(n).ok() != Some(len) || (len >= 2 && !constant && !copy) || self.promote_blocked_at(x, *et, depth + 1, in_const)
            }
            (Expr::Repeat(..), _) => true,
            (Expr::Ref(false, x), Ty::Ref(_, i)) => {
                let x = strip_paren(x);
                // (`&SOME_STATIC` in a constant's value: the static's address, of its own type or its array as a slice)
                let of_static = |want: Option<Ty>| {
                    in_const
                        && crate::ast_consteval::static_place(self.prog, x).map(|(_, ty, _)| ty).is_some_and(|ty| {
                            want.is_none_or(|w| ty == w || matches!((w, ty), (Ty::Slice(a), Ty::Array(b, _)) if a == b))
                        })
                };
                match *i {
                    // (a trait object of a constant value, `&7u8` as a `&dyn Debug`: the value at its own type, the
                    // evaluator writing its vtable beside it)
                    Ty::Dyn(_) if of_static(None) => false,
                    Ty::Dyn(_) => match crate::ast_infer::const_pointee(self.prog, x) {
                        Some(c) if !matches!(c, Ty::Dyn(_) | Ty::Slice(_) | Ty::Str) && !has_hole(self.prog, c) => self.promote_blocked_at(x, c, depth + 1, in_const),
                        _ => true,
                    },
                    Ty::Slice(element) if matches!(x, Expr::Path(..)) => {
                        if of_static(Some(*i)) { return false; }
                        let target = self.const_of(x).map(|ci| self.prog.consts[ci as usize].ty)
                            .filter(|ty| matches!(*ty, Ty::Array(actual, _) if actual == element))
                            .unwrap_or(*i);
                        self.promote_blocked_at(x, target, depth + 1, in_const)
                    }
                    i => !of_static(Some(i)) && self.promote_blocked_at(x, i, depth + 1, in_const),
                }
            }
            (Expr::Ref(..), _) => true,
            // (a tuple, or a struct of its fields where one is expected, as the evaluator writes it: probe ord_cross's
            // `r.partial_cmp(&(1, 4))` of an `impl PartialOrd<(i32, i32)> for Ver`)
            (Expr::Tuple(xs), Ty::Struct(sid)) if !self.prog.structs[sid as usize].is_enum => {
                let fs = &self.prog.structs[sid as usize].fields;
                own(sid) || fs.len() != xs.len() || xs.iter().zip(fs).any(|(x, f)| self.promote_blocked_at(x, f.1, depth + 1, in_const))
            }
            (Expr::Tuple(_), _) => true,
            // (a struct literal of every field once and no other, as the lowering asks: a named constant's value is not
            // lowered at each `&C`)
            (Expr::Struct(p, xs, None), Ty::Struct(sid)) => {
                own(sid)
                    || !names_t(sid, p)
                    || match fields_of(sid, p) {
                        Some(fs) => {
                            fs.iter().any(|f| xs.iter().filter(|(n, _)| *n == f.0).count() != 1)
                                || xs.iter().any(|(n, x)| fs.iter().find(|f| f.0 == *n).is_none_or(|f| self.promote_blocked_at(x, f.1, depth + 1, in_const)))
                        }
                        None => true,
                    }
            }
            // (a tuple struct's or tuple variant's constructor, of as many arguments as it has fields)
            (Expr::Call(f, args), Ty::Struct(sid)) if is_promotable(self, e) => {
                let Expr::Path(_, p) = strip_paren(f) else { return true };
                own(sid)
                    || !names_t(sid, p)
                    || match ctor_of(sid, p) {
                        Some((fs, crate::types::VariantKind::Tuple)) => fs.len() != args.len() || args.iter().zip(fs).any(|(x, f)| self.promote_blocked_at(x, f.1, depth + 1, in_const)),
                        _ => true,
                    }
            }
            // (a generic constant whose value in this instance is known (promoted_const_values): an integer of its type)
            (Expr::Path(..), t) if self.promote_consts.iter().any(|c| c.0 == e as *const Expr as usize) => {
                self.const_of(e).is_none_or(|ci| self.prog.consts[ci as usize].ty != t)
            }
            (Expr::Path(_, p), _) => match self.const_of(e).map(|ci| &self.prog.consts[ci as usize]) {
                // (a named constant: of the type expected (its declared one), and what its value builds)
                Some(c) if c.stat.is_none() => {
                    // (a struct or tuple constant where another struct is expected is written as that one, as a tuple
                    // literal is above: probe promote_tuple_const_for_struct's `r.partial_cmp(&T)`)
                    let as_struct = |t: Ty| matches!(t, Ty::Struct(s) if !self.prog.structs[s as usize].is_enum);
                    (c.ty != t && !has_hole(self.prog, c.ty) && !(as_struct(t) && as_struct(c.ty)))
                        || match self.prog.const_initializer(&c.name, &c.expr) {
                            Ok(ce) => self.promote_blocked_at(&ce, t, depth + 1, true),
                            Err(_) => self.promote_blocked(t),
                        }
                }
                Some(_) => self.promote_blocked(t),
                // (a unit variant (`None`) or a unit struct of t: it holds nothing)
                None => match t {
                    Ty::Struct(sid) if self.prog.structs[sid as usize].is_enum || self.prog.structs[sid as usize].fields.is_empty() => {
                        own(sid) || !names_t(sid, p) || !matches!(ctor_of(sid, p), Some((_, crate::types::VariantKind::Unit)))
                    }
                    _ => self.promote_blocked(t),
                },
            },
            _ => self.promote_blocked(t),
        }
    }

    /// A primitive operand whose value the constant evaluator can read without consulting this frame.
    fn promote_scalar_operand_blocked(&self, e: &Expr, t: Ty, depth: u32, in_const: bool) -> bool {
        let e = strip_paren(e);
        if !(t.is_int() || matches!(t, Ty::Bool | Ty::Char))
            || self.own_ty(e).is_some_and(|actual| actual != t && !has_hole(self.prog, actual))
        {
            return true;
        }
        if let Expr::Path(None, p) = e {
            return !matches!(promotable_int_const(p), Some(ty) if ty == t)
                && (ident_of(p).is_some_and(|name| self.lookup(name).is_some())
                    || self.const_of(e).is_none_or(|ci| {
                        let c = &self.prog.consts[ci as usize];
                        c.stat.is_some() || c.ty != t
                    }));
        }
        if !matches!(e, Expr::Lit(..) | Expr::Cast(..) | Expr::Unary(..) | Expr::Binary(..)) {
            return true;
        }
        self.promote_blocked_at(e, t, depth + 1, in_const)
    }

    /// The literal l (negated when neg) is not of type t, or is past it: the lowering's mismatch or its
    /// overflowing_literals, which a value cut to t would hide (`1000u16` or `1000` for a `u8`). A literal without a
    /// suffix takes an expected integer type it fits
    fn lit_mismatch(&self, l: &str, neg: bool, t: Ty) -> bool {
        let float = matches!(t, Ty::F32 | Ty::F64);
        let past = |t: Ty, d: &str| (neg && !t.signed()) || (self.user_code && !self.prog.allow_overflowing_literals && !self.lit_fits(t, d, neg));
        match lit::lit(l) {
            Some(Lit::Int(i)) => match i.suffix() {
                "" if t.is_int() => past(t, i.base10_digits()),
                "" => true,
                "f32" => t != Ty::F32,
                "f64" => t != Ty::F64,
                s => match Ty::from_suffix(s) {
                    Some(o) => o != t || past(o, i.base10_digits()),
                    None => true,
                },
            },
            Some(Lit::Float(f)) => match f.suffix() {
                "f32" => t != Ty::F32,
                "f64" => t != Ty::F64,
                _ => !float,
            },
            _ if neg => true,
            Some(Lit::Bool(_)) => t != Ty::Bool,
            Some(Lit::Char(_)) => t != Ty::Char,
            Some(Lit::Byte(_)) => t != Ty::U8,
            Some(Lit::Str(_)) => !matches!(t, Ty::Ref(false, Ty::Str)),
            Some(Lit::ByteStr(b)) => !matches!(t, Ty::Ref(false, Ty::Array(Ty::U8, n)) if *n as usize == b.len()) && !matches!(t, Ty::Ref(false, Ty::Slice(Ty::U8))),
            _ => true,
        }
    }

    /// The type e has whatever is expected of it: a suffixed literal's (`1000u16`), what inference gave another
    /// expression; None for a literal without a suffix, which takes the expected type
    pub(super) fn own_ty(&self, e: &Expr) -> Option<Ty> {
        match strip_paren(e) {
            Expr::Lit(l, _) => match lit::lit(l) {
                Some(Lit::Int(i)) => Ty::from_suffix(i.suffix()).or(match i.suffix() {
                    "f32" => Some(Ty::F32),
                    "f64" => Some(Ty::F64),
                    _ => None,
                }),
                Some(Lit::Float(f)) => match f.suffix() {
                    "f32" => Some(Ty::F32),
                    "f64" => Some(Ty::F64),
                    _ => None,
                },
                _ => self.peek(e),
            },
            Expr::Unary(op, x, _) if op == "-" => self.own_ty(x),
            // (a named constant: its declared type)
            c @ Expr::Path(..) if self.const_of(c).is_some() => self.const_of(c).map(|ci| self.prog.consts[ci as usize].ty).filter(|&t| !has_hole(self.prog, t)),
            _ => self.peek(e),
        }
    }

    /// t, or a type a field, an element or a reference of it reaches, needs dropping or has a type parameter (each type
    /// once: a recursive type ends; one of very many parts counts as having one)
    fn drop_or_param_within(&self, t: Ty, seen: &mut Vec<Ty>) -> bool {
        if seen.contains(&t) {
            return false;
        }
        if seen.len() >= 256 {
            return true;
        }
        seen.push(t);
        if self.needs_drop(t) || self.prog.has_param(t) {
            return true;
        }
        match t {
            Ty::Ref(_, i) | Ty::Array(i, _) | Ty::Slice(i) => self.drop_or_param_within(*i, seen),
            Ty::Struct(sid) => {
                let sd = &self.prog.structs[sid as usize];
                sd.fields.iter().any(|f| self.drop_or_param_within(f.1, seen)) || sd.variants.iter().any(|v| v.fields.iter().any(|f| self.drop_or_param_within(f.1, seen)))
            }
            _ => false,
        }
    }

    /// whether the constant expression e is made of parts the constant evaluator reads exactly (literals, struct /
    /// tuple / array / variant constructors, and constants that are such too): only those are promoted
    fn const_pure(&self, e: &Expr, depth: u32) -> bool {
        if depth > 8 {
            return false;
        }
        match e {
            Expr::Lit(..) => is_promotable(self, e),
            Expr::Paren(x) => self.const_pure(x, depth),
            Expr::Unary(op, x, _) => matches!(op.as_str(), "-" | "!") && self.const_pure(x, depth),
            Expr::Binary(op, a, b, _) if promotable_int_op(op) => self.const_pure(a, depth) && self.const_pure(b, depth),
            Expr::Cast(x, t) if promotable_int_cast(t) => self.const_pure(x, depth),
            Expr::Struct(_, fs, rest) => rest.is_none() && fs.iter().all(|f| self.const_pure(&f.1, depth)),
            Expr::Tuple(t) | Expr::Array(t) => t.iter().all(|x| self.const_pure(x, depth)),
            // (`[Tag::EMPTY; 16]`, hashbrown's `static_empty` (`&ALIGNED_TAGS.tags`, borrowed out of the constant): a
            // constant length that evaluates. An overflow in it (`[0; (i8::MAX + 1) as usize]`, E0080) is the lowering's
            // error)
            Expr::Repeat(x, n) => super::const_len(self, n) && self.array_len(n).is_ok() && self.const_pure(x, depth),
            // (inside a named constant's value, a static's address too: `const C: P = P { p: &SOME_STATIC }`)
            Expr::Ref(false, x) => {
                self.const_pure(x, depth)
                    || (depth > 0 && crate::ast_consteval::static_place(self.prog, x).is_some())
            }
            // (a field or an element of such a constant, `&O.s.tags`: borrowed out of the promoted constant, as
            // reference rewrites it, one projection at a time)
            Expr::Field(b, ..) => self.const_pure(b, depth),
            Expr::Index(b, i, _) => !matches!(&**i, Expr::Range(..)) && self.const_pure(b, depth),
            Expr::Call(_, args) => is_promotable(self, e) && args.iter().all(|x| self.const_pure(x, depth)),
            Expr::Path(..) => match self.const_of(e) {
                Some(ci) => {
                    let c = &self.prog.consts[ci as usize];
                    c.stat.is_none() && crate::parse::parse_expr(&c.expr).is_ok_and(|x| self.const_pure(&x, depth + 1))
                }
                None => is_promotable(self, e),
            },
            _ => false,
        }
    }

    /// e is a named constant, or a field or an element of one (`C.tags`, `GRID[1]`)
    fn const_rooted(&self, e: &Expr) -> bool {
        let mut e = strip_paren(e);
        for _ in 0..16 {
            match e {
                Expr::Field(x, ..) | Expr::Index(x, ..) => e = strip_paren(x),
                Expr::Path(..) => return self.const_of(e).is_some(),
                _ => return false,
            }
        }
        false
    }

    fn const_array_element(&self, expr: &Expr, depth: u32) -> bool {
        if depth > 16 {
            return false;
        }
        // A macro can wrap each call in a block. Only peel a single
        // tail expression, preserving the evaluation of any statements.
        if let Expr::Block(None, false, block) = strip_paren(expr)
            && let [crate::parse::Stmt::Expr(tail, false)] = block.stmts.as_slice()
        {
            return self.const_array_element(tail, depth + 1);
        }
        is_promotable(self, expr) || matches!(strip_paren(expr), Expr::Call(function, args)
            if matches!(strip_paren(function), Expr::Path(None, path) if self.prog.const_fn_name(path).is_some())
                && args.iter().all(|arg| self.const_array_element(arg, depth + 1)))
    }

    /// a constant expression's value as static data: a reference to it
    // Macro expansion can wrap an array literal in transparent blocks.
    // Only peel a single tail expression, never locals or statements.
    pub(super) fn array_literal<'a>(&self, mut x: &'a Expr) -> Option<&'a Expr> {
        loop {
            match strip_paren(x) {
                Expr::Block(None, false, b) if let [crate::parse::Stmt::Expr(t, false)] = b.stmts.as_slice() => x = t,
                a @ (Expr::Array(..) | Expr::Repeat(..)) => return Some(a),
                _ => return None,
            }
        }
    }

    pub(super) fn promote(&mut self, rexpr: &Expr, inner_exp: Option<Ty>) -> Option<V> {
        let (dv, t) = self.promote_val(rexpr, inner_exp)?;
        let a = self.data_addr_val(dv).ok()?;
        Some((Some(a), Ty::Ref(false, intern(t))))
    }

    /// promote's value and its type, nothing emitted yet: None when it is not promoted (a part blocks it, the
    /// evaluator does not read it, or it has no bytes)
    /// The generic fns a constant names with a turbofish (`object_drop::<E>` in a field of a struct literal, an
    /// element of a tuple or an array): their instances here, by the path expression's address (promote_val)
    fn promoted_fn_instances(&mut self, e: &Expr) -> Vec<(usize, u32)> {
        let mut out = vec![];
        let mut stack: Vec<&Expr> = vec![e];
        while let Some(x) = stack.pop() {
            match strip_paren(x) {
                Expr::Struct(_, fs, None) => stack.extend(fs.iter().map(|f| &f.1)),
                Expr::Tuple(xs) | Expr::Array(xs) => stack.extend(xs.iter()),
                Expr::Ref(false, y) | Expr::Cast(y, _) => stack.push(y),
                p @ Expr::Path(None, path) if path.segs.last().is_some_and(|s| !s.args.is_empty()) => {
                    let Some(id) = self.prog.fn_by_p(&crate::program::PPath::of(path), self.self_sid) else { continue };
                    let sig0 = self.prog.sigs[id as usize].clone();
                    if !sig0.is_generic() || !(sig0.has_body || sig0.is_extern) {
                        continue;
                    }
                    let tf = &path.segs.last().unwrap().args[..];
                    let Ok(sol) = self.turbofish_sol(&sig0, Some(tf)) else { continue };
                    if sol.iter().any(|s| s.is_none_or(|t| self.prog.has_param(t))) {
                        continue;
                    }
                    let ats: Vec<Ty> = sig0.params.iter().map(|&t| self.prog.partial_subst(t, &sol)).collect();
                    if let Ok((target, sig)) = self.resolve_call(id, &ats, sol, None, SP) {
                        if !sig.is_extern || !(sig.ret.is_agg() || sig.params.iter().any(|p| p.is_agg())) {
                            out.push((p as *const Expr as usize, target));
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// The integer constants generic over an impl's parameters that a constant value names (in a field of a struct
    /// literal, an element of a tuple or an array, an operand): their values in this instance, evaluated with the
    /// parameters bound as the path binds them, by the path expression's address (promote_val)
    fn promoted_const_values(&self, e: &Expr) -> Vec<(usize, i128)> {
        let mut out = vec![];
        let mut stack: Vec<&Expr> = vec![e];
        while let Some(x) = stack.pop() {
            match strip_paren(x) {
                Expr::Struct(_, fs, None) => stack.extend(fs.iter().map(|f| &f.1)),
                Expr::Tuple(xs) | Expr::Array(xs) => stack.extend(xs.iter()),
                Expr::Call(_, xs) => stack.extend(xs.iter()),
                Expr::Ref(false, y) | Expr::Cast(y, _) | Expr::Unary(_, y, _) => stack.push(y),
                Expr::Binary(_, a, b, _) => stack.extend([&**a, &**b]),
                p @ Expr::Path(..) => {
                    let Some(ci) = self.const_of(p) else { continue };
                    let c = &self.prog.consts[ci as usize];
                    if c.stat.is_some() || !c.ty.is_int() || !self.prog.const_generics.get(&ci).is_some_and(|d| d.init_uses_params) {
                        continue;
                    }
                    let Some((_, _, bound)) = self.generic_const_inst(p, ci, None) else { continue };
                    let n = self.prog.const_generics[&ci].params.len();
                    if bound.len() != n || bound.iter().any(|b| self.prog.has_param(b.1)) {
                        continue;
                    }
                    if let Ok(v) = self.prog.const_int_with_params(&c.name, bound) {
                        out.push((p as *const Expr as usize, v));
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// Evaluate the initializer in the impl's environment. Evaluating
    /// the path alone loses Self and the type arguments of function items.
    fn promote_named_aggregate(&mut self, expr: &Expr, ty: Ty) -> Option<(crate::ast_consteval::DataVal, Ty)> {
        if !ty.is_agg() || !matches!(strip_paren(expr), Expr::Path(..)) { return None; }
        let ci = self.pick_const_expr(expr, self.const_of(expr)?, Some(ty));
        let def = &self.prog.consts[ci as usize];
        if def.stat.is_some() || self.promote_blocked(ty) { return None; }
        let init = crate::parse::parse_expr(&def.expr).ok()?;
        let array = matches!(ty, Ty::Array(element, _) if element.is_int() || *element == Ty::Bool);
        if !matches!(init, Expr::Array(_) | Expr::Struct(..) | Expr::Tuple(_))
            && !(array && matches!(init, Expr::Call(..) | Expr::Repeat(..))) { return None; }
        let saved = (self.self_sid, self.env.self_ty);
        let mut params = None;
        if self.prog.const_generics.contains_key(&ci) {
            let (owner, _, mut args) = self.generic_const_inst(expr, ci, Some(ty))?;
            args.extend(self.env.params.iter().cloned());
            params = Some(std::mem::replace(&mut self.env.params, args));
            self.env.self_ty = Some(owner);
            if let Ty::Struct(id) = owner { self.self_sid = Some(id); }
        }
        self.promote_fns = self.promoted_fn_instances(&init);
        self.promote_consts = self.promoted_const_values(&init);
        let value = self.promote_val(&init, Some(ty));
        self.promote_fns.clear();
        self.promote_consts.clear();
        (self.self_sid, self.env.self_ty) = saved;
        if let Some(params) = params { self.env.params = params; }
        value
    }

    /// The static data of a constant that Program::trait_const finds: of its initializer, with the types that Self and
    /// the parameters of the trait and the impl are there
    #[cold]
    fn promote_trait_const(&self, path: &Expr, constant: &crate::program::TraitConst, expected: Option<Ty>) -> Option<(crate::ast_consteval::DataVal, Ty)> {
        let ty = constant.value_ty.or(expected)?;
        let init = crate::ast_consteval::trait_const_value(self.prog, constant)?;
        // (the constant of a type parameter is judged by its type, as rustc does, and so is a value that is not read in
        // parts (`Self::C.a * 2`))
        let generic = !self.env.params.is_empty() || matches!(path, Expr::Path(_, p) if p.segs[0].name == "Self");
        if self.promote_blocked(ty) && (generic || self.promote_blocked_val(&init, ty, 0)) {
            return None;
        }
        let data = crate::ast_consteval::eval(self.prog, &init, ty).ok()?;
        (!data.bytes.is_empty()).then_some((data, ty))
    }

    fn promote_val(&self, rexpr: &Expr, inner_exp: Option<Ty>) -> Option<(crate::ast_consteval::DataVal, Ty)> {
        let path = strip_paren(rexpr);
        if let Some(constant) = self.trait_const_at(path) {
            return self.promote_trait_const(path, &constant, inner_exp);
        }
        let promoted = self.promote_plain_val(rexpr, inner_exp);
        if promoted.is_none() && let Expr::Path(q, p) = path && (q.is_some() || p.segs.len() > 1) {
            let constant = self.prog.any_trait_const_of_path(q.as_deref(), p, &self.env, self.bounds_root())?;
            return self.promote_trait_const(path, &constant, inner_exp);
        }
        promoted
    }

    fn promote_plain_val(&self, rexpr: &Expr, inner_exp: Option<Ty>) -> Option<(crate::ast_consteval::DataVal, Ty)> {
        // (`&1u16`: a suffixed literal is of its suffix's type, whatever is expected or inferred around it)
        let own = match strip_paren(rexpr) {
            Expr::Lit(l, _) => match lit::lit(l) {
                Some(Lit::Int(i)) => Ty::from_suffix(i.suffix()).or(match i.suffix() { "f32" => Some(Ty::F32), "f64" => Some(Ty::F64), _ => None }),
                Some(Lit::Float(f)) => match f.suffix() { "f32" => Some(Ty::F32), "f64" => Some(Ty::F64), _ => None },
                _ => None,
            },
            _ => None,
        };
        let t = own.or_else(|| inner_exp.filter(|t| !matches!(t, Ty::Dyn(_) | Ty::Slice(_) | Ty::Str))).or_else(|| self.peek(rexpr));
        // (an array literal where a slice is expected and inference saw no type for it: a const's value, `const NUMS:
        // &[u32] = &[10, 20]`, lowered at each use. The array of the slice's elements)
        let t = t.or_else(|| match (inner_exp, strip_paren(rexpr)) {
            (Some(Ty::Slice(et)), Expr::Array(xs)) => Some(Ty::Array(et, xs.len() as u32)),
            (Some(Ty::Slice(et)), Expr::Repeat(_, n)) => Some(Ty::Array(et, u32::try_from(self.prog.eval_const(n, 0).ok()?).ok()?)),
            _ => None,
        });
        // The evaluator constructs a trait object's data and vtable
        // from the borrow and the already checked target type.
        let rexpr = match (strip_paren(rexpr), t) {
            (Expr::Cast(source, _), Some(Ty::Ref(false, Ty::Dyn(_))))
                if matches!(strip_paren(source), Expr::Ref(false, _)) => strip_paren(source),
            _ => rexpr,
        };
        // The instance tables use the original nodes' addresses. A
        // primitive array can be evaluated after substitution when it
        // carries no such paths, including an impl's associated array.
        let plain_array = matches!(t, Some(Ty::Array(element, _)) if element.is_int() || *element == Ty::Bool)
            && self.promote_consts.is_empty() && self.promote_fns.is_empty()
            && matches!(strip_paren(rexpr), Expr::Array(_) | Expr::Repeat(..) | Expr::Call(..));
        let instantiated = if !self.env.params.is_empty() && (plain_array || t.is_some_and(Ty::is_int)
            && matches!(strip_paren(rexpr), Expr::Binary(..) | Expr::Unary(..) | Expr::Path(..) | Expr::Cast(..)))
        {
            self.prog.instantiate_const_operands(self.root, rexpr, &self.env)
        } else { None };
        let rexpr = instantiated.as_ref().unwrap_or(rexpr);
        let t = t.filter(|&t| !self.promote_blocked_val(rexpr, t, 0))?;
        // Query the layout with the current instance's type arguments.
        // The standalone evaluator has no substitution for a generic T.
        let dv = if t == Ty::Usize && let Expr::Call(f, args) = strip_paren(rexpr)
            && args.is_empty() && let Expr::Path(None, p) = &**f
            && borrowck::promotable_layout_query(self.prog, p)
        {
            let method = p.segs.last()?;
            let GArg::Ty(ty) = method.args.first()? else { return None };
            let (size, align) = self.queried_layout(ty).ok()?;
            let value = if method.name == "size_of" { size } else { u64::from(align) };
            crate::ast_consteval::eval_src(self.prog, &value.to_string(), t).ok()?
        } else if self.promote_fns.is_empty() && self.promote_consts.is_empty() {
            crate::ast_consteval::eval(self.prog, rexpr, t).ok().or_else(|| {
                if !self.const_initializer || !matches!(t, Ty::Array(..)) { return None; }
                let Ty::Struct(owner) = self.env.self_ty? else { return None };
                crate::ast_consteval::eval_impl_array(self.prog, rexpr, t, owner).ok()
            })?
        } else {
            crate::ast_consteval::eval_with_instances(self.prog, rexpr, t, self.promote_fns.clone(), self.promote_consts.clone()).ok()?
        };
        // (what it points to is static data too: a string's bytes, the elements of a `&[..]` in it, the fns, statics
        // and vtables it names (Cx::data_addr_val))
        if dv.bytes.is_empty() {
            return None;
        }
        Some((dv, t))
    }

    /// The point lowered up to now (lower_rollback)
    fn lower_mark(&self) -> LowerMark {
        LowerMark {
            b: self.b.mark(),
            lens: self.lower_lens(),
            checked: (self.checked.0, self.checked.1.len()),
            dst_hint: self.dst_hint,
            pending_pair: self.pending_pair,
            index_panic_block: self.index_panic_block,
            last_scrut: self.last_scrut,
        }
    }

    /// The lengths of what lowering adds to that a rollback does not take back: drops scheduled, drop flags, the
    /// borrow check's locals, loans and events ..
    fn lower_lens(&self) -> [usize; 14] {
        [
            self.owned.len(),
            self.temps.len(),
            self.late_flags.len(),
            self.parts.len(),
            self.hoisted.len(),
            self.gen_lets.len(),
            self.loop_bounds.len(),
            self.pat_moved.len(),
            self.pat_vars.len(),
            self.known_var.len(),
            self.bk.locals.len(),
            self.bk.by_loc.len(),
            self.bk.loans.len(),
            self.bk.evs.len() + self.bk.edges.len(),
        ]
    }

    /// Forgets what was lowered since the mark, the instructions and stack slots of a value that is promoted to
    /// static data instead (a `[1u8; 10_000_000]` is not built in the frame), when nothing else lowering keeps
    /// refers to it: none of lower_lens grew. Otherwise the lowered code stays, unused. Whether it was forgotten
    fn lower_rollback(&mut self, mk: LowerMark) -> bool {
        if self.lower_lens() != mk.lens || self.checked.0 != mk.checked.0 {
            return false;
        }
        let (nv, nf) = (mk.b.n_values() as u32, mk.b.n_funcs() as u32);
        self.b.rollback(mk.b);
        self.fresh.retain(|&v, _| v < nv);
        self.frefs.retain(|_, f| f.0 < nf);
        self.checked.1.truncate(mk.checked.1);
        self.dst_hint = mk.dst_hint;
        self.pending_pair = mk.pending_pair;
        self.index_panic_block = mk.index_panic_block;
        self.last_scrut = mk.last_scrut;
        true
    }

    /// A borrow guard (`Ref<T>` / `RefMut<T>` / `MutexGuard<T>` / RwLock's): (its struct, T, whether it derefs mutably)
    pub(crate) fn guard_of(&self, t: Ty) -> Option<(u32, Ty, bool)> {
        let Ty::Struct(sid) = t else { return None };
        if !matches!(self.prog.structs[self.prog.base_of(sid) as usize].name.as_str(), "Ref" | "RefMut" | "MutexGuard" | "RwLockReadGuard" | "RwLockWriteGuard" | "PeekMut") {
            return None;
        }
        let target = *self.prog.structs[sid as usize].args.first()?;
        Some((sid, target, self.prog.std_method(sid, "deref_mut").is_some()))
    }

    /// A RefCell, or a reference / Box / Rc / Arc to one (what `c.borrow()` reaches by auto-deref)
    pub(crate) fn is_refcell(&self, t: Ty) -> bool {
        let mut t = t;
        for _ in 0..8 {
            t = match t {
                Ty::Ref(_, i) | Ty::Box(i) => *i,
                Ty::Struct(sid) => match self.prog.structs[self.prog.base_of(sid) as usize].name.as_str() {
                    "RefCell" => return true,
                    "Rc" | "Arc" => match self.prog.structs[sid as usize].args.first() {
                        Some(&a) => a,
                        None => return false,
                    },
                    _ => return false,
                },
                _ => return false,
            };
        }
        false
    }

    /// `&g` (g: Ref<T> / RefMut<T> / MutexGuard<T>) where a reference to T, or the slice / str of a Vec / String T, is
    /// expected: the expression to use instead (`&*g`, `&(*g)[..]`, `(*g).as_str()`). None when no coercion applies
    /// (a `&dyn Trait` is expected, or a reference to the guard itself)
    pub(crate) fn guard_coercion(&self, x: &Expr, written_mut: bool, expected: Option<Ty>) -> Option<Expr> {
        let Some(Ty::Ref(wm, want)) = expected else { return None };
        // (`&g` where a `&mut T` is expected: no coercion makes a shared borrow of the guard mutable (E0308))
        if wm && !written_mut {
            return None;
        }
        let (sid, target, _) = self.guard_of(self.peek(x)?)?;
        if *want == Ty::Struct(sid) || matches!(want, Ty::Dyn(_)) || self.prog.has_param(*want) {
            return None;
        }
        let inner = Expr::Paren(Box::new(Expr::Unary("*".into(), Box::new(x.clone()), Default::default())));
        let tname = match target {
            Ty::Struct(t) => self.prog.structs[self.prog.base_of(t) as usize].name.clone(),
            _ => String::new(),
        };
        Some(match want {
            w if *w == target => Expr::Ref(wm, Box::new(inner)),
            Ty::Slice(_) if tname == "Vec" => Expr::Ref(wm, Box::new(Expr::Index(Box::new(inner), Box::new(Expr::Range(None, None, false)), Default::default()))),
            Ty::Str if tname == "String" => self.string_text(inner, wm),
            _ => return None,
        })
    }

    /// Borrow an evaluated place. Method receivers can include an effectful projection.
    pub(crate) fn borrow_resolved_place(&mut self, rexpr: &Expr, pl: Place, m: bool, expected: Option<Ty>) -> R<V> {
        // (`&mut x as *mut _` / coerced to a raw pointer: not a loan)
        if !matches!(expected, Some(Ty::Ptr(..))) {
            self.bk_borrow(rexpr, m, err_pos(rexpr));
            // (`&*Box::new(1)`: a borrow of what a temporary owns, which goes away with it (E0716))
            // (not `&*p.as_ptr()` / `&*f()` of a raw pointer or a reference: what it points to is not the
            // temporary's (hashlink's `&*(*self.values.as_ptr()).links.value.prev.as_ptr()`))
            // (nor `&**f()` through an overloaded deref of the referent, addr2line's `&**arena_mmap.alloc(mmap)`)
            let mut through_ptr = false;
            let mut base = strip_paren(rexpr);
            while let (false, Expr::Unary(_, x, _) | Expr::Field(x, ..) | Expr::Index(x, ..)) = (through_ptr, base) {
                through_ptr = matches!(self.peek(x), Some(Ty::Ptr(..) | Ty::Ref(..)));
                base = strip_paren(x);
            }
            if matches!(strip_paren(rexpr), Expr::Unary(op, _, _) if op == "*") && self.bk_place(rexpr).is_none() && !through_ptr {
                self.bk_temp_borrow(rexpr, m, pl.ty());
            } else if let Some(t) = self.temp_root(rexpr).and_then(|r| self.peek(r)).filter(|_| self.bk_on() && self.bk_place(rexpr).is_none()) {
                // (`&f().0`, `&x.borrow().1`: a borrow of a place in a temporary, which goes away with it)
                self.bk_temp_borrow(rexpr, m, t);
            }
        }
        self.borrow_place_value(rexpr, pl, m, expected)
    }

    /// The value of a borrow of the place pl (borrow_resolved_place), with no borrow check events
    fn borrow_place_value(&mut self, rexpr: &Expr, pl: Place, m: bool, expected: Option<Ty>) -> R<V> {
        match pl {
            // `&mut v[i]` (v: Vec<Box<T>>) in a `&mut T` position: points to the Box's contents (deref coercion)
            Place::Mem(a, o, Ty::Box(x)) if matches!(expected, Some(Ty::Ref(_, e)) if *e == *x) && !x.is_unsized() => {
                let p = self.load_pointer_word(a, o);
                Ok((Some(p), Ty::Ref(m, x)))
            }
            Place::Mem(a, o, t) => Ok((Some(self.addr_plus(a, o)), Ty::Ref(m, intern(t)))),
            Place::Zst(t) => {
                let a = self.temp(t);
                Ok((Some(a), Ty::Ref(m, intern(t))))
            }
            // (a value in a register: a const read as a place (`assert_eq!(B, 3)` borrows `B`) or a local the
            // address-taken scan did not see: borrow a copy in a temporary)
            Place::Var(v, t) if !matches!(rexpr, Expr::Path(_, p) if ident_of(p).is_some_and(|n| self.lookup(n).is_some()) && m) => {
                let val = self.b.use_var(v);
                let a = self.temp(t);
                self.b.ins().store(mf(), val, a, 0);
                Ok((Some(a), Ty::Ref(m, intern(t))))
            }
            Place::Var(..) => err(SP, "internal: borrowed local is not in memory"),
        }
    }

    pub(crate) fn check_packed_reference(&self, rexpr: &Expr, ty: Ty) -> R<()> {
        if self.user_code && !self.prog.packed.is_empty()
            && let Some((align, union)) = self.packed_place_alignment(rexpr)
            && self.prog.size_align(ty).1 > align
        {
            let kind = if union { "union" } else { "struct" };
            return err(expr_start(rexpr), format!("reference to field of packed {kind} is unaligned (E0793)"));
        }
        Ok(())
    }

    /// The alignment cap on a projected field or array element. Dereferencing a pointer starts a new place.
    #[cold]
    fn packed_place_alignment(&self, expr: &Expr) -> Option<(u32, bool)> {
        let (base, field) = match strip_paren(expr) {
            Expr::Field(base, ..) => (base, true),
            Expr::Index(base, ..) => (base, false),
            _ => return None,
        };
        let mut ty = self.peek_or_static(base)?;
        let mut indirect = false;
        while let Ty::Ref(_, inner) | Ty::Box(inner) = ty {
            ty = *inner;
            indirect = true;
        }
        let inherited = (!indirect).then(|| self.packed_place_alignment(base)).flatten();
        if !field {
            return if matches!(ty, Ty::Array(..) | Ty::Slice(_)) { inherited } else { None };
        }
        let own = match ty {
            Ty::Struct(id) => {
                let name = &self.prog.structs[self.prog.base_of(id) as usize].name;
                self.prog.packed.get(name).map(|&align| (align, self.prog.unions.contains(name)))
            }
            _ => None,
        };
        match (own, inherited) {
            (Some(own), Some(parent)) => Some(if own.0 <= parent.0 { own } else { parent }),
            (own, parent) => own.or(parent),
        }
    }

    pub(crate) fn reference(&mut self, e: &Expr, expected: Option<Ty>) -> R<V> {
        let Expr::Ref(m, rexpr) = e else { return err(SP, "internal: expected a reference") };
        // At a coercion site, &obj.field where field already holds the
        // required shared reference reads that pointer. Its slot need not
        // stay borrowed through a concurrent &mut self method call.
        if !*m && !self.bk.exp_hint && let Some(want @ Ty::Ref(false, _)) = expected
            && matches!(strip_paren(rexpr), Expr::Field(..))
            && self.peek(rexpr) == Some(want)
        {
            return self.expr(rexpr, Some(want));
        }
        // The item-to-pointer coercion must take place before borrowing.
        // A reference to the zero-sized item has no function pointer slot.
        if self.user_code && !self.bk.exp_hint && let Some(want @ Ty::Ref(_, Ty::Fn(_))) = expected
            && matches!(strip_paren(rexpr), Expr::Path(..))
            && let Some(id) = self.fn_item(strip_paren(rexpr))
        {
            let name = &self.prog.names[id as usize];
            return err(expr_start(rexpr), format!("mismatched types: expected `{}`, found a reference to fn item `{name}` (E0308)", self.prog.tn(want)));
        }
        let m = *m;
        // (`&RawWakerVTable::new(clone, wake, wake_by_ref, drop)`, which std marks `#[rustc_promotable]`: a `&'static
        // RawWakerVTable` (tokio's `waker_vtable::<W>()`), as the prelude's struct literal of the four fns is)
        if let Expr::Call(f, args) = strip_paren(rexpr)
            && !m
            && args.len() == 4
            && matches!(strip_paren(f), Expr::Path(None, p) if borrowck::rustc_promotable_call(p))
            && self.prog.struct_index.contains_key("RawWakerVTable")
        {
            let Expr::Path(_, p) = path_expr("RawWakerVTable") else { unreachable!() };
            let fs = ["clone", "wake", "wake_by_ref", "drop"].iter().zip(args).map(|(n, a)| (n.to_string(), a.clone())).collect();
            let lit = self.keep_expr(Expr::Ref(false, Box::new(Expr::Struct(p, fs, None))));
            return self.reference(lit, expected);
        }
        if m && !self.known_var.is_empty() {
            self.forget_variant(rexpr);
        }
        // (`&(42,).0` / `&NUMS[i]`: a field or an element of a constant is borrowed out of the constant promoted to
        // static data, `&(*&B).f` / `&(*&B)[i]`, so the reference outlives the function)
        // (`&CONST`: the constant's own static data, not a copy in this frame)
        if !m && matches!(strip_paren(rexpr), Expr::Path(..))
            && let Some(constant) = self.const_of(strip_paren(rexpr)).map(|id| &self.prog.consts[id as usize])
            && (self.const_pure(strip_paren(rexpr), 0) || (constant.stat.is_none()
                && matches!(constant.ty, Ty::Struct(id) if self.std_struct_name(id) == "RawWakerVTable")))
        {
            let inner_exp = match expected {
                Some(Ty::Ref(_, i)) if !matches!(i, Ty::Dyn(_) | Ty::Slice(_) | Ty::Str) => Some(*i),
                _ => None,
            };
            if let Some(r) = self.promote(strip_paren(rexpr), inner_exp) {
                return Ok(r);
            }
        }
        // (`&X` of a `const X: S = S::styled();`, whose value a const fn's call gives: the constant evaluated into
        // static data too where the evaluator reads it, as rustc promotes a named constant (clap's `&STYLES` of
        // `impl Default for &'_ Styles`), not a copy in this frame that the reference outlives)
        if !m && matches!(strip_paren(rexpr), Expr::Path(..))
            && self.const_of(strip_paren(rexpr)).is_some_and(|id| self.prog.consts[id as usize].stat.is_none())
            && !self.const_pure(strip_paren(rexpr), 0)
        {
            let inner_exp = match expected {
                Some(Ty::Ref(_, i)) if !matches!(i, Ty::Dyn(_) | Ty::Slice(_) | Ty::Str) => Some(*i),
                _ => None,
            };
            if let Some(r) = self.promote(strip_paren(rexpr), inner_exp) {
                return Ok(r);
            }
        }
        let plain = |cx: &Self, b: &Expr| cx.peek(b).is_some_and(|t| !cx.promote_blocked_val(b, t, 0));
        if !m {
            let promoted = |b: &Expr| Box::new(Expr::Paren(Box::new(Expr::Unary("*".into(), Box::new(Expr::Ref(false, Box::new(b.clone()))), Default::default()))));
            let re = match strip_paren(rexpr) {
                Expr::Field(b, f, sp) if !matches!(strip_paren(b), Expr::Unary(..)) && self.const_pure(b, 0) && plain(self, b) => Some(Expr::Field(promoted(b), f.clone(), *sp)),
                // (`&C.tags[2..]` too, of a named constant: the slice of the promoted constant's elements. Not of a
                // literal, `&[][..]`, whose element type the slice expected gives below)
                Expr::Index(b, i, sp)
                    if !matches!(strip_paren(b), Expr::Unary(..)) && (!matches!(&**i, Expr::Range(..)) || self.const_rooted(b)) && self.const_pure(b, 0) && plain(self, b) =>
                {
                    Some(Expr::Index(promoted(b), i.clone(), *sp))
                }
                _ => None,
            };
            if let Some(re) = re {
                let ne = self.keep_expr(Expr::Ref(false, Box::new(re)));
                return self.expr(ne, expected);
            }
            if let Expr::Path(None, p) = strip_paren(rexpr)
                && let Some(ty) = promotable_int_const(p)
                && let Some(reference) = self.promote(rexpr, Some(ty))
            {
                return Ok(reference);
            }
        }
        // `&*x` / `&mut *x` with x a fat pointer (`&[T]`, `&str`, `Box<dyn Tr>` ..): the reborrow is x's value itself
        if let Expr::Unary(op, inner, _) = strip_paren(rexpr) {
            if op == "*" {
                if let Some(it) = self.peek(inner).filter(|t| t.is_fat() && matches!(t, Ty::Ref(..) | Ty::Box(_))) {
                    let pointee = match it {
                        Ty::Ref(_, p) | Ty::Box(p) => *p,
                        _ => unreachable!(),
                    };
                    let (v, _) = self.read_no_move(inner)?;
                    // (of a Box: a borrow of what the box owns, as `&*b` of a `Box<T>` (E0505 when b is moved while
                    // it lives, E0515 when it is returned))
                    // (a method call's auto-ref (`b.iter_mut()`) is made with no position: the box's)
                    // (and of a `&mut [T]`: a reborrow of what it reaches, as that of a `&mut T`)
                    if matches!(it, Ty::Box(_) | Ty::Ref(true, _)) && !matches!(expected, Some(Ty::Ptr(..))) {
                        let sp = err_pos(rexpr);
                        self.bk_borrow(rexpr, m, if sp.line == 0 { err_pos(inner) } else { sp });
                    }
                    return Ok((v, Ty::Ref(m, intern(pointee))));
                }
            }
        }
        // (`&[][..]` where a `&[T]` is expected, form_urlencoded's `split.next().unwrap_or(&[][..])`: the empty array
        // takes the slice's element type, as `&[]` there does)
        if let (Expr::Index(b, ix, _), Some(Ty::Ref(_, Ty::Slice(_)))) = (strip_paren(rexpr), expected) {
            if matches!(strip_paren(b), Expr::Array(xs) if xs.is_empty()) && matches!(&**ix, Expr::Range(None, None, false)) {
                let ne: &Expr = self.keep_expr(Expr::Ref(m, b.clone()));
                // (a slice, as the index gives, not the array's reference that the expected slice coerces: of a shared
                // `&[][..]` where a `&mut [T]` is expected too, rav1e's `if .. { luma_ac(..) } else { [].as_slice() }`
                // with the `&mut [i16]` arm first, which the arms' join makes a `&[i16]`)
                let (v, t) = self.expr(ne, expected)?;
                if let (Some(v), Ty::Ref(r, Ty::Array(el, n))) = (v, t) {
                    return Ok((Some(self.make_fat(v, *n as i64)), Ty::Ref(r, intern(Ty::Slice(*el)))));
                }
                return Ok((v, t));
            }
        }
        // `&a[lo..hi]` → slice (fat pointer)
        if let Expr::Index(b, ix, _) = strip_paren(rexpr) {
            // (not of a struct with an `Index` of its own for the range, `impl Index<RangeFrom<usize>> for W` or
            // smallvec's `impl<A: Array, I: SliceIndex<[A::Item]>> Index<I> for SmallVec<A>`: the place below, its
            // `index` / `index_mut`)
            if let Some(key) = self.own_range_index_key(ix)
                && let Some(mut recv_ty) = self.peek(b)
                && let Ty::Struct(sid) = self.strip_refs(recv_ty)
                && self.vec_fields(sid).is_none()
                && let Some((index, _, out)) = self.prog.index_method(recv_ty, key, "index")
                && !self.prog.has_param(out)
            {
                let method = if m {
                    self.prog.index_method(recv_ty, key, "index_mut").map(|(id, _, _)| id)
                        .ok_or_else(|| "cannot mutably index this value: the range has no applicable IndexMut implementation".to_string())?
                } else {
                    index
                };
                let mut recv = b.clone();
                while let Ty::Ref(_, inner) = recv_ty {
                    recv = Box::new(Expr::Unary("*".to_string(), recv, Default::default()));
                    recv_ty = *inner;
                }
                let recv = self.keep_expr(Expr::Ref(m, recv));
                self.lets.insert(&**ix as *const Expr as usize, key);
                let previous = self.keep_overload.replace(Some(method));
                let result = self.call_fn_mode(method, None, &[recv, ix], None, expected.filter(|t| matches!(t, Ty::Ref(..))), err_pos(rexpr), None, true, None, None, None);
                self.keep_overload.set(previous);
                return result;
            }
            if matches!(&**ix, Expr::Range(..)) || self.builtin_bound_pair_index(b, ix) {
                let r = self.slice_range(b, ix, m)?;
                // (a borrow of the elements: `&mut x[1..3]` with x: &[T] is E0596, and it conflicts as `&mut x[1]`)
                self.bk_borrow(rexpr, m, err_pos(rexpr));
                // (`&f().0[..]`: of a temporary's elements)
                if let Some(t) = self.temp_root(rexpr).and_then(|r| self.peek(r)).filter(|_| self.bk_on() && self.bk_place(rexpr).is_none()) {
                    self.bk_temp_borrow(rexpr, m, t);
                }
                return Ok(r);
            }
        }
        let fn_item = matches!(&**rexpr, Expr::Path(..) if self.fn_item(rexpr).is_some());
        // (names of variants and consts, like `&None`, are temporaries, not places)
        let not_var = |e: &Expr| {
            matches!(e, Expr::Path(_, p) if ident_of(p).is_some_and(|n| {
                self.lookup(n).is_none() && !self.prog.const_index.contains_key(n)
            }))
        };
        let inner = match &**rexpr {
            Expr::Paren(p) => &**p,
            e => e,
        };
        let nonlocal_path = not_var(inner);
        if is_place_expr(rexpr) && !fn_item && !nonlocal_path {
            // (`&**s` with `s: &&T`, or a place through both derefs (`&s.f`, `&(**s).f[0]`): what the reborrow holds
            // is what bk_borrow copies out of `*s`, not all s holds, which reading s gives)
            let shr_root = if self.bk_on() && self.bk.level >= 2 {
                self.bk_place(rexpr)
                    .filter(|(p, _)| {
                        matches!(p.proj.first(), Some(borrowck::Proj::Deref(_) | borrowck::Proj::Shr))
                            && matches!(p.proj.get(1), Some(borrowck::Proj::Deref(_) | borrowck::Proj::Shr))
                            && matches!(self.bk.locals[p.local as usize].ty, Ty::Ref(_, Ty::Ref(false, _)))
                    })
                    .map(|(p, _)| p.local)
            } else {
                None
            };
            // Evaluating the address of an owned field reads that place, but the reference does not carry loans
            // from other fields of its root if the target itself holds no references.
            let read_src_to_skip = shr_root.or_else(|| {
                if self.bk_on() && matches!(strip_paren(rexpr), Expr::Field(..)) {
                    let (p, ty) = self.bk_place(rexpr)?;
                    if self.bk.locals[p.local as usize].refs && self.bk_owned_field_without_references(&p, ty) {
                        return Some(p.local);
                    }
                }
                None
            });
            if read_src_to_skip.is_some() {
                self.bk_frame();
            }
            let pm = std::mem::replace(&mut self.bk.place_mut, m);
            // (a shared borrow of an index, `&g[0]`, reads it: a program's Index (index_read))
            let ir = if !m && matches!(strip_paren(rexpr), Expr::Index(..)) {
                Some(std::mem::replace(&mut self.index_read, strip_paren(rexpr) as *const Expr as usize))
            } else {
                None
            };
            let pointee = match expected {
                Some(Ty::Ref(_, inner)) => Some(*inner),
                _ => None,
            };
            let pl = self.place_as(rexpr, pointee);
            if let Some(ir) = ir {
                self.index_read = ir;
            }
            self.bk.place_mut = pm;
            if let Some(l) = read_src_to_skip {
                for s in self.bk.frames.pop().unwrap_or_default() {
                    if s != borrowck::Src::Local(l) {
                        self.bk.src(s);
                    }
                }
            }
            let pl = pl?;
            if self.raw_ref == 0 {
                self.check_packed_reference(rexpr, pl.ty())?;
            }
            // (`&a` of a reference `a: &T` (or `&&T` ..) where a `&T` is expected (a deref coercion, also as a result): the
            // pointer a holds, a reborrow of `*a` (`**a` ..), not a borrow of the local a)
            if let (Some(Ty::Ref(_, want)), Ty::Ref(..)) = (expected, pl.ty()) {
                // (the derefs to a `&T` (`&mut T` when one is taken), as far as a few)
                let (mut t, mut n, mut muts) = (pl.ty(), 0usize, true);
                // The inner &String is reborrowed before the final
                // coercion to &str. Borrowing the binding itself would
                // incorrectly limit the result to the local scope.
                let string = |ty: Ty| matches!(expected, Some(Ty::Ref(false, Ty::Str))) && !m
                    && matches!(ty, Ty::Struct(sid) if self.std_struct_name(sid) == "String");
                // (a `Vec<E>` where a `&[E]` is (`&w` of `w: &Vec<u8>` returned as a `&[u8]`): a reborrow of `*w` too, its
                // value coerced at its site)
                let vec_slice = |ty: Ty| !m && matches!((ty, *want), (Ty::Struct(sid), Ty::Slice(e))
                    if self.std_struct_name(sid) == "Vec" && self.prog.structs[sid as usize].args.first() == Some(e));
                while let Ty::Ref(rm, i) = t {
                    muts &= rm;
                    if *i == *want || string(*i) || vec_slice(*i) || n > 4 {
                        break;
                    }
                    t = *i;
                    n += 1;
                }
                let thin = !matches!(want, Ty::Str | Ty::Slice(_) | Ty::Dyn(_));
                // (an unsized `&U` the same way, of a local that is a shared `&U` itself (`Some(&buf)` with `buf: &[u8]`,
                // yasna's `Contents::Primitive(&buf)`), and a `&Vec<E>` where a `&[E]` is: a reborrow of `*buf`, which
                // outlives the local buf and holds what buf holds (Bk::coerced_refs), while the value is the borrow of the
                // place as before, which its site coerces. Through a `&mut` (`&w` of `w: &mut [u8]`) the reborrow needs
                // the borrow of w itself, as rustc has it)
                if !m && n == 0 && (!thin && matches!(t, Ty::Ref(_, i) if *i == *want) || matches!(t, Ty::Ref(_, i) if vec_slice(*i)))
                    && matches!(pl, Place::Mem(..) | Place::Var(..))
                    && self.bk_on() && self.bk_shared_path(pl.ty(), n)
                {
                    let sp = crate::parse::Span { start: expr_start(rexpr), at: expr_start(rexpr) };
                    let mut star: &Expr = rexpr;
                    for _ in 0..=n {
                        star = self.keep_expr(Expr::Unary("*".into(), Box::new(star.clone()), sp));
                    }
                    let n0 = self.bk.loans.len();
                    self.bk_borrow(star, false, err_pos(rexpr));
                    if self.bk.loans.len() > n0 {
                        self.bk.loan_of.insert(&**rexpr as *const Expr as usize, n0 as u32);
                    }
                    self.bk.coerced_refs.insert(&**rexpr as *const Expr as usize, ());
                    if self.rg_on() || self.rg.eligible {
                        self.rg.coerced.push((e as *const Expr as usize, n));
                    }
                    return self.borrow_place_value(rexpr, pl, m, expected);
                }
                if matches!(t, Ty::Ref(_, i) if *i == *want && thin || string(*i)) && (muts || !m) && matches!(pl, Place::Mem(..) | Place::Var(..)) {
                    let sp = crate::parse::Span { start: expr_start(rexpr), at: expr_start(rexpr) };
                    let mut star: &Expr = rexpr;
                    for _ in 0..=n {
                        star = self.keep_expr(Expr::Unary("*".into(), Box::new(star.clone()), sp));
                    }
                    // (`&mut a` is a mutable borrow of the local a, which needs it `mut` (E0596 of `test(&mut x)` with
                    // `ref mut x`), and what it reborrows through it lives no longer than that borrow: as before)
                    if m {
                        self.bk_borrow(rexpr, true, err_pos(rexpr));
                    } else {
                        let n0 = self.bk.loans.len();
                        self.bk_borrow(star, m, err_pos(rexpr));
                        if self.bk.loans.len() > n0 {
                            self.bk.loan_of.insert(&**rexpr as *const Expr as usize, n0 as u32);
                        }
                    }
                    let mut v = match pl {
                        Place::Mem(a, o, _) => self.load_pointer_word(a, o),
                        Place::Var(v, _) => self.b.use_var(v),
                        _ => unreachable!(),
                    };
                    for _ in 0..n {
                        v = self.load_pointer_word(v, 0);
                    }
                    if !m && (self.rg_on() || self.rg.eligible) {
                        self.rg.coerced.push((e as *const Expr as usize, n));
                    }
                    if !thin {
                        return Ok(self.deref_coerce(Some(v), t, Ty::Ref(false, want)));
                    }
                    return Ok((Some(v), Ty::Ref(m, want)));
                }
            }
            return self.borrow_resolved_place(rexpr, pl, m, expected);
        }
        // A reference to a temporary: put it in a temporary area and take its address
        let inner_exp = match expected {
            // Infer the element type before deref-coercing a borrowed Vec temporary to a slice.
            Some(Ty::Ref(_, Ty::Slice(element))) if matches!(strip_paren(rexpr), Expr::Call(f, _)
                if matches!(strip_paren(f), Expr::Path(None, p) if matches!(p.segs.as_slice(),
                    [.., owner, method] if owner.name == "Vec" && owner.args.is_empty() && matches!(method.name.as_str(), "new" | "with_capacity"))))
                && let Some(&base) = self.prog.struct_index.get("Vec")
                && self.prog.is_prelude_struct(base) =>
            {
                Some(Ty::Struct(self.prog.instantiate(base, vec![**element])?))
            }
            // (`f(&3)` with `f(x: *const isize)`: the pointee too, for the coercion to the raw pointer)
            // (not a pointer to a pointer: `&mut &mut x` is not `*mut *mut T`)
            Some(Ty::Ref(_, i)) => Some(*i),
            Some(Ty::Ptr(_, i)) if !matches!(i, Ty::Ptr(..) | Ty::Ref(..)) => Some(*i),
            _ => None,
        };
        // (a tuple of literals where zustc expects a struct of as many fields, `r.partial_cmp(&(1, 4))` of an `impl
        // PartialOrd<(i32, i32)> for Ver`: written as that struct, each literal checked against its field's type, as
        // main does (probes ord_cross, promote_tuple_const_for_struct); the lowering would reject it against that
        // struct)
        if !m {
            if let (Expr::Tuple(xs), Some(Ty::Struct(s))) = (strip_paren(rexpr), inner_exp) {
                let sd = &self.prog.structs[s as usize];
                let lit = |x: &Expr| match strip_paren(x) {
                    Expr::Lit(..) => true,
                    Expr::Unary(op, y, _) => op == "-" && matches!(strip_paren(y), Expr::Lit(..)),
                    _ => false,
                };
                if !sd.is_enum && !self.prog.is_tuple(s) && sd.fields.len() == xs.len() && xs.iter().all(lit) {
                    if let Some(r) = self.promote(rexpr, inner_exp) {
                        return Ok(r);
                    }
                }
            }
        }
        // An explicit const block may borrow an array built by const function calls.
        // Its elements must be evaluated into static data when the borrow escapes the block.
        let const_array = self.const_initializer && matches!(strip_paren(rexpr), Expr::Array(elements)
            if elements.iter().all(|element| self.const_array_element(element, 0)));
        let literal = self.array_literal(rexpr).unwrap_or(rexpr);
        let mark = (!m && (const_array || is_promotable(self, literal))).then(|| self.lower_mark());
        // (the instances of the generic fns it names by a turbofish, for the promoted data: `&Vtable { drop:
        // object_drop::<E> }` in a generic fn, anyhow's ErrorVTable)
        let promote_fns = if mark.is_some() { self.promoted_fn_instances(rexpr) } else { vec![] };
        // (and the values of the generic constants it names, as this instance binds their parameters: `&Vtable {
        // trailer_offset: OffsetHelper::<T, S>::TRAILER_OFFSET }`, tokio's task vtable)
        let promote_consts = if mark.is_some() && !self.prog.const_generics.is_empty() { self.promoted_const_values(rexpr) } else { vec![] };
        let inferred = self.bk.exp_hint;
        let shared_call = !m && matches!(expected, Some(Ty::Ref(false, _)))
            && matches!(strip_paren(rexpr), Expr::Call(..) | Expr::MethodCall(..));
        // An outer borrow can disappear in a deref coercion. Any temporary
        // the call itself borrows still ends at the end of the statement.
        let direct = self.bk.direct.len();
        if shared_call && self.bk_on() && self.bk.level >= 2
            && !matches!(strip_paren(rexpr), Expr::Call(f, _) if borrowck::is_ctor_path(self.prog, f))
        {
            borrowck::direct_temps(self.prog, rexpr, &mut self.bk.direct);
        }
        // (`&X::format` and `&<X as Tr>::format`, the fn item of a type's, not a constant: static data too)
        let member = !m && mark.is_none() && matches!(strip_paren(rexpr), Expr::Path(q, p) if (q.is_some() || p.segs.len() > 1)
            && p.segs.last().is_some_and(|member| !member.name.starts_with(|c: char| c.is_ascii_uppercase())));
        let member = member.then(|| {
            self.fn_value_id = None;
            self.lower_mark()
        });
        let result = self.expr(rexpr, inner_exp);
        self.bk.direct.truncate(direct);
        let (v, t) = result?;
        // An await desugars to a block. A sized expectation on a
        // borrowed block applies to its result before borrowing, so a
        // deref coercion of the outer reference cannot rescue the tail.
        // Unsized pointees still allow &Vec<T> to coerce to &[T].
        if self.user_code && !inferred
            && let Some(Ty::Ref(_, want)) = expected
            && !self.prog.maybe_unsized(*want) && !self.prog.has_param(*want)
            && matches!(t, Ty::Box(inner) | Ty::Ref(_, inner) if inner == want)
            && (matches!(strip_paren(rexpr), Expr::Unary(op, ..) if op == "await")
                || matches!(strip_paren(rexpr), Expr::Block(..)))
        {
            return err(expr_start(rexpr), format!("mismatched types: expected `{}`, found `{}` (E0308)", self.prog.tn(*want), self.prog.tn(t)));
        }
        if t == Ty::Never {
            if self.user_code && expected == Some(Ty::Unit) {
                return err(expr_start(rexpr), "mismatched types: expected `()`, found `&_` (E0308)");
            }
            return Ok((None, Ty::Never));
        }
        // When a shared borrow of a call result is coerced back to the
        // same shared reference, it copies the inner reference. Keep the
        // call's loans without borrowing a temporary pointer slot.
        if shared_call && expected == Some(t) {
            if self.bk_on() {
                self.bk.coerced_refs.insert(&**rexpr as *const Expr as usize, ());
            }
            return Ok((v, t));
        }
        // Promoted zero-sized literals have no storage. Use the alignment
        // as their non-null address, including when constant pointer arithmetic
        // later wraps that address. A named static keeps its own symbol.
        if !m && match (strip_paren(rexpr), t) {
            (Expr::Tuple(xs), Ty::Unit) => xs.is_empty(),
            (Expr::Array(xs), Ty::Array(_, 0)) => xs.is_empty(),
            (Expr::Path(_, path), Ty::Struct(sid)) if nonlocal_path => {
                let base = self.prog.base_of(sid);
                self.prog.structs[base as usize].fields.is_empty() && !self.prog.structs[base as usize].is_enum
                    && path.segs.last().is_some_and(|seg| seg.name == self.prog.structs[base as usize].name)
            }
            _ => false,
        } && let (0, align) = self.prog.size_align(t) && !self.needs_drop(t)
        {
            let ty = Ty::Ref(false, intern(t));
            self.rg_promoted_ref(e, ty);
            return Ok((Some(self.b.ins().iconst(PTR, i64::from(align))), ty));
        }
        // A shared reference to a const expression is promoted to static data (`fn f() -> &'static S { &S { x: 1 } }`).
        // Only after the expression is lowered as any other: its errors are the lowering's (a part of another type
        // than the one expected, a missing field, `&` where `&mut` is expected ..), and its value is written at the
        // type the lowering gave it. What was lowered is then forgotten (lower_rollback)
        if let Some(mark) = mark {
            self.promote_fns = promote_fns;
            self.promote_consts = promote_consts;
            let promoted = self.promote_val(literal, Some(t));
            self.promote_fns.clear();
            self.promote_consts.clear();
            if let Some((dv, pt)) = promoted.or_else(|| self.promote_named_aggregate(rexpr, t)) {
                self.lower_rollback(mark);
                let a = self.data_addr_val(dv)?;
                let ty = Ty::Ref(false, intern(pt));
                self.rg_promoted_ref(e, ty);
                return Ok((Some(a), ty));
            }
        }
        if let Some(mark) = member && matches!(t, Ty::Fn(_)) && let Some(id) = self.fn_value_id.take() {
            self.lower_rollback(mark);
            let bytes = vec![0; PTR.bytes() as usize];
            let align = PTR.bytes();
            let a = self.data_addr_val(crate::ast_consteval::DataVal { bytes, align, relocs: vec![(0, crate::ast_consteval::DRef::Func(id))] })?;
            let ty = Ty::Ref(false, intern(t));
            self.rg_promoted_ref(e, ty);
            return Ok((Some(a), ty));
        }
        if !matches!(expected, Some(Ty::Ptr(..))) {
            self.rg_temp(rexpr, t, m);
        }
        let a = match (v, t) {
            (Some(a), t) if t.is_agg() => a,
            (v, t) => {
                let a = self.temp(t);
                if let Some(v) = v {
                    self.b.ins().store(mf(), v, a, 0);
                }
                a
            }
        };
        // An extending format_args! in a block tail may outlive that block.
        let a = match self.format_args_backing {
            Some((key, depth)) if key == &**rexpr as *const Expr as usize => self.own_format_args_backing(a, t, depth),
            _ => {
                self.own_temp_at(a, t);
                a
            }
        };
        // (coerced to a raw pointer: not a loan, as for a place)
        if !matches!(expected, Some(Ty::Ptr(..))) {
            self.bk_temp_borrow(rexpr, m, t);
        }
        Ok((Some(a), Ty::Ref(m, intern(t))))
    }

    fn bk_use_block_value(&mut self, block: &crate::parse::Block, expr: &Expr) {
        // A block value can carry borrows from its locals when it is used after they are dropped.
        let key = block as *const crate::parse::Block as usize;
        if self.bk_on() && self.bk.stmt_block != key
            && let Some(&local) = self.bk.block_val.get(&key)
        {
            self.bk_ev(borrowck::Ev::Acc(
                borrowck::BPlace { local, proj: vec![] }, borrowck::Acc::Read, borrowck::pos(expr),
            ));
            self.bk.src(borrowck::Src::Local(local));
        }
    }

    /// Resolve the name before substitution. A generic parameter with the
    /// same spelling as a record never denotes its constructor.
    pub(crate) fn check_record_name(&self, path: &Path) -> R<()> {
        if self.user_code && !path.global && let [seg] = path.segs.as_slice()
            && seg.name != "Self" && self.names_type_param(&seg.name)
            && ![self.root, self.rg.base].iter().any(|&id| self.prog.sigs.get(id as usize).is_some_and(|sig|
                sig.generics.iter().any(|(n, bounds)| *n == seg.name && bounds.iter().any(|b| b.starts_with(crate::types::CONST_GENERIC)))))
        {
            return Err(self.at(path.pos, format!("expected struct, variant or union type, found type parameter `{}` (E0574)", seg.name)));
        }
        Ok(())
    }

    pub(crate) fn struct_lit(&mut self, e: &Expr, expected: Option<Ty>) -> R<V> {
        if let Expr::Struct(path, ..) = e {
            // pin!(expr) stores expr itself. An expected Pin<&mut T> must
            // not cause an implicit dereference of an &mut T operand.
            if let Some((true, target)) = expected.and_then(|t| self.prog.pinned_reference(t))
                && matches!(path.segs.as_slice(), [root, module, pin] if root.name == "core" && module.name == "pin" && pin.name == "Pin")
                && let Expr::Struct(_, fields, None) = e
                && let [(name, Expr::Ref(true, tmp))] = fields.as_slice() && name == "pointer"
                && let Expr::Block(None, _, body) = &**tmp
                && let [Stmt::Expr(operand, false)] = body.stmts.as_slice()
                && let Some(actual @ Ty::Ref(_, inner)) = self.peek(operand)
                && *inner == target && !has_hole(self.prog, target)
            {
                return err(path.pos, format!("mismatched types: expected `Pin<&mut {}>`, found `Pin<&mut {}>` (E0308)", self.prog.tn(target), self.prog.tn(actual)));
            }
            self.check_record_name(path)?;
            self.rg_written_on(path);
        }
        let mark = (self.user_code && self.bk_on()).then(|| self.bk.frames.last().map_or(0, Vec::len));
        let r = self.struct_lit_inner(e, expected);
        // (`Error { cause }` with `cause: Option<Global<Obj<'static>>>`)
        if let (Some(mark), &Ok((_, t))) = (mark, &r)
            && self.bk.frames.last().is_some_and(|frame| frame.len() > mark)
            && borrowck::literal_holds_no_loan(self.prog, t)
            && let Some(frame) = self.bk.frames.last_mut()
        {
            frame.truncate(mark);
        }
        // (E0277: an argument of a parameter bounded by Copy that is not (`union U<T: Copy>` as `U<Rc<u32>>`))
        if let (Ok((_, Ty::Struct(sid))), true) = (&r, self.user_code && !self.prog.copy_params.is_empty()) {
            let (sid, prog) = (*sid, self.prog);
            if let Some(ks) = prog.copy_params.get(&prog.base_of(sid)) {
                for &k in ks {
                    if let Some(&a) = prog.structs[sid as usize].args.get(k) {
                        if !prog.has_param(a) && !has_hole(prog, a) && (!super::borrowck::is_copy(prog, a, 0) || super::p3_ops::copy_mut_ref(prog, a, 0)) {
                            return err(expr_start(e), format!("the trait bound `{}: Copy` is not satisfied (E0277)", prog.tn(a)));
                        }
                    }
                }
            }
        }
        if let Ok((_, t)) = &r {
            self.rg_struct_lit(e, *t);
            // (a struct-like variant (`E::V { r: x }`): its value's tree, which variant_value made last)
            if matches!(t, Ty::Struct(s) if self.prog.structs[*s as usize].is_enum) {
                self.rg_took_call(e);
            }
            if let Expr::Struct(path, ..) = e {
                self.rg_written_ctor(e, path);
            }
        }
        r
    }

    fn struct_lit_inner(&mut self, e: &Expr, expected: Option<Ty>) -> R<V> {
        let Expr::Struct(path, sfields, rest) = e else { return err(SP, "internal: expected a struct literal") };
        // (a variant that is not struct-like yields to a struct of that name: `Skip { .. }` with `use E::*`'s `Skip`)
        let variant = self.prog.variant_by_p(&PPath::of(path), self.self_sid).filter(|&(sid, vi)| {
            self.prog.structs[sid as usize].variants[vi].kind == crate::types::VariantKind::Struct || self.prog.struct_by_p(&PPath::of(path), self.self_sid).is_none()
        });
        if let Some((sid, vi)) = variant {
            let v = &self.prog.structs[sid as usize].variants[vi];
            if self.foreign_non_exhaustive(sid).contains(&Some(vi as u64)) {
                return err(path.pos, format!("cannot create non-exhaustive variant `{}` using struct expression (E0639)", v.name));
            }
            let mut args = vec![];
            for (fid, fe) in sfields {
                if v.kind == crate::types::VariantKind::Struct && fid.parse::<u32>().is_ok() {
                    return err(SP, "expected a field name");
                }
                // (at the field, as rustc: its value's position, on its line)
                let Some(fi) = v.fields.iter().position(|f| f.0 == *fid) else {
                    return Err(self.at(err_pos(fe), format!("variant `{}` has no field named `{fid}`", v.name)));
                };
                if args.iter().any(|&(i, _)| i == fi) {
                    return Err(self.at(err_pos(fe), format!("field `{fid}` specified more than once")));
                }
                args.push((fi, fe));
            }
            if args.len() != v.fields.len() || rest.is_some() {
                return err(SP, format!("missing fields in initializer of `{}`", v.name));
            }
            return self.variant_value(sid, vi, &args, expected);
        }
        // (`Self::<u8> {}`: E0109)
        if let [s] = path.segs.as_slice() {
            if s.name == "Self" && !s.args.is_empty() {
                return err(SP, "type arguments are not allowed on self type (E0109)");
            }
        }
        // (`S::<u32> { t: 1 }`: the struct without the turbofish, which gives its type arguments)
        let (pp, targs) = self.turbofish_split(path);
        let mut written = None;
        // (or through an alias that passes its parameters on: `Bar { .. }` of `type Bar<'a> = Foo<'a>`)
        let aliased = || match path.segs.as_slice() {
            [s] if s.args.is_empty() => self.prog.alias_struct(&s.name),
            _ => None,
        };
        let found = match self.prog.struct_by_p(&PPath::of(path), self.self_sid).or_else(aliased) {
            Some(s) => Some(s),
            None => match targs {
                Some(ta) => match self.prog.struct_by_p(&pp, self.self_sid) {
                    Some(s) => {
                        self.lifetime_arity(s, path, "struct")?;
                        let ts = self.turbofish_targs(s, ta)?;
                        // (`Foo::<u8> { ..base }` with base a `Foo<u16>`: the base is the mismatch, as rustc says it)
                        if let Some(base) = rest.as_deref() {
                            if let Some(bt @ Ty::Struct(b)) = self.peek(base).filter(|t| !self.prog.has_param(*t)) {
                                let bargs = &self.prog.structs[b as usize].args;
                                if self.prog.base_of(b) == self.prog.base_of(s) && ts.iter().enumerate().any(|(k, a)| a.is_some_and(|a| !self.prog.has_param(a) && bargs.get(k).is_some_and(|&ba| ba != a))) {
                                    let full: Vec<Ty> = ts.iter().enumerate().map(|(k, a)| a.or(bargs.get(k).copied()).unwrap_or(Ty::Unit)).collect();
                                    let want = self.prog.instantiate(self.prog.base_of(s), full).map(|i| self.prog.tn(Ty::Struct(i))).unwrap_or_else(|_| self.prog.structs[s as usize].name.clone());
                                    return err(expr_start(base), format!("mismatched types: expected `{want}`, found `{}`", self.prog.tn(bt)));
                                }
                            }
                        }
                        // (`let x: S<u16> = S::<u8> { t: 1 }`: the turbofish against the expected instance)
                        self.turbofish_vs_expected(s, &ts, expected)?;
                        written = Some(ts);
                        Some(s)
                    }
                    None => None,
                },
                None => None,
            },
        };
        // (or an alias to a projection, which the type names: ref-cast's `CurrentCrate::<&Value, &Self> {}` with
        // `type CurrentCrate<From, To> = <To as RefCastOkay<From>>::CurrentCrate`)
        let self_projection = !path.global
            && matches!(path.segs.as_slice(), [owner, _] if owner.name == "Self" && owner.args.is_empty());
        // An alias directly naming a struct leaves this lookup to the ordinary alias path below.
        let to_projection = found.is_none() && path.segs.last().and_then(|last| self.prog.aliases.get(&last.name))
            .is_some_and(|(_, rhs)| !matches!(rhs, crate::types::TySyn::Named(_) | crate::types::TySyn::App(..)));
        let found = found.or_else(|| {
            let parameter_projection = !path.global && matches!(path.segs.as_slice(), [owner, _]
                if owner.args.is_empty() && self.env.params.iter().any(|(name, _)| *name == owner.name));
            if !to_projection && !self_projection && !parameter_projection {
                return None;
            }
            let ty = self_projection.then(|| self.impl_record_projection(&path.segs[1])).flatten()
                .or_else(|| self.parse_ty(&crate::parse::Ty::Path(None, path.clone())).ok())?;
            let Ty::Struct(s) = ty else { return None };
            (!self.prog.structs[s as usize].is_enum && self.prog.assoc_placeholder_of(s).is_none()).then_some(s)
        });
        let record_alias = if found.is_none() && !to_projection {
            self.prog.generic_record_alias(path, &self.env, self.edition()).transpose()
                .map_err(|error| self.at(path.pos, error))?
        } else {
            None
        };
        let found = found.or_else(|| record_alias.as_ref().map(|(sid, _)| self.prog.base_of(*sid)));
        // (or an alias without parameters to an instance of a generic struct, moxcms' `Vector3f { v: [..] }` with
        // `type Vector3f = Vector3<f32>`: the struct, with the alias's arguments as written ones)
        let found = match found {
            None if !to_projection && let Some(s) = self.alias_struct_instance(path) => {
                // (the struct's bounds of what the alias gives its parameters, `type A = S<NoClone>` with `struct S<T:
                // Clone>`: E0277 at the path (structs/struct-path-alias-bounds.rs); a std trait only for the types
                // `implements` judges exactly, scalars and structs of no parameters)
                let prog = self.prog;
                let sd = &prog.structs[s as usize];
                for (k, tr) in prog.adt_trait_bounds.get(&prog.base_of(s)).into_iter().flatten() {
                    let Some(&a) = sd.args.get(*k) else { continue };
                    let judged = a.is_int() || a.is_float() || matches!(a, Ty::Bool | Ty::Char | Ty::Unit)
                        || matches!(a, Ty::Struct(x) if prog.structs[x as usize].base.is_none() && prog.structs[x as usize].generics.is_empty());
                    let unmet = if prog.tdb.user.contains(tr.as_str()) {
                        prog.tdb.holds(prog, a, tr) == crate::traits::Ans::No
                    } else {
                        judged && !prog.implements(a, tr)
                    };
                    if unmet {
                        return Err(self.at(path.pos, format!("the trait bound `{}: {tr}` is not satisfied (E0277)", prog.tn(a))));
                    }
                }
                written = Some(sd.args.iter().map(|&a| Some(a)).collect());
                Some(prog.base_of(s))
            }
            found => found,
        };
        let Some(sid) = found else {
            // (`Self::Output::Simple {}` with `type Output<T> = Bar<T>;`: the generic associated type's arguments are
            // not given, nothing else says them)
            if path.segs.len() >= 3 && path.segs[0].name == "Self" && path.segs[1].args.is_empty()
                && self.prog.assocs.iter().any(|a| a.name == path.segs[1].name && a.ngat > 0)
            {
                return err(SP, format!("type annotations needed (the arguments of the generic associated type `{}`)", path.segs[1].name));
            }
            return err(SP, "cannot find struct");
        };
        if self.foreign_non_exhaustive(sid).contains(&None) {
            return err(path.pos, "cannot create non-exhaustive struct using struct expression (E0639)");
        }
        if (self_projection || record_alias.is_some()) && self.prog.field_priv.is_some() {
            let record = &self.prog.structs[sid as usize];
            if let Some((field, ..)) = record.fields.iter().find(|(name, ..)| self.field_privacy(sid, name, path.pos).is_err()) {
                return Err(self.at(path.pos, format!("field `{field}` of struct `{}` is private (E0451)", record.name)));
            }
        }
        // `S { a: 1, ..base }`: puts base in a temporary variable and moves the unwritten fields out of it
        // (the base's original values of the written fields are dropped at the end of the temporary's scope)
        // (a place as the base (`..x`): the fields not written are read or moved out of it one by one, and the
        // rest of `x` stays where it is)
        if let Some(base) = rest.as_deref().filter(|b| {
            let mut r = strip_paren(b);
            while let Expr::Field(x, _, _) = r {
                r = strip_paren(x);
            }
            matches!(r, Expr::Path(..)) && is_place_expr(b) && self.const_of(r).is_none()
        }) {
            if let Some(Ty::Struct(bsid)) = self.peek(base).filter(|&t| !self.prog.has_param(t)) {
                // A concrete expected instantiation constrains the
                // entire update. Report a different instantiation at
                // the base before expanding its implicit field reads.
                if let Some(want @ Ty::Struct(target)) = expected
                    && target != bsid && self.prog.base_of(target) == self.prog.base_of(bsid)
                    && found.is_some_and(|s| self.prog.base_of(s) == self.prog.base_of(target))
                    && !self.prog.has_param(want) && !self.prog.names_placeholder(want, 0)
                    && !self.prog.names_placeholder(Ty::Struct(bsid), 0)
                    && self.prog.structs[target as usize].args.iter().zip(&self.prog.structs[bsid as usize].args)
                        .any(|(&a, &b)| matches!((a, b), (Ty::Struct(x), Ty::Struct(y)) if self.prog.base_of(x) != self.prog.base_of(y)))
                {
                    return Err(self.at(expr_start(base), format!("mismatched types: expected `{}`, found `{}` (E0308)", self.prog.tn(want), self.prog.tn(Ty::Struct(bsid)))));
                }
                let all: Vec<String> = self.prog.structs[bsid as usize].fields.iter().map(|f| f.0.clone()).collect();
                let mut nfields = sfields.clone();
                for f in all {
                    if !sfields.iter().any(|fv| fv.0 == f) {
                        // (a span that starts at its field: field_privacy leaves it to the privacy pass's E0451)
                        let at = expr_start(base);
                        nfields.push((f.clone(), Expr::Field(Box::new(base.clone()), f, crate::parse::Span { start: at, at })));
                    }
                }
                let ns = self.keep_expr(Expr::Struct(path.clone(), nfields, None));
                return self.struct_lit(ns, Some(Ty::Struct(bsid)));
            }
        }
        // (`S { a: f(), ..g() }`: the fields written are evaluated before the base. Fields with effects (calls,
        // blocks ..) go to locals first; literals and paths have none and keep the field's type as their hint)
        if let Some(base) = rest {
            let effects = |x: &Expr| !matches!(strip_paren(x), Expr::Lit(..) | Expr::Path(..) | Expr::Closure(..) | Expr::Ref(..) | Expr::Unary(..));
            if sfields.iter().any(|(_, x)| effects(x)) && !matches!(strip_paren(base), Expr::Path(..)) {
                let instance = expected.into_iter().chain(self.peek(base)).find_map(|t| match t {
                    Ty::Struct(s) if self.prog.base_of(s) == self.prog.base_of(sid) && !self.prog.has_param(t) => Some(s),
                    _ => None,
                }).unwrap_or(sid);
                let mut stmts = vec![];
                let mut nfields = vec![];
                let mut hints = vec![];
                for (i, (f, x)) in sfields.iter().enumerate() {
                    if effects(x) {
                        let n = format!("__exr_sf{i}");
                        // Keep the field's expected type when the initializer moves to a synthetic let.
                        if let Some((_, ty, _)) = self.prog.structs[instance as usize].fields.iter().find(|(name, ..)| name == f)
                            && !self.prog.has_param(*ty)
                        {
                            hints.push((stmts.len(), *ty));
                        }
                        stmts.push(crate::parse::Stmt::Let(Pat::Ident(false, false, n.clone(), None), None, Some(x.clone()), None, Default::default()));
                        nfields.push((f.clone(), path_expr(&n)));
                    } else {
                        nfields.push((f.clone(), x.clone()));
                    }
                }
                stmts.push(crate::parse::Stmt::Expr(Expr::Struct(path.clone(), nfields, Some(base.clone())), false));
                let ne: &Expr = self.keep_expr(Expr::Block(None, false, crate::parse::Block { stmts, spos: Default::default() }));
                let Expr::Block(_, _, block) = ne else { unreachable!() };
                for (i, ty) in hints {
                    self.lets.insert(crate::ast_infer::stmt_key(&block.stmts[i]), ty);
                }
                // An initializer that diverges makes the struct update diverge even
                // though the synthetic tail still has to be type checked.
                let result = self.lower_block(block, expected, true);
                self.bk_use_block_value(block, ne);
                return result;
            }
        }
        if let Some(base) = rest {
            let st = match expected {
                Some(Ty::Struct(x)) if self.prog.base_of(x) == self.prog.base_of(sid) => Some(Ty::Struct(x)),
                _ if self.prog.structs[sid as usize].generics.is_empty() => Some(Ty::Struct(sid)),
                _ => None,
            };
            self.scopes.push(vec![]);
            // (borrow checking: the fields not written are read or moved one by one, not the whole base)
            let bkp = if self.bk_on() { self.bk_place(base).map(|p| p.0) } else { None };
            let saved_on = self.bk.on;
            if bkp.is_some() {
                self.bk.on = false;
            }
            let (blk0, ev0) = (self.b.live_block(), self.bk.evs.len());
            let r = self.expr(base, st);
            self.bk.on = saved_on;
            let (bv, bt) = r?;
            // (Rust evaluates `..base` after the fields written: keep its events for later, if it stayed in one block)
            let deferred = if self.b.live_block() == blk0 && blk0.is_some() { self.bk.evs.split_off(ev0) } else { vec![] };
            if let (Some(bp), Ty::Struct(bsid)) = (bkp, bt) {
                let fs = self.prog.structs[bsid as usize].fields.clone();
                for (f, ft, _) in fs {
                    if !sfields.iter().any(|fv| fv.0 == f) {
                        let mut p = bp.clone();
                        p.proj.push(borrowck::Proj::Field(f));
                        let a = if borrowck::is_copy(self.prog, ft, 0) { borrowck::Acc::Read } else { borrowck::Acc::Move };
                        // (moving a field out of a value whose type implements `Drop`: E0509)
                        if a == borrowck::Acc::Move && self.bk.level >= 1 {
                            if let Some(n) = self.user_drop_name(bsid) {
                                return err(err_pos(base), format!("cannot move out of type `{n}`, which implements the `Drop` trait (E0509)"));
                            }
                        }
                        self.bk_acc_place(p, a, err_pos(base));
                    }
                }
            }
            if bt == Ty::Never {
                self.scopes.pop();
                return Ok((None, Ty::Never));
            }
            self.bind("__exr_base".into(), bt, bv);
            let Ty::Struct(bsid) = bt else {
                // (`Person { first_name, ..man.clone() }` of `man: &Person`, Person without Clone: the base is a
                // reference, E0308 at it)
                if let Some(want) = st {
                    return Err(self.at(err_pos(base), format!("mismatched types: expected `{}`, found `{}`", self.prog.tn(want), self.prog.tn(bt))));
                }
                return err(SP, "the base of `..` must be a struct");
            };
            let all: Vec<String> = self.prog.structs[bsid as usize].fields.iter().map(|f| f.0.clone()).collect();
            let mut nfields = sfields.clone();
            for f in all {
                let given = sfields.iter().any(|fv| fv.0 == f);
                if !given {
                    nfields.push((f.clone(), Expr::Field(Box::new(path_expr("__exr_base")), f, crate::parse::Span::default())));
                }
            }
            let ns = self.keep_expr(Expr::Struct(path.clone(), nfields, None));
            let r = self.struct_lit(ns, Some(bt));
            let cur = self.b.live_block();
            for (b, e) in deferred {
                self.bk.evs.push((cur.unwrap_or(b), e));
            }
            let r = r?;
            self.pop_scope();
            return Ok(r);
        }
        let fields = self.prog.structs[sid as usize].fields.clone();
        // (`Result { .. }`: an enum's name where a struct goes, E0574, at the literal)
        if self.prog.structs[self.prog.base_of(sid) as usize].is_enum {
            let n = self.prog.tn(Ty::Struct(self.prog.base_of(sid)));
            let n = n.split('<').next().unwrap_or(&n).to_string();
            return err(SP, format!("expected struct, variant or union type, found enum `{n}` (E0574)"));
        }
        let mut args = vec![];
        for (name, fe) in sfields {
            // (at the field, as rustc: its value's position, on its line)
            let Some(fi) = fields.iter().position(|f| f.0 == *name) else {
                return Err(self.at(err_pos(fe), format!("struct `{}` has no field named `{name}`", self.prog.structs[sid as usize].name)));
            };
            if args.iter().any(|&(i, _)| i == fi) {
                return Err(self.at(err_pos(fe), format!("field `{name}` specified more than once")));
            }
            if !self.rg.fn_item_locals.is_empty() && matches!(strip_paren(fe), Expr::Path(None, _))
                && let Ty::Struct(collection) = fields[fi].1
                && matches!(self.std_struct_name(collection), "Vec" | "HashMap" | "BTreeMap")
                && self.prog.structs[collection as usize].args.get(usize::from(self.std_struct_name(collection) != "Vec")).is_some_and(|a| matches!(a, Ty::Fn(_)))
                && let Some(item) = self.fn_item_within(fe, 0)
            {
                return Err(self.at(err_pos(fe), format!("mismatched types: expected `{}`, found a collection of fn item `{}` (E0308)",
                    self.prog.tn(fields[fi].1), self.fn_item_ty_shown(item))));
            }
            args.push((fi, fe));
        }
        // (a union is written through one field)
        let union = self.prog.unions.contains(&self.prog.structs[self.prog.base_of(sid) as usize].name);
        if union && args.len() != 1 {
            return err(SP, "a union expression needs exactly one field");
        }
        if args.len() != fields.len() && !union {
            return err(SP, format!("missing fields in initializer of `{}`", self.prog.structs[sid as usize].name));
        }
        if written.is_some() {
            self.adt_targs = written;
        }
        let via_alias = record_alias.is_some();
        // (a `let`'s struct literal: what each field's value holds, for Cx::bk_lit_shadows)
        let addr = e as *const Expr as usize;
        let mut sources = (self.bk.lit_fields_for == addr && self.bk_on()).then(Vec::new);
        let r = self.adt_value(sid, None, &args, expected, SP, sources.as_mut(), record_alias)?;
        if let Some(sources) = sources.filter(|s| s.len() == args.len()) {
            self.bk.lit_fields = Some((addr, args.iter().map(|a| a.0).collect(), sources));
        }
        if via_alias && let Some((a, tr)) = self.unmet_adt_bound(r.1, 0) {
            return Err(self.at(path.pos, self.unmet_adt_message(a, &tr)));
        }
        if self.user_code && !self.prog.adt_signature_bounds.is_empty() {
            self.fn_items_for_adt_bounds(r.1, None, &args)?;
        }
        // (a generic union's instance: its fields are `Copy` or `ManuallyDrop`, as the definition's bounds require
        // (`union U<T: Copy> { a: T }` with `U { a: Rc::new(0u32) }`, E0277))
        if let (true, Ty::Struct(inst)) = (union, r.1) {
            if self.prog.structs[inst as usize].base.is_some() {
                for (_, ft, _) in self.prog.structs[inst as usize].fields.clone() {
                    if !self.prog.has_param(ft) && !self.union_field_allowed(ft) {
                        return err(SP, format!("the trait bound `{}: Copy` is not satisfied (E0277)", self.prog.tn(ft)));
                    }
                }
            }
        }
        Ok(r)
    }

    // Union fields may contain ManuallyDrop within tuples and arrays.
    fn union_field_allowed(&self, ty: Ty) -> bool {
        match ty {
            Ty::Array(item, _) => self.union_field_allowed(*item),
            Ty::Struct(s) if self.prog.is_tuple(s) => self.prog.structs[s as usize].fields.iter().all(|&(_, t, _)| self.union_field_allowed(t)),
            Ty::Struct(s) if self.std_struct_name(s) == "ManuallyDrop" => true,
            _ => self.strict_copy(ty),
        }
    }

    pub(super) fn is_union_manually_drop(&self, mut e: &Expr, sid: u32) -> bool {
        if self.prog.unions.is_empty() || self.std_struct_name(sid) != "ManuallyDrop" {
            return false;
        }
        loop {
            match strip_paren(e) {
                Expr::Field(base, ..) => {
                    if let Some(Ty::Struct(s)) = self.peek(base).map(|t| self.strip_refs(t))
                        && self.prog.unions.contains(&self.prog.structs[self.prog.base_of(s) as usize].name)
                    {
                        return true;
                    }
                    e = base;
                }
                Expr::Index(base, ..) => e = base,
                _ => return false,
            }
        }
    }

    /// Resolve a struct literal such as `Self::Output { .. }` in its enclosing trait impl.
    pub(super) fn impl_record_projection(&self, member: &crate::parse::Seg) -> Option<Ty> {
        if !member.args.is_empty() {
            return None;
        }
        let prog = self.prog;
        let sig = prog.sigs.get(self.root as usize)?;
        let (base, tr) = (self.env.self_ty?, sig.impl_trait.as_deref()?);
        let tr = tr.split('<').next()?.trim();
        if let Some(args) = prog.impl_fn_targs.get(&self.root) {
            return prog.assoc_of_targs(base, tr, args, &member.name);
        }
        if let Some(patterns) = prog.generic_impl_fn_targs.get(&self.root) {
            let params = sig.generics.iter().map(|(name, _)| {
                self.env.params.iter().find_map(|(param, ty)| (param == name).then_some(*ty))
            }).collect::<Option<Vec<_>>>()?;
            let args: Vec<_> = patterns.iter().map(|&ty| prog.subst(ty, &params)).collect();
            return prog.assoc_of_targs(base, tr, &args, &member.name);
        }
        prog.normalize(base, tr, &member.name)
    }

    /// A callback whose successful results come only from its own immutable arguments.
    fn closure_returns_argument_result(&mut self, c: &Expr, ret: Ty) -> bool {
        let Expr::Closure(_, parameters, _, body, _) = c else { return false };
        let Ty::Struct(result) = ret else { return false };
        let base = self.prog.base_of(result);
        if self.prog.struct_index.get("Result") != Some(&base)
            || !self.prog.struct_item.get(base as usize).is_some_and(|&item| item >= self.prog.prelude_from)
            || ["Ok", "Err"].iter().any(|n| {
                self.lookup(n).is_some() || self.prog.struct_index.contains_key(*n) || self.prog.index.contains_key(*n)
                    || parameters.iter().any(|(pat, _)| crate::ast_closure::pat_binds_name_pub(pat, n))
                    || crate::ast_closure::binds_name(body, n, 0)
            })
        {
            return false;
        }
        let [_, error] = self.prog.structs[result as usize].args.as_slice() else { return false };
        if self.bk_ty(*error).1 {
            return false;
        }
        let inputs: Vec<&str> = parameters.iter().filter_map(|(p, _)| match p {
            Pat::Ident(false, false, name, None) if !crate::ast_closure::binds_name(body, name, 0) => Some(name.as_str()),
            _ => None,
        }).collect();
        fn tail(e: &Expr, inputs: &[&str]) -> bool {
            match strip_paren(e) {
                Expr::Block(_, _, b) => match b.stmts.last() {
                    Some(Stmt::Expr(e, false)) | Some(Stmt::Expr(e @ Expr::Return(..), true)) => tail(e, inputs),
                    _ => false,
                },
                Expr::If(_, b, Some(els)) => {
                    matches!(b.stmts.last(), Some(Stmt::Expr(e, false)) | Some(Stmt::Expr(e @ Expr::Return(..), true)) if tail(e, inputs))
                        && tail(els, inputs)
                }
                Expr::Match(_, arms) => arms.iter().all(|arm| tail(&arm.body, inputs)),
                Expr::Return(Some(value), _) => tail(value, inputs),
                Expr::Call(f, args) => match (strip_paren(f), args.as_slice()) {
                    (Expr::Path(None, p), [_]) if ident_of(p) == Some("Err") => true,
                    (Expr::Path(None, p), [value]) if ident_of(p) == Some("Ok") => {
                        matches!(strip_paren(value), Expr::Path(None, p) if ident_of(p).is_some_and(|n| inputs.contains(&n)))
                    }
                    _ => false,
                },
                _ => false,
            }
        }
        fn explicit_returns(e: &Expr, inputs: &[&str]) -> bool {
            match e {
                Expr::Closure(..) => true,
                Expr::Macro(..) | Expr::Break(_, Some(_), _) => false,
                Expr::Return(Some(value), _) if !tail(value, inputs) => false,
                _ => {
                    let block = match e {
                        Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b)
                        | Expr::If(_, b, _) | Expr::While(_, _, b) | Expr::For(_, _, _, b) => Some(b),
                        _ => None,
                    };
                    if block.is_some_and(|b| b.stmts.iter().any(|s| matches!(s, Stmt::Item(..) | Stmt::Let(_, _, _, Some(_), _)))) {
                        return false;
                    }
                    let mut valid = true;
                    crate::ast_closure::each_child_pub(e, &mut |child| valid = valid && explicit_returns(child, inputs));
                    valid
                }
            }
        }
        !inputs.is_empty() && tail(body, &inputs) && explicit_returns(body, &inputs)
    }

    /// Before edition 2021 a capture could move a whole aggregate even
    /// though the closure only consumed one of its fields.
    #[cold]
    fn capture_migration(&self, c: &Expr, name: &str, owner: Ty) -> Option<&'static str> {
        let Expr::Closure(by_move, _, _, body, _) = c else { return None };
        let Ty::Struct(sid) = owner else { return None };
        let prog = self.prog;
        let base = prog.base_of(sid);
        let names = [name.to_string()];
        if *by_move && prog.needs_drop(owner)
            && let Expr::Block(_, _, block) = &**body
            && let [Stmt::Let(Pat::Wild, None, Some(Expr::Path(None, p)), None, _)] = block.stmts.as_slice()
            && ident_of(p) == Some(name)
        {
            return Some("drop order");
        }
        let mut paths = Vec::new();
        let mut whole = false;
        crate::ast_closure::capture_fields(body, &names, &mut |_, field| match field {
            Some((path, _)) => paths.push(path.to_string()),
            None => whole = true,
        });
        if whole || paths.is_empty() { return None; }
        let mut moved = Vec::new();
        for path in &paths {
            let first = path.split('.').next()?;
            let ty = prog.capture_field_path_ty(owner, first)?;
            if *by_move && matches!(ty, Ty::Ptr(..)) && prog.impls.contains(&(base, "Send".to_string())) {
                return Some("which traits the closure implements");
            }
            if *by_move || prog.closure_capture_field(c, name, owner, first, false, 2021).is_some() {
                moved.push(first);
            }
        }
        if !moved.is_empty() && prog.structs[sid as usize].fields.iter().any(|(f, t, _)| !moved.contains(&f.as_str()) && prog.needs_drop(*t)) {
            return Some("drop order");
        }
        None
    }


    // Copying these shared references into the generated future keeps
    // the borrow tied to their pointees, independently of the closure.
    fn async_copies_references(&self, c: &Expr, name: &str, ty: Ty) -> bool {
        if self.edition() < 2021 { return false; }
        match ty {
            Ty::Ref(false, _) => crate::ast_closure::deref_uses_only(c, name),
            Ty::Struct(id) => {
                let sd = &self.prog.structs[id as usize];
                !sd.is_enum && !sd.fields.is_empty()
                    && sd.fields.iter().all(|(_, t, _)| matches!(t, Ty::Ref(false, _)))
                    && !self.prog.drop_impls.contains(&self.prog.base_of(id))
                    && crate::ast_closure::deref_fields_only(c, name)
            }
            _ => false,
        }
    }

    /// `|..| ..`: the captures packed in a struct. Its type arguments (capture, argument, return types) are set here
    pub(crate) fn closure_value(&mut self, c: &Expr, expected: Option<Ty>) -> R<V> {
        let Expr::Closure(by_move, inputs, _, body, pos) = c else { return err(SP, "internal: expected a closure") };
        let prog = self.prog;
        // (in a fn with a where clause no region proves (`where for<'a> &'a (): 'static`): the closure's predicates
        // are the fn's, which rustc proves where it makes the closure)
        if !prog.hr_outlives.is_empty() && self.user_code {
            if let Some(n) = prog.item_of.get(self.root as usize).copied().flatten().and_then(|i| prog.hr_outlives.get(&i)).and_then(|hs| hs.first()) {
                return Err(self.at(borrowck::pos(c), format!("higher-ranked lifetime error (could not prove `{}`)", n.trim_start_matches('?'))));
            }
        }
        let hint = self.closure_hint.take();
        let mut bound = self.closure_bound.take();
        // (made where a trait object of a closure trait is expected (`&mut |y| x = Some(y)` for a
        // `&mut dyn FnMut(&isize)`): its text is the bound its body is checked with, its lifetimes from outside)
        if bound.is_none() && self.user_code && self.bk.level >= 2 && regionck::enabled() {
            if let Some(Ty::Dyn(d)) = expected {
                let fn_trait = ["FnOnce", "FnMut", "Fn"].iter().find_map(|k| d.trim_start().strip_prefix(k)).is_some_and(|r| r.trim_start().starts_with('('));
                if fn_trait {
                    bound = Some(Box::new((d.to_string(), self.rg.lt_names.clone(), vec![])));
                }
            }
        }
        let to_prelude = std::mem::take(&mut self.closure_prelude);
        let async_hint = std::mem::take(&mut self.closure_async_hint);
        // (or the body's tail where the result is `impl Fn()`: rustc gives the closure the bound's kind)
        let mut fn_only = self.closure_fn_only || self.bk.ret_fn_kind == Some("Fn") && self.bk.tail == c as *const Expr as usize;
        self.closure_fn_only = false;
        let Some(&k) = self.closure_ix.get(&format!("@{}", c as *const Expr as usize)).or_else(|| self.closure_ix.get(&crate::ast_closure::closure_key(c))) else {
            return err(SP, "internal: unknown closure");
        };
        let Some(&cid) = prog.closure_by.get(&(self.root, k)) else {
            return err(SP, "internal: unregistered closure");
        };
        // (one a call's type parameter is, by another closure's result, with an `Fn` / `FnMut` bound: that kind,
        // which rustc deduces from the bound (Insts::kind_want))
        let (want_kind, need_kind) = if self.user_code && self.bk_on() {
            let g = self.insts.lock().unwrap();
            let w = g.kind_want.get(&cid).copied();
            if g.kind_made.contains(&cid) { (None, w) } else { (w, None) }
        } else {
            (None, None)
        };
        fn_only |= want_kind == Some("Fn");
        let path_callback = self.texts.path_callbacks.contains(&(c as *const Expr as usize));
        let path_captures = self.texts.path_captures.get(&(c as *const Expr as usize)).cloned().unwrap_or_default();
        if path_callback || !path_captures.is_empty() {
            let mut g = self.insts.lock().unwrap();
            if path_callback && g.path_callbacks.insert(cid) { g.fx_log.push(cid); }
            if !path_captures.is_empty() && g.path_captures.insert(cid, path_captures.clone()).is_none() {
                g.fx_log.push(cid);
            }
        }
        let param_bounds = self.texts.closure_param_bounds.get(&(c as *const Expr as usize)).cloned();
        if self.user_code && !self.env.params.is_empty() && let Some(calls) = prog.closure_calls(self.root, || {
            super::p3_ops::method_calls_in(body, &|name| prog.bound_call_of(name, &self.env.params, Some(self.root)))
        }) {
            let mut g = self.insts.lock().unwrap();
            g.closure_bound_calls.insert(cid, calls);
            g.fx_log.push(cid);
        }
        let cd = &prog.closures[&cid];
        if !prog.ref_dispatch.is_empty() && !prog.opaque.is_empty()
            && let Expr::Call(callee, _) = strip_paren(body)
            && let Some((id, _)) = self.callee(callee)
            && prog.opaque.contains(&id)
        {
            self.opaque_closure_returns.push(cd.sid);
        }
        let sig0 = &prog.sigs[cid as usize];
        let ng = sig0.generics.len();
        let mut sol: Vec<Option<Ty>> = vec![None; ng];
        for (i, s) in sol.iter_mut().enumerate().take(cd.n_parent) {
            *s = self.env.params.get(i).map(|p| p.1);
        }
        // If the expected type is this closure's own type (`impl Fn` in return position), use it with its type arguments
        let exp_args = match expected {
            Some(Ty::Struct(sid)) if prog.base_of(sid) == cd.sid => Some(prog.structs[sid as usize].args.clone()),
            _ => None,
        };
        // If the expected type is `dyn Fn(A) -> B`, it hints the argument and return types (`fn(A) -> B` too)
        let hint = hint.or_else(|| {
            if let Some(Ty::Fn(ft)) = expected {
                return Some((ft.params.clone(), Some(ft.ret)));
            }
            let s = match expected {
                Some(Ty::Dyn(s)) => s,
                Some(Ty::Ref(_, Ty::Dyn(s))) => *s,
                _ => return None,
            };
            // (or of one of the program's traits with a blanket impl for callables, `&|x| x + 1` for a `&dyn Handler`:
            // its result is checked at the body, as rustc's. Not for a body that calls a method of a parameter with no
            // type written, rustc's E0282)
            self.dyn_fn_sig(s).ok().map(|(ps, r)| (ps, Some(r)))
                .or_else(|| (!crate::ast_closure::probes_untyped_param(c)).then(|| prog.object_closure_sig(s, &|a| self.resolve_body_ty(a).ok())).flatten().map(|(ps, r)| (ps, Some(r))))
        });
        // (a closure whose kind nothing expected decides, returning a mutable borrow of what it captures by
        // reference: it is `FnMut`, and the borrow is through the `&mut self` of a call)
        let own_type = matches!(expected, Some(Ty::Struct(sid)) if prog.base_of(sid) == cd.sid);
        // An async closure can lend its captures to its future. Its synthesized constructor starts at
        // the `async` keyword, before the pipes. A synchronous closure returning an async block starts after them.
        let async_closure = matches!(body.as_ref(), Expr::Call(f, _) if matches!(f.as_ref(), Expr::Path(None, p)
            if (p.pos.line, p.pos.col) < (pos.line, pos.col) && p.segs.len() == 1 && p.segs[0].text.is_empty()
                && matches!(p.segs[0].name.as_str(), "__exr_async" | "__exr_async_args")));
        if !async_closure && hint.is_none() && (expected.is_none() || own_type) && bound.is_none() && !to_prelude && self.user_code && self.bk.level >= 2 && regionck::enabled() {
            let by_ref: Vec<&str> = cd.captures.iter().enumerate().filter(|(i, _)| !*by_move && !cd.moved.get(*i).copied().unwrap_or(false)).map(|(_, n)| n.as_str()).collect();
            if let Some(sp) = regionck::fnmut_escape(body, &by_ref) {
                return Err(self.at(sp, "captured variable cannot escape `FnMut` closure body (a mutable borrow of what the closure captures is returned)".to_string()));
            }
            // (its body's borrow check finds the rest: a closure it returns that mutates what it captures)
            if !by_ref.is_empty() {
                let mut g = self.insts.lock().unwrap();
                g.kind_free.insert(cid);
                g.fx_log.push(cid);
            }
        }
        if !prog.capture_migration_lints.is_empty() && self.edition() < 2021 {
            let (line, column) = self.origin.diagnostic_pos(*pos);
            if crate::program::Program::denied_at(&prog.capture_migration_lints, (line, column.saturating_sub(1))) {
                for name in &cd.captures {
                    if let Some((_, owner)) = self.lookup(name)
                        && let Some(change) = self.capture_migration(c, name, owner)
                    {
                        return Err(self.at(*pos, format!("changes to closure capture in Rust 2021 will affect {change}")));
                    }
                }
            }
        }
        let mut caps = vec![];
        let mut copy_caps = vec![];
        let mut capture_modes = Vec::with_capacity(cd.captures.len());
        let first_marker = ng - 1 - cd.owning_fields.len();
        let mut projected = cd.owning_fields.iter().enumerate().peekable();
        let mut field_captures = Vec::new();
        let receiver_call = (!*by_move).then(|| crate::ast_closure::direct_self_field_call(c)).flatten();
        let consumes_receiver = receiver_call.is_some_and(|(field, method)|
            prog.consumes_generic_receiver_field(cd.parent, field, method));
        for (i, n) in cd.captures.iter().enumerate() {
            let Some((loc, t)) = self.lookup(n) else {
                return err(SP, format!("cannot capture `{n}` here"));
            };
            // An AsyncFnOnce call transfers the environment owned by
            // an async move closure into the generated future.
            let transfer = self.async_move_future == Some(*pos) && self.caps.iter().any(|cap| cap.0 == *n)
                && (self.once_env || self.async_copies_references(c, n, t));
            let consumes_param = cd.consumed_params.contains(&(i as u64)) || consumes_receiver && n == "self";
            let field = if projected.peek().is_some_and(|(_, (index, _))| *index == i) {
                let (marker, (_, field)) = projected.next().unwrap();
                let field_call = n == "self" && receiver_call.is_some_and(|(receiver, _)| receiver == field);
                let capture = if !field_call || consumes_receiver {
                    prog.closure_capture_field(c, n, t, field, *by_move || consumes_receiver && field_call, self.edition())
                        .map(|ty| (field.as_str(), ty))
                } else {
                    None
                };
                sol[first_marker + marker] = Some(if capture.is_some() { Ty::Bool } else { Ty::Unit });
                if capture.is_some() {
                    field_captures.push((i, field.as_str()));
                }
                capture
            } else {
                None
            };
            // (a value the body gives away by its name where only its type tells that it is moved (`*slot = n`,
            // `core.store(n)`, `n.run()` of a `fn run(self)`): the closure holds it by value, as the inference's
            // type of the closure says too)
            let by_move = transfer || field.is_some() || consumes_param || cd.moved.get(i).copied().unwrap_or(false)
                || self.typed_capture_move(c, n, t);
            capture_modes.push(by_move);
            let ct = field.map_or_else(|| if by_move { t } else { Ty::Ptr(true, intern(t)) }, |(_, ty)| ty);
            sol[cd.n_parent + i] = Some(ct);
            caps.push((loc, t));
            // (a guard's checks of the arm's bindings (bk_ev) of a closure's captures: only a mutable borrow)
            let gc = std::mem::replace(&mut self.bk.guard_cap, true);
            let static_cap = self.bk_static_capture(c, n, loc, t, by_move, consumes_param);
            copy_caps.push(self.bk_capture(c, n, loc, t, by_move, consumes_param, static_cap, field));
            self.bk.guard_cap = gc;
        }
        // (a capture held by value (a `move` closure's) of a local not declared `mut`, which the body assigns or borrows
        // mutably: E0594 / E0596 at the mutation; one held by reference is a `&mut` loan the borrow check reports)
        if self.bk_on() && self.bk.fnmut_exprs.contains(&(c as *const Expr as usize)) {
            let Expr::Closure(_, _, _, body, _) = c else { unreachable!() };
            for (i, n) in cd.captures.iter().enumerate() {
                if !capture_modes[i] {
                    continue;
                }
                let immutable = self.lookup(n).and_then(|(loc, _)| self.bk.by_loc.get(&loc).copied()).is_some_and(|l| self.bk.locals[l as usize].mutable == Some(false));
                if !immutable {
                    continue;
                }
                if let Some((sp, assign)) = self.owned_mutation(body, n) {
                    let msg = if assign { format!("cannot assign to `{n}`, as it is not declared as mutable (E0594)") } else { format!("cannot borrow `{n}` as mutable, as it is not declared as mutable (E0596)") };
                    return Err(self.at(sp, msg));
                }
            }
        }
        // (a `let _ = s.f;` the body skips (a fake read, which captures nothing): its fields exist, as the lowering of
        // a read of the place would have checked (E0609))
        if !cd.fake_reads.is_empty() {
            let Expr::Closure(_, _, _, body, _) = c else { unreachable!() };
            let mut ws = vec![];
            crate::ast_closure::wild_reads(body, &mut ws);
            for w in &ws {
                if crate::ast_closure::wild_root(w).is_some_and(|n| cd.fake_reads.iter().any(|x| x == n)) {
                    self.wild_place_ty(w)?;
                }
            }
        }
        // (passed where a bound wants `Fn`: a closure that mutates what it captures is not one (E0594 / E0596))
        if fn_only && self.bk.fnmut_exprs.contains(&(c as *const Expr as usize)) {
            let Expr::Closure(_, _, _, body, csp) = c else { unreachable!() };
            let (sp, msg) = match self.fn_mutation(body, &cd.captures) {
                Some((sp, n, true)) => (sp, format!("cannot assign to `{n}`, as it is a captured variable in a `Fn` closure (E0594)")),
                Some((sp, n, false)) => (sp, format!("cannot borrow `{n}` as mutable, as it is a captured variable in a `Fn` closure (E0596)")),
                None => (*csp, "a closure that mutates what it captures is passed where `Fn` is expected (E0596)".to_string()),
            };
            return Err(self.at(sp, msg));
        }
        // (the body's tail where the result is `impl Fn()` / `impl FnMut()`: moving out what it captures by value is
        // E0507, at the move, as for an argument a bound wants that kind of)
        if let Some(want) = self.bk.ret_fn_kind.filter(|_| self.bk.tail == c as *const Expr as usize && self.bk_on()).or(want_kind) {
            self.fn_kind_move_check(c, &format!("{want}()"))?;
        }
        // (E0631: a parameter written with another type than the bound of a callee of the program's gives it (`|_: ()|
        // {}` for `F: Fn(&())`), regions aside; not where either names a type parameter or writes a hole)
        if (bound.is_some() || to_prelude || async_hint) && self.user_code {
            if let Some((hps, _)) = hint.as_ref() {
                for (i, p) in inputs.iter().enumerate() {
                    let (Some(a), Some(&h)) = (p.1.as_ref(), hps.get(i)) else { continue };
                    if prog.has_param(h) || prog.names_placeholder(h, 0) || crate::regions::has_hole(a) {
                        continue;
                    }
                    // (the annotation as the closure's signature resolved it: its `call`'s parameters after `__env`)
                    let Some(&at) = sig0.params.get(i + 1) else { continue };
                    if at != h && !prog.has_param(at) && !prog.names_placeholder(at, 0) {
                        return Err(self.at(borrowck::pos(c), format!("type mismatch in closure arguments: the closure takes `{}` where the bound gives `{}` (E0631)", prog.tn(at), prog.tn(h))));
                    }
                }
                // (one type parameter of the callee's at two of the bound's places, which the closure writes as two
                // types: `|x: u32, y: i32|` for `F: FnOnce(A, A)` (closure-expected-type/expect-infer-var-appearing-twice.rs))
                let mut seen: Vec<(Ty, Ty)> = vec![];
                for (i, p) in inputs.iter().enumerate() {
                    let (Some(a), Some(&h @ Ty::Param(_))) = (p.1.as_ref(), hps.get(i)) else { continue };
                    if crate::regions::has_hole(a) {
                        continue;
                    }
                    let Some(&at) = sig0.params.get(i + 1) else { continue };
                    if prog.has_param(at) || prog.names_placeholder(at, 0) {
                        continue;
                    }
                    match seen.iter().find(|x| x.0 == h) {
                        Some(&(_, first)) if first != at => {
                            return Err(self.at(borrowck::pos(c), format!("type mismatch in closure arguments: the closure takes `{}` and `{}` where the bound gives one type (E0631)", prog.tn(first), prog.tn(at))));
                        }
                        Some(_) => {}
                        None => seen.push((h, at)),
                    }
                }
            }
        }
        // (a parameter's type, as written or as the callee's bound gives it, that names a struct of the program's whose
        // parameter's bound does not hold (`|&(), _|` for `F: for<'a> FnOnce(&'a (), NeedsBound<T>)` with `T = u32`):
        // E0277, as rustc's well-formedness check of the closure's signature. A bound under a binder is not checked
        // where the callee declares it, so it is here (wf/closure-wf.rs))
        if self.user_code && !prog.adt_trait_bounds.is_empty() {
            for (i, p) in inputs.iter().enumerate() {
                let t = match (p.1.as_ref(), sig0.params.get(i + 1), hint.as_ref().and_then(|h| h.0.get(i))) {
                    (Some(_), Some(&at), _) => at,
                    (None, _, Some(&h)) => h,
                    _ => continue,
                };
                if let Some((a, tr)) = self.unmet_adt_bound(t, 0) {
                    return Err(self.at(borrowck::pos(c), self.unmet_adt_message(a, &tr)));
                }
            }
        }
        // (a parameter written of a size not known, `|x: str| ..` (E0277), as one the callee's bound gives is below)
        if self.user_code {
            for (i, p) in inputs.iter().enumerate() {
                if p.1.is_some() && let Some(&at) = sig0.params.get(i + 1) && matches!(at, Ty::Str | Ty::Slice(_) | Ty::Dyn(_)) {
                    return err(expr_start(c), super::p6_match_drop::unsized_value(prog, at));
                }
            }
        }
        let mut g = cd.n_parent + cd.captures.len();
        let mut pslots = vec![];
        for (i, p) in inputs.iter().enumerate() {
            if p.1.as_ref().is_some_and(|ty| !crate::ast_summary::has_infer(ty)) {
                continue;
            }
            pslots.push((i, g));
            // The callee's bound first, then the parent's type inference (how it is used: `let f = |x| x; f(1u8)`)
            sol[g] = hint
                .as_ref()
                .and_then(|h| h.0.get(i).copied())
                .filter(|&t| !prog.has_param(t))
                .or_else(|| self.lets.get(&(&p.0 as *const Pat as usize)).copied());
            g += 1;
        }
        // Return type: annotation, then hint, then the body's type inference
        let ri = ng - 1;
        sol[ri] = cd
            .ret_ann
            .map(|t| prog.partial_subst(t, &sol))
            .or(hint.as_ref().and_then(|h| h.1).filter(|&t| !prog.has_param(t)))
            // A callable bound can leave its output generic even when the
            // enclosing adapter fixes the callback to a concrete fn pointer.
            .or_else(|| match expected {
                Some(Ty::Fn(ft)) if !prog.has_param(ft.ret) && !has_hole(prog, ft.ret) => Some(ft.ret),
                _ => None,
            })
            .or_else(|| self.lets.get(&(c as *const Expr as usize)).copied().filter(|&t| !prog.has_param(t)))
            .or(hint.as_ref().and_then(|h| h.1));
        if super::debug_clo() {
            eprintln!("closure k={k} ret_ann={:?} hint={:?} rec={:?} -> {:?}", cd.ret_ann, hint, self.lets.get(&(c as *const Expr as usize)), sol[ri]);
        }
        if let Some(a) = exp_args {
            for (s, a) in sol.iter_mut().zip(a) {
                *s = Some(a);
            }
        }
        // A partly known return type (`Result<?, u8>`) becomes a hint for type inference
        let partial_ret = sol[ri].filter(|&t| prog.has_param(t));
        if let Some(p) = partial_ret {
            // (`|env| -> Result<_> { .. Ok(Api { class, _marker: PhantomData }) }` whose `_` the enclosing fn's
            // inference fills from where the call's value goes (`let created: Api<E> = ..?`, jni): that one, when it
            // fills each `_` of the annotation)
            sol[ri] = self.lets.get(&(c as *const Expr as usize)).copied()
                .filter(|&r| r != p && !has_hole(prog, r) && hole_fits(prog, p, r));
        }
        // Argument and return types left open come from the body's type inference (`let f = |x| x + k;`)
        if sol.iter().any(|s| s.is_none()) {
            let f = closure_synth(c);
            let sig = FnSig { params: sig0.params.iter().map(|&t| prog.partial_subst(t, &sol)).collect(), ret: Ty::Unit, ..sig0.clone() };
            // (with the enclosing fn's type parameters, which the body may name: `|| E::value_variants().iter()..` in
            // `impl<E: ValueEnum> EnumValueParser<E>` (clap), a result nothing else types)
            let env = TyEnv {
                self_sid: self.env.self_sid,
                params: self.env.params.iter().filter(|(n, _)| !sig0.generics.iter().any(|g| g.0 == *n)).cloned()
                    .chain(sig0.generics.iter().zip(&sol).filter_map(|(g, s)| Some((g.0.clone(), (*s)?)))).collect(),
                self_ty: self.env.self_ty,
            };
            let extra: Vec<(String, Ty)> = cd.captures.iter().zip(&caps).map(|(n, c)| (n.clone(), c.1)).collect();
            let ((_, r, ps), _, texts, _) = crate::ast_infer::infer_ctx_margs(
                prog,
                false,
                &f.sig.params,
                &f.block,
                &sig,
                &env,
                &extra,
                sol[ri].or(partial_ret),
                Some((self.root, k + 1)),
                &[],
                None,
                None,
                path_callback,
                &path_captures,
            );
            if sol[ri].is_none() {
                // A destructured input can require the closure body's own
                // inference pass. Keep its output available after unsizing.
                if let Some(ty) = r && !prog.has_param(ty) && !has_hole(prog, ty) {
                    self.lets.entry(c as *const Expr as usize).or_insert(ty);
                }
                sol[ri] = r;
                // (a sum's S the open result leaves open, E0283)
                if let Some((pos, message)) = texts.ambiguity
                    && self.pending_ambiguity.is_none()
                {
                    let (line, col) = self.bk.origin.diagnostic_pos(pos);
                    self.pending_ambiguity = Some(format!("{line}:{col}: {message}"));
                }
            }
            for &(i, g) in &pslots {
                if sol[g].is_none() {
                    sol[g] = ps.get(i + 1).copied().flatten();
                }
            }
            if let Some(&(_i, _)) = pslots.iter().find(|(_, g)| sol[*g].is_none()) {
                return err(SP, "cannot infer the type of this closure parameter; add a type annotation");
            }
        }
        for &(i, g) in &pslots {
            let (Some(written), Some(resolved)) = (&inputs[i].1, sol[g]) else { continue };
            let written = self.parse_ty(written)?;
            if !prog.fits_holes(written, resolved, 0) {
                return Err(self.at(borrowck::pos(c), format!("type mismatch in closure arguments: expected `{}`, found `{}` (E0631)", prog.tn(written), prog.tn(resolved))));
            }
        }
        // In |x| T::from(x), the enclosing T: From<Input> fixes the
        // output even when the adapter only stores the callback itself.
        if sol[ri].is_none() && !self.env.params.is_empty()
            && let [(0, slot)] = pslots.as_slice() && let Some(input) = sol[*slot]
            && let Expr::Call(func, args) = strip_paren(body)
            && let Expr::Path(None, path) = func.as_ref()
            && let [owner, method] = path.segs.as_slice()
            && owner.args.is_empty() && method.name == "from" && method.args.is_empty()
            && let [argument] = args.as_slice()
            && let Some((_, target)) = self.env.params.iter().rev().find(|(n, _)| *n == owner.name)
        {
            let (argument, borrowed) = match strip_paren(argument) {
                Expr::Ref(false, inner) => (strip_paren(inner), true),
                value => (value, false),
            };
            if let Expr::Path(None, arg) = argument
                && matches!(&inputs[0].0, Pat::Ident(_, _, n, None) if ident_of(arg) == Some(n.as_str()))
            {
                let accepts = |source| self.declared_from_bound(*target, Ty::Ref(false, intern(source)));
                let fits = if borrowed {
                    // String's coercion to str is built in, without a Deref impl.
                    accepts(input) || self.builtin_string(input) && accepts(Ty::Str)
                        || prog.std_deref_target(input).is_some_and(accepts)
                } else {
                    self.declared_from_bound(*target, input)
                };
                if fits {
                    sol[ri] = Some(*target);
                }
            }
        }
        // Into::into as a callback is lowered to |v| Into::into(v).
        // The caller can constrain the input directly or through an associated type.
        if sol[ri].is_none() && !self.env.params.is_empty()
            && let [(0, slot)] = pslots.as_slice() && let Some(input) = sol[*slot]
            && let Expr::Call(func, args) = strip_paren(body)
            && let Expr::Path(None, path) = func.as_ref()
            && matches!(path.segs.as_slice(), [tr, method] if tr.name == "Into" && tr.args.is_empty() && method.name == "into")
            && !self.prog.tdb.user.contains("Into")
            && let [Expr::Path(None, arg)] = args.as_slice()
            && matches!(&inputs[0].0, Pat::Ident(_, _, n, None) if ident_of(arg) == Some(n.as_str()))
        {
            let names: Vec<_> = self.prog.sigs[self.root as usize].generics.iter().map(|g| g.0.as_str()).collect();
            if let Some(types) = names.iter().map(|name| self.env.params.iter().find(|g| g.0 == *name).map(|g| g.1)).collect::<Option<Vec<_>>>() {
                let mut projected = vec![];
                self.caller_pred_targs("Into", input, 1, &names, &types, &mut projected);
                let mut targets = self.conversion_bound_targets(&args[0], input, "Into").unwrap_or_default();
                targets.extend(projected.into_iter().flatten());
                if let Some(&first) = targets.first() && targets.iter().all(|&t| t == first) {
                    sol[ri] = Some(first);
                }
            }
        }
        // (a body that ends by diverging (`panic!()`, `loop { .. }`, `return`), with no value to say otherwise: `()`,
        // rustc's fallback for `!`)
        if sol[ri].is_none() && diverging_tail(&c_body(c)) {
            sol[ri] = Some(Ty::Unit);
        }
        // (a bare `|_| panic!()` that nothing else types: rustc's fallback, `!` (in every edition since 1.100), so
        // a bound on the callee's R is checked against `!` where the call resolves (`R: Bar` fails))
        if sol[ri].is_none() && panic_tail(&c_body(c)) {
            sol[ri] = Some(Ty::Never);
        }
        // (a parameter of a size not known: `|a0: [i32]| ..`, as the constructor of `struct Test([i32]);` used as a
        // value is written (E0277))
        if let Some(u) = pslots.iter().filter_map(|&(_, g)| sol[g]).find(|t| matches!(t, Ty::Slice(_) | Ty::Str | Ty::Dyn(_))) {
            return err(expr_start(c), super::p6_match_drop::unsized_value(self.prog, u));
        }
        let Some(args) = sol.into_iter().collect::<Option<Vec<Ty>>>() else {
            // When the result is partially annotated, the tail expression
            // is the remaining inference site, not the closure parameters.
            if let Expr::Closure(_, _, Some(ret), body, _) = c
                && crate::ast_summary::has_infer(ret)
            {
                return Err(self.at(branch_pos(body), "type annotations needed for the closure result (E0282)".into()));
            }
            // A cast to an inferred type at the tail of an async
            // closure needs a concrete expected output type.
            if let Some(Expr::Closure(_, _, None, body, _)) = crate::ast_closure::async_closure_inner(c)
                && let tail @ Expr::Cast(_, ty) = super::borrowck::value_tail(body)
                && matches!(**ty, crate::parse::Ty::Infer)
            {
                return Err(self.at(expr_start(tail), "type annotations needed for cast target (E0282)".into()));
            }
            // In a default method, an unconstrained closure result can
            // mask a failed lookup on the trait's own receiver.
            if let Expr::Closure(_, _, _, body, _) = c
                && let Expr::MethodCall(receiver, method, _, _, sp) = super::borrowck::value_tail(body)
                && matches!(&**receiver, Expr::Path(None, path) if ident_of(path) == Some("self"))
                && let Some(tr) = self.prog.sigs.get(self.root as usize).and_then(|sig| sig.trait_of.as_deref())
                && !self.prog.bound_has_supertraits(tr) && self.prog.fns_named(method).is_none()
                && !self.prog.traits.get(tr).is_some_and(|ids| ids.iter().any(|&id|
                    self.prog.names[id as usize].rsplit("::").next() == Some(method)))
            {
                return Err(self.at(sp.at, format!("no method named `{method}` found for `&Self` (E0599){RIGID_NO_BOUND}")));
            }
            return err(SP, "cannot infer the return type of this closure; annotate it (`|..| -> T { .. }`)");
        };
        if self.user_code && self.bk.level >= 1 {
            for ((pat, _), &ty) in inputs.iter().zip(sig0.params.iter().skip(1)) {
                if matches!(pat, Pat::Tuple(_) | Pat::Ref(..)) && borrowck::moves_through_ref(prog, pat, prog.subst(ty, &args), 0) {
                    return err(closure_at(c), "cannot move out of a borrowed value in a closure parameter (E0507)");
                }
            }
        }
        // (with captures too: the future's auto traits are then its inputs' and captures', TraitDb's discharge)
        if super::p2_call::nonsuspending_async_closure(c) {
            self.nonsuspending_closures.push(cd.sid);
        }
        // (one with a parameter annotated with a lifetime, which a cast of a local holding it may coerce)
        if self.user_code && self.bk.level >= 2 && cd.captures.is_empty() && inputs.iter().any(|x| x.1.as_ref().is_some_and(crate::regions::names_lt)) && !self.clo_ann.iter().any(|x| x.0 == cd.sid) {
            self.clo_ann.push((cd.sid, c.clone()));
        }
        // (a closure with no captures where a fn pointer is expected: the address of its fn-pointer instance)
        if matches!(expected, Some(Ty::Fn(_))) && cd.captures.is_empty() {
            // (a parameter annotated with a lifetime, which the type may bind (`let _: fn(&u32) = |_: &'static u32|
            // {};`): checked from here on (rg_closure_fnptr))
            if self.user_code && self.bk.level >= 2 && !self.rg.on && self.rg.eligible && self.inline_depth == 0 && regionck::enabled() && inputs.iter().any(|x| x.1.as_ref().is_some_and(crate::regions::names_lt)) {
                self.rg_late_on();
            }
            let (iid, sig) = {
                let mut g = self.insts.lock().unwrap();
                if let Some(bounds) = param_bounds {
                    g.closure_param_bounds.insert(cid, bounds);
                    g.fx_log.push(cid);
                }
                let iid = g.request_fnptr(prog, cid, args).or_else(|e| err(SP, e))?;
                (iid, g.sig(prog, iid).clone())
            };
            self.requested.push(iid);
            let fr = self.fref(iid, &sig);
            let v = self.b.ins().func_addr(PTR, fr);
            let t = Ty::Fn(crate::types::intern_fn(crate::types::FnTy { variadic: sig.variadic, static_adt_output: sig.static_adt_output(), foreign_abi: sig.foreign_abi, is_unsafe: sig.pointer_is_unsafe(), params: sig.pointer_params().to_vec(), ret: sig.ret }));
            return Ok((Some(v), t));
        }
        let sid = prog.instantiate(cd.sid, args.clone()).or_else(|e| err(SP, e))?;
        if let Some(bounds) = param_bounds {
            let mut insts = self.insts.lock().unwrap();
            insts.closure_param_bounds.insert(cid, bounds);
            insts.fx_log.push(cid);
        }
        // (a result that holds no reference, or only those of literals: what it borrows is the closure's alone
        // (Bk::confined))
        if self.bk_on() && self.user_code {
            if let Some(&rt) = args.get(ri) {
                let removal = match c {
                    Expr::Closure(_, _, _, body, _) => self.removal_receiver(body),
                    _ => None,
                };
                let from_input = matches!((pslots.as_slice(), inputs.as_slice()), ([(0, slot)], [(Pat::Ident(false, false, name, None), _)])
                    if self.bk_returned_input(args[*slot], name, body, rt));
                if from_input {
                    let addr = c as *const Expr as usize;
                    for ln in self.bk.cap_loans.get(&addr).cloned().unwrap_or_default() {
                        self.bk.confined.insert(ln, sid);
                    }
                    for local in self.bk.cap_held.get(&addr).cloned().unwrap_or_default() {
                        self.bk_confine_capture(addr, None, local, sid);
                    }
                } else if !self.bk_ty(rt).1 || matches!(c, Expr::Closure(_, _, _, b, _) if borrowck::static_results(b))
                    || matches!((pslots.as_slice(), inputs.as_slice()), ([(0, slot)], [(Pat::Ident(false, false, name, None), _)])
                        if self.bk_tuple_views_from_input(args[*slot], name, body, rt))
                {
                    if let Some(ls) = self.bk.cap_loans.get(&(c as *const Expr as usize)).cloned() {
                        for ln in ls {
                            self.bk.confined.insert(ln, sid);
                        }
                    }
                } else if let Some(ls) = self.bk.cap_loans.get(&(c as *const Expr as usize)).cloned() {
                    // A function pointer returning a static view cannot
                    // carry the loan of its argument into an eager map result.
                    let static_call = match (c, pslots.as_slice()) {
                        (Expr::Closure(_, ps, _, body, _), [(0, slot)]) => match ps.as_slice() {
                            [(Pat::Ident(false, _, name, None), _)] => self.static_output_argument(body, name, args[*slot]),
                            _ => None,
                        },
                        _ => None,
                    };
                    let predicate = match (c, pslots.as_slice()) {
                        (Expr::Closure(_, inputs, _, body, _), [(0, slot)]) => match inputs.as_slice() {
                            [(Pat::Ident(false, _, name, None), _)] => self.closure_borrowed_predicate(body, name, args[*slot]),
                            _ => None,
                        },
                        _ => None,
                    };
                    // (a result that may hold a reference: not one to a capture of a type that holds none, which the
                    // body only reads as a value (`o.map(|i| &s[i..end])` with `end: usize`))
                    // (places that hold no reference, read by value only, `lang: frames.unit.lang` of a `frames: &mut
                    // FrameIterFrames<'ctx, R>` (addr2line): nor of what the local they are reached through holds, when
                    // the closure captures nothing else of it)
                    let held = self.bk.cap_held.get(&(c as *const Expr as usize)).cloned().unwrap_or_default();
                    // (before edition 2021, of a local captured whole: every place of it that the closure uses)
                    let read_only = |this: &Self, ln: u32| {
                        let lo = &this.bk.loans[ln as usize];
                        let l = &this.bk.locals[lo.place.local as usize];
                        let read = |place: &borrowck::BPlace| {
                            let fields: Option<Vec<String>> = place.proj.iter().filter(|x| !matches!(x, borrowck::Proj::Deref(_) | borrowck::Proj::Shr)).map(|x| match x {
                                borrowck::Proj::Field(f) => Some(f.clone()),
                                _ => None,
                            }).collect();
                            place.local == lo.place.local && fields.is_some_and(|fs| !fs.is_empty()
                                && this.place_ty(l.ty, &place.proj).is_some_and(|t| !borrowck::has_refs(this.prog, t, 0))
                                && crate::ast_closure::value_uses_only(c, &l.name, &fs))
                        };
                        if !lo.capture || lo.mutable {
                            return false;
                        }
                        if !lo.place.proj.is_empty() || this.edition() >= 2021 {
                            return read(&lo.place);
                        }
                        let Expr::Closure(_, _, _, body, _) = c else { return false };
                        let mut places = vec![];
                        this.bk_cap_paths(body, &l.name, &mut places);
                        !places.is_empty() && places.iter().all(|(place, ..)| read(place))
                    };
                    let reads: Vec<bool> = ls.iter().map(|&ln| read_only(self, ln)).collect();
                    for (at, &ln) in ls.iter().enumerate() {
                        let Some(lo) = self.bk.loans.get(ln as usize) else { continue };
                        let local = lo.place.local;
                        if reads[at] && !held.contains(&local) && ls.iter().zip(&reads).all(|(&other, read)| *read || self.bk.loans[other as usize].place.local != local) {
                            self.bk_confine_capture(c as *const Expr as usize, Some(ln), local, sid);
                            continue;
                        }
                        // (a reborrow through a parameter `env: &mut Env<'a>`, whose own lifetime is elided, of a closure
                        // that writes the regions of its result, `|| -> Result<Obj<'a>> { .. }` (jni's jni_try!))
                        if self.written_result_apart(c, rt, &self.bk.loans[ln as usize].place) {
                            self.bk_confine_capture(c as *const Expr as usize, Some(ln), local, sid);
                            continue;
                        }
                        // (one used only as the receiver of calls whose value goes nowhere, with arguments that cannot be
                        // given a borrow: the closure's value is made of none of it, also through a reference (`this.used`
                        // of `this: &mut G`, captured as `(*this).used`))
                        if lo.capture {
                            if !lo.mutable
                                && let Some(l) = self.bk.locals.get(lo.place.local as usize)
                                && matches!(l.ty, Ty::Ref(true, _))
                                && self.bk_copies_capture_fields(c, &l.name, l.ty)
                            {
                                self.bk_confine_capture(c as *const Expr as usize, Some(ln), lo.place.local, sid);
                                continue;
                            }
                            let fields = lo.place.proj.iter().skip_while(|x| matches!(x, borrowck::Proj::Deref(_)));
                            if fields.clone().all(|x| matches!(x, borrowck::Proj::Field(_)))
                                && let Some(l) = self.bk.locals.get(lo.place.local as usize)
                            {
                                let fs: Vec<String> = fields.filter_map(|x| match x {
                                    borrowck::Proj::Field(f) => Some(f.clone()),
                                    _ => None,
                                }).collect();
                                let (name, place) = (l.name.clone(), self.place_ty(l.ty, &lo.place.proj));
                                // (a `&mut` reference passed only where the fn's callable parameter takes an elided
                                // one, `|| f(env)` with `F: FnOnce(&mut Env) -> Result<T, E>` (jni): edition 2021
                                // captures `*env`, and the call's result holds nothing of it, whatever T is)
                                if matches!((l.ty, lo.place.proj.as_slice()), (Ty::Ref(true, _), [borrowck::Proj::Deref(_)]))
                                    && self.passed_to_callable_params_only(c, &name)
                                {
                                    self.bk_confine_capture(c as *const Expr as usize, Some(ln), lo.place.local, sid);
                                    continue;
                                }
                                // Nested closures reborrow a captured Vec through
                                // the outer closure environment. Reading its length
                                // or filling it through a short call cannot pass
                                // this reborrow to a collected item.
                                if lo.mutable && matches!(lo.place.proj.as_slice(), [borrowck::Proj::Deref(_)])
                                    && matches!(l.ty, Ty::Struct(s) if self.std_struct_name(s) == "Vec")
                                    && crate::ast_closure::capture_uses_only(c, &name, &[], false, &|call, mode| match mode {
                                        crate::ast_closure::CaptureBorrow::Receiver => self.bk_short_shared_receiver(call, l.ty, false),
                                        crate::ast_closure::CaptureBorrow::MutableArgument(i) => self.bk_short_mutable_method_arg(call, i),
                                        _ => false,
                                    })
                                {
                                    self.bk_confine_capture(c as *const Expr as usize, Some(ln), lo.place.local, sid);
                                    continue;
                                }
                                // The capture of an &mut receiver is a reborrow
                                // of *self. A static method result can outlive it.
                                if let (Ty::Ref(_, receiver), [borrowck::Proj::Deref(_)]) = (l.ty, lo.place.proj.as_slice())
                                    && crate::ast_closure::capture_uses_only(c, &name, &[], false, &|call, mode| {
                                        matches!(mode, crate::ast_closure::CaptureBorrow::Receiver)
                                            && self.bk_capture_method_on(call, *receiver).is_some_and(|id| self.static_result(&self.prog.sigs[id as usize]))
                                    })
                                {
                                    self.bk_confine_capture(c as *const Expr as usize, Some(ln), lo.place.local, sid);
                                    continue;
                                }
                                // Reborrowing a parser through &mut self to produce
                                // an item with its input lifetime keeps the input
                                // alive, but ends the receiver loan at the call.
                                if lo.mutable && matches!(l.ty, Ty::Ref(true, Ty::Struct(_)))
                                    && matches!(lo.place.proj.as_slice(), [borrowck::Proj::Deref(_)])
                                    && crate::ast_closure::capture_uses_only(c, &name, &[], false, &|call, mode| {
                                        matches!(mode, crate::ast_closure::CaptureBorrow::Receiver) && self.bk_mut_receiver_result_apart(call)
                                    })
                                {
                                    self.bk.confined.insert(ln, sid);
                                    self.bk.confined_as.insert(ln, lo.place.local);
                                    continue;
                                }
                                // A method on a copied field may give back references
                                // from that field without borrowing the field's slot.
                                if !lo.mutable && !fs.is_empty() && matches!(l.ty, Ty::Ref(..))
                                    && let Some(ty) = place
                                    && borrowck::is_proven_copy(self.prog, ty)
                                    && crate::ast_closure::capture_uses_only(c, &name, &fs, false, &|call, mode| {
                                        matches!(mode, crate::ast_closure::CaptureBorrow::Receiver)
                                            && self.bk_short_shared_receiver(call, ty, true)
                                    })
                                {
                                    self.bk.confined.insert(ln, sid);
                                    self.bk.confined_as.insert(ln, lo.place.local);
                                    continue;
                                }
                                if place.is_some_and(|place| crate::ast_closure::capture_discarded_calls_only(c, &name, &fs, &|call| self.bk_receiver_apart(call, place, fs.len()))) {
                                    self.bk.confined.insert(ln, sid);
                                    continue;
                                }
                            }
                        }
                        // (or of a field of a local, edition 2021's disjoint capture: `Cursor { s: self.s, .. }` with
                        // `self: Cursor<'a>` and `s: &'a [u8]`)
                        if !lo.capture || !lo.place.proj.iter().all(|x| matches!(x, borrowck::Proj::Field(_))) {
                            continue;
                        }
                        let fs: Vec<String> = lo.place.proj.iter().filter_map(|x| match x {
                            borrowck::Proj::Field(f) => Some(f.clone()),
                            _ => None,
                        }).collect();
                        let Some(l) = self.bk.locals.get(lo.place.local as usize) else { continue };
                        let (name, lt) = (l.name.clone(), l.ty);
                        if Self::bk_assertion_only(c, &name) {
                            self.bk.confined.insert(ln, sid);
                            continue;
                        }
                        if fs.is_empty() && self.bk_calls_taken_value(c, &name, lt) {
                            self.bk.confined.insert(ln, sid);
                            self.bk.confined_as.insert(ln, lo.place.local);
                            continue;
                        }
                        if let Some(receiver) = removal && fs.is_empty() {
                            if receiver == name {
                                self.bk.confined.insert(ln, sid);
                                self.bk.confined_as.insert(ln, lo.place.local);
                            } else {
                                self.bk_confine_capture(c as *const Expr as usize, Some(ln), lo.place.local, sid);
                            }
                            continue;
                        }
                        if fs.is_empty() && predicate == Some(name.as_str()) {
                            self.bk.confined.insert(ln, sid);
                            continue;
                        }
                        let Some(lt) = self.place_ty(lt, &lo.place.proj) else { continue };
                        let local = lo.place.local;
                        let mutable = lo.mutable;
                        if fs.is_empty() && self.bk_called_capture(c, local, &name, Some(ln), sid) { continue; }
                        if (fs.is_empty() && static_call == Some(name.as_str())) || self.bk_captureless_callable_receiver(c, &name, &fs) {
                            self.bk.eager_callback_loans.push(ln);
                            continue;
                        }
                        // (a pinned future the body only polls, `future.as_mut().poll(cx)` in `poll_fn(|cx| ..)`: what
                        // the result holds of it is what a poll result holds, what the future holds, not the pin's
                        // loan of it)
                        if fs.is_empty() && let Some(future) = self.pinned_future(lt, true)
                            && crate::ast_closure::pin_poll_uses_only(c, &name)
                        {
                            self.bk_confine_pin(c as *const Expr as usize, Some(ln), local, future, sid);
                            continue;
                        }
                        // (a reference passed only where the fn's callable parameter takes an elided reference,
                        // `|| f(core, context)` with `F: FnOnce(Box<Core>, &Context) -> (Box<Core>, R)`: the call's
                        // result holds nothing of it)
                        if fs.is_empty() && matches!(lt, Ty::Ref(..)) && !mutable && self.passed_to_callable_params_only(c, &name) {
                            self.bk_confine_capture(c as *const Expr as usize, Some(ln), local, sid);
                            continue;
                        }
                        // (the `Context` those polls are given, `poll(&mut cx)`: a poll result holds nothing of it)
                        if fs.is_empty() && matches!(lt, Ty::Struct(s) if self.std_struct_name(s) == "Context")
                            && crate::ast_closure::poll_context_uses_only(c, &name) && self.polls_keep_context_apart()
                        {
                            self.bk_confine_capture(c as *const Expr as usize, Some(ln), local, sid);
                            continue;
                        }
                        let (copy, refs) = self.bk_ty(lt);
                        // (or one that the body only reads plain values of, a `base: *mut u8` in `base.offset(i)` or a
                        // `v: Vec<u8>` in `v.len()`: the result holds no borrow of it)
                        if !mutable && !refs && (fs.is_empty() && self.bk_slice_of_other_capture(c, &name)
                            || matches!(c, Expr::Closure(_, _, _, body, _) if self.bk_used_by_value(body, &name)))
                        {
                            self.bk.confined.insert(ln, sid);
                            continue;
                        }
                        // Mapping a captured Option or Result by value can pass
                        // on the references it holds, but cannot return the
                        // borrow of the slot that the callback reads it from.
                        if copy && refs && !mutable && fs.is_empty()
                            && matches!(lt, Ty::Struct(id) if matches!(self.std_struct_name(id), "Option" | "Result"))
                            && self.bk_maps_capture_by_value(c, &name)
                        {
                            self.bk.confined.insert(ln, sid);
                            self.bk.confined_as.insert(ln, local);
                            continue;
                        }
                        // (a local collection of std's, or an array, of a Copy type that holds references, read only by
                        // value at an index (`(0..v.len()).map(|i| v[i])` with `v: Vec<&'a str>`), or of a type that
                        // holds references, cloned there by Clone (`v[i].clone()` of a `Vec<T>` with `T: Clone`): the
                        // copies hold what the local holds, not the loan (Bk::confined_as)). Clone's `Self` is the
                        // element's type, which the receiver's borrow is not in
                        let element = match lt {
                            _ if !(fs.is_empty() && refs && !mutable) => None,
                            Ty::Array(element, _) => Some(*element),
                            Ty::Struct(collection) => self.prog.std_collection_output(collection),
                            _ => None,
                        };
                        if element.is_some_and(|element| self.bk_ty(element).1) {
                            let own_clone = |element: Ty| match self.strip_refs(element) {
                                Ty::Struct(sid) => self.prog.self_method(sid, "clone").is_some_and(|id| {
                                    let sig = &self.prog.sigs[id as usize];
                                    sig.impl_trait.is_none() && sig.trait_of.is_none()
                                }),
                                _ => false,
                            };
                            // (and the local's own calls whose value holds no reference, `v.len()`, whose borrow of it
                            // ends there)
                            let cloned = |call: &Expr| match call {
                                Expr::MethodCall(x, m, g, a, _) if matches!(strip_paren(x), Expr::Path(..)) => {
                                    self.peek(call).is_some_and(|t| !borrowck::has_refs(self.prog, t, 0))
                                        && a.iter().all(|y| self.peek(y).is_some_and(|t| !borrowck::has_refs(self.prog, t, 0)))
                                        && g.is_empty() && self.prog.user_trait_methods(m).is_empty()
                                }
                                Expr::MethodCall(_, m, g, a, _) => m == "clone" && g.is_empty() && a.is_empty()
                                    && element.is_some_and(|element| self.peek(call) == Some(element) && !own_clone(element))
                                    && self.prog.user_trait_methods("clone").is_empty(),
                                _ => false,
                            };
                            if crate::ast_closure::index_copy_uses_only(c, &name, &cloned)
                                || (matches!(lt, Ty::Array(..)) || matches!(lt, Ty::Struct(s) if self.std_struct_name(s) == "Vec"))
                                    && element.is_some_and(|t| self.bk_copies_capture_items(c, &name, t))
                            {
                                self.bk.confined.insert(ln, sid);
                                self.bk.confined_as.insert(ln, local);
                                continue;
                            }
                        }
                        if (refs || mutable && matches!(lt, Ty::Struct(_)))
                            && crate::ast_closure::capture_uses_only(c, &name, &fs, false, &|call, mode| match mode {
                            crate::ast_closure::CaptureBorrow::Receiver => self.bk_short_shared_receiver(call, lt, false)
                                || self.bk_static_method_receiver(call),
                            crate::ast_closure::CaptureBorrow::MutableArgument(i) => self.bk_short_mutable_method_arg(call, i),
                            crate::ast_closure::CaptureBorrow::Comparison => fs.is_empty() && self.bk_key_comparison(call, lt),
                            crate::ast_closure::CaptureBorrow::ValueArgument(i) => fs.is_empty() && self.bk_lookup_argument(call, i, lt),
                            _ => false,
                        }) {
                            self.bk_confine_capture(c as *const Expr as usize, Some(ln), local, sid);
                            continue;
                        }
                        // (one that holds references, borrowed mutably only as the receiver of methods whose results
                        // borrow nothing of it: what the result holds of it is what the local holds (Bk::confined_as))
                        if refs && mutable && fs.is_empty()
                            && crate::ast_closure::capture_uses_only(c, &name, &fs, false, &|call, mode| {
                                matches!(mode, crate::ast_closure::CaptureBorrow::Receiver) && self.bk_mut_receiver_result_apart(call)
                            })
                        {
                            self.bk.confined.insert(ln, sid);
                            self.bk.confined_as.insert(ln, local);
                            continue;
                        }
                        // Before edition 2021 the whole reference is captured even when
                        // the closure only copies scalar or shared reference fields through it.
                        if self.edition() < 2021 && fs.is_empty() && matches!(lt, Ty::Ref(..)) && !mutable
                            && let Expr::Closure(_, _, _, body, _) = c
                        {
                            let mut paths = Vec::new();
                            self.bk_cap_paths(body, &name, &mut paths);
                            let mut copies_ref = false;
                            let mut through_ref = false;
                            if !paths.is_empty() && paths.iter().all(|(place, ty, mode, _)| {
                                let [borrowck::Proj::Shr | borrowck::Proj::Deref(false), fields @ ..] = place.proj.as_slice() else { return false };
                                // (`self.data.get(range)`, `&self.data[i]` of a `data: &'a [u8]` through a `&mut self`
                                // (ttf-parser's DefaultTableProvider): what the field points to, not the borrow of self)
                                if place.local == local && *mode == borrowck::CapMode::Use && self.bk_field_referent_only(c, &name, fields, *ty) {
                                    through_ref = true;
                                    return true;
                                }
                                if place.local != local || fields.is_empty() || *mode != borrowck::CapMode::Use
                                    || ty.is_none_or(|ty| !matches!(ty, Ty::Ref(false, _)) && self.bk_ty(ty) != (true, false))
                                {
                                    return false;
                                }
                                copies_ref |= matches!(ty, Some(Ty::Ref(false, _)));
                                let fields: Option<Vec<_>> = fields.iter().map(|p| match p {
                                    borrowck::Proj::Field(field) => Some(field.clone()),
                                    _ => None,
                                }).collect();
                                fields.is_some_and(|fields| crate::ast_closure::value_uses_only(c, &name, &fields))
                            }) {
                                if through_ref && let Ty::Ref(_, inner) = lt {
                                    self.bk_confine_referent(c as *const Expr as usize, Some(ln), local, *inner, sid);
                                    continue;
                                }
                                self.bk.confined.insert(ln, sid);
                                if copies_ref {
                                    self.bk.confined_as.insert(ln, local);
                                }
                                continue;
                            }
                        }
                        // If even the references inside a borrowed argument have
                        // fresh lifetimes, an explicit result cannot contain them.
                        if refs && fs.is_empty() && !mutable
                            && crate::ast_closure::capture_uses_only(c, &name, &[], false, &|call, mode| {
                                matches!(mode, crate::ast_closure::CaptureBorrow::Argument(i) if self.bk_short_shared_arg(call, i, true))
                            })
                        {
                            self.bk_confine_capture(c as *const Expr as usize, Some(ln), local, sid);
                            continue;
                        }
                        // (a reference passed on for the call only: what its referent holds)
                        if fs.is_empty() && !mutable && let Ty::Ref(false, inner) = lt && self.bk_passed_short(c, &name) {
                            self.bk_confine_referent(c as *const Expr as usize, Some(ln), local, *inner, sid);
                            continue;
                        }
                        // (one of a Copy type that holds references (`|x| (e, x)` with `e: &'static str`): what the
                        // result holds of it is what the local holds (Bk::confined_as))
                        // (or a local that is a shared reference, used through derefs of it only (`|&(a, b)|
                        // &source.as_ref()[a..b]` with `source: &'a Source` bound by a match): edition 2021 captures
                        // `*source` by reference, a reborrow of what it points to, which is what the local holds (the
                        // summary takes a parameter so, Closure::deref))
                        let deref_only = fs.is_empty() && match lt {
                            Ty::Ref(false, _) => crate::ast_closure::deref_uses_only(c, &name),
                            Ty::Ref(true, Ty::Struct(target)) if self.rg_on()
                                && bound.as_deref().and_then(|(text, _, _)| text.split_once("->"))
                                    .is_some_and(|(_, output)| output.contains('\''))
                                && self.closure_returns_argument_result(c, rt) => crate::ast_closure::deref_uses_only_by(c, &name, Some(&|method| {
                                self.prog.self_method(*target, method).is_some_and(|id| self.prog.sigs[id as usize].impl_trait.is_none())
                                    && self.prog.user_trait_methods(method).is_empty()
                                    && self.prog.ref_own_method(lt, method).is_none()
                            })),
                            _ => false,
                        };
                        // (a struct captured whole, before edition 2021: by each of the fields the closure uses)
                        let parts = Some(()).filter(|_| self.edition() < 2021 && fs.is_empty() && !mutable && matches!(lt, Ty::Struct(_)))
                            .and_then(|_| self.bk_captured_fields(c, &name, local))
                            .unwrap_or_else(|| vec![(fs.clone(), lt)]);
                        if deref_only || parts.iter().all(|(fs, lt)| {
                            let (lt, (copy, refs)) = (*lt, self.bk_ty(*lt));
                            crate::ast_closure::capture_uses_only(c, &name, fs, !refs || copy, &|call, mode| match mode {
                                crate::ast_closure::CaptureBorrow::Receiver => self.bk_short_shared_receiver(call, lt, true),
                                crate::ast_closure::CaptureBorrow::EagerCallback => {
                                    let Expr::MethodCall(recv, method, _, _, _) = call else { return false };
                                    if self.prog.user_trait_methods(method).iter().any(|(_, by_ref)| by_ref.is_none()) { return false; }
                                    // Resolve the adapter from the closure input type. The parameter
                                    // is not a local of the enclosing function.
                                    let [(0, slot)] = pslots.as_slice() else { return false };
                                    let [(Pat::Ident(false, _, param, None), _)] = inputs.as_slice() else { return false };
                                    let Expr::MethodCall(base, getter, generics, actual, _) = strip_paren(recv) else { return false };
                                    if !generics.is_empty() || !actual.is_empty()
                                        || !matches!(strip_paren(base), Expr::Path(None, p) if ident_of(p) == Some(param.as_str()))
                                        || crate::ast_closure::binds_name(body, param, 0)
                                    {
                                        return false;
                                    }
                                    let Ty::Struct(id) = args[*slot] else { return false };
                                    let Some(mid) = self.prog.self_method_of(id, getter) else { return false };
                                    let sig = &self.prog.sigs[mid as usize];
                                    !sig.is_generic() && !sig.is_unsafe && !sig.is_extern && sig.impl_trait.is_none() && sig.trait_of.is_none()
                                        && sig.params.as_slice() == [Ty::Struct(id)]
                                        && !self.prog.overloads.contains_key(&self.prog.names[mid as usize])
                                        && matches!(sig.ret, Ty::Struct(opt) if self.std_struct_name(opt) == "Option")
                                }
                                // str::strip_prefix and strip_suffix return a view of the closure
                                // parameter. Only the adapter itself can keep the pattern borrowed.
                                crate::ast_closure::CaptureBorrow::Argument(0)
                                    if let [(0, slot)] = pslots.as_slice()
                                        && let [(Pat::Ident(false, _, param, None), _)] = inputs.as_slice()
                                        && matches!(self.strip_refs(args[*slot]), Ty::Str)
                                        && let Expr::MethodCall(recv, method, generics, actual, _) = call
                                        && matches!(method.as_str(), "strip_prefix" | "strip_suffix")
                                        && generics.is_empty() && actual.len() == 1
                                        && matches!(strip_paren(recv), Expr::Path(None, path) if ident_of(path) == Some(param.as_str()))
                                        && !crate::ast_closure::binds_name(body, param, 0)
                                        && self.prog.user_trait_methods(method).is_empty() => true,
                                // A method called on a callback's own input can copy data from
                                // a short shared argument without retaining the argument's borrow.
                                crate::ast_closure::CaptureBorrow::Argument(0)
                                    if let [(0, slot)] = pslots.as_slice()
                                        && let [(Pat::Ident(false, _, param, None), _)] = inputs.as_slice()
                                        && !crate::ast_closure::binds_name(body, param, 0)
                                        && self.bk_input_update(call, param, args[*slot]) => true,
                                crate::ast_closure::CaptureBorrow::Argument(i) => self.bk_short_shared_arg(call, i, false)
                                    || self.bk_kept_by_no_result(call, i) || self.bk_short_shared_method_arg(call, i),
                                crate::ast_closure::CaptureBorrow::Nested => !regionck::may_hold_closure(self.prog, rt, 0),
                                crate::ast_closure::CaptureBorrow::MutableArgument(_) | crate::ast_closure::CaptureBorrow::ValueArgument(_) | crate::ast_closure::CaptureBorrow::Callee | crate::ast_closure::CaptureBorrow::Comparison => false,
                            })
                        }) {
                            self.bk.confined.insert(ln, sid);
                            if refs {
                                self.bk.confined_as.insert(ln, local);
                            }
                        }
                    }
                }
                // (what it holds by value (a closure the call consumes, `|| f(core, context)`): a pinned future it only
                // polls, or a reference it only passes where the fn's callable parameter takes an elided reference)
                if self.bk_ty(rt).1 && let Some(held) = self.bk.cap_held.get(&(c as *const Expr as usize)).cloned() {
                    for local in held {
                        let Some(l) = self.bk.locals.get(local as usize) else { continue };
                        let (name, lt) = (l.name.clone(), l.ty);
                        if name.starts_with('<') || !cd.captures.contains(&name) {
                            continue;
                        }
                        if self.bk_called_capture(c, local, &name, None, sid) { continue; }
                        if removal.is_some_and(|receiver| receiver != name) {
                            self.bk_confine_capture(c as *const Expr as usize, None, local, sid);
                            continue;
                        }
                        if let Some(future) = self.pinned_future(lt, true).filter(|_| crate::ast_closure::pin_poll_uses_only(c, &name)) {
                            self.bk_confine_pin(c as *const Expr as usize, None, local, future, sid);
                        } else if matches!(lt, Ty::Ref(..)) && self.passed_to_callable_params_only(c, &name)
                            || matches!(lt, Ty::Ref(false, _)) && crate::ast_closure::capture_uses_only(c, &name, &[], false, &|call, mode| {
                                matches!(mode, crate::ast_closure::CaptureBorrow::ValueArgument(i) if self.bk_lookup_argument(call, i, lt))
                                    || matches!(mode, crate::ast_closure::CaptureBorrow::Comparison) && self.bk_key_comparison(call, lt)
                            })
                        {
                            self.bk_confine_capture(c as *const Expr as usize, None, local, sid);
                        } else if let Ty::Ref(false, inner) = lt && self.bk_passed_short(c, &name) {
                            self.bk_confine_referent(c as *const Expr as usize, None, local, *inner, sid);
                        }
                    }
                }
            }
        }
        // (the parameters its result is made of: a call's result holds what those arguments borrow)
        if self.user_code && self.bk.level >= 2 && !self.clo_ret_from.iter().any(|x| x.0 == cd.sid) {
            if let Expr::Closure(_, ins, _, body, _) = c {
                let names: Vec<(String, usize)> = ins.iter().enumerate().filter_map(|(i, (p, _))| match p {
                    Pat::Ident(false, _, n, None) => Some((n.clone(), i)),
                    _ => None,
                }).collect();
                let mut from = vec![];
                borrowck::closure_ret_params(body, &names, &mut from, 0);
                let mut retains = !cd.captures.is_empty() && borrowck::closure_value_uses(body, &cd.captures, 0);
                // For a direct forwarding call, use the same argument
                // separation as a call outside the closure. A capture
                // used as a diagnostic label is held by the closure,
                // but a returned generic payload comes from the caller.
                if retains && let Expr::Call(f, args) = strip_paren(body)
                    && let Expr::Path(None, path) = strip_paren(f)
                    && !names.iter().any(|(name, _)| path.segs.len() == 1 && path.segs[0].name == *name)
                    && let Some(id) = self.fn_item(f)
                    && self.prog.item_of[id as usize].is_some_and(|i| i < self.prog.prelude_from)
                    && let sig = &self.prog.sigs[id as usize]
                    && sig.params.len() == args.len() && !sig.has_self
                    && args.iter().all(|arg| matches!(strip_paren(arg), Expr::Path(None, _)))
                {
                    retains = false;
                    for (i, (arg, &param)) in args.iter().zip(&sig.params).enumerate() {
                        if !self.bk_ret_from(id, i) && !self.bk_param_flows(id, i)
                            && (self.bk_arg_apart(id, i) || self.elided_argument_apart(id, sig, i, param)) {
                            continue;
                        }
                        borrowck::closure_ret_params(arg, &names, &mut from, 0);
                        retains |= borrowck::closure_value_uses(arg, &cd.captures, 0);
                    }
                }
                self.clo_ret_from.push((cd.sid, from));
                if !cd.captures.is_empty() && !retains {
                    self.clo_ret_no_caps.push(cd.sid);
                }
            }
        }
        // (made where nothing was expected: a parameter with no type written that is a reference has one region,
        // not one for each call (see call_fn_inner))
        if hint.is_none() && (expected.is_none() || own_type) && self.user_code && self.bk.level >= 2 && regionck::enabled() {
            // Writing &_, like &T, introduces a fresh lifetime per call even
            // though inference still needs a slot for the pointee.
            let refs: Vec<usize> = pslots.iter().filter(|&&(i, g)| {
                matches!(args.get(g), Some(Ty::Ref(..))) && !matches!(inputs[i].1, Some(crate::parse::Ty::Ref(..)))
            }).map(|&(i, _)| i).collect();
            if !refs.is_empty() {
                self.hr_lost.retain(|x| x.0 != cd.sid);
                self.hr_lost.push((cd.sid, refs));
                // (`|y| y`: its result's type is its parameter's, regions and all)
                let Expr::Closure(_, ins, _, body, _) = c else { unreachable!() };
                let ret_param = match strip_paren(body) {
                    Expr::Path(None, bp) if bp.segs.len() == 1 => ins.iter().position(|(p, _)| matches!(p, Pat::Ident(_, _, n, None) if *n == bp.segs[0].name)),
                    _ => None,
                };
                self.clo_ret_param.retain(|x| x.0 != cd.sid);
                if let Some(&(_, g)) = ret_param.and_then(|i| pslots.iter().find(|x| x.0 == i)) {
                    self.clo_ret_param.push((cd.sid, g));
                }
                // (what its body stores of its parameters in what it captures: `|input| x.0 = input`)
                let names: Vec<(String, usize)> = pslots.iter().filter_map(|&(i, g)| match &ins.get(i)?.0 {
                    Pat::Ident(_, _, n, None) => Some((n.clone(), g)),
                    _ => None,
                }).collect();
                let link = self.clo_ret_param.iter().find(|x| x.0 == cd.sid).map(|x| x.1);
                // (what its body requires of its parameters (`let y: &'static u32 = x;`): checked from here on, so
                // its calls' arguments are)
                let mut reqs = vec![];
                regionck::closure_reqs(body, &names, &mut reqs);
                if !reqs.is_empty() && !self.rg.on && self.rg.eligible && self.inline_depth == 0 {
                    self.rg_late_on();
                }
                self.rg_closure_stores(cd.sid, &args, link, body, &names, &cd.captures);
                self.rg_closure_reqs(cd.sid, &args, &reqs);
            }
        }
        // (a body with a `let` whose annotation writes `'static`: the function is checked from here on, as for its own
        // `let x: &'static T`, so what the closure captures has its trees)
        let ann_static = self.user_code && self.bk.level >= 2 && !cd.captures.is_empty() && matches!(c, Expr::Closure(_, _, _, b, _) if crate::regions::annotates_static(b));
        // (or one whose body writes a lifetime (`let y: &'static u32 = &c;`, `W::<&'a u32>`), with nothing else that
        // asks for its body to be checked: it is, with the function's regions)
        let writes_lt = !ann_static
            && self.user_code
            && self.bk.level >= 2
            && !to_prelude
            && bound.is_none()
            && !inputs.iter().any(|x| x.1.is_some())
            && regionck::enabled()
            && matches!(c, Expr::Closure(_, _, _, b, _) if crate::regions::writes_lifetime(b));
        // (or a parameter annotated with a lifetime where a bound gives the signature (`|x: &'static u32|` for
        // `F: Fn(&u32)`): rg_closure_sig relates the two)
        // (or a fn pointer type where the bound writes one: `|x: fn(&u32)|` for `for<'a> FnOnce(fn(&'a u32))`)
        let ann_lt = bound.is_some()
            && self.user_code
            && self.bk.level >= 2
            && !to_prelude
            && inputs.iter().any(|x| x.1.as_ref().is_some_and(|t| crate::regions::names_lt(t) || (crate::regions::has_fn_ptr(t, 0) && bound.as_ref().is_some_and(|b| b.0.contains("fn")))));
        if (ann_static || writes_lt || ann_lt) && !self.rg.on && self.rg.eligible && self.inline_depth == 0 && regionck::enabled() {
            self.rg_late_on();
        }
        // (the region signature its body is checked with: from a bound not the prelude's, else from annotated
        // parameters)
        // (or an `async fn`'s body, which `__exr_async` of the prelude takes: its result is the fn's output)
        let async_body = self.rg.async_body != 0 && self.rg.async_body == c as *const Expr as usize && self.rg_on();
        // An adapter consumes its item by value. A ref pattern borrows that
        // local, so relate the call arguments to any captured lifetime even
        // though the adapter's own prelude signature elides these regions.
        let borrowed_input = to_prelude && inputs.iter().any(|(pat, _)| borrowck::pat_binds_ref(pat));
        if self.user_code && self.bk.level >= 2 && (!to_prelude || async_body || borrowed_input) && (bound.is_some() || inputs.iter().any(|x| x.1.is_some()) || (self.rg_on() && (!cd.captures.is_empty() || writes_lt))) && regionck::enabled() {
            if let Some((ps, r)) = self.closure_sig(Ty::Struct(sid)) {
                self.rg_closure_sig(c, cid, &ps, r, if borrowed_input { None } else { bound.map(|b| *b) });
            }
        }
        // The body is checked and compiled even if it is never called (--gc-sections removes it when unused)
        {
            let mut g = self.insts.lock().unwrap();
            let iid = g.request(prog, cid, args).or_else(|e| err(SP, e))?;
            drop(g);
            self.requested.push(iid);
        }
        let st = Ty::Struct(sid);
        if let Expr::Closure(_, _, _, cbody, csp) = c {
            // (an async closure's at its `async`, as rustc's: where the lowered `__exr_async(..)` call's path is)
            let at = match (crate::ast_closure::async_closure_inner(c), &**cbody) {
                (Some(_), Expr::Call(f, _)) if let Expr::Path(None, p) = &**f => p.pos,
                _ => *csp,
            };
            if !self.bk.clo_at.iter().any(|x| x.0 == st) {
                self.bk.clo_at.push((st, at));
            }
        }
        // (a closure that moves what it captures out of itself is `FnOnce`)
        if self.bk.fnonce_sure.contains(&(c as *const Expr as usize)) {
            if !self.bk.fnonce.contains(&st) {
                self.bk.fnonce.push(st);
            }
            // (told to every body: another closure that holds this one calls it by value in its own body)
            let mut g = self.insts.lock().unwrap();
            if g.fnonce_clo.insert(cid) {
                g.fx_log.push(cid);
            }
        }
        // (one made inside a closure made before the call whose bound names it, Insts::kind_made: its body gave its
        // kind, which must be the bound's)
        if let (Some(want), Expr::Closure(.., csp)) = (need_kind, c) {
            let has = if self.bk.fnonce_sure.contains(&(c as *const Expr as usize)) {
                Some("FnOnce")
            } else if want == "Fn" && self.bk.fnmut_exprs.contains(&(c as *const Expr as usize)) {
                Some("FnMut")
            } else {
                None
            };
            if let Some(has) = has {
                return Err(self.at(*csp, format!("expected a closure that implements the `{want}` trait, but this closure only implements `{has}` (E0525)")));
            }
        }
        // (a closure that mutates its captures is `FnMut`; one that holds a `&mut` of them is not `Copy`)
        if self.bk.fnmut_exprs.contains(&(c as *const Expr as usize)) && !self.bk.fnonce_exprs.contains(&(c as *const Expr as usize)) {
            if !self.bk.fnmut.contains(&st) {
                self.bk.fnmut.push(st);
            }
            let unique = self.bk.cap_loans.get(&(c as *const Expr as usize)).is_some_and(|ls| ls.iter().any(|&l| self.bk.loans[l as usize].mutable));
            if unique {
                self.bk.ty_info.insert(st, (false, true));
            }
        }
        // (an async closure's kind as rustc's: `AsyncFnOnce` where its future's body moves a capture (fnonce_sure's
        // for one without `move`), `AsyncFnMut` where it mutates one)
        if async_closure && self.bk_on() {
            // A future may borrow the environment while polling, but its
            // output cannot expose a reference to the owned environment.
            if *by_move && let Some(Expr::Closure(_, _, _, future, _)) = crate::ast_closure::async_closure_inner(c)
                && let Expr::Block(_, _, block) = future.as_ref()
                && let Some(crate::parse::Stmt::Expr(tail, false)) = block.stmts.last()
                && let Expr::Ref(_, value) = strip_paren(tail)
                && let Expr::Path(None, path) = strip_paren(value)
                && let Some(name) = ident_of(path)
                && cd.captures.iter().any(|n| n == name)
            {
                return Err(self.at(path.pos, format!("lifetime may not live long enough: a reference to captured `{name}` escapes the async closure")));
            }
            let ca = c as *const Expr as usize;
            let once = self.bk.async_once.iter().any(|x| x.0 == ca);
            let kind = if once { "AsyncFnOnce" } else if self.bk.fnmut_exprs.contains(&ca) { "AsyncFnMut" } else { "AsyncFn" };
            if !self.bk.async_kinds.iter().any(|x| x.0 == st) {
                self.bk.async_kinds.push((st, kind));
            }
            // (its future borrows the closure's captures: an `async move` closure's each one it does not move out, a
            // closure's that it mutates (`async || x += 1`). Not a shared reference it uses through derefs of it only
            // (`*r + 2`, `r.len()`): the future borrows what it points to, as rustc's does, where `let y = r;` or `&r`
            // borrows the capture itself)
            let lends = if *by_move {
                cd.captures.iter().zip(&caps).any(|(n, &(_, t))| !self.bk.async_once.iter().any(|x| x.0 == ca && x.1 == *n)
                    && !self.async_copies_references(c, n, t))
            } else {
                kind == "AsyncFnMut"
            };
            if lends && !self.bk.async_lends.contains(&st) {
                self.bk.async_lends.push(st);
            }
        }
        self.rg_closure(c, st);
        let a = self.temp(st);
        let fields = prog.structs[sid as usize].fields.clone();
        let mut field_captures = field_captures.into_iter().peekable();
        for (i, ((loc, t), (_, ft, off))) in caps.into_iter().zip(fields).enumerate() {
            if field_captures.peek().is_some_and(|(index, _)| *index == i) {
                let (_, field) = field_captures.next().unwrap();
                let name = &cd.captures[i];
                if matches!(field, "*" | "**") {
                    // Reborrow the original pointee now, before the binding can be reassigned.
                    let place = match loc {
                        Loc::Var(v) => Place::Var(v, t),
                        l => Place::Mem(self.loc_addr(l).unwrap(), 0, t),
                    };
                    let (mut value, _) = self.read(place);
                    if field == "**" { value = self.read(Place::Mem(value.unwrap(), 0, ft)).0; }
                    self.write(Place::Mem(a, off as i32, ft), value);
                    continue;
                }
                if let Ty::Struct(sid) = t && prog.structs[sid as usize].is_enum {
                    // A Copy field of the sole variant, selected by pattern_capture.
                    let index = field.parse::<usize>().unwrap();
                    let offset = prog.structs[sid as usize].variants[0].fields[index].2;
                    let addr = self.loc_addr(loc).unwrap();
                    let (value, _) = self.read(Place::Mem(addr, offset as i32, ft));
                    self.write(Place::Mem(a, off as i32, ft), value);
                    continue;
                }
                // (a dotted path, `inner.zone` of `self.inner.zone`: each field of the one before it)
                let mut path = path_expr(name);
                let mut owner = t;
                for part in field.split('.') {
                    if let Ty::Struct(sid) = owner {
                        self.field_privacy(sid, part, *pos)?;
                        owner = self.prog.field(sid, part).map_or(Ty::Unit, |f| f.0);
                    }
                    path = Expr::Field(Box::new(path), part.to_owned(), Default::default());
                }
                if !self.bk_ty(ft).0 {
                    let first = self.scopes.iter().flat_map(|scope| scope.iter())
                        .find(|binding| binding.0 == *name).map(|binding| binding.1);
                    if first == Some(loc) && self.caps.iter().any(|cap| cap.0 == *name && cap.2) {
                        return err(SP, "cannot move out of a field captured by reference (E0507)");
                    }
                    self.drop_move_check(&path)?;
                }
                // bk_capture has already recorded this access, including its move.
                self.bk.place_depth += 1;
                let place = self.place(&path);
                self.bk.place_depth -= 1;
                let (value, _) = self.read(place?);
                self.write(Place::Mem(a, off as i32, ft), value);
                if !self.bk_ty(ft).0 {
                    self.mark_moved(&path);
                }
                continue;
            }
            if capture_modes[i] {
                let p = match loc {
                    Loc::Var(v) => Place::Var(v, t),
                    Loc::Zst(_) => Place::Zst(t),
                    Loc::ForTail(_) => unreachable!("loop tail is not a binding"),
                    l => Place::Mem(self.loc_addr(l).unwrap(), 0, t),
                };
                let (v, _) = self.read(p);
                self.write(Place::Mem(a, off as i32, ft), v);
                // (a copy of which the body uses only `Copy` parts (bk_capture): its other parts are emptied, so that
                // dropping the closure frees nothing, and the variable is not moved)
                if copy_caps.get(i).copied().unwrap_or(false) {
                    let dst = self.addr_plus(a, off as i32);
                    self.zero_drop_parts(dst, t);
                    continue;
                }
                if self.needs_drop(t) {
                    // (a capture of the enclosing closure moved into this one: as for moving it out, the
                    // enclosing closure's slot becomes empty)
                    // (the cap binding is the first one of that name: a later `let` shadows it)
                    let first = self.scopes.iter().flat_map(|s| s.iter()).find(|b| b.0 == cd.captures[i]).map(|b| b.1);
                    if let Some(c) = self.caps.iter().find(|c| c.0 == cd.captures[i] && first == Some(loc)) {
                        // (in the body that owns its environment the capture is a local with its drop flag: moved
                        // as one, with no need to empty it)
                        let zeroable = self.zeroable(t);
                        if c.2 {
                            return err(SP, "moving a captured value out of a closure is not supported");
                        }
                        // (the entry that borrows the environment: not run for a closure that gives away such a
                        // capture, see the read of one)
                        if !zeroable && !self.once_env {
                            self.b.ins().trap(TrapCode::unwrap_user(1));
                            let _ = self.dead();
                        }
                        if zeroable {
                            if let Some(dst) = self.loc_addr(loc) {
                                self.zero(dst, t);
                            }
                        }
                    }
                    self.mark_moved_loc(loc);
                }
            } else {
                let addr = match loc {
                    Loc::Zst(_) => self.b.ins().iconst(PTR, 0),
                    Loc::ForTail(_) => unreachable!("loop tail cannot be captured"),
                    Loc::Var(_) => {
                        return err(SP, "internal: captured variable is not in memory");
                    }
                    l => self.loc_addr(l).unwrap(),
                };
                self.store_scalar(ft, addr, a, off as i32);
            }
        }
        Ok((Some(a), st))
    }

    /// Test default method obligations before using a method as evidence of a mutable capture.
    fn capture_method_takes_mut_self(&self, sid: u32, method: &str) -> bool {
        let prog = self.prog;
        let id = prog.self_method_of(sid, method).or_else(|| prog.applicable_self_default_method(sid, method));
        id.is_some_and(|id| {
            let sig = &prog.sigs[id as usize];
            sig.has_self && matches!(sig.params.first(), Some(Ty::Ref(true, _)))
        })
    }

    /// The first assignment to, `&mut` of, or `&mut self` method call of what the capture n itself holds (not through a
    /// reference it holds: `t.0.0 = x` with `t.0: &mut S` mutates no part of t): where, whether an assignment
    fn owned_mutation(&self, e: &Expr, n: &str) -> Option<(Sp, bool)> {
        // (not a place reached through a reference the capture holds, `*r = 1` of r: `&mut i32`; the capture itself
        // is one, `&mut r` / `r = ..`, E0596 / E0594 as for any binding not declared `mut`)
        let owned = |l: &Expr| self.bk_rooted_at_pub(strip_paren(l), n).is_some_and(|(p, t)| p.owned_len_pub() == p.proj.len() && (p.proj.is_empty() || !matches!(t, Some(Ty::Ref(..)))));
        match e {
            Expr::Assign(l, _, _) | Expr::AssignOp(_, l, _, _) => {
                // Keep the index projection so autoderef distinguishes assigning
                // an owned element from writing through a captured reference.
                let writes_owned = if matches!(strip_paren(l), Expr::Index(..)) {
                    let capture = self.lookup(n).and_then(|(loc, _)| self.bk.by_loc.get(&loc));
                    let mut indexed = &**l;
                    loop {
                        if let Some((p, t)) = self.bk_place(indexed) {
                            let through_reference = !std::ptr::eq(indexed, &**l) && matches!(t, Some(Ty::Ref(..)));
                            break capture == Some(&p.local) && p.owned_len_pub() == p.proj.len() && !through_reference;
                        }
                        let Expr::Index(base, _, _) = strip_paren(indexed) else { break false };
                        indexed = base;
                    }
                } else {
                    owned(l)
                };
                if writes_owned {
                    return Some((borrowck::pos(e), true));
                }
            }
            Expr::Ref(true, l) => {
                if owned(l) {
                    return Some((borrowck::pos(e), false));
                }
            }
            Expr::MethodCall(r, m, ..) => {
                if owned(r) {
                    let mut_self = match self.bk_rooted_at_pub(strip_paren(r), n) {
                        Some((_, Some(Ty::Struct(sid)))) => self.capture_method_takes_mut_self(sid, m),
                        _ => false,
                    };
                    if mut_self {
                        return Some((borrowck::pos(e), false));
                    }
                }
            }
            _ => {}
        }
        // (a binding of the same name shadows the capture where it is in scope: `let mut x = x; x += 1;`)
        let binds = |p: &Pat| {
            let mut v = vec![];
            crate::ast_closure::pat_idents(p, &mut v);
            v.iter().any(|x| x == n)
        };
        let either = |a: Option<(Sp, bool)>, b: &mut dyn FnMut() -> Option<(Sp, bool)>| a.or_else(b);
        match e {
            Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b) => return self.owned_mutation_block(b, n),
            Expr::Closure(_, ps, _, body, _) => return if ps.iter().any(|(p, _)| binds(p)) { None } else { self.owned_mutation(body, n) },
            Expr::Match(x, arms) => {
                return either(self.owned_mutation(x, n), &mut || {
                    arms.iter().filter(|a| !binds(&a.pat)).find_map(|a| a.guard.as_ref().and_then(|g| self.owned_mutation(g, n)).or_else(|| self.owned_mutation(&a.body, n)))
                });
            }
            Expr::For(_, p, it, b) => return either(self.owned_mutation(it, n), &mut || if binds(p) { None } else { self.owned_mutation_block(b, n) }),
            Expr::If(c, b, _) | Expr::While(_, c, b) if matches!(&**c, Expr::Let(..)) => {
                let Expr::Let(p, x) = &**c else { unreachable!() };
                let els = if let Expr::If(_, _, els) = e { els.as_deref() } else { None };
                return either(self.owned_mutation(x, n), &mut || {
                    if binds(p) { None } else { self.owned_mutation_block(b, n) }.or_else(|| els.and_then(|x| self.owned_mutation(x, n)))
                });
            }
            _ => {}
        }
        let mut found = None;
        crate::ast_closure::each_child_pub(e, &mut |c| {
            if found.is_none() {
                found = self.owned_mutation(c, n);
            }
        });
        found
    }

    /// owned_mutation in a block's statements: a `let` of the same name ends the search
    fn owned_mutation_block(&self, b: &crate::parse::Block, n: &str) -> Option<(Sp, bool)> {
        for st in &b.stmts {
            match st {
                crate::parse::Stmt::Let(p, _, init, els, _) => {
                    if let Some(f) = init.as_ref().and_then(|x| self.owned_mutation(x, n)).or_else(|| els.as_ref().and_then(|b| self.owned_mutation_block(b, n))) {
                        return Some(f);
                    }
                    let mut v = vec![];
                    crate::ast_closure::pat_idents(p, &mut v);
                    if v.iter().any(|x| x == n) {
                        return None;
                    }
                }
                crate::parse::Stmt::Expr(x, _) => {
                    if let Some(f) = self.owned_mutation(x, n) {
                        return Some(f);
                    }
                }
                crate::parse::Stmt::Item(_) => {}
            }
        }
        None
    }

    /// The first assignment to, `&mut` of, or `&mut self` method call of a captured variable in a closure's body (a
    /// closure in it too), or call of a captured closure that is `FnMut` (`c()`, which borrows c by `&mut`): where,
    /// which, whether an assignment
    pub(crate) fn fn_mutation(&self, e: &Expr, caps: &[String]) -> Option<(Sp, String, bool)> {
        let hit = |l: &Expr| borrowck::root_local(strip_paren(l)).filter(|n| caps.iter().any(|c| c == n)).map(|n| n.to_string());
        match e {
            Expr::Assign(l, _, _) | Expr::AssignOp(_, l, _, _) => {
                if let Some(n) = hit(l) {
                    return Some((borrowck::pos(e), n, true));
                }
            }
            Expr::Ref(true, l) => {
                if let Some(n) = hit(l) {
                    return Some((borrowck::pos(e), n, false));
                }
            }
            Expr::Call(f, _) if matches!(strip_paren(f), Expr::Path(None, _)) => {
                if let Some(n) = hit(f)
                    && let Some(t @ Ty::Struct(_)) = self.peek(strip_paren(f))
                    && self.bk.fnmut.contains(&t)
                {
                    return Some((borrowck::pos(strip_paren(f)), n, false));
                }
            }
            Expr::MethodCall(r, m, ..) => {
                if let Some(n) = hit(r) {
                    // (of the receiver's own type, as owned_mutation: `w.0.touch()` is the field's `touch`, not w's)
                    let mut_self = match self.peek(strip_paren(r)) {
                        Some(Ty::Struct(sid)) => self.capture_method_takes_mut_self(sid, m),
                        _ => false,
                    };
                    if mut_self {
                        return Some((borrowck::pos(e), n, false));
                    }
                }
            }
            _ => {}
        }
        let mut found = None;
        crate::ast_closure::each_child_pub(e, &mut |c| {
            if found.is_none() {
                found = self.fn_mutation(c, caps);
            }
        });
        found
    }

    /// Makes a `&T` (address v) into a `&dyn tr` fat pointer
    /// A trait object of the text `got` may become one of `want` keeping its value: the same trait, and every auto trait
    /// `want` has is one `got` has, written or by its trait's supertraits (`trait Job: Send`: a `dyn Job` is a `dyn Job +
    /// Send`). An object of auto traits alone is the set of them (`dyn Send + Sync` is a `dyn Sync`)
    pub(crate) fn dyn_coerces(&self, got: &str, want: &str) -> bool {
        let ((gc, gs, gy), (wc, ws, wy)) = (dyn_norm(got), dyn_norm(want));
        let gives = |a: &str| gc.is_some_and(|c| self.prog.tdb.gives_auto(self.prog, c, a) == Some(true));
        let same = gc == wc || matches!((gc, wc), (Some(g), Some(w)) if self.dyn_same_but_implied(g, w));
        same && (!ws || gs || gives("Send")) && (!wy || gy || gives("Sync"))
    }

    /// Two objects of one trait that differ only in bindings its supertraits write (`dyn Foo<Out = ()>` and `dyn Foo`
    /// of `trait Foo: Bar<Out = ()>`): the same type, as in rustc (traits/object/redundant.rs). By the bindings' texts,
    /// for a trait with no parameters of its own
    fn dyn_same_but_implied(&self, g: &str, w: &str) -> bool {
        let base = dyn_base(g);
        if base != dyn_base(w) || g.contains('\'') || w.contains('\'') || !dyn_written_args(g).is_empty() || !dyn_written_args(w).is_empty() {
            return false;
        }
        let Some((tps, sups)) = self.prog.trait_super_binds.get(base) else { return false };
        if !tps.is_empty() {
            return false;
        }
        let implied: Vec<(String, String)> = sups.iter().flat_map(|s| dyn_binding_texts(s)).collect();
        let (gb, wb) = (dyn_binding_texts(g), dyn_binding_texts(w));
        let covered = |own: &[(String, String)], other: &[(String, String)]| own.iter().all(|b| other.contains(b) || implied.contains(b));
        covered(&gb, &wb) && covered(&wb, &gb)
    }

    fn static_output_argument<'a>(&self, body: &'a Expr, parameter: &str, ty: Ty) -> Option<&'a str> {
        let Ty::Fn(pointer) = self.strip_refs(ty) else { return None };
        if !pointer.static_adt_output { return None; }
        let mut call = strip_paren(body);
        while let Expr::Field(base, _, _) = call {
            call = strip_paren(base);
        }
        let Expr::Call(f, args) = call else { return None };
        if !matches!(strip_paren(f), Expr::Path(None, p) if ident_of(p) == Some(parameter)) { return None; }
        let [Expr::Ref(_, captured)] = args.as_slice() else { return None };
        let Expr::Path(None, captured) = strip_paren(captured) else { return None };
        ident_of(captured)
    }

    /// A captured predicate used only as a method argument cannot be borrowed by the
    /// result when the signature keeps the predicate apart from the returned data.
    fn closure_borrowed_predicate<'a>(&self, body: &'a Expr, parameter: &str, ty: Ty) -> Option<&'a str> {
        let Expr::MethodCall(receiver, method, generics, arguments, _) = strip_paren(body) else { return None };
        let Expr::Path(None, receiver) = strip_paren(receiver) else { return None };
        if ident_of(receiver) != Some(parameter) || !generics.is_empty() {
            return None;
        }
        let [argument] = arguments.as_slice() else { return None };
        let Expr::Ref(_, captured) = strip_paren(argument) else { return None };
        let Expr::Path(None, captured) = strip_paren(captured) else { return None };
        let Ty::Ref(mutable, Ty::Struct(owner)) = ty else { return None };
        let id = self.prog.self_method_at(*owner, method, Some(mutable))?;
        let sig = &self.prog.sigs[id as usize];
        let [Ty::Ref(..), Ty::Param(0)] = sig.params.as_slice() else { return None };
        // The method returns the receiver's concrete type. A placeholder lifetime
        // inside `FnMut(&Item<'_>)` belongs to the input of the predicate.
        if sig.ret != Ty::Struct(*owner)
            || sig.impl_trait.is_some()
            || self.prog.overloads.contains_key(&self.prog.names[id as usize])
            || sig.ret_from & crate::types::OPAQUE_FROM != 0
            || self.bk_ret_from(id, 1)
            || self.prog.fn_preds.get(&id).is_some_and(|predicates| !predicates.is_empty())
        {
            return None;
        }
        let [(_, bounds)] = sig.generics.as_slice() else { return None };
        let [bound] = bounds.as_slice() else { return None };
        let (_, _, crate::types::TySyn::Prim(Ty::Bool)) = crate::ast_summary::parse_fn_bound(bound)? else { return None };
        ident_of(captured)
    }

    #[cold]
    #[inline(never)]
    fn invalid_reference_cast(&self, source: &Expr, from: Ty, to: Ty) -> R<V> {
        err(expr_start(source), format!("casting `{}` as `{}` is invalid (E0606)", self.prog.tn(from), self.prog.tn(to)))
    }

    /// A cast that reinterprets a wrapper keeps the original metadata word.
    #[cold]
    fn incompatible_wrapped_metadata(&self, mut source: Ty, mut target: Ty) -> bool {
        fn principal<'a>(p: &Program, object: &'a str) -> Option<Option<&'a str>> {
            let head = object.split('+').next()?.trim();
            if head.is_empty() || !head.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
                return None;
            }
            Some((!crate::ast_types::is_auto_trait(head) || p.user_traits.contains(head)).then_some(head))
        }
        let mut reinterprets = false;
        let wrapper = |ty: Ty| match ty {
            Ty::Struct(sid) if ty.is_dst_struct() => Some(self.prog.base_of(sid)),
            _ => None,
        };
        for _ in 0..16 {
            let (from, to) = (wrapper(source), wrapper(target));
            if from.is_none() && to.is_none() {
                // Matching wrappers can use an unsizing coercion which changes the tail's metadata.
                return reinterprets && match (source, target) {
                    (Ty::Dyn(from), Ty::Dyn(to)) => {
                        matches!((principal(self.prog, from), principal(self.prog, to)), (Some(from), Some(to)) if from != to)
                    }
                    (Ty::Dyn(_), Ty::Slice(_) | Ty::Str) | (Ty::Slice(_) | Ty::Str, Ty::Dyn(_)) => true,
                    _ => false,
                };
            }
            reinterprets |= from != to;
            if from.is_some() {
                let Some(tail) = self.struct_tail_of(source) else { return false };
                source = tail;
            }
            if to.is_some() {
                let Some(tail) = self.struct_tail_of(target) else { return false };
                target = tail;
            }
        }
        false
    }

    /// Change the metadata to the selected supertrait table, preserving the data pointer.
    pub(crate) fn dyn_upcast(&mut self, fat: Value, got: &str, want: &str) -> Option<Value> {
        if self.dyn_coerces(got, want) {
            return Some(fat);
        }
        let ((Some(g), gs, gy), (w, ws, wy)) = (dyn_norm(got), dyn_norm(want)) else { return None };
        let gives = |name| self.prog.tdb.gives_auto(self.prog, g, name) == Some(true);
        if ws && !gs && !gives("Send") || wy && !gy && !gives("Sync") {
            return None;
        }
        let Some(w) = w else {
            // (an object of auto traits alone, the principal dropped (`Box<dyn Any + Send>` as a `Box<dyn Send>`): such
            // an object's table is the drop glue, the size and the alignment, which the principal's has after its
            // methods)
            let at = self.vtable_drop_index(crate::types::dyn_autos(got).0) * 8;
            let table = self.load_fat_metadata(fat, 0);
            let metadata = self.b.ins().iadd_imm(table, at as i64);
            let data = self.load_pointer_word(fat, 0);
            return Some(self.make_fat_v(data, metadata));
        };
        // The callable trait objects share their single call slot and the same metadata layout.
        if let (Some((gcall, gsig)), Some((wcall, wsig))) = (g.split_once('('), w.split_once('('))
            && gsig == wsig
            && matches!((gcall.trim(), wcall.trim()), ("Fn", "FnMut" | "FnOnce") | ("FnMut", "FnOnce"))
        {
            return Some(fat);
        }
        let supers = self.vtable_supers(g);
        let slot = if supers.iter().all(|s| s.text == s.key) && !w.contains('<') {
            supers.iter().position(|s| s.text == w)?
        } else {
            // (by the types of the trait's arguments, and the lifetimes as written where two have the same types)
            let want = self.vtable_super_key(w);
            supers.iter().position(|s| s.key == want.key).or_else(|| {
                let mut same = supers.iter().enumerate().filter(|(_, s)| s.types == want.types);
                match (same.next(), same.next()) {
                    (Some((k, _)), None) => Some(k),
                    _ => None,
                }
            })?
        };
        Some(self.dyn_super_table(fat, g, slot))
    }

    /// The object fat (the address of its pair) of trait object g with the table of its slot-th supertrait
    /// (vtable_supers) as its metadata
    fn dyn_super_table(&mut self, fat: Value, g: &str, slot: usize) -> Value {
        let table = self.load_fat_metadata(fat, 0);
        let offset_slot = self.prog.dyn_vtable_methods(dyn_base(g)).count() + 3 + slot;
        let biased_offset = self.b.ins().load(PTR, mf(), table, (offset_slot * 8) as i32);
        let offset = self.b.ins().iadd_imm(biased_offset, -SUPER_VTABLE_BIAS);
        let upcast = self.b.ins().iadd(table, offset);
        let data = self.load_pointer_word(fat, 0);
        self.make_fat_v(data, upcast)
    }

    /// The supertrait a call of method d through an object of `object` means, where the object's trait has d's trait
    /// more than once with other arguments: the one whose method takes the types of the call's arguments, as rustc
    /// selects it by them. The object with that supertrait's table, the supertrait's arguments and d's slot in its
    /// table. None where d's trait is there once, or the arguments fit none or more than one
    #[cold]
    #[inline(never)]
    fn repeated_super_call(&mut self, d: u32, object: &str, margs: &[Expr], fat: Value) -> Option<(Value, Vec<Ty>, usize)> {
        let dt = self.prog.sigs[d as usize].trait_of.clone()?;
        let dn = dt.rsplit("::").next().unwrap_or(&dt).to_string();
        if dyn_base(object) == dn || !reaches_super_args(self.prog, dyn_base(object)) {
            return None;
        }
        let supers = self.vtable_supers(object);
        let named: Vec<usize> = (0..supers.len()).filter(|&k| dyn_base(&supers[k].text) == dn).collect();
        if named.len() < 2 {
            return None;
        }
        let given: Vec<Option<Ty>> = margs.iter().map(|a| self.peek(a)).collect();
        let mut fits = vec![];
        for k in named {
            let (_, args) = self.dyn_trait_args(&supers[k].text);
            let mut sol: Vec<Option<Ty>> = vec![None; self.prog.sigs[d as usize].generics.len()];
            for (j, &a) in args.iter().enumerate() {
                if let Some(slot) = sol.get_mut(1 + j) {
                    *slot = Some(a);
                }
            }
            // (std's `eq` / `partial_cmp`: the right-hand side is the prelude's `Self`)
            if let Some(r) = self.cmp_rhs(d, &args) {
                sol[0] = Some(r);
            }
            let ds = &self.prog.sigs[d as usize];
            if ds.params.len() == margs.len() + 1
                && ds.params[1..].iter().zip(&given).all(|(&p, g)| g.is_some_and(|g| self.prog.partial_subst(p, &sol) == g))
            {
                fits.push((k, args));
            }
        }
        let [(k, args)] = <[_; 1]>::try_from(fits).ok()?;
        let slot = self.prog.dyn_vtable_methods(&dn).position(|m| m == d)?;
        Some((self.dyn_super_table(fat, object, k), args, slot))
    }

    /// A value converted into a `Box<dyn Error>` (`?`, `.into()`, `From::from`, `Box::new(e)`), as std's
    /// `From<E: Error>` and `From<&str>` / `From<String>` / `From<Cow<str>>` of it: a `&str`, `String` or `Cow<str>`
    /// becomes std's text error (Display is the text, Debug the string's), another `Box<dyn Error ..>` is itself (an upcast that drops auto traits), a box is
    /// made the trait object, and anything else is boxed first. None where `want` is not a `Box<dyn Error ..>`
    pub(crate) fn into_dyn_error(&mut self, v: Value, t: Ty, want: Ty, span: Sp) -> R<Option<Value>> {
        let Ty::Box(Ty::Dyn(tr)) = want else { return Ok(None) };
        if crate::types::dyn_autos(tr).0 != "Error" {
            return Ok(None);
        }
        let string = self.prog.struct_index.get("String").map(|&id| Ty::Struct(id));
        // (a Cow of str's text owned (its `into_owned`), then as a String's)
        let cow_into_owned = match t {
            Ty::Struct(id) if self.std_struct_name(id) == "__CowStr" => self.prog.self_method(id, "into_owned"),
            _ => None,
        };
        match t {
            Ty::Box(Ty::Dyn(g)) if g == tr => Ok(Some(v)),
            // (another object, `Box<dyn Error + Send + Sync>` into a `Box<dyn Error>`: std has no `From` for it, the
            // object being no sized error of its own)
            Ty::Box(d @ Ty::Dyn(_)) => err(span, format!("the size for values of type `{}` cannot be known at compilation time (E0277)", self.prog.tn(*d))),
            Ty::Box(inner) => self.to_dyn(v, *inner, tr.as_str(), span).map(Some),
            _ if matches!(t, Ty::Ref(_, Ty::Str)) || Some(t) == string || cow_into_owned.is_some() => {
                let (v, t) = match cow_into_owned {
                    Some(into_owned) => {
                        let (s, st) = self.call_fn_vals(into_owned, &[(v, t)], span)?;
                        let Some(s) = s else { return Ok(None) };
                        (s, st)
                    }
                    None => (v, t),
                };
                let (constructor, argument_type) = if Some(t) == string {
                    ("__exr_string_error", t)
                } else {
                    ("__exr_str_error", Ty::Ref(false, intern(Ty::Str)))
                };
                let (b, bt) = self.call_named(constructor, vec![], &[(v, argument_type)], span)?;
                let (Some(b), Ty::Box(inner)) = (b, bt) else { return Ok(None) };
                self.to_dyn(b, *inner, tr.as_str(), span).map(Some)
            }
            _ => {
                let (b, _) = self.call_named("__exr_box", vec![t], &[(v, t)], span)?;
                let Some(b) = b else { return Ok(None) };
                self.to_dyn(b, t, tr.as_str(), span).map(Some)
            }
        }
    }

    /// (an expression converted into a `Box<dyn Error>`: `From::from(x)`, `Box::<dyn Error>::from(x)`)
    pub(crate) fn expr_into_dyn_error(&mut self, arg: &Expr, want: Ty) -> R<Option<V>> {
        // (the program's own `impl From<X> for Box<dyn Error + ..>` for the argument's type: that impl (anyhow's
        // `From::from(e)` of an `anyhow::Error`), as the `.into()` of one)
        if let Some(t) = self.peek(arg).filter(|&t| !self.prog.has_param(t))
            && let Some(id) = self.user_from_for_box(want, t)
        {
            return self.call_fn(id, None, &[arg], None, Some(want), SP).map(Some);
        }
        let (v, t) = self.expr(arg, None)?;
        let Some(v) = v else { return Ok(Some((None, Ty::Never))) };
        Ok(self.into_dyn_error(v, t, want, SP)?.map(|d| (Some(d), want)))
    }

    pub(crate) fn to_dyn(&mut self, v: Value, t: Ty, tr: &str, span: Sp) -> R<Value> {
        let fns = self.vtable_entries(t, tr, self.prog.size_align(t), span)?;
        let k = match self.vtables.iter().position(|x| *x == fns) {
            Some(k) => k,
            None => {
                self.vtables.push(fns);
                self.vtables.len() - 1
            }
        };
        let vt = self.vtable_sym(k as u32);
        let fat = self.temp(Ty::Ref(false, intern(Ty::Dyn(crate::types::intern_str(crate::types::dyn_autos(tr).0)))));
        self.store_fat_parts(fat, v, vt);
        Ok(fat)
    }

    pub(super) fn vtable_entries(&mut self, t: Ty, tr: &str, layout: (u32, u32), span: Sp) -> R<Vec<u32>> {
        self.vtable_entries_of(t, tr, layout, span, true)
    }

    /// The table of t for the object of tr, with its supertraits' tables after it where `supers` (vtable_entries), or
    /// alone: the methods, then the drop glue, the size and the alignment
    fn vtable_entries_of(&mut self, t: Ty, tr: &str, (size, align): (u32, u32), span: Sp, supers: bool) -> R<Vec<u32>> {
        // (a `str` / `[T]` has no size for a vtable to give: `"test" as &dyn Any`, a `&[u8]` as a `&dyn Debug` (E0277,
        // cast/trait-object-size-error-14366.rs); a `dyn` itself is an upcast)
        if matches!(t, Ty::Str | Ty::Slice(_)) {
            return err(span, format!("the size for values of type `{}` cannot be known at compilation time (E0277)", self.prog.tn(t)));
        }
        // (`dyn Tr + Send` / `+ Sync`: the value's type must have them (E0277), as the object says it does; the vtable
        // is the trait's)
        let (tr, mut send, mut sync) = crate::types::dyn_autos(tr);
        // (`dyn Send` / `dyn Sync` alone: the auto trait is the object's trait)
        send |= tr == "Send";
        sync |= tr == "Sync";
        if self.user_code && send && super::p2_call::not_send(self.prog, t) {
            return err(span, format!("`{}` cannot be sent between threads safely (E0277)", self.prog.tn(super::p2_call::auto_culprit(self.prog, t, false))));
        }
        if self.user_code && sync && super::p2_call::not_sync(self.prog, t) {
            return err(span, format!("`{}` cannot be shared between threads safely (E0277)", self.prog.tn(super::p2_call::auto_culprit(self.prog, t, true))));
        }
        let mut fns = vec![];
        let callable = crate::ast_summary::parse_fn_bound(tr);
        if self.user_code && let Some((want, _, _)) = &callable
            && matches!(want.as_str(), "Fn" | "FnMut")
            && let Some((_, at)) = self.bk.clo_at.iter().find(|c| c.0 == t)
        {
            let actual = if self.bk.fnonce.contains(&t) { Some("FnOnce") }
                else if want == "Fn" && self.bk.fnmut.contains(&t) { Some("FnMut") }
                else { None };
            if let Some(actual) = actual {
                return Err(self.at(*at, format!("expected a closure that implements the `{want}` trait, but this closure only implements `{actual}` (E0525)")));
            }
        }
        // The callable vtable below points directly at the closure or
        // function-pointer shim. Its concrete signature must agree with the
        // object, even when the source was typed before the coercion.
        if self.user_code && callable.is_some()
            && let Some((inputs, result)) = self.closure_sig(t)
            && let Ok((params, output)) = self.dyn_fn_sig(tr)
        {
            let concrete = |ty| !has_hole(self.prog, ty) && !self.prog.has_param(ty)
                && !self.prog.holds_placeholder(ty, 0) && !self.prog.mentions_assoc(ty);
            if inputs.len() != params.len() || inputs.iter().zip(&params).any(|(&got, &want)|
                got != want && concrete(got) && concrete(want) && self.same(span, got, want).is_err())
            {
                return err(span, "type mismatch in callable arguments (E0631)");
            }
            if result != output && concrete(result) && concrete(output) && self.same(span, result, output).is_err() {
                return err(span, format!("expected callable to return `{}`, but it returns `{}` (E0271)", self.prog.tn(output), self.prog.tn(result)));
            }
        }
        let owns_closure = callable.as_ref().is_some_and(|(kind, _, _)| *kind == "FnOnce");
        let forward = callable.as_ref().and_then(|(kind, _, _)| {
            let mutable = kind == "FnMut";
            match t {
                Ty::Box(Ty::Dyn(source)) if self.dyn_coerces(source, tr) => {}
                Ty::Ref(m, inner) if !owns_closure && (!mutable || m) => match self.strip_refs(t) {
                    Ty::Dyn(source) if self.dyn_coerces(source, tr) => {}
                    Ty::Struct(sid) if self.prog.is_closure(self.prog.base_of(sid))
                        && !self.bk.fnonce.contains(inner) && (mutable || !self.bk.fnmut.contains(inner)) => {}
                    _ => return None,
                },
                _ => return None,
            }
            Some(if owns_closure { "__exr_fnref_once" } else if mutable { "__exr_fnref_mut" } else { "__exr_fnref" })
        });
        if let Some(prefix) = forward {
            // The concrete object is the pointer itself. Forward through it
            // while keeping its own size, alignment and drop glue in the table.
            let (params, result) = self.dyn_fn_sig(tr).or_else(|e| err(span, e))?;
            let Some(&shim) = self.prog.index.get(&format!("{prefix}{}", params.len())) else {
                return err(span, "cannot forward a callable object with more than 3 arguments");
            };
            let args = std::iter::once(t).chain(params).chain([result]).collect();
            let iid = self.insts.lock().unwrap().request(self.prog, shim, args).or_else(|e| err(span, e))?;
            self.requested.push(iid);
            fns.push(iid);
        } else if let (Some((_, bps, _)), Ty::Fn(f)) = (&callable, t) {
            // Function pointer: a prelude shim that calls it from the data (the place holding the function pointer)
            if self.user_code && f.ret.is_unsized() {
                return err(span, format!("the size for values of type `{}` cannot be known at compilation time (E0277)", self.prog.tn(f.ret)));
            }
            if bps.len() != f.params.len() {
                return err(span, format!("expected a function with {} arguments", bps.len()));
            }
            let Some(&shim) = self.prog.index.get(&format!("__exr_fnptr{}", f.params.len())) else {
                return err(span, "fn pointers with more than 3 arguments cannot be used as `dyn Fn`");
            };
            let args: Vec<Ty> = f.params.iter().copied().chain([f.ret]).collect();
            let mut g = self.insts.lock().unwrap();
            let iid = g.request(self.prog, shim, args).or_else(|e| err(span, e))?;
            drop(g);
            self.requested.push(iid);
            fns.push(iid);
        } else if callable.is_some() {
            let cid = match t {
                Ty::Struct(sid) => self.prog.closure_of_struct.get(&self.prog.base_of(sid)).copied(),
                _ => None,
            };
            // (a placeholder bounded by `Fn(..)` / `FnMut(..)` / `FnOnce(..)` (zustc check of a generic fn nothing
            // calls, `Box::new(f)` as a `Box<dyn FnMut(bool)>`): it has no body for the vtable's call to point at, and
            // the instance is only checked, never run. Its entry is left empty, as a method dyn cannot call is)
            let fn_placeholder = matches!(t, Ty::Struct(sid) if self.prog.is_placeholder(sid)
                && self.prog.structs[sid as usize].placeholder.as_ref().is_some_and(|bs| bs.iter().any(|b| crate::ast_summary::parse_fn_bound(b).is_some())));
            match cid {
                Some(cid) => {
                    let Ty::Struct(sid) = t else { unreachable!() };
                    let args = self.prog.structs[sid as usize].args.clone();
                    let mut g = self.insts.lock().unwrap();
                    let mut iid = g.request(self.prog, cid, args).or_else(|e| err(span, e))?;
                    // (a `dyn FnOnce(..)`'s call takes the closure: the entry that owns the environment, which
                    // drops what the body leaves of its captures. The object's drop entry is for one never called)
                    if owns_closure {
                        self.requested.push(iid);
                        iid = g.request_once(self.prog, iid);
                    }
                    drop(g);
                    self.requested.push(iid);
                    fns.push(iid);
                }
                None if fn_placeholder => fns.push(u32::MAX),
                None => return err(span, format!("`{}` is not a closure", self.prog.tn(t))),
            }
        } else {
            // (`dyn Foo<isize>`: the trait's own parameters are the arguments written)
            let tr0 = tr;
            let (trn, targs) = self.dyn_trait_args(tr);
            let tr = trn.as_str();
            // (`dyn Send` / `dyn Sync`: an auto trait, every type of the program's has it; no methods)
            let auto = matches!(tr, "Send" | "Sync");
            if !auto && !self.prog.traits.contains_key(tr) {
                return err(span, format!("cannot find trait `{tr}`"));
            }
            let decls = if auto { vec![] } else { self.prog.dyn_methods(tr) };
            // (a trait of the program's: by the trait solver (an impl for a reference or an array, a blanket impl with
            // where clauses); std's: implements, unless the solver knows better (`()`'s impls))
            let own = self.prog.tdb.user.contains(tr);
            // (a type with a type parameter's placeholder, in a fn whose parameters have only the bounds written on
            // them: proved by those bounds alone (`Box::new(Wrapper(p))` as a `Box<dyn Wrap>` with `impl<P: Process>
            // Wrap for Wrapper<P>` and `P` unbounded, E0277))
            let mut rigid_no = false;
            let no = if own || t == Ty::Unit {
                !self.prog.has_param(t)
                    && match self.prog.tdb.holds(self.prog, t, tr) {
                        crate::traits::Ans::No => true,
                        crate::traits::Ans::Overflow if own && self.env_rigid && self.prog.names_placeholder(t, 0) => {
                            rigid_no = self.prog.tdb.holds_rigid(self.prog, t, tr) == crate::traits::Ans::No;
                            rigid_no
                        }
                        _ => false,
                    }
            } else if let ("PartialEq" | "PartialOrd", &[r]) = (tr, targs.as_slice())
                && r != t
                && !self.prog.has_param(r)
            {
                // (std's comparison trait with another right-hand side, the table of `PartialEq<Foo>` under a `trait A:
                // PartialEq<Foo>`: the program's impl for it. The table of a supertrait, whose impl the trait's impl was
                // checked against, and a type of std's take any other impl (std's, a generic one of the program's)
                // through the glue of the entries below)
                let program = matches!(t, Ty::Struct(s) if self.std_struct_name(s).is_empty());
                supers && program && self.cmp_impl(tr, t, r).is_none()
            } else {
                !self.prog.implements(t, tr)
            };
            if !auto && no {
                // (proved of the placeholders' bounds: reported of the generic fn, as the trait solver's proofs are)
                if rigid_no {
                    return err(span, format!("the trait bound `{}: {tr}` is not satisfied {}", self.prog.tn(t), crate::traits::SOLVED_NO));
                }
                return err(span, format!("the trait `{tr}` is not implemented for `{}`", self.prog.tn(t)));
            }
            // (a trait of the program's with its arguments, by the trait solver: `Struct` to `dyn Trait<isize>` needs
            // `Struct: Trait<isize>`, not some `Trait<&str>`)
            if !auto && self.prog.tdb.user.contains(tr) && !self.prog.has_param(t) && !self.prog.names_placeholder(t, 0) {
                let b = tr0.split('+').next().unwrap_or(tr0).trim();
                if self.prog.tdb.holds(self.prog, t, b) == crate::traits::Ans::No {
                    return err(span, format!("the trait bound `{}: {}` is not satisfied (E0277)", self.prog.tn(t), crate::traits::bound_text(b)));
                }
            }
            // (E0191: every associated type of the trait is bound in the dyn type: `dyn Iterator<Item = u32>`)
            {
                let full = tr0;
                let mut missing: Vec<&str> = self.prog.assoc_bounds.keys().filter(|(t, _)| t == tr).map(|(_, n)| n.as_str()).filter(|n| {
                    !full.split(|c: char| c == '<' || c == ',').any(|a| a.trim().split('=').next().is_some_and(|x| x.trim() == *n) && a.contains('='))
                }).collect();
                missing.sort();
                if let Some(n) = missing.first() {
                    return err(span, format!("the value of the associated type `{n}` in `{tr}` must be specified (E0191)"));
                }
            }
            if let Some(m) = dyn_incompatible(self.prog, tr, &decls, false) {
                return err(span, m);
            }
            for &d in &decls {
                if !self.prog.dyn_method_has_slot(d) {
                    continue;
                }
                let ds = &self.prog.sigs[d as usize];
                // (a method dyn cannot call (`self` by value, no `self`, `where Self: Sized`, generics of its own) has
                // no entry: it is an error only where it is called through dyn. `self: Box<Self>` takes the box)
                let recv = match ds.params.first() {
                    Some(Ty::Ref(m, _)) if ds.has_self => [Ty::Ref(*m, intern(t))],
                    Some(Ty::Box(_)) if ds.has_self => [Ty::Box(intern(t))],
                    Some(&pin @ Ty::Struct(id)) if ds.has_self
                        && let Some((mutable, Ty::Param(0))) = self.prog.pinned_reference(pin) =>
                    {
                        let receiver = self.prog.instantiate(self.prog.base_of(id), vec![Ty::Ref(mutable, intern(t))])
                            .or_else(|error| err(span, error))?;
                        [Ty::Struct(receiver)]
                    }
                    Some(&receiver) if ds.has_self
                        && let Some((_, Ty::Param(0))) = self.prog.dyn_owner(receiver) =>
                    {
                        [self.prog.subst(receiver, &[t])]
                    }
                    _ => {
                        fns.push(u32::MAX);
                        continue;
                    }
                };
                let targs = self.dyn_decl_targs(d, tr, tr0, &targs);
                // (std's comparison traits written with another right-hand side, `trait A: PartialEq<Foo>`: the program's
                // impl for it, `Aimpl::<PartialEq<Foo>>::eq`, which the trait's method (the prelude's has no `Rhs`) does
                // not find by Self)
                if let Some(entry) = self.cmp_rhs_entry(d, t, &targs) {
                    fns.push(entry);
                    continue;
                }
                // (any other impl: std's, `i32: PartialEq<i32>` of `trait Foo: PartialEq<i32>` with `impl Foo for i32` or
                // `&str: PartialEq<String>`, a derived one, `E: PartialEq<E>`, or a generic one of the program's,
                // `impl<R> PartialEq<R> for Aimpl`: the glue that compares the value with the right-hand side as `==` /
                // `partial_cmp` do)
                if let Some(r) = self.cmp_rhs(d, &targs) {
                    let eq = self.prog.sigs[d as usize].trait_of.as_deref().is_some_and(|o| o.rsplit("::").next() == Some("PartialEq"));
                    if let Some(&glue) = self.prog.index.get(if eq { "__exr_eq_dyn" } else { "__exr_pcmp_dyn" }) {
                        let (fid, _) = self.resolve_call(glue, &recv, vec![Some(t), Some(r)], None, span)?;
                        fns.push(fid);
                        continue;
                    }
                }
                let ds = &self.prog.sigs[d as usize];
                // (generics of its own past those of its trait's: a supertrait's `position<P>` of Iterator through a
                // `dyn IterTrait<'a, T>` has none, whatever the object's arguments are)
                let own_from = ds.trait_of.as_deref().and_then(|dt| self.prog.trait_ngen.get(dt).or_else(|| self.prog.trait_ngen.get(dt.rsplit("::").next().unwrap_or(dt)))).copied();
                if ds.generics.len() > 1 + targs.len() || own_from.is_some_and(|n| ds.generics.len() > n) {
                    fns.push(u32::MAX);
                    continue;
                }
                // (`&0 as &dyn Display`: a type formatted by the compiler itself goes through a prelude shim that
                // formats it with `{}` / `{:?}`)
                if let Some(owner @ ("Display" | "Debug")) = ds.trait_of.as_deref() {
                    let shim = if owner == "Display" { "__exr_dyn_display" } else { "__exr_dyn_debug" };
                    if let Some(&sid) = self.prog.index.get(shim) {
                        let (fid, _) = self.resolve_call(sid, &recv, vec![Some(t)], None, span)?;
                        fns.push(fid);
                        continue;
                    }
                    // (the shim comes with a program that writes `dyn`. Where only the prelude makes the object, of a
                    // type of its own with both impls (`io::Error::get_ref`'s payload): the impl's `S::<Display>::fmt`)
                    if let Ty::Struct(s) = t
                        && let Some(&own) = self.prog.index.get(&format!("{}::<{owner}>::fmt", self.prog.structs[s as usize].name))
                        && !self.prog.sigs[own as usize].is_generic()
                    {
                        fns.push(own);
                        continue;
                    }
                }
                let mut sol = vec![None; ds.generics.len()];
                for (k, a) in targs.iter().enumerate() {
                    if let Some(slot) = sol.get_mut(1 + k) {
                        *slot = Some(*a);
                    }
                }
                // (nor one whose where clauses of std's comparison traits these arguments surely do not meet: `fn
                // bar(&self, x: &Option<T>) -> bool where Option<T>: Ord` of `impl Foo<X> for ()` with X no Ord, whose
                // body is never checked for X (where-clauses/obligation-error-propagation.rs))
                let args = std::iter::once(Some(t)).chain(sol.iter().skip(1).copied()).collect::<Option<Vec<Ty>>>();
                if self.prog.fn_preds.contains_key(&d)
                    && let Some(args) = &args
                    && self.dyn_cmp_pred_lacking(d, args, false).is_some()
                {
                    fns.push(u32::MAX);
                    continue;
                }
                let (mut fid, selected) = match self.resolve_call(d, &recv, sol, None, span) {
                    Ok(x) => x,
                    // (or a bound of the method's own on its trait's parameter, `where T: PartialOrd`)
                    Err(_) if args.as_ref().is_some_and(|args| self.dyn_param_cmp_lacking(d, args).is_some()) => {
                        fns.push(u32::MAX);
                        continue;
                    }
                    // (a method whose where clauses this type does not meet has no entry, as in rustc: `fn m(&self)
                    // where Self::A: Foo` of `impl<T> Tr for T { type A = (); }`)
                    Err(_) if self.impl_method_preds_fail(tr, d, t) => {
                        fns.push(u32::MAX);
                        continue;
                    }
                    // (std's PartialEq / PartialOrd written twice with other right-hand sides, `trait A: PartialEq<Foo>
                    // + PartialEq<Bar>`: a call goes through that supertrait's own table (repeated_super_call), whose
                    // entry is the impl for its right-hand side)
                    Err(_) if self.std_cmp_method(d) && reaches_super_args(self.prog, tr) => {
                        fns.push(u32::MAX);
                        continue;
                    }
                    Err(e) => return Err(e),
                };
                if self.user_code && tr == "Future" && !self.prog.tdb.user.contains(tr)
                    && self.prog.names[d as usize].path_tail() == Some("poll")
                    && let Ty::Struct(poll) = selected.ret && self.std_struct_name(poll) == "Poll"
                    && let &[actual] = self.prog.structs[poll as usize].args.as_slice()
                    && !self.prog.has_param(actual) && !self.prog.holds_placeholder(actual, 0)
                    && let Some((_, expected)) = self.dyn_bindings(tr0).into_iter().find(|(name, _)| name == "Output")
                    && !self.prog.has_param(expected) && !self.prog.holds_placeholder(expected, 0) && actual != expected
                {
                    return err(span, format!("type mismatch resolving `<{} as Future>::Output == {}`: it is `{}` (E0271)",
                        self.prog.tn(t), self.prog.tn(expected), self.prog.tn(actual)));
                }
                // A method of a generic impl (`impl<T> Tr for W<T>`) is instantiated further
                if (fid as usize) < self.prog.sigs.len() && self.prog.sigs[fid as usize].is_generic() {
                    let g = self.prog.sigs[fid as usize].generics.len();
                    let mut sol = vec![None; g];
                    if let Some(st) = self.prog.sigs[fid as usize].self_ty {
                        self.prog.match_ty(st, t, &mut sol);
                    }
                    fid = self.resolve_call(fid, &recv, sol, None, span)?.0;
                }
                fns.push(fid);
            }
        }
        // The last slot is the drop glue (used by the drop of `Box<dyn ..>`)
        let de = self.vtable_drop_entry(t);
        fns.push(de);
        // (then the size and the alignment: a struct with this type as its unsized tail places the tail by them,
        // size_of_val reads them)
        if size > VT_LIT_MAX {
            return err(span, format!("`{}` is too large for a trait object ({size} bytes)", self.prog.tn(t)));
        }
        fns.push(VT_LIT | size);
        fns.push(VT_LIT | align);
        if callable.is_some() {
            // Callable trait upcasts share the table. The consuming entry owns the captures,
            // while an upcast of a borrowing entry still needs to drop the environment.
            fns.push(VT_LIT | u32::from(owns_closure));
            return Ok(fns);
        }
        if !supers {
            return Ok(fns);
        }
        self.append_super_vtables(t, tr, (size, align), fns, span)
    }

    /// Each embedded table has its own method slots and relative offsets for further upcasts. A supertrait written with
    /// type arguments has the methods of the impl of those arguments (`Bar<i32>` and `Bar<bool>` of a `trait Foo<T>:
    /// Bar<i32> + Bar<T>` through `dyn Foo<bool>`), which the root's own slots do not tell apart
    fn append_super_vtables(&mut self, t: Ty, root: &str, layout: (u32, u32), original: Vec<u32>, span: Sp) -> R<Vec<u32>> {
        let supers = self.vtable_supers(root);
        if supers.is_empty() {
            let mut original = original;
            original.extend(self.vtable_call_entry(t, root, layout, span));
            return Ok(original);
        }
        if supers.len() > VT_SUPERS_MAX {
            return err(span, "trait object vtable is too large");
        }
        let root_methods: Vec<_> = self.prog.dyn_vtable_methods(dyn_base(root)).collect();
        let mut tables = vec![(None, root_methods.clone(), supers.iter().map(|s| s.key.clone()).collect::<Vec<_>>())];
        // (each supertrait's own parents with keys of the root's kind: by types where the root's are, `Leaf` of a `trait
        // Mid: Leaf` under a `trait Root: Generic<u8> + Mid`)
        let aware = reaches_super_args(self.prog, dyn_base(crate::types::dyn_autos(root).0));
        for s in &supers {
            let parents = self.vtable_supers_as(&s.text, aware).into_iter().map(|p| p.key).collect();
            tables.push((Some(s), self.prog.dyn_vtable_methods(dyn_base(&s.text)).collect(), parents));
        }
        // (a table of a trait with a callable supertrait ends with its call: vtable_call_entry)
        let calls: Vec<Option<u32>> = tables.iter().map(|(s, ..)| s.map_or(root, |s| s.text.as_str()).to_string()).collect::<Vec<_>>()
            .into_iter().map(|text| self.vtable_call_entry(t, &text, layout, span)).collect();
        let mut slots = std::collections::HashMap::new();
        let mut total = 0;
        for ((s, methods, parents), call) in tables.iter().zip(&calls) {
            slots.insert(s.map(|s| s.key.as_str()), total);
            total += methods.len() + 3 + parents.len() + usize::from(call.is_some());
        }
        if total >= (SUPER_VTABLE_BIAS as usize / 8) {
            return err(span, "trait object vtable is too large");
        }
        let metadata = &original[root_methods.len()..];
        let mut entries = Vec::with_capacity(total);
        for ((s, methods, parents), call) in tables.iter().zip(&calls) {
            // (a supertrait with arguments: its own impl's methods, as its own object's table has them; where they do
            // not resolve, the root's)
            let own = match s {
                Some(s) if s.text.contains('<') => self.vtable_entries_of(t, &s.text, layout, span, false).ok().filter(|own| own.len() >= methods.len()),
                _ => None,
            };
            for (k, decl) in methods.iter().enumerate() {
                if let Some(own) = &own {
                    entries.push(own[k]);
                    continue;
                }
                let Some(slot) = root_methods.iter().position(|d| d == decl) else {
                    return err(span, "missing supertrait method in trait object vtable");
                };
                entries.push(original[slot]);
            }
            entries.extend_from_slice(metadata);
            let here = slots[&s.map(|s| s.key.as_str())];
            for parent in parents {
                let Some(&there) = slots.get(&Some(parent.as_str())) else {
                    return err(span, "missing supertrait table in trait object vtable");
                };
                let delta = (there as i64 - here as i64) * 8;
                entries.push(VT_LIT | ((delta + SUPER_VTABLE_BIAS) as u32));
            }
            entries.extend(*call);
        }
        Ok(entries)
    }

    /// The entry a table of the object of tr ends with where tr has a callable supertrait (dyn_callable_super): what a
    /// `dyn Fn(..)` of that bound's table has first, t's call (dyn_fn_call). A type whose call has no entry (the
    /// solver proved it of tr) has an empty one
    fn vtable_call_entry(&mut self, t: Ty, tr: &str, layout: (u32, u32), span: Sp) -> Option<u32> {
        let bound = self.dyn_callable_super(crate::types::dyn_autos(tr).0)?.to_string();
        Some(self.vtable_entries_of(t, &bound, layout, span, false).ok().and_then(|own| own.first().copied()).unwrap_or(u32::MAX))
    }

    /// The supertraits whose tables the vtable of an object of `root` embeds, each once, in a fixed order. Where no
    /// trait on the way writes type arguments for its supertraits, they are plain_vtable_supers', by name. Else a
    /// supertrait written with type arguments is the object of those arguments, the writing trait's own parameters
    /// replaced by the ones it is given (`trait Foo<T>: Bar<i32> + Bar<T>` through `dyn Foo<bool>`: `Bar < i32 >` and
    /// `Bar < bool >`). Two that name the same types are one (through `dyn Foo<i32>`), unless their texts name
    /// different lifetimes (`Super<fn(&'static ())>` and `Super<for<'a> fn(&'a ())>`)
    fn vtable_supers(&mut self, root: &str) -> Vec<VtSuper> {
        let aware = reaches_super_args(self.prog, dyn_base(crate::types::dyn_autos(root).0));
        self.vtable_supers_as(root, aware)
    }

    /// vtable_supers, by the types of their arguments (`aware`) or by name
    fn vtable_supers_as(&mut self, root: &str, aware: bool) -> Vec<VtSuper> {
        let root = crate::types::dyn_autos(root).0;
        let base = dyn_base(root);
        if !aware {
            return plain_vtable_supers(self.prog, base).into_iter().map(|name| VtSuper { text: name.to_string(), key: name.to_string(), types: name.to_string() }).collect();
        }
        let root_key = self.vtable_super_key(root);
        let root_args = dyn_written_args(root);
        let mut out: Vec<VtSuper> = vec![];
        let mut pending = super_edges(self.prog, base, &root_args);
        while let Some(text) = pending.pop() {
            // (past VT_SUPERS_MAX the closure is not complete: append_super_vtables reports the table too large)
            if out.len() > VT_SUPERS_MAX {
                break;
            }
            let child = dyn_base(&text);
            if !self.prog.traits.contains_key(child) {
                continue;
            }
            let found = self.vtable_super_key(&text);
            if found.key == root_key.key || out.iter().any(|o| o.key == found.key) {
                continue;
            }
            pending.extend(super_edges(self.prog, child, &dyn_written_args(&text)));
            out.push(found);
        }
        out
    }

    /// (vtable_supers: an object's trait with the types of its arguments, and its lifetimes as written where it names
    /// any)
    fn vtable_super_key(&mut self, text: &str) -> VtSuper {
        let (name, args) = self.dyn_trait_args(text);
        let types = format!("{name}{args:?}");
        let key = if text.contains('\'') { format!("{types}{}", text.split_whitespace().collect::<String>()) } else { types.clone() };
        VtSuper { text: text.to_string(), key, types }
    }

    /// Calls the vtable's idx-th entry. fat is the address of the `&dyn`'s (data, vtable)
    pub(crate) fn dyn_call(
        &mut self, fat: Value, idx: usize, params: &[Ty], ret: Ty, args: &[&Expr], span: Sp, caller: Option<Sp>,
    ) -> R<V> {
        self.indirect_call(Indirect::Vtable { object: fat, index: idx, caller, receiver_by_address: false, receiver_drop: None, declaration: None }, params, ret, args, span)
    }

    /// A call through a function pointer / vtable
    pub(crate) fn indirect_call(&mut self, callee: Indirect, params: &[Ty], ret: Ty, args: &[&Expr], span: Sp) -> R<V> {
        if self.user_code && ret.is_unsized() {
            return Err(self.at(span, format!("cannot move a value of type `{}` (E0161)", self.prog.tn(ret))));
        }
        let variadic = matches!(callee, Indirect::Ptr(_, _, true));
        let (args, tail) = if variadic && args.len() > params.len() { args.split_at(params.len()) } else { (args, &[][..]) };
        if params.len() != args.len() {
            return err(span, format!("expected {} arguments, found {}", params.len(), args.len()));
        }
        let mut sig = self.prog.sigs[0].clone();
        let env = matches!(callee, Indirect::Vtable { .. });
        sig.params = env.then_some(Ty::Ptr(false, intern(Ty::U8))).into_iter().chain(params.iter().copied()).collect();
        sig.ret = ret;
        sig.is_main = false;
        sig.is_extern = false;
        sig.extern_rust = false;
        sig.foreign_abi = matches!(callee, Indirect::Ptr(_, true, _));
        sig.variadic = variadic;
        let data = match callee {
            Indirect::Vtable { object, receiver_by_address, .. } => {
                let pointer = self.load_pointer_word(object, 0);
                if receiver_by_address {
                    // Concrete Pin<&T>, Rc<T> and Arc<T> are one-pointer aggregates.
                    let receiver = self.temp(Ty::Ptr(false, intern(Ty::U8)));
                    self.b.ins().store(mf(), pointer, receiver, 0);
                    Some(receiver)
                } else {
                    Some(pointer)
                }
            }
            Indirect::Ptr(..) => None,
        };
        let declaration = match callee {
            Indirect::Vtable { declaration, .. } if self.bk_on() && self.bk_ty(ret).1 => declaration,
            _ => None,
        };
        let mut vals = vec![];
        let mut reborrows = vec![];
        for (index, (a, &pt)) in args.iter().zip(params).enumerate() {
            // A fresh reference input cannot supply a loan to an independent result.
            let apart = declaration.is_some_and(|id| {
                let sig = &self.prog.sigs[id as usize];
                let param = sig.params[index + 1];
                !self.bk_ret_from(id, index + 1)
                    && self.elided_argument_apart(id, sig, index + 1, param)
            });
            let outer_apart = !apart && matches!(pt, Ty::Ref(..)) && declaration.is_some_and(|id| {
                let from = self.prog.sigs[id as usize].ret_from;
                from & crate::types::OPAQUE_FROM == 0
                    && !self.bk_ret_from(id, index + 1)
                    && self.bk_ret_skips_reference_region(id, index + 1)
            });
            if apart || outer_apart {
                self.bk_frame();
            }
            let result = self.expr(a, Some(pt));
            let loan = match (&result, pt) {
                (Ok((_, actual)), Ty::Ref(mutable, _)) if *actual != Ty::Never => self.bk_reborrow_arg(a, mutable, false),
                _ => None,
            };
            if apart || outer_apart {
                let mut sources = self.bk_frame_end_quiet();
                if outer_apart {
                    // Keep loans inside the referent in the result. Only the borrow made for the call ends here.
                    let outer = loan.or_else(|| {
                        let Expr::Ref(_, place) = strip_paren(a) else { return None };
                        self.bk.loan_of.get(&(&**place as *const Expr as usize)).copied()
                    });
                    for &source in &sources {
                        if !matches!(source, borrowck::Src::Loan(id) if outer == Some(id)) {
                            self.bk.src(source);
                        }
                    }
                }
                sources.extend(loan.map(borrowck::Src::Loan));
                self.bk_call_temp_all(&sources);
            } else if let Some(loan) = loan && !self.rg.on {
                // The result may hold the argument's reborrow when region checking is off.
                reborrows.push((index, loan));
            }
            let (mut v, mut t) = result?;
            if t == Ty::Never {
                return Ok((None, Ty::Never));
            }
            // (`&Box<T>` / `&&T` for a `&T` argument: deref coercion)
            while let (Ty::Ref(_, _), Ty::Ref(m, inner @ (Ty::Ref(..) | Ty::Box(_))), Some(val)) = (pt, t, v) {
                if t == pt || self.prog.has_param(pt) {
                    break;
                }
                v = Some(if inner.is_fat() { val } else { self.load_pointer_word(val, 0) });
                t = match inner {
                    Ty::Box(x) => Ty::Ref(m, x),
                    i => *i,
                };
            }
            // (a `*mut T` for a `*const T` argument: the same pointer)
            if let (Ty::Ptr(true, a), Ty::Ptr(false, b)) = (t, pt) {
                if a == b {
                    t = pt;
                }
            }
            // (at the argument, as an ordinary call's mismatch)
            self.same(expr_start(a), t, pt)?;
            vals.push(v);
        }
        self.bk.fnptr_reborrows = reborrows;
        let fp = match callee {
            Indirect::Vtable { object, index, .. } => {
                let vt = self.load_fat_metadata(object, 0);
                self.b.ins().load(PTR, mf(), vt, 8 * index as i32)
            }
            Indirect::Ptr(fp, _, _) => fp,
        };
        let mut cv = vec![];
        let sret = if is_sret(&sig) {
            let a = self.temp_fresh(ret);
            cv.push(a);
            Some(a)
        } else {
            None
        };
        cv.extend(data);
        for (v, &pt) in vals.into_iter().zip(params) {
            if let Some(v) = v {
                self.push_arg(&mut cv, v, pt);
            }
        }
        if variadic && self.prog.target.is_wasm() {
            if !self.wasm_variadic_args(tail, &mut cv, &mut sig)? { return Ok(self.dead()); }
        } else if !tail.is_empty() && !self.push_variadic_args(tail, &mut cv, Some(&mut sig.params))? {
            return Ok(self.dead());
        }
        if matches!(callee, Indirect::Ptr(_, true, _)) && (ret.is_agg() || params.iter().any(|t| t.is_agg())) {
            return self.c_call(CCall::Pointer(fp), &sig, cv, sret, span);
        }
        let sr = self.b.import_signature(clif_sig(self.prog, &sig));
        let previous = if let Indirect::Vtable { caller: Some(pos), .. } = callee {
            if self.custom_panic_caller_helper().is_some() {
                let location = self.panic_location(pos).unwrap_or_else(|| self.b.ins().iconst(PTR, 0));
                self.swap_custom_panic_caller(location)
            } else {
                let (line, column) = self.call_pos(pos);
                self.store_tc_caller(((line as i64) << 16) | column as i64);
                None
            }
        } else {
            // A plain fn pointer or untracked vtable slot carries no caller
            // location. A tracked implementation falls back to its declaration.
            if !self.prog.track_caller.is_empty() && self.prog.panic_handler.is_none()
                && let Some(&ci) = self.prog.const_index.get("__EXR_CALLER")
            {
                let address = self.static_sym(ci);
                let zero = self.b.ins().iconst(types::I64, 0);
                self.b.ins().store(mf(), zero, address, 0);
            }
            None
        };
        if let Indirect::Vtable { receiver_drop: Some(flag), .. } = callee {
            self.clear_flag(flag);
        }
        let call = if has_fat(&sig) {
            let args = self.abi_args(&sig, &cv);
            self.b.ins().call_indirect(sr, fp, &args)
        } else {
            self.b.ins().call_indirect(sr, fp, &cv)
        };
        self.abi_result(call, &sig, &cv);
        if ret == Ty::Never {
            self.b.ins().trap(TrapCode::unwrap_user(1));
            return Ok(self.dead());
        }
        if let Some(location) = previous {
            self.swap_custom_panic_caller(location);
        }
        if let Some(a) = sret {
            return Ok((Some(a), ret));
        }
        let r = self.b.inst_results(call).first().copied();
        Ok((r, ret))
    }

    /// Whether d is a method of std's PartialEq / PartialOrd (`eq` / `partial_cmp`), which the prelude declares with
    /// `Self` for the right-hand side
    fn std_cmp_method(&self, d: u32) -> bool {
        let sg = &self.prog.sigs[d as usize];
        let Some(owner) = sg.trait_of.as_deref() else { return false };
        let owner = owner.rsplit("::").next().unwrap_or(owner);
        matches!(owner, "PartialEq" | "PartialOrd") && !self.prog.tdb.user.contains(owner) && sg.generics.len() == 1
    }

    /// The right-hand side of method d of std's PartialEq / PartialOrd through an object whose trait writes the
    /// supertrait with one, `trait A: PartialEq<Foo>` (targs: the supertrait's arguments): the `Self` of its
    /// `other: &Self`
    pub(crate) fn cmp_rhs(&self, d: u32, targs: &[Ty]) -> Option<Ty> {
        let &[r] = targs else { return None };
        (self.std_cmp_method(d) && !self.prog.has_param(r)).then_some(r)
    }

    /// The right-hand sides that the trait of object d writes std's trait tr (PartialEq / PartialOrd) with among its
    /// supertraits (`trait A: PartialEq<Foo>`: `Foo`), whose method a comparison of the object calls through its table
    #[cold]
    pub(crate) fn dyn_cmp_rhs(&mut self, d: &str, tr: &str) -> Vec<Ty> {
        let obj = crate::types::dyn_autos(d).0;
        if self.prog.tdb.user.contains(tr) {
            return vec![];
        }
        // (an object of std's trait itself, `dyn PartialEq<u8>`: its own argument)
        if dyn_base(obj) == tr {
            return match self.dyn_trait_args(obj).1.as_slice() {
                &[r] if !self.prog.has_param(r) => vec![r],
                _ => vec![],
            };
        }
        if !reaches_super_args(self.prog, dyn_base(obj)) {
            return vec![];
        }
        let texts: Vec<String> = self.vtable_supers(obj).into_iter().filter(|s| dyn_base(&s.text) == tr && s.text.contains('<')).map(|s| s.text).collect();
        texts.iter().filter_map(|t| match self.dyn_trait_args(t).1.as_slice() {
            &[r] => Some(r),
            _ => None,
        }).collect()
    }

    /// The vtable entry of method d of std's PartialEq / PartialOrd for t with a right-hand side other than t
    /// (cmp_rhs): the program's impl for it, `Aimpl::<PartialEq<Foo>>::eq`, which the trait's method, whose `other` is
    /// `&Self`, does not find
    fn cmp_rhs_entry(&self, d: u32, t: Ty, targs: &[Ty]) -> Option<u32> {
        let r = self.cmp_rhs(d, targs).filter(|&r| r != t)?;
        let owner = self.prog.sigs[d as usize].trait_of.as_deref()?;
        self.cmp_impl(owner.rsplit("::").next().unwrap_or(owner), t, r)
    }

    /// The `eq` / `partial_cmp` of the program's impl of std's PartialEq / PartialOrd (tr) for t with right-hand side
    /// r, `impl PartialEq<Foo> for Aimpl`, when it is not generic
    fn cmp_impl(&self, tr: &str, t: Ty, r: Ty) -> Option<u32> {
        let (sr, rr) = (Ty::Ref(false, intern(t)), Ty::Ref(false, intern(r)));
        let impls = if tr == "PartialEq" { &self.prog.peq } else { &self.prog.pord };
        impls.iter().copied().find(|&f| {
            let sg = &self.prog.sigs[f as usize];
            sg.generics.is_empty() && sg.params.len() == 2 && sg.params[0] == sr && sg.params[1] == rr
        })
    }

    /// The trait of `dyn Tr<A, B, Assoc = C>` and the types of its own arguments (the bindings are left out)
    /// The trait arguments a method d takes through an object of trait trn written with targs (obj, its text): a
    /// supertrait's method takes those the supertrait is written with (`trait Bar: Foo<u8>`: Foo's `u8`; `trait Bar:
    /// for<'a> Foo<&'a ()>`: `&()`; `trait Bar<X, Y>: Foo<Y>` through `dyn Bar<u8, u64>`: `u64`), when they are all
    /// read and name no parameter; else the object's own, as before
    pub(crate) fn dyn_decl_targs(&mut self, d: u32, trn: &str, obj: &str, targs: &[Ty]) -> Vec<Ty> {
        let Some(dt) = self.prog.sigs[d as usize].trait_of.clone() else { return targs.to_vec() };
        let dn = dt.rsplit("::").next().unwrap_or(&dt).to_string();
        if trn.rsplit("::").next() == Some(dn.as_str()) || self.prog.trait_super_args.is_empty() {
            return targs.to_vec();
        }
        let obj = crate::types::dyn_autos(obj).0;
        let inner = obj.split_once('<').map(|x| x.1.trim_end().strip_suffix('>').unwrap_or(x.1)).unwrap_or("");
        let mut oargs = crate::program::written_type_args(inner);
        // (an object that leaves out arguments with defaults (`dyn Tr` of `trait Tr<A = u8, B = u64>: Sup<B, A>`): the
        // supertrait's text takes the filled ones, as `dyn Tr<u8, u64>` gives them)
        let filled: Vec<String>;
        if oargs.len() < targs.len() && self.prog.has_trait_type_defaults(trn) {
            filled = targs.iter().map(|&t| self.prog.tn(t)).collect();
            oargs = filled.iter().map(String::as_str).collect();
        }
        let Some(sup) = self.prog.super_written(trn, &oargs, &dn) else { return targs.to_vec() };
        let (_, sargs) = self.dyn_trait_args(&sup);
        let n = sup.split_once('<').map(|x| crate::program::written_type_args(x.1.trim_end().strip_suffix('>').unwrap_or(x.1)).len()).unwrap_or(0);
        if n == sargs.len() && !sargs.iter().any(|&a| self.prog.has_param(a)) { sargs } else { targs.to_vec() }
    }

    pub(crate) fn dyn_trait_args(&mut self, tr: &str) -> (String, Vec<Ty>) {
        // (the object's trait, not the auto traits it keeps: `Tr<u8> + Send`)
        let tr = crate::types::dyn_autos(tr).0;
        let Some((n, rest)) = tr.split_once('<') else {
            let n = tr.trim();
            let mut args = vec![];
            if self.prog.has_trait_type_defaults(n) && self.prog.fill_trait_type_defaults(n, Ty::Dyn(crate::types::intern_str(tr)), &mut args).is_err() {
                args.clear();
            }
            return (n.to_string(), args);
        };
        let inner = rest.trim_end().strip_suffix('>').unwrap_or(rest);
        let mut args = vec![];
        // (the arguments split at the commas outside brackets)
        let mut parts: Vec<String> = vec![];
        let (mut d, mut cur) = (0i32, String::new());
        for c in inner.chars() {
            match c {
                '<' | '(' | '[' => d += 1,
                '>' | ')' | ']' => d -= 1,
                ',' if d == 0 => {
                    parts.push(std::mem::take(&mut cur));
                    continue;
                }
                _ => {}
            }
            cur.push(c);
        }
        parts.push(cur);
        // (an argument that does not read: not one the object leaves out, whose default would take its place)
        let mut unread = false;
        for a in &parts {
            let a = a.trim();
            if a.is_empty() || a.contains('=') {
                continue;
            }
            // (a const argument, `dyn Trait<12>` / `dyn Trait<0xC>` / `dyn Trait<{ 12 }>`: the type that stands for its
            // value, as an impl header's `Trait<12>` is read)
            let value = a.strip_prefix('{').and_then(|x| x.strip_suffix('}')).unwrap_or(a).trim();
            if let Some(crate::lit::Lit::Int(i)) = crate::lit::lit(value)
                && let Some(v) = i.value()
            {
                args.push(Ty::const_argument(v));
                continue;
            }
            match crate::parse::parse_expr(&format!("0 as {a}")) {
                Ok(Expr::Cast(_, pt)) if let Ok(t) = self.parse_ty(&pt) => args.push(t),
                _ => unread = true,
            }
        }
        // (the parameters the object leaves out that have defaults, `dyn Trait` of a `trait Trait<const N: u8 = 12>`)
        let n = n.trim();
        if !unread && self.prog.has_trait_type_defaults(n) {
            let mut filled = args.clone();
            if self.prog.fill_trait_type_defaults(n, Ty::Dyn(crate::types::intern_str(tr)), &mut filled).is_ok() {
                args = filled;
            }
        }
        (n.to_string(), args)
    }

    /// the associated type bindings of `dyn Tr<A, Out = u32>`: (name, type)
    pub(crate) fn dyn_bindings(&mut self, tr: &str) -> Vec<(String, Ty)> {
        let tr = crate::types::dyn_autos(tr).0;
        let Some((_, rest)) = tr.split_once('<') else { return vec![] };
        let inner = rest.trim_end().strip_suffix('>').unwrap_or(rest);
        let mut out = vec![];
        let (mut d, mut cur) = (0i32, String::new());
        let mut parts = vec![];
        for c in inner.chars() {
            match c {
                '<' | '(' | '[' => d += 1,
                '>' | ')' | ']' => d -= 1,
                ',' if d == 0 => {
                    parts.push(std::mem::take(&mut cur));
                    continue;
                }
                _ => {}
            }
            cur.push(c);
        }
        parts.push(cur);
        for a in &parts {
            let Some((n, t)) = a.split_once('=') else { continue };
            if let Ok(Expr::Cast(_, pt)) = crate::parse::parse_expr(&format!("0 as {}", t.trim())) {
                if let Ok(t) = self.parse_ty(&pt) {
                    out.push((n.trim().to_string(), t));
                }
            }
        }
        out
    }

    /// The bindings of a trait object, its own (`dyn Tr<Out = u32>`) and those its trait's supertraits write with the
    /// object's arguments (`trait IterTrait<'a, T>: Iterator<Item = &'a T>` gives `dyn IterTrait<'a, u8>` `Item = &'a u8`)
    pub(crate) fn dyn_all_bindings(&mut self, tr_full: &str) -> Vec<(String, Ty)> {
        let mut binds = self.dyn_bindings(tr_full);
        let obj = crate::types::dyn_autos(tr_full).0;
        let head = obj.split('<').next().unwrap_or(&obj).trim().to_string();
        let trn = head.rsplit("::").next().unwrap_or(&head).to_string();
        let Some((tps, sups)) = self.prog.trait_super_binds.get(&head).or_else(|| self.prog.trait_super_binds.get(&trn)).cloned() else { return binds };
        let inner = obj.split_once('<').map(|x| x.1.trim_end().strip_suffix('>').unwrap_or(x.1)).unwrap_or("");
        let oargs: Vec<&str> = crate::program::written_type_args(inner).into_iter().filter(|a| !a.trim_start().starts_with('\'')).collect();
        for s in &sups {
            let text: Option<Vec<&str>> = s.split(' ').map(|tok| match tps.iter().position(|p| p == tok) {
                Some(i) => oargs.get(i).copied(),
                None => Some(tok),
            }).collect();
            if let Some(text) = text {
                for b in self.dyn_bindings(&text.join(" ")) {
                    if !binds.iter().any(|x| x.0 == b.0) {
                        binds.push(b);
                    }
                }
            }
        }
        binds
    }

    /// A generic callee's type parameters its result `ret` fixes once it is coerced to the object `dyn d`: by an impl
    /// for ret's type whose associated type is what the object binds (`Empty<T>` as a `dyn Iterator<Item = u8>`)
    pub(crate) fn sol_from_dyn_bindings(&mut self, d: &str, ret: Ty, sol: &mut Vec<Option<Ty>>) {
        let binds = self.dyn_all_bindings(d);
        for (name, x) in binds {
            if self.prog.has_param(x) || has_hole(self.prog, x) {
                continue;
            }
            let found = self.prog.assocs.iter().filter(|a| a.name == name && a.ngat == 0 && !matches!(a.self_ty, Ty::Param(_))).find_map(|a| {
                let mut isol = vec![None; a.ngen];
                if !self.prog.match_ty(a.value, x, &mut isol) {
                    return None;
                }
                let st = self.prog.partial_subst(a.self_ty, &isol);
                if self.prog.has_param(st) {
                    return None;
                }
                let mut s2 = sol.clone();
                self.prog.match_ty(ret, st, &mut s2).then_some(s2)
            });
            if let Some(s2) = found {
                *sol = s2;
                if sol.iter().all(|s| s.is_some()) {
                    return;
                }
            }
        }
    }

    /// A call of `&dyn Fn(A) -> B` (vtable entry 0 is the closure body), or of the object of a trait with such a
    /// supertrait (`&dyn Callback` of `trait Callback: Fn(u8) -> u8 {}`: the entry after its table's, vtable_call_entry)
    pub(crate) fn dyn_fn_call(&mut self, fat: Value, s: &str, args: &[&Expr], span: Sp) -> R<V> {
        let (ps, r) = self.dyn_fn_sig(s).or_else(|e| err(span, e))?;
        let tr = crate::types::dyn_autos(s).0;
        let idx = if crate::ast_summary::parse_fn_bound(tr).is_some() {
            0
        } else {
            self.prog.dyn_vtable_methods(dyn_base(tr)).count() + 3 + self.vtable_supers(tr).len()
        };
        self.dyn_call(fat, idx, &ps, r, args, span, None)
    }

    /// Whether an object of s is called: one of a Fn trait, or of a program's trait whose supertrait is one
    fn dyn_is_callable(&self, s: &str) -> bool {
        crate::ast_summary::parse_fn_bound(s).is_some() || self.dyn_callable_super(crate::types::dyn_autos(s).0).is_some()
    }

    /// The `Fn(..)` / `FnMut(..)` supertrait the object's trait writes, or one of its supertraits does
    /// (`dyn Callback` of `trait Callback: Fn(u8) -> u8 {}`), with the object's arguments for its trait's parameters
    /// (`dyn Cb<u8>` of `trait Cb<T>: Fn(T) -> T {}`: `Fn(u8) -> u8`, Program::callable_super_text)
    pub(crate) fn dyn_callable_super(&self, object: &str) -> Option<std::borrow::Cow<'_, str>> {
        self.prog.callable_super_text(object)
    }

    /// A call through a trait object to a method of an impl for the object (`impl dyn Tr`, `impl X for dyn Tr`, or a
    /// default of a trait the object implements): id with the pair as its `&self` / `&mut self` (m), whose type st
    /// is the receiver's object. As a call through the vtable checks it: an unsafe method outside `unsafe` (E0133), a
    /// `&mut self` method through a shared reference (E0596), the receiver's borrow for the borrow check, its tree for
    /// the region check. late: the callee requires 'static, so the region check starts here; need_static: the impl
    /// is for `dyn Tr + 'static`, which the receiver's object must outlive
    /// recv_mark: where the sources of the evaluated receiver start (the bk frames and the last one's length)
    #[allow(clippy::too_many_arguments)]
    fn dyn_impl_call(
        &mut self, id: u32, m: bool, st: Ty, mc: &Expr, recv_ty: Option<Ty>, fat: Value, late: bool, need_static: bool, expected: Option<Ty>,
        recv_mark: Option<(usize, usize)>,
    ) -> R<V> {
        let Expr::MethodCall(recv, _, tf, margs, _) = mc else { return err(SP, "internal: expected a method call") };
        self.check_unsafe_call(id, super::borrowck::pos(mc))?;
        if let (Some(rt), true, true) = (recv_ty, self.user_code, m) {
            if matches!(rt, Ty::Ref(false, _) | Ty::Ptr(false, _)) {
                return err(SP, "cannot borrow data in a `&` reference as mutable (E0596)".to_string());
            }
        }
        if late && !self.rg.on && self.rg.eligible && self.inline_depth == 0 {
            self.rg_late_on();
        }
        self.rg_dyn_recv(mc, need_static);
        // (the receiver is borrowed by `&self` / `&mut self`, and a result that borrows from self holds the loan,
        // as a vtable call's does: `b.get()` of a local `Box<dyn Tr>` returned is E0515)
        if self.bk_on() {
            let flows = self.bk_ret_from(id, 0);
            let ev = self.bk_recv_ev(recv, Ty::Ref(m, intern(Ty::Unit)), flows);
            self.bk_push(ev);
            if let Some(mark) = recv_mark {
                self.bk_receiver_through_shared(mark);
            }
        }
        let args: Vec<&Expr> = margs.iter().collect();
        let tf = (!tf.is_empty()).then_some(tf.as_slice());
        // (the type expected of the result: a parameter only it names is solved from it (`let v: u8 = x.make()`))
        let r = self.call_fn(id, Some((fat, st)), &args, tf, expected, SP);
        // (the result's tree, for the expression: `b.get()` returned)
        self.rg_took_call(mc);
        r
    }

    fn consume_dyn_owner(&mut self, recv: &Expr, fat: Value, ty: Ty, recv_temp: Option<StackSlot>) -> R<Value> {
        if let Some(flag) = recv_temp {
            self.clear_flag(flag);
        } else {
            if matches!(self.peek(recv), Some(Ty::Ref(..))) {
                let kind = if matches!(ty, Ty::Box(_)) { "a boxed" } else { "an owned" };
                return err(expr_start(recv), format!("cannot move {kind} trait object out of a reference (E0507)"));
            }
            self.drop_move_check(recv)?;
            self.mark_moved(recv);
            self.bk_acc(recv, borrowck::Acc::Move);
        }
        let tmp = self.temp_fresh(ty);
        self.copy(tmp, fat, ty);
        Ok(tmp)
    }

    /// `x.m(..)` (x: `&dyn Trait`)
    /// `recv.m(..)` through the vtable of `dyn tr`. `recv_ty` is the receiver's type as evaluated, when the caller has
    /// it: a `&mut self` method through a shared `&dyn` / `*const dyn` is E0596
    pub(crate) fn dyn_method_call(&mut self, fat: Value, tr: &str, mc: &Expr) -> R<V> {
        self.dyn_method_call_on(fat, tr, mc, None, None, None, None)
    }

    pub(crate) fn dyn_method_call_on(
        &mut self, fat: Value, tr: &str, mc: &Expr, recv_ty: Option<Ty>, recv_temp: Option<StackSlot>,
        expected: Option<Ty>, recv_mark: Option<(usize, usize)>,
    ) -> R<V> {
        let Expr::MethodCall(recv, name, gargs, margs, span) = mc else { return err(SP, "internal: expected a method call") };
        let tr_full = tr;
        let (trn, targs) = self.dyn_trait_args(tr);
        let binds = if tr.contains('=') { self.dyn_bindings(tr) } else { vec![] };
        let tr = trn.as_str();
        let decls = self.prog.dyn_methods(tr);
        // (the trait `Tr::m(x)` names: not a method of the object's own trait of the same name)
        let named = self.explicit_traits.get(&(mc as *const Expr as usize)).cloned();
        if let Some(ty) = recv_ty
            && named.as_deref().is_none_or(|trait_name| trait_name == "Iterator")
            && let Some(id) = self.prog.boxed_dyn_iterator_method(ty, name)
        {
            let args: Vec<&Expr> = margs.iter().collect();
            let tf = (!gargs.is_empty()).then_some(gargs.as_slice());
            if matches!(self.prog.sigs[id as usize].params.first(), Some(Ty::Ref(true, _))) {
                let receiver = Ty::Ref(true, intern(ty));
                let first_temp = self.bk.call_temps.len();
                if self.bk_on() {
                    self.bk_mut_use(recv);
                    let flows = self.bk_ret_from(id, 0);
                    if let Some(borrow) = self.bk_recv_ev(recv, receiver, flows)
                        && let Some(reservation) = self.reserve_method_receiver(&borrow)
                    {
                        self.bk.activate = Some((borrow, reservation));
                    }
                }
                let result = self.call_fn(id, Some((fat, receiver)), &args, tf, expected, SP);
                self.bk_call_temps_end(first_temp);
                return result;
            }
            // (a `&mut dyn Iterator`'s adapter takes a reborrow of the reference, the object left where it is)
            if matches!(ty, Ty::Ref(true, _)) {
                if self.bk_on() {
                    self.bk_mut_use(recv);
                }
                let tmp = self.temp_fresh(ty);
                self.copy(tmp, fat, ty);
                return self.call_fn(id, Some((tmp, ty)), &args, tf, expected, SP);
            }
            let tmp = self.consume_dyn_owner(recv, fat, ty, recv_temp)?;
            return self.call_fn(id, Some((tmp, ty)), &args, tf, expected, SP);
        }
        let of_named = |d: u32| named.as_ref().is_none_or(|n| self.prog.names[d as usize].rsplit_once("::").is_some_and(|(t, _)| t == n));
        // A boxed receiver matches self: Box<Self> before autoderef reaches
        // methods taking Self or &Self on the trait object.
        let matches_name = |d: u32| self.prog.names[d as usize].path_tail() == Some(name.as_str()) && of_named(d);
        let takes_box = |d: u32| matches!(self.prog.sigs[d as usize].params.first(), Some(Ty::Box(Ty::Param(_))));
        let boxed = matches!(recv_ty, Some(Ty::Box(_))) && decls.iter().any(|&d| matches_name(d) && takes_box(d));
        let Some(idx) = decls.iter().position(|&d| matches_name(d) && (!boxed || takes_box(d))) else {
            // (not in the vtable: an inherent method of `impl dyn Tr { .. }`, or one of another trait's impl for the
            // object, `impl X for dyn Tr`: `__dyn_Tr::m`, called with the pair as its `&self`)
            let base = tr.rsplit("::").next().unwrap_or(tr);
            // (`E3::pick(x)` takes only E3's impl's method, not an inherent one of `impl dyn O3` (E3's default then))
            let of_trait = |t: &str, n: &str| t.split('<').next().unwrap_or(t).trim().rsplit("::").next() == n.rsplit("::").next();
            let mine = |id: u32| named.as_ref().is_none_or(|n| self.prog.sigs[id as usize].impl_trait.as_deref().is_some_and(|t| of_trait(t, n)));
            // (of one name in `impl dyn O` and in `impl Ext for dyn O`, the others are overloads: a named trait's
            // takes its impl's, an unnamed call the inherent one, as rustc's lookup does)
            let key = format!("__dyn_{base}::{name}");
            let candidates = |key: &str| match self.prog.overloads.get(key) {
                Some(cs) => cs.clone(),
                None => self.prog.index.get(key).copied().into_iter().collect(),
            };
            let mut cands = candidates(&key);
            if let Some(tr @ ("Debug" | "Display")) = named.as_deref().and_then(|n| n.rsplit("::").next())
                && name == "fmt"
            {
                cands.extend(candidates(&format!("__dyn_{base}::<{tr}>::{name}")));
            }
            // (of `impl dyn Error`, `impl dyn Error + Send` ..: the one for this object, its auto traits too)
            let own_obj = |c: u32| match self.prog.sigs[c as usize].params.first() {
                Some(Ty::Ref(_, Ty::Dyn(d)) | Ty::Box(Ty::Dyn(d))) => **d == *tr_full,
                _ => false,
            };
            let pick = if named.is_some() {
                cands.iter().copied().find(|&c| mine(c))
            } else {
                let inherent = |c: &u32| self.prog.sigs[*c as usize].impl_trait.is_none();
                cands.iter().copied().filter(inherent).find(|&c| own_obj(c)).or_else(|| cands.iter().copied().find(inherent)).or(cands.first().copied())
            };
            if let Some(id) = pick {
                let s = &self.prog.sigs[id as usize];
                // `self: Box<Self>` consumes the boxed object, including a temporary from a method chain.
                if let (true, Some(Ty::Box(Ty::Dyn(_))), Some(bt @ Ty::Box(Ty::Dyn(_)))) = (s.has_self, s.params.first(), recv_ty) {
                    let tmp = self.consume_dyn_owner(recv, fat, bt, recv_temp)?;
                    let args: Vec<&Expr> = margs.iter().collect();
                    let tf = (!gargs.is_empty()).then_some(gargs.as_slice());
                    return self.call_fn(id, Some((tmp, bt)), &args, tf, expected, SP);
                }
                if let (true, Some(&Ty::Ref(m, _))) = (s.has_self, s.params.first()) {
                    // (the receiver as the object it is, so the impl's parameters are solved from its arguments:
                    // `dyn ObjectTrait<u8>` for `impl<T> MyTrait<T> for dyn ObjectTrait<T>`)
                    let st = Ty::Ref(m, intern(Ty::Dyn(crate::types::intern_str(tr_full))));
                    let late = s.regions.as_deref().is_some_and(Self::callee_needs_static);
                    return self.dyn_impl_call(id, m, st, mc, recv_ty, fat, late, false, expected, recv_mark);
                }
            }
            // (a default method of a trait the object implements, `impl MyTrait for dyn Tr {}`: with Self the object.
            // An impl whose object writes no lifetime is for `dyn Tr + 'static`, which the receiver's must then be)
            let obj = Ty::Dyn(crate::types::intern_str(tr_full));
            // (the trait `Tr::m(x)` names, else every trait the object implements with a default of the name: more
            // than one is ambiguous (E0034), as rustc's method lookup finds)
            let mut dflts: Vec<(String, u32)> = self
                .prog
                .dyn_impl_traits(tr_full)
                .into_iter()
                .filter(|t2| named.as_ref().is_none_or(|n| *t2 == n) && self.prog.implements(obj, t2))
                .filter_map(|t2| {
                    self.prog.traits.get(t2)?.iter()
                        .copied()
                        .find(|&d| {
                            let s = &self.prog.sigs[d as usize];
                            s.has_body && s.has_self && matches!(s.params.first(), Some(Ty::Ref(..))) && self.prog.names[d as usize].path_tail() == Some(name.as_str())
                        })
                        .map(|d| (t2.clone(), d))
                })
                .collect();
            if dflts.len() > 1 {
                return err(SP, "multiple applicable items in scope (E0034)");
            }
            if let Some((t2, d)) = dflts.pop() {
                let Some(&Ty::Ref(m, _)) = self.prog.sigs[d as usize].params.first() else { return err(SP, "internal: a default method's receiver") };
                let need_static = !self.prog.dyn_impl_writes_lt(&t2, tr_full);
                return self.dyn_impl_call(d, m, Ty::Ref(m, intern(obj)), mc, recv_ty, fat, need_static, need_static, expected, recv_mark);
            }
            return err(SP, format!("no method named `{name}` found for `dyn {tr}`"));
        };
        // (a method of one name in two of the program's traits among the object's trait and its supertraits, `t.m()`
        // of a `t: &dyn T` with `trait T: S` and `m` in both: E0034, as rustc's lookup finds both. One trait named
        // twice with other arguments, `PartialEq<Foo> + PartialEq<Bar>`, is told apart by the argument. std's PartialEq
        // and PartialOrd, in the prelude, count too: `a.eq(&Foo)` with `trait A: PartialEq<Foo> { fn eq(..) }`)
        if self.user_code && named.is_none() {
            let trait_of = |d: u32| self.prog.names[d as usize].rsplit_once("::").map(|(t, _)| t);
            let first = trait_of(decls[idx]);
            if first.is_some_and(|t| self.prog.user_traits.contains(t))
                && decls[idx + 1..].iter().any(|&d| {
                    self.prog.names[d as usize].path_tail() == Some(name.as_str())
                        && (!boxed || takes_box(d))
                        && trait_of(d).is_some_and(|t| Some(t) != first && (self.prog.user_traits.contains(t) || self.std_cmp_method(d)))
                })
            {
                return err(span.at, "multiple applicable items in scope (E0034)");
            }
        }
        // The index alone cannot establish an inherent method's visibility across modules.
        if self.user_code && named.is_none() && !self.prog.has_mods && self.prog.item_crate.is_empty()
            && self.prog.user_traits.contains(tr)
            && let Some(Ty::Ref(mutable, _)) = self.prog.sigs[decls[idx] as usize].params.first()
        {
            let base = tr.rsplit("::").next().unwrap_or(tr);
            let key = format!("__dyn_{base}::{name}");
            let candidates = self.prog.index.get(&key).into_iter().chain(self.prog.overloads.get(&key).into_iter().flatten());
            if candidates.copied().any(|id| {
                let signature = &self.prog.sigs[id as usize];
                signature.has_self && signature.impl_trait.is_none()
                    && matches!(signature.params.first(), Some(Ty::Ref(m, Ty::Dyn(owner))) if m == mutable && **owner == *tr_full)
            }) {
                return err(span.at, "multiple applicable items in scope (E0034)");
            }
        }
        let ds = &self.prog.sigs[decls[idx] as usize];
        if let (Some(rt), true) = (recv_ty, self.user_code) {
            // (a method `where Self: Sized` is not in the vtable)
            if ds.generics.first().is_some_and(|g| g.1.iter().any(|b| b == "Sized")) {
                return err(SP, format!("the `{name}` method cannot be invoked on `{}`", self.prog.tn(rt)));
            }
            if matches!(rt, Ty::Ref(false, _) | Ty::Ptr(false, _)) && matches!(ds.params.first(), Some(Ty::Ref(true, _))) {
                return err(SP, "cannot borrow data in a `&` reference as mutable (E0596)".to_string());
            }
        }
        // (E0277: a where clause of the method on an associated type the object binds, `where Self::A: Foo` through
        // `dyn Tr<A = ()>`: the vtable has no entry for it)
        if !binds.is_empty() && self.prog.fn_preds.contains_key(&decls[idx]) {
            if let Some(e) = self.dyn_pred_error(decls[idx], &binds) {
                return err(SP, e);
            }
        }
        // (a supertrait's method: the arguments the supertrait is written with)
        let mut targs = self.dyn_decl_targs(decls[idx], tr, tr_full, &targs);
        // (E0277: a where clause of std's comparison traits the object's arguments surely do not meet, `where Option<T>:
        // PartialEq` through a `dyn Foo<X>`: the vtable has no entry for it either)
        // (and of a bound of its own on its trait's parameter, `where T: PartialOrd`)
        if self.user_code && (self.prog.fn_preds.contains_key(&decls[idx]) || self.prog.sigs[decls[idx] as usize].generics.len() > 1) {
            let args: Vec<Ty> = std::iter::once(Ty::Dyn(crate::types::intern_str(tr_full))).chain(targs.iter().copied()).collect();
            let lacking = if self.prog.fn_preds.contains_key(&decls[idx]) { self.dyn_cmp_pred_lacking(decls[idx], &args, true) } else { None };
            if let Some((st, tr)) = lacking.or_else(|| self.dyn_param_cmp_lacking(decls[idx], &args)) {
                let k = self.key_lacking(st, &tr, 0).unwrap_or(st);
                let kn = self.prog.tn(k);
                return err(SP, if tr.starts_with("Partial") {
                    format!("can't compare `{kn}` with `{kn}` (E0277)")
                } else {
                    format!("the trait bound `{kn}: {tr}` is not satisfied (E0277)")
                });
            }
        }
        // (a supertrait written twice with other arguments (`trait CompareToInts: CompareTo<i64> + CompareTo<u64>`):
        // the one whose method takes the arguments' types, through its own table)
        let mut fat = fat;
        let mut super_slot = None;
        if !self.prog.trait_super_args.is_empty()
            && let Some((sub, sargs, slot)) = self.repeated_super_call(decls[idx], tr_full, margs, fat)
        {
            fat = sub;
            targs = sargs;
            super_slot = Some(slot);
        }
        // (and what that supertrait binds as the object's trait writes it, `trait IterTrait<'a, T>: Iterator<Item = &'a
        // T>` (syn's punctuated.rs): `next`'s `Self::Item` through a `dyn IterTrait<'a, T>`)
        let mut binds = binds;
        if let (Some(dt), false) = (self.prog.sigs[decls[idx] as usize].trait_of.clone(), self.prog.trait_super_binds.is_empty()) {
            let dn = dt.rsplit("::").next().unwrap_or(&dt).to_string();
            let trn = tr.rsplit("::").next().unwrap_or(tr).to_string();
            if trn != dn {
                if let Some((tps, sups)) = self.prog.trait_super_binds.get(tr).or_else(|| self.prog.trait_super_binds.get(&trn)).cloned() {
                    let obj = crate::types::dyn_autos(tr_full).0;
                    let inner = obj.split_once('<').map(|x| x.1.trim_end().strip_suffix('>').unwrap_or(x.1)).unwrap_or("");
                    // (the object's type arguments, its lifetimes left out: the trait's type parameters' order)
                    let oargs: Vec<&str> = crate::program::written_type_args(inner).into_iter().filter(|a| !a.trim_start().starts_with('\'')).collect();
                    let named = |s: &&String| s.split('<').next().map(|h| h.trim().rsplit("::").next().unwrap_or("")) == Some(dn.as_str());
                    // (the method's own trait's first, then the others': `next_back` of DoubleEndedIterator reads the
                    // `Item` that `Iterator<Item = &'a T>` binds, its own supertrait's)
                    for s in sups.iter().filter(named).chain(sups.iter().filter(|s| !named(s))) {
                        let text: Option<Vec<&str>> = s.split(' ').map(|tok| match tps.iter().position(|p| p == tok) {
                            Some(i) => oargs.get(i).copied(),
                            None => Some(tok),
                        }).collect();
                        if let Some(text) = text {
                            for b in self.dyn_bindings(&text.join(" ")) {
                                if !binds.iter().any(|x| x.0 == b.0) {
                                    binds.push(b);
                                }
                            }
                        }
                    }
                }
            }
        }
        let ds = &self.prog.sigs[decls[idx] as usize];
        // (a method the vtable has no entry for: `self` by value / no `self` / generics of its own)
        let by_box = matches!(ds.params.first(), Some(Ty::Box(_)));
        let pin = ds.params.first().and_then(|&ty| self.prog.pinned_reference(ty))
            .filter(|&(_, target)| target == Ty::Param(0));
        let owned_receiver = ds.params.first().and_then(|&ty| self.prog.dyn_owner(ty))
            .filter(|&(_, target)| target == Ty::Param(0));
        if !ds.has_self || (pin.is_none() && owned_receiver.is_none() && !matches!(ds.params.first(), Some(Ty::Ref(..) | Ty::Box(_))))
            || ds.generics.len() > 1 + targs.len()
        {
            return err(SP, format!("`{}` cannot be called through `dyn` (it needs `&self`)", self.prog.names[decls[idx] as usize]));
        }
        if let Some((mutable, _)) = pin {
            if !recv_ty.and_then(|ty| self.prog.pinned_reference(ty))
                .is_some_and(|(held, target)| held == mutable && target == Ty::Dyn(crate::types::intern_str(tr_full)))
            {
                return err(span.at, format!("`{name}` requires a pinned trait object"));
            }
            if let Expr::MethodCall(recv, ..) = mc {
                self.mark_moved(recv);
            }
        }
        let (fat, receiver_drop) = if let Some((kind, _)) = owned_receiver {
            let Some(ty) = recv_ty.filter(|&ty| self.prog.dyn_owner(ty) == Some((kind, Ty::Dyn(crate::types::intern_str(tr_full))))) else {
                if let crate::program::DynOwner::Shared(base) = kind {
                    return err(span.at, format!("`{name}` requires an owned `{}<dyn {tr}>` receiver", self.prog.structs[base as usize].name));
                }
                return err(span.at, format!("`{name}` requires a pinned owning receiver"));
            };
            let value = self.consume_dyn_owner(recv, fat, ty, recv_temp)?;
            // An argument can return before the method takes this receiver.
            (value, self.own_temp(value, ty))
        } else {
            (fat, None)
        };
        // (`self: Box<Self>` through a `Box<dyn Tr>`: the box goes to the method, which owns it now)
        if by_box {
            if let Expr::MethodCall(recv, ..) = mc {
                // (only a `Box<dyn Tr>` has it: not `&dyn Tr`)
                if let Some(rt @ Ty::Ref(..)) = self.peek(recv) {
                    return err(SP, format!("no method named `{name}` found for reference `{}` in the current scope", self.prog.tn(rt)));
                }
                if let Some(flag) = recv_temp {
                    self.clear_flag(flag);
                } else if is_place_expr(recv) {
                    self.drop_move_check(recv)?;
                    self.mark_moved(recv);
                    self.bk_acc(recv, borrowck::Acc::Move);
                }
            }
        }
        let ds = &self.prog.sigs[decls[idx] as usize];
        // (generics of its own past those of its trait's (`Iterator::any` through a `dyn IterTrait<'a, T>`): no entry
        // in the vtable (to_dyn), so no call)
        let own_from = ds.trait_of.as_deref().and_then(|dt| self.prog.trait_ngen.get(dt).or_else(|| self.prog.trait_ngen.get(dt.rsplit("::").next().unwrap_or(dt)))).copied();
        if own_from.is_some_and(|n| ds.generics.len() > n) {
            return err(SP, format!("`{name}` cannot be called through `dyn {tr}` (it uses `Self` or generics)"));
        }
        // (the trait's parameters are the arguments of `dyn Tr<A>`; Self appears in no argument or return (object safe))
        let mut sol: Vec<Option<Ty>> = vec![None; ds.generics.len()];
        for (k, a) in targs.iter().enumerate() {
            if let Some(slot) = sol.get_mut(1 + k) {
                *slot = Some(*a);
            }
        }
        // (std's `eq` / `partial_cmp` of a supertrait written with another right-hand side, `trait A: PartialEq<Foo>`:
        // its `other: &Self` is a `&Foo`)
        if let Some(r) = self.cmp_rhs(decls[idx], &targs) {
            sol[0] = Some(r);
        }
        let ds = &self.prog.sigs[decls[idx] as usize];
        let ps: Vec<Ty> = ds.params[1..].iter().map(|&t| self.prog.partial_subst(t, &sol)).collect();
        let ret = self.prog.partial_subst(ds.ret, &sol);
        // (`Self::Out` of `dyn Tr<Out = u32>`: the type bound in the dyn type, also inside another, `Option<Self::Item>`)
        fn bound_in(p: &crate::program::Program, object: &str, binds: &[(String, Ty)], owner: (Option<&str>, &[Ty]), t: Ty, depth: u32) -> Ty {
            let inner = |ty| bound_in(p, object, binds, owner, ty, depth + 1);
            match t {
                Ty::Assoc(a) => {
                    let name = if a.base == Ty::Param(0) {
                        let (name, trait_name) = crate::ast_types::split_trait_assoc(&a.name);
                        (trait_name.is_none() || trait_name == owner.0).then_some(name)
                    } else if let Some((trait_name, name)) = a.name.strip_prefix(crate::ast_types::TARGS_PREFIX).and_then(|n| n.split_once('#'))
                        && Some(trait_name) == owner.0
                        && let Ty::Struct(id) = a.base
                        && p.is_tuple(id)
                        && let Some((&Ty::Param(0), args)) = p.structs[id as usize].args.split_first()
                        && args == owner.1
                    {
                        Some(name)
                    } else {
                        None
                    };
                    name.and_then(|name| binds.iter().find(|b| b.0 == name)).map_or(t, |b| b.1)
                }
                _ if depth > 8 || binds.is_empty() => t,
                Ty::Ref(m, i) => Ty::Ref(m, intern(inner(*i))),
                Ty::Ptr(m, i) => Ty::Ptr(m, intern(inner(*i))),
                Ty::Box(i) => Ty::Box(intern(inner(*i))),
                Ty::Slice(i) => Ty::Slice(intern(inner(*i))),
                Ty::Array(i, n) => Ty::Array(intern(inner(*i)), n),
                Ty::Dyn(text) if text.contains("Self") && text.contains("::") => {
                    // Keep the source's aliases and lifetime arguments in the returned object.
                    let written = super::dyn_type_arguments(crate::types::dyn_autos(object).0)
                        .map(|(_, args)| args).unwrap_or_default();
                    let resolved = crate::ast_types::rewrite_object_self_projections(text, |member| {
                        let (_, ty) = binds.iter().find(|(name, _)| name == member)?;
                        let source = written.iter().filter_map(|arg| arg.split_once('='))
                            .find_map(|(name, value)| (name.trim() == member).then(|| value.trim().to_string()))
                            .or_else(|| p.dyn_src(*ty, ""))?;
                        // A lifetime from the receiver must stay free of a binder in the result.
                        (!text.contains("for <") || !source.contains('\'')).then_some(source)
                    });
                    resolved.as_deref().and_then(crate::parse::norm_tokens).map_or(t, |text| {
                        let text = if same_object_tokens(&text, object) { object } else { &text };
                        Ty::Dyn(crate::types::intern_str(text))
                    })
                }
                Ty::Struct(sid) if p.structs[sid as usize].base.is_some() => {
                    let args: Vec<Ty> = p.structs[sid as usize].args.iter().map(|&a| inner(a)).collect();
                    if args == p.structs[sid as usize].args {
                        return t;
                    }
                    p.instantiate(p.base_of(sid), args).map(Ty::Struct).unwrap_or(t)
                }
                t => t,
            }
        }
        // The two closing angle brackets in `Assoc = Alias<T>>` can be
        // adjacent in the receiver and separated after replacing `Self::Assoc`.
        fn same_object_tokens(left: &str, right: &str) -> bool {
            if left == right {
                return true;
            }
            // A braced const argument can contain a shift operator.
            if left.contains('{') || right.contains('{') {
                return false;
            }
            let (Ok(left), Ok(right)) = (crate::parse::tokenize(left), crate::parse::tokenize(right)) else { return false };
            left.len() == right.len() && left.iter().zip(&right).enumerate().all(|(i, (a, b))| {
                a.text == b.text && a.kind == b.kind && a.is_raw() == b.is_raw()
                    && (a.joint == b.joint || a.text == ">" && left.get(i + 1).is_some_and(|next| next.text == ">"))
            })
        }
        let owner = (ds.trait_of.as_deref(), targs.as_slice());
        let bound = |t: Ty| bound_in(self.prog, tr_full, &binds, owner, t, 0);
        let ps: Vec<Ty> = ps.into_iter().map(bound).collect();
        let ret = bound(ret);
        if ps.iter().chain([&ret]).any(|&t| self.prog.has_param(t)) {
            return err(SP, format!("`{name}` cannot be called through `dyn {tr}` (it uses `Self` or generics)"));
        }
        let args: Vec<&Expr> = margs.iter().collect();
        let decl = decls[idx];
        if !self.prog.dyn_method_has_slot(decl) {
            return err(SP, format!("`{name}` cannot be called through `dyn {tr}` (it uses `Self` or generics)"));
        }
        let slot = super_slot.unwrap_or_else(|| decls[..idx].iter().filter(|&&d| self.prog.dyn_method_has_slot(d)).count());
        let receiver_temps = if let Some(mark) = recv_mark.filter(|_| self.bk_on()) {
            let pinned = recv_ty.filter(|_| pin.is_some() && self.object_result_uses_type_arguments(ds.ret, 0))
                .and_then(|ty| self.recv_apart(decl, ty).map(|split| (ty, split)));
            if let Some((ty, split)) = pinned {
                self.recv_apart_begin(decl, ty, mark, true, Some(split))
            } else if self.static_result(ds) {
                self.recv_apart_begin(decl, ds.params[0], mark, true, None)
            } else {
                None
            }
        } else {
            None
        };
        // (the receiver is borrowed by `&self` / `&mut self`, and a result that borrows from self holds the loan:
        // `let y = x.f1(); x.f2(); y.use_ref();` with x a `&mut dyn Foo` is E0499)
        // (a `&mut self` receiver whose arguments name it (`x.set(x.get())`): two-phase, as a method of a struct's. A
        // shared reservation while the arguments are evaluated, whose loans are held to the call; the `&mut` loan then)
        let mut two_phase = None;
        let mut hold = None;
        if self.bk_on() && !by_box && owned_receiver.is_none() {
            if let (Expr::MethodCall(recv, ..), Some(&Ty::Ref(m, _))) = (mc, self.prog.sigs[decl as usize].params.first()) {
                let flows = self.bk_ret_from(decl, 0);
                if m && borrowck::root_local(recv).is_some_and(|n| margs.iter().any(|a| borrowck::mentions(a, n))) {
                    let t0 = self.bk.call_temps.len();
                    let rs = self.bk_recv_ev(recv, Ty::Ref(false, intern(Ty::Unit)), false);
                    let tid = match &rs {
                        Some(borrowck::Ev::Acc(_, borrowck::Acc::Borrow(l), _)) => Some(*l),
                        _ => None,
                    };
                    self.bk_push(rs);
                    if let Some(l) = tid {
                        self.bk_call_temp(&[borrowck::Src::Loan(l)], true);
                    }
                    self.bk_frame();
                    two_phase = Some((recv, flows, t0));
                } else {
                    let ev = self.bk_recv_ev(recv, Ty::Ref(m, intern(Ty::Unit)), flows);
                    // (the loan lives through the arguments to the call: an argument that assigns the place, `m.f({ m =
                    // Box::new(B); 1 })` of an `m: Box<dyn T>`, is E0506)
                    let held = match &ev {
                        Some(borrowck::Ev::Acc(_, borrowck::Acc::Borrow(l), _)) if !margs.is_empty() => Some(*l),
                        _ => None,
                    };
                    self.bk_push(ev);
                    if let Some(mark) = recv_mark {
                        self.bk_receiver_through_shared(mark);
                    }
                    if let Some(l) = held {
                        hold = Some(self.bk.call_temps.len());
                        self.bk_call_temp(&[borrowck::Src::Loan(l)], true);
                    }
                }
            }
        }
        let caller = ((self.prog.panic_handler.is_none() || self.custom_panic_caller_helper().is_some())
            && self.prog.track_caller.contains(&decls[idx])).then_some(span.at);
        let argument_temps = self.bk.call_temps.len();
        let r = self.indirect_call(
            Indirect::Vtable {
                object: fat, index: slot, caller, receiver_by_address: pin.is_some() || owned_receiver.is_some(), receiver_drop,
                declaration: Some(decl),
            },
            &ps, ret, &args, if ret.is_unsized() { expr_start(recv) } else { SP },
        );
        if let Some(t0) = hold {
            self.bk_call_temps_end(t0);
        }
        if let Some((recv, flows, t0)) = two_phase {
            // (the arguments' loans live to the call, where the `&mut` loan is taken; what they borrow may flow on)
            let srcs = self.bk_frame_end();
            self.bk_call_temp(&srcs, true);
            // (the reservation ends before the `&mut` loan is taken)
            if let Some(tid) = self.bk.call_temps.get(t0).copied().filter(|&t| t != u32::MAX) {
                self.bk_ev(borrowck::Ev::Acc(borrowck::BPlace { local: tid, proj: vec![] }, borrowck::Acc::Read, SP));
                self.bk_ev(borrowck::Ev::Dead(tid, SP));
                self.bk.call_temps[t0] = u32::MAX;
            }
            let ev = self.bk_recv_ev(recv, Ty::Ref(true, intern(Ty::Unit)), flows);
            self.bk_push(ev);
            self.bk_call_temps_end(t0);
            for s in srcs {
                self.bk.src(s);
            }
        }
        self.bk_call_temps_end(argument_temps);
        if r.is_ok() {
            self.rg_dyn_call(mc, decl, &sol, &ps, ret);
        }
        if let Some(first) = receiver_temps {
            self.bk_call_temps_end(first);
        }
        if r.is_ok() && pin.is_some() && receiver_temps.is_some()
            && let Some(mark) = recv_mark
            && let Some(&loan) = self.bk.recv_loans.get(&(strip_paren(recv) as *const Expr as usize))
        {
            // The result can hold the object's contents. The reborrow of the
            // pin itself serves only the call.
            self.bk_exclude_call_result_loans(mc, mark, vec![loan]);
        }
        r
    }

    /// An object method can return values supplied by its type arguments or
    /// ordinary associated types without borrowing through its receiver.
    fn object_result_uses_type_arguments(&self, ty: Ty, depth: u8) -> bool {
        if depth == 12 {
            return false;
        }
        let valid = |ty| self.object_result_uses_type_arguments(ty, depth + 1);
        match ty {
            Ty::Param(_) | Ty::Unit | Ty::Never | Ty::Bool | Ty::Char => true,
            Ty::Assoc(projection) => projection.base == Ty::Param(0)
                && projection.name.chars().all(|ch| ch.is_alphanumeric() || ch == '_'),
            Ty::Box(inner) | Ty::Array(inner, _) => valid(*inner),
            Ty::Struct(sid) => {
                let base = self.prog.base_of(sid);
                let definition = &self.prog.structs[sid as usize];
                let nominal = self.prog.struct_item.get(base as usize).is_some_and(|&item| item < self.prog.prelude_from)
                    || self.prog.is_tuple(sid) || matches!(self.std_struct_name(sid), "Poll" | "Option" | "Result");
                nominal && !self.prog.is_async_fut(sid) && !self.prog.is_closure(base) && !self.prog.is_placeholder(sid)
                    && self.prog.adt_regions.get(&base).is_none_or(|regions| regions.lts.is_empty())
                    && definition.args.iter().all(|&arg| valid(arg))
            }
            ty => ty.is_int() || ty.is_float(),
        }
    }

    /// If the callee's parameter type pt is `F` / `&F` / `&mut F` with a bound `Fn(A) -> B` on F: (A, B) and
    /// the bound's text (with the callee signature's type parameters as Param)
    /// `w(take)`: the generic fn of the program's that a names, passed where the bound `text` of a callee of the
    /// program's (id, sig0) gives a parameter a type with a region the bound binds, while the fn's parameter there is
    /// one of its type parameters itself (`fn take<T>(_: T)` for `F: Fn(&u8)`). The bound's kind (`Fn`), else None
    #[cold]
    #[inline(never)]
    pub(crate) fn generic_fn_hr(&self, id: u32, a: &Expr, sig0: &FnSig, text: &str, bps: &[Ty]) -> Option<String> {
        let prog = self.prog;
        let user = |i: u32| prog.item_of.get(i as usize).copied().flatten().is_some_and(|i| i < prog.prelude_from);
        if !user(id) {
            return None;
        }
        let fid = self.fn_item(a)?;
        let fs = &prog.sigs[fid as usize];
        // (or std's `convert::identity`, whose signature the prelude writes as std does)
        let exact = |i: u32| user(i) || prog.names[i as usize] == "__core_identity";
        if !exact(fid) || !fs.is_generic() || fs.trait_of.is_some() || fs.impl_of.is_some() || fs.params.len() != bps.len() {
            return None;
        }
        let callee: Vec<String> = sig0.regions.as_deref().map(|r| r.lts.clone()).unwrap_or_default();
        let f = crate::parse::parse_file(&format!("type __B = dyn {text};")).ok()?;
        let Some(crate::parse::ItemKind::Type(_, _, _, Some(crate::parse::Ty::Dyn(bs)))) = f.items.first().map(|i| &i.kind) else { return None };
        let Some(crate::parse::Bound::Trait(_, p)) = bs.first() else { return None };
        let (ps, _) = p.segs.last()?.fn_args.clone()?;
        if ps.len() != fs.params.len() {
            return None;
        }
        let hit = fs.params.iter().zip(&ps).any(|(&t, pt)| matches!(t, Ty::Param(_)) && crate::regions::binds_region(pt, &callee, 0));
        hit.then(|| text.split('(').next().unwrap_or("FnOnce").trim().to_string())
    }

    /// `let f: fn(&u8) = take;`: the generic fn of the program's that init names, whose parameter is one of its type
    /// parameters itself where the fn pointer type ann gives it a type with a region ann binds (generic_fn_hr, of a fn
    /// pointer type: its elided lifetimes, those the function does not declare)
    #[cold]
    #[inline(never)]
    pub(crate) fn generic_fn_fnptr(&self, ann: &crate::parse::Ty, init: &Expr) -> bool {
        let prog = self.prog;
        let crate::parse::Ty::Fn(ps, _, _) = ann else { return false };
        let Expr::Path(None, p) = init else { return false };
        if p.segs.len() != 1 || !p.segs[0].args.is_empty() {
            return false;
        }
        let Some(fid) = self.fn_item(init) else { return false };
        let fs = &prog.sigs[fid as usize];
        let user = prog.item_of.get(fid as usize).copied().flatten().is_some_and(|i| i < prog.prelude_from);
        if !user || !fs.is_generic() || fs.trait_of.is_some() || fs.impl_of.is_some() || fs.params.len() != ps.len() {
            return false;
        }
        let own: Vec<String> = prog.sigs.get(self.root as usize).and_then(|s| s.regions.as_deref()).map(|r| r.lts.clone()).unwrap_or_default();
        fs.params.iter().zip(ps).any(|(&t, pt)| matches!(t, Ty::Param(_)) && crate::regions::binds_region(pt, &own, 0))
    }

    /// `&id` as `&dyn for<'a> Fn(&'a u8) -> &'a u8`: the generic fn of the program's fid, whose parameter is one of its
    /// type parameters itself where the trait object's `Fn(..)` (its text d) gives a type with a region it binds
    /// (generic_fn_hr, of a trait object: its elided lifetimes and its binder's, not the function's). The object's
    /// trait (`Fn`), else None
    #[cold]
    #[inline(never)]
    pub(crate) fn generic_fn_dyn_hr(&self, fid: u32, d: &str) -> Option<String> {
        let prog = self.prog;
        let fs = &prog.sigs[fid as usize];
        let user = prog.item_of.get(fid as usize).copied().flatten().is_some_and(|i| i < prog.prelude_from);
        if !user || !fs.is_generic() || fs.trait_of.is_some() || fs.impl_of.is_some() {
            return None;
        }
        let text = crate::types::dyn_autos(d).0;
        let f = crate::parse::parse_file(&format!("type __B = dyn {text};")).ok()?;
        let Some(crate::parse::ItemKind::Type(_, _, _, Some(crate::parse::Ty::Dyn(bs)))) = f.items.first().map(|i| &i.kind) else { return None };
        let Some(crate::parse::Bound::Trait(_, p)) = bs.first() else { return None };
        let seg = p.segs.last()?;
        let (ps, _) = seg.fn_args.clone()?;
        if ps.len() != fs.params.len() || !matches!(seg.name.as_str(), "Fn" | "FnMut" | "FnOnce") {
            return None;
        }
        let own: Vec<String> = prog.sigs.get(self.root as usize).and_then(|s| s.regions.as_deref()).map(|r| r.lts.clone()).unwrap_or_default();
        let hit = fs.params.iter().zip(&ps).any(|(&t, pt)| matches!(t, Ty::Param(_)) && crate::regions::binds_region(pt, &own, 0));
        hit.then(|| seg.name.clone())
    }

    /// The parameters of the Fn bound of a blanket impl of a bound's trait of parameter type pt: `T: Peek` with
    /// `impl<F: Copy + FnOnce(TokenMarker) -> T, T: Token> Peek for F` gives `[TokenMarker]` (concrete ones only)
    pub(crate) fn blanket_fn_params(&self, sig: &FnSig, pt: Ty) -> Option<Vec<Ty>> {
        let Ty::Param(g) = pt else { return None };
        let (_, bounds) = sig.generics.get(g as usize)?;
        bounds.iter().find_map(|b| {
            let tr = b.split('<').next().unwrap_or(b).trim();
            self.prog.blanket_bounds.get(tr)?.iter().flatten().find_map(|x| {
                let (_, ps, _) = crate::ast_summary::parse_fn_bound(x)?;
                let ps = ps.iter().map(|t| self.prog.resolve_g(t, &[]).ok()).collect::<Option<Vec<Ty>>>()?;
                (!ps.iter().any(|&t| self.prog.has_param(t))).then_some(ps)
            })
        })
    }

    pub(crate) fn fn_bound_with_text<'s>(&self, sig: &'s FnSig, pt: Ty) -> Option<(Vec<Ty>, Ty, &'s str)> {
        let pt = match pt {
            Ty::Ref(_, i) => *i,
            t => t,
        };
        let Ty::Param(g) = pt else { return None };
        let (_, bounds) = sig.generics.get(g as usize)?;
        let (text, (_, ps, r)) = bounds.iter().find_map(|b| crate::ast_summary::parse_fn_bound(b).map(|x| (b.as_str(), x)))?;
        let names: Vec<&str> = sig.generics.iter().map(|g| g.0.as_str()).collect();
        let ps = ps.iter().map(|t| self.prog.resolve_bound_g(t, &names, sig.self_ty).ok()).collect::<Option<Vec<Ty>>>()?;
        Some((ps, self.prog.resolve_bound_g(&r, &names, sig.self_ty).ok()?, text))
    }

    /// The `AsyncFn` / `AsyncFnMut` / `AsyncFnOnce` trait of a bound on pt, a type parameter of sig
    pub(crate) fn async_fn_bound_kind(&self, sig: &FnSig, pt: Ty) -> Option<&'static str> {
        let Ty::Param(g) = pt else { return None };
        let (_, bounds) = sig.generics.get(g as usize)?;
        bounds.iter().find_map(|b| ["AsyncFnOnce", "AsyncFnMut", "AsyncFn"].into_iter().find(|k| b.strip_prefix(k).is_some_and(|r| r.trim_start().starts_with('('))))
    }

    /// E0525 for an async closure of kind has (Bk::async_kinds) where want is wanted: `AsyncFnOnce` for `AsyncFn` or
    /// `AsyncFnMut`, `AsyncFnMut` for `AsyncFn`. At the closure. A closure that returns a future (`move || async move
    /// { .. }`) has the kind its body gives it, named as rustc's: `FnOnce` is `AsyncFnOnce`, `FnMut` `AsyncFnMut`
    pub(crate) fn async_kind_error(&self, t: Ty, want: &str) -> Option<String> {
        let has = match self.bk.async_kinds.iter().find(|x| x.0 == t) {
            Some(&(_, has)) => has,
            None if self.bk.fnonce.contains(&t) => "AsyncFnOnce",
            None if self.bk.fnmut.contains(&t) => "AsyncFnMut",
            None => return None,
        };
        let less = match want {
            "AsyncFn" => has != "AsyncFn",
            "AsyncFnMut" => has == "AsyncFnOnce",
            _ => false,
        };
        let at = self.bk.clo_at.iter().find(|c| c.0 == t).map(|c| c.1)?;
        less.then(|| self.at(at, format!("expected a closure that implements the `{want}` trait, but this closure only implements `{has}` (E0525)")))
    }

    /// The error of an async closure of type t where a bound wants `Fn` / `FnMut` (want, the bound's text) and its
    /// future borrows the closure's captures (Bk::async_lends): rustc's has no such impl then. At the closure
    pub(crate) fn async_lend_error(&self, t: Ty, want: &str) -> Option<String> {
        let want = want.trim_start();
        let w = ["FnMut", "Fn"].into_iter().find(|k| want.strip_prefix(k).is_some_and(|r| r.trim_start().starts_with('(')))?;
        if !self.bk.async_lends.contains(&t) {
            return None;
        }
        let at = self.bk.clo_at.iter().find(|c| c.0 == t).map(|c| c.1)?;
        Some(self.at(at, format!("async closure does not implement `{w}` because it captures state from its environment")))
    }

    /// The parameters of an `AsyncFn(A, B) -> R` bound (`AsyncFnMut`, `AsyncFnOnce`) on pt, a type parameter of sig: the
    /// types an async closure given for it takes, as rustc deduces them from the bound (its result is the future the
    /// closure's body makes)
    pub(crate) fn async_fn_bound_inputs(&self, sig: &FnSig, pt: Ty) -> Option<Vec<Ty>> {
        self.async_fn_bound_sig(sig, pt).map(|x| x.0)
    }

    /// The parameters and the result (the output of the future a call gives) of an `AsyncFn(A, B) -> R` bound on pt,
    /// a type parameter of sig, in sig's type parameters
    pub(crate) fn async_fn_bound_sig(&self, sig: &FnSig, pt: Ty) -> Option<(Vec<Ty>, Ty)> {
        let Ty::Param(g) = pt else { return None };
        let (_, bounds) = sig.generics.get(g as usize)?;
        let (_, ps, ret) = bounds.iter().filter(|b| b.starts_with("AsyncFn")).find_map(|b| crate::ast_summary::parse_async_fn_bound(b))?;
        let names: Vec<&str> = sig.generics.iter().map(|g| g.0.as_str()).collect();
        let ps = ps.iter().map(|t| self.prog.resolve_bound_g(t, &names, sig.self_ty).ok()).collect::<Option<Vec<_>>>()?;
        Some((ps, self.prog.resolve_bound_g(&ret, &names, sig.self_ty).ok()?))
    }

    /// The fn pointer type that expressions es all coerce to when they are two or more distinct closures with no
    /// captures and one signature (rustc's coercion of a match's arms or an array's elements to their least upper
    /// bound). None otherwise, also when they are one closure type
    /// The element type that `&String` and `&str` elements coerce to together (`vec![&string, "abc"]`: `&str`), when
    /// both kinds are among them and nothing else
    pub(crate) fn str_refs_lub(&self, es: &[&Expr]) -> Option<Ty> {
        let string = self.prog.struct_index.get("String").copied();
        let (mut strs, mut strings) = (0, 0);
        for e in es {
            match self.peek(e)? {
                Ty::Ref(false, Ty::Str) => strs += 1,
                Ty::Ref(_, Ty::Struct(s)) if Some(self.prog.base_of(*s)) == string => strings += 1,
                _ => return None,
            }
        }
        (strs > 0 && strings > 0).then(|| Ty::Ref(false, crate::types::intern(Ty::Str)))
    }

    pub(crate) fn closures_lub(&self, es: &[&Expr]) -> Option<Ty> {
        if es.len() < 2 {
            return None;
        }
        // (each member: a closure with no captures (an expression, or a local of such a closure's type), a fn item
        // that is not generic, a fn pointer, or an arm that diverges (`unimplemented!()`), which asks nothing. The
        // signature from those whose types are known; a closure whose parameters are not written takes it when it has
        // as many)
        let mut sig: Option<(Vec<Ty>, Ty)> = None;
        let mut open_arity: Vec<usize> = vec![];
        let mut kinds: Vec<Option<Ty>> = vec![];
        let mut fn_items: Vec<u32> = vec![];
        let mut members = 0;
        let mut any_closure = false;
        let mut is_unsafe = false;
        let mut agree = |sig: &mut Option<(Vec<Ty>, Ty)>, s: (Vec<Ty>, Ty)| -> bool {
            if s.0.iter().chain([&s.1]).any(|&x| self.prog.has_param(x)) {
                return false;
            }
            match sig {
                Some(prev) => *prev == s,
                None => {
                    *sig = Some(s);
                    true
                }
            }
        };
        for e in es {
            let c = strip_paren(e);
            match c {
                _ if super::diverges(c) => continue,
                Expr::Closure(_, ps, ret_ann, _, _) => {
                    let k = self.closure_ix.get(&format!("@{}", c as *const Expr as usize)).or_else(|| self.closure_ix.get(&crate::ast_closure::closure_key(c)));
                    match k.and_then(|k| self.prog.closure_by.get(&(self.root, *k))) {
                        Some(cid) => {
                            if !self.prog.closures[cid].captures.is_empty() {
                                return None;
                            }
                        }
                        None => {
                            if crate::ast_closure::free_vars(c).iter().any(|n| self.lookup(n).is_some()) {
                                return None;
                            }
                        }
                    }
                    // Body inference can determine the signature without a written annotation.
                    // Reference lifetimes are not represented in the inferred function pointer type.
                    let inferred = |key| self.lets.get(&key).copied().filter(|&ty| !has_ref(ty, 0));
                    let params: Option<Vec<Ty>> = ps.iter().map(|(pat, ty)| {
                        ty.as_ref().and_then(|ty| self.parse_ty(ty).ok())
                            .or_else(|| inferred(pat as *const Pat as usize))
                    }).collect();
                    let ret = match ret_ann {
                        Some(t) => self.parse_ty(t).ok(),
                        None => inferred(c as *const Expr as usize)
                            .or_else(|| self.peek(e).filter(|t| !matches!(t, Ty::Struct(s) if self.prog.closure_of_struct.contains_key(&self.prog.base_of(*s))))),
                    };
                    match (params, ret) {
                        (Some(params), Some(ret)) => {
                            if !agree(&mut sig, (params, ret)) {
                                return None;
                            }
                        }
                        _ => open_arity.push(ps.len()),
                    }
                    kinds.push(None);
                    any_closure = true;
                }
                Expr::Path(None, p) if p.segs.len() == 1 && self.lookup(&p.segs[0].name).is_some() => {
                    let (_, t) = self.lookup(&p.segs[0].name)?;
                    match t {
                        Ty::Struct(sid) if self.prog.closure_of_struct.contains_key(&self.prog.base_of(sid)) => {
                            if !self.prog.structs[sid as usize].fields.is_empty() {
                                return None;
                            }
                            // (a parameter or result with a reference: its lifetime (`|x: &'static u32|`) is not in the
                            // fn pointer type, and the region check of an explicit cast (rg_closure_fnptr) would not run;
                            // not coerced, as before)
                            let cs = self.closure_sig(t)?;
                            if cs.0.iter().chain([&cs.1]).any(|&p| has_ref(p, 0)) {
                                return None;
                            }
                            if !agree(&mut sig, cs) {
                                return None;
                            }
                            any_closure = true;
                        }
                        Ty::Fn(f) => {
                            is_unsafe |= f.is_unsafe;
                            if !agree(&mut sig, (f.params.clone(), f.ret)) {
                                return None;
                            }
                        }
                        _ => return None,
                    }
                    kinds.push(Some(t));
                }
                _ => {
                    // (a fn item that is not generic, or a value of a fn pointer type (`foo as FnPointer`))
                    let ft = match self.fn_item(c) {
                        Some(fid) if self.prog.sigs[fid as usize].generics.is_empty() => {
                            let fs = &self.prog.sigs[fid as usize];
                            kinds.push(Some(Ty::Param(crate::program::HOLE)));
                            fn_items.push(fid);
                            is_unsafe |= self.prog.pointer_is_unsafe_in(fs, self.root);
                            (fs.params.clone(), fs.ret)
                        }
                        Some(_) => return None,
                        None => match self.peek(c)? {
                            Ty::Fn(f) => {
                                kinds.push(Some(Ty::Fn(f)));
                                is_unsafe |= f.is_unsafe;
                                (f.params.clone(), f.ret)
                            }
                            _ => return None,
                        },
                    };
                    if !agree(&mut sig, ft) {
                        return None;
                    }
                }
            }
            members += 1;
        }
        let (params, ret) = sig?;
        if members < 2 || open_arity.iter().any(|&n| n != params.len()) {
            return None;
        }
        // (one closure type alone is no coercion: `[|x| x; 2]`-like arms of the same closure, or one closure local
        // used twice (`[c, c]`), stay it. The types: each closure written is one of its own; a local's, a fn item's
        // (by the item) and a fn pointer's are as many as they are different)
        let mut types: Vec<String> = vec![];
        let mut items = fn_items.iter();
        for (i, k) in kinds.iter().enumerate() {
            let key = match k {
                None => format!("literal#{i}"),
                Some(Ty::Param(crate::program::HOLE)) => format!("item#{}", items.next().copied().unwrap_or(u32::MAX)),
                Some(t) => format!("{t:?}"),
            };
            if !types.contains(&key) {
                types.push(key);
            }
        }
        let distinct_closures = types.len() >= 2;
        if !any_closure && !kinds.iter().any(|k| matches!(k, Some(Ty::Param(_)))) {
            return None;
        }
        distinct_closures.then(|| Ty::Fn(crate::types::intern_fn(crate::types::FnTy { variadic: false, static_adt_output: false, foreign_abi: false, is_unsafe, params, ret })))
    }

    /// If t is a closure type (a struct instance), its argument and return types
    pub(crate) fn closure_sig(&self, t: Ty) -> Option<(Vec<Ty>, Ty)> {
        if let Ty::Fn(f) = t {
            return Some((f.params.clone(), f.ret));
        }
        let Ty::Struct(sid) = t else { return None };
        // (`AssertUnwindSafe<F>`: called as F, without arguments)
        if let Some(inner) = self.prog.unwind_safe_inner(t) {
            return self.closure_sig(inner).filter(|(ps, _)| ps.is_empty());
        }
        let cid = *self.prog.closure_of_struct.get(&self.prog.base_of(sid))?;
        let args = &self.prog.structs[sid as usize].args;
        let s0 = &self.prog.sigs[cid as usize];
        Some((s0.params[1..].iter().map(|&p| self.prog.subst(p, args)).collect(), self.prog.subst(s0.ret, args)))
    }

    /// A wrapped Vec collects wrapped elements. Infer its element and error
    /// types separately from the corresponding positions of the iterator item.
    fn collect_wrapped_vec_type(&self, target: Ty, item: Ty) -> Option<Ty> {
        let (Ty::Struct(target), Ty::Struct(item)) = (target, item) else { return None };
        let base = self.prog.base_of(target);
        if !matches!(self.std_struct_name(target), "Option" | "Result") || self.prog.base_of(item) != base {
            return None;
        }
        let mut args = self.prog.structs[target as usize].args.clone();
        let item_args = &self.prog.structs[item as usize].args;
        let [Ty::Struct(vector), ..] = args.as_slice() else { return None };
        if self.std_struct_name(*vector) != "Vec" || item_args.len() != args.len() {
            return None;
        }
        let &[element] = self.prog.structs[*vector as usize].args.as_slice() else { return None };
        if has_hole(self.prog, element) && crate::acg::hole_fits(self.prog, element, item_args[0]) {
            args[0] = Ty::Struct(self.prog.instantiate(self.prog.base_of(*vector), vec![item_args[0]]).ok()?);
        }
        for (arg, &item_arg) in args.iter_mut().zip(item_args).skip(1) {
            if has_hole(self.prog, *arg) && crate::acg::hole_fits(self.prog, *arg, item_arg) {
                *arg = item_arg;
            }
        }
        self.prog.instantiate(base, args).ok().map(Ty::Struct)
    }

    /// Solves type parameters from associated type bounds (`I: Iterator<Item = T>` /
    /// `where Self: Iterator<Item = &T>`). The `_` of `collect::<Vec<_>>()` is filled with `Self::Item`
    pub(crate) fn solve_assoc_bounds(&self, sig: &FnSig, sol: &mut [Option<Ty>]) {
        let names: Vec<&str> = sig.generics.iter().map(|g| g.0.as_str()).collect();
        for pass in 0..2 {
            let mut waiting_for_args = false;
            for (g, (_, bounds)) in sig.generics.iter().enumerate() {
                let Some(gt) = sol[g] else { continue };
                if self.prog.has_param(gt) {
                    continue;
                }
                for b in bounds {
                    for (name, want) in assoc_constraints(b) {
                        // (`I: Iterator<Item = &'a Self>` of an impl's fn: its self type, `Base::multi(iter)`)
                        let Ok(want) = self.prog.resolve_bound_g(&want, &names, sig.self_ty) else { continue };
                        let tr = b.split('<').next().unwrap_or(b).trim().rsplit("::").next().unwrap_or(b);
                        // Callable blanket impls can supply parameters from the call signature.
                        if self.prog.tdb.user.contains(tr) && !self.prog.holds_placeholder(gt, 0) && !matches!(gt, Ty::Dyn(_))
                            && self.prog.callable_sig(gt).is_none()
                        {
                            let target = self.prog.partial_subst(want, sol);
                            if !self.prog.has_param(target) {
                                continue;
                            }
                            let Some((_, args)) = crate::ast_summary::bound_args(b) else { continue };
                            let Some(args) = args.iter().map(|syn| {
                                let arg = self.prog.resolve_bound_g(syn, &names, sig.self_ty).ok()?;
                                let arg = self.prog.partial_subst(arg, sol);
                                if self.prog.has_param(arg) {
                                    waiting_for_args = true;
                                    return None;
                                }
                                Some(arg)
                            }).collect::<Option<Vec<_>>>() else { continue };
                            let actual = self.prog.tdb.infer_binding(self.prog, gt, tr, &name, &args);
                            let actual = actual.or_else(|| {
                                // (a projection of an impl parameter, `type Item = F::Output;` with F a closure,
                                // against a bare parameter or an open shape, `Self: ParallelIterator<Item = (A, B)>`)
                                if !args.is_empty() {
                                    return None;
                                }
                                let value = self.prog.unique_assoc_of_targs(gt, tr, &args, &name)?;
                                (self.prog.evaluate(gt, tr) == crate::program::Certainty::Yes).then_some(value)
                            });
                            if let Some(actual) = actual {
                                let mut candidate = sol.to_vec();
                                if self.prog.match_ty_exact(target, actual, &mut candidate) {
                                    sol.copy_from_slice(&candidate);
                                }
                            }
                            continue;
                        }
                        // (`I: IntoIterator<Item = A>` with a Vec or a HashMap: the prelude's collections have an `into_iter`
                        // method, not an IntoIterator impl; the Item is that of the iterator it returns)
                        // A prelude guard exposes Deref::Target through its
                        // method. Resolve it before an unrelated blanket impl's
                        // associated type of the same name.
                        let deref = if name == "Target" && matches!(tr, "Deref" | "DerefMut")
                            && !self.prog.user_traits.contains(tr)
                            && let Ty::Struct(sid) = gt
                            && self.prog.is_prelude_struct(sid)
                        {
                            self.deref_target(sid)
                        } else {
                            None
                        };
                        let actual = deref.or_else(|| self.prog.assoc_of(gt, &name)).or_else(|| {
                            if name != "Item" || !b.trim_start().starts_with("IntoIterator") {
                                return None;
                            }
                            let Ty::Struct(sid) = gt else { return None };
                            let id = self.prog.std_method(sid, "into_iter")?;
                            // (the method is the generic one, `IntoIter<T0>`: the instance's arguments go in)
                            let args = self.prog.structs[sid as usize].args.clone();
                            let ret = self.prog.subst(self.prog.sigs[id as usize].ret, &args);
                            if self.prog.has_param(ret) {
                                return None;
                            }
                            self.prog.assoc_of(ret, "Item")
                        });
                        if let Some(actual) = actual {
                            self.prog.match_ty(want, actual, sol);
                        }
                    }
                }
            }
            if pass == 0 && waiting_for_args {
                self.args_from_bounds(sig, sol);
            }
        }
        for g in 0..sol.len() {
            let Some(t) = sol[g] else { continue };
            if !has_hole(self.prog, t) {
                continue;
            }
            if !sig.generics[g].1.iter().any(|b| b == "__FromIter") {
                let Ty::Struct(vec) = t else { continue };
                if self.std_struct_name(vec) != "Vec" || self.prog.tdb.user.contains("Extend")
                    || self.prog.structs[vec as usize].args != [Ty::Param(crate::program::HOLE)]
                    || self.prog.impl_targs.get("Extend").is_some_and(|impls| {
                        impls.iter().any(|(receiver, _, count)| {
                            self.prog.match_ty_exact(*receiver, t, &mut vec![None; *count])
                        })
                    })
                {
                    continue;
                }
                let mut bounds = sig.generics[g].1.iter().filter_map(|bound| {
                    let (tr, arguments) = crate::ast_summary::bound_args(bound)?;
                    (tr == "Extend").then_some(arguments)
                });
                let Some(arguments) = bounds.next() else { continue };
                let [input] = arguments.as_slice() else { continue };
                if bounds.next().is_some() {
                    continue;
                }
                let arguments: Vec<_> = sol.iter().map(|s| s.unwrap_or(Ty::Param(crate::program::HOLE))).collect();
                if let Some(item) = self.prog.signature_projection(sig, input, &names, &arguments)
                    && !self.prog.has_param(item)
                    && !matches!(item, Ty::Ref(false, inner) if self.prog.evaluate(*inner, "Copy") != crate::program::Certainty::No)
                {
                    if let Ok(vector) = self.prog.instantiate(self.prog.base_of(vec), vec![item]) {
                        sol[g] = Some(Ty::Struct(vector));
                    }
                }
                continue;
            }
            let item = sol.first().copied().flatten().filter(|&s| !self.prog.has_param(s)).and_then(|s| self.prog.assoc_of(s, "Item"));
            if let Some(item) = item {
                if let Some(target) = self.collect_wrapped_vec_type(t, item) {
                    sol[g] = Some(target);
                    continue;
                }
                let mut args: Vec<Ty> = (0..=crate::program::HOLE).map(Ty::Param).collect();
                args[crate::program::HOLE as usize] = item;
                sol[g] = Some(self.prog.subst(t, &args));
            }
        }
    }

    /// `b[lo..hi]` of a struct with an `Index` of its own for that range of usize (`impl Index<RangeFrom<usize>> for
    /// W`, smallvec's `impl<A: Array, I: SliceIndex<[A::Item]>> Index<I> for SmallVec<A>`): what its `index` gives a
    /// reference to
    pub(crate) fn own_range_index(&self, b: &Expr, rg: &Expr) -> Option<Ty> {
        let t = self.strip_refs(self.peek(b)?);
        let Ty::Struct(_) = t else { return None };
        let key = self.own_range_index_key(rg)?;
        self.prog.index_method(t, key, "index").map(|(_, _, out)| out).filter(|&o| !self.prog.has_param(o))
    }

    pub(crate) fn range_base(&self, has_start: bool, has_end: bool, inclusive: bool) -> Option<u32> {
        let name = match (has_start, has_end, inclusive) {
            (true, true, false) => "Range",
            (true, true, true) => "RangeInclusive",
            (true, false, _) => "RangeFrom",
            (false, true, false) => "RangeTo",
            (false, true, true) => "RangeToInclusive",
            (false, false, _) => "RangeFull",
        };
        self.prog.struct_index.get(name).copied()
    }

    pub(crate) fn own_range_index_key(&self, rg: &Expr) -> Option<Ty> {
        let Expr::Range(lo, hi, incl) = rg else { return None };
        let base = self.range_base(lo.is_some(), hi.is_some(), *incl)?;
        if lo.is_none() && hi.is_none() {
            return Some(Ty::Struct(base));
        }
        let endpoint = lo.iter().chain(hi.iter()).find_map(|e| {
            let t = self.peek(e)?;
            // Unsuffixed integer literals use the ordinary usize range unless a bound supplies its type.
            match strip_paren(e) {
                Expr::Lit(text, _) if t == Ty::I32 && !text.ends_with("i32") => None,
                _ => Some(t),
            }
        }).unwrap_or(Ty::Usize);
        self.prog.instantiate(base, vec![endpoint]).ok().map(Ty::Struct)
    }

    /// `a..b` / `a..=b` as a value: the prelude's Range / RangeInclusive
    pub(crate) fn range_value(&mut self, rg: &Expr, expected: Option<Ty>) -> R<V> {
        let Expr::Range(start, end, incl) = rg else { return err(SP, "internal: expected a range") };
        let incl = *incl;
        // `(1..)`: a range without an end
        if let (Some(lo), None, false) = (start, end, incl) {
            let Some(&base) = self.prog.struct_index.get("RangeFrom") else {
                return err(SP, "ranges can only be used directly in `for` loops here");
            };
            let et = match expected {
                Some(Ty::Struct(sid)) if self.prog.base_of(sid) == base => self.prog.structs[sid as usize].args.first().copied(),
                _ => None,
            }
            .or_else(|| self.peek(lo));
            let (lv, lt) = self.expr(lo, et)?;
            let sid = self.prog.instantiate(base, vec![lt]).or_else(|e| err(SP, e))?;
            let st = Ty::Struct(sid);
            let a = self.temp(st);
            let (_, ft, off) = self.prog.structs[sid as usize].fields[0];
            self.write(Place::Mem(a, off as i32, ft), lv);
            return Ok((Some(a), st));
        }
        // A zero-sized struct value still has an address when bound, borrowed, or returned.
        if start.is_none() && end.is_none() {
            let ty = self.prog.range_full_ty().ok_or("RangeFull is missing from the prelude")?;
            return Ok((Some(self.temp(ty)), ty));
        }
        if let (None, Some(hi)) = (start, end) {
            let name = if incl { "RangeToInclusive" } else { "RangeTo" };
            if let Some(&base) = self.prog.struct_index.get(name) {
                let et = match expected {
                    Some(Ty::Struct(sid)) if self.prog.base_of(sid) == base => self.prog.structs[sid as usize].args.first().copied(),
                    _ => None,
                }
                .or_else(|| self.peek(hi));
                let (hv, ht) = self.expr(hi, et)?;
                let sid = self.prog.instantiate(base, vec![ht]).or_else(|e| err(SP, e))?;
                let st = Ty::Struct(sid);
                let a = self.temp(st);
                let (_, ft, off) = self.prog.structs[sid as usize].fields[0];
                self.write(Place::Mem(a, off as i32, ft), hv);
                return Ok((Some(a), st));
            }
        }
        let name = if incl { "RangeInclusive" } else { "Range" };
        let (Some(lo), Some(hi)) = (start, end) else {
            return err(SP, "only `a..b` / `a..=b` / `a..` ranges can be used as values");
        };
        let Some(&base) = self.prog.struct_index.get(name) else {
            return err(SP, "ranges can only be used directly in `for` loops here");
        };
        let mut et = match expected {
            Some(Ty::Struct(sid)) if self.prog.base_of(sid) == base => self.prog.structs[sid as usize].args.first().copied(),
            _ => None,
        };
        if et.is_none() {
            et = self.peek(lo).or_else(|| self.peek(hi));
        }
        let (lv, lt) = self.expr(lo, et)?;
        let (hv, ht) = self.expr(hi, Some(lt))?;
        self.same(SP, ht, lt)?;
        let sid = self.prog.instantiate(base, vec![lt]).or_else(|e| err(SP, e))?;
        let st = Ty::Struct(sid);
        let a = self.temp(st);
        let fields = self.prog.structs[sid as usize].fields.clone();
        for (n, ft, off) in fields {
            let v = match n.as_str() {
                "start" => lv,
                "end" => hv,
                _ => Some(self.b.ins().iconst(types::I8, 0)),
            };
            self.write(Place::Mem(a, off as i32, ft), v);
        }
        Ok((Some(a), st))
    }

    /// Argument and return types of `Fn(A, B) -> R` (the inside of a dyn)
    /// A value of type t made of zeros (what a placeholder's call returns in a check: its bits are never used)
    pub(crate) fn zero_of(&mut self, t: Ty) -> V {
        if t == Ty::Unit || t == Ty::Never {
            return (None, t);
        }
        if t.is_agg() {
            let tmp = self.temp(t);
            self.zero(tmp, t);
            return (Some(tmp), t);
        }
        let v = clif_ty(t).map(|ct| if ct == types::I128 { self.int_const(Ty::I128, 0) } else if ct == types::F64 { self.b.ins().f64const(0.0) } else if ct == types::F32 { self.b.ins().f32const(0.0) } else { self.b.ins().iconst(ct, 0) });
        (v, t)
    }

    pub(crate) fn dyn_fn_sig(&self, s: &str) -> R<(Vec<Ty>, Ty)> {
        let s = crate::types::dyn_autos(s).0;
        let Some((_, ps, r)) = crate::ast_summary::parse_fn_bound(s).or_else(|| self.dyn_callable_super(s).and_then(|b| crate::ast_summary::parse_fn_bound(&b))) else {
            return Err(format!("`dyn {s}` is not a function type"));
        };
        let ps = ps.iter().map(|t| self.resolve_body_ty(t)).collect::<R<Vec<Ty>>>()?;
        Ok((ps, self.resolve_body_ty(&r)?))
    }

    /// A call `f(x)` of a value that is not a function: a closure (or a reference to one) or `&dyn Fn`
    pub(crate) fn call_value(&mut self, c: &Expr, expected: Option<Ty>) -> R<V> {
        // (a callee behind std's Rc / Arc, `action(info)` with `action: &Arc<dyn Fn(&Info) + Send + Sync>`
        // (signal-hook-registry's): the call derefs to what is called, as rustc's does)
        if let Expr::Call(func, cargs) = c {
            if let Some(parameter) = self.non_callable_param(func) {
                return err(err_pos(func), format!("expected function, found `{parameter}` {}", super::RIGID_CALLABLE));
            }
            if let Some((f, shared)) = self.rc_callee(func) {
                // (an `FnMut` one behind a pointer that gives no `&mut` of what it holds: E0596)
                if let Some(m) = shared.filter(|_| self.user_code) {
                    return err(err_pos(func), m);
                }
                let call = self.keep_expr(Expr::Call(Box::new(f), cargs.clone()));
                return self.call_value(call, expected);
            }
        }
        let t0 = self.bk.call_temps.len();
        let r = self.call_value_inner(c, expected, false);
        self.bk_call_temps_end(t0);
        r
    }

    /// Check the callee's declared type before a concrete instance can make it callable.
    fn non_callable_param(&self, func: &Expr) -> Option<&str> {
        if !self.user_code || !self.env_rigid || self.inline_depth != 0 || self.closure_body || self.gen_params.is_empty() {
            return None;
        }
        let mut declared = self.gen_ty(func, 0)?;
        while let Ty::Ref(_, inner) | Ty::Box(inner) = declared {
            declared = *inner;
        }
        let Ty::Param(index) = declared else { return None };
        let (name, bounds) = self.prog.sigs[self.root as usize].generics.get(index as usize)?;
        self.prog.tdb.non_callable_bounds(bounds).then_some(name.as_str())
    }

    /// The callee of a call through std's Rc / Arc or a guard of a cell or lock (behind references too) with the derefs written: `(&**f)` for a
    /// trait object of a `Fn` trait, `(**f)` for a closure, a fn pointer, or a Box or another Rc / Arc of one. None
    /// when func is not one, or what it points to is not called. With the error of an `FnMut` one held by a pointer
    /// that derefs only to a shared reference (an Rc, a `Ref`, an `RwLockReadGuard`: rustc's E0596)
    fn rc_callee(&self, func: &Expr) -> Option<(Expr, Option<String>)> {
        let rc_arg = |t: Ty| match t {
            Ty::Struct(sid) => {
                let base = self.prog.base_of(sid);
                let std = self.prog.struct_item.get(base as usize).is_some_and(|&i| i >= self.prog.prelude_from);
                // (and the guards that deref to what they hold: `(c.borrow_mut())()` with `c: RefCell<Box<dyn FnMut()>>`)
                let ptr = matches!(self.prog.structs[base as usize].name.as_str(), "Rc" | "Arc" | "Ref" | "RefMut" | "MutexGuard" | "RwLockReadGuard" | "RwLockWriteGuard");
                (std && ptr).then(|| self.prog.structs[sid as usize].args.first().copied()).flatten()
            }
            _ => None,
        };
        // (a path that names no local is an item: a function, a constructor)
        if let Expr::Path(_, p) = strip_paren(func) {
            if p.segs.len() != 1 || self.lookup(&p.segs[0].name).is_none() {
                return None;
            }
        }
        let mut t = self.peek(func).or_else(|| {
            // A macro can reparse the call without its inference record.
            // Recover the guard of a RefCell holding a callable by its type.
            let Expr::MethodCall(cell, method, ta, args, _) = strip_paren(func) else { return None };
            if !ta.is_empty() || !args.is_empty() { return None; }
            let guard = match method.as_str() {
                "borrow" => "Ref",
                "borrow_mut" => "RefMut",
                _ => return None,
            };
            let cell = self.strip_refs(self.peek(cell)?);
            let Ty::Struct(sid) = rc_arg(cell).unwrap_or(cell) else { return None };
            if self.std_struct_name(sid) != "RefCell" { return None; }
            let &target = self.prog.structs[sid as usize].args.first()?;
            let &base = self.prog.struct_index.get(guard)?;
            if !self.prog.is_prelude_struct(base) { return None; }
            self.prog.instantiate(base, vec![target]).ok().map(Ty::Struct)
        })?;
        // (the deref written, `(*f)(x)` with `f: Rc<dyn Fn(X)>`: the trait object's place, called by its reference)
        if let (Ty::Dyn(s), Expr::Unary(op, ..)) = (t, strip_paren(func)) {
            return (op == "*" && self.dyn_is_callable(s)).then(|| (Expr::Paren(Box::new(Expr::Ref(false, Box::new(func.clone())))), None));
        }
        let mut derefs = 1;
        while let Ty::Ref(_, i) = t {
            t = *i;
            derefs += 1;
        }
        // Calling a user wrapper of a callable object borrows its target.
        // A FnMut object needs the mutable dereference even for a zero-arg call.
        if let Ty::Struct(sid) = t
            && !self.prog.is_prelude_struct(self.prog.base_of(sid))
            && let Some(Ty::Dyn(object)) = self.deref_target(sid)
            && let Some((kind, ..)) = crate::ast_summary::parse_fn_bound(object)
                .or_else(|| self.dyn_callable_super(object).and_then(|b| crate::ast_summary::parse_fn_bound(&b)))
            && matches!(kind.as_str(), "Fn" | "FnMut")
        {
            let method = if kind == "FnMut" { "deref_mut" } else { "deref" };
            self.deref_impl_method(sid, method)?;
            return Some((self.deref_call(func, sid, method), None));
        }
        let inner = rc_arg(t)?;
        // (the first pointer on the way that gives only a shared reference of what it holds)
        let shared_ptr = |t: Ty| match t {
            Ty::Struct(sid) => matches!(self.prog.structs[self.prog.base_of(sid) as usize].name.as_str(), "Rc" | "Arc" | "Ref" | "RwLockReadGuard"),
            _ => false,
        };
        let mut shared = shared_ptr(t).then_some(t);
        // (what the pointer holds is called: through a Box, a reference or another Rc / Arc of it)
        let mut x = inner;
        for _ in 0..8 {
            x = match x {
                Ty::Ref(_, i) | Ty::Box(i) => *i,
                t => match rc_arg(t) {
                    Some(a) => {
                        shared = shared.or(shared_ptr(t).then_some(t));
                        a
                    }
                    None => break,
                },
            };
        }
        let called = match x {
            Ty::Fn(_) => true,
            Ty::Dyn(s) => self.dyn_is_callable(s),
            Ty::Struct(sid) => self.prog.closure_of_struct.contains_key(&self.prog.base_of(sid)),
            _ => false,
        };
        if !called {
            return None;
        }
        let sp = crate::parse::Span { start: expr_start(func), at: expr_start(func) };
        let mut e = func.clone();
        for _ in 0..derefs {
            e = Expr::Unary("*".into(), Box::new(e), sp);
        }
        let fn_mut = match x {
            Ty::Dyn(s) => {
                let object = crate::types::dyn_autos(s).0;
                crate::ast_summary::parse_fn_bound(object).or_else(|| self.dyn_callable_super(object).and_then(|b| crate::ast_summary::parse_fn_bound(&b))).is_some_and(|b| b.0 == "FnMut")
            }
            Ty::Struct(_) => self.bk.fnmut.contains(&x),
            _ => false,
        };
        let shared = shared.filter(|_| fn_mut).map(|p| {
            let Ty::Struct(sid) = p else { unreachable!() };
            match self.prog.structs[self.prog.base_of(sid) as usize].name.as_str() {
                n @ ("Rc" | "Arc") => format!("cannot borrow data in an `{n}` as mutable (E0596)"),
                _ => format!("cannot borrow data in dereference of `{}` as mutable (E0596)", self.prog.tn(p)),
            }
        });
        let e = if matches!(inner, Ty::Dyn(_)) { Expr::Paren(Box::new(Expr::Ref(false, Box::new(e)))) } else { Expr::Paren(Box::new(e)) };
        Some((e, shared))
    }

    /// A closure given directly for F in `fn wrap<F: FnOnce()>(f: F) -> F`
    /// is inferred with the expected call kind. Calling a non-Copy result
    /// consumes the binding, even if this monomorphization copies a capture.
    pub(crate) fn inferred_once_result(&self, init: &Expr, ty: Ty) -> bool {
        let Ty::Struct(sid) = ty else { return false };
        let Expr::Call(f, args) = strip_paren(init) else { return false };
        let Some(cid) = self.prog.closure_of_struct.get(&self.prog.base_of(sid)) else { return false };
        let Some((_, sig)) = self.callee(f) else { return false };
        let Ty::Param(index) = sig.ret else { return false };
        if !args.iter().zip(&sig.params).any(|(arg, &t)| t == sig.ret && matches!(strip_paren(arg), Expr::Closure(..))) {
            return false;
        }
        let Some((_, bounds)) = sig.generics.get(index as usize) else { return false };
        let mut kinds = bounds.iter().filter_map(|b| crate::ast_summary::parse_fn_bound(b).map(|(k, _, _)| k));
        if kinds.next().as_deref() != Some("FnOnce") || kinds.any(|k| k != "FnOnce") { return false; }
        if !borrowck::is_copy(self.prog, ty, 0) { return true; }
        let cd = &self.prog.closures[cid];
        let parent = &self.prog.sigs[cd.parent as usize];
        cd.by_move && cd.param_caps.iter().any(|pc| {
            let Some(Ty::Param(i)) = pc.checked_sub(1).and_then(|p| parent.params.get(p as usize)) else { return false };
            parent.generics.get(*i as usize).is_some_and(|(_, bounds)| {
                !bounds.iter().any(|b| self.prog.bound_implies(b, &["Copy"], false, 0))
            })
        })
    }

    pub(crate) fn opaque_once_expr(&self, expr: &Expr) -> bool {
        if self.prog.opaque_binds.is_empty() && self.bk.opaque_once.is_empty() { return false; }
        let id = match strip_paren(expr) {
            Expr::Path(None, p) => return !self.bk.opaque_once.is_empty() && ident_of(p).and_then(|n| self.lookup(n)).is_some_and(|(loc, _)| self.bk.opaque_once.contains(&loc)),
            Expr::Call(f, _) => self.callee(f).map(|p| p.0),
            Expr::MethodCall(r, m, ..) => self.peek(r).and_then(|t| match self.strip_refs(t) {
                Ty::Struct(s) => self.prog.self_method_of(s, m),
                _ => None,
            }),
            Expr::Block(_, _, b) => return matches!(b.stmts.last(), Some(Stmt::Expr(v, false)) if self.opaque_once_expr(v)),
            Expr::If(_, b, els) => return matches!(b.stmts.last(), Some(Stmt::Expr(v, false)) if self.opaque_once_expr(v)) || els.as_deref().is_some_and(|e| self.opaque_once_expr(e)),
            _ => None,
        };
        id.is_some_and(|id| self.returns_fn_once(id))
    }

    fn returns_fn_once(&self, id: u32) -> bool {
        self.prog.opaque_binds.get(&id).is_some_and(|bs|
            bs.iter().any(|(t, _)| t == "FnOnce") && !bs.iter().any(|(t, _)| t == "Fn" || t == "FnMut"))
    }

    /// The closure type is one whose body gives away a capture that only the entry owning the environment can
    /// (Insts::fnonce_clo: `FnOnce` only, by the borrow check where it was made)
    fn gives_capture_away(&self, ty: Ty) -> bool {
        let Ty::Struct(sid) = ty else { return false };
        let Some(cid) = self.prog.closure_of_struct.get(&self.prog.base_of(sid)) else { return false };
        self.insts.lock().unwrap().fnonce_clo.contains(cid)
    }

    pub(crate) fn consumes_closure(&self, func: &Expr, ty: Ty) -> bool {
        let Ty::Struct(sid) = ty else { return false };
        let base = self.prog.base_of(sid);
        let Some(cid) = self.prog.closure_of_struct.get(&base) else { return false };
        if self.bk.fnonce.contains(&ty) || self.insts.lock().unwrap().fnonce_clo.contains(cid) { return true; }
        // The async shim takes F out of an Option and invokes it once,
        // either inline or from the coroutine entry. Both calls own F
        // even when the local no longer carries its FnOnce bound.
        if matches!(self.prog.names[self.root as usize].as_str(), "__exr_async" | "__exr_async_args") {
            return true;
        }
        // A generic body chooses the call trait from its bounds, even if the concrete closure implements Fn.
        if let Some(Ty::Param(i)) = self.gen_ty(func, 0) {
            if let Some((_, bounds)) = self.prog.sigs[self.root as usize].generics.get(i as usize) {
                let mut kinds = bounds.iter().filter_map(|b| crate::ast_summary::parse_fn_bound(b.strip_prefix("Async").unwrap_or(b)).map(|(kind, _, _)| kind));
                if let Some(first) = kinds.next() {
                    return first == "FnOnce" && kinds.all(|k| k == "FnOnce");
                }
            }
        }
        // A factory's trailing closure retains its exposed trait through a struct field.
        let parent = self.prog.closures[cid].parent;
        let exposed_once = self.root != parent && self.returns_fn_once(parent)
            && matches!(self.prog.sigs[parent as usize].ret, Ty::Struct(s) if self.prog.base_of(s) == base);
        exposed_once || self.opaque_once_expr(func)
    }

    /// A callee's value down to what is called: through references and Boxes, and, called without arguments, through
    /// `AssertUnwindSafe` (std's `impl FnOnce<()> for AssertUnwindSafe<F>`). Keep each Box allocation with its layout, and
    /// whether through a reference
    /// A call of the fn's parameter `f: F` with `F: FnOnce(&X, ..) -> R` (R made of the fn's type parameters): the
    /// arguments of the bound's elided reference parameters, whose regions are the call's own (higher-ranked), so
    /// the result cannot hold anything of them (`f(core, context)` of tokio's CoreGuard::enter)
    /// Whether no `poll` method of the program (std's `Future::poll`, an impl's, an inherent one) has a result that
    /// borrows its argument, the context: `x.poll(&mut cx)` then holds nothing of cx, whatever x is
    pub(crate) fn polls_keep_context_apart(&mut self) -> bool {
        use crate::types::{R_ELIDED, R_ELIDED_ADT, R_STATIC, R_UNKNOWN};
        if let Some(b) = self.poll_cx_apart {
            return b;
        }
        let prog = self.prog;
        let b = (0..prog.names.len()).all(|id| {
            let sig = &prog.sigs[id];
            // (an overload of another impl is named `Task::poll#1`)
            let last = prog.names[id].path_tail().unwrap_or("");
            let poll = prog.names[id].contains("::") && (last == "poll" || last.strip_prefix("poll#").is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit())));
            if !(poll && sig.has_self && sig.params.len() == 2) {
                return true;
            }
            // (std's `Future::poll`, or an impl of it: its output cannot name the context's lifetime)
            let std_future = |t: &Option<String>| t.as_deref().is_some_and(|t| t.rsplit("::").next() == Some("Future") && !prog.user_traits.contains(t));
            if std_future(&sig.impl_trait) || std_future(&sig.trait_of) {
                return true;
            }
            // (any other `poll`, by its written regions: the result names no lifetime of the context's
            // (`fn poll<'a>(self: Pin<&mut Self>, cx: &mut Context<'a>) -> Poll<&'a Waker>` does), nor an elided one
            // that elision could take from it (no self reference); tokio's `Core::poll(&self, cx: Context<'_>) ->
            // Poll<T::Output>` does not)
            let Some(rs) = sig.regions.as_deref() else {
                // (no written regions (a generic fn): a result of the type parameters only, `Poll<T::Output>`, when
                // the context's type names none of them, so none can be chosen from it)
                return !self.bk_ret_from(id as u32, 1) && !prog.has_param(sig.params[1]) && self.of_params(sig.ret);
            };
            let [recv, cx, ret] = rs.slots.as_slice() else { return false };
            let named = |c: &u8| *c < R_STATIC;
            let elided = |c: &u8| *c == R_ELIDED || *c == R_ELIDED_ADT;
            !cx.contains(&R_UNKNOWN)
                && !cx.iter().any(|c| named(c) && (ret.contains(c) || ret.contains(&R_UNKNOWN) || !sig.generics.is_empty()))
                && (!ret.iter().any(elided) || recv.iter().any(elided) || !cx.iter().any(elided))
        });
        self.poll_cx_apart = Some(b);
        b
    }

    /// Whether the result of closure c, of type ret, holds no borrow of place: c writes its type with every region
    /// named (`|| -> Result<Obj<'a>, E>`), and place is behind a parameter of the fn that is a reference of an elided
    /// lifetime (`env: &mut Env<'a>`), which no lifetime of the fn is known to be outlived by
    fn written_result_apart(&self, c: &Expr, ret: Ty, place: &borrowck::BPlace) -> bool {
        use crate::types::{R_ELIDED, R_ELIDED_ADT, R_STATIC};
        let Expr::Closure(_, _, Some(written), ..) = c else { return false };
        if !matches!(place.proj.first(), Some(borrowck::Proj::Deref(_) | borrowck::Proj::Shr)) {
            return false;
        }
        let Some(slot) = self.bk.params.iter().position(|&l| l == place.local) else { return false };
        // (the parameter itself, not a closure's capture of it)
        let name = &self.bk.locals[place.local as usize].name;
        if self.scopes.iter().rposition(|scope| scope.iter().any(|binding| binding.0 == *name)) != Some(0) {
            return false;
        }
        let Some(sig) = self.prog.sigs.get(self.root as usize) else { return false };
        let Some(regions) = sig.regions.as_deref().filter(|_| sig.params.len() == self.bk.params.len()) else { return false };
        if regions.slots.get(slot).and_then(|slots| slots.first()) != Some(&R_ELIDED) {
            return false;
        }
        let mut slots = crate::regions::Slots {
            lts: regions.lts.clone(), tparams: sig.generics.iter().map(|g| g.0.as_str()).collect(), self_slots: &regions.self_slots,
            self_paths: &[], any: false, in_fn: 0, derived: None, bound: vec![],
        };
        let mut codes = vec![];
        slots.slots(written, false, &mut codes);
        // (a path written with no lifetime is a mark that stands for no region when its type has none)
        codes.retain(|&code| code != R_ELIDED_ADT);
        codes.iter().all(|&code| code <= R_STATIC) && super::regionck::count(self.prog, ret, 0) == Some(codes.len())
    }

    fn callable_param_independent_inputs(&self, func: &Expr, nargs: usize) -> (Vec<usize>, Vec<usize>) {
        let Expr::Path(None, path) = strip_paren(func) else { return Default::default() };
        let Some(name) = ident_of(path) else { return Default::default() };
        self.callable_param_input_loans(name, nargs)
    }

    /// Whether closure c uses its capture `name` only as an argument of the enclosing fn's callable parameters whose
    /// results hold nothing of it (callable_param_input_loans), `|| f(env)`
    fn passed_to_callable_params_only(&self, c: &Expr, name: &str) -> bool {
        crate::ast_closure::call_arg_uses_only(c, name).is_some_and(|calls| calls.iter().all(|(callee, index, count)| {
            self.callable_param_input_loans(callee, *count).0.contains(index)
        }))
    }

    /// Whether a type written in sig's bounds has no elided lifetime: made of sig's type parameters, their projections
    /// with every lifetime named (`T::Kind<'new_local>`), and Option / Result / Box of such
    fn names_its_regions(&self, sig: &FnSig, ty: &crate::parse::Ty) -> bool {
        use crate::parse::Ty as PTy;
        let PTy::Path(None, path) = ty else { return false };
        let Some((last, owner)) = path.segs.split_last() else { return false };
        let named = |arg: &GArg| match arg {
            GArg::Ty(ty) => self.names_its_regions(sig, ty),
            GArg::Lifetime(name) => name != "'_",
            _ => false,
        };
        let holder = match owner {
            [parameter] if sig.generics.iter().any(|(name, _)| *name == parameter.name) => parameter.args.is_empty(),
            [] if sig.generics.iter().any(|(name, _)| *name == last.name) => true,
            _ => matches!(last.name.as_str(), "Option" | "Result" | "Box")
                && (owner.is_empty() || matches!(owner[0].name.as_str(), "std" | "core" | "alloc"))
                && !self.prog.aliases.contains_key(&last.name)
                && self.prog.struct_index.get(&last.name).is_none_or(|&id| self.prog.is_prelude_struct(id)),
        };
        holder && last.fn_args.is_none() && last.args.iter().all(named)
    }

    fn callable_param_input_loans(&self, name: &str, nargs: usize) -> (Vec<usize>, Vec<usize>) {
        // A result made of the enclosing function's type parameters
        // cannot name a reference lifetime bound by the callback.
        fn independent(prog: &crate::program::Program, sig: &FnSig, ty: &crate::types::TySyn, allow_poll: bool) -> bool {
            use crate::types::TySyn;
            match ty {
                TySyn::Prim(_) => true,
                // (or a struct that has no lifetime and no type parameter: `Box<Core>` of tokio's `CoreGuard::enter`)
                TySyn::Named(name) => sig.generics.iter().any(|(parameter, _)| parameter == name)
                    || (!prog.aliases.contains_key(name) && prog.struct_index.get(name).is_some_and(|&id| {
                        prog.structs[id as usize].generics.is_empty()
                            && super::regionck::count(prog, Ty::Struct(id), 0) == Some(0)
                    })),
                TySyn::App(name, args) if matches!(name.as_str(), "Box" | "__p_Box") && !prog.aliases.contains_key(name) => {
                    args.iter().all(|ty| independent(prog, sig, ty, allow_poll))
                }
                TySyn::Tuple(types) => types.iter().all(|ty| independent(prog, sig, ty, allow_poll)),
                TySyn::App(name, args) if matches!(name.as_str(), "Result" | "Option" | "__p_Result" | "__p_Option")
                    || allow_poll && matches!(name.as_str(), "Poll" | "__p_Poll") =>
                {
                    !prog.aliases.contains_key(name)
                        && prog.struct_index.get(name).is_some_and(|id| {
                            prog.struct_item.get(*id as usize).is_some_and(|&item| item >= prog.std_items_from)
                        })
                        && args.iter().all(|ty| independent(prog, sig, ty, allow_poll))
                }
                _ => false,
            }
        }
        (|| {
            let (_, parameter) = self.generic_args.iter().find(|(local, _)| local == name)?;
            // Generic arguments include captured parameters in a closure.
            if self.scopes.iter().rposition(|scope| scope.iter().any(|binding| binding.0 == name)) != Some(0) {
                return None;
            }
            let sig = &self.prog.sigs[self.root as usize];
            let (_, bounds) = sig.generics.iter().find(|(generic, _)| generic == parameter)?;
            let directly_passed = self.bk.params.contains(&self.bk_local_of(name)?);
            let (bound, parameters, outer_only) = bounds.iter().find_map(|bound| {
                let (_, parameters, result) = crate::ast_summary::parse_fn_bound(bound)?;
                if parameters.len() != nargs {
                    return None;
                }
                let outer_only = directly_passed && (independent(self.prog, sig, &result, false)
                    || crate::ast_summary::fn_bound_written_result(bound).is_some_and(|ty| self.names_its_regions(sig, &ty)));
                (outer_only || independent(self.prog, sig, &result, true)).then_some((bound, parameters, outer_only))
            })?;
            if !parameters.iter().any(|ty| matches!(ty, crate::types::TySyn::Ref(..))) {
                return None;
            }
            let mut access = Vec::new();
            let mut contents = Vec::new();
            for (index, anonymous) in crate::ast_summary::fn_bound_elided_inputs(bound)? {
                // Keep the contents when the pointee may carry a region chosen
                // by the caller, including through a type argument or an alias.
                if let Some(anonymous) = anonymous
                    && let crate::types::TySyn::Ref(_, pointee) = &parameters[index]
                    && let crate::types::TySyn::Named(name) = &**pointee
                    && !sig.generics.iter().any(|(param, _)| param == name)
                    && !self.prog.aliases.contains_key(name)
                    && let Some(&id) = self.prog.struct_index.get(name)
                    && self.prog.structs[id as usize].generics.is_empty()
                    && (anonymous == 0 || self.prog.adt_regions.get(&id).is_some_and(|r| r.lts.len() == anonymous))
                {
                    access.push(index);
                    contents.push(index);
                } else if outer_only {
                    access.push(index);
                }
            }
            Some((access, contents))
        })().unwrap_or_default()
    }

    fn callee_peel(&mut self, mut v: Value, mut t: Ty, no_args: bool) -> (Value, Ty, Vec<(Value, Ty)>, bool) {
        let (mut boxes, mut refs) = (Vec::new(), false);
        loop {
            match t {
                Ty::Ref(_, Ty::Dyn(_)) | Ty::Box(Ty::Dyn(_)) => break,
                Ty::Ref(_, i) | Ty::Box(i) => {
                    if matches!(t, Ty::Box(_)) {
                        boxes.push((v, *i));
                    } else {
                        refs = true;
                    }
                    if !i.is_agg() {
                        v = self.load_pointer_word(v, 0);
                    }
                    t = *i;
                }
                // (its one field, at the struct's start)
                Ty::Struct(_) if no_args && self.prog.unwind_safe_inner(t).is_some() => {
                    let inner = self.prog.unwind_safe_inner(t).unwrap();
                    if !inner.is_agg() {
                        let Some(ct) = clif_ty(inner) else { break };
                        v = self.load_scalar(inner, ct, v, 0);
                    }
                    t = inner;
                }
                _ => break,
            }
        }
        (v, t, boxes, refs)
    }

    // Resolve an inferred owner of a trait's default function pointer from
    // the actual arguments, e.g. <_>::CALL(&value) for fn(&Self).
    fn infer_const_callee(&self, func: &Expr, args: &[Expr]) -> Option<(u32, Ty)> {
        let Expr::Path(Some(q), path) = func else { return None };
        if !matches!(**q, crate::parse::Ty::Infer) || path.segs.len() != 1 { return None; }
        let mut found = None;
        for &ci in self.prog.const_by_last.get(&path.segs[0].name)? {
            let c = &self.prog.consts[ci as usize];
            let Ty::Fn(ft) = c.ty else { continue };
            let Some((tr, _)) = c.name.rsplit_once("::") else { continue };
            if !self.prog.trait_decls.contains(tr) || ft.params.len() != args.len() || !self.prog.has_param(c.ty) { continue; }
            let mut sol = vec![None];
            for (&param, arg) in ft.params.iter().zip(args) {
                if let Some(actual) = self.peek(arg) { self.prog.match_ty(param, actual, &mut sol); }
            }
            let Some(owner) = sol[0] else { continue };
            if !self.prog.implements(owner, tr) { continue; }
            if found.is_some() { return None; }
            let key = format!("{} as {tr}::{}", self.ty_key(owner), path.segs[0].name);
            let item = self.prog.const_index.get(&key).copied().unwrap_or(ci);
            found = Some((item, owner));
        }
        found
    }

    fn call_value_inner(&mut self, c: &Expr, expected: Option<Ty>, explicit_deref: bool) -> R<V> {
        let Expr::Call(func, cargs) = c else { return err(SP, "internal: expected a call") };
        // Hold a temporary callee while its arguments are evaluated.
        let outer_len = self.bk.frames.last().map(|f| f.len());
        self.bk_frame();
        let mut temporary = None;
        let (v, mut t) = if let Some((ci, owner)) = self.infer_const_callee(func, cargs) {
            let ty = self.prog.subst(self.prog.consts[ci as usize].ty, &[owner]);
            self.const_value(func, ci, Some(ty))?
        } else if is_place_expr(func) && !matches!(&**func, Expr::Path(..) if self.fn_item(func).is_some()) {
            let p = self.place(func)?;
            self.read(p)
        } else {
            // An immediately called closure has argument types even if a
            // parameter never occurs in its body.
            if let Expr::Closure(_, params, _, _, _) = strip_paren(func)
                && !params.is_empty() && params.len() == cargs.len()
                && self.closure_hint.is_none()
                && params.iter().all(|(_, t)| t.is_none())
                && let Some(inputs) = cargs.iter().map(|arg| self.peek(arg)).collect::<Option<Vec<_>>>()
            {
                self.closure_hint = Some((inputs, expected));
            }
            let r = self.expr(func, None)?;
            if let (Some(v), t) = r {
                temporary = self.own_temp(v, t).and_then(|_| self.temps.last().copied());
            }
            r
        };
        let callee_srcs = self.bk_frame_end();
        let Some(mut v) = v else {
            if t == Ty::Never && let Expr::Block(_, _, block) = strip_paren(func) {
                // The callee diverges before the call can constrain its type.
                let pos = match block.stmts.last() {
                    Some(Stmt::Expr(Expr::Return(_, pos), _)) => *pos,
                    _ => block.spos.get(0).unwrap_or_else(|| block_end_pos(block)),
                };
                return Err(self.at(pos, "type annotations needed for the callee (E0282)".into()));
            }
            return err(SP, "expected a function");
        };
        let raw_callee = (v, t);
        let peeled = self.callee_peel(v, t, cargs.is_empty());
        v = peeled.0;
        t = peeled.1;
        let (callee_boxes, callee_refs) = (peeled.2, peeled.3);
        let args: Vec<&Expr> = cargs.iter().collect();
        // (an `FnOnce` closure called by name: the call takes it (E0382 when it is called again))
        if let Ty::Struct(sid) = raw_callee.1 && let Some(id) = self.prog.function_item_target(sid) {
            return self.call_fn(id, None, &args, None, None, err_pos(func));
        }
        let consume = !matches!(raw_callee.1, Ty::Ref(..)) && self.consumes_closure(func, t);
        if consume && is_place_expr(func) && self.peek(func) == Some(raw_callee.1) {
            self.bk_acc(func, borrowck::Acc::Move);
        }
        // (an `FnMut` closure called by name: a `&mut` of it (E0596 when it is not `mut`); through a reference, a `&mut`
        // of what it points to (E0596 behind a `&`))
        if matches!(t, Ty::Struct(_)) && self.bk.fnmut.contains(&t) && !consume && is_place_expr(func) {
            // (through every reference to it: `&&mut c` is behind a `&`, `&mut &mut c` is not)
            let mut ft = self.peek(func);
            let mut x: &Expr = func;
            let mut n = 0;
            while let Some(Ty::Ref(_, i)) = ft {
                if n > 8 {
                    break;
                }
                let sp = crate::parse::Span { start: expr_start(func), at: expr_start(func) };
                x = self.keep_expr(Expr::Unary("*".into(), Box::new(x.clone()), sp));
                ft = Some(*i);
                n += 1;
            }
            let target: Option<&Expr> = (ft == Some(t)).then_some(x);
            if let Some(x) = target {
                self.bk.no_loan_src = true;
                self.bk_borrow(x, true, err_pos(func));
                self.bk.no_loan_src = false;
            }
        }
        // (a closure called: what it borrows is held until the call, after its arguments, as rustc's `&c` of the
        // call (`c(take(v))` with c capturing v by reference is E0505))
        if let Ty::Struct(sid) = t {
            if self.prog.closure_of_struct.contains_key(&self.prog.base_of(sid)) {
                // (and the closure itself, which the call borrows: `c(drop(c))` is E0505)
                let mut hold = callee_srcs.clone();
                if is_place_expr(func) && self.bk_on() {
                    if let Some(ln) = self.bk_loan_only(func, false) {
                        hold.push(borrowck::Src::Loan(ln));
                    }
                }
                self.bk_callee_hold(&hold);
            }
        }
        self.bk_frame();
        let r = match t {
            Ty::Struct(sid) => {
                let Some(&cid) = self.prog.closure_of_struct.get(&self.prog.base_of(sid)) else {
                    // (a type parameter's placeholder bounded by `Fn` / `FnMut` / `FnOnce` (zustc check of a generic fn
                    // nothing calls): the call is checked against the bound, its result a value of the bound's result
                    // type; `FnMut` borrows the callee mutably, `FnOnce` takes it. A bound of a program's trait whose
                    // supertrait is one (`C: Callback` of `trait Callback: Fn(u8) -> u8 {}`) is that one)
                    let bound = self.prog.structs[sid as usize].placeholder.as_ref().and_then(|bs| {
                        bs.iter().find_map(|b| crate::ast_summary::parse_fn_bound(b).map(|(k, _, _)| (k, b.clone()))).or_else(|| {
                            bs.iter().find_map(|b| self.prog.callable_super_text(b)).and_then(|b| crate::ast_summary::parse_fn_bound(&b).map(|(k, _, _)| (k, b.into_owned())))
                        })
                    });
                    if let (Some((kind, b)), true) = (bound, self.prog.is_placeholder(sid)) {
                        let (ps, ret) = self.dyn_fn_sig(&b).map_err(|e| self.at(SP, e))?;
                        // (the bound's arity and its parameters of primitive types. A placeholder's instance's type errors
                        // are not reported (see compile_once): it stops being checked. A name a macro's expansion
                        // shadows (no hygiene) may be such a callee)
                        if args.len() != ps.len() {
                            return err(err_pos(func), format!("this function takes {} arguments but {} were supplied (a call through the bound `{b}`) (E0057)", ps.len(), args.len()));
                        }
                        if is_place_expr(func) && kind == "FnOnce" && self.peek(func) == Some(t) {
                            self.bk_acc(func, borrowck::Acc::Move);
                        } else if is_place_expr(func) && kind != "FnOnce" {
                            // (through every reference to it, as a closure's call: `f: &F` with `F: FnMut()` is a `&mut`
                            // of `*f`, behind a `&` (E0596))
                            let mut ft = self.peek(func);
                            let mut x: &Expr = func;
                            let mut n = 0;
                            while let Some(Ty::Ref(_, i)) = ft {
                                if n > 8 {
                                    break;
                                }
                                let sp = crate::parse::Span { start: expr_start(func), at: expr_start(func) };
                                x = self.keep_expr(Expr::Unary("*".into(), Box::new(x.clone()), sp));
                                ft = Some(*i);
                                n += 1;
                            }
                            if ft == Some(t) {
                                self.bk.no_loan_src = true;
                                self.bk_borrow(x, kind == "FnMut", err_pos(func));
                                self.bk.no_loan_src = false;
                            }
                        }
                        // (a bound that writes `'static` (`F: Fn(&'static u8)`): checked from here on, as a `dyn Fn`'s)
                        if !self.rg.on && self.rg.eligible && self.inline_depth == 0 && b.contains("'static") {
                            self.rg_late_on();
                        }
                        let mut never = false;
                        let prim = |t: Ty| t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char);
                        for (a, &pt) in args.iter().zip(&ps) {
                            let (_, at) = self.expr(a, Some(pt))?;
                            never |= at == Ty::Never;
                            if at != Ty::Never && at != pt && prim(at) && prim(pt) {
                                return err(expr_start(a), format!("mismatched types: expected `{}`, found `{}` (an argument of a call through the bound `{b}`) (E0308)", self.prog.tn(pt), self.prog.tn(at)));
                            }
                        }
                        // (the arguments flow into the regions the bound's parameters write, as for a `dyn Fn`)
                        self.rg_dyn_fn_args(&b, &args);
                        let r = if never { (None, Ty::Never) } else { self.zero_of(ret) };
                        // (a result that borrows an argument by the bound's lifetimes holds the argument's loans:
                        // `let y = f(&x);` with `F: Fn(&isize) -> &isize`)
                        let from = if matches!(ret, Ty::Ref(..)) || self.bk_ty(ret).1 { crate::ast_summary::fn_bound_ret_from(&b) } else { vec![] };
                        self.bk_frame_end_call_from(&args, &from);
                        return Ok(r);
                    }
                    if self.user_code && self.env_rigid && self.inline_depth == 0 && !self.closure_body
                        && (self.prog.structs[sid as usize].placeholder.as_ref().is_some_and(|bounds| self.prog.tdb.non_callable_bounds(bounds))
                            || matches!(self.std_struct_name(sid), "Option" | "Result"))
                    {
                        return err(err_pos(func), format!("expected function, found `{}` {}", self.prog.tn(t), super::RIGID_CALLABLE));
                    }
                    return err(SP, format!("expected a function, found `{}`", self.prog.tn(t)));
                };
                // (a closure made where nothing was expected, a parameter of it a reference: its signature's regions
                // are one for all its calls (rustc's inference variables), not each call's own)
                let base = self.prog.base_of(sid);
                if self.hr_lost.iter().any(|h| h.0 == base) {
                    if !self.rg.on && self.rg.eligible && self.inline_depth == 0 {
                        self.rg_late_on();
                    }
                    self.rg.shared_clo = Some((base, self.clo_ret_param.iter().find(|x| x.0 == base).map(|x| x.1)));
                }
                // Move a place into a temporary before evaluating the arguments. An argument can return
                // from the enclosing function or assign the original place a new closure.
                let owner = if !consume || !self.needs_drop(raw_callee.1) {
                    None
                } else if temporary.is_some() {
                    temporary
                } else {
                    if raw_callee.1.is_agg() {
                        let tmp = self.temp(raw_callee.1);
                        self.copy(tmp, raw_callee.0, raw_callee.1);
                        // (the closure in the copy: the copy itself, or what an `AssertUnwindSafe` in it holds)
                        v = self.callee_peel(tmp, raw_callee.1, cargs.is_empty()).0;
                    }
                    self.mark_moved(func);
                    self.own_temp(if raw_callee.1.is_agg() { v } else { raw_callee.0 }, raw_callee.1);
                    self.temps.last().copied()
                };
                // (a closure whose result is made of none of its captures: the result holds nothing the closure does)
                // (the frame the callee's sources went to, under the call's own)
                if self.bk_on() && self.clo_ret_no_caps.contains(&base) && let Some(n) = outer_len {
                    let k = self.bk.frames.len();
                    if let Some(f) = k.checked_sub(2).and_then(|k| self.bk.frames.get_mut(k)) {
                        f.truncate(n);
                    }
                } else if self.bk_on() && self.bk_any_confined() && raw_callee.1 == t
                    && matches!(strip_paren(func), Expr::Path(None, _))
                    && let [borrowck::Src::Local(local)] = callee_srcs.as_slice()
                    && let Some(n) = outer_len && self.bk.frames.len() >= 2
                    && let Some(output) = self.bk_closure_output(*local)
                {
                    self.bk.closure_call_outputs.insert(c as *const Expr as usize, output);
                    let k = self.bk.frames.len() - 2;
                    for source in self.bk.frames[k].iter_mut().skip(n) {
                        if *source == borrowck::Src::Local(*local) {
                            *source = borrowck::Src::Local(output);
                        }
                    }
                }
                let recv = (v, Ty::Ptr(true, intern(t)));
                // (a closure that gives a capture away, called through a reference to it (`let r = &c; r()`): the call
                // cannot take the closure, rustc's E0507 (#823). No entry serves it: the one that borrows the
                // environment stops where the capture goes)
                if callee_refs && self.gives_capture_away(t) {
                    return err(err_pos(func), "cannot move out of a closure that only implements `FnOnce`, which is behind a reference (E0507)");
                }
                // A concrete Box call requires Fn, but a call through F: FnOnce
                // selects the owning entry even for nested Box layers.
                if !explicit_deref && callee_boxes.last().is_some_and(|&(_, inner)| inner == t)
                    && self.gives_capture_away(t)
                    && !self.gen_ty(func, 0).is_some_and(|ty| self.prog.has_param(ty))
                    && !self.opaque_once_expr(func)
                    && matches!(raw_callee.1, Ty::Box(_))
                {
                    return err(err_pos(func), "expected a closure that implements the `Fn` trait, but this closure only implements `FnOnce` (E0525)");
                }
                let owns_env = owner.is_some() && !callee_refs;
                let once = owner.filter(|_| owns_env).map(|o| (o.flag, callee_boxes.as_slice()));
                let r = self.call_fn_mode(cid, Some(recv), &args, None, expected, SP, once, false, None, None, None);
                if let Some(o) = owner && matches!(&r, Ok((_, rt)) if *rt != Ty::Never) {
                    if owns_env {
                        for (ptr, inner) in callee_boxes.into_iter().rev() {
                            self.free(ptr, inner, None);
                        }
                    } else {
                        self.emit_owned_drop(o);
                    }
                }
                self.rg.shared_clo = None;
                self.rg_took_call(c);
                // (those regions are in the closure's type, so they last while it is used: the closure holds what the
                // arguments passed to such parameters borrow (`g(&a); a = 2; g(&a);` is E0506). A local's closure called
                // by its name: one in a struct's field may have the field's bound as its signature)
                let callee = strip_paren(func);
                if r.is_ok() && self.bk_on() && self.bk.level >= 2 && matches!(callee, Expr::Path(None, p) if p.segs.len() == 1) {
                    if let Some(ps) = self.hr_lost.iter().find(|h| h.0 == base).map(|h| h.1.clone()) {
                        let mut srcs = vec![];
                        for &i in &ps {
                            if let Some(a) = args.get(i) {
                                self.bk_direct_pub(a, &mut srcs);
                            }
                        }
                        // (through a reference to the closure (`r(&a)` with `r = &g`): the closure it points to holds
                        // them too)
                        let through = matches!(callee, Expr::Path(None, p) if ident_of(p).and_then(|n| self.bk_local_of(n)).is_some_and(|l| matches!(self.bk.locals[l as usize].ty, Ty::Ref(..))));
                        if through && !srcs.is_empty() {
                            if let Expr::Path(None, p) = callee {
                                if let Some(l) = ident_of(p).and_then(|n| self.bk_local_of(n)) {
                                    self.bk_ev(borrowck::Ev::HoldThrough(l, srcs.clone()));
                                }
                            }
                        }
                        self.bk_flow_into(callee, &srcs);
                    }
                }
                // (a closure the fn was given as `f: F` with `F: FnOnce(&X) -> R`: its result holds nothing of the
                // arguments of the bound's elided reference parameters, `f(core, context)`; what the others borrow)
                if let Ok((_, rt)) = &r {
                    if self.bk_on() && self.bk_ty(*rt).1 {
                        let (apart, contents) = self.callable_param_independent_inputs(func, args.len());
                        if !apart.is_empty() {
                            let from: Vec<usize> = (0..args.len()).filter(|i| !apart.contains(i)).collect();
                            self.bk_frame_end_call_apart(&args, &from, &apart, &contents);
                            return r;
                        }
                    }
                }
                // (a result that holds references holds what the arguments its body makes it of borrow: `some(&x)`
                // with `let some = |a| Some(a);`, or `let some = Some;`)
                if let Ok((_, rt)) = &r {
                    if self.bk_on() && self.bk_ty(*rt).1 {
                        if let Some(from) = self.clo_ret_from.iter().find(|x| x.0 == base).map(|x| x.1.clone()).filter(|f| !f.is_empty()) {
                            self.bk_frame_end_call_from(&args, &from);
                            return r;
                        }
                    }
                }
                r
            }
            Ty::Ref(_, Ty::Dyn(s)) | Ty::Box(Ty::Dyn(s)) => {
                // (a bound that writes `'static` (`dyn Fn(&'static u8)`): checked from here on)
                if !self.rg.on && self.rg.eligible && self.inline_depth == 0 && s.contains("'static") {
                    self.rg_late_on();
                }
                let once = matches!(t, Ty::Box(_))
                    && crate::ast_summary::parse_fn_bound(crate::types::dyn_autos(s).0).is_some_and(|b| b.0 == "FnOnce");
                // (an `FnMut` object called (`dyn FnMut(i32)`, or `dyn Sink` of `trait Sink: FnMut(i32) {}`): a `&mut`
                // of it, through every reference, as a closure's call: `s: &dyn Sink` is behind a `&` (E0596))
                let object = crate::types::dyn_autos(s).0;
                let mutable = crate::ast_summary::parse_fn_bound(object)
                    .or_else(|| self.dyn_callable_super(object).and_then(|b| crate::ast_summary::parse_fn_bound(&b)))
                    .is_some_and(|b| b.0 == "FnMut");
                if mutable && is_place_expr(func) {
                    let mut ft = self.peek(func);
                    let mut x: &Expr = func;
                    let mut n = 0;
                    while let Some(Ty::Ref(_, i)) = ft {
                        if n > 8 {
                            break;
                        }
                        let sp = crate::parse::Span { start: expr_start(func), at: expr_start(func) };
                        x = self.keep_expr(Expr::Unary("*".into(), Box::new(x.clone()), sp));
                        ft = Some(*i);
                        n += 1;
                    }
                    if matches!(ft, Some(Ty::Dyn(_) | Ty::Box(Ty::Dyn(_)))) {
                        self.bk.no_loan_src = true;
                        self.bk_borrow(x, true, err_pos(func));
                        self.bk.no_loan_src = false;
                    }
                }
                if once && temporary.is_none() && is_place_expr(func) && self.peek(func) == Some(t) {
                    self.bk_acc(func, borrowck::Acc::Move);
                    let moved = self.temp(t);
                    self.copy(moved, v, t);
                    self.mark_moved(func);
                    self.own_temp(moved, t);
                    v = moved;
                }
                let r = self.dyn_fn_call(v, s, &args, SP);
                if once && matches!(&r, Ok((_, rt)) if *rt != Ty::Never) {
                    let data = self.load_pointer_word(v, 0);
                    let table = self.load_fat_metadata(v, 0);
                    let takes_captures = self.b.ins().load(types::I64, mf(), table, CALLABLE_CAPTURE_OWNER_OFFSET);
                    let drop_env = self.b.create_block();
                    let release = self.b.create_block();
                    self.b.ins().brif(takes_captures, release, &[], drop_env, &[]);
                    self.b.switch_to_block(drop_env);
                    self.vtable_drop_call(table, crate::types::dyn_autos(s).0, data);
                    self.b.ins().jump(release, &[]);
                    self.b.switch_to_block(release);
                    self.free(data, Ty::Dyn(s), Some(table));
                    let null = self.b.ins().iconst(PTR, 0);
                    self.b.ins().store(mf(), null, v, 0);
                }
                self.rg_dyn_fn_args(s, &args);
                // (its result holds the loans of the arguments it borrows by the bound's lifetimes, as a generic
                // `F: Fn(&i32) -> &i32`'s: `let r = f(&x);` with `f: &dyn Fn(&i32) -> &i32`)
                if let Ok((_, rt)) = &r {
                    let from = if matches!(rt, Ty::Ref(..)) || self.bk_ty(*rt).1 { crate::ast_summary::fn_bound_ret_from(s) } else { vec![] };
                    self.bk_frame_end_call_from(&args, &from);
                    return r;
                }
                r
            }
            Ty::Fn(f) => {
                if self.user_code && (self.const_fn || self.const_initializer) {
                    let context = if self.const_initializer { "constants" } else { "constant functions" };
                    return Err(self.at(expr_start(func), format!("function pointer calls are not allowed in {context}")));
                }
                if f.is_unsafe && self.user_code && self.unsafe_ok == 0 {
                    return Err(self.at(expr_start(func), "call to unsafe function is unsafe and requires unsafe block (E0133)".into()));
                }
                let r = self.indirect_call(Indirect::Ptr(v, f.foreign_abi, f.variadic), &f.params, f.ret, &args, SP);
                self.rg_fnptr_call(func, t, &args);
                self.rg_took_call(c);
                // (a result that holds references may hold what the arguments of such types borrow, as an elided
                // signature's: `let f: fn(&String) -> &String = id; let g = f(&temp());`, `some(&temp())` of
                // `let some = Some;`. Not a result whose regions the region check knows are all 'static
                // (`f: fn(&i32) -> &'static i32`): the type keeps no region, the pointer's tree does)
                let holds = r.is_ok() && self.bk_on() && self.bk_ty(f.ret).1;
                let static_ret = holds && self.rg_on() && {
                    let prog = self.prog;
                    let n = f.params.iter().try_fold(0usize, |k, &p| Some(k + super::regionck::count(prog, p, 0)?));
                    match (self.rt_expr(func), n) {
                        (Some((_, tr)), Some(n)) => tr.get(n..).is_some_and(|ret| !ret.is_empty() && ret.iter().all(|&r| r == super::regionck::STATIC)),
                        _ => false,
                    }
                };
                if holds && !static_ret {
                    let (independent_inputs, contents) = self.callable_param_independent_inputs(func, args.len());
                    let from: Vec<usize> = f.params.iter().enumerate()
                        .filter_map(|(i, &p)| (self.bk_ty(p).1 && !independent_inputs.contains(&i)).then_some(i)).collect();
                    self.bk_frame_end_call_apart(&args, &from, &independent_inputs, &contents);
                    // (and the reborrows of those arguments' places of a `&mut`, without the region check)
                    for (i, ln) in std::mem::take(&mut self.bk.fnptr_reborrows) {
                        if from.contains(&i) {
                            self.bk.src(borrowck::Src::Loan(ln));
                        }
                    }
                    return r;
                }
                r
            }
            t => err(SP, format!("expected a function, found `{}`", self.prog.tn(t))),
        };
        self.bk_frame_end_call();
        r
    }

    /// Whether the method named `name` (with its overloads) exists and none of them is a trait impl's
    pub(crate) fn no_trait_method(&self, name: &str) -> bool {
        let inh = |i: u32| self.prog.sigs[i as usize].impl_trait.is_none();
        let Some(&i) = self.prog.index.get(name) else { return false };
        inh(i) && self.prog.overloads.get(name).is_none_or(|cs| cs.iter().all(|&c| inh(c)))
    }

    /// An assignment to (a field or element of) a static not declared `mut` (E0594)
    pub(crate) fn immutable_static(&self, left: &Expr) -> Option<String> {
        let (n, whole) = self.immutable_static_place(left)?;
        Some(if whole { format!("cannot assign to immutable static item `{n}` (E0594)") } else { format!("cannot assign to a part of `{n}`, as `{n}` is an immutable static item (E0594)") })
    }

    pub(crate) fn immutable_static_place(&self, left: &Expr) -> Option<(String, bool)> {
        if !self.prog.any_immutable_static {
            return None;
        }
        let mut e = strip_paren(left);
        let mut whole = true;
        while let Expr::Field(b, ..) | Expr::Index(b, ..) = e {
            e = strip_paren(b);
            whole = false;
        }
        let Expr::Path(None, p) = e else { return None };
        // (the hot path: a name that is no static's of the program, as almost every assignment's)
        if !p.segs.last().is_some_and(|s| self.prog.const_index.contains_key(&s.name)) {
            return None;
        }
        // (`N` not shadowed by a local, or `m::N`: by the path's static)
        if ident_of(p).is_some_and(|id| self.lookup(id).is_some()) {
            return None;
        }
        let ci = match self.static_of(e) {
            Some(ci) => ci,
            None => match p.segs.as_slice() {
                [seg] if seg.args.is_empty() => *self.prog.const_index.get(&seg.name)?,
                _ => return None,
            },
        };
        let c = &self.prog.consts[ci as usize];
        if c.stat != Some(false) || crate::parse::extern_static(&c.expr).is_some() {
            return None;
        }
        let name = p.segs.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join("::");
        Some((name, whole))
    }

    /// Why reading static ci needs `unsafe` (E0133): a `static mut`, or an extern block's static (foreign memory)
    pub(crate) fn unsafe_static_read(&self, ci: u32) -> Option<&'static str> {
        let c = &self.prog.consts[ci as usize];
        if c.stat == Some(true) {
            Some("use of mutable static is unsafe and requires unsafe block (E0133)")
        } else if c.stat.is_some() && crate::parse::extern_static(&c.expr).is_some() {
            Some("use of extern static is unsafe and requires unsafe block (E0133)")
        } else {
            None
        }
    }

    /// The path `<Q as B>::m` for `Q::m` or `<Q>::m` with Q a type parameter of the fn's or one of the
    /// trait's associated types (`Self::U` in a default method), where exactly one of Q's bounds is of a std trait that
    /// declares m (`T: Clone` for `T::clone(x)`; `type U: Clone` or `where Self::U: Clone` for `Self::U`). None
    /// otherwise: a user trait's are found as before
    pub(crate) fn bound_path(&self, func: &Expr, cargs: &[Expr]) -> Option<Expr> {
        use crate::parse::Ty as PTy;
        let Expr::Path(q, p) = strip_paren(func) else { return None };
        let sig = &self.prog.sigs[self.root as usize];
        let assoc = |a: &str| -> Option<Vec<String>> { self.prog.assoc_bounds.get(&(sig.trait_of.clone()?, a.to_string())).cloned() };
        let param = |t: &str| -> Option<Vec<String>> { sig.generics.iter().find(|g| g.0 == t).map(|g| g.1.clone()) };
        let plain = |s: &crate::parse::Seg| s.args.is_empty() && s.fn_args.is_none();
        let projected_alias = q.is_none() && !p.global
            && matches!(p.segs.as_slice(), [alias, _] if param(&alias.name).is_none() && self.prog.aliases.contains_key(&alias.name));
        let (qty, m, bounds): (String, &crate::parse::Seg, Vec<String>) = match (q, p.segs.as_slice()) {
            (None, [t, m]) if plain(t) && t.name != "Self" && param(&t.name).is_some() => (t.name.clone(), m, param(&t.name)?),
            (None, [alias, m]) if projected_alias && cargs.len() == 1 => {
                let (_, crate::types::TySyn::Assoc(_, projection)) = self.prog.aliases.get(&alias.name)? else { return None };
                let (member, owner) = crate::ast_types::split_trait_assoc(projection);
                let bounds = self.prog.assoc_bounds_of(owner?, member.trim_start_matches(crate::ast_types::NO_STD_ASSOC))?;
                let path = Path { call_origin: None, global: false, segs: vec![alias.clone()], pos: p.pos };
                let ty = PTy::Path(None, path);
                let environment = TyEnv {
                    self_sid: self.self_sid,
                    self_ty: sig.self_ty,
                    params: sig.generics.iter().enumerate().map(|(i, (name, _))| (name.clone(), Ty::Param(i as u8))).collect(),
                };
                let syntax = crate::ast_types::tysyn(&ty, Some(&crate::types::TySyn::Named("Self".into()))).ok()?;
                let target = self.prog.resolve_env(&syntax, &environment).ok()?;
                if !self.prog.has_param(target) {
                    return None;
                }
                (crate::parse::ty_text(&ty), m, bounds.clone())
            }
            (None, [s, a, m]) if s.name == "Self" && plain(s) && plain(a) => (format!("Self::{}", a.name), m, assoc(&a.name)?),
            // (`F::Sig::m(..)`, F a parameter one of whose bounds, a trait of the program's written with no arguments,
            // declares `Sig`)
            (None, [t, a, m]) if plain(t) && plain(a) && param(&t.name).is_some() => {
                let of = param(&t.name)?;
                let mut hits = of.iter().filter(|b| !b.contains('<')).filter_map(|b| self.prog.assoc_bounds.get(&(b.trim().to_string(), a.name.clone())));
                let bs = hits.next()?.clone();
                if hits.next().is_some() {
                    return None;
                }
                let projection = crate::types::TySyn::Assoc(
                    Box::new(crate::types::TySyn::Named(t.name.clone())), a.name.clone(),
                );
                let mut bounds = bs;
                for (subject, owner, predicates) in self.prog.fn_preds.get(&self.root).into_iter().flatten() {
                    if *subject == projection && owner.is_empty() {
                        for bound in predicates {
                            if !bounds.contains(bound) {
                                bounds.push(bound.clone());
                            }
                        }
                    }
                }
                (format!("{}::{}", t.name, a.name), m, bounds)
            }
            (Some(qt), [m]) => match &**qt {
                PTy::Path(None, qp) => match qp.segs.as_slice() {
                    [t] if plain(t) && t.name != "Self" => (t.name.clone(), m, param(&t.name)?),
                    [s, a] if s.name == "Self" && plain(s) && plain(a) => (format!("Self::{}", a.name), m, assoc(&a.name)?),
                    _ => return None,
                },
                // (`<<C as Arith>::Point>::from(x)` with `type Point: From<Self::Affine>` in Arith: of `From<C::Affine>`,
                // as Self is C there)
                PTy::Path(Some(base), qp) if matches!(m.name.as_str(), "from" | "try_from") => {
                    let (PTy::Path(None, base), [.., tr, a]) = (&**base, qp.segs.as_slice()) else { return None };
                    let [base] = base.segs.as_slice() else { return None };
                    if !plain(base) || !plain(tr) || !plain(a) || param(&base.name).is_none() {
                        return None;
                    }
                    let of = Path { segs: qp.segs[..qp.segs.len() - 1].to_vec(), ..qp.clone() };
                    let own = format!("<{} as {}>", base.name, crate::parse::path_text(&of));
                    let bounds = self.prog.assoc_bounds_of(&tr.name, &a.name)?.iter().map(|bound| {
                        crate::parse::rewrite_tokens(bound, &mut |i, tokens| (tokens[i].text == "Self").then(|| {
                            let of_trait = tokens.get(i + 2).is_some_and(|name| {
                                tokens[i + 1].text == "::" && self.prog.assoc_bounds.contains_key(&(tr.name.clone(), name.text.to_string()))
                            });
                            if of_trait { own.clone() } else { base.name.clone() }
                        })).unwrap_or_else(|| bound.clone())
                    }).collect();
                    (crate::parse::ty_text(qt), m, bounds)
                }
                _ => return None,
            },
            _ => return None,
        };
        // (the bounds whose traits declare m: one, of std's, as `Trait::m(x)` calls know them)
        let std_trait = |m: &str| -> &[&str] {
            match m {
                "clone" | "clone_from" => &["Clone"],
                "default" => &["Default"],
                "eq" | "ne" => &["PartialEq"],
                "partial_cmp" | "lt" | "le" | "gt" | "ge" => &["PartialOrd"],
                "cmp" | "max" | "min" | "clamp" => &["Ord"],
                "from" => &["From"],
                // (`T::try_from(x)` is read elsewhere)
                "try_from" if q.as_deref().is_some_and(|q| matches!(q, PTy::Path(Some(_), _))) => &["TryFrom"],
                "into" => &["Into"],
                "hash" => &["Hash"],
                "to_string" => &["ToString"],
                "to_owned" => &["ToOwned"],
                "as_ref" => &["AsRef"],
                "as_mut" => &["AsMut"],
                "next" => &["Iterator"],
                "into_iter" => &["IntoIterator"],
                _ => &[],
            }
        };
        let declares = |b: &&String| {
            let head = b.split('<').next().unwrap_or(b).trim();
            let tr = head.rsplit("::").next().unwrap_or(head);
            if !self.prog.tdb.user.contains(tr) {
                return std_trait(&m.name).contains(&tr);
            }
            projected_alias && self.prog.traits.get(tr).is_some_and(|ids| ids.iter().any(|&id| {
                let signature = &self.prog.sigs[id as usize];
                !signature.has_self && signature.params == [Ty::Param(1)] && signature.ret == Ty::Param(0)
                    && self.prog.names[id as usize].path_tail() == Some(m.name.as_str())
            }))
        };
        // (and the supertraits of the program's traits among them, `T: UInt` with `trait UInt: From<u8> + From<bool>`
        // (zmij's `Self::SigType::from(0)`): of a trait with no parameters, whose supertraits name none)
        let mut bounds = bounds;
        let mut k = 0;
        while k < bounds.len() && bounds.len() < 64 {
            let bound = bounds[k].trim();
            let head = bound.split('<').next()?.trim();
            if !bound.contains('<') || self.prog.trait_ngen.get(head) == Some(&1)
                && crate::ast_summary::bound_args(bound).is_some_and(|(_, args)| args.is_empty())
            {
                // Bindings such as `Int<OtherSign = Self::SignedInt>` do not supply trait parameters.
                let b = head;
                // (as written where they take arguments (`From < u8 >`, which trait_supers keeps as `From`))
                let head = |s: &str| s.split('<').next().unwrap_or(s).trim().to_string();
                let written: Vec<String> = match self.prog.trait_super_args.get(b) {
                    Some((tps, sups)) if tps.is_empty() => sups.clone(),
                    Some(_) => return None,
                    None => vec![],
                };
                let plain = self.prog.trait_supers.get(b).into_iter().flatten().filter(|s| !written.iter().any(|w| head(w) == head(s))).cloned();
                // Std's Eq, PartialOrd and Ord supply PartialEq::eq.
                let marker = b.rsplit("::").next().unwrap_or(b);
                let equality_super = (m.name == "eq" && matches!(marker, "Eq" | "PartialOrd" | "Ord")
                    && !self.prog.tdb.user.contains(marker)).then(|| "PartialEq".to_owned());
                for sup in written.iter().cloned().chain(plain).chain(equality_super).collect::<Vec<_>>() {
                    // Self in a supertrait's arguments refers to the type bounded by that trait.
                    let sup = if sup.contains("Self") {
                        crate::parse::rewrite_tokens(&sup, &mut |i, tokens| (tokens[i].text == "Self").then(|| qty.clone()))
                            .unwrap_or(sup)
                    } else {
                        sup
                    };
                    if !bounds.contains(&sup) {
                        bounds.push(sup);
                    }
                }
            }
            k += 1;
        }
        let hits: Vec<&String> = bounds.iter().filter(declares).collect();
        let b = match hits.as_slice() {
            [] => return None,
            [one] => *one,
            // (several, `From<u8>` beside `From<bool>`: the one whose argument is the call's, an integer type's for
            // an unsuffixed integer literal, as rustc chooses among the bounds' impls)
            many => {
                let [x] = cargs else { return None };
                let int_lit = matches!(strip_paren(x), Expr::Lit(t, _) if matches!(lit::lit(t), Some(Lit::Int(i)) if i.suffix().is_empty()));
                let xt = self.peek(x);
                let fits = |b: &&&String| {
                    let Some((_, args)) = crate::ast_summary::bound_args(b) else { return false };
                    let [a] = args.as_slice() else { return false };
                    let Ok(t) = self.prog.resolve_env(a, &self.env) else { return false };
                    // (an unsuffixed literal takes a bound written with an integer type, `From<u8>`: not the
                    // bounded type or another parameter, `From<Self>`, which is an integer only in this instance)
                    let opaque = match a {
                        crate::types::TySyn::Named(n) => *n == qty || param(n).is_some(),
                        crate::types::TySyn::Assoc(..) => true,
                        _ => false,
                    };
                    if int_lit { t.is_int() && !opaque } else { xt == Some(t) }
                };
                let mut of = many.iter().filter(fits);
                let b = *of.next()?;
                if of.next().is_some() {
                    return None;
                }
                b
            }
        };
        if projected_alias && !crate::ast_summary::bound_args(b).is_some_and(|(_, types)| {
            matches!(types.as_slice(), [crate::types::TySyn::Prim(ty)] if ty.is_int() || ty.is_float() || matches!(ty, Ty::Bool | Ty::Char))
        }) {
            // A bare alias only supplies the conversion's source when the bound names
            // a scalar directly. Owner-dependent arguments need the declaration's bindings.
            return None;
        }
        let turbofish = if m.args.is_empty() { String::new() } else { format!("::<{}>", m.args.iter().map(|a| match a {
            crate::parse::GArg::Ty(t) => crate::parse::ty_text(t),
            crate::parse::GArg::Lifetime(l) => l.clone(),
            _ => "_".to_string(),
        }).collect::<Vec<_>>().join(", ")) };
        let text = format!("<{qty} as {b}>::{}{turbofish}", m.name);
        let Ok(Expr::Path(nq, mut np)) = crate::parse::parse_expr(&text) else { return None };
        np.pos = p.pos;
        Some(Expr::Path(nq, np))
    }

    fn bound_path_call(&self, func: &Expr, cargs: &[Expr]) -> Option<Expr> {
        let Expr::Path(nq, np) = self.bound_path(func, cargs)? else { return None };
        if let (Some(subject), [trait_path, method], [first, rest @ ..]) = (&nq, np.segs.as_slice(), cargs)
            && trait_path.name == "PartialEq" && trait_path.args.is_empty() && method.name == "eq"
            && method.args.is_empty() && rest.len() == 1 && matches!(self.peek(first), Some(Ty::Ref(..)))
        {
            return Some(self.ufcs_block(subject, trait_path, method, np.pos, first, rest));
        }
        Some(Expr::Call(Box::new(Expr::Path(nq, np)), cargs.to_vec()))
    }

    pub(crate) fn call(&mut self, c: &Expr, expected: Option<Ty>) -> R<V> {
        let _place = if self.prog.body_traits.is_empty() { None } else { self.call_place(super::borrowck::pos(c)) };
        if crate::acg::infer_fallback()
            && let Expr::Call(f, _) = c
        {
            self.fallback_never_use(f)?;
        }
        if let Expr::Call(f, _) = c && let Expr::Path(None, p) = &**f {
            self.local_with_arguments(p)?;
        }
        // (`T::A::f(..)` of a placeholder T: as the qualified `<T as Tr>::A::f(..)`, of the trait Tr of T's bounds that
        // declares A, which the placeholder's path reading does not find (crypto-primes' `T::MontyForm::one(&params)`,
        // "cannot find value (unsupported path)", which left the body unchecked))
        if let Expr::Call(f, args) = c
            && let Some(qualified) = self.placeholder_projection_path(strip_paren(f), args.len())
        {
            let call = self.keep_expr(Expr::Call(Box::new(qualified), args.clone()));
            return self.call(call, expected);
        }
        // Cloning a function item preserves its identity. An immediate call
        // still supplies the inference context for the item's type parameters.
        if let Expr::Call(f, args) = c
            && let Expr::MethodCall(item, method, types, inputs, _) = strip_paren(f)
            && method == "clone" && types.is_empty() && inputs.is_empty()
            && let Expr::Path(..) = strip_paren(item)
            && self.fn_item(strip_paren(item)).is_some_and(|id| self.prog.sigs[id as usize].is_generic())
        {
            let call = self.keep_expr(Expr::Call(Box::new(strip_paren(item).clone()), args.clone()));
            return self.call(call, expected);
        }
        // The prelude implements some slice methods on Vec for dot calls.
        // A type-qualified path does not perform receiver autoderef.
        if self.user_code && let Expr::Call(f, _) = c
            && let Expr::Path(None, path) = strip_paren(f)
            && let [owner, method] = path.segs.as_slice()
            && owner.name == "Vec"
            && matches!(method.name.as_str(), "contains" | "binary_search" | "sort" | "sort_unstable" | "fill_with")
            && self.prog.struct_index.get("Vec").is_some_and(|&id| self.std_struct_name(id) == "Vec")
            && !self.prog.traits.values().flatten().any(|&id| self.prog.names[id as usize].path_tail() == Some(method.name.as_str())
                && self.prog.item_of[id as usize].is_some_and(|i| i < self.prog.prelude_from))
        {
            return err(path.pos, format!("no associated function or constant named `{}` found for struct `Vec` (E0599)", method.name));
        }
        // (`Cow::m(c, ..)` of a `Cow<str>`, `Cow<Path>` or another form the prelude has as a type of its own: that
        // type's method, as `c.m(..)` takes it, not `Cow<[T]>`'s, which the path names (proptest's
        // `Cow::into_owned(source_path.clone())` of a `Cow<Path>`)
        if let Expr::Call(f, args) = c
            && let Some(first) = args.first()
            && let Expr::Path(None, path) = strip_paren(f)
            && let [owner, method] = path.segs.as_slice()
            && owner.name == "Cow" && method.args.is_empty()
            && self.prog.struct_index.get("Cow").is_some_and(|&id| self.std_struct_name(id) == "Cow")
            && let Some(Ty::Struct(form)) = self.peek(first).map(|t| self.strip_refs(t))
            && matches!(self.std_struct_name(form), "__CowStr" | "__CowSized" | "__CowOwned" | "__CowPath" | "__CowOsStr")
            && self.prog.self_method(form, &method.name).is_some()
        {
            let call = self.keep_expr(Expr::MethodCall(Box::new(Expr::Paren(Box::new(first.clone()))), method.name.clone(), vec![],
                args[1..].to_vec(), crate::parse::Span { start: path.pos, at: path.pos }));
            return self.expr(call, expected);
        }
        // (`Box::<dyn Any>::downcast::<T>(payload)`: the object's method, as `payload.downcast::<T>()`)
        if let Expr::Call(f, args) = c
            && let [payload] = args.as_slice()
            && let Some((_, targets)) = crate::ast_closure::boxed_any_downcast(strip_paren(f))
            && !self.prog.struct_index.contains_key("Box")
        {
            let at = borrowck::pos(c);
            let call = self.keep_expr(Expr::MethodCall(Box::new(payload.clone()), "downcast".to_string(), targets.to_vec(), vec![],
                crate::parse::Span { start: at, at }));
            return self.expr(call, expected);
        }
        // A derived Clone has no written fn signature. Infer the omitted owner
        // arguments of W::clone(&w) from the concrete receiver, as for w.clone().
        if let Expr::Call(f, args) = c
            && let [arg] = args.as_slice()
            && let Expr::Path(None, path) = strip_paren(f)
            && let [owner, method] = path.segs.as_slice()
            && method.name == "clone" && method.args.is_empty() && owner.args.is_empty()
            && let Some(&base) = self.prog.struct_index.get(&owner.name)
            // Arc::clone(&p) also keeps p's concrete pointee before any
            // later coercion of the cloned owner to Arc<dyn Trait>.
            && (self.prog.is_prelude_rc(base)
                || self.prog.derived.get(&base).is_some_and(|ds| ds.iter().any(|d| d == "Clone"))
                    && self.prog.std_method(base, "clone").is_none())
            && let Some(Ty::Ref(_, Ty::Struct(sid))) = self.peek(arg)
            && self.prog.base_of(*sid) == base
        {
            let call = self.keep_expr(mcall(Expr::Paren(Box::new(arg.clone())), "clone", vec![]));
            return self.expr(call, expected);
        }
        // (`Self::Item::Format1(value)` in `impl Iterator for S { type Item = Sub<'a>; .. }` (ttf-parser's stat.rs): the
        // variant of the instance's associated type, `Sub::Format1(value)`)
        if let Expr::Call(f, args) = c
            && let Expr::Path(None, p) = strip_paren(f)
            && let Some(np) = self.assoc_variant_path(p)
        {
            let ne: &Expr = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, np)), args.clone()));
            return self.expr(ne, expected);
        }
        // (`mem::transmute::<T, U>(x)`: T and U are independent, so its result holds no region of x's (rustc takes
        // `transmute::<&[u8], &'a [u8]>(&local[..])` stored in a `&'a` parameter's place, bytes' Take::chunks_vectored)
        if self.bk_on() && matches!(c, Expr::Call(f, a) if a.len() == 1
            // (by the written name first: fn_item on every call of one argument is a cost the check KPI sees)
            && matches!(&**f, Expr::Path(None, p) if p.segs.last().is_some_and(|s| s.name.ends_with("transmute")))
            && self.fn_item(f).is_some_and(|id| self.prog.names[id as usize] == "__core_transmute")) {
            let mark = self.bk.frames.last().map(|f| f.len());
            let r = self.call_bound(c, expected);
            if let (Some(m), Some(f)) = (mark, self.bk.frames.last_mut()) {
                f.truncate(m);
            }
            return r;
        }
        self.bk.last_call = None;
        let result = self.call_bound(c, expected);
        if let Ok((_, ty)) = result { self.bk_record_call_fields(c, ty); }
        result
    }

    fn call_bound(&mut self, c: &Expr, expected: Option<Ty>) -> R<V> {
        let moved_self = if self.bk_on() { self.ufcs_moved_self(c) } else { None };
        let r = if !self.distinguish_bound_receivers {
            self.call_in(c, expected)
        } else {
            let saved = std::mem::replace(&mut self.bound_call, c as *const Expr as usize);
            let r = self.call_in(c, expected);
            self.bound_call = saved;
            r
        };
        if let (Ok(_), Some(first)) = (&r, moved_self) {
            self.bk_acc(first, borrowck::Acc::Move);
        }
        r
    }

    /// A call by a type's path, `S::f(..)` / `G::<u8>::f(..)` / `<&u8>::f(..)` / `<(u8, u8)>::f(..)`, of a function
    /// no impl for the type has but a blanket impl's trait does (`impl<T> Tr for T`, a default body): the call
    /// `<S as Tr>::f(..)`, when exactly one such trait of the scope has an `f` of that many parameters and the type
    /// implements it. A generic type's path without arguments (`Vec::f(&v)`) takes the type from the first argument,
    /// with the references the declaration's first parameter has, when it is an instance of the type: `Tr::f(&v)`.
    /// Only on the way to an error (no callee), so other calls pay nothing
    #[cold]
    #[inline(never)]
    pub(crate) fn blanket_assoc_call(&self, func: &Expr, cargs: &[Expr]) -> Option<Expr> {
        let (qualifier, member, p) = match func {
            Expr::Path(Some(q), p) if p.segs.len() == 1 => ((**q).clone(), &p.segs[0], p),
            // (of a module's type, `m::S::f(..)`: as `S::f(..)`)
            Expr::Path(None, p) if p.segs.len() > 2 && !p.global => {
                self.prog.strip_mods_p(&PPath::of(p)).filter(|short| short.segs.len() == 2)?;
                let short = Path { call_origin: p.call_origin, global: false, segs: p.segs[p.segs.len() - 2..].to_vec(), pos: p.pos };
                return self.blanket_assoc_call(&Expr::Path(None, short), cargs);
            }
            Expr::Path(None, p) if !p.global && p.segs.len() == 2 => {
                (crate::parse::Ty::Path(None, Path { call_origin: None, global: false, segs: vec![p.segs[0].clone()], pos: p.pos }), &p.segs[1], p)
            }
            _ => return None,
        };
        let concrete = |t: Ty| !self.prog.holds_placeholder(t, 0) && !self.prog.has_param(t);
        let (named, generic_owner) = match func {
            Expr::Path(Some(_), _) => (self.parse_ty(&qualifier).ok().filter(|&t| concrete(t))?, false),
            _ => match self.path_self_ty(p) {
                Some(t) if concrete(t) => (t, false),
                // (`Vec::f(..)`: an instance of Vec, from the first argument)
                _ if p.segs[0].args.is_empty() && self.lookup(&p.segs[0].name).is_none() => {
                    let owner = Path { call_origin: None, global: false, segs: vec![p.segs[0].clone()], pos: p.pos };
                    (Ty::Struct(self.prog.struct_by_p(&PPath::of(&owner), self.self_sid)?), true)
                }
                _ => return None,
            },
        };
        let first = generic_owner.then(|| cargs.first().and_then(|a| self.peek(a))).flatten();
        let scope = self.traits_in_scope();
        let mut candidates = self.prog.blanket_bounds.keys().filter_map(|trait_name| {
            if self.prog.trait_ngen.get(trait_name) != Some(&1) || scope.is_some_and(|scope| !Self::scope_shows(scope, trait_name)) {
                return None;
            }
            let decl = self.prog.traits.get(trait_name)?.iter().copied().find(|&id| {
                self.prog.sigs[id as usize].params.len() == cargs.len() && self.prog.names[id as usize].path_tail() == Some(member.name.as_str())
            })?;
            let t = if generic_owner {
                // (the first parameter's references, then Self)
                let (mut want, mut got) = (*self.prog.sigs[decl as usize].params.first()?, first?);
                let by_ref = matches!(want, Ty::Ref(..));
                while let Ty::Ref(m, inner) = want {
                    let Ty::Ref(n, g) = got else { return None };
                    if m && !n {
                        return None;
                    }
                    want = *inner;
                    got = *g;
                }
                // (a reference argument derefs to the parameter's: `Vec::f(&&v)` for `&self`)
                while by_ref && let Ty::Ref(_, g) = got {
                    got = *g;
                }
                let (Ty::Param(0), Ty::Struct(sid), Ty::Struct(owner)) = (want, got, named) else { return None };
                if self.prog.base_of(sid) != self.prog.base_of(owner) || !concrete(got) {
                    return None;
                }
                got
            } else {
                named
            };
            self.prog.implements(t, trait_name).then_some(trait_name)
        });
        let (Some(trait_name), None) = (candidates.next(), candidates.next()) else { return None };
        let qualifier_seg = crate::parse::Seg { name: trait_name.clone(), args: Vec::new(), fn_args: None, text: trait_name.clone() };
        let path = Path { call_origin: p.call_origin, global: false, segs: vec![qualifier_seg, member.clone()], pos: p.pos };
        let callee = if generic_owner { Expr::Path(None, path) } else { Expr::Path(Some(Box::new(qualifier)), path) };
        Some(Expr::Call(Box::new(callee), cargs.to_vec()))
    }

    /// The argument x of `u32::try_into(x)`, `TryInto::try_into(x)` or `std::convert::TryInto::try_into(x)`: std's
    /// TryInto's method of an integer x, with no target written (`TryInto::<i64>::try_into` is lowered as written) and
    /// the owner, where it is an integer type, x's type. None for a program's `try_into` of that path or trait, or of
    /// its own impl of TryInto for x's type
    pub(crate) fn path_try_into_arg<'e>(&self, c: &'e Expr) -> Option<&'e Expr> {
        let Expr::Call(func, args) = strip_paren(c) else { return None };
        let (Expr::Path(None, p), [x]) = (&**func, args.as_slice()) else { return None };
        if p.global || !p.segs.iter().all(|s| s.args.is_empty()) || self.prog.tdb.user.contains("TryInto") {
            return None;
        }
        let [prefix @ .., owner, m] = p.segs.as_slice() else { return None };
        // (`TryFrom::try_from(x)` into an integer too, std's other half of the pair: png's `let len: usize =
        // TryFrom::try_from(header.len)?`)
        if owner.name == "TryFrom" && m.name == "try_from" {
            let std = crate::program::std_convert_prefix(prefix)
                && (!prefix.is_empty() || self.edition() >= 2021 || self.prog.use_names.contains("TryFrom"));
            let target = match self.peek(c) {
                Some(Ty::Struct(result)) if self.std_struct_name(result) == "Result" => self.prog.structs[result as usize].args.first().copied(),
                _ => None,
            };
            return (std && !self.prog.tdb.user.contains("TryFrom") && self.peek(x).is_some_and(|t| t.is_int()) && target.is_none_or(|t| t.is_int()))
                .then_some(x);
        }
        if m.name != "try_into" || self.callee(func).is_some_and(|(id, _)| self.prog.is_user_fn(id)) {
            return None;
        }
        let source = match Ty::from_suffix(&owner.name) {
            Some(t) if prefix.is_empty() && t.is_int() && self.path_try_into_lit(t, x) => t,
            _ => self.peek(x).filter(|t| t.is_int())?,
        };
        let by_trait = owner.name == "TryInto"
            && match prefix {
                [] => self.edition() >= 2021 || self.prog.use_names.contains("TryInto"),
                [root, module] => matches!(root.name.as_str(), "core" | "std") && module.name == "convert",
                _ => false,
            };
        let by_type = prefix.is_empty() && Ty::from_suffix(&owner.name) == Some(source) && self.lookup(&owner.name).is_none()
            && (self.edition() >= 2021 || self.prog.use_names.contains("TryInto"));
        // (not with the program's own `impl TryInto<W> for u16`, which is called as written)
        let own = || self.trait_candidate_where(&format!("{}::try_into", self.prog.tn(source)), "TryInto", |i| self.prog.is_user_fn(i)).is_some();
        ((by_trait || by_type) && !own()).then_some(x)
    }

    /// `u32::try_into(5)`'s argument, an unsuffixed integer literal of the written integer type t (one in t's range;
    /// rustc's overflowing_literals denies the others)
    fn path_try_into_lit(&self, t: Ty, x: &Expr) -> bool {
        let value = |e: &Expr| match strip_paren(e) {
            Expr::Lit(l, _) => match super::lit::lit(l) {
                Some(Lit::Int(i)) => i.value().filter(|&v| v <= i128::MAX as u128).map(|v| v as i128),
                _ => None,
            },
            _ => None,
        };
        let v = match strip_paren(x) {
            Expr::Unary(op, y, _) if op == "-" => value(y).map(|v| -v),
            y => value(y),
        };
        is_unsuffixed_int_lit(x) && v.is_some_and(|v| {
            let lo = crate::program::prim_assoc_const(t, "MIN").unwrap_or(0);
            let hi = crate::program::prim_assoc_const(t, "MAX").unwrap_or(0);
            (t == Ty::U128 && v >= 0) || (lo <= v && v <= hi)
        })
    }

    pub(super) fn inherent_try_from(&self, target: Ty) -> bool {
        let Ty::Struct(sid) = target else { return false };
        let Some(id) = self.prog.method(sid, "try_from") else { return false };
        let own = |id: u32| {
            let sig = &self.prog.sigs[id as usize];
            sig.impl_trait.is_none() && sig.trait_of.is_none() && sig.self_ty.is_some_and(|ty| {
                self.prog.match_ty_exact(ty, target, &mut vec![None; sig.generics.len()])
            })
        };
        own(id) || self.prog.overloads.get(&self.prog.names[id as usize]).is_some_and(|g| g.iter().any(|&id| own(id)))
    }

    /// `S::try_from(x)` / `<S>::try_from(x)` where the program converts x's type into S (`impl From<X> for S`, or
    /// `impl Into<S> for X`): std's blanket `impl<T, U: Into<T>> TryFrom<U> for T`, `Ok(x.into())`, never an error.
    /// Also beside S's own TryFrom of another type, which the path names otherwise (der's derived Choice:
    /// `<Ia5StringRef>::try_from(&ia5)` with `impl TryFrom<AnyRef<'a>> for Ia5StringRef<'a>` and `impl From<&'a
    /// Ia5String> for Ia5StringRef<'a>`, "mismatched types: expected `AnyRef`")
    fn try_from_by_from(&mut self, target: Ty, x: &Expr, explicit: bool) -> Option<R<V>> {
        if !matches!(target, Ty::Struct(_)) || ["From", "Into", "TryFrom", "TryInto"].iter().any(|t| self.prog.user_traits.contains(*t)) {
            return None;
        }
        let source = self.peek(x)?;
        if source == target || [source, target].iter().any(|&t| self.prog.has_param(t) || self.prog.names_placeholder(t, 0)) || !self.prog.program_converts(source, target) {
            return None;
        }
        // S::try_from and <S>::try_from name an inherent function
        // before the blanket TryFrom impl. A trait path bypasses it.
        if !explicit && self.inherent_try_from(target) {
            return None;
        }
        if explicit && self.user_conversion(target, source, "try_from", "TryFrom").is_some() {
            return None;
        }
        let result = self.result_of(target, "Infallible")?;
        let into = mcall(x.clone(), "into", vec![]);
        let ok = self.keep_expr(Expr::Call(Box::new(path_expr("Ok")), vec![into]));
        Some(self.expr(ok, Some(result)))
    }

    /// `T::A::f` of a type parameter T whose instance is a placeholder, A an associated type that one trait of its
    /// bounds declares (its supertraits too, Program::assoc_bounds_of) and that trait written with no arguments: the
    /// path `<<T as Tr>::A>::f`, as the parser reads `<T as Tr>::A::f`. Only where f is a fn of n parameters that a
    /// trait of the program's declares, one of A's bounds or their supertraits: std's `T::A::default(1)` (`type A:
    /// Default`) is default_with_arguments' E0061, and a call with another number of arguments is not read either
    fn placeholder_projection_path(&self, f: &Expr, n: usize) -> Option<Expr> {
        let Expr::Path(None, path) = f else { return None };
        let [owner, assoc, member] = path.segs.as_slice() else { return None };
        if path.global || !owner.args.is_empty() || !assoc.args.is_empty() || owner.fn_args.is_some() || assoc.fn_args.is_some() {
            return None;
        }
        let &(_, Ty::Struct(sid)) = self.env.params.iter().find(|(name, _)| *name == owner.name)? else { return None };
        if !self.prog.is_placeholder(sid) || self.lookup(&owner.name).is_some() {
            return None;
        }
        let bounds = self.prog.structs[sid as usize].placeholder.as_ref()?;
        // (each bound that declares A, a bound written with arguments too: two of them make `T::A` ambiguous, rustc's
        // E0221, which this does not read as either)
        let head = |b: &str| -> String {
            let b = b.split('<').next().unwrap_or(b).trim();
            b.path_tail().unwrap_or(b).to_string()
        };
        let mut declaring = bounds.iter().map(|b| b.trim()).filter(|b| !b.starts_with(['?', '\'']) && !b.starts_with("for"))
            .filter(|b| self.prog.assoc_bounds_of(&head(b), &assoc.name).is_some());
        let tr = declaring.next()?;
        if declaring.next().is_some() || tr.contains('<') {
            return None;
        }
        let tail = |b: &str| -> String {
            let b = b.split('<').next().unwrap_or(b).trim();
            b.path_tail().unwrap_or(b).to_string()
        };
        let mut todo: Vec<String> = self.prog.assoc_bounds_of(tr.path_tail().unwrap_or(tr), &assoc.name)?.iter().map(|b| tail(b)).collect();
        let mut seen: Vec<String> = vec![];
        let mut declared = false;
        while let Some(b) = todo.pop() {
            if seen.contains(&b) {
                continue;
            }
            declared |= self.prog.user_traits.contains(&b) && self.prog.traits.get(&b).is_some_and(|ds| ds.iter()
                .any(|&d| self.prog.names[d as usize].path_tail() == Some(member.name.as_str()) && self.prog.sigs[d as usize].params.len() == n));
            todo.extend(self.prog.trait_supers.get(&b).into_iter().flatten().map(|s| tail(s)));
            seen.push(b);
        }
        if !declared {
            return None;
        }
        let seg = |name: &str| crate::parse::Seg { name: name.to_string(), args: vec![], fn_args: None, text: name.to_string() };
        let mut segs: Vec<crate::parse::Seg> = tr.split("::").map(seg).collect();
        segs.push(assoc.clone());
        let at = |segs: Vec<crate::parse::Seg>| Path { call_origin: None, global: false, segs, pos: path.pos };
        let param = crate::parse::Ty::Path(None, at(vec![owner.clone()]));
        let projection = crate::parse::Ty::Path(Some(Box::new(param)), at(segs));
        Some(Expr::Path(Some(Box::new(projection)), at(vec![member.clone()])))
    }

    /// The `&mut` place `Tr::m(v, ..)` passes for a `self` the trait's declaration takes by value (`Tr::h(v)` of an
    /// `impl Tr for &mut u8`, `IntoIterator::into_iter(v)`): its type is the unknown `Self`, no coercion site, so v is
    /// moved, not reborrowed as the receiver of `v.h()` is (E0382 when it is used after). Whatever the call is lowered
    /// as (a method call, a path of the impl's fn)
    fn ufcs_moved_self<'e>(&self, c: &'e Expr) -> Option<&'e Expr> {
        let Expr::Call(func, cargs) = c else { return None };
        let Expr::Path(None, p) = &**func else { return None };
        let [tr, m] = p.segs.as_slice() else { return None };
        let first = cargs.first()?;
        if !tr.args.is_empty() || !matches!(strip_paren(first), Expr::Path(..) | Expr::Field(..)) || !self.prog.traits.contains_key(&tr.name) && tr.name != "IntoIterator" {
            return None;
        }
        (matches!(self.peek(first), Some(Ty::Ref(true, _))) && self.trait_self_by_value(&tr.name, &m.name)).then_some(first)
    }

    /// An immediate call of one of two tuple variants with the same layout.
    #[cold]
    fn conditional_variant_call(&mut self, function: &Expr, args: &[Expr], expected: Option<Ty>) -> Option<R<V>> {
        let Ty::Struct(sid) = expected? else { return None };
        // (the tag is stored at 0 below: not an Option whose None is in its payload)
        let sd = &self.prog.structs[sid as usize];
        if self.prog.has_param(Ty::Struct(sid)) || sd.nullable_fn_pointer || sd.niche.is_some() {
            return None;
        }
        let Expr::If(condition, first, Some(second)) = function else { return None };
        let Expr::Block(None, false, second) = &**second else { return None };
        let [Stmt::Expr(left, false)] = first.stmts.as_slice() else { return None };
        let [Stmt::Expr(right, false)] = second.stmts.as_slice() else { return None };
        let constructor = |expr: &Expr| {
            let Expr::Path(None, path) = strip_paren(expr) else { return None };
            if path.segs.iter().any(|segment| !segment.args.is_empty())
                || ident_of(path).is_some_and(|name| self.lookup(name).is_some())
            {
                return None;
            }
            let (owner, variant) = self.prog.variant_by_p(&PPath::of(path), self.self_sid)?;
            if owner != sid && owner != self.prog.base_of(sid) {
                return None;
            }
            let def = self.prog.structs[sid as usize].variants.get(variant)?;
            (def.kind == crate::types::VariantKind::Tuple && def.fields.len() == args.len())
                .then_some((variant, def))
        };
        let (left, left_def) = constructor(left)?;
        let (right, right_def) = constructor(right)?;
        if !left_def.fields.iter().zip(&right_def.fields).all(|(a, b)| a.1 == b.1 && a.2 == b.2) {
            return None;
        }
        let (left_discr, right_discr) = (left_def.discr, right_def.discr);
        let tag = self.prog.structs[sid as usize].tag;

        // Finish selecting the constructor before evaluating the arguments in the enclosing
        // expression. A temporary borrowed by an argument must live through the outer statement.
        let selected = |source: &Block, value: bool| Block {
            stmts: vec![Stmt::Expr(Expr::Lit(value.to_string(), SP), false)],
            spos: source.spos.clone(),
        };
        let selector = self.keep_expr(Expr::If(
            condition.clone(),
            selected(first, true),
            Some(Box::new(Expr::Block(None, false, selected(second, false)))),
        ));
        Some((|| {
            let destination = self.dst_hint.take();
            let condition = self.expr(selector, Some(Ty::Bool));
            self.dst_hint = destination;
            let (Some(condition), _) = condition? else { return Ok((None, Ty::Never)) };
            let args: Vec<_> = args.iter().enumerate().collect();
            if left == right {
                return self.variant_value(sid, left, &args, expected);
            }
            let result = self.adt_value(sid, Some(left), &args, expected, SP, None, None)?;
            if let (Some(value), ty) = result {
                self.rg_variants(ty, &[left, right], &args);
                let first = self.int_const(tag, left_discr);
                let second = self.int_const(tag, right_discr);
                let selected = self.b.ins().select(condition, first, second);
                self.b.ins().store(mf(), selected, value, 0);
            }
            Ok(result)
        })())
    }

    fn call_in(&mut self, c: &Expr, expected: Option<Ty>) -> R<V> {
        if let Expr::Call(function, args) = c
            && let Expr::Path(Some(owner), path) = strip_paren(function)
            && let [root, module, conversion, method] = path.segs.as_slice()
            && matches!(root.name.as_str(), "core" | "std") && root.args.is_empty()
            && module.name == "convert" && module.args.is_empty()
            && matches!((conversion.name.as_str(), method.name.as_str()), ("From", "from") | ("TryFrom", "try_from"))
            && !self.prog.user_traits.contains(&conversion.name)
        {
            let mut path = path.clone();
            path.global = false;
            path.segs.drain(..2);
            let call = Expr::Call(Box::new(Expr::Path(Some(owner.clone()), path)), args.clone());
            let call = self.keep_expr(call);
            return self.expr(call, expected);
        }
        if let Expr::Call(function, args) = c
            && let function @ Expr::If(..) = strip_paren(function)
            && let Some(result) = self.conditional_variant_call(function, args, expected)
        {
            return result;
        }
        if let Expr::Call(function, args) = c
            && let Expr::Path(None, path) = &**function
            && let Some((input, output)) = self.prog.signedness_cast_path(path)
        {
            let [arg] = args.as_slice() else { return err(path.pos, "integer cast takes one argument"); };
            let (value, ty) = self.expr(arg, Some(input))?;
            self.same(path.pos, ty, input)?;
            return Ok((value, if ty == Ty::Never { ty } else { output }));
        }
        if let Expr::Call(function, args) = c
            && let Expr::Path(None, path) = strip_paren(function)
            && let Some((ty, method, op)) = self.prog.unchecked_integer_path(path)
        {
            if !method.args.is_empty() {
                return err(path.pos, format!("associated function takes 0 generic arguments but {} generic arguments were supplied (E0107)", method.args.len()));
            }
            let [left, right] = args.as_slice() else {
                return err(path.pos, format!("this function takes 2 arguments but {} arguments were supplied (E0061)", args.len()));
            };
            self.check_unsafe_op(&method.name, path.pos)?;
            let (value, left_ty) = self.expr(left, Some(ty))?;
            let Some(value) = value else { return Ok((None, Ty::Never)) };
            self.same(path.pos, left_ty, ty)?;
            return self.unchecked_integer_rhs(value, right, ty, op, path.pos);
        }
        if let Expr::Call(function, args) = c
            && let (Expr::Path(Some(ty), path), [arg]) = (&**function, args.as_slice())
            && let crate::parse::Ty::Slice(item) = &**ty
            && let [method] = path.segs.as_slice()
            && method.name == "into_vec" && method.args.is_empty()
        {
            if let Some(&id) = self.prog.index.get("__exr_box_slice_into_vec") {
                let element = if !matches!(&**item, crate::parse::Ty::Infer) {
                    Some(self.parse_ty(item)?)
                } else {
                    match self.peek(arg) {
                        Some(Ty::Box(Ty::Slice(t) | Ty::Array(t, _))) => Some(**t),
                        _ => None,
                    }
                };
                if let Some(element) = element {
                    let slice = Ty::Box(intern(Ty::Slice(intern(element))));
                    let (value, ty) = self.expr(arg, Some(slice))?;
                    let Some(value) = value else { return Ok((None, Ty::Never)) };
                    return self.call_fn(id, Some((value, ty)), &[], None, expected, path.pos);
                }
                let call = self.keep_expr(Expr::Call(Box::new(path_expr("__exr_box_slice_into_vec")), vec![arg.clone()]));
                return self.expr(call, expected);
            }
        }
        // (`<[T; N]>::try_from(v)` of a Vec: `v.try_into()` into that array, its Result inference's; also `<&[T;
        // N]>::try_from(&s[..N])` of a slice (chrono's parse_rfc3339), and `<&mut [T; N]>::try_from(&mut s[..N])`
        // (blake3's `*<&mut [u8; 4]>::try_from(&mut out[i..][..4]).unwrap() = w.to_le_bytes()`))
        if let Expr::Call(f, args) = c {
            if let (Expr::Path(Some(q), p), [x]) = (&**f, &args[..]) {
                let array = |t: &crate::parse::Ty| matches!(t, crate::parse::Ty::Array(..));
                if (array(q) || matches!(&**q, crate::parse::Ty::Ref(_, _, a) if array(a))) && p.segs.len() == 1 && p.segs[0].name == "try_from" {
                    // (else the Result of the written array, `<&[u16; 2]>::try_from(s)` into a `Result<_, _>`)
                    let written = self.parse_ty(q).ok().filter(|&t| !has_hole(self.prog, t));
                    let rt = expected.filter(|&t| !has_hole(self.prog, t))
                        .or_else(|| self.lets.get(&(c as *const Expr as usize)).copied())
                        .or_else(|| written.and_then(|t| self.result_of(t, "TryFromSliceError")));
                    // (the argument itself, which inference recorded (a `vec![..]`'s elements))
                    if let (Some(Ty::Struct(rs)), Some(Ty::Struct(vs))) = (rt, self.peek(x)) {
                        if let (Some(&Ty::Array(_, n)), true) = (self.prog.structs[rs as usize].args.first(), self.vec_fields(vs).is_some()) {
                            return self.vec_try_into_array(x, rs, n, false);
                        }
                    }
                    let ne: &Expr = self.keep_expr(mcall(x.clone(), "try_into", vec![]));
                    if let Some(t) = rt {
                        self.lets.insert(ne as *const Expr as usize, t);
                    }
                    // (an empty array's elements are the written array's, `<&[T; 1]>::try_from([].as_slice())`
                    // (hybrid-array's way to make a TryFromSliceError): its `[T; 0]`, in the copy lowered)
                    if let Expr::MethodCall(receiver, ..) = ne {
                        let mut source = strip_paren(receiver);
                        while let Expr::MethodCall(r, m, g, a, _) = source
                            && matches!(m.as_str(), "as_slice" | "as_ref") && g.is_empty() && a.is_empty()
                        {
                            source = strip_paren(r);
                        }
                        if let Expr::Ref(_, r) = source {
                            source = strip_paren(r);
                        }
                        if let Expr::Array(elems) = source
                            && elems.is_empty()
                            && let Some(el) = written.and_then(|t| match t {
                                Ty::Array(el, _) => Some(*el),
                                Ty::Ref(_, Ty::Array(el, _)) => Some(**el),
                                _ => None,
                            })
                        {
                            self.lets.insert(source as *const Expr as usize, Ty::Array(intern(el), 0));
                        }
                    }
                    return self.expr(ne, rt);
                }
            }
            // (and through an alias of an array, `SignatureBytes::try_from(bytes)` with `type SignatureBytes = [u8;
            // Signature::BYTE_SIZE]` (ed25519) of a slice: its fallible conversion, whose error is TryFromSliceError)
            if let (Expr::Path(None, p), [x]) = (&**f, &args[..])
                && let [owner, method] = p.segs.as_slice()
                && method.name == "try_from" && method.args.is_empty() && owner.args.is_empty()
                && self.prog.aliases.get(&owner.name).is_some_and(|(params, _)| params.is_empty())
                && !self.prog.tdb.user.contains("TryFrom")
                && let Ok(array @ Ty::Array(element, _)) = self.parse_ty(&crate::parse::Ty::Path(None, Path { segs: vec![owner.clone()], ..p.clone() }))
                && matches!(self.peek(x).map(|t| self.strip_refs(t)), Some(Ty::Slice(e)) if *e == *element)
                && let Some(result) = self.result_of(array, "TryFromSliceError")
            {
                let ne: &Expr = self.keep_expr(mcall(x.clone(), "try_into", vec![]));
                self.lets.insert(ne as *const Expr as usize, result);
                return self.expr(ne, Some(result));
            }
        }
        // (`<S as Tr>::m(..)`: Tr's impl among the overloads of `S::m`, as a call that named its trait; any other call
        // names none, also inside the arguments of one that did)
        let forced = match c {
            Expr::Call(func, _) => match &**func {
                Expr::Path(Some(_), p) if p.segs.len() >= 2 => Some((p.segs[p.segs.len() - 1].name.clone(), p.segs[p.segs.len() - 2].name.clone())),
                _ => None,
            },
            _ => None,
        };
        let prev = std::mem::replace(&mut self.explicit_trait, forced);
        // (a call that may reach a `#[track_caller]` fn: where it is, for the callee's panics (call_fn_inner))
        let n = self.caller_locs.len();
        if let (Expr::Call(func, _), false) = (c, self.prog.track_caller.is_empty()) {
            if let Expr::Path(_, p) = &**func {
                if let Some(s) = p.segs.last() {
                    let at = if self.caller_in.is_some() { super::CallAt::CallerIn } else { super::CallAt::Pos(p.pos) };
                    self.caller_locs.push((s.name.clone(), at, true));
                }
            }
        }
        let took0 = self.rg.last_took.take();
        let kept0 = self.keep.len();
        let r = self.call_inner(c, expected);
        self.caller_locs.truncate(n);
        self.explicit_trait = prev;
        // (lowered as another call or a method call (`X::m(x)` as `(x).m()`): its tree is this one's)
        self.rg_alias_lowered(c, took0, kept0, r.as_ref().ok().map(|v| v.1));
        r
    }

    /// `<dyn Sub>::m(x, ..)` of a method of one of Sub's supertraits, with a `&self` / `&mut self` receiver: x coerced to
    /// the object, and the method called through its vtable as `x.m(..)` of it is. That picks the supertrait a call
    /// means where Sub has its trait twice (`<dyn CompareToInts>::same_as(c, 22_i64)` with `trait CompareToInts:
    /// CompareTo<i64> + CompareTo<u64>`)
    #[cold]
    #[inline(never)]
    fn dyn_path_super_call(&mut self, func: &Expr, args: &[Expr], expected: Option<Ty>) -> R<Option<V>> {
        let (Expr::Path(Some(q), path), [receiver, arguments @ ..]) = (strip_paren(func), args) else { return Ok(None) };
        let [method] = path.segs.as_slice() else { return Ok(None) };
        if !method.args.is_empty() {
            return Ok(None);
        }
        let Ok(object @ Ty::Dyn(name)) = self.parse_ty(q) else { return Ok(None) };
        let (principal, _) = self.dyn_trait_args(name);
        if !self.prog.user_traits.contains(principal.as_str()) {
            return Ok(None);
        }
        let Some(id) = self.prog.dyn_methods(&principal).into_iter().find(|&id| {
            let sig = &self.prog.sigs[id as usize];
            self.prog.names[id as usize].path_tail() == Some(method.name.as_str())
                && sig.has_self
                && matches!(sig.params.first(), Some(Ty::Ref(_, Ty::Param(0))))
                && sig.trait_of.as_deref().is_some_and(|t| t.rsplit("::").next() != Some(principal.as_str()))
        }) else { return Ok(None) };
        let Some(&Ty::Ref(mutable, _)) = self.prog.sigs[id as usize].params.first() else { return Ok(None) };
        // (an unsafe method's call outside an unsafe block or fn: E0133, as the trait's own path call is)
        self.check_unsafe_path_call(id, path)?;
        let want = Ty::Ref(mutable, intern(object));
        let recv_mark = (self.bk.frames.len(), self.bk.frames.last().map_or(0, |frame| frame.len()));
        let (value, ty) = self.expr(receiver, Some(want))?;
        let Some(mut value) = value else { return Ok(Some((None, Ty::Never))) };
        let span = crate::parse::Span { start: path.pos, at: path.pos };
        match ty {
            // (the object itself, or one the receiver's coercion made of a subtrait's: not an object of another
            // trait, whose table has other methods in d's slot (`<dyn Sub>::m(x)` of an `x: &dyn Other`, E0308))
            Ty::Ref(m, Ty::Dyn(d)) if *d == name && (m == mutable || !mutable) => {}
            Ty::Ref(_, Ty::Dyn(_)) => {
                return err(expr_start(receiver), format!("mismatched types: expected `{}`, found `{}` (E0308)", self.prog.tn(want), self.prog.tn(ty)));
            }
            Ty::Ref(m, inner) if m == mutable || !mutable => value = self.to_dyn(value, *inner, name, span.at)?,
            _ => return Ok(None),
        }
        let call = self.keep_expr(Expr::MethodCall(Box::new(receiver.clone()), method.name.clone(), vec![], arguments.to_vec(), span));
        self.dyn_method_call_on(value, name, call, Some(want), None, expected, Some(recv_mark)).map(Some)
    }

    fn dyn_bound_path_call(&mut self, func: &Expr, args: &[Expr], expected: Option<Ty>) -> R<Option<V>> {
        let (Expr::Path(None, path), [receiver, arguments @ ..]) = (func, args) else { return Ok(None) };
        let [owner, method] = path.segs.as_slice() else { return Ok(None) };
        if path.global || !owner.args.is_empty() || !method.args.is_empty() {
            return Ok(None);
        }
        let Some((_, object @ Ty::Dyn(name))) = self.env.params.iter().find(|(parameter, _)| *parameter == owner.name) else {
            return Ok(None);
        };
        let object = *object;
        let name = *name;
        // V::visit(&mut *self, ...) in an impl for &mut V reborrows
        // the inner object. Use its data and vtable instead of taking the
        // address of the fat pointer when V is a trait object.
        let reborrow = match strip_paren(receiver) {
            Expr::Ref(m, inner) if matches!(strip_paren(inner), Expr::Unary(op, _, _) if op == "*")
                && matches!(self.peek(inner), Some(Ty::Ref(mutable, target)) if *target == object && (!m || mutable)) =>
                Some((*m, inner.as_ref())),
            _ => None,
        };
        let (principal, _) = self.dyn_trait_args(name);
        let Some(id) = self.prog.dyn_methods(&principal).into_iter().find(|&id| {
            self.prog.names[id as usize].path_tail() == Some(method.name.as_str())
                && self.prog.sigs[id as usize].params.first().is_some_and(|&ty| {
                    matches!(ty, Ty::Ref(m, Ty::Param(0)) if reborrow.is_some_and(|(written, _)| m == written))
                        // (a receiver that is already the object's reference, `S::area(s)` of an `s: &S` or the
                        // prelude's `R::read(&mut **self, out)` in `impl Read for &mut R`, with S / R a `dyn Tr`: a
                        // `&mut dyn Read` that a `dyn Read`'s table holds (`fill(&mut r)` of an `r: &mut dyn Read`))
                        || matches!(ty, Ty::Ref(m, Ty::Param(0)) if reborrow.is_none()
                            && matches!(self.peek(receiver), Some(Ty::Ref(held, target)) if *target == object && (held || !m)))
                        || matches!(ty, Ty::Box(Ty::Param(0))) && self.peek(receiver) == Some(Ty::Box(intern(object)))
                        || self.prog.pinned_reference(ty).is_some_and(|(_, target)| target == Ty::Param(0))
                })
        }) else { return Ok(None) };
        self.check_unsafe_call(id, path.pos)?;
        let want = self.prog.subst(self.prog.sigs[id as usize].params[0], &[object]);
        let recv_mark = (self.bk.frames.len(), self.bk.frames.last().map_or(0, |frame| frame.len()));
        let receiver = if matches!(want, Ty::Ref(..)) {
            reborrow.map_or(receiver, |(_, inner)| inner)
        } else { receiver };
        let (value, ty) = self.expr(receiver, Some(want))?;
        let Some(value) = value else { return Ok(Some((None, Ty::Never))) };
        let span = crate::parse::Span { start: path.pos, at: path.pos };
        let method = self.keep_expr(Expr::MethodCall(Box::new(receiver.clone()), method.name.clone(), vec![], arguments.to_vec(), span));
        // expr already moved a boxed argument. Transfer its temporary's
        // ownership to the vtable call, just as a method receiver does.
        let temp = if matches!(ty, Ty::Box(_)) { self.own_temp(value, ty) } else { None };
        self.dyn_method_call_on(value, name, method, Some(ty), temp, expected, Some(recv_mark)).map(Some)
    }

    /// A rewritten From call borrows a copy of the argument expression.
    /// Keep the loan of that argument on the original node for bk_direct.
    fn cow_conversion(&mut self, original: &Expr, call: &Expr, expected: Option<Ty>) -> R<V> {
        self.bk_frame();
        let result = self.expr(call, expected);
        let sources = self.bk_frame_end();
        if let [borrowck::Src::Loan(loan)] = sources.as_slice() {
            self.bk.loan_of.insert(original as *const Expr as usize, *loan);
        }
        result
    }

    /// A unit variant is a value. When its Deref target is a function
    /// pointer the arguments constrain the enum parameters via that target.
    fn call_unit_variant(&mut self, sid: u32, vi: usize, args: &[Expr], at: Sp, expected: Option<Ty>) -> R<Option<V>> {
        let p = self.prog;
        let Some(d) = self.deref_impl_method(sid, "deref") else { return Ok(None) };
        let sig = &p.sigs[d as usize];
        let (Some(receiver), Ty::Ref(false, Ty::Fn(target))) = (sig.self_ty, sig.ret) else { return Ok(None) };
        if target.params.len() != args.len() || !sig.impl_trait.as_deref().is_some_and(|tr| tr.path_tail() == Some("Deref")) {
            return Ok(None);
        }
        let mut sol = vec![None; sig.generics.len()];
        for (&param, arg) in target.params.iter().zip(args) {
            if let Some(ty) = self.peek(arg) {
                p.match_ty(param, ty, &mut sol);
            }
        }
        if let Some(ret) = expected {
            p.match_ty(target.ret, ret, &mut sol);
        }
        let Some(types) = sol.into_iter().collect::<Option<Vec<_>>>() else { return Ok(None) };
        let ty = p.subst(receiver, &types);
        let (value, _) = self.variant_value(sid, vi, &[], Some(ty))?;
        let name = "#callable_variant";
        let span = crate::parse::Span { start: at, at };
        let callee = Expr::Unary("*".to_string(), Box::new(path_expr(name)), span);
        let call = self.keep_expr(Expr::Call(Box::new(callee), args.to_vec()));
        self.scopes.push(vec![]);
        self.bind(name.to_string(), ty, value);
        let result = self.call_value(call, expected);
        self.scopes.pop();
        result.map(Some)
    }

    /// The program's impl of the conversion trait tr (From or TryFrom) of source for target, by its fn `m` (`from` /
    /// `try_from`): `impl From<Sign> for char`'s `from` for (char, Sign)
    fn user_conversion(&self, target: Ty, source: Ty, m: &str, tr: &str) -> Option<u32> {
        self.trait_candidate_where(&format!("{}::{m}", self.ty_key(target)), tr, |id| {
            let sig = &self.prog.sigs[id as usize];
            let mut solved = vec![None; sig.generics.len()];
            self.prog.is_user_fn(id)
                && sig.self_ty.is_some_and(|ty| self.prog.match_ty_exact(ty, target, &mut solved))
                && sig.params.first().is_some_and(|&ty| self.prog.match_ty_exact(ty, source, &mut solved))
        })
    }

    /// `x.try_into()` into target, by std's blanket TryFrom of the program's `impl From<X> for target`: a
    /// `Result<target, Infallible>`
    fn try_into_by_user_from(&mut self, x: &Expr, target: Ty) -> Option<R<V>> {
        let result = self.result_of(target, "Infallible")?;
        let call = self.keep_expr(mcall(x.clone(), "try_into", vec![]));
        self.explicit_traits.insert(call as *const Expr as usize, "TryInto".to_string());
        self.lets.insert(call as *const Expr as usize, result);
        Some(self.expr(call, Some(result)))
    }

    fn call_inner(&mut self, c: &Expr, expected: Option<Ty>) -> R<V> {
        let Expr::Call(func, cargs) = c else { return err(SP, "internal: expected a call") };
        // (`Self::from_f32(x)` in a trait's default method instantiated for a type that another trait gives a fn of the
        // name too, exr's `trait Data { fn from_f32(f32) -> Self; fn from_f32s(..) { Self::from_f32(*from) } }` beside
        // num-traits' `FromPrimitive::from_f32` for f32: the default method's own trait's fn,
        // `<Self as Data>::from_f32(x)`, as rustc resolves the path by the trait's `Self: Data`; only where another
        // trait's impl for the type has the name, as the path's own lookup picks the instance's impl otherwise)
        if let Expr::Path(None, path) = strip_paren(func)
            && let [owner, name] = path.segs.as_slice()
            && owner.name == "Self" && owner.args.is_empty() && !path.global
            && let Some(st) = self.env.self_ty
            && let Some(tr) = self.prog.sigs.get(self.root as usize).and_then(|s| s.trait_of.as_deref())
            && self.prog.trait_ngen.get(tr) == Some(&1)
            && self.prog.traits.get(tr).is_some_and(|ds| ds.iter().any(|&d| self.prog.names[d as usize].path_tail() == Some(name.name.as_str())))
            && self.prog.fns_named(&name.name).into_iter().flatten().any(|&id| {
                let sg = &self.prog.sigs[id as usize];
                sg.impl_trait.as_deref().is_some_and(|it| it.split('<').next().unwrap_or(it).trim().rsplit("::").next() != tr.rsplit("::").next())
                    && sg.self_ty.is_some_and(|s| self.prog.match_ty(s, st, &mut vec![None; sg.generics.len()]))
            })
            && let Ok(Expr::Path(qualified, mut qpath)) = crate::parse::parse_expr(&format!("<Self as {tr}>::{}", name.name))
        {
            if let Some(last) = qpath.segs.last_mut() {
                last.args = name.args.clone();
            }
            qpath.pos = path.pos;
            let call: &Expr = self.keep_expr(Expr::Call(Box::new(Expr::Path(qualified, qpath)), cargs.clone()));
            return self.expr(call, expected);
        }
        // (`core::primitive::i32::from(u)`, as a module's `pub use core::primitive::{i32 as c_int}` is read through
        // (unsafe-libyaml's `libc::c_int::from`): the primitive's, `i32::from(u)`; str's own reading is below)
        if let Expr::Path(None, path) = strip_paren(func)
            && let [root, module, ty, _, ..] = path.segs.as_slice()
            && !path.global && matches!(root.name.as_str(), "std" | "core") && module.name == "primitive"
            && root.args.is_empty() && module.args.is_empty() && ty.name != "str" && Ty::prim(&ty.name).is_some()
        {
            let np = crate::parse::Path { call_origin: path.call_origin.clone(), global: false, segs: path.segs[2..].to_vec(), pos: path.pos };
            let ne: &Expr = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, np)), cargs.clone()));
            return self.expr(ne, expected);
        }
        // (`X::from(a)` with `X: From<[T; N]>` and X one of std's collections, a VecDeque<T>: the prelude's `from(Vec<T>)`
        // of the array moved into a Vec, as `VecDeque::from([..])` is)
        if let Expr::Path(None, path) = strip_paren(func)
            && let [owner, method] = path.segs.as_slice()
            && method.name == "from"
            && let [argument] = cargs.as_slice()
            && let Some(&(_, Ty::Struct(sid))) = self.env.params.iter().rev().find(|(name, _)| name == &owner.name)
            && self.prog.struct_item.get(self.prog.base_of(sid) as usize).is_some_and(|&i| i >= self.prog.prelude_from)
            && matches!(self.prog.structs[self.prog.base_of(sid) as usize].name.as_str(), "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet" | "VecDeque" | "BinaryHeap" | "LinkedList")
            && matches!(self.peek(argument), Some(Ty::Array(..)))
        {
            let call = self.keep_expr(Expr::Call(func.clone(), vec![crate::acg::vec_from(argument.clone())]));
            return self.call_inner(call, expected);
        }
        if cargs.len() == 1 && let Expr::Path(q, path) = strip_paren(func)
            && matches!(path.segs.as_slice(), [tr, m] if tr.name == "FromIterator" && m.name == "from_iter")
            && !self.prog.user_traits.contains("FromIterator")
        {
            let owner = q.as_deref().and_then(|ty| self.parse_ty(ty).ok());
            if let Some(Ty::Struct(sid)) = owner.or(expected)
                && self.std_struct_name(sid) == "Vec"
            {
                let mut callee = path.clone();
                callee.segs[0].name = "Vec".into();
                callee.segs[0].args = match q.as_deref() {
                    Some(crate::parse::Ty::Path(None, ty)) if ty.segs.last().is_some_and(|s| s.name == "Vec") => ty.segs.last().unwrap().args.clone(),
                    _ => vec![],
                };
                let call = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, callee)), cargs.clone()));
                return self.expr(call, expected);
            }
        }
        if self.user_code && let [arg] = cargs.as_slice()
            && let Expr::Path(None, path) = strip_paren(func)
            && matches!(path.segs.as_slice(), [.., owner, method] if owner.name == "File" && method.name == "open")
            && self.prog.struct_index.get("File").is_some_and(|&id| self.prog.is_prelude_ty(Ty::Struct(id)))
            && let Some(Ty::Struct(id)) = self.peek(arg)
            && self.std_struct_name(id) == "Option"
        {
            return err(expr_start(arg), format!("the trait bound `{}: AsRef<Path>` is not satisfied (E0277)", self.prog.tn(Ty::Struct(id))));
        }
        // Pin::new requires the dereference target to implement Unpin.
        // A reference itself is Unpin even when its referent is not.
        if self.user_code && let [Expr::Ref(_, place)] = cargs.as_slice()
            && let Expr::Path(None, path) = strip_paren(func)
            && matches!(path.segs.as_slice(), [.., owner, method] if owner.name == "Pin" && method.name == "new")
            && self.prog.struct_index.get("Pin").is_some_and(|&pin| self.prog.is_prelude_pin(pin))
            && let Some(target) = self.peek(place)
            && let Some(bad) = self.prog.not_unpin(target, 0)
        {
            return err(path.pos, format!("`{}` cannot be unpinned (E0277)", self.prog.tn(bad)));
        }
        if let Expr::Path(None, path) = strip_paren(func)
            && matches!(path.segs.as_slice(), [.., owner, method] if owner.name == "OsString" && method.name == "from_vec")
            && self.prog.index.contains_key("__exr_os_string_from_vec")
            && !self.prog.struct_index.contains_key("OsString")
            && !self.prog.os_string_ext_at(self.root, path.pos)
        {
            return err(path.pos, "no associated function named `from_vec` found for `OsString`; import OsStringExt");
        }
        // An impl for a local type need not import the trait it names.
        // Its associated functions still need the trait in the caller's scope.
        if self.user_code && !self.prog.own_src.is_empty()
            && let Expr::Path(None, path) = strip_paren(func)
            && let [owner, function] = path.segs.as_slice()
            && let Some(&sid) = self.prog.struct_index.get(&owner.name)
            && let Some(id) = self.prog.fn_by_p(&PPath::of(path), self.self_sid)
            && !self.prog.sigs[id as usize].has_self
            && self.prog.sigs[id as usize].impl_trait.as_ref().is_some_and(|tr| tr.contains("__"))
            && self.struct_trait_out_of_scope(id, sid, &function.name)
        {
            return err(path.pos, format!("no associated function or constant named `{}` found for type `{}` in the current scope (E0599)", function.name, owner.name));
        }
        if self.user_code && self.env.params.is_empty() && !self.prog.ambiguous_methods.is_empty()
            && let Expr::Path(None, path) = strip_paren(func)
            && self.ambiguous_associated_call(path)
        {
            return err(path.pos, "multiple applicable items in scope (E0034)");
        }
        if !self.env.params.is_empty() && let Some(result) = self.dyn_bound_path_call(func, cargs, expected)? {
            return Ok(result);
        }
        // (`Tr::m(&x)` of a trait of the program's: Self is x's type, with no autoderef. Not of a type parameter named
        // as the trait is, `fn g<Tr: B>(x: Tr) { Tr::m(&x) }`: that is B's method of the parameter)
        if self.user_code
            && let (Expr::Path(None, p), Some(first)) = (strip_paren(func), cargs.first())
            && !p.global && p.segs.len() == 2 && p.segs[0].args.is_empty() && self.prog.user_traits.contains(&p.segs[0].name)
            && !self.names_type_param(&p.segs[0].name)
        {
            self.ufcs_self_bound(&p.segs[0].name, &p.segs[1].name, first, expected)?;
        }
        // (`FileExt::read_exact_at(self, ..)` of a std trait whose method the type also has from another trait, jiff's
        // `impl Read for File` with its own `read_exact_at`: the named trait's, as `<File as FileExt>::read_exact_at` is)
        if let (Expr::Path(None, p), Some(first)) = (strip_paren(func), cargs.first())
            && !p.global && p.segs.len() == 2 && p.segs.iter().all(|s| s.args.is_empty())
            && !self.prog.user_traits.contains(&p.segs[0].name)
            && !self.names_type_param(&p.segs[0].name)
            && let Some(decl) = self.prog.traits.get(&p.segs[0].name).and_then(|ds| {
                ds.iter().copied().find(|&d| self.prog.names[d as usize].rsplit("::").next() == Some(p.segs[1].name.as_str()))
            })
            // (only a trait with a default of the method, as trait_default below asks: `Display::fmt(&self.0, f)`, a
            // derive's call of each field, peeks at no argument)
            && self.prog.traits.get(&p.segs[0].name).is_some_and(|ds| ds.iter().any(|&d| {
                self.prog.sigs[d as usize].has_body && self.prog.names[d as usize].rsplit("::").next() == Some(p.segs[1].name.as_str())
            }))
            && let Some(arg) = self.peek(first)
        {
            let (tr, m) = (&p.segs[0].name, &p.segs[1].name);
            let self_ty = match (self.prog.sigs[decl as usize].params.first(), arg) {
                (Some(Ty::Ref(..)), Ty::Ref(_, inner)) => *inner,
                _ => arg,
            };
            let key = format!("{}::{m}", self.ty_key(self_ty));
            if !self.prog.has_param(self_ty)
                && (self.prog.index.contains_key(&key) || self.prog.overloads.contains_key(&key))
                && self.trait_candidate(&key, tr).is_none()
                && self.trait_default(tr, m, self_ty).is_some()
                && let Ok(Expr::Path(q, np)) = crate::parse::parse_expr(&format!("<{} as {tr}>::{m}", self.prog.tn(self_ty)))
            {
                let ne: &Expr = self.keep_expr(Expr::Call(Box::new(Expr::Path(q, np)), cargs.clone()));
                if let Some(t) = self.lets.get(&(c as *const Expr as usize)).copied() {
                    self.lets.insert(ne as *const Expr as usize, t);
                }
                return self.call(ne, expected);
            }
        }
        // (`T::clone(x)`, `<T>::clone(x)`, `Self::U::clone(x)`, `<Self::U>::clone(x)`: the method one of the type's
        // bounds of a std trait declares, called as `<T as Clone>::clone(x)` is)
        if self.user_code {
            // (std's `Default::default` called with arguments (E0061), however its path is written)
            if !cargs.is_empty() && let Expr::Path(q, path) = strip_paren(func) && path.segs.last().is_some_and(|s| s.name == "default")
                && let Some(at) = self.default_with_arguments(func, q.as_deref(), path)
            {
                let n = cargs.len();
                let what = if n == 1 { "argument was" } else { "arguments were" };
                return Err(self.at(at, format!("this function takes 0 arguments but {n} {what} supplied (E0061){RIGID_NO_BOUND}")));
            }
            let parameterized = match strip_paren(func) {
                Expr::Path(None, path) if !self.env.params.is_empty() => self.parameterized_fn_path(path, Some(cargs))
                    .map(|qualified| Expr::Call(Box::new(qualified), cargs.clone())),
                _ => None,
            };
            if let Some(ne) = parameterized.or_else(|| self.bound_path_call(func, cargs)) {
                let ne: &Expr = self.keep_expr(ne);
                // (with what inference found of its arguments: `M::bind(Vec::new)`, whose Vec's element the result gives)
                self.copy_lets(c, ne);
                return if matches!(ne, Expr::Call(..)) { self.call(ne, expected) } else { self.expr(ne, expected) };
            }
        }
        // (`(u64::pow)(x, n)`, a macro's `($method)(..)`: the call of the path, as rustc reads it (#259, num-traits'
        // pow_impl!: u64's inherent pow, not the program's `impl Pow<u8> for u64`'s))
        if let Expr::Paren(_) = &**func {
            let mut inner: &Expr = func;
            while let Expr::Paren(x) = inner {
                inner = x;
            }
            if matches!(inner, Expr::Path(..)) {
                let ne: &Expr = self.keep_expr(Expr::Call(Box::new(inner.clone()), cargs.clone()));
                if let Some(t) = self.lets.get(&(c as *const Expr as usize)).copied() {
                    self.lets.insert(ne as *const Expr as usize, t);
                }
                return self.call(ne, expected);
            }
        }
        // (`T::m(..)` of `T: Tr<A>`: `<T as Tr<A>>::m(..)`, as the inference reads it)
        if let Expr::Path(None, path) = &**func && path.segs.len() == 2 && !self.env.params.is_empty()
            && let Some(qualified) = self.prog.qualified_bound_path(path, self.root)
        {
            let call = self.keep_expr(Expr::Call(Box::new(qualified), cargs.clone()));
            self.copy_lets(c, call);
            return self.call(call, expected);
        }
        // A type alias whose target is one of its parameters has no
        // nominal owner until the parameter is supplied.
        if let Expr::Path(None, path) = &**func
            && let [owner, member] = path.segs.as_slice()
            && !owner.args.is_empty()
            && let Some((params, crate::types::TySyn::Named(name))) = self.prog.aliases.get(&owner.name)
            && let Some(index) = params.iter().position(|p| p == name)
            && let Some(GArg::Ty(ty)) = owner.args.get(index)
        {
            let callee = Expr::Path(Some(Box::new(ty.clone())), Path { segs: vec![member.clone()], ..path.clone() });
            let call = self.keep_expr(Expr::Call(Box::new(callee), cargs.clone()));
            return self.expr(call, expected);
        }
        // (`Word::from_ne_bytes(b)`, Word an alias of a primitive: `u64::from_ne_bytes(b)`, as inference reads it, #265)
        if let Expr::Path(None, p) = &**func {
            if let Some(np) = self.prog.prim_alias_path(p, &self.env) {
                let ne: &Expr = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, np)), cargs.clone()));
                // The call's arguments are clones too. A nested try_into
                // can depend on the inferred array length at its own site.
                self.copy_lets(c, ne);
                return self.call(ne, expected);
            }
        }
        // (`Scalar::<C>::from_uint(x)`, Scalar an alias of a projection: `<<C as Arith>::Scalar>::from_uint(x)`)
        if let Expr::Path(q, p) = &**func && let Some(path) = self.prog.projection_alias_path(q.as_deref(), p) {
            let ne: &Expr = self.keep_expr(Expr::Call(Box::new(path), cargs.clone()));
            self.copy_lets(c, ne);
            return self.call(ne, expected);
        }
        // (`u32::max_value()` / `i8::min_value()`: the integer type's `MAX` / `MIN`, as `u32::MAX` (#265))
        if let Some((t, k)) = crate::parse::int_bound_call(func, cargs) {
            let v = crate::program::prim_assoc_const(t, k).unwrap_or(0);
            return Ok((Some(self.int_const(t, v)), t));
        }
        // (E0040: `Drop::drop(&mut x)`, `<S as Drop>::drop(..)`)
        if let (true, Expr::Path(_, p)) = (self.user_code, &**func) {
            if p.segs.len() >= 2 && p.segs[p.segs.len() - 1].name == "drop" && p.segs[p.segs.len() - 2].name == "Drop" {
                return Err(self.at(p.pos, "explicit use of destructor method (E0040)".to_string()));
            }
        }
        // Calls through std's modules use the last two segments of the trait path.
        // Keep the receiver type of `<S as std::fmt::Display>::fmt` on the shortened path.
        if let Expr::Path(owner, p) = &**func {
            // (not the call that `<A as Shl<B>>::shl(a, b)` is lowered to below, whose long path keeps it from the same
            // lowering: typenum's `(UInt { msb: self, lsb: B0 }).shl(rhs - B1)`)
            let lowered = matches!(cargs.first(), Some(Expr::Path(None, a)) if ident_of(a) == Some(SHIFT_OPERANDS[0]));
            let skip = match owner {
                Some(_) if lowered => None,
                Some(_) => self.prog.std_qualified_path_skip(p),
                None => self.prog.std_trait_path_skip(p),
            };
            if let Some(k) = skip {
                let path = crate::parse::Path { global: false, segs: p.segs[k..].to_vec(), ..p.clone() };
                let tail = Expr::Path(owner.clone(), path);
                let ne: &Expr = self.keep_expr(Expr::Call(Box::new(tail), cargs.clone()));
                // (`std::convert::TryFrom::try_from(x)?`: the target that the inference gave the call)
                if p.segs[k].name == "TryFrom" && let Some(&result) = self.lets.get(&(c as *const Expr as usize)) {
                    self.lets.insert(ne as *const Expr as usize, result);
                }
                return self.expr(ne, expected);
            }
        }
        // The trait path can take its target from the result context. A
        // type alias for Box<dyn Error> supplies that target directly.
        if let (Expr::Path(None, p), [arg]) = (strip_paren(func), cargs.as_slice())
            && let [owner, method] = p.segs.as_slice()
            && method.name == "from"
        {
            let target = if owner.name == "From" {
                expected
            } else if method.args.is_empty() && self.prog.aliases.contains_key(&owner.name) && self.callee(func).is_none() {
                let path = Path { segs: vec![owner.clone()], ..p.clone() };
                self.parse_ty(&crate::parse::Ty::Path(None, path)).ok()
            } else {
                None
            };
            if let Some(want @ Ty::Box(Ty::Dyn(tr))) = target
                && crate::types::dyn_autos(tr).0 == "Error"
                && let Some(result) = self.expr_into_dyn_error(arg, want)?
            {
                return Ok(result);
            }
        }
        // (`From::from(x)` where a struct with `from`s of its own is expected (allocator-api2's `From::from(s.as_bytes())`
        // in `impl From<&str> for Vec<u8>`): that struct's, as `x.into()` takes it. Self is the result: the prelude's
        // `From` names no argument, so its own signature would take it from x)
        if let (Expr::Path(None, p), [arg], Some(want @ Ty::Struct(sid))) = (strip_paren(func), cargs.as_slice(), expected) {
            let from = p.segs.len() == 2 && p.segs[0].name == "From" && p.segs[1].name == "from" && p.segs.iter().all(|s| s.args.is_empty());
            // (a type parameter's placeholder, `R: From<Cow<'a, str>>` (serde's borrow_cow_str): its bound's `from`,
            // `R::from(x)`, not one of an impl the argument's type picks)
            // A tuple constructor can distinguish competing From impls even when
            // one field still needs its type from the destination.
            if p.segs.len() == 2 && p.segs[1].name == "from" && p.segs.iter().all(|s| s.args.is_empty())
                && !self.prog.tdb.user.contains("From") && matches!(strip_paren(arg), Expr::Call(..))
                && (from || p.segs[0].name == self.prog.structs[self.prog.base_of(sid) as usize].name)
                && let Some(id) = self.from_by_form(sid, arg)
            {
                return self.call_fn(id, None, &[arg], None, Some(want), SP);
            }
            if from && !self.prog.tdb.user.contains("From") && self.prog.structs[sid as usize].placeholder.is_some() {
                // (x of that parameter already: std's `impl<T> From<T> for T`, the value itself, bound or not
                // (`From::from(f())` with `F: FnOnce() -> T` in a fn returning `F::Output`))
                if self.peek(arg) == Some(want) {
                    return self.expr(arg, Some(want));
                }
                if let Some(g) = self.env.params.iter().find(|(_, t)| *t == want).map(|(g, _)| g.clone()) {
                    let mut gp = path_of(&g);
                    gp.segs.push(crate::parse::Seg { name: "from".into(), args: vec![], fn_args: None, text: "from".into() });
                    let ne: &Expr = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, gp)), vec![arg.clone()]));
                    return self.expr(ne, expected);
                }
            }
            if from && !self.prog.tdb.user.contains("From") && self.prog.structs[sid as usize].placeholder.is_none() {
                // (x of that struct already: std's `impl<T> From<T> for T`, the value itself (`.map(From::from)` of a
                // Cow into R = Cow<str>, serde's borrow_cow_str), not one of the struct's other `from`s)
                // (never a literal, whose type inference takes for the result's, `let w: W = From::from(4)`)
                if self.peek(arg) == Some(want) && !matches!(strip_paren(arg), Expr::Lit(..) | Expr::Unary(..)) {
                    return self.expr(arg, Some(want));
                }
                let is_vec = self.prog.structs[self.prog.base_of(sid) as usize].name == "Vec";
                let source = self.peek(arg);
                if let Some(id) = self.prog.std_method(sid, "from").filter(|_| !is_vec || !self.std_vec_from(source)) {
                    let id = self.from_for_source(sid, id, source);
                    let args: [&Expr; 1] = [arg];
                    return self.call_fn(id, None, &args, None, Some(want), SP);
                }
                // (into a Vec: std's impls by the argument's type, as `Vec::from(x)`; `From::from(cow)` as a
                // `Vec<u8>`)
                if is_vec && self.std_vec_from(source) {
                    if let Some(ne) = self.vec_from(p.pos, arg, Some(want), Some(want))? {
                        return self.expr(ne, expected);
                    }
                }
            }
        }
        // (`f1(x)` after `let f1 = f;` (f generic): `f(x)`)
        if let (false, Expr::Path(None, p)) = (self.fn_aliases.is_empty(), strip_paren(func)) {
            if let Some(&(_, target)) = ident_of(p).and_then(|n| self.fn_aliases.iter().rev().find(|a| a.0 == n)) {
                let ne: &Expr = self.keep_expr(Expr::Call(Box::new(target.clone()), cargs.clone()));
                return self.expr(ne, expected);
            }
        }
        // (`core::mem::MaybeUninit::<S>::uninit()` / `std::vec::Vec::<u8>::new()`: std's modules before a type of the
        //  prelude with type arguments are left out, as without them (libc 0.2's offset_of!))
        if let Expr::Path(None, p) = strip_paren(func) {
            let n = p.segs.len();
            if n >= 3 && p.segs[n - 2].name == "Weak" && !p.segs[n - 2].args.is_empty() {
                let module = &p.segs[n - 3];
                let std_module = match n {
                    3 => !p.global && !self.prog.struct_index.contains_key(&format!("{}__Weak", module.name)),
                    4 => p.segs[0].args.is_empty() && matches!(p.segs[0].name.as_str(), "std" | "alloc"),
                    _ => false,
                };
                if std_module && module.args.is_empty() {
                    let name = match module.name.as_str() {
                        "rc" => "__RcWeak",
                        "sync" => "__ArcWeak",
                        _ => "",
                    };
                    if self.prog.struct_index.contains_key(name) {
                        let ty = crate::parse::Seg { name: name.to_owned(), ..p.segs[n - 2].clone() };
                        let path = Path { global: false, segs: vec![ty, p.segs[n - 1].clone()], ..p.clone() };
                        let call = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, path)), cargs.clone()));
                        return self.expr(call, expected);
                    }
                }
            }
            if n >= 4 && matches!(p.segs[0].name.as_str(), "std" | "core" | "alloc") {
                let k = (1..n - 1).find(|&k| !p.segs[k].args.is_empty());
                if let Some(k) = k.filter(|&k| {
                    k >= 2
                        && p.segs[1..k].iter().all(|s| s.args.is_empty() && s.name.starts_with(|c: char| c.is_ascii_lowercase()))
                        && self.prog.struct_index.contains_key(p.segs[k].name.as_str())
                }) {
                    let np = crate::parse::Path { call_origin: None, global: false, segs: p.segs[k..].to_vec(), pos: p.pos };
                    let ne: &Expr = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, np)), cargs.clone()));
                    return self.expr(ne, expected);
                }
            }
            // (`core::num::NonZeroU64::try_from(x)`: a standard numeric alias through std::num / core::num is the alias,
            // `NonZeroU64::try_from(x)`, which keeps its argument (u64's impl, not `TryFrom<NonZero<u128>>`'s), as
            // inference reads it)
            if let [root, module, owner, member] = p.segs.as_slice()
                && matches!(root.name.as_str(), "std" | "core") && module.name == "num"
                && root.args.is_empty() && module.args.is_empty()
                && self.prog.aliases.contains_key(&owner.name)
                && let Some(Ty::Struct(id)) = self.prog.path_self(p, &self.env)
                && self.prog.is_prelude_ty(Ty::Struct(id))
            {
                let np = Path { global: false, segs: vec![owner.clone(), member.clone()], ..p.clone() };
                let ne: &Expr = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, np)), cargs.clone()));
                return self.expr(ne, expected);
            }
        }
        // (`core::ffi::c_int::try_from(x)` / `std::os::raw::c_uint::from(x)`: a function of a primitive named by one of
        // core::ffi's C types through std's modules is the primitive's, as `c_int::try_from(x)` under a `use` is. The
        // lexer writes `libc::c_int::try_from(x)` so (mio's epoll selector), and a program's own alias through the
        // module that has it by the alias's name alone; a module without the alias is left an unknown path)
        if let Expr::Path(None, p) = strip_paren(func) {
            let n = p.segs.len();
            let seg = |k: usize| p.segs[k].name.as_str();
            // (by the path's length first: most calls are of one or two names)
            let std_ffi = match n {
                4 if matches!(seg(0), "std" | "core") && seg(1) == "ffi" => crate::ast_types::ffi_alias(seg(2)),
                5 if seg(0) == "std" && seg(1) == "os" && seg(2) == "raw" => crate::ast_types::ffi_alias(seg(3)),
                _ => None,
            };
            if let Some(t) = std_ffi.filter(|t| t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char)) {
                if !p.global && p.segs[..n - 1].iter().all(|s| s.args.is_empty() && s.fn_args.is_none()) && self.fn_item(func).is_none() {
                    let name = self.prog.tn(t);
                    let head = crate::parse::Seg { name: name.clone(), args: vec![], fn_args: None, text: name };
                    let np = crate::parse::Path { call_origin: None, global: false, segs: vec![head, p.segs[n - 1].clone()], pos: p.pos };
                    let ne: &Expr = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, np)), cargs.clone()));
                    return self.expr(ne, expected);
                }
            }
        }
        // (`<dyn Tr as Tr>::f(x)` / `<dyn Tr>::f(x)`: the object's method, the vtable's, as `Tr::f(x)` calls it, not the
        // trait's default that the path names for the object type. Not a method with a bound on Self, `where Self:
        // Sized` that the object does not meet or `where Self: Trait` that makes the trait not dyn compatible)
        if let Expr::Path(Some(q), p) = strip_paren(func)
            && !cargs.is_empty()
            && matches!(p.segs.len(), 1 | 2)
            && matches!(**q, crate::parse::Ty::Dyn(..))
            && let Ok(t @ Ty::Dyn(_)) = self.parse_ty(q)
            && let Some(principal) = crate::program::Program::dyn_ref_principal(t)
            && (p.segs.len() == 1 || p.segs[0].name == principal && p.segs[0].args.is_empty())
            && self.prog.user_traits.contains(principal)
            && let Some(m) = p.segs.last()
            && self.prog.traits.get(principal).is_some_and(|ds| ds.iter().any(|&d| {
                let sg = &self.prog.sigs[d as usize];
                let own = |b: &String| b == principal || sg.trait_of.as_deref() == Some(b.as_str());
                sg.has_self && matches!(sg.params.first(), Some(Ty::Ref(..))) && sg.generics.first().is_none_or(|g| g.1.iter().all(own))
                    && self.prog.names[d as usize].path_tail() == Some(m.name.as_str())
            }))
        {
            let head = crate::parse::Seg { name: principal.to_string(), args: vec![], fn_args: None, text: principal.to_string() };
            let np = crate::parse::Path { call_origin: None, global: false, segs: vec![head, m.clone()], pos: p.pos };
            let ne: &Expr = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, np)), cargs.clone()));
            return self.expr(ne, expected);
        }
        // (`<dyn Sub>::m(x, ..)` of a supertrait's method: a method call of the object x is coerced to)
        if let Expr::Path(Some(q), _) = strip_paren(func)
            && matches!(**q, crate::parse::Ty::Dyn(..))
            && let Some(r) = self.dyn_path_super_call(func, cargs, expected)?
        {
            return Ok(r);
        }
        // (and the qualified form of it, `<libc::c_int>::try_from(x)`: as `<c_int>::try_from(x)`. Also of one of
        // core::ffi's C types by its imported name, `<c_int>::max_value()` after `use libc::c_int` (wait-timeout))
        if let Expr::Path(Some(q), p) = strip_paren(func) {
            if let (crate::parse::Ty::Path(None, tp), [m]) = (&**q, p.segs.as_slice()) {
                let n = tp.segs.len();
                if n != 0 && !tp.global && tp.segs.iter().all(|s| s.args.is_empty() && s.fn_args.is_none())
                    && (n >= 2 || self.prog.aliases.contains_key(&tp.segs[0].name)
                        || crate::ast_types::ffi_alias(&tp.segs[0].name).is_some() && !self.prog.struct_index.contains_key(tp.segs[0].name.as_str()))
                    && tp.segs[..n - 1].iter().all(|s| matches!(s.name.as_str(), "crate" | "self" | "super") || s.name.starts_with(|c: char| c.is_ascii_lowercase()) && !self.prog.struct_index.contains_key(s.name.as_str()))
                    && Ty::prim(&tp.segs[n - 1].name).is_none()
                {
                    if let Some(t) = self.parse_ty(q).ok().filter(|t| t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char)) {
                        let name = self.prog.tn(t);
                        let head = crate::parse::Seg { name: name.clone(), args: vec![], fn_args: None, text: name };
                        let np = crate::parse::Path { call_origin: None, global: false, segs: vec![head, m.clone()], pos: p.pos };
                        let ne: &Expr = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, np)), cargs.clone()));
                        return self.expr(ne, expected);
                    }
                }
            }
        }
        // `(*f)(x)` with f: `Box<dyn Fn ..>` / `&dyn Fn ..` / a closure behind a reference: `f(x)`
        if let Expr::Unary(op, inner, _) = strip_paren(func) {
            if op == "*" && matches!(self.peek(inner), Some(Ty::Box(_) | Ty::Ref(..))) {
                let ne = self.keep_expr(Expr::Call(inner.clone(), cargs.clone()));
                // An explicit deref calls the closure itself, with the Box still
                // responsible for cleanup until the arguments have been evaluated.
                if let Some(Ty::Box(Ty::Struct(sid))) = self.peek(inner)
                    && self.prog.closure_of_struct.contains_key(&self.prog.base_of(*sid))
                {
                    let t0 = self.bk.call_temps.len();
                    let result = self.call_value_inner(ne, expected, true);
                    self.bk_call_temps_end(t0);
                    return result;
                }
                return self.expr(ne, expected);
            }
        }
        if let Some(r) = self.default_call(c, expected)? {
            return Ok(r);
        }
        // The parser omits the inferred Self of `<_ as From<Vec<_>>>::from(v)`.
        // With Vec as the result the conversion is reflexive.
        if let (Expr::Path(None, p), [x], Some(ty)) = (&**func, cargs.as_slice(), expected)
            && let [tr, method] = p.segs.as_slice()
            && tr.name == "From" && method.name == "from" && method.args.is_empty()
            && self.lookup("From").is_none() && !self.prog.tdb.user.contains("From")
            && let [GArg::Ty(source)] = tr.args.as_slice()
            && let Ok(source @ Ty::Struct(sid)) = self.parse_ty(source)
            && self.std_struct_name(sid) == "Vec"
            && !has_hole(self.prog, ty) && hole_fits(self.prog, source, ty)
            && self.peek(x).is_none_or(|arg| hole_fits(self.prog, arg, ty))
        {
            return self.expr_with_fixed_type(x, ty);
        }
        // The inverse spelling gets the element type from its Vec argument.
        if let (Expr::Path(q, p), [x]) = (&**func, cargs.as_slice())
            && let [tr, method] = p.segs.as_slice()
            && tr.name == "Into" && method.name == "into" && method.args.is_empty()
            && self.lookup("Into").is_none() && !self.prog.tdb.user.contains("Into")
            && let [GArg::Ty(target)] = tr.args.as_slice()
            && let Ok(target @ Ty::Struct(sid)) = self.parse_ty(target)
            && has_hole(self.prog, target) && self.std_struct_name(sid) == "Vec"
            && let Some(ty) = self.peek(x).filter(|&ty| !has_hole(self.prog, ty))
            && hole_fits(self.prog, target, ty)
            && q.as_deref().is_none_or(|q| self.parse_ty(q).is_ok_and(|source| hole_fits(self.prog, source, ty)))
            && expected.is_none_or(|want| hole_fits(self.prog, want, ty))
        {
            return self.expr_with_fixed_type(x, ty);
        }
        // The qualified slice conversion names both types. Keep them
        // when using the same allocation and clone path as Box::<[T]>::from.
        if let (Expr::Path(Some(q), p), [x]) = (&**func, cargs.as_slice())
            && let [tr, method] = p.segs.as_slice()
            && tr.name == "From" && method.name == "from" && method.args.is_empty()
            && !self.prog.tdb.user.contains("From")
            && let [GArg::Ty(source)] = tr.args.as_slice()
            && let Ok(target @ Ty::Box(Ty::Slice(element))) = self.parse_ty(q)
            && let Ok(input @ Ty::Ref(false, Ty::Slice(src))) = self.parse_ty(source)
            && src == element && self.peek(x) == Some(input)
        {
            let mut path = path_of("Box");
            path.pos = p.pos;
            path.segs.push(method.clone());
            let call = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, path)), cargs.clone()));
            return self.expr(call, Some(target));
        }
        // The reflexive std From impl, including `<T as From<T>>::from(x)` from an inherited bound.
        if let (Expr::Path(Some(q), p), [x]) = (&**func, cargs.as_slice())
            && let [tr, method] = p.segs.as_slice()
            && tr.name == "From" && method.name == "from" && method.args.is_empty()
            && !self.prog.tdb.user.contains("From")
            && let [GArg::Ty(source)] = tr.args.as_slice()
            && let Ok(ty) = self.parse_ty(q)
            && self.parse_ty(source).ok() == Some(ty)
        {
            return self.expr_with_fixed_type(x, ty);
        }
        // (`<u16 as From<u8>>::from(x)`, what `T::from(byte)` with `T: From<u8>` becomes for T = u16 (cmov's
        // word_to_slice): std's widening conversion, a cast, also where the program names NonZero and the prelude's
        // `impl From<NonZero<u16>> for u16` would answer the path, the trait's argument aside. A narrowing one is E0277)
        if let (Expr::Path(Some(q), p), [x]) = (&**func, cargs.as_slice())
            && let [tr, method] = p.segs.as_slice()
            && tr.name == "From" && method.name == "from" && method.args.is_empty()
            && !self.prog.tdb.user.contains("From")
            && let [GArg::Ty(source)] = tr.args.as_slice()
            && let Ok(target) = self.parse_ty(q)
            && let Some(from) = (if matches!(source, crate::parse::Ty::Infer) {
                self.peek(x).filter(|_| numeric_literal_fallback(x).is_none())
            } else {
                self.parse_ty(source).ok()
            })
            && (target.is_int() || target.is_float())
            && (from.is_int() || from.is_float() || matches!(from, Ty::Bool | Ty::Char))
        {
            if !crate::program::prim_from(from, target) {
                return err(SP, format!("the trait `From<{}>` is not implemented for `{}` (E0277)", self.prog.tn(from), self.prog.tn(target)));
            }
            // (x of the source type, as the trait's argument names it: `from(3.5)` or a u16 for a u8 is a mismatch, a
            // literal takes the type as its suffix; then `(x as u8) as u16`, x read once)
            let args = self.from_source_args(p, cargs)?;
            let x = &args[0];
            // (no cast to the source where x is of it already: the program wrote none, and under
            // `#![deny(trivial_numeric_casts)]` `6u8 as u8` would be an error)
            let inner = if self.peek(x) == Some(from) {
                Expr::Paren(Box::new(x.clone()))
            } else {
                Expr::Paren(Box::new(Expr::Cast(Box::new(Expr::Paren(Box::new(x.clone()))), ty_named(&self.prog.tn(from)))))
            };
            let cast = self.keep_expr(super::p2_call::from_cast(inner, Some(from), target, &self.prog.tn(target)));
            return self.expr(cast, Some(target));
        }
        // The standard reflexive conversion is available even when the type has
        // no explicit From implementation.
        if let (Expr::Path(None, p), [x]) = (&**func, cargs.as_slice())
            && let [owner @ .., method] = p.segs.as_slice()
            && let Some(last) = owner.last()
            && method.name == "from" && method.args.is_empty()
            && last.fn_args.is_none()
            && !self.prog.user_traits.contains("From")
            && let Some(ty) = self.peek(x)
        {
            if matches!(ty, Ty::Struct(_)) && let Some(id) = self.os_string_from(p, ty) {
                return self.call_fn(id, None, &[x], None, expected, p.pos);
            }
            let owner = crate::parse::Ty::Path(None, crate::parse::Path {
                segs: owner.to_vec(), call_origin: None, global: p.global, pos: p.pos,
            });
            if self.parse_ty(&owner).ok() == Some(ty) {
                if !self.prog.trait_import_scopes.is_empty() && (ty.is_int() || ty.is_float()) {
                    self.check_numeric_from_path(p)?;
                }
                let candidate = self.callee(func).map(|(id, _)| id).or_else(|| match ty {
                    Ty::Struct(sid) => self.prog.std_method(sid, "from"),
                    _ => None,
                });
                if candidate.is_none_or(|id| {
                    let sig = &self.prog.sigs[id as usize];
                    sig.impl_trait.as_deref().is_some_and(|name| name.split('<').next() == Some("From"))
                        || (sig.impl_trait.is_none()
                            // (the prelude's String, by its name or an alias of it: `OsString::from(s)` of a String)
                            && matches!(ty, Ty::Struct(s) if self.prog.structs[s as usize].name == "String")
                            && self.prog.item_of[id as usize].is_some_and(|i| i >= self.prog.std_items_from))
                }) {
                    return self.expr_with_fixed_type(x, ty);
                }
            }
        }
        // (`T::A::m(..)` / `<T as Tr>::A::m(..)` / `<u16 as From<u8>>::from(..)` that no fn of the program answers: the
        // call on the type the path names, `<u16>::m(..)`, which reaches the builtins too)
        if let Expr::Path(q, p) = &**func {
            if (p.segs.len() >= 3 || q.is_some()) && self.callee(func).is_none() {
                if let Some(nf) = self.assoc_path_func(q.as_deref(), p) {
                    let args = self.from_source_args(p, cargs)?;
                    let ne: &Expr = self.keep_expr(Expr::Call(Box::new(nf), args));
                    return self.expr(ne, expected);
                }
            }
        }
        // (`<J as PartialEq<str>>::eq(a, b)`: the program's impl for that right-hand side, `J::<PartialEq<str>>::eq`
        // (`ne` is its negation), which `a == b` would not find from b's type alone (`&&str` coerces to `&str`))
        if let (Expr::Path(Some(qs), p), [a, b]) = (&**func, cargs.as_slice()) {
            let n = p.segs.len();
            if n >= 2 && p.segs[n - 2].name == "PartialEq" && matches!(p.segs[n - 1].name.as_str(), "eq" | "ne") && !self.prog.peq.is_empty() {
                if let [GArg::Ty(rt)] = p.segs[n - 2].args.as_slice() {
                    if let (Ok(st), Ok(r)) = (self.parse_ty(qs), self.parse_ty(rt)) {
                        let (sr, rr) = (Ty::Ref(false, intern(st)), Ty::Ref(false, intern(r)));
                        let f = self.prog.peq.iter().copied().find(|&f| {
                            let sg = &self.prog.sigs[f as usize];
                            sg.generics.is_empty() && sg.params.len() == 2 && sg.params[0] == sr && sg.params[1] == rr
                        });
                        if let Some(f) = f {
                            // (the impl's own `ne` when it has one, `J::<PartialEq<str>>::ne`; else the default, `!eq`)
                            let own_ne = (p.segs[n - 1].name == "ne")
                                .then(|| self.prog.names[f as usize].split('#').next().unwrap_or("").strip_suffix("::eq").map(|b| format!("{b}::ne")))
                                .flatten()
                                .and_then(|ne| self.prog.index.get(&ne).copied());
                            if let Some(g) = own_ne {
                                let args: [&Expr; 2] = [a, b];
                                return self.call_fn(g, None, &args, None, Some(Ty::Bool), SP);
                            }
                            if p.segs[n - 1].name == "ne" {
                                let mut q = p.clone();
                                q.segs[n - 1].name = "eq".into();
                                q.segs[n - 1].text = "eq".into();
                                let call = Expr::Call(Box::new(Expr::Path(Some(qs.clone()), q)), cargs.clone());
                                let ne = self.keep_expr(Expr::Unary("!".into(), Box::new(Expr::Paren(Box::new(call))), Default::default()));
                                return self.expr(ne, expected);
                            }
                            let args: [&Expr; 2] = [a, b];
                            return self.call_fn(f, None, &args, None, Some(Ty::Bool), SP);
                        }
                    }
                }
            }
        }
        // (`<T as Clone>::clone(x)`: `(x).clone()` naming its trait (not an inherent `clone` of T), for x: &T, a derive's
        // clone too; x of another referent is mismatched types (`<u8 as Clone>::clone(&1u32)`))
        if let (Expr::Path(Some(qs), p), [x]) = (&**func, cargs.as_slice()) {
            let n = p.segs.len();
            // (not of a structured type holding placeholders (zustc check's last round): that is the call a where
            // clause gives, `x.clone()` of `PutBack<Fuse<I>>: Clone` (method_from_where_bound), which the method call
            // would make again, without end (itertools' MergeBy and Diff))
            let where_bound = || self.prog.any_placeholder() && self.parse_ty(qs).is_ok_and(|st| matches!(st, Ty::Struct(sid) if !self.prog.is_placeholder(sid)) && self.prog.holds_placeholder(st, 0));
            if n >= 2 && p.segs[n - 2].name == "Clone" && p.segs[n - 1].name == "clone" && p.segs[n - 2].args.is_empty() && self.lookup("Clone").is_none() && !where_bound()
                && self.trait_prefix_known(p)
            {
                // (x is `&Self` after deref coercions (`&&1u8` for `<u8 as Clone>`); Self a reference: its clone is a copy of
                // it, not its referent's clone (`<&Q as Clone>::clone(&&q)` is `&Q`))
                let mut arg = x.clone();
                if let (Ok(st), Some(xt)) = (self.parse_ty(qs), self.peek(x)) {
                    if !self.prog.has_param(st) && !self.prog.has_param(xt) && !has_hole(self.prog, st) {
                        let mut t = xt;
                        loop {
                            match t {
                                Ty::Ref(_, i) if *i == st => break,
                                Ty::Ref(_, i @ Ty::Ref(..)) => {
                                    arg = Expr::Unary("*".into(), Box::new(Expr::Paren(Box::new(arg))), Default::default());
                                    t = *i;
                                }
                                _ => return err(expr_start(x), format!("mismatched types: expected `&{}`, found `{}`", self.prog.tn(st), self.prog.tn(xt))),
                            }
                        }
                        if matches!(st, Ty::Ref(false, _)) {
                            let d = self.keep_expr(Expr::Unary("*".into(), Box::new(Expr::Paren(Box::new(arg))), Default::default()));
                            return self.expr(d, expected);
                        }
                    }
                }
                let e = self.keep_expr(mcall(Expr::Paren(Box::new(arg)), "clone", vec![]));
                self.explicit_traits.insert(e as *const Expr as usize, "Clone".to_string());
                return self.expr(e, expected);
            }
        }
        // `Into::<U>::into(x)` / `<S as Into<U>>::into(x)` (ruzstd's `<NonZeroUsize as Into<usize>>::into(x)`): `x.into()`
        // to U, the target the trait's argument names (also by std's path, `std::convert::Into::<U>::into(x)`)
        if let (Expr::Path(q, p), [x]) = (&**func, cargs.as_slice())
            && let [prefix @ .., tr, m] = p.segs.as_slice()
            && crate::program::std_convert_prefix(prefix)
            && tr.name == "Into" && m.name == "into" && m.args.is_empty()
            && let [crate::parse::GArg::Ty(u)] = tr.args.as_slice()
            && self.lookup("Into").is_none() && !self.prog.tdb.user.contains("Into")
            && let Ok(ut) = self.parse_ty(u)
            && !self.prog.has_param(ut)
            && q.as_deref().is_none_or(|q| self.parse_ty(q).is_ok_and(|qt| self.peek(x).is_none_or(|xt| xt == qt)))
        {
            // (a number to a number: std's lossless `From` only; `<u16 as Into<u8>>::into(300u16)` is E0277 as in rustc,
            // not the narrowing cast the method call would make)
            let prim = |t: Ty| t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char);
            let source = q.as_deref().and_then(|q| self.parse_ty(q).ok()).or_else(|| self.peek(x));
            if let Some(a) = source.filter(|&a| prim(a) && prim(ut))
                && !crate::program::prim_from(a, ut)
            {
                return err(SP, format!("the trait `From<{}>` is not implemented for `{}` (E0277)", self.prog.tn(a), self.prog.tn(ut)));
            }
            let e = self.keep_expr(mcall(x.clone(), "into", vec![]));
            self.explicit_traits.insert(e as *const Expr as usize, "Into".to_string());
            self.lets.insert(e as *const Expr as usize, ut);
            return self.expr(e, Some(ut));
        }
        // An explicit TryInto trait argument supplies the destination of the conversion.
        if let (Expr::Path(owner, path), [arg]) = (strip_paren(func), cargs.as_slice())
            && let [prefix @ .., trait_seg, method] = path.segs.as_slice()
            && trait_seg.name == "TryInto" && method.name == "try_into" && method.args.is_empty()
            && (prefix.is_empty() && (self.edition() >= 2021 || self.prog.use_names.contains("TryInto"))
                || matches!(prefix, [root, module]
                    if matches!(root.name.as_str(), "core" | "std") && module.name == "convert"
                        && root.args.is_empty() && module.args.is_empty()))
            && !self.prog.tdb.user.contains("TryInto")
            && let [GArg::Ty(written_target)] = trait_seg.args.as_slice()
            && let Ok(target) = self.parse_ty(written_target)
            && let Some(source) = self.peek(arg)
            && owner.as_deref().is_none_or(|ty| self.parse_ty(ty).is_ok_and(|ty| ty == source))
            // (or the program's impl, `impl TryFrom<Sign> for u8`: its `try_from`, which std's blanket TryInto of a
            // TryFrom calls, `TryInto::<u8>::try_into(sign)` / `<Sign as TryInto<u8>>::try_into(sign)`)
            // (and by its `impl From<Sign> for u8` only, std's blanket TryFrom of it, whose error is Infallible)
            // (or a slice into an array of its elements, `TryInto::<[u8; 4]>::try_into(c)` of a `c: &[u8]` (image-webp):
            // std's copying impl, as `c.try_into()` into a `[u8; 4]`)
            && let to_array = (Self::slice_to_array_ref(source, target) || self.slice_to_array_copy(source, target))
            && let user = (!(target.is_int() && source.is_int()) && !to_array)
                .then(|| self.user_conversion(target, source, "try_from", "TryFrom").map(Ok)
                    .or_else(|| self.user_conversion(target, source, "from", "From").map(Err)))
                .flatten()
            && (user.is_some() || target.is_int() && source.is_int() || to_array)
        {
            match user {
                Some(Ok(id)) => return self.call_fn(id, None, &[arg], None, expected, path.pos),
                Some(Err(_)) => if let Some(r) = self.try_into_by_user_from(arg, target) { return r },
                None => {}
            }
            if to_array {
                if let Some(result) = self.result_of(target, "TryFromSliceError") {
                    let call = self.keep_expr(mcall(arg.clone(), "try_into", vec![]));
                    self.lets.insert(call as *const Expr as usize, result);
                    return self.expr(call, Some(result));
                }
            } else if crate::program::prim_from(source, target) {
                if let Some(result) = self.result_of(target, "Infallible") {
                    let cast = if source == Ty::Bool && target.is_float() {
                        super::p2_call::from_cast(arg.clone(), Some(source), target, &self.prog.tn(target))
                    } else {
                        Expr::Cast(Box::new(arg.clone()), Box::new(written_target.clone()))
                    };
                    let call = self.keep_expr(Expr::Call(Box::new(path_expr("Ok")), vec![cast]));
                    return self.expr(call, Some(result));
                }
            } else if let Some(result) = self.result_of(target, "TryFromIntError") {
                let call = self.keep_expr(mcall(arg.clone(), "try_into", vec![]));
                self.explicit_traits.insert(call as *const Expr as usize, "TryInto".to_string());
                self.lets.insert(call as *const Expr as usize, result);
                return self.expr(call, Some(result));
            }
        }
        // `From::from(x)` to an expected type T: `T::from(x)`; `Into::into(x)`: `x.into()`
        if let (Expr::Path(None, p), [x]) = (&**func, cargs.as_slice()) {
            let n = p.segs.len();
            if n >= 2 && p.segs.iter().all(|s| s.args.is_empty()) && (n == 2 || matches!(p.segs[0].name.as_str(), "std" | "core")) {
                match (p.segs[n - 2].name.as_str(), p.segs[n - 1].name.as_str()) {
                    ("Into", "into") if self.lookup("Into").is_none() => {
                        let e = self.keep_expr(mcall(x.clone(), "into", vec![]));
                        self.explicit_traits.insert(e as *const Expr as usize, "Into".to_string());
                        // (with nothing expected, the U of the one `Into<U>` bound of the `impl Into<U>` result the
                        // argument's call has, as for `unit().into()`: `Into::into(unit());` as a statement
                        // (associated-types/issue-65934))
                        if expected.is_none() && !self.prog.opaque_return_bounds.is_empty()
                            && let Some(t) = self.opaque_conversion_target(x, "Into")
                        {
                            self.lets.insert(e as *const Expr as usize, t);
                        }
                        return self.expr(e, expected);
                    }
                    ("TryFrom", "try_from") if !self.prog.tdb.user.contains("TryFrom") => {
                        // Resolve the trait call using the result's success type and the argument's actual type.
                        if let Some(result @ Ty::Struct(rs)) = expected.or_else(|| self.peek(c))
                            && self.std_struct_name(rs) == "Result"
                            && let [target, _] = self.prog.structs[rs as usize].args.as_slice()
                            && !self.prog.has_param(*target)
                            && let Some(source) = self.peek(x).filter(|&t| !self.prog.has_param(t))
                        {
                            let key = format!("{}::try_from", self.ty_key(*target));
                            let selected = self.trait_candidate_where(&key, "TryFrom", |id| {
                                let sig = &self.prog.sigs[id as usize];
                                let mut solved = vec![None; sig.generics.len()];
                                sig.self_ty.is_some_and(|ty| self.prog.match_ty_exact(ty, *target, &mut solved))
                                    && matches!(sig.params.as_slice(), [ty] if self.prog.match_ty_exact(*ty, source, &mut solved))
                            });
                            if let Some(id) = selected {
                                return self.call_fn_mode(id, None, &[x], None, Some(result), p.pos, None, true, None, None, None);
                            }
                            if matches!(*target, Ty::Struct(_)) && self.result_of(*target, "Infallible") == Some(result)
                                && let Some(converted) = self.try_from_by_from(*target, x, true)
                            {
                                return converted;
                            }
                            if Self::slice_to_array_ref(source, *target)
                                && self.result_of(*target, "TryFromSliceError") == Some(result)
                            {
                                let ne = self.keep_expr(mcall(x.clone(), "try_into", vec![]));
                                self.lets.insert(ne as *const Expr as usize, result);
                                return self.expr(ne, Some(result));
                            }
                        }
                    }
                    ("From", "from") => {
                        let simple = |t: Ty| t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char) || matches!(t, Ty::Struct(sid) if self.prog.structs[sid as usize].base.is_none());
                        // (`<T as From<_>>::from(x)`, which takes From's impl beside an inherent `from`; T's `from` with no
                        // From impl at all (the prelude's `String::from` and the like stand for From): `T::from(x)`)
                        // (or, with nothing expected here, the type inference gave the call from a later use: `let r =
                        // From::from(v); Ok(r)` in a fn returning `Result<Input, ()>` (untrusted's read_bytes, #316))
                        let target = expected.or_else(|| self.peek(c).filter(|&t| Some(t) != self.peek(x)));
                        // (x of the type expected already: std's `impl<T> From<T> for T`, the only impl for the pair, the
                        // value itself: `From::from(f())` of a generic fn whose F::Output is `()` or `&str` here; a struct's
                        // above)
                        if let Some(t) = expected.filter(|&t| self.peek(x) == Some(t) && !self.prog.has_param(t) && !has_hole(self.prog, t))
                            && !self.prog.user_traits.contains("From")
                        {
                            return self.expr(x, Some(t));
                        }
                        // Implementations for different boxed trait objects all live under
                        // Box::from. Select a concrete impl by both ends of the conversion
                        // before trying the blanket From<T> implementations.
                        if let Some(t @ Ty::Box(Ty::Dyn(_))) = target
                            && !self.prog.user_traits.contains("From")
                            && let Some(source) = self.peek(x)
                            && let Some(id) = self.trait_candidate_where("Box::from", "From", |id| {
                                let sig = &self.prog.sigs[id as usize];
                                self.prog.is_user_fn(id) && !sig.is_generic()
                                    && sig.self_ty == Some(t) && sig.params == [source]
                            })
                        {
                            return self.call_fn(id, None, &[x], None, Some(t), p.pos);
                        }
                        if let Some(t) = target.filter(|&t| simple(t) && !self.prog.has_param(t)) {
                            if (t.is_int() || t.is_float()) && !self.prog.user_traits.contains("From") && self.peek(x) == Some(t) {
                                return self.expr_with_fixed_type(x, t);
                            }
                            let n = format!("{}::from", self.ty_key(t));
                            // (a number from a primitive is std's whatever the program's own `impl From<W> for i64`: no
                            // impl of a program's takes a primitive to a number. num-traits' `FromPrimitive::from_i64(From::from(n))`
                            // of an `i8`, in num-bigint-dig, whose dependencies bring the prelude's `From<NonZero<i64>> for i64`)
                            let prim_source = (t.is_int() || t.is_float()) && !self.prog.user_traits.contains("From")
                                && self.peek(x).is_some_and(|a| a.is_int() || a.is_float() || matches!(a, Ty::Bool | Ty::Char));
                            let src = if !prim_source && self.trait_candidate(&n, "From").is_some() {
                                Some(format!("<{} as From>::from", self.prog.tn(t)))
                            } else if (t.is_int() || t.is_float()) && self.peek(x).is_some_and(|a| a.is_int() || a.is_float() || matches!(a, Ty::Bool | Ty::Char)) {
                                // (`let b: u32 = From::from(4u16)`: a number's `from`, the widening cast; a narrowing
                                // one, `u8` from `256u16`, is E0277 as in rustc)
                                let a = self.peek(x).unwrap();
                                if !crate::program::prim_from(a, t) {
                                    return err(SP, format!("the trait `From<{}>` is not implemented for `{}` (E0277)", self.prog.tn(a), self.prog.tn(t)));
                                }
                                let cast = self.keep_expr(super::p2_call::from_cast(x.clone(), Some(a), t, &self.prog.tn(t)));
                                return self.expr(cast, expected);
                            } else if self.no_trait_method(&n) {
                                Some(format!("{}::from", self.prog.tn(t)))
                            } else {
                                None
                            };
                            if let Some(Ok(Expr::Path(q, tp))) = src.map(|s| crate::parse::parse_expr(&s)) {
                                let ne = self.keep_expr(Expr::Call(Box::new(Expr::Path(q, crate::parse::Path { call_origin: None, pos: p.pos, ..tp })), cargs.clone()));
                                return self.expr(ne, expected);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        // (`u16::from(5u32)`: a number's `from` of another primitive is the widening one only, E0277 else as in rustc)
        if let (Expr::Path(None, p), [x]) = (&**func, cargs.as_slice()) {
            if let [ts, m] = p.segs.as_slice() {
                if m.name == "from" && ts.args.is_empty() && m.args.is_empty() {
                    // (and `Self::from(x)` in an impl for a number, not a trait's default method: the number's, which
                    // prim_method_call makes the cast)
                    let self_num = ts.name == "Self" && !self.prog.sigs.get(self.root as usize).is_some_and(|s| s.trait_of.is_some());
                    let t = if self_num { self.env.self_ty } else { Ty::prim(&ts.name) };
                    if let Some(t) = t.filter(|t| t.is_int() || t.is_float()) {
                        // (a placeholder by the fn's where clause, `i32::from(a[i])` under `i32: From<T>` (zune-jpeg's
                        // un_zig_zag): that bound's `from`, not one of the number's impls (`From<NonZero<i32>>`), as
                        // `.into()` of one is (method_call))
                        if !self_num
                            && let Some(source) = self.peek(x).filter(|&a| self.prog.holds_placeholder(a, 0))
                            && self.has_structured_bound("From", t, &[source])
                            && self.insts.lock().unwrap().lenient
                        {
                            let (_, ty) = self.expr(x, Some(source))?;
                            return Ok(self.zero_of(if ty == Ty::Never { ty } else { t }));
                        }
                        if self_num
                            && self.peek_syn(strip_paren(x)).or_else(|| self.peek(x))
                                .is_some_and(|a| a.is_int() || a.is_float() || matches!(a, Ty::Bool | Ty::Char))
                        {
                            // A concrete Self in a numeric impl uses the same From lookup as its primitive name.
                            let mut concrete = p.clone();
                            let name = self.prog.tn(t);
                            concrete.segs[0].name = name.clone();
                            concrete.segs[0].text = name;
                            let call = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, concrete)), cargs.clone()));
                            return self.expr(call, expected);
                        }
                        if !self_num && !self.prog.trait_import_scopes.is_empty() {
                            self.check_numeric_from_path(p)?;
                        }
                        // (the program's own `from` of the number is one of another trait's; its `impl From<J> for f64`
                        // leaves the numbers' widening `from`)
                        // (and beside a program trait's `from` that std's From takes the path from, #318: the same
                        // widening-only check, or `u8::from(300u16)` would be a cast)
                        if (!self_num && self.prog.fn_by_p(&PPath::of(p), self.self_sid).is_none())
                            || self.trait_candidate(&format!("{}::from", self.prog.tn(t)), "From").is_some()
                            || (!self_num && self.prog.prim_from_is_std(&ts.name))
                        {
                            let source = self.peek_syn(strip_paren(x)).or_else(|| self.peek(x));
                            if let Some(a) = source.filter(|a| a.is_int() || a.is_float() || matches!(a, Ty::Bool | Ty::Char)) {
                                // (not `f32::from(3.14)`: an unsuffixed float literal falls back to f32 there, which rustc accepts;
                                // `f32::from(1f64)` is E0277)
                                if !crate::program::prim_from(a, t) && !(t == Ty::F32 && a == Ty::F64 && super::p2_call::is_float_lit(x)) {
                                    return err(SP, format!("the trait `From<{}>` is not implemented for `{}` (E0277)", self.prog.tn(a), self.prog.tn(t)));
                                }
                            }
                        }
                    }
                }
            }
        }
        if let (Expr::Path(None, p), [_]) = (&**func, cargs.as_slice())
            && let Some(path) = self.prog.qualified_cow_from(p)
        {
            let call = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, path)), cargs.clone()));
            self.copy_lets(c, call);
            return self.cow_conversion(c, call, expected);
        }
        // (`Cow::from(c)` with c a Cow, a prelude type written without its arguments: std's `impl<T> From<T> for T`, the
        // value itself, not one of the type's other `From` impls)
        if let (Expr::Path(None, p), [x]) = (&**func, cargs.as_slice()) {
            if let [ty, m] = p.segs.as_slice() {
                if m.name == "from" && ty.args.is_empty() && m.args.is_empty() {
                    let xt = self.peek(x).filter(|&t| !self.prog.has_param(t));
                    let prelude_named = |t: Ty| match t {
                        Ty::Struct(sid) => {
                            let b = self.prog.base_of(sid);
                            let n = self.prog.structs[b as usize].name.as_str();
                            self.prog.struct_item.get(b as usize).is_some_and(|&i| i >= self.prog.prelude_from)
                                && (n == ty.name || (matches!(n, "__CowStr" | "__CowOsStr") && ty.name == "Cow"))
                                && self.lookup(&ty.name).is_none()
                        }
                        _ => false,
                    };
                    if let Some(t) = xt.filter(|&t| prelude_named(t)) {
                        return self.expr(x, Some(t));
                    }
                    if !p.global && ty.name == "Cow"
                        && self.prog.struct_index.get("Cow").is_some_and(|&sid| self.std_struct_name(sid) == "Cow")
                        && xt.is_some_and(|t| match t {
                            Ty::Ref(false, Ty::Str) => true,
                            Ty::Struct(sid) | Ty::Ref(false, &Ty::Struct(sid)) => self.std_struct_name(sid) == "String",
                            _ => false,
                        })
                    {
                        let target = match expected {
                            Some(Ty::Struct(id)) if self.std_struct_name(id) == "__CowOsStr" => "__CowOsStr",
                            _ => "__CowStr",
                        };
                        if self.prog.struct_index.get(target).is_some_and(|&id| self.prog.std_method(id, "from").is_some()) {
                            let mut path = p.clone();
                            path.segs[0].name = target.into();
                            path.segs[0].text = target.into();
                            let call = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, path)), cargs.clone()));
                            return self.cow_conversion(c, call, expected);
                        }
                    }
                    // (and a struct or a reference to one that only a `Cow<'a, str>`'s `from` takes: percent-encoding's `impl From<PercentEncode<'a>>
                    // for Cow<'a, str>` beside its `From<PercentDecode<'a>> for Cow<'a, [u8]>`, tonic's
                    // `Cow::from(percent_encode(..))`)
                    if !p.global && ty.name == "Cow"
                        && let Some(source @ (Ty::Struct(_) | Ty::Ref(false, &Ty::Struct(_)))) = xt
                        && self.prog.struct_index.get("Cow").is_some_and(|&sid| self.std_struct_name(sid) == "Cow")
                    {
                        let takes = |owner: &str| {
                            let key = format!("{owner}::from");
                            let group = self.prog.overloads.get(&key).cloned().or_else(|| self.prog.index.get(&key).map(|&i| vec![i]));
                            group.is_some_and(|g| g.iter().any(|&c| {
                                let sig = &self.prog.sigs[c as usize];
                                sig.params.len() == 1 && self.prog.match_ty_exact(sig.params[0], source, &mut vec![None; sig.generics.len()])
                            }))
                        };
                        if !takes("Cow") && let Some(target) = ["__CowStr", "__CowOsStr"].into_iter().find(|&t| takes(t)) {
                            let mut path = p.clone();
                            path.segs[0].name = target.into();
                            path.segs[0].text = target.into();
                            let call = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, path)), cargs.clone()));
                            return self.expr(call, expected);
                        }
                    }
                }
            }
        }
        // `u32::try_into(x)` / `TryInto::try_into(x)` of an integer, std's TryInto with no target written: the method
        // call `x.try_into()`, to the integer the call's use gives, as for the method call: the expected `Result<T, _>`,
        // the type inference's record of the call, or the unwrap's (try_into_hint, which the unwrap's method_call sets
        // for this call as for `x.try_into()`)
        if let [x] = cargs.as_slice()
            && let Some(arg) = self.path_try_into_arg(c)
            && std::ptr::eq(arg, x)
        {
            // (`u32::try_into(5)`: the literal is a u32)
            let recv = match strip_paren(func) {
                Expr::Path(None, p) if let [owner, _] = p.segs.as_slice()
                    && let Some(t) = Ty::from_suffix(&owner.name).filter(|&t| t.is_int() && self.path_try_into_lit(t, x)) =>
                {
                    Expr::Cast(Box::new(x.clone()), Box::new(crate::parse::Ty::Path(None, path_of(&self.prog.tn(t)))))
                }
                _ => x.clone(),
            };
            let e = self.keep_expr(mcall(recv, "try_into", vec![]));
            if let Some(rt @ Ty::Struct(rs)) = expected.or_else(|| self.peek(c))
                && self.std_struct_name(rs) == "Result"
                && self.prog.structs[rs as usize].args.first().is_some_and(|t| t.is_int())
            {
                self.lets.insert(e as *const Expr as usize, rt);
            }
            self.explicit_traits.insert(e as *const Expr as usize, "TryInto".to_string());
            return self.expr(e, expected);
        }
        // `i32::try_from(x)` (an integer type): `x.try_into()` to that type; not of a value of another type with the
        // program's `impl TryFrom<J> for u32`, which is called as written
        if let (Expr::Path(None, p), [x]) = (&**func, cargs.as_slice()) {
            let n = p.segs.len();
            if (n == 2 || n == 3) && p.segs[n - 1].name == "try_from" {
                // Owned slice-to-array TryFrom preserves the allocation.
                // The Err payload is the original slice owner.
                if let Some(target) = self.path_owner_ty(p)
                    && let Some(source) = self.peek(x)
                {
                    let owner = |ty| match ty {
                        Ty::Box(inner) => Some((None, *inner)),
                        _ => self.prog.rc_receiver(ty).map(|(base, t)| (Some(base), t)),
                    };
                    if let (Some((to, Ty::Array(a, n))), Some((from, Ty::Slice(b)))) = (owner(target), owner(source))
                        && to == from && a == b
                        && let Some(&result) = self.prog.struct_index.get("Result")
                    {
                        let rs = self.prog.instantiate(result, vec![target, source])?;
                        return self.owned_slice_try_into(x, rs, n);
                    }
                }
                if let Some(target) = self.path_owner_ty(p)
                    && let Some(converted) = self.try_from_by_from(target, x, false)
                {
                    return converted;
                }
                // An impl for a primitive may call a different TryFrom impl imported from another crate.
                if n == 2 && p.segs[0].name == "Self" && p.segs[1].args.is_empty() && self.callee(func).is_none()
                    && let Some(target) = self.env.self_ty.filter(|ty| ty.is_int())
                    && let Some(source) = self.peek(x).filter(|&ty| !self.prog.has_param(ty))
                    && self.prog.std_try_into_via_try_from(source, target).is_some()
                    && let Ok(Expr::Path(owner, mut path)) = crate::parse::parse_expr_at(
                        &format!("<{} as TryFrom<{}>>::try_from", self.prog.tn(target), self.prog.tn(source)), p.pos)
                {
                    path.call_origin = p.call_origin;
                    let call = self.keep_expr(Expr::Call(Box::new(Expr::Path(owner, path)), vec![x.clone()]));
                    return self.expr(call, expected);
                }
                // (`Self::Value::try_from(x)` / `T::A::try_from(x)`: the integer type the associated type is here,
                // serde's `int_to_int!` visitors)
                // (and `T::try_from(x)` of a concrete instance of a generic fn, `fn f<T: TryFrom<u8>>` with T = u16: the
                // integer type T is here)
                let instance_param = n == 2 && self.concrete_generic_inst && p.segs[0].args.is_empty()
                    && self.prog.sigs.get(self.root as usize).is_some_and(|sig| sig.generics.iter().any(|(g, _)| *g == p.segs[0].name));
                let t = if n == 2 && p.segs[0].name == "Self" && self.callee(func).is_none() {
                    self.path_self_ty(p)
                } else if instance_param {
                    self.env.params.iter().find(|(g, _)| *g == p.segs[0].name).map(|g| g.1)
                } else if n == 2 {
                    Ty::from_suffix(&p.segs[0].name)
                } else {
                    self.assoc_prefix_int(p)
                };
                if t == Some(Ty::Char) && p.segs[0].name == "Self"
                    && self.peek(x).is_some_and(|ty| matches!(ty, Ty::U8 | Ty::U32))
                    && self.prog.index.contains_key("__exr_char_try_from")
                {
                    let e = self.keep_expr(Expr::Call(Box::new(path_expr("__exr_char_try_from")), vec![x.clone()]));
                    return self.expr(e, expected);
                }
                let own = |t: Ty| {
                    self.trait_candidate(&format!("{}::try_from", self.prog.tn(t)), "TryFrom").is_some()
                        && !self.peek(x).is_some_and(|a| a.is_int() || a.is_float() || matches!(a, Ty::Bool | Ty::Char))
                };
                // (`f64::try_from(3u8)` / `f32::try_from(true)`: std's blanket TryFrom of a lossless From, never an error)
                let float = t.or_else(|| if n == 2 { Ty::prim(&p.segs[0].name) } else { None });
                if let Some(t) = float.filter(|&t| t.is_float() && !own(t))
                    && let Some(source) = self.peek(x).filter(|&source| source != t && crate::program::prim_from(source, t))
                    && let Some(rt) = self.result_of(t, "Infallible")
                {
                    let cast = super::p2_call::from_cast(x.clone(), Some(source), t, &self.prog.tn(t));
                    let ok = self.keep_expr(Expr::Call(Box::new(path_expr("Ok")), vec![cast]));
                    return self.expr(ok, Some(rt));
                }
                if let Some(t) = t.filter(|&t| t.is_int() && !own(t)) {
                    // (and `i64::try_from(true)`, of a bool, which has no `try_into` of its own)
                    if (n == 2 && (p.segs[0].name == "Self" || instance_param) || self.peek(x) == Some(Ty::Bool))
                        && let Some(source) = self.peek(x).filter(|&source| crate::program::prim_from(source, t))
                        && let Some(rt) = self.result_of(t, "Infallible")
                    {
                        let cast = super::p2_call::from_cast(x.clone(), Some(source), t, &self.prog.tn(t));
                        let ok = self.keep_expr(Expr::Call(Box::new(path_expr("Ok")), vec![cast]));
                        return self.expr(ok, Some(rt));
                    }
                    if let Some(rt) = self.result_of(t, "TryFromIntError") {
                        let e = self.keep_expr(mcall(x.clone(), "try_into", vec![]));
                        self.try_into_hint = Some(t);
                        return self.expr(e, Some(rt));
                    }
                }
            }
        }
        // Qualified TryFrom uses the written source type. Lower reflexive
        // conversions whose identity can be established without regions.
        if let [arg] = cargs.as_slice()
            && let Some((owner, source)) = self.qualified_try_from_types(func)
            && let (Ok(target), Ok(source)) = (self.parse_ty(owner), self.parse_ty(source))
            && self.prog.std_reflexive_try_error(target, "TryFrom", &[source]).is_some()
            && super::regionck::count(self.prog, target, 0) == Some(0)
            && let Some(result) = self.result_of(target, "Infallible")
        {
            let ok = self.keep_expr(Expr::Call(Box::new(path_expr("Ok")), vec![arg.clone()]));
            return self.expr(ok, Some(result));
        }
        // An explicit TryFrom<U> must name the source actually being converted.
        // A bare <S>::try_from can also resolve to an inherent function.
        if let (Expr::Path(Some(owner), path), [arg]) = (strip_paren(func), cargs.as_slice())
            && let [prefix @ .., method] = path.segs.as_slice()
            && method.name == "try_from" && method.args.is_empty()
            && (prefix.is_empty() || matches!(prefix, [tr] if tr.name == "TryFrom" && (tr.args.is_empty()
                || matches!(tr.args.as_slice(), [GArg::Ty(ty)] if self.parse_ty(ty).is_ok_and(|t| self.peek(arg) == Some(t))))))
            && let Ok(target) = self.parse_ty(owner)
            && let Some(converted) = self.try_from_by_from(target, arg, !prefix.is_empty())
        {
            return converted;
        }
        // The standard reflexive conversion accepts a reference of the exact target type.
        if let (Expr::Path(Some(owner), path), [arg]) = (strip_paren(func), cargs.as_slice())
            && let [method] = path.segs.as_slice()
            && method.name == "try_from" && method.args.is_empty()
            && !self.prog.user_traits.contains("TryFrom")
            && (self.edition() >= 2021 || self.prog.use_names.contains("TryFrom"))
            && let Ok(target @ Ty::Ref(..)) = self.parse_ty(owner)
            && self.peek(arg) == Some(target)
            && self.callee(func).is_none()
            && let Some(result) = self.result_of(target, "Infallible")
        {
            let ok = self.keep_expr(Expr::Call(Box::new(path_expr("Ok")), vec![arg.clone()]));
            return self.expr(ok, Some(result));
        }
        // (#144: `Tr::m(&&s)` of an impl for references to a type parameter: Self is `&S` as the argument has it, no
        // autoderef, which the method call the rewrite below makes would do)
        if !self.prog.ref_dispatch.is_empty() || self.prog.has_ref_impls() {
            if let Some(r) = self.ref_impl_ufcs(c, expected)? {
                return Ok(r);
            }
        }
        // Resolve a standard Borrow impl before a trait path turns into an autoderef method call.
        if let (Expr::Path(None, path), [receiver]) = (&**func, cargs.as_slice())
            && let [owner, method] = path.segs.as_slice()
            && owner.name == "Borrow" && method.name == "borrow" && owner.args.is_empty() && method.args.is_empty()
            && !self.prog.user_traits.iter().any(|t| t.rsplit("::").next() == Some("Borrow"))
            && let Some((lowered, _)) = self.borrow_rewrite(receiver, expected, true, None)
        {
            let lowered = self.keep_expr(lowered);
            return self.lower_borrow(lowered, c, expected);
        }
        if let (Expr::Path(None, path), [receiver]) = (&**func, cargs.as_slice())
            && let [prefix @ .., owner, method] = path.segs.as_slice()
            && owner.name == "Borrow" && method.name == "borrow" && method.args.is_empty()
            && let [GArg::Ty(target)] = owner.args.as_slice()
            && match prefix {
                [] => {
                    let (line, column) = self.origin.scope_pos(path.pos);
                    let at = self.prog.trait_import_position(line, column.saturating_sub(1));
                    !path.global && self.prog.borrow_name_scopes.iter().rev().find(|&&(lo, hi, _)| lo <= at && at < hi)
                        .is_some_and(|(_, _, imports)| !imports.is_empty())
                        && !self.prog.user_traits.iter().any(|t| t.rsplit("::").next() == Some("Borrow"))
                }
                [root, module] => matches!(root.name.as_str(), "core" | "std") && root.args.is_empty()
                    && module.name == "borrow" && module.args.is_empty(),
                _ => false,
            }
            && self.callee(func).is_none_or(|(id, _)| {
                self.prog.item_of[id as usize].is_none_or(|item| item >= self.prog.prelude_from)
            })
            && let Some((lowered, _)) = self.borrow_std_ufcs(receiver, self.parse_ty(target)?)
        {
            let lowered = self.keep_expr(lowered);
            return self.lower_borrow(lowered, c, expected);
        }
        // A standard trait path uses the argument's referent as Self. In
        // particular, a Clone wrapper owns another wrapper even if it derefs
        // to a slice whose owned type is Vec.
        if let (Expr::Path(None, path), [argument]) = (&**func, cargs.as_slice())
            && self.prog.std_to_owned_path(path)
            && let Some(&clone) = self.prog.index.get("__exr_to_owned_clone")
            && self.peek(argument).and_then(|ty| self.prog.to_owned_clone_target(ty)).is_some()
        {
            return self.call_fn(clone, None, &[argument], None, expected, path.pos);
        }
        // (`char::from(sign)` of a value of the program's type: its `impl From<Sign> for char` (fraction), as
        // `.into()` to a char takes it, and so `char::try_from(sign)` its `impl TryFrom<Sign> for char`. std's
        // `char::from` and `char::try_from`, the path's own reading, are of a u8 and of a u32)
        if let (Expr::Path(None, path), [argument]) = (&**func, cargs.as_slice())
            && let [owner, member] = path.segs.as_slice()
            && owner.name == "char" && owner.args.is_empty() && member.args.is_empty()
            && let Some(tr) = match member.name.as_str() { "from" => Some("From"), "try_from" => Some("TryFrom"), _ => None }
            && let Some(source) = self.peek(argument).filter(|t| !t.is_int())
        {
            if let Some(id) = self.user_conversion(Ty::Char, source, &member.name, tr) {
                return self.call_fn(id, None, &[argument], None, expected, path.pos);
            }
            // (`char::try_from(sign)` of the program's `impl From<Sign> for char` only: std's blanket TryFrom of it)
            if tr == "TryFrom" && self.user_conversion(Ty::Char, source, "from", "From").is_some()
                && let Some(r) = self.try_into_by_user_from(argument, Ty::Char)
            {
                return r;
            }
        }
        if let Some(e) = self.prim_method_call(c) {
            // The written scalar type supplies the argument of a by-value byte conversion.
            if let (Expr::Path(None, path), Expr::MethodCall(_, method, ..)) = (&**func, &e)
                && matches!(method.as_str(), "to_le_bytes" | "to_be_bytes" | "to_ne_bytes")
                && let [owner, member] = path.segs.as_slice()
                && let Some(ty) = if owner.name == "Self" { self.env.self_ty } else { Ty::prim(&owner.name) }
                && (ty.is_int() || ty.is_float())
            {
                if !member.args.is_empty() {
                    return err(path.pos, "byte conversion takes no generic arguments (E0107)");
                }
                let [arg] = cargs.as_slice() else {
                    return err(path.pos, format!("expected 1 argument, found {} (E0061)", cargs.len()));
                };
                let (value, actual) = self.expr_with_fixed_type(arg, ty)?;
                self.same(expr_start(arg), actual, ty)?;
                return Ok(match value {
                    Some(value) => self.scalar_to_bytes(value, ty, method == "to_be_bytes"),
                    None => (None, Ty::Never),
                });
            }
            // (`u8::reverse_bits(a)` of a `u16` or a `&u8` a: the written number type is the receiver's, E0308, where the
            // method call would take any number's method of the name. A by-value method's; an integer literal's value
            // is of the written type, as the type inference makes it)
            if let (Expr::Path(None, path), Expr::MethodCall(_, method, ..)) = (&**func, &e)
                && let [owner, _] = path.segs.as_slice()
                && owner.args.is_empty()
                && let Some(ty) = Ty::prim(&owner.name).filter(|t| t.is_int() || t.is_float())
                && !method.starts_with("is_ascii")
                && !matches!(method.as_str(), "to_ascii_uppercase" | "to_ascii_lowercase" | "eq_ignore_ascii_case" | "total_cmp" | "try_into")
                && crate::acg::p8_misc::prim_builtin(ty, method)
                && let [arg, ..] = cargs.as_slice()
                && !matches!(strip_paren(arg), Expr::Lit(..))
                && let Some(actual) = self.peek(arg)
                && actual != ty
                && match actual {
                    Ty::Ref(_, inner) => inner.is_int() || inner.is_float(),
                    _ => actual.is_int() || actual.is_float(),
                }
            {
                self.same(expr_start(arg), actual, ty)?;
            }
            let e = self.keep_expr(e);
            // (`Ord::cmp(&a, &b)` beside another method of the name: std's trait's)
            if let (Expr::Path(None, p), Expr::MethodCall(..)) = (&**func, e) && let [.., tr, method] = p.segs.as_slice() {
                self.keep_ufcs_to_std(e, &tr.name, &method.name);
            }
            // (`crate::a::M::m(&x)`: the trait the path names, which a trait in scope must not replace)
            if let (Expr::Path(None, p), Expr::MethodCall(..)) = (&**func, e) {
                let pp = crate::program::PPath::of(p);
                let q = self.prog.strip_mods_p(&pp).unwrap_or(pp);
                if q.segs.len() == 2 && self.prog.traits.contains_key(&q.segs[0].name) {
                    self.explicit_traits.insert(e as *const Expr as usize, q.segs[0].name.clone());
                }
            }
            return self.expr(e, expected);
        }
        // (`MyTrait::use_self(val)` of a trait's default method, with val a trait object: the method call with the
        // trait named, so the impl for the object (`impl MyTrait for dyn Obj {}`, for `dyn Obj + 'static`) is the one
        // called, as in a module, where the path names the default itself)
        if let (Expr::Path(None, p), Some(first)) = (&**func, cargs.first()) {
            if p.segs.len() == 2 && !p.global && p.segs[0].args.is_empty() {
                if let Some(id) = self.prog.fn_by_p(&PPath::of(p), self.self_sid) {
                    let s = &self.prog.sigs[id as usize];
                    let tk = self.prog.names[id as usize].rsplit_once("::").map(|(t, _)| t.to_string()).filter(|t| self.prog.traits.contains_key(t));
                    // (of the receiver's form: a `&self` method takes `&dyn Tr`, not a Box by value (E0308 then))
                    let obj = matches!((s.params.first(), self.peek(first)), (Some(Ty::Ref(..)), Some(Ty::Ref(_, Ty::Dyn(_)))) | (Some(Ty::Box(_)), Some(Ty::Box(Ty::Dyn(_)))));
                    if let (Some(tk), true, true, true) = (tk, s.has_self, s.has_body, obj) {
                        let span = crate::parse::Span { start: p.pos, at: p.pos };
                        let recv = first.clone();
                        let m = Expr::MethodCall(Box::new(Expr::Paren(Box::new(recv))), p.segs[1].name.clone(), p.segs[1].args.clone(), cargs[1..].to_vec(), span);
                        let m = self.keep_expr(m);
                        self.explicit_traits.insert(m as *const Expr as usize, tk);
                        return self.expr(m, expected);
                    }
                }
            }
        }
        // (`<[u8] as PartialOrd<[u8]>>::partial_cmp(a, b)` / `<str as fmt::Display>::fmt(s, f)`: a std trait's method
        // of a type with no impl of it in the program (a builtin one): the method call on the first argument as a
        // `&Q` (`let __q: &Q = a; __q.m(b)`), so it is Q's, not that of a type the argument derefs from (bytes' `Bytes`
        // calls `[u8]`'s in its own `partial_cmp`) (#265)
        if let (Expr::Path(Some(q), p), Some(first)) = (&**func, cargs.first()) {
            // Use the canonical standard trait path when the caller's where clause supplies the shift RHS.
            if let [tr, method] = p.segs.as_slice()
                && tr.name == "Shl" && method.name == "shl" && method.args.is_empty()
                && let [_, second] = cargs.as_slice()
                && self.prog.fn_preds.contains_key(&self.root)
                && !self.prog.user_traits.iter().any(|name| name.rsplit("::").next() == Some("Shl"))
                && let [GArg::Ty(rhs_syntax)] = tr.args.as_slice()
                && let (Ok(lhs), Ok(rhs)) = (self.parse_ty(q), self.parse_ty(rhs_syntax))
                && self.has_structured_bound("Shl", lhs, &[rhs])
            {
                let names = SHIFT_OPERANDS;
                let pattern = Pat::Tuple(names.iter().map(|&name| Pat::Ident(false, false, name.into(), None)).collect());
                let types = crate::parse::Ty::Tuple(vec![(**q).clone(), rhs_syntax.clone()]);
                let values = Expr::Tuple(vec![first.clone(), second.clone()]);
                let binding = Stmt::Let(pattern, Some(types), Some(values), None, Default::default());
                let mut path = p.clone();
                path.segs.splice(..0, path_of("core").segs.into_iter().chain(path_of("ops").segs));
                let call = Expr::Call(Box::new(Expr::Path(Some(q.clone()), path)), names.into_iter().map(path_expr).collect());
                let block = self.keep_expr(Expr::Block(None, false, Block { stmts: vec![binding, Stmt::Expr(call, false)], spos: Default::default() }));
                return self.expr(block, expected);
            }
            if let Some(e) = self.builtin_ufcs(q, p, first, &cargs[1..]) {
                // The qualified trait argument selects the conversion before
                // the enclosing expression can constrain the result (#2272).
                let target = if let [.., tr, method] = p.segs.as_slice()
                    && let [crate::parse::GArg::Ty(ty)] = tr.args.as_slice()
                    && matches!((tr.name.as_str(), method.name.as_str()), ("AsRef", "as_ref") | ("AsMut", "as_mut") | ("Borrow", "borrow"))
                {
                    Some(Ty::Ref(tr.name == "AsMut", crate::types::intern(self.parse_ty(ty)?)))
                } else { expected };
                let e = self.keep_expr(e);
                if let [.., tr, method] = p.segs.as_slice() { self.keep_ufcs_to_std(e, &tr.name, &method.name); }
                return self.expr(e, target);
            }
            if let Some(e) = self.dyn_ufcs(q, p, first, &cargs[1..])? {
                return self.expr(e, expected);
            }
        }
        // (`T::read(t, b)` of a `T: Read + ?Sized` that is `dyn Read` in this instance: the object's method, as `<T as
        // Read>::read(t, b)` is (std's `impl<R: Read + ?Sized> Read for &mut R`, whose `R::read(&mut **self, out)` an
        // `R = dyn Read` reaches: ureq's `v.read(buf)` of a `v: &mut &mut dyn Read`))
        if let (Expr::Path(None, p), Some(first)) = (&**func, cargs.first())
            && let [ty, m] = p.segs.as_slice()
            && !p.global && ty.args.is_empty() && ty.fn_args.is_none()
            && self.prog.sigs.get(self.root as usize).is_some_and(|sg| sg.generics.iter().any(|g| g.0 == ty.name))
        {
            let q = crate::parse::Ty::Path(None, Path { call_origin: None, global: false, segs: vec![ty.clone()], pos: p.pos });
            if let Ok(Ty::Dyn(object)) = self.parse_ty(&q)
                && let Some(principal) = crate::types::dyn_autos(object).0.split('<').next().map(str::trim)
                // A path on a type parameter can name another bound, such as
                // Q::equivalent when Q is dyn Key. Only redirect methods of
                // the object itself. Built-in traits may lack declarations.
                && (!self.prog.user_traits.contains(principal) || self.prog.dyn_methods(principal).into_iter().any(|id| {
                    self.prog.sigs[id as usize].has_self && self.prog.names[id as usize].path_tail() == Some(m.name.as_str())
                }))
            {
                let principal = principal.to_string();
                let tr = crate::parse::Seg { name: principal.clone(), args: vec![], fn_args: None, text: principal };
                let qp = Path { call_origin: p.call_origin, global: false, segs: vec![tr, m.clone()], pos: p.pos };
                if let Some(e) = self.dyn_ufcs(&q, &qp, first, &cargs[1..])? {
                    return self.expr(e, expected);
                }
            }
        }
        // Route `str::method(s)` and `core::primitive::str::method(s)` through the same primitive receiver lookup.
        if let (Expr::Path(None, p), Some(first)) = (&**func, cargs.first()) {
            let segments = match p.segs.as_slice() {
                [root, module, ty, _] if ty.name == "str" && matches!(root.name.as_str(), "core" | "std")
                    && module.name == "primitive" && root.args.is_empty() && module.args.is_empty() => &p.segs[2..],
                segments if !p.global => segments,
                _ => &[],
            };
            if let [ty, m] = segments {
                // (and an alias of str's, `OsStr::len(s)`, where no fn of the path's is: str's method)
                if ty.args.is_empty() && !m.name.starts_with("from_")
                    && (ty.name == "str" || self.prog.str_alias_method(&ty.name, &m.name) && self.callee(func).is_none())
                {
                    let receiver = self.peek(first);
                    // (or a trait's method of the name beside std's own one of str's, as in builtin_ufcs)
                    let trait_callee = |s: &FnSig| (s.trait_of.is_some() || s.impl_trait.is_some()) && crate::program::Program::std_inherent(Ty::Str, &m.name);
                    if matches!(receiver, Some(Ty::Ref(..))) && self.callee(func).is_none_or(|(_, s)| trait_callee(s)) {
                        let q = crate::parse::Ty::Path(None, Path { call_origin: None, global: false, segs: vec![ty.clone()], pos: p.pos });
                        let mp = Path { call_origin: None, global: false, segs: vec![m.clone()], pos: p.pos };
                        if let Some(e) = self.builtin_ufcs(&q, &mp, first, &cargs[1..]) {
                            let e = self.keep_expr(e);
                            return self.expr(e, expected);
                        }
                    }
                    if matches!(m.name.as_str(), "into_string" | "into_boxed_bytes") && cargs.len() == 1 && matches!(receiver, Some(Ty::Box(Ty::Str)))
                        && self.callee(func).is_none()
                    {
                        let e = self.keep_expr(Expr::MethodCall(Box::new(first.clone()), m.name.clone(), vec![], vec![], crate::parse::Span { start: p.pos, at: p.pos }));
                        return self.expr(e, expected);
                    }
                }
            }
        }
        // A formatting method named through its generic type can get its type arguments
        // from the receiver after dereferencing it, as in `Slice::fmt(self, formatter)`.
        if let (Expr::Path(None, path), [first, formatter]) = (&**func, cargs.as_slice())
            && let [owner, method] = path.segs.as_slice()
            && !path.global && owner.args.is_empty() && method.args.is_empty() && method.name == "fmt"
            && let Some(&base) = self.prog.struct_index.get(&owner.name)
            && self.callee(func).is_none()
            && let Some(Ty::Ref(_, receiver)) = self.peek(first)
        {
            let mut target = *receiver;
            for _ in 0..8 {
                let Ty::Struct(sid) = target else { break };
                if self.prog.base_of(sid) == base {
                    if let Some(trait_name) = self.fmt_trait_for_type(target, path.pos, false)?
                        && let Some(id) = self.trait_candidate_where(&format!("{}::<{trait_name}>::fmt", owner.name),
                            trait_name, |id| self.self_fits(id, target) && self.prog.impl_bounds_hold(id, target))
                    {
                        self.seg_self = Some(target);
                        return self.call_fn(id, None, &[first, formatter], None, expected, path.pos);
                    }
                    break;
                }
                let Some(dereferenced) = self.deref_target(sid) else { break };
                target = dereferenced;
            }
        }
        if let (Expr::Path(None, p), Some(first)) = (&**func, cargs.first()) {
            if let Some(e) = self.derived_ufcs(func, p, first, &cargs[1..]) {
                let e = self.keep_expr(e);
                return self.expr(e, expected);
            }
        }
        // `Trait::method(x, args)` (`Clone::clone(&s)`, `Add::add(a, b)`): the method call `x.method(args)`
        if let (Expr::Path(None, p), Some(first)) = (&**func, cargs.first()) {
            let known = matches!(
                p.segs[0].name.as_str(),
                "Clone" | "ToString" | "Add" | "Sub" | "Mul" | "Div" | "Rem" | "Neg" | "Not" | "BitAnd" | "BitOr" | "BitXor" | "Shl"
                    | "Shr" | "PartialEq" | "PartialOrd" | "Ord" | "Iterator" | "IntoIterator" | "Into" | "AsRef" | "AsMut" | "Hash"
                    | "Deref" | "DerefMut" | "Borrow" | "ToOwned" | "AddAssign" | "SubAssign" | "MulAssign" | "DivAssign" | "Index"
                    | "Drop" | "Fn" | "FnMut" | "FnOnce" | "Debug" | "Display"
            ) || p.segs.len() == 2 && self.prog.std_path_beside_namesake(&p.segs[0].name, &p.segs[1].name);
            // (a user trait only when the path names no function itself: itoa's `Unsigned::fmt(x, buf)` does)
            let direct = self.prog.fn_by_p(&PPath::of(p), self.self_sid);
            // (`Foo::<i32>::get`: with arguments, the first segment is the trait, not a module)
            // (not a type parameter's path named as a trait is, `Error::append(input, k, e)` of nom's `impl<Input,
            // Error: ParseError<Input>, ..>` beside std's `Error` trait: the parameter's, by its bounds, as
            // prim_method_call leaves it)
            let user = self.prog.traits.contains_key(&p.segs[0].name) && (direct.is_none() || !p.segs[0].args.is_empty())
                && !(p.segs.len() == 2 && self.names_type_param(&p.segs[0].name));
            // (`Foo::<i32>::get(&x)`: the trait's arguments pick its impl; with one impl of the trait, it is that one)
            let targs_ok = p.segs[0].args.is_empty() || (user && !self.prog.impls_differ_in_arguments(&p.segs[0].name));
            // (nor under a `where Self: Tr<T>` of a trait whose impls differ in its arguments: path_call_by_self_bound)
            let by_args = user && p.segs.len() == 2 && self.path_call_by_self_bound(&p.segs[0].name, &p.segs[1].name);
            if !p.global && p.segs.len() == 2 && targs_ok && (known || user) && !by_args
                && !self.prog.struct_index.contains_key(&p.segs[0].name)
                && direct.is_none_or(|id| self.prog.sigs[id as usize].has_self)
            {
                let span = crate::parse::Span { start: p.pos, at: p.pos };
                // (an operator: the expression `a + b`, which also covers primitive types)
                let op = match (p.segs[0].name.as_str(), p.segs[1].name.as_str(), cargs.len()) {
                    ("Add", "add", 2) => Some("+"),
                    ("Sub", "sub", 2) => Some("-"),
                    ("Mul", "mul", 2) => Some("*"),
                    ("Div", "div", 2) => Some("/"),
                    ("Rem", "rem", 2) => Some("%"),
                    ("BitAnd", "bitand", 2) => Some("&"),
                    ("BitOr", "bitor", 2) => Some("|"),
                    ("BitXor", "bitxor", 2) => Some("^"),
                    ("Shl", "shl", 2) => Some("<<"),
                    ("Shr", "shr", 2) => Some(">>"),
                    _ => None,
                };
                if let Some(op) = op {
                    let b = Expr::Binary(op.to_string(), Box::new(Expr::Paren(Box::new(cargs[0].clone()))), Box::new(Expr::Paren(Box::new(cargs[1].clone()))), span);
                    let b = self.keep_expr(b);
                    return self.expr(b, expected);
                }
                if let (("Neg", "neg") | ("Not", "not"), 1) = ((p.segs[0].name.as_str(), p.segs[1].name.as_str()), cargs.len()) {
                    let o = if p.segs[0].name == "Neg" { "-" } else { "!" };
                    let u = Expr::Unary(o.to_string(), Box::new(Expr::Paren(Box::new(cargs[0].clone()))), span);
                    let u = self.keep_expr(u);
                    return self.expr(u, expected);
                }
                // (a method that takes `self` by value of the reference itself: `IntoIterator::into_iter(&mut w)` is
                // `(&mut w).into_iter()`, Self = `&mut Vec<T>`, whose items are `&mut T`)
                let recv = match first {
                    Expr::Ref(_, x) if !self.trait_self_by_value(&p.segs[0].name, &p.segs[1].name) => (**x).clone(),
                    x => x.clone(),
                };
                let m = Expr::MethodCall(Box::new(Expr::Paren(Box::new(recv))), p.segs[1].name.clone(), p.segs[1].args.clone(), cargs[1..].to_vec(), span);
                let m = self.keep_expr(m);
                // (`Borrow::borrow(&s)` of std's Borrow (not a trait of the program's of that name): in scope as the path
                // names it, whatever is imported: std's impls (borrow_rewrite))
                if let Expr::MethodCall(r, ..) = m {
                    if p.segs[0].name == "Borrow" && p.segs[1].name == "borrow" && cargs.len() == 1 && !self.prog.user_traits.iter().any(|t| t.rsplit("::").next() == Some("Borrow")) {
                        if let Some((ne, _)) = self.borrow_rewrite(r, expected, true, None) {
                            let ne = self.keep_expr(ne);
                            return self.lower_borrow(ne, c, expected);
                        }
                    }
                }
                // (`Foo::tag(&s)`: the trait's method, not an inherent `tag` of the receiver's type; also std's
                // `Deref::deref(&w)` / `DerefMut::deref_mut(&mut w)` of a type with an inherent one of that name)
                let deref = matches!((p.segs[0].name.as_str(), p.segs[1].name.as_str()), ("Deref", "deref") | ("DerefMut", "deref_mut"))
                    && !self.prog.user_traits.iter().any(|t| t.rsplit("::").next() == Some(p.segs[0].name.as_str()));
                // (and of any other of std's traits where a type has another method of the name)
                if user || deref || p.segs[0].name == "Hash" && p.segs[1].name == "hash"
                    || p.segs[0].name == "IntoIterator" && p.segs[1].name == "into_iter"
                    || self.prog.std_path_beside_namesake(&p.segs[0].name, &p.segs[1].name)
                {
                    self.explicit_traits.insert(m as *const Expr as usize, p.segs[0].name.clone());
                }
                let r = self.expr(m, expected);
                // (the call's tree is the method call's: `X::m(x)` of an `impl X for u8` borrows x as `x.m()` does)
                self.rg_alias_call(m, c);
                return r;
            }
        }
        if let Expr::Path(_, p) = &**func {
            self.rg_written_on(p);
            if let Some((sid, vi)) = self.prog.variant_by_p(&PPath::of(p), self.self_sid) {
                let v = &self.prog.structs[sid as usize].variants[vi];
                if v.kind == crate::types::VariantKind::Unit && self.prog.has_deref(sid)
                    && let Some(result) = self.call_unit_variant(sid, vi, cargs, p.pos, expected)?
                {
                    return Ok(result);
                }
                if v.kind != crate::types::VariantKind::Tuple || v.fields.len() != cargs.len() {
                    return err(SP, format!("variant `{}` takes {} fields", v.name, v.fields.len()));
                }
                self.lifetime_arity(sid, p, "enum")?;
                self.variant_targs_allowed(p, "tuple variant")?;
                let args: Vec<(usize, &Expr)> = cargs.iter().enumerate().collect();
                // (`Ok::<_, ()>(1)` / `Some::<u8>(3)`: the turbofish gives the type arguments it names)
                if let Some(ta) = p.segs.iter().rev().find_map(|s| if s.args.is_empty() { None } else { Some(&s.args) }) {
                    let ts: Vec<Option<Ty>> = ta
                        .iter()
                        .filter_map(|a| match a {
                            GArg::Ty(crate::parse::Ty::Infer) => Some(None),
                            GArg::Ty(t) => Some(self.parse_ty(t).ok().filter(|&t| !has_hole(self.prog, t))),
                            _ => None,
                        })
                        .collect();
                    if ts.len() == self.prog.structs[self.prog.base_of(sid) as usize].generics.len() {
                        // (`let y: Option<u16> = Some::<u8>(1)`: the turbofish against the expected instance. Not Cow's,
                        // as of a unit variant)
                        if self.prog.struct_index.get("Cow") != Some(&self.prog.base_of(sid)) {
                            self.turbofish_vs_expected(sid, &ts, expected)?;
                        }
                        self.adt_targs = Some(ts);
                    }
                }
                let expected = expected.or_else(|| {
                    let path_cow = Ty::Struct(self.prog.path_cow_constructor(sid)?);
                    self.peek(c).filter(|&ty| ty == path_cow)
                });
                let r = self.variant_value(sid, vi, &args, expected);
                self.rg_took_call(c);
                self.rg_written_ctor(c, p);
                return r;
            }
            // Building a tuple struct `P(1, 2)`
            // (`U::<u8>(7)` / `Foo::<3>([1, 2, 3])`: the struct without the turbofish, which gives its type arguments)
            let (pp, targs) = self.turbofish_split(p);
            if let Some(sid) = self.prog.struct_by_p(&pp, self.self_sid) {
                if self.lookup(&p.segs[0].name).is_none() && self.prog.fn_by_p(&pp, self.self_sid).is_none() {
                    if self.user_code && p.pos.line != 0 && self.prog.unit_structs.contains(&self.prog.structs[self.prog.base_of(sid) as usize].name) {
                        let ty = Ty::Struct(sid);
                        if self.prog.implements(ty, "Deref") {
                            let span = crate::parse::Span { start: p.pos, at: p.pos };
                            let callee = Expr::Unary("*".to_string(), func.clone(), span);
                            let call = self.keep_expr(Expr::Call(Box::new(callee), cargs.clone()));
                            return self.call_value(call, expected);
                        }
                        return err(p.pos, format!("expected function, found unit struct `{}` {}", self.prog.tn(ty), super::RIGID_CALLABLE));
                    }
                    let n = self.prog.structs[sid as usize].fields.len();
                    if n != cargs.len() {
                        return err(SP, format!("this struct takes {n} fields"));
                    }
                    self.lifetime_arity(sid, p, "struct")?;
                    if let Some(args) = targs {
                        let ts = self.turbofish_targs(sid, args)?;
                        // (`let x: S<u16> = S::<u8>(1u16)`: the turbofish against the expected instance)
                        self.turbofish_vs_expected(sid, &ts, expected)?;
                        self.adt_targs = Some(ts);
                    }
                    let args: Vec<(usize, &Expr)> = cargs.iter().enumerate().collect();
                    let r = self.adt_value(sid, None, &args, expected, SP, None, None);
                    if let Ok((_, t)) = &r {
                        if self.user_code && !self.prog.adt_signature_bounds.is_empty() {
                            self.fn_items_for_adt_bounds(*t, None, &args)?;
                        }
                        self.rg_ctor(c, *t, &args);
                        self.rg_written_ctor(c, p);
                    }
                    return r;
                }
            }
        }
        // (`String::from(b)` of a `Box<str>` (syn's lit.rs): its bytes back as a String, the prelude's
        // `__exr_boxstr_into_string`, as `b.into_string()` is)
        if let (Expr::Path(None, p), [arg]) = (&**func, cargs.as_slice()) {
            if p.segs.len() == 2 && p.segs[0].name == "String" && p.segs[1].name == "from" && matches!(self.peek(arg), Some(Ty::Box(Ty::Str))) && self.prog.index.contains_key("__exr_boxstr_into_string") {
                let e: &Expr = self.keep_expr(Expr::Call(Box::new(path_expr("__exr_boxstr_into_string")), vec![arg.clone()]));
                return self.expr(e, expected);
            }
        }
        if let Some(r) = self.intrinsic_call(c, expected)? {
            return Ok(r);
        }
        let Some((mut id, _)) = self.callee(func) else {
            // Resolve an associated function provided by the applicable blanket impl.
            if !self.prog.blanket_bounds.is_empty()
                && let Some(call) = self.blanket_assoc_call(func, cargs)
            {
                let call = self.keep_expr(call);
                return self.expr(call, expected);
            }
            // A value call: a closure / `&dyn Fn`
            return self.call_value(c, expected);
        };
        let args: Vec<&Expr> = cargs.iter().collect();
        let tf: Option<&[GArg]> = match &**func {
            // The prelude constructor is a free function. Forward the
            // element type written on Box even when the result is unused.
            Expr::Path(None, p) if self.prog.names[id as usize] == "__exr_box_new_uninit"
                && matches!(p.segs.as_slice(), [owner, _] if !owner.args.is_empty()) => Some(&p.segs[0].args),
            Expr::Path(_, p) => match p.segs.last() {
                Some(s) if !s.args.is_empty() => Some(&s.args[..]),
                _ => None,
            },
            _ => None,
        };
        let alias_owner = match &**func {
            Expr::Path(None, path) => self.prog.inferred_alias_self(path, &self.env, self.edition()),
            _ => None,
        };
        let mut explicit_impl = if !self.prog.self_ty_groups.is_empty()
            && !self.prog.sigs[id as usize].has_self && self.prog.sigs[id as usize].impl_trait.is_some()
            && let Expr::Path(None, path) = &**func
        {
            let expected = expected.or_else(|| self.lets.get(&(c as *const Expr as usize)).copied());
            self.pick_static_trait_call(id, path, &args, expected)?
        } else {
            None
        };
        if explicit_impl.is_none() && let Expr::Path(None, path) = &**func {
            explicit_impl = self.pick_by_where_clause(id, path);
        }
        let alias_inherent = match alias_owner {
            Some((pattern, _)) => self.prog.alias_inherent_fn(id, pattern).map_err(|e| self.at(expr_start(func), e))?,
            None => None,
        };
        if let Some(candidate) = alias_inherent.or(explicit_impl) {
            id = candidate;
        }
        let mut fixed_trait_args = false;
        // `Buf::<8>::new()` / `Vec::<i32>::new()`: type arguments of the type segment
        if let Expr::Path(qs, p) = &**func {
            let n = p.segs.len();
            let trait_declaration = match p.segs.as_slice() {
                [owner, method] if qs.is_none() && !owner.args.is_empty() && !self.prog.struct_index.contains_key(&owner.name) => {
                    self.prog.traits.get(&owner.name).and_then(|methods| methods.iter().copied().find(|&id| {
                        self.prog.names[id as usize].path_tail() == Some(method.name.as_str())
                    }))
                }
                _ => None,
            };
            // Both `<S as Trait<T>>::method` and `Trait::<T>::method` supply trait arguments.
            let trait_seg = n == 2 && (qs.is_some() || trait_declaration.is_some());
            if let Some(q) = qs {
                // The type fixes Self for both `<[u8]>::make` and `<[u8] as Tr>::make`.
                self.seg_self = self.parse_ty(q).ok().filter(|&t| !self.prog.has_param(t) && !has_hole(self.prog, t));
                // A concrete receiver cannot stand in for an unknown Self.
                let signature = &self.prog.sigs[id as usize];
                if let Some(subject) = self.seg_self
                    && let Some(trait_name) = signature.trait_of.as_deref().filter(|_| signature.has_self)
                    && self.placeholder_holds_trait(subject, trait_name)
                    && let Some(arg) = cargs.first()
                    && let Some(actual) = self.peek(arg)
                    && actual != Ty::Never && !self.prog.has_param(actual) && !has_hole(self.prog, actual)
                    && !self.prog.mentions_assoc(actual) && !self.prog.holds_placeholder(actual, 0)
                {
                    let want = self.prog.subst(signature.params[0], &[subject]);
                    return err(expr_start(arg), format!("mismatched types: expected `{}`, found `{}`", self.prog.tn(want), self.prog.tn(actual)));
                }
            } else if let Some(declaration) = trait_declaration
                && !self.prog.sigs[declaration as usize].has_self
                && self.prog.sigs[declaration as usize].ret == Ty::Param(0) && expected.is_some()
            {
                self.seg_self = expected.filter(|&t| !self.prog.has_param(t) && !has_hole(self.prog, t));
            } else if let Some(declaration) = trait_declaration
                && self.prog.sigs[declaration as usize].has_self
                // An inline closure is materialized when evaluating arguments.
                // Its inferred output cannot supply Self.
                && !cargs.first().is_some_and(|arg| matches!(strip_paren(arg), Expr::Closure(..)))
                && let Some(actual) = cargs.first().and_then(|arg| self.peek(arg))
            {
                let signature = &self.prog.sigs[declaration as usize];
                let mut inferred = vec![None; signature.generics.len()];
                if let Some(&receiver) = signature.params.first()
                    && self.prog.match_ty_exact(receiver, actual, &mut inferred)
                {
                    self.seg_self = inferred.first().copied().flatten()
                        .filter(|&ty| !self.prog.has_param(ty) && !has_hole(self.prog, ty));
                }
            }
            if trait_seg {
                // (and the trait's arguments, when they are written and known: `<S as Get<u8>>::get`. Of `impl Get<u64>
                // for S`, which overrides `get`, and `impl Get<u8> for S {}`, the path found the other impl's method:
                // the trait's is called instead (its default for `u8`))
                let mut written: Vec<_> = p.segs[0].args.iter().filter_map(|argument| match argument {
                    GArg::Ty(ty) => Some(match crate::ast_types::bool_arg(ty) {
                        Some(value) => self.resolve_body_ty(&value).ok(),
                        None => self.parse_ty(ty).ok(),
                    }),
                    GArg::Const(value) => Some(self.resolve_const_turbofish_arg(value, None).ok()),
                    _ => None,
                }).collect();
                // (`<S as Tr>::m(..)` of `trait Tr<X = u8>`: the defaults of those that are not written)
                if qs.is_some() && let Some(subject) = self.seg_self
                    && let tr = &p.segs[0].name && self.prog.has_trait_type_defaults(tr) && self.prog.user_traits.contains(tr)
                    && written.len() < self.prog.trait_parameters(tr).len()
                    && let Some(mut args) = written.iter().map(|t| t.filter(|&t| !has_hole(self.prog, t))).collect::<Option<Vec<_>>>()
                    && self.prog.fill_trait_type_defaults(tr, subject, &mut args).is_ok()
                {
                    written = args.into_iter().map(Some).collect();
                }
                if !written.is_empty() {
                    let written = written.into_iter().collect::<Option<Vec<_>>>();
                    if let Some(wa) = written.as_ref()
                        && wa.iter().any(|&ty| has_hole(self.prog, ty))
                        && wa.iter().any(|&ty| !self.prog.has_param(ty) && !has_hole(self.prog, ty))
                        && let Some(st) = self.seg_self
                        && let Some(patterns) = self.prog.generic_impl_fn_targs.get(&id)
                        && self.generic_impl_targs_match(id, st, patterns, wa)
                    {
                        // A placeholder in one argument doesn't erase the other
                        // constraints on the selected generic implementation.
                        self.seg_targs = written;
                    } else if let Some(wa) = written
                        && wa.iter().all(|&ty| !self.prog.has_param(ty) && !has_hole(self.prog, ty))
                    {
                        if let Some(subject) = qs {
                            self.check_qualified_const_bound(subject, &p.segs[0], &wa, p.pos)?;
                        }
                        fixed_trait_args = true;
                        let tr = &p.segs[0].name;
                        // For Trait::<T>::method(&0), use the unique integer
                        // implementing the selected trait before literal fallback.
                        if self.seg_self.is_none() && let Some(decl) = trait_declaration
                            && let sig = &self.prog.sigs[decl as usize] && !sig.has_self
                            && matches!(sig.params.first(), Some(Ty::Ref(_, Ty::Param(0))))
                            && let Some(Expr::Ref(_, v)) = cargs.first().map(strip_paren)
                            && is_unsuffixed_int_lit(v)
                        {
                            let mut choices = [Ty::I8, Ty::I16, Ty::I32, Ty::I64, Ty::I128, Ty::Isize,
                                Ty::U8, Ty::U16, Ty::U32, Ty::U64, Ty::U128, Ty::Usize].into_iter().filter(|&ty|
                                self.prog.implements(ty, tr));
                            if let Some(ty) = choices.next() && choices.next().is_none() {
                                self.seg_self = Some(ty);
                            }
                        }
                        // The caller's bound supplies the trait method while its type parameters are still rigid.
                        if !self.env.params.is_empty() && self.seg_self.is_some_and(|st| self.has_structured_bound(tr, st, &wa))
                            && self.prog.tdb.user.contains(tr)
                            && let Some(declaration) = self.prog.traits.get(tr).and_then(|methods| methods.iter().copied().find(|&d| {
                                self.prog.names[d as usize].path_tail() == Some(p.segs[1].name.as_str())
                            }))
                        {
                            id = declaration;
                        } else if let Some(st) = self.seg_self
                            && !(self.is_prelude_sub_declaration(id) && matches!(wa.as_slice(), [rhs] if self.has_structured_sub_bound(st, *rhs)))
                        {
                            // (an impl for a reference type, `impl<T> Buf<T> for &mut [MaybeUninit<T>]`, is the
                            // referent's `__ref_m`, as a method call's)
                            let (mut referent, mut refs) = (st, 0);
                            while let Ty::Ref(_, inner) = referent {
                                referent = *inner;
                                refs += 1;
                            }
                            let owner = match referent {
                                Ty::Array(..) => "__array".into(),
                                Ty::Slice(_) => "__slice".into(),
                                ty => self.ty_key(ty),
                            };
                            let name = format!("{owner}::{}{}", "__ref_".repeat(refs), p.segs[1].name);
                            let text_target = if tr == "AsRef" && !self.prog.as_ref_text_targets.is_empty()
                                && wa.as_slice() == [Ty::Str]
                                && let [GArg::Ty(written)] = p.segs[0].args.as_slice()
                            {
                                crate::ast_types::tysyn(written, None).ok().and_then(|ty| self.prog.text_target(&ty))
                            } else {
                                None
                            };
                            explicit_impl = self.trait_candidate_where(&name, &p.segs[0].name, |c| {
                                let concrete = self.prog.impl_fn_targs.get(&c) == Some(&wa)
                                    && text_target.is_none_or(|target| {
                                        self.prog.as_ref_text_targets.get(&c).copied().unwrap_or(crate::program::TextTarget::Str) == target
                                    });
                                (concrete
                                    || self.prog.generic_impl_fn_targs.get(&c).is_some_and(|patterns| self.generic_impl_targs_match(c, st, patterns, &wa)))
                                    && self.self_fits(c, st) && self.prog.impl_bounds_hold(c, st)
                            });
                            if trait_declaration.is_some() && explicit_impl.is_none()
                                && self.prog.tdb.user.contains(&p.segs[0].name)
                                && !self.prog.holds_placeholder(st, 0) && !wa.iter().any(|&ty| self.prog.holds_placeholder(ty, 0))
                            {
                                let answer = crate::traits::EXPLICIT_ARGS.with(|flag| {
                                    let previous = flag.replace(true);
                                    let answer = self.prog.tdb.holds_with(self.prog, st, &p.segs[0].name, wa.clone());
                                    flag.set(previous);
                                    answer
                                });
                                if answer == crate::traits::Ans::No {
                                    let args = wa.iter().map(|&ty| self.prog.tn(ty)).collect::<Vec<_>>().join(", ");
                                    return err(p.pos, format!("the trait bound `{}: {}<{args}>` is not satisfied (E0277)", self.prog.tn(st), p.segs[0].name));
                                }
                            }
                        }
                        if let Some(selected) = explicit_impl {
                            id = selected;
                        } else if self.prog.impl_fn_targs.get(&id).is_some_and(|ia| ia.len() == wa.len() && *ia != wa)
                            // (a generic impl's, whose header does not give the arguments: `impl<T: AsRef<T>> Desc<T> for
                            // &T`'s `lookup` of `Desc::<JClass>::lookup(&s, env)` with `s: JNIStr` (jni), the trait's, so
                            // that the impl is chosen among the trait's by Self and these arguments)
                            || self.seg_self.is_some_and(|st| self.prog.generic_impl_fn_targs.get(&id).is_some_and(|patterns| {
                                !self.generic_impl_targs_match(id, st, patterns, &wa)
                            }))
                        {
                            let m = p.segs[1].name.as_str();
                            if let Some(d) = self.prog.traits.get(&p.segs[0].name).and_then(|ds| ds.iter().copied().find(|&d| self.prog.names[d as usize].path_tail() == Some(m))) {
                                id = d;
                            }
                        }
                        let mut wa = wa;
                        if let Some(st) = self.seg_self {
                            self.prog.fill_trait_type_defaults(tr, st, &mut wa)?;
                        }
                        self.seg_targs = Some(wa);
                    }
                }
            } else if let Some((pattern, arity)) = alias_owner {
                // A result of the owner type can identify an impl without using
                // the alias's type-position defaults to select an overload.
                let sig = &self.prog.sigs[id as usize];
                if alias_inherent.is_none()
                    && (sig.self_ty == Some(sig.ret) || sig.trait_of.is_some() && sig.ret == Ty::Param(0))
                {
                    if let Some(owner) = expected.or_else(|| self.peek(c)).filter(|&owner| {
                        !self.prog.has_param(owner) && self.prog.match_ty_exact(pattern, owner, &mut vec![None; arity])
                    }) {
                        id = self.prog.fn_for_self_ty(id, owner);
                    }
                }
            } else if n >= 2 && !p.segs[n - 2].args.is_empty() {
                let seg = p.segs[n - 2].clone();
                let ty = crate::parse::Ty::Path(None, Path { call_origin: None, global: false, segs: vec![seg], pos: Default::default() });
                let st = self.parse_ty(&ty)?;
                if self.prog.names[id as usize] == "__exr_box_write"
                    && !matches!(st, Ty::Box(Ty::Struct(sid)) if self.std_struct_name(*sid) == "MaybeUninit")
                {
                    return err(p.pos, format!("no associated function named `write` found for type `{}` (E0599)", self.prog.tn(st)));
                }
                self.seg_self = Some(st);
                // (`<Box<[u8]>>::from_abi(js)` / `Box::<[u8]>::from_abi`: among impls for instances of the type, the one
                // for this one)
                if !self.prog.has_param(st) && !has_hole(self.prog, st) {
                    let group = crate::program::overload_key(&self.prog.names[id as usize]);
                    let own = |c: u32| self.prog.sigs[c as usize].self_ty.is_some_and(|t| self.prog.match_ty_exact(t, st, &mut vec![None; self.prog.sigs[c as usize].generics.len()]));
                    if !own(id) {
                        if let Some(&c) = self.prog.overloads.get(group).and_then(|cs| cs.iter().find(|&&c| own(c))) {
                            id = c;
                        } else if self.user_code && let Ty::Struct(sid) = st
                            && let sig = &self.prog.sigs[id as usize] && sig.impl_trait.is_none()
                            && let Some(Ty::Struct(owner)) = sig.self_ty
                            && self.prog.base_of(sid) == self.prog.base_of(owner)
                            && !self.prog.is_prelude_struct(self.prog.base_of(sid))
                            && !self.prog.holds_placeholder(st, 0)
                        {
                            // A type segment with explicit arguments fixes all
                            // remaining defaults, even for a generic impl.
                            let name = &p.segs[n - 1].name;
                            return err(p.pos, format!("no associated function or constant named `{name}` found for type `{}` (E0599)", self.prog.tn(st)));
                        }
                    }
                }
            } else if n == 2
                && self.prog.sigs[id as usize].self_ty.is_some_and(|t| self.prog.has_param(t))
                && !(p.segs[0].args.is_empty() && self.prog.bare_default_base(&p.segs[0].name).is_some())
            {
                // `T::dec(r)` (T a concrete type in the instance): the generic impl's type arguments from Self (not
                // from a struct's defaults: `W::new(5u64)` of `struct W<T = u8>` infers them)
                let seg = p.segs[0].clone();
                let ty = crate::parse::Ty::Path(None, Path { call_origin: None, global: false, segs: vec![seg], pos: Default::default() });
                self.seg_self = self.parse_ty(&ty).ok().filter(|&t| !self.prog.has_param(t));
            } else if n >= 3
                && qs.is_none()
                && (self.prog.sigs[id as usize].self_ty.is_some_and(|t| self.prog.has_param(t))
                    || n == 3 && self.prog.sigs[id as usize].trait_of.is_some()
                        && self.env.params.iter().any(|(name, _)| *name == p.segs[0].name))
                && !(p.segs[n - 2].args.is_empty() && self.prog.bare_default_base(&p.segs[n - 2].name).is_some())
            {
                // A path such as `P::E::decode(bytes)` names an associated type as Self.
                // Use it to specialize both generic impls and default trait functions.
                let ty = crate::parse::Ty::Path(None, Path { call_origin: None, global: false, segs: p.segs[..n - 1].to_vec(), pos: Default::default() });
                self.seg_self = self.parse_ty(&ty).ok().filter(|&t| !self.prog.has_param(t));
            }
        }
        // (a trait's default fn called through a type (`S::f()` / `<S as Tr>::f()`): Self is that type)
        if alias_owner.is_none() && self.seg_self.is_none() && self.prog.sigs[id as usize].trait_of.is_some() && matches!(self.prog.sigs[id as usize].self_ty, None | Some(Ty::Param(0))) && !self.prog.sigs[id as usize].generics.is_empty() {
            if let Expr::Path(q, p) = &**func {
                // (a struct's defaults only without an expected type: `let b: Buf<5> = Buf::default();` is a Buf<5>)
                let by_defaults = || expected.is_some() && p.segs.len() == 2 && p.segs[0].args.is_empty() && self.prog.bare_default_base(&p.segs[0].name).is_some();
                self.seg_self = match q {
                    Some(q) => self.parse_ty(q).ok(),
                    None if by_defaults() => None,
                    None => self.path_self_ty_or_impl(p),
                }
                .filter(|&t| !self.prog.has_param(t));
            }
        }
        if self.seg_self.is_none()
            && self.prog.sigs[id as usize].trait_of.is_some()
            && let Expr::Path(None, path) = &**func
            && let Some((base, declaration)) = self.prog.inferred_default_constructor(path)
            && declaration == id
        {
            let owner = |ty: &Ty| matches!(ty, Ty::Struct(sid) if self.prog.base_of(*sid) == base)
                && !self.prog.has_param(*ty) && !has_hole(self.prog, *ty);
            let from_result = |ty| {
                let mut sol = [None];
                self.prog.match_ty_exact(self.prog.sigs[id as usize].ret, ty, &mut sol)
                    .then_some(sol[0]).flatten().filter(owner)
            };
            self.seg_self = self.prog.default_impl_owner(base, id)
                .or_else(|| expected.and_then(from_result)).or_else(|| self.peek(c).and_then(from_result));
            if self.seg_self.is_none() {
                return Err(self.at(path.pos, format!("cannot infer the type arguments for `{}`", self.prog.structs[base as usize].name)));
            }
        }
        // (with no expected type, from the type inference record: the Self of `x = Tr::dec(r)?`)
        let expected = expected.or_else(|| {
            let sig = &self.prog.sigs[id as usize];
            if alias_owner.is_some() || sig.trait_of.is_some() && !sig.has_self {
                self.lets.get(&(c as *const Expr as usize)).copied().filter(|&t| !self.prog.has_param(t))
            } else {
                None
            }
        });
        if let Expr::Path(q, p) = &**func {
            self.check_unsafe_path_call(id, p)?;
            if self.user_code && matches!(self.prog.names[id as usize].as_str(), "__core_fence" | "__core_compiler_fence")
                && let [arg] = cargs.as_slice()
                && let Expr::Path(None, ordering) = strip_paren(arg)
                && ordering.segs.last().is_some_and(|s| s.name == "Relaxed")
            {
                return Err(self.at(ordering.pos, "memory fences cannot have `Relaxed` ordering".into()));
            }
            // (`<&'a u8 as Foo>::f()`: the type must implement the trait, with its regions)
            if q.is_some() && !self.prog.tdb.lt_traits.is_empty() {
                self.rg_qpath_obligation(func);
            }
        }
        // (the region check reports at the call: call_fn is given no span for it. Also when it is off, but may begin
        // at the call (a callee that requires 'static: `s::<T>()`))
        if self.rg_on() || self.rg.eligible || self.user_code {
            self.rg.call_sp = borrowck::pos(c);
        }
        // (the lifetimes written on the type: `A::<'a>::new`, `<A<'a>>::new`, `<A<'a> as Tr>::f`)
        let mut written = None;
        let mut written_tys = None;
        if let Expr::Path(q, p) = &**func {
            let seg = match q.as_deref() {
                Some(crate::parse::Ty::Path(None, qp)) => qp.segs.last(),
                Some(_) => None,
                None => p.segs.len().checked_sub(2).map(|i| &p.segs[i]),
            };
            let ls: Vec<String> = seg.map(|s| s.args.iter().filter_map(|a| if let GArg::Lifetime(l) = a { Some(l.clone()) } else { None }).collect()).unwrap_or_default();
            written = (!ls.is_empty()).then(|| (self.rg.depth + 1, id, ls));
            // (and the type arguments, where one has a fn pointer type: `Foo::<One>::new(..)`)
            let ts: Vec<crate::parse::Ty> = seg.map(|s| s.args.iter().filter_map(|a| if let GArg::Ty(t) = a { Some(t.clone()) } else { None }).collect()).unwrap_or_default();
            if (self.rg_on() || self.rg.eligible) && ts.iter().any(|t| self.parse_ty(t).is_ok_and(|t| super::regionck::has_fn_ty(t, 0))) {
                written_tys = Some((self.rg.depth + 1, id, ts));
            }
        }
        // (and those it writes for the fn's own, of a fn with no late-bound lifetime: `lt::<'a>()`)
        let mut fn_written = None;
        if let Expr::Path(_, p) = &**func {
            let ls: Vec<String> = p.segs.last().map(|s| s.args.iter().filter_map(|a| if let GArg::Lifetime(l) = a { Some(l.clone()) } else { None }).collect()).unwrap_or_default();
            // (not when a type argument is a projection (`outlives::<'a, T::Assoc>()`): what it outlives may be implied
            // by bounds zustc does not read, a supertrait's projection of an object in the parameters)
            let proj = p.segs.last().is_some_and(|s| s.args.iter().any(|a| matches!(a, GArg::Ty(t) if self.parse_ty(t).is_ok_and(|t| mentions_assoc(self.prog, t, 0)))));
            if !ls.is_empty() && !proj && !crate::program::lifetime_params(&self.prog.sigs[id as usize]).1 {
                fn_written = Some((self.rg.depth + 1, id, ls));
            }
        }
        // (a call of this kind in the arguments keeps the outer one's for after it)
        let outer = std::mem::replace(&mut self.rg.call_self, written);
        let outer_tys = std::mem::replace(&mut self.rg.call_self_tys, written_tys);
        let outer_fn = std::mem::replace(&mut self.rg.call_fn_lts, fn_written);
        self.bk_arg_flows_before(id, &args);
        // (`<&[u8] as Tr>::m(&v)`: the impl the qualified type names, whose self type it is; not another overload
        // the arguments would pick (`&Vec<u8>` coerces to both `&[T]` and `&mut [u8]`'s receiver))
        // (only when it is the one impl for that self type: `From<u8>` and `From<u16>` for `W<u32>` are still told apart
        // by the argument, `W::<u32>::from(1u16)`)
        let mut kept = false;
        let group = self.prog.overloads.get(crate::program::overload_key(&self.prog.names[id as usize]));
        // (of its kind, inherent or a trait impl's: an inherent fn beside one trait impl's of the name for that type, or
        // that impl's, which callee took through T's bound (`T::parse(self)` with T = syn's ReturnType beside its own
        // `parse(input, allow_plus)`). Two traits' impls for the type (`It::iter` / `Both::iter` of `[u8]`) and one
        // trait's with other arguments are still told apart after)
        let inherent = |c: u32| self.prog.sigs[c as usize].impl_trait.is_none();
        let one_for = |st: Ty| {
            let exact = |c: u32| self.prog.sigs[c as usize].self_ty.is_some_and(|t| self.prog.match_ty_exact(t, st, &mut vec![None; self.prog.sigs[c as usize].generics.len()]));
            exact(id) && group.is_some_and(|g| g.iter().filter(|&&c| exact(c) && inherent(c) == inherent(id)).count() == 1)
        };
        // (else the one of the impls for that self type whose parameters' bounds hold of it: `<Option<Label> as
        //  Parse>::parse` (or `T::parse` with T that type) beside `impl<T: Parse + Token> Parse for Option<T>` (syn))
        let by_bounds = |st: Ty| -> Option<u32> {
            let g = group?;
            let fits = |c: u32| self.prog.sigs[c as usize].self_ty.is_some_and(|t| self.prog.match_ty(t, st, &mut vec![None; self.prog.sigs[c as usize].generics.len().max(1)]));
            let fit: Vec<u32> = g.iter().copied().filter(|&c| fits(c) && self.prog.impl_bounds_hold(c, st)).collect();
            match fit[..] {
                [one] if one != id && fits(id) && !self.prog.has_param(st) => Some(one),
                _ => None,
            }
        };
        let mut chosen = id;
        // (or the instance's type of a type parameter the path starts with, `T::parse(self)`: what callee took through
        // T's bounds)
        let seg_self = self.seg_self.or_else(|| match &**func {
            Expr::Path(None, fp) if fp.segs.len() == 2 && fp.segs[0].args.is_empty() && self.env.params.iter().any(|(n, _)| *n == fp.segs[0].name) => {
                self.parse_ty(&crate::parse::Ty::Path(None, path_of(&fp.segs[0].name))).ok().filter(|&t| !self.prog.has_param(t))
            }
            _ => None,
        });
        if let (Some(st), Expr::Path(None, _)) = (seg_self, &**func) {
            if one_for(st) {
                self.keep_overload.set(Some(id));
                kept = true;
            } else if let Some(one) = by_bounds(st) {
                chosen = one;
                self.keep_overload.set(Some(one));
                kept = true;
            } else if let Some(g) = group
                && !self.prog.has_param(st)
                && self.prog.sigs[id as usize].self_ty.is_some_and(|t| !self.prog.match_ty(t, st, &mut vec![None; self.prog.sigs[id as usize].generics.len().max(1)]))
                && let Some(first) = g.iter().copied().find(|&c| {
                    self.prog.sigs[c as usize].self_ty.is_some_and(|t| self.prog.match_ty(t, st, &mut vec![None; self.prog.sigs[c as usize].generics.len().max(1)]))
                        && self.prog.impl_bounds_hold(c, st)
                })
            {
                // (two or more impls for the instance, `T::try_from(v)` of a `T = NonZero<u64>` among its TryFrom impls
                // for each source type, where the path took one for another instance (`TryFrom<NonZero<u8>> for
                // NonZero<i8>`): one of the instance's, among which pick_overload chooses by the arguments)
                chosen = first;
                // (whose parameters the instance gives, as for the path that took a generic impl:
                // `A::arbitrary_with(p)` of `A = Option<usize>`, which took proptest's `impl Arbitrary for
                // Option<string::ParseError>`, is `impl<A: Arbitrary> Arbitrary for Option<A>`'s with its A a usize)
                if self.seg_self.is_none() && self.prog.sigs[first as usize].self_ty.is_some_and(|t| self.prog.has_param(t)) {
                    self.seg_self = Some(st);
                }
            }
        }
        if let Expr::Path(Some(q), _) = &**func {
            if group.is_some() {
                if let Ok(qt) = self.parse_ty(q) {
                    if !self.prog.has_param(qt) && one_for(qt) {
                        self.keep_overload.set(Some(id));
                        kept = true;
                    } else if let Some(one) = by_bounds(qt) {
                        chosen = one;
                        self.keep_overload.set(Some(one));
                        kept = true;
                    }
                }
            }
        }
        // In T::try_from(&boxed) the bound T: TryFrom<&Value> fixes the
        // parameter type before the argument coerces from &Box<Value>.
        // Two parameters can share a concrete type but have different bounds.
        if !kept && explicit_impl.is_none() && alias_inherent.is_none()
            && let Some(cands) = group
            && let Expr::Path(q, p) = &**func
            && let Some(name) = match (q.as_deref(), p.segs.as_slice()) {
                (Some(crate::parse::Ty::Path(None, path)), [_]) => ident_of(path),
                (None, [owner, _]) => Some(&owner.name[..]),
                _ => None,
            }
            && let Some((_, ty)) = self.env.params.iter().find(|(n, _)| n == name)
        {
            explicit_impl = self.overload_by_param_bound(cands, *ty, Some(name), &|c, at| {
                let sig = &self.prog.sigs[c as usize];
                !sig.has_self && sig.self_ty == Some(at)
            });
        }
        if let Some(one) = alias_inherent.or(explicit_impl) {
            // Resolve the selected impl before literals are lowered.
            chosen = one;
            self.keep_overload.set(Some(one));
            kept = true;
        }
        let id = chosen;
        // (arguments the trait's declaration takes at a type the path does not fix before them: moved if `&mut`)
        self.bk.open_args = if self.bk_on() { self.trait_open_args(func, id) } else { 0 };
        let inferred = self.texts.opaque_call_types.as_deref()
            .and_then(|calls| calls.iter().rev().find(|types| types.site == &**func as *const Expr as usize && types.callee == id))
            .cloned().map(Box::new);
        let r = self.call_fn_mode(id, None, &args, tf, expected, SP, None, fixed_trait_args, None, inferred, alias_owner);
        if kept {
            self.keep_overload.set(None);
        }
        self.rg.call_self = outer;
        self.rg.call_self_tys = outer_tys;
        self.rg.call_fn_lts = outer_fn;
        if r.is_ok() {
            self.bk_arg_flows(id, &args);
            if self.rg_on() && let Expr::Path(None, path) = &**func
                && let [owner, _] = path.segs.as_slice()
            {
                self.rg_bound_projection_inputs(chosen, &owner.name, &args);
            }
        }
        self.rg_took_call(c);
        self.seg_self = None;
        self.seg_targs = None;
        r
    }

    /// A path call of a trait's function for a type that a where clause of the fn bounds by the trait with arguments,
    /// among the impls of the trait with other arguments for the type: the one with the bound's arguments, as rustc's
    /// body takes the bound (serde_with's `DurationSeconds::<FORMAT, STRICTNESS>::deserialize_as(d)` under `where
    /// DurationSeconds<FORMAT, STRICTNESS>: DeserializeAs<'de, DurationSigned>`, beside `impl DeserializeAs<'de,
    /// Duration> for DurationSeconds<u64, Strict>`). Of several impls with those arguments, the one for the type, else
    /// any (in a generic body's check, the type is of placeholders, and their functions have one signature)
    #[cold]
    fn pick_by_where_clause(&self, id: u32, path: &Path) -> Option<u32> {
        let prog = self.prog;
        let s0 = &prog.sigs[id as usize];
        if s0.has_self || prog.fn_preds.get(&self.root).is_none_or(|preds| preds.is_empty()) {
            return None;
        }
        let trait_base = |c: u32| {
            let t = prog.sigs[c as usize].impl_trait.as_deref()?;
            let t = t.split('<').next().unwrap_or(t).trim();
            Some(t.rsplit("::").next().unwrap_or(t))
        };
        let tr = trait_base(id)?;
        let group = prog.overloads.get(crate::program::overload_key(&prog.names[id as usize])).filter(|g| g.len() > 1)?;
        let subject = self.path_self_ty(path)?;
        let Ty::Struct(subject_sid) = subject else { return None };
        let of_base = |c: u32| matches!(prog.sigs[c as usize].self_ty, Some(Ty::Struct(sid)) if prog.base_of(sid) == prog.base_of(subject_sid));
        let cands: Vec<u32> = group.iter().copied().filter(|&c| !prog.sigs[c as usize].has_self && trait_base(c) == Some(tr) && of_base(c)).collect();
        if cands.len() < 2 {
            return None;
        }
        let sig = &prog.sigs[self.root as usize];
        let names: Vec<&str> = sig.generics.iter().map(|g| g.0.as_str()).collect();
        let types: Vec<Ty> = names.iter().map(|name| self.env.params.iter().find(|g| g.0 == *name).map(|g| g.1)).collect::<Option<_>>()?;
        let mut wanted: Vec<Vec<Ty>> = vec![];
        for (syn, qualifier, bounds) in prog.fn_preds.get(&self.root).into_iter().flatten() {
            if prog.pred_subject(syn, qualifier, sig, &names, &types) != Some(subject) {
                continue;
            }
            for (name, args) in bounds.iter().filter_map(|b| crate::ast_summary::bound_args(b)) {
                if name.rsplit("::").next() != Some(tr) || args.is_empty() {
                    continue;
                }
                let args: Option<Vec<Ty>> = args.iter().map(|a| prog.resolve_g(a, &names).ok().map(|t| prog.subst(t, &types))).collect();
                wanted.extend(args);
            }
        }
        wanted.dedup();
        let [wanted] = &wanted[..] else { return None };
        let with_args: Vec<u32> = cands.into_iter().filter(|c| prog.impl_fn_targs.get(c).is_some_and(|args| args == wanted)).collect();
        let own = |c: &&u32| prog.sigs[**c as usize].self_ty.is_some_and(|st| prog.match_ty(st, subject, &mut vec![None; prog.sigs[**c as usize].generics.len()]));
        with_args.iter().find(own).or(with_args.first()).copied().filter(|&c| c != id)
    }

    #[cold]
    fn pick_static_trait_call(&self, id: u32, path: &Path, args: &[&Expr], expected: Option<Ty>) -> R<Option<u32>> {
        let Some((base, _, candidates)) = self.prog.static_trait_overloads(id, path) else { return Ok(None) };
        let concrete = |ty: Ty| ty != Ty::Never && !self.prog.has_param(ty);
        let inputs: Vec<_> = args.iter().map(|arg| {
            (self.peek(arg).filter(|&ty| concrete(ty)), numeric_literal_fallback(arg))
        }).collect();
        let fits = |param, actual: Option<Ty>| actual.is_none_or(|ty| self.prog.match_ty_exact(param, ty, &mut []));
        let matching = candidates.iter().copied().filter(|&candidate| {
            let sig = &self.prog.sigs[candidate as usize];
            sig.params.len() == inputs.len()
                && fits(sig.ret, expected.filter(|&ty| concrete(ty)))
                && sig.params.iter().zip(&inputs).all(|(&param, &(actual, literal))| match literal {
                    Some(Ty::I32) => param.is_int(),
                    Some(Ty::F64) => param.is_float(),
                    _ => fits(param, actual),
                })
        });
        let mut choices = matching.clone();
        let Some(first) = choices.next() else { return Ok(None) };
        if choices.next().is_none() {
            return Ok(Some(first));
        }
        // Numeric fallback is relevant only when the arguments and result have
        // left more than one candidate.
        let mut choices = matching.filter(|&candidate| {
            self.prog.sigs[candidate as usize].params.iter().zip(&inputs)
                .all(|(&param, &(actual, literal))| fits(param, actual.or(literal)))
        });
        match (choices.next(), choices.next()) {
            (Some(one), None) => Ok(Some(one)),
            _ if self.user_code && inputs.iter().all(|&(actual, literal)| actual.is_some() || literal.is_some()) => {
                let owner = &self.prog.structs[base as usize].name;
                Err(self.at(path.pos, format!("type annotations needed for `{owner}<..>` (E0283)")))
            }
            _ => Ok(None),
        }
    }

    /// An unqualified associated call can name functions from multiple traits at once.
    #[cold]
    fn ambiguous_associated_call(&self, path: &crate::parse::Path) -> bool {
        // Module and dependency traits require a separate scope check.
        if self.prog.has_mods || !self.prog.item_crate.is_empty() {
            return false;
        }
        let [owner, function] = path.segs.as_slice() else { return false };
        let Some(&sid) = self.prog.struct_index.get(&owner.name) else { return false };
        let adt = &self.prog.structs[sid as usize];
        if !owner.args.is_empty() || !adt.generics.is_empty()
            || !self.prog.ambiguous_for(&function.name, Ty::Struct(sid))
        {
            return false;
        }
        if adt.is_enum && self.prog.variant_by_p(&PPath::of(path), self.self_sid).is_some() {
            return false;
        }
        let key = format!("{}::{}", owner.name, function.name);
        let candidates = self.prog.index.get(&key).into_iter().chain(self.prog.overloads.get(&key).into_iter().flatten());
        let mut first_trait = None;
        let mut ambiguous = false;
        for &id in candidates {
            let sig = &self.prog.sigs[id as usize];
            if sig.self_ty != Some(Ty::Struct(sid)) {
                continue;
            }
            let Some(trait_name) = sig.impl_trait.as_deref() else { return false };
            let trait_name = trait_name.split('<').next().unwrap_or(trait_name).trim();
            if sig.generics.is_empty() && self.prog.user_traits.contains(trait_name) && self.prog.associated_trait_in_scope(trait_name)
                && !self.prog.body_method_hidden(id)
            {
                ambiguous |= first_trait.is_some_and(|first| first != trait_name);
                first_trait = Some(trait_name);
            }
        }
        ambiguous
    }

    #[cold]
    pub(crate) fn check_numeric_from_path(&self, path: &crate::parse::Path) -> R<()> {
        if !self.user_code {
            return Ok(());
        }
        let (line, column) = self.origin.scope_pos(path.pos);
        let position = self.prog.trait_import_position(line, column.saturating_sub(1));
        if self.prog.ambiguous_number_from(path, &self.env, position) {
            let line = position.0;
            return Err(format!("{line}:{column}: multiple applicable items in scope (E0034)"));
        }
        Ok(())
    }
}

/// t names `Self` (the parameter 0 of a trait's method) itself, not through an associated type (`Self::Item`)
/// E0038: why the trait `tr` is not dyn compatible, with its methods dyn calls (Program::dyn_methods), or None. A
/// supertrait of the program's trait that takes Self by default (`trait Expr: PartialEq`); a method without
/// `where Self: Sized` that has no `self`, or (the program's own trait's) that names `Self` in its parameters or result
/// or has generics of its own
/// `bounded_exempt`: a method with any bound on Self counts as `where Self: Sized` (a bound's trait may be Sized,
/// `where Self: Tr1` with `trait Tr1: Sized`, which the supertraits recorded leave out)
pub fn dyn_incompatible(prog: &crate::program::Program, tr: &str, decls: &[u32], bounded_exempt: bool) -> Option<String> {
    // (E0038 too: a supertrait of the program's trait that takes Self by default (`trait Expr: PartialEq`))
    {
        let mut st = vec![tr.to_string()];
        let mut seen: Vec<String> = vec![];
        while let Some(t) = st.pop() {
            if seen.contains(&t) {
                continue;
            }
            for sup in prog.trait_supers.get(&t).cloned().unwrap_or_default() {
                if sup == "#SelfRhs" {
                    return Some(format!("the trait `{tr}` is not dyn compatible: it uses `Self` as a type parameter (E0038)"));
                }
                st.push(sup.split('<').next().unwrap_or("").trim().to_string());
            }
            seen.push(t);
        }
    }
    // (E0038: a method without `where Self: Sized` makes the trait not dyn compatible when it has no `self`,
    // or, for a method the program's own trait declares (not a supertrait's, not the prelude's, which leave
    // out their `where Self: Sized`), when `Self` is in its parameters or result)
    for &d in decls {
        let ds = &prog.sigs[d as usize];
        // (a bound of Self's other than its own trait's: `where Self: Tr1<..>`)
        let named = |b: &str, t: &str| b == t || b.starts_with(&format!("{t}<"));
        let other_bound = |g: &(String, Vec<String>)| g.1.iter().any(|b| !named(b, tr) && !ds.trait_of.as_deref().is_some_and(|t| named(b, t)));
        let sized = ds.generics.first().is_some_and(|g| g.1.iter().any(|b| b == "Sized") || (bounded_exempt && other_bound(g)));
        if sized {
            continue;
        }
        let own = prog.item_of.get(d as usize).copied().flatten().is_some_and(|ii| ii < prog.prelude_from);
        let self_used = own && ds.trait_of.as_deref() == Some(tr) && (ds.params.iter().skip(1).any(|&p| mentions_self(prog, p)) || mentions_self(prog, ds.ret));
        // (generics of its own: more than Self and the trait's own parameters)
        let own_generics = own && ds.trait_of.as_deref().and_then(|t| prog.trait_ngen.get(t)).is_some_and(|&n| ds.generics.len() > n);
        if !ds.has_self || self_used || own_generics || ds.variadic {
            let m = prog.names[d as usize].path_tail().unwrap_or("").to_string();
            return Some(format!("the trait `{tr}` is not dyn compatible: `{m}` (E0038)"));
        }
    }
    None
}

/// t names an associated type (a projection) somewhere in it
fn mentions_assoc(prog: &crate::program::Program, t: Ty, depth: u32) -> bool {
    if depth > 16 {
        return false;
    }
    match t {
        Ty::Assoc(_) => true,
        Ty::Ref(_, x) | Ty::Ptr(_, x) | Ty::Array(x, _) | Ty::Slice(x) | Ty::Box(x) => mentions_assoc(prog, *x, depth + 1),
        // (a projection's placeholder in a generic body: `<T as Trait>::Assoc#`)
        Ty::Struct(sid) => prog.structs[sid as usize].name.starts_with('<') || prog.structs[sid as usize].args.iter().any(|&a| mentions_assoc(prog, a, depth + 1)),
        Ty::Fn(f) => f.params.iter().chain([&f.ret]).any(|&a| mentions_assoc(prog, a, depth + 1)),
        _ => false,
    }
}

fn mentions_self(prog: &crate::program::Program, t: Ty) -> bool {
    match t {
        Ty::Param(0) => true,
        Ty::Ref(_, x) | Ty::Ptr(_, x) | Ty::Array(x, _) | Ty::Slice(x) | Ty::Box(x) => mentions_self(prog, *x),
        Ty::Struct(sid) => prog.structs[sid as usize].symbolic && prog.structs[sid as usize].args.iter().any(|&a| mentions_self(prog, a)),
        Ty::Fn(f) => f.params.iter().chain([&f.ret]).any(|&a| mentions_self(prog, a)),
        _ => false,
    }
}

/// whether a place expression runs a block on the way (`*{ x = z; &mut *y }`)
fn place_has_block(e: &Expr) -> bool {
    match e {
        Expr::Block(..) => true,
        Expr::Paren(x) | Expr::Unary(_, x, _) | Expr::Field(x, _, _) => place_has_block(x),
        Expr::Index(b, i, _) => place_has_block(b) || place_has_block(i),
        _ => false,
    }
}

/// a closure expression's body
fn c_body(c: &Expr) -> Expr {
    match c {
        Expr::Closure(_, _, _, b, ..) => (**b).clone(),
        e => e.clone(),
    }
}

fn has_explicit_return(e: &Expr) -> bool {
    if matches!(e, Expr::Return(..)) { return true; }
    if matches!(e, Expr::Closure(..)) { return false; }
    let mut found = false;
    crate::ast_closure::each_child_pub(e, &mut |child| found |= has_explicit_return(child));
    found
}

/// whether a closure body is (or ends with) a `panic!`-like macro
fn panic_tail(e: &Expr) -> bool {
    let mut e = e;
    loop {
        match e {
            Expr::Paren(x) => e = x,
            Expr::Block(_, _, b) => match b.stmts.last() {
                Some(Stmt::Expr(x, _)) => e = x,
                _ => return false,
            },
            Expr::Macro(p, _, _) => return p.segs.last().is_some_and(|s| matches!(s.name.as_str(), "panic" | "unreachable" | "todo" | "unimplemented")),
            _ => return false,
        }
    }
}

/// whether a closure body ends by diverging in a way that makes `()` its return type: a `loop` with no `break`, a
/// `return`, or a `panic!`-like macro when a `return;` elsewhere says the type is `()` (a bare `|| panic!()` stays
/// open: passed to `fn f<R: Tr>(_: impl Fn() -> R)` rustc's fallback is `!`, not `()`)
pub(super) fn diverging_tail(e: &Expr) -> bool {
    fn has_break(e: &Expr) -> bool {
        let mut found = false;
        crate::ast_closure::each_child_pub(e, &mut |c| found |= matches!(c, Expr::Break(..)) || has_break(c));
        found
    }
    fn has_unit_return(e: &Expr) -> bool {
        let mut found = false;
        crate::ast_closure::each_child_pub(e, &mut |c| {
            found |= matches!(c, Expr::Return(None, _)) || (!matches!(c, Expr::Closure(..)) && has_unit_return(c))
        });
        found
    }
    fn tail(e: &Expr) -> &Expr {
        match e {
            Expr::Paren(x) => tail(x),
            Expr::Block(_, _, b) => match b.stmts.last() {
                Some(Stmt::Expr(x, _)) => tail(x),
                _ => e,
            },
            e => e,
        }
    }
    match tail(e) {
        Expr::Loop(..) => !has_break(tail(e)),
        Expr::Return(..) => true,
        Expr::Macro(p, _, _) if p.segs.last().is_some_and(|s| matches!(s.name.as_str(), "panic" | "unreachable" | "todo" | "unimplemented")) => has_unit_return(e),
        _ => false,
    }
}

impl Cx<'_> {
    /// The arguments (a bit each) of a path call of an impl's method `id` that its trait's declaration takes at a type
    /// the path does not determine before the arguments are checked, so that they are no coercion site and a `&mut`
    /// place passed is moved, not reborrowed (rustc's E0382 when it is used after): `Self` through the trait's path
    /// (`Tr::h(v)` with an `impl Tr for &mut u8`), and a type parameter of the trait whose path writes no arguments
    /// where more than one of its impls may be for the call's `Self` (`Other::handle(v)` with impls
    /// `Trait<&'a mut E> for Other` and `Trait<U> for T where T: From<U>`); with one impl the selection fixes it first
    pub(super) fn trait_open_args(&self, func: &Expr, id: u32) -> u64 {
        let sig = &self.prog.sigs[id as usize];
        let (Some(tr), Some(st)) = (sig.impl_trait.as_deref(), sig.self_ty) else { return 0 };
        let Expr::Path(None, p) = strip_paren(func) else { return 0 };
        let [.., owner, last] = p.segs.as_slice() else { return 0 };
        let m = last.name.as_str();
        let Some(d) = self.prog.traits.get(tr).and_then(|ds| ds.iter().copied().find(|&d| d != id && self.prog.names[d as usize].path_tail() == Some(m))) else { return 0 };
        let ds = &self.prog.sigs[d as usize];
        if ds.generics.first().is_none_or(|g| g.0 != "Self") {
            return 0;
        }
        // (the trait's own parameters: Param(1) to Param(k); the method's own follow)
        let k = self.prog.impl_targs.get(tr).and_then(|es| es.first()).map_or(0, |e| e.1.len());
        let via_trait = owner.name == tr;
        let mut several = None;
        let mut open = 0u64;
        for (i, &dt) in ds.params.iter().enumerate().take(64) {
            let Ty::Param(j) = dt else { continue };
            let j = j as usize;
            let o = if j == 0 {
                via_trait
            } else if j <= k && owner.args.is_empty() {
                via_trait || *several.get_or_insert_with(|| self.trait_impls_for(tr, st) > 1)
            } else {
                false
            };
            if o {
                open |= 1 << i;
            }
        }
        open
    }

    /// `Tr::m(&x)` of a trait of the program's whose `m` takes `&self` (or `&mut self`): Self is the argument's
    /// pointee itself, with no autoderef (`Tr::m(&s)` of `s: &dyn Tr` is for `&dyn Tr`). E0277 at the argument when
    /// the solver says that type surely has no impl of the trait (issue-102140)
    #[cold]
    #[inline(never)]
    fn ufcs_self_bound(&self, tr: &str, m: &str, first: &Expr, expected: Option<Ty>) -> R<()> {
        let Some(d) = self.prog.traits.get(tr).and_then(|ds| ds.iter().copied().find(|&d| self.prog.names[d as usize].path_tail() == Some(m))) else {
            return Ok(());
        };
        let ds = &self.prog.sigs[d as usize];
        if !ds.has_self || ds.generics.len() != 1 || ds.generics[0].0 != "Self" || !matches!(ds.params.first(), Some(Ty::Ref(_, Ty::Param(0)))) {
            return Ok(());
        }
        let Some(Ty::Ref(_, st)) = self.peek(first) else { return Ok(()) };
        let st = *st;
        if has_hole(self.prog, st) || self.prog.has_param(st) || self.prog.holds_placeholder(st, 0) {
            return Ok(());
        }
        // An expected result can fix Self before the receiver is coerced.
        if let Some(want) = expected.filter(|&ty| !has_hole(self.prog, ty) && !self.prog.has_param(ty))
            && self.prog.has_param(ds.ret)
        {
            let mut inferred = [None];
            if self.prog.match_ty_exact(ds.ret, want, &mut inferred) && inferred[0].is_some_and(|ty| ty != st) {
                return Ok(());
            }
        }
        if self.prog.tdb.holds(self.prog, st, tr) != crate::traits::Ans::No {
            return Ok(());
        }
        // (at the argument's first `&`, as rustc points; expr_pos is the operand's)
        let mut at = crate::parse::expr_pos(first);
        let mut e = first;
        while let Expr::Ref(m, inner) = e {
            at.col = at.col.saturating_sub(if *m { 5 } else { 1 });
            e = inner;
        }
        Err(self.at(at, format!("the trait bound `{}: {tr}` is not satisfied (E0277)", self.prog.tn(st))))
    }

    /// Whether the declaration of `tr`'s method `m` takes `self` by value (`IntoIterator::into_iter`)
    fn trait_self_by_value(&self, tr: &str, m: &str) -> bool {
        if tr == "IntoIterator" && m == "into_iter" && !self.prog.user_traits.contains("IntoIterator") {
            return true;
        }
        self.prog.traits.get(tr).and_then(|ds| ds.iter().copied().find(|&d| self.prog.names[d as usize].path_tail() == Some(m))).is_some_and(|d| {
            let ds = &self.prog.sigs[d as usize];
            ds.has_self && ds.generics.first().is_some_and(|g| g.0 == "Self") && ds.params.first() == Some(&Ty::Param(0))
        })
    }

    /// How many impls of the generic trait `tr` may be for `st` (up to 2): those whose self type matches it and whose
    /// bounds on the parameters it fixes hold (a bound naming other parameters, `T: From<U>`, may)
    fn trait_impls_for(&self, tr: &str, st: Ty) -> usize {
        let Some(es) = self.prog.impl_targs.get(tr) else { return 0 };
        let bounds = self.prog.impl_targ_bounds.get(tr);
        let mut n = 0;
        for (ei, e) in es.iter().enumerate() {
            let mut sol = vec![None; e.2.max(1)];
            if !self.prog.match_ty(e.0, st, &mut sol) {
                continue;
            }
            let holds = bounds.and_then(|b| b.get(ei)).is_none_or(|ps| ps.iter().enumerate().all(|(pi, bs)| {
                bs.iter().all(|b| b.contains('<') || sol.get(pi).copied().flatten().is_none_or(|t| self.prog.implements(t, b.trim())))
            }));
            if holds {
                n += 1;
                if n > 1 {
                    break;
                }
            }
        }
        n
    }
}

impl Cx<'_> {
    /// Where an inline const `const { .. }` names a local of the code around it (None if it does not, or if it binds
    /// names of its own with a `let` or a closure, which this does not follow)
    pub(crate) fn const_reads_local(&self, c: &Expr) -> Option<Sp> {
        fn walk(e: &Expr, out: &mut Vec<(String, Sp)>, own: &mut bool) {
            match e {
                Expr::Path(None, p) if !p.global && p.segs.len() == 1 && p.segs[0].args.is_empty() => out.push((p.segs[0].name.clone(), p.pos)),
                Expr::Closure(..) | Expr::Let(..) | Expr::Match(..) | Expr::For(..) | Expr::Macro(..) => *own = true,
                Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b) => {
                    for st in &b.stmts {
                        match st {
                            Stmt::Expr(x, _) => walk(x, out, own),
                            _ => *own = true,
                        }
                    }
                }
                e => crate::ast_closure::each_child_pub(e, &mut |x| walk(x, out, own)),
            }
        }
        let (mut names, mut own) = (vec![], false);
        walk(c, &mut names, &mut own);
        if own {
            return None;
        }
        names.into_iter().find(|(n, p)| p.line != 0 && self.lookup(n).is_some()).map(|(_, p)| p)
    }
}

/// t holds a reference (in a fn pointer's parameters, a struct's arguments ..)
fn has_ref(t: Ty, depth: u32) -> bool {
    if depth > 16 {
        return true;
    }
    match t {
        Ty::Ref(..) => true,
        Ty::Ptr(_, i) | Ty::Array(i, _) | Ty::Slice(i) | Ty::Box(i) => has_ref(*i, depth + 1),
        Ty::Fn(f) => f.params.iter().chain([&f.ret]).any(|&x| has_ref(x, depth + 1)),
        _ => false,
    }
}

impl Cx<'_> {
    /// The impl method of trait `tr`'s method `d` for type t has where clauses t does not meet (Program::fn_pred_error)
    /// A where clause of the trait's method decl on `Self::X` that the type a trait object binds X to does not meet
    #[cold]
    #[inline(never)]
    fn dyn_pred_error(&self, decl: u32, binds: &[(String, Ty)]) -> Option<String> {
        let preds = self.prog.fn_preds.get(&decl)?;
        let names: Vec<&str> = self.prog.sigs[decl as usize].generics.iter().map(|g| g.0.as_str()).collect();
        for (syn, _, bounds) in preds {
            let crate::types::TySyn::Assoc(b, name) = syn else { continue };
            let (name, _) = crate::ast_types::split_trait_assoc(name);
            if self.prog.resolve_g(b, &names).ok() != Some(Ty::Param(0)) {
                continue;
            }
            let Some(&(_, bt)) = binds.iter().find(|x| x.0 == name) else { continue };
            for tr in bounds {
                let tname = tr.split('<').next().unwrap_or(tr).trim();
                if self.prog.user_traits.contains(tname) && matches!(self.prog.evaluate(bt, tr), crate::program::Certainty::No) {
                    return Some(format!("the trait bound `{}: {tr}` is not satisfied (E0277)", crate::traits::display_ty(self.prog, bt)));
                }
            }
        }
        None
    }

    /// A where clause of std's comparison traits on other than a parameter, of the method d with these for Self and
    /// its trait's generics, that the types surely do not meet (Cx::lacks_cmp): the type and the trait. With the Self
    /// of an object, `self_free`, one that names Self is left out
    #[cold]
    fn dyn_cmp_pred_lacking(&self, d: u32, args: &[Ty], self_free: bool) -> Option<(Ty, String)> {
        let preds = self.prog.fn_preds.get(&d)?;
        let s = &self.prog.sigs[d as usize];
        let names: Vec<&str> = s.generics.iter().map(|g| g.0.as_str()).collect();
        let other: Vec<Ty> = std::iter::once(Ty::Unit).chain(args.iter().skip(1).copied()).collect();
        preds.iter().find_map(|(syn, qtr, bounds)| {
            let st = self.prog.pred_subject(syn, qtr, s, &names, args)?;
            if self.prog.has_param(st) || self.prog.holds_placeholder(st, 0)
                || self_free && self.prog.pred_subject(syn, qtr, s, &names, &other) != Some(st)
            {
                return None;
            }
            bounds.iter().find_map(|b| {
                let tr = b.split('<').next().unwrap_or(b).trim();
                (matches!(tr, "PartialEq" | "PartialOrd" | "Eq" | "Ord") && !b.contains('<')
                    && !self.prog.user_traits.iter().any(|u| u.rsplit("::").next() == Some(tr))
                    && self.lacks_cmp(st, &|| Some(st), tr, 0))
                .then(|| (st, tr.to_string()))
            })
        })
    }

    /// A bound of std's comparison traits on a generic of the method d past Self, for these arguments, that its
    /// argument surely does not meet (Cx::lacks_cmp): the type and the trait
    #[cold]
    fn dyn_param_cmp_lacking(&self, d: u32, args: &[Ty]) -> Option<(Ty, String)> {
        let s = &self.prog.sigs[d as usize];
        s.generics.iter().zip(args).skip(1).find_map(|((_, bounds), &a)| {
            if self.prog.has_param(a) || self.prog.holds_placeholder(a, 0) {
                return None;
            }
            bounds.iter().find_map(|b| {
                let tr = b.split('<').next().unwrap_or(b).trim();
                (matches!(tr, "PartialEq" | "PartialOrd" | "Eq" | "Ord") && !b.contains('<')
                    && !self.prog.user_traits.iter().any(|u| u.rsplit("::").next() == Some(tr))
                    && self.lacks_cmp(a, &|| Some(a), tr, 0))
                .then(|| (a, tr.to_string()))
            })
        })
    }

    fn impl_method_preds_fail(&self, tr: &str, d: u32, t: Ty) -> bool {
        let Some(m) = self.prog.names[d as usize].path_tail() else { return false };
        (0..self.prog.sigs.len()).any(|i| {
            let s = &self.prog.sigs[i];
            let (Some(st), Some(it)) = (s.self_ty, s.impl_trait.as_deref()) else { return false };
            if it.split('<').next().unwrap_or(it).trim() != tr || self.prog.names[i].path_tail() != Some(m) || !self.prog.fn_preds.contains_key(&(i as u32)) {
                return false;
            }
            let mut sol = vec![None; s.generics.len()];
            if !self.prog.match_ty(st, t, &mut sol) {
                return false;
            }
            let Some(args) = sol.into_iter().collect::<Option<Vec<Ty>>>() else { return false };
            self.prog.fn_pred_error(i as u32, &args).is_some()
        })
    }
}

impl Cx<'_> {
    /// e's type, or for `*z` with none recorded, what z (a reference, a Box, std's Rc / Arc or a guard of a RefCell /
    /// Mutex / RwLock) points to
    pub(crate) fn peek_through_deref(&self, e: &Expr) -> Option<Ty> {
        if let Some(t) = self.peek(e) {
            return Some(t);
        }
        let Expr::Unary(op, z, _) = strip_paren(e) else { return None };
        if op != "*" {
            return None;
        }
        match self.peek(z)? {
            Ty::Ref(_, i) | Ty::Box(i) => Some(*i),
            Ty::Struct(sid) => {
                let base = self.prog.base_of(sid);
                let std = self.prog.struct_item.get(base as usize).is_none_or(|&ii| ii >= self.prog.prelude_from);
                let ptr = matches!(self.prog.structs[base as usize].name.as_str(), "Rc" | "Arc" | "Ref" | "RefMut" | "MutexGuard" | "RwLockReadGuard" | "RwLockWriteGuard");
                (std && ptr).then(|| self.prog.structs[sid as usize].args.first().copied()).flatten()
            }
            _ => None,
        }
    }
}

/// A trait object's principal trait (None for an auto-only object: `dyn Send`, `dyn Sync`, `dyn Send + Sync`) and
/// whether it names Send and Sync.
fn dyn_norm(s: &str) -> (Option<&str>, bool, bool) {
    let (c, send, sync) = crate::types::dyn_autos(s);
    match c {
        "Send" => (None, true, sync),
        "Sync" => (None, send, true),
        c => (Some(c), send, sync),
    }
}

// Vtable literals are unsigned. Bias relative byte offsets so that an embedded table can refer to an earlier one.
const SUPER_VTABLE_BIAS: i64 = 1 << 29;
/// The most supertraits a trait object's vtable embeds the tables of (Cx::vtable_supers)
const VT_SUPERS_MAX: usize = 4096;
const CALLABLE_CAPTURE_OWNER_OFFSET: i32 = 4 * 8;

/// A supertrait an object's vtable embeds the table of (Cx::vtable_supers): the text of its object, what tells it
/// apart from the others, and the trait with its argument types alone
struct VtSuper {
    text: String,
    key: String,
    types: String,
}

/// The trait of an object's text, without its arguments and auto traits (`Foo` of `Foo < u8 > + Send`)
pub(crate) fn dyn_base(object: &str) -> &str {
    let object = crate::types::dyn_autos(object).0;
    object.split('<').next().unwrap_or(object).trim()
}

/// The bindings an object's or a bound's text writes, by name, with their values' texts without spaces (`Out = ()` of
/// `Foo<Out = ()>`)
fn dyn_binding_texts(object: &str) -> Vec<(String, String)> {
    let object = crate::types::dyn_autos(object).0;
    let Some((_, rest)) = object.split_once('<') else { return vec![] };
    let inner = rest.trim_end().strip_suffix('>').unwrap_or(rest);
    let (mut depth, mut cur, mut out) = (0i32, String::new(), vec![]);
    for c in inner.chars().chain([',']) {
        match c {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                if let Some((name, value)) = cur.split_once('=') {
                    out.push((name.trim().to_string(), value.chars().filter(|c| !c.is_whitespace()).collect()));
                }
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    out
}

/// The arguments an object's text writes for its trait's parameters, lifetimes and bindings left out
pub(super) fn dyn_written_args(object: &str) -> Vec<String> {
    let object = crate::types::dyn_autos(object).0;
    let Some((_, rest)) = object.split_once('<') else { return vec![] };
    crate::program::written_type_args(rest.trim_end().strip_suffix('>').unwrap_or(rest)).into_iter().map(String::from).collect()
}

/// Whether a trait or one of its supertraits writes type arguments for a supertrait (Program::trait_super_args)
fn reaches_super_args(prog: &Program, trait_name: &str) -> bool {
    if prog.trait_super_args.is_empty() {
        return false;
    }
    let (mut pending, mut seen) = (vec![trait_name], vec![]);
    while let Some(name) = pending.pop() {
        if seen.contains(&name) {
            continue;
        }
        if prog.trait_super_args.contains_key(name) {
            return true;
        }
        seen.push(name);
        pending.extend(prog.trait_supers.get(name).into_iter().flatten().map(String::as_str));
    }
    false
}

/// Whether trait_name names the trait tr among its supertraits, theirs and so on, by the names as written (std's
/// PartialEq of `trait Foo: PartialEq<i32>`, whose declaration the program may not hold)
pub(crate) fn names_super(prog: &Program, trait_name: &str, tr: &str) -> bool {
    let head = |w: &str| -> String {
        let n = w.split('<').next().unwrap_or(w).trim();
        n.rsplit("::").next().unwrap_or(n).trim().to_string()
    };
    let (mut pending, mut seen) = (vec![trait_name.to_string()], vec![]);
    while let Some(name) = pending.pop() {
        if seen.contains(&name) {
            continue;
        }
        let written = prog.trait_super_args.get(&name).into_iter().flat_map(|(_, ws)| ws.iter());
        for n in prog.trait_supers.get(&name).into_iter().flatten().chain(written).map(|w| head(w)) {
            if n == tr {
                return true;
            }
            pending.push(n);
        }
        seen.push(name);
    }
    false
}

/// A trait's direct supertraits as objects' texts, given the arguments of its own type parameters (args, as text): by
/// name, or as written with the parameters replaced where it writes type arguments (Program::trait_super_args). One
/// that names a parameter args do not give is left out
fn super_edges(prog: &Program, trait_name: &str, args: &[String]) -> Vec<String> {
    let written = prog.trait_super_args.get(trait_name);
    let head = |w: &str| w.split('<').next().unwrap_or(w).trim().to_string();
    let mut out = vec![];
    let mut done: Vec<&str> = vec![];
    let names = prog.trait_supers.get(trait_name).into_iter().flatten().map(String::as_str)
        .chain(written.into_iter().flat_map(|(_, ws)| ws.iter().map(|w| w.split('<').next().unwrap_or(w).trim())));
    for name in names {
        if name.starts_with('#') || done.contains(&name) {
            continue;
        }
        done.push(name);
        let Some((params, ws)) = written.filter(|(_, ws)| ws.iter().any(|w| head(w) == name)) else {
            out.push(name.to_string());
            continue;
        };
        for w in ws.iter().filter(|w| head(w) == name) {
            let mut text = vec![];
            let mut known = true;
            for tok in w.split(' ') {
                match params.iter().position(|p| p == tok) {
                    Some(i) if params.len() == args.len() => text.push(args[i].as_str()),
                    Some(_) => known = false,
                    None => text.push(tok),
                }
            }
            if known {
                out.push(text.join(" "));
            }
        }
    }
    out
}

/// The unique supertraits reachable through edges without type arguments.
fn plain_vtable_supers<'a>(prog: &'a Program, trait_name: &str) -> Vec<&'a str> {
    let mut out = vec![];
    if trait_name.contains(['<', '(']) {
        return out;
    }
    let Some(direct) = prog.trait_supers.get(trait_name) else { return out };
    let mut pending: Vec<&str> = direct.iter().map(String::as_str).collect();
    while let Some(name) = pending.pop() {
        if name != trait_name && !name.contains(['<', '(']) && prog.traits.contains_key(name) && !out.contains(&name) {
            out.push(name);
            pending.extend(prog.trait_supers.get(name).into_iter().flatten().map(String::as_str));
        }
    }
    out
}

/// A type of std whose value changes behind a shared reference (a Cell, an atomic ..), by its struct's name
fn own_interior_mut(base: &str) -> bool {
    matches!(base, "UnsafeCell" | "Cell" | "RefCell" | "Mutex" | "OnceLock" | "OnceCell") || base.starts_with("Atomic")
}

/// Cx::lower_mark: the builder's mark, and what else lowering changes
struct LowerMark {
    b: crate::acg::clif::BuilderMark,
    lens: [usize; 14],
    checked: (Option<crate::ir::Block>, usize),
    dst_hint: Option<Value>,
    pending_pair: Option<(Value, Option<Value>, Ty)>,
    index_panic_block: Option<crate::ir::Block>,
    last_scrut: Option<crate::ir::StackSlot>,
}

/// A concrete type t that surely does not implement std's marker trait tr (Copy, Send, Sync or Unpin), where the program's
/// bounded struct asks it (`MustBeCopy<String>`, `AssertSync<Foo>` of a `struct Foo { p: *const u8 }`). Copy only for
/// the types whose impls are all known: the program's structs and enums, std's owning collections and pointers, and
/// tuples and arrays of them
pub fn marker_surely_lacks(prog: &Program, t: Ty, tr: &str) -> bool {
    match tr {
        "Send" => super::p2_call::surely_not_auto(prog, t, false),
        "Sync" => super::p2_call::surely_not_auto(prog, t, true),
        "Copy" => surely_not_copy(prog, t, 0),
        "Unpin" => prog.not_unpin(t, 0).is_some(),
        _ => false,
    }
}

fn surely_not_copy(prog: &Program, t: Ty, depth: u32) -> bool {
    if depth > 8 {
        return false;
    }
    match t {
        Ty::Box(_) | Ty::Ref(true, _) => true,
        Ty::Array(e, _) => surely_not_copy(prog, *e, depth + 1),
        Ty::Struct(sid) => {
            let sd = &prog.structs[sid as usize];
            if sd.placeholder.is_some() || sd.symbolic || prog.closure_of_struct.contains_key(&prog.base_of(sid)) {
                return false;
            }
            if prog.is_tuple(sid) {
                return sd.fields.iter().any(|f| surely_not_copy(prog, f.1, depth + 1));
            }
            let base = prog.base_of(sid);
            let own = prog.struct_item.get(base as usize).is_some_and(|&i| i < prog.prelude_from);
            if own {
                // (no impl of Copy, or one with a field that is not Copy, or a derived one, which asks it of each type
                // argument, with an argument that is not; a written impl asks what its header says, not read here)
                let derived = prog.derived.get(&base).is_some_and(|d| d.iter().any(|x| x == "Copy"));
                return !prog.impls.contains(&(base, "Copy".to_string()))
                    || sd.fields.iter().chain(sd.variants.iter().flat_map(|v| v.fields.iter())).any(|f| surely_not_copy(prog, f.1, depth + 1))
                    || derived && sd.args.iter().any(|&a| surely_not_copy(prog, a, depth + 1));
            }
            matches!(prog.structs[base as usize].name.as_str(), "String" | "Vec" | "VecDeque" | "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet" | "Rc" | "Arc" | "Cell" | "RefCell" | "Mutex" | "RwLock")
        }
        _ => false,
    }
}
