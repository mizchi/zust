//! Layout checks for the types named by foreign function signatures.

use super::{item_lint_level, item_text};
use crate::fxhash::{FxMap, FxSet};
use crate::lexer::SrcItem;
use crate::parse::{Fields, FnSig, GArg, GParam, Generics, Item, ItemKind, Ty, parse_file, ty_text};

enum Declaration {
    Alias(Ty),
    Struct { fields: Fields, fixed_layout: bool },
    OpenEnum,
    Other,
}

fn fixed_layout(attrs: &[String]) -> bool {
    attrs.iter().any(|attr| {
        let text: String = attr.chars().filter(|ch| !ch.is_whitespace()).collect();
        text.strip_prefix("#[repr(")
            .and_then(|body| body.strip_suffix(")]"))
            .is_some_and(|body| body.split(',').any(|repr| matches!(repr, "C" | "transparent")))
    })
}

fn declaration(item: Item, external: bool) -> Option<(String, Declaration)> {
    let open = external && item.attrs.iter().any(|a| a == "#[ non_exhaustive ]");
    match item.kind {
        ItemKind::Type(name, g, _, Some(ty)) if g.params.is_empty() => Some((name, Declaration::Alias(ty))),
        ItemKind::Struct(name, g, fields) if g.params.is_empty() => {
            Some((name, Declaration::Struct { fields, fixed_layout: !open && fixed_layout(&item.attrs) }))
        }
        // A C-like enum can grow more discriminants without changing
        // layout. New payloads and new fields on a variant are different.
        ItemKind::Enum(name, _, variants) if external && (!item.open_variants.is_empty()
            || open && variants.iter().any(|(_, fields, _)| !matches!(fields, Fields::Unit))) => {
            Some((name, Declaration::OpenEnum))
        }
        ItemKind::Struct(name, ..) | ItemKind::Type(name, ..) | ItemKind::Enum(name, ..) | ItemKind::Union(name, ..) => {
            Some((name, Declaration::Other))
        }
        _ => None,
    }
}

struct LayoutCheck<'a> {
    declarations: &'a FxMap<String, Declaration>,
    maybe_unsized: FxSet<&'a str>,
    declaration: bool,
}

