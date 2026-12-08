use super::{ItemKind, Program, SrcItem, Ty, enabled_features, sig_part};
use crate::program::{FnSig, HOLE};

enum ReceiverError {
    Invalid,
    Gated(&'static str),
}

pub(super) fn check(prog: &Program, src: &str, items: &[SrcItem], user: usize) -> Option<String> {
    let mut features = None;
    for (sig, item) in prog.sigs.iter().zip(&prog.item_of) {
        let Some(item) = *item else { continue };
        if item as usize >= user {
            break;
        }
        if !sig.has_self {
            continue;
        }
        let (Some(&receiver), Some(owner)) = (sig.params.first(), self_type(sig)) else { continue };
        if receiver == owner || matches!(receiver, Ty::Ref(_, referent) if *referent == owner) {
            continue;
        }
        let enabled = features.get_or_insert_with(|| {
            items[..user].iter().take_while(|item| item.kind == ItemKind::InnerAttr)
                .map(|item| &src[item.start..item.end])
                .filter(|attr| attr.contains("arbitrary_self_types"))
                .flat_map(enabled_features)
                .collect::<Vec<_>>()
        });
        let has = |feature| enabled.iter().any(|name| name == feature);
        let pointers = has("arbitrary_self_types_pointers");
        let arbitrary = pointers || has("arbitrary_self_types");
        let Some(error) = receiver_error(prog, receiver, owner, arbitrary, pointers) else { continue };
        let ty = match receiver {
            Ty::Param(slot) => sig.generics.get(slot as usize).map(|(name, _)| name.clone()).unwrap_or_else(|| prog.tn(receiver)),
            _ => crate::traits::display_ty(prog, receiver),
        };
        let message = match error {
            ReceiverError::Invalid => format!("invalid `self` parameter type: `{ty}` (E0307)"),
            ReceiverError::Gated(feature) => format!("`{ty}` cannot be used as the type of `self` without the `{feature}` feature (E0658)"),
        };
        let item = &items[item as usize];
        let at = item.start + sig_part(&src[item.start..item.end], "self").unwrap_or_default();
        let pos = crate::parse::pos_at(src, at, crate::parse::Pos { line: 1, col: 0 });
        return Some(format!("{}:{}: {message}", pos.line, pos.col + 1));
    }
    None
}

fn self_type(sig: &FnSig) -> Option<Ty> {
    sig.self_ty.or_else(|| {
        sig.trait_of.as_ref()?;
        let slot = sig.generics.iter().position(|(name, _)| name == "Self")?;
        Some(Ty::Param(slot as u8))
    })
}

/// Follow the receiver chain to the declared Self. Pin's pointer must itself
/// dereference. Raw pointers can be receivers only outside that requirement.
#[cold]
fn receiver_error(prog: &Program, mut ty: Ty, owner: Ty, arbitrary: bool, pointers: bool) -> Option<ReceiverError> {
    let mut gate = None;
    let mut pin_pointer = false;
    let mut custom = Vec::new();
    loop {
        if ty == owner && !pin_pointer {
            return gate.map(ReceiverError::Gated);
        }
        match ty {
            Ty::Ref(_, referent) | Ty::Box(referent) => {
                ty = *referent;
                pin_pointer = false;
                continue;
            }
            Ty::Ptr(_, referent) if !pin_pointer => {
                if !pointers {
                    gate = Some("arbitrary_self_types_pointers");
                }
                ty = *referent;
                continue;
            }
            Ty::Struct(id) => {
                let base = prog.base_of(id);
                if prog.struct_item.get(base as usize).is_some_and(|&item| item >= prog.prelude_from)
                    && let Some(&target) = prog.structs[id as usize].args.first()
                {
                    match crate::prelude::unrenamed(&prog.structs[base as usize].name) {
                        "Rc" | "Arc" => {
                            ty = target;
                            pin_pointer = false;
                            continue;
                        }
                        "Pin" => {
                            ty = target;
                            pin_pointer = true;
                            continue;
                        }
                        _ => {}
                    }
                }
            }
            Ty::Assoc(_) | Ty::Param(HOLE) => return None,
            _ => {}
        }
        if matches!(owner, Ty::Assoc(_) | Ty::Param(HOLE)) {
            return None;
        }
        if custom.len() == 128 || custom.contains(&ty) {
            return Some(ReceiverError::Invalid);
        }
        let target = receiver_target(prog, ty, "Deref");
        let target = target.or_else(|| {
            (!pin_pointer && arbitrary && !prog.user_traits.contains("Receiver"))
                .then(|| receiver_target(prog, ty, "Receiver")).flatten()
        });
        let Some(target) = target else {
            // A parameter's Receiver or Deref impl can depend on its bounds.
            return if arbitrary && prog.has_param(ty) { None } else { Some(ReceiverError::Invalid) };
        };
        if !arbitrary {
            gate.get_or_insert("arbitrary_self_types");
        }
        custom.push(ty);
        ty = target;
        pin_pointer = false;
    }
}

fn receiver_target(prog: &Program, ty: Ty, trait_name: &str) -> Option<Ty> {
    if prog.user_traits.contains(trait_name) {
        return None;
    }
    if !prog.has_param(ty) {
        return prog.normalize(ty, trait_name, "Target");
    }
    // An impl such as Deref for Wrapper<T> can name T as its Target while
    // checking Wrapper<Self> in a trait declaration.
    let mut target = None;
    for assoc in &prog.assocs {
        if assoc.trait_name != trait_name || assoc.name != "Target" || assoc.ngat != 0 {
            continue;
        }
        let value = if assoc.self_ty == ty {
            assoc.value
        } else {
            let mut bindings = vec![None; assoc.ngen];
            if !prog.match_ty_exact(assoc.self_ty, ty, &mut bindings) {
                continue;
            }
            let bindings = bindings.into_iter().collect::<Option<Vec<_>>>()?;
            prog.subst(assoc.value, &bindings)
        };
        if prog.mentions_assoc(value) || target.is_some_and(|previous| previous != value) {
            return None;
        }
        target = Some(value);
    }
    target
}
