use std::cell::OnceCell;

use crate::fxhash::{FxMap, FxSet};
use crate::lexer::{ItemKind as SourceKind, SrcItem};
use crate::parse::{
    self, Block, Bound, Expr, Fields, GArg, GParam, Generics, ItemKind, Path, Pos, Seg, Stmt, Ty,
};
use crate::types::{Summary, Ty as ResolvedTy};

#[derive(Default)]
struct TraitMembers {
    types: Vec<String>,
    constants: Vec<String>,
    functions: Vec<String>,
    supers: Vec<(String, Option<String>)>,
}

#[derive(Clone, Eq, Hash, PartialEq)]
struct ProjectionCandidate<'a> {
    name: &'a str,
    standard: bool,
    args: Option<Vec<ResolvedTy>>,
}

#[derive(Default)]
struct ProjectionCandidates<'a> {
    visited: FxSet<ProjectionCandidate<'a>>,
    found: Option<ProjectionCandidate<'a>>,
}

fn standard_members(name: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    crate::prelude::STANDARD_ASSOC_TRAITS
        .iter()
        .find(|item| item.0 == name)
        .map(|&(_, types, supers)| (types, supers))
}

fn standard_path(segs: &[Seg]) -> bool {
    segs.len() > 1 && matches!(segs[0].name.as_str(), "std" | "core" | "alloc")
}

fn unqualified(path: &Path) -> bool {
    !path.global && path.segs.len() == 1
}

fn self_path(ty: &Ty) -> bool {
    parameter_name(ty) == Some("Self")
}

fn parameter_name(ty: &Ty) -> Option<&str> {
    let Ty::Path(None, path) = ty else { return None };
    let [seg] = path.segs.as_slice() else { return None };
    (!path.global && seg.args.is_empty() && seg.fn_args.is_none()).then_some(&seg.name)
}

struct TraitDecl {
    header: usize,
    members_at: Vec<usize>,
    members: OnceCell<Option<TraitMembers>>,
}

struct Check<'s> {
    prog: &'s crate::program::Program,
    src: &'s str,
    items: &'s [SrcItem],
    sums: &'s [Summary],
    traits: FxMap<&'s str, Option<TraitDecl>>,
    shadowing: bool,
}

#[derive(Clone, Copy)]
struct Scope<'a> {
    owner: Option<&'a str>,
    enclosing: &'a [(String, Vec<String>)],
    generics: Option<&'a Generics>,
    check_self: bool,
    trait_header: bool,
    subject_bound: Option<(&'a Path, &'a str, bool)>,
}

impl Scope<'_> {
    fn without_self_diagnostic(self) -> Self {
        Self { check_self: false, ..self }
    }
}

impl<'s> Check<'s> {
    fn from_items(prog: &'s crate::program::Program, src: &'s str, items: &'s [SrcItem], sums: &'s [Summary], shadowing: bool) -> Self {
        let mut traits = FxMap::default();
        for (header, sm) in sums.iter().enumerate() {
            let Some(name) = sm.trait_decl.as_deref() else {
                continue;
            };
            traits.entry(name).and_modify(|decl| *decl = None).or_insert_with(|| {
                Some(TraitDecl { header, members_at: Vec::new(), members: OnceCell::new() })
            });
        }
        for (i, item) in items.iter().enumerate() {
            if let SourceKind::TraitMember(header) = item.kind
                && let Some(name) = sums[header as usize].trait_decl.as_deref()
                && let Some(Some(decl)) = traits.get_mut(name)
            {
                decl.members_at.push(i);
            }
        }
        Self { prog, src, items, sums, traits, shadowing }
    }

    fn read_trait(&self, decl: &TraitDecl) -> Option<TraitMembers> {
        let item = &self.items[decl.header];
        let text = &self.src[item.start..item.end];
        let mut members = TraitMembers::default();
        if !matches!(item.kind, SourceKind::TraitHeader) || super::after_attrs(text).0.contains(':')
        {
            let file = parse::parse_file(&format!("{text}}}")).ok()?;
            let ItemKind::Trait(_, generics, bounds, _) = &file.items.first()?.kind else {
                return None;
            };
            for bound in bounds.iter().chain(
                generics
                    .preds
                    .iter()
                    .filter(|(left, _)| self_path(left))
                    .flat_map(|(_, bounds)| bounds),
            ) {
                if let Bound::Trait(_, path) = bound {
                    // An unresolved supertrait cannot prove an item is absent.
                    let parent = path.segs.last().and_then(|seg| {
                        let name = if standard_path(&path.segs) {
                            format!("std::{}", seg.name)
                        } else if unqualified(path) || matches!(path.segs.as_slice(), [head, _] if head.name == "self" || head.name == "crate") {
                            seg.name.clone()
                        } else {
                            return None;
                        };
                        Some((name, (!seg.args.is_empty()).then(|| seg.text.clone())))
                    });
                    members.supers.push(parent.unwrap_or_default());
                }
            }
        }
        for &i in &decl.members_at {
            let summary = &self.sums[i];
            if let Some((name, _)) = summary.assoc_const_decl.as_deref() {
                members.constants.push(name.clone());
                continue;
            }
            if !summary.assoc_bounds.is_empty() {
                members.types.extend(summary.assoc_bounds.iter().map(|(_, name, _)| name.clone()));
                continue;
            }
            if let [(name, _)] = summary.fns.as_slice() {
                members.functions.push(name.rsplit(':').next().unwrap_or(name).to_string());
                continue;
            }
            // Associated types with defaults do not have an entry in the summary.
            let item = &self.items[i];
            let (text, _) = super::after_attrs(&self.src[item.start..item.end]);
            let first = text.split(|c: char| !(c.is_alphanumeric() || c == '_')).next();
            if !matches!(first, Some("type" | "const")) {
                continue;
            }
            let file = parse::parse_trait_member(text).ok()?;
            match file.items.into_iter().next()?.kind {
                ItemKind::Type(name, ..) => members.types.push(name),
                ItemKind::Const(name, ..) => members.constants.push(name),
                _ => {}
            }
        }
        Some(members)
    }

