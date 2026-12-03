//! Exhaustiveness of `match` (E0004): a small version of the usefulness algorithm (Maranget, "Warnings for pattern
//! matching"). Constructors are those of bool, enums (Option, Result ..), structs and tuples; references are looked
//! through (match ergonomics). Fixed-width integer patterns are split into disjoint intervals.
//! Patterns the check does not model (macros and some types of constants, for example) make it give up, so it
//! reports no false errors.

use super::*;
use crate::parse::{Path, Pat};
use crate::program::PPath;
use crate::types::Ty;

/// A pattern reduced to what the check needs
#[derive(Clone)]
enum N {
    Wild,
    /// constructor index of the type, and the sub-patterns (as many as the constructor has fields)
    Ctor(usize, Vec<N>),
    /// a literal of a type with no finite constructors (it covers nothing as a whole): its value as written (an
    /// integer's in decimal), None for a const's
    Lit(Option<String>),
    /// Inclusive endpoints, with the signed domain shifted to start at zero.
    Int(Box<(u128, u128)>),
    Or(Vec<N>),
    /// a slice pattern of `[T]`: its elements, and with a `..` the elements after it (`[a, .., z]`: [a], Some([z])).
    /// Boxed, so N stays as small as before (rows of it are copied and grown in every match's check)
    Slice(Box<(Vec<N>, Option<Vec<N>>)>),
}

/// Gave up (a pattern or type the check does not model)
struct Unknown;

const MAX_WORK: u32 = 20_000;

