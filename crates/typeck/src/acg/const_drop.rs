//! Locals whose live values need destruction during constant evaluation.

use super::borrowck::{Acc, Bk, BkError, Ev};
use super::{Program, Sp, Ty, strip_paren};
use crate::parse::Expr;
use crate::program::PPath;

/// The first line reserved for the functions that check constant initializers.
pub const CONST_CHECK_LINE: usize = 1_000_000;

/// Qualification that depends on the type alone. A variant whose fields need no
/// drop prevents an enum from qualifying here, as in `None::<Box<u32>>`.
pub fn type_always_drops(prog: &Program, ty: Ty) -> bool {
    always_drops(prog, ty, 0)
}

fn always_drops(prog: &Program, ty: Ty, depth: u8) -> bool {
    if depth >= 16 {
        return false;
    }
    match ty {
        Ty::Box(_) => true,
        Ty::Array(element, count) => count != 0 && always_drops(prog, *element, depth + 1),
        Ty::Struct(id) => {
            let base = prog.base_of(id);
            let definition = &prog.structs[id as usize];
            // (not one the borrow checker takes for Copy, whose moves it then does not record: an associated type of
            // an impl's parameter, tower's `const fn called(fut: S::Future) -> Self { Self::Called { fut } }`)
            if definition.placeholder.is_some() {
                return !prog.implements(ty, "Copy") && !super::borrowck::is_copy(prog, ty, 0);
            }
            let name = &prog.structs[base as usize].name;
            if prog.unions.contains(name)
                || (prog.struct_item.get(base as usize).is_some_and(|&item| item >= prog.prelude_from)
                    && matches!(crate::prelude::unrenamed(name), "ManuallyDrop" | "MaybeUninit"))
            {
                return false;
            }
            let field_drops = |&(_, field, _): &(String, Ty, u32)| always_drops(prog, field, depth + 1);
            prog.drop_impls.contains(&base)
                || (!definition.is_enum && definition.fields.iter().any(field_drops))
                || (!definition.variants.is_empty() && definition.variants.iter().all(|variant| variant.fields.iter().any(field_drops)))
        }
        _ => false,
    }
}

#[derive(Clone, Copy, Debug)]
pub enum ConstValue {
    Variant(bool),
    MovedFrom(u32),
}

pub(super) fn enum_value(prog: &Program, ty: Ty) -> bool {
    matches!(ty, Ty::Struct(id) if prog.structs[id as usize].is_enum && !prog.drop_impls.contains(&prog.base_of(id)))
}

pub(super) fn written_variant_drops(prog: &Program, ty: Ty, value: &Expr, is_local: impl Fn(&str) -> bool) -> Option<bool> {
    let Ty::Struct(id) = ty else { return None };
    if !enum_value(prog, ty) {
        return None;
    }
    let path = match strip_paren(value) {
        Expr::Path(None, path) | Expr::Struct(path, ..) => path,
        Expr::Call(callee, _) => match strip_paren(callee) {
            Expr::Path(None, path) => path,
            _ => return None,
        },
        _ => return None,
    };
    if super::ident_of(path).is_some_and(is_local) {
        return None;
    }
    let (owner, variant) = prog.variant_by_p(&PPath::of(path), None)?;
    if prog.base_of(owner) != prog.base_of(id) {
        return None;
    }
    Some(prog.structs[id as usize].variants.get(variant)?.fields.iter().any(|&(_, ty, _)| always_drops(prog, ty, 0)))
}

#[derive(Clone, Copy, Default)]
struct LocalState {
    live: bool,
    moved: bool,
}

