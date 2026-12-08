use super::{FnSig, HOLE, ITERATOR_ITEM, Program, R, declared_const_param, impl_trait_of, syn_has_assoc};
use crate::lexer::{ItemKind, SrcItem};
use crate::types::{CONST_LEN_BASE, OPAQUE_FROM, OPAQUE_NESTED, OPAQUE_RET, Summary, Ty, TySyn};

impl Program {
    pub(super) fn check_trait_signature_types(&self, items: &[SrcItem], sums: &[Summary], user: usize) -> R<()> {
        for (mi, method) in self.sigs.iter().enumerate() {
            let Some(ii) = self.item_of[mi].map(|i| i as usize).filter(|&i| i < user) else { continue };
            let ItemKind::ImplMember(header) = items[ii].kind else { continue };
            let Some(implemented) = method.impl_trait.as_deref() else { continue };
            let tr = implemented.split('<').next().unwrap_or(implemented).trim();
            let tr = tr.rsplit("::").next().unwrap_or(tr);
            let name = method_name(&self.names[mi]);
            let user_trait = self.user_traits.contains(tr);
            if !user_trait && !matches!((tr, name), ("From", "from") | ("Iterator", "next")) {
                continue;
            }
            let Some(declarations) = self.traits.get(tr) else { continue };
            let find = |name| declarations.iter().find(|&&di| method_name(&self.names[di as usize]) == name);
            let Some(&di) = find(name).or_else(|| {
                let unmangled = name.trim_start_matches("__ref_");
                (unmangled != name).then(|| find(unmangled)).flatten()
            }) else { continue };
            let decl = &self.sigs[di as usize];
            let name = method_name(&self.names[di as usize]);
            let ntrait = self.trait_params.get(tr).map_or(0, Vec::len);
            let impl_params = &sums[header as usize].impl_generics;
            let (Some(decl_own), Some(impl_own)) = (decl.generics.get(ntrait + 1..), method.generics.get(impl_params.len()..)) else { continue };
            if decl_own.len() != impl_own.len() || decl.generics.len().max(method.generics.len()) >= HOLE as usize {
                continue;
            }
            let kind = if method.has_self { "method" } else { "associated function" };
            let mismatched_kind = decl_own.iter().zip(impl_own).any(|((_, ds), (_, ms))| {
                match (declared_const_param(ds), declared_const_param(ms)) {
                    (None, None) => false,
                    (Some(a), Some(b)) => self.const_decl_ty(a).zip(self.const_decl_ty(b)).is_some_and(|(a, b)| a != b),
                    _ => true,
                }
            });
            let line = items[ii].line;
            if mismatched_kind {
                return Err(format!("{line}:1: \u{6}f\u{6}{kind} `{name}` has an incompatible generic parameter for trait `{tr}` (E0053)"));
            }
            if decl.has_self != method.has_self || decl.params.len() != method.params.len() || !method.has_body {
                continue;
            }
            let Some(self_ty) = method.self_ty else { continue };
            let names: Vec<_> = impl_params.iter().map(|(name, _)| name.as_str()).collect();
            let (_, Some(mut trait_args)) = impl_trait_of(self, items, sums, ii, &names) else { continue };

            // The prelude models conversion with a simplified signature. Rust's From<T>
            // instead takes T and returns Self. Iterator::next has one well-defined projection.
            if !user_trait {
                let result = match (tr, &trait_args[..], method.params.as_slice()) {
                    ("From", [want], [got]) if self.signature_type_differs(*want, *got, &method.generics, 0) => Some("p0"),
                    ("From", [_], [_]) if self.signature_type_differs(self_ty, method.ret, &method.generics, 0) => Some("r"),
                    ("Iterator", [], [_]) => self.assoc_of(self_ty, ITERATOR_ITEM)
                        .zip(self.struct_index.get("Option"))
                        .and_then(|(item, &option)| self.instantiate(option, vec![item]).ok())
                        .filter(|&ret| self.signature_type_differs(Ty::Struct(ret), method.ret, &method.generics, 0)).map(|_| "r"),
                    _ => None,
                };
                if let Some(part) = result {
                    return Err(signature_error(line, part, name, tr));
                }
                continue;
            }

            if self.fill_trait_type_defaults(tr, self_ty, &mut trait_args).is_err() || trait_args.len() != ntrait {
                continue;
            }
            if decl_own.iter().chain(impl_own).any(|(name, _)| name.starts_with("__impl")) {
                continue;
            }
            // Rebase the declaration onto the impl's parameters. Parameters introduced by
            // the method are rigid and correspond by position, not by name or use site.
            let args: Vec<_> = std::iter::once(self_ty).chain(trait_args).chain(impl_own.iter().enumerate().map(|(i, (_, bounds))| {
                let index = impl_params.len() + i;
                if declared_const_param(bounds).is_some() {
                    Ty::Array(&Ty::Unit, CONST_LEN_BASE + index as u32)
                } else {
                    Ty::Param(index as u8)
                }
            })).collect();
            let declaration = self.item_of[di as usize].and_then(|i| sums.get(i as usize)).and_then(|s| s.fns.first()).map(|(_, sig)| sig);
            let implementation = sums[ii].fns.first().map(|(_, sig)| sig);
            let differs = |a, b| self.signature_type_differs(self.subst(a, &args), b, &method.generics, 0);
            let parameters = decl.params.iter().zip(&method.params).enumerate().skip(usize::from(decl.has_self));
            for (i, (&a, &b)) in parameters {
                // Substitution can normalize an associated type using another impl of the
                // trait on the same Self type. Check structural differences only where the
                // written signature leaves no projection to select.
                let projects = |sig: Option<&crate::types::SigSyn>| sig.and_then(|sig| sig.params.get(i)).is_some_and(syn_has_assoc);
                if !projects(declaration) && !projects(implementation) && differs(a, b) {
                    return Err(signature_error(line, &format!("p{i}"), name, tr));
                }
            }
            let async_future = |ret| matches!(ret, Ty::Struct(sid) if self.is_async_fut(sid));
            let expected = match declaration.map(|sig| &sig.ret) {
                Some(ret) if syn_has_assoc(ret) => None,
                // The stored signature erases a nested opaque return. Recover its outer shape;
                // the inference holes stand for the opaque types, which the impl may refine.
                Some(TySyn::App(tag, inner)) if tag == OPAQUE_NESTED => inner.first().and_then(|t| {
                    let generics: Vec<_> = decl.generics.iter().map(|(n, _)| n.as_str()).collect();
                    self.resolve_g(t, &generics).ok()
                }),
                Some(TySyn::Named(name)) if name == OPAQUE_RET => None,
                _ if opaque_return(decl) || async_future(decl.ret) => None,
                _ => Some(decl.ret),
            };
            if !opaque_return(method) && !async_future(method.ret) && !implementation.is_some_and(|sig| syn_has_assoc(&sig.ret))
                && expected.is_some_and(|ret| differs(ret, method.ret))
            {
                return Err(signature_error(line, "r", name, tr));
            }
        }
        Ok(())
    }