    fn has_member<'a>(
        &'a self,
        tr: &'a str,
        member: &str,
        types_only: bool,
        seen: &mut FxSet<&'a str>,
    ) -> Option<bool> {
        let member = unraw(member);
        if let Some(decl) = self.traits.get(tr) {
            let decl = decl.as_ref()?;
            let entry = decl.members.get_or_init(|| self.read_trait(decl)).as_ref()?;
            let contains =
                |names: &[String]| names.iter().any(|name| unraw(name) == member);
            if contains(&entry.types) || !types_only && contains(&entry.constants) {
                return Some(true);
            }
            if entry.supers.is_empty() || !seen.insert(tr) {
                return Some(false);
            }
            return self.has_super_member(
                entry.supers.iter().map(|(name, _)| name.as_str()),
                member,
                types_only,
                seen,
            );
        }
        let name = tr.strip_prefix("std::").unwrap_or(tr);
        let (types, supers) = standard_members(name)?;
        if types.contains(&member) {
            return Some(true);
        }
        if supers.is_empty() || !seen.insert(tr) {
            return Some(false);
        }
        self.has_super_member(supers.iter().copied(), member, types_only, seen)
    }

    fn known(&self, tr: &str, member: &str, types_only: bool) -> bool {
        !member.is_empty()
            && self.has_member(tr, member, types_only, &mut FxSet::default()) == Some(true)
    }

    /// Whether trait tr, or one of its supertraits, declares a function of the name. None when that is not known (a
    /// trait of std's, or a supertrait the program does not declare)
    fn has_function<'a>(&'a self, tr: &'a str, member: &str, seen: &mut FxSet<&'a str>) -> Option<bool> {
        let decl = self.traits.get(tr)?.as_ref()?;
        let entry = decl.members.get_or_init(|| self.read_trait(decl)).as_ref()?;
        if entry.functions.iter().any(|name| unraw(name) == member) {
            return Some(true);
        }
        if entry.supers.is_empty() || !seen.insert(tr) {
            return Some(false);
        }
        let mut complete = true;
        for (parent, _) in &entry.supers {
            match self.has_function(parent, member, seen) {
                Some(true) => return Some(true),
                Some(false) => {}
                None => complete = false,
            }
        }
        complete.then_some(false)
    }

    /// What a name that trait tr has no associated type of is instead: rustc's words for a constant or a function of
    /// the name where an associated type was expected, or None
    fn value_member(&self, tr: &str, member: &str) -> Option<&'static str> {
        if self.has_member(tr, member, false, &mut FxSet::default()) == Some(true) {
            return Some("constant");
        }
        (self.has_function(tr, member, &mut FxSet::default()) == Some(true)).then_some("function")
    }

    /// `T::Z` of a type parameter whose bounds' traits, all of them the program's or std's with their members known,
    /// have no associated type Z (`fn f<T: Trait>(_: T::Z)`): rustc's E0220, or "expected type, found constant" where
    /// one of them has a constant of the name (a function too). The parameter's bounds: the item's own (its
    /// declaration and its where clauses), else the enclosing impl's or trait's with the item's where clauses on
    /// it. None when one bound is not such a trait, or the parameter has none (projection_error's)
    fn missing_member(&self, scope: Scope<'_>, parameter: &str, member: &str, desugared: bool) -> Option<String> {
        if parameter == "Self" || self.shadowing {
            return None;
        }
        let member = unraw(member);
        let mut traits: Vec<String> = vec![];
        let mut markers = false;
        let own = scope.generics.filter(|g| g.params.iter().any(|p| matches!(p, GParam::Ty(name, ..) if name == parameter)));
        let declared = own.into_iter().flat_map(|g| g.params.iter()).filter_map(|p| match p {
            GParam::Ty(name, bounds, _) if name == parameter => Some(bounds),
            _ => None,
        });
        // (the item's where clauses, also on an enclosing parameter: `where G: Build` on a method of
        // `impl<G: Visitable>` (petgraph's try_add_edge) bounds G by Build as well)
        let predicates = scope.generics.into_iter().flat_map(|g| g.preds.iter());
        let predicates = predicates.filter_map(|(ty, bounds)| (parameter_name(ty) == Some(parameter)).then_some(bounds));
        for bound in declared.chain(predicates).flatten() {
            match bound {
                Bound::Trait(true, _) => {}
                Bound::Trait(false, path) => {
                    let last = path.segs.last()?;
                    if last.fn_args.is_some() {
                        return None;
                    }
                    if (standard_path(&path.segs) || unqualified(path)) && self.no_assoc_std_trait(&last.name) {
                        markers = true;
                        continue;
                    }
                    traits.push(if standard_path(&path.segs) {
                        format!("std::{}", last.name)
                    } else if unqualified(path) {
                        last.name.clone()
                    } else {
                        return None;
                    });
                }
                _ => {}
            }
        }
        if own.is_none() {
            let (_, bounds) = scope.enclosing.iter().find(|(name, _)| name == parameter)?;
            for bound in bounds {
                if bound.starts_with('\'') || bound.starts_with('?') {
                    continue;
                }
                let tr = bound.split(['<', '(']).next().unwrap_or(bound).trim();
                // (under a binder, Fn sugar, or a path: not read)
                if tr == "for" || bound.contains('(') || tr.contains("::") && tr.strip_prefix("std::").is_none_or(|t| t.contains("::")) {
                    return None;
                }
                if self.no_assoc_std_trait(tr.strip_prefix("std::").unwrap_or(tr)) {
                    markers = true;
                    continue;
                }
                traits.push(tr.to_string());
            }
        }
        if traits.is_empty() && !markers || traits.iter().any(|tr| self.has_member(tr, member, true, &mut FxSet::default()) != Some(false)) {
            return None;
        }
        // (of a bound's associated type bound, `T: Trait<Z: Copy>`, which the parser made `T::Z: Copy`: the trait's)
        let owner = match traits.as_slice() {
            [tr] if desugared => display(tr.strip_prefix("std::").unwrap_or(tr)).to_string(),
            _ => parameter.to_string(),
        };
        Some(match traits.iter().find_map(|tr| self.value_member(tr, member)) {
            Some(kind) => format!("expected type, found {kind}"),
            None => format!("associated type `{}` not found for `{owner}` (E0220)", display(member)),
        })
    }

    /// Whether name is one of std's traits without associated items of a type, which a parameter's bound by it adds no
    /// member to (`T: Copy`): not the program's own trait of the name
    fn no_assoc_std_trait(&self, name: &str) -> bool {
        matches!(name, "Copy" | "Clone" | "Send" | "Sync" | "Sized" | "Unpin") && !self.traits.contains_key(name)
    }

    fn has_super_member<'a>(
        &'a self,
        parents: impl Iterator<Item = &'a str>,
        member: &str,
        types_only: bool,
        seen: &mut FxSet<&'a str>,
    ) -> Option<bool> {
        let mut complete = true;
        for parent in parents {
            match self.has_member(parent, member, types_only, seen) {
                Some(true) => return Some(true),
                Some(false) => {}
                None => complete = false,
            }
        }
        complete.then_some(false)
    }

    fn missing(&self, global: bool, segs: &[Seg], member: &str, types_only: bool) -> bool {
        let Some(last) = segs.last() else {
            return false;
        };
        if standard_path(segs) {
            return self.has_member(
                &format!("std::{}", last.name),
                member,
                types_only,
                &mut FxSet::default(),
            ) == Some(false);
        }
        (!global && segs.len() == 1
            || segs.len() == 2 && matches!(segs[0].name.as_str(), "self" | "crate"))
            && self.has_member(&last.name, member, types_only, &mut FxSet::default()) == Some(false)
    }

    fn candidate_args(
        &self, tr: &str, written: &str, parent: Option<&ProjectionCandidate<'_>>,
    ) -> Option<Vec<ResolvedTy>> {
        let arity = self.prog.trait_parameters(tr).len();
        if arity == 0 {
            return Some(vec![]);
        }
        let (_, args) = crate::ast_summary::bound_args(written)?;
        let names: Vec<_> = parent.into_iter()
            .flat_map(|parent| self.prog.trait_parameters(parent.name))
            .map(String::as_str)
            .collect();
        let values = parent.and_then(|parent| parent.args.as_deref());
        let mut args = args.iter()
            .map(|arg| {
                let ty = self.prog.resolve_g(arg, &names).ok()?;
                Some(values.map_or(ty, |values| self.prog.subst(ty, values)))
            })
            .collect::<Option<Vec<_>>>()?;
        self.prog.fill_trait_type_defaults(tr, ResolvedTy::Param(crate::program::HOLE), &mut args).ok()?;
        (args.len() == arity && args.iter().all(|&arg| !self.prog.has_param(arg))).then_some(args)
    }

    fn multiple_owners<'a>(
        &'a self, name: &'a str, standard: bool, written: &str, parent: Option<&ProjectionCandidate<'_>>,
        member: &str, candidates: &mut ProjectionCandidates<'a>, depth: u32,
    ) -> bool {
        if depth >= 16 || candidates.visited.len() >= 128 {
            return false;
        }
        let local = (!standard).then(|| self.traits.get(name)).flatten();
        let candidate = ProjectionCandidate {
            name,
            standard: local.is_none(),
            args: if local.is_some() { self.candidate_args(name, written, parent) } else { Some(vec![]) },
        };
        if !candidates.visited.insert(candidate.clone()) {
            return false;
        }
        let mut visit = |defines: bool, supers: &mut dyn Iterator<Item = (&'a str, &'a str)>| {
            if defines {
                if let Some(earlier) = &candidates.found
                    && (earlier.name != candidate.name || earlier.standard != candidate.standard
                        || earlier.args.as_ref().zip(candidate.args.as_ref()).is_some_and(|(a, b)| a != b))
                {
                    return true;
                }
                if candidates.found.as_ref().is_none_or(|earlier| earlier.args.is_none()) {
                    candidates.found = Some(candidate.clone());
                }
            }
            for (parent_name, written) in supers {
                let standard_name = parent_name.strip_prefix("std::");
                if self.multiple_owners(standard_name.unwrap_or(parent_name), standard_name.is_some(), written,
                    Some(&candidate), member, candidates, depth + 1)
                {
                    return true;
                }
            }
            false
        };
        if let Some(Some(decl)) = local {
            let Some(members) = decl.members.get_or_init(|| self.read_trait(decl)) else { return false };
            let defines = members.types.iter().any(|name| unraw(name) == member);
            let mut supers = members.supers.iter()
                .map(|(name, written)| (name.as_str(), written.as_deref().unwrap_or(name)));
            return visit(defines, &mut supers);
        }
        local.is_none() && standard_members(name).is_some_and(|(types, parents)| {
            visit(types.contains(&member), &mut parents.iter().map(|&name| (name, name)))
        })
    }

    fn shorthand_needs_check<'a>(
        &'a self,
        parameter: &str,
        member: &str,
        owner: Option<&'a str>,
        bounds: &'a [(String, Vec<String>)],
    ) -> bool {
        let mut roots = bounds.iter().filter(|(name, _)| name == parameter)
            .flat_map(|(_, bounds)| bounds.iter().map(String::as_str));
        let from_owner = owner.filter(|_| parameter == "Self");
        let first = roots.next();
        if roots.next().is_some() || (first.is_some() && from_owner.is_some() && first != from_owner) {
            return true;
        }
        let Some(root) = first.or(from_owner) else { return false };
        if projected_parameter(root, |base, name| base == parameter && name == member) {
            return true;
        }
        let tr = root.split(['<', '(']).next().unwrap_or(root).trim();
        // (one whose trait has no associated type of the name, or is one of std's without any (`T: Clone`):
        // missing_member's)
        if self.prog.gat_declared_of(tr, member)
            || self.has_member(tr, member, true, &mut FxSet::default()) == Some(false)
            || self.no_assoc_std_trait(tr.strip_prefix("std::").unwrap_or(tr))
        {
            return true;
        }
        let Some(Some(decl)) = self.traits.get(tr) else { return false };
        let Some(members) = decl.members.get_or_init(|| self.read_trait(decl)) else { return false };
        // A single bound is ambiguous only if its supertraits contribute more than one candidate.
        !members.supers.is_empty() && self.multiple_owners(
            tr, false, root, None, unraw(member), &mut ProjectionCandidates::default(), 0,
        )
    }

    fn ambiguous(&self, scope: Scope<'_>, parameter: &str, member: &str) -> bool {
        if self.shadowing {
            return false;
        }
        let member = unraw(member);
        let enclosing = scope.enclosing.iter().filter(|(name, _)| name == parameter);
        let declared = scope.generics.into_iter().flat_map(|g| g.params.iter()).filter_map(|p| match p {
            GParam::Ty(name, bounds, _) if name == parameter => Some(bounds),
            _ => None,
        });
        let predicates = scope.generics.into_iter().flat_map(|g| &g.preds)
            .filter_map(|(ty, bounds)| (parameter_name(ty) == Some(parameter)).then_some(bounds));
        let direct_owner = scope.owner.filter(|_| parameter == "Self");
        if direct_owner.is_none() && enclosing.clone().next().is_none() && declared.clone().next().is_none() {
            return false;
        }
        let parsed = declared.chain(predicates).flatten().filter_map(|bound| {
            let Bound::Trait(false, path) = bound else { return None };
            let standard = standard_path(&path.segs);
            if !standard && !unqualified(path) && !matches!(path.segs.as_slice(), [head, _] if head.name == "self" || head.name == "crate") {
                return None;
            }
            let seg = path.segs.last()?;
            Some((seg.name.as_str(), standard, seg.text.as_str()))
        });
        let inherited = enclosing.flat_map(|(_, bounds)| bounds).map(|bound| {
            let tr = bound.split(['<', '(']).next().unwrap_or(bound).trim();
            let standard = tr.strip_prefix("std::").or_else(|| tr.strip_prefix("core::"));
            (standard.unwrap_or(tr), standard.is_some(), bound.as_str())
        });
        let roots = direct_owner.into_iter().map(|tr| (tr, false, tr)).chain(parsed).chain(inherited);
        let mut candidates = ProjectionCandidates::default();
        roots.into_iter().any(|(tr, standard, written)| {
            self.multiple_owners(tr, standard, written, None, member, &mut candidates, 0)
        })
    }

    fn bound(&self, bound: &Bound, scope: Scope<'_>) -> Found {
        let Bound::Trait(_, path) = bound else {
            return None;
        };
        let last = path.segs.last()?;
        // A trait object is unsized even when used as an argument
        // of another trait object behind a pointer.
        if let [GArg::Ty(arg @ Ty::Dyn(_))] = last.args.as_slice()
            && let Some(Some(decl)) = self.traits.get(last.name.as_str())
        {
            let header = &self.items[decl.header];
            let raw = &self.src[header.start..header.end];
            if let Ok(file) = parse::parse_file(&format!("{raw}}}"))
                && let Some(ItemKind::Trait(_, g, ..)) = file.items.first().map(|item| &item.kind)
                && let [GParam::Ty(n, ..)] = g.params.as_slice()
                && !super::param_maybe_unsized(raw, n)
            {
                return Some(Error::new(path.pos, &last.name, format!("the size for values of type `{}` cannot be known at compilation time (E0277)", parse::ty_text(arg))));
            }
        }
        for arg in &last.args {
            if let GArg::Bind(member, value) = arg {
                if self.missing(path.global, &path.segs, member, true) {
                    // (a constant or a function of the name: rustc's words for what it expected instead, at the
                    // binding's type, or at the name of one that bounds it (`Trait<K: Copy>`))
                    let tr = if standard_path(&path.segs) { format!("std::{}", last.name) } else { last.name.clone() };
                    if let Some(kind) = self.value_member(&tr, member) {
                        if matches!(value, Ty::Impl(_)) && parse::bind_is_bound(last, member) {
                            return Some(Error::new(path.pos, member, format!("expected type, found {kind}")));
                        }
                        let at = match value {
                            Ty::Path(None, p) if !p.global && p.segs.first().is_some_and(|s| s.name != *member) => p.segs[0].name.as_str(),
                            _ => member.as_str(),
                        };
                        return Some(Error::new(path.pos, at, format!("expected {kind}, found type")));
                    }
                    return Some(Error::new(
                        path.pos,
                        member,
                        format!(
                            "associated type `{member}` not found for `{}` (E0220)",
                            display(&last.name)
                        ),
                    ));
                }
            }
        }
        self.path_args(path, scope)
    }

    fn subject_bound(&self, bound: &Bound, scope: Scope<'_>, parameter: &str, trait_header: bool) -> Found {
        let Bound::Trait(false, path) = bound else { return self.bound(bound, scope) };
        self.bound(bound, Scope { subject_bound: Some((path, parameter, trait_header)), ..scope })
    }

    fn path_args(&self, path: &Path, scope: Scope<'_>) -> Found {
        path.segs.iter().find_map(|seg| {
            seg.args
                .iter()
                .find_map(|arg| match arg {
                    GArg::Ty(t) | GArg::Bind(_, t) => self.ty(t, scope),
                    _ => None,
                })
                .or_else(|| {
                    seg.fn_args.as_ref().and_then(|(args, ret)| {
                        args.iter()
                            .chain(ret.iter().map(Box::as_ref))
                            .find_map(|t| self.ty(t, scope))
                    })
                })
        })
    }

    /// A qualified projection must be well formed before its impl
    /// can supply a normalized type. In particular, normalization can
    /// erase both the self type and the GAT's own parameters.
    fn projection_obligation(&self, base: &Ty, path: &Path, scope: Scope<'_>) -> Found {
        let [owner, member] = path.segs.as_slice() else { return None };
        if path.global || !owner.args.is_empty() { return None; }
        let decl = self.traits.get(owner.name.as_str())?.as_ref()?;
        let generics = scope.generics?;
        if !generics.preds.is_empty() { return None; }
        if let Some(enclosing) = scope.owner {
            // In a trait signature, <Self::A as B>::C can only
            // satisfy another local trait through C's bounds, a
            // predicate or an applicable impl. Leave unmodelled
            // predicates and possible blanket impls to the solver.
            let Ty::Path(Some(qualifier), projection) = base else { return None };
            let Ty::Path(None, subject) = &**qualifier else { return None };
            let [head, source] = subject.segs.as_slice() else { return None };
            let [tr, ty] = projection.segs.as_slice() else { return None };
            if head.name != "Self" || !tr.args.is_empty() || !ty.args.is_empty() { return None; }
            let header = self.traits.get(enclosing)?.as_ref()?.header;
            let raw = &self.src[self.items[header].start..self.items[header].end];
            if raw.contains("where") || self.prog.bound_has_supertraits(enclosing)
                || self.sums.iter().any(|s| s.impl_trait.as_deref() == Some(&owner.name))
            {
                return None;
            }
            let source_bounds = self.prog.assoc_bounds.get(&(enclosing.to_string(), source.name.clone()))?;
            if !source_bounds.iter().any(|b| b == &tr.name) || source_bounds.iter().any(|b| b.contains('=')) {
                return None;
            }
            let key = (tr.name.clone(), ty.name.clone());
            let bounds = self.prog.assoc_bounds.get(&key)?;
            if !self.prog.assoc_where_unread.contains(&key)
                && !bounds.iter().any(|b| self.prog.bound_implies(b, &[&owner.name], true, 0))
            {
                return Some(Error::new(path.pos, &owner.name,
                    format!("the trait bound `<{} as {}>::{}: {}` is not satisfied (E0277)", parse::ty_text(qualifier), tr.name, ty.name, owner.name)));
            }
            return None;
        }
        if let Some(name) = parameter_name(base)
            && !generics.params.iter().any(|p| matches!(p, GParam::Ty(n, ..) if n == name))
            && name != "Self"
            && let Ok(ty) = self.prog.resolve(&crate::ast_types::tysyn(base, None).ok()?)
            && ty.is_int() && self.prog.tdb.excludes_rigid(self.prog, ty, &owner.name)
        {
            let Ty::Path(None, parameter) = base else { return None };
            return Some(Error::new(parameter.pos, name,
                format!("the trait bound `{}: {}` is not satisfied (E0277)", self.prog.tn(ty), owner.name)));
        }
        if !self.prog.gat_declared_of(&owner.name, &member.name) { return None; }
        for &idx in &decl.members_at {
            let item = &self.items[idx];
            let Ok(file) = parse::parse_trait_member(&self.src[item.start..item.end]) else { continue };
            let Some(ItemKind::Type(n, g, ..)) = file.items.first().map(|item| &item.kind) else { continue };
            if *n != member.name || g.params.len() != member.args.len() { continue; }
            for (param, arg) in g.params.iter().zip(&member.args) {
                let (GParam::Ty(_, bounds, _), GArg::Ty(t)) = (param, arg) else { continue };
                let Some(name) = parameter_name(t) else { continue };
                if !generics.params.iter().any(|p| matches!(p, GParam::Ty(n, bs, _) if n == name && bs.is_empty())) {
                    continue;
                }
                for bound in bounds {
                    if let Bound::Trait(false, p) = bound && unqualified(p)
                        && matches!(p.segs[0].name.as_str(), "Fn" | "FnMut" | "FnOnce")
                        && p.segs[0].fn_args.is_some() && !self.prog.user_traits.contains(&p.segs[0].name)
                    {
                        return Some(Error::new(path.pos, name,
                            format!("expected a `{}` closure, found `{name}` (E0277)", parse::path_text(p))));
                    }
                }
            }
        }
        None
    }

    fn ty(&self, ty: &Ty, scope: Scope<'_>) -> Found {
        match ty {
            Ty::Path(q, path) => {
                let shorthand = match (q.as_deref(), path.segs.as_slice()) {
                    (None, [base, member, ..]) if !path.global && base.args.is_empty() && base.fn_args.is_none() => Some((base.name.as_str(), member)),
                    (Some(base), [member]) => parameter_name(base).map(|name| (name, member)),
                    _ => None,
                };
                if let Some((base, member)) = shorthand {
                    let name = display(&member.name);
                    // Finding T::Item re-enters this bound if it can supply Item.
                    if !self.shadowing
                        && let Some((parent, parameter, trait_header)) = scope.subject_bound
                        && base == parameter
                        && let Some(last) = parent.segs.last()
                        && (standard_path(&parent.segs) || unqualified(parent)
                            || matches!(parent.segs.as_slice(), [head, _] if head.name == "self" || head.name == "crate"))
                    {
                        let tr = if standard_path(&parent.segs) { format!("std::{}", last.name) } else { last.name.clone() };
                        if self.has_member(&tr, &member.name, true, &mut FxSet::default()) == Some(true) {
                            if trait_header && let Some(owner) = scope.owner {
                                return Some(Error::new(Pos::default(), owner, format!("cycle detected when computing the super traits of `{}` with associated type name `{name}` (E0391)", display(owner))));
                            }
                            return Some(Error::new(path.pos, &member.name, format!("cycle detected when computing the bounds for type parameter `{base}` (E0391)")));
                        }
                    }
                    if self.ambiguous(scope, base, &member.name) {
                        return Some(Error::new(path.pos, &member.name, format!("ambiguous associated type `{name}` in bounds of `{base}` (E0221)")));
                    }
                    if q.is_none() && let Some(message) = self.missing_member(scope, base, &member.name, path.pos == Pos::default()) {
                        return Some(Error::new(path.pos, &member.name, message));
                    }
                }
                if let Some(base) = q {
                    // The parser supplies token text for the trait path before `>`.
                    if let Some(index) =
                        path.segs.iter().position(|seg| seg.text.is_empty()).filter(|&i| i != 0)
                    {
                        let member = &path.segs[index].name;
                        if self.missing(path.global, &path.segs[..index], member, true) {
                            let tr = display(&path.segs[index - 1].name);
                            return Some(Error::new(
                                path.pos,
                                member,
                                format!(
                                    "cannot find associated type `{member}` in trait `{tr}` (E0576)"
                                ),
                            ));
                        }
                    }
                    if let Some(found) = self.ty(base, scope).or_else(|| self.projection_obligation(base, path, scope)) {
                        return Some(found);
                    }
                } else if let (Some(tr), [head, last]) =
                    (scope.owner.filter(|_| scope.check_self), path.segs.as_slice())
                    && q.is_none()
                    && !path.global
                    && head.name == "Self"
                    && self.has_member(tr, &last.name, true, &mut FxSet::default()) == Some(false)
                {
                    let message = if self.has_member(tr, &last.name, false, &mut FxSet::default())
                        == Some(true)
                    {
                        format!("expected type, found constant `Self::{}`", last.name)
                    } else {
                        format!("associated type `{}` not found for `Self` (E0220)", last.name)
                    };
                    return Some(Error::new(path.pos, &last.name, message));
                }
                self.path_args(path, scope)
            }
            Ty::Dyn(bounds) | Ty::Impl(bounds) => {
                bounds.iter().find_map(|bound| self.bound(bound, scope))
            }
            Ty::Ref(_, _, inner) | Ty::Ptr(_, inner) | Ty::Slice(inner) | Ty::Array(inner, _) => {
                self.ty(inner, scope)
            }
            Ty::Tuple(types) => types.iter().find_map(|t| self.ty(t, scope)),
            Ty::Fn(args, ret, _) => {
                args.iter().chain([ret.as_ref()]).find_map(|t| self.ty(t, scope))
            }
            _ => None,
        }
    }

    fn generics(&self, generics: &Generics, scope: Scope<'_>) -> Found {
        generics
            .params
            .iter()
            .find_map(|parameter| match parameter {
                GParam::Ty(parameter, bounds, default) => bounds
                    .iter()
                    .find_map(|b| self.subject_bound(b, scope, parameter, false))
                    .or_else(|| default.as_ref().and_then(|t| self.ty(t, scope))),
                GParam::Const(_, ty, _) => self.ty(ty, scope),
                GParam::Lifetime(_) => None,
            })
            .or_else(|| {
                generics.preds.iter().find_map(|(ty, bounds)| {
                    self.ty(ty, scope)
                        .or_else(|| bounds.iter().find_map(|b| {
                            if let Some(parameter) = parameter_name(ty).filter(|&name| {
                                name == "Self" && scope.trait_header
                                    || generics.params.iter().any(|p| matches!(p, GParam::Ty(param, ..) if param == name))
                                    || scope.enclosing.iter().any(|(param, _)| param == name)
                            }) {
                                self.subject_bound(b, scope, parameter, false)
                            } else {
                                self.bound(b, scope)
                            }
                        }))
                })
            })
    }

    fn fields(&self, fields: &Fields, scope: Scope<'_>) -> Found {
        match fields {
            Fields::Unit => None,
            Fields::Tuple(types) => types.iter().find_map(|t| self.ty(t, scope.without_self_diagnostic())),
            Fields::Named(fields) => fields.iter().find_map(|(_, t)| self.ty(t, scope.without_self_diagnostic())),
        }
    }

    fn block(&self, block: &Block, scope: Scope<'_>) -> Found {
        block.stmts.iter().find_map(|stmt| match stmt {
            Stmt::Let(_, ty, init, otherwise, _) => ty
                .as_ref()
                .and_then(|t| self.ty(t, scope.without_self_diagnostic()))
                .or_else(|| init.as_ref().and_then(|e| self.expr(e, scope)))
                .or_else(|| otherwise.as_ref().and_then(|b| self.block(b, scope))),
            Stmt::Expr(expr, _) => self.expr(expr, scope),
            Stmt::Item(_) => None,
        })
    }

    /// `T::Family::CONST` is missing the argument of Family<X>. A
    /// constant whose type is independent of X cannot constrain it.
    fn unconstrained_gat(&self, path: &Path, scope: Scope<'_>) -> Found {
        let [base, family, value] = path.segs.as_slice() else { return None };
        if path.global || path.segs.iter().any(|s| !s.args.is_empty()) {
            return None;
        }
        let g = scope.generics?;
        let bounds = g.params.iter().find_map(|p| match p {
            GParam::Ty(n, bounds, _) if n == &base.name => Some(bounds),
            _ => None,
        })?;
        let [Bound::Trait(false, owner)] = bounds.as_slice() else { return None };
        let tr = &owner.segs.last()?.name;
        if !unqualified(owner) || !self.prog.gat_declared_of(tr, &family.name) {
            return None;
        }
        let decl = self.traits.get(tr.as_str())?.as_ref()?;
        let parse_member = |i: usize| {
            let item = &self.items[i];
            Some(parse::parse_trait_member(&self.src[item.start..item.end]).ok()?.items.into_iter().next()?.kind)
        };
        for &i in &decl.members_at {
            let Some(ItemKind::Type(n, params, traits, _)) = parse_member(i) else { continue };
            if n != family.name || !params.params.iter().any(|p| matches!(p, GParam::Ty(_, _, None))) {
                continue;
            }
            for bound in &traits {
                let Bound::Trait(false, target) = bound else { continue };
                let [seg] = target.segs.as_slice() else { continue };
                let decl = self.traits.get(seg.name.as_str())?.as_ref()?;
                for &j in &decl.members_at {
                    if let Some(ItemKind::Const(n, Some(ty), _)) = parse_member(j)
                        && n == value.name && parameter_name(&ty).is_some_and(|t| ResolvedTy::from_suffix(t).is_some())
                    {
                        return Some(Error::new(path.pos, &family.name, format!("type annotations needed for `{}::{}` (E0282)", base.name, family.name)));
                    }
                }
            }
        }
        None
    }

    fn expr(&self, expr: &Expr, scope: Scope<'_>) -> Found {
        match expr {
            Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b) => return self.block(b, scope),
            Expr::If(cond, yes, no) => {
                return self
                    .expr(cond, scope)
                    .or_else(|| self.block(yes, scope))
                    .or_else(|| no.as_deref().and_then(|e| self.expr(e, scope)));
            }
            Expr::While(_, cond, body) | Expr::For(_, _, cond, body) => {
                return self.expr(cond, scope).or_else(|| self.block(body, scope));
            }
            Expr::Cast(_, ty) if let Some(found) = self.ty(ty, scope.without_self_diagnostic()) => return Some(found),
            Expr::Path(base, path) => {
                if base.is_none() && !self.prog.gat_declared.is_empty()
                    && let Some(error) = self.unconstrained_gat(path, scope)
                {
                    return Some(error);
                }
                let scope = scope.without_self_diagnostic();
                // (`T::A::f()`, an expression's path through T's associated type A: rustc's E0221 where two of T's
                // bounds declare A, as for the type `T::A`, at T)
                if base.is_none() && !path.global
                    && let [parameter, member, _, ..] = path.segs.as_slice()
                    && parameter.args.is_empty() && parameter.fn_args.is_none() && member.args.is_empty()
                    && self.ambiguous(scope, &parameter.name, &member.name)
                {
                    let message = format!("ambiguous associated type `{}` in bounds of `{}` (E0221)", display(&member.name), parameter.name);
                    return Some(Error::new(path.pos, &parameter.name, message));
                }
                return base.as_ref().and_then(|ty| self.ty(ty, scope)).or_else(|| self.path_args(path, scope));
            }
            Expr::MethodCall(_, _, args, _, _) => {
                let scope = scope.without_self_diagnostic();
                if let Some(error) = args.iter().find_map(|arg| match arg {
                    GArg::Ty(ty) | GArg::Bind(_, ty) => self.ty(ty, scope),
                    _ => None,
                }) {
                    return Some(error);
                }
            }
            _ => {}
        }
        let mut found = None;
        crate::ast_closure::each_child_pub(expr, &mut |child| {
            if found.is_none() {
                found = self.expr(child, scope);
            }
        });
        found
    }

    fn item(&self, item: &ItemKind, owner: Option<&str>, enclosing: &[(String, Vec<String>)]) -> Found {
        let generics = match item {
            ItemKind::Fn(sig, _) => Some(&sig.generics),
            ItemKind::Struct(_, g, _)
            | ItemKind::Enum(_, g, _)
            | ItemKind::Union(_, g, _)
            | ItemKind::Impl(g, ..)
            | ItemKind::Trait(_, g, ..)
            | ItemKind::Type(_, g, ..) => Some(g),
            _ => None,
        };
        // A member can give Self additional associated types through its own where clause.
        let check_self = owner.is_some() && generics.is_none_or(|g| !g.preds.iter().any(|(ty, _)| self_path(ty)));
        let owner = match item {
            ItemKind::Trait(name, ..) => Some(name.as_str()),
            _ => owner,
        };
        let scope = Scope { owner, enclosing, generics, check_self, trait_header: matches!(item, ItemKind::Trait(..)), subject_bound: None };
        if let Some(found) = generics.and_then(|g| self.generics(g, scope)) {
            return Some(found);
        }
        match item {
            ItemKind::Fn(sig, body) => sig
                .params
                .iter()
                .map(|(_, t)| t)
                .chain(sig.recv_ty.iter())
                .chain(sig.ret.iter())
                .find_map(|t| self.ty(t, scope))
                .or_else(|| body.as_ref().and_then(|b| self.block(b, scope))),
            ItemKind::Struct(_, _, fields) | ItemKind::Union(_, _, fields) => self.fields(fields, scope),
            ItemKind::Enum(_, _, variants) => {
                variants.iter().find_map(|(_, fields, _)| self.fields(fields, scope))
            }
            ItemKind::Trait(_, _, bounds, _) => {
                bounds.iter().find_map(|b| self.subject_bound(b, scope.without_self_diagnostic(), "Self", true))
            }
            ItemKind::Impl(_, _, ty, _) | ItemKind::Static(_, _, ty, _) => self.ty(ty, scope.without_self_diagnostic()),
            ItemKind::Type(_, _, bounds, ty) => bounds
                .iter()
                .find_map(|b| self.bound(b, scope))
                .or_else(|| ty.as_ref().and_then(|t| self.ty(t, scope))),
            ItemKind::Const(_, Some(ty), _) => self.ty(ty, scope),
            _ => None,
        }
    }
}

