//! -O: a conditional branch whose condition a dominating branch has already decided becomes a jump.
//!
//! Index checks are the common case: `bs[i].p[k]` and `bs[i].v[k]` in one loop body check `i < bs.len()` again and
//! again (nbody's step: 12 checks of one index per iteration). acg dedups a check only within one block and only of
//! the same recorded values; a value read again from a variable, or a length loaded again, is another one there.
//! After Cranelift's mid-end (GVN of pure instructions, redundant-load elimination) they are one SSA value, so this
//! runs on the optimized function: walking up the dominator tree from a `brif c`, a block whose only predecessor
//! ends in a `brif` on c (or on the inverse comparison of the same operands), and that is one of its two distinct
//! targets, tells whether c holds. The cold panic blocks the folded branches leave are removed as unreachable when
//! the function is compiled.

use cranelift_codegen::Context;
use cranelift_codegen::dominator_tree::DominatorTree;
use cranelift_codegen::flowgraph::ControlFlowGraph;
use cranelift_codegen::ir::condcodes::CondCode;
use cranelift_codegen::ir::{self, InstructionData, Opcode};

/// How far up the dominator tree a branch looks for one that decided its condition
const MAX_DEPTH: usize = 256;

/// Folds the branches whose condition is known; returns how many it folded
pub(crate) fn fold(ctx: &mut Context) -> usize {
    let mut folds = vec![];
    for block in ctx.func.layout.blocks() {
        let Some(term) = ctx.func.layout.last_inst(block) else { continue };
        let InstructionData::Brif { arg, blocks, .. } = ctx.func.dfg.insts[term] else { continue };
        let c = ctx.func.dfg.resolve_aliases(arg);
        if let Some(holds) = known(&ctx.func, &ctx.cfg, &ctx.domtree, block, c) {
            folds.push((term, blocks[if holds { 0 } else { 1 }]));
        }
    }
    for &(inst, destination) in &folds {
        ctx.func.dfg.insts[inst] = InstructionData::Jump { opcode: Opcode::Jump, destination };
    }
    folds.len()
}

/// Whether c holds on entry to block, as a branch on c (or on its inverse) that block is dominated by decided it
fn known(func: &ir::Function, cfg: &ControlFlowGraph, dt: &DominatorTree, block: ir::Block, c: ir::Value) -> Option<bool> {
    let mut x = block;
    for _ in 0..MAX_DEPTH {
        let mut preds = cfg.pred_iter(x);
        if let (Some(p), None) = (preds.next(), preds.next())
            && let InstructionData::Brif { arg, blocks, .. } = func.dfg.insts[p.inst]
        {
            let (t, f) = (blocks[0].block(&func.dfg.value_lists), blocks[1].block(&func.dfg.value_lists));
            if t != f && (x == t || x == f) {
                let taken = x == t;
                let d = func.dfg.resolve_aliases(arg);
                if d == c {
                    return Some(taken);
                }
                if inverse(func, c, d) {
                    return Some(!taken);
                }
            }
        }
        x = dt.idom(x)?;
    }
    None
}

/// Whether c and d are comparisons of the same operands with inverse condition codes (`i < n` and `i >= n`)
fn inverse(func: &ir::Function, c: ir::Value, d: ir::Value) -> bool {
    let cmp = |v: ir::Value| match func.dfg.value_def(v) {
        ir::ValueDef::Result(inst, 0) => match func.dfg.insts[inst] {
            InstructionData::IntCompare { cond, args, .. } => Some((cond, func.dfg.resolve_aliases(args[0]), func.dfg.resolve_aliases(args[1]))),
            _ => None,
        },
        _ => None,
    };
    matches!((cmp(c), cmp(d)), (Some((cc, a, b)), Some((dc, x, y))) if a == x && b == y && cc.complement() == dc)
}