    fn signature_type_differs(&self, a: Ty, b: Ty, generics: &[(String, Vec<String>)], depth: u32) -> bool {
        if a == b || depth > 16 { return false; }
        let differs = |a, b| self.signature_type_differs(a, b, generics, depth + 1);
        match (a, b) {
            (Ty::Param(HOLE) | Ty::Assoc(_), _) | (_, Ty::Param(HOLE) | Ty::Assoc(_)) | (Ty::Dyn(_), Ty::Dyn(_)) => false,
            (Ty::Struct(a), Ty::Struct(b)) => {
                let (da, db) = (&self.structs[a as usize], &self.structs[b as usize]);
                if self.base_of(a) != self.base_of(b) { return true; }
                // In ADT arguments, const parameters may be stored as parameter indices
                // or as symbolic lengths. Ordinary type parameters remain distinct.
                let as_length = |t| match t {
                    Ty::Param(k) if generics.get(k as usize).is_some_and(|(_, bounds)| declared_const_param(bounds).is_some()) => {
                        Ty::Array(&Ty::Unit, CONST_LEN_BASE + k as u32)
                    }
                    t => t,
                };
                da.args.iter().zip(&db.args).any(|(&a, &b)| differs(as_length(a), as_length(b)))
            }
            (Ty::Ref(am, a), Ty::Ref(bm, b)) | (Ty::Ptr(am, a), Ty::Ptr(bm, b)) => am != bm || differs(*a, *b),
            (Ty::Box(a), Ty::Box(b)) | (Ty::Slice(a), Ty::Slice(b)) => differs(*a, *b),
            (Ty::Array(a, n), Ty::Array(b, m)) => n != m || differs(*a, *b),
            (Ty::Fn(a), Ty::Fn(b)) => a.params.len() != b.params.len()
                || a.params.iter().zip(&b.params).any(|(&a, &b)| differs(a, b)) || differs(a.ret, b.ret),
            _ => true,
        }
    }
}

fn method_name(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name).split('#').next().unwrap_or(name)
}

fn opaque_return(sig: &FnSig) -> bool {
    sig.ret_from & (OPAQUE_FROM | 1 << 63) == OPAQUE_FROM
}

fn signature_error(line: usize, part: &str, method: &str, tr: &str) -> String {
    format!("{line}:1: \u{6}{part}\u{6}method `{method}` has an incompatible type for trait `{tr}` (E0053)")
}