/// A name without its raw prefix (`r#type` is `type`): a prefix test, cheaper than a pattern search
fn unraw(name: &str) -> &str {
    name.strip_prefix("r#").unwrap_or(name)
}

fn display(name: &str) -> &str {
    let name = crate::lexer::unhoisted(name);
    name.rsplit_once("__u_")
        .map_or_else(|| name.rsplit("__").next().unwrap_or(name), |(_, plain)| plain)
}

struct Error {
    pos: Pos,
    member: String,
    message: String,
}

type Found = Option<Error>;

impl Error {
    fn new(pos: Pos, member: &str, message: String) -> Self {
        Self { pos, member: member.to_owned(), message }
    }

    fn offset(&self, text: &str) -> usize {
        let line = text
            .split_inclusive('\n')
            .take(self.pos.line.saturating_sub(1) as usize)
            .map(str::len)
            .sum::<usize>();
        let start = line + self.pos.col as usize;
        let Some(tail) = text.get(start..) else {
            return line.min(text.len());
        };
        crate::lexer::tokenize(tail.as_bytes())
            .iter()
            .find_map(|&(kind, lo, hi)| {
                (kind == 0
                    && unraw(&tail[lo..hi]) == unraw(&self.member))
                .then_some(start + lo)
            })
            .unwrap_or(start)
    }
}

