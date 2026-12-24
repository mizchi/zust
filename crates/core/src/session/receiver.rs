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
        let item = &items[item as usize];
        // Shorthand receivers already mean Self, even when the lowered types
        // spell a projection in the impl header and method differently.
        let Some(offset) = sig_part(&src[item.start..item.end], "explicit self") else { continue };
        let ty = match receiver {
            Ty::Param(slot) => sig.generics.get(slot as usize).map(|(name, _)| name.clone()).unwrap_or_else(|| prog.tn(receiver)),
            _ => crate::traits::display_ty(prog, receiver),
        };
        let message = match error {
            ReceiverError::Invalid => format!("invalid `self` parameter type: `{ty}` (E0307)"),
            ReceiverError::Gated(feature) => format!("`{ty}` cannot be used as the type of `self` without the `{feature}` feature (E0658)"),
        };
        let pos = crate::parse::pos_at(src, item.start + offset, crate::parse::Pos { line: 1, col: 0 });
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
        if !pin_pointer && could_be_self(prog, ty, owner, 0) {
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

/// A receiver and its impl owner can use different representations of an
/// associated type. Compare their known structure before rejecting a receiver.
fn could_be_self(prog: &Program, receiver: Ty, owner: Ty, depth: u32) -> bool {
    if receiver == owner {
        return true;
    }
    if depth > 32 {
        return false;
    }
    let same = |left, right| could_be_self(prog, left, right, depth + 1);
    match (receiver, owner) {
        (Ty::Assoc(_) | Ty::Param(HOLE), _) | (_, Ty::Assoc(_) | Ty::Param(HOLE)) => true,
        (Ty::Struct(left), Ty::Struct(right)) if prog.base_of(left) == prog.base_of(right) => {
            let left = &prog.structs[left as usize].args;
            let right = &prog.structs[right as usize].args;
            left.len() == right.len() && left.iter().zip(right).all(|(&left, &right)| same(left, right))
        }
        (Ty::Ref(left_mut, left), Ty::Ref(right_mut, right)) | (Ty::Ptr(left_mut, left), Ty::Ptr(right_mut, right)) => {
            left_mut == right_mut && same(*left, *right)
        }
        (Ty::Array(left, left_n), Ty::Array(right, right_n)) => left_n == right_n && same(*left, *right),
        (Ty::Box(left), Ty::Box(right)) | (Ty::Slice(left), Ty::Slice(right)) => same(*left, *right),
        (Ty::Fn(left), Ty::Fn(right)) => {
            left.params.len() == right.params.len()
                && left.params.iter().zip(&right.params).all(|(&left, &right)| same(left, right))
                && same(left.ret, right.ret)
        }
        _ => false,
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

/// A length in a signature can require CTFE before the receiver table exists.
/// A method's own generic parameter cannot be its receiver on stable Rust.
#[cold]
pub(super) fn early_generic_error(src: &str, items: &[SrcItem]) -> Option<String> {
    use crate::parse::{self, GParam};
    if items.iter().take_while(|it| it.kind == ItemKind::InnerAttr)
        .flat_map(|it| enabled_features(&src[it.start..it.end]))
        .any(|f| matches!(f.as_str(), "arbitrary_self_types" | "arbitrary_self_types_pointers"))
    { return None; }
    for it in items {
        if !matches!(it.kind, ItemKind::ImplMember(_) | ItemKind::TraitMember(_)) { continue; }
        let text = &src[it.start..it.end];
        if !text.contains("self") { continue; }
        let Ok(file) = parse::parse_file(text) else { continue };
        let Some(parse::ItemKind::Fn(sig, _)) = file.items.first().map(|item| &item.kind) else { continue };
        let Some(parse::Ty::Path(None, path)) = &sig.recv_ty else { continue };
        let [name] = path.segs.as_slice() else { continue };
        if !path.global && name.args.is_empty() && sig.generics.params.iter().any(|p| matches!(p, GParam::Ty(n, ..) if n == &name.name)) {
            let line = it.line + path.pos.line.saturating_sub(1) as usize;
            return Some(format!("{line}:{}: invalid generic `self` parameter type: `{}` (E0801)", path.pos.col + 1, name.name));
        }
    }
    None
}
