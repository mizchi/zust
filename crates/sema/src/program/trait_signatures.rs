use super::{FnSig, HOLE, ITERATOR_ITEM, Program, R, declared_const_param, syn_has_assoc, syn_names};
use crate::lexer::SrcItem;
use crate::types::{CONST_LEN_BASE, OPAQUE_FROM, OPAQUE_NESTED, OPAQUE_RET, Summary, Ty, TySyn};

impl Program {
    pub(super) fn check_trait_signature_types(&self, items: &[SrcItem], sums: &[Summary], methods: &[(usize, usize)], dependency_items: &[bool]) -> R<()> {
        for &(mi, ii) in methods {
            if dependency_items.get(ii) == Some(&true) { continue; }
            let crate::lexer::ItemKind::ImplMember(header) = items[ii].kind else { continue };
            let method = &self.sigs[mi];
            let Some(implemented) = method.impl_trait.as_deref() else { continue };
            let tr = trait_name(implemented);
            let user_trait = self.user_traits.contains(tr);
            let name = method_name(&self.names[mi]);
            let implementation = sums[ii].fns.first().map(|(_, sig)| sig);
            let impl_opaques = implementation.map_or(0, |sig| sig.argument_opaques as usize);
            // Hash's prelude declaration preserves the named generic parameter of the Rust method.
            let hash_opaque = !user_trait && (tr, name) == ("Hash", "hash") && impl_opaques != 0;
            // (an impl for a reference names its methods `__ref_m`)
            let operator = !user_trait && operator_method(tr).is_some_and(|m| name.trim_start_matches("__ref_") == m);
            if !user_trait && !hash_opaque && !operator && !matches!((tr, name), ("From", "from") | ("Iterator", "next")) {
                continue;
            }
            let implementation_header = &sums[header as usize];
            let impl_params = &implementation_header.impl_generics;
            let line = items[ii].line;
            if operator {
                if let Some(part) = self.operator_signature_mismatch(method, implementation_header, tr) {
                    return Err(signature_error(line, part, name.trim_start_matches("__ref_"), tr));
                }
                continue;
            }
            if !user_trait && !hash_opaque {
                if !method.has_body || method.generics.len() != impl_params.len() { continue; }
                let (Some(self_ty), [parameter]) = (method.self_ty, method.params.as_slice()) else { continue };
                let part = match (tr, name, method.has_self, implementation_header.impl_trait_args.as_slice()) {
                    ("From", "from", false, [expected]) => {
                        // The prelude's simplified From declaration does not have Rust's types.
                        let names: Vec<_> = impl_params.iter().map(|(name, _)| name.as_str()).collect();
                        let Ok(expected) = self.resolve_g(expected, &names) else { continue };
                        if self.signature_type_differs(expected, *parameter, &method.generics, 0) { Some("p0") }
                        else if self.signature_type_differs(self_ty, method.ret, &method.generics, 0) { Some("r") }
                        else { None }
                    }
                    ("Iterator", "next", true, []) => {
                        let Some(item) = self.assoc_of(self_ty, ITERATOR_ITEM) else { continue };
                        let Some(&option) = self.struct_index.get("Option") else { continue };
                        // A return type already elaborated to Option<Item> proves the match
                        // without constructing a second instance of the same type.
                        if let Ty::Struct(sid) = method.ret && self.base_of(sid) == option
                            && self.structs[sid as usize].args.as_slice() == [item]
                        {
                            continue;
                        }
                        self.instantiate(option, vec![item]).ok()
                            .filter(|&ret| self.signature_type_differs(Ty::Struct(ret), method.ret, &method.generics, 0))
                            .map(|_| "r")
                    }
                    _ => None,
                };
                if let Some(part) = part { return Err(signature_error(line, part, name, tr)); }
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
            if let Some(error) = method_arity_mismatch(Some(line), tr, name, decl, method) {
                return Err(error);
            }
            let ntrait = self.trait_params.get(tr).map_or(0, Vec::len);
            let (Some(decl_own), Some(impl_own)) = (decl.generics.get(ntrait + 1..), method.generics.get(impl_params.len()..)) else { continue };
            if decl.generics.len().max(method.generics.len()) >= HOLE as usize {
                continue;
            }
            let kind = if method.has_self { "method" } else { "associated function" };
            let declaration = self.item_of[di as usize].and_then(|i| sums.get(i as usize)).and_then(|s| s.fns.first()).map(|(_, sig)| sig);
            let decl_opaques = declaration.map_or(0, |sig| sig.argument_opaques as usize);
            if decl_own.len() != impl_own.len() {
                for (is_const, parameter_kind) in [(false, "type"), (true, "const")] {
                    let count = |generics: &[(String, Vec<String>)]| {
                        generics.iter().filter(|(_, bounds)| declared_const_param(bounds).is_some() == is_const).count()
                    };
                    let (expected, actual) = (count(decl_own), count(impl_own));
                    if expected != actual {
                        let describe = |n| if n == 1 { "parameter" } else { "parameters" };
                        return Err(format!("{line}:1: \u{6}f\u{6}{kind} `{name}` has {actual} {parameter_kind} {} but its trait declaration has {expected} {parameter_kind} {} (E0049)", describe(actual), describe(expected)));
                    }
                }
                continue;
            }
            let mismatched_kind = decl_own.iter().zip(impl_own).any(|((_, ds), (_, ms))| {
                match (declared_const_param(ds), declared_const_param(ms)) {
                    (None, None) => false,
                    (Some(a), Some(b)) => self.const_decl_ty(a).zip(self.const_decl_ty(b)).is_some_and(|(a, b)| a != b),
                    _ => true,
                }
            });
            if mismatched_kind {
                return Err(format!("{line}:1: \u{6}f\u{6}{kind} `{name}` has an incompatible generic parameter for trait `{tr}` (E0053)"));
            }
            if !method.has_body {
                continue;
            }
            if impl_opaques != decl_opaques {
                let message = format!("{kind} `{name}` has incompatible signature for trait (E0643)");
                let Some(first_opaque) = impl_own.len().checked_sub(impl_opaques.max(decl_opaques)) else { continue };
                let Some((parameter, _)) = impl_own.get(first_opaque) else { continue };
                if impl_opaques < decl_opaques {
                    return Err(format!("{line}:1: \u{5}{parameter}\u{5}{message}"));
                }
                let position = implementation.and_then(|sig| sig.params.iter().position(|ty| syn_names(ty, parameter)));
                let part = position.map_or_else(|| "f".to_string(), |i| format!("p{i}"));
                return Err(format!("{line}:1: \u{6}{part}\u{6}{message}"));
            }
            if hash_opaque { continue; }
            let first = usize::from(decl.has_self);
            let nested_opaque = |sig: Option<&crate::types::SigSyn>| sig.is_some_and(|s| matches!(&s.ret, TySyn::App(tag, _) if tag == OPAQUE_NESTED));
            let same_concrete = |a, b| a == b && !self.has_param(a);
            let same_return = same_concrete(decl.ret, method.ret) && !nested_opaque(declaration) && !nested_opaque(implementation);
            // Matching concrete types need no substitution of the impl's trait arguments.
            if same_return && decl.params.iter().zip(&method.params).skip(first).all(|(&a, &b)| same_concrete(a, b)) {
                continue;
            }
            let Some(self_ty) = method.self_ty else { continue };
            let mut trait_args = Vec::new();
            if !implementation_header.impl_trait_args.is_empty() {
                let impl_param = |name: &str| {
                    impl_params.iter().position(|(param, _)| param == name).map(|i| Ty::Param(i as u8))
                };
                let Ok(args) = implementation_header.impl_trait_args.iter().map(|ty| {
                    self.resolve_with(ty, &impl_param).map(|arg| signature_const_arg(arg, impl_params))
                }).collect::<R<Vec<_>>>() else { continue };
                trait_args = args;
            }

            if trait_args.len() < ntrait && self.fill_trait_type_defaults(tr, self_ty, &mut trait_args).is_err() {
                continue;
            }
            if trait_args.len() != ntrait {
                continue;
            }
            // Rebase the declaration onto the impl's parameters. Parameters introduced by
            // the method are rigid and correspond by position, not by name or use site.
            let nargs = 1 + trait_args.len() + impl_own.len();
            let arguments = std::iter::once(self_ty).chain(trait_args).chain(impl_own.iter().enumerate().map(|(i, (_, bounds))| {
                let index = impl_params.len() + i;
                if declared_const_param(bounds).is_some() {
                    Ty::Array(&Ty::Unit, CONST_LEN_BASE + index as u32)
                } else {
                    Ty::Param(index as u8)
                }
            }));
            let mut inline = [Ty::Unit; 6];
            let remaining;
            let args = if let Some(args) = inline.get_mut(..nargs) {
                for (slot, ty) in args.iter_mut().zip(arguments) { *slot = ty; }
                &*args
            } else {
                remaining = arguments.collect::<Vec<_>>();
                &remaining
            };
            let differs = |a, b| self.signature_type_differs(self.subst(a, args), b, &method.generics, 0);
            // (a trait without arguments has one impl for a Self type: the declaration's projections of the trait's
            // own associated types from Self (`fn a(&self) -> Self::A`) are this impl's, which the substitution takes.
            // Only where the types differ: the definitions of the name are read then)
            let own_projections = |t: &TySyn| ntrait == 0 && self.only_own_self_projections(t, tr, self_ty);
            let self_projections = |t: &TySyn| ntrait == 0 && only_self_projections_written(t);
            let parameters = decl.params.iter().zip(&method.params).enumerate().skip(first);
            // (the impl writes its own value of the trait's `Self::X` there, as written: the same type. The impl's
            // `type X = ..;` are its member items beside this one)
            let impl_assocs = || -> Vec<&crate::types::AssocSyn> {
                let member = |j: usize| matches!(items[j].kind, crate::lexer::ItemKind::ImplMember(h) if h == header);
                let mut lo = ii;
                while lo > 0 && member(lo - 1) { lo -= 1; }
                let mut hi = ii + 1;
                while hi < items.len() && member(hi) { hi += 1; }
                (lo..hi).flat_map(|j| sums[j].assocs.iter()).collect()
            };
            let same_as_written = |d: Option<&TySyn>, m: Option<&TySyn>| d.zip(m).is_some_and(|(d, m)| ntrait == 0 && syn_has_assoc(d) && same_under_own_assocs(d, m, &impl_assocs()));
            for (i, (&a, &b)) in parameters {
                if same_concrete(a, b) { continue; }
                if same_as_written(declaration.and_then(|sig| sig.params.get(i)), implementation.and_then(|sig| sig.params.get(i))) { continue; }
                // Substitution can normalize an associated type using another impl of the
                // trait on the same Self type. Check structural differences only where the
                // written signature leaves no projection to select.
                let projects = |sig: Option<&crate::types::SigSyn>| sig.and_then(|sig| sig.params.get(i)).is_some_and(syn_has_assoc);
                let written = declaration.and_then(|sig| sig.params.get(i));
                let declaration_projects = written.is_some_and(|t| syn_has_assoc(t) && !self_projections(t));
                if !declaration_projects && !projects(implementation) && differs(a, b)
                    && !written.is_some_and(|t| syn_has_assoc(t) && !own_projections(t))
                {
                    return Err(signature_error(line, &format!("p{i}"), name, tr));
                }
            }
            if same_return || same_as_written(declaration.map(|sig| &sig.ret), implementation.map(|sig| &sig.ret)) {
                continue;
            }
            let return_shape = |signature: &FnSig, written: Option<&crate::types::SigSyn>| match written.map(|sig| &sig.ret) {
                Some(ret) if syn_has_assoc(ret) && !(std::ptr::eq(signature, decl) && self_projections(ret)) => None,
                // Read both signatures' outer shapes from syntax when lowering has erased
                // a nested opaque type. Inference holes stand for the opaque components.
                Some(TySyn::App(tag, inner)) if tag == OPAQUE_NESTED => inner.first().and_then(|t| {
                    let generics: Vec<_> = signature.generics.iter().map(|(n, _)| n.as_str()).collect();
                    self.resolve_g(t, &generics).ok()
                }),
                Some(TySyn::Named(name)) if name == OPAQUE_RET => None,
                _ if opaque_return(signature) || matches!(signature.ret, Ty::Struct(sid) if self.is_async_fut(sid)) => None,
                _ => Some(signature.ret),
            };
            // (an `async fn`'s future or a written `-> impl Future<Output = T>`, both kept as `__AsyncFut<T>`: against a
            // declaration's that is one too, its output (E0271, async-await/in-trait/async-example-desugared-boxed-in-trait.rs's
            // relatives); against a concrete one, no future it names (E0053, "found future"))
            let future_output = |t: Ty| match t {
                Ty::Struct(sid) if self.is_async_fut(sid) => self.structs[sid as usize].args.first().copied(),
                _ => None,
            };
            // (not where either writes an `impl Trait` (`async fn f() -> impl Sized`, `impl Future<Output = impl Sized>`):
            // the opaque type is a placeholder here)
            let written_opaque = |sig: Option<&crate::types::SigSyn>| sig.is_some_and(|sig| syn_has_opaque(&sig.ret));
            // (nor where a trait with arguments writes an associated type there, `async fn f(&self) -> Self::X` of
            // `trait T<A>`: the substitution can take X of another impl of the trait for the same Self type, `impl T<u16>
            // for S`'s for `impl T<u8> for S`'s, as for the parameters above. A trait without arguments has one impl per
            // Self type, whose X it is)
            let written_assoc = |sig: Option<&crate::types::SigSyn>| sig.is_some_and(|sig| syn_has_assoc(&sig.ret));
            let ambiguous = ntrait > 0 && (written_assoc(declaration) || written_assoc(implementation));
            if !written_opaque(declaration) && !written_opaque(implementation) && !ambiguous {
                match (future_output(decl.ret), future_output(method.ret)) {
                    (Some(expected), Some(found)) if differs(expected, found) => {
                        let (expected, found) = (self.tn(self.subst(expected, args)), self.tn(found));
                        return Err(format!("{line}:1: \u{6}r\u{6}expected `impl Future<Output = {found}>` to be a future that resolves to `{expected}`, but it resolves to `{found}` (E0271)"));
                    }
                    (None, Some(_)) if !opaque_return(decl) && return_shape(decl, declaration).is_some()
                        && !declaration.is_some_and(|sig| syn_has_assoc(&sig.ret) && !own_projections(&sig.ret)) => {
                        return Err(signature_error(line, "r", name, tr));
                    }
                    _ => {}
                }
            }
            if return_shape(decl, declaration).zip(return_shape(method, implementation)).is_some_and(|(a, b)| differs(a, b))
                && !declaration.is_some_and(|sig| syn_has_assoc(&sig.ret) && !own_projections(&sig.ret))
            {
                return Err(signature_error(line, "r", name, tr));
            }
        }
        Ok(())
    }

    /// Whether every projection in a trait's declared type is `Self::X` of an associated type X of the trait tr itself
    /// (one an impl of tr defines; not a supertrait's, nor a generic one's with type arguments), and the impl's self
    /// type implements no other trait with an associated type of the name, whose X the substitution could take
    /// (`Iterator::Item` beside `IteratorLike::Item`)
    fn only_own_self_projections(&self, t: &TySyn, tr: &str, self_ty: Ty) -> bool {
        let own = |t: &TySyn| self.only_own_self_projections(t, tr, self_ty);
        match t {
            TySyn::Assoc(base, name) => matches!(&**base, TySyn::Named(n) if n == "Self")
                && self.assoc_defs_named(name).any(|a| a.trait_name == tr && a.ngat == 0)
                // (another trait's definition of the name: one for this self type, or one whose self type could be it
                // (a blanket impl's) whose trait this self type implements)
                && !self.assoc_defs_named(name).any(|a| {
                    a.trait_name != tr && !a.trait_name.is_empty() && self.heads_may_match(a.self_ty, self_ty)
                        && (a.self_ty == self_ty || self.implements(self_ty, &a.trait_name))
                }),
            TySyn::Dyn(bounds) => !bounds.contains(crate::ast_types::IMPL_OBJECT_ASSOC),
            TySyn::App(n, a) => !n.contains("::") && a.iter().all(own),
            TySyn::Ref(_, i) | TySyn::Ptr(_, i) | TySyn::Slice(i) | TySyn::Array(i, _) => own(i),
            TySyn::Tuple(a) | TySyn::FnPtr(a, _) => a.iter().all(own),
            _ => true,
        }
    }

    /// Whether two types could be one type: the same outer constructor (a struct's by its generic definition), or a
    /// type parameter or a projection on either side
    fn heads_may_match(&self, a: Ty, b: Ty) -> bool {
        match (a, b) {
            (Ty::Param(_) | Ty::Assoc(_), _) | (_, Ty::Param(_) | Ty::Assoc(_)) => true,
            (Ty::Struct(x), Ty::Struct(y)) => self.base_of(x) == self.base_of(y),
            (Ty::Ref(m, x), Ty::Ref(n, y)) | (Ty::Ptr(m, x), Ty::Ptr(n, y)) => m == n && self.heads_may_match(*x, *y),
            (Ty::Box(x), Ty::Box(y)) | (Ty::Slice(x), Ty::Slice(y)) | (Ty::Array(x, _), Ty::Array(y, _)) => self.heads_may_match(*x, *y),
            _ => std::mem::discriminant(&a) == std::mem::discriminant(&b),
        }
    }

    /// The part of an impl's method of std's operator traits that is not the trait's, as rustc's E0053 points at it.
    /// Of an impl without parameters: `fn mul(self, rhs: Rhs) -> Self::Output` (Rhs is Self when the impl writes no
    /// argument), `fn neg(self) -> Self::Output` and `fn mul_assign(&mut self, rhs: Rhs)`
    fn operator_signature_mismatch(&self, method: &FnSig, header: &Summary, tr: &str) -> Option<&'static str> {
        if !method.has_body || !method.has_self || !header.impl_generics.is_empty() || !method.generics.is_empty() {
            return None;
        }
        let self_ty = method.self_ty?;
        let differs = |a, b| self.signature_type_differs(a, b, &[], 0);
        let rhs = match header.impl_trait_args.as_slice() {
            [] => self_ty,
            [arg] => self.resolve_g(arg, &[]).ok()?,
            _ => return None,
        };
        // (an impl of no local type is E0117, which rustc gives instead: a type of the program itself, through
        // references and boxes, as Self or as the argument)
        fn local(p: &Program, t: Ty) -> bool {
            match t {
                Ty::Ref(_, t) | Ty::Box(t) => local(p, *t),
                Ty::Struct(sid) => p.struct_item.get(p.base_of(sid) as usize).is_some_and(|&i| i < p.std_items_from),
                _ => false,
            }
        }
        if !local(self, self_ty) && !local(self, rhs) {
            return None;
        }
        let unary = matches!(tr, "Neg" | "Not");
        match (method.params.as_slice(), tr.ends_with("Assign")) {
            ([receiver, ..], false) if differs(self_ty, *receiver) => return Some("self"),
            ([Ty::Ref(true, receiver), ..], true) if !differs(self_ty, **receiver) => {}
            ([_, ..], true) => return Some("self"),
            _ => {}
        }
        match method.params.as_slice() {
            [_] if unary => {}
            [_, given] if !unary => {
                if differs(rhs, *given) { return Some("p1"); }
            }
            _ => return None,
        }
        if tr.ends_with("Assign") {
            return (method.ret != Ty::Unit && differs(Ty::Unit, method.ret)).then_some("r");
        }
        // (the impl's `type Output`, of its own arguments)
        let output = self.assocs.iter().find(|a| {
            a.name == "Output" && a.ngen == 0 && a.self_ty == self_ty && a.trait_name == tr
                && a.trait_args.as_deref().is_some_and(|args| if unary || args.is_empty() { args.is_empty() && rhs == self_ty } else { args == [rhs] })
        })?;
        differs(output.value, method.ret).then_some("r")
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
                da.args.iter().zip(&db.args).any(|(&a, &b)| {
                    a != b && differs(signature_const_arg(a, generics), signature_const_arg(b, generics))
                })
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

/// Preserve the impl's const parameter index when it substitutes for an array length.
fn signature_const_arg(ty: Ty, generics: &[(String, Vec<String>)]) -> Ty {
    match ty {
        Ty::Param(k) if generics.get(k as usize).is_some_and(|(_, bounds)| declared_const_param(bounds).is_some()) => {
            Ty::Array(&Ty::Unit, CONST_LEN_BASE + k as u32)
        }
        ty => ty,
    }
}

pub(super) fn method_arity_mismatch(line: Option<usize>, tr: &str, method: &str, decl: &FnSig, implementation: &FnSig) -> Option<String> {
    let position = |part| line.map_or_else(String::new, |line| format!("{line}:1: \u{6}{part}\u{6}"));
    if decl.has_self != implementation.has_self {
        let receiver = if implementation.has_self { implementation } else { decl };
        return Some(super::receiver_mismatch(&position("f"), method, receiver, implementation.has_self));
    }
    let (expected, actual) = (decl.params.len(), implementation.params.len());
    (expected != actual).then(|| {
        let count = if actual == 1 { "parameter" } else { "parameters" };
        format!("{}method `{method}` has {actual} {count} but the declaration in trait `{tr}::{method}` has {expected} (E0050)", position("parameters"))
    })
}

/// The method of one of std's operator traits
fn operator_method(tr: &str) -> Option<&'static str> {
    Some(match tr {
        "Add" => "add", "Sub" => "sub", "Mul" => "mul", "Div" => "div", "Rem" => "rem",
        "BitAnd" => "bitand", "BitOr" => "bitor", "BitXor" => "bitxor", "Shl" => "shl", "Shr" => "shr",
        "Neg" => "neg", "Not" => "not",
        "AddAssign" => "add_assign", "SubAssign" => "sub_assign", "MulAssign" => "mul_assign", "DivAssign" => "div_assign",
        "RemAssign" => "rem_assign", "BitAndAssign" => "bitand_assign", "BitOrAssign" => "bitor_assign",
        "BitXorAssign" => "bitxor_assign", "ShlAssign" => "shl_assign", "ShrAssign" => "shr_assign",
        _ => return None,
    })
}

fn trait_name(name: &str) -> &str {
    let head = name.split('<').next().unwrap_or(name).trim();
    head.rsplit("::").next().unwrap_or(head)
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

/// Whether a written type holds an `impl Trait` (`impl Sized`, `Option<impl Debug>`)
fn syn_has_opaque(t: &TySyn) -> bool {
    match t {
        TySyn::Named(n) => n == OPAQUE_RET,
        TySyn::App(n, a) => n == OPAQUE_NESTED || a.iter().any(syn_has_opaque),
        TySyn::Ref(_, i) | TySyn::Ptr(_, i) | TySyn::Slice(i) | TySyn::Array(i, _) => syn_has_opaque(i),
        TySyn::Tuple(a) | TySyn::FnPtr(a, _) => a.iter().any(syn_has_opaque),
        _ => false,
    }
}

/// Whether every projection in a written type is `Self::X` (a syntactic check, before only_own_self_projections reads
/// the definitions of X)
fn only_self_projections_written(t: &TySyn) -> bool {
    match t {
        TySyn::Assoc(base, _) => matches!(&**base, TySyn::Named(n) if n == "Self"),
        TySyn::Dyn(bounds) => !bounds.contains(crate::ast_types::IMPL_OBJECT_ASSOC),
        TySyn::App(n, a) => !n.contains("::") && a.iter().all(only_self_projections_written),
        TySyn::Ref(_, i) | TySyn::Ptr(_, i) | TySyn::Slice(i) | TySyn::Array(i, _) => only_self_projections_written(i),
        TySyn::Tuple(a) | TySyn::FnPtr(a, _) => a.iter().all(only_self_projections_written),
        _ => true,
    }
}

/// Whether a declaration's written type is an impl's written type once its `Self::X` are the impl's own `type X = ..;`
/// as written
fn same_under_own_assocs(decl: &TySyn, imp: &TySyn, assocs: &[&crate::types::AssocSyn]) -> bool {
    let same = |a: &TySyn, b: &TySyn| same_under_own_assocs(a, b, assocs);
    match (decl, imp) {
        (TySyn::Assoc(base, x), _) if matches!(&**base, TySyn::Named(n) if n == "Self") => {
            assocs.iter().find(|a| a.name == *x && a.generics.is_empty()).is_some_and(|a| &a.value == imp)
        }
        (TySyn::App(n, a), TySyn::App(m, b)) => n == m && a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
        (TySyn::Ref(m, a), TySyn::Ref(n, b)) | (TySyn::Ptr(m, a), TySyn::Ptr(n, b)) => m == n && same(a, b),
        (TySyn::Slice(a), TySyn::Slice(b)) => same(a, b),
        (TySyn::Array(a, l), TySyn::Array(b, k)) => l == k && same(a, b),
        (TySyn::Tuple(a), TySyn::Tuple(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
        _ => decl == imp,
    }
}