/// Run a may-analysis over the same control flow and local events as the move
/// checker. A move removes the obligation to drop the original local, and
/// writing an uninitialized local creates an obligation without dropping a value.
#[cold]
pub(super) fn check(prog: &Program, bk: &Bk, nblocks: usize, probe: bool) -> Option<BkError> {
    if nblocks == 0 {
        return None;
    }
    let eligible: Vec<_> = bk.locals.iter().map(|local| {
        !local.via_ref && !local.name.starts_with('<')
            // The initializer probe gives the result a type in a synthetic let.
            && !(probe && local.name == "_zc" && local.decl.line <= 2)
    }).collect();
    let drops: Vec<_> = bk.locals.iter().zip(&eligible).map(|(local, &eligible)| eligible && always_drops(prog, local.ty, 0)).collect();
    if !drops.contains(&true) && !bk.evs.iter().any(|(_, event)| matches!(event, Ev::ConstValue(_, ConstValue::Variant(true)))) {
        return None;
    }
    let mut events = vec![Vec::new(); nblocks];
    for (block, event) in &bk.evs {
        events[block.0 as usize].push(event);
    }
    let mut successors = vec![Vec::new(); nblocks];
    for &(from, to) in &bk.edges {
        successors[from.0 as usize].push(to.0 as usize);
    }
    let mut entry = vec![None; nblocks];
    entry[0] = Some(vec![LocalState::default(); drops.len()]);
    let mut pending = vec![0];
    let mut queued = vec![false; nblocks];
    queued[0] = true;
    let mut first: Option<(usize, Sp)> = None;
    let mut report = |local: usize, at: Sp| {
        let decl = bk.locals[local].decl;
        let sp = if decl.line != 0 { decl } else if at.line != 0 { at } else { Sp { line: 1, col: 0 } };
        if first.is_none_or(|(_, p)| (sp.line, sp.col) < (p.line, p.col)) {
            first = Some((local, sp));
        }
    };
    while let Some(block) = pending.pop() {
        queued[block] = false;
        let mut state = entry[block].as_ref().unwrap().clone();
        for event in &events[block] {
            let site = match event {
                Ev::Bind(local, initialized) => {
                    let local = *local as usize;
                    state[local].live = *initialized && drops[local];
                    None
                }
                Ev::Acc(place, Acc::Move, _) if place.proj.is_empty() => {
                    // Stable const qualification retains the aggregate's drop
                    // obligation after moves from its individual fields.
                    let local = place.local as usize;
                    state[local].moved = std::mem::take(&mut state[local].live);
                    None
                }
                Ev::Acc(place, Acc::Write, sp) if place.proj.is_empty() => {
                    let local = place.local as usize;
                    let overwritten = std::mem::replace(&mut state[local].live, drops[local]);
                    overwritten.then_some((local, *sp))
                }
                Ev::Dead(local, sp) => {
                    let local = *local as usize;
                    std::mem::take(&mut state[local].live).then_some((local, *sp))
                }
                Ev::ConstValue(local, value) => {
                    let local = *local as usize;
                    let needs_drop = match value {
                        ConstValue::Variant(needs_drop) => *needs_drop,
                        ConstValue::MovedFrom(source) => state[*source as usize].moved,
                    };
                    state[local].live = eligible[local] && needs_drop;
                    None
                }
                Ev::ConstExit => {
                    for (local, state) in state.iter().enumerate() {
                        if state.live {
                            report(local, Sp::default());
                        }
                    }
                    None
                }
                _ => None,
            };
            if let Some((local, at)) = site {
                report(local, at);
            }
        }
        for &succ in &successors[block] {
            let changed = match &mut entry[succ] {
                Some(incoming) => {
                    let mut changed = false;
                    for (old, new) in incoming.iter_mut().zip(&state) {
                        changed |= (new.live && !old.live) || (new.moved && !old.moved);
                        old.live |= new.live;
                        old.moved |= new.moved;
                    }
                    changed
                }
                slot @ None => {
                    *slot = Some(state.clone());
                    true
                }
            };
            if changed && !queued[succ] {
                queued[succ] = true;
                pending.push(succ);
            }
        }
    }
    let (local, sp) = first?;
    let ty = prog.tn(bk.locals[local].ty).replace('#', "");
    Some(BkError { binding: None, sp, msg: format!("destructor of `{ty}` cannot be evaluated at compile-time (E0493)") })
}