fn identifier_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '#')
}

fn leading_identifier(text: &str) -> &str {
    text.trim_start().split(|c: char| !identifier_char(c)).next().unwrap_or("")
}

fn angle_head(text: &str, open: usize) -> (&str, bool) {
    let prefix = text[..open].trim_end();
    let prefix = prefix.strip_suffix("::").map_or(prefix, str::trim_end);
    let name = prefix.rsplit(|c: char| !identifier_char(c)).next().unwrap_or("");
    let qualified = prefix[..prefix.len() - name.len()].trim_end().ends_with("::");
    (name, qualified)
}

fn unchecked_angle_binding(text: &str, open: usize, known: impl Fn(&str) -> bool) -> bool {
    let mut depth = 1;
    let mut argument = open + 1;
    let b = text.as_bytes();
    for (i, &symbol) in b[open + 1..].iter().enumerate() {
        let at = open + i + 1;
        match symbol {
            b'<' => depth += 1,
            b'>' if b[at - 1] != b'-' => {
                depth -= 1;
                if depth == 0 {
                    return false;
                }
            }
            b',' if depth == 1 => argument = at + 1,
            b'=' | b':' if depth == 1 => {
                if symbol == b':' && (b.get(at - 1) == Some(&b':') || b.get(at + 1) == Some(&b':'))
                {
                    continue;
                }
                let left = &text[argument..at];
                if !known(leading_identifier(left)) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

// Reparse an item only when its declarations don't already confirm the member names.
fn candidate<'a>(
    prog: &crate::program::Program,
    text: &str,
    owner: Option<&str>,
    check: impl Fn() -> &'a Check<'a>,
) -> bool {
    let bytes = text.as_bytes();
    if let Some(tr) = owner {
        for at in memchr::memmem::find_iter(bytes, b"Self") {
            if let Some(tail) = text[at + 4..].trim_start().strip_prefix("::")
                && !check().known(tr, leading_identifier(tail), true)
            {
                return true;
            }
        }
    }
    let mut angles = memchr::memchr_iter(b'<', bytes);
    let Some(first) = angles.next() else { return false };
    if memchr::memmem::find(bytes, b" as ").is_some()
        && (text.contains(">::") || text.contains("> ::"))
    {
        return true;
    }
    std::iter::once(first).chain(angles).any(|i| {
        let (name, qualified) = angle_head(text, i);
        let user_trait = prog.user_traits.contains(name);
        if user_trait && text[i + 1..].trim_start().starts_with("dyn ") {
            return true;
        }
        (user_trait || standard_members(name).is_some())
            && unchecked_angle_binding(text, i, |member| {
                !qualified && check().known(name, member, true)
            })
    })
}

fn projected_parameter(text: &str, parameter: impl Fn(&str, &str) -> bool) -> bool {
    memchr::memmem::find_iter(text.as_bytes(), b"::").any(|at| {
        let prefix = text[..at].trim_end();
        let prefix = prefix.strip_suffix('>').map_or(prefix, str::trim_end);
        let name = prefix.rsplit(|ch: char| !identifier_char(ch)).next().unwrap_or("");
        let member = leading_identifier(&text[at + 2..]);
        !name.is_empty() && !member.is_empty() && parameter(name, member)
    })
}

#[cold]
pub(super) fn check(
    prog: &crate::program::Program,
    src: &str,
    original: &str,
    items: &[SrcItem],
    sums: &[Summary],
    external: &[bool],
    marks: &[(usize, usize)],
) -> Option<String> {
    let checker = OnceCell::new();
    let check = || checker.get_or_init(|| {
        let shadowing = original.contains("supertrait_item_shadowing")
            && super::enabled_features(original).iter().any(|feature| feature == "supertrait_item_shadowing");
        Check::from_items(prog, src, items, sums, shadowing)
    });
    for (ii, item) in items.iter().enumerate() {
        if external.get(ii) == Some(&true) || matches!(item.kind, SourceKind::InnerAttr) {
            continue;
        }
        let text = &src[item.start..item.end];
        let (owner, enclosing) = match item.kind {
            SourceKind::TraitMember(i) => (sums[i as usize].trait_decl.as_deref(), sums[i as usize].trait_generics.as_slice()),
            SourceKind::ImplMember(i) => (None, sums[i as usize].impl_generics.as_slice()),
            _ => (None, &[][..]),
        };
        let sm = &sums[ii];
        let parameters = || super::const_generic_parameters(ii, item, sums).map(|(name, _)| name.as_str())
            .chain(sm.adt_generics.iter().map(String::as_str))
            .chain(sm.aliases.iter().flat_map(|(_, names, _)| names.iter().map(String::as_str)));
        let sees_self = owner.is_some() || sm.trait_decl.is_some();
        let shorthand = || {
            // Both projection scans require a path separator. Most
            // signatures and impl members contain none.
            if !text.contains("::") { return false; }
            if !sees_self && parameters().next().is_none() {
                return false;
            }
            let relevant = |name: &str, member: &str| {
                if !(name == "Self" && sees_self || parameters().any(|parameter| parameter == name)) {
                    return false;
                }
                // A function summary includes the enclosing parameters and named where-clause
                // bounds. ADT and alias summaries can leave trait arguments out.
                match sm.fns.as_slice() {
                    [(_, sig)] => check().shorthand_needs_check(name, member, owner, &sig.generics),
                    _ => true,
                }
            };
            projected_parameter(text, relevant)
                || (text.contains("/*") || text.contains("//"))
                    && projected_parameter(&super::blank_comments(text), relevant)
        };
        if !candidate(prog, text, owner, check) && !shorthand() {
            continue;
        }
        let file = match item.kind {
            SourceKind::TraitMember(_) | SourceKind::ImplMember(_) => {
                parse::parse_trait_member(text)
            }
            SourceKind::TraitHeader | SourceKind::ImplHeader => {
                parse::parse_file(&format!("{text}}}"))
            }
            _ => parse::parse_file(text),
        };
        let Ok(file) = file else { continue };
        // An associated type defined as the very projection being
        // normalized cannot make progress, even in an unused impl.
        if let SourceKind::ImplMember(header) = item.kind
            && let Some(ItemKind::Type(n, g, _, Some(Ty::Path(Some(subject), path)))) = file.items.first().map(|i| &i.kind)
            && g.params.is_empty() && path.segs.last().is_some_and(|seg| seg.name == *n && seg.args.is_empty())
        {
            let header = &items[header as usize];
            let raw = &src[header.start..header.end];
            if let Ok(imp) = parse::parse_file(&format!("{raw}}}"))
                && let Some(ItemKind::Impl(generics, Some((false, tr)), ty, _)) = imp.items.first().map(|i| &i.kind)
                && (self_path(subject) || parse::ty_text(subject) == parse::ty_text(ty))
                && path.global == tr.global && path.segs.len() == tr.segs.len() + 1
                && path.segs.iter().zip(&tr.segs).all(|(a,b)| a.text == b.text)
            {
                // A where clause may already supply the projection
                // independently of this impl (e.g. impl<T: Tr> Tr for T).
                let assumes = |bounds: &[Bound]| bounds.iter().any(|b|
                    matches!(b, Bound::Trait(false, p) if p.segs.last().map(|s| &s.name) == tr.segs.last().map(|s| &s.name)));
                if generics.params.iter().any(|p| matches!(p, GParam::Ty(n, bs, _) if parameter_name(ty) == Some(n) && assumes(bs)))
                    || generics.preds.iter().any(|(t, bs)| (self_path(t) || parse::ty_text(t) == parse::ty_text(ty)) && assumes(bs))
                {
                    continue;
                }
                let (line, col) = super::item_pos(src, original, marks, item, 0);
                return Some(format!("{line}:{col}: overflow evaluating the requirement `<{} as {}>::{n}` (E0275)", parse::ty_text(ty), parse::path_text(tr)));
            }
        }
        if let Some(error) = file.items.iter().find_map(|item| check().item(&item.kind, owner, enclosing)) {
            let (line, col) = super::item_pos(src, original, marks, item, error.offset(text));
            return Some(format!("{line}:{col}: {}", error.message));
        }
    }
    None
}