impl<'a> LayoutCheck<'a> {
    fn check(&self, ty: &Ty, depth: u32, argument: bool, visited: &mut FxSet<&'a str>) -> Option<String> {
        if depth == 24 {
            return None;
        }
        match ty {
            Ty::Slice(_) | Ty::Dyn(_) => Some(ty_text(ty)),
            Ty::Tuple(fields) if !fields.is_empty() => Some(ty_text(ty)),
            Ty::Array(..) if argument => Some(ty_text(ty)),
            Ty::Array(element, _) => self.check(element, depth + 1, false, visited),
            Ty::Ref(_, _, target) | Ty::Ptr(_, target) => {
                if self.declaration {
                    self.check(target, depth + 1, false, visited)
                } else {
                    self.is_unsized(target, depth + 1).then(|| ty_text(target))
                }
            }
            Ty::Path(None, path) if !path.global => {
                let [segment] = path.segs.as_slice() else { return None };
                if let Some((name, decl)) = self.declarations.get_key_value(&segment.name) {
                    if !visited.insert(name) {
                        return None;
                    }
                    return match decl {
                        Declaration::Alias(target) => self.check(target, depth + 1, argument, visited),
                        Declaration::OpenEnum | Declaration::Struct { fixed_layout: false, .. } => Some(segment.name.clone()),
                        Declaration::Struct { fields, .. } => match fields {
                            Fields::Named(fields) => fields.iter().find_map(|(_, ty)| self.check(ty, depth + 1, false, visited)),
                            Fields::Tuple(fields) => fields.iter().find_map(|ty| self.check(ty, depth + 1, false, visited)),
                            Fields::Unit => None,
                        },
                        Declaration::Other => None,
                    };
                }
                match (segment.name.as_str(), segment.args.as_slice()) {
                    ("char" | "str", []) => Some(segment.name.clone()),
                    ("Option" | "__core_Option", [GArg::Ty(Ty::Ref(_, _, target))])
                        if self.is_unsized(target, depth + 1) => Some(ty_text(ty)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn is_unsized(&self, ty: &Ty, depth: u32) -> bool {
        if depth == 24 {
            return false;
        }
        match ty {
            Ty::Slice(_) | Ty::Dyn(_) => true,
            Ty::Path(None, path) if !path.global && path.segs.len() == 1 => {
                let name = path.segs[0].name.as_str();
                match self.declarations.get(name) {
                    Some(Declaration::Alias(target)) => self.is_unsized(target, depth + 1),
                    Some(Declaration::Struct { .. } | Declaration::OpenEnum | Declaration::Other) => false,
                    None => name == "str" || self.maybe_unsized.contains(name),
                }
            }
            _ => false,
        }
    }
}

fn maybe_unsized(generics: &Generics) -> FxSet<&str> {
    let optional_sized = |bounds: &[crate::parse::Bound]| bounds.iter().any(|bound| {
        matches!(bound, crate::parse::Bound::Trait(true, path) if path.segs.last().is_some_and(|seg| seg.name == "Sized"))
    });
    let mut names = FxSet::default();
    for parameter in &generics.params {
        if let GParam::Ty(name, bounds, _) = parameter && optional_sized(bounds) {
            names.insert(name.as_str());
        }
    }
    for (ty, bounds) in &generics.preds {
        if let Ty::Path(None, path) = ty
            && let [segment] = path.segs.as_slice()
            && optional_sized(bounds)
        {
            names.insert(segment.name.as_str());
        }
    }
    names
}

fn check_signature(sig: &FnSig, item_line: usize, base_line: usize, check: &LayoutCheck<'_>) -> Option<String> {
    sig.params.iter().map(|(_, ty)| ty).chain(&sig.ret).find_map(|ty| {
        let unsupported = check.check(ty, 0, true, &mut FxSet::default())?;
        let (line, col) = crate::wf::pos_of(ty).map_or((item_line, 1), |p| (p.line as usize, p.col + 1));
        let kind = if check.declaration { "block" } else { "fn" };
        Some(format!("{}:{col}: `extern` {kind} uses type `{unsupported}`, which is not FFI-safe", base_line + line - 1))
    })
}

fn suppressed(attrs: &[String], lint: &str, warn_denied: bool) -> bool {
    let level = attrs.iter().filter_map(|attr| item_lint_level(attr, lint)).last();
    matches!(level, Some("allow" | "expect")) || level == Some("warn") && !warn_denied
}

#[cold]
pub(super) fn first_layout_error(src: &str, items: &[SrcItem], external: &[bool], (blocks, definitions): (bool, bool), warn_denied: bool) -> Option<String> {
    let mut declarations = None;
    for (idx, item) in items.iter().enumerate() {
        if external[idx] { continue; }
        let Some(text) = src.get(item.start..item.end).filter(|text| text.contains("extern")) else { continue };
        let Ok(file) = parse_file(text) else { continue };
        for it in file.items {
            let (foreign, lint, is_declaration) = match &it.kind {
                ItemKind::Extern(foreign, false) if blocks && !suppressed(&it.attrs, "improper_ctypes", warn_denied) => {
                    (foreign.as_slice(), "improper_ctypes", true)
                }
                ItemKind::Fn(sig, _) if definitions && sig.quals.iter().any(|q| {
                    matches!(q.as_str(), "extern " | "extern \"C\"" | "extern \"C-unwind\"" | "extern \"system\"")
                }) => (std::slice::from_ref(&it), "improper_ctypes_definitions", false),
                _ => continue,
            };
            let declarations = declarations.get_or_insert_with(|| items.iter().enumerate().filter_map(|(idx, item)| {
                let text = src.get(item.start..item.end)?;
                let declaration_text = item_text(text);
                if !["struct", "type", "enum", "union"].iter().any(|kw| declaration_text.starts_with(kw)) {
                    return None;
                }
                declaration(parse_file(text).ok()?.items.into_iter().next()?, external[idx])
            }).collect());
            for member in foreign {
                if suppressed(&member.attrs, lint, warn_denied) {
                    continue;
                }
                if let ItemKind::Fn(sig, _) = &member.kind {
                    let check = LayoutCheck { declarations, maybe_unsized: maybe_unsized(&sig.generics), declaration: is_declaration };
                    if let Some(error) = check_signature(sig, member.line as usize, item.line as usize, &check) {
                        return Some(error);
                    }
                }
            }
        }
    }
    None
}
