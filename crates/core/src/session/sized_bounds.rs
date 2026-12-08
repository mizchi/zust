use super::{FxMap, ItemKind, Program, SrcItem, Summary, Ty, bound_trait_name};
use crate::parse::{Bound, GArg, GParam, Generics, ItemKind as ParsedItem, Path, Pos, Ty as ParsedTy};
use crate::types::TySyn;

pub(super) struct TraitArguments<'a> {
    prog: &'a Program,
    src: &'a str,
    items: &'a [SrcItem],
    sums: &'a [Summary],
    declarations: Option<FxMap<&'a str, usize>>,
    allows_unsized: FxMap<usize, Vec<bool>>,
}

impl<'a> TraitArguments<'a> {
    pub(super) fn new(prog: &'a Program, src: &'a str, items: &'a [SrcItem], sums: &'a [Summary]) -> Self {
        Self { prog, src, items, sums, declarations: None, allows_unsized: FxMap::default() }
    }

    pub(super) fn declarations(&mut self) -> &FxMap<&'a str, usize> {
        self.declarations.get_or_insert_with(|| {
            let mut declarations = FxMap::default();
            for (i, summary) in self.sums.iter().enumerate() {
                if let Some(name) = summary.trait_decl.as_deref() {
                    declarations.entry(name).or_insert(i);
                }
            }
            declarations
        })
    }

    pub(super) fn first_unsized(
        &mut self, name: &str, subject: Option<Ty>, mut args: Vec<Option<Ty>>, may_be_unsized: &dyn Fn(Ty) -> bool,
    ) -> Option<Ty> {
        let declarations = self.declarations();
        if let Some(&index) = declarations.get(name) {
            if args.is_empty() && self.sums[index].adt_defaults.is_empty() {
                return None;
            }
            let accepts_unsized = self.allows_unsized.entry(index).or_insert_with(|| {
                let item = &self.items[index];
                let params = self.sums[index].trait_generics.iter().filter(|(name, _)| !name.starts_with('#'));
                let text = &self.src[item.start..item.end];
                if !text.contains('?') {
                    return params.map(|_| false).collect();
                }
                let Some(parsed) = parse_trait(item, text) else { return params.map(|_| true).collect() };
                let Some(ParsedItem::Trait(_, generics, _, _)) = parsed.items.first().map(|i| &i.kind) else {
                    return params.map(|_| true).collect();
                };
                params.map(|(name, _)| param_is_relaxed(generics, name)).collect()
            });
            if let Some(subject) = subject.filter(|_| args.len() < accepts_unsized.len())
                && let Some(mut filled) = args.iter().copied().collect::<Option<Vec<_>>>()
                && self.prog.fill_trait_type_defaults(name, subject, &mut filled).is_ok()
            {
                args.extend(filled.into_iter().skip(args.len()).map(Some));
            }
            return args.into_iter().zip(accepts_unsized.iter()).find_map(|(t, accepts)| t.filter(|&t| !accepts && may_be_unsized(t)));
        }

        // These operator traits declare `Rhs = Self` in Rust. The prelude lowers some of
        // them without a parameter, so its declarations do not describe this default.
        let operator = matches!(name, "Add" | "Sub" | "Mul" | "Div" | "Rem" | "BitAnd" | "BitOr" | "BitXor" | "Shl" | "Shr"
            | "AddAssign" | "SubAssign" | "MulAssign" | "DivAssign" | "RemAssign" | "BitAndAssign" | "BitOrAssign"
            | "BitXorAssign" | "ShlAssign" | "ShrAssign");
        if operator { args.first().copied().unwrap_or(subject).filter(|&t| may_be_unsized(t)) } else { None }
    }

    pub(super) fn bounds(
        &mut self, bounds: &[Bound], subject: Option<Ty>, names: &[&str], may_be_unsized: &dyn Fn(Ty) -> bool,
    ) -> Option<(Pos, Ty)> {
        bounds.iter().find_map(|bound| {
            let Bound::Trait(false, path) = bound else { return None };
            let segment = path.segs.last()?;
            if segment.fn_args.is_some() { return None; }
            let name = bound_trait_name(path)?;
            let args: Vec<_> = segment.args.iter().filter_map(|arg| match arg {
                GArg::Ty(ty) => Some(crate::ast_types::tysyn(ty, Some(&TySyn::Named("Self".into()))).ok()),
                GArg::Const(expr) => Some(crate::ast_types::const_arg_syn(expr).ok()),
                _ => None,
            }).map(|arg| arg.and_then(|ty| self.prog.resolve_g(&ty, names).ok())).collect();
            if (!args.is_empty() || subject.is_some())
                && let Some(found) = self.first_unsized(&name, subject, args, may_be_unsized)
            {
                return Some((path.pos, found));
            }
            self.path_types(path, names, may_be_unsized)
        })
    }

    fn path_types(&mut self, path: &Path, names: &[&str], may_be_unsized: &dyn Fn(Ty) -> bool) -> Option<(Pos, Ty)> {
        path.segs.iter().find_map(|seg| {
            seg.args.iter().find_map(|arg| match arg {
                GArg::Ty(ty) | GArg::Bind(_, ty) => self.ty(ty, names, may_be_unsized).map(|(pos, bad)| (pos.unwrap_or(path.pos), bad)),
                _ => None,
            })
        })
    }

    pub(super) fn ty(&mut self, ty: &ParsedTy, names: &[&str], may_be_unsized: &dyn Fn(Ty) -> bool) -> Option<(Option<Pos>, Ty)> {
        let syn = crate::ast_types::tysyn(ty, Some(&TySyn::Named("Self".into()))).ok();
        if let Some(bad) = syn.and_then(|syn| self.prog.resolve_g(&syn, names).ok())
            .and_then(|ty| self.prog.sized_wf_with(ty, may_be_unsized, 0))
        {
            return Some((crate::wf::pos_of(ty), bad));
        }
        match ty {
            ParsedTy::Impl(bs) | ParsedTy::Dyn(bs) => self.bounds(bs, None, names, may_be_unsized).map(|(p, bad)| (Some(p), bad)),
            ParsedTy::Path(_, path) => self.path_types(path, names, may_be_unsized).map(|(p, bad)| (Some(p), bad)),
            ParsedTy::Ref(_, _, ty) | ParsedTy::Ptr(_, ty) | ParsedTy::Slice(ty) | ParsedTy::Array(ty, _) => self.ty(ty, names, may_be_unsized),
            ParsedTy::Tuple(tys) => tys.iter().find_map(|ty| self.ty(ty, names, may_be_unsized)),
            _ => None,
        }
    }
}

pub(super) fn parse_trait(item: &SrcItem, text: &str) -> Option<crate::parse::File> {
    if item.kind == ItemKind::TraitHeader {
        crate::parse::parse_file(&format!("{text}}}")).ok()
    } else {
        crate::parse::parse_file(text).ok()
    }
}

pub(super) fn param_named(ty: &ParsedTy, name: &str) -> bool {
    matches!(ty, ParsedTy::Path(None, path) if !path.global && path.segs.len() == 1 && path.segs[0].name == name
        && path.segs[0].args.is_empty() && path.segs[0].fn_args.is_none())
}

pub(super) fn param_is_relaxed(generics: &Generics, name: &str) -> bool {
    let relaxed = |bounds: &[Bound]| bounds.iter().any(|b| matches!(b, Bound::Trait(true, p) if p.segs.last().is_some_and(|s| s.name == "Sized")));
    generics.params.iter().any(|p| matches!(p, GParam::Ty(n, bounds, _) if n == name && relaxed(bounds)))
        || generics.preds.iter().any(|(ty, bounds)| param_named(ty, name) && relaxed(bounds))
}
