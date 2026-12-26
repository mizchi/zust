//! Turns a recorded instruction sequence (zust_ir::Recorder) into machine code: rebuilds it into minclif's FunctionBuilder, and
//! makes machine code either with minclif as is (register allocation + x86-64) or with the Cranelift backend (zust-clif)

use crate::ir::{Recorder, Reloc, StackSlot};

/// A backend that makes (machine code, relocations, traps) from a minclif recording (arguments: recording, slots zeroed at the entry, whether -O)
pub type ClBackend = fn(&crate::minclif::FunctionBuilder, &[StackSlot], bool) -> Result<(Vec<u8>, Vec<Reloc>, Vec<(u32, u8)>), String>;

/// Turns a recording into machine code. With minclif if cl is None
pub fn lower(rec: &Recorder, late: &[StackSlot], opt: bool, cl: Option<ClBackend>) -> Result<(Vec<u8>, Vec<Reloc>, Vec<(u32, u8)>), String> {
    lower_with_preference(rec, late, opt, cl, false)
}

/// On the native development path use the already-built minclif IR
/// directly, except for functions with SIMD instructions or types.
pub fn lower_with_preference(
    rec: &Recorder, late: &[StackSlot], opt: bool, cl: Option<ClBackend>, prefer_minclif: bool,
) -> Result<(Vec<u8>, Vec<Reloc>, Vec<(u32, u8)>), String> {
    lower_tracking(rec, late, opt, cl, prefer_minclif, &mut Vec::new())
}

/// As above, also collecting (source line, column, byte offset). A
/// position is usable only if every operation for it was materialized.
pub fn lower_tracking(
    rec: &Recorder, late: &[StackSlot], opt: bool, cl: Option<ClBackend>, prefer_minclif: bool,
    literals: &mut Vec<(u32, u32, usize)>,
) -> Result<(Vec<u8>, Vec<Reloc>, Vec<(u32, u8)>), String> {
    let (mut fb, sm) = crate::minclif::from_recording(rec);
    // (Recording slot numbers to minclif ones)
    let late: Vec<StackSlot> = late.iter().map(|s| StackSlot(sm[s.0 as usize])).collect();
    let late = &late[..];
    match cl {
        // (Cranelift backend: turns the recorded instruction sequence into Cranelift IR and compiles it)
        Some(cl) if !prefer_minclif || opt || fb.has_simd() => {
            if fb.literal_ops.len() != rec.literals.len() {
                fb.literal_ops.clear();
            }
            if fb.literal_ops.is_empty() {
                return cl(&fb, late, opt);
            }
            let Ok((code, mut relocs, traps)) = cl(&fb, late, opt) else {
                // A backend may choose a different instruction encoding.
                // Retry without any literal sites in that case.
                fb.literal_ops.clear();
                return cl(&fb, late, opt);
            };
            let mut seen = vec![false; rec.literals.len()];
            let start = literals.len();
            let mut complete = true;
            relocs.retain(|reloc| {
                if reloc.kind != crate::ir::LITERAL_OFFSET {
                    return true;
                }
                let index = reloc.addend as usize;
                if let Some(&(_, line, col)) = rec.literals.get(index) {
                    seen[index] = true;
                    literals.push((line, col, reloc.offset as usize));
                } else {
                    complete = false;
                }
                false
            });
            if !complete || seen.contains(&false) {
                literals.truncate(start);
            }
            Ok((code, relocs, traps))
        }
        _ => {
            if cl.is_none() && fb.has_simd() {
                return Err("minclif has no SIMD yet: build with the Cranelift backend (the default) or for wasm32 (issue #30)".into());
            }
            fb.set_zero(late);
            let t = fb.traps();
            let (c, r) = fb.finish_zeroing(late);
            Ok((c, r, t))
        }
    }
}