impl Cx<'_> {
    /// The index of the first arm that no value can reach (the arms before it, without guards, cover all it matches)
    pub(crate) fn unreachable_arm(&self, arms: &[crate::parse::Arm], pats: &[&crate::parse::Pat], ty: Ty) -> Option<usize> {
        let mut rows: Vec<Vec<N>> = vec![];
        let mut work = 0;
        for (i, (a, p)) in arms.iter().zip(pats).enumerate() {
            let q = self.norm(p, ty, 0).ok()?;
            if !rows.is_empty() && !self.useful_q(&rows, &[q.clone()], &[ty], &mut work).ok()? {
                return Some(i);
            }
            if a.guard.is_none() {
                rows.push(vec![q]);
            }
        }
        None
    }

    /// Whether the row q matches a value that none of rows matches
    fn useful_q(&self, rows: &[Vec<N>], q: &[N], tys: &[Ty], work: &mut u32) -> Result<bool, Unknown> {
        *work += 1 + rows.len() as u32;
        if *work > MAX_WORK {
            return Err(Unknown);
        }
        if tys.is_empty() {
            return Ok(rows.is_empty());
        }
        let mut rs: Vec<Vec<N>> = vec![];
        for r in rows {
            expand_or(r, &mut rs);
        }
        let t = tys[0];
        // (a slice's column: one per length up to one past the longest fixed one and at least the longest prefix and
        // suffix of a `..` one; that last length stands for every longer one)
        if let Ty::Slice(e) = Self::strip_ref(t) {
            if matches!(q[0], N::Slice(..)) || rs.iter().any(|r| matches!(r[0], N::Slice(..))) {
                let mut fixed = 0usize;
                let mut var = 0usize;
                for h in rs.iter().map(|r| &r[0]).chain(std::iter::once(&q[0])) {
                    match h {
                        N::Slice(sl) => match &**sl {
                            (v, None) => fixed = fixed.max(v.len() + 1),
                            (a, Some(b)) => var = var.max(a.len() + b.len()),
                        },
                        N::Wild => {}
                        _ => return Err(Unknown),
                    }
                }
                let top = fixed.max(var);
                let expand = |h: &N, k: usize| -> Option<Vec<N>> {
                    match h {
                        N::Wild => Some(vec![N::Wild; k]),
                        N::Slice(sl) => match &**sl {
                            (v, None) => (v.len() == k).then(|| v.clone()),
                            (a, Some(b)) => (a.len() + b.len() <= k).then(|| {
                                let mut out = a.clone();
                                out.extend(std::iter::repeat_n(N::Wild, k - a.len() - b.len()));
                                out.extend_from_slice(b);
                                out
                            }),
                        },
                        _ => None,
                    }
                };
                for k in 0..=top {
                    let Some(mut q2) = expand(&q[0], k) else { continue };
                    q2.extend_from_slice(&q[1..]);
                    let spec: Vec<Vec<N>> = rs
                        .iter()
                        .filter_map(|r| {
                            let mut x = expand(&r[0], k)?;
                            x.extend_from_slice(&r[1..]);
                            Some(x)
                        })
                        .collect();
                    let mut ntys = vec![*e; k];
                    ntys.extend_from_slice(&tys[1..]);
                    if self.useful_q(&spec, &q2, &ntys, work)? {
                        return Ok(true);
                    }
                }
                return Ok(false);
            }
        }
        match &q[0] {
            N::Slice(..) => Err(Unknown),
            N::Or(alts) => {
                for a in alts {
                    let mut q2 = vec![a.clone()];
                    q2.extend_from_slice(&q[1..]);
                    if self.useful_q(&rs, &q2, tys, work)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            N::Int(range) => self.useful_int_query(&rs, &q[1..], &tys[1..], **range, work),
            N::Ctor(c, subs) => {
                let cs = self.ctors(t).ok_or(Unknown)?;
                let fts = &cs.get(*c).ok_or(Unknown)?.1;
                if subs.len() != fts.len() {
                    return Err(Unknown);
                }
                let spec: Vec<Vec<N>> = rs.iter().filter_map(|r| specialize(r, *c, fts.len())).collect();
                let mut q2 = subs.clone();
                q2.extend_from_slice(&q[1..]);
                let mut ntys = fts.clone();
                ntys.extend_from_slice(&tys[1..]);
                self.useful_q(&spec, &q2, &ntys, work)
            }
            // (a literal: the rows with the same literal or a wildcard there go on; another literal does not match it; a
            // const's value, not known, gives up)
            N::Lit(v) => {
                if rs.iter().any(|r| matches!(r[0], N::Ctor(..) | N::Lit(None))) || (v.is_none() && rs.iter().any(|r| matches!(r[0], N::Lit(_)))) {
                    return Err(Unknown);
                }
                let spec: Vec<Vec<N>> = rs
                    .iter()
                    .filter(|r| match &r[0] {
                        N::Wild => true,
                        N::Lit(w) => w == v,
                        _ => false,
                    })
                    .map(|r| r[1..].to_vec())
                    .collect();
                self.useful_q(&spec, &q[1..], &tys[1..], work)
            }
            N::Wild => {
                if rs.iter().any(|r| matches!(r[0], N::Int(..))) {
                    let (_, max) = int_domain(Self::strip_ref(t)).ok_or(Unknown)?;
                    return self.useful_int_query(&rs, &q[1..], &tys[1..], (0, max), work);
                }
                let ctors = self.ctors(t);
                let heads: Vec<usize> = rs.iter().filter_map(|r| if let N::Ctor(c, _) = &r[0] { Some(*c) } else { None }).collect();
                let live = |cs: &Vec<(String, Vec<Ty>)>, c: usize| cs[c].1.iter().all(|&f| self.inhabited(f, 0));
                match &ctors {
                    Some(cs) if (0..cs.len()).all(|c| heads.contains(&c) || !live(cs, c)) => {
                        for (ci, (_, fts)) in cs.iter().enumerate() {
                            if !live(cs, ci) {
                                continue;
                            }
                            let spec: Vec<Vec<N>> = rs.iter().filter_map(|r| specialize(r, ci, fts.len())).collect();
                            let mut q2 = vec![N::Wild; fts.len()];
                            q2.extend_from_slice(&q[1..]);
                            let mut ntys = fts.clone();
                            ntys.extend_from_slice(&tys[1..]);
                            if self.useful_q(&spec, &q2, &ntys, work)? {
                                return Ok(true);
                            }
                        }
                        Ok(false)
                    }
                    _ => {
                        let default: Vec<Vec<N>> = rs.iter().filter(|r| matches!(r[0], N::Wild)).map(|r| r[1..].to_vec()).collect();
                        self.useful_q(&default, &q[1..], &tys[1..], work)
                    }
                }
            }
        }
    }

    fn useful_int_query(&self, rows: &[Vec<N>], q: &[N], tys: &[Ty], range: (u128, u128), work: &mut u32) -> Result<bool, Unknown> {
        for value in integer_partitions(rows, range)? {
            let spec = specialize_integer(rows, value, work)?;
            if self.useful_q(&spec, q, tys, work)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Some(witness) when the arms (those without a guard) do not cover `ty`
    pub(crate) fn non_exhaustive(&self, arms: &[crate::parse::Arm], pats: &[&crate::parse::Pat], ty: Ty) -> Option<String> {
        let pats: Vec<&crate::parse::Pat> = arms.iter().zip(pats).filter_map(|(a, &p)| a.guard.is_none().then_some(p)).collect();
        self.non_exhaustive_pats(&pats, ty)
    }

    /// Some(witness) when the patterns do not cover `ty` (a `let` pattern that is refutable, E0005)
    pub(crate) fn non_exhaustive_pats(&self, pats: &[&crate::parse::Pat], ty: Ty) -> Option<String> {
        self.coverage(pats, ty).flatten()
    }

    /// Some(Some(witness)): not covered; Some(None): covered; None: a pattern the algorithm does not model (a slice
    /// pattern, ..), where the caller must test at run time instead
    pub(crate) fn coverage(&self, pats: &[&crate::parse::Pat], ty: Ty) -> Option<Option<String>> {
        let mut rows = vec![];
        for p in pats {
            rows.push(vec![self.norm(p, ty, 0).ok()?]);
        }
        let mut work = 0;
        match self.useful(&rows, &[ty], &mut work) {
            Ok(Some(w)) => Some(Some(w.into_iter().next().unwrap_or_else(|| "_".into()))),
            Ok(None) => Some(None),
            Err(_) => None,
        }
    }

    fn strip_ref(t: Ty) -> Ty {
        let mut t = t;
        while let Ty::Ref(_, i) = t {
            t = *i;
        }
        t
    }

    /// The constructors of t: (name, field types) each, or None when it has no finite set
    fn ctors(&self, t: Ty) -> Option<Vec<(String, Vec<Ty>)>> {
        match Self::strip_ref(t) {
            Ty::Bool => Some(vec![("false".into(), vec![]), ("true".into(), vec![])]),
            Ty::Unit => Some(vec![("()".into(), vec![])]),
            // (an array of a known, small length: one constructor with an element per field, as a tuple; a slice's
            // length varies and is not modelled)
            Ty::Array(e, n) if n <= 64 => Some(vec![("[]".into(), vec![*e; n as usize])]),
            Ty::Struct(sid) => {
                let sd = &self.prog.structs[sid as usize];
                if sd.symbolic {
                    return None;
                }
                if sd.is_enum {
                    let en = self.prog.structs[self.prog.base_of(sid) as usize].name.clone();
                    Some(sd.variants.iter().map(|v| (format!("{en}::{}", v.name), v.fields.iter().map(|f| f.1).collect())).collect())
                } else if self.prog.unions.contains(&self.prog.structs[self.prog.base_of(sid) as usize].name) {
                    None
                } else {
                    let name = if self.prog.is_tuple(sid) { String::new() } else { self.prog.structs[self.prog.base_of(sid) as usize].name.clone() };
                    Some(vec![(name, sd.fields.iter().map(|f| f.1).collect())])
                }
            }
            _ => None,
        }
    }

    /// Whether a value of t can exist: not `!`, an enum with no variants, or a type that holds one of them
    fn inhabited(&self, t: Ty, depth: u32) -> bool {
        if depth > 8 {
            return true;
        }
        match t {
            Ty::Never => false,
            Ty::Struct(sid) => {
                let sd = &self.prog.structs[sid as usize];
                if sd.symbolic {
                    return true;
                }
                if sd.is_enum {
                    sd.variants.iter().any(|v| v.fields.iter().all(|f| self.inhabited(f.1, depth + 1)))
                } else {
                    sd.fields.iter().all(|f| self.inhabited(f.1, depth + 1))
                }
            }
            // (a reference to an empty type is still a value for the check, as in rustc's patterns)
            _ => true,
        }
    }

    fn variant_index(&self, path: &Path, t: Ty) -> Option<usize> {
        let Ty::Struct(sid) = Self::strip_ref(t) else { return None };
        let (vsid, vi) = self.prog.variant_by_p(&PPath::of(path), self.self_sid)?;
        (self.prog.base_of(vsid) == self.prog.base_of(sid)).then_some(vi)
    }

    fn norm(&self, p: &Pat, t: Ty, depth: u32) -> Result<N, Unknown> {
        if depth > 32 {
            return Err(Unknown);
        }
        let t0 = Self::strip_ref(t);
        if let Some((sign, max)) = int_domain(t0) {
            let point = |e: &crate::parse::Expr| {
                let value = self.integer_pattern_bound(e, t0, sign, max)?;
                Ok(N::Int(Box::new((value, value))))
            };
            if let Some(name) = const_ident_pat(self.prog, p) {
                return point(&path_expr(name));
            }
            match p {
                Pat::Lit(e) => return point(e),
                Pat::Path(path) => return point(&crate::parse::Expr::Path(None, path.clone())),
                Pat::Range(lo, hi, inclusive) => {
                    let bound = |e| self.integer_pattern_bound(e, t0, sign, max);
                    let start = lo.as_deref().map(bound).transpose()?.unwrap_or(0);
                    let end = match hi.as_deref().map(bound).transpose()? {
                        Some(n) if !inclusive => n.checked_sub(1).ok_or(Unknown)?,
                        Some(n) => n,
                        None => max,
                    };
                    if start > end {
                        return Err(Unknown);
                    }
                    return Ok(N::Int(Box::new((start, end))));
                }
                _ => {}
            }
        }
        Ok(match p {
            Pat::Wild | Pat::Rest => N::Wild,
            Pat::Ref(_, inner) => return self.norm(inner, t0, depth + 1),
            Pat::Ident(..) if unit_variant_ident(self.prog, p).is_some() => {
                let path = unit_variant_ident(self.prog, p).unwrap();
                match self.variant_index(&path, t0) {
                    Some(vi) if self.ctors(t0).is_some_and(|cs| cs[vi].1.is_empty()) => N::Ctor(vi, vec![]),
                    _ => return Err(Unknown),
                }
            }
            Pat::Ident(..) if const_lit_pat(self.prog, p).is_some() => {
                if self.ctors(t0).is_some() {
                    return Err(Unknown);
                }
                N::Lit(None)
            }
            // (a const of another type (`FOO` of a struct type): its value is not modeled)
            Pat::Ident(false, false, n, None) if self.prog.const_index.contains_key(n) || self.prog.const_by_last.contains_key(n) => {
                return Err(Unknown);
            }
            Pat::Ident(_, _, _, None) => N::Wild,
            Pat::Ident(_, _, _, Some(sub)) => return self.norm(sub, t0, depth + 1),
            Pat::Lit(e) => {
                let text = match &**e {
                    crate::parse::Expr::Lit(s, _) => s.as_str(),
                    _ => return Err(Unknown),
                };
                match (t0, text) {
                    (Ty::Bool, "false") => N::Ctor(0, vec![]),
                    (Ty::Bool, "true") => N::Ctor(1, vec![]),
                    (t, s) if self.ctors(t).is_none() => N::Lit(Some(wrap_unsigned(lit_value(s), t))),
                    _ => return Err(Unknown),
                }
            }
            Pat::Or(v, _) => {
                let mut out = vec![];
                for q in v {
                    out.push(self.norm(q, t0, depth + 1)?);
                }
                N::Or(out)
            }
            Pat::Tuple(v) => {
                let Some(cs) = self.ctors(t0) else { return Err(Unknown) };
                let [(_, fts)] = &cs[..] else { return Err(Unknown) };
                self.fields_positional(v, fts, 0, depth)?
            }
            Pat::TupleStruct(path, v) => {
                let Some(cs) = self.ctors(t0) else { return Err(Unknown) };
                let ci = if cs.len() == 1 && self.variant_index(path, t0).is_none() { 0 } else { self.variant_index(path, t0).ok_or(Unknown)? };
                self.fields_positional(v, &cs[ci].1, ci, depth)?
            }
            Pat::Struct(path, fs, _) => {
                let Some(cs) = self.ctors(t0) else { return Err(Unknown) };
                let ci = if cs.len() == 1 && self.variant_index(path, t0).is_none() { 0 } else { self.variant_index(path, t0).ok_or(Unknown)? };
                let names: Vec<String> = match t0 {
                    Ty::Struct(sid) => {
                        let sd = &self.prog.structs[sid as usize];
                        if sd.is_enum { sd.variants[ci].fields.iter().map(|f| f.0.clone()).collect() } else { sd.fields.iter().map(|f| f.0.clone()).collect() }
                    }
                    _ => return Err(Unknown),
                };
                let mut subs = vec![N::Wild; names.len()];
                for (n, q) in fs {
                    let i = names.iter().position(|x| x == n).ok_or(Unknown)?;
                    subs[i] = self.norm(q, cs[ci].1[i], depth + 1)?;
                }
                N::Ctor(ci, subs)
            }
            Pat::Path(path) => {
                let Some(cs) = self.ctors(t0) else { return Err(Unknown) };
                match self.variant_index(path, t0) {
                    Some(vi) if cs[vi].1.is_empty() => N::Ctor(vi, vec![]),
                    None if cs.len() == 1 && cs[0].1.is_empty() => N::Ctor(0, vec![]),
                    _ => return Err(Unknown),
                }
            }
            // (`[a, b]` / `[first, .., last]` / `[x, rest @ ..]` against an array: its elements, positionally)
            Pat::Slice(v) if matches!(t0, Ty::Array(_, n) if n <= 64) => {
                let Some(cs) = self.ctors(t0) else { return Err(Unknown) };
                let v: Vec<Pat> = v.iter().map(|q| if matches!(q, Pat::Ident(_, _, _, Some(sub)) if matches!(**sub, Pat::Rest)) { Pat::Rest } else { q.clone() }).collect();
                self.fields_positional(&v, &cs[0].1, 0, depth)?
            }
            // (`[a, b]` / `[x, .., z]` / `[x, rest @ ..]` against a slice: a length, or a least length)
            Pat::Slice(v) if matches!(t0, Ty::Slice(_)) => {
                let Ty::Slice(e) = t0 else { return Err(Unknown) };
                let is_rest = |q: &Pat| matches!(q, Pat::Rest) || matches!(q, Pat::Ident(_, _, _, Some(sub)) if matches!(**sub, Pat::Rest));
                match v.iter().position(is_rest) {
                    Some(r) => {
                        let pre: Vec<N> = v[..r].iter().map(|q| self.norm(q, *e, depth + 1)).collect::<Result<_, _>>()?;
                        let post: Vec<N> = v[r + 1..].iter().map(|q| self.norm(q, *e, depth + 1)).collect::<Result<_, _>>()?;
                        N::Slice(Box::new((pre, Some(post))))
                    }
                    None => N::Slice(Box::new((v.iter().map(|q| self.norm(q, *e, depth + 1)).collect::<Result<_, _>>()?, None))),
                }
            }
            // (ranges, macros: not modelled)
            _ => return Err(Unknown),
        })
    }

    fn integer_pattern_bound(&self, e: &crate::parse::Expr, t: Ty, sign: u128, max: u128) -> Result<u128, Unknown> {
        use crate::parse::Expr;
        let lit = match e {
            Expr::Unary(op, inner, _) if op == "-" => &**inner,
            _ => e,
        };
        match lit {
            Expr::Lit(s, _) => {
                match super::lit::lit(s) {
                    Some(super::lit::Lit::Byte(b)) if t == Ty::U8 && matches!(e, Expr::Lit(..)) => return Ok(u128::from(b)),
                    Some(super::lit::Lit::Int(i)) if i.suffix().is_empty() || Ty::from_suffix(i.suffix()) == Some(t) => {}
                    _ => return Err(Unknown),
                }
            }
            Expr::Path(None, path) => {
                let primitive_bound = matches!(path.segs.as_slice(), [owner, item]
                    if Ty::prim(&owner.name) == Some(t) && matches!(item.name.as_str(), "MIN" | "MAX"));
                let named_bound = self.const_of(e).is_some_and(|ci| {
                    let c = &self.prog.consts[ci as usize];
                    c.ty == t && c.stat.is_none()
                });
                if !primitive_bound && !named_bound {
                    return Err(Unknown);
                }
            }
            _ => return Err(Unknown),
        }
        let value = self.prog.eval_const_as(e, t).map_err(|_| Unknown)? as u128;
        Ok((value & max) ^ sign)
    }

    /// `(a, .., z)` / `V(a, b)`: positional sub-patterns, `..` filled with wildcards
    fn fields_positional(&self, v: &[Pat], fts: &[Ty], ci: usize, depth: u32) -> Result<N, Unknown> {
        let rest = v.iter().position(|p| matches!(p, Pat::Rest));
        let mut subs = vec![N::Wild; fts.len()];
        match rest {
            Some(r) => {
                let post = v.len() - r - 1;
                if r + post > fts.len() {
                    return Err(Unknown);
                }
                for i in 0..r {
                    subs[i] = self.norm(&v[i], fts[i], depth + 1)?;
                }
                for k in 0..post {
                    let fi = fts.len() - post + k;
                    subs[fi] = self.norm(&v[r + 1 + k], fts[fi], depth + 1)?;
                }
            }
            None => {
                if v.len() != fts.len() {
                    return Err(Unknown);
                }
                for (i, q) in v.iter().enumerate() {
                    subs[i] = self.norm(q, fts[i], depth + 1)?;
                }
            }
        }
        Ok(N::Ctor(ci, subs))
    }

    /// Whether the all-wildcard vector is useful against the rows: Some(witness patterns) when it is
    fn useful(&self, rows: &[Vec<N>], tys: &[Ty], work: &mut u32) -> Result<Option<Vec<String>>, Unknown> {
        *work += 1 + rows.len() as u32;
        if *work > MAX_WORK {
            return Err(Unknown);
        }
        if tys.is_empty() {
            return Ok(if rows.is_empty() { Some(vec![]) } else { None });
        }
        // (or-patterns in the first column: one row per alternative)
        let mut rs: Vec<Vec<N>> = vec![];
        for r in rows {
            expand_or(r, &mut rs);
        }
        let t = tys[0];
        if rs.iter().any(|r| matches!(r[0], N::Int(..))) {
            let t = Self::strip_ref(t);
            let (sign, max) = int_domain(t).ok_or(Unknown)?;
            for value in integer_partitions(&rs, (0, max))? {
                let spec = specialize_integer(&rs, value, work)?;
                if let Some(rest) = self.useful(&spec, &tys[1..], work)? {
                    let raw = value ^ sign;
                    let head = if t.signed() {
                        let extended = if value < sign { raw | !max } else { raw };
                        (extended as i128).to_string()
                    } else {
                        raw.to_string()
                    };
                    let mut witness = vec![head];
                    witness.extend(rest);
                    return Ok(Some(witness));
                }
            }
            return Ok(None);
        }
        // (slices: the reachability of arms (useful_q) reads them, not the witnesses of E0004)
        if rs.iter().any(|r| matches!(r[0], N::Slice(..))) {
            return Err(Unknown);
        }
        let ctors = self.ctors(t);
        let heads: Vec<usize> = rs.iter().filter_map(|r| if let N::Ctor(c, _) = &r[0] { Some(*c) } else { None }).collect();
        // (constructors that cannot have a value (`V(!)`, an empty enum's) need no arm)
        let live = |cs: &Vec<(String, Vec<Ty>)>, c: usize| cs[c].1.iter().all(|&f| self.inhabited(f, 0));
        let complete = ctors.as_ref().is_some_and(|cs| (0..cs.len()).all(|c| heads.contains(&c) || !live(cs, c)));
        if let (true, Some(cs)) = (complete, &ctors) {
            for (ci, (cname, fts)) in cs.iter().enumerate() {
                if !live(cs, ci) {
                    continue;
                }
                let spec: Vec<Vec<N>> = rs.iter().filter_map(|r| specialize(r, ci, fts.len())).collect();
                let mut ntys = fts.clone();
                ntys.extend_from_slice(&tys[1..]);
                if let Some(w) = self.useful(&spec, &ntys, work)? {
                    let (args, rest) = w.split_at(fts.len());
                    let mut out = vec![show(cname, args, is_tuple_ty(self.prog, t))];
                    out.extend_from_slice(rest);
                    return Ok(Some(out));
                }
            }
            return Ok(None);
        }
        // (not every constructor appears: the rows whose head is a wildcard decide, and a missing constructor is the
        // witness)
        let default: Vec<Vec<N>> = rs.iter().filter(|r| matches!(r[0], N::Wild)).map(|r| r[1..].to_vec()).collect();
        let Some(w) = self.useful(&default, &tys[1..], work)? else { return Ok(None) };
        let head = match &ctors {
            Some(cs) => {
                let ci = (0..cs.len()).find(|&c| !heads.contains(&c) && live(cs, c)).unwrap_or(0);
                let wild: Vec<String> = vec!["_".into(); cs[ci].1.len()];
                show(&cs[ci].0, &wild, is_tuple_ty(self.prog, t))
            }
            None => "_".into(),
        };
        let mut out = vec![head];
        out.extend(w);
        Ok(Some(out))
    }
}

fn int_domain(t: Ty) -> Option<(u128, u128)> {
    if !t.is_int() || matches!(t, Ty::Isize | Ty::Usize) {
        return None;
    }
    let width = t.bits();
    let max = u128::MAX >> (128 - width);
    let sign = if t.signed() { 1u128 << (width - 1) } else { 0 };
    Some((sign, max))
}

/// Each endpoint is one representative of a partition where the same rows
/// match. Clip the partitions to the query's range.
fn integer_partitions(rows: &[Vec<N>], (lo, hi): (u128, u128)) -> Result<Vec<u128>, Unknown> {
    let mut starts = vec![lo];
    for row in rows {
        match &row[0] {
            N::Wild => {}
            N::Int(range) => {
                let (start, end) = **range;
                if lo < start && start <= hi {
                    starts.push(start);
                }
                if lo <= end && end < hi {
                    starts.push(end + 1);
                }
            }
            _ => return Err(Unknown),
        }
    }
    starts.sort_unstable();
    starts.dedup();
    Ok(starts)
}

fn specialize_integer(rows: &[Vec<N>], value: u128, work: &mut u32) -> Result<Vec<Vec<N>>, Unknown> {
    *work += 1 + rows.len() as u32;
    if *work > MAX_WORK {
        return Err(Unknown);
    }
    Ok(rows.iter().filter(|r| match &r[0] {
        N::Wild => true,
        N::Int(range) => range.0 <= value && value <= range.1,
        _ => false,
    }).map(|r| r[1..].to_vec()).collect())
}

fn is_tuple_ty(prog: &crate::program::Program, t: Ty) -> bool {
    matches!(Cx::strip_ref(t), Ty::Struct(sid) if prog.is_tuple(sid))
}

fn expand_or(r: &[N], out: &mut Vec<Vec<N>>) {
    if r.is_empty() {
        out.push(vec![]);
        return;
    }
    match &r[0] {
        N::Or(alts) => {
            for a in alts {
                let mut x = vec![a.clone()];
                x.extend_from_slice(&r[1..]);
                expand_or(&x, out);
            }
        }
        _ => out.push(r.to_vec()),
    }
}

/// The row specialized for constructor c of arity n (None when its head is another constructor or a literal)
fn specialize(r: &[N], c: usize, n: usize) -> Option<Vec<N>> {
    let mut out = match &r[0] {
        N::Wild => vec![N::Wild; n],
        N::Ctor(k, subs) if *k == c && subs.len() == n => subs.clone(),
        _ => return None,
    };
    out.extend_from_slice(&r[1..]);
    Some(out)
}

fn show(name: &str, args: &[String], tuple: bool) -> String {
    if name == "[]" {
        return format!("[{}]", args.join(", "));
    }
    if args.is_empty() {
        return if tuple { "()".into() } else { name.to_string() };
    }
    format!("{name}({})", args.join(", "))
}

/// an unsigned integer literal's value as the type holds it: `256` of a `u8` is `0`, as rustc compares patterns (a
/// literal out of the type's range is the overflowing_literals lint, which a crate may allow)
fn wrap_unsigned(v: String, t: Ty) -> String {
    let w = t.bits();
    if !matches!(t, Ty::U8 | Ty::U16 | Ty::U32 | Ty::U64 | Ty::Usize) || w >= 128 {
        return v;
    }
    match v.parse::<u128>() {
        Ok(n) => (n & ((1u128 << w) - 1)).to_string(),
        Err(_) => v,
    }
}

/// a literal pattern's value for telling literals apart: an integer's in decimal (`0x2a` is `42`), else its text
fn lit_value(s: &str) -> String {
    let t: String = s.chars().filter(|&c| c != '_').collect();
    let (digits, radix) = match t.get(..2) {
        Some("0x") => (&t[2..], 16),
        Some("0o") => (&t[2..], 8),
        Some("0b") => (&t[2..], 2),
        _ => (&t[..], 10),
    };
    let end = digits.find(|c: char| !c.is_digit(radix)).unwrap_or(digits.len());
    let suffix = &digits[end..];
    let int_suffix = suffix.is_empty() || matches!(suffix, "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "i8" | "i16" | "i32" | "i64" | "i128" | "isize");
    match (end > 0 && int_suffix && !(radix == 10 && digits[..end].starts_with('0') && end > 1 && s.contains('.')), u128::from_str_radix(&digits[..end], radix)) {
        (true, Ok(v)) => v.to_string(),
        _ => s.to_string(),
    }
}
