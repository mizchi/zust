//! Exhaustiveness of `match` (E0004): a small version of the usefulness algorithm (Maranget, "Warnings for pattern
//! matching"). Constructors are those of bool, enums (Option, Result ..), structs and tuples; references are looked
//! through (match ergonomics). Fixed-width integer patterns are split into disjoint intervals. Slices are partitioned
//! by length. Patterns the check cannot model, such as macros and unevaluated constants, skip the diagnostic.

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
    /// A local match sees every constructor. A dependency may add variants
    /// (or fields of a marked variant) without breaking its consumers.
    pub(crate) fn foreign_non_exhaustive(&self, sid: u32) -> &[Option<u64>] {
        let p = self.prog;
        if p.non_exhaustive.is_empty() || p.item_crate.is_empty() {
            return &[];
        }
        let base = p.base_of(sid);
        let Some(open) = p.non_exhaustive.get(&base) else { return &[] };
        let owner = p.item_crate[p.struct_item[base as usize] as usize];
        let caller = p.item_of.get(self.root as usize).copied().flatten().and_then(|i| p.item_crate.get(i as usize));
        if owner != u32::MAX && caller.is_some_and(|&c| c != owner) { open } else { &[] }
    }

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
        if let Ty::Slice(e) = Self::strip_ref(t) {
            // An or-pattern query is checked one alternative at a time below.
            if !matches!(q[0], N::Or(..)) && (matches!(q[0], N::Slice(..)) || rs.iter().any(|r| matches!(r[0], N::Slice(..)))) {
                let top = slice_top(rs.iter().map(|r| &r[0]).chain(std::iter::once(&q[0])))?;
                for k in 0..=top {
                    let Some(mut q2) = slice_fields(&q[0], k) else { continue };
                    q2.extend_from_slice(&q[1..]);
                    let spec = specialize_slice(&rs, k);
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
                    let domain = int_domain(Self::strip_ref(t)).ok_or(Unknown)?;
                    return self.useful_int_query(&rs, &q[1..], &tys[1..], (0, domain.last), work);
                }
                let ctors = self.ctors(t);
                let heads: Vec<usize> = rs.iter().filter_map(|r| if let N::Ctor(c, _) = &r[0] { Some(*c) } else { None }).collect();
                // (through a reference, as in useful: `_` of a `&S` may match whatever S holds)
                let live = |cs: &Vec<(String, Vec<Ty>)>, c: usize| matches!(t, Ty::Ref(..)) || cs[c].1.iter().all(|&f| self.inhabited(f, 0));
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
        let missing = self.non_exhaustive_pats(&pats, ty)?;
        Some(self.missing_patterns(&pats, ty, &missing))
    }

    /// Render additional witnesses only after usefulness has proved a gap.
    /// Nested patterns still use the original recursive witness.
    pub(super) fn missing_patterns(&self, pats: &[&Pat], ty: Ty, fallback: &str) -> String {
        let single = || format!("`{fallback}`");
        let base = Self::strip_ref(ty);
        if !matches!(base, Ty::Slice(..)) && !base.is_int() || matches!(base, Ty::Usize | Ty::Isize) {
            return single();
        }
        let mut rows = vec![];
        for pat in pats {
            let Ok(head) = self.norm(pat, ty, 0) else { return single() };
            expand_or(&[head], &mut rows);
        }
        let prefix = if matches!(ty, Ty::Ref(..)) { "&" } else { "" };
        let mut gaps = vec![];
        if let Some(domain) = int_domain(base) {
            let mut ranges = vec![];
            for row in &rows {
                let N::Int(range) = &row[0] else { return single() };
                ranges.push(**range);
            }
            ranges.sort_unstable();
            let name = self.prog.tn(base);
            let point = |n| format!("{}_{name}", domain.witness(base, n));
            let mut add = |lo, hi| {
                let value = if lo == hi {
                    point(lo)
                } else {
                    let from = if lo == 0 && base.signed() { format!("{name}::MIN") } else { point(lo) };
                    let to = if hi == domain.last { format!("{name}::MAX") } else { point(hi) };
                    format!("{from}..={to}")
                };
                gaps.push(format!("`{prefix}{value}`"));
            };
            let mut next = Some(0u128);
            for (lo, hi) in ranges {
                let Some(start) = next else { break };
                if lo > start { add(start, lo - 1); }
                if hi >= start { next = hi.checked_add(1); }
            }
            if let Some(start) = next.filter(|&n| n <= domain.last) {
                add(start, domain.last);
            }
        } else {
            let Ok(top) = slice_top(rows.iter().map(|r| &r[0])) else { return single() };
            if top == 0 || top > 64 { return single(); }
            for row in &rows {
                let N::Slice(parts) = &row[0] else { return single() };
                if parts.0.iter().chain(parts.1.iter().flatten()).any(|n| !matches!(n, N::Wild)) {
                    return single();
                }
            }
            for len in 0..=top {
                if rows.iter().any(|r| slice_fields(&r[0], len).is_some()) { continue; }
                let mut items = vec!["_"; len];
                if len == top { items.push(".."); }
                gaps.push(format!("`{prefix}[{}]`", items.join(", ")));
            }
        }
        match gaps.len() {
            0 => single(),
            1 => gaps.pop().unwrap(),
            2 | 3 => {
                let last = gaps.pop().unwrap();
                format!("{} and {last}", gaps.join(", "))
            }
            n => format!("{} and {} more", gaps[..3].join(", "), n - 3),
        }
    }

    /// Some(witness) when the patterns do not cover `ty` (a `let` pattern that is refutable, E0005)
    pub(crate) fn non_exhaustive_pats(&self, pats: &[&crate::parse::Pat], ty: Ty) -> Option<String> {
        // A union permits reading any one field. Patterns of different
        // fields are alternatives: complete coverage of one field suffices.
        if let Ty::Struct(id) = Self::strip_ref(ty)
            && !self.prog.unions.is_empty()
            && let base = &self.prog.structs[self.prog.base_of(id) as usize]
            && self.prog.unions.contains(&base.name) && !pats.is_empty()
        {
            let mut groups = std::collections::BTreeMap::<&str, Vec<&Pat>>::new();
            for pat in pats {
                let Pat::Struct(_, fields, _) = pat else { return None };
                let [(name, inner)] = fields.as_slice() else { return None };
                groups.entry(name).or_default().push(inner);
            }
            let mut missing = Vec::new();
            for (name, patterns) in groups {
                let field = self.prog.structs[id as usize].fields.iter().find(|f| f.0 == name)?;
                let witness = self.coverage(&patterns, field.1)??;
                missing.push(format!("{} {{ {name}: {witness} }}", base.name));
            }
            return Some(missing.join("` and `"));
        }
        self.coverage(pats, ty).flatten()
    }

    /// Some(Some(witness)): not covered; Some(None): covered; None: a pattern the algorithm does not model (a slice
    /// pattern, ..), where the caller must test at run time instead
    pub(crate) fn coverage(&self, pats: &[&crate::parse::Pat], ty: Ty) -> Option<Option<String>> {
        // A reference still needs an arm when the referred-to type is empty.
        if pats.is_empty() && matches!(ty, Ty::Ref(..)) {
            return Some(Some("&_".into()));
        }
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

    // An inaccessible field cannot prove a constructor empty from
    // outside its module. Preserve its position for struct patterns,
    // but give it a single opaque inhabited value. The prelude lives
    // outside the source scope table, including Pin's private pointer.
    fn visible_field_type(&self, sid: u32, field: &str, ty: Ty) -> Ty {
        if field == "__pointer" && self.std_struct_name(sid) == "Pin"
            || self.prog.inaccessible_field(sid, field, None).is_some()
        {
            Ty::Unit
        } else {
            ty
        }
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
                    let mut ctors: Vec<_> = sd.variants.iter().map(|v| (format!("{en}::{}", v.name), v.fields.iter().map(|f| f.1).collect())).collect();
                    if self.foreign_non_exhaustive(sid).contains(&None) {
                        // Keep the real variant indices stable. Only a wildcard covers this one.
                        ctors.push(("_".to_owned(), vec![]));
                    }
                    Some(ctors)
                } else if self.prog.unions.contains(&self.prog.structs[self.prog.base_of(sid) as usize].name) {
                    None
                } else {
                    let name = if self.prog.is_tuple(sid) { String::new() } else { self.prog.structs[self.prog.base_of(sid) as usize].name.clone() };
                    Some(vec![(name, sd.fields.iter().map(|f| self.visible_field_type(sid, &f.0, f.1)).collect())])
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
            Ty::Array(element, count) => count == 0 || count >= crate::types::CONST_LEN_BASE || self.inhabited(*element, depth + 1),
            Ty::Struct(sid) => {
                let sd = &self.prog.structs[sid as usize];
                if sd.symbolic || self.prog.unions.contains(&self.prog.structs[self.prog.base_of(sid) as usize].name) {
                    return true;
                }
                if sd.is_enum {
                    self.foreign_non_exhaustive(sid).contains(&None)
                        || sd.variants.iter().any(|v| v.fields.iter().all(|f| self.inhabited(f.1, depth + 1)))
                } else {
                    sd.fields.iter().all(|f| self.inhabited(self.visible_field_type(sid, &f.0, f.1), depth + 1))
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
        if let Some(domain) = int_domain(t0) {
            let point = |e: &crate::parse::Expr| {
                let value = self.integer_pattern_bound(e, t0, domain)?;
                Ok(integer_point(value))
            };
            if let Some(name) = const_ident_pat(self.prog, p) {
                return point(&path_expr(name));
            }
            match p {
                Pat::Lit(e) => return point(e),
                Pat::Path(path) => return point(&crate::parse::Expr::Path(None, path.clone())),
                Pat::Range(lo, hi, inclusive) => {
                    let bound = |e| self.integer_pattern_bound(e, t0, domain);
                    let start = lo.as_deref().map(bound).transpose()?.unwrap_or(0);
                    let end = match hi.as_deref().map(bound).transpose()? {
                        Some(n) if !inclusive && n == domain.first => return Err(Unknown),
                        Some(n) if !inclusive => n - 1,
                        Some(n) => n,
                        None => domain.last,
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
                if matches!(t0, Ty::Array(Ty::U8, _) | Ty::Slice(Ty::U8)) {
                    let name = const_ident_pat(self.prog, p).ok_or(Unknown)?;
                    let c = &self.prog.consts[self.prog.const_index[name] as usize];
                    if c.ty != t {
                        return Err(Unknown);
                    }
                    let lit = const_lit_pat(self.prog, p).ok_or(Unknown)?;
                    return self.norm(&lit, t, depth + 1);
                }
                if self.ctors(t0).is_some() {
                    return Err(Unknown);
                }
                N::Lit(None)
            }
            Pat::Ident(false, false, n, None) if self.prog.const_index.contains_key(n) || self.prog.const_by_last.contains_key(n) => {
                if matches!(t, Ty::Struct(_)) {
                    return self.norm_structural_const(&path_expr(n), t);
                }
                return self.norm_const_sequence(n, t, t0);
            }
            Pat::Ident(_, _, _, None) => N::Wild,
            Pat::Ident(_, _, _, Some(sub)) => return self.norm(sub, t, depth + 1),
            Pat::Lit(e) if matches!(t, Ty::Struct(_)) && matches!(&**e, Expr::Path(..)) => {
                return self.norm_structural_const(e, t);
            }
            Pat::Lit(e) => return self.norm_literal(e, t, t0),
            Pat::Or(v, _) => {
                let mut out = vec![];
                for q in v {
                    out.push(self.norm(q, t, depth + 1)?);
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
            Pat::Struct(path, fs, true) if matches!(t0, Ty::Box(_)) && fs.is_empty()
                && path.segs.last().is_some_and(|s| s.name == "Box") => N::Wild,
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
                let variant = self.variant_index(path, t0);
                if matches!(t, Ty::Struct(_)) && variant.is_none() {
                    let expr = Expr::Path(None, path.clone());
                    if self.const_of(&expr).is_some() {
                        return self.norm_structural_const(&expr, t);
                    }
                }
                let Some(cs) = self.ctors(t0) else { return Err(Unknown) };
                match variant {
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

    /// An evaluated constant contributes the same constructors as a written pattern.
    fn norm_structural_const(&self, pattern: &Expr, ty: Ty) -> Result<N, Unknown> {
        let ci = self.const_of(pattern).ok_or(Unknown)?;
        let c = &self.prog.consts[ci as usize];
        if c.ty != ty || c.stat.is_some() || self.prog.const_generics.contains_key(&ci)
            || self.prog.const_group.contains_key(&ci) || self.prog.size_align(ty).0 > 4096
            || self.non_structural(ty, 0).is_some()
        {
            return Err(Unknown);
        }
        let value = crate::ast_consteval::eval_src(self.prog, &c.expr, ty).map_err(|_| Unknown)?;
        if !value.relocs.is_empty() {
            return Err(Unknown);
        }
        let mut remaining = 256;
        self.norm_const_bytes(ty, &value.bytes, 0, &mut remaining)
    }

    fn norm_const_bytes(&self, ty: Ty, bytes: &[u8], depth: u32, remaining: &mut u32) -> Result<N, Unknown> {
        if depth > 32 || *remaining == 0 {
            return Err(Unknown);
        }
        *remaining -= 1;
        let bits_at = |ty: Ty, offset: usize| {
            let size = self.prog.size_align(ty).0 as usize;
            let raw = bytes.get(offset..offset + size).filter(|raw| raw.len() <= 16).ok_or(Unknown)?;
            let fill = if ty.signed() && raw.last().is_some_and(|byte| byte & 128 != 0) { 255 } else { 0 };
            let mut word = [fill; 16];
            word[..size].copy_from_slice(raw);
            Ok(u128::from_le_bytes(word))
        };
        let bits = |ty: Ty| bits_at(ty, 0);
        if let Some(domain) = int_domain(ty) {
            return Ok(integer_point(domain.encode(bits(ty)?)));
        }
        Ok(match ty {
            Ty::Unit => N::Ctor(0, vec![]),
            Ty::Bool if matches!(bytes.first(), Some(0 | 1)) => N::Ctor(bytes[0] as usize, vec![]),
            Ty::Array(element, len) if len <= 64 => {
                let size = self.prog.size_align(*element).0 as usize;
                let fields = (0..len as usize).map(|i| {
                    self.norm_const_bytes(*element, bytes.get(i * size..).ok_or(Unknown)?, depth + 1, remaining)
                }).collect::<Result<Vec<_>, _>>()?;
                N::Ctor(0, fields)
            }
            Ty::Struct(sid) => {
                let sd = &self.prog.structs[sid as usize];
                let base = self.prog.base_of(sid);
                if sd.symbolic || self.prog.unions.contains(&self.prog.structs[base as usize].name)
                    || self.non_structural(ty, depth).is_some()
                {
                    return Err(Unknown);
                }
                let (index, fields) = match sd.variants.as_slice() {
                    _ if !sd.is_enum => (0, &sd.fields),
                    [variant] => (0, &variant.fields),
                    variants => {
                        let discr = if sd.nullable_fn_pointer {
                            (bits(Ty::Usize)? != 0) as i128
                        } else if let Some((offset, scalar, none, empty)) = sd.discriminant_niche() {
                            i128::from(empty) ^ (bits_at(scalar, offset as usize)? != u128::from(none)) as i128
                        } else {
                            bits(sd.tag)? as i128
                        };
                        let (index, variant) = variants.iter().enumerate().find(|(_, v)| v.discr == discr).ok_or(Unknown)?;
                        (index, &variant.fields)
                    }
                };
                let fields = fields.iter().map(|&(_, ty, offset)| {
                    self.norm_const_bytes(ty, bytes.get(offset as usize..).ok_or(Unknown)?, depth + 1, remaining)
                }).collect::<Result<Vec<_>, _>>()?;
                N::Ctor(index, fields)
            }
            _ => return Err(Unknown),
        })
    }

    fn norm_literal(&self, expr: &Expr, ty: Ty, base: Ty) -> Result<N, Unknown> {
        let Expr::Lit(text, _) = expr else { return Err(Unknown) };
        Ok(match (base, text.as_str()) {
            (Ty::Bool, "false") => N::Ctor(0, vec![]),
            (Ty::Bool, "true") => N::Ctor(1, vec![]),
            (Ty::Array(Ty::U8, _) | Ty::Slice(Ty::U8), s) if matches!(ty, Ty::Ref(..)) && s.starts_with('b') => {
                let Some(Lit::ByteStr(bytes)) = lit::lit(s) else { return Err(Unknown) };
                return Self::fixed_sequence(base, bytes.into_iter().map(|b| integer_point(u128::from(b))));
            }
            (t, s) if self.ctors(t).is_none() => N::Lit(Some(wrap_unsigned(lit_value(s), t))),
            _ => return Err(Unknown),
        })
    }

    fn norm_const_sequence(&self, name: &str, ty: Ty, base: Ty) -> Result<N, Unknown> {
        let elem = match base {
            Ty::Array(elem, _) | Ty::Slice(elem) if elem.is_int() || matches!(elem, Ty::Bool | Ty::Struct(_) | Ty::Ref(_, Ty::Str)) => *elem,
            _ => return Err(Unknown),
        };
        let &ci = self.prog.const_index.get(name).ok_or(Unknown)?;
        let c = &self.prog.consts[ci as usize];
        if c.stat.is_some() || c.ty != ty {
            return Err(Unknown);
        }
        let expr = crate::parse::parse_expr(&c.expr).map_err(|_| Unknown)?;
        let init = match (c.ty, strip_paren(&expr)) {
            (Ty::Ref(..), Expr::Ref(false, inner)) => strip_paren(inner),
            (Ty::Array(..), init) => init,
            _ => return Err(Unknown),
        };
        let Expr::Array(values) = init else { return Err(Unknown) };
        if values.len() > 64 {
            return Err(Unknown);
        }
        let elem_base = Self::strip_ref(elem);
        let elements = values.iter().map(|value| {
            let value = strip_paren(value);
            if let Some(domain) = int_domain(elem_base) {
                self.integer_pattern_bound(value, elem_base, domain).map(integer_point)
            } else if let (Ty::Struct(sid), Expr::Path(None, path)) = (elem, value) {
                let index = self.variant_index(path, elem).ok_or(Unknown)?;
                let variant = self.prog.structs[sid as usize].variants.get(index).ok_or(Unknown)?;
                if !variant.fields.is_empty() { return Err(Unknown); }
                Ok(N::Ctor(index, Vec::new()))
            } else {
                self.norm_literal(value, elem, elem_base)
            }
        }).collect::<Result<Vec<_>, _>>()?;
        Self::fixed_sequence(base, elements.into_iter())
    }

    fn fixed_sequence(ty: Ty, elements: impl ExactSizeIterator<Item = N>) -> Result<N, Unknown> {
        let len = elements.len();
        if len > 64 {
            return Err(Unknown);
        }
        match ty {
            Ty::Array(_, n) if n as usize == len => Ok(N::Ctor(0, elements.collect())),
            Ty::Slice(_) => Ok(N::Slice(Box::new((elements.collect(), None)))),
            _ => Err(Unknown),
        }
    }

    fn integer_pattern_bound(&self, e: &crate::parse::Expr, t: Ty, domain: IntegerDomain) -> Result<u128, Unknown> {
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
        Ok(domain.encode(value))
    }

    /// Compare the same normalized inclusive integer intervals used by
    /// usefulness. A single uncovered integer is suspicious only when
    /// the preceding pattern has an exclusive upper bound.
    pub(crate) fn range_endpoint_lint(&self, arms: &[crate::parse::Arm], pats: &[&Pat], ty: Ty) -> Option<(usize, &'static str)> {
        int_domain(Self::strip_ref(ty))?;
        let denied = |i: usize, scopes: &[crate::program::LintScope]| {
            let (line, col) = self.origin.diagnostic_pos(arms[i].pos);
            crate::program::Program::denied_at(scopes, (line, col.saturating_sub(1)))
        };
        let mut intervals = Vec::new();
        for (i, pat) in pats.iter().enumerate() {
            if arms[i].guard.is_some() { continue; }
            if let Ok(N::Int(bounds)) = self.norm(pat, ty, 0) {
                let (lo, hi) = *bounds;
                intervals.push((lo, hi, i));
            }
        }
        intervals.sort_unstable();
        for pair in intervals.windows(2) {
            let [(lo, hi, i), (start, end, j)] = *pair else { continue };
            if lo < hi && start < end && hi == start && denied(i.max(j), &self.prog.range_overlap_lints) {
                return Some((i.max(j), "multiple patterns overlap on their endpoints"));
            }
            if hi.checked_add(2) == Some(start) && matches!(pats[i], Pat::Range(_, Some(_), false))
                && denied(i, &self.prog.range_gap_lints)
                && !intervals.iter().any(|&(a, b, _)| a <= hi + 1 && b > hi)
            {
                return Some((i, "multiple ranges are one apart"));
            }
        }
        None
    }

    /// Compare range endpoints using the same integer ordering as coverage.
    pub(crate) fn range_pattern_order(&self, lo: &Expr, hi: &Expr, t: Ty) -> Option<std::cmp::Ordering> {
        let bound = |e: &Expr| {
            if let Some(domain) = int_domain(t) {
                return self.integer_pattern_bound(e, t, domain).ok();
            }
            match e {
                Expr::Lit(s, _) => match super::lit::lit(s)? {
                    super::lit::Lit::Char(c) => Some(u128::from(c)),
                    _ => None,
                },
                Expr::Path(None, _) => {
                    let c = &self.prog.consts[self.const_of(e)? as usize];
                    if c.ty != Ty::Char || c.stat.is_some() {
                        return None;
                    }
                    self.prog.eval_const_as(e, t).ok().map(|value| value as u128)
                }
                _ => None,
            }
        };
        Some(bound(lo)?.cmp(&bound(hi)?))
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
            let domain = int_domain(t).ok_or(Unknown)?;
            for value in integer_partitions(&rs, (0, domain.last))? {
                let spec = specialize_integer(&rs, value, work)?;
                if let Some(rest) = self.useful(&spec, &tys[1..], work)? {
                    let head = domain.witness(t, value);
                    let mut witness = vec![head];
                    witness.extend(rest);
                    return Ok(Some(witness));
                }
            }
            return Ok(None);
        }
        if rs.iter().any(|r| matches!(r[0], N::Slice(..))) {
            let Ty::Slice(e) = Self::strip_ref(t) else { return Err(Unknown) };
            let top = slice_top(rs.iter().map(|r| &r[0]))?;
            // Keep each witness row bounded, as for fixed-length arrays.
            if top > 64 {
                return Err(Unknown);
            }
            for len in 0..=top {
                let spec = specialize_slice(&rs, len);
                let mut ntys = vec![*e; len];
                ntys.extend_from_slice(&tys[1..]);
                if let Some(witness) = self.useful(&spec, &ntys, work)? {
                    let (elements, tail) = witness.split_at(len);
                    let head = show("[]", elements, false);
                    let head = if matches!(t, Ty::Ref(..)) { format!("&{head}") } else { head };
                    let mut out = vec![head];
                    out.extend_from_slice(tail);
                    return Ok(Some(out));
                }
            }
            return Ok(None);
        }
        let ctors = self.ctors(t);
        let heads: Vec<usize> = rs.iter().filter_map(|r| if let N::Ctor(c, _) = &r[0] { Some(*c) } else { None }).collect();
        // Through a reference the payload may not be read. A missing
        // variant cannot be ruled out merely by its uninhabited field.
        let live = |cs: &Vec<(String, Vec<Ty>)>, c: usize| matches!(t, Ty::Ref(..)) || cs[c].1.iter().all(|&f| self.inhabited(f, 0));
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

fn integer_point(value: u128) -> N {
    N::Int(Box::new((value, value)))
}

#[derive(Clone, Copy)]
struct IntegerDomain {
    sign: u128,
    mask: u128,
    first: u128,
    last: u128,
}

impl IntegerDomain {
    fn encode(self, raw: u128) -> u128 {
        ((raw & self.mask) ^ self.sign) + self.first
    }

    fn witness(self, ty: Ty, value: u128) -> String {
        if value < self.first {
            return "..isize::MIN".into();
        }
        let value = value - self.first;
        if value > self.mask {
            return if ty == Ty::Isize { "isize::MAX.." } else { "usize::MAX.." }.into();
        }
        let raw = value ^ self.sign;
        if ty.signed() {
            let extended = if value < self.sign { raw | !self.mask } else { raw };
            (extended as i128).to_string()
        } else {
            raw.to_string()
        }
    }
}

fn int_domain(t: Ty) -> Option<IntegerDomain> {
    if !t.is_int() {
        return None;
    }
    let width = t.bits();
    let mask = u128::MAX >> (128 - width);
    let sign = if t.signed() { 1u128 << (width - 1) } else { 0 };
    // Reserve one representative past isize::MIN and the pointer-sized maximums.
    // An open end is required to cover each of those representatives.
    let first = u128::from(t == Ty::Isize);
    let last = mask + first + u128::from(matches!(t, Ty::Usize | Ty::Isize));
    Some(IntegerDomain { sign, mask, first, last })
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

/// The last length represents every longer slice. It must be longer than all fixed patterns and leave
/// disjoint space for the longest prefix and suffix, even when those come from different patterns.
fn slice_top<'a>(heads: impl Iterator<Item = &'a N>) -> Result<usize, Unknown> {
    let mut fixed = 0;
    let mut prefix = 0;
    let mut suffix = 0;
    for head in heads {
        match head {
            N::Slice(fields) => match &**fields {
                (items, None) => fixed = fixed.max(items.len() + 1),
                (before, Some(after)) => {
                    prefix = prefix.max(before.len());
                    suffix = suffix.max(after.len());
                }
            },
            N::Wild => {}
            _ => return Err(Unknown),
        }
    }
    Ok(fixed.max(prefix + suffix))
}

fn slice_fields(head: &N, len: usize) -> Option<Vec<N>> {
    match head {
        N::Wild => Some(vec![N::Wild; len]),
        N::Slice(fields) => match &**fields {
            (items, None) => (items.len() == len).then(|| items.clone()),
            (before, Some(after)) if before.len() + after.len() <= len => {
                let mut expanded = before.clone();
                expanded.extend(std::iter::repeat_n(N::Wild, len - before.len() - after.len()));
                expanded.extend_from_slice(after);
                Some(expanded)
            }
            _ => None,
        },
        _ => None,
    }
}

fn specialize_slice(rows: &[Vec<N>], len: usize) -> Vec<Vec<N>> {
    rows.iter().filter_map(|row| {
        let mut fields = slice_fields(&row[0], len)?;
        fields.extend_from_slice(&row[1..]);
        Some(fields)
    }).collect()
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
